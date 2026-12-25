//! Works and apron vehicles: tugs, fork-lift trucks, terminal tractors, baggage trains, belt loaders, steps.

use super::shop::*;
use crate::vehicle::procedural::coach::{mix, ring};
use crate::vehicle::procedural::piece::*;
use crate::vehicle::procedural::sheet::grid;
use glam::{DMat3, DVec3};
use std::f64::consts::PI;

const AMBER: [f32; 3] = [0.9, 0.42, 0.05];
const TAIL: [f32; 3] = [0.62, 0.05, 0.04];

fn black() -> Mat {
    dyed(PLASTIC, [0.10, 0.10, 0.105])
}
/// The machine's colour.
fn coat(c: [f32; 3]) -> Mat {
    let c = lin(c);
    Mat { col: [c[0], c[1], c[2], 0.0], ..PAINT }
}

/// Black and yellow stripes along x on a face looking along `out` (0, ±1).
pub(super) fn stripes(s: &mut Shop, x0: f64, x1: f64, y: f64, z0: f64, z1: f64, out: f64) {
    let n = ((x1 - x0) / 0.12).round() as i32;
    let (h, w) = (z1 - z0, (x1 - x0) / n as f64);
    let (a, b) = (plain([0.85, 0.62, 0.05], 0.45), plain([0.05, 0.05, 0.05], 0.5));
    for i in 0..n {
        let x = x0 + w * i as f64;
        let k = h * 0.6;
        let f = |q: f64| q.clamp(x0, x1);
        s.skin(&[vec![d(f(x), y, z0), d(f(x + w), y, z0)], vec![d(f(x + k), y, z1), d(f(x + w + k), y, z1)]], false, Some(d(0.0, out, 0.0)), if i % 2 == 0 { a } else { b });
    }
    s.skin(&[vec![d(x0, y - out * 0.001, z0), d(x1, y - out * 0.001, z0)], vec![d(x0, y - out * 0.001, z1), d(x1, y - out * 0.001, z1)]], false, Some(d(0.0, out, 0.0)), a);
}

pub(super) fn seat(s: &mut Shop, x: f64, y: f64, z: f64) {
    let m = dyed(LEATHER, [0.13, 0.13, 0.135]);
    s.lump(d(x, y, z), d(0.23, 0.23, 0.07), 0.5, 4, m);
    s.lump(d(x, y + 0.23, z + 0.26), d(0.22, 0.06, 0.25), 0.5, 4, m);
    s.bx(d(x, y, z - 0.11), d(0.34, 0.34, 0.12), 0.01, black());
}

fn steering(s: &mut Shop, x: f64, y: f64, z: f64) {
    let ax = d(0.0, 0.55, 0.83);
    let c = d(x, y, z);
    ring(&mut s.p, c, ax, 0.17, 0.012, 16, black());
    for t in [0.5, 2.6, 4.7] {
        s.rod(&[c, c + (DVec3::X * f64::cos(t) + ax.cross(DVec3::X) * f64::sin(t)) * 0.17], 0.008, 4, black());
    }
    s.rod(&[c, c - ax * 0.45], 0.022, 6, black());
}

/// A small glazed cab: posts, panes with rubber round them, a roof with rounded edges; a man's seat and wheel inside.
#[allow(clippy::too_many_arguments)]
fn glasshouse(s: &mut Shop, x: (f64, f64), y: (f64, f64), z: (f64, f64), waist: f64, lean: f64, m: Mat) {
    let (xc, w) = ((x.0 + x.1) * 0.5, x.1 - x.0);
    let t = 0.055;
    let foot = |px: f64, py: f64, zz: f64| {
        let q = ((zz - z.0) / (z.1 - z.0)).clamp(0.0, 1.0);
        d(xc + (px - xc) * (1.0 - 0.05 * q), if py < (y.0 + y.1) * 0.5 { py + lean * q } else { py - 0.03 * q }, zz)
    };
    // lower panels, then posts and panes
    for px in [x.0 + t * 0.5, x.1 - t * 0.5] {
        for py in [y.0 + t * 0.5, y.1 - t * 0.5] {
            s.beam(foot(px, py, z.0), foot(px, py, z.1), DVec3::X, t, t, 0.012, m);
        }
    }
    let sides: [(DVec3, (f64, f64), (f64, f64)); 4] = [
        (-DVec3::Y, (x.0, y.0), (x.1, y.0)),
        (DVec3::Y, (x.0, y.1), (x.1, y.1)),
        (-DVec3::X, (x.0, y.0), (x.0, y.1)),
        (DVec3::X, (x.1, y.0), (x.1, y.1)),
    ];
    for (o, a, b) in sides {
        let q = |k: f64, zz: f64, off: f64| foot(mix(a.0, b.0, k), mix(a.1, b.1, k), zz) - o * off;
        let pane = |k0: f64, k1: f64, z0: f64, z1: f64, off: f64| vec![vec![q(k0, z0, off), q(k1, z0, off)], vec![q(k0, z1, off), q(k1, z1, off)]];
        if waist > z.0 + 0.05 {
            s.skin(&pane(0.0, 1.0, z.0, waist, 0.006), false, Some(o), m);
            s.skin(&pane(0.0, 1.0, z.0, waist, 0.03), false, Some(-o), black());
        }
        s.skin(&pane(0.02, 0.98, waist, z.1 - 0.02, 0.018), false, Some(o), CLEAR);
        let e = 0.07 / (d(a.0, a.1, 0.0) - d(b.0, b.1, 0.0)).length();
        let c = [q(e, waist + 0.02, 0.012), q(1.0 - e, waist + 0.02, 0.012), q(1.0 - e, z.1 - 0.05, 0.012), q(e, z.1 - 0.05, 0.012)];
        for i in 0..4 {
            s.beam(c[i], c[(i + 1) % 4], o, 0.03, 0.02, 0.005, rubber());
        }
    }
    let c = foot(xc, (y.0 + y.1) * 0.5, z.1);
    let half = d(w * 0.5 + 0.03, (y.1 - y.0 - lean) * 0.5 + 0.06, 0.05);
    s.p.lump(d(c.x, (y.0 + lean + y.1) * 0.5, z.1 + 0.035), half, DMat3::IDENTITY, 0.16, 6, m, |q| q);
    s.bx(d(xc, (y.0 + y.1) * 0.5, z.0 + 0.01), d(w - 0.05, y.1 - y.0 - 0.05, 0.02), 0.0, CARPET);
    let sz = (z.0 + 0.34).min(waist - 0.12).max(z.0 + 0.12);
    seat(s, xc, y.1 - 0.42, sz);
    steering(s, xc, y.0 + lean * 0.4 + 0.30, sz + 0.33);
    s.bx(d(xc, y.0 + lean * 0.3 + 0.13, sz + 0.12), d(w - 0.14, 0.18, 0.24), 0.03, black());
    // wiper on the front pane
    let p = [foot(xc - w * 0.18, y.0, z.1 - 0.05), foot(xc + 0.02, y.0, mix(waist, z.1, 0.35)), foot(xc + w * 0.2, y.0, mix(waist, z.1, 0.12))];
    s.p.bar(&p.map(|p| p - d(0.0, 0.016, 0.0)), 0.006, 4, black());
}

