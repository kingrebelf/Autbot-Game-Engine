//! Vegetation streaming on a planet. Each layer splits the cube-sphere faces
//! into tiles (face + cell at a fixed quadtree depth); tiles near the camera
//! are generated on worker threads (deterministically from the body's seed)
//! and copied into fixed GPU slots. Nothing is stored on disk.
//!
//! Instances are stored in their tile's local frame (origin at the tile centre
//! on the datum sphere, +Y = local up), so positions stay small f32 values on
//! a planet of any size and trees stand along the local up vector. The
//! renderer gets one camera-relative transform per tile each frame.

use crate::procgen::{self, BodyData, Stamps, WPos};
use crate::terrain::{cube_dir, face_arc, FACES};
use bytemuck::{Pod, Zeroable};
use crossbeam_channel::{unbounded, Receiver, Sender};
use glam::{DMat3, DVec3, IVec2, Vec2, Vec3};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

pub const TILE_CAP: usize = 1024;
/// The plants within this many metres are what a start waits for; those beyond grow on while one plays.
pub const NEAR: f64 = 2500.0;
/// Slots for the trees that stand as entities (planted by towns, agents and people): 32,768 of them. (With one slot, a
/// city's streets and parks showed 1,024 trees, whichever came first in the list.)
pub const EXTRA_SLOTS: u32 = 32;
/// Slots for loose vegetation (felled trees while they fall and lie whole): one instance
/// each, with a transform of its own so a trunk can turn to any angle (see destruction.rs).
pub const LOOSE_SLOTS: u32 = 32;

/// A change to one generated instance, found by its tile and its quantised position
/// (see `qpos`). Kept by destruction.rs and applied whenever the tile is generated.
#[derive(Clone, Debug, Default)]
pub struct InstEdit {
    /// the archetype that stood there (a regenerated tile with something else there is left alone)
    pub arch: u32,
    /// what stands there now (a stump); None = nothing
    pub replace: Option<Instance>,
    /// what was added near it (logs)
    pub adds: Vec<Instance>,
}

/// Quantised position of an instance in its tile (5 cm steps): the key of an `InstEdit`.
pub fn qpos(p: [f32; 3]) -> [i32; 2] {
    [(p[0] * 20.0).round() as i32, (p[2] * 20.0).round() as i32]
}

pub use crate::treegen::{ARCH_BOULDER, ARCH_ROCK};
use crate::treegen::{ARCH_BUNCHGRASS, ARCH_FROSTBLOCK, ARCH_SAGEBRUSH};
use crate::treegen::*;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Instance {
    /// position in the tile's local frame
    pub pos: [f32; 3],
    /// arch 0-5, yaw 6-11, ground tilt x 12-18, tilt z 19-25, scale 26-31.
    /// Every reader must agree: `cull.wgsl`, `veg.wgsl` and the accessors below.
    pub packed: u32,
}

/// Tilt is stored as the ground normal's (x, z) / y in the tile frame, i.e. the
/// tangent of the slope along each axis, in steps of `TILT_STEP` (zero is
/// exact). The worst-case error of half a step lifts the end of a 4 m log by 2 cm.
pub const TILT_STEP: f32 = 0.02;
pub const TILT_MAX: f32 = 63.0 * TILT_STEP;
/// Scale is logarithmic: 64 steps from 0.25 to 4 (4.5 % apart).
pub const SCALE_MIN: f32 = 0.25;
pub const YAW_STEPS: f32 = 64.0;

impl Instance {
    /// Upright instance (no ground tilt).
    pub fn new(pos: Vec3, arch: u32, rot01: f32, scale: f32) -> Self {
        Self::tilted(pos, arch, rot01, scale, Vec2::ZERO)
    }
    /// `tilt` = ground normal (x, z) / y in the tile frame. Props rotate onto that
    /// plane, upright plants only shear their base to it (see veg.wgsl).
    pub fn tilted(pos: Vec3, arch: u32, rot01: f32, scale: f32, tilt: Vec2) -> Self {
        let r = ((rot01.rem_euclid(1.0) * YAW_STEPS) as u32).min(63);
        // (an odd heading marks a stone worn by a river, see `worn`)
        let r = if arch == ARCH_ROCK || arch == crate::treegen::ARCH_PEBBLES { r & !1 } else { r };
        let q = |t: f32| ((t.clamp(-TILT_MAX, TILT_MAX) / TILT_STEP).round() as i32 + 64) as u32 & 0x7f;
        Instance { pos: pos.to_array(), packed: (arch & 0x3f) | (r << 6) | (q(tilt.x) << 12) | (q(tilt.y) << 19) | (Self::scale_code(scale) << 26) }
    }
    /// The same stone or pebbles as a river leaves them: worn round, of all colours, wet at the foot. (The format has no
    /// bit to spare, so the last one of the heading says it; stones and pebbles elsewhere never have it set.)
    pub fn worn(self) -> Self {
        Instance { packed: self.packed | 1 << 6, ..self }
    }
    /// Notes how high the water stands over the foot of a stone in a river, metres (-0.6 to 1.2, negative: below it), in
    /// the last eight bits of its height, which are worth less than a millimetre. The shader wets it up to there.
    pub fn in_water(mut self, level: f32) -> Self {
        let code = ((level + 0.6) * (255.0 / 1.8)).round().clamp(0.0, 255.0) as u32;
        self.pos[1] = f32::from_bits(self.pos[1].to_bits() & !0xff | code);
        self
    }
    pub fn is_worn(&self) -> bool {
        matches!(self.arch(), ARCH_ROCK | crate::treegen::ARCH_PEBBLES) && self.packed & 1 << 6 != 0
    }
    fn scale_code(scale: f32) -> u32 {
        ((scale.max(SCALE_MIN) / SCALE_MIN).log2() * 15.75).round().clamp(0.0, 63.0) as u32
    }
    /// The scale an instance will actually get after quantisation.
    pub fn quantize_scale(scale: f32) -> f32 {
        SCALE_MIN * (Self::scale_code(scale) as f32 / 15.75).exp2()
    }
    /// The yaw (0..1) an instance will actually get after quantisation.
    pub fn quantize_yaw(rot01: f32) -> f32 {
        ((rot01.rem_euclid(1.0) * YAW_STEPS) as u32).min(63) as f32 / YAW_STEPS
    }
    pub fn arch(&self) -> u32 {
        self.packed & 0x3f
    }
    pub fn scale(&self) -> f32 {
        SCALE_MIN * ((self.packed >> 26) as f32 / 15.75).exp2()
    }
    pub fn yaw(&self) -> f32 {
        ((self.packed >> 6) & 0x3f) as f32 / YAW_STEPS * std::f32::consts::TAU
    }
    pub fn tilt(&self) -> Vec2 {
        Vec2::new((((self.packed >> 12) & 0x7f) as f32 - 64.0) * TILT_STEP, (((self.packed >> 19) & 0x7f) as f32 - 64.0) * TILT_STEP)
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

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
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
    /// the highest water level met in the tile (local y; NaN: none, or not known): the shed leaves of a tree on
    /// a shore keep out of the water (veg.wgsl, TileAux d)
    pub water: f64,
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
    /// `Forest::edit_no` when it was asked for
    edit_no: u64,
    instances: Vec<Instance>,
    water: f64,
    climate: Option<[f32; 16]>,
}

pub struct Upload {
    pub slot: u32,
    pub instances: Arc<Vec<Instance>>,
}

type TileHash = std::hash::BuildHasherDefault<crate::terrain::NodeHasher>;
type TileMap<T> = HashMap<TileKey, T, TileHash>;

struct Layer {
    cfg: LayerCfg,
    /// tiles per face edge = 2^depth
    depth: u32,
    /// lattice cells per tile edge
    cells: u32,
    tile_arc: f64,
    free: Vec<u32>,
    resident: TileMap<(u32, TileGeo)>,
}

/// Forest version and state of the terrain edits a tile was made with, and the tile without its edits.
type Asked = ((u64, u64), Arc<Vec<Instance>>);
/// Tiles near a terrain edit are grown again while fewer than this many are being made.
const STALE_PENDING: usize = 8;
/// How far beyond a terrain edit's reach the plants may depend on it: the large rocks that neighbours keep clear of
/// (17 m), the slope they are measured on, and the arches and sea stacks trees make room for (300 m).
const EDIT_MARGIN: f64 = 300.0;
/// Tiles kept that were asked for but are not loaded.
const ASKED_MAX: usize = 256;

fn keep_asked(asked: &Mutex<TileMap<Asked>>, key: TileKey, stamp: (u64, u64), v: &Arc<Vec<Instance>>) {
    let mut m = asked.lock().unwrap_or_else(|p| p.into_inner());
    if m.len() >= ASKED_MAX {
        m.clear();
    }
    m.insert(key, (stamp, v.clone()));
}

pub struct Forest {
    layers: Vec<Layer>,
    asked: Arc<Mutex<TileMap<Asked>>>,
    /// Those being made on other threads (`tile_soon`).
    making: Arc<Mutex<HashSet<TileKey, TileHash>>>,
    pending: HashSet<TileKey, TileHash>,
    /// Tiles near a terrain edit (`edited`) and the number of the last edit near each: one grown on older ground is
    /// drawn until the new one comes, but is not an answer to anybody who asks what stands there.
    stale: TileMap<u64>,
    edit_no: u64,
    tx: Sender<TileResult>,
    rx: Receiver<TileResult>,
    pub version: u64,
    pub data: TileMap<Arc<Vec<Instance>>>,
    /// The climate (`engine::tile_climate`) of the tiles that arrived since the engine last took them, by slot:
    /// (slot, tile origin, climate). Worked out with the tile, off the frame's thread.
    pub climates: Vec<(u32, DVec3, [f32; 16])>,
    /// The same as `version` for the pool jobs: one for an older version has nothing to do.
    newest: Arc<std::sync::atomic::AtomicU64>,
    pub collision_radius: Vec<f32>,
    pub total_slots: u32,
    pub cleared_slots: Vec<u32>,
    pub stats_generated: u64,
    /// Trees that stand as entities (`tree:*`), as last handed in; see `set_extra`.
    extra: Vec<Instance>,
    /// what each of the `EXTRA_SLOTS` holds on the GPU (none: not known, to be sent)
    extra_sent: Vec<Option<Vec<Instance>>>,
    /// with more trees than there is room for: the area whose nearest trees are shown
    extra_near: IVec2,
    /// first of the `EXTRA_SLOTS`
    pub extra_slot: u32,
    /// first of the `LOOSE_SLOTS` loose slots
    pub loose_base: u32,
    /// Changes to generated instances on this body (felled trees), by tile.
    pub edits: HashMap<TileKey, HashMap<[i32; 2], InstEdit>>,
    /// Tile uploads made outside streaming (a tile patched in place), sent with the next `update`.
    pub queued: Vec<Upload>,
    radius: f64,
    last_scan: Option<DVec3>,
    /// Where the last scan was made (the point of the datum sphere under the camera) if every tile it found missing
    /// has been asked for and none was dropped since: the tiles well inside its range need no look in the next one.
    known: Option<DVec3>,
    /// Running total of resident instances (kept in step with `data`).
    instance_total: usize,
    wanted: Vec<(f32, TileKey)>,
}

pub fn tile_geo(face: usize, depth: u32, x: u32, y: u32, radius: f64) -> TileGeo {
    let s = 2.0 / (1u64 << depth) as f64;
    let up = cube_dir(face, -1.0 + (x as f64 + 0.5) * s, -1.0 + (y as f64 + 0.5) * s);
    let fu = FACES[face].1;
    let ex = (fu - up * fu.dot(up)).normalize();
    TileGeo { origin: up * radius, frame: DMat3::from_cols(ex, up, ex.cross(up)), water: f64::NAN }
}

impl Forest {
    pub fn new(tree_radius: f32, ground_radius: f32, body_radius: f64, archs: &[Archetype]) -> Self {
        let (tx, rx) = unbounded();
        let mut f = Forest {
            layers: vec![],
            asked: Default::default(),
            making: Default::default(),
            pending: HashSet::default(),
            stale: HashMap::default(),
            edit_no: 0,
            tx,
            rx,
            version: 1,
            newest: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            data: HashMap::default(),
            climates: vec![],
            collision_radius: archs.iter().map(|a| a.collision_radius).collect(),
            total_slots: 0,
            cleared_slots: vec![],
            stats_generated: 0,
            extra: vec![],
            extra_sent: vec![],
            extra_near: IVec2::ZERO,
            extra_slot: 0,
            loose_base: 0,
            edits: HashMap::new(),
            queued: vec![],
            radius: body_radius,
            last_scan: None,
            known: None,
            instance_total: 0,
            wanted: vec![],
        };
        f.configure(tree_radius, ground_radius, body_radius);
        f
    }

    /// (Re)build the layers for the given view distances and planet radius.
    pub fn configure(&mut self, tree_radius: f32, ground_radius: f32, body_radius: f64) {
        let cfgs = [
            LayerCfg { tile_size: TREE_TILE as f32, cell: TREE_CELL as f32, radius: tree_radius },
            LayerCfg { tile_size: GROUND_TILE as f32, cell: GROUND_CELL as f32, radius: ground_radius },
            // fine litter around the camera: leaves, cones, pebbles, moss cushions, grass tufts
            LayerCfg { tile_size: LITTER_TILE as f32, cell: LITTER_CELL as f32, radius: litter_radius(ground_radius) },
        ];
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
            self.layers.push(Layer { cfg, depth, cells, tile_arc, free: (base..base + count).rev().collect(), resident: HashMap::default() });
            base += count;
        }
        self.extra_slot = base;
        self.loose_base = base + EXTRA_SLOTS;
        self.total_slots = base + EXTRA_SLOTS + LOOSE_SLOTS;
        self.forget_extra();
        self.pending.clear();
        self.stale.clear();
        self.data.clear();
        self.instance_total = 0;
        self.last_scan = None;
        self.known = None;
        self.version += 1;
        self.newest.store(self.version, std::sync::atomic::Ordering::Relaxed);
        self.cleared_slots = (0..base).collect();
        self.last_scan = None;
        self.wanted.clear();
    }

    /// All trees that stand as entities are sent again with the next `set_extra`.
    pub fn forget_extra(&mut self) {
        self.extra.clear();
        self.extra_sent = vec![None; EXTRA_SLOTS as usize];
    }

    /// The trees that stand as entities, in the frame of the site, every frame; `eye` is the camera there. Gives the slots
    /// that changed. Neighbours share a slot, so that a slot out of sight is passed over as a whole.
    pub fn set_extra(&mut self, trees: Vec<Instance>, eye: Vec3) -> Vec<Upload> {
        const ROOM: usize = EXTRA_SLOTS as usize * TILE_CAP;
        let same = |a: &[Instance], b: &[Instance]| a.len() == b.len() && bytemuck::cast_slice::<_, u8>(a) == bytemuck::cast_slice::<_, u8>(b);
        let near = if trees.len() > ROOM { (Vec2::new(eye.x, eye.z) / 64.0).floor().as_ivec2() } else { IVec2::ZERO };
        if same(&trees, &self.extra) && near == self.extra_near && self.extra_sent.iter().all(|s| s.is_some()) {
            return vec![];
        }
        let mut show = trees.clone();
        (self.extra, self.extra_near) = (trees, near);
        if show.len() > ROOM {
            show.select_nth_unstable_by(ROOM, |a, b| Vec3::from(a.pos).distance_squared(eye).total_cmp(&Vec3::from(b.pos).distance_squared(eye)));
            show.truncate(ROOM);
        }
        // (cells of 64 m along a curve that keeps neighbours together)
        let spread = |v: f32| {
            let v = ((v / 64.0).floor() as i32).clamp(-32768, 32767) + 32768;
            (0..16).fold(0u32, |m, b| m | ((v as u32 >> b) & 1) << (2 * b))
        };
        show.sort_by_cached_key(|t| (spread(t.pos[0]) | spread(t.pos[2]) << 1, t.pos[0].to_bits(), t.pos[2].to_bits(), t.packed));
        let mut parts = show.chunks(TILE_CAP);
        let mut out = vec![];
        for (i, sent) in self.extra_sent.iter_mut().enumerate() {
            let part = parts.next().unwrap_or(&[]);
            if !sent.as_ref().is_some_and(|s| same(s, part)) {
                *sent = Some(part.to_vec());
                out.push(Upload { slot: self.extra_slot + i as u32, instances: Arc::new(part.to_vec()) });
            }
        }
        out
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
        self.stale.clear();
        self.instance_total = 0;
        self.last_scan = None;
        self.known = None;
        self.pending.clear();
        self.version += 1;
        self.newest.store(self.version, std::sync::atomic::Ordering::Relaxed);
        self.last_scan = None;
        self.wanted.clear();
    }

    /// The ground changed within `reach` metres of `at` (body frame, on the datum sphere): grow the tiles near it
    /// again, each drawn as it was until the new one is there. The rest of the land keeps its plants: throwing all
    /// of them away (`invalidate`) emptied the woods to the horizon for one spadeful of earth.
    pub fn edited(&mut self, at: DVec3, reach: f64) {
        self.edit_no += 1;
        let (no, r) = (self.edit_no, reach + EDIT_MARGIN);
        for (li, l) in self.layers.iter().enumerate() {
            // (a tile's corners are at most 0.71 of its side from its middle, and a little more where the cube bends)
            let near = r + l.tile_arc * 0.8;
            let hit = |g: &TileGeo| g.origin.distance_squared(at) < near * near;
            let resident = l.resident.iter().filter(|(_, (_, g))| hit(g)).map(|(k, _)| *k);
            let asked = self.pending.iter().filter(|k| k.layer as usize == li && hit(&tile_geo(k.face as usize, l.depth, k.x, k.y, self.radius))).copied();
            self.stale.extend(resident.chain(asked).map(|k| (k, no)));
        }
    }

    /// Is this tile waiting to be grown again after a terrain edit?
    pub fn is_stale(&self, key: TileKey) -> bool {
        self.stale.contains_key(&key)
    }

    /// Tiles missing within `dist` metres of the camera.
    pub fn pending_near(&self, cam: DVec3, dist: f64) -> usize {
        // (the list runs from far to near)
        let wanted = self.wanted.len() - self.wanted.partition_point(|w| w.0 as f64 > dist);
        let cam = if cam.length_squared() > 1.0 { cam.normalize() * self.radius } else { cam };
        wanted + self.pending.iter().filter(|k| self.geo_of(**k).origin.distance(cam) < dist).count()
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len() + self.wanted.len() + self.stale.keys().filter(|k| !self.pending.contains(k)).count()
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
    pub fn update(&mut self, cam: DVec3, body: &Arc<BodyData>, stamps: &Arc<Stamps>, max_uploads: usize) -> Vec<Upload> {
        let mut uploads = std::mem::take(&mut self.queued);
        if !body.biome.vegetation || (body.radius - self.radius).abs() > 0.5 {
            if (body.radius - self.radius).abs() > 0.5 {
                log::warn!("forest is configured for another planet radius");
            }
            return uploads;
        }
        let radius = self.radius;
        // Tiles sit on the datum sphere, the camera stands on terrain that may be hundreds of metres
        // above it: measure tile distances from the point of the sphere under the camera, or the
        // short-range layers would never load on high ground.
        let cam_s = if cam.length_squared() > 1.0 { cam.normalize() * radius } else { cam };
        // 1. receive finished tiles
        while uploads.len() < max_uploads {
            let Ok(res) = self.rx.try_recv() else { break };
            self.pending.remove(&res.key);
            if res.version != self.version {
                self.last_scan = None;
                self.known = None;
                continue;
            }
            let layer = &mut self.layers[res.key.layer as usize];
            let mut geo = tile_geo(res.key.face as usize, layer.depth, res.key.x, res.key.y, radius);
            geo.water = res.water;
            if geo.origin.distance(cam_s) > layer.cfg.radius as f64 + layer.tile_arc * 1.5 {
                self.known = None;
                self.stale.remove(&res.key);
                continue;
            }
            // (grown on the ground before an edit near it: asked for again below)
            if self.stale.get(&res.key).is_some_and(|no| *no > res.edit_no) {
                continue;
            }
            let renewed = self.stale.remove(&res.key).is_some();
            let slot = match layer.resident.get(&res.key) {
                Some((slot, _)) if renewed => *slot,
                Some(_) => continue,
                None => match layer.free.pop() {
                    Some(slot) => slot,
                    None => {
                        self.known = None;
                        continue;
                    }
                },
            };
            layer.resident.insert(res.key, (slot, geo));
            if let Some(c) = res.climate {
                // (nobody takes them while nothing is drawn; the engine works out what is missing)
                if self.climates.len() >= self.total_slots as usize {
                    self.climates.clear();
                }
                self.climates.push((slot, geo.origin, c));
            }
            let mut instances = res.instances;
            apply_edits(self.edits.get(&res.key), &mut instances);
            let arc = Arc::new(instances);
            self.instance_total += arc.len();
            if let Some(old) = self.data.insert(res.key, arc.clone()) {
                self.instance_total -= old.len();
            }
            uploads.push(Upload { slot, instances: arc });
            self.stats_generated += 1;
        }
        // 2. rescan (evict + list missing tiles) when the camera has moved a fraction of a tile
        let moved = self.last_scan.map(|p| p.distance(cam)).unwrap_or(f64::MAX);
        if moved > 12.0 {
            self.last_scan = Some(cam);
            for layer in self.layers.iter_mut() {
                let r = layer.cfg.radius as f64 + layer.tile_arc * 1.5;
                let evict: Vec<TileKey> = layer.resident.iter().filter(|(_, (_, g))| g.origin.distance(cam_s) > r).map(|(k, _)| *k).collect();
                for k in evict {
                    self.stale.remove(&k);
                    if let Some((slot, _)) = layer.resident.remove(&k) {
                        layer.free.push(slot);
                        self.cleared_slots.push(slot);
                        if let Some(old) = self.data.remove(&k) {
                            self.instance_total -= old.len();
                        }
                    }
                }
            }
            // (what is left on the list was not asked for, so the last scan's range is not all known)
            let step = self.known.filter(|_| self.wanted.is_empty()).map(|p| p.distance(cam_s));
            let inside: Vec<f64> = self.layers.iter().map(|l| step.map_or(0.0, |d| l.cfg.radius as f64 - d - 0.01)).collect();
            self.known = Some(cam_s);
            self.wanted.clear();
            for (li, layer) in self.layers.iter().enumerate() {
                // ground cover is cheap to see; prioritise it slightly
                let prio = [1.0, 0.5, 0.25][li.min(2)];
                for face in 0..6 {
                    scan(face, 0, 0, 0, layer, li as u8, cam_s, radius, prio, inside[li], &mut self.wanted);
                }
            }
            // nearest last, so they pop first
            self.wanted.sort_by(|a, b| b.0.total_cmp(&a.0));
        }
        // 3. request the tiles an edit changed, then the missing ones, nearest first
        let mut max_pending: usize = 96;
        if !crate::robust::hurried() && self.wanted.last().is_some_and(|w| w.0 as f64 > NEAR) {
            // (only woods far off are missing: they come at half the machine's power, nobody waits for them)
            max_pending = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, max_pending);
        }
        let mut again: Vec<(f64, TileKey)> = vec![];
        // (those a few at a time: they are drawn as they were meanwhile, and a hundred at once crowd out the frame)
        if !self.stale.is_empty() && self.pending.len() < STALE_PENDING {
            again.extend(self.stale.keys().filter(|k| !self.pending.contains(k)).map(|k| (self.geo_of(*k).origin.distance_squared(cam_s), *k)));
            again.sort_by(|a, b| b.0.total_cmp(&a.0));
        }
        while self.pending.len() < max_pending {
            let key = match again.pop() {
                Some((_, key)) if self.pending.len() < STALE_PENDING => key,
                _ => {
                    let Some((_, key)) = self.wanted.pop() else { break };
                    if self.layers[key.layer as usize].resident.contains_key(&key) || self.pending.contains(&key) {
                        continue;
                    }
                    key
                }
            };
            let layer = &self.layers[key.layer as usize];
            self.pending.insert(key);
            let tx = self.tx.clone();
            let (version, edit_no) = (self.version, self.edit_no);
            let (depth, cells) = (layer.depth, layer.cells);
            let stamps = stamps.clone();
            let body = body.clone();
            let newest = self.newest.clone();
            rayon::spawn(move || {
                if newest.load(std::sync::atomic::Ordering::Relaxed) != version {
                    let _ = tx.send(TileResult { key, version, edit_no, instances: vec![], water: f64::NAN, climate: None });
                    return;
                }
                // (a panic in a pool job would end the process: the tile stays empty instead)
                let mut geo = tile_geo(key.face as usize, depth, key.x, key.y, radius);
                let (instances, water) = crate::robust::guard("a vegetation tile", || generate_tile_water(key, depth, cells, &body, &stamps)).unwrap_or((vec![], f64::NAN));
                geo.water = water;
                // (a climate that failed is worked out by the engine: no tile has this origin)
                let climate = crate::robust::guard("a vegetation tile's climate", || crate::engine::tile_climate(&body, &stamps, &geo)).ok();
                let _ = tx.send(TileResult { key, version, edit_no, instances, water, climate });
            });
        }
        uploads
    }

