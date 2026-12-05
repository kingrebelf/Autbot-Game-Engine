//! Vegetation streaming. The world is split into tiles per layer; tiles near
//! the camera are generated on worker threads (deterministically from the
//! world seed) and copied into fixed GPU slots. Nothing is stored on disk.

use crate::noise::{self, Stamp, WorldParams};
use crate::treegen::Archetype;
use bytemuck::{Pod, Zeroable};
use crossbeam_channel::{unbounded, Receiver, Sender};
use glam::{Vec2, Vec3};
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
                        if p.y > ip.y + if inst.arch() == ARCH_ROCK { cr * 1.1 } else { 30.0 } || p.y + height < ip.y {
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
    pub fn census(&self, p: Vec3, radius: f32) -> [u32; 8] {
        let mut out = [0u32; 8];
        for tile in self.data.values() {
            for inst in tile.iter() {
                let ip = Vec3::from(inst.pos);
                if Vec2::new(ip.x - p.x, ip.z - p.z).length() <= radius {
                    out[(inst.arch() as usize).min(7)] += 1;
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
            if key.layer == 0 {
                if r1 > dens * 0.95 {
                    continue;
                }
                let conif = noise::conifer_factor(p, h, w);
                let birch_patch = noise::fbm(p / 400.0, 2, w.seed ^ 0x99) > 0.25;
                let arch = if r2 < conif {
                    if noise::hashf(gx, gz, seed ^ 0x54) < 0.55 { ARCH_SPRUCE } else { ARCH_PINE }
                } else if birch_patch && noise::hashf(gx, gz, seed ^ 0x55) < 0.7 {
                    ARCH_BIRCH
                } else {
                    ARCH_OAK
                };
                let scale = 0.62 + 0.55 * noise::hashf(gx, gz, seed ^ 0x56) + 0.15 * dens;
                out.push(Instance::new(Vec3::new(p.x, h - 0.15, p.y), arch, rot, scale));
            } else {
                let rock_chance = 0.012 + 0.08 * noise::smoothstep(0.25, 0.6, slope);
                if r1 < rock_chance {
                    let scale = 0.4 + 1.6 * r2 * r2;
                    out.push(Instance::new(Vec3::new(p.x, h - 0.25 * scale, p.y), ARCH_ROCK, rot, scale));
                    continue;
                }
                if slope > 0.5 {
                    continue;
                }
                let fern_p = 0.55 * dens;
                let bush_p = 0.05 + 0.12 * dens;
                if r2 < fern_p {
                    out.push(Instance::new(Vec3::new(p.x, h - 0.05, p.y), ARCH_FERN, rot, 0.7 + 0.7 * r3));
                } else if r2 < fern_p + bush_p {
                    out.push(Instance::new(Vec3::new(p.x, h - 0.1, p.y), ARCH_BUSH, rot, 0.6 + 0.9 * r1.max(r3)));
                }
            }
        }
    }
    out
}
