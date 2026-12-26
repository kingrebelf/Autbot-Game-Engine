//! Shapes for things seen from a hand's breadth: boxes with their edges eased, turned and bent work, cushions, hung
//! and spread cloth. They are methods of the kit builder [`Kb`], used by the furniture and fittings (the outdoor
//! building kit keeps its own plainer `obox` and `prism`).
//!
//! Uvs are in metres on every face. Wood runs along u, on each face the way the piece is longest, and each piece
//! starts at its own place in the grain so neighbours never match. Everything is a pure function of its arguments.

use super::kit::*;
use glam::{Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, TAU};

fn v3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// Where in the grain a piece at `p` starts.
fn grain_at(p: Vec3) -> [f32; 2] {
    let f = |k: Vec3| (p.dot(k).sin() * 437.585).fract().abs() * 5.0;
    [f(v3(12.99, 78.23, 37.72)), f(v3(39.35, 11.14, 83.16))]
}

/// Fewest sides that still look round at arm's length, for a radius in metres.
fn sides(r: f32, n: usize) -> usize {
    let least = if r < 0.005 { 0 } else if r < 0.012 { 7 } else if r < 0.03 { 10 } else if r < 0.06 { 16 } else if r < 0.13 { 20 } else { 28 };
    n.max(least)
}

/// Smooth ups and downs, about -1 to 1, that differ with `seed`: folds, dents, the lie of a cloth.
pub fn ripple(x: f32, y: f32, seed: f32) -> f32 {
    let s = seed * 1.7;
    ((x * 1.0 + y * 0.6 + s).sin() + (x * -0.7 + y * 1.3 + s * 2.3).sin() * 0.8 + (x * 2.1 + y * 1.1 + s * 0.7).sin() * 0.5 + (x * 0.9 - y * 2.7 + s * 1.9).sin() * 0.4) / 2.7
}

impl Kb {
    fn put(&mut self, p: Vec3, n: Vec3, uv: [f32; 2], m: &Mat, ao: f32) -> u32 {
        self.m.vert_ex(p, n, m.col, if m.tint { 1.0 } else { 0.0 }, uv, m.id, ao, m.layer >> 8, m.layer)
    }

    /// Box by its corners, edges eased.
    pub fn bx(&mut self, a: [f32; 3], b: [f32; 3], m: &Mat) {
        let (lo, hi) = (Vec3::from(a).min(b.into()), Vec3::from(a).max(b.into()));
        self.block((lo + hi) * 0.5, [Vec3::X, Vec3::Y, Vec3::Z], (hi - lo) * 0.5, m);
    }

    /// An oriented box (centre, unit axes, half sizes) with the edges eased by 2 to 5 mm; sheets, strips and other small
    /// stuff stay sharp.
    pub fn block(&mut self, c: Vec3, ax: [Vec3; 3], h: Vec3, m: &Mat) {
        let t = h.min_element() * 2.0;
        let (long, mid) = (h.max_element() * 2.0, (h.x + h.y + h.z - h.min_element() - h.max_element()) * 2.0);
        self.eased(c, ax, h, if t < 0.009 || mid < 0.024 || long < 0.055 || m.id == M_GLASS { 0.0 } else { (t * 0.2).min(0.002 + t * 0.06).min(0.005) }, m);
    }

    /// `block` with edges of radius `r`: the faces' corners joined by edge and corner triangles, so light rolls over
    /// the edge and there are no more vertices than in a sharp box.
    pub fn eased(&mut self, c: Vec3, ax: [Vec3; 3], h: Vec3, r: f32, m: &Mat) {
        if h.min_element() < 5e-5 {
            return;
        }
        let long = if h.x >= h.y && h.x >= h.z { 0 } else if h.y >= h.z { 1 } else { 2 };
        let g = if m.id == M_WOOD { grain_at(c + ax[0] * 0.31) } else { [0.0; 2] };
        let hand = ax[0].cross(ax[1]).dot(ax[2]).signum();
        let sg = |b: usize| if b == 1 { 1.0f32 } else { -1.0 };
        // id[face axis][corner bits]
        let mut id = [[0u32; 8]; 3];
        for f in 0..3 {
            let (a, b) = ((f + 1) % 3, (f + 2) % 3);
            // which of the two axes on the face runs along u
            let along_a = if m.id == M_WOOD { a == long || b != long && h[a] >= h[b] } else { ax[a].y.abs() <= ax[b].y.abs() };
            for k in 0..8 {
                let s = [sg(k & 1), sg(k >> 1 & 1), sg(k >> 2 & 1)];
                let mut q = v3(s[0] * h.x, s[1] * h.y, s[2] * h.z);
                q[a] -= s[a] * r;
                q[b] -= s[b] * r;
                let (ua, ub) = (q[a] + h[a], q[b] + h[b]);
                let uv = if along_a { [g[0] + ua, g[1] + ub] } else { [g[0] + ub, g[1] + ua] };
                id[f][k] = self.put(c + ax[0] * q.x + ax[1] * q.y + ax[2] * q.z, ax[f] * s[f], uv, m, 1.0);
            }
        }
        let quad = |k: &mut Kb, q: [u32; 4], flip: bool| if flip { k.m.quad(q[0], q[3], q[2], q[1]) } else { k.m.quad(q[0], q[1], q[2], q[3]) };
        for f in 0..3 {
            let (a, b) = ((f + 1) % 3, (f + 2) % 3);
            for s in 0..2 {
                let k = |x: usize, y: usize| s << f | x << a | y << b;
                quad(self, [id[f][k(0, 0)], id[f][k(1, 0)], id[f][k(1, 1)], id[f][k(0, 1)]], (s == 0) != (hand < 0.0));
            }
        }
        if r <= 0.0 {
            return;
        }
        for e in 0..3 {
            // the four edges along axis e, between the faces of f and g
            let (f, g) = ((e + 1) % 3, (e + 2) % 3);
            for q in 0..4 {
                let k = |x: usize| x << e | (q & 1) << f | (q >> 1) << g;
                let flip = (q & 1 == 1) == (q >> 1 == 1);
                quad(self, [id[f][k(0)], id[f][k(1)], id[g][k(1)], id[g][k(0)]], flip != (hand < 0.0));
            }
        }
        for k in 0..8usize {
            let flip = k.count_ones() % 2 == 0;
            let (p, q, w) = (id[0][k], id[1][k], id[2][k]);
            if flip != (hand < 0.0) { self.m.tri(p, w, q) } else { self.m.tri(p, q, w) }
        }
    }