    /// (depth, lattice cells per tile edge, tile width in metres) of a layer.
    pub fn layer_grid(&self, layer: usize) -> (u32, u32, f64) {
        let l = &self.layers[layer];
        (l.depth, l.cells, l.tile_arc)
    }

    /// The tile of `layer` that holds the body-frame point `p`.
    pub fn tile_at(&self, layer: usize, p: DVec3) -> TileKey {
        let (face, u, v) = crate::terrain::dir_to_face_uv(p.normalize_or_zero());
        let n = 1u64 << self.layers[layer].depth;
        let cell = |t: f64| (((t + 1.0) * 0.5 * n as f64).floor() as i64).clamp(0, n as i64 - 1) as u32;
        TileKey { layer: layer as u8, face: face as u8, x: cell(u), y: cell(v) }
    }

    /// The tiles of `layer` that reach within `r` metres of the body-frame point `p`.
    pub fn tiles_near(&self, layer: usize, p: DVec3, r: f64) -> Vec<TileKey> {
        let up = p.normalize_or_zero();
        let a = up.any_orthonormal_vector();
        let b = up.cross(a);
        // (looked for on a grid of half a tile; a tile that lies askew to it can poke a corner a quarter of its
        // side between two points unseen)
        let half = self.layers[layer].tile_arc * 0.5;
        let r = r + half * 0.5;
        let n = (r / half).ceil().max(1.0) as i64;
        let step = r / n as f64;
        let mut out: Vec<TileKey> = Vec::with_capacity(((2 * n + 1) * (2 * n + 1)) as usize / 2);
        for i in -n..=n {
            for j in -n..=n {
                let k = self.tile_at(layer, p + a * (i as f64 * step) + b * (j as f64 * step));
                if !out.contains(&k) {
                    out.push(k);
                }
            }
        }
        out
    }

    /// Geometry of a tile (resident or not).
    pub fn geo_of(&self, key: TileKey) -> TileGeo {
        tile_geo(key.face as usize, self.layers[key.layer as usize].depth, key.x, key.y, self.radius)
    }

    /// The instances of a tile as they stand now (edits applied): the resident copy, or
    /// generated on the spot for a tile that is not loaded. (Those are remembered as they grew, without the edits:
    /// a tile takes tens of milliseconds, and a car or a heap of rubble far from the camera asks for its trees
    /// again and again.)
    pub fn tile_now(&self, key: TileKey, body: &BodyData, stamps: &Stamps) -> Arc<Vec<Instance>> {
        if let Some(d) = self.data.get(&key).filter(|_| !self.stale.contains_key(&key)) {
            return d.clone();
        }
        let stamp = (self.version, stamps.generation());
        let known = self.asked.lock().unwrap_or_else(|p| p.into_inner()).get(&key).filter(|t| t.0 == stamp).map(|t| t.1.clone());
        let raw = known.unwrap_or_else(|| {
            let l = &self.layers[key.layer as usize];
            let v = Arc::new(generate_tile(key, l.depth, l.cells, body, stamps));
            keep_asked(&self.asked, key, stamp, &v);
            v
        });
        let Some(ed) = self.edits.get(&key) else { return raw };
        let mut v = raw.as_ref().clone();
        apply_edits(Some(ed), &mut v);
        Arc::new(v)
    }

    /// Can `tile_now` answer at once?
    pub fn tile_known(&self, key: TileKey, stamps: &Stamps) -> bool {
        let stamp = (self.version, stamps.generation());
        self.data.contains_key(&key) && !self.stale.contains_key(&key) || self.asked.lock().unwrap_or_else(|p| p.into_inner()).get(&key).is_some_and(|t| t.0 == stamp)
    }

    /// Can `tile_now` answer at once? If not, another thread starts on the tile: for what may as well ask again in the
    /// next frame.
    pub fn tile_soon(&self, key: TileKey, body: &Arc<BodyData>, stamps: &Arc<Stamps>) -> bool {
        if self.tile_known(key, stamps) {
            return true;
        }
        let stamp = (self.version, stamps.generation());
        if self.making.lock().unwrap_or_else(|p| p.into_inner()).insert(key) {
            let l = &self.layers[key.layer as usize];
            let (depth, cells, body, stamps) = (l.depth, l.cells, body.clone(), stamps.clone());
            let (asked, making) = (self.asked.clone(), self.making.clone());
            crate::robust::later("a vegetation tile", move || {
                let v = crate::robust::guard("a vegetation tile", || generate_tile(key, depth, cells, &body, &stamps)).unwrap_or_default();
                keep_asked(&asked, key, stamp, &Arc::new(v));
                making.lock().unwrap_or_else(|p| p.into_inner()).remove(&key);
            });
        }
        false
    }

    /// Record an edit and, if the tile is resident, apply it in place (uploaded with the next `update`).
    pub fn put_edit(&mut self, key: TileKey, q: [i32; 2], edit: InstEdit) {
        if let Some((slot, _)) = self.layers[key.layer as usize].resident.get(&key).copied()
            && let Some(cur) = self.data.get(&key).cloned() {
                let mut v: Vec<Instance> = cur.as_ref().clone();
                // take out what stands there now: the original, or what an earlier edit put there
                let old = self.edits.get(&key).and_then(|m| m.get(&q)).cloned();
                if let Some(o) = &old {
                    v.retain(|i| !o.adds.iter().any(|a| a.pos == i.pos && a.packed == i.packed));
                }
                let mut gone = false;
                v.retain(|i| {
                    let hit = !gone && qpos(i.pos) == q && (i.arch() == edit.arch || old.as_ref().and_then(|o| o.replace).is_some_and(|r| r.pos == i.pos && r.packed == i.packed));
                    gone |= hit;
                    !hit
                });
                if let Some(r) = edit.replace {
                    v.push(r);
                }
                v.extend(edit.adds.iter().copied());
                v.truncate(TILE_CAP);
                self.instance_total = self.instance_total + v.len() - cur.len();
                let arc = Arc::new(v);
                self.data.insert(key, arc.clone());
                self.queued.retain(|u| u.slot != slot);
                self.queued.push(Upload { slot, instances: arc });
            }
        self.edits.entry(key).or_default().insert(q, edit);
    }

    /// Forget every edit and regenerate the resident tiles that had any.
    pub fn set_edits(&mut self, edits: HashMap<TileKey, HashMap<[i32; 2], InstEdit>>, body: &BodyData, stamps: &Stamps) {
        let mut touched: HashSet<TileKey> = self.edits.keys().copied().collect();
        touched.extend(edits.keys().copied());
        self.edits = edits;
        for key in touched {
            let Some((slot, _)) = self.layers.get(key.layer as usize).and_then(|l| l.resident.get(&key)).copied() else { continue };
            let l = &self.layers[key.layer as usize];
            let mut v = generate_tile(key, l.depth, l.cells, body, stamps);
            apply_edits(self.edits.get(&key), &mut v);
            let old = self.data.get(&key).map(|d| d.len()).unwrap_or(0);
            self.instance_total = self.instance_total + v.len() - old;
            let arc = Arc::new(v);
            self.data.insert(key, arc.clone());
            self.queued.retain(|u| u.slot != slot);
            self.queued.push(Upload { slot, instances: arc });
        }
    }

    /// Push the circle (pos, radius) out of tree trunks (stones and dead wood: stones.rs). `pos` is in the body frame.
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
                    if lp.y > ip.y + 30.0 || lp.y + height < ip.y {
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
    pub fn census(&self, p: DVec3, radius: f32) -> Vec<u32> {
        let mut out = vec![0u32; ARCH_COUNT];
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
                        out[(inst.arch() as usize).min(ARCH_COUNT - 1)] += 1;
                    }
                }
            }
        }
        out
    }

    /// Count the animals of each kind (`fauna::SPECIES` codes) within `radius` of `p` (body frame; for agents), with
    /// where the nearest of each stands.
    pub fn fauna_census(&self, p: DVec3, radius: f32) -> [(u32, DVec3); crate::fauna::CODES] {
        let mut out = [(0u32, DVec3::INFINITY); crate::fauna::CODES];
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
                    if let Some(sp) = crate::fauna::kind_of(inst).filter(|_| Vec2::new(ip.x - lp.x, ip.z - lp.z).length() <= radius) {
                        let o = &mut out[sp as usize];
                        o.0 += 1;
                        let at = geo.origin + geo.frame * ip.as_dvec3();
                        if at.distance_squared(p) < o.1.distance_squared(p) {
                            o.1 = at;
                        }
                    }
                }
            }
        }
        out
    }
}

/// Apply a tile's edits to freshly generated instances.
pub fn apply_edits(edits: Option<&HashMap<[i32; 2], InstEdit>>, v: &mut Vec<Instance>) {
    let Some(m) = edits else { return };
    if m.is_empty() {
        return;
    }
    let mut out = Vec::with_capacity(v.len() + 4);
    for i in v.iter() {
        match m.get(&qpos(i.pos)) {
            Some(e) if e.arch == i.arch() => out.extend(e.replace),
            _ => out.push(*i),
        }
    }
    for e in m.values() {
        out.extend(e.adds.iter().copied());
    }
    out.truncate(TILE_CAP);
    *v = out;
}

/// Collect the tiles of one layer within its radius of `cam` that are not resident yet.
#[allow(clippy::too_many_arguments)]
fn scan(face: usize, depth: u32, x: u32, y: u32, layer: &Layer, li: u8, cam: DVec3, radius: f64, prio: f32, inside: f64, out: &mut Vec<(f32, TileKey)>) {
    let s = 2.0 / (1u64 << depth) as f64;
    let c = cube_dir(face, -1.0 + (x as f64 + 0.5) * s, -1.0 + (y as f64 + 0.5) * s) * radius;
    let arc = face_arc(radius) / (1u64 << depth) as f64;
    // tiles are at most `arc` wide, so 0.71 arc bounds the half diagonal (chords are shorter than arcs)
    let d = c.distance(cam) - arc * 0.71;
    if d > layer.cfg.radius as f64 {
        return;
    }
    if c.distance(cam) + arc * 0.71 < inside {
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
        scan(face, depth + 1, x * 2 + dx, y * 2 + dy, layer, li, cam, radius, prio, inside, out);
    }
}

/// Generate one tile. Candidates sit on a jittered lattice in face coordinates
/// (shared by neighbouring tiles, so there are no seams); a per-tile area
/// correction keeps the density per square metre the same all over the globe.
pub fn generate_tile(key: TileKey, depth: u32, cells: u32, body: &BodyData, stamps: &Stamps) -> Vec<Instance> {
    generate_tile_water(key, depth, cells, body, stamps).0
}

/// `generate_tile`, and the highest water level met in the tile (`TileGeo::water`).
pub fn generate_tile_water(key: TileKey, depth: u32, cells: u32, body: &BodyData, stamps: &Stamps) -> (Vec<Instance>, f64) {
    let mut water = f64::NAN;
    let mut out = generate_plants(key, depth, cells, body, stamps, &mut water);
    // (no tree grows through a rock arch or a sea stack: arches.rs)
    crate::arches::clear_tile(key, depth, body, stamps, &mut out);
    if key.layer == 0 {
        falling_leaves(&mut out, body.seed);
    }
    (out, water)
}

/// The leaves that fall from the broadleaf trees of a tile (`fauna::leaf`): one instance at the foot of each
/// deciduous tree (none under conifers and evergreens) with the autumn colour of that tree, whose leaves the shader
/// lets fall one by one (the season, the wind); the culler drops all but those near the camera. In a tile with
/// too little room left an even share of the trees get them.
fn falling_leaves(out: &mut Vec<Instance>, seed: u32) {
    let n = out.len();
    let trees: Vec<usize> = (0..n)
        .filter(|&k| {
            let name = tree_name(out[k].arch());
            crate::treegen::season_traits_named(name)[0] >= 0.75 && !name.starts_with("dwarf")
        })
        .collect();
    let share = ((TILE_CAP - n.min(TILE_CAP)) as f32 / trees.len().max(1) as f32).min(1.0);
    for k in trees {
        if out.len() >= TILE_CAP {
            break;
        }
        let t = out[k];
        let tr = crate::treegen::season_traits_named(tree_name(t.arch()));
        let h = procgen::hash3(t.pos[0].to_bits() as i32, t.pos[2].to_bits() as i32, k as i32, seed ^ 0x1eaf);
        let r = |q: u32| ((h.wrapping_mul(0x9e37_79b9).wrapping_add(q.wrapping_mul(0x85eb_ca6b)) ^ (h >> 13)).wrapping_mul(0xc2b2_ae35) >> 8) as f32 * (1.0 / 16_777_216.0);
        if r(3) >= share {
            continue;
        }
        let hue = (tr[1] + (r(1) - 0.5) * 2.0 * tr[2]).clamp(0.0, 1.0);
        out.push(crate::fauna::leaf(Vec3::from(t.pos), hue, r(30)));
    }
}

