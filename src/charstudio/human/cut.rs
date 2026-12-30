//! Cutting cloth: a garment starts as a piece of the skin's own surface, cut out along seams and hems, lifted off
//! the body by its ease and, below the hips, carried on as a tube (skirts, coat tails, a shirt worn loose).
//! drape.rs then hangs it; tailor.rs says what is cut how.
//!
//! Everything about a pattern is measured on the neutral base body (decimetres, `Cloth::b`), so one pattern fits
//! everybody and one picture of its seams and pockets serves all who wear it. `Zone` names the pieces of a pattern,
//! `chart` lays each of them flat.

use super::body::Body;
use super::pack::pack;
use super::rig::{sstep, W};
use glam::Vec3;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

/// The base body's joints the patterns are measured from (left side; decimetres).
pub const SHOULDER: Vec3 = Vec3::new(1.68, 5.25, 0.15);
pub const ELBOW: Vec3 = Vec3::new(3.13, 3.49, 0.13);
pub const WRIST: Vec3 = Vec3::new(4.31, 2.45, 1.76);
const HIP: Vec3 = Vec3::new(1.1, 0.49, 0.15);
const KNEE: Vec3 = Vec3::new(1.58, -3.69, 0.25);
const ANKLE: Vec3 = Vec3::new(2.2, -7.45, 0.0);
/// Where the skin ends and a hanging tube begins on trunk garments (base height).
pub const HIPS_Y: f32 = 0.7;
/// Lengths along the arm (dm): the elbow, the wrist.
pub const T_ELBOW: f32 = 2.28;
pub const T_WRIST: f32 = 4.55;
/// Nominal girths the pieces are laid flat at (dm).
pub const TORSO_U: f32 = 10.4;
pub const ARM_U: f32 = 5.0;
pub const LEG_U: f32 = 6.6;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Zone {
    Torso,
    ArmL,
    ArmR,
    LegL,
    LegR,
}

/// One vertex of a cut piece: what it is bound to on the skin, its place on the neutral body, its place on this one.
#[derive(Clone, Copy, Debug)]
pub struct Cv {
    pub r: [u16; 3],
    pub w: [f32; 3],
    pub b: Vec3,
    pub p: Vec3,
    /// how far below the hip line it hangs free (dm; 0: on the body)
    pub hang: f32,
}

impl Cv {
    pub fn mix(&self, o: &Cv, t: f32) -> Cv {
        let mut k: [(u16, f32); 6] = [(0, 0.0); 6];
        let mut n = 0;
        for (r, w, f) in [(&self.r, &self.w, 1.0 - t), (&o.r, &o.w, t)] {
            for j in 0..3 {
                let x = w[j] * f;
                if x <= 1e-5 {
                    continue;
                }
                match k[..n].iter_mut().find(|q| q.0 == r[j]) {
                    Some(q) => q.1 += x,
                    None => {
                        k[n] = (r[j], x);
                        n += 1;
                    }
                }
            }
        }
        k[..n].sort_by(|a, b| b.1.total_cmp(&a.1));
        let s: f32 = k[..n.min(3)].iter().map(|x| x.1).sum::<f32>().max(1e-9);
        let g = |j: usize| if j < n { (k[j].0, k[j].1 / s) } else { (k[0].0, 0.0) };
        Cv { r: [g(0).0, g(1).0, g(2).0], w: [g(0).1, g(1).1, g(2).1], b: self.b.lerp(o.b, t), p: self.p.lerp(o.p, t), hang: self.hang + (o.hang - self.hang) * t }
    }
}

#[derive(Clone, Default)]
pub struct Cloth {
    pub v: Vec<Cv>,
    pub tris: Vec<[u32; 3]>,
}

/// How far a place on the base body lies past the seam where a sleeve is set in (dm; > 0 on the arm).
pub fn arm(b: Vec3) -> f32 {
    b.x.abs() - (1.72 + (4.2 - b.y).max(0.0) * 0.55)
}