    /// `beam` with eased edges: a lath between two points, `w` wide in the plane with normal `n`, `t` thick along `n`.
    pub fn lath(&mut self, a: Vec3, b: Vec3, n: Vec3, w: f32, t: f32, m: &Mat) {
        let d = b - a;
        let len = d.length();
        if len < 1e-3 {
            return;
        }
        let x = d / len;
        let z = (n - x * n.dot(x)).normalize_or(x.any_orthonormal_vector());
        self.block((a + b) * 0.5, [x, z.cross(x), z], v3(len * 0.5, w * 0.5, t * 0.5), m);
    }

    /// A box with rounded edges of radius `r` and smooth normals (mattresses, china).
    pub fn soft(&mut self, a: [f32; 3], b: [f32; 3], r: f32, m: &Mat) {
        let (lo, hi) = (Vec3::from(a).min(b.into()), Vec3::from(a).max(b.into()));
        let h = (hi - lo) * 0.5;
        let r = r.min(h.min_element() * 0.98);
        if h.max_element() < 0.035 || r < 0.011 {
            // too small to see more than one step round the edge
            return self.eased((lo + hi) * 0.5, [Vec3::X, Vec3::Y, Vec3::Z], h, r * 0.75, m);
        }
        self.pad(a, b, r, 0.0, 63, m);
    }

    /// A stuffed box: rounded edges of radius `r`, and faces that swell by `crown` in their middle. `faces` leaves out
    /// those that are never seen: bits -x, +x, -y, +y, -z, +z.
    pub fn pad(&mut self, a: [f32; 3], b: [f32; 3], r: f32, crown: f32, faces: u32, m: &Mat) {
        let (lo, hi) = (Vec3::from(a).min(b.into()), Vec3::from(a).max(b.into()));
        let (c, h) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
        let r = r.min(h.min_element() * 0.98);
        let inner = h - Vec3::splat(r);
        let fine = r > 0.028;
        let line = |i: f32, h: f32| -> Vec<f32> {
            let mut v = vec![-h];
            if fine {
                v.push(-i - r * 0.414);
            }
            v.push(-i);
            if crown > 0.0 && i > 0.03 {
                if i > 0.2 { v.extend([-i * 0.55, 0.0, i * 0.55]) } else { v.push(0.0) }
            }
            if i > 1e-3 {
                v.push(i);
            }
            if fine {
                v.push(i + r * 0.414);
            }
            v.push(h);
            v
        };
        for f in 0..3 {
            let (s, t) = ((f + 1) % 3, (f + 2) % 3);
            let (us, vs) = (line(inner[s], h[s]), line(inner[t], h[t]));
            for (bit, sign) in [(0, -1.0f32), (1, 1.0)] {
                if faces >> (f * 2 + bit) & 1 == 0 {
                    continue;
                }
                let base = self.m.vertices.len() as u32;
                for u in &us {
                    for v in &vs {
                        let mut p = Vec3::ZERO;
                        p[f] = h[f] * sign;
                        p[s] = *u;
                        p[t] = *v;
                        let q = p.clamp(-inner, inner);
                        let mut n = (p - q).normalize();
                        let mut o = Vec3::ZERO;
                        if crown > 0.0 {
                            let (x, y) = (u / h[s], v / h[t]);
                            let bump = |x: f32, y: f32| ((1.0 - x * x) * (1.0 - y * y)).max(0.0).sqrt();
                            o[f] = sign * crown * bump(x, y);
                            // tip the normal by the slope of the swelling
                            n[s] += crown / h[s] * x * (1.0 - y * y) * 1.2;
                            n[t] += crown / h[t] * y * (1.0 - x * x) * 1.2;
                        }
                        let along = if m.id == M_WOOD { h[s] >= h[t] } else { t == 1 || s != 1 };
                        self.put(c + q + (p - q).normalize() * r + o, n, if along { [*u, *v] } else { [*v, *u] }, m, 1.0);
                    }
                }
                let w = vs.len() as u32;
                for i in 0..us.len() as u32 - 1 {
                    for j in 0..w - 1 {
                        let k = base + i * w + j;
                        if sign > 0.0 { self.m.quad(k, k + w, k + w + 1, k + 1) } else { self.m.quad(k, k + 1, k + w + 1, k + w) }
                    }
                }
            }
        }
    }

