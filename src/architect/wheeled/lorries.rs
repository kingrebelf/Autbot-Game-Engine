//! Motor lorries of every period with their bodies and trailers: what stands under, behind and on them.

use super::cabs;
use super::carts::{barrel, crate_, shade};
use super::shop::*;
use crate::vehicle::procedural::coach::mix;
use crate::vehicle::procedural::piece::*;
use crate::vehicle::procedural::sheet::grid;
use glam::DVec3;
use std::f64::consts::{FRAC_PI_2, TAU};

const AMBER: [f32; 3] = [0.9, 0.42, 0.05];
const TAIL: [f32; 3] = [0.62, 0.05, 0.04];
const CLEARISH: [f32; 3] = [0.8, 0.8, 0.78];

/// What is asked of a lorry: size, what it carries, its colours (sRGB) and period.
pub(super) struct Order {
    pub w: f64,
    pub h: f64,
    pub l: f64,
    pub tech: f32,
    pub tank: bool,
    pub aircraft_fuel: bool,
    pub load: u64,
    pub second: [f32; 3],
    pub left_traffic: bool,
    pub box_col: [f32; 3],
}

/// Where the firm's name goes: middle, height of the letters, widest line; on both sides.
pub(super) struct Board {
    pub at: DVec3,
    pub h: f64,
    pub wide: f64,
    /// how far the wall has drawn back this far above or below the middle (a tank's barrel)
    pub round: Option<(f64, f64)>,
}
impl Board {
    /// Metres the wall lies further in, `z` above the middle.
    pub fn back(&self, z: f64) -> f64 {
        self.round.map_or(0.0, |(rx, rz)| rx * (1.0 - (1.0 - (z.abs() / rz).min(1.0).powf(2.0 / 0.86)).powf(0.86 / 2.0)))
    }
}

/// Two channels along the chassis with their cross members.
pub(super) fn rails(s: &mut Shop, y0: f64, y1: f64, z: f64, x: f64, deep: f64) {
    let m = frame();
    s.both(|s| {
        // a channel, open inwards
        let t = 0.012;
        s.bx(d(x, (y0 + y1) * 0.5, z), d(t, y1 - y0, deep), 0.003, m);
        for q in [-1.0, 1.0] {
            s.bx(d(x - 0.035, (y0 + y1) * 0.5, z + q * (deep * 0.5 - t * 0.5)), d(0.07, y1 - y0, t), 0.003, m);
        }
        let n = ((y1 - y0) / 0.9) as usize;
        s.studs(d(x + 0.006, y0 + 0.3, z + deep * 0.28), d(x + 0.006, y1 - 0.3, z + deep * 0.28), n, DVec3::X, 0.012, m);
    });
    let n = ((y1 - y0) / 1.5).round().max(2.0) as usize;
    for i in 0..=n {
        let y = mix(y0 + 0.08, y1 - 0.05, i as f64 / n as f64);
        s.bx(d(0.0, y, z), d(x * 2.0 - 0.02, 0.07, deep * 0.7), 0.0, m);
    }
}

/// An axle with its springs; twin wheels if it carries weight.
#[allow(clippy::too_many_arguments)]
pub(super) fn axle(s: &mut Shop, w: f64, y: f64, r: f64, hub: f64, hw: f64, twin: bool, steer: bool, rail: (f64, f64), rim: Mat, fine: bool, leaf: bool) {
    let m = frame();
    s.both(|s| {
        if twin {
            s.twins(d(w * 0.5 - hw - 0.015, y, r), DVec3::X, r, hub, hw, rim, fine);
        } else {
            s.truck_wheel(d(w * 0.5 - hw - 0.03, y, r), DVec3::X, r, hub, hw, if steer { 0.10 } else { 0.62 }, rim, fine);
        }
        if leaf {
            s.leaf_spring(d(rail.0, y, r + 0.11), 0.58, (rail.1 - r - 0.20).clamp(0.05, 0.16), 0.08, 5);
        } else {
            // an air bag on a trailing arm
            s.bx(d(rail.0, y - 0.24, r + 0.05), d(0.09, 0.62, 0.07), 0.01, m);
            s.drum(d(rail.0, y + 0.22, r + 0.08), d(rail.0, y + 0.22, rail.1), &[(0.10, 0.0), (0.127, 0.35), (0.12, 0.6), (0.10, 1.0)], 9, rubber());
        }
        s.drum(d(rail.0 + 0.12, y + 0.10, r - 0.02), d(rail.0 + 0.12, y - 0.12, r + 0.02), &[(0.077, 0.0), (0.075, 1.0)], 7, m);
    });
    s.rod(&[d(-w * 0.5 + hw * 2.0, y, r), d(w * 0.5 - hw * 2.0, y, r)], 0.062, 8, m);
    if twin {
        s.lump(d(0.0, y, r), d(0.19, 0.17, 0.19), 0.7, 4, m);
    }
}

/// Tail lamps, plate and reflectors on a bar across the back, looking backwards.
fn tail(s: &mut Shop, w: f64, y: f64, z: f64, old: bool) {
    s.bx(d(0.0, y - 0.03, z), d(w - 0.12, 0.05, 0.13), 0.01, frame());
    s.plate(d(0.0, y, z), DVec3::Y, 0.52, 0.11);
    if old {
        s.both(|s| {
            s.lamp_block(d(w * 0.5 - 0.22, y, z), &[TAIL, AMBER], 0.10, 0.09);
        });
    } else {
        s.both(|s| {
            s.lamp_block(d(w * 0.5 - 0.30, y, z), &[TAIL, CLEARISH, TAIL, AMBER], 0.095, 0.11);
        });
    }
}

impl Shop {
    /// Lenses side by side in a black case, looking backwards.
    pub(super) fn lamp_block(&mut self, c: DVec3, cols: &[[f32; 3]], w: f64, h: f64) {
        let n = cols.len() as f64;
        self.bx(c + d(0.0, 0.012, 0.0), d(w * n + 0.03, 0.045, h + 0.03), 0.012, dyed(PLASTIC, [0.08, 0.08, 0.08]));
        for (i, col) in cols.iter().enumerate() {
            self.bx(c + d(w * (i as f64 - (n - 1.0) * 0.5), 0.035, 0.0), d(w - 0.006, 0.022, h), 0.009, lens(*col));
        }
    }
}

/// A tank for fuel on the chassis' side: aluminium, strapped down.
fn fuel_tank(s: &mut Shop, x: f64, y0: f64, y1: f64, z: f64, w: f64, h: f64) {
    let al = aluminium();
    let sec: Vec<(f64, f64)> = (0..16).map(|i| TAU * i as f64 / 16.0).map(|t: f64| (x + w * 0.5 * t.cos().signum() * t.cos().abs().powf(0.45), z + h * 0.5 * t.sin().signum() * t.sin().abs().powf(0.45))).collect();
    s.along(&sec, y0, y1, al);
    let k = |q: f64| -> Vec<DVec3> { let mut v: Vec<DVec3> = sec.iter().map(|p| d(x + (p.0 - x) * (1.0 + q), 0.0, z + (p.1 - z) * (1.0 + q))).collect(); v.push(v[0]); v };
    for t in [0.2, 0.8] {
        let y = mix(y0, y1, t);
        let line: Vec<DVec3> = k(0.022).into_iter().map(|p| p + DVec3::Y * y).collect();
        s.strap(&line, DVec3::Y, 0.05, 0.006, zinc());
    }
    let y = mix(y0, y1, 0.62);
    s.drum(d(x + w * 0.22, y, z + h * 0.47), d(x + w * 0.27, y, z + h * 0.60), &[(0.055, 0.0), (0.055, 0.7), (0.045, 1.0)], 12, dyed(PLASTIC, [0.08, 0.08, 0.08]));
}

