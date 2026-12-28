//! The tin-smith's shop: panels cut out of smooth surfaces. A surface is a function of two parameters, a panel the part
//! of it where a signed distance (metres, negative inside) is below zero. The cut edge is rolled over and turned in, so a
//! door has the thickness and the soft edge that catch the light, and the gap beside it is a real gap.

use super::piece::{Mat, Piece, BUMPER, PAINT, SHUT};
use glam::{DVec2, DVec3};
use std::collections::HashMap;

/// How a panel's cut edges are finished: drawn back by `gap`, rolled over with radius `roll`, turned in by `depth`.
#[derive(Clone, Copy, Debug)]
pub struct Edge {
    pub gap: f64,
    pub roll: f64,
    pub depth: f64,
}

/// Pressed steel: half a panel gap of 4 mm, folded round.
pub const STEEL: Edge = Edge { gap: 0.002, roll: 0.0035, depth: 0.016 };
/// Cut off flat: nothing is seen of the edge.
pub const RAW: Edge = Edge { gap: 0.0, roll: 0.0, depth: 0.0 };

/// A point of a surface, as the cutting rules see it.
#[derive(Clone, Copy, Debug)]
pub struct At {
    pub u: f64,
    pub v: f64,
    pub p: DVec3,
}

/// Grid lines `step` apart (or a little closer) from `a` to `b`.
pub fn grid(a: f64, b: f64, step: f64) -> Vec<f64> {
    let n = ((b - a).abs() / step).ceil().max(1.0) as usize;
    (0..=n).map(|i| a + (b - a) * i as f64 / n as f64).collect()
}

/// The outside of a rounded box (centre, half sizes, corner radius), as a distance.
pub fn slab(x: f64, y: f64, c: (f64, f64), h: (f64, f64), r: f64) -> f64 {
    let (dx, dy) = ((x - c.0).abs() - h.0 + r, (y - c.1).abs() - h.1 + r);
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r
}

/// The larger of two distances with the corner between them rounded.
pub fn both(a: f64, b: f64, r: f64) -> f64 {
    let (x, y) = (a + r, b + r);
    x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - r
}

pub struct Panel<'a> {
    pub us: &'a [f64],
    pub vs: &'a [f64],
    pub surf: &'a dyn Fn(f64, f64) -> DVec3,
    /// a direction the panel's outside looks in, at a point of it
    pub out: &'a dyn Fn(DVec3) -> DVec3,
    pub inside: &'a dyn Fn(At) -> f64,
    pub edge: Edge,
    /// metres off the surface
    pub lift: f64,
    pub mat: Mat,
    /// texture place of a point, from its parameters
    pub uv: &'a dyn Fn(At) -> [f32; 2],
}

struct Pt {
    at: At,
    d: f64,
}

