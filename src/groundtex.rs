//! Procedural forest-floor textures (tileable), generated at startup.
//!
//! One texture array, A = albedo rgb + height, B = normal.xy + roughness + AO.
//! Layers: leaf litter, needle litter, soil, moss, grass turf, pebbles, rock, sand.
//! The litter layers are built by stamping thousands of individual leaves,
//! needles and twigs (the same shape functions as the canopy leaf atlas) with a
//! height order, so the result has real overlap, shadowed gaps and relief.

use crate::noise::hashf;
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

/// The relief rule for the ground (the same rule as `vegtex::SURF_RELIEF_M` for bark): how deep each
/// layer really is, in metres, and where its heights lie in the alpha of its first texture (lowest,
/// highest: the layers are stamped, not normalised, and other blends read those raw heights). Within
/// about 8 m the terrain shader traces the view ray through this height field (parallax, the layer's own
/// shadow towards the sun, darker cavities); it fades out by 15 m. The top of the relief is the mesh
/// surface, so whatever stands on the mesh still stands on the ground.
/// `ground_relief()` in shaders/terrain.wgsl holds the same numbers (checked by a test).
#[cfg_attr(not(test), allow(dead_code))]
pub const GROUND_RELIEF: [[f32; 3]; 8] = [
    [0.012, 0.11, 0.45], // leaf litter: leaves and twigs lying on one another
    [0.008, 0.06, 0.79], // needle carpet
    [0.015, 0.13, 0.36], // bare soil, dry mud: crumbs and clods
    [0.020, 0.18, 0.44], // moss cushions
    [0.004, 0.08, 0.86], // turf: the soil between the blades is nearly flat
    [0.035, 0.10, 0.91], // scree and gravel: stones standing proud
    [0.050, 0.07, 0.69], // bedrock: blocks with open joints
    [0.006, 0.32, 0.40], // sand
];
/// Depth of the sun cracks in dry mud, which the shader draws by rule (`MUD_CRACK_M` in terrain.wgsl).
#[cfg_attr(not(test), allow(dead_code))]
pub const MUD_CRACK_M: f32 = 0.015;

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

/// Shapes of fallen leaves, as half-width (in leaf lengths) at `t` along the midrib.
#[derive(Clone, Copy, PartialEq)]
enum Fallen {
    Beech,
    Oak,
    Birch,
    Maple,
    /// a torn piece of any leaf
    Scrap,
}

fn fallen_width(kind: Fallen, t: f32, y: f32) -> f32 {
    if !(0.0..=1.0).contains(&t) {
        return -1.0;
    }
    let arch = (4.0 * t * (1.0 - t)).max(0.0);
    match kind {
        Fallen::Beech => 0.27 * arch.powf(0.62) * (1.08 - 0.3 * t) * (1.0 + 0.035 * (t * 46.0).sin()),
        Fallen::Birch => 0.34 * arch.powf(0.8) * (1.45 - 1.0 * t).min(1.15) * (1.0 + 0.06 * (t * 60.0).sin()),
        Fallen::Oak => {
            // rounded lobes, deeper towards the middle of the leaf
            let lobe = (t * std::f32::consts::PI * 4.5).sin().abs();
            0.25 * arch.powf(0.45) * (0.55 + 0.45 * lobe.powf(0.6)) * (0.8 + 0.4 * t)
        }
        Fallen::Maple => {
            // palmate: five pointed lobes around a centre at t = 0.42
            let (dx, dy) = (t - 0.42, y.abs());
            let ang = dy.atan2(dx);
            let lobes = (ang * 2.5).cos().abs().powf(2.2) * (1.0 + 0.10 * (ang * 17.0).cos());
            let r = 0.20 + 0.37 * lobes;
            // inside when the radius is below r: express as a width at this t
            let rr = r * r - dx * dx;
            if rr > 0.0 { rr.sqrt() } else { -1.0 }
        }
        Fallen::Scrap => 0.36 * arch.powf(0.35),
    }
}

/// How one fallen leaf lies: stamped onto `cv` on top of what is already there.
struct LeafLie {
    kind: Fallen,
    col: Vec3,
    /// edges curled up (+) or down (-), in height units
    curl: f32,
    twist: f32,
    /// 0 = whole, 1 = skeletonised
    decay: f32,
    /// height added above whatever it lands on
    thick: f32,
    seed: u32,
}

