//! Carriages for people: the panelled coach of the age of steam, the steel railcar after it and the smooth electric
//! unit of today, each with or without a driver's end. Front (the driver's end) along -y, wheels on the rails at z = 0.

use super::carts::shade;
use super::engines::{hand_rail, steps, wall, Hole};
use super::rail::{bogie, headstock};
use super::shop::*;
use crate::vehicle::procedural::coach::mix;
use crate::vehicle::procedural::piece::*;
use glam::DVec3;
use std::f64::consts::PI;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Build {
    Wood,
    Steel,
    Unit,
}

/// Height of the floor over the rails.
const FLOOR: f64 = 1.16;
/// From the middle of a carriage to that of each bogie, as a share of half its length: the mover turns it on them.
pub const PIVOT: f64 = 0.70;

/// Width, height and length over the couplings.
pub fn size(b: Build) -> [f32; 3] {
    match b {
        Build::Wood => [2.74, 3.92, 16.4],
        Build::Steel => [2.82, 3.94, 19.6],
        Build::Unit => [2.84, 4.02, 21.6],
    }
}

/// A light behind its glass.
fn glow(c: [f32; 3], strength: u32) -> Mat {
    Mat { col: [c[0], c[1], c[2], 0.0], id: crate::architect::kit::M_GLOW, layer: 64 + strength.min(63) }
}

/// How far the body stays behind the couplings at each end.
fn reach(b: Build) -> f64 {
    if b == Build::Unit { 0.28 } else { 0.50 }
}
/// Where the body begins and ends, behind a rounded nose.
fn ends(b: Build, l: f64, cab: bool) -> (f64, f64) {
    let hl = l * 0.5 - reach(b);
    (-hl + if cab && b == Build::Unit { 2.5 } else { 0.0 }, hl)
}
/// Windows and doors along a side of a body `len` long: from, to, and whether it is a door.
fn bays(b: Build, len: f64, cab: bool) -> Vec<(f64, f64, bool)> {
    let mut bays: Vec<(f64, f64, bool)> = vec![];
    match b {
        Build::Wood => {
            // compartments: a door with a droplight between two lights
            let first = if cab { 1.9 } else { 0.12 };
            let n = ((len - first - 0.12) / 2.02).floor() as usize;
            let bay = (len - first - 0.12) / n as f64;
            if cab {
                bays.push((0.55, 1.12, true));
            }
            for i in 0..n {
                let m = first + (i as f64 + 0.5) * bay;
                bays.push((m - 0.85, m - 0.42, false));
                bays.push((m - 0.27, m + 0.27, true));
                bays.push((m + 0.42, m + 0.85, false));
            }
        }
        Build::Steel => {
            let a = if cab { 2.55 } else { 0.35 };
            if cab {
                bays.push((0.55, 1.15, true));
            }
            let doors = [a, len - 1.15];
            let n = ((doors[1] - doors[0] - 1.1) / 1.72).floor() as usize;
            bays.push((a, a + 0.8, true));
            let from = a + 1.0;
            let bay = (doors[1] - 0.2 - from) / n as f64;
            for i in 0..n {
                bays.push((from + (i as f64 + 0.08) * bay, from + (i as f64 + 0.92) * bay, false));
            }
            bays.push((doors[1], doors[1] + 0.8, true));
        }
        Build::Unit => {
            // two wide doors a side, a band of glass between
            let at = [len * 0.27, len * 0.74];
            let mut from = 0.35;
            for c in at {
                let room = c - 0.85 - from;
                let n = (room / 1.75).round().max(1.0);
                for i in 0..n as usize {
                    bays.push((from + room / n * (i as f64 + 0.03), from + room / n * (i as f64 + 0.97), false));
                }
                bays.push((c - 0.65, c + 0.65, true));
                from = c + 0.85;
            }
            let room = len - 0.4 - from;
            let n = (room / 1.75).round().max(1.0);
            for i in 0..n as usize {
                bays.push((from + room / n * (i as f64 + 0.03), from + room / n * (i as f64 + 0.97), false));
            }
        }
    }
    bays
}
/// Where the passengers' part begins behind the driver's.
fn from(b: Build, y0: f64, cab: bool) -> f64 {
    y0 + if cab && b != Build::Unit { 2.3 } else { 0.7 }
}

