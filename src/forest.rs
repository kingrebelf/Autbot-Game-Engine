//! Vegetation streaming. The world is split into tiles per layer; tiles near
//! the camera are generated on worker threads (deterministically from the
//! world seed) and copied into fixed GPU slots. Nothing is stored on disk.

use crate::noise::{self, Stamp, WorldParams};
use bytemuck::{Pod, Zeroable};
use crossbeam_channel::{unbounded, Receiver, Sender};
use glam::{Vec2, Vec3};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const TILE_CAP: usize = 1024;

pub use crate::treegen::{ARCH_BOULDER, ARCH_ROCK};
use crate::treegen::*;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Instance {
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

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TileKey {
    pub layer: u8,
    pub x: i32,
    pub z: i32,
}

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
    slot_base: u32,
    slot_count: u32,
    free: Vec<u32>,
    resident: HashMap<(i32, i32), u32>,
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
    /// Running total of resident instances (kept in step with `data`).
    instance_total: usize,
    /// Camera position at the last evict/request scan; None forces a scan.
    last_scan: Option<Vec3>,
}

impl Forest {
    pub fn new(tree_radius: f32, ground_radius: f32, archs: &[Archetype]) -> Self {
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
            instance_total: 0,
            last_scan: None,
        };
        f.configure(tree_radius, ground_radius);
        f
    }

    pub fn slots_for(cfg: &LayerCfg) -> u32 {
        let n = (2.0 * cfg.radius / cfg.tile_size).ceil() as u32 + 3;
        n * n
    }

    pub fn configure(&mut self, tree_radius: f32, ground_radius: f32) {
        let cfgs = [
            LayerCfg { tile_size: 128.0, cell: 4.2, radius: tree_radius },
            LayerCfg { tile_size: 64.0, cell: 2.1, radius: ground_radius },
        ];
        self.layers.clear();
        let mut base = 0;
        for cfg in cfgs {
            let n = Self::slots_for(&cfg);
            self.layers.push(Layer { cfg, slot_base: base, slot_count: n, free: (base..base + n).rev().collect(), resident: HashMap::new() });
            base += n;
        }
        self.extra_slot = base;
        self.total_slots = base + 1;
        self.pending.clear();
        self.data.clear();
        self.instance_total = 0;
        self.last_scan = None;
        self.version += 1;
        self.cleared_slots = (0..base).collect();
    }

    pub fn layer_radius(&self, layer: usize) -> f32 {
        self.layers[layer].cfg.radius
    }

    /// Throw away all generated tiles (e.g. after a terrain edit).
    pub fn invalidate(&mut self) {
        for l in &mut self.layers {
            for (_, slot) in l.resident.drain() {
                l.free.push(slot);
                self.cleared_slots.push(slot);
            }
        }
        self.data.clear();
        self.instance_total = 0;
        self.last_scan = None;
        self.pending.clear();
        self.version += 1;
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    pub fn resident_tiles(&self) -> usize {
        self.layers.iter().map(|l| l.resident.len()).sum()
    }

    pub fn instance_count(&self) -> usize {
        self.instance_total
    }

    /// Request/evict tiles around `cam` and collect finished tiles for upload.
    pub fn update(&mut self, cam: Vec3, world: WorldParams, stamps: &Arc<Vec<Stamp>>, max_uploads: usize) -> Vec<Upload> {
        let mut uploads = vec![];
        // 1. receive finished tiles
        while uploads.len() < max_uploads {
            let Ok(res) = self.rx.try_recv() else { break };
            self.pending.remove(&res.key);
            if res.version != self.version {
                self.last_scan = None;
                continue;
            }
            let layer = &mut self.layers[res.key.layer as usize];
            let ts = layer.cfg.tile_size;
            let center = Vec2::new((res.key.x as f32 + 0.5) * ts, (res.key.z as f32 + 0.5) * ts);
            if center.distance(Vec2::new(cam.x, cam.z)) > layer.cfg.radius + ts * 1.5 {
                continue;
            }
            if layer.resident.contains_key(&(res.key.x, res.key.z)) {
                continue;
            }
            let Some(slot) = layer.free.pop() else {
                self.last_scan = None; // ask again once a slot is free
                continue;
            };
            layer.resident.insert((res.key.x, res.key.z), slot);
            self.instance_total += res.instances.len();
            let arc = Arc::new(res.instances);
            self.data.insert(res.key, arc.clone());
            uploads.push(Upload { slot, instances: arc });
            self.stats_generated += 1;
        }
        // The scans below walk every tile in range. The set of wanted tiles only changes when
        // the camera has moved a little, so skip them otherwise (matters at long view distances).
        let step = self.layers.iter().map(|l| l.cfg.tile_size).fold(f32::MAX, f32::min) / 8.0;
        if self.last_scan.is_some_and(|p| p.distance(cam) < step) {
            return uploads;
        }
        self.last_scan = Some(cam);
        // 2. evict far tiles
        for (li, layer) in self.layers.iter_mut().enumerate() {
            let ts = layer.cfg.tile_size;
            let r = layer.cfg.radius + ts * 1.5;
            let mut evict = vec![];
            for (&(x, z), &slot) in layer.resident.iter() {
                let c = Vec2::new((x as f32 + 0.5) * ts, (z as f32 + 0.5) * ts);
                if c.distance(Vec2::new(cam.x, cam.z)) > r {
                    evict.push((x, z, slot));
                }
            }
            for (x, z, slot) in evict {
                layer.resident.remove(&(x, z));
                layer.free.push(slot);
                self.cleared_slots.push(slot);
                if let Some(old) = self.data.remove(&TileKey { layer: li as u8, x, z }) {
                    self.instance_total -= old.len();
                }
            }
        }
        // 3. request missing tiles, nearest first
        let max_pending: usize = 96;
        let mut wanted: Vec<(f32, TileKey)> = vec![];
        for (li, layer) in self.layers.iter().enumerate() {
            let ts = layer.cfg.tile_size;
            let r = layer.cfg.radius;
            let cx = (cam.x / ts).floor() as i32;
            let cz = (cam.z / ts).floor() as i32;
            let n = (r / ts).ceil() as i32 + 1;
            for z in cz - n..=cz + n {
                for x in cx - n..=cx + n {
                    let c = Vec2::new((x as f32 + 0.5) * ts, (z as f32 + 0.5) * ts);
                    let d = c.distance(Vec2::new(cam.x, cam.z)) - ts * 0.71;
                    if d > r {
                        continue;
                    }
                    let key = TileKey { layer: li as u8, x, z };
                    if layer.resident.contains_key(&(x, z)) || self.pending.contains(&key) {
                        continue;
                    }
                    // ground cover is cheap to see; prioritise it slightly
                    wanted.push((d * if li == 1 { 0.5 } else { 1.0 }, key));
                }
            }
        }
        let budget = max_pending.saturating_sub(self.pending.len());
        if wanted.len() > budget {
            self.last_scan = None; // more to request than fits: scan again next frame
            // only the nearest `budget` are needed: avoid sorting a long backlog every frame
            if budget > 0 {
                wanted.select_nth_unstable_by(budget - 1, |a, b| a.0.total_cmp(&b.0));
            }
            wanted.truncate(budget);
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, key) in wanted.into_iter().take(budget) {
            self.pending.insert(key);
            let tx = self.tx.clone();
            let version = self.version;
            let cfg = &self.layers[key.layer as usize].cfg;
            let (ts, cell) = (cfg.tile_size, cfg.cell);
            let stamps = stamps.clone();
            rayon::spawn(move || {
                let instances = generate_tile(key, ts, cell, &world, &stamps);
                let _ = tx.send(TileResult { key, version, instances });
            });
        }
        uploads
    }

    /// Push the circle (pos, radius) out of tree trunks and rocks.
    pub fn collide(&self, pos: Vec3, radius: f32, height: f32) -> Vec3 {
        let mut p = pos;
        for inst in self.extra.iter() {
            let cr = self.collision_radius.get(inst.arch() as usize).copied().unwrap_or(0.0) * inst.scale();
            let ip = Vec3::from(inst.pos);
            let d = Vec2::new(p.x - ip.x, p.z - ip.z);
            let l = d.length();
            if cr > 0.0 && l < cr + radius && l > 1e-4 && p.y < ip.y + 30.0 && p.y + height > ip.y {
                let push = d / l * (cr + radius - l);
                p.x += push.x;
                p.z += push.y;
            }
        }
        for (li, ts) in [(0u8, 128.0f32), (1u8, 64.0f32)] {
            let tx = (p.x / ts).floor() as i32;
            let tz = (p.z / ts).floor() as i32;
            for z in tz - 1..=tz + 1 {
                for x in tx - 1..=tx + 1 {
                    let Some(tile) = self.data.get(&TileKey { layer: li, x, z }) else { continue };
                    for inst in tile.iter() {
                        let cr = self.collision_radius.get(inst.arch() as usize).copied().unwrap_or(0.0) * inst.scale();
                        if cr <= 0.0 {
                            continue;
                        }
                        let ip = Vec3::from(inst.pos);
                        if p.y > ip.y + if inst.arch() == ARCH_ROCK || inst.arch() == ARCH_BOULDER || inst.arch() == ARCH_STUMP { cr * 1.1 } else { 30.0 } || p.y + height < ip.y {
                            continue;
                        }
                        let d = Vec2::new(p.x - ip.x, p.z - ip.z);
                        let min = cr + radius;
                        let l = d.length();
                        if l < min && l > 1e-4 {
                            let push = d / l * (min - l);
                            p.x += push.x;
                            p.z += push.y;
                        }
                    }
                }
            }
        }
        p
    }

    /// Count instances of each archetype within `radius` of `p` (for agents).
    pub fn census(&self, p: Vec3, radius: f32) -> [u32; 32] {
        let mut out = [0u32; 32];
        for tile in self.data.values() {
            for inst in tile.iter() {
                let ip = Vec3::from(inst.pos);
                if Vec2::new(ip.x - p.x, ip.z - p.z).length() <= radius {
                    out[(inst.arch() as usize).min(31)] += 1;
                }
            }
        }
        out
    }
}