fn generate_plants(key: TileKey, depth: u32, cells: u32, body: &BodyData, stamps: &Stamps, water: &mut f64) -> Vec<Instance> {
    let mut out = Vec::with_capacity(TILE_CAP / 2);
    // (the animals first: a crowded tile must not push them out)
    crate::fauna::place(key, depth, body, stamps, &mut out);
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
    let seed = body.seed ^ (key.layer as u32).wrapping_mul(0x9e37) ^ (face as u32 + 1).wrapping_mul(0x85eb_ca6b);
    let (gx0, gy0) = ((key.x * cells) as i32, (key.y * cells) as i32);
    let layer_z = key.layer as i32;
    // Large props (boulders, deadwood, stumps) on and around this tile, and the ground they occupy.
    let big: Vec<BigProp> = if key.layer >= 1 { big_props_near(face, (u_lo, v_lo), (u_lo + s, v_lo + s), body, stamps) } else { vec![] };
    // Who else wants to grow around here (see `Rivals`): only the tree layer competes for room.
    let mut rivals: Option<Rivals> = None;
    let keep_clear: Vec<(DVec3, DVec3, f32)> = big.iter().flat_map(|b| b.keep_clear.iter().copied()).collect();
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
                // (bodies with biomes move the thresholds from place to place: no shortcut there)
                if body.climate.is_none() && procgen::smoothstep(body.biome.forest_lo, body.biome.forest_hi, n0) < r1 * 0.95 {
                    continue;
                }
            }
            // (wlv: the level of the water here, the sea or a river that runs above it)
            let (h, river) = body.height_river(p, up, stamps);
            let wlv = river.wl;
            if body.has_water && h < wlv {
                let y = (inv * (dir * (radius + wlv as f64) - geo.origin)).y;
                if !(y <= *water) { *water = y; }
            }
            // (mangroves stand in the shallows: on bodies with biomes the tree layer looks a little below the waterline;
            // and on a river delta's fan reeds do, in the undergrowth layer)
            let wading = body.climate.is_some() && (key.layer == 0 && h > wlv - 0.7 || key.layer == 1 && river.delta > 0.3 && h > wlv - 0.45);
            // a running river lies in its own stones, in the shallows and a little way up the bank
            if key.layer != 0 && river.rise > 0.0 && river.delta < 0.2 && h > wlv - STRAND_DEEP && h < wlv + 0.5 {
                if let Some((arch, scale, sink)) = strand_stone(body, p, h - wlv, &river, r1, r2, key.layer == 2) {
                    // (the slope of the very spot: a brook's bank is a metre wide, and a handful of gravel laid by the mean of two
                    // stuck out over the water. On the steep part only small handfuls lie.)
                    let nrm = body.normal_dir(dir, stamps, 0.4);
                    let nl = (inv * nrm.as_dvec3()).as_vec3();
                    let steep = nrm.dot(up) < 0.95;
                    let scale = if steep && key.layer == 2 { Instance::quantize_scale(scale.min(0.9)) } else { scale };
                    // (and those are bedded in the earth of the bank, not set on it like beads)
                    let sink = if steep && key.layer == 2 { 0.020 * scale } else { sink };
                    // (every other single stone in the shallows is big enough to stand out of them: 0.29 of its scale is over the
                    // bed when it lies a tenth deep)
                    let (deep, tall) = (wlv - h, (wlv - h + 0.07) / 0.29);
                    let (scale, sink) = if key.layer == 1 && deep > 0.05 && tall < 1.5 && rnd(0x5a) < 0.5 {
                        let s = Instance::quantize_scale(scale.max(tall));
                        (s, 0.10 * s)
                    } else {
                        (scale, sink)
                    };
                    // (and above the water nothing round stays on a steep bank: it has rolled down to its foot)
                    let rolled = h > wlv + 0.10 && nrm.dot(up) < 0.97;
                    if nrm.dot(up) > 0.84 && !rolled && !procgen::cleared(p, stamps) {
                        let at = (inv * (dir * (radius + (h - sink) as f64) - geo.origin)).as_vec3();
                        // (a single stone has settled: it lies flatter than the bed under it)
                        let lean = if key.layer == 2 { 1.0 } else { 0.4 };
                        out.push(Instance::tilted(at, arch, r3, scale, Vec2::new(nl.x, nl.z) * (lean / nl.y.max(0.3))).worn().in_water(wlv - h + sink));
                    }
                    continue;
                }
            }
            if h < wlv + 0.5 && !wading {
                continue;
            }
            // (nothing grows on the plots and streets of a town: known before the four heights of the slope)
            if procgen::cleared(p, stamps) {
                continue;
            }
            let nrm = body.normal_dir(dir, stamps, 1.0);
            let slope = 1.0 - nrm.dot(up);
            // ground normal in the tile frame -> tilt (see Instance::tilted)
            let nl = (inv * nrm.as_dvec3()).as_vec3();
            let tilt_n = Vec2::new(nl.x, nl.z) / nl.y.max(0.3);
            // (ground agent) the biome blend of this spot, worked out once
            let alt = (h - body.zero_level()).max(0.0);
            // (and a river delta's fan, which the climate does not know)
            let clim = body.climate.as_ref().map(|c| (c, crate::biomes::ClimatePoint { delta: river.delta, ..c.point(body, p, up, h) }));
            let bsamp = clim.as_ref().map(|(c, cp)| c.sample(*cp, alt, slope));
            let zw = clim.as_ref().map(|(c, cp)| (c.zonal_at(*cp), c.azonal_weights(*cp, alt, slope)));
            // how common a kind of cover is here compared with the temperate forest (1 on bodies without biomes)
            let cw = |kind: &str| match (&clim, &zw) {
                (Some((c, _)), Some((z, w))) => c.cover_weight(*z, w, kind),
                _ => 1.0,
            };
            // green plant meshes belong to green biomes: where the grass is straw they would stand out like plastic
            let green = bsamp.as_ref().map(|b| 1.0 - procgen::smoothstep(1.02, 1.30, b.grass_tint.x / b.grass_tint.y.max(0.01))).unwrap_or(1.0);
            let (arid, stones, scrub, pools) = bsamp.as_ref().map(|b| (b.arid, b.stones, b.scrub, b.pools)).unwrap_or((0.0, 0.0, 0.0, 0.0));
            // (a slope of sand is a dune face, not talus: no stones gather on it)
            let no_sand = 1.0 - bsamp.as_ref().map(|b| procgen::smoothstep(0.6, 0.9, b.sand)).unwrap_or(0.0);
            let damp_air = 1.0 - procgen::smoothstep(0.2, 0.6, arid);
            // (in a glade someone made the trees are gone; the woods come back over its ragged edge)
            let glade = procgen::glade(p, stamps);
            let dens = body.forest_density_wl(p, up, h, slope, bsamp.as_ref(), wlv) * glade.map_or(1.0, |t| procgen::smoothstep(0.92, 1.45, t));
            // how closed the woods of the biomes here are, and how often a lone tree or shrub stands outside them
            let (stand_k, open) = match (&clim, &zw) {
                (Some((c, _)), Some((z, w))) => c.stand(*z, w),
                _ => (1.0, 0.0),
            };
            // (flora dials of the body, or of the biome here if it has its own)
            let fl = body.flora.as_ref().map(|f| f.at(zw.as_ref()));
            // (variants inside a biome, see biomes.rs `Pole`: the ground part is already in `bsamp`, this is the plants' part)
            let va = match (&clim, &zw) {
                (Some((c, cp)), Some((z, w))) => c.vary_at(*z, w, crate::biomes::Climate::variant(*cp), fl.map(|f| f.variation).unwrap_or(1.0)),
                _ => crate::biomes::VaryAt::NONE,
            };
            let (stand_k, open) = (stand_k * va.stand, (open + va.open).max(0.0));
            // inside a region: groves, clearings and clusters tens of metres across, and the lie of the land
            // (more grows in hollows, along rivers and shores, less on ridges and steep ground; a desert's
            // plants gather in its washes). All of it follows the variation dial: nothing changes at 0.
            let mut va = va;
            let vk = if clim.is_some() { fl.map(|f| f.variation).unwrap_or(1.0).min(1.0) } else { 0.0 };
            let bare = (stand_k, open);
            let grain = if vk > 0.0 { grain_at(body, p) } else { 0.0 };
            // (how closed the woods are and how often a lone tree stands, with the lie of the land `topo`: -1 a ridge, 1 a
            // hollow; more of either the higher it is)
            let lay = |topo: f32| {
                let (g, (stand_k, open)) = (grain, bare);
                let mix = |x: f32| 1.0 + (x - 1.0) * vk;
                let dry = 1.0 + 2.0 * arid;
                let grove = mix(procgen::smoothstep(-0.62, -0.38, g) * (1.0 + 0.5 * procgen::smoothstep(0.1, 0.6, g))) * (1.0 + vk * 0.45 * topo).max(0.3);
                let cluster = mix(0.25 + 2.2 * procgen::smoothstep(0.0, 0.5, g)) * (1.0 + vk * if topo > 0.0 { 2.0 * dry * topo } else { 0.7 * topo });
                let under = mix(0.4 + 1.3 * procgen::smoothstep(-0.3, 0.4, g)) * (1.0 + vk * if topo > 0.0 { 0.8 * dry * topo } else { 0.6 * topo });
                (stand_k * grove, open * cluster, under)
            };
            let (stand_k, open) = if vk > 0.0 {
                // (the fine litter follows the groves only: it is the densest layer, and the lie of the land costs five
                // heights. A tree's place is first tried as if it lay in a hollow: see `grows` below)
                let topo = match key.layer { 0 => 1.0, 1 => lie_of_land(body, dir, h, slope, &river), _ => 0.0 };
                let (stand_k, open, under) = lay(topo);
                va.under *= under;
                (stand_k, open)
            } else {
                bare
            };
            let az_mangrove = zw.as_ref().map(|(_, w)| w[4]).unwrap_or(0.0);
            // reed beds: the marsh of a temperate river delta (see biomes.rs azonal_weights), out into its shallows
            let reed = river.delta * zw.as_ref().map(|(_, w)| w[1]).unwrap_or(0.0);
            if h < wlv + 0.5 && az_mangrove < 0.5 && !(key.layer == 1 && reed > 0.3) {
                continue;
            }
            if key.layer == 0 && glade.is_some_and(|t| t < 1.0) {
                continue;
            }
            let local = |sink: f32| (inv * (dir * (radius + (h - sink) as f64) - geo.origin)).as_vec3();
            let rot = r3;
            // --- biome fields (see also terrain.wgsl, which uses the same moisture noise)
            let f2 = |k: i32, n: u32, oct: u32, sd: u32| procgen::fbm3(p, k, n, oct, body.seed ^ sd) * 0.5 + 0.5;
            let near_water = if body.has_water { 1.0 - procgen::smoothstep(wlv + 1.0, wlv + 14.0, h) } else { 0.0 };
            let moist = (procgen::fbm3(p, 13, 12, 3, body.seed ^ 0xa1) * 0.6 + 0.5 + near_water * 0.6).clamp(0.0, 1.0);
            // the shader's own two-octave fields, for rules that must follow what terrain.wgsl paints
            let moist2 = (procgen::fbm3(p, 13, 12, 2, body.seed ^ 0xa1) * 0.6 + 0.5 + near_water * 0.6).clamp(0.0, 1.0);
            let f2raw = |k: i32, n: u32, oct: u32, sd: u32| procgen::fbm3(p, k, n, oct, sd) * 0.5 + 0.5;
            let conif = body.conifer_factor_bs(p, up, h, bsamp.as_ref());
            // (lying snow buries the small stones; the few that show stick out where the wind has bared the ground)
            let under_snow = 1.0 - 0.85 * bsamp.as_ref().map(|b| procgen::smoothstep(0.15, 0.6, b.snow)).unwrap_or(0.0);
            // (ground agent) biomes: how much of the ground carries plants at all (1 on bodies without biomes)
            let cover = bsamp.as_ref().map(|b| b.grass_cover * (1.0 - b.snow).max(0.0) * (1.0 - b.bare_rock).max(0.0)).unwrap_or(1.0);
            let thick = procgen::smoothstep(0.38, 0.68, f2(11, 10, 2, 0xb2));
            let edge = procgen::smoothstep(0.02, 0.2, dens) * (1.0 - procgen::smoothstep(0.3, 0.75, dens));
            // the chance that a cell of the tree lattice holds a tree here
            let closed = |stand_k: f32| {
                let sown = dens * (0.30 + 0.55 * thick) * (1.0 - 0.25 * edge) * stand_k * fl.map(|f| f.tree_density).unwrap_or(1.0);
                (sown * (1.0 + 1.6 * procgen::smoothstep(0.08, 0.40, sown))).min(0.96)
            };
            let stand = closed(stand_k);
            let ch = body.climate_height(h, up);
            // the green strip along a brook (the same as in terrain.wgsl and grass.wgsl), and how near the water in it
            let verge = if clim.is_some() && river.rise > 0.0 && river.delta < 0.2 && h < wlv + 3.6 {
                let (snow, sand) = bsamp.as_ref().map(|b| (b.snow, b.sand)).unwrap_or((0.0, 0.0));
                brook_verge(p, h - wlv, slope, arid) * (1.0 - procgen::smoothstep(0.2, 0.5, snow)) * (1.0 - procgen::smoothstep(0.3, 0.6, sand))
            } else {
                0.0
            };
            let by_water = verge * (1.0 - procgen::smoothstep(0.5, 1.6, h - wlv));
            // the rim of a moss carpet (same fields as moss_raw in terrain.wgsl, without the
            // metre-scale hollows): cushions, grass, herbs and ferns grow out over the edge there
            let moss_raw = moist2 * 0.35 + f2raw(5, 5, 2, 22) * 0.45 - slope * 0.5;
            let rim0 = (1.0 - ((moss_raw - 0.74) / 0.07).abs()).clamp(0.0, 1.0);
            // A beach of sand: what the sea throws up lies along the line where the last tide turned, and fainter along that of
            // the last storm. The rest of the sand is all but clean.
            let coast = if river.rise > 0.0 || !body.has_water { 0.0 } else { bsamp.as_ref().map(|b| procgen::smoothstep(0.3, 0.6, b.sand)).unwrap_or(0.0) * (1.0 - procgen::smoothstep(6.0, 10.0, h - wlv)) };
            let tide = if coast > 0.0 { coast * tide_line(p, h - wlv) } else { 0.0 };
            let clean = 1.0 - 0.94 * coast;
            if key.layer == 2 {
                // ---- fine litter and ground cover (see litter.rs for the meshes)
                // (the same band where terrain.wgsl lets litter take over from turf)
                let forest = procgen::smoothstep(0.24, 0.62, dens);
                let broad = 1.0 - conif;
                let barren = !body.biome.vegetation || ch > body.biome.treeline[1] + 150.0;
                let rim = if barren { 0.0 } else { rim0 * (0.35 + 0.65 * forest) * cover };
                let riparian = if body.has_water { 1.0 - procgen::smoothstep(wlv + 1.5, wlv + 7.0, h) } else { 0.0 };
                let rocky = procgen::smoothstep(0.55, 0.8, f2(17, 10, 3, 0xd4));
                // Waves leave stones in lines, one for every height the water stood at, with clean sand between them.
                let wrack = if riparian > 0.0 { 0.15 + 2.6 * procgen::smoothstep(0.55, 0.95, (((h - wlv) * 1.3 + 0.8 * f2(16, 8, 2, 0xd5)) * std::f32::consts::TAU).sin() * 0.5 + 0.5) } else { 0.0 };
                let talus = procgen::smoothstep(0.04, 0.12, slope) * (1.0 - procgen::smoothstep(0.17, 0.24, slope));
                // nothing loose stays beyond about 40 degrees; leaves and needles creep off from 26
                // degrees and are gone by 37 (the same band where terrain.wgsl bares the soil)
                let rests = 1.0 - procgen::smoothstep(0.20, 0.26, slope);
                let lit_slope = 1.0 - procgen::smoothstep(0.10, 0.20, slope);
                // grass thins out where grass.wgsl thins it: steep ground, the shore, the tree line
                // (beside a brook it comes down to the top of the bank)
                let turf_from = if river.rise > 0.0 && river.delta < 0.2 { 0.6 } else { 1.0 };
                let grass_ok = if barren { 0.0 } else { (1.0 - procgen::smoothstep(0.13, 0.23, slope)) * procgen::smoothstep(wlv + turf_from, wlv + 2.5 * turf_from, h) * (1.0 - procgen::smoothstep(body.biome.treeline[0] + 50.0, body.biome.treeline[1], ch)) };
                let open = 1.0 - forest;
                let grass_patch = procgen::smoothstep(0.4, 0.65, f2(17, 9, 2, 0xe3));
                let flower_patch = procgen::smoothstep(0.56, 0.7, f2(15, 8, 2, 0xe2));
                let damp = procgen::smoothstep(0.55, 0.85, moist);
                // (where a giant fell, and wherever the trees stand far apart, the floor has light: its broken twigs lie there, and moss, herbs and grass come up)
                let lit = if forest > 0.0 && !barren { gap_at(body, p).max(1.0 - procgen::smoothstep(0.16, 0.46, stand)) * forest } else { 0.0 };
                let (fl, fo) = if barren { (0.0, 0.0) } else { (forest * lit_slope, open * grass_ok * cover) };
                let bio_on = clim.is_some();
                // (archetype, probability, min scale, max scale, clearance from large props in metres)
                let table: [(u32, f32, f32, f32, f32); 10] = [
                    // (biomes: each lists its litter; cushions of moss and lichen cover open tundra and
                    // bog, stones lie thick on desert pavement, scree and shingle, nothing green in the dry)
                    // (the wind sweeps leaves into drifts a few strides across; between them they lie thinner)
                    (ARCH_LEAFLITTER, fl * broad * (0.50 + 0.46 * procgen::smoothstep(0.38, 0.62, f2(20, 7, 2, 0xe5))) * cw("leaflitter").clamp(0.7, 1.6), 0.8, 1.3, -0.1),
                    (ARCH_CONES, fl * conif * 0.16 * cw("cones"), 0.8, 1.2, 0.0),
                    (ARCH_TWIGS, (fl * (0.05 + 0.05 * procgen::smoothstep(0.2, 0.4, arid)) + lit * 0.05) * cw("twigs") + if bio_on { open * scrub * 0.03 * cw("twigs") } else { 0.0 } + 0.10 * tide, 0.3, 0.6, 0.1),
                    (ARCH_MOSSPAD, if barren { 0.0 } else { ((forest * (damp * 0.03 + conif * 0.02) + lit * 0.02 + riparian * 0.02 * cover + rim * 0.10) * cw("mosspad").min(3.0) + if bio_on { open * cover * 0.035 * (cw("mosspad") - 1.0).max(0.0) } else { 0.0 }) * rests * damp_air * (1.0 - pools) * (1.0 - coast) }, 0.7, 1.6, 0.05),
                    (ARCH_PEBBLES, (0.012 + 0.10 * talus * no_sand + 0.06 * rocky + riparian * 0.08 * wrack + if bio_on { 0.03 * (1.0 + 1.5 * arid) * cw("pebbles") * (0.3 + stones) } else { 0.0 }) * rests * va.rocks * under_snow * clean + 0.55 * tide * under_snow, 0.6, 1.8, 0.0),
                    (ARCH_MUSHROOM, fl * moist * 0.012 * cw("mushroom"), 0.7, 1.4, 0.15),
                    (ARCH_TURF, (fo * (0.50 + 0.30 * grass_patch) + fl * edge * 0.10 + lit * lit_slope * (0.10 + 0.45 * grass_patch) + rim * 0.22) * green + verge * 0.34, 0.7, 1.4, 0.15),
                    (ARCH_HERB, (fo * 0.06 + fl * broad * 0.03 + lit * 0.07 + rim * 0.06) * green * cw("herb").min(2.0) * va.under + verge * 0.07, 0.7, 1.3, 0.15),
                    (ARCH_FLOWER, fo * flower_patch * 0.025 * cw("flower") * va.under * va.sp("flower"), 0.8, 1.2, 0.15),
                    (ARCH_FLOWER2, fo * flower_patch * 0.025 * cw("flower2") * va.under * va.sp("flower2"), 0.8, 1.2, 0.15),
                ];
                let mut pick = r1;
                for (arch, prob, s0, s1, pad) in table {
                    if pick < prob {
                        // (what the waves throw up is mostly small, with a large one here and there)
                        let (s0, s1, t) = if arch == ARCH_PEBBLES && riparian > 0.5 { (0.3, 2.4, r2.powi(4)) } else { (s0, s1, r2 * r2 * 0.6 + r2 * 0.4) };
                        let scale = Instance::quantize_scale(s0 + (s1 - s0) * t);
                        if clear_gap(dir * (radius + h as f64), &keep_clear) >= pad {
                            let inst = Instance::tilted(local(0.0), arch, rot, scale, tilt_n);
                            // (the surf rounds its stones as a river does, and mixes as many kinds; up here they are dry)
                            out.push(if arch == ARCH_PEBBLES && coast > 0.5 { inst.worn().in_water(-0.6) } else { inst });
                        }
                        break;
                    }
                    pick -= prob;
                }
                continue;
            }
            if key.layer == 0 {
                // ---- what kind of stand this is (docs/VEGETATION.md, "How a forest is laid out")
                // Where a slope faces: towards the pole it is cooler and moister, towards the equator warm and dry.
                let cool = pole_facing(up, nrm);
                let moist = (moist + 0.22 * cool).clamp(0.0, 1.0);
                let conif = if conif > 0.02 { (conif + 0.18 * cool).clamp(0.0, 1.0) } else { conif };
                let temp = clim.as_ref().map(|(_, cp)| cp.temp);
                // the belt along a bank, where willows and birches stand with their feet wet (not in the tropics or the high north)
                let mild = temp.map(|t| procgen::smoothstep(0.18, 0.26, t) * (1.0 - procgen::smoothstep(0.60, 0.70, t))).unwrap_or(1.0);
                let bank = if body.has_water && river.d < 1.0e6 { (1.0 - procgen::smoothstep(12.0, 34.0, river.d)) * (1.0 - procgen::smoothstep(wlv + 3.0, wlv + 9.0, h)) } else { 0.0 };
                let rip = bank * mild * (1.0 - procgen::smoothstep(0.3, 0.6, arid));
                // the last trees below the tree line: low, crooked, huddled in clumps with open ground between
                let krumm = procgen::smoothstep(0.15, 0.85, (ch - body.biome.treeline[0]) / (body.biome.treeline[1] - body.biome.treeline[0]).max(1.0));
                // How far the patch has grown: stands share an age (about 150 m across), and in them old trees have
                // fallen here and there and left gaps of 15 to 40 m where everything starts again.
                let gap = gap_at(body, p);
                let stand_age = procgen::smoothstep(0.22, 0.66, f2(7, 10, 2, 0xc3));
                let age = (stand_age * (1.0 - 0.25 * thick) * (1.0 - 0.35 * edge) * (1.0 - 0.9 * gap)).clamp(0.0, 1.0);
                // Seeds land nearly everywhere the woods are closed; room and light decide who stays (`Rivals`).
                let tree_density = fl.map(|f| f.tree_density).unwrap_or(1.0);
                // lone trees, cacti and dwarf shrubs of the open biomes: evenly scattered, woods or not
                let lw = |name: &str| match (&clim, &zw) {
                    (Some((c, _)), Some((z, w))) => c.lone_weight(*z, w, name) + if va.open > 0.0 { va.open * crate::biomes::Climate::lone_share(*z, name) } else { 0.0 },
                    _ => 0.0,
                };
                // nothing roots on faces steeper than about 45 degrees
                let roots = 1.0 - procgen::smoothstep(0.22, 0.30, slope);
                let grows = |(stand_k, open): (f32, f32)| {
                    let mut stand = closed(stand_k);
                    if krumm > 0.0 {
                        stand *= 1.0 + krumm * (2.4 * procgen::smoothstep(0.50, 0.66, f2(3, 5, 1, 0xc9)) - 0.6);
                    }
                    let lone = tree_density * (open + 0.30 * rip * cover) * (1.0 - procgen::smoothstep(body.biome.treeline[0], body.biome.treeline[1], ch)) * (1.0 - bsamp.as_ref().map(|b| b.snow).unwrap_or(0.0)).clamp(0.0, 1.0);
                    (stand, stand.max(lone) * roots)
                };
                let (mut stand, mut sprout) = grows((stand_k, open));
                let mut exposed = 0.0;
                if vk > 0.0 && r1 <= sprout {
                    // (most places grow no tree even in a hollow: only for the rest is the lie of the land worked out)
                    let topo = lie_of_land(body, dir, h, slope, &river);
                    let (stand_k, open, _) = lay(topo);
                    // (on crests and steep faces the soil is thin and the wind never rests: what stands there stays low)
                    exposed = vk * procgen::smoothstep(0.15, 0.95, -topo);
                    (stand, sprout) = grows((stand_k, open));
                }
                if r1 > sprout {
                    // Open grassland is not a lawn with trees: thorn, birch and oak come up in it in thickets, waist to
                    // roof high, wherever nothing grazes or mows for a few years. (Only kinds the biome lists, in mild,
                    // green country; r1 decided about the trees, a throw of its own decides here.)
                    let brush = 0.075 * procgen::smoothstep(0.52, 0.74, f2(5, 6, 2, 0xc7)) * green * cover * mild * (1.0 - procgen::smoothstep(0.15, 0.4, arid)) * (1.0 - krumm) * roots * tree_density.min(1.5);
                    if clim.is_some() && dens < 0.2 && rnd(0x5b) < brush {
                        let kinds = [(ARCH_OAK, "oak"), (ARCH_BIRCH, "birch"), (ARCH_MAPLE, "maple"), (ARCH_BEECH, "beech")].map(|(a, n)| (a, cw(n) * fl.map(|f| f.sp(n)).unwrap_or(1.0)));
                        let sum: f32 = kinds.iter().map(|k| k.1).sum();
                        let mut pick = r2 * sum;
                        for (a, w) in kinds {
                            if w > 0.0 && pick < w {
                                let k = fl.map(|f| f.tree_scale).unwrap_or(1.0);
                                let scale = ((SCALE_MIN + 0.13 * rnd(0x56) * rnd(0x56)) * k).clamp(SCALE_MIN, 4.0);
                                out.push(Instance::tilted(local(0.1), a, rot, scale, tilt_n));
                                break;
                            }
                            pick -= w;
                        }
                    }
                    continue;
                }
                // a plant that stands outside the woods is one the biome lists: no strays, no boreal takeover
                let is_lone = r1 > stand * roots;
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
                    // (a biome can list "snag": in seasonal dry woods part of the trees stand leafless)
                    (ARCH_SNAG, 0.022 + 0.03 * conif + if clim.is_some() { cw("snag") } else { 0.0 }),
                ];
                // (ground agent) biomes: each biome lists its species; the others are rare strays there
                let mut weights = weights;
                if let Some(c) = body.climate.as_ref() {
                    let cp = clim.as_ref().unwrap().1;
                    let az = zw.as_ref().map(|(_, w)| w.iter().sum::<f32>().clamp(0.0, 1.0)).unwrap_or(0.0);
                    for w in weights.iter_mut() {
                        let name = match w.0 {
                            ARCH_OAK => "oak",
                            ARCH_BEECH => "beech",
                            ARCH_MAPLE => "maple",
                            ARCH_BIRCH => "birch",
                            ARCH_SPRUCE => "spruce",
                            ARCH_PINE => "pine",
                            _ => "",
                        };
                        // (along rivers and coasts the azonal biome's own list takes over)
                        if !name.is_empty() {
                            w.1 = if is_lone { lw(name) } else { w.1 * (c.species_weight(cp, name) * (1.0 - az) + cw(name) * az) };
                        }
                    }
                }
                // species of the biome library: present only where the biome there lists them
                let mut weights = weights.to_vec();
                if let Some((_, cp)) = clim.as_ref() {
                    for (a, name) in LIBRARY_TREES {
                        // listed by the zonal biome here or by the azonal one that rules the spot
                        // (mangroves on tidal mud, willows on floodplains, palms on beaches)
                        let mut w = if is_lone { lw(name) } else { cw(name) };
                        if *a == ARCH_COCONUT_PALM {
                            w *= procgen::smoothstep(0.66, 0.76, cp.temp); // beaches are everywhere, coconuts are tropical
                        }
                        if w > 0.0 {
                            weights.push((*a, w));
                        }
                    }
                    // dead trees in proportion to the living ones (a desert has almost none of either)
                    let living: f32 = weights.iter().filter(|x| x.0 != ARCH_SNAG).map(|x| x.1).sum();
                    for w in weights.iter_mut().filter(|x| x.0 == ARCH_SNAG) {
                        w.1 = if is_lone { lw("snag") } else { w.1 * living.min(1.0) }; // (out in the open only where the biome lists them)
                    }
                }
                // flora: plants favoured or removed by name; a favoured tree also joins woods that do not list it
                if let Some(f) = fl.filter(|f| !f.species.is_empty()) {
                    for w in weights.iter_mut() {
                        let name = tree_name(w.0);
                        if !name.is_empty() {
                            w.1 *= f.sp(name);
                        }
                    }
                    if !is_lone {
                        for (a, name) in LIBRARY_TREES {
                            let m = f.sp(name);
                            if m > 1.0 && !weights.iter().any(|x| x.0 == *a) {
                                weights.push((*a, 0.08 * (m - 1.0)));
                            }
                        }
                    }
                }
                // variants: the species a region favours or holds back
                if va != crate::biomes::VaryAt::NONE {
                    for w in weights.iter_mut() {
                        let name = if w.0 == ARCH_SNAG { "snag" } else { tree_name(w.0) };
                        if !name.is_empty() {
                            w.1 *= va.sp(name);
                        }
                    }
                }
                // the bank belongs to willow and birch
                if rip > 0.0 {
                    let here: f32 = weights.iter().map(|x| x.1).sum::<f32>().max(0.3);
                    for w in weights.iter_mut() {
                        w.1 *= if w.0 == ARCH_BIRCH { 1.0 } else { 1.0 - 0.75 * rip };
                    }
                    let (willow, birch) = (fl.map(|f| f.sp("willow")).unwrap_or(1.0), fl.map(|f| f.sp("birch")).unwrap_or(1.0));
                    if clim.is_some() {
                        weights.push((ARCH_WILLOW, here * 1.3 * rip * willow));
                    }
                    weights.push((ARCH_BIRCH, here * if clim.is_some() { 0.4 } else { 1.2 } * rip * birch));
                }
                // succession: trees that need light come first into gaps, edges and young woods, trees that bear
                // shade take over the interior as it ages
                if !is_lone {
                    let young = gap.max(edge * 0.8).max(1.0 - age * 1.6).clamp(0.0, 1.0);
                    let old = procgen::smoothstep(0.45, 0.95, age) * (1.0 - edge);
                    for w in weights.iter_mut() {
                        let t = shade_tolerance(w.0);
                        w.1 *= 1.0 + (1.0 - 2.0 * t) * (0.75 * young - 0.75 * old);
                    }
                }
                let total: f32 = weights.iter().map(|x| x.1).sum();
                if total <= 1e-5 {
                    continue; // nothing on the biome's list grows here
                }
                let species_of = |r: f32| {
                    let mut pick = r * total;
                    for (a, wgt) in &weights {
                        if pick < *wgt {
                            return *a;
                        }
                        pick -= wgt;
                    }
                    ARCH_OAK
                };
                let mut arch = species_of(r2);
                // Size: the age of the patch, and within it a few giants and many that lag behind.
                let ind = rnd(0x56);
                let size_of = |ind: f32| {
                    let s = 0.40 + 0.56 * age + (0.20 + 0.34 * age) * (ind - 0.5) + if ind > 0.94 { 0.30 * age } else { 0.0 };
                    (s * (1.0 - 0.55 * krumm) * (1.0 - 0.42 * exposed)).clamp(0.30, 1.5)
                };
                let mut scale = size_of(ind);
                // Room to grow: crowns meet but do not stand in each other. The larger neighbour wins; the loser dies
                // or, if its kind bears shade, waits as a small tree under the canopy. This is what thins a stand
                // out as it ages. (in dry country the roots compete, far beyond the crowns)
                // (and in the wet tropics the crowns stand above each other in storeys)
                let storeys = temp.map(|t| procgen::smoothstep(0.62, 0.74, t)).unwrap_or(0.0) * procgen::smoothstep(0.45, 0.7, moist) * (1.0 - arid);
                let reach = CROWN_ROOM * (1.0 - 0.32 * storeys) * (1.0 + 0.9 * arid) / tree_density.max(1.0).sqrt();
                let rv = rivals.get_or_insert_with(|| Rivals::new(face, (u_lo, v_lo), s, cells, (gx0, gy0), seed, radius, keep));
                let room = rv.room(i, j, sprout, &|c: &Rival| crown_radius(species_of(c.r2)) * size_of(c.ind) * reach);
                if let Some(d) = room {
                    let under = shade_tolerance(arch) * (1.0 - gap) * (1.0 - krumm) * if is_lone { 0.0 } else { 0.62 };
                    if d < 1.7 + 2.0 * trunk_radius(arch) || rnd(0x59) > under {
                        continue;
                    }
                    scale = (0.30 + 0.16 * rnd(0x5a)).min(scale);
                }
                // second growth form of the common species: a tree among others grows a long bole and a narrow crown,
                // one at the edge or in the open spreads
                let crowded = if is_lone { 0.06 } else { 0.85 * (1.0 - 0.75 * edge) };
                if rnd(0x58) < crowded {
                    arch = match arch {
                        ARCH_OAK => ARCH_OAK2,
                        ARCH_BIRCH => ARCH_BIRCH2,
                        ARCH_PINE => ARCH_PINE2,
                        ARCH_SPRUCE => ARCH_SPRUCE2,
                        a => a,
                    };
                }
                if va.size != 1.0 {
                    scale = (scale * va.size).clamp(0.30, 1.9); // thickets of young trees, old growth of big ones
                }
                if let Some(f) = fl {
                    if f.size_variance != 1.0 {
                        scale = (0.8 + (scale - 0.8) * f.size_variance).clamp(0.3, 2.2);
                    }
                    if f.tree_scale != 1.0 {
                        scale = (scale * f.tree_scale).clamp(SCALE_MIN, 4.0);
                    }
                }
                out.push(Instance::tilted(local(0.1), arch, rot, scale, tilt_n));
            } else {
                let rocky = procgen::smoothstep(0.55, 0.8, f2(17, 10, 3, 0xd4));
                let forest = procgen::smoothstep(0.1, 0.5, dens);
                let broad = 1.0 - conif;
                let riparian = if body.has_water { 1.0 - procgen::smoothstep(wlv + 1.5, wlv + 7.0, h) } else { 0.0 };
                let clump = |k: i32, n: u32, sd: u32, lo: f32, hi: f32| procgen::smoothstep(lo, hi, f2(k, n, 2, sd));
                // Loose stone comes to rest on talus (roughly 20 to 37 degrees) and at its foot; nothing
                // loose stays on steeper faces, so cliffs and canyon walls are bare rock.
                let talus = procgen::smoothstep(0.04, 0.12, slope) * (1.0 - procgen::smoothstep(0.17, 0.24, slope));
                let rests = 1.0 - procgen::smoothstep(0.20, 0.26, slope);
                let barren = !body.biome.vegetation || ch > body.biome.treeline[1] + 150.0;


                // ---- large props: a fixed slice of the lattice cells (known from the hash alone);
                // they were generated up front (see `big_props_near`), so small plants can keep
                // clear of their whole footprint, including props of the neighbouring tiles.
                if r1 < BIG_SLICE + OUTCROP_SLICE {
                    let found = big.iter().find(|b| b.cell == (gx, gy));
                    if let Some(bp) = found {
                        for inst in &bp.insts {
                            if out.len() < TILE_CAP {
                                out.push(*inst);
                            }
                        }
                    }
                    // cells of the ledge slice that are not on a rock face go on to grow small plants
                    if r1 < BIG_SLICE || found.is_some() {
                        continue;
                    }
                }

                // ---- small ground cover
                let gap = clear_gap(dir * (radius + h as f64), &keep_clear);
                let fern_patch = clump(3, 6, 0xe1, 0.42, 0.62);
                let flower_patch = clump(15, 8, 0xe2, 0.56, 0.7);
                let grass_patch = clump(17, 9, 0xe3, 0.4, 0.65);
                // light reaches the floor in the gaps of the canopy (`gap_at`): seedlings, brambles and herbs crowd in;
                // shrubs spread from the root, so they stand in clumps of a few metres
                let gap_light = if forest > 0.0 { gap_at(body, p) * forest } else { 0.0 };
                // (and so it does wherever no tree stands within a few strides)
                let sun = if forest > 0.0 && gap_light < 0.99 { gap_light.max(procgen::smoothstep(4.5, 8.0, nearest_tree_spot(face, dir, radius, body.seed, stand)) * forest) } else { gap_light };
                // conifer woods of the north and the mountains stand in a knee-high carpet of bilberry (the mat of a dwarf shrub)
                let bilberry = if slope > 0.30 || barren { 0.0 } else { forest * conif * procgen::smoothstep(0.6, 1.8, cw("mosspad")) * (0.05 + 0.42 * clump(5, 6, 0xe5, 0.44, 0.60)) };
                let thicket = 0.15 + 2.6 * clump(3, 5, 0xe4, 0.50, 0.68);
                // nothing but stones on ground steeper than about 45 degrees, on barren worlds or far above the tree line
                let steep = slope > 0.30 || barren || rnd(0x5b) > cover.max(dens);
                // (archetype, probability, sink into the ground, min scale, max scale)
                let lying = bsamp.as_ref().map(|b| b.snow).unwrap_or(0.0);
                // (in lying snow every stone is a frost block: those carry a cap of snow and stand sunk in it)
                let frost = lying > 0.35 || (lying > 0.2 && rnd(0x5c) < 0.6);
                let dry_open = slope <= 0.30 && !barren && body.climate.is_some();
                let mut table: [(u32, f32, f32, f32, f32); 15] = [
                    // (biomes: stones lie thicker where the biome is stony, and in the dry they carry no moss;
                    // every biome lists its undergrowth, see `vegetation` in biomes.rs)
                    (if frost && (arid <= 0.4 || lying > 0.35) { ARCH_FROSTBLOCK } else if arid > 0.4 { ARCH_DRYSTONE } else { ARCH_ROCK }, (0.010 + 0.07 * talus * no_sand + 0.05 * rocky + 0.03 * stones) * rests * clean + 0.03 * tide, 0.26, 0.5, 2.2),
                    (ARCH_FERN, if steep { 0.0 } else { ((forest * (0.06 + 0.46 * fern_patch) + sun * 0.24 * fern_patch) * (0.35 + 0.65 * moist) + riparian * 0.12 + forest * rim0 * 0.22) * cw("fern").min(2.2) }, 0.03, 0.7, 1.5),
                    (ARCH_BUSH, if steep { 0.0 } else { ((forest * (0.035 + 0.07 * (1.0 - thick)) + edge * 0.24 + sun * 0.10 + (1.0 - forest) * (0.006 + 0.05 * scrub)) * thicket + sun * (0.015 + 0.14 * clump(3, 4, 0xe7, 0.58, 0.70))) * cw("bush") }, 0.05, 0.6, 1.4),
                    (ARCH_SAPLING, if steep { 0.0 } else { (forest * (0.055 + 0.06 * thick) + edge * 0.06 + gap_light * 0.18) * cw("sapling") + verge * 0.015 }, 0.0, 0.5, 1.4),
                    (ARCH_TWIGS, if steep { 0.0 } else { (forest * 0.07 + sun * 0.10) * cw("twigs") }, 0.0, 0.7, 1.6),
                    (ARCH_HERB, if steep { 0.0 } else { (forest * broad * 0.17 + sun * 0.14 + (1.0 - forest) * 0.05 + forest * rim0 * 0.12) * green * cw("herb").min(2.0) + verge * 0.13 }, 0.0, 0.7, 1.5),
                    (ARCH_FLOWER, if steep { 0.0 } else { (forest * broad * flower_patch * 0.30 + (1.0 - forest) * flower_patch * 0.06) * cw("flower") }, 0.0, 0.8, 1.3),
                    (ARCH_MUSHROOM, if steep { 0.0 } else { forest * moist * 0.03 * cw("mushroom") }, 0.0, 0.7, 1.6),
                    (ARCH_TALLGRASS, if steep { 0.0 } else { ((1.0 - forest) * (0.08 + 0.34 * grass_patch) + riparian * 0.25 + edge * 0.2 + sun * (0.10 + 0.35 * grass_patch)) * green * cw("tallgrass").min(2.5) * (1.0 - 0.7 * pools) + reed * (0.35 + 0.5 * grass_patch) + verge * 0.10 + by_water * 0.26 }, 0.0, 0.7, 1.5),
                    (ARCH_FLOWER2, if steep { 0.0 } else { (1.0 - forest) * flower_patch * 0.22 * cw("flower2") }, 0.0, 0.8, 1.4),
                    // (biomes) the low shrubs of heath, bog and tundra grow as ground cover, in drifts
                    (ARCH_HEATHER, if steep || body.climate.is_none() { 0.0 } else { (1.0 - forest) * (0.10 + 0.32 * grass_patch) * cw("heather").min(2.0) * (1.0 - pools) }, 0.0, 0.8, 1.6),
                    (ARCH_DWARF_BIRCH, if steep || body.climate.is_none() { 0.0 } else { (1.0 - forest) * (0.03 + 0.12 * fern_patch) * cw("dwarf_birch").min(3.0) }, 0.0, 0.9, 1.9),
                    (ARCH_DWARF_WILLOW, if steep || body.climate.is_none() { 0.0 } else { (1.0 - forest) * (0.03 + 0.12 * flower_patch) * cw("dwarf_willow").min(3.0) + bilberry }, 0.0, 0.9, 2.0),
                    // (biomes) dry shrubland and stony desert: sagebrush in loose drifts, bunch grass between; they do not
                    // need turf under them, so the grass cover of the place does not thin them
                    (ARCH_SAGEBRUSH, if dry_open { (1.0 - forest) * (0.012 + 0.07 * fern_patch) * cw("sagebrush").min(3.0) } else { 0.0 }, 0.02, 0.7, 1.4),
                    // (on a bog they are the tussocks of sedge and cotton grass between its pools, in groups)
                    // (and in a dry wood the straw tussocks stand where the sun comes through)
                    (ARCH_BUNCHGRASS, if dry_open { ((1.0 - forest) * (0.03 + 0.10 * grass_patch + 0.11 * procgen::smoothstep(0.08, 0.20, pools) * clump(4, 5, 0xe7, 0.30, 0.55)) + forest * 0.32 * clump(5, 5, 0xe6, 0.24, 0.52) + sun * (0.13 + 0.34 * clump(5, 5, 0xe6, 0.42, 0.62))) * cw("bunchgrass").min(3.0) } else { 0.0 }, 0.0, 0.7, 1.5),
                ];
                // a glade: open meadow in the middle, tall grass and flowers towards the edge, then bramble, bushes and
                // young trees in front of the first trunks
                if let Some(t) = glade.filter(|_| !steep) {
                    let mantle = procgen::smoothstep(0.52, 0.88, t) * (1.0 - procgen::smoothstep(1.1, 1.45, t));
                    let inside = procgen::smoothstep(0.10, 0.22, t);
                    for e in table.iter_mut() {
                        match e.0 {
                            ARCH_BUSH => e.1 = e.1 * inside + mantle * (0.05 + 0.16 * thicket),
                            ARCH_SAPLING => e.1 = e.1 * inside + mantle * 0.10,
                            ARCH_TALLGRASS => e.1 += (0.10 + 0.24 * mantle) * green * inside,
                            ARCH_FLOWER | ARCH_FLOWER2 => e.1 = e.1 * 1.6 + 0.03 * inside * green,
                            ARCH_FERN => e.1 += mantle * 0.08 * fern_patch,
                            _ => {}
                        }
                    }
                }
                // (in a delta's shallows only the reeds)
                if h < wlv + 0.5 {
                    for e in table.iter_mut().filter(|e| e.0 != ARCH_TALLGRASS) {
                        e.1 = 0.0;
                    }
                }
                // variants: more or less undergrowth and loose stone, and the kinds a region favours
                if va != crate::biomes::VaryAt::NONE {
                    for e in table.iter_mut() {
                        if e.0 == ARCH_ROCK || e.0 == ARCH_DRYSTONE || e.0 == ARCH_FROSTBLOCK {
                            e.1 *= va.rocks;
                        } else {
                            let kind = match e.0 {
                                ARCH_FERN => "fern",
                                ARCH_BUSH => "bush",
                                ARCH_SAPLING => "sapling",
                                ARCH_TWIGS => "twigs",
                                ARCH_HERB => "herb",
                                ARCH_FLOWER => "flower",
                                ARCH_MUSHROOM => "mushroom",
                                ARCH_TALLGRASS => "tallgrass",
                                ARCH_FLOWER2 => "flower2",
                                ARCH_SAGEBRUSH => "sagebrush",
                                ARCH_BUNCHGRASS => "bunchgrass",
                                a => tree_name(a),
                            };
                            // (an old wood keeps its floor bare by its shade: not where the sun comes in)
                            e.1 *= (va.under + (1.0 - va.under).max(0.0) * sun) * va.sp(kind);
                        }
                    }
                }
                // flora dials: stones and undergrowth, each kind by its name
                let mut size = [1.0f32; 15];
                if let Some(f) = fl {
                    for (k, e) in table.iter_mut().enumerate() {
                        if e.0 == ARCH_ROCK || e.0 == ARCH_DRYSTONE || e.0 == ARCH_FROSTBLOCK {
                            e.1 *= f.rock_density;
                            size[k] = f.rock_scale;
                        } else {
                            let kind = match e.0 {
                                ARCH_FERN => "fern",
                                ARCH_BUSH => "bush",
                                ARCH_SAPLING => "sapling",
                                ARCH_TWIGS => "twigs",
                                ARCH_HERB => "herb",
                                ARCH_FLOWER => "flower",
                                ARCH_MUSHROOM => "mushroom",
                                ARCH_TALLGRASS => "tallgrass",
                                ARCH_FLOWER2 => "flower2",
                                ARCH_SAGEBRUSH => "sagebrush",
                                ARCH_BUNCHGRASS => "bunchgrass",
                                a => tree_name(a),
                            };
                            if e.0 != ARCH_TWIGS {
                                e.1 *= f.undergrowth_density;
                                size[k] = f.undergrowth_scale;
                            }
                            e.1 *= f.sp(kind);
                        }
                    }
                }
                let mut pick = (r1 - BIG_SLICE) / (1.0 - BIG_SLICE);
                for (k, (arch, prob, sink, s0, s1)) in table.into_iter().enumerate() {
                    if pick < prob {
                        let t = r2 * r2 * 0.6 + r2 * 0.4;
                        let scale = Instance::quantize_scale((s0 + (s1 - s0) * t) * size[k]);
                        // fronds and stems must not poke through deadwood anywhere along its length
                        let pad = match arch {
                            ARCH_ROCK | ARCH_DRYSTONE | ARCH_FROSTBLOCK => -0.2,
                            ARCH_FERN | ARCH_BUSH | ARCH_SAPLING | ARCH_TALLGRASS | ARCH_SAGEBRUSH => 0.35 * scale,
                            _ => 0.15,
                        };
                        // nothing woody grows through a trunk, and seedlings come up around the trees that shed the seed
                        let rooted = gap >= pad && (forest < 0.1 || arch != ARCH_BUSH && arch != ARCH_SAPLING || {
                            let near = nearest_tree_spot(face, dir, radius, body.seed, dens * 0.6);
                            near > 0.9 + 0.5 * scale && (arch != ARCH_SAPLING || near < 6.5 || gap_light > 0.4 || rnd(0x5d) < 0.35)
                        });
                        if rooted {
                            out.push(Instance::tilted(local(sink * scale), arch, rot, scale, tilt_n));
                        }
                        break;
                    }
                    pick -= prob;
                }
            }
        }
    }
    out
}