/// What people find in a carriage, in its own frame (its front along -y): the doorways for passengers, how wide they are,
/// the rows of seats with the way each faces (1: to the back), and how far one can walk along the middle.
pub struct Room {
    pub doors: Vec<f64>,
    pub wide: f64,
    pub seats: Vec<(f64, f64)>,
    pub walk: (f64, f64),
}
/// Height of the floor over the rails.
pub const FLOOR_OVER_RAILS: f32 = FLOOR as f32;
/// From the middle of a carriage to that of its seats.
pub const SEAT: f32 = 0.84;

pub fn room(b: Build, l: f64, cab: bool) -> Room {
    let (y0, y1) = ends(b, l, cab);
    let bays = bays(b, y1 - y0, cab);
    let doors: Vec<(f64, f64)> = bays.iter().filter(|x| x.2).skip(usize::from(cab && b != Build::Unit)).map(|x| (y0 + x.0, y0 + x.1)).collect();
    let start = from(b, y0, cab);
    let n = ((y1 - 0.8 - start) / 0.95).floor() as usize;
    let seats = (0..n)
        .map(|i| (start + (i as f64 + 0.5) * (y1 - 0.8 - start) / n as f64, if i % 2 == 0 { 1.0 } else { -1.0 }))
        .filter(|(y, _)| b == Build::Wood || !bays.iter().any(|(a, e, is)| *is && *y > y0 + a - 0.35 && *y < y0 + e + 0.35))
        .collect();
    // (from carriage to carriage through the bellows; not into the driver's place)
    Room { wide: doors.first().map_or(0.0, |d| d.1 - d.0), doors: doors.iter().map(|d| (d.0 + d.1) * 0.5).collect(), seats, walk: (if cab { start - 0.2 } else { -l * 0.5 }, l * 0.5) }
}

/// The leaves of one side's doors that slide the same way: `side` 1 or -1 along x, `way` 1 or -1 along y.
pub(super) fn leaves(s: &mut Shop, l: f64, w: f64, cab: bool, side: f64, way: f64, second: [f32; 3]) {
    let (sill, head) = GLASS_UNIT;
    let hw = w * 0.5;
    let m = enamel(second);
    let r = room(Build::Unit, l, cab);
    for c in &r.doors {
        let (p, q) = if way < 0.0 { (c - r.wide * 0.5, c - 0.008) } else { (c + 0.008, c + r.wide * 0.5) };
        let x = side * (hw + 0.006);
        let mid = (p + q) * 0.5;
        s.bx(d(x, mid, (FLOOR + sill) * 0.5 - 0.02), d(0.02, q - p, sill - FLOOR - 0.03), 0.0, m);
        s.bx(d(x, mid, head + 0.12), d(0.02, q - p, 0.24), 0.0, m);
        for y in [p + 0.055, q - 0.055] {
            s.bx(d(x, y, (sill + head) * 0.5 - 0.02), d(0.02, 0.11, head - sill + 0.06), 0.0, m);
        }
        for o in [-1.0, 1.0] {
            let row = [(p + 0.1, sill - 0.05), (q - 0.1, sill - 0.05), (q - 0.1, head + 0.01), (p + 0.1, head + 0.01)].map(|(y, z)| d(x + o * 0.005, y, z)).to_vec();
            s.lid(&row, d(o, 0.0, 0.0), CLEAR);
        }
        // the seal where the two meet
        s.bx(d(x + side * 0.004, c + way * 0.012, (FLOOR + head) * 0.5 + 0.1), d(0.014, 0.018, head - FLOOR + 0.2), 0.0, SEAL);
    }
}
/// Foot and top of the glass of a unit.
const GLASS_UNIT: (f64, f64) = (1.98, 3.02);