/// Along the arm from the shoulder (dm), and round it: 0 on the outside, +-PI at the seam under the arm.
pub fn arm_at(b: Vec3) -> (f32, f32) {
    let q = Vec3::new(b.x.abs(), b.y, b.z);
    let (a1, a2) = ((ELBOW - SHOULDER).normalize(), (WRIST - ELBOW).normalize());
    let up = (Vec3::X * 0.8 + Vec3::Y * 0.6).reject_from_normalized(a1).normalize();
    let half = (a1 + a2).normalize();
    let (t, c, a, r) = if (q - ELBOW).dot(half) < 0.0 {
        let t = (q - SHOULDER).dot(a1);
        (t, SHOULDER + a1 * t, a1, up)
    } else {
        let t = (q - ELBOW).dot(a2);
        (T_ELBOW + t, ELBOW + a2 * t, a2, glam::Quat::from_rotation_arc(a1, a2) * up)
    };
    let d = q - c;
    // (front of the arm at positive angles)
    (t, d.dot(r.cross(a)).atan2(d.dot(r)))
}

fn leg_axis(y: f32) -> Vec3 {
    if y > HIP.y {
        Vec3::new(0.95, y, HIP.z + 0.05)
    } else if y > KNEE.y {
        HIP.lerp(KNEE, (HIP.y - y) / (HIP.y - KNEE.y))
    } else {
        KNEE.lerp(ANKLE, ((KNEE.y - y) / (KNEE.y - ANKLE.y)).min(1.2))
    }
}

/// Round the leg: 0 on the outside, a quarter turn at the crease in front, +-PI at the inner seam.
pub fn leg_turn(b: Vec3) -> f32 {
    let c = leg_axis(b.y);
    (b.z - c.z).atan2(b.x.abs() - c.x)
}

/// Round the trunk: 0 in front, PI/2 at the left side.
pub fn turn(b: Vec3) -> f32 {
    b.x.atan2(b.z - 0.35)
}

/// The share of the girth from the middle of the front to a place on the neutral trunk (-0.5..0.5).
pub fn girth(b: Vec3) -> f32 {
    static T: OnceLock<Vec<[f32; BINS + 1]>> = OnceLock::new();
    const Y0: f32 = -0.2;
    const DY: f32 = 0.2;
    let t = T.get_or_init(|| {
        let p = pack();
        let s = Sections::new(&p.base, 0.35, Y0, 6.0, DY);
        s.hull
            .iter()
            .map(|r| {
                let at = |i: usize| {
                    let (a, r) = (i as f32 / BINS as f32 * TAU - PI, r[i % BINS]);
                    glam::Vec2::new(a.sin() * r, a.cos() * r)
                };
                let mut sum = [0.0f32; BINS + 1];
                for i in 0..BINS {
                    sum[i + 1] = sum[i] + (at(i + 1) - at(i)).length();
                }
                let all = sum[BINS];
                sum.map(|x| x / all - 0.5)
            })
            .collect()
    });
    let a = (turn(b) + PI) / TAU * BINS as f32;
    let y = ((b.y - Y0) / DY).clamp(0.0, t.len() as f32 - 1.001);
    let (i, j) = ((a as usize).min(BINS - 1), y as usize);
    let g = |j: usize| t[j][i] + (t[j][i + 1] - t[j][i]) * (a - i as f32);
    g(j) + (g(j + 1) - g(j)) * (y - j as f32)
}

