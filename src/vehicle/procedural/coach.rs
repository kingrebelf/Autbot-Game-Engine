//! The coachwork of the built-in cars: the surfaces they are pressed from and the panels cut out of them (sheet.rs).
//!
//! Three surfaces make a body. The flank runs round the car from the middle of the nose to the middle of the tail, so a
//! lamp can wrap round a corner; the deck is the bonnet, the wings' tops and the boot; the glasshouse stands on it. All is
//! made for the car's left and mirrored.

use super::look::Look;
use super::piece::*;
use super::sheet::*;
use glam::{DMat3, DVec2, DVec3};

pub(crate) fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

pub(crate) fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A smooth line through points (x, y), level beyond its ends.
pub(crate) fn curve(pts: &[(f64, f64)], x: f64) -> f64 {
    let n = pts.len();
    if x <= pts[0].0 {
        return pts[0].1;
    }
    if x >= pts[n - 1].0 {
        return pts[n - 1].1;
    }
    let i = pts.windows(2).position(|w| x <= w[1].0).unwrap();
    let slope = |k: usize| {
        let s = |a: usize, b: usize| (pts[b].1 - pts[a].1) / (pts[b].0 - pts[a].0);
        if k == 0 {
            s(0, 1)
        } else if k == n - 1 {
            s(n - 2, n - 1)
        } else {
            let (a, b) = (s(k - 1, k), s(k, k + 1));
            // (no overshoot: a flat stays flat)
            if a * b <= 0.0 { 0.0 } else { 2.0 * a * b / (a + b) }
        }
    };
    let (a, b) = (pts[i], pts[i + 1]);
    let h = b.0 - a.0;
    let t = (x - a.0) / h;
    let (m0, m1) = (slope(i) * h, slope(i + 1) * h);
    let (t2, t3) = (t * t, t * t * t);
    a.1 * (2.0 * t3 - 3.0 * t2 + 1.0) + m0 * (t3 - 2.0 * t2 + t) + b.1 * (3.0 * t2 - 2.0 * t3) + m1 * (t3 - t2)
}

/// A closed outline seen from above, |x/b|^m + |y/a|^p = 1 about (0, yc): its left half from the front's middle to the
/// rear's, by the way along it.
#[derive(Clone)]
pub(crate) struct Outline {
    a: f64,
    b: f64,
    p: f64,
    m: f64,
    yc: f64,
    /// `on`'s parameter by equal steps along the line
    th: Vec<f64>,
    pub len: f64,
}

impl Outline {
    pub(crate) fn new(a: f64, b: f64, p: f64, m: f64, yc: f64) -> Outline {
        let mut o = Outline { a, b, p, m, yc, th: vec![], len: 0.0 };
        let n = 20000;
        let th = |i: usize| i as f64 / n as f64;
        let mut s = vec![0.0];
        let mut q = o.on(th(0));
        for i in 1..=n {
            let r = o.on(th(i));
            s.push(s[i - 1] + r.distance(q));
            q = r;
        }
        o.len = s[n];
        let k = 5000;
        let mut j = 0;
        o.th = (0..=k)
            .map(|i| {
                let want = o.len * i as f64 / k as f64;
                while j + 1 < n && s[j + 1] < want {
                    j += 1;
                }
                let t = ((want - s[j]) / (s[j + 1] - s[j]).max(1e-12)).clamp(0.0, 1.0);
                mix(th(j), th(j + 1), t)
            })
            .collect();
        o
    }
    /// A point by a parameter 0..1: across the front, along the side, across the rear.
    pub(crate) fn on(&self, t: f64) -> DVec2 {
        const K: f64 = 0.86;
        let end = |x: f64| (1.0 - x.powf(self.m)).max(0.0).powf(1.0 / self.p);
        let yk = end(K);
        let (x, y) = if t < 0.3 {
            let x = K * (t / 0.3).max(0.0);
            (x, -end(x))
        } else if t > 0.7 {
            let x = K * ((1.0 - t) / 0.3).max(0.0);
            (x, end(x))
        } else {
            let y = mix(-yk, yk, (t - 0.3) / 0.4);
            ((1.0 - y.abs().powf(self.p)).powf(1.0 / self.m), y)
        };
        DVec2::new(self.b * x, self.yc + self.a * y)
    }
    pub(crate) fn angle(&self, s: f64) -> f64 {
        let k = (s / self.len).clamp(0.0, 1.0) * (self.th.len() - 1) as f64;
        let i = (k as usize).min(self.th.len() - 2);
        mix(self.th[i], self.th[i + 1], k - i as f64)
    }
    pub(crate) fn out(&self, q: DVec2) -> DVec2 {
        let (x, y) = (q.x / self.b, (q.y - self.yc) / self.a);
        DVec2::new(self.m * x.abs().powf(self.m - 1.0) / self.b * x.signum(), self.p * y.abs().powf(self.p - 1.0) / self.a * y.signum()).normalize_or(DVec2::X)
    }
    /// About how far outside it a point is.
    pub(crate) fn dist(&self, q: DVec2) -> f64 {
        let r = DVec2::new(q.x.abs(), q.y - self.yc);
        if r.length() < 1e-6 {
            return -self.a.min(self.b);
        }
        // the point of the outline on the ray from the middle, by Newton's method from outside
        let (x, y) = (r.x / self.b, r.y.abs() / self.a);
        let mut k = 1.0 / x.max(y);
        for _ in 0..12 {
            let (u, v) = ((x * k).powf(self.m), (y * k).powf(self.p));
            k -= (u + v - 1.0) * k / (self.m * u + self.p * v);
        }
        let on = DVec2::new(r.x * k, self.yc + r.y * k);
        (DVec2::new(q.x.abs(), q.y) - on).dot(self.out(on))
    }
    /// The way along it to where it faces a direction (0 ahead, 1 sideways, 2 back).
    fn facing(&self, k: f64) -> f64 {
        let want = k * std::f64::consts::FRAC_PI_2;
        let (mut lo, mut hi) = (0.0, self.len);
        for _ in 0..40 {
            let s = (lo + hi) * 0.5;
            let n = self.out(self.on(self.angle(s)));
            if n.x.atan2(-n.y) < want { lo = s } else { hi = s }
        }
        lo
    }
}

/// How far a van's rear bumper stands out from its doors, metres.
const STEP: f64 = 0.05;

/// Everything the panels are cut to.
pub struct Coach {
    pub l: Look,
    pub kind: &'static str,
    pub van: bool,
    /// tyre radius
    pub r: f64,
    round: Outline,
    base: Outline,
    top: Outline,
    /// where the glasshouse's front and rear corners are, along its foot
    qa: f64,
    qc: f64,
    /// metres between grid lines, as a share of the full model's
    pub coarse: f64,
}

/// Radii the flank turns over into the deck with: side, front, rear.
const TURN: [f64; 3] = [0.075, 0.12, 0.06];
/// Share of the flank's parameter below the turn, and of its height.
const W0: f64 = 0.78;
const H0: f64 = 0.84;
/// Width of the wing's strip between the rear door and the wheel arch.
const DOGLEG: f64 = 0.05;
/// The row of a flank's grid that follows the line along the side (`along_line`).
const LINE: f64 = 0.70 / H0 * W0;
/// The same for the glasshouse, and how wide its turn into the roof is.
const V0: f64 = 0.86;
const RAIL: f64 = 0.085;
/// Room between the tyre and the arch.
const ARCH: f64 = 0.042;

impl Coach {
    pub fn new(l: Look, kind: &str, r: f64, coarse: f64) -> Coach {
        let van = kind == "van";
        let round = Outline::new(l.hl, l.hw, l.corner.0, l.corner.1, 0.0);
        // foot of the glasshouse: the screens bow out at the middle
        let (f0, f1) = if van { (l.cowl - 0.1, l.hl - 0.06) } else { (l.cowl - 0.1, l.tail + 0.05) };
        let (t0, t1) = if van { (l.roof_f - 0.07, l.hl - 0.15) } else { (l.roof_f - 0.07, l.roof_r + 0.05) };
        let (p, m) = if van { (14.0, 3.4) } else { (9.0, 2.9) };
        let base = Outline::new((f1 - f0) * 0.5, l.hw - if van { 0.026 } else { 0.078 }, p, m, (f0 + f1) * 0.5);
        let top = Outline::new((t1 - t0) * 0.5, l.hw - if van { 0.095 } else { l.tumble + 0.03 }, p, m, (t0 + t1) * 0.5);
        let (qa, qc) = (base.facing(0.52), base.facing(1.5));
        Coach { l, kind: match kind { "van" => "van", "hatch" => "hatch", "estate" => "estate", "suv" => "suv", "pickup" => "pickup", "classic" => "classic", _ => "sedan" }, van, r, round, base, top, qa, qc, coarse }
    }
    /// How a panel's edge is finished in this model: from afar only the gap is left, and further off nothing.
    fn edge(&self, e: Edge) -> Edge {
        if self.coarse < 2.0 {
            e
        } else if self.coarse < 4.5 {
            // (its rolled edge is still paint, only darker: the whole of it as gap made lines three times too thick)
            Edge { gap: e.gap + e.roll * 0.35, roll: 0.0, depth: e.depth.min(0.0) }
        } else {
            Edge { gap: 0.0, roll: 0.0, depth: e.depth.min(0.0) }
        }
    }
    fn step(&self, s: f64) -> f64 {
        s * self.coarse
    }
    pub fn arch_r(&self) -> f64 {
        self.r + ARCH
    }

    // ------------------------------------------------------------ surfaces

    /// The passenger cars of today: tight turns, a crisp line along the side.
    fn modern(&self) -> bool {
        !self.van && !self.classic()
    }
    /// How far in from the outline the flank has turned into the deck: at the side, the nose (`kf`) and the tail (`kr`).
    fn turn(&self, kf: f64, kr: f64) -> f64 {
        let t = if self.van { [0.02, TURN[1], 0.04] } else if self.modern() { [0.062, 0.078, 0.05] } else { TURN };
        t[0] * (1.0 - kf - kr) + t[1] * kf + t[2] * kr
    }
    /// Height of the deck at a place.
    pub fn deck(&self, x: f64, y: f64) -> f64 {
        let l = &self.l;
        let u = (x / l.hw).abs().min(1.0);
        let ahead = smooth(0.0, 0.35, l.cowl - y);
        let mut z = l.shoulder(y) + 0.045 * (1.0 - u * u);
        // two creases along the bonnet
        let xc = mix(0.36, 0.56, ((y + l.hl) / (l.cowl + l.hl)).clamp(0.0, 1.0)) * l.hw / 0.9;
        let d = (x.abs() - xc) / 0.05;
        z += ahead * if self.modern() { 0.011 } else { 0.007 } * (-((d * d + 0.02).sqrt() - 0.02f64.sqrt()) * if x.abs() > xc { 0.6 } else { 1.6 }).exp();
        // the bonnet stays high and turns down at the grille
        let nose = ((l.cowl - y) / (l.cowl + l.hl)).clamp(0.0, 1.0);
        if self.classic() {
            // the bonnet stands up between the wings
            z += 0.045 * ahead * (1.0 - smooth(0.45, 0.80, u)) + 0.018 * smooth(0.72, 0.86, u);
        }
        if self.modern() {
            // (a flat bonnet that ends in a clear edge over the grille)
            return z + 0.022 * smooth(0.0, 0.7, nose) - 0.04 * nose.powi(5);
        }
        z + 0.05 * smooth(0.0, 0.8, nose) - 0.035 * nose.powi(6)
    }
    fn deck_at(&self, x: f64, y: f64) -> DVec3 {
        DVec3::new(x, y, self.deck(x, y))
    }
    /// How far a point of the flank stands from the wheel arches' edge (negative in the opening).
    pub(crate) fn from_arch(&self, y: f64, z: f64) -> f64 {
        let ra = self.arch_r();
        [self.l.axle_f, self.l.axle_r].map(|a| (y - a).hypot(z - self.r) - ra).into_iter().fold(9.0, f64::min)
    }
    /// Height of the line along the side, as a share of the flank's.
    fn rise(y: f64) -> f64 {
        0.70 + 0.05 * ((y + 0.8) / 2.6).clamp(-0.4, 1.0)
    }
    /// The flank's parameter `w` moved so that the row at `LINE` runs along the side's line: a crease that crosses
    /// the cells of a grid comes out as a row of small dents.
    fn along_line(&self, s: f64, w: f64) -> f64 {
        let t = if s > self.round.len { 2.0 * self.round.len - s } else { s.abs() };
        let c = Self::rise(self.round.on(self.round.angle(t)).y) / H0 * W0;
        if w < LINE {
            w * c / LINE
        } else if w < W0 {
            c + (w - LINE) * (W0 - c) / (W0 - LINE)
        } else {
            w
        }
    }
    /// The flank: `s` metres round the outline from the middle of the nose, `w` 0 at the sill, 1 where the deck begins.
    pub fn flank(&self, s: f64, w: f64) -> DVec3 {
        let l = &self.l;
        // (past the middle the other half begins)
        let sign = if s < 0.0 { -1.0 } else { 1.0 };
        let (s, sign) = if s > self.round.len { (2.0 * self.round.len - s, -1.0) } else { (s.abs(), sign) };
        let p = self.round.on(self.round.angle(s));
        let n = self.round.out(p);
        let kf = smooth(0.35, 0.95, -n.y);
        let kr = smooth(0.35, 0.95, n.y);
        let ks = 1.0 - kf - kr;
        let turn = self.turn(kf, kr);
        let q2 = p - n * turn;
        let z2 = self.deck(q2.x, q2.y);
        let z0 = l.floor - 0.015 * kf + 0.03 * kr;
        let side: &[(f64, f64)] = if self.van {
            &[(0.0, 0.055), (0.08, 0.030), (0.2, 0.015), (0.45, 0.0), (0.7, 0.007), (0.84, 0.017), (1.0, 0.032)]
        } else if self.classic() {
            &[(0.0, 0.075), (0.07, 0.048), (0.16, 0.03), (0.35, 0.008), (0.55, 0.0), (0.7, 0.006), (0.84, 0.024), (1.0, 0.06)]
        } else {
            &[(0.0, 0.07), (0.07, 0.036), (0.16, 0.026), (0.3, 0.02), (0.55, 0.0), (0.7, 0.003), (0.84, 0.024), (1.0, 0.054)]
        };
        let front = [(0.0, 0.11), (0.08, 0.05), (0.2, 0.012), (0.36, 0.0), (0.48, 0.006), (0.62, 0.028), (0.84, 0.062), (1.0, 0.10)];
        let front = if self.modern() { [(0.0, 0.11), (0.08, 0.05), (0.2, 0.012), (0.36, 0.0), (0.48, 0.004), (0.62, 0.016), (0.84, 0.036), (1.0, 0.056)] } else { front };
        let rear = if self.van { [(0.0, 0.08), (0.08, 0.03), (0.2, 0.004), (0.38, 0.0), (0.46, 0.02), (0.6, 0.03), (0.84, 0.032), (1.0, 0.036)] } else { [(0.0, 0.11), (0.1, 0.045), (0.24, 0.008), (0.38, 0.0), (0.5, 0.012), (0.62, 0.032), (0.84, 0.036), (1.0, 0.04)] };
        let prof = |h: f64| ks * curve(side, h) + kf * curve(&front, h) + kr * curve(&rear, h);
        let hz = |h: f64| z0 + (z2 - z0) * h;
        let (inset, z) = if w <= W0 {
            let h = w / W0 * H0;
            (prof(h), hz(h))
        } else {
            let t = (w - W0) / (1.0 - W0);
            let a = (prof(H0), hz(H0));
            let e = 0.01;
            let slope = (prof(H0) - prof(H0 - e)) / e;
            let bi = (a.0 + slope * (1.0 - H0)).min(turn * 0.7);
            let qb = p - n * bi;
            let b = (bi, self.deck(qb.x, qb.y) - 0.002);
            let c = (turn, z2);
            let f = |a: f64, b: f64, c: f64| (1.0 - t).powi(2) * a + 2.0 * t * (1.0 - t) * b + t * t * c;
            (f(a.0, b.0, c.0), f(a.1, b.1, c.1))
        };
        // the line along the side, the hollow over the sill, the arches' flare
        let h = (z - z0) / (z2 - z0);
        let mut puff = 0.0;
        if !self.van {
            let rise = Self::rise(p.y);
            let d = (h - rise) / 0.05;
            let fade = smooth(-l.hl + 0.25, -l.hl + 0.9, p.y) * (1.0 - smooth(l.hl - 0.6, l.hl - 0.15, p.y));
            // (0 at the crest itself, so that both sides meet there; rounded over 3 mm; the metal over it falls in quickly, that under it is drawn in slowly)
            puff += if self.classic() { 0.0 } else { 0.0138 } * (-((d * d + 0.008).sqrt() - 0.008f64.sqrt()) * if d > 0.0 { 0.95 } else { 0.34 }).exp() * ks * fade;
            let dd = (h - 0.22) / 0.09;
            puff -= 0.012 * (-dd * dd).exp() * smooth(0.12, 0.5, self.from_arch(p.y, z)) * ks;
        } else if ks > 0.5 {
            // a pressing along the van's side (shallow and wide: a sharp one mirrors the horizon three times over)
            puff -= 0.005 * (smooth(0.49, 0.56, h) - smooth(0.60, 0.67, h)) * smooth(0.06, 0.12, self.from_arch(p.y, z));
        }
        if self.pickup() && p.y > 0.0 {
            // the tailgate: a wide panel pressed in between its rims
            puff -= 0.011 * smooth(0.0, 0.03, -slab(self.round.len - s, z, (0.0, l.deck - 0.265), (self.lid() - 0.07, 0.085), 0.03)) * kr;
        }
        let da = self.from_arch(p.y, z).max(0.0);
        puff += 0.016 * (-(da / 0.055).powi(2)).exp() * ks;
        let o = p - n * (inset - puff);
        DVec3::new(o.x * sign, o.y, z)
    }
    /// The flank's parameter at a height.
    pub(crate) fn w_at(&self, s: f64, z: f64) -> f64 {
        let (a, b) = (self.flank(s, 0.0).z, self.flank(s, W0).z);
        (z - a) / (b - a) * W0
    }
    /// The place round the outline that is `y` along the side.
    pub(crate) fn s_at(&self, y: f64) -> f64 {
        let (mut lo, mut hi) = (0.0, self.round.len);
        for _ in 0..40 {
            let m = (lo + hi) * 0.5;
            if self.round.on(self.round.angle(m)).y < y { lo = m } else { hi = m }
        }
        lo
    }
    pub fn roof(&self, x: f64, y: f64) -> f64 {
        let u = x / self.top.b;
        let v = (y - self.top.yc) / self.top.a;
        let (cx, cy) = if self.van { (0.05, 0.02) } else { (0.055, 0.03) };
        self.l.top - cx * u * u - cy * v * v
    }
    /// The glasshouse: `q` metres along its foot from the middle of the windscreen, `v` 0 at the foot, 1 where the roof
    /// begins.
    pub fn house(&self, q: f64, v: f64) -> DVec3 {
        let sign = if q < 0.0 { -1.0 } else { 1.0 };
        let (q, sign) = if q > self.base.len { (2.0 * self.base.len - q, -1.0) } else { (q.abs(), sign) };
        let th = self.base.angle(q);
        let a = self.base.on(th);
        let na = self.base.out(a);
        let b = self.top.on(th);
        let nb = self.top.out(b);
        let c = b - nb * RAIL;
        let a = a.extend(self.deck(a.x, a.y) - 0.012);
        let b = b.extend(self.roof(b.x, b.y));
        let c = c.extend(self.roof(c.x, c.y));
        let bow = |v: f64| na.lerp(nb, v).extend(0.0) * (if self.van { 0.02 } else { 0.035 } * 4.0 * v * (1.0 - v));
        let cut = 1.0 - (0.1 / (b - a).length()).min(0.3);
        let p = if v <= V0 {
            let t = v / V0 * cut;
            a.lerp(b, t) + bow(t)
        } else {
            let t = (v - V0) / (1.0 - V0);
            let a1 = a.lerp(b, cut) + bow(cut);
            // (the bow's slope at the join is carried into the turn)
            let e = (a.lerp(b, cut) + bow(cut)) - (a.lerp(b, cut - 0.01) + bow(cut - 0.01));
            let b1 = a1 + e * ((1.0 - cut) / 0.01);
            a1 * (1.0 - t).powi(2) + b1 * (2.0 * t * (1.0 - t)) + c * (t * t)
        };
        DVec3::new(p.x * sign, p.y, p.z)
    }
    /// Metres from the foot of the glasshouse to its top edge at `q`.
    fn slant(&self, q: f64) -> f64 {
        self.house(q, 0.0).distance(self.house(q, V0))
    }

