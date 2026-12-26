//! Railway engines: a tank engine of the age of steam, and the shunting diesel that took its place. Front along -y.

use super::carts::shade;
use super::rail::{bogie, headstock, GAUGE as RUN};
use super::shop::*;
use crate::vehicle::procedural::coach::mix;
use crate::vehicle::procedural::piece::*;
use crate::vehicle::procedural::sheet::grid;
use glam::DVec3;
use std::f64::consts::{PI, TAU};

/// A window or doorway in a wall: from, to along it and up it; glazed or open.
pub(super) type Hole = ([f64; 2], [f64; 2], bool);

/// A flat wall standing on `o`: `u` along it, `n` out of it, `len` by `h`, `t` thick, with openings (left to right, none above another).
pub(super) fn wall(s: &mut Shop, o: DVec3, u: DVec3, n: DVec3, len: f64, h: f64, t: f64, holes: &[Hole], m: Mat) {
    let put = |s: &mut Shop, a: [f64; 2], b: [f64; 2]| {
        if a[1] - a[0] > 1e-3 && b[1] - b[0] > 1e-3 {
            let c = o + u * (a[0] + a[1]) * 0.5 + DVec3::Z * (b[0] + b[1]) * 0.5 - n * t * 0.5;
            s.block(c, [u, n, DVec3::Z], d(a[1] - a[0], t, b[1] - b[0]), 0.0, m);
        }
    };
    let mut from = 0.0;
    for (a, b, glazed) in holes {
        put(s, [from, a[0]], [0.0, h]);
        put(s, *a, [0.0, b[0]]);
        put(s, *a, [b[1], h]);
        from = a[1];
        // the frame round it
        let (w, tall) = (a[1] - a[0], b[1] - b[0]);
        let c = o + u * (a[0] + a[1]) * 0.5 + DVec3::Z * (b[0] + b[1]) * 0.5;
        let rim = if *glazed { rubber() } else { shade(m, 0.85) };
        for q in [-1.0, 1.0] {
            s.block(c + u * q * w * 0.5 + n * 0.004, [u, n, DVec3::Z], d(0.05, 0.026, tall + 0.05), 0.0, rim);
            // (a hole that goes on in the wall above or below has no edge there)
            if if q < 0.0 { b[0] > 1e-3 } else { b[1] < h - 1e-3 } {
                s.block(c + DVec3::Z * q * tall * 0.5 + n * 0.004, [u, n, DVec3::Z], d(w + 0.05, 0.026, 0.05), 0.0, rim);
            }
        }
        if *glazed {
            for (e, side) in [(0.0, n), (-0.012, -n)] {
                let row: Vec<DVec3> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, z)| c + u * x * w * 0.5 + DVec3::Z * z * tall * 0.5 - n * (t * 0.5 - e)).to_vec();
                s.lid(&row, side, CLEAR);
            }
        }
    }
    put(s, [from, len], [0.0, h]);
}

/// A hand rail along a line on short posts reaching back along `back`.
pub(super) fn hand_rail(s: &mut Shop, line: &[DVec3], back: DVec3, m: Mat) {
    s.rod(line, 0.014, 6, m);
    for p in line {
        s.rod(&[*p, *p + back], 0.010, 5, m);
    }
}

/// An open step ladder of `n` treads under `top`, on the side `x`.
pub(super) fn steps(s: &mut Shop, x: f64, y: f64, top: f64, low: f64, n: usize, m: Mat) {
    for q in [-0.22, 0.22] {
        s.bx(d(x, y + q, (top + low) * 0.5), d(0.10, 0.012, top - low), 0.0, m);
    }
    for i in 0..n {
        s.bx(d(x + 0.03, y, mix(low + 0.01, top, i as f64 / n as f64)), d(0.20, 0.44, 0.022), 0.0, shade(m, 1.5));
    }
}

/// A driving wheel: spokes, a balance weight opposite the crank, a steel tyre with its flange.
fn driver(s: &mut Shop, y: f64, r: f64, crank: f64, paint: Mat) {
    let c = d(RUN, y, r);
    let steel = bright([0.62, 0.61, 0.60], 0.25);
    let x = DVec3::X;
    s.turn(c, x, 40, &[(r - 0.075, 0.055), (r - 0.004, 0.066), (r, 0.055), (r, -0.040)], steel, (0.8, 0.6));
    s.turn(c, x, 40, &[(r, -0.040), (r + 0.028, -0.052), (r + 0.028, -0.066), (r - 0.075, -0.070)], steel, (0.5, -0.6));
    s.turn(c, x, 40, &[(r - 0.075, 0.048), (r - 0.13, 0.044), (r - 0.13, -0.04), (r - 0.075, -0.05)], paint, (-0.5, 0.2));
    s.turn(c, x, 20, &[(0.150, -0.06), (0.150, 0.075), (0.125, 0.095), (0.085, 0.095), (0.085, 0.13), (0.002, 0.135)], paint, (0.7, 0.7));
    let n = 14;
    for i in 0..n {
        let a = TAU * (i as f64 + 0.5) / n as f64;
        let v = d(0.0, a.cos(), a.sin());
        s.drum(c + v * 0.13, c + v * (r - 0.11), &[(0.036, 0.0), (0.026, 1.0)], 6, paint);
    }
    // the weight: a crescent between the spokes
    let w: Vec<(f64, f64)> = (0..=12).map(|i| crank + PI + mix(-0.62, 0.62, i as f64 / 12.0)).map(|a| (y + (r - 0.115) * a.cos(), r + (r - 0.115) * a.sin())).collect();
    s.across(&w, RUN - 0.03, RUN + 0.045, paint);
    // the crank's boss and pin
    let p = c + d(0.0, crank.cos(), crank.sin()) * CRANK;
    s.beam(c + x * 0.045, p + x * 0.045, x, 0.17, 0.09, 0.0, paint);
    s.drum(p + x * 0.02, p + x * 0.10, &[(0.095, 0.0), (0.09, 1.0)], 14, paint);
}
/// How far the pins are from the axles' middles.
const CRANK: f64 = 0.29;

