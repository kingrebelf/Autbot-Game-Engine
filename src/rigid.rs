//! Rigid bodies with rotation and contacts (rapier3d), for entities with `dynamic: true`.
//!
//! One simulation per celestial body, in that body's site frame (metres, +Y up). Rapier does the
//! collisions: dynamic entities tumble, stack and knock each other over, and hit static entities,
//! tree trunks, the player and the ground. The forces are ours (physics.rs): gravity from the body's
//! mass and the height, buoyancy at the centre of the displaced water (buoyancy.rs), and quadratic drag.
//!
//! The ground is not one huge mesh: small heightfield tiles are built from the terrain under the bodies that are
//! near it and dropped when no body has used them for a while. The tiles also keep the heights and the level of the
//! water, so the terrain is not evaluated again for a body that stays where it is. Static entities become
//! colliders the same way: those near a moving body, found with the spatial index (solids.rs).
//!
//! Cars and falling trees have solvers of their own. They meet the bodies here through [`Sim::proxies`] and
//! [`Sim::settle`] (see coupling.rs).

use crate::buoyancy::Floater;
use crate::coupling::{Proxy, What};
use crate::physics::{air_density, mass_props, material, shape_of, Contact, Shape, WATER_DENSITY};
use crate::scene::Entity;
use crate::solids::{self, MeshShape, Solid};
use glam::{DMat3, DQuat, DVec3, EulerRot};
use rapier3d_f64::prelude as rp;
use rapier3d_f64::prelude::{ColliderBuilder, ColliderHandle, PhysicsWorld, RigidBodyBuilder, RigidBodyHandle};
use rayon::prelude::*;
use std::collections::HashMap;

/// Ground tiles are this many metres across, sampled every metre.
const TILE: f64 = 16.0;
const TILE_N: usize = 16;
/// Seconds an unused ground tile, static collider or tree trunk is kept.
const KEEP: f64 = 3.0;
/// How far ahead rubble looks for what it will touch, m: some way more than it flies in a step.
const RUBBLE_AHEAD: f64 = 0.5;
/// The longest physics step; longer frames are split.
const MAX_STEP: f64 = 1.0 / 60.0;
/// Rolling resistance of balls and logs on open ground: the slope (rise over run) they stand still on.
const ROLLING: f64 = 0.06;
/// Bodies heavier than this (kg) are not shoved about by the player walking into them.
pub const PLAYER_PUSH_MAX: f64 = 1500.0;

fn rv(v: DVec3) -> rp::Vector {
    rp::Vector::new(v.x, v.y, v.z)
}
fn gv(v: rp::Vector) -> DVec3 {
    DVec3::new(v.x, v.y, v.z)
}
fn rq(q: DQuat) -> rp::Rotation {
    rp::Rotation::from_xyzw(q.x, q.y, q.z, q.w)
}
fn gq(q: &rp::Rotation) -> DQuat {
    DQuat::from_xyzw(q.x, q.y, q.z, q.w)
}
fn v3(p: [f32; 3]) -> DVec3 {
    DVec3::new(p[0] as f64, p[1] as f64, p[2] as f64)
}
fn f3(v: DVec3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

/// Where a simulation is: the ground, the water and the air of one body.
pub struct Env<'a> {
    /// at site (x, z): the ground's height above the datum, and the still level of the water there (the sea, or a
    /// river above it), minus infinity on a body without water
    pub surface: &'a (dyn Fn(f64, f64) -> (f64, f64) + Sync),
    /// how fast the water runs at site (x, z) (rivers; zero in the sea), m/s
    pub current: &'a dyn Fn(f64, f64) -> DVec3,
    /// how far the swell and the surf lift the water at site (x, z) where the still water is `depth` metres deep and
    /// its level is `level` (`swell::offset`)
    pub swell: &'a dyn Fn(f64, f64, f64, f64) -> f64,
    /// G times the body's mass (times the gravity setting)
    pub gm: f64,
    pub radius: f64,
    /// air density at the datum, kg/m^3
    pub air: f64,
    pub drag: bool,
    /// changes whenever the terrain is edited, so ground tiles are rebuilt
    pub terrain_version: usize,
}

impl Env<'_> {
    fn g(&self, y: f64) -> f64 {
        self.gm / (self.radius + y).max(self.radius * 0.5).powi(2)
    }
}

/// A tree trunk near a body: base in the site frame, radius, height.
#[derive(Clone, Copy, Debug)]
pub struct Trunk {
    pub base: DVec3,
    pub radius: f64,
    pub height: f64,
}

/// What happened to one entity in a step.
#[derive(Clone, Copy, Debug, Default)]
pub struct Outcome {
    pub contact: Contact,
    pub asleep: bool,
    /// speed lost in a hit this frame (m/s), for sounds and events
    pub impact: f64,
    /// it broke the water's surface this frame: how fast, m/s (positive: going in)
    pub splash: f64,
}

/// Something with a path of its own that bodies are pushed by and do not push back: the player, traffic.
#[derive(Clone, Debug)]
pub struct Mover {
    pub key: u64,
    pub solid: Solid,
}

/// What a body was built from: rebuild when it changes. (Strings by where they are kept: a new name is a new one.)
#[derive(Clone, Copy, PartialEq)]
struct Sig {
    mesh: (usize, usize),
    material: (usize, usize),
    scale: [f32; 3],
    nums: [f32; 4],
    upright: bool,
    files: u64,
}

fn signature(e: &Entity) -> Sig {
    Sig {
        mesh: (e.mesh.as_ptr() as usize, e.mesh.len()),
        material: (e.material.as_ptr() as usize, e.material.len()),
        scale: e.scale,
        nums: [e.density, e.mass, e.restitution.unwrap_or(-1.0), e.friction.unwrap_or(-1.0)],
        upright: e.upright,
        files: solids::generation(),
    }
}

struct Slot {
    id: u32,
    body: RigidBodyHandle,
    collider: ColliderHandle,
    sig: Sig,
    /// what we last wrote to the entity: anything else came from outside (a tool or a script)
    pos: [f32; 3],
    rot: [f32; 3],
    vel: [f32; 3],
    /// where trees were last looked up for this body
    /// its place in the list given to the last `sync`
    ent: usize,
    seen: bool,
    // what does not change while the signature stays
    mass: f64,
    /// centre of mass in its own frame
    com: DVec3,
    inertia: DVec3,
    /// inverse inertia about it, in its own frame
    iinv: DMat3,
    friction: f64,
    shape: Shape,
    size: DVec3,
    float: Floater,
    /// its shapes, about its position in its own frame
    solids: Vec<Solid>,
    // the last step
    /// pose before the last `step`
    was: (DVec3, DQuat),
    submerged: f64,
    /// extra mass and inertia factor in use for the water it moves with it
    added: f64,
    /// mean height of the water over it, last frame
    water_h: Option<f64>,
    asleep: bool,
    /// on the ground at the end of the last frame
    touching: bool,
}

/// Heights of a square of ground.
struct Tile {
    /// ground and water level every metre, rows along z (17 x 17); empty while only `coarse` is known
    fine: Vec<(f32, f32)>,
    /// the same every 8 m (3 x 3)
    coarse: [(f64, f64); 9],
    current: DVec3,
    collider: Option<ColliderHandle>,
    version: usize,
    used: f64,
}

struct Static {
    collider: ColliderHandle,
    rev: u32,
    used: f64,
}

#[derive(Default)]
pub struct Sim {
    world: PhysicsWorld,
    slots: Vec<Slot>,
    by_id: HashMap<u32, usize>,
    statics: HashMap<u32, Static>,
    tiles: HashMap<(i64, i64), Tile>,
    trunks: HashMap<(i64, i64), ColliderHandle>,
    /// the squares of land whose trunks and stones these are
    wood: HashMap<(i64, i64), Wood>,
    movers: HashMap<u64, (RigidBodyHandle, DVec3, bool)>,
    /// weights standing on bodies for the next step: (entity, point, force)
    loads: Vec<(u32, DVec3, DVec3)>,
    time: f64,
    kept: f64,
    /// milliseconds of the last `step`: finding the ground, our forces, rapier
    pub times: [f64; 3],
    /// the destruction state the trunks were taken from
    pub tree_version: usize,
}

/// Bodies the player's capsule does not push.
const HEAVY: rp::Group = rp::Group::GROUP_2;

fn hull_shape(h: &solids::Hull, s: DVec3) -> Option<rp::SharedShape> {
    let pts: Vec<rp::Vector> = h.verts.iter().map(|v| rv(*v * s)).collect();
    rp::SharedShape::convex_hull(&pts)
}

