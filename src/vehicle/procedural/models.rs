//! The meshes the built-in cars are drawn with. A street holds hundreds of cars of a few kinds, so all whole cars of a
//! kind share one body and one wheel mesh per level of detail, painted per instance. They are made in the background
//! as soon as the first car is drawn, the near ones first; until one is ready the next simpler (or finer) one stands in.
//! A screenshot does not make do with that: it waits for them ([`finish`]).
//!
//! A car that is bent has a mesh of its own ([`soft`]).

use super::{in_car_frame, look, skin, KINDS};
use crate::renderer::{EntGpu, EntityDraw, MeshRange, Renderer};
use crate::treegen::{pack_snorm, Mesh, Vertex};
use crate::vehicle::def::VehicleDef;
use crate::vehicle::flex::Visual;
use crate::vehicle::sim::Sim;
use glam::{DMat3, DVec3, Mat4, Vec3};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// Up to this many metres away each level of detail is drawn; beyond, the last.
pub const REACH: [f32; 3] = [13.0, 34.0, 85.0];
pub const LEVELS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Part {
    /// without wheels
    Body,
    Wheel,
    /// with its wheels, for cars that stand and for the far end of the street
    Whole,
}
const PARTS: [Part; 3] = [Part::Body, Part::Wheel, Part::Whole];

pub fn level(distance: f32) -> usize {
    REACH.iter().position(|&r| distance < r).unwrap_or(LEVELS - 1)
}

/// Whether a car of this kind has clear glass at this level of detail, and its driver is seen (further off the panes are
/// dark). The buses and the old cars have a costlier cabin, and only close by.
pub fn seen_into(kind: usize, lod: usize) -> bool {
    lod == 0 || lod == 1 && !matches!(KINDS[kind], "bus" | "omnibus" | "vintage" | "delivery")
}

/// A mesh in the car frame (right, up, back; the ground under its middle at the origin); a wheel is round its hub, the
/// outside towards +x, in (out, back, up).
pub fn mesh(kind: &str, part: Part, lod: usize) -> Mesh {
    let (l, s) = look(kind);
    let c = skin::COARSE[lod];
    match part {
        Part::Body => in_car_frame(skin::whole(&l, &s, kind, c, false)),
        Part::Whole => in_car_frame(skin::whole(&l, &s, kind, c, true)),
        Part::Wheel => skin::wheel(&l, &s, kind, c),
    }
}

enum Slot<T> {
    Making,
    Made(Arc<T>),
}
type Store<K, T> = OnceLock<Mutex<HashMap<K, Slot<T>>>>;

/// What is there under `key`; if nothing, it is made in the background.
fn made<K: std::hash::Hash + Eq + Clone + Send + 'static, T: Send + Sync + 'static>(store: &'static Store<K, T>, key: K, make: impl FnOnce() -> T + Send + 'static) -> Option<Arc<T>> {
    let map = store.get_or_init(Default::default);
    let mut m = map.lock().unwrap_or_else(|p| p.into_inner());
    match m.get(&key) {
        Some(Slot::Made(v)) => Some(v.clone()),
        Some(Slot::Making) => None,
        None => {
            m.insert(key.clone(), Slot::Making);
            drop(m);
            crate::robust::later("car model", move || {
                let v = Arc::new(make());
                map.lock().unwrap_or_else(|p| p.into_inner()).insert(key, Slot::Made(v));
            });
            None
        }
    }
}

/// What is there under `key`, if it is ready.
fn ready<K: std::hash::Hash + Eq, T>(store: &'static Store<K, T>, key: &K) -> Option<Arc<T>> {
    match store.get()?.lock().unwrap_or_else(|p| p.into_inner()).get(key) {
        Some(Slot::Made(v)) => Some(v.clone()),
        _ => None,
    }
}

static MESHES: Store<(usize, Part, usize), Mesh> = OnceLock::new();
static SOFT: Store<(String, usize), Visual> = OnceLock::new();

/// Put a mesh into the store unless someone has, or is at it.
fn stock(key: (usize, Part, usize)) {
    let map = MESHES.get_or_init(Default::default);
    if map.lock().unwrap_or_else(|p| p.into_inner()).contains_key(&key) {
        return;
    }
    let v = Arc::new(mesh(KINDS[key.0], key.1, key.2));
    map.lock().unwrap_or_else(|p| p.into_inner()).insert(key, Slot::Made(v));
}

