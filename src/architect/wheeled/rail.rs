//! Goods wagons for the railway: a frame with buffers on axles or bogies, and a body for what they carry.

use super::carts::shade;
use super::lorries::container;
use super::shop::*;
use crate::vehicle::procedural::coach::mix;
use crate::vehicle::procedural::piece::*;
use crate::vehicle::procedural::sheet::grid;
use glam::DVec3;

/// What a wagon is built for.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Load {
    Boxes,
    Oil,
    Coal,
    Goods,
}

/// Half the distance between the wheels' middles, and the wheels' size.
pub(super) const GAUGE: f64 = 0.75;
const R: f64 = 0.46;

/// A pair of wheels on their axle: coned treads with a flange on the inner side.
fn wheelset(s: &mut Shop, y: f64) {
    let rust = bright([0.30, 0.24, 0.20], 0.6);
    let worn = bright([0.62, 0.61, 0.60], 0.25);
    s.both(|s| {
        let c = d(GAUGE, y, R);
        s.turn(c, DVec3::X, 22, &[(R - 0.002, 0.065), (R, -0.035)], worn, (1.0, 0.0));
        s.turn(c, DVec3::X, 22, &[(R, -0.035), (R + 0.027, -0.048), (R + 0.027, -0.060), (R - 0.05, -0.068)], worn, (0.6, -0.4));
        s.turn(c, DVec3::X, 22, &[(R - 0.002, 0.065), (R - 0.065, 0.062)], worn, (0.0, 1.0));
        s.turn(c, DVec3::X, 22, &[(R - 0.065, 0.062), (R - 0.085, 0.010), (0.15, 0.030), (0.12, 0.075), (0.06, 0.08)], rust, (0.0, 1.0));
        s.turn(c, DVec3::X, 16, &[(R - 0.05, -0.068), (0.06, -0.05)], rust, (0.0, -1.0));
    });
    s.rod(&[d(-1.05, y, R), d(1.05, y, R)], 0.065, 8, rust);
}

/// An axle box with its cover.
fn axle_box(s: &mut Shop, x: f64, y: f64) {
    let m = frame();
    s.bx(d(x, y, R), d(0.16, 0.24, 0.26), 0.025, m);
    s.bx(d(x + 0.088, y, R - 0.01), d(0.02, 0.19, 0.18), 0.008, shade(m, 1.4));
    for z in [-0.07, 0.07] {
        s.stud(d(x + 0.098, y, R + z), DVec3::X, 0.014, iron());
    }
}

/// A single axle under long leaf springs, held by plates of the frame.
fn plain_axle(s: &mut Shop, y: f64, z: f64) {
    wheelset(s, y);
    let m = frame();
    s.both(|s| {
        axle_box(s, 1.02, y);
        s.leaf_spring(d(1.02, y, R + 0.17), 0.52, (z - 0.15 - R - 0.17).max(0.10), 0.085, 5);
        // the horn plate: a W of iron
        for q in [-1.0, 1.0] {
            s.beam(d(0.93, y + q * 0.15, R - 0.20), d(0.93, y + q * 0.17, z), DVec3::X, 0.07, 0.016, 0.0, m);
            s.beam(d(0.93, y + q * 0.17, R - 0.10), d(0.93, y + q * 0.52, z), DVec3::X, 0.055, 0.016, 0.0, m);
        }
        s.bx(d(0.93, y, R - 0.20), d(0.02, 0.34, 0.05), 0.0, m);
        // brake block and hanger
        s.bx(d(GAUGE, y + R + 0.05, R + 0.02), d(0.09, 0.05, 0.28), 0.01, iron());
        s.beam(d(GAUGE, y + R + 0.07, R + 0.10), d(GAUGE, y + R + 0.05, z), DVec3::X, 0.03, 0.03, 0.0, iron());
    });
}

