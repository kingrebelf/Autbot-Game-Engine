//! Lorry cabs: one curved shell cut into panels, doors and windows (sheet.rs), dressed for its time.

use super::shop::*;
use crate::vehicle::procedural::coach::{curve, mix, ring, smooth};
use crate::vehicle::procedural::piece::*;
use crate::vehicle::procedural::sheet::{both, grid, slab, At, Edge, Panel, RAW};
use glam::{DMat3, DVec2, DVec3};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// Pressed panels: 6 mm between them, a soft edge.
const FOLD: Edge = Edge { gap: 0.003, roll: 0.0045, depth: 0.022 };

/// Grid lines with more of them where rounded corners lie: (the edge, the radius towards the inside of the hole, signed).
/// What is too many of them for flat metal goes again in `thin`.
fn knots(v: &[f64], at: &[(f64, f64)]) -> Vec<f64> {
    let (a, b) = (v[0], v[v.len() - 1]);
    let own: Vec<f64> = at.iter().flat_map(|&(e, r)| [e - 0.014 * r.signum(), e + 0.10 * r, e + 0.32 * r, e + 0.62 * r, e + r]).filter(|q| *q > a + 0.004 && *q < b - 0.004).collect();
    let mut o: Vec<f64> = v.iter().copied().filter(|q| *q == a || *q == b || own.iter().all(|k| (k - q).abs() > 0.02)).chain(own.iter().copied()).collect();
    o.sort_by(f64::total_cmp);
    o.dedup_by(|x, y| (*x - *y).abs() < 0.004);
    o
}

/// A cab's outside: a rounded box whose front leans back with height. Half of it (the left); the other is mirrored.
pub(super) struct Shell {
    /// half width, front, back
    pub hw: f64,
    pub yf: f64,
    pub yr: f64,
    pub z0: f64,
    pub z1: f64,
    /// corner radii seen from above, front and back; how far the middle of the front stands out
    pub rf: f64,
    pub rr: f64,
    pub bow: f64,
    /// radius of the turn into the roof, how much the roof is domed
    pub rt: f64,
    pub dome: f64,
    /// (height, metres back) of the front; it fades out along the sides
    pub lean: Vec<(f64, f64)>,
    /// (height, metres in) of the sides
    pub tuck: Vec<(f64, f64)>,
}

impl Shell {
    fn len(&self) -> f64 {
        self.hw - self.rf + FRAC_PI_2 * self.rf + (self.yr - self.yf - self.rf - self.rr) + FRAC_PI_2 * self.rr + self.hw - self.rr
    }
    /// (place, outward) of `s` metres round from the middle of the front.
    fn base(&self, s: f64) -> (DVec2, DVec2) {
        let (a, b, c) = (self.hw - self.rf, FRAC_PI_2 * self.rf, self.yr - self.yf - self.rf - self.rr);
        if s <= a {
            return (DVec2::new(s, self.yf), -DVec2::Y);
        }
        let s = s - a;
        if s <= b {
            let t = s / self.rf;
            let n = DVec2::new(t.sin(), -t.cos());
            return (DVec2::new(a, self.yf + self.rf) + n * self.rf, n);
        }
        let s = s - b;
        if s <= c {
            return (DVec2::new(self.hw, self.yf + self.rf + s), DVec2::X);
        }
        let s = s - c;
        let e = FRAC_PI_2 * self.rr;
        if s <= e {
            let t = s / self.rr;
            let n = DVec2::new(t.cos(), t.sin());
            return (DVec2::new(self.hw - self.rr, self.yr - self.rr) + n * self.rr, n);
        }
        (DVec2::new(self.hw - self.rr - (s - e), self.yr), DVec2::Y)
    }
    fn vmax(&self) -> f64 {
        self.z1 - self.rt + FRAC_PI_2 * self.rt
    }
    /// `v`: height, and past the shoulder metres over the turn into the roof.
    pub fn at(&self, s: f64, v: f64) -> DVec3 {
        let (p, n) = if s < 0.0 { let q = self.base(-s); (DVec2::new(-q.0.x, q.0.y), DVec2::new(-q.1.x, q.1.y)) } else { self.base(s) };
        let foot = self.z1 - self.rt;
        let (z, over) = if v <= foot { (v, 0.0) } else { let t = (v - foot) / self.rt; (foot + self.rt * t.sin(), self.rt * (1.0 - t.cos())) };
        let q = p - n * over;
        let side = smooth(0.0, 0.9, n.x.abs());
        let ahead = 1.0 - smooth(self.yf, self.yf + 0.75, p.y);
        let u = p.x / self.hw;
        let x = q.x - q.x.signum() * curve(&self.tuck, z) * side;
        d(x, q.y + ahead * (curve(&self.lean, z) + self.bow * u * u), z + self.dome * (1.0 - u * u) * (over / self.rt))
    }
    /// The front at a place across and up, `o` metres off it.
    pub fn front(&self, x: f64, z: f64, o: f64) -> DVec3 {
        let e = 0.004;
        let p = self.at(x, z);
        let n = (self.at(x + e, z) - self.at(x - e, z)).cross(self.at(x, z + e) - self.at(x, z - e)).normalize();
        p + n * o
    }
    /// Cut a panel of the shell: `us` and `vs` grid lines.
    #[allow(clippy::too_many_arguments)]
    pub fn panel(&self, s: &mut Shop, us: &[f64], vs: &[f64], edge: Edge, lift: f64, m: Mat, inside: &dyn Fn(At) -> f64) {
        let mid = d(0.0, (self.yf + self.yr) * 0.5, (self.z0 + self.z1) * 0.5);
        Panel { us, vs, surf: &|u, v| self.at(u, v), out: &|p| { let q = p - mid; d(q.x / self.hw, q.y / (self.yr - self.yf) * 2.0, q.z / (self.z1 - self.z0) * 0.3).normalize_or(DVec3::Z) }, inside, edge, lift, mat: m, uv: &Piece::plain }.cut(&mut s.p);
    }
    /// Grid lines round the shell, close together at the corners.
    fn rounds(&self, k: f64) -> Vec<f64> {
        let a = self.hw - self.rf;
        let b = a + FRAC_PI_2 * self.rf;
        let c = b + self.yr - self.yf - self.rf - self.rr;
        let e = c + FRAC_PI_2 * self.rr;
        let mut v = grid(0.0, a, 0.16 * k);
        v.extend(&grid(a, b, 0.055 * k)[1..]);
        v.extend(&grid(b, c, 0.13 * k)[1..]);
        v.extend(&grid(c, e, 0.09 * k)[1..]);
        v.extend(&grid(e, self.len(), 0.6 * k)[1..]);
        v
    }
    /// Metres round the shell to a place `y` on its side.
    fn side(&self, y: f64) -> f64 {
        self.hw - self.rf + FRAC_PI_2 * self.rf + y - self.yf - self.rf
    }
    /// Grid lines up the shell from `z0` to `z1` and, `over`, on over the turn into the roof.
    fn ups(&self, z0: f64, z1: f64, step: f64, over: bool) -> Vec<f64> {
        let mut v = grid(z0, z1.min(self.z1 - self.rt), step);
        if over {
            v.extend(&grid(self.z1 - self.rt, self.vmax(), 0.06)[1..]);
        }
        v
    }
    /// The roof inside the turn.
    fn roof(&self, s: &mut Shop, us: &[f64], m: Mat) {
        // (on the same lines as the skin below it, so that they join)
        let mut ids: Vec<Vec<u32>> = vec![];
        for t in [0.0, 0.5, 1.0] {
            ids.push(us.iter().map(|&u| {
                let p = self.at(u, self.vmax());
                let x = p.x * (1.0 - t);
                let q = x / self.hw;
                s.p.vert(d(x, p.y, self.z1 + self.dome * (1.0 - q * q)), d(2.0 * self.dome * q / self.hw, 0.0, 1.0), m)
            }).collect());
        }
        for j in 0..2 {
            for i in 0..us.len() - 1 {
                s.p.quad([ids[j][i], ids[j][i + 1], ids[j + 1][i + 1], ids[j + 1][i]]);
            }
        }
    }
}

