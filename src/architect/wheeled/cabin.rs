//! What passengers see of a carriage: lined walls, a ceiling with its lamps, seats, racks for luggage, poles at the doors.

use super::carts::shade;
use super::coaches::{room, Build, FLOOR_OVER_RAILS, SEAT};
use super::engines::{wall, Hole};
use super::shop::*;
use crate::vehicle::procedural::coach::mix;
use crate::vehicle::procedural::piece::*;
use glam::DVec3;

/// The shell round the passengers: half its inner width, where the body begins and ends, foot and top of the glass, the
/// height of the eaves and of the crown, and the windows and doors along a side (from, to, is it a door).
pub(super) struct Shell<'a> {
    pub hw: f64,
    pub y: (f64, f64),
    pub glass: (f64, f64),
    pub eave: f64,
    pub top: f64,
    pub bays: &'a [(f64, f64, bool)],
    /// where the wall behind the driver stands, if there is one
    pub driver: Option<f64>,
}

const FLOOR: f64 = FLOOR_OVER_RAILS as f64;

pub(super) fn fit_out(s: &mut Shop, b: Build, l: f64, sh: &Shell, glow: &dyn Fn([f32; 3], u32) -> Mat) {
    let rm = room(b, l, sh.driver.is_some());
    let (sill, head) = sh.glass;
    let (y0, y1) = (sh.driver.map_or(sh.y.0 + 0.06, |y| y + 0.03), sh.y.1 - 0.06);
    let len = y1 - y0;
    let mid = (y0 + y1) * 0.5;
    let old = b == Build::Wood;
    let grey = |k: f32| dyed(PLASTIC, [k, k * 1.01, k * 1.02]);
    // (varnished: the wood of carts and barns is rough)
    let fine = |c: [f32; 3]| {
        // (the film curve widens hues: what is measured goes in narrower, as the furniture of rooms does)
        let c = lin(c);
        let y = c[0] * 0.27 + c[1] * 0.62 + c[2] * 0.11;
        let c = c.map(|v| (v / y).powf(0.7) * y);
        Mat { col: [c[0], c[1], c[2], 0.0], layer: finish::WOOD, ..PLASTIC }
    };
    let oak = fine([0.40, 0.22, 0.13]);
    // below the glass, about it, above it, the ceiling
    let (dado, upper, lining) = match b {
        Build::Wood => (oak, fine([0.55, 0.36, 0.21]), dyed(PLASTIC, [0.76, 0.74, 0.69])),
        Build::Steel => (dyed(PLASTIC, [0.20, 0.27, 0.24]), dyed(PLASTIC, [0.66, 0.65, 0.60]), dyed(PLASTIC, [0.76, 0.755, 0.73])),
        Build::Unit => (grey(0.30), grey(0.66), grey(0.76)),
    };
    // (lacquered: bare metal mirrors a sky that is not in here)
    let metal = if old { plain([0.62, 0.44, 0.16], 0.30) } else { plain([0.56, 0.57, 0.58], 0.32) };
    let ceiling = sh.eave + (sh.top - sh.eave) * if old { 0.62 } else { 0.42 };
    let inner = sh.hw - 0.085;
    let slides = |is: bool| is && b == Build::Unit;

    // ---- the walls
    s.both(|s| {
        let n = -DVec3::X;
        let u = DVec3::Y;
        let within = |a: f64, e: f64| a > y0 + 0.02 && e < y1 - 0.02;
        let cut = |low: f64, high: f64, all: bool| -> Vec<Hole> {
            sh.bays.iter().map(|x| (sh.y.0 + x.0, sh.y.0 + x.1, x.2)).filter(|x| within(x.0, x.1) && (all || slides(x.2))).map(|x| ([x.0 - y0, x.1 - y0], [low, high], false)).collect()
        };
        wall(s, d(inner, y0, FLOOR), u, n, len, sill - 0.02 - FLOOR, 0.03, &cut(0.0, sill - 0.02 - FLOOR, false), dado);
        wall(s, d(inner, y0, sill - 0.02), u, n, len, head + 0.05 - sill, 0.03, &cut(0.02, head + 0.02 - sill, true), upper);
        wall(s, d(inner, y0, head + 0.03), u, n, len, sh.eave - head, 0.03, &[], upper);
        if old {
            // the panels between the windows
            for (_, e, _) in sh.bays {
                let y = sh.y.0 + e + 0.075;
                if y > y0 + 0.05 && y < y1 - 0.05 {
                    s.bx(d(inner - 0.001, y, (FLOOR + sill) * 0.5 - 0.02), d(0.005, 0.007, sill - FLOOR - 0.1), 0.0, shade(oak, 0.3));
                    s.bx(d(inner - 0.001, y, (head + sh.eave) * 0.5 + 0.03), d(0.005, 0.007, sh.eave - head - 0.08), 0.0, shade(oak, 0.3));
                }
            }
            for z in [FLOOR + 0.14, sill - 0.10] {
                s.bx(d(inner - 0.006, mid, z), d(0.02, len - 0.1, 0.05), 0.006, shade(oak, 0.85));
            }
        }
        // the ledge under the windows
        for (a, e, is) in sh.bays {
            let (a, e) = (sh.y.0 + a, sh.y.0 + e);
            if within(a, e) && !slides(*is) {
                s.bx(d(inner - 0.02, (a + e) * 0.5, sill - 0.035), d(0.07, e - a + 0.08, 0.025), 0.004, if old { oak } else { metal });
            }
            if old && *is && within(a, e) {
                // the strap that holds the window of a door, and its lock
                s.bx(d(inner - 0.012, (a + e) * 0.5, sill - 0.27), d(0.012, 0.055, 0.42), 0.0, dyed(LEATHER, [0.16, 0.08, 0.04]));
                s.rod(&[d(inner - 0.035, e - 0.03, sill - 0.2), d(inner - 0.035, e - 0.14, sill - 0.2)], 0.011, 6, metal);
            }
        }
        // from the wall up to the ceiling
        let flat = sh.hw * 0.70;
        let cove = [d(inner + 0.02, y0, sh.eave - 0.02), d(inner + 0.02, y1, sh.eave - 0.02), d(flat, y1, ceiling), d(flat, y0, ceiling)];
        s.lid(&cove, d(-0.4, 0.0, -1.0).normalize(), lining);
        s.lid(&[d(0.0, y0, ceiling), d(0.0, y1, ceiling), d(flat, y1, ceiling), d(flat, y0, ceiling)], -DVec3::Z, lining);
        // joints of the panels, or battens
        let n = (len / if old { 0.96 } else { 2.0 }).round() as usize;
        for i in 1..n {
            let y = y0 + len * i as f64 / n as f64;
            if old {
                s.bx(d(flat * 0.5, y, ceiling - 0.008), d(flat, 0.05, 0.016), 0.0, shade(oak, 1.15));
            } else {
                s.bx(d(flat * 0.5, y, ceiling - 0.001), d(flat, 0.008, 0.004), 0.0, shade(lining, 0.35));
            }
        }
    });
    // ---- the walls across: a doorway, or the driver's door
    for (y, o, shut) in [(y0, 1.0, sh.driver.is_some()), (y1, -1.0, false)] {
        let u = d(o, 0.0, 0.0);
        let w = inner * 2.0 + 0.04;
        let gap: Vec<Hole> = if shut { vec![] } else { vec![([w * 0.5 - 0.36, w * 0.5 + 0.36], [0.0, 1.89], false)] };
        let at = d(-o * w * 0.5, y, FLOOR);
        wall(s, at, u, d(0.0, o, 0.0), w, ceiling - FLOOR, 0.03, &gap, if old { oak } else { upper });
        if !shut {
            // the passage through the end of the body
            let dark = dyed(PLASTIC, [0.13, 0.13, 0.135]);
            let c = y - o * 0.09;
            for x in [-0.352, 0.352] {
                s.bx(d(x, c, FLOOR + 0.95), d(0.012, 0.17, 1.90), 0.0, dark);
            }
            s.bx(d(0.0, c, FLOOR + 1.885), d(0.70, 0.17, 0.012), 0.0, dark);
        }
        if shut {
            s.bx(d(0.0, y + o * 0.008, FLOOR + 1.0), d(0.70, 0.02, 2.0), 0.0, if old { shade(oak, 0.8) } else { grey(0.45) });
            s.bx(d(0.0, y + o * 0.020, FLOOR + 1.45), d(0.36, 0.008, 0.46), 0.0, GLOSS);
            s.rod(&[d(0.27, y + o * 0.05, FLOOR + 0.95), d(0.27, y + o * 0.05, FLOOR + 1.12)], 0.012, 6, metal);
        }
        if b == Build::Unit {
            // the next stop, in lights
            s.bx(d(0.0, y + o * 0.03, FLOOR + 2.17), d(0.86, 0.05, 0.17), 0.01, GLOSS);
            for (x, w) in [(-0.22, 0.30), (0.12, 0.26), (0.33, 0.08)] {
                s.bx(d(x, y + o * 0.057, FLOOR + 2.17), d(w, 0.004, 0.045), 0.0, glow([1.0, 0.55, 0.10], 12));
            }
        }
        if b == Build::Steel || old {
            // a mirror or a view of the seaside beside the door
            for x in [-0.78, 0.78] {
                s.bx(d(x, y + o * 0.012, FLOOR + 1.35), d(0.52, 0.024, 0.36), 0.0, if old { shade(oak, 0.6) } else { metal });
                let n = d(0.0, o, 0.0);
                let mut lay = |k: f64, line: &[(f64, f64)], c: [f32; 3]| {
                    let row: Vec<DVec3> = line.iter().map(|(u, v)| d(x + u * 0.225, y + o * (0.025 + k * 0.001), FLOOR + 1.35 + v * 0.145)).collect();
                    s.lid(&row, n, dyed(PLASTIC, c));
                };
                lay(0.0, &[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)], [0.66, 0.70, 0.68]);
                lay(1.0, &[(-1.0, -1.0), (1.0, -1.0), (1.0, 0.05), (0.55, 0.45), (0.2, 0.15), (-0.2, 0.62), (-0.6, 0.2), (-1.0, 0.35)], [0.42, 0.49, 0.50]);
                if x < 0.0 {
                    lay(2.0, &[(-1.0, -1.0), (1.0, -1.0), (1.0, -0.15), (-1.0, -0.15)], [0.28, 0.42, 0.46]);
                    lay(3.0, &[(-1.0, -1.0), (0.7, -1.0), (0.1, -0.55), (-1.0, -0.35)], [0.63, 0.56, 0.42]);
                } else {
                    lay(2.0, &[(-1.0, -1.0), (1.0, -1.0), (1.0, -0.2), (0.3, 0.0), (-0.4, -0.25), (-1.0, -0.1)], [0.35, 0.41, 0.25]);
                    lay(3.0, &[(0.1, -1.0), (0.6, -1.0), (0.12, -0.3), (0.05, -0.3)], [0.58, 0.53, 0.43]);
                }
            }
        }
    }
    // ---- the floor: the aisle, and where to mind the step
    let mat = match b { Build::Wood => fine([0.27, 0.19, 0.12]), Build::Steel => dyed(PLASTIC, [0.17, 0.12, 0.09]), Build::Unit => dyed(FABRIC, [0.16, 0.17, 0.19]) };
    s.bx(d(0.0, mid, FLOOR + 0.004), d(inner * 2.0, len, 0.012), 0.0, mat);
    s.bx(d(0.0, mid, FLOOR + 0.0115), d(0.62, len, 0.005), 0.0, shade(mat, 0.7));

    // ---- seats
    let cloth = match b { Build::Wood => dyed(FABRIC, [0.22, 0.05, 0.04]), Build::Steel => dyed(FABRIC, [0.06, 0.17, 0.13]), Build::Unit => dyed(FABRIC, [0.055, 0.10, 0.24]) };
    let frame = if old { oak } else { grey(0.12) };
    let x0 = SEAT as f64;
    for (i, (y, o)) in rm.seats.iter().copied().enumerate() {
        s.both(|s| {
            let back = y - o * 0.24;
            // two people side by side
            for k in [-1.0, 1.0] {
                let x = x0 + k * 0.232;
                s.bx(d(x, y + o * 0.02, FLOOR + 0.42), d(0.445, 0.45, 0.13), 0.035, cloth);
                s.bx(d(x, back + o * 0.028, FLOOR + 0.79), d(0.425, 0.075, 0.62), 0.03, cloth);
                if !old {
                    s.bx(d(x, back + o * 0.03, FLOOR + 1.12), d(0.27, 0.07, 0.17), 0.03, dyed(LEATHER, if b == Build::Unit { [0.07, 0.075, 0.085] } else { [0.62, 0.60, 0.53] }));
                }
            }
            s.bx(d(x0, back - o * 0.025, FLOOR + 0.72), d(0.92, 0.035, if old { 0.98 } else { 0.92 }), 0.012, frame);
            if old {
                s.bx(d(x0, back, FLOOR + 1.23), d(0.94, 0.10, 0.05), 0.015, frame);
            }
            // legs: a beam to the wall and one foot
            s.bx(d(x0, y, FLOOR + 0.325), d(0.92, 0.38, 0.05), 0.0, frame);
            s.bx(d(x0 - 0.30, y, FLOOR + 0.16), d(0.05, 0.30, 0.31), 0.0, frame);
            // an arm rest and a handle at the aisle
            let side = x0 - 0.475;
            s.bx(d(side, y + o * 0.03, FLOOR + 0.66), d(0.045, 0.36, 0.035), 0.012, frame);
            s.rod(&[d(side, back, FLOOR + 1.02), d(side - 0.02, back, FLOOR + 1.10), d(side - 0.02, back, FLOOR + 1.20), d(side + 0.06, back, FLOOR + 1.22)], 0.013, 6, if b == Build::Unit { dyed(PLASTIC, [0.80, 0.55, 0.04]) } else { metal });
            // a small table by the window where two rows face each other
            if let Some((q, p)) = rm.seats.get(i + 1)
                && o > 0.0
                && *p < 0.0
                && q - y < 1.4
                && b != Build::Wood
            {
                s.bx(d(inner - 0.17, (y + q) * 0.5, FLOOR + 0.72), d(0.34, 0.30, 0.025), 0.01, if b == Build::Unit { grey(0.58) } else { oak });
            }
        });
    }
    // ---- racks for luggage over the windows, between the doors
    let mut doors = rm.doors.clone();
    doors.sort_by(f64::total_cmp);
    let half = rm.wide * 0.5 + 0.12;
    let mut runs = vec![];
    let mut a = y0 + 0.10;
    if !old {
        for c in &doors {
            if c - half - a > 0.8 {
                runs.push((a, c - half));
            }
            a = c + half;
        }
    }
    if y1 - 0.10 - a > 0.8 {
        runs.push((a, y1 - 0.10));
    }
    let z = head + 0.16;
    s.both(|s| {
        for (a, e) in &runs {
            let m = (a + e) * 0.5;
            if b == Build::Unit {
                s.bx(d(inner - 0.19, m, z), d(0.34, e - a, 0.012), 0.0, grey(0.50));
                s.rod(&[d(inner - 0.37, *a, z + 0.02), d(inner - 0.37, *e, z + 0.02)], 0.02, 8, metal);
            } else {
                for j in 0..5 {
                    s.rod(&[d(inner - 0.06 - j as f64 * 0.072, *a, z), d(inner - 0.06 - j as f64 * 0.072, *e, z)], if j == 4 { 0.012 } else { 0.005 }, 5, metal);
                }
            }
            let n = ((e - a) / 1.9).ceil() as usize;
            for i in 0..=n {
                let y = mix(a + 0.03, e - 0.03, i as f64 / n as f64);
                s.bx(d(inner - 0.18, y, z - 0.02), d(0.36, 0.022, 0.03), 0.0, metal);
                s.bx(d(inner - 0.012, y, z - 0.06), d(0.02, 0.03, 0.14), 0.0, metal);
            }
        }
    });
    // ---- at the doors: screens and poles
    if !old {
        let (tall, r) = (ceiling - FLOOR, 0.017);
        let pole = if b == Build::Unit { dyed(PLASTIC, [0.80, 0.55, 0.04]) } else { metal };
        s.both(|s| {
            for c in &doors {
                for q in [-1.0, 1.0] {
                    let y = c + q * (rm.wide * 0.5 + 0.09);
                    if y < y0 + 0.1 || y > y1 - 0.1 {
                        continue;
                    }
                    let (a, e) = (0.52, inner);
                    s.bx(d((a + e) * 0.5, y, FLOOR + 0.42), d(e - a, 0.025, 0.80), 0.0, dado);
                    for o in [-1.0, 1.0] {
                        s.lid(&[(a, 0.84), (e, 0.84), (e, 1.70), (a, 1.70)].map(|(x, z)| d(x, y + o * 0.004, FLOOR + z)), d(0.0, o, 0.0), CLEAR);
                    }
                    s.rod(&[d(a, y, FLOOR), d(a, y, FLOOR + tall)], r, 8, pole);
                    s.rod(&[d(a, y, FLOOR + 1.71), d(e, y, FLOOR + 1.71)], 0.011, 6, pole);
                }
                // mind the step
                s.bx(d(inner - 0.05, *c, FLOOR + 0.012), d(0.09, rm.wide, 0.008), 0.0, dyed(PLASTIC, [0.80, 0.55, 0.04]));
            }
        });
    }
    // ---- light
    match b {
        Build::Unit => s.both(|s| {
            s.bx(d(0.55, mid, ceiling - 0.004), d(0.17, len - 0.5, 0.012), 0.0, grey(0.85));
            s.bx(d(0.55, mid, ceiling - 0.012), d(0.12, len - 0.6, 0.006), 0.0, glow([1.0, 0.95, 0.88], 26));
        }),
        Build::Steel => {
            for i in 0..8 {
                let c = d(0.0, mix(y0 + 1.0, y1 - 1.0, i as f64 / 7.0), ceiling);
                s.turn(c, -DVec3::Z, 16, &[(0.17, 0.0), (0.17, 0.02), (0.15, 0.03)], metal, (0.5, 1.0));
                s.turn(c, -DVec3::Z, 16, &[(0.15, 0.028), (0.12, 0.07), (0.06, 0.095), (0.002, 0.10)], glow([1.0, 0.88, 0.66], 26), (0.5, 1.0));
            }
        }
        Build::Wood => {
            for i in 0..6 {
                let c = d(0.0, mix(y0 + 1.2, y1 - 1.2, i as f64 / 5.0), ceiling);
                s.turn(c, -DVec3::Z, 14, &[(0.10, 0.0), (0.10, 0.02), (0.03, 0.05), (0.025, 0.14), (0.07, 0.17), (0.075, 0.19)], metal, (0.5, 1.0));
                s.turn(c, -DVec3::Z, 14, &[(0.07, 0.19), (0.085, 0.24), (0.06, 0.30), (0.002, 0.32)], glow([1.0, 0.76, 0.44], 26), (0.5, 1.0));
            }
        }
    }
}
