//! Breakable things: objects and building parts that crack, shatter, splinter, topple and collapse.
//!
//! [`hit_entity`] is the one door everything goes through: cars, falling objects, axes, bullets and blasts
//! call it with the energy (joules) they put in, where, and with what push. The destruction profile of the game
//! (destruction.rs) says what may break and how easily.
//!
//! - `material.rs`: what things are made of and the energy that breaks them
//! - `fracture.rs`: cutting them into pieces that keep their volume and mass
//! - `building.rs`: opening an architect building into its structural parts
//! - `support.rs`: which parts still stand, and what comes down next
//! - `blast.rs`, `explode.rs`: explosions
//!
//! A thing that breaks is taken out of the live list and remembered as it was in a [`Record`] (saved with
//! scenes), which is what `restore` puts back. Its pieces are ordinary dynamic entities tagged `debris`, never
//! more than the profile's `debris_max` at once.

pub mod blast;
pub mod building;
pub mod explode;
pub mod fracture;
pub mod material;
pub mod support;
#[cfg(test)]
mod tests;

use crate::architect::kit;
use crate::editor::journal::Doc;
use crate::engine::Engine;
use crate::scene::Entity;
use crate::treegen::Mesh;
use fracture::{Body, Frag, Look, Poly, Rng};
use glam::{DQuat, DVec3, Vec3};
use material::{BreakSpec, OnBreak, PartKind};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use support::Limit;

pub const DEBRIS_TAG: &str = "debris";
/// Most fragments made in one frame; past it things break into fewer.
const FRAME_PIECES: usize = 90;
/// Seconds a piece takes to sink away.
const FADE: f64 = 1.5;
/// Parts of a building let go in one step of a collapse, and the time between steps (s).
const RELEASE: usize = 10;
const STEP: f64 = 0.1;
/// Records kept; the oldest are forgotten past it.
const MAX_RECORDS: usize = 8192;

/// What was changed about an entity, and how it was before.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Record {
    pub entity: Entity,
    /// "broken" (gone), "opened" (a building shell cut into parts), "fallen" (a part that came loose),
    /// "windows" (its glass is out), "cut" (a fence with a gap)
    pub state: String,
    pub time: f64,
    pub cause: String,
    /// the parts an opened building became
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<u32>,
}

/// A structure whose parts are watched.
#[derive(Default)]
struct Group {
    /// from the building while it was whole
    limits: HashMap<u32, Limit>,
    graph: Option<support::Graph>,
    index: HashMap<u32, usize>,
    gone: HashSet<u32>,
    /// overloaded parts and since when
    strained: HashMap<u32, f64>,
    active: bool,
    next: f64,
    fallen: u32,
}

struct Piece {
    id: u32,
    born: f64,
    /// when it started to sink, and how tall it is
    fading: Option<f64>,
    drop: f64,
}

/// What `yield_energy` worked out for an entity, good until a time.
struct Yield {
    rev: u32,
    until: f64,
    energy: f64,
    building: bool,
}

/// What the engine keeps about breakable things (`Engine::breakables`).
#[derive(Default)]
pub struct Breakables {
    pub records: BTreeMap<u32, Record>,
    yields: std::cell::RefCell<HashMap<u32, Yield>>,
    groups: BTreeMap<String, Group>,
    debris: Vec<Piece>,
    /// pushes for bodies the physics has not made yet: (entity, impulse, point), site frame
    kicks: Vec<(u32, DVec3, DVec3, u8)>,
    /// loose building parts on their way down: speed last frame
    falling: HashMap<u32, DVec3>,
    pub(crate) blasts: Vec<explode::Blast>,
    seen_seq: Option<u64>,
    frame_pieces: usize,
    scan: f64,
    /// how long nothing has moved, and since the last look
    rest: f64,
    look: f64,
    gc: bool,
    frozen: bool,
    pub broken_total: u64,
    pub fragments_total: u64,
    /// milliseconds the last frame spent here, and the most since the start
    pub ms: f32,
    pub ms_max: f32,
}

// ------------------------------------------------------------------ the API

/// Put `energy_j` joules into the live entity `id` at `point`, pushed with `impulse` (N s).
///
/// `point` and `impulse` are in the site frame of the body the entity is on (the frame of
/// `Entity::position`). `cause` is one of `destruction::CAUSES`; the active destruction profile decides whether
/// that cause may break things. Damage adds up over hits. Returns true if the entity broke: it (or the part of
/// it that was hit) is then gone from the live list, with fragments in its place, so do not keep using the id.
/// False: it is not breakable, not allowed to break, or only damaged.
pub fn hit_entity(e: &mut Engine, id: u32, energy_j: f64, point: DVec3, impulse: DVec3, cause: &str) -> bool {
    if !e.destroy.cfg.causes.iter().any(|c| c == cause) {
        return false;
    }
    strike(e, id, energy_j, point, impulse, cause)
}

fn allowed(e: &Engine, s: &BreakSpec) -> bool {
    let c = &e.destroy.cfg;
    if s.shell || s.part.is_some() { c.buildings } else { c.props }
}

fn threshold(e: &Engine, s: &BreakSpec) -> f64 {
    let c = &e.destroy.cfg;
    let k = if s.shell || s.part.is_some() { c.building_effort } else { c.prop_effort };
    (s.energy * k as f64).max(1.0)
}

fn live(e: &Engine, id: u32) -> Option<Entity> {
    e.scripts.ctx.borrow().entities.iter().find(|x| x.id == id).cloned()
}

/// Joules a live entity still takes before it gives way to `cause`; infinite when it stands whatever hits it. Asked
/// for everything near every car every frame, so the working out is kept for a while (`rev` tells a changed shape).
pub fn yield_energy(e: &Engine, x: &Entity, rev: u32, cause: &str) -> f64 {
    let c = &e.destroy.cfg;
    if !(c.props || c.buildings) || !c.causes.iter().any(|k| k == cause) {
        return f64::INFINITY;
    }
    let mut seen = e.breakables.yields.borrow_mut();
    if seen.len() > 20_000 {
        seen.clear();
    }
    let k = seen.entry(x.id).or_insert(Yield { rev, until: f64::NEG_INFINITY, energy: f64::INFINITY, building: false });
    if k.rev != rev || !(e.time < k.until && k.until - e.time < 3.0) {
        let s = material::derive(x).filter(|s| !scrap(x, s));
        // (not all in the same frame)
        *k = Yield { rev, until: e.time + 2.0 + (x.id % 16) as f64 * 0.05, energy: s.as_ref().map_or(f64::INFINITY, |s| s.energy), building: s.is_some_and(|s| s.shell || s.part.is_some()) };
    }
    if !k.energy.is_finite() || !(if k.building { c.buildings } else { c.props }) {
        return f64::INFINITY;
    }
    let effort = if k.building { c.building_effort } else { c.prop_effort };
    let had = x.data.get("break_damage").and_then(Value::as_f64).unwrap_or(0.0);
    ((k.energy * effort as f64).max(1.0) - had).max(1.0)
}

/// Joules a live entity takes when nothing has hurt it yet (0 for what does not break).
pub fn whole_energy(e: &Engine, id: u32) -> f64 {
    let c = e.scripts.ctx.borrow();
    c.entities.iter().find(|x| x.id == id).and_then(material::derive).map_or(0.0, |s| threshold(e, &s))
}

/// Pieces of pieces are not broken again, nor small ones.
fn scrap(x: &Entity, s: &BreakSpec) -> bool {
    let gen_ = x.data.get("debris").and_then(Value::as_u64).unwrap_or(0);
    gen_ >= 2 || (gen_ == 1 && (s.on_break == OnBreak::Topple || size_of(x).max_element() < 0.6))
}

/// Middle of an entity in its body's site frame.
pub fn centre(e: &Engine, x: &Entity) -> DVec3 {
    let mut p = DVec3::new(x.position[0] as f64, x.position[1] as f64, x.position[2] as f64);
    if x.snap_to_ground {
        p.y += e.ground_on(e.body_or_home(&x.body), p.x, p.z) as f64;
    }
    p
}

fn size_of(x: &Entity) -> DVec3 {
    DVec3::new(x.scale[0] as f64, x.scale[1] as f64, x.scale[2] as f64).abs()
}

fn arr3(p: DVec3) -> [f32; 3] {
    [p.x as f32, p.y as f32, p.z as f32]
}

fn round2(p: DVec3) -> [f64; 3] {
    [p.x, p.y, p.z].map(|v| (v * 100.0).round() / 100.0)
}

/// The same without asking the profile about the cause (collapses, tools).
fn strike(e: &mut Engine, id: u32, energy: f64, point: DVec3, impulse: DVec3, cause: &str) -> bool {
    if !(energy > 0.0 && energy.is_finite() && point.is_finite() && impulse.is_finite()) {
        return false;
    }
    let Some(ent) = live(e, id) else { return false };
    let Some(spec) = material::derive(&ent).filter(|s| allowed(e, s)) else { return false };
    if scrap(&ent, &spec) {
        return false;
    }
    let need = threshold(e, &spec);
    let mut before = ent.data.get("break_damage").and_then(Value::as_f64).unwrap_or(0.0);
    if spec.shell && before > 0.0 {
        // a wall is as weak as its weakest spot: blows on another bay start afresh
        let at = ent.data.get("break_at").and_then(|v| serde_json::from_value::<[f64; 3]>(v.clone()).ok());
        if at.is_none_or(|a| DVec3::from_array(a).distance(point) > 3.0) {
            before = 0.0;
        }
    }
    let total = before + energy;
    if total < need {
        let mut c = e.scripts.ctx.borrow_mut();
        if let Some(x) = c.entities.iter_mut().find(|x| x.id == id) {
            if !x.data.is_object() {
                x.data = json!({});
            }
            x.data["break_damage"] = json!((total * 10.0).round() / 10.0);
            if spec.shell {
                x.data["break_at"] = json!(round2(point));
            }
        }
        drop(c);
        if energy > need * 0.03 {
            let t = e.time;
            e.agent.emit(t, "entity_damaged", json!({"id": id, "name": ent.name, "material": spec.mat.name, "damage": total / need, "position": round2(point), "cause": cause}));
        }
        return false;
    }
    break_entity(e, &ent, &spec, total / need, point, impulse, cause)
}