fn cleared(p: Vec2, stamps: &[Stamp]) -> bool {
    stamps.iter().any(|s| (s.kind >= 1.5 || s.kind < 0.5) && (p - Vec2::new(s.x, s.z)).length() < s.radius + if s.kind >= 1.5 { 0.0 } else { s.falloff * 0.5 })
}

pub fn generate_tile(key: TileKey, ts: f32, cell: f32, w: &WorldParams, stamps: &[Stamp]) -> Vec<Instance> {
    let mut out = Vec::with_capacity(TILE_CAP / 2);
    let origin = Vec2::new(key.x as f32 * ts, key.z as f32 * ts);
    let n = (ts / cell).floor() as i32;
    let seed = w.seed ^ (key.layer as u32 * 0x9e37);
    let gx0 = (origin.x / cell).round() as i32;
    let gz0 = (origin.y / cell).round() as i32;
    for j in 0..n {
        for i in 0..n {
            if out.len() >= TILE_CAP {
                return out;
            }
            let (gx, gz) = (gx0 + i, gz0 + j);
            let h0 = noise::hash2(gx, gz, seed);
            let jx = (h0 & 0xffff) as f32 / 65535.0;
            let jz = (h0 >> 16) as f32 / 65535.0;
            let p = Vec2::new((gx as f32 + jx) * cell, (gz as f32 + jz) * cell);
            let r1 = noise::hashf(gx, gz, seed ^ 0x51);
            let r2 = noise::hashf(gx, gz, seed ^ 0x52);
            let r3 = noise::hashf(gx, gz, seed ^ 0x53);
            // cheap early-out before height evaluation
            let half = w.size * 0.5;
            if p.x.abs() > half || p.y.abs() > half {
                continue;
            }
            if key.layer == 0 {
                // pre-test density with a coarse estimate to skip empty areas fast
                let n0 = noise::fbm(p / 1700.0 + Vec2::splat(3.1), 4, w.seed ^ 0x77) * 0.5 + 0.5;
                if noise::smoothstep(0.30, 0.52, n0) < r1 * 0.95 {
                    continue;
                }
            }
            let h = noise::terrain_height(p, w, stamps);
            if h < w.water_level + 0.5 {
                continue;
            }
            let nrm = noise::terrain_normal(p, w, stamps, 1.0);
            let slope = 1.0 - nrm.y;
            let dens = noise::forest_density(p, h, slope, w);
            if cleared(p, stamps) {
                continue;
            }
            let rot = r3;
            let rnd = |k: u32| noise::hashf(gx, gz, seed ^ k);
            // --- biome fields (see also terrain.wgsl, which uses the same moisture noise)
            let moist = (noise::fbm(p / 310.0 + Vec2::splat(5.7), 3, w.seed ^ 0xa1) * 0.6 + 0.5 + (1.0 - noise::smoothstep(w.water_level + 1.0, w.water_level + 14.0, h)) * 0.6).clamp(0.0, 1.0);
            let conif = noise::conifer_factor(p, h, w);
            let thick = noise::smoothstep(0.38, 0.68, noise::fbm(p / 95.0 + Vec2::splat(13.0), 2, w.seed ^ 0xb2) * 0.5 + 0.5);
            let edge = noise::smoothstep(0.02, 0.2, dens) * (1.0 - noise::smoothstep(0.3, 0.75, dens));
            if key.layer == 0 {
                // Stand density: open mature stands (trees ~8 m apart) to young thickets (~4.5 m).
                let stand = dens * (0.26 + 0.6 * thick) * (1.0 - 0.35 * edge);
                if r1 > stand {
                    continue;
                }
                let beech_stand = noise::smoothstep(0.45, 0.65, noise::fbm(p / 420.0 + Vec2::splat(31.0), 2, w.seed ^ 0x99) * 0.5 + 0.5);
                let low = 1.0 - noise::smoothstep(350.0, 700.0, h);
                let dry_ridge = noise::smoothstep(0.12, 0.35, slope) * (1.0 - moist);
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
                if rnd(0x57) < 0.45 {
                    arch = match arch {
                        ARCH_OAK => ARCH_OAK2,
                        ARCH_BIRCH => ARCH_BIRCH2,
                        ARCH_PINE => ARCH_PINE2,
                        ARCH_SPRUCE => ARCH_SPRUCE2,
                        a => a,
                    };
                }
                // Age structure: stands share an age, thickets and edges are younger, a few veterans.
                let stand_age = noise::fbm(p / 150.0 + Vec2::splat(77.0), 2, w.seed ^ 0xc3) * 0.5 + 0.5;
                let ind = rnd(0x56);
                let mut scale = 0.62 + 0.38 * stand_age + 0.30 * (ind - 0.5) - 0.20 * thick - 0.15 * edge;
                if ind > 0.94 {
                    scale += 0.28; // veteran
                }
                if ind < 0.10 {
                    scale *= 0.62; // suppressed understorey tree
                }
                out.push(Instance::new(Vec3::new(p.x, h - 0.1, p.y), arch, rot, scale.clamp(0.38, 1.5)));
            } else {
                let slope_s = noise::smoothstep(0.22, 0.6, slope);
                let rocky = noise::smoothstep(0.55, 0.8, noise::fbm(p / 60.0 + Vec2::splat(3.0), 3, w.seed ^ 0xd4) * 0.5 + 0.5);
                let forest = noise::smoothstep(0.1, 0.5, dens);
                let broad = 1.0 - conif;
                let riparian = 1.0 - noise::smoothstep(w.water_level + 1.5, w.water_level + 7.0, h);
                let clump = |scale: f32, k: u32, lo: f32, hi: f32| noise::smoothstep(lo, hi, noise::fbm(p / scale + Vec2::splat(k as f32), 2, w.seed ^ k) * 0.5 + 0.5);
                let fern_patch = clump(22.0, 0xe1, 0.42, 0.62);
                let flower_patch = clump(17.0, 0xe2, 0.56, 0.7);
                let grass_patch = clump(30.0, 0xe3, 0.4, 0.65);
                let steep = slope > 0.5;
                // (archetype, probability, y offset, min scale, max scale)
                let table: [(u32, f32, f32, f32, f32); 14] = [
                    (ARCH_BOULDER, 0.0015 + 0.02 * slope_s + 0.012 * rocky, -0.35, 0.5, 1.5),
                    (ARCH_ROCK, 0.010 + 0.07 * slope_s + 0.05 * rocky, -0.08, 0.5, 2.2),
                    (ARCH_LOG, if steep { 0.0 } else { 0.007 * forest }, 0.0, 0.7, 1.3),
                    (ARCH_STUMP, if steep { 0.0 } else { 0.004 * forest }, 0.0, 0.7, 1.4),
                    (ARCH_FERN, if steep { 0.0 } else { forest * (0.03 + 0.42 * fern_patch) * (0.35 + 0.65 * moist) + riparian * 0.12 }, -0.03, 0.7, 1.5),
                    (ARCH_BUSH, if steep { 0.0 } else { forest * (0.015 + 0.05 * (1.0 - thick)) + edge * 0.16 + (1.0 - forest) * 0.006 }, -0.05, 0.6, 1.4),
                    (ARCH_SAPLING, if steep { 0.0 } else { forest * (0.02 + 0.05 * thick) + edge * 0.05 }, 0.0, 0.5, 1.4),
                    (ARCH_TWIGS, if steep { 0.0 } else { forest * 0.07 }, 0.0, 0.7, 1.6),
                    (ARCH_HERB, if steep { 0.0 } else { forest * broad * 0.10 + (1.0 - forest) * 0.05 }, 0.0, 0.7, 1.5),
                    (ARCH_FLOWER, if steep { 0.0 } else { forest * broad * flower_patch * 0.30 + (1.0 - forest) * flower_patch * 0.06 }, 0.0, 0.8, 1.3),
                    (ARCH_MUSHROOM, if steep { 0.0 } else { forest * moist * 0.03 }, 0.0, 0.7, 1.6),
                    (ARCH_TALLGRASS, if steep { 0.0 } else { (1.0 - forest) * (0.08 + 0.34 * grass_patch) + riparian * 0.25 + edge * 0.1 }, 0.0, 0.7, 1.5),
                    (ARCH_FLOWER2, if steep { 0.0 } else { (1.0 - forest) * flower_patch * 0.22 }, 0.0, 0.8, 1.4),
                    (ARCH_SNAG, 0.0, 0.0, 1.0, 1.0),
                ];
                let mut pick = r1;
                for (arch, prob, dy, s0, s1) in table {
                    if pick < prob {
                        let t = r2 * r2 * 0.6 + r2 * 0.4;
                        let scale = s0 + (s1 - s0) * t;
                        out.push(Instance::new(Vec3::new(p.x, h + dy * scale, p.y), arch, rot, scale));
                        break;
                    }
                    pick -= prob;
                }
            }
        }
    }
    out
}
