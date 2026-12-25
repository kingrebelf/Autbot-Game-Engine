//! The shapes aircraft and ships are made of: smooth surfaces painted in areas with clean edges, bodies given by a table
//! of sections, wings with an aerofoil section, turned parts, pipes, plates and light rails. Normals come from the
//! surface itself, so curved parts shade as curves however few faces they have.

use super::super::kit::{Kb, Mat, M_GLOW, M_METAL};
use super::super::lettering::{self, Face, Text};
use super::super::sitekit::v;
use glam::{Vec2, Vec3};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

// ------------------------------------------------------------------ materials

/// The shader's lacquered, polished and moulded finishes (vehicle/procedural/piece.rs has the full list).
const M_CAR: u32 = 68;
mod finish {
    pub const PAINT: u32 = 0;
    pub const RUBBER: u32 = 2;
    pub const CHROME: u32 = 3;
    pub const ALLOY: u32 = 4;
    pub const GAP: u32 = 14;
    pub const TINTED: u32 = 16;
}

/// Glossy lacquer under a clear coat (the shader's car paint).
pub fn gloss(c: [f32; 3]) -> Mat {
    Mat::new(M_CAR, c).layer(finish::PAINT)
}
/// Bare or lacquered aluminium.
pub fn alloy(c: [f32; 3]) -> Mat {
    Mat::new(M_CAR, c).layer(finish::ALLOY)
}
pub fn chrome() -> Mat {
    Mat::new(M_CAR, [0.86, 0.87, 0.88]).layer(finish::CHROME)
}
pub fn rubber() -> Mat {
    Mat::new(M_CAR, [0.16, 0.16, 0.165]).layer(finish::RUBBER)
}
/// Windows seen from outside: the dark of a cabin behind a mirror of the sky.
pub fn pane() -> Mat {
    Mat::new(M_CAR, [0.11, 0.125, 0.13]).layer(finish::TINTED)
}
/// Glass to look through, one face for both sides.
pub fn clear() -> Mat {
    Mat { col: v(0.8, 0.86, 0.83), id: 60, tint: false, layer: 8 }
}
/// The black of a gap or an opening.
pub fn gap() -> Mat {
    Mat::new(M_CAR, [0.05, 0.05, 0.05]).layer(finish::GAP)
}
/// Welded or riveted plates: a joint every so often, no two sheets quite alike.
pub fn plates(c: [f32; 3]) -> Mat {
    Mat::new(M_METAL, c).layer(2)
}
/// A window that is dark by day and lit after dark.
pub fn lit(c: [f32; 3], on: bool) -> Mat {
    if on { Mat::new(M_GLOW, c.map(|c| c * 0.3)).layer(64 + 63) } else { pane() }
}
/// A lamp that is on day and night.
pub fn lamp(c: [f32; 3]) -> Mat {
    Mat::new(M_GLOW, c).layer(63)
}
/// `a` mixed with `b` (both as they are in the vertex).
pub fn blend(a: Mat, b: Mat, t: f32) -> Mat {
    Mat { col: a.col.lerp(b.col, t), ..a }
}

pub fn noise(seed: u64, i: u64) -> f32 {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ i.wrapping_add(17).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 31;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 29)) & 0xffff) as f32 / 65535.0
}
/// Smooth value noise along one line, 0 to 1.
pub fn drift(seed: u64, x: f32) -> f32 {
    let i = x.floor();
    let f = x - i;
    let (a, b) = (noise(seed, (i as i64 + 9000) as u64), noise(seed, (i as i64 + 9001) as u64));
    a + (b - a) * f * f * (3.0 - 2.0 * f)
}

// ------------------------------------------------------------------ lines and curves

/// `n` steps from `a` to `b`.
pub fn steps(a: f32, b: f32, n: usize) -> Vec<f32> {
    (0..=n).map(|i| a + (b - a) * i as f32 / n as f32).collect()
}

/// A smooth curve through points that never overshoots them (Fritsch and Carlson's monotone cubic). `x` rises.
pub fn curve(p: &[(f32, f32)], x: f32) -> f32 {
    let n = p.len();
    if x <= p[0].0 { return p[0].1; }
    if x >= p[n - 1].0 { return p[n - 1].1; }
    let i = (p.partition_point(|q| q.0 <= x) - 1).min(n - 2);
    let slope = |i: usize| (p[i + 1].1 - p[i].1) / (p[i + 1].0 - p[i].0).max(1e-6);
    let tan = |i: usize| {
        if i == 0 { return slope(0); }
        if i == n - 1 { return slope(n - 2); }
        let (a, b) = (slope(i - 1), slope(i));
        if a * b <= 0.0 { 0.0 } else { let (h, g) = (p[i].0 - p[i - 1].0, p[i + 1].0 - p[i].0); 3.0 * (h + g) / ((2.0 * g + h) / a + (g + 2.0 * h) / b) }
    };
    let h = p[i + 1].0 - p[i].0;
    let t = (x - p[i].0) / h;
    let (t2, t3) = (t * t, t * t * t);
    p[i].1 * (2.0 * t3 - 3.0 * t2 + 1.0) + tan(i) * h * (t3 - 2.0 * t2 + t) + p[i + 1].1 * (3.0 * t2 - 2.0 * t3) + tan(i + 1) * h * (t3 - t2)
}

pub fn spow(x: f32, e: f32) -> f32 {
    x.signum() * x.abs().powf(e)
}

