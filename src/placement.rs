//! Physically correct placement: entity bounds, placement rules and resting poses.
//!
//! Every entity gets a world-space box (an OBB from its primitive or mesh bounds, its rotation and scale).
//! A rule table (`rules/placement.json`, compiled in; the same file in the working directory overrides it,
//! and `placement_rules {set}` adds rules at run time) says how each kind of object must rest: on a floor,
//! on a horizontal surface, against a wall, under a ceiling, in the terrain or a pavement, or on wheels, with
//! clearances in front (vending machines, chairs) and limits on tilt and sinking. Rules are chosen by
//! `data.placement`, a `placement:<rule>` tag, or keywords in the name, mesh file name and tags.
//!
//! The geometry works against a [`Ground`] (terrain height, normal and water) and a [`Scene`] of entity boxes
//! in a spatial hash grid, so it runs without the engine in unit tests; [`EngineGround`] adapts the engine.
//! `validate.rs` builds the world validator on the same scene.
//!
//! Conventions: an object's front is its local -Z (yaw 0 faces north, -Z), up is local +Y.

use crate::engine::Engine;
use crate::scene::Entity;
use glam::{EulerRot, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

// ------------------------------------------------------------------ geometry

/// A mesh's bounds in its own (unscaled) frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalBox {
    pub min: Vec3,
    pub max: Vec3,
}

impl LocalBox {
    pub const UNIT: LocalBox = LocalBox { min: Vec3::splat(-0.5), max: Vec3::splat(0.5) };

    pub fn of_points(pts: impl Iterator<Item = Vec3>) -> Option<LocalBox> {
        let mut b: Option<LocalBox> = None;
        for p in pts.filter(|p| p.is_finite()) {
            b = Some(match b {
                None => LocalBox { min: p, max: p },
                Some(b) => LocalBox { min: b.min.min(p), max: b.max.max(p) },
            });
        }
        b
    }
}

/// An oriented box: centre, three unit axes (the entity's local X, Y, Z) and half sizes along them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obb {
    pub c: Vec3,
    pub axes: [Vec3; 3],
    pub half: Vec3,
}

impl Obb {
    /// The box of a mesh with bounds `lb`, drawn at `pos` with rotation `rot` and scale `scale`.
    pub fn new(pos: Vec3, rot: Quat, scale: Vec3, lb: LocalBox) -> Obb {
        let lc = (lb.min + lb.max) * 0.5 * scale;
        let half = ((lb.max - lb.min) * 0.5 * scale).abs().max(Vec3::splat(0.0005));
        Obb { c: pos + rot * lc, axes: [rot * Vec3::X, rot * Vec3::Y, rot * Vec3::Z], half }
    }

    #[cfg(test)]
    pub fn axis_aligned(c: Vec3, half: Vec3) -> Obb {
        Obb { c, axes: [Vec3::X, Vec3::Y, Vec3::Z], half }
    }

    /// Half of the box's extent along unit direction `d` (its support radius).
    pub fn radius(&self, d: Vec3) -> f32 {
        (0..3).map(|i| self.axes[i].dot(d).abs() * self.half[i]).sum()
    }

    pub fn aabb(&self) -> (Vec3, Vec3) {
        let e = Vec3::new(self.radius(Vec3::X), self.radius(Vec3::Y), self.radius(Vec3::Z));
        (self.c - e, self.c + e)
    }

    pub fn to_local(self, p: Vec3) -> Vec3 {
        let d = p - self.c;
        Vec3::new(d.dot(self.axes[0]), d.dot(self.axes[1]), d.dot(self.axes[2]))
    }

    pub fn to_world(self, l: Vec3) -> Vec3 {
        self.c + self.axes[0] * l.x + self.axes[1] * l.y + self.axes[2] * l.z
    }

    /// Horizontal containment: is (x, z) inside the box's outline seen from above?
    pub fn covers_xz(&self, x: f32, z: f32) -> bool {
        let (lo, hi) = self.aabb();
        if x < lo.x || x > hi.x || z < lo.z || z > hi.z {
            return false;
        }
        // a vertical line through (x, z) meets the box
        self.ray(Vec3::new(x, hi.y + 1.0, z), -Vec3::Y).is_some()
    }

    pub fn volume(&self) -> f32 {
        8.0 * self.half.x * self.half.y * self.half.z
    }

    pub fn corners(&self) -> [Vec3; 8] {
        let mut out = [Vec3::ZERO; 8];
        for (i, o) in out.iter_mut().enumerate() {
            let s = Vec3::new(if i & 1 == 0 { -1.0 } else { 1.0 }, if i & 2 == 0 { -1.0 } else { 1.0 }, if i & 4 == 0 { -1.0 } else { 1.0 });
            *o = self.to_world(s * self.half);
        }
        out
    }

    /// First hit of the ray `o + t d` (d unit) with the box: (t, outward normal). A ray that starts inside
    /// returns t = 0 and a zero normal.
    pub fn ray(&self, o: Vec3, d: Vec3) -> Option<(f32, Vec3)> {
        let lo = self.to_local(o);
        let ld = Vec3::new(d.dot(self.axes[0]), d.dot(self.axes[1]), d.dot(self.axes[2]));
        let (mut tmin, mut tmax) = (f32::NEG_INFINITY, f32::INFINITY);
        let (mut ni, mut ns) = (1usize, 1.0f32);
        for i in 0..3 {
            let (p, v, h) = (lo[i], ld[i], self.half[i]);
            if v.abs() < 1e-9 {
                if p.abs() > h {
                    return None;
                }
                continue;
            }
            let (mut t1, mut t2, mut s) = ((-h - p) / v, (h - p) / v, -1.0);
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
                s = 1.0;
            }
            if t1 > tmin {
                tmin = t1;
                ni = i;
                ns = s;
            }
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
        if tmax < 0.0 {
            return None;
        }
        if tmin < 0.0 {
            return Some((0.0, Vec3::ZERO));
        }
        Some((tmin, self.axes[ni] * ns))
    }

    /// Separating-axis test. Overlapping boxes give (penetration depth, axis pointing from self to other).
    pub fn overlap(&self, o: &Obb) -> Option<(f32, Vec3)> {
        let d = o.c - self.c;
        let mut best = (f32::MAX, Vec3::Y);
        let mut test = |a: Vec3| -> bool {
            let l = a.length();
            if l < 1e-5 {
                return true;
            }
            let a = a / l;
            let dist = d.dot(a);
            let ov = self.radius(a) + o.radius(a) - dist.abs();
            if ov <= 0.0 {
                return false;
            }
            if ov < best.0 {
                best = (ov, if dist < 0.0 { -a } else { a });
            }
            true
        };
        for i in 0..3 {
            if !test(self.axes[i]) || !test(o.axes[i]) {
                return None;
            }
        }
        for i in 0..3 {
            for j in 0..3 {
                if !test(self.axes[i].cross(o.axes[j])) {
                    return None;
                }
            }
        }
        Some(best)
    }

    /// The axis index and sign (+1 or -1) of the face that points most nearly along `dir`.
    pub fn face_toward(&self, dir: Vec3) -> (usize, f32) {
        let mut best = (0, 1.0, -1.0);
        for i in 0..3 {
            let d = self.axes[i].dot(dir);
            if d.abs() > best.2 {
                best = (i, d.signum(), d.abs());
            }
        }
        (best.0, best.1)
    }

    /// Sample points on the bottom face (the face pointing down): centre, corners and edge midpoints,
    /// pulled in by `inset` (1 = the corners themselves, 0 = only the centre).
    pub fn bottom_samples(&self, inset: f32) -> Vec<Vec3> {
        let (k, s) = self.face_toward(-Vec3::Y);
        let fc = self.c + self.axes[k] * s * self.half[k];
        if inset <= 0.0 {
            return vec![fc];
        }
        let (u, v) = ((k + 1) % 3, (k + 2) % 3);
        let (hu, hv) = (self.axes[u] * self.half[u] * inset, self.axes[v] * self.half[v] * inset);
        let mut out = vec![fc];
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)] {
            out.push(fc + hu * a + hv * b);
        }
        out
    }

    /// The object's front direction (local -Z) flattened to the horizontal.
    pub fn front(&self) -> Vec3 {
        let f = -self.axes[2];
        let h = Vec3::new(f.x, 0.0, f.z);
        if h.length() < 1e-3 { Vec3::NEG_Z } else { h.normalize() }
    }
}

/// Rotation from engine euler degrees [yaw, pitch, roll] (YXZ, like `Entity::rotation_quat`).
pub fn quat_from_euler(r: [f32; 3]) -> Quat {
    Quat::from_euler(EulerRot::YXZ, r[0].to_radians(), r[1].to_radians(), r[2].to_radians())
}

pub fn euler_from_quat(q: Quat) -> [f32; 3] {
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    [y.to_degrees(), x.to_degrees(), z.to_degrees()]
}

/// Compass yaw (degrees) whose front (-Z) points along horizontal direction `d`.
pub fn yaw_facing(d: Vec3) -> f32 {
    (-d.x).atan2(-d.z).to_degrees()
}

pub fn r2(x: f32) -> f64 {
    ((x as f64) * 100.0).round() / 100.0
}

pub fn r3v(v: Vec3) -> [f64; 3] {
    [((v.x as f64) * 1000.0).round() / 1000.0, ((v.y as f64) * 1000.0).round() / 1000.0, ((v.z as f64) * 1000.0).round() / 1000.0]
}

// ------------------------------------------------------------------ ground

/// What the placement code needs to know about the land.
pub trait Ground {
    fn height(&self, x: f32, z: f32) -> f32;
    fn normal(&self, x: f32, z: f32) -> Vec3 {
        let e = 0.5;
        let dx = self.height(x + e, z) - self.height(x - e, z);
        let dz = self.height(x, z + e) - self.height(x, z - e);
        Vec3::new(-dx, 2.0 * e, -dz).normalize()
    }
    /// Water surface height at (x, z); far below everything where there is none.
    fn water(&self, _x: f32, _z: f32) -> f32 {
        -1.0e9
    }
}

/// The engine's terrain on the body the player is on.
pub struct EngineGround<'a>(pub &'a Engine);

