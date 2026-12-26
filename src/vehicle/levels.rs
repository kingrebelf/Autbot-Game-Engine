//! Vehicle simulation levels, and stepping every vehicle together so they can collide.
//!
//! | Level | For | What is simulated |
//! | --- | --- | --- |
//! | `Full` | the player's car, cars in or near a crash, a few nearby | the soft body (sim.rs): every node and beam at 2000 Hz, deformation |
//! | `Rigid` | nearby interactive cars | one rigid body (mass and inertia from the nodes, the car's kept, possibly dented shape), a spring-damper suspension and tyre forces per wheel, the car's own drivetrain, contacts with the ground, trees, colliders and other cars |
//! | `Light` | ordinary visible traffic | a kinematic bicycle model on a path (speed, acceleration and braking limits, curvature speed limit, following distance), on the ground, drawn but not deformed |
//! | `Abstract` | distant traffic | position along its route and timing only; not drawn |
//!
//! Transitions keep the car's state: Full -> Rigid snapshots the node positions in the car's frame (dents and
//! all) and the centre-of-mass and angular velocity; Rigid -> Full puts the nodes back from that shape with
//! the rigid motion (and each wheel's spin) as their velocities, so the beams carry exactly the loads they had;
//! Rigid <-> Light and Light <-> Abstract keep the pose and speed.
//!
//! [`decide`] is the level policy (distance to the viewer, budgets, hysteresis, the driven car and cars in or
//! near a collision always Full); [`Fleet`] steps all vehicles of a frame: the soft and rigid ones in islands
//! of cars that may touch, sub-stepped together at the solver rate with [`super::collide`] between them, the
//! rest on their own (in parallel).

use super::collide::{self, Body, CollideCfg, PairState};
use super::def::VehicleDef;
use super::sim::{Controls, PhysicsCfg, Sim};
use glam::{DMat3, DQuat, DVec3};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Abstract,
    Light,
    Rigid,
    Full,
}

pub const LEVEL_NAMES: &[&str] = &["full", "rigid", "light", "abstract"];

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Level::Full => "full",
            Level::Rigid => "rigid",
            Level::Light => "light",
            Level::Abstract => "abstract",
        }
    }
    pub fn parse(s: &str) -> Option<Level> {
        Some(match s.to_lowercase().as_str() {
            "full" | "soft" | "softbody" => Level::Full,
            "rigid" => Level::Rigid,
            "light" => Level::Light,
            "abstract" => Level::Abstract,
            _ => return None,
        })
    }
    /// Simulated by forces (soft body or rigid body): can collide.
    pub fn physical(self) -> bool {
        self >= Level::Rigid
    }
    fn up(self) -> Level {
        match self {
            Level::Abstract => Level::Light,
            Level::Light => Level::Rigid,
            _ => Level::Full,
        }
    }
    fn down(self) -> Level {
        match self {
            Level::Full => Level::Rigid,
            Level::Rigid => Level::Light,
            _ => Level::Abstract,
        }
    }
}

/// Per-game settings for the levels (part of the vehicle physics settings, saved with scenes).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct LevelCfg {
    /// let the policy choose levels (false: every car stays where it was put, Full by default)
    pub auto: bool,
    /// soft-body cars allowed besides the driven car and cars in or near a crash
    pub full_budget: usize,
    /// traffic cars in or near a crash that may be soft bodies at once, nearest first; more of them are Rigid
    /// (they are pushed about but do not dent)
    pub crash_budget: usize,
    /// rigid-body cars allowed
    pub rigid_budget: usize,
    /// within this distance of the viewer (m) a car may be Full, within rigid_radius Rigid, within
    /// light_radius Light; beyond it a car with a route goes Abstract (one without stays Light)
    pub full_radius: f64,
    pub rigid_radius: f64,
    pub light_radius: f64,
    /// a car keeps its level until it is this fraction beyond the radius (and wins budget ties by as much)
    pub hysteresis: f64,
    /// seconds a car stays at a level before it may be demoted again
    pub min_dwell: f64,
    /// a car that touched another stays Full this long (s)
    pub collision_hold: f64,
    /// look-ahead (s) for "near a collision": cars whose boxes would meet within this time go Full
    pub near_time: f64,
    /// vehicle-to-vehicle collisions on
    pub collisions: bool,
    pub contact: CollideCfg,
}

impl Default for LevelCfg {
    fn default() -> Self {
        LevelCfg {
            auto: true,
            full_budget: 3,
            crash_budget: 8,
            rigid_budget: 12,
            full_radius: 60.0,
            rigid_radius: 150.0,
            light_radius: 600.0,
            hysteresis: 0.15,
            min_dwell: 1.0,
            collision_hold: 5.0,
            near_time: 1.0,
            collisions: true,
            contact: CollideCfg::default(),
        }
    }
}

// ------------------------------------------------------------------ paths

/// A route for a car to follow: a polyline in the site frame with a speed limit per point (m/s).
#[derive(Clone, Debug, Default)]
pub struct VehPath {
    pub points: Vec<DVec3>,
    pub limits: Vec<f64>,
    /// joins its last point back to the first
    pub looped: bool,
    cum: Vec<f64>,
}

impl VehPath {
    /// `limits` may be empty (no limit) or one per point.
    pub fn new(points: Vec<DVec3>, limits: Vec<f64>, looped: bool) -> VehPath {
        let mut p = VehPath { points, limits, looped, cum: vec![] };
        p.prepare();
        p
    }
    fn prepare(&mut self) {
        let mut c = vec![0.0];
        let n = self.points.len();
        let segs = if self.looped { n } else { n.saturating_sub(1) };
        for i in 0..segs {
            let a = self.points[i];
            let b = self.points[(i + 1) % n];
            c.push(c.last().unwrap() + flat(b - a).length());
        }
        self.cum = c;
    }
    pub fn length(&self) -> f64 {
        self.cum.last().copied().unwrap_or(0.0)
    }
    fn wrap(&self, s: f64) -> f64 {
        let l = self.length();
        if self.looped && l > 0.0 { s.rem_euclid(l) } else { s.clamp(0.0, l) }
    }
    fn seg(&self, s: f64) -> (usize, f64) {
        let s = self.wrap(s);
        let i = match self.cum.binary_search_by(|c| c.total_cmp(&s)) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let i = i.min(self.cum.len().saturating_sub(2));
        let l = (self.cum[i + 1] - self.cum[i]).max(1e-9);
        (i, ((s - self.cum[i]) / l).clamp(0.0, 1.0))
    }
    /// Point and unit tangent (flat) at arc length s.
    pub fn at(&self, s: f64) -> (DVec3, DVec3) {
        if self.points.len() < 2 {
            return (self.points.first().copied().unwrap_or(DVec3::ZERO), DVec3::NEG_Z);
        }
        let (i, t) = self.seg(s);
        let n = self.points.len();
        let (a, b) = (self.points[i], self.points[(i + 1) % n]);
        (a + (b - a) * t, flat(b - a).normalize_or(DVec3::NEG_Z))
    }
    /// Speed limit at s (infinite if none given).
    pub fn limit(&self, s: f64) -> f64 {
        if self.limits.is_empty() || self.points.len() < 2 {
            return f64::INFINITY;
        }
        let (i, _) = self.seg(s);
        self.limits.get(i).copied().unwrap_or(f64::INFINITY)
    }
    /// Arc length of the point on the path nearest p, searching near `hint` first (within `window` m).
    pub fn project(&self, p: DVec3, hint: Option<f64>, window: f64) -> f64 {
        let n = self.points.len();
        if n < 2 {
            return 0.0;
        }
        let segs = self.cum.len() - 1;
        let mut best = (f64::MAX, 0.0);
        for i in 0..segs {
            if let Some(h) = hint {
                let (s0, s1) = (self.cum[i], self.cum[i + 1]);
                let l = self.length();
                let near = |s: f64| {
                    let d = (s - h).abs();
                    if self.looped { d.min(l - d) } else { d }
                };
                if near(s0) > window && near(s1) > window && !(s0 <= h && h <= s1) {
                    continue;
                }
            }
            let (a, b) = (self.points[i], self.points[(i + 1) % n]);
            let ab = flat(b - a);
            let t = (flat(p - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
            let d = flat(p - (a + ab * t)).length_squared();
            if d < best.0 {
                best = (d, self.cum[i] + t * (self.cum[i + 1] - self.cum[i]));
            }
        }
        best.1
    }
    pub fn remaining(&self, s: f64) -> f64 {
        if self.looped { f64::INFINITY } else { (self.length() - s).max(0.0) }
    }
}

#[inline]
fn flat(v: DVec3) -> DVec3 {
    DVec3::new(v.x, 0.0, v.z)
}

fn yaw_of(fwd: DVec3) -> f64 {
    fwd.x.atan2(-fwd.z)
}

fn fwd_of(yaw: f64) -> DVec3 {
    DVec3::new(yaw.sin(), 0.0, -yaw.cos())
}

// ------------------------------------------------------------------ the kept shape

/// A wheel of the kept shape, in the body frame.
#[derive(Clone, Debug)]
pub struct ShapeWheel {
    pub hub: DVec3,
    pub axis: DVec3,
    pub radius: f64,
    /// nodes that turn with the wheel (tyre and hub)
    pub nodes: Vec<usize>,
    pub inertia: f64,
}

/// The car's shape as last seen: node positions in its body frame (columns right, up, back; origin the
/// centre of mass), with what the rigid and light levels need from it.
#[derive(Clone, Debug)]
pub struct Shape {
    pub local: Vec<DVec3>,
    pub mass: f64,
    pub inertia: DMat3,
    pub inertia_inv: DMat3,
    pub wheels: Vec<ShapeWheel>,
    /// height of the centre of mass above the ground the wheels stand on
    pub com_height: f64,
    /// box of the collision nodes in the body frame
    pub lo: DVec3,
    pub hi: DVec3,
    /// nodes used for the rigid body's contacts with the world (extremes of the shape)
    pub hull: Vec<usize>,
    pub wheelbase: f64,
    /// nodes of pieces that lay beside the car, where the car was then, and whether they are out of sight now
    pub loose: Vec<usize>,
    pub taken: DVec3,
    pub sunk: bool,
}

/// The car's body frame from its reference nodes: columns right, up, back.
pub fn body_frame(sim: &Sim) -> DMat3 {
    let (fwd, up, left) = sim.axes();
    DMat3::from_cols(-left, up, -fwd)
}

impl Shape {
    pub fn from_sim(sim: &Sim, def: &VehicleDef) -> Shape {
        let r = body_frame(sim);
        let rt = r.transpose();
        // (what has come off it is not part of it)
        let on = |i: usize| !sim.strays.is(i);
        let mass: f64 = (0..sim.m.len()).filter(|&i| on(i)).map(|i| sim.m[i]).sum();
        let com = (0..sim.m.len()).filter(|&i| on(i)).map(|i| sim.x[i] * sim.m[i]).sum::<DVec3>() / mass.max(1e-9);
        let local: Vec<DVec3> = sim.x.iter().map(|x| rt * (*x - com)).collect();
        let mut inertia = DMat3::ZERO;
        for (_, (p, m)) in local.iter().zip(sim.m.iter()).enumerate().filter(|(i, _)| on(*i)) {
            inertia += (DMat3::IDENTITY * p.length_squared() - outer(*p, *p)) * *m;
        }
        let inertia_inv = if inertia.determinant().abs() > 1e-9 { inertia.inverse() } else { DMat3::IDENTITY / mass.max(1.0) };
        let mut lo = DVec3::splat(f64::MAX);
        let mut hi = DVec3::splat(f64::MIN);
        for (i, p) in local.iter().enumerate() {
            if sim.collide[i] && on(i) {
                lo = lo.min(*p);
                hi = hi.max(*p);
            }
        }
        if lo.x > hi.x {
            lo = DVec3::splat(-1.0);
            hi = DVec3::splat(1.0);
        }
        let mut wheels = vec![];
        for (wi, w) in def.wheels.iter().enumerate() {
            let (a, b) = (local[w.node1], local[w.node2]);
            let nodes: Vec<usize> = w.tire_nodes.iter().chain(w.hub_nodes.iter()).copied().collect();
            let hub = (a + b) * 0.5;
            let axis = (b - a).normalize_or(DVec3::X);
            let mut iw = 0.0;
            for &i in &nodes {
                let d = local[i] - hub;
                iw += sim.m[i] * (d - axis * d.dot(axis)).length_squared();
            }
            // a wheel that stands on the ground is as high as its load leaves it: with the built radius the
            // suspension would find itself squeezed and throw the car up
            let mut radius = w.radius.max(0.05);
            if sim.wheels.get(wi).is_some_and(|x| x.contacts > 0) {
                let at = com + r * hub;
                let (gh, gn) = sim.ground.at(at.x, at.z);
                radius = ((at.y - gh) * gn.normalize().y).clamp(radius * 0.85, radius);
            }
            wheels.push(ShapeWheel { hub, axis, radius, nodes, inertia: iw.max(0.8) });
        }
        let com_height = if wheels.is_empty() { -lo.y } else { wheels.iter().map(|w| w.radius - w.hub.y).fold(f64::MIN, f64::max) };
        // extremes of the collision nodes in 26 directions
        let mut hull = vec![];
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    let d = DVec3::new(dx as f64, dy as f64, dz as f64);
                    let best = (0..local.len()).filter(|&i| sim.collide[i] && on(i) && !wheels.iter().any(|w| w.nodes.contains(&i))).max_by(|&a, &b| local[a].dot(d).total_cmp(&local[b].dot(d)));
                    if let Some(i) = best {
                        if !hull.contains(&i) {
                            hull.push(i);
                        }
                    }
                }
            }
        }
        let wheelbase = if wheels.len() >= 2 {
            let zs: Vec<f64> = wheels.iter().map(|w| w.hub.z).collect();
            (zs.iter().cloned().fold(f64::MIN, f64::max) - zs.iter().cloned().fold(f64::MAX, f64::min)).max(1.0)
        } else {
            ((hi.z - lo.z) * 0.6).max(1.0)
        };
        let in_wheel = |i: usize| wheels.iter().any(|w| w.nodes.contains(&i));
        let loose = if sim.strays.off.is_empty() { vec![] } else { (0..local.len()).filter(|&i| !on(i) && !in_wheel(i)).collect() };
        Shape { local, mass, inertia, inertia_inv, wheels, com_height, lo, hi, hull, wheelbase, loose, taken: com, sunk: false }
    }
    /// A car that is not soft carries its whole shape along: what lay on the road beside it goes under the road once
    /// it has driven off, and comes back when the car goes soft again.
    fn leave_loose(&mut self, now_at: DVec3, soft: bool) {
        let away = !soft && (self.sunk || flat(now_at - self.taken).length() > 3.0);
        if away != self.sunk && !self.loose.is_empty() {
            self.sunk = away;
            for &i in &self.loose {
                self.local[i].y += if away { -6.0 } else { 6.0 };
            }
        }
    }
    pub fn half_len(&self) -> f64 {
        (self.hi.z - self.lo.z) * 0.5
    }
    pub fn half_width(&self) -> f64 {
        (self.hi.x - self.lo.x) * 0.5
    }
}