/// A rod of forged steel from pin to pin, fluted, with its round ends and brass bushes.
fn side_rod(s: &mut Shop, a: DVec3, b: DVec3, w: f64) {
    let m = bright([0.66, 0.66, 0.65], 0.24);
    s.beam(a, b, DVec3::X, w, 0.035, 0.0, m);
    s.beam(a.lerp(b, 0.12) + DVec3::X * 0.0185, a.lerp(b, 0.88) + DVec3::X * 0.0185, DVec3::X, w * 0.42, 0.003, 0.0, shade(m, 0.45));
    for p in [a, b] {
        s.drum(p - DVec3::X * 0.028, p + DVec3::X * 0.030, &[(w * 0.86, 0.0), (w * 0.86, 0.9), (w * 0.80, 1.0)], 16, m);
        s.drum(p, p + DVec3::X * 0.050, &[(w * 0.52, 0.0), (w * 0.48, 1.0)], 12, brass());
    }
}

/// A tank engine with six coupled wheels, `l` long over its buffers.
pub(super) fn steam(s: &mut Shop, w: f64, h: f64, l: f64, col: [f32; 3], number: usize) {
    let reach = 0.42;
    let hl = l * 0.5 - reach;
    let paint = enamel(col);
    let black = enamel([0.045, 0.045, 0.048]);
    let soot = plain([0.075, 0.073, 0.072], 0.62);
    let red = enamel([0.55, 0.06, 0.045]);
    let line = enamel([0.78, 0.66, 0.36]);
    let steel = bright([0.66, 0.66, 0.65], 0.24);
    let hw = w * 0.5 - 0.16;
    let deck = 1.34;
    // the frame plates, seen between the wheels, and what joins them
    s.both(|s| {
        s.across(&[(-hl, 0.90), (-hl + 0.7, 0.62), (hl - 0.9, 0.62), (hl, 0.90), (hl, deck - 0.02), (-hl, deck - 0.02)], 0.54, 0.575, red);
        s.bx(d(hw - 0.02, 0.0, deck - 0.09), d(0.03, hl * 2.0, 0.16), 0.0, red);
    });
    for y in [-hl + 0.6, -0.9, 0.9, hl - 0.6] {
        s.bx(d(0.0, y, 0.95), d(1.08, 0.04, 0.6), 0.0, black);
    }
    s.bx(d(0.0, 0.0, deck - 0.01), d(hw * 2.0, hl * 2.0, 0.025), 0.0, black);
    for o in [-1.0, 1.0] {
        headstock(s, o * hl, o, 1.06, reach, w - 0.30, red);
        s.bx(d(0.0, o * (hl - 0.025), deck - 0.085), d(w - 0.30, 0.05, 0.15), 0.0, red);
        // lamps on their irons
        s.both(|s| {
            let c = d(0.92, o * (hl - 0.10), deck + 0.03);
            s.bx(c + d(0.0, 0.0, 0.13), d(0.17, 0.17, 0.22), 0.012, black);
            s.lamp(c + d(0.0, o * 0.10, 0.14), d(0.0, o, 0.0), 0.062, brass());
            s.drum(c + d(0.0, 0.0, 0.24), c + d(0.0, 0.0, 0.31), &[(0.07, 0.0), (0.05, 0.5), (0.055, 0.6), (0.03, 1.0)], 10, black);
        });
    }
    // wheels, rods and cylinders
    let r = 0.62;
    let axles = [-1.62, 0.0, 1.62];
    let crank = 0.62f64;
    let pin = |y: f64, x: f64| d(x, y + CRANK * crank.cos(), r + CRANK * crank.sin());
    for y in axles {
        s.rod(&[d(-0.8, y, r), d(0.8, y, r)], 0.075, 10, iron());
    }
    s.both(|s| {
        for y in axles {
            driver(s, y, r, crank, red);
            // springs over the axle boxes, sand pipes, brakes
            s.leaf_spring(d(0.63, y, r + 0.20), 0.42, 0.10, 0.08, 5);
            s.bx(d(RUN, y + r + 0.055, r - 0.04), d(0.09, 0.05, 0.30), 0.0, iron());
            s.beam(d(RUN + 0.02, y + r + 0.085, r - 0.10), d(RUN + 0.02, y + r + 0.05, deck - 0.05), DVec3::X, 0.045, 0.02, 0.0, iron());
        }
        let x = RUN + 0.145;
        side_rod(s, pin(axles[0], x), pin(axles[1], x), 0.10);
        side_rod(s, pin(axles[1], x), pin(axles[2], x), 0.10);
        // the cylinder with its steam chest, piston rod and slide bars
        let cx = 1.02;
        let (y0, y1) = (-hl + 0.62, -hl + 1.30);
        s.drum(d(cx, y0, r + 0.05), d(cx, y1, r + 0.05), &[(0.15, 0.0), (0.22, 0.04), (0.25, 0.05), (0.25, 0.95), (0.22, 0.96), (0.15, 1.0)], 24, black);
        s.bx(d(cx - 0.05, (y0 + y1) * 0.5, r + 0.43), d(0.40, 0.60, 0.32), 0.03, black);
        for i in 0..8 {
            let a = TAU * i as f64 / 8.0;
            s.stud(d(cx + 0.185 * a.cos(), y0 + 0.024, r + 0.05 + 0.185 * a.sin()), -DVec3::Y, 0.014, steel);
        }
        let cross = d(cx + 0.02, pin(axles[1], x).y - 1.62, r + 0.05);
        s.rod(&[d(cx, y1 - 0.02, r + 0.05), cross], 0.028, 8, steel);
        for q in [-0.10, 0.10] {
            s.bx(d(cx, y1 + 0.36, r + 0.05 + q), d(0.06, 0.78, 0.028), 0.0, steel);
        }
        s.bx(cross, d(0.09, 0.18, 0.17), 0.015, steel);
        side_rod(s, cross + DVec3::X * 0.06, pin(axles[1], x + 0.075), 0.085);
        // the steps up to the cab and at the front
        steps(s, hw - 0.12, hl - 1.10, deck - 0.03, 0.46, 2, black);
        steps(s, hw - 0.12, -hl + 0.26, deck - 0.03, 0.62, 2, black);
        s.rod(&[d(hw - 0.35, axles[0] - r - 0.08, deck), d(RUN + 0.12, axles[0] - r - 0.10, 0.5), d(RUN, axles[0] - r + 0.03, 0.16)], 0.018, 6, iron());
    });
    // boiler, smoke box and what stands on them
    let zc = 2.16;
    let (sb0, sb1, back) = (-hl + 0.52, -hl + 1.52, hl - 2.35);
    let rb = 0.64;
    s.turn(d(0.0, 0.0, zc), DVec3::Y, 40, &[(rb, sb1), (rb, back)], paint, (1.0, 0.0));
    s.turn(d(0.0, 0.0, zc), DVec3::Y, 40, &[(0.60, sb0 - 0.012), (0.67, sb0), (0.68, sb0 + 0.015), (0.68, sb1 - 0.01), (0.66, sb1 + 0.012), (rb - 0.01, sb1 + 0.012)], soot, (1.0, -0.2));
    s.turn(d(0.0, sb0 - 0.012, zc), -DVec3::Y, 36, &[(0.62, 0.0), (0.53, 0.0), (0.525, 0.022), (0.505, 0.030), (0.36, 0.075), (0.18, 0.098), (0.002, 0.105)], soot, (0.2, 1.0));
    for z in [-0.24, 0.24] {
        s.strap(&[d(0.60, sb0 - 0.035, zc + z), d(0.50, sb0 - 0.055, zc + z), d(0.30, sb0 - 0.098, zc + z), d(0.02, sb0 - 0.116, zc + z)], DVec3::Z, 0.06, 0.016, soot);
    }
    s.rod(&[d(0.60, sb0 - 0.045, zc - 0.32), d(0.60, sb0 - 0.045, zc + 0.32)], 0.022, 7, steel);
    let hub = d(0.0, sb0 - 0.115, zc);
    s.drum(hub, hub - DVec3::Y * 0.10, &[(0.05, 0.0), (0.03, 0.6), (0.035, 1.0)], 10, steel);
    for (a, q) in [(0.7f64, 0.06), (2.4, 0.095)] {
        s.rod(&[hub - DVec3::Y * q, hub - DVec3::Y * (q + 0.01) + d(a.cos(), 0.0, a.sin()) * 0.23], 0.013, 6, steel);
    }
    // saddle under the smoke box, and the fire box between the frames
    s.along(&[(-0.56, deck), (0.56, deck), (0.50, zc - 0.36), (-0.50, zc - 0.36)], sb0 + 0.03, sb1 - 0.03, soot);
    s.along(&[(-0.52, 0.72), (0.52, 0.72), (0.62, zc - 0.2), (-0.62, zc - 0.2)], back - 1.35, back, black);
    // bands round the lagging, lined out
    for i in 0..5 {
        let y = mix(sb1 + 0.05, back - 0.06, i as f64 / 4.0);
        s.turn(d(0.0, y, zc), DVec3::Y, 40, &[(rb, -0.03), (rb + 0.007, -0.027), (rb + 0.007, 0.027), (rb, 0.03)], black, (1.0, 0.0));
        for q in [-0.040, 0.040] {
            s.turn(d(0.0, y + q, zc), DVec3::Y, 40, &[(rb + 0.0015, -0.005), (rb + 0.0015, 0.005)], line, (1.0, 0.0));
        }
    }
    let up = DVec3::Z;
    let stack = d(0.0, (sb0 + sb1) * 0.5 - 0.04, zc);
    let tall = h - 0.06 - zc;
    s.turn(stack, up, 28, &[(0.34, 0.58), (0.27, 0.66), (0.205, 0.78), (0.19, 0.95), (0.205, tall - 0.17), (0.225, tall - 0.14), (0.265, tall - 0.12), (0.27, tall - 0.04), (0.24, tall)], soot, (1.0, 0.1));
    s.turn(stack, up, 28, &[(0.24, tall), (0.18, tall), (0.17, tall - 0.5)], shade(soot, 0.6), (-0.4, 1.0));
    s.disc(stack + up * (tall - 0.5), up, 0.17, 20, GAP);
    let dome = d(0.0, mix(sb1, back, 0.42), zc);
    s.turn(dome, up, 30, &[(0.42, 0.52), (0.35, 0.60), (0.305, 0.68), (0.295, 0.90), (0.27, 1.02), (0.20, 1.10), (0.10, 1.14), (0.002, 1.15)], paint, (1.0, 0.3));
    let sand = d(0.0, mix(sb1, back, 0.12), zc);
    s.turn(sand, up, 26, &[(0.36, 0.56), (0.28, 0.64), (0.26, 0.86), (0.20, 0.94), (0.06, 0.97), (0.002, 0.975)], paint, (1.0, 0.3));
    let valve = d(0.0, back - 0.40, zc + rb - 0.02);
    s.bx(valve + up * 0.04, d(0.40, 0.26, 0.10), 0.02, black);
    s.both(|s| {
        s.drum(valve + d(0.09, 0.0, 0.08), valve + d(0.09, 0.0, 0.33), &[(0.06, 0.0), (0.05, 0.2), (0.045, 0.7), (0.06, 0.8), (0.035, 1.0)], 12, brass());
        // pipes along the boiler, the hand rail and its knobs
        s.rod(&[d(0.45, back - 0.05, zc + 0.52), d(0.47, sb1 + 0.4, zc + 0.52), d(0.63, sb1 + 0.1, zc + 0.27), d(0.70, sb0 + 0.55, zc + 0.02)], 0.022, 7, bright([0.72, 0.42, 0.28], 0.3));
        let y = [sb0 + 0.12, sb1 - 0.1, mix(sb1, back, 0.35), mix(sb1, back, 0.7), back - 0.05];
        let rail: Vec<DVec3> = y.iter().map(|y| d(0.68, *y, zc + 0.30)).collect();
        hand_rail(s, &rail, d(-0.09, 0.0, -0.03), steel);
    });
    let whistle = d(0.28, back - 0.12, zc + rb - 0.08);
    s.drum(whistle, whistle + up * 0.36, &[(0.018, 0.0), (0.018, 0.4), (0.042, 0.42), (0.042, 0.55), (0.030, 0.58), (0.042, 0.62), (0.042, 0.92), (0.01, 1.0)], 10, brass());
    // side tanks: plates riveted along their edges, lined out
    let (t0, t1) = (sb1 + 0.45, back + 0.02);
    let (tw, tz0, tz1) = (hw - 0.02, deck + 0.005, zc + 0.42);
    s.both(|s| {
        let c = d((tw + 0.67) * 0.5, (t0 + t1) * 0.5, (tz0 + tz1) * 0.5);
        s.bx(c, d(tw - 0.67, t1 - t0, tz1 - tz0), 0.028, paint);
        for z in [tz0 + 0.045, tz1 - 0.045] {
            s.studs(d(tw, t0 + 0.05, z), d(tw, t1 - 0.05, z), ((t1 - t0) / 0.13) as usize, DVec3::X, 0.010, paint);
        }
        for y in [t0 + 0.045, t1 - 0.045] {
            s.studs(d(tw, y, tz0 + 0.15), d(tw, y, tz1 - 0.15), 7, DVec3::X, 0.010, paint);
        }
        frame_line(s, tw + 0.0015, [t0 + 0.12, t1 - 0.12], [tz0 + 0.12, tz1 - 0.12], line);
        let f = d(0.95, t0 + 0.42, tz1);
        s.drum(f, f + up * 0.10, &[(0.17, 0.0), (0.17, 0.7), (0.13, 1.0)], 16, black);
        s.rod(&[f + d(-0.18, 0.0, 0.08), f + d(0.0, 0.0, 0.12), f + d(0.20, 0.0, 0.08)], 0.016, 6, steel);
    });
    for o in [-1.0, 1.0] {
        plate_number(s, d(o * tw, (t0 + t1) * 0.5, (tz0 + tz1) * 0.5 + 0.02), o, number);
    }
    // the cab, open above its doors, and the bunker behind it
    let (c0, c1) = (back, hl - 0.95);
    let eave = h - 0.62;
    let out = |x: f64| if x > 0.0 { DVec3::X } else { -DVec3::X };
    let clen = c1 - c0;
    for x in [-1.0, 1.0] {
        let doorway = ([clen * 0.42, clen * 0.94], [0.92, eave - deck - 0.10], false);
        wall(s, d(x * tw, c0, deck), DVec3::Y, out(x), clen, eave - deck, 0.02, &[doorway], paint);
        s.rod(&[d(x * (tw + 0.05), c0 + clen * 0.40, deck + 0.3), d(x * (tw + 0.05), c0 + clen * 0.40, eave - 0.3)], 0.014, 6, steel);
        s.rod(&[d(x * (tw + 0.05), c0 + clen * 0.97, deck + 0.3), d(x * (tw + 0.05), c0 + clen * 0.97, eave - 0.3)], 0.014, 6, steel);
    }
    // front and back sheets, two spectacle glasses in each
    let glass = [([0.16, 0.56], [1.42, 1.92], true), ([tw * 2.0 - 0.56, tw * 2.0 - 0.16], [1.42, 1.92], true)];
    wall(s, d(-tw, c0, deck), DVec3::X, -DVec3::Y, tw * 2.0, eave - deck, 0.02, &glass, paint);
    wall(s, d(-tw, c1, deck), DVec3::X, DVec3::Y, tw * 2.0, eave - deck, 0.02, &glass, paint);
    let arc = |u: f64| eave + 0.36 * (1.0 - u * u);
    for (y, o) in [(c0, -1.0), (c0 + 0.02, 1.0), (c1 - 0.02, -1.0), (c1, 1.0)] {
        let mut v = vec![d(-tw, y, eave), d(tw, y, eave)];
        v.extend(grid(0.9, -0.9, 0.2).into_iter().map(|u: f64| d(u * tw, y, arc(u))));
        s.lid(&v, d(0.0, o, 0.0), paint);
    }
    let over = |y: f64| -> Vec<DVec3> {
        let mut v: Vec<DVec3> = grid(-1.0, 1.0, 0.125).into_iter().map(|u: f64| d(u * (tw + 0.07), y, arc(u) + 0.03)).collect();
        v.extend(grid(1.0, -1.0, 0.125).into_iter().map(|u: f64| d(u * (tw + 0.05), y, arc(u))));
        v
    };
    s.solid(&[over(c0 - 0.14), over(c1 + 0.14)], black);
    s.bx(d(0.0, (c0 + c1) * 0.5, eave + 0.41), d(0.8, 0.7, 0.05), 0.01, black);
    // on the foot plate: the back of the boiler with its fire door, gauges and levers
    s.disc(d(0.0, c0 + 0.03, zc), DVec3::Y, 0.60, 28, plain([0.09, 0.088, 0.085], 0.5));
    s.bx(d(0.0, c0 + 0.05, zc - 0.36), d(0.44, 0.05, 0.34), 0.02, iron());
    for (x, z, q) in [(-0.22, 0.34, 0.075), (0.02, 0.40, 0.085), (0.25, 0.30, 0.06)] {
        let c = d(x, c0 + 0.04, zc + z);
        s.drum(c, c + DVec3::Y * 0.05, &[(q, 0.0), (q, 1.0)], 14, brass());
        s.disc(c + DVec3::Y * 0.052, DVec3::Y, q * 0.86, 14, plain([0.85, 0.84, 0.80], 0.4));
    }
    s.rod(&[d(-0.05, c0 + 0.12, zc + 0.10), d(0.36, c0 + 0.14, zc + 0.18)], 0.018, 6, steel);
    s.rod(&[d(-0.78, c0 + 0.35, deck), d(-0.78, c0 + 0.48, deck + 1.05)], 0.020, 6, steel);
    s.bx(d(0.0, (c0 + c1) * 0.5, deck + 0.02), d(tw * 2.0 - 0.06, clen - 0.05, 0.03), 0.0, wood([0.40, 0.31, 0.22]));
    // bunker: three sides, coal heaped in it
    let (b0, b1, bz) = (c1, hl - 0.06, deck + 1.18);
    s.both(|s| {
        s.bx(d(tw - 0.012, (b0 + b1) * 0.5, (deck + bz) * 0.5), d(0.024, b1 - b0, bz - deck), 0.0, paint);
        frame_line(s, tw + 0.0015, [b0 + 0.10, b1 - 0.10], [deck + 0.12, bz - 0.10], line);
        s.rod(&[d(tw - 0.012, b0, bz), d(tw - 0.012, b1, bz)], 0.022, 6, paint);
    });
    s.bx(d(0.0, b1 - 0.012, (deck + bz) * 0.5), d(tw * 2.0, 0.024, bz - deck), 0.0, paint);
    s.rod(&[d(-tw, b1 - 0.012, bz), d(tw, b1 - 0.012, bz)], 0.022, 6, paint);
    s.studs(d(-tw + 0.06, b1, deck + 0.06), d(tw - 0.06, b1, deck + 0.06), 18, DVec3::Y, 0.010, paint);
    coal(s, [-tw + 0.03, tw - 0.03], [b0 + 0.01, b1 - 0.03], bz - 0.08, 0.30);
    // the ground's side of the ash pan
    s.bx(d(0.0, back - 0.7, 0.55), d(0.9, 1.1, 0.34), 0.0, iron());
}

