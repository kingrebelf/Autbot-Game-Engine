//! What stands on a market: board tables on trestles, cloths with a hem, baskets, sacks, crates and what is sold out of them.

use super::*;
use crate::architect::furniture::{fabric, plain, shade};

/// Things that lie in a basket or a crate: their colour, their half width and how round they are.
const HEAPS: [([f32; 3], f32, f32); 7] = [
    ([0.62, 0.20, 0.13], 0.042, 0.85), // apples
    ([0.66, 0.42, 0.16], 0.038, 0.80), // onions
    ([0.70, 0.40, 0.14], 0.040, 0.80), // persimmons
    ([0.42, 0.50, 0.24], 0.085, 0.75), // cabbages
    ([0.76, 0.72, 0.60], 0.055, 0.70), // turnips
    ([0.50, 0.38, 0.25], 0.045, 0.65), // roots
    ([0.80, 0.76, 0.68], 0.034, 1.10), // eggs
];

/// A heap in a round or a square rim of half sizes (a, b), its highest things `up` over `at`.
fn heap(k: &mut Kb, r: &mut R, at: Vec3, a: f32, b: f32, up: f32, round: bool) {
    let (col, size, flat) = r.pick(&HEAPS);
    let n = ((a * b * 3.2 / (size * size)) as usize).clamp(4, 26);
    for i in 0..n {
        // (a sunflower's order fills a disc without gaps; stretched to the corners of a crate)
        let q = ((i as f32 + 0.5) / n as f32).sqrt();
        let g = i as f32 * 2.399_963;
        let (mut x, mut z) = (g.cos() * q, g.sin() * q);
        if !round {
            let m = q / x.abs().max(z.abs()).max(1e-3);
            (x, z) = (x * m, z * m);
        }
        let s = size * r.range(0.85, 1.12);
        let p = at + Vec3::new(x * (a - s), up * (1.0 - q * q) - s * 0.35, z * (b - s));
        k.spun(p, &[(s * 0.72, -s * flat * 0.6), (s, 0.0), (s * 0.72, s * flat * 0.68), (0.0, s * flat)], 7, [1.0; 2], &plain(shade(col, r.range(0.82, 1.12)), 0.62));
    }
}

fn basket(k: &mut Kb, r: &mut R, at: Vec3, a: f32, h: f32) {
    let m = plain(shade([0.52, 0.40, 0.25], r.range(0.8, 1.1)), 0.95);
    k.spun(at, &[(a * 0.80, 0.0), (a * 0.88, h * 0.30), (a * 0.86, h * 0.33), (a * 0.95, h * 0.62), (a * 0.93, h * 0.65), (a * 1.03, h * 0.93), (a, h), (a * 0.90, h * 0.96), (a * 0.86, h * 0.6)], 12, [1.0; 2], &m);
    heap(k, r, at + Vec3::Y * h * 0.88, a * 0.90, a * 0.90, h * 0.35, true);
}

/// A crate of thin boards with gaps between them.
fn crate_(k: &mut Kb, r: &mut R, at: Vec3, a: f32, b: f32, h: f32) {
    let m = Mat::new(M_WOOD, shade([0.44, 0.34, 0.23], r.range(0.8, 1.1))).layer(1);
    for i in 0..2 {
        let y = [at.y + 0.015 + h * 0.5 * i as f32, at.y + h * (0.44 + 0.5 * i as f32)];
        for s in [-1.0f32, 1.0] {
            let (z, x) = (at.z + s * b, at.x + s * a);
            cuboid(k, [at.x - a, at.x + a], y, [z - 0.008, z + 0.008], &m);
            cuboid(k, [x - 0.008, x + 0.008], y, [at.z - b + 0.008, at.z + b - 0.008], &m);
        }
    }
    let dark = plain([0.10, 0.08, 0.06], 1.0);
    let y = at.y + h * 0.55;
    k.quad_uv([Vec3::new(at.x - a, y, at.z - b), Vec3::new(at.x + a, y, at.z - b), Vec3::new(at.x + a, y, at.z + b), Vec3::new(at.x - a, y, at.z + b)], [[0.0; 2]; 4], Vec3::Y, &dark, [0.6; 4]);
    heap(k, r, at + Vec3::Y * h * 0.86, a - 0.02, b - 0.02, h * 0.25, false);
}