/// One carriage. `cab`: with a driver's place at its front.
#[allow(clippy::too_many_arguments)]
pub(super) fn coach(s: &mut Shop, b: Build, w: f64, h: f64, l: f64, cab: bool, col: [f32; 3], second: [f32; 3], number: usize) {
    let hw = w * 0.5;
    let reach = reach(b);
    let hl = l * 0.5 - reach;
    let paint = enamel(col);
    let cream = enamel(second);
    let black = dyed(PLASTIC, [0.05, 0.05, 0.052]);
    let grey = dyed(PLASTIC, [0.30, 0.305, 0.31]);
    let eave = h - if b == Build::Unit { 0.62 } else { 0.56 };
    let sole = if b == Build::Unit { 0.92 } else { FLOOR - 0.12 };
    let (y0, y1) = ends(b, l, cab);
    let nose = y0 + hl;
    let len = y1 - y0;

    for o in [-1.0, 1.0] {
        bogie(s, o * PIVOT * l * 0.5, FLOOR - 0.12);
    }

    let bays = bays(b, len, cab);
    let (sill, head) = match b {
        Build::Wood => (2.02, 2.92),
        Build::Steel => (2.02, 2.92),
        Build::Unit => GLASS_UNIT,
    };
    // ---- the sides
    let waist = sill - 0.13;
    s.both(|s| {
        let y = DVec3::Y;
        let x = DVec3::X;
        // (a unit's doorways are open: their leaves are models of their own, which slide, see `leaves`)
        let slides = |is: bool| is && b == Build::Unit;
        let holes: Vec<Hole> = bays.iter().map(|(a, b_, is)| ([*a, *b_], [if slides(*is) { 0.0 } else { sill - waist }, head - waist], !slides(*is))).collect();
        let low: Vec<Hole> = bays.iter().filter(|x| slides(x.2)).map(|(a, b_, _)| ([*a, *b_], [FLOOR - sole - 0.02, waist - sole], false)).collect();
        // (below the waist the main colour, the second about the windows)
        let upper = if b == Build::Unit { black } else { cream };
        wall(s, d(hw, y0, sole), y, x, len, waist - sole, 0.05, &low, paint);
        wall(s, d(hw, y0, waist), y, x, len, head + 0.1 - waist, 0.05, &holes, upper);
        wall(s, d(hw, y0, head + 0.1), y, x, len, eave - head - 0.1, 0.05, &[], if b == Build::Unit { paint } else { cream });
        // a line where the colours meet
        let line = if b == Build::Wood { brass() } else { shade(cream, 0.9) };
        if b != Build::Unit {
            s.bx(d(hw + 0.004, (y0 + y1) * 0.5, waist), d(0.012, len, 0.022), 0.0, line);
        }
        // posts at the corners, where the ends meet the sides
        for y in [y0, y1] {
            if b != Build::Unit || (y == y1) || !cab {
                s.bx(d(hw - 0.035, y, (sole + waist) * 0.5), d(0.085, 0.09, waist - sole), 0.0, paint);
                s.bx(d(hw - 0.035, y, (waist + eave) * 0.5), d(0.085, 0.09, eave - waist), 0.0, if b == Build::Unit { paint } else { cream });
            }
        }
        let door = |s: &mut Shop, a: f64, e: f64| {
            let (a, e) = (y0 + a, y0 + e);
            let dark = GAP;
            match b {
                Build::Unit => {
                    // lit buttons beside the doorway, and its step
                    s.bx(d(hw + 0.014, e + 0.13, 1.92), d(0.012, 0.09, 0.09), 0.0, glow([0.25, 1.0, 0.4], 22));
                    s.bx(d(hw + 0.02, (a + e) * 0.5, FLOOR - 0.05), d(0.12, e - a + 0.1, 0.03), 0.0, zinc());
                }
                _ => {
                    // the gaps round the leaf, hinges and a handle
                    let (p, q) = (a - 0.07, e + 0.07);
                    for y in [p, q] {
                        s.bx(d(hw + 0.002, y, (FLOOR + eave) * 0.5 - 0.09), d(0.008, 0.014, eave - FLOOR - 0.1), 0.0, dark);
                    }
                    for z in [FLOOR + 0.02, eave - 0.14] {
                        s.bx(d(hw + 0.002, (p + q) * 0.5, z), d(0.008, q - p, 0.014), 0.0, dark);
                    }
                    for z in [FLOOR + 0.22, waist - 0.08, head + 0.02] {
                        s.bx(d(hw + 0.012, p, z), d(0.03, 0.09, 0.035), 0.0, iron());
                    }
                    let br = if b == Build::Wood { brass() } else { zinc() };
                    s.rod(&[d(hw + 0.03, q - 0.13, waist - 0.12), d(hw + 0.03, q - 0.02, waist - 0.12)], 0.013, 6, br);
                    hand_rail(s, &[d(hw + 0.05, q + 0.05, waist - 0.2), d(hw + 0.05, q + 0.05, waist + 0.5)], d(-0.05, 0.0, 0.0), br);
                }
            }
        };
        for (a, e, is) in &bays {
            if *is {
                door(s, *a, *e);
            } else if b == Build::Steel {
                // the opening light at the top
                s.bx(d(hw - 0.02, y0 + (a + e) * 0.5, head - 0.27), d(0.02, e - a, 0.03), 0.0, zinc());
            }
        }
        match b {
            Build::Wood => {
                // beading over the joints of the panels, and long footboards
                for (a, e, _) in &bays {
                    for q in [a - 0.075, e + 0.075] {
                        s.bx(d(hw + 0.004, y0 + q, (sole + waist) * 0.5), d(0.012, 0.018, waist - sole - 0.06), 0.0, shade(paint, 1.25));
                    }
                }
                for z in [sole + 0.03, waist - 0.18, eave - 0.02] {
                    s.bx(d(hw + 0.004, (y0 + y1) * 0.5, z), d(0.012, len, 0.018), 0.0, shade(if z > waist { cream } else { paint }, 1.15));
                }
                for (z, out) in [(FLOOR - 0.20, 0.06), (0.62, 0.02)] {
                    s.bx(d(hw + out - 0.12, 0.0, z), d(0.24, hl * 2.0 - 0.5, 0.03), 0.0, wood([0.28, 0.21, 0.15]));
                }
                for i in 0..8 {
                    let y = mix(-hl + 0.8, hl - 0.8, i as f64 / 7.0);
                    s.bx(d(hw - 0.10, y, (FLOOR - 0.2 + 0.62) * 0.5), d(0.03, 0.04, FLOOR - 0.82), 0.0, frame());
                }
                // the truss under the frame
                s.rod(&[d(0.95, -hl * 0.45, FLOOR - 0.16), d(0.95, -hl * 0.22, 0.46), d(0.95, hl * 0.22, 0.46), d(0.95, hl * 0.45, FLOOR - 0.16)], 0.022, 6, frame());
            }
            Build::Steel => {
                for i in 0..4 {
                    let y = -2.9 + 1.75 * i as f64;
                    s.bx(d(hw - 0.42, y, 0.76), d(0.62, 1.35, 0.50), 0.02, shade(grey, 0.35));
                    s.bx(d(hw - 0.105, y, 0.78), d(0.012, 0.9, 0.30), 0.0, shade(grey, 0.22));
                }
            }
            Build::Unit => {
                // the skirt, with hatches
                let span = hl * PIVOT - 1.7;
                s.bx(d(hw - 0.05, 0.0, 0.62), d(0.03, span * 2.0, 0.62), 0.0, grey);
                for i in 0..5 {
                    let y = mix(-span, span, (i as f64 + 0.5) / 5.0);
                    s.bx(d(hw - 0.033, y + span / 5.0, 0.62), d(0.006, 0.012, 0.6), 0.0, GAP);
                    for j in 0..5 {
                        s.bx(d(hw - 0.030, y, 0.48 + j as f64 * 0.055), d(0.010, 0.62, 0.016), 0.0, black);
                    }
                }
                s.bx(d(hw + 0.003, (y0 + y1) * 0.5, sole + 0.09), d(0.008, len, 0.16), 0.0, cream);
            }
        }
    });
    // its number, the right way round on both sides
    for o in [-1.0, 1.0] {
        let c = d(o * (hw + 0.013), y0 + if b == Build::Wood { len * 0.5 - 0.02 } else { 3.3 }, sole + 0.34);
        super::engines::figures(s, c, d(0.0, o, 0.0), number, 0.16, if b == Build::Wood { brass() } else { cream });
    }

    // ---- floor, roof
    s.bx(d(0.0, (y0 + y1) * 0.5, FLOOR - 0.07), d(hw * 2.0 - 0.06, len, 0.14), 0.0, shade(grey, 0.5));
    let roofing = match b {
        Build::Wood => dyed(PLASTIC, [0.30, 0.30, 0.295]),
        Build::Steel => dyed(PLASTIC, [0.23, 0.235, 0.24]),
        Build::Unit => dyed(PLASTIC, [0.36, 0.37, 0.38]),
    };
    let rise = h - eave;
    let arc = |k: f64, over: f64| -> Vec<(f64, f64)> {
        (0..=16)
            .map(|i| {
                let a = PI * i as f64 / 16.0;
                // (a flat crown with round shoulders)
                let (c, q) = (a.cos(), a.sin());
                let e = 0.72;
                ((hw + over) * k * c.signum() * c.abs().powf(e), eave + rise * k * q.powf(e))
            })
            .collect()
    };
    let over = if b == Build::Unit { 0.0 } else { 0.035 };
    let ends = [y0 - if nose > 0.0 { 0.0 } else { over }, y1 + over];
    let shell = |k: f64| ends.map(|y| arc(k, over).iter().map(|p| d(p.0, y, p.1)).collect::<Vec<_>>());
    s.skin(&shell(1.0), false, Some(DVec3::Z), roofing);
    let inner: Vec<Vec<DVec3>> = shell(0.965).to_vec();
    s.skin(&inner, false, Some(-DVec3::Z), LINER);
    if b != Build::Unit {
        s.both(|s| s.bx(d(hw + 0.02, (y0 + y1) * 0.5, eave + 0.01), d(0.05, len + 0.07, 0.03), 0.0, shade(roofing, 0.7)));
    }
    // what stands on it
    match b {
        Build::Wood | Build::Steel => {
            let n = if b == Build::Wood { 7 } else { 9 };
            for i in 0..n {
                let c = d(0.0, mix(y0 + 1.3, y1 - 1.3, i as f64 / (n - 1) as f64), h - 0.02);
                s.turn(c, DVec3::Z, 14, &[(0.09, 0.0), (0.09, 0.07), (0.17, 0.09), (0.15, 0.13), (0.002, 0.15)], shade(roofing, 0.75), (0.5, 1.0));
            }
        }
        Build::Unit => {
            for y in [-0.42, 0.18, 0.62] {
                s.bx(d(0.0, y * hl, h + 0.02), d(1.7, 2.5, 0.22), 0.05, shade(roofing, 0.8));
                for i in 0..2 {
                    let c = d(0.0, y * hl - 0.55 + i as f64 * 1.1, h + 0.132);
                    s.disc(c, DVec3::Z, 0.36, 18, GAP);
                    for j in 0..4 {
                        s.bx(d(0.0, c.y - 0.27 + j as f64 * 0.18, c.z + 0.006), d(0.7, 0.015, 0.012), 0.0, zinc());
                    }
                }
            }
        }
    }

    // ---- the ends
    let end = |s: &mut Shop, y: f64, o: f64, z0: f64, m: Mat, up: Mat, driver: bool| {
        // u runs to the right for one who looks at it
        let u = d(-o, 0.0, 0.0);
        // (the sides run past its edges)
        let hw = hw - 0.05;
        let at = d(o * hw, y, 0.0);
        let mid = hw;
        let holes: Vec<Hole> = if driver {
            let (z, t) = (sill + 0.04 - waist, head + 0.02 - waist);
            vec![([0.16, mid - 0.42], [z, t], true), ([mid - 0.30, mid + 0.30], [z, t], true), ([mid + 0.42, 2.0 * hw - 0.16], [z, t], true)]
        } else {
            vec![([mid - 0.36, mid + 0.36], [0.0, eave - 0.1 - waist], false)]
        };
        let low: Vec<Hole> = if driver { vec![] } else { vec![([mid - 0.36, mid + 0.36], [FLOOR - z0, waist - z0], false)] };
        let n = d(0.0, o, 0.0);
        wall(s, at + DVec3::Z * z0, u, n, 2.0 * hw, waist - z0, 0.05, &low, m);
        wall(s, at + DVec3::Z * waist, u, n, 2.0 * hw, eave - waist, 0.05, &holes, up);
        let top: Vec<DVec3> = arc(1.0, 0.0).iter().map(|p| d(p.0, y, p.1)).collect();
        s.lid(&top, n, up);
        s.lid(&top.iter().map(|p| *p - n * 0.05).collect::<Vec<_>>(), -n, LINER);
    };
    let gangway = |s: &mut Shop, y: f64, o: f64, reach: f64| {
        // bellows to the next one
        let r = |k: f64, y: f64| [(-0.50, FLOOR - 0.08), (0.50, FLOOR - 0.08), (0.50, FLOOR + 2.02), (-0.50, FLOOR + 2.02)].map(|(x, z): (f64, f64)| d(x * k, y, mix(FLOOR + 1.0, z, k))).to_vec();
        let n = 8;
        let rows: Vec<Vec<DVec3>> = (0..=n).map(|i| r(if i % 2 == 0 { 1.0 } else { 0.93 }, y + o * reach * i as f64 / n as f64)).collect();
        s.skin(&rows, true, None, rubber());
        let inner: Vec<Vec<DVec3>> = [0.0, 1.0].iter().map(|k| r(0.88, y + o * reach * k)).collect();
        let m = dyed(PLASTIC, [0.12, 0.12, 0.12]);
        for i in 0..4 {
            let j = (i + 1) % 4;
            let c = (inner[0][i] + inner[1][j]) * 0.5;
            s.lid(&[inner[0][i], inner[0][j], inner[1][j], inner[1][i]], (d(0.0, c.y, FLOOR + 1.0) - c).normalize_or(DVec3::Z), m);
        }
    };
    end(s, y1, 1.0, sole, paint, if b == Build::Unit { paint } else { cream }, false);
    gangway(s, y1, 1.0, reach);
    match b {
        Build::Unit if cab => front(s, hw, h, eave, sole, -hl, y0, paint, cream, roofing),
        Build::Unit => {
            end(s, y0, -1.0, sole, paint, paint, false);
            gangway(s, y0, -1.0, reach);
        }
        _ => {
            end(s, y0, -1.0, sole, paint, cream, cab);
            headstock(s, hl, 1.0, 1.06, reach, w - 0.30, black);
            headstock(s, -hl, -1.0, 1.06, reach, w - 0.30, if cab { enamel([0.62, 0.06, 0.04]) } else { black });
            if cab {
                let y = y0 - 0.02;
                // lamps, the destination, wipers, a warning panel on the later ones
                if b == Build::Steel {
                    s.bx(d(0.0, y0 - 0.004, (sole + waist) * 0.5 + 0.08), d(1.9, 0.012, waist - sole - 0.34), 0.0, enamel([0.86, 0.62, 0.05]));
                    s.bx(d(0.0, y0 - 0.01, head + 0.18), d(0.86, 0.04, 0.20), 0.0, black);
                    s.bx(d(0.0, y0 - 0.032, head + 0.18), d(0.78, 0.006, 0.13), 0.0, glow([1.0, 0.86, 0.55], 14));
                }
                for x in [-0.86, 0.86] {
                    let c = d(x, y, 1.62);
                    s.drum(c, c - DVec3::Y * 0.07, &[(0.12, 0.0), (0.125, 0.6), (0.11, 1.0)], 16, if b == Build::Wood { brass() } else { zinc() });
                    s.disc(c - DVec3::Y * 0.072, -DVec3::Y, 0.095, 16, glow([1.0, 0.94, 0.78], 34));
                }
                for x in [-0.62, 0.66] {
                    s.rod(&[d(x, y - 0.03, sill), d(x + 0.22, y - 0.035, sill + 0.55)], 0.008, 4, GAP);
                }
                hand_rail(s, &[d(-1.12, y - 0.05, waist - 0.12), d(-0.35, y - 0.05, waist - 0.12)], d(0.0, 0.05, 0.0), zinc());
                hand_rail(s, &[d(0.35, y - 0.05, waist - 0.12), d(1.12, y - 0.05, waist - 0.12)], d(0.0, 0.05, 0.0), zinc());
                s.both(|s| steps(s, hw - 0.14, -hl + 0.85, FLOOR - 0.12, 0.44, 3, black));
            } else {
                gangway(s, y0, -1.0, reach);
            }
        }
    }

    // ---- inside: seats, partitions, lamps
    let cloth = dyed(FABRIC, match b { Build::Wood => [0.22, 0.05, 0.04], Build::Steel => [0.06, 0.13, 0.24], Build::Unit => [0.08, 0.10, 0.22] });
    let from = from(b, y0, cab);
    if cab && b != Build::Unit {
        s.bx(d(0.0, from - 0.5, (FLOOR + eave) * 0.5), d(hw * 2.0 - 0.12, 0.05, eave - FLOOR), 0.0, wood([0.42, 0.28, 0.17]));
    }
    for (y, o) in room(b, l, cab).seats {
        s.both(|s| {
            s.bx(d(SEAT as f64, y, FLOOR + 0.42), d(0.92, 0.46, 0.14), 0.02, cloth);
            s.bx(d(SEAT as f64, y - o * 0.24, FLOOR + 0.80), d(0.92, 0.10, 0.80), 0.02, cloth);
            s.bx(d(SEAT as f64, y, FLOOR + 0.18), d(0.80, 0.34, 0.34), 0.0, shade(grey, 0.5));
        });
    }
    let warm = if b == Build::Wood { [1.0, 0.78, 0.48] } else { [1.0, 0.95, 0.86] };
    s.both(|s| match b {
        Build::Wood => {
            for i in 0..7 {
                s.disc(d(0.35, mix(from, y1 - 1.0, i as f64 / 6.0), h - 0.2), -DVec3::Z, 0.09, 10, glow(warm, 40));
            }
        }
        _ => s.bx(d(0.52, (from + y1) * 0.5, eave + rise * 0.62), d(0.12, y1 - from - 0.8, 0.02), 0.0, glow(warm, 30)),
    });
    let _ = CLEAR;
}