/// Break an entity now. `power` is how many times over the energy would have broken it.
fn break_entity(e: &mut Engine, ent: &Entity, spec: &BreakSpec, power: f64, point: DVec3, impulse: DVec3, cause: &str) -> bool {
    if spec.on_break == OnBreak::Lifecycle && !spec.shell && ent.lifecycle.is_some() {
        return into_damaged_state(e, ent, cause);
    }
    if spec.shell {
        let parts = open_shell(e, ent, cause);
        if parts.is_empty() {
            return false;
        }
        // the blow goes through the bay it struck
        if let Some(p) = nearest_part(e, &parts, point) {
            strike(e, p, spec.energy * power * e.destroy.cfg.building_effort.max(0.01) as f64, point, impulse, cause);
        }
        return true;
    }
    if ent.data.get("kit").is_some_and(|k| k.get("f").is_some()) {
        return break_fence(e, ent, spec, power, point, impulse, cause);
    }
    // what stood on it or beside it is worked out from the building as it was
    let group = material::group_of(ent).filter(|_| spec.part.is_some());
    if let Some(g) = &group {
        ensure_group(e, g);
    }
    let at = centre(e, ent);
    wake_near(e, at, size_of(ent).length() + 1.5);
    remember(e, ent, "broken", cause, vec![]);
    remove(e, &[ent.id]);
    let made = match spec.on_break {
        OnBreak::Topple => topple(e, ent, spec, at, point, impulse),
        OnBreak::Vanish => 0,
        _ => shatter(e, ent, spec, at, power, point, impulse, None),
    };
    dust(e, ent, spec, at, point);
    e.breakables.broken_total += 1;
    let t = e.time;
    let how = if spec.on_break == OnBreak::Topple { "topple" } else { spec.mat.behaviour.name() };
    e.agent.emit(
        t,
        "entity_broken",
        json!({"id": ent.id, "name": ent.name, "material": spec.mat.name, "how": how, "position": round2(point), "cause": cause, "pieces": made, "mass": (spec.mass * 10.0).round() / 10.0,
               "part": spec.part.map(|p| p.name()), "building": group}),
    );
    if let Some(g) = group {
        disturb(e, &g, ent.id);
    }
    true
}

/// A fence is one entity round a whole field: only the posts and rails near the blow come out.
fn break_fence(e: &mut Engine, ent: &Entity, spec: &BreakSpec, power: f64, point: DVec3, impulse: DVec3, cause: &str) -> bool {
    let Some(m) = kit::from_data(&ent.data) else { return false };
    let (at, rot) = (centre(e, ent), ent.rotation_quat().as_dquat());
    let l = (rot.inverse() * (point - at)).as_vec3();
    let ball = [l.x, l.y, l.z, (1.6 * power.cbrt()).min(8.0) as f32];
    let (mut rest, mut out) = (m.clone(), m);
    without(&mut rest, &[ball]);
    within(&mut out, ball);
    if out.indices.is_empty() {
        return false;
    }
    let mut d = ent.data.clone();
    let mut cut: Vec<[f32; 4]> = d["kit"].get("cut").and_then(|c| serde_json::from_value(c.clone()).ok()).unwrap_or_default();
    // (many blows on one fence: later ones do not remember the earliest)
    if cut.len() >= 64 {
        cut.remove(0);
    }
    cut.push(ball);
    d["kit"]["cut"] = json!(cut);
    if let Some(o) = d.as_object_mut() {
        o.remove("break_damage");
    }
    let name = format!("arch:cut:{:016x}", fracture::hash(&d["kit"].to_string()));
    e.add_generated_meshes(&[(name.clone(), rest)]);
    remember(e, ent, "cut", cause, vec![]);
    if let Some(x) = e.scripts.ctx.borrow_mut().entities.iter_mut().find(|x| x.id == ent.id) {
        x.mesh = name;
        x.data = d;
    }
    e.breakables.gc = true;
    let list = fracture::bodies_of_mesh(&out, DVec3::ONE, 40, BOX);
    let mass = list.iter().map(|b| b.poly.volume()).sum::<f64>().max(1e-4) * spec.mat.density;
    let part = BreakSpec { mass, ..spec.clone() };
    let made = shatter(e, ent, &part, at, power, point, impulse, Some(list));
    dust(e, ent, &part, point, point);
    e.breakables.broken_total += 1;
    let t = e.time;
    e.agent.emit(t, "entity_broken", json!({"id": ent.id, "name": ent.name, "material": spec.mat.name, "how": "breach", "position": round2(point), "cause": cause, "pieces": made, "mass": (mass * 10.0).round() / 10.0, "part": null, "building": null}));
    true
}

/// A thing with a lifecycle (a storefront, a crop) goes into its damaged state, from which its rules mend it.
fn into_damaged_state(e: &mut Engine, ent: &Entity, cause: &str) -> bool {
    use crate::world::lifecycle::{self, Library};
    let lib = Library::get();
    let now = crate::world::now(e).days();
    let Some(lc) = &ent.lifecycle else { return false };
    let to = lib.presets.get(&lc.preset).map(|p| p.damaged.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "damaged".into());
    let from = lc.state.clone();
    if from == to {
        return false;
    }
    let mut gone = false;
    {
        let mut c = e.scripts.ctx.borrow_mut();
        if let Some(x) = c.entities.iter_mut().find(|x| x.id == ent.id) {
            gone = lifecycle::enter(x, &to, now, lib);
            if let Some(o) = x.data.as_object_mut() {
                o.remove("break_damage");
            }
        }
        if gone {
            c.entities.retain(|x| x.id != ent.id);
        }
    }
    let t = e.time;
    e.agent.emit(t, "lifecycle_changed", json!({"id": ent.id, "from": from, "to": to, "at_day": now, "cause": cause, "removed": gone}));
    true
}

fn remember(e: &mut Engine, ent: &Entity, state: &str, cause: &str, parts: Vec<u32>) {
    // pieces, and what is only there while someone looks, are not worth keeping
    if ent.tags.iter().any(|t| t == DEBRIS_TAG || t == "lod_transient") && !e.breakables.records.contains_key(&ent.id) {
        return;
    }
    let time = e.utime();
    let r = &mut e.breakables.records;
    match r.get_mut(&ent.id) {
        // (a wall that came loose and then broke is remembered as it stood)
        Some(x) => {
            x.state = state.into();
            x.time = time;
            x.cause = cause.into();
            if !parts.is_empty() {
                x.parts = parts;
            }
        }
        None => {
            let mut was = ent.clone();
            if let Some(o) = was.data.as_object_mut() {
                o.remove("break_damage");
                o.remove("break_at");
            }
            r.insert(ent.id, Record { entity: was, state: state.into(), time, cause: cause.into(), parts });
            if r.len() > MAX_RECORDS
                && let Some(old) = r.iter().min_by(|a, b| a.1.time.total_cmp(&b.1.time)).map(|x| *x.0)
            {
                r.remove(&old);
            }
        }
    }
}

/// Take live entities out; children lose their parent.
fn remove(e: &mut Engine, ids: &[u32]) {
    let set: HashSet<u32> = ids.iter().copied().collect();
    {
        let mut c = e.scripts.ctx.borrow_mut();
        c.entities.retain_mut(|x| {
            if x.parent != 0 && set.contains(&x.parent) {
                x.parent = 0;
            }
            !set.contains(&x.id)
        });
    }
    for id in ids {
        e.wake_entity(*id);
    }
    e.breakables.gc = true;
}

/// Add entities with new ids (one look for the highest id, however many there are).
fn spawn(e: &mut Engine, list: Vec<Entity>) -> Vec<u32> {
    if list.is_empty() {
        return vec![];
    }
    let mut id = {
        let c = e.scripts.ctx.borrow();
        c.entities.iter().map(|x| x.id).max().unwrap_or(0).max(c.next_id).max(e.world.store.max_id)
    };
    let mut ids = vec![];
    let mut c = e.scripts.ctx.borrow_mut();
    for mut x in list {
        id += 1;
        x.id = id;
        if x.name.is_empty() {
            x.name = format!("{}_{id}", x.tags.first().cloned().unwrap_or_else(|| "part".into()));
        }
        ids.push(id);
        c.entities.push(x);
    }
    c.next_id = id;
    ids
}

// ------------------------------------------------------------------ pieces

/// The convex bodies an entity is made of, in its own frame in metres.
fn bodies(e: &Engine, ent: &Entity, spec: &BreakSpec) -> Vec<Body> {
    let half = size_of(ent) * 0.5;
    if let Some(f) = ent.data.get("kit").and_then(|k| k.get("s")).and_then(|s| serde_json::from_value::<Frag>(s.clone()).ok()) {
        let poly = Poly::hull(&f.points()).unwrap_or_else(|| Poly::cuboid(half));
        return vec![Body { poly, look: Look { mat: f.o[0], layer: f.o[1], col: f.oc, tint: f.o[2] == 1 } }];
    }
    if let Some(m) = ent.data.get("kit").and_then(|_| kit::from_data(&ent.data)) {
        if matches!(spec.part, Some(PartKind::Wall | PartKind::Floor | PartKind::Column)) {
            let poly = match slab_of(ent) {
                Some((c, h)) => Poly::cuboid(h).shifted(c),
                None => Poly::cuboid(half),
            };
            return vec![Body { poly, look: outer_look(&m) }];
        }
        return fracture::bodies_of_mesh(&m, half * 2.0, 40, u32::MAX);
    }
    let glassy = spec.mat.name == "glass";
    let look = if glassy { Look { mat: kit::M_GLASS, layer: 255, col: spec.mat.inner_col, tint: false } } else { Look::PLAIN };
    let hollow = spec.hollow > 0.0 && spec.part.is_none() && half.min_element() > spec.hollow * 3.0;
    let one = |poly: Poly| vec![Body { poly, look }];
    let panels = |round: bool| fracture::hollow_panels(half, spec.hollow.max(0.012), round).into_iter().map(|poly| Body { poly, look }).collect();
    match ent.mesh.as_str() {
        "cylinder" | "capsule" if hollow => panels(true),
        "cylinder" | "capsule" => one(Poly::round(half, 12, 1.0)),
        "cone" => one(Poly::round(half, 12, 0.0)),
        "sphere" => one(Poly::ball(half)),
        "plane" => one(Poly::cuboid(DVec3::new(half.x, 0.005, half.z))),
        m if m.contains('.') => {
            let b = e.renderer.entity_mesh_data(m).filter(|(v, _)| v.len() < 60_000).map(|(v, i)| fracture::bodies_of_mesh(&Mesh { vertices: v.to_vec(), indices: i.to_vec() }, half * 2.0, 40, u32::MAX)).unwrap_or_default();
            if b.is_empty() { one(Poly::cuboid(half)) } else { b }
        }
        _ if hollow => panels(false),
        _ => one(Poly::cuboid(half)),
    }
}

/// The wall inside a part whose box holds more than that (`Cut::slab`), middle and half size.
fn slab_of(e: &Entity) -> Option<(DVec3, DVec3)> {
    let b: [f64; 6] = serde_json::from_value(e.data.get("break_box")?.clone()).ok()?;
    Some((DVec3::new(b[0], b[1], b[2]), DVec3::new(b[3], b[4], b[5]).max(DVec3::splat(0.02))))
}

