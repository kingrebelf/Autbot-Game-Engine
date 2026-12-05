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
use crate::treegen::Archetype;
use bytemuck::{Pod, Zeroable};
use crossbeam_channel::{unbounded, Receiver, Sender};
use glam::{DMat3, DVec3, Vec2, Vec3};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const TILE_CAP: usize = 1024;

pub const ARCH_OAK: u32 = 0;
pub const ARCH_BIRCH: u32 = 1;
pub const ARCH_PINE: u32 = 2;
pub const ARCH_SPRUCE: u32 = 3;
pub const ARCH_BUSH: u32 = 4;
pub const ARCH_FERN: u32 = 5;
pub const ARCH_ROCK: u32 = 6;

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
            let n = (2.0 * cfg.radius as f64 / tile_arc).ceil() + 3.0;
            let count = (n * n * 1.2) as u32;
            self.layers.push(Layer { cfg, depth, cells, tile_arc, free: (base..base + count).rev().collect(), resident: HashMap::new() });
            base += count;
        }
        self.extra_slot = base;
        self.total_slots = base + 1;
        self.pending.clear();
        self.data.clear();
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
        self.data.values().map(|v| v.len()).sum()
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
                        self.data.remove(&k);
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
                    if lp.y > ip.y + if inst.arch() == ARCH_ROCK { cr * 1.1 } else { 30.0 } || lp.y + height < ip.y {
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
    pub fn census(&self, p: DVec3, radius: f32) -> [u32; 8] {
        let mut out = [0u32; 8];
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
                        out[(inst.arch() as usize).min(7)] += 1;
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
            if key.layer == 0 {
                if r1 > dens * 0.95 {
                    continue;
                }
                let conif = body.conifer_factor(p, up, h);
                let birch_patch = procgen::fbm3(p, 5, 11, 2, body.seed ^ 0x99) > 0.25;
                let arch = if r2 < conif {
                    if rnd(0x54) < 0.55 { ARCH_SPRUCE } else { ARCH_PINE }
                } else if birch_patch && rnd(0x55) < 0.7 {
                    ARCH_BIRCH
                } else {
                    ARCH_OAK
                };
                let scale = 0.62 + 0.55 * rnd(0x56) + 0.15 * dens;
                out.push(Instance::new(local(0.15), arch, rot, scale));
            } else {
                if body.climate_height(h, up) > body.biome.treeline[1] + 150.0 {
                    continue;
                }
                let rock_chance = 0.012 + 0.08 * procgen::smoothstep(0.25, 0.6, slope);
                if r1 < rock_chance {
                    let scale = 0.4 + 1.6 * r2 * r2;
                    out.push(Instance::new(local(0.25 * scale), ARCH_ROCK, rot, scale));
                    continue;
                }
                if slope > 0.5 {
                    continue;
                }
                let fern_p = 0.55 * dens;
                let bush_p = 0.05 + 0.12 * dens;
                if r2 < fern_p {
                    out.push(Instance::new(local(0.05), ARCH_FERN, rot, 0.7 + 0.7 * r3));
                } else if r2 < fern_p + bush_p {
                    out.push(Instance::new(local(0.1), ARCH_BUSH, rot, 0.6 + 0.9 * r1.max(r3)));
                }
            }
        }
    }
    out
}