    /// A pillow with a knife edge, `w` wide (x), `h` high (y) and `t` thick (z) about its middle, its corners drawn in;
    /// `seed` dents it. `edge` sews a cord of that colour round it.
    #[allow(clippy::too_many_arguments)]
    pub fn pillow(&mut self, at: Vec3, q: Quat, w: f32, h: f32, t: f32, seed: f32, m: &Mat, edge: Option<&Mat>) {
        const N: usize = 9;
        let line = [-1.0f32, -0.93, -0.72, -0.38, 0.0, 0.38, 0.72, 0.93, 1.0];
        let rim = |u: f32, v: f32| v3(w * 0.5 * u * (1.0 - 0.07 * v * v * u.abs().powi(3).max(0.35)), h * 0.5 * v * (1.0 - 0.07 * u * u * v.abs().powi(3).max(0.35)), 0.0);
        let full = |u: f32, v: f32| ((1.0 - u.powi(4)).max(0.0) * (1.0 - v.powi(4)).max(0.0)).powf(0.62);
        for s in [-1.0f32, 1.0] {
            let p = |u: f32, v: f32| {
                let dent = 1.0 + 0.16 * ripple(u * 2.3 + s, v * 2.6, seed) - 0.1 * (1.0 - u * u) * (1.0 - v * v);
                rim(u, v) + Vec3::Z * s * t * 0.5 * full(u, v) * dent
            };
            self.sheet(&line, &line, s < 0.0, m, 1.0, |u, v| at + q * p(u, v), |u, v| [u * w * 0.5, v * h * 0.5]);
        }
        if let Some(e) = edge {
            let mut pts = vec![];
            for (a, b) in [((-1.0, -1.0), (1.0, -1.0)), ((1.0, -1.0), (1.0, 1.0)), ((1.0, 1.0), (-1.0, 1.0)), ((-1.0f32, 1.0f32), (-1.0f32, -1.0f32))] {
                for i in [0, 3, N - 4] {
                    let k = (line[i] + 1.0) * 0.5;
                    pts.push(at + q * rim(a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k));
                }
            }
            pts.push(pts[0]);
            self.cord(&pts, 0.0045, e);
        }
    }

    /// A smooth skin over the grid `us` x `vs`: `p` places a point, `uv` gives its texture place. It faces along
    /// dp/du x dp/dv, or the other way with `flip`.
    #[allow(clippy::too_many_arguments)]
    pub fn sheet(&mut self, us: &[f32], vs: &[f32], flip: bool, m: &Mat, ao: f32, p: impl Fn(f32, f32) -> Vec3, uv: impl Fn(f32, f32) -> [f32; 2]) {
        let base = self.m.vertices.len() as u32;
        let span = |l: &[f32], x: f32| {
            let e = (l[l.len() - 1] - l[0]) * 0.012;
            ((x - e).max(l[0]), (x + e).min(l[l.len() - 1]))
        };
        for u in us {
            for v in vs {
                let ((a, b), (c, d)) = (span(us, *u), span(vs, *v));
                let mut n = (p(b, *v) - p(a, *v)).cross(p(*u, d) - p(*u, c));
                if n.length_squared() < 1e-16 {
                    let mid = ((us[0] + us[us.len() - 1]) * 0.5, (vs[0] + vs[vs.len() - 1]) * 0.5);
                    let (x, y) = (u + (mid.0 - u) * 0.05, v + (mid.1 - v) * 0.05);
                    let ((a, b), (c, d)) = (span(us, x), span(vs, y));
                    n = (p(b, y) - p(a, y)).cross(p(x, d) - p(x, c));
                }
                let n = (n * 1e4).normalize_or(Vec3::Y);
                self.put(p(*u, *v), if flip { -n } else { n }, uv(*u, *v), m, ao);
            }
        }
        let w = vs.len() as u32;
        for i in 0..us.len() as u32 - 1 {
            for j in 0..w - 1 {
                let k = base + i * w + j;
                if flip { self.m.quad(k, k + 1, k + w + 1, k + w) } else { self.m.quad(k, k + w, k + w + 1, k + 1) }
            }
        }
    }