/// A turning amber light on a roof.
pub(super) fn beacon(s: &mut Shop, c: DVec3) {
    s.drum(c, c + DVec3::Z * 0.03, &[(0.06, 0.0), (0.06, 0.8), (0.05, 1.0)], 12, black());
    s.turn(c, DVec3::Z, 14, &[(0.052, 0.03), (0.052, 0.10), (0.04, 0.135), (0.001, 0.145)], lens(AMBER), (0.7, 0.7));
}

/// A works wheel with its tyre, on both sides at `y`.
fn wheels(s: &mut Shop, x: f64, y: f64, r: f64, hw: f64, m: Mat) {
    s.both(|s| s.truck_wheel(d(x, y, r), DVec3::X, r, r * 0.58, hw, 0.45, m, true));
}

/// An aircraft tug: a low slab of ballast on four big tyres, a glazed cab at the front.
pub(super) fn tug(s: &mut Shop, w: f64, h: f64, l: f64, c: [f32; 3]) {
    let m = coat(c);
    let (hw, hl) = (w * 0.5, l * 0.5);
    let r = 0.46f64.min(h * 0.30);
    let (af, ar) = (-l * 0.29, l * 0.30);
    let deck = h * 0.60;
    let lap = r + 0.09;
    wheels(s, hw - 0.17, af, r, 0.155, enamel([0.80, 0.80, 0.78]));
    wheels(s, hw - 0.17, ar, r, 0.155, enamel([0.80, 0.80, 0.78]));
    // the slab over the wheels, the ballast between and beyond them, with softened corners
    let slab = |s: &mut Shop, y0: f64, y1: f64, z0: f64, z1: f64, x: f64, b: f64, m: Mat| s.bx(d(0.0, (y0 + y1) * 0.5, (z0 + z1) * 0.5), d(x * 2.0, y1 - y0, z1 - z0), b, m);
    let zt = r * 2.0 + 0.06;
    slab(s, -hl + 0.02, hl - 0.02, zt, deck.max(zt + 0.12), hw, 0.05, m);
    for (a, b) in [(-hl + 0.02, af - lap), (af + lap, ar - lap), (ar + lap, hl - 0.02)] {
        slab(s, a, b, 0.24, zt + 0.02, hw - 0.004, 0.03, m);
        s.both(|s| {
            // access panels with their catches
            if b - a > 0.8 {
                for k in 0..2 {
                    let y = mix(a, b, 0.27 + 0.46 * k as f64);
                    s.bx(d(hw - 0.003, y, (0.24 + zt) * 0.5), d(0.008, (b - a) * 0.40, zt - 0.40), 0.003, m);
                    s.bx(d(hw + 0.003, y + (b - a) * 0.15, zt - 0.22), d(0.012, 0.09, 0.03), 0.004, black());
                }
            }
        });
    }
    slab(s, -hl + 0.3, hl - 0.3, 0.34, zt, hw - 0.36, 0.0, UNDER);
    s.both(|s| for y in [af, ar] {
        let n = 10;
        let row = |x: f64| -> Vec<DVec3> { (0..=n).map(|i| PI * i as f64 / n as f64).map(|t| d(x, y - (lap - 0.004) * t.cos(), (r + (lap - 0.004) * t.sin()).min(zt - 0.002))).collect() };
        s.skin(&[row(hw - 0.02), row(hw - 0.38)], false, Some(-DVec3::Z), UNDER);
    });
    let deck = deck.max(zt + 0.12);
    // chequered plate on the deck, the bonnet's louvres, grab rails
    s.bx(d(0.0, l * 0.16, deck + 0.006), d(w - 0.24, l * 0.56, 0.012), 0.003, dyed(PLASTIC, [0.17, 0.17, 0.175]));
    for i in 0..9 {
        s.bx(d(0.0, l * 0.18 + 0.055 * i as f64, deck + 0.018), d(w * 0.42, 0.022, 0.014), 0.003, black());
    }
    s.both(|s| s.rod(&[d(hw - 0.10, l * 0.02, deck), d(hw - 0.10, l * 0.02, deck + 0.26), d(hw - 0.10, l * 0.36, deck + 0.26), d(hw - 0.10, l * 0.36, deck)], 0.016, 6, coat([0.85, 0.64, 0.06])));
    glasshouse(s, (-hw * 0.72, hw * 0.72), (-hl + 0.42, -hl + 0.42 + l * 0.27), (deck - 0.35, h - 0.06), deck + 0.03, 0.12, m);
    beacon(s, d(hw * 0.4, -hl + 0.42 + l * 0.18, h + 0.02));
    // both ends: bumper with stripes, lamps, the jaw for the tow bar
    for (y, o) in [(-hl, -1.0), (hl, 1.0)] {
        s.bx(d(0.0, y - o * 0.02, 0.44), d(w - 0.10, 0.10, 0.22), 0.02, black());
        stripes(s, -hw + 0.12, hw - 0.12, y + o * 0.032, 0.36, 0.52, o);
        for z in [0.60, 0.70] {
            s.bx(d(0.0, y + o * 0.05, z), d(0.30, 0.20, 0.03), 0.01, frame());
        }
        s.rod(&[d(0.0, y + o * 0.09, 0.55), d(0.0, y + o * 0.09, 0.80)], 0.022, 8, zinc());
        s.both(|s| {
            let z = zt + 0.02;
            if o < 0.0 {
                s.lamp(d(hw - 0.26, y - 0.005, z - 0.12), -DVec3::Y, 0.075, black());
            } else {
                s.marker(d(hw - 0.24, y - 0.015, z - 0.12), DVec3::Y, (0.16, 0.08), TAIL);
            }
            s.marker(d(hw - 0.42, y - o * 0.015, z - 0.12), d(0.0, o, 0.0), (0.07, 0.07), AMBER);
        });
    }
}

