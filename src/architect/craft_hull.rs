//! Hulls: one smooth surface from the keel to the rail, drawn from the lines of the ship (how fine the bow is at the
//! water and at the deck, the flare between, the bilge, the run to the stern), with decks, bulwarks, rust and names.

use super::super::kit::{Kb, Mat};
use super::super::lettering::Face;
use super::super::sitekit::v;
use super::skin::*;
use glam::{Vec2, Vec3};

pub struct Hull {
    pub len: f32,
    pub beam: f32,
    /// height of the deck at its lowest, depth of the keel
    pub deck: f32,
    pub draught: f32,
    /// share of the length in which the bow widens to full breadth: at the water line, at the deck
    pub entry: [f32; 2],
    /// the same for the stern
    pub run: [f32; 2],
    /// rise of the deck at the bow and at the stern
    pub sheer: [f32; 2],
    /// how far the stem and the stern lean out over the water
    pub rake: [f32; 2],
    /// breadth of a flat stern, 0 for one that is rounded in plan
    pub transom: f32,
    /// the round of the bilge: across, up
    pub bilge: [f32; 2],
    /// how much the topsides lean in towards the rail, as a share of the half breadth
    pub tumble: f32,
    /// height of the shell over the deck along the ship: (share of the length, height), rising in share
    pub wall: Vec<(f32, f32)>,
}