/// Fraction of the ground-cover lattice cells reserved for large props (boulders, deadwood, stumps).
const BIG_SLICE: f32 = 0.035;
/// Share of the ground-cover cells under a cliff that hold a fallen block (a block field; forest.rs under_cliff).
const BLOCK_FIELD: f32 = 0.040;
const OUTCROP_SLICE: f32 = 0.24;

/// Lattices of the streaming layers (must match `Forest::configure`).
pub(crate) const TREE_TILE: f64 = 128.0;
pub(crate) const TREE_CELL: f64 = 4.2;
const GROUND_TILE: f64 = 64.0;
const GROUND_CELL: f64 = 2.1;
const LITTER_TILE: f64 = 16.0;
const LITTER_CELL: f64 = 0.5;

/// View distance of the fine litter layer for a given ground-cover distance (37 m at High).
pub fn litter_radius(ground_radius: f32) -> f32 {
    (ground_radius * 0.17).clamp(16.0, 64.0)
}

/// (quadtree depth, cells per tile edge) of a layer lattice on a body, as `Forest::configure` computes them.
pub(crate) fn lattice_of(radius: f64, tile: f64, cell: f64) -> (u32, u32) {
    let depth = (face_arc(radius) / tile).log2().ceil().clamp(0.0, 30.0) as u32;
    let tile_arc = face_arc(radius) / (1u64 << depth) as f64;
    (depth, ((tile_arc / cell).round() as u32).clamp(1, 32))
}

/// A large prop of the ground-cover layer with everything that belongs to it.
pub struct BigProp {
    /// its lattice cell (global cell coordinates of the ground-cover layer on this face)
    pub cell: (i32, i32),
    /// the prop and its companions (stump of a snapped tree, soil of a windthrow, leaves banked
    /// against a log), in the frame of the tile that owns the cell
    pub insts: Vec<Instance>,
    /// ground it occupies: capsules (end, end, radius) in the body frame
    pub keep_clear: Vec<(DVec3, DVec3, f32)>,
}

