//! A saloon of about 1930: an upright body on a chassis, a bonnet with louvres behind a chromed radiator, wings of their
//! own over wire wheels, running boards between them, the spare wheel on the tail. And the delivery van on the same
//! chassis: a square body with two doors at the back, the spare wheel in the wing. Made for the car's left and mirrored;
//! in the car's frame: +x left, +y back, +z up.

use super::coach::{cup, curve, dome, mix, ring, smooth};
use super::frame::{BUMPER_F, BUMPER_R, HOOD, LAMPS, PANES, ROOF, SHELL};
use super::look::Look;
use super::piece::*;
use super::sheet::*;
use super::{fitout, rims};
use glam::{DMat3, DVec2, DVec3};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// Wings and chassis: always black.
const ENAMEL: Mat = car([0.007, 0.007, 0.008], finish::GLOSS);
/// Parcels and boards.
const CARDBOARD: Mat = car([0.30, 0.20, 0.11], finish::LEATHER);
/// The leathercloth let into the roof.
const CLOTH: Mat = car([0.016, 0.016, 0.017], finish::LEATHER);

/// Lengthwise places: radiator, end of the bonnet, windscreen, where the tail begins to round, its end.
const RAD: f64 = -1.44;
const COWL: f64 = -0.66;
const SCREEN: f64 = -0.40;
const TURN: f64 = 0.55;
const TAIL: f64 = 1.36;
/// The body's lower edge; the doors are cut at these places.
const SILL: f64 = 0.44;
const DOORS: [f64; 3] = [-0.36, 0.40, 1.07];
/// Half the bonnet's width at the radiator and the body's at its widest.
const NARROW: f64 = 0.27;
const WIDE: f64 = 0.64;
/// How wide the roof's edge turns over.
const RAIL: f64 = 0.10;
/// The wings, from the chassis to their outer edge.
const WING: (f64, f64) = (0.47, 0.825);

struct Car {
    l: Look,
    /// a delivery van
    van: bool,
    r: f64,
    coarse: f64,
    /// round the body from the windscreen's post to the middle of the tail: the line by equal steps
    line: Vec<DVec2>,
    len: f64,
}