/// A counterbalanced fork-lift truck: mast and forks in front, driver under an overhead guard, weight behind.
pub(super) fn forklift(s: &mut Shop, w: f64, h: f64, l: f64, c: [f32; 3]) {
    let m = coat(c);
    let (hw, hl) = (w * 0.5, l * 0.5);
    // (the forks reach out before the outline the machine is given)
    let y0 = -hl + 0.02;
    let (rf, rr) = ((h * 0.165).min(0.42), (h * 0.135).min(0.34));
    let (af, ar) = (y0 + rf + 0.12, hl - rr - 0.28);
    let steel = enamel([0.82, 0.82, 0.8]);
    s.both(|s| {
        s.truck_wheel(d(hw - 0.12, af, rf), DVec3::X, rf, rf * 0.56, 0.115, 0.5, steel, true);
        s.truck_wheel(d(hw - 0.14, ar, rr), DVec3::X, rr, rr * 0.56, 0.095, 0.4, steel, true);
    });
    let step = rf * 1.15;
    let hood = h * 0.44;
    // frame and step, wings over the front wheels
    s.bx(d(0.0, (af + ar) * 0.5, step * 0.5 + 0.12), d(w - 0.52, ar - af + 0.2, step * 0.62), 0.03, m);
    s.both(|s| {
        s.bx(d(hw - 0.12, (af + rf + ar - rr) * 0.5, step * 0.70), d(0.24, (ar - rr - af - rf - 0.10).max(0.2), 0.05), 0.012, black());
        s.bx(d(hw - 0.13, (af + rf + ar - rr) * 0.5 + 0.05, step * 0.70 + 0.13), d(0.02, (ar - rr - af - rf - 0.10).max(0.2), 0.22), 0.004, m);
        s.guard(d(hw - 0.13, af, rf), rf + 0.07, 0.27, 0.6, 2.75, m);
    });
    // bonnet with the seat, the counterweight: one big casting with rounded flanks
    let b0 = mix(af, ar, 0.42);
    s.p.lump(d(0.0, mix(b0, hl - 0.4, 0.5), (step * 0.6 + hood) * 0.5), d(hw - 0.17, (hl - 0.4 - b0) * 0.5 + 0.06, (hood - step * 0.6) * 0.5), DMat3::IDENTITY, 0.14, 6, black(), |q| q);
    let sec = |x: f64, zb: f64, zt: f64| -> Vec<DVec3> {
        let y1 = hl - 0.02 - 0.16 * (x / hw).powi(4) - 0.05 * (x / hw).powi(2);
        let y0 = ar + if x.abs() > hw - 0.30 { rr + 0.05 } else { -0.05 };
        vec![d(x, y0, zb), d(x, y1 - 0.10, zb), d(x, y1, zb + 0.10), d(x, y1, mix(zb, zt, 0.55)), d(x, y1 - 0.05, zt - 0.10), d(x, y1 - 0.16, zt), d(x, y0.min(y1 - 0.25), zt)]
    };
    let xs = [-hw + 0.01, -hw + 0.06, -hw + 0.27, -hw + 0.31, -0.2, 0.2, hw - 0.31, hw - 0.27, hw - 0.06, hw - 0.01];
    let zt = hood + 0.03;
    s.solid(&xs.map(|x| sec(x, 0.20 + 0.05 * (x / hw).powi(8), zt - 0.05 * (x / hw).powi(8))), m);
    s.both(|s| s.skin(&[(0..=8).map(|i| PI * i as f64 / 8.0).map(|t| d(hw - 0.012, ar - (rr + 0.06) * t.cos(), rr + (rr + 0.06) * t.sin())).collect::<Vec<_>>(), (0..=8).map(|i| PI * i as f64 / 8.0).map(|t| d(hw - 0.012, ar - (rr + 0.17) * t.cos(), (rr + (rr + 0.30) * t.sin()).min(zt - 0.03))).collect()], false, Some(DVec3::X), m));
    for i in 0..5 {
        s.bx(d(0.0, hl - 0.022, 0.42 + 0.05 * i as f64), d(w * 0.42, 0.012, 0.022), 0.0, GAP);
    }
    s.rod(&[d(0.0, hl - 0.01, 0.25), d(0.0, hl - 0.01, 0.40)], 0.022, 8, zinc());
    s.both(|s| s.marker(d(hw - 0.24, hl - 0.075, hood - 0.08), DVec3::Y, (0.10, 0.09), TAIL));
    // gas bottle lying on the weight
    s.drum(d(-0.30, hl - 0.28, zt + 0.17), d(0.30, hl - 0.28, zt + 0.17), &[(0.06, 0.0), (0.135, 0.10), (0.15, 0.2), (0.15, 0.8), (0.135, 0.9), (0.06, 1.0)], 16, dyed(PLASTIC, [0.68, 0.69, 0.68]));
    for x in [-0.16, 0.16] {
        s.bx(d(x, hl - 0.28, zt + 0.02), d(0.05, 0.26, 0.06), 0.008, black());
    }
    seat(s, 0.0, mix(b0, hl - 0.4, 0.42), hood + 0.07);
    steering(s, 0.0, af + rf + 0.10, hood + 0.28);
    s.bx(d(0.0, af + rf - 0.08, mix(step, hood, 0.6)), d(w - 0.42, 0.20, hood - step + 0.25), 0.04, black());
    for i in 0..3 {
        let x = -0.22 - 0.06 * i as f64;
        s.rod(&[d(x, af + rf - 0.05, hood + 0.05), d(x, af + rf - 0.02, hood + 0.20)], 0.007, 5, black());
        s.lump(d(x, af + rf - 0.02, hood + 0.21), d(0.016, 0.016, 0.02), 1.0, 2, black());
    }
    // overhead guard: four bent posts and bars
    let top = h - 0.02;
    s.both(|s| {
        let x = hw - 0.17;
        s.rod(&[d(x, af + rf - 0.10, step), d(x, af + rf + 0.02, hood + 0.2), d(x - 0.04, af + rf + 0.26, top - 0.06), d(x - 0.05, af + rf + 0.34, top)], 0.030, 8, black());
        s.rod(&[d(x, hl - 0.55, hood - 0.05), d(x - 0.02, hl - 0.50, hood + 0.4), d(x - 0.05, hl - 0.62, top - 0.05), d(x - 0.05, hl - 0.70, top)], 0.030, 8, black());
        s.rod(&[d(x - 0.05, af + rf + 0.34, top), d(x - 0.05, hl - 0.70, top)], 0.030, 8, black());
        s.lamp(d(x + 0.05, af + rf + 0.22, top - 0.16), -DVec3::Y, 0.06, black());
    });
    let (g0, g1) = (af + rf + 0.34, hl - 0.70);
    for i in 0..7 {
        let y = mix(g0, g1, i as f64 / 6.0);
        s.bx(d(0.0, y, top + 0.005), d(w - 0.42, 0.022, 0.04), 0.004, black());
    }
    beacon(s, d(-hw * 0.4, g1 - 0.05, top + 0.03));
    // the mast: two pairs of channels, the ram and its chains, a carriage with two forks and a load guard
    let ym = y0 - 0.06;
    let hm = h * 1.02;
    s.both(|s| {
        for (x, y, z0, z1) in [(0.31 * w, ym, 0.08, hm), (0.31 * w - 0.065, ym - 0.012, 0.12, hm + 0.05)] {
            s.bx(d(x, y, (z0 + z1) * 0.5), d(0.016, 0.13, z1 - z0), 0.003, black());
            for q in [-1.0, 1.0] {
                s.bx(d(x - 0.022, y + q * 0.056, (z0 + z1) * 0.5), d(0.045, 0.016, z1 - z0), 0.003, black());
            }
        }
        s.rod(&[d(0.17 * w, ym + 0.02, 0.10), d(0.17 * w, ym + 0.02, hm * 0.62)], 0.030, 8, black());
        s.rod(&[d(0.17 * w, ym + 0.02, hm * 0.6), d(0.17 * w, ym + 0.02, hm - 0.06)], 0.018, 8, CHROME);
        s.bx(d(0.11 * w, ym - 0.03, hm * 0.55), d(0.03, 0.014, hm * 0.85), 0.0, zinc());
        // tilt ram
        s.rod(&[d(0.29 * w, ym + 0.05, step + 0.12), d(0.29 * w, af + rf, step - 0.02)], 0.026, 6, black());
        // fork: a heel and a tapered blade
        let x = 0.21 * w;
        let y = ym - 0.13;
        s.bx(d(x, y, 0.36), d(0.11, 0.042, 0.56), 0.006, black());
        s.across(&[(y + 0.021, 0.055), (y - 1.06, 0.065), (y - 1.09, 0.072), (y - 1.06, 0.080), (y - 0.6, 0.095), (y + 0.021, 0.115)], x - 0.055, x + 0.055, bright([0.36, 0.34, 0.33], 0.45));
        for i in 0..2 {
            s.bx(d(0.12 * w + 0.13 * w * i as f64, ym - 0.10, 1.02), d(0.022, 0.022, 0.84), 0.003, black());
        }
    });
    for z in [0.26, 0.58, hm - 0.03] {
        s.bx(d(0.0, ym - if z < 1.0 { 0.092 } else { 0.0 }, z), d(w * 0.72, 0.04, 0.10), 0.006, black());
    }
    s.bx(d(0.0, ym - 0.10, 1.44), d(w * 0.56, 0.03, 0.03), 0.004, black());
}