    // ------------------------------------------------------------ lines the panels are cut along

    /// The half of the car's length round the outline.
    pub fn len(&self) -> f64 {
        self.round.len
    }
    /// Door edges along the car, front to back.
    pub fn doors(&self) -> &'static [f64] {
        match self.kind {
            "van" => &[-1.40, -0.36, 0.84],
            "hatch" => &[-0.52, 0.50, 1.24],
            "classic" => &[-0.60, 0.36, 1.12],
            "suv" => &[-0.54, 0.48, 1.30],
            // (the last is the gap between cab and bed)
            "pickup" => &[-0.82, 0.12, 0.90, 0.985],
            _ => &[-0.55, 0.46, 1.32],
        }
    }
    fn pickup(&self) -> bool {
        self.kind == "pickup"
    }
    /// Lamps and grille of a working vehicle: upright, square.
    fn square(&self) -> bool {
        self.van || self.pickup()
    }
    /// The opening of a pickup's bed: seen from above, metres outside it.
    fn bed(&self, x: f64, y: f64) -> f64 {
        let l = &self.l;
        slab(x, y, (0.0, (1.08 + l.hl - 0.12) * 0.5), (l.hw - 0.13, (l.hl - 0.12 - 1.08) * 0.5), 0.06)
    }
    /// Its floor and walls, the boxes over the wheels: painted steel like the body, pressed into ribs.
    fn load_bed(&self, b: &mut Piece) {
        let l = &self.l;
        let (y0, y1, x, z) = (1.08, l.hl - 0.12, l.hw - 0.13, l.floor + 0.42);
        let top = |x: f64, y: f64| self.deck(x, y) - 0.002;
        let wall = |y: f64| x.min(l.half_width(y) - 0.12);
        let near = self.coarse < 1.5;
        let (along, floor) = (grid(y0, y1, self.step(0.1)), grid(y0, y1, self.step(0.25)));
        // ribs along the floor, 12 cm apart: the flat, the flank, the crest, the flank
        const PITCH: f64 = 0.12;
        let across: Vec<f64> = if near { (0..=(x / PITCH) as usize).flat_map(|i| [0.0, 0.22, 0.32, 0.68, 0.78].map(|t| (i as f64 + t) * PITCH)).filter(|q| *q < x).chain([x]).collect() } else { grid(0.0, x, self.step(0.2)) };
        let rib = |q: f64| {
            let t = (q / PITCH).fract();
            0.016 * smooth(0.22, 0.32, t) * (1.0 - smooth(0.68, 0.78, t)) * f64::from(near && q < x - 0.03)
        };
        for i in across.windows(2) {
            // (cell by cell, so that a rib's flank keeps its own slant and catches the light)
            let slant = (rib(i[1]) - rib(i[0])) / (i[1] - i[0]);
            b.sheet(i, &floor, DVec3::new(-slant, 0.0, 1.0), BED, |q, y| DVec3::new(q.min(wall(y)), y, z + rib(q)));
        }
        // the side: a long pressing between two ledges
        let steps: &[(f64, f64)] = if near { &[(0.0, 0.0), (0.16, 0.0), (0.22, 0.011), (0.68, 0.011), (0.74, 0.0), (1.0, 0.0)] } else { &[(0.0, 0.0), (1.0, 0.0)] };
        for i in steps.windows(2) {
            b.sheet(&along, &[0.0, 1.0], -DVec3::X, BED, |y, v| DVec3::new(wall(y) - 0.012 + mix(i[0].1, i[1].1, v), y, mix(z, top(wall(y), y), mix(i[0].0, i[1].0, v))));
        }
        // the wall behind the cab with upright ribs, the tailgate's inside with a panel
        for (y, out) in [(y0, 1.0), (y1, -1.0)] {
            let k = wall(y) / x;
            let us = if near { across.clone() } else { vec![0.0, x] };
            let rib = |q: f64, v: f64| if out > 0.0 { rib(q) * 1.2 } else { 0.012 * f64::from(near) * (1.0 - smooth(0.70, 0.74, q / x)) } * smooth(0.1, 0.16, v) * (1.0 - smooth(0.80, 0.86, v));
            let vs: &[f64] = if near { &[0.0, 0.1, 0.16, 0.5, 0.80, 0.86, 1.0] } else { &[0.0, 1.0] };
            b.sheet(&us, vs, DVec3::Y * out, BED, |q, v| DVec3::new(q * k, y + out * rib(q, v), mix(z, top(q * k, y), v)));
        }
        if self.coarse < 4.5 {
            // over a wheel: round like the arch below it, which it hides, its inner edge rounded off
            let (a, big, xi) = (l.axle_r, self.arch_r() + 0.07, l.hw - 0.42);
            let us = grid(0.0, std::f64::consts::PI, self.step(0.13));
            let rim: &[(f64, f64)] = if near { &[(x + 0.02, 0.0), (xi + 0.02, 0.0), (xi - 0.002, -0.005), (xi - 0.016, -0.016), (xi - 0.022, -0.03)] } else { &[(x + 0.02, 0.0), (xi - 0.022, 0.0)] };
            let over = |t: f64, k: (f64, f64)| DVec3::new(k.0, a - (big + k.1) * t.cos(), (self.r + (big + k.1) * t.sin()).max(z - 0.01));
            let rows: Vec<f64> = (0..rim.len()).map(|i| i as f64).collect();
            let at = |v: f64| {
                let i = (v.max(0.0) as usize).min(rim.len() - 2);
                let t = v - i as f64;
                (mix(rim[i].0, rim[i + 1].0, t), mix(rim[i].1, rim[i + 1].1, t))
            };
            b.sheet_by(&us, &rows, |q| DVec3::new(xi - q.x, q.y - a, (q.z - self.r).max(0.05)), BED, |t, v| over(t, at(v)));
            b.sheet(&us, &[0.0, 1.0], -DVec3::X, BED, |t, v| {
                let q = over(t, rim[rim.len() - 1]);
                DVec3::new(q.x, q.y, mix(q.z, z - 0.01, v))
            });
        }
        if near {
            // rings to lash a load to, a plastic cap over the rails
            for y in [y0 + 0.16, y1 - 0.16] {
                let c = DVec3::new(wall(y) - 0.02, y, z + 0.1);
                ring(b, c, DVec3::Y, 0.022, 0.005, 10, CAST);
            }
            self.top_skin(b, (x - 0.06, l.hw), (y0 + 0.01, y1 - 0.01), 0.03, Edge { gap: 0.0, roll: 0.003, depth: 0.004 }, 0.004, PLASTIC, |a| both((a.p.x - wall(a.p.y) - 0.036).abs() - 0.034, (a.p.y - (y0 + y1) * 0.5).abs() - (y1 - y0) * 0.5 + 0.02, 0.01));
        }
    }
    /// What a pickup carries at its tail: the gate's gaps over the top, its handle, the step of the bumper.
    fn gate(&self, b: &mut Piece, r: &mut Piece) {
        let l = &self.l;
        let len = self.round.len;
        let w = self.lid();
        if self.coarse > 4.5 {
            return;
        }
        let near = self.coarse < 1.5;
        self.top_skin(b, (w - 0.02, w + 0.02), (l.hl - 0.13, l.hl), 0.02, RAW, 0.0012, GAP, |a| self.off_deck(a.p).max((a.p.x - w).abs() - 0.0035));
        let at = |t: f64, z: f64, d: f64| {
            let q = self.flank(len - t, self.w_at(len - t, z));
            q + self.round.out(DVec2::new(q.x, q.y)).extend(0.0) * d
        };
        // the handle: a dark cup in the gate, the lever across it
        let z = l.deck - 0.115;
        self.skin(b, (len - 0.16, len), (0.5, 1.0), (0.02, 0.01), RAW, 0.0015, GLOSS, |a| slab(len - a.u, a.p.z, (0.0, z), (0.135, 0.042), 0.02));
        if near {
            let line: Vec<DVec3> = grid(0.0, 0.1, 0.05).into_iter().map(|t| at(t, z + 0.012, 0.012)).collect();
            b.bar(&line, 0.011, 8, PLASTIC);
        }
        // the step: a ledge of ribbed plastic over the bumper
        let z = self.rear_joint(0.0) - 0.022;
        for (t0, t1) in [(0.0, 0.30), (0.32, w - 0.02)] {
            let ts = grid(t0, t1, self.step(0.08));
            r.sheet(&ts, &[0.0, 0.5, 1.0], DVec3::Z, PLASTIC, |t, v| at(t, z, mix(-0.03, 0.045, v)) - DVec3::Z * 0.004 * v * v);
            r.sheet_by(&ts, &[0.0, 0.3, 1.0], |q| self.round.out(DVec2::new(q.x, q.y)).extend(0.0), PLASTIC, |t, v| at(t, z, 0.045 - 0.05 * v * v) - DVec3::Z * (0.004 + 0.045 * v));
            if near {
                for k in 0..4 {
                    let line: Vec<DVec3> = grid(t0 + 0.02, t1 - 0.02, 0.1).into_iter().map(|t| at(t, z, 0.004 + 0.011 * k as f64) + DVec3::Z * 0.001).collect();
                    r.bar(&line, 0.0025, 4, PLASTIC);
                }
            }
        }
    }
    /// A car of the 1950s and 60s: round lamps, chromed bumpers, a bonnet between its wings.
    pub(super) fn classic(&self) -> bool {
        self.kind == "classic"
    }
    fn suv(&self) -> bool {
        self.kind == "suv"
    }
    /// Half the bonnet's width at `y`.
    fn hood_w(&self, y: f64) -> f64 {
        let t = ((y + self.l.hl) / (self.l.cowl + self.l.hl)).clamp(0.0, 1.0);
        self.l.hw * self.l.hood_edge * mix(0.86, 1.0, smooth(0.0, 0.8, t))
    }
    /// Height where the nose's face ends and the bonnet begins; the headlamps hang under it.
    fn brow(&self, s: f64) -> f64 {
        let n = self.l.nose - 0.045;
        n + 0.02 * smooth(0.3, 0.9, s) + 0.05 * smooth(0.75, 1.3, s)
    }
    /// The headlamp's lower edge, along which the bumper is cut as well.
    fn chin(&self, s: f64) -> f64 {
        if self.classic() { self.brow(s) - 0.235 } else if self.square() { self.brow(s) - 0.17 } else { self.brow(s) - mix(0.075, 0.125, smooth(0.35, 0.95, s)) }
    }
    /// The joint between the front bumper and the wing: along the lamp's lower edge, then down to the wheel arch, which it
    /// meets well below the top.
    fn front_joint(&self, s: f64, y: f64) -> f64 {
        if self.classic() {
            return self.chin(s);
        }
        let ra = self.arch_r();
        let end = self.lamp_end();
        self.to_arch(self.chin(s), y, end, (self.l.axle_f - ra * 0.80).max(end + 0.06))
    }
    /// How far back the headlamp reaches.
    fn lamp_end(&self) -> f64 {
        let s = if self.square() { 1.02 } else { 1.08 } * self.l.hw / 0.9 + 0.01;
        self.round.on(self.round.angle(s)).y
    }
    /// `z`, falling between `from` and `to` (where the wheel arch is 0.6 of its radius over the hub) and on beyond it.
    fn to_arch(&self, z: f64, y: f64, from: f64, to: f64) -> f64 {
        let t = ((y - from) / (to - from)).clamp(0.0, 1.6);
        z + (self.r + self.arch_r() * 0.60 - z) * t.powf(1.6)
    }
    /// The middle of a round headlamp and its radius.
    fn eye(&self) -> (f64, f64, f64) {
        let s = 0.70 * self.l.hw / 0.9;
        (s, self.brow(s) - 0.115, 0.092)
    }
    fn headlamp(&self, s: f64, z: f64) -> f64 {
        if self.classic() {
            let (c, h, r) = self.eye();
            return (s - c).hypot(z - h) - r;
        }
        let (s0, s1) = if self.square() { (0.56, 1.02) } else { (0.40, 1.08) };
        let k = self.l.hw / 0.9;
        // (the ends lean with the wing)
        let a = both(z - self.brow(s), self.chin(s) - z, 0.012);
        let lean = (z - self.chin(s)) * 0.8;
        both(a, both(s0 * k + lean * 0.5 - s, s - s1 * k - lean, 0.02), 0.02)
    }
    fn grille_h(&self) -> f64 {
        if self.classic() { 0.19 } else if self.pickup() { 0.28 } else if self.van { 0.2 } else { 0.205 }
    }
    fn grille(&self, s: f64, z: f64) -> f64 {
        let k = self.l.hw / 0.9;
        let (hi, lo) = (self.brow(0.0) - 0.012, self.brow(0.0) - self.grille_h());
        let t = ((z - lo) / (hi - lo)).clamp(0.0, 1.0);
        let hw = if self.classic() { mix(0.42, 0.46, t) } else if self.square() { 0.5 } else { mix(0.27, 0.385, smooth(0.0, 0.75, t)) } * k;
        both(s.abs() - hw, (z - (hi + lo) * 0.5).abs() - (hi - lo) * 0.5, 0.03)
    }
    fn intake(&self, s: f64, z: f64) -> f64 {
        if self.classic() {
            return 1.0;
        }
        let k = self.l.hw / 0.9;
        let lo = self.l.floor + 0.045;
        let hi = lo + if self.van { 0.12 } else { 0.095 };
        both(s.abs() - (0.62 + (z - lo) * 0.5) * k, (z - (hi + lo) * 0.5).abs() - (hi - lo) * 0.5, 0.025)
    }
    /// The dark corner beside the intake.
    fn fog(&self, s: f64, z: f64) -> f64 {
        if self.classic() {
            return 1.0;
        }
        let k = self.l.hw / 0.9;
        let c = self.l.floor + 0.17;
        slab(s, z - (s - 0.86 * k) * 0.25, (0.86 * k, c), (0.1, 0.045), 0.03)
    }
    /// The rear lamp, `t` metres from the middle of the tail.
    fn taillamp(&self, t: f64, z: f64) -> f64 {
        let k = self.l.hw / 0.9;
        let d = self.l.deck;
        if self.classic() {
            return slab(t, z, (0.76 * k, d - 0.20), (0.05, 0.115), 0.048);
        }
        if self.square() {
            return slab(t, z, (0.86 * k, d - 0.14), (0.075, 0.2), 0.03);
        }
        let (a, b) = (0.40 * k, 1.12 * k);
        let g = ((t - a) / (b - a)).clamp(0.0, 1.0);
        let hi = d - 0.085 - 0.012 * g;
        let lo = d - 0.085 - mix(0.075, 0.15, smooth(0.25, 0.6, g)) + 0.05 * smooth(0.75, 1.0, g);
        both(both(z - hi, lo - z, 0.012), both(a - t, t - b, 0.02), 0.02)
    }
    /// The joint between the rear bumper and the side: level round the corner, then down to the wheel arch.
    fn rear_side_joint(&self, t: f64, y: f64) -> f64 {
        let z = self.rear_joint(t);
        if self.classic() || self.van {
            return z;
        }
        let (a, ra) = (self.l.axle_r, self.arch_r());
        self.to_arch(z, y, (a + ra * 1.45).min(self.l.hl - 0.12), a + ra * 0.80)
    }
    /// Height of the joint between the rear bumper and what is above it.
    fn rear_joint(&self, t: f64) -> f64 {
        self.l.deck - if self.van { 0.62 } else if self.square() || self.classic() { 0.40 } else { 0.31 } + 0.03 * smooth(0.6, 1.2, t)
    }
    /// Half the width of the boot lid or rear door.
    fn lid(&self) -> f64 {
        self.l.hw * if self.van { 0.86 } else if self.pickup() { 0.83 } else { 0.68 }
    }
    fn plate_r(&self) -> f64 {
        // (a pickup's is in the bumper, since its gate folds down)
        // (a van's too: on its doors it would lie across the joint)
        self.l.deck - if self.pickup() { 0.545 } else if self.van { 0.72 } else if self.square() { 0.30 } else { 0.215 }
    }

    // ------------------------------------------------------------ the body

    #[allow(clippy::too_many_arguments)]
    fn skin(&self, p: &mut Piece, s: (f64, f64), w: (f64, f64), step: (f64, f64), edge: Edge, lift: f64, m: Mat, inside: impl Fn(At) -> f64) {
        let edge = self.edge(edge);
        let mut us = grid(s.0, s.1, self.step(step.0));
        let mut vs = grid(w.0, w.1, self.step(step.1));
        if self.coarse < 1.5 && step.0 < 0.05 && !self.van {
            // round a wheel arch the metal turns outwards within a few centimetres: cells as large as elsewhere
            // mirrored the street there with a ragged edge
            let r = self.arch_r() + 0.11;
            let (a, b) = (self.s_at(self.l.axle_f - r), self.s_at(self.l.axle_f + r));
            let (c, d) = (self.s_at(self.l.axle_r - r), self.s_at(self.l.axle_r + r));
            halve(&mut us, &|s| (a..b).contains(&s) || (c..d).contains(&s));
            if us.len() > grid(s.0, s.1, self.step(step.0)).len() {
                let mid = self.s_at(if s.0 < b { self.l.axle_f } else { self.l.axle_r });
                let (low, top) = (self.w_at(mid, self.r * 1.4), self.w_at(mid, self.r + r));
                halve(&mut vs, &|w| (low..top).contains(&w));
            }
        }
        let lined = self.modern() && w.0 < 0.5 && w.1 > W0;
        if lined && self.coarse < 2.0 {
            // rows 4 and 12 mm either side of the line
            vs.retain(|v| (v - LINE).abs() > 0.026);
            vs.extend([-0.018, -0.006, 0.0, 0.006, 0.018].map(|d| LINE + d));
            vs.sort_by(f64::total_cmp);
        }
        let (c, len) = (DVec3::new(0.0, 0.0, 0.5), self.round.len);
        let out = |q: DVec3| {
            let o = self.round.out(DVec2::new(q.x, q.y));
            DVec3::new(o.x, o.y, if q.z > c.z { 0.3 } else { 0.0 })
        };
        Panel { us: &us, vs: &vs, surf: &|s, w| self.flank(s, if lined { self.along_line(s, w) } else { w }), out: &out, inside: &inside, edge, lift, mat: m, uv: &|a| [(a.u - len * 0.5) as f32, a.p.z as f32] }.cut(p);
    }
    fn top_skin(&self, p: &mut Piece, x: (f64, f64), y: (f64, f64), step: f64, edge: Edge, lift: f64, m: Mat, inside: impl Fn(At) -> f64) {
        let edge = self.edge(edge);
        let us = grid(x.0, x.1, self.step(step));
        let vs = grid(y.0, y.1, self.step(step));
        Panel { us: &us, vs: &vs, surf: &|x, y| self.deck_at(x, y), out: &|_| DVec3::Z, inside: &inside, edge, lift, mat: m, uv: &|a| [a.p.y as f32, 3.0 + a.p.x as f32] }.cut(p);
    }
    #[allow(clippy::too_many_arguments)]
    fn house_skin(&self, p: &mut Piece, q: (f64, f64), v: (f64, f64), step: (f64, f64), edge: Edge, lift: f64, m: Mat, inside: impl Fn(At) -> f64) {
        let edge = self.edge(edge);
        let us = grid(q.0, q.1, self.step(step.0));
        let vs = grid(v.0, v.1, self.step(step.1));
        let flip = if edge.depth < 0.0 { -1.0 } else { 1.0 };
        let out = |q: DVec3| {
            let o = self.base.out(DVec2::new(q.x, q.y));
            DVec3::new(o.x, o.y, 0.6) * flip
        };
        Panel { us: &us, vs: &vs, surf: &|q, v| self.house(q, v), out: &out, inside: &inside, edge, lift, mat: m, uv: &|a| [a.p.y as f32, 1.0 + a.p.z as f32] }.cut(p);
    }
    /// Whether a point of the deck is outside the flank's upper edge (metres).
    fn off_deck(&self, q: DVec3) -> f64 {
        let o = DVec2::new(q.x, q.y);
        let n = self.round.out(o);
        let kf = smooth(0.35, 0.95, -n.y);
        let kr = smooth(0.35, 0.95, n.y);
        let turn = self.turn(kf, kr);
        // (a coarse model's panels lap over, so no light shows between them)
        self.round.dist(o) + turn - 0.003 * self.coarse - 0.0015
    }
    /// The bonnet's rear edge, bowed like the windscreen's foot.
    fn hood_end(&self, x: f64) -> f64 {
        let foot = self.base.yc - self.base.a * (1.0 - (x / self.base.b).abs().min(0.98).powf(self.base.m)).powf(1.0 / self.base.p);
        foot - 0.085
    }
    fn on_hood(&self, x: f64, y: f64) -> f64 {
        // (cut coarsely, from afar, it laps over the wings a little: no hole at a corner)
        let lap = if self.coarse > 2.0 { 0.006 * self.coarse } else { 0.0 };
        both(x.abs() - self.hood_w(y), y - self.hood_end(x), 0.03) - lap
    }
    fn on_lid(&self, x: f64, y: f64) -> f64 {
        both(x.abs() - self.lid(), self.l.tail + 0.055 - 0.05 * (x / self.lid()).powi(2) - y, 0.03)
    }

    /// The left half of the body, in pieces by what they hang on: (shell, bonnet, front bumper, rear bumper).
    pub fn body(&self, shell: &'static str, hood: &'static str, bf: &'static str, br: &'static str) -> [Piece; 4] {
        let l = &self.l;
        let len = self.round.len;
        let deep = Edge { depth: 0.045, ..STEEL };
        let mut b = Piece::new("body", &[shell]);
        let mut h = Piece::new("bonnet", &[hood]);
        let mut f = Piece::new("bumper front", &[bf]);
        let mut r = Piece::new("bumper rear", &[br]);
        let arch = |a: &At| -self.from_arch(a.p.y, a.p.z);
        // (a van's are left unpainted: they get knocked)
        let bumper = if self.classic() { PAINT } else if self.van { PLASTIC } else { BUMPER };
        let sill = l.floor + if self.van { 0.1 } else { 0.085 };
        let doors = self.doors();
        let d0 = doors[0];
        // a door's edge: upright, a little curved
        let line = |y: f64, z: f64| y + 0.05 * ((z - sill) / 0.7 - 0.45).powi(2) - 0.01;
        // where the bonnet's side edge meets the nose, and goes on straight down it
        let sh = if self.classic() {
            self.s_at(-l.hl + 0.02).max(self.hood_w(-l.hl))
        } else {
            let past = |s: f64| { let q = self.flank(s, 1.0); q.x - self.hood_w(q.y) };
            let (mut a, mut b) = (0.3, 1.6);
            for _ in 0..30 {
                let m = (a + b) * 0.5;
                if past(m) < 0.0 { a = m } else { b = m }
            }
            a
        };
        // (a round lamp sits in the wing: under the bonnet's edge the wing reaches further in)
        let sw = if self.classic() { self.eye().0 - self.eye().2 - 0.05 } else { sh };
        let s0 = self.s_at(d0) + 0.12;
        let sr = self.s_at(l.axle_r - 0.55);

        // front wing
        self.skin(&mut b, (0.3, s0), (0.0, 1.0), (0.028, 0.028), deep, 0.0, PAINT, |a| {
            let low = if a.p.y < l.axle_f { self.front_joint(a.u, a.p.y) - a.p.z } else { sill - a.p.z };
            let from = if a.p.z < self.brow(a.u) { sw } else { sh };
            let nose = both(self.brow(a.u) - a.p.z, sh - a.u, 0.0);
            let above = if a.p.y < -l.hl + 0.5 { nose.min(low.max(-(self.headlamp(a.u, a.p.z)))).max(-self.headlamp(a.u, a.p.z)) } else { low.max(-self.headlamp(a.u, a.p.z)) };
            above.max(arch(&a)).max(a.p.y - line(d0, a.p.z)).max(if a.u < from { from - a.u } else { -1.0 })
        });
        // the bonnet's leading edge, down to the grille and the lamps
        self.skin(&mut h, (0.0, sh + 0.02), (0.55, 1.0), (0.03, 0.014), Edge { depth: 0.02, ..STEEL }, 0.0, PAINT, |a| both(self.brow(a.u) - a.p.z, a.u - sh, 0.0));
        // bumper, front
        self.skin(&mut f, (0.0, self.s_at(l.axle_f)), (0.0, 0.95), (0.024, 0.018), deep, 0.0, bumper, |a| {
            let hi = if self.classic() && a.u > sw || self.headlamp(a.u, a.p.z) < 0.05 || a.p.y > self.lamp_end() { a.p.z - self.front_joint(a.u, a.p.y) } else { a.p.z - self.brow(a.u) };
            let hi = hi.max(-self.headlamp(a.u, a.p.z));
            hi.max(arch(&a)).max(-self.grille(a.u, a.p.z)).max(-self.intake(a.u, a.p.z)).max(-self.fog(a.u, a.p.z)).max(a.p.y - l.axle_f)
        });
        // doors, and the panel over the rear wheel
        let last = doors.len() - 1;
        for i in 0..last {
            let (y0, y1) = (doors[i], doors[i + 1]);
            self.skin(&mut b, (self.s_at(y0) - 0.06, self.s_at(y1) + 0.08), (0.0, 1.0), (0.035, 0.03), STEEL, 0.0, PAINT, |a| {
                both(both(line(y0, a.p.z) - a.p.y, a.p.y - line(y1, a.p.z), 0.0), sill - a.p.z, 0.035).max(if a.p.y > 0.0 { DOGLEG } else { 0.0 } - self.from_arch(a.p.y, a.p.z))
            });
        }
        let yl = doors[last];
        self.skin(&mut b, (self.s_at(yl) - 0.5, len), (0.0, 1.0), (0.03, 0.026), deep, 0.0, PAINT, |a| {
            let t = len - a.u;
            // (with a narrow strip down the front of the arch, which the door is cut round)
            let ahead = (line(yl, a.p.z) - a.p.y).min(self.from_arch(a.p.y, a.p.z) - DOGLEG);
            let low = if a.p.y > l.axle_r { self.rear_side_joint(t, a.p.y) - a.p.z } else { sill - a.p.z };
            ahead.max(low).max(arch(&a)).max(-self.taillamp(t, a.p.z)).max(self.lid() - t)
        });
        // sill
        self.skin(&mut b, (self.s_at(l.axle_f), self.s_at(l.axle_r)), (0.0, 0.3), (0.06, 0.02), deep, 0.0, PAINT, |a| (a.p.z - sill).max(arch(&a)));
        // boot lid or rear door: its upright face
        self.skin(&mut b, (len - self.lid() - 0.02, len), (0.2, 1.0), (0.035, 0.013), deep, 0.0, PAINT, |a| {
            let t = len - a.u;
            let plate = slab(t, a.p.z, (0.0, self.plate_r()), (0.29, 0.066), 0.02);
            both(t - self.lid(), self.rear_joint(t) - a.p.z, 0.004).max(-self.taillamp(t, a.p.z)).max(-plate)
        });
        self.skin(&mut b, (len - 0.34, len), (0.2, 0.95), (0.05, 0.02), RAW, -0.037, PAINT, |a| slab(len - a.u, a.p.z, (0.0, self.plate_r()), (0.31, 0.074), 0.01));
        // bumper, rear
        if self.van {
            self.step_bumper(&mut r);
        } else {
            self.skin(&mut r, (sr, len), (0.0, 0.9), (0.028, 0.02), deep, 0.0, bumper, |a| {
                let t = len - a.u;
                let plate = if self.pickup() { slab(t, a.p.z, (0.0, self.plate_r()), (0.29, 0.066), 0.02) } else { 1.0 };
                (a.p.z - self.rear_side_joint(t, a.p.y)).max(arch(&a)).max(l.axle_r - a.p.y).max(-self.valance(t, a.p.z)).max(-plate)
            });
            self.skin(&mut r, (len - 0.75 * l.hw / 0.9, len), (0.0, 0.5), (0.05, 0.02), RAW, -0.016, PLASTIC, |a| self.valance(len - a.u, a.p.z) - 0.01);
        }
        if self.classic() {
            self.blade(&mut f, false);
            self.blade(&mut r, true);
        } else if !self.van {
        // (its dark housing shows as a rim round it)
        self.skin(&mut r, (len - 0.98, len - 0.62), (0.1, 0.5), (0.03, 0.01), RAW, 0.001, GAP, |a| slab(len - a.u, a.p.z, (0.8 * l.hw / 0.9, self.rear_joint(0.0) - 0.16), (0.096, 0.020), 0.015));
        self.skin(&mut r, (len - 0.98, len - 0.62), (0.1, 0.5), (0.03, 0.01), RAW, 0.003, car(RED, finish::REFLEX), |a| slab(len - a.u, a.p.z, (0.8 * l.hw / 0.9, self.rear_joint(0.0) - 0.16), (0.09, 0.014), 0.012));
        }

        // deck: wings and boot in the shell, the bonnet by itself
        let (wx, wy) = ((0.0, l.hw), (-l.hl, l.hl));
        // (coarsely cut, the wings run on a little under the bonnet, so its corners show no hole)
        let tuck = if self.coarse >= 1.5 { 0.05 } else { 0.0 };
        self.top_skin(&mut b, (0.3, wx.1), (wy.0, l.cowl + 0.6), 0.04, STEEL, 0.0, PAINT, |a| self.off_deck(a.p).max(-self.on_hood(a.p.x, a.p.y) - tuck).max(-(self.base.dist(DVec2::new(a.p.x, a.p.y)) + 0.03)).max(a.p.y - self.hood_end(a.p.x).max(l.cowl - 0.02) - 0.55));
        // (under a van's walls the deck is a narrow strip in one piece with the flank: a joint there showed as black dashes)
        self.top_skin(&mut b, (if self.pickup() { 0.0 } else { 0.3 }, wx.1), (l.cowl + 0.3, wy.1), if self.pickup() { 0.035 } else { 0.05 }, if self.van { RAW } else { STEEL }, 0.0, PAINT, |a| self.off_deck(a.p).max(-(self.base.dist(DVec2::new(a.p.x, a.p.y)) + 0.03)).max(if self.van { -1.0 } else if self.pickup() { -self.bed(a.p.x, a.p.y) } else { -self.on_lid(a.p.x, a.p.y) }).max(self.hood_end(a.p.x).max(l.cowl - 0.02) + 0.5 - a.p.y));
        if self.pickup() {
            self.load_bed(&mut b);
            self.gate(&mut b, &mut r);
        } else if !self.van {
            self.top_skin(&mut b, (0.0, self.lid() + 0.02), (l.tail - 0.02, wy.1), 0.035, STEEL, 0.0, PAINT, |a| self.on_lid(a.p.x, a.p.y).max(self.off_deck(a.p)));
        }
        self.top_skin(&mut h, (0.0, l.hw * l.hood_edge + 0.02), (wy.0, l.cowl + 0.05), 0.04, STEEL, 0.0, PAINT, |a| self.on_hood(a.p.x, a.p.y).max(self.off_deck(a.p)));
        if !self.classic() && self.coarse < 1.5 {
            // paint under the corner where the joints of bonnet, nose and wing meet, or it shows as a black chip
            let c = self.flank(sh, 1.0);
            self.top_skin(&mut b, (c.x - 0.04, c.x + 0.04), (c.y - 0.05, c.y + 0.07), 0.01, RAW, -0.0045, PAINT, |a| self.off_deck(a.p).max((a.p.x - self.hood_w(a.p.y)).abs() - 0.03));
        }
        if self.classic() && self.coarse < 4.5 {
            self.spear(&mut h);
        }
        // its underside
        let us = grid(0.0, 1.0, self.step(0.2));
        h.sheet(&us, &us, -DVec3::Z, UNDER, |u, v| {
            let y = mix(-l.hl + 0.2, l.cowl - 0.16, v);
            let x = u * (self.hood_w(y) - 0.03);
            self.deck_at(x, y) - DVec3::Z * 0.018
        });
        // the scuttle under the wipers
        self.top_skin(&mut b, (0.0, l.hw * l.hood_edge), (l.cowl - 0.35, l.cowl + 0.3), 0.04, RAW, -0.02, PLASTIC, |a| (self.hood_end(a.p.x) - 0.03 - a.p.y).max(self.base.dist(DVec2::new(a.p.x, a.p.y)) * -1.0 - 0.03).max(a.p.x - self.hood_w(l.cowl) - 0.01));
        // dark behind every gap
        let shadow = Edge { gap: 0.0, roll: 0.0, depth: 0.0 };
        // (some way off a gap is narrower than a pixel, and black would break up into dots; from afar it is the paint
        // itself, so a panel cut coarsely shows no hole)
        let (behind, m) = if self.coarse < 3.0 { (-0.03, SHUT) } else { (-0.014, PAINT) };
        // (what lies behind a bumper goes with it, so that a torn one bares the panel, the beam and the radiator)
        let nose = |a: &At| both(a.u - 0.98 * l.hw / 0.9, a.p.z - self.front_joint(a.u, a.p.y) + 0.035, 0.0);
        let tail = |a: &At| both(len - a.u - 1.0 * l.hw / 0.9, a.p.z - self.rear_side_joint(len - a.u, a.p.y) + 0.035, 0.0);
        let whole = self.coarse >= 1.5;
        let dark = |a: &At| {
            let t = len - a.u;
            // (nothing to hide low down, where the body turns under)
            (0.03 - self.from_arch(a.p.y, a.p.z)).max(if self.van && a.p.y > l.axle_r { self.tail_low() + 0.02 } else { l.floor + 0.06 } - a.p.z).max(-self.headlamp(a.u, a.p.z) - 0.03).max(-self.taillamp(t, a.p.z) - 0.03).max(-self.grille(a.u, a.p.z) - 0.02)
                // (the number plate's recess has a back of its own)
                .max(-slab(t, a.p.z, (0.0, self.plate_r()), (0.30, 0.069), 0.0))
        };
        // (round lamps, grille and intake what shows is the dark of the nose, not the painted edge of a panel)
        let mouth = |a: &At| self.headlamp(a.u, a.p.z).min(self.taillamp(len - a.u, a.p.z)).min(self.grille(a.u, a.p.z)).min(self.intake(a.u, a.p.z)).min(self.fog(a.u, a.p.z)) - 0.045;
        let shut = |p: &mut Piece, s: (f64, f64), w: (f64, f64), step: (f64, f64), f: &dyn Fn(&At) -> f64| {
            if whole {
                return self.skin(p, s, w, step, shadow, behind, m, |a| f(&a));
            }
            self.skin(p, s, w, step, shadow, behind, m, |a| f(&a).max(-mouth(&a)));
            self.skin(p, s, w, step, shadow, behind, GAP, |a| f(&a).max(mouth(&a)));
        };
        shut(&mut b, (0.0, len), (0.03, 1.0), (if whole { 0.12 } else { 0.06 }, if whole { 0.07 } else { 0.035 }), &|a| if whole { dark(a) } else { dark(a).max(-nose(a)).max(-tail(a)) });
        if !whole {
            shut(&mut f, (0.0, 1.1 * l.hw / 0.9), (0.03, 0.95), (0.05, 0.035), &|a| dark(a).max(nose(a) - 0.015));
            shut(&mut r, (len - 1.1 * l.hw / 0.9, len), (0.03, 0.95), (0.05, 0.035), &|a| dark(a).max(tail(a) - 0.015));
            self.skin(&mut b, (len - 1.1 * l.hw / 0.9, len), (0.03, 0.95), (0.08, 0.05), shadow, -0.055, PRIMED, |a| dark(&a).max(tail(&a) - 0.03));
            self.nose_frame(&mut b);
        }
        self.arches(&mut b);
        self.mouldings(&mut b, sill);
        self.front_face(&mut f);
        self.lamps_and_plate(if self.van { &mut r } else { &mut b });
        [b, h, f, r]
    }
    /// Height of the body's lower edge behind the rear wheels: a van's bumper ends high over the road.
    fn tail_low(&self) -> f64 {
        self.l.floor + if self.van { 0.16 } else { 0.0 }
    }
    /// A van's rear bumper, by the way round and the height: a step that stands out from the doors, comes in to the
    /// flank round the corner and has a ledge along its lower part.
    fn step_at(&self, s: f64, z: f64) -> DVec3 {
        let q = self.flank(s, self.w_at(s, z));
        let low = self.tail_low();
        let out = STEP * (1.0 - smooth(0.95, 1.32, (self.round.len - s).abs())) - 0.014 * (1.0 - smooth(low + 0.080, low + 0.092, z));
        q + self.round.out(DVec2::new(q.x, q.y)).extend(0.0) * out
    }
    #[allow(clippy::too_many_arguments)]
    fn step_skin(&self, p: &mut Piece, s: (f64, f64), z: (f64, f64), step: (f64, f64), edge: Edge, lift: f64, m: Mat, inside: impl Fn(At) -> f64) {
        let us = grid(s.0, s.1, self.step(step.0));
        let mut vs = grid(z.0, z.1, self.step(step.1));
        let ledge = self.tail_low() + 0.086;
        if self.coarse < 3.0 && z.0 < ledge && z.1 > ledge {
            // rows along the ledge, so that it runs straight
            vs.retain(|v| (v - ledge).abs() > 0.011);
            vs.extend([-0.007, 0.0, 0.007].map(|d| ledge + d));
            vs.sort_by(f64::total_cmp);
        }
        let out = |q: DVec3| self.round.out(DVec2::new(q.x, q.y)).extend(0.0);
        Panel { us: &us, vs: &vs, surf: &|s, z| self.step_at(s, z), out: &out, inside: &inside, edge: self.edge(edge), lift, mat: m, uv: &|a| [(a.u - self.round.len * 0.5) as f32, a.p.z as f32] }.cut(p);
    }
    /// A van's rear bumper: a middle and two corners with a joint between them, the number plate in a recess under its
    /// two lamps, reflectors, the parking sensors.
    fn step_bumper(&self, r: &mut Piece) {
        let len = self.round.len;
        let (low, zp) = (self.tail_low(), self.plate_r());
        let edge = Edge { gap: 0.002, roll: 0.010, depth: 0.065 };
        let z = (low - 0.02, self.rear_joint(9.0) + 0.02);
        const PART: f64 = 0.70;
        // (from further off the parts lap over: the paint behind the joint showed as pale specks on the black)
        let lap = if self.coarse < 2.0 { 0.0 } else { 0.012 };
        let face = |a: &At| both(a.p.z - self.rear_joint(len - a.u), low - a.p.z, 0.0);
        let recess = |t: f64, z: f64, e: f64| slab(t, z, (0.0, zp), (0.285 + e, 0.064 + e), 0.012);
        self.step_skin(r, (len - PART - 0.03, len), z, (0.03, 0.02), edge, 0.0, PLASTIC, |a| face(&a).max(len - a.u - PART).max(-recess(len - a.u, a.p.z, 0.0)));
        self.step_skin(r, (self.s_at(self.l.axle_r + 0.02), len - PART + 0.03), z, (0.028, 0.02), edge, 0.0, PLASTIC, |a| face(&a).max(PART - lap - (len - a.u)).max(-self.from_arch(a.p.y, a.p.z)));
        self.step_skin(r, (len - 0.34, len), (zp - 0.09, zp + 0.09), (0.05, 0.03), RAW, -0.026, PLASTIC, |a| recess(len - a.u, a.p.z, 0.02));
        for (d, lift, m) in [(0.006, 0.001, GAP), (0.0, 0.003, car(RED, finish::REFLEX))] {
            self.step_skin(r, (len - 0.98, len - 0.74), (zp - 0.04, zp + 0.04), (0.03, 0.01), RAW, lift, m, |a| slab(len - a.u, a.p.z, (0.86, zp), (0.085 + d, 0.014 + d), 0.012));
        }
        if self.coarse < 1.5 {
            let at = |t: f64, z: f64, d: f64| {
                let q = self.step_at(len - t, z);
                q + self.round.out(DVec2::new(q.x, q.y)).extend(0.0) * d
            };
            for t in [0.22, 0.60] {
                let (a, b) = (at(t, low + 0.045, 0.0005), at(t, low + 0.045, 1.0));
                ring(r, a, (b - a).normalize(), 0.012, 0.0015, 16, GAP);
                dome(r, a, (b - a).normalize(), 0.0105, 0.002, 14, GLOSS);
            }
            // the lamps over the plate, let into the roof of its recess
            r.lump(at(0.13, zp + 0.062, -0.012), DVec3::new(0.022, 0.009, 0.006), DMat3::IDENTITY, 0.3, 3, lamp([0.85, 0.87, 0.86], 1), |q| q);
        }
    }

    /// The dark panel low in the rear bumper.
    fn valance(&self, t: f64, z: f64) -> f64 {
        if self.classic() || self.van {
            return 1.0;
        }
        let k = self.l.hw / 0.9;
        let hi = self.l.floor + 0.14;
        both(t.abs() - (0.66 - (z - self.l.floor) * 0.6) * k, z - hi, 0.03)
    }

    /// A chromed bumper on its irons, from the middle of an end round the corner, with an overrider.
    fn blade(&self, p: &mut Piece, rear: bool) {
        let len = self.round.len;
        let way = |t: f64| if rear { len - t } else { t };
        let z = self.l.floor + if rear { 0.20 } else { 0.17 };
        let end = 0.98 * self.l.hw / 0.9 + 0.30;
        let at = |t: f64, d: f64, h: f64| {
            let s = way(t);
            let q = self.flank(s, self.w_at(s, z));
            // (it stands off the body and comes in to it at its end)
            q + self.round.out(DVec2::new(q.x, q.y)).extend(0.0) * (d * mix(1.0, 0.45, smooth(end - 0.4, end, t))) + DVec3::Z * h
        };
        let out = |q: DVec3| self.round.out(DVec2::new(q.x, q.y)).extend(0.0);
        let across: Vec<f64> = grid(-1.0, 1.0, if self.coarse < 1.5 { 0.125 } else { 0.5 });
        let tall = |t: f64| 0.062 * mix(1.0, 0.72, smooth(end - 0.35, end, t)) * if t > end - 0.03 { (1.0 - ((t - end + 0.03) / 0.03).powi(2)).max(0.0).sqrt() } else { 1.0 };
        let face = |t: f64, v: f64| at(t, 0.075 - 0.030 * v.powi(2) - 0.022 * v.powi(8) + 0.006 * (-(v / 0.22).powi(2)).exp(), v * tall(t));
        p.sheet_by(&grid(0.0, end, self.step(0.03)), &across, out, CHROME, face);
        if self.coarse > 4.5 {
            return;
        }
        // its hollow back, seen from below
        p.sheet_by(&grid(0.0, end, self.step(0.08)), &[-1.0, 1.0], |q| -out(q), UNDER, |t, v| at(t, 0.022, v * tall(t)));
        let c = at(0.46, 0.085, 0.0);
        p.lump(c, DVec3::new(0.028, 0.034, 0.105), DMat3::IDENTITY, 0.75, if self.coarse < 1.5 { 8 } else { 3 }, CHROME, |q| q);
        for t in [0.3, 0.62] {
            p.bar(&[at(t, 0.05, 0.0), at(t, -0.06, 0.0)], 0.018, 5, UNDER);
        }
    }

    /// Linings of the wheel arches, the underside, the engine bay.
    fn arches(&self, b: &mut Piece) {
        use std::f64::consts::PI;
        let l = &self.l;
        let ra = self.arch_r();
        // (as fine from further off: a coarse lining leaves daylight between itself and the round edge of the panel)
        let us = grid(0.0, 1.0, self.step(0.07).min(0.1));
        for a in [l.axle_f, l.axle_r] {
            let xi = l.hw - 0.42;
            b.sheet(&us, &[0.0, 0.5, 1.0], -DVec3::Z, UNDER, |u, v| {
                let t = PI * mix(-0.06, 1.06, u);
                let y = a - ra * t.cos();
                let out = self.round.on(self.round.angle(self.s_at(y))).x;
                DVec3::new(mix(xi, out - 0.032 - 0.06 * (1.0 - smooth(-0.1, 0.3, t.sin())), v), a - (y - a).signum() * -(ra + 0.026) * t.cos().abs(), self.r + (ra + 0.026) * t.sin())
            });
            b.sheet(&us, &[0.0, 1.0], DVec3::X, UNDER, |u, v| {
                // (a little past the lining's edge: a gap between them let daylight in through the other side's wheel)
                let (t, ra) = (PI * mix(-0.06, 1.06, u), ra + 0.036);
                DVec3::new(xi, a - ra * t.cos() * (0.02 + 0.98 * v), self.r - 0.08 + (ra * t.sin() + 0.08) * v)
            });
        }
        b.sheet(&[0.0, 0.5, 1.0], &grid(0.0, 1.0, self.step(0.07)), -DVec3::Z, UNDER, |u, v| {
            let y = mix(-l.hl + 0.22, l.hl - if self.van { 0.05 } else { 0.12 }, v);
            let w = if self.from_arch(y, l.floor) < 0.02 { l.hw - 0.42 } else { self.round.on(self.round.angle(self.s_at(y))).x - 0.07 };
            // (a van's floor is high behind: the axle hangs free under it)
            DVec3::new(u * w, y, l.floor + 0.02 + if self.van { 0.17 * smooth(l.axle_r - 0.45, l.axle_r - 0.2, y) } else { 0.0 })
        });
        if self.van && self.coarse < 4.5 {
            let c = DVec3::new(0.0, l.axle_r, self.r);
            b.bar(&[c, c + DVec3::X * 0.72], 0.036, 8, UNDER);
            b.lump(c, DVec3::new(0.13, 0.15, 0.115), DMat3::IDENTITY, 0.8, 5, UNDER, |q| q);
            // leaf springs, dampers, mudflaps
            let leaf = grid(-0.55, 0.62, 0.13).into_iter().map(|t| c + DVec3::new(0.5, t, 0.10 * (t / 0.6).powi(2) - 0.055)).collect::<Vec<_>>();
            b.bar(&leaf, 0.022, 4, UNDER);
            b.bar(&[c + DVec3::new(0.42, 0.06, -0.05), c + DVec3::new(0.36, 0.25, 0.14)], 0.024, 6, UNDER);
            b.lump(DVec3::new(0.835, l.axle_r + self.arch_r() + 0.035, 0.30), DVec3::new(0.108, 0.005, 0.125), DMat3::IDENTITY, 0.08, 3, SEAL, |q| q);
        }
        let bay = l.cowl - 0.02;
        b.sheet(&[0.0, 0.5, 1.0], &[0.0, 0.5, 1.0], DVec3::Z, UNDER, |u, v| DVec3::new(u * 0.62, mix(-l.hl + 0.25, bay, v), l.floor + 0.1));
        b.sheet(&[0.0, 0.5, 1.0], &[0.0, 1.0], -DVec3::Y, UNDER, |u, v| DVec3::new(u * (l.hw - 0.14), bay, mix(l.floor + 0.1, l.belt - 0.02, v)));
        b.sheet(&grid(0.0, 1.0, self.step(0.12)), &grid(0.0, 1.0, self.step(0.2)), -DVec3::Y, RADIATOR, |u, v| DVec3::new(u * 0.5, -l.hl + 0.3, mix(l.floor + 0.12, l.nose - 0.1, v)));
        b.sheet(&[0.0, 0.5, 1.0], &[0.0, 1.0], -DVec3::X, UNDER, |u, v| {
            let y = mix(-l.hl + 0.25, bay, u);
            DVec3::new(mix(0.62, l.hw * l.hood_edge - 0.05, v), y, mix(l.floor + 0.1, l.shoulder(y) - 0.04, v))
        });
    }

    /// What a torn front bumper bares: the beam on its two crush cans, the frame round the radiator, the panel the
    /// bonnet locks into.
    fn nose_frame(&self, b: &mut Piece) {
        let l = &self.l;
        let (id, k) = (DMat3::IDENTITY, l.hw / 0.9);
        // (bowed as the nose is)
        let bow = |q: DVec3| DVec3::new(q.x, q.y + 0.16 * (q.x / 0.7).powi(2), q.z);
        let z = mix(l.floor, l.nose, 0.46);
        b.lump(DVec3::new(0.0, -l.hl + 0.13, z), DVec3::new(0.64 * k, 0.032, 0.055), id, 0.12, 8, PRIMED, bow);
        b.lump(DVec3::new(0.45 * k, -l.hl + 0.27, z), DVec3::new(0.04, 0.09, 0.045), id, 0.12, 2, PRIMED, |q| q);
        b.lump(DVec3::new(0.0, -l.hl + 0.25, l.nose - 0.075), DVec3::new(0.66 * k, 0.05, 0.022), id, 0.15, 6, PLASTIC, bow);
        b.lump(DVec3::new(0.0, -l.hl + 0.27, l.floor + 0.09), DVec3::new(0.56 * k, 0.04, 0.025), id, 0.15, 6, PLASTIC, |q| q);
        b.lump(DVec3::new(0.53, -l.hl + 0.29, mix(l.floor, l.nose, 0.5)), DVec3::new(0.03, 0.035, (l.nose - l.floor) * 0.42), id, 0.15, 3, PLASTIC, |q| q);
        // the dark beside it, as far as the wheel's lining
        let side = self.round.on(self.round.angle(self.s_at(-l.hl + 0.36))).x - 0.11;
        b.sheet(&[0.0, 0.5, 1.0], &[0.0, 1.0], -DVec3::Y, UNDER, |u, v| DVec3::new(mix(0.5, side, u), -l.hl + 0.36, mix(l.floor + 0.09, l.nose - 0.05, v)));
    }

    /// Handles, mirror, the strip along the sill, the mudflap.
    fn mouldings(&self, b: &mut Piece, sill: f64) {
        let l = &self.l;
        let fine = self.coarse < 1.5;
        let doors = self.doors();
        if self.classic() {
            return self.brightwork(b);
        }
        for &y1 in &doors[1..if self.pickup() { 3 } else { doors.len() }] {
            // (a sliding door is pulled at its front edge)
            let y = if self.van && y1 > 0.0 { doors[1] + 0.15 } else { y1 - 0.13 };
            let s = self.s_at(y);
            let z = l.belt - if self.van { 0.16 } else { 0.115 };
            let w = self.w_at(s, z);
            let p = self.flank(s, w);
            let m = if self.van { PLASTIC } else { PAINT };
            if fine {
                self.skin(b, (s - 0.12, s + 0.12), (w - 0.07, w + 0.07), (0.012, 0.012), RAW, 0.0012, GAP, |a| slab(a.u, a.p.z, (s, z - 0.004), (0.055, 0.022), 0.022));
            }
            b.lump(p + DVec3::new(0.022, 0.0, 0.003), DVec3::new(0.011, 0.098, 0.0125), DMat3::from_rotation_z(0.02), 0.55, if fine { 5 } else { 2 }, m, |q| DVec3::new(q.x - (q.y / 0.098).powi(2) * 0.012, q.y, q.z));
        }
        // mirror: a housing on a foot at the window's corner
        let y = l.cowl + if self.van { 0.36 } else { 0.42 };
        let x = self.round.on(self.round.angle(self.s_at(y))).x;
        let (h, c) = if self.van { (DVec3::new(0.09, 0.06, 0.15), DVec3::new(x + 0.085, y, l.belt + 0.2)) } else { (DVec3::new(0.115, 0.075, 0.068), DVec3::new(x + 0.075, y, l.belt + 0.095)) };
        let turn = DMat3::from_rotation_z(-0.12);
        b.lump(c, h, turn, 0.6, if fine { 8 } else { 3 }, if self.van { PLASTIC } else { PAINT }, |q| DVec3::new(q.x, if q.y > 0.0 { q.y * 0.35 } else { q.y * (1.0 - 0.25 * (q.x / h.x).max(0.0).powi(2)) }, q.z * if q.x < 0.0 { 1.0 + 0.12 * q.x / h.x } else { 1.0 }));
        let glass = h * DVec3::new(0.86, 0.0, 0.8);
        let first = b.nor.len();
        let side = grid(-1.0, 1.0, 0.25);
        b.sheet(&side, &side, DVec3::Y, MIRROR, |u, v| {
            let (a, e) = (u * (1.0 - v * v * 0.12).sqrt(), v * (1.0 - u * u * 0.12).sqrt());
            c + turn * DVec3::new(a * glass.x, h.y * 0.352 + 0.002, e * glass.z)
        });
        // (what it mirrors by night or without a traced ray is drawn as if it stood 20 m off all round: a glass as flat
        // as a real one held a single window of a house, an even plate. Bent more it shows road, houses and sky)
        for (i, n) in b.nor[first..].iter_mut().enumerate() {
            let (u, v) = (side[i % side.len()], side[i / side.len()]);
            *n = (turn * DVec3::new(0.30 * u, 1.0, 0.22 * v - 0.03)).normalize();
        }
        b.lump(c + DVec3::new(-0.09, 0.015, -h.z * 0.8), DVec3::new(0.07, 0.022, 0.02), DMat3::from_rotation_y(-0.5), 0.6, 3, PLASTIC, |q| q);
        // rubber along the sill, into the arches (cut short of them it left a step of paint at each wheel)
        let (a, z) = (self.s_at(l.axle_f), self.s_at(l.axle_r));
        self.skin(b, (a, z), (0.0, 0.2), (0.1, 0.012), RAW, 0.003, PLASTIC, |q| (q.p.z - (sill - 0.045)).max(l.floor + 0.004 - q.p.z).max(0.003 - self.from_arch(q.p.y, q.p.z)));
        if self.van && self.coarse < 4.5 {
            // rub strips door by door, the sliding door's rail, the joint of the rear doors
            let ends = [l.axle_f + self.arch_r() + 0.05, doors[1], doors[2], l.axle_r - self.arch_r() - 0.05];
            for i in 0..3 {
                let s = (self.s_at(ends[i]) + 0.012, self.s_at(ends[i + 1]) - 0.012);
                let w = |d: f64| self.w_at((s.0 + s.1) * 0.5, l.floor + 0.42 + d);
                self.skin(b, s, (w(-0.05), w(0.05)), (0.03, 0.008), Edge { gap: 0.0, roll: 0.004, depth: 0.012 }, 0.01, PLASTIC, |q| slab(q.u, q.p.z, ((s.0 + s.1) * 0.5, l.floor + 0.42), ((s.1 - s.0) * 0.5, 0.042), 0.012));
            }
            let s = (self.s_at(doors[2] + 0.05), self.s_at(l.hl - 0.32));
            self.skin(b, s, (self.w_at(s.0, l.belt - 0.12), self.w_at(s.0, l.belt - 0.06)), (0.04, 0.01), RAW, 0.0025, GAP, |q| slab(q.u, q.p.z, ((s.0 + s.1) * 0.5, l.belt - 0.09), ((s.1 - s.0) * 0.5, 0.009), 0.004));
            let len = self.round.len;
            self.skin(b, (len - self.joint_h(), len), (self.w_at(len, self.rear_joint(0.0)), 1.0), (0.01, 0.03), RAW, 0.0008 + 0.0009 * self.coarse, self.joint_mat(), |a| -slab(0.0, a.p.z, (0.0, self.plate_r()), (0.3, 0.085), 0.0));
        }
        if self.van {
            // an edge of plastic round the arches
            for (a, low) in [(l.axle_f, l.floor), (l.axle_r, self.tail_low())] {
                let w = self.arch_r() + 0.08;
                self.skin(b, (self.s_at(a - w), self.s_at(a + w)), (0.0, 0.76), (0.024, 0.022), Edge { gap: 0.0, roll: 0.006, depth: 0.02 }, 0.013, PLASTIC, |q| {
                    let d = self.from_arch(q.p.y, q.p.z);
                    (d - 0.045).max(-d).max(if q.p.y > a { low - q.p.z } else { -1.0 })
                });
            }
        }
        if self.suv() {
            // black plastic round the arches and along the sill
            let (s0, s1) = (self.s_at(l.axle_f - self.arch_r() - 0.12), self.s_at(l.axle_r + self.arch_r() + 0.12));
            self.skin(b, (s0, s1), (0.0, 0.76), (0.03, 0.025), Edge { gap: 0.0, roll: 0.004, depth: 0.012 }, 0.006, PLASTIC, |q| {
                let ring = (self.from_arch(q.p.y, q.p.z) - 0.055).max(-self.from_arch(q.p.y, q.p.z));
                let low = (q.p.z - sill - 0.045).max(-self.from_arch(q.p.y, q.p.z)).max(l.axle_f - q.p.y).max(q.p.y - l.axle_r);
                ring.min(low)
            });
        }
    }

    /// The bonnet's bright spear, from the nose back along its middle.
    fn spear(&self, h: &mut Piece) {
        let y0 = -self.l.hl + 0.10;
        let line: Vec<DVec3> = grid(0.0, 1.0, 0.1).into_iter().map(|t| self.deck_at(0.0, y0 + 0.62 * t) + DVec3::Z * mix(0.024, 0.003, smooth(0.0, 1.0, t))).collect();
        h.bar(&line, 0.0065, if self.coarse < 1.5 { 8 } else { 4 }, CHROME);
        h.lump(line[0] + DVec3::Y * 0.05, DVec3::new(0.013, 0.085, 0.020), DMat3::from_rotation_x(0.05), 0.9, if self.coarse < 1.5 { 7 } else { 3 }, CHROME, |q| DVec3::new(q.x * (1.0 - 0.5 * q.y / 0.085), q.y, q.z));
    }

    /// Bright work of a car of the 1950s and 60s: a strip along the side, the bonnet's ornament, handles, a mirror.
    fn brightwork(&self, b: &mut Piece) {
        let l = &self.l;
        let fine = self.coarse < 1.5;
        let z = l.belt - 0.235;
        let (s0, s1) = (self.s_at(-l.hl + 0.30), self.s_at(l.hl - 0.42));
        let w = self.w_at((s0 + s1) * 0.5, z);
        if self.coarse < 4.5 {
            self.skin(b, (s0, s1), (w - 0.10, w + 0.10), (0.05, 0.012), Edge { gap: 0.0, roll: 0.0025, depth: 0.006 }, 0.005, CHROME, |a| slab(a.u, a.p.z, ((s0 + s1) * 0.5, z), ((s1 - s0) * 0.5, 0.0115), 0.01));
        }
        for &y1 in &self.doors()[1..] {
            let s = self.s_at(y1 - 0.12);
            let p = self.flank(s, self.w_at(s, l.belt - 0.12));
            // a grip on two feet, its button behind it
            let line = [(-0.075, 0.0), (-0.068, 0.026), (0.02, 0.033), (0.06, 0.026), (0.066, 0.0)].map(|(y, x)| p + DVec3::new(x, y, 0.0));
            b.bar(&line, 0.0085, if fine { 8 } else { 4 }, CHROME);
            if fine {
                dome(b, p + DVec3::new(0.001, 0.085, 0.0), DVec3::X, 0.012, 0.012, 12, CHROME);
            }
        }
        // a round mirror on a stalk
        let y = l.cowl + 0.40;
        let s = self.s_at(y);
        let foot = self.flank(s, 0.93);
        let c = foot + DVec3::new(0.075, 0.03, 0.115);
        b.bar(&[foot, foot + DVec3::new(0.03, 0.0, 0.06), c], 0.007, 6, CHROME);
        b.lump(c - DVec3::Y * 0.008, DVec3::new(0.062, 0.026, 0.056), DMat3::IDENTITY, 1.0, if fine { 8 } else { 3 }, CHROME, |q| DVec3::new(q.x, q.y.min(0.012), q.z));
        dome(b, c + DVec3::Y * 0.0045, DVec3::Y, 0.052, 0.002, 18, CHROME);
    }

    /// Behind the bumper's openings: bars, mesh, fog lamps, the number plate.
    fn front_face(&self, f: &mut Piece) {
        let l = &self.l;
        let k = l.hw / 0.9;
        let fine = self.coarse < 1.5;
        for (rg, w) in [(0, (0.35, 0.9)), (1, (0.02, 0.4))] {
            self.skin(f, (0.0, 0.75 * k), w, (0.05, 0.03), RAW, -0.045, GAP, |a| if rg == 0 { self.grille(a.u, a.p.z) - 0.012 } else { self.intake(a.u, a.p.z) - 0.012 });
        }
        let at = |s: f64, z: f64, d: f64| {
            let p = self.flank(s, self.w_at(s, z));
            let n = self.round.out(DVec2::new(p.x, p.y)).extend(0.0);
            p - n * d
        };
        let mut bars = |z0: f64, z1: f64, n: usize, r: f64, d: f64, m: Mat, inside: &dyn Fn(f64, f64) -> f64| {
            for i in 0..n {
                let z = mix(z0, z1, (i as f64 + 0.5) / n as f64);
                let mut e = 0.0;
                while inside(e, z) < 0.0 && e < 0.9 {
                    e += 0.01;
                }
                if e > 0.03 {
                    let line: Vec<DVec3> = grid(0.0, e, 0.09).into_iter().map(|s| at(s, z, d)).collect();
                    f.bar(&line, r, if fine { 6 } else { 3 }, m);
                }
            }
        };
        let (hi, lo) = (self.brow(0.0) - 0.012, self.brow(0.0) - self.grille_h());
        let g = |s: f64, z: f64| self.grille(s, z);
        bars(lo, hi, if self.classic() { 5 } else if fine { 9 } else { 3 }, if self.classic() { 0.0085 } else { 0.0055 }, if self.classic() { 0.008 } else { 0.022 }, if self.classic() { CHROME } else { GLOSS }, &g);
        let il = l.floor + 0.045;
        let i = |s: f64, z: f64| self.intake(s, z);
        bars(il, il + if self.van { 0.12 } else { 0.095 }, if fine { 5 } else { 2 }, 0.005, 0.02, PLASTIC, &i);
        // chrome round the grille
        let zc = (lo + hi) * 0.5;
        let round: Vec<DVec3> = traced(&|s, z| self.grille(s, z) + 0.002, (0.0, zc), (0.0, std::f64::consts::PI), if fine { 40 } else { 12 }).into_iter().map(|(s, z)| at(s, z, -0.002)).collect();
        f.bar(&round, 0.0065, if fine { 6 } else { 3 }, if self.van { PLASTIC } else { CHROME });
        if self.classic() {
            return self.plate(f, self.flank(0.0, self.w_at(0.0, l.floor + 0.045)) - DVec3::Y * 0.02, -1.0);
        }
        // the maker's mark
        let zc = mix(lo, hi, 0.72);
        let c = at(0.0, zc, 0.004);
        ring(f, c, -DVec3::Y, 0.048 * k, 0.006, if fine { 24 } else { 8 }, CHROME);
        f.lump(c, DVec3::new(0.04, 0.006, 0.016) * k, DMat3::IDENTITY, 0.8, 4, CHROME, |q| q);
        // fog lamps in their dark corners
        self.skin(f, (0.68 * k, 1.02 * k), (0.05, 0.6), (0.03, 0.02), RAW, -0.03, GLOSS, |a| self.fog(a.u, a.p.z) - 0.008);
        let p = at(0.86 * k, l.floor + 0.17, 0.02);
        let n = self.round.out(DVec2::new(p.x, p.y)).extend(0.0);
        ring(f, p, n.lerp(-DVec3::Y, 0.6).normalize(), 0.032, 0.005, if fine { 28 } else { 12 }, REFLECTOR);
        dome(f, p, n.lerp(-DVec3::Y, 0.6).normalize(), 0.031, 0.008, if fine { 28 } else { 12 }, lamp(HEAD, 9));
        // number plate
        self.plate(f, self.flank(0.0, self.w_at(0.0, l.floor + 0.2)) - DVec3::Y * 0.012, -1.0);
    }
    fn plate(&self, p: &mut Piece, c: DVec3, end: f64) {
        let first = p.pos.len() as u32;
        let (w, h) = (0.26, 0.056);
        for (x, z, u, v) in [(0.0, -h, 0.5, 0.0), (w, -h, 1.0, 0.0), (w, h, 1.0, 1.0), (0.0, h, 0.5, 1.0)] {
            // (letters read from outside)
            let u = if end < 0.0 { u } else { 1.0 - u };
            p.vert_uv(c + DVec3::new(x, 0.0, z), DVec3::Y * end, PLATE, [u, v]);
        }
        p.quad([first, first + 1, first + 2, first + 3]);
        for (a, b) in [(DVec3::new(0.0, 0.0, h), DVec3::new(w, 0.0, h)), (DVec3::new(w, 0.0, h), DVec3::new(w, 0.0, -h)), (DVec3::new(w, 0.0, -h), DVec3::new(0.0, 0.0, -h))] {
            p.bar(&[c + a, c + b], 0.004, 4, SEAL);
        }
    }

    /// What a car has on one side only, or that must not be mirrored: the filler flap on the right, the maker's mark
    /// and the model's name at the back.
    pub fn marks(&self, shell: &'static str, name: &str) -> Piece {
        let l = &self.l;
        let mut b = Piece::new("marks", &[shell]);
        if self.classic() || self.coarse > 1.5 {
            return b;
        }
        // the gap round the flap: a ring just off the metal (closer to it, it dipped under it and showed as dashes)
        let (y, z) = (l.axle_r + 0.16, if self.van { l.belt - 0.24 } else { (self.r * 2.0 + 0.27).max(l.belt - 0.19) });
        let s = self.s_at(y);
        let r = if self.van { 0.085 } else { 0.074 };
        let edge = traced(&|a, c| slab(a, c, (s, z), (r, r), 0.03), (s, z), (0.0, std::f64::consts::TAU), 48);
        let n = edge.len() - 1;
        let us: Vec<f64> = (0..=n).map(|i| i as f64).collect();
        b.sheet(&us, &[0.0, 1.0], -DVec3::X, SHUT, |i, k| {
            let (a, c) = edge[i.round() as usize];
            let f = 1.0 - 0.0045 / r * k;
            let (a, c) = (s + (a - s) * f, z + (c - z) * f);
            let q = self.flank(a, self.w_at(a, c));
            DVec3::new(-q.x - 0.0018, q.y, q.z)
        });
        let len = self.round.len;
        let at = |x: f64, z: f64| {
            let t = len - x.abs();
            let q = self.flank(t, self.w_at(t, z));
            DVec3::new(q.x.abs() * x.signum(), q.y + 0.0045, q.z)
        };
        // the mark in the middle over the grip, the name to the left
        let top = if self.pickup() { l.deck - 0.265 } else { self.plate_r() } + if self.van { 0.58 } else { 0.095 };
        let h = 0.031;
        // (a van's on its left door, beside the joint)
        let c = at(if self.van { 0.12 } else { 1e-6 }, top + 0.058) + DVec3::Y * 0.004;
        // (a pickup's gate has its handle there)
        if !self.pickup() {
            ring(&mut b, c, DVec3::Y, 0.036, 0.0045, 24, CHROME);
            b.lump(c, DVec3::new(0.03, 0.005, 0.012), DMat3::IDENTITY, 0.8, 4, CHROME, |q| q);
        }
        let (mut x, z) = (if self.van { 0.66 } else { self.lid() - 0.045 }, top + 0.043);
        if self.van {
            // the handle on the right rear door: a dark cup with the lever across it
            let z = l.belt - 0.33;
            self.skin(&mut b, (len + 0.05, len + 0.27), (0.3, 0.9), (0.02, 0.012), Edge { gap: 0.0, roll: 0.003, depth: 0.006 }, 0.004, PLASTIC, |a| slab(a.u - len, a.p.z, (0.16, z), (0.095, 0.036), 0.018));
            self.skin(&mut b, (len + 0.05, len + 0.27), (0.3, 0.9), (0.02, 0.01), RAW, 0.0055, GAP, |a| slab(a.u - len, a.p.z, (0.16, z - 0.006), (0.078, 0.021), 0.012));
            let line = [(-0.09, 0.004), (-0.10, 0.016), (-0.21, 0.016), (-0.22, 0.004)].map(|(x, d)| at(x, z + 0.012) + DVec3::Y * d);
            b.bar(&line, 0.0095, 8, PLASTIC);
            // the silencer, its pipe under the bumper, the towing eye
            let e = DVec3::new(-0.40, l.hl - 0.42, l.floor + 0.10);
            b.lump(e, DVec3::new(0.10, 0.20, 0.075), DMat3::IDENTITY, 0.5, 6, CAST, |q| q);
            let end = DVec3::new(-0.52, l.hl - 0.03, l.floor + 0.085);
            b.bar(&[e, e + DVec3::new(-0.10, 0.22, 0.0), end], 0.026, 12, CAST);
            ring(&mut b, end, DVec3::Y, 0.026, 0.003, 16, CAST);
            dome(&mut b, end + DVec3::Y * 0.001, DVec3::Y, 0.024, 0.0, 14, GAP);
            ring(&mut b, DVec3::new(0.45, l.hl - 0.05, l.floor + 0.11), DVec3::X, 0.032, 0.009, 14, UNDER);
        }
        for ch in name.chars() {
            for line in letter(ch) {
                let line: Vec<DVec3> = line.iter().map(|p| at(x - p.0 * h, z + p.1 * h)).collect();
                b.bar(&line, 0.003, 4, CHROME);
            }
            x -= if ch == 'I' { 0.62 } else { 0.92 } * h;
        }
        b
    }

    fn lamps_and_plate(&self, b: &mut Piece) {
        if self.van {
            return self.plate(b, self.step_at(self.round.len, self.plate_r()) - DVec3::Y * 0.018, 1.0);
        }
        self.plate(b, self.flank(self.round.len, self.w_at(self.round.len, self.plate_r())) - DVec3::Y * 0.024, 1.0);
        if !self.square() {
            // a chrome grip over it
            let z = self.plate_r() + 0.095;
            let line: Vec<DVec3> = grid(0.0, 0.32, 0.08).into_iter().map(|t| self.flank(self.round.len - t, self.w_at(self.round.len - t, z)) + DVec3::Y * 0.002).collect();
            b.bar(&line, 0.008, 6, CHROME);
        }
    }

    /// Round headlamp in a chromed ring with the small lamp under it, upright tail lamp.
    fn round_lamps(&self, shell: &'static str) -> [Piece; 2] {
        let len = self.round.len;
        let fine = self.coarse < 1.5;
        let k = self.l.hw / 0.9;
        let mut h = Piece::new("headlamp", &[shell]);
        let (s, z, r) = self.eye();
        let on = |s: f64, z: f64| self.flank(s, self.w_at(s, z));
        let n = if fine { 40 } else { 12 };
        // it looks straight ahead: a short tunnel makes up for the wing's slope
        let c = on(s, z);
        let ahead = -DVec3::Y;
        let foot = (0..n).map(|i| std::f64::consts::TAU * i as f64 / n as f64).map(|t| on(s + (r + 0.002) * t.sin(), z + (r + 0.002) * t.cos()).y).fold(f64::MIN, f64::max);
        let face = c.y - 0.012;
        let ts = grid(0.0, std::f64::consts::TAU, std::f64::consts::TAU / n as f64);
        let mid = DVec3::new(c.x, face, c.z);
        super::rims::turned(&mut h, mid, ahead, &ts, &[(r + 0.012, face - foot - 0.004), (r + 0.012, -0.004), (r + 0.008, 0.006), (r + 0.001, 0.010), (r - 0.008, 0.006), (r - 0.012, -0.006)], CHROME, (1.0, 0.6), &|t, q| [t as f32, q.1 as f32]);
        let lens_r = r - 0.010;
        if fine {
            cup(&mut h, mid + ahead * 0.001, ahead, lens_r, lens_r * 0.35, 0.05, 32, REFLECTOR);
            dome(&mut h, mid - ahead * 0.045, ahead, lens_r * 0.36, 0.03, 16, lamp(HEAD, 2));
            dome(&mut h, mid - ahead * 0.012, ahead, 0.017, 0.012, 12, lamp(HEAD, 3));
            dome(&mut h, mid, ahead, lens_r, 0.022, 32, COVER);
        } else {
            dome(&mut h, mid, ahead, lens_r, 0.02, 12, lamp(HEAD, 2));
        }
        // sidelight and indicator, one over the other
        let q = on(s, z - r - 0.055);
        let nn = self.round.out(DVec2::new(q.x, q.y)).extend(0.0).lerp(ahead, 0.4).normalize();
        ring(&mut h, q + nn * 0.004, nn, 0.032, 0.005, if fine { 20 } else { 8 }, CHROME);
        dome(&mut h, q + nn * 0.004, nn, 0.029, 0.014, if fine { 16 } else { 8 }, lamp(AMBER, 7));
        let q2 = on(s - 0.085 * k, z - r - 0.055);
        ring(&mut h, q2 + nn * 0.004, nn, 0.025, 0.004, if fine { 20 } else { 8 }, CHROME);
        dome(&mut h, q2 + nn * 0.004, nn, 0.022, 0.010, if fine { 16 } else { 8 }, lamp([0.8, 0.82, 0.8], 1));

        let mut t = Piece::new("tail lamp", &[shell]);
        let span = (len - 1.05 * k, len - 0.5 * k);
        let w = (0.2, 0.95);
        let g = if fine { (0.014, 0.012) } else { (0.04, 0.03) };
        let tl = |a: &At| self.taillamp(len - a.u, a.p.z);
        let zc = self.l.deck - 0.20;
        self.skin(&mut t, span, w, g, Edge { gap: -0.012, roll: 0.004, depth: 0.012 }, 0.010, CHROME, |a| tl(&a).max(-(tl(&a) + 0.008)));
        for (m, lo, hi) in [(lamp(RED, 4), -0.02, 0.2), (lamp(RED, 5), -0.062, -0.022), (lamp(AMBER, 7), -0.2, -0.064)] {
            self.skin(&mut t, span, w, g, Edge { gap: 0.0005, roll: 0.003, depth: 0.012 }, 0.016, m, |a| (tl(&a) + 0.006).max((lo - (a.p.z - zc)).max(a.p.z - zc - hi)));
        }
        [h, t]
    }

    /// Lamps of the left side: (headlamp, tail lamp). Functions as in lights.rs; indicators are the left one's.
    pub fn lamps(&self, shell: &'static str) -> [Piece; 2] {
        let l = &self.l;
        let k = l.hw / 0.9;
        let len = self.round.len;
        let fine = self.coarse < 1.5;
        let mut h = Piece::new("headlamp", &[shell]);
        if self.classic() {
            return self.round_lamps(shell);
        }
        let (s0, s1) = if self.square() { (0.5, 1.2) } else { (0.36, 1.25) };
        let g = if fine { (0.022, 0.012) } else { (0.05, 0.03) };
        let span = (s0 * k, s1 * k);
        let w = (0.35, 0.95);
        if fine {
            // the bowl, deep behind its cover
            self.skin(&mut h, span, w, (0.03, 0.02), RAW, -0.055, BOWL, |a| self.headlamp(a.u, a.p.z) - 0.02);
            self.skin(&mut h, span, w, (0.02, 0.01), Edge { gap: 0.0, roll: 0.004, depth: 0.05 }, -0.008, BOWL, |a| (self.headlamp(a.u, a.p.z) + 0.004).abs() - 0.007);
        }
        let place = |s: f64, d: f64| {
            let z = mix(self.chin(s), self.brow(s), 0.5);
            let p = self.flank(s, self.w_at(s, z));
            let n = self.round.out(DVec2::new(p.x, p.y)).extend(0.0);
            p - n * d
        };
        let ahead = -DVec3::Y;
        // two projectors in chromed cups
        for (i, s) in (if self.square() { [0.66, 0.84] } else { [0.60, 0.78] }).into_iter().enumerate() {
            let c = place(s * k, 0.03);
            let r = if self.square() { 0.05 } else { [0.031, 0.034][i] };
            if fine {
                cup(&mut h, c, ahead, r * 1.35, r, 0.035, 20, REFLECTOR);
                dome(&mut h, c - ahead * 0.02, ahead, r, 0.022, 16, lamp(HEAD, [3, 2][i]));
            } else {
                dome(&mut h, place(s * k, 0.0), ahead, r * 1.3, 0.004, 8, lamp(HEAD, [3, 2][i]));
            }
        }
        // a light guide along the lower edge and up the outer end; the indicator lies over it
        let sv = |s: f64, z: f64, d: f64| {
            let p = self.flank(s, self.w_at(s, z));
            p - self.round.out(DVec2::new(p.x, p.y)).extend(0.0) * d
        };
        let (a, z) = ((s0 + 0.10) * k, (if self.square() { 0.95 } else { 1.0 }) * k);
        let drl: Vec<DVec3> = grid(a, z, 0.035).into_iter().map(|s| sv(s, self.chin(s) + 0.022, if fine { 0.014 } else { -0.002 })).collect();
        h.bar(&drl, 0.0055, if fine { 6 } else { 3 }, lamp([0.85, 0.87, 0.86], 1));
        let sig: Vec<DVec3> = grid(mix(a, z, 0.45), z, 0.035).into_iter().map(|s| sv(s, self.brow(s) - 0.022, if fine { 0.016 } else { -0.002 })).collect();
        h.bar(&sig, 0.006, if fine { 6 } else { 3 }, lamp(AMBER, 7));
        if fine {
            self.skin(&mut h, span, w, g, Edge { gap: 0.001, roll: 0.003, depth: 0.012 }, 0.0, COVER, |a| self.headlamp(a.u, a.p.z) + 0.002);
        } else {
            self.skin(&mut h, span, w, g, RAW, -0.004, TINTED, |a| self.headlamp(a.u, a.p.z));
        }

        let mut t = Piece::new("tail lamp", &[shell]);
        let span = (len - 1.3 * k, len - 0.3 * k);
        let w = (0.2, 0.95);
        let c = if self.square() { (0.86 * k, l.deck - 0.14) } else { (0.0, 0.0) };
        let tl = |a: &At| self.taillamp(len - a.u, a.p.z);
        // the lens: red all over, with the lit parts laid in it
        self.skin(&mut t, span, w, g, Edge { gap: 0.0015, roll: 0.004, depth: 0.014 }, 0.0, lens(RED), |a| tl(&a) + 0.001);
        let mut part = |m: Mat, f: &dyn Fn(f64, f64) -> f64| self.skin(&mut t, span, w, (g.0 * 0.6, g.1 * 0.7), RAW, 0.0015, m, |a| f(len - a.u, a.p.z).max(tl(&a) + 0.009));
        if self.square() {
            part(lamp(RED, 4), &|t, z| slab(t, z, (c.0, c.1 + 0.13), (0.2, 0.055), 0.0));
            part(lamp(RED, 5), &|t, z| slab(t, z, (c.0, c.1 + 0.02), (0.2, 0.045), 0.0));
            part(lamp(AMBER, 7), &|t, z| slab(t, z, (c.0, c.1 - 0.075), (0.2, 0.04), 0.0));
            part(lamp([0.7, 0.71, 0.7], 6), &|t, z| slab(t, z, (c.0, c.1 - 0.16), (0.2, 0.035), 0.0));
        } else {
            // a bright line round the lamp, the brake light inside it, indicator and reversing light inboard
            part(lamp(RED, 5), &|t, z| (self.taillamp(t, z) + 0.03).max((0.66 * k - t).max(t - 0.98 * k)));
            part(lamp(AMBER, 7), &|t, z| (self.taillamp(t, z) + 0.03).max((0.55 * k - t).max(t - 0.645 * k)));
            part(lamp([0.62, 0.62, 0.62], 6), &|t, z| (self.taillamp(t, z) + 0.03).max((0.44 * k - t).max(t - 0.535 * k)));
        }
        if !self.square() {
            let c = (0.8 * k, l.deck - 0.15);
            let line: Vec<DVec3> = traced(&|t, z| self.taillamp(t, z) + 0.017, c, (0.0, std::f64::consts::TAU), if fine { 60 } else { 16 }).into_iter().map(|(t, z)| self.flank(len - t, self.w_at(len - t, z))).collect();
            t.bar(&line, 0.0045, if fine { 6 } else { 3 }, lamp(RED, 4));
        }
        [h, t]
    }

    // ------------------------------------------------------------ the glasshouse

    /// Metres along the glasshouse's foot past its front corner, or before the rear one; scaled to the height.
    fn past(&self, a: &At, corner: f64) -> f64 {
        let scale = mix(1.0, self.top.len / self.base.len, (a.v / V0).min(1.0));
        (a.u - corner) * scale
    }
    fn band(&self, a: &At, lo: f64, hi: f64) -> f64 {
        let h = self.slant(a.u);
        both((lo - a.v / V0) * h, (a.v / V0 - hi) * h, 0.0)
    }
    fn windscreen(&self, a: &At) -> f64 {
        both(self.past(a, self.qa) + 0.035, self.band(a, 0.0, 0.955), 0.04)
    }
    fn rear_window(&self, a: &At) -> f64 {
        if self.kind == "van" {
            return 1.0;
        }
        both(-self.past(a, self.qc) + 0.09, self.band(a, if self.van { 0.12 } else { 0.04 }, if self.van { 0.86 } else { 0.92 }), 0.06)
    }
    /// The opening of the side windows.
    fn side_window(&self, a: &At) -> f64 {
        let (lo, hi) = if self.van { (0.03, 0.86) } else { (0.03, 0.885) };
        let front = 0.05 - self.past(a, self.qa);
        let rear = match self.kind {
            "van" => a.p.y - (self.doors()[1] - 0.05),
            "hatch" | "estate" | "suv" | "pickup" => self.past(a, self.qc) + 0.17,
            _ => self.past(a, self.qc) + 0.20 - 0.05 * (a.v / V0),
        };
        both(both(front, rear, 0.05), self.band(a, lo, hi), 0.03)
    }
    /// Pillars between the panes: middle and half width.
    fn pillars(&self) -> Vec<(f64, f64)> {
        match self.kind {
            "van" => vec![],
            "hatch" => vec![(self.doors()[1] - 0.02, 0.045), (self.doors()[2] - 0.06, 0.03)],
            "pickup" => vec![(self.doors()[1] - 0.02, 0.045)],
            "estate" | "suv" => vec![(self.doors()[1] - 0.02, 0.045), (self.doors()[2] - 0.02, 0.04)],
            _ => vec![(self.doors()[1] - 0.02, 0.045), (self.doors()[2] - 0.14, 0.018)],
        }
    }

    /// A rail along the roof, on three feet.
    fn rail(&self, c: &mut Piece) {
        let l = &self.l;
        let (y0, y1) = (l.roof_f + 0.18, l.roof_r - 0.12);
        let x = self.top.b - 0.11;
        let at = |y: f64, h: f64| DVec3::new(x - 0.05 * (2.0 * (y - y0) / (y1 - y0) - 1.0).powi(4), y, self.roof(x, y) + h);
        let n = if self.coarse < 1.5 { 6 } else { 3 };
        let line: Vec<DVec3> = grid(0.0, 1.0, 0.05).into_iter().map(|t| at(mix(y0, y1, t), mix(-0.01, 0.036, (smooth(0.0, 0.07, t) - smooth(0.93, 1.0, t)).max(0.0)))).collect();
        c.bar(&line, 0.013, n, if self.suv() { PLASTIC } else { DARK_ALLOY });
        c.lump(at((y0 + y1) * 0.5, 0.008), DVec3::new(0.012, 0.035, 0.022), DMat3::IDENTITY, 0.4, 3, PLASTIC, |q| q);
    }

    /// The left half of the roof, its pillars and the frames of the windows.
    pub fn cabin(&self, on: &[&'static str]) -> Piece {
        let l = &self.l;
        let mut c = Piece::new("cabin", on);
        if matches!(self.kind, "estate" | "suv") && self.coarse < 4.5 {
            self.rail(&mut c);
        }
        let q = (0.0, self.base.len);
        let open = |a: &At| self.windscreen(a).min(self.rear_window(a)).min(self.side_window(a));
        self.house_skin(&mut c, q, (0.0, 1.0), (0.03, 0.035), Edge { gap: 0.0, roll: 0.004, depth: 0.014 }, 0.0, PAINT, |a| -open(&a));
        // black round the side panes, and the pillars between them
        let frame = |a: &At| {
            let w = self.side_window(a);
            let bars = self.pillars().iter().map(|&(y, h)| (a.p.y - y - 0.12 * (a.v - 0.5)).abs() - h).fold(1.0, f64::min);
            w.max((-(w + 0.012)).min(if self.classic() { 1.0 } else { bars }))
        };
        if self.classic() {
            // pillars in the car's colour, a bright edge on each side
            let bars = |a: &At| self.pillars().iter().map(|&(y, h)| (a.p.y - y - 0.12 * (a.v - 0.5)).abs() - h).fold(1.0, f64::min);
            self.house_skin(&mut c, (self.qa, self.qc), (0.0, V0), (0.02, 0.05), Edge { gap: 0.0, roll: 0.002, depth: 0.012 }, -0.002, CHROME, |a| self.side_window(&a).max(bars(&a)));
            self.house_skin(&mut c, (self.qa, self.qc), (0.0, V0), (0.02, 0.05), Edge { gap: 0.0, roll: 0.002, depth: 0.004 }, 0.002, PAINT, |a| (self.side_window(&a) + 0.012).max(bars(&a) + 0.010));
        }
        self.house_skin(&mut c, (self.qa, self.qc), (0.0, V0), (0.02, 0.05), Edge { gap: 0.0, roll: 0.002, depth: 0.012 }, -0.002, if self.van { SEAL } else if self.classic() { CHROME } else { GLOSS }, |a| frame(&a));
        // a bright line under the windows
        self.house_skin(&mut c, (self.qa, self.qc), (0.0, 0.3), (0.06, 0.02), RAW, 0.003, if self.van { SEAL } else { CHROME }, |a| both(self.side_window(&a), ((a.v / V0 - 0.03) * self.slant(a.u)) - 0.014, 0.004));
        if self.van && self.coarse < 4.5 {
            self.van_doors(&mut c);
        }
        // the roof
        let (x, y) = ((0.0, self.top.b), (self.top.yc - self.top.a, self.top.yc + self.top.a));
        let us = grid(x.0, x.1, self.step(0.06));
        let vs = grid(y.0, y.1, self.step(0.06));
        for (lift, m, up) in [(0.0, PAINT, 1.0), (0.03, LINER, -1.0)] {
            let cut = |a: At| self.top.dist(DVec2::new(a.p.x, a.p.y)) + RAIL - 0.004 * self.coarse;
            Panel { us: &us, vs: &vs, surf: &|x, y| DVec3::new(x, y, self.roof(x, y)), out: &|_| DVec3::Z * up, inside: &cut, edge: RAW, lift, mat: m, uv: &|a| [a.p.y as f32, 3.0 + a.p.x as f32] }.cut(&mut c);
        }
        // the inside of the pillars and the rails
        let inner = Edge { gap: 0.0, roll: 0.0, depth: -1.0 };
        self.house_skin(&mut c, q, (0.0, 1.0), (0.08, 0.08), inner, 0.03, LINER, |a| -open(&a) - 0.008);
        // the dark band baked round the glass, seen from both sides
        for s in [RAW, inner] {
            let lift = if s.depth < 0.0 { 0.008 } else { -0.005 };
            // (the cells are narrower than the band, or stretches of it along the pillars go missing)
            self.house_skin(&mut c, (0.0, self.qa + 0.1), (0.0, V0), (0.024, 0.03), s, lift, GAP, |a| {
                let w = self.windscreen(&a);
                let wide = if self.classic() { 0.016 } else { 0.055 - 0.025 * smooth(0.08, 0.3, a.v) };
                w.max(-(w + wide))
            });
            self.house_skin(&mut c, (self.qc - 0.2, self.base.len), (0.0, V0), (0.028, 0.03), s, lift, GAP, |a| {
                let w = self.rear_window(&a);
                w.max(-(w + if self.classic() { 0.016 } else { 0.035 }))
            });
        }
        // wipers
        if self.coarse < 3.0 {
            for (x0, reach) in [(0.10, 0.56), (-0.5, 0.52)] {
                let foot = |x: f64| self.base.yc - self.base.a * (1.0 - (x / self.base.b).abs().min(0.98).powf(self.base.m)).powf(1.0 / self.base.p);
                let q_of = |x: f64| x; // (near the middle the way along the foot is the way across)
                let at = |x: f64, v: f64, d: f64| {
                    let p = self.house(q_of(x), v);
                    let n = (self.house(q_of(x) + 0.01, v) - p).cross(self.house(q_of(x), v + 0.01) - p).normalize_or_zero();
                    p + if n.z < 0.0 { -n } else { n } * d
                };
                let pivot = DVec3::new(x0, foot(x0) - 0.03, self.deck(x0, foot(x0)) + 0.005);
                let blade: Vec<DVec3> = grid(0.0, 1.0, 0.12).into_iter().map(|t| at(x0 - 0.06 + reach * t, 0.085 - 0.02 * t, 0.009)).collect();
                let mid = blade[blade.len() / 2];
                c.bar(&blade, 0.0055, 4, SEAL);
                c.bar(&[pivot, pivot + DVec3::Z * 0.02, mid + DVec3::new(0.0, -0.004, 0.012)], 0.006, 5, PLASTIC);
            }
        }
        if !self.van && !self.classic() && self.coarse < 3.0 {
            // aerial
            let y = l.roof_r - 0.12;
            c.lump(DVec3::new(0.0, y, self.roof(0.0, y) + 0.012), DVec3::new(0.02, 0.075, 0.03), DMat3::IDENTITY, 0.7, 5, PAINT, |q| DVec3::new(q.x * (1.0 - 0.5 * (q.z / 0.03).max(0.0)), q.y + 0.5 * q.z.max(0.0), q.z * (0.55 + 0.45 * q.y / 0.075)));
        }
        c
    }

    /// Half the width of a joint laid on a van's walls: from further off about as wide as a pixel, or it is seen in some
    /// pixels only, or in none (the shader makes it lighter there, car_surface `SHUT`).
    fn joint_h(&self) -> f64 {
        if self.coarse < 2.0 {
            0.0028
        } else if self.coarse < 3.0 {
            0.008
        } else {
            0.013
        }
    }
    /// What such a joint is made of: darker from further off, where the shader has made `SHUT` nearly the paint itself.
    fn joint_mat(&self) -> Mat {
        let k = if self.coarse < 2.0 { 1.0 } else { 0.62 };
        Mat { col: [k, k, k, 1.0], ..SHUT }
    }
    /// The joints of a van's sliding and rear doors over the waistline, the panes of the rear doors.
    fn van_doors(&self, c: &mut Piece) {
        let len = self.base.len;
        // the way round where the wall is `y` along, at a height
        let at = |y: f64, v: f64| {
            let (mut lo, mut hi) = (self.qa, len);
            for _ in 0..30 {
                let m = (lo + hi) * 0.5;
                if self.house(m, v).y < y { lo = m } else { hi = m }
            }
            lo
        };
        // (laid on the wall, not cut into it. In cells longer than the wall's own they dipped under its paint where it
        // bends, and thinner than a pixel in black they broke up into dashes: wider from further off, and darkened paint)
        let h = self.joint_h();
        let lift = 0.0008 + 0.0009 * self.coarse;
        const V: f64 = 0.80;
        let doors = self.doors();
        let (d1, d2, ql) = (doors[1], doors[2], len - self.lid());
        // (the joints along the top are wider, as on real vans: nearly level, a line half a pixel high comes and goes along
        // the row of pixels it lies in)
        let up = h * if self.coarse < 2.0 { 1.6 } else { 1.0 } / self.slant(len) * V0;
        for y in [d1, d2] {
            let surf = |t: f64, v: f64| self.house(at(y, v) + t, v);
            Panel { us: &[-h, h], vs: &grid(0.0, V, 0.04), surf: &surf, out: &|_| DVec3::X, inside: &|_| -1.0, edge: RAW, lift, mat: self.joint_mat(), uv: &|a| [a.p.y as f32, 1.0 + a.p.z as f32] }.cut(c);
        }
        for (q, v) in [((at(d1, V), at(d2, V)), (V - up, V + up)), ((len - h, len), (0.0, V)), ((ql - h, ql + h), (0.0, V)), ((ql, len), (V - up, V + up))] {
            self.house_skin(c, q, v, (0.03, 0.03), RAW, lift, self.joint_mat(), |_| -1.0);
        }
        // the hinges of the rear doors, two on each side
        let hinge = |p: DVec3, n: DVec2| {
            let turn = DMat3::from_rotation_z((-n.x).atan2(n.y));
            (p + n.extend(0.0) * 0.004, turn)
        };
        let (wl, zl) = (self.round.len - self.lid() + 0.026, self.rear_joint(0.0) + 0.11);
        let (p, q) = (self.flank(wl, self.w_at(wl, zl)), self.house(ql + 0.026, 0.62));
        for (p, n) in [(p, self.round.out(DVec2::new(p.x, p.y))), (q, self.base.out(DVec2::new(q.x, q.y)))] {
            let (p, turn) = hinge(p, n);
            c.lump(p, DVec3::new(0.030, 0.012, 0.022), turn, 0.35, 4, PAINT, |q| q);
        }
        // dark panes in rubber
        let k = self.slant(len) / V0;
        let pane = |a: &At| slab(len - a.u, a.v * k, (self.lid() * 0.5, 0.42 * k), (self.lid() * 0.5 - 0.075, 0.25 * k), 0.05);
        self.house_skin(c, (ql, len), (0.0, V), (0.03, 0.03), Edge { gap: 0.0, roll: 0.004, depth: 0.01 }, 0.004, SEAL, |a| pane(&a) - 0.014);
        self.house_skin(c, (ql, len), (0.0, V), (0.04, 0.04), RAW, 0.0055, GLOSS, |a| pane(&a));
    }

    /// The left half as seen from across a square: whole surfaces with the windows and lamps laid on them.
    pub fn distant(&self) -> Piece {
        let l = &self.l;
        let len = self.round.len;
        let mut p = Piece::new("car", &[]);
        self.skin(&mut p, (0.0, len), (0.0, 1.0), (0.024, 0.033), RAW, 0.0, PAINT, |a| -self.from_arch(a.p.y, a.p.z));
        self.top_skin(&mut p, (0.0, l.hw), (-l.hl, l.hl), 0.05, RAW, 0.0, PAINT, |a| self.off_deck(a.p).max(-(self.base.dist(DVec2::new(a.p.x, a.p.y)) + 0.05)));
        self.house_skin(&mut p, (0.0, self.base.len), (0.0, 1.0), (0.04, 0.05), RAW, 0.0, PAINT, |_| -1.0);
        let us = grid(0.0, self.top.b, 0.3);
        let vs = grid(self.top.yc - self.top.a, self.top.yc + self.top.a, 0.4);
        Panel { us: &us, vs: &vs, surf: &|x, y| DVec3::new(x, y, self.roof(x, y)), out: &|_| DVec3::Z, inside: &|a| self.top.dist(DVec2::new(a.p.x, a.p.y)) + RAIL + 0.03, edge: RAW, lift: 0.002, mat: PAINT, uv: &|a| [a.p.y as f32, 3.0 + a.p.x as f32] }.cut(&mut p);
        // (the large cells of the deck and the roof stop short of the turn: a hem from it in under them)
        p.sheet(&grid(0.0, len, 0.22), &[0.0, 1.0], DVec3::Z, PAINT, |s, t| {
            let a = self.flank(s, 1.0);
            let q = DVec2::new(a.x, a.y) - self.round.out(DVec2::new(a.x, a.y)) * 0.16 * t;
            DVec3::new(q.x.max(0.0), q.y, self.deck(q.x, q.y) - 0.001 - 0.006 * t)
        });
        p.sheet(&grid(0.0, self.base.len, 0.22), &[0.0, 1.0], DVec3::Z, PAINT, |s, t| {
            let a = self.house(s, 1.0);
            let q = DVec2::new(a.x, a.y) - self.top.out(DVec2::new(a.x, a.y)) * 0.16 * t;
            DVec3::new(q.x.max(0.0), q.y, self.roof(q.x, q.y) - 0.001 - 0.006 * t)
        });
        self.house_skin(&mut p, (0.0, self.base.len), (0.0, V0), (0.02, 0.04), RAW, 0.012, TINTED, |a| self.windscreen(&a).min(self.rear_window(&a)).min(self.side_window(&a)));
        self.skin(&mut p, (0.0, 1.3), (0.0, 0.95), (0.012, 0.008), RAW, 0.012, GLOSS, |a| self.grille(a.u, a.p.z).min(self.intake(a.u, a.p.z)));
        self.skin(&mut p, (0.3, 1.3), (0.3, 0.95), (0.012, 0.008), RAW, 0.012, lamp([0.32, 0.33, 0.34], 2), |a| self.headlamp(a.u, a.p.z));
        self.skin(&mut p, (len - 1.35, len - 0.3), (0.2, 0.95), (0.012, 0.008), RAW, 0.012, lamp(RED, 4), |a| self.taillamp(len - a.u, a.p.z));
        self.skin(&mut p, (len - 1.0, len - 0.65), (0.2, 0.95), (0.012, 0.008), RAW, 0.02, lamp(RED, 5), |a| self.taillamp(len - a.u, a.p.z) + 0.02);
        for (end, z) in [(-1.0, l.floor + 0.2), (1.0, self.plate_r())] {
            let s = if end < 0.0 { 0.0 } else { len };
            p.sheet(&[0.0, 0.26], &[-0.055, 0.055], DVec3::Y * end, PLATE, |x, v| self.flank(s, self.w_at(s, z)) + DVec3::new(x, end * 0.03, v));
        }
        p
    }

    /// The panes of the left half: windscreen, rear window, side.
    pub fn glass(&self, on: &[&'static str], m: Mat, lift: f64) -> [Piece; 3] {
        let fold = Edge { gap: 0.0, roll: 0.0, depth: 0.0 };
        let more = if self.coarse >= 1.5 { 0.02 } else { 0.002 };
        let mut a = Piece::new("windscreen", on);
        self.house_skin(&mut a, (0.0, self.qa + 0.05), (0.0, V0), (0.08, 0.06), fold, lift, m, |a| self.windscreen(&a) - more);
        let mut b = Piece::new("rear window", on);
        self.house_skin(&mut b, (self.qc - 0.1, self.base.len), (0.0, V0), (0.08, 0.06), fold, lift, m, |a| self.rear_window(&a) - more);
        let mut c = Piece::new("side windows", on);
        let bars = self.pillars();
        self.house_skin(&mut c, (self.qa, self.qc), (0.0, V0), (0.05, 0.05), fold, lift, m, |a| {
            // (dark glass seen from further off: one pane tucked in behind the frame and the pillars, so that no
            // coarsely cut corner stays open)
            if self.coarse >= 1.5 {
                return self.side_window(&a) - 0.025;
            }
            let gap = bars.iter().map(|&(y, h)| (a.p.y - y - 0.12 * (a.v - 0.5)).abs() - h).fold(1.0, f64::min);
            (self.side_window(&a) + 0.01).max(-gap - 0.002)
        });
        [a, b, c]
    }
    /// A point inside the side's skin, `d` metres in.
    pub fn inside(&self, y: f64, z: f64, d: f64) -> DVec3 {
        let s = self.s_at(y);
        let p = self.flank(s, self.w_at(s, z).clamp(0.0, W0));
        DVec3::new(p.x - d, p.y, p.z)
    }
}

pub const BAND: Mat = Mat { col: [0.75, 0.74, 0.7, 0.0], id: M_CAR, layer: finish::BAND };

/// The line where a distance is zero, seen from a point inside it: rays from straight up round to an angle.
/// Another line in the middle of each cell of a grid that is `fine`.
fn halve(g: &mut Vec<f64>, fine: &dyn Fn(f64) -> bool) {
    let more: Vec<f64> = g.windows(2).map(|c| (c[0] + c[1]) * 0.5).filter(|m| fine(*m)).collect();
    g.extend(more);
    g.sort_by(f64::total_cmp);
}

/// Strokes of a badge's letters, in a field 0.6 wide and 1 high.
fn letter(c: char) -> &'static [&'static [(f64, f64)]] {
    match c {
        'A' => &[&[(0.0, 0.0), (0.3, 1.0), (0.6, 0.0)], &[(0.11, 0.36), (0.49, 0.36)]],
        'E' => &[&[(0.55, 0.0), (0.0, 0.0), (0.0, 1.0), (0.55, 1.0)], &[(0.0, 0.52), (0.45, 0.52)]],
        'H' => &[&[(0.0, 0.0), (0.0, 1.0)], &[(0.6, 0.0), (0.6, 1.0)], &[(0.0, 0.52), (0.6, 0.52)]],
        'I' => &[&[(0.3, 0.0), (0.3, 1.0)]],
        'L' => &[&[(0.0, 1.0), (0.0, 0.0), (0.52, 0.0)]],
        'N' => &[&[(0.0, 0.0), (0.0, 1.0), (0.6, 0.0), (0.6, 1.0)]],
        'O' => &[&[(0.3, 0.0), (0.08, 0.14), (0.0, 0.5), (0.08, 0.86), (0.3, 1.0), (0.52, 0.86), (0.6, 0.5), (0.52, 0.14), (0.3, 0.0)]],
        'R' => &[&[(0.0, 0.0), (0.0, 1.0), (0.42, 1.0), (0.56, 0.86), (0.56, 0.64), (0.42, 0.5), (0.0, 0.5)], &[(0.3, 0.5), (0.6, 0.0)]],
        'T' => &[&[(0.3, 0.0), (0.3, 1.0)], &[(0.0, 1.0), (0.6, 1.0)]],
        'U' => &[&[(0.0, 1.0), (0.0, 0.2), (0.14, 0.0), (0.46, 0.0), (0.6, 0.2), (0.6, 1.0)]],
        'V' => &[&[(0.0, 1.0), (0.3, 0.0), (0.6, 1.0)]],
        _ => &[],
    }
}