    /// A cloth laid over a block (-w..w, up to `top`, z0..z1): it hangs `side` down both sides and `foot` over the far
    /// end, bends over the edge with radius `r`, lies uneven by `puff` and hangs in waves.
    #[allow(clippy::too_many_arguments)]
    pub fn cover(&mut self, w: f32, top: f32, z0: f32, z1: f32, side: f32, foot: f32, r: f32, puff: f32, seed: f32, m: &Mat) {
        let arc = r * FRAC_PI_2;
        // over an edge: (along, down) after `e` metres of cloth past the start of the bend
        let over = |e: f32| if e <= 0.0 { (e, 0.0) } else if e < arc { (r * (e / r).sin(), r * (1.0 - (e / r).cos())) } else { (r, r + e - arc) };
        let half = w - r + arc + (side - r).max(0.0);
        let len = z1 - z0 - if foot > 0.0 { r - arc - (foot - r).max(0.0) } else { 0.0 };
        let flat = w - r;
        let mut us = vec![-half, -(half + flat + arc) * 0.5, -flat - arc, -flat - arc * 0.5, -flat];
        us.extend([-0.75, -0.5, -0.25, 0.0, 0.25, 0.5, 0.75].map(|k| k * flat));
        us.extend([flat, flat + arc * 0.5, flat + arc, (half + flat + arc) * 0.5, half]);
        let n = ((len / 0.13) as usize).clamp(4, 16);
        let stop = z1 - z0 - r;
        let mut vs: Vec<f32> = (0..=n).map(|i| if foot > 0.0 { stop } else { len } * i as f32 / n as f32).collect();
        if foot > 0.0 {
            vs.extend([stop + arc * 0.5, stop + arc, len]);
        }
        let p = |a: f32, b: f32| {
            let (ox, dx) = over(a.abs() - flat);
            let (oz, dz) = if foot > 0.0 { over(b - stop) } else { (b - stop, 0.0) };
            let hang = (dx - r).max(0.0);
            let lie = puff * (0.55 * ripple(a * 5.5, b * 4.2, seed) + 0.45 * ripple(a * 13.0 + b * 4.0, b * 9.0, seed + 3.0));
            let wave = (0.012 + puff * 0.3).min(0.03) * (hang / 0.2).min(1.0) * (1.0 - (dz / r).min(1.0)) * ((b * 17.0 + seed + (b * 5.0 + seed).sin() * 1.8).sin() + 0.9) * 0.6;
            let y = top - dx.max(dz) + lie * (1.0 - (dx.max(dz) / r).min(1.0) * 0.8);
            let hem = if hang > 0.0 { 0.014 * ripple(b * 3.0, 1.0, seed + 5.0) } else { 0.0 };
            v3(a.signum() * (flat + ox + wave), y + hem, z0 + stop + oz)
        };
        self.sheet(&us, &vs, true, m, 1.0, p, |a, b| [a, b]);
        // the thickness of its free head end
        let lip = |a: f32, b: f32| p(a, 0.0) - Vec3::Y * b;
        self.sheet(&us, &[0.0, (puff * 2.0).clamp(0.006, 0.035)], false, m, 0.9, lip, |a, b| [a, b]);
    }

    /// Turned work: a profile of (radius, height) spun about a vertical axis at `c`; `e` squeezes it to an ellipse
    /// (x, z). Profiles run upwards on an outer face; run them down again for the inside of a bowl. Gentle bends in the
    /// profile are smooth, sharp ones stay edges; `n` is the fewest sides.
    pub fn turned(&mut self, c: Vec3, prof: &[(f32, f32)], n: usize, e: [f32; 2], m: &Mat) {
        let big = prof.iter().map(|p| p.0).fold(0.0, f32::max) * e[0].max(e[1]);
        self.spun(c, prof, if n <= 5 { n } else { sides(big, n) }, e, m);
    }