/// Collider for an entity's mesh and scale, centred on its position: its model's collision file if it has one
/// (its triangles only for what does not move).
fn shape_collider(e: &Entity, moves: bool) -> ColliderBuilder {
    if let Some(m) = solids::mesh_shape(&e.mesh) {
        let s = v3(e.scale);
        match &*m {
            MeshShape::Hulls(h) if h.len() == 1 => {
                if let Some(c) = hull_shape(&h[0], s) {
                    return ColliderBuilder::new(c);
                }
            }
            MeshShape::Hulls(h) => {
                let parts: Vec<(rp::Pose, rp::SharedShape)> = h.iter().filter_map(|h| Some((rp::Pose::IDENTITY, hull_shape(h, s)?))).collect();
                if !parts.is_empty() {
                    return ColliderBuilder::compound(parts);
                }
            }
            MeshShape::Tris { verts, tris, hull } => {
                if !moves {
                    if let Ok(b) = ColliderBuilder::trimesh(verts.iter().map(|v| rv(*v * s)).collect(), tris.to_vec()) {
                        return b;
                    }
                }
                if let Some(c) = hull_shape(hull, s) {
                    return ColliderBuilder::new(c);
                }
            }
        }
    }
    let s = [(e.scale[0] as f64).abs().max(0.01), (e.scale[1] as f64).abs().max(0.01), (e.scale[2] as f64).abs().max(0.01)];
    // pieces of broken things, and fallen street furniture, by their convex hulls
    if let Some(h) = crate::breakables::hulls(e) {
        let shapes: Vec<_> = h.iter().filter_map(|p| rp::SharedShape::convex_hull(&p.iter().map(|v| rv(*v)).collect::<Vec<_>>())).map(|s| (rp::Pose::IDENTITY, s)).collect();
        match shapes.len() {
            0 => {}
            1 => return ColliderBuilder::new(shapes.into_iter().next().unwrap().1),
            _ => return ColliderBuilder::compound(shapes),
        }
    }
    match shape_of(&e.mesh) {
        Shape::Sphere => ColliderBuilder::ball((s[0] + s[1] + s[2]) / 6.0),
        Shape::Cylinder if e.mesh == "capsule" => {
            let r = s[0].max(s[2]) * 0.5;
            ColliderBuilder::capsule_y((s[1] * 0.5 - r).max(0.01), r)
        }
        Shape::Cylinder => ColliderBuilder::cylinder(s[1] * 0.5, s[0].max(s[2]) * 0.5),
        Shape::Cone => ColliderBuilder::cone(s[1] * 0.5, s[0].max(s[2]) * 0.5),
        Shape::Plane => ColliderBuilder::cuboid(s[0] * 0.5, 0.005, s[2] * 0.5),
        Shape::Box | Shape::Other if let Some(l) = crate::solids::parts(e) && !l.is_empty() => ColliderBuilder::compound(l.into_iter().map(|(c, h)| (rapier3d_f64::math::Pose::from_translation(rv(c)), rapier3d_f64::prelude::SharedShape::cuboid(h.x, h.y, h.z))).collect()),
        Shape::Box | Shape::Other => ColliderBuilder::cuboid(s[0] * 0.5, s[1] * 0.5, s[2] * 0.5),
    }
}

/// A collider for something that is not an entity.
fn solid_collider(s: &Solid) -> ColliderBuilder {
    use crate::solids::Kind;
    match &s.kind {
        Kind::Sphere => ColliderBuilder::ball(s.half.x),
        Kind::Box => ColliderBuilder::cuboid(s.half.x, s.half.y, s.half.z),
        Kind::Cylinder => ColliderBuilder::cylinder(s.half.y, s.half.x),
        Kind::Cone => ColliderBuilder::cone(s.half.y, s.half.x),
        Kind::Capsule => ColliderBuilder::capsule_y((s.half.y - s.half.x).max(0.01), s.half.x),
        Kind::Hull(h) => hull_shape(h, DVec3::ONE).map(ColliderBuilder::new).unwrap_or_else(|| ColliderBuilder::cuboid(s.half.x, s.half.y, s.half.z)),
    }
}

/// A static collider for an entity whose centre is at `p` (site frame), turned like the entity (rag dolls).
pub(crate) fn collider_at(e: &Entity, p: DVec3) -> rp::Collider {
    let mut c = shape_collider(e, false).translation(rv(p)).friction(0.8).build();
    c.set_rotation(rq(quat(e.rotation)));
    c
}

/// Cast a ray straight down at site (x, z) from height `top` through `depth` metres onto an entity's
/// collider (the shape the physics gives it) standing at `pos`. Returns the height and normal of the hit
/// (foot IK stands feet on props and other entities with this).
pub fn ray_down(e: &Entity, pos: DVec3, x: f64, z: f64, top: f64, depth: f64) -> Option<(f64, DVec3)> {
    let c = collider_at(e, pos);
    let ray = rp::Ray::new(rv(DVec3::new(x, top, z)), rv(DVec3::NEG_Y));
    let hit = rapier3d_f64::parry::query::RayCast::cast_ray_and_get_normal(c.shape(), c.position(), &ray, depth, true)?;
    Some((top - hit.time_of_impact, gv(hit.normal).normalize_or(DVec3::Y)))
}

pub(crate) fn euler(q: DQuat) -> [f32; 3] {
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    [y.to_degrees() as f32, x.to_degrees() as f32, z.to_degrees() as f32]
}

fn quat(r: [f32; 3]) -> DQuat {
    DQuat::from_euler(EulerRot::YXZ, (r[0] as f64).to_radians(), (r[1] as f64).to_radians(), (r[2] as f64).to_radians())
}

impl Tile {
    /// (ground, still water level) at a place in the tile, `fx`, `fz` metres from its corner.
    fn at(&self, fx: f64, fz: f64) -> (f64, f64) {
        let (step, n) = if self.fine.is_empty() { (TILE * 0.5, 3) } else { (TILE / TILE_N as f64, TILE_N + 1) };
        let (x, z) = ((fx / step).clamp(0.0, (n - 1) as f64 - 1e-9), (fz / step).clamp(0.0, (n - 1) as f64 - 1e-9));
        let (i, j) = (x as usize, z as usize);
        let (tx, tz) = (x - i as f64, z - j as f64);
        let get = |i: usize, j: usize| if self.fine.is_empty() { self.coarse[j * n + i] } else { let p = self.fine[j * n + i]; (p.0 as f64, p.1 as f64) };
        let c = [get(i, j), get(i + 1, j), get(i, j + 1), get(i + 1, j + 1)];
        let g = (c[0].0 * (1.0 - tx) + c[1].0 * tx) * (1.0 - tz) + (c[2].0 * (1.0 - tx) + c[3].0 * tx) * tz;
        // (beside a river the level is the sea's: the water here is that of the highest corner)
        (g, c.iter().map(|c| c.1).fold(f64::NEG_INFINITY, f64::max))
    }

    fn highest(&self) -> f64 {
        let (lo, hi) = self.coarse.iter().fold((f64::MAX, f64::MIN), |(a, b), c| (a.min(c.0), b.max(c.0)));
        // (between the samples the ground may stand higher)
        hi + 3.0 + (hi - lo) * 0.5
    }
}

/// The tiles under a box. Something huge, or very fast, gets the 33 x 33 around its middle rather than none.
fn tile_span(lo: DVec3, hi: DVec3) -> Option<((i64, i64), (i64, i64))> {
    if !(lo.is_finite() && hi.is_finite()) || lo.abs().max(hi.abs()).max_element() > 1.0e8 {
        return None;
    }
    let ((i0, j0), (i1, j1)) = (tile_of(lo.x, lo.z), tile_of(hi.x, hi.z));
    let cut = |a: i64, b: i64| if b - a > 32 { ((a + b) / 2 - 16, (a + b) / 2 + 16) } else { (a, b) };
    let ((i0, i1), (j0, j1)) = (cut(i0, i1), cut(j0, j1));
    Some(((i0, j0), (i1, j1)))
}

/// Side of the squares of land whose trees and stones are looked up at once, m.
pub const WOOD_CELL: f64 = 16.0;

/// What stands on one of them: the names of its colliders, and when a body was last about.
struct Wood {
    keys: Vec<(i64, i64)>,
    used: f64,
}

fn wood_cells(lo: DVec3, hi: DVec3) -> impl Iterator<Item = (i64, i64)> {
    let k = |v: f64| (v / WOOD_CELL).floor() as i64;
    let sound = lo.is_finite() && hi.is_finite() && lo.abs().max(hi.abs()).max_element() < 1.0e8;
    let (i0, j0) = (k(lo.x), k(lo.z));
    // (nothing is that big: a body that long is a mistake)
    let (i1, j1) = if sound { (k(hi.x).min(i0 + 8), k(hi.z).min(j0 + 8)) } else { (i0 - 1, j0 - 1) };
    (i0..=i1).flat_map(move |i| (j0..=j1).map(move |j| (i, j)))
}

fn tile_of(x: f64, z: f64) -> (i64, i64) {
    ((x / TILE).floor() as i64, (z / TILE).floor() as i64)
}

impl Sim {
    #[cfg(test)]
    pub fn bodies(&self) -> usize {
        self.slots.len()
    }

    /// Bodies awake now, and the colliders of ground and scenery in use.
    pub fn stats(&self) -> (usize, usize, usize) {
        (self.slots.iter().filter(|s| !s.asleep).count(), self.tiles.values().filter(|t| t.collider.is_some()).count(), self.statics.len())
    }

