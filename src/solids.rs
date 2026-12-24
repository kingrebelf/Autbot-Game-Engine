//! What a walker bumps into and stands on among the entities: walls, floors, stairs, furniture, crates.
//!
//! Boxes keep their real shape and turn (a doorway is as wide as it looks, a ramp is walked up), cylinders and
//! spheres are round, and models of unknown shape keep a round column as wide as their biggest side. A walker is an
//! upright column: what is lower than a step it steps onto, what is above its chest it ducks or bumps its head on,
//! the rest pushes it aside.

use crate::scene::Entity;
use glam::{DMat3, DVec3, Vec3};

/// Highest rise stepped onto without a jump (a stair is under 0.23 m, a seat is 0.45 m).
pub const STEP: f64 = 0.42;
/// Things whose underside is this far above the feet do not push a walker aside.
const DUCK: f64 = 1.35;
/// Tops leaning more than this (cosine to the vertical) are not stood on.
const MIN_UP: f64 = 0.62;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Box,
    /// upright, `half.x` = radius, `half.y` = half height
    Round,
    /// a round column of unknown shape: pushes aside, is not stood on
    Column,
}

/// One solid entity near a walker, in the frame of the body it is on.
#[derive(Clone, Copy, Debug)]
pub struct Solid {
    kind: Kind,
    centre: DVec3,
    /// unit axes: across, up, along
    ax: DMat3,
    half: DVec3,
}

impl Solid {
    /// The solid an entity makes, standing at `centre` in a site frame with axes `frame` (east, up, south).
    pub fn of(e: &Entity, centre: DVec3, frame: DMat3) -> Solid {
        let s = Vec3::from(e.scale).abs().as_dvec3() * 0.5;
        let ax = frame * DMat3::from_quat(e.rotation_quat().as_dquat().normalize());
        let level = ax.y_axis.dot(frame.y_axis).abs() > 0.99;
        let (kind, half) = match e.mesh.as_str() {
            "cylinder" | "capsule" if level => (Kind::Round, DVec3::new(s.x.max(s.z), s.y, 0.0)),
            "sphere" => (Kind::Column, DVec3::splat(s.max_element())),
            "cone" if level => (Kind::Column, DVec3::new(s.x.max(s.z) * 0.7, s.y, 0.0)),
            "plane" => (Kind::Box, DVec3::new(s.x, 0.02, s.z)),
            "cube" | "cylinder" | "capsule" | "cone" => (Kind::Box, s),
            m if m.starts_with("arch:") => (Kind::Box, s),
            m if m.starts_with("tree:") => (Kind::Column, DVec3::new(0.35 * s.y * 2.0, 5.0 * s.y * 2.0, 0.0)),
            _ => (Kind::Column, DVec3::splat(s.max_element())),
        };
        Solid { kind, centre, ax: if kind == Kind::Box { ax } else { frame }, half }
    }

    /// A round thing of radius `r`.
    pub fn ball(centre: DVec3, r: f64) -> Solid {
        let up = centre.normalize_or(DVec3::Y);
        let ex = up.any_orthonormal_vector();
        Solid { kind: Kind::Column, centre, ax: DMat3::from_cols(ex, up, ex.cross(up)), half: DVec3::splat(r) }
    }

    /// Radius of a ball round it.
    pub fn reach(&self) -> f64 {
        if self.kind == Kind::Box { self.half.length() } else { self.half.x.hypot(self.half.y) }
    }

    pub fn centre(&self) -> DVec3 {
        self.centre
    }

    fn local(&self, p: DVec3) -> DVec3 {
        self.ax.transpose() * (p - self.centre)
    }

    /// The span of the upright line through `q` (local) inside the box, along `u` (local up).
    fn span(&self, q: DVec3, u: DVec3) -> Option<(f64, f64, f64)> {
        let (mut lo, mut hi, mut top) = (f64::MIN, f64::MAX, 1.0);
        for i in 0..3 {
            if u[i].abs() < 1e-6 {
                if q[i].abs() > self.half[i] {
                    return None;
                }
                continue;
            }
            let (a, b) = ((-self.half[i] - q[i]) / u[i], (self.half[i] - q[i]) / u[i]);
            lo = lo.max(a.min(b));
            if a.max(b) < hi {
                hi = a.max(b);
                top = u[i].abs();
            }
        }
        (hi >= lo).then_some((lo, hi, top))
    }

    /// The rise from feet at `p` to the top of this solid under or just above them, if it is within a step.
    pub fn floor(&self, p: DVec3, up: DVec3) -> Option<f64> {
        let d = p - self.centre;
        if d.length_squared() > (self.reach() + 2.0).powi(2) {
            return None;
        }
        let rise = match self.kind {
            Kind::Column => return None,
            Kind::Round => {
                let v = d.dot(up);
                ((d - up * v).length() <= self.half.x).then_some(self.half.y - v)?
            }
            Kind::Box => {
                let (_, hi, top) = self.span(self.local(p), self.ax.transpose() * up)?;
                (top >= MIN_UP).then_some(hi)?
            }
        };
        (rise > -1.0 && rise <= STEP).then_some(rise)
    }

