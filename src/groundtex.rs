//! Procedural forest-floor textures (tileable), generated at startup.
//!
//! One texture array, A = albedo rgb + height, B = normal.xy + roughness + AO.
//! Layers: leaf litter, needle litter, soil, moss, grass turf, pebbles, rock, sand.
//! The litter layers are built by stamping thousands of individual leaves,
//! needles and twigs (the same shape functions as the canopy leaf atlas) with a
//! height order, so the result has real overlap, shadowed gaps and relief.

use crate::treegen::Rng;
use crate::vegtex::*;
use glam::{Vec2, Vec3};
use rayon::prelude::*;

pub const GROUND_LITTER: u32 = 0;
pub const GROUND_NEEDLES: u32 = 1;
pub const GROUND_SOIL: u32 = 2;
pub const GROUND_MOSS: u32 = 3;
pub const GROUND_TURF: u32 = 4;
pub const GROUND_PEBBLES: u32 = 5;
pub const GROUND_ROCK: u32 = 6;
pub const GROUND_SAND: u32 = 7;

fn mix3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn soil_color(u: f32, v: f32, s: u32) -> (Vec3, f32) {
    let big = pfbm(u, v, 4, 4, 4, s) * 0.5 + 0.5;
    let fine = pfbm(u, v, 48, 48, 3, s + 5);
    let (f1, _, id) = pworley(u, v, 60, 60, s + 9);
    let crumb = (1.0 - f1 * 1.6).max(0.0);
    let c = mix3(Vec3::new(0.050, 0.036, 0.024), Vec3::new(0.115, 0.085, 0.056), big * 0.7 + fine * 0.3) * (0.85 + 0.3 * id * crumb);
    (c, 0.05 + 0.05 * big + 0.04 * fine + 0.05 * crumb)
}

/// Finish a stamped canvas into a ground layer (wraps). `relief` scales the bump.
fn finish(cv: Canvas, relief: f32, rough: f32) -> Layer {
    let n = cv.n;
    let detail: Vec<Vec2> = cv.nrm.iter().map(|d| *d * 0.6).collect();
    let rough_v = vec![rough; n * n];
    finish_surface(n, relief, &cv.col, &cv.hgt, &rough_v, Some(&detail))
}

fn base_canvas(n: usize, s: u32, tint: Vec3) -> Canvas {
    let mut cv = Canvas::new(n, true);
    let texels: Vec<(Vec3, f32)> = (0..n * n).into_par_iter().map(|i| soil_color((i % n) as f32 / n as f32, (i / n) as f32 / n as f32, s)).collect();
    for (i, (c, h)) in texels.into_iter().enumerate() {
        cv.col[i] = c * tint;
        cv.hgt[i] = h;
        cv.sd[i] = 1.0;
    }
    cv
}

fn twig_stamp(cv: &mut Canvas, rng: &Rng, len: (f32, f32), r: (f32, f32), h: f32) {
    let nf = cv.n as f32;
    let mut p = Vec2::new(rng.range(0.0, nf), rng.range(0.0, nf));
    let mut a = rng.range(0.0, 6.28);
    let l = nf * rng.range(len.0, len.1);
    let r0 = rng.range(r.0, r.1) * nf / 1024.0;
    let c = mix3(Vec3::new(0.085, 0.060, 0.042), Vec3::new(0.20, 0.17, 0.14), rng.next());
    for s in 0..5 {
        a += rng.range(-0.25, 0.25);
        let q = p + Vec2::new(a.cos(), a.sin()) * l / 5.0;
        let (ra, rb) = (r0 * (1.0 - s as f32 * 0.13), r0 * (1.0 - (s + 1) as f32 * 0.13));
        cv.seg(p, q, ra, rb, c, c * 1.1, 0.0, h + r0 * 0.012);
        if s > 0 && rng.next() < 0.4 {
            let sa = a + rng.range(0.5, 1.0) * if rng.next() > 0.5 { 1.0 } else { -1.0 };
            cv.seg(q, q + Vec2::new(sa.cos(), sa.sin()) * l * 0.25, rb * 0.6, rb * 0.3, c, c, 0.0, h + r0 * 0.008);
        }
        p = q;
    }
}

