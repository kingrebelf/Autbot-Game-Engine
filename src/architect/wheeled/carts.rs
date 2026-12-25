//! What a horse or an ox pulls: four-wheeled wagons with shafts, and the two-wheeled carts of earlier times.

use super::shop::*;
use crate::vehicle::procedural::coach::{mix, smooth};
use crate::vehicle::procedural::sheet::grid;
use glam::DVec3;

/// Ash and elm left in the weather, tarred or painted: (bed, wheels and gear).
pub(super) fn woods(s: &mut Shop, painted: bool) -> (Mat, Mat) {
    let bare = [[0.47, 0.41, 0.34], [0.44, 0.36, 0.27], [0.52, 0.45, 0.36]][s.pick(3)];
    if !painted {
        return (wood(bare), wood(bare.map(|c| c * 0.88)));
    }
    let gear = [[0.36, 0.16, 0.12], [0.44, 0.33, 0.18], [0.33, 0.17, 0.13]][s.pick(3)];
    let bed = [[0.20, 0.27, 0.32], [0.25, 0.31, 0.24], bare, [0.40, 0.31, 0.20]][s.pick(4)];
    (wood(bed), wood(gear))
}

/// Boards side by side along y between `x0` and `x1` at height `z`, with gaps and a little warp.
pub(super) fn floor(s: &mut Shop, x0: f64, x1: f64, y0: f64, y1: f64, z: f64, n: usize, m: Mat) {
    let w = (x1 - x0) / n as f64;
    for i in 0..n {
        let x = x0 + w * (i as f64 + 0.5);
        let e = [s.rnd() * 0.012, s.rnd() * 0.012, s.rnd() * 0.004];
        s.bx(d(x, (y0 + y1) * 0.5 + e[0] - e[1], z + e[2]), d(w - 0.006, y1 - y0 - 0.01, 0.03), 0.004, shade(m, 0.9 + 0.2 * e[0] / 0.012));
    }
}

pub(super) fn shade(m: Mat, k: f64) -> Mat {
    Mat { col: [m.col[0] * k as f32, m.col[1] * k as f32, m.col[2] * k as f32, m.col[3]], ..m }
}

/// A sack of grain, sewn shut, leaning a little.
fn sack(s: &mut Shop, c: DVec3, lying: bool) {
    let m = plain([[0.62, 0.53, 0.38], [0.56, 0.49, 0.37], [0.66, 0.58, 0.44]][s.pick(3)], 0.95);
    let t = s.rnd() * 6.3;
    let (a, b) = (s.rnd() * 0.05, s.rnd() * 0.04);
    let h = if lying { d(0.21 + b, 0.33 + a, 0.13) } else { d(0.19 + b, 0.17, 0.32 + a) };
    let turn = glam::DMat3::from_rotation_z(if lying { (t - 3.1) * 0.1 } else { t }) * glam::DMat3::from_rotation_x(if lying { 0.0 } else { 0.12 });
    s.p.lump(c + DVec3::Z * (h.z - 0.01), h, turn, 0.5, if lying { 3 } else { 4 }, m, |q| {
        // (bellied below, drawn flat to its seam at the end, creased where it is folded)
        let e = if lying { q.y / h.y } else { q.z / h.z };
        let flat = 1.0 - 0.72 * smooth(0.35, 1.0, e) - if lying { 0.72 * smooth(0.35, 1.0, -e) } else { 0.0 };
        let k = 1.0 + if lying { 0.04 } else { 0.09 * (1.0 - e) * 0.5 } + 0.05 * (q.x * 27.0 + t).sin() * (q.z * 15.0 + t).cos();
        let sag = 0.018 * (q.x * 21.0 + t).sin() * smooth(0.2, 1.0, e.abs());
        if lying { DVec3::new(q.x * k, q.y + sag, q.z * flat * k) } else { DVec3::new(q.x * k, q.y * flat * k, q.z + sag) }
    });
}