    fn add_body(&mut self, e: &Entity, ent: usize) -> Slot {
        let m = mass_props(e);
        let mat = material(m.material).unwrap();
        let rot = quat(e.rotation);
        // (rubble flies apart by the hundred, piece against piece: following every pair of them through the step took
        // a tenth of a second a frame. Looking ahead for contacts is enough to keep it out of the ground)
        let rubble = e.tags.first().is_some_and(|t| t == crate::breakables::DEBRIS_TAG);
        let mut b = RigidBodyBuilder::dynamic().translation(rv(v3(e.position))).linvel(rv(v3(e.velocity))).ccd_enabled(!rubble).soft_ccd_prediction(if rubble { RUBBLE_AHEAD } else { 0.0 }).gravity_scale(0.0);
        if e.upright {
            b = b.lock_rotations();
        }
        let mut rb = b.build();
        rb.set_rotation(rq(rot), false);
        let body = self.world.insert_body(rb);
        let mass = m.mass.max(1e-6);
        let friction = e.friction.map(|r| r as f64).unwrap_or(mat.friction).clamp(0.0, 10.0);
        let group = if mass > PLAYER_PUSH_MAX { HEAVY } else { rp::Group::GROUP_1 };
        let c = shape_collider(e, true)
            .mass(mass)
            .restitution(e.restitution.map(|r| r as f64).unwrap_or(mat.restitution).clamp(0.0, 1.0))
            .friction(friction)
            .collision_groups(rp::InteractionGroups::new(group, rp::Group::ALL, rp::InteractionTestMode::And))
            .user_data(e.id as u128)
            .build();
        let mp = c.mass_properties();
        let (com, inertia) = (gv(mp.local_com), gv(mp.principal_inertia()));
        let im = mp.reconstruct_inverse_inertia_matrix();
        let iinv = DMat3::from_cols(gv(im.x_axis), gv(im.y_axis), gv(im.z_axis));
        let collider = self.world.insert_collider(c, Some(body));
        let shape = shape_of(&e.mesh);
        let size = v3(e.scale).abs().max(DVec3::splat(0.01));
        // (a hollow shape displaces all of its volume)
        let volume = match solids::mesh_shape(&e.mesh) {
            Some(_) => m.volume,
            None => shape.volume(size.to_array()).max(m.volume),
        };
        Slot {
            id: e.id,
            body,
            collider,
            sig: signature(e),
            pos: e.position,
            rot: e.rotation,
            vel: e.velocity,
            ent,
            seen: true,
            mass,
            com,
            inertia,
            iinv,
            friction,
            shape,
            size,
            float: Floater::new(e, volume),
            solids: Solid::from_entity(e, DVec3::ZERO, DMat3::IDENTITY),
            was: (v3(e.position), rot),
            submerged: 0.0,
            added: 0.0,
            water_h: None,
            asleep: false,
            touching: false,
        }
    }

    fn drop_body(&mut self, k: usize) {
        let s = self.slots.swap_remove(k);
        self.by_id.remove(&s.id);
        if let Some(m) = self.slots.get(k) {
            self.by_id.insert(m.id, k);
        }
        self.world.remove_body(s.body);
    }

    /// Bring the simulation in line with the dynamic entities: new ones, removed ones, and ones moved or pushed from
    /// outside since the last step.
    pub fn sync(&mut self, dynamic: &[&Entity]) {
        for s in self.slots.iter_mut() {
            s.seen = false;
        }
        for (i, e) in dynamic.iter().enumerate() {
            // (mostly the same bodies in the same order)
            let mut k = match self.slots.get(i) {
                Some(s) if s.id == e.id => Some(i),
                _ => self.by_id.get(&e.id).copied(),
            };
            if let Some(j) = k {
                let sig = signature(e);
                // (rapier switches a body off for good when it meets a NaN: build it again)
                if self.slots[j].sig != sig || !self.world.bodies[self.slots[j].body].is_enabled() {
                    // (a name kept somewhere else may still be the same name; a real change makes a new body)
                    self.drop_body(j);
                    k = None;
                }
            }
            let Some(k) = k else {
                let s = self.add_body(e, i);
                self.by_id.insert(e.id, self.slots.len());
                self.slots.push(s);
                continue;
            };
            let s = &mut self.slots[k];
            s.seen = true;
            s.ent = i;
            if e.position == s.pos && e.rotation == s.rot && e.velocity == s.vel {
                continue;
            }
            let rb = &mut self.world.bodies[s.body];
            if e.position != s.pos {
                rb.set_translation(rv(v3(e.position)), true);
                s.pos = e.position;
                s.water_h = None;
            }
            if e.rotation != s.rot {
                rb.set_rotation(rq(quat(e.rotation)), true);
                s.rot = e.rotation;
            }
            if e.velocity != s.vel {
                rb.set_linvel(rv(v3(e.velocity)), true);
                s.vel = e.velocity;
            }
        }
        for k in (0..self.slots.len()).rev() {
            if !self.slots[k].seen {
                self.drop_body(k);
            }
        }
    }

    /// Give the moving bodies the static colliders near them, from the index of the entities on `body` (`list`: the
    /// entity list the index was made from).
    pub fn scenery(&mut self, index: &solids::Index, body: usize, list: &[Entity]) {
        // (those that moved, changed or went away)
        let mut gone = vec![];
        for (id, s) in self.statics.iter() {
            match index.get(*id) {
                Some(e) if e.solid && e.body == body && e.rev == s.rev => {}
                _ => gone.push(*id),
            }
        }
        for id in gone {
            let s = self.statics.remove(&id).unwrap();
            self.world.remove_collider(s.collider);
        }
        for s in &self.slots {
            let rb = &self.world.bodies[s.body];
            if rb.is_sleeping() {
                continue;
            }
            let b = self.world.colliders[s.collider].compute_aabb();
            let (lo, hi) = reach_box(gv(b.mins), gv(b.maxs), gv(rb.linvel()) * 0.1);
            let (statics, world, time) = (&mut self.statics, &mut self.world, self.time);
            index.near(body, lo, hi, |x| {
                if let Some(s) = statics.get_mut(&x.id) {
                    s.used = time;
                    return;
                }
                let Some(e) = list.get(x.at).filter(|e| e.id == x.id) else { return };
                let mat = material(&e.material);
                let mu = e.friction.map(|f| f as f64).or(mat.map(|m| m.friction)).unwrap_or(0.5);
                let c = if e.mesh.starts_with("tree:") {
                    let t = &x.solids[0];
                    let mut c = solid_collider(t).translation(rv(t.center)).friction(0.8).build();
                    c.set_rotation(rq(DQuat::from_mat3(&t.axes)));
                    c
                } else {
                    let mut p = v3(e.position);
                    if e.snap_to_ground {
                        // (the index has the ground's height: its first shape is this one)
                        p.y = x.solids[0].center.y - Solid::from_entity(e, DVec3::ZERO, solids::axes_of(e))[0].center.y;
                    }
                    let mut c = shape_collider(e, false).translation(rv(p)).friction(mu).build();
                    c.set_rotation(rq(quat(e.rotation)));
                    c
                };
                let collider = world.insert_collider(c, None);
                statics.insert(x.id, Static { collider, rev: x.rev, used: time });
            });
        }
    }

    /// Push a body with `j` (N s) at `at` (site frame): it moves and turns. False: there is no such body (yet).
    pub fn push(&mut self, id: u32, j: DVec3, at: DVec3) -> bool {
        let Some(s) = self.by_id.get(&id).map(|k| &self.slots[*k]) else { return false };
        self.world.bodies[s.body].apply_impulse_at_point(rv(j), rv(at), true);
        true
    }

    /// The squares of land of [`WOOD_CELL`] metres that awake bodies are over or heading for and whose trees and
    /// stones are not colliders yet: the middle of each, as high as the body is. Give each to `add_wood`.
    pub fn bare_land(&mut self) -> Vec<((i64, i64), DVec3)> {
        let mut out: Vec<((i64, i64), DVec3)> = vec![];
        for s in &self.slots {
            let rb = &self.world.bodies[s.body];
            if rb.is_sleeping() {
                continue;
            }
            let b = self.world.colliders[s.collider].compute_aabb();
            let (lo, hi) = reach_box(gv(b.mins), gv(b.maxs), gv(rb.linvel()) * 0.1);
            for k in wood_cells(lo, hi) {
                if let Some(c) = self.wood.get_mut(&k) {
                    c.used = self.time;
                } else if !out.iter().any(|x| x.0 == k) {
                    out.push((k, DVec3::new((k.0 as f64 + 0.5) * WOOD_CELL, (lo.y + hi.y) * 0.5, (k.1 as f64 + 0.5) * WOOD_CELL)));
                }
            }
        }
        out
    }

    /// The tree trunks, stones, stumps and dead trunks that reach into a square of land (see `bare_land`). They stay
    /// colliders as long as a body is about there.
    pub fn add_wood(&mut self, cell: (i64, i64), trunks: &[Trunk], stones: &[crate::stones::Stone]) {
        let mut keys = vec![];
        for t in trunks {
            let key = ((t.base.x * 10.0).round() as i64, (t.base.z * 10.0).round() as i64);
            keys.push(key);
            if !self.trunks.contains_key(&key) {
                let h = (t.height * 0.5).clamp(0.5, 6.0);
                let c = ColliderBuilder::cylinder(h, t.radius.max(0.05)).translation(rv(t.base + DVec3::Y * (h - 0.3))).friction(0.8).build();
                self.trunks.insert(key, self.world.insert_collider(c, None));
            }
        }
        for s in stones {
            // (no trunk has such a place)
            let key = (i64::MAX, s.id as i64);
            keys.push(key);
            if !self.trunks.contains_key(&key) {
                let mut c = solid_collider(&s.solid).translation(rv(s.solid.center)).friction(crate::stones::FRICTION).build();
                c.set_rotation(rq(DQuat::from_mat3(&s.solid.axes)));
                self.trunks.insert(key, self.world.insert_collider(c, None));
            }
        }
        self.wood.insert(cell, Wood { keys, used: self.time });
    }

    /// Forget all tree trunks (trees were felled or regrew).
    pub fn clear_trunks(&mut self) {
        for (_, h) in self.trunks.drain() {
            self.world.remove_collider(h);
        }
        self.wood.clear();
    }

    /// The player, as a capsule that pushes things out of the way (it is not pushed back here; the player's own
    /// movement handles that). `None` removes it. `standing`: on a body, so that its feet do not press into it.
    pub fn set_player(&mut self, feet: Option<DVec3>, height: f64, standing: bool) {
        const KEY: u64 = u64::MAX;
        let r = 0.35;
        // (the capsule on a body is that of a player standing a little higher)
        let lift = if standing { 0.3 } else { 0.0 };
        let known = self.movers.get(&KEY).copied();
        if let Some((b, _, was)) = known {
            if feet.is_none() || was != standing {
                self.world.remove_body(b);
                self.movers.remove(&KEY);
            }
        }
        let Some(f) = feet else { return };
        let half = ((height - lift) * 0.5 - r).max(0.1);
        let centre = f + DVec3::Y * (lift + half + r);
        match self.movers.get_mut(&KEY) {
            Some(m) => m.1 = centre,
            None => {
                let b = self.world.insert_body(RigidBodyBuilder::kinematic_position_based().translation(rv(centre)).build());
                let groups = rp::InteractionGroups::new(rp::Group::GROUP_1, rp::Group::ALL ^ HEAVY, rp::InteractionTestMode::And);
                self.world.insert_collider(ColliderBuilder::capsule_y(half, r).collision_groups(groups).build(), Some(b));
                self.movers.insert(KEY, (b, centre, standing));
            }
        }
    }

