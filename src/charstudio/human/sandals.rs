//! Sandals: a flat sole of hide or straw under the bare foot, held by straps that lie on the skin.
//!
//! A strap is where a plane cuts the foot, drawn out to a band. All places are those of the base mesh's left foot (dm; x
//! outwards, y up, z ahead); the right one is its mirror image.

use super::cut::{self, Cloth, Cv};
use super::trim::{Bit, Spot};
use super::wear::Wardrobe;
use super::{Mat, Piece};
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// A band: the plane through `at` across `way`, `from`..`to` round it (radians from `start`), `wide` to either side (dm).
struct Strap {
    at: Vec3,
    way: Vec3,
    start: Vec3,
    arc: [f32; 2],
    wide: f32,
    /// how many steps it is made of
    n: usize,
}

fn straps(kind: u32) -> Vec<Strap> {
    let v = Vec3::new;
    let toes = Strap { at: v(2.22, -8.05, 1.20), way: v(0.18, 0.0, 1.0), start: Vec3::X, arc: [-0.2, PI + 0.2], wide: 0.10, n: 18 };
    let instep = Strap { at: v(2.25, -7.95, 0.70), way: v(0.10, -0.25, 1.0), start: Vec3::X, arc: [-0.2, PI + 0.2], wide: 0.085, n: 18 };
    let ankle = Strap { at: v(2.18, -7.02, 0.0), way: v(0.0, 1.0, -0.28), start: Vec3::X, arc: [0.0, TAU], wide: 0.075, n: 26 };
    let side = |arc| Strap { at: v(2.20, -7.55, 0.02), way: v(0.0, 0.10, 1.0), start: Vec3::X, arc, wide: 0.07, n: 9 };
    let middle = Strap { at: v(2.22, -7.98, 0.75), way: Vec3::X, start: -Vec3::Z, arc: [1.22, PI - 0.45], wide: 0.06, n: 12 };
    let mut out = vec![toes, ankle, side([-1.0, 1.09]), side([PI - 1.09, PI + 1.0])];
    if kind != 2 {
        out.push(instep);
    }
    if kind != 1 {
        out.push(middle);
    }
    out
}

/// Where the ray at angle `a` meets what the plane cuts out of the foot, the farthest out.
fn hit(cuts: &[(Vec2, Vec2, Cv, Cv)], a: f32) -> Option<Cv> {
    let d = Vec2::from_angle(a);
    let mut best: Option<(f32, Cv)> = None;
    for (p, q, cp, cq) in cuts {
        let (f, g) = (d.perp_dot(*p), d.perp_dot(*q));
        if (f < 0.0) == (g < 0.0) {
            continue;
        }
        let t = f / (f - g);
        let far = d.dot(p.lerp(*q, t));
        if far > 0.0 && best.as_ref().is_none_or(|b| far > b.0) {
            best = Some((far, cp.mix(cq, t)));
        }
    }
    best.map(|b| b.1)
}