/// Make them all before they are wanted, one after the other in the background. Called with every frame that has cars.
fn stock_up() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // (the simplest of every kind first: they stand in for all others)
        crate::robust::later("car models", || (0..KINDS.len()).for_each(|kind| PARTS.iter().for_each(|&part| stock((kind, part, LEVELS - 1)))));
        for part in [Part::Whole, Part::Wheel, Part::Body] {
            for kind in 0..KINDS.len() {
                crate::robust::later("car models", move || (0..LEVELS).for_each(|lod| stock((kind, part, lod))));
            }
        }
    });
}

/// Make what cars of these kinds are drawn with, here and now, on every core: for a picture, which nothing comes after.
pub fn finish(r: &mut Renderer, kinds: &[usize]) {
    use rayon::prelude::*;
    let all = kinds.iter().flat_map(|&k| PARTS.iter().flat_map(move |&p| (0..LEVELS).map(move |l| (k, p, l))));
    let missing: Vec<_> = all.filter(|&(k, p, l)| !r.ent_meshes.contains_key(&name(k, p, l))).collect();
    let made: Vec<(_, Mesh)> = missing.into_par_iter().map(|(k, p, l)| (name(k, p, l), mesh(KINDS[k], p, l))).collect();
    r.add_entity_meshes(&made);
}

fn make_soft(kind: &str, lod: usize) -> Visual {
    let (l, s) = look(kind);
    skin::soft(&super::def(kind).unwrap_or_default(), &l, &s, skin::COARSE[lod])
}

/// A copy of the model bound to its nodes for one bent car to change, unpainted (`lod` 0 or 1). It is copied in the
/// background (some 10 MB: a frame would wait for it), so None until it is ready, unless it is wanted `now`.
pub fn copy(kind: &str, lod: usize, now: bool) -> Option<Visual> {
    // (one lies ready for the next car once a kind has been asked for; None: in the making)
    static SPARE: Mutex<Option<HashMap<(String, usize), Option<Visual>>>> = Mutex::new(None);
    let key = (kind.to_string(), lod);
    let mut m = SPARE.lock().unwrap_or_else(|p| p.into_inner());
    let had = m.get_or_insert_default().insert(key.clone(), None);
    drop(m);
    if !matches!(had, Some(None)) {
        crate::robust::later("bent car", move || {
            let v = painted(&soft_now(&key.0, key.1), [1.0; 4]);
            SPARE.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_default().insert(key, Some(v));
        });
    }
    had.flatten().or_else(|| now.then(|| painted(&soft_now(kind, lod), [1.0; 4])))
}

/// The model bound to its nodes, unpainted.
pub fn soft_now(kind: &str, lod: usize) -> Arc<Visual> {
    let map = SOFT.get_or_init(Default::default);
    let key = (kind.to_string(), lod);
    if let Some(Slot::Made(v)) = map.lock().unwrap_or_else(|p| p.into_inner()).get(&key) {
        return v.clone();
    }
    let v = Arc::new(make_soft(kind, lod));
    map.lock().unwrap_or_else(|p| p.into_inner()).insert(key, Slot::Made(v.clone()));
    v
}

pub use skin::painted;

pub fn index(kind: &str) -> usize {
    KINDS.iter().position(|k| *k == kind).unwrap_or(0)
}

/// What the renderer has of them, looked up once a frame.
pub struct Shared {
    have: [[[Option<MeshRange>; LEVELS]; 3]; KINDS.len()],
    /// a mesh was asked to be sent this frame (one goes at a time, in pieces)
    asked: bool,
}

impl Shared {
    pub fn now(r: &Renderer) -> Shared {
        stock_up();
        let mut have = [[[None; LEVELS]; 3]; KINDS.len()];
        for (k, a) in have.iter_mut().enumerate() {
            for (p, b) in a.iter_mut().enumerate() {
                for (l, c) in b.iter_mut().enumerate() {
                    *c = r.ent_meshes.get(&name(k, PARTS[p], l)).copied();
                }
            }
        }
        Shared { have, asked: false }
    }

