//! CDLOD quadtree selection for procedural planets.
//!
//! Each body is a cube-sphere: six faces, each a quadtree in face coordinates
//! (u, v) in [-1, 1]. A face point maps to the sphere through a tangent warp,
//! `normalize(N + tan(u pi/4) U + tan(v pi/4) V)`, which keeps cells within
//! about 30% of the same size everywhere and makes face edges line up exactly.
//! Selection runs in the body's own frame in f64; nodes are handed to the GPU
//! camera-relative, so the surface stays jitter-free at any radius.

use crate::procgen::{BodyData, Stamps, WPos};
use bytemuck::{Pod, Zeroable};
use glam::{DMat3, DVec3, DVec4};
use std::collections::HashMap;

pub const GRID: u32 = 32;
pub const RANGE_MULT: f64 = 6.0;
/// Nodes wider than this draw no river water: their grid is too coarse to hold a channel (a river is
/// at most some 40 m wide), so from far off a river shows as its bed.
const RIVER_WATER_ARC: f64 = 1100.0;
const LAKE_WATER_ARC: f64 = 70_000.0;
/// Nodes wider than this draw no cirque lake's water (`procgen::tarn_site`): from beyond some 25 km a tarn, 110 to
/// 220 m across, shows as its dark bed.
const TARN_WATER_ARC: f64 = 4100.0;
/// The wind setting from which the sea has whitecaps (`wcap` in water.wgsl starts at 1.05).
pub const WHITECAP_WIND: f32 = 1.05;
/// Target size of the smallest node in metres (one grid cell is 1/32 of it: half a metre. With a metre a brook's banks
/// were rows of saw teeth, and stones on a tooth seen edge-on were drawn out into needles).
pub const LEAF_TARGET: f64 = 16.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Node {
    pub center_rel: [f32; 3],
    pub half: f32,
    pub uv0: [f32; 2],
    pub morph_start: f32,
    pub morph_end: f32,
    pub pos_i: [i32; 3],
    /// face | no tributary and no volcano on it << 3 | body << 4 (bits 4-6) | no waterfall step on it (no volcano, without bit 3) << 7 | level << 8 | no river layer touches it << 14 | a river above the sea crosses it << 15 | no river delta on it << 16 | karst may reach it << 30 | has_water << 31 (on a shaped body bits 17-29 hold its place in the table of baked shape multipliers, see Renderer::slot_nodes)
    pub info: u32,
    pub pos_f: [f32; 3],
    pub cell: f32,
}

/// (normal, u axis, v axis) of the six cube faces; u x v = normal.
pub const FACES: [(DVec3, DVec3, DVec3); 6] = [
    (DVec3::X, DVec3::NEG_Z, DVec3::Y),
    (DVec3::NEG_X, DVec3::Z, DVec3::Y),
    (DVec3::Y, DVec3::X, DVec3::NEG_Z),
    (DVec3::NEG_Y, DVec3::X, DVec3::Z),
    (DVec3::Z, DVec3::X, DVec3::Y),
    (DVec3::NEG_Z, DVec3::NEG_X, DVec3::Y),
];

const Q: f64 = std::f64::consts::FRAC_PI_4;

/// Unit direction for face coordinates (u, v).
pub fn cube_dir(face: usize, u: f64, v: f64) -> DVec3 {
    let (n, fu, fv) = FACES[face];
    (n + fu * (u * Q).tan() + fv * (v * Q).tan()).normalize()
}

/// Face and face coordinates of a direction.
pub fn dir_to_face_uv(d: DVec3) -> (usize, f64, f64) {
    let a = d.abs();
    let face = if a.x >= a.y && a.x >= a.z {
        if d.x > 0.0 { 0 } else { 1 }
    } else if a.y >= a.z {
        if d.y > 0.0 { 2 } else { 3 }
    } else if d.z > 0.0 {
        4
    } else {
        5
    };
    let (n, fu, fv) = FACES[face];
    let w = d.dot(n);
    (face, (d.dot(fu) / w).atan() / Q, (d.dot(fv) / w).atan() / Q)
}

/// Length of a quarter of the body's circumference: the width of one face.
pub fn face_arc(radius: f64) -> f64 {
    radius * std::f64::consts::FRAC_PI_2
}

/// Number of quadtree levels so the smallest node is about LEAF_TARGET metres.
pub fn levels_for(radius: f64) -> u32 {
    ((face_arc(radius) / LEAF_TARGET).log2().round() as i32 + 1).clamp(3, 26) as u32
}

/// One body as seen by the camera this frame.
pub struct BodyView<'a> {
    /// index into the GPU body table
    pub index: u32,
    /// stable id for the bounds cache
    pub id: u32,
    pub data: &'a BodyData,
    pub stamps: &'a Stamps,
    /// camera position in the body's frame
    pub cam: DVec3,
    /// body centre relative to the camera, render frame
    pub center_rel: DVec3,
    /// body frame -> render frame
    pub b2r: DMat3,
    /// render-frame, camera-relative frustum planes; None = no frustum culling
    pub planes: Option<[DVec4; 6]>,
    /// drop nodes further than this from the camera
    pub max_dist: f64,
}

type TarnCache = std::sync::Mutex<HashMap<(u32, glam::IVec3), Option<(crate::procgen::TarnSite, f32)>>>;

/// body id, face, level, x, y
type NodeKey = (u32, u8, u8, u32, u32);