/// An open sack, its rim rolled down, with grain or meal in it.
fn sack(k: &mut Kb, r: &mut R, at: Vec3, a: f32, h: f32) {
    let m = fabric(shade([0.60, 0.51, 0.36], r.range(0.85, 1.08)));
    let e = [1.0, r.range(0.86, 1.0)];
    k.spun(at, &[(a * 0.86, 0.0), (a * 1.02, h * 0.16), (a * 0.98, h * 0.55), (a * 0.88, h * 0.84), (a * 1.0, h * 0.90), (a * 0.97, h), (a * 0.82, h * 0.97)], 11, e, &m);
    let c = r.pick(&[[0.72, 0.60, 0.38], [0.80, 0.76, 0.66], [0.42, 0.27, 0.17], [0.55, 0.45, 0.28]]);
    k.spun(at + Vec3::Y * h, &[(a * 0.84, -h * 0.06), (a * 0.45, h * 0.03), (0.0, h * 0.07)], 11, e, &plain(c, 1.0));
}

fn jar(k: &mut Kb, r: &mut R, at: Vec3, a: f32, h: f32) {
    let c = r.pick(&[[0.44, 0.26, 0.17], [0.30, 0.22, 0.17], [0.52, 0.50, 0.44], [0.30, 0.36, 0.33]]);
    k.spun(at, &[(a * 0.62, 0.0), (a * 0.95, h * 0.35), (a, h * 0.58), (a * 0.80, h * 0.82), (a * 0.52, h * 0.92), (a * 0.62, h), (a * 0.46, h * 0.99), (a * 0.44, h * 0.9), (0.0, h * 0.88)], 11, [1.0; 2], &plain(shade(c, r.range(0.85, 1.1)), 0.45));
}

/// Lengths of cloth, folded and laid on each other.
fn bolts(k: &mut Kb, r: &mut R, at: Vec3, a: f32, b: f32) {
    let mut y = at.y;
    for _ in 0..3 + (r.f() * 3.0) as usize {
        let t = r.range(0.035, 0.06);
        let c = r.pick(&[[0.20, 0.25, 0.36], [0.48, 0.20, 0.16], [0.62, 0.55, 0.42], [0.30, 0.34, 0.25], [0.56, 0.42, 0.22]]);
        let (dx, dz) = (r.range(-0.015, 0.015), r.range(-0.015, 0.015));
        k.soft([at.x - a + dx, y, at.z - b + dz], [at.x + a + dx, y + t, at.z + b + dz], t * 0.45, &fabric(shade(c, 0.95)));
        y += t;
    }
}

/// A cloth over a table of half sizes (a, b): flat on top, hanging in soft folds, a band sewn along its hem.
fn spread(k: &mut Kb, r: &mut R, at: Vec3, a: f32, b: f32, drop: f32) {
    let col = r.pick(&[[0.40, 0.17, 0.14], [0.21, 0.28, 0.36], [0.62, 0.55, 0.42], [0.34, 0.33, 0.24], [0.50, 0.42, 0.30]]);
    let (m, hem) = (fabric(col), fabric(shade(col, 0.62)));
    k.quad_uv([(-a, -b), (a, -b), (a, b), (-a, b)].map(|(x, z)| at + Vec3::new(x, 0.0, z)), [[-a, -b], [a, -b], [a, b], [-a, b]], Vec3::Y, &m, [1.0; 4]);
    let corners = [(-a, -b), (a, -b), (a, b), (-a, b)].map(|(x, z)| at + Vec3::new(x, 0.0, z));
    let phase = r.range(0.0, 9.0);
    let mut run = 0.0;
    for i in 0..4 {
        let (p, q) = (corners[i], corners[(i + 1) % 4]);
        let len = (q - p).length();
        let t = (q - p) / len;
        let n = Vec3::new(t.z, 0.0, -t.x);
        let steps = (len / 0.085).round() as usize;
        // how far the folds stand out at `u`, nothing at the edge of the table, and the lean of the cloth there
        let wave = |u: f32| 0.5 + 0.5 * ((u + run) * 17.0 + phase + 1.6 * ((u + run) * 4.3 + phase).sin()).sin();
        let ends = |u: f32| (u.min(len - u) / 0.10).clamp(0.0, 1.0);
        let out = |u: f32, v: f32| 0.012 + (0.012 + 0.050 * wave(u) * ends(u)) * v;
        // (the hem hangs lower in the middle of a side than anyone would measure)
        let low = |u: f32| drop * (1.0 + 0.05 * ((u + run) * 2.1 + phase).sin() * ends(u));
        let rows = [0.0f32, 0.35, 0.90, 1.0];
        for w in 0..3 {
            for j in 0..steps {
                let uu = [len * j as f32 / steps as f32, len * (j + 1) as f32 / steps as f32];
                let at_ = |u: f32, v: f32| p + t * u + n * if v == 0.0 { 0.0 } else { out(u, v) } - Vec3::Y * low(u) * v;
                let nor = |u: f32, v: f32| {
                    let d = (out((u + 0.01).min(len), v) - out((u - 0.01).max(0.0), v)) / 0.02;
                    (n - t * d + Vec3::Y * 0.12).normalize()
                };
                let (v0, v1) = (rows[w], rows[w + 1]);
                let c = [(uu[0], v0), (uu[1], v0), (uu[1], v1), (uu[0], v1)];
                k.quad_soft(c.map(|(u, v)| at_(u, v)), c.map(|(u, v)| [run + u, low(u) * v]), c.map(|(u, v)| nor(u, v)), if w == 2 { &hem } else { &m });
            }
        }
        run += len;
    }
}