/// A mirror on its bracket: the housing's middle, half sizes.
fn mirror(s: &mut Shop, c: DVec3, h: DVec3, foot: &[DVec3], m: Mat) {
    let turn = DMat3::from_rotation_z(-0.18);
    s.p.lump(c, h, turn, 0.42, 4, m, |q| DVec3::new(q.x, if q.y > 0.0 { q.y * 0.3 } else { q.y }, q.z));
    let w = grid(-1.0, 1.0, 0.5);
    s.p.sheet(&w, &w, DVec3::Y, CHROME, |u, v| c + turn * d(u * h.x * 0.86, h.y * 0.302 + 0.003, v * h.z * 0.9));
    for f in foot {
        s.rod(&[*f, c + d(-h.x * 0.2, 0.0, (f.z - c.z).clamp(-h.z * 0.8, h.z * 0.8))], 0.012, 6, dyed(PLASTIC, [0.1, 0.1, 0.1]));
    }
}

/// A wiper lying at the foot of the screen.
fn wiper(s: &mut Shop, sh: &Shell, x0: f64, x1: f64, z: f64, rise: f64) {
    let black = dyed(PLASTIC, [0.07, 0.07, 0.07]);
    let blade: Vec<DVec3> = grid(0.0, 1.0, 0.25).into_iter().map(|t| sh.front(mix(x0, x1, t), z + rise * t, 0.014)).collect();
    s.p.bar(&blade, 0.007, 4, SEAL);
    let foot = sh.front(x0 + (x1 - x0) * 0.1, z - 0.09, 0.012);
    s.p.bar(&[foot, foot.lerp(blade[2], 0.5) + d(0.0, -0.02, 0.0), blade[2] + d(0.0, -0.008, 0.0)], 0.008, 4, black);
    s.stud(foot + d(0.0, -0.004, 0.0), -DVec3::Y, 0.022, black);
}

/// Seats, wheel, dash and linings, seen through the glass.
fn inside(s: &mut Shop, sh: &Shell, floor: f64, waist: f64, right_hand: bool, old: bool) {
    let trim = if old { plain([0.32, 0.22, 0.15], 0.6) } else { dyed(FABRIC, [0.24, 0.25, 0.27]) };
    let (yf, yr, hw) = (sh.yf, sh.yr, sh.hw - 0.14);
    let grey = if old { plain([0.3, 0.31, 0.3], 0.7) } else { dyed(PLASTIC, [0.33, 0.33, 0.34]) };
    let top = sh.z1 - 0.09;
    // floor, back wall, lining under the roof, the insides of the doors
    s.bx(d(0.0, (yf + yr) * 0.5 + 0.1, floor), d(hw * 2.0, yr - yf - 0.35, 0.02), 0.0, CARPET);
    s.skin(&[vec![d(-hw, yr - 0.05, floor), d(hw, yr - 0.05, floor)], vec![d(-hw, yr - 0.05, top), d(hw, yr - 0.05, top)]], false, Some(-DVec3::Y), grey);
    s.skin(&[vec![d(-hw, yr - 0.05, top - 0.06), d(hw, yr - 0.05, top - 0.06)], vec![d(-hw, yf + 0.25 + curve(&sh.lean, sh.z1), top - 0.06), d(hw, yf + 0.25 + curve(&sh.lean, sh.z1), top - 0.06)]], false, Some(-DVec3::Z), LINER);
    let x = hw + 0.08;
    s.both(|s| s.skin(&[vec![d(x, yf + 0.25, floor), d(x, yr - 0.05, floor)], vec![d(x, yf + 0.25, waist - 0.03), d(x, yr - 0.05, waist - 0.03)]], false, Some(-DVec3::X), grey));
    // dash: a shelf that falls towards the driver
    let q = yf + 0.16 + curve(&sh.lean, waist);
    s.across(&[(q, waist - 0.10), (q + 0.02, waist - 0.02), (q + 0.30, waist - 0.05), (q + 0.42, waist - 0.16), (q + 0.38, waist - 0.42), (q, waist - 0.45)], -hw + 0.02, hw - 0.02, dyed(PLASTIC, if old { [0.2, 0.22, 0.21] } else { [0.12, 0.12, 0.125] }));
    let side = if right_hand { -1.0 } else { 1.0 };
    let x = side * hw * 0.52;
    let c = d(x, q + 0.50, waist - 0.02);
    let ax = d(0.0, 0.62, 0.78);
    let black = dyed(PLASTIC, [0.05, 0.05, 0.05]);
    ring(&mut s.p, c, ax, 0.225, 0.014, 20, black);
    for t in [0.5, 2.6, 4.71] {
        let a = DVec3::X * f64::cos(t) + ax.cross(DVec3::X) * f64::sin(t);
        s.rod(&[c, c + a * 0.225], 0.013, 5, black);
    }
    s.rod(&[c, c - ax * 0.4], 0.035, 8, black);
    // two seats with head rests
    for k in [x, -x] {
        let y = q + 1.02;
        s.lump(d(k, y, waist - 0.50), d(0.25, 0.26, 0.09), 0.5, 3, trim);
        s.lump(d(k, y + 0.26, waist - 0.10), d(0.24, 0.075, 0.40), 0.5, 3, trim);
        if !old {
            s.lump(d(k, y + 0.29, waist + 0.36), d(0.14, 0.05, 0.10), 0.6, 2, trim);
        }
        s.bx(d(k, y, (floor + waist - 0.58) * 0.5), d(0.3, 0.3, (waist - 0.58 - floor).max(0.04)), 0.0, black);
    }
}

