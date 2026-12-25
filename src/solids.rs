//! The shapes of things you can hit, shared by everything that hits them: cars (vehicle/bodies.rs), falling
//! trees (treefall.rs), the player (player.rs) and the rigid-body simulation (rigid.rs).
//!
//! - [`Solid`] is one convex shape somewhere: box, ball, cylinder, cone, capsule or convex hull, with the
//!   distance and normal at any point ([`Solid::dist`]). Imported models use the hulls of their
//!   `<name>.collision.json` (docs/ASSETS.md) when there is one, else the box of their scale.
//! - [`Index`] is a spatial index of the live entities with colliders. It is kept up to date a slice of the
//!   entity list per frame, so its cost is bounded however many entities there are (a small world is looked
//!   through whole every frame), and a query only visits what is near. It also lists the dynamic entities, so
//!   nobody has to walk the whole list to find them.
//!
//! Everything is in the site frame of the body an entity is on (metres, +Y up), the frame of `Entity::position`.

use crate::physics::{shape_of, Shape};
use crate::scene::Entity;
use glam::{DMat3, DVec3};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

// ------------------------------------------------------------------ hulls from collision files

/// A convex hull in the mesh's own units: outward planes (unit normal, distance) and its corners.
#[derive(Debug, Clone, PartialEq)]
pub struct Hull {
    pub planes: Vec<(DVec3, f64)>,
    pub verts: Vec<DVec3>,
    pub tris: Vec<[u32; 3]>,
}

impl Hull {
    /// From corners and triangles (their winding does not matter: planes face away from the middle).
    pub fn new(verts: Vec<DVec3>, tris: Vec<[u32; 3]>) -> Option<Hull> {
        if verts.len() < 4 || tris.iter().flatten().any(|i| *i as usize >= verts.len()) {
            return None;
        }
        let mid = verts.iter().copied().sum::<DVec3>() / verts.len() as f64;
        let mut planes: Vec<(DVec3, f64)> = vec![];
        let mut out = vec![];
        for t in &tris {
            let [a, b, c] = t.map(|i| verts[i as usize]);
            let mut n = (b - a).cross(c - a).normalize_or_zero();
            if n == DVec3::ZERO {
                continue;
            }
            let mut t = *t;
            if n.dot(a - mid) < 0.0 {
                n = -n;
                t.swap(1, 2);
            }
            out.push(t);
            let d = n.dot(a);
            if !planes.iter().any(|(m, e)| m.dot(n) > 0.9999 && (e - d).abs() < 1e-4) {
                planes.push((n, d));
            }
        }
        (planes.len() >= 4).then_some(Hull { planes, verts, tris: out })
    }
}

/// What a model's collision file holds.
#[derive(Debug, Clone)]
pub enum MeshShape {
    /// one or more convex hulls (a `box` file is a hull of 8 corners)
    Hulls(Vec<Arc<Hull>>),
    /// triangles, for static scenery (rigid bodies hit the triangles; cars, trees and the player its hull)
    Tris { verts: Arc<Vec<DVec3>>, tris: Arc<Vec<[u32; 3]>>, hull: Arc<Hull> },
}

fn cache() -> &'static Mutex<HashMap<String, Option<Arc<MeshShape>>>> {
    static C: OnceLock<Mutex<HashMap<String, Option<Arc<MeshShape>>>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Goes up when a collision file was written: what was built from the old ones is out of date.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// Collision files changed: read them again.