fn outer(a: DVec3, b: DVec3) -> DMat3 {
    DMat3::from_cols(a * b.x, a * b.y, a * b.z)
}

// ------------------------------------------------------------------ rigid level

#[derive(Clone, Debug)]
pub struct RigidWheel {
    /// suspension spring and damper, free length and the length in the kept shape (m above the hub)
    pub k: f64,
    pub c: f64,
    pub free: f64,
    pub mount: f64,
    /// current suspension length and spin angle (rad)
    pub len: f64,
    pub angle: f64,
    pub steers: bool,
    pub corner_mass: f64,
    /// travel from the kept shape's length up to the bump stop, and the longest it extends
    pub bump: f64,
    pub droop: f64,
    /// anti-roll rate against the wheel across the axle (N/m per metre of difference), and that wheel
    pub roll: f64,
    pub across: Option<usize>,
    /// road-wheel angle at full steering left and right, radians
    pub lock: [f64; 2],
}

/// One rigid body for a whole car.
#[derive(Clone, Debug)]
pub struct RigidBody {
    /// centre of mass, orientation (body frame to site frame), velocity, angular velocity (site frame)
    pub pos: DVec3,
    pub rot: DQuat,
    pub v: DVec3,
    pub w: DVec3,
    pub wheels: Vec<RigidWheel>,
}

const MOUNT: f64 = 0.3;
/// Until the car's own suspension has been measured (rig.rs), and for cars without one: a family car's.
const STEER_LOCK: f64 = 0.55;
const SUSP_HZ: f64 = 1.5;

/// Nodes of a soft tyre that carry its load at a time, about.
const PATCH: f64 = 5.0;

impl RigidBody {
    pub fn new(shape: &Shape, pos: DVec3, rot: DQuat, v: DVec3, w: DVec3, gravity: f64) -> RigidBody {
        let g = gravity.max(0.1);
        // static load on each wheel: least-norm solution of sum F = M g, sum F z = 0, sum F x = 0
        let n = shape.wheels.len();
        let mut loads = vec![shape.mass * g / n.max(1) as f64; n];
        if n >= 3 {
            let mut aat = DMat3::ZERO;
            for wh in &shape.wheels {
                let row = DVec3::new(1.0, wh.hub.z, wh.hub.x);
                aat += outer(row, row);
            }
            if aat.determinant().abs() > 1e-9 {
                let lam = aat.inverse() * DVec3::new(shape.mass * g, 0.0, 0.0);
                for (i, wh) in shape.wheels.iter().enumerate() {
                    loads[i] = DVec3::new(1.0, wh.hub.z, wh.hub.x).dot(lam).max(shape.mass * g * 0.05);
                }
            }
        }
        let ws = std::f64::consts::TAU * SUSP_HZ;
        let wheels = shape
            .wheels
            .iter()
            .zip(loads.iter())
            .map(|(wh, &f)| {
                let m = f / g;
                let k = m * ws * ws;
                let steers = wh.hub.z < 0.0;
                RigidWheel { k, c: 2.0 * 0.45 * (k * m).sqrt(), free: MOUNT + f / k, mount: MOUNT, len: MOUNT, angle: 0.0, steers, corner_mass: m, bump: MOUNT - 0.06, droop: f64::MAX, roll: 0.0, across: None, lock: if steers { [-STEER_LOCK, STEER_LOCK] } else { [0.0; 2] } }
            })
            .collect();
        RigidBody { pos, rot, v, w, wheels }
    }

    /// Give it the suspension and steering measured on the car itself: springs (with the tyre's own give in
    /// series), dampers, travel, anti-roll bars and lock.
    pub fn apply_rig(&mut self, shape: &Shape, rig: &super::rig::Rig, gravity: f64) {
        if rig.wheels.len() != self.wheels.len() {
            return;
        }
        let g = gravity.max(0.1);
        for (i, m) in rig.wheels.iter().enumerate() {
            let across = (0..shape.wheels.len()).filter(|&j| j != i && (shape.wheels[j].hub.z - shape.wheels[i].hub.z).abs() < 0.4 && shape.wheels[j].hub.x * shape.wheels[i].hub.x < 0.0).min_by(|&a, &b| (shape.wheels[a].hub.x + shape.wheels[i].hub.x).abs().total_cmp(&(shape.wheels[b].hub.x + shape.wheels[i].hub.x).abs()));
            let rw = &mut self.wheels[i];
            let series = |k: f64| k * m.tyre / (k + m.tyre);
            let load = rw.corner_mass * g;
            rw.k = series(m.spring);
            // a tyre in front of the damper takes part of the motion; never less than a worn damper's share
            rw.c = (m.damp * (rw.k / m.spring).powi(2)).clamp(0.12 * 2.0 * (rw.k * rw.corner_mass).sqrt(), 1.1 * 2.0 * (rw.k * rw.corner_mass).sqrt());
            rw.free = rw.mount + load / rw.k;
            rw.bump = m.bump.min(rw.mount - 0.02);
            rw.droop = m.droop + load / m.tyre;
            rw.roll = (series(m.spring + m.roll) - rw.k).max(0.0) * 0.5;
            rw.across = across;
            rw.lock = m.steer.map(|a| if a.abs() < 0.01 { 0.0 } else { a.clamp(-1.2, 1.2) });
        }
    }