/// A forward-control lorry cab of today (`new`), or of the sixties to the eighties. `axle`: the front wheels' middle.
#[allow(clippy::too_many_arguments)]
pub(super) fn forward(s: &mut Shop, w: f64, yf: f64, long: f64, top: f64, axle: f64, r: f64, new: bool, right_hand: bool) -> Shell {
    let hw = w * 0.5;
    let sh = if new {
        Shell {
            hw, yf, yr: yf + long, z0: 0.34, z1: top, rf: 0.30, rr: 0.09, bow: 0.05, rt: 0.16, dome: 0.03,
            lean: vec![(0.3, 0.05), (0.6, 0.0), (1.55, 0.02), (1.95, 0.06), (2.85, 0.24), (top, 0.24 + (top - 2.85) * 0.55)],
            tuck: vec![(0.9, 0.0), (1.9, 0.0), (2.9, 0.03), (3.9, 0.07)],
        }
    } else {
        Shell {
            hw, yf, yr: yf + long, z0: 0.72, z1: top, rf: 0.19, rr: 0.10, bow: 0.035, rt: 0.13, dome: 0.035,
            lean: vec![(0.7, 0.03), (1.0, 0.0), (1.55, 0.0), (2.5, 0.09), (3.0, 0.13)],
            tuck: vec![(1.5, 0.0), (2.0, 0.01), (2.7, 0.06)],
        }
    };
    let black = dyed(PLASTIC, [0.09, 0.09, 0.095]);
    let ar = r + 0.10;
    let arch = move |a: &At| (a.p.y - axle).hypot(a.p.z - r) - ar;
    let on_side = |a: &At| a.p.y > yf + 0.20;
    // openings: screen, side window; the door round it
    let (waist, head) = if new { (1.88, f64::min(2.74, top - 0.24)) } else { (1.52, 2.36) };
    let sill = if new { 0.92 } else { 0.86 };
    let screen = move |a: &At| {
        // across the front and a little round the corner
        let edge = a.u - (hw - if new { 0.10 } else { 0.13 }) - 0.10 * (a.p.z - waist) * if new { -0.3 } else { 0.0 };
        both(edge, (a.p.z - head).max(waist + 0.02 - a.p.z), 0.07)
    };
    let (d0, d1) = (yf + if new { 0.36 } else { 0.27 }, yf + if new { 1.38 } else { 1.17 });
    let door = move |a: &At| if a.p.y < yf + 0.1 || a.p.x < hw * 0.6 { 1.0 } else { slab(a.p.y, a.p.z, ((d0 + d1) * 0.5, (sill + head + 0.12) * 0.5), ((d1 - d0) * 0.5, (head + 0.12 - sill) * 0.5), 0.06) };
    // the window's lower edge drops towards the front, as on most
    let pane = move |a: &At| {
        if a.p.y < yf + 0.1 || a.p.x < hw * 0.6 {
            return 1.0;
        }
        let dip = if new { 0.11 * (1.0 - smooth(d0 + 0.28, d0 + 0.50, a.p.y)) } else { 0.0 };
        both(slab(a.p.y, a.p.z, ((d0 + d1) * 0.5, head - 0.4), ((d1 - d0) * 0.5 - 0.075, 0.40), 0.05), waist + 0.02 - dip - a.p.z, 0.04)
    };
    // the grille: on the new one a tall mouth from the bumper to under the screen
    let g = move |a: &At| if new {
        both(slab(a.u, a.p.z, (0.0, 1.13), (0.80 - 0.16 * smooth(1.1, 0.7, a.p.z), 0.40), 0.07), -1.0, 0.0)
    } else {
        slab(a.u, a.p.z, (0.0, 1.05), (0.80, 0.17), 0.04)
    };
    let lampz = if new { 0.80 } else { 0.0 };
    let lampcut = move |a: &At| if new { slab(a.u, a.p.z, (1.09, lampz + 0.09 * (a.u - 1.0)), (0.215, 0.115 + 0.04 * (a.u - 0.9)), 0.04) } else { 1.0 };
    let bumper = 0.64;
    // steps in the side ahead of the wheel
    let step_hole = move |a: &At| if new && on_side(a) && a.p.x > hw * 0.6 { slab(a.p.y, a.p.z, (yf + 0.50, 0.62), (0.115, 0.235), 0.03) } else { 1.0 };
    let q = |y: f64| sh.side(y);
    let us = if new {
        knots(&sh.rounds(1.0), &[(hw - 0.10, -0.07), (0.80, -0.07), (0.875, 0.05), (1.305, -0.05), (q(d0), 0.06), (q(d1), -0.06), (q(d0 + 0.075), 0.05), (q(d1 - 0.075), -0.05), (q(yf + 0.615), -0.03)])
    } else {
        knots(&sh.rounds(1.0), &[(hw - 0.13, -0.07), (0.80, -0.04), (q(d0), 0.06), (q(d1), -0.06), (q(d0 + 0.075), 0.05), (q(d1 - 0.075), -0.05)])
    };
    let ks = if new {
        vec![(waist + 0.02, 0.07), (head, -0.07), (sill, 0.06), (head + 0.12, -0.06), (1.53, -0.07), (0.73, 0.07), (0.685, 0.04), (0.93, -0.04), (waist - 0.09, 0.05)]
    } else {
        vec![(waist + 0.02, 0.07), (head, -0.07), (sill, 0.06), (head + 0.12, -0.06), (0.88, 0.04), (1.22, -0.04)]
    };
    let paint_top = knots(&sh.ups(if new { bumper } else { sh.z0 }, sh.z1, 0.115, true), &ks);
    let bottom = move |a: &At| if a.p.y > axle && a.p.x > hw * 0.5 { 0.80 - a.p.z } else { -1.0 };
    let main = |a: At| {
        let e = [-screen(&a), -g(&a), -lampcut(&a), -door(&a), -arch(&a), -step_hole(&a), bottom(&a), if new { bumper - a.p.z } else { -1.0 }];
        e.into_iter().fold(-9.0, f64::max)
    };
    s.both(|s| {
        sh.panel(s, &us, &paint_top, FOLD, 0.0, PAINT, &main);
        sh.roof(s, &us, PAINT);
        // the door
        let side: Vec<f64> = us.iter().copied().filter(|&u| { let p = sh.base(u).0; p.x > hw * 0.9 && p.y > yf + 0.1 && p.y < d1 + 0.15 }).collect();
        let dv = knots(&grid(sill - 0.02, head + 0.16, 0.10), &ks);
        sh.panel(s, &side, &dv, FOLD, 0.0015, PAINT, &|a| door(&a).max(-pane(&a)).max(-arch(&a)));
        // glass behind the holes, black baked round it, rubber
        let sv = knots(&grid(waist - 0.12, head + 0.06, 0.11), &ks);
        sh.panel(s, &us, &sv, RAW, -0.012, CLEAR, &|a| screen(&a) - 0.01);
        sh.panel(s, &us, &sv, RAW, -0.008, GAP, &|a| { let q = screen(&a); (q - 0.012).max(-(q + if new { 0.045 } else { 0.022 })) });
        sh.panel(s, &side, &sv, RAW, -0.012, CLEAR, &|a| pane(&a) - 0.01);
        sh.panel(s, &side, &sv, RAW, -0.007, SEAL, &|a| { let q = pane(&a); (q - 0.012).max(-(q + 0.022)) });
        // the bar of the quarter light, or of the fixed front pane
        let bar = d0 + if new { 0.0 } else { 0.30 };
        if !new {
            sh.panel(s, &side, &sv, RAW, -0.004, SEAL, &|a| pane(&a).max((a.p.y - bar).abs() - 0.014));
        }
        // what is seen down the gaps: dark
        let dk = grid(sill, head + 0.14, 0.4);
        sh.panel(s, &side, &dk, RAW, -0.030, GAP, &|a| { let q = door(&a); q.abs() - 0.06 });
        // handle in its dish
        let hz = waist - if new { 0.62 } else { 0.10 };
        let hp = d(hw + 0.004, d1 - 0.15, hz);
        s.lump(hp, d(0.004, 0.10, 0.034), 0.6, 3, GAP);
        s.lump(hp + d(0.012, 0.0, 0.008), d(0.010, 0.085, 0.013), 0.5, 3, if new { black } else { CHROME });
        if !new {
            for z in [sill + 0.12, waist - 0.12] {
                s.rod(&[d(hw + 0.004, d0 + 0.004, z - 0.05), d(hw + 0.004, d0 + 0.004, z + 0.05)], 0.013, 6, PAINT);
            }
        }
        // the lip and lining of the arch
        let n = 12;
        let (a0, a1) = (-0.10, PI * 0.86);
        let row = |rr: f64, x: f64| -> Vec<DVec3> { (0..=n).map(|i| mix(a0, a1, i as f64 / n as f64)).map(|t| d(x, axle - rr * t.cos(), r + rr * t.sin())).collect() };
        s.skin(&[row(ar + 0.045, hw + 0.004), row(ar + 0.04, hw + 0.026), row(ar - 0.012, hw + 0.030), row(ar - 0.016, hw - 0.04)], false, Some(DVec3::X), black);
        s.skin(&[row(ar - 0.004, hw - 0.01), row(ar - 0.004, hw - 0.42)], false, Some(-DVec3::Z), UNDER);
        // mirrors
        let mx = hw + 0.17;
        if new {
            mirror(s, d(mx, yf + 0.20, 2.32), d(0.115, 0.10, 0.24), &[d(hw - 0.05, yf + 0.33, 2.62), d(hw - 0.02, yf + 0.33, 2.02)], black);
            mirror(s, d(mx, yf + 0.20, 1.93), d(0.105, 0.09, 0.115), &[], black);
        } else {
            mirror(s, d(mx, yf + 0.10, 2.02), d(0.085, 0.035, 0.17), &[d(hw - 0.03, yf + 0.22, 2.24), d(hw, yf + 0.24, 1.78)], black);
        }
        // indicator at the corner, reflector low on the side
        if !new {
            s.marker(d(hw + 0.002, yf + 0.24, 1.30), DVec3::X, (0.07, 0.10), [0.9, 0.42, 0.05]);
        } else {
            s.marker(d(hw, yr_of(&sh) - 0.22, 1.02), DVec3::X, (0.09, 0.035), [0.9, 0.42, 0.05]);
            // a locker under the bunk
            sh.panel(s, &grid(0.0, 1.0, 1.0).iter().map(|q| side[side.len() - 1] + 0.12 + q * 0.38).collect::<Vec<_>>(), &grid(1.15, 1.55, 0.2), RAW, 0.002, GAP, &|a| slab(a.p.y, a.p.z, (d1 + 0.42, 1.36), (0.17, 0.17), 0.03).abs() - 0.004);
        }
    });
    inside(s, &sh, sill + 0.12, waist, right_hand, !new);
    s.both(|s| if new { new_face(s, &sh, &us, bumper, axle, ar, r, &g, &lampcut, &step_hole) } else { old_face(s, &sh, &us, &g) });
    // the maker's name and mark
    let k = sh.front(0.0, if new { 1.63 } else { 1.34 }, 0.008);
    ring(&mut s.p, k, -DVec3::Y, 0.07, 0.008, 20, CHROME);
    s.lump(k, d(0.055, 0.008, 0.022), 0.8, 3, CHROME);
    if new {
        for (a, b) in [(0.92, 0.10), (0.05, -0.75)] {
            wiper(s, &sh, a, b, waist + 0.09, 0.03);
        }
        // a visor over the screen, lamps in the roof's brow
        let line: Vec<DVec3> = grid(-hw + 0.13, hw - 0.13, 0.28).into_iter().map(|x| sh.front(x, head + 0.10, 0.0)).collect();
        let rows: Vec<Vec<DVec3>> = [(0.0, 0.01), (0.10, -0.03), (0.17, -0.12), (0.155, -0.125), (0.0, -0.02)].into_iter().map(|(o, z)| line.iter().map(|p| *p + d(0.0, -o, z)).collect()).collect();
        s.skin(&rows, false, Some(d(0.0, -0.5, 0.8)), dyed(GLOSS, [0.09, 0.09, 0.1]));
        let brow = if top - 0.30 > head + 0.14 { &[-0.78, -0.26, 0.26, 0.78][..] } else { &[] };
        for &x in brow {
            let p = sh.front(x, top - 0.30, 0.0);
            s.p.lump(p, d(0.075, 0.02, 0.018), DMat3::IDENTITY, 0.6, 3, lens([0.9, 0.62, 0.3]), |q| q);
        }
    } else {
        for (a, b) in [(0.75, 0.08), (-0.05, -0.72)] {
            wiper(s, &sh, a, b, waist + 0.07, 0.02);
        }
        s.bx(sh.front(0.0, waist + 0.4, -0.008), d(0.035, 0.012, 0.86), 0.004, SEAL);
    }
    sh
}

