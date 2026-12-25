//! Procedural surface textures of what towns are built of (tileable), generated at startup and kept in the texture
//! cache with the plants' and the ground's (vegtex_gpu.rs).
//!
//! One texture array in bind group 0 (common.wgsl `wall_tex_a`, `wall_tex_b`, `wall_smp`), read by entity.wgsl `surf`:
//! A = tint rgb (0.5 = leaves the material's own colour as it is) + height, B = normal.xy + roughness + AO.
//! The layouts (which brick, which board, which slate) are drawn by the shader, so no wall repeats; these are the
//! grain, pits, runs and stains inside them, which noise per pixel can only hint at.
//!
//! To add a layer: a constant here, its size in `TILE_M`, a job in `build`, and the same constant and size in
//! entity.wgsl (`surf_tile`; a test compares them).

use crate::noise::hashf;
use crate::vegtex::{Layer, pfbm, pworley, surface};
use glam::Vec3;
use rayon::prelude::*;

/// Edge of a layer in texels.
pub const SIZE: usize = 1024;

pub const S_BRICK: usize = 0; // fired clay: sand, pits, drag marks
pub const S_RENDER: usize = 1; // sandy mortar and rough render
pub const S_STONE: usize = 2; // dressed limestone and sandstone
pub const S_SPLIT: usize = 3; // rock-faced stone
pub const S_PLASTER: usize = 4; // trowelled plaster and stucco
pub const S_CONCRETE: usize = 5; // cast concrete: blow holes, flow marks
pub const S_WOOD: usize = 6; // sawn boards, the grain along v
pub const S_SLATE: usize = 7; // riven slate
pub const S_PAINT: usize = 8; // brushed paint; height = where it holds longest (low flakes first)
/// Stains, not a surface: r = runs down the wall, g = soot and dust in clouds, b = lichen and moss, a = fine speckle;
/// B: r, g unused, b = a net of hairline cracks, a = patches (repairs, bare spots)
pub const S_GRIME: usize = 9;
pub const S_METAL: usize = 10; // sheet metal: scuffs, water marks
pub const S_THATCH: usize = 11; // water reed, the stems along v
pub const S_ASPHALT: usize = 12; // rolled asphalt: stones pressed flat, sand and tar between them
pub const S_PAVE: usize = 13; // concrete walked on for years: sand worn out of the face, the odd stone, pinholes
pub const S_SOIL: usize = 14; // trodden earth: crumbs, grit, small stones
pub const S_FIELD: usize = 15; // tilled earth, from the photo scan the ground uses
pub const S_TURF: usize = 16; // short grass, from a photo scan
pub const COUNT: usize = 17;

/// How many metres of wall one repeat of a layer covers.
#[cfg_attr(not(test), allow(dead_code))]
pub const TILE_M: [f32; COUNT] = [0.9, 1.1, 1.7, 1.9, 2.7, 2.6, 1.0, 1.1, 1.3, 7.0, 2.3, 1.4, 1.3, 1.6, 1.5, 1.9, 1.4];

