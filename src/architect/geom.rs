//! Small 2D geometry kit for plans: axis-aligned rects (floor plans, in a
//! building's own frame), oriented rects (buildings and plots on the ground),
//! polylines (roads, walls), and a seeded random generator.

use glam::Vec2;
use serde::{Deserialize, Serialize};

// ------------------------------------------------------------------ rng

/// SplitMix64: tiny, fast, deterministic across platforms.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    pub fn derive(&self, salt: u64) -> Rng {
        let mut r = Rng(self.0 ^ salt.wrapping_mul(0xD1B5_4A32_D192_ED03));
        r.next_u64();
        r
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1).
    pub fn f(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range(&mut self, r: [f32; 2]) -> f32 {
        r[0] + (r[1] - r[0]) * self.f()
    }
    pub fn int(&mut self, lo: i64, hi: i64) -> i64 {
        if hi <= lo { lo } else { lo + (self.next_u64() % ((hi - lo + 1) as u64)) as i64 }
    }
    pub fn chance(&mut self, p: f32) -> bool {
        self.f() < p
    }
    /// Pick a key by weight.
    pub fn weighted<'a>(&mut self, items: &'a [(String, f32)]) -> Option<&'a str> {
        let total: f32 = items.iter().map(|(_, w)| w.max(0.0)).sum();
        if total <= 0.0 {
            return None;
        }
        let mut t = self.f() * total;
        for (k, w) in items {
            t -= w.max(0.0);
            if t <= 0.0 {
                return Some(k);
            }
        }
        items.last().map(|(k, _)| k.as_str())
    }
}

/// Hash a string to a seed salt.
pub fn hash_str(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

// ------------------------------------------------------------------ rects

/// Axis-aligned rectangle [x0, z0, x1, z1].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Rect {
    pub x0: f32,
    pub z0: f32,
    pub x1: f32,
    pub z1: f32,
}