fn yr_of(sh: &Shell) -> f64 {
    sh.yr
}

/// Bumper, mouth, lamps and steps of a cab of today (the left half).
#[allow(clippy::too_many_arguments)]
fn new_face(s: &mut Shop, sh: &Shell, us: &[f64], bumper: f64, axle: f64, ar: f64, r: f64, g: &dyn Fn(&At) -> f64, lamp: &dyn Fn(&At) -> f64, steps: &dyn Fn(&At) -> f64) {
    let hw = sh.hw;
    let black = dyed(PLASTIC, [0.09, 0.09, 0.095]);
    let ahead: Vec<f64> = us.iter().copied().filter(|&u| { let p = sh.base(u).0; p.y < axle - ar + 0.2 }).collect();
    let ahead = knots(&ahead, &[(0.62, -0.03), (0.85, 0.03), (1.11, -0.03)]);
    let bv = knots(&grid(sh.z0, bumper, 0.075), &[(0.42, 0.03), (0.52, -0.03), (0.445, 0.03), (0.555, -0.03)]);
    let arch = |a: &At| (a.p.y - axle).hypot(a.p.z - r) - ar;
    // an air intake low in the bumper; the fog lamp in its corner
    let low = |a: &At| slab(a.u, a.p.z, (0.0, 0.47), (0.62, 0.05), 0.03);
    let fog = |a: &At| slab(a.u, a.p.z, (0.98, 0.50), (0.13, 0.055), 0.03);
    sh.panel(s, &ahead, &bv, FOLD, 0.004, PAINT, &|a| (a.p.z - bumper).max(-arch(&a)).max(-low(&a)).max(-fog(&a)).max(-g(&a)).max(-lamp(&a)).max(-steps(&a)));
    sh.panel(s, &ahead, &[0.38, 0.46, 0.56], RAW, -0.04, GAP, &|a| low(&a).min(fog(&a)) - 0.02);
    let c = sh.front(0.98, 0.50, -0.02);
    s.lamp(c, d(0.25, -1.0, 0.0).normalize(), 0.042, black);
    for z in [0.455, 0.485] {
        let line: Vec<DVec3> = grid(0.0, 0.6, 0.3).into_iter().map(|x| sh.front(x, z, -0.012)).collect();
        s.p.bar(&line, 0.007, 4, black);
    }
    // a lip of black under it all
    let line: Vec<DVec3> = us.iter().copied().filter(|&u| sh.base(u).0.y < axle - ar - 0.05).map(|u| sh.at(u, sh.z0)).collect();
    let rows: Vec<Vec<DVec3>> = [(0.0, 0.012), (0.0, -0.07), (-0.10, -0.075)].into_iter().map(|(o, z)| line.iter().map(|p| { let n = d(p.x / hw, -1.0, 0.0).normalize(); *p + n * (o + 0.004) + d(0.0, 0.0, z) }).collect()).collect();
    s.skin(&rows, false, Some(-DVec3::Y), black);
    // the mouth: honeycomb behind broad bars with a bright edge
    let ahead_v = grid(0.62, 1.58, 0.09);
    let mouth: Vec<f64> = us.iter().copied().filter(|&u| u < 1.0).collect();
    sh.panel(s, &mouth, &ahead_v, RAW, -0.055, grille_([0.05, 0.05, 0.052]), &|a| g(&a) - 0.02);
    for i in 0..5 {
        let z = 0.80 + 0.16 * i as f64;
        let mut e = 0.80;
        while g(&At { u: e, v: z, p: sh.at(e, z) }) > -0.012 && e > 0.1 {
            e -= 0.01;
        }
        let line: Vec<DVec3> = grid(0.0, e, 0.2).into_iter().map(|x| sh.front(x, z, -0.012)).collect();
        let rows: Vec<Vec<DVec3>> = [(-0.03, 0.046), (0.006, 0.038), (0.012, 0.0), (0.004, -0.036), (-0.03, -0.046)].into_iter().map(|(o, h)| line.iter().map(|p| *p + d(0.0, -o, h)).collect()).collect();
        s.skin(&rows, false, Some(-DVec3::Y), dyed(GLOSS, [0.10, 0.10, 0.105]));
        s.strap(&line.iter().map(|p| *p + d(0.0, -0.013, 0.030)).collect::<Vec<_>>(), DVec3::Y, 0.006, 0.008, CHROME);
    }
    // lamps: black glass with two projectors and a line of light round them
    let lu = knots(&grid(0.84, 1.34, 0.07), &[(0.875, 0.04), (1.305, -0.04)]);
    let lv = knots(&grid(0.62, 0.98, 0.06), &[(0.685, 0.04), (0.93, -0.04)]);
    sh.panel(s, &lu, &lv, RAW, -0.03, BOWL, &|a| lamp(&a) - 0.01);
    sh.panel(s, &lu, &lv, Edge { gap: 0.002, roll: 0.003, depth: 0.01 }, -0.001, COVER, &|a| lamp(&a));
    for (i, u) in [1.00, 1.13].into_iter().enumerate() {
        let p = sh.at(u, 0.80 + 0.01 * i as f64);
        let (_, n) = sh.base(u);
        let n = (d(n.x, n.y, 0.0) + d(0.0, -0.8, 0.0)).normalize();
        s.lamp(p - d(0.0, -0.022, 0.0), n, 0.044, dyed(CHROME, [0.5, 0.5, 0.5]));
    }
    let drl: Vec<DVec3> = [(0.91, 0.90), (0.91, 0.715), (1.00, 0.705), (1.12, 0.715), (1.24, 0.75)].into_iter().map(|(u, z)| { let (_, n) = sh.base(u); sh.at(u, z) - d(n.x, n.y, 0.0) * 0.010 }).collect();
    s.p.bar(&drl, 0.007, 5, headglass());
    // two steps in their well
    let y = sh.yf + 0.50;
    s.bx(d(hw - 0.16, y, 0.62), d(0.02, 0.26, 0.52), 0.0, black);
    for x in [-1.0, 1.0] {
        s.bx(d(hw - 0.08, y + x * 0.122, 0.62), d(0.16, 0.012, 0.50), 0.0, black);
    }
    for z in [0.40, 0.66] {
        s.bx(d(hw - 0.075, y, z), d(0.15, 0.232, 0.026), 0.006, zinc());
        for i in 0..4 {
            s.bx(d(hw - 0.02 - 0.035 * i as f64, y, z + 0.016), d(0.012, 0.20, 0.006), 0.0, black);
        }
    }
    // a grab rail behind the door
    let p = d(hw + 0.03, sh.yf + 1.47, 1.35);
    s.rod(&[p + d(-0.03, 0.0, 0.0), p, p + d(0.0, 0.0, 0.75), p + d(-0.04, 0.0, 0.75)], 0.012, 6, black);
}

