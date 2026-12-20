//! Polyline helpers for the road network: points are [`Vec3`] with y up; plan geometry works in x/z.

use glam::{Vec2, Vec3};

#[inline]
pub fn xz(p: Vec3) -> Vec2 {
    Vec2::new(p.x, p.z)
}

/// The unit vector to the right of a heading in plan (x east, z south: facing north (0,-1) the right is east).
#[inline]
pub fn right(d: Vec2) -> Vec2 {
    Vec2::new(-d.y, d.x)
}

/// Cumulative distance along a polyline (plan distance plus climb).
pub fn cumulative(p: &[Vec3]) -> Vec<f32> {
    let mut s = Vec::with_capacity(p.len());
    let mut acc = 0.0;
    for (i, q) in p.iter().enumerate() {
        if i > 0 {
            acc += q.distance(p[i - 1]);
        }
        s.push(acc);
    }
    s
}

pub fn length(p: &[Vec3]) -> f32 {
    p.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Point and unit plan tangent at distance `s`.
pub fn at(p: &[Vec3], s: f32) -> (Vec3, Vec2) {
    if p.len() < 2 {
        return (p.first().copied().unwrap_or(Vec3::ZERO), Vec2::X);
    }
    let mut acc = 0.0;
    for w in p.windows(2) {
        let l = w[0].distance(w[1]);
        if acc + l >= s || std::ptr::eq(w.as_ptr(), p[p.len() - 2..].as_ptr()) {
            let t = if l > 1e-6 { ((s - acc) / l).clamp(0.0, 1.0) } else { 0.0 };
            let d = xz(w[1] - w[0]).normalize_or(Vec2::X);
            return (w[0].lerp(w[1], t), d);
        }
        acc += l;
    }
    let n = p.len();
    (p[n - 1], xz(p[n - 1] - p[n - 2]).normalize_or(Vec2::X))
}

/// The part of a polyline between distances s0 and s1 (s0 < s1).
pub fn slice(p: &[Vec3], s0: f32, s1: f32) -> Vec<Vec3> {
    if p.len() < 2 {
        return p.to_vec();
    }
    let total = length(p);
    let s0 = s0.clamp(0.0, total);
    let s1 = s1.clamp(s0, total);
    let mut out = vec![at(p, s0).0];
    let mut acc = 0.0;
    for w in p.windows(2) {
        acc += w[0].distance(w[1]);
        if acc > s0 + 1e-3 && acc < s1 - 1e-3 {
            out.push(w[1]);
        }
    }
    let end = at(p, s1).0;
    if out.last().map(|l| l.distance(end) > 1e-3).unwrap_or(true) || out.len() < 2 {
        out.push(end);
    }
    out
}

pub fn reversed(p: &[Vec3]) -> Vec<Vec3> {
    p.iter().rev().copied().collect()
}

/// A plan offset of a polyline: `o` metres to the right (negative: left), keeping heights. Corners are mitred
/// (capped at 3x the offset so hairpins do not throw spikes).
pub fn offset(p: &[Vec3], o: f32) -> Vec<Vec3> {
    let n = p.len();
    if n < 2 || o.abs() < 1e-5 {
        return p.to_vec();
    }
    let dir = |i: usize| xz(p[i + 1] - p[i]).normalize_or(Vec2::X);
    (0..n)
        .map(|i| {
            let nrm = if i == 0 {
                right(dir(0))
            } else if i == n - 1 {
                right(dir(n - 2))
            } else {
                let a = right(dir(i - 1));
                let b = right(dir(i));
                let m = (a + b).normalize_or(b);
                let c = m.dot(b).max(0.34);
                m / c
            };
            p[i] + Vec3::new(nrm.x * o, 0.0, nrm.y * o)
        })
        .collect()
}

/// Resample so no step is longer than `max` (keeps every original vertex).
pub fn densify(p: &[Vec3], max: f32) -> Vec<Vec3> {
    if p.len() < 2 {
        return p.to_vec();
    }
    let mut out = vec![p[0]];
    for w in p.windows(2) {
        let l = w[0].distance(w[1]);
        let k = (l / max).ceil().max(1.0) as usize;
        for j in 1..=k {
            out.push(w[0].lerp(w[1], j as f32 / k as f32));
        }
    }
    out
}

/// Closest point on a polyline (plan distance): (distance, s along, point).
pub fn project(p: &[Vec3], q: Vec2) -> (f32, f32, Vec3) {
    let mut best = (f32::MAX, 0.0, p.first().copied().unwrap_or(Vec3::ZERO));
    let mut acc = 0.0;
    for w in p.windows(2) {
        let (a, b) = (xz(w[0]), xz(w[1]));
        let ab = b - a;
        let l2 = ab.length_squared();
        let t = if l2 < 1e-9 { 0.0 } else { ((q - a).dot(ab) / l2).clamp(0.0, 1.0) };
        let c = a + ab * t;
        let d = c.distance(q);
        let seg = w[0].distance(w[1]);
        if d < best.0 {
            best = (d, acc + seg * t, w[0].lerp(w[1], t));
        }
        acc += seg;
    }
    best
}

/// Intersection of segments ab and cd in plan: (point, t on ab, u on cd).
pub fn seg_hit(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> Option<(Vec2, f32, f32)> {
    let r = b - a;
    let s = d - c;
    let den = r.perp_dot(s);
    if den.abs() < 1e-9 {
        return None;
    }
    let t = (c - a).perp_dot(s) / den;
    let u = (c - a).perp_dot(r) / den;
    if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
        Some((a + r * t, t, u))
    } else {
        None
    }
}

/// First crossing of two polylines: (point, s on a, s on b).
pub fn poly_hit(a: &[Vec3], b: &[Vec3]) -> Option<(Vec3, f32, f32)> {
    let mut sa = 0.0;
    for wa in a.windows(2) {
        let la = wa[0].distance(wa[1]);
        let mut sb = 0.0;
        for wb in b.windows(2) {
            let lb = wb[0].distance(wb[1]);
            if let Some((_, t, u)) = seg_hit(xz(wa[0]), xz(wa[1]), xz(wb[0]), xz(wb[1])) {
                return Some((wa[0].lerp(wa[1], t), sa + la * t, sb + lb * u));
            }
            sb += lb;
        }
        sa += la;
    }
    None
}

/// Every crossing of two polylines: (point, s on a, s on b, t on the a segment, a segment index, b segment index, u).
pub fn poly_hits(a: &[Vec3], b: &[Vec3]) -> Vec<(Vec3, f32, f32)> {
    let mut out = vec![];
    let mut sa = 0.0;
    for wa in a.windows(2) {
        let la = wa[0].distance(wa[1]);
        let mut sb = 0.0;
        for wb in b.windows(2) {
            let lb = wb[0].distance(wb[1]);
            if let Some((_, t, u)) = seg_hit(xz(wa[0]), xz(wa[1]), xz(wb[0]), xz(wb[1])) {
                out.push((wa[0].lerp(wa[1], t), sa + la * t, sb + lb * u));
            }
            sb += lb;
        }
        sa += la;
    }
    out
}

/// A cubic Bezier from p0 (leaving along t0) to p3 (arriving along t3), `n` segments.
pub fn bezier(p0: Vec3, t0: Vec2, p3: Vec3, t3: Vec2, n: usize) -> Vec<Vec3> {
    let d = xz(p3 - p0).length();
    let k = (d * 0.42).max(0.5);
    let p1 = p0 + Vec3::new(t0.x, 0.0, t0.y) * k;
    let p2 = p3 - Vec3::new(t3.x, 0.0, t3.y) * k;
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            p0 * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + p3 * (t * t * t)
        })
        .collect()
}