/// Distance from `p` (body frame) to the nearest occupied capsule, minus its radius (large when there is none).
fn clear_gap(p: DVec3, caps: &[(DVec3, DVec3, f32)]) -> f32 {
    let mut gap = f32::MAX;
    for (a, b, r) in caps {
        let ab = *b - *a;
        let l2 = ab.length_squared();
        let t = if l2 > 1e-9 { ((p - *a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
        gap = gap.min((p - (*a + ab * t)).length() as f32 - r);
    }
    gap
}

/// Every large prop whose cell lies in the face rectangle `lo`..`hi` (face
/// coordinates) or within about 16 m of it. Cheap: only the few percent of
/// cells whose hash puts them in the large-prop slice are evaluated.
/// The green strip along a brook, 0..1: flat ground a hand to three metres over its water, in patches that close up
/// towards it. Twin of `brook_verge` in planet.wgsl.
fn brook_verge(p: WPos, up_by: f32, slope: f32, arid: f32) -> f32 {
    let ss = procgen::smoothstep;
    let band = ss(0.30, 0.60, up_by) * (1.0 - ss(2.2, 3.6, up_by)) * (1.0 - ss(0.08, 0.18, slope));
    if band <= 0.0 {
        return 0.0;
    }
    let close = 1.0 - ss(0.5, 2.0, up_by);
    band * ss(-0.25, 0.20, procgen::fbm3(p, 1, 2, 2, 0x7c1) + 0.30 * close - 0.25 * ss(0.4, 0.8, arid))
}

/// Groves and gaps: a field of about +-1 with features 50 to 100 m across (see `generate_tile`).
fn grain_at(body: &BodyData, p: WPos) -> f32 {
    procgen::fbm3(p, 5, 9, 2, body.seed ^ 0x6e41)
}

/// 1 in a gap that a fallen giant left in the woods, 15 to 40 m across, 0 under closed canopy (a tenth of the area).
fn gap_at(body: &BodyData, p: WPos) -> f32 {
    procgen::smoothstep(0.62, 0.70, procgen::fbm3(p, 3, 7, 2, body.seed ^ 0xc7) * 0.5 + 0.5)
}

/// How much a slope faces the nearer pole: 1 the shady side, -1 the sunny side, 0 on flat ground and at the equator.
fn pole_facing(up: Vec3, nrm: Vec3) -> f32 {
    let pole = Vec3::Y * up.y.signum();
    let t = (pole - up * pole.dot(up)).normalize_or_zero();
    (nrm.dot(t) * 3.0).clamp(-1.0, 1.0) * procgen::smoothstep(0.08, 0.40, up.y.abs())
}

/// How well a kind of tree lives in the shade of others: 1 beech and fir, 0 birch, larch and everything of open country.
pub(crate) fn shade_tolerance(arch: u32) -> f32 {
    match arch {
        ARCH_BEECH | ARCH_FIR | ARCH_TREE_FERN | ARCH_BANANA => 0.95,
        ARCH_SPRUCE | ARCH_SPRUCE2 => 0.80,
        ARCH_MAPLE | ARCH_MAHOGANY | ARCH_BAMBOO => 0.70,
        ARCH_MANGROVE | ARCH_FIG => 0.50,
        ARCH_OAK | ARCH_OAK2 => 0.38,
        ARCH_SNAG | ARCH_SNAG2 => 0.50,
        ARCH_PINE | ARCH_PINE2 | ARCH_SCOTS_PINE => 0.25,
        ARCH_WILLOW => 0.15,
        ARCH_BIRCH | ARCH_BIRCH2 | ARCH_LARCH => 0.05,
        _ => 0.0,
    }
}

/// Crown radius of a full-size tree in metres, where its outer twigs are (the 90th percentile of the leaves;
/// the test `crown_radii_match_the_meshes` holds it to the models).
pub(crate) fn crown_radius(arch: u32) -> f32 {
    CROWN_RADII.iter().find(|x| x.0 == arch).map(|x| x.1).unwrap_or(1.0)
}

fn trunk_radius(arch: u32) -> f32 {
    if crown_radius(arch) > 6.5 { 0.8 } else { 0.35 }
}

/// (measured on the models)
const CROWN_RADII: &[(u32, f32)] = &[
    (ARCH_OAK, 8.0), (ARCH_OAK2, 5.7), (ARCH_BIRCH, 5.0), (ARCH_BIRCH2, 3.4), (ARCH_BEECH, 7.0),
    (ARCH_MAPLE, 6.2), (ARCH_PINE, 4.6), (ARCH_PINE2, 6.2), (ARCH_SPRUCE, 4.0), (ARCH_SPRUCE2, 2.4),
    (ARCH_SNAG, 3.4), (ARCH_FIR, 3.7), (ARCH_LARCH, 4.3), (ARCH_SCOTS_PINE, 4.8), (ARCH_COCONUT_PALM, 5.4),
    (ARCH_DATE_PALM, 2.5), (ARCH_FAN_PALM, 2.2), (ARCH_TREE_FERN, 2.0), (ARCH_SAGUARO, 1.0), (ARCH_PRICKLY_PEAR, 1.0),
    (ARCH_ACACIA, 4.2), (ARCH_BAOBAB, 7.6), (ARCH_KAPOK, 11.7), (ARCH_MANGROVE, 2.9), (ARCH_BAMBOO, 2.5),
    (ARCH_SNAG2, 3.2), (ARCH_WILLOW, 5.1), (ARCH_JOSHUA_TREE, 2.5), (ARCH_YUCCA, 0.5), (ARCH_MAHOGANY, 10.0),
    (ARCH_FIG, 11.0), (ARCH_BANANA, 1.6),
];

/// How close two crowns may stand, as a share of the sum of their radii: twigs interlock, limbs do not.
const CROWN_ROOM: f32 = 0.66;

/// A place where a tree of the lattice might stand: position in lattice cells from the tile's corner, and its luck.
struct Rival {
    x: f32,
    y: f32,
    r1: f32,
    r2: f32,
    ind: f32,
}

/// The candidates of the tree lattice on and around a tile, known from their hashes alone, and the contest between
/// them for room. A candidate judges its neighbours by the conditions of its own spot (they change over tens of
/// metres, the contest reaches 13 m), so no terrain is evaluated for them and tiles agree across their seams.
struct Rivals {
    n: i32,
    cand: Vec<Rival>,
    // squared length of a step in lattice cells: xx, 2 xy, yy (metres)
    metric: [f32; 3],
}

impl Rivals {
    /// cells looked at around a candidate, and how many rounds of "is my rival itself beaten" are played out
    const REACH: i32 = 3;
    const ROUNDS: i32 = 2;
    const MARGIN: i32 = Self::REACH * (Self::ROUNDS + 1);

    #[allow(clippy::too_many_arguments)]
    fn new(face: usize, lo: (f64, f64), s: f64, cells: u32, g0: (i32, i32), seed: u32, radius: f64, keep: f32) -> Rivals {
        let n = cells as i32 + 2 * Self::MARGIN;
        let mut cand = Vec::with_capacity((n * n) as usize);
        for j in 0..n {
            for i in 0..n {
                let (ci, cj) = (i - Self::MARGIN, j - Self::MARGIN);
                let (gx, gy) = (g0.0 + ci, g0.1 + cj);
                let rnd = |k: u32| (procgen::hash3(gx, gy, 0, seed ^ k) >> 8) as f32 * (1.0 / 16_777_216.0);
                let h0 = procgen::hash3(gx, gy, 0, seed);
                let r1 = if rnd(0x57) > keep { 2.0 } else { rnd(0x51) };
                cand.push(Rival { x: ci as f32 + (h0 & 0xffff) as f32 / 65535.0, y: cj as f32 + (h0 >> 16) as f32 / 65535.0, r1, r2: rnd(0x52), ind: rnd(0x56) });
            }
        }
        let (uc, vc) = (lo.0 + s * 0.5, lo.1 + s * 0.5);
        let c = s / cells as f64;
        let p0 = cube_dir(face, uc, vc);
        let (a, b) = ((cube_dir(face, uc + c, vc) - p0) * radius, (cube_dir(face, uc, vc + c) - p0) * radius);
        Rivals { n, cand, metric: [a.dot(a) as f32, 2.0 * a.dot(b) as f32, b.dot(b) as f32] }
    }

    /// None if the candidate of cell (i, j) has room for its crown; otherwise how far off the nearest trunk of the
    /// trees that shade it out stands (metres). `sprout`: the chance here that a cell holds a tree at all.
    fn room(&self, i: i32, j: i32, sprout: f32, crown: &dyn Fn(&Rival) -> f32) -> Option<f32> {
        // (the verdicts of this contest, so that no rival is judged twice: 0 not yet, 1 stands, 2 beaten)
        let mut seen = [0u8; 400];
        self.beaten(i + Self::MARGIN, j + Self::MARGIN, (i, j), sprout, crown, Self::ROUNDS, &mut seen, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn beaten(&self, i: i32, j: i32, home: (i32, i32), sprout: f32, crown: &dyn Fn(&Rival) -> f32, rounds: i32, seen: &mut [u8; 400], all: bool) -> Option<f32> {
        let me = &self.cand[(j * self.n + i) as usize];
        let ra = crown(me);
        let mut near: Option<f32> = None;
        for y in (j - Self::REACH).max(0)..=(j + Self::REACH).min(self.n - 1) {
            for x in (i - Self::REACH).max(0)..=(i + Self::REACH).min(self.n - 1) {
                let c = &self.cand[(y * self.n + x) as usize];
                // (the chance of a tree changes from cell to cell, so one that is just not sown by the chance here may
                // well stand by the chance there)
                if c.r1 > sprout * 1.4 + 0.05 || c.ind <= me.ind {
                    continue;
                }
                let (dx, dy) = (c.x - me.x, c.y - me.y);
                let d2 = self.metric[0] * dx * dx + self.metric[1] * dx * dy + self.metric[2] * dy * dy;
                if near.is_some_and(|n| n * n <= d2) {
                    continue;
                }
                // (within an arm's length of a larger tree nothing grows, whatever becomes of that tree)
                if d2 < 1.45 * 1.45 {
                    near = Some(d2.sqrt());
                    continue;
                }
                let need = ra + crown(c);
                if c.r1 > sprout || d2 >= need * need {
                    continue;
                }
                let k = ((y - home.1) * 20 + (x - home.0)) as usize; // (home is the corner of a 19-cell window)
                if seen[k] == 0 {
                    let out = rounds > 0 && self.beaten(x, y, home, sprout, crown, rounds - 1, seen, false).is_some();
                    seen[k] = if out { 2 } else { 1 };
                }
                if seen[k] == 1 {
                    near = Some(d2.sqrt());
                    if !all {
                        return near;
                    }
                }
            }
        }
        near
    }
}

/// How far the ground lies under the mean of the ground 40 m around it, in metres: positive in hollows and
/// valley floors, negative on ridges and knolls (about -3 to 3 on Terra). From the broad octaves of the land,
/// which carry nearly all of it.
fn hollow_at(body: &BodyData, dir: DVec3) -> f32 {
    let a = dir.any_orthonormal_vector();
    let b = dir.cross(a);
    let hc = |d: DVec3| {
        let d = d.normalize();
        body.height_layers(WPos::from_d(d * body.radius), d.as_vec3(), 4).h
    };
    let k = 40.0 / body.radius;
    (hc(dir + a * k) + hc(dir - a * k) + hc(dir + b * k) + hc(dir - b * k)) * 0.25 - hc(dir)
}

/// How far under the water of a river stones are still laid, metres: deeper they are not seen.
const STRAND_DEEP: f32 = 0.45;

/// The stone a river has left at a lattice point in its shallows or on its lowest bank, if any: (archetype, scale,
/// metres it is sunk). They lie in bars some ten metres long with clean stretches between, thickest at the waterline,
/// and an upland river carries more and larger ones than one on the plain.
fn strand_stone(body: &BodyData, p: crate::procgen::WPos, above: f32, river: &procgen::River, r1: f32, r2: f32, gravel: bool) -> Option<(u32, f32, f32)> {
    let upland = procgen::smoothstep(4.0, 90.0, river.rise);
    let bar = procgen::smoothstep(-0.12, 0.30, procgen::fbm3(p, 3, 6, 2, body.seed ^ 0x57a4) + 0.18 * upland);
    let line = procgen::smoothstep(-STRAND_DEEP, -0.10, above) * (1.0 - 0.6 * procgen::smoothstep(0.15, 0.5, above));
    // (the fine layer lays gravel, the ground cover's layer single stones; most are small)
    let t = r2 * r2 * r2;
    let (prob, arch, lo, hi) = if gravel { (0.03 + 0.67 * bar, ARCH_PEBBLES, 0.7, 2.2) } else { (0.02 + (0.12 + 0.22 * upland) * bar, ARCH_ROCK, 0.35, 1.2 + 1.3 * upland) };
    (r1 < prob * line).then(|| {
        let scale = Instance::quantize_scale(lo + (hi - lo) * t);
        // (a pebble that only touches the earth is a bead on it: they sit in it by a third)
        (arch, scale, if arch == ARCH_ROCK { 0.26 * scale } else { 0.012 * scale })
    })
}

/// How much of what the sea throws up lies `above` metres over its level on a beach, 0..1: a line a stride or two wide where
/// the last high tide turned, in heaps and gaps, and a thinner one higher up. (terrain.wgsl has the same for the weed.)
fn tide_line(p: crate::procgen::WPos, above: f32) -> f32 {
    if !(0.4..3.0).contains(&above) {
        return 0.0;
    }
    let bend = 0.22 * procgen::fbm3(p, 1, 5, 2, 0x7e1);
    let at = |level: f32, half: f32| 1.0 - procgen::smoothstep(0.25 * half, half, (above - level - bend).abs());
    let heaps = procgen::smoothstep(-0.40, 0.20, procgen::fbm3(p, 1, 3, 2, 0x7e2));
    (at(1.05, 0.13) + 0.45 * at(1.75, 0.13)).min(1.0) * (0.2 + 0.8 * heaps)
}

/// How well the lie of the land suits plants, -1 (ridge, steep face) to 1 (hollow, river bank, lake shore).
fn lie_of_land(body: &BodyData, dir: DVec3, h: f32, slope: f32, river: &procgen::River) -> f32 {
    let hollow = (hollow_at(body, dir) / 3.0).clamp(-1.0, 1.0);
    let bank = if river.d < 1.0e6 { 1.0 - procgen::smoothstep(10.0, 70.0, river.d) } else { 0.0 };
    let shore = if body.has_water { 1.0 - procgen::smoothstep(river.wl + 1.0, river.wl + 14.0, h) } else { 0.0 };
    (0.8 * hollow + 0.8 * bank.max(shore) - 0.6 * procgen::smoothstep(0.10, 0.22, slope)).clamp(-1.0, 1.0)
}

fn big_props_near(face: usize, lo: (f64, f64), hi: (f64, f64), body: &BodyData, stamps: &Stamps) -> Vec<BigProp> {
    let (depth, cells) = lattice_of(body.radius, GROUND_TILE, GROUND_CELL);
    let n = (1i64 << depth) * cells as i64;
    let cell_uv = 2.0 / n as f64;
    let margin = 8;
    let c = |x: f64| ((x + 1.0) / cell_uv).floor() as i64;
    let (x0, x1) = ((c(lo.0) - margin).max(0), (c(hi.0) + margin).min(n - 1));
    let (y0, y1) = ((c(lo.1) - margin).max(0), (c(hi.1) + margin).min(n - 1));
    let mut out = vec![];
    for gy in y0..=y1 {
        for gx in x0..=x1 {
            if let Some(b) = big_prop_at(face, gx as i32, gy as i32, depth, cells, body, stamps) {
                out.push(b);
            }
        }
    }
    out
}

/// The large prop of one ground-cover cell, if it has one. Evaluated in the
/// frame of the tile that owns the cell, so every tile that asks gets the
/// identical answer (that tile draws it; its neighbours keep clear of it).
fn big_prop_at(face: usize, gx: i32, gy: i32, depth: u32, cells: u32, body: &BodyData, stamps: &Stamps) -> Option<BigProp> {
    let radius = body.radius;
    let seed = body.seed ^ 0x9e37 ^ (face as u32 + 1).wrapping_mul(0x85eb_ca6b);
    let rnd = |k: u32| (procgen::hash3(gx, gy, 1, seed ^ k) >> 8) as f32 * (1.0 / 16_777_216.0);
    let r1 = rnd(0x51);
    // a further slice of cells is held for rock ledges; it only comes into play on rock faces
    let extra = r1 >= BIG_SLICE;
    if r1 >= BIG_SLICE + OUTCROP_SLICE {
        return None;
    }
    let (tx, ty) = (gx as u32 / cells, gy as u32 / cells);
    if rnd(0x57) > tile_keep(face, depth, tx, ty) {
        return None;
    }
    let geo = tile_geo(face, depth, tx, ty, radius);
    let inv = geo.frame.transpose();
    let cell_uv = 2.0 / ((1u64 << depth) as f64 * cells as f64);
    let h0 = procgen::hash3(gx, gy, 1, seed);
    let (jx, jy) = ((h0 & 0xffff) as f64 / 65535.0, (h0 >> 16) as f64 / 65535.0);
    let dir = cube_dir(face, -1.0 + (gx as f64 + jx) * cell_uv, -1.0 + (gy as f64 + jy) * cell_uv);
    let up = dir.as_vec3();
    let p = WPos::from_d(dir * radius);
    let (r2, r3) = (rnd(0x52), rnd(0x53));
    let (h, river) = body.height_river(p, up, stamps);
    let wlv = river.wl;
    if h < wlv + 0.5 {
        return None;
    }
    let nrm = body.normal_dir(dir, stamps, 1.0);
    let slope = 1.0 - nrm.dot(up);
    // (no slabs are laid on rock faces any more: the terrain shader cuts the beds into the face itself)
    if extra {
        return None;
    }
    let nl = (inv * nrm.as_dvec3()).as_vec3();
    let tilt_n = Vec2::new(nl.x, nl.z) / nl.y.max(0.3);
    let dens = body.forest_density_wl(p, up, h, slope, body.biome_at(p, up, h, slope).as_ref(), wlv);
    if procgen::cleared(p, stamps) || procgen::glade(p, stamps).is_some_and(|t| t < 1.0) {
        return None;
    }
    let local = |sink: f32| (inv * (dir * (radius + (h - sink) as f64) - geo.origin)).as_vec3();
    let rot = r3;
    let f2 = |k: i32, n: u32, oct: u32, sd: u32| procgen::fbm3(p, k, n, oct, body.seed ^ sd) * 0.5 + 0.5;
    let near_water = if body.has_water { 1.0 - procgen::smoothstep(wlv + 1.0, wlv + 14.0, h) } else { 0.0 };
    let moist = (procgen::fbm3(p, 13, 12, 3, body.seed ^ 0xa1) * 0.6 + 0.5 + near_water * 0.6).clamp(0.0, 1.0);
    let conif = body.conifer_factor(p, up, h);
    let thick = procgen::smoothstep(0.38, 0.68, f2(11, 10, 2, 0xb2));
    let ch = body.climate_height(h, up);
    let rocky = procgen::smoothstep(0.55, 0.8, f2(17, 10, 3, 0xd4));
    let forest = procgen::smoothstep(0.1, 0.5, dens);
    let talus = procgen::smoothstep(0.04, 0.12, slope) * (1.0 - procgen::smoothstep(0.17, 0.24, slope));
    let rests = 1.0 - procgen::smoothstep(0.20, 0.26, slope);
    let barren = !body.biome.vegetation || ch > body.biome.treeline[1] + 150.0;
    let mut out: Vec<Instance> = vec![];
    let mut keep_clear: Vec<(DVec3, DVec3, f32)> = vec![];
    // tile-frame point (x, height, z) -> body frame
    let to_body = |l: Vec3| geo.origin + geo.frame * l.as_dvec3();
    'prop: {
        {
                    let pick = if extra { 0.0 } else { r1 / BIG_SLICE };
                    // (biomes) dry air: boulders without moss, nothing rank growing at their foot; stony biomes have more of them
                    let (dry_stones, frost, snowy, sandy) = body.biome_at(p, up, h, slope).map(|b| ((b.arid > 0.4, b.stones), (b.snow > 0.2 && b.arid <= 0.4) || b.snow > 0.35, b.snow > 0.35, b.sand)).unwrap_or(((false, 0.0), false, false, 0.0));
                    let old = f2(7, 10, 2, 0xc3); // same stand-age field the trees use
                    let dead = if barren { 0.0 } else { forest * rests * (0.35 + 1.1 * old + 0.5 * moist + 0.4 * thick) * (1.0 + 1.2 * gap_at(body, p).max(0.7 * (1.0 - thick))) }; // (what made the gap still lies in it)
                    // (variants inside a biome: no boulder stands in a dune sea, many lie on stone pavement)
                    let rocks_k = body.climate.as_ref().map(|c| {
                        let cp = c.point(body, p, up, h);
                        let zw = (c.zonal_at(cp), c.azonal_weights(cp, (h - body.zero_level()).max(0.0), slope));
                        let k = body.flora.as_ref().map(|f| f.at(Some(&zw)).variation).unwrap_or(1.0);
                        c.vary_at(zw.0, &zw.1, crate::biomes::Climate::variant(cp), k).rocks
                    }).unwrap_or(1.0);
                    // (a block field: below a cliff the blocks that fell from it lie scattered over the ground, single
                    // boulders often bigger than any the weather leaves; a cliff is ground 10 to 16 m higher 18 m off. Below a
                    // high wall, 30 to 45 m higher 50 m off, single blocks have rolled further out)
                    let under_cliff = if rests > 0.0 {
                        let rise = |r: f32| {
                            (0..4).fold(0.0f32, |top, k| {
                                let a = (k as f32 + r3) * std::f32::consts::FRAC_PI_2;
                                let d = (dir * radius + geo.frame.x_axis * (a.cos() * r) as f64 + geo.frame.z_axis * (a.sin() * r) as f64).normalize();
                                top.max(body.height_dir(d, stamps) - h)
                            })
                        };
                        let near = procgen::smoothstep(10.0, 16.0, rise(18.0));
                        let far = if near < 0.4 { 0.4 * procgen::smoothstep(30.0, 45.0, rise(50.0)) } else { 0.0 };
                        // (they come down in the same gullies again and again: heaps some 20 m wide, with bare ground between)
                        near.max(far) * (0.25 + 0.75 * procgen::smoothstep(0.38, 0.62, f2(3, 7, 2, 0xb10c)))
                    } else {
                        0.0
                    };
                    let big: [(u32, f32); 5] = [
                        (ARCH_BOULDER, ((0.002 + 0.03 * talus * (1.0 - procgen::smoothstep(0.6, 0.9, sandy)) + 0.012 * rocky + 0.006 * dry_stones.1 + BLOCK_FIELD * under_cliff) * rests * rocks_k.max(under_cliff) / BIG_SLICE).min(0.6 + 0.35 * under_cliff)),
                        (ARCH_LOG, 0.0045 * dead / BIG_SLICE),
                        (ARCH_FALLEN, 0.0030 * dead / BIG_SLICE),
                        (ARCH_WINDTHROW, 0.0022 * dead * (0.4 + conif) / BIG_SLICE),
                        (ARCH_STUMP, 0.0010 * dead / BIG_SLICE),
                    ];
                    let mut pk = pick;
                    let mut chosen = None;
                    for (a, pr) in big {
                        if pk < pr {
                            chosen = Some(a);
                            break;
                        }
                        pk -= pr;
                    }
                    let Some(arch) = chosen else { break 'prop };
                    let t = r2 * r2 * 0.6 + r2 * 0.4;
                    // ground point (tile frame) at a horizontal offset from this cell's point
                    let ground = |dx: f32, dz: f32| -> Vec3 {
                        let d = (dir * radius + geo.frame.x_axis * dx as f64 + geo.frame.z_axis * dz as f64).normalize();
                        let hh = body.height_dir(d, stamps);
                        (inv * (d * (radius + hh as f64) - geo.origin)).as_vec3()
                    };
                    let here = local(0.0);
                    let trees = tree_candidates(face, dir, radius, body.seed, &geo);
                    let hits_tree = |a: Vec2, b: Vec2, r: f32| trees.iter().any(|t| seg_dist(*t, a, b) < r + 0.55);
                    match arch {
                        ARCH_BOULDER => {
                            let rs = body.flora.as_ref().map(|f| f.base.rock_scale).unwrap_or(1.0);
                            let at = Vec2::new(here.x, here.z);
                            // (a fallen block is bigger than the weather's boulders, unless a tree stands too close for it:
                            // then it is an ordinary boulder, not none)
                            let mut scale = Instance::quantize_scale((0.5 + 1.0 * t + under_cliff * (0.6 * r2 + 0.9 * r2.powi(6))) * rs);
                            if under_cliff > 0.0 && hits_tree(at, at, 2.3 * scale) {
                                scale = Instance::quantize_scale((0.5 + 1.0 * t) * rs);
                            }
                            if hits_tree(at, at, 2.3 * scale) {
                                break 'prop;
                            }
                            // (frost ground: about two boulders in three are angular blocks split off by frost; in a sand
                            // sea a boulder stands half drowned in the sand)
                            if frost && (snowy || r3 < 0.65) {
                                let fs = Instance::quantize_scale(0.9 + 1.3 * t);
                                out.push(Instance::tilted(here - Vec3::Y * if snowy { 0.22 } else { 0.08 } * fs, ARCH_FROSTBLOCK, rot, fs, tilt_n));
                                keep_clear.push((to_body(here), to_body(here), 0.9 * fs));
                                break 'prop;
                            }
                            let sink = 0.12 + 0.75 * procgen::smoothstep(0.7, 1.0, sandy);
                            let stone = if dry_stones.0 { ARCH_DRYBOULDER } else { arch };
                            out.push(Instance::tilted(here - Vec3::Y * sink * scale, stone, rot, scale, tilt_n));
                            keep_clear.push((to_body(here), to_body(here), 2.0 * scale));
                            // (in a block field, smaller blocks lie round it where they broke off on landing)
                            if under_cliff > 0.35 {
                                for k in 0..(5 + (r3 * 12.0) as u32) {
                                    let ang = rnd(0x1b0 + k) * std::f32::consts::TAU;
                                    let rr = (2.2 + 1.0 * rnd(0x1b8 + k)) * scale + 1.0 + 0.45 * k as f32;
                                    let g = ground(ang.cos() * rr, ang.sin() * rr);
                                    let fs = Instance::quantize_scale(scale * (0.25 + 0.6 * rnd(0x1c0 + k).powi(2)));
                                    if !hits_tree(Vec2::new(g.x, g.z), Vec2::new(g.x, g.z), 2.3 * fs) {
                                        out.push(Instance::tilted(g - Vec3::Y * 0.15 * fs, stone, rnd(0x1c8 + k), fs, tilt_n));
                                        keep_clear.push((to_body(g), to_body(g), 2.0 * fs));
                                    }
                                }
                            }
                            // Frost and sun break it up: chips and lumps lie half buried against its foot, most of them on the
                            // downhill side, few further out. In dry country this is all there is at its foot.
                            if forest < 0.5 && sandy < 0.7 {
                                let small = if dry_stones.0 { ARCH_DRYSTONE } else { ARCH_ROCK };
                                let n = (5.0 * scale) as u32 + 5;
                                for k in 0..n {
                                    let ang = (k as f32 + 1.4 * rnd(0x1d0 + k)) / n as f32 * std::f32::consts::TAU;
                                    let down = 0.5 + 0.5 * Vec2::new(ang.cos(), ang.sin()).dot(tilt_n.normalize_or_zero());
                                    let far = rnd(0x1f0 + k);
                                    if rnd(0x210 + k) > 0.45 + 0.5 * down {
                                        continue;
                                    }
                                    let rr = (1.9 + 1.3 * far * far) * scale;
                                    let g = ground(ang.cos() * rr, ang.sin() * rr);
                                    let size = rnd(0x230 + k);
                                    let fs = Instance::quantize_scale(0.35 + (0.5 + 0.7 * scale.min(1.5)) * size * size * (1.0 - 0.5 * far));
                                    out.push(Instance::tilted(g - Vec3::Y * 0.22 * fs, small, rnd(0x250 + k), fs, tilt_n));
                                }
                            }
                            // What gathers at the foot of a stone: drifted leaves or cones under trees,
                            // ranker grass in the open where nothing grazes or mows right up to it.
                            if !barren && !dry_stones.0 {
                                let n = (9.0 * scale) as usize + 6;
                                for k in 0..n {
                                    let ang = (k as f32 + rnd(0x110 + k as u32)) / n as f32 * std::f32::consts::TAU;
                                    let rr = (2.35 + 0.45 * rnd(0x130 + k as u32)) * scale; // the stone itself reaches 1.8 to 2.5 x scale
                                    let g = ground(ang.cos() * rr, ang.sin() * rr);
                                    let pick = rnd(0x150 + k as u32);
                                    let yaw = rnd(0x170 + k as u32);
                                    if forest > 0.5 {
                                        // heaps of leaves in the angle between stone and ground, most on the uphill side
                                        let uphill = 0.5 - 0.5 * (Vec2::new(ang.cos(), ang.sin()).dot(tilt_n.normalize_or_zero()));
                                        if conif < 0.6 && pick < 0.45 + 0.4 * uphill {
                                            // the windrow lies along the stone's flank
                                            out.push(Instance::tilted(g, ARCH_DRIFT, ang / std::f32::consts::TAU + 0.25 + (yaw - 0.5) * 0.12, 0.8 + 0.9 * pick, tilt_n));
                                        } else if pick < 0.8 {
                                            out.push(Instance::tilted(g + Vec3::Y * 0.02, if conif < 0.6 { ARCH_LEAFLITTER } else { ARCH_CONES }, yaw, 1.0 + 0.4 * pick, tilt_n));
                                        }
                                    } else {
                                        // nothing grazes right up to a stone: a collar of rank, taller grass
                                        out.push(Instance::tilted(g, ARCH_TURF, yaw, 1.7 + 1.1 * pick, tilt_n));
                                    }
                                }
                            }
                        }
                        ARCH_STUMP => {
                            let scale = Instance::quantize_scale(0.7 + 0.7 * t);
                            if hits_tree(Vec2::new(here.x, here.z), Vec2::new(here.x, here.z), 0.5) {
                                break 'prop;
                            }
                            out.push(Instance::tilted(here, arch, rot, scale, tilt_n));
                            keep_clear.push((to_body(here), to_body(here), 0.45 * scale));
                        }
                        _ => {
                            // Trees fall downhill more often than not; old logs lie any way they ended up.
                            let steepness = tilt_n.length();
                            let mut yaw = rot;
                            if steepness > 0.06 {
                                let down = tilt_n.y.atan2(tilt_n.x) / std::f32::consts::TAU;
                                let w = rnd(0x59);
                                yaw = if arch != ARCH_LOG || w < 0.6 { down + (r3 - 0.5) * 0.14 } else { down + 0.25 + (r3 - 0.5) * 0.12 };
                            }
                            let yaw = Instance::quantize_yaw(yaw);
                            let ang = yaw * std::f32::consts::TAU;
                            let axis = Vec2::new(ang.cos(), ang.sin());
                            // (span along the trunk, scale range, trunk radius at scale 1)
                            let (span, s0, s1, trunk_r) = match arch {
                                ARCH_LOG => (LOG_SPAN, 0.7, 1.25, 0.24),
                                ARCH_FALLEN => (FALLEN_SPAN, 0.7, 1.2, 0.25),
                                _ => (WINDTHROW_SPAN, 0.75, 1.25, 0.30),
                            };
                            let scale = Instance::quantize_scale(s0 + (s1 - s0) * t);
                            // a snapped top lies beside its stump: butt a little way down the fall line
                            let off = if arch == ARCH_FALLEN { axis * (0.5 + 0.9 * rnd(0x5a)) } else { Vec2::ZERO };
                            let Some((pos, tilt)) = rest_on_ground(&ground, off, axis, (span.0 * scale, span.1 * scale), tilt_n) else { break 'prop };
                            let a2 = Vec2::new(pos.x, pos.z) + axis * span.0 * scale;
                            let b2 = Vec2::new(pos.x, pos.z) + axis * span.1 * scale;
                            if hits_tree(a2, b2, 0.35 * scale) {
                                break 'prop;
                            }
                            out.push(Instance::tilted(pos, arch, yaw, scale, tilt));
                            // point on the prop's axis (tile frame), following its tilt
                            let along = |x: f32, side: f32| {
                                let q = Vec2::new(pos.x, pos.z) + axis * x + Vec2::new(-axis.y, axis.x) * side;
                                Vec3::new(q.x, pos.y - tilt.dot(q - Vec2::new(pos.x, pos.z)), q.y)
                            };
                            // the whole trunk keeps small plants out, not just its middle; limbs and
                            // broken crowns of fallen tops need more room than a bare log
                            let reach = if arch == ARCH_LOG { trunk_r + 0.12 } else { trunk_r + 0.3 };
                            keep_clear.push((to_body(along(span.0 * scale, 0.0)), to_body(along(span.1 * scale, 0.0)), reach * scale));
                            if arch == ARCH_FALLEN {
                                out.push(Instance::tilted(here, ARCH_STUMP, r3, scale, tilt_n));
                                keep_clear.push((to_body(here), to_body(here), 0.45 * scale));
                            }
                            if arch == ARCH_WINDTHROW {
                                // the upturned root plate, the scar it tore out and the soil slumped beneath it
                                out.push(Instance::tilted(pos, ARCH_MOUND, yaw, scale, tilt));
                                keep_clear.push((to_body(along(-1.9 * scale, 0.0)), to_body(along(0.5 * scale, 0.0)), 1.6 * scale));
                            }
                            // Leaves drift against deadwood: banked on the uphill side where the log lies
                            // across the slope, a thinner line on one side on level ground. Broadleaf stands only.
                            if conif < 0.6 && !barren {
                                let perp = Vec2::new(-axis.y, axis.x);
                                // tilt points downhill; the uphill side is against it
                                let cross = -tilt_n.dot(perp);
                                let side = if cross.abs() > 0.05 { cross.signum() } else if rnd(0x5b) < 0.5 { 1.0 } else { -1.0 };
                                let banked = procgen::smoothstep(0.05, 0.25, cross.abs());
                                let rows: &[(f32, f32, f32)] = if banked > 0.3 { &[(0.34, 0.035, 1.3), (0.10, 0.10, 1.15)] } else { &[(0.22, 0.03, 1.15)] };
                                let len = (span.1 - span.0) * scale * if arch == ARCH_LOG { 1.0 } else { 0.45 };
                                let n = (len / 0.55) as usize;
                                for k in 0..n {
                                    let x = span.0 * scale + (k as f32 + 0.5) * len / n as f32 + (rnd(0x60 + k as u32) - 0.5) * 0.3;
                                    for (ri, &(gap, lift, sc)) in rows.iter().enumerate() {
                                        if rnd(0x80 + (k * 2 + ri) as u32) > 0.55 + 0.4 * banked {
                                            continue;
                                        }
                                        let d = (trunk_r * scale + gap) * side;
                                        let q = Vec2::new(pos.x, pos.z) + axis * x + perp * d;
                                        let g = ground(q.x - here.x, q.y - here.z);
                                        // the row against the trunk is a heap with depth, the outer row loose leaves
                                        if gap < 0.3 {
                                            // lengthwise along the trunk, overlapping into one uneven bank
                                            out.push(Instance::tilted(g, ARCH_DRIFT, yaw + (rnd(0xa0 + (k * 2 + ri) as u32) - 0.5) * 0.06 + if rnd(0xc0 + k as u32) < 0.5 { 0.5 } else { 0.0 }, sc * (0.65 + 0.35 * banked + 0.3 * rnd(0xe0 + k as u32)), tilt_n));
                                        } else {
                                            out.push(Instance::tilted(g + Vec3::Y * lift * banked.max(0.3), ARCH_LEAFLITTER, rnd(0xa0 + (k * 2 + ri) as u32), sc, tilt_n));
                                        }
                                    }
                                }
                            }
                        }
                    }
        }
    }
    if out.is_empty() {
        return None;
    }
    Some(BigProp { cell: (gx, gy), insts: out, keep_clear })
}

/// Area of a tile relative to one at the face centre (cells are thinned by it,
/// so the density per square metre is the same all over the globe).
fn tile_keep(face: usize, depth: u32, x: u32, y: u32) -> f32 {
    let s = 2.0 / (1u64 << depth) as f64;
    let (uc, vc) = (-1.0 + (x as f64 + 0.5) * s, -1.0 + (y as f64 + 0.5) * s);
    let e = 1e-4;
    let p0 = cube_dir(face, uc, vc);
    let area = (cube_dir(face, uc + e, vc) - p0).cross(cube_dir(face, uc, vc + e) - p0).length() / (e * e * std::f64::consts::FRAC_PI_4 * std::f64::consts::FRAC_PI_4);
    area.min(1.0) as f32
}


fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let t = if ab.length_squared() > 1e-6 { ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
    (p - (a + ab * t)).length()
}

/// Where trees may stand around `dir`: the jittered points of the tree lattice
/// in the 7x7 cells around it, as (x, z) in the frame of `geo`. A point is a
/// candidate, not necessarily a tree, so keeping clear of all of them is
/// slightly conservative but needs no terrain evaluation.
fn tree_candidates(face: usize, dir: DVec3, radius: f64, body_seed: u32, geo: &TileGeo) -> Vec<Vec2> {
    let inv = geo.frame.transpose();
    let mut out = Vec::with_capacity(49);
    tree_spots(face, dir, radius, body_seed, 3, |_, _, d| {
        let l = inv * (d * radius - geo.origin);
        out.push(Vec2::new(l.x as f32, l.z as f32));
    });
    out
}

/// Distance in metres from `dir` to the nearest place where a tree probably stands, given the chance `sprout` that a
/// cell of the tree lattice holds one. Knows nothing of the trees that lost the contest for room, so it errs on the safe side.
fn nearest_tree_spot(face: usize, dir: DVec3, radius: f64, body_seed: u32, sprout: f32) -> f32 {
    let mut near = f64::MAX;
    let seed = body_seed ^ (face as u32 + 1).wrapping_mul(0x85eb_ca6b);
    tree_spots(face, dir, radius, body_seed, 2, |gx, gy, d| {
        if (procgen::hash3(gx, gy, 0, seed ^ 0x51) >> 8) as f32 * (1.0 / 16_777_216.0) < sprout {
            near = near.min((d - dir).length_squared());
        }
    });
    (near.sqrt() * radius) as f32
}

/// Calls `f` with the cell and the direction of every point of the tree lattice within `reach` cells of `dir`.
fn tree_spots(face: usize, dir: DVec3, radius: f64, body_seed: u32, reach: i64, mut f: impl FnMut(i32, i32, DVec3)) {
    let depth = (face_arc(radius) / TREE_TILE).log2().ceil().clamp(0.0, 30.0) as u32;
    let tile_arc = face_arc(radius) / (1u64 << depth) as f64;
    let cells = ((tile_arc / TREE_CELL).round() as u32).clamp(1, 32);
    let n = (1u64 << depth) as f64 * cells as f64;
    let cell_uv = 2.0 / n;
    // face coordinates of `dir` (inverse of cube_dir, found by projecting on the face axes)
    let (fc, fu, fv) = FACES[face];
    let k = dir.dot(fc);
    if k <= 1e-6 {
        return;
    }
    let (a, b) = (dir.dot(fu) / k, dir.dot(fv) / k);
    let (u, v) = (a.atan() / std::f64::consts::FRAC_PI_4, b.atan() / std::f64::consts::FRAC_PI_4);
    // cube_dir may use either mapping; verify and fall back to the linear one
    let (u, v) = if (cube_dir(face, u, v) - dir).length() < 1e-6 { (u, v) } else { (a, b) };
    let seed = body_seed ^ (face as u32 + 1).wrapping_mul(0x85eb_ca6b);
    let (cx, cy) = (((u + 1.0) / cell_uv).floor() as i64, ((v + 1.0) / cell_uv).floor() as i64);
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let (gx, gy) = (cx + dx, cy + dy);
            if gx < 0 || gy < 0 || gx as f64 >= n || gy as f64 >= n {
                continue;
            }
            let h0 = procgen::hash3(gx as i32, gy as i32, 0, seed);
            let jx = (h0 & 0xffff) as f64 / 65535.0;
            let jy = (h0 >> 16) as f64 / 65535.0;
            f(gx as i32, gy as i32, cube_dir(face, -1.0 + (gx as f64 + jx) * cell_uv, -1.0 + (gy as f64 + jy) * cell_uv));
        }
    }
}

/// Rest a long prop on the ground. The prop lies along `axis` (unit, tile xz)
/// from `span.0` to `span.1` metres either side of its origin, which sits at the
/// horizontal offset `off` from the lattice point. The ground is sampled every
/// metre or so under it; the prop is laid on the least-squares line through the
/// samples and lifted until it clears every bump, i.e. it rests on its contact
/// points. Returns None where it would bridge a hollow or straddle a ridge by
/// more than a log can plausibly do. Result: origin position and tilt.
fn rest_on_ground(ground: &dyn Fn(f32, f32) -> Vec3, off: Vec2, axis: Vec2, span: (f32, f32), tilt_n: Vec2) -> Option<(Vec3, Vec2)> {
    let len = span.1 - span.0;
    let n = ((len / 1.3).ceil() as usize).clamp(3, 12);
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let x = span.0 + len * i as f32 / n as f32;
        let g = ground(off.x + axis.x * x, off.y + axis.y * x);
        pts.push((x, g.y));
    }
    let m = pts.len() as f32;
    let (sx, sy) = pts.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
    let (mx, my) = (sx / m, sy / m);
    let (sxx, sxy) = pts.iter().fold((0.0, 0.0), |a, p| (a.0 + (p.0 - mx) * (p.0 - mx), a.1 + (p.0 - mx) * (p.1 - my)));
    let b = sxy / sxx.max(1e-6);
    if b.abs() > 0.75 {
        return None; // steeper than 37 degrees along its length: it would have slid
    }
    let mut hi = f32::MIN;
    let mut lo = f32::MAX;
    for (x, y) in &pts {
        let r = y - (my + b * (x - mx));
        hi = hi.max(r);
        lo = lo.min(r);
    }
    // lifted by `hi` the prop touches the highest bump; the deepest hollow under it is then hi - lo
    if hi - lo > 0.22 + 0.035 * len {
        return None;
    }
    let origin = ground(off.x, off.y);
    let y0 = my + b * (0.0 - mx) + hi - 0.03;
    // ground gradient: `b` along the axis, the terrain's own slope across it
    let perp = Vec2::new(-axis.y, axis.x);
    let cross = -tilt_n.dot(perp);
    let grad = axis * b + perp * cross;
    Some((Vec3::new(origin.x, y0, origin.z), -grad))
}

#[cfg(test)]
mod scan_tests {
    use super::*;

    /// Leaving out the tiles known from the last scan finds the same missing tiles, in the same order, as looking at
    /// every tile in range.
    #[test]
    fn every_planted_tree_of_a_town_is_drawn() {
        let mut f = Forest::new(400.0, 60.0, 20_000.0, &[]);
        let tree = |i: usize| Instance::new(Vec3::new((i % 80) as f32 * 9.0 - 300.0, 0.0, (i / 80) as f32 * 9.0 - 300.0), 1, 0.0, 1.0);
        let all: Vec<_> = (0..5000).map(tree).collect();
        let ups = f.set_extra(all.clone(), Vec3::ZERO);
        assert_eq!(ups.len(), EXTRA_SLOTS as usize, "every slot is told what it holds");
        assert_eq!(ups.iter().map(|u| u.instances.len()).sum::<usize>(), 5000);
        assert!(ups.iter().all(|u| u.slot >= f.extra_slot && u.slot < f.loose_base && u.instances.len() <= TILE_CAP));
        assert!(f.set_extra(all.clone(), Vec3::X).is_empty(), "nothing changed");
        // the order of the list says nothing: the same trees need no upload
        assert!(f.set_extra(all.iter().rev().copied().collect(), Vec3::ZERO).is_empty());
        // fewer: slots that held trees are emptied
        assert!(f.set_extra(all[..100].to_vec(), Vec3::ZERO).iter().skip(1).all(|u| u.instances.is_empty()));
        // more than there is room for: the nearest stay
        let far = (0..EXTRA_SLOTS as usize * TILE_CAP).map(|i| Instance::new(Vec3::new(5000.0 + i as f32 * 0.1, 0.0, 0.0), 1, 0.0, 1.0));
        let ups = f.set_extra(far.chain(all.iter().copied()).collect(), Vec3::ZERO);
        let near = ups.iter().flat_map(|u| u.instances.iter()).filter(|t| t.pos[0] < 1000.0).count();
        assert_eq!(near, 5000);
        f.forget_extra();
        assert_eq!(f.set_extra(vec![], Vec3::ZERO).len(), EXTRA_SLOTS as usize);
    }

    #[test]
    fn a_scan_from_what_is_known_misses_no_tile() {
        let radius = 320_000.0;
        let mut f = Forest::new(900.0, 150.0, radius, &[]);
        let mut cam = DVec3::new(0.3, 0.9, 0.2).normalize() * radius;
        let mut last: Option<DVec3> = None;
        let (mut new, mut all) = (0, 0);
        for i in 0..60 {
            // steps of a walk, a fast flight and now and then a jump
            let far = [13.0, 13.0, 40.0, 110.0, 13.0, 700.0][i % 6];
            let dir = DVec3::new((i as f64 * 0.7).sin(), 0.3, (i as f64 * 0.9).cos());
            cam = (cam + dir.normalize() * far).normalize() * radius;
            for li in 0..f.layers.len() {
                let layer = &f.layers[li];
                let r = layer.cfg.radius as f64;
                let look = |inside: f64| {
                    let mut out = vec![];
                    for face in 0..6 {
                        scan(face, 0, 0, 0, layer, li as u8, cam, radius, 1.0, inside, &mut out);
                    }
                    out
                };
                let full = look(0.0);
                let quick = look(last.map_or(0.0, |p| r - p.distance(cam) - 0.01));
                assert_eq!(full, quick, "step {i}, layer {li}");
                (new, all) = (new + quick.len(), all + layer.resident.len());
                let layer = &mut f.layers[li];
                let out = r + layer.tile_arc * 1.5;
                layer.resident.retain(|_, (_, g)| g.origin.distance(cam) <= out);
                for (_, k) in quick {
                    let geo = tile_geo(k.face as usize, layer.depth, k.x, k.y, radius);
                    layer.resident.insert(k, (0, geo));
                }
            }
            last = Some(cam);
        }
        assert!(new > 500 && all > new * 3, "{new} {all}");
    }

    /// A made glade has no trees, but it is no lawn: plants grow in it, more of them in its rim than in its middle, and
    /// its edge is no circle.
    #[test]
    fn a_glade_is_wild_and_ragged() {
        let cosmos = crate::universe::Cosmos::build(crate::universe::Universe::default_system(42, 320_000.0), 42, 40.0).unwrap();
        let data = &cosmos.bodies[cosmos.home].data;
        let bare = Stamps::default();
        let site = (0..400)
            .map(|i| crate::universe::Site::new(cosmos.home, data.radius, (i % 20) as f64 * 5.0 - 50.0, (i / 20) as f64 * 17.0))
            .find(|s| {
                let ok = |x: f64, z: f64| {
                    let (dir, p) = (s.dir(x, z), WPos::from_d(s.dir(x, z) * data.radius));
                    let h = data.height_dir(dir, &bare);
                    let slope = 1.0 - data.normal_dir(dir, &bare, 1.0).dot(dir.as_vec3());
                    h > 60.0 && slope < 0.08 && data.forest_density(p, dir.as_vec3(), h, slope) > 0.6
                };
                ok(0.0, 0.0) && ok(80.0, 0.0) && ok(-80.0, 0.0) && ok(0.0, 80.0) && ok(0.0, -80.0)
            })
            .expect("level woods somewhere");
        let r = 70.0f32;
        let centre = site.dir(0.0, 0.0) * data.radius;
        let stamps = Arc::new(Stamps::new(vec![crate::procgen::Stamp { road: None, center: WPos::from_d(centre), radius: r, height: 0.0, kind: procgen::GLADE, falloff: r * 0.65 }]));
        let mut f = Forest::new(400.0, 120.0, data.radius, &[]);
        while f.update(centre, data, &stamps, 64).len() + f.pending_count() > 0 {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        // (plants by how far out they stand; trees by layer 0)
        let (mut trees, mut far_in, mut middle, mut rim) = (0, f32::MAX, 0, 0);
        let mut nearest = [f32::MAX; 12];
        for (k, v) in &f.data {
            let geo = f.geo_of(*k);
            for i in v.iter() {
                let p = geo.origin + geo.frame * Vec3::from(i.pos).as_dvec3();
                let local = site.to_local(p);
                let d = Vec2::new(local.x as f32, local.z as f32).length();
                if k.layer == 0 {
                    trees += 1;
                    far_in = far_in.min(d);
                    let a = ((local.z.atan2(local.x) / std::f64::consts::TAU + 1.0).fract() * 12.0) as usize % 12;
                    nearest[a] = nearest[a].min(d);
                } else if k.layer == 1 {
                    middle += (d < 0.5 * r) as u32;
                    rim += (d > 0.75 * r && d < 1.05 * r) as u32;
                }
            }
        }
        assert!(trees > 100 && far_in > 0.5 * r, "{trees} trees, the nearest {far_in} m from the middle");
        let area = |a: f32, b: f32| (b * b - a * a) * std::f32::consts::PI;
        let (m, e) = (middle as f32 / area(0.0, 0.5 * r), rim as f32 / area(0.75 * r, 1.05 * r));
        assert!(m > 0.02 && e > 1.2 * m, "{m} plants a square metre in the middle, {e} in the rim");
        let near = |f: fn(f32, f32) -> f32, z: f32| nearest.iter().fold(z, |a, b| f(a, *b));
        assert!(near(f32::max, 0.0) - near(f32::min, f32::MAX) > 0.15 * r, "the edge is a circle: {nearest:?}");
    }

    /// A river lies in stones: gravel and single stones in its shallows, more of them where it runs high above the sea,
    /// and nothing that belongs on dry land stands in the water with them.
    #[test]
    fn rivers_lie_in_their_own_stones() {
        let cosmos = crate::universe::Cosmos::build(crate::universe::Universe::default_system(42, 320_000.0), 42, 40.0).unwrap();
        let body = &cosmos.bodies[cosmos.home].data;
        let bare = Stamps::default();
        let (mut places, mut stony, mut stones, mut k) = (0, 0, 0, 0);
        while places < 24 && k < 400_000 {
            k += 1;
            let h3 = |n: i32| procgen::hashf3(k, n, 0, 5) as f64 - 0.5;
            let d = DVec3::new(h3(0), h3(1), h3(2)).normalize();
            let (h, r) = body.height_river(WPos::from_d(d * body.radius), d.as_vec3(), &bare);
            if r.d > 25.0 || r.rise < 3.0 || r.delta > 0.0 || (h - r.wl).abs() > 0.3 {
                continue;
            }
            places += 1;
            let mut here = 0;
            for (layer, tile, cell) in [(1u8, GROUND_TILE, GROUND_CELL), (2, LITTER_TILE, LITTER_CELL)] {
                let (depth, cells) = lattice_of(body.radius, tile, cell);
                let (face, u, v) = crate::terrain::dir_to_face_uv(d);
                let s = 2.0 / (1u64 << depth) as f64;
                let key = TileKey { layer, face: face as u8, x: ((u + 1.0) / s) as u32, y: ((v + 1.0) / s) as u32 };
                let geo = tile_geo(face, depth, key.x, key.y, body.radius);
                for i in generate_tile(key, depth, cells, body, &bare) {
                    let p = geo.origin + geo.frame * Vec3::from(i.pos).as_dvec3();
                    let (h, r) = body.height_river(WPos::from_d(p.normalize() * body.radius), p.normalize().as_vec3(), &bare);
                    if h < r.wl && r.rise > 0.0 && r.delta == 0.0 && i.arch() != crate::treegen::ARCH_FAUNA {
                        assert!(matches!(i.arch(), ARCH_ROCK | ARCH_PEBBLES), "archetype {} stands {} m deep in a river", i.arch(), r.wl - h);
                        assert!(r.wl - h <= STRAND_DEEP + 0.1, "a stone {} m deep", r.wl - h);
                        here += 1;
                    }
                }
            }
            stony += (here > 0) as u32;
            stones += here;
        }
        println!("{stones} stones in the water at {stony} of {places} river places");
        assert!(places == 24 && stony > 12 && stones > 200, "{stones} stones at {stony} of {places} places");
    }

    /// After a terrain edit every tile holds what grows on the new ground, only those near it were grown again, and
    /// none was ever missing meanwhile, also when the next edit comes before the first one's tiles.
    #[test]
    fn an_edit_grows_only_the_tiles_near_it_again() {
        let cosmos = crate::universe::Cosmos::build(crate::universe::Universe::default_system(42, 320_000.0), 42, 40.0).unwrap();
        let home = &cosmos.bodies[cosmos.home];
        let data = &home.data;
        let bare = Arc::new(Stamps::default());
        // (a wooded place)
        let site = (0..400)
            .map(|i| crate::universe::Site::new(cosmos.home, data.radius, (i % 20) as f64 * 5.0 - 50.0, (i / 20) as f64 * 17.0))
            .find(|s| {
                let (dir, p) = (s.dir(0.0, 0.0), WPos::from_d(s.dir(0.0, 0.0) * data.radius));
                let h = data.height_dir(dir, &bare);
                h > 60.0 && data.forest_density(p, dir.as_vec3(), h, 1.0 - data.normal_dir(dir, &bare, 1.0).dot(dir.as_vec3())) > 0.7
            })
            .expect("woods somewhere");
        let at = site.dir(0.0, 0.0) * data.radius;
        let mut f = Forest::new(1200.0, 60.0, data.radius, &[]);
        let run = |f: &mut Forest, stamps: &Arc<Stamps>| {
            let mut uploads = 0;
            loop {
                uploads += f.update(at, data, stamps, 64).len();
                if f.pending_count() == 0 {
                    return uploads;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        run(&mut f, &bare);
        let tiles = f.resident_tiles();
        let slots: TileMap<u32> = f.layers.iter().flat_map(|l| l.resident.iter().map(|(k, (s, _))| (*k, *s))).collect();
        let before = f.data.clone();
        f.cleared_slots.clear();
        let dig = |x: f64| crate::procgen::Stamp { road: None, center: WPos::from_d(site.dir(x, 10.0) * data.radius), radius: 20.0, height: -6.0, kind: 1.0, falloff: 8.0 };
        let mut stamps = bare;
        for x in [-500.0, 0.0] {
            let s = dig(x);
            stamps = Arc::new(stamps.pushed(s));
            f.edited(s.center.to_d(), crate::stamp_grid::reach(&s));
            f.update(at, data, &stamps, 1);
            assert_eq!(f.resident_tiles(), tiles, "no tile goes missing");
        }
        let again = run(&mut f, &stamps);
        assert!(f.stale.is_empty() && again > 0 && f.cleared_slots.is_empty());
        let far = f.data.iter().filter(|(k, v)| Arc::ptr_eq(v, &before[*k])).count();
        assert!(far * 4 > tiles, "{far} of {tiles} tiles were left as they were");
        let mut changed = 0;
        for (k, v) in &f.data {
            let l = &f.layers[k.layer as usize];
            assert_eq!(l.resident[k].0, slots[k]);
            let fresh = generate_tile(*k, l.depth, l.cells, data, &stamps);
            assert!(bytemuck::cast_slice::<Instance, u8>(v) == bytemuck::cast_slice::<Instance, u8>(&fresh), "{k:?}");
            changed += (bytemuck::cast_slice::<Instance, u8>(v) != bytemuck::cast_slice::<Instance, u8>(&before[k])) as usize;
        }
        assert!(changed > 0, "the edits touched some plants");
        assert_eq!(f.instance_count(), f.data.values().map(|v| v.len()).sum::<usize>());
    }
}

#[cfg(test)]
mod site_tests {
    /// Every plant a biome lists must be something the engine can place; names without a model are printed.
    #[test]
    fn every_listed_species_exists() {
        let old = ["oak", "oak2", "beech", "maple", "birch", "birch2", "spruce", "spruce2", "pine", "pine2", "snag"];
        let cover = crate::biomes::COVER_KINDS;
        let is_tree = |n: &str| old.contains(&n) || super::LIBRARY_TREES.iter().any(|(_, k)| *k == n);
        let mut unknown: Vec<String> = vec![];
        let mut thin: Vec<String> = vec![];
        for d in crate::biomes::BIOMES {
            for (n, _) in d.vegetation {
                if !is_tree(n) && !cover.contains(n) {
                    unknown.push(format!("{}:{}", d.name, n));
                }
            }
            let trees = d.vegetation.iter().filter(|(n, _)| is_tree(n)).count();
            println!("{:28} forest {:.2} stand {:.2} open {:.3}  {} tree species", d.name, d.forest, d.stand, d.open, trees);
            if (d.forest * d.stand > 0.05 || d.open > 0.0) && trees < 2 && d.name != "mangrove" && d.name != "marsh" {
                thin.push(d.name.to_string());
            }
        }
        println!("species names without a model: {:?}", unknown);
        assert!(unknown.is_empty(), "biomes list plants nothing can place: {unknown:?}");
        assert!(thin.is_empty(), "biomes with trees but fewer than two species: {thin:?}");
    }

    use super::*;

    /// The table the layout spaces trees by holds for the models it is about.
    #[test]
    fn crown_radii_match_the_meshes() {
        let mut wrong = vec![];
        for (k, a) in crate::treegen::build_archetypes().iter().enumerate().filter(|(_, a)| a.species.form.is_tree()) {
            let mut r: Vec<f32> = a.lods[0].vertices.iter().filter(|v| v.pos[1] > a.species.height * 0.12).map(|v| Vec2::new(v.pos[0], v.pos[2]).length()).collect();
            // (a dead tree has few leaves: its crown is its limbs, however many splinters and cracks the stem is made of)
            if a.species.form == crate::treegen::Form::Snag {
                r.retain(|r| *r > a.species.trunk_radius * 3.0);
            }
            if r.is_empty() {
                continue;
            }
            r.sort_by(f32::total_cmp);
            let (m, t) = (r[r.len() * 9 / 10], crown_radius(k as u32));
            println!("    (ARCH_{}, {m:.1}), // {t:.1}, h {:.1}", a.species.name.to_uppercase(), a.species.height);
            if (m - t).abs() > 0.25 * m + 0.3 {
                wrong.push(a.species.name);
            }
        }
        assert!(wrong.is_empty(), "crown radii out of date: {wrong:?}");
    }

    /// Every tree of a 2x2 block of tiles: position in metres in the frame of the first, archetype, scale.
    fn block(body: &crate::procgen::BodyData, face: u8, x: u32, y: u32) -> Vec<(Vec2, u32, f32)> {
        let (depth, cells) = lattice_of(body.radius, TREE_TILE, TREE_CELL);
        let home = tile_geo(face as usize, depth, x, y, body.radius);
        let inv = home.frame.transpose();
        let mut out = vec![];
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let key = TileKey { layer: 0, face, x: x + dx, y: y + dy };
            let geo = tile_geo(face as usize, depth, key.x, key.y, body.radius);
            for i in generate_tile(key, depth, cells, body, crate::procgen::Stamps::none()) {
                if i.arch() != ARCH_FAUNA {
                    let l = inv * (geo.origin + geo.frame * Vec3::from(i.pos).as_dvec3() - home.origin);
                    out.push((Vec2::new(l.x as f32, l.z as f32), i.arch(), i.scale()));
                }
            }
        }
        out
    }

    /// Room to grow: no trunk stands in another, not at the seams of the tiles either, and the crowns of the canopy
    /// hardly ever reach into each other; and a stand thins out as its trees grow.
    #[test]
    fn trees_keep_their_distance() {
        use crate::biomes::BiomeSel;
        let (t, bi) = crate::procgen::preset("earthlike", 320_000.0).unwrap();
        let plain = crate::procgen::BodyData::compile("t", 320_000.0, 1337, &t, &bi).unwrap();
        let world = plain.clone().with_biomes(&BiomeSel::Name("all".into()), &Default::default(), 20.8).unwrap();
        for (name, body) in [("plain", &plain), ("biomes", &world)] {
            let n = 1u32 << lattice_of(body.radius, TREE_TILE, TREE_CELL).0;
            let (mut trees, mut pairs, mut tight, mut nearest) = (0usize, 0usize, 0usize, f32::MAX);
            let mut covers: Vec<f32> = vec![];
            let mut stands: Vec<(f32, f32)> = vec![]; // (stems in 2x2 tiles, mean crown area)
            for face in 0..6u8 {
                for k in 0..20u32 {
                    let v = block(body, face, (n / 2 + k * 131) % (n - 1), (n / 5 + k * 57) % (n - 1));
                    trees += v.len();
                    for (a, p) in v.iter().enumerate() {
                        for q in &v[a + 1..] {
                            let d = (p.0 - q.0).length();
                            nearest = nearest.min(d);
                            if p.2 > 0.5 && q.2 > 0.5 {
                                let need = CROWN_ROOM * (crown_radius(p.1) * p.2 + crown_radius(q.1) * q.2);
                                pairs += (d < need) as usize;
                                tight += (d < need * 0.6) as usize;
                            }
                        }
                    }
                    let canopy: Vec<f32> = v.iter().filter(|p| p.2 > 0.3).map(|p| (crown_radius(p.1) * p.2).powi(2) * std::f32::consts::PI).collect();
                    let cover = canopy.iter().sum::<f32>() / (4.0 * (TREE_TILE * TREE_TILE) as f32);
                    covers.push(cover);
                    if cover > 0.5 {
                        stands.push((v.len() as f32, canopy.iter().sum::<f32>() / canopy.len() as f32));
                    }
                }
            }
            println!("{name}: {trees} trees, nearest {nearest:.2} m, pairs under the spacing {pairs}, under 60 % of it {tight}; closed stands {}", stands.len());
            covers.sort_by(f32::total_cmp);
            println!("  crown area over ground, tenths of the places: {:?}", (0..=10).map(|k| covers[k * (covers.len() - 1) / 10]).collect::<Vec<_>>());
            assert!(trees > 2000);
            assert!(nearest > 1.2, "{name}: two trunks {nearest} m apart");
            assert!((tight as f32) < trees as f32 * 0.03, "{name}: {tight} crowns stand in each other");
            stands.sort_by(|a, b| a.1.total_cmp(&b.1));
            if stands.len() >= 9 {
                let third = stands.len() / 3;
                let mean = |v: &[(f32, f32)]| v.iter().map(|x| x.0).sum::<f32>() / v.len() as f32;
                let (young, old) = (mean(&stands[..third]), mean(&stands[stands.len() - third..]));
                println!("  stems per 2x2 tiles: {young:.0} in the stands of the smallest trees, {old:.0} in those of the largest");
                assert!(old < young, "stands do not thin out as they grow");
            }
        }
    }

    /// The shady side of a hill is the one that faces the nearer pole, in both hemispheres.
    #[test]
    fn slopes_face_the_right_way() {
        for lat in [45.0f32, -45.0] {
            let up = Vec3::new(lat.to_radians().cos(), lat.to_radians().sin(), 0.0);
            let north = (Vec3::Y - up * up.y).normalize();
            let to_pole = (up + north * 0.3 * lat.signum()).normalize();
            let to_equator = (up - north * 0.3 * lat.signum()).normalize();
            assert!(pole_facing(up, to_pole) > 0.7 && pole_facing(up, to_equator) < -0.7 && pole_facing(up, up).abs() < 1e-3);
        }
        assert_eq!(pole_facing(Vec3::X, Vec3::new(1.0, 0.3, 0.0).normalize()), 0.0);
        assert!(shade_tolerance(ARCH_BEECH) > shade_tolerance(ARCH_OAK) && shade_tolerance(ARCH_OAK) > shade_tolerance(ARCH_BIRCH));
    }

    /// Time to generate a tile of each layer, and how much of the ground the crowns cover (run alone, --release).
    #[test]
    #[ignore]
    fn tile_time() {
        let (t, bi) = crate::procgen::preset("earthlike", 320_000.0).unwrap();
        let plain = crate::procgen::BodyData::compile("t", 320_000.0, 1337, &t, &bi).unwrap();
        let world = plain.clone().with_biomes(&crate::biomes::BiomeSel::Name("all".into()), &Default::default(), 20.8).unwrap();
        for (name, body) in [("plain", &plain), ("biomes", &world)] {
            for (layer, tile, cell) in [(0u8, TREE_TILE, TREE_CELL), (1, GROUND_TILE, GROUND_CELL)] {
                let (depth, cells) = lattice_of(body.radius, tile, cell);
                let n = 1u32 << depth;
                let keys: Vec<TileKey> = (0..6u8).flat_map(|face| (0..60u32).map(move |k| TileKey { layer, face, x: (n / 2 + k * 131) % n, y: (n / 5 + k * 57) % n })).collect();
                let mut best = f64::MAX;
                let mut hist = [0usize; 64];
                let (mut count, mut full) = (0, 0);
                for round in 0..5 {
                    let t0 = std::time::Instant::now();
                    for k in &keys {
                        let v = generate_tile(*k, depth, cells, body, crate::procgen::Stamps::none());
                        if round == 0 {
                            count += v.len();
                            full += (v.len() > 150) as usize;
                            v.iter().for_each(|i| hist[i.arch() as usize] += 1);
                        }
                    }
                    best = best.min(t0.elapsed().as_secs_f64());
                }
                println!("{name} layer {layer}: {:.3} ms a tile, {count} plants in {} tiles ({full} with more than 150)", best * 1000.0 / keys.len() as f64, keys.len());
                if layer == 0 {
                    println!("   {}", hist.iter().enumerate().filter(|x| *x.1 > 0 && !tree_name(x.0 as u32).is_empty()).map(|(a, c)| format!("{} {c}", tree_name(a as u32))).collect::<Vec<_>>().join(", "));
                }
            }
        }
    }

    /// Flora dials: none (or all at 1) changes nothing; jurassic doubles the trees; a per-biome override stays in its biome.
    #[test]
    fn flora_dials() {
        use crate::biomes::{BiomeSel, FloraRules};
        use crate::procgen::BodyData;
        let (t, bi) = crate::procgen::preset("earthlike", 320_000.0).unwrap();
        let plain = BodyData::compile("t", 320_000.0, 1337, &t, &bi).unwrap();
        let tiles = |body: &BodyData, layer: u8| -> Vec<Instance> {
            let (tile, cell) = if layer == 0 { (TREE_TILE, TREE_CELL) } else { (GROUND_TILE, GROUND_CELL) };
            let (depth, cells) = lattice_of(body.radius, tile, cell);
            let n = 1u32 << depth;
            let mut out = vec![];
            for face in 0..6u8 {
                for k in 0..(if layer == 0 { 24 } else { 6 }) {
                    let key = TileKey { layer, face, x: (n / 2 + k * 37) % n, y: (n / 3 + k * 91) % n };
                    out.extend(generate_tile(key, depth, cells, body, crate::procgen::Stamps::none()));
                }
            }
            out
        };
        let same = |a: &[Instance], b: &[Instance]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.pos == y.pos && x.packed == y.packed);
        let is_tree = |i: &Instance| !tree_name(i.arch()).is_empty();
        let mean = |v: &[Instance]| v.iter().filter(|i| is_tree(i)).map(|i| i.scale()).sum::<f32>() / v.iter().filter(|i| is_tree(i)).count().max(1) as f32;
        // 1. defaults: the default planet's instances are the same bytes with an empty block and with `earth`
        let base0 = tiles(&plain, 0);
        let base1 = tiles(&plain, 1);
        assert!(base0.len() > 500 && base1.len() > 500, "{} {}", base0.len(), base1.len());
        for rules in [FloraRules::default(), FloraRules::try_from(serde_json::json!("earth")).unwrap(), FloraRules::try_from(serde_json::json!({"tree_scale": 1.0, "species": {"oak": 1.0}})).unwrap()] {
            let b = plain.clone().with_flora(&rules).unwrap();
            assert!(same(&base0, &tiles(&b, 0)) && same(&base1, &tiles(&b, 1)));
        }
        // 2. jurassic: trees about twice the size, and tree ferns join the woods
        let jur = plain.clone().with_flora(&FloraRules::try_from(serde_json::json!("jurassic")).unwrap()).unwrap();
        let j0 = tiles(&jur, 0);
        let ratio = mean(&j0) / mean(&base0);
        println!("mean tree scale: default {:.3}, jurassic {:.3} (x{ratio:.2}); tree ferns {}", mean(&base0), mean(&j0), j0.iter().filter(|i| i.arch() == ARCH_TREE_FERN).count());
        assert!((1.7..=2.3).contains(&ratio), "{ratio}");
        assert!(j0.iter().any(|i| i.arch() == ARCH_TREE_FERN) && !base0.iter().any(|i| i.arch() == ARCH_TREE_FERN));
        assert!(!tiles(&jur, 1).iter().any(|i| i.arch() == ARCH_FLOWER));
        // 3. a per-biome override changes only that biome: taiga trees doubled, every other tile untouched
        let all = BiomeSel::Name("all".into());
        let world = plain.clone().with_biomes(&all, &Default::default(), 20.8).unwrap();
        let over = world.clone().with_flora(&FloraRules::try_from(serde_json::json!({"biomes": {"taiga": {"tree_scale": 2.0}}})).unwrap()).unwrap();
        let c = world.climate.as_ref().unwrap();
        let (depth, cells) = lattice_of(world.radius, TREE_TILE, TREE_CELL);
        let n = 1u32 << depth;
        let (mut in_taiga, mut elsewhere) = (0, 0);
        for face in 0..6u8 {
            for k in 0..60u32 {
                let key = TileKey { layer: 0, face, x: (n / 2 + k * 131) % n, y: (n / 5 + k * 57) % n };
                let (a, b) = (generate_tile(key, depth, cells, &world, crate::procgen::Stamps::none()), generate_tile(key, depth, cells, &over, crate::procgen::Stamps::none()));
                let geo = tile_geo(face as usize, depth, key.x, key.y, world.radius);
                let biome_of = |i: &Instance| {
                    let d = (geo.origin + geo.frame * Vec3::from(i.pos).as_dvec3()).normalize();
                    let h = world.height_dir(d, crate::procgen::Stamps::none());
                    let cp = c.point(&world, crate::procgen::WPos::from_d(d * world.radius), d.as_vec3(), h);
                    (crate::biomes::BIOMES[c.zonal_at(cp)].name, c.azonal_weights(cp, (h - world.zero_level()).max(0.0), 0.0).iter().all(|w| *w < 0.3))
                };
                assert_eq!(a.len(), b.len());
                for (x, y) in a.iter().zip(&b) {
                    let (name, clear) = biome_of(x);
                    if !clear {
                        continue;
                    }
                    if name == "taiga" && is_tree(x) {
                        assert!(y.scale() > x.scale() * 1.6 || x.scale() > 2.0, "{} {}", x.scale(), y.scale());
                        in_taiga += 1;
                    } else if name != "taiga" {
                        assert!(x.packed == y.packed && x.pos == y.pos, "{name}");
                        elsewhere += 1;
                    }
                }
            }
        }
        println!("override test: {in_taiga} taiga trees doubled, {elsewhere} instances elsewhere unchanged");
        assert!(in_taiga > 50 && elsewhere > 500);
        // 4. the block reads and writes the same shape, and refuses nonsense
        let r = FloraRules::try_from(serde_json::json!({"preset": "bonsai", "tree_density": 0.5, "species": {"fern": 3}, "biomes": {"jungle": {"grass_height": 2}}, "fauna_scale": 2})).unwrap();
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["preset"], "miniature");
        assert_eq!(serde_json::from_value::<FloraRules>(v.clone()).unwrap(), r);
        assert!(v["biomes"]["tropical_rainforest"]["grass_height"] == 2.0 && v["fauna_scale"] == 2.0);
        assert!(FloraRules::try_from(serde_json::json!({"tree_scale": 50})).is_err());
        assert!(FloraRules::try_from(serde_json::json!({"species": {"triffid": 2}})).is_err());
        assert!(FloraRules::try_from(serde_json::json!("cretaceous")).is_err());
        let w = FloraRules::words_to_patch(&["jurassic", "tree_scale:3", "savanna.tree_density:0.3", "fern:4"]).unwrap();
        assert_eq!(w, serde_json::json!({"preset": "jurassic", "tree_scale": 3.0, "species": {"fern": 4.0}, "biomes": {"savanna": {"tree_density": 0.3}}}));
    }

    /// Prints which tree-layer plants stand around a biome's review site: `cargo test --release census_at -- --ignored --nocapture`
    /// Map of the variants inside the biomes round a site (seed 7, all biomes, as the scenes/biomes/site_*.json worlds):
    /// `SITE=lat,lon SPAN=3000 cargo test --release variant_map -- --ignored --nocapture`. Site frame, north up,
    /// L lush, S sparse, O other, : old, . plain; lower case (or blank) where another biome than the site's rules, ~ water.
    #[test]
    #[ignore]
    fn variant_map() {
        use crate::universe::{Cosmos, Universe};
        let (lat, lon): (f64, f64) = match std::env::var("SITE") { Ok(v) => { let p: Vec<f64> = v.split(',').map(|x| x.parse().unwrap()).collect(); (p[0], p[1]) } _ => (-19.633115117618505, 32.19240803698064) };
        let span: f64 = std::env::var("SPAN").ok().and_then(|v| v.parse().ok()).unwrap_or(3000.0);
        // (SHOWCASE=2.5 SEED=244 SITE=0,0 is the world of scenes/flora_test.json, the start world until December 2026)
        let seed: u32 = std::env::var("SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(7);
        let mut u = Universe::default_system(seed, 320_000.0);
        let terra = u.system_mut().unwrap().bodies.iter_mut().find(|b| b.name == "Terra").unwrap();
        terra.biomes = Some(crate::biomes::BiomeSel::Name("all".into()));
        if let Some(km) = std::env::var("SHOWCASE").ok().and_then(|v| v.parse().ok()) {
            terra.climate = Some(crate::biomes::ClimateRules { showcase_km: km, ..Default::default() });
        }
        let cosmos = Cosmos::build(u, seed, 40.0).unwrap();
        let site = cosmos.site(cosmos.home, lat, lon);
        let body = cosmos.bodies[cosmos.home].data.clone();
        let c = body.climate.as_ref().unwrap();
        let at = |x: f64, z: f64| {
            let d = site.dir(x, z);
            let h = body.height_dir(d, crate::procgen::Stamps::none());
            let cp = c.point(&body, crate::procgen::WPos::from_d(d * body.radius), d.as_vec3(), h);
            (c.name(cp, (h - body.zero_level()).max(0.0), 0.0), crate::biomes::Climate::variant(cp), h)
        };
        let mut home = at(0.0, 0.0);
        // (BIOME=name maps that biome's patches instead of the one at the site)
        if let Some(i) = std::env::var("BIOME").ok().and_then(|n| crate::biomes::find(&n)) {
            home.0 = crate::biomes::BIOMES[i].name;
        }
        println!("site {lat},{lon}: {} at {:.0} m, sea {:.0}; x runs east from {:.0} to {:.0}, rows from z = {:.0} (north) down", home.0, home.2, body.sea_level, -span, span, -span);
        let step = span / 30.0;
        for j in -30..=30 {
            let mut row = String::new();
            for i in -30..=30 {
                let (name, vw, h) = at(i as f64 * step, j as f64 * step);
                let ch = if h < body.sea_level { '~' } else if vw[2] > 0.5 { 'O' } else if vw[0] > 0.5 { 'L' } else if vw[1] > 0.5 { 'S' } else if vw[3] > 0.5 { ':' } else { '.' };
                row.push(if ch == '~' { ch } else if name == home.0 { ch } else if ch == ':' || ch == '.' { ' ' } else { ch.to_ascii_lowercase() });
            }
            println!("{row}  z {:.0}", j as f64 * step);
        }
        // (POINT=x,z: the biome and the variant weights (lush, sparse, other, old) at one place of the site frame)
        if let Ok(v) = std::env::var("POINT") {
            let q: Vec<f64> = v.split(',').map(|x| x.parse().unwrap()).collect();
            let r = at(q[0], q[1]);
            let d = site.dir(q[0], q[1]);
            let bs = c.sample(c.point(&body, crate::procgen::WPos::from_d(d * body.radius), d.as_vec3(), r.2), (r.2 - body.zero_level()).max(0.0), 0.0);
            println!("at {},{}: {} {:.2?} height {:.0}; grass cover {:.2}, scrub {:.2}, sand {:.2}, stones {:.2}, forest {:.2}", q[0], q[1], r.0, r.1, r.2, bs.grass_cover, bs.scrub, bs.sand, bs.stones, bs.forest);
        }
        // (WHERE=1: for every biome in the map, places where it and one variant hold a block of 3 x 3 cells)
        if std::env::var("WHERE").is_ok() {
            let mut found: std::collections::BTreeMap<(String, char), Vec<(i32, i32)>> = Default::default();
            for j in -28..=28 {
                for i in -28..=28 {
                    let (name, vw, h) = at(i as f64 * step, j as f64 * step);
                    let tag = |vw: [f32; 4]| if vw[2] > 0.9 { 'O' } else if vw[0] > 0.9 { 'L' } else if vw[1] > 0.9 { 'S' } else if vw[3] > 0.9 { ':' } else if vw.iter().sum::<f32>() == 0.0 { '.' } else { '?' };
                    let t = tag(vw);
                    if h < body.sea_level + 2.0 || t == '?' {
                        continue;
                    }
                    if (-1..=1).all(|dj| (-1..=1).all(|di| { let q = at((i + di) as f64 * step, (j + dj) as f64 * step); q.0 == name && tag(q.1) == t && q.2 > body.sea_level + 2.0 })) {
                        found.entry((name.to_string(), t)).or_default().push(((i as f64 * step) as i32, (j as f64 * step) as i32));
                    }
                }
            }
            for ((n, t), v) in found {
                println!("{n} {t}: {} places, e.g. {:?}", v.len(), v.iter().step_by((v.len() / 3).max(1)).take(3).collect::<Vec<_>>());
            }
        }
        // (how hollow the land is, see `hollow_at`)
        let mut v: Vec<f32> = vec![];
        for j in -30..=30 {
            for i in -30..=30 {
                let d = site.dir(i as f64 * step, j as f64 * step);
                let h = body.height_dir(d, crate::procgen::Stamps::none());
                if h > body.sea_level {
                    v.push(hollow_at(&body, d));
                }
            }
        }
        v.sort_by(|a, b| a.total_cmp(b));
        if !v.is_empty() {
            let q = |f: f32| v[((v.len() - 1) as f32 * f) as usize];
            println!("hollow (m): 5% {:.0}, 25% {:.0}, 50% {:.0}, 75% {:.0}, 95% {:.0}", q(0.05), q(0.25), q(0.5), q(0.75), q(0.95));
        }
    }

    #[test]
    #[ignore]
    fn census_at() {
        use crate::universe::{Cosmos, Universe};
        let (lat, lon): (f64, f64) = match std::env::var("SITE") { Ok(v) => { let p: Vec<f64> = v.split(',').map(|x| x.parse().unwrap()).collect(); (p[0], p[1]) } _ => (-40.2273630499236, 113.16202357358416) };
        let mut u = Universe::default_system(7, 320_000.0);
        u.system_mut().unwrap().bodies.iter_mut().find(|b| b.name == "Terra").unwrap().biomes = Some(crate::biomes::BiomeSel::Name("all".into()));
        let cosmos = Cosmos::build(u, 7, 40.0).unwrap();
        let home = cosmos.home;
        let site = cosmos.site(home, lat, lon);
        let body = cosmos.bodies[home].data.clone();
        let (depth, cells) = lattice_of(body.radius, TREE_TILE, TREE_CELL);
        let d0 = site.dir(0.0, 0.0);
        let (face, u0, v0) = crate::terrain::dir_to_face_uv(d0);
        let s = 2.0 / (1u64 << depth) as f64;
        let (tx, ty) = (((u0 + 1.0) / s) as i64, ((v0 + 1.0) / s) as i64);
        let mut n = std::collections::BTreeMap::new();
        for dy in -1..=1 {
            for dx in -1..=1 {
                let key = TileKey { layer: 0, face: face as u8, x: (tx + dx) as u32, y: (ty + dy) as u32 };
                for i in generate_tile(key, depth, cells, &body, crate::procgen::Stamps::none()) {
                    *n.entry(i.arch()).or_insert(0u32) += 1;
                }
            }
        }
        let c = body.climate.as_ref().unwrap();
        let up = d0.as_vec3();
        let p = crate::procgen::WPos::from_d(d0 * body.radius);
        let h = body.height_dir(d0, crate::procgen::Stamps::none());
        let cp = c.point(&body, p, up, h);
        let z = c.zonal_at(cp);
        let w = c.azonal_weights(cp, (h - body.zero_level()).max(0.0), 0.0);
        println!("zonal {} azonal {:?} stand/open {:?} forest {:.2}", crate::biomes::BIOMES[z].name, w, c.stand(z, &w), c.sample(cp, (h - body.zero_level()).max(0.0), 0.0).forest);
        println!("per archetype on 9 tree tiles (384 m square): {:?}", n);
    }

    /// Where the animals are, for pointing cameras and for tuning their numbers: counts per square kilometre
    /// around a site and the best places of each kind, in site coordinates.
    /// `SITE=-5.221,-142.5125 SHOWCASE=2.5 SEED=244 SPAN=3000 cargo test --release fauna_map -- --ignored --nocapture`
    /// (BACK=0.3 brings the cameras closer)
    #[test]
    #[ignore]
    fn fauna_map() {
        use crate::terrain::dir_to_face_uv;
        use crate::universe::{Cosmos, Universe};
        let (lat, lon): (f64, f64) = match std::env::var("SITE") { Ok(v) => { let p: Vec<f64> = v.split(',').map(|x| x.parse().unwrap()).collect(); (p[0], p[1]) } _ => (-19.633115117618505, 32.19240803698064) };
        let span: f64 = std::env::var("SPAN").ok().and_then(|v| v.parse().ok()).unwrap_or(1500.0);
        let seed: u32 = std::env::var("SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(7);
        let mut u = Universe::default_system(seed, 320_000.0);
        let terra = u.system_mut().unwrap().bodies.iter_mut().find(|b| b.name == "Terra").unwrap();
        if let Some(km) = std::env::var("SHOWCASE").ok().and_then(|v| v.parse().ok()) {
            terra.biomes = Some(crate::biomes::BiomeSel::Name("all".into()));
            terra.climate = Some(crate::biomes::ClimateRules { showcase_km: km, ..Default::default() });
        }
        let cosmos = Cosmos::build(u, seed, 40.0).unwrap();
        let site = cosmos.site(cosmos.home, lat, lon);
        let body = cosmos.bodies[cosmos.home].data.clone();
        // (layer, tile size, every n-th tile looked at)
        for (layer, tile, skip) in [(0u8, TREE_TILE, 1i32), (1, GROUND_TILE, 1), (2, LITTER_TILE, 6)] {
            let (depth, _) = lattice_of(body.radius, tile, 1.0);
            let mut seen = std::collections::HashSet::new();
            let mut total = [0usize; crate::fauna::CODES];
            let mut tiny = 0usize;
            // (members, x, z) of the tiles that hold most of each kind
            let mut best: Vec<Vec<(usize, i32, i32)>> = vec![vec![]; crate::fauna::CODES];
            // a camera `back` metres south of a place, looking north at it from eye height above ground or water
            let cam = |x: i32, z: i32, back: f64| {
                let d = site.dir(x as f64, z as f64 + back);
                let (h, r) = body.height_river(crate::procgen::WPos::from_d(d * body.radius), d.as_vec3(), crate::procgen::Stamps::none());
                format!("{},{},{:.1},0,-6", x, z + back as i32, (r.wl - h).max(0.0) + 1.6)
            };
            let n = (span / tile / skip as f64) as i32;
            let mut tiles = 0;
            for j in -n..=n {
                for i in -n..=n {
                    let (x0, z0) = (i as f64 * tile * skip as f64, j as f64 * tile * skip as f64);
                    let d0 = site.dir(x0, z0);
                    let (face, uu, vv) = dir_to_face_uv(d0);
                    let s = 2.0 / (1u64 << depth) as f64;
                    let key = TileKey { layer, face: face as u8, x: ((uu + 1.0) / s) as u32, y: ((vv + 1.0) / s) as u32 };
                    if !seen.insert(key) {
                        continue;
                    }
                    tiles += 1;
                    let mut out = vec![];
                    crate::fauna::place(key, depth, &body, crate::procgen::Stamps::none(), &mut out);
                    let geo = tile_geo(face, depth, key.x, key.y, body.radius);
                    let east = (site.dir(x0 + 1.0, z0) - d0).normalize();
                    let south = (site.dir(x0, z0 + 1.0) - d0).normalize();
                    let mut per = [(0usize, Vec3::ZERO); crate::fauna::CODES];
                    for inst in &out {
                        // (falling leaves and motes are not animals)
                        let Some(sp) = crate::fauna::kind_of(inst) else {
                            tiny += 1;
                            continue;
                        };
                        let sp = sp as usize;
                        per[sp].0 += 1;
                        if per[sp].0 == 1 {
                            per[sp].1 = Vec3::from(inst.pos);
                            // (hunters: the hunt they are on, to time a picture of it: veg.wgsl gz_hunt)
                            if matches!(sp as u32, crate::fauna::WOLF | crate::fauna::BIG_CAT) {
                                let p = geo.origin + geo.frame * per[sp].1.as_dvec3();
                                let rel = p - d0 * body.radius;
                                println!("hunt {sp} at {},{} bits {}", (x0 + rel.dot(east)) as i32, (z0 + rel.dot(south)) as i32, (inst.packed >> 19) & 127);
                            }
                        }
                        total[sp] += 1;
                    }
                    for sp in 0..crate::fauna::CODES {
                        if per[sp].0 > 0 {
                            let p = geo.origin + geo.frame * per[sp].1.as_dvec3();
                            let rel = p - d0 * body.radius;
                            best[sp].push((per[sp].0, (x0 + rel.dot(east)) as i32, (z0 + rel.dot(south)) as i32));
                        }
                    }
                }
            }
            let km2 = tiles as f64 * tile * tile / 1.0e6;
            println!("layer {layer}: {tiny} motes on {km2:.2} km2 looked at = {:.0} per km2", tiny as f64 / km2);
            for (sp, name) in crate::fauna::SPECIES {
                let b = &mut best[sp as usize];
                if b.is_empty() {
                    continue;
                }
                b.sort_by_key(|e| (std::cmp::Reverse(e.0), e.1.abs() + e.2.abs()));
                let back = [3.0, 3.0, 3.0, 8.0, 30.0, 15.0, 80.0, 3.0, 0.0, 120.0, 120.0, 80.0, 40.0, 120.0, 120.0, 80.0, 80.0, 120.0, 60.0, 80.0, 80.0][sp as usize] * std::env::var("BACK").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(1.0);
                println!("layer {layer} {name}: {} on {:.2} km2 looked at = {:.0} per km2, in {} tiles; most in a tile (count, --cam from {back} m south of the first):", total[sp as usize], km2, total[sp as usize] as f64 / km2, b.len());
                for e in &b[..b.len().min(10)] {
                    println!("    {:3}  {}", e.0, cam(e.1, e.2, back));
                }
            }
        }
    }

    /// Where the boulders of each rock lie (and the trees named in TREES) around a site, for pointing cameras:
    /// the tiles that hold most, in site coordinates.
    /// `SITE=-5.221,-142.5125 SHOWCASE=2.5 SEED=244 SPAN=4000 TREES=kapok,date_palm,spruce cargo test --release prop_map -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn prop_map() {
        use crate::terrain::dir_to_face_uv;
        use crate::universe::{Cosmos, Universe};
        let (lat, lon): (f64, f64) = match std::env::var("SITE") { Ok(v) => { let p: Vec<f64> = v.split(',').map(|x| x.parse().unwrap()).collect(); (p[0], p[1]) } _ => (-5.221, -142.5125) };
        let span: f64 = std::env::var("SPAN").ok().and_then(|v| v.parse().ok()).unwrap_or(3000.0);
        let seed: u32 = std::env::var("SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(244);
        let trees: Vec<String> = std::env::var("TREES").map(|v| v.split(',').map(|s| s.to_string()).collect()).unwrap_or_default();
        let mut u = Universe::default_system(seed, 320_000.0);
        let terra = u.system_mut().unwrap().bodies.iter_mut().find(|b| b.name == "Terra").unwrap();
        let km = std::env::var("SHOWCASE").ok().and_then(|v| v.parse().ok()).unwrap_or(2.5);
        terra.biomes = Some(crate::biomes::BiomeSel::Name("all".into()));
        terra.climate = Some(crate::biomes::ClimateRules { showcase_km: km, ..Default::default() });
        let cosmos = Cosmos::build(u, seed, 40.0).unwrap();
        let site = cosmos.site(cosmos.home, lat, lon);
        let body = cosmos.bodies[cosmos.home].data.clone();
        // name -> (count, x, z) per tile
        let mut best: std::collections::BTreeMap<String, Vec<(usize, i32, i32)>> = Default::default();
        for (layer, tile, cell) in [(0u8, TREE_TILE, TREE_CELL), (1, GROUND_TILE, GROUND_CELL)] {
            let (depth, cells) = lattice_of(body.radius, tile, cell);
            let mut seen = std::collections::HashSet::new();
            // (SKIP: every n-th tile, to look further)
            let skip: f64 = std::env::var("SKIP").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
            let n = (span / tile / skip) as i32;
            for j in -n..=n {
                for i in -n..=n {
                    let (x0, z0) = (i as f64 * tile * skip, j as f64 * tile * skip);
                    let d0 = site.dir(x0, z0);
                    let (face, uu, vv) = dir_to_face_uv(d0);
                    let s = 2.0 / (1u64 << depth) as f64;
                    let key = TileKey { layer, face: face as u8, x: ((uu + 1.0) / s) as u32, y: ((vv + 1.0) / s) as u32 };
                    if !seen.insert(key) {
                        continue;
                    }
                    let geo = tile_geo(face, depth, key.x, key.y, body.radius);
                    let east = (site.dir(x0 + 1.0, z0) - d0).normalize();
                    let south = (site.dir(x0, z0 + 1.0) - d0).normalize();
                    let mut per: std::collections::BTreeMap<String, (usize, i32, i32)> = Default::default();
                    for inst in generate_tile(key, depth, cells, &body, crate::procgen::Stamps::none()) {
                        let p = geo.origin + geo.frame * Vec3::from(inst.pos).as_dvec3();
                        let name = match inst.arch() {
                            ARCH_BOULDER | ARCH_DRYBOULDER | ARCH_FROSTBLOCK => {
                                // (under a cliff: a block field, as forest.rs under_cliff finds one)
                                let up = p.normalize();
                                let h = body.height_dir(up, crate::procgen::Stamps::none());
                                let rise = (0..4).map(|k| {
                                    let a = k as f64 * std::f64::consts::FRAC_PI_2;
                                    body.height_dir((up * body.radius + geo.frame.x_axis * a.cos() * 18.0 + geo.frame.z_axis * a.sin() * 18.0).normalize(), crate::procgen::Stamps::none()) - h
                                }).fold(0.0f32, f32::max);
                                format!("{}/{}", if rise > 12.0 { "blockfield" } else { "boulder" }, body.rock_name(crate::procgen::WPos::from_d(up * body.radius), up.as_vec3()))
                            }
                            a if layer == 0 && trees.iter().any(|t| t == tree_name(a)) => tree_name(a).to_string(),
                            _ => continue,
                        };
                        let rel = p - d0 * body.radius;
                        let e = per.entry(name).or_insert((0, (x0 + rel.dot(east)) as i32, (z0 + rel.dot(south)) as i32));
                        e.0 += 1;
                    }
                    for (k, v) in per {
                        best.entry(k).or_default().push(v);
                    }
                }
            }
        }
        for (k, b) in best.iter_mut() {
            b.sort_by_key(|e| (std::cmp::Reverse(e.0), e.1.abs() + e.2.abs()));
            println!("{k}: {} in {} tiles; most in a tile (count, x, z of one):", b.iter().map(|e| e.0).sum::<usize>(), b.len());
            for e in &b[..b.len().min(6)] {
                println!("    {:3}  {} {}", e.0, e.1, e.2);
            }
        }
    }

    /// Prints where the streamed deadwood and boulders lie around the review sites, in
    /// site coordinates, so cameras can be pointed at them:
    /// `cargo test --release find_deadwood -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn find_deadwood() {
        use crate::terrain::dir_to_face_uv;
        use crate::universe::{Cosmos, Universe};
        let mut cosmos = Cosmos::build(Universe::default_system(1337, 320_000.0), 1337, 40.0).unwrap();
        let home = cosmos.home;
        let sp = match cosmos.bodies[home].def.spawn {
            Some(sp) => sp,
            None => cosmos.pick_spawn(home),
        };
        cosmos.bodies[home].def.spawn = Some(sp);
        let site = cosmos.site(home, sp[0], sp[1]);
        let body = cosmos.bodies[home].data.clone();
        let (depth, cells) = lattice_of(body.radius, GROUND_TILE, GROUND_CELL);
        for (x0, z0) in [(-653.0f64, -797.0f64), (-693.0, -797.0), (-433.0, -797.0), (-233.0, -797.0), (-20.0, -560.0)] {
            let d0 = site.dir(x0, z0);
            let east = (site.dir(x0 + 1.0, z0) - d0).normalize();
            let south = (site.dir(x0, z0 + 1.0) - d0).normalize();
            let (face, u, v) = dir_to_face_uv(d0);
            let s = 2.0 / (1u64 << depth) as f64;
            let (tx, ty) = (((u + 1.0) / s) as i64, ((v + 1.0) / s) as i64);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let key = TileKey { layer: 1, face: face as u8, x: (tx + dx) as u32, y: (ty + dy) as u32 };
                    let geo = tile_geo(face, depth, key.x, key.y, body.radius);
                    let all = generate_tile(key, depth, cells, &body, crate::procgen::Stamps::none());
                    let near = |q: [f32; 3], r: f32, arch: u32| all.iter().filter(|i| i.arch() == arch && (Vec3::from(i.pos) - Vec3::from(q)).length() < r).count();
                    for inst in all.iter().copied() {
                        let name = match inst.arch() {
                            ARCH_BOULDER => "boulder",
                            ARCH_LOG => "log",
                            ARCH_FALLEN => "fallen",
                            ARCH_WINDTHROW => "windthrow",
                            _ => continue,
                        };
                        let p = geo.origin + geo.frame * Vec3::from(inst.pos).as_dvec3();
                        let rel = p - d0 * body.radius;
                        let (x, z) = (x0 + rel.dot(east), z0 + rel.dot(south));
                        if (x - x0).abs() < 70.0 && (z - z0).abs() < 70.0 {
                            let up = p.normalize();
                            let n = body.normal_dir(up, crate::procgen::Stamps::none(), 2.0);
                            println!("{:9} x {:7.1} z {:7.1} scale {:.2} slope {:4.1} deg | within 4 m: leaflitter {} drift {} turf {} forest {:.2}", name, x, z, inst.scale(), n.dot(up.as_vec3()).clamp(-1.0, 1.0).acos().to_degrees(), near(inst.pos, 4.0, ARCH_LEAFLITTER), near(inst.pos, 4.0, ARCH_DRIFT), near(inst.pos, 4.0, ARCH_TURF), body.forest_density(crate::procgen::WPos::from_d(up * body.radius), up.as_vec3(), body.height_dir(up, crate::procgen::Stamps::none()), 0.0));
                        }
                    }
                }
            }
        }
    }
}

/// The name a tree archetype goes by in biome lists and flora blocks ("" for anything else).
fn tree_name(arch: u32) -> &'static str {
    match arch {
        ARCH_OAK | ARCH_OAK2 => "oak",
        ARCH_BEECH => "beech",
        ARCH_MAPLE => "maple",
        ARCH_BIRCH | ARCH_BIRCH2 => "birch",
        ARCH_SPRUCE | ARCH_SPRUCE2 => "spruce",
        ARCH_PINE | ARCH_PINE2 => "pine",
        a => LIBRARY_TREES.iter().find(|x| x.0 == a).map(|x| x.1).unwrap_or(""),
    }
}

/// Trees and tall plants of the biome library, placed by the tree layer where a biome lists them.
pub(crate) const LIBRARY_TREES: &[(u32, &str)] = &[
    (ARCH_FIR, "fir"), (ARCH_LARCH, "larch"), (ARCH_SCOTS_PINE, "scots_pine"), (ARCH_WILLOW, "willow"),
    (ARCH_KAPOK, "kapok"), (ARCH_MAHOGANY, "mahogany"), (ARCH_FIG, "fig"), (ARCH_COCONUT_PALM, "coconut_palm"),
    (ARCH_DATE_PALM, "date_palm"), (ARCH_FAN_PALM, "fan_palm"), (ARCH_TREE_FERN, "tree_fern"), (ARCH_BANANA, "banana"),
    (ARCH_BAMBOO, "bamboo"), (ARCH_MANGROVE, "mangrove"), (ARCH_ACACIA, "acacia"), (ARCH_BAOBAB, "baobab"),
    (ARCH_SAGUARO, "saguaro"), (ARCH_PRICKLY_PEAR, "prickly_pear"), (ARCH_BARREL_CACTUS, "barrel_cactus"),
    (ARCH_JOSHUA_TREE, "joshua_tree"), (ARCH_YUCCA, "yucca"), (ARCH_DWARF_BIRCH, "dwarf_birch"),
    (ARCH_DWARF_WILLOW, "dwarf_willow"), (ARCH_HEATHER, "heather"),
];

#[cfg(test)]
mod near_tests {
    use super::*;

    /// Every place within the distance lies on one of the tiles, wherever on the planet and however far.
    #[test]
    fn the_tiles_near_a_place_cover_it() {
        let f = Forest::new(300.0, 60.0, 320_000.0, &[]);
        let mut rng = crate::breakables::fracture::Rng(5);
        for _ in 0..300 {
            let up = DVec3::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)).normalize();
            let p = up * 320_050.0;
            let (a, r) = (up.any_orthonormal_vector(), rng.range(1.0, 160.0));
            let b = up.cross(a);
            for layer in 0..2 {
                let tiles = f.tiles_near(layer, p, r);
                for _ in 0..200 {
                    let (t, d) = (rng.range(0.0, std::f64::consts::TAU), rng.range(0.0, r));
                    let k = f.tile_at(layer, p + a * (t.cos() * d) + b * (t.sin() * d));
                    assert!(tiles.contains(&k), "{d:.1} m of {r:.1} m from {up:?}, layer {layer}");
                }
            }
        }
    }
}