    /// Things that go their own way and push bodies aside (traffic on its lanes), by key; the ones not given are gone.
    pub fn set_movers(&mut self, list: &[Mover]) {
        if list.is_empty() && self.movers.keys().all(|k| *k == u64::MAX) {
            return;
        }
        let gone: Vec<u64> = self.movers.keys().filter(|k| **k != u64::MAX && !list.iter().any(|m| m.key == **k)).copied().collect();
        for k in gone {
            let (b, _, _) = self.movers.remove(&k).unwrap();
            self.world.remove_body(b);
        }
        for m in list {
            let q = DQuat::from_mat3(&m.solid.axes).normalize();
            match self.movers.get_mut(&m.key) {
                Some(x) => {
                    x.1 = m.solid.center;
                    self.world.bodies[x.0].set_next_kinematic_rotation(rq(q));
                }
                None => {
                    let mut rb = RigidBodyBuilder::kinematic_position_based().translation(rv(m.solid.center)).build();
                    rb.set_rotation(rq(q), false);
                    let b = self.world.insert_body(rb);
                    self.world.insert_collider(solid_collider(&m.solid).friction(0.4).build(), Some(b));
                    self.movers.insert(m.key, (b, m.solid.center, false));
                }
            }
        }
    }

    /// A steady force (N, site frame) on a body at a point for the next `step`: someone standing on it.
    pub fn load(&mut self, id: u32, point: DVec3, force: DVec3) {
        self.loads.push((id, point, force));
    }

    /// The tiles under the box `lo`..`hi`; those the box may touch the ground of get their heightfield.
    fn want_ground(&self, env: &Env, lo: DVec3, hi: DVec3, need: &mut Vec<((i64, i64), bool)>) {
        let Some(((i0, j0), (i1, j1))) = tile_span(lo, hi) else { return };
        for i in i0..=i1 {
            for j in j0..=j1 {
                match self.tiles.get(&(i, j)) {
                    Some(t) if t.version == env.terrain_version => {
                        if t.collider.is_none() && lo.y < t.highest() {
                            need.push(((i, j), true));
                        }
                    }
                    _ => need.push(((i, j), false)),
                }
            }
        }
    }

    fn touch_ground(&mut self, lo: DVec3, hi: DVec3) {
        let Some(((i0, j0), (i1, j1))) = tile_span(lo, hi) else { return };
        for i in i0..=i1 {
            for j in j0..=j1 {
                if let Some(t) = self.tiles.get_mut(&(i, j)) {
                    t.used = self.time;
                }
            }
        }
    }

    /// Ground under every awake body, reaching ahead of where it is going.
    fn ground_tiles(&mut self, env: &Env, h: f64) {
        for pass in 0..2 {
            let mut need = vec![];
            let mut boxes = vec![];
            for s in &self.slots {
                let rb = &self.world.bodies[s.body];
                if rb.is_sleeping() {
                    continue;
                }
                let b = self.world.colliders[s.collider].compute_aabb();
                let (lo, hi) = reach_box(gv(b.mins), gv(b.maxs), gv(rb.linvel()) * h.max(0.05));
                self.want_ground(env, lo, hi, &mut need);
                boxes.push((lo, hi));
            }
            if pass == 0 {
                for (lo, hi) in boxes {
                    self.touch_ground(lo, hi);
                }
            }
            need.sort_unstable();
            need.dedup();
            if need.is_empty() {
                return;
            }
            // (the tiles do not depend on each other: the terrain is evaluated on all cores)
            let surface = env.surface;
            let coarse = |k: (i64, i64)| -> [(f64, f64); 9] { std::array::from_fn(|n| surface(k.0 as f64 * TILE + (n % 3) as f64 * 8.0, k.1 as f64 * TILE + (n / 3) as f64 * 8.0)) };
            let fine = |k: (i64, i64)| -> Vec<(f32, f32)> {
                let step = TILE / TILE_N as f64;
                (0..(TILE_N + 1) * (TILE_N + 1))
                    .map(|n| {
                        let (g, w) = surface(k.0 as f64 * TILE + (n % (TILE_N + 1)) as f64 * step, k.1 as f64 * TILE + (n / (TILE_N + 1)) as f64 * step);
                        (g as f32, w as f32)
                    })
                    .collect()
            };
            let current = env.current;
            enum Made {
                Coarse([(f64, f64); 9]),
                Fine(Vec<(f32, f32)>),
            }
            let make = |(k, f): &((i64, i64), bool)| (*k, if *f { Made::Fine(fine(*k)) } else { Made::Coarse(coarse(*k)) });
            let made: Vec<((i64, i64), Made)> = if need.len() > 3 { crate::engine::frame_pool().install(|| need.par_iter().map(make).collect()) } else { need.iter().map(make).collect() };
            for (k, m) in made {
                match m {
                    Made::Coarse(c) => {
                        if let Some(old) = self.tiles.remove(&k) {
                            if let Some(h) = old.collider {
                                self.world.remove_collider(h);
                            }
                        }
                        // the current where the water is deepest
                        let n = (0..9).max_by(|a, b| (c[*a].1 - c[*a].0).total_cmp(&(c[*b].1 - c[*b].0))).unwrap();
                        let flow = if c[n].1 > c[n].0 + 0.1 { current(k.0 as f64 * TILE + (n % 3) as f64 * 8.0, k.1 as f64 * TILE + (n / 3) as f64 * 8.0) } else { DVec3::ZERO };
                        self.tiles.insert(k, Tile { fine: vec![], coarse: c, current: flow, collider: None, version: env.terrain_version, used: self.time });
                    }
                    Made::Fine(f) => {
                        let (x0, z0) = (k.0 as f64 * TILE, k.1 as f64 * TILE);
                        // rows run along z, columns along x
                        let heights = rp::Array2::from_fn(TILE_N + 1, TILE_N + 1, |r, c| f[r * (TILE_N + 1) + c].0 as f64);
                        let c = ColliderBuilder::heightfield(heights, rp::Vector::new(TILE, 1.0, TILE)).translation(rv(DVec3::new(x0 + TILE * 0.5, 0.0, z0 + TILE * 0.5))).friction(0.7).build();
                        let hd = self.world.insert_collider(c, None);
                        // (a stream too narrow for the coarse samples)
                        let deep = f.iter().enumerate().filter(|(_, p)| p.1.is_finite()).max_by(|a, b| (a.1.1 - a.1.0).total_cmp(&(b.1.1 - b.1.0)));
                        let t = self.tiles.get_mut(&k).unwrap();
                        if let Some((n, _)) = deep.filter(|(_, p)| p.1 > p.0 + 0.1 && t.current == DVec3::ZERO) {
                            t.current = current(x0 + (n % (TILE_N + 1)) as f64, z0 + (n / (TILE_N + 1)) as f64);
                        }
                        t.fine = f;
                        t.collider = Some(hd);
                    }
                }
            }
        }
    }

    /// (ground, still water level, current) at a place, from the tiles (None where there is no tile).
    fn surface_at(&self, x: f64, z: f64) -> Option<(f64, f64, DVec3)> {
        let k = tile_of(x, z);
        let t = self.tiles.get(&k)?;
        let (g, w) = t.at(x - k.0 as f64 * TILE, z - k.1 as f64 * TILE);
        Some((g, w, t.current))
    }