/// A thin painted frame on a side sheet.
fn frame_line(s: &mut Shop, x: f64, y: [f64; 2], z: [f64; 2], m: Mat) {
    let t = 0.012;
    for q in z {
        s.lid(&[d(x, y[0], q), d(x, y[1] + t, q), d(x, y[1] + t, q + t), d(x, y[0], q + t)], DVec3::X, m);
    }
    for q in y {
        s.lid(&[d(x, q, z[0] + t), d(x, q + t, z[0] + t), d(x, q + t, z[1]), d(x, q, z[1])], DVec3::X, m);
    }
}

/// A heap of coal filling a box: every lump its own way.
fn coal(s: &mut Shop, x: [f64; 2], y: [f64; 2], z: f64, high: f64) {
    let (us, vs) = (grid(x[0], x[1], 0.13), grid(y[0], y[1], 0.13));
    let m = plain([0.10, 0.10, 0.105], 0.42);
    let bump: Vec<f64> = (0..us.len() * vs.len()).map(|_| s.rnd()).collect();
    let at = |i: usize, j: usize| {
        let (u, v) = (us[i], vs[j]);
        let edge = ((u - x[0]).min(x[1] - u).min(v - y[0]).min(y[1] - v) / 0.35).min(1.0);
        d(u, v, z + high * edge.powf(0.7) + 0.09 * bump[j * us.len() + i])
    };
    for j in 0..vs.len() - 1 {
        for i in 0..us.len() - 1 {
            let q = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            let k = 0.75 + 0.5 * bump[(j * 7 + i * 3) % bump.len()];
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                s.lid(&t, (t[1] - t[0]).cross(t[2] - t[0]).normalize(), shade(m, k));
            }
        }
    }
}