fn leaf_litter(n: usize) -> Layer {
    let mut cv = base_canvas(n, 500, Vec3::ONE);
    let rng = Rng::new(501);
    let nf = n as f32;
    let palette = [
        Vec3::new(0.30, 0.165, 0.062),
        Vec3::new(0.215, 0.125, 0.055),
        Vec3::new(0.36, 0.245, 0.095),
        Vec3::new(0.125, 0.078, 0.042),
        Vec3::new(0.40, 0.30, 0.135),
        Vec3::new(0.26, 0.11, 0.045),
        Vec3::new(0.17, 0.13, 0.085),
    ];
    let kinds = [LeafKind::Oak, LeafKind::Beech, LeafKind::Beech, LeafKind::Birch, LeafKind::Maple, LeafKind::Oak, LeafKind::Ovate];
    let total = 1500;
    for i in 0..total {
        let k = (rng.next() * kinds.len() as f32) as usize % kinds.len();
        let kind = kinds[k];
        let base_col = palette[(rng.next() * palette.len() as f32) as usize % palette.len()];
        let col = mix3(base_col, palette[(rng.next() * palette.len() as f32) as usize % palette.len()], rng.next() * 0.4);
        let len = nf * match kind {
            LeafKind::Maple => rng.range(0.060, 0.085),
            LeafKind::Birch => rng.range(0.032, 0.045),
            _ => rng.range(0.048, 0.072),
        };
        let st = LeafStyle { kind, col, vein: col * rng.range(0.55, 1.5), fold: rng.range(-0.5, 0.5), veins: if kind == LeafKind::Maple { 0.0 } else { rng.range(6.0, 9.0) } };
        let order = i as f32 / total as f32;
        // older (lower) leaves are darker and more decayed
        let age = 0.55 + 0.6 * order;
        cv.leaf(Vec2::new(rng.range(0.0, nf), rng.range(0.0, nf)), rng.range(0.0, 6.28), len, &st, Vec3::splat(age * rng.range(0.8, 1.15)), 0.2 + order * 0.6 + rng.range(0.0, 0.08), 7000 + i as u32);
        if i % 22 == 0 {
            twig_stamp(&mut cv, &rng, (0.04, 0.2), (2.0, 5.0), 0.25 + order * 0.6);
        }
    }
    finish(cv, 5.0, 0.82)
}

fn needle_litter(n: usize) -> Layer {
    let mut cv = base_canvas(n, 520, Vec3::new(1.05, 0.85, 0.75));
    let rng = Rng::new(521);
    let nf = n as f32;
    let total = 11000;
    for i in 0..total {
        let p = Vec2::new(rng.range(0.0, nf), rng.range(0.0, nf));
        let a = rng.range(0.0, 6.28);
        let l = nf * rng.range(0.022, 0.05);
        let c = mix3(Vec3::new(0.22, 0.12, 0.05), Vec3::new(0.40, 0.28, 0.13), rng.next()) * rng.range(0.6, 1.1);
        let order = i as f32 / total as f32;
        let bend = rng.range(-0.25, 0.25);
        let mid = p + Vec2::new(a.cos(), a.sin()) * l * 0.5;
        let end = mid + Vec2::new((a + bend).cos(), (a + bend).sin()) * l * 0.5;
        let r = nf / 1024.0 * rng.range(1.1, 1.7);
        let h = 0.2 + order * 0.55 + rng.range(0.0, 0.1);
        cv.seg(p, mid, r, r, c, c, 0.0, h);
        cv.seg(mid, end, r, r * 0.6, c, c * 1.1, 0.0, h);
        if i % 260 == 0 {
            twig_stamp(&mut cv, &rng, (0.05, 0.22), (2.0, 5.0), h + 0.05);
        }
        if i % 900 == 0 {
            // bark flakes and cone scales
            let st = LeafStyle { kind: LeafKind::Ovate, col: Vec3::new(0.16, 0.085, 0.05), vein: Vec3::new(0.10, 0.06, 0.04), fold: 0.3, veins: 0.0 };
            for _ in 0..5 {
                cv.leaf(p + Vec2::new(rng.range(-30.0, 30.0), rng.range(-30.0, 30.0)), rng.range(0.0, 6.28), nf * rng.range(0.015, 0.03), &st, Vec3::splat(rng.range(0.7, 1.3)), h + 0.05, i as u32);
            }
        }
    }
    finish(cv, 4.0, 0.85)
}

fn soil(n: usize) -> Layer {
    let mut cv = base_canvas(n, 540, Vec3::splat(1.25));
    let rng = Rng::new(541);
    let nf = n as f32;
    // embedded stones
    for _ in 0..90 {
        let p = Vec2::new(rng.range(0.0, nf), rng.range(0.0, nf));
        let r = nf / 1024.0 * rng.range(3.0, 14.0);
        let c = mix3(Vec3::new(0.13, 0.12, 0.105), Vec3::new(0.24, 0.22, 0.19), rng.next());
        let a = rng.range(0.0, 6.28);
        cv.seg(p, p + Vec2::new(a.cos(), a.sin()) * r * rng.range(0.2, 1.0), r, r * rng.range(0.6, 1.0), c, c * 0.9, 0.0, 0.16 + r / nf * 6.0);
    }
    for _ in 0..90 {
        twig_stamp(&mut cv, &rng, (0.02, 0.1), (1.5, 3.0), 0.2);
    }
    // a few decayed leaves pressed into the dirt
    let st = LeafStyle { kind: LeafKind::Beech, col: Vec3::new(0.12, 0.08, 0.045), vein: Vec3::new(0.08, 0.055, 0.03), fold: 0.1, veins: 8.0 };
    for i in 0..70 {
        cv.leaf(Vec2::new(rng.range(0.0, nf), rng.range(0.0, nf)), rng.range(0.0, 6.28), nf * rng.range(0.04, 0.06), &st, Vec3::splat(rng.range(0.7, 1.2)), 0.17, 9000 + i);
    }
    finish(cv, 5.0, 0.9)
}