    /// The mesh to draw, or one that stands in for it.
    pub fn get(&mut self, r: &mut Renderer, kind: usize, part: Part, lod: usize) -> Option<MeshRange> {
        let p = PARTS.iter().position(|q| *q == part)?;
        if let Some(m) = self.have[kind][p][lod] {
            return Some(m);
        }
        if !self.asked {
            if let Some(m) = made(&MESHES, (kind, part, lod), move || mesh(KINDS[kind], part, lod)) {
                self.asked = true;
                if let Some(m) = r.post_entity_mesh(&name(kind, part, lod), &m) {
                    self.have[kind][p][lod] = Some(m);
                    return Some(m);
                }
            }
        }
        if let Some(m) = (lod + 1..LEVELS).chain((0..lod).rev()).find_map(|l| self.have[kind][p][l]) {
            return Some(m);
        }
        // Nothing at all yet: the simplest, which is small enough to be sent whatever else goes this frame. It is ready
        // but in the first moments of a world (`stock_up`), when cars of its kind show a few frames later: to make one here held a
        // frame up by 10 ms, and by 70 to 90 on a busy machine.
        let l = LEVELS - 1;
        let m = ready(&MESHES, &(kind, part, l))?;
        let m = r.add_entity_mesh(&name(kind, part, l), &m);
        self.have[kind][p][l] = Some(m);
        Some(m)
    }
}

/// How far over the road the dark under a car lies, metres: a braking bus presses its front tyres in by two centimetres.
pub const SHADE_LIFT: f32 = 0.03;

/// The dark on the ground under a car (entity.wgsl CAR_SHADE): `m`, `p` its frame and the ground under its middle.
pub struct Shade(MeshRange);

impl Shade {
    pub fn now(r: &mut Renderer) -> Shade {
        Shade(r.ent_meshes.get("car:shade").copied().unwrap_or_else(|| {
            let v = |x: f32, z: f32| Vertex { pos: [x, 0.0, z], normal: pack_snorm(Vec3::Y), color: u32::MAX, uv: [x, z], flags: 60 | 255 << 8 | 10 << 20 };
            r.add_entity_mesh("car:shade", &Mesh { vertices: vec![v(-1.0, -1.0), v(1.0, -1.0), v(1.0, 1.0), v(-1.0, 1.0)], indices: vec![0, 2, 1, 0, 3, 2] })
        }))
    }
    /// Where the cars among `ents` stand, from the dark under them: for the headlamps behind them (lights.rs
    /// `cars_in_beams`).
    pub fn cars(r: &Renderer, ents: &[EntityDraw]) -> Vec<(Mat4, f32, f32)> {
        let Some(own) = r.ent_meshes.get("car:shade").map(|m| (m.first_index, m.base_vertex)) else { return vec![] };
        let of = |e: &EntityDraw| {
            let (m, [x, z, ..]) = (Mat4::from_cols_array_2d(&e.gpu.model), e.gpu.color);
            (m * Mat4::from_scale(Vec3::new(x + 0.5, 1.0, z + 0.5).recip()), x, z)
        };
        ents.iter().filter(|e| (e.mesh.first_index, e.mesh.base_vertex) == own).map(of).collect()
    }
    /// Nothing far off, where it would be less than a pixel high.
    pub fn draw(&self, kind: usize, model: Mat4, distance: f32) -> Option<EntityDraw> {
        let k = 0.9 * (1.0 - ((distance - 90.0) / 50.0).clamp(0.0, 1.0));
        let s = super::spec(KINDS[kind])?;
        let (x, z) = (s.width as f32 * 0.5, s.length as f32 * 0.5);
        let m = model * Mat4::from_translation(Vec3::Y * SHADE_LIFT) * Mat4::from_scale(Vec3::new(x + 0.5, 1.0, z + 0.5));
        (k > 0.0).then(|| EntityDraw { mesh: self.0, gpu: EntGpu { model: m.to_cols_array_2d(), color: [x, z, k, 1.0], params: [0.0; 4], shade: [0.0; 4] } })
    }
}

/// Entities with this name before the kind are cars parked by a plan (a deck's bays): the engine draws them with the
/// street cars' meshes ([`Standing`]), and `unit` is what everything else takes them for.
pub const PARKED: &str = "arch:car:";

/// The kind as one of [`KINDS`].
pub fn known(kind: &str) -> Option<&'static str> {
    KINDS.iter().find(|k| **k == kind).copied()
}

/// Width with mirrors, height and length of a kind.
pub fn size(kind: &str) -> Vec3 {
    static ALL: OnceLock<Mutex<HashMap<usize, Vec3>>> = OnceLock::new();
    let k = index(kind);
    *ALL.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner()).entry(k).or_insert_with(|| {
        // (the simplest has no mirrors: they are 17 cm a side)
        let (lo, hi) = mesh(KINDS[k], Part::Whole, LEVELS - 1).bounds();
        Vec3::new(hi.x.max(-lo.x) * 2.0 + 0.34, hi.y, hi.z.max(-lo.z) * 2.0)
    })
}