/// The wall material a kit mesh shows most of (by area).
fn outer_look(m: &Mesh) -> Look {
    let mut by: BTreeMap<u32, (f32, u32)> = BTreeMap::new();
    for t in m.indices.chunks_exact(3) {
        let v = &m.vertices[t[0] as usize];
        let id = v.flags & 255;
        if fracture::mat_of_kit(id).is_some() && id != kit::M_GLASS {
            let p = [0, 1, 2].map(|k| Vec3::from(m.vertices[t[k] as usize].pos));
            let e = by.entry(id).or_insert((0.0, t[0]));
            e.0 += (p[1] - p[0]).cross(p[2] - p[0]).length();
        }
    }
    // (the inner plaster face is as big as the outer one: any other material wins over it)
    let best = by.iter().max_by(|a, b| (a.1.0 * if *a.0 == kit::M_PLASTER { 0.4 } else { 1.0 }).total_cmp(&(b.1.0 * if *b.0 == kit::M_PLASTER { 0.4 } else { 1.0 })));
    let Some((id, (_, vi))) = best else { return Look::PLAIN };
    let v = &m.vertices[*vi as usize];
    let c = v.color.to_le_bytes();
    if *id == kit::M_FACADE {
        // (rubble has no windows)
        return Look { mat: kit::M_CONCRETE, layer: 0, col: [c[0], c[1], c[2]].map(|x| x as f32 / 255.0), tint: false };
    }
    Look { mat: *id, layer: (v.flags >> 20) & 255, col: [c[0], c[1], c[2]].map(|x| x as f32 / 255.0), tint: c[3] > 127 }
}

/// The name of a material the physics knows (density comes from the entity's own mass).
fn phys_material(m: &str) -> &'static str {
    match m {
        "glass" => "glass",
        "wood" => "wood",
        "metal" => "steel",
        "plastic" => "plastic",
        "stone" => "stone",
        "brick" => "brick",
        _ => "concrete",
    }
}

fn piece_seed(ent: &Entity) -> u64 {
    fracture::hash(&format!("{}|{}|{:?}", ent.id, ent.mesh, ent.scale))
}

/// A long wall or slab is breached where it is struck: split it into what stays and the length that breaks.
/// Returns the middle and half size of the broken stretch, and those of the rest, in the entity's frame.
pub fn breach(half: DVec3, hit: DVec3, power: f64) -> (DVec3, DVec3, Vec<(DVec3, DVec3)>) {
    let long = if half.x >= half.z { 0 } else { 2 };
    let len = half[long] * 2.0;
    // about as wide as it is tall, wider for harder blows
    let w = (half.min_element() * 4.0).max(1.6) * power.max(1.0).cbrt();
    if len < w * 1.6 {
        return (DVec3::ZERO, half, vec![]);
    }
    let c = hit[long].clamp(-half[long] + w * 0.5, half[long] - w * 0.5);
    let (mut a, mut b) = (c - w * 0.5, c + w * 0.5);
    // no stubs
    if a + half[long] < 0.5 {
        a = -half[long];
    }
    if half[long] - b < 0.5 {
        b = half[long];
    }
    let cut = |lo: f64, hi: f64| {
        let (mut m, mut h) = (DVec3::ZERO, half);
        m[long] = (lo + hi) * 0.5;
        h[long] = (hi - lo) * 0.5;
        (m, h)
    };
    let mut rest = vec![];
    if a > -half[long] {
        rest.push(cut(-half[long], a));
    }
    if b < half[long] {
        rest.push(cut(b, half[long]));
    }
    let (m, h) = cut(a, b);
    (m, h, rest)
}