/// The seven strokes of a figure: top, upper left and right, middle, lower left and right, foot.
const FIGURES: [u8; 10] = [0b1110111, 0b0010010, 0b1011101, 0b1011011, 0b0111010, 0b1101011, 0b1101111, 0b1010010, 0b1111111, 0b1111011];

/// The engine's number in brass on a dark oval plate, on a side facing +x or -x (`o`).
fn plate_number(s: &mut Shop, c: DVec3, o: f64, number: usize) {
    let edge = |k: f64| -> Vec<(f64, f64)> { (0..24).map(|i| TAU * i as f64 / 24.0).map(|a| (c.y + 0.30 * k * a.cos(), c.z + 0.15 * k * a.sin())).collect() };
    let x = |a: f64, b: f64| (c.x + (o * a).min(o * b), c.x + (o * a).max(o * b));
    let (a, b) = x(0.0, 0.012);
    s.across(&edge(1.0), a, b, brass());
    let (a, b) = x(0.0, 0.015);
    s.across(&edge(0.93), a, b, enamel([0.10, 0.025, 0.02]));
    figures(s, c + DVec3::X * o * 0.017, DVec3::Y * o, number, 0.14, brass());
}

/// A number of two figures standing out of a wall facing `u` x up, `h` high.
pub(super) fn figures(s: &mut Shop, c: DVec3, u: DVec3, number: usize, h: f64, m: Mat) {
    let w = h * 0.5;
    let t = h * 0.15;
    let n = u.cross(DVec3::Z);
    for (k, f) in [(-0.62, number / 10 % 10), (0.62, number % 10)] {
        let o = c + u * k * (w + t);
        let on = |b: u32| FIGURES[f] >> (6 - b) & 1 == 1;
        for (b, x, z, tall) in [(0, 0.0, 0.5, false), (1, -0.5, 0.25, true), (2, 0.5, 0.25, true), (3, 0.0, 0.0, false), (4, -0.5, -0.25, true), (5, 0.5, -0.25, true), (6, 0.0, -0.5, false)] {
            if on(b) {
                let size = if tall { d(t, 0.006, (h - t) * 0.5 - t) } else { d(w + t, 0.006, t) };
                s.block(o + u * x * w + DVec3::Z * z * (h - t), [u, n, DVec3::Z], size, 0.0, m);
            }
        }
    }
}