/// Distance to a convex or concave polygon, negative inside, its corners rounded by `r`.
pub fn poly(p: Vec2, c: &[[f32; 2]], r: f32) -> f32 {
    let n = c.len();
    let mut d = f32::MAX;
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (Vec2::from(c[i]), Vec2::from(c[(i + 1) % n]));
        let e = b - a;
        let w = p - a;
        d = d.min((w - e * (w.dot(e) / e.length_squared()).clamp(0.0, 1.0)).length());
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    (if inside { -d } else { d }) - r
}

// ------------------------------------------------------------------ painted surfaces

/// A signed distance to an edge, negative inside.
pub type Side<'a> = Box<dyn Fn(Vec3) -> f32 + 'a>;

/// Part of a surface with a material of its own: where every distance is below zero. (Several, so that the corner
/// between two edges is a corner however wide the cells are. A band between two edges is best made of two areas, one
/// over the other: a cell wider than the band would miss it.)
pub struct Area<'a> {
    pub sides: Vec<Side<'a>>,
    pub m: Mat,
}

pub fn area<'a>(m: Mat, at: impl Fn(Vec3) -> f32 + 'a) -> Area<'a> {
    Area { sides: vec![Box::new(at)], m }
}

/// A convex pane: `to` lays the point out flat, `c` are its corners there; `limit` keeps it to one part of the body.
pub fn pane_area<'a>(m: Mat, to: impl Fn(Vec3) -> Vec2 + Copy + 'a, c: &[[f32; 2]], limit: impl Fn(Vec3) -> f32 + 'a) -> Area<'a> {
    let n = c.len();
    let turn: f32 = (0..n).map(|i| Vec2::from(c[i]).perp_dot(Vec2::from(c[(i + 1) % n]))).sum();
    let mut sides: Vec<Side<'a>> = vec![Box::new(limit)];
    for i in 0..n {
        let (a, b) = (Vec2::from(c[i]), Vec2::from(c[(i + 1) % n]));
        let e = (b - a).normalize() * turn.signum();
        sides.push(Box::new(move |p| (to(p) - a).perp_dot(e)));
    }
    Area { sides, m }
}

/// A smooth surface f(u, v). Cells on the edge of an area are cut along it, so paint, windows and skin lie in one
/// surface with sharp borders and nothing to flicker.
pub struct Skin<'a> {
    pub f: &'a dyn Fn(f32, f32) -> Vec3,
    /// a direction the outside looks in, at (u, v) and its point
    pub out: &'a dyn Fn(f32, f32, Vec3) -> Vec3,
    pub m: Mat,
    /// earlier ones lie over later ones
    pub areas: &'a [Area<'a>],
    /// changes the colour from place to place (dirt, fading, rust)
    pub tone: Option<&'a dyn Fn(Vec3, Vec3) -> Vec3>,
    pub uv: &'a dyn Fn(f32, f32, Vec3) -> [f32; 2],
}

/// Texture place for parts seen from the side. (Kept above 2 up: the shader's road dirt lies below that.)
pub fn side_uv(_: f32, _: f32, p: Vec3) -> [f32; 2] {
    [p.z + p.x * 0.37, p.y + 10.0]
}
pub fn flat_uv(_: f32, _: f32, p: Vec3) -> [f32; 2] {
    [p.x + 100.0, p.z + 200.0]
}

fn normal_of(k: &Kb, i: u32) -> Vec3 {
    let n = k.m.vertices[i as usize].normal;
    v((n & 0xff) as u8 as i8 as f32, ((n >> 8) & 0xff) as u8 as i8 as f32, ((n >> 16) & 0xff) as u8 as i8 as f32) / 127.0
}

/// The normal of a surface at a point.
pub fn normal(f: &dyn Fn(f32, f32) -> Vec3, out: &dyn Fn(f32, f32, Vec3) -> Vec3, us: &[f32], vs: &[f32], u: f32, w: f32) -> Vec3 {
    let (u0, u1, v0, v1) = (us[0], us[us.len() - 1], vs[0], vs[vs.len() - 1]);
    let (eu, ev) = ((u1 - u0) * 7e-4, (v1 - v0) * 7e-4);
    let (a, b) = ((u - eu).max(u0.min(u1)).min(u1.max(u0)), (u + eu).min(u1.max(u0)).max(u0.min(u1)));
    let (c, d) = ((w - ev).max(v0.min(v1)).min(v1.max(v0)), (w + ev).min(v1.max(v0)).max(v0.min(v1)));
    let n = (f(b, w) - f(a, w)).cross(f(u, d) - f(u, c));
    let o = out(u, w, f(u, w));
    let n = n.normalize_or_zero();
    if n == Vec3::ZERO { o.normalize_or(Vec3::Y) } else if n.dot(o) < 0.0 { -n } else { n }
}