pub fn forget_files() {
    cache().lock().unwrap().clear();
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

fn parse_shape(v: &serde_json::Value) -> Option<MeshShape> {
    let p3 = |v: &serde_json::Value| -> Option<DVec3> {
        let a = v.as_array()?;
        Some(DVec3::new(a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?))
    };
    let mesh = |v: &serde_json::Value| -> Option<(Vec<DVec3>, Vec<[u32; 3]>)> {
        let verts = v.get("vertices")?.as_array()?.iter().map(p3).collect::<Option<Vec<_>>>()?;
        let tris = v
            .get("triangles")?
            .as_array()?
            .iter()
            .map(|t| {
                let t = t.as_array()?;
                Some([t.first()?.as_u64()? as u32, t.get(1)?.as_u64()? as u32, t.get(2)?.as_u64()? as u32])
            })
            .collect::<Option<Vec<_>>>()?;
        Some((verts, tris))
    };
    match v.get("kind")?.as_str()? {
        "box" => {
            let (c, h) = (p3(v.get("center")?)?, p3(v.get("half_extents")?)?.max(DVec3::splat(0.005)));
            let verts = (0..8).map(|i| c + h * DVec3::new((i & 1) as f64 * 2.0 - 1.0, (i >> 1 & 1) as f64 * 2.0 - 1.0, (i >> 2) as f64 * 2.0 - 1.0)).collect();
            let tris = vec![[0, 2, 6], [0, 6, 4], [1, 5, 7], [1, 7, 3], [0, 4, 5], [0, 5, 1], [2, 3, 7], [2, 7, 6], [0, 1, 3], [0, 3, 2], [4, 6, 7], [4, 7, 5]];
            Some(MeshShape::Hulls(vec![Arc::new(Hull::new(verts, tris)?)]))
        }
        "convex" | "convex_decomp" => {
            let hulls: Vec<Arc<Hull>> = v.get("hulls")?.as_array()?.iter().filter_map(|h| mesh(h).and_then(|(p, t)| Hull::new(p, t)).map(Arc::new)).collect();
            (!hulls.is_empty()).then_some(MeshShape::Hulls(hulls))
        }
        "trimesh" => {
            let (p, t) = mesh(v)?;
            if t.is_empty() || t.iter().flatten().any(|i| *i as usize >= p.len()) {
                return None;
            }
            let pts: Vec<rapier3d_f64::parry::math::Vector> = p.iter().map(|p| rapier3d_f64::parry::math::Vector::new(p.x, p.y, p.z)).collect();
            let (hv, ht) = rapier3d_f64::parry::transformation::convex_hull(&pts);
            let hull = Hull::new(hv.iter().map(|p| DVec3::new(p.x, p.y, p.z)).collect(), ht)?;
            Some(MeshShape::Tris { verts: Arc::new(p), tris: Arc::new(t), hull: Arc::new(hull) })
        }
        _ => None,
    }
}

/// The collision shape made for an imported model (`generate_collision`, `import_asset`), if it has one.
pub fn mesh_shape(mesh: &str) -> Option<Arc<MeshShape>> {
    if !(mesh.ends_with(".glb") || mesh.ends_with(".gltf")) {
        return None;
    }
    let mut c = cache().lock().unwrap();
    if let Some(s) = c.get(mesh) {
        return s.clone();
    }
    let file = std::path::Path::new(mesh).with_extension("collision.json");
    let s = std::fs::read(&file).ok().and_then(|b| {
        let s = serde_json::from_slice(&b).ok().as_ref().and_then(parse_shape);
        if s.is_none() {
            log::warn!("{}: not a usable collision shape; '{mesh}' collides as a box", file.display());
        }
        s.map(Arc::new)
    });
    c.insert(mesh.to_string(), s.clone());
    s
}

/// Volume (m^3) of a model's collision shape at a scale, if it has one.
pub fn mesh_volume(mesh: &str, scale: [f64; 3]) -> Option<f64> {
    let m = mesh_shape(mesh)?;
    let of = |h: &Hull| h.tris.iter().map(|t| h.verts[t[0] as usize].dot(h.verts[t[1] as usize].cross(h.verts[t[2] as usize]))).sum::<f64>() / 6.0;
    let v: f64 = match &*m {
        MeshShape::Hulls(h) => h.iter().map(|h| of(h)).sum(),
        MeshShape::Tris { hull, .. } => of(hull),
    };
    Some((v * scale[0] * scale[1] * scale[2]).abs())
}

/// `data.solids`: boxes [cx, cy, cz, hx, hy, hz] in metres from the entity's middle, along its own axes. None for the
/// ordinary entity, which is solid as a whole.
pub fn parts(e: &Entity) -> Option<Vec<(DVec3, DVec3)>> {
    let l: Vec<_> = e.data.get("solids")?.as_array()?.iter().filter_map(|b| {
        let n = |i: usize| b.get(i).and_then(|v| v.as_f64());
        Some((DVec3::new(n(0)?, n(1)?, n(2)?), DVec3::new(n(3)?, n(4)?, n(5)?)))
    }).collect();
    (!l.is_empty()).then_some(l)
}

/// Radius and height (m) of the trunk of a tree species at scale 1.
fn trunk_of(species: &str) -> (f64, f64) {
    static T: OnceLock<HashMap<&'static str, (f64, f64)>> = OnceLock::new();
    let t = T.get_or_init(|| crate::treegen::species_catalog().iter().map(|s| (s.name, (s.trunk_radius as f64, s.height as f64))).collect());
    t.get(species).copied().unwrap_or((0.25, 12.0))
}

// ------------------------------------------------------------------ one shape

#[derive(Clone, Debug)]
pub enum Kind {
    Box,
    Sphere,
    /// round about the local y axis; `half.x` the radius, `half.y` half the height
    Cylinder,
    /// point up (+y), base at `-half.y`
    Cone,
    /// `half.y` half the whole height, round ends included
    Capsule,
    /// a hull in mesh units, already scaled by `Solid::from_entity`
    Hull(Arc<Hull>),
}

/// A convex shape at a place.
#[derive(Clone, Debug)]
pub struct Solid {
    pub kind: Kind,
    pub center: DVec3,
    /// columns: its local x, y, z axes
    pub axes: DMat3,
    pub half: DVec3,
    /// radius of a ball about `center` that holds it
    pub reach: f64,
}

fn outside(d: DVec3) -> (f64, DVec3) {
    let l = d.length();
    (l, if l > 1e-12 { d / l } else { DVec3::Y })
}

impl Solid {
    pub fn new(kind: Kind, center: DVec3, axes: DMat3, half: DVec3) -> Solid {
        let reach = match &kind {
            Kind::Box => half.length(),
            Kind::Sphere => half.x,
            Kind::Cylinder | Kind::Cone => half.x.hypot(half.y),
            Kind::Capsule => half.y.max(half.x),
            Kind::Hull(h) => h.verts.iter().map(|v| v.length()).fold(0.0, f64::max),
        };
        Solid { kind, center, axes, half, reach }
    }

    /// Entity `e` standing at `pos` (site frame) with local axes `axes`: usually one shape, several for a model
    /// whose collision file is a convex decomposition.
    pub fn from_entity(e: &Entity, pos: DVec3, axes: DMat3) -> Vec<Solid> {
        let s = DVec3::new(e.scale[0] as f64, e.scale[1] as f64, e.scale[2] as f64);
        if let Some(m) = mesh_shape(&e.mesh) {
            let hulls = match &*m {
                MeshShape::Hulls(h) => h.clone(),
                MeshShape::Tris { hull, .. } => vec![hull.clone()],
            };
            let out: Vec<Solid> = hulls
                .iter()
                .filter_map(|h| {
                    // (its centre is the middle of the hull, so that the reach is tight)
                    let mid = h.verts.iter().copied().sum::<DVec3>() / h.verts.len() as f64 * s;
                    let sc = Hull::new(h.verts.iter().map(|v| *v * s - mid).collect(), h.tris.clone())?;
                    let half = sc.verts.iter().fold(DVec3::ZERO, |a, v| a.max(v.abs()));
                    Some(Solid::new(Kind::Hull(Arc::new(sc)), pos + axes * mid, axes, half))
                })
                .collect();
            if !out.is_empty() {
                return out;
            }
        }
        // a big open thing (a crane, a ship, a security lane) is solid only where it says so
        if let Some(l) = parts(e) {
            return l.into_iter().map(|(c, half)| Solid::new(Kind::Box, pos + axes * c, axes, half)).collect();
        }
        let s = s.abs().max(DVec3::splat(0.01));
        // a planted tree stands on its position: its trunk
        if let Some(sp) = e.mesh.strip_prefix("tree:") {
            // (they are drawn upright, turned by their yaw alone and as big as their height says)
            let (r, h) = trunk_of(sp);
            let r = (r * s.y).max(0.03);
            if matches!(sp, "log" | "fallen" | "windthrow") {
                let x = DVec3::new(axes.x_axis.x, 0.0, axes.x_axis.z).normalize_or(DVec3::X);
                let lying = DMat3::from_cols(DVec3::Y, x, DVec3::Y.cross(x));
                return vec![Solid::new(Kind::Cylinder, pos + DVec3::Y * r * 0.9, lying, DVec3::new(r, 3.25 * s.y, r))];
            }
            let h = (h * s.y * 0.6).max(0.1);
            return vec![Solid::new(Kind::Cylinder, pos + DVec3::Y * (h * 0.5), DMat3::IDENTITY, DVec3::new(r, h * 0.5, r))];
        }
        let r = s.x.max(s.z) * 0.5;
        let (kind, half) = match shape_of(&e.mesh) {
            Shape::Sphere => (Kind::Sphere, DVec3::splat((s.x + s.y + s.z) / 6.0)),
            Shape::Cylinder if e.mesh == "capsule" => (Kind::Capsule, DVec3::new(r, (s.y * 0.5).max(r + 0.01), r)),
            Shape::Cylinder => (Kind::Cylinder, DVec3::new(r, s.y * 0.5, r)),
            Shape::Cone => (Kind::Cone, DVec3::new(r, s.y * 0.5, r)),
            Shape::Plane => (Kind::Box, DVec3::new(s.x * 0.5, 0.005, s.z * 0.5)),
            Shape::Box | Shape::Other => (Kind::Box, s * 0.5),
        };
        vec![Solid::new(kind, pos, axes, half)]
    }

    /// This shape, given in the frame of a thing, where that thing stands at `pos` with axes `axes`.
    pub fn placed(&self, pos: DVec3, axes: DMat3) -> Solid {
        Solid { kind: self.kind.clone(), center: pos + axes * self.center, axes: axes * self.axes, half: self.half, reach: self.reach }
    }

    /// Half extents of its box along the site's axes.
    pub fn extents(&self) -> DVec3 {
        if let Kind::Sphere = self.kind {
            return self.half;
        }
        let a = &self.axes;
        a.x_axis.abs() * self.half.x + a.y_axis.abs() * self.half.y + a.z_axis.abs() * self.half.z
    }

    /// The narrowest and the second narrowest of its sizes, m.
    pub fn slimness(&self) -> (f64, f64) {
        let mut s = [self.half.x * 2.0, self.half.y * 2.0, self.half.z * 2.0];
        s.sort_by(f64::total_cmp);
        (s[0], s[1])
    }

    /// Distance from `p` to its surface (negative inside) and the outward normal there. Exact for all shapes but
    /// hulls, whose distance outside near an edge is a little short (never too long).
    pub fn dist(&self, p: DVec3) -> (f64, DVec3) {
        let d = p - self.center;
        if let Kind::Sphere = self.kind {
            let (l, n) = outside(d);
            return (l - self.half.x, n);
        }
        let l = self.axes.transpose() * d;
        let (s, n) = self.dist_local(l);
        (s, self.axes * n)
    }

    /// `dist` in its own axes, about its centre.
    pub fn dist_local(&self, l: DVec3) -> (f64, DVec3) {
        let h = self.half;
        match &self.kind {
            Kind::Sphere => {
                let (d, n) = outside(l);
                (d - h.x, n)
            }
            Kind::Box => {
                let q = l.abs() - h;
                if q.max_element() > 0.0 {
                    let (d, n) = outside(q.max(DVec3::ZERO) * l.signum());
                    return (d, n);
                }
                let k = if q.x > q.y && q.x > q.z { 0 } else if q.y > q.z { 1 } else { 2 };
                let mut n = DVec3::ZERO;
                n[k] = if l[k] < 0.0 { -1.0 } else { 1.0 };
                (q[k], n)
            }
            Kind::Cylinder => {
                let r = l.x.hypot(l.z);
                let rad = if r > 1e-9 { DVec3::new(l.x / r, 0.0, l.z / r) } else { DVec3::X };
                let cap = DVec3::Y * if l.y < 0.0 { -1.0 } else { 1.0 };
                let (qr, qy) = (r - h.x, l.y.abs() - h.y);
                if qr > 0.0 && qy > 0.0 {
                    return outside(rad * qr + cap * qy);
                }
                if qr > qy { (qr, rad) } else { (qy, cap) }
            }
            Kind::Capsule => {
                let y = l.y.clamp(-(h.y - h.x), h.y - h.x);
                let (d, n) = outside(l - DVec3::Y * y);
                (d - h.x, n)
            }
            Kind::Cone => {
                let r = l.x.hypot(l.z);
                let rad = if r > 1e-9 { DVec3::new(l.x / r, 0.0, l.z / r) } else { DVec3::X };
                // in the plane (r, y): the base, and the slope from (radius, -h) to (0, h)
                let slope = glam::DVec2::new(2.0 * h.y, h.x).normalize();
                let ds = (r - h.x) * slope.x + (l.y + h.y) * slope.y;
                let db = -h.y - l.y;
                if ds <= 0.0 && db <= 0.0 {
                    return if ds > db { (ds, rad * slope.x + DVec3::Y * slope.y) } else { (db, DVec3::NEG_Y) };
                }
                // outside: the nearest of the two edges of the profile
                let seg = |a: glam::DVec2, b: glam::DVec2| {
                    let (p, ab) = (glam::DVec2::new(r, l.y), b - a);
                    let q = a + ab * ((p - a).dot(ab) / ab.length_squared().max(1e-18)).clamp(0.0, 1.0);
                    p - q
                };
                let (rim, tip) = (glam::DVec2::new(h.x, -h.y), glam::DVec2::new(0.0, h.y));
                let (a, b) = (seg(rim, tip), seg(glam::DVec2::new(0.0, -h.y), rim));
                let v = if a.length_squared() < b.length_squared() { a } else { b };
                outside(rad * v.x + DVec3::Y * v.y)
            }
            Kind::Hull(hull) => {
                let mut best = (f64::MIN, DVec3::Y);
                for (n, d) in &hull.planes {
                    let s = n.dot(l) - d;
                    if s > best.0 {
                        best = (s, *n);
                    }
                }
                best
            }
        }
    }

    /// How far a ray from `from` along the unit vector `dir` goes before it meets the shape from outside (at most
    /// `len`), and the normal there. (Sphere tracing: exact enough for feet and wheels.)
    pub fn cast(&self, from: DVec3, dir: DVec3, len: f64) -> Option<(f64, DVec3)> {
        // the part of the ray in the ball round the shape
        let d = from - self.center;
        let b = d.dot(dir);
        let disc = b * b - d.length_squared() + self.reach * self.reach;
        if disc < 0.0 {
            return None;
        }
        let (mut t, end) = ((-b - disc.sqrt()).max(0.0), (-b + disc.sqrt()).min(len));
        for i in 0..64 {
            if t > end {
                return None;
            }
            let (d, n) = self.dist(from + dir * t);
            if d < 5e-4 {
                // (from inside there is no way in)
                return (i > 0 || d > -5e-3 || t > 0.0).then_some((t + d, n));
            }
            t += d;
        }
        None
    }

    /// Height of the highest point of the shape at site (x, z) no higher than `top`, and its normal, or None when
    /// the vertical through (x, z) misses it.
    pub fn top_at(&self, x: f64, z: f64, top: f64) -> Option<(f64, DVec3)> {
        let start = top.min(self.center.y + self.reach + 0.01);
        let (t, n) = self.cast(DVec3::new(x, start, z), DVec3::NEG_Y, 2.0 * self.reach + 0.05)?;
        Some((start - t, n))
    }
}

/// The rotation matrix of an entity (its local axes in the site frame).
pub fn axes_of(e: &Entity) -> DMat3 {
    DMat3::from_quat(e.rotation_quat().as_dquat().normalize())
}

// ------------------------------------------------------------------ the index

/// Cells are this many metres across.
const CELL: f64 = 16.0;
/// An entity over more cells than this is in the list every query checks.
const BIG: i64 = 64;
/// Entities looked at per frame, at least (a full pass over the list takes at most 16 frames).
const SLICE: usize = 16_384;

/// Everything that, when it changes, means the entity's shape or place did.
#[derive(Clone, Copy, PartialEq, Default)]
struct Key {
    pos: [f32; 3],
    rot: [f32; 3],
    scale: [f32; 3],
    /// where the mesh and body names are kept (a new name is a new string)
    mesh: (usize, usize),
    body: (usize, usize),
    /// collider, dynamic, snap_to_ground
    flags: u8,
    /// of the ground a snapped entity stands on, and of the collision files
    version: u64,
}

impl Key {
    fn of(e: &Entity, ground_version: u64) -> Key {
        Key {
            pos: e.position,
            rot: e.rotation,
            scale: e.scale,
            mesh: (e.mesh.as_ptr() as usize, e.mesh.len()),
            body: (e.body.as_ptr() as usize, e.body.len()),
            flags: e.collider as u8 | (e.dynamic as u8) << 1 | (e.snap_to_ground as u8) << 2,
            version: if e.snap_to_ground { ground_version.wrapping_mul(31).wrapping_add(generation()) } else { generation() },
        }
    }
}

/// One entity the index knows.
#[derive(Clone)]
pub struct Entry {
    pub id: u32,
    /// where in the entity list it was last seen
    pub at: usize,
    /// index of the body it is on
    pub body: usize,
    pub dynamic: bool,
    /// a static collider (what the spatial queries return)
    pub solid: bool,
    /// goes up when it moves or changes shape
    pub rev: u32,
    pub solids: Arc<Vec<Solid>>,
    pub lo: DVec3,
    pub hi: DVec3,
    key: Key,
    cells: Option<[i32; 4]>,
    used: bool,
}

#[derive(Default)]
pub struct Index {
    entries: Vec<Entry>,
    /// for each entry the pass over the list that last saw it
    epochs: Vec<u32>,
    free: Vec<u32>,
    by_id: HashMap<u32, u32>,
    /// for each place in the entity list, the entry of the entity last seen there
    hint: Vec<u32>,
    /// the ids of the list as last seen, to find those that only moved up or down in it
    order: crate::follow::Order,
    cells: HashMap<(usize, i32, i32), Vec<u32>>,
    big: Vec<u32>,
    /// dynamic entities (entries)
    dynamic: Vec<u32>,
    cursor: usize,
    epoch: u32,
    revs: u32,
}

fn cell(v: f64) -> i32 {
    (v / CELL).floor().clamp(-1.0e9, 1.0e9) as i32
}

impl Index {
    /// Bring the index up to date with a slice of the list (all of it when the list is short, or the first time).
    /// `body_of` turns a body name into its index, `ground` gives the ground's height for entities that snap to
    /// it, `ground_version` changes with the terrain.
    pub fn refresh(&mut self, list: &[Entity], body_of: &dyn Fn(&str) -> usize, ground: &dyn Fn(usize, f64, f64) -> f64, ground_version: u64) {
        let n = list.len();
        let grown = self.hint.len()..n;
        self.hint.resize(n, u32::MAX);
        self.order.truncate(n);
        for e in &list[self.order.len()..] {
            self.order.push(e.id);
        }
        // new ones first: they are at the end of the list
        for i in grown.clone() {
            self.look(i, &list[i], body_of, ground, ground_version);
        }
        let quota = if grown.len() == n { 0 } else { SLICE.max(n / 16).min(n) };
        let mut left = quota;
        while left > 0 {
            if self.cursor >= n {
                self.end_pass(false);
            }
            let part = self.cursor..(self.cursor + left).min(n);
            self.cursor = part.end;
            left -= part.len();
            // Nearly all of them are as they were. Finding that out reads each entity and its entry, a thousand of
            // which is as much work as waking the other threads.
            // (and those that are as they were, but moved up the list because one before them went: with their entry)
            let this = &*self;
            let some = |part: std::ops::Range<usize>| {
                let (mut off, mut out) = (0, vec![]);
                for i in part {
                    let e = &list[i];
                    if !this.same(i, i, e, ground_version) {
                        let was = this.order.was(i, e.id, &mut off).filter(|j| *j != i && this.same(i, *j, e, ground_version));
                        out.push((i, was.map(|j| this.hint[j])));
                    }
                }
                out
            };
            const PART: usize = 512;
            let changed: Vec<Vec<(usize, Option<u32>)>> = if part.len() > 1024 {
                use rayon::prelude::*;
                crate::engine::frame_pool().install(|| (part.start..part.end).into_par_iter().step_by(PART).map(|a| some(a..(a + PART).min(part.end))).collect())
            } else {
                vec![some(part.clone())]
            };
            let mut next = changed.into_iter().flatten().peekable();
            for i in part {
                match next.next_if(|x| x.0 == i) {
                    Some((_, Some(k))) => {
                        self.hint[i] = k;
                        self.order.put(i, list[i].id);
                        self.entries[k as usize].at = i;
                        self.epochs[k as usize] = self.epoch;
                    }
                    Some((_, None)) => {
                        self.order.put(i, list[i].id);
                        self.look(i, &list[i], body_of, ground, ground_version);
                    }
                    None => self.epochs[self.hint[i] as usize] = self.epoch,
                }
            }
        }
        if self.cursor >= n {
            self.end_pass(quota == n);
        }
    }

    /// The whole list was looked at: entities not seen are gone. (In a pass over several frames the list may have
    /// shifted under it, so an entity has to be missed twice, unless the pass took one frame: `whole`.)
    fn end_pass(&mut self, whole: bool) {
        self.cursor = 0;
        let misses = if whole { 1 } else { 2 };
        for k in 0..self.entries.len() {
            if self.entries[k].used && self.epoch.wrapping_sub(self.epochs[k]) >= misses {
                self.drop_entry(k as u32);
            }
        }
        self.epoch = self.epoch.wrapping_add(1);
    }

    fn unlist(&mut self, k: u32) {
        let e = &self.entries[k as usize];
        let (body, cells) = (e.body, e.cells);
        if e.dynamic {
            self.dynamic.retain(|x| *x != k);
        }
        if e.solid {
            match cells {
                Some([x0, z0, x1, z1]) => {
                    for x in x0..=x1 {
                        for z in z0..=z1 {
                            if let Some(l) = self.cells.get_mut(&(body, x, z)) {
                                l.retain(|i| *i != k);
                                if l.is_empty() {
                                    self.cells.remove(&(body, x, z));
                                }
                            }
                        }
                    }
                }
                None => self.big.retain(|x| *x != k),
            }
        }
    }

    fn drop_entry(&mut self, k: u32) {
        self.unlist(k);
        let e = &mut self.entries[k as usize];
        e.used = false;
        e.solid = false;
        e.dynamic = false;
        let id = e.id;
        if self.by_id.get(&id) == Some(&k) {
            self.by_id.remove(&id);
        }
        self.free.push(k);
    }

    /// Whether entity `e`, now at place `i` of the list, is as `look` last left it at place `was`.
    fn same(&self, i: usize, was: usize, e: &Entity, ground_version: u64) -> bool {
        self.entries.get(self.hint[was] as usize).is_some_and(|x| x.id == e.id && x.used && (x.at == i || was != i) && x.key == Key::of(e, ground_version))
    }

    fn look(&mut self, i: usize, e: &Entity, body_of: &dyn Fn(&str) -> usize, ground: &dyn Fn(usize, f64, f64) -> f64, ground_version: u64) {
        let mut k = self.hint[i];
        if self.entries.get(k as usize).is_none_or(|x| x.id != e.id || !x.used) {
            k = self.by_id.get(&e.id).copied().unwrap_or(u32::MAX);
        }
        let key = Key::of(e, ground_version);
        if let Some(x) = self.entries.get_mut(k as usize) {
            x.at = i;
            self.epochs[k as usize] = self.epoch;
            self.hint[i] = k;
            // (a dynamic entity moves all the time and its shape is not kept here)
            let same = if e.dynamic { x.key.flags == key.flags && x.key.body == key.body } else { x.key == key };
            if same {
                return;
            }
            self.unlist(k);
        } else {
            let blank = Entry { id: e.id, at: i, body: 0, dynamic: false, solid: false, rev: 0, solids: Arc::new(vec![]), lo: DVec3::ZERO, hi: DVec3::ZERO, key, cells: None, used: true };
            k = match self.free.pop() {
                Some(k) => {
                    self.entries[k as usize] = blank;
                    self.epochs[k as usize] = self.epoch;
                    k
                }
                None => {
                    self.entries.push(blank);
                    self.epochs.push(self.epoch);
                    self.entries.len() as u32 - 1
                }
            };
            self.by_id.insert(e.id, k);
            self.hint[i] = k;
        }
        self.revs = self.revs.wrapping_add(1);
        let body = body_of(&e.body);
        let solid = e.collider && !e.dynamic;
        let x = &mut self.entries[k as usize];
        x.key = key;
        x.rev = self.revs;
        x.body = body;
        x.dynamic = e.dynamic;
        x.solid = solid;
        x.cells = None;
        if e.dynamic {
            self.dynamic.push(k);
        }
        if solid {
            let mut p = DVec3::new(e.position[0] as f64, e.position[1] as f64, e.position[2] as f64);
            if e.snap_to_ground {
                p.y += ground(body, p.x, p.z);
            }
            let solids = Solid::from_entity(e, p, axes_of(e));
            let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
            for s in &solids {
                let h = s.extents();
                lo = lo.min(s.center - h);
                hi = hi.max(s.center + h);
            }
            x.solids = Arc::new(solids);
            (x.lo, x.hi) = (lo, hi);
            let c = [cell(lo.x), cell(lo.z), cell(hi.x), cell(hi.z)];
            if (c[2] as i64 - c[0] as i64 + 1) * (c[3] as i64 - c[1] as i64 + 1) > BIG {
                self.big.push(k);
            } else {
                x.cells = Some(c);
                for cx in c[0]..=c[2] {
                    for cz in c[1]..=c[3] {
                        self.cells.entry((body, cx, cz)).or_default().push(k);
                    }
                }
            }
        } else {
            x.solids = Arc::new(vec![]);
        }
    }

    /// The static colliders on `body` whose boxes touch the box `lo`..`hi`.
    pub fn near(&self, body: usize, lo: DVec3, hi: DVec3, mut f: impl FnMut(&Entry)) {
        let hit = |e: &Entry| e.body == body && e.lo.x <= hi.x && e.hi.x >= lo.x && e.lo.z <= hi.z && e.hi.z >= lo.z && e.lo.y <= hi.y && e.hi.y >= lo.y;
        for k in &self.big {
            let e = &self.entries[*k as usize];
            if hit(e) {
                f(e);
            }
        }
        let (x0, z0, x1, z1) = (cell(lo.x), cell(lo.z), cell(hi.x), cell(hi.z));
        for x in x0..=x1 {
            for z in z0..=z1 {
                let Some(l) = self.cells.get(&(body, x, z)) else { continue };
                for k in l {
                    let e = &self.entries[*k as usize];
                    let c = e.cells.unwrap_or_default();
                    // (an entity in several of these cells is reported from the first of them)
                    if x == c[0].max(x0) && z == c[1].max(z0) && hit(e) {
                        f(e);
                    }
                }
            }
        }
    }

    /// The entry of an entity.
    pub fn get(&self, id: u32) -> Option<&Entry> {
        self.by_id.get(&id).map(|k| &self.entries[*k as usize])
    }

    /// Dynamic entities as (place in `list`, body), in the order of the list. (Checked against the list: an entity
    /// that moved in it since it was last seen is found again.)
    pub fn dynamics(&mut self, list: &[Entity]) -> Vec<(usize, usize)> {
        let mut out = Vec::with_capacity(self.dynamic.len());
        let mut lost: Vec<u32> = vec![];
        for k in &self.dynamic {
            let e = &self.entries[*k as usize];
            match list.get(e.at) {
                Some(x) if x.id == e.id => {
                    if x.dynamic {
                        out.push((e.at, e.body));
                    }
                }
                _ => lost.push(*k),
            }
        }
        if !lost.is_empty() {
            let ids: HashMap<u32, u32> = lost.iter().map(|k| (self.entries[*k as usize].id, *k)).collect();
            for (i, x) in list.iter().enumerate() {
                if let Some(k) = ids.get(&x.id) {
                    let e = &mut self.entries[*k as usize];
                    e.at = i;
                    if x.dynamic {
                        out.push((i, e.body));
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.by_id.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ent(id: u32, mesh: &str, pos: [f32; 3], scale: [f32; 3]) -> Entity {
        Entity { id, mesh: mesh.into(), position: pos, scale, ..Default::default() }
    }

    /// The distance of every shape against a dense sampling of its surface, inside and out, and its normal
    /// against the slope of the distance.
    #[test]
    fn distances_and_normals_are_right() {
        let cube: Vec<DVec3> = (0..8).map(|i| DVec3::new((i & 1) as f64, (i >> 1 & 1) as f64, (i >> 2) as f64) - 0.5).collect();
        let cube = MeshShape::Hulls(vec![Arc::new(Hull::new(cube, vec![[0, 2, 6], [0, 6, 4], [1, 5, 7], [1, 7, 3], [0, 4, 5], [0, 5, 1], [2, 3, 7], [2, 7, 6], [0, 1, 3], [0, 3, 2], [4, 6, 7], [4, 7, 5]]).unwrap())]);
        let MeshShape::Hulls(h) = cube else { unreachable!() };
        assert_eq!(h[0].planes.len(), 6);
        let axes = DMat3::from_quat(glam::DQuat::from_euler(glam::EulerRot::YXZ, 0.6, 0.4, -0.9));
        let at = DVec3::new(3.0, 4.0, 5.0);
        for e in [ent(1, "cube", [0.0; 3], [1.0, 2.0, 0.4]), ent(1, "sphere", [0.0; 3], [1.2; 3]), ent(1, "cylinder", [0.0; 3], [0.8, 2.0, 0.8]), ent(1, "cone", [0.0; 3], [1.0, 1.6, 1.0]), ent(1, "capsule", [0.0; 3], [0.6, 2.0, 0.6])] {
            let s = &Solid::from_entity(&e, at, axes)[0];
            let mut inside = 0;
            for i in 0..4000 {
                let r = |k: f64| (i as f64 * k).fract() * 3.0 - 1.5;
                let p = at + DVec3::new(r(0.8191725134), r(0.6710436067), r(0.5497004779));
                let (d, n) = s.dist(p);
                inside += (d < 0.0) as i32;
                assert!((n.length() - 1.0).abs() < 1e-9);
                // stepping by the distance along the normal ends on the surface
                let (d2, _) = s.dist(p - n * d);
                assert!(d2.abs() < 1e-6, "{}: {d} then {d2}", e.mesh);
                let (d3, _) = s.dist(p + n * 0.001);
                assert!((d3 - d - 0.001).abs() < 1e-4, "{}: the normal points away: {d} {d3}", e.mesh);
            }
            // the share of the samples inside is its volume
            let v = inside as f64 / 4000.0 * 27.0;
            let want = shape_of(&e.mesh).volume([e.scale[0] as f64, e.scale[1] as f64, e.scale[2] as f64]);
            assert!((v - want).abs() < want * 0.3 + 0.05, "{}: volume {v} against {want}", e.mesh);
        }
    }

    #[test]
    fn tops_of_shapes() {
        let up = DMat3::IDENTITY;
        let b = &Solid::from_entity(&ent(1, "cube", [0.0; 3], [2.0, 1.0, 2.0]), DVec3::new(0.0, 0.5, 0.0), up)[0];
        let (h, n) = b.top_at(0.3, 0.9, 50.0).unwrap();
        assert!((h - 1.0).abs() < 2e-3 && n.y > 0.99, "{h} {n}");
        assert!(b.top_at(1.2, 0.0, 50.0).is_none());
        let s = &Solid::from_entity(&ent(1, "sphere", [0.0; 3], [2.0; 3]), DVec3::ZERO, up)[0];
        let (h, n) = s.top_at(0.6, 0.0, 50.0).unwrap();
        assert!((h - 0.8).abs() < 2e-3 && (n.x - 0.6).abs() < 0.01, "{h} {n}");
    }

    #[test]
    fn index_finds_what_is_near_and_follows_changes() {
        let mut list: Vec<Entity> = (0..40_000u32).map(|i| ent(i + 1, "cube", [(i % 200) as f32 * 5.0, 0.0, (i / 200) as f32 * 5.0], [1.0; 3])).collect();
        list.push(ent(90_000, "cube", [500.0, -1.0, 500.0], [3000.0, 0.5, 3000.0]));
        list.push(Entity { dynamic: true, ..ent(90_001, "sphere", [10.0, 1.0, 10.0], [1.0; 3]) });
        let mut ix = Index::default();
        let g = |_: usize, _: f64, _: f64| 0.0;
        let b = |_: &str| 0;
        ix.refresh(&list, &b, &g, 0);
        assert_eq!(ix.len(), 40_002);
        let near = |ix: &Index, x: f64, z: f64, r: f64| {
            let mut v = vec![];
            ix.near(0, DVec3::new(x - r, -5.0, z - r), DVec3::new(x + r, 5.0, z + r), |e| v.push(e.id));
            v.sort();
            v
        };
        let brute = |list: &[Entity], x: f64, z: f64, r: f64| {
            let mut v: Vec<u32> = list
                .iter()
                .filter(|e| !e.dynamic && (e.position[0] as f64 - x).abs() <= r + e.scale[0] as f64 * 0.5 && (e.position[2] as f64 - z).abs() <= r + e.scale[2] as f64 * 0.5)
                .map(|e| e.id)
                .collect();
            v.sort();
            v
        };
        for (x, z, r) in [(100.0, 100.0, 12.0), (16.0, 32.0, 20.0), (-3.0, 0.0, 5.0)] {
            assert_eq!(near(&ix, x, z, r), brute(&list, x, z, r));
        }
        assert_eq!(ix.dynamics(&list), vec![(40_001, 0)]);
        // moved, removed (everything behind it shifts) and added: right again within a pass
        list[205].position = [-50.0, 0.0, -50.0];
        list.remove(10);
        list.push(ent(90_002, "cylinder", [102.0, 0.0, 102.0], [1.0; 3]));
        assert_eq!(ix.dynamics(&list), vec![(40_000, 0)]);
        for _ in 0..8 {
            ix.refresh(&list, &b, &g, 0);
        }
        for (x, z, r) in [(100.0, 100.0, 12.0), (50.0, 0.0, 20.0), (-50.0, -50.0, 2.0)] {
            assert_eq!(near(&ix, x, z, r), brute(&list, x, z, r));
        }
        assert_eq!(ix.len(), list.len());
        // what it costs
        let t = std::time::Instant::now();
        for _ in 0..50 {
            ix.refresh(&list, &b, &g, 0);
        }
        let refresh = t.elapsed().as_secs_f64() * 20.0;
        let t = std::time::Instant::now();
        let mut n = 0;
        for i in 0..1000 {
            ix.near(0, DVec3::new(i as f64, -5.0, 100.0), DVec3::new(i as f64 + 10.0, 5.0, 110.0), |_| n += 1);
        }
        println!("index of {}: refresh {refresh:.3} ms a frame, query {:.2} us ({n} found)", list.len(), t.elapsed().as_secs_f64() * 1e3);
    }

    #[test]
    fn collision_files_give_hulls() {
        let dir = std::env::temp_dir().join(format!("autbot_solids_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mesh = dir.join("bench.glb");
        std::fs::write(dir.join("bench.collision.json"), r#"{"kind":"box","center":[0,0.25,0],"half_extents":[1.0,0.25,0.3]}"#).unwrap();
        let e = ent(1, mesh.to_str().unwrap(), [0.0; 3], [2.0, 2.0, 2.0]);
        let s = Solid::from_entity(&e, DVec3::new(0.0, 5.0, 0.0), DMat3::IDENTITY);
        assert_eq!(s.len(), 1);
        assert!((s[0].center - DVec3::new(0.0, 5.5, 0.0)).length() < 1e-9 && (s[0].half - DVec3::new(2.0, 0.5, 0.6)).length() < 1e-9, "{:?}", s[0]);
        assert!((s[0].dist(DVec3::new(0.0, 6.3, 0.0)).0 - 0.3).abs() < 1e-9);
        std::fs::write(dir.join("bench.collision.json"), "not json").unwrap();
        forget_files();
        assert!(matches!(Solid::from_entity(&e, DVec3::ZERO, DMat3::IDENTITY)[0].kind, Kind::Box));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
