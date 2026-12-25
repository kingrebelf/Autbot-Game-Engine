//! Police, ambulance and fire: the vehicles in the service's own bays, on the built-in cars and the lorry cabs.

use super::carts::{shade, shafts};
use super::shop::*;
use super::{cabs, lorries};
use crate::vehicle::procedural::coach::{mix, Coach};
use crate::vehicle::procedural::piece::*;
use crate::vehicle::procedural::sheet::{grid, At, Panel, RAW};
use crate::vehicle::procedural::standing;
use glam::DVec3;

const BLUE: [f32; 3] = [0.05, 0.16, 0.62];

/// A film stuck on a car's side: from `y0` to `y1` along it, `z0` to `z1` up, clear of the arches.
fn film(s: &mut Shop, c: &Coach, y: (f64, f64), z: (f64, f64), m: Mat) {
    let (a, b) = (c.s_at(y.0), c.s_at(y.1));
    let (w0, w1) = (c.w_at((a + b) * 0.5, z.0) - 0.03, c.w_at((a + b) * 0.5, z.1) + 0.03);
    let inside = |q: At| (y.0 - q.p.y).max(q.p.y - y.1).max(z.0 - q.p.z).max(q.p.z - z.1).max(0.03 - c.from_arch(q.p.y, q.p.z));
    Panel { us: &grid(a - 0.02, b + 0.02, 0.09), vs: &grid(w0, w1, 0.05), surf: &|u, v| c.flank(u, v), out: &|p| d(p.x, 0.0, 0.0), inside: &inside, edge: RAW, lift: 0.0025, mat: m, uv: &Piece::plain }.cut(&mut s.p);
}

/// A light bar across the roof: domes on a black foot.
fn light_bar(s: &mut Shop, y: f64, z: f64, hw: f64, cols: [[f32; 3]; 2]) {
    let black = dyed(PLASTIC, [0.07, 0.07, 0.07]);
    s.bx(d(0.0, y, z + 0.035), d(hw * 2.0 - 0.04, 0.24, 0.03), 0.008, black);
    s.bx(d(0.0, y, z + 0.08), d(0.18, 0.25, 0.085), 0.02, enamel([0.8, 0.8, 0.8]));
    for (i, x) in [-1.0, 1.0].into_iter().enumerate() {
        s.p.lump(d(x * (hw + 0.09) * 0.5, y, z + 0.085), d((hw - 0.09) * 0.5, 0.135, 0.052), glam::DMat3::IDENTITY, 0.35, 5, lens(cols[i]), |q| q);
        s.bx(d(x * (hw - 0.12), y, z + 0.01), d(0.05, 0.12, 0.05), 0.0, black);
    }
}

pub(super) fn patrol(s: &mut Shop) {
    let Some((c, p)) = standing::car("sedan", 1.45) else { return };
    s.p.add(&p);
    let blue = Mat { layer: finish::BAND, ..enamel(BLUE) };
    let l = c.l;
    s.both(|s| film(s, &c, (l.axle_f - 0.55, l.axle_r + 0.62), (0.62, 0.76), blue));
    let y = mix(l.roof_f, l.roof_r, 0.35);
    light_bar(s, y, c.roof(0.0, y) - 0.012, 0.52, [BLUE, [0.70, 0.04, 0.03]]);
    // the aerial
    let y = l.roof_r - 0.1;
    s.rod(&[d(0.0, y, c.roof(0.0, y) - 0.01), d(0.0, y + 0.12, c.roof(0.0, y) + 0.16)], 0.004, 4, dyed(PLASTIC, [0.05, 0.05, 0.05]));
}