fn moss(n: usize) -> Layer {
    let base = moss_surface(n, 34, 560);
    // scatter a few fallen leaves and twigs over the moss carpet
    let mut cv = Canvas::new(n, true);
    for i in 0..n * n {
        cv.col[i] = Vec3::new(base.a[i][0], base.a[i][1], base.a[i][2]);
        cv.hgt[i] = base.a[i][3] * 0.5;
        cv.sd[i] = 1.0;
    }
    let rng = Rng::new(561);
    let nf = n as f32;
    let st = LeafStyle { kind: LeafKind::Beech, col: Vec3::new(0.26, 0.15, 0.06), vein: Vec3::new(0.16, 0.10, 0.05), fold: 0.3, veins: 8.0 };
    for i in 0..55 {
        cv.leaf(Vec2::new(rng.range(0.0, nf), rng.range(0.0, nf)), rng.range(0.0, 6.28), nf * rng.range(0.045, 0.065), &st, Vec3::splat(rng.range(0.7, 1.3)), 0.6, 9500 + i);
    }
    for _ in 0..20 {
        twig_stamp(&mut cv, &rng, (0.04, 0.15), (2.0, 4.0), 0.6);
    }
    finish(cv, 6.0, 0.95)
}

fn turf(n: usize) -> Layer {
    let mut cv = base_canvas(n, 580, Vec3::new(0.9, 1.1, 0.7));
    let rng = Rng::new(581);
    let nf = n as f32;
    let total = 15000;
    for i in 0..total {
        let p = Vec2::new(rng.range(0.0, nf), rng.range(0.0, nf));
        let a = rng.range(0.0, 6.28);
        let l = nf * rng.range(0.025, 0.07);
        let dry = rng.next();
        let mut c = mix3(Vec3::new(0.040, 0.085, 0.018), Vec3::new(0.105, 0.165, 0.038), rng.next());
        if dry > 0.86 {
            c = mix3(Vec3::new(0.26, 0.22, 0.10), Vec3::new(0.33, 0.29, 0.15), rng.next());
        }
        let order = i as f32 / total as f32;
        let r = nf / 1024.0 * rng.range(1.6, 2.8);
        let bend = rng.range(-0.5, 0.5);
        let mid = p + Vec2::new(a.cos(), a.sin()) * l * 0.5;
        let end = mid + Vec2::new((a + bend).cos(), (a + bend).sin()) * l * 0.5;
        let h = 0.15 + order * 0.7;
        cv.seg(p, mid, r, r * 0.8, c * 0.7, c, 0.0, h);
        cv.seg(mid, end, r * 0.8, r * 0.3, c, c * 1.25, 0.0, h + 0.04);
    }
    finish(cv, 4.0, 0.8)
}

fn pebbles(n: usize) -> Layer {
    surface(n, 9.0, |u, v| {
        let warp = pfbm(u, v, 8, 8, 2, 603) * 0.012;
        let fine = pfbm(u, v, 64, 64, 3, 602);
        // three sizes of rounded stones; the largest that covers a texel wins
        let mut stone = 0.0f32;
        let mut hgt = 0.0f32;
        let mut sid = 0.0f32;
        for (cells, thr, seed, sz) in [(34, 0.0f32, 610u32, 0.35f32), (15, 0.35, 611, 0.6), (6, 0.6, 612, 1.0)] {
            let (f1, _, id) = pworley(u + warp, v - warp, cells, cells, seed);
            let rad = 0.30 + 0.16 * ((id * 13.7) % 1.0);
            let k = 1.0 - smoothstep01((f1 - rad + 0.07) / 0.07);
            if id >= thr && k > 0.0 {
                stone = stone.max(k);
                hgt = hgt.max(k * sz * (1.0 - (f1 / rad) * (f1 / rad) * 0.7).max(0.0));
                sid = (id * 7.3) % 1.0;
            }
        }
        let tones = [Vec3::new(0.27, 0.265, 0.25), Vec3::new(0.33, 0.30, 0.25), Vec3::new(0.19, 0.19, 0.195), Vec3::new(0.38, 0.365, 0.34), Vec3::new(0.27, 0.22, 0.18)];
        let c = tones[(sid * 4.99) as usize] * (0.85 + 0.3 * fine);
        let (g1, _, gid) = pworley(u, v, 90, 90, 613);
        let grit = mix3(Vec3::new(0.10, 0.085, 0.065), Vec3::new(0.24, 0.21, 0.17), gid) * (0.8 + 0.4 * (1.0 - g1));
        (mix3(grit, c, stone), (0.08 + (1.0 - g1) * 0.06 + hgt * 0.85).clamp(0.0, 1.0), 0.6 + 0.3 * (1.0 - stone))
    })
}

