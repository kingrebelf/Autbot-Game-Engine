//! What stands in the grounds of a public building: the settling tanks, filter beds and digesters of water and sewage
//! works, the wall and watch towers of a prison. `settlement.rs` finds the room for them, `kit::prop_m` hands their
//! modelling to `prop`.

use super::kit::{Kb, Mat, M_BRICK, M_CONCRETE, M_DIRT, M_GLASS, M_METAL, M_PAINT, M_ROOFING, M_STONE};
use glam::Vec3;
use std::f32::consts::TAU;

/// Length of one piece of prison wall (m).
pub const WALL_PIECE_M: f32 = 6.0;

pub const KINDS: [&str; 5] = ["settling_tank", "filter_bed", "digester", "prison_wall", "watch_tower"];

/// The footprint of one of them, [along x, along z] in metres.
pub fn footprint(kind: &str) -> [f32; 2] {
    match kind {
        "settling_tank" => [21.0, 21.0],
        "filter_bed" => [24.0, 13.0],
        "digester" => [15.0, 15.0],
        "prison_wall" => [WALL_PIECE_M, 0.5],
        _ => [3.6, 3.6],
    }
}

/// The plant behind a works, the most wanted first.
pub fn plant(building: &str, era: &str) -> &'static [&'static str] {
    match (building, era) {
        ("sewage_works", "industrial") => &["settling_tank", "filter_bed", "settling_tank", "filter_bed"],
        ("sewage_works", _) => &["settling_tank", "settling_tank", "digester", "settling_tank", "digester", "filter_bed"],
        ("water_treatment", _) => &["filter_bed", "filter_bed", "settling_tank", "filter_bed"],
        _ => &[],
    }
}

/// An upright wall round a circle, seen from inside or out.
fn tube(k: &mut Kb, r: f32, y: [f32; 2], out: bool, m: &Mat) {
    let n = 40;
    for i in 0..n {
        let d = |j: usize| Vec3::new((j as f32 / n as f32 * TAU).cos(), 0.0, (j as f32 / n as f32 * TAU).sin());
        let (a, b) = (d(i), d(i + 1));
        let l = TAU * r / n as f32;
        let (u0, u1) = (l * i as f32, l * (i + 1) as f32);
        k.quad_uv([a * r + Vec3::Y * y[0], b * r + Vec3::Y * y[0], b * r + Vec3::Y * y[1], a * r + Vec3::Y * y[1]], [[u0, y[0]], [u1, y[0]], [u1, y[1]], [u0, y[1]]], (a + b).normalize() * if out { 1.0 } else { -1.0 }, m, [1.0; 4]);
    }
}

/// A flat ring (a disc with r0 = 0) at height `y`.
fn annulus(k: &mut Kb, r0: f32, r1: f32, y: f32, m: &Mat) {
    let n = 40;
    for i in 0..n {
        let d = |j: usize| Vec3::new((j as f32 / n as f32 * TAU).cos(), 0.0, (j as f32 / n as f32 * TAU).sin());
        let (a, b) = (d(i), d(i + 1));
        let p = [a * r0, b * r0, b * r1, a * r1].map(|q| q + Vec3::Y * y);
        if r0 > 0.0 {
            k.quad_uv(p, p.map(|q| [q.x, q.z]), Vec3::Y, m, [1.0; 4]);
        } else {
            k.tri_uv([p[0], p[2], p[3]], [[0.0; 2], [p[2].x, p[2].z], [p[3].x, p[3].z]], Vec3::Y, m);
        }
    }
}

fn rail(k: &mut Kb, a: Vec3, b: Vec3, m: &Mat) {
    let n = (a.distance(b) / 1.6).ceil().max(1.0) as usize;
    let side = (b - a).cross(Vec3::Y).normalize_or(Vec3::X);
    for i in 0..=n {
        let p = a.lerp(b, i as f32 / n as f32);
        k.beam(p, p + Vec3::Y * 1.08, side, 0.045, 0.045, m);
    }
    for y in [0.55, 1.08] {
        k.beam(a + Vec3::Y * y, b + Vec3::Y * y, side, 0.045, 0.045, m);
    }
}