/// The pressed grille, round lamps and steel bumper of an older forward cab (the left half).
fn old_face(s: &mut Shop, sh: &Shell, us: &[f64], g: &dyn Fn(&At) -> f64) {
    let hw = sh.hw;
    let mouth: Vec<f64> = us.iter().copied().filter(|&u| u < 1.0).collect();
    sh.panel(s, &mouth, &grid(0.86, 1.24, 0.09), RAW, -0.03, GAP, &|a| g(&a) - 0.02);
    for i in 0..7 {
        let z = 0.915 + 0.045 * i as f64;
        let line: Vec<DVec3> = grid(0.0, 0.78, 0.39).into_iter().map(|x| sh.front(x, z, -0.006)).collect();
        s.strap(&line, d(0.0, 0.7, 0.7), 0.028, 0.006, aluminium());
    }
    // a bright frame round it
    let line: Vec<DVec3> = [(0.0, 1.225), (0.76, 1.225), (0.80, 1.19), (0.80, 0.91), (0.76, 0.875), (0.0, 0.875)].into_iter().map(|(x, z)| sh.front(x, z, 0.002)).collect();
    s.p.bar(&line, 0.009, 5, CHROME);
    // bumper: a channel of steel, ends turned back
    let (zb, y) = (0.62, sh.yf - 0.09);
    let white = enamel([0.78, 0.77, 0.72]);
    let line = [d(0.0, y, zb), d(hw - 0.22, y, zb), d(hw - 0.07, y + 0.05, zb), d(hw - 0.01, y + 0.20, zb), d(hw - 0.01, y + 0.42, zb)];
    let sec = [(-0.03, 0.135), (0.0, 0.125), (0.006, 0.0), (0.0, -0.125), (-0.03, -0.135)];
    let rows: Vec<Vec<DVec3>> = sec
        .iter()
        .map(|q| {
            (0..line.len())
                .map(|i| {
                    let e = (line[(i + 1).min(4)] - line[i.saturating_sub(1)]).normalize();
                    line[i] + d(e.y, -e.x, 0.0) * q.0 + d(0.0, 0.0, q.1)
                })
                .collect()
        })
        .collect();
    s.skin(&rows, false, Some(d(0.4, -1.0, 0.0)), white);
    s.bx(d(hw * 0.5, sh.yf + 0.06, zb - 0.02), d(hw, 0.05, 0.22), 0.0, GAP);
    s.lamp(d(hw - 0.33, y - 0.012, zb + 0.005), -DVec3::Y, 0.088, CHROME);
    s.marker(d(hw - 0.155, y + 0.012, zb), d(0.35, -1.0, 0.0).normalize(), (0.055, 0.10), [0.9, 0.42, 0.05]);
    // a step under the door
    s.bx(d(hw - 0.12, sh.yf + 0.46, 0.50), d(0.22, 0.34, 0.03), 0.006, zinc());
    s.strap(&[d(hw - 0.06, sh.yf + 0.34, 0.74), d(hw - 0.06, sh.yf + 0.34, 0.50)], DVec3::Y, 0.05, 0.01, frame());
    s.strap(&[d(hw - 0.06, sh.yf + 0.58, 0.74), d(hw - 0.06, sh.yf + 0.58, 0.50)], DVec3::Y, 0.05, 0.01, frame());
    // grab handle by the door
    let p = d(hw + 0.03, sh.yf + 1.24, 1.05);
    s.rod(&[p + d(-0.03, 0.0, 0.0), p, p + d(0.0, 0.0, 0.5), p + d(-0.03, 0.0, 0.5)], 0.010, 5, CHROME);
}