/// One counter with what is sold on it, the middle of its foot at `at`, `a` and `b` half its width and depth (metres).
pub(super) fn counter(k: &mut Kb, r: &mut R, at: Vec3, a: f32, b: f32) {
    let wood = |r: &mut R| Mat::new(M_WOOD, shade([0.40, 0.30, 0.20], r.range(0.78, 1.08))).layer(1);
    let dark = Mat::new(M_WOOD, [0.28, 0.20, 0.14]).layer(1);
    let top = 0.80;
    // boards on two trestles, no two quite alike in length
    let n = (b * 2.0 / 0.2).round().max(2.0) as usize;
    let w = b * 2.0 / n as f32;
    for i in 0..n {
        let z = at.z - b + w * i as f32;
        let e = [r.range(-0.03, 0.02), r.range(-0.02, 0.03)];
        let m = wood(r);
        cuboid(k, [at.x - a + e[0], at.x + a + e[1]], [at.y + top - 0.035, at.y + top + r.range(-0.002, 0.003)], [z + 0.003, z + w - 0.003], &m);
    }
    for s in [-1.0f32, 1.0] {
        let x = at.x + s * (a - 0.24);
        cuboid(k, [x - 0.04, x + 0.04], [at.y + top - 0.115, at.y + top - 0.035], [at.z - b + 0.06, at.z + b - 0.06], &dark);
        for q in [-1.0f32, 1.0] {
            k.beam(Vec3::new(x, at.y, at.z + q * (b - 0.06)), Vec3::new(x, at.y + top - 0.10, at.z + q * (b - 0.22)), Vec3::X, 0.055, 0.055, &dark);
        }
        cuboid(k, [x - 0.02, x + 0.02], [at.y + 0.26, at.y + 0.31], [at.z - b + 0.12, at.z + b - 0.12], &dark);
    }
    let covered = r.chance(0.55);
    let y = if covered {
        let drop = r.range(0.28, 0.58);
        spread(k, r, at + Vec3::Y * (top + 0.008), a + 0.035, b + 0.005, drop);
        top + 0.010
    } else {
        top + 0.003
    };
    // goods side by side along the counter, two deep
    let trade = (r.f() * 4.0) as usize;
    let slots = (a * 2.0 / 0.40).floor().max(1.0) as usize;
    for i in 0..slots {
        for row in 0..2 {
            if r.chance(0.12) {
                continue; // sold
            }
            let p = at + Vec3::new(-a + a * 2.0 * (i as f32 + 0.5) / slots as f32 + r.range(-0.015, 0.015), y, (row as f32 - 0.5) * b * 0.95 + r.range(-0.02, 0.02));
            match (trade, (r.f() * 3.0) as usize) {
                (0, 0 | 1) | (3, 0) => basket(k, r, p, 0.165, 0.13),
                (0, _) => crate_(k, r, p, 0.175, 0.17, 0.12),
                (1, 0) | (3, 1) => sack(k, r, p, 0.150, 0.24),
                (1, _) => { let h = r.range(0.20, 0.34); jar(k, r, p, 0.105, h) }
                (2, _) => bolts(k, r, p, 0.175, 0.18),
                _ => { let h = r.range(0.16, 0.26); jar(k, r, p, 0.09, h) }
            }
        }
    }
    // what waits under it and beside it
    if !covered || r.chance(0.4) {
        crate_(k, r, at + Vec3::new(-0.18, 0.0, 0.0), 0.24, 0.18, 0.22);
    }
    let side = if r.chance(0.5) { -1.0 } else { 1.0 };
    let p = at + Vec3::new(side * (a + 0.30), 0.0, r.range(-0.2, 0.2));
    if r.chance(0.7) {
        sack(k, r, p, 0.21, 0.48);
    } else {
        basket(k, r, p, 0.22, 0.30);
    }
}