    /// Road-wheel angle of a wheel, radians, positive to the right.
    fn steer_angle(rw: &RigidWheel, steer: f64) -> f64 {
        if steer >= 0.0 { rw.lock[1] * steer } else { -rw.lock[0] * steer }
    }

    /// From the soft body as it is now: its shape and motion (the wheels' own spin left out of the angular
    /// velocity).
    pub fn from_sim(sim: &Sim, shape: &Shape) -> RigidBody {
        let r = body_frame(sim);
        let mass = shape.mass;
        let on = |i: &usize| !sim.strays.is(*i);
        let com = (0..sim.x.len()).filter(on).map(|i| sim.x[i] * sim.m[i]).sum::<DVec3>() / mass;
        let vcom = (0..sim.x.len()).filter(on).map(|i| sim.v[i] * sim.m[i]).sum::<DVec3>() / mass;
        let mut spin = vec![DVec3::ZERO; sim.x.len()];
        for (wi, wh) in shape.wheels.iter().enumerate() {
            let Some(sw) = sim.wheels.get(wi) else { continue };
            let om = r * wh.axis * (sw.omega * sw.fwd);
            let hub = com + r * wh.hub;
            for &i in &wh.nodes {
                spin[i] = om.cross(sim.x[i] - hub);
            }
        }
        let mut l = DVec3::ZERO;
        for i in (0..sim.x.len()).filter(on) {
            l += (sim.x[i] - com).cross(sim.v[i] - vcom - spin[i]) * sim.m[i];
        }
        let iinv = r * shape.inertia_inv * r.transpose();
        let mut rb = RigidBody::new(shape, com, DQuat::from_mat3(&r).normalize(), vcom, iinv * l, sim.gravity);
        for w in rb.wheels.iter_mut() {
            w.len = w.mount;
        }
        rb
    }

    pub fn mat(&self) -> DMat3 {
        DMat3::from_quat(self.rot)
    }

    pub fn inertia_inv_world(&self, shape: &Shape) -> DMat3 {
        let r = self.mat();
        r * shape.inertia_inv * r.transpose()
    }

    #[allow(dead_code)]
    pub fn kinetic_energy(&self, shape: &Shape) -> f64 {
        let r = self.mat();
        let iw = r * shape.inertia * r.transpose();
        0.5 * shape.mass * self.v.length_squared() + 0.5 * self.w.dot(iw * self.w)
    }

    /// Put the soft body's nodes where the rigid body has the kept shape, moving with it, so the soft body
    /// can take over, or be drawn. `turn`: wheels turned by their spin angle (for drawing); `spin`: wheel
    /// nodes move with the wheel's spin. The soft body takes over unturned (a loaded tyre is flat at the
    /// bottom: turned, the flat would come round and the round part would sink into the road).
    pub fn write_sim(&self, sim: &mut Sim, shape: &Shape, turn: bool, spin: bool) {
        let r = self.mat();
        for (i, p) in shape.local.iter().enumerate() {
            sim.x[i] = self.pos + r * *p;
            sim.v[i] = self.v + self.w.cross(r * *p);
        }
        if turn || spin {
            for (wi, wh) in shape.wheels.iter().enumerate() {
                let (Some(sw), Some(rw)) = (sim.wheels.get(wi), self.wheels.get(wi)) else { continue };
                // drawn: turned, steered, and up or down where the suspension has it (the nodes the wheel is
                // made of; its links stay with the body, as a car this far away does not show them)
                let q = if turn { DQuat::from_rotation_y(-RigidBody::steer_angle(rw, sim.steer_now)) * DQuat::from_axis_angle(wh.axis, rw.angle * sw.fwd) } else { DQuat::IDENTITY };
                let lift = if turn { DVec3::Y * (rw.mount - rw.len).clamp(-0.25, 0.25) } else { DVec3::ZERO };
                let om = if spin { r * wh.axis * (sw.omega * sw.fwd) } else { DVec3::ZERO };
                for &i in &wh.nodes {
                    let lp = wh.hub + lift + q * (shape.local[i] - wh.hub);
                    let d = r * lp;
                    sim.x[i] = self.pos + d;
                    sim.v[i] = self.v + self.w.cross(d) + om.cross(r * (lp - wh.hub));
                }
            }
        }
        sim.com = self.pos;
        sim.com_v = self.v;
    }

    /// One step of the rigid car: suspension and tyres per wheel (the drivetrain's torques), the body's
    /// extremes against the ground, colliders and trees, gravity and drag.
    pub fn step(&mut self, sim: &mut Sim, shape: &Shape, h: f64, cfg: &PhysicsCfg) {
        let r = self.mat();
        let up = r.col(1);
        let down = -up;
        let mut f = DVec3::new(0.0, -sim.gravity * shape.mass, 0.0);
        let mut tq = DVec3::ZERO;
        let iinv = r * shape.inertia_inv * r.transpose();
        // brakes and driving aids, as the soft body has them
        {
            let (v, w, pos) = (self.v, self.w, self.pos);
            let (fw, left) = (-r.col(2), -r.col(0));
            let m = super::aids::Motion { speed: v.dot(fw), side: v.dot(left), yaw_rate: -w.dot(up) };
            let (steer, rws) = (sim.steer_now, &self.wheels);
            let hub = |wl: &super::sim::Wheel| {
                let Some(i) = shape.wheels.iter().position(|q| q.nodes.first() == wl.def.tire_nodes.first().or(wl.def.hub_nodes.first()) && !q.nodes.is_empty()) else { return v.dot(fw) };
                let d = RigidBody::steer_angle(&rws[i], steer);
                (v + w.cross(r * shape.wheels[i].hub)).dot(r * DVec3::new(d.sin(), 0.0, -d.cos()))
            };
            if let Some(cut) = sim.aids.step(h, &mut sim.wheels, &sim.drivetrain.applied, steer, cfg, m, hub, cfg.grip * cfg.ground_friction * sim.ground.grip(pos.x, pos.z).peak) {
                sim.drivetrain.cut = cut;
            }
        }
        let torques = sim.drivetrain.torques(&sim.wheels);
        let applied = sim.drivetrain.applied;
        let mu_g = cfg.grip * cfg.ground_friction;
        // the anti-roll bars work on how far the two sides were in last step
        let mut roll = [0.0f64; super::driveline::MAX_WHEELS];
        for (i, rw) in self.wheels.iter().enumerate().take(roll.len()) {
            if let Some(o) = rw.across.and_then(|j| self.wheels.get(j)) {
                roll[i] = rw.roll * (o.len - rw.len);
            }
        }
        for (wi, wh) in shape.wheels.iter().enumerate() {
            let Some(rw) = self.wheels.get_mut(wi) else { continue };
            let mount = self.pos + r * (wh.hub + DVec3::Y * rw.mount);
            let (gh, gn) = super::bodies::floor(sim, mount);
            let n = gn.normalize();
            // distance along "down" from the mount to the ground plane
            let cosd = (-down.dot(n)).max(0.2);
            let t = (mount.y - gh) * n.y / cosd;
            let len = t - wh.radius;
            let Some(sw) = sim.wheels.get_mut(wi) else { continue };
            let bt = super::aids::brake_torque(&sw.def, &sw.aid, sw.abs_cut, applied.handbrake, !sw.def.front, cfg.brake_fade);
            let drive = if sw.broken_axle { 0.0 } else { torques.get(wi).copied().unwrap_or(0.0) };
            sw.drive = drive;
            sw.brake = bt;
            let iw = wh.inertia;
            let longest = rw.free.min(rw.mount + rw.droop);
            if len >= longest {
                // in the air: the wheel spins freely under drive and brakes
                rw.len = longest;
                let mut om = sw.omega + h * drive / iw;
                let db = bt * h / iw;
                om = if om.abs() <= db { 0.0 } else { om - db * om.signum() };
                sw.omega = om;
                sw.contacts = 0;
                sw.load = 0.0;
                sw.slip = 0.0;
                rw.angle += om * h;
                continue;
            }
            let len_c = len.max(0.0);
            let ldot = (len_c - rw.len) / h;
            rw.len = len_c;
            let mut fs = rw.k * (rw.free - len_c) - rw.c * ldot + roll.get(wi).copied().unwrap_or(0.0);
            let stop = rw.mount - rw.bump;
            if len_c < stop {
                fs += rw.k * 12.0 * (stop - len_c);
            }
            let fz = fs.max(0.0);
            let hub = mount + down * len_c;
            let p = hub + down * wh.radius;
            let vp = self.v + self.w.cross(p - self.pos);
            let delta = RigidBody::steer_angle(rw, sim.steer_now);
            let heading = if delta != 0.0 { DVec3::new(delta.sin(), 0.0, -delta.cos()) } else { DVec3::NEG_Z };
            let hw = r * heading;
            let fwd = (hw - n * hw.dot(n)).normalize_or(hw);
            let side = fwd.cross(n);
            let vx = vp.dot(fwd);
            let vy = vp.dot(side);
            let ground = sim.ground.grip(p.x, p.z);
            // (cars built in have rims only: a good road tyre)
            let (stat, slid) = sw.def.tire_nodes.first().map_or((1.1, 0.9), |i| (sim.fric[*i], sim.sfric[*i]));
            // (a soft tyre spreads its load over its nodes: the law counts for one of them)
            let each = fz / PATCH;
            let mu = mu_g * sw.law.mu(stat, slid, each, 0.0, ground);
            let rad = wh.radius;
            // longitudinal: slip stiffness solved implicitly with the wheel's spin (steady at any step)
            let kx = 12.0 * fz / vx.abs().max(2.0);
            let om0 = sw.omega;
            let tb = if om0.abs() > 0.3 { -om0.signum() * bt } else { 0.0 };
            let mut om = (iw * om0 + h * (drive + tb + rad * kx * vx)) / (iw + h * rad * rad * kx);
            let mut fx = kx * (om * rad - vx);
            if bt > 0.0 && (om0.abs() <= 0.3 || om * om0 < 0.0) {
                // the brake can hold the wheel still
                let fx_hold = (kx * -vx).clamp(-mu * fz, mu * fz);
                if (drive - rad * fx_hold).abs() <= bt {
                    om = 0.0;
                    fx = fx_hold;
                }
            }
            let ky = (8.0 * fz / vx.abs().max(1.0)).min(rw.corner_mass / h * 0.5);
            let mut fy = -ky * vy;
            let cap = mu * fz;
            let mag = (fx * fx + fy * fy).sqrt();
            if mag > cap && mag > 1e-9 {
                // past the edge it slides: by how much says how it still holds
                let slide = ((om * rad - vx).hypot(vy) - mu * vx.abs().max(1.0) / 12.0).max(0.0);
                let s = mu_g * sw.law.mu(stat, slid, each, slide, ground) * fz / mag;
                fx *= s;
                fy *= s;
                // sliding: the wheel spins up or down by what the ground gives
                if om != 0.0 {
                    om = om0 + h * (drive + tb - rad * fx) / iw;
                    if tb != 0.0 && om * om0 < 0.0 {
                        om = 0.0;
                    }
                }
            }
            fx -= (0.012 + ground.roll) * fz * vx.clamp(-1.0, 1.0);
            sw.omega = om;
            rw.angle += om * h;
            sw.contacts = 1;
            sw.load = fz;
            sw.slip = ((om * rad - vx).powi(2) + vy * vy).sqrt();
            let force = up * fs.max(0.0) + fwd * fx + side * fy;
            f += force;
            tq += (p - self.pos).cross(force);
        }
        // the body's extremes against the ground
        let w0 = 0.25 / h;
        let contact = |p: DVec3, n: DVec3, depth: f64, mu: f64, f: &mut DVec3, tq: &mut DVec3, v: DVec3, w: DVec3| -> f64 {
            let rr = p - self.pos;
            let rn = rr.cross(n);
            let m = 1.0 / (1.0 / shape.mass + rn.dot(iinv * rn));
            let vp = v + w.cross(rr);
            let vn = vp.dot(n);
            let fnorm = (m * w0 * w0 * depth.min(0.08) - 2.0 * 0.8 * m * w0 * vn).max(0.0);
            let vt = vp - n * vn;
            let want = -vt * (m / h * 0.3);
            let cap = mu * fnorm;
            let wl = want.length();
            let ft = if wl <= cap || wl < 1e-12 { want } else { want * (cap / wl) };
            let fc = n * fnorm + ft;
            *f += fc;
            *tq += rr.cross(fc);
            0.5 * m * vn.min(0.0).powi(2)
        };
        let (v, w) = (self.v, self.w);
        for &i in &shape.hull {
            let p = self.pos + r * shape.local[i];
            let (gh, gn) = sim.ground.at(p.x, p.z);
            let n = gn.normalize();
            let depth = (gh - p.y) * n.y;
            if depth > 0.0 {
                contact(p, n, depth, 0.6 * cfg.ground_friction * sim.ground.grip(p.x, p.z).peak.max(0.4), &mut f, &mut tq, v, w);
            }
        }
        // air drag
        let sp = self.v.length();
        f -= self.v * (0.5 * sim.air_density * 0.75 * sp * cfg.aero);
        // integrate
        self.v += f * (h / shape.mass);
        let iw = r * shape.inertia * r.transpose();
        self.w += iinv * (tq - self.w.cross(iw * self.w)) * h;
        if self.v.length_squared() > 150.0 * 150.0 {
            self.v *= 150.0 / self.v.length();
        }
        self.pos += self.v * h;
        let dq = DQuat::from_scaled_axis(self.w * h);
        self.rot = (dq * self.rot).normalize();
        super::water::push_rigid(sim, self, shape, h);
        super::bodies::touch_rigid(sim, self, shape, h);
    }
}