/// A bonneted lorry's front: radiator, bonnet, wings, lamps and the cab behind. Twenties to fifties.
#[allow(clippy::too_many_arguments)]
pub(super) fn bonneted(s: &mut Shop, w: f64, yf: f64, axle: f64, r: f64, top: f64, right_hand: bool) -> Shell {
    let hw = (w * 0.5 - 0.09).min(1.0);
    let y0 = yf + 0.16;
    let cowl = axle + 0.98;
    let sh = Shell {
        hw, yf: cowl, yr: cowl + 1.32, z0: 0.74, z1: top, rf: 0.17, rr: 0.15, bow: 0.05, rt: 0.17, dome: 0.05,
        lean: vec![(0.7, 0.0), (1.60, 0.0), (2.3, 0.10), (top, 0.14)],
        tuck: vec![(1.0, 0.03), (1.5, 0.0), (1.8, 0.01), (2.4, 0.07)],
    };
    let (waist, head) = (1.62, top - 0.28);
    let blackpaint = Mat { col: [0.012, 0.012, 0.013, 0.0], ..PAINT };
    let (d0, d1) = (sh.yf + 0.20, sh.yf + 1.06);
    let screen = move |a: &At| both(a.u - (hw - 0.14), (a.p.z - head).max(waist + 0.04 - a.p.z), 0.05);
    let door = move |a: &At| if a.p.x < hw * 0.6 || a.p.y < cowl + 0.08 { 1.0 } else { slab(a.p.y, a.p.z, ((d0 + d1) * 0.5, (0.86 + head + 0.09) * 0.5), ((d1 - d0) * 0.5, (head + 0.09 - 0.86) * 0.5), 0.07) };
    let pane = move |a: &At| if a.p.x < hw * 0.6 || a.p.y < cowl + 0.08 { 1.0 } else { slab(a.p.y, a.p.z, ((d0 + d1) * 0.5, (waist + head) * 0.5), ((d1 - d0) * 0.5 - 0.08, (head - waist) * 0.5 - 0.01), 0.07) };
    let q = |y: f64| sh.side(y);
    let us = knots(&sh.rounds(1.15), &[(hw - 0.14, -0.05), (q(d0), 0.07), (q(d1), -0.07), (q(d0 + 0.08), 0.07), (q(d1 - 0.08), -0.07)]);
    let ks = [(waist + 0.04, 0.05), (head, -0.05), (0.86, 0.07), (head + 0.09, -0.07), (waist + 0.01, 0.07)];
    s.both(|s| {
        sh.panel(s, &us, &knots(&sh.ups(sh.z0, sh.z1, 0.12, true), &ks), FOLD, 0.0, PAINT, &|a| (-screen(&a)).max(-door(&a)));
        sh.roof(s, &us, PAINT);
        let side: Vec<f64> = us.iter().copied().filter(|&u| { let p = sh.base(u).0; p.x > hw * 0.9 && p.y > cowl + 0.08 && p.y < d1 + 0.15 }).collect();
        sh.panel(s, &side, &knots(&grid(0.84, head + 0.12, 0.11), &ks), FOLD, 0.002, PAINT, &|a| door(&a).max(-pane(&a)));
        let sv = knots(&grid(waist - 0.05, head + 0.05, 0.12), &ks);
        sh.panel(s, &us, &sv, RAW, -0.014, CLEAR, &|a| screen(&a) - 0.01);
        sh.panel(s, &us, &sv, RAW, 0.003, SEAL, &|a| { let q = screen(&a); (q - 0.018).max(-(q + 0.012)) });
        sh.panel(s, &side, &sv, RAW, -0.014, CLEAR, &|a| pane(&a) - 0.01);
        sh.panel(s, &side, &sv, RAW, -0.008, SEAL, &|a| { let q = pane(&a); (q - 0.012).max(-(q + 0.018)) });
        sh.panel(s, &side, &grid(0.86, head + 0.1, 0.4), RAW, -0.03, GAP, &|a| door(&a).abs() - 0.06);
        for z in [1.0, 1.32, 1.75] {
            s.rod(&[d(hw + 0.008 - curve(&sh.tuck, z), d0, z - 0.05), d(hw + 0.008 - curve(&sh.tuck, z), d0, z + 0.05)], 0.015, 6, PAINT);
        }
        s.rod(&[d(hw + 0.004, d1 - 0.07, 1.46), d(hw + 0.045, d1 - 0.07, 1.46), d(hw + 0.045, d1 - 0.20, 1.455)], 0.011, 6, CHROME);
        // a swage along the waist, a gutter over the door
        let q: Vec<DVec3> = us.iter().filter(|&&u| { let p = sh.base(u).0; p.y > cowl + 0.05 && p.x > hw * 0.8 }).map(|&u| sh.at(u, 1.53) + d(0.002, 0.0, 0.0)).collect();
        s.p.bar(&q, 0.010, 5, blackpaint);
        let q: Vec<DVec3> = grid(d0 - 0.025, d1 + 0.09, 0.2).into_iter().map(|y| d(hw - curve(&sh.tuck, head + 0.12) + 0.008, y, head + 0.125)).collect();
        s.p.bar(&q, 0.012, 5, PAINT);
        // mirror on a long arm
        mirror(s, d(hw + 0.20, cowl + 0.02, 1.86), d(0.085, 0.025, 0.12), &[d(hw - 0.03, cowl + 0.14, 1.70)], blackpaint);
    });
    s.bx(sh.front(0.0, (waist + head) * 0.5 + 0.02, 0.0), d(0.045, 0.02, head - waist - 0.02), 0.006, PAINT);
    for (a, b) in [(0.44, 0.10), (-0.10, -0.44)] {
        wiper(s, &sh, a, b, waist + 0.09, 0.03);
    }
    inside(s, &sh, 0.9, waist, right_hand, true);

    // bonnet: from a rounded radiator to the cowl
    let section = |t: f64| -> Vec<DVec3> {
        let y = mix(y0 + 0.10, cowl + 0.02, t);
        let (bw, zt) = (mix(0.33, 0.56, t.powf(0.85)), mix(1.42, 1.585, t));
        let zb = 0.86;
        let mut v = vec![d(bw * 1.02, y, zb), d(bw * 1.03, y, (zb + zt) * 0.5)];
        for i in 0..=5 {
            let a = FRAC_PI_2 * i as f64 / 5.0;
            let (c, e) = (a.cos().powf(0.62), a.sin().powf(0.8));
            v.push(d(bw * c, y, zt - 0.27 + 0.27 * e));
        }
        v
    };
    s.both(|s| {
        let rows: Vec<Vec<DVec3>> = grid(0.0, 1.0, 0.2).into_iter().map(section).collect();
        s.skin(&rows, false, Some(d(0.7, 0.0, 0.7)), PAINT);
        // louvres in its side, the hinge along the top edge
        for i in 0..13 {
            let t = 0.16 + 0.052 * i as f64;
            let (a, b) = (section(t), section(t + 0.02));
            let p = a[0].lerp(a[1], 0.45);
            let e = (b[0] - a[0]).normalize();
            s.p.lump(p + d(0.004, 0.0, 0.09), d(0.013, 0.012, 0.13), DMat3::from_cols(DVec3::X, e, DVec3::Z), 0.5, 2, PAINT, |q| DVec3::new(q.x * (1.0 + q.y / 0.012 * 0.7), q.y, q.z));
            s.bx(p + d(0.010, 0.013, 0.09), d(0.012, 0.004, 0.22), 0.0, GAP);
        }
        let h: Vec<DVec3> = grid(0.0, 1.0, 0.25).into_iter().map(|t| section(t)[4] + d(0.002, 0.0, 0.002)).collect();
        s.p.bar(&h, 0.007, 5, CHROME);
        for t in [0.12, 0.85] {
            // the catch
            let p = section(t)[0] + d(0.02, 0.0, 0.08);
            s.rod(&[p, p + d(0.0, 0.0, 0.11)], 0.009, 5, CHROME);
        }
    });
    s.rod(&[section(0.0)[7] + d(0.0, 0.0, 0.004), section(1.0)[7] + d(0.0, 0.0, 0.004)], 0.007, 5, CHROME);
    // the radiator: a bright shell round upright bars
    let shell = |k: f64, y: f64| -> Vec<DVec3> {
        let half: Vec<(f64, f64)> = vec![(0.0, 0.70), (0.29, 0.70), (0.345, 0.76), (0.37, 1.0), (0.37, 1.22), (0.33, 1.37), (0.22, 1.455), (0.09, 1.49), (0.0, 1.495)];
        let c = (0.0, 1.09);
        let f = |q: &(f64, f64), m: f64| d(m * q.0 * k, y, c.1 + (q.1 - c.1) * k);
        let mut v: Vec<DVec3> = half.iter().map(|q| f(q, 1.0)).collect();
        v.extend(half[1..8].iter().rev().map(|q| f(q, -1.0)));
        v
    };
    s.skin(&[shell(0.98, y0 + 0.13), shell(1.0, y0 + 0.02), shell(0.975, y0 - 0.012), shell(0.87, y0 - 0.014), shell(0.84, y0 + 0.012), shell(0.835, y0 + 0.05)], true, None, CHROME);
    s.lid(&shell(0.85, y0 + 0.045), -DVec3::Y, GAP);
    for i in 0..15 {
        let x = -0.285 + 0.57 * i as f64 / 14.0;
        let h = 1.38 - 1.1 * x.abs().powi(2) - if x.abs() > 0.26 { 0.03 } else { 0.0 };
        s.rod(&[d(x, y0 + 0.012, 0.76), d(x, y0 + 0.012, h)], 0.0065, 5, CHROME);
    }
    s.drum(d(0.0, y0 + 0.06, 1.49), d(0.0, y0 + 0.06, 1.545), &[(0.045, 0.0), (0.045, 0.7), (0.025, 1.0)], 12, CHROME);
    // wings: a long sweep over the wheel down to the running board
    s.both(|s| {
        let (xi, xo) = (0.40, w * 0.5);
        let line: Vec<(f64, f64)> = {
            let rr = r + 0.13;
            let mut v: Vec<(f64, f64)> = grid(-0.22, 2.05, 0.21).into_iter().map(|t: f64| (axle - rr * 1.04 * t.cos(), r + rr * t.sin())).collect();
            let (y, z) = v[v.len() - 1];
            v.push((mix(y, cowl + 0.18, 0.5), mix(z, 0.55, 0.62)));
            v.push((cowl + 0.18, 0.56));
            v
        };
        let n = line.len();
        for (lift, m, o) in [(0.0, blackpaint, 1.0), (-0.008, UNDER, -1.0)] {
            let rows: Vec<Vec<DVec3>> = (0..n)
                .map(|i| {
                    let (a, b) = (line[i.saturating_sub(1)], line[(i + 1).min(n - 1)]);
                    let l = (b.0 - a.0).hypot(b.1 - a.1);
                    let (ny, nz) = (-(b.1 - a.1) / l, (b.0 - a.0) / l);
                    [(xi, -0.03), (mix(xi, xo, 0.35), 0.012), (mix(xi, xo, 0.65), 0.012), (xo - 0.07, -0.015), (xo - 0.015, -0.055), (xo, -0.13)].into_iter().map(|(x, h)| d(x, line[i].0 + ny * (h + lift), line[i].1 + nz * (h + lift))).collect()
                })
                .collect();
            s.skin(&rows, false, Some(d(0.25, -0.1, 1.0) * o), m);
        }
        // running board
        s.bx(d(w * 0.5 - 0.17, mix(cowl + 0.16, sh.yr - 0.1, 0.5), 0.545), d(0.32, sh.yr - cowl - 0.24, 0.035), 0.008, dyed(PLASTIC, [0.1, 0.1, 0.1]));
        s.skin(&[vec![d(hw - 0.06, cowl, 0.55), d(hw - 0.06, sh.yr, 0.55)], vec![d(hw - 0.05, cowl, 0.78), d(hw - 0.05, sh.yr, 0.78)]], false, Some(DVec3::X), blackpaint);
        // the wing's inner side
        s.skin(&[vec![d(xi, y0 + 0.15, 0.72), d(xi, cowl, 0.72)], vec![d(xi, y0 + 0.15, 0.90), d(xi, cowl, 0.90)]], false, Some(DVec3::X), blackpaint);
        // lamps in deep shells on a bar between radiator and wing
        let c = d(0.545, y0 - 0.02, 1.13);
        s.lamp(c, -DVec3::Y, 0.105, CHROME);
        s.turn(c, DVec3::Y, 16, &[(0.108, -0.005), (0.108, 0.04), (0.092, 0.10), (0.06, 0.15), (0.001, 0.175)], blackpaint, (0.7, 0.7));
        s.rod(&[d(0.34, y0 + 0.05, 1.05), d(0.545, y0 + 0.05, 1.05)], 0.018, 6, blackpaint);
        s.lump(d(w * 0.5 - 0.12, axle - 0.12, r * 2.0 + 0.185), d(0.032, 0.05, 0.032), 0.8, 3, CHROME);
        // bumper irons
        s.strap(&[d(0.36, y0 + 0.3, 0.66), d(0.36, yf + 0.03, 0.60)], DVec3::X, 0.06, 0.014, blackpaint);
    });
    let bar: Vec<DVec3> = [(-1.0, 0.13), (-0.85, 0.02), (-0.4, 0.0), (0.0, -0.005), (0.4, 0.0), (0.85, 0.02), (1.0, 0.13)].into_iter().map(|(x, y)| d(x * (w * 0.5 - 0.02), yf + y, 0.60)).collect();
    s.strap(&bar, DVec3::Z, 0.13, 0.014, dyed(PLASTIC, [0.62, 0.61, 0.57]));
    s.plate(d(0.0, yf - 0.022, 0.60), -DVec3::Y, 0.42, 0.10);
    // starting handle's hole and cross member
    s.bx(d(0.0, y0 + 0.08, 0.66), d(0.8, 0.10, 0.12), 0.01, blackpaint);
    sh
}