/// Break an entity into fragments. Returns how many became entities.
#[allow(clippy::too_many_arguments)]
fn shatter(e: &mut Engine, ent: &Entity, spec: &BreakSpec, at: DVec3, power: f64, point: DVec3, impulse: DVec3, of: Option<Vec<Body>>) -> usize {
    let rot = ent.rotation_quat().as_dquat();
    let mut ent = ent.clone();
    let mut at = at;
    let mut mass = spec.mass;
    let boxy = ent.mesh == "cube" && spec.hollow == 0.0 && !ent.dynamic;
    if boxy && (spec.part.is_some() || size_of(&ent).max_element() > 4.0) {
        let half = size_of(&ent) * 0.5;
        let (m, h, rest) = breach(half, rot.inverse() * (point - at), power);
        if !rest.is_empty() {
            let mut keep = vec![];
            for (c, rh) in &rest {
                let mut x = ent.clone();
                x.position = arr3(at + rot * *c);
                x.snap_to_ground = false;
                x.scale = arr3(*rh * 2.0);
                x.name = String::new();
                if ent.mass > 0.0 {
                    x.mass = ent.mass * (rh.element_product() / half.element_product()) as f32;
                }
                if let Some(o) = x.data.as_object_mut() {
                    o.remove("break_damage");
                }
                if !x.data.is_object() {
                    x.data = json!({});
                }
                x.data["left_of"] = json!(ent.id);
                keep.push(x);
            }
            mass *= h.element_product() / half.element_product();
            let ids = spawn(e, keep);
            crate::architect::agent::adopt_entities(ent.id, &ids);
            if let Some(r) = e.breakables.records.get_mut(&ent.id) {
                r.parts.extend(&ids);
            }
            if let Some(g) = material::group_of(&ent)
                && let Some(gr) = e.breakables.groups.get_mut(&g)
            {
                // what is left of a wall may carry what the wall did
                if let Some(l) = gr.limits.get(&ent.id).copied() {
                    gr.limits.extend(ids.iter().map(|i| (*i, l)));
                }
                gr.graph = None;
            }
            at += rot * m;
            ent.scale = arr3(h * 2.0);
        }
    }
    let list = of.unwrap_or_else(|| bodies(e, &ent, spec));
    let hit = rot.inverse() * (point - at);
    let volume: f64 = list.iter().map(|b| b.poly.volume()).sum::<f64>().max(1e-9);
    let quota = FRAME_PIECES.saturating_sub(e.breakables.frame_pieces).min(e.destroy.cfg.debris_max as usize);
    let quota = quota.min(if spec.part.is_some() { 14 } else { 32 });
    if quota == 0 {
        return 0;
    }
    let seed = piece_seed(&ent);
    // how many pieces each body gives
    let want: Vec<usize> = list
        .iter()
        .map(|b| {
            let (lo, hi) = b.poly.bounds();
            let m = fracture::mat_of_kit(b.look.mat).and_then(material::mat).unwrap_or(spec.mat);
            if spec.pieces > 0 { ((spec.pieces as f64 * b.poly.volume() / volume).round() as usize).max(1) } else { fracture::piece_count(hi - lo, m) }
        })
        .collect();
    let total: usize = want.iter().sum();
    let k = (quota as f64 / total.max(1) as f64).min(1.0);
    let mut cells: Vec<(Poly, Look, &'static material::BreakMat)> = vec![];
    for (i, (b, n)) in list.iter().zip(&want).enumerate() {
        let m = fracture::mat_of_kit(b.look.mat).and_then(material::mat).unwrap_or(spec.mat);
        let n = ((*n as f64 * k).round() as usize).max(1);
        cells.extend(fracture::fracture(&b.poly, m, n, hit, seed ^ (i as u64 * 0x9e37)).into_iter().map(|p| (p, b.look, m)));
    }
    cells.sort_by(|a, b| b.0.volume().total_cmp(&a.0.volume()));
    // the push: strongest where the blow landed, adding up to the impulse
    let info: Vec<(f64, DVec3)> = cells.iter().map(|c| c.0.mass_centre()).collect();
    let r = size_of(&ent).max_element().max(0.3) * 0.5;
    let near: Vec<f64> = info.iter().map(|(_, c)| (-(c.distance(hit) / r).powi(2)).exp() + 0.05).collect();
    let per = mass / volume;
    let share: f64 = info.iter().zip(&near).map(|((v, _), w)| v * per * w).sum::<f64>().max(1e-9);
    // (what the blow had to spare over the break throws the pieces apart)
    let burst = match spec.mat.behaviour {
        material::Behaviour::Shatter => 1.6,
        material::Behaviour::Chunk => 1.3,
        _ => 0.6,
    } * power.min(8.0).sqrt();
    // a slab bursts out of its plane, the way it was pushed: its pieces would only jam each other sideways
    let half = size_of(&ent) * 0.5;
    let thin = (0..3).min_by(|a, b| half[*a].total_cmp(&half[*b])).unwrap();
    let normal = [DVec3::X, DVec3::Y, DVec3::Z][thin];
    let out_of = (half[thin] < half.max_element() * 0.3).then(|| {
        let d = (rot * normal).dot(impulse);
        // (no push to go by: away from the side that was struck)
        rot * normal * if d.abs() > 1.0 { d.signum() } else if hit[thin] > 0.0 { -1.0 } else { 1.0 }
    });
    let mut rng = Rng(seed ^ 0x5eed);
    let now = e.time;
    let age = ent.data.get("debris").and_then(Value::as_u64).unwrap_or(0) + 1;
    let v0 = DVec3::new(ent.velocity[0] as f64, ent.velocity[1] as f64, ent.velocity[2] as f64);
    let mut out = vec![];
    let mut meshes: Vec<(String, Mesh)> = vec![];
    for (((poly, look, m), (vol, c)), w) in cells.iter().zip(&info).zip(&near) {
        let (lo, hi) = poly.bounds();
        let big = (hi - lo).max_element();
        let kg = vol * per;
        if out.len() >= quota || big < if m.name == "glass" { 0.12 } else { 0.08 } || kg < 0.005 {
            continue;
        }
        let (f, mid, size) = Frag::new(poly, look, m);
        let name = f.key();
        if !e.renderer.ent_meshes.contains_key(&name) && !meshes.iter().any(|x| x.0 == name) {
            meshes.push((name.clone(), f.mesh()));
        }
        let mut away = (rot * (*c - hit)).normalize_or(DVec3::Y);
        if let Some(n) = out_of {
            away = (n * (0.6 + 1.4 * w) + away * 0.3).normalize_or(n);
        }
        let dv = (impulse * *w / share).clamp_length_max(40.0);
        let jitter = DVec3::new(rng.range(-1., 1.), rng.range(0., 1.), rng.range(-1., 1.));
        let v = v0 + dv + (away + jitter * 0.4) * burst * rng.range(0.4, 1.0);
        out.push(Entity {
            name: format!("{}_piece", m.name),
            mesh: name,
            position: arr3(at + rot * mid),
            rotation: ent.rotation,
            scale: arr3(size),
            color: ent.color,
            tags: vec![DEBRIS_TAG.into()],
            data: json!({"debris": age, "break_mat": m.name, "kit": {"s": f}}),
            collider: false,
            body: ent.body.clone(),
            dynamic: true,
            material: phys_material(m.name).into(),
            mass: kg.max(0.005) as f32,
            density: (kg / vol.max(1e-9)) as f32,
            velocity: arr3(v),
            ..Default::default()
        });
    }
    e.add_generated_meshes(&meshes);
    let n = out.len();
    let ids = spawn(e, out);
    e.breakables.frame_pieces += n;
    e.breakables.rest = 0.0;
    e.breakables.frozen = false;
    e.breakables.fragments_total += n as u64;
    e.breakables.debris.extend(ids.into_iter().map(|id| Piece { id, born: now, fading: None, drop: 0.0 }));
    n
}

/// Shear a post off at its foot: the whole thing falls the way it was pushed.
fn topple(e: &mut Engine, ent: &Entity, spec: &BreakSpec, at: DVec3, point: DVec3, impulse: DVec3) -> usize {
    let mut x = ent.clone();
    x.name = format!("{}_fallen", spec.mat.name);
    x.position = arr3(at + DVec3::Y * 0.03);
    x.snap_to_ground = false;
    x.dynamic = true;
    x.collider = false;
    x.upright = false;
    x.script = String::new();
    x.light = None;
    x.emissive = 0.0;
    x.lifecycle = None;
    x.stream = None;
    x.parent = 0;
    x.tags.retain(|t| t != "building" && t != "landmark");
    x.tags.insert(0, DEBRIS_TAG.into());
    if !x.data.is_object() {
        x.data = json!({});
    }
    x.data["debris"] = json!(1);
    x.data["break_mat"] = json!(spec.mat.name);
    x.data.as_object_mut().unwrap().remove("break_damage");
    x.material = phys_material(spec.mat.name).into();
    x.mass = spec.mass as f32;
    x.density = spec.mat.density as f32;
    let now = e.time;
    let ids = spawn(e, vec![x]);
    let id = ids[0];
    // enough of a push to tip it over, however it was cut loose
    let half = size_of(ent) * 0.5;
    let m = spec.mass.max(0.1);
    let mut j = impulse.clamp_length_max(m * 25.0);
    let flat = DVec3::new(j.x, 0.0, j.z);
    if flat.length() < m * 0.4 {
        let a = Rng(piece_seed(ent)).f() * std::f64::consts::TAU;
        j += flat.try_normalize().unwrap_or(DVec3::new(a.cos(), 0.0, a.sin())) * m * 0.4;
    }
    let p = if half.y > half.x.max(half.z) { DVec3::new(at.x, point.y.clamp(at.y - half.y, at.y + half.y), at.z) } else { point };
    // (a blow at the middle would only slide it)
    let p = if (p.y - at.y).abs() < half.y * 0.2 { at + DVec3::Y * half.y * 0.5 } else { p };
    e.breakables.kicks.push((id, j, p, 0));
    e.breakables.frozen = false;
    e.breakables.rest = 0.0;
    e.breakables.debris.push(Piece { id, born: now, fading: None, drop: 0.0 });
    1
}

/// Dust, sparks and splinters too small to simulate.
fn dust(e: &mut Engine, ent: &Entity, spec: &BreakSpec, at: DVec3, point: DVec3) {
    let s = size_of(ent);
    let r = (s.max_element() * 0.35).clamp(0.1, 2.5);
    let p = if s.max_element() > 3.0 { point } else { at };
    let col = spec.mat.dust;
    let n = (20.0 + 30.0 * r) as u32;
    let mut put = |name: &str, style: Value| {
        // (a cloud of its own for every piece would fill the emitters in one collapse)
        if e.particles.emitters.len() < 48 {
            let _ = e.particles.add_one(name, &style, [p.x, p.y, p.z]);
        }
    };
    match spec.mat.behaviour {
        material::Behaviour::Shatter => put("dust", json!({"burst": (n * 3).min(240), "life": [0.6, 1.6], "speed": [1.0, 4.5], "gravity": 1.0, "drag": 0.2, "size": [0.035, 0.02], "color": ["#e6f4f0e0", "#cfe4de90"], "radius": r, "bounce": 0.25, "spin": 200, "wind": 0, "turbulence": 0, "kind": "chip"})),
        material::Behaviour::Topple => put("sparks", json!({"rate": 0, "burst": 40, "duration": 0.1, "radius": 0.15})),
        material::Behaviour::Splinter => {
            put("dust", json!({"burst": n.min(90), "life": [0.7, 1.6], "speed": [0.8, 3.5], "gravity": 1.0, "drag": 0.6, "size": [0.05, 0.03], "color": [format!("{col}f0"), format!("{col}a0")], "radius": r, "bounce": 0.1, "spin": 260, "wind": 0, "turbulence": 0, "kind": "chip"}));
        }
        _ => {
            put("dust", json!({"burst": n.min(110), "life": [1.6, 3.6], "size": [0.35 + r * 0.3, 1.2 + r], "color": [format!("{col}90"), format!("{col}00")], "radius": r}));
            put("dust", json!({"burst": n.min(80), "life": [0.6, 1.3], "speed": [1.0, 4.0], "gravity": 1.0, "drag": 0.2, "size": [0.05, 0.04], "color": [format!("{col}ff"), format!("{col}d0")], "radius": r * 0.6, "bounce": 0.15}));
        }
    }
}

// ------------------------------------------------------------------ meshes and shapes for other modules

/// The mesh of a piece, a building part, or a kit thing with something missing, from its entity's `data`
/// (called by `architect::kit::from_data` for every `arch:` mesh, so scenes and unloaded cells rebuild them).
pub fn mesh_from_data(d: &Value) -> Option<Mesh> {
    let k = d.get("kit")?;
    if let Some(s) = k.get("s") {
        return serde_json::from_value::<Frag>(s.clone()).ok().map(|f| f.mesh());
    }
    if let Some(c) = k.get("c") {
        let spec: kit::KitSpec = serde_json::from_value(c.get("s")?.clone()).ok()?;
        let n = c.get("n")?.as_u64()? as usize;
        let mut m = building::cut_cached(&spec).get(n)?.unit_mesh();
        if k.get("blown").is_some() {
            building::blown_windows(&mut m);
        }
        return Some(m);
    }
    let mut plain = k.clone();
    let o = plain.as_object_mut()?;
    let cut = o.remove("cut");
    let blown = o.remove("blown").is_some();
    let mut m = kit::from_data(&json!({"kit": plain}))?;
    if blown {
        building::blown_windows(&mut m);
    }
    if let Some(list) = cut.and_then(|c| serde_json::from_value::<Vec<[f32; 4]>>(c).ok()) {
        without(&mut m, &list);
    }
    Some(m)
}

/// The kit draws a fence box by box, 24 corners each: the rails of two bays meet at a post but are not one piece.
const BOX: u32 = 24;

/// The pieces of a mesh that reach into a ball (x, y, z, radius).
fn touched(m: &Mesh, of: &[u32], b: [f32; 4]) -> HashSet<u32> {
    let c = Vec3::new(b[0], b[1], b[2]);
    m.indices
        .chunks_exact(3)
        .zip(of)
        .filter(|(t, _)| {
            let p = t.iter().map(|&i| Vec3::from(m.vertices[i as usize].pos)).sum::<Vec3>() / 3.0;
            p.distance(c) < b[3]
        })
        .map(|x| *x.1)
        .collect()
}

fn keep(m: &mut Mesh, of: &[u32], f: impl Fn(u32) -> bool) {
    m.indices = m.indices.chunks_exact(3).zip(of).filter(|(_, p)| f(**p)).flat_map(|(t, _)| t.to_vec()).collect();
}

/// Take out the pieces that reach into one of the balls, one ball after the other.
fn without(m: &mut Mesh, balls: &[[f32; 4]]) {
    let of = fracture::pieces_of(m, BOX);
    let gone: HashSet<u32> = balls.iter().flat_map(|b| touched(m, &of, *b)).collect();
    keep(m, &of, |p| !gone.contains(&p));
}

/// Keep only the pieces that reach into the ball.
fn within(m: &mut Mesh, ball: [f32; 4]) {
    let of = fracture::pieces_of(m, BOX);
    let t = touched(m, &of, ball);
    keep(m, &of, |p| t.contains(&p));
}

type Hulls = std::sync::Mutex<HashMap<String, std::sync::Arc<Vec<Vec<DVec3>>>>>;

/// Corner points (metres, in the entity's frame) of the convex hulls that make up a piece or a fallen kit thing,
/// for its collider. None: its box will do.
pub fn hulls(e: &Entity) -> Option<std::sync::Arc<Vec<Vec<DVec3>>>> {
    if !e.mesh.starts_with("arch:") || !e.dynamic {
        return None;
    }
    let k = e.data.get("kit")?;
    if let Some(s) = k.get("s") {
        // (a little smaller than drawn: pieces cut from one body fit together too well to come apart)
        return serde_json::from_value::<Frag>(s.clone()).ok().map(|f| std::sync::Arc::new(vec![f.points().into_iter().map(|p| p * 0.97).collect()]));
    }
    if k.get("c").is_some() {
        let (c, h) = slab_of(e)?;
        return Some(std::sync::Arc::new(vec![Poly::cuboid(h * 0.97).shifted(c).verts]));
    }
    k.get("x").filter(|_| k.get("p").is_none())?;
    static CACHE: std::sync::OnceLock<Hulls> = std::sync::OnceLock::new();
    let key = format!("{}{:?}", e.mesh, e.scale);
    let mut c = CACHE.get_or_init(Default::default).lock().unwrap();
    if let Some(h) = c.get(&key) {
        return Some(h.clone());
    }
    let m = kit::from_data(&e.data)?;
    let h = std::sync::Arc::new(fracture::bodies_of_mesh(&m, size_of(e), 12, u32::MAX).into_iter().map(|b| b.poly.verts).collect::<Vec<_>>());
    if c.len() > 256 {
        c.clear();
    }
    c.insert(key, h.clone());
    Some(h)
}

// ------------------------------------------------------------------ buildings

/// Cut a building's shell into parts and put them in its place. Returns their ids.
pub(crate) fn open_shell(e: &mut Engine, ent: &Entity, cause: &str) -> Vec<u32> {
    let Some(spec) = ent.data.get("kit").and_then(|k| k.get("b")).and_then(|b| serde_json::from_value::<kit::KitSpec>(b.clone()).ok()) else { return vec![] };
    let cuts = building::cut_cached(&spec);
    let (_, cy) = kit::building_box(&spec);
    let blown = ent.data["kit"].get("blown").is_some();
    // (the settlement site it stands on: the distance tiers hide its parts with the block)
    let site = ent.data.get("site").cloned();
    let at = centre(e, ent);
    let rot = ent.rotation_quat().as_dquat();
    let mut tags: Vec<String> = ent.tags.iter().filter(|t| *t != "building" && *t != "landmark").cloned().collect();
    tags.push("building_part".into());
    let mut meshes = vec![];
    let list: Vec<Entity> = cuts
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut name = building::part_mesh_name(&spec, i);
            if blown {
                name.push_str(":blown");
            }
            if !e.renderer.ent_meshes.contains_key(&name) {
                let mut m = c.unit_mesh();
                if blown {
                    building::blown_windows(&mut m);
                }
                meshes.push((name.clone(), m));
            }
            let mut tags = tags.clone();
            tags.push(c.kind.name().into());
            let mut data = json!({"part_of": ent.id, "part": c.kind.name(), "break_mat": c.mat.name, "break_hollow": c.hollow, "break_thick": c.thick, "site": site});
            if let Some(b) = c.slab {
                data["break_box"] = json!(b);
            }
            let mut kit = json!({"c": {"n": i, "s": spec}});
            if blown {
                kit["blown"] = json!(true);
            }
            data["kit"] = kit;
            Entity {
                name: format!("{}_{}_{i}", ent.name, c.kind.name()),
                mesh: name,
                position: arr3(at + rot * building::offset(c, cy)),
                rotation: ent.rotation,
                scale: c.size.to_array(),
                color: ent.color,
                tags,
                data,
                collider: ent.collider,
                body: ent.body.clone(),
                material: phys_material(c.mat.name).into(),
                mass: c.mass as f32,
                density: c.mat.density as f32,
                ..Default::default()
            }
        })
        .collect();
    e.add_generated_meshes(&meshes);
    let ids = spawn(e, list);
    remember(e, ent, "opened", cause, ids.clone());
    remove(e, &[ent.id]);
    crate::architect::lod::building_opened(e, ent.id, &ids);
    crate::architect::agent::adopt_entities(ent.id, &ids);
    // (opened before and put back by an undo: its parts are new ones)
    let key = format!("shell:{}", ent.id);
    e.breakables.groups.remove(&key);
    ensure_group(e, &key);
    let t = e.time;
    e.agent.emit(t, "building_damaged", json!({"id": ent.id, "name": ent.name, "building": ent.data.get("building"), "position": round2(at), "parts": ids.len(), "cause": cause}));
    ids
}

