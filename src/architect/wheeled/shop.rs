//! The wheelwright's shop: the parts wheeled things are put together from. Metres in the frame of the built-in cars
//! (src/vehicle/procedural: +x left, +y back, +z up, the ground at 0), whose tools and materials are used here.

use crate::vehicle::procedural::coach::mix;
use crate::vehicle::procedural::piece::*;
use crate::vehicle::procedural::rims::turned;
use crate::vehicle::procedural::sheet::grid;
use glam::{DMat3, DVec3};
use std::f64::consts::TAU;

pub(super) use crate::vehicle::procedural::piece::Mat;

pub(super) fn d(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

/// sRGB colour as the materials want it.
pub(super) fn lin(c: [f32; 3]) -> [f32; 3] {
    super::super::kit::srgb(c).to_array()
}
/// A plain surface, rough 0.2 (glazed) to 1 (cloth); colour in sRGB.
pub(super) fn plain(c: [f32; 3], rough: f32) -> Mat {
    let c = lin(c);
    Mat { col: [c[0], c[1], c[2], 0.0], id: 59, layer: (rough * 255.0) as u32 }
}
/// Bare metal.
pub(super) fn bright(c: [f32; 3], rough: f32) -> Mat {
    Mat { id: 61, ..plain(c, rough) }
}
pub(super) fn wood(c: [f32; 3]) -> Mat {
    Mat { id: super::super::kit::M_WOOD, layer: 0, ..plain(c, 0.0) }
}
/// Any finish of the cars in another colour (sRGB).
pub(super) fn dyed(m: Mat, c: [f32; 3]) -> Mat {
    let c = lin(c);
    Mat { col: [c[0], c[1], c[2], 0.0], ..m }
}
/// Gloss coach paint in any colour (sRGB).
pub(super) fn enamel(c: [f32; 3]) -> Mat {
    Mat { layer: finish::BAND, ..dyed(PLASTIC, c) }
}
/// Black iron, forged and painted.
pub(super) fn iron() -> Mat {
    plain([0.13, 0.125, 0.12], 0.52)
}
/// Chassis paint.
pub(super) fn frame() -> Mat {
    dyed(PLASTIC, [0.15, 0.15, 0.155])
}
/// The dark mesh behind a grille's bars.
pub(super) fn grille_(c: [f32; 3]) -> Mat {
    Mat { layer: finish::GRILLE, ..dyed(PLASTIC, c) }
}
pub(super) fn rubber() -> Mat {
    dyed(SEAL, [0.11, 0.11, 0.11])
}
pub(super) fn zinc() -> Mat {
    bright([0.62, 0.64, 0.65], 0.48)
}
pub(super) fn aluminium() -> Mat {
    bright([0.78, 0.79, 0.8], 0.36)
}
pub(super) fn brass() -> Mat {
    bright([0.78, 0.58, 0.25], 0.28)
}
pub(super) fn headglass() -> Mat {
    lens([0.62, 0.64, 0.63])
}

/// A piece on the bench.
pub(super) struct Shop {
    pub p: Piece,
    seed: u64,
}

impl Shop {
    pub fn new(seed: u64) -> Shop {
        Shop { p: Piece::default(), seed: seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1 }
    }
    /// 0..1, the next of its row.
    pub fn rnd(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 24 & 0xffff) as f64 / 65535.0
    }
    pub fn pick(&mut self, n: usize) -> usize {
        ((self.rnd() * n as f64) as usize).min(n - 1)
    }
    /// The same on both sides.
    pub fn both(&mut self, f: impl FnOnce(&mut Shop)) {
        let mut s = Shop { p: Piece::default(), seed: self.seed };
        f(&mut s);
        self.seed = s.seed;
        self.p.add(&s.p);
        self.p.add(&s.p.mirrored("", |m| m));
    }

    // -------------------------------------------------------------- straight things

    /// A block: centre, axes, full size, with its edges taken off by `b` (0: sharp). The grain runs along its longest side.
    pub fn block(&mut self, c: DVec3, ax: [DVec3; 3], size: DVec3, b: f64, m: Mat) {
        let h = size * 0.5;
        // (an edge under half a centimetre is not worth its triangles)
        let b = if b < 0.0055 || h.min_element() < 0.012 { 0.0 } else { b.min(h.min_element() * 0.9) };
        let mid = size.x + size.y + size.z - size.max_element() - size.min_element();
        if b > 0.0 && size.max_element() > mid * 3.0 {
            return self.batten(c, ax, h, b, m);
        }
        let long = if size.x >= size.y && size.x >= size.z { 0 } else if size.y >= size.z { 1 } else { 2 };
        let off = [self.rnd() * 9.0, self.rnd() * 3.0];
        let grain = m.id < 59;
        let mut ids = [[[0u32; 4]; 2]; 3];
        for f in 0..3 {
            let (g, k) = ((f + 1) % 3, (f + 2) % 3);
            for (si, s) in [-1.0, 1.0].into_iter().enumerate() {
                for i in 0..4 {
                    let (a, e) = ([-1.0, 1.0][i & 1], [-1.0, 1.0][i >> 1]);
                    let mut q = DVec3::ZERO;
                    q[f] = s * h[f];
                    q[g] = a * (h[g] - b);
                    q[k] = e * (h[k] - b);
                    let p = c + ax[0] * q.x + ax[1] * q.y + ax[2] * q.z;
                    let n = ax[f] * s;
                    ids[f][si][i] = if grain {
                        let o = if long == f { q[k] } else { q[3 - f - long] };
                        self.p.vert_uv(p, n, m, [(q[long] + off[0]) as f32, (o + off[1] + 2.0 + f as f64 * 0.31) as f32])
                    } else {
                        self.p.vert(p, n, m)
                    };
                }
                let i = ids[f][si];
                self.p.quad([i[0], i[1], i[3], i[2]]);
            }
        }
        if b <= 0.0 {
            return;
        }
        // (the rounded edges share the faces' corners, so light rolls over them)
        for f in 0..3 {
            let g = (f + 1) % 3;
            for s in 0..2 {
                for t in 0..2 {
                    // faces f(s) and g(t) meet along k
                    let a = |e: usize| ids[f][s][t | (e << 1)];
                    let o = |e: usize| ids[g][t][e | (s << 1)];
                    self.p.quad([a(0), a(1), o(1), o(0)]);
                }
            }
        }
        for x in 0..2 {
            for y in 0..2 {
                for z in 0..2 {
                    self.p.face(ids[0][x][y | (z << 1)], ids[1][y][z | (x << 1)], ids[2][z][x | (y << 1)]);
                }
            }
        }
    }
    /// A long block: only its long edges are taken off.
    fn batten(&mut self, c: DVec3, ax: [DVec3; 3], h: DVec3, b: f64, m: Mat) {
        let l = if h.x >= h.y && h.x >= h.z { 0 } else if h.y >= h.z { 1 } else { 2 };
        let (g, k) = ((l + 1) % 3, (l + 2) % 3);
        let off = [self.rnd() * 9.0, self.rnd() * 3.0];
        let (hg, hk) = (h[g], h[k]);
        let ring = [(-1.0, -1.0, true), (1.0, -1.0, true), (1.0, -1.0, false), (1.0, 1.0, false), (1.0, 1.0, true), (-1.0, 1.0, true), (-1.0, 1.0, false), (-1.0, -1.0, false)];
        // (first the corner on the face along g, then the one on the face along k)
        let pt = |q: &(f64, f64, bool)| if q.2 { (q.0 * (hg - b), q.1 * hk, 0.0, q.1) } else { (q.0 * hg, q.1 * (hk - b), q.0, 0.0) };
        let mut ends = [[0u32; 8]; 2];
        for (e, s) in [-1.0, 1.0].into_iter().enumerate() {
            for (i, q) in ring.iter().enumerate() {
                let q = pt(q);
                let p = c + ax[g] * q.0 + ax[k] * q.1 + ax[l] * h[l] * s;
                let n = ax[g] * q.2 + ax[k] * q.3;
                let uv = [(s * h[l] + off[0]) as f32, (off[1] + 2.0 + if q.2 == 0.0 { q.0 } else { q.1 + 1.0 }) as f32];
                ends[e][i] = if m.id < 59 { self.p.vert_uv(p, n, m, uv) } else { self.p.vert(p, n, m) };
            }
        }
        for i in 0..8 {
            let j = (i + 1) % 8;
            self.p.quad([ends[0][i], ends[0][j], ends[1][j], ends[1][i]]);
        }
        for s in [-1.0, 1.0] {
            let e: Vec<u32> = ring.iter().map(|q| { let q = pt(q); self.p.vert(c + ax[g] * q.0 + ax[k] * q.1 + ax[l] * h[l] * s, ax[l] * s, m) }).collect();
            for i in 1..7 {
                self.p.face(e[0], e[i], e[i + 1]);
            }
        }
    }
    /// Straight up and down: centre, full size.
    pub fn bx(&mut self, c: DVec3, size: DVec3, b: f64, m: Mat) {
        self.block(c, [DVec3::X, DVec3::Y, DVec3::Z], size, b, m);
    }
    /// A bar from `a` to `b`, `w` wide across `up`, `t` thick along it.
    #[allow(clippy::too_many_arguments)]
    pub fn beam(&mut self, a: DVec3, b: DVec3, up: DVec3, w: f64, t: f64, bev: f64, m: Mat) {
        let l = (b - a).length();
        let x = (b - a) / l.max(1e-6);
        let y = up.cross(x).normalize_or(x.any_orthonormal_vector());
        self.block((a + b) * 0.5, [x, y, x.cross(y)], d(l, w, t), bev, m);
    }
    /// A round bar along a line, closed at its ends.
    pub fn rod(&mut self, line: &[DVec3], r: f64, n: usize, m: Mat) {
        self.p.bar(line, r, n, m);
        let k = line.len();
        for (c, o) in [(line[0], line[0] - line[1]), (line[k - 1], line[k - 1] - line[k - 2])] {
            self.disc(c, o.normalize_or(DVec3::Z), r, n, m);
        }
    }
    /// A flat round plate facing `out`.
    pub fn disc(&mut self, c: DVec3, out: DVec3, r: f64, n: usize, m: Mat) {
        let a = out.any_orthonormal_vector();
        let b = out.cross(a);
        let e: Vec<u32> = (0..n).map(|i| TAU * i as f64 / n as f64).map(|t| self.p.vert(c + (a * t.cos() + b * t.sin()) * r, out, m)).collect();
        for i in 1..n - 1 {
            self.p.face(e[0], e[i], e[i + 1]);
        }
    }
    /// A rivet or bolt head: a low button.
    pub fn stud(&mut self, c: DVec3, out: DVec3, r: f64, m: Mat) {
        let a = out.any_orthonormal_vector();
        let b = out.cross(a);
        let o = self.p.vert(c + out * r * 0.55, out, m);
        let e: Vec<u32> = (0..5).map(|i| TAU * i as f64 / 5.0).map(|t| a * t.cos() + b * t.sin()).map(|q| self.p.vert(c + q * r, (q + out * 0.35).normalize(), m)).collect();
        for i in 0..5 {
            self.p.face(o, e[i], e[(i + 1) % 5]);
        }
    }
    pub fn studs(&mut self, a: DVec3, b: DVec3, n: usize, out: DVec3, r: f64, m: Mat) {
        for i in 0..n {
            self.stud(a.lerp(b, if n > 1 { i as f64 / (n - 1) as f64 } else { 0.5 }), out, r, m);
        }
    }

    // -------------------------------------------------------------- bent things

    /// A skin through rows of points (all as long as the first). `closed`: each row runs round. Edges sharper than 40 degrees stay sharp. The
    /// outside is the side away from the rows' middles, or the way `out` points.
    pub fn skin(&mut self, rows: &[Vec<DVec3>], closed: bool, out: Option<DVec3>, m: Mat) {
        let (nr, nc) = (rows.len(), rows[0].len());
        let cells = if closed { nc } else { nc - 1 };
        let at = |j: usize, i: usize| rows[j][i % nc];
        let mid: Vec<DVec3> = rows.iter().map(|r| r.iter().sum::<DVec3>() / nc as f64).collect();
        let mut ns = vec![DVec3::ZERO; (nr - 1) * cells];
        let mut side = 0.0;
        for j in 0..nr - 1 {
            for i in 0..cells {
                let n = (at(j + 1, i + 1) - at(j, i)).cross(at(j + 1, i) - at(j, i + 1));
                side += match out {
                    Some(o) => n.dot(o),
                    None => n.dot(at(j, i) + at(j + 1, i + 1) - mid[j] - mid[j + 1]),
                };
                ns[j * cells + i] = n;
            }
        }
        let flip = if side < 0.0 { -1.0 } else { 1.0 };
        let mut along = 0.0;
        for j in 0..nr - 1 {
            let step = mid[j].distance(mid[j + 1]);
            let mut round = 0.0;
            for i in 0..cells {
                let own = ns[j * cells + i];
                let wide = at(j, i).distance(at(j, i + 1));
                let un = own.normalize_or_zero();
                let corner = |dj: usize, di: usize| {
                    let mut n = DVec3::ZERO;
                    for (a, b) in [(0i64, 0i64), (1, 0), (0, 1), (1, 1)] {
                        let jj = j as i64 + if dj == 1 { a } else { -a };
                        let ii = i as i64 + if di == 1 { b } else { -b };
                        if jj < 0 || jj >= nr as i64 - 1 || (!closed && (ii < 0 || ii >= cells as i64)) {
                            continue;
                        }
                        let q = ns[jj as usize * cells + ii.rem_euclid(cells as i64) as usize];
                        if q.normalize_or_zero().dot(un) > 0.76 {
                            n += q;
                        }
                    }
                    n.normalize_or(un) * flip
                };
                let grain = m.id < 59;
                let v: Vec<u32> = [(0, 0), (0, 1), (1, 1), (1, 0)]
                    .into_iter()
                    .map(|(dj, di)| {
                        let p = at(j + dj, i + di);
                        let n = corner(dj, di);
                        if grain { self.p.vert_uv(p, n, m, [(along + step * dj as f64) as f32, (round + wide * di as f64) as f32 + 2.0]) } else { self.p.vert(p, n, m) }
                    })
                    .collect();
                self.p.quad([v[0], v[1], v[2], v[3]]);
                round += wide;
            }
            along += step;
        }
    }
    /// A flat lid on a row of points, facing `out`.
    pub fn lid(&mut self, row: &[DVec3], out: DVec3, m: Mat) {
        if row.len() == 4 {
            let e: Vec<u32> = row.iter().map(|q| self.p.vert(*q, out, m)).collect();
            return self.p.quad([e[0], e[1], e[2], e[3]]);
        }
        let c = row.iter().sum::<DVec3>() / row.len() as f64;
        let o = self.p.vert(c, out, m);
        let e: Vec<u32> = row.iter().map(|q| self.p.vert(*q, out, m)).collect();
        for i in 0..e.len() {
            self.p.face(o, e[i], e[(i + 1) % e.len()]);
        }
    }
    /// A solid between two or more like rings, lids on its ends.
    pub fn solid(&mut self, rows: &[Vec<DVec3>], m: Mat) {
        self.skin(rows, true, None, m);
        let mid = |r: &Vec<DVec3>| r.iter().sum::<DVec3>() / r.len() as f64;
        let k = rows.len();
        for (a, b) in [(0, 1), (k - 1, k - 2)] {
            self.lid(&rows[a], (mid(&rows[a]) - mid(&rows[b])).normalize_or(DVec3::Z), m);
        }
    }
    /// An outline in the (y, z) plane drawn out across the width.
    pub fn across(&mut self, outline: &[(f64, f64)], x0: f64, x1: f64, m: Mat) {
        self.solid(&[x0, x1].map(|x| outline.iter().map(|q| d(x, q.0, q.1)).collect::<Vec<_>>()), m);
    }
    /// An outline in the (x, z) plane drawn out along the length.
    pub fn along(&mut self, outline: &[(f64, f64)], y0: f64, y1: f64, m: Mat) {
        self.solid(&[y0, y1].map(|y| outline.iter().map(|q| d(q.0, y, q.1)).collect::<Vec<_>>()), m);
    }
    /// A flat bar bent along a line, `w` wide along `side`, `t` thick: springs, straps, hoops, guards.
    pub fn strap(&mut self, line: &[DVec3], side: DVec3, w: f64, t: f64, m: Mat) {
        let k = line.len();
        let rows: Vec<Vec<DVec3>> = (0..k)
            .map(|i| {
                let e = (line[(i + 1).min(k - 1)] - line[i.saturating_sub(1)]).normalize_or(DVec3::Y);
                let n = side.cross(e).normalize_or(DVec3::Z) * t * 0.5;
                let s = side * w * 0.5;
                vec![line[i] - s - n, line[i] + s - n, line[i] + s + n, line[i] - s + n]
            })
            .collect();
        self.solid(&rows, m);
    }
    /// Turned on a lathe; `n` faces round.
    pub fn turn(&mut self, c: DVec3, out: DVec3, n: usize, line: &[(f64, f64)], m: Mat, towards: (f64, f64)) {
        turned(&mut self.p, c, out, &grid(0.0, TAU, TAU / n as f64), line, m, towards, &|t, q| [(t * q.0.max(0.05)) as f32, (q.0 + q.1) as f32 + 2.0]);
    }
    /// A drum or barrel from `a` to `b` through (radius, way from a to b 0..1), closed at both ends.
    pub fn drum(&mut self, a: DVec3, b: DVec3, line: &[(f64, f64)], n: usize, m: Mat) {
        let l = a.distance(b);
        let out = (b - a) / l;
        let q: Vec<(f64, f64)> = line.iter().map(|p| (p.0, p.1 * l)).collect();
        self.turn(a, out, n, &q, m, (1.0, 0.0));
        self.disc(a + out * q[0].1, -out, q[0].0, n, m);
        let e = q[q.len() - 1];
        self.disc(a + out * e.1, out, e.0, n, m);
    }
    pub fn lump(&mut self, c: DVec3, h: DVec3, k: f64, n: usize, m: Mat) {
        self.p.lump(c, h, DMat3::IDENTITY, k, n, m, |q| q);
    }

    // -------------------------------------------------------------- wheels

    /// A wooden wheel about `c`: dished towards `out`, `spokes` of them between nave and felloes, an iron tyre.
    pub fn cart_wheel(&mut self, c: DVec3, out: DVec3, r: f64, spokes: usize, tyre: f64, m: Mat) {
        let (fr, fw) = (0.045 + r * 0.055, tyre * 0.96);
        let dish = 0.045 + 0.04 * r;
        let nave = 0.055 + r * 0.11;
        let n = if r > 0.55 { 24 } else { 22 };
        let ir = iron();
        let worn = bright([0.42, 0.40, 0.38], 0.42);
        let (a, b) = (dish - fw * 0.5, dish + fw * 0.5);
        // the tyre: bright where it runs, a hair wider than the wood
        let (ta, tb) = (dish - tyre * 0.5, dish + tyre * 0.5);
        self.turn(c, out, n, &[(r, ta), (r, tb)], worn, (1.0, 0.0));
        self.turn(c, out, n, &[(r, tb), (r - 0.014, tb)], ir, (0.0, 1.0));
        // felloes, their inner edges rounded off
        let (o, i) = (r - 0.013, r - 0.013 - fr);
        self.turn(c, out, n, &[(o, b), (i + 0.014, b), (i, b - 0.012)], m, (-0.3, 1.0));
        self.turn(c, out, n, &[(r, a), (i, a)], m, (0.0, -1.0));
        self.turn(c, out, n, &[(i, a), (i, b - 0.012)], m, (-1.0, 0.0));
        let side = out.cross(DVec3::Z).normalize();
        let dir = |t: f64| DVec3::Z * t.cos() + side * t.sin();
        let start = self.rnd() * TAU;
        // where two felloes meet: a clip of iron under a bolt
        for k in 0..spokes / 2 {
            let t = start + TAU * (k as f64 + 0.25) / (spokes / 2) as f64;
            self.stud(c + dir(t) * (o - fr * 0.5) + out * b, out, 0.012, ir);
        }
        // spokes: thick and square at the nave, shaved thin and round below, a foot in the felloe
        for k in 0..spokes {
            let t = start + TAU * k as f64 / spokes as f64;
            let (e, s) = (dir(t), dir(t + TAU * 0.25));
            let foot = if k % 2 == 0 { 0.008 } else { -0.008 };
            let rows: Vec<Vec<DVec3>> = [(nave * 0.9, 0.034, 0.022), (nave + (i - nave) * 0.28, 0.029, 0.019), (i + 0.004, 0.019, 0.016)]
                .into_iter()
                .map(|(q, w, h)| {
                    let f = ((q - nave) / (i - nave)).clamp(0.0, 1.0);
                    let p = c + e * q + out * (dish * f + foot * (1.0 - f));
                    let k = 0.7 + r * 0.45;
                    (0..4).map(|j| TAU * (j as f64 + 0.5) / 4.0).map(|a| p + out * a.cos() * w * k + s * a.sin() * h * k).collect()
                })
                .collect();
            self.skin(&rows, true, None, m);
        }
        // the nave: turned elm between iron bands, the axle's cap in its mouth
        let l = 0.11 + r * 0.14;
        self.turn(c, out, 10, &[(nave * 0.66, -l), (nave, -l * 0.25), (nave * 1.02, l * 0.2), (nave * 0.82, l * 0.6), (nave * 0.66, l)], m, (1.0, 0.0));
        for (x, q) in [(-l * 0.42, 0.95), (l * 0.42, 0.98)] {
            self.turn(c, out, 10, &[(nave * q, x - 0.018), (nave * q + 0.008, x), (nave * q, x + 0.018)], ir, (1.0, 0.0));
        }
        self.turn(c, out, 10, &[(nave * 0.66, l), (nave * 0.40, l)], ir, (0.0, 1.0));
        self.drum(c + out * (l - 0.02), c + out * (l + 0.035), &[(nave * 0.40, 0.0), (nave * 0.34, 1.0)], 8, ir);
        self.disc(c - out * l, -out, nave * 0.66, 10, ir);
    }
    /// The first wheels: three planks held by battens.
    pub fn plank_wheel(&mut self, c: DVec3, out: DVec3, r: f64, m: Mat) {
        let w = 0.05;
        self.turn(c, out, 26, &[(r - 0.01, -w), (r, -w * 0.6), (r, w * 0.6), (r - 0.01, w)], m, (1.0, 0.0));
        for s in [-1.0, 1.0] {
            // (one face for each plank, so the grain runs straight across)
            let p = c + out * s * w;
            let y = DVec3::Z.cross(out);
            for (a, b) in [(-1.0, -0.36), (-0.35, 0.35), (0.36, 1.0)] {
                let off = self.rnd() as f32 * 5.0;
                let row = |k: f64| {
                    let q = a + (b - a) * k;
                    let h = (1.0 - (q as f64) * q).max(0.0).sqrt() * (r - 0.01);
                    (q * (r - 0.01), h)
                };
                let mut v = vec![];
                for k in 0..=6 {
                    let (q, h) = row(k as f64 / 6.0);
                    for z in [-h, h] {
                        v.push(self.p.vert_uv(p + y * q + DVec3::Z * z, out * s, m, [z as f32 + off, q as f32 + 3.0]));
                    }
                }
                for k in 0..6 {
                    self.p.quad([v[k * 2], v[k * 2 + 2], v[k * 2 + 3], v[k * 2 + 1]]);
                }
            }
        }
        let y = DVec3::Z.cross(out);
        for z in [-0.5, 0.5] {
            self.beam(c + out * (w + 0.014) + y * r * 0.78 + DVec3::Z * z * r, c + out * (w + 0.014) - y * r * 0.78 + DVec3::Z * z * r, out, 0.075, 0.03, 0.008, m);
        }
        self.drum(c - out * 0.13, c + out * 0.13, &[(0.09, 0.0), (0.12, 0.3), (0.12, 0.7), (0.09, 1.0)], 12, m);
        self.drum(c + out * 0.13, c + out * 0.2, &[(0.05, 0.0), (0.045, 1.0)], 8, m);
        self.beam(c + out * 0.165 + DVec3::Z * 0.1, c + out * 0.165 - DVec3::Z * 0.1, out, 0.022, 0.018, 0.004, m);
    }
    /// A lorry's wheel: a tyre with grooves (`fine`), a disc with hand holes, ten nuts. `dish`: how far the disc stands inside the outer
    /// edge as a share of the half width (front wheels bulge: negative).
    #[allow(clippy::too_many_arguments)]
    pub fn truck_wheel(&mut self, c: DVec3, out: DVec3, r: f64, hub: f64, hw: f64, dish: f64, rim: Mat, fine: bool) {
        let n = if fine { 22 } else { 16 };
        self.tyre(c, out, r, hub, hw, n, fine, true);
        let lip = hub - 0.010;
        self.turn(c, out, n, &[(hub, hw * 0.86), (hub - 0.003, hw * 0.93), (lip - 0.004, hw * 0.88)], rim, (0.0, 1.0));
        let face = hw * (1.0 - dish) - 0.02;
        let g = hub * 0.92;
        let back = (face - 0.05).min(hw * 0.6);
        self.turn(c, out, n, &[(lip - 0.004, hw * 0.88), (g, back)], rim, (-1.0, 0.0));
        self.turn(c, out, n, &[(g, back), (g * 0.80, face), (g * 0.50, face)], rim, (0.0, 1.0));
        // hand holes, nuts
        let slope = d(g * 0.20, face - back, 0.0);
        for k in 0..10 {
            let t = TAU * (k as f64 + 0.5) / 10.0;
            let side = out.cross(DVec3::Z);
            let e = DVec3::Z * t.cos() + side * t.sin();
            let q = 0.42;
            let o = (out * slope.x + e * slope.y).normalize();
            self.disc(c + e * g * (1.0 - 0.20 * q) + out * mix(back, face, q) + o * 0.003, o, g * 0.085, 6, GAP);
            self.stud(c + e * g * 0.62 + out * face, out, 0.021, bright([0.5, 0.5, 0.5], 0.4));
        }
        // the hub with its cap
        let h = if dish < 0.3 { 0.075 } else { 0.12 };
        self.turn(c, out, 10, &[(g * 0.52, face), (g * 0.47, face + h * 0.9), (0.001, face + h)], dyed(PLASTIC, [0.2, 0.2, 0.2]), (0.7, 0.7));
        self.disc(c - out * hw * 0.8, -out, hub, 16, UNDER);
    }
    /// The tyre alone.
    #[allow(clippy::too_many_arguments)]
    pub fn tyre(&mut self, c: DVec3, out: DVec3, r: f64, hub: f64, hw: f64, n: usize, fine: bool, seen: bool) {
        let ts = grid(0.0, TAU, TAU / n as f64);
        let mut lathe = |line: &[(f64, f64)], m: Mat, to: (f64, f64)| turned(&mut self.p, c, out, &ts, line, m, to, &|t, q| [(t / TAU) as f32, if m.layer == finish::SIDEWALL { ((q.0 - hub) / (r - hub)) as f32 } else { q.1 as f32 }]);
        let h = r - hub;
        if fine {
            let g = 0.013;
            let mut line = vec![(r - 0.016, -hw * 0.86), (r - 0.002, -hw * 0.7)];
            for x in [-0.36, 0.36] {
                line.extend([(r, hw * (x - 0.05)), (r - g, hw * x), (r, hw * (x + 0.05))]);
            }
            line.extend([(r - 0.002, hw * 0.7), (r - 0.016, hw * 0.86)]);
            lathe(&line, TREAD, (1.0, 0.0));
        } else {
            lathe(&[(r - 0.016, -hw * 0.86), (r, -hw * 0.66), (r, hw * 0.66), (r - 0.016, hw * 0.86)], TREAD, (1.0, 0.0));
        }
        let wall = [(r - 0.016, 0.86), (r - 0.034, 0.965), (r - h * 0.52, 1.02), (hub, 0.86)];
        for s in [-1.0, 1.0] {
            let line: Vec<(f64, f64)> = wall.iter().map(|q| (q.0, q.1 * hw * s)).collect();
            if s > 0.0 && seen { lathe(&line, SIDEWALL, (0.0, s)) } else { lathe(&[line[0], line[3]], SIDEWALL, (0.0, s)) }
        }
    }
    /// Twin wheels on a driven or trailing axle: the outer dished, only the tyre of the inner one seen.
    pub fn twins(&mut self, c: DVec3, out: DVec3, r: f64, hub: f64, hw: f64, rim: Mat, fine: bool) {
        self.truck_wheel(c, out, r, hub, hw, 0.95, rim, fine);
        self.tyre(c - out * (hw * 2.0 + 0.035), out, r, hub, hw, 14, false, false);
        self.disc(c - out * (hw * 3.0), -out, hub, 16, UNDER);
    }

    // -------------------------------------------------------------- fittings

    /// A round lamp in a cup, looking `out`.
    pub fn lamp(&mut self, c: DVec3, out: DVec3, r: f64, rim: Mat) {
        let n = if r > 0.07 { 14 } else { 10 };
        self.turn(c, out, n, &[(r, 0.0), (r * 0.72, -r * 0.45), (0.002, -r * 0.62)], REFLECTOR, (-0.4, 1.0));
        self.turn(c, out, n, &[(r * 1.12, -r * 0.06), (r * 1.04, r * 0.09), (r * 0.94, r * 0.01)], rim, (0.3, 1.0));
        self.turn(c, out, n, &[(r * 0.98, r * 0.01), (r * 0.60, r * 0.17), (0.002, r * 0.23)], COVER, (0.3, 1.0));
        self.lump(c - out * r * 0.3, d(1.0, 1.0, 1.0) * r * 0.14, 1.0, 1, headglass());
    }
    /// A coloured lens on a black foot, on a wall facing `out`; `size` across, up.
    pub fn marker(&mut self, c: DVec3, out: DVec3, size: (f64, f64), col: [f32; 3]) {
        let up = DVec3::Z;
        let a = up.cross(out).normalize_or(DVec3::X);
        self.block(c + out * 0.006, [a, out, up], d(size.0 + 0.016, 0.012, size.1 + 0.016), 0.004, dyed(PLASTIC, [0.1, 0.1, 0.1]));
        self.block(c + out * 0.016, [a, out, up], d(size.0, 0.024, size.1), if size.0 > 0.08 { 0.009 } else { 0.0 }, lens(col));
    }
    /// A number plate facing `out` (level), 0.52 by 0.11 m or squarer.
    pub fn plate(&mut self, c: DVec3, out: DVec3, w: f64, h: f64) {
        let a = DVec3::Z.cross(out);
        self.block(c, [a, out, DVec3::Z], d(w + 0.02, 0.008, h + 0.02), 0.002, rubber());
        let o = c + out * 0.006;
        let i: Vec<u32> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter().map(|(x, z)| self.p.vert_uv(o + a * x * w * 0.5 + DVec3::Z * z * h * 0.5, out, PLATE, [(x * 0.5 + 0.5) as f32, (z * 0.5 + 0.5) as f32])).collect();
        self.p.quad([i[0], i[1], i[2], i[3]]);
    }
    /// A leaf spring along y: `n` leaves under one another, its eyes at `z` over the axle seat.
    pub fn leaf_spring(&mut self, c: DVec3, half: f64, rise: f64, w: f64, n: usize) {
        for k in 0..n {
            let l = half * (1.0 - 0.8 * k as f64 / n as f64);
            let line: Vec<DVec3> = grid(-1.0, 1.0, if k == 0 { 0.34 } else { 0.7 }).into_iter().map(|t| c + d(0.0, t * l, rise * (t * l / half).powi(2) - 0.012 * k as f64)).collect();
            self.strap(&line, DVec3::X, w, 0.0105, iron());
        }
        for s in [-1.0, 1.0] {
            self.rod(&[c + d(-w * 0.7, s * half, rise + 0.012), c + d(w * 0.7, s * half, rise + 0.012)], 0.018, 6, iron());
            self.strap(&[c + d(0.0, s * 0.06 - 0.02, 0.03), c + d(0.0, s * 0.06 + 0.02, 0.03)], DVec3::X, w * 1.25, 0.1, iron());
        }
    }
    /// A helical hose from `a` to `b`, hanging.
    pub fn coil(&mut self, a: DVec3, b: DVec3, m: Mat) {
        let turns = 7.0;
        let x = (b - a).normalize();
        let u = x.cross(DVec3::Z).normalize();
        let w = u.cross(x);
        let line: Vec<DVec3> = grid(0.0, 1.0, 1.0 / (turns * 5.0)).into_iter().map(|t| {
            let e = (t.min(1.0 - t) * 12.0).min(1.0) * 0.035;
            let q = TAU * turns * t;
            a.lerp(b, t) + (u * q.cos() + w * q.sin()) * e - DVec3::Z * 0.16 * 4.0 * t * (1.0 - t)
        }).collect();
        self.p.bar(&line, 0.0068, 3, m);
    }
    /// A mud flap hanging from `c` (the middle of its upper edge), across the wheel.
    pub fn flap(&mut self, c: DVec3, w: f64, h: f64) {
        self.block(c - DVec3::Z * h * 0.5, [DVec3::X, DVec3::Y, DVec3::Z], d(w, 0.012, h), 0.004, rubber());
    }
    /// A guard over a wheel (axle through `c`): from angle `a0` to `a1` (from the front, over the top), `w` wide from its middle at `c.x`.
    #[allow(clippy::too_many_arguments)]
    pub fn guard(&mut self, c: DVec3, r: f64, w: f64, a0: f64, a1: f64, m: Mat) {
        // (rolled over at its outer edge)
        let sec = [(-0.5, 0.0), (0.2, 0.0), (0.42, -0.008), (0.5, -0.045)];
        let n = ((a1 - a0) / 0.29).ceil();
        for (lift, mm, s) in [(0.0, m, 1.0), (-0.006, UNDER, -1.0)] {
            let rows: Vec<Vec<DVec3>> = (0..=n as usize).map(|i| a0 + (a1 - a0) * i as f64 / n).map(|t| sec.iter().map(|q| { let rr = r + q.1 + lift; c + d(q.0 * w, -rr * t.cos(), rr * t.sin()) }).collect()).collect();
            let mid = (a0 + a1) * 0.5;
            self.skin(&rows, false, Some(d(0.0, -mid.cos(), mid.sin()) * s), mm);
        }
    }
}