    /// `turned` with exactly `n` sides.
    pub fn spun(&mut self, c: Vec3, prof: &[(f32, f32)], n: usize, e: [f32; 2], m: &Mat) {
        let segs: Vec<[(f32, f32); 2]> = prof.windows(2).map(|w| [w[0], w[1]]).filter(|[a, b]| (a.0 - b.0).abs() + (a.1 - b.1).abs() > 1e-5).collect();
        let nr: Vec<(f32, f32, f32)> = segs
            .iter()
            .map(|[a, b]| {
                let l = (a.0 - b.0).hypot(a.1 - b.1);
                ((b.1 - a.1) / l, (a.0 - b.0) / l, l)
            })
            .collect();
        let round = |i: usize, j: usize| n > 5 && nr[i].0 * nr[j].0 + nr[i].1 * nr[j].1 > 0.62;
        // the longer neighbour wins, so a wide flat face stays flat up to its eased edge
        let mix = |i: usize, j: usize| ((nr[i].0 * nr[i].2 + nr[j].0 * nr[j].2), (nr[i].1 * nr[i].2 + nr[j].1 * nr[j].2));
        let g = if m.id == M_WOOD { grain_at(c) } else { [0.0; 2] };
        let big = prof.iter().map(|p| p.0).fold(0.0, f32::max);
        let ring = |k: &mut Kb, (r, y): (f32, f32), nn: (f32, f32)| -> u32 {
            let base = k.m.vertices.len() as u32;
            for i in 0..=n {
                let a = if i == n { 0.0 } else { i as f32 / n as f32 * TAU };
                let (s, q) = a.sin_cos();
                let t = i as f32 / n as f32 * TAU;
                // a board turned to a disc keeps its straight grain
                let uv = if nn.0.abs() < 0.3 { [g[0] + q * r * e[0], g[1] + s * r * e[1]] } else { [g[0] + y, g[1] + t * big] };
                k.put(c + v3(q * r * e[0], y, s * r * e[1]), v3(nn.0 * q / e[0], nn.1, nn.0 * s / e[1]), uv, m, 1.0);
            }
            base
        };
        let mut last: Option<u32> = None;
        for (i, [a, b]) in segs.iter().enumerate() {
            let lo = match last {
                Some(l) => l,
                None => ring(self, *a, (nr[i].0, nr[i].1)),
            };
            let smooth = i + 1 < segs.len() && round(i, i + 1);
            let hi = ring(self, *b, if smooth { mix(i, i + 1) } else { (nr[i].0, nr[i].1) });
            for k in 0..n as u32 {
                if a.0 > 1e-5 && b.0 > 1e-5 {
                    self.m.quad(lo + k, hi + k, hi + k + 1, lo + k + 1);
                } else if a.0 > 1e-5 {
                    self.m.tri(lo + k, hi + k, lo + k + 1);
                } else {
                    self.m.tri(lo + k, hi + k, hi + k + 1);
                }
            }
            last = smooth.then_some(hi);
        }
    }

    /// `turned` about an axis towards +z.
    pub fn turned_z(&mut self, c: Vec3, prof: &[(f32, f32)], n: usize, m: &Mat) {
        let mut k = Kb::default();
        k.turned(Vec3::ZERO, prof, n, [1.0; 2], m);
        self.place_q(&k, c, Quat::from_rotation_x(FRAC_PI_2));
    }

    /// `turned` from `a` to `b`: the heights of the profile are shares of the way.
    pub fn turned_between(&mut self, a: Vec3, b: Vec3, prof: &[(f32, f32)], n: usize, m: &Mat) {
        let l = a.distance(b);
        let mut k = Kb::default();
        k.turned(Vec3::ZERO, &prof.iter().map(|(r, y)| (*r, y * l)).collect::<Vec<_>>(), n, [1.0; 2], m);
        self.place_q(&k, a, Quat::from_rotation_arc(Vec3::Y, (b - a).normalize_or(Vec3::Y)));
    }

    /// An upright round post from y0 to y1, smooth all round.
    pub fn post(&mut self, c: Vec3, r: f32, y0: f32, y1: f32, n: usize, m: &Mat, cap: bool) {
        let n = sides(r, n);
        let e = (r * 0.12).min(0.003);
        if cap {
            self.spun(c, &[(r, y0), (r, y1 - e), (r - e, y1), (0.0, y1)], n, [1.0; 2], m);
        } else {
            self.spun(c, &[(r, y0), (r, y1)], n, [1.0; 2], m);
        }
    }

    /// A round bar along a line of points, bent (not mitred) where it turns, its ends closed.
    pub fn tube(&mut self, pts: &[Vec3], r: f32, n: usize, m: &Mat) {
        let mut line: Vec<Vec3> = vec![];
        for p in pts {
            if line.last().is_none_or(|q: &Vec3| q.distance(*p) > 1e-4) {
                line.push(*p);
            }
        }
        if line.len() < 2 {
            return;
        }
        let closed = line.len() > 3 && line[0].distance(line[line.len() - 1]) < 1e-3;
        let mut way = vec![line[0]];
        for i in 1..line.len() - 1 {
            let (a, p, b) = (line[i - 1], line[i], line[i + 1]);
            let (u, v) = (a - p, b - p);
            let k = (r * 2.6).min(u.length() * 0.45).min(v.length() * 0.45);
            if r < 0.0075 || u.normalize().dot(v.normalize()) < -0.86 {
                way.push(p);
                continue;
            }
            let (s, t) = (p + u.normalize() * k, p + v.normalize() * k);
            way.extend([s, (s + t) * 0.25 + p * 0.5, t]);
        }
        way.push(line[line.len() - 1]);
        let n = if n < 4 { n } else { sides(r, n) };
        self.pipe(&way, r, n, closed, r > 0.0035 && !closed, m);
    }

    /// A thin cord or cable: four sides, smooth.
    pub fn cord(&mut self, pts: &[Vec3], r: f32, m: &Mat) {
        let closed = pts.len() > 3 && pts[0].distance(pts[pts.len() - 1]) < 1e-3;
        self.pipe(pts, r, 4, closed, false, m);
    }