impl Panel<'_> {
    fn point(&self, u: f64, v: f64) -> Pt {
        let at = At { u, v, p: (self.surf)(u, v) };
        Pt { d: (self.inside)(at) + self.edge.gap + self.edge.roll, at }
    }
    /// The surface's two directions and its normal.
    fn frame(&self, a: At) -> (DVec3, DVec3, DVec3) {
        let (u0, u1) = (self.us[0], self.us[self.us.len() - 1]);
        let (v0, v1) = (self.vs[0], self.vs[self.vs.len() - 1]);
        let (eu, ev) = ((u1 - u0) * 2e-4, (v1 - v0) * 2e-4);
        let f = self.surf;
        let du = (f(a.u + eu, a.v) - f(a.u - eu, a.v)) / (2.0 * eu);
        let dv = (f(a.u, a.v + ev) - f(a.u, a.v - ev)) / (2.0 * ev);
        let n = du.cross(dv).normalize_or_zero();
        let out = (self.out)(a.p);
        let n = if n == DVec3::ZERO { out.normalize_or(DVec3::Z) } else if n.dot(out) < 0.0 { -n } else { n };
        (du, dv, n)
    }
    /// The way out of the panel at its edge, along the surface.
    fn outward(&self, a: At, du: DVec3, dv: DVec3, n: DVec3) -> DVec3 {
        let (u0, u1) = (self.us[0], self.us[self.us.len() - 1]);
        let (v0, v1) = (self.vs[0], self.vs[self.vs.len() - 1]);
        let (eu, ev) = ((u1 - u0) * 5e-4, (v1 - v0) * 5e-4);
        let d = |u: f64, v: f64| (self.inside)(At { u, v, p: (self.surf)(u, v) });
        let gu = (d(a.u + eu, a.v) - d(a.u - eu, a.v)) / (2.0 * eu);
        let gv = (d(a.u, a.v + ev) - d(a.u, a.v - ev)) / (2.0 * ev);
        let m = du * (gu / du.length_squared().max(1e-9)) + dv * (gv / dv.length_squared().max(1e-9));
        (m - n * m.dot(n)).normalize_or_zero()
    }

    pub fn cut(&self, piece: &mut Piece) {
        let (nu, nv) = (self.us.len(), self.vs.len());
        let pts: Vec<Pt> = self.vs.iter().flat_map(|&v| self.us.iter().map(move |&u| (u, v))).map(|(u, v)| self.point(u, v)).collect();
        // which way round the triangles go: the normal of the first cell that is inside
        let mut made: HashMap<(usize, usize), u32> = HashMap::new();
        let mut rim: HashMap<u32, At> = HashMap::new();
        let mut segs: Vec<(u32, u32)> = vec![];
        let mut whole = |s: &Self, piece: &mut Piece, i: usize| -> u32 {
            *made.entry((i, i)).or_insert_with(|| s.put(piece, pts[i].at))
        };
        let mut cross: HashMap<(usize, usize), u32> = HashMap::new();
        for j in 0..nv - 1 {
            for i in 0..nu - 1 {
                let c = [j * nu + i, j * nu + i + 1, (j + 1) * nu + i + 1, (j + 1) * nu + i];
                let inn = c.map(|k| pts[k].d < 0.0);
                if !inn.contains(&true) {
                    continue;
                }
                let mut poly: Vec<(u32, bool)> = vec![];
                for k in 0..4 {
                    let (a, b) = (c[k], c[(k + 1) % 4]);
                    if inn[k] {
                        poly.push((whole(self, piece, a), false));
                    }
                    if inn[k] != inn[(k + 1) % 4] {
                        let key = (a.min(b), a.max(b));
                        let v = *cross.entry(key).or_insert_with(|| {
                            let at = self.root(&pts[key.0], &pts[key.1]);
                            let v = self.put(piece, at);
                            rim.insert(v, at);
                            v
                        });
                        poly.push((v, true));
                    }
                }
                // (a corner of the panel within the cell: without a point of its own it would be sliced off)
                let edge = (0..poly.len()).find(|&k| poly[k].1 && poly[(k + 1) % poly.len()].1);
                if poly.iter().filter(|x| x.1).count() == 2
                    && let Some(k) = edge
                    && let Some(at) = self.corner(&pts[c[0]].at, &pts[c[2]].at, rim[&poly[k].0], rim[&poly[(k + 1) % poly.len()].0])
                {
                    let v = self.put(piece, at);
                    rim.insert(v, at);
                    // (first in the list: every triangle of the cell starts from it, so a notch comes out right too)
                    let n = poly.len();
                    poly.rotate_left((k + 1) % n);
                    poly.insert(0, (v, true));
                }
                for k in 1..poly.len() - 1 {
                    self.tri(piece, poly[0].0, poly[k].0, poly[k + 1].0);
                }
                // (a cell cut at two opposite corners has two edges; joining the wrong ones only happens at a gap thinner than a
                // cell)
                for k in 0..poly.len() {
                    let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
                    if a.1 && b.1 && a.0 != b.0 {
                        segs.push((a.0, b.0));
                    }
                }
            }
        }
        if self.edge.depth <= 0.0 {
            return;
        }
        // the rolled edge: three more rows along the rim. (Little light finds its way down between two panels, and lamps
        // cast no shadows that fine: painted like the panel, the side of a door shone white in its gap by night)
        let turned = if self.mat == PAINT || self.mat == BUMPER { SHUT } else { self.mat };
        let mut rows: HashMap<u32, [u32; 4]> = HashMap::new();
        for (a, b) in segs {
            let r = [a, b].map(|v| {
                *rows.entry(v).or_insert_with(|| {
                    let at = rim[&v];
                    let (du, dv, n) = self.frame(at);
                    let m = self.outward(at, du, dv, n);
                    let p = at.p + n * self.lift;
                    let r = self.edge.roll;
                    let uv = (self.uv)(at);
                    let q = std::f64::consts::FRAC_1_SQRT_2;
                    [
                        piece.vert_uv(p + m * r * q - n * r * (1.0 - q), n * q + m * q, self.mat, uv),
                        piece.vert_uv(p + m * r * q - n * r * (1.0 - q), n * q + m * q, turned, uv),
                        piece.vert_uv(p + m * r - n * r, m, turned, uv),
                        piece.vert_uv(p + m * r - n * self.edge.depth, m, turned, uv),
                    ]
                })
            });
            let (ca, cb) = ([a, r[0][0], r[0][1], r[0][2], r[0][3]], [b, r[1][0], r[1][1], r[1][2], r[1][3]]);
            for k in [0, 2, 3] {
                self.tri(piece, ca[k], cb[k], cb[k + 1]);
                self.tri(piece, ca[k], cb[k + 1], ca[k + 1]);
            }
        }
    }

    /// Where the panel's edge turns a sharp corner within a cell (`c0`, `c1`: its opposite corners) that the edge enters
    /// at `a` and leaves at `b`: where the edge's directions at those two places meet.
    fn corner(&self, c0: &At, c1: &At, a: At, b: At) -> Option<At> {
        let (w, h) = (c1.u - c0.u, c1.v - c0.v);
        let (eu, ev) = (w * 1e-3, h * 1e-3);
        // (all in shares of the cell)
        let slope = |q: At| {
            let d = |u: f64, v: f64| self.point(q.u + u, q.v + v).d;
            DVec2::new(d(eu, 0.0) - d(-eu, 0.0), d(0.0, ev) - d(0.0, -ev)).normalize_or_zero()
        };
        let (ga, gb) = (slope(a), slope(b));
        if ga == DVec2::ZERO || gb == DVec2::ZERO || ga.dot(gb) > 0.85 || ga.dot(gb) < -0.95 {
            return None;
        }
        let share = |q: At| DVec2::new((q.u - c0.u) / w, (q.v - c0.v) / h);
        let (qa, qb) = (share(a), share(b));
        let (ka, kb, det) = (ga.dot(qa), gb.dot(qb), ga.perp_dot(gb));
        let x = DVec2::new(ka * gb.y - kb * ga.y, ga.x * kb - gb.x * ka) / det;
        if !x.is_finite() || x.min_element() < 0.0 || x.max_element() > 1.0 || x.distance(qa).min(x.distance(qb)) < 0.03 {
            return None;
        }
        let at = |q: DVec2| self.point(c0.u + q.x * w, c0.v + q.y * h);
        let (p, m) = (at(x), at((qa + qb) * 0.5));
        // (a rounded corner lies between there and the straight cut)
        if p.d.abs() < 1e-4 {
            Some(p.at)
        } else if (p.d < 0.0) != (m.d < 0.0) {
            Some(self.root(&m, &p))
        } else {
            None
        }
    }
    fn root(&self, a: &Pt, b: &Pt) -> At {
        let (mut lo, mut hi) = (0.0, 1.0);
        let (mut dl, mut dh) = (a.d, b.d);
        let mut p = a.at;
        for _ in 0..10 {
            let t = (lo + (hi - lo) * (dl / (dl - dh)).clamp(0.1, 0.9)).clamp(0.0, 1.0);
            let q = self.point(a.at.u + (b.at.u - a.at.u) * t, a.at.v + (b.at.v - a.at.v) * t);
            p = q.at;
            if q.d.abs() < 1e-5 {
                break;
            }
            if (q.d < 0.0) == (dl < 0.0) {
                (lo, dl) = (t, q.d);
            } else {
                (hi, dh) = (t, q.d);
            }
        }
        p
    }
    fn put(&self, piece: &mut Piece, at: At) -> u32 {
        let n = self.frame(at).2;
        piece.vert_uv(at.p + n * self.lift, n, self.mat, (self.uv)(at))
    }
    /// A triangle, wound so that it faces the way its corners' normals do; nothing if it has no area.
    fn tri(&self, piece: &mut Piece, a: u32, b: u32, c: u32) {
        piece.face(a, b, c);
    }
}
