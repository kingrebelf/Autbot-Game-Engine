//! Signed distance shapes the body is modelled from, and the smooth blends that join them.
//!
//! Distances are in metres, negative inside. Ellipsoids and the torso loft are close approximations (exact
//! on the surface, a little off away from it), which is all the mesher needs: it only looks near the surface,
//! and leaves a safety margin when it skips space.

use glam::{Quat, Vec2, Vec3};

/// Polynomial smooth minimum: blends over a band of width `k` (metres); `k` 0 is the plain minimum.
#[inline]
pub fn smin(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.0 {
        return a.min(b);
    }
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    b + (a - b) * h - k * h * (1.0 - h)
}

/// How much of `b` is in `smin(a, b, k)`: 0 all a .. 1 all b.
#[inline]
pub fn smin_mix(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.0 {
        return if b < a { 1.0 } else { 0.0 };
    }
    1.0 - (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0)
}

/// Smooth subtraction: `a` with `b` carved out.
#[inline]
pub fn ssub(a: f32, b: f32, k: f32) -> f32 {
    -smin(-a, b, k)
}

#[derive(Clone, Copy, Debug)]
pub enum Shape {
    Sphere { c: Vec3, r: f32 },
    /// `inv` turns world directions into the ellipsoid's own axes
    Ellipsoid { c: Vec3, r: Vec3, inv: Quat },
    /// a capsule whose radius changes from `ra` at `a` to `rb` at `b`; `flat` squashes it across (1 = round)
    /// along the axis `side` (unit, perpendicular to a-b)
    Cone { a: Vec3, b: Vec3, ra: f32, rb: f32, flat: f32, side: Vec3 },
    /// box with rounded edges: centre, half sizes (before rounding), rounding radius
    RoundBox { c: Vec3, half: Vec3, inv: Quat, round: f32 },
    /// the torso: elliptic sections stacked up a curve, index into `Body::lofts`
    Loft(usize),
    /// an eyelid: a shell around the eyeball centred at `c` (radius `r`) with an almond-shaped opening in
    /// front. `inv` turns model directions into the head frame; `side` +1 left eye, -1 right; the opening runs
    /// `inner` and `outer` radians to the corners, `half_h` radians up and down, tilted by `tilt`.
    Lid { c: Vec3, r: f32, inv: Quat, side: f32, inner: f32, outer: f32, half_h: f32, tilt: f32 },
}

/// Latitude of the centre and half-height at longitude th. The upper arch peaks
/// towards the nose and the lower one towards the temple, tapering at the corners.
pub fn lid_curve(th: f32, t: f32, half_h: f32, tilt: f32) -> (f32, f32) {
    let h = half_h * (1.0 - t * t).max(0.0).powf(0.78);
    (tilt * th - 0.045 + 0.075 * t - 0.24 * t * h, h)
}

/// How far a direction from the eye centre (head frame) lies outside the lid opening, in radians (negative
/// inside). Shared by the lid shape, the blink blend shape and the colours.
pub fn lid_open(dir: Vec3, side: f32, inner: f32, outer: f32, half_h: f32, tilt: f32) -> f32 {
    let th = (dir.x * side).atan2(dir.z);
    let ph = dir.y.clamp(-1.0, 1.0).asin();
    let tm = if th > 0.0 { outer } else { inner };
    let tt = th / tm;
    let (mid, hgt) = lid_curve(th, tt, half_h, tilt);
    if tt.abs() >= 1.0 {
        return (ph - mid).abs() + (tt.abs() - 1.0) * tm;
    }
    (ph - mid).abs() - hgt
}

/// One elliptic section of a loft: height, half width (x), half depth (z), centre (x stays 0, z here).
#[derive(Clone, Copy, Debug)]
pub struct Section {
    pub y: f32,
    pub a: f32,
    pub b: f32,
    pub z: f32,
    /// extra depth at the back (0: symmetric front and back; >0 deeper behind, e.g. the buttocks)
    pub back: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Loft {
    pub sections: Vec<Section>,
}

/// Approximate distance to an ellipse with half axes `r` (Inigo Quilez's ratio approximation).
#[inline]
fn ellipse2(p: Vec2, r: Vec2) -> f32 {
    let k0 = (p / r).length();
    let k1 = (p / (r * r)).length();
    if k1 < 1e-9 {
        return -r.x.min(r.y);
    }
    k0 * (k0 - 1.0) / k1
}

impl Loft {
    /// The section at height y (Catmull-Rom through the stack), clamped to the ends.
    pub fn at(&self, y: f32) -> Section {
        let s = &self.sections;
        let n = s.len();
        if y <= s[0].y {
            return s[0];
        }
        if y >= s[n - 1].y {
            return s[n - 1];
        }
        let i = s.partition_point(|x| x.y <= y).clamp(1, n - 1) - 1;
        let t = (y - s[i].y) / (s[i + 1].y - s[i].y).max(1e-6);
        let p0 = s[i.saturating_sub(1)];
        let (p1, p2) = (s[i], s[i + 1]);
        let p3 = s[(i + 2).min(n - 1)];
        let cr = |a: f32, b: f32, c: f32, d: f32| {
            let t2 = t * t;
            let t3 = t2 * t;
            0.5 * ((2.0 * b) + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3)
        };
        Section { y, a: cr(p0.a, p1.a, p2.a, p3.a).max(0.005), b: cr(p0.b, p1.b, p2.b, p3.b).max(0.005), z: cr(p0.z, p1.z, p2.z, p3.z), back: cr(p0.back, p1.back, p2.back, p3.back).max(0.0) }
    }