impl Skin<'_> {
    pub fn draw(&self, k: &mut Kb, us: &[f32], vs: &[f32]) {
        let mut made: HashMap<(u32, u32, usize), u32> = HashMap::new();
        let mut vert = |k: &mut Kb, p: Vec2, w: usize| -> u32 {
            *made.entry((p.x.to_bits(), p.y.to_bits(), w)).or_insert_with(|| {
                let m = if w == 0 { self.m } else { self.areas[w - 1].m };
                let q = (self.f)(p.x, p.y);
                let n = normal(self.f, self.out, us, vs, p.x, p.y);
                let c = self.tone.map_or(m.col, |t| t(q, m.col));
                k.m.vert_ex(q, n, c, 0.0, (self.uv)(p.x, p.y, q), m.id, 1.0, m.layer >> 8, m.layer)
            })
        };
        for j in 0..vs.len() - 1 {
            for i in 0..us.len() - 1 {
                let mut rest = vec![vec![Vec2::new(us[i], vs[j]), Vec2::new(us[i + 1], vs[j]), Vec2::new(us[i + 1], vs[j + 1]), Vec2::new(us[i], vs[j + 1])]];
                for (w, a) in self.areas.iter().enumerate() {
                    let mut left = vec![];
                    for whole in rest {
                        let mut inn = whole.clone();
                        let mut cut = vec![];
                        for s in &a.sides {
                            let g = |p: Vec2| s((self.f)(p.x, p.y));
                            let d: Vec<f32> = inn.iter().map(|p| g(*p)).collect();
                            if d.iter().all(|d| *d < 0.0) { continue; }
                            if d.iter().all(|d| *d >= 0.0) { inn.clear(); break; }
                            let (i, o) = split(&inn, &d, &g);
                            cut.push(o);
                            inn = i;
                        }
                        if inn.len() < 3 {
                            // (nothing of it is in the area: leave the cell uncut)
                            left.push(whole);
                            continue;
                        }
                        self.fan(k, &inn, |k, p| vert(k, p, w + 1));
                        left.extend(cut.into_iter().filter(|c| c.len() >= 3));
                    }
                    rest = left;
                    if rest.is_empty() { break; }
                }
                for r in &rest { self.fan(k, r, |k, p| vert(k, p, 0)); }
            }
        }
    }
    fn fan(&self, k: &mut Kb, p: &[Vec2], mut vert: impl FnMut(&mut Kb, Vec2) -> u32) {
        if p.len() < 3 { return; }
        let q: Vec<Vec3> = p.iter().map(|p| (self.f)(p.x, p.y)).collect();
        let id: Vec<u32> = p.iter().map(|p| vert(k, *p)).collect();
        // a quad is split along its shorter diagonal
        let s = usize::from(p.len() == 4 && q[1].distance_squared(q[3]) < q[0].distance_squared(q[2]));
        let o = (self.out)(p[0].x, p[0].y, q[0]);
        for i in 1..p.len() - 1 {
            let (a, b, c) = (s, (s + i) % p.len(), (s + i + 1) % p.len());
            let f = (q[b] - q[a]).cross(q[c] - q[a]);
            if f.length_squared() < 1e-13 { continue; }
            // (the normals know the outside better than a hint far from the face)
            let n = [a, b, c].iter().map(|i| normal_of(k, id[*i])).sum::<Vec3>();
            let way = if n.length_squared() > 0.01 { f.dot(n) } else { f.dot(o) };
            if way >= 0.0 { k.m.tri(id[a], id[b], id[c]) } else { k.m.tri(id[a], id[c], id[b]) }
        }
    }
}

/// Cut a polygon along d = 0: what is inside and what is left.
fn split(p: &[Vec2], d: &[f32], g: &impl Fn(Vec2) -> f32) -> (Vec<Vec2>, Vec<Vec2>) {
    let (mut inn, mut out) = (vec![], vec![]);
    let n = p.len();
    for i in 0..n {
        let j = (i + 1) % n;
        if d[i] < 0.0 { inn.push(p[i]) } else { out.push(p[i]) }
        if (d[i] < 0.0) != (d[j] < 0.0) {
            // the same point whichever cell asks
            let (a, b, da, db) = if (p[i].x, p[i].y) < (p[j].x, p[j].y) { (p[i], p[j], d[i], d[j]) } else { (p[j], p[i], d[j], d[i]) };
            let (mut lo, mut hi, mut dl, mut dh) = (0.0f32, 1.0f32, da, db);
            let mut t = 0.5;
            for _ in 0..4 {
                t = (lo + (hi - lo) * dl / (dl - dh)).clamp(0.0, 1.0);
                let m = g(a.lerp(b, t));
                if m.abs() < 1e-3 { break; }
                if (m < 0.0) == (dl < 0.0) { lo = t; dl = m } else { hi = t; dh = m }
            }
            let c = a.lerp(b, t.clamp(0.002, 0.998));
            inn.push(c);
            out.push(c);
        }
    }
    (inn, out)
}

/// A painted line, seal or gap laid on a surface: a strip `w` wide along points (u, v) of it, `lift` off it.
#[allow(clippy::too_many_arguments)]
pub fn trace(k: &mut Kb, f: &dyn Fn(f32, f32) -> Vec3, nor: &dyn Fn(f32, f32) -> Vec3, line: &[(f32, f32)], closed: bool, w: f32, lift: f32, m: &Mat) {
    let n = line.len();
    let p: Vec<(Vec3, Vec3)> = line.iter().map(|q| { let n = nor(q.0, q.1); (f(q.0, q.1) + n * lift, n) }).collect();
    let ids: Vec<[u32; 2]> = (0..n).map(|i| {
        let (a, b) = if closed { (p[(i + n - 1) % n].0, p[(i + 1) % n].0) } else { (p[i.saturating_sub(1)].0, p[(i + 1).min(n - 1)].0) };
        let s = p[i].1.cross(b - a).normalize_or(Vec3::Y) * w * 0.5;
        [-s, s].map(|s| { let q = p[i].0 + s; k.m.vert_ex(q, p[i].1, m.col, 0.0, side_uv(0.0, 0.0, q), m.id, 1.0, m.layer >> 8, m.layer) })
    }).collect();
    for i in 0..if closed { n } else { n - 1 } {
        let (a, b) = (ids[i], ids[(i + 1) % n]);
        // (the side vector is up x along, so this order faces out)
        k.m.quad(a[0], b[0], b[1], a[1]);
    }
}