impl Ground for EngineGround<'_> {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.0.ground(x, z)
    }
    fn normal(&self, x: f32, z: f32) -> Vec3 {
        self.0.local_normal(x, z, 0.5)
    }
    fn water(&self, x: f32, z: f32) -> f32 {
        self.0.water_level_at(x, z)
    }
}

pub fn slope_deg(n: Vec3) -> f32 {
    n.y.clamp(-1.0, 1.0).acos().to_degrees()
}

// ------------------------------------------------------------------ rules

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Clearance {
    /// Free space in front (local -Z), metres.
    pub front: f32,
    /// Room to sit in front of a seat, metres (checked like `front`).
    pub seat: f32,
    /// Free space all around, metres.
    pub around: f32,
    /// Free space above, metres.
    pub above: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Rule {
    pub name: String,
    pub about: String,
    pub keywords: Vec<String>,
    /// floor, horizontal_surface, wall, ceiling, terrain, pavement, wheels, any. Empty: may float.
    pub support: Vec<String>,
    /// Kept upright (no pitch or roll) when placed.
    pub upright: bool,
    /// Tilted to the support's normal when placed.
    pub align_to_normal: bool,
    /// Steepest tilt of the object (or of the support under an upright object), degrees.
    pub max_tilt_deg: f32,
    /// Largest gap to the support that still counts as touching, metres.
    pub gap_tolerance: f32,
    /// How deep it may sit in its support (bedded, footed, anchored), metres.
    pub max_sink: f32,
    pub clearance: Clearance,
    /// Needs a foundation: no gap under any part of the footprint.
    pub foundation: bool,
    /// Has an entrance that must be reachable.
    pub door: bool,
    /// Overlap with other objects is expected (draped roads, doors set in walls, markers).
    pub allow_overlap: bool,
    /// A light that must be attached to something.
    pub light: bool,
    /// What its top offers to others: "" (an ordinary surface), "floor" or "pavement".
    pub provides: String,
}

impl Default for Rule {
    fn default() -> Self {
        Rule { name: "generic".into(), about: String::new(), keywords: vec![], support: vec!["any".into()], upright: false, align_to_normal: false, max_tilt_deg: 90.0, gap_tolerance: 0.05, max_sink: 0.1, clearance: Clearance::default(), foundation: false, door: false, allow_overlap: false, light: false, provides: String::new() }
    }
}

pub const SUPPORT_KINDS: &[&str] = &["floor", "horizontal_surface", "wall", "ceiling", "terrain", "pavement", "wheels", "any"];

impl Rule {
    pub fn wants(&self, k: &str) -> bool {
        self.support.iter().any(|s| s == k)
    }
    pub fn wheels(&self) -> bool {
        self.wants("wheels")
    }
    /// Rests on something below it (as opposed to hanging, wall-mounted or free).
    pub fn below(&self) -> bool {
        self.support.iter().any(|s| matches!(s.as_str(), "floor" | "horizontal_surface" | "terrain" | "pavement" | "wheels" | "any"))
    }
    pub fn front_clearance(&self) -> f32 {
        self.clearance.front.max(self.clearance.seat)
    }
    pub fn check(&self) -> Result<(), String> {
        if self.name.is_empty() || !self.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("rule name '{}' must be letters, digits and _", self.name));
        }
        for s in &self.support {
            if !SUPPORT_KINDS.contains(&s.as_str()) {
                return Err(format!("rule '{}': unknown support kind '{s}' (one of {})", self.name, SUPPORT_KINDS.join(", ")));
            }
        }
        if !matches!(self.provides.as_str(), "" | "floor" | "pavement") {
            return Err(format!("rule '{}': provides must be \"\", \"floor\" or \"pavement\"", self.name));
        }
        Ok(())
    }
}

const BUILTIN_RULES: &str = include_str!("../rules/placement.json");

#[derive(Clone, Debug)]
pub struct RuleSet {
    pub rules: Vec<Rule>,
}

#[derive(Deserialize)]
struct RuleFile {
    rules: Vec<Rule>,
}

fn norm_words(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push(' ');
    for c in s.chars() {
        out.push(if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' });
    }
    out.push(' ');
    out
}

impl RuleSet {
    pub fn parse(text: &str) -> Result<RuleSet, String> {
        let f: RuleFile = serde_json::from_str(text).map_err(|e| format!("placement rules: {e}"))?;
        let mut rs = RuleSet { rules: vec![] };
        rs.merge(f.rules)?;
        Ok(rs)
    }

    pub fn builtin() -> RuleSet {
        RuleSet::parse(BUILTIN_RULES).expect("rules/placement.json is valid")
    }

    /// Add rules, replacing those with the same name; new rules go before `generic` (the fallback).
    pub fn merge(&mut self, rules: Vec<Rule>) -> Result<Vec<String>, String> {
        let mut names = vec![];
        for r in rules {
            r.check()?;
            names.push(r.name.clone());
            if let Some(old) = self.rules.iter_mut().find(|x| x.name == r.name) {
                *old = r;
            } else {
                let at = self.rules.iter().position(|x| x.name == "generic").unwrap_or(self.rules.len());
                self.rules.insert(at, r);
            }
        }
        if !self.rules.iter().any(|r| r.name == "generic") {
            self.rules.push(Rule::default());
        }
        Ok(names)
    }

    pub fn index(&self, name: &str) -> Option<usize> {
        self.rules.iter().position(|r| r.name == name)
    }

    pub fn generic(&self) -> usize {
        self.index("generic").unwrap_or(self.rules.len() - 1)
    }

    /// The rule for an entity: data.placement (a rule name or {rule}), a placement:<rule> tag or a tag equal
    /// to a rule name, else the first rule with a keyword in the name, mesh file name or tags.
    pub fn choose(&self, ent: &Entity) -> usize {
        let p = &ent.data["placement"];
        let named = p.as_str().or_else(|| p["rule"].as_str());
        if let Some(i) = named.and_then(|n| self.index(n)) {
            return i;
        }
        for t in &ent.tags {
            if let Some(i) = t.strip_prefix("placement:").and_then(|n| self.index(n)) {
                return i;
            }
        }
        let stem = ent.mesh.rsplit(['/', '\\']).next().unwrap_or("");
        let stem = stem.rsplit_once('.').filter(|(_, ext)| matches!(ext.to_ascii_lowercase().as_str(), "glb" | "gltf")).map(|(s, _)| s).unwrap_or(stem);
        let stem = if ent.mesh.starts_with("arch:") { "" } else { stem };
        let hay = norm_words(&format!("{} {} {}", ent.name, stem, ent.tags.join(" ")));
        for (i, r) in self.rules.iter().enumerate() {
            for k in &r.keywords {
                let k = norm_words(k);
                let k = k.trim();
                if k.is_empty() {
                    continue;
                }
                if hay.contains(&format!(" {k} ")) || hay.contains(&format!(" {k}s ")) || hay.contains(&format!(" {k}es ")) {
                    return i;
                }
            }
        }
        self.generic()
    }
}

fn rules_cell() -> &'static Mutex<RuleSet> {
    static R: OnceLock<Mutex<RuleSet>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(load_rules().0))
}

/// The built-in rules with `rules/placement.json` from the working directory merged over them.
fn load_rules() -> (RuleSet, Option<String>) {
    let mut rs = RuleSet::builtin();
    let mut note = None;
    if let Ok(text) = std::fs::read_to_string("rules/placement.json") {
        match serde_json::from_str::<RuleFile>(&text).map_err(|e| e.to_string()).and_then(|f| rs.merge(f.rules)) {
            Ok(_) => {}
            Err(e) => note = Some(format!("rules/placement.json ignored: {e}")),
        }
    }
    (rs, note)
}

