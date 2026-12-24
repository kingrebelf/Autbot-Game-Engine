//! A car in water. It is not a boat, but it does not sink like a stone either: it displaces water with its
//! metal and tyres and, for a while, with the air shut in under the bonnet, in the cabin and in the boot.
//! Water comes in through the gaps: under the bonnet in seconds, into the cabin and the boot over some tens (sooner
//! through broken doors and windows). So a car driven into a lake floats at first, goes down by the nose because
//! the engine bay fills first, and sinks when the cabin has filled.
//!
//! Once a frame [`prepare`] works out the lift, the drag and the leaks as one force and one moment on the whole car;
//! each step then only adds the acceleration ([`push`], [`push_rigid`]). They act on every node by its mass, so
//! water does not bend a car. The engine stops when its air intake is under water and starts again when it has been
//! dry for a while.
//!
//! Boats keep their own model (`profiles.rs`); the caller marks them with [`Flood::boat`].

use super::levels::{body_frame, RigidBody, Shape};
use super::sim::Sim;
use crate::physics::WATER_DENSITY;
use glam::{DMat3, DVec3};

/// The water where a car is: a plane that follows the waves.
#[derive(Clone, Copy, Debug)]
pub struct Water {
    /// a point of the surface over the car, and the surface's normal
    pub at: DVec3,
    pub n: DVec3,
    /// how the water moves: the current, and up and down with the waves
    pub v: DVec3,
}

/// A space in the car that holds air until water gets in.
#[derive(Clone, Copy, Debug)]
struct Cell {
    /// centre and half sizes in the body frame (from the centre of mass)
    c: DVec3,
    half: DVec3,
    /// m^3 of space, m^3 of water in it, m^2 of gaps
    vol: f64,
    water: f64,
    gap: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Flood {
    /// the water here this frame (set by the caller; None: the sea of `Sim::ground`, if any)
    pub water: Option<Water>,
    /// it has a boat's hull (a water profile): only the old light lift and drag on its nodes
    pub boat: bool,
    /// share of the car's box under water, 0..1
    pub wet: f64,
    /// the engine drowned
    pub stalled: bool,
    /// speed (m/s) at which it broke the surface this frame
    pub splash: f64,
    cells: Vec<Cell>,
    /// the body's box in the body frame
    lo: DVec3,
    hi: DVec3,
    /// this frame's acceleration and turning, about `com`
    a: DVec3,
    alpha: DVec3,
    com: DVec3,
    active: bool,
    drowned: f64,
    dry: f64,
}

/// Share of the body's box: the engine bay, the cabin, the boot (as spaces), and how leaky they are, m^2.
const BAY: (f64, f64) = (0.075, 0.20);
const CABIN: (f64, f64) = (0.26, 0.030);
const BOOT: (f64, f64) = (0.045, 0.010);

impl Flood {
    /// Share of the car's spaces that is full of water.
    pub fn flooded(&self) -> f64 {
        let v: f64 = self.cells.iter().map(|c| c.vol).sum();
        if v > 0.0 { self.cells.iter().map(|c| c.water).sum::<f64>() / v } else { 0.0 }
    }

    /// Pumped out and dried (a repair).
    pub fn dry_out(&mut self) {
        for c in self.cells.iter_mut() {
            c.water = 0.0;
        }
        (self.stalled, self.drowned) = (false, 0.0);
    }

