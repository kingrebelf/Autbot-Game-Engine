//! Vegetation streaming on a planet. Each layer splits the cube-sphere faces
//! into tiles (face + cell at a fixed quadtree depth); tiles near the camera
//! are generated on worker threads (deterministically from the body's seed)
//! and copied into fixed GPU slots. Nothing is stored on disk.
//!
//! Instances are stored in their tile's local frame (origin at the tile centre
//! on the datum sphere, +Y = local up), so positions stay small f32 values on
//! a planet of any size and trees stand along the local up vector. The
//! renderer gets one camera-relative transform per tile each frame.

use crate::procgen::{self, BodyData, Stamp, WPos};
use crate::terrain::{cube_dir, face_arc, FACES};
use bytemuck::{Pod, Zeroable};
use crossbeam_channel::{unbounded, Receiver, Sender};
use glam::{DMat3, DVec3, Vec2, Vec3};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const TILE_CAP: usize = 1024;

pub use crate::treegen::{ARCH_BOULDER, ARCH_ROCK};
use crate::treegen::*;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Instance {
    /// position in the tile's local frame
    pub pos: [f32; 3],
    pub packed: u32, // arch 0-7, rotation 8-15, scale 16-31
}

impl Instance {
    pub fn new(pos: Vec3, arch: u32, rot01: f32, scale: f32) -> Self {
        let r = ((rot01.fract() * 255.0) as u32) & 0xff;
        let s = ((scale.clamp(0.0, 3.99) * 16383.75) as u32) & 0xffff;
        Instance { pos: pos.to_array(), packed: arch | (r << 8) | (s << 16) }
    }
    pub fn arch(&self) -> u32 {
        self.packed & 0xff
    }
    pub fn scale(&self) -> f32 {
        (self.packed >> 16) as f32 / 16383.75
    }
}

/// Per-tile transform for the GPU: columns of the tile -> render rotation in
/// xyz, camera-relative tile origin in w.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct TileXf {
    pub r: [[f32; 4]; 3],
}