// ------------------------------------------------------------------ bodies

/// A long body along z: rows of distance from the front, half width, crown and keel height, and how boxy the section is
/// (1 an ellipse, 0.7 nearly a box). In between is smooth; a first row of no width makes a round nose.
pub struct Body {
    /// z of the front
    pub z0: f32,
    rows: [Vec<(f32, f32)>; 4],
    pub len: f32,
}

impl Body {
    pub fn new(z0: f32, rows: &[[f32; 5]]) -> Body {
        let col = |c: usize| rows.iter().map(|r| (r[0].max(0.0).sqrt(), r[c])).collect::<Vec<_>>();
        Body { z0, rows: [col(1), col(2), col(3), col(4)], len: rows[rows.len() - 1][0] }
    }
    /// Half width, crown, keel and boxiness at a distance from the front.
    pub fn at(&self, d: f32) -> [f32; 4] {
        let s = d.max(0.0).sqrt();
        [0, 1, 2, 3].map(|i| curve(&self.rows[i], s))
    }
    /// The point `d` from the front at angle `a` from the keel, round by the right side (+x).
    pub fn p(&self, d: f32, a: f32) -> Vec3 {
        let [w, c, b, e] = self.at(d);
        v(w * spow(a.sin(), e), (c + b) * 0.5 - (c - b) * 0.5 * spow(a.cos(), e), self.z0 + d)
    }
    /// The angle of height `y` on the right side.
    pub fn angle(&self, d: f32, y: f32) -> f32 {
        let [_, c, b, e] = self.at(d);
        spow((((c + b) * 0.5 - y) / ((c - b) * 0.5).max(1e-4)).clamp(-1.0, 1.0), 1.0 / e).acos()
    }
    pub fn mid(&self, d: f32) -> f32 {
        let [_, c, b, _] = self.at(d);
        (c + b) * 0.5
    }
    pub fn n(&self, d: f32, a: f32) -> Vec3 {
        let e = (self.len * 5e-4).min(d * 0.3).max(1e-4);
        let dd = self.p((d + e).min(self.len), a) - self.p(d - e, a);
        let da = self.p(d, a + 2e-3) - self.p(d, a - 2e-3);
        let n = da.cross(dd).normalize_or_zero();
        let o = v(a.sin(), -a.cos(), 0.0);
        if n == Vec3::ZERO { -Vec3::Z } else if n.dot(o) < -0.2 { -n } else { n }
    }
    /// Draw it: `ds` distances from the front, `n` faces round.
    pub fn draw(&self, k: &mut Kb, ds: &[f32], n: usize, m: Mat, areas: &[Area], tone: Option<&dyn Fn(Vec3, Vec3) -> Vec3>) {
        let f = |a: f32, d: f32| self.p(d, a);
        let out = |_: f32, d: f32, p: Vec3| { v(p.x, p.y - self.mid(d), if d < self.len * 0.01 { -0.05 } else { 0.0 }) };
        Skin { f: &f, out: &out, m, areas, tone, uv: &side_uv }.draw(k, &steps(0.0, TAU, n), ds);
    }
    /// Close it at the back.
    pub fn cap(&self, k: &mut Kb, n: usize, m: &Mat) {
        let c = v(0.0, self.mid(self.len), self.z0 + self.len);
        for i in 0..n {
            let q = |i: usize| self.p(self.len, i as f32 / n as f32 * TAU);
            let (a, b) = (q(i), q(i + 1));
            k.tri_uv([c, a, b], [[10.0, 10.0], [a.x + 10.0, a.y + 10.0], [b.x + 10.0, b.y + 10.0]], Vec3::Z, m);
        }
    }
    /// A line round it at distance `d`.
    pub fn hoop(&self, k: &mut Kb, d: f32, n: usize, w: f32, lift: f32, m: &Mat) {
        let l: Vec<(f32, f32)> = (0..n).map(|i| (i as f32 / n as f32 * TAU, d)).collect();
        trace(k, &|a, d| self.p(d, a), &|a, d| self.n(d, a), &l, true, w, lift, m);
    }
    /// The outline of a door or hatch on side `x`: middle (distance, height), half sizes, corner radius.
    #[allow(clippy::too_many_arguments)]
    pub fn door(&self, k: &mut Kb, x: f32, c: [f32; 2], h: [f32; 2], r: f32, w: f32, m: &Mat) {
        let mut l = vec![];
        for (cx, cy, a0) in [(1.0, 1.0, 0.0), (-1.0, 1.0, 0.5), (-1.0, -1.0, 1.0), (1.0, -1.0, 1.5f32)] {
            for i in 0..4 {
                let a = (a0 + i as f32 / 6.0) * PI;
                l.push((c[0] + cx * (h[0] - r) + a.cos() * r, c[1] + cy * (h[1] - r) + a.sin() * r));
            }
            // (tall sides follow the curve)
            if cx * cy > 0.0 { continue; }
            let from = l[l.len() - 1];
            for i in 1..5 { l.push((from.0, from.1 - cy * -1.0 * -(h[1] - r) * 2.0 * i as f32 / 5.0)); }
        }
        let l: Vec<(f32, f32)> = l.iter().map(|(d, y)| (*d, self.angle(*d, *y))).collect();
        trace(k, &|d, a| self.p(d, a) * v(x, 1.0, 1.0), &|d, a| self.n(d, a) * v(x, 1.0, 1.0), &l, true, w, 0.006, m);
    }
    /// A small rounded window or plate on side `x`: middle (distance, height), half sizes. Six faces.
    #[allow(clippy::too_many_arguments)]
    pub fn window(&self, k: &mut Kb, x: f32, c: [f32; 2], h: [f32; 2], lift: f32, m: &Mat) {
        let a = self.angle(c[0], c[1]);
        let mir = v(x, 1.0, 1.0);
        let n = self.n(c[0], a);
        let along = (Vec3::Z - n * n.z).normalize();
        let up = along.cross(n).normalize();
        let up = if up.y < 0.0 { -up } else { up };
        disc(k, (self.p(c[0], a) + n * lift) * mir, along * mir * h[0], up * mir * h[1], n * mir, 8, 0.62, m);
    }
    /// Words painted on side `x`, bent to the skin. Middle (distance, height above the ground), letter height.
    #[allow(clippy::too_many_arguments)]
    pub fn words(&self, k: &mut Kb, x: f32, c: [f32; 2], text: &str, face: Face, h: f32, wide: f32, m: &Mat) {
        let [_, c0, b0, _] = self.at(c[0]);
        let r = ((c0 - b0) * 0.5).max(0.1);
        let mir = v(x, 1.0, 1.0);
        letters(k, text, face, h, wide, m, &|p| {
            // the reader on the left (-x) sees the nose on the left
            let d = c[0] - p.x * x;
            let a = self.angle(d, c[1]) + p.y / r;
            let n = self.n(d, a);
            // (small bodies have coarser faces for their curve)
            ((self.p(d, a) + n * if r < 0.8 { 0.024 } else { 0.007 }) * mir, n * mir)
        });
    }
}