pub(super) fn ambulance(s: &mut Shop) {
    let Some((c, p)) = standing::car("van", 1.95) else { return };
    s.p.add(&p);
    let l = c.l;
    let (green, lime) = (enamel([0.02, 0.36, 0.18]), enamel([0.78, 0.82, 0.10]));
    s.both(|s| {
        let (a, b) = (l.axle_f + 0.45, l.hl - 0.22);
        let n = 8;
        for i in 0..n {
            for j in 0..2 {
                let y = (mix(a, b, i as f64 / n as f64), mix(a, b, (i + 1) as f64 / n as f64));
                film(s, &c, y, (0.64 + 0.17 * j as f64, 0.81 + 0.17 * j as f64), if (i + j) % 2 == 0 { green } else { lime });
            }
        }
    });
    let y = l.roof_f + 0.22;
    light_bar(s, y, c.roof(0.0, y) - 0.02, 0.70, [BLUE, BLUE]);
    let y = l.roof_r - 0.16;
    light_bar(s, y, c.roof(0.0, y) - 0.02, 0.60, [BLUE, BLUE]);
}

/// A pump with a crew cab, lockers behind roller shutters and a ladder on its roof.
pub(super) fn fire_engine(s: &mut Shop, w: f64, h: f64, l: f64) {
    let hl = l * 0.5;
    let yf = -hl + 0.10;
    let (front, long, r) = (yf + 1.38, 2.20, 0.505);
    let top = h - 0.42;
    cabs::forward(s, w, yf, long, top, front, r, true, false);
    let (hub, tw) = (0.292, 0.15);
    let rear = hl - 1.95;
    lorries::rails(s, yf + 0.35, hl - 0.2, 0.80, 0.42, 0.22);
    lorries::axle(s, w, front, r, hub, tw, false, true, (0.40, 0.72), aluminium(), true, true);
    lorries::axle(s, w, rear, r, hub, tw, true, false, (0.42, 0.72), aluminium(), true, true);
    let hw = w * 0.5;
    let (z0, z1) = (0.62, h - 0.42);
    let red = PAINT;
    let al = aluminium();
    let yellow = enamel([0.80, 0.78, 0.10]);
    // the crew's part of the cab, then the lockers
    let c0 = yf + long + 0.012;
    let c1 = c0 + 1.02;
    s.bx(d(0.0, (c0 + c1) * 0.5, (z0 + top) * 0.5 + 0.05), d(w - 0.03, c1 - c0, top - z0 - 0.10), 0.05, red);
    s.both(|s| {
        let x = hw - 0.012;
        s.bx(d(x, (c0 + c1) * 0.5, 2.20), d(0.016, c1 - c0 - 0.24, 0.74), 0.0, dyed(GLOSS, [0.03, 0.035, 0.04]));
        for y in [c0 + 0.05, c1 - 0.05] {
            s.bx(d(x + 0.001, y, 1.75), d(0.008, 0.010, 1.95), 0.0, GAP);
        }
        s.bx(d(x + 0.001, (c0 + c1) * 0.5, 2.725), d(0.008, c1 - c0 - 0.10, 0.010), 0.0, GAP);
        s.rod(&[d(x, c0 + 0.13, 1.35), d(x + 0.05, c0 + 0.13, 1.35), d(x + 0.05, c0 + 0.13, 2.0), d(x, c0 + 0.13, 2.0)], 0.014, 6, yellow);
        s.lump(d(x + 0.012, c1 - 0.17, 1.42), d(0.012, 0.085, 0.022), 0.5, 3, dyed(PLASTIC, [0.05, 0.05, 0.05]));
        s.bx(d(hw - 0.14, (c0 + c1) * 0.5, 0.50), d(0.24, c1 - c0 - 0.16, 0.035), 0.0, zinc());
    });
    let (b0, b1) = (c1 + 0.05, hl - 0.04);
    let arch = (rear - r - 0.12, rear + r + 0.12);
    // the body's core stands back; shutters, frames and skirts make its sides
    s.bx(d(0.0, (b0 + b1) * 0.5, (1.18 + z1) * 0.5), d(w - 0.12, b1 - b0, z1 - 1.18), 0.0, dyed(PLASTIC, [0.2, 0.2, 0.2]));
    s.bx(d(0.0, (b0 + b1) * 0.5, z1 - 0.10), d(w - 0.02, b1 - b0, 0.22), 0.04, red);
    let bays = [(b0 + 0.02, arch.0 - 0.02, 0.60), (arch.0 + 0.04, arch.1 - 0.04, 1.22), (arch.1 + 0.02, b1 - 0.02, 0.60)];
    s.both(|s| {
        let x = hw - 0.02;
        for (a, b, z) in bays {
            if b - a < 0.35 {
                continue;
            }
            // slats, a bar to lift them by
            let zt = z1 - 0.24;
            let n = ((zt - z - 0.10) / 0.075) as usize;
            let line: Vec<(f64, f64)> = (0..n).flat_map(|i| { let q = mix(z + 0.05, zt - 0.03, i as f64 / n as f64); [(q, 0.0), (q + 0.02, 0.009), (q + 0.058, 0.009)] }).chain([(zt - 0.03, 0.0)]).collect();
            s.skin(&[a + 0.05, b - 0.05].map(|y| line.iter().map(|q| d(x - 0.022 + q.1, y, q.0)).collect::<Vec<_>>()), false, Some(DVec3::X), al);
            s.bx(d(x + 0.004, (a + b) * 0.5, z + 0.12), d(0.03, b - a - 0.14, 0.05), 0.008, al);
            for y in [a + 0.025, b - 0.025] {
                s.bx(d(x - 0.02, y, (z + zt) * 0.5), d(0.06, 0.05, zt - z), 0.0, red);
            }
            for q in [z + 0.02, zt] {
                s.bx(d(x - 0.02, (a + b) * 0.5, q), d(0.06, b - a, 0.06), 0.0, red);
            }
            s.bx(d(x - 0.08, (a + b) * 0.5, (z + 1.3) * 0.5), d(0.02, b - a, 1.3 - z), 0.0, dyed(PLASTIC, [0.1, 0.1, 0.1]));
        }
        s.guard(d(hw - 0.33, rear, r), r + 0.10, 0.66, 0.05, 3.09, dyed(PLASTIC, [0.08, 0.08, 0.08]));
        s.bx(d(hw - 0.012, (c0 + b1) * 0.5, z1 - 0.20), d(0.006, b1 - c0 - 0.02, 0.10), 0.0, yellow);
        s.lamp_block(d(hw - 0.17, b1 + 0.01, 1.02), &[[0.62, 0.05, 0.04], [0.9, 0.42, 0.05]], 0.10, 0.10);
        // blue lamps at the corners, work lamps along the edge
        s.p.lump(d(hw - 0.12, b1 - 0.14, z1 + 0.05), d(0.10, 0.13, 0.06), glam::DMat3::IDENTITY, 0.4, 4, lens(BLUE), |q| q);
        for i in 0..3 {
            s.marker(d(hw - 0.012, mix(b0 + 0.4, b1 - 0.4, i as f64 / 2.0), z1 - 0.08), DVec3::X, (0.20, 0.05), [0.8, 0.8, 0.78]);
        }
        // a rail round the roof
        s.rod(&[d(hw - 0.08, b0 + 0.05, z1), d(hw - 0.08, b0 + 0.05, z1 + 0.14), d(hw - 0.08, b1 - 0.35, z1 + 0.14), d(hw - 0.08, b1 - 0.35, z1)], 0.016, 6, al);
    });
    // the back: striped, with the pump's outlets behind a shutter that is up
    let stripe = 6;
    for i in 0..stripe {
        let (a, b) = (mix(1.18, z1 - 0.25, i as f64 / stripe as f64), mix(1.18, z1 - 0.25, (i + 1) as f64 / stripe as f64));
        s.both(|s| s.skin(&[vec![d(hw - 0.02, b1, a), d(0.52, b1, a + 0.20)], vec![d(hw - 0.02, b1, b), d(0.52, b1, b + 0.20)]], false, Some(DVec3::Y), if i % 2 == 0 { yellow } else { enamel([0.62, 0.05, 0.03]) }));
    }
    s.bx(d(0.0, b1 - 0.02, (0.75 + z1) * 0.5), d(1.04, 0.03, z1 - 0.95), 0.0, dyed(PLASTIC, [0.14, 0.14, 0.145]));
    for i in 0..4 {
        let c = d(-0.36 + 0.24 * i as f64, b1, 1.02);
        s.drum(c, c + DVec3::Y * 0.12, &[(0.060, 0.0), (0.060, 0.3), (0.045, 0.4), (0.045, 0.8), (0.058, 0.85), (0.058, 1.0)], 12, if i % 2 == 0 { al } else { brass() });
        let g = d(-0.36 + 0.24 * i as f64, b1, 1.62);
        s.drum(g, g + DVec3::Y * 0.03, &[(0.085, 0.0), (0.085, 1.0)], 16, zinc());
        s.disc(g + DVec3::Y * 0.031, DVec3::Y, 0.074, 16, plain([0.82, 0.82, 0.78], 0.3));
        s.beam(g + d(0.0, 0.034, 0.0), g + d(0.035, 0.034, 0.045), DVec3::Y, 0.008, 0.003, 0.0, dyed(PLASTIC, [0.05, 0.05, 0.05]));
        s.rod(&[c + d(0.0, 0.0, 0.24), c + d(0.0, 0.07, 0.26), c + d(0.0, 0.08, 0.36)], 0.012, 5, dyed(PLASTIC, [0.6, 0.05, 0.04]));
    }
    s.bx(d(0.0, b1 + 0.02, 0.55), d(w - 0.08, 0.28, 0.06), 0.012, zinc());
    s.plate(d(0.0, b1 + 0.02, 0.72), DVec3::Y, 0.52, 0.11);
    // the ladder in its cradle, a hose reel, a light bar over the screen
    for x in [-0.34, -0.22, 0.22, 0.34] {
        let z = z1 + if f64::abs(x) > 0.3 { 0.20 } else { 0.27 };
        s.bx(d(x, (c0 + b1) * 0.5 + 0.1, z), d(0.035, b1 - c0 + 0.05, 0.075), 0.0, al);
    }
    let n = ((b1 - c0) / 0.30) as usize;
    for i in 0..n {
        let y = c0 + 0.22 + 0.30 * i as f64;
        s.rod(&[d(-0.33, y, z1 + 0.20), d(0.33, y, z1 + 0.20)], 0.014, 5, al);
    }
    for y in [c1 + 0.3, b1 - 0.4] {
        s.bx(d(0.0, y, z1 + 0.08), d(0.86, 0.06, 0.16), 0.0, zinc());
    }
    s.drum(d(0.55, b0 + 0.9, z1 + 0.16), d(1.0, b0 + 0.9, z1 + 0.16), &[(0.15, 0.0), (0.16, 0.5), (0.15, 1.0)], 14, plain([0.45, 0.10, 0.07], 0.7));
    light_bar(s, yf + 1.0, top + 0.015, 0.95, [BLUE, BLUE]);
}

