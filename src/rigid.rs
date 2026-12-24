//! Rigid bodies with rotation and contacts (rapier3d), for entities with `dynamic: true`.
//!
//! One simulation per celestial body, in that body's site frame (metres, +Y up). Rapier does the
//! collisions: dynamic entities tumble, stack and knock each other over, and hit static entities,
//! tree trunks, the player and the ground. The forces are ours (physics.rs): gravity from the body's
//! mass and the height, buoyancy from the displaced water or air, and quadratic drag.
//!
//! The ground is not one huge mesh: small heightfield tiles are built from the terrain around the
//! bodies that are awake and dropped when no body has used them for a while.

use crate::physics::{air_density, mass_props, material, shape_of, Contact, Shape, WATER_DENSITY};
use crate::scene::Entity;
use glam::{DQuat, DVec3, EulerRot};
use rapier3d_f64::prelude as rp;
use rapier3d_f64::prelude::{ColliderBuilder, ColliderHandle, PhysicsWorld, RigidBodyBuilder, RigidBodyHandle};
use std::collections::{HashMap, HashSet};

/// Ground tiles are this many metres across, sampled every metre.
const TILE: f64 = 16.0;
const TILE_N: usize = 16;
/// Seconds an unused ground tile or tree trunk is kept.
const KEEP: f64 = 3.0;
/// The longest physics step; longer frames are split.
const MAX_STEP: f64 = 1.0 / 60.0;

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

/// Where a simulation is: the ground, the water and the air of one body.
pub struct Env<'a> {
    /// ground height above the datum at site (x, z)
    pub ground: &'a dyn Fn(f64, f64) -> f64,
    pub sea_level: Option<f64>,
    /// how far the swell and the surf lift the sea at site (x, z) where the still water is `depth` metres deep
    /// (`swell::offset`)
    pub swell: &'a dyn Fn(f64, f64, f64) -> f64,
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
}

struct Slot {
    body: RigidBodyHandle,
    collider: ColliderHandle,
    /// what the collider was built from: rebuild when it changes
    sig: u64,
    /// what we last wrote to the entity: anything else came from outside (a tool or a script)
    pos: [f32; 3],
    rot: [f32; 3],
    vel: [f32; 3],
    /// where trees were last looked up for this body
    trees_at: Option<DVec3>,
    seen: bool,
}

#[derive(Default)]
pub struct Sim {
    world: PhysicsWorld,
    slots: HashMap<u32, Slot>,
    statics: HashMap<u32, (ColliderHandle, u64)>,
    tiles: HashMap<(i64, i64), (ColliderHandle, usize, f64)>,
    trunks: HashMap<(i64, i64), (ColliderHandle, f64)>,
    player: Option<(RigidBodyHandle, ColliderHandle)>,
    time: f64,
    /// the destruction state the trunks were taken from
    pub tree_version: usize,
}

/// Collider for an entity's mesh and scale, centred on its position.
fn shape_collider(e: &Entity) -> ColliderBuilder {
    let s = [(e.scale[0] as f64).abs().max(0.01), (e.scale[1] as f64).abs().max(0.01), (e.scale[2] as f64).abs().max(0.01)];
    match shape_of(&e.mesh) {
        Shape::Sphere => ColliderBuilder::ball((s[0] + s[1] + s[2]) / 6.0),
        Shape::Cylinder if e.mesh == "capsule" => {
            let r = s[0].max(s[2]) * 0.5;
            ColliderBuilder::capsule_y((s[1] * 0.5 - r).max(0.01), r)
        }
        Shape::Cylinder => ColliderBuilder::cylinder(s[1] * 0.5, s[0].max(s[2]) * 0.5),
        Shape::Cone => ColliderBuilder::cone(s[1] * 0.5, s[0].max(s[2]) * 0.5),
        Shape::Plane => ColliderBuilder::cuboid(s[0] * 0.5, 0.005, s[2] * 0.5),
        Shape::Box | Shape::Other => ColliderBuilder::cuboid(s[0] * 0.5, s[1] * 0.5, s[2] * 0.5),
    }
}

/// A static collider for an entity whose centre is at `p` (site frame), turned like the entity (rag dolls).
pub(crate) fn collider_at(e: &Entity, p: DVec3) -> rp::Collider {
    let mut c = shape_collider(e).translation(rv(p)).friction(0.8).build();
    c.set_rotation(rq(quat(e.rotation)));
    c
}