/// Where a place lies on its flat pattern piece (dm). `side`: which side of the piece's own seam the triangle is on.
pub fn chart(z: Zone, v: &Cv, side: f32) -> [f32; 2] {
    let wrap = |a: f32| if a.abs() > 0.75 * PI && a * side < 0.0 { a + side.signum() * TAU } else { a };
    match z {
        Zone::Torso => {
            let g = girth(v.b);
            let g = if g.abs() > 0.375 && g * side < 0.0 { g + side.signum() } else { g };
            [g * TORSO_U, v.b.y]
        }
        Zone::ArmL | Zone::ArmR => {
            let (t, a) = arm_at(v.b);
            [wrap(a) / TAU * ARM_U, -t]
        }
        Zone::LegL | Zone::LegR => [wrap(leg_turn(v.b)) / TAU * LEG_U, v.b.y],
    }
}
/// The sign that tells the two sides of a piece's own seam apart.
pub fn chart_side(z: Zone, b: Vec3) -> f32 {
    match z {
        Zone::Torso => b.x,
        Zone::ArmL | Zone::ArmR => arm_at(b).1,
        Zone::LegL | Zone::LegR => leg_turn(b),
    }
}

/// Directions round a level cut of the body.
pub const BINS: usize = 96;

/// Level cuts through the trunk and legs: how far out the body reaches in each direction from a vertical axis.
pub struct Sections {
    /// the reach itself, and that of a string pulled tight round the cut (metres or dm, as the vertices)
    pub raw: Vec<[f32; BINS]>,
    pub hull: Vec<[f32; BINS]>,
}

impl Sections {
    /// Cuts of the skin at `v` (arms and head left out) every `dy` from `y0` to `y1`.
    pub fn new(v: &[Vec3], zc: f32, y0: f32, y1: f32, dy: f32) -> Sections {
        let p = pack();
        let n = ((y1 - y0) / dy).ceil() as usize + 1;
        let mut pts: Vec<Vec<glam::Vec2>> = vec![vec![]; n];
        for t in &p.skin_tri {
            let b = (p.base[t[0] as usize] + p.base[t[1] as usize] + p.base[t[2] as usize]) / 3.0;
            if arm(b) > 0.0 || b.y > 6.3 || b.y < -7.0 {
                continue;
            }
            let q = t.map(|i| v[i as usize]);
            let (lo, hi) = (q[0].y.min(q[1].y).min(q[2].y), q[0].y.max(q[1].y).max(q[2].y));
            for k in ((lo - y0) / dy).ceil().max(0.0) as usize..n {
                let y = y0 + k as f32 * dy;
                if y > hi {
                    break;
                }
                for e in 0..3 {
                    let (a, c) = (q[e], q[(e + 1) % 3]);
                    if (a.y - y) * (c.y - y) <= 0.0 && (a.y - c.y).abs() > 1e-9 {
                        let s = a.lerp(c, (y - a.y) / (c.y - a.y));
                        pts[k].push(glam::Vec2::new(s.x, s.z - zc));
                    }
                }
            }
        }
        let (mut raw, mut hull) = (vec![], vec![]);
        for q in &pts {
            let mut r = [0.0f32; BINS];
            for s in q {
                let i = ((s.x.atan2(s.y) + PI) / TAU * BINS as f32) as usize % BINS;
                r[i] = r[i].max(s.length());
            }
            hull.push(tight(q));
            // (directions no edge fell in take the string's reach)
            let h = hull[hull.len() - 1];
            for i in 0..BINS {
                if r[i] == 0.0 {
                    r[i] = h[i];
                }
            }
            raw.push(r);
        }
        Sections { raw, hull }
    }

    /// Reach at height `y` in direction `a` (as `turn`), read between the cuts.
    pub fn at(t: &[[f32; BINS]], y0: f32, dy: f32, y: f32, a: f32) -> f32 {
        let y = ((y - y0) / dy).clamp(0.0, t.len() as f32 - 1.001);
        let a = ((a + PI) / TAU).rem_euclid(1.0) * BINS as f32 - 0.5;
        let (j, i) = (y as usize, a.floor());
        let (fy, fa) = (y - j as f32, a - i);
        let i = i.rem_euclid(BINS as f32) as usize % BINS;
        let g = |j: usize| t[j][i] + (t[j][(i + 1) % BINS] - t[j][i]) * fa;
        g(j) + (g(j + 1) - g(j)) * fy
    }
}