pub fn rules() -> RuleSet {
    rules_cell().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

// ------------------------------------------------------------------ entity bounds

fn bounds_cache() -> &'static Mutex<HashMap<String, LocalBox>> {
    static C: OnceLock<Mutex<HashMap<String, LocalBox>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A model file changed: measure it again.
pub fn forget_bounds(mesh: &str) {
    bounds_cache().lock().unwrap_or_else(|e| e.into_inner()).retain(|k, _| k != mesh && !k.strip_prefix(mesh).is_some_and(|r| r.starts_with('#')));
}

pub fn mesh_box(m: &crate::treegen::Mesh) -> Option<LocalBox> {
    LocalBox::of_points(m.vertices.iter().map(|v| Vec3::from(v.pos)))
}

/// Bounds of a primitive in its own frame (primitives are 1 m across and centred).
pub fn primitive_box(mesh: &str) -> Option<LocalBox> {
    match mesh {
        "cube" | "sphere" | "cylinder" | "cone" | "capsule" => Some(LocalBox::UNIT),
        "plane" => Some(LocalBox { min: Vec3::new(-0.5, -0.005, -0.5), max: Vec3::new(0.5, 0.005, 0.5) }),
        _ => None,
    }
}

/// Mesh-space bounds of an entity's mesh: primitives, uploaded meshes (glTF, trees, the building kit) read
/// from the renderer's copy, else regenerated (kit) or loaded (glTF) once. Unknown meshes count as a 1 m cube.
pub fn local_box(e: &Engine, ent: &Entity) -> LocalBox {
    if let Some(b) = primitive_box(&ent.mesh) {
        return b;
    }
    if let Some(b) = bounds_cache().lock().unwrap_or_else(|e| e.into_inner()).get(&ent.mesh) {
        return *b;
    }
    let found = if let Some((verts, idx)) = e.renderer.entity_mesh_data(&ent.mesh) {
        LocalBox::of_points(idx.iter().filter_map(|i| verts.get(*i as usize)).map(|v| Vec3::from(v.pos)))
    } else if let Some(sp) = ent.mesh.strip_prefix("tree:") {
        e.archetypes.iter().find(|a| a.species.name == sp).and_then(|a| a.lods.first()).and_then(mesh_box)
    } else if ent.mesh.starts_with("arch:") {
        crate::architect::kit::from_data(&ent.data).as_ref().and_then(mesh_box)
    } else if crate::agent::check_path(&ent.mesh, None).is_ok() {
        crate::scene::load_gltf(&ent.mesh).ok().as_ref().and_then(mesh_box)
    } else {
        None
    };
    let b = found.unwrap_or(LocalBox::UNIT);
    bounds_cache().lock().unwrap_or_else(|e| e.into_inner()).insert(ent.mesh.clone(), b);
    b
}

/// Parent entity id (0 = none). Scene editing adds `Entity::parent`; until then `data.placement.parent`.
pub fn parent_of(ent: &Entity) -> u32 {
    if ent.parent != 0 {
        return ent.parent;
    }
    ent.data.pointer("/placement/parent").and_then(|v| v.as_u64()).unwrap_or(0) as u32
}

// ------------------------------------------------------------------ the scene

/// One entity as the placement code sees it.
#[derive(Clone, Debug)]
pub struct Item {
    pub id: u32,
    pub name: String,
    pub mesh: String,
    /// The entity's position as stored (with snap_to_ground resolved to an absolute height).
    pub pos: Vec3,
    pub rot: Quat,
    pub scale: Vec3,
    pub lb: LocalBox,
    pub obb: Obb,
    /// Box used for intersection tests (a tree's trunk, not its crown).
    pub solid: Obb,
    pub rule: usize,
    pub collider: bool,
    pub dynamic: bool,
    pub light: bool,
    pub parent: u32,
    /// architect settlement tag, if any
    pub group: String,
    pub provides: String,
    pub allow_overlap: bool,
    /// Not validated at all (data.placement.ignore).
    pub ignore: bool,
    pub underwater_ok: bool,
    /// Extra hanging distance for ceiling rules (data.placement.cord_length).
    pub cord: f32,
    pub tags: Vec<String>,
    /// Shape inset for bottom samples: 0.95 box, 0.7 round, 0 sphere.
    pub inset: f32,
    pub finite: bool,
    pub data: Value,
}

pub fn shape_inset(mesh: &str) -> f32 {
    match mesh {
        "sphere" => 0.0,
        "cylinder" | "cone" | "capsule" => 0.7,
        m if m.starts_with("tree:") => 0.0,
        _ => 0.95,
    }
}

impl Item {
    pub fn from_entity(ent: &Entity, ground: &dyn Ground, lb: LocalBox, rs: &RuleSet) -> Item {
        let finite = ent.position.iter().chain(ent.rotation.iter()).chain(ent.scale.iter()).all(|x| x.is_finite()) && ent.scale.iter().all(|s| s.abs() > 1e-6);
        let mut pos = Vec3::from(ent.position);
        if !pos.is_finite() {
            pos = Vec3::ZERO;
        }
        if ent.snap_to_ground {
            pos.y += ground.height(pos.x, pos.z);
        }
        let rot = if finite { quat_from_euler(ent.rotation) } else { Quat::IDENTITY };
        let tree = ent.mesh.starts_with("tree:");
        let mut scale = if tree { Vec3::splat(ent.scale[1]) } else { Vec3::from(ent.scale) };
        if !scale.is_finite() || scale.abs().min_element() < 1e-6 {
            scale = Vec3::ONE;
        }
        let obb = Obb::new(pos, rot, scale, lb);
        let solid = if tree {
            let h = obb.half.y;
            Obb { half: Vec3::new((0.04 * h).clamp(0.1, 0.6), h, (0.04 * h).clamp(0.1, 0.6)), ..obb }
        } else {
            obb
        };
        let rule = rs.choose(ent);
        let r = &rs.rules[rule];
        let p = &ent.data["placement"];
        let pb = |k: &str| p.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
        let group = if ent.tags.iter().any(|t| t == "architect") { ent.tags.iter().find(|t| t.starts_with("settlement:")).cloned().unwrap_or_default() } else { String::new() };
        Item {
            id: ent.id,
            name: ent.name.clone(),
            mesh: ent.mesh.clone(),
            pos,
            rot,
            scale,
            lb,
            obb,
            solid,
            rule,
            collider: ent.collider,
            dynamic: ent.dynamic,
            light: ent.light.is_some(),
            parent: parent_of(ent),
            group,
            provides: r.provides.clone(),
            allow_overlap: r.allow_overlap || pb("allow_overlap"),
            ignore: pb("ignore") || ent.tags.iter().any(|t| t == "no_validate"),
            underwater_ok: pb("underwater"),
            cord: p.get("cord_length").and_then(|v| v.as_f64()).unwrap_or(0.0).max(0.0) as f32,
            tags: ent.tags.clone(),
            inset: shape_inset(&ent.mesh),
            finite,
            data: ent.data.clone(),
        }
    }

    pub fn label(&self) -> String {
        if self.name.is_empty() { format!("entity {}", self.id) } else { format!("{} ({})", self.name, self.id) }
    }

    /// Entity position that puts the box centre at `c` with rotation `rot`.
    pub fn pos_for_centre(&self, c: Vec3, rot: Quat) -> Vec3 {
        c - rot * ((self.lb.min + self.lb.max) * 0.5 * self.scale)
    }

    pub fn obb_at(&self, c: Vec3, rot: Quat) -> Obb {
        Obb::new(self.pos_for_centre(c, rot), rot, self.scale, self.lb)
    }

    pub fn top_area(&self) -> f32 {
        let (lo, hi) = self.obb.aabb();
        (hi.x - lo.x) * (hi.z - lo.z)
    }
}

/// What a ray hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Terrain,
    Item(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub t: f32,
    pub point: Vec3,
    pub normal: Vec3,
    pub what: What,
}

const CELL: f32 = 8.0;
const BIG_CELLS: i64 = 1024;

pub struct Scene<'g> {
    pub ground: &'g dyn Ground,
    pub rules: RuleSet,
    pub items: Vec<Item>,
    index: HashMap<u32, usize>,
    grid: HashMap<(i32, i32), Vec<usize>>,
    big: Vec<usize>,
}

fn cell_range(lo: Vec3, hi: Vec3) -> (i32, i32, i32, i32) {
    let c = |v: f32| (v / CELL).floor().clamp(-1.0e6, 1.0e6) as i32;
    (c(lo.x), c(lo.z), c(hi.x), c(hi.z))
}