/// The motor unit of an articulated lorry: chassis behind the cab, fifth wheel, tanks, wings, hoses. Returns the king pin's y.
fn tractor(s: &mut Shop, w: f64, yf: f64, back: f64, front: f64, rear: f64, new: bool, skirts: Mat) -> f64 {
    let (r, hub, hw) = (0.505, 0.292, 0.152);
    let rim = if new { aluminium() } else { zinc() };
    let end = rear + 0.78;
    rails(s, yf + 0.35, end, 0.80, 0.42, 0.24);
    axle(s, w, front, r, hub, hw, false, true, (0.40, 0.70), rim, true, true);
    axle(s, w, rear, r, hub, hw, true, false, (0.42, 0.70), rim, true, !new);
    let m = frame();
    // guards over the twins, spray flaps
    s.both(|s| {
        let c = d(w * 0.5 - 0.315, rear, r);
        if new {
            s.guard(c, r + 0.085, 0.64, 0.12, 3.02, dyed(PLASTIC, [0.10, 0.10, 0.105]));
        } else {
            s.guard(c, r + 0.085, 0.64, 1.0, 2.6, dyed(PLASTIC, [0.12, 0.12, 0.12]));
        }
        s.flap(d(c.x, rear + r + 0.10, if new { 0.56 } else { 0.66 }), 0.62, 0.42);
        s.strap(&[d(0.44, rear, 0.95), d(c.x, rear, r * 2.0 + 0.075)], DVec3::Y, 0.05, 0.03, m);
    });
    // fifth wheel: a greased plate with its throat open to the back
    let fy = rear - 0.35;
    let plate = [(-0.44, -0.40), (0.44, -0.40), (0.47, 0.0), (0.42, 0.42), (0.14, 0.55), (0.05, 0.10), (-0.05, 0.10), (-0.14, 0.55), (-0.42, 0.42), (-0.47, 0.0)];
    let rows: Vec<Vec<DVec3>> = [1.06, 1.10].into_iter().map(|z| plate.iter().map(|q| d(q.0, fy + q.1, z)).collect()).collect();
    s.skin(&rows, true, None, m);
    let grease = bright([0.2, 0.19, 0.18], 0.3);
    s.p.sheet(&[-0.46, 0.0, 0.46], &[-0.39, 0.1], DVec3::Z, grease, |x, y| d(x, fy + y, 1.102));
    s.both(|s| {
        s.p.sheet(&[0.0, 1.0], &[0.1, 0.42], DVec3::Z, grease, |t, y| d(mix(0.05 + (y - 0.1) * 0.27, 0.45, t), fy + y, 1.102));
        s.bx(d(0.40, fy, 0.99), d(0.05, 0.36, 0.14), 0.01, m);
    });
    // a deck plate behind the cab, tanks, batteries, the exhaust
    s.bx(d(0.0, (back + fy - 0.5) * 0.5 + 0.08, 0.935), d(0.95, (fy - 0.5 - back).max(0.2), 0.012), 0.003, zinc());
    let (a, b) = (front + r + 0.55, rear - r - 0.12);
    if b - a > 0.4 {
        fuel_tank(s, w * 0.5 - 0.36, a, b, 0.64, 0.58, 0.60);
        fuel_tank(s, -w * 0.5 + 0.36, a, mix(a, b, 0.55), 0.64, 0.58, 0.60);
        s.bx(d(-w * 0.5 + 0.34, mix(a, b, 0.79), 0.62), d(0.52, (b - a) * 0.36, 0.44), 0.03, dyed(PLASTIC, [0.13, 0.13, 0.13]));
    }
    if new {
        // panels between the wheels, painted, and beside the gap to the trailer
        s.both(|s| {
            s.skin(&[vec![d(w * 0.5 - 0.02, a - 0.02, 0.36), d(w * 0.5 - 0.02, b + 0.03, 0.36)], vec![d(w * 0.5, a - 0.02, 0.44), d(w * 0.5, b + 0.03, 0.44)], vec![d(w * 0.5, a - 0.02, 0.80), d(w * 0.5, b + 0.03, 0.80)], vec![d(w * 0.5 - 0.05, a - 0.02, 0.88), d(w * 0.5 - 0.05, b + 0.03, 0.88)], vec![d(w * 0.5 - 0.30, a - 0.02, 0.93), d(w * 0.5 - 0.30, b + 0.03, 0.93)]], false, Some(DVec3::X), skirts);
            s.bx(d(w * 0.5 + 0.001, mix(a, b, 0.5), 0.62), d(0.004, 0.012, 0.42), 0.0, GAP);
            s.marker(d(w * 0.5, mix(a, b, 0.2), 0.62), DVec3::X, (0.09, 0.035), AMBER);
        });
    } else {
        s.both(|s| {
            s.rod(&[d(w * 0.5 - 0.42, back + 0.05, 1.0), d(w * 0.5 - 0.42, back + 0.05, 1.05)], 0.05, 8, m);
        });
        // an upright exhaust behind a pierced shield
        s.rod(&[d(-0.75, back + 0.10, 0.75), d(-0.75, back + 0.10, 2.9), d(-0.75, back + 0.16, 3.02)], 0.055, 10, CHROME);
        s.drum(d(-0.75, back + 0.10, 1.25), d(-0.75, back + 0.10, 2.35), &[(0.085, 0.0), (0.095, 0.03), (0.095, 0.97), (0.085, 1.0)], 14, zinc());
    }
    // hoses to the trailer: red, yellow, black
    for (i, c) in [[0.6, 0.05, 0.04], [0.75, 0.55, 0.05], [0.06, 0.06, 0.06]].into_iter().enumerate() {
        let x = -0.22 + 0.2 * i as f64;
        s.coil(d(x, back + 0.04, 1.42), d(x * 1.5, fy - 0.55, 1.50), dyed(PLASTIC, c));
        s.drum(d(x, back - 0.02, 1.42), d(x, back + 0.05, 1.42), &[(0.028, 0.0), (0.022, 1.0)], 8, m);
    }
    // the work lamp and the tail
    s.marker(d(0.3, back + 0.01, 2.5), DVec3::Y, (0.12, 0.09), CLEARISH);
    s.bx(d(0.0, end, 0.78), d(w - 0.2, 0.05, 0.12), 0.01, m);
    s.both(|s| s.lamp_block(d(w * 0.5 - 0.32, end + 0.01, 0.78), &[TAIL, TAIL, AMBER], 0.09, 0.10));
    fy
}