/// The nose of a unit: from the body's section at `y1` to a rounded tip at `y0`, with a raked windscreen in a dark mask.
#[allow(clippy::too_many_arguments)]
fn front(s: &mut Shop, hw: f64, h: f64, eave: f64, sole: f64, y0: f64, y1: f64, paint: Mat, second: Mat, roofing: Mat) {
    let (nr, nc) = (22usize, 48usize);
    // u from the right skirt over the roof to the left one; t from the body to the tip
    let at = |t: f64, u: f64| -> DVec3 {
        let y = mix(y1, y0, (t * PI * 0.5).sin());
        let q = 1.0 - (t * PI * 0.5).sin();
        // how far in it has come: slowly at first, round at the tip
        let k = ((1.0 - q).max(0.0)).powi(3);
        let wide = hw * (1.0 - 0.30 * k);
        // the top falls to the bonnet
        let drop = (1.0 - q).powf(2.0) * (h - 2.02);
        let top = h - drop;
        let shoulder = (eave - drop).max(sole + 0.6);
        let up = (top - shoulder).max(0.05);
        let lo = sole - 0.42 * k.min(0.6) / 0.6 * 0.9;
        let a = (u - 0.5).abs() * 2.0;
        let sg = if u < 0.5 { 1.0 } else { -1.0 };
        // the first 45 % of the way from the middle is roof
        if a < 0.55 {
            let c = a / 0.55 * PI * 0.5;
            let e = 0.72 + 0.10 * k;
            d(sg * wide * c.sin().powf(e), y, shoulder + up * c.cos().powf(e))
        } else {
            let z = mix(shoulder, lo, (a - 0.55) / 0.45);
            d(sg * wide, y, z)
        }
    };
    let e = 1e-3;
    let nor = |t: f64, u: f64| {
        let (a, b) = (at((t + e).min(1.0), u) - at((t - e).max(0.0), u), at(t, (u + e).min(1.0)) - at(t, (u - e).max(0.0)));
        let n = a.cross(b).normalize_or(DVec3::NEG_Y);
        let out = at(t, u) - d(0.0, y1 + 1.0, (h + sole) * 0.5);
        if n.dot(out) < 0.0 { -n } else { n }
    };
    let what = |t: f64, u: f64| -> Mat {
        let a = (u - 0.5).abs() * 2.0;
        if (0.36..0.72).contains(&t) && a < 0.41 {
            TINTED
        } else if (0.31..0.77).contains(&t) && a < 0.50 {
            GLOSS
        } else if t < 0.36 && a > 0.62 && a < 0.80 {
            if (0.08..0.28).contains(&t) { TINTED } else { GLOSS }
        } else if t < 0.30 && a < 0.55 {
            roofing
        } else if a > 0.95 {
            dyed(PLASTIC, [0.05, 0.05, 0.052])
        } else if a > 0.87 {
            second
        } else {
            paint
        }
    };
    for j in 0..nr {
        for i in 0..nc {
            let (t0, t1) = (j as f64 / nr as f64, (j + 1) as f64 / nr as f64);
            let (u0, u1) = (i as f64 / nc as f64, (i + 1) as f64 / nc as f64);
            let m = what((t0 + t1) * 0.5, (u0 + u1) * 0.5);
            let v = [(t0, u0), (t0, u1), (t1, u1), (t1, u0)].map(|(t, u)| s.p.vert(at(t, u), nor(t, u), m));
            s.p.quad(v);
        }
    }
    // the tip closes on a flat plate with the coupling
    let ring: Vec<DVec3> = (0..=nc).map(|i| at(1.0, i as f64 / nc as f64)).collect();
    s.lid(&ring, -DVec3::Y, paint);
    s.bx(d(0.0, y0 - 0.02, 0.96), d(1.9, 0.10, 0.34), 0.03, dyed(PLASTIC, [0.05, 0.05, 0.052]));
    s.bx(d(0.0, y0 - 0.12, 0.98), d(0.42, 0.30, 0.30), 0.04, iron());
    s.disc(d(0.09, y0 - 0.272, 0.98), -DVec3::Y, 0.07, 14, GAP);
    // lamps
    for x in [-0.70, 0.70] {
        s.bx(d(x, y0 - 0.006, 1.58), d(0.40, 0.03, 0.17), 0.012, GLOSS);
        s.bx(d(x * 0.92, y0 - 0.024, 1.58), d(0.17, 0.012, 0.11), 0.0, glow([1.0, 0.97, 0.9], 40));
        s.bx(d(x * 1.17, y0 - 0.024, 1.58), d(0.10, 0.012, 0.11), 0.0, dyed(PLASTIC, [0.35, 0.01, 0.01]));
    }
    s.bx(d(0.0, y0 - 0.004, 1.83), d(0.5, 0.02, 0.12), 0.0, glow([1.0, 0.62, 0.12], 12));
}