    pub fn dist(&self, p: Vec3) -> f32 {
        let (y0, y1) = (self.sections[0].y, self.sections[self.sections.len() - 1].y);
        let s = self.at(p.y);
        let dz = p.z - s.z;
        let depth = if dz < 0.0 { s.b + s.back } else { s.b };
        let d2 = ellipse2(Vec2::new(p.x, dz), Vec2::new(s.a, depth));
        // rounded caps at both ends
        let r = 0.6 * s.a.min(depth);
        let dy = (y0 + r - p.y).max(p.y - (y1 - r));
        if dy > 0.0 {
            let inner = d2 + r;
            Vec2::new(inner.max(0.0), dy).length() + inner.min(0.0).max(-dy).min(0.0) - r
        } else {
            d2
        }
    }
}

impl Shape {
    #[inline]
    pub fn dist(&self, p: Vec3, lofts: &[Loft]) -> f32 {
        match *self {
            Shape::Sphere { c, r } => (p - c).length() - r,
            Shape::Ellipsoid { c, r, inv } => {
                let q = inv * (p - c);
                let k0 = (q / r).length();
                let k1 = (q / (r * r)).length();
                if k1 < 1e-9 {
                    -r.min_element()
                } else {
                    k0 * (k0 - 1.0) / k1
                }
            }
            Shape::Cone { a, b, ra, rb, flat, side } => {
                let ba = b - a;
                let l2 = ba.length_squared().max(1e-12);
                let mut pa = p - a;
                if flat != 1.0 {
                    let s = pa.dot(side);
                    pa += side * (s / flat - s);
                }
                // round cone (Inigo Quilez): exact distance to the hull of two spheres
                let l = l2.sqrt();
                let rr = ra - rb;
                let a2 = l2 - rr * rr;
                let il2 = 1.0 / l2;
                let y = pa.dot(ba);
                let z = y - l2;
                let x2 = (pa * l2 - ba * y).length_squared();
                let y2 = y * y * l2;
                let z2 = z * z * l2;
                let k = rr.signum() * rr * rr * x2;
                let d = if z.signum() * a2 * z2 > k {
                    (x2 + z2).sqrt() * il2 - rb
                } else if y.signum() * a2 * y2 < k {
                    (x2 + y2).sqrt() * il2 - ra
                } else {
                    ((x2 * a2 * il2).sqrt() + y * rr) * il2 - ra
                };
                let _ = l;
                d
            }
            Shape::RoundBox { c, half, inv, round } => {
                let q = (inv * (p - c)).abs() - half;
                q.max(Vec3::ZERO).length() + q.max_element().min(0.0) - round
            }
            Shape::Loft(i) => lofts[i].dist(p),
            Shape::Lid { c, r, inv, side, inner, outer, half_h, tilt } => {
                let q = inv * (p - c);
                let len = q.length().max(1e-6);
                let shell = len - r;
                let open = lid_open(q / len, side, inner, outer, half_h, tilt) * r;
                shell.max(-open)
            }
        }
    }
}

/// An ellipsoid turned so its y axis points along `up` (unit) and its z axis as close to `fwd` as it can.
pub fn ellipsoid(c: Vec3, r: Vec3, up: Vec3, fwd: Vec3) -> Shape {
    Shape::Ellipsoid { c, r, inv: frame(up, fwd).inverse() }
}

/// Rotation taking +Y to `up` and +Z towards `fwd`.
pub fn frame(up: Vec3, fwd: Vec3) -> Quat {
    let y = up.normalize_or(Vec3::Y);
    let mut z = fwd - y * fwd.dot(y);
    if z.length_squared() < 1e-8 {
        z = y.any_orthonormal_vector();
    }
    let z = z.normalize();
    let x = y.cross(z);
    Quat::from_mat3(&glam::Mat3::from_cols(x, y, z)).normalize()
}

pub fn cone(a: Vec3, b: Vec3, ra: f32, rb: f32) -> Shape {
    Shape::Cone { a, b, ra, rb, flat: 1.0, side: (b - a).any_orthonormal_vector() }
}

/// A cone squashed across: `flat` < 1 makes it thinner along `side`.
pub fn flat_cone(a: Vec3, b: Vec3, ra: f32, rb: f32, flat: f32, side: Vec3) -> Shape {
    let ax = (b - a).normalize_or(Vec3::Y);
    let s = (side - ax * side.dot(ax)).normalize_or(ax.any_orthonormal_vector());
    Shape::Cone { a, b, ra, rb, flat, side: s }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_are_zero_on_their_surface() {
        let l = [];
        assert!(Shape::Sphere { c: Vec3::ZERO, r: 1.0 }.dist(Vec3::X, &l).abs() < 1e-6);
        let e = ellipsoid(Vec3::ZERO, Vec3::new(1.0, 2.0, 0.5), Vec3::Y, Vec3::Z);
        for p in [Vec3::X, Vec3::Y * 2.0, Vec3::Z * 0.5] {
            assert!(e.dist(p, &l).abs() < 1e-4, "{p}");
        }
        let c = cone(Vec3::ZERO, Vec3::Y, 0.2, 0.1);
        assert!((c.dist(Vec3::new(0.2, 0.0, 0.0), &l)).abs() < 1e-4);
        assert!((c.dist(Vec3::new(0.0, 1.1, 0.0), &l)).abs() < 1e-4);
        assert!(c.dist(Vec3::new(0.0, 0.5, 0.0), &l) < 0.0);
        assert!((smin(1.0, 1.0, 0.0) - 1.0).abs() < 1e-6 && smin(0.0, 0.0, 0.2) < 0.0);
    }
}