/// Stamp one fallen leaf centred at `c` (pixels). It drapes over what lies below:
/// its base height is taken from the canvas under it, so heaps build up and every
/// leaf edge is a real step in the height field (normals and cavity AO follow).
fn stamp_leaf(cv: &mut Canvas, c: Vec2, ang: f32, len: f32, l: &LeafLie) {
    let n = cv.n as i32;
    let nf = cv.n as f32;
    let (sn, cs) = ang.sin_cos();
    let ax = Vec2::new(cs, sn);
    let ay = Vec2::new(-sn, cs);
    let at = |cv: &Canvas, p: Vec2| cv.hgt[((p.y.floor() as i32).rem_euclid(n) * n + (p.x.floor() as i32).rem_euclid(n)) as usize];
    let mut hmax = 0.0f32;
    let mut hsum = 0.0;
    for (ox, oy) in [(0.0, 0.0), (0.3, 0.0), (-0.3, 0.0), (0.0, 0.14), (0.0, -0.14)] {
        let h = at(cv, c + ax * ox * len + ay * oy * len);
        hmax = hmax.max(h);
        hsum += h;
    }
    let h0 = (hmax * 0.55 + hsum / 5.0 * 0.45 + l.thick).min(0.86);
    let ext = (len * 0.62).ceil() as i32 + 2;
    let hs = |k: u32| hashf(l.seed as i32, k as i32, 91);
    let phase = hs(1) * 6.28;
    let nveins = 5.0 + (hs(2) * 4.0).floor();
    let blotch_seed = l.seed.wrapping_mul(31) % 4000;
    let ripple = 0.012 + 0.03 * hs(3);
    for py in (c.y as i32 - ext)..=(c.y as i32 + ext) {
        for px in (c.x as i32 - ext)..=(c.x as i32 + ext) {
            let p = Vec2::new(px as f32 + 0.5, py as f32 + 0.5) - c;
            let t = p.dot(ax) / len + 0.5;
            let y = p.dot(ay) / len;
            let mut w = fallen_width(l.kind, t, y);
            if w <= 0.0 {
                continue;
            }
            let (u, v) = (px.rem_euclid(n) as f32 / nf, py.rem_euclid(n) as f32 / nf);
            let tear = pfbm(u, v, 72, 72, 2, 300 + blotch_seed);
            let fine = pfbm(u, v, 210, 210, 2, 900 + blotch_seed);
            // ragged, nibbled margin; old leaves lose whole bays
            w *= 1.0 - (0.10 + 0.55 * l.decay) * smoothstep01(tear * 2.2 + 0.25) - 0.04 * fine;
            let d = (w - y.abs()) * len;
            let mut cov = (d + 0.5).clamp(0.0, 1.0);
            if l.decay > 0.25 && pfbm(u, v, 110, 110, 2, 500 + blotch_seed) > 0.62 - 0.45 * l.decay {
                cov = 0.0; // holes rotted or eaten through the blade
            }
            if cov <= 0.0 {
                continue;
            }
            let rel = (y.abs() / w.max(1e-3)).min(1.0);
            let side = if y < 0.0 { -1.0 } else { 1.0 };
            // lie of the blade: cupped across, twisted along, gently rippled
            let h = h0 + l.curl * rel * rel + l.twist * (t - 0.5) * side * rel + ripple * (t * 11.0 + phase + side).sin() * rel - 0.012 * (1.0 - rel).powi(4);
            let big = pfbm(u, v, 20, 20, 2, 100 + blotch_seed);
            let mut col = l.col * (0.84 + 0.30 * big + 0.10 * fine);
            // faint lateral veins and midrib, slightly paler than the blade
            let vn = ((t * nveins - rel * 1.3) * std::f32::consts::PI).sin().abs();
            col *= 1.0 + 0.10 * (1.0 - smoothstep01(vn * 5.0)) * (1.0 - l.decay) + 0.14 * (1.0 - smoothstep01(y.abs() * len / 1.2));
            // decay: dark wet blotches spreading from the margin
            let rot = smoothstep01((big * 1.4 + rel * 0.5 + l.decay * 1.3 - 0.75) * 2.0);
            col = col.lerp(Vec3::new(0.050, 0.036, 0.026), rot * 0.75);
            col *= 1.0 - 0.16 * smoothstep01((rel - 0.8) * 5.0);
            let i = (py.rem_euclid(n) * n + px.rem_euclid(n)) as usize;
            cv.col[i] = cv.col[i].lerp(col, cov);
            cv.hgt[i] += (h.clamp(0.0, 1.0) - cv.hgt[i]) * cov;
            cv.nrm[i] *= 1.0 - cov;
            cv.sd[i] = 1.0;
        }
    }
    // petiole
    if l.kind != Fallen::Scrap && l.decay < 0.6 {
        let a = c - ax * len * 0.5;
        let b = a - (ax + ay * (hs(4) - 0.5) * 0.8) * len * 0.16;
        cv.seg(a, b, 0.9, 0.6, l.col * 0.7, l.col * 0.55, 0.0, h0);
    }
}

/// Dull browns of a year-old broadleaf litter layer (linear albedo). Fresh,
/// bright leaves are the exception; most of the floor is grey-brown and damp.
const LITTER_TONES: [Vec3; 8] = [
    Vec3::new(0.215, 0.125, 0.060),
    Vec3::new(0.175, 0.105, 0.055),
    Vec3::new(0.150, 0.100, 0.062),
    Vec3::new(0.120, 0.085, 0.058),
    Vec3::new(0.250, 0.165, 0.080),
    Vec3::new(0.095, 0.066, 0.045),
    Vec3::new(0.200, 0.095, 0.045),
    Vec3::new(0.300, 0.215, 0.115),
];

fn litter_tone(rng: &Rng, age: f32) -> Vec3 {
    // old leaves come from the dark end of the palette
    let k = (rng.next() * rng.next().powf(0.5 + age) * LITTER_TONES.len() as f32) as usize % LITTER_TONES.len();
    let j = (rng.next() * 6.0) as usize;
    let c = LITTER_TONES[k].lerp(LITTER_TONES[j], rng.next() * 0.35);
    let grey = c.dot(Vec3::new(0.3, 0.6, 0.1));
    // weathering bleaches the pigment out towards grey-brown
    c.lerp(Vec3::new(grey * 1.08, grey * 0.98, grey * 0.86), 0.15 + 0.45 * rng.next() * age) * (1.0 - 0.45 * age * rng.next())
}

/// Scatter `count` fallen leaves over the canvas, oldest first.
#[allow(clippy::too_many_arguments)]
fn strew_leaves(cv: &mut Canvas, rng: &Rng, count: usize, len_tile: (f32, f32), kinds: &[Fallen], age: (f32, f32), tint: Vec3, seed: u32) {
    let nf = cv.n as f32;
    for i in 0..count {
        let order = i as f32 / count.max(1) as f32;
        let a = age.0 + (age.1 - age.0) * (1.0 - order) * (0.6 + 0.4 * rng.next());
        let kind = kinds[(rng.next() * kinds.len() as f32) as usize % kinds.len()];
        let size = match kind {
            Fallen::Maple => 1.25,
            Fallen::Birch => 0.62,
            Fallen::Scrap => 0.45,
            _ => 1.0,
        };
        let len = nf * rng.range(len_tile.0, len_tile.1) * size;
        let l = LeafLie {
            kind,
            col: litter_tone(rng, a) * tint,
            curl: rng.range(-0.05, 0.13) * (1.0 - 0.5 * a),
            twist: rng.range(-0.10, 0.10),
            decay: (a * rng.range(0.5, 1.3) - 0.15).clamp(0.0, 1.0),
            thick: rng.range(0.018, 0.034),
            seed: seed + i as u32,
        };
        stamp_leaf(cv, Vec2::new(rng.range(0.0, nf), rng.range(0.0, nf)), rng.range(0.0, 6.28), len, &l);
    }
}

/// Fine debris between and on the leaves: bud scales, husks, bark crumbs, catkin bits.
fn strew_crumbs(cv: &mut Canvas, rng: &Rng, count: usize, h_add: f32) {
    let nf = cv.n as f32;
    let px = nf / 1024.0;
    for _ in 0..count {
        let p = Vec2::new(rng.range(0.0, nf), rng.range(0.0, nf));
        let a = rng.range(0.0, 6.28);
        let c = mix3(Vec3::new(0.045, 0.032, 0.022), Vec3::new(0.19, 0.14, 0.09), rng.next().powi(2));
        let r = px * rng.range(0.7, 2.4);
        let i = ((p.y as usize).min(cv.n - 1)) * cv.n + (p.x as usize).min(cv.n - 1);
        let h = cv.hgt[i] + h_add;
        cv.seg(p, p + Vec2::new(a.cos(), a.sin()) * r * rng.range(0.3, 3.0), r, r * rng.range(0.4, 1.0), c, c * 0.8, 0.0, h);
    }
}