/// A coopered barrel standing on its end.
pub(super) fn barrel(s: &mut Shop, c: DVec3, r: f64, h: f64) {
    let m = wood([[0.45, 0.32, 0.2], [0.40, 0.29, 0.19]][s.pick(2)]);
    let line: Vec<(f64, f64)> = [0.0, 0.2, 0.5, 0.8, 1.0].into_iter().map(|t| (r * (0.84 + 0.16 * (1.0 - (2.0 * t - 1.0f64).powi(2))), t * h)).collect();
    s.turn(c, DVec3::Z, 14, &line, m, (1.0, 0.0));
    s.turn(c, DVec3::Z, 14, &[(r * 0.84, h), (r * 0.78, h)], m, (0.0, 1.0));
    s.turn(c, DVec3::Z, 14, &[(r * 0.78, h), (r * 0.78, h - 0.03)], shade(m, 0.7), (-1.0, 0.0));
    s.disc(c + DVec3::Z * (h - 0.03), DVec3::Z, r * 0.78, 14, m);
    for t in [0.07, 0.28, 0.72, 0.93] {
        let q = r * (0.84 + 0.16 * (1.0 - (2.0 * t - 1.0f64).powi(2)));
        s.turn(c + DVec3::Z * t * h, DVec3::Z, 14, &[(q - 0.001, -0.024), (q + 0.006, 0.0), (q - 0.001, 0.024)], plain([0.24, 0.2, 0.17], 0.6), (1.0, 0.0));
    }
}

/// A slatted crate.
pub(super) fn crate_(s: &mut Shop, c: DVec3, size: DVec3) {
    let m = wood([[0.62, 0.51, 0.35], [0.55, 0.45, 0.32]][s.pick(2)]);
    let h = size * 0.5;
    let c = c + DVec3::Z * h.z;
    let n = (size.z / 0.17).round().max(2.0) as usize;
    let w = size.z / n as f64;
    s.bx(c, size - d(0.05, 0.05, 0.03), 0.0, shade(m, 0.35));
    for i in 0..n {
        let z = c.z - h.z + w * (i as f64 + 0.5);
        for k in [-1.0, 1.0] {
            s.bx(d(c.x + k * (h.x - 0.01), c.y, z), d(0.02, size.y, w - 0.012), 0.0, m);
            s.bx(d(c.x, c.y + k * (h.y - 0.01), z), d(size.x, 0.02, w - 0.012), 0.0, m);
        }
    }
    let n = (size.x / 0.17).round().max(2.0) as usize;
    for i in 0..n {
        let w = size.x / n as f64;
        s.bx(d(c.x - h.x + w * (i as f64 + 0.5), c.y, c.z + h.z - 0.008), d(w - 0.01, size.y, 0.02), 0.0, m);
    }
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        s.bx(d(c.x + x * (h.x + 0.008), c.y + y * (h.y - 0.05), c.z), d(0.018, 0.09, size.z), 0.003, m);
    }
}

/// A pair of shafts from the front axle, bent out round the horse, with the draught chains.
pub(super) fn shafts(s: &mut Shop, y0: f64, y1: f64, z: f64, m: Mat) {
    s.both(|s| {
        let line: Vec<DVec3> = [(0.0, 0.40, 0.0), (0.25, 0.39, 0.05), (0.55, 0.33, 0.16), (0.8, 0.315, 0.22), (1.0, 0.36, 0.20)].into_iter().map(|(t, x, h)| d(x, mix(y0, y1, t), z + h)).collect();
        let n = line.len();
        let rows: Vec<Vec<DVec3>> = line
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let k = mix(1.0, 0.62, i as f64 / (n - 1) as f64);
                (0..7).map(|j| std::f64::consts::TAU * j as f64 / 7.0).map(|a| *p + d(a.cos() * 0.03 * k, 0.0, a.sin() * 0.042 * k)).collect()
            })
            .collect();
        s.solid(&rows, m);
        let ir = iron();
        s.drum(line[4] + d(0.0, 0.03, 0.0), line[4] - d(0.0, 0.03, 0.0), &[(0.024, 0.0), (0.03, 0.4), (0.022, 1.0)], 8, ir);
        // staple for the back chain, hook for the breeching
        for i in [2, 3] {
            s.rod(&[line[i] + d(0.0, -0.05, 0.03), line[i] + d(0.0, -0.05, 0.075), line[i] + d(0.0, 0.05, 0.075), line[i] + d(0.0, 0.05, 0.03)], 0.007, 5, ir);
        }
        s.strap(&[line[0] + d(0.034, 0.02, 0.0), line[1].lerp(line[0], 0.3) + d(0.034, 0.0, 0.0)], DVec3::Z, 0.05, 0.008, ir);
    });
    s.beam(d(-0.39, y0 - 0.16, z + 0.02), d(0.39, y0 - 0.16, z + 0.02), DVec3::Z, 0.07, 0.06, 0.012, m);
}