fn nearest_part(e: &Engine, ids: &[u32], p: DVec3) -> Option<u32> {
    let set: HashSet<u32> = ids.iter().copied().collect();
    let c = e.scripts.ctx.borrow();
    c.entities
        .iter()
        .filter(|x| set.contains(&x.id) && x.data.get("part").and_then(Value::as_str) != Some("foundation"))
        .map(|x| (x.id, block_of(x, DVec3::new(x.position[0] as f64, x.position[1] as f64, x.position[2] as f64)).nearest(p).distance(p)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|x| x.0)
}

pub(crate) fn block_of(x: &Entity, at: DVec3) -> blast::Block {
    let q = x.rotation_quat().as_dquat();
    blast::Block { id: x.id, c: at, ax: [q * DVec3::X, q * DVec3::Y, q * DVec3::Z], half: size_of(x) * 0.5 }
}

/// Build the support graph of a structure from its standing parts, and set its limits the first time.
fn ensure_group(e: &mut Engine, key: &str) {
    if e.breakables.groups.get(key).is_some_and(|g| g.graph.is_some()) {
        return;
    }
    let mut parts = vec![];
    {
        let shell = key.strip_prefix("shell:").and_then(|s| s.parse::<u64>().ok());
        let c = e.scripts.ctx.borrow();
        let mine: Vec<&Entity> = c
            .entities
            .iter()
            .filter(|x| !x.dynamic && match shell {
                Some(s) => x.data.get("part_of").and_then(Value::as_u64) == Some(s),
                None => x.tags.iter().any(|t| t == key),
            })
            .collect();
        let Some(first) = mine.first() else { return };
        let turn = DQuat::from_rotation_y(-(first.rotation[0] as f64).to_radians());
        let origin = DVec3::new(first.position[0] as f64, 0.0, first.position[2] as f64);
        for x in &mine {
            let Some(spec) = material::derive(x) else { continue };
            let Some(kind) = spec.part else { continue };
            let p = turn * (centre(e, x) - origin);
            let r = turn * x.rotation_quat().as_dquat();
            let h = size_of(x) * 0.5;
            let half = (r * DVec3::X).abs() * h.x + (r * DVec3::Y).abs() * h.y + (r * DVec3::Z).abs() * h.z;
            parts.push(support::Part { id: x.id, lo: p - half, hi: p + half, kind, grounded: kind == PartKind::Foundation, mass: spec.mass, span: spec.mat.span, strength: spec.mat.strength });
        }
    }
    let founded = parts.iter().any(|p| p.grounded);
    if !founded {
        // the ground floor stands on the ground
        let base = parts.iter().filter(|p| p.kind.bears()).map(|p| p.lo.y).fold(f64::MAX, f64::min);
        for p in &mut parts {
            p.grounded = p.kind.bears() && p.lo.y < base + 0.15;
        }
    }
    let g = support::Graph::new(parts);
    let gr = e.breakables.groups.entry(key.to_string()).or_default();
    if gr.limits.is_empty() {
        gr.limits = g.limits();
    }
    gr.index = g.parts.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
    gr.gone.clear();
    gr.graph = Some(g);
}

/// Something of a structure is gone: work out what follows.
fn disturb(e: &mut Engine, key: &str, id: u32) {
    ensure_group(e, key);
    let now = e.time;
    if let Some(g) = e.breakables.groups.get_mut(key) {
        g.gone.insert(id);
        if !g.active {
            g.active = true;
            g.next = now + STEP;
        }
    }
}

/// One step of every collapse in progress.
fn collapse(e: &mut Engine) {
    let now = e.time;
    let keys: Vec<String> = e.breakables.groups.iter().filter(|(_, g)| g.active && g.next <= now).map(|(k, _)| k.clone()).collect();
    for key in keys {
        ensure_group(e, &key);
        let Some(g) = e.breakables.groups.get_mut(&key) else { continue };
        g.next = now + STEP;
        let Some(graph) = &g.graph else {
            g.active = false;
            continue;
        };
        let gone = g.gone.clone();
        let f = support::failing(graph, &|i| gone.contains(&graph.parts[i].id), &g.limits);
        // an overloaded wall holds for a moment before it goes
        let crushed: Vec<u32> = f.crushed.iter().map(|&i| graph.parts[i].id).collect();
        g.strained.retain(|id, _| crushed.contains(id));
        let mut break_now = vec![];
        for id in &crushed {
            if now - *g.strained.entry(*id).or_insert(now) > 0.35 && break_now.len() < 2 {
                break_now.push(*id);
            }
        }
        let loose: Vec<u32> = f.loose.iter().take(RELEASE).map(|&i| graph.parts[i].id).collect();
        if loose.is_empty() && crushed.is_empty() {
            g.active = false;
            // (built afresh next time: parts may have been put back or taken away meanwhile)
            g.graph = None;
            let n = std::mem::take(&mut g.fallen);
            if n > 0 {
                e.agent.emit(now, "collapse_finished", json!({"building": key, "parts_fallen": n}));
            }
            continue;
        }
        if g.fallen == 0 && !loose.is_empty() {
            let c = f.loose.len();
            e.agent.emit(now, "collapse_started", json!({"building": key, "parts_loose": c}));
        }
        g.fallen += (loose.len() + break_now.len()) as u32;
        g.gone.extend(loose.iter().chain(&break_now));
        release(e, &loose);
        for id in break_now {
            let Some(x) = live(e, id) else { continue };
            let Some(spec) = material::derive(&x) else { continue };
            let at = centre(e, &x);
            break_entity(e, &x, &BreakSpec { on_break: OnBreak::Fragments, shell: false, ..spec }, 1.0, at, DVec3::ZERO, "collapse");
        }
    }
}

/// Let parts of a building go: they become rigid bodies where they are.
fn release(e: &mut Engine, ids: &[u32]) {
    let max = e.destroy.cfg.debris_max as usize;
    for &id in ids {
        let Some(x) = live(e, id) else {
            // in an unloaded cell: it is on the ground by the time anyone looks
            if let Some(x) = crate::world::get(e, id) {
                remember(e, &x, "broken", "collapse", vec![]);
                crate::world::remove_ids(e, &HashSet::from([id]));
            }
            continue;
        };
        let Some(spec) = material::derive(&x) else { continue };
        remember(e, &x, "fallen", "collapse", vec![]);
        let at = centre(e, &x);
        if max == 0 {
            remove(e, &[id]);
            dust(e, &x, &spec, at, at);
            continue;
        }
        {
            let mut c = e.scripts.ctx.borrow_mut();
            let Some(x) = c.entities.iter_mut().find(|x| x.id == id) else { continue };
            x.position = arr3(at);
            x.snap_to_ground = false;
            x.dynamic = true;
            x.collider = false;
            x.mass = spec.mass as f32;
            x.density = spec.mat.density as f32;
            if x.material.is_empty() {
                x.material = phys_material(spec.mat.name).into();
            }
            x.interior = String::new();
            x.light = None;
            x.emissive = 0.0;
            // walls drawn into each other at the corners would be thrown apart by the physics
            let big = if x.scale[0] > x.scale[2] { 0 } else { 2 };
            x.scale[big] = (x.scale[big] - 0.3).max(x.scale[big] * 0.85);
            x.scale[1] *= 0.985;
            x.tags.insert(0, DEBRIS_TAG.into());
        }
        e.wake_entity(id);
        let now = e.time;
        e.breakables.falling.insert(id, DVec3::ZERO);
        e.breakables.debris.push(Piece { id, born: now, fading: None, drop: 0.0 });
    }
    if !ids.is_empty() {
        e.breakables.frozen = false;
    }
}

/// Parts that came down hard break, and so does what they land on.
fn landings(e: &mut Engine) {
    if e.breakables.falling.is_empty() {
        return;
    }
    let mut hits: Vec<(u32, DVec3, DVec3, f64)> = vec![];
    {
        let c = e.scripts.ctx.borrow();
        let f = &mut e.breakables.falling;
        let mut seen = HashSet::new();
        for x in c.entities.iter().filter(|x| x.dynamic) {
            let Some(v0) = f.get_mut(&x.id) else { continue };
            seen.insert(x.id);
            let v = DVec3::new(x.velocity[0] as f64, x.velocity[1] as f64, x.velocity[2] as f64);
            let lost = v0.length_squared() - v.length_squared();
            if v0.length() > 3.5 && lost > 8.0 && hits.len() < 4 {
                let p = DVec3::new(x.position[0] as f64, x.position[1] as f64, x.position[2] as f64);
                hits.push((x.id, p, *v0, 0.5 * x.mass.max(0.1) as f64 * lost));
            }
            *v0 = v;
        }
        f.retain(|id, _| seen.contains(id));
    }
    for (id, p, v, energy) in hits {
        e.breakables.falling.remove(&id);
        // what is under it takes part of the blow
        let below: Vec<(u32, DVec3, f64)> = {
            let size = live(e, id).map(|x| size_of(&x)).unwrap_or(DVec3::ONE);
            let c = e.scripts.ctx.borrow();
            c.entities
                .iter()
                .filter(|x| x.id != id && !x.dynamic && !x.hidden && (x.position[0] as f64 - p.x).abs() < 8.0 && (x.position[2] as f64 - p.z).abs() < 8.0 && x.collider)
                .filter_map(|x| {
                    let b = block_of(x, centre(e, x));
                    let q = b.nearest(p);
                    let d = (q - p).abs();
                    (q.y <= p.y + 0.2 && d.x <= size.x.max(size.z) * 0.5 && d.z <= size.x.max(size.z) * 0.5 && d.y <= size.max_element() * 0.5 + 0.3).then_some((x.id, q, d.length()))
                })
                .collect()
        };
        let k = 0.5 / below.len().max(1) as f64;
        for (b, q, _) in below.iter().take(4) {
            strike(e, *b, energy * k, *q, v * 20.0, "collapse");
        }
        strike(e, id, energy * 0.5, p, DVec3::ZERO, "collapse");
    }
}

// ------------------------------------------------------------------ per frame

/// Which pieces have to go: past their time, and the oldest when there are too many. Pure, for the tests.
pub fn to_fade(born: &[(f64, bool)], now: f64, max: usize, seconds: f64) -> Vec<usize> {
    let over = born.len().saturating_sub(max);
    // (the list is in the order things broke)
    (0..born.len()).filter(|&i| !born[i].1 && (i < over || seconds > 0.0 && now - born[i].0 > seconds)).collect()
}

fn debris_tick(e: &mut Engine, dt: f64) {
    let now = e.time;
    e.breakables.scan -= dt;
    if e.breakables.scan <= 0.0 {
        e.breakables.scan = 2.0;
        // pieces that came back with their cell, or with a scene
        let known: HashSet<u32> = e.breakables.debris.iter().map(|p| p.id).collect();
        let found: Vec<u32> = e.scripts.ctx.borrow().entities.iter().filter(|x| x.tags.first().is_some_and(|t| t == DEBRIS_TAG) && !known.contains(&x.id)).map(|x| x.id).collect();
        e.breakables.debris.extend(found.into_iter().map(|id| Piece { id, born: now, fading: None, drop: 0.0 }));
        let here: HashSet<u32> = e.scripts.ctx.borrow().entities.iter().filter(|x| x.tags.first().is_some_and(|t| t == DEBRIS_TAG)).map(|x| x.id).collect();
        e.breakables.debris.retain(|p| here.contains(&p.id));
        if std::mem::take(&mut e.breakables.gc) {
            e.gc_generated_meshes();
        }
    }
    if e.breakables.debris.is_empty() {
        return;
    }
    let (max, secs) = (e.destroy.cfg.debris_max as usize, e.destroy.cfg.debris_seconds as f64);
    let state: Vec<(f64, bool)> = e.breakables.debris.iter().map(|p| (p.born, p.fading.is_some())).collect();
    for i in to_fade(&state, now, max, secs) {
        e.breakables.debris[i].fading = Some(now);
    }
    // far over the budget: the oldest go at once
    let hard = e.breakables.debris.len().saturating_sub(max + max / 4 + 16);
    let mut gone: Vec<u32> = e.breakables.debris.iter().take(hard).map(|p| p.id).collect();
    let fading: HashMap<u32, f64> = e.breakables.debris.iter().filter_map(|p| p.fading.map(|t| (p.id, now - t))).collect();
    if !fading.is_empty() {
        let mut c = e.scripts.ctx.borrow_mut();
        let pieces: HashMap<u32, &mut Piece> = e.breakables.debris.iter_mut().filter(|p| p.fading.is_some()).map(|p| (p.id, p)).collect();
        let mut pieces = pieces;
        for x in c.entities.iter_mut() {
            let Some(t) = fading.get(&x.id) else { continue };
            let Some(p) = pieces.get_mut(&x.id) else { continue };
            if p.drop == 0.0 {
                // it stops being a body and sinks into the ground
                p.drop = (size_of(x).max_element() * 0.6).max(0.1);
                x.dynamic = false;
                x.collider = false;
                x.velocity = [0.0; 3];
            }
            x.position[1] -= (p.drop * dt / FADE) as f32;
            if *t >= FADE {
                gone.push(x.id);
            }
        }
    }
    if !gone.is_empty() {
        let set: HashSet<u32> = gone.iter().copied().collect();
        for id in &gone {
            if let Some(r) = e.breakables.records.get_mut(id) {
                r.state = "broken".into();
            }
            e.breakables.falling.remove(id);
        }
        remove(e, &gone);
        e.breakables.debris.retain(|p| !set.contains(&p.id));
    }
    // once everything has come to rest the pieces cost nothing: they lie still until something breaks near them
    if !e.breakables.frozen {
        // (small pieces in a heap can shiver for ever: slower than a hand's width a second for a while is at rest)
        e.breakables.rest += dt;
        e.breakables.look += dt;
        if e.breakables.look > 0.5 {
            e.breakables.look = 0.0;
            let asleep = e.asleep_ids();
            let live: Vec<u32> = e.breakables.debris.iter().filter(|p| p.fading.is_none()).map(|p| p.id).collect();
            let ids: HashSet<u32> = live.iter().copied().collect();
            let moving = e.scripts.ctx.borrow().entities.iter().any(|x| ids.contains(&x.id) && x.velocity.iter().map(|v| v * v).sum::<f32>() > 0.04 && !asleep.contains(&x.id));
            if moving {
                e.breakables.rest = 0.0;
                lift(e, &ids);
            }
            if !live.is_empty() && e.breakables.rest > 4.0 {
                let set: HashSet<u32> = live.into_iter().collect();
                for x in e.scripts.ctx.borrow_mut().entities.iter_mut().filter(|x| set.contains(&x.id)) {
                    x.dynamic = false;
                    x.collider = false;
                    x.velocity = [0.0; 3];
                }
                e.breakables.frozen = true;
                e.breakables.falling.clear();
            }
        }
    }
}

/// Pieces that were squeezed through the ground (it is a skin, there is nothing under it) lie on top of it again.
fn lift(e: &mut Engine, ids: &HashSet<u32>) {
    let low: Vec<(u32, f32)> = {
        let c = e.scripts.ctx.borrow();
        c.entities
            .iter()
            .filter(|x| x.dynamic && ids.contains(&x.id))
            .filter_map(|x| {
                let g = e.ground_on(e.body_or_home(&x.body), x.position[0] as f64, x.position[2] as f64);
                let half = size_of(x).max_element() as f32 * 0.5;
                (x.position[1] + half < g - 0.5).then_some((x.id, g + size_of(x).min_element() as f32 * 0.5 + 0.02))
            })
            .collect()
    };
    if low.is_empty() {
        return;
    }
    for x in e.scripts.ctx.borrow_mut().entities.iter_mut() {
        if let Some((_, y)) = low.iter().find(|l| l.0 == x.id) {
            x.position[1] = *y;
            x.velocity = [0.0; 3];
        }
    }
}

/// Resting pieces near something that broke move again.
fn wake_near(e: &mut Engine, at: DVec3, r: f64) {
    if e.breakables.debris.is_empty() {
        return;
    }
    let set: HashSet<u32> = e.breakables.debris.iter().filter(|p| p.fading.is_none()).map(|p| p.id).collect();
    let mut any = false;
    let r = r + 12.0;
    for x in e.scripts.ctx.borrow().entities.iter().filter(|x| !x.dynamic && set.contains(&x.id)) {
        if (x.position[0] as f64 - at.x).abs() < r && (x.position[2] as f64 - at.z).abs() < r {
            any = true;
        }
    }
    if any {
        // (all of them: a pile half awake would fall through its sleeping half)
        for x in e.scripts.ctx.borrow_mut().entities.iter_mut().filter(|x| set.contains(&x.id)) {
            x.dynamic = true;
        }
        e.breakables.frozen = false;
        e.breakables.rest = 0.0;
    }
}

/// Weapons (gameplay/combat.rs) raise events: their explosions and shots reach the world here.
fn weapons(e: &mut Engine) {
    let next = e.agent.next_seq();
    let since = e.breakables.seen_seq.replace(next).unwrap_or(next);
    if since == next {
        return;
    }
    for (kind, d) in e.agent.events_from(since) {
        match kind.as_str() {
            "explosion" if d.get("weapon").is_some() => {
                let Some(p) = d.get("position").and_then(|p| serde_json::from_value::<[f64; 3]>(p.clone()).ok()) else { continue };
                // a grenade (6 m) is about 200 g, a rocket (10 m) a kilogram
                let w = (d.get("radius").and_then(Value::as_f64).unwrap_or(5.0) / 10.0).powi(3).clamp(0.01, 500.0);
                explode::start(e, DVec3::from_array(p), w, None, false);
            }
            "weapon_fired" if d.get("by").and_then(Value::as_str) == Some("player") && d.get("target").is_none_or(Value::is_null) => {
                let (energy, reach, cause) = match d.get("kind").and_then(Value::as_str).unwrap_or("") {
                    "melee" => (100.0, 2.5, "melee"),
                    "pistol" | "smg" => (500.0, 60.0, "projectile"),
                    "shotgun" => (2500.0, 40.0, "projectile"),
                    "rifle" => (1800.0, 200.0, "projectile"),
                    "sniper" => (3500.0, 400.0, "projectile"),
                    _ => continue,
                };
                if let Some((_, id, p, dir)) = aim(e, reach) {
                    hit_entity(e, id, energy, p, dir * (energy * 0.012), cause);
                }
            }
            _ => {}
        }
    }
}

pub fn tick(e: &mut Engine, dt: f32) {
    let t0 = std::time::Instant::now();
    let dt = dt as f64;
    e.breakables.frame_pieces = 0;
    weapons(e);
    explode::tick(e, dt);
    collapse(e);
    landings(e);
    debris_tick(e, dt);
    // pushes for bodies that exist by now
    if !e.breakables.kicks.is_empty() {
        for (id, j, p, tries) in std::mem::take(&mut e.breakables.kicks) {
            if !e.kick_body(id, j, p) && tries < 3 {
                e.breakables.kicks.push((id, j, p, tries + 1));
            }
        }
    }
    let ms = t0.elapsed().as_secs_f32() * 1000.0;
    e.breakables.ms = ms;
    e.breakables.ms_max = e.breakables.ms_max.max(ms);
}

// ------------------------------------------------------------------ the player's swing

/// The first solid entity in front of the player's eye within `reach` metres: (distance, id, point, direction),
/// site frame.
pub fn aim(e: &Engine, reach: f64) -> Option<(f64, u32, DVec3, DVec3)> {
    aim_below(e, reach, 0.0)
}

/// `aim` with the line of sight tipped `down` radians towards the ground.
fn aim_below(e: &Engine, reach: f64, down: f64) -> Option<(f64, u32, DVec3, DVec3)> {
    let site = e.site();
    let eye = site.to_local(e.player.eye());
    let (ex, up, ez) = site.axes_at(e.player.pos);
    let f = e.player.forward();
    let dir = DVec3::new(f.dot(ex), f.dot(up), f.dot(ez)).normalize_or(DVec3::NEG_Z);
    let dir = tip(dir, down);
    let fb = e.frame_body;
    let me = crate::ragdoll::player_key(e);
    let c = e.scripts.ctx.borrow();
    let mut best: Option<(f64, u32, DVec3, DVec3)> = None;
    for x in c.entities.iter().filter(|x| !x.hidden && x.id != me && !x.mesh.starts_with("tree:")) {
        let r = size_of(x).length() * 0.5;
        if (x.position[0] as f64 - eye.x).abs() > reach + r || (x.position[2] as f64 - eye.z).abs() > reach + r || e.body_or_home(&x.body) != fb {
            continue;
        }
        if x.tags.iter().any(|t| t == crate::character::BODY_TAG) || !x.collider && material::derive(x).is_none() {
            continue;
        }
        // a fence stands on a line round a whole field: its box says nothing about where it is
        if let Some(f) = x.data.get("kit").and_then(|k| k.get("f")) {
            let q = x.rotation_quat().as_dquat().inverse();
            let base = DVec3::new(x.position[0] as f64, x.position[1] as f64, x.position[2] as f64);
            if let Some(t) = fence_hit(f, q * (eye - base), q * dir * reach)
                && best.as_ref().is_none_or(|b| t * reach < b.0)
            {
                best = Some((t * reach, x.id, eye + dir * (t * reach), dir));
            }
            continue;
        }
        let mut b = block_of(x, centre(e, x));
        // (thin things are easy to miss with a line)
        b.half += DVec3::splat(0.05);
        if let Some(t) = b.hit(eye, eye + dir * reach)
            && t > 0.0
            && best.as_ref().is_none_or(|b| t * reach < b.0)
        {
            best = Some((t * reach, x.id, eye + dir * (t * reach), dir));
        }
    }
    best
}

/// Tip a direction `down` radians towards the ground, not past straight down.
fn tip(d: DVec3, down: f64) -> DVec3 {
    let h = DVec3::new(d.x, 0.0, d.z).normalize_or_zero();
    if down == 0.0 || h == DVec3::ZERO {
        return d;
    }
    let a = (d.y.clamp(-1.0, 1.0).asin() - down).max(-1.5);
    h * a.cos() + DVec3::Y * a.sin()
}

/// Where a line from `a` along `d` (the fence's own frame) meets a fence through posts `f.posts`: the share of `d`.
fn fence_hit(f: &Value, a: DVec3, d: DVec3) -> Option<f64> {
    /// a fence is about this tall
    const TALL: f64 = 1.5;
    let post = |p: &Value| Some(DVec3::new(p.get(0)?.as_f64()?, p.get(1)?.as_f64()?, p.get(2)?.as_f64()?));
    let posts: Vec<DVec3> = f.get("posts")?.as_array()?.iter().filter_map(post).collect();
    let cross = |a: DVec3, b: DVec3| a.x * b.z - a.z * b.x;
    posts.windows(2).filter_map(|w| {
        let s = w[1] - w[0];
        let k = cross(d, s);
        if k.abs() < 1e-9 {
            return None;
        }
        let (t, u) = (cross(w[0] - a, s) / k, cross(w[0] - a, d) / k);
        let up = a.y + d.y * t - (w[0].y + s.y * u);
        ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) && (-0.2..=TALL).contains(&up)).then_some(t)
    }).min_by(f64::total_cmp)
}