impl<'g> Scene<'g> {
    pub fn new(ground: &'g dyn Ground, rules: RuleSet, items: Vec<Item>) -> Scene<'g> {
        let mut s = Scene { ground, rules, items: vec![], index: HashMap::new(), grid: HashMap::new(), big: vec![] };
        for it in items {
            s.push(it);
        }
        s
    }

    /// Scene from entities, using `bounds` for mesh boxes (the engine uses `engine_scene`).
    #[cfg(test)]
    pub fn from_entities(ground: &'g dyn Ground, rules: RuleSet, ents: &[Entity], bounds: &dyn Fn(&Entity) -> LocalBox) -> Scene<'g> {
        let items: Vec<Item> = ents.iter().map(|e| Item::from_entity(e, ground, bounds(e), &rules)).collect();
        Scene::new(ground, rules, items)
    }

    pub fn push(&mut self, it: Item) -> usize {
        let i = self.items.len();
        self.index.insert(it.id, i);
        self.items.push(it);
        self.insert_grid(i);
        i
    }

    fn insert_grid(&mut self, i: usize) {
        let (lo, hi) = self.items[i].obb.aabb();
        let (x0, z0, x1, z1) = cell_range(lo, hi);
        if (x1 as i64 - x0 as i64 + 1) * (z1 as i64 - z0 as i64 + 1) > BIG_CELLS {
            self.big.push(i);
            return;
        }
        for x in x0..=x1 {
            for z in z0..=z1 {
                self.grid.entry((x, z)).or_default().push(i);
            }
        }
    }

    fn remove_grid(&mut self, i: usize) {
        self.big.retain(|&j| j != i);
        let (lo, hi) = self.items[i].obb.aabb();
        let (x0, z0, x1, z1) = cell_range(lo, hi);
        if (x1 as i64 - x0 as i64 + 1) * (z1 as i64 - z0 as i64 + 1) > BIG_CELLS {
            return;
        }
        for x in x0..=x1 {
            for z in z0..=z1 {
                if let Some(v) = self.grid.get_mut(&(x, z)) {
                    v.retain(|&j| j != i);
                }
            }
        }
    }

    /// Move an item to a new pose (keeps the grid in step).
    pub fn set_pose(&mut self, i: usize, pos: Vec3, rot: Quat) {
        self.remove_grid(i);
        let it = &mut self.items[i];
        it.pos = pos;
        it.rot = rot;
        let o = Obb::new(pos, rot, it.scale, it.lb);
        it.solid = if it.mesh.starts_with("tree:") { Obb { c: o.c, axes: o.axes, half: it.solid.half } } else { o };
        it.obb = o;
        self.insert_grid(i);
    }

    pub fn find(&self, id: u32) -> Option<usize> {
        self.index.get(&id).copied()
    }

    pub fn rule(&self, i: usize) -> &Rule {
        &self.rules.rules[self.items[i].rule]
    }

    /// Items whose boxes may touch the box lo..hi.
    pub fn query(&self, lo: Vec3, hi: Vec3) -> Vec<usize> {
        let (x0, z0, x1, z1) = cell_range(lo, hi);
        let mut out: Vec<usize> = self.big.clone();
        if (x1 as i64 - x0 as i64 + 1) * (z1 as i64 - z0 as i64 + 1) > BIG_CELLS * 16 {
            out.extend(0..self.items.len());
        } else {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if let Some(v) = self.grid.get(&(x, z)) {
                        out.extend_from_slice(v);
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out.retain(|&i| {
            let (a, b) = self.items[i].obb.aabb();
            a.x <= hi.x && b.x >= lo.x && a.y <= hi.y && b.y >= lo.y && a.z <= hi.z && b.z >= lo.z
        });
        out
    }

    /// Where a ray meets the terrain (marching, then bisection).
    pub fn terrain_ray(&self, o: Vec3, d: Vec3, tmax: f32) -> Option<Hit> {
        let g = self.ground;
        let above = |p: Vec3| p.y - g.height(p.x, p.z);
        if above(o) < 0.0 {
            return Some(Hit { t: 0.0, point: o, normal: g.normal(o.x, o.z), what: What::Terrain });
        }
        if d.y < -0.999 {
            let t = above(o) / -d.y;
            if t > tmax {
                return None;
            }
            let p = o + d * t;
            return Some(Hit { t, point: Vec3::new(p.x, g.height(p.x, p.z), p.z), normal: g.normal(p.x, p.z), what: What::Terrain });
        }
        let step = (tmax / 256.0).clamp(0.1, 2.0);
        let (mut t0, mut t) = (0.0f32, 0.0f32);
        while t < tmax {
            t = (t + step).min(tmax);
            if above(o + d * t) < 0.0 {
                let (mut a, mut b) = (t0, t);
                for _ in 0..16 {
                    let m = 0.5 * (a + b);
                    if above(o + d * m) < 0.0 { b = m } else { a = m }
                }
                let p = o + d * b;
                return Some(Hit { t: b, point: p, normal: g.normal(p.x, p.z), what: What::Terrain });
            }
            t0 = t;
        }
        None
    }

    /// Every hit along a ray (entities and, if asked, the terrain), nearest first.
    pub fn cast_all(&self, o: Vec3, d: Vec3, tmax: f32, skip: &dyn Fn(usize) -> bool, terrain: bool) -> Vec<Hit> {
        let end = o + d * tmax;
        let mut hits = vec![];
        for i in self.query(o.min(end), o.max(end)) {
            if skip(i) {
                continue;
            }
            if let Some((t, n)) = self.items[i].obb.ray(o, d)
                && t <= tmax {
                    hits.push(Hit { t, point: o + d * t, normal: n, what: What::Item(i) });
                }
        }
        if terrain && let Some(h) = self.terrain_ray(o, d, tmax) {
            hits.push(h);
        }
        hits.sort_by(|a, b| a.t.total_cmp(&b.t));
        hits
    }

    /// The support kinds a surface offers.
    pub fn kinds(&self, h: &Hit) -> Vec<&'static str> {
        match h.what {
            What::Terrain => {
                let mut v = vec!["terrain", "any"];
                if slope_deg(h.normal) <= 30.0 {
                    v.extend(["floor", "horizontal_surface"]);
                }
                v
            }
            What::Item(i) => {
                let it = &self.items[i];
                let n = h.normal;
                if n == Vec3::ZERO {
                    // the ray started inside the box: it is in contact
                    return vec!["any", "horizontal_surface", "floor", "pavement", "wall", "ceiling"];
                }
                if n.y > 0.7 {
                    let mut v = vec!["any", "horizontal_surface"];
                    if it.provides == "floor" || it.provides == "pavement" || it.top_area() >= 4.0 {
                        v.push("floor");
                    }
                    if it.provides == "pavement" {
                        v.push("pavement");
                    }
                    v
                } else if n.y < -0.7 {
                    vec!["ceiling", "any"]
                } else if n.y.abs() < 0.5 {
                    vec!["wall", "any"]
                } else {
                    vec!["any"]
                }
            }
        }
    }

    /// Does this surface support item `me` under its rule? Parts of the same assembly (same rule, parent and
    /// child) always support each other.
    pub fn allowed(&self, me: usize, rule: &Rule, h: &Hit) -> bool {
        if let What::Item(j) = h.what {
            let (a, b) = (&self.items[me], &self.items[j]);
            if b.rule == a.rule || a.parent == b.id || b.parent == a.id {
                return true;
            }
        }
        let ks = self.kinds(h);
        rule.support.iter().any(|s| ks.contains(&s.as_str()) || (s == "wheels" && (ks.contains(&"terrain") || ks.contains(&"pavement") || ks.contains(&"floor"))))
    }

    /// Items that never count as support or obstacle for `me`: itself, its children, ignored items.
    pub fn skip_for(&self, me: Option<usize>) -> impl Fn(usize) -> bool + '_ {
        let id = me.map(|m| self.items[m].id);
        move |i: usize| Some(i) == me || self.items[i].ignore || (id.is_some() && self.items[i].parent == id.unwrap_or(0) && id != Some(0))
    }

    /// Highest surface under point `p`, searching from `lift` above it down to `depth` below: (gap, hit).
    /// The gap is negative when `p` is below the surface.
    pub fn below(&self, me: Option<usize>, p: Vec3, lift: f32, depth: f32, accept: &dyn Fn(&Hit) -> bool) -> Option<(f32, Hit)> {
        let skip = self.skip_for(me);
        let o = p + Vec3::Y * lift;
        // the terrain directly (cheap and exact under every point)
        let gh = self.ground.height(p.x, p.z);
        let th = Hit { t: o.y - gh, point: Vec3::new(p.x, gh, p.z), normal: self.ground.normal(p.x, p.z), what: What::Terrain };
        let mut best: Option<Hit> = if th.t <= lift + depth && accept(&th) { Some(th) } else { None };
        for h in self.cast_all(o, -Vec3::Y, lift + depth, &skip, false) {
            if best.is_some_and(|b| b.t <= h.t) {
                break;
            }
            if accept(&h) {
                best = Some(h);
                break;
            }
        }
        best.map(|h| (h.t - lift, h))
    }

    /// Horizontal free distance from point `p` along `dir` (to an obstacle or rising ground), up to `max`.
    pub fn free_distance(&self, me: Option<usize>, p: Vec3, dir: Vec3, max: f32) -> f32 {
        let skip = self.skip_for(me);
        let mut free = max;
        if let Some(h) = self.cast_all(p, dir, max, &|i| skip(i) || !self.items[i].collider || self.items[i].allow_overlap, false).first() {
            free = free.min(h.t);
        }
        // ground rising more than knee height above p's feet
        let mut t = 0.25;
        while t < free {
            let q = p + dir * t;
            if self.ground.height(q.x, q.z) > p.y {
                free = free.min(t);
                break;
            }
            t += 0.25;
        }
        free
    }

    /// Obstacles inside box `b` for item `me` (colliders that are not support, decoration or assembly parts).
    pub fn obstacles_in(&self, me: Option<usize>, b: &Obb, exclude: &[usize]) -> Vec<usize> {
        let skip = self.skip_for(me);
        let (lo, hi) = b.aabb();
        self.query(lo, hi)
            .into_iter()
            .filter(|&i| !skip(i) && !exclude.contains(&i))
            .filter(|&i| {
                let it = &self.items[i];
                if !it.collider || it.allow_overlap {
                    return false;
                }
                if let Some(m) = me {
                    let a = &self.items[m];
                    if a.parent == it.id || it.parent == a.id {
                        return false;
                    }
                }
                it.solid.overlap(b).is_some_and(|(d, _)| d > 0.01)
            })
            .collect()
    }

    /// Clearance boxes of an object (front/seat, around, above) for its rule, at box `o`.
    pub fn clearance_boxes(rule: &Rule, o: &Obb, extra_front: Option<f32>) -> Vec<(&'static str, Obb)> {
        let mut out = vec![];
        let front = extra_front.unwrap_or(rule.front_clearance());
        if front > 0.0 {
            let f = -o.axes[2];
            // a hair above the bottom so the floor it stands on does not count
            let c = o.c + f * (o.half.z + front * 0.5) + o.axes[1] * 0.05;
            out.push((if rule.clearance.seat > rule.clearance.front { "seat" } else { "front" }, Obb { c, axes: o.axes, half: Vec3::new(o.half.x, (o.half.y - 0.05).max(0.05), front * 0.5) }));
        }
        if rule.clearance.around > 0.0 {
            let a = rule.clearance.around;
            out.push(("around", Obb { c: o.c + o.axes[1] * 0.05, axes: o.axes, half: Vec3::new(o.half.x + a, (o.half.y - 0.05).max(0.05), o.half.z + a) }));
        }
        if rule.clearance.above > 0.0 {
            let a = rule.clearance.above;
            out.push(("above", Obb { c: o.c + o.axes[1] * (o.half.y + a * 0.5), axes: o.axes, half: Vec3::new(o.half.x, a * 0.5, o.half.z) }));
        }
        out
    }

    /// Ground inside a clearance box higher than its floor by more than a step.
    pub fn terrain_blocks(&self, b: &Obb) -> bool {
        let bottom = b.c.y - b.radius(Vec3::Y);
        for u in [-0.8f32, 0.0, 0.8] {
            for v in [-0.8f32, 0.0, 0.8] {
                let p = b.to_world(Vec3::new(u * b.half.x, 0.0, v * b.half.z));
                if self.ground.height(p.x, p.z) > bottom + 0.3 {
                    return true;
                }
            }
        }
        false
    }
}

// ------------------------------------------------------------------ resting poses

/// Where to put something.
#[derive(Clone, Debug)]
pub enum Target {
    /// At or a little above the surface wanted: the search starts 0.5 m above and goes down (up for
    /// ceilings, sideways for walls).
    Near(Vec3),
    /// On (or under, or against) this entity; optionally near a point on it.
    On(u32, Option<Vec3>),
    /// Along a ray: the first allowed surface it meets.
    Ray(Vec3, Vec3),
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub align_to_normal: Option<bool>,
    pub clearance: Option<f32>,
    /// Keep the yaw even if the front is blocked.
    pub keep_yaw: bool,
}

/// A solved pose and how it is supported.
#[derive(Clone, Debug)]
pub struct Placement {
    pub position: Vec3,
    pub rotation: [f32; 3],
    pub obb: Obb,
    pub report: Value,
    pub ok: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Below,
    Ceiling,
    Wall,
    Wheels,
}

impl Scene<'_> {
    fn what_json(&self, w: What) -> Value {
        match w {
            What::Terrain => json!({"kind": "terrain"}),
            What::Item(i) => json!({"kind": "entity", "id": self.items[i].id, "name": self.items[i].name}),
        }
    }

    /// Solve the resting pose of item `me` (already in the scene) for `target` under its rule.
    pub fn place(&self, me: usize, target: &Target, opts: &Options) -> Result<Placement, String> {
        let it = &self.items[me];
        let rule = self.rule(me).clone();
        let skip = self.skip_for(Some(me));
        let yaw0 = euler_from_quat(it.rot)[0];
        let on = match target {
            Target::On(id, _) => Some(self.find(*id).ok_or(format!("no entity {id}"))?),
            _ => None,
        };
        if on == Some(me) {
            return Err("an entity cannot be placed on itself".into());
        }
        // which way does the support lie?
        let mut mode = if rule.wheels() {
            Mode::Wheels
        } else if rule.wants("ceiling") && !rule.below() {
            Mode::Ceiling
        } else if rule.wants("wall") && !rule.below() {
            Mode::Wall
        } else {
            Mode::Below
        };
        let mut ray_hit: Option<Hit> = None;
        if let Target::Ray(o, d) = target {
            let d = d.normalize_or(-Vec3::Y);
            let h = self.cast_all(*o, d, 10_000.0, &skip, true).into_iter().next().ok_or("the ray hits nothing")?;
            if mode != Mode::Wheels {
                mode = if h.normal.y > 0.5 || h.what == What::Terrain { Mode::Below } else if h.normal.y < -0.5 { Mode::Ceiling } else { Mode::Wall };
            }
            ray_hit = Some(h);
        }
        let anchor: Vec3 = match (target, ray_hit) {
            (_, Some(h)) => h.point,
            (Target::Near(p), _) => *p,
            (Target::On(_, Some(p)), _) => *p,
            (Target::On(_, None), _) => {
                let o = self.items[on.unwrap()].obb;
                let (lo, hi) = o.aabb();
                match mode {
                    Mode::Ceiling => Vec3::new(o.c.x, lo.y, o.c.z),
                    Mode::Wall => o.c,
                    _ => Vec3::new(o.c.x, hi.y, o.c.z),
                }
            }
            _ => unreachable!(),
        };
        // telephones and the like: a wall close by wins, else the surface below
        if mode == Mode::Below && rule.wants("wall") && on.is_none() && ray_hit.is_none() && self.nearest_wall(me, anchor, 1.5, on).is_some() {
            mode = Mode::Wall;
        }
        match mode {
            Mode::Below | Mode::Wheels => self.place_below(me, &rule, anchor, on, opts, mode == Mode::Wheels, yaw0),
            Mode::Ceiling => self.place_ceiling(me, &rule, anchor, on, yaw0),
            Mode::Wall => self.place_wall(me, &rule, anchor, on, ray_hit),
        }
    }

    fn nearest_wall(&self, me: usize, p: Vec3, max: f32, on: Option<usize>) -> Option<Hit> {
        let skip = self.skip_for(Some(me));
        let mut best: Option<Hit> = None;
        for k in 0..8 {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            let d = Vec3::new(a.sin(), 0.0, -a.cos());
            for h in self.cast_all(p, d, max, &|i| skip(i) || on.is_some_and(|o| o != i), false) {
                if h.normal.y.abs() < 0.5 && h.normal != Vec3::ZERO {
                    if best.is_none_or(|b| h.t < b.t) {
                        best = Some(h);
                    }
                    break;
                }
            }
        }
        best
    }

    /// Surface height under (x, z) for item `me`: the first allowed surface below `top`.
    fn surface_at(&self, me: usize, rule: &Rule, x: f32, z: f32, top: f32, on: Option<usize>) -> Option<Hit> {
        let p = Vec3::new(x, top, z);
        let accept = |h: &Hit| self.allowed(me, rule, h) && (h.what == What::Terrain || h.normal.y > 0.3 || h.normal == Vec3::ZERO);
        if let Some(j) = on {
            let only = |h: &Hit| h.what == What::Item(j) && accept(h);
            if let Some((_, h)) = self.below(Some(me), p, 0.0, 1000.0, &only) {
                return Some(h);
            }
        }
        self.below(Some(me), p, 0.0, 10_000.0, &accept).map(|(_, h)| h)
    }

    #[allow(clippy::too_many_arguments)]
    fn place_below(&self, me: usize, rule: &Rule, anchor: Vec3, on: Option<usize>, opts: &Options, wheels: bool, yaw0: f32) -> Result<Placement, String> {
        let it = &self.items[me];
        let start = anchor.y.max(self.ground.height(anchor.x, anchor.z)) + 0.5;
        let first = self.surface_at(me, rule, anchor.x, anchor.z, start, on).ok_or("found no surface of an allowed kind below the point")?;
        let n = first.normal.normalize_or(Vec3::Y);
        let align = opts.align_to_normal.unwrap_or(rule.align_to_normal && !rule.upright);
        let tilt_rot = |yaw: f32, n: Vec3| -> Quat {
            let q = Quat::from_rotation_y(yaw.to_radians());
            if align && slope_deg(n) <= rule.max_tilt_deg.max(1.0) { Quat::from_rotation_arc(Vec3::Y, n) * q } else { q }
        };
        let base_rot = |yaw: f32| -> Quat {
            if align || rule.upright {
                tilt_rot(yaw, n)
            } else {
                // keep the current pitch and roll, take the new yaw
                let e = euler_from_quat(it.rot);
                quat_from_euler([yaw, e[1], e[2]])
            }
        };
        // a provisional centre to test clearances from
        let half_h = |rot: Quat| Obb::new(Vec3::ZERO, rot, it.scale, it.lb).radius(Vec3::Y);
        let mut yaw = yaw0;
        let front_need = opts.clearance.unwrap_or(rule.front_clearance());
        let mut turned = false;
        if front_need > 0.0 && !opts.keep_yaw {
            let probe = |yaw: f32| {
                let rot = base_rot(yaw);
                let c = Vec3::new(anchor.x, first.point.y + half_h(rot), anchor.z);
                let o = it.obb_at(c, rot);
                let boxes = Scene::clearance_boxes(rule, &o, Some(front_need));
                if boxes.iter().all(|(_, b)| self.obstacles_in(Some(me), b, &[]).is_empty() && !self.terrain_blocks(b)) {
                    return front_need + 10.0;
                }
                // how far it is free: the least of rays from the middle and both sides of the front
                let f = o.front();
                let side = f.cross(Vec3::Y).normalize_or(Vec3::X) * (o.radius(f.cross(Vec3::Y).normalize_or(Vec3::X)) * 0.9);
                let p = o.c - Vec3::Y * (o.radius(Vec3::Y) - 0.3).max(0.0) + f * o.radius(f);
                [p, p + side, p - side].iter().map(|q| self.free_distance(Some(me), *q, f, front_need + 2.0)).fold(f32::MAX, f32::min)
            };
            let here = probe(yaw);
            if here < front_need {
                let mut best = (here, yaw);
                for k in 1..8 {
                    let y = yaw0 + 45.0 * k as f32;
                    let fd = probe(y);
                    if fd > best.0 + 0.01 {
                        best = (fd, y);
                    }
                }
                turned = best.1 != yaw;
                yaw = ((best.1 + 180.0).rem_euclid(360.0)) - 180.0;
            }
        }
        let mut rot = base_rot(yaw);
        let mut wheel_report = Value::Null;
        let centre: Vec3;
        let top = start + half_h(rot) * 2.0;
        if wheels {
            // fit the body to the four tyre contacts: a plane through the ground under them
            let o0 = it.obb_at(Vec3::new(anchor.x, first.point.y, anchor.z), Quat::from_rotation_y(yaw.to_radians()));
            let wl = [Vec3::new(-0.8, -1.0, -0.75), Vec3::new(0.8, -1.0, -0.75), Vec3::new(0.8, -1.0, 0.75), Vec3::new(-0.8, -1.0, 0.75)];
            let mut q = Quat::from_rotation_y(yaw.to_radians());
            for _ in 0..3 {
                let o = it.obb_at(Vec3::new(anchor.x, first.point.y + o0.half.y, anchor.z), q);
                let pts: Vec<Vec3> = wl.iter().map(|l| o.to_world(*l * o.half)).collect();
                let hs: Vec<f32> = pts.iter().map(|p| self.surface_at(me, rule, p.x, p.z, top, on).map(|h| h.point.y).unwrap_or(self.ground.height(p.x, p.z))).collect();
                // least squares plane h = a + b u + c v in the vehicle's yaw frame
                let yq = Quat::from_rotation_y(yaw.to_radians());
                let (ux, vz) = (yq * Vec3::X, yq * Vec3::Z);
                let uv: Vec<Vec2> = pts.iter().map(|p| { let d = *p - Vec3::new(anchor.x, 0.0, anchor.z); Vec2::new(d.dot(ux), d.dot(vz)) }).collect();
                // centred normal equations of the two slopes (the tyre points form a skewed quad when tilted)
                let (mu, mv) = (uv.iter().map(|p| p.x).sum::<f32>() / 4.0, uv.iter().map(|p| p.y).sum::<f32>() / 4.0);
                let mh = hs.iter().sum::<f32>() / 4.0;
                let (mut suu, mut svv, mut suv, mut suh, mut svh) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
                for (p, h) in uv.iter().zip(&hs) {
                    let (du, dv, dh) = (p.x - mu, p.y - mv, h - mh);
                    suu += du * du;
                    svv += dv * dv;
                    suv += du * dv;
                    suh += du * dh;
                    svh += dv * dh;
                }
                let det = (suu * svv - suv * suv).max(1e-6);
                let b = (suh * svv - svh * suv) / det;
                let c = (svh * suu - suh * suv) / det;
                let nrm = (ux * -b + Vec3::Y + vz * -c).normalize();
                let nrm = if slope_deg(nrm) > rule.max_tilt_deg { Vec3::Y.lerp(nrm, rule.max_tilt_deg / slope_deg(nrm)).normalize() } else { nrm };
                q = Quat::from_rotation_arc(Vec3::Y, nrm) * yq;
            }
            rot = q;
            let o = it.obb_at(Vec3::ZERO, rot);
            let pts: Vec<Vec3> = wl.iter().map(|l| o.to_world(*l * o.half)).collect();
            let mut need = f32::MIN;
            let mut hs = vec![];
            for p in &pts {
                let w = Vec3::new(anchor.x, 0.0, anchor.z) + *p;
                let h = self.surface_at(me, rule, w.x, w.z, top, on).map(|h| h.point.y).unwrap_or(self.ground.height(w.x, w.z));
                hs.push(h);
                need = need.max(h - p.y);
            }
            centre = Vec3::new(anchor.x, need, anchor.z);
            let names = ["front_left", "front_right", "rear_right", "rear_left"];
            let gaps: Vec<f32> = pts.iter().zip(&hs).map(|(p, h)| centre.y + p.y - h).collect();
            wheel_report = json!(names.iter().zip(&gaps).map(|(n, g)| json!({"wheel": n, "gap": r2(*g), "touching": *g <= rule.gap_tolerance})).collect::<Vec<_>>());
        } else {
            // rest on the highest contact under the bottom face
            let o = it.obb_at(Vec3::ZERO, rot);
            let mut need = f32::MIN;
            for s in o.bottom_samples(it.inset) {
                let w = Vec3::new(anchor.x + s.x, 0.0, anchor.z + s.z);
                let h = self.surface_at(me, rule, w.x, w.z, top, on).map(|h| h.point.y).unwrap_or(first.point.y);
                need = need.max(h - s.y);
            }
            centre = Vec3::new(anchor.x, need, anchor.z);
        }
        let obb = it.obb_at(centre, rot);
        let position = it.pos_for_centre(centre, rot);
        // what holds it up, now that it is in place
        let mut contacts = vec![];
        let mut touching = 0;
        let samples = obb.bottom_samples(it.inset);
        for s in &samples {
            if let Some((gap, h)) = self.below(Some(me), *s, 0.05, 50.0, &|h| self.allowed(me, rule, h)) {
                if gap <= rule.gap_tolerance {
                    touching += 1;
                }
                contacts.push((gap, h));
            }
        }
        let main = contacts.iter().min_by(|a, b| a.0.abs().total_cmp(&b.0.abs())).map(|c| c.1).unwrap_or(first);
        let clear = self.clearance_report(me, rule, &obb, opts.clearance, &[main.what]);
        let ok = touching > 0 && clear.iter().all(|c| c["ok"].as_bool().unwrap_or(true));
        let mut report = json!({
            "mode": if wheels { "wheels" } else { "below" },
            "support": {"on": self.what_json(main.what), "kinds": self.kinds(&main), "normal": r3v(main.normal), "height": r2(main.point.y), "slope_deg": r2(slope_deg(main.normal))},
            "contacts": format!("{touching} of {} sample points touch", samples.len()),
            "clearance": clear,
            "turned_to_open_space": turned,
        });
        if wheels {
            report["wheels"] = wheel_report;
        }
        Ok(Placement { position, rotation: euler_from_quat(rot), obb, report, ok })
    }

    fn clearance_report(&self, me: usize, rule: &Rule, obb: &Obb, front: Option<f32>, support: &[What]) -> Vec<Value> {
        let ex: Vec<usize> = support.iter().filter_map(|w| if let What::Item(i) = w { Some(*i) } else { None }).collect();
        Scene::clearance_boxes(rule, obb, front)
            .into_iter()
            .map(|(name, b)| {
                let blockers = self.obstacles_in(Some(me), &b, &ex);
                let terrain = self.terrain_blocks(&b);
                let need = match name { "around" => rule.clearance.around, "above" => rule.clearance.above, _ => front.unwrap_or(rule.front_clearance()) };
                json!({"zone": name, "metres": need, "ok": blockers.is_empty() && !terrain, "blocked_by": blockers.iter().map(|&i| self.items[i].id).collect::<Vec<_>>(), "terrain": terrain})
            })
            .collect()
    }

    fn place_ceiling(&self, me: usize, rule: &Rule, anchor: Vec3, on: Option<usize>, yaw0: f32) -> Result<Placement, String> {
        let it = &self.items[me];
        let skip = self.skip_for(Some(me));
        let start = match on {
            Some(j) => Vec3::new(anchor.x, self.items[j].obb.aabb().0.y - 50.0, anchor.z),
            None => anchor,
        };
        let h = self
            .cast_all(start, Vec3::Y, 200.0, &|i| skip(i) || on.is_some_and(|j| j != i), false)
            .into_iter()
            .find(|h| h.normal.y < -0.5 || h.normal == Vec3::ZERO)
            .ok_or("found no ceiling above the point")?;
        let rot = Quat::from_rotation_y(yaw0.to_radians());
        let o = it.obb_at(Vec3::ZERO, rot);
        let up = o.radius(Vec3::Y);
        let centre = Vec3::new(anchor.x, h.point.y - up - it.cord, anchor.z);
        let obb = it.obb_at(centre, rot);
        let report = json!({"mode": "ceiling", "support": {"on": self.what_json(h.what), "kinds": self.kinds(&h), "height": r2(h.point.y)}, "cord_length": it.cord, "clearance": self.clearance_report(me, rule, &obb, None, &[h.what])});
        Ok(Placement { position: it.pos_for_centre(centre, rot), rotation: euler_from_quat(rot), obb, report, ok: true })
    }

    fn place_wall(&self, me: usize, rule: &Rule, anchor: Vec3, on: Option<usize>, ray: Option<Hit>) -> Result<Placement, String> {
        let it = &self.items[me];
        let h = match ray {
            Some(h) if h.normal.y.abs() < 0.5 => h,
            _ => self.nearest_wall(me, anchor, if on.is_some() { 50.0 } else { 3.0 }, on).ok_or("found no wall within 3 m of the point")?,
        };
        let n = Vec3::new(h.normal.x, 0.0, h.normal.z).normalize_or(Vec3::Z);
        let rot = Quat::from_rotation_y(yaw_facing(n).to_radians());
        let o = it.obb_at(Vec3::ZERO, rot);
        let centre = Vec3::new(h.point.x, anchor.y, h.point.z) + n * o.radius(n);
        let obb = it.obb_at(centre, rot);
        let report = json!({"mode": "wall", "support": {"on": self.what_json(h.what), "kinds": self.kinds(&h), "normal": r3v(n)}, "clearance": self.clearance_report(me, rule, &obb, None, &[h.what])});
        Ok(Placement { position: it.pos_for_centre(centre, rot), rotation: euler_from_quat(rot), obb, report, ok: true })
    }
}

// ------------------------------------------------------------------ engine glue

/// Is this entity on the body the player is on?
pub fn on_frame(e: &Engine, ent: &Entity) -> bool {
    let bi = if ent.body.is_empty() { e.cosmos.home } else { e.cosmos.find(&ent.body).unwrap_or(e.cosmos.home) };
    bi == e.frame_body
}

/// A scene of every entity on the player's body. Also returns the entities it was made from.
pub fn engine_scene<'a>(e: &'a Engine, g: &'a EngineGround<'a>) -> Scene<'a> {
    let ctx = e.scripts.ctx.borrow();
    let ents: Vec<&Entity> = ctx.entities.iter().filter(|x| on_frame(e, x)).collect();
    let rs = rules();
    let items: Vec<Item> = ents.iter().map(|x| Item::from_entity(x, g, local_box(e, x), &rs)).collect();
    Scene::new(g, rs, items)
}