impl Rect {
    pub fn new(x0: f32, z0: f32, x1: f32, z1: f32) -> Self {
        Rect { x0: x0.min(x1), z0: z0.min(z1), x1: x0.max(x1), z1: z0.max(z1) }
    }
    pub fn w(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn d(&self) -> f32 {
        self.z1 - self.z0
    }
    pub fn area(&self) -> f32 {
        self.w().max(0.0) * self.d().max(0.0)
    }
    pub fn min_side(&self) -> f32 {
        self.w().min(self.d())
    }
    pub fn centre(&self) -> Vec2 {
        Vec2::new((self.x0 + self.x1) * 0.5, (self.z0 + self.z1) * 0.5)
    }
    /// Overlap with a tolerance: touching edges do not count.
    pub fn overlaps(&self, o: &Rect) -> bool {
        const E: f32 = 1e-3;
        self.x0 < o.x1 - E && o.x0 < self.x1 - E && self.z0 < o.z1 - E && o.z0 < self.z1 - E
    }
    pub fn contains(&self, o: &Rect) -> bool {
        const E: f32 = 1e-3;
        o.x0 >= self.x0 - E && o.x1 <= self.x1 + E && o.z0 >= self.z0 - E && o.z1 <= self.z1 + E
    }
    pub fn contains_pt(&self, p: Vec2) -> bool {
        p.x >= self.x0 - 1e-3 && p.x <= self.x1 + 1e-3 && p.y >= self.z0 - 1e-3 && p.y <= self.z1 + 1e-3
    }
    pub fn shrink(&self, m: f32) -> Rect {
        Rect { x0: self.x0 + m, z0: self.z0 + m, x1: self.x1 - m, z1: self.z1 - m }
    }
    pub fn intersect(&self, o: &Rect) -> Option<Rect> {
        let r = Rect { x0: self.x0.max(o.x0), z0: self.z0.max(o.z0), x1: self.x1.min(o.x1), z1: self.z1.min(o.z1) };
        (r.w() > 1e-3 && r.d() > 1e-3).then_some(r)
    }
    pub fn arr(&self) -> [f32; 4] {
        [r3(self.x0), r3(self.z0), r3(self.x1), r3(self.z1)]
    }
    /// Length of the shared boundary between two rects that touch along an edge
    /// (walls of thickness `gap` between them are allowed).
    pub fn shared_edge(&self, o: &Rect, gap: f32) -> Option<Edge> {
        let g = gap + 0.02;
        // vertical shared edge
        if (self.x1 - o.x0).abs() <= g || (o.x1 - self.x0).abs() <= g {
            let lo = self.z0.max(o.z0);
            let hi = self.z1.min(o.z1);
            if hi - lo > 0.01 {
                let x = if (self.x1 - o.x0).abs() <= g { (self.x1 + o.x0) * 0.5 } else { (o.x1 + self.x0) * 0.5 };
                return Some(Edge { axis: Axis::Z, at: x, lo, hi });
            }
        }
        if (self.z1 - o.z0).abs() <= g || (o.z1 - self.z0).abs() <= g {
            let lo = self.x0.max(o.x0);
            let hi = self.x1.min(o.x1);
            if hi - lo > 0.01 {
                let z = if (self.z1 - o.z0).abs() <= g { (self.z1 + o.z0) * 0.5 } else { (o.z1 + self.z0) * 0.5 };
                return Some(Edge { axis: Axis::X, at: z, lo, hi });
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    /// Edge runs along x (a wall at constant z).
    X,
    /// Edge runs along z (a wall at constant x).
    Z,
}

/// A wall segment: along `axis`, at the constant coordinate `at`, from lo to hi.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Edge {
    pub axis: Axis,
    pub at: f32,
    pub lo: f32,
    pub hi: f32,
}

impl Edge {
    pub fn len(&self) -> f32 {
        self.hi - self.lo
    }
    pub fn point(&self, t: f32) -> Vec2 {
        match self.axis {
            Axis::X => Vec2::new(t, self.at),
            Axis::Z => Vec2::new(self.at, t),
        }
    }
}

pub fn r3(x: f32) -> f32 {
    (x * 1000.0).round() / 1000.0
}
pub fn r2(x: f32) -> f32 {
    (x * 100.0).round() / 100.0
}

// ------------------------------------------------------------------ oriented rects

/// Oriented rectangle on the ground: centre, half extents (along its own x =
/// width and z = depth) and heading. `angle` turns the rect's +z (its back)
/// away from world +z; its front (z = -half.y) faces the street.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Obb {
    pub c: Vec2,
    pub half: Vec2,
    pub angle: f32,
}

impl Obb {
    pub fn axes(&self) -> (Vec2, Vec2) {
        let (s, c) = self.angle.sin_cos();
        (Vec2::new(c, -s), Vec2::new(s, c))
    }
    /// Local (x across, z back) to world.
    pub fn to_world(&self, l: Vec2) -> Vec2 {
        let (ax, az) = self.axes();
        self.c + ax * l.x + az * l.y
    }
    pub fn to_local(&self, p: Vec2) -> Vec2 {
        let (ax, az) = self.axes();
        let d = p - self.c;
        Vec2::new(d.dot(ax), d.dot(az))
    }
    pub fn corners(&self) -> [Vec2; 4] {
        let h = self.half;
        [self.to_world(Vec2::new(-h.x, -h.y)), self.to_world(Vec2::new(h.x, -h.y)), self.to_world(Vec2::new(h.x, h.y)), self.to_world(Vec2::new(-h.x, h.y))]
    }
    pub fn contains(&self, p: Vec2) -> bool {
        let l = self.to_local(p);
        l.x.abs() <= self.half.x + 1e-3 && l.y.abs() <= self.half.y + 1e-3
    }
    pub fn grow(&self, m: f32) -> Obb {
        Obb { c: self.c, half: self.half + Vec2::splat(m), angle: self.angle }
    }
    pub fn area(&self) -> f32 {
        4.0 * self.half.x * self.half.y
    }
    /// Separating-axis overlap test.
    pub fn overlaps(&self, o: &Obb) -> bool {
        let (a0, a1) = self.axes();
        let (b0, b1) = o.axes();
        let ca = self.corners();
        let cb = o.corners();
        for ax in [a0, a1, b0, b1] {
            let (mut amin, mut amax) = (f32::MAX, f32::MIN);
            for p in ca {
                let d = p.dot(ax);
                amin = amin.min(d);
                amax = amax.max(d);
            }
            let (mut bmin, mut bmax) = (f32::MAX, f32::MIN);
            for p in cb {
                let d = p.dot(ax);
                bmin = bmin.min(d);
                bmax = bmax.max(d);
            }
            if amax <= bmin + 1e-3 || bmax <= amin + 1e-3 {
                return false;
            }
        }
        true
    }
    /// Does it overlap a thick segment (a road)?
    pub fn hits_segment(&self, a: Vec2, b: Vec2, half_width: f32) -> bool {
        let d = b - a;
        let len = d.length();
        if len < 1e-4 {
            return self.grow(half_width).contains(a);
        }
        let seg = Obb { c: (a + b) * 0.5, half: Vec2::new(half_width, len * 0.5), angle: seg_angle(d) };
        self.overlaps(&seg)
    }
    /// Distance from a point to the rect (0 inside).
    pub fn distance(&self, p: Vec2) -> f32 {
        let l = self.to_local(p);
        let dx = (l.x.abs() - self.half.x).max(0.0);
        let dz = (l.y.abs() - self.half.y).max(0.0);
        (dx * dx + dz * dz).sqrt()
    }
}

/// Heading that turns local +z onto direction d.
pub fn seg_angle(d: Vec2) -> f32 {
    // axes(): az = (sin a, cos a) must equal d.normalize()
    d.x.atan2(d.y)
}

// ------------------------------------------------------------------ polylines

pub fn poly_len(p: &[Vec2]) -> f32 {
    p.windows(2).map(|w| w[0].distance(w[1])).sum()
}

pub fn dist_point_seg(p: Vec2, a: Vec2, b: Vec2) -> (f32, f32) {
    let d = b - a;
    let l2 = d.length_squared();
    let t = if l2 < 1e-9 { 0.0 } else { ((p - a).dot(d) / l2).clamp(0.0, 1.0) };
    ((a + d * t).distance(p), t)
}

/// Distance from p to a polyline and the arc length of the closest point.
pub fn dist_point_poly(p: Vec2, pts: &[Vec2]) -> (f32, f32) {
    let mut best = (f32::MAX, 0.0);
    let mut s = 0.0;
    for w in pts.windows(2) {
        let (d, t) = dist_point_seg(p, w[0], w[1]);
        let l = w[0].distance(w[1]);
        if d < best.0 {
            best = (d, s + t * l);
        }
        s += l;
    }
    best
}

/// Point and unit tangent at arc length s.
pub fn poly_at(pts: &[Vec2], s: f32) -> (Vec2, Vec2) {
    let mut acc = 0.0;
    for w in pts.windows(2) {
        let l = w[0].distance(w[1]);
        if acc + l >= s && l > 1e-6 {
            let t = (s - acc) / l;
            return (w[0].lerp(w[1], t), (w[1] - w[0]) / l);
        }
        acc += l;
    }
    let n = pts.len();
    if n >= 2 {
        (pts[n - 1], (pts[n - 1] - pts[n - 2]).normalize_or_zero())
    } else {
        (pts.first().copied().unwrap_or(Vec2::ZERO), Vec2::X)
    }
}

/// Resample at roughly equal spacing.
pub fn resample(pts: &[Vec2], step: f32) -> Vec<Vec2> {
    let len = poly_len(pts);
    if len < 1e-3 || pts.len() < 2 {
        return pts.to_vec();
    }
    let n = (len / step).ceil().max(1.0) as usize;
    (0..=n).map(|i| poly_at(pts, len * i as f32 / n as f32).0).collect()
}

/// Segment-segment intersection point.
pub fn seg_intersect(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> Option<(Vec2, f32, f32)> {
    let r = b - a;
    let s = d - c;
    let den = r.perp_dot(s);
    if den.abs() < 1e-9 {
        return None;
    }
    let t = (c - a).perp_dot(s) / den;
    let u = (c - a).perp_dot(r) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then(|| (a + r * t, t, u))
}

/// Douglas-Peucker simplification.
pub fn simplify(pts: &[Vec2], tol: f32) -> Vec<Vec2> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((i, j)) = stack.pop() {
        let mut best = (0.0, 0usize);
        for k in i + 1..j {
            let (d, _) = dist_point_seg(pts[k], pts[i], pts[j]);
            if d > best.0 {
                best = (d, k);
            }
        }
        if best.0 > tol {
            keep[best.1] = true;
            stack.push((i, best.1));
            stack.push((best.1, j));
        }
    }
    pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// Turning angle (radians, 0 = straight) at the middle point.
pub fn turn_angle(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    let u = (b - a).normalize_or_zero();
    let v = (c - b).normalize_or_zero();
    u.dot(v).clamp(-1.0, 1.0).acos()
}

/// Smallest radius of curvature along a sampled polyline, measured with the
/// circle through each triple of points at least `span` apart.
pub fn min_radius(pts: &[Vec2], span: f32) -> (f32, f32) {
    let mut best = (f32::MAX, 0.0);
    if pts.len() < 3 {
        return best;
    }
    let mut s = vec![0.0f32; pts.len()];
    for i in 1..pts.len() {
        s[i] = s[i - 1] + pts[i].distance(pts[i - 1]);
    }
    let mut j0 = 0;
    for i in 0..pts.len() {
        while j0 < i && s[i] - s[j0] > span {
            j0 += 1;
        }
        let a = if j0 > 0 { j0 - 1 } else { continue };
        if s[i] - s[a] < span * 0.5 {
            continue;
        }
        let mut k = i;
        while k + 1 < pts.len() && s[k] - s[i] < span {
            k += 1;
        }
        if s[k] - s[i] < span * 0.5 {
            continue;
        }
        let r = circumradius(pts[a], pts[i], pts[k]);
        if r < best.0 {
            best = (r, s[i]);
        }
    }
    best
}

pub fn circumradius(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    let ab = a.distance(b);
    let bc = b.distance(c);
    let ca = c.distance(a);
    let cross = (b - a).perp_dot(c - a).abs();
    if cross < 1e-6 { f32::MAX } else { ab * bc * ca / (2.0 * cross) }
}

/// Smooth value noise in 2D for wander fields (deterministic, no tables).
pub fn value_noise(x: f32, z: f32, seed: u64) -> f32 {
    let xi = x.floor();
    let zi = z.floor();
    let fx = x - xi;
    let fz = z - zi;
    let h = |i: i64, j: i64| -> f32 {
        let mut v = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (j as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ seed;
        v ^= v >> 29;
        v = v.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        v ^= v >> 32;
        (v >> 40) as f32 / (1u64 << 24) as f32
    };
    let (i, j) = (xi as i64, zi as i64);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sz) = (s(fx), s(fz));
    let a = h(i, j) + (h(i + 1, j) - h(i, j)) * sx;
    let b = h(i, j + 1) + (h(i + 1, j + 1) - h(i, j + 1)) * sx;
    a + (b - a) * sz
}