/// Hasher of the node cache's keys (and of the plant tiles', forest.rs). (Every node of the tree is looked up in every walk; with the standard hasher that
/// was a sixth of the walk. The keys are the engine's own, nobody can choose them to collide.)
#[derive(Default, Clone, Copy)]
pub(crate) struct NodeHasher(u64);
impl std::hash::Hasher for NodeHasher {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
    fn write(&mut self, b: &[u8]) {
        for &x in b {
            self.write_u32(x as u32);
        }
    }
    fn write_u8(&mut self, i: u8) {
        self.write_u32(i as u32);
    }
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0.rotate_left(23) ^ i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

/// The patch of the unit sphere a node covers. It never changes, so it is worked out once and kept with the bounds.
#[derive(Clone, Copy)]
struct Patch {
    /// the middle, and the tangent axes there
    dir0: DVec3,
    ax: DVec3,
    ay: DVec3,
    /// how far it reaches along them, on the unit sphere
    hx: f64,
    hy: f64,
    /// cosine of the angle from the middle to the furthest corner, and the angle
    cos_a: f64,
    angle: f64,
}

impl Patch {
    /// from the middle, the four corners and the middles of the edges
    fn new(face: usize, pts: &[DVec3; 9]) -> Patch {
        let dir0 = pts[0];
        let cos_a = pts[1..5].iter().map(|p| p.dot(dir0)).fold(1.0, f64::min);
        let fu = FACES[face].1;
        let ax = (fu - dir0 * fu.dot(dir0)).normalize();
        let ay = dir0.cross(ax);
        let (mut hx, mut hy) = (0.0f64, 0.0f64);
        for p in &pts[1..] {
            hx = hx.max(p.dot(ax).abs());
            hy = hy.max(p.dot(ay).abs());
        }
        Patch { dir0, ax, ay, hx, hy, cos_a, angle: cos_a.clamp(-1.0, 1.0).acos() }
    }
}

/// Middle, corners and middles of the edges of the square of half width `half` around (u0, v0) of a face.
fn patch_points(face: usize, u0: f64, v0: f64, half: f64) -> [DVec3; 9] {
    let mut pts = [cube_dir(face, u0, v0); 9];
    for (p, (du, dv)) in pts[1..].iter_mut().zip([(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)]) {
        *p = cube_dir(face, u0 + du * half, v0 + dv * half);
    }
    pts
}

/// What `Terrain::bounds` keeps of a node.
#[derive(Clone, Copy)]
struct Known {
    patch: Patch,
    bounds: (f32, f32, u32),
    /// the `select` that last asked for it
    asked: u32,
}

pub struct Terrain {
    /// a node's shape on the globe, height bounds and flags (`node_bounds`), with the `select` that last asked for them
    bounds: HashMap<NodeKey, Known, std::hash::BuildHasherDefault<NodeHasher>>,
    selects: u32,
    /// the cirque lake of a body's lattice cell, if any: its place and water level (see `procgen::tarn_site`)
    tarns: TarnCache,
    /// how many nodes new to the view `node_bounds` may still work out itself in this walk of the tree, and those left for `select`
    miss_budget: u32,
    pending: Vec<(NodeKey, [DVec3; 9], f64)>,
    /// When set, `select` appends the camera-relative bounding sphere of every node it emits.
    pub sphere_log: Option<Vec<glam::Vec4>>,
    /// And then, for each, its (nearest distance to the camera, lowest height, camera-relative).
    pub ground_log: Vec<(f32, f32)>,
    /// the cirque lakes handed to the shaders (`tarns_near`): body id, camera cell (1 km), the lakes nearest first
    near_tarns: Option<(u32, glam::IVec3, Vec<(crate::procgen::TarnSite, f32)>)>,
    ahead: Option<Ahead>,
    /// for the walker of `ahead`: the nodes it has worked out on this walk
    fresh: Option<Vec<(NodeKey, Known)>>,
}

/// The shaders draw the cirque lakes within this distance of the camera (`Terrain::tarns_near`); beyond it a tarn,
/// 110 to 220 m across, is a few pixels at most.
pub const TARN_DRAW_RANGE: f64 = 30000.0;
/// and at most this many of them, the nearest
pub const TARN_DRAW_MAX: usize = 48;

/// The walk ahead of the camera (`Terrain::look_ahead`).
struct Ahead {
    tx: crossbeam_channel::Sender<(u64, Box<Terrain>, Vec<(NodeKey, Known)>)>,
    rx: crossbeam_channel::Receiver<(u64, Box<Terrain>, Vec<(NodeKey, Known)>)>,
    /// the tree the background walks, with its own cache; None while it is away on a walk
    walker: Option<Box<Terrain>>,
    /// nodes it brought that are not in the cache yet (put in a few hundred a frame)
    arrived: Vec<(NodeKey, Known)>,
    /// body and place of the last walk, and of the camera last frame
    at: Option<(u32, DVec3)>,
    cam: Option<(u32, DVec3)>,
    /// counts `clear_cache`: what set out before one is not taken
    epoch: u64,
}

/// The walk looks this many frames ahead of the camera, sets out again when that place has moved this far (metres),
/// and at most this many of its nodes go into the cache in a frame.
const AHEAD_FRAMES: f64 = 20.0;
const AHEAD_STEP: f64 = 4.0;
const AHEAD_TAKE: usize = 800;

/// The threads of the walk ahead: not the frame's (they would hold it up), nor the pool that makes plants and towns
/// (the walk would wait behind hundreds of tiles).
fn ahead_pool() -> &'static rayon::ThreadPool {
    static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(1, |n| n.get() / 4).clamp(1, 4);
        rayon::ThreadPoolBuilder::new().num_threads(n).thread_name(|i| format!("ahead {i}")).start_handler(|_| crate::robust::step_back()).build().expect("look-ahead thread pool")
    })
}

struct Ctx<'a> {
    v: &'a BodyView<'a>,
    planes: Option<[DVec4; 6]>, // normals in the body frame
    root: u32,
    leaf_arc: f64,
    cam_dir: DVec3,
    cam_r: f64,
    /// radius of the sphere that hides things behind the horizon (0 = no horizon culling)
    occluder: f64,
}

impl Terrain {
    pub fn new() -> Self {
        Terrain { bounds: HashMap::default(), selects: 0, tarns: Default::default(), miss_budget: 0, pending: vec![], sphere_log: None, ground_log: vec![], near_tarns: None, ahead: None, fresh: None }
    }

    pub fn clear_cache(&mut self) {
        self.bounds.clear();
        self.tarns.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.near_tarns = None;
        if let Some(a) = &mut self.ahead {
            a.epoch += 1;
            a.arrived.clear();
            a.at = None;
            if let Some(w) = &mut a.walker {
                w.clear_cache();
            }
        }
    }