/// The running gear of a trailer from `y0` to `y1` whose floor is at `z`: neck, rails, three axles, legs, guards.
fn trailer_gear(s: &mut Shop, w: f64, y0: f64, y1: f64, z: f64, pin: f64, axles: usize) {
    let m = frame();
    let (r, hub, hw) = (0.50, 0.292, 0.185);
    // king pin plate
    s.bx(d(0.0, pin, z - 0.045), d(w * 0.62, 1.2, 0.02), 0.004, m);
    s.rod(&[d(0.0, pin, z - 0.05), d(0.0, pin, z - 0.13)], 0.045, 10, zinc());
    // rails deepen behind the neck
    s.both(|s| {
        let x = 0.53;
        let n = pin + 0.95;
        let q = [(y0 + 0.1, z - 0.03), (y1 - 0.03, z - 0.03), (y1 - 0.03, z - 0.30), (n + 0.5, z - 0.36), (n, z - 0.16), (y0 + 0.1, z - 0.14)];
        s.across(&q, x - 0.008, x + 0.008, m);
        for (a, b) in [(1, 2), (2, 3), (3, 4), (4, 5)] {
            let (a, b) = (q[a], q[b]);
            s.beam(d(x, a.0, a.1), d(x, b.0, b.1), DVec3::X, 0.014, 0.13, 0.0, m);
        }
    });
    let n = ((y1 - y0) / 0.62) as usize;
    for i in 0..=n {
        let y = mix(y0 + 0.06, y1 - 0.06, i as f64 / n as f64);
        s.bx(d(0.0, y, z - 0.055), d(w - 0.06, 0.05, 0.08), 0.0, m);
    }
    let last = y1 - 2.35 + if axles < 3 { -0.6 } else { 0.0 };
    for i in 0..axles {
        let y = last + 1.31 * (i as f64 - (axles as f64 - 1.0) * 0.5);
        axle(s, w, y, r, hub, hw, false, false, (0.53, z - 0.28), zinc(), false, false);
        s.both(|s| s.guard(d(w * 0.5 - 0.20, y, r), r + 0.075, 0.38, 0.62, 2.5, dyed(PLASTIC, [0.09, 0.09, 0.09])));
    }
    let yl = last + 1.31 * (axles as f64 - 1.0) * 0.5;
    s.both(|s| {
        s.flap(d(w * 0.5 - 0.22, yl + r + 0.16, 0.74), 0.40, 0.52);
        // landing legs with their feet and stay
        let y = pin + 2.35;
        let x = 0.66;
        s.bx(d(x, y, z - 0.42), d(0.12, 0.12, 0.66), 0.01, m);
        s.bx(d(x, y, z - 0.80), d(0.09, 0.09, 0.30), 0.006, zinc());
        s.bx(d(x, y, z - 0.955), d(0.24, 0.26, 0.02), 0.005, m);
        s.beam(d(x, y, z - 0.62), d(x - 0.10, y + 0.62, z - 0.20), DVec3::X, 0.05, 0.05, 0.0, m);
        // side guard: two rails on posts
        let (a, b) = (y + 0.35, last - 1.31 * (axles as f64 - 1.0) * 0.5 - r - 0.18);
        if b - a > 0.8 {
            for q in [0.42, 0.74] {
                s.bx(d(w * 0.5 - 0.02, (a + b) * 0.5, z - q), d(0.03, b - a, 0.12), 0.008, aluminium());
            }
            for i in 0..3 {
                s.bx(d(w * 0.5 - 0.06, mix(a + 0.15, b - 0.15, i as f64 / 2.0), z - 0.43), d(0.05, 0.05, 0.76), 0.0, m);
            }
        }
    });
    let y = pin + 2.35;
    s.rod(&[d(-0.62, y, z - 0.30), d(0.62, y, z - 0.30)], 0.02, 6, m);
    s.rod(&[d(0.72, y, z - 0.34), d(0.88, y, z - 0.34), d(0.88, y + 0.02, z - 0.62), d(0.96, y + 0.02, z - 0.62)], 0.013, 6, zinc());
    // spare wheel in its cradle, air tank
    s.tyre(d(-0.05, y + 1.2, z - 0.50), DVec3::Z, r, hub, hw * 0.8, 16, false, true);
    s.disc(d(-0.05, y + 1.2, z - 0.55), DVec3::Z, hub, 12, zinc());
    s.disc(d(-0.05, y + 1.2, z - 0.56), -DVec3::Z, hub, 12, zinc());
    s.drum(d(0.22, y + 2.1, z - 0.42), d(-0.42, y + 2.1, z - 0.42), &[(0.10, 0.0), (0.13, 0.08), (0.13, 0.92), (0.10, 1.0)], 12, m);
    // bumper against under-running, striped lamps, plate
    s.bx(d(0.0, y1 - 0.10, 0.50), d(w - 0.10, 0.06, 0.12), 0.012, zinc());
    s.both(|s| s.beam(d(0.5, y1 - 0.10, 0.50), d(0.5, y1 - 0.14, z - 0.2), DVec3::Y, 0.08, 0.05, 0.0, m));
    tail(s, w, y1 - 0.02, z - 0.13, false);
    s.both(|s| {
        for i in 0..4 {
            s.marker(d(w * 0.5 - 0.004, mix(y0 + 1.2, y1 - 0.5, i as f64 / 3.0), z - 0.08), DVec3::X, (0.085, 0.03), AMBER);
        }
    });
}

/// Two doors at the back: panels in frames, four locking bars with handles, hinges, reflective edge.
fn rear_doors(s: &mut Shop, hw: f64, y: f64, z0: f64, z1: f64, m: Mat, bars: usize) {
    let al = aluminium();
    s.bx(d(0.0, y - 0.03, (z0 + z1) * 0.5), d(hw * 2.0, 0.06, z1 - z0), 0.008, al);
    s.both(|s| {
        s.bx(d(hw * 0.5, y + 0.012, (z0 + z1) * 0.5), d(hw - 0.05, 0.04, z1 - z0 - 0.10), 0.008, m);
        s.bx(d(0.012, y + 0.02, (z0 + z1) * 0.5), d(0.016, 0.03, z1 - z0 - 0.10), 0.004, rubber());
        for i in 0..bars {
            let x = hw * if bars == 1 { 0.32 } else { [0.22, 0.72][i] };
            s.rod(&[d(x, y + 0.062, z0 + 0.01), d(x, y + 0.062, z1 - 0.01)], 0.017, 6, zinc());
            for t in [0.02, 0.22, 0.6, 0.98] {
                s.bx(d(x, y + 0.052, mix(z0, z1, t)), d(0.10, 0.045, 0.06), 0.008, zinc());
            }
            s.beam(d(x, y + 0.085, z0 + 0.75), d(x + 0.32, y + 0.075, z0 + 0.72), DVec3::Y, 0.035, 0.016, 0.005, zinc());
        }
        for i in 0..4 {
            s.bx(d(hw - 0.05, y + 0.038, mix(z0 + 0.2, z1 - 0.2, i as f64 / 3.0)), d(0.13, 0.018, 0.07), 0.006, zinc());
            s.rod(&[d(hw + 0.002, y + 0.035, mix(z0 + 0.2, z1 - 0.2, i as f64 / 3.0) - 0.05), d(hw + 0.002, y + 0.035, mix(z0 + 0.2, z1 - 0.2, i as f64 / 3.0) + 0.05)], 0.014, 6, zinc());
        }
        s.marker(d(hw - 0.07, y + 0.03, z1 - 0.06), DVec3::Y, (0.08, 0.035), TAIL);
    });
}