/// Materials of a hull.
pub struct Coat<'a> {
    pub side: Mat,
    pub under: Mat,
    pub deck: Mat,
    /// top of the underwater paint
    pub line: f32,
    /// paint over the side colour, the first over the later ones
    pub areas: Vec<Area<'a>>,
    pub inner: Mat,
    /// uv scale: metres of the material's own pattern for a metre of ship; planks run along instead
    pub plate: f32,
    pub planks: bool,
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Hull {
    pub fn half(&self) -> f32 {
        self.len * 0.5
    }
    /// Height of the deck's edge.
    pub fn top(&self, t: f32) -> f32 {
        let a = ((0.4 - t) / 0.4).max(0.0).powf(2.2) * self.sheer[0];
        let b = ((t - 0.6) / 0.4).max(0.0).powf(2.0) * self.sheer[1];
        self.deck + a + b
    }
    pub fn wall_at(&self, t: f32) -> f32 {
        let w = &self.wall;
        if t <= w[0].0 { return w[0].1; }
        for q in w.windows(2) {
            if t <= q[1].0 { return q[0].1 + (q[1].1 - q[0].1) * (t - q[0].0) / (q[1].0 - q[0].0).max(1e-5); }
        }
        w[w.len() - 1].1
    }
    /// Half breadth at `t` along (0 bow, 1 stern) and height share `w`: -1 keel, 0 water line, 1 deck.
    pub fn wide(&self, t: f32, w: f32) -> f32 {
        let b = self.beam * 0.5;
        let hk = (w + 1.0) * self.draught;
        let mut m = b;
        if w < 0.0 || hk < self.bilge[1] {
            let q = (1.0 - hk / self.bilge[1]).clamp(0.0, 1.0);
            m = b - self.bilge[0] * (1.0 - (1.0 - q * q).sqrt());
        }
        let up = w.clamp(0.0, 1.0);
        m *= 1.0 - self.tumble * up * up;
        let k = up.powf(1.4);
        let e = self.entry[0] + (self.entry[1] - self.entry[0]) * k;
        let fwd = if t < e { (1.0 - (1.0 - t / e).powf(1.75 + 0.9 * k)).max(0.0).powf(1.0 - 0.32 * k) } else { 1.0 };
        let r = self.run[0] + (self.run[1] - self.run[0]) * ease(up * 1.6);
        let aft = if t > 1.0 - r {
            let q = (t - 1.0 + r) / r;
            // under water the run closes on the propeller
            let tw = self.transom * ease((w + 0.35) / 0.45);
            if self.transom > 0.05 { tw + (1.0 - tw) * (1.0 - q.powf(1.9 + 1.4 * up)) } else { (1.0 - q.powf(1.7 + 1.1 * up)).max(0.0).powf(1.0 - 0.5 * ease((w + 0.2) * 1.4)) }
        } else { 1.0 };
        m * fwd * aft
    }
    /// A point of the right side; `w` past 1 climbs the shell above the deck.
    pub fn p(&self, t: f32, w: f32) -> Vec3 {
        let q = w.min(1.0);
        let lean = ease((q + 0.25) / 1.25).powf(0.8);
        let z0 = -self.half() + self.rake[0] * (1.0 - lean);
        let z1 = self.half() - self.rake[1] * (1.0 - ease((q + 0.15) / 1.15)) - self.len * 0.03 * (-q - 0.2).max(0.0);
        let top = self.top(t);
        let y = if w < 0.0 { w * self.draught } else { q * top + (w - 1.0).max(0.0) * self.wall_at(t) };
        v(self.wide(t, q), y, z0 + (z1 - z0) * t)
    }
    /// The point of the side at length `z` and height `y`.
    pub fn at(&self, z: f32, y: f32) -> Vec3 {
        let (t, w) = self.find(z, y);
        self.p(t, w)
    }
    pub fn find(&self, z: f32, y: f32) -> (f32, f32) {
        let mut t = z / self.len + 0.5;
        let mut w = 0.5;
        for _ in 0..4 {
            let top = self.top(t);
            w = if y < 0.0 { (y / self.draught).max(-1.0) } else if y > top { 1.0 + ((y - top) / self.wall_at(t).max(0.05)).min(1.0) } else { y / top };
            let (a, b) = (self.p(0.0, w).z, self.p(1.0, w).z);
            t = ((z - a) / (b - a)).clamp(0.0, 1.0);
        }
        (t, w)
    }
    pub fn normal(&self, t: f32, w: f32) -> Vec3 {
        normal(&|t, w| self.p(t, w), &|_, _, _| v(1.0, 0.0, 0.0), &[0.0, 1.0], &[-1.0, 2.0], t.clamp(0.002, 0.998), w)
    }
    /// Half breadth of the deck at length `z`.
    pub fn deck_half(&self, z: f32) -> f32 {
        self.wide((z / self.len + 0.5).clamp(0.0, 1.0), 1.0)
    }
    /// Height of the deck at length `z`.
    pub fn deck_y(&self, z: f32) -> f32 {
        self.top((z / self.len + 0.5).clamp(0.0, 1.0))
    }

    fn stations(&self, n: usize) -> Vec<f32> {
        // close at the ends, where the hull curves; a station at every step of the shell
        let mut ts: Vec<f32> = (0..=n).map(|i| { let q = i as f32 / n as f32; let e = if q < 0.5 { (q * 2.0).powf(1.75) * 0.5 } else { 1.0 - ((1.0 - q) * 2.0).powf(1.75) * 0.5 }; e * 0.75 + q * 0.25 }).collect();
        ts.extend(self.wall.iter().map(|w| w.0).filter(|t| *t > 0.0 && *t < 1.0));
        ts.sort_by(f32::total_cmp);
        ts.dedup_by(|a, b| (*a - *b).abs() < 2e-4);
        ts
    }

    pub fn draw(&self, k: &mut Kb, c: &Coat, seed: u64, n: usize, up: usize, worn: f32) {
        let ts = self.stations(n);
        let mut ws = vec![-1.0, -0.82, -0.5, -0.2, 0.0];
        ws.extend(steps(0.0, 1.0, up).into_iter().skip(1));
        ws.push(2.0);
        let line = c.line;
        let sc = c.plate;
        let girth = self.beam * 0.4 + self.draught + self.deck;
        for x in [1.0f32, -1.0] {
            let f = |t: f32, w: f32| self.p(t, w) * v(x, 1.0, 1.0);
            let out = move |t: f32, w: f32, _: Vec3| v(x, if w < -0.6 { -0.7 } else { 0.0 }, if t < 0.01 { -0.3 } else { 0.0 });
            let tone = |p: Vec3, col: Vec3| self.tone(p, col, seed + (x > 0.0) as u64, line, worn);
            let mut areas = vec![area(c.under, move |p: Vec3| p.y - line)];
            areas.extend(c.areas.iter().map(|a| Area { sides: a.sides.iter().map(|s| Box::new(move |p: Vec3| s(p)) as Side).collect(), m: a.m }));
            let planks = c.planks;
            let uv = move |_: f32, w: f32, p: Vec3| if planks { [(w + 1.0) * girth * 0.5 + 40.0, p.z] } else { [p.z * sc + 300.0, p.y * sc + 60.0] };
            Skin { f: &f, out: &out, m: c.side, areas: &areas, tone: Some(&tone), uv: &uv }.draw(k, &ts, &ws);
        }
        // the flat stern
        if self.transom > 0.05 {
            let f = |a: f32, w: f32| self.p(1.0, w) * v(a, 1.0, 1.0);
            let tone = |p: Vec3, col: Vec3| self.tone(p, col, seed + 2, line, worn);
            let planks = c.planks;
            Skin { f: &f, out: &|_, _, _| Vec3::Z, m: c.side, areas: &[area(c.under, move |p: Vec3| p.y - line)], tone: Some(&tone), uv: &move |_, _, p| if planks { [p.y + 40.0, p.x] } else { [p.x * sc + 300.0, p.y * sc + 60.0] } }.draw(k, &steps(-1.0, 1.0, 6), &ws);
        }
        for q in ts.windows(2) {
            let (a, b) = (self.p(q[0], -1.0), self.p(q[1], -1.0));
            let m = v(-1.0, 1.0, 1.0);
            k.quad_uv([a, b, b * m, a * m], [[a.x, a.z], [b.x, b.z], [-b.x, b.z], [-a.x, a.z]], -Vec3::Y, &c.under, [1.0; 4]);
        }
        self.floor(k, &ts, 0.0, 1.0, 0.0, &c.deck, c.plate);
        // inside of the shell and the cap on it
        let thick = (self.beam * 0.006).clamp(0.04, 0.18);
        let cap = blend(c.inner, c.side, 0.35);
        for x in [1.0f32, -1.0] {
            let ring: Vec<[Vec3; 4]> = ts.iter().map(|t| {
                let o = self.p(*t, 2.0);
                let i = v((o.x - thick).max(0.0), o.y, o.z + if *t < 0.02 { thick } else if *t > 0.98 { -thick } else { 0.0 });
                [o, i, v(i.x, self.top(*t), i.z), v(o.x, o.y - 0.0, o.z)].map(|p| p * v(x, 1.0, 1.0))
            }).collect();
            for r in ring.windows(2) {
                let uv = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| [a, b, c, d].map(|p| [p.z, p.y + 10.0]);
                k.quad_uv([r[0][0], r[1][0], r[1][1], r[0][1]], uv(r[0][0], r[1][0], r[1][1], r[0][1]), Vec3::Y, &cap, [1.0; 4]);
                let n = v(-x, 0.0, 0.0);
                k.quad_uv([r[0][1], r[1][1], r[1][2], r[0][2]], uv(r[0][1], r[1][1], r[1][2], r[0][2]), n, &c.inner, [1.0, 1.0, 0.6, 0.6]);
            }
        }
        if self.transom > 0.05 {
            let o = self.p(1.0, 2.0);
            k.obox(v(0.0, (o.y + self.top(1.0)) * 0.5 + 0.001, o.z - thick * 1.25), [Vec3::X, Vec3::Y, Vec3::Z], v(o.x - 0.02, (o.y - self.top(1.0)) * 0.5, thick), &c.inner);
        }
    }

    /// A level of deck between two stations, `up` over the main deck.
    pub fn deck_at(&self, k: &mut Kb, t0: f32, t1: f32, up: f32, m: &Mat, scale: f32) {
        let ts: Vec<f32> = self.stations(40).into_iter().filter(|t| *t > t0 + 0.003 && *t < t1 - 0.003).collect();
        let ts: Vec<f32> = [t0].into_iter().chain(ts).chain([t1]).collect();
        self.floor(k, &ts, t0, t1, up, m, scale);
    }
    fn floor(&self, k: &mut Kb, ts: &[f32], t0: f32, t1: f32, up: f32, m: &Mat, scale: f32) {
        for q in ts.windows(2) {
            if q[0] < t0 - 1e-4 || q[1] > t1 + 1e-4 { continue; }
            let (a, b) = (self.p(q[0], 1.0) + Vec3::Y * up, self.p(q[1], 1.0) + Vec3::Y * up);
            let r = v(-1.0, 1.0, 1.0);
            k.quad_uv([a, b, b * r, a * r], [[a.x * scale + 100.0, a.z * scale + 400.0], [b.x * scale + 100.0, b.z * scale + 400.0], [-b.x * scale + 100.0, b.z * scale + 400.0], [-a.x * scale + 100.0, a.z * scale + 400.0]], Vec3::Y, m, [0.92; 4]);
        }
    }

    /// Dirt of the sea: weed and salt at the water line, plates faded unevenly, darker under the rail.
    fn tone(&self, p: Vec3, c: Vec3, seed: u64, line: f32, worn: f32) -> Vec3 {
        let n = drift(seed, p.z * 0.23) * 0.6 + drift(seed + 7, p.z * 0.61 + p.y * 0.4) * 0.4;
        let mut o = c * (1.0 + worn * 0.3 * (n - 0.5));
        let wet = (1.0 - (p.y - 0.1).abs() / (0.5 + 0.12 * line)).clamp(0.0, 1.0);
        o = o.lerp(v(0.05, 0.055, 0.035), wet * worn * (0.35 + 0.5 * n));
        let salt = ((p.y - line) / self.deck.max(0.1)).clamp(0.0, 1.0);
        o.lerp(Vec3::splat(o.dot(v(0.3, 0.55, 0.15)) * 0.8 + 0.1), worn * 0.16 * (1.0 - salt) * n * f32::from(p.y > line))
    }

    /// Rust that has run down from a spot at (z, y) for `drop` metres: brown at the top, fading into the paint.
    pub fn streak(&self, k: &mut Kb, x: f32, z: f32, y: f32, wide: f32, drop: f32, base: &Mat, seed: u64, line: f32, worn: f32, strong: f32) {
        let rust = v(0.13, 0.045, 0.016);
        let rows = 4;
        let col = |a: usize, j: usize, p: Vec3| {
            let under = self.tone(p, base.col, seed + (x > 0.0) as u64, line, worn);
            let q = j as f32 / rows as f32;
            under.lerp(rust, if a == 1 { strong * (1.0 - q).powf(0.8) * if j == 0 { 0.8 } else { 1.0 } } else { 0.0 })
        };
        let mut g = vec![];
        for j in 0..=rows {
            let q = j as f32 / rows as f32;
            let yy = y - drop * q;
            for a in 0..3 {
                let zz = z + (a as f32 - 1.0) * wide * (0.45 + 0.55 * (q * 3.0).min(1.0)) * (1.0 - 0.45 * q);
                let (t, w) = self.find(zz, yy);
                let n = self.normal(t, w);
                let p = self.p(t, w) + n * 0.03;
                g.push((p, n, col(a, j, p * v(x, 1.0, 1.0))));
            }
        }
        let b = k.m.vertices.len() as u32;
        for (p, n, c) in &g {
            k.m.vert_ex(*p * v(x, 1.0, 1.0), *n * v(x, 1.0, 1.0), *c, 0.0, [p.z * 0.1 + 300.0, p.y * 0.1 + 60.0], base.id, 1.0, base.layer >> 8, base.layer);
        }
        for j in 0..rows as u32 {
            for a in 0..2u32 {
                let i = b + j * 3 + a;
                if x < 0.0 { k.m.quad(i, i + 3, i + 4, i + 1) } else { k.m.quad(i, i + 1, i + 4, i + 3) }
            }
        }
    }

    /// Words on side `x`: middle (z, height of the foot of the letters).
    #[allow(clippy::too_many_arguments)]
    pub fn words(&self, k: &mut Kb, x: f32, z: f32, y: f32, text: &str, face: Face, h: f32, wide: f32, m: &Mat) {
        if text.is_empty() { return; }
        letters(k, text, face, h, wide, m, &|p| {
            let (t, w) = self.find(z - p.x * x, y + p.y);
            let n = self.normal(t, w);
            ((self.p(t, w) + n * 0.035) * v(x, 1.0, 1.0), n * v(x, 1.0, 1.0))
        });
    }

    /// A band standing out from the side, following the deck: `ws` height share of its middle, `up` metres added.
    #[allow(clippy::too_many_arguments)]
    pub fn wale(&self, k: &mut Kb, t0: f32, t1: f32, w: f32, up: f32, high: f32, thick: f32, n: usize, m: &Mat) {
        for x in [1.0f32, -1.0] {
            let ring: Vec<[Vec3; 4]> = steps(t0, t1, n).iter().map(|t| {
                let p = self.p(*t, w) + Vec3::Y * up;
                let nn = self.normal(*t, w.min(0.98));
                let s = v(nn.x, 0.0, nn.z).normalize_or(Vec3::X);
                [p - s * 0.05 + Vec3::Y * high * 0.5, p + s * thick + Vec3::Y * high * 0.35, p + s * thick - Vec3::Y * high * 0.35, p - s * 0.05 - Vec3::Y * high * 0.5].map(|p| p * v(x, 1.0, 1.0))
            }).collect();
            let mut run = 0.0;
            for r in ring.windows(2) {
                let l = r[0][1].distance(r[1][1]);
                for j in 0..3 {
                    let q = [r[0][j], r[1][j], r[1][j + 1], r[0][j + 1]];
                    let nn = (q[1] - q[0]).cross(q[3] - q[0]).normalize_or(Vec3::Y);
                    let o = v(x, [1.0, 0.0, -1.0][j], 0.0);
                    k.quad_uv(q, [[run, j as f32 * high], [run + l, j as f32 * high], [run + l, (j + 1) as f32 * high], [run, (j + 1) as f32 * high]], if nn.dot(o) < 0.0 { -nn } else { nn }, m, [1.0; 4]);
                }
                run += l;
            }
            for (r, n) in [(ring[0], -Vec3::Z), (ring[ring.len() - 1], Vec3::Z)] {
                k.quad_uv(r, [[0.0, 0.0], [high, 0.0], [high, high], [0.0, high]], n, m, [1.0; 4]);
            }
        }
    }

    /// A rail round the edge of the deck between two stations.
    pub fn rails(&self, k: &mut Kb, t0: f32, t1: f32, step: f32, m: &Mat) {
        let n = (((t1 - t0) * self.len / 9.0).ceil() as usize).max(2);
        for x in [1.0f32, -1.0] {
            let l: Vec<Vec3> = steps(t0, t1, n).iter().map(|t| { let p = self.p(*t, 2.0); v((p.x - 0.12).max(0.0) * x, p.y, p.z) }).collect();
            guard(k, &l, step, m);
        }
    }

    /// Round ports in the side, in a row at height share `w`.
    pub fn ports(&self, k: &mut Kb, t0: f32, t1: f32, y: f32, pitch: f32, r: f32, seed: u64, rim: &Mat) {
        let n = ((t1 - t0) * self.len / pitch) as usize;
        for x in [1.0f32, -1.0] {
            for i in 0..n {
                let z = -self.half() + (t0 + (t1 - t0) * (i as f32 + 0.5) / n as f32) * self.len;
                let (t, w) = self.find(z, y);
                let nn = self.normal(t, w);
                let p = self.p(t, w);
                let along = (Vec3::Z - nn * nn.z).normalize();
                let up = along.cross(nn).normalize();
                let f = v(x, 1.0, 1.0);
                disc(k, (p + nn * 0.02) * f, along * f * r * 1.25, up * f * r * 1.25, nn * f, 8, 1.0, rim);
                disc(k, (p + nn * 0.035) * f, along * f * r, up * f * r, nn * f, 6, 1.0, &lit([0.95, 0.84, 0.6], noise(seed, i as u64 * 3 + x as i64 as u64) < 0.45));
            }
        }
    }

    /// Anchors in their pipes at the bow, with the rust that weeps from them.
    pub fn anchors(&self, k: &mut Kb, z: f32, y: f32, size: f32, base: &Mat, seed: u64, line: f32, worn: f32) {
        let iron = super::super::sitekit::paint([0.13, 0.12, 0.12]);
        for x in [1.0f32, -1.0] {
            let (t, w) = self.find(z, y);
            let n = self.normal(t, w);
            let p = self.p(t, w);
            let along = (Vec3::Z - n * n.z).normalize();
            let up = along.cross(n).normalize();
            let up = if up.y < 0.0 { -up } else { up };
            let f = v(x, 1.0, 1.0);
            self.streak(k, x, z, y - size * 0.9, size * 0.7, (y - line - size).clamp(size, size * 3.5), base, seed, line, worn, 0.75);
            disc(k, (p + n * 0.04) * f, along * f * size * 0.62, up * f * size * 0.62, n * f, 12, 0.8, &blend(*base, iron, 0.4));
            disc(k, (p + n * 0.06) * f, along * f * size * 0.42, up * f * size * 0.42, n * f, 10, 0.9, &gap());
            // shank, crown and the two flukes lying against the shell
            let q = |a: f32, b: f32, c: f32| (p + along * a * size + up * b * size + n * c * size) * f;
            pipe(k, &[q(0.0, 0.25, 0.05), q(0.0, -0.75, 0.2)], size * 0.09, 6, &iron);
            pipe(k, &[q(-0.42, -0.8, 0.18), q(0.42, -0.8, 0.18)], size * 0.13, 6, &iron);
            for s in [-1.0f32, 1.0] {
                spar(k, &[q(0.36 * s, -0.85, 0.2), q(0.44 * s, -0.4, 0.24), q(0.46 * s, 0.0, 0.16)], |t| size * (0.13 - 0.1 * t), 5, &iron);
            }
        }
    }

    /// Marks of the draught at bow, middle and stern, and the loading mark.
    pub fn marks(&self, k: &mut Kb, m: &Mat, big: f32) {
        for x in [1.0f32, -1.0] {
            for z in [-self.half() + self.len * 0.055, 0.0, self.half() - self.len * 0.045] {
                for i in 1..((self.deck * 0.62 / (big * 3.0)) as usize).clamp(2, 5) {
                    let t = (self.draught as usize + i).to_string();
                    self.words(k, x, z, i as f32 * big * 2.4, &t, Face::Sans, big, big * 3.0, m);
                }
            }
            let c = Vec2::new(self.len * 0.02, self.deck * 0.2);
            let put = |k: &mut Kb, l: &[(f32, f32)], closed: bool| {
                trace(k, &|z, y| self.at(z, y) * v(x, 1.0, 1.0), &|z, y| { let (t, w) = self.find(z, y); self.normal(t, w) * v(x, 1.0, 1.0) }, l, closed, big * 0.14, 0.03, m)
            };
            let ring: Vec<(f32, f32)> = (0..12).map(|i| { let a = i as f32 / 12.0 * std::f32::consts::TAU; (c.x + a.cos() * big * 0.8, c.y + a.sin() * big * 0.8) }).collect();
            put(k, &ring, true);
            put(k, &[(c.x - big * 1.2, c.y), (c.x + big * 1.2, c.y)], false);
        }
    }
}