/// Cast a ray straight down at site (x, z) from height `top` through `depth` metres onto an entity's
/// collider (the shape the physics gives it) standing at `pos`. Returns the height and normal of the hit
/// (foot IK stands feet on props and other entities with this).
pub fn ray_down(e: &Entity, pos: DVec3, x: f64, z: f64, top: f64, depth: f64) -> Option<(f64, DVec3)> {
    let mut c = shape_collider(e).translation(rv(pos)).build();
    c.set_rotation(rq(quat(e.rotation)));
    let ray = rp::Ray::new(rv(DVec3::new(x, top, z)), rv(DVec3::NEG_Y));
    let hit = rapier3d_f64::parry::query::RayCast::cast_ray_and_get_normal(c.shape(), c.position(), &ray, depth, true)?;
    Some((top - hit.time_of_impact, gv(hit.normal).normalize_or(DVec3::Y)))
}

/// What a body was built from, as a hash (made for every body every step).
fn signature(e: &Entity) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&e.mesh, e.scale.map(f32::to_bits), &e.material, e.density.to_bits(), e.mass.to_bits(), e.restitution.map(f32::to_bits), e.friction.map(f32::to_bits), e.upright).hash(&mut h);
    h.finish()
}

fn static_signature(e: &Entity, p: DVec3) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&e.mesh, p.to_array().map(f64::to_bits), e.rotation.map(f32::to_bits), e.scale.map(f32::to_bits)).hash(&mut h);
    h.finish()
}

fn euler(q: DQuat) -> [f32; 3] {
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    [y.to_degrees() as f32, x.to_degrees() as f32, z.to_degrees() as f32]
}

fn quat(r: [f32; 3]) -> DQuat {
    DQuat::from_euler(EulerRot::YXZ, (r[0] as f64).to_radians(), (r[1] as f64).to_radians(), (r[2] as f64).to_radians())
}

/// Lowest point of the entity's shape below its centre, given its rotation (for water and resting).
fn half_height(e: &Entity, rot: DQuat) -> f64 {
    let s = DVec3::new(e.scale[0] as f64, e.scale[1] as f64, e.scale[2] as f64).abs() * 0.5;
    if shape_of(&e.mesh) == Shape::Sphere {
        return (s.x + s.y + s.z) / 3.0;
    }
    let up = rot.inverse() * DVec3::Y;
    (up.x.abs() * s.x + up.y.abs() * s.y + up.z.abs() * s.z).max(0.005)
}

impl Sim {
    #[cfg(test)]
    pub fn bodies(&self) -> usize {
        self.slots.len()
    }

    fn add_body(&mut self, e: &Entity) -> Slot {
        let m = mass_props(e);
        let mat = material(m.material).unwrap();
        let rot = quat(e.rotation);
        let mut b = RigidBodyBuilder::dynamic()
            .translation(rv(DVec3::new(e.position[0] as f64, e.position[1] as f64, e.position[2] as f64)))
            .linvel(rv(DVec3::new(e.velocity[0] as f64, e.velocity[1] as f64, e.velocity[2] as f64)))
            .ccd_enabled(true)
            .gravity_scale(0.0);
        if e.upright {
            b = b.lock_rotations();
        }
        let mut rb = b.build();
        rb.set_rotation(rq(rot), false);
        let body = self.world.insert_body(rb);
        let c = shape_collider(e)
            .mass(m.mass.max(1e-6))
            .restitution(e.restitution.map(|r| r as f64).unwrap_or(mat.restitution).clamp(0.0, 1.0))
            .friction(e.friction.map(|r| r as f64).unwrap_or(mat.friction).clamp(0.0, 10.0))
            .build();
        let collider = self.world.insert_collider(c, Some(body));
        Slot { body, collider, sig: signature(e), pos: e.position, rot: e.rotation, vel: e.velocity, trees_at: None, seen: true }
    }