    fn pipe(&mut self, p: &[Vec3], r: f32, n: usize, closed: bool, caps: bool, m: &Mat) {
        let k = p.len();
        let dir = |i: usize| (p[i + 1] - p[i]).normalize_or_zero();
        let d0 = dir(0);
        let mut u = d0.cross(if d0.y.abs() > 0.9 { Vec3::X } else { Vec3::Y }).normalize_or(Vec3::X);
        let g = if m.id == M_WOOD { grain_at(p[0]) } else { [0.0; 2] };
        let (mut rings, mut run) = (vec![], g[0]);
        for i in 0..k {
            let (before, after) = (if i > 0 { dir(i - 1) } else if closed { dir(k - 2) } else { d0 }, if i + 1 < k { dir(i) } else if closed { d0 } else { dir(k - 2) });
            let t = (before + after).normalize_or(after);
            // carry the frame along without twist, and open the ring at the mitre
            u = (u - t * u.dot(t)).normalize_or(t.any_orthonormal_vector());
            let v = t.cross(u);
            let wide = (1.0 / t.dot(after).max(0.6)).min(1.5);
            let bend = (after - before).normalize_or_zero();
            if i > 0 {
                run += p[i].distance(p[i - 1]);
            }
            let base = self.m.vertices.len() as u32;
            for j in 0..=n {
                let a = if j == n { 0.0 } else { j as f32 / n as f32 * TAU };
                let q = u * a.cos() + v * a.sin();
                let off = q + bend * q.dot(bend) * (wide - 1.0);
                self.put(p[i] + off * r, q, [run, g[1] + j as f32 / n as f32 * TAU * r], m, 1.0);
            }
            rings.push((base, t, u, v));
        }
        for w in rings.windows(2) {
            for j in 0..n as u32 {
                self.m.quad(w[0].0 + j, w[0].0 + j + 1, w[1].0 + j + 1, w[1].0 + j);
            }
        }
        if caps {
            for (i, s) in [(0, -1.0f32), (k - 1, 1.0)] {
                let (_, t, u, v) = rings[i];
                let base = self.m.vertices.len() as u32;
                for j in 0..n {
                    let a = j as f32 / n as f32 * TAU;
                    let q = u * a.cos() + v * a.sin();
                    self.put(p[i] + q * r, t * s, [q.dot(u) * r, q.dot(v) * r], m, 1.0);
                }
                for j in 1..n as u32 - 1 {
                    if s > 0.0 { self.m.tri(base, base + j, base + j + 1) } else { self.m.tri(base, base + j + 1, base + j) }
                }
            }
        }
    }

