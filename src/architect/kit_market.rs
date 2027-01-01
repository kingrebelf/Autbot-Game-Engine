//! What stands on a market: board tables on trestles, cloths with a hem, baskets, sacks, crates and what is sold out of them.

use super::*;
use crate::architect::furniture::{fabric, plain, shade};

/// Things that lie in a basket or a crate: their colour, their half width and how round they are.
const HEAPS: [([f32; 3], f32, f32); 7] = [
    ([0.50, 0.21, 0.15], 0.042, 0.85), // apples
    ([0.57, 0.41, 0.23], 0.038, 0.80), // onions
    ([0.62, 0.38, 0.20], 0.040, 0.80), // persimmons
    ([0.40, 0.46, 0.29], 0.085, 0.75), // cabbages
    ([0.76, 0.72, 0.60], 0.055, 0.70), // turnips
    ([0.50, 0.38, 0.25], 0.045, 0.65), // roots
    ([0.80, 0.76, 0.68], 0.034, 1.10), // eggs
];

/// A heap in a round or a square rim of half sizes (a, b), its highest things `up` over `at`.
fn heap(k: &mut Kb, r: &mut R, at: Vec3, a: f32, b: f32, up: f32, round: bool, sides: usize) {
    let (col, size, flat) = r.pick(&HEAPS);
    let n = ((a * b * 3.2 / (size * size)) as usize).clamp(4, 9);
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
        let m = plain(shade(col, r.range(0.82, 1.12)), 0.62);
        if sides > 14 {
            k.spun(p, &[(s, -s * flat * 0.1), (s * 0.93, s * flat * 0.36), (s * 0.66, s * flat * 0.75), (s * 0.30, s * flat * 0.96), (0.0, s * flat * 0.94)], 9, [1.0; 2], &m);
        } else {
            k.spun(p, &[(s, -s * flat * 0.15), (s * 0.74, s * flat * 0.62), (0.0, s * flat)], 5, [1.0; 2], &m);
        }
    }
}

fn basket(k: &mut Kb, r: &mut R, at: Vec3, a: f32, h: f32, n: usize) {
    let m = plain(shade([0.45, 0.375, 0.27], r.range(0.8, 1.1)), 0.95);
    k.spun(at, &[(a * 0.80, 0.0), (a * 0.91, h * 0.44), (a * 0.88, h * 0.48), (a * 1.03, h * 0.93), (a * 0.88, h * 0.86)], (n * 3 / 4).max(9), [1.0; 2], &m);
    // (what lies deeper, dark between the things on top)
    k.spun(at + Vec3::Y * h * 0.78, &[(a * 0.90, 0.0), (0.0, 0.002)], (n * 3 / 4).max(9), [1.0; 2], &plain([0.12, 0.09, 0.06], 1.0));
    heap(k, r, at + Vec3::Y * h * 0.88, a * 0.90, a * 0.90, h * 0.35, true, n);
}

/// A crate of thin boards with gaps between them.
fn crate_(k: &mut Kb, r: &mut R, at: Vec3, a: f32, b: f32, h: f32, n: usize) {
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
    heap(k, r, at + Vec3::Y * h * 0.86, a - 0.02, b - 0.02, h * 0.25, false, n);
}