    /// Our forces on a body for one step: gravity, buoyancy, drag. Its water is worked out once a frame (`first`).
    fn forces(&mut self, env: &Env, k: usize, h: f64, dt: f64, first: bool, out: &mut Outcome) {
        let s = &self.slots[k];
        let rb = &self.world.bodies[s.body];
        let p = gv(rb.translation());
        let q = gq(rb.rotation());
        let axes = DMat3::from_quat(q);
        let com = p + axes * s.com;
        let v = gv(rb.linvel());
        let w = gv(rb.angvel());
        let sleeping = rb.is_sleeping();
        let half = (axes.x_axis.abs() * s.float.size.x + axes.y_axis.abs() * s.float.size.y + axes.z_axis.abs() * s.float.size.z) * 0.5;
        // the water over it: a plane through the moving surface at four points of its outline
        let mut wet = crate::buoyancy::Wet::default();
        let (mut n, mut flow, mut lift) = (DVec3::Y, DVec3::ZERO, 0.0f64);
        let mut water_h = None;
        if let Some((g, level, current)) = self.surface_at(p.x, p.z) {
            if level.is_finite() && g < level && p.y - half.y < level + 12.0 {
                let depth = level - g;
                let (ax, az) = (half.x.clamp(0.25, 8.0), half.z.clamp(0.25, 8.0));
                let e = [(env.swell)(p.x - ax, p.z, depth, level), (env.swell)(p.x + ax, p.z, depth, level), (env.swell)(p.x, p.z - az, depth, level), (env.swell)(p.x, p.z + az, depth, level)];
                lift = (e[0] + e[1] + e[2] + e[3]) * 0.25;
                n = DVec3::new((e[0] - e[1]) / (2.0 * ax), 1.0, (e[2] - e[3]) / (2.0 * az)).normalize();
                let at = DVec3::new(p.x, level + lift, p.z);
                water_h = Some(at.y);
                flow = current;
                if let Some(last) = s.water_h {
                    flow.y += ((at.y - last) / dt).clamp(-3.0, 3.0);
                }
                wet = s.float.wet(p, &axes, n, n.dot(at));
            }
        }
        let sub = (wet.volume / s.float.volume).clamp(0.0, 1.0);
        let floats = s.mass < WATER_DENSITY * s.float.volume;
        let was = s.submerged;
        let (mass, inertia, shape, size, added0, body) = (s.mass, s.inertia, s.shape, s.size, s.added, s.body);
        let (volume, fsize) = (s.float.volume, s.float.size);
        let (touching, round) = (s.touching, matches!(s.shape, Shape::Sphere | Shape::Cylinder | Shape::Cone));
        {
            let s = &mut self.slots[k];
            s.submerged = sub;
            if first {
                s.water_h = water_h;
            }
        }
        // (a body at rest still lies in the water: a log asleep at the surface reports how deep it floats)
        out.contact.submerged = sub;
        if was == 0.0 && sub > 0.0 {
            out.splash = (flow.y - v.y).max(0.0);
        } else if was > 0.0 && sub == 0.0 {
            out.splash = (flow.y - v.y).min(0.0);
        }
        let rb = &mut self.world.bodies[body];
        if sleeping {
            // (a moving sea or a river does not let what floats on it sleep)
            if sub > 0.0 && floats && (lift.abs() > 0.005 || current_moves(flow)) {
                rb.wake_up(true);
            } else {
                return;
            }
        }
        // The water a body moves out of its way moves with it. It counts as mass (half of what is displaced), and at
        // least as much as keeps the stiff spring of a wide, light thing's buoyancy steady at this step.
        let g = env.g(p.y);
        let want = if wet.volume > 0.0 { (WATER_DENSITY * 0.5 * wet.volume).max(12.0 * wet.area * (h * 60.0).powi(2).max(0.25) - mass) } else { 0.0 };
        let mut added = added0;
        if (want - added0).abs() > 0.1 * (mass + added0) || (want == 0.0) != (added0 == 0.0) {
            added = want;
            let i = DVec3::new(fsize.y * fsize.y + fsize.z * fsize.z, fsize.x * fsize.x + fsize.z * fsize.z, fsize.x * fsize.x + fsize.y * fsize.y) * (want / 12.0);
            let mp = if want > 0.0 { rp::MassProperties::new(rv(self.slots[k].com), want, rv(i)) } else { Default::default() };
            rb.set_additional_mass_properties(mp, false);
            self.slots[k].added = want;
        }
        let m = mass + added;
        let air = air_density(env.air, p.y);
        rb.reset_forces(false);
        rb.reset_torques(false);
        let mut force = DVec3::new(0.0, (air * (volume - wet.volume) - mass) * g, 0.0);
        let mut torque = DVec3::ZERO;
        let mut ang = 0.05;
        if wet.volume > 0.0 {
            // its weight of water, square to the surface: what floats on the side of a wave slides down it
            let f = n * (WATER_DENSITY * wet.volume * g / n.y.max(0.3));
            force += f;
            torque += (wet.center - com).cross(f);
            // 1/2 rho Cd A v^2 against the water where the water is, and the waves it makes at the surface. Taken
            // implicitly at that point, so it slows the motion through the water and can never turn it round
            let arm = wet.center - com;
            let rel = v + w.cross(arm) - flow;
            let speed = rel.length();
            if speed > 1e-6 {
                let dir = rel / speed;
                let a = shape.areas(size.to_array());
                let d = axes.transpose() * dir;
                let area = ((a[0] * d.x).powi(2) + (a[1] * d.y).powi(2) + (a[2] * d.z).powi(2)).sqrt() * sub;
                let ra = axes.transpose() * arm.cross(dir);
                let itot = inertia + DVec3::new(fsize.y * fsize.y + fsize.z * fsize.z, fsize.x * fsize.x + fsize.z * fsize.z, fsize.x * fsize.x + fsize.y * fsize.y) * (added / 12.0);
                let meff = 1.0 / (1.0 / m + (ra * ra / itot.max(DVec3::splat(1e-9))).element_sum());
                let mut rate = 0.5 * WATER_DENSITY * shape.drag_coefficient() * area * speed / meff;
                if sub < 1.0 {
                    rate += 1.2;
                }
                let mut f = -rel * (meff * rate / (1.0 + rate * h));
                if sub < 1.0 {
                    // bobbing sends out waves, which take its energy: a third of critical damping
                    let bob = 0.6 * (WATER_DENSITY * g * wet.area / meff).sqrt();
                    f -= n * (rel.dot(n) * meff * bob / (1.0 + bob * h));
                    ang += 0.3 * bob;
                }
                force += f;
                torque += arm.cross(f);
            }
            // turning in water: slowed by the ends sweeping through it
            let mut l = fsize.to_array();
            l.sort_by(f64::total_cmp);
            ang += sub * (1.2 + 0.2 * WATER_DENSITY * l[2] * l[2] * l[1] / m * w.length());
        }
        // A round thing presses a dent into the ground it rolls on and has to climb out of it all the way.
        let spin = w.length();
        if touching && round && spin > 1e-4 {
            let r = fsize.min_element() * 0.5;
            let t = (ROLLING * mass * g * r).min(inertia.max_element() * spin / h);
            torque -= w / spin * t;
        }
        let mut lin = 0.0;
        if env.drag && air > 0.0 && sub < 1.0 {
            // drag of the air as damping, which rapier applies implicitly
            let speed = v.length();
            if speed > 1e-9 {
                let a = shape.areas(size.to_array());
                let d = axes.transpose() * (v / speed);
                let area = ((a[0] * d.x).powi(2) + (a[1] * d.y).powi(2) + (a[2] * d.z).powi(2)).sqrt();
                lin = 0.5 * air * (1.0 - sub) * shape.drag_coefficient() * area / m * speed;
            }
        }
        rb.add_force(rv(force), false);
        rb.add_torque(rv(torque), false);
        // (looking ahead for hits costs a cast a body: only for those that could pass through something in a step)
        rb.enable_ccd(v.length() * h > 0.2 * fsize.min_element());
        rb.set_linear_damping(lin);
        rb.set_angular_damping(ang);
        for (id, at, f) in &self.loads {
            if *id == self.slots[k].id {
                rb.add_force(rv(*f), true);
                rb.add_torque(rv((*at - com).cross(*f)), true);
            }
        }
    }

    /// Advance by `dt` seconds. `ents` are the dynamic entities given to `sync`, in the same order; their position,
    /// rotation and velocity are written back. Returns what happened to each, in that order.
    pub fn step(&mut self, env: &Env, ents: &mut [&mut Entity], dt: f64) -> Vec<Outcome> {
        let mut out: Vec<Outcome> = vec![Outcome::default(); ents.len()];
        if dt <= 0.0 {
            return out;
        }
        let n = (dt / MAX_STEP - 1e-6).ceil().clamp(1.0, 8.0) as usize;
        let h = dt / n as f64;
        self.times = [0.0; 3];
        self.world.integration_parameters.dt = h;
        self.world.gravity = rp::Vector::ZERO;
        for (id, _, _) in &self.loads {
            if let Some(k) = self.by_id.get(id) {
                self.world.bodies[self.slots[*k].body].wake_up(true);
            }
        }
        let mut before = Vec::with_capacity(self.slots.len());
        for s in self.slots.iter_mut() {
            let rb = &self.world.bodies[s.body];
            before.push(gv(rb.linvel()));
            s.was = (gv(rb.translation()), gq(rb.rotation()));
        }
        for i in 0..n {
            self.time += h;
            let t0 = std::time::Instant::now();
            self.ground_tiles(env, h);
            let t1 = std::time::Instant::now();
            for k in 0..self.slots.len() {
                let o = &mut out[self.slots[k].ent];
                let mut one = *o;
                self.forces(env, k, h, dt, i == 0, &mut one);
                if one.splash == 0.0 {
                    one.splash = o.splash;
                }
                *o = one;
            }
            let t2 = std::time::Instant::now();
            let t = 1.0 / (n - i) as f64;
            for (b, to, _) in self.movers.values() {
                let rb = &mut self.world.bodies[*b];
                let at = gv(rb.translation());
                // (something far away came back: it is put there, not swept across the land)
                if at.distance_squared(*to) > 25.0 {
                    rb.set_translation(rv(*to), false);
                }
                rb.set_next_kinematic_translation(rv(at.lerp(*to, t)));
            }
            self.world.step();
            for (k, d) in [t1 - t0, t2 - t1, t2.elapsed()].into_iter().enumerate() {
                self.times[k] += d.as_secs_f64() * 1000.0;
            }
        }
        self.loads.clear();
        self.tidy();
        // write back
        for (k, s) in self.slots.iter_mut().enumerate() {
            let e = &mut ents[s.ent];
            let o = &mut out[s.ent];
            let rb = &self.world.bodies[s.body];
            let slept = std::mem::replace(&mut s.asleep, rb.is_sleeping());
            o.asleep = s.asleep;
            let p = gv(rb.translation());
            let aabb = self.world.colliders[s.collider].compute_aabb();
            let key = tile_of(p.x, p.z);
            o.contact.on_ground = self.tiles.get(&key).is_some_and(|t| aabb.mins.y <= t.at(p.x - key.0 as f64 * TILE, p.z - key.1 as f64 * TILE).0 + 0.05);
            s.touching = o.contact.on_ground;
            if s.asleep && slept {
                continue;
            }
            let v = if s.asleep { DVec3::ZERO } else { gv(rb.linvel()) };
            e.position = f3(p);
            e.velocity = f3(v);
            e.rotation = euler(gq(rb.rotation()));
            s.pos = e.position;
            s.rot = e.rotation;
            s.vel = e.velocity;
            // a change of direction is a hit; slowing down along the way (sliding turning into
            // rolling, drag) mostly is not
            let b = before[k];
            let along = v.dot(b) / (v.length() * b.length()).max(1e-9);
            o.impact = (v - b).length() * if along > 0.9 { 0.5 } else { 1.0 };
        }
        out
    }