/// The simplest mesh of a kind in a box of 1 x 1 x 1 round its middle.
pub fn unit(kind: &str) -> Mesh {
    let s = size(kind);
    let mut m = mesh(KINDS[index(kind)], Part::Whole, LEVELS - 1);
    for v in &mut m.vertices {
        v.pos[1] -= s.y * 0.5;
    }
    crate::architect::kit::unitize(m, s, 0.0)
}

/// A car parked by a plan, as this frame sees it.
pub struct Standing {
    kind: usize,
    model: Mat4,
    distance: f32,
    paint: Paint,
}

impl Standing {
    /// `m`: the turn and place of the entity's middle, without its size.
    pub fn new(kind: &str, m: Mat4, height: f32, color: [f32; 3], number: u64) -> Standing {
        let distance = m.w_axis.truncate().length();
        Standing { kind: index(kind), model: m * Mat4::from_translation(Vec3::Y * -height * 0.5), distance, paint: Paint::of(color, 0.0, number) }
    }

    pub fn draw(list: Vec<Standing>, r: &mut Renderer, ents: &mut Vec<EntityDraw>) {
        if list.is_empty() {
            return;
        }
        let (mut shared, under) = (Shared::now(r), Shade::now(r));
        for c in list {
            ents.extend(under.draw(c.kind, c.model, c.distance));
            let mesh = shared.get(r, c.kind, Part::Whole, level(c.distance));
            ents.extend(mesh.map(|m| c.paint.draw(m, c.model)));
        }
    }
}

fn name(kind: usize, part: Part, lod: usize) -> String {
    format!("car:{}:{part:?}:{lod}", KINDS[kind])
}

/// Colour, lamps and wear of one car.
#[derive(Clone, Copy)]
pub struct Paint {
    pub color: [f32; 3],
    /// bits of the light functions that are on (lights.rs)
    pub lamps: f32,
    /// 0 washed .. 1 filthy
    pub dirt: f32,
    pub plate: u32,
    /// how much of the fallen snow is off it: 0 as on anything that stands .. 1 clean (entity.wgsl, the colour's alpha)
    pub snow_off: f32,
}

impl Paint {
    /// Dirt and number plate from a number of the car's own.
    pub fn of(color: [f32; 3], lamps: f32, seed: u64) -> Paint {
        let r = |k: u64| ((seed.wrapping_add(k).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40) & 0xffff) as f32 / 65535.0;
        // (most are a week from their last wash, a few have never seen one)
        Paint { color, lamps, dirt: 0.14 + 0.52 * r(1).powi(3) + 0.12 * r(2), plate: ((seed.wrapping_mul(0x9e37_79b9_7f4a_7c15)) >> 44) as u32 & 0xffff, snow_off: 0.0 }
    }
    /// `Ent.shade` of material 68 (entity.wgsl car_surface).
    fn shade(&self) -> [f32; 4] {
        // greys, silvers, blues, greens and darker colours are metallic as a rule; white, and every other strong red and
        // yellow, are not
        let [r, g, b] = self.color;
        let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
        let solid = lo > 0.6 || (hi > 0.25 && lo < hi * 0.2 && r >= hi && self.plate & 1 == 0) || hi < 0.012;
        [0.0, self.dirt, self.plate as f32, if solid { 0.0 } else { 0.8 }]
    }
    pub fn draw(&self, mesh: MeshRange, model: Mat4) -> EntityDraw {
        let c = self.color;
        EntityDraw { mesh, gpu: EntGpu { model: model.to_cols_array_2d(), color: [c[0], c[1], c[2], 1.0 + self.snow_off.clamp(0.0, 1.0)], params: [0.0, 0.0, 0.0, self.lamps], shade: self.shade() } }
    }
}

/// Where a whole car's meshes go, from its nodes.
pub struct Fit {
    /// nodes of the metal that is seen, and where they are at rest in the frame the meshes are in
    nodes: Vec<u32>,
    rest: Vec<Vec3>,
}

/// A whole car's body as its nodes have it: the car frame's columns, the ground under its middle, and how far
/// (metres) the metal is off the shape it left the works in.
pub struct Pose {
    pub m: DMat3,
    pub p: DVec3,
    pub dent: f32,
}

/// Whether a car needs a mesh of its own: metal bent for good (work done on it, joules) and visibly so (metres). Hard
/// driving alone makes nodes swing by some centimetres and come back; a whole car's panels do not flutter.
pub fn shows(s: &Sim, dent: f32) -> bool {
    s.damage.energy > 60.0 && dent > 0.02
}