fn smoothstep01(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn rock(n: usize) -> Layer {
    surface(n, 8.0, |u, v| {
        let big = pfbm(u, v, 3, 3, 6, 620);
        let mid = pfbm(u, v, 14, 14, 4, 621);
        let speck = pfbm(u, v, 160, 160, 2, 622);
        let (f1, f2, id) = pworley(u + mid * 0.03, v + big * 0.03, 5, 5, 623);
        let crack = 1.0 - smoothstep01((f2 - f1) / 0.03);
        let (g1, g2, _) = pworley(u + big * 0.04, v + mid * 0.02, 13, 13, 624);
        let crack2 = 1.0 - smoothstep01((g2 - g1) / 0.025);
        let strata = pfbm(u * 0.4 + big * 0.15, v, 2, 30, 3, 625);
        let mut c = mix3(Vec3::new(0.21, 0.205, 0.20), Vec3::new(0.39, 0.375, 0.35), big * 0.5 + 0.5 + mid * 0.25);
        c = mix3(c, Vec3::new(0.32, 0.27, 0.21), smoothstep01((strata - 0.1) / 0.5) * 0.4);
        c *= 0.9 + 0.2 * speck + (id - 0.5) * 0.14;
        c = mix3(c, Vec3::new(0.05, 0.045, 0.04), (crack + crack2 * 0.6).min(1.0) * 0.85);
        let lich = pworley(u + mid * 0.015, v + big * 0.015, 12, 12, 626);
        let spot = (1.0 - smoothstep01((lich.0 + mid * 0.1 - 0.04) / (0.4 * lich.2).max(0.02))) * smoothstep01((lich.2 - 0.55) / 0.15) * smoothstep01((big + 0.2) / 0.5);
        c = mix3(c, mix3(Vec3::new(0.38, 0.41, 0.32), Vec3::new(0.42, 0.31, 0.10), if lich.2 > 0.93 { 1.0 } else { 0.0 }), spot * 0.55);
        let h = (0.5 + big * 0.22 + mid * 0.15 + speck * 0.03 - crack * 0.45 - crack2 * 0.22 + strata * 0.06).clamp(0.0, 1.0);
        (c, h, 0.75)
    })
}

fn sand(n: usize) -> Layer {
    surface(n, 4.0, |u, v| {
        let big = pfbm(u, v, 4, 4, 4, 640) * 0.5 + 0.5;
        let ripple = (pfbm(u + big * 0.08, v, 3, 26, 2, 641) * 6.0).sin() * 0.5 + 0.5;
        let grain = pfbm(u, v, 200, 200, 2, 642);
        let (f1, _, id) = pworley(u, v, 40, 40, 643);
        let peb = (1.0 - smoothstep01((f1 - 0.08) / 0.1)) * if id > 0.8 { 1.0 } else { 0.0 };
        let mut c = mix3(Vec3::new(0.27, 0.235, 0.165), Vec3::new(0.38, 0.34, 0.25), big * 0.6 + ripple * 0.2) * (0.92 + 0.16 * grain);
        c = mix3(c, mix3(Vec3::new(0.22, 0.21, 0.20), Vec3::new(0.40, 0.36, 0.30), id * 5.0 % 1.0), peb);
        (c, (0.3 + ripple * 0.12 + big * 0.1 + grain * 0.03 + peb * 0.4).clamp(0.0, 1.0), 0.8 - 0.2 * peb)
    })
}

pub fn build_ground(n: usize) -> Vec<Layer> {
    let jobs: Vec<Box<dyn Fn() -> Layer + Send + Sync>> = vec![
        Box::new(move || leaf_litter(n)),
        Box::new(move || needle_litter(n)),
        Box::new(move || soil(n)),
        Box::new(move || moss(n)),
        Box::new(move || turf(n)),
        Box::new(move || pebbles(n)),
        Box::new(move || rock(n)),
        Box::new(move || sand(n)),
    ];
    jobs.par_iter().map(|j| j()).collect()
}