/// The player's axe on the entity in front of them. None: nothing breakable within `reach`. An axe comes down in an
/// arc, so a crate below the line of sight is struck too.
pub fn swing(e: &mut Engine, reach: f64) -> Option<String> {
    let (_, id, p, dir) = [0.0, 0.3, 0.6, 0.9].into_iter().find_map(|a| aim_below(e, reach, a))?;
    let ent = live(e, id)?;
    let spec = material::derive(&ent).filter(|s| allowed(e, s))?;
    let energy = e.destroy.cfg.swing_energy as f64;
    let what = spec.part.map(|p| p.name().to_string()).unwrap_or_else(|| ent.name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_').replace('_', " "));
    if hit_entity(e, id, energy, p, dir * 30.0, "tool") {
        return Some(format!("you break the {what} ({})", spec.mat.name));
    }
    let d = live(e, id)?.data.get("break_damage").and_then(Value::as_f64)?;
    Some(format!("{what}: {:.0}% broken", (d / threshold(e, &spec) * 100.0).min(99.0)))
}

// ------------------------------------------------------------------ restore, save, load

/// Put broken things back as they were. `inside(position)` picks them (site frame of the player's body).
pub fn restore(e: &mut Engine, all: bool, at: DVec3, radius: f64) -> usize {
    let fb = e.frame_body;
    let near = |e: &Engine, x: &Entity| all || (e.body_or_home(&x.body) == fb && ((x.position[0] as f64 - at.x).powi(2) + (x.position[2] as f64 - at.z).powi(2)).sqrt() <= radius);
    let ids: Vec<u32> = e.breakables.records.iter().filter(|(_, r)| near(e, &r.entity)).map(|(id, _)| *id).collect();
    let mut drop: HashSet<u32> = e.scripts.ctx.borrow().entities.iter().filter(|x| x.tags.first().is_some_and(|t| t == DEBRIS_TAG) && near(e, x)).map(|x| x.id).collect();
    let mut back: Vec<Entity> = vec![];
    let mut n = 0;
    let mut opened = vec![];
    let here: HashSet<u32> = e.scripts.ctx.borrow().entities.iter().map(|x| x.id).collect();
    for id in &ids {
        let Some(r) = e.breakables.records.remove(id) else { continue };
        if r.state == "broken" && here.contains(id) && !drop.contains(id) {
            // an undo has put it back already
            continue;
        }
        n += 1;
        drop.extend(&r.parts);
        if r.state == "opened" {
            e.breakables.groups.remove(&format!("shell:{id}"));
            opened.push((*id, r.parts.clone()));
        }
        back.push(r.entity);
    }
    // a part of a building that is itself put back is part of it again, not an entity of its own
    let parts: HashSet<u32> = drop.clone();
    e.breakables.records.retain(|id, _| !parts.contains(id));
    let back: Vec<Entity> = back.into_iter().filter(|x| !x.data.get("part_of").and_then(Value::as_u64).is_some_and(|s| ids.contains(&(s as u32)))).filter(|x| x.data.get("left_of").is_none()).collect();
    let keep: HashSet<u32> = back.iter().map(|x| x.id).collect();
    drop.retain(|id| !keep.contains(id));
    let gone: Vec<u32> = drop.iter().copied().collect();
    remove(e, &gone);
    crate::world::remove_ids(e, &drop);
    crate::world::remove_ids(e, &keep);
    e.breakables.debris.retain(|p| !drop.contains(&p.id) && !keep.contains(&p.id));
    for x in &back {
        e.breakables.falling.remove(&x.id);
        if let Some(g) = material::group_of(x).and_then(|g| e.breakables.groups.get_mut(&g)) {
            g.graph = None;
            g.active = false;
            g.strained.clear();
        }
    }
    // (their meshes may have been freed when they went)
    let mut meshes: Vec<(String, Mesh)> = vec![];
    for x in &back {
        if x.mesh.starts_with("arch:") && !e.renderer.ent_meshes.contains_key(&x.mesh) && !meshes.iter().any(|m| m.0 == x.mesh)
            && let Some(m) = kit::from_data(&x.data)
        {
            meshes.push((x.mesh.clone(), m));
        }
    }
    e.add_generated_meshes(&meshes);
    e.put_entities(back);
    for (id, parts) in opened {
        crate::architect::lod::building_closed(e, id, &parts);
    }
    e.breakables.gc = true;
    n
}

/// Entities taken away on purpose (a settlement cleared): nothing of them comes back with `restore`.
pub fn forget(e: &mut Engine, ids: &[u32]) {
    let gone: HashSet<u32> = ids.iter().copied().collect();
    e.breakables.records.retain(|id, _| !gone.contains(id));
    e.breakables.groups.retain(|k, _| !k.strip_prefix("shell:").and_then(|s| s.parse::<u32>().ok()).is_some_and(|s| gone.contains(&s)));
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Save {
    records: Vec<Record>,
    /// per structure: part id, reach, over, load
    limits: BTreeMap<String, Vec<(u32, f64, f64, f64)>>,
}

pub fn save(e: &Engine) -> Value {
    let b = &e.breakables;
    let r3 = |x: f64| (x * 1000.0).round() / 1000.0;
    let s = Save {
        records: b.records.values().cloned().collect(),
        limits: b.groups.iter().filter(|(k, _)| !k.starts_with("interior:")).map(|(k, g)| {
            let mut v: Vec<_> = g.limits.iter().map(|(id, l)| (*id, r3(l.reach), r3(l.over), r3(l.load))).collect();
            v.sort_by_key(|x| x.0);
            (k.clone(), v)
        }).collect(),
    };
    serde_json::to_value(s).unwrap_or(Value::Null)
}

/// Read what a scene kept (or forget everything, for a scene that has none).
pub fn load(e: &mut Engine, v: Option<&Value>) -> Result<(), String> {
    let s: Save = match v {
        Some(v) if !v.is_null() => serde_json::from_value(v.clone()).map_err(|er| format!("breakables: {er}"))?,
        _ => Save::default(),
    };
    e.breakables = Breakables { broken_total: e.breakables.broken_total, fragments_total: e.breakables.fragments_total, ..Default::default() };
    e.breakables.records = s.records.into_iter().map(|r| (r.entity.id, r)).collect();
    for (k, l) in s.limits {
        // looked at once more: the scene may have been saved in the middle of a collapse
        let g = Group { limits: l.into_iter().map(|(id, reach, over, load)| (id, Limit { reach, over, load })).collect(), active: true, ..Default::default() };
        e.breakables.groups.insert(k, g);
    }
    Ok(())
}

// ------------------------------------------------------------------ tools

fn vec3(p: &Value, k: &str) -> Result<Option<DVec3>, String> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value::<[f64; 3]>(v.clone()).ok().map(DVec3::from_array).filter(|v| v.is_finite()).map(Some).ok_or_else(|| format!("{k} must be [x, y, z]")),
    }
}