/// Horses' work: a police van, or a steam pump.
pub(super) fn horse_drawn(s: &mut Shop, w: f64, h: f64, l: f64, steam: bool) {
    let hl = l * 0.5;
    let red = wood([0.50, 0.07, 0.05]);
    let gear = if steam { enamel([0.55, 0.06, 0.04]) } else { wood([0.36, 0.10, 0.08]) };
    let ir = iron();
    let (rf, rr) = (0.42, 0.60);
    let y0 = -hl + 0.62;
    let (af, ar) = (y0 + 0.42, hl - 0.72);
    let track = w * 0.5 - 0.10;
    let z = rf * 2.0 + 0.08;
    for (y, r, n) in [(af, rf, 10), (ar, rr, 12)] {
        s.both(|s| {
            s.cart_wheel(d(track, y, r), DVec3::X, r, n, 0.055, gear);
            s.leaf_spring(d(track - 0.30, y, r + 0.07), 0.38, (z - r - 0.12).clamp(0.05, 0.24), 0.05, 4);
        });
        s.rod(&[d(-track + 0.1, y, r), d(track - 0.1, y, r)], 0.028, 8, ir);
    }
    let bw = track - 0.20;
    for x in [-1.0, 1.0] {
        s.beam(d(x * (bw - 0.06), y0, z), d(x * (bw - 0.06), hl - 0.12, z), DVec3::Z, 0.07, 0.10, 0.01, red);
    }
    shafts(s, af - 0.12, -hl, rf + 0.10, gear);
    let seat = |s: &mut Shop, z: f64| {
        s.bx(d(0.0, y0 + 0.22, z), d(bw * 1.9, 0.40, 0.05), 0.012, plain([0.12, 0.09, 0.07], 0.5));
        s.bx(d(0.0, y0 + 0.42, z + 0.13), d(bw * 1.9, 0.04, 0.24), 0.012, plain([0.12, 0.09, 0.07], 0.5));
        s.block(d(0.0, y0 - 0.12, z - 0.42), [DVec3::X, d(0.0, 0.85, -0.52), d(0.0, 0.52, 0.85)], d(bw * 1.8, 0.36, 0.03), 0.0, red);
    };
    if !steam {
        // a panelled van with barred lights over its waist
        let navy = Mat { layer: finish::BAND, ..enamel([0.055, 0.075, 0.13]) };
        let (b0, b1) = (y0 + 0.45, hl - 0.10);
        let hw = bw + 0.02;
        let zt = h - 0.16;
        s.bx(d(0.0, (b0 + b1) * 0.5, (z + zt) * 0.5 + 0.02), d(hw * 2.0, b1 - b0, zt - z - 0.04), 0.0, navy);
        s.both(|s| {
            for q in [z + 0.06, z + 0.62, zt - 0.05] {
                s.bx(d(hw + 0.006, (b0 + b1) * 0.5, q), d(0.022, b1 - b0, 0.05), 0.0, navy);
            }
            for i in 0..=3 {
                s.bx(d(hw + 0.006, mix(b0 + 0.025, b1 - 0.025, i as f64 / 3.0), (z + zt) * 0.5), d(0.028, 0.05, zt - z), 0.0, navy);
            }
            for i in 0..3 {
                let y = mix(b0, b1, (i as f64 + 0.5) / 3.0);
                let k = (b1 - b0) / 3.0 - 0.18;
                s.bx(d(hw + 0.003, y, zt - 0.25), d(0.01, k, 0.26), 0.0, dyed(GLOSS, [0.03, 0.03, 0.035]));
                for j in 0..5 {
                    let q = y - k * 0.5 + k * (j as f64 + 0.5) / 5.0;
                    s.rod(&[d(hw + 0.018, q, zt - 0.385), d(hw + 0.018, q, zt - 0.115)], 0.007, 5, ir);
                }
            }
            s.lamp(d(hw - 0.10, b0 - 0.10, zt - 0.28), -DVec3::Y, 0.075, brass());
            s.bx(d(hw - 0.10, b0 - 0.04, zt - 0.28), d(0.05, 0.10, 0.05), 0.0, brass());
        });
        let sec = |y: f64| -> Vec<DVec3> { let mut v: Vec<DVec3> = grid(-1.0, 1.0, 0.2).into_iter().map(|u: f64| d(u * (hw + 0.07), y, zt + 0.15 - 0.12 * u * u)).collect(); v.push(d(hw + 0.07, y, zt)); v.push(d(-hw - 0.07, y, zt)); v };
        s.solid(&[sec(b0 - 0.42), sec(b1 + 0.08)], plain([0.10, 0.10, 0.10], 0.6));
        // door and step behind
        s.bx(d(0.0, b1 + 0.008, (z + zt) * 0.5), d(hw * 1.3, 0.025, zt - z - 0.2), 0.006, navy);
        s.rod(&[d(hw * 0.5, b1 + 0.045, z + 0.55), d(hw * 0.5, b1 + 0.045, z + 0.80)], 0.012, 6, brass());
        s.bx(d(0.0, b1 + 0.12, z - 0.34), d(0.6, 0.22, 0.03), 0.0, ir);
        s.both(|s| s.strap(&[d(0.28, b1 - 0.02, z - 0.04), d(0.28, b1 + 0.02, z - 0.34)], DVec3::X, 0.04, 0.01, ir));
        return seat(s, z + 0.42);
    }
    // the boiler: brass bound, its chimney with a flared cap
    let br = brass();
    let c = d(0.0, hl - 0.66, z - 0.42);
    let k = h - 0.12 - c.z;
    s.drum(c, c + DVec3::Z * 1.35, &[(0.38, 0.0), (0.38, 0.86), (0.36, 0.93), (0.26, 1.0)], 24, bright([0.62, 0.60, 0.56], 0.25));
    for q in [0.05, 0.42, 0.80, 1.14] {
        s.turn(c + DVec3::Z * q, DVec3::Z, 24, &[(0.38, -0.03), (0.392, -0.02), (0.392, 0.02), (0.38, 0.03)], br, (1.0, 0.0));
    }
    s.drum(c + DVec3::Z * 1.33, c + DVec3::Z * k, &[(0.20, 0.0), (0.12, 0.25), (0.115, 0.80), (0.19, 0.97), (0.19, 1.0)], 18, br);
    // fire door, water gauge, steam gauge, whistle
    s.bx(c + d(0.0, 0.375, 0.22), d(0.26, 0.04, 0.24), 0.008, ir);
    s.rod(&[c + d(0.16, 0.38, 0.62), c + d(0.16, 0.38, 0.95)], 0.012, 6, br);
    s.drum(c + d(-0.12, 0.36, 0.86), c + d(-0.12, 0.42, 0.86), &[(0.085, 0.0), (0.085, 1.0)], 14, br);
    s.disc(c + d(-0.12, 0.421, 0.86), DVec3::Y, 0.072, 14, plain([0.85, 0.84, 0.78], 0.3));
    s.bx(d(0.0, hl - 0.13, z - 0.38), d(bw * 1.7, 0.30, 0.03), 0.0, red);
    // cylinders over pumps, rods between, a flywheel, the copper air vessel
    let y = (y0 + 0.62 + c.y - 0.40) * 0.5;
    for x in [-0.17, 0.17] {
        s.drum(d(x, y, z + 0.52), d(x, y, z + 0.88), &[(0.11, 0.0), (0.12, 0.05), (0.12, 0.95), (0.10, 1.0)], 14, br);
        s.rod(&[d(x, y, z + 0.18), d(x, y, z + 0.53)], 0.022, 6, zinc());
        s.drum(d(x, y, z - 0.18), d(x, y, z + 0.20), &[(0.13, 0.0), (0.13, 1.0)], 14, br);
        s.rod(&[d(x, y, z + 0.86), d(x * 0.8, y + 0.2, z + 0.98), d(x * 0.6, c.y - 0.2, z + 0.80)], 0.02, 6, br);
    }
    s.both(|s| {
        for q in [-0.13, 0.13] {
            s.rod(&[d(0.33, y + q, z), d(0.33, y + q, z + 0.56)], 0.016, 6, zinc());
        }
        // suction hose along the side
        let line: Vec<DVec3> = grid(0.0, 1.0, 0.1).into_iter().map(|t| d(bw + 0.02, mix(y0 + 0.1, hl - 0.35, t), z + 0.14 + 0.12 * (2.0 * t - 1.0).powi(2))).collect();
        s.p.bar(&line, 0.045, 7, plain([0.20, 0.17, 0.14], 0.8));
        s.lamp(d(bw - 0.02, y0 + 0.02, z + 0.62), -DVec3::Y, 0.08, br);
        s.rod(&[d(bw - 0.02, y0 + 0.05, z), d(bw - 0.02, y0 + 0.05, z + 0.56)], 0.012, 5, br);
    });
    let q = d(0.38, y, z + 0.30);
    s.turn(q, DVec3::X, 22, &[(0.24, -0.02), (0.27, -0.02), (0.27, 0.02), (0.24, 0.02), (0.24, -0.02)], enamel([0.55, 0.06, 0.04]), (1.0, 0.0));
    for i in 0..3 {
        let a = i as f64 * 1.047;
        let e = d(0.0, a.cos(), a.sin()) * 0.25;
        s.rod(&[q - e, q + e], 0.012, 5, ir);
    }
    s.drum(d(0.0, y - 0.30, z + 0.10), d(0.0, y - 0.30, z + 0.62), &[(0.07, 0.0), (0.13, 0.2), (0.14, 0.6), (0.09, 0.9), (0.03, 1.0)], 16, bright([0.72, 0.42, 0.28], 0.25));
    s.bx(d(0.0, y0 + 0.24, z + 0.22), d(bw * 1.8, 0.44, 0.34), 0.012, shade(enamel([0.55, 0.06, 0.04]), 0.9));
    seat(s, z + 0.44);
}