/// A shunting diesel on two bogies: a long hood over the engine, the cab, a short hood behind.
pub(super) fn diesel(s: &mut Shop, w: f64, h: f64, l: f64, col: [f32; 3], second: [f32; 3], number: usize) {
    let reach = 0.55;
    let hl = l * 0.5 - reach;
    let hw = w * 0.5 - 0.06;
    let paint = enamel(col);
    let band = enamel(second);
    let grey = dyed(PLASTIC, [0.22, 0.225, 0.23]);
    let black = dyed(PLASTIC, [0.07, 0.07, 0.072]);
    let yellow = enamel([0.86, 0.62, 0.05]);
    let warn = [yellow, black];
    let deck = 1.42;
    for o in [-1.0, 1.0] {
        bogie(s, o * (hl - 2.35), 1.05);
        headstock(s, o * hl, o, 1.06, reach, w - 0.16, yellow);
        s.bx(d(0.0, o * (hl - 0.06), deck - 0.11), d(hw * 2.0 - 0.02, 0.06, 0.22), 0.0, grey);
        // a plough under the beam
        s.across(&[(o * (hl - 0.10), 0.92), (o * (hl + 0.02), 0.90), (o * (hl + 0.16), 0.30), (o * (hl + 0.13), 0.24), (o * (hl - 0.10), 0.62)], -1.18, 1.18, black);
    }
    // the main frame: deep sills, tank and boxes between the bogies
    s.both(|s| {
        s.bx(d(hw - 0.03, 0.0, deck - 0.20), d(0.05, hl * 2.0 - 0.9, 0.36), 0.0, grey);
        s.bx(d(hw - 0.05, 0.0, deck - 0.03), d(0.10, hl * 2.0 - 0.02, 0.05), 0.0, grey);
        for i in 0..4 {
            let y = -1.05 + 0.70 * i as f64;
            s.bx(d(hw - 0.13, y, 0.80), d(0.05, 0.62, 0.50), 0.012, shade(grey, 0.9));
            s.bx(d(hw - 0.10, y, 0.96), d(0.02, 0.10, 0.03), 0.0, zinc());
        }
        // steps cut into the corners
        for o in [-1.0, 1.0] {
            steps(s, hw - 0.12, o * (hl - 0.32), deck - 0.03, 0.42, 3, black);
        }
    });
    s.bx(d(0.0, 0.0, 0.80), d(hw * 2.0 - 0.36, 2.9, 0.80), 0.10, grey);
    s.bx(d(0.0, 0.0, deck - 0.12), d(1.6, hl * 2.0 - 0.1, 0.22), 0.0, grey);
    s.bx(d(0.0, 0.0, deck), d(hw * 2.0, hl * 2.0, 0.03), 0.0, shade(grey, 1.2));
    s.both(|s| {
        let y = [-1.3, -0.5];
        s.drum(d(0.70, y[0], 0.52), d(0.70, y[1], 0.52), &[(0.12, 0.0), (0.16, 0.08), (0.16, 0.92), (0.12, 1.0)], 14, black);
    });
    // where everything stands
    let (n0, n1) = (-hl + 0.72, hl * 0.22);
    let (c0, c1) = (n1, n1 + 2.15);
    let (r0, r1) = (c1, hl - 0.72);
    let hood = 0.88;
    let (long, short) = (h - 0.98, h - 1.30);
    for (y0, y1, top, o) in [(n0, n1, long, -1.0), (r0, r1, short, 1.0)] {
        hood_body(s, [y0, y1], hood, deck, top, o, paint, band, number);
    }
    // on the long hood: the radiator's fan, the exhaust, lifting eyes
    let up = DVec3::Z;
    for y in [n0 + 0.95, n0 + 2.05] {
        let c = d(0.0, y, long);
        s.turn(c, up, 30, &[(0.50, -0.02), (0.50, 0.07), (0.46, 0.07), (0.45, 0.0)], black, (0.7, 0.7));
        s.disc(c + up * 0.004, up, 0.45, 30, GAP);
        for i in 0..7 {
            let a = TAU * i as f64 / 7.0;
            let v = d(a.cos(), a.sin(), 0.0);
            s.block(c + v * 0.25 + up * 0.022, [v, up.cross(v), up], d(0.38, 0.12, 0.008), 0.0, zinc());
        }
        for i in -5i32..=5 {
            let x = i as f64 * 0.08;
            let e = (0.46f64 * 0.46 - x * x).max(0.0).sqrt();
            s.rod(&[c + d(x, -e, 0.068), c + d(x, e, 0.068)], 0.005, 4, black);
        }
    }
    let ex = d(0.0, n1 - 0.75, long);
    s.along(&[(-0.24, long - 0.01), (0.24, long - 0.01), (0.20, long + 0.22), (-0.20, long + 0.22)], ex.y - 0.16, ex.y + 0.16, plain([0.12, 0.105, 0.095], 0.8));
    s.bx(ex + up * 0.218, d(0.32, 0.24, 0.01), 0.0, GAP);
    // the cab: glass all round above the hoods
    let cw = hw - 0.04;
    let eave = h - 0.34;
    let ch = eave - deck;
    let cl = c1 - c0;
    for x in [-1.0, 1.0] {
        let sill = 1.12;
        wall(s, d(x * cw, c0, deck), DVec3::Y, DVec3::X * x, cl, ch, 0.04, &[([0.14, 0.98], [sill, ch - 0.18], true), ([1.10, cl - 0.14], [sill, ch - 0.18], true)], paint);
        // the colour band runs on round the cab
        s.bx(d(x * (cw + 0.002), (c0 + c1) * 0.5, deck + 0.74), d(0.008, cl - 0.004, 0.26), 0.0, band);
    }
    let end = |low: f64| {
        let t = low - deck + 0.10;
        [([0.12, 0.62], [1.12, ch - 0.18], true), ([0.74, cw * 2.0 - 0.74], [t.max(1.12), ch - 0.18], true), ([cw * 2.0 - 0.62, cw * 2.0 - 0.12], [1.12, ch - 0.18], true)]
    };
    wall(s, d(-cw, c0, deck), DVec3::X, -DVec3::Y, cw * 2.0, ch, 0.04, &end(long), paint);
    wall(s, d(-cw, c1, deck), DVec3::X, DVec3::Y, cw * 2.0, ch, 0.04, &end(short), paint);
    // doors at two corners, wipers
    for (x, y, o) in [(-1.0, c0, -1.0), (1.0, c1, 1.0)] {
        s.bx(d(x * (cw - 0.30), y + o * 0.006, deck + 0.56), d(0.50, 0.02, 1.02), 0.012, shade(paint, 0.94));
        s.bx(d(x * (cw - 0.48), y + o * 0.03, deck + 0.95), d(0.10, 0.03, 0.03), 0.0, zinc());
        s.rod(&[d(x * (cw - 0.62), y + o * 0.07, deck + 0.35), d(x * (cw - 0.62), y + o * 0.07, deck + 1.75)], 0.015, 6, yellow);
    }
    for (y, o, low) in [(c0, -1.0, long), (c1, 1.0, short)] {
        for x in [-0.36, 0.36] {
            let z = low.max(deck + 1.12) + 0.10;
            s.rod(&[d(x, y + o * 0.03, eave - 0.14), d(x + 0.12, y + o * 0.035, z + 0.10)], 0.007, 4, black);
        }
    }
    // roof: bent at its edges, with its horn, beacon and aerial
    let over = |y: f64, k: f64| -> Vec<DVec3> {
        let (a, t) = (cw + 0.05 - k, h - 0.05 - k * 0.6);
        vec![d(-a, y, eave), d(-a, y, eave + 0.08), d(-a + 0.16, y, t - 0.05), d(-a + 0.45, y, t), d(a - 0.45, y, t), d(a - 0.16, y, t - 0.05), d(a, y, eave + 0.08), d(a, y, eave)]
    };
    s.solid(&[over(c0 - 0.16, 0.05), over(c0 - 0.10, 0.0), over(c1 + 0.10, 0.0), over(c1 + 0.16, 0.05)], grey);
    let b = d(-0.55, (c0 + c1) * 0.5, h - 0.06);
    s.drum(b, b + up * 0.13, &[(0.07, 0.0), (0.07, 0.75), (0.045, 1.0)], 12, lens(AMBER));
    for (x, o) in [(0.46, -1.0), (0.58, 1.0)] {
        let c = d(x, (c0 + c1) * 0.5, h - 0.01);
        s.turn(c, d(0.0, o, 0.0), 12, &[(0.012, -0.10), (0.015, 0.12), (0.03, 0.22), (0.055, 0.27)], zinc(), (1.0, 0.0));
    }
    // inside: the desk, two seats, the floor
    s.bx(d(0.0, (c0 + c1) * 0.5, deck + 0.03), d(cw * 2.0 - 0.1, cl - 0.1, 0.03), 0.0, black);
    s.bx(d(0.35, c0 + 0.45, deck + 0.55), d(1.2, 0.5, 1.0), 0.04, DASH);
    s.bx(d(-0.35, c1 - 0.45, deck + 0.55), d(1.2, 0.5, 1.0), 0.04, DASH);
    for (x, y, o) in [(0.75, c0 + 1.05, 1.0), (-0.75, c1 - 1.05, -1.0)] {
        s.drum(d(x, y, deck), d(x, y, deck + 0.5), &[(0.05, 0.0), (0.05, 1.0)], 8, black);
        s.bx(d(x, y, deck + 0.56), d(0.48, 0.46, 0.12), 0.04, FABRIC);
        s.bx(d(x, y + o * 0.24, deck + 0.95), d(0.46, 0.10, 0.70), 0.04, FABRIC);
    }
    s.bx(d(0.0, (c0 + c1) * 0.5, eave - 0.02), d(cw * 2.0 - 0.1, cl - 0.1, 0.02), 0.0, LINER);
    // railings along the walkways and across the ends
    let rail = [deck + 0.55, deck + 1.02];
    s.both(|s| {
        for (y0, y1) in [(-hl + 0.62, c0 - 0.10), (c1 + 0.10, hl - 0.62)] {
            let n = ((y1 - y0) / 1.25).round().max(1.0) as usize;
            for i in 0..=n {
                let y = mix(y0, y1, i as f64 / n as f64);
                s.rod(&[d(hw - 0.05, y, deck), d(hw - 0.05, y, rail[1])], 0.017, 6, yellow);
            }
            for z in rail {
                s.rod(&[d(hw - 0.05, y0, z), d(hw - 0.05, y1, z)], 0.017, 6, yellow);
            }
        }
        for o in [-1.0, 1.0] {
            let y = o * (hl - 0.06);
            s.rod(&[d(0.45, y, deck), d(0.45, y, rail[1]), d(hw - 0.05, y, rail[1]), d(hw - 0.05, y, deck)], 0.017, 6, yellow);
            s.rod(&[d(0.45, y, rail[0]), d(hw - 0.05, y, rail[0])], 0.017, 6, yellow);
            // lamps: a white and a red one over each buffer
            let c = d(0.98, o * (hl + 0.005), deck - 0.06);
            s.bx(c + d(0.0, 0.0, 0.24), d(0.42, 0.14, 0.22), 0.02, black);
            s.lamp(c + d(-0.09, o * 0.085, 0.24), d(0.0, o, 0.0), 0.075, black);
            let c = c + d(0.11, o * 0.07, 0.24);
            s.drum(c, c + d(0.0, o * 0.022, 0.0), &[(0.06, 0.0), (0.055, 1.0)], 14, lens(RED));
        }
    });
    // warning stripes on the hoods' ends
    for (y, o, top) in [(n0, -1.0, long), (r1, 1.0, short)] {
        let n = 9;
        let (a, z0, z1) = (hood - 0.16, deck + 0.08, deck + 0.42);
        let step = a * 2.0 / n as f64;
        for i in 0..n {
            let x = -a + step * i as f64;
            let k = (step * 0.9).min(a - x);
            let e = y + o * 0.006;
            s.lid(&[d(x, e, z0), d(x + step, e, z0), d((x + step + k).min(a), e, z1), d((x + k).min(a), e, z1)], d(0.0, o, 0.0), warn[i % 2]);
        }
        s.lid(&[d(-a, y + o * 0.004, z0), d(a, y + o * 0.004, z0), d(a, y + o * 0.004, z1), d(-a, y + o * 0.004, z1)], d(0.0, o, 0.0), black);
        // the head lamp up on the nose
        s.bx(d(0.0, y + o * 0.02, top - 0.24), d(0.44, 0.08, 0.22), 0.02, black);
        for x in [-0.10, 0.10] {
            s.lamp(d(x, y + o * 0.075, top - 0.24), d(0.0, o, 0.0), 0.075, black);
        }
        figures(s, d(0.0, y + o * 0.008, (deck + top) * 0.5 + 0.12), d(-o, 0.0, 0.0), number, 0.24, enamel([0.88, 0.88, 0.85]));
    }
}