impl Fit {
    pub fn new(d: &VehicleDef) -> Fit {
        let seen = [super::frame::SHELL, super::frame::HOOD, super::frame::BUMPER_F, super::frame::BUMPER_R, super::frame::ROOF];
        let on = |n: &crate::vehicle::def::NodeDef| n.groups.iter().any(|g| seen.contains(&g.as_str()));
        let (nodes, rest) = d.nodes.iter().enumerate().filter(|(_, n)| on(n)).map(|(i, n)| (i as u32, DVec3::new(-n.pos.x, n.pos.z, n.pos.y).as_vec3())).unzip();
        Fit { nodes, rest }
    }

    pub fn pose(&self, s: &Sim) -> Pose {
        let o = s.x.first().copied().unwrap_or(DVec3::ZERO);
        let now: Vec<Vec3> = self.nodes.iter().map(|&i| s.x.get(i as usize).map_or(Vec3::ZERO, |x| (*x - o).as_vec3())).collect();
        let (turn, from, to) = crate::vehicle::bend::rigid(&self.rest, &now);
        let dent = self.rest.iter().zip(&now).map(|(r, x)| (turn * (*r - from) + to).distance_squared(*x)).fold(0.0, f32::max).sqrt();
        let m = turn.as_dmat3();
        Pose { m, p: o + to.as_dvec3() - m * from.as_dvec3(), dent }
    }
}

/// The ground a car stands on, for the dark under it: `at` (the body's own frame) laid through the lowest points of its
/// tyres. The body itself will not do: it sinks on its springs by some centimetres, dips its nose under the brakes, and
/// the dark was then under the road and not seen.
pub fn standing(s: &Sim, at: &Pose) -> (DMat3, DVec3) {
    // (a loaded tyre's nodes stand this far in the ground)
    const PRESSED_IN: f64 = 0.012;
    // where the tyres meet the ground: how far right and back of its middle, and how high
    let mut feet = vec![];
    for w in &s.wheels {
        let low = w.def.tire_nodes.iter().filter_map(|&i| s.x.get(i)).min_by(|a, b| a.y.total_cmp(&b.y));
        if let Some(q) = low {
            let d = *q - at.p;
            feet.push((d.dot(at.m.x_axis), d.dot(at.m.z_axis), q.y + PRESSED_IN));
        }
    }
    let mean = |on: &dyn Fn(&(f64, f64, f64)) -> bool| {
        let (n, sum) = feet.iter().filter(|f| on(f)).fold((0.0, DVec3::ZERO), |(n, t), f| (n + 1.0, t + DVec3::new(f.0, f.1, f.2)));
        (n > 0.0).then(|| sum / n)
    };
    let slope = |a: Option<DVec3>, b: Option<DVec3>, i: usize| match (a, b) {
        (Some(a), Some(b)) if (b[i] - a[i]).abs() > 0.5 => (b.z - a.z) / (b[i] - a[i]),
        _ => 0.0,
    };
    let Some(mid) = mean(&|_| true) else { return (at.m, at.p) };
    let across = slope(mean(&|f| f.0 < 0.0), mean(&|f| f.0 >= 0.0), 0);
    let along = slope(mean(&|f| f.1 < 0.0), mean(&|f| f.1 >= 0.0), 1);
    let level = |v: DVec3, k: f64| (DVec3::new(v.x, 0.0, v.z).normalize_or(v) + DVec3::Y * k).normalize();
    let (x, z) = (level(at.m.x_axis, across), level(at.m.z_axis, along));
    let y = z.cross(x).normalize_or(DVec3::Y);
    (DMat3::from_cols(x, y, z), DVec3::new(at.p.x, mid.z - mid.x * across - mid.y * along, at.p.z))
}

/// A wheel's placement from its nodes: columns out, back, up (turning with it), and its middle.
pub fn wheel(s: &Sim, w: &crate::vehicle::def::WheelDef) -> Option<(DMat3, DVec3)> {
    let (a, b) = (*s.x.get(w.node1)?, *s.x.get(w.node2)?);
    let out = (b - a).normalize_or_zero();
    let c = (a + b) * 0.5;
    let h = *s.x.get(*w.hub_nodes.first()?)? - c;
    let y = (h - out * h.dot(out)).normalize_or_zero();
    (out != DVec3::ZERO && y != DVec3::ZERO).then(|| (DMat3::from_cols(out, y, out.cross(y)), c))
}