/// Letters laid on a curved surface: `lay` puts a point of the line (metres along and up from its middle) in place.
#[allow(clippy::too_many_arguments)]
pub fn letters(k: &mut Kb, text: &str, face: Face, h: f32, wide: f32, m: &Mat, lay: &dyn Fn(Vec2) -> (Vec3, Vec3)) {
    let mut t = Kb::default();
    lettering::write(&mut t, Vec3::ZERO, Vec3::X, Vec3::Y, &Text::new(text, face, h).fit(wide), m);
    // cut into level bands, so that long faces do not sink into the curve
    let band = 0.22f32;
    for q in t.m.indices.chunks_exact(3) {
        let q = [0, 1, 2].map(|j| { let p = t.m.vertices[q[j] as usize].pos; Vec2::new(p[0], p[1]) });
        let (lo, hi) = (q.iter().map(|p| p.y).fold(f32::MAX, f32::min), q.iter().map(|p| p.y).fold(f32::MIN, f32::max));
        for b in (lo / band).floor() as i32..=(hi / band).floor() as i32 {
            let mut g = q.to_vec();
            for (y, s) in [(b as f32 * band, 1.0f32), ((b + 1) as f32 * band, -1.0)] {
                let mut o = vec![];
                for i in 0..g.len() {
                    let (p, n) = (g[i], g[(i + 1) % g.len()]);
                    let (dp, dn) = ((p.y - y) * s, (n.y - y) * s);
                    if dp >= 0.0 { o.push(p); }
                    if dp * dn < 0.0 { o.push(p.lerp(n, dp / (dp - dn))); }
                }
                g = o;
                if g.len() < 3 { break; }
            }
            if g.len() < 3 { continue; }
            let base = k.m.vertices.len() as u32;
            for p in &g {
                let (at, n) = lay(*p);
                k.m.vert_ex(at, n, m.col, 0.0, [p.x + 50.0, 10.0 + p.y], m.id, 1.0, m.layer >> 8, m.layer);
            }
            for i in 1..g.len() as u32 - 1 {
                k.m.tri(base, base + i, base + i + 1);
            }
        }
    }
}

/// A flat rounded shape: a polygon of `n` corners; `sq` 1 is an ellipse, lower is squarer.
#[allow(clippy::too_many_arguments)]
pub fn disc(k: &mut Kb, c: Vec3, a: Vec3, b: Vec3, n: Vec3, corners: usize, sq: f32, m: &Mat) {
    let base = k.m.vertices.len() as u32;
    let flip = a.cross(b).dot(n) < 0.0;
    for i in 0..corners {
        let t = (i as f32 + 0.5) / corners as f32 * TAU;
        let p = c + a * spow(t.cos(), sq) + b * spow(t.sin(), sq);
        k.m.vert_ex(p, n, m.col, 0.0, side_uv(0.0, 0.0, p), m.id, 1.0, m.layer >> 8, m.layer);
    }
    for i in 1..corners as u32 - 1 {
        if flip { k.m.tri(base, base + i + 1, base + i) } else { k.m.tri(base, base + i, base + i + 1) }
    }
}

// ------------------------------------------------------------------ wings

/// One rib of a wing: its leading edge, chord, thickness as a share of the chord, and the way its top faces.
#[derive(Clone, Copy)]
pub struct Rib {
    pub le: Vec3,
    pub chord: f32,
    pub thick: f32,
    pub up: Vec3,
}

pub fn rib(le: Vec3, chord: f32, thick: f32, up: Vec3) -> Rib {
    Rib { le, chord, thick, up }
}

pub struct Foil {
    pub ribs: Vec<Rib>,
    pub camber: f32,
    /// faces from the leading to the trailing edge, over and under each
    pub fine: usize,
}