    /// Move a walker (feet at `p`) out of this solid, across. The second value: its underside is against the
    /// walker's head, this far above the feet.
    pub fn push(&self, p: DVec3, radius: f64, height: f64, up: DVec3) -> (DVec3, Option<f64>) {
        let d = p - self.centre;
        if d.length_squared() > (self.reach() + radius + height).powi(2) {
            return (p, None);
        }
        if self.kind != Kind::Box {
            let v = d.dot(up);
            let h = d - up * v;
            let l = h.length();
            let min = self.half.x + radius;
            // under a step, or over the head
            if l >= min || self.half.y - v <= STEP || -self.half.y - v >= height {
                return (p, None);
            }
            return (p + h.try_normalize().unwrap_or(self.ax.x_axis) * (min - l), None);
        }
        let u = self.ax.transpose() * up;
        let q = self.local(p);
        // upright to the walker (walls, floors, furniture): a rectangle against a circle
        if let Some(k) = (0..3).find(|&k| u[k].abs() > 0.995) {
            let y = q[k] * u[k].signum();
            let (foot, head) = (-self.half[k] - y, self.half[k] - y);
            if head <= STEP || foot >= height {
                return (p, None);
            }
            let (i, j) = ((k + 1) % 3, (k + 2) % 3);
            let near = |i: usize| q[i].clamp(-self.half[i], self.half[i]);
            let (dx, dz) = (q[i] - near(i), q[j] - near(j));
            let l = dx.hypot(dz);
            if l >= radius {
                return (p, None);
            }
            if foot >= DUCK {
                // only a middle under it counts: a lintel's edge is not a ceiling
                return (p, (l < 1e-9).then_some(foot));
            }
            let mut m = DVec3::ZERO;
            if l > 1e-9 {
                m[i] = dx / l * (radius - l);
                m[j] = dz / l * (radius - l);
            } else {
                // the middle is inside: out through the nearest side
                let (a, b) = (self.half[i] - q[i].abs(), self.half[j] - q[j].abs());
                if a < b { m[i] = (a + radius).copysign(q[i]) } else { m[j] = (b + radius).copysign(q[j]) }
            }
            return (p + self.ax * m, None);
        }
        // leaning (ramps, beams, fallen things): the body above a step may not be inside it
        let Some((lo, hi, top)) = self.span(q, u) else { return (p, None) };
        if hi <= if top >= MIN_UP { STEP } else { 0.05 } || lo >= height {
            return (p, None);
        }
        if lo >= DUCK {
            return (p, Some(lo));
        }
        let c = q + u * ((lo.max(STEP) + hi.min(height)) * 0.5);
        let mut best: Option<(f64, DVec3)> = None;
        for i in 0..3 {
            for s in [1.0, -1.0] {
                let mut n = DVec3::ZERO;
                n[i] = s;
                let nh = n - u * n.dot(u);
                let lh = nh.length();
                if lh > 0.3 {
                    let mv = (self.half[i] - c[i] * s) / lh;
                    if best.is_none_or(|b| mv < b.0) {
                        best = Some((mv, nh / lh));
                    }
                }
            }
        }
        (best.map_or(p, |(mv, n)| p + self.ax * n * (mv + 1e-3)), None)
    }