/// A terminal tractor: a one-man cab beside its engine, a lifting fifth wheel behind.
pub(super) fn yard_tractor(s: &mut Shop, w: f64, h: f64, l: f64, c: [f32; 3]) {
    let m = coat(c);
    let (hw, hl) = (w * 0.5, l * 0.5);
    let r = 0.48f64.min(h * 0.2);
    let (af, ar) = (-hl + l * 0.22, hl - l * 0.24);
    let steel = enamel([0.82, 0.82, 0.8]);
    s.both(|s| {
        s.truck_wheel(d(hw - 0.17, af, r), DVec3::X, r, r * 0.58, 0.14, 0.1, steel, true);
        s.twins(d(hw - 0.16, ar, r), DVec3::X, r, r * 0.58, 0.14, steel, true);
        s.guard(d(hw - 0.19, af, r), r + 0.09, 0.36, 0.3, 2.9, black());
        s.guard(d(hw - 0.31, ar, r), r + 0.09, 0.62, 0.9, 2.4, black());
        s.bx(d(0.42, 0.1, r * 1.45), d(0.09, l - 0.4, 0.24), 0.01, frame());
        s.lamp(d(hw - 0.28, -hl + 0.02, r * 1.75), -DVec3::Y, 0.08, black());
        s.marker(d(hw - 0.1, -hl + 0.045, r * 1.75), -DVec3::Y, (0.08, 0.10), AMBER);
        s.marker(d(hw - 0.4, hl - 0.03, r * 1.5), DVec3::Y, (0.18, 0.09), TAIL);
    });
    let z0 = r * 2.0 + 0.14;
    // the bonnet on one side, the cab on the other
    s.bx(d(0.0, -hl + 0.10, r * 1.65), d(w - 0.06, 0.16, 0.42), 0.04, black());
    let end = -hl + l * 0.44;
    s.p.lump(d(-hw * 0.52, (-hl + 0.12 + end) * 0.5, z0 + 0.24), d(hw * 0.44, (end + hl - 0.12) * 0.5, 0.34), DMat3::IDENTITY, 0.12, 7, m, |q| q);
    for i in 0..6 {
        s.bx(d(-hw * 0.52, -hl + 0.105, z0 + 0.06 + 0.07 * i as f64), d(hw * 0.68, 0.02, 0.028), 0.004, black());
    }
    s.bx(d(0.0, (-hl + 0.12 + end) * 0.5, z0 - 0.07), d(w - 0.10, end + hl - 0.12, 0.08), 0.015, m);
    glasshouse(s, (0.02, hw - 0.04), (-hl + 0.14, end), (z0 - 0.03, h - 0.09), z0 + 0.62, 0.16, m);
    beacon(s, d(hw * 0.5, end - 0.2, h - 0.02));
    s.rod(&[d(-hw * 0.75, end + 0.08, z0), d(-hw * 0.75, end + 0.08, h - 0.1), d(-hw * 0.75, end + 0.16, h + 0.02)], 0.055, 10, zinc());
    s.bx(d(0.0, (end + hl) * 0.5, z0 - 0.06), d(1.0, hl - end - 0.3, 0.02), 0.004, zinc());
    let plate = [(-0.42, -0.40), (0.42, -0.40), (0.45, 0.0), (0.40, 0.42), (0.14, 0.55), (0.05, 0.10), (-0.05, 0.10), (-0.14, 0.55), (-0.40, 0.42), (-0.45, 0.0)];
    let rows: Vec<Vec<DVec3>> = [z0 + 0.09, z0 + 0.13].into_iter().map(|z| plate.iter().map(|q| d(q.0, ar - 0.2 + q.1, z)).collect()).collect();
    s.skin(&rows, true, None, frame());
    s.p.sheet(&[-0.44, 0.0, 0.44], &[-0.39, 0.1], DVec3::Z, bright([0.2, 0.19, 0.18], 0.3), |x, y| d(x, ar - 0.2 + y, z0 + 0.132));
    s.both(|s| {
        s.p.sheet(&[0.0, 1.0], &[0.1, 0.42], DVec3::Z, bright([0.2, 0.19, 0.18], 0.3), |t, y| d(mix(0.05 + (y - 0.1) * 0.27, 0.43, t), ar - 0.2 + y, z0 + 0.132));
        s.beam(d(0.34, ar - 0.7, z0 - 0.1), d(0.34, ar - 0.1, z0 + 0.07), DVec3::X, 0.10, 0.07, 0.01, frame());
        s.bx(d(hw - 0.2, end - 0.3, r * 0.9), d(0.36, 0.5, 0.03), 0.006, zinc());
    });
}