// ------------------------------------------------------------------ light and abstract levels

#[derive(Clone, Debug, Default)]
pub struct LightState {
    /// centre of mass (site frame)
    pub pos: DVec3,
    /// heading, radians (0 north / -Z, pi/2 east / +X)
    pub yaw: f64,
    pub speed: f64,
    pub yaw_rate: f64,
    pub steer: f64,
    /// height offset left from the level before, eased away
    pub y_off: f64,
    /// it came to this level at rest: parked, it stays at the height it stood at (on a deck, a ramp, a ferry, which
    /// this level's ground knows nothing of)
    pub stood: bool,
    /// how far the wheels have rolled, m (for drawing them)
    pub rolled: f64,
}

/// Something a car may have to slow down for.
#[derive(Clone, Copy, Debug)]
pub struct Neighbour {
    pub id: u32,
    pub pos: DVec3,
    pub vel: DVec3,
    /// where its nose points
    pub fwd: DVec3,
    pub half_len: f64,
    /// a car of the traffic (`LevelState::interact_only`)
    pub traffic: bool,
}

/// Driving limits of the light level and the autopilot.
pub const ACCEL: f64 = 2.5;
pub const BRAKE: f64 = 6.0;
pub const LAT_ACCEL: f64 = 3.5;
const GAP: f64 = 2.5;
/// between two traffic cars: less than any driver leaves
const LAST_GAP: f64 = 0.8;
const HEADWAY: f64 = 1.4;

#[allow(clippy::too_many_arguments)]
/// The speed a car on a path should aim for now: its target, the path's limit, slower for bends ahead, the
/// car in front, and the end of the path.
pub fn speed_goal(path: Option<&VehPath>, s: f64, target: f64, pos: DVec3, fwd: DVec3, half_len: f64, half_w: f64, me: u32, nbs: &[Neighbour]) -> f64 {
    let Some(p) = path else { return 0.0 };
    let mut v = target.min(p.limit(s));
    // bends: heading change over the next stretch
    for look in [8.0, 20.0, 40.0] {
        let (_, t0) = p.at(s);
        let (_, t1) = p.at(s + look);
        let ang = t0.dot(t1).clamp(-1.0, 1.0).acos();
        if ang > 0.02 {
            let kappa = ang / look;
            v = v.min((LAT_ACCEL / kappa).sqrt().max(3.0));
        }
    }
    let rem = p.remaining(s);
    v = v.min((2.0 * BRAKE * 0.5 * (rem - 1.0).max(0.0)).sqrt());
    let right = fwd.cross(DVec3::Y);
    // Traffic cars keep clear of each other through their drivers, who know the lanes and whose turn it is. Their
    // bodies look out only for the car right ahead that goes the same way, as a last resort: two that also braked
    // for whatever stands before the nose would face each other in a narrow street, or in a junction, for good
    let traffic = nbs.iter().any(|n| n.id == me && n.traffic);
    for nb in nbs {
        if nb.id == me {
            continue;
        }
        let rel = flat(nb.pos - pos);
        let ahead = rel.dot(fwd);
        let last_resort = traffic && nb.traffic;
        let (beside, keep) = if last_resort { (half_w, LAST_GAP) } else { (half_w + 1.2, GAP) };
        if ahead <= 0.0 || ahead > 80.0 || rel.dot(right).abs() > beside || (last_resort && nb.fwd.dot(fwd) < 0.95) {
            continue;
        }
        let gap = ahead - half_len - nb.half_len;
        let theirs = nb.vel.dot(fwd).max(0.0);
        v = v.min((theirs + (gap - keep) / HEADWAY).max(0.0));
    }
    v.max(0.0)
}

/// Pure-pursuit steering angle (radians, positive right) towards the path `look` metres ahead.
fn pursuit(path: &VehPath, s: f64, pos: DVec3, fwd: DVec3, wheelbase: f64, look: f64) -> f64 {
    let (tp, _) = path.at(s + look);
    let to = flat(tp - pos);
    let d = to.length().max(1e-3);
    let right = fwd.cross(DVec3::Y);
    let sin_a = to.dot(right) / d;
    (2.0 * wheelbase * sin_a / d).atan()
}

// ------------------------------------------------------------------ per-vehicle state

/// What a vehicle carries for the levels.
#[derive(Clone, Debug)]
pub struct LevelState {
    pub level: Level,
    /// the highest level this vehicle can run at (procedural cars: Rigid)
    pub max_level: Level,
    /// fixed by a caller (set_vehicle_level); the policy leaves it alone
    pub pinned: Option<Level>,
    pub reason: String,
    /// when the level last changed (s)
    pub since: f64,
    /// when it last touched another vehicle (s)
    pub last_contact: f64,
    pub shape: Shape,
    pub rigid: Option<RigidBody>,
    pub light: LightState,
    pub path: Option<VehPath>,
    /// led by hand at the light level: where its middle is to be (site frame), its heading and its speed (negative:
    /// backwards). For ways no path tells of, such as backing into a parking space
    pub led: Option<(DVec3, f64, f64)>,
    /// arc length along the path
    pub progress: f64,
    /// cruising speed wanted on the path (m/s)
    pub target_speed: f64,
    /// Rigid and Full cars with a path drive it themselves (pedals and steering)
    pub autopilot: bool,
    /// CPU time of its simulation last frame, ms
    pub cost_ms: f64,
    /// how far its lowest node was above (or into) the ground when it last left the soft body
    pub clearance: f64,
    /// a car whose own driver keeps it clear of cars like it (traffic): it goes Rigid only to interact with a
    /// physical car that is not such a car (the player's, a parked mod car) or after a collision, never because
    /// it is near the viewer or close behind another traffic car
    pub interact_only: bool,
    /// the car's measured suspension and steering (rig.rs), once it is known
    pub rig: Option<std::sync::Arc<super::rig::Rig>>,
    pub rig_key: String,
}

impl LevelState {
    pub fn new(sim: &Sim, def: &VehicleDef, max_level: Level) -> LevelState {
        LevelState {
            level: Level::Full,
            max_level,
            pinned: None,
            reason: "spawned".into(),
            since: f64::NEG_INFINITY,
            last_contact: f64::NEG_INFINITY,
            shape: Shape::from_sim(sim, def),
            rigid: None,
            light: LightState::default(),
            path: None,
            progress: 0.0,
            target_speed: 0.0,
            autopilot: true,
            cost_ms: 0.0,
            clearance: 0.0,
            led: None,
            interact_only: false,
            rig: None,
            rig_key: super::rig::start(def),
        }
    }

    /// Take the suspension rig's result when it is ready.
    pub fn take_rig(&mut self, sim: &mut Sim) {
        if self.rig.is_some() || self.rig_key.is_empty() {
            return;
        }
        let Some(r) = super::rig::get(&self.rig_key) else { return };
        self.set_rig(sim, r);
    }