/// A smooth-sided van body: panels in an aluminium frame.
fn van_box(s: &mut Shop, w: f64, y0: f64, y1: f64, z0: f64, z1: f64, m: Mat) {
    let hw = w * 0.5;
    let al = aluminium();
    s.bx(d(0.0, (y0 + y1) * 0.5, (z0 + z1) * 0.5), d(w - 0.02, y1 - y0 - 0.02, z1 - z0 - 0.02), 0.0, m);
    s.both(|s| {
        for (z, h) in [(z0 + 0.07, 0.15), (z1 - 0.05, 0.11)] {
            s.bx(d(hw - 0.005, (y0 + y1) * 0.5, z), d(0.03, y1 - y0, h), 0.010, al);
        }
        s.studs(d(hw + 0.010, y0 + 0.1, z0 + 0.10), d(hw + 0.010, y1 - 0.1, z0 + 0.10), ((y1 - y0) / 0.33) as usize, DVec3::X, 0.008, al);
        for y in [y0 + 0.03, y1 - 0.03] {
            s.bx(d(hw - 0.02, y, (z0 + z1) * 0.5), d(0.07, 0.07, z1 - z0), 0.022, al);
        }
        // joints between the panels
        let n = ((y1 - y0) / 1.25).round() as usize;
        for i in 1..n {
            let y = mix(y0, y1, i as f64 / n as f64);
            s.bx(d(hw - 0.012, y, (z0 + z1) * 0.5), d(0.008, 0.045, z1 - z0 - 0.24), 0.0, shade(m, 0.93));
        }
        s.marker(d(hw - 0.12, y0 - 0.004, z1 - 0.12), -DVec3::Y, (0.08, 0.035), CLEARISH);
    });
    s.bx(d(0.0, y0 + 0.02, z1 - 0.05), d(w - 0.06, 0.06, 0.11), 0.012, al);
    rear_doors(s, hw, y1 - 0.01, z0 + 0.02, z1 - 0.02, m, 2);
}

/// Curtains of coated cloth between a roof and a floor, drawn tight by straps.
fn curtains(s: &mut Shop, w: f64, y0: f64, y1: f64, z0: f64, z1: f64, m: Mat) {
    let hw = w * 0.5;
    let al = aluminium();
    s.both(|s| {
        let n = ((y1 - y0 - 0.3) / 0.62).round() as usize;
        let (a, b) = (y0 + 0.12, y1 - 0.12);
        let ys = grid(a, b, (b - a) / (n * 4) as f64);
        let ph = s.rnd() * 6.0;
        let zs = [(z0 - 0.07, 0.004), (z0 + 0.02, 0.0), (z0 + 0.5, 0.6), (mix(z0, z1, 0.55), 1.0), (z1 - 0.45, 0.6), (z1 - 0.06, 0.0)];
        // the cloth bellies between the straps, and a long slow wave runs along it
        let rows: Vec<Vec<DVec3>> = zs.iter().map(|&(z, k)| ys.iter().map(|&y| {
            let t = (y - a) / (b - a) * n as f64;
            let f = (t * std::f64::consts::PI).sin().abs();
            d(hw - 0.012 + k * (0.004 + 0.011 * f + 0.004 * (y * 1.7 + ph + z).sin()), y, z)
        }).collect()).collect();
        s.skin(&rows, false, Some(DVec3::X), m);
        let web = plain([0.13, 0.13, 0.14], 0.8);
        for i in 0..=n {
            let y = mix(a + 0.02, b - 0.02, i as f64 / n as f64);
            s.strap(&[d(hw + 0.004, y, z1 - 0.10), d(hw + 0.010, y, mix(z0, z1, 0.5)), d(hw + 0.003, y, z0 + 0.12), d(hw - 0.004, y, z0 - 0.13)], DVec3::Y, 0.048, 0.004, web);
            s.bx(d(hw + 0.008, y, z0 + 0.10), d(0.022, 0.055, 0.13), 0.006, zinc());
            s.bx(d(hw - 0.004, y, z0 - 0.13), d(0.02, 0.05, 0.05), 0.004, zinc());
        }
        s.bx(d(hw - 0.02, (y0 + y1) * 0.5, z1 - 0.03), d(0.09, y1 - y0, 0.13), 0.02, al);
        s.bx(d(hw - 0.03, (y0 + y1) * 0.5, z0 - 0.03), d(0.05, y1 - y0, 0.11), 0.010, al);
        for y in [y0 + 0.06, y1 - 0.05] {
            s.bx(d(hw - 0.035, y, (z0 + z1) * 0.5), d(0.09, 0.12, z1 - z0), 0.018, al);
        }
    });
    s.bx(d(0.0, (y0 + y1) * 0.5, z1 - 0.01), d(w - 0.10, y1 - y0 - 0.02, 0.03), 0.0, dyed(PLASTIC, [0.75, 0.75, 0.73]));
    s.bx(d(0.0, y0 + 0.03, (z0 + z1) * 0.5), d(w - 0.14, 0.05, z1 - z0), 0.006, al);
    s.bx(d(0.0, (y0 + y1) * 0.5, z0 - 0.01), d(w - 0.10, y1 - y0, 0.04), 0.0, wood([0.35, 0.27, 0.2]));
    for i in 0..5 {
        s.bx(d(mix(-0.9, 0.9, i as f64 / 4.0), y0 + 0.002, (z0 + z1) * 0.5), d(0.04, 0.014, z1 - z0 - 0.1), 0.003, al);
    }
    rear_doors(s, hw, y1 - 0.01, z0 - 0.02, z1 - 0.03, enamel([0.80, 0.80, 0.78]), 1);
}