impl Car {
    fn new(l: Look, van: bool, r: f64, coarse: f64) -> Car {
        let raw: Vec<DVec2> = (0..=4000)
            .map(|i| {
                let t = i as f64 / 4000.0;
                if t < 0.4 {
                    let y = mix(SCREEN, TURN, t / 0.4);
                    DVec2::new(curve(&[(SCREEN, WIDE - 0.05), (0.0, WIDE - 0.008), (TURN, WIDE)], y), y)
                } else {
                    // a squarish quarter
                    let a = (t - 0.4) / 0.6 * FRAC_PI_2;
                    let e = if van { 0.17 } else { 0.52 };
                    DVec2::new(WIDE * a.cos().max(0.0).powf(e), TURN + (TAIL - TURN) * a.sin().powf(e))
                }
            })
            .collect();
        let mut way = vec![0.0];
        for w in raw.windows(2) {
            way.push(way[way.len() - 1] + w[0].distance(w[1]));
        }
        let len = way[way.len() - 1];
        let mut j = 0;
        let line = (0..=1500)
            .map(|i| {
                let want = len * i as f64 / 1500.0;
                while j + 2 < raw.len() && way[j + 1] < want {
                    j += 1;
                }
                raw[j].lerp(raw[j + 1], ((want - way[j]) / (way[j + 1] - way[j]).max(1e-12)).clamp(0.0, 1.0))
            })
            .collect();
        Car { l, van, r, coarse, line, len }
    }
    /// Where the side doors are cut.
    fn doors(&self) -> &'static [f64] {
        if self.van { &DOORS[..2] } else { &DOORS }
    }
    fn near(&self) -> bool {
        self.coarse < 1.6
    }
    /// From some way off the walls are whole, with joints and panes laid on: a coarse cut would tear their corners.
    fn plain(&self) -> bool {
        self.coarse > 3.0
    }
    fn far(&self) -> bool {
        self.coarse > 4.5
    }
    fn step(&self, s: f64) -> f64 {
        s * self.coarse
    }
    /// A point of the line round the body and the way out there; beyond the tail's middle the other half goes on.
    fn round(&self, s: f64) -> (DVec2, DVec2) {
        let (s, sign) = if s > self.len { (2.0 * self.len - s, -1.0) } else { (s, 1.0) };
        let n = self.line.len() - 1;
        let k = s / self.len * n as f64;
        let i = (k.max(0.0) as usize).min(n - 1);
        let p = self.line[i].lerp(self.line[i + 1], k - i as f64);
        let (a, b) = (self.line[i.saturating_sub(12)], self.line[(i + 13).min(n)]);
        let d = b - a;
        let o = DVec2::new(d.y, -d.x).normalize_or(DVec2::X);
        // (straight back at the very end)
        let o = if s > self.len - 0.03 { o.lerp(DVec2::Y, smooth(self.len - 0.03, self.len, s)).normalize() } else { o };
        (DVec2::new(p.x * sign, p.y), DVec2::new(o.x * sign, o.y))
    }
    fn s_at(&self, y: f64) -> f64 {
        let i = self.line.partition_point(|p| p.y < y);
        i as f64 / (self.line.len() - 1) as f64 * self.len
    }
    fn belt(&self) -> f64 {
        self.l.belt
    }
    fn roof(&self, x: f64, y: f64) -> f64 {
        // (rolled down over the windscreen)
        self.l.top - 0.085 * (x / WIDE).powi(2) - 0.035 * ((y - 0.45) / 0.9).powi(2) - 0.045 * ((SCREEN + 0.16 - y) / 0.16).max(0.0).powi(2)
    }
    /// The body's wall and its turn into the roof: `s` round it, `v` 0 at the sill, 1 at the eaves, 2 at the turn's end.
    fn wall(&self, s: f64, v: f64) -> DVec3 {
        let (p, o) = self.round(s);
        let eaves = self.l.top - 0.20;
        let inset = |z: f64| curve(&[(SILL, 0.022), (0.62, 0.004), (0.85, 0.0), (self.belt(), 0.010), (eaves, 0.042)], z);
        if v <= 1.0 {
            let z = mix(SILL, eaves, v);
            return (p - o * inset(z)).extend(z);
        }
        let t = v - 1.0;
        let a = (p - o * inset(eaves)).extend(eaves);
        let q = p - o * (inset(eaves) + RAIL);
        let c = q.extend(self.roof(q.x, q.y));
        let b = (p - o * (inset(eaves) + 0.012)).extend(c.z + 0.004);
        a * (1.0 - t).powi(2) + b * (2.0 * t * (1.0 - t)) + c * (t * t)
    }
    fn v_at(&self, z: f64) -> f64 {
        (z - SILL) / (self.l.top - 0.20 - SILL)
    }
    /// The bonnet and the scuttle: `t` 0 on the middle line, 1 at the lower edge of the side.
    fn bonnet(&self, y: f64, t: f64) -> DVec3 {
        let k = ((y - RAD) / (SCREEN - RAD)).clamp(0.0, 1.0);
        let w = mix(NARROW, WIDE - 0.055, k.powf(1.12));
        let top = mix(1.035, self.belt() + 0.055, k.powf(0.9));
        let shoulder = mix(0.80, 0.93, k);
        let low = mix(0.56, SILL, smooth(0.55, 0.8, k));
        const E: f64 = 2.0 / 2.7;
        if t < 0.6 {
            let a = t / 0.6 * FRAC_PI_2;
            DVec3::new(w * a.sin().powf(E), y, shoulder + (top - shoulder) * a.cos().max(0.0).powf(E))
        } else {
            DVec3::new(w - 0.012 * ((t - 0.6) / 0.4).powi(2), y, mix(shoulder, low, (t - 0.6) / 0.4))
        }
    }

    // ------------------------------------------------------------ openings

    /// Metres outside a side window: in the front door, in the rear door, behind it.
    fn side_window(&self, a: &At) -> f64 {
        let (lo, hi) = (self.belt() + 0.05, self.l.top - 0.235);
        let one = |y0: f64, y1: f64| slab(a.p.y, a.p.z, ((y0 + y1) * 0.5, (lo + hi) * 0.5), ((y1 - y0) * 0.5, (hi - lo) * 0.5), 0.045);
        let front = one(DOORS[0] + 0.05, DOORS[1] - 0.05);
        if self.van { front } else { front.min(one(DOORS[1] + 0.05, DOORS[2] - 0.06)) }
    }
    fn rear_window(&self, a: &At) -> f64 {
        if self.van {
            // (one in each door)
            return slab((self.len - a.u).abs(), a.p.z, (0.27, self.belt() + 0.27), (0.16, 0.13), 0.035);
        }
        slab((self.len - a.u).abs(), a.p.z, (0.0, self.belt() + 0.23), (0.27, 0.115), 0.06)
    }
    fn from_arch(&self, a: &At) -> f64 {
        // (the tail between the wheels is whole)
        ((a.p.y - self.l.axle_r).hypot(a.p.z - self.r) - (self.r + 0.06)).max(WING.0 - a.p.x.abs())
    }

    // ------------------------------------------------------------ parts

    #[allow(clippy::too_many_arguments)]
    fn cut(&self, p: &mut Piece, s: (f64, f64), v: (f64, f64), step: (f64, f64), edge: Edge, lift: f64, m: Mat, inside: impl Fn(At) -> f64) {
        let edge = if self.coarse < 2.0 { edge } else { Edge { gap: if self.far() { 0.0 } else { edge.gap + edge.roll }, roll: 0.0, depth: edge.depth.min(0.0) } };
        let flip = if edge.depth < 0.0 { -1.0 } else { 1.0 };
        let mut vs = grid(v.0, v.1.min(1.0), self.step(step.1));
        if v.1 > 1.0 {
            vs.extend(grid(1.0, v.1, if self.near() { 0.2 } else { 0.5 }).into_iter().skip(1));
        }
        let out = |q: DVec3| DVec3::new(q.x, (q.y - 0.4).max(0.0) * 0.8, if q.z > self.l.top - 0.2 { 0.4 } else { 0.0 }) * flip;
        Panel { us: &grid(s.0, s.1, self.step(step.0)), vs: &vs, surf: &|s, v| self.wall(s, v), out: &out, inside: &inside, edge, lift, mat: m, uv: &|a| [(a.p.y + a.u * 0.3) as f32, a.p.z as f32] }.cut(p);
    }

    /// The tub under the waistline, on the shell.
    fn tub(&self) -> Piece {
        let mut b = Piece::new("body", &[SHELL]);
        let l = &self.l;
        let top = self.v_at(self.belt());
        let g = (0.035, 0.05);
        let deep = Edge { depth: 0.03, ..STEEL };
        if self.plain() {
            self.cut(&mut b, (0.0, self.len), (0.0, top), if self.far() { (0.018, 0.03) } else { (0.035, 0.045) }, RAW, 0.0, PAINT, |a| -self.from_arch(&a));
        }
        for w in self.doors().windows(2).filter(|_| !self.plain()) {
            self.cut(&mut b, (self.s_at(w[0]) - 0.03, self.s_at(w[1]) + 0.03), (0.0, top), g, deep, 0.0, PAINT, |a| {
                both(both(w[0] - a.p.y, a.p.y - w[1], 0.0), SILL + 0.03 - a.p.z, 0.03).max(-self.from_arch(&a))
            });
        }
        if self.plain() && !self.far() {
            for &y in self.doors() {
                let s = self.s_at(y);
                self.cut(&mut b, (s - 0.004, s + 0.004), (0.03, top), (0.01, 0.05), RAW, 0.002, GAP, |a| -self.from_arch(&a));
            }
        }
        if !self.plain() {
            let last = self.doors()[self.doors().len() - 1];
            self.cut(&mut b, (0.0, self.s_at(DOORS[0]) + 0.03), (0.0, top), g, STEEL, 0.0, PAINT, |a| a.p.y - DOORS[0]);
            self.cut(&mut b, (self.s_at(last) - 0.03, self.len), (0.0, top), g, STEEL, 0.0, PAINT, |a| (last - a.p.y).max(-self.from_arch(&a)));
            self.cut(&mut b, (0.0, self.s_at(last)), (0.0, 0.05), g, RAW, 0.0, PAINT, |a| -self.from_arch(&a));
            // dark behind the joints
            self.cut(&mut b, (0.0, self.len), (0.0, top), (0.12, 0.1), RAW, -0.022, if self.near() { GAP } else { SHUT }, |a| -self.from_arch(&a) - 0.01);
        }
        // the scuttle between bonnet and windscreen
        let (us, ts) = (grid(COWL, SCREEN + 0.012, self.step(0.07)), self.arc());
        Panel { us: &us, vs: &ts, surf: &|y, t| self.bonnet(y, t), out: &|q| DVec3::new(q.x, 0.0, (q.z - 0.7).max(0.0)), inside: &|a| COWL - a.p.y, edge: if self.near() { STEEL } else { RAW }, lift: 0.0, mat: PAINT, uv: &|a| [a.p.y as f32, a.p.z as f32] }.cut(&mut b);
        // the bead round the waist
        let bead: Vec<DVec3> = grid(0.0, self.len, self.step(0.05)).into_iter().map(|s| self.wall(s, top) + self.round(s).1.extend(0.0) * 0.002).collect();
        b.bar(&bead, 0.012, if self.near() { 8 } else { 4 }, PAINT);
        if self.near() {
            let line: Vec<DVec3> = grid(0.0, self.len, 0.06).into_iter().map(|s| self.wall(s, top) + self.round(s).1.extend(0.0) * 0.013).collect();
            b.bar(&line, 0.0022, 4, car([0.62, 0.55, 0.40], finish::GLOSS));
        }
        // under it: floor, frame rails, axles
        b.sheet(&[0.0, 0.5, 1.0], &grid(RAD + 0.05, TAIL - 0.12, self.step(0.2)), -DVec3::Z, UNDER, |u, y| DVec3::new(u * if y < COWL { 0.27 } else { 0.52 }, y, SILL + 0.012));
        for (y0, y1, x) in [(RAD - 0.30, TAIL + 0.28, 0.36)] {
            b.lump(DVec3::new(x, (y0 + y1) * 0.5, SILL - 0.03), DVec3::new(0.028, (y1 - y0) * 0.5, 0.05), DMat3::IDENTITY, 0.08, 3, ENAMEL, |q| q);
        }
        if !self.far() {
            for y in [l.axle_f, l.axle_r] {
                b.bar(&[DVec3::new(0.0, y, self.r - 0.05), DVec3::new(0.40, y, self.r - 0.05), DVec3::new(0.62, y, self.r)], 0.03, 6, ENAMEL);
            }
            b.lump(DVec3::new(0.0, l.axle_r, self.r - 0.03), DVec3::new(0.14, 0.14, 0.13), DMat3::IDENTITY, 0.8, 4, ENAMEL, |q| q);
        }
        self.wings(&mut b);
        if self.van && !self.far() {
            self.back_doors(&mut b);
        }
        if self.near() {
            // handles, hinges
            for y in [DOORS[1] - 0.075, DOORS[1] + 0.075].into_iter().take(if self.van { 1 } else { 2 }) {
                let p = self.wall(self.s_at(y), self.v_at(self.belt() - 0.10));
                let d = if y < DOORS[1] { -1.0 } else { 1.0 };
                b.bar(&[p, p + DVec3::X * 0.032, p + DVec3::new(0.036, d * 0.05, 0.0), p + DVec3::new(0.030, d * 0.10, -0.004)], 0.007, 7, CHROME);
                dome(&mut b, p + DVec3::X * 0.001, DVec3::X, 0.017, 0.004, 12, CHROME);
            }
            for y in [DOORS[0], DOORS[2]].into_iter().take(if self.van { 1 } else { 2 }) {
                for z in [0.62, 0.95] {
                    let p = self.wall(self.s_at(y), self.v_at(z));
                    b.bar(&[p - DVec3::Z * 0.035, p + DVec3::Z * 0.035], 0.008, 7, PAINT);
                }
            }
        }
        b
    }

    /// Joints, hinges and the handle of the van's back doors, and the moulding round the panel on its side.
    fn back_doors(&self, b: &mut Piece) {
        let half = 0.50;
        let (lo, hi) = (self.v_at(SILL + 0.05), self.v_at(self.l.top - 0.215));
        for s in [self.len - half, self.len - 0.002] {
            self.cut(b, (s - 0.003, (s + 0.003).min(self.len)), (lo, hi), (0.01, 0.1), RAW, 0.0014, GAP, |_| -1.0);
        }
        for v in [lo, hi] {
            self.cut(b, (self.len - half, self.len), (v - 0.004, v + 0.004), (0.1, 0.01), RAW, 0.0014, GAP, |_| -1.0);
        }
        let on = |y: f64, z: f64, out: f64| {
            let s = self.s_at(y);
            self.wall(s, self.v_at(z)) + self.round(s).1.extend(0.0) * out
        };
        let (y0, y1, z0, z1) = (DOORS[1] + 0.10, TAIL - 0.17, self.belt() + 0.07, self.l.top - 0.27);
        let mut frame: Vec<DVec3> = grid(y0, y1, 0.1).into_iter().map(|y| on(y, z0, 0.002)).collect();
        frame.extend(grid(y0, y1, 0.1).into_iter().rev().map(|y| on(y, z1, 0.002)));
        frame.push(on(y0, z0, 0.002));
        b.bar(&frame, 0.006, if self.near() { 6 } else { 4 }, PAINT);
        if self.near() {
            let at = |x: f64, z: f64| self.wall(self.len - x, self.v_at(z));
            for z in [0.62, 1.02, 1.50] {
                let p = at(half, z);
                b.bar(&[p - DVec3::Z * 0.04, p + DVec3::Z * 0.04], 0.010, 7, PAINT);
                b.bar(&[p, at(half - 0.13, z) + DVec3::Y * 0.003], 0.007, 6, PAINT);
            }
            let p = at(0.07, self.belt() - 0.02);
            b.bar(&[p, p + DVec3::Y * 0.035, p + DVec3::new(-0.05, 0.040, 0.0), p + DVec3::new(-0.13, 0.036, -0.004)], 0.008, 7, CHROME);
            dome(b, p + DVec3::Y * 0.001, DVec3::Y, 0.020, 0.005, 12, CHROME);
        }
    }

    /// The angles across the bonnet.
    fn arc(&self) -> Vec<f64> {
        let mut t = grid(0.0, 0.6, if self.near() { 0.05 } else if self.far() { 0.2 } else { 0.1 });
        t.extend(grid(0.6, 1.0, if self.near() { 0.1 } else { 0.4 }).into_iter().skip(1));
        t
    }

    fn hood(&self) -> Piece {
        let mut h = Piece::new("bonnet", &[HOOD]);
        let (us, ts) = (grid(RAD + 0.04, COWL, self.step(0.06)), self.arc());
        Panel { us: &us, vs: &ts, surf: &|y, t| self.bonnet(y, t), out: &|q| DVec3::new(q.x, 0.0, (q.z - 0.7).max(0.0)), inside: &|a| if self.coarse < 2.0 { (a.p.y - COWL).max(0.57 - a.p.z) } else { -1.0 }, edge: if self.near() { STEEL } else { RAW }, lift: 0.0, mat: PAINT, uv: &|a| [a.p.y as f32, a.p.z as f32] }.cut(&mut h);
        if self.far() {
            return h;
        }
        // hinges along the middle and the shoulder
        for (t, r) in [(0.0, 0.007), (0.62, 0.006)] {
            let line: Vec<DVec3> = grid(RAD + 0.045, COWL - 0.004, 0.1).into_iter().map(|y| self.bonnet(y, t) + if t == 0.0 { DVec3::Z } else { DVec3::X } * 0.001).collect();
            h.bar(&line, r, 6, if t == 0.0 { CHROME } else { PAINT });
        }
        // louvres
        let n = if self.near() { 17 } else { 9 };
        for i in 0..if self.plain() { 0 } else { n } {
            let y = mix(RAD + 0.17, COWL - 0.12, i as f64 / (n - 1) as f64);
            let p = self.bonnet(y, 0.80);
            let lean = DMat3::from_rotation_z(-0.16);
            if self.near() {
                h.lump(p + DVec3::new(0.001, 0.0, 0.0), DVec3::new(0.0095, 0.0115, 0.062), lean, 0.45, 4, PAINT, |q| DVec3::new(q.x * (0.5 + 0.5 * (q.y / 0.0115)), q.y, q.z));
            }
            h.lump(p + DVec3::new(-0.001, 0.013, 0.0), DVec3::new(0.005, 0.0045, 0.054), lean, 0.3, 1, GAP, |q| q);
        }
        let p = self.bonnet(mix(RAD, COWL, 0.5), 0.965);
        h.bar(&[p + DVec3::Y * -0.05 + DVec3::X * 0.004, p + DVec3::X * 0.020, p + DVec3::Y * 0.05 + DVec3::X * 0.004], 0.006, 6, CHROME);
        h
    }

    /// The radiator: a chromed shell round a honeycomb, its cap.
    fn radiator(&self, p: &mut Piece) {
        let front = RAD - 0.055;
        let ts = self.arc();
        let shape = |t: f64, d: f64| {
            let q = self.bonnet(RAD, t);
            // (drawn in towards the middle)
            let k = if t < 0.6 { t / 0.6 } else { 1.0 };
            DVec3::new((q.x + 0.008 - d * k.min(1.0)).max(0.0), 0.0, q.z + 0.008 - d * (1.0 - k * k * 0.9) + if t > 0.6 { d * 0.6 * (t - 0.6) / 0.4 } else { 0.0 })
        };
        let rows = [(0.0, RAD + 0.05), (0.0, front + 0.012), (0.004, front + 0.003), (0.012, front), (0.034, front + 0.002), (0.040, front + 0.010), (0.041, front + 0.03)];
        let ks: Vec<f64> = if self.far() { vec![0.0, 3.0, 5.0] } else { (0..7).map(f64::from).collect() };
        let mid = DVec3::new(0.0, RAD, 0.8);
        p.sheet_by(&ts, &ks, |q| DVec3::new(q.x, 0.0, q.z - 0.8).normalize_or(DVec3::Z) - DVec3::Y * if q.y < front + 0.02 { 2.0 } else { 0.0 } - (q - mid) * 0.0, CHROME, |t, k| {
            let (d, y) = rows[(k.round().max(0.0) as usize).min(6)];
            let q = shape(t.clamp(0.0, 1.0), d);
            DVec3::new(q.x, y + (k - k.round()) * 1e-3, q.z)
        });
        p.sheet(&grid(0.0, 1.0, 0.25), &ts, -DVec3::Y, RADIATOR, |u, t| {
            let q = shape(t, 0.036);
            DVec3::new(q.x * u, front + 0.018, q.z)
        });
        // its foot, the cap with a thermometer, the badge
        p.lump(DVec3::new(0.0, front + 0.05, 0.56), DVec3::new(NARROW + 0.006, 0.055, 0.018), DMat3::IDENTITY, 0.15, 3, CHROME, |q| q);
        if self.plain() {
            return;
        }
        let c = DVec3::new(0.0, RAD - 0.01, 1.045);
        p.lump(c, DVec3::new(0.030, 0.030, 0.014), DMat3::IDENTITY, 0.6, 4, CHROME, |q| q);
        ring(p, c + DVec3::Z * 0.048, DVec3::Y, 0.026, 0.006, 16, CHROME);
        dome(p, c + DVec3::new(0.0, -0.002, 0.048), -DVec3::Y, 0.024, 0.003, 14, PLATE);
        p.lump(DVec3::new(0.0, front - 0.001, 0.985), DVec3::new(0.034, 0.005, 0.018), DMat3::IDENTITY, 0.9, 5, car([0.02, 0.05, 0.16], finish::GLOSS), |q| q);
    }

    /// The middle line of the wings and the running board, seen from the side, and the way up from it.
    fn sweep(&self, front: bool, t: f64) -> (DVec2, DVec2) {
        let (ra, z) = (self.r + 0.075, self.r + 0.01);
        let at = |t: f64| {
            if front {
                let c = self.l.axle_f;
                if t < 0.62 {
                    // round the wheel, a little further forward than a circle
                    let a = mix(0.0, 0.60, t / 0.62) * PI;
                    DVec2::new(c - ra * a.cos() * if a < FRAC_PI_2 { 1.13 } else { 1.0 }, z + ra * a.sin())
                } else {
                    // down to the running board in a long sweep
                    let k = (t - 0.62) / 0.38;
                    let a = 0.60 * PI;
                    let p = DVec2::new(c - ra * a.cos(), z + ra * a.sin());
                    let d = DVec2::new(a.sin(), a.cos());
                    let e = DVec2::new(-0.60, BOARD);
                    let q = p + d * 0.30;
                    let r = e - DVec2::X * 0.22;
                    p * (1.0 - k).powi(3) + q * (3.0 * k * (1.0 - k).powi(2)) + r * (3.0 * k * k * (1.0 - k)) + e * k.powi(3)
                }
            } else {
                let c = self.l.axle_r;
                let a = mix(0.02, 0.98, t) * PI;
                DVec2::new(c - ra * a.cos() * if a > FRAC_PI_2 { 1.14 } else { 1.0 }, z + ra * a.sin())
            }
        };
        let p = at(t);
        let d = at((t + 1e-3).min(1.0)) - at((t - 1e-3).max(0.0));
        (p, DVec2::new(-d.y, d.x).normalize_or(DVec2::Y))
    }
    fn wings(&self, b: &mut Piece) {
        let rows: &[f64] = if self.near() { &[0.0, 0.12, 0.3, 0.5, 0.68, 0.82, 0.92, 0.98, 1.0] } else if self.far() { &[0.0, 0.6, 1.0] } else { &[0.0, 0.4, 0.75, 1.0] };
        for front in [true, false] {
            let surf = |t: f64, v: f64, d: f64| {
                let (p, up) = self.sweep(front, t);
                // crowned, its outer edge turned down; narrower at the tip
                let end = if front { smooth(0.0, 0.16, t) } else { 1.0 - smooth(0.86, 1.0, t) };
                let flat = if front { smooth(0.72, 1.0, t) } else { 0.0 };
                let x = mix(WING.0, WING.1 - 0.03 * (1.0 - end), v.sin_out());
                let h = 0.045 * (1.0 - flat) * (1.0 - (2.0 * v - 0.75).powi(2) * 0.55) - 0.065 * v.powi(6) * (1.0 - flat) - d;
                let q = p + up * h;
                DVec3::new(x, q.x, q.y)
            };
            let us = grid(0.0, 1.0, if self.near() { 0.025 } else if self.far() { 0.14 } else if self.plain() { 0.09 } else { 0.06 });
            let mid = DVec2::new(if front { self.l.axle_f } else { self.l.axle_r }, 0.1);
            let away = move |q: DVec3| DVec3::new((q.x - 0.7) * 1.5, q.y - mid.x, q.z - mid.y);
            b.sheet_by(&us, rows, away, ENAMEL, |t, v| surf(t, v, 0.0));
            if !self.far() {
                b.sheet_by(&us, &[0.0, 0.5, 1.0], move |q| -away(q), UNDER, |t, v| surf(t, v * 0.985, 0.012));
                let edge: Vec<DVec3> = us.iter().map(|&t| surf(t, 1.0, 0.0)).collect();
                b.bar(&edge, 0.006, 5, ENAMEL);
                // the inner side, down to the chassis
                b.sheet(&us, &[0.0, 1.0], DVec3::X, ENAMEL, |t, v| {
                    let q = surf(t, 0.0, 0.0);
                    DVec3::new(q.x - 0.05 * v, q.y, mix(q.z, (SILL - 0.05).min(q.z), v))
                });
            }
        }
        // the running board, ribbed rubber in a bright edge
        let (y0, y1) = (-0.61, self.sweep(false, 0.0).0.x + 0.02);
        let (c, h) = (DVec3::new((WING.0 + WING.1) * 0.5, (y0 + y1) * 0.5, BOARD - 0.012), DVec3::new((WING.1 - WING.0) * 0.5, (y1 - y0) * 0.5, 0.016));
        b.lump(c, h, DMat3::IDENTITY, 0.08, 1, ENAMEL, |q| q);
        if !self.far() {
            let ribs = if self.near() { 13 } else { 3 };
            for i in 0..ribs {
                let x = mix(WING.0 + 0.07, WING.1 - 0.035, i as f64 / (ribs - 1) as f64);
                b.lump(DVec3::new(x, c.y, BOARD + 0.006), DVec3::new(0.007, h.y - 0.03, 0.004), DMat3::IDENTITY, 0.1, 1, SEAL, |q| q);
            }
            b.bar(&[DVec3::new(WING.1, y0 + 0.01, BOARD - 0.008), DVec3::new(WING.1, y1 - 0.01, BOARD - 0.008)], 0.009, 6, CHROME);
            b.sheet(&[y0, y1], &[0.0, 1.0], DVec3::X, ENAMEL, |y, v| DVec3::new(mix(WING.0, 0.60, v), y, mix(BOARD, SILL + 0.01, v)));
        }
    }

    /// Everything over the waistline: walls, roof, the windscreen's frame.
    fn cabin(&self) -> Piece {
        let mut c = Piece::new("cabin", &[SHELL, ROOF]);
        let lo = self.v_at(self.belt());
        let open = |a: &At| self.side_window(a).min(self.rear_window(a));
        self.cut(&mut c, (0.0, self.len), (lo, 2.0), (0.03, 0.035), Edge { gap: 0.0, roll: 0.004, depth: 0.03 }, 0.0, PAINT, |a| if self.plain() { -1.0 } else { -open(&a) });
        if !self.far() {
            // the doors' joints go on up
            for &y in self.doors() {
                let s = self.s_at(y);
                self.cut(&mut c, (s - 0.003, s + 0.003), (lo, self.v_at(self.l.top - 0.21)), (0.01, 0.1), RAW, 0.0012, GAP, |_| -1.0);
            }
            self.cut(&mut c, (0.0, self.len), (lo, 1.0), (0.02, 0.03), RAW, -0.012, SEAL, |a| open(&a).max(-(open(&a) + 0.014)));
            self.cut(&mut c, (0.0, self.len), (lo, 1.0), (0.09, 0.09), Edge { gap: 0.0, roll: 0.0, depth: -1.0 }, 0.026, LINER, |a| -open(&a) - 0.004);
            // the gutter
            let g: Vec<DVec3> = grid(0.0, self.len, self.step(0.06)).into_iter().map(|s| self.wall(s, 1.02) + self.round(s).1.extend(0.0) * 0.005).collect();
            c.bar(&g, 0.007, 5, PAINT);
        }
        // the roof, leathercloth in a painted border
        let inner = |s: f64, k: f64| {
            // from the turn's end in to a line along the middle
            let a = self.wall(s, 2.0);
            let q = DVec2::new(a.x * (1.0 - k), mix(a.y, a.y.clamp(SCREEN + 0.10, 0.85), k));
            q.extend(self.roof(q.x, q.y))
        };
        let us = grid(0.0, self.len, self.step(0.06));
        let ks: &[f64] = if self.far() { &[0.0, 1.0] } else { &[0.0, 0.08, 0.16, 0.3, 0.5, 0.75, 1.0] };
        c.sheet(&us, ks, DVec3::Z, PAINT, inner);
        if !self.far() {
            c.sheet(&us, &[0.14, 0.27, 0.4, 0.55, 0.7, 0.85, 1.0], DVec3::Z, CLOTH, |s, k| inner(s, k) + DVec3::Z * 0.003);
            let seam: Vec<DVec3> = us.iter().map(|&s| inner(s, 0.14) + DVec3::Z * 0.003).collect();
            c.bar(&seam, 0.005, 5, CLOTH);
            let seam: Vec<DVec3> = grid(0.14, 1.0, 0.1).into_iter().map(|k| inner(0.0, k) + DVec3::Z * 0.003).collect();
            c.bar(&seam, 0.005, 5, CLOTH);
            c.sheet(&us, &[0.0, 0.5, 1.0], -DVec3::Z, LINER, |s, k| inner(s, k) - DVec3::Z * 0.03);
        }
        // the front: a header with a peak over the screen, posts, a frame
        let x = self.wall(0.0, 0.9).x;
        let (z0, z1) = (self.belt() + 0.045, self.l.top - 0.235);
        let front = |u: f64, z: f64| DVec3::new(u * mix(self.wall(0.0, lo).x, x, ((z - z0) / (z1 - z0)).clamp(0.0, 1.2)), self.screen_y(z), z);
        let n = grid(0.0, 1.0, if self.near() { 0.1 } else { 0.34 });
        let top = self.wall(0.0, 2.0);
        c.sheet(&n, &grid(0.0, 1.0, if self.near() { 0.1 } else { 0.5 }), -DVec3::Y, PAINT, |u, t| {
            // (its edge is the wall's: up to the eaves and round the turn)
            let e = if t < 0.2 { self.wall(0.0, mix(self.v_at(z1), 1.0, t / 0.2)) } else { self.wall(0.0, 1.0 + (t - 0.2) / 0.8) };
            let x = u * e.x;
            DVec3::new(x, e.y - 0.001, mix(z1, self.roof(x, e.y), ((e.z - z1) / (top.z - z1)).clamp(0.0, 1.0)))
        });
        c.sheet(&n, &[0.0, 1.0], -DVec3::Z, PAINT, |u, t| front(u, z1) + DVec3::Y * (mix(SCREEN, self.screen_y(z1) + 0.02, t) - self.screen_y(z1)));
        // the posts' depth, and the wall the scuttle runs into
        c.sheet(&[0.0, 1.0], &[z0 - 0.05, z1], -DVec3::Y - DVec3::X, PAINT, |u, z| DVec3::new(front(mix(0.905, 1.0, 1.0 - u), z).x, mix(SCREEN, self.screen_y(z) + 0.012, u), z));
        c.sheet(&n, &grid(0.0, 1.0, 0.25), -DVec3::Y, PAINT, |u, t| {
            let z = mix(0.62, z0 - 0.02, t);
            DVec3::new(u * self.wall(0.0, self.v_at(z)).x, SCREEN + 0.002, z)
        });
        c.sheet(&n, &[0.0, 1.0], DVec3::Z, PAINT, |u, t| DVec3::new(front(u, z0).x, mix(SCREEN, SCREEN + 0.04, t), z0 - 0.02));
        
        c.sheet(&n, &[z0 - 0.05, z0 + 0.012], -DVec3::Y, PAINT, |u, z| front(u, z) - DVec3::Y * 0.004);
        if !self.far() {
            c.sheet_by(&n, &[0.0, 0.35, 0.7, 1.0], |_| DVec3::new(0.0, -0.3, 1.0), CLOTH, |u, t| front(u * 1.02, z1 + 0.03) + DVec3::new(0.0, -0.05 - 0.115 * t - 0.01 * (1.0 - u * u), 0.012 - 0.045 * t * t));
            c.sheet(&n, &[0.0, 1.0], -DVec3::Z, CLOTH, |u, t| front(u * 1.02, z1 + 0.024) + DVec3::new(0.0, -0.05 - 0.115 * t - 0.01 * (1.0 - u * u), 0.008 - 0.045 * t * t));
            let f = |u: f64, z: f64| front(u, z) - DVec3::Y * 0.006;
            c.bar(&[f(0.0, z0 + 0.012), f(0.90, z0 + 0.012), f(0.905, z0 + 0.02), f(0.905, z1 - 0.008), f(0.9, z1), f(0.0, z1)], 0.0085, 6, CHROME);
        }
        c
    }
    /// The windscreen leans back a little.
    fn screen_y(&self, z: f64) -> f64 {
        SCREEN + 0.05 * ((z - self.belt()) / 0.5).max(0.0)
    }
    /// Panes: windscreen, rear, side.
    fn glass(&self) -> [Piece; 3] {
        let (m, lift) = if self.near() { (CLEAR, -0.014) } else if self.plain() { (TINTED, 0.012) } else { (TINTED, 0.004) };
        let g = if self.far() { (0.012, 0.012) } else if self.plain() { (0.017, 0.017) } else { (0.05, 0.04) };
        let mut o = ["windscreen", "rear window", "side windows"].map(|n| Piece::new(n, &[SHELL, ROOF]));
        let (z0, z1) = (self.belt() + 0.055, self.l.top - 0.235);
        let x = [self.wall(0.0, 0.7).x * 0.905, self.wall(0.0, 0.95).x * 0.905];
        o[0].sheet(&[0.0, 0.5, 1.0], &[0.0, 0.5, 1.0], -DVec3::Y, m, |u, v| {
            let z = mix(z0, z1, v);
            DVec3::new(u * mix(x[0], x[1], v), self.screen_y(z) - if self.near() { 0.0 } else { 0.004 }, z)
        });
        let lo = self.v_at(self.belt());
        self.cut(&mut o[1], (self.len - if self.van { 0.48 } else { 0.32 }, self.len), (lo, 1.0), g, RAW, lift, m, |a| self.rear_window(&a) - 0.003);
        self.cut(&mut o[2], (0.0, self.s_at(self.doors()[self.doors().len() - 1])), (lo, 1.0), g, RAW, lift, m, |a| self.side_window(&a) - 0.003);
        o
    }

    /// Headlamp on its bar, tail lamp on its stalk.
    fn lamps(&self) -> [Piece; 2] {
        let mut h = Piece::new("headlamp", &[SHELL]);
        let ahead = -DVec3::Y;
        let c = DVec3::new(0.43, RAD - 0.10, 0.845);
        const R: f64 = 0.112;
        let n = if self.near() { 36 } else if self.far() { 8 } else { 14 };
        let ts = grid(0.0, TAU, TAU / n as f64);
        let bowl: &[(f64, f64)] = if self.far() { &[(R, 0.0), (R * 0.7, -0.09), (0.01, -0.14)] } else { &[(R, 0.0), (R * 0.985, -0.025), (R * 0.93, -0.055), (R * 0.80, -0.090), (R * 0.60, -0.120), (R * 0.34, -0.140), (0.002, -0.148)] };
        rims::turned(&mut h, c, ahead, &ts, bowl, CHROME, (1.0, -0.6), &|t, q| [t as f32, q.1 as f32]);
        if !self.far() {
            rims::turned(&mut h, c, ahead, &ts, &[(R + 0.003, -0.010), (R + 0.006, 0.0), (R + 0.002, 0.009), (R - 0.008, 0.008)], CHROME, (1.0, 0.7), &|t, q| [t as f32, q.1 as f32]);
        }
        if self.near() {
            cup(&mut h, c, ahead, R - 0.006, 0.025, 0.07, 32, REFLECTOR);
            dome(&mut h, c - ahead * 0.045, ahead, 0.022, 0.03, 14, lamp(HEAD, 2));
            dome(&mut h, c - ahead * 0.055 + DVec3::Z * 0.03, ahead, 0.010, 0.012, 10, lamp(HEAD, 1));
            dome(&mut h, c, ahead, R - 0.005, 0.012, 32, COVER);
        } else {
            dome(&mut h, c, ahead, R - 0.005, 0.012, n, lamp(HEAD, 2));
        }
        if !self.far() {
            // the bar between the wings, bowed, and the post
            let bar: Vec<DVec3> = grid(0.0, 0.60, 0.075).into_iter().map(|x| DVec3::new(x, RAD - 0.055, 0.70 + 0.05 * smooth(0.0, 0.43, x) - 0.03 * smooth(0.45, 0.6, x))).collect();
            h.bar(&bar, 0.011, 8, CHROME);
            h.bar(&[DVec3::new(0.43, RAD - 0.055, 0.745), DVec3::new(0.43, RAD - 0.055, 0.80)], 0.015, 8, CHROME);
        }
        let mut t = Piece::new("tail lamp", &[SHELL]);
        let (p, _) = self.sweep(false, 0.86);
        let c = DVec3::new(0.58, p.x + 0.115, p.y + 0.09);
        rims::turned(&mut t, c, DVec3::Y, &grid(0.0, TAU, TAU / if self.near() { 24.0 } else { 8.0 }), &[(0.041, 0.0), (0.043, -0.02), (0.034, -0.05), (0.002, -0.062)], CHROME, (1.0, -0.5), &|t, q| [t as f32, q.1 as f32]);
        dome(&mut t, c, DVec3::Y, 0.038, 0.012, if self.near() { 20 } else { 8 }, lamp(RED, 4));
        dome(&mut t, c + DVec3::Y * 0.009, DVec3::Y, 0.019, 0.007, if self.near() { 14 } else { 6 }, lamp(RED, 5));
        if !self.far() {
            t.bar(&[c - DVec3::Y * 0.03, DVec3::new(c.x, p.x + 0.03, p.y - 0.01)], 0.009, 6, ENAMEL);
        }
        [h, t]
    }

    /// Sprung bumpers of two flat bars on irons.
    fn bumper(&self, rear: bool) -> Piece {
        let end = if rear { 1.0 } else { -1.0 };
        let mut p = Piece::new(if rear { "bumper rear" } else { "bumper front" }, &[if rear { BUMPER_R } else { BUMPER_F }]);
        let y = |x: f64| end * (self.l.hl + 0.075 - 0.11 * (x / 0.80).powi(4) - 0.015 * (x / 0.8).powi(2));
        let us = grid(if rear { 0.33 } else { 0.0 }, 0.80, self.step(0.05));
        for z in [0.475, 0.565] {
            p.sheet_by(&us, if self.near() { &[-1.0, -0.8, 0.0, 0.8, 1.0] } else { &[-1.0, 0.0, 1.0] }, |_| DVec3::Y * end, CHROME, |x, v| DVec3::new(x, y(x) - end * 0.006 * v.abs().powi(5), z + 0.027 * v));
            if !self.far() {
                p.sheet_by(&us, &[-1.0, 1.0], |_| -DVec3::Y * end, UNDER, |x, v| DVec3::new(x, y(x) - end * 0.008, z + 0.027 * v));
            }
        }
        if !self.far() {
            for x in [0.40, 0.70] {
                p.lump(DVec3::new(x, y(x) - end * 0.002, 0.52), DVec3::new(0.016, 0.012, 0.075), DMat3::IDENTITY, 0.5, 3, CHROME, |q| q);
            }
            p.bar(&[DVec3::new(0.38, y(0.38) - end * 0.01, 0.52), DVec3::new(0.36, end * (self.l.hl - 0.32), 0.44)], 0.014, 6, ENAMEL);
        }
        p
    }

    /// What stands in the middle or on one side only: spare wheel, plates, wiper, mirror, seats.
    fn middle(&self) -> Vec<Piece> {
        let mut b = Piece::new("spare wheel", &[SHELL]);
        // (the van's, clear of its back doors, stands in a well of the left wing)
        let (c, out) = if self.van { (DVec3::new(0.655, -0.60, 0.70), DVec3::X) } else { (DVec3::new(0.0, TAIL + 0.115, 0.70), DVec3::Y) };
        rims::wheel(&mut b, c, out, self.r, self.r * 0.70, self.l.tyre * 0.5, rims::Style::Wire, self.coarse.max(1.0) * 1.2);
        if self.far() {
            return vec![b];
        }
        b.bar(&[if self.van { DVec3::new(0.45, c.y, c.z) } else { DVec3::new(0.0, TAIL - 0.03, 0.70) }, c], 0.05, 8, ENAMEL);
        for (c, end) in [(DVec3::new(0.0, RAD - 0.20, 0.44), -1.0), (DVec3::new(-0.56, self.l.hl - 0.03, 0.62), 1.0)] {
            let first = b.pos.len() as u32;
            let (w, h) = (0.17, 0.055);
            for (x, z, u, v) in [(-w, -h, 0.0, 0.0), (w, -h, 1.0, 0.0), (w, h, 1.0, 1.0), (-w, h, 0.0, 1.0)] {
                b.vert_uv(c + DVec3::new(x, 0.0, z), DVec3::Y * end, PLATE, [if end < 0.0 { u } else { 1.0 - u }, v]);
            }
            b.quad([first, first + 1, first + 2, first + 3]);
            b.sheet(&[-w, w], &[-h, h], DVec3::Y * -end, ENAMEL, |x, z| c + DVec3::new(x, -end * 0.004, z));
        }
        b.bar(&[DVec3::new(-0.56, self.l.hl - 0.04, 0.60), DVec3::new(-0.50, self.l.hl - 0.12, 0.55)], 0.009, 6, ENAMEL);
        if !self.near() {
            return vec![b];
        }
        let mut c = Piece::new("fittings", &[SHELL, ROOF]);
        let z = self.l.top - 0.245;
        let g = |x: f64, z: f64| DVec3::new(x, self.screen_y(z) - 0.016, z);
        c.bar(&[g(0.27, z), g(0.17, z - 0.26)], 0.004, 5, CHROME);
        c.bar(&[g(0.215, z - 0.10), g(0.135, z - 0.33)], 0.005, 4, SEAL);
        // a mirror on the driver's post
        let foot = self.wall(0.03, 0.72);
        let m = foot + DVec3::new(0.13, -0.02, 0.05);
        c.bar(&[foot, m], 0.006, 6, CHROME);
        c.lump(m, DVec3::new(0.052, 0.016, 0.052), DMat3::IDENTITY, 1.0, 6, CHROME, |q| q);
        vec![b, c, self.interior(), fitout::steering_wheel(wheel(&self.l), 0.62, &[SHELL], false)]
    }
    fn interior(&self) -> Piece {
        let l = &self.l;
        let mut p = Piece::new("interior", &[SHELL]);
        let (x, front, hip) = seat(l);
        const HIDE: Mat = car([0.075, 0.036, 0.018], finish::LEATHER);
        p.sheet(&grid(-1.0, 1.0, 0.5), &grid(0.0, 1.0, 0.1), DVec3::Z, CARPET, |u, v| {
            let y = mix(COWL, TAIL - 0.1, v);
            let w = if y < SCREEN { self.bonnet(y, 0.9).x } else { self.wall(self.s_at(y), 0.1).x };
            DVec3::new(u * (w - 0.03), y, SILL + 0.06)
        });
        for s in [1.0, -1.0] {
            let mut q = Piece::default();
            self.cut(&mut q, (0.0, self.len), (0.05, self.v_at(self.belt())), (0.08, 0.1), Edge { gap: 0.0, roll: 0.0, depth: -1.0 }, 0.035, HIDE, |_| -1.0);
            p.add(&if s < 0.0 { q.mirrored("", |m| m) } else { q });
            fitout::seat(&mut p, DVec3::new(s * x, front, hip), 0.235, HIDE, false);
        }
        if self.van {
            // boards behind the seats, half the way up, and parcels
            let w = self.wall(self.s_at(0.5), 0.6).x - 0.03;
            for d in [-1.0, 1.0] {
                p.sheet(&[-w, w], &[SILL + 0.06, 1.20], DVec3::Y * d, CARDBOARD, |x, z| DVec3::new(x, DOORS[1] + 0.12 + d * 0.01, z));
            }
            for (x, y, z, h) in [(0.30, 0.86, 0.17, DVec3::new(0.20, 0.17, 0.17)), (-0.26, 0.80, 0.14, DVec3::new(0.24, 0.20, 0.14)), (-0.22, 0.82, 0.40, DVec3::new(0.16, 0.14, 0.12)), (0.10, 1.14, 0.12, DVec3::new(0.18, 0.11, 0.12))] {
                p.lump(DVec3::new(x, y, SILL + 0.07 + z), h, DMat3::from_rotation_z(x * 0.4), 0.03, 1, CARDBOARD, |q| q);
            }
        } else {
            p.lump(DVec3::new(0.0, 0.84, hip - 0.08), DVec3::new(0.50, 0.25, 0.10), DMat3::IDENTITY, 0.3, 6, HIDE, |q| q);
            p.lump(DVec3::new(0.0, 1.06, hip + 0.22), DVec3::new(0.47, 0.08, 0.31), DMat3::from_rotation_x(-0.22), 0.3, 6, HIDE, |q| q);
        }
        // a painted board with an oval of dials
        let y = SCREEN + 0.05;
        p.sheet(&grid(-1.0, 1.0, 0.25), &[0.0, 0.5, 1.0], DVec3::Y, PAINT, |u, v| DVec3::new(u * 0.55, y, mix(self.belt() - 0.17, self.belt() + 0.04, v)));
        p.sheet(&[-1.0, 0.0, 1.0], &[0.0, 1.0], DVec3::Z, PAINT, |u, v| DVec3::new(u * 0.56, mix(y - 0.06, y + 0.012, v), self.belt() + 0.042));
        p.lump(DVec3::new(0.0, y + 0.004, self.belt() - 0.065), DVec3::new(0.15, 0.006, 0.06), DMat3::IDENTITY, 0.8, 6, CHROME, |q| q);
        for i in [-1.0, 0.0, 1.0] {
            dome(&mut p, DVec3::new(i * 0.08, y + 0.0105, self.belt() - 0.065), DVec3::Y, 0.030, 0.002, 14, PLATE);
        }
        p.bar(&[DVec3::new(0.0, y - 0.08, SILL + 0.06), DVec3::new(0.0, front - 0.42, hip + 0.02)], 0.008, 6, CHROME);
        dome(&mut p, DVec3::new(0.0, front - 0.42, hip + 0.02), DVec3::Z, 0.016, 0.016, 10, DASH);
        p
    }
}

