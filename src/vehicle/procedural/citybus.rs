//! The town bus: a box with a flat face, glass nearly all round, two folding doors on the kerb side and a low floor.
//! One wall runs round it from the middle of the face to the middle of the tail and turns over into the roof; panels,
//! panes and doors are cut out of it (sheet.rs). In the car's frame: +x left, +y back, +z up.
//! The omnibus of the 1940s to 60s is the same coachwork in the dress of its time: a rounder roof in cream, small panes in
//! painted pillars, a windscreen in two halves, round lamps, a destination blind of cloth, leather seats.

use super::coach::{cup, dome, mix, ring, smooth, Outline};
use super::fitout;
use super::frame::{BUMPER_F, BUMPER_R, LAMPS, PANES, ROOF, SHELL};
use super::look::Look;
use super::piece::*;
use super::sheet::*;
use glam::{DMat3, DVec2, DVec3};

/// Radius the wall turns over into the roof with (today's, the old one's), and the share of the wall's parameter below that turn.
const TURN: (f64, f64) = (0.17, 0.31);
const W0: f64 = 0.88;
/// Lower and upper edge of the glass along the sides, of the windscreen and of the rear window.
const SIDE: (f64, f64) = (1.16, 2.33);
const FACE: (f64, f64) = (0.95, 2.24);
const TAIL: (f64, f64) = (1.50, 2.30);
const CREAM: Mat = car([0.60, 0.53, 0.37], finish::PAINT);
/// Seats of brown leather.
const HIDE: Mat = Mat { col: [0.10, 0.030, 0.014, 0.0], ..LEATHER };
const BLIND: Mat = car([0.72, 0.69, 0.58], finish::FABRIC);
/// The doors, front to back.
pub const DOORS: [(f64, f64); 2] = [(-3.40, -2.64), (-0.55, 0.65)];
const FLOOR: f64 = 0.40;
/// Behind this the floor is a step higher, over the rear axle.
const STEP: (f64, f64) = (1.0, 0.62);
const SEATS: Mat = Mat { col: [0.03, 0.055, 0.16, 0.0], ..FABRIC };
const POLE: Mat = Mat { col: [0.75, 0.42, 0.02, 0.0], ..PLASTIC };
const WHITE: Mat = Mat { col: [0.7, 0.7, 0.68, 0.0], ..PLASTIC };

/// Where the driver's hips are: left of the middle, along, up.
pub fn seat(l: &Look) -> (f64, f64, f64) {
    (0.55, -2.70, l.floor + 0.83)
}

/// The steering wheel's middle.
pub fn wheel(l: &Look) -> DVec3 {
    let (x, front, hip) = seat(l);
    DVec3::new(x, front - 0.42, hip + 0.22)
}

struct Bus {
    l: Look,
    r: f64,
    plan: Outline,
    coarse: f64,
    /// of the 1940s to 60s
    old: bool,
    /// where the face's glass ends and the side's begins, round the plan
    corner: f64,
}

/// Panes of a side, front to back.
fn panes(kerb: bool, old: bool) -> &'static [(f64, f64)] {
    if old {
        return if kerb { &[(-2.52, -1.62), (-1.54, -0.66), (0.78, 1.54), (1.62, 2.38), (2.46, 3.16)] } else { &[(-3.34, -2.66), (-2.56, -1.80), (-1.72, -0.96), (-0.88, -0.12), (-0.04, 0.72), (0.80, 1.56), (1.64, 2.40), (2.48, 3.16)] };
    }
    if kerb { &[(-2.56, -1.62), (-1.56, -0.64), (0.74, 1.70), (1.76, 2.50), (2.56, 3.26)] } else { &[(-3.38, -2.42), (-2.36, -1.12), (-1.06, 0.18), (0.24, 1.48), (1.54, 2.36), (2.42, 3.26)] }
}

