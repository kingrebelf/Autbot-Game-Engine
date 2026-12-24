//! Blast waves: how strong an explosion is at a distance, and what it does to what stands there.
//!
//! Hopkinson-Cranz scaling: two charges give the same overpressure at the same scaled distance
//! `Z = R / W^(1/3)` (R in metres, W in kg of TNT), and durations grow with `W^(1/3)`. The curves are Kinney and
//! Graham's fits for an air burst ("Explosive Shocks in Air", 1985). What moves things and breaks walls is the
//! impulse per area (Pa s): a panel of area A and mass m struck by impulse i is given (i A)^2 / 2m joules.

use glam::DVec3;

/// Energy of a kilogram of TNT, J.
pub const TNT: f64 = 4.184e6;
/// Air pressure at sea level, Pa.
pub const ATM: f64 = 101_325.0;

/// Peak side-on overpressure (Pa) at `r` metres from `w` kg of TNT in air of pressure `p0`. A charge on the ground
/// acts like 1.8 of it in free air: the ground throws the lower half back.
pub fn overpressure(w: f64, r: f64, p0: f64) -> f64 {
    let z = scaled(w, r, p0);
    let q = |a: f64| (1.0 + (z / a).powi(2)).sqrt();
    p0 * 808.0 * (1.0 + (z / 4.5).powi(2)) / (q(0.048) * q(0.32) * q(1.35))
}

/// Scaled distance, with Sachs' correction for thinner air.
pub fn scaled(w: f64, r: f64, p0: f64) -> f64 {
    r.max(0.05) / w.max(1e-6).cbrt() * (p0 / ATM).cbrt()
}

/// How long the push lasts, s.
pub fn duration(w: f64, r: f64, p0: f64) -> f64 {
    let z = scaled(w, r, p0);
    let ms = 980.0 * (1.0 + (z / 0.54).powi(10)) / ((1.0 + (z / 0.02).powi(3)) * (1.0 + (z / 0.74).powi(6)) * (1.0 + (z / 6.9).powi(2)).sqrt());
    ms * 1e-3 * w.max(1e-6).cbrt() * (ATM / p0).cbrt()
}

/// Impulse per area of the positive phase (Pa s), side-on: a Friedlander wave holds about 0.37 of peak x duration.
///
/// Closer than a scaled distance of 0.9 the fitted durations collapse (the fireball is there, not a wave), which would
/// make a charge push less at contact than a step away: from there in the impulse grows as 1 / Z.
pub fn impulse(w: f64, r: f64, p0: f64) -> f64 {
    let z = scaled(w, r, p0);
    let (r1, k) = if z < 0.9 { (r.max(0.05) * 0.9 / z, 0.9 / z) } else { (r, 1.0) };
    0.37 * overpressure(w, r1, p0) * duration(w, r1, p0) * k
}

/// How many times stronger the push is on a face it strikes square on (2 for weak waves, up to 8 for strong ones).
pub fn reflection(p: f64, p0: f64) -> f64 {
    2.0 * (7.0 * p0 + 4.0 * p) / (7.0 * p0 + p)
}

/// Speed of the front (m/s) where its overpressure is `p`.
pub fn front_speed(p: f64, p0: f64) -> f64 {
    340.0 * (1.0 + 6.0 * p / (7.0 * p0)).sqrt()
}

/// Distance (m) at which the overpressure has fallen to `p` Pa.
pub fn radius_of(w: f64, p: f64, p0: f64) -> f64 {
    let (mut a, mut b) = (0.05, 1.0e5);
    for _ in 0..60 {
        let m = (a * b as f64).sqrt();
        if overpressure(w, m, p0) > p { a = m } else { b = m }
    }
    (a * b).sqrt()
}

/// What a target of area `area` (m^2, as the wave sees it) and mass `m` receives at distance `r`.
#[derive(Clone, Copy, Debug)]
pub struct Push {
    /// N s
    pub impulse: f64,
    /// J, never more than its share of the explosion
    pub energy: f64,
    /// Pa, side on
    pub pressure: f64,
}

pub fn push(w: f64, r: f64, p0: f64, area: f64, m: f64, shield: f64) -> Push {
    let p = overpressure(w, r, p0);
    let i = impulse(w, r, p0) * reflection(p, p0) * area * shield;
    // the share of the charge's energy that passes through that area (half a sphere: the ground is the other half)
    let share = (area / (std::f64::consts::TAU * r.max(0.1).powi(2))).min(0.5) * w * TNT * shield;
    let e = (i * i / (2.0 * m.max(1e-3))).min(share);
    Push { impulse: i.min((2.0 * share * m).sqrt()), energy: e, pressure: p * shield }
}

/// An oriented box that stops a blast wave.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub id: u32,
    pub c: DVec3,
    pub ax: [DVec3; 3],
    pub half: DVec3,
}

impl Block {
    /// Area (m^2) the box shows to someone looking along `d` (unit).
    pub fn seen_area(&self, d: DVec3) -> f64 {
        let h = self.half * 2.0;
        d.dot(self.ax[0]).abs() * h.y * h.z + d.dot(self.ax[1]).abs() * h.x * h.z + d.dot(self.ax[2]).abs() * h.x * h.y
    }
    pub fn nearest(&self, p: DVec3) -> DVec3 {
        let d = p - self.c;
        self.c + (0..3).map(|i| self.ax[i] * d.dot(self.ax[i]).clamp(-self.half[i], self.half[i])).sum::<DVec3>()
    }
    /// Share of the way from `a` to `b` where the segment enters the box (None: it misses).
    pub fn hit(&self, a: DVec3, b: DVec3) -> Option<f64> {
        let (o, d) = (a - self.c, b - a);
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        for i in 0..3 {
            let (p, v, h) = (o.dot(self.ax[i]), d.dot(self.ax[i]), self.half[i]);
            if v.abs() < 1e-12 {
                if p.abs() > h {
                    return None;
                }
                continue;
            }
            let (x, y) = ((-h - p) / v, (h - p) / v);
            t0 = t0.max(x.min(y));
            t1 = t1.min(x.max(y));
            if t0 > t1 {
                return None;
            }
        }
        Some(t0)
    }
}

/// What gets round or through one thing in the way.
pub const SHADOW: f64 = 0.35;

/// How much of the wave from `from` reaches `to`: 1 in the open, less behind each block in the way. `skip`: the target.
pub fn shielding(from: DVec3, to: DVec3, blocks: &[Block], skip: u32) -> f64 {
    let mut s = 1.0;
    for b in blocks {
        if b.id != skip && b.hit(from, to).is_some_and(|t| t > 0.0 && t < 0.98) {
            s *= SHADOW;
            if s < 0.02 {
                return s;
            }
        }
    }
    s
}