/// The first motor lorries: a square bonnet behind a brass radiator, a bench under a canvas hood.
pub(super) fn veteran(s: &mut Shop, w: f64, yf: f64, axle: f64, r: f64, top: f64, right_hand: bool) -> f64 {
    let y0 = axle - 0.30;
    let y1 = axle + 0.72;
    let br = brass();
    let blackpaint = Mat { col: [0.012, 0.012, 0.013, 0.0], ..PAINT };
    let ir = iron();
    let _ = yf;
    // radiator: a tank above and below a honeycomb
    let sec = |k: f64, y: f64| -> Vec<DVec3> { [(-0.34, 0.80), (0.34, 0.80), (0.34, 1.40), (0.24, 1.47), (0.10, 1.50), (-0.10, 1.50), (-0.24, 1.47), (-0.34, 1.40)].into_iter().map(|(x, z): (f64, f64)| d(x * k, y, 1.15 + (z - 1.15) * k)).collect() };
    s.skin(&[sec(1.0, y0 + 0.14), sec(1.0, y0), sec(0.985, y0 - 0.012), sec(0.80, y0 - 0.012), sec(0.79, y0 + 0.02)], true, None, br);
    s.lid(&sec(0.8, y0 + 0.015), -DVec3::Y, grille_([0.10, 0.09, 0.08]));
    for i in 0..9 {
        let x = -0.24 + 0.06 * i as f64;
        s.bx(d(x, y0 + 0.008, 1.15), d(0.008, 0.01, 0.54), 0.0, dyed(PLASTIC, [0.2, 0.17, 0.12]));
    }
    s.drum(d(0.0, y0 + 0.07, 1.49), d(0.0, y0 + 0.07, 1.57), &[(0.055, 0.0), (0.055, 0.6), (0.03, 1.0)], 12, br);
    // bonnet with a flat top and slits
    let b = |y: f64, k: f64| -> Vec<DVec3> { [(-0.33, 0.84), (-0.33, 1.33), (-0.17, 1.45), (0.17, 1.45), (0.33, 1.33), (0.33, 0.84)].into_iter().map(|(x, z)| d(x * k, y, z + (k - 1.0) * 0.3)).collect() };
    s.skin(&[b(y0 + 0.13, 1.0), b(y1, 1.12)], false, Some(DVec3::Z), PAINT);
    s.both(|s| {
        for i in 0..8 {
            s.bx(d(0.348 + 0.004 * i as f64, y0 + 0.30 + 0.07 * i as f64, 1.10), d(0.012, 0.02, 0.26), 0.004, blackpaint);
        }
        for y in [y0 + 0.2, y1 - 0.1] {
            s.strap(&[d(0.352, y, 0.92), d(0.352, y, 1.30), d(0.18, y, 1.468)], DVec3::Y, 0.035, 0.006, plain([0.25, 0.15, 0.09], 0.6));
        }
        // flat wings on stays
        let rr = r + 0.09;
        let line: Vec<DVec3> = grid(0.35, 2.35, 0.25).into_iter().map(|t: f64| d(w * 0.5 - 0.16, axle - rr * t.cos(), r + rr * t.sin())).chain([d(w * 0.5 - 0.16, axle + rr + 0.18, 0.60)]).collect();
        s.strap(&line, DVec3::X, 0.27, 0.008, blackpaint);
        s.rod(&[d(w * 0.5 - 0.18, axle, r * 2.0 + 0.085), d(0.40, axle, 0.80)], 0.011, 5, ir);
        s.bx(d(w * 0.5 - 0.18, axle + rr + 0.60, 0.585), d(0.30, 0.86, 0.03), 0.006, wood([0.4, 0.31, 0.22]));
        // acetylene lamps on forks
        let c = d(0.50, y0 - 0.02, 1.12);
        s.lamp(c, -DVec3::Y, 0.095, br);
        s.turn(c, DVec3::Y, 16, &[(0.098, -0.005), (0.10, 0.03), (0.085, 0.09), (0.05, 0.12), (0.001, 0.125)], br, (0.7, 0.7));
        s.drum(c + d(0.0, 0.05, 0.08), c + d(0.0, 0.05, 0.17), &[(0.035, 0.0), (0.04, 0.5), (0.02, 1.0)], 10, br);
        s.rod(&[c - d(0.0, -0.04, 0.10), c - d(0.0, -0.04, 0.20), d(0.40, y0 + 0.05, 0.86)], 0.014, 6, ir);
        // the seat's side, the hood's posts
        s.bx(d(w * 0.40, y1 + 0.68, 1.23), d(0.03, 0.62, 0.62), 0.01, PAINT);
        s.rod(&[d(w * 0.43, y1 + 0.03, 0.80), d(w * 0.43, y1 + 0.03, top - 0.10)], 0.016, 6, ir);
    });
    // dash board, floor, seat
    s.bx(d(0.0, y1 + 0.01, 1.20), d(w * 0.84, 0.035, 0.78), 0.008, wood([0.36, 0.22, 0.13]));
    s.bx(d(0.0, y1 + 0.5, 0.84), d(w * 0.86, 1.0, 0.04), 0.005, wood([0.42, 0.33, 0.24]));
    s.bx(d(0.0, y1 + 0.70, 1.05), d(w * 0.80, 0.50, 0.40), 0.01, PAINT);
    let hide = plain([0.17, 0.11, 0.08], 0.5);
    s.lump(d(0.0, y1 + 0.70, 1.30), d(w * 0.40, 0.27, 0.075), 0.4, 6, hide);
    s.lump(d(0.0, y1 + 0.99, 1.58), d(w * 0.40, 0.07, 0.28), 0.4, 6, hide);
    s.bx(d(0.0, y1 + 1.06, 1.40), d(w * 0.84, 0.03, 0.95), 0.008, PAINT);
    // wheel on an upright column, brake levers outside
    let side = if right_hand { -1.0 } else { 1.0 };
    let c = d(side * 0.36, y1 + 0.38, 1.52);
    let ax = d(0.0, 0.5, 0.87);
    ring(&mut s.p, c, ax, 0.21, 0.014, 20, wood([0.3, 0.17, 0.1]));
    for t in [0.8, 2.37, 3.94, 5.5] {
        s.rod(&[c, c + (DVec3::X * f64::cos(t) + ax.cross(DVec3::X) * f64::sin(t)) * 0.21], 0.008, 5, br);
    }
    s.rod(&[c, c - ax * 0.72], 0.02, 6, br);
    for q in [0.0, 0.05] {
        s.rod(&[d(side * (w * 0.43 + q), y1 + 0.42, 0.75), d(side * (w * 0.43 + q), y1 + 0.30 - q, 1.35)], 0.012, 5, ir);
    }
    // the bulb horn
    s.lump(d(side * 0.62, y1 - 0.02, 1.62), d(0.05, 0.07, 0.05), 0.9, 3, plain([0.05, 0.05, 0.05], 0.6));
    s.turn(d(side * 0.62, y1 - 0.08, 1.62), -DVec3::Y, 12, &[(0.012, 0.0), (0.018, 0.14), (0.05, 0.22)], br, (1.0, 0.0));
    // hood: canvas over three bows
    let m = plain([0.24, 0.22, 0.18], 0.95);
    let n = 8;
    let row = |y: f64, z: f64, o: f64| -> Vec<DVec3> { (0..=n).map(|i| { let u = i as f64 / n as f64 * 2.0 - 1.0; d(u * w * 0.46, y, z - 0.14 * u.powi(4) - o) }).collect() };
    for (o, up) in [(0.0, 1.0), (0.012, -1.0)] {
        s.skin(&[row(y1 - 0.12, top - 0.16, o), row(y1 - 0.04, top - 0.07, o), row(y1 + 0.30, top - 0.035, o), row(y1 + 0.60, top, o), row(y1 + 0.95, top - 0.02, o), row(y1 + 1.10, top - 0.05, o)], false, Some(d(0.0, 0.0, up)), m);
        s.skin(&[row(y1 + 1.10, top - 0.05, o), row(y1 + 1.12, top - 0.5, o), row(y1 + 1.10, 1.8, o)], false, Some(d(0.0, up, 0.0)), m);
    }
    s.both(|s| s.rod(&[d(w * 0.42, y1 + 1.07, 1.75), d(w * 0.42, y1 + 1.07, top - 0.17)], 0.014, 5, ir));
    y1 + 1.16
}