/// A suitcase lying or standing, with ribs, handle and wheels.
pub(super) fn case(s: &mut Shop, c: DVec3, h: DVec3, turn: f64) {
    let cols = [[0.09, 0.09, 0.10], [0.36, 0.07, 0.07], [0.10, 0.15, 0.28], [0.30, 0.31, 0.32], [0.33, 0.23, 0.14], [0.12, 0.22, 0.20], [0.52, 0.50, 0.46]];
    let i = s.pick(7);
    let soft = s.rnd() < 0.45;
    let m = if soft { dyed(FABRIC, cols[i]) } else { dyed(PLASTIC, cols[i]) };
    let t = DMat3::from_rotation_z(turn);
    s.p.lump(c, h, t, if soft { 0.30 } else { 0.22 }, 4, m, |q| q);
    if !soft {
        for k in [-0.5, 0.0, 0.5] {
            s.p.lump(c + t * d(0.0, k * h.y, 0.0), d(h.x + 0.004, h.y * 0.09, h.z + 0.004), t, 0.25, 2, m, |q| q);
        }
    }
    s.rod(&[c + t * d(h.x, -0.07, 0.0), c + t * d(h.x + 0.022, -0.05, 0.0), c + t * d(h.x + 0.022, 0.05, 0.0), c + t * d(h.x, 0.07, 0.0)], 0.007, 4, black());
}

/// A small tractor drawing three laden dollies.
pub(super) fn baggage_train(s: &mut Shop, w: f64, h: f64, l: f64, c: [f32; 3]) {
    let m = coat(c);
    let hl = l * 0.5;
    let t = 2.4;
    let white = enamel([0.80, 0.80, 0.78]);
    let y0 = -hl;
    let hw = 0.66f64.min(w * 0.5);
    let r = 0.31;
    let (af, ar) = (y0 + 0.50, y0 + t - 0.52);
    s.both(|s| {
        for y in [af, ar] {
            s.truck_wheel(d(hw - 0.09, y, r), DVec3::X, r, r * 0.58, 0.085, 0.45, white, false);
            s.guard(d(hw - 0.10, y, r), r + 0.05, 0.20, 0.25, 2.95, black());
        }
        s.lamp(d(hw - 0.20, y0 + 0.02, 0.60), -DVec3::Y, 0.065, black());
        s.marker(d(hw - 0.14, y0 + t - 0.055, 0.60), DVec3::Y, (0.08, 0.08), TAIL);
        s.bx(d(hw - 0.10, (af + ar) * 0.5, 0.33), d(0.19, ar - af - 2.0 * r - 0.12, 0.04), 0.01, black());
        s.bx(d(hw - 0.19, (af + ar) * 0.5, 0.48), d(0.02, ar - af - 2.0 * r - 0.10, 0.28), 0.004, m);
        s.rod(&[d(hw - 0.10, af + 0.42, 0.7), d(hw - 0.12, af + 0.55, h - 0.12), d(hw - 0.12, y0 + t - 0.35, h - 0.12), d(hw - 0.10, y0 + t - 0.20, 0.75)], 0.022, 6, black());
    });
    s.bx(d(0.0, y0 + 0.06, 0.40), d(hw * 2.0 - 0.02, 0.12, 0.22), 0.03, black());
    let nose = |y: f64, z: f64, x: f64| -> Vec<DVec3> { vec![d(-x, y, 0.34), d(x, y, 0.34), d(x, y, z - 0.10), d(x - 0.09, y, z), d(-x + 0.09, y, z), d(-x, y, z - 0.10)] };
    s.solid(&[nose(y0 + 0.06, 0.70, hw - 0.12), nose(y0 + 0.12, 0.80, hw - 0.09), nose(af + 0.40, 0.90, hw - 0.12)], m);
    s.bx(d(0.0, (y0 + t + af + 0.4) * 0.5, 0.42), d(hw * 2.0 - 0.40, y0 + t - af - 0.45, 0.24), 0.02, m);
    s.bx(d(0.0, y0 + t - 0.36, 0.62), d(hw * 2.0 - 0.06, 0.62, 0.26), 0.05, m);
    for i in 0..5 {
        s.bx(d(0.0, y0 + 0.082, 0.50 + 0.045 * i as f64), d(0.5, 0.02, 0.02), 0.003, black());
    }
    seat(s, 0.0, y0 + t - 0.62, 0.66);
    steering(s, 0.0, af + 0.52, 1.04);
    s.p.lump(d(0.0, (af + 0.55 + y0 + t - 0.35) * 0.5, h - 0.08), d(hw - 0.02, (y0 + t - 0.35 - af - 0.55) * 0.5 + 0.14, 0.035), DMat3::IDENTITY, 0.2, 5, m, |q| q);
    beacon(s, d(0.0, y0 + t - 0.45, h - 0.05));
    for i in 0..3 {
        dolly(s, y0 + t + 1.8 + i as f64 * 2.95, 0.75, 1.25, 1.62);
    }
}