/// Mesh, box size and the height of the box's middle; None for a kind that is not from here.
pub fn prop(kind: &str, era: &str, seed: u64) -> Option<(Kb, Vec3, f32)> {
    let mut k = Kb::default();
    let old = matches!(era, "prehistoric" | "ancient" | "medieval" | "early_modern" | "industrial");
    let conc = Mat::new(M_CONCRETE, [0.62, 0.61, 0.57]);
    let brick = Mat::new(M_BRICK, [0.5, 0.33, 0.26]);
    let rim = if old { brick } else { conc };
    let steel = Mat::new(M_METAL, [0.56, 0.58, 0.58]);
    let iron = Mat::new(M_METAL, [0.13, 0.14, 0.15]);
    // still, dark water: a mirror with nothing behind it
    let water = |c: [f32; 3]| Mat::new(M_GLASS, c).layer(255);
    Some(match kind {
        "settling_tank" => {
            let r = 10.0;
            tube(&mut k, r, [-0.8, 1.1], true, &rim);
            tube(&mut k, r - 0.35, [0.0, 1.1], false, &rim);
            annulus(&mut k, r - 0.35, r, 1.1, &conc);
            annulus(&mut k, 0.0, r - 0.35, 0.62, &water([0.2, 0.25, 0.2]));
            // the weir and its gutter
            tube(&mut k, r - 1.2, [0.5, 0.78], true, &steel);
            tube(&mut k, r - 1.24, [0.5, 0.78], false, &steel);
            // the bridge from the rim to the pier in the middle, with the scraper's drive on it
            k.prism(Vec3::ZERO, 0.8, 0.0, 1.35, 16, &conc, true);
            k.prism(Vec3::ZERO, 1.7, 0.45, 0.95, 20, &steel, false);
            let (x0, x1) = (-r - 0.2, 0.7);
            k.aabb(Vec3::new(x0, 1.32, -0.55), Vec3::new(x1, 1.42, 0.55), &steel);
            for z in [-0.55f32, 0.55] {
                k.aabb(Vec3::new(x0, 1.12, z - 0.05), Vec3::new(x1, 1.4, z + 0.05), &steel);
                rail(&mut k, Vec3::new(x0, 1.42, z), Vec3::new(x1, 1.42, z), &if old { iron } else { steel });
            }
            for i in 0..4 {
                k.aabb(Vec3::new(x0 - 0.3 * (4 - i) as f32, 0.0, -0.5), Vec3::new(x0 - 0.3 * (3 - i) as f32, 0.33 * (i + 1) as f32, 0.5), &conc);
            }
            k.aabb(Vec3::new(-0.35, 1.42, -0.3), Vec3::new(0.35, 1.85, 0.3), &Mat::new(M_PAINT, if old { [0.16, 0.26, 0.2] } else { [0.13, 0.3, 0.5] }));
            // scraper arms under the bridge
            k.beam(Vec3::new(0.0, 0.7, -r + 1.6), Vec3::new(0.0, 0.7, r - 1.6), Vec3::X, 0.12, 0.12, &steel);
            (k, Vec3::new(22.6, 2.5, 20.0), 1.25)
        }
        "filter_bed" => {
            // three open beds in a row, a valve walk along the front
            let (w, d) = (24.0f32, 12.0f32);
            let (hw, hd) = (w * 0.5, d * 0.5);
            for z in [-hd, hd - 0.4] {
                k.aabb(Vec3::new(-hw, -0.8, z), Vec3::new(hw, 0.95, z + 0.4), &rim);
                k.aabb(Vec3::new(-hw - 0.05, 0.95, z - 0.05), Vec3::new(hw + 0.05, 1.07, z + 0.45), &conc);
            }
            for i in 0..4 {
                let x = -hw + (w - 0.4) * i as f32 / 3.0;
                k.aabb(Vec3::new(x, -0.8, -hd + 0.4), Vec3::new(x + 0.4, 0.95, hd - 0.4), &rim);
                k.aabb(Vec3::new(x - 0.05, 0.95, -hd + 0.4), Vec3::new(x + 0.45, 1.07, hd - 0.4), &conc);
            }
            for i in 0..3 {
                let x0 = -hw + 0.4 + (w - 0.4) * i as f32 / 3.0;
                let x1 = x0 + (w - 0.4) / 3.0 - 0.4;
                // one bed is drained and being raked, now and then
                let dry = seed % 3 == i as u64;
                let m = if dry { Mat::new(M_DIRT, [0.62, 0.54, 0.4]) } else { water([0.17, 0.27, 0.26]) };
                let y = if dry { 0.18 } else { 0.66 };
                k.quad_uv([Vec3::new(x0, y, -hd + 0.4), Vec3::new(x1, y, -hd + 0.4), Vec3::new(x1, y, hd - 0.4), Vec3::new(x0, y, hd - 0.4)], [[x0, 0.0], [x1, 0.0], [x1, d], [x0, d]], Vec3::Y, &m, [1.0; 4]);
                // a valve pillar with its wheel at the head of each bed
                let c = Vec3::new((x0 + x1) * 0.5, 1.07, -hd + 0.2);
                k.prism(c, 0.07, 0.0, 0.95, 8, &iron, true);
                k.prism(c, 0.24, 0.9, 0.94, 14, &Mat::new(M_PAINT, [0.6, 0.12, 0.08]), true);
            }
            rail(&mut k, Vec3::new(-hw, 1.07, hd - 0.05), Vec3::new(hw, 1.07, hd - 0.05), &if old { iron } else { steel });
            (k, Vec3::new(24.1, 2.2, 12.1), 1.1)
        }
        "digester" => {
            let r = 6.5;
            let clad = Mat::new(M_METAL, [0.52, 0.58, 0.55]).layer(1);
            tube(&mut k, r, [-0.8, 7.5], true, &clad);
            tube(&mut k, r + 0.12, [7.2, 7.6], true, &steel);
            annulus(&mut k, r - 0.1, r + 0.12, 7.6, &steel);
            // the gas holder's low dome
            let n = 6;
            let at = |i: usize| (r * (i as f32 / n as f32 * TAU * 0.25).cos(), 7.5 + 2.4 * (i as f32 / n as f32 * TAU * 0.25).sin());
            for i in 0..n {
                let ((r0, y0), (r1, y1)) = (at(i), at(i + 1));
                for j in 0..32 {
                    let d = |q: usize| Vec3::new((q as f32 / 32.0 * TAU).cos(), 0.0, (q as f32 / 32.0 * TAU).sin());
                    let (a, b) = (d(j), d(j + 1));
                    let nn = ((a + b) * 0.5 * (y1 - y0) + Vec3::Y * (r0 - r1)).normalize_or(Vec3::Y);
                    k.quad_uv([a * r0 + Vec3::Y * y0, b * r0 + Vec3::Y * y0, b * r1 + Vec3::Y * y1, a * r1 + Vec3::Y * y1], [[0.0, y0], [1.2, y0], [1.2, y1], [0.0, y1]], nn, &Mat::new(M_ROOFING, [0.72, 0.74, 0.7]), [1.0; 4]);
                }
            }
            // a stair winding up the side
            for i in 0..34 {
                let a = 0.4 + i as f32 * 0.062;
                let (t, o) = (Vec3::new(-a.sin(), 0.0, a.cos()), Vec3::new(a.cos(), 0.0, a.sin()));
                let c = o * (r + 0.5) + Vec3::Y * (0.22 * (i + 1) as f32);
                k.obox(c, [t, Vec3::Y, t.cross(Vec3::Y)], Vec3::new(0.2, 0.02, 0.45), &steel);
                if i % 3 == 0 {
                    k.beam(c + o * 0.43, c + o * 0.43 + Vec3::Y * 1.05, t, 0.04, 0.04, &steel);
                }
                k.obox(c + o * 0.43 + Vec3::Y * 1.05, [t, Vec3::Y, t.cross(Vec3::Y)], Vec3::new(0.24, 0.025, 0.025), &steel);
            }
            k.prism(Vec3::new(0.0, 0.0, 0.0), 0.35, 9.8, 10.6, 12, &steel, true);
            (k, Vec3::new(14.9, 10.6, 14.9), 5.3)
        }
        "prison_wall" => {
            let l = WALL_PIECE_M * 0.5;
            if old {
                k.aabb(Vec3::new(-l - 0.05, -1.4, -0.3), Vec3::new(l + 0.05, 5.4, 0.3), &brick);
                k.aabb(Vec3::new(-l - 0.05, -1.4, -0.42), Vec3::new(l + 0.05, 0.5, 0.42), &brick);
                k.aabb(Vec3::new(-0.4, 0.5, -0.45), Vec3::new(0.4, 5.1, 0.45), &brick);
                // a rounded stone coping that gives no grip
                for i in 0..5 {
                    let a = i as f32 / 5.0 * TAU * 0.5;
                    let b = (i + 1) as f32 / 5.0 * TAU * 0.5;
                    let p = |t: f32, x: f32| Vec3::new(x, 5.4 + 0.3 * t.sin(), 0.42 * t.cos());
                    let mid = (a + b) * 0.5;
                    k.quad_uv([p(a, -l - 0.05), p(a, l + 0.05), p(b, l + 0.05), p(b, -l - 0.05)], [[0.0, a], [6.0, a], [6.0, b], [0.0, b]], Vec3::new(0.0, mid.sin(), mid.cos()), &Mat::new(M_STONE, [0.64, 0.62, 0.57]), [1.0; 4]);
                }
            } else {
                // concrete panels between posts under a smooth steel drum
                for x in [-l, 0.0] {
                    k.aabb(Vec3::new(x + 0.14, -1.4, -0.09), Vec3::new(x + l - 0.14, 4.9, 0.09), &conc);
                    k.aabb(Vec3::new(x - 0.14, -1.4, -0.19), Vec3::new(x + 0.14, 5.0, 0.19), &conc);
                    for y in [1.2, 2.5, 3.8] {
                        k.aabb(Vec3::new(x + 0.14, y, -0.1), Vec3::new(x + l - 0.14, y + 0.03, 0.1), &Mat::new(M_CONCRETE, [0.4, 0.4, 0.38]));
                    }
                }
                let n = 10;
                for i in 0..n {
                    let d = |j: usize| Vec3::new(0.0, (j as f32 / n as f32 * TAU).cos(), (j as f32 / n as f32 * TAU).sin());
                    let (a, b) = (d(i), d(i + 1));
                    let p = |q: Vec3, x: f32| Vec3::new(x, 5.15, 0.0) + q * 0.3;
                    k.quad_uv([p(a, -l), p(a, l), p(b, l), p(b, -l)], [[0.0, 0.0], [6.0, 0.0], [6.0, 0.2], [0.0, 0.2]], (a + b).normalize(), &steel, [1.0; 4]);
                }
            }
            (k, Vec3::new(6.1, 7.1, 0.9), 2.15)
        }
        "watch_tower" => {
            let leg = if old { brick } else { conc };
            k.aabb(Vec3::new(-1.2, -1.4, -1.2), Vec3::new(1.2, 6.6, 1.2), &leg);
            k.aabb(Vec3::new(-1.8, 6.6, -1.8), Vec3::new(1.8, 6.8, 1.8), &conc);
            k.aabb(Vec3::new(-1.6, 6.8, -1.6), Vec3::new(1.6, 7.7, 1.6), &leg);
            let mut glass = Mat::new(M_GLASS, [0.55, 0.65, 0.65]);
            glass.layer = 255;
            k.aabb(Vec3::new(-1.5, 7.7, -1.5), Vec3::new(1.5, 8.9, 1.5), &glass);
            for x in [-1.6f32, 1.45] {
                for z in [-1.6f32, 1.45] {
                    k.aabb(Vec3::new(x, 7.7, z), Vec3::new(x + 0.15, 8.9, z + 0.15), &iron);
                }
            }
            k.aabb(Vec3::new(-2.0, 8.9, -2.0), Vec3::new(2.0, 9.1, 2.0), &Mat::new(M_ROOFING, [0.35, 0.36, 0.37]));
            // a searchlight on the roof and the door at the foot
            k.prism(Vec3::ZERO, 0.08, 9.1, 9.6, 8, &iron, false);
            k.beam(Vec3::new(0.0, 9.75, -0.3), Vec3::new(0.0, 9.65, 0.35), Vec3::X, 0.5, 0.5, &iron);
            k.aabb(Vec3::new(-0.5, 0.0, 1.2), Vec3::new(0.5, 2.1, 1.25), &Mat::new(M_PAINT, [0.2, 0.24, 0.28]));
            (k, Vec3::new(4.0, 11.4, 4.0), 4.3)
        }
        _ => return None,
    })
}