fn traced(d: &dyn Fn(f64, f64) -> f64, c: (f64, f64), turn: (f64, f64), n: usize) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = vec![];
    let hit = |t: f64| {
        let (mut lo, mut hi) = (0.0, 1.2);
        for _ in 0..30 {
            let m = (lo + hi) * 0.5;
            if d(c.0 + t.sin() * m, c.1 + t.cos() * m) < 0.0 { lo = m } else { hi = m }
        }
        (c.0 + t.sin() * lo, c.1 + t.cos() * lo)
    };
    // (many rays, thinned to even steps)
    let fine: Vec<(f64, f64)> = grid(turn.0, turn.1, (turn.1 - turn.0) / 1500.0).into_iter().map(hit).collect();
    let len: f64 = fine.windows(2).map(|w| (w[0].0 - w[1].0).hypot(w[0].1 - w[1].1)).sum();
    let mut run = 0.0;
    out.push(fine[0]);
    for w in fine.windows(2) {
        run += (w[0].0 - w[1].0).hypot(w[0].1 - w[1].1);
        if run >= len / n as f64 {
            out.push(w[1]);
            run = 0.0;
        }
    }
    out.push(fine[fine.len() - 1]);
    out
}

/// A round bead.
pub(crate) fn ring(p: &mut Piece, c: DVec3, axis: DVec3, r: f64, w: f64, n: usize, m: Mat) {
    let a = axis.cross(if axis.z.abs() < 0.9 { DVec3::Z } else { DVec3::X }).normalize();
    let b = axis.cross(a);
    let line: Vec<DVec3> = (0..=n).map(|i| std::f64::consts::TAU * i as f64 / n as f64).map(|t| c + (a * t.cos() + b * t.sin()) * r).collect();
    p.bar(&line, w, 6, m);
}