/// The wheels of a veteran: ten wooden spokes in a steel rim with a solid rubber tyre.
pub(super) fn solid_wheel(s: &mut Shop, c: DVec3, out: DVec3, r: f64, hw: f64, m: Mat) {
    let rub = dyed(TREAD, [0.17, 0.165, 0.16]);
    let ri = r - 0.075;
    s.turn(c, out, 24, &[(ri, hw * 0.92), (r - 0.022, hw), (r, hw * 0.72), (r, -hw * 0.72), (r - 0.022, -hw), (ri, -hw * 0.92)], rub, (1.0, 0.0));
    s.turn(c, out, 24, &[(ri + 0.004, hw * 0.94), (ri - 0.02, hw * 0.94), (ri - 0.022, -hw * 0.94), (ri + 0.004, -hw * 0.94)], m, (-1.0, 0.0));
    s.turn(c, out, 20, &[(ri - 0.02, hw * 0.7), (ri - 0.09, hw * 0.55), (ri - 0.09, -hw * 0.55), (ri - 0.02, -hw * 0.7)], m, (-1.0, 0.0));
    s.turn(c, out, 20, &[(ri - 0.02, hw * 0.7), (ri - 0.09, hw * 0.55)], m, (0.0, 1.0));
    let side = out.cross(DVec3::Z);
    for k in 0..10 {
        let t = TAU * k as f64 / 10.0;
        let (e, q) = (DVec3::Z * t.cos() + side * t.sin(), side * t.cos() - DVec3::Z * t.sin());
        let rows: Vec<Vec<DVec3>> = [(0.09, 0.034, 0.030), (0.2, 0.030, 0.026), (ri - 0.08, 0.036, 0.032)].into_iter().map(|(q0, a, b)| (0..5).map(|j| TAU * j as f64 / 5.0).map(|a0| c + e * q0 + out * a0.cos() * a + q * a0.sin() * b).collect()).collect();
        s.skin(&rows, true, None, m);
        s.stud(c + e * 0.11 + out * 0.047, out, 0.012, bright([0.5, 0.5, 0.5], 0.4));
    }
    s.turn(c, out, 14, &[(0.15, 0.030), (0.145, 0.045), (0.085, 0.048), (0.08, 0.11), (0.05, 0.13), (0.001, 0.135)], dyed(PLASTIC, [0.16, 0.15, 0.14]), (0.7, 0.7));
    s.disc(c + out * 0.136, out, 0.045, 12, brass());
}