fn hit_tool(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let id = p["id"].as_u64().ok_or("id is required")? as u32;
    let ent = live(e, id).ok_or_else(|| if e.world.store.contains(id) { format!("entity {id} is unloaded (far from the camera): go nearer") } else { format!("no entity {id}") })?;
    let spec = material::derive(&ent).ok_or_else(|| format!("entity {id} ('{}') does not break: give it a material, or data.breakable (describe_destruction)", ent.name))?;
    let cause = p["cause"].as_str().unwrap_or("script").to_string();
    let c = &e.destroy.cfg;
    if !allowed(e, &spec) || !c.causes.contains(&cause) {
        return Err(format!("the '{}' destruction profile does not let '{cause}' break {} (set_destruction)", c.profile, if spec.shell || spec.part.is_some() { "buildings" } else { "objects" }));
    }
    let need = threshold(e, &spec);
    let at = vec3(p, "point")?.unwrap_or_else(|| centre(e, &ent));
    let impulse = vec3(p, "impulse")?.unwrap_or(DVec3::ZERO);
    let energy = if p["break"].as_bool().unwrap_or(false) { need * 1.5 } else { p["energy"].as_f64().unwrap_or(c.swing_energy as f64) };
    let before = e.breakables.fragments_total;
    let broke = strike(e, id, energy, at, impulse, &cause);
    let dmg = live(e, id).and_then(|x| x.data.get("break_damage").and_then(Value::as_f64)).unwrap_or(0.0);
    Ok(json!({"id": id, "broken": broke, "material": spec.mat.name, "energy_to_break": (need * 10.0).round() / 10.0, "damage": if broke { 1.0 } else { ((dmg / need) * 1000.0).round() / 1000.0 }, "fragments": e.breakables.fragments_total - before}))
}