impl Foil {
    /// Ribs as they are, open at the end: for parts that run into something.
    pub fn open(ribs: &[Rib]) -> Foil {
        Foil { ribs: ribs.to_vec(), camber: 0.0, fine: 5 }
    }
    /// Ribs from root to tip; the tip is rounded off.
    pub fn new(ribs: &[Rib], camber: f32) -> Foil {
        let mut ribs = ribs.to_vec();
        let n = ribs.len();
        let t = ribs[n - 1];
        let way = (t.le - ribs[n - 2].le - Vec3::Z * (t.le.z - ribs[n - 2].le.z)).normalize_or(Vec3::X);
        let r = t.chord * 0.22;
        for q in [0.45f32, 0.8, 0.97] {
            let s = (1.0 - q * q).sqrt();
            ribs.push(Rib { le: t.le + way * r * q * 0.55 + Vec3::Z * t.chord * (1.0 - s) * 0.45, chord: t.chord * (0.25 + 0.75 * s), thick: t.thick * s.max(0.15), up: t.up });
        }
        Foil { ribs, camber, fine: 7 }
    }
    pub fn fine(mut self, n: usize) -> Foil {
        self.fine = n;
        self
    }
    /// The rib at `u` (0 the root, 1 the second rib...).
    pub fn at(&self, u: f32) -> Rib {
        let i = (u.max(0.0) as usize).min(self.ribs.len() - 2);
        let t = (u - i as f32).clamp(0.0, 1.0);
        let (a, b) = (self.ribs[i], self.ribs[i + 1]);
        Rib { le: a.le.lerp(b.le, t), chord: a.chord + (b.chord - a.chord) * t, thick: a.thick + (b.thick - a.thick) * t, up: a.up.lerp(b.up, t).normalize() }
    }
    /// `v` runs from the trailing edge under (-1) by the leading edge (0) to the trailing edge over (1); chord share v^2.
    pub fn p(&self, u: f32, w: f32) -> Vec3 {
        let r = self.at(u);
        let s = w.abs().min(1.0);
        let x = s * s;
        let t = 5.0 * r.thick * (0.2969 * s - 0.126 * x - 0.3516 * x * x + 0.2843 * x * x * x - 0.1036 * x * x * x * x);
        let c = self.camber * 4.0 * x * (1.0 - x) * (1.0 - 0.3 * x);
        r.le + Vec3::Z * x * r.chord + r.up * r.chord * (c + if w >= 0.0 { t } else { -t })
    }
    pub fn n(&self, u: f32, w: f32) -> Vec3 {
        let top = self.at(u).up;
        let max = (self.ribs.len() - 1) as f32;
        normal(&|u, w| self.p(u, w), &|_, w, _| top * if w >= 0.0 { 1.0 } else { -1.0 } - Vec3::Z * 2.0 * (1.0 - w.abs()).powi(3), &[0.0, max], &[-1.0, 1.0], u, w)
    }
    pub fn draw(&self, k: &mut Kb, m: Mat, areas: &[Area], uv: &dyn Fn(f32, f32, Vec3) -> [f32; 2]) {
        let n = self.fine;
        let us: Vec<f32> = (0..self.ribs.len()).map(|i| i as f32).collect();
        let last = (self.ribs.len() - 1) as f32;
        let f = |u: f32, w: f32| self.p(u, w);
        for s in [1.0f32, -1.0] {
            // the side that faces up, then the one that faces down: the trailing edge stays sharp
            let vs: Vec<f32> = steps(0.0, s, n);
            let top = |u: f32, w: f32, _: Vec3| self.at(u).up * s - Vec3::Z * 2.0 * (1.0 - w.abs()).powi(3);
            Skin { f: &f, out: &top, m, areas, tone: None, uv }.draw(k, &us, &vs);
        }
        // the end, which is nearly closed
        let e = self.at(last);
        let c = e.le + Vec3::Z * e.chord * 0.5;
        let side = e.up.cross(Vec3::Z).normalize_or(Vec3::X);
        let side = if (e.le - self.ribs[0].le).dot(side) < 0.0 { -side } else { side };
        for w in [1.0f32, -1.0] {
            for i in 0..n {
                let (a, b) = (self.p(last, w * i as f32 / n as f32), self.p(last, w * (i + 1) as f32 / n as f32));
                k.tri_uv([c, a, b], [[10.0, 10.0]; 3], side, &m);
            }
        }
    }
    /// A line on it through (u, share of the chord), over (`top`) or under.
    pub fn line(&self, k: &mut Kb, pts: &[(f32, f32)], top: bool, w: f32, m: &Mat) {
        let mut l = vec![];
        for q in pts.windows(2) {
            // (points where the line crosses a rib or an edge between faces, so that it never dips into one)
            let (a, b) = (Vec2::new(q[0].0, q[0].1.sqrt()), Vec2::new(q[1].0, q[1].1.sqrt()));
            let mut ts = vec![0.0f32];
            for (p, d, n) in [(a.x, b.x - a.x, 1.0f32), (a.y, b.y - a.y, self.fine as f32)] {
                if d.abs() < 1e-4 { continue; }
                let (lo, hi) = (p.min(p + d) * n, p.max(p + d) * n);
                ts.extend((lo.ceil() as i32..=hi.floor() as i32).map(|i| (i as f32 / n - p) / d).filter(|t| *t > 0.01 && *t < 0.99));
            }
            ts.sort_by(f32::total_cmp);
            l.extend(ts.iter().map(|t| { let c = a.lerp(b, *t); (c.x, c.y * c.y) }));
        }
        l.push(pts[pts.len() - 1]);
        let s = if top { 1.0 } else { -1.0 };
        let l: Vec<(f32, f32)> = l.iter().map(|(u, x)| (*u, s * x.sqrt())).collect();
        trace(k, &|u, w| self.p(u, w), &|u, w| self.n(u, w), &l, false, w, 0.006, m);
    }
}