impl Bus {
    fn new(l: Look, r: f64, old: bool, coarse: f64) -> Bus {
        let mut b = Bus { plan: Outline::new(l.hl, l.hw, 26.0, 6.0, 0.0), l, r, coarse, old, corner: 0.0 };
        b.corner = b.s_at(-l.hl + 0.17);
        b
    }
    fn turn(&self) -> f64 {
        if self.old { TURN.1 } else { TURN.0 }
    }
    fn side_z(&self) -> (f64, f64) {
        if self.old { (1.20, 2.14) } else { SIDE }
    }
    fn face_z(&self) -> (f64, f64) {
        if self.old { (1.17, 2.13) } else { FACE }
    }
    fn tail_z(&self) -> (f64, f64) {
        if self.old { (1.58, 2.12) } else { TAIL }
    }
    /// What the body over the waist and the roof are painted.
    fn upper(&self) -> Mat {
        if self.old { CREAM } else { PAINT }
    }
    fn near(&self) -> bool {
        self.coarse < 1.6
    }
    fn s_at(&self, y: f64) -> f64 {
        let (mut lo, mut hi) = (0.0, self.plan.len);
        for _ in 0..40 {
            let m = (lo + hi) * 0.5;
            if self.plan.on(self.plan.angle(m)).y < y { lo = m } else { hi = m }
        }
        lo
    }
    fn from_arch(&self, y: f64, z: f64) -> f64 {
        [self.l.axle_f, self.l.axle_r].map(|a| (y - a).hypot(z - self.r) - self.r - 0.045).into_iter().fold(9.0, f64::min)
    }
    fn eaves(&self) -> f64 {
        self.l.top - self.turn()
    }
    /// How far the wall stands in from the plan at a height: at the sides, at the face, at the tail.
    fn inset(&self, z: f64) -> [f64; 3] {
        let tuck = 1.0 - smooth(self.l.floor, self.l.floor + 0.2, z);
        let up = (z - 0.95).max(0.0) / (self.eaves() - 0.95);
        [0.05 * smooth(1.1, self.eaves(), z) + 0.03 * tuck, if self.old { 0.17 } else { 0.24 } * up.powf(1.25) + 0.05 * tuck, 0.05 * up + 0.05 * tuck]
    }
    /// How far a place this far along moves, of what its end stands in by.
    fn end(&self, y: f64) -> f64 {
        smooth(self.l.hl - 1.1, self.l.hl, y.abs())
    }
    /// The wall: `s` metres round from the middle of the face, `w` 0 at the skirt, 1 where the roof begins.
    fn wall(&self, s: f64, w: f64) -> DVec3 {
        let len = self.plan.len;
        let (s, sign) = if s < 0.0 { (-s, -1.0) } else if s > len { (2.0 * len - s, -1.0) } else { (s, 1.0) };
        let p = self.plan.on(self.plan.angle(s));
        let (z, more) = if w <= W0 {
            (mix(self.l.floor, self.eaves(), w / W0), 0.0)
        } else {
            let a = (w - W0) / (1.0 - W0) * std::f64::consts::FRAC_PI_2;
            (self.eaves() + self.turn() * a.sin(), self.turn() * (1.0 - a.cos()))
        };
        let [side, face, tail] = self.inset(z);
        let (dx, dy) = (side + more, if p.y < 0.0 { face } else { -tail } - more * p.y.signum());
        let q = DVec2::new(p.x * (1.0 - dx / self.l.hw), p.y + dy * self.end(p.y));
        DVec3::new(q.x * sign, q.y, z)
    }
    fn w_at(&self, z: f64) -> f64 {
        (z - self.l.floor) / (self.eaves() - self.l.floor) * W0
    }
    /// A place on the wall, `d` metres out from it.
    fn on(&self, s: f64, z: f64, d: f64) -> DVec3 {
        let p = self.wall(s, self.w_at(z));
        let n = self.plan.out(DVec2::new(p.x.abs(), p.y));
        p + DVec3::new(n.x * if p.x < 0.0 { -1.0 } else { 1.0 }, n.y, 0.0) * d
    }
    /// A place on the left side.
    fn along(&self, y: f64, z: f64, d: f64) -> DVec3 {
        DVec3 { y, ..self.on(self.s_at(y), z, d) }
    }
    /// Half the width inside the walls at a place along.
    fn half(&self, y: f64, z: f64, off: f64) -> f64 {
        (self.along(y, z, 0.0).x - off).max(0.0)
    }
    #[allow(clippy::too_many_arguments)]
    fn cut(&self, p: &mut Piece, s: (f64, f64), z: (f64, f64), step: f64, edge: Edge, lift: f64, m: Mat, inside: impl Fn(At) -> f64) {
        let flip = if edge.depth < 0.0 { -1.0 } else { 1.0 };
        let edge = if self.coarse < 2.0 { edge } else { Edge { gap: if self.coarse < 4.5 { edge.gap + edge.roll } else { 0.0 }, roll: 0.0, depth: edge.depth.min(0.0) } };
        let step = step * self.coarse;
        let us = grid(s.0, s.1, step);
        let top = |z: f64| if z > self.eaves() { 1.0 } else { self.w_at(z) };
        let mut vs = grid(top(z.0), top(z.1).min(W0), step * W0 / (self.eaves() - self.l.floor));
        if z.1 > self.eaves() {
            vs.extend(grid(W0, 1.0, (1.0 - W0) / if self.coarse < 2.0 { 5.0 } else { 2.0 }).into_iter().skip(1));
        }
        let out = |q: DVec3| {
            // (roughly will do: it only says which side is outside)
            let (x, y) = (q.x / self.l.hw, q.y / self.l.hl);
            DVec3::new(x.powi(5), y.powi(5), if q.z > self.eaves() { 1.0 } else { 0.0 }) * flip
        };
        let half = self.plan.len * 0.5;
        Panel { us: &us, vs: &vs, surf: &|s, w| self.wall(s, w), out: &out, inside: &inside, edge, lift, mat: m, uv: &|a| [(a.u - half) as f32, a.p.z as f32] }.cut(p);
    }

    // what is cut out, as distances