fn bounds_json(s: &Scene, i: usize) -> Value {
    let it = &s.items[i];
    let (lo, hi) = it.obb.aabb();
    json!({
        "id": it.id, "name": it.name, "mesh": it.mesh, "rule": s.rule(i).name,
        "aabb": {"min": r3v(lo), "max": r3v(hi)},
        "obb": {"center": r3v(it.obb.c), "half_size": r3v(it.obb.half), "axes": it.obb.axes.iter().map(|a| r3v(*a)).collect::<Vec<_>>()},
        "size": r3v(it.obb.half * 2.0),
        "bottom": r2(lo.y), "top": r2(hi.y),
        "mesh_bounds": {"min": r3v(it.lb.min), "max": r3v(it.lb.max)},
    })
}

fn ids_of(p: &Value) -> Result<Vec<u32>, String> {
    match p.get("ids") {
        None | Some(Value::Null) => Ok(vec![]),
        Some(Value::Array(a)) => a.iter().map(|v| v.as_u64().map(|x| x as u32).ok_or_else(|| "ids must be entity ids (whole numbers)".to_string())).collect(),
        Some(v) => v.as_u64().map(|x| vec![x as u32]).ok_or_else(|| "ids must be a list of entity ids".into()),
    }
}

pub fn v3(p: &Value, k: &str) -> Option<Vec3> {
    let a = p.get(k)?.as_array()?;
    if a.len() != 3 {
        return None;
    }
    Some(Vec3::new(a[0].as_f64()? as f32, a[1].as_f64()? as f32, a[2].as_f64()? as f32))
}