/// A four-wheeled wagon filling w, l: the bed at the back, shafts in front.
pub(super) fn wagon(s: &mut Shop, w: f64, h: f64, l: f64, kind: u64) {
    let (bed, gear) = woods(s, kind != 2);
    let ir = iron();
    let hl = l * 0.5;
    let (rr, rf) = (0.66 * (h / 2.0).clamp(0.8, 1.1), 0.47);
    let (y0, y1) = (-hl + l * 0.35, hl - 0.08);
    let track = w * 0.5 - 0.10;
    let (af, ar) = (y0 + 0.52, y1 - 0.72);
    let z = rf * 2.0 + 0.10;
    let bw = track - 0.17;
    for (y, r, n) in [(af, rf, 10), (ar, rr, 12)] {
        s.both(|s| s.cart_wheel(d(track, y, r), DVec3::X, r, n, 0.062, gear));
        // axle bed with its iron arms
        s.bx(d(0.0, y, r), d(track * 2.0 - 0.36, 0.11, 0.13), 0.012, gear);
        s.rod(&[d(-track + 0.12, y, r), d(track - 0.12, y, r)], 0.026, 8, ir);
        let top = z - 0.13;
        // springs, or bolsters where the wagon has none
        if kind != 2 {
            s.both(|s| {
                let rise = 0.075;
                s.leaf_spring(d(bw - 0.10, y, (r + 0.10).min(top - rise - 0.05)), 0.40, rise, 0.055, 3);
                s.strap(&[d(bw - 0.10, y - 0.05, r - 0.075), d(bw - 0.10, y + 0.05, r - 0.075)], DVec3::X, 0.075, 0.012, ir);
                if top - r > 0.2 {
                    s.bx(d(bw - 0.10, y, (r + top) * 0.5 - 0.06), d(0.07, 0.09, top - r - 0.05), 0.008, gear);
                }
            });
        }
        s.bx(d(0.0, y, top), d(bw * 2.0 - 0.02, 0.10, 0.09), 0.012, gear);
        if y == af {
            // the turning gear: iron ring on iron ring, the king pin
            s.turn(d(0.0, y, top - 0.075), DVec3::Z, 18, &[(0.32, 0.0), (0.32, 0.034)], ir, (1.0, 0.0));
            s.turn(d(0.0, y, top - 0.075), DVec3::Z, 18, &[(0.27, 0.0), (0.32, 0.0)], ir, (0.0, -1.0));
            s.bx(d(0.0, y, (r + top) * 0.5 - 0.02), d(0.42, 0.10, (top - r - 0.1).max(0.05)), 0.01, gear);
            s.rod(&[d(0.0, y, r - 0.10), d(0.0, y, top)], 0.018, 6, ir);
        }
    }
    s.beam(d(0.0, af, rf + 0.10), d(0.0, ar, rr + 0.02), DVec3::Z, 0.08, 0.09, 0.012, gear);
    // the frame: two sills, cross bearers, boards
    for x in [-1.0, 1.0] {
        s.beam(d(x * (bw - 0.10), y0, z - 0.045), d(x * (bw - 0.10), y1, z - 0.045), DVec3::Z, 0.075, 0.10, 0.01, gear);
    }
    let n = 6;
    for i in 0..n {
        let y = mix(y0 + 0.05, y1 - 0.05, i as f64 / (n - 1) as f64);
        s.bx(d(0.0, y, z - 0.03), d(bw * 2.0 + 0.10, 0.055, 0.06), 0.006, gear);
    }
    floor(s, -bw, bw, y0, y1, z + 0.016, 7, shade(bed, 0.85));
    let side = match kind {
        0 => 0.42,
        1 => 0.50,
        _ => 0.0,
    };
    let top = z + 0.03;
    if side > 0.0 {
        s.both(|s| {
            // two boards on each side, held by stanchions strapped to the bearers; a rail along the top
            let k = 2;
            let q = side / k as f64;
            let lean = 0.10;
            for i in 0..k {
                let zz = top + q * (i as f64 + 0.5);
                let x = bw + lean * (zz - top);
                s.block(d(x, (y0 + y1) * 0.5, zz), [DVec3::Y, d(lean, 0.0, 1.0).normalize(), d(1.0, 0.0, -lean).normalize()], d(y1 - y0, q - 0.008, 0.026), 0.004, shade(bed, 0.95 + 0.1 * i as f64));
            }
            for i in 0..n {
                let y = mix(y0 + 0.05, y1 - 0.05, i as f64 / (n - 1) as f64);
                let (a, b) = (d(bw + 0.032, y, top - 0.06), d(bw + 0.032 + lean * side, y, top + side));
                s.beam(a, b, DVec3::X, 0.05, 0.034, 0.006, gear);
                for t in [0.25, 0.7] {
                    s.stud(a.lerp(b, t) + d(0.018, 0.0, 0.0), DVec3::X, 0.011, ir);
                }
                // the iron stay outside it, from the bearer's end
                if i % 2 == 0 {
                    s.rod(&[d(bw + 0.05, y, top - 0.09), d(bw + 0.155, y, top - 0.02), d(bw + 0.052 + lean * side * 0.6, y, top + side * 0.62)], 0.009, 5, ir);
                }
            }
            let x = bw + 0.02 + lean * side;
            s.beam(d(x, y0 - 0.02, top + side + 0.02), d(x, y1 + 0.02, top + side + 0.02), DVec3::Z, 0.07, 0.035, 0.008, gear);
            for y in [y0 + 0.012, y1 - 0.012] {
                // corner irons
                s.strap(&[d(bw + 0.026, y - 0.02, top + 0.02), d(bw + 0.026 + lean * side, y - 0.02, top + side)], DVec3::Y, 0.05, 0.008, ir);
            }
        });
        for (y, o) in [(y0, -1.0), (y1, 1.0)] {
            for i in 0..2 {
                let q = side / 2.0;
                s.bx(d(0.0, y, top + q * (i as f64 + 0.5)), d(bw * 2.0 + 0.04, 0.026, q - 0.008), 0.004, bed);
            }
            for x in [-0.55, 0.0, 0.55] {
                s.strap(&[d(x * bw, y + o * 0.018, top - 0.03), d(x * bw, y + o * 0.018, top + side - 0.03)], DVec3::X, 0.045, 0.008, ir);
                s.studs(d(x * bw, y + o * 0.022, top + 0.08), d(x * bw, y + o * 0.022, top + side - 0.08), 3, d(0.0, o, 0.0), 0.009, ir);
            }
        }
    } else {
        // a dray: a low rail of iron along the edges, posts at the corners
        s.both(|s| {
            s.strap(&[d(bw + 0.012, y0, top - 0.03), d(bw + 0.012, y1, top - 0.03)], DVec3::Z, 0.06, 0.010, ir);
            s.studs(d(bw + 0.016, y0 + 0.1, top - 0.03), d(bw + 0.016, y1 - 0.1, top - 0.03), 9, DVec3::X, 0.010, ir);
            for y in [y0 + 0.06, (y0 + y1) * 0.5, y1 - 0.06] {
                s.beam(d(bw - 0.03, y, top - 0.02), d(bw - 0.01, y, top + 0.40), DVec3::X, 0.055, 0.045, 0.008, gear);
            }
        });
        s.both(|s| {
            for zz in [0.2, 0.36] {
                s.beam(d(bw - 0.02, y0 + 0.06, top + zz), d(bw - 0.02, y1 - 0.06, top + zz), DVec3::X, 0.05, 0.02, 0.005, gear);
            }
        });
    }
    // the driver's board on its irons, the foot board, the brake
    let sz = top + side.max(0.42) + 0.10;
    if kind != 0 {
        s.bx(d(0.0, y0 + 0.16, sz + 0.06), d(bw * 1.8, 0.30, 0.035), 0.008, bed);
        s.both(|s| s.rod(&[d(bw * 0.75, y0 + 0.05, top), d(bw * 0.75, y0 + 0.05, sz - 0.05), d(bw * 0.75, y0 + 0.16, sz + 0.04)], 0.012, 6, ir));
    }
    s.beam(d(-bw * 0.8, y0 - 0.20, z + 0.09), d(bw * 0.8, y0 - 0.20, z + 0.09), d(0.0, 0.45, 0.9), 0.20, 0.028, 0.006, bed);
    s.both(|s| s.strap(&[d(bw * 0.6, y0 + 0.10, z - 0.06), d(bw * 0.6, y0 - 0.10, z - 0.02), d(bw * 0.6, y0 - 0.27, z + 0.11)], DVec3::X, 0.04, 0.010, ir));
    let shoe = ar - rr - 0.05;
    s.bx(d(0.0, shoe, rr * 1.02), d(track * 2.0 + 0.05, 0.07, 0.08), 0.01, gear);
    s.both(|s| {
        s.bx(d(track, shoe + 0.052, rr * 1.02), d(0.085, 0.05, 0.22), 0.012, shade(gear, 0.6));
        s.rod(&[d(track - 0.16, shoe, rr * 1.02), d(track - 0.16, shoe - 0.1, z - 0.12)], 0.012, 5, ir);
    });
    s.rod(&[d(-bw - 0.06, shoe, z - 0.16), d(-bw - 0.10, shoe - 0.04, z + 0.30), d(-bw - 0.12, shoe - 0.14, z + 0.62)], 0.014, 6, ir);
    shafts(s, af - 0.14, -hl, rf + 0.06, gear);
    match kind {
        0 => tilt(s, bw + 0.05, y0 - 0.12, y1 + 0.10, top + side + 0.03, h.max(2.0) + 0.35),
        1 => {
            // sacks in two layers, one or two leaning on the tailboard
            for i in 0..5 {
                for x in [-0.23, 0.23] {
                    let e = d(s.rnd() * 0.04, s.rnd() * 0.05, 0.0);
                    sack(s, d(x * bw / 0.6, mix(y0 + 0.55, y1 - 0.42, i as f64 / 4.0), top) + e, true);
                }
            }
            for i in 0..4 {
                let e = d(s.rnd() * 0.2 - 0.1, s.rnd() * 0.05, 0.0);
                sack(s, d(0.0, mix(y0 + 0.8, y1 - 0.75, i as f64 / 3.0), top + 0.23) + e, true);
            }
        }
        _ => {
            for i in 0..3 {
                for x in [-1.0, 1.0] {
                    barrel(s, d(x * bw * 0.48, y0 + 0.40 + 0.62 * i as f64, top), 0.275, 0.78);
                }
            }
            if y1 - y0 > 2.6 {
                crate_(s, d(0.0, y1 - 0.48, top), d(bw * 1.5, 0.72, 0.62));
            }
        }
    }
}