// ------------------------------------------------------------------ turned parts, pipes, plates

/// A turned part: rings of (distance along `axis`, radius) from `o`. Going forward along the axis the outside is seen,
/// going back the inside; a step straight out or in is a flat face. Break the profile where an edge is sharp.
pub fn lathe(k: &mut Kb, o: Vec3, axis: Vec3, prof: &[[f32; 2]], n: usize, m: &Mat) {
    let z = axis.normalize();
    let x = if z.y.abs() < 0.9 { Vec3::Y.cross(z).normalize() } else { Vec3::X };
    let y = z.cross(x);
    let np = prof.len();
    let ids: Vec<Vec<u32>> = (0..np).map(|i| {
        let (a, b) = (prof[i.saturating_sub(1)], prof[(i + 1).min(np - 1)]);
        let t = Vec2::new(b[0] - a[0], b[1] - a[1]).normalize_or(Vec2::X);
        (0..=n).map(|j| {
            let q = j as f32 / n as f32 * TAU;
            let r = x * q.cos() + y * q.sin();
            let p = o + z * prof[i][0] + r * prof[i][1];
            k.m.vert_ex(p, r * t.x - z * t.y, m.col, 0.0, [q * prof[i][1].max(0.02), prof[i][0] + 10.0], m.id, 1.0, m.layer >> 8, m.layer)
        }).collect()
    }).collect();
    for i in 0..np - 1 {
        for j in 0..n {
            let (a, b, c, d) = (ids[i][j], ids[i][j + 1], ids[i + 1][j + 1], ids[i + 1][j]);
            if prof[i][1] > 1e-4 { k.m.tri(a, b, c); }
            if prof[i + 1][1] > 1e-4 { k.m.tri(a, c, d); }
        }
    }
}

/// A closed drum between two points.
pub fn drum(k: &mut Kb, a: Vec3, b: Vec3, ra: f32, rb: f32, n: usize, m: &Mat) {
    let l = a.distance(b);
    if l < 1e-4 { return; }
    lathe(k, a, b - a, &[[0.0, ra], [l, rb]], n, m);
    lathe(k, a, b - a, &[[0.0, 0.0], [0.0, ra]], n, m);
    lathe(k, a, b - a, &[[l, rb], [l, 0.0]], n, m);
}

/// A round bar along points, open at the ends.
pub fn pipe(k: &mut Kb, line: &[Vec3], r: f32, n: usize, m: &Mat) {
    spar(k, line, |_| r, n, m);
}

/// A round bar whose radius changes along it (0 to 1).
pub fn spar(k: &mut Kb, line: &[Vec3], r: impl Fn(f32) -> f32, n: usize, m: &Mat) {
    let last = line.len() - 1;
    let d0 = (line[last] - line[0]).normalize_or(Vec3::Y);
    let hint = if d0.y.abs() > 0.8 { Vec3::X } else { Vec3::Y };
    let mut ids: Vec<Vec<u32>> = vec![];
    for (i, p) in line.iter().enumerate() {
        let d = (line[(i + 1).min(last)] - line[i.saturating_sub(1)]).normalize_or(Vec3::Y);
        let a = hint.cross(d).normalize_or(Vec3::Z);
        let b = d.cross(a);
        let q = r(i as f32 / last as f32);
        ids.push((0..=n).map(|j| {
            let t = j as f32 / n as f32 * TAU;
            let o = a * t.cos() + b * t.sin();
            k.m.vert_ex(*p + o * q, o, m.col, 0.0, [t * q, i as f32 + 10.0], m.id, 1.0, m.layer >> 8, m.layer)
        }).collect());
    }
    for w in ids.windows(2) {
        for j in 0..n {
            k.m.quad(w[0][j], w[0][j + 1], w[1][j + 1], w[1][j]);
        }
    }
    // (only thick ones show their ends)
    if n < 6 { return; }
    for (e, q, way) in [(0, r(0.0), line[0] - line[1]), (last, r(1.0), line[last] - line[last - 1])] {
        let d = way.normalize_or(Vec3::Y);
        let a = hint.cross(d).normalize_or(Vec3::Z);
        disc(k, line[e], a * q, d.cross(a) * q, d, n, 1.0, m);
    }
}

/// A rope or wire, hanging a little if `sag` is above zero.
pub fn rope(k: &mut Kb, a: Vec3, b: Vec3, r: f32, sag: f32, m: &Mat) {
    let n = if sag > 0.0 { 6 } else { 1 };
    let l: Vec<Vec3> = (0..=n).map(|i| { let t = i as f32 / n as f32; a.lerp(b, t) - Vec3::Y * sag * 4.0 * t * (1.0 - t) }).collect();
    pipe(k, &l, r, 3, m);
}