pub fn entity_bounds(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let ids = ids_of(p)?;
    if ids.is_empty() {
        return Err("entity_bounds: pass ids: [..]".into());
    }
    if ids.len() > 10_000 {
        return Err("entity_bounds: at most 10000 ids".into());
    }
    let g = EngineGround(e);
    let s = engine_scene(e, &g);
    let mut out = vec![];
    let mut missing = vec![];
    for id in ids {
        match s.find(id) {
            Some(i) => out.push(bounds_json(&s, i)),
            None => missing.push(id),
        }
    }
    Ok(json!({"entities": out, "missing": missing}))
}

pub fn place_on_surface(e: &mut Engine, p: &Value) -> Result<Value, String> {
    // spawn first when given a mesh instead of an id
    let mut spawned = None;
    let id = match (p.get("id").and_then(|v| v.as_u64()), p.get("mesh").and_then(|v| v.as_str())) {
        (Some(id), None) => id as u32,
        (None, Some(_)) => {
            let mut sp = p.get("spawn").cloned().unwrap_or(json!({}));
            if !sp.is_object() {
                return Err("spawn must be an object of spawn_entity fields".into());
            }
            sp["mesh"] = p["mesh"].clone();
            if sp.get("position").is_none() {
                let at = v3(p, "near").or_else(|| p.get("ray").and_then(|r| v3(r, "origin"))).unwrap_or(Vec3::ZERO);
                sp["position"] = json!([at.x, at.y, at.z]);
            }
            let r = crate::tools::call(e, "spawn_entity", &sp).map_err(|er| format!("spawn: {}", er.message))?;
            let id = r["id"].as_u64().ok_or("spawn failed")? as u32;
            spawned = Some(id);
            id
        }
        (Some(_), Some(_)) => return Err("pass either id or mesh, not both".into()),
        (None, None) => return Err("pass id (an entity to place) or mesh (+ spawn fields) to spawn and place".into()),
    };
    let result = place_inner(e, p, id);
    if result.is_err()
        && let Some(sid) = spawned {
            e.scripts.ctx.borrow_mut().entities.retain(|x| x.id != sid);
        }
    let mut v = result?;
    v["spawned"] = json!(spawned.is_some());
    Ok(v)
}