fn sst(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

const GREY: Vec3 = Vec3::splat(0.5);

/// Pits: 1 in the middle of a hole. `share` of the cells have one, up to `r` cells wide, most of them much smaller
/// and none of them round.
fn pits(u: f32, v: f32, f: i32, share: f32, r: f32, s: u32) -> f32 {
    let w = 0.55 / f as f32;
    let wu = (u + w * pfbm(u, v, f * 2, f * 2, 3, s + 50)).rem_euclid(1.0);
    let wv = (v + w * pfbm(u, v, f * 2, f * 2, 3, s + 60)).rem_euclid(1.0);
    let (d, _, id) = pworley(wu, wv, f, f, s);
    if id > share {
        return 0.0;
    }
    let k = id / share.max(1e-3);
    let r = r * (0.25 + 0.75 * k * k * k);
    (1.0 - sst(r * 0.2, r, d)) * (0.45 + 0.55 * k)
}

/// A net of thin cracks: 1 on a crack. Thin where the noise lets it, gone elsewhere.
fn cracks(u: f32, v: f32, f: i32, width: f32, s: u32) -> f32 {
    let wu = u + 0.05 * pfbm(u, v, 7, 7, 6, s + 1);
    let wv = v + 0.05 * pfbm(u, v, 7, 7, 6, s + 2);
    let (f1, f2, _) = pworley(wu.rem_euclid(1.0), wv.rem_euclid(1.0), f, f, s);
    (1.0 - sst(0.0, width, f2 - f1)) * sst(0.12, 0.42, pfbm(u, v, 4, 4, 4, s + 3))
}

fn brick(n: usize) -> Layer {
    surface(n, 3.2, |u, v| {
        let big = pfbm(u, v, 5, 5, 4, 900);
        let mid = pfbm(u, v, 22, 26, 3, 901);
        let sand = pfbm(u, v, 150, 150, 3, 902);
        // drag marks of the wire along the brick, folds of the clay
        let drag = pfbm(u, v, 7, 120, 2, 903);
        let fold = 1.0 - sst(0.0, 0.10, pfbm(u, v, 12, 30, 3, 904).abs());
        let hole = pits(u, v, 46, 0.16, 0.42, 905).max(pits(u, v, 90, 0.22, 0.45, 906) * 0.8);
        // chips of flint and shale, lime specks
        let (gd, _, gid) = pworley(u, v, 70, 70, 907);
        let grit = (1.0 - sst(0.12, 0.26, gd)) * if gid > 0.86 { 1.0 } else { 0.0 };
        let h = 0.55 + 0.10 * big + 0.09 * mid + 0.07 * sand + 0.035 * drag - 0.06 * fold - 0.20 * hole + 0.05 * grit;
        let mut c = GREY * (1.0 + 0.16 * big + 0.12 * mid + 0.13 * sand + 0.05 * drag);
        // kiln flashes: darker and bluer, or paler where salts sat
        c = mix3(c, c * Vec3::new(0.72, 0.76, 0.86), sst(0.18, 0.6, pfbm(u, v, 6, 9, 3, 908)) * 0.8);
        c = mix3(c, Vec3::new(0.62, 0.64, 0.66), sst(0.3, 0.7, pfbm(u, v, 8, 8, 4, 909)) * 0.45);
        c *= 1.0 - 0.45 * hole - 0.22 * fold;
        c = mix3(c, if gid > 0.95 { Vec3::splat(0.85) } else { Vec3::splat(0.22) }, grit * 0.7);
        (c, h, 0.86 + 0.06 * sand + 0.05 * hole)
    })
}

fn render(n: usize) -> Layer {
    surface(n, 3.6, |u, v| {
        let big = pfbm(u, v, 4, 4, 4, 920);
        let mid = pfbm(u, v, 17, 17, 3, 921);
        let (g1, _, i1) = pworley(u, v, 120, 120, 922);
        let (g2, _, i2) = pworley(u, v, 210, 210, 923);
        let grain = (1.0 - sst(0.15, 0.55, g1)) * i1 * 0.7 + (1.0 - sst(0.1, 0.5, g2)) * i2 * 0.5;
        let hole = pits(u, v, 60, 0.10, 0.5, 924);
        // strokes of the float, in arcs
        let arc = pfbm(u + 0.05 * (std::f32::consts::TAU * v).sin(), v, 6, 34, 3, 925);
        let h = 0.42 + 0.10 * big + 0.10 * mid + 0.20 * grain + 0.05 * arc - 0.22 * hole;
        let k = if i1 > 0.8 { 0.78 } else if i1 < 0.12 { 1.22 } else { 1.0 };
        let sand = 1.0 + (k - 1.0) * (1.0 - sst(0.2, 0.45, g1));
        let c = GREY * (1.0 + 0.12 * big + 0.10 * mid + 0.05 * arc) * sand * (1.0 - 0.35 * hole);
        (c, h, 0.93)
    })
}

fn stone(n: usize) -> Layer {
    surface(n, 3.0, |u, v| {
        let big = pfbm(u, v, 3, 4, 5, 940);
        // faint bedding lines
        let bed = pfbm(u + 0.02 * big, v + 0.012 * big, 2, 34, 4, 941);
        let mid = pfbm(u, v, 24, 24, 3, 942);
        let fine = pfbm(u, v, 140, 140, 3, 943);
        // shells and softer spots weathered out, mostly along the beds
        let soft = sst(-0.1, 0.5, bed + 0.5 * big);
        let hole = (pits(u, v, 40, 0.16, 0.45, 944) * soft).max(pits(u, v, 85, 0.20, 0.45, 945) * (0.35 + 0.65 * soft));
        // marks of the chisel, slanting
        let tool = pfbm((u + v).rem_euclid(1.0), v, 80, 5, 2, 946);
        let h = 0.6 + 0.09 * big + 0.05 * bed + 0.07 * mid + 0.05 * fine + 0.035 * tool - 0.22 * hole;
        let mut c = GREY * (1.0 + 0.13 * big + 0.09 * bed + 0.08 * mid + 0.09 * fine);
        c = mix3(c, c * Vec3::new(1.14, 1.0, 0.78), sst(0.1, 0.6, pfbm(u, v, 3, 7, 4, 947)) * 0.7);
        c *= 1.0 - 0.42 * hole;
        (c, h, 0.84 + 0.08 * hole)
    })
}

fn split(n: usize) -> Layer {
    surface(n, 6.0, |u, v| {
        let (wu, wv) = (u + 0.03 * pfbm(u, v, 6, 6, 3, 960), v + 0.03 * pfbm(u, v, 6, 6, 3, 961));
        // broken faces meet in creases: folded noise at three sizes, blunt on top and sharp in the hollows
        let fold = |f: i32, s: u32| pfbm(wu, wv, f, f + 1, 2, s).abs();
        let (a, b, c3) = (fold(5, 962), fold(12, 963), fold(27, 968));
        let big = pfbm(u, v, 4, 4, 5, 964);
        let mid = pfbm(u, v, 18, 20, 4, 965);
        let fine = pfbm(u, v, 120, 120, 3, 966);
        let h = 0.34 + 0.50 * a + 0.24 * b + 0.11 * c3 + 0.12 * big + 0.05 * mid + 0.03 * fine;
        let mut c = GREY * (1.0 + 0.14 * big + 0.11 * mid + 0.10 * fine + 0.16 * (a - 0.2) + 0.12 * (b - 0.2));
        c = mix3(c, c * Vec3::new(1.16, 0.98, 0.76), sst(0.05, 0.55, pfbm(u, v, 4, 5, 4, 967)) * 0.6);
        (c, h, 0.88)
    })
}

fn plaster(n: usize) -> Layer {
    surface(n, 2.4, |u, v| {
        let big = pfbm(u, v, 3, 3, 4, 980);
        let mid = pfbm(u, v, 13, 13, 4, 981);
        let fine = pfbm(u, v, 170, 170, 2, 982);
        // sweeps of the trowel: long shallow scallops crossing one another
        let sweep = |s: u32, tilt: f32| {
            let t = v + tilt * (std::f32::consts::TAU * u).sin() * 0.11 + 0.03 * mid;
            pfbm(u, t.rem_euclid(1.0), 5, 26, 2, s)
        };
        let tro = sweep(983, 1.0).max(sweep(984, -1.0));
        let hair = cracks(u, v, 5, 0.007, 985);
        let chip = pits(u, v, 26, 0.05, 0.30, 986);
        let h = 0.6 + 0.07 * big + 0.05 * mid + 0.06 * tro + 0.025 * fine - 0.10 * hair - 0.18 * chip;
        let c = GREY * (1.0 + 0.055 * big + 0.045 * mid + 0.03 * tro + 0.035 * fine) * (1.0 - 0.26 * hair - 0.18 * chip);
        (c, h, 0.88 - 0.05 * tro)
    })
}

fn concrete(n: usize) -> Layer {
    surface(n, 2.6, |u, v| {
        let big = pfbm(u, v, 3, 3, 5, 1000);
        let flow = pfbm(u + 0.05 * big, v, 9, 3, 4, 1001);
        let mid = pfbm(u, v, 30, 30, 3, 1002);
        let fine = pfbm(u, v, 190, 190, 2, 1003);
        // blow holes: air against the formwork
        let hole = pits(u, v, 34, 0.07, 0.26, 1004).max(pits(u, v, 72, 0.10, 0.34, 1005)).max(pits(u, v, 120, 0.10, 0.40, 1006));
        let hair = cracks(u, v, 3, 0.007, 1007);
        let h = 0.62 + 0.05 * big + 0.05 * mid + 0.035 * fine - 0.34 * hole - 0.10 * hair;
        let mut c = GREY * (1.0 + 0.12 * big + 0.09 * flow + 0.05 * mid + 0.05 * fine);
        c = mix3(c, c * Vec3::new(1.06, 1.0, 0.9), sst(0.0, 0.5, flow));
        c *= (1.0 - 0.45 * hole) * (1.0 - 0.28 * hair);
        (c, h, 0.84 + 0.06 * mid)
    })
}

fn wood(n: usize) -> Layer {
    surface(n, 2.8, |u, v| {
        // knots push the grain aside
        let mut uu = u + 0.012 * pfbm(u, v, 3, 2, 3, 1020);
        let (kd, _, kid) = pworley(u, v, 5, 3, 1021);
        let knot = if kid > 0.62 { 1.0 - sst(0.05, 0.13, kd) } else { 0.0 };
        if kid > 0.62 {
            uu += 0.022 * (-kd * kd * 26.0).exp() * if kid > 0.8 { 1.0 } else { -1.0 };
        }
        let uu = uu.rem_euclid(1.0);
        // rings: broad pale early wood, narrow dark late wood
        let ring = pfbm(uu, v, 26, 2, 3, 1022);
        let late = sst(0.12, 0.45, ring);
        let fibre = pfbm(uu, v, 210, 7, 3, 1023);
        // checks: the board splits along the grain as it dries
        let check = (1.0 - sst(0.0, 0.05, pfbm(uu, v, 34, 3, 3, 1024).abs())) * sst(0.15, 0.5, pfbm(u, v, 7, 3, 3, 1025));
        let big = pfbm(u, v, 3, 3, 3, 1026);
        let h = 0.5 + 0.16 * late + 0.10 * fibre + 0.05 * big - 0.45 * check + 0.06 * knot;
        let mut c = GREY * (1.0 + 0.12 * big - 0.22 * late + 0.16 * fibre);
        c = mix3(c, c * Vec3::new(1.08, 0.98, 0.84), 1.0 - late);
        c *= (1.0 - 0.55 * check) * (1.0 - 0.45 * knot);
        (c, h, 0.8 + 0.08 * fibre)
    })
}

fn slate(n: usize) -> Layer {
    surface(n, 2.2, |u, v| {
        // thin leaves of rock broken off in steps
        let w = pfbm(u, v, 5, 4, 5, 1040) + 0.35 * pfbm(u, v, 24, 20, 3, 1041);
        let q = w * 7.0;
        let step = (q.floor() + sst(0.0, 0.16, q.fract())) / 7.0;
        let fine = pfbm(u, v, 160, 110, 3, 1042);
        let run = pfbm(u, v, 40, 8, 3, 1043);
        let big = pfbm(u, v, 3, 3, 4, 1044);
        let h = 0.5 + 0.34 * step + 0.05 * fine + 0.04 * run;
        let mut c = GREY * (1.0 + 0.16 * step + 0.10 * run + 0.08 * fine + 0.10 * big);
        c = mix3(c, c * Vec3::new(1.2, 1.0, 0.78), sst(0.25, 0.6, pfbm(u, v, 5, 6, 4, 1045)) * 0.6);
        (c, h, 0.62 + 0.10 * fine + 0.06 * big)
    })
}

fn paint(n: usize) -> Layer {
    surface(n, 0.22, |u, v| {
        let brush = pfbm(u, v, 130, 4, 3, 1060);
        let big = pfbm(u, v, 4, 4, 4, 1061);
        // where it flakes: along cracks in the film, in clumps
        let (f1, f2, id) = pworley((u + 0.02 * big).rem_euclid(1.0), v, 26, 11, 1062);
        let clump = pfbm(u, v, 5, 3, 5, 1063) * 0.5 + 0.5;
        let hold = (clump * 0.75 + 0.18 * id + 0.12 * sst(0.0, 0.3, f2 - f1) - 0.03 * f1).clamp(0.0, 1.0);
        let c = GREY * (1.0 + 0.045 * big + 0.05 * brush);
        // (the height is the holding power, too jumpy for a normal map: a faint one)
        (c, hold, 0.42 + 0.07 * brush + 0.08 * big)
    })
}

fn grime(n: usize) -> Layer {
    let mut l = surface(n, 0.0, |u, v| {
        // runs: long thin tongues that start at different heights and thin out downwards
        let col = pfbm(u, v, 70, 2, 3, 1080) + 0.6 * pfbm(u, v, 170, 3, 2, 1081);
        let len = pfbm(u, v, 34, 3, 3, 1082);
        let runs = sst(0.05, 0.75, col + 0.8 * len);
        let soot = sst(-0.35, 0.65, pfbm(u, v, 3, 3, 6, 1083) + 0.25 * pfbm(u, v, 40, 30, 3, 1084));
        // lichen: rosettes in colonies
        let colony = sst(0.0, 0.45, pfbm(u, v, 5, 5, 4, 1085));
        let (d, _, id) = pworley((u + 0.006 * col).rem_euclid(1.0), v, 95, 95, 1086);
        let (d2, _, id2) = pworley(u, (v + 0.006 * col).rem_euclid(1.0), 41, 41, 1087);
        let ros = (1.0 - sst(0.22, 0.42, d)) * id.powi(2) + (1.0 - sst(0.20, 0.40, d2)) * id2.powi(4);
        let speck = pfbm(u, v, 200, 200, 2, 1088) * 0.5 + 0.5;
        (Vec3::new(runs, soot, (ros * colony).min(1.0)), speck, 0.0)
    });
    let crack: Vec<(f32, f32)> = (0..n * n).into_par_iter().map(|i| {
        let (u, v) = ((i % n) as f32 / n as f32, (i / n) as f32 / n as f32);
        let c = cracks(u, v, 5, 0.006, 1090).max(cracks(u, v, 11, 0.008, 1094) * 0.7);
        let p = pfbm(u, v, 6, 6, 6, 1098) * 0.5 + 0.5;
        (c, p)
    }).collect();
    for (b, (c, p)) in l.b.iter_mut().zip(crack) {
        *b = [0.5, 0.5, c, p];
    }
    l
}

fn metal(n: usize) -> Layer {
    surface(n, 0.8, |u, v| {
        let big = pfbm(u, v, 3, 3, 4, 1100);
        let run = pfbm(u, v, 60, 3, 4, 1101);
        let dent = pfbm(u, v, 5, 6, 2, 1102);
        // scuffs: short bright scratches in cells
        let (d, _, id) = pworley(u, v, 14, 14, 1103);
        let a = id * 6.2832;
        let line = pfbm((u + a.sin() * 0.3 * v).rem_euclid(1.0), v, 220, 6, 1, 1104);
        let scr = sst(0.72, 0.9, line) * (1.0 - sst(0.2, 0.5, d)) * if hashf((id * 997.0) as i32, 3, 1105) > 0.6 { 1.0 } else { 0.0 };
        let c = GREY * (1.0 + 0.07 * big + 0.08 * run + 0.2 * scr);
        (c, 0.5 + 0.35 * dent + 0.02 * run, 0.42 + 0.09 * big + 0.10 * run - 0.1 * scr)
    })
}

fn thatch(n: usize) -> Layer {
    surface(n, 6.0, |u, v| {
        let uu = (u + 0.014 * pfbm(u, v, 6, 3, 3, 1120) + 0.0035 * pfbm(u, v, 40, 7, 3, 1126)).rem_euclid(1.0);
        // stems: a column each, broken into lengths, lying at different depths
        let k = 230.0;
        let x = uu * k;
        let i = x.floor() as i32;
        let hs = hashf(i.rem_euclid(230), 1, 1121);
        let y = v * 5.0 + hs * 5.0;
        let len = hashf(i.rem_euclid(230), (y.floor() as i32).rem_euclid(5), 1122);
        let across = (x.fract() - 0.5).abs() * 2.0;
        let stem = (1.0 - across * across).max(0.0).sqrt();
        let clump = pfbm(u, v, 9, 5, 4, 1123);
        let fine = pfbm(uu, v, 300, 14, 2, 1124);
        let tip = 1.0 - sst(0.0, 0.05, y.fract());
        let h = 0.30 + 0.16 * stem + 0.20 * len + 0.26 * clump + 0.04 * fine - 0.12 * tip;
        let c = GREY * (0.62 + 0.62 * len + 0.22 * clump + 0.12 * fine) * (0.68 + 0.32 * stem) * (1.0 - 0.45 * tip);
        (c * Vec3::new(1.04, 1.0, 0.92), h, 0.95)
    })
}

/// A photo scan of the ground (assets/scans/ground) as a layer.
fn scan(name: &str, n: usize) -> Layer {
    crate::scans::load("ground", name, Some(n as u32)).expect("a scan built into the engine").layer()
}

/// One size of stone in a mix, `f` of them along an edge: how much of this spot one covers (0..1), its height and its tone.
fn stones(u: f32, v: f32, f: i32, share: f32, s: u32) -> (f32, f32, f32) {
    // (broken stone: the noise takes the round off its outline)
    let w = 0.30 / f as f32;
    let wu = (u + w * pfbm(u, v, f * 2, f * 2, 2, s + 1)).rem_euclid(1.0);
    let wv = (v + w * pfbm(u, v, f * 2, f * 2, 2, s + 2)).rem_euclid(1.0);
    let (f1, f2, id) = pworley(wu, wv, f, f, s);
    if id > share {
        return (0.0, 0.0, 0.0);
    }
    let own = (id * 977.0).fract();
    let size = 0.30 + 0.22 * (id * 391.0).fract();
    let edge = (size - f1).min((f2 - f1) * 0.6);
    let on = sst(0.0, 0.07, edge);
    (on, on * (0.75 + 0.25 * sst(0.0, 0.2, edge)) * (0.7 + 0.3 * own), own)
}

/// The colour of a chip: mostly greys, some rusty or bluish, the odd one nearly white.
fn chip(own: f32) -> Vec3 {
    let hue = (own * 53.0).fract();
    let tone = 0.62 + 0.55 * (own * 17.0).fract();
    let c = Vec3::splat(tone);
    if hue > 0.93 {
        Vec3::new(1.55, 1.52, 1.45)
    } else if hue > 0.72 {
        c * Vec3::new(1.13, 0.98, 0.84)
    } else if hue < 0.22 {
        c * Vec3::new(0.93, 1.0, 1.08)
    } else {
        c
    }
}

// (These three lie on wide open ground: anything that catches the eye would repeat every metre and a half. So nothing
// larger than a few centimetres is in them; stains, cracks and wear are the shader's.)
fn asphalt(n: usize) -> Layer {
    surface(n, 2.6, |u, v| {
        let sand = pfbm(u, v, 230, 230, 2, 1140);
        let mid = pfbm(u, v, 40, 40, 3, 1141);
        // tar and sand, then the fine stones, then the coarse ones on top
        let mut c = Vec3::splat(0.46) * (1.0 + 0.30 * sand + 0.10 * mid);
        let mut h = 0.30 + 0.09 * sand + 0.05 * mid;
        let mut rough = 0.93;
        for (f, share, s) in [(170, 0.75, 1142), (105, 0.72, 1146)] {
            let (on, top, own) = stones(u, v, f, share, s);
            c = mix3(c, chip(own) * (1.0 + 0.10 * sand), on);
            // (rolled: the tops all end at one level)
            h = h + (0.42 + 0.26 * top - h) * on;
            rough += (0.76 + 0.12 * own - rough) * on;
        }
        (c, h, rough)
    })
}

fn pave(n: usize) -> Layer {
    surface(n, 1.7, |u, v| {
        let mid = pfbm(u, v, 26, 26, 4, 1150);
        let fine = pfbm(u, v, 240, 240, 2, 1151);
        // the paste has worn away in places and shows the sand
        let worn = sst(-0.15, 0.35, pfbm(u, v, 9, 9, 5, 1152));
        let (g1, _, i1) = pworley(u, v, 200, 200, 1153);
        let grain = (1.0 - sst(0.18, 0.5, g1)) * (0.35 + 0.65 * worn);
        let (on, top, own) = stones(u, v, 90, 0.16, 1154);
        let on = on * worn;
        let hole = pits(u, v, 80, 0.10, 0.30, 1157);
        let mut c = GREY * (1.0 + 0.07 * mid + 0.08 * fine) * (1.0 + (i1 - 0.5) * 0.55 * grain);
        c = mix3(c, GREY * chip(own) * 0.95, on * 0.7);
        c *= 1.0 - 0.45 * hole;
        (c, 0.5 + 0.05 * mid + 0.05 * fine + 0.12 * grain + 0.10 * top * on - 0.32 * hole, 0.90 - 0.06 * on)
    })
}

fn soil(n: usize) -> Layer {
    surface(n, 4.0, |u, v| {
        let mid = pfbm(u, v, 14, 14, 5, 1160);
        let fine = pfbm(u, v, 180, 180, 3, 1161);
        // crumbs pressed flat, dust in between
        let (c1, c2, ci) = pworley((u + 0.01 * mid).rem_euclid(1.0), (v + 0.01 * fine).rem_euclid(1.0), 60, 60, 1162);
        let crumb = sst(0.02, 0.22, c2 - c1) * ci;
        let mut c = GREY * (1.0 + 0.16 * mid + 0.16 * fine + 0.20 * (crumb - 0.4));
        let mut h = 0.38 + 0.20 * mid + 0.07 * fine + 0.12 * crumb;
        let mut rough = 0.95;
        for (f, share, s) in [(140, 0.30, 1163), (62, 0.13, 1167)] {
            let (on, top, own) = stones(u, v, f, share, s);
            // (half buried: the earth lies on their edges)
            let on = on * sst(0.0, 0.5, top);
            c = mix3(c, GREY * chip(own) * 1.05, on * 0.85);
            h += 0.17 * top * on;
            rough += (0.84 - rough) * on;
        }
        (c, h, rough)
    })
}

pub fn build(n: usize) -> Vec<Layer> {
    let jobs: [fn(usize) -> Layer; COUNT] = [brick, render, stone, split, plaster, concrete, wood, slate, paint, grime, metal, thatch, asphalt, pave, soil, |n| scan("soil", n), |n| scan("turf", n)];
    let mut out: Vec<Layer> = jobs.par_iter().map(|j| j(n)).collect();
    // the tint must leave a material's mean colour alone: 0.5 on average (the stains are no tint)
    for (i, l) in out.iter_mut().enumerate() {
        if i == S_GRIME {
            continue;
        }
        let mut mean = [0.0f64; 3];
        for p in &l.a {
            for c in 0..3 {
                mean[c] += p[c] as f64;
            }
        }
        for p in l.a.iter_mut() {
            for c in 0..3 {
                p[c] = (p[c] as f64 * 0.5 * (n * n) as f64 / mean[c].max(1e-6)) as f32;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shader_knows_the_sizes() {
        let src = include_str!("../shaders/entity.wgsl");
        for (i, name) in ["S_BRICK", "S_RENDER", "S_STONE", "S_SPLIT", "S_PLASTER", "S_CONCRETE", "S_WOOD", "S_SLATE", "S_PAINT", "S_GRIME", "S_METAL", "S_THATCH", "S_ASPHALT", "S_PAVE", "S_SOIL", "S_FIELD", "S_TURF"].iter().enumerate() {
            assert!(src.contains(&format!("const {name}: i32 = {i};")), "{name}");
        }
        let list = src.split("const SURF_TILE = array<f32, ").nth(1).and_then(|s| s.split('(').nth(1)).and_then(|s| s.split(')').next()).unwrap();
        let v: Vec<f32> = list.split(',').map(|x| x.trim().parse().unwrap()).collect();
        assert_eq!(v, TILE_M);
    }

    #[test]
    fn layers_tile_and_keep_the_colour() {
        for (i, l) in build(128).iter().enumerate() {
            assert!(l.a.iter().chain(&l.b).flatten().all(|x| x.is_finite()), "layer {i}");
            if i != S_GRIME {
                let m = l.a.iter().map(|p| p[1]).sum::<f32>() / l.a.len() as f32;
                assert!((m - 0.5).abs() < 0.01, "layer {i}: mean tint {m}");
            }
        }
    }
}