/// The reach, in each direction, of a string pulled tight round points.
fn tight(q: &[glam::Vec2]) -> [f32; BINS] {
    let mut p = q.to_vec();
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup();
    let mut out = [0.0; BINS];
    if p.len() < 3 {
        return out;
    }
    let mut h: Vec<glam::Vec2> = vec![];
    for pass in 0..2 {
        let start = h.len();
        let it: Box<dyn Iterator<Item = &glam::Vec2>> = if pass == 0 { Box::new(p.iter()) } else { Box::new(p.iter().rev()) };
        for &c in it {
            while h.len() >= start + 2 && (h[h.len() - 1] - h[h.len() - 2]).perp_dot(c - h[h.len() - 1]) <= 0.0 {
                h.pop();
            }
            h.push(c);
        }
        h.pop();
    }
    for (i, r) in out.iter_mut().enumerate() {
        let a = (i as f32 + 0.5) / BINS as f32 * TAU - PI;
        let d = glam::Vec2::new(a.sin(), a.cos());
        for k in 0..h.len() {
            let (a, b) = (h[k], h[(k + 1) % h.len()]);
            let e = b - a;
            let den = d.perp_dot(e);
            if den.abs() < 1e-9 {
                continue;
            }
            let (t, s) = (a.perp_dot(e) / den, a.perp_dot(d) / den);
            if t > 0.0 && (-1e-4..=1.0001).contains(&s) {
                *r = r.max(t);
            }
        }
    }
    out
}

impl Cloth {
    /// The skin where `keep` is above zero with a little to spare, as a mesh of its own.
    pub fn from_skin(b: &Body, keep: impl Fn(Vec3) -> f32) -> Cloth {
        let p = pack();
        let mut c = Cloth::default();
        let mut new: HashMap<u32, u32> = HashMap::new();
        let mut done = std::collections::HashSet::new();
        for t in &p.skin_tri {
            if !t.iter().any(|&i| keep(p.base[i as usize]) > 0.0) {
                continue;
            }
            // (the lips and lids hold doubled triangles; cloth takes each once)
            let mut key = *t;
            key.sort_unstable();
            if !done.insert(key) {
                continue;
            }
            c.tris.push(t.map(|i| {
                *new.entry(i).or_insert_with(|| {
                    c.v.push(Cv { r: [i as u16; 3], w: [1.0, 0.0, 0.0], b: p.base[i as usize], p: b.v[i as usize], hang: 0.0 });
                    c.v.len() as u32 - 1
                })
            }));
        }
        c
    }