impl TileXf {
    pub fn new(rot: DMat3, origin: DVec3) -> Self {
        let c = |i: usize, o: f64| {
            let v = rot.col(i);
            [v.x as f32, v.y as f32, v.z as f32, o as f32]
        };
        TileXf { r: [c(0, origin.x), c(1, origin.y), c(2, origin.z)] }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TileKey {
    pub layer: u8,
    pub face: u8,
    pub x: u32,
    pub y: u32,
}

/// Geometry of one tile in the body frame.
#[derive(Clone, Copy, Debug)]
pub struct TileGeo {
    /// centre on the datum sphere
    pub origin: DVec3,
    /// columns: local x, up, local z
    pub frame: DMat3,
}

#[derive(Clone, Copy)]
pub struct LayerCfg {
    pub tile_size: f32,
    pub cell: f32,
    pub radius: f32,
}

struct TileResult {
    key: TileKey,
    version: u64,
    instances: Vec<Instance>,
}

pub struct Upload {
    pub slot: u32,
    pub instances: Arc<Vec<Instance>>,
}

struct Layer {
    cfg: LayerCfg,
    /// tiles per face edge = 2^depth
    depth: u32,
    /// lattice cells per tile edge
    cells: u32,
    tile_arc: f64,
    free: Vec<u32>,
    resident: HashMap<TileKey, (u32, TileGeo)>,
}

pub struct Forest {
    layers: Vec<Layer>,
    pending: HashSet<TileKey>,
    tx: Sender<TileResult>,
    rx: Receiver<TileResult>,
    pub version: u64,
    pub data: HashMap<TileKey, Arc<Vec<Instance>>>,
    pub collision_radius: Vec<f32>,
    pub total_slots: u32,
    pub cleared_slots: Vec<u32>,
    pub stats_generated: u64,
    /// Agent-placed vegetation (tree:* entities), drawn from a reserved slot.
    pub extra: Vec<Instance>,
    pub extra_slot: u32,
    radius: f64,
    last_scan: Option<DVec3>,
    /// Running total of resident instances (kept in step with `data`).
    instance_total: usize,
    wanted: Vec<(f32, TileKey)>,
}

pub fn tile_geo(face: usize, depth: u32, x: u32, y: u32, radius: f64) -> TileGeo {
    let s = 2.0 / (1u64 << depth) as f64;
    let up = cube_dir(face, -1.0 + (x as f64 + 0.5) * s, -1.0 + (y as f64 + 0.5) * s);
    let fu = FACES[face].1;
    let ex = (fu - up * fu.dot(up)).normalize();
    TileGeo { origin: up * radius, frame: DMat3::from_cols(ex, up, ex.cross(up)) }
}

impl Forest {
    pub fn new(tree_radius: f32, ground_radius: f32, body_radius: f64, archs: &[Archetype]) -> Self {
        let (tx, rx) = unbounded();
        let mut f = Forest {
            layers: vec![],
            pending: HashSet::new(),
            tx,
            rx,
            version: 1,
            data: HashMap::new(),
            collision_radius: archs.iter().map(|a| a.collision_radius).collect(),
            total_slots: 0,
            cleared_slots: vec![],
            stats_generated: 0,
            extra: vec![],
            extra_slot: 0,
            radius: body_radius,
            last_scan: None,
            instance_total: 0,
            wanted: vec![],
        };
        f.configure(tree_radius, ground_radius, body_radius);
        f
    }

    /// (Re)build the layers for the given view distances and planet radius.
    pub fn configure(&mut self, tree_radius: f32, ground_radius: f32, body_radius: f64) {
        let cfgs = [LayerCfg { tile_size: 128.0, cell: 4.2, radius: tree_radius }, LayerCfg { tile_size: 64.0, cell: 2.1, radius: ground_radius }];
        self.layers.clear();
        self.radius = body_radius;
        let mut base = 0;
        for cfg in cfgs {
            // largest power-of-two split of a face whose tiles are no bigger than tile_size
            let depth = (face_arc(body_radius) / cfg.tile_size as f64).log2().ceil().clamp(0.0, 30.0) as u32;
            let tile_arc = face_arc(body_radius) / (1u64 << depth) as f64;
            let cells = ((tile_arc / cfg.cell as f64).round() as u32).clamp(1, 32);
            // a disc of tiles (pi/4 of the square), with tiles shrinking to ~70% area away from the face centres
            // Keep each layer's instance pool under ~1.5 GB (a GPU buffer binding may not exceed
            // 2 GB): on small bodies tiles are smaller, so the same view distance needs more of them.
            let max_count = (1_500_000_000u64 / (TILE_CAP as u64 * 16)) as f64;
            let mut cfg = cfg;
            let mut n = (2.0 * cfg.radius as f64 / tile_arc).ceil() + 3.0;
            while n * n * 1.2 > max_count && cfg.radius > tile_arc as f32 {
                cfg.radius *= 0.9;
                n = (2.0 * cfg.radius as f64 / tile_arc).ceil() + 3.0;
            }
            let count = (n * n * 1.2) as u32;
            self.layers.push(Layer { cfg, depth, cells, tile_arc, free: (base..base + count).rev().collect(), resident: HashMap::new() });
            base += count;
        }
        self.extra_slot = base;
        self.total_slots = base + 1;
        self.pending.clear();
        self.data.clear();
        self.instance_total = 0;
        self.last_scan = None;
        self.version += 1;
        self.cleared_slots = (0..base).collect();
        self.last_scan = None;
        self.wanted.clear();
    }

    pub fn layer_radius(&self, layer: usize) -> f32 {
        self.layers[layer].cfg.radius
    }

    /// Throw away all generated tiles (e.g. after a terrain edit).
    pub fn invalidate(&mut self) {
        for l in &mut self.layers {
            for (_, (slot, _)) in l.resident.drain() {
                l.free.push(slot);
                self.cleared_slots.push(slot);
            }
        }
        self.data.clear();
        self.instance_total = 0;
        self.last_scan = None;
        self.pending.clear();
        self.version += 1;
        self.last_scan = None;
        self.wanted.clear();
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len() + self.wanted.len()
    }

    pub fn resident_tiles(&self) -> usize {
        self.layers.iter().map(|l| l.resident.len()).sum()
    }

    pub fn instance_count(&self) -> usize {
        self.instance_total
    }

    /// Every resident tile: (GPU slot, geometry).
    pub fn tiles(&self) -> impl Iterator<Item = (u32, &TileGeo)> + '_ {
        self.layers.iter().flat_map(|l| l.resident.values().map(|(s, g)| (*s, g)))
    }

    /// Request/evict tiles around `cam` (body frame) and collect finished tiles for upload.
    pub fn update(&mut self, cam: DVec3, body: &Arc<BodyData>, stamps: &Arc<Vec<Stamp>>, max_uploads: usize) -> Vec<Upload> {
        let mut uploads = vec![];
        if !body.biome.vegetation || (body.radius - self.radius).abs() > 0.5 {
            if (body.radius - self.radius).abs() > 0.5 {
                log::warn!("forest is configured for another planet radius");
            }
            return uploads;
        }
        let radius = self.radius;
        // 1. receive finished tiles
        while uploads.len() < max_uploads {
            let Ok(res) = self.rx.try_recv() else { break };
            self.pending.remove(&res.key);
            if res.version != self.version {
                self.last_scan = None;
                continue;
            }
            let layer = &mut self.layers[res.key.layer as usize];
            let geo = tile_geo(res.key.face as usize, layer.depth, res.key.x, res.key.y, radius);
            if geo.origin.distance(cam) > layer.cfg.radius as f64 + layer.tile_arc * 1.5 {
                continue;
            }
            if layer.resident.contains_key(&res.key) {
                continue;
            }
            let Some(slot) = layer.free.pop() else { continue };
            layer.resident.insert(res.key, (slot, geo));
            let arc = Arc::new(res.instances);
            self.instance_total += arc.len();
            self.data.insert(res.key, arc.clone());
            uploads.push(Upload { slot, instances: arc });
            self.stats_generated += 1;
        }
        // 2. rescan (evict + list missing tiles) when the camera has moved a fraction of a tile
        let moved = self.last_scan.map(|p| p.distance(cam)).unwrap_or(f64::MAX);
        if moved > 12.0 {
            self.last_scan = Some(cam);
            for layer in self.layers.iter_mut() {
                let r = layer.cfg.radius as f64 + layer.tile_arc * 1.5;
                let evict: Vec<TileKey> = layer.resident.iter().filter(|(_, (_, g))| g.origin.distance(cam) > r).map(|(k, _)| *k).collect();
                for k in evict {
                    if let Some((slot, _)) = layer.resident.remove(&k) {
                        layer.free.push(slot);
                        self.cleared_slots.push(slot);
                        if let Some(old) = self.data.remove(&k) {
                            self.instance_total -= old.len();
                        }
                    }
                }
            }
            self.wanted.clear();
            for (li, layer) in self.layers.iter().enumerate() {
                // ground cover is cheap to see; prioritise it slightly
                let prio = if li == 1 { 0.5 } else { 1.0 };
                for face in 0..6 {
                    scan(face, 0, 0, 0, layer, li as u8, cam, radius, prio, &mut self.wanted);
                }
            }
            // nearest last, so they pop first
            self.wanted.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        }
        // 3. request missing tiles, nearest first
        let max_pending: usize = 96;
        while self.pending.len() < max_pending {
            let Some((_, key)) = self.wanted.pop() else { break };
            let layer = &self.layers[key.layer as usize];
            if layer.resident.contains_key(&key) || self.pending.contains(&key) {
                continue;
            }
            self.pending.insert(key);
            let tx = self.tx.clone();
            let version = self.version;
            let (depth, cells) = (layer.depth, layer.cells);
            let stamps = stamps.clone();
            let body = body.clone();
            rayon::spawn(move || {
                let instances = generate_tile(key, depth, cells, &body, &stamps);
                let _ = tx.send(TileResult { key, version, instances });
            });
        }
        uploads
    }

    /// Push the circle (pos, radius) out of tree trunks and rocks. `pos` is in the body frame.
    pub fn collide(&self, pos: DVec3, radius: f32, height: f32) -> DVec3 {
        let mut p = pos;
        for layer in &self.layers {
            let reach = layer.tile_arc * 1.5;
            for (key, (_, geo)) in layer.resident.iter() {
                if geo.origin.distance_squared(p) > reach * reach {
                    continue;
                }
                let Some(tile) = self.data.get(key) else { continue };
                let inv = geo.frame.transpose();
                let mut lp = (inv * (p - geo.origin)).as_vec3();
                let before = lp;
                for inst in tile.iter() {
                    let cr = self.collision_radius.get(inst.arch() as usize).copied().unwrap_or(0.0) * inst.scale();
                    if cr <= 0.0 {
                        continue;
                    }
                    let ip = Vec3::from(inst.pos);
                    if lp.y > ip.y + if inst.arch() == ARCH_ROCK || inst.arch() == ARCH_BOULDER || inst.arch() == ARCH_STUMP { cr * 1.1 } else { 30.0 } || lp.y + height < ip.y {
                        continue;
                    }
                    let d = Vec2::new(lp.x - ip.x, lp.z - ip.z);
                    let min = cr + radius;
                    let l = d.length();
                    if l < min && l > 1e-4 {
                        let push = d / l * (min - l);
                        lp.x += push.x;
                        lp.z += push.y;
                    }
                }
                if lp != before {
                    p += geo.frame * (lp - before).as_dvec3();
                }
            }
        }
        p
    }

    /// Count instances of each archetype within `radius` of `p` (body frame; for agents).
    pub fn census(&self, p: DVec3, radius: f32) -> [u32; 32] {
        let mut out = [0u32; 32];
        for layer in &self.layers {
            let reach = radius as f64 + layer.tile_arc;
            for (key, (_, geo)) in layer.resident.iter() {
                if geo.origin.distance(p) > reach + (p.length() - self.radius).abs() {
                    continue;
                }
                let Some(tile) = self.data.get(key) else { continue };
                let lp = (geo.frame.transpose() * (p - geo.origin)).as_vec3();
                for inst in tile.iter() {
                    let ip = Vec3::from(inst.pos);
                    if Vec2::new(ip.x - lp.x, ip.z - lp.z).length() <= radius {
                        out[(inst.arch() as usize).min(31)] += 1;
                    }
                }
            }
        }
        out
    }
}

/// Collect the tiles of one layer within its radius of `cam` that are not resident yet.
#[allow(clippy::too_many_arguments)]
fn scan(face: usize, depth: u32, x: u32, y: u32, layer: &Layer, li: u8, cam: DVec3, radius: f64, prio: f32, out: &mut Vec<(f32, TileKey)>) {
    let s = 2.0 / (1u64 << depth) as f64;
    let c = cube_dir(face, -1.0 + (x as f64 + 0.5) * s, -1.0 + (y as f64 + 0.5) * s) * radius;
    let arc = face_arc(radius) / (1u64 << depth) as f64;
    // tiles are at most `arc` wide, so 0.71 arc bounds the half diagonal (chords are shorter than arcs)
    let d = c.distance(cam) - arc * 0.71;
    if d > layer.cfg.radius as f64 {
        return;
    }
    if depth == layer.depth {
        // a tile is wanted when its centre is in range (what is beyond the range is culled per instance anyway)
        if c.distance(cam) > layer.cfg.radius as f64 {
            return;
        }
        let key = TileKey { layer: li, face: face as u8, x, y };
        if !layer.resident.contains_key(&key) {
            out.push((d as f32 * prio, key));
        }
        return;
    }
    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        scan(face, depth + 1, x * 2 + dx, y * 2 + dy, layer, li, cam, radius, prio, out);
    }
}