    pub fn set_rig(&mut self, sim: &mut Sim, r: std::sync::Arc<super::rig::Rig>) {
        if r.lock > 0.1 {
            sim.aids.lock = r.lock;
        }
        if let Some(rb) = self.rigid.as_mut() {
            rb.apply_rig(&self.shape, &r, sim.gravity);
        }
        self.rig = Some(r);
    }

    /// Road-wheel angle at full lock, radians.
    pub fn lock(&self) -> f64 {
        self.rig.as_ref().map(|r| r.lock).filter(|l| *l > 0.1).unwrap_or(STEER_LOCK)
    }

    /// Pose for callers: (centre of mass, yaw, forward speed).
    pub fn pose(&self, sim: &Sim) -> (DVec3, f64, f64) {
        match self.level {
            Level::Light | Level::Abstract => (self.light.pos, self.light.yaw, self.light.speed),
            _ => {
                let (fwd, _, _) = sim.axes();
                (sim.com, yaw_of(fwd), sim.com_v.dot(fwd))
            }
        }
    }

    pub fn set_path(&mut self, path: Option<VehPath>, sim: &Sim) {
        self.path = path;
        let (pos, _, _) = self.pose(sim);
        self.progress = self.path.as_ref().map(|p| p.project(pos, None, 0.0)).unwrap_or(0.0);
    }
}

fn light_frame(pos: DVec3, yaw: f64, shape: &Shape, ground: &dyn Fn(f64, f64) -> f64) -> (DMat3, f64) {
    let f0 = fwd_of(yaw);
    let r0 = f0.cross(DVec3::Y);
    let (hl, hw) = (shape.wheelbase * 0.5, shape.half_width().max(0.5) * 0.8);
    let (pf, pb) = (pos + f0 * hl, pos - f0 * hl);
    let (pr, pl) = (pos + r0 * hw, pos - r0 * hw);
    let gf = DVec3::new(pf.x, ground(pf.x, pf.z), pf.z);
    let gb = DVec3::new(pb.x, ground(pb.x, pb.z), pb.z);
    let gr = DVec3::new(pr.x, ground(pr.x, pr.z), pr.z);
    let gl = DVec3::new(pl.x, ground(pl.x, pl.z), pl.z);
    let up = (gr - gl).cross(gf - gb).normalize_or(DVec3::Y);
    let up = if up.y < 0.0 { -up } else { up };
    let fwd = (f0 - up * f0.dot(up)).normalize_or(f0);
    let right = fwd.cross(up);
    let gh = (gf.y + gb.y + gr.y + gl.y) * 0.25;
    (DMat3::from_cols(right, up, -fwd), gh)
}

/// Light: place the nodes on the kept shape at the pose (for drawing and for what reads the soft body).
fn write_light(sim: &mut Sim, st: &LevelState, r: DMat3) {
    let l = &st.light;
    let wv = DVec3::Y * l.yaw_rate;
    let fwd = -r.col(2);
    for (i, p) in st.shape.local.iter().enumerate() {
        let d = r * *p;
        sim.x[i] = l.pos + d;
        sim.v[i] = fwd * l.speed + wv.cross(d);
    }
    // the wheels roll, and the front ones steer
    for (wi, wh) in st.shape.wheels.iter().enumerate() {
        let Some(sw) = sim.wheels.get_mut(wi) else { continue };
        sw.omega = l.speed / wh.radius;
        if wh.nodes.is_empty() {
            continue;
        }
        let q = DQuat::from_rotation_y(if wh.hub.z < 0.0 { -l.steer } else { 0.0 }) * DQuat::from_axis_angle(wh.axis, (l.rolled / wh.radius % std::f64::consts::TAU) * sw.fwd);
        for &i in &wh.nodes {
            sim.x[i] = l.pos + r * (wh.hub + q * (st.shape.local[i] - wh.hub));
        }
    }
    sim.com = l.pos;
    sim.com_v = fwd * l.speed;
}

/// Lowest collision node's height above the ground (negative: pressed in).
fn clearance(sim: &Sim, ground: &dyn Fn(f64, f64) -> f64) -> f64 {
    sim.x.iter().enumerate().filter(|(i, _)| sim.collide[*i] && !sim.strays.is(*i)).map(|(_, x)| x.y - ground(x.x, x.z)).fold(f64::MAX, f64::min)
}

/// Change the level of one vehicle, one level at a time, keeping its state.
pub fn transition(sim: &mut Sim, st: &mut LevelState, def: &VehicleDef, to: Level, ground: &dyn Fn(f64, f64) -> f64) -> Result<(), String> {
    let to = to.min(st.max_level);
    if to == Level::Abstract && st.path.is_none() {
        return Err("only a vehicle with a path can be abstract".into());
    }
    while st.level != to {
        let next = if to > st.level { st.level.up() } else { st.level.down() };
        match (st.level, next) {
            (Level::Full, Level::Rigid) => {
                sim.update_com();
                st.shape = Shape::from_sim(sim, def);
                st.clearance = clearance(sim, ground);
                let mut rb = RigidBody::from_sim(sim, &st.shape);
                if let Some(k) = &st.rig {
                    rb.apply_rig(&st.shape, k, sim.gravity);
                }
                st.rigid = Some(rb);
            }
            (Level::Rigid, Level::Full) => {
                let rb = st.rigid.take().ok_or("no rigid body")?;
                st.shape.leave_loose(rb.pos, true);
                rb.write_sim(sim, &st.shape, false, true);
                // no deeper into the ground than the soft body was when it went rigid (its tyres press in a
                // few millimetres where they carry the load)
                let low = clearance(sim, ground);
                let allowed = st.clearance.min(0.0).max(-0.02);
                if low < allowed {
                    let d = DVec3::new(0.0, allowed - low, 0.0);
                    for x in sim.x.iter_mut() {
                        *x += d;
                    }
                }
                sim.dt_rest = 0.0;
                sim.update_com();
            }
            (Level::Rigid, Level::Light) => {
                let rb = st.rigid.take().ok_or("no rigid body")?;
                let r = rb.mat();
                let fwd = -r.col(2);
                let yaw = yaw_of(fwd);
                let gh = ground(rb.pos.x, rb.pos.z);
                st.light = LightState { pos: rb.pos, yaw, speed: rb.v.dot(fwd), yaw_rate: rb.w.dot(r.col(1)), steer: 0.0, y_off: rb.pos.y - (gh + st.shape.com_height), stood: rb.v.length() < 0.3, rolled: rb.wheels.first().map(|w| w.angle).unwrap_or(0.0) * st.shape.wheels.first().map(|w| w.radius).unwrap_or(0.3) };
                if let Some(p) = &st.path {
                    st.progress = p.project(rb.pos, Some(st.progress), 50.0);
                }
                let (r2, _) = light_frame(st.light.pos, yaw, &st.shape, ground);
                write_light(sim, st, r2);
            }
            (Level::Light, Level::Rigid) => {
                let l = st.light.clone();
                let (r, gh) = light_frame(l.pos, l.yaw, &st.shape, ground);
                let pos = DVec3::new(l.pos.x, gh + st.shape.com_height + l.y_off, l.pos.z);
                let fwd = -r.col(2);
                let mut rb = RigidBody::new(&st.shape, pos, DQuat::from_mat3(&r).normalize(), fwd * l.speed, r.col(1) * l.yaw_rate, sim.gravity);
                for (wi, wh) in st.shape.wheels.iter().enumerate() {
                    if let Some(sw) = sim.wheels.get_mut(wi) {
                        sw.omega = l.speed / wh.radius;
                    }
                    rb.wheels[wi].angle = l.rolled / wh.radius;
                }
                if let Some(k) = &st.rig {
                    rb.apply_rig(&st.shape, k, sim.gravity);
                }
                rb.write_sim(sim, &st.shape, true, false);
                st.rigid = Some(rb);
            }
            (Level::Light, Level::Abstract) => {
                if let Some(p) = &st.path {
                    st.progress = p.project(st.light.pos, Some(st.progress), 50.0);
                }
            }
            (Level::Abstract, Level::Light) => {
                let p = st.path.as_ref().ok_or("no path")?;
                let (pt, tan) = p.at(st.progress);
                let yaw = yaw_of(tan);
                let (r, gh) = light_frame(DVec3::new(pt.x, 0.0, pt.z), yaw, &st.shape, ground);
                st.light.pos = DVec3::new(pt.x, gh + st.shape.com_height, pt.z);
                st.light.yaw = yaw;
                st.light.yaw_rate = 0.0;
                st.light.y_off = 0.0;
                write_light(sim, st, r);
            }
            _ => unreachable!(),
        }
        st.level = next;
    }
    Ok(())
}

/// Rebuild the level state from the soft body's nodes (after a repair or a teleport).
pub fn resync(sim: &mut Sim, st: &mut LevelState, def: &VehicleDef, ground: &dyn Fn(f64, f64) -> f64) {
    let level = st.level;
    sim.update_com();
    st.shape = Shape::from_sim(sim, def);
    st.rigid = None;
    st.level = Level::Full;
    let _ = transition(sim, st, def, level, ground);
}