    /// Whether a point is inside, or within `margin` of it.
    pub fn contains(&self, p: DVec3, margin: f64) -> bool {
        if self.kind == Kind::Box {
            return self.local(p).abs().cmple(self.half + margin).all();
        }
        let d = p - self.centre;
        let v = d.dot(self.ax.y_axis);
        v.abs() < self.half.y + margin && (d - self.ax.y_axis * v).length() < self.half.x + margin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: DVec3 = DVec3::Y;

    fn cube(pos: [f32; 3], scale: [f32; 3], rot: [f32; 3]) -> Solid {
        let e = Entity { mesh: "cube".into(), position: pos, scale, rotation: rot, ..Default::default() };
        Solid::of(&e, Vec3::from(pos).as_dvec3(), DMat3::IDENTITY)
    }

    /// Walk `steps` of `v` through `world` the way the player does: move, push out, stand on what is below.
    fn walk(world: &[Solid], mut p: DVec3, v: DVec3, steps: usize) -> DVec3 {
        for _ in 0..steps {
            p += v;
            for s in world {
                p = s.push(p, 0.35, 1.8, UP).0;
            }
            p.y = world.iter().filter_map(|s| s.floor(p, UP)).map(|r| p.y + r).fold(0.0, f64::max);
        }
        p
    }

    #[test]
    fn a_long_wall_stops_a_walker_at_its_face_and_a_doorway_lets_it_through() {
        // two runs of wall with a 0.9 m doorway between them, turned 30 degrees
        let r = [30.0f32, 0.0, 0.0];
        let q = glam::Quat::from_rotation_y(30f32.to_radians());
        let at = |x: f32| (q * Vec3::new(x, 1.3, 0.0)).to_array();
        let world = [cube(at(-3.45), [6.0, 2.6, 0.2], r), cube(at(3.45), [6.0, 2.6, 0.2], r)];
        let go = |x: f32| {
            let a = (q * Vec3::new(x, 0.0, 2.0)).as_dvec3();
            let p = walk(&world, a, (q * Vec3::new(0.0, 0.0, -0.04)).as_dvec3(), 100);
            q.as_dquat().inverse() * p
        };
        assert!((go(-3.0).z - 0.45).abs() < 0.01, "stopped a radius from the wall: {}", go(-3.0).z);
        assert!((go(0.0).z + 2.0).abs() < 0.05, "through the doorway: {}", go(0.0).z);
        assert!((go(0.2).z + 2.0).abs() < 0.1, "and off its middle, brushing the jamb: {}", go(0.2).z);
    }

    #[test]
    fn stairs_and_ramps_lead_up_to_the_next_floor_and_the_ceiling_is_no_wall() {
        // a flight of 14 treads to a floor slab at 2.6 m
        let mut world: Vec<Solid> = (0..14).map(|i| cube([0.0, 0.186 * (i as f32 + 0.5), -0.28 * i as f32], [1.0, 0.186, 0.3], [0.0; 3])).collect();
        world.push(cube([0.0, 2.55, -7.7], [6.0, 0.1, 8.0], [0.0; 3]));
        let p = walk(&world, DVec3::new(0.0, 0.0, 1.0), DVec3::new(0.0, 0.0, -0.03), 230);
        assert!((p.y - 2.6).abs() < 0.03 && p.z < -5.0, "up the stairs: {p}");
        // the same rise as a ramp
        let (rise, run) = (2.6f32, 4.2f32);
        let pitch = (rise / run).atan();
        let ramp = cube([0.0, rise * 0.5 - 0.05, -run * 0.5], [1.0, 0.06, rise.hypot(run)], [0.0, pitch.to_degrees(), 0.0]);
        let world = [ramp, cube([0.0, 2.55, -8.1], [6.0, 0.1, 8.0], [0.0; 3])];
        let p = walk(&world, DVec3::new(0.0, 0.0, 1.0), DVec3::new(0.0, 0.0, -0.03), 230);
        assert!((p.y - 2.6).abs() < 0.05 && p.z < -5.0, "up the ramp: {p}");
        // under the slab nothing pushes, and a jump meets it
        let slab = cube([0.0, 2.0, 0.0], [6.0, 0.1, 6.0], [0.0; 3]);
        let (q, head) = slab.push(DVec3::new(1.0, 0.3, 0.5), 0.35, 1.8, UP);
        assert_eq!(q, DVec3::new(1.0, 0.3, 0.5));
        assert!((head.unwrap() - 1.65).abs() < 1e-6);
        assert!(slab.push(DVec3::new(1.0, 0.0, 0.5), 0.35, 1.8, UP).1.is_none(), "room to stand");
    }

    #[test]
    fn low_things_are_stepped_on_and_round_things_are_round() {
        let kerb = cube([0.0, 0.1, 0.0], [4.0, 0.2, 4.0], [0.0; 3]);
        assert_eq!(kerb.floor(DVec3::new(1.0, 0.0, 1.0), UP).map(|r| (r * 100.0).round()), Some(20.0));
        assert_eq!(kerb.push(DVec3::new(1.9, 0.0, 1.0), 0.35, 1.8, UP).0, DVec3::new(1.9, 0.0, 1.0));
        let table = cube([0.0, 0.4, 0.0], [2.0, 0.8, 1.0], [0.0; 3]);
        assert!(table.floor(DVec3::new(0.0, 0.0, 0.0), UP).is_none(), "too high to step on");
        assert!(table.floor(DVec3::new(0.0, 0.9, 0.0), UP).is_some(), "but stood on after a jump");
        let e = Entity { mesh: "cylinder".into(), scale: [2.0, 3.0, 2.0], ..Default::default() };
        let c = Solid::of(&e, DVec3::new(0.0, 1.5, 0.0), DMat3::IDENTITY);
        let q = c.push(DVec3::new(0.8, 0.0, 0.8), 0.35, 1.8, UP).0;
        assert!((q.length() - 1.35).abs() < 1e-6);
    }
}