/// A twig lying on whatever is under it (true scale: 3 to 9 mm thick on a 1.7 m tile).
fn lay_twig(cv: &mut Canvas, rng: &Rng, len: (f32, f32), r: (f32, f32)) {
    let nf = cv.n as f32;
    let mut p = Vec2::new(rng.range(0.0, nf), rng.range(0.0, nf));
    let mut a = rng.range(0.0, 6.28);
    let l = nf * rng.range(len.0, len.1);
    let r0 = rng.range(r.0, r.1) * nf / 1024.0;
    let grey = rng.next();
    let c = mix3(Vec3::new(0.070, 0.050, 0.036), Vec3::new(0.17, 0.15, 0.125), grey);
    let n = cv.n;
    let segs = 7;
    for s in 0..segs {
        a += rng.range(-0.22, 0.22);
        let q = p + Vec2::new(a.cos(), a.sin()) * l / segs as f32;
        let (ra, rb) = (r0 * (1.0 - s as f32 * 0.09), r0 * (1.0 - (s + 1) as f32 * 0.09));
        let m = (p + q) * 0.5;
        let h = cv.hgt[((m.y.floor() as i32).rem_euclid(n as i32) as usize) * n + (m.x.floor() as i32).rem_euclid(n as i32) as usize] + ra * 0.016 + 0.01;
        cv.seg(p, q, ra, rb, c, c * 1.08, 0.0, h.min(0.98));
        if s > 0 && rng.next() < 0.3 {
            let sa = a + rng.range(0.5, 1.1) * if rng.next() > 0.5 { 1.0 } else { -1.0 };
            cv.seg(q, q + Vec2::new(sa.cos(), sa.sin()) * l * rng.range(0.08, 0.2), rb * 0.6, rb * 0.3, c, c, 0.0, h.min(0.98));
        }
        p = q;
    }
}

/// Dark, crumbly humus with relief: what shows through the gaps in any litter.
fn humus_canvas(n: usize, s: u32, tint: Vec3) -> Canvas {
    let mut cv = Canvas::new(n, true);
    let texels: Vec<(Vec3, f32)> = (0..n * n)
        .into_par_iter()
        .map(|i| {
            let (u, v) = ((i % n) as f32 / n as f32, (i / n) as f32 / n as f32);
            let big = pfbm(u, v, 5, 5, 4, s) * 0.5 + 0.5;
            let mid = pfbm(u, v, 22, 22, 3, s + 3) * 0.5 + 0.5;
            let fine = pfbm(u, v, 120, 120, 3, s + 5) * 0.5 + 0.5;
            let (f1, f2, id) = pworley(u + mid * 0.01, v, 70, 70, s + 9);
            let crumb = (1.0 - f1 * 1.5).max(0.0);
            let gap = smoothstep01((f2 - f1) * 6.0);
            let c = mix3(Vec3::new(0.030, 0.022, 0.016), Vec3::new(0.085, 0.060, 0.040), big * 0.45 + fine * 0.3 + id * 0.25 * crumb) * (0.55 + 0.45 * gap);
            (c * tint, 0.03 + 0.07 * big + 0.05 * mid + 0.05 * crumb * gap + 0.02 * fine)
        })
        .collect();
    for (i, (c, h)) in texels.into_iter().enumerate() {
        cv.col[i] = c;
        cv.hgt[i] = h;
        cv.sd[i] = 1.0;
    }
    cv
}

pub(crate) fn leaf_litter(n: usize) -> Layer {
    let mut cv = humus_canvas(n, 500, Vec3::ONE);
    let rng = Rng::new(501);
    // True scale on the 1.7 m near tile: beech and oak leaves 5 to 10 cm, birch 3 to 5 cm, maple up to 12 cm.
    let kinds = [Fallen::Beech, Fallen::Beech, Fallen::Beech, Fallen::Oak, Fallen::Oak, Fallen::Birch, Fallen::Maple, Fallen::Scrap, Fallen::Scrap];
    strew_crumbs(&mut cv, &rng, 5000, 0.004);
    // the compacted, half-rotted layer of earlier years
    strew_leaves(&mut cv, &rng, 2600, (0.030, 0.052), &kinds, (0.75, 1.0), Vec3::splat(0.80), 7000);
    for _ in 0..26 {
        lay_twig(&mut cv, &rng, (0.05, 0.30), (1.0, 2.6));
    }
    strew_crumbs(&mut cv, &rng, 2500, 0.006);
    // last autumn's leaves on top
    strew_leaves(&mut cv, &rng, 2300, (0.032, 0.058), &kinds, (0.0, 0.7), Vec3::ONE, 17000);
    for _ in 0..16 {
        lay_twig(&mut cv, &rng, (0.03, 0.22), (0.9, 2.2));
    }
    strew_crumbs(&mut cv, &rng, 1200, 0.008);
    finish(cv, 7.5, 0.80)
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
            let st = LeafStyle { kind: LeafKind::Ovate, col: Vec3::new(0.16, 0.085, 0.05), vein: Vec3::new(0.10, 0.06, 0.04), fold: 0.3, veins: 0.0, photo: None };
            for _ in 0..5 {
                cv.leaf(p + Vec2::new(rng.range(-30.0, 30.0), rng.range(-30.0, 30.0)), rng.range(0.0, 6.28), nf * rng.range(0.015, 0.03), &st, Vec3::splat(rng.range(0.7, 1.3)), h + 0.05, i as u32);
            }
        }
    }
    finish(cv, 4.0, 0.85)
}