    fn door(&self, kerb: bool, a: &At) -> f64 {
        if !kerb {
            return 9.0;
        }
        DOORS.iter().map(|&(y0, y1)| slab(a.p.y, a.p.z, ((y0 + y1) * 0.5, (self.l.floor + 0.05 + SIDE.1) * 0.5), ((y1 - y0) * 0.5, (SIDE.1 - self.l.floor - 0.05) * 0.5), 0.03)).fold(9.0, f64::min)
    }
    /// The glass all round with its black edge.
    fn band(&self, kerb: bool, a: &At) -> f64 {
        let z = a.p.z;
        let t = self.plan.len - a.u;
        if self.old {
            // (each pane in a strip of rubber)
            return self.windscreen(a).min(self.rear_window(a)).min(self.windows(kerb, a)) - 0.022;
        }
        let face = both(a.u - self.corner - 0.03, both(self.face_z().0 - z + 0.02 * (a.u / 0.9).powi(2), z - self.face_z().1, 0.0), 0.02);
        let side = both(both(self.corner - a.u, a.p.y - 3.32, 0.0), both(self.side_z().0 - z, z - self.side_z().1, 0.0), 0.03);
        face.min(side).min(slab(t, z, (0.0, (self.tail_z().0 + self.tail_z().1) * 0.5), (0.86, (self.tail_z().1 - self.tail_z().0) * 0.5), 0.05))
    }
    fn windscreen(&self, a: &At) -> f64 {
        let z = self.face_z();
        if self.old {
            // (two halves, with a post between them)
            return both(both(0.028 - a.u, a.u - self.corner + 0.07, 0.0), both(z.0 - a.p.z, a.p.z - z.1 + 0.05 * (a.u / 0.9).powi(2), 0.0), 0.09);
        }
        both(a.u - self.corner + 0.02, both(z.0 + 0.05 - a.p.z + 0.02 * (a.u / 0.9).powi(2), a.p.z - z.1 + 0.05, 0.0), 0.05)
    }
    fn rear_window(&self, a: &At) -> f64 {
        let (z, t) = (self.tail_z(), self.plan.len - a.u);
        if self.old {
            return slab(t, a.p.z, (0.37, (z.0 + z.1) * 0.5), (0.32, (z.1 - z.0) * 0.5), 0.09);
        }
        slab(t, a.p.z, (0.0, (z.0 + z.1) * 0.5), (0.80, (z.1 - z.0) * 0.5 - 0.05), 0.05)
    }
    /// The old bus's panes along a side, each with rounded corners.
    fn windows(&self, kerb: bool, a: &At) -> f64 {
        let z = self.side_z();
        panes(kerb, true).iter().map(|&(y0, y1)| slab(a.p.y, a.p.z, ((y0 + y1) * 0.5, (z.0 + z.1) * 0.5), ((y1 - y0) * 0.5, (z.1 - z.0) * 0.5), 0.075)).fold(9.0, f64::min)
    }
    fn side_panes(&self, kerb: bool, a: &At) -> f64 {
        let z = (SIDE.0 + 0.05, SIDE.1 - 0.05);
        let one = |i: usize, &(y0, y1): &(f64, f64)| {
            let d = slab(a.p.y, a.p.z, ((y0 + y1) * 0.5, (z.0 + z.1) * 0.5), ((y1 - y0) * 0.5, (z.1 - z.0) * 0.5), 0.04);
            // (every other one has a flap at the top that tips in)
            if i % 2 == 1 { d.max(0.011 - (a.p.z - 2.02).abs()) } else { d }
        };
        let doors = DOORS.iter().filter(|_| kerb).flat_map(|&(y0, y1)| {
            let m = (y0 + y1) * 0.5;
            [(y0 + 0.055, m - 0.03), (m + 0.03, y1 - 0.055)]
        });
        let low = if self.old { 1.22 } else { self.l.floor + 0.17 };
        let leaves = doors.map(|(y0, y1)| slab(a.p.y, a.p.z, ((y0 + y1) * 0.5, (low + z.1) * 0.5), ((y1 - y0) * 0.5, (z.1 - low) * 0.5), 0.04)).fold(9.0, f64::min);
        if self.old {
            // (a sash along the top that slides open)
            return leaves.min(self.windows(kerb, a).max(0.012 - (a.p.z - 1.86).abs()));
        }
        panes(kerb, false).iter().enumerate().map(|(i, p)| one(i, p)).fold(leaves, f64::min)
    }
    fn headlamp(&self, a: &At) -> f64 {
        if self.old {
            return (a.u - 0.79).hypot(a.p.z - 0.80) - 0.098;
        }
        slab(a.u, a.p.z - 0.10 * (a.u - 0.8), (0.80, 0.74), (0.205, 0.08), 0.045)
    }
    fn taillamp(&self, a: &At) -> f64 {
        // (the old ones sit on the wall)
        if self.old { 9.0 } else { slab(self.plan.len - a.u, a.p.z, (0.93, 0.98), (0.07, 0.32), 0.035) }
    }
    fn sign(&self, a: &At) -> f64 {
        let z = self.sign_z();
        slab(a.u, a.p.z, (0.0, (z.0 + z.1) * 0.5), (if self.old { 0.56 } else { 0.82 }, (z.1 - z.0) * 0.5), 0.03)
    }
    fn sign_z(&self) -> (f64, f64) {
        if self.old { (2.23, 2.47) } else { (FACE.1 + 0.05, self.eaves()) }
    }
    fn intake(&self, a: &At) -> f64 {
        slab(a.u, a.p.z, (0.0, 0.43), (0.55, 0.055), 0.03)
    }
    fn louvres(&self, a: &At) -> f64 {
        slab(self.plan.len - a.u, a.p.z, (0.0, 0.93), (0.70, 0.24), 0.03)
    }
    fn front_bumper(&self, a: &At) -> f64 {
        both(a.p.z - 0.60, a.p.y + 3.44, 0.03)
    }
    fn rear_bumper(&self, a: &At) -> f64 {
        both(a.p.z - 0.58, 3.02 - a.p.y, 0.03)
    }
    fn flap(&self, a: &At) -> f64 {
        slab(self.plan.len - a.u, a.p.z, (0.0, 1.02), (0.83, 0.42), 0.03)
    }