/// A cast bogie with two axles 1.8 m apart.
pub(super) fn bogie(s: &mut Shop, y: f64, z: f64) {
    let m = frame();
    for q in [-0.9, 0.9] {
        wheelset(s, y + q);
    }
    s.both(|s| {
        for q in [-0.9, 0.9] {
            axle_box(s, 1.02, y + q);
        }
        // side frame: a truss with windows for the springs
        let t = 0.11;
        s.across(&[(y - 1.10, R + 0.10), (y - 0.62, R + 0.12), (y - 0.40, R + 0.28), (y + 0.40, R + 0.28), (y + 0.62, R + 0.12), (y + 1.10, R + 0.10), (y + 1.10, R + 0.26), (y + 0.45, R + 0.42), (y - 0.45, R + 0.42), (y - 1.10, R + 0.26)], 1.02 - t * 0.5, 1.02 + t * 0.5, m);
        s.across(&[(y - 0.66, R + 0.14), (y - 0.36, R - 0.20), (y + 0.36, R - 0.20), (y + 0.66, R + 0.14), (y + 0.50, R + 0.16), (y + 0.30, R - 0.09), (y - 0.30, R - 0.09), (y - 0.50, R + 0.16)], 1.02 - t * 0.4, 1.02 + t * 0.4, m);
        for q in [-0.22, 0.0, 0.22] {
            // coils: rings standing for the turns of the spring
            let line: Vec<(f64, f64)> = (0..=8).map(|i| (if i % 2 == 0 { 0.080 } else { 0.062 }, i as f64 / 8.0)).collect();
            s.drum(d(1.02, y + q, R - 0.09), d(1.02, y + q, R + 0.28), &line, 9, iron());
        }
        s.bx(d(GAUGE, y + 0.9 - R - 0.05, R + 0.02), d(0.09, 0.05, 0.28), 0.01, iron());
        s.bx(d(GAUGE, y - 0.9 + R + 0.05, R + 0.02), d(0.09, 0.05, 0.28), 0.01, iron());
    });
    s.bx(d(0.0, y, R + 0.32), d(2.1, 0.32, 0.18), 0.02, m);
    s.drum(d(0.0, y, R + 0.41), d(0.0, y, z), &[(0.20, 0.0), (0.20, 1.0)], 14, m);
}

/// Buffers, coupling hook, hoses and lamp irons at one end (`o` -1 or 1).
pub(super) fn headstock(s: &mut Shop, y: f64, o: f64, z: f64, reach: f64, w: f64, paint: Mat) {
    let out = d(0.0, o, 0.0);
    s.bx(d(0.0, y - o * 0.05, z), d(w, 0.10, 0.30), 0.012, paint);
    for x in [-0.875, 0.875] {
        let c = d(x, y, z);
        s.block(c + out * 0.015, [DVec3::X, DVec3::Y, DVec3::Z], d(0.34, 0.03, 0.28), 0.0, iron());
        s.drum(c + out * 0.02, c + out * (reach - 0.12), &[(0.125, 0.0), (0.105, 0.25), (0.10, 1.0)], 14, frame());
        s.drum(c + out * (reach - 0.12), c + out * (reach - 0.03), &[(0.065, 0.0), (0.065, 1.0)], 10, bright([0.45, 0.44, 0.43], 0.3));
        s.turn(c + out * (reach - 0.035), out, 18, &[(0.06, 0.0), (0.20, 0.0)], iron(), (0.0, -1.0));
        s.turn(c + out * (reach - 0.035), out, 18, &[(0.20, 0.0), (0.20, 0.016), (0.12, 0.030), (0.002, 0.035)], plain([0.24, 0.22, 0.20], 0.38), (0.4, 1.0));
    }
    // the hook and its screw coupling, hanging
    let ir = iron();
    s.bx(d(0.0, y + o * 0.02, z), d(0.20, 0.04, 0.24), 0.0, ir);
    s.rod(&[d(0.0, y + o * 0.02, z), d(0.0, y + o * 0.24, z), d(0.0, y + o * 0.30, z + 0.06), d(0.0, y + o * 0.25, z + 0.10)], 0.024, 6, ir);
    s.both(|s| s.rod(&[d(0.05, y + o * 0.24, z - 0.01), d(0.05, y + o * 0.20, z - 0.28), d(0.045, y + o * 0.16, z - 0.50)], 0.012, 5, ir));
    s.rod(&[d(-0.06, y + o * 0.16, z - 0.50), d(0.06, y + o * 0.16, z - 0.50)], 0.016, 5, ir);
    s.rod(&[d(-0.08, y + o * 0.20, z - 0.28), d(0.08, y + o * 0.20, z - 0.28)], 0.022, 6, ir);
    // the brake hose
    s.p.bar(&[d(0.36, y + o * 0.02, z - 0.05), d(0.36, y + o * 0.10, z - 0.08), d(0.35, y + o * 0.14, z - 0.28), d(0.30, y + o * 0.15, z - 0.40)], 0.020, 6, rubber());
}