    /// Drop ground tiles, scenery and trunks that no body has been near lately. What a sleeping body lies on is kept:
    /// it must be there when it wakes, and taking it away would wake it.
    fn tidy(&mut self) {
        let now = self.time;
        if now - self.kept < KEEP / 3.0 {
            return;
        }
        self.kept = now;
        for k in 0..self.slots.len() {
            let s = &self.slots[k];
            if !self.world.bodies[s.body].is_sleeping() {
                continue;
            }
            let b = self.world.colliders[s.collider].compute_aabb();
            self.touch_ground(gv(b.mins), gv(b.maxs));
            for k in wood_cells(gv(b.mins), gv(b.maxs)) {
                if let Some(w) = self.wood.get_mut(&k) {
                    w.used = now;
                }
            }
            for p in self.world.narrow_phase.contact_pairs_with(self.slots[k].collider) {
                let other = if p.collider1 == self.slots[k].collider { p.collider2 } else { p.collider1 };
                // (static colliders have no body; which of the maps this one is in is found below)
                if self.world.colliders.get(other).is_some_and(|c| c.parent().is_none()) {
                    if let Some(s) = self.statics.values_mut().find(|s| s.collider == other) {
                        s.used = now;
                    }
                }
            }
        }
        let mut drop = vec![];
        self.tiles.retain(|_, t| {
            let keep = now - t.used <= KEEP;
            if !keep {
                drop.extend(t.collider);
            }
            keep
        });
        self.statics.retain(|_, s| {
            let keep = now - s.used <= KEEP;
            if !keep {
                drop.push(s.collider);
            }
            keep
        });
        let cells = self.wood.len();
        self.wood.retain(|_, w| now - w.used <= KEEP);
        if self.wood.len() != cells {
            // (what stands on an edge belongs to several squares)
            let held: std::collections::HashSet<(i64, i64)> = self.wood.values().flat_map(|w| w.keys.iter().copied()).collect();
            self.trunks.retain(|k, h| {
                let keep = held.contains(k);
                if !keep {
                    drop.push(*h);
                }
                keep
            });
        }
        for h in drop {
            self.world.colliders.remove(h, &mut self.world.islands, &mut self.world.bodies, &mut self.world.soft_bodies, false);
        }
    }

    // -------------------------------------------------------------- cars and trees (coupling.rs)

    /// The bodies in reach of the box `lo`..`hi`, as a solver with smaller steps sees them during a frame of
    /// `dt` seconds: where they were when it began, and how they moved in it. (`dt` 0: where they are now.)
    pub fn proxies(&self, lo: DVec3, hi: DVec3, dt: f64) -> Vec<Proxy> {
        let aabb = rp::Aabb::new(rv(lo), rv(hi));
        let mut out = vec![];
        for (h, c) in self.world.intersect_aabb_conservative(aabb, rp::QueryFilter::only_dynamic()) {
            let Some(&k) = self.by_id.get(&(c.user_data as u32)) else { continue };
            let s = &self.slots[k];
            if s.collider != h {
                continue;
            }
            let rb = &self.world.bodies[s.body];
            let (p1, q1) = (gv(rb.translation()), gq(rb.rotation()));
            let (p0, q0) = if dt > 0.0 { s.was } else { (p1, q1) };
            let axes = DMat3::from_quat(q0);
            let mut p = Proxy::fixed(What::Body(s.id), s.solids.iter().map(|x| x.placed(p0, axes)).collect(), s.friction);
            p.com = p0 + axes * s.com;
            p.v = gv(rb.linvel());
            p.w = gv(rb.angvel());
            p.im = 1.0 / (s.mass + s.added);
            if !s.sig.upright {
                p.iinv = axes * s.iinv * axes.transpose() * (s.mass / (s.mass + s.added));
            }
            p.asleep = rb.is_sleeping();
            if dt <= 0.0 {
                out.push(p);
                continue;
            }
            p.drift = (p1 + DMat3::from_quat(q1) * s.com - p.com) / dt;
            let mut dq = q1 * q0.inverse();
            if dq.w < 0.0 {
                dq = -dq;
            }
            p.turn = dq.to_scaled_axis() / dt;
            // what it rests against
            for pair in self.world.contact_pairs_with(s.collider) {
                let first = pair.collider1 == s.collider;
                let other = if first { pair.collider2 } else { pair.collider1 };
                if self.world.colliders.get(other).is_none_or(|c| c.parent().is_some()) {
                    continue;
                }
                for m in pair.manifolds() {
                    let n = gv(m.data.normal) * if first { -1.0 } else { 1.0 };
                    for c in &m.data.solver_contacts {
                        if p.blocks.len() < 8 && c.dist < 0.01 {
                            // (the anchor on the side without a body is a place in the world)
                            let at = gv(if first { c.anchor2 } else { c.anchor1 });
                            p.blocks.push((at - (p1 - p0), n));
                        }
                    }
                }
            }
            out.push(p);
        }
        out
    }

    /// Give a body what a frame of pushes did to it: its new velocity, and the way it moved because of them (as far
    /// as nothing solid is in it). Writes the entity too.
    pub fn settle(&mut self, p: &Proxy, entity: Option<&mut Entity>) {
        let What::Body(id) = p.what else { return };
        let Some(&k) = self.by_id.get(&id) else { return };
        if p.asleep && p.dv.length_squared() < 4e-4 && p.dw.length_squared() < 4e-3 {
            return;
        }
        let s = &mut self.slots[k];
        let rb = &mut self.world.bodies[s.body];
        rb.wake_up(true);
        rb.set_linvel(rv(gv(rb.linvel()) + p.dv), true);
        rb.set_angvel(rv(gv(rb.angvel()) + p.dw), true);
        let far = p.dx.length();
        let mut dx = p.dx;
        let pos = *rb.position();
        if far > 1e-6 {
            // (the way may be blocked: a car shoves a crate at a wall)
            if far > 0.02 {
                let shape = self.world.colliders[s.collider].shared_shape().clone();
                let opt = rapier3d_f64::parry::query::ShapeCastOptions { max_time_of_impact: 1.0, target_distance: 0.0, stop_at_penetration: false, compute_impact_geometry_on_penetration: false };
                if let Some((_, hit)) = self.world.cast_shape(&pos, rv(p.dx), &*shape, opt, rp::QueryFilter::only_fixed()) {
                    dx *= hit.time_of_impact.clamp(0.0, 1.0);
                }
            }
        }
        let rb = &mut self.world.bodies[s.body];
        let q = (DQuat::from_scaled_axis(p.dturn) * gq(rb.rotation())).normalize();
        let com = gv(rb.translation()) + gq(rb.rotation()) * s.com + dx;
        let at = com - q * s.com;
        rb.set_translation(rv(at), true);
        rb.set_rotation(rq(q), true);
        s.asleep = false;
        if let Some(e) = entity.filter(|e| e.id == id) {
            e.position = f3(at);
            e.rotation = euler(q);
            e.velocity = f3(gv(rb.linvel()));
            s.pos = e.position;
            s.rot = e.rotation;
            s.vel = e.velocity;
        }
    }
}

fn current_moves(v: DVec3) -> bool {
    v.x.hypot(v.z) > 0.05
}