    /// A bar of rectangular section with eased long edges along a line of (point, width, thickness): tapered legs,
    /// bent back rests, arms. Its width lies along `side`.
    pub fn sweep(&mut self, pts: &[(Vec3, f32, f32)], side: Vec3, m: &Mat) {
        let k = pts.len();
        let g = if m.id == M_WOOD { grain_at(pts[0].0 + pts[k - 1].0) } else { [0.0; 2] };
        let (mut base, mut run) = (vec![], g[0]);
        let mut ends = [[Vec3::ZERO; 4]; 2];
        let mut dirs = [Vec3::Y; 2];
        for (i, &(p, w, t)) in pts.iter().enumerate() {
            let (a, b) = (pts[i.max(1) - 1].0, pts[(i + 1).min(k - 1)].0);
            let d = (b - a).normalize_or(Vec3::Y);
            let u = (side - d * side.dot(d)).normalize_or(d.any_orthonormal_vector());
            let v = d.cross(u);
            if i > 0 {
                run += p.distance(pts[i - 1].0);
            }
            let (x, y) = (w * 0.5, t * 0.5);
            let r = (x.min(y) * 0.4).min(0.005);
            base.push(self.m.vertices.len() as u32);
            // two corners to a face, going round from +u to +v
            for (n, e, h, l, across) in [(u, v, x, y, w), (v, -u, y, x, t), (-u, -v, x, y, w), (-v, u, y, x, t)] {
                for s in [-1.0f32, 1.0] {
                    self.put(p + n * h + e * s * (l - r), n, [run, g[1] + across + s * l], m, 1.0);
                }
            }
            if i == 0 || i == k - 1 {
                let c = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].map(|(q, s)| p + u * q * (x - r * 0.5) + v * s * (y - r * 0.5));
                ends[(i > 0) as usize] = c;
                dirs[(i > 0) as usize] = if i == 0 { -d } else { d };
            }
        }
        for w in base.windows(2) {
            for j in 0..8 {
                let q = (j + 1) % 8;
                self.m.quad(w[0] + j, w[0] + q, w[1] + q, w[1] + j);
            }
        }
        for i in 0..2 {
            let id = ends[i].map(|p| self.put(p, dirs[i], [g[0] + p.x + p.y, g[1] + p.z], m, 1.0));
            if i == 1 { self.m.quad(id[0], id[1], id[2], id[3]) } else { self.m.quad(id[0], id[3], id[2], id[1]) }
        }
    }

    /// A leg from its top at `a` to its foot at `b`, square and tapering from `t0` to `t1`.
    pub fn leg(&mut self, a: Vec3, b: Vec3, t0: f32, t1: f32, m: &Mat) {
        self.sweep(&[(b, t1, t1), (a, t0, t0)], Vec3::X, m);
    }

    /// Moulded work facing +z in the rectangle x0..x1, y0..y1: mitred rings of (inset from the edge, height above `z`),
    /// and a flat field of `field` inside the last one. Doors, drawer fronts, frames, sunk panels.
    #[allow(clippy::too_many_arguments)]
    pub fn moulded(&mut self, x0: f32, x1: f32, y0: f32, y1: f32, z: f32, rings: &[(f32, f32)], m: &Mat, field: &Mat) {
        let g = if m.id == M_WOOD { grain_at(v3(x0, y0, z)) } else { [0.0; 2] };
        let c = |(i, h): (f32, f32)| [v3(x0 + i, y0 + i, z + h), v3(x1 - i, y0 + i, z + h), v3(x1 - i, y1 - i, z + h), v3(x0 + i, y1 - i, z + h)];
        for w in rings.windows(2) {
            let (a, b) = (c(w[0]), c(w[1]));
            let (di, dh) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            for k in 0..4 {
                let (q, out) = ((k + 1) % 4, [-Vec3::Y, Vec3::X, Vec3::Y, -Vec3::X][k]);
                let n = (out * dh + Vec3::Z * di).normalize_or(out);
                let n = if di.abs() < 1e-6 { out * dh.signum() } else { n };
                // rails are grained across, stiles upright
                let uv = |p: Vec3| if k % 2 == 0 { [g[0] + p.x, g[1] + p.y + p.z] } else { [g[0] + p.y, g[1] + p.x + p.z] };
                let id = [a[k], a[q], b[q], b[k]].map(|p| self.put(p, n, uv(p), m, 1.0));
                self.m.quad(id[0], id[1], id[2], id[3]);
            }
        }
        let e = c(*rings.last().unwrap());
        let tall = y1 - y0 > x1 - x0;
        let id = e.map(|p| self.put(p, Vec3::Z, if tall { [g[0] + p.y, g[1] + p.x] } else { [g[0] + p.x, g[1] + p.y] }, field, 1.0));
        self.m.quad(id[0], id[1], id[2], id[3]);
    }

    /// Bend what was built since the vertex `from`: `f` moves every point, and the normals follow.
    pub fn warp(&mut self, from: usize, f: impl Fn(Vec3) -> Vec3) {
        const E: f32 = 1e-3;
        for v in &mut self.m.vertices[from..] {
            let p = Vec3::from(v.pos);
            let d = |e: Vec3| f(p + e * E) - f(p - e * E);
            let (x, y, z) = (d(Vec3::X), d(Vec3::Y), d(Vec3::Z));
            let nv = v.normal;
            let g = |k: u32| ((nv >> k) & 0xff) as u8 as i8 as f32 / 127.0;
            let n = (y.cross(z) * g(0) + z.cross(x) * g(8) + x.cross(y) * g(16)) * 1e4;
            v.pos = f(p).to_array();
            v.normal = crate::treegen::pack_snorm(n.normalize_or(Vec3::Y)) | (nv & 0xff00_0000);
        }
    }

    /// Add another build, turned by `q` and moved.
    pub fn place_q(&mut self, o: &Kb, at: Vec3, q: Quat) {
        let base = self.m.vertices.len() as u32;
        self.m.vertices.extend(o.m.vertices.iter().map(|v| {
            let mut v = *v;
            let nv = v.normal;
            let f = |k: u32| ((nv >> k) & 0xff) as u8 as i8 as f32 / 127.0;
            v.pos = (at + q * Vec3::from(v.pos)).to_array();
            v.normal = crate::treegen::pack_snorm(q * v3(f(0), f(8), f(16))) | (nv & 0xff00_0000);
            v
        }));
        self.m.indices.extend(o.m.indices.iter().map(|i| i + base));
    }
    pub fn place(&mut self, o: &Kb, at: Vec3, yaw: f32) {
        self.place_q(o, at, Quat::from_rotation_y(yaw));
    }

    /// A cloth hung in folds from (x0, z) to (x1, z), top to bottom, on both faces: tight at the heading, fuller and
    /// uneven at the hem.
    #[allow(clippy::too_many_arguments)]
    pub fn drape(&mut self, x0: f32, x1: f32, z: f32, top: f32, bot: f32, fold: f32, m: &Mat) {
        let w = x1 - x0;
        let n = ((w / (fold * 0.8)).round() as usize).clamp(6, 72);
        let us: Vec<f32> = (0..=n).map(|i| i as f32 / n as f32).collect();
        let vs: &[f32] = if top - bot > 0.8 { &[0.0, 0.12, 1.0] } else { &[0.0, 1.0] };
        let waves = (w / (fold * 3.1)).max(1.0).round();
        let p = |u: f32, v: f32| {
            let t = u * waves * TAU;
            let amp = fold * (0.32 + 0.24 * v) * (0.85 + 0.3 * (u * waves * 1.9 + x0 * 7.0).sin());
            let drift = fold * 0.25 * v * (t * 0.5 + x0 * 3.0).sin();
            v3(x0 + w * u + drift * (u * (1.0 - u) * 8.0).min(1.0), top + (bot - top) * v, z + amp * (t + 0.5 * v * (t * 0.37 + x0).sin()).cos())
        };
        for flip in [false, true] {
            self.sheet(&us, vs, !flip, m, 0.94, p, |u, v| [x0 + w * 1.6 * u, top + (bot - top) * v]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normal(v: &crate::treegen::Vertex) -> Vec3 {
        let f = |k: u32| ((v.normal >> k) & 0xff) as u8 as i8 as f32 / 127.0;
        v3(f(0), f(8), f(16))
    }

    /// Every triangle is wound to the side its normals point to, and has a size.
    fn faces_out(k: &Kb, what: &str) {
        for t in k.m.indices.chunks(3) {
            let v = [0, 1, 2].map(|i| &k.m.vertices[t[i] as usize]);
            let p = v.map(|v| Vec3::from(v.pos));
            assert!(p.iter().all(|p| p.is_finite()), "{what}: a point at {p:?}");
            let n = (p[1] - p[0]).cross(p[2] - p[0]);
            let m = v.map(normal);
            if n.length() > 1e-7 {
                assert!(n.dot(m[0] + m[1] + m[2]) > 0.0, "{what}: a triangle at {} faces {} and not {}", p[0], n.normalize(), m[0]);
            }
        }
    }

    fn volume(k: &Kb) -> f32 {
        k.m.indices.chunks(3).map(|t| { let p = [0, 1, 2].map(|i| Vec3::from(k.m.vertices[t[i] as usize].pos)); p[0].dot(p[1].cross(p[2])) / 6.0 }).sum()
    }

    #[test]
    fn eased_boxes_keep_their_vertices() {
        let m = Mat::new(M_WOOD, [0.5; 3]);
        let mut k = Kb::default();
        k.bx([0.0; 3], [1.0, 0.04, 0.5], &m);
        assert_eq!((k.m.vertices.len(), k.m.triangles()), (24, 44));
        faces_out(&k, "box");
        assert!((volume(&k) - 0.02).abs() < 2e-4, "{}", volume(&k));
        let mut k = Kb::default();
        k.bx([0.0; 3], [1.0, 0.004, 0.5], &m);
        assert_eq!((k.m.vertices.len(), k.m.triangles()), (24, 12));
        let mut k = Kb::default();
        k.block(Vec3::ZERO, [Vec3::X, Vec3::Z, Vec3::Y], v3(0.5, 0.3, 0.2), &m);
        faces_out(&k, "a box with left-handed axes");
    }

    #[test]
    fn shapes_face_outwards() {
        let m = Mat::new(M_PAINT, [0.5; 3]);
        let build = |f: &dyn Fn(&mut Kb)| { let mut k = Kb::default(); f(&mut k); k };
        for (what, solid, k) in [
            ("pad", true, build(&|k| k.pad([-0.3, 0.0, -0.3], [0.3, 0.2, 0.3], 0.06, 0.03, 63, &m))),
            ("pillow", true, build(&|k| k.pillow(Vec3::Y, Quat::IDENTITY, 0.5, 0.4, 0.15, 2.0, &m, None))),
            ("lathe", true, build(&|k| k.turned(Vec3::ZERO, &[(0.0, 0.0), (0.1, 0.0), (0.12, 0.2), (0.0, 0.25)], 12, [1.0; 2], &m))),
            ("tube", true, build(&|k| k.tube(&[Vec3::ZERO, Vec3::Y, v3(1.0, 1.0, 0.0), v3(1.0, 1.0, 1.0)], 0.02, 8, &m))),
            ("ring", true, build(&|k| k.tube(&(0..=12).map(|i| (i as f32 / 12.0 * TAU).sin_cos()).map(|(s, c)| v3(c, 0.0, s)).collect::<Vec<_>>(), 0.02, 8, &m))),
            ("sweep", true, build(&|k| k.sweep(&[(Vec3::ZERO, 0.03, 0.03), (Vec3::Y * 0.4, 0.04, 0.05), (v3(0.0, 0.9, -0.1), 0.03, 0.02)], Vec3::X, &m))),
            ("cover", false, build(&|k| k.cover(0.7, 0.5, -0.5, 1.0, 0.25, 0.2, 0.05, 0.0, 1.0, &m))),
            ("drape", false, build(&|k| k.drape(-0.3, 0.3, 0.0, 2.0, 0.1, 0.06, &m))),
            ("moulding", false, build(&|k| k.moulded(0.0, 0.5, 0.0, 0.7, 0.0, &[(0.0, 0.0), (0.002, 0.018), (0.05, 0.018), (0.06, 0.008)], &m, &m))),
        ] {
            faces_out(&k, what);
            if solid {
                assert!(volume(&k) > 0.0, "{what} is inside out");
            }
        }
    }
}