/// Generate one tile. Candidates sit on a jittered lattice in face coordinates
/// (shared by neighbouring tiles, so there are no seams); a per-tile area
/// correction keeps the density per square metre the same all over the globe.
pub fn generate_tile(key: TileKey, depth: u32, cells: u32, body: &BodyData, stamps: &[Stamp]) -> Vec<Instance> {
    let mut out = Vec::with_capacity(TILE_CAP / 2);
    let face = key.face as usize;
    let radius = body.radius;
    let geo = tile_geo(face, depth, key.x, key.y, radius);
    let inv = geo.frame.transpose();
    let s = 2.0 / (1u64 << depth) as f64;
    let cell_uv = s / cells as f64;
    let (u_lo, v_lo) = (-1.0 + key.x as f64 * s, -1.0 + key.y as f64 * s);
    // area of this tile relative to a tile at the face centre
    let (uc, vc) = (u_lo + s * 0.5, v_lo + s * 0.5);
    let e = 1e-4;
    let p0 = cube_dir(face, uc, vc);
    let area = (cube_dir(face, uc + e, vc) - p0).cross(cube_dir(face, uc, vc + e) - p0).length() / (e * e * std::f64::consts::FRAC_PI_4 * std::f64::consts::FRAC_PI_4);
    let keep = area.min(1.0) as f32;
    let seed = body.seed ^ (key.layer as u32 * 0x9e37) ^ ((face as u32 + 1) * 0x85eb_ca6b);
    let (gx0, gy0) = ((key.x * cells) as i32, (key.y * cells) as i32);
    let layer_z = key.layer as i32;
    for j in 0..cells as i32 {
        for i in 0..cells as i32 {
            if out.len() >= TILE_CAP {
                return out;
            }
            let (gx, gy) = (gx0 + i, gy0 + j);
            let h0 = procgen::hash3(gx, gy, layer_z, seed);
            let rnd = |k: u32| (procgen::hash3(gx, gy, layer_z, seed ^ k) >> 8) as f32 * (1.0 / 16_777_216.0);
            if rnd(0x57) > keep {
                continue;
            }
            let jx = (h0 & 0xffff) as f64 / 65535.0;
            let jy = (h0 >> 16) as f64 / 65535.0;
            let dir = cube_dir(face, u_lo + (i as f64 + jx) * cell_uv, v_lo + (j as f64 + jy) * cell_uv);
            let up = dir.as_vec3();
            let p = WPos::from_d(dir * radius);
            let (r1, r2, r3) = (rnd(0x51), rnd(0x52), rnd(0x53));
            if key.layer == 0 {
                // pre-test density with a coarse estimate to skip empty areas fast
                let n0 = procgen::fbm3(p, body.forest_kn.0, body.forest_kn.1, 4, body.seed ^ 0x77) * 0.5 + 0.5;
                if procgen::smoothstep(body.biome.forest_lo, body.biome.forest_hi, n0) < r1 * 0.95 {
                    continue;
                }
            }
            let h = body.height(p, up, stamps);
            if h < body.sea_level + 0.5 {
                continue;
            }
            let nrm = body.normal_dir(dir, stamps, 1.0);
            let slope = 1.0 - nrm.dot(up);
            let dens = body.forest_density(p, up, h, slope);
            if procgen::cleared(p, stamps) {
                continue;
            }
            let local = |sink: f32| (inv * (dir * (radius + (h - sink) as f64) - geo.origin)).as_vec3();
            let rot = r3;
            // --- biome fields (see also terrain.wgsl, which uses the same moisture noise)
            let f2 = |k: i32, n: u32, oct: u32, sd: u32| procgen::fbm3(p, k, n, oct, body.seed ^ sd) * 0.5 + 0.5;
            let near_water = if body.has_water { 1.0 - procgen::smoothstep(body.sea_level + 1.0, body.sea_level + 14.0, h) } else { 0.0 };
            let moist = (procgen::fbm3(p, 13, 12, 3, body.seed ^ 0xa1) * 0.6 + 0.5 + near_water * 0.6).clamp(0.0, 1.0);
            let conif = body.conifer_factor(p, up, h);
            let thick = procgen::smoothstep(0.38, 0.68, f2(11, 10, 2, 0xb2));
            let edge = procgen::smoothstep(0.02, 0.2, dens) * (1.0 - procgen::smoothstep(0.3, 0.75, dens));
            let ch = body.climate_height(h, up);
            if key.layer == 0 {
                // Stand density: open mature stands (trees ~8 m apart) to young thickets (~4.5 m).
                let stand = dens * (0.26 + 0.6 * thick) * (1.0 - 0.35 * edge);
                if r1 > stand {
                    continue;
                }
                let beech_stand = procgen::smoothstep(0.45, 0.65, f2(5, 11, 2, 0x99));
                let low = 1.0 - procgen::smoothstep(350.0, 700.0, ch);
                let dry_ridge = procgen::smoothstep(0.12, 0.35, slope) * (1.0 - moist);
                let broad = 1.0 - conif;
                let weights = [
                    (ARCH_OAK, broad * (1.0 - 0.45 * moist) * (0.35 + 0.65 * low) * (1.0 - 0.6 * beech_stand)),
                    (ARCH_BEECH, broad * (0.12 + 1.1 * beech_stand) * (1.0 - 0.5 * edge)),
                    (ARCH_MAPLE, broad * (0.10 + 0.45 * moist)),
                    (ARCH_BIRCH, broad * 0.14 + edge * 0.9 + conif * 0.12 + thick * broad * 0.2),
                    (ARCH_SPRUCE, conif * (0.35 + 0.75 * moist) * (1.0 - 0.6 * dry_ridge)),
                    (ARCH_PINE, conif * (0.30 + 0.7 * (1.0 - moist)) + dry_ridge * 0.6),
                    (ARCH_SNAG, 0.022 + 0.03 * conif),
                ];
                let total: f32 = weights.iter().map(|x| x.1).sum();
                let mut pick = r2 * total;
                let mut arch = ARCH_OAK;
                for (a, wgt) in weights {
                    if pick < wgt {
                        arch = a;
                        break;
                    }
                    pick -= wgt;
                }
                // second growth form of the common species
                if rnd(0x58) < 0.45 {
                    arch = match arch {
                        ARCH_OAK => ARCH_OAK2,
                        ARCH_BIRCH => ARCH_BIRCH2,
                        ARCH_PINE => ARCH_PINE2,
                        ARCH_SPRUCE => ARCH_SPRUCE2,
                        a => a,
                    };
                }
                // Age structure: stands share an age, thickets and edges are younger, a few veterans.
                let stand_age = f2(7, 10, 2, 0xc3);
                let ind = rnd(0x56);
                let mut scale = 0.62 + 0.38 * stand_age + 0.30 * (ind - 0.5) - 0.20 * thick - 0.15 * edge;
                if ind > 0.94 {
                    scale += 0.28; // veteran
                }
                if ind < 0.10 {
                    scale *= 0.62; // suppressed understorey tree
                }
                out.push(Instance::new(local(0.1), arch, rot, scale.clamp(0.38, 1.5)));
            } else {
                let slope_s = procgen::smoothstep(0.22, 0.6, slope);
                let rocky = procgen::smoothstep(0.55, 0.8, f2(17, 10, 3, 0xd4));
                let forest = procgen::smoothstep(0.1, 0.5, dens);
                let broad = 1.0 - conif;
                let riparian = if body.has_water { 1.0 - procgen::smoothstep(body.sea_level + 1.5, body.sea_level + 7.0, h) } else { 0.0 };
                let clump = |k: i32, n: u32, sd: u32, lo: f32, hi: f32| procgen::smoothstep(lo, hi, f2(k, n, 2, sd));
                let fern_patch = clump(3, 6, 0xe1, 0.42, 0.62);
                let flower_patch = clump(15, 8, 0xe2, 0.56, 0.7);
                let grass_patch = clump(17, 9, 0xe3, 0.4, 0.65);
                // nothing but stones grows on steep ground, on barren worlds or far above the tree line
                let steep = slope > 0.5 || !body.biome.vegetation || ch > body.biome.treeline[1] + 150.0;
                // (archetype, probability, sink into the ground, min scale, max scale)
                let table: [(u32, f32, f32, f32, f32); 13] = [
                    (ARCH_BOULDER, 0.0015 + 0.02 * slope_s + 0.012 * rocky, 0.35, 0.5, 1.5),
                    (ARCH_ROCK, 0.010 + 0.07 * slope_s + 0.05 * rocky, 0.08, 0.5, 2.2),
                    (ARCH_LOG, if steep { 0.0 } else { 0.007 * forest }, 0.0, 0.7, 1.3),
                    (ARCH_STUMP, if steep { 0.0 } else { 0.004 * forest }, 0.0, 0.7, 1.4),
                    (ARCH_FERN, if steep { 0.0 } else { forest * (0.03 + 0.42 * fern_patch) * (0.35 + 0.65 * moist) + riparian * 0.12 }, 0.03, 0.7, 1.5),
                    (ARCH_BUSH, if steep { 0.0 } else { forest * (0.015 + 0.05 * (1.0 - thick)) + edge * 0.16 + (1.0 - forest) * 0.006 }, 0.05, 0.6, 1.4),
                    (ARCH_SAPLING, if steep { 0.0 } else { forest * (0.02 + 0.05 * thick) + edge * 0.05 }, 0.0, 0.5, 1.4),
                    (ARCH_TWIGS, if steep { 0.0 } else { forest * 0.07 }, 0.0, 0.7, 1.6),
                    (ARCH_HERB, if steep { 0.0 } else { forest * broad * 0.10 + (1.0 - forest) * 0.05 }, 0.0, 0.7, 1.5),
                    (ARCH_FLOWER, if steep { 0.0 } else { forest * broad * flower_patch * 0.30 + (1.0 - forest) * flower_patch * 0.06 }, 0.0, 0.8, 1.3),
                    (ARCH_MUSHROOM, if steep { 0.0 } else { forest * moist * 0.03 }, 0.0, 0.7, 1.6),
                    (ARCH_TALLGRASS, if steep { 0.0 } else { (1.0 - forest) * (0.08 + 0.34 * grass_patch) + riparian * 0.25 + edge * 0.1 }, 0.0, 0.7, 1.5),
                    (ARCH_FLOWER2, if steep { 0.0 } else { (1.0 - forest) * flower_patch * 0.22 }, 0.0, 0.8, 1.4),
                ];
                let mut pick = r1;
                for (arch, prob, sink, s0, s1) in table {
                    if pick < prob {
                        let t = r2 * r2 * 0.6 + r2 * 0.4;
                        let scale = s0 + (s1 - s0) * t;
                        out.push(Instance::new(local(sink * scale), arch, rot, scale));
                        break;
                    }
                    pick -= prob;
                }
            }
        }
    }
    out
}