fn place_inner(e: &mut Engine, p: &Value, id: u32) -> Result<Value, String> {
    let target = if let Some(on) = p.get("on").and_then(|v| v.as_u64()) {
        Target::On(on as u32, v3(p, "near"))
    } else if let Some(r) = p.get("ray") {
        Target::Ray(v3(r, "origin").ok_or("ray needs origin: [x,y,z]")?, v3(r, "dir").or_else(|| v3(r, "direction")).ok_or("ray needs dir: [x,y,z]")?)
    } else if let Some(n) = v3(p, "near") {
        Target::Near(n)
    } else {
        Target::Near(Vec3::NAN)
    };
    let opts = Options { align_to_normal: p.get("align_to_normal").and_then(|v| v.as_bool()), clearance: p.get("clearance").and_then(|v| v.as_f64()).map(|v| v as f32), keep_yaw: p.get("keep_yaw").and_then(|v| v.as_bool()).unwrap_or(false) };
    let (pl, rule_name, label) = {
        let g = EngineGround(e);
        let mut s = engine_scene(e, &g);
        let i = s.find(id).ok_or(format!("no entity {id} on this body"))?;
        if let Some(r) = p.get("rule").and_then(|v| v.as_str()) {
            s.items[i].rule = s.rules.index(r).ok_or_else(|| format!("unknown rule '{r}' (see placement_rules)"))?;
        }
        let target = match target {
            Target::Near(v) if v.is_nan() => Target::Near(s.items[i].obb.c),
            t => t,
        };
        let pl = s.place(i, &target, &opts)?;
        (pl, s.rule(i).name.clone(), s.items[i].label())
    };
    {
        let mut c = e.scripts.ctx.borrow_mut();
        let ent = c.entities.iter_mut().find(|x| x.id == id).ok_or(format!("no entity {id}"))?;
        ent.position = pl.position.into();
        ent.rotation = pl.rotation;
        ent.snap_to_ground = false;
        if ent.dynamic {
            ent.velocity = [0.0; 3];
        }
    }
    let mut out = pl.report.clone();
    out["id"] = json!(id);
    out["entity"] = json!(label);
    out["rule"] = json!(rule_name);
    out["position"] = json!(r3v(pl.position));
    out["rotation"] = json!(r3v(Vec3::from(pl.rotation)));
    out["ok"] = json!(pl.ok);
    let (lo, hi) = pl.obb.aabb();
    out["bounds"] = json!({"min": r3v(lo), "max": r3v(hi)});
    Ok(out)
}

pub fn placement_rules(_e: &mut Engine, p: &Value) -> Result<Value, String> {
    let mut note = None;
    if p.get("reload").and_then(|v| v.as_bool()) == Some(true) {
        let (rs, n) = load_rules();
        *rules_cell().lock().unwrap_or_else(|e| e.into_inner()) = rs;
        note = n;
    }
    let mut changed = vec![];
    if let Some(v) = p.get("set") {
        let list: Vec<Rule> = match v {
            Value::Array(_) => serde_json::from_value(v.clone()).map_err(|e| format!("set: {e}"))?,
            Value::Object(_) => vec![serde_json::from_value(v.clone()).map_err(|e| format!("set: {e}"))?],
            _ => return Err("set must be a rule object or a list of them".into()),
        };
        changed = rules_cell().lock().unwrap_or_else(|e| e.into_inner()).merge(list)?;
    }
    let rs = rules();
    let list: Vec<Value> = match p.get("name").and_then(|v| v.as_str()) {
        Some(n) => vec![serde_json::to_value(&rs.rules[rs.index(n).ok_or(format!("no rule '{n}'"))?]).unwrap_or_default()],
        None => rs.rules.iter().map(|r| serde_json::to_value(r).unwrap_or_default()).collect(),
    };
    Ok(json!({"rules": list, "changed": changed, "note": note, "support_kinds": SUPPORT_KINDS}))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, arr, boolean, int, num, obj, string, vec3, Tool};
    vec![
        Tool::new("entity_bounds", "placement and validation", "World-space bounds of entities: the axis-aligned box, the oriented box (centre, half sizes, axes) and the mesh's own bounds, from the primitive or the glTF / building-kit mesh, its rotation and scale. Also names the placement rule each entity falls under.")
            .param(arr("ids", "Entity ids.").req())
            .returns("{entities: [{id, name, mesh, rule, aabb: {min, max}, obb: {center, half_size, axes}, size, bottom, top, mesh_bounds}], missing}")
            .run(entity_bounds),
        Tool::new("place_on_surface", "placement and validation", "Put an entity where it physically belongs: resting on its lowest point on a floor, table top, pavement or the terrain; hanging under a ceiling; flat against a wall; or a vehicle with every tyre on the ground, the body fitted to the slope. Upright objects stay upright, others can follow the surface normal; objects that need room in front (vending machines, chairs) turn to face open space. The rule comes from the entity (see placement_rules) or 'rule'. Give id, or mesh (+ spawn fields) to spawn and place in one go. Moves the entity (sets snap_to_ground false) and reports what holds it up.")
            .param(int("id", "Entity to place.").min(0.0))
            .param(string("mesh", "Spawn this mesh first instead of placing an existing entity."))
            .param(obj("spawn", "With mesh: any spawn_entity fields (name, scale, rotation, color, tags, data...)."))
            .param(vec3("near", "A point at (or a little above) the surface wanted; the search starts 0.5 m above it and goes down. For ceiling rules it goes up, for wall rules sideways. Default: where the entity is."))
            .param(int("on", "Place it on (or under, or against) this entity.").min(0.0))
            .param(obj("ray", "{origin: [x,y,z], dir: [x,y,z]}: the first surface the ray meets; an upward face means resting on it, a downward face hanging under it, a side a wall."))
            .param(string("rule", "Placement rule to use instead of the entity's own (see placement_rules)."))
            .param(boolean("align_to_normal", "Tilt to the support's slope (default: the rule's; upright rules stay upright)."))
            .param(num("clearance", "Free space needed in front, metres (default: the rule's).").range(0.0, 50.0))
            .param(boolean("keep_yaw", "Keep the heading even when the front is blocked (default false: turn to open space)."))
            .returns("{id, rule, position, rotation, bounds: {min, max}, mode: below|wheels|ceiling|wall, support: {on: {kind, id?}, kinds, normal, height, slope_deg}, contacts, clearance: [{zone, metres, ok, blocked_by, terrain}], wheels?, turned_to_open_space, ok, spawned}")
            .run(place_on_surface),
        Tool::new("placement_rules", "placement and validation", "The placement rule table: for each kind of object (cup, chair, vending machine, telephone, vehicle, hanging light, streetlight, building, ...) the supports it needs, clearances, tilt and sink limits, and the keywords that select it. Add or replace rules with set (they last until the engine stops; put them in rules/placement.json to keep them).")
            .param(string("name", "Only this rule."))
            .param(any("set", "A rule object or a list: {name, keywords, support: [floor|horizontal_surface|wall|ceiling|terrain|pavement|wheels|any], upright, align_to_normal, max_tilt_deg, gap_tolerance, max_sink, clearance: {front, seat, around, above}, foundation, door, allow_overlap, light, provides}."))
            .param(boolean("reload", "Re-read rules/placement.json from the working directory."))
            .returns("{rules: [...], changed, support_kinds}")
            .run(placement_rules),
    ]
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
pub mod tests {
    use super::*;

    pub struct Flat(pub f32);
    impl Ground for Flat {
        fn height(&self, _x: f32, _z: f32) -> f32 {
            self.0
        }
    }

    pub struct Bumpy;
    impl Ground for Bumpy {
        fn height(&self, x: f32, z: f32) -> f32 {
            0.15 * x + 0.08 * z + 0.12 * (x * 0.9).sin() * (z * 0.7).cos()
        }
    }

    pub fn ent(id: u32, name: &str, mesh: &str, pos: [f32; 3], scale: [f32; 3]) -> Entity {
        Entity { id, name: name.into(), mesh: mesh.into(), position: pos, scale, ..Default::default() }
    }