/// Height of the running boards.
const BOARD: f64 = 0.345;

/// Eased across a wing: finer towards its outer edge.
trait SinOut {
    fn sin_out(self) -> f64;
}
impl SinOut for f64 {
    fn sin_out(self) -> f64 {
        mix(self, (self * FRAC_PI_2).sin(), 0.35)
    }
}

/// The driver's hip point: how far from the middle, how far back, how high.
pub fn seat(l: &Look) -> (f64, f64, f64) {
    (0.29, 0.20, l.floor + 0.53)
}
/// The steering wheel's middle.
pub fn wheel(l: &Look) -> DVec3 {
    let (x, front, hip) = seat(l);
    DVec3::new(x, front - 0.40, hip + 0.27)
}

/// The body without its wheels, in pieces (skin.rs hangs them on their nodes). `other`: a left lamp's stuff on the right.
pub fn pieces(l: &Look, van: bool, r: f64, coarse: f64, other: fn(Mat) -> Mat) -> Vec<Piece> {
    let c = Car::new(*l, van, r, coarse);
    let pair = |mut p: Piece| {
        p.add(&p.mirrored(&p.name, other));
        p
    };
    let mut front = pair(c.bumper(false));
    // (the radiator stands behind it, on the chassis)
    let mut rad = Piece::new("radiator", &[SHELL]);
    c.radiator(&mut rad);
    let mut out = vec![pair(c.tub()), pair(c.hood()), pair(rad), pair(c.cabin())];
    front.name = "bumper front".into();
    out.push(front);
    out.push(pair(c.bumper(true)));
    for (i, p) in c.lamps().into_iter().enumerate() {
        for (k, mut q) in [(0, p.clone()), (1, p.mirrored(&p.name, other))] {
            q.breaks(LAMPS[i * 2 + k], 0);
            out.push(q);
        }
    }
    let [f, b, side] = c.glass();
    let right = side.mirrored(&side.name, other);
    for (i, mut p) in [pair(f), pair(b), side, right].into_iter().enumerate() {
        p.breaks(PANES[i], 0);
        out.push(p);
    }
    out.extend(c.middle());
    if coarse > 8.0 {
        // (from across a square it is one thing)
        let mut all = Piece::new("car", &[]);
        for p in &out {
            all.add(p);
        }
        all.breaks.clear();
        return vec![all];
    }
    out
}