/// Walls round an outline (x, z), from `y0` to `y1`, and a top. `ease` shades neighbouring faces that meet at less than
/// about 40 degrees as one curve. The top outline is moved by `lean` in z.
#[allow(clippy::too_many_arguments)]
pub fn walls(k: &mut Kb, o: &[Vec2], y0: f32, y1: f32, lean: f32, m: &Mat, top: Option<&Mat>) {
    let n = o.len();
    let area: f32 = (0..n).map(|i| o[i].perp_dot(o[(i + 1) % n])).sum();
    let s = if area > 0.0 { 1.0 } else { -1.0 };
    let nor = |i: usize| { let e = o[(i + 1) % n] - o[i]; Vec2::new(e.y, -e.x).normalize_or_zero() * s };
    let mut run = 0.0;
    for i in 0..n {
        let j = (i + 1) % n;
        let f = nor(i);
        let soft = |g: Vec2| if f.dot(g) > 0.77 { (f + g).normalize() } else { f };
        let (a, b) = (soft(nor((i + n - 1) % n)), soft(nor(j)));
        let l = o[i].distance(o[j]);
        if l < 1e-4 { continue; }
        let rise = lean / (y1 - y0).max(0.01);
        let up = |g: Vec2| v(g.x, -g.y * rise, g.y);
        let base = k.m.vertices.len() as u32;
        for (p, g, y, dz, u) in [(o[i], a, y0, 0.0, run), (o[j], b, y0, 0.0, run + l), (o[j], b, y1, lean, run + l), (o[i], a, y1, lean, run)] {
            k.m.vert_ex(v(p.x, y, p.y + dz), up(g), m.col, 0.0, [u, y + 10.0], m.id, 1.0, m.layer >> 8, m.layer);
        }
        if s < 0.0 { k.m.quad(base, base + 1, base + 2, base + 3) } else { k.m.quad(base, base + 3, base + 2, base + 1) }
        run += l;
    }
    if let Some(t) = top {
        lid(k, &o.iter().map(|p| v(p.x, y1, p.y + lean)).collect::<Vec<_>>(), true, t);
    }
}

/// A level plate over an outline every corner of which can be seen from its middle.
pub fn lid(k: &mut Kb, o: &[Vec3], up: bool, m: &Mat) {
    let c = o.iter().sum::<Vec3>() / o.len() as f32;
    let n = if up { Vec3::Y } else { -Vec3::Y };
    for i in 0..o.len() {
        let (a, b) = (o[i], o[(i + 1) % o.len()]);
        k.tri_uv([c, a, b], [[c.x + 100.0, c.z + 200.0], [a.x + 100.0, a.z + 200.0], [b.x + 100.0, b.z + 200.0]], n, m);
    }
}

/// A box outline (x, z) with rounded corners: radius at the front (-z) and at the back.
pub fn plan(c: Vec2, h: Vec2, front: f32, back: f32, n: usize) -> Vec<Vec2> {
    let mut o = vec![];
    for (sx, sz, r, a0) in [(1.0f32, -1.0f32, front, -0.5f32), (1.0, 1.0, back, 0.0), (-1.0, 1.0, back, 0.5), (-1.0, -1.0, front, 1.0)] {
        let r = r.min(h.x).min(h.y);
        if r < 0.02 { o.push(c + h * Vec2::new(sx, sz)); continue; }
        for i in 0..=n {
            let a = (a0 + 0.5 * i as f32 / n as f32) * PI;
            o.push(c + Vec2::new(sx * (h.x - r) + a.cos() * r, sz * (h.y - r) + a.sin() * r));
        }
    }
    o.dedup_by(|a, b| a.distance(*b) < 1e-3);
    if o[0].distance(o[o.len() - 1]) < 1e-3 { o.pop(); }
    o
}

/// A flat plate seen from one side: middle, half width and half height as vectors, facing `a x b`.
pub fn plate(k: &mut Kb, c: Vec3, a: Vec3, b: Vec3, m: &Mat) {
    let (w, h) = (a.length() * 2.0, b.length() * 2.0);
    k.quad_uv([c - a - b, c + a - b, c + a + b, c - a + b], [[0.0, 10.0], [w, 10.0], [w, 10.0 + h], [0.0, 10.0 + h]], a.cross(b).normalize_or(Vec3::Y), m, [1.0; 4]);
}

/// An open rail on stanchions, light enough to run round a whole ship.
pub fn guard(k: &mut Kb, pts: &[Vec3], step: f32, m: &Mat) {
    for w in pts.windows(2) {
        let l = w[0].distance(w[1]);
        if l < 0.05 { continue; }
        let n = (l / step).ceil().max(1.0) as usize;
        for i in 0..n {
            let p = w[0].lerp(w[1], i as f32 / n as f32);
            pipe(k, &[p, p + Vec3::Y * 1.05], 0.025, 3, m);
        }
        for h in [0.4, 0.72, 1.05] {
            pipe(k, &[w[0] + Vec3::Y * h, w[1] + Vec3::Y * h], if h > 1.0 { 0.028 } else { 0.016 }, 3, m);
        }
    }
    let e = pts[pts.len() - 1];
    pipe(k, &[e, e + Vec3::Y * 1.05], 0.025, 3, m);
}

/// A pneumatic tyre on its rim, the axle along x; `out` is the side its hub shows most.
pub fn tyre(k: &mut Kb, c: Vec3, r: f32, w: f32, n: usize) {
    let h = w * 0.5;
    let rim = r * 0.56;
    lathe(k, c, Vec3::X, &[[-h * 0.8, rim], [-h, r * 0.72], [-h * 0.96, r * 0.88], [-h * 0.7, r * 0.975], [0.0, r], [h * 0.7, r * 0.975], [h * 0.96, r * 0.88], [h, r * 0.72], [h * 0.8, rim]], n, &rubber());
    for s in [-1.0f32, 1.0] {
        let m = alloy([0.62, 0.63, 0.64]);
        lathe(k, c, Vec3::X * s, &[[h * 0.8, rim], [h * 0.5, rim * 0.88], [h * 0.42, rim * 0.5], [h * 0.62, rim * 0.36], [h * 0.64, 0.0]], n, &m);
    }
}