/// Canvas over bent hoops, drawn in at both ends and lashed along the sides.
fn tilt(s: &mut Shop, bw: f64, y0: f64, y1: f64, z0: f64, z1: f64) {
    let m = plain([[0.66, 0.62, 0.52], [0.58, 0.54, 0.45]][s.pick(2)], 0.96);
    let hoops = 5;
    let (a, b) = (y0 + 0.14, y1 - 0.14);
    let ring = |t: f64, y: f64, k: f64, sag: f64| {
        // half an oval on short straight sides
        let u = 2.0 * t - 1.0;
        let q = u * std::f64::consts::FRAC_PI_2;
        let x = q.sin().signum() * q.sin().abs().powf(0.72) * (bw + 0.03) * k;
        let z = z0 - 0.10 + (z1 - z0 + 0.10) * q.cos().max(0.0).powf(0.62) * (1.0 - (1.0 - k) * 0.4);
        d(x * (1.0 - sag * 0.5), y, z - sag * (1.0 - u.abs()).sqrt())
    };
    let ts = grid(0.0, 1.0, 1.0 / 14.0);
    let gap = (b - a) / (hoops - 1) as f64;
    let mut rows = vec![];
    for (y, k, sag) in [(y0 - 0.10, 0.92, 0.05), (y0, 0.985, 0.012)] {
        rows.push((y, k, sag));
    }
    for i in 0..hoops {
        let y = a + gap * i as f64;
        rows.push((y, 1.0, 0.0));
        if i + 1 < hoops {
            rows.push((y + gap * 0.25, 1.0, 0.034));
            rows.push((y + gap * 0.5, 1.0, 0.045 + s.rnd() * 0.02));
            rows.push((y + gap * 0.75, 1.0, 0.034));
        }
    }
    rows.push((y1, 0.985, 0.012));
    rows.push((y1 + 0.06, 0.93, 0.05));
    let row = |&(y, k, sag): &(f64, f64, f64), lift: f64| -> Vec<DVec3> { ts.iter().map(|&t| ring(t, y, k, sag) - DVec3::Z * lift).collect() };
    s.skin(&rows.iter().map(|q| row(q, 0.0)).collect::<Vec<_>>(), false, Some(DVec3::Z), m);
    // (inside, only from hoop to hoop, within the deepest sag)
    let k = rows.len();
    let inner: Vec<Vec<DVec3>> = (0..k).filter(|i| *i < 2 || (*i - 2) % 4 == 0 || *i + 2 >= k).map(|i| { let (y, r, sag) = rows[i]; if i < 2 || i + 2 >= k { row(&rows[i], 0.006) } else { row(&(y, r * 0.955, sag), 0.06) } }).collect();
    s.skin(&inner, false, Some(-DVec3::Z), shade(m, 0.55));
    // (the hoops show at the open ends)
    for y in [y0 + 0.02, y1 - 0.02] {
        let line: Vec<DVec3> = grid(0.0, 1.0, 0.1).into_iter().map(|t| ring(t, y, 0.975, 0.02)).collect();
        s.strap(&line, DVec3::Y, 0.045, 0.014, wood([0.5, 0.4, 0.28]));
    }
    // the front and back drawn together round a small opening
    for (y, o) in [(y0 - 0.10, -1.0), (y1 + 0.06, 1.0)] {
        let rows: Vec<Vec<DVec3>> = [(1.0, 0.0), (0.8, 0.035), (0.6, 0.05)]
            .into_iter()
            .map(|(k, q)| {
                ts.iter()
                    .enumerate()
                    .map(|(i, &t)| {
                        let p = ring(t, y, if o < 0.0 { 0.92 } else { 0.93 }, 0.05);
                        let c = d(0.0, y, mix(z0, z1, 0.42));
                        let p = c + (p - c) * k;
                        p + d(0.0, o * (q + if i % 2 == 0 { 0.018 } else { 0.0 } * (1.0 - k) * 2.5), 0.0)
                    })
                    .collect()
            })
            .collect();
        s.skin(&rows, false, Some(d(0.0, o, 0.0)), m);
        s.skin(&rows.iter().map(|r| r.iter().map(|p| *p - d(0.0, o * 0.005, 0.0)).collect()).collect::<Vec<_>>(), false, Some(d(0.0, -o, 0.0)), shade(m, 0.5));
        let c = d(0.0, y - o * 0.25, mix(z0, z1, 0.36));
        s.disc(c, d(0.0, o, 0.0), bw * 0.60, 12, plain([0.05, 0.045, 0.04], 1.0));
    }
    // lashing: a rope through eyelets along each side
    s.both(|s| {
        let n = 9;
        let mut line = vec![];
        for i in 0..=n * 2 {
            let y = mix(a, b, i as f64 / (n * 2) as f64);
            line.push(if i % 2 == 0 { d(bw + 0.036, y, z0 - 0.06) } else { d(bw + 0.03, y, z0 - 0.17) });
        }
        s.p.bar(&line, 0.006, 4, plain([0.6, 0.52, 0.38], 0.95));
    });
}