fn step_light(sim: &mut Sim, st: &mut LevelState, me: u32, dt: f64, nbs: &[Neighbour], ground: &dyn Fn(f64, f64) -> f64) {
    if let Some((to, yaw, speed)) = st.led {
        let l = &mut st.light;
        let k = 1.0 - (-dt * 12.0).exp();
        let d = to - l.pos;
        l.pos += DVec3::new(d.x, 0.0, d.z) * k;
        let turn = (yaw - l.yaw + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
        l.yaw += turn * k;
        l.yaw_rate = turn * k / dt.max(1e-4);
        l.speed = speed;
        l.rolled += speed * dt;
        let wheels = if speed.abs() > 0.1 { (l.yaw_rate * st.shape.wheelbase / speed).atan().clamp(-0.6, 0.6) } else { l.steer };
        l.steer += (wheels - l.steer).clamp(-3.0 * dt, 3.0 * dt);
        l.stood = false;
        l.y_off *= (-dt * 3.0).exp();
        let (r, gh) = light_frame(l.pos, l.yaw, &st.shape, ground);
        l.pos.y = gh + st.shape.com_height + l.y_off;
        write_light(sim, st, r);
        return;
    }
    let hl = st.shape.half_len();
    let hw = st.shape.half_width();
    let l = &mut st.light;
    let fwd = fwd_of(l.yaw);
    if let Some(p) = &st.path {
        st.progress = p.project(l.pos, Some(st.progress), 30.0 + l.speed * dt * 4.0);
    }
    let goal = speed_goal(st.path.as_ref(), st.progress, st.target_speed, l.pos, fwd, hl, hw, me, nbs);
    l.speed += (goal - l.speed).clamp(-BRAKE * dt, ACCEL * dt);
    if l.speed.abs() < 0.02 && goal == 0.0 {
        l.speed = 0.0;
    }
    let wb = st.shape.wheelbase;
    let delta = match &st.path {
        Some(p) if p.points.len() >= 2 => pursuit(p, st.progress, l.pos, fwd, wb, (4.0 + 0.6 * l.speed.abs()).clamp(5.0, 25.0)).clamp(-0.6, 0.6),
        _ => 0.0,
    };
    // the hands take time: no jerk of the front wheels as the aim moves on
    l.steer += (delta - l.steer).clamp(-1.5 * dt, 1.5 * dt);
    let delta = l.steer;
    l.rolled += l.speed * dt;
    l.yaw_rate = l.speed / wb * delta.tan();
    let yaw_mid = l.yaw + l.yaw_rate * dt * 0.5;
    l.pos += fwd_of(yaw_mid) * (l.speed * dt);
    l.yaw += l.yaw_rate * dt;
    l.stood &= l.speed == 0.0 && st.path.is_none();
    if !l.stood {
        l.y_off *= (-dt * 3.0).exp();
    }
    let (r, gh) = light_frame(l.pos, l.yaw, &st.shape, ground);
    l.pos.y = gh + st.shape.com_height + l.y_off;
    write_light(sim, st, r);
}

fn step_abstract(sim: &mut Sim, st: &mut LevelState, dt: f64) {
    let Some(p) = &st.path else {
        st.light.speed = 0.0;
        return;
    };
    let l = &mut st.light;
    let goal = st.target_speed.min(p.limit(st.progress)).min((2.0 * BRAKE * 0.5 * (p.remaining(st.progress) - 1.0).max(0.0)).sqrt());
    l.speed += (goal - l.speed).clamp(-BRAKE * dt, ACCEL * dt);
    st.progress = p.wrap(st.progress + l.speed * dt);
    let (pt, tan) = p.at(st.progress);
    l.pos = DVec3::new(pt.x, l.pos.y, pt.z);
    l.yaw = yaw_of(tan);
    sim.com = l.pos;
    sim.com_v = tan * l.speed;
}

/// Pedals and steering for a Rigid or Full car driving its own path.
fn autopilot(sim: &mut Sim, st: &mut LevelState, me: u32, nbs: &[Neighbour]) {
    let Some(p) = &st.path else { return };
    let (fwd, _, _) = sim.axes();
    let f = flat(fwd).normalize_or(DVec3::NEG_Z);
    st.progress = p.project(sim.com, Some(st.progress), 40.0);
    let speed = sim.com_v.dot(f);
    let goal = speed_goal(Some(p), st.progress, st.target_speed, sim.com, f, st.shape.half_len(), st.shape.half_width(), me, nbs);
    let delta = pursuit(p, st.progress, sim.com, f, st.shape.wheelbase, (4.0 + 0.6 * speed.abs()).clamp(5.0, 25.0));
    let err = goal - speed;
    let lock = st.lock();
    let c = &mut sim.controls;
    c.steer = (delta / lock).clamp(-1.0, 1.0);
    if goal < 0.3 && speed.abs() < 0.5 {
        *c = Controls { steer: c.steer, handbrake: 1.0, ..Default::default() };
    } else {
        c.handbrake = 0.0;
        c.throttle = (err * 0.35).clamp(0.0, 1.0);
        // firm braking for a small excess (0.3 per m/s let it overshoot stop lines and queues by metres)
        c.brake = (-err * 0.7).clamp(0.0, 1.0);
    }
}

// ------------------------------------------------------------------ the policy

/// What the policy knows of each vehicle.
#[derive(Clone, Debug)]
pub struct PolicyCar {
    pub id: u32,
    pub pos: DVec3,
    pub vel: DVec3,
    pub yaw: f64,
    pub half_len: f64,
    pub half_w: f64,
    pub level: Level,
    pub max_level: Level,
    pub pinned: Option<Level>,
    pub has_path: bool,
    /// someone is pressing its pedals or steering (an agent with vehicle_control)
    pub controlled: bool,
    pub last_contact: f64,
    pub since: f64,
    /// see `LevelState::interact_only`
    pub interact_only: bool,
}

/// The level each car should have, and why.
pub fn decide(cars: &[PolicyCar], viewer: DVec3, driven: Option<u32>, cfg: &LevelCfg, now: f64) -> Vec<(Level, &'static str)> {
    let n = cars.len();
    let mut forced = vec![None::<&'static str>; n];
    for (i, c) in cars.iter().enumerate() {
        if driven == Some(c.id) {
            forced[i] = Some("driven");
        } else if now - c.last_contact < cfg.collision_hold {
            forced[i] = Some("collision");
        }
    }
    // near a collision: their boxes (moving on as they are) would overlap within near_time
    for i in 0..n {
        for j in i + 1..n {
            let (a, b) = (&cars[i], &cars[j]);
            if a.level == Level::Abstract || b.level == Level::Abstract {
                continue;
            }
            // two cars whose drivers keep them apart are not made physical for being close: a queue of Light
            // traffic cars promoted to Rigid at a stop line is how they used to rear-end each other
            if a.interact_only && b.interact_only {
                continue;
            }
            let reach = a.half_len + b.half_len + (a.vel - b.vel).length() * cfg.near_time + 1.0;
            if flat(a.pos - b.pos).length() > reach {
                continue;
            }
            if (0..=4).any(|k| {
                let t = cfg.near_time * k as f64 / 4.0;
                obb_overlap(a.pos + a.vel * t, a.yaw, a.half_len + 0.3, a.half_w + 0.3, b.pos + b.vel * t, b.yaw, b.half_len + 0.3, b.half_w + 0.3)
            }) && (a.vel - b.vel).length() > 0.5
            {
                forced[i].get_or_insert("near collision");
                forced[j].get_or_insert("near collision");
            }
        }
    }
    let dist: Vec<f64> = cars.iter().map(|c| flat(c.pos - viewer).length() + (c.pos.y - viewer.y).abs() * 0.5).collect();
    let hy = 1.0 + cfg.hysteresis.max(0.0);
    // effective distance: cars already at (or above) a level hold it a little longer
    let eff = |i: usize, lv: Level| if cars[i].level >= lv { dist[i] / hy } else { dist[i] };
    let mut want: Vec<(Level, &'static str)> = (0..n)
        .map(|i| {
            let c = &cars[i];
            let floor = if c.controlled { (Level::Rigid, "controlled") } else if c.has_path { (Level::Abstract, "far") } else { (Level::Light, "far") };
            let lvl = if eff(i, Level::Light) <= cfg.light_radius { (Level::Light, "visible") } else { floor };
            if lvl.0 >= floor.0 { lvl } else { floor }
        })
        .collect();
    // cars that go physical only to interact: next to a physical car that is not one of them (or the driven car)
    let partner: Vec<bool> = (0..n)
        .map(|i| {
            let c = &cars[i];
            c.interact_only
                && cars.iter().any(|o| {
                    !o.interact_only && (o.level.physical() || driven == Some(o.id)) && flat(o.pos - c.pos).length() < 30.0 + c.half_len + o.half_len + (o.vel - c.vel).length() * 2.0
                })
        })
        .collect();
    for i in 0..n {
        if cars[i].interact_only && partner[i] && forced[i].is_none() {
            forced[i] = Some("near a physical car");
        }
    }
    // budgets, nearest first
    for (lv, radius, budget, why) in [(Level::Full, cfg.full_radius, cfg.full_budget, "near the viewer"), (Level::Rigid, cfg.rigid_radius, cfg.rigid_budget, "nearby")] {
        let mut cand: Vec<usize> = (0..n).filter(|&i| forced[i].is_none() && !cars[i].interact_only && cars[i].pinned.is_none() && cars[i].max_level >= lv && eff(i, lv) <= radius && want[i].0 < lv).collect();
        cand.sort_by(|&a, &b| eff(a, lv).total_cmp(&eff(b, lv)));
        let used = (0..n).filter(|&i| forced[i].is_none() && !cars[i].interact_only && cars[i].pinned.is_none() && want[i].0 == lv).count();
        for &i in cand.iter().take(budget.saturating_sub(used)) {
            want[i] = (lv, why);
        }
    }
    // of the traffic cars only those in a crash, or about to be, are worth a soft body
    let mut soft: Vec<usize> = (0..n).filter(|&i| cars[i].interact_only && matches!(forced[i], Some("collision" | "near collision"))).collect();
    soft.sort_by(|&a, &b| ((forced[a] != Some("collision")), eff(a, Level::Full)).partial_cmp(&(forced[b] != Some("collision"), eff(b, Level::Full))).unwrap_or(std::cmp::Ordering::Equal));
    soft.truncate(cfg.crash_budget);
    for i in 0..n {
        let c = &cars[i];
        if let Some(why) = forced[i] {
            let full = !c.interact_only || driven == Some(c.id) || soft.contains(&i);
            want[i] = (if full { Level::Full } else { Level::Rigid }, why);
        }
        if let Some(p) = c.pinned {
            want[i] = (p, "pinned");
        }
        if want[i].0 == Level::Abstract && !c.has_path {
            want[i].0 = Level::Light;
        }
        want[i].0 = want[i].0.min(c.max_level);
        // demotions wait out the dwell time (promotions never wait)
        if want[i].0 < c.level && c.pinned.is_none() && now - c.since < cfg.min_dwell {
            want[i] = (c.level, "dwell");
        }
    }
    want
}

#[allow(clippy::too_many_arguments)]
/// Do two boxes on the ground (centre, yaw, half length along the heading, half width) overlap?
fn obb_overlap(pa: DVec3, ya: f64, la: f64, wa: f64, pb: DVec3, yb: f64, lb: f64, wb: f64) -> bool {
    let axes = |y: f64| {
        let f = fwd_of(y);
        (f, f.cross(DVec3::Y))
    };
    let (fa, ra) = axes(ya);
    let (fb, rb) = axes(yb);
    let d = flat(pb - pa);
    for ax in [fa, ra, fb, rb] {
        let pa_r = la * fa.dot(ax).abs() + wa * ra.dot(ax).abs();
        let pb_r = lb * fb.dot(ax).abs() + wb * rb.dot(ax).abs();
        if d.dot(ax).abs() > pa_r + pb_r {
            return false;
        }
    }
    true
}

// ------------------------------------------------------------------ the fleet: stepping all vehicles

/// One vehicle as the fleet steps it.
pub struct CarMut<'a> {
    pub id: u32,
    pub sim: &'a mut Sim,
    pub st: &'a mut LevelState,
    pub def: &'a VehicleDef,
    /// the player drives it (no autopilot)
    pub driven: bool,
    /// this car's own physics settings (a tuning's ABS, TCS, gearbox), if they differ
    pub cfg: Option<&'a PhysicsCfg>,
}

#[derive(Clone, Debug, Serialize)]
pub struct LevelChange {
    pub id: u32,
    pub from: Level,
    pub to: Level,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct CollisionEvent {
    pub a: u32,
    pub b: u32,
    /// impulse exchanged in the first frame of the contact, N s
    pub impulse: f64,
    /// speed at which their centres were closing when they met, m/s
    pub closing_speed: f64,
    pub position: [f64; 3],
    pub time: f64,
}

/// Timings of the last frame.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Timings {
    pub frame_ms: f64,
    /// CPU ms of all cars at each level (full, rigid, light, abstract) and how many
    pub level_ms: [f64; 4],
    pub level_count: [usize; 4],
    pub collision_ms: f64,
    pub policy_ms: f64,
    pub steps: usize,
    pub islands: usize,
    pub pairs: usize,
}

fn li(l: Level) -> usize {
    match l {
        Level::Full => 0,
        Level::Rigid => 1,
        Level::Light => 2,
        Level::Abstract => 3,
    }
}

#[derive(Default)]
pub struct Fleet {
    acc: f64,
    pairs: HashMap<(u32, u32), PairState>,
    /// level changes the policy made, for a caller to take (`take_changes`)
    pub changes: Vec<LevelChange>,
    pub recent: Vec<CollisionEvent>,
    pub timings: Timings,
    /// smoothed per-car ms by level
    pub avg_ms: [f64; 4],
    /// things that move and may be hit this frame (bodies.rs): set before `step`, pushed by it
    pub bodies: Vec<crate::coupling::Proxy>,
}

impl Fleet {
    #[allow(dead_code)]
    pub fn take_changes(&mut self) -> Vec<LevelChange> {
        std::mem::take(&mut self.changes)
    }

    /// Run the policy and apply its levels. Returns the changes made (also queued in `changes`).
    pub fn policy(&mut self, cars: &mut [CarMut], viewer: DVec3, cfg: &LevelCfg, ground: &dyn Fn(f64, f64) -> f64, now: f64) -> Vec<LevelChange> {
        let t0 = std::time::Instant::now();
        let driven = cars.iter().find(|c| c.driven).map(|c| c.id);
        let pcs: Vec<PolicyCar> = cars
            .iter()
            .map(|c| {
                let (pos, yaw, _) = c.st.pose(c.sim);
                let ctl = c.sim.controls;
                PolicyCar {
                    id: c.id,
                    pos,
                    vel: c.sim.com_v,
                    yaw,
                    half_len: c.st.shape.half_len(),
                    half_w: c.st.shape.half_width(),
                    level: c.st.level,
                    max_level: c.st.max_level,
                    pinned: c.st.pinned,
                    has_path: c.st.path.is_some(),
                    controlled: c.st.path.is_none() && (ctl.throttle > 0.0 || ctl.brake > 0.0 || ctl.steer != 0.0),
                    last_contact: c.st.last_contact,
                    since: c.st.since,
                    interact_only: c.st.interact_only,
                }
            })
            .collect();
        let want = if cfg.auto {
            decide(&pcs, viewer, driven, cfg, now)
        } else {
            // no policy: only pins, the driven car and collisions
            pcs.iter().map(|c| match c.pinned { Some(p) => (p, "pinned"), None if driven == Some(c.id) || now - c.last_contact < cfg.collision_hold => (Level::Full, "driven or collision"), None => (c.level, "kept") }).collect()
        };
        let mut out = vec![];
        for (c, (lv, why)) in cars.iter_mut().zip(want) {
            let lv = lv.min(c.st.max_level);
            if lv != c.st.level {
                let from = c.st.level;
                if super::decks::from_height(c.sim.com.y, || transition(c.sim, c.st, c.def, lv, ground)).is_ok() {
                    c.st.since = now;
                    c.st.reason = why.to_string();
                    out.push(LevelChange { id: c.id, from, to: c.st.level, reason: why.to_string() });
                }
            }
        }
        self.changes.extend(out.iter().cloned());
        self.timings.policy_ms = t0.elapsed().as_secs_f64() * 1000.0;
        out
    }

    /// Advance every vehicle by `dt`: soft and rigid ones in islands that are sub-stepped together with
    /// collisions between them; light and abstract ones once. Returns the collisions that began.
    pub fn step(&mut self, cars: &mut [CarMut], dt: f64, cfg: &PhysicsCfg, ground: &(dyn Fn(f64, f64) -> f64 + Sync), now: f64) -> Vec<CollisionEvent> {
        let t_frame = std::time::Instant::now();
        let lc = &cfg.levels;
        let h = 1.0 / cfg.rate.clamp(500.0, 8000.0);
        self.acc += dt.clamp(0.0, 0.1);
        let nsteps = ((self.acc / h) as usize).min((0.1 / h) as usize);
        self.acc -= nsteps as f64 * h;
        let mut tm = Timings { steps: nsteps, ..Default::default() };
        let nbs: Vec<Neighbour> = cars
            .iter()
            .filter(|c| c.st.level != Level::Abstract)
            .map(|c| {
                let (pos, yaw, _) = c.st.pose(c.sim);
                Neighbour { id: c.id, pos, vel: c.sim.com_v, fwd: fwd_of(yaw), half_len: c.st.shape.half_len(), traffic: c.st.interact_only }
            })
            .collect();
        // frame-level work of the physical cars
        for c in cars.iter_mut() {
            if c.st.level != Level::Full {
                c.st.shape.leave_loose(c.sim.com, false);
            }
            if !c.st.level.physical() {
                continue;
            }
            c.st.take_rig(c.sim);
            if c.st.autopilot && !c.driven && c.st.path.is_some() {
                autopilot(c.sim, c.st, c.id, &nbs);
            }
            c.sim.soft = c.st.level == Level::Full;
            c.sim.frame_begin(dt, c.cfg.unwrap_or(cfg));
        }
        // islands of physical cars whose boxes (grown by how far they can move this frame) overlap
        let phys: Vec<usize> = (0..cars.len()).filter(|&i| cars[i].st.level.physical()).collect();
        let boxes: Vec<(DVec3, DVec3)> = phys
            .iter()
            .map(|&i| {
                let c = &cars[i];
                let grow = c.sim.com_v.length() * dt * 1.5 + 0.5;
                let (lo, hi) = aabb_of(c.sim);
                (lo - DVec3::splat(grow), hi + DVec3::splat(grow))
            })
            .collect();
        let mut parent: Vec<usize> = (0..phys.len()).collect();
        fn find(p: &mut [usize], i: usize) -> usize {
            let mut i = i;
            while p[i] != i {
                p[i] = p[p[i]];
                i = p[i];
            }
            i
        }
        let mut pair_keys = vec![];
        if lc.collisions {
            for a in 0..phys.len() {
                for b in a + 1..phys.len() {
                    let (la, ha) = boxes[a];
                    let (lb, hb) = boxes[b];
                    if la.x <= hb.x && lb.x <= ha.x && la.y <= hb.y && lb.y <= ha.y && la.z <= hb.z && lb.z <= ha.z {
                        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
                        parent[ra] = rb;
                        let (ia, ib) = (cars[phys[a]].id, cars[phys[b]].id);
                        pair_keys.push((ia.min(ib), ia.max(ib)));
                    }
                }
            }
        }
        // things that move join the cars that can reach them (two cars at one crate are one island)
        let mut body_pairs: Vec<super::bodies::BodyPair> = vec![];
        if !self.bodies.is_empty() {
            let mut first: Vec<Option<usize>> = vec![None; self.bodies.len()];
            for (k, &i) in phys.iter().enumerate() {
                for p in super::bodies::body_pairs(i, cars[i].sim, &self.bodies, dt) {
                    match first[p.body] {
                        Some(o) => {
                            let (ra, rb) = (find(&mut parent, k), find(&mut parent, o));
                            parent[ra] = rb;
                        }
                        None => first[p.body] = Some(k),
                    }
                    body_pairs.push(p);
                }
            }
        }
        // closing speeds of the candidate pairs, for the events
        let mut closing: HashMap<(u32, u32), f64> = HashMap::new();
        for &(ia, ib) in &pair_keys {
            let a = cars.iter().find(|c| c.id == ia).unwrap();
            let b = cars.iter().find(|c| c.id == ib).unwrap();
            let d = (b.sim.com - a.sim.com).normalize_or_zero();
            closing.insert((ia, ib), (a.sim.com_v - b.sim.com_v).dot(d));
        }
        tm.pairs = pair_keys.len();
        // group the cars by island
        let mut island_of: HashMap<usize, usize> = HashMap::new();
        let mut member: Vec<Option<usize>> = vec![None; cars.len()];
        for (k, &i) in phys.iter().enumerate() {
            let root = find(&mut parent, k);
            let n = island_of.len();
            let isl = *island_of.entry(root).or_insert(n);
            member[i] = Some(isl);
        }
        let n_isl = island_of.len();
        tm.islands = n_isl;
        // each island takes its bodies and the pairs with them
        let mut isl_bodies: Vec<Loose> = (0..n_isl).map(|_| Loose::default()).collect();
        if !body_pairs.is_empty() {
            let mut place: Vec<usize> = vec![0; cars.len()];
            let mut count = vec![0; n_isl];
            for (i, m) in member.iter().enumerate() {
                if let Some(k) = m {
                    place[i] = count[*k];
                    count[*k] += 1;
                }
            }
            let mut moved: Vec<Option<usize>> = vec![None; self.bodies.len()];
            for mut p in body_pairs {
                let isl = &mut isl_bodies[member[p.car].unwrap()];
                let at = *moved[p.body].get_or_insert_with(|| {
                    isl.bodies.push((p.body, self.bodies[p.body].clone()));
                    isl.bodies.len() - 1
                });
                p.car = place[p.car];
                p.body = at;
                isl.pairs.push(p);
            }
        }
        let mut buckets: Vec<Vec<&mut CarMut>> = (0..n_isl).map(|_| vec![]).collect();
        let mut rest: Vec<&mut CarMut> = vec![];
        for (i, c) in cars.iter_mut().enumerate() {
            match member[i] {
                Some(k) => buckets[k].push(c),
                None => rest.push(c),
            }
        }
        // take each island's pair states out of the map
        let mut isl_pairs: Vec<Vec<((u32, u32), PairState)>> = (0..n_isl).map(|_| vec![]).collect();
        for key in &pair_keys {
            let k = buckets.iter().position(|b| b.iter().any(|c| c.id == key.0)).unwrap();
            let st = self.pairs.remove(key).unwrap_or_default();
            isl_pairs[k].push((*key, st));
        }
        // (on the frame's own threads: on the shared ones the frame would wait for whatever else runs there)
        let results: Vec<(Vec<((u32, u32), PairState)>, f64)> = crate::engine::frame_pool().install(|| {
            buckets
                .par_iter_mut()
                .zip(isl_pairs.into_par_iter())
                .zip(isl_bodies.par_iter_mut())
                .map(|((bucket, mut pairs), loose)| {
                    let t_col = run_island(bucket, &mut pairs, loose, nsteps, h, cfg, now);
                    (pairs, t_col)
                })
                .collect()
        });
        for (i, b) in isl_bodies.into_iter().flat_map(|l| l.bodies) {
            self.bodies[i] = b;
        }
        // contacts: events for those that began, and the collision hold on both cars
        let mut events = vec![];
        let mut touched: Vec<u32> = vec![];
        let mut live: HashMap<(u32, u32), PairState> = HashMap::new();
        for (pairs, t_col) in results {
            tm.collision_ms += t_col;
            for (key, mut st) in pairs {
                if st.frame_contacts > 0 {
                    touched.push(key.0);
                    touched.push(key.1);
                    if !st.touching {
                        st.touching = true;
                        events.push(CollisionEvent { a: key.0, b: key.1, impulse: st.frame_impulse, closing_speed: closing.get(&key).copied().unwrap_or(0.0), position: st.point.to_array(), time: now });
                    }
                } else if now - st.last_contact > 0.5 {
                    st.touching = false;
                    st.episode_impulse = 0.0;
                }
                live.insert(key, st);
            }
        }
        // pairs that were not candidates this frame are forgotten after a while
        self.pairs.retain(|_, st| now - st.last_contact < 2.0);
        self.pairs.extend(live);
        // light and abstract cars: each for itself, side by side when there are many (the ground under four wheels is
        // the dear part, and a busy street has hundreds of them)
        let one = |c: &mut &mut CarMut| {
            let t = std::time::Instant::now();
            match c.st.level {
                Level::Light => super::decks::from_height(c.sim.com.y, || step_light(c.sim, c.st, c.id, dt, &nbs, ground)),
                Level::Abstract => step_abstract(c.sim, c.st, dt),
                _ => {}
            }
            c.st.cost_ms = t.elapsed().as_secs_f64() * 1000.0;
        };
        if rest.len() >= 16 {
            crate::engine::frame_pool().install(|| rest.par_iter_mut().with_min_len(4).for_each(one));
        } else {
            rest.iter_mut().for_each(one);
        }
        for c in buckets.iter_mut().flatten().chain(rest.iter_mut()) {
            if touched.contains(&c.id) {
                c.st.last_contact = now;
            }
            let k = li(c.st.level);
            tm.level_ms[k] += c.st.cost_ms;
            tm.level_count[k] += 1;
        }
        for k in 0..4 {
            if tm.level_count[k] > 0 {
                let per = tm.level_ms[k] / tm.level_count[k] as f64;
                self.avg_ms[k] = if self.avg_ms[k] == 0.0 { per } else { self.avg_ms[k] * 0.95 + per * 0.05 };
            }
        }
        tm.policy_ms = self.timings.policy_ms;
        tm.frame_ms = t_frame.elapsed().as_secs_f64() * 1000.0;
        self.timings = tm;
        for e in &events {
            self.recent.push(e.clone());
        }
        if self.recent.len() > 32 {
            let cut = self.recent.len() - 32;
            self.recent.drain(..cut);
        }
        events
    }
}

fn aabb_of(sim: &Sim) -> (DVec3, DVec3) {
    let mut lo = DVec3::splat(f64::MAX);
    let mut hi = DVec3::splat(f64::MIN);
    for (i, x) in sim.x.iter().enumerate() {
        // (a piece on the road is in the way only while the car is beside it)
        if sim.collide[i] && (!sim.strays.is(i) || x.distance_squared(sim.com) < 36.0) {
            lo = lo.min(*x);
            hi = hi.max(*x);
        }
    }
    if lo.x > hi.x {
        (sim.com, sim.com)
    } else {
        (lo, hi)
    }
}

/// The things that move in one island: (place in `Fleet::bodies`, the thing), and which car can reach which.
#[derive(Default)]
struct Loose {
    bodies: Vec<(usize, crate::coupling::Proxy)>,
    pairs: Vec<super::bodies::BodyPair>,
}

impl Loose {
    fn step(&mut self, cars: &mut [&mut CarMut], h: f64) {
        for p in self.pairs.iter_mut() {
            let c = &mut cars[p.car];
            super::bodies::touch_body(c.sim, c.st, &mut self.bodies[p.body].1, p, h);
        }
        for (_, b) in self.bodies.iter_mut() {
            b.advance(h);
        }
    }
}

/// Sub-step one island. Returns the ms spent on collisions.
fn run_island(cars: &mut [&mut CarMut], pairs: &mut [((u32, u32), PairState)], loose: &mut Loose, nsteps: usize, h: f64, cfg: &PhysicsCfg, now: f64) -> f64 {
    let t0 = std::time::Instant::now();
    let mut t_col = 0.0;
    for (_, st) in pairs.iter_mut() {
        st.begin_frame();
    }
    let coupled = cars.len() > 1 && !pairs.is_empty();
    if !coupled {
        if loose.pairs.is_empty() {
            for c in cars.iter_mut() {
                let t = std::time::Instant::now();
                step_car(c, nsteps, h, cfg, false);
                c.st.cost_ms = t.elapsed().as_secs_f64() * 1000.0;
            }
            return 0.0;
        }
        for _ in 0..nsteps {
            for c in cars.iter_mut() {
                move_car(c, 1, h, cfg);
            }
            loose.step(cars, h);
        }
        for c in cars.iter_mut() {
            finish_car(c);
        }
        let per = t0.elapsed().as_secs_f64() * 1000.0 / cars.len() as f64;
        for c in cars.iter_mut() {
            c.st.cost_ms = per;
        }
        return 0.0;
    }
    let idx: HashMap<u32, usize> = cars.iter().enumerate().map(|(i, c)| (c.id, i)).collect();
    for k in 0..nsteps {
        let sub_time = now + k as f64 * h;
        for c in cars.iter_mut() {
            step_car(c, 1, h, cfg, true);
        }
        let tc = std::time::Instant::now();
        for (key, st) in pairs.iter_mut() {
            let (ia, ib) = (idx[&key.0], idx[&key.1]);
            let (lo, hi) = (ia.min(ib), ia.max(ib));
            let (left, right) = cars.split_at_mut(hi);
            let (ca, cb) = (&mut *left[lo], &mut *right[0]);
            let (ta, tb) = (&ca.def.triangles, &cb.def.triangles);
            let mut ba = body_of(ca.sim, ca.st);
            let mut bb = body_of(cb.sim, cb.st);
            collide::step_pair(&mut ba, ta, &mut bb, tb, st, h, &cfg.levels.contact, sub_time);
        }
        if !loose.pairs.is_empty() {
            loose.step(cars, h);
        }
        t_col += tc.elapsed().as_secs_f64() * 1000.0;
    }
    for c in cars.iter_mut() {
        finish_car(c);
    }
    let per = (t0.elapsed().as_secs_f64() * 1000.0 - t_col) / cars.len() as f64;
    for c in cars.iter_mut() {
        c.st.cost_ms = per;
    }
    t_col
}

fn body_of<'a>(sim: &'a mut Sim, st: &'a mut LevelState) -> Body<'a> {
    match st.rigid.as_mut() {
        Some(rb) if st.level == Level::Rigid => {
            let iinv = rb.inertia_inv_world(&st.shape);
            Body::Rigid { sim, rb, shape: &st.shape, iinv }
        }
        _ => Body::Soft(sim),
    }
}

/// `n` solver steps of one physical car, without what follows from them (`finish_car`).
fn move_car(c: &mut CarMut, n: usize, h: f64, cfg: &PhysicsCfg) {
    let cfg = c.cfg.unwrap_or(cfg);
    match (c.st.level, c.st.rigid.as_mut()) {
        (Level::Full, _) => (0..n).for_each(|_| c.sim.step(h, cfg)),
        (Level::Rigid, Some(rb)) => (0..n).for_each(|_| rb.step(c.sim, &c.st.shape, h, cfg)),
        _ => {}
    }
}

/// `n` solver steps of one physical car. `coupled`: other cars read its nodes every step.
fn step_car(c: &mut CarMut, n: usize, h: f64, cfg: &PhysicsCfg, coupled: bool) {
    move_car(c, n, h, cfg);
    match c.st.level {
        Level::Full => {
            if !coupled {
                c.sim.update_com();
            }
        }
        Level::Rigid => {
            let Some(rb) = c.st.rigid.as_mut() else { return };
            // nodes follow every step while coupled (the other car tests against them), else once a frame
            rb.write_sim(c.sim, &c.st.shape, !coupled, false);
        }
        _ => {}
    }
}

fn finish_car(c: &mut CarMut) {
    match c.st.level {
        Level::Full => c.sim.update_com(),
        Level::Rigid => {
            if let Some(rb) = &c.st.rigid {
                rb.write_sim(c.sim, &c.st.shape, true, false);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