/// The box a body may reach soon: its own, along its motion, and a metre round it.
fn reach_box(lo: DVec3, hi: DVec3, ahead: DVec3) -> (DVec3, DVec3) {
    (lo.min(lo + ahead) - 1.0, hi.max(hi + ahead) + 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: f64 = 6.371e6;
    const GM: f64 = 9.81 * R * R;

    type Surface = Box<dyn Fn(f64, f64) -> (f64, f64) + Sync>;

    fn sf(ground: impl Fn(f64, f64) -> f64 + Sync + 'static, sea: Option<f64>) -> Surface {
        Box::new(move |x, z| (ground(x, z), sea.unwrap_or(f64::NEG_INFINITY)))
    }

    fn env(surface: &Surface) -> Env<'_> {
        Env { surface: &**surface, current: &|_, _| DVec3::ZERO, swell: &|_, _, _, _| 0.0, gm: GM, radius: R, air: 0.0, drag: true, terrain_version: 1 }
    }

    fn ent(id: u32, mesh: &str, material: &str, pos: [f32; 3]) -> Entity {
        Entity { id, mesh: mesh.into(), material: material.into(), position: pos, dynamic: true, ..Default::default() }
    }

    fn run(sim: &mut Sim, env: &Env, ents: &mut [Entity], seconds: f64) -> Vec<Outcome> {
        let mut last = vec![];
        for _ in 0..(seconds * 60.0) as usize {
            {
                let refs: Vec<&Entity> = ents.iter().collect();
                sim.sync(&refs);
            }
            let mut refs: Vec<&mut Entity> = ents.iter_mut().collect();
            last = sim.step(env, &mut refs, 1.0 / 60.0);
        }
        last
    }

    #[test]
    fn a_dropped_box_lands_and_rests_on_the_ground() {
        let flat = |_: f64, _: f64| 10.0;
        let s = sf(flat, None);
        let env = env(&s);
        let mut sim = Sim::default();
        let mut e = [ent(1, "cube", "wood", [3.0, 20.0, -5.0])];
        let o = run(&mut sim, &env, &mut e, 4.0);
        assert!((e[0].position[1] - 10.5).abs() < 0.05, "rests on the ground: {:?}", e[0].position);
        assert!(o[0].contact.on_ground);
        assert!(e[0].velocity.iter().all(|v| v.abs() < 0.05), "{:?}", e[0].velocity);
    }

    /// Every square of land is looked up once, however many bodies are over it; what is found there holds things up,
    /// and is dropped when nothing has been about for a while.
    #[test]
    fn things_land_on_the_stones_of_the_land() {
        let flat = sf(|_, _| 0.0, None);
        let env = env(&flat);
        let mut sim = Sim::default();
        let stone = crate::stones::test_boulder(DVec3::new(8.0, 0.0, 8.0), 1.0);
        let top = stone.solid.top_at(8.0, 8.0, 10.0).unwrap().0;
        let mut e = [ent(1, "cube", "stone", [8.0, 3.0 + top as f32, 8.0]), ent(2, "cube", "stone", [4.0, 0.6, 4.0])];
        run(&mut sim, &env, &mut e, 1.0 / 60.0);
        let land = sim.bare_land();
        assert_eq!(land.iter().map(|l| l.0).collect::<Vec<_>>(), [(0, 0)], "one square for both");
        sim.add_wood(land[0].0, &[Trunk { base: DVec3::new(2.0, 0.0, 12.0), radius: 0.2, height: 10.0 }], &[stone]);
        assert!(sim.bare_land().is_empty() && sim.trunks.len() == 2);
        run(&mut sim, &env, &mut e, 0.75);
        let y = e[0].position[1] as f64;
        assert!(y > top + 0.3 || (e[0].position[0] - 8.0).hypot(e[0].position[2] - 8.0) > 1.0, "it fell into the stone: {:?}, top {top:.2}", e[0].position);
        // both go far away: the stone and the tree are forgotten
        for (i, x) in e.iter_mut().enumerate() {
            x.position = [500.0 + 9.0 * i as f32, 0.6, 500.0];
        }
        run(&mut sim, &env, &mut e, KEEP * 2.0);
        assert!(sim.trunks.is_empty() && sim.wood.is_empty(), "{} left", sim.trunks.len());
    }

    #[test]
    fn a_body_that_met_a_nan_is_built_again() {
        let flat = sf(|_, _| 0.0, None);
        let env = env(&flat);
        let mut sim = Sim::default();
        let mut e = [ent(1, "cube", "wood", [0.0, 5.0, 0.0])];
        run(&mut sim, &env, &mut e, 0.1);
        e[0].velocity = [f32::NAN, 0.0, 0.0];
        e[0].sanitize_transform();
        run(&mut sim, &env, &mut e, 3.0);
        assert!((e[0].position[1] - 0.5).abs() < 0.05, "{:?}", e[0].position);
    }

    #[test]
    fn falling_in_a_vacuum_is_half_g_t_squared() {
        let far = |_: f64, _: f64| -10_000.0;
        let s = sf(far, None);
        let env = env(&s);
        let mut sim = Sim::default();
        let mut e = [ent(1, "sphere", "stone", [0.0, 1000.0, 0.0])];
        run(&mut sim, &env, &mut e, 2.0);
        let fell = 1000.0 - e[0].position[1] as f64;
        assert!((fell - 0.5 * 9.81 * 4.0).abs() < 0.3, "fell {fell}");
    }

    #[test]
    fn a_box_on_a_steep_slope_tumbles_or_slides_down() {
        // 40 degree slope falling towards +x
        let slope = |x: f64, _: f64| -x * 0.84;
        let s = sf(slope, None);
        let env = env(&s);
        let mut sim = Sim::default();
        let mut e = [ent(1, "cube", "stone", [0.0, 1.5, 0.0])];
        run(&mut sim, &env, &mut e, 3.0);
        assert!(e[0].position[0] > 3.0, "went downhill: {:?}", e[0].position);
    }

    #[test]
    fn a_falling_box_knocks_another_and_they_stack_or_scatter() {
        let flat = |_: f64, _: f64| 0.0;
        let s = sf(flat, None);
        let env = env(&s);
        let mut sim = Sim::default();
        // one box sits on another: the top one must rest on it, not fall through
        let mut e = [ent(1, "cube", "wood", [0.0, 0.5, 0.0]), ent(2, "cube", "wood", [0.0, 3.0, 0.0])];
        run(&mut sim, &env, &mut e, 4.0);
        assert!((e[1].position[1] - 1.5).abs() < 0.1, "stacked: {:?}", e[1].position);
        // a sphere rolled into the stack moves it
        let mut e2 = [e[0].clone(), e[1].clone(), Entity { velocity: [12.0, 0.0, 0.0], ..ent(3, "sphere", "iron", [-6.0, 0.5, 0.0]) }];
        run(&mut sim, &env, &mut e2, 3.0);
        assert!(e2[0].position[0] > 0.2 || e2[1].position[0] > 0.2, "the stack was hit: {:?} {:?}", e2[0].position, e2[1].position);
    }

    #[test]
    fn wood_floats_and_stone_sinks() {
        let deep = |_: f64, _: f64| -20.0;
        let s = sf(deep, Some(0.0));
        let env = env(&s);
        let mut sim = Sim::default();
        let mut e = [ent(1, "cube", "wood", [0.0, 2.0, 0.0]), ent(2, "cube", "stone", [5.0, 2.0, 0.0])];
        run(&mut sim, &env, &mut e, 8.0);
        // wood (650 kg/m^3) floats with about 65% under water
        let y = e[0].position[1];
        assert!(y > -0.3 && y < 0.1, "wood floats at {y}");
        assert!(e[1].position[1] < -18.0, "stone sinks to the bottom: {:?}", e[1].position);
    }

    #[test]
    fn moving_an_entity_from_outside_teleports_it_and_rotations_round_trip() {
        let flat = |_: f64, _: f64| 0.0;
        let s = sf(flat, None);
        let env = env(&s);
        let mut sim = Sim::default();
        let mut e = [ent(1, "cube", "wood", [0.0, 0.5, 0.0])];
        run(&mut sim, &env, &mut e, 1.0);
        e[0].position = [50.0, 5.0, 50.0];
        run(&mut sim, &env, &mut e, 2.0);
        assert!((e[0].position[0] - 50.0).abs() < 0.5 && e[0].position[1] < 1.0, "{:?}", e[0].position);
        let r = [30.0, 20.0, -10.0];
        let back = euler(quat(r));
        for i in 0..3 {
            assert!((back[i] - r[i]).abs() < 1e-3, "{back:?}");
        }
        // removed entities leave the simulation
        let refs: Vec<&Entity> = vec![];
        sim.sync(&refs);
        assert_eq!(sim.bodies(), 0);
    }

    #[test]
    fn the_player_pushes_a_box() {
        let flat = |_: f64, _: f64| 0.0;
        let s = sf(flat, None);
        let env = env(&s);
        let mut sim = Sim::default();
        let mut e = [ent(1, "cube", "wood", [1.0, 0.5, 0.0])];
        run(&mut sim, &env, &mut e, 0.5);
        for k in 0..120 {
            sim.set_player(Some(DVec3::new(-1.0 + k as f64 * 0.03, 0.0, 0.0)), 1.8, false);
            let refs: Vec<&Entity> = e.iter().collect();
            sim.sync(&refs);
            let mut refs: Vec<&mut Entity> = e.iter_mut().collect();
            sim.step(&env, &mut refs, 1.0 / 60.0);
        }
        assert!(e[0].position[0] > 2.0, "pushed: {:?}", e[0].position);
    }

    /// Deep water at height 0 with waves `swell` and a current.
    fn at_sea(ents: &mut [Entity], seconds: f64, swell: &dyn Fn(f64, f64, f64) -> f64, current: DVec3, mut each: impl FnMut(f64, &[Entity], &[Outcome])) -> Vec<Outcome> {
        let s = sf(|_, _| -30.0, Some(0.0));
        let mut sim = Sim::default();
        let mut last = vec![];
        for k in 0..(seconds * 60.0) as usize {
            let t = k as f64 / 60.0;
            let w = |x: f64, z: f64, _: f64, _: f64| swell(x, z, t);
            let cur = move |_: f64, _: f64| current;
            let e = Env { swell: &w, current: &cur, ..env(&s) };
            sim.sync(&ents.iter().collect::<Vec<_>>());
            last = sim.step(&e, &mut ents.iter_mut().collect::<Vec<_>>(), 1.0 / 60.0);
            each(t, ents, &last);
        }
        last
    }

    fn up_of(e: &Entity) -> DVec3 {
        quat(e.rotation) * DVec3::Y
    }

    /// The centre of the displaced water rights what floats: a log lies down, a tall box falls over, a flat one stays flat.
    #[test]
    fn floating_things_find_their_balance() {
        let mut log = ent(1, "cylinder", "wood", [0.0, 0.0, 0.0]);
        (log.scale, log.rotation) = ([0.5, 4.0, 0.5], [0.0, 3.0, 0.0]);
        let mut tall = ent(2, "cube", "wood", [10.0, 0.0, 0.0]);
        (tall.scale, tall.rotation) = ([0.6, 3.0, 0.8], [0.0, 0.0, 2.0]);
        let mut flat = ent(3, "cube", "wood", [20.0, 0.0, 0.0]);
        (flat.scale, flat.rotation) = ([3.0, 0.5, 3.0], [0.0, 25.0, 10.0]);
        let mut e = vec![log, tall, flat];
        let o = at_sea(&mut e, 40.0, &|_, _, _| 0.0, DVec3::ZERO, |_, _, _| {});
        println!("log {:.3} tall {:.3} flat {:.3}; submerged {:?}, asleep {:?}", up_of(&e[0]).y, up_of(&e[1]).y, up_of(&e[2]).y, o.iter().map(|o| o.contact.submerged).collect::<Vec<_>>(), o.iter().map(|o| o.asleep).collect::<Vec<_>>());
        assert!(up_of(&e[0]).y.abs() < 0.03, "the log lies: {}", up_of(&e[0]));
        assert!(up_of(&e[1]).y.abs() < 0.05, "the tall box fell over: {}", up_of(&e[1]));
        assert!(up_of(&e[2]).y > 0.999, "the raft is level: {}", up_of(&e[2]));
        for (x, o) in e.iter().zip(&o) {
            // Archimedes: it floats as deep as it is heavy
            let want = mass_props(x).density / WATER_DENSITY;
            assert!((o.contact.submerged - want).abs() < 0.03, "{}: {} against {want}", x.id, o.contact.submerged);
            assert!(o.asleep, "{} came to rest", x.id);
        }
    }

    /// A raft with a load off its middle carries it, tilted towards it.
    #[test]
    fn a_raft_tilts_under_its_load() {
        let tilt = |at: f32| {
            let mut raft = ent(1, "cube", "wood", [0.0, 0.0, 0.0]);
            raft.scale = [4.0, 0.5, 4.0];
            let mut load = ent(2, "cube", "stone", [at, 0.6, 0.0]);
            (load.scale, load.mass, load.friction) = ([0.6; 3], 400.0, Some(0.9));
            let mut e = vec![raft, load];
            at_sea(&mut e, 25.0, &|_, _, _| 0.0, DVec3::ZERO, |_, _, _| {});
            assert!(e[1].position[1] > 0.1, "the load is still aboard: {:?}", e[1].position);
            // positive: down at +x
            (up_of(&e[0]).x.asin().to_degrees(), (e[1].position[0] - e[0].position[0]) as f64)
        };
        let (level, (side, x)) = (tilt(0.0).0, tilt(1.0));
        // the righting moment of the waterline: rho g I = 1000 g 4^4/12 against 400 g x
        let want = (400.0 * x / (WATER_DENSITY * 4f64.powi(4) / 12.0)).atan().to_degrees();
        println!("level {level:.2} deg, loaded {side:.2} deg (about {want:.2})");
        assert!(level.abs() < 0.2 && (side - want).abs() < 0.35 * want, "{level} {side} {want}");
    }

    /// Foam and waterlogged wood, thimbles and barges: all settle at their depth, none are flung about.
    #[test]
    fn light_and_heavy_things_float_quietly() {
        let mut e = vec![];
        for (i, (density, scale)) in [(15.0f32, [1.0f32, 0.2, 1.0]), (15.0, [0.1; 3]), (30.0, [4.0, 0.3, 4.0]), (995.0, [1.0; 3]), (500.0, [0.05; 3]), (400.0, [12.0, 2.0, 5.0]), (7800.0, [0.3; 3])].into_iter().enumerate() {
            let mut x = ent(i as u32 + 1, "cube", "wood", [i as f32 * 20.0, 1.0, 0.0]);
            (x.density, x.scale, x.rotation) = (density, scale, [0.0, 5.0, 3.0]);
            e.push(x);
        }
        let mut worst = 0.0f32;
        let o = at_sea(&mut e, 60.0, &|_, _, _| 0.0, DVec3::ZERO, |t, e, _| {
            if t > 15.0 {
                worst = e[..6].iter().map(|x| glam::Vec3::from(x.velocity).length()).fold(worst, f32::max);
            }
        });
        for (x, o) in e.iter().zip(&o).take(6) {
            let want = x.density as f64 / WATER_DENSITY;
            println!("{:?} {} kg/m3: under {:.3} at {:.2} m, asleep {}", x.scale, x.density, o.contact.submerged, x.position[1], o.asleep);
            assert!((o.contact.submerged - want).abs() < 0.03, "{} against {want}", o.contact.submerged);
        }
        println!("fastest after 15 s: {worst:.3} m/s");
        assert!(worst < 0.25 && o[..6].iter().filter(|o| o.asleep).count() >= 5);
        assert!(e[6].position[1] < -29.0, "iron sinks to the bed");
    }

    /// In waves a boat-sized box pitches with the slope of the water and stays near its surface; a river carries it
    /// along at its own speed.
    #[test]
    fn waves_pitch_it_and_a_river_carries_it() {
        let (len, period) = (24.0f64, 4.0f64);
        let wave = move |x: f64, _: f64, t: f64| 0.6 * (std::f64::consts::TAU * (x / len - t / period)).sin();
        let mut b = ent(1, "cube", "wood", [0.0, 0.1, 0.0]);
        b.scale = [5.0, 0.8, 2.0];
        let mut e = vec![b];
        let (mut most, mut off) = (0.0f64, 0.0f64);
        at_sea(&mut e, 30.0, &wave, DVec3::ZERO, |t, e, _| {
            if t > 5.0 {
                most = most.max(up_of(&e[0]).x.abs());
                off = off.max((e[0].position[1] as f64 - wave(e[0].position[0] as f64, 0.0, t)).abs());
            }
        });
        println!("pitches up to {:.1} deg, {off:.2} m from the surface at most", most.asin().to_degrees());
        assert!(most.asin().to_degrees() > 4.0 && most.asin().to_degrees() < 25.0 && off < 0.6);
        let mut b = ent(1, "cube", "wood", [0.0, 0.1, 0.0]);
        b.scale = [2.0, 0.5, 2.0];
        let mut e = vec![b];
        at_sea(&mut e, 20.0, &|_, _, _| 0.0, DVec3::new(1.5, 0.0, 0.0), |_, _, _| {});
        println!("in a current of 1.5 m/s: {:?} at {:?}", e[0].velocity, e[0].position);
        assert!((e[0].velocity[0] - 1.5).abs() < 0.15 && e[0].position[0] > 20.0);
    }

    /// Falling into water is reported once, with the speed it went in at.
    #[test]
    fn a_fall_into_water_splashes_once() {
        let mut e = vec![ent(1, "cube", "wood", [0.0, 5.0, 0.0])];
        let mut s = vec![];
        at_sea(&mut e, 6.0, &|_, _, _| 0.0, DVec3::ZERO, |_, _, o| {
            if o[0].splash > 1.0 {
                s.push(o[0].splash);
            }
        });
        println!("splashes {s:?}");
        assert!(s.len() == 1 && (s[0] - (2.0 * 9.81 * 4.5f64).sqrt()).abs() < 0.8, "{s:?}");
    }

    /// Cost of many bodies on the real procedural terrain: scattered, and in stacks of ten.
    /// `cargo test bench_rigid -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_rigid_bodies() {
        let (t, b) = crate::procgen::preset("earthlike", 320_000.0).unwrap();
        let data = crate::procgen::BodyData::compile("t", 320_000.0, 1337, &t, &b).unwrap();
        let site = crate::universe::Site::new(0, 320_000.0, 4.0, 60.0);
        let real: Surface = Box::new(move |x: f64, z: f64| {
            let (g, w) = data.height_water_dir(site.dir(x, z), crate::procgen::Stamps::none());
            (g as f64, w as f64)
        });
        let flat = sf(|_, _| 10.0, None);
        for (name, n, stacked) in [("scattered on terrain", 500usize, false), ("scattered on terrain", 2000, false), ("stacks of ten", 500, true), ("stacks of ten", 2000, true)] {
            let s = if stacked { &flat } else { &real };
            let ground = |x: f64, z: f64| s(x, z).0;
            let env = env(s);
            let mut sim = Sim::default();
            let mut e: Vec<Entity> = (0..n)
                .map(|i| {
                    let mesh = if stacked { "cube" } else { ["cube", "sphere", "cylinder"][i % 3] };
                    let (x, y, z) = if stacked { ((i / 10 % 20) as f64 * 3.0, 0.5 + (i % 10) as f64, (i / 200) as f64 * 3.0) } else { ((i % 40) as f64 * 5.0, 2.0, (i / 40) as f64 * 5.0) };
                    ent(i as u32 + 1, mesh, "wood", [x as f32, (ground(x, z) + y) as f32, z as f32])
                })
                .collect();
            let mut worst = 0.0f64;
            let mut line = vec![];
            for (what, frames) in [("first second", 60), ("next 9 s", 540), ("then", 120)] {
                let (mut ts, mut tt) = (0.0, 0.0);
                let mut parts = [0.0; 3];
                for _ in 0..frames {
                    let t0 = std::time::Instant::now();
                    {
                        let refs: Vec<&Entity> = e.iter().collect();
                        sim.sync(&refs);
                    }
                    let t1 = t0.elapsed().as_secs_f64() * 1e3;
                    let mut refs: Vec<&mut Entity> = e.iter_mut().collect();
                    sim.step(&env, &mut refs, 1.0 / 60.0);
                    for k in 0..3 {
                        parts[k] += sim.times[k] / frames as f64;
                    }
                    let t2 = t0.elapsed().as_secs_f64() * 1e3;
                    ts += t1;
                    tt += t2;
                    worst = worst.max(t2);
                }
                line.push(format!("{what}: {:.2} ms (sync {:.2})", tt / frames as f64, ts / frames as f64));
                let awake: Vec<usize> = (0..n).filter(|i| !sim.slots[*i].asleep).collect();
                let fast = awake.iter().map(|i| glam::Vec3::from(e[*i].velocity).length()).sum::<f32>() / awake.len().max(1) as f32;
                let by = [0, 1, 2].map(|m| awake.iter().filter(|i| *i % 3 == m).count());
                println!("   {what}: ground {:.2} forces {:.2} rapier {:.2} ms; awake {} (by mesh {by:?}), {fast:.2} m/s, {:?}", parts[0], parts[1], parts[2], awake.len(), sim.stats());
            }
            println!("{n} {name}: {}, worst frame {worst:.1} ms", line.join(", "));
        }
    }
}