/// A shipping container with its corrugations, corner castings and doors to the back.
pub(super) fn container(s: &mut Shop, c: DVec3, len: f64, h: f64, col: [f32; 3]) {
    let hw = 1.219;
    let m = enamel(col);
    let m = Mat { layer: finish::PLASTIC, ..m };
    let dark = shade(m, 0.88);
    let (y0, y1) = (c.y - len * 0.5, c.y + len * 0.5);
    let (z0, z1) = (c.z, c.z + h);
    // folds: 72 mm out, 68 in, 34 mm deep between
    let folds = |a: f64, b: f64, pitch: f64| -> Vec<(f64, f64)> {
        let n = ((b - a) / pitch).round().max(1.0) as usize;
        let p = (b - a) / n as f64;
        let mut v = vec![];
        for i in 0..n {
            let q = a + p * i as f64;
            v.extend([(q, 0.0), (q + p * 0.26, 0.0), (q + p * 0.5, -0.034), (q + p * 0.76, -0.034)]);
        }
        v.push((b, 0.0));
        v
    };
    s.both(|s| {
        let f = folds(y0 + 0.11, y1 - 0.11, 0.278);
        s.skin(&[z0 + 0.13, z1 - 0.09].map(|z| f.iter().map(|q| d(hw - 0.016 + q.1, q.0, z)).collect::<Vec<_>>()), false, Some(DVec3::X), m);
        s.bx(d(hw - 0.05, (y0 + y1) * 0.5, z0 + 0.075), d(0.09, y1 - y0 - 0.3, 0.14), 0.006, dark);
        s.bx(d(hw - 0.035, (y0 + y1) * 0.5, z1 - 0.055), d(0.066, y1 - y0 - 0.3, 0.09), 0.006, dark);
        for y in [y0 + 0.075, y1 - 0.075] {
            s.bx(d(hw - 0.07, y, (z0 + z1) * 0.5), d(0.13, 0.14, h - 0.2), 0.008, dark);
            for z in [z0 + 0.059, z1 - 0.059] {
                s.bx(d(hw - 0.079, y + (y - c.y).signum() * -0.006, z), d(0.162, 0.178, 0.118), 0.010, shade(dark, 0.8));
                s.p.lump(d(hw + 0.0015, y, z), d(0.0012, 0.04, 0.026), glam::DMat3::IDENTITY, 0.6, 2, GAP, |q| q);
            }
        }
    });
    let f = folds(-hw + 0.13, hw - 0.13, 0.25);
    s.skin(&[z0 + 0.13, z1 - 0.09].map(|z| f.iter().map(|q| d(q.0, y0 + 0.016 - q.1, z)).collect::<Vec<_>>()), false, Some(-DVec3::Y), m);
    for z in [z0 + 0.07, z1 - 0.05] {
        s.bx(d(0.0, y0 + 0.05, z), d(hw * 2.0 - 0.3, 0.08, 0.11), 0.006, dark);
    }
    s.bx(d(0.0, (y0 + y1) * 0.5, z1 - 0.045), d(hw * 2.0 - 0.13, y1 - y0 - 0.1, 0.03), 0.0, shade(m, 0.95));
    s.bx(d(0.0, (y0 + y1) * 0.5, z0 + 0.10), d(hw * 2.0 - 0.13, y1 - y0 - 0.1, 0.03), 0.0, dark);
    // doors: five folds each, four bars
    s.bx(d(0.0, y1 - 0.045, z0 + 0.06), d(hw * 2.0 - 0.3, 0.08, 0.12), 0.006, dark);
    s.bx(d(0.0, y1 - 0.045, z1 - 0.055), d(hw * 2.0 - 0.3, 0.08, 0.10), 0.006, dark);
    s.both(|s| {
        let f = folds(z0 + 0.16, z1 - 0.14, 0.46);
        s.skin(&[0.035, hw - 0.15].map(|x| f.iter().map(|q| d(x, y1 - 0.025 + q.1 * 0.8, q.0)).collect::<Vec<_>>()), false, Some(DVec3::Y), m);
        s.bx(d(0.013, y1 - 0.03, (z0 + z1) * 0.5), d(0.022, 0.03, h - 0.26), 0.004, rubber());
        for x in [0.28, 0.82] {
            s.rod(&[d(x, y1 + 0.012, z0 + 0.03), d(x, y1 + 0.012, z1 - 0.03)], 0.016, 6, zinc());
            for t in [0.02, 0.25, 0.62, 0.98] {
                s.bx(d(x, y1 + 0.004, mix(z0, z1, t)), d(0.09, 0.045, 0.055), 0.008, zinc());
            }
            s.beam(d(x, y1 + 0.032, z0 + 1.05), d(x + 0.26, y1 + 0.026, z0 + 1.02), DVec3::Y, 0.032, 0.014, 0.004, zinc());
        }
        for i in 0..4 {
            s.bx(d(hw - 0.13, y1 - 0.004, mix(z0 + 0.35, z1 - 0.35, i as f64 / 3.0)), d(0.14, 0.016, 0.08), 0.005, dark);
        }
    });
    // number and data plate
    s.bx(d(0.62, y1 + 0.004, z0 + 0.55), d(0.24, 0.008, 0.20), 0.002, aluminium());
}

/// A long barrel for liquids: oval, banded, with a walkway, hatches and its valves in a chest.
pub(super) fn tank(s: &mut Shop, w: f64, y0: f64, y1: f64, z0: f64, z1: f64, m: Mat) {
    let (rx, rz, zc) = (w * 0.5 - 0.02, (z1 - z0) * 0.5, (z0 + z1) * 0.5);
    let sec = |k: f64, y: f64| -> Vec<DVec3> { (0..26).map(|i| TAU * i as f64 / 26.0).map(|t: f64| d(rx * k * t.cos().signum() * t.cos().abs().powf(0.86), y, zc + rz * k * t.sin().signum() * t.sin().abs().powf(0.86))).collect() };
    let bulge = 0.20;
    let ends = [(0.0, 0.06), (0.35, 0.40), (0.62, 0.72), (0.84, 0.91), (0.97, 0.99)];
    let mut rows: Vec<Vec<DVec3>> = ends.iter().map(|q| sec(q.1, y0 - 0.0 + bulge * q.0)).collect();
    rows.push(sec(1.0, y0 + bulge + 0.04));
    rows.push(sec(1.0, y1 - bulge - 0.04));
    rows.extend(ends.iter().rev().map(|q| sec(q.1, y1 - bulge * q.0)));
    s.solid(&rows, m);
    // bands over the compartments
    let n = ((y1 - y0) / 1.55).round().max(2.0) as usize;
    let al = aluminium();
    for i in 0..=n {
        let y = mix(y0 + bulge + 0.05, y1 - bulge - 0.05, i as f64 / n as f64);
        s.skin(&[(1.0, -0.035), (1.005, -0.03), (1.005, 0.03), (1.0, 0.035)].map(|(k, o)| sec(k, y + o)), true, None, shade(m, 0.94));
    }
    // walkway, coaming and hatches
    s.bx(d(0.0, (y0 + y1) * 0.5, z1 + 0.055), d(0.62, y1 - y0 - 0.8, 0.02), 0.004, zinc());
    s.both(|s| {
        s.bx(d(0.34, (y0 + y1) * 0.5, z1 + 0.05), d(0.035, y1 - y0 - 0.7, 0.13), 0.008, al);
        // folding rail lying down
        s.rod(&[d(0.36, y0 + 0.5, z1 + 0.15), d(0.36, y1 - 0.5, z1 + 0.15)], 0.016, 6, al);
    });
    for i in 0..n {
        let y = mix(y0 + bulge, y1 - bulge, (i as f64 + 0.5) / n as f64);
        let c = d(0.0, y, z1 + 0.06);
        s.drum(c, c + d(0.0, 0.0, 0.10), &[(0.25, 0.0), (0.25, 0.55), (0.21, 0.75), (0.19, 1.0)], 16, al);
        s.rod(&[c + d(-0.21, 0.0, 0.115), c + d(0.21, 0.0, 0.115)], 0.012, 5, zinc());
    }
    // ladder at the back
    let y = y1 + 0.03;
    for x in [0.32, 0.68] {
        s.rod(&[d(x, y, z0 - 0.1), d(x, y, z1 - 0.12), d(x * 0.9, y - 0.18, z1 + 0.14)], 0.016, 6, al);
    }
    for i in 0..7 {
        let z = mix(z0, z1 - 0.15, i as f64 / 6.0);
        s.rod(&[d(0.32, y, z), d(0.68, y, z)], 0.012, 5, al);
    }
    // saddles, the valve chest on one side with its caps
    s.both(|s| {
        for t in [0.12, 0.42, 0.72, 0.92] {
            let y = mix(y0, y1, t);
            s.bx(d(0.55, y, z0 + 0.04), d(0.28, 0.16, 0.26), 0.01, frame());
        }
        // a long side guard of plate with a rubber edge
        s.bx(d(w * 0.5 - 0.05, (y0 + y1) * 0.5, z0 + 0.10), d(0.04, (y1 - y0) * 0.94, 0.09), 0.012, al);
    });
    let yv = mix(y0, y1, 0.44);
    s.bx(d(-w * 0.5 + 0.26, yv, z0 - 0.22), d(0.44, 1.25, 0.42), 0.02, al);
    for i in 0..4 {
        let y = yv - 0.42 + 0.28 * i as f64;
        s.drum(d(-w * 0.5 + 0.05, y, z0 - 0.26), d(-w * 0.5 - 0.02, y, z0 - 0.26), &[(0.075, 0.0), (0.075, 0.5), (0.06, 0.6), (0.06, 1.0)], 14, if i % 2 == 0 { brass() } else { zinc() });
    }
    // orange board and diamonds
    s.bx(d(-0.55, y1 - 0.06, z0 - 0.03), d(0.40, 0.01, 0.30), 0.003, plain([0.92, 0.42, 0.05], 0.4));
    for x in [-1.0, 1.0] {
        s.block(d(x * (w * 0.5 + 0.004), mix(y0, y1, 0.84), zc - 0.1), [d(0.0, 0.707, 0.707), d(0.0, -0.707, 0.707), DVec3::X], d(0.26, 0.26, 0.006), 0.0, plain([0.72, 0.09, 0.06], 0.4));
    }
}