    fn split(&mut self, at: impl Fn(&Cloth, u32, u32) -> Option<f32>) -> bool {
        let mut mids: HashMap<(u32, u32), Option<u32>> = HashMap::new();
        let old = std::mem::take(&mut self.tris);
        let mut any = false;
        let mut out = Vec::with_capacity(old.len() * 2);
        for t in &old {
            let mut m = [None; 3];
            for k in 0..3 {
                let (a, b) = (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]));
                m[k] = match mids.get(&(a, b)) {
                    Some(x) => *x,
                    None => {
                        let x = at(self, a, b).map(|s| {
                            let v = self.v[a as usize].mix(&self.v[b as usize], s);
                            self.v.push(v);
                            self.v.len() as u32 - 1
                        });
                        mids.insert((a, b), x);
                        x
                    }
                };
            }
            let n = m.iter().flatten().count();
            any |= n > 0;
            match n {
                0 => out.push(*t),
                1 => {
                    let k = m.iter().position(|x| x.is_some()).unwrap_or(0);
                    let x = m[k].unwrap_or(0);
                    let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                    out.extend([[a, x, c], [x, b, c]]);
                }
                2 => {
                    // k: the edge left whole
                    let k = m.iter().position(|x| x.is_none()).unwrap_or(0);
                    let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                    let (x, y) = (m[(k + 1) % 3].unwrap_or(0), m[(k + 2) % 3].unwrap_or(0));
                    out.push([x, c, y]);
                    let d = |i: u32, j: u32| (self.v[i as usize].p - self.v[j as usize].p).length_squared();
                    if d(a, x) < d(b, y) {
                        out.extend([[a, b, x], [a, x, y]]);
                    } else {
                        out.extend([[a, b, y], [b, x, y]]);
                    }
                }
                _ => {
                    let [x, y, z] = m.map(|q| q.unwrap_or(0));
                    out.extend([[t[0], x, z], [x, t[1], y], [z, y, t[2]], [x, y, z]]);
                }
            }
        }
        self.tris = out;
        any
    }

    /// Split every edge longer than `len` metres.
    pub fn refine(&mut self, len: f32) {
        for _ in 0..5 {
            let l2 = len * len;
            if !self.split(|c, a, b| ((c.v[a as usize].p - c.v[b as usize].p).length_squared() > l2).then_some(0.5)) {
                break;
            }
        }
    }

    /// Lay edges along the line where `f` is zero (a seam or a hem), and give back `f` at each vertex.
    pub fn score(&mut self, f: impl Fn(&Cv) -> f32) -> Vec<f32> {
        let mut s: Vec<f32> = self.v.iter().map(&f).collect();
        // a vertex close to the line moves onto it, so no slivers are left beside it
        let mut to: HashMap<u32, (f32, Cv)> = HashMap::new();
        for t in &self.tris {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let (x, y) = (s[a as usize], s[b as usize]);
                if x * y >= 0.0 {
                    continue;
                }
                let u = x / (x - y);
                for (i, j, u) in [(a, b, u), (b, a, 1.0 - u)] {
                    if u < 0.22 && to.get(&i).is_none_or(|q| u < q.0) {
                        to.insert(i, (u, self.v[i as usize].mix(&self.v[j as usize], u)));
                    }
                }
            }
        }
        for (i, (_, v)) in to {
            self.v[i as usize] = v;
            s[i as usize] = 0.0;
        }
        self.split(|_, a, b| {
            let (x, y) = (s[a as usize], s[b as usize]);
            (x * y < 0.0).then(|| x / (x - y))
        });
        s.resize(self.v.len(), 0.0);
        s
    }

    /// Cut away what lies where `f` is below zero.
    pub fn trim(&mut self, f: impl Fn(&Cv) -> f32) {
        let s = self.score(f);
        self.tris.retain(|t| t.iter().map(|&i| s[i as usize]).sum::<f32>() > 0.0);
        self.compact();
    }

    pub fn compact(&mut self) {
        let mut new = vec![u32::MAX; self.v.len()];
        let mut keep = vec![];
        for i in self.tris.iter_mut().flatten() {
            let n = &mut new[*i as usize];
            if *n == u32::MAX {
                *n = keep.len() as u32;
                keep.push(self.v[*i as usize]);
            }
            *i = *n;
        }
        self.v = keep;
    }

    /// Part the cloth along the edges both of whose ends `on` picks (a front opening): its two sides become separate.
    pub fn part(&mut self, on: impl Fn(&Cv) -> bool) {
        let mark: Vec<bool> = self.v.iter().map(on).collect();
        let mut twin: HashMap<u32, u32> = HashMap::new();
        for k in 0..self.tris.len() {
            let t = self.tris[k];
            let mid = t.iter().map(|&i| self.v[i as usize].b.x).sum::<f32>();
            if mid < 0.0 {
                for j in 0..3 {
                    if mark[t[j] as usize] {
                        let i = t[j];
                        let n = *twin.entry(i).or_insert_with(|| {
                            let v = self.v[i as usize];
                            self.v.push(v);
                            self.v.len() as u32 - 1
                        });
                        self.tris[k][j] = n;
                    }
                }
            }
        }
    }

    pub fn zone(&self, t: &[u32; 3]) -> Zone {
        let c = (self.v[t[0] as usize].b + self.v[t[1] as usize].b + self.v[t[2] as usize].b) / 3.0;
        if t.iter().any(|&i| self.v[i as usize].hang > 1e-4) {
            Zone::Torso
        } else if arm(c) > 0.0 {
            if c.x > 0.0 { Zone::ArmL } else { Zone::ArmR }
        } else {
            Zone::Torso
        }
    }

    /// The edges only one triangle has, joined into loops (in the triangles' winding).
    pub fn loops(&self) -> Vec<Vec<u32>> {
        loops(&self.tris)
    }

    /// Carry the cloth on downwards from the edge at height `from` (base dm): rows `len` metres apart down to `to`,
    /// each vertex placed by `place(v, y)` (base height in, a place on this body out).
    pub fn hang(&mut self, from: f32, to: impl Fn(&Cv) -> f32, rows: usize, place: impl Fn(&Cv, f32) -> Vec3) {
        for l in self.loops() {
            // (runs of edge at that height: a whole loop, or an open one between the sides of a front opening)
            let on = |i: u32| (self.v[i as usize].b.y - from).abs() < 0.02;
            let n = l.len();
            let edges: Vec<(u32, u32)> = (0..n).map(|k| (l[k], l[(k + 1) % n])).filter(|e| on(e.0) && on(e.1)).collect();
            if edges.len() < 3 {
                continue;
            }
            let mut below: HashMap<u32, Vec<u32>> = HashMap::new();
            for &(a, b) in &edges {
                for i in [a, b] {
                    if below.contains_key(&i) {
                        continue;
                    }
                    let v = self.v[i as usize];
                    let end = to(&v);
                    let col = (1..=rows)
                        .map(|k| {
                            let y = from + (end - from) * k as f32 / rows as f32;
                            let mut q = v;
                            q.b.y = y;
                            q.p = place(&v, y);
                            q.hang = from - y;
                            self.v.push(q);
                            self.v.len() as u32 - 1
                        })
                        .collect();
                    below.insert(i, col);
                }
            }
            for &(a, b) in &edges {
                let (ca, cb) = (&below[&a], &below[&b]);
                let (mut x, mut y) = (a, b);
                for k in 0..rows {
                    let (p, q) = (ca[k], cb[k]);
                    if k % 2 == 0 {
                        self.tris.extend([[y, x, p], [y, p, q]]);
                    } else {
                        self.tris.extend([[y, x, q], [x, p, q]]);
                    }
                    (x, y) = (p, q);
                }
            }
        }
    }

    pub fn normals(&self) -> Vec<Vec3> {
        let mut n = vec![Vec3::ZERO; self.v.len()];
        for t in &self.tris {
            let q = t.map(|i| self.v[i as usize].p);
            let f = (q[1] - q[0]).cross(q[2] - q[0]);
            for &k in t {
                n[k as usize] += f;
            }
        }
        n.into_iter().map(|v| v.normalize_or(Vec3::Y)).collect()
    }

    /// Each vertex's neighbours.
    pub fn near(&self) -> Vec<Vec<u32>> {
        let mut near: Vec<Vec<u32>> = vec![vec![]; self.v.len()];
        for t in &self.tris {
            for k in 0..3 {
                for o in [t[(k + 1) % 3], t[(k + 2) % 3]] {
                    if !near[t[k] as usize].contains(&o) {
                        near[t[k] as usize].push(o);
                    }
                }
            }
        }
        near
    }
}