/// A two-wheeled cart with a pole for two oxen, or shafts for one horse once there are spokes.
pub(super) fn cart(s: &mut Shop, w: f64, l: f64, solid: bool) {
    let (bed, gear) = woods(s, false);
    let hl = l * 0.5;
    let track = w * 0.5 - 0.10;
    let r = if solid { 0.52 } else { 0.66 };
    let y1 = hl - 0.1;
    let y0 = y1 - l * 0.44;
    let a = (y0 + y1) * 0.5 + 0.06;
    let bw = track - 0.22;
    let z = r + 0.13;
    s.both(|s| if solid { s.plank_wheel(d(track, a, r), DVec3::X, r, gear) } else { s.cart_wheel(d(track, a, r), DVec3::X, r, 12, 0.055, gear) });
    s.bx(d(0.0, a, r), d(track * 2.0 - 0.16, 0.12, 0.12), 0.02, gear);
    for x in [-1.0, 1.0] {
        s.beam(d(x * (bw - 0.06), y0 - 0.05, z - 0.02), d(x * (bw - 0.06), y1 + 0.06, z - 0.02), DVec3::Z, 0.08, 0.09, 0.016, gear);
    }
    for i in 0..5 {
        s.bx(d(0.0, mix(y0 + 0.04, y1 - 0.04, i as f64 / 4.0), z + 0.045), d(bw * 2.0 + 0.12, 0.06, 0.05), 0.01, gear);
    }
    floor(s, -bw, bw, y0, y1, z + 0.085, 6, bed);
    let top = z + 0.10;
    // sides of stakes and wattle or rails
    s.both(|s| {
        let n = 7;
        for i in 0..n {
            let y = mix(y0 + 0.05, y1 - 0.05, i as f64 / (n - 1) as f64);
            let e = s.rnd() * 0.05;
            s.rod(&[d(bw + 0.02, y, top - 0.08), d(bw + 0.09, y, top + 0.47 + e)], 0.02, 6, gear);
        }
        for (j, zz) in [0.08, 0.2, 0.32, 0.44].into_iter().enumerate() {
            let e = if j % 2 == 0 { 0.022 } else { -0.022 };
            let line: Vec<DVec3> = (0..n * 2 - 1).map(|i| d(bw + 0.025 + zz * 0.13 + if i % 2 == 0 { if (i / 2) % 2 == 0 { e } else { -e } } else { 0.0 }, mix(y0, y1, i as f64 / (n * 2 - 2) as f64), top + zz)).collect();
            s.strap(&line, DVec3::Z, 0.085, 0.012, bed);
        }
    });
    for y in [y0, y1] {
        for zz in [0.1, 0.26, 0.42] {
            s.bx(d(0.0, y, top + zz), d(bw * 2.0 + 0.1, 0.022, 0.13), 0.004, bed);
        }
    }
    if solid || l > 5.0 {
        // the pole and the yoke
        s.rod(&[d(0.0, a, z - 0.10), d(0.0, y0 - 0.1, z - 0.08), d(0.0, -hl + 0.1, z + 0.12)], 0.045, 8, gear);
        let y = -hl + 0.22;
        let line: Vec<DVec3> = [(-0.8, 0.0), (-0.62, 0.05), (-0.42, 0.09), (-0.2, 0.03), (0.0, 0.0), (0.2, 0.03), (0.42, 0.09), (0.62, 0.05), (0.8, 0.0)].into_iter().map(|(x, h)| d(x, y, z + 0.18 + h)).collect();
        s.rod(&line, 0.042, 8, gear);
        s.p.bar(&[d(0.05, y - 0.05, z + 0.1), d(0.055, y + 0.05, z + 0.2), d(-0.055, y + 0.02, z + 0.21), d(-0.05, y - 0.05, z + 0.1)], 0.012, 5, plain([0.5, 0.42, 0.3], 0.95));
        for x in [-0.42, 0.42] {
            let line: Vec<DVec3> = [(-0.16, 0.05), (-0.17, -0.2), (0.0, -0.36), (0.17, -0.2), (0.16, 0.05)].into_iter().map(|(q, h)| d(x + q, y, z + 0.2 + h)).collect();
            s.p.bar(&line, 0.013, 5, gear);
        }
    } else {
        shafts(s, y0 + 0.05, -hl, z - 0.1, gear);
    }
    for i in 0..6 {
        let e = d(s.rnd() * 0.05, s.rnd() * 0.05, 0.0);
        sack(s, d([-0.24, 0.24][i % 2], mix(y0 + 0.4, y1 - 0.4, (i / 2) as f64 / 2.0), top) + e, i > 1);
    }
}