pub fn state_json(e: &Engine) -> Value {
    let b = &e.breakables;
    let n = |s: &str| b.records.values().filter(|r| r.state == s).count();
    json!({
        "broken": n("broken"), "buildings_opened": n("opened"), "parts_fallen": n("fallen"), "windows_out": n("windows"),
        "debris": b.debris.len(), "debris_max": e.destroy.cfg.debris_max, "debris_at_rest": b.frozen,
        "collapsing": b.groups.iter().filter(|(_, g)| g.active).map(|(k, _)| k.clone()).collect::<Vec<_>>(),
        "blasts": b.blasts.len(), "broken_total": b.broken_total, "fragments_total": b.fragments_total,
        "ms": (b.ms * 1000.0).round() / 1000.0, "ms_max": (b.ms_max * 1000.0).round() / 1000.0,
    })
}

/// Broken things near a point, for `query_damage`.
pub fn query(e: &Engine, at: DVec3, radius: f64) -> Vec<Value> {
    let fb = e.frame_body;
    let near = |x: &Entity| e.body_or_home(&x.body) == fb && ((x.position[0] as f64 - at.x).powi(2) + (x.position[2] as f64 - at.z).powi(2)).sqrt() <= radius;
    let mut out: Vec<Value> = e.breakables.records.values().filter(|r| near(&r.entity)).take(500).map(|r| json!({"id": r.entity.id, "name": r.entity.name, "state": r.state, "position": r.entity.position, "cause": r.cause})).collect();
    let c = e.scripts.ctx.borrow();
    out.extend(c.entities.iter().filter(|x| near(x)).filter_map(|x| {
        let d = x.data.get("break_damage")?.as_f64()?;
        let s = material::derive(x)?;
        Some(json!({"id": x.id, "name": x.name, "state": "damaged", "position": x.position, "damage": (d / threshold(e, &s) * 1000.0).round() / 1000.0}))
    }));
    out
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{arr, boolean, int, num, string, Tool};
    const CAT: &str = "destruction";
    vec![
        Tool::new("hit_entity", CAT, "Strike an entity with some energy: a crate, window, fence, lamp post, or a part of a building. Damage adds up; when it reaches what the thing takes (its material's toughness times the section to be cut, times the profile's effort) it breaks: glass shatters, wood splinters, concrete and brick fall into chunks, metal posts shear off and topple. Striking a building opens it into walls, floors and roof, and what is left without support comes down. Obeys the destruction profile.")
            .param(int("id", "Entity id.").min(0.0).req())
            .param(num("energy", "Joules (default: one axe swing). A kick is about 150, a car at 50 km/h 100,000.").range(0.0, 1.0e12).big())
            .param(arr("point", "Where it is struck, [x, y, z] (default: its middle). Walls are breached there."))
            .param(arr("impulse", "The push the pieces take, N s [x, y, z] (default: none)."))
            .param(string("cause", "tool, melee, projectile, blast, vehicle, fire or script (default script).").choices(crate::destruction::CAUSES))
            .param(boolean("break", "Break it whatever it takes."))
            .returns("{id, broken, material, energy_to_break, damage (0-1), fragments}")
            .edits()
            .run(hit_tool),
        Tool::new("explode", CAT, "Set off an explosion. The blast wave follows Hopkinson-Cranz scaling (overpressure and impulse by distance and charge), spreads at its own speed, is weakened behind walls and hills, pushes loose things, cars and people, fells trees, breaks windows far out and walls close in. 0.2 kg is a hand grenade, 1 a rocket, 10 a car bomb's core, 100 brings down a house. Obeys the destruction profile (cause blast).")
            .param(arr("position", "Centre of the charge, [x, y, z] in the site frame.").req())
            .param(num("energy_kg_tnt", "Charge in kilograms of TNT (default 1).").range(0.0001, 1.0e6))
            .param(num("energy_j", "Or its energy in joules (4.184e6 per kg of TNT).").range(1.0, 4.184e12).big())
            .param(num("radius", "Leave out everything beyond this many metres (default: where windows stay whole, at most 600).").range(0.1, 2000.0))
            .param(boolean("effects", "Fireball, smoke, light and sound (default true)."))
            .returns("{kg_tnt, reach_m, targets, overpressure_kpa: {at_5m, at_10m, at_25m, at_50m, at_100m}, radii_m: {windows, brick_walls, lethal}}")
            .edits()
            .run(explode::tool),
        Tool::new("breakable_info", CAT, "How an entity breaks: material, the energy it takes in this game's destruction profile, how it comes apart, its mass and the damage it has. Reads data.breakable and what is worked out from its material, size, mesh, tags and name.")
            .param(int("id", "Entity id.").min(0.0).req())
            .returns("{id, breakable, material, how, energy_to_break, energy_real, mass, damage, part?, building?}")
            .read_only()
            .run(|e, p| {
                let id = p["id"].as_u64().ok_or("id is required")? as u32;
                let ent = live(e, id).or_else(|| crate::world::get(e, id)).ok_or_else(|| format!("no entity {id}"))?;
                if let Some(b) = ent.data.get("breakable") {
                    material::check(b)?;
                }
                let Some(s) = material::derive(&ent) else {
                    return Ok(json!({"id": id, "breakable": false, "why": "no known material, or a kind of thing that does not break; set material or data.breakable"}));
                };
                let need = threshold(e, &s);
                Ok(json!({
                    "id": id, "breakable": allowed(e, &s), "material": s.mat.name, "how": if s.shell { "opens into parts" } else { match s.on_break { OnBreak::Topple => "topple", OnBreak::Vanish => "vanish", OnBreak::Lifecycle => "lifecycle", _ => s.mat.behaviour.name() } },
                    "energy_to_break": need, "energy_real": s.energy, "mass": s.mass, "damage": ent.data.get("break_damage").and_then(Value::as_f64).unwrap_or(0.0) / need,
                    "part": s.part.map(|p| p.name()), "building": material::group_of(&ent).filter(|_| s.part.is_some()),
                }))
            }),
    ]
}

/// Script and console requests (`hit_entity`, `explode`).
pub fn request(e: &mut Engine, what: &str, p: &Value) -> Result<(), String> {
    match what {
        "hit" => hit_tool(e, p).map(|_| ()),
        "explode" => explode::tool(e, p).map(|_| ()),
        _ => Err(format!("unknown request '{what}'")),
    }
}

pub fn console(e: &mut Engine, cmd: &str, args: &[&str]) -> Result<String, String> {
    match cmd {
        "explode" => {
            let kg = match args.first() {
                Some(a) => a.parse::<f64>().map_err(|_| "explode [kg of TNT] [metres ahead]")?,
                None => 1.0,
            };
            let ahead = args.get(1).and_then(|a| a.parse::<f64>().ok()).unwrap_or(15.0).clamp(0.0, 1000.0);
            let site = e.site();
            let eye = site.to_local(e.player.eye());
            let p = match aim(e, ahead) {
                Some((d, _, p, dir)) if args.len() < 2 => p - dir * d.min(0.3),
                _ => {
                    let l = site.to_local(e.player.eye() + e.player.forward() * ahead);
                    DVec3::new(l.x, (e.ground(l.x as f32, l.z as f32) as f64 + 0.5).max(eye.y.min(l.y)), l.z)
                }
            };
            let r = explode::tool(e, &json!({"position": [p.x, p.y, p.z], "energy_kg_tnt": kg.clamp(0.0001, 1.0e6)}))?;
            Ok(format!("{kg} kg of TNT: windows break to {} m, {} things in reach", r["radii_m"]["windows"], r["targets"]))
        }
        "smash" => {
            let (_, id, p, dir) = aim(e, 50.0).ok_or("nothing in front of you")?;
            let r = hit_tool(e, &json!({"id": id, "break": true, "point": [p.x, p.y, p.z], "impulse": [dir.x * 100.0, dir.y * 100.0, dir.z * 100.0]}))?;
            Ok(format!("broke {} into {} pieces", r["material"].as_str().unwrap_or("it"), r["fragments"]))
        }
        _ => Err(format!("unknown command '{cmd}'")),
    }
}