    pub fn scene<'g>(g: &'g dyn Ground, ents: &[Entity]) -> Scene<'g> {
        Scene::from_entities(g, RuleSet::builtin(), ents, &|e| primitive_box(&e.mesh).unwrap_or(LocalBox::UNIT))
    }

    #[test]
    fn obb_ray_and_overlap() {
        let b = Obb::axis_aligned(Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 0.5, 1.0));
        let (t, n) = b.ray(Vec3::new(0.2, 5.0, 0.0), -Vec3::Y).unwrap();
        assert!((t - 3.5).abs() < 1e-4 && n == Vec3::Y, "{t} {n}");
        let (t, n) = b.ray(Vec3::new(-5.0, 1.0, 0.0), Vec3::X).unwrap();
        assert!((t - 4.0).abs() < 1e-4 && n == -Vec3::X);
        assert!(b.ray(Vec3::new(3.0, 5.0, 0.0), -Vec3::Y).is_none());
        assert_eq!(b.ray(Vec3::new(0.0, 1.0, 0.0), Vec3::X).unwrap().0, 0.0);
        let c = Obb::axis_aligned(Vec3::new(1.3, 1.0, 0.0), Vec3::splat(0.5));
        let (d, ax) = b.overlap(&c).unwrap();
        assert!((d - 0.2).abs() < 1e-4 && ax.x > 0.99, "{d} {ax}");
        assert!(b.overlap(&Obb::axis_aligned(Vec3::new(2.6, 1.0, 0.0), Vec3::splat(0.5))).is_none());
        // rotated 45 degrees: a cube's corner reaches further
        let r = Obb::new(Vec3::new(1.6, 1.0, 0.0), Quat::from_rotation_y(std::f32::consts::FRAC_PI_4), Vec3::ONE, LocalBox::UNIT);
        assert!(b.overlap(&r).is_some());
        assert!((r.radius(Vec3::X) - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);
    }

    #[test]
    fn off_centre_mesh_bounds_move_the_box() {
        // a glTF model with its origin at its feet
        let lb = LocalBox { min: Vec3::new(-0.5, 0.0, -0.5), max: Vec3::new(0.5, 2.0, 0.5) };
        let o = Obb::new(Vec3::new(3.0, 10.0, 0.0), Quat::IDENTITY, Vec3::splat(2.0), lb);
        let (lo, hi) = o.aabb();
        assert!((lo.y - 10.0).abs() < 1e-5 && (hi.y - 14.0).abs() < 1e-5 && (hi.x - 4.0).abs() < 1e-5);
    }

    #[test]
    fn rules_are_chosen_by_name_mesh_tags_and_data() {
        let rs = RuleSet::builtin();
        let pick = |e: Entity| rs.rules[rs.choose(&e)].name.clone();
        assert_eq!(pick(ent(1, "coffee cup", "cylinder", [0.0; 3], [1.0; 3])), "small_item");
        assert_eq!(pick(ent(1, "Chair_02", "cube", [0.0; 3], [1.0; 3])), "chair");
        assert_eq!(pick(ent(1, "x", "models/vending_machine.glb", [0.0; 3], [1.0; 3])), "vending_machine");
        assert_eq!(pick(ent(1, "streetlamp 4", "cylinder", [0.0; 3], [1.0; 3])), "streetlight");
        assert_eq!(pick(ent(1, "table lamp", "cube", [0.0; 3], [1.0; 3])), "small_item");
        assert_eq!(pick(ent(1, "carpet", "plane", [0.0; 3], [1.0; 3])), "ground_cover");
        assert_eq!(pick(ent(1, "cars", "cube", [0.0; 3], [1.0; 3])), "vehicle");
        assert_eq!(pick(ent(1, "oak", "tree:oak", [0.0; 3], [1.0; 3])), "tree");
        assert_eq!(pick(ent(1, "thing", "cube", [0.0; 3], [1.0; 3])), "generic");
        let mut e = ent(1, "thing", "cube", [0.0; 3], [1.0; 3]);
        e.tags = vec!["architect".into(), "street_light".into()];
        assert_eq!(pick(e.clone()), "streetlight");
        e.data = json!({"placement": "hanging_light"});
        assert_eq!(pick(e.clone()), "hanging_light");
        e.data = json!({"placement": {"rule": "telephone"}});
        assert_eq!(pick(e), "telephone");
        // every built-in rule is valid and generic is last
        for r in &rs.rules {
            r.check().unwrap();
        }
        assert_eq!(rs.rules.last().unwrap().name, "generic");
    }

    #[test]
    fn rules_merge_and_reject_bad_kinds() {
        let mut rs = RuleSet::builtin();
        let n = rs.rules.len();
        rs.merge(vec![Rule { name: "crate".into(), keywords: vec!["crate".into()], support: vec!["floor".into()], ..Default::default() }]).unwrap();
        assert_eq!(rs.rules.len(), n + 1);
        assert_eq!(rs.rules[rs.rules.len() - 2].name, "crate");
        assert!(rs.merge(vec![Rule { name: "bad".into(), support: vec!["sky".into()], ..Default::default() }]).is_err());
    }

    #[test]
    fn cup_rests_on_a_table_top() {
        let g = Flat(0.0);
        let ents = vec![ent(1, "table", "cube", [0.0, 0.375, 0.0], [1.2, 0.75, 0.8]), ent(2, "coffee cup", "cylinder", [3.0, 5.0, 0.0], [0.08, 0.1, 0.08])];
        let s = scene(&g, &ents);
        let pl = s.place(1, &Target::Near(Vec3::new(0.2, 0.8, 0.1)), &Options::default()).unwrap();
        assert!((pl.position.y - 0.8).abs() < 1e-3, "{:?}", pl.position);
        assert!((pl.position.x - 0.2).abs() < 1e-4);
        assert_eq!(pl.report["support"]["on"]["id"], 1, "{}", pl.report);
        assert!(pl.ok);
        // 'on' finds the top without a height
        let pl = s.place(1, &Target::On(1, None), &Options::default()).unwrap();
        assert!((pl.position.y - 0.8).abs() < 1e-3);
        // a ray from above
        let pl = s.place(1, &Target::Ray(Vec3::new(-0.3, 3.0, 0.0), -Vec3::Y), &Options::default()).unwrap();
        assert!((pl.position.y - 0.8).abs() < 1e-3);
    }

    #[test]
    fn chair_goes_to_the_floor_and_turns_to_open_space() {
        let g = Flat(0.0);
        // the chair faces north (-Z) where a wall stands 0.4 m away
        let ents = vec![ent(1, "wall", "cube", [0.0, 1.5, -0.8], [4.0, 3.0, 0.2]), ent(2, "chair", "cube", [0.0, 2.0, 0.0], [0.5, 0.9, 0.5])];
        let s = scene(&g, &ents);
        let pl = s.place(1, &Target::Near(Vec3::new(0.0, 0.0, 0.0)), &Options::default()).unwrap();
        assert!((pl.position.y - 0.45).abs() < 1e-3, "{:?}", pl.position);
        assert!(pl.report["turned_to_open_space"].as_bool().unwrap(), "{}", pl.report);
        assert!(pl.obb.front().z > -0.5, "no longer faces the wall: {:?}", pl.obb.front());
        assert!(pl.ok, "{}", pl.report);
        // kept facing the wall, the seat clearance is reported blocked
        let pl = s.place(1, &Target::Near(Vec3::ZERO), &Options { keep_yaw: true, ..Default::default() }).unwrap();
        assert!(!pl.ok);
        assert_eq!(pl.report["clearance"][0]["blocked_by"][0], 1);
    }

    #[test]
    fn lamp_hangs_from_a_ceiling() {
        let g = Flat(0.0);
        let mut lamp = ent(2, "hanging lamp", "sphere", [0.0, 1.0, 0.0], [0.3, 0.3, 0.3]);
        let ents = vec![ent(1, "ceiling", "cube", [0.0, 3.0, 0.0], [4.0, 0.2, 4.0]), lamp.clone()];
        let s = scene(&g, &ents);
        let pl = s.place(1, &Target::Near(Vec3::new(0.5, 1.5, 0.5)), &Options::default()).unwrap();
        assert!((pl.position.y - (2.9 - 0.15)).abs() < 1e-3, "{:?}", pl.position);
        assert_eq!(pl.report["mode"], "ceiling");
        // with a cord
        lamp.data = json!({"placement": {"cord_length": 0.5}});
        let ents = vec![ent(1, "ceiling", "cube", [0.0, 3.0, 0.0], [4.0, 0.2, 4.0]), lamp];
        let s = scene(&g, &ents);
        let pl = s.place(1, &Target::On(1, None), &Options::default()).unwrap();
        assert!((pl.position.y - (2.9 - 0.65)).abs() < 1e-3, "{:?}", pl.position);
    }

    #[test]
    fn telephone_mounts_on_a_nearby_wall() {
        let g = Flat(0.0);
        let ents = vec![ent(1, "wall", "cube", [0.0, 1.5, -1.0], [4.0, 3.0, 0.2]), ent(2, "telephone", "cube", [0.0, 0.0, 0.0], [0.2, 0.3, 0.1])];
        let s = scene(&g, &ents);
        let pl = s.place(1, &Target::Near(Vec3::new(0.3, 1.4, -0.5)), &Options::default()).unwrap();
        assert_eq!(pl.report["mode"], "wall");
        assert!((pl.position.z - (-0.9 + 0.05)).abs() < 1e-3, "{:?}", pl.position);
        assert!(pl.obb.front().z > 0.99, "faces out of the wall");
        assert!((pl.position.y - 1.4).abs() < 1e-4);
    }

    #[test]
    fn car_sits_on_uneven_ground_with_every_tyre_down() {
        let g = Bumpy;
        let ents = vec![ent(1, "car", "cube", [0.0, 5.0, 0.0], [1.8, 1.4, 4.2])];
        let s = scene(&g, &ents);
        let pl = s.place(0, &Target::Near(Vec3::new(2.0, 0.0, 3.0)), &Options::default()).unwrap();
        let wheels = pl.report["wheels"].as_array().unwrap();
        assert_eq!(wheels.len(), 4);
        let gaps: Vec<f64> = wheels.iter().map(|w| w["gap"].as_f64().unwrap()).collect();
        assert!(gaps.iter().all(|g| *g >= -0.001), "no tyre below the ground: {gaps:?}");
        assert!(gaps.iter().any(|g| g.abs() <= 0.005), "{gaps:?}");
        assert!(gaps.iter().all(|g| *g <= 0.08), "every tyre within tolerance: {gaps:?}");
        // the body follows the slope (pitch from the 0.08 z gradient, roll from the 0.15 x gradient)
        assert!(pl.rotation[1].abs() > 1.0 || pl.rotation[2].abs() > 3.0, "{:?}", pl.rotation);
        // a plane without bumps fits exactly
        struct Ramp;
        impl Ground for Ramp {
            fn height(&self, x: f32, z: f32) -> f32 {
                0.2 * x - 0.1 * z
            }
        }
        let s = scene(&Ramp, &ents);
        let pl = s.place(0, &Target::Near(Vec3::new(0.0, 0.0, 0.0)), &Options::default()).unwrap();
        for w in pl.report["wheels"].as_array().unwrap() {
            assert!(w["gap"].as_f64().unwrap().abs() < 0.01, "{}", pl.report);
        }
    }

    #[test]
    fn upright_things_stay_upright_on_slopes_and_rest_on_the_high_side() {
        struct Ramp;
        impl Ground for Ramp {
            fn height(&self, x: f32, _z: f32) -> f32 {
                0.2 * x
            }
        }
        let ents = vec![ent(1, "vending machine", "cube", [0.0, 5.0, 0.0], [1.0, 2.0, 0.8])];
        let s = scene(&Ramp, &ents);
        let pl = s.place(0, &Target::Near(Vec3::ZERO), &Options::default()).unwrap();
        assert!(pl.rotation[1].abs() < 1e-3 && pl.rotation[2].abs() < 1e-3);
        // its bottom touches the ground at the high side (x = +0.475 inset corner)
        let bottom = pl.position.y - 1.0;
        assert!((bottom - 0.2 * 0.475).abs() < 1e-3, "{bottom}");
    }
}