/// The timber body of an old lorry: dropsides with their irons, laden, or a closed van.
#[allow(clippy::too_many_arguments)]
fn timber_body(s: &mut Shop, w: f64, y0: f64, y1: f64, z0: f64, z1: f64, col: [f32; 3], van: bool) {
    let hw = w * 0.5;
    let bed = wood([0.42, 0.33, 0.24]);
    let painted = Mat { id: super::super::kit::M_PAINT, layer: 0, ..plain(col, 0.0) };
    let ir = iron();
    // bearers and boards
    for i in 0..7 {
        s.bx(d(0.0, mix(y0 + 0.08, y1 - 0.08, i as f64 / 6.0), z0 - 0.07), d(w - 0.05, 0.08, 0.09), 0.008, bed);
    }
    let n = 10;
    for i in 0..n {
        let x = mix(-hw + 0.02, hw - 0.02, (i as f64 + 0.5) / n as f64);
        let e = s.rnd() * 0.15;
        s.bx(d(x, (y0 + y1) * 0.5, z0), d((w - 0.04) / n as f64 - 0.006, y1 - y0, 0.032), 0.003, shade(bed, 0.88 + e));
    }
    s.both(|s| s.strap(&[d(hw - 0.005, y0, z0 - 0.02), d(hw - 0.005, y1, z0 - 0.02)], DVec3::Z, 0.09, 0.012, ir));
    if van {
        // framed and boarded, a cambered roof under painted canvas
        let zt = z1 - 0.10;
        s.both(|s| {
            let m = 9;
            for i in 0..m {
                let z = mix(z0 + 0.02, zt, (i as f64 + 0.5) / m as f64);
                s.bx(d(hw - 0.03, (y0 + y1) * 0.5, z), d(0.022, y1 - y0 - 0.04, (zt - z0) / m as f64 - 0.004), 0.004, painted);
            }
            for i in 0..=5 {
                let y = mix(y0 + 0.03, y1 - 0.03, i as f64 / 5.0);
                s.bx(d(hw - 0.004, y, (z0 + zt) * 0.5), d(0.035, 0.055, zt - z0), 0.007, painted);
            }
            s.bx(d(hw - 0.004, (y0 + y1) * 0.5, zt - 0.02), d(0.04, y1 - y0, 0.08), 0.008, painted);
        });
        for y in [y0 + 0.01, y1 - 0.01] {
            s.bx(d(0.0, y, (z0 + zt) * 0.5), d(w - 0.06, 0.03, zt - z0), 0.0, painted);
        }
        let rows: Vec<Vec<DVec3>> = [y0 - 0.05, y1 + 0.05].map(|y| {
            let mut v: Vec<DVec3> = (0..=10).map(|i| { let u = i as f64 / 5.0 - 1.0; d(u * (hw + 0.045), y, zt + 0.13 - 0.10 * u * u) }).collect();
            v.push(d(hw + 0.03, y, zt - 0.01));
            v.push(d(-hw - 0.03, y, zt - 0.01));
            v
        }).to_vec();
        s.solid(&rows, plain([0.45, 0.44, 0.41], 0.85));
        s.both(|s| {
            // the back doors
            s.bx(d(hw * 0.5, y1 + 0.012, (z0 + zt) * 0.5), d(hw - 0.09, 0.03, zt - z0 - 0.12), 0.008, painted);
            for t in [0.18, 0.82] {
                s.strap(&[d(hw - 0.04, y1 + 0.034, mix(z0, zt, t)), d(hw * 0.35, y1 + 0.034, mix(z0, zt, t))], DVec3::Z, 0.05, 0.008, ir);
            }
        });
        s.rod(&[d(0.05, y1 + 0.05, z0 + 0.25), d(0.05, y1 + 0.05, zt - 0.2)], 0.012, 6, ir);
        s.bx(d(0.05, y1 + 0.05, z0 + 0.95), d(0.05, 0.04, 0.14), 0.01, ir);
        return;
    }
    let side = 0.56;
    s.both(|s| {
        for i in 0..3 {
            let q = side / 3.0;
            s.bx(d(hw - 0.015, (y0 + y1) * 0.5, z0 + 0.02 + q * (i as f64 + 0.5)), d(0.028, y1 - y0 - 0.03, q - 0.006), 0.005, painted);
        }
        for i in 0..5 {
            let y = mix(y0 + 0.12, y1 - 0.12, i as f64 / 4.0);
            s.strap(&[d(hw + 0.006, y, z0 - 0.05), d(hw + 0.006, y, z0 + side)], DVec3::Y, 0.055, 0.009, ir);
            s.studs(d(hw + 0.010, y, z0 + 0.1), d(hw + 0.010, y, z0 + side - 0.06), 3, DVec3::X, 0.011, ir);
            s.rod(&[d(hw + 0.012, y - 0.045, z0 - 0.055), d(hw + 0.012, y + 0.045, z0 - 0.055)], 0.013, 6, ir);
        }
        for y in [y0 + 0.02, y1 - 0.02] {
            s.bx(d(hw - 0.02, y, z0 + side * 0.5 + 0.03), d(0.05, 0.05, side + 0.08), 0.008, ir);
        }
    });
    // head board above the cab's back window, tailboard with chains
    for i in 0..5 {
        s.bx(d(0.0, y0 + 0.01, z0 + 0.12 + 0.19 * i as f64), d(w - 0.06, 0.03, 0.184), 0.005, painted);
    }
    for i in 0..3 {
        let q = side / 3.0;
        s.bx(d(0.0, y1 - 0.015, z0 + 0.02 + q * (i as f64 + 0.5)), d(w - 0.10, 0.028, q - 0.006), 0.005, painted);
    }
    for x in [-0.7, 0.0, 0.7] {
        s.strap(&[d(x * hw, y1 + 0.006, z0 - 0.05), d(x * hw, y1 + 0.006, z0 + side)], DVec3::X, 0.055, 0.009, ir);
    }
    // the load: crates and barrels under a rope
    let rows = ((y1 - y0 - 0.2) / 0.78) as usize;
    for i in 0..rows {
        let y = y0 + 0.5 + 0.78 * i as f64;
        if s.rnd() < 0.55 {
            for x in [-0.5, 0.5] {
                let h = 0.6 + 0.25 * s.rnd();
                crate_(s, d(x * hw * 0.96, y, z0 + 0.02), d(hw * 0.88, 0.70, h));
            }
        } else {
            for x in [-0.62, 0.0, 0.62] {
                barrel(s, d(x * hw, y, z0 + 0.02), 0.27, 0.82);
            }
        }
    }
}