    /// The wall of one side, on the left.
    fn side(&self, kerb: bool) -> [Piece; 3] {
        let len = self.plan.len;
        let (z0, top) = (self.l.floor, self.l.top);
        let mut b = Piece::new("body", &[SHELL, ROOF]);
        let mut f = Piece::new("bumper front", &[BUMPER_F]);
        let mut r = Piece::new("bumper rear", &[BUMPER_R]);
        let holes = |a: &At| (-self.from_arch(a.p.y, a.p.z)).max(-self.band(kerb, a)).max(-self.door(kerb, a)).max(-self.headlamp(a)).max(-self.taillamp(a)).max(-self.sign(a));
        let line = 1.0;
        // above the waist in one, below it in panels that come off by themselves
        self.cut(&mut b, (0.0, len), (line - 0.02, top), 0.05, STEEL, 0.0, self.upper(), |a| holes(&a).max(line - a.p.z).max(-self.flap(&a)));
        for (y0, y1) in [(-9.0, -1.68), (-1.68, -0.6), (-0.6, 0.7), (0.7, 1.68), (1.68, 9.0)] {
            let s = (if y0 < -5.0 { 0.0 } else { self.s_at(y0) }, if y1 > 5.0 { len } else { self.s_at(y1) });
            self.cut(&mut b, s, (z0, line + 0.02), 0.04, STEEL, 0.0, PAINT, |a| holes(&a).max(both(y0 - a.p.y, a.p.y - y1, 0.0)).max(a.p.z - line).max(-self.front_bumper(&a)).max(-self.rear_bumper(&a)).max(-self.flap(&a)));
        }
        self.cut(&mut f, (0.0, self.s_at(-3.3)), (z0, 0.64), 0.03, STEEL, 0.0, BUMPER, |a| self.front_bumper(&a).max(-self.intake(&a)).max(-self.headlamp(&a)));
        self.cut(&mut r, (self.s_at(2.9), len), (z0, 0.62), 0.035, STEEL, 0.0, BUMPER, |a| self.rear_bumper(&a).max(-self.from_arch(a.p.y, a.p.z)).max(-self.taillamp(&a)));
        // the engine's flap with its louvres
        self.cut(&mut b, (len - 0.95, len), (0.5, 1.5), 0.04, STEEL, 0.0, PAINT, |a| self.flap(&a).max(-self.louvres(&a)).max(-self.rear_bumper(&a)));
        self.cut(&mut b, (len - 0.78, len), (0.6, 1.25), 0.06, RAW, -0.03, GAP, |a| self.louvres(&a) - 0.01);
        self.cut(&mut f, (0.0, 0.66), (0.34, 0.52), 0.05, RAW, -0.035, GAP, |a| self.intake(&a) - 0.01);
        let fine = self.near();
        for i in 0..if fine { 12 } else { 6 } {
            let z = mix(0.72, 1.14, (i as f64 + 0.5) / if fine { 12.0 } else { 6.0 });
            let pts: Vec<DVec3> = grid(0.0, 0.69, 0.23).into_iter().map(|t| self.on(len - t, z, -0.012)).collect();
            b.bar(&pts, if fine { 0.009 } else { 0.014 }, if fine { 5 } else { 3 }, PLASTIC);
        }
        for z in [0.40, 0.43, 0.46] {
            let pts: Vec<DVec3> = grid(0.0, 0.54, 0.18).into_iter().map(|t| self.on(t, z, -0.014)).collect();
            f.bar(&pts, 0.007, if fine { 5 } else { 3 }, PLASTIC);
        }
        if self.old {
            // a bright strip where the two colours meet
            let strip = |a: &At| both(line - 0.016 - a.p.z, a.p.z - line - 0.016, 0.0).max(-self.door(kerb, a)).max(-self.flap(a));
            self.cut(&mut b, (0.0, len), (line - 0.04, line + 0.04), 0.05, Edge { gap: 0.0, roll: 0.004, depth: 0.0 }, 0.007, CHROME, |a| strip(&a));
        } else {
            // the firm's stripe
            self.cut(&mut b, (self.s_at(-3.4), self.s_at(3.05)), (1.02, 1.13), 0.04, RAW, 0.002, super::coach::BAND, |a| holes(&a).max(both(1.045 - a.p.z, a.p.z - 1.105, 0.0)));
        }
        // dark behind every gap
        self.cut(&mut b, (0.0, len), (z0, 2.5), 0.12, RAW, -0.022, if self.near() { GAP } else { SHUT }, |a| (0.01 - self.from_arch(a.p.y, a.p.z)).max(-self.band(kerb, &a) - 0.02).max(-self.door(kerb, &a) - 0.02).max(-self.headlamp(&a) - 0.02).max(-self.taillamp(&a) - 0.02));
        // black round the panes; the doors stand back a little in their frames
        let glass = |a: &At| self.windscreen(a).min(self.rear_window(a)).min(self.side_panes(kerb, a));
        if fine {
            let lip = Edge { gap: 0.0, roll: 0.002, depth: 0.014 };
            self.cut(&mut b, (0.0, len), (0.9, 2.4), 0.035, lip, -0.002, if self.old { SEAL } else { GLOSS }, |a| (self.band(kerb, &a) + 0.002).max(-self.door(kerb, &a)).max(-glass(&a)));
            if kerb {
                self.cut(&mut b, (self.s_at(-3.45), self.s_at(0.7)), (z0, 2.4), 0.03, lip, -0.014, SEAL, |a| (self.door(kerb, &a) + 0.002).max(-glass(&a)));
            }
        }
        if kerb {
            for (y0, y1) in DOORS {
                let m = (y0 + y1) * 0.5;
                b.bar(&[self.along(m, 0.4, -0.01), self.along(m, self.side_z().1 - 0.03, -0.01)], 0.012, 5, SEAL);
            }
        }
        // the sign over the windscreen
        self.cut(&mut b, (0.0, 0.9), (self.sign_z().0 - 0.02, self.sign_z().1 + 0.02), if self.old { 0.03 } else { 0.05 }, Edge { gap: 0.001, roll: 0.003, depth: 0.012 }, 0.0, GLOSS, |a| self.sign(&a));
        // wheel arches with a rubber lip, the underside
        let us = grid(0.0, 1.0, 0.07 * self.coarse);
        for y in [self.l.axle_f, self.l.axle_r] {
            let (ra, xi) = (self.r + 0.045, self.l.hw - 0.42);
            let low = ((self.r - z0 - 0.01) / ra).asin();
            let lip: Vec<DVec3> = grid(-low, std::f64::consts::PI + low, 0.13 * self.coarse).into_iter().map(|t| self.along(y - ra * t.cos(), self.r + ra * t.sin(), 0.004)).collect();
            b.bar(&lip, 0.013, if fine { 6 } else { 3 }, SEAL);
            b.sheet(&us, &[0.0, 1.0], -DVec3::Z, UNDER, |u, v| {
                let t = std::f64::consts::PI * mix(-0.06, 1.06, u);
                DVec3::new(mix(xi, self.l.hw - 0.03, v), y - ra * t.cos(), self.r + (ra + 0.012) * t.sin())
            });
            b.sheet(&us, &[0.0, 1.0], DVec3::X, UNDER, |u, v| {
                let t = std::f64::consts::PI * u;
                DVec3::new(xi, y - ra * t.cos() * (0.02 + 0.98 * v), self.r - 0.08 + (ra * t.sin() + 0.08) * v)
            });
        }
        b.sheet(&[0.0, 0.5, 1.0], &grid(-1.0, 1.0, 0.05 * self.coarse), -DVec3::Z, UNDER, |u, v| {
            let y = v * (self.l.hl - 0.1);
            DVec3::new(u * if self.from_arch(y, z0) < 0.02 { self.l.hw - 0.42 } else { self.half(y, z0, 0.03) }, y, z0 + 0.02)
        });
        self.roof(&mut b);
        // mirror: an arm from the corner of the roof
        let c = DVec3::new(self.l.hw + 0.15, -self.l.hl - 0.02, 1.92);
        let foot = self.on(self.corner - 0.05, 2.36, 0.0);
        b.bar(&[foot, foot + DVec3::new(0.10, -0.12, 0.02), c + DVec3::new(0.0, 0.0, 0.17)], 0.014, if fine { 6 } else { 3 }, PLASTIC);
        b.lump(c, DVec3::new(0.095, 0.05, 0.19), DMat3::from_rotation_z(-0.2), 0.4, if fine { 6 } else { 2 }, PLASTIC, |q| q);
        b.sheet(&[-1.0, 1.0], &[-1.0, 1.0], DVec3::Y, CHROME, |u, v| c + DVec3::new(u * 0.078, 0.052 + u * 0.016, v * 0.165));
        [b, f, r]
    }
    fn roof(&self, b: &mut Piece) {
        let l = &self.l;
        // (the wall's upper edge stands in by its lean and its turn)
        let cut = |x: f64, y: f64| {
            let [side, face, tail] = self.inset(self.eaves());
            let d = if y < 0.0 { face } else { tail } + self.turn();
            let (mut lo, mut hi) = (0.0, self.l.hl + 0.5);
            for _ in 0..24 {
                let m = (lo + hi) * 0.5;
                if m - d * self.end(m) < y.abs() { lo = m } else { hi = m }
            }
            self.plan.dist(DVec2::new(x / (1.0 - (side + self.turn()) / self.l.hw), lo.copysign(y)))
        };
        let at = |x: f64, y: f64| DVec3::new(x, y, l.top + 0.045 * smooth(0.0, 0.8, -cut(x, y)));
        let step = 0.09 * self.coarse.min(2.4);
        let us = grid(0.0, l.hw, step);
        let vs = grid(-l.hl, l.hl, step);
        Panel { us: &us, vs: &vs, surf: &at, out: &|_| DVec3::Z, inside: &|a| cut(a.p.x, a.p.y) - 0.004 * self.coarse, edge: RAW, lift: 0.0, mat: self.upper(), uv: &|a| [a.p.y as f32, 3.0 + a.p.x as f32] }.cut(b);
        if self.old {
            for y in if self.coarse < 8.0 { &[-1.9, 0.0, 1.9][..] } else { &[] } {
                b.lump(DVec3::new(0.0, *y, l.top + 0.055), DVec3::new(0.16, 0.24, 0.035), DMat3::IDENTITY, 0.5, if self.near() { 6 } else { 2 }, CREAM, |q| q);
            }
        } else if self.coarse < 8.0 {
            // the cooler for the cabin, a hatch
            let n = if self.near() { 7 } else { 3 };
            b.lump(DVec3::new(0.0, 0.7, l.top + 0.09), DVec3::new(0.72, 1.0, 0.1), DMat3::IDENTITY, 0.45, n + 2, WHITE, |q| q);
            b.lump(DVec3::new(0.0, -1.6, l.top + 0.05), DVec3::new(0.36, 0.42, 0.035), DMat3::IDENTITY, 0.25, n, WHITE, |q| q);
        }
    }
    /// Head and tail lamp of the left side.
    fn lamps(&self) -> [Piece; 2] {
        let len = self.plan.len;
        let fine = self.near();
        let ahead = -DVec3::Y;
        let mut h = Piece::new("headlamp", &[SHELL]);
        if self.old {
            return self.round_lamps(h);
        }
        let (s, z) = ((0.54, 1.08), (0.58, 0.9));
        if fine {
            self.cut(&mut h, s, z, 0.03, RAW, -0.06, BOWL, |a| self.headlamp(&a) - 0.02);
            self.cut(&mut h, s, z, 0.016, Edge { gap: 0.0, roll: 0.004, depth: 0.05 }, -0.008, BOWL, |a| (self.headlamp(&a) + 0.004).abs() - 0.007);
        }
        for (i, s) in [0.72, 0.87].into_iter().enumerate() {
            let c = self.on(s, 0.735 + 0.1 * (s - 0.8), if fine { -0.03 } else { 0.0 });
            if fine {
                cup(&mut h, c, ahead, 0.063, 0.046, 0.035, 20, REFLECTOR);
                dome(&mut h, c - ahead * 0.02, ahead, 0.046, 0.024, 16, lamp(HEAD, [3, 2][i]));
            } else {
                dome(&mut h, c, ahead, 0.058, 0.004, 8, lamp(HEAD, [3, 2][i]));
            }
        }
        let run = |z: f64, a: f64, b: f64| -> Vec<DVec3> { grid(a, b, 0.05).into_iter().map(|s| self.on(s, z + 0.1 * (s - 0.8), if fine { -0.014 } else { 0.003 })).collect() };
        h.bar(&run(0.676, 0.64, 0.98), 0.006, if fine { 6 } else { 3 }, lamp([0.85, 0.87, 0.86], 1));
        h.bar(&run(0.805, 0.74, 0.98), 0.007, if fine { 6 } else { 3 }, lamp(AMBER, 7));
        if fine {
            self.cut(&mut h, s, z, 0.02, Edge { gap: 0.001, roll: 0.003, depth: 0.012 }, 0.0, COVER, |a| self.headlamp(&a) + 0.002);
        } else {
            self.cut(&mut h, s, z, 0.03, RAW, -0.004, TINTED, |a| self.headlamp(&a));
        }
        // four round lamps one above the other on a dark plate
        let mut t = Piece::new("tail lamp", &[SHELL]);
        self.cut(&mut t, (len - 1.08, len - 0.78), (0.6, 1.36), 0.03, Edge { gap: 0.0015, roll: 0.004, depth: 0.014 }, 0.0, GLOSS, |a| self.taillamp(&a) + 0.001);
        for (i, m) in [lamp(AMBER, 7), lamp(RED, 5), lamp(RED, 4), lamp([0.7, 0.71, 0.7], 6)].into_iter().enumerate() {
            let c = self.on(len - 0.93, 1.21 - 0.153 * i as f64, 0.001);
            let n = self.plan.out(DVec2::new(c.x, c.y)).extend(0.0);
            ring(&mut t, c, n, 0.062, 0.005, if fine { 20 } else { 8 }, CHROME);
            dome(&mut t, c, n, 0.06, 0.018, if fine { 16 } else { 8 }, m);
        }
        [h, t]
    }
    /// One round lamp a side behind a chrome ring, an indicator over it, three small lamps on the tail.
    fn round_lamps(&self, mut h: Piece) -> [Piece; 2] {
        let len = self.plan.len;
        let n = |c: DVec3| self.plan.out(DVec2::new(c.x, c.y)).extend(0.0);
        let round = if self.near() { 28 } else { 10 };
        let c = self.on(0.79, 0.80, 0.0);
        let ahead = n(c).lerp(-DVec3::Y, 0.6).normalize();
        ring(&mut h, c + ahead * 0.006, ahead, 0.103, 0.013, round, CHROME);
        if self.near() {
            cup(&mut h, c - ahead * 0.03, ahead, 0.096, 0.030, 0.055, round, REFLECTOR);
            dome(&mut h, c - ahead * 0.065, ahead, 0.030, 0.024, 12, lamp(HEAD, 2));
            dome(&mut h, c - ahead * 0.040, ahead, 0.017, 0.020, 10, lamp(HEAD, 3));
            dome(&mut h, c, ahead, 0.097, 0.026, round, COVER);
        } else {
            dome(&mut h, c, ahead, 0.097, 0.022, round, lamp(HEAD, 2));
        }
        let mut t = Piece::new("tail lamp", &[SHELL]);
        let mut small = |p: &mut Piece, s: f64, z: f64, m: Mat| {
            let c = self.on(s, z, 0.004);
            ring(p, c, n(c), 0.047, 0.007, if self.near() { 18 } else { 7 }, CHROME);
            dome(p, c, n(c), 0.045, 0.022, if self.near() { 14 } else { 6 }, m);
        };
        small(&mut h, 0.86, 1.075, lamp(AMBER, 7));
        for (z, m) in [(1.12, lamp(AMBER, 7)), (0.93, lamp(RED, 5)), (0.80, lamp(RED, 4))] {
            small(&mut t, len - 0.90, z, m);
        }
        [h, t]
    }
    /// What stands across the middle: number plates, wipers, the words on the sign.
    fn middle(&self) -> Piece {
        let len = self.plan.len;
        let mut b = Piece::new("fittings", &[SHELL, ROOF]);
        for (c, end) in [(self.on(0.0, 0.53, 0.012), -1.0), (self.on(len, 1.31, 0.012), 1.0)] {
            let first = b.pos.len() as u32;
            for (x, z, u, v) in [(-0.26, -0.056, 0.0, 0.0), (0.26, -0.056, 1.0, 0.0), (0.26, 0.056, 1.0, 1.0), (-0.26, 0.056, 0.0, 1.0)] {
                b.vert_uv(c + DVec3::new(x, 0.0, z), DVec3::Y * end, PLATE, [if end < 0.0 { u } else { 1.0 - u }, v]);
            }
            b.quad([first, first + 1, first + 2, first + 3]);
        }
        if self.coarse > 3.0 {
            return b;
        }
        for x in [0.62, -0.18] {
            // (the blades stand upright when they rest, as on most buses)
            let foot = self.on(x, self.face_z().0 - 0.02, 0.02);
            let blade: Vec<DVec3> = grid(0.12, 0.95, 0.12).into_iter().map(|h| self.on(x - 0.06, self.face_z().0 + h, 0.018)).collect();
            let mid = blade[blade.len() / 2];
            b.bar(&blade, 0.007, 4, SEAL);
            b.bar(&[foot, foot + DVec3::new(0.0, -0.03, 0.05), mid - DVec3::Y * 0.015], 0.009, 5, PLASTIC);
        }
        if self.near() {
            // (5 by 7 dots a letter, amber; a row from the top is five bits)
            const WORDS: [[u8; 7]; 9] = [
                [4, 12, 4, 4, 4, 4, 14],
                [14, 17, 1, 2, 4, 8, 31],
                [0; 7],
                [14, 17, 16, 16, 16, 17, 14],
                [31, 16, 16, 30, 16, 16, 31],
                [17, 25, 21, 19, 17, 17, 17],
                [31, 4, 4, 4, 4, 4, 4],
                [30, 17, 17, 30, 20, 18, 17],
                [31, 16, 16, 30, 16, 16, 31],
            ];
            // (painted on the old one's cloth, without gaps)
            let (p, m, dot) = if self.old { (0.0190, BLIND, 0.0097) } else { (0.0245, lamp([0.85, 0.36, 0.02], 1), 0.0095) };
            let (x0, z1) = (-0.5 * p * (WORDS.len() as f64 * 6.0 - 1.0), (self.sign_z().0 + self.sign_z().1) * 0.5 + p * 3.0);
            for (i, w) in WORDS.iter().enumerate() {
                for (j, bits) in w.iter().enumerate() {
                    for k in 0..5 {
                        if bits >> (4 - k) & 1 == 1 {
                            let c = self.on(x0 + p * (i * 6 + k) as f64, z1 - p * j as f64, 0.0025);
                            b.sheet(&[-1.0, 1.0], &[-1.0, 1.0], -DVec3::Y, m, |u, v| c + DVec3::new(u, 0.0, v) * dot);
                        }
                    }
                }
            }
        }
        b
    }
    fn cabin(&self) -> Piece {
        let l = &self.l;
        let mut p = Piece::new("interior", &[SHELL]);
        let id = DMat3::IDENTITY;
        let (seats, bars) = if self.old { (HIDE, CHROME) } else { (SEATS, POLE) };
        let w = l.hw - 0.07;
        let us = grid(-1.0, 1.0, 0.25);
        for (y0, y1, z) in [(-l.hl + 0.12, STEP.0, FLOOR), (STEP.0, l.hl - 0.1, STEP.1)] {
            p.sheet(&us, &grid(0.0, 1.0, 0.2), DVec3::Z, CARPET, |u, v| DVec3::new(u * self.half(mix(y0, y1, v), 1.0, 0.09), mix(y0, y1, v), z));
        }
        p.sheet(&us, &[0.0, 1.0], -DVec3::Y, bars, |u, v| DVec3::new(u * w, STEP.0, mix(STEP.1 - 0.03, STEP.1, v)));
        p.sheet(&us, &[0.0, 1.0], -DVec3::Y, CARPET, |u, v| DVec3::new(u * w, STEP.0, mix(FLOOR, STEP.1 - 0.03, v)));
        // the walls' inside under and over the glass, the ceiling with two rows of lamps
        let inner = Edge { gap: 0.0, roll: 0.0, depth: -1.0 };
        for s in [1.0, -1.0] {
            let mut q = Piece::default();
            let kerb = s < 0.0;
            self.cut(&mut q, (self.corner + 0.1, self.plan.len), (FLOOR, self.eaves()), 0.09, inner, 0.045, LINER, |a| (0.02 - self.from_arch(a.p.y, a.p.z)).max(-self.band(kerb, &a) - 0.01).max(-self.door(kerb, &a) - 0.01));
            p.add(&if kerb { q.mirrored("", |m| m) } else { q });
        }
        p.sheet(&us, &grid(-1.0, 1.0, 0.1), -DVec3::Z, LINER, |u, v| DVec3::new(u * self.half(v * (l.hl - 0.36), 1.0, 0.2), v * (l.hl - 0.36), l.top - 0.09 + 0.03 * (1.0 - u * u)));
        for s in [1.0, -1.0] {
            p.sheet(&[-1.0, 1.0], &grid(-1.0, 1.0, 0.5), -DVec3::Z, WHITE, |u, v| DVec3::new(s * 0.52 + u * 0.06, v * (l.hl - 0.6), l.top - 0.092));
            for y in [l.axle_f, l.axle_r] {
                // (boxes over the wheels, clear of the tyres)
                p.lump(DVec3::new(s * (l.hw - 0.265), y, 0.845), DVec3::new(0.205, 0.47, 0.03), id, 0.3, 4, LEATHER, |q| q);
                p.lump(DVec3::new(s * (l.hw - 0.455), y, 0.6), DVec3::new(0.02, 0.47, 0.26), id, 0.3, 4, LEATHER, |q| q);
            }
        }
        // the driver's place
        let (x, front, hip) = seat(l);
        let wheel = wheel(l);
        fitout::seat(&mut p, DVec3::new(x, front, hip), 0.24, FABRIC, true);
        p.lump(DVec3::new(x, front - 0.05, hip - 0.45), DVec3::new(0.3, 0.42, 0.2), id, 0.15, 4, DASH, |q| q);
        p.lump(DVec3::new(x - 0.02, wheel.y - 0.26, wheel.z - 0.14), DVec3::new(0.42, 0.13, 0.10), id, 0.3, 6, PLASTIC, |q| q);
        p.lump(DVec3::new(0.0, -l.hl + 0.32, 0.82), DVec3::new(w - 0.08, 0.17, 0.1), id, 0.25, 6, PLASTIC, |q| q);
        p.lump(DVec3::new(x, wheel.y - 0.19, wheel.z - 0.02), DVec3::new(0.2, 0.05, 0.05), id, 0.5, 5, GLOSS, |q| q);
        p.sheet(&[0.0, 0.5, 1.0], &[0.0, 0.5, 1.0], -DVec3::Y, LEATHER, |u, v| DVec3::new(mix(0.08, w - 0.02, u), front + 0.44, mix(FLOOR, 1.5, v)));
        p.bar(&[DVec3::new(0.08, front + 0.44, FLOOR), DVec3::new(0.08, front + 0.44, l.top - 0.1)], 0.017, 6, bars);
        // seats, and the bars to hold on to
        let mut place = |x: f64, y: f64| fitout::seat(&mut p, DVec3::new(x, y, if y > STEP.0 { STEP.1 } else { FLOOR } + 0.45), 0.2, seats, false);
        for y in [-1.25, -0.5, 0.25] {
            place(0.78, y);
            place(0.35, y);
        }
        for x in [-0.78, -0.35] {
            place(x, -1.05);
        }
        for y in [1.75, 2.45] {
            for x in [0.78, 0.35, -0.35, -0.78] {
                place(x, y);
            }
        }
        for x in [0.8, 0.4, 0.0, -0.4, -0.8] {
            place(x, 3.1);
        }
        let mut pole = |x: f64, y: f64, z: f64| p.bar(&[DVec3::new(x, y, z), DVec3::new(x, y, l.top - 0.1)], 0.016, 6, bars);
        for (x, y) in [(0.14, -1.0), (0.14, 0.5), (-0.14, -0.75), (-0.62, -0.62), (-0.62, 0.72), (-0.3, -2.55)] {
            pole(x, y, FLOOR);
        }
        for y in [1.4, 2.7] {
            pole(0.14, y, STEP.1);
            pole(-0.14, y, STEP.1);
        }
        for x in [0.14, -0.14] {
            p.bar(&[DVec3::new(x, -2.2, l.top - 0.28), DVec3::new(x, 2.9, l.top - 0.28)], 0.016, 6, bars);
        }
        p
    }
    /// Panes: windscreen, rear, and one side's.
    fn glass(&self, kerb: bool) -> [Piece; 3] {
        let len = self.plan.len;
        let (m, lift, far) = if self.near() { (CLEAR, -0.006, false) } else { (TINTED, 0.0, true) };
        let mut o = ["windscreen", "rear window", "side windows"].map(|n| Piece::new(n, &[SHELL, ROOF]));
        // (dark glass seen from further off: the black edge and the pillars are part of it)
        let more = 0.012;
        self.cut(&mut o[0], (0.0, self.corner + 0.05), (0.9, 2.3), 0.07, RAW, lift, m, |a| if far { (self.band(kerb, &a) - more).max(a.u - self.corner) } else { self.windscreen(&a) - 0.002 });
        self.cut(&mut o[1], (len - 0.95, len), (1.45, 2.35), 0.08, RAW, lift, m, |a| if far { self.band(kerb, &a) - more } else { self.rear_window(&a) - 0.002 });
        let z = (if kerb { self.l.floor } else { 1.1 }, 2.38);
        self.cut(&mut o[2], (self.corner - 0.02, self.s_at(3.4)), z, 0.06, RAW, lift, m, |a| if far { (self.band(kerb, &a).min(self.door(kerb, &a)) - more).max(self.corner - a.u - 0.01) } else { self.side_panes(kerb, &a) - 0.002 });
        o
    }
    /// Seen from across a square.
    fn distant(&self, kerb: bool) -> Piece {
        let len = self.plan.len;
        let mut p = Piece::new("car", &[]);
        self.cut(&mut p, (0.0, len), (self.l.floor, self.l.top), 0.03, RAW, 0.0, PAINT, |a| (-self.from_arch(a.p.y, a.p.z)).max(if self.old { a.p.z - 1.0 } else { -9.0 }));
        if self.old {
            self.cut(&mut p, (0.0, len), (0.98, self.l.top), 0.03, RAW, 0.0, CREAM, |a| 1.0 - a.p.z);
        }
        self.roof(&mut p);
        self.cut(&mut p, (0.0, len), (0.9, 2.4), 0.025, RAW, 0.012, TINTED, |a| self.band(kerb, &a));
        if kerb {
            self.cut(&mut p, (self.s_at(-3.5), self.s_at(0.75)), (self.l.floor, 2.4), 0.025, RAW, 0.013, TINTED, |a| self.door(kerb, &a));
        }
        self.cut(&mut p, (0.0, 0.9), (2.2, if self.old { 2.5 } else { 2.6 }), 0.03, RAW, 0.012, GLOSS, |a| self.sign(&a));
        self.cut(&mut p, (0.5, 1.1), (0.6, 0.9), 0.012, RAW, 0.012, lamp([0.32, 0.33, 0.34], 2), |a| self.headlamp(&a));
        self.cut(&mut p, (len - 1.1, len - 0.8), (0.6, 1.4), 0.012, RAW, 0.012, lamp(RED, 4), |a| if self.old { (len - a.u - 0.90).hypot(a.p.z - 0.86) - 0.09 } else { self.taillamp(&a) });
        self.cut(&mut p, (len - 0.75, len), (0.6, 1.25), 0.03, RAW, 0.012, PLASTIC, |a| self.louvres(&a));
        p
    }
}