/// An open sack, its rim rolled down, with grain or meal in it: it sags to one side, bulges between the folds that run down
/// from its neck and has two corners at its foot. `n` = sides.
fn sack(k: &mut Kb, r: &mut R, at: Vec3, a: f32, h: f32, n: usize) {
    use std::f32::consts::TAU;
    let m = fabric(shade([0.52, 0.46, 0.36], r.range(0.85, 1.08)));
    let (lean, turn, seam) = (r.range(0.03, 0.10) * a, r.range(0.0, TAU), r.range(0.0, TAU));
    let folds = 4.0 + (r.f() * 3.0).floor();
    // foot, belly, neck, and the roll of the rim: out, up and in again
    const PROF: [(f32, f32); 8] = [(0.80, 0.0), (1.02, 0.12), (1.05, 0.38), (0.96, 0.68), (0.89, 0.83), (1.02, 0.89), (1.00, 0.97), (0.88, 0.98)];
    let spot = |t: f32, j: usize| {
        let (x, y) = PROF[j];
        // (folds deepest at the neck, a belly that is no circle, the sewn corners at the foot)
        let deep = [0.0, 0.01, 0.025, 0.045, 0.055, 0.030, 0.020, 0.015][j];
        let fold = -deep * (1.0 - (t * folds + turn).sin().abs());
        let belly = if (1..5).contains(&j) { 0.045 * (2.0 * t + seam).sin() + 0.03 * (3.0 * t + turn).sin() } else { 0.0 };
        let corner = if j < 2 { 0.10 * (2.0 * (t - seam)).cos().max(0.0).powi(4) } else { 0.0 };
        let q = a * (x + fold + belly + corner);
        let dip = if j > 4 { 0.03 * h * (2.0 * t + turn).sin() } else { 0.0 };
        at + Vec3::new(t.cos() * q + lean * y * turn.cos(), h * y + dip, t.sin() * q + lean * y * turn.sin())
    };
    let step = TAU / n as f32;
    let rows: &[usize] = if n > 14 { &[0, 1, 2, 3, 4, 5, 6, 7] } else { &[0, 1, 3, 4, 5, 7] };
    let nor = |t: f32, j: usize| {
        let along = spot(t + 0.08, j) - spot(t - 0.08, j);
        let up = spot(t, (j + 1).min(7)) - spot(t, j.max(1) - 1);
        let v = up.cross(along).normalize_or(Vec3::Y);
        let out = if j == 7 { Vec3::Y } else { Vec3::new(t.cos(), 0.0, t.sin()) };
        if v.dot(out) < 0.0 { -v } else { v }
    };
    for i in 0..n {
        let (t, u) = (i as f32 * step, (i + 1) as f32 * step);
        for w in rows.windows(2) {
            let c = [(u, w[0]), (t, w[0]), (t, w[1]), (u, w[1])];
            k.quad_soft(c.map(|(t, j)| spot(t, j)), c.map(|(t, j)| [t * a, PROF[j].1 * h]), c.map(|(t, j)| nor(t, j)), &m);
        }
    }
    let c = r.pick(&[[0.72, 0.60, 0.38], [0.80, 0.76, 0.66], [0.42, 0.27, 0.17], [0.55, 0.45, 0.28]]);
    let lid = at + Vec3::new(lean * turn.cos(), h * 0.95, lean * turn.sin());
    k.spun(lid, &[(a * 1.0, 0.0), (a * 0.60, h * 0.07), (a * 0.25, h * 0.14), (0.0, h * 0.15)], n, [1.0; 2], &plain(c, 1.0));
}

fn jar(k: &mut Kb, r: &mut R, at: Vec3, a: f32, h: f32, n: usize) {
    let c = r.pick(&[[0.40, 0.27, 0.20], [0.30, 0.22, 0.17], [0.52, 0.50, 0.44], [0.30, 0.36, 0.33]]);
// (foot, belly, shoulder, neck and lip, with enough sides to look thrown on a wheel)
    let prof = [(0.58, 0.0), (0.76, 0.12), (0.90, 0.25), (0.98, 0.38), (1.0, 0.50), (0.97, 0.62), (0.88, 0.73), (0.70, 0.83), (0.52, 0.89), (0.55, 0.95), (0.63, 1.0), (0.42, 0.93)];
    // (every other ring of the body will do further off)
    let prof: Vec<(f32, f32)> = prof.iter().enumerate().filter(|(i, _)| n > 14 || i % 2 == 0 || *i == 11).map(|(_, (x, y))| (a * x, h * y)).collect();
    k.spun(at, &prof, n, [1.0; 2], &plain(shade(c, r.range(0.85, 1.1)), 0.45));
    k.spun(at + Vec3::Y * h * 0.91, &[(a * 0.47, 0.0), (0.0, 0.001)], 5, [1.0; 2], &plain([0.05, 0.04, 0.03], 1.0));
}

/// Lengths of cloth, folded and laid on each other.
fn bolts(k: &mut Kb, r: &mut R, at: Vec3, a: f32, b: f32) {
    let mut y = at.y;
    for _ in 0..3 + (r.f() * 2.0) as usize {
        let t = r.range(0.035, 0.06);
        let c = r.pick(&[[0.21, 0.25, 0.33], [0.36, 0.21, 0.18], [0.60, 0.55, 0.46], [0.30, 0.32, 0.27], [0.45, 0.37, 0.26], [0.42, 0.40, 0.37]]);
        let (dx, dz) = (r.range(-0.015, 0.015), r.range(-0.015, 0.015));
        k.eased(Vec3::new(at.x + dx, y + t * 0.5, at.z + dz), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(a, t * 0.5, b), 0.013, &fabric(shade(c, 0.95)));
        y += t;
    }
}