/// Draw a lorry; where its name is written.
pub(super) fn lorry(s: &mut Shop, o: &Order) -> Option<Board> {
    let yf = -o.l * 0.5;
    let y1 = o.l * 0.5;
    let rhd = o.left_traffic;
    if o.tech < 6.85 && !o.aircraft_fuel {
        return old_rigid(s, o, yf, y1, rhd);
    }
    let new = o.tech >= 7.75;
    let w = o.w;
    let second = enamel(o.second);
    if o.l < 10.5 {
        // one stiff chassis: an airport's fuel lorry, or a delivery lorry
        let front = yf + 1.35;
        let long = if new { 1.95 } else { 1.70 };
        let top = if new { 2.95 } else { 2.72 };
        cabs::forward(s, w, yf, long, top, front, 0.505, new, rhd);
        let (r, hub, hw) = (0.505, 0.292, 0.15);
        let rear = y1 - (o.l * 0.22).min(2.0);
        rails(s, yf + 0.35, y1 - 0.08, 0.80, 0.42, 0.22);
        axle(s, w, front, r, hub, hw, false, true, (0.40, 0.72), zinc(), true, true);
        axle(s, w, rear, r, hub, hw, true, false, (0.42, 0.72), zinc(), true, true);
        s.both(|s| {
            s.guard(d(w * 0.5 - 0.315, rear, r), r + 0.085, 0.64, 0.3, 2.85, dyed(PLASTIC, [0.11, 0.11, 0.11]));
            s.flap(d(w * 0.5 - 0.315, rear + r + 0.10, 0.62), 0.62, 0.42);
        });
        fuel_tank(s, w * 0.5 - 0.36, front + 0.95, front + 1.95, 0.62, 0.55, 0.52);
        fuel_tank(s, -w * 0.5 + 0.36, front + 0.95, front + 1.75, 0.62, 0.55, 0.52);
        tail(s, w, y1, 0.72, !new);
        let y0 = yf + long + 0.22;
        if o.tank {
            tank(s, w, y0, y1 - 0.12, 1.12, o.h - 0.12, second);
            if o.aircraft_fuel {
                // hose reel and lifting platform behind the cab
                s.drum(d(-0.5, y0 + 0.2, 0.96), d(0.5, y0 + 0.2, 0.96), &[(0.2, 0.0), (0.2, 1.0)], 16, rubber());
            }
            return Some(Board { at: d(w * 0.5 - 0.0165, (y0 + y1) * 0.5, (1.12 + o.h - 0.12) * 0.5), h: 0.42, wide: (y1 - y0) * 0.6, round: Some((w * 0.5 - 0.02, (o.h - 1.24) * 0.5)) });
        }
        van_box(s, w, y0, y1, 1.08, o.h, second);
        return Some(Board { at: d(w * 0.5 - 0.0095, (y0 + y1) * 0.5, 1.08 + (o.h - 1.08) * 0.45), h: (o.h - 1.08) * 0.24, wide: (y1 - y0) * 0.8, round: None });
    }
    // a tractor and its trailer
    let front = yf + 1.38;
    let long = if new { 2.22 } else { 1.75 };
    let top = if new { (o.h - 0.32).clamp(3.1, 3.66) } else { 2.85 };
    let base = if o.l > 14.0 { 3.65 } else { 3.1 };
    let rear = front + base;
    let skirt = PAINT;
    cabs::forward(s, w - 0.04, yf, long, top, front, 0.505, new, rhd);
    let pin = tractor(s, w - 0.02, yf, yf + long, front, rear, new, skirt);
    let floor = 1.22;
    let y0 = pin - if o.l > 14.0 { 1.55 } else { 1.15 };
    let axles = if new || o.l > 15.0 { if o.l > 14.0 { 3 } else { 2 } } else { 2 };
    trailer_gear(s, w, y0, y1, floor, pin, axles);
    if o.tank {
        tank(s, w, y0, y1 - 0.15, floor, o.h - 0.14, second);
        return Some(Board { at: d(w * 0.5 - 0.0165, (y0 + y1) * 0.5, (floor + o.h - 0.14) * 0.5), h: 0.5, wide: (y1 - y0) * 0.6, round: Some((w * 0.5 - 0.02, (o.h - 0.14 - floor) * 0.5)) });
    }
    let z1 = o.h.max(floor + 1.8);
    let boxed = o.tech >= 7.3 && o.load % 3 == 1 && y1 - y0 > 6.3;
    if boxed {
        let c = |c: f64, l: f64, s: &mut Shop, col| container(s, d(0.0, c, floor + 0.01), l, 2.591f64.min(z1 - floor), col);
        if y1 - y0 > 12.3 {
            c(y1 - 6.096 - 0.03, 12.19, s, o.box_col);
        } else {
            c(y1 - 3.05 - (y1 - y0 - 6.06) * 0.4, 6.06, s, o.box_col);
        }
        return None;
    }
    if o.load % 3 == 2 || !new {
        let col = if new { Mat { layer: finish::PLASTIC, ..second } } else { plain(o.second, 0.62) };
        curtains(s, w, y0, y1, floor + 0.02, z1, col);
        return Some(Board { at: d(w * 0.5 + 0.0105, (y0 + y1) * 0.5, floor + (z1 - floor) * 0.42), h: (z1 - floor) * 0.27, wide: (y1 - y0) * 0.78, round: None });
    }
    van_box(s, w, y0, y1, floor, z1, second);
    // a cooling unit on its forehead
    s.p.lump(d(0.0, y0 - 0.17, z1 - 0.72), d(0.92, 0.22, 0.52), glam::DMat3::IDENTITY, 0.25, 6, dyed(PLASTIC, [0.82, 0.82, 0.8]), |q| q);
    for i in 0..7 {
        s.bx(d(0.0, y0 - 0.392, z1 - 0.98 + 0.05 * i as f64), d(1.2, 0.012, 0.022), 0.0, dyed(PLASTIC, [0.07, 0.07, 0.07]));
    }
    Some(Board { at: d(w * 0.5 - 0.0095, (y0 + y1) * 0.5, floor + (z1 - floor) * 0.45), h: (z1 - floor) * 0.26, wide: (y1 - y0) * 0.8, round: None })
}