pub fn loops(tris: &[[u32; 3]]) -> Vec<Vec<u32>> {
    let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
    for t in tris {
        for k in 0..3 {
            *edges.entry((t[k], t[(k + 1) % 3])).or_default() += 1;
        }
    }
    let mut next: std::collections::BTreeMap<u32, Vec<u32>> = std::collections::BTreeMap::new();
    let mut e: Vec<(u32, u32)> = edges.keys().copied().filter(|&(a, b)| !edges.contains_key(&(b, a))).collect();
    e.sort_unstable();
    for (a, b) in e {
        next.entry(a).or_default().push(b);
    }
    let mut out = vec![];
    while let Some((&s, _)) = next.iter().find(|x| !x.1.is_empty()) {
        let mut l = vec![s];
        let mut at = s;
        while let Some(n) = next.get_mut(&at).and_then(|v| v.pop()) {
            if n == s {
                break;
            }
            l.push(n);
            at = n;
        }
        if l.len() > 2 {
            out.push(l);
        }
    }
    out
}

/// The skin weights of a cut vertex: the skin's under it; what hangs free follows the hips and, softly, the thigh
/// on its side, so no hem tears between two legs. `share`: how much of the thighs' swing it takes at the most.
pub fn weights(v: &Cv, ws: &[W], b: &Body, share: f32) -> W {
    let mut w = W::default();
    for j in 0..3 {
        if v.w[j] > 1e-3 {
            w.mix(&ws[v.r[j] as usize], v.w[j]);
        }
    }
    if v.hang > 0.0 {
        // (it takes to the thighs soon below the hips: on somebody who sits it lies over them. Below the knee it takes
        // some of the shin's turn, so a long skirt hangs from the knees of a sitter)
        let k = sstep(0.0, 1.5, v.hang) * share;
        // (a vertex follows four bones: with the hips as a fifth beside both thighs and both shins, one or the other was
        // left out from one place to the next, a ragged step across the skirt at the knee)
        let k = k + (1.0 - k) * sstep(-1.9, -3.2, v.b.y);
        let shin = 0.6 * sstep(-3.3, -4.6, v.b.y);
        // (towards the feet it passes from one leg to the other over the whole width: a hem is one ring of cloth, and
        // half of it on each leg tore open at every step)
        let half = 0.5 + 1.7 * sstep(-1.5, -5.0, v.b.y);
        let left = sstep(-half, half, v.b.x);
        let mut h = W::default();
        h.add(b.bone("pelvis"), 1.0 - k);
        for (side, x) in [("l", left), ("r", 1.0 - left)] {
            h.add(b.bone(&format!("thigh_{side}")), k * x * (1.0 - shin));
            if shin > 0.0 {
                h.add(b.bone(&format!("calf_{side}")), k * x * shin);
            }
        }
        let t = sstep(0.0, 0.8, v.hang);
        let mut m = w.scaled(1.0 - t);
        m.mix(&h, t);
        w = m;
    }
    w.limited()
}