/// One hood: rounded along its upper edges, with doors, louvres and the colour band. `o`: which way its free end looks.
#[allow(clippy::too_many_arguments)]
fn hood_body(s: &mut Shop, y: [f64; 2], hw: f64, z0: f64, top: f64, o: f64, paint: Mat, band: Mat, number: usize) {
    let r = 0.16;
    let ring = |y: f64, k: f64| -> Vec<DVec3> {
        let (a, t) = (hw - k, top - k);
        let mut v = vec![d(-a, y, z0)];
        for (sx, from) in [(-1.0, PI), (1.0, PI * 0.5)] {
            for i in 0..=5 {
                let q = from - PI * 0.5 * i as f64 / 5.0;
                v.push(d(sx * (a - r) + r * q.cos(), y, t - r + r * q.sin()));
            }
        }
        v.push(d(a, y, z0));
        v
    };
    let (free, hid) = if o < 0.0 { (y[0], y[1]) } else { (y[1], y[0]) };
    let rows: Vec<Vec<DVec3>> = [(0.0, 0.07), (0.02, 0.03), (0.07, 0.0)].iter().map(|(a, k)| ring(free - o * a, *k)).chain([ring(hid, 0.0)]).collect();
    s.solid(&rows, paint);
    let len = y[1] - y[0];
    let doors = ((len - 0.3) / 0.72).round().max(1.0) as usize;
    let p = (len - 0.24) / doors as f64;
    let (a, b) = (z0 + 0.10, top - r - 0.05);
    s.both(|s| {
        s.bx(d(hw + 0.001, (y[0] + y[1]) * 0.5 - o * 0.04, z0 + 0.74), d(0.004, len - 0.09, 0.26), 0.0, band);
        for i in 0..doors {
            let c = y[0] + 0.12 + p * (i as f64 + 0.5);
            // a pressed door a little proud of the frame: band and paint go over it
            for (q0, q1, m) in [(a, z0 + 0.61, paint), (z0 + 0.61, z0 + 0.87, band), (z0 + 0.87, b, paint)] {
                s.bx(d(hw + 0.008, c, (q0 + q1) * 0.5), d(0.022, p - 0.022, q1 - q0), 0.0, m);
            }
            s.bx(d(hw + 0.024, c + p * 0.38, (a + b) * 0.5 - 0.06), d(0.020, 0.03, 0.14), 0.0, zinc());
            for z in [a + 0.10, b - 0.10] {
                s.rod(&[d(hw + 0.022, c - p * 0.47, z - 0.05), d(hw + 0.022, c - p * 0.47, z + 0.05)], 0.011, 5, shade(paint, 0.8));
            }
            // louvres: some doors breathe through their upper half
            if (i + number) % 3 != 1 {
                let (z, tall) = ((z0 + 0.95 + b) * 0.5, b - z0 - 1.08);
                if tall > 0.15 {
                    s.bx(d(hw + 0.0195, c, z), d(0.004, p * 0.72, tall), 0.0, GAP);
                    let n = (tall / 0.055) as usize;
                    for k in 0..n {
                        s.block(d(hw + 0.030, c, z - tall * 0.5 + tall * (k as f64 + 0.5) / n as f64), [DVec3::Y, d(0.75, 0.0, -0.66).normalize(), d(0.66, 0.0, 0.75).normalize()], d(p * 0.72, 0.045, 0.004), 0.0, shade(paint, 0.92));
                    }
                }
            }
        }
        // lifting eyes on the roof's edge
        for q in [y[0] + 0.35, y[1] - 0.35] {
            s.bx(d(hw - 0.12, q, top - 0.02), d(0.03, 0.12, 0.10), 0.0, shade(paint, 0.85));
        }
    });
}