/// A baggage cart with a cloth roof, loaded, its middle at `y`: half width and length, height of the posts.
pub(super) fn dolly(s: &mut Shop, y: f64, bw: f64, bl: f64, top: f64) {
    let steel = zinc();
    let white = enamel([0.80, 0.80, 0.78]);
    let wx = bw - 0.17;
    s.bx(d(0.0, y, 0.45), d(bw * 2.0, bl * 2.0, 0.035), 0.004, steel);
    s.both(|s| {
        s.bx(d(bw - 0.02, y, 0.435), d(0.05, bl * 2.0, 0.10), 0.01, frame());
        for q in [-bl * 0.64, bl * 0.64] {
            s.tyre(d(wx, y + q, 0.20), DVec3::X, 0.20, 0.10, 0.055, 18, false, true);
            s.turn(d(wx, y + q, 0.20), DVec3::X, 18, &[(0.10, 0.045), (0.06, 0.03), (0.04, 0.045), (0.001, 0.05)], white, (0.0, 1.0));
            s.disc(d(wx - 0.05, y + q, 0.20), -DVec3::X, 0.10, 12, UNDER);
        }
        for q in [-bl + 0.03, 0.0, bl - 0.03] {
            s.rod(&[d(bw - 0.03, y + q, 0.46), d(bw - 0.03, y + q, top)], 0.018, 6, steel);
        }
        s.rod(&[d(bw - 0.03, y - bl + 0.03, 1.05), d(bw - 0.03, y + bl - 0.03, 1.05)], 0.013, 5, steel);
    });
    s.bx(d(0.0, y + bl * 0.64, 0.22), d(wx * 2.0 - 0.1, 0.05, 0.05), 0.0, frame());
    s.bx(d(0.0, y - bl * 0.64, 0.22), d(wx * 2.0 - 0.1, 0.05, 0.05), 0.0, frame());
    for q in [-bl + 0.01, bl - 0.01] {
        // closed ends, a sagging roof of coated cloth
        s.bx(d(0.0, y + q, (0.48 + top) * 0.5), d(bw * 2.0 - 0.05, 0.014, top - 0.48), 0.0, dyed(PLASTIC, [0.18, 0.26, 0.36]));
    }
    let cloth = dyed(PLASTIC, [0.20, 0.30, 0.42]);
    for (o, up) in [(0.0, 1.0), (0.010, -1.0)] {
        let rows: Vec<Vec<DVec3>> = grid(-1.0, 1.0, 0.25).into_iter().map(|v: f64| [(-1.02, -0.10), (-1.0, 0.0), (-0.5, 0.055), (0.0, 0.075), (0.5, 0.055), (1.0, 0.0), (1.02, -0.10)].into_iter().map(|(x, z): (f64, f64)| d(x * bw, y + v * (bl + 0.03), top + z - 0.018 * (1.0 - v * v) - o)).collect()).collect();
        s.skin(&rows, false, Some(d(0.0, 0.0, up)), cloth);
    }
    // the bar to the one ahead
    s.rod(&[d(0.18, y - bl, 0.38), d(0.0, y - bl - 0.34, 0.36), d(-0.18, y - bl, 0.38)], 0.020, 6, frame());
    ring(&mut s.p, d(0.0, y - bl - 0.38, 0.36), DVec3::Z, 0.04, 0.014, 10, steel);
    s.rod(&[d(0.0, y - bl - 0.42, 0.30), d(0.0, y - bl - 0.42, 0.46)], 0.014, 6, steel);
    for j in 0..9 {
        let (a, b, k) = (j % 2, (j / 2) % 2, j / 4);
        let (e, f, g) = (s.rnd(), s.rnd(), s.rnd());
        if j == 8 && e < 0.4 {
            continue;
        }
        let h = d(0.25 + 0.05 * e, (bl * 0.27).min(0.34) + 0.05 * f, 0.13 + 0.04 * g);
        let c = if j == 8 { d(0.05, y + 0.1, 0.47 + 0.68 + h.z) } else { d((a as f64 - 0.5) * bw * 0.93, y + (b as f64 - 0.5) * bl * 0.9 + 0.1 * (f - 0.5), 0.47 + 0.33 * k as f64 + h.z) };
        case(s, c, h, (e - 0.5) * 0.22);
    }
}

