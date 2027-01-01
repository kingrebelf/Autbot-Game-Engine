//! Kitchen gardens: beds of dug earth with rows of vegetables, two or three kinds to a bed and a trodden gap between
//! them. The plants are modelled as low masses of leaves, so that a garden has its rows from the air as well as from
//! the fence.
use super::kit::{Kb, M_CROP, M_HEDGE, M_WOOD, Mat, R};
use glam::Vec3;
use std::f32::consts::TAU;

/// The soil's layer (entity.wgsl `crop_rows`): earth dug by hand.
pub const DUG: u32 = 8;
/// How far the bed's edge takes to go down into the grass.
const EDGE_M: f32 = 0.40;
/// Above this much ground the plants of one bed stand further apart, or a farm's garden would cost more than the farm.
const FULL_M2: f32 = 60.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Cabbage,
    Red,
    Leek,
    Salad,
    Beans,
    Sown,
}

/// A bed on the sheet `rows` (points across it, row by row along it). `crop` is the kind of field it was planned as;
/// `far`: the same plants in the same places, each of a few triangles, for where a cabbage is a few pixels wide.
pub fn bed(k: &mut Kb, rows: &[Vec<[f32; 3]>], crop: u32, far: bool) {
    let (nr, nc) = (rows.len(), rows[0].len());
    let p = |i: usize, j: usize| Vec3::from(rows[i][j]);
    let (wide, long) = (p(0, 0).distance(p(0, nc - 1)), p(0, 0).distance(p(nr - 1, 0)));
    if wide < 1.2 || long < 1.2 {
        return;
    }
    // the place `u` metres across and `v` metres along
    let at = |u: f32, v: f32| {
        let (x, y) = ((u / wide).clamp(0.0, 1.0) * (nc - 1) as f32, (v / long).clamp(0.0, 1.0) * (nr - 1) as f32);
        let (j, i) = ((x as usize).min(nc - 2), (y as usize).min(nr - 2));
        let (fx, fy) = (x - j as f32, y - i as f32);
        p(i, j).lerp(p(i, j + 1), fx).lerp(p(i + 1, j).lerp(p(i + 1, j + 1), fx), fy)
    };
    let o = p(0, 0);
    let mut r = R((((o.x * 8.0) as i64 as u64) << 24 ^ (o.z * 8.0) as i64 as u64 ^ (crop as u64) << 50).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    r.range(0.0, 1.0);
    let apart = (wide * long / FULL_M2).sqrt().clamp(1.0, 2.0);
    let n = (long / 2.8).round().max(1.0) as usize;
    let mut before = None;
    let mut v0 = 0.0;
    for s in 0..n {
        let v1 = if s + 1 == n { long } else { (long * (s as f32 + 1.0 + r.range(-0.22, 0.22)) / n as f32).max(v0 + 1.2).min(long) };
        let end = if s + 1 == n { v1 } else { v1 - 0.25 };
        if end - v0 < 1.0 {
            continue;
        }
        let mut kind = pick(&mut r, crop);
        if before == Some(kind) {
            kind = pick(&mut r, crop);
        }
        before = Some(kind);
        soil(k, &at, wide, [v0, end], r.range(0.0, 1.0), if far { 2.6 } else { 0.8 });
        // (chance of its own, so that near and far have the same beds though they draw different amounts of it)
        let mut own = R(r.0.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
        plants(k, &at, wide, [v0, end], kind, apart, far, &mut own);
        v0 = v1;
    }
}

fn pick(r: &mut R, crop: u32) -> Kind {
    // (what was planned as ploughed is mostly bare still, vines climb, the rest is a bit of everything)
    let odds: &[Kind] = match crop {
        3 => &[Kind::Sown, Kind::Sown, Kind::Leek, Kind::Salad],
        6 => &[Kind::Beans, Kind::Beans, Kind::Cabbage, Kind::Salad],
        0 | 1 => &[Kind::Leek, Kind::Leek, Kind::Salad, Kind::Sown],
        _ => &[Kind::Cabbage, Kind::Cabbage, Kind::Red, Kind::Leek, Kind::Salad, Kind::Beans, Kind::Sown],
    };
    odds[(r.range(0.0, odds.len() as f32) as usize).min(odds.len() - 1)]
}

/// Cuts from 0 to `l`: the edge, then steps of about `step`.
fn cuts(l: f32, step: f32) -> Vec<f32> {
    let e = EDGE_M.min(l * 0.3);
    let n = ((l - 2.0 * e) / step).ceil().max(1.0) as usize;
    let mut c = vec![0.0];
    c.extend((0..=n).map(|i| e + (l - 2.0 * e) * i as f32 / n as f32));
    c.push(l);
    c
}

fn soil(k: &mut Kb, at: &dyn Fn(f32, f32) -> Vec3, wide: f32, v: [f32; 2], seed: f32, step: f32) {
    let m = Mat::new(M_CROP, [1.0; 3]).layer(DUG);
    let (us, vs) = (cuts(wide, step), cuts(v[1] - v[0], step));
    let (nu, nv) = (us.len(), vs.len());
    let rim = |i: usize, j: usize| i == 0 || j == 0 || i + 1 == nv || j + 1 == nu;
    let q = |i: usize, j: usize| {
        let c = at(us[j], v[0] + vs[i]);
        // (a spade's edge is never straight)
        let w = ((c.x * 5.1).sin() * (c.z * 4.3).cos() + 0.5 * (c.x * 11.0 + c.z * 9.0).sin()) * 0.07;
        if rim(i, j) { c - Vec3::Y * 0.12 } else { c + Vec3::new(w, w * 0.2 - 0.02, -w) }
    };
    for i in 0..nv - 1 {
        for j in 0..nu - 1 {
            let c = [(i, j), (i, j + 1), (i + 1, j + 1), (i + 1, j)];
            let p = c.map(|(i, j)| q(i, j));
            let n = (p[2] - p[0]).cross(p[1] - p[3]).normalize_or(Vec3::Y);
            let n = if n.y < 0.0 { -n } else { n };
            k.quad_uv_cols(p, c.map(|(i, j)| [us[j], v[0] + vs[i]]), n, &m, c.map(|(i, j)| Vec3::new(if rim(i, j) { 1.0 } else { 0.0 }, seed, 0.0)));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn plants(k: &mut Kb, at: &dyn Fn(f32, f32) -> Vec3, wide: f32, v: [f32; 2], kind: Kind, apart: f32, far: bool, r: &mut R) {
    // between rows, along a row, size, colour
    let (dv, du, col) = match kind {
        Kind::Cabbage => (0.58, 0.50, [0.24, 0.33, 0.22]),
        Kind::Red => (0.55, 0.48, [0.25, 0.20, 0.25]),
        Kind::Leek => (0.36, 0.18, [0.15, 0.24, 0.14]),
        Kind::Salad => (0.45, 0.32, [0.19, 0.275, 0.105]),
        Kind::Beans => (0.85, 0.50, [0.145, 0.215, 0.09]),
        Kind::Sown => (0.45, 0.36, [0.22, 0.31, 0.12]),
    };
    let (dv, du) = (dv * apart, du * apart);
    let age = r.range(0.7, 1.1);
    let (a, b) = (v[0] + EDGE_M + 0.05, v[1] - EDGE_M - 0.05);
    let nv = ((b - a) / dv).floor().max(0.0) as usize;
    let nu = ((wide - 2.0 * EDGE_M - 0.1) / du).floor().max(1.0) as usize;
    let (v0, u0) = ((a + b - nv as f32 * dv) * 0.5, (wide - nu as f32 * du) * 0.5);
    for i in 0..=nv {
        let vv = v0 + i as f32 * dv;
        if kind == Kind::Salad {
            // (carrots, turnips, herbs: the leaves of a row grow into each other)
            let line: Vec<(Vec3, f32)> = (0..=nu).map(|j| (at(u0 + j as f32 * du, vv + r.range(-0.04, 0.04)), r.range(0.6, 1.35) * age)).collect();
            let line: Vec<(Vec3, f32)> = if far { line.into_iter().step_by(2).collect() } else { line };
            ridge(k, &line, &shade(col, r, 0.10));
            continue;
        }
        for j in 0..=nu {
            // (some never came up, some are eaten already)
            if r.range(0.0, 1.0) < if kind == Kind::Sown { 0.35 } else { 0.07 } {
                continue;
            }
            let c = at(u0 + j as f32 * du + r.range(-0.05, 0.05), vv + r.range(-0.05, 0.05));
            let m = shade(col, r, 0.16);
            let g = age * r.range(0.8, 1.2);
            // (chance of its own again: the far version has the same plant in the same place)
            let r = &mut R(r.0.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
            if far {
                match kind {
                    Kind::Leek if j % 2 == 1 => {}
                    Kind::Leek => blade(k, c, r.range(0.0, TAU), 0.40 * g, 0.032, &m, r),
                    Kind::Beans => spike(k, c, 3, 0.17, r.range(1.1, 1.6) * g.min(1.05), &m, r),
                    Kind::Sown => leaf(k, c - Vec3::Y * 0.01, r.range(0.0, TAU), 0.5, 0.24 * g, &m, r),
                    _ => spike(k, c, 4, 0.28 * g, 0.22 * g, &m, r),
                }
                continue;
            }
            match kind {
                Kind::Leek => blades(k, c, 0.42 * g, &m, r),
                Kind::Beans => {
                    // (up a pole, thin here and thick there, the pole's end out of the top)
                    let lean = Vec3::new(r.range(-0.12, 0.12), 0.0, r.range(-0.12, 0.12));
                    pole(k, c - Vec3::Y * 0.05, c + lean + Vec3::Y * r.range(1.65, 1.95));
                    mass(k, c, &[(0.05, 0.0), (r.range(0.10, 0.20), 0.4), (r.range(0.05, 0.14), r.range(1.0, 1.5) * g.min(1.05))], &m, r);
                    for _ in 0..5 {
                        let a = r.range(0.0, TAU);
                        let y = r.range(0.25, 1.5);
                        leaf(k, c + lean * (y / 1.8) + Vec3::Y * y + Vec3::new(a.cos(), 0.0, a.sin()) * 0.07, a, r.range(-0.3, 0.5), r.range(0.13, 0.20), &m, r);
                    }
                }
                Kind::Sown => {
                    let a = r.range(0.0, TAU);
                    for s in 0..3 {
                        leaf(k, c - Vec3::Y * 0.01, a + s as f32 * TAU / 3.0, r.range(0.5, 1.2), 0.14 * g, &m, r);
                    }
                }
                _ => {
                    mass(k, c, &[(0.10, 0.0), (0.16 * g, 0.17 * g)], &m, r);
                    let a = r.range(0.0, TAU);
                    for s in 0..5 {
                        leaf(k, c + Vec3::Y * 0.05, a + s as f32 * TAU / 5.0, r.range(0.25, 0.7), 0.31 * g, &m, r);
                    }
                }
            }
        }
    }
}

fn shade(col: [f32; 3], r: &mut R, by: f32) -> Mat {
    let mut m = Mat::new(M_HEDGE, col);
    let t = 1.0 + r.range(-by, by);
    m.col *= Vec3::new(t * (1.0 + r.range(-by, by) * 0.5), t, t);
    m
}

/// A mass of leaves standing at `c`: rings of (radius, height) from the ground up.
fn mass(k: &mut Kb, c: Vec3, rings: &[(f32, f32)], m: &Mat, r: &mut R) {
    const SIDES: usize = 5;
    let turn = r.range(0.0, TAU);
    let shift = [r.range(0.0, 40.0), r.range(0.0, 40.0)];
    let last = rings.len() - 1;
    let pts: Vec<[Vec3; SIDES]> = rings
        .iter()
        .map(|&(rad, y)| std::array::from_fn(|s| {
            let a = turn + s as f32 * TAU / SIDES as f32;
            c + Vec3::new(a.cos(), 0.0, a.sin()) * rad * r.range(0.82, 1.18) + Vec3::Y * (y + if y > 0.0 { r.range(-0.03, 0.03) * y.min(1.0) } else { -0.04 })
        }))
        .collect();
    let normal = |q: usize, s: usize| {
        let out = (pts[q][s] - c).with_y(0.0).normalize_or(Vec3::X);
        (out + Vec3::Y * (0.25 + 1.1 * q as f32 / last as f32)).normalize()
    };
    let uv = |q: usize, s: usize| [shift[0] + s as f32 * TAU / SIDES as f32 * rings[q.max(1)].0, shift[1] + rings[q].1];
    let ao = |q: usize| if q == 0 { 0.45 } else { 1.0 };
    let id: Vec<[u32; SIDES + 1]> = (0..=last).map(|q| std::array::from_fn(|s| k.leaf_vert(pts[q][s % SIDES], normal(q, s % SIDES), uv(q, s), m, ao(q)))).collect();
    for q in 0..last {
        for s in 0..SIDES {
            k.m.quad(id[q][s], id[q + 1][s], id[q + 1][s + 1], id[q][s + 1]);
        }
    }
    // (the last one closes in a point)
    let top = pts[last].iter().sum::<Vec3>() / SIDES as f32 + Vec3::Y * rings[last].0 * 0.35;
    let top = k.leaf_vert(top, Vec3::Y, [shift[0], shift[1] + rings[last].1 + rings[last].0], m, 1.0);
    for s in 0..SIDES {
        k.m.tri(top, id[last][s + 1], id[last][s]);
    }
}

/// One broad leaf from `p`, out towards `a` and up by `rise` metres a metre, seen from above.
fn leaf(k: &mut Kb, p: Vec3, a: f32, rise: f32, l: f32, m: &Mat, r: &mut R) {
    let one = Mat { layer: 1, ..*m };
    let out = Vec3::new(a.cos(), rise, a.sin()).normalize();
    let side = Vec3::new(-a.sin(), 0.0, a.cos()) * l * r.range(0.30, 0.42);
    let n = side.cross(out).normalize_or(Vec3::Y);
    let n = (if n.y < 0.0 { -n } else { n } + Vec3::Y * 0.5).normalize();
    let tone = r.range(0.0, 1.0);
    let id = [(p, 0.0, 0.5), (p + out * l * 0.6 + side, 0.6, 1.0), (p + out * l - Vec3::Y * l * 0.15, 1.0, 1.0), (p + out * l * 0.6 - side, 0.6, 1.0)].map(|(p, v, ao)| k.leaf_vert(p, n, [tone, v], &one, ao));
    k.m.quad(id[0], id[1], id[2], id[3]);
}

/// A hazel stick from `a` to `b`.
fn pole(k: &mut Kb, a: Vec3, b: Vec3) {
    let m = Mat::new(M_WOOD, [0.36, 0.29, 0.21]);
    let c: [Vec3; 3] = std::array::from_fn(|s| Vec3::new((s as f32 * TAU / 3.0).cos(), 0.0, (s as f32 * TAU / 3.0).sin()));
    let l = a.distance(b);
    for s in 0..3 {
        let (c0, c1) = (c[s] * 0.016, c[(s + 1) % 3] * 0.016);
        k.quad_uv([a + c0, a + c1, b + c1, b + c0], [[0.0, 0.0], [0.03, 0.0], [0.03, l], [0.0, l]], (c0 + c1).normalize(), &m, [0.6, 0.6, 1.0, 1.0]);
    }
}

/// Three long leaves that lean apart.
fn blades(k: &mut Kb, c: Vec3, h: f32, m: &Mat, r: &mut R) {
    let turn = r.range(0.0, TAU);
    for s in 0..3 {
        blade(k, c, turn + s as f32 * TAU / 3.0 + r.range(-0.4, 0.4), h, 0.017, m, r);
    }
}

/// One long leaf that leans towards `a`, `half` its width at the foot.
fn blade(k: &mut Kb, c: Vec3, a: f32, h: f32, half: f32, m: &Mat, r: &mut R) {
    let one = Mat { layer: 1, ..*m };
    let out = Vec3::new(a.cos(), 0.0, a.sin());
    let side = Vec3::new(-a.sin(), 0.0, a.cos()) * half;
    let tip = c + out * h * r.range(0.35, 0.7) + Vec3::Y * h * r.range(0.75, 1.0);
    let n = (Vec3::Y + out * 0.4).normalize();
    let tone = r.range(0.0, 1.0);
    let id = [(c - side - Vec3::Y * 0.03, 0.0), (c + side - Vec3::Y * 0.03, 0.0), (tip, 1.0)].map(|(p, v)| k.leaf_vert(p, n, [tone, v], &one, 0.6 + 0.4 * v));
    k.m.tri(id[0], id[1], id[2]);
    k.m.tri(id[0], id[2], id[1]);
}

/// A whole plant far off: a point `h` high over `sides` corners, in the colour of its leaves.
fn spike(k: &mut Kb, c: Vec3, sides: usize, rad: f32, h: f32, m: &Mat, r: &mut R) {
    let one = Mat { layer: 1, ..*m };
    let (turn, tone) = (r.range(0.0, TAU), r.range(0.25, 0.75));
    let out = |s: usize| { let a = turn + (s % sides) as f32 * TAU / sides as f32; Vec3::new(a.cos(), 0.0, a.sin()) };
    let top = k.leaf_vert(c + Vec3::Y * h, Vec3::Y, [tone, 1.0], &one, 1.0);
    let foot: Vec<u32> = (0..sides).map(|s| k.leaf_vert(c + out(s) * rad - Vec3::Y * 0.02, (out(s) + Vec3::Y * 0.7).normalize(), [tone, 0.3], &one, 0.7)).collect();
    for s in 0..sides {
        k.m.tri(top, foot[(s + 1) % sides], foot[s]);
    }
}

/// A row whose plants have grown into one another: the places along it and how big it is there.
fn ridge(k: &mut Kb, line: &[(Vec3, f32)], m: &Mat) {
    if line.len() < 2 {
        return;
    }
    let along = (line[line.len() - 1].0 - line[0].0).normalize_or(Vec3::X);
    let side = Vec3::Y.cross(along).normalize_or(Vec3::Z);
    // from one foot to the other: across, up, light that gets there
    const SHAPE: [(f32, f32, f32); 4] = [(-0.15, -0.03, 0.5), (-0.10, 0.17, 1.0), (0.08, 0.18, 1.0), (0.15, -0.03, 0.5)];
    let id: Vec<[u32; 4]> = line
        .iter()
        .enumerate()
        .map(|(i, &(c, g))| {
            let g = if i == 0 || i + 1 == line.len() { g * 0.6 } else { g };
            let u = c.distance(line[0].0);
            SHAPE.map(|(x, y, ao)| k.leaf_vert(c + side * x * g + Vec3::Y * if y > 0.0 { y * g } else { y }, (side * (x * 6.0) + Vec3::Y * 0.8).normalize(), [u + line[0].0.x, (x + 0.15) * 1.6 + y.max(0.0)], m, ao))
        })
        .collect();
    for w in id.windows(2) {
        for s in 0..3 {
            k.m.quad(w[0][s], w[1][s], w[1][s + 1], w[0][s + 1]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From the air a garden was a row of olive tiles.
    #[test]
    fn a_bed_has_rows_and_is_affordable() {
        for (w, l) in [(3, 5), (5, 11), (12, 14)] {
            for crop in 0..7 {
                let rows: Vec<Vec<[f32; 3]>> = (0..=l).map(|i| (0..=w).map(|j| [j as f32, j as f32 * 0.1, i as f32]).collect()).collect();
                let mut k = Kb::default();
                bed(&mut k, &rows, crop, false);
                let mut f = Kb::default();
                bed(&mut f, &rows, crop, true);
                println!("{w}x{l} crop {crop}: {} triangles near, {} far", k.m.triangles(), f.m.triangles());
                assert!(f.m.triangles() * 2 < k.m.triangles() && f.m.triangles() < 80 + 11 * w * l && f.m.vertices.iter().any(|v| v.pos[1] - v.pos[0] * 0.1 > 0.05), "{w}x{l} crop {crop}: {} far", f.m.triangles());
                let m = &k.m;
                let area = (w * l) as f32;
                assert!((m.triangles() as f32) < 400.0 + 60.0 * area.min(90.0), "{w}x{l} crop {crop}: {} triangles", m.triangles());
                for t in m.indices.chunks(3) {
                    let [a, b, c] = [t[0], t[1], t[2]].map(|i| &m.vertices[i as usize]);
                    let p = [a, b, c].map(|v| Vec3::from(v.pos));
                    for q in p {
                        let y = q.y - q.x * 0.1;
                        assert!(q.is_finite() && (-0.3..2.2).contains(&y) && (-0.4..w as f32 + 0.4).contains(&q.x) && (-0.4..l as f32 + 0.4).contains(&q.z), "{q}");
                    }
                }
                assert!(m.vertices.iter().any(|v| v.pos[1] - v.pos[0] * 0.1 > 0.05), "{w}x{l} crop {crop}: nothing grows");
            }
        }
    }

    /// A face seen from outside must be wound the way its normal looks, or it is culled and the plant is hollow.
    #[test]
    fn plants_look_outward() {
        let mut k = Kb::default();
        let m = Mat::new(M_HEDGE, [0.2, 0.3, 0.1]);
        let mut r = R(7);
        mass(&mut k, Vec3::ZERO, &[(0.12, 0.0), (0.25, 0.13), (0.10, 0.27)], &m, &mut r);
        spike(&mut k, Vec3::ZERO, 4, 0.28, 0.22, &m, &mut r);
        let middle = Vec3::Y * 0.12;
        let line: Vec<(Vec3, f32)> = (0..5).map(|i| (Vec3::new(i as f32 * 0.4, 0.0, 3.0), 1.0)).collect();
        let top = k.m.indices.len();
        leaf(&mut k, Vec3::X, 1.0, 0.4, 0.3, &m, &mut r);
        let q = [0, 1, 2].map(|i| Vec3::from(k.m.vertices[k.m.indices[top + i] as usize].pos));
        assert!((q[1] - q[0]).cross(q[2] - q[0]).y > 0.0, "a leaf is seen from above");
        k.m.indices.truncate(top);
        let first = k.m.indices.len();
        ridge(&mut k, &line, &m);
        for (n, t) in k.m.indices.chunks(3).enumerate() {
            let p = [t[0], t[1], t[2]].map(|i| Vec3::from(k.m.vertices[i as usize].pos));
            let c = (p[0] + p[1] + p[2]) / 3.0;
            let from = if n * 3 < first { middle } else { Vec3::new(c.x, 0.05, 3.0) };
            assert!((p[1] - p[0]).cross(p[2] - p[0]).dot(c - from) > 0.0, "triangle {n}");
        }
    }
}