/// Lorries before the motorways, all on one chassis.
fn old_rigid(s: &mut Shop, o: &Order, yf: f64, y1: f64, rhd: bool) -> Option<Board> {
    let w = o.w;
    let veteran = o.tech < 6.35;
    let r = if veteran { 0.44 } else { 0.48 };
    let front = yf + if veteran { 0.55 } else { 0.92 };
    let rear = y1 - (o.l * 0.20).clamp(1.1, 1.9);
    let deck = if veteran { 1.12 } else { 1.16 };
    let y0;
    rails(s, if veteran { front - 0.42 } else { yf + 0.42 }, y1 - 0.12, 0.76, 0.36, 0.14);
    let gear = enamel([0.50, 0.12, 0.07]);
    if veteran {
        y0 = cabs::veteran(s, w, yf, front, r, 2.45, rhd) + 0.06;
        let hw = 0.065;
        s.both(|s| {
            cabs::solid_wheel(s, d(w * 0.5 - 0.13, front, r), DVec3::X, r, hw, gear);
            let r2 = r + 0.05;
            for q in [0.10, 0.25] {
                cabs::solid_wheel(s, d(w * 0.5 - q, rear, r2), DVec3::X, r2, hw, gear);
            }
            s.leaf_spring(d(0.42, front, r + 0.08), 0.46, 0.14, 0.055, 6);
            s.leaf_spring(d(0.45, rear, r2 + 0.06), 0.56, 0.14, 0.065, 8);
            // the chain from a cross shaft to the wheel, on its two sprockets
            let (a, b) = (d(w * 0.5 - 0.40, rear - 1.35, r2 + 0.10), d(w * 0.5 - 0.40, rear, r2));
            let (ra, rb) = (0.10, 0.24);
            for (c, q) in [(a, ra), (b, rb)] {
                s.drum(c - DVec3::X * 0.018, c + DVec3::X * 0.018, &[(q, 0.0), (q, 1.0)], 20, zinc());
            }
            let mut line = vec![];
            for i in 0..=8 { let t = -FRAC_PI_2 + std::f64::consts::PI * i as f64 / 8.0; line.push(b + d(0.0, rb * t.cos(), rb * t.sin())); }
            for i in 0..=5 { let t = FRAC_PI_2 + std::f64::consts::PI * i as f64 / 5.0; line.push(a + d(0.0, ra * t.cos(), ra * t.sin())); }
            line.push(line[0]);
            s.strap(&line, DVec3::X, 0.045, 0.022, dyed(PLASTIC, [0.16, 0.13, 0.11]));
        });
        for (y, q) in [(front, r), (rear, r + 0.05)] {
            s.bx(d(0.0, y, q), d(w - 0.4, 0.07, 0.09), 0.012, gear);
        }
        s.rod(&[d(-w * 0.5 + 0.4, rear - 1.35, r + 0.15), d(w * 0.5 - 0.4, rear - 1.35, r + 0.15)], 0.035, 8, iron());
        s.lamp(d(w * 0.5 - 0.3, y1 + 0.05, 0.92), DVec3::Y, 0.045, brass());
    } else {
        let sh = cabs::bonneted(s, w, yf, front, r, 2.42, rhd);
        y0 = sh.yr + 0.09;
        let rim = dyed(ALLOY, [0.42, 0.10, 0.07]);
        let rim = Mat { layer: finish::PLASTIC, ..rim };
        axle(s, w - 0.06, front, r, 0.27, 0.105, false, true, (0.36, 0.72), rim, true, true);
        axle(s, w, rear, r, 0.27, 0.11, true, false, (0.38, 0.72), rim, true, true);
        s.both(|s| {
            s.guard(d(w * 0.5 - 0.24, rear, r), r + 0.10, 0.50, 0.75, 2.75, Mat { col: [0.012, 0.012, 0.013, 0.0], ..PAINT });
            s.lamp_block(d(w * 0.5 - 0.26, y1 - 0.02, 0.86), &[TAIL], 0.08, 0.08);
        });
        s.bx(d(0.0, y1 - 0.055, 0.83), d(w - 0.36, 0.05, 0.08), 0.01, frame());
        s.plate(d(-w * 0.5 + 0.34, y1 - 0.02, 0.86), DVec3::Y, 0.42, 0.10);
        fuel_tank(s, w * 0.5 - 0.30, y0 + 0.15, y0 + 0.85, 0.66, 0.42, 0.42);
    }
    if o.tank {
        let m = enamel(o.second);
        tank(s, w, y0, y1 - 0.1, deck - 0.02, o.h.min(2.75) - 0.12, m);
        return Some(Board { at: d(w * 0.5 - 0.0165, (y0 + y1) * 0.5, (deck - 0.02 + o.h.min(2.75) - 0.12) * 0.5), h: 0.36, wide: (y1 - y0) * 0.65, round: Some((w * 0.5 - 0.02, (o.h.min(2.75) - 0.12 - (deck - 0.02)) * 0.5)) });
    }
    let van = o.load % 3 == 0;
    let z1 = o.h.max(2.45);
    let col = if van || o.load % 3 == 1 { o.second.map(|c| c * 0.86) } else { [0.38, 0.30, 0.22] };
    timber_body(s, w, y0, y1, deck, z1, col, van);
    // the name on a board of its own, over posts and straps
    let b = if van {
        Board { at: d(w * 0.5 + 0.0215, (y0 + y1) * 0.5, deck + (z1 - deck) * 0.46), h: (z1 - deck) * 0.20, wide: (y1 - y0) * 0.80, round: None }
    } else {
        Board { at: d(w * 0.5 + 0.0235, (y0 + y1) * 0.5, deck + 0.31), h: 0.19, wide: (y1 - y0) * 0.72, round: None }
    };
    let face = enamel(o.second);
    s.both(|s| {
        let size = d(0.012, b.wide + 0.16, b.h * 1.0 + if van { 0.16 } else { 0.10 });
        s.bx(d(b.at.x - 0.0045, b.at.y, b.at.z), size, 0.0, face);
        for k in [-1.0, 1.0] {
            s.bx(d(b.at.x - 0.002, b.at.y, b.at.z + k * size.z * 0.5), d(0.022, size.y + 0.02, 0.018), 0.0, shade(face, 0.45));
            s.bx(d(b.at.x - 0.002, b.at.y + k * size.y * 0.5, b.at.z), d(0.022, 0.018, size.z), 0.0, shade(face, 0.45));
        }
    });
    Some(b)
}