fn soil(n: usize) -> Layer {
    // crumbly mineral soil: clods at two scales, grit, fine roots, a few stones and leaf scraps
    let mut cv = Canvas::new(n, true);
    let texels: Vec<(Vec3, f32)> = (0..n * n)
        .into_par_iter()
        .map(|i| {
            let (u, v) = ((i % n) as f32 / n as f32, (i / n) as f32 / n as f32);
            let big = pfbm(u, v, 4, 4, 4, 540) * 0.5 + 0.5;
            let mid = pfbm(u, v, 18, 18, 3, 543);
            let fine = pfbm(u, v, 150, 150, 2, 545);
            let warp = pfbm(u, v, 9, 9, 3, 548);
            let (c1, c2, id1) = pworley(u + mid * 0.03 + warp * 0.02, v + warp * 0.03 - mid * 0.02, 13, 13, 546);
            let (g1, g2, id2) = pworley(u, v, 58, 58, 547);
            let clod = (1.0 - c1 * c1 * 2.4).max(0.0);
            let gap = 0.45 + 0.55 * smoothstep01((c2 - c1) * 3.0 + mid * 0.6 + 0.2);
            let crumb = (1.0 - g1 * 1.7).max(0.0) * smoothstep01((g2 - g1) * 6.0);
            let h = 0.10 + 0.14 * big + 0.11 * clod * gap + 0.08 * crumb + 0.03 * fine + 0.09 * mid + 0.05 * warp;
            let mut c = mix3(Vec3::new(0.062, 0.044, 0.030), Vec3::new(0.150, 0.108, 0.070), big * 0.5 + id1 * 0.3 * gap + 0.12 * fine + 0.1);
            // drier, paler crowns on the clods; damp dark between them
            c *= 0.70 + 0.22 * gap + 0.16 * clod + 0.14 * id2 * crumb + 0.10 * warp;
            (c, h)
        })
        .collect();
    for (i, (c, h)) in texels.into_iter().enumerate() {
        cv.col[i] = c;
        cv.hgt[i] = h;
        cv.sd[i] = 1.0;
    }
    let rng = Rng::new(541);
    let nf = n as f32;
    // half-buried stones, dusted with soil
    for _ in 0..70 {
        let p = Vec2::new(rng.range(0.0, nf), rng.range(0.0, nf));
        let r = nf / 1024.0 * rng.range(2.0, 11.0) * rng.range(0.4, 1.0);
        let c = mix3(Vec3::new(0.10, 0.092, 0.080), Vec3::new(0.21, 0.195, 0.17), rng.next());
        let a = rng.range(0.0, 6.28);
        let i = (p.y as usize).min(n - 1) * n + (p.x as usize).min(n - 1);
        let h = cv.hgt[i] + r / nf * 5.0;
        cv.seg(p, p + Vec2::new(a.cos(), a.sin()) * r * rng.range(0.2, 1.1), r, r * rng.range(0.55, 1.0), c, c * 0.8, 0.0, h);
    }
    // fine roots and rootlets at the surface
    for _ in 0..55 {
        lay_twig(&mut cv, &rng, (0.03, 0.2), (0.7, 1.6));
    }
    for _ in 0..8 {
        lay_twig(&mut cv, &rng, (0.2, 0.5), (1.6, 3.2));
    }
    strew_crumbs(&mut cv, &rng, 2500, 0.004);
    strew_leaves(&mut cv, &rng, 120, (0.028, 0.05), &[Fallen::Beech, Fallen::Oak, Fallen::Scrap, Fallen::Scrap], (0.7, 1.0), Vec3::splat(0.75), 9000);
    finish(cv, 8.0, 0.92)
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
    strew_leaves(&mut cv, &rng, 110, (0.03, 0.055), &[Fallen::Beech, Fallen::Oak, Fallen::Birch, Fallen::Scrap], (0.1, 0.9), Vec3::ONE, 9500);
    for _ in 0..14 {
        lay_twig(&mut cv, &rng, (0.04, 0.2), (0.9, 2.2));
    }
    strew_crumbs(&mut cv, &rng, 500, 0.01);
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

/// Bedded, jointed rock. `v` runs up a cliff face in the side projections of
/// terrain.wgsl, so beds are bands of constant `v`: each bed has its own
/// hardness (harder beds stand proud as ledges), is cut by its own vertical
/// joints, and weathers with pits, iron staining and crustose lichen.
pub(crate) fn rock(n: usize) -> Layer {
    const BEDS: i32 = 9;
    surface(n, 9.0, |u, v| {
        let big = pfbm(u, v, 3, 3, 5, 620);
        let mid = pfbm(u, v, 13, 13, 4, 621);
        let fine = pfbm(u, v, 60, 60, 3, 627);
        let speck = pfbm(u, v, 190, 190, 2, 622);
        // bedding: jittered band edges, gently undulating
        let vv = (v + 0.045 * pfbm(u, v, 2, 2, 3, 628) + 0.016 * mid + 0.004 * fine).rem_euclid(1.0) * BEDS as f32;
        let edge = |i: i32| i as f32 + (hashf(i.rem_euclid(BEDS), 3, 630) - 0.5) * 0.92;
        let mut bi = vv.floor() as i32;
        if vv < edge(bi) {
            bi -= 1;
        }
        let (e0, e1) = (edge(bi), edge(bi + 1));
        let bed = bi.rem_euclid(BEDS);
        let hb = hashf(bed, 5, 631);
        // some beds are massive: the bedding plane above them is healed (seen from both sides: the bed
        // above a healed plane used to draw its half of the seam anyway, a groove with one wall)
        let is_open = |b: i32| -> f32 { if hashf(b.rem_euclid(BEDS), 7, 632) > 0.4 { 1.0 } else { 0.0 } };
        let (open, open_lo) = (is_open(bed), is_open(bed - 1));
        let (d_lo, d_hi) = ((vv - e0) / BEDS as f32, (e1 - vv) / BEDS as f32);
        let d_bed = (d_lo + (1.0 - open_lo) * 9.0).min(d_hi + (1.0 - open) * 9.0);
        // joints: each bed breaks into blocks of its own width
        let blocks = 1 + (hashf(bed, 9, 633) * 2.6) as i32;
        // joints lean and wander instead of running plumb
        let lean = (hashf(bed, 15, 640) - 0.5) * 1.6;
        let uu = (u + hashf(bed, 11, 634) + 0.035 * mid + 0.06 * big + 0.05 * pfbm(u, v, 5, 5, 3, 641) + lean * (vv - e0) / BEDS as f32).rem_euclid(1.0) * blocks as f32;
        let ji = uu.floor() as i32;
        let jit = |i: i32| i as f32 + (hashf(i.rem_euclid(blocks), bed, 635) - 0.5) * 0.6;
        let mut bj = ji;
        if uu < jit(bj) {
            bj -= 1;
        }
        let d_joint = (uu - jit(bj)).min(jit(bj + 1) - uu) / blocks as f32;
        let block_id = hashf(bj.rem_euclid(blocks), bed + 40, 636);
        let wide = 0.6 + 0.9 * (mid * 0.5 + 0.5);
        let seam = 1.0 - smoothstep01(d_bed / (0.0030 * wide));
        let joint = (1.0 - smoothstep01(d_joint / (0.0022 * wide))) * smoothstep01((big + 0.35) * 2.0);
        // hairline fractures running across the beds
        let (f1, f2, _) = pworley(u + mid * 0.02, v * 0.6 + big * 0.02, 4, 3, 623);
        let frac = 1.0 - smoothstep01((f2 - f1) / 0.012);
        // Joints and fractures are not drawn into the tile: a few distinctive cracks repeating every
        // tile read as a stamped motif across a whole cliff. The shader draws them in world space.
        let _ = (joint, frac);
        let crack = seam;
        // The height map can only carry what its texels resolve (15 mm each on the ground). A groove
        // two texels wide, or a step from one bed to the next within one texel, comes back from the
        // bilinear filter as full depth at every texel column and half depth between them wherever it
        // runs at an angle to the grid, and the relief trace (terrain.wgsl) showed that as a row of
        // pits one texel apart along every bedding plane. So in the height the seam is at least five
        // texels wide at half its depth, and a bed reaches its own level over five texels; the colour
        // keeps the narrow dark line.
        let groove = 1.0 - smoothstep01(d_bed / (0.0052 * wide.max(1.0)));
        let ramp = |d: f32| 0.5 - 0.5 * smoothstep01(d / 0.0026);
        let hb_h = hb + (hashf((bed - 1).rem_euclid(BEDS), 5, 631) - hb) * ramp(d_lo) + (hashf((bed + 1).rem_euclid(BEDS), 5, 631) - hb) * ramp(d_hi);
        // rounded arrises: blocks fall away towards their edges
        let round = (-d_bed / 0.012).exp();
        let pit = smoothstep01((fine * 0.6 + speck * 0.5 - 0.35) * 3.0);
        // blocks stand proud or have dropped out; each face is slightly out of true
        let skew = (hashf(bj.rem_euclid(blocks), bed + 80, 642) - 0.5) * ((uu - jit(bj)) / (jit(bj + 1) - jit(bj)).max(0.05) - 0.5);
        let h = (0.55 + (hb_h - 0.5) * 0.26 + (block_id - 0.5) * 0.0 + skew * 0.0 + big * 0.10 + mid * 0.09 + fine * 0.04 - pit * 0.05 - round * 0.10 - groove * 0.36).clamp(0.0, 1.0);
        // colour: cool grey beds with warmer and darker ones between, weathered pale on proud faces
        let mut c = mix3(Vec3::new(0.150, 0.150, 0.150), Vec3::new(0.300, 0.290, 0.270), hb * 0.6 + big * 0.25 + 0.2);
        c = mix3(c, Vec3::new(0.245, 0.200, 0.150), smoothstep01((hashf(bed, 13, 637) - 0.6) * 4.0) * 0.6);
        c *= 0.895 + 0.22 * mid + 0.16 * big + 0.08 * speck;
        // iron staining seeping down from seams, dark damp streaks below ledges
        let seep = smoothstep01((pfbm(u, v * 0.25, 26, 3, 3, 638) - 0.15) * 2.5) * (1.0 - smoothstep01((vv - e0) / 0.9));
        c = mix3(c, Vec3::new(0.200, 0.120, 0.060), seep * 0.35 * smoothstep01((big + 0.3) * 2.0));
        c = mix3(c, c * 0.62, smoothstep01((pfbm(u + mid * 0.02, v * 0.2, 23, 2, 2, 639) - 0.3) * 3.0) * 0.3 * smoothstep01(big + 0.5));
        c = mix3(c, Vec3::new(0.035, 0.032, 0.029), crack * 0.8);
        c *= 1.0 - 0.25 * pit;
        // crustose lichen: pale grey-green rosettes, a few mustard ones
        let lich = pworley(u + mid * 0.012, v + big * 0.012, 14, 14, 626);
        let rad = 0.42 * lich.2;
        let spot = (1.0 - smoothstep01((lich.0 + fine * 0.06 - rad * 0.55) / (rad * 0.35).max(0.01))) * smoothstep01((lich.2 - 0.74) / 0.10) * smoothstep01((big + mid * 0.5 + 0.15) / 0.4) * (1.0 - crack);
        let lc = if lich.2 > 0.94 { Vec3::new(0.40, 0.29, 0.085) } else { mix3(Vec3::new(0.33, 0.36, 0.29), Vec3::new(0.43, 0.44, 0.39), (lich.2 * 9.0).fract()) };
        c = mix3(c, lc * (0.8 + 0.3 * speck), spot * 0.45);
        (c, h, 0.82 - 0.12 * hb + 0.08 * spot)
    })
}

fn sand(n: usize) -> Layer {
    surface(n, 4.0, |u, v| {
        let big = pfbm(u, v, 4, 4, 4, 640) * 0.5 + 0.5;
        let ripple = (pfbm(u + big * 0.08, v, 3, 26, 2, 641) * 6.0).sin() * 0.5 + 0.5;
        let grain = pfbm(u, v, 200, 200, 2, 642);
        let (f1, _, id) = pworley(u, v, 40, 40, 643);
        // (few pebbles: one in every five cells of the lattice read as a ruled grid of dots on a dune)
        let peb = (1.0 - smoothstep01((f1 - 0.08) / 0.1)) * if id > 0.975 { 1.0 } else { 0.0 };
        let mut c = mix3(Vec3::new(0.27, 0.235, 0.165), Vec3::new(0.38, 0.34, 0.25), big * 0.6 + ripple * 0.05) * (0.92 + 0.16 * grain);
        c = mix3(c, mix3(Vec3::new(0.22, 0.21, 0.20), Vec3::new(0.40, 0.36, 0.30), id * 5.0 % 1.0), peb);
        // (the ripples of the tile are faint: the terrain shader rules wind ripples in the world, and a tile's own,
        // drawn at two scales and two angles, crossed them into a moire)
        (c, (0.3 + ripple * 0.03 + big * 0.1 + grain * 0.03 + peb * 0.4).clamp(0.0, 1.0), 0.8 - 0.2 * peb)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The ground shaders must parse and validate (CPU only; the same front end the
    /// renderer uses at start-up, so a typo fails here instead of on the GPU).
    #[test]
    fn ground_shaders_validate() {
        use wgpu::naga;
        let common = format!("{}\n{}\n{}", include_str!("../shaders/common.wgsl"), include_str!("../shaders/planet.wgsl"), include_str!("../shaders/lighting.wgsl"));
        let cull = format!("{}
{}", include_str!("../shaders/cull_shared.wgsl"), include_str!("../shaders/cull.wgsl"));
        for (name, src) in [("terrain", include_str!("../shaders/terrain.wgsl")), ("grass", include_str!("../shaders/grass.wgsl")), ("veg", include_str!("../shaders/veg.wgsl")), ("water", include_str!("../shaders/water.wgsl")), ("sky", include_str!("../shaders/sky.wgsl")), ("gully_bake", include_str!("../shaders/gully_bake.wgsl")), ("shape_bake", include_str!("../shaders/shape_bake.wgsl")), ("cull", cull.as_str())] {
            let full = format!("{common}\n{src}");
            let module = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("{name}.wgsl: {}", e.emit_to_string(&full)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
                .validate(&module)
                .unwrap_or_else(|e| panic!("{name}.wgsl: {}", e.emit_to_string(&full)));
        }
    }

    /// Every pipeline variant of the terrain and the water must validate too: the lean ones (override constants,
    /// see TERRAIN_LEAN in renderer.rs) and the shaped ones (SHAPE_CODE), each with the switches set as the
    /// renderer sets them.
    #[test]
    fn terrain_and_water_variants_validate() {
        use wgpu::naga;
        let planet = include_str!("../shaders/planet.wgsl");
        let shaped = planet.replace("const SHAPE_CODE: bool = false;", "const SHAPE_CODE: bool = true;");
        assert_ne!(planet, shaped, "planet.wgsl lost its SHAPE_CODE switch");
        let (terrain, water) = (include_str!("../shaders/terrain.wgsl"), include_str!("../shaders/water.wgsl"));
        let no: &[(&str, f64)] = &[];
        let tl = crate::renderer::TERRAIN_LEAN;
        let wl = crate::renderer::WATER_LEAN;
        let mut checked = 0;
        for pl in [planet, shaped.as_str()] {
            assert!(pl.contains(crate::renderer::VOLC_ON), "planet.wgsl lost its VOLC_CODE switch");
            let dl = pl.replace(crate::renderer::VOLC_ON, crate::renderer::VOLC_OFF);
            let nv = dl.replace(crate::renderer::DELTA_ON, crate::renderer::DELTA_OFF);
            assert!(pl.contains(crate::renderer::KARST_OFF), "planet.wgsl lost its KARST_CODE switch");
            let ka = pl.replace(crate::renderer::KARST_OFF, crate::renderer::KARST_ON);
            for (name, src, plv, variants) in [("terrain", terrain, pl, [no].to_vec()), ("terrain", terrain, ka.as_str(), [no].to_vec()), ("terrain", terrain, nv.as_str(), [tl[0], tl[1], tl[2]].to_vec()), ("terrain", terrain, dl.as_str(), [tl[0], tl[1], tl[2]].to_vec()), ("water", water, pl, [no, wl].to_vec())] {
                // (vegetation: their modules take no gullies inline, see renderer::planet_for)
                let plv = plv.replace(crate::renderer::GULLY_INLINE_ON, crate::renderer::GULLY_INLINE_OFF);
                let full = format!("{}
{plv}
{}
{src}", include_str!("../shaders/common.wgsl"), include_str!("../shaders/lighting.wgsl"));
                let module = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("{name}.wgsl: {}", e.emit_to_string(&full)));
                let mut v = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
                let info = v.validate(&module).unwrap_or_else(|e| panic!("{name}.wgsl: {}", e.emit_to_string(&full)));
                for c in variants {
                    let mut pc = naga::back::PipelineConstants::default();
                    for (k, x) in c {
                        assert!(full.contains(&format!("override {k}: bool")), "{name}.wgsl has no override {k}");
                        pc.insert(k.to_string(), *x);
                    }
                    let (m, _) = naga::back::pipeline_constants::process_overrides(&module, &info, None, &pc).unwrap_or_else(|e| panic!("{name}.wgsl with {c:?}: {e}"));
                    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
                        .validate(&m)
                        .unwrap_or_else(|e| panic!("{name}.wgsl with {c:?}: {}", e.emit_to_string(&full)));
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 20);
    }

    /// The shader keeps its own copy of the relief table: it must be the one above, and the height
    /// ranges in it must be where the textures' heights really lie.
    #[test]
    fn shader_relief_table_matches() {
        let src = include_str!("../shaders/terrain.wgsl");
        let a = src.find("var d = array<vec3f, 8>(").expect("relief table in terrain.wgsl");
        let body = &src[a..a + src[a..].find("return d[").unwrap()];
        let nums: Vec<f32> = body.lines().skip(1).flat_map(|l| l.split("//").next().unwrap().split(|c: char| !(c.is_ascii_digit() || c == '.')).filter_map(|t| if t.contains('.') { t.parse().ok() } else { None }).collect::<Vec<f32>>()).collect();
        let want: Vec<f32> = GROUND_RELIEF.iter().flatten().copied().collect();
        assert_eq!(nums, want, "ground_relief() in terrain.wgsl differs from GROUND_RELIEF");
        assert!(src.contains(&format!("const MUD_CRACK_M: f32 = {MUD_CRACK_M:?};")), "MUD_CRACK_M differs");
        for (i, ly) in build_ground(1024).iter().enumerate() {
            let mut h: Vec<f32> = ly.a.iter().map(|p| p[3]).collect();
            h.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let q = |f: f32| h[((h.len() - 1) as f32 * f) as usize];
            let [_, lo, hi] = GROUND_RELIEF[i];
            assert!((q(0.02) - lo).abs() < 0.03 && (q(0.98) - hi).abs() < 0.03, "layer {i}: heights lie in {:.2}..{:.2}, the table says {lo}..{hi}", q(0.02), q(0.98));
        }
    }

    /// Summits around the far-terrain review spot (w8_shots.sh): where the mountains are and how high.
    #[test]
    #[ignore]
    fn find_far_summits() {
        use crate::universe::{Cosmos, Universe};
        let mut cosmos = Cosmos::build(Universe::default_system(1337, 320_000.0), 1337, 40.0).unwrap();
        let home = cosmos.home;
        let sp = match cosmos.bodies[home].def.spawn {
            Some(sp) => sp,
            None => cosmos.pick_spawn(home),
        };
        cosmos.bodies[home].def.spawn = Some(sp);
        let site = cosmos.site(home, sp[0], sp[1]);
        let body = cosmos.bodies[home].data.clone();
        let (cx, cz) = (34726.0, -13853.0);
        let mut tops: Vec<(f32, f64, f64)> = Vec::new();
        for zi in -80..=80 {
            for xi in -80..=80 {
                let (x, z) = (cx + xi as f64 * 250.0, cz + zi as f64 * 250.0);
                let h = body.height_dir(site.dir(x, z), crate::procgen::Stamps::none());
                tops.push((h, x, z));
            }
        }
        tops.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        let mut shown: Vec<(f32, f64, f64)> = Vec::new();
        for t in tops {
            if shown.iter().all(|s| (s.1 - t.1).hypot(s.2 - t.2) > 2500.0) {
                println!("summit {:.0} m at {:.0},{:.0}  ({:.1} km from the spot, yaw {:.0})", t.0, t.1, t.2, (t.1 - cx).hypot(t.2 - cz) / 1000.0, (t.1 - cx).atan2(-(t.2 - cz)).to_degrees());
                shown.push(t);
                if shown.len() >= 12 { break; }
            }
        }
        println!("ground at the spot: {:.0} m, sea level {:.0}", body.height_dir(site.dir(cx, cz), crate::procgen::Stamps::none()), body.sea_level);
        // open, level ground 3 to 6 km short of the highest summit, for an eye-level view of it
        if let Some(top) = shown.first() {
            let mut n = 0;
            'scan: for zi in (-30..=30).rev() {
                for xi in -30..=30 {
                    let (x, z) = (top.1 + xi as f64 * 200.0, top.2 + zi as f64 * 200.0);
                    let d = (x - top.1).hypot(z - top.2);
                    if !(3000.0..6000.0).contains(&d) {
                        continue;
                    }
                    let dir = site.dir(x, z);
                    let up = dir.as_vec3();
                    let h = body.height_dir(dir, crate::procgen::Stamps::none());
                    let nrm = body.normal_dir(dir, crate::procgen::Stamps::none(), 2.0);
                    let slope = 1.0 - nrm.dot(up);
                    let dens = body.forest_density(crate::procgen::WPos::from_d(dir * body.radius), up, h, slope);
                    if h > body.sea_level + 15.0 && dens < 0.02 && slope < 0.01 {
                        println!("meadow at {x:.0},{z:.0} ({h:.0} m), {:.1} km from the summit, yaw to it {:.0}", d / 1000.0, (top.1 - x).atan2(-(top.2 - z)).to_degrees());
                        n += 1;
                        if n >= 12 { break 'scan; }
                    }
                }
            }
        }
    }

    /// Lists camera sites for ground screenshots (flat / 20-30 degree slope, forest / meadow)
    /// on the default home planet: `cargo test --release find_shot_sites -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn find_shot_sites() {
        use crate::procgen::WPos;
        use crate::universe::{Cosmos, Universe};
        let mut cosmos = Cosmos::build(Universe::default_system(1337, 320_000.0), 1337, 40.0).unwrap();
        let home = cosmos.home;
        let sp = match cosmos.bodies[home].def.spawn {
            Some(sp) => sp,
            None => cosmos.pick_spawn(home),
        };
        cosmos.bodies[home].def.spawn = Some(sp);
        let site = cosmos.site(home, sp[0], sp[1]);
        let body = cosmos.bodies[home].data.clone();
        let mut found = [0usize; 6];
        let names = ["forest flat", "forest slope", "meadow flat", "meadow slope", "cliff", "conifer flat"];
        for zi in -40..40 {
            for xi in -40..40 {
                let (x, z) = (xi as f64 * 20.0 + 7.0, zi as f64 * 20.0 + 3.0);
                let dir = site.dir(x, z);
                let up = dir.as_vec3();
                let h = body.height_dir(dir, crate::procgen::Stamps::none());
                if h < body.sea_level + 3.0 {
                    continue;
                }
                let n = body.normal_dir(dir, crate::procgen::Stamps::none(), 2.0);
                let slope = 1.0 - n.dot(up);
                let deg = n.dot(up).clamp(-1.0, 1.0).acos().to_degrees();
                let p = WPos::from_d(dir * body.radius);
                let dens = body.forest_density(p, up, h, slope);
                let conif = body.conifer_factor(p, up, h);
                let kind = if deg > 42.0 {
                    4
                } else if dens > 0.7 && deg < 4.0 {
                    if conif > 0.8 { 5 } else if conif < 0.2 { 0 } else { continue }
                } else if dens > 0.6 && (20.0..30.0).contains(&deg) && conif < 0.3 {
                    1
                } else if dens < 0.02 && deg < 4.0 {
                    2
                } else if dens < 0.02 && (20.0..30.0).contains(&deg) {
                    3
                } else {
                    continue;
                };
                if found[kind] >= 3 {
                    continue;
                }
                found[kind] += 1;
                // downhill direction in the site frame -> yaw (0 = -Z, 90 = +X)
                let e = 2.0;
                let (hx, hz) = (body.height_dir(site.dir(x + e, z), crate::procgen::Stamps::none()) - h, body.height_dir(site.dir(x, z + e), crate::procgen::Stamps::none()) - h);
                let yaw_down = (-hx as f64).atan2(hz as f64).to_degrees();
                println!("{:13} x {:7.0} z {:7.0} h {:6.1} slope {:4.1} deg dens {:.2} conif {:.2} downhill yaw {:5.0}", names[kind], x, z, h, deg, dens, conif, yaw_down);
            }
        }
    }

    /// Cameras that look square at a steep rock face from 30 m and 80 m with open ground between
    /// (for ground_shots.sh): `cargo test --release find_cliff_cameras -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn find_cliff_cameras() {
        use crate::procgen::WPos;
        use crate::universe::{Cosmos, Universe};
        let mut cosmos = Cosmos::build(Universe::default_system(1337, 320_000.0), 1337, 40.0).unwrap();
        let home = cosmos.home;
        let sp = match cosmos.bodies[home].def.spawn {
            Some(sp) => sp,
            None => cosmos.pick_spawn(home),
        };
        cosmos.bodies[home].def.spawn = Some(sp);
        let site = cosmos.site(home, sp[0], sp[1]);
        let body = cosmos.bodies[home].data.clone();
        let hgt = |x: f64, z: f64| body.height_dir(site.dir(x, z), crate::procgen::Stamps::none());
        let dens = |x: f64, z: f64| {
            let dir = site.dir(x, z);
            let up = dir.as_vec3();
            let n = body.normal_dir(dir, crate::procgen::Stamps::none(), 2.0);
            body.forest_density(WPos::from_d(dir * body.radius), up, body.height_dir(dir, crate::procgen::Stamps::none()), 1.0 - n.dot(up))
        };
        let mut found = 0;
        'grid: for zi in -150..150 {
            for xi in -150..150 {
                let (x, z) = (xi as f64 * 12.0 + 5.0, zi as f64 * 12.0 + 1.0);
                let h = hgt(x, z);
                if h < body.sea_level + 8.0 {
                    continue;
                }
                let (gx, gz) = ((hgt(x + 2.0, z) - hgt(x - 2.0, z)) as f64 / 4.0, (hgt(x, z + 2.0) - hgt(x, z - 2.0)) as f64 / 4.0);
                let g = (gx * gx + gz * gz).sqrt();
                if g < 1.4 {
                    continue; // under about 55 degrees
                }
                let (dx, dz) = (-gx / g, -gz / g); // downhill
                // the face has to stay steep for at least 14 m of height around this point
                let mut rise = 0.0;
                for s in -6..=6 {
                    let (a, b) = (hgt(x + dx * (s as f64 - 0.5) * 2.0, z + dz * (s as f64 - 0.5) * 2.0), hgt(x + dx * (s as f64 + 0.5) * 2.0, z + dz * (s as f64 + 0.5) * 2.0));
                    if a - b > 2.2 {
                        rise += a - b;
                    }
                }
                if rise < 14.0 {
                    continue;
                }
                let mut cams = vec![];
                for dist in [30.0f64, 80.0] {
                    let (cx, cz) = (x + dx * dist, z + dz * dist);
                    let ch = hgt(cx, cz);
                    if ch < body.sea_level + 1.0 || ch > h - 2.0 {
                        break;
                    }
                    let eye = ch + 1.7;
                    let mut clear = dens(cx, cz) < 0.03;
                    let steps = (dist / 4.0) as i32;
                    for s in 1..steps {
                        let t = s as f64 / steps as f64;
                        let (px, pz) = (cx - dx * dist * t, cz - dz * dist * t);
                        if dens(px, pz) > 0.03 || hgt(px, pz) > eye + (h - eye) * t as f32 - 0.5 {
                            clear = false;
                        }
                    }
                    if !clear {
                        break;
                    }
                    let yaw = (-dx).atan2(dz).to_degrees();
                    let pitch = ((h - eye) as f64).atan2(dist).to_degrees();
                    cams.push(format!("{:.0},{:.0},1.7,{:.0},{:.0}", cx, cz, yaw, pitch));
                }
                if cams.len() == 2 {
                    println!("face x {x:.0} z {z:.0} h {h:.0} rise {rise:.0} m: 30 m \"{}\"  80 m \"{}\"", cams[0], cams[1]);
                    found += 1;
                    if found >= 12 {
                        break 'grid;
                    }
                }
            }
        }
    }

    /// Dump the leaf atlas layers used by ground cover (set AUTBOT_DUMP_GROUND).
    #[test]
    #[ignore]
    fn dump_leaf_cards() {
        let Ok(dir) = std::env::var("AUTBOT_DUMP_GROUND") else { return };
        let _ = std::fs::create_dir_all(&dir);
        let layers = crate::vegtex::build_leaves(256);
        let enc = |x: f32| (x.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
        let ids = [8usize, 9, 11, 7];
        let mut img = image::RgbImage::new(256 * ids.len() as u32, 256);
        for (k, &i) in ids.iter().enumerate() {
            let l = &layers[i];
            for y in 0..256 {
                for x in 0..256 {
                    let p = l.a[y * 256 + x];
                    let c = if p[3] > 0.5 { [enc(p[0] * 3.0), enc(p[1] * 3.0), enc(p[2] * 3.0)] } else { [255, 0, 255] };
                    img.put_pixel((k * 256 + x) as u32, (255 - y) as u32, image::Rgb(c));
                }
            }
        }
        for v in [0.3f32, 0.4, 0.47, 0.5, 0.53, 0.6, 0.7] {
            let row: Vec<String> = [0.55f32, 0.6, 0.65, 0.69, 0.74, 0.8].iter().map(|&u| format!("{:.2}", crate::vegtex::sample(&layers[11], u, v).0[3])).collect();
            println!("herb alpha v={v}: {}", row.join(" "));
        }
        let _ = img.save(format!("{dir}/leaf_cards.png"));
    }

    /// Where the heights of each layer lie (alpha of the first texture), for the relief table:
    /// `cargo test --release ground_height_stats -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn ground_height_stats() {
        let n = 1024;
        for (i, ly) in build_ground(n).iter().enumerate() {
            let mut h: Vec<f32> = ly.a.iter().map(|p| p[3]).collect();
            h.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let q = |f: f32| h[((h.len() - 1) as f32 * f) as usize];
            println!("layer {i}: min {:.3} p2 {:.3} p10 {:.3} p50 {:.3} p90 {:.3} p98 {:.3} max {:.3}", h[0], q(0.02), q(0.1), q(0.5), q(0.9), q(0.98), h[h.len() - 1]);
        }
    }

    /// Visual check without a GPU: `AUTBOT_DUMP_GROUND=<dir> cargo test --release dump_ground -- --ignored`
    /// writes each layer's sun-lit preview (albedo x N.L x AO, light from the upper left) and its height map.
    #[test]
    #[ignore]
    fn dump_ground() {
        let Ok(dir) = std::env::var("AUTBOT_DUMP_GROUND") else { return };
        let n: usize = std::env::var("AUTBOT_DUMP_SIZE").ok().and_then(|s| s.parse().ok()).unwrap_or(1024);
        let only: Option<usize> = std::env::var("AUTBOT_DUMP_LAYER").ok().and_then(|s| s.parse().ok());
        let _ = std::fs::create_dir_all(&dir);
        let layers = build_ground(n);
        let enc = |x: f32| (x.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
        let l = Vec3::new(-0.5, 0.45, 0.74).normalize();
        for (i, ly) in layers.iter().enumerate() {
            if only.is_some_and(|o| o != i) {
                continue;
            }
            let mut lit = image::RgbImage::new(n as u32, n as u32);
            for y in 0..n {
                for x in 0..n {
                    let p = ly.a[y * n + x];
                    let q = ly.b[y * n + x];
                    let nx = (q[0] * 2.0 - 1.0) * 1.15;
                    let ny = (q[1] * 2.0 - 1.0) * 1.15;
                    let nv = Vec3::new(nx, ny, 1.0).normalize();
                    let sh = (nv.dot(l).max(0.0) * 1.9 + 0.45 * q[3]) * 1.25;
                    lit.put_pixel(x as u32, (n - 1 - y) as u32, image::Rgb([enc(p[0] * sh), enc(p[1] * sh), enc(p[2] * sh)]));
                }
            }
            let _ = lit.save(format!("{dir}/ground_{i}_lit.png"));
            // the height map the relief is traced in (alpha of the first texture), as stored: 8 bits
            let hgt = image::GrayImage::from_fn(n as u32, n as u32, |x, y| image::Luma([(ly.a[(n - 1 - y as usize) * n + x as usize][3].clamp(0.0, 1.0) * 255.0).round() as u8]));
            let _ = hgt.save(format!("{dir}/ground_{i}_height.png"));
        }
    }
}