    /// Bring the simulation in line with the entities: new dynamic ones, removed ones, and ones moved
    /// or pushed from outside since the last step. `statics` are entities with colliders that do not move,
    /// with where their centres are (an entity snapped to the ground keeps only its height above it).
    pub fn sync(&mut self, dynamic: &[&Entity], statics: &[(&Entity, DVec3)]) {
        for s in self.slots.values_mut() {
            s.seen = false;
        }
        for e in dynamic {
            let sig = signature(e);
            // (rapier switches a body off for good when it meets a NaN: build it again)
            if self.slots.get(&e.id).is_some_and(|s| s.sig != sig || !self.world.bodies[s.body].is_enabled()) {
                let s = self.slots.remove(&e.id).unwrap();
                self.world.remove_body(s.body);
            }
            if !self.slots.contains_key(&e.id) {
                let s = self.add_body(e);
                self.slots.insert(e.id, s);
                continue;
            }
            let s = self.slots.get_mut(&e.id).unwrap();
            s.seen = true;
            let rb = &mut self.world.bodies[s.body];
            if e.position != s.pos {
                rb.set_translation(rv(DVec3::new(e.position[0] as f64, e.position[1] as f64, e.position[2] as f64)), true);
                s.pos = e.position;
                s.trees_at = None;
            }
            if e.rotation != s.rot {
                rb.set_rotation(rq(quat(e.rotation)), true);
                s.rot = e.rotation;
            }
            if e.velocity != s.vel {
                rb.set_linvel(rv(DVec3::new(e.velocity[0] as f64, e.velocity[1] as f64, e.velocity[2] as f64)), true);
                s.vel = e.velocity;
            }
        }
        let gone: Vec<u32> = self.slots.iter().filter(|(_, s)| !s.seen).map(|(id, _)| *id).collect();
        for id in gone {
            let s = self.slots.remove(&id).unwrap();
            self.world.remove_body(s.body);
        }
        // static colliders
        let mut keep = HashSet::new();
        for (e, p) in statics {
            keep.insert(e.id);
            let sig = static_signature(e, *p);
            if self.statics.get(&e.id).is_some_and(|(_, s)| *s == sig) {
                continue;
            }
            if let Some((h, _)) = self.statics.remove(&e.id) {
                self.world.remove_collider(h);
            }
            let mut c = shape_collider(e).translation(rv(*p)).build();
            c.set_rotation(rq(quat(e.rotation)));
            let h = self.world.insert_collider(c, None);
            self.statics.insert(e.id, (h, sig));
        }
        let gone: Vec<u32> = self.statics.keys().filter(|id| !keep.contains(id)).copied().collect();
        for id in gone {
            let (h, _) = self.statics.remove(&id).unwrap();
            self.world.remove_collider(h);
        }
    }

    /// Bodies that are awake and where they are, for looking up trees near them.
    pub fn awake_near(&mut self, min_move: f64) -> Vec<(u32, DVec3, f64)> {
        let mut out = vec![];
        for (id, s) in self.slots.iter_mut() {
            let rb = &self.world.bodies[s.body];
            if rb.is_sleeping() {
                continue;
            }
            let p = gv(rb.translation());
            if s.trees_at.is_none_or(|q| (q - p).length() > min_move) {
                s.trees_at = Some(p);
                let size = self.world.colliders[s.collider].compute_aabb().half_extents().length();
                out.push((*id, p, size));
            }
        }
        out
    }

    /// Tree trunks near the bodies (see `awake_near`). Each stays a collider for a few seconds.
    pub fn add_trunks(&mut self, trunks: &[Trunk]) {
        for t in trunks {
            let key = ((t.base.x * 10.0).round() as i64, (t.base.z * 10.0).round() as i64);
            if let Some(e) = self.trunks.get_mut(&key) {
                e.1 = self.time;
                continue;
            }
            let h = (t.height * 0.5).clamp(0.5, 6.0);
            let c = ColliderBuilder::cylinder(h, t.radius.max(0.05)).translation(rv(t.base + DVec3::Y * (h - 0.3))).friction(0.8).build();
            let hd = self.world.insert_collider(c, None);
            self.trunks.insert(key, (hd, self.time));
        }
    }

    /// Forget all tree trunks (trees were felled or regrew).
    pub fn clear_trunks(&mut self) {
        for (_, (h, _)) in self.trunks.drain() {
            self.world.remove_collider(h);
        }
        for s in self.slots.values_mut() {
            s.trees_at = None;
        }
    }