    /// The ground of body `id` changed within `reach` metres of `at` (on the datum sphere): forget the height bounds of
    /// the nodes there. All the others stay (working out thousands of them again is a stop of its own), and so do the
    /// cirque lakes, which terrain edits do not move.
    pub fn edited(&mut self, id: u32, at: DVec3, reach: f64) {
        let (dir, radius) = (at.normalize(), at.length());
        let out = |p: &Patch| p.dir0.distance(dir) * radius > p.angle * radius * 1.01 + reach + 10.0;
        if reach > 1000.0 {
            self.bounds.retain(|k, n| k.0 != id || out(&n.patch));
        } else {
            // (down the tree to the few nodes there: going through all of them, some hundred thousand, took 20 ms)
            let top = levels_for(radius) - 1;
            let mut look: Vec<(usize, u32, u32, u32)> = (0..6).map(|f| (f, top, 0, 0)).collect();
            while let Some((face, level, ix, iy)) = look.pop() {
                let half = 1.0 / (1u64 << (top - level)) as f64;
                let mid = |i: u32| -1.0 + (2 * i + 1) as f64 * half;
                if out(&Patch::new(face, &patch_points(face, mid(ix), mid(iy), half))) {
                    continue;
                }
                self.bounds.remove(&(id, face as u8, level as u8, ix, iy));
                if level > 0 {
                    look.extend((0..4).map(|k| (face, level - 1, ix * 2 + (k & 1), iy * 2 + (k >> 1))));
                }
            }
        }
        if let Some(a) = &mut self.ahead {
            a.epoch += 1;
            a.arrived.clear();
            a.at = None;
            if let Some(w) = &mut a.walker {
                w.edited(id, at, reach);
            }
        }
    }

    /// Work out the nodes the camera is about to need, in every direction, on other threads: the frame that first
    /// meets a node otherwise waits for its bounds, and a turn of the head or a fast flight meets many at once.
    /// Call once a frame before `select`. It changes nothing but when a node's bounds are worked out: what it has
    /// not brought yet `select` works out itself.
    pub fn look_ahead(&mut self, id: u32, data: &std::sync::Arc<BodyData>, stamps: &std::sync::Arc<Stamps>, cam: DVec3) {
        let mut a = self.ahead.take().unwrap_or_else(|| {
            let (tx, rx) = crossbeam_channel::unbounded();
            let walker = Some(Box::new(Terrain { fresh: Some(vec![]), ..Terrain::new() }));
            Ahead { tx, rx, walker, arrived: vec![], at: None, cam: None, epoch: 0 }
        });
        while let Ok((epoch, mut walker, new)) = a.rx.try_recv() {
            if epoch == a.epoch {
                a.arrived.extend(new);
            } else {
                walker.clear_cache();
            }
            a.walker = Some(walker);
        }
        for _ in 0..a.arrived.len().min(AHEAD_TAKE) {
            if let Some((key, k)) = a.arrived.pop()
                && !self.bounds.contains_key(&key) {
                    self.bounds_insert(key, k.patch, k.bounds);
                }
        }
        // (a jump says nothing about where the camera goes next)
        let step = a.cam.filter(|c| c.0 == id).map_or(DVec3::ZERO, |c| cam - c.1);
        let place = if step.length() < 100.0 { cam + step * AHEAD_FRAMES } else { cam };
        a.cam = Some((id, cam));
        if a.at.is_none_or(|(i, p)| i != id || p.distance(place) > AHEAD_STEP)
            && let Some(mut walker) = a.walker.take() {
                a.at = Some((id, place));
                let (tx, epoch, data, stamps) = (a.tx.clone(), a.epoch, data.clone(), stamps.clone());
                ahead_pool().spawn(move || {
                    let walked = crate::robust::guard("the walk ahead over the ground", || {
                        let view = BodyView { index: 0, id, data: &data, stamps: &stamps, cam: place, center_rel: -place, b2r: DMat3::IDENTITY, planes: None, max_dist: f64::INFINITY };
                        walker.select(&view, &mut vec![], usize::MAX);
                        let new = walker.fresh.replace(vec![]).unwrap_or_default();
                        (walker, new)
                    });
                    // (after a failure there is no walker any more, and the frame works its nodes out as it meets them)
                    if let Ok((walker, new)) = walked {
                        let _ = tx.send((epoch, walker, new));
                    }
                });
            }
        self.ahead = Some(a);
    }

    /// The cirque lakes of body `id` within `TARN_DRAW_RANGE` of `cam` (a direction from the body's centre), nearest
    /// first, at most `TARN_DRAW_MAX`: their places and water levels, as `procgen::tarn_level` finds them. The shaders
    /// read these instead of finding the levels themselves (it took the whole stack of layers five times over, and
    /// cost every vertex several milliseconds even where there were none). Worked out again when the camera has moved
    /// a kilometre.
    pub fn tarns_near(&mut self, id: u32, d: &crate::procgen::BodyData, cam: DVec3) -> &[(crate::procgen::TarnSite, f32)] {
        let cp = cam.normalize() * d.radius;
        let cc = (cp / 1000.0).floor().as_ivec3();
        if !matches!(&self.near_tarns, Some((i, c, _)) if *i == id && *c == cc) {
            let mut out: Vec<(crate::procgen::TarnSite, f32, f64)> = vec![];
            if d.tarns_on() {
                let r = TARN_DRAW_RANGE + 1500.0;
                let cell = |x: f64| (x / (1u32 << crate::procgen::TARN_N) as f64).floor() as i32;
                let (a, b) = (cp - DVec3::splat(r), cp + DVec3::splat(r));
                for cz in cell(a.z)..=cell(b.z) {
                    for cy in cell(a.y)..=cell(b.y) {
                        for cx in cell(a.x)..=cell(b.x) {
                            let key = (id, glam::IVec3::new(cx, cy, cz));
                            // (a cell's middle more than the range off the camera, and off the sphere: nothing there)
                            let mid = (key.1.as_dvec3() + 0.5) * (1u32 << crate::procgen::TARN_N) as f64;
                            if (mid - cp).length() > r + 1800.0 || (mid.length() - d.radius).abs() > 1800.0 + 400.0 {
                                continue;
                            }
                            let t = *self.tarns.get_mut().unwrap().entry(key).or_insert_with(|| {
                                crate::procgen::tarn_cell(key.1, d.seed, d.radius as f32).and_then(|t| d.tarn_level(&t).map(|l| (t, l)))
                            });
                            if let Some((t, l)) = t {
                                let dist = (t.c.to_d() - cp).length();
                                if dist < TARN_DRAW_RANGE {
                                    out.push((t, l, dist));
                                }
                            }
                        }
                    }
                }
            }
            out.sort_by(|x, y| x.2.total_cmp(&y.2));
            out.truncate(TARN_DRAW_MAX);
            self.near_tarns = Some((id, cc, out.into_iter().map(|(t, l, _)| (t, l)).collect()));
        }
        &self.near_tarns.as_ref().unwrap().2
    }