/// The straps of a pair, and the soles under it (`fine`: seen close; `kind`: 0..3, how they are laced).
pub fn pair(ward: &Wardrobe, fine: bool, kind: u32) -> (Bit, Bit) {
    let foot = Cloth::from_skin(ward.body, |q| -6.5 - q.y);
    let nrm = foot.normals();
    let bound = |v: &Cv| cut::weights(v, ward.w, ward.body, 0.0);
    let mut band = Bit::default();
    for side in [1.0f32, -1.0] {
        // (on coarse feet the one down the middle is gone under)
        for s in straps(if fine { kind } else { 1 }) {
            let n = if fine { s.n } else { s.n.div_ceil(3) };
            let way = s.way.normalize();
            let e1 = s.start.reject_from_normalized(way).normalize();
            let e2 = way.cross(e1);
            let flat = |b: Vec3| {
                let d = Vec3::new(b.x * side, b.y, b.z) - s.at;
                (Vec2::new(d.dot(e1), d.dot(e2)), d.dot(way))
            };
            // (its two borders go down to the skin where they are seen close)
            let across: &[(f32, f32)] = if fine { &[(-1.0, -0.0006), (-0.94, 0.0020), (0.0, 0.0027), (0.94, 0.0020), (1.0, -0.0006)] } else { &[(-1.0, 0.0065), (1.0, 0.0065)] };
            let mut rows: Vec<Vec<Spot>> = vec![];
            for (off, _) in across {
                let f = off * s.wide;
                let mut cuts = vec![];
                for t in &foot.tris {
                    let c = t.map(|i| &foot.v[i as usize]);
                    if c[0].b.x * side < 0.0 {
                        continue;
                    }
                    let k = c.map(|c| flat(c.b));
                    let mut ends: Vec<(Vec2, Cv)> = vec![];
                    for (i, j) in [(0, 1), (1, 2), (2, 0)] {
                        let (p, q) = (k[i].1 - f, k[j].1 - f);
                        if (p < 0.0) != (q < 0.0) {
                            let x = p / (p - q);
                            ends.push((k[i].0.lerp(k[j].0, x), c[i].mix(c[j], x)));
                        }
                    }
                    if let [a, b] = &ends[..] {
                        cuts.push((a.0, b.0, a.1, b.1));
                    }
                }
                let row: Option<Vec<Spot>> = (0..=n)
                    .map(|j| {
                        let v = hit(&cuts, s.arc[0] + (s.arc[1] - s.arc[0]) * j as f32 / n as f32)?;
                        // (over a stocking, where one is worn)
                        let out: f32 = (0..3).map(|k| ward.out[v.r[k] as usize] * v.w[k]).sum();
                        let up = (0..3).map(|k| ward.nrm[v.r[k] as usize] * v.w[k]).sum::<Vec3>().normalize_or(Vec3::Y);
                        Some(Spot { p: v.p + up * out, n: up, w: bound(&v), r: v.r, rw: v.w })
                    })
                    .collect();
                let Some(mut row) = row else { break };
                // (pulled taut it spans the hollows)
                // (but for the one down the middle, tied to those it crosses: it stood off the foot like a string)
                for _ in 0..if s.way == Vec3::X { 0 } else if fine { 6 } else { 2 } {
                    let p: Vec<Vec3> = row.iter().map(|s| s.p).collect();
                    for j in 1..n {
                        let u = row[j].n;
                        row[j].p += u * ((p[j - 1] + p[j + 1]) * 0.5 - p[j]).dot(u).max(0.0) * 0.8;
                    }
                }
                rows.push(row);
            }
            if rows.len() < across.len() {
                continue;
            }
            let mut b = Bit::default();
            let mut along = 0.0;
            for j in 0..=n {
                if j > 0 {
                    along += rows[0][j].p.distance(rows[0][j - 1].p) * 10.0;
                }
                for (row, (off, high)) in rows.iter().zip(across) {
                    let at = &row[j];
                    b.push(at.p + at.n * *high, [along, off * s.wide], at, if *high < 0.0 { 0.6 } else { 1.0 });
                }
            }
            let m = across.len() as u32;
            for j in 0..n as u32 {
                for i in 0..m - 1 {
                    let k = j * m + i;
                    b.tris.extend([[k, k + 1, k + m], [k + 1, k + m + 1, k + m]]);
                }
            }
            // (whichever way round it was made, its faces look away from the skin)
            let look: f32 = b
                .tris
                .iter()
                .map(|t| {
                    let p = t.map(|i| b.pos[i as usize]);
                    (p[1] - p[0]).cross(p[2] - p[0]).dot(rows[0][(t[0] / m) as usize].n)
                })
                .sum();
            if look < 0.0 {
                b.tris.iter_mut().for_each(|t| t.swap(1, 2));
            }
            band.add(b);
        }
    }
    // the sole is made under the foot as it is under a shoe
    let mut last = Piece::new("foot", Mat::Leather("shoes".into()));
    last.pos = foot.v.iter().zip(&nrm).map(|(v, n)| v.p + *n * 0.0035).collect();
    last.weights = foot.v.iter().map(bound).collect();
    last.refs = foot.v.iter().map(|v| v.r).collect();
    last.ref_w = foot.v.iter().map(|v| v.w).collect();
    last.tris = foot.tris.clone();
    (band, super::soles::under(&last, fine, 0.6, false))
}