    /// The player, as a capsule that pushes things out of the way (it is not pushed back here;
    /// the player's own movement handles that). `None` removes it.
    pub fn set_player(&mut self, feet: Option<DVec3>, height: f64) {
        match (feet, self.player) {
            (None, Some((b, _))) => {
                self.world.remove_body(b);
                self.player = None;
            }
            (Some(f), None) => {
                let r = 0.35;
                let centre = f + DVec3::Y * (height * 0.5);
                let b = self.world.insert_body(RigidBodyBuilder::kinematic_position_based().translation(rv(centre)).build());
                let c = self.world.insert_collider(ColliderBuilder::capsule_y((height * 0.5 - r).max(0.1), r).build(), Some(b));
                self.player = Some((b, c));
            }
            (Some(f), Some((b, _))) => {
                let centre = f + DVec3::Y * (height * 0.5);
                self.world.bodies[b].set_next_kinematic_translation(rv(centre));
            }
            (None, None) => {}
        }
    }

    fn ensure_ground(&mut self, env: &Env, lo: DVec3, hi: DVec3) {
        if !(lo.is_finite() && hi.is_finite()) || lo.abs().max(hi.abs()).max_element() > 1.0e8 {
            return;
        }
        // (something huge, or very fast, stands on the 9 x 9 tiles around its middle rather than on nothing)
        let span = |a: f64, b: f64| {
            let (a, b) = ((a / TILE).floor() as i64, (b / TILE).floor() as i64);
            if b - a > 8 { ((a + b) / 2 - 4, (a + b) / 2 + 4) } else { (a, b) }
        };
        let (i0, i1) = span(lo.x, hi.x);
        let (j0, j1) = span(lo.z, hi.z);
        for i in i0..=i1 {
            for j in j0..=j1 {
                if let Some(t) = self.tiles.get_mut(&(i, j)) {
                    if t.1 == env.terrain_version {
                        t.2 = self.time;
                        continue;
                    }
                    let h = t.0;
                    self.world.remove_collider(h);
                    self.tiles.remove(&(i, j));
                }
                let (x0, z0) = (i as f64 * TILE, j as f64 * TILE);
                let step = TILE / TILE_N as f64;
                // rows run along z, columns along x
                let heights = rp::Array2::from_fn(TILE_N + 1, TILE_N + 1, |r, c| (env.ground)(x0 + c as f64 * step, z0 + r as f64 * step));
                let c = ColliderBuilder::heightfield(heights, rp::Vector::new(TILE, 1.0, TILE))
                    .translation(rv(DVec3::new(x0 + TILE * 0.5, 0.0, z0 + TILE * 0.5)))
                    .friction(0.7)
                    .build();
                let h = self.world.insert_collider(c, None);
                self.tiles.insert((i, j), (h, env.terrain_version, self.time));
            }
        }
    }