    /// A node's height bounds and flags, from the cache. A node new to the view is worked out here for the first few
    /// of a `select` (`miss_budget`); after that it is put on `pending` and None is returned: `select` works those
    /// out together on all cores and walks the tree again. (One after another they cost a third of a millisecond
    /// each, and a frame that met many, the first one or a fast flight's, stopped for 50 to 100 ms.)
    fn node_bounds(&mut self, c: &Ctx, face: usize, level: u32, ix: u32, iy: u32, at: (f64, f64, f64), arc: f64) -> Option<(Patch, (f32, f32, u32))> {
        let key = (c.v.id, face as u8, level as u8, ix, iy);
        let now = self.selects;
        if let Some(b) = self.bounds.get_mut(&key) {
            b.asked = now;
            return Some((b.patch, b.bounds));
        }
        let corners = patch_points(face, at.0, at.1, at.2);
        if self.miss_budget == 0 {
            self.pending.push((key, corners, arc));
            return None;
        }
        self.miss_budget -= 1;
        let b = Self::bounds_compute(&self.tarns, c.v, &corners, arc);
        let patch = Patch::new(face, &corners);
        self.bounds_insert(key, patch, b);
        Some((patch, b))
    }

    fn bounds_insert(&mut self, key: NodeKey, patch: Patch, bounds: (f32, f32, u32)) {
        let now = self.selects;
        if self.bounds.len() > 400_000 {
            // (the nodes not asked for lately go, not all of them: emptied, every node in view was worked out again
            // in one frame, which took over half a second)
            self.bounds.retain(|_, b| now.wrapping_sub(b.asked) < 512);
            if self.bounds.len() > 300_000 {
                self.bounds.clear();
            }
        }
        let known = Known { patch, bounds, asked: now };
        if let Some(f) = &mut self.fresh {
            f.push((key, known));
        }
        self.bounds.insert(key, known);
    }