/// The place on the pattern (torso chart) of a point `x` dm beside the middle of the front at height `y`: true widths,
/// where the chart counts turns round the body. (Below the belly cloth hangs straight down in front of the skin, which
/// goes back between the thighs: measured there, a strip of three centimetres was one of eighteen.)
pub fn front(x: f32, y: f32) -> [f32; 2] {
    static SKIN: std::sync::OnceLock<Vec<Vec3>> = std::sync::OnceLock::new();
    let skin = SKIN.get_or_init(|| {
        let p = pack();
        (0..p.base.len()).filter(|&i| !p.ring[i].is_empty()).map(|i| p.base[i]).filter(|q| q.z > 0.3 && q.y > -0.5 && q.y < 6.0 && arm(*q) < 0.0).collect()
    });
    let (mut z, mut w) = (0.0, 1e-9);
    for q in skin {
        let d = (q.x - x).powi(2) + (q.y - y.max(1.5)).powi(2);
        if d < 0.16 {
            let k = (1.0 - d / 0.16).powi(2) / (d + 0.002);
            z += q.z * k;
            w += k;
        }
    }
    let b = Vec3::new(x, y, if w > 1e-6 { z / w } else { 1.2 });
    chart(Zone::Torso, &Cv { r: [0; 3], w: [1.0, 0.0, 0.0], b, p: Vec3::ZERO, hang: 0.0 }, 1.0)
}