/// A cloth over a table of half sizes (a, b): flat on top, hanging in soft folds, a band sewn along its hem.
fn spread(k: &mut Kb, r: &mut R, at: Vec3, a: f32, b: f32, drop: f32) {
    let col = r.pick(&[[0.34, 0.20, 0.17], [0.23, 0.28, 0.34], [0.60, 0.55, 0.46], [0.33, 0.33, 0.27], [0.47, 0.41, 0.32]]);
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
        let steps = (len / 0.13).round() as usize;
        // how far the folds stand out at `u`, nothing at the edge of the table, and the lean of the cloth there
        let wave = |u: f32| 0.5 + 0.5 * ((u + run) * 17.0 + phase + 1.6 * ((u + run) * 4.3 + phase).sin()).sin();
        let ends = |u: f32| (u.min(len - u) / 0.10).clamp(0.0, 1.0);
        let out = |u: f32, v: f32| 0.012 + (0.012 + 0.050 * wave(u) * ends(u)) * v;
        // (the hem hangs lower in the middle of a side than anyone would measure)
        let low = |u: f32| drop * (1.0 + 0.05 * ((u + run) * 2.1 + phase).sin() * ends(u));
        let rows = [0.0f32, 0.90, 1.0];
        for w in 0..2 {
            for j in 0..steps {
                let uu = [len * j as f32 / steps as f32, len * (j + 1) as f32 / steps as f32];
                // (at a corner of the table the two sides stand out as far as each other, and meet)
                let at_ = |u: f32, v: f32| {
                    let o = if v == 0.0 { 0.0 } else { out(u, v) };
                    let turn = if u < 1e-3 { -o } else if u > len - 1e-3 { o } else { 0.0 };
                    p + t * (u + turn) + n * o - Vec3::Y * low(u) * v
                };
                let nor = |u: f32, v: f32| {
                    let d = (out((u + 0.01).min(len), v) - out((u - 0.01).max(0.0), v)) / 0.02;
                    (n - t * d + Vec3::Y * 0.12).normalize()
                };
                let (v0, v1) = (rows[w], rows[w + 1]);
                let c = [(uu[0], v0), (uu[1], v0), (uu[1], v1), (uu[0], v1)];
                k.quad_soft(c.map(|(u, v)| at_(u, v)), c.map(|(u, v)| [run + u, low(u) * v]), c.map(|(u, v)| nor(u, v)), if w == 1 { &hem } else { &m });
            }
        }
        run += len;
    }
}

/// One thing for sale on a counter: trade 0 = a greengrocer, 1 = a potter and grain seller, 2 = a draper, 3 = a bit of all.
/// `n` = sides of its round things.
fn goods(k: &mut Kb, r: &mut R, p: Vec3, trade: usize, n: usize) {
    match (trade, (r.f() * 3.0) as usize) {
        (0, 0) | (3, 0) => basket(k, r, p, 0.165, 0.13, n),
        (0, 1) => crate_(k, r, p, 0.175, 0.17, 0.12, n),
        (0, _) | (1, 0) | (3, 1) => sack(k, r, p, 0.150, 0.24, n),
        (1, _) => { let h = r.range(0.20, 0.34); jar(k, r, p, 0.105, h, n) }
        (2, _) => bolts(k, r, p, 0.175, 0.18),
        _ => { let h = r.range(0.16, 0.26); jar(k, r, p, 0.09, h, n) }
    }
}

/// The stock of an open shop: on its counters (`tops`) and on shelves (`shelves`, 0.28 m deep, 0.41 m clear) behind them.
/// Each is a line from one end to the other, in the middle of the board. `deals_in` is the trade on the sign, "" = any.
pub(in crate::architect) fn stock(k: &mut Kb, r: &mut R, deals_in: &str, tops: &[[Vec3; 2]], shelves: &[[Vec3; 2]]) {
    let any = (r.f() * 4.0) as usize;
    let trade = match deals_in {
        "greengrocer" | "grocer" | "bakery" | "butcher" | "fishmonger" | "cheesemonger" | "basket_maker" => 0,
        "potter" | "apothecary" | "taberna_wine" | "wine_shop" | "thermopolium" | "cookshop" | "wine_bar" => 1,
        "draper" | "clothier" | "tailor" | "weaver" | "fuller" => 2,
        "" => any,
        _ => 3,
    };
    let along = |l: &[Vec3; 2], step: f32| {
        let (d, n) = (l[1] - l[0], ((l[1] - l[0]).length() / step).floor().max(1.0) as usize);
        let from = l[0];
        (0..n).map(move |i| from + d * ((i as f32 + 0.5) / n as f32))
    };
    for l in tops {
        for p in along(l, 0.40) {
            if r.chance(0.80) {
                goods(k, r, p, trade, if shelves.is_empty() { 9 } else { 22 });
            }
        }
    }
    for l in shelves {
        // (a shelf holds one kind of thing, with gaps where some were sold)
        let cloth = trade == 2 || (trade == 3 && r.chance(0.3));
        let food = trade == 0 && r.chance(0.6);
        for p in along(l, if cloth { 0.40 } else if food { 0.34 } else { 0.25 }) {
            if r.chance(0.18) {
                continue;
            }
            if cloth {
                bolts(k, r, p, 0.17, 0.125);
            } else if food {
                basket(k, r, p, 0.125, 0.11, 14);
            } else {
                let (a, h) = (r.range(0.075, 0.110), r.range(0.15, 0.32));
                jar(k, r, p, a, h, 14);
            }
        }
    }
}