    fn build(&mut self, sim: &Sim, rt: DMat3) {
        let (mut lo, mut hi) = (DVec3::MAX, DVec3::MIN);
        for (i, x) in sim.x.iter().enumerate() {
            if sim.collide[i] && sim.wheel_of(i) < 0 {
                let p = rt * (*x - sim.com);
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        if lo.x >= hi.x {
            (lo, hi) = (DVec3::new(-0.8, -0.3, -2.0), DVec3::new(0.8, 0.9, 2.0));
        }
        (self.lo, self.hi) = (lo, hi);
        let s = hi - lo;
        let vol = s.x * s.y * s.z;
        // (z runs from the nose at `lo.z` to the tail; the cabin reaches up to the roof, the others to the sills)
        let cell = |z0: f64, z1: f64, y1: f64, (share, gap): (f64, f64)| Cell {
            c: DVec3::new((lo.x + hi.x) * 0.5, lo.y + s.y * y1 * 0.5, lo.z + s.z * (z0 + z1) * 0.5),
            half: DVec3::new(s.x * 0.45, s.y * y1 * 0.5, s.z * (z1 - z0) * 0.5),
            vol: share * vol,
            water: 0.0,
            gap,
        };
        self.cells = vec![cell(0.03, 0.27, 0.6, BAY), cell(0.27, 0.78, 0.95, CABIN), cell(0.78, 0.98, 0.65, BOOT)];
    }
}

/// How much of a box (half sizes `half`, axes the columns of `r`, centre `c`) is under the plane, taken as an even
/// share of its height along the normal; and the centre of that part.
fn under(c: DVec3, half: DVec3, r: &DMat3, w: &Water) -> (f64, DVec3, f64) {
    let e = (r.x_axis.dot(w.n).abs() * half.x + r.y_axis.dot(w.n).abs() * half.y + r.z_axis.dot(w.n).abs() * half.z).max(0.01);
    let depth = (w.at - c).dot(w.n);
    let s = ((depth + e) / (2.0 * e)).clamp(0.0, 1.0);
    // the wet part of a tilted box lies towards its low side
    let low = -(r.x_axis * (r.x_axis.dot(w.n) * half.x * half.x) + r.y_axis * (r.y_axis.dot(w.n) * half.y * half.y) + r.z_axis * (r.z_axis.dot(w.n) * half.z * half.z)) / e;
    (s, c + low * (1.0 - s), e)
}

/// Before a frame's steps: the water's pull on the car, and what leaks in.
pub fn prepare(sim: &mut Sim, dt: f64) {
    let mut f = std::mem::take(&mut sim.flood);
    let was = f.wet;
    (f.active, f.splash) = (false, 0.0);
    let water = f.water.or(sim.ground.sea.map(|s| Water { at: DVec3::new(sim.com.x, s, sim.com.z), n: DVec3::Y, v: DVec3::ZERO }));
    let near = water.filter(|w| (sim.com - w.at).dot(w.n) < 6.0);
    if dt <= 0.0 || f.boat || near.is_none() {
        if near.is_none() {
            f.wet = 0.0;
            dry(&mut f, dt);
        }
        sim.flood = f;
        return;
    }
    let w = near.unwrap();
    let r = body_frame(sim);
    if f.cells.is_empty() {
        f.build(sim, r.transpose());
    }
    let mut force = DVec3::ZERO;
    let mut turn = DVec3::ZERO;
    let com = sim.com;
    let g = sim.gravity;
    let mass = sim.mass.max(1.0);
    let size = f.hi - f.lo;
    let mid = (f.lo + f.hi) * 0.5;
    let mut push = |at: DVec3, f: DVec3| {
        force += f;
        turn += (at - com).cross(f);
    };
    // its metal, glass and plastic (in the lower half of the body), and the air in its tyres
    let (s, at, _) = under(com + r * DVec3::new(mid.x, f.lo.y + size.y * 0.35, mid.z), size * DVec3::new(0.45, 0.35, 0.48), &r, &w);
    push(at, w.n * (WATER_DENSITY * g * s * mass / 5500.0));
    for wh in &sim.wheels {
        let hub = (sim.x[wh.def.node1] + sim.x[wh.def.node2]) * 0.5;
        let rad = wh.def.radius.max(0.05);
        let s = (((w.at - hub).dot(w.n) + rad) / (2.0 * rad)).clamp(0.0, 1.0);
        if s > 0.0 && !wh.punctured {
            push(hub, w.n * (WATER_DENSITY * g * s * 0.7 * std::f64::consts::PI * rad * rad * 0.2));
        }
    }
    // the shut-in air, and the water that takes its place
    let broken = (sim.damage.groups.len() as f64 * 0.04).min(0.6);
    let mut any = s > 0.0;
    for (i, c) in f.cells.iter_mut().enumerate() {
        let (s, at, e) = under(com + r * c.c, c.half, &r, &w);
        any |= s > 0.0;
        let inside = c.water / c.vol;
        let head = (s - inside) * 2.0 * e;
        let gap = c.gap + if i == 1 { broken } else { 0.0 };
        // (what was let in runs out again when the car is lifted out)
        c.water = (c.water + head.signum() * 0.6 * gap * (2.0 * g * head.abs()).sqrt() * dt).clamp(0.0, c.vol);
        push(at, w.n * (WATER_DENSITY * g * (s * c.vol - c.water)));
    }
    // Drag of the nose, the middle and the tail, each by its own motion through the water: along the car it slips,
    // sideways and flat on it does not. Taken implicitly, so it only ever slows.
    let mut wet = 0.0;
    let omega = spin_of(sim, com, mass);
    let mut inertia = DMat3::ZERO;
    for (x, m) in sim.x.iter().zip(&sim.m) {
        let d = *x - com;
        inertia += (DMat3::IDENTITY * d.length_squared() - DMat3::from_cols(d * d.x, d * d.y, d * d.z)) * *m;
    }
    for k in 0..3 {
        let half = DVec3::new(size.x * 0.5, size.y * 0.5, size.z / 6.0);
        let c = com + r * DVec3::new(mid.x, mid.y, f.lo.z + size.z * (k as f64 + 0.5) / 3.0);
        let (s, at, _) = under(c, half, &r, &w);
        wet += s / 3.0;
        if s <= 0.0 {
            continue;
        }
        let v = r.transpose() * (sim.com_v + omega.cross(at - com) - w.v);
        let area = DVec3::new(size.y * size.z / 3.0 * 1.1, size.x * size.z / 3.0 * 1.1, size.x * size.y * if k == 1 { 0.15 } else { 0.35 });
        let q = area * v.abs() * (0.5 * WATER_DENSITY * s) + DVec3::splat(mass * 0.15 * s);
        let m = mass / 3.0;
        push(at, r * -(v * q / (DVec3::ONE + q * (dt / m))));
    }
    f.wet = wet;
    if !any && wet <= 0.0 {
        dry(&mut f, dt);
        sim.flood = f;
        return;
    }
    if was <= 0.0 && wet > 0.0 {
        f.splash = -(sim.com_v - w.v).dot(w.n);
        if f.splash < 1.0 {
            // (driven in along the bottom)
            f.splash = f.splash.max((sim.com_v - w.v).length() * 0.5);
        }
    }
    f.active = true;
    f.com = com;
    f.a = force / mass;
    f.alpha = if inertia.determinant().abs() > 1e-6 { inertia.inverse() * turn } else { DVec3::ZERO };
    // the air intake, behind the grille at the height of the headlights
    let intake = com + r * DVec3::new(mid.x, f.lo.y + size.y * 0.52, f.lo.z + size.z * 0.12);
    if (w.at - intake).dot(w.n) > 0.0 {
        f.drowned += dt;
        f.dry = 0.0;
        if f.drowned > 0.4 && !f.stalled {
            f.stalled = true;
            sim.news.push("engine flooded".into());
        }
    } else {
        dry_engine(&mut f, dt);
    }
    sim.flood = f;
}

fn dry_engine(f: &mut Flood, dt: f64) {
    f.drowned = 0.0;
    f.dry += dt;
    if f.dry > 5.0 {
        f.stalled = false;
    }
}

fn dry(f: &mut Flood, dt: f64) {
    dry_engine(f, dt);
    for c in f.cells.iter_mut() {
        // (out of the water it all runs out where it came in)
        c.water = (c.water - c.gap * 1.5 * dt).max(0.0);
    }
}

/// The turning of the car as a whole, rad/s.
fn spin_of(sim: &Sim, com: DVec3, mass: f64) -> DVec3 {
    // from the frame's reference nodes: how fast the nose moves about the middle, and the roof
    let r = body_frame(sim);
    let (mut l, mut i) = (DVec3::ZERO, DVec3::splat(1e-6));
    let vc = sim.x.iter().enumerate().map(|(k, _)| sim.v[k] * sim.m[k]).sum::<DVec3>() / mass;
    for k in 0..sim.x.len() {
        if sim.wheel_of(k) >= 0 {
            continue;
        }
        let d = r.transpose() * (sim.x[k] - com);
        let v = r.transpose() * (sim.v[k] - vc);
        l += d.cross(v) * sim.m[k];
        i += DVec3::new(d.y * d.y + d.z * d.z, d.x * d.x + d.z * d.z, d.x * d.x + d.y * d.y) * sim.m[k];
    }
    r * (l / i)
}

/// A drowned engine does not turn; in gear it holds the wheels it drives.
fn stall(sim: &mut Sim) {
    sim.drivetrain.applied.throttle = 0.0;
    sim.drivetrain.omega = 0.0;
}

/// Every step of a soft car.
#[inline]
pub fn push(sim: &mut Sim, h: f64) {
    if sim.flood.stalled {
        stall(sim);
    }
    if sim.flood.boat {
        let Some(s) = sim.flood.water.map(|w| w.at.y).or(sim.ground.sea) else { return };
        for i in 0..sim.x.len() {
            if sim.collide[i] && sim.x[i].y < s {
                let sub = (s - sim.x[i].y).min(0.5) / 0.5;
                sim.v[i].y += sim.gravity * 0.55 * sub * h;
                sim.v[i] *= 1.0 - (1.5 * sub * h).min(0.5);
            }
        }
        return;
    }
    if !sim.flood.active {
        return;
    }
    let (a, w) = (sim.flood.a * h, sim.flood.alpha * h);
    let com = sim.flood.com;
    for (v, x) in sim.v.iter_mut().zip(&sim.x) {
        *v += a + w.cross(*x - com);
    }
    sim.flood.com += sim.com_v * h;
}

/// Every step of a rigid car.
#[inline]
pub fn push_rigid(sim: &mut Sim, rb: &mut RigidBody, _shape: &Shape, h: f64) {
    if sim.flood.stalled {
        stall(sim);
    }
    if sim.flood.active {
        rb.v += sim.flood.a * h;
        rb.w += sim.flood.alpha * h;
    }
}

#[cfg(test)]
mod tests;