/// A belt loader: a low chassis with a seat beside a long belt that lifts at the front.
pub(super) fn belt_loader(s: &mut Shop, w: f64, h: f64, l: f64, c: [f32; 3]) {
    let m = coat(c);
    let (hw, hl) = (w * 0.5, l * 0.5);
    let body = l * 0.60;
    let (y0, y1) = (-body * 0.5 + 0.2, body * 0.5 + 0.2);
    let r = 0.36;
    let (af, ar) = (y0 + 0.62, y1 - 0.62);
    let white = enamel([0.80, 0.80, 0.78]);
    s.both(|s| {
        for y in [af, ar] {
            s.truck_wheel(d(hw - 0.13, y, r), DVec3::X, r, r * 0.58, 0.11, 0.4, white, true);
            s.guard(d(hw - 0.14, y, r), r + 0.06, 0.27, 0.15, 3.0, black());
        }
        s.bx(d(hw - 0.12, (af + ar) * 0.5, 0.50), d(0.22, ar - af - 2.0 * r - 0.18, 0.44), 0.03, m);
        for (y, o) in [(y0, -1.0), (y1, 1.0)] {
            s.bx(d(hw * 0.5, y, 0.50), d(hw - 0.03, 0.14, 0.30), 0.03, m);
            if o < 0.0 {
                s.lamp(d(hw - 0.2, y - 0.075, 0.52), -DVec3::Y, 0.065, black());
            } else {
                s.marker(d(hw - 0.2, y + 0.07, 0.52), DVec3::Y, (0.14, 0.08), TAIL);
            }
        }
    });
    s.bx(d(0.0, (y0 + y1) * 0.5, 0.52), d(w - 0.60, y1 - y0 - 0.1, 0.24), 0.02, frame());
    s.bx(d(0.0, (y0 + y1) * 0.5, 0.80), d(w - 0.10, y1 - y0 - 0.06, 0.05), 0.015, m);
    // the driver sits on the left, the belt runs along the right
    let x = hw * 0.55;
    s.bx(d(x, y0 + 0.45, 0.98), d(hw * 0.72, 0.36, 0.34), 0.05, m);
    seat(s, x, y0 + 1.30, 1.04);
    steering(s, x, y0 + 0.80, 1.36);
    s.rod(&[d(hw - 0.06, y0 + 1.75, 0.82), d(hw - 0.06, y0 + 1.75, 1.5), d(0.18, y0 + 1.75, 1.5), d(0.18, y0 + 1.75, 0.82)], 0.022, 6, black());
    beacon(s, d(hw - 0.06, y0 + 1.75, 1.52));
    // the belt: two side beams, rollers at the ends, black ribbed rubber, a rail
    let bx = -hw * 0.42;
    let (a, b) = (d(bx, hl - 0.25, 0.92), d(bx, -hl + 0.12, h - 0.18));
    let e = (b - a).normalize();
    let up = DVec3::X.cross(e) * if DVec3::X.cross(e).z < 0.0 { -1.0 } else { 1.0 };
    let half = 0.40;
    for q in [-1.0, 1.0] {
        s.beam(a + d(q * (half + 0.04), 0.0, 0.0), b + d(q * (half + 0.04), 0.0, 0.0), up, 0.05, 0.22, 0.012, m);
    }
    let len = a.distance(b);
    let n = 14;
    let rr = 0.075;
    let mut loop_: Vec<DVec3> = vec![];
    for i in 0..=6 { let t = PI * i as f64 / 6.0; loop_.push(a - e * rr * t.sin() - up * rr * t.cos()); }
    for i in 0..=6 { let t = PI * i as f64 / 6.0; loop_.push(b + e * rr * t.sin() + up * rr * t.cos()); }
    loop_.push(loop_[0]);
    s.strap(&loop_, DVec3::X, half * 2.0, 0.010, dyed(PLASTIC, [0.12, 0.12, 0.12]));
    for i in 0..n * 2 {
        let c = a + e * len * (i as f64 + 0.5) / (n * 2) as f64 + up * (rr + 0.008);
        s.beam(c - DVec3::X * (half - 0.04), c + DVec3::X * (half - 0.04), up, 0.012, 0.010, 0.0, black());
    }
    let q = d(-(half + 0.04), 0.0, 0.0);
    for i in 0..=5 {
        let c = a.lerp(b, 0.06 + 0.88 * i as f64 / 5.0) + q;
        s.rod(&[c, c + up * 0.62], 0.016, 6, coat([0.85, 0.64, 0.06]));
    }
    for k in [0.35, 0.62] {
        s.rod(&[a.lerp(b, 0.06) + q + up * k, a.lerp(b, 0.94) + q + up * k], 0.016, 6, coat([0.85, 0.64, 0.06]));
    }
    // what lifts it
    for q in [-0.28, 0.28] {
        let p = a.lerp(b, 0.66) + d(q, 0.0, 0.0) - up * 0.10;
        let f = d(bx + q, y0 + 0.9, 0.80);
        s.rod(&[f, f.lerp(p, 0.55)], 0.045, 8, black());
        s.rod(&[f.lerp(p, 0.5), p], 0.028, 8, CHROME);
        s.beam(d(bx + q, y1 - 0.25, 0.80), a.lerp(b, 0.16) + d(q, 0.0, 0.0) - up * 0.08, DVec3::X, 0.07, 0.07, 0.01, frame());
    }
    // rubber lips where it touches the aircraft
    s.drum(b + e * 0.09 - DVec3::X * (half + 0.07), b + e * 0.09 + DVec3::X * (half + 0.07), &[(0.055, 0.0), (0.055, 1.0)], 12, rubber());
}