/// A roof bent over the width, standing out a little: painted cloth or steel.
fn roof(s: &mut Shop, hw: f64, y0: f64, y1: f64, z: f64, rise: f64, m: Mat) {
    let sec = |y: f64| -> Vec<DVec3> {
        let mut v: Vec<DVec3> = grid(-1.0, 1.0, 0.2).into_iter().map(|u: f64| d(u * (hw + 0.05), y, z + rise * (1.0 - u * u))).collect();
        v.push(d(hw + 0.045, y, z - 0.04));
        v.push(d(-hw - 0.045, y, z - 0.04));
        v
    };
    s.solid(&[sec(y0 - 0.06), sec(y1 + 0.06)], m);
}

/// A goods wagon `l` long over its buffers.
pub(super) fn wagon(s: &mut Shop, w: f64, l: f64, load: Load, modern: bool, col: [f32; 3], box_col: [f32; 3]) {
    let reach = if modern { 0.55 } else { 0.42 };
    let hl = l * 0.5 - reach;
    let hw = w * 0.5 - 0.10;
    let z = 1.06;
    let m = frame();
    let long = l > 10.0;
    // sole bars: channels along both sides, bearers between
    s.both(|s| {
        let x = hw - 0.10;
        s.bx(d(x, 0.0, z), d(0.02, hl * 2.0 - 0.1, 0.26), 0.0, m);
        for q in [-0.12, 0.12] {
            s.bx(d(x + 0.035, 0.0, z + q), d(0.07, hl * 2.0 - 0.1, 0.018), 0.0, m);
        }
        let n = (hl / 0.7) as usize;
        for i in 0..=n {
            s.bx(d(x + 0.03, mix(-hl + 0.12, hl - 0.12, i as f64 / n as f64), z), d(0.05, 0.02, 0.22), 0.0, m);
        }
        // the brake lever in its guide, a label board
        s.beam(d(x + 0.09, -0.5, z - 0.22), d(x + 0.09, 1.25, z - 0.16), DVec3::X, 0.05, 0.016, 0.0, enamel([0.75, 0.74, 0.70]));
        s.bx(d(x + 0.08, 1.05, z - 0.20), d(0.02, 0.05, 0.36), 0.0, m);
        s.bx(d(x + 0.075, -hl + 0.75, z), d(0.012, 0.36, 0.20), 0.0, plain([0.72, 0.72, 0.68], 0.7));
    });
    let n = (hl / 0.6) as usize;
    for i in 0..=n {
        s.bx(d(0.0, mix(-hl + 0.3, hl - 0.3, i as f64 / n as f64), z + 0.02), d(hw * 2.0 - 0.2, 0.08, 0.18), 0.0, m);
    }
    for o in [-1.0, 1.0] {
        headstock(s, o * hl, o, z, reach, hw * 2.0, if modern { m } else { shade(m, 0.9) });
        if long {
            bogie(s, o * (hl - 1.9), z - 0.05);
        } else {
            plain_axle(s, o * l * 0.29, z - 0.10);
        }
    }
    // the brake's cylinder and reservoir
    s.drum(d(0.35, -0.9, z - 0.30), d(0.35, -0.3, z - 0.30), &[(0.13, 0.0), (0.16, 0.1), (0.16, 0.9), (0.13, 1.0)], 12, m);
    s.rod(&[d(0.1, -l * 0.27, z - 0.34), d(0.1, l * 0.27, z - 0.34)], 0.02, 5, m);
    let deck = z + 0.15;
    let steel = Mat { layer: finish::PLASTIC, ..enamel(col) };
    let boards = Mat { id: super::super::kit::M_PAINT, layer: 0, ..plain(col, 0.0) };
    let ir = iron();
    match load {
        Load::Boxes => {
            s.bx(d(0.0, 0.0, deck - 0.02), d(hw * 2.0, hl * 2.0 - 0.1, 0.05), 0.0, shade(steel, 0.7));
            container(s, d(0.0, 0.0, deck + 0.02), (hl * 2.0 - 0.3).min(12.19), 2.59, box_col);
        }
        Load::Oil => {
            let r = (w * 0.5 - 0.17).min(1.30);
            let zc = deck + r + 0.06;
            let e = hl - 0.25;
            let tar = Mat { layer: finish::PLASTIC, ..enamel(if modern { [[0.55, 0.56, 0.56], [0.13, 0.13, 0.135], [0.72, 0.72, 0.69]][s.pick(3)] } else { [0.12, 0.12, 0.12] }) };
            let b = 0.20 / (2.0 * e);
            s.drum(d(0.0, -e, zc), d(0.0, e, zc), &[(r * 0.45, 0.0), (r * 0.80, b * 0.35), (r * 0.96, b * 0.75), (r, b * 1.2), (r, 1.0 - b * 1.2), (r * 0.96, 1.0 - b * 0.75), (r * 0.80, 1.0 - b * 0.35), (r * 0.45, 1.0)], 28, tar);
            let n = (e / 0.9) as usize * 2;
            for i in 0..=n {
                let y = mix(-e + 0.3, e - 0.3, i as f64 / n as f64);
                s.turn(d(0.0, y, zc), DVec3::Y, 28, &[(r, -0.04), (r + 0.008, -0.034), (r + 0.008, 0.034), (r, 0.04)], shade(tar, 0.9), (1.0, 0.0));
            }
            s.both(|s| {
                for y in [-e * 0.78, 0.0, e * 0.78] {
                    s.across(&[(y - 0.12, deck - 0.05), (y + 0.12, deck - 0.05), (y + 0.09, zc - r * 0.55), (y - 0.09, zc - r * 0.55)], r * 0.45, r * 0.86, m);
                }
                // tie rods to the headstocks
                s.rod(&[d(r * 0.5, -hl + 0.05, deck), d(r * 0.5, -e + 0.05, zc + r * 0.2)], 0.018, 5, ir);
                s.rod(&[d(r * 0.5, hl - 0.05, deck), d(r * 0.5, e - 0.05, zc + r * 0.2)], 0.018, 5, ir);
                // ladder up to the dome
                for y in [-0.2, 0.2] {
                    s.rod(&[d(hw - 0.02, y, deck), d(hw - 0.02, y, zc + r * 0.45), d(r * 0.42, y, zc + r + 0.02)], 0.016, 5, zinc());
                }
                for i in 0..7 {
                    let q = mix(deck + 0.15, zc + r * 0.42, i as f64 / 6.0);
                    s.rod(&[d(hw - 0.02, -0.2, q), d(hw - 0.02, 0.2, q)], 0.011, 4, zinc());
                }
                s.bx(d(0.40, 0.0, zc + r + 0.02), d(0.24, 1.6, 0.025), 0.0, wood([0.45, 0.37, 0.28]));
            });
            let c = d(0.0, 0.0, zc + r - 0.04);
            s.drum(c, c + DVec3::Z * 0.34, &[(0.32, 0.0), (0.32, 0.7), (0.24, 0.92), (0.10, 1.0)], 18, tar);
            s.turn(c + DVec3::Z * 0.22, DVec3::Z, 18, &[(0.32, -0.02), (0.345, -0.018), (0.345, 0.018), (0.32, 0.02)], ir, (1.0, 0.0));
        }
        Load::Coal => {
            // drop sides of plate or plank between stanchions
            let side = 1.45;
            let (y0, y1) = (-hl + 0.05, hl - 0.05);
            let wall = if modern { steel } else { boards };
            s.bx(d(0.0, 0.0, deck), d(hw * 2.0, y1 - y0, 0.05), 0.0, wood([0.36, 0.29, 0.22]));
            let rows = if modern { 1 } else { 6 };
            for i in 0..rows {
                let q = side / rows as f64;
                let zz = deck + 0.03 + q * (i as f64 + 0.5);
                s.both(|s| s.bx(d(hw - 0.03, 0.0, zz), d(0.05, y1 - y0, q - if modern { 0.0 } else { 0.007 }), 0.0, wall));
                for y in [y0 + 0.02, y1 - 0.02] {
                    s.bx(d(0.0, y, zz), d(hw * 2.0 - 0.10, 0.05, q - if modern { 0.0 } else { 0.007 }), 0.0, wall);
                }
            }
            let n = (hl / 0.75) as usize;
            s.both(|s| {
                for i in 0..=n {
                    let y = mix(y0 + 0.08, y1 - 0.08, i as f64 / n as f64);
                    if modern {
                        s.across(&[(y - 0.08, deck - 0.08), (y + 0.08, deck - 0.08), (y + 0.06, deck + side), (y - 0.06, deck + side)], hw - 0.006, hw + 0.06, steel);
                    } else {
                        s.bx(d(hw + 0.006, y, deck + side * 0.5 - 0.05), d(0.022, 0.075, side + 0.10), 0.0, ir);
                        s.studs(d(hw + 0.017, y, deck + 0.13), d(hw + 0.017, y, deck + side - 0.1), 6, DVec3::X, 0.013, ir);
                    }
                }
                s.bx(d(hw - 0.015, 0.0, deck + side + 0.04), d(0.10, y1 - y0 + 0.02, 0.05), 0.012, if modern { steel } else { ir });
                // the door in the middle on its hinges
                if !modern {
                    for y in [-0.55, 0.0, 0.55] {
                        s.bx(d(hw + 0.012, y, deck + 0.40), d(0.02, 0.06, 0.86), 0.0, ir);
                    }
                    s.rod(&[d(hw + 0.03, -0.75, deck - 0.02), d(hw + 0.03, 0.75, deck - 0.02)], 0.018, 6, ir);
                }
            });
            for y in [y0, y1] {
                s.bx(d(0.0, y, deck + side + 0.04), d(hw * 2.0, 0.09, 0.05), 0.0, if modern { steel } else { ir });
            }
            // coal: heaped, every lump its own way
            let (us, vs) = (grid(-hw + 0.055, hw - 0.055, 0.21), grid(y0 + 0.045, y1 - 0.045, 0.21));
            let coal = plain([0.10, 0.10, 0.105], 0.42);
            let bump: Vec<f64> = (0..us.len() * vs.len()).map(|_| s.rnd()).collect();
            let at = |i: usize, j: usize| {
                let (u, v) = (us[i], vs[j]);
                let edge = ((hw - u.abs()).min(hl - v.abs()) / 0.8).min(1.0);
                d(u, v, deck + side - 0.16 + 0.36 * edge.powf(0.7) * (0.8 + 0.2 * (v * 1.9).sin()) + 0.13 * bump[j * us.len() + i])
            };
            for j in 0..vs.len() - 1 {
                for i in 0..us.len() - 1 {
                    let q = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                    let k = 0.75 + 0.5 * bump[(j * 7 + i * 3) % bump.len()];
                    for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                        s.lid(&t, (t[1] - t[0]).cross(t[2] - t[0]).normalize(), shade(coal, k));
                    }
                }
            }
        }
        Load::Goods => {
            let (y0, y1) = (-hl + 0.05, hl - 0.05);
            let zt = deck + 2.25;
            let rise = 0.36;
            let grey = if modern { zinc() } else { plain([0.40, 0.40, 0.38], 0.85) };
            s.bx(d(0.0, 0.0, deck), d(hw * 2.0, y1 - y0, 0.06), 0.0, m);
            let gable = |y: f64| -> Vec<DVec3> {
                let mut v = vec![d(-hw + 0.02, y, deck), d(hw - 0.02, y, deck), d(hw - 0.02, y, zt)];
                v.extend(grid(0.8, -0.8, 0.2).into_iter().map(|u: f64| d(u * hw, y, zt + rise * (1.0 - u * u) - 0.02)));
                v.push(d(-hw + 0.02, y, zt));
                v
            };
            let skin = if modern { steel } else { boards };
            for (y, o) in [(y0 + 0.02, -1.0), (y1 - 0.02, 1.0)] {
                s.lid(&gable(y), d(0.0, o, 0.0), skin);
            }
            let door = if modern { 1.35 } else { 0.82 };
            s.both(|s| {
                if modern {
                    // pressed ribs along the side, a wide plug door
                    let n = ((y1 - y0) / 0.30) as usize;
                    let p = (y1 - y0 - 0.04) / n as f64;
                    let line: Vec<(f64, f64)> = (0..n).flat_map(|i| { let a = y0 + 0.02 + p * i as f64; [(a, 0.0), (a + p * 0.55, 0.0), (a + p * 0.66, -0.028), (a + p * 0.89, -0.028)] }).chain([(y1 - 0.02, 0.0)]).collect();
                    s.skin(&[deck, zt].map(|z| line.iter().map(|q| d(hw - 0.02 + q.1, q.0, z)).collect::<Vec<_>>()), false, Some(DVec3::X), steel);
                    s.bx(d(hw + 0.012, 0.0, (deck + zt) * 0.5), d(0.06, door * 2.0, zt - deck - 0.12), 0.015, shade(steel, 0.92));
                    for i in 0..4 {
                        s.bx(d(hw + 0.048, 0.0, mix(deck + 0.35, zt - 0.35, i as f64 / 3.0)), d(0.02, door * 2.0 - 0.2, 0.09), 0.006, shade(steel, 0.86));
                    }
                    for y in [-0.5, 0.5] {
                        s.rod(&[d(hw + 0.075, y, deck + 0.1), d(hw + 0.075, y, zt - 0.1)], 0.018, 6, zinc());
                    }
                } else {
                    // boards in an iron frame, braced crosswise
                    let n = 11;
                    for i in 0..n {
                        let q = (zt - deck) / n as f64;
                        s.bx(d(hw - 0.035, 0.0, deck + q * (i as f64 + 0.5)), d(0.03, y1 - y0 - 0.02, q - 0.007), 0.0, shade(boards, 0.94 + 0.12 * s_hash(i)));
                    }
                    for y in [y0 + 0.04, -door - 0.05, door + 0.05, y1 - 0.04] {
                        s.bx(d(hw - 0.004, y, (deck + zt) * 0.5), d(0.035, 0.08, zt - deck), 0.0, ir);
                    }
                    for o in [-1.0, 1.0] {
                        s.beam(d(hw - 0.008, o * (door + 0.10), deck + 0.06), d(hw - 0.008, o * (hl - 0.10), zt - 0.08), DVec3::X, 0.07, 0.025, 0.0, ir);
                    }
                    // the sliding door, on its rail
                    let k = 7;
                    for i in 0..k {
                        let q = door * 2.0 / k as f64;
                        s.bx(d(hw + 0.026, -door + q * (i as f64 + 0.5), (deck + zt) * 0.5 - 0.02), d(0.03, q - 0.006, zt - deck - 0.14), 0.0, shade(boards, 0.90 + 0.1 * s_hash(i + 5)));
                    }
                    for q in [deck + 0.12, (deck + zt) * 0.5, zt - 0.20] {
                        s.bx(d(hw + 0.047, 0.0, q), d(0.014, door * 2.0, 0.07), 0.0, ir);
                        s.studs(d(hw + 0.054, -door + 0.08, q), d(hw + 0.054, door - 0.08, q), 5, DVec3::X, 0.013, ir);
                    }
                }
                s.bx(d(hw + 0.04, if modern { 0.0 } else { door * 0.95 }, zt - 0.05), d(0.05, if modern { door * 4.0 } else { door * 4.0 }, 0.05), 0.0, ir);
                s.bx(d(hw + 0.05, door * 0.75, (deck + zt) * 0.5 - 0.25), d(0.03, 0.24, 0.05), 0.0, zinc());
                // corner posts and end ribs
                for y in [y0, y1] {
                    s.bx(d(hw - 0.03, y, (deck + zt) * 0.5), d(0.08, 0.08, zt - deck), 0.0, if modern { steel } else { ir });
                    s.bx(d(hw * 0.35, y + y.signum() * 0.012, (deck + zt) * 0.5 + 0.12), d(0.08, 0.05, zt - deck + 0.24), 0.0, if modern { steel } else { ir });
                }
                // a small louvre high at each end of the side
                if !modern {
                    for o in [-1.0, 1.0] {
                        s.bx(d(hw - 0.012, o * (hl - 0.62), zt - 0.32), d(0.03, 0.52, 0.32), 0.0, ir);
                        for i in 0..4 {
                            s.block(d(hw + 0.006, o * (hl - 0.62), zt - 0.44 + 0.08 * i as f64), [DVec3::Y, d(0.7, 0.0, -0.7), d(0.7, 0.0, 0.7)], d(0.46, 0.07, 0.008), 0.0, boards);
                        }
                    }
                }
            });
            roof(s, hw, y0, y1, zt, rise, grey);
            let n = (hl / 0.8) as usize;
            for i in 1..n {
                let y = mix(y0, y1, i as f64 / n as f64);
                let line: Vec<DVec3> = grid(-1.0, 1.0, 0.25).into_iter().map(|u: f64| d(u * (hw + 0.05), y, zt + rise * (1.0 - u * u) + 0.002)).collect();
                s.strap(&line, DVec3::Y, 0.05, 0.02, shade(grey, 0.92));
            }
        }
    }
}

/// 0..1, the same for the same board.
fn s_hash(i: usize) -> f64 {
    (i as f64 * 0.618 + 0.13).fract()
}