/// One counter with what is sold on it, the middle of its foot at `at`, `a` and `b` half its width and depth (metres).
/// `beside`: there is room for a sack or a basket next to it.
pub(in crate::architect) fn counter(k: &mut Kb, r: &mut R, at: Vec3, a: f32, b: f32, beside: bool) {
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
            if r.chance(0.20) {
                continue; // sold
            }
            let p = at + Vec3::new(-a + a * 2.0 * (i as f32 + 0.5) / slots as f32 + r.range(-0.015, 0.015), y, (row as f32 - 0.5) * b * 0.95 + r.range(-0.02, 0.02));
            goods(k, r, p, trade, 9);
        }
    }
    // what waits under it and beside it
    if !covered || r.chance(0.25) {
        crate_(k, r, at + Vec3::new(-0.18, 0.0, 0.0), 0.24, 0.18, 0.22, 12);
    }
    if !beside {
        return;
    }
    let side = if r.chance(0.5) { -1.0 } else { 1.0 };
    let p = at + Vec3::new(side * (a + 0.30), 0.0, r.range(-0.2, 0.2));
    if r.chance(0.7) {
        sack(k, r, p, 0.21, 0.48, 10);
    } else {
        basket(k, r, p, 0.22, 0.30, 12);
    }
}

/// The roof of a stall: lengths of cloth in two colours sewn together, hanging through a little between its poles, with a
/// strip that falls over the front. `x` and `z` are its edges, `y` its height at the front and at the back.
pub(in crate::architect) fn canopy(k: &mut Kb, r: &mut R, x: [f32; 2], z: [f32; 2], y: [f32; 2]) {
    let c = r.pick(&[[0.44, 0.20, 0.17], [0.24, 0.31, 0.40], [0.56, 0.47, 0.30], [0.29, 0.37, 0.29]]);
    let (one, two) = (fabric(c), fabric([0.70, 0.67, 0.60]));
    let n = 6;
    let at = |i: usize, j: usize| {
        let (u, v) = (i as f32 / n as f32, j as f32 / 4.0);
        let sag = 0.07 * 4.0 * v * (1.0 - v) + 0.025 * (u * 23.0 + v * 5.0).sin() * v * (1.0 - v) * 4.0;
        Vec3::new(x[0] + (x[1] - x[0]) * u, y[0] + (y[1] - y[0]) * v - sag, z[0] + (z[1] - z[0]) * v)
    };
    for i in 0..n {
        let m = if i % 2 == 0 { &one } else { &two };
        for j in 0..4 {
            let q = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            let uv = q.map(|p| [p.x, p.z]);
            let up = (q[3] - q[0]).cross(q[1] - q[0]).normalize_or(Vec3::Y);
            let up = if up.y < 0.0 { -up } else { up };
            k.quad_uv(q, uv, up, m, [1.0; 4]);
            k.quad_uv(q.map(|p| p - Vec3::Y * 0.006), uv, -up, m, [0.7; 4]);
        }
        let (p, q) = (at(i, 0), at(i + 1, 0));
        let hang = |v: Vec3, w: f32| v + Vec3::new(0.0, -0.17 - 0.012 * (v.x * 9.0).sin(), w);
        let v = [p, q, hang(q, -0.015), hang(p, -0.015)];
        let uv = v.map(|p| [p.x, p.y]);
        k.quad_uv(v, uv, -Vec3::Z, m, [1.0; 4]);
        k.quad_uv(v.map(|p| p + Vec3::Z * 0.006), uv, Vec3::Z, m, [0.7; 4]);
    }
}