/// The body without its wheels, in pieces (skin.rs hangs them on their nodes). `other`: a left lamp's stuff on the right.
pub fn pieces(l: &Look, r: f64, old: bool, coarse: f64, other: fn(Mat) -> Mat) -> Vec<Piece> {
    let b = Bus::new(*l, r, old, coarse);
    // the left side as made, the right one mirrored: that is where the kerb is
    let pair = |f: &dyn Fn(bool) -> Piece| {
        let (mut p, q) = (f(false), f(true));
        p.add(&q.mirrored(&q.name, other));
        p
    };
    if coarse > 8.0 {
        return vec![pair(&|k| b.distant(k))];
    }
    let mut out: Vec<Piece> = vec![];
    let (left, right) = (b.side(false), b.side(true));
    for (mut p, q) in left.into_iter().zip(right) {
        p.add(&q.mirrored(&q.name, other));
        out.push(p);
    }
    out.push(b.middle());
    for (i, p) in b.lamps().into_iter().enumerate() {
        for (k, mut q) in [(0, p.clone()), (1, p.mirrored(&p.name, other))] {
            q.breaks(LAMPS[i * 2 + k], 0);
            out.push(q);
        }
    }
    let ([mut front, mut rear, mut side], [f2, r2, s2]) = (b.glass(false), b.glass(true));
    front.add(&f2.mirrored("", other));
    rear.add(&r2.mirrored("", other));
    let mut kerb = s2.mirrored("side windows", other);
    for (i, p) in [&mut front, &mut rear, &mut side, &mut kerb].into_iter().enumerate() {
        p.breaks(PANES[i], 0);
    }
    out.extend([front, rear, side, kerb]);
    if b.near() {
        out.push(b.cabin());
        out.push(fitout::steering_wheel(wheel(l), 0.75, &[SHELL], false));
    }
    out
}