/// Passenger steps on a small chassis: closed flanks, lit treads, a landing at the aircraft's sill (`h`).
pub(super) fn air_stairs(s: &mut Shop, w: f64, h: f64, l: f64, c: [f32; 3]) {
    let m = coat(c);
    let (hw, hl) = (w * 0.5, l * 0.5);
    let foot = hl - 0.25;
    let land = -hl + 1.35;
    let sill = h + 0.2;
    let n = ((sill - 0.30) / 0.19).round().max(3.0) as usize;
    let sw = w * 0.36;
    let step = |i: f64| d(0.0, foot - 0.30 - (foot - 0.30 - land) * i / n as f64, 0.30 + (sill - 0.30) * i / n as f64);
    let r = 0.30;
    let white = enamel([0.80, 0.80, 0.78]);
    s.both(|s| {
        for y in [-hl + 0.75, hl - 0.95] {
            s.truck_wheel(d(hw - 0.12, y, r), DVec3::X, r, r * 0.58, 0.085, 0.45, white, false);
            s.guard(d(hw - 0.12, y, r), r + 0.05, 0.22, 0.2, 2.95, black());
        }
        s.bx(d(hw * 0.55, 0.0, 0.40), d(0.12, l - 0.7, 0.18), 0.01, frame());
        s.lamp(d(hw - 0.22, -hl + 0.10, 0.50), -DVec3::Y, 0.06, black());
        s.marker(d(hw - 0.22, hl - 0.12, 0.46), DVec3::Y, (0.12, 0.07), TAIL);
        // the flank: a plate that follows the flight, glass above it, a rail
        let (a, b) = (step(0.0), step(n as f64));
        let x = sw + 0.03;
        let k = d(x, 0.0, 0.0);
        s.across(&[(a.y + 0.25, a.z - 0.10), (a.y + 0.25, a.z + 0.16), (b.y + 0.05, b.z + 0.16), (b.y + 0.05, b.z - 0.32)], x - 0.02, x + 0.02, m);
        s.skin(&[vec![a + k + d(0.0, 0.15, 0.17), b + k + d(0.0, 0.05, 0.17)], vec![a + k + d(0.0, 0.15, 0.92), b + k + d(0.0, 0.05, 0.92)]], false, Some(DVec3::X), CLEAR);
        s.rod(&[a + k + d(0.0, 0.22, 0.12), a + k + d(0.0, 0.22, 0.90), a + k + d(0.0, 0.10, 0.99), b + k + d(0.0, 0.06, 0.99), d(x, -hl + 0.06, b.z + 0.99), d(x, -hl + 0.06, b.z)], 0.021, 8, bright([0.75, 0.75, 0.76], 0.3));
        for i in 1..5 {
            let p = a.lerp(b, i as f64 / 5.0) + k;
            s.rod(&[p + d(0.0, 0.0, 0.14), p + d(0.0, 0.0, 0.98)], 0.014, 6, zinc());
        }
        s.skin(&[vec![d(x, -hl + 0.08, b.z), d(x, b.y + 0.05, b.z)], vec![d(x, -hl + 0.08, b.z + 0.92), d(x, b.y + 0.05, b.z + 0.92)]], false, Some(DVec3::X), CLEAR);
        // struts up to the landing: a lifting ram and a scissor
        s.rod(&[d(sw - 0.08, -hl + 1.2, 0.5), d(sw - 0.08, -hl + 1.1, mix(0.5, sill, 0.62))], 0.055, 10, m);
        s.rod(&[d(sw - 0.08, -hl + 1.1, mix(0.5, sill, 0.6)), d(sw - 0.08, -hl + 1.05, sill - 0.12)], 0.036, 10, CHROME);
        s.beam(d(sw - 0.02, hl - 1.6, 0.48), d(sw - 0.02, land + 0.2, sill - 0.30), DVec3::X, 0.10, 0.06, 0.008, frame());
        s.beam(d(sw - 0.10, -hl + 0.35, 0.48), d(sw - 0.10, mix(foot, land, 0.55), mix(0.3, sill, 0.5)), DVec3::X, 0.08, 0.05, 0.008, frame());
        // a stabiliser pad
        s.rod(&[d(hw - 0.35, 0.1, 0.45), d(hw - 0.35, 0.1, 0.07)], 0.035, 8, zinc());
        s.drum(d(hw - 0.35, 0.1, 0.01), d(hw - 0.35, 0.1, 0.07), &[(0.12, 0.0), (0.12, 0.4), (0.05, 1.0)], 12, black());
    });
    for i in 0..n {
        let p = step(i as f64 + 1.0);
        s.bx(p + d(0.0, 0.15, -0.015), d(sw * 2.0, 0.31, 0.03), 0.006, zinc());
        s.bx(p + d(0.0, 0.30, -0.012), d(sw * 2.0, 0.025, 0.038), 0.004, plain([0.85, 0.65, 0.07], 0.5));
        s.bx(p + d(0.0, 0.012, -0.10), d(sw * 2.0, 0.012, 0.17), 0.0, frame());
    }
    s.bx(d(0.0, (-hl + land) * 0.5 + 0.03, sill - 0.05), d(sw * 2.0 + 0.10, land + hl - 0.06, 0.09), 0.012, m);
    s.bx(d(0.0, (-hl + land) * 0.5 + 0.03, sill), d(sw * 2.0 - 0.02, land + hl - 0.10, 0.012), 0.0, dyed(PLASTIC, [0.17, 0.17, 0.175]));
    s.drum(d(-sw - 0.08, -hl + 0.04, sill - 0.03), d(sw + 0.08, -hl + 0.04, sill - 0.03), &[(0.06, 0.0), (0.06, 1.0)], 12, rubber());
    // chassis skirts, the driver's place under the landing
    for (y, o) in [(-hl + 0.12, -1.0), (hl - 0.16, 1.0)] {
        s.bx(d(0.0, y, 0.44), d(w - 0.08, 0.12, 0.30), 0.03, m);
        stripes(s, -hw + 0.4, hw - 0.4, y + o * 0.062, 0.36, 0.50, o);
    }
    s.bx(d(0.0, 0.0, 0.50), d(w - 0.42, l - 0.5, 0.05), 0.01, frame());
    s.bx(d(0.0, 0.35, 0.72), d(w * 0.62, 1.3, 0.42), 0.05, m);
    if sill > 1.9 {
        s.bx(d(hw * 0.3, -hl + 0.42, 0.74), d(0.7, 0.24, 0.42), 0.05, m);
        seat(s, hw * 0.3, -hl + 1.05, 0.80);
        steering(s, hw * 0.3, -hl + 0.62, 1.12);
    }
}

/// A plain wheel on an axle along x, the same from both sides: landing gear, cranes, bogies. (its middle, radius, width)
pub(super) fn plain_wheel(s: &mut Shop, c: DVec3, r: f64, w: f64) {
    let hw = w * 0.5;
    let hub = r * 0.56;
    let n = 20;
    s.tyre(c, DVec3::X, r, hub, hw * 0.98, n, false, true);
    let m = bright([0.66, 0.67, 0.68], 0.42);
    for o in [-1.0, 1.0] {
        s.turn(c, DVec3::X * o, n, &[(hub, hw * 0.84), (hub * 0.95, hw * 0.88), (hub * 0.86, hw * 0.55), (hub * 0.52, hw * 0.60), (hub * 0.42, hw * 0.86), (hub * 0.2, hw * 0.92), (0.001, hw * 0.93)], m, (0.0, 1.0));
        for k in 0..6 {
            let t = PI * k as f64 / 3.0;
            s.stud(c + d(o * hw * 0.61, hub * 0.70 * t.cos(), hub * 0.70 * t.sin()), DVec3::X * o, hub * 0.06, m);
        }
    }
}