    fn bounds_compute(tarns_cache: &TarnCache, v: &BodyView, corners: &[DVec3; 9], arc: f64) -> (f32, f32, u32) {
        let d = v.data;
        let mut lo = f32::MAX;
        let mut hi = f32::MIN;
        // a river that runs above the sea crosses the node: one of the nine points is nearer to its
        // line than the points are apart (and the land there carries water)
        let mut river = false;
        let mut found = [crate::procgen::River { wl: 0.0, d: 0.0, rise: 0.0, hpre: 0.0, w: 0.0, wmax: 0.0, mf: 0.0, fall: 0.0, delta: 0.0, land: 0.0 }; 9];
        let mut hts = [0.0f32; 9];
        for (i, dir) in corners.iter().enumerate() {
            let (h, r) = d.height_river(WPos::from_d(*dir * d.radius), dir.as_vec3(), v.stamps);
            found[i] = r;
            hts[i] = h;
            lo = lo.min(h);
            hi = hi.max(h);
            river |= arc < RIVER_WATER_ARC && r.rise > 0.0 && r.d < arc as f32 * 0.4 + 40.0;
        }
        // (a simulated planet's rivers and lakes are on its map; its lakes are drawn from as far as they can be seen)
        let mut mapped = false;
        if let Some(m) = &d.geo {
            let (w, lake, _) = m.around(corners[0].as_vec3(), arc as f32 * 0.75);
            mapped = w > 0.0 || lake;
            river = lake && arc < LAKE_WATER_ARC || w > 0.0 && arc < (130.0 * w as f64).max(400.0);
        }
        let margin = 25.0 + arc as f32 * 0.12;
        // A cirque lake on the node (one within its reach of the node's middle, give or take the node's half
        // diagonal): its water is drawn as a river's is (bit 15), and its bowl and water are inside the box.
        // (Its level is that of the layers; the shape field's relief scales it by a few percent at most.)
        let mclear = d.mountain_clear(corners, arc as f32);
        // (a range has pinnacles that stand between nine points this far apart: look halfway between neighbours as well)
        if !mclear && (200.0..3000.0).contains(&arc) {
            let reach = arc * 0.8 / d.radius;
            for i in 0..9 {
                for j in 0..i {
                    if (corners[i] - corners[j]).length() < reach {
                        let dir = (corners[i] + corners[j]).normalize();
                        let (h, _) = d.height_river(WPos::from_d(dir * d.radius), dir.as_vec3(), v.stamps);
                        lo = lo.min(h);
                        hi = hi.max(h);
                    }
                }
            }
        }
        let mut tarn = false;
        if arc <= TARN_WATER_ARC && !mclear && d.tarns_on() {
            let cpos = corners[0] * d.radius;
            let near = arc * 0.75 + 286.0;
            let cell = |x: f64| (x / (1u32 << crate::procgen::TARN_N) as f64).floor() as i32;
            let (a, b) = (cpos - DVec3::splat(near + 400.0), cpos + DVec3::splat(near + 400.0));
            let zl = d.zero_level();
            for cz in cell(a.z)..=cell(b.z) {
                for cy in cell(a.y)..=cell(b.y) {
                    for cx in cell(a.x)..=cell(b.x) {
                        let key = (v.id, glam::IVec3::new(cx, cy, cz));
                        // (worked out outside the lock: other nodes are being worked out on other cores)
                        let kept = tarns_cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key).copied();
                        let t = match kept {
                            Some(t) => t,
                            None => {
                                let t = crate::procgen::tarn_cell(key.1, d.seed, d.radius as f32).and_then(|t| d.tarn_level(&t).map(|l| (t, l)));
                                tarns_cache.lock().unwrap_or_else(|e| e.into_inner()).insert(key, t);
                                t
                            }
                        };
                        if let Some((t, l)) = t {
                            if (t.c.to_d() - cpos).length() < arc * 0.75 + 2.6 * t.r0 as f64 {
                                tarn = true;
                                let slack = 10.0 + 0.1 * (l - zl).abs();
                                lo = lo.min(l - 6.0 - 0.2 * t.r0 - slack);
                                hi = hi.max(l + 4.0 + slack);
                            }
                        }
                    }
                }
            }
            let mut tc = tarns_cache.lock().unwrap_or_else(|e| e.into_inner());
            if tc.len() > 200_000 {
                tc.clear();
            }
        }
        // (a volcano near the node: its summit may stand between the nine points, and its blend may take the land down)
        let mut volc = false;
        for v in &d.volcanoes {
            let cpos = corners[0] * d.radius;
            let dist = (v.c.to_d() - cpos).length();
            if dist < arc * 0.75 + 1.25 * v.r as f64 {
                volc = true;
                let x = ((dist - arc * 0.75).max(0.0) / v.r as f64) as f32;
                hi = hi.max(v.base + crate::procgen::volcano_profile(x.clamp(v.crater / v.r, 1.25), v.kind, v.h, v.crater / v.r) + 0.12 * v.h + 20.0);
                lo = lo.min(v.base - 0.16 * v.h - 20.0);
            }
        }
        // (an erg's dunes may reach the node: they stand up to 250 m between the nine points (star dunes); and its pipelines
        // keep the dune code, which is compiled with the volcanoes')
        if d.erg_near(corners, &hts, arc) {
            volc = true;
            hi += (30.0 + 0.15 * arc as f32).min(270.0);
        }
        // (and karst: towers up to 270 m high and pits 30 m deep, compiled with them too)
        let (karst, towers) = d.karst_near(corners, &hts, arc);
        if karst {
            volc = true;
            lo -= 30.0;
            if towers {
                hi += 270.0;
            }
        }
        // + canopy layer on top
        // (bits of the node's info: 15 a river's or a cirque lake's water crosses it, 14 no river layer touches it, 3 no tributary
        // the shaders draw does and no volcano or erg reaches it, 7 no waterfall step does (without bit 3: no volcano or erg reaches it);
        // the last two pick the lean pipelines, see `variant`)
        let (main_clear, trib_clear) = if d.geo.is_some() { (!mapped, true) } else if arc < RIVER_WATER_ARC { d.river_flags(corners, &found, arc as f32) } else { (false, true) };
        let clear = !river && main_clear && trib_clear;
        let steps_clear = clear || d.steps_clear(&found, arc as f32);
        // (13: no alpine range and no crag on it)
        // (16: no river delta reaches it, see delta.rs)
        let dclear = clear || d.delta_clear(corners, &found, arc as f32);
        // (on alpine and crag land the ground between the nine points climbs and falls as steeply as they do among themselves)
        let margin = if mclear { margin } else { margin + 0.10 * arc as f32 + 0.6 * (hts.iter().cloned().fold(f32::MIN, f32::max) - hts.iter().cloned().fold(f32::MAX, f32::min)) };
        let b = ((lo - margin).max(d.min_height), (hi + margin + 25.0).min(d.max_height + 25.0), (river as u32 | tarn as u32) << 15 | (clear as u32) << 14 | ((trib_clear && !volc) as u32) << 3 | ((if trib_clear && !volc { steps_clear } else { !volc }) as u32) << 7 | (mclear as u32) << 13 | (dclear as u32) << 16 | (karst as u32) << 30);
        b
    }

    /// Which terrain pipeline draws a node: 0 the full shader, 1 without the tributaries and the volcanoes (bit 3 of
    /// its info), 2 without those and the waterfall steps (bits 3 and 7), 3 without the volcanoes only (bit 7 without
    /// bit 3: the full shader keeps the steps, so there bit 7 says no volcano reaches the node). See TRIB_CODE in
    /// planet.wgsl and `node_bounds`.
    /// (vegetation) The lean ones have no river delta code either (renderer::DELTA_OFF): a node a delta may reach (bit 16
    /// clear) takes the same pipeline built from a module with the deltas but without the volcanoes: 6 for 1, 4 for 2,
    /// 5 for 3 (5 is also for frames drawn with one pipeline, see Renderer).
    pub fn variant(n: &Node) -> usize {
        let v = match (n.info & 8 != 0, n.info & 0x80 != 0) {
            (false, false) => 0,
            (true, false) => 1,
            (true, true) => 2,
            (false, true) => 3,
        };
        if n.info & 0x10000 == 0 && v != 0 {
            return [0, 6, 4, 5][v];
        }
        v
    }

    /// Where all of a node lies: 0 within 400 m, 2 beyond 160 m, 1 neither is sure. The ground has a leaner program for 0
    /// and 2 (NEAR_CODE and FAR_CODE in terrain.wgsl). It follows from the level: `visit` takes a node only when it lies
    /// beyond the range of the level below, and splits what lies within its own.
    /// `tree_max`: where the woods turn into painted canopy, which the near program leaves out.
    pub fn reach(n: &Node, tree_max: f32) -> u32 {
        let arc = n.cell * GRID as f32;
        let level = (n.info >> 8) & 31;
        let range = arc * RANGE_MULT as f32;
        if level >= 1 && range * 0.5 > 165.0 {
            2
        } else if range + 2.0 * std::f32::consts::SQRT_2 * arc < 300.0 && tree_max * 0.8 > 400.0 {
            0
        } else {
            1
        }
    }

    /// The nodes of each terrain pipeline together, each group nearest first as they came: (the nodes,
    /// [(variant, first, count)] for the groups that have any). One draw per group: drawing runs of the
    /// nearest-first order, switching pipelines between them, cost more than the lean pipelines saved.
    pub fn group_by_variant(nodes: &[Node]) -> (Vec<Node>, Vec<(usize, u32, u32)>) {
        let mut groups: [Vec<Node>; 7] = Default::default();
        for n in nodes {
            groups[Self::variant(n)].push(*n);
        }
        let mut out = Vec::with_capacity(nodes.len());
        let mut draws = vec![];
        for (v, g) in groups.into_iter().enumerate() {
            if !g.is_empty() {
                draws.push((v, out.len() as u32, g.len() as u32));
                out.extend(g);
            }
        }
        (out, draws)
    }

    /// The water's nodes, those for the full pipeline first, then those for the lean one (no tributaries, no
    /// waterfall steps and no white water: WATER_FX in water.wgsl), and how many take the full one. With the wind
    /// up to the whitecaps every node takes the full one.
    pub fn group_water(nodes: &[Node], wind: f32) -> (Vec<Node>, u32) {
        if wind > WHITECAP_WIND {
            return (nodes.to_vec(), nodes.len() as u32);
        }
        let (mut full, lean): (Vec<Node>, Vec<Node>) = nodes.iter().partition(|n| Self::variant(n) != 2);
        let n = full.len() as u32;
        full.extend(lean);
        (full, n)
    }

    /// Order nodes nearest first, so that near ground fills the depth buffer before the ground
    /// behind it is drawn and hidden pixels are rejected before they are shaded.
    pub fn sort_front_to_back(nodes: &mut [Node]) {
        let key = |n: &Node| glam::Vec3::from(n.center_rel).length() - n.cell * GRID as f32 * 0.71;
        nodes.sort_by(|a, b| key(a).total_cmp(&key(b)));
    }

    /// Shadow casters per cascade. `sorted` is the caster list from `shadows::sort_casters` (node,
    /// camera-relative bounding sphere) and `counts` its nested prefixes. A node only matters to a
    /// cascade if its shadow can fall on something the camera sees: the node's sphere, swept away
    /// from the sun across the cascade, must touch the view frustum. Cascades that are reused for
    /// several frames get a margin for the camera turning and moving meanwhile.
    /// Returns one list with a section per cascade, and each section's start and length.
    pub fn cull_shadow_casters(sorted: &[(Node, glam::Vec4)], counts: [u32; 4], view_planes: &[glam::Vec4; 6], sun_dir: glam::Vec3, splits: &[f32; 5], intervals: [u32; 4], max_nodes: usize) -> (Vec<Node>, [u32; 4], [u32; 4]) {
        let mut out = Vec::with_capacity(sorted.len() * 2);
        let (mut first, mut len) = ([0u32; 4], [0u32; 4]);
        for c in 0..4 {
            // degrees the camera may turn and the distance it may move before the cascade is drawn again (shadows.rs)
            let (turn, moved) = match intervals[c].max(1) {
                1 => (2.0f32, 0.0),
                _ => (crate::shadows::TURN, splits[c + 1] * crate::shadows::PAD),
            };
            let sin_t = turn.to_radians().sin();
            // a shadow leaves the cascade after at most its diameter
            let sweep = -sun_dir * (splits[c + 1] * 2.2);
            first[c] = out.len() as u32;
            for (node, s) in &sorted[..(counts[c] as usize).min(sorted.len())] {
                let (a, r) = (s.truncate(), s.w + moved);
                let b = a + sweep;
                let hidden = view_planes[..5].iter().any(|p| {
                    let n = p.truncate();
                    (n.dot(a) + p.w + a.length() * sin_t).max(n.dot(b) + p.w + b.length() * sin_t) < -r
                });
                if !hidden && out.len() < max_nodes {
                    out.push(*node);
                }
            }
            len[c] = out.len() as u32 - first[c];
        }
        (out, first, len)
    }

    /// Select the nodes of one body. Appends to `out`.
    pub fn select(&mut self, v: &BodyView, out: &mut Vec<Node>, max_nodes: usize) {
        self.selects = self.selects.wrapping_add(1);
        let d = v.data;
        let levels = levels_for(d.radius);
        let cam_r = v.cam.length();
        let floor = d.radius + if d.has_water { d.min_height.max(d.sea_level - 50.0) } else { d.min_height } as f64;
        let inv = v.b2r.transpose();
        let c = Ctx {
            v,
            planes: v.planes.map(|ps| ps.map(|p| (inv * p.truncate()).extend(p.w))),
            root: levels - 1,
            leaf_arc: face_arc(d.radius) / (1u64 << (levels - 1)) as f64,
            cam_dir: v.cam.normalize_or_zero(),
            cam_r,
            occluder: if cam_r > floor + 1.0 { floor } else { 0.0 },
        };
        let (out0, log0) = (out.len(), self.sphere_log.as_ref().map_or(0, |l| l.len()));
        loop {
            self.miss_budget = 3;
            self.pending.clear();
            for face in 0..6 {
                self.visit(&c, face, c.root, 0, 0, out, max_nodes);
            }
            if self.pending.is_empty() {
                break;
            }
            // the nodes this walk could not pass: worked out together, then the tree is walked again from the top
            // (their children may be new too: once more per level of new nodes, a few times at most)
            let pending = std::mem::take(&mut self.pending);
            let done: Vec<(f32, f32, u32)> = {
                use rayon::prelude::*;
                let tarns = &self.tarns;
                let pool = if self.fresh.is_some() { ahead_pool() } else { crate::engine::frame_pool() };
                pool.install(|| pending.par_iter().map(|(_, corners, arc)| Self::bounds_compute(tarns, v, corners, *arc)).collect())
            };
            for ((key, corners, _), b) in pending.iter().zip(done) {
                self.bounds_insert(*key, Patch::new(key.1 as usize, corners), b);
            }
            out.truncate(out0);
            if let Some(l) = &mut self.sphere_log {
                l.truncate(log0);
                self.ground_log.truncate(log0);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn visit(&mut self, c: &Ctx, face: usize, level: u32, ix: u32, iy: u32, out: &mut Vec<Node>, max_nodes: usize) {
        let d = c.v.data;
        let r = d.radius;
        let n = 1u64 << (c.root - level);
        let s = 2.0 / n as f64;
        let half = s * 0.5;
        let (u0, v0) = (-1.0 + (ix as f64 + 0.5) * s, -1.0 + (iy as f64 + 0.5) * s);
        let arc = c.leaf_arc * (1u64 << level) as f64;
        let Some((patch, (lo, hi, rbits))) = self.node_bounds(c, face, level, ix, iy, (u0, v0, half), arc) else { return };
        let Patch { dir0, ax, ay, cos_a, .. } = patch;
        let river = rbits & 0x8000 != 0;
        let (lo, hi) = (lo as f64, hi as f64);
        // A node with water draws the water's surface too, which lies above a deep bed: the box must
        // reach it, or the water of a tile at the edge of the view is culled while its surface still shows.
        let hi = if d.has_water && lo < d.sea_level as f64 { hi.max(d.sea_level as f64 + 3.0) } else { hi };
        // behind the horizon?
        if c.occluder > 0.0 {
            let theta = c.cam_dir.dot(dir0).clamp(-1.0, 1.0).acos();
            let limit = (c.occluder / c.cam_r).min(1.0).acos() + (c.occluder / (r + hi)).min(1.0).acos();
            if theta - patch.angle > limit {
                return;
            }
        }
        // oriented box around the patch: tangent axes at the centre, radial extent from the height bounds
        let (hx, hy) = (patch.hx * (r + hi), patch.hy * (r + hi));
        let zmin = cos_a * (r + lo) - r;
        let zmax = hi;
        let origin = dir0 * r;
        let q = c.v.cam - origin;
        let (qx, qy, qz) = (q.dot(ax), q.dot(ay), q.dot(dir0));
        let dist = DVec3::new((qx.abs() - hx).max(0.0), (qy.abs() - hy).max(0.0), (zmin - qz).max(qz - zmax).max(0.0)).length();
        if dist > c.v.max_dist {
            return;
        }
        if let Some(planes) = &c.planes {
            for p in planes {
                let nrm = p.truncate();
                // furthest box corner along the plane normal
                let e = hx * nrm.dot(ax).abs() + hy * nrm.dot(ay).abs();
                let nz = nrm.dot(dir0);
                let z = if nz >= 0.0 { zmax } else { zmin };
                if nrm.dot(q) * -1.0 + e + nz * z + p.w < 0.0 {
                    return;
                }
            }
        }
        let range = |l: u32| c.leaf_arc * (1u64 << l) as f64 * RANGE_MULT;
        if level == 0 || dist > range(level - 1) {
            if out.len() >= max_nodes {
                return;
            }
            let rg = range(level);
            let p0 = WPos::from_d(origin);
            let rel = c.v.b2r * origin + c.v.center_rel;
            let water = d.has_water && (lo < d.sea_level as f64 || river);
            if let Some(log) = &mut self.sphere_log {
                let mid = c.v.b2r * (dir0 * (r + (zmin + zmax) * 0.5)) + c.v.center_rel;
                let rad = (hx * hx + hy * hy + ((zmax - zmin) * 0.5).powi(2)).sqrt();
                log.push(mid.as_vec3().extend(rad as f32));
                self.ground_log.push((dist as f32, (c.v.b2r * (dir0 * (r + zmin)) + c.v.center_rel).y as f32));
            }
            out.push(Node {
                center_rel: rel.as_vec3().to_array(),
                half: half as f32,
                uv0: [u0 as f32, v0 as f32],
                morph_start: (rg * 0.8) as f32,
                morph_end: (rg * 0.98) as f32,
                pos_i: p0.i.to_array(),
                info: face as u32 | c.v.index << 4 | level << 8 | rbits | (water as u32) << 31,
                pos_f: p0.f.to_array(),
                cell: (arc / GRID as f64) as f32,
            });
            return;
        }
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            self.visit(c, face, level - 1, ix * 2 + dx, iy * 2 + dy, out, max_nodes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the walk ahead brings is what `select` works out itself, a flight that follows it meets hardly any
    /// new node, and nothing from before `clear_cache` is taken.
    #[test]
    fn the_walk_ahead_brings_the_same_nodes() {
        let cosmos = crate::universe::Cosmos::build(crate::universe::Universe::default_system(42, 320_000.0), 42, 40.0).unwrap();
        let data = &cosmos.bodies[cosmos.home].data;
        let stamps = std::sync::Arc::new(Stamps::default());
        let up = DVec3::new(0.2, 0.9, 0.3).normalize();
        let go = up.cross(DVec3::X).normalize();
        let (mut with, mut without) = (Terrain::new(), Terrain::new());
        let count = |t: &Terrain| t.bounds.len();
        let (mut met, mut met_plain) = (0, 0);
        for i in 0..40 {
            let cam = up * (data.radius + 400.0) + go * (i as f64 * 6.0);
            let view = BodyView { index: 0, id: 0, data, stamps: &stamps, cam, center_rel: -cam, b2r: DMat3::IDENTITY, planes: None, max_dist: f64::INFINITY };
            with.look_ahead(0, data, &stamps, cam);
            // (as if the frame took as long as the walk)
            while with.ahead.as_ref().is_some_and(|a| a.walker.is_none() && a.rx.is_empty()) {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let before = (count(&with), count(&without));
            let (mut a, mut b) = (vec![], vec![]);
            with.select(&view, &mut a, 8192);
            without.select(&view, &mut b, 8192);
            assert!(bytemuck::cast_slice::<Node, u8>(&a) == bytemuck::cast_slice::<Node, u8>(&b), "frame {i}");
            if i > 8 {
                met += count(&with) - before.0;
                met_plain += count(&without) - before.1;
            }
        }
        assert!(met_plain > 20 && met * 5 < met_plain, "{met} new nodes met with the walk ahead, {met_plain} without");
        for (k, v) in &without.bounds {
            if let Some(w) = with.bounds.get(k) {
                assert_eq!(v.bounds, w.bounds);
            }
        }
        with.clear_cache();
        with.look_ahead(0, data, &stamps, up * (data.radius + 400.0));
        assert_eq!(count(&with), 0);
    }

    /// The near program of the ground draws nothing beyond 400 m and the far one nothing within 160 m (`Terrain::reach`),
    /// and between them they draw nearly all of it.
    #[test]
    fn near_and_far_nodes_lie_where_they_are_said_to() {
        let cosmos = crate::universe::Cosmos::build(crate::universe::Universe::default_system(42, 320_000.0), 42, 40.0).unwrap();
        let data = &cosmos.bodies[cosmos.home].data;
        let stamps = Stamps::default();
        let mut count = [0usize; 3];
        for (i, up) in [DVec3::new(0.2, 0.9, 0.3), DVec3::new(-0.6, 0.3, 0.7), DVec3::new(0.5, -0.4, -0.8), DVec3::new(0.9, 0.1, 0.35)].into_iter().enumerate() {
            let up = up.normalize();
            for agl in [2.0, 60.0, 900.0] {
                let cam = up * (data.radius + data.height_dir(up, &stamps) as f64 + agl);
                let view = BodyView { index: 0, id: 0, data, stamps: &stamps, cam, center_rel: -cam, b2r: DMat3::IDENTITY, planes: None, max_dist: 30_000.0 };
                let mut nodes = vec![];
                Terrain::new().select(&view, &mut nodes, 8192);
                for n in &nodes {
                    let reach = Terrain::reach(n, 2000.0);
                    count[reach as usize] += 1;
                    if reach == 1 || reach == 2 && glam::Vec3::from(n.center_rel).length() > 2000.0 {
                        continue;
                    }
                    let (k, h) = (8, n.half as f64);
                    for y in 0..=k {
                        for x in 0..=k {
                            let at = |j: i32| -h + 2.0 * h * j as f64 / k as f64;
                            let dir = patch_points((n.info & 7) as usize, n.uv0[0] as f64 + at(x), n.uv0[1] as f64 + at(y), h)[0];
                            let d = (dir * (data.radius + data.height_dir(dir, &stamps) as f64)).distance(cam);
                            assert!(if reach == 0 { d < 400.0 } else { d > 160.0 }, "place {i}, {agl} m up: a node of reach {reach} has ground {d:.0} m away");
                        }
                    }
                }
            }
        }
        assert!(count[0] > 50 && count[2] > 50 && count[1] * 10 < count[0] + count[2], "{count:?}");
    }

    /// After an edit of the ground `edited` leaves no node with height bounds from before it, and keeps most nodes.
    #[test]
    fn an_edit_renews_the_nodes_it_reaches() {
        let cosmos = crate::universe::Cosmos::build(crate::universe::Universe::default_system(42, 320_000.0), 42, 40.0).unwrap();
        let data = &cosmos.bodies[cosmos.home].data;
        let up = DVec3::new(0.2, 0.9, 0.3).normalize();
        let cam = up * (data.radius + 300.0);
        let look = |t: &mut Terrain, stamps: &Stamps| {
            let view = BodyView { index: 0, id: 0, data, stamps, cam, center_rel: -cam, b2r: DMat3::IDENTITY, planes: None, max_dist: f64::INFINITY };
            t.select(&view, &mut vec![], 8192);
        };
        let bare = Stamps::default();
        let hill = crate::procgen::Stamp { road: None, center: WPos::from_d((up * data.radius + up.any_orthonormal_vector() * 200.0).normalize() * data.radius), radius: 60.0, height: 900.0, kind: 1.0, falloff: 30.0 };
        let raised = bare.pushed(hill);
        let (mut kept, mut fresh) = (Terrain::new(), Terrain::new());
        look(&mut kept, &bare);
        let before = kept.bounds.len();
        kept.edited(0, hill.center.to_d(), crate::stamp_grid::reach(&hill));
        assert!(kept.bounds.len() * 2 > before && kept.bounds.len() < before, "{} of {before} nodes kept", kept.bounds.len());
        let r = crate::stamp_grid::reach(&hill);
        assert!(kept.bounds.values().all(|n| (n.patch.dir0 * data.radius).distance(hill.center.to_d()) > n.patch.angle * data.radius + r), "no node in reach is left");
        look(&mut kept, &raised);
        look(&mut fresh, &raised);
        let mut same = 0;
        for (k, v) in &fresh.bounds {
            if let Some(w) = kept.bounds.get(k) {
                assert_eq!(v.bounds, w.bounds, "{k:?}");
                same += 1;
            }
        }
        assert!(same * 10 > fresh.bounds.len() * 9);
    }

    /// The ground of a node in an alpine range stays inside its height bounds: a node whose peak stood out of them was
    /// not drawn while the peak was in view, and the stones on it hung in the air.
    #[test]
    fn alpine_ground_stays_inside_the_node_bounds() {
        let scene: serde_json::Value = serde_json::from_str(include_str!("../scenes/biomes/site_alpine.json")).unwrap();
        let u: crate::universe::Universe = serde_json::from_value(scene["universe"].clone()).unwrap();
        let cosmos = crate::universe::Cosmos::build(u, 7, 40.0).unwrap();
        let home = &cosmos.bodies[cosmos.home];
        let data = &home.data;
        let stamps = std::sync::Arc::new(Stamps::default());
        let at = home.def.spawn.unwrap();
        let spot = cosmos.site(cosmos.home, at[0], at[1]).to_body(DVec3::ZERO).normalize();
        let (h0, _) = data.height_river(WPos::from_d(spot * data.radius), spot.as_vec3(), &stamps);
        let cam = spot * (data.radius + h0 as f64 + 2.0);
        let mut t = Terrain::new();
        let view = BodyView { index: 0, id: 0, data, stamps: &stamps, cam, center_rel: -cam, b2r: DMat3::IDENTITY, planes: None, max_dist: 3000.0 };
        t.select(&view, &mut vec![], 8192);
        let (mut nodes, mut worst) = (0, 0.0f32);
        let mut out = 0;
        for n in t.bounds.values() {
            let arc = 2.0 * n.patch.angle * data.radius;
            if !(8.0..1500.0).contains(&arc) || (n.patch.dir0 - spot).length() * data.radius > 3000.0 { continue; }
            nodes += 1;
            let ex = n.patch.dir0.any_orthonormal_vector();
            let ey = n.patch.dir0.cross(ex);
            for j in 0..81 {
                // (inside the circle that fits in the patch)
                let r = arc * 0.34 * ((j % 9) as f64 / 8.0);
                let a = (j / 9) as f64 * 0.698;
                let dir = (n.patch.dir0 + (ex * a.cos() + ey * a.sin()) * (r / data.radius)).normalize();
                let (h, _) = data.height_river(WPos::from_d(dir * data.radius), dir.as_vec3(), &stamps);
                let o = (n.bounds.0 - h).max(h - n.bounds.1);
                out += (o > 0.0) as u32;
                worst = worst.max(o);
                if o > 0.0 {
                    println!("node of {arc} m, {o} m out, bounds {:?}", n.bounds);
                }
            }
        }
        println!("{nodes} nodes, {out} points out of their bounds, by {worst} m at most");
        assert!(nodes > 200);
        assert!(worst <= 0.0, "{worst} m");
    }

    #[test]
    fn face_uv_round_trip_and_edges_match() {
        for face in 0..6 {
            for (u, v) in [(0.0, 0.0), (0.7, -0.3), (-0.999, 0.999), (0.25, 0.9)] {
                let d = cube_dir(face, u, v);
                let (f2, u2, v2) = dir_to_face_uv(d);
                assert_eq!(f2, face);
                assert!((u2 - u).abs() < 1e-9 && (v2 - v).abs() < 1e-9);
            }
        }
        // a point on a shared edge is the same point from both faces
        let a = cube_dir(0, 1.0, 0.37); // +X face, u = +1 edge (towards -Z)
        let (f, u, v) = dir_to_face_uv(a + DVec3::new(-1e-9, 0.0, -1e-9));
        assert_eq!(f, 5);
        assert!((cube_dir(f, u, v) - a).length() < 1e-6);
    }
}