    /// Advance by `dt` seconds. `ents` are the dynamic entities given to `sync`, in any order;
    /// their position, rotation and velocity are written back.
    pub fn step(&mut self, env: &Env, ents: &mut [&mut Entity], dt: f64) -> HashMap<u32, Outcome> {
        let mut out: HashMap<u32, Outcome> = HashMap::new();
        if dt <= 0.0 {
            return out;
        }
        let n = (dt / MAX_STEP).ceil().clamp(1.0, 8.0) as usize;
        let h = dt / n as f64;
        self.world.integration_parameters.dt = h;
        self.world.gravity = rp::Vector::ZERO;
        let index: HashMap<u32, usize> = ents.iter().enumerate().map(|(i, e)| (e.id, i)).collect();
        let before: HashMap<u32, DVec3> = self.slots.iter().map(|(id, s)| (*id, gv(self.world.bodies[s.body].linvel()))).collect();
        for _ in 0..n {
            self.time += h;
            // ground under every awake body, reaching ahead of where it is going
            let mut boxes = vec![];
            for s in self.slots.values() {
                let rb = &self.world.bodies[s.body];
                if rb.is_sleeping() {
                    continue;
                }
                let aabb = self.world.colliders[s.collider].compute_aabb();
                let v = gv(rb.linvel()) * h;
                let pad = DVec3::splat(1.0);
                boxes.push((gv(aabb.mins).min(gv(aabb.mins) + v) - pad, gv(aabb.maxs).max(gv(aabb.maxs) + v) + pad));
            }
            for (lo, hi) in boxes {
                self.ensure_ground(env, lo, hi);
            }
            // our forces: gravity, buoyancy, drag
            for (id, s) in self.slots.iter() {
                let Some(&i) = index.get(id) else { continue };
                let e = &ents[i];
                let rb = &mut self.world.bodies[s.body];
                let p = gv(rb.translation());
                let rot = gq(rb.rotation());
                let hh = half_height(e, rot);
                let shape = shape_of(&e.mesh);
                // (the surface moves with the swell and the surf: what floats rides them)
                let (sub, lift) = match env.sea_level {
                    Some(sea) if p.y - hh < sea + 2.0 * hh + 3.0 => {
                        let g = (env.ground)(p.x, p.z);
                        let lift = if g < sea { (env.swell)(p.x, p.z, sea - g) } else { 0.0 };
                        let top = sea + lift;
                        if p.y - hh < top && g < top { (shape.submerged((top - (p.y - hh)) / (2.0 * hh)), lift) } else { (0.0, lift) }
                    }
                    _ => (0.0, 0.0),
                };
                // (a body at rest still lies in the water: a log asleep at the surface reports how deep it floats)
                out.entry(*id).or_default().contact.submerged = sub;
                if rb.is_sleeping() {
                    // (a moving sea does not let what floats on it sleep)
                    if sub > 0.0 && lift.abs() > 0.005 {
                        rb.wake_up(true);
                    } else {
                        continue;
                    }
                }
                let m = rb.mass().max(1e-9);
                let size = [e.scale[0] as f64, e.scale[1] as f64, e.scale[2] as f64];
                let volume = shape.volume(size.map(f64::abs)).max(mass_props(e).volume);
                let air = air_density(env.air, p.y);
                let fluid = WATER_DENSITY * sub + air * (1.0 - sub);
                let g = env.g(p.y);
                rb.reset_forces(false);
                rb.add_force(rp::Vector::new(0.0, (fluid * volume - m) * g, 0.0), false);
                let mut lin = 0.0;
                let mut ang = 0.05;
                if env.drag && fluid > 0.0 {
                    let v = gv(rb.linvel());
                    let speed = v.length();
                    if speed > 1e-9 {
                        // 1/2 rho Cd A v^2 as damping, which rapier applies implicitly (it cannot reverse the motion)
                        let a = shape.areas(size.map(f64::abs));
                        let d = rot.inverse() * (v / speed);
                        let area = ((a[0] * d.x).powi(2) + (a[1] * d.y).powi(2) + (a[2] * d.z).powi(2)).sqrt();
                        lin = 0.5 * fluid * shape.drag_coefficient() * area / m * speed;
                    }
                    if sub > 0.0 {
                        // water slows turning, and waves carry energy away from something bobbing at the surface
                        ang += 2.0 * sub;
                        if sub < 1.0 {
                            lin += 1.5;
                        }
                    }
                }
                rb.set_linear_damping(lin);
                rb.set_angular_damping(ang);
            }
            self.world.step();
        }
        // drop ground tiles and trunks nobody needed lately
        let now = self.time;
        let old: Vec<(i64, i64)> = self.tiles.iter().filter(|(_, t)| now - t.2 > KEEP).map(|(k, _)| *k).collect();
        for k in old {
            let (h, _, _) = self.tiles.remove(&k).unwrap();
            self.world.remove_collider(h);
        }
        let old: Vec<(i64, i64)> = self.trunks.iter().filter(|(_, t)| now - t.1 > KEEP).map(|(k, _)| *k).collect();
        for k in old {
            let (h, _) = self.trunks.remove(&k).unwrap();
            self.world.remove_collider(h);
        }
        // write back
        for (id, s) in self.slots.iter_mut() {
            let Some(&i) = index.get(id) else { continue };
            let e = &mut ents[i];
            let rb = &self.world.bodies[s.body];
            let p = gv(rb.translation());
            let v = gv(rb.linvel());
            let rot = gq(rb.rotation());
            e.position = [p.x as f32, p.y as f32, p.z as f32];
            e.velocity = if rb.is_sleeping() { [0.0; 3] } else { [v.x as f32, v.y as f32, v.z as f32] };
            e.rotation = euler(rot);
            s.pos = e.position;
            s.rot = e.rotation;
            s.vel = e.velocity;
            let o = out.entry(*id).or_default();
            let hh = half_height(e, rot);
            o.contact.on_ground = p.y - hh <= (env.ground)(p.x, p.z) + 0.05;
            o.asleep = rb.is_sleeping();
            if let Some(b) = before.get(id) {
                // a change of direction is a hit; slowing down along the way (sliding turning into
                // rolling, drag) mostly is not
                let along = v.dot(*b) / (v.length() * b.length()).max(1e-9);
                o.impact = (v - *b).length() * if along > 0.9 { 0.5 } else { 1.0 };
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: f64 = 6.371e6;
    const GM: f64 = 9.81 * R * R;

    fn env<'a>(ground: &'a dyn Fn(f64, f64) -> f64, sea: Option<f64>) -> Env<'a> {
        Env { ground, swell: &|_, _, _| 0.0, sea_level: sea, gm: GM, radius: R, air: 0.0, drag: true, terrain_version: 1 }
    }

    fn ent(id: u32, mesh: &str, material: &str, pos: [f32; 3]) -> Entity {
        Entity { id, mesh: mesh.into(), material: material.into(), position: pos, dynamic: true, ..Default::default() }
    }

    fn run(sim: &mut Sim, env: &Env, ents: &mut [Entity], seconds: f64) -> HashMap<u32, Outcome> {
        let mut last = HashMap::new();
        for _ in 0..(seconds * 60.0) as usize {
            {
                let refs: Vec<&Entity> = ents.iter().collect();
                sim.sync(&refs, &[]);
            }
            let mut refs: Vec<&mut Entity> = ents.iter_mut().collect();
            last = sim.step(env, &mut refs, 1.0 / 60.0);
        }
        last
    }

    #[test]
    fn a_dropped_box_lands_and_rests_on_the_ground() {
        let flat = |_: f64, _: f64| 10.0;
        let env = env(&flat, None);
        let mut sim = Sim::default();
        let mut e = [ent(1, "cube", "wood", [3.0, 20.0, -5.0])];
        let o = run(&mut sim, &env, &mut e, 4.0);
        assert!((e[0].position[1] - 10.5).abs() < 0.05, "rests on the ground: {:?}", e[0].position);
        assert!(o[&1].contact.on_ground);
        assert!(e[0].velocity.iter().all(|v| v.abs() < 0.05), "{:?}", e[0].velocity);
    }

    #[test]
    fn boxes_rest_on_static_entities_where_these_really_stand() {
        let flat = |_: f64, _: f64| 0.0;
        let env = env(&flat, None);
        let mut sim = Sim::default();
        // a table whose entity says y = 1 above the ground; the caller resolved that to y = 3
        let table = Entity { dynamic: false, scale: [4.0, 1.0, 4.0], snap_to_ground: true, ..ent(9, "cube", "wood", [0.0, 1.0, 0.0]) };
        let mut b = ent(1, "cube", "wood", [0.0, 6.0, 0.0]);
        for _ in 0..240 {
            sim.sync(&[&b], &[(&table, DVec3::new(0.0, 3.0, 0.0))]);
            sim.step(&env, &mut [&mut b], 1.0 / 60.0);
        }
        assert!((b.position[1] - 4.0).abs() < 0.1, "on the table: {:?}", b.position);
    }

    #[test]
    fn a_body_that_met_a_nan_is_built_again() {
        let flat = |_: f64, _: f64| 0.0;
        let env = env(&flat, None);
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
        let env = env(&far, None);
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
        let env = env(&slope, None);
        let mut sim = Sim::default();
        let mut e = [ent(1, "cube", "stone", [0.0, 1.5, 0.0])];
        run(&mut sim, &env, &mut e, 3.0);
        assert!(e[0].position[0] > 3.0, "went downhill: {:?}", e[0].position);
    }

    #[test]
    fn a_falling_box_knocks_another_and_they_stack_or_scatter() {
        let flat = |_: f64, _: f64| 0.0;
        let env = env(&flat, None);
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
        let env = env(&deep, Some(0.0));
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
        let env = env(&flat, None);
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
        sim.sync(&refs, &[]);
        assert_eq!(sim.bodies(), 0);
    }

    #[test]
    fn the_player_pushes_a_box() {
        let flat = |_: f64, _: f64| 0.0;
        let env = env(&flat, None);
        let mut sim = Sim::default();
        let mut e = [ent(1, "cube", "wood", [1.0, 0.5, 0.0])];
        run(&mut sim, &env, &mut e, 0.5);
        for k in 0..120 {
            sim.set_player(Some(DVec3::new(-1.0 + k as f64 * 0.03, 0.0, 0.0)), 1.8);
            let refs: Vec<&Entity> = e.iter().collect();
            sim.sync(&refs, &[]);
            let mut refs: Vec<&mut Entity> = e.iter_mut().collect();
            sim.step(&env, &mut refs, 1.0 / 60.0);
        }
        assert!(e[0].position[0] > 2.0, "pushed: {:?}", e[0].position);
    }
}