/// Signed plan angle from heading a to heading b, radians, positive turning right.
pub fn turn(a: Vec2, b: Vec2) -> f32 {
    b.dot(right(a)).atan2(b.dot(a))
}

/// Largest change of direction between consecutive segments, radians.
pub fn max_kink(p: &[Vec3]) -> f32 {
    let mut m = 0.0f32;
    for w in p.windows(3) {
        let a = xz(w[1] - w[0]);
        let b = xz(w[2] - w[1]);
        if a.length() < 0.05 || b.length() < 0.05 {
            continue;
        }
        m = m.max(turn(a.normalize(), b.normalize()).abs());
    }
    m
}

/// Do two oriented rectangles overlap (separating axis test)? Each: centre, unit axis along, half sizes.
pub fn obb_overlap(c1: Vec2, a1: Vec2, h1: Vec2, c2: Vec2, a2: Vec2, h2: Vec2) -> bool {
    let axes = [a1, right(a1), a2, right(a2)];
    let corners = |c: Vec2, a: Vec2, h: Vec2| {
        let r = right(a);
        [c + a * h.x + r * h.y, c + a * h.x - r * h.y, c - a * h.x + r * h.y, c - a * h.x - r * h.y]
    };
    let p1 = corners(c1, a1, h1);
    let p2 = corners(c2, a2, h2);
    for ax in axes {
        let (mut lo1, mut hi1, mut lo2, mut hi2) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for p in p1 {
            let d = p.dot(ax);
            lo1 = lo1.min(d);
            hi1 = hi1.max(d);
        }
        for p in p2 {
            let d = p.dot(ax);
            lo2 = lo2.min(d);
            hi2 = hi2.max(d);
        }
        if hi1 < lo2 + 1e-3 || hi2 < lo1 + 1e-3 {
            return false;
        }
    }
    true
}

/// Distance from a point to a segment in plan.
pub fn dist_seg(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let l2 = ab.length_squared();
    let t = if l2 < 1e-9 { 0.0 } else { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) };
    p.distance(a + ab * t)
}

pub fn r2(x: f32) -> f32 {
    (x * 100.0).round() / 100.0
}

pub fn v3(p: Vec3) -> [f32; 3] {
    [r2(p.x), r2(p.y), r2(p.z)]
}