/// A lens bulging `h` along `axis` over a circle.
pub(crate) fn dome(p: &mut Piece, c: DVec3, axis: DVec3, r: f64, h: f64, n: usize, m: Mat) {
    let a = axis.cross(if axis.z.abs() < 0.9 { DVec3::Z } else { DVec3::X }).normalize();
    let b = axis.cross(a);
    p.sheet(&grid(0.0, 1.0, 1.0 / n as f64), &[0.02, 0.35, 0.65, 0.88, 1.0], axis, m, |u, v| {
        let t = std::f64::consts::TAU * u;
        c + (a * t.cos() + b * t.sin()) * r * v + axis * h * (1.0 - v * v)
    });
}

/// A cup open towards `axis`: from radius `r1` at its mouth to `r0` at its floor, `d` deep.
pub(crate) fn cup(p: &mut Piece, c: DVec3, axis: DVec3, r1: f64, r0: f64, d: f64, n: usize, m: Mat) {
    let a = axis.cross(if axis.z.abs() < 0.9 { DVec3::Z } else { DVec3::X }).normalize();
    let b = axis.cross(a);
    p.sheet_by(&grid(0.0, 1.0, 1.0 / n as f64), &[0.0, 0.3, 0.7, 1.0], |q| (c - q) - axis * (c - q).dot(axis) + axis * 0.01, m, |u, v| {
        let t = std::f64::consts::TAU * u;
        c + (a * t.cos() + b * t.sin()) * mix(r0, r1, v * v) + axis * (d * (v - 0.7))
    });
}
