//! Head hair, grown as many narrow ribbons of strands (strands.rs draws them; bristles.rs grows beards, brows and
//! lashes from the same).
//!
//! Hairs start from points spread evenly over the scalp, inside a hairline that knows the temples, the nape and how
//! far it has receded. Each ribbon is combed step by step along the style's flow (from a parting, round a crown whorl,
//! towards a tie), falls with its own weight, and is kept outside the skull, the ears, the neck, what is worn on the
//! shoulders and inside a hat. Ribbons of one lock draw together towards their tips. They lie in layers: a cap on the
//! scalp so that no skin shines through, full locks, thinner ones, and a few stray hairs that catch the light.
//!
//! Places on the head are given on MakeHuman's neutral mesh (decimetres, crown at y 8.49, eyes at y 7.28), so that a
//! style sits the same on every skull.
//!
//! A ribbon's uv says more than where in the atlas it lies: whole numbers added to it (the picture repeats) hold how
//! light the ribbon is and how much of it has gone grey (`tag`; pbr.wgsl reads them back).

use super::pack::pack;
use super::profile::{Resolved, Rng};
use super::rig::{sstep, W};
use super::strands::{self, Tile};
use super::wear::{Wardrobe, bound_weight};
use super::{Mat, Piece};
use glam::Vec3;

/// The colour hair turns to.
pub const GREY: [f32; 3] = [0.575, 0.55, 0.505];
const DS: f32 = 0.008;

// ------------------------------------------------------------------ what hair must stay out of

#[derive(Clone, Copy)]
struct Point {
    p: Vec3,
    n: Vec3,
    /// place on the neutral mesh
    q: Vec3,
    /// base vertex it moves with
    v: u16,
    /// how far off the skin something worn reaches here (a hat)
    hat: f32,
}

/// The surface near a place: how far off it is, which way out, and what lies there.
#[derive(Clone, Copy)]
struct Hit {
    d: f32,
    n: Vec3,
    q: Vec3,
    v: u16,
    hat: f32,
}

/// Head, neck, shoulders and what is worn there as points with normals, in a grid.
struct Around {
    lo: Vec3,
    dim: [usize; 3],
    start: Vec<u32>,
    pts: Vec<Point>,
    ears: [(Vec3, Vec3); 2],
}

const CELL: f32 = 0.016;

pub(super) fn is_ear(q: Vec3) -> bool {
    q.x.abs() > 0.755 && q.y > 6.72 && q.y < 7.62 && q.z > 0.05 && q.z < 0.98
}

impl Around {
    fn new(ward: &Wardrobe, worn: &[Piece], hat: bool, over: bool) -> Around {
        let p = pack();
        let b = ward.body;
        let mut raw: Vec<Point> = vec![];
        let mut fill = |c: [Point; 3]| {
            let far = (0..3).map(|k| (c[k].p - c[(k + 1) % 3].p).length()).fold(0.0, f32::max);
            let n = ((far / 0.007).ceil() as usize).clamp(1, 6);
            for i in 0..=n {
                for j in 0..=n - i {
                    let w = [i as f32 / n as f32, j as f32 / n as f32, (n - i - j) as f32 / n as f32];
                    let m = |f: &dyn Fn(&Point) -> Vec3| (0..3).map(|k| f(&c[k]) * w[k]).sum::<Vec3>();
                    let at = m(&|x| x.p);
                    let nn = m(&|x| x.n).normalize_or(Vec3::Y);
                    // (lifted onto the curve the normals describe: the scalp's triangles are two centimetres wide)
                    let up = (0..3).map(|k| (at - c[k].n * (at - c[k].p).dot(c[k].n)) * w[k]).sum::<Vec3>();
                    let near = (0..3).max_by(|a, b| w[*a].total_cmp(&w[*b])).unwrap_or(0);
                    raw.push(Point { p: at.lerp(up, 0.7), n: nn, q: m(&|x| x.q), v: c[near].v, hat: (0..3).map(|k| c[k].hat * w[k]).sum() });
                }
            }
        };
        let floor = b.at("spine_03").y - 0.12 * b.marks.height;
        for t in &p.skin_tri {
            let q = t.map(|i| p.base[i as usize]);
            // (the head and what is below it to the chest; not the inside of the mouth, the eye sockets, the ears)
            if t.iter().any(|&i| b.v[i as usize].y < floor) || q.iter().any(|q| is_ear(*q)) || q.iter().any(|q| q.x.abs() > 2.6) {
                continue;
            }
            let inner = q.iter().all(|q| q.x.abs() < 0.5 && q.y > 6.2 && q.y < 7.6 && q.z < 1.2 - 0.7 * q.x.abs() && q.z > 0.0);
            if !inner {
                fill(t.map(|i| {
                    let i = i as usize;
                    Point { p: b.v[i], n: ward.nrm[i], q: p.base[i], v: i as u16, hat: if hat && p.base[i].y > 6.9 { ward.out[i] } else { 0.0 } }
                }));
            }
        }
        for w in worn.iter().filter(|x| !x.name.starts_with("hat")) {
            for t in &w.tris {
                if t.iter().any(|&i| w.pos[i as usize].y < floor) {
                    continue;
                }
                fill(t.map(|i| {
                    let i = i as usize;
                    Point { p: w.pos[i], n: w.nrm[i], q: p.base[w.refs[i][0] as usize], v: w.refs[i][0], hat: 0.0 }
                }));
            }
        }
        let (lo, hi) = raw.iter().fold((Vec3::MAX, Vec3::MIN), |a, x| (a.0.min(x.p), a.1.max(x.p)));
        let lo = lo - CELL;
        let dim = ((hi - lo) / CELL).to_array().map(|x| x as usize + 2);
        let cell = |x: Vec3| {
            let c = ((x - lo) / CELL).to_array().map(|x| x as usize);
            (c[2] * dim[1] + c[1]) * dim[0] + c[0]
        };
        let mut count = vec![0u32; dim[0] * dim[1] * dim[2] + 1];
        for x in &raw {
            count[cell(x.p) + 1] += 1;
        }
        for i in 1..count.len() {
            count[i] += count[i - 1];
        }
        let (mut at, mut pts) = (count.clone(), raw.clone());
        for x in &raw {
            let c = cell(x.p);
            pts[at[c] as usize] = *x;
            at[c] += 1;
        }
        let ears = [1.0, -1.0].map(|s: f32| {
            let of = || (0..p.base.len()).filter(|&i| !p.ring[i].is_empty() && is_ear(p.base[i]) && p.base[i].x * s > 0.0);
            let (lo, hi) = of().fold((Vec3::MAX, Vec3::MIN), |a, i| (a.0.min(b.v[i]), a.1.max(b.v[i])));
            // (hair presses them to the head)
            let (inward, wide) = if over { (0.10, 0.42) } else { (0.20, 0.24) };
            ((lo + hi) * 0.5 - Vec3::X * (s * inward * (hi.x - lo.x)), (hi - lo) * Vec3::new(wide, 0.5, 0.5))
        });
        Around { lo, dim, start: count, pts, ears }
    }

    fn at(&self, x: Vec3) -> Option<Hit> {
        let c = ((x - self.lo) / CELL).to_array();
        let mut sum = (0.0f32, 0.0f32, Vec3::ZERO, Vec3::ZERO, 0.0f32);
        let mut best = (f32::MAX, 0u16);
        let r = |k: usize| ((c[k].floor() - 1.0).max(0.0) as usize, (c[k].floor() + 2.0).clamp(0.0, self.dim[k] as f32) as usize);
        let ((x0, x1), (y0, y1), (z0, z1)) = (r(0), r(1), r(2));
        for z in z0..z1 {
            for y in y0..y1 {
                let row = (z * self.dim[1] + y) * self.dim[0];
                if x0 >= x1 {
                    continue;
                }
                for p in &self.pts[self.start[row + x0] as usize..self.start[row + x1] as usize] {
                    let d2 = (x - p.p).length_squared();
                    let w = (-d2 / (2.0 * 0.008 * 0.008)).exp();
                    sum.0 += w;
                    sum.1 += w * (x - p.p).dot(p.n);
                    sum.2 += p.n * w;
                    sum.3 += p.q * w;
                    sum.4 += p.hat * w;
                    if d2 < best.0 {
                        best = (d2, p.v);
                    }
                }
            }
        }
        if sum.0 < 1e-5 {
            return None;
        }
        let k = 1.0 / sum.0;
        Some(Hit { d: sum.1 * k, n: sum.2.normalize_or(Vec3::Y), q: sum.3 * k, v: best.1, hat: sum.4 * k })
    }

    /// Out of the ears (flattened balls stand for them).
    fn off_ears(&self, x: Vec3, gap: f32) -> Vec3 {
        for (c, r) in &self.ears {
            let r = *r + gap;
            let d = (x - *c) / r;
            let l = d.length();
            if l < 1.0 {
                // (mostly sideways: hair goes over an ear, not round it)
                let side = Vec3::new(c.x.signum(), 0.0, 0.0);
                let out = (d / l.max(1e-3)).lerp(side, 0.7);
                let push = (1.0 - l) * r.x;
                return x + out.normalize_or(side) * push;
            }
        }
        x
    }
}

// ------------------------------------------------------------------ where hair grows

/// How much hair grows at a place of the neutral head, 0..1. `back`: how far the hairline has receded (0..1);
/// `line`: this person's own hairline.
fn scalp(q: Vec3, back: f32, line: [f32; 3]) -> f32 {
    // (its steep part, beside the temple, wanders too: by the height alone it was cut along a ruler there)
    // (a man's: a woman's runs down in one soft bow, and the hair combed over it hides it)
    let man = if back >= 0.0 { 1.0 } else { 0.0 };
    let x = q.x.abs() + man * (0.030 * (q.y * 11.0 + line[1] * 8.0).sin() + 0.020 * (q.y * 27.0 + line[2] * 17.0).sin() + 0.010 * (q.y * 63.0 + line[0] * 11.0).sin()) * sstep(0.30, 0.50, q.x.abs()) * sstep(0.35, 0.62, q.z);
    let b = back.max(0.0);
    // --- over the forehead and up into the temples
    let peak = 0.05 * line[0] * (1.0 - b) * (1.0 - sstep(0.0, 0.16, x));
    // (it wanders by some millimetres, slowly and quickly: one even bow is a wig's)
    let ragged = 0.026 * (q.x * 9.0 + line[2] * 13.0).sin() + 0.018 * (q.x * 23.0 + line[1] * 9.0).sin() + 0.011 * (q.x * 61.0 + line[2] * 20.0).sin();
    // (a man's turns down at the temple, slowly at first: along one curve that began at the corner of the forehead it was as
    // square as a barber cuts it. A woman's runs down in one bow)
    let down = |x: f32| if back < 0.0 { sstep(0.27, 0.80, x) } else { ((x - 0.22 - 0.13 * b) / (0.58 - 0.17 * b)).clamp(0.0, 1.0).powf(1.6) };
    let edge = |x: f32| 0.045 * sstep(0.12, 0.42, x) - 0.66 * down(x);
    let bay = |x: f32| 0.42 * sstep(0.10, 0.36, x) * (1.0 - sstep(0.50, 0.72, x));
    // (as much brow over the eyes as nose below them; the first hairs are thin, so one sees it begin a finger higher.
    // A hairline that goes back started where a young one is)
    let young = 0.04 * (1.0 - b) + 0.07 * sstep(0.0, -0.12, back);
    let front = 7.82 + 0.05 * b - young - peak + ragged + 0.05 * line[1] + edge(x);
    // (`back` below nothing: a round, low hairline without bays at the temples, as women and children have it. It
    // recedes from the front, and thins out before it goes, over centimetres: a receding hairline is no line. Half of
    // that lies before where it would have ended. The sides stay)
    let soft = 0.28 + 0.50 * b * (1.0 - 0.55 * sstep(0.50, 0.70, x));
    let past = q.y - front - back * (0.10 + bay(x)) + 0.30 * b;
    // (measured backwards on the crown, where up is no longer away from the hairline. Its corners go back further than
    // the middle, but not so far that the middle is left as a tuft by itself)
    let along = (1.30 - 0.75 * b - 0.06 * line[1] - q.z) * 0.9 - 0.5 * sstep(0.22, 0.60, x) * b;
    let past = past + (along - past).max(0.0) * sstep(7.70, 7.95, q.y);
    // (upwards or backwards is two or three times the way across a hairline that runs steeply, as beside the temples and
    // in their bays: what is soft over the forehead would be a hard edge there)
    let steep = {
        let step = |f: &dyn Fn(f32) -> f32| (f(x + 0.02) - f(x - 0.02)).abs() / 0.04;
        let k = step(&|x| edge(x) + b * bay(x)).max(0.5 * b * step(&|x| sstep(0.22, 0.60, x)));
        (1.0 + k * k).sqrt().min(3.0) - 1.0
    };
    let front = sstep(-0.052 * steep, soft + 0.098 * steep, past);
    // --- down before the ear: to its middle on a man, short on women and children
    let low = if back >= 0.0 { 7.06 } else { 7.20 } + 0.05 * line[1];
    let burn = sstep(low - 0.02, low + 0.16, q.y) * sstep(0.86, 0.73, q.z - 0.14 * sstep(7.12, 7.42, q.y)) * sstep(0.58, 0.64, q.z + 0.3 * sstep(7.30, 7.50, q.y)) * sstep(0.60, 0.66, x);
    // --- round over the ear, close behind it and across the nape, where it tapers
    let wob = 0.012 * (q.x * 31.0).sin();
    let nape = 6.66 + 0.10 * (1.0 - sstep(0.0, 0.30, x)) * (0.4 + line[2]) + wob;
    let ear = 0.10 + 0.17 * sstep(6.85, 7.40, q.y) + wob + 0.005 * (q.y * 37.0 + line[0] * 9.0).sin();
    let behind = sstep(ear + 0.09, ear - 0.10, q.z) * sstep(nape, nape + 0.36, q.y);
    // (down to where the ear begins: a centimetre higher, bare skin shone between ear and hair, as a bright speck)
    let over = sstep(7.29, 7.45, q.y + wob);
    let w = sstep(0.35, 0.62, q.z);
    let grow = behind.max(over) * (1.0 - w) + front.max(burn) * w;
    // (the hair over the ear reaches as far forward as the sideburn begins: between the two lay the bare patch)
    let grow = grow.max(over * sstep(0.70, 0.60, q.z));
    // (none on the ears themselves)
    // (by the place itself, not by the wandering hairline: that put a patch of the head beside the ear on the ear, and left it bare)
    let off = if q.y > 7.6 { 1.0 } else if q.z > 0.62 { sstep(0.82, 0.78, q.x.abs()) } else { sstep(0.78, 0.745, q.x.abs()) };
    let crown = b * b * 1.1 * sstep(0.62, 0.25, ((q - Vec3::new(0.0, 8.42, 0.0)) * Vec3::new(1.0, 0.8, 1.0)).length());
    grow * off * (1.0 - crown.min(0.93))
}

/// A place hair grows from.
#[derive(Clone, Copy)]
pub(super) struct Root {
    pub(super) p: Vec3,
    pub(super) n: Vec3,
    pub(super) q: Vec3,
    pub(super) refs: [u16; 3],
    pub(super) w: [f32; 3],
    /// how much grows here, 0..1 (the hairline is thin)
    pub(super) grow: f32,
}

/// `n` roots spread evenly (each new one the farthest of a few from those there are) over the skin where `grow`
/// says, the first ones already evenly spread by themselves.
pub(super) fn roots(ward: &Wardrobe, n: usize, rng: &mut Rng, reach: impl Fn(Vec3) -> bool, grow: impl Fn(Vec3) -> f32) -> Vec<Root> {
    let p = pack();
    let b = ward.body;
    let mut tris: Vec<([usize; 3], f32)> = vec![];
    let mut total = 0.0;
    for t in &p.skin_tri {
        let t = t.map(|i| i as usize);
        if !t.iter().any(|&i| reach(p.base[i])) {
            continue;
        }
        let a = (p.base[t[1]] - p.base[t[0]]).cross(p.base[t[2]] - p.base[t[0]]).length();
        total += a;
        tris.push((t, total));
    }
    let mut out: Vec<Root> = Vec::with_capacity(n);
    if tris.is_empty() || n == 0 {
        return out;
    }
    let mut draw = |rng: &mut Rng| -> Option<(f32, Root)> {
        let x = rng.f() * total;
        let t = tris[tris.partition_point(|t| t.1 < x).min(tris.len() - 1)].0;
        let (mut u, mut v) = (rng.f(), rng.f());
        if u + v > 1.0 {
            (u, v) = (1.0 - u, 1.0 - v);
        }
        let w = [1.0 - u - v, u, v];
        let m = |f: &dyn Fn(usize) -> Vec3| (0..3).map(|k| f(t[k]) * w[k]).sum::<Vec3>();
        let q = m(&|i| p.base[i]);
        let g = grow(q);
        if g < 0.03 || rng.f() > g.powf(0.6) {
            return None;
        }
        let at = m(&|i| b.v[i]);
        let up = (0..3).map(|k| (at - ward.nrm[t[k]] * (at - b.v[t[k]]).dot(ward.nrm[t[k]])) * w[k]).sum::<Vec3>();
        Some((g, Root { p: at.lerp(up, 0.7), n: m(&|i| ward.nrm[i]).normalize_or(Vec3::Y), q, refs: t.map(|i| i as u16), w, grow: g.min(1.0) }))
    };
    let mut miss = 0;
    while out.len() < n && miss < 60 * n {
        let mut best: Option<(f32, Root)> = None;
        for _ in 0..7 {
            let Some(c) = draw(rng) else {
                miss += 1;
                continue;
            };
            // (closer together where much grows: spread by distance alone, a hairline would be as dense as the crown)
            let d = out.iter().map(|o| (o.q - c.1.q).length_squared()).fold(f32::MAX, f32::min) * (0.24 + c.0 * c.0);
            if best.as_ref().is_none_or(|b| d > b.0) {
                best = Some((d, c.1));
            }
        }
        if let Some((_, c)) = best {
            out.push(c);
        }
    }
    out
}

// ------------------------------------------------------------------ ribbons

/// What a ribbon carries besides its place: how light it is (0..1, a half the hair's own colour) and how grey.
pub(super) fn tag(tone: f32, grey: f32, own: f32) -> [f32; 2] {
    let t = (tone.clamp(0.0, 1.0) * 15.0).round();
    [t + 16.0 * (own * 3.99).floor(), (grey.clamp(0.0, 1.0) * 15.0).round()]
}

/// One ribbon, ready to be laid out.
pub(super) struct Ribbon {
    /// middle line, root to tip
    pub(super) line: Vec<Vec3>,
    /// which way the ribbon's face looks at each place, and the normal it is lit by
    pub(super) face: Vec<Vec3>,
    /// the way out of the whole head of hair at each place (empty: as the face)
    pub(super) lit: Vec<Vec3>,
    /// how far its light goes by the ribbon's own face rather than by the hair's whole outline (a ribbon turned about its
    /// length is still a part of one soft mass: lit each by itself they would look like shards)
    pub(super) shard: f32,
    /// width at the root, at its widest and at the tip (m)
    pub(super) wide: [f32; 3],
    pub(super) tile: Tile,
    pub(super) tag: [f32; 2],
    /// light that reaches it at the root and at the tip
    pub(super) occl: [f32; 2],
    /// how round it is across: 0 lit flat .. 1 lit like a rope
    pub(super) round: f32,
}

pub(super) struct Sink {
    pub(super) p: Piece,
    pub(super) head: usize,
    pub(super) chin: f32,
    /// Are the ribbons laid now seen from behind too (hanging hair, whose far side shows past the neck)? The renderer
    /// draws fronts only.
    pub(super) both: bool,
}

impl Sink {
    /// (`off` the skin: hair that lies on the back of a head goes with the skin there)
    fn weights(&self, ward: &Wardrobe, at: Vec3, v: u16, off: f32) -> W {
        let k = sstep(0.005, -0.09, at.y - self.chin).max(sstep(0.045, 0.015, off));
        let mut w = W::default();
        w.mix(&W::one(self.head), 1.0 - k);
        if k > 0.0 {
            w.mix(&ward.w[v as usize], k);
        }
        w.limited()
    }

    pub(super) fn lay(&mut self, r: &Ribbon, mut bind: impl FnMut(usize, Vec3) -> ([u16; 3], [f32; 3], W)) {
        let n = r.line.len();
        if n < 2 {
            return;
        }
        let first = self.p.pos.len() as u32;
        let all: f32 = r.line.windows(2).map(|w| (w[1] - w[0]).length()).sum();
        let mut s = 0.0;
        for i in 0..n {
            if i > 0 {
                s += (r.line[i] - r.line[i - 1]).length();
            }
            let t = (s / all.max(1e-6)).min(1.0);
            let along = (r.line[(i + 1).min(n - 1)] - r.line[i.saturating_sub(1)]).normalize_or(Vec3::NEG_Y);
            let face = (r.face[i] - along * r.face[i].dot(along)).normalize_or(Vec3::Z);
            let side = along.cross(face).normalize_or(Vec3::X);
            let w = if t < 0.3 { r.wide[0] + (r.wide[1] - r.wide[0]) * (t / 0.3) } else { r.wide[1] + (r.wide[2] - r.wide[1]) * ((t - 0.3) / 0.7).powf(1.5) };
            let (refs, k, ws) = bind(i, r.line[i]);
            for s in [-1.0f32, 1.0] {
                self.p.pos.push(r.line[i] + side * (s * w * 0.5));
                let lit = if r.lit.is_empty() { face } else { (r.lit[i] - along * (r.lit[i].dot(along) * 0.6)).normalize_or(face).lerp(if face.dot(r.lit[i]) < 0.0 { -face } else { face }, r.shard) };
                self.p.nrm.push((lit + side * (s * r.round)).normalize_or(face));
                self.p.uv.push([if s < 0.0 { r.tile.u[0] } else { r.tile.u[1] } + r.tag[0], r.tile.v[0] + (r.tile.v[1] - r.tile.v[0]) * t + r.tag[1]]);
                self.p.refs.push(refs);
                self.p.ref_w.push(k);
                self.p.weights.push(ws);
                self.p.occl.push(r.occl[0] + (r.occl[1] - r.occl[0]) * t.powf(0.7));
            }
            if i + 1 < n {
                let a = first + 2 * i as u32;
                self.p.tris.push([a, a + 1, a + 2]);
                self.p.tris.push([a + 1, a + 3, a + 2]);
                if self.both {
                    self.p.tris.push([a, a + 2, a + 1]);
                    self.p.tris.push([a + 1, a + 2, a + 3]);
                }
            }
        }
    }
}

/// `n` places evenly along a line of any number.
fn even(line: &[Vec3], n: usize) -> Vec<Vec3> {
    spaced(line, n, 1.0)
}

/// The same, closer together at the root where `pow` is over 1.
fn spaced(line: &[Vec3], n: usize, pow: f32) -> Vec<Vec3> {
    let mut s = vec![0.0f32];
    for w in line.windows(2) {
        s.push(s[s.len() - 1] + (w[1] - w[0]).length());
    }
    let all = s[s.len() - 1];
    let mut k = 0;
    (0..n)
        .map(|i| {
            let want = all * (i as f32 / (n - 1).max(1) as f32).powf(pow);
            while k + 2 < s.len() && s[k + 1] < want {
                k += 1;
            }
            let t = ((want - s[k]) / (s[k + 1] - s[k]).max(1e-6)).clamp(0.0, 1.0);
            line[k].lerp(line[k + 1], t)
        })
        .collect()
}

// ------------------------------------------------------------------ styles

/// What makes one person's hair their own, whatever its style.
struct Own {
    /// side of the parting (+1 the left) and where it runs (x on the neutral head)
    side: f32,
    part: f32,
    /// how wavy (0 straight .. 1 deep waves) and how tightly coiled (0..1)
    wave: f32,
    coil: f32,
    /// factor on every length, and on how far the hair stands off
    long: f32,
    full: f32,
    /// how far the hairline has receded
    back: f32,
    line: [f32; 3],
    /// centre of the crown whorl (neutral head)
    whorl: Vec3,
    turn: f32,
    /// one of a few ways to wear a style
    way: usize,
    fringe: bool,
    /// how a bob is cut: 0 to one line .. 1 in layers, and how much longer it is in front, 0..1
    layered: f32,
    slant: f32,
}

impl Own {
    /// Does the hair that grows here (neutral head) hang over the forehead? Out to the temples, where it meets the
    /// hair of the sides: a narrower one leaves a strip of bare skin between the two.
    /// (and from further back beside the parting, as a hairdresser takes it: cut off in a straight line, the hair fell to
    /// both sides behind it and left a dark notch in its middle)
    fn in_fringe(&self, q: Vec3) -> bool {
        self.fringe && q.z > 0.86 - 0.34 * sstep(0.42, 0.04, (q.x - self.part).abs()) && q.x.abs() < 0.50 + 0.18 * sstep(1.08, 0.90, q.z)
    }
}

fn own(r: &Resolved) -> Own {
    let mut g = Rng::new(r.seed ^ 0x6a12_0f5e);
    let man = r.sex >= 0.5;
    let side = if g.f() < 0.62 { 1.0 } else { -1.0 };
    let mid = g.f() < 0.28;
    let (african, asian) = (r.ancestry[1], r.ancestry[2]);
    let coil = sstep(0.45, 0.8, african);
    let mut cut = Rng::new(r.seed ^ 0x3b0b_c017);
    let wave = (g.f().powf(1.4) * (1.0 - 0.75 * asian) + 0.35 * african).min(1.0);
    let old = sstep(28.0, 72.0, r.age);
    let back = if r.age < 15.0 || !man { 0.10 * old - 0.14 - 0.14 * g.f() } else { (old * (0.12 + 1.05 * g.f().powf(1.7)) + sstep(24.0, 42.0, r.age) * 0.28 * g.f().powi(3)).clamp(0.0, 1.0) };
    // (further back than this nobody keeps hair in front: they are bald, which is a style of its own)
    // (and short of that half a hand's breadth of bare forehead and a tuft above it looked like a fault, not like age)
    let back = back - 0.80 * (back - 0.30).max(0.0);
    Own {
        side,
        // (short hair falls apart at the side; in the middle it takes some length)
        part: if mid && !matches!(r.hair_style.as_str(), "short" | "fade") { side * 0.02 } else { side * (0.20 + 0.16 * g.f()) },
        wave,
        coil,
        long: 0.86 + 0.34 * g.f(),
        full: (0.8 + 0.5 * g.f()) * (1.0 - 0.28 * sstep(55.0, 85.0, r.age)),
        back,
        line: [g.f() * if man { 1.0 } else { 0.4 }, g.f() * 2.0 - 1.0, g.f()],
        whorl: Vec3::new(-side * (0.05 + 0.18 * g.f()), 8.36, -0.02 - 0.10 * g.f()),
        turn: if g.f() < 0.5 { 1.0 } else { -1.0 },
        way: (g.u64() % 4) as usize,
        // (curls are not cut to a fringe)
        fringe: g.f() < if r.age < 14.0 { 0.55 } else { 0.28 } && r.hair_style != "curly",
        layered: cut.f(),
        slant: cut.f(),
    }
}

/// How a hair behaves from its root on.
#[derive(Clone, Copy)]
struct Comb {
    /// length (m, on a grown head) and the lowest place it may reach (model height), whichever is first
    len: f32,
    cut: f32,
    /// how it leaves the skin: 0 along it .. 1 straight out
    lift: f32,
    /// how far off the skin its layer lies (m)
    high: f32,
    /// over what length the combing gives way to the hair's weight (m)
    hold: f32,
    /// how much of its direction it keeps from one step to the next
    stiff: f32,
    /// pulled onto the skin (0 stands as it will .. 1 lies on it)
    hug: f32,
    /// swing of its curl (m) and the length of a turn (m)
    curl: f32,
    pitch: f32,
    /// how far a lock draws together at its tip, 0..1
    clump: f32,
}

struct Head<'a> {
    ward: &'a Wardrobe<'a>,
    around: Around,
    me: Own,
    style: &'a str,
    /// cropped at the sides, longer on top
    faded: bool,
    man: bool,
    k: f32,
    /// centre of the skull, middle of the neck's axis
    skull: Vec3,
    tie: Vec3,
    hat: bool,
    scarf: bool,
    rim: Option<Rim>,
    nape: Nape,
}

/// The lower edge of a hat all the way round the head.
struct Rim {
    c: Vec3,
    y: Vec<f32>,
    /// height over which everything is inside
    top: f32,
    round: bool,
}

impl Rim {
    const N: usize = 32;
    fn turn(c: Vec3, q: Vec3) -> usize {
        (((q.x - c.x).atan2(q.z - c.z) / std::f32::consts::TAU + 0.5) * Rim::N as f32) as usize % Rim::N
    }
    fn new(c: Vec3, worn: &[Piece]) -> Rim {
        let round = worn.iter().any(|x| x.name == "hat_round" || x.name == "hat" && x.tex.starts_with("fedora"));
        let mut rim = [(f32::MIN, f32::MAX); Rim::N];
        for q in worn.iter().filter(|x| x.name.starts_with("hat")).flat_map(|x| &x.pos) {
            if !round && q.z > c.z + 0.02 {
                continue; // (the peak hangs lower than the cap: hair cut to it would leave the temples bare)
            }
            // a brim's edge lies furthest out, a cap's lowest
            let (r, k) = (if round { (q.x - c.x).hypot(q.z - c.z) } else { -q.y }, Rim::turn(c, *q));
            if r > rim[k].0 {
                rim[k] = (r, q.y);
            }
        }
        let y: Vec<f32> = (0..Rim::N).map(|k| rim[k].1.min(rim[(k + 1) % Rim::N].1).min(rim[(k + Rim::N - 1) % Rim::N].1)).collect();
        let top = y.iter().filter(|y| **y < 9.0).fold(f32::MIN, |a, y| a.max(*y)) + 0.012;
        Rim { c, top: if top > 0.0 { top } else { 9.0 }, y, round }
    }
    /// Is this place inside the hat (over its lower edge)?
    fn above(&self, q: Vec3) -> bool {
        let y = self.y[Rim::turn(self.c, q)];
        // (at the front the peak is the lowest edge: well over the edge at the sides is inside all the same)
        let y = if self.round || q.z < self.c.z { y } else { self.top };
        y < 9.0 && q.y > y
    }
}

/// The upper edge of what stands or lies round the neck, a hood or a collar: how high it is and how far out, by the turn
/// about the neck.
struct Nape {
    c: Vec3,
    at: [Option<(f32, f32)>; Rim::N],
    /// A hood lies there.
    hood: bool,
    /// How much further out hair has to be for each step down towards the edge. (Less than it can move out in a step, or a hair that
    /// is pulled back once on its way never gets over the edge, and hangs inside the hood)
    slope: f32,
}

impl Nape {
    fn new(c: Vec3, k: f32, worn: &[Piece]) -> Nape {
        let near = |q: &Vec3| (q.x - c.x).hypot(q.z - c.z) < 0.17 * k && q.y > c.y - 0.05 * k;
        let all: Vec<Vec3> = worn.iter().filter(|x| !x.name.starts_with("hat")).flat_map(|x| &x.pos).copied().filter(near).collect();
        let mut top = [f32::MIN; Rim::N];
        all.iter().for_each(|q| top[Rim::turn(c, *q)] = top[Rim::turn(c, *q)].max(q.y));
        let mut out = [0.0f32; Rim::N];
        for q in &all {
            let k2 = Rim::turn(c, *q);
            if q.y > top[k2] - 0.012 * k {
                out[k2] = out[k2].max((q.x - c.x).hypot(q.z - c.z));
            }
        }
        let n = Rim::N;
        let at = std::array::from_fn(|i| {
            let by: Vec<usize> = [(i + n - 1) % n, i, (i + 1) % n].into_iter().filter(|&j| top[j] > f32::MIN).collect();
            (!by.is_empty()).then(|| (by.iter().map(|&j| top[j]).sum::<f32>() / by.len() as f32, by.iter().map(|&j| out[j]).fold(0.0, f32::max)))
        });
        let hood = worn.iter().any(|x| x.name.starts_with("hoodie"));
        Nape { c, at, hood, slope: if hood { 0.75 } else { 1.1 } }
    }
    /// How far out hair at `q` has to be to fall over that edge and not down behind it.
    fn least(&self, q: Vec3, k: f32) -> f32 {
        let Some((y, r)) = self.at[Rim::turn(self.c, q)] else { return 0.0 };
        let up = q.y - y;
        if up < -0.03 * k { 0.0 } else { r + 0.004 * k - self.slope * (up - 0.006 * k).max(0.0) }
    }
}

impl Head<'_> {
    /// Which way hair is combed at a place on the neutral head (not yet laid onto the skin).
    fn flow(&self, q: Vec3) -> Vec3 {
        let m = &self.me;
        let from = q - m.whorl;
        let away = Vec3::new(from.x, from.y * 0.8, from.z);
        match self.style {
            "ponytail" | "bun" => self.tie - q,
            "bob" | "long" | "curly" if self.style != "curly" || !self.man => {
                // from the parting to both sides, back from the face, down behind
                let s = if (q.x - m.part).abs() < 1e-3 { m.side } else { (q.x - m.part).signum() };
                let front = sstep(0.2, 1.2, q.z);
                // (the first hairs of the hairline go back over it before they turn to the side: along it, they would leave the
                // scalp behind them bare)
                let first = self.first(q);
                let side = Vec3::new(s * (1.0 + 0.5 * front - 0.5 * first), -0.25 - 0.9 * sstep(0.2, 0.75, q.x.abs()) + 0.5 * first, -0.55 * front - 0.10 - 1.4 * first);
                let swept = if m.in_fringe(q) { Vec3::new(q.x * 1.05 - m.part * 0.3, -0.6, 1.0) } else { side };
                swept.lerp(away.normalize_or(Vec3::NEG_Y) + Vec3::NEG_Y * 0.4, sstep(0.25, -0.1, q.z))
            }
            _ => {
                let swirl = Vec3::Y.cross(away).normalize_or_zero() * (m.turn * 0.55 * sstep(0.75, 0.1, from.length()));
                let round = away.normalize_or(Vec3::Z) + swirl;
                let top = sstep(7.75, 8.05, q.y) * sstep(0.0, 0.35, q.z);
                let comb = match m.way {
                    // forward onto the forehead
                    0 => Vec3::new(q.x * 0.35, -0.2, 1.0),
                    // over from a side parting
                    1 => {
                        let s = if (q.x - m.part) * m.side > 0.0 { m.side } else { -m.side };
                        Vec3::new(s * 1.0, -0.1, if s == m.side { -0.25 } else { 0.10 })
                    }
                    // back from the forehead
                    2 => Vec3::new(q.x * 0.5 - m.side * 0.15, 0.25, -1.0),
                    // forward and to one side
                    _ => Vec3::new(-m.side * 0.75 + q.x * 0.4, -0.1, 0.75),
                };
                // the sides go down, and a little back over the ears
                let down = Vec3::new(0.0, -1.0, if q.z > 0.45 { 0.12 } else { -0.35 });
                let low = sstep(8.0, 7.6, q.y);
                round.lerp(comb.normalize_or(Vec3::Z), top).lerp(down, low * 0.85)
            }
        }
    }

    /// Length and manner of the hair at a place. `layer`: 0 the lowest .. 1 the topmost, `u` a number of its own.
    fn comb(&self, q: Vec3, layer: f32, u: f32) -> Comb {
        let m = &self.me;
        let k = self.k;
        let b = self.ward.body;
        let mm = 0.001;
        let top = sstep(7.62, 8.02, q.y);
        let old = 1.0 - 0.35 * m.back.max(0.0) * top;
        // (shorter all round the edges, longer on the top)
        let nape = sstep(7.5, 6.8, q.y) * sstep(0.35, 0.0, q.z);
        let base = Comb { len: 0.05, cut: f32::MIN, lift: 0.3, high: 2.0 * mm, hold: 0.05, stiff: 0.6, hug: 0.5, curl: 0.0, pitch: 0.05, clump: 0.5 };
        let long_cut = |y: f32| Comb { len: 0.75, cut: y, lift: 0.06 + 0.12 * layer, high: (2.0 + 13.0 * layer * m.full) * mm, hold: 0.055, stiff: 0.72, hug: 0.30, curl: 0.0, pitch: 0.12, clump: 0.18 - 0.08 * m.wave };
        let mut c = match self.style {
            "afro" => Comb { len: (2.5 + 7.0 * sstep(7.2, 7.8, q.y)) * mm, lift: 0.45, high: 0.4 * mm, hug: 0.0, stiff: 0.9, clump: 0.0, ..base },
            "buzz" => Comb { len: (2.0 + 2.6 * m.long + 1.2 * u) * mm, lift: 0.34, high: 0.4 * mm, hug: 0.0, stiff: 0.9, clump: 0.0, ..base },
            "fade" => {
                let sides = 3.0 + 9.0 * sstep(7.2, 7.8, q.y);
                let up = if m.way == 2 { 0.75 } else { 0.5 };
                Comb { len: (sides + (26.0 + 16.0 * m.long * (0.8 + 0.4 * u)) * top * old) * mm, lift: 0.35 + (up - 0.35) * top, high: (0.5 + 12.0 * layer * top * m.full) * mm, hug: 0.35 * top, stiff: 0.8, clump: 0.25 * top, ..base }
            }
            "short" if self.man => {
                // (tapered: a few millimetres at the nape and round the ears, longer upwards)
                let low = sstep(6.9, 7.7, q.y);
                let sides = 9.0 + 18.0 * low - 3.0 * nape;
                Comb { len: (sides + (22.0 + 15.0 * m.long * (0.7 + 0.6 * u)) * top * old) * m.long * mm, lift: 0.16 + 0.36 * top, high: (0.6 + (0.6 + 2.6 * low + 11.0 * top) * layer * m.full) * mm, hug: 0.6 - 0.15 * top, stiff: 0.72, clump: 0.10 + 0.12 * top, ..base }
            }
            "short" => {
                let sides = 30.0 + 22.0 * sstep(7.0, 7.8, q.y) - 6.0 * nape;
                // (combed forward it ends above the eyes)
                let brow = if matches!(m.way, 0 | 3) { 1.0 - 0.45 * sstep(0.45, 0.95, q.z) } else { 1.0 };
                Comb { len: (sides + (34.0 + 20.0 * m.long * (0.7 + 0.6 * u)) * top) * m.long * brow * mm, lift: 0.35 + 0.25 * top, high: (1.0 + (4.0 + 9.0 * top) * layer * m.full) * mm, hug: 0.40, stiff: 0.70, clump: 0.26, ..base }
            }
            "curly" => {
                let l = if self.man { 60.0 } else { 105.0 + 45.0 * m.long };
                // (a man's are cut shorter down the sides, or they hang there clear of the head as strings with daylight between)
                let trim = if self.man { 0.55 + 0.45 * sstep(7.1, 7.9, q.y) } else { 1.0 };
                Comb { len: l * trim * (0.75 + 0.5 * u) * m.long * mm, lift: 0.55 + 0.2 * layer, high: (4.0 + 20.0 * layer * m.full) * trim * mm, hold: 0.03, stiff: 0.62, hug: 0.12, curl: (2.7 + 2.2 * u) * mm, pitch: (50.0 + 18.0 * u) * mm, clump: 0.62, ..base }
            }
            "bob" => {
                // cut to a line between the mouth and the chin, a little longer in front
                let y = b.marks.chin_y + (0.012 + 0.045 * (m.long - 0.86) / 0.34 - (0.006 + 0.030 * m.slant) * sstep(0.0, 0.9, q.z)) * k;
                // (no two locks end at one height: a straight edge all round is a helmet's. In layers the upper hair is shorter)
                let y = y + ((0.4 * u + 0.6 * u * u) * (0.026 + 0.026 * m.layered) + 0.030 * m.layered * layer.min(1.0)) * k;
                long_cut(y)
            }
            "long" => {
                let y = b.marks.chin_y - (0.10 + 0.20 * (m.long - 0.86) / 0.34) * k + (0.6 * u + 0.4 * u * u) * 0.17 * k;
                long_cut(y)
            }
            _ => base,
        };
        if matches!(self.style, "bob" | "long") && m.in_fringe(q) {
            c = Comb { cut: b.marks.eyes[0].y + (0.016 + 0.012 * u - 0.035 * sstep(0.40, 0.66, q.x.abs())) * k, lift: 0.5, high: (3.0 + 6.0 * layer) * mm, hold: 0.02, clump: 0.65, ..c };
        }
        // waves loosen towards the tips of longer hair
        if matches!(self.style, "bob" | "long") {
            c.curl = (1.3 + 3.7 * m.wave * m.wave) * mm;
            c.pitch = (0.21 - 0.07 * m.wave) * k;
        } else if matches!(self.style, "short") && c.curl == 0.0 {
            c.curl = 2.2 * m.wave * mm;
            c.pitch = 0.035;
        }
        // the finest hair grows at the hairline
        c.len *= k;
        c.high *= k;
        c
    }

    /// How far a place lies in the first centimetres of the hairline over the brow, 0..1, where long hair is combed back.
    fn first(&self, q: Vec3) -> f32 {
        if !matches!(self.style, "bob" | "long") || self.me.in_fringe(q) {
            return 0.0;
        }
        sstep(1.0, 0.55, scalp(q, self.me.back, self.me.line)) * sstep(0.55, 0.9, q.z) * sstep(7.45, 7.75, q.y)
    }

    /// Comb one hair from its root: its places, `DS` apart.
    fn grow(&self, r: &Root, c: &Comb, bend: Vec3) -> Vec<Vec3> {
        let ward = self.ward;
        let mut p = r.p + r.n * self.above_cap(r);
        let mut line = vec![p];
        let on = |v: Vec3, n: Vec3| (v - n * v.dot(n)).normalize_or_zero();
        let mut n = r.n;
        let mut q = r.q;
        let mut dir = (on(self.flow(q), n) * (1.0 - c.lift) + n * c.lift + bend * 0.5).normalize_or(n);
        let ds = DS.min(c.len / 3.0);
        let steps = ((c.len / ds) as usize).clamp(3, 110);
        let chin = ward.body.marks.chin_y;
        for i in 0..steps {
            let s = i as f32 * ds;
            let mut hold = (-s / c.hold).exp();
            let hit = self.around.at(p);
            let mut near = 0.0;
            if let Some(h) = hit {
                n = h.n;
                q = h.q;
                near = sstep(0.05, 0.02, h.d);
                // (hair that is swept back from the brow does not hang down over it a few centimetres on)
                if !self.me.in_fringe(r.q) {
                    hold = hold.max(self.first(q));
                }
            }
            // the combing holds while the hair is near the skin; its weight takes over
            let flow = on(self.flow(q), n);
            let long = matches!(self.style, "bob" | "long" | "curly");
            let want = if long { (flow * (hold * near) + Vec3::NEG_Y * (1.0 - hold * near) + bend).normalize_or(dir) } else { (flow + bend).normalize_or(dir) };
            // a cut that ends at the jaw is dried round: it curves in under it
            // (below the ears: over them it would be pulled in and pushed out by turns)
            let round = if self.style == "bob" { 0.50 } else { 0.10 };
            let under = ward.body.marks.mouth.y + 0.012 * self.k;
            let want = if long && self.style != "curly" && p.y < under {
                (want + Vec3::new(self.skull.x - p.x, 0.0, (self.skull.z - p.z) * 0.6).normalize_or_zero() * round * sstep(0.0, 0.03, under - p.y)).normalize_or(want)
            } else {
                want
            };
            // (long hair stays together: it falls behind a shoulder or before it. Each hair by itself slid out over the top of it,
            // and all of them lay spread to the arms like a cape with a fringe)
            let want = if self.style == "long" && !self.me.in_fringe(r.q) {
                let s = if p.x < 0.0 { -1.0 } else { 1.0 };
                let far = sstep(0.050, 0.095, p.x.abs() / self.k) * sstep(0.0, 0.035, chin + 0.01 * self.k - p.y);
                // (not where it comes over a collar, and not on a hood, which is wider than the neck all the way down: drawn in
                // there, it went down inside)
                let clear = Vec3::new(p.x - self.nape.c.x, 0.0, p.z - self.nape.c.z).length() - self.nape.least(p, self.k);
                let far = if self.nape.hood { 0.0 } else { far * sstep(0.0, 0.025 * self.k, clear) };
                let ahead = if p.z > self.nape.c.z + 0.030 * self.k { 0.55 } else { -0.55 };
                (want + Vec3::new(-s * 0.95, 0.0, ahead) * far).normalize_or(want)
            } else {
                want
            };
            dir = (dir * c.stiff + want * (1.0 - c.stiff)).normalize_or(want);
            // hair hangs down the sides of the face, not in front of it
            if long && p.y < ward.body.marks.eyes[0].y + 0.055 * self.k && !self.me.in_fringe(r.q) {
                let half = (if self.style == "curly" { 0.070 } else { 0.058 } - 0.012 * sstep(0.0, -0.10, p.y - ward.body.marks.mouth.y)) * self.k;
                let front = ward.body.marks.eyes[0].z - 0.045 * self.k;
                if p.z > front && p.x.abs() < half && p.y > chin - 0.03 {
                    dir = (dir + Vec3::new(p.x.signum() * 0.9, 0.0, -0.8)).normalize_or(dir);
                }
            }
            let mut x = p + dir * ds;
            // (nor does it slide down inside a collar and meet across the throat)
            if long && x.y < chin + 0.02 * self.k && x.z > self.skull.z && !self.me.in_fringe(r.q) {
                let s = if p.x < 0.0 { -1.0 } else { 1.0 };
                let short = (0.052 * self.k - x.x * s) * sstep(0.02, -0.03, x.y - chin);
                x.x += s * short.clamp(0.0, 0.7 * ds);
            }
            // (over a hood or a collar, all of it: the lower layers went down inside, and a few strands lay on the outside alone)
            if long && !self.me.in_fringe(r.q) && x.y < chin + 0.05 * self.k {
                let out = Vec3::new(x.x - self.nape.c.x, 0.0, x.z - self.nape.c.z);
                let short = self.nape.least(x, self.k) - out.length();
                if short > 0.0 && s > 0.02 {
                    x += out.normalize_or_zero() * short.min(1.1 * ds);
                    dir = (x - p).normalize_or(dir);
                }
            }
            for _ in 0..2 {
                if let Some(h) = self.around.at(x) {
                    let up = c.high * sstep(0.0, if long { 0.07 } else { 0.02_f32.min(c.len * 0.5) }, s + ds);
                    let up = if x.y < chin { up.max(0.007) } else { up.max(0.001) };
                    if h.d < up {
                        // (a little at a time: near an ear or a collar the surface is not one)
                        x += h.n * (up - h.d).min(1.2 * DS);
                        let into = dir.dot(h.n);
                        if into < 0.0 {
                            dir = (dir - h.n * into).normalize_or(dir);
                        }
                    } else if c.hug > 0.0 && h.q.y > 6.9 && h.d > up * 1.15 {
                        x -= h.n * ((h.d - up) * c.hug * 0.35);
                    }
                    // under a hat there is only so much room
                    if self.hat && h.hat > 0.0 && h.q.y > 7.0 {
                        let room = (h.hat - 0.004).max(0.001);
                        if h.d > room {
                            x -= h.n * (h.d - room);
                        }
                    }
                }
            }
            x = self.around.off_ears(x, 0.0015 + 0.35 * c.high);
            p = x;
            line.push(p);
            if p.y < c.cut {
                break;
            }
        }
        line
    }

    /// How far off the skin a root lies: over the cap, which is thickest behind the hairline.
    /// How much of the hair at a place that has `g` of it is drawn: hardly any far out where a hairline has receded.
    fn near(&self, g: f32) -> f32 {
        g * (1.0 - self.me.back.clamp(0.0, 0.5) * 2.0 * sstep(0.5, 0.15, g))
    }
    /// How much of its full cover cropped hair has here: at the sides it thins out forwards, over two or three centimetres to the
    /// temple, and down before the ear, as a barber's fade does. Ending as dense as it is on the crown it was a helmet's edge.
    fn taper(&self, q: Vec3) -> f32 {
        if !matches!(self.style, "buzz" | "fade") {
            return 1.0;
        }
        let side = sstep(0.44, 0.68, q.x.abs()) * sstep(8.05, 7.75, q.y);
        let ahead = sstep(1.04, 0.62, q.z + 0.06 * (q.y * 19.0 + self.me.line[1] * 9.0).sin());
        let low = sstep(6.95, 7.85, q.y);
        1.0 - side * (1.0 - (0.40 + 0.60 * ahead) * (0.60 + 0.40 * low))
    }
    fn above_cap(&self, r: &Root) -> f32 {
        (0.0007 + 0.0008 * sstep(0.1, 0.6, r.grow)) * self.k
    }

    /// The way out of the hair at a place: what a ribbon there is lit by.
    fn outward(&self, p: Vec3, n: Vec3) -> Vec3 {
        let axis = Vec3::new(0.0, (p.y).clamp(self.skull.y - 0.4, self.skull.y), self.skull.z);
        let o = (p - axis).normalize_or(Vec3::Z);
        o.lerp(n, 0.35).normalize_or(o)
    }

    /// The bones each place of a ribbon goes with.
    fn weights(&self, sink: &Sink, line: &[Vec3]) -> Vec<W> {
        // (a tip that hangs clear of everything goes with what the ribbon passed last, or it is tied to any place at all
        // and crosses the chest as a straw when the head turns)
        let near: Vec<Option<(u16, f32)>> = line.iter().map(|p| self.around.at(*p).map(|h| (h.v, h.d))).collect();
        let v = |i: usize| near[..=i].iter().rev().chain(&near[i + 1..]).find_map(|v| *v);
        let ws: Vec<W> = (0..line.len()).map(|i| v(i).map_or(W::one(sink.head), |(v, d)| sink.weights(self.ward, line[i], v, if near[i].is_some() { d } else { 1.0 }))).collect();
        // (evenly along it: two neighbours that go with different bones are a kink)
        (0..ws.len())
            .map(|i| {
                let mut w = W::default();
                w.mix(&ws[i], 0.5);
                w.mix(&ws[i.saturating_sub(1)], 0.25);
                w.mix(&ws[(i + 1).min(ws.len() - 1)], 0.25);
                w.limited()
            })
            .collect()
    }

    fn out_of(&self, p: Vec3) -> (Vec3, u16, f32) {
        match self.around.at(p) {
            Some(h) => (h.n, h.v, h.d),
            None => ((p - self.skull).normalize_or(Vec3::Z), 0, 0.05),
        }
    }
}

/// How many ribbons and rows of vertices a level of detail gets.
struct Detail {
    n: f32,
    wide: f32,
    rows: f32,
}

fn detail(r: &Resolved) -> Detail {
    match r.detail.as_str() {
        "crowd" => Detail { n: 0.16, wide: 2.5, rows: 0.55 },
        "hero" => Detail { n: 1.9, wide: 0.78, rows: 1.2 },
        _ => Detail { n: 0.9, wide: 1.06, rows: 1.0 },
    }
}

/// Every ribbon of one kind: which tile, how wide, how many.
struct Layer {
    n: usize,
    lo: f32,
    hi: f32,
    wide: f32,
    kind: u8,
    occl: [f32; 2],
    roll: f32,
}

/// How surely hair hides vertex `i` of the body, 0..1: all of it where it stands thick, nothing at the hairline.
pub fn hides(r: &Resolved) -> impl Fn(usize) -> f32 {
    let (me, bald, p) = (own(r), r.hair_style == "bald", pack());
    move |i| if bald || p.base[i].y < 6.5 || is_ear(p.base[i]) { 0.0 } else { sstep(0.80, 0.97, scalp(p.base[i], me.back, me.line)) }
}

/// Hair on the head, under a hat if there is one.
pub fn hair(r: &Resolved, ward: &Wardrobe, worn: &[Piece]) -> Vec<Piece> {
    if r.hair_style == "bald" {
        return vec![];
    }
    let b = ward.body;
    let me = own(r);
    let hat = worn.iter().any(|x| x.name.starts_with("hat"));
    let mut rng = Rng::new(r.seed ^ 0x9a1c_44d1);
    let k = b.marks.head.hh / 0.225;
    let d = detail(r);
    // tightly coiled hair worn short is a short afro
    let style = match r.hair_style.as_str() {
        "short" | "curly" | "fade" if me.coil > 0.5 => "afro",
        s => s,
    };
    let tie = if style == "bun" { Vec3::new(0.0, [8.02, 7.62, 7.30, 7.62][me.way], [-0.40, -0.56, -0.50, -0.56][me.way]) } else { Vec3::new(0.0, [7.75, 7.45, 7.95, 7.55][me.way], -0.56 + if me.way == 2 { 0.10 } else { 0.0 }) };
    // (a hat's brim is above the tie, or the tail would come out through it)
    let tie = if hat { Vec3::new(0.0, tie.y.min(7.28), -0.44) } else { tie };
    let c = b.at("head");
    let crown = b.marks.crown_y;
    let h = Head {
        around: Around::new(ward, worn, hat, matches!(style, "long" | "bob" | "curly")),
        me,
        style,
        faded: r.hair_style == "fade",
        man: r.sex >= 0.5,
        k,
        skull: Vec3::new(0.0, crown - 0.095 * k, c.z + 0.012 * k),
        tie,
        hat,
        scarf: worn.iter().any(|x| x.name == "hat_fall"),
        rim: hat.then(|| Rim::new(c, worn)),
        nape: Nape::new(b.at("neck_01"), k, worn),
        ward,
    };
    let mut sink = Sink { p: Piece::new(if style == "afro" { "hair_coils" } else { "hair" }, Mat::HairCards), head: b.bone("head"), chin: b.marks.chin_y, both: false };
    sink.p.tex = "strands".into();
    let (pigment, grey) = pigment(r.hair_color, r.age);
    sink.p.tint = pigment;
    // (how fair it is, grey or blond: on the dark one sees no single lock, on the fair every one)
    let fair = grey.max(sstep(0.10, 0.45, pigment.iter().sum::<f32>() / 3.0));
    let ink = Ink { grey, age: r.age, fair, even: matches!(style, "short" | "buzz" | "fade") };
    cap(&h, &mut sink, &ink, &r.detail);
    match style {
        "buzz" => cropped(&h, &mut sink, &mut rng, &d, &ink, 1480),
        "fade" => {
            cropped(&h, &mut sink, &mut rng, &d, &ink, 1130);
            locks(&h, &mut sink, &mut rng, &d, &ink);
        }
        "afro" if r.hair_style == "fade" => {
            cropped(&h, &mut sink, &mut rng, &d, &ink, 1300);
            afro(&h, &mut sink, &mut rng, &d, &ink, true);
        }
        "afro" => afro(&h, &mut sink, &mut rng, &d, &ink, r.hair_style != "afro"),
        "ponytail" | "bun" => {
            locks(&h, &mut sink, &mut rng, &d, &ink);
            wisps(&h, &mut sink, &mut rng, &d, &ink, 300.0);
            tail(&h, &mut sink, &mut rng, &d, &ink);
        }
        "short" if h.man => {
            cropped(&h, &mut sink, &mut rng, &d, &ink, 700);
            locks(&h, &mut sink, &mut rng, &d, &ink);
        }
        _ => {
            locks(&h, &mut sink, &mut rng, &d, &ink);
        }
    }
    // (where the hairline shows, it is fine short hairs with the skin between them)
    if d.n > 0.5 && !matches!(style, "ponytail" | "bun") {
        wisps(&h, &mut sink, &mut rng, &d, &ink, if h.man { 250.0 } else if matches!(style, "long" | "bob") { 340.0 } else { 225.0 });
    }
    if d.n > 0.5 && !hat && matches!(style, "long" | "bob") {
        loose(&h, &mut sink, &mut Rng::new(r.seed ^ 0x100_5e5), &d, &ink);
    }
    let mut p = sink.p;
    // (light goes through white and fair hair many times over: what lies deep in it is hardly darker. Shaded like black hair,
    // the ends of short locks were pale tiles on a dark ground)
    if matches!(style, "short" | "buzz" | "fade") {
        p.occl.iter_mut().for_each(|o| *o = 1.0 - (1.0 - *o) * (1.0 - 0.65 * fair));
    }
    if let Some(rim) = &h.rim {
        let up = 0.004;
        let inside = |i: u32, up: f32| rim.above(p.pos[i as usize] - Vec3::Y * up) && h.around.at(p.pos[i as usize]).is_none_or(|x| x.hat > 0.0);
        p.tris.retain(|t| !t.iter().all(|&i| inside(i, up)) && !t.iter().any(|&i| inside(i, 3.0 * up)));
        p.compact();
        // (only the middle of a curl or a ribbon was kept under the cloth so far: its corners stood through the edge of a
        // headcloth as black specks)
        for q in p.pos.iter_mut() {
            if let Some(x) = h.around.at(*q).filter(|x| x.hat > 0.0 && x.q.y > 6.9) {
                *q -= x.n * (x.d - (x.hat - 0.0035).max(0.001)).max(0.0);
            }
        }
    }
    if matches!(style, "long" | "bob" | "ponytail") {
        // free below the ears for long hair, below the tie for a ponytail
        let tail = style == "ponytail";
        let from = if tail { place(b, h.tie).y - 0.01 } else { b.marks.chin_y + 0.01 };
        let back = place(b, h.tie).z + 0.03 * k;
        p.pin = p.pos.iter().map(|q| if tail && q.z > back { 1.0 } else { 1.0 - sstep(0.0, 0.16, from - q.y) }).collect();
        p.sim = "hair".into();
    }
    vec![p]
}

/// Where a place of the neutral head lies on this one (by the nearest vertex of the scalp).
fn place(b: &super::body::Body, q: Vec3) -> Vec3 {
    let p = pack();
    let i = (0..p.base.len()).filter(|&i| !p.ring[i].is_empty() && p.base[i].y > 6.6).min_by(|&i, &j| (p.base[i] - q).length_squared().total_cmp(&(p.base[j] - q).length_squared())).unwrap_or(0);
    b.v[i] + (q - p.base[i]) * b.unit
}

/// The hair's own colour and the share of it that has gone grey, told apart from a profile's one colour: grey hair is
/// dark hair with white ones among it, which is what one sees up close.
///
/// Hair is lit through and through, so the colour one sees is paler than any strand of it and never as pure as a dye:
/// the names' colours, which clothes and eyes share, are taken a little darker and less red.
pub fn pigment(c: [f32; 3], age: f32) -> ([f32; 3], f32) {
    let natural = c[0] >= c[1] && c[1] >= c[2];
    let c = if natural { [c[0] * 0.78, c[1].max(c[0] * 0.36) * 0.80, c[2].max(c[1].max(c[0] * 0.36) * 0.42) * 0.82] } else { c };
    // (red hair is a brown with little brown in it, not orange)
    let red = if natural { 0.42 * sstep(0.55, 0.85, 1.0 - c[2] / c[0].max(1e-3)) * sstep(0.08, 0.20, c[0]) } else { 0.0 };
    let l0 = 0.35 * c[0] + 0.55 * c[1] + 0.10 * c[2];
    let c = [0, 1, 2].map(|i| (c[i] + ([1.25, 0.92, 0.70][i] * l0 - c[i]) * red) * (1.0 - 0.25 * red));
    let l = (c[0] + c[1] + c[2]) / 3.0;
    // (no colour in it: grey, white or black)
    let pale = 1.0 - (c[0] - c[2]) / c[0].max(1e-3);
    let grey = sstep(0.72, 0.93, pale) * sstep(0.02, 0.10, l) * sstep(18.0, 40.0, age);
    if grey <= 0.01 {
        return (c, 0.0);
    }
    let dark = [0.060, 0.047, 0.037];
    let lg = (GREY[0] + GREY[1] + GREY[2]) / 3.0;
    let ld = 0.048;
    let share = ((l - ld) / (lg - ld)).clamp(0.0, 1.0);
    (std::array::from_fn(|i| c[i] + (dark[i] - c[i]) * grey), share * grey)
}

/// What decides a ribbon's colour.
pub(super) struct Ink {
    pub(super) grey: f32,
    pub(super) age: f32,
    pub(super) fair: f32,
    /// Cropped: neighbouring locks are about as grey as one another (they were pale tiles on a darker ground).
    pub(super) even: bool,
}

impl Ink {
    /// Grey comes first at the temples, last on the back of the head.
    fn share(&self, q: Vec3, u: f32) -> f32 {
        if self.grey <= 0.0 {
            return if self.age > 40.0 { 0.02 } else { 0.0 };
        }
        let temple = sstep(0.4, 0.75, q.x.abs()) * sstep(0.2, 0.7, q.z);
        let front = sstep(0.9, 1.3, q.z);
        (self.grey + (0.22 * temple + 0.10 * front - 0.08 + (u - 0.5) * if self.even { 0.08 } else { 0.25 }) * (1.0 - (2.0 * self.grey - 1.0).powi(2))).clamp(0.0, 1.0)
    }
}

/// Half the width of a parting, on the neutral head (0.1 is a centimetre).
const PARTING: f32 = 0.013;

/// The part of a polygon whose corners' number, times `sign`, is not below `least`.
fn clip(p: &[(Vec3, f32)], least: f32, sign: f32) -> Vec<(Vec3, f32)> {
    let mut out = Vec::with_capacity(p.len() + 1);
    for (i, &(a, fa)) in p.iter().enumerate() {
        let (c, fc) = p[(i + 1) % p.len()];
        let (da, dc) = (fa * sign - least, fc * sign - least);
        if da >= 0.0 {
            out.push((a, fa));
        }
        if (da > 0.0 && dc < 0.0) || (da < 0.0 && dc > 0.0) {
            let k = da / (da - dc);
            out.push((a.lerp(c, k), fa + (fc - fa) * k));
        }
    }
    out
}

/// The scalp's own skin a millimetre up, covered in dense short hair that thins out at the hairline.
fn cap(h: &Head, sink: &mut Sink, ink: &Ink, detail: &str) {
    let (coarse, hero) = (detail == "crowd", detail == "hero");
    let p = pack();
    let b = h.ward.body;
    let tl = strands::cap();
    // (over the skin's own finer mesh, under every ribbon)
    let up = if coarse { 0.0005 } else if hero { 0.0013 } else { 0.0009 } * h.k;
    let parted = matches!(h.style, "long" | "bob");
    let short = matches!(h.style, "buzz" | "fade") || h.faded;
    let tied = matches!(h.style, "ponytail" | "bun");
    // (cropped hair stands on an even shade right to its edge: bare skin between the last hairs makes a fringe of them)
    // (thinning out over a centimetre or two)
    // (drawn back tight, the hairs themselves are its edge)
    let front: f32 = if tied { 3.0 } else if parted { 3.2 } else if h.style == "curly" { 2.0 } else { 1.8 };
    let grows = |i: usize| scalp(p.base[i], h.me.back, h.me.line);
    // (and under fair locks as light as they are: on a duller ground each was a spot)
    // (one number for all of it: whole numbers that differ from corner to corner would run through the atlas)
    // (grey hair is as light at its roots as anywhere)
    let tg = tag(if matches!(h.style, "long" | "bob" | "curly") { 0.36 + 0.16 * ink.grey } else if ink.even { 0.5 + 0.36 * ink.fair } else { 0.5 }, ink.share(Vec3::new(0.0, 8.4, 0.0), 0.5), 0.5);
    // how far a place is from the parting, which is no ruled line
    let off_parting = |q: Vec3| q.x - h.me.part - 0.010 * (q.z * 13.0 + h.me.line[2] * 9.0).sin() - 0.006 * (q.z * 31.0 + q.y * 17.0).sin();
    // a vertex of the cap, `u` across the tile
    let put = |sink: &mut Sink, x: Vec3, n: Vec3, q: Vec3, w: ([u16; 3], [f32; 3]), u: f32| {
        // (hair is fine and sparse for the first centimetre behind the hairline, and cropped hair shows skin everywhere)
        // (nowhere solid: solid cover is lit as hair (pbr.wgsl), the rest as skin with a shade on it, and the change from one
        // to the other was a line across a head with no locks to hide it)
        let most = if h.style == "buzz" { 0.88 } else { 1.0 };
        // (the hair that falls to both sides of a parting starts right at the hairline: no pale notch there)
        let front = if parted { front - 0.8 * sstep(0.16, 0.03, (q.x - h.me.part).abs()) } else { front };
        let mut cover = scalp(q, h.me.back, h.me.line).powf(if q.z > 0.4 { front - (front - 1.2).max(0.0) * (h.me.back * 2.0).clamp(0.0, 1.0) } else { 1.4 }) * most;
        if short {
            // (dark hair over light skin is half as dark to the eye when it covers three quarters: by its cover alone it would
            // stay thin to the last and then be a black cap)
            let g = scalp(q, h.me.back, h.me.line);
            // (a hairline that has not gone back is dense within a centimetre: thinning over three is a smear of soot)
            // (but not along one line: a few millimetres sooner here and later there. In waves of three corners of the mesh or
            // more: shorter ones came out as notches the size of its triangles. The hairs themselves break up the edge)
            let own = 0.03 * (q.x * 47.0 + q.z * 23.0 + h.me.line[1] * 9.0).sin();
            let g = (g + own * sstep(0.02, 0.2, g) * sstep(0.95, 0.5, g)).clamp(0.0, 1.0);
            let soon = sstep(0.0, 0.86 + 0.10 * (h.me.back * 2.0).clamp(0.0, 1.0), g);
            cover = cover.max((1.0 - (1.0 - g).powf(1.5)).max(soon * 0.94) * sstep(0.0, 0.62, g) * 0.96 * most * sstep(0.2, 0.5, q.z));
            cover *= h.taper(q);
        }
        if parted {
            // the scalp shows a little along the parting
            // (a line of a millimetre or two, here more and there less, that is lost in the thin hair of the hairline)
            let open = 0.21 + 0.12 * (q.z * 23.0 + h.me.line[1] * 7.0).sin();
            cover *= 1.0 - open * sstep(PARTING, 0.0, off_parting(q).abs()) * sstep(0.0, 0.3, q.z) * sstep(0.45, 0.95, scalp(q, h.me.back, h.me.line));
        }
        // (as high at its thin edge: where it dips into the curve of the skin it ends in a line)
        sink.p.pos.push(x + n * (up * (0.92 + 0.08 * cover)));
        sink.p.nrm.push(n);
        sink.p.uv.push([tl.u[0] + (tl.u[1] - tl.u[0]) * u + tg[0], tl.v[0] + (tl.v[1] - tl.v[0]) * (0.02 + 0.93 * cover) + tg[1]]);
        sink.p.refs.push(w.0);
        sink.p.ref_w.push(w.1);
        // (with the skin it lies on: the back of a head goes partly with the neck, and in a bowed head hair that went with the
        // head alone sank into it, up to the ears)
        sink.p.weights.push(bound_weight(h.ward.w, &w.0, &w.1));
        // (bare skin at its edge lies in no shade of the hair's)
        sink.p.occl.push(1.0 + (if short { 0.66 } else if matches!(h.style, "long" | "bob" | "curly") { 0.40 } else { 0.78 } - 1.0) * if parted { cover * cover } else { cover });
        sink.p.pos.len() as u32 - 1
    };
    let mut deep = std::collections::HashMap::new();
    for t in &p.skin_tri {
        let t = t.map(|i| i as usize);
        if t.iter().any(|&i| p.base[i].y < 6.5) || t.iter().all(|&i| is_ear(p.base[i])) {
            continue;
        }
        // (the skin's triangles are wider than a corner of the hairline: one whose corners are bare may have hair within)
        let inner = |a: f32, b: f32| scalp(p.base[t[0]] * a + p.base[t[1]] * b + p.base[t[2]] * (1.0 - a - b), h.me.back, h.me.line);
        let bare = t.iter().all(|&i| grows(i) < 0.01) && (coarse || [(0.34, 0.33), (0.5, 0.5), (0.5, 0.0), (0.0, 0.5), (0.67, 0.33), (0.33, 0.67), (0.67, 0.0), (0.33, 0.0), (0.0, 0.67), (0.0, 0.33)].iter().all(|&(a, b)| inner(a, b) < 0.01));
        if bare {
            continue;
        }
        let whole = t.iter().all(|&i| grows(i) > 0.97) && !(parted && t.iter().any(|&i| (p.base[i].x - h.me.part).abs() < 0.2 && p.base[i].z > 0.0));
        // (the skin of a hero is divided and curved: a flat triangle over it would let it through)
        if whole && !hero || coarse {
            // (as slowly across the tile as the finer mesh beside it: drawn from anywhere in the tile to anywhere, the
            // hairs were too fine for a pixel and the crown was one black sheet, with the edge of these triangles)
            let v = t.map(|i| *deep.entry(i).or_insert_with(|| put(sink, b.v[i], h.ward.nrm[i], p.base[i], ([i as u16; 3], [1.0, 0.0, 0.0]), 0.5 + 0.44 * ((p.base[i].x + p.base[i].z * 0.6) * 1.8).sin())));
            sink.p.tris.push(v);
            continue;
        }
        // near its edge the hairline is finer than the scalp's mesh: each triangle in nine
        const CUTS: usize = 3;
        // (and a parting is a line a millimetre or two wide: between corners further apart it is a smear, so the mesh is
        // cut along it and along both its sides)
        let (lo, hi) = t.iter().fold((f32::MAX, f32::MIN), |a, &i| (a.0.min(p.base[i].x), a.1.max(p.base[i].x)));
        let fine = parted && lo < h.me.part + 0.03 && hi > h.me.part - 0.03 && t.iter().any(|&i| p.base[i].z > 0.0) && t.iter().all(|&i| grows(i) > 0.01);
        let mid = (p.base[t[0]] + p.base[t[1]] + p.base[t[2]]) / 3.0;
        // (a few millimetres of the tile to each, wherever it falls)
        let u0 = (mid.x * 37.7 + mid.z * 23.3).sin() * 0.25 + 0.5;
        // (and it runs along the hairline, so that its columns, which are drawn as single hairs, cross it (`cap_hairs`, pbr.wgsl):
        // in one direction for the whole head they ran along it behind the ears, as wavy lines)
        let along = {
            let q = t.map(|i| p.base[i]);
            let far = q.map(|q| scalp(q, h.me.back, h.me.line) * if short { h.taper(q) } else { 1.0 });
            let n = (q[1] - q[0]).cross(q[2] - q[0]);
            // (in a triangle's plane, the way in which the hair grows no denser)
            let level = (q[2] - q[1]) * far[0] + (q[0] - q[2]) * far[1] + (q[1] - q[0]) * far[2];
            let side = Vec3::Y.cross(n).normalize_or(Vec3::X);
            let way = level.normalize_or(side);
            // (one way round for all of them)
            if way.dot(side) < 0.0 { -way } else { way }
        };
        let mut id = [[u32::MAX; CUTS + 1]; CUTS + 1];
        // a corner of the finer mesh, `w` of the way to each corner of the triangle
        let mix = |w: Vec3, f: &dyn Fn(usize) -> Vec3| (0..3).map(|k| f(t[k]) * w[k]).sum::<Vec3>();
        let corner = |sink: &mut Sink, w: Vec3| {
            let (x, n) = (mix(w, &|i| b.v[i]), mix(w, &|i| h.ward.nrm[i]).normalize_or(Vec3::Y));
            let on = (0..3).map(|k| (x - h.ward.nrm[t[k]] * (x - b.v[t[k]]).dot(h.ward.nrm[t[k]])) * w[k]).sum::<Vec3>();
            let q = mix(w, &|i| p.base[i]);
            let u = (u0 + (q - mid).dot(along) * 0.8).clamp(0.03, 0.97);
            // (outwards only: in a hollow, as between the ear and the sideburn, it would be under the skin, whose triangles are flat)
            let on = if (on - x).dot(n) > 0.0 { on } else { x };
            put(sink, x.lerp(on, 0.7), n, q, (t.map(|i| i as u16), w.to_array()), u)
        };
        let at = |i: usize, j: usize| Vec3::new(i as f32, j as f32, (CUTS - i - j) as f32) / CUTS as f32;
        let off = |w: Vec3| off_parting(mix(w, &|i| p.base[i]));
        let mut piece = |sink: &mut Sink, c: [(usize, usize); 3]| {
            let w = c.map(|(i, j)| at(i, j));
            let far = w.map(off);
            // (a piece with nothing at any corner is not seen: it is left out, with the corners only it has)
            if w.iter().all(|w| scalp(mix(*w, &|i| p.base[i]), h.me.back, h.me.line) < 1e-4) {
                return;
            }
            if !fine || far.iter().all(|&f| f > PARTING) || far.iter().all(|&f| f < -PARTING) {
                for (&(i, j), &w) in c.iter().zip(&w) {
                    if id[i][j] == u32::MAX {
                        id[i][j] = corner(sink, w);
                    }
                }
                sink.p.tris.push(c.map(|(i, j)| id[i][j]));
                return;
            }
            // strip by strip across the parting
            for (lo, hi) in [(f32::MIN, -PARTING), (-PARTING, 0.0), (0.0, PARTING), (PARTING, f32::MAX)] {
                let one = clip(&clip(&w.map(|w| (w, off(w))), lo, 1.0), -hi, -1.0);
                if one.len() < 3 {
                    continue;
                }
                let v: Vec<u32> = one.iter().map(|(w, _)| corner(sink, *w)).collect();
                for k in 1..v.len() - 1 {
                    sink.p.tris.push([v[0], v[k], v[k + 1]]);
                }
            }
        };
        for i in 0..CUTS {
            for j in 0..CUTS - i {
                piece(sink, [(i, j), (i + 1, j), (i, j + 1)]);
                if i + j + 1 < CUTS {
                    piece(sink, [(i + 1, j), (i + 1, j + 1), (i, j + 1)]);
                }
            }
        }
    }
}

/// Very short hair: small cards, each a patch of hairs, lying at a low angle along the flow.
fn cropped(h: &Head, sink: &mut Sink, rng: &mut Rng, d: &Detail, ink: &Ink, n: usize) {
    let fade = h.style != "buzz";
    let all = roots(h.ward, (n as f32 * if d.n < 0.5 { 0.15 } else { d.n.max(1.9) * (1.0 + 0.3 * h.me.back.clamp(0.0, 1.0)) }) as usize, rng, |q| q.y > 6.5, |q| h.near(scalp(q, h.me.back, h.me.line)));
    // (under the locks of a fair head they lie low and are hairs, not nap: smooth as felt, they had swallowed most of the locks,
    // and the ends that came through were spots)
    let seen = h.style == "short" && ink.fair > 0.3;
    for (i, r) in all.iter().enumerate() {
        let (u, u2) = (rng.f(), rng.f());
        let c = h.comb(r.q, u2, u);
        let bend = Vec3::new(rng.normal(0.22), rng.normal(0.14), rng.normal(0.22));
        let thin = h.taper(r.q);
        let len = c.len * (0.7 + 0.3 * r.grow) * (0.45 + 0.55 * thin);
        // (one by one, and small at first: a line where they all begin, or that their
        // tips all reach, is the edge of a piece of felt)
        let begin = if fade { 0.20 } else { 0.34 } + 0.46 * (h.me.back * 2.0).clamp(0.0, 1.0);
        // (nor do they all begin at one height: the edge is a scatter)
        // (by where a patch ends, not where it is rooted: combed forward, dense ones were a dark block with an edge of its own
        // before the even shade had come to anything)
        let lies = Comb { len: (len * 1.3 + 0.0065 * h.k).min(0.021 * h.k), lift: c.lift * 0.18, high: c.high * if seen { 0.2 } else { 0.6 }, ..c };
        let tip = h.grow(r, &lies, bend * 0.6).last().and_then(|p| h.around.at(*p)).map_or(r.grow, |x| scalp(x.q, h.me.back, h.me.line));
        // (none that reaches past the even shade: it lay on the forehead by itself)
        if !fade && r.grow.min(tip) < 0.06 + 0.30 * u2 * u {
            continue;
        }
        let dense = sstep(begin - 0.06, begin + 0.56, r.grow.min(tip) + 0.22 * (u2 - 0.5)) * thin * thin;
        let sparse = dense < 0.42 + 0.56 * ((i as f32 * 0.618_034).fract());
        let small = if sparse { 1.0 } else { 0.35 + 0.65 * dense };
        // (flat: a patch whose tip stands off the head throws a shade on the next one, and its outline shows)
        let line = h.grow(r, &Comb { len: lies.len * small, ..lies }, bend * 0.6);
        let line = even(&line, if d.n < 1.0 { 2 } else { 3 });
        let face: Vec<Vec3> = line.iter().map(|p| h.out_of(*p).0).collect();
        let lit = line.iter().zip(&face).map(|(p, n)| h.outward(*p, *n)).collect();
        // (a patch of nap is as long as it is wide, whatever its hairs: they are a third of it)
        let w = 0.0155 * h.k * if d.n < 0.5 { 2.2 } else { 0.88 } * (0.8 + 0.5 * u) * small;
        let coil = h.me.coil > 0.5;
        // (where it thins out over some way they are a few hairs each, over the cap's even shade: patches of nap apart
        // from one another are spots)
        let rib = Ribbon {
            line,
            face,
            // (a patch lit by its own lean is a tile: they are parts of one short nap)
            lit,
            shard: 0.08,
            wide: [w, w, w * 0.9],
            tile: if sparse { strands::crop(if dense > 0.35 && u > 0.4 { 1 } else { 2 + (u2 * 2.0) as usize }) } else if (dense < 0.80 + 0.19 * u || !fade || seen) && d.n > 0.5 { strands::crop((u2 * 2.0) as usize) } else if coil { strands::coil((u2 * 2.0) as usize) } else { strands::nap() },
            // (nor has it a colour of its own: neighbours that differ are scales)
            tag: tag(0.47 + if seen { 0.25 * ink.fair } else { 0.0 }, ink.share(r.q, 0.5), 0.5),
            occl: if fade { [0.78; 2] } else { [0.88; 2] },
            round: 0.0,
        };
        let (refs, w, on) = (r.refs, r.w, bound_weight(h.ward.w, &r.refs, &r.w));
        sink.lay(&rib, |_, _| (refs, w, on));
    }
}

/// The short fine hairs of the hairline, where hair is drawn back from it.
fn wisps(h: &Head, sink: &mut Sink, rng: &mut Rng, d: &Detail, ink: &Ink, n: f32) {
    let drawn = matches!(h.style, "long" | "bob" | "curly" | "ponytail" | "bun");
    let parted = matches!(h.style, "long" | "bob");
    let edge = |q: Vec3| {
        let g = scalp(q, h.me.back, h.me.line);
        // (at the temples skin shows between hair and brow: a few by themselves there are flecks of paint)
        // (hardly any far out where a hairline has receded: they would stand on the forehead by themselves)
        // (nor any before drawn-back hair by themselves: those looked like scratches on the forehead)
        // (and hairs a few millimetres long before a cropped head are specks of dirt)
        // (beside the brow ends none at all)
        if parted && q.x.abs() > 0.44 && q.y < 7.72 || g > 0.75 || g < if parted { 0.16 + 0.34 * sstep(0.36, 0.50, q.x.abs()) } else if drawn { 0.12 } else if matches!(h.style, "buzz" | "fade") { 0.42 } else { 0.40 } { 0.0 } else { h.near(g) }
    };
    for r in roots(h.ward, (n * d.n) as usize, rng, |q| q.y > 6.5, edge) {
        let u = [rng.f(), rng.f(), rng.f()];
        let bend = Vec3::new(rng.normal(0.25), rng.normal(0.15), rng.normal(0.25)) * if parted { 0.5 } else { 1.0 };
        let c = if parted {
            // (they lie the way the hair behind them is combed and run in under it: across it they were pencil strokes)
            Comb { len: (0.016 + 0.030 * u[0]) * h.k, lift: 0.05 + 0.08 * u[1], high: 0.0010, hug: 0.7, curl: 0.0, ..h.comb(r.q, 0.0, u[1]) }
        } else {
            Comb { len: if h.style == "buzz" { 0.002 + 0.0015 * u[0] } else if matches!(h.style, "afro" | "fade") { 0.004 + 0.003 * u[0] } else if drawn { 0.008 + 0.016 * u[0] * u[0] } else { 0.005 + 0.007 * u[0] * u[0] } * h.k, cut: f32::MIN, lift: 0.06 + 0.12 * u[1], high: 0.0012, hold: 0.05, stiff: 0.6, hug: 0.6, curl: 0.0, pitch: 0.05, clump: 0.0 }
        };
        // (a centimetre of hair before a cropped head needs no bend)
        let line = even(&h.grow(&r, &c, bend), if h.style == "curly" { 4 } else if parted { 4 } else if drawn { 3 } else { 2 });
        let face = line.iter().map(|p| h.out_of(*p).0).collect();
        let w = if parted { 0.0036 } else { 0.0065 } * h.k * d.wide.sqrt();
        let rib = Ribbon { line, face, lit: vec![], shard: 1.0, wide: [w; 3], tile: if parted { strands::stray((u[2] * 8.0) as usize) } else { strands::crop(2 + (u[2] < 0.4) as usize) }, tag: tag(if parted { 0.70 } else { 0.5 } + 0.2 * u[1], ink.share(r.q, u[0]), u[2]), occl: [0.8, 0.9], round: 0.1 };
        let (refs, w, on) = (r.refs, r.w, bound_weight(h.ward.w, &r.refs, &r.w));
        sink.lay(&rib, |_, _| (refs, w, on));
    }
}

/// Combed hair: locks and the ribbons in them, layer over layer.
fn locks(h: &Head, sink: &mut Sink, rng: &mut Rng, d: &Detail, ink: &Ink) {
    let m = &h.me;
    let long = matches!(h.style, "long" | "bob");
    let up = matches!(h.style, "ponytail" | "bun");
    let curly = h.style == "curly";
    // --- how many, how wide, in what layers
    let lay = |n: usize, lo: f32, hi: f32, wide: f32, kind: u8, occl: [f32; 2], roll: f32| Layer { n, lo, hi, wide, kind, occl, roll };
    let layers: Vec<Layer> = match h.style {
        "long" => vec![lay(150, 0.0, 0.25, 17.0, 0, [0.46, 0.66], 0.08), lay(214, 0.3, 0.75, 13.6, 0, [0.60, 0.88], 0.12), lay(204, 0.75, 1.0, 9.3, 1, [0.68, 0.96], 0.18), lay(62, 0.8, 1.2, 8.0, 2, [0.7, 1.0], 0.35)],
        "bob" => vec![lay(190, 0.0, 0.25, 16.0, 0, [0.42, 0.62], 0.08), lay(335, 0.3, 0.75, 12.0, 0, [0.56, 0.87], 0.12), lay(280, 0.75, 1.0, 8.0, 1, [0.66, 0.96], 0.18), lay(70, 0.8, 1.1, 8.0, 2, [0.7, 1.0], 0.22)],
        // (many narrow locks: at a finger's width each was a band of one colour, twisted like rope, and lay on the brow as
        // black tiles)
        "curly" => vec![lay(145, 0.0, 0.3, 11.0, 3, [0.25, 0.5], 0.3), lay(285, 0.3, 1.0, 8.4, 3, [0.4, 0.95], 0.45), lay(115, 0.8, 1.25, 7.0, 4, [0.6, 1.0], 0.8)],
        "ponytail" | "bun" => vec![lay(254, 0.0, 0.5, 11.8, 0, [0.6, 0.6], 0.1), lay(252, 0.5, 1.0, 8.6, 1, [0.8, 0.8], 0.2), lay(70, 1.0, 2.0, 7.0, 2, [0.9, 1.0], 0.7)],
        "fade" => vec![lay(348, 0.0, 0.5, 8.0, 0, [0.6, 0.8], 0.3), lay(348, 0.5, 1.0, 7.0, 1, [0.72, 1.0], 0.4), lay(60, 0.9, 1.3, 7.0, 2, [0.7, 1.0], 1.0)],
        _ => vec![lay(316, 0.0, 0.4, 10.7, 0, [0.70, 0.80], 0.2), lay(430, 0.4, 1.0, 9.0, 1, [0.80, 1.0], 0.35), lay(105, 0.8, 1.35, 7.0, 2, [0.7, 1.0], 1.0)],
    };
    let guides_n = ((if long { 130.0 } else if curly { 190.0 } else { 260.0 }) * d.n.powf(0.6)) as usize;
    let top_only = h.style == "fade";
    // (no locks in the thin of the hairline: one by itself there is a dash on bare skin. What grows there is wisps)
    // (combed away from the face or from a parting, nothing lies over the roots there but the hair that is rooted there:
    // so many more of them, or the cap shows as a smooth band)
    let from = if up { 0.2 } else { 0.3 };
    let grow = |q: Vec3| {
        let g = scalp(q, m.back, m.line);
        let edge = if (long || up) && q.z > 0.3 { sstep(1.0, 0.8, g) } else { 0.0 };
        let part = if long && q.z > 0.0 { sstep(0.16, 0.05, (q.x - m.part).abs()) } else { 0.0 };
        // (at the temple a lock's blunt root is a dark notch on the skin: they start further in, behind the fine hairs)
        let from = from + if long { 0.38 * sstep(0.38, 0.52, q.x.abs()) * sstep(0.25, 0.45, q.z) } else { 0.0 };
        ((g - from) / (1.0 - from)).max(0.0) * (1.0 + 2.0 * edge.max(part)) * if top_only { sstep(7.72, 7.98, q.y) } else { 1.0 }
    };
    // --- the locks' own lines
    struct Guide {
        r: Root,
        line: Vec<Vec3>,
        bend: Vec3,
        phase: f32,
        tone: f32,
        u: f32,
    }
    let seeds = roots(h.ward, guides_n, rng, |q| q.y > 6.5, grow);
    let guides: Vec<Guide> = {
        use rayon::prelude::*;
        let own: Vec<(Vec3, f32, f32, f32)> = seeds.iter().map(|_| (Vec3::new(rng.normal(0.16), rng.normal(0.06), rng.normal(0.16)) * if up { 0.15 } else if long { 0.45 } else { 1.0 }, rng.f() * 6.283, rng.f(), rng.f())).collect();
        seeds.par_iter().zip(own).map(|(r, (bend, phase, tone, u))| Guide { r: *r, line: if up { h.gathered(r, 0.004) } else { h.grow(r, &h.comb(r.q, 0.6, u), bend) }, bend, phase, tone, u }).collect()
    };
    if guides.is_empty() {
        return;
    }
    // --- the ribbons
    struct Job {
        r: Root,
        g: usize,
        layer: f32,
        u: [f32; 4],
        l: usize,
        side: Vec3,
    }
    let mut jobs: Vec<Job> = vec![];
    for (l, x) in layers.iter().enumerate() {
        let n = (x.n as f32 * d.n) as usize;
        for r in roots(h.ward, n, rng, |q| q.y > 6.5, grow) {
            // (a lock never reaches over the parting)
            let same = |g: &Guide| !long && !up || (g.r.q.x - m.part) * (r.q.x - m.part) >= 0.0;
            let g = (0..guides.len()).min_by(|&a, &b| {
                let f = |g: &Guide| (g.r.q - r.q).length_squared() + if same(g) { 0.0 } else { 4.0 };
                f(&guides[a]).total_cmp(&f(&guides[b]))
            });
            jobs.push(Job { r, g: g.unwrap_or(0), layer: x.lo + (x.hi - x.lo) * rng.f(), u: [rng.f(), rng.f(), rng.f(), rng.f()], l, side: Vec3::new(rng.normal(1.0), rng.normal(1.0), rng.normal(1.0)) });
        }
    }
    let ribbons: Vec<(Ribbon, Root, usize)> = {
        use rayon::prelude::*;
        jobs.par_iter()
            .map(|j| {
                let (g, x) = (&guides[j.g], &layers[j.l]);
                let loose = matches!(x.kind, 2 | 4);
                let c = h.comb(j.r.q, j.layer, 0.6 * g.u + 0.4 * j.u[0]);
                let bend = g.bend + j.side * if loose { 0.10 } else if matches!(h.style, "short" | "fade") { 0.07 } else { 0.02 } * if up { 0.4 } else { 1.0 };
                let mut raw = if up { h.gathered(&j.r, (0.0018 + 0.0045 * j.layer) * h.k) } else { h.grow(&j.r, &c, bend) };
                // (each strand of a short cut ends where it will: ending together, the locks over a brow were black teeth cut
                // out of paper)
                let ragged = h.style == "short" && !h.man;
                if ragged {
                    let own = (j.u[0] * 31.7).fract();
                    raw.truncate(((raw.len() as f32 * (1.0 - 0.38 * own * own)) as usize).max(3));
                }
                let run: f32 = raw.windows(2).map(|w| (w[1] - w[0]).length()).sum();
                // (a fringe goes round the bend of the brow: in long pieces its locks cut through one another there)
                let seg = if long && m.in_fringe(j.r.q) { 0.0175 } else if curly { 0.0092 } else if h.style == "bob" { 0.021 } else if long { 0.030 - 0.004 * m.wave } else if up { 0.020 } else { 0.014 } * h.k;
                let rows = ((run / seg * d.rows * if j.l == 0 { 0.7 } else { 1.0 }) as usize).clamp(3, 14) + 1;
                // (the skull is roundest at the hairline, where the hair lies closest to it)
                let pow = if long || up { 1.35 } else { 1.1 };
                let mut line = spaced(&raw, rows, pow);
                let lead = spaced(&g.line, rows, pow);
                // the lock draws together
                let clump = c.clump * if loose { 0.35 } else { 1.0 } * if up { 0.0 } else { 1.0 };
                let spread = (0.0035 + 0.004 * j.layer) * h.k;
                for (i, p) in line.iter_mut().enumerate() {
                    let t = i as f32 / (rows - 1) as f32;
                    let k = clump * t.powf(1.3) * 0.9;
                    let mut to = lead[i] + j.side * spread;
                    // (locks of a cut line end level, whatever their guide does)
                    if long {
                        to.y = p.y + (to.y - p.y) * 0.25;
                    }
                    *p = p.lerp(to, k);
                }
                // curls and waves: the whole lock turns together
                let radius = c.curl * h.k * if loose { 1.35 } else { 1.0 };
                if radius > 2e-4 {
                    let ph = g.phase + (j.u[1] - 0.5) * if loose { 3.0 } else if long { 1.8 } else { 0.9 };
                    let at = line.clone();
                    let mut s = 0.0;
                    for i in 1..rows {
                        s += (at[i] - at[i - 1]).length();
                        let along = (at[(i + 1).min(rows - 1)] - at[i - 1]).normalize_or(Vec3::NEG_Y);
                        let a = along.cross(if along.y.abs() > 0.9 { Vec3::X } else { Vec3::Y }).normalize_or(Vec3::X);
                        let bb = along.cross(a);
                        let ramp = sstep(0.0, if curly { 0.03 } else { 0.12 } * h.k, s);
                        let th = s / c.pitch * 6.283 + ph;
                        line[i] += (a * th.cos() + bb * th.sin()) * (radius * ramp);
                    }
                }
                // and out of the body again
                let mut face = Vec::with_capacity(rows);
                // (between two rows a ribbon is straight and the head is round: so much higher the rows, or the cap
                // would show through the middle of every one)
                let chord = run / (rows - 1) as f32;
                let sag = 0.0010 * h.k + chord * chord / (8.0 * 0.085 * h.k);
                let roll = (j.u[2] - 0.5) * 2.0 * x.roll * if long && m.in_fringe(j.r.q) { 0.3 } else { 1.0 };
                let free = line.clone();
                let clear = if h.man && h.style == "short" { 0.0009 * h.k * ink.fair } else { 0.0 };
                for (i, p) in line.iter_mut().enumerate() {
                    if i > 0 {
                        if let Some(hit) = h.around.at(*p) {
                            // (each layer of long hair keeps its own distance over the shoulders: all at one they cut through
                            // one another there, and every ribbon comes and goes in patches)
                            let gap = if p.y < sink_chin(h) { 0.003 + if long { 0.014 } else { 0.004 } * j.layer } else if long { sag + (0.0006 + 0.0052 * j.layer) * h.k } else { sag + 0.5 * c.high.min(0.004) + clear * (0.6 + 1.2 * j.layer) };
                            if hit.d < gap {
                                *p += hit.n * (gap - hit.d).min(if long { 0.020 } else { 0.012 });
                            }
                            if h.hat && hit.hat > 0.0 && hit.q.y > 7.0 {
                                *p -= hit.n * (hit.d - (hit.hat - 0.004).max(0.001)).max(0.0);
                            }
                        }
                        *p = h.around.off_ears(*p, 0.001);
                    }
                    let (n, _, _) = h.out_of(*p);
                    face.push(h.outward(*p, n));
                }
                // (hairs lie across a parting here and there, and none begin on a line beside it)
                if long && j.r.q.z > 0.0 && (j.r.q.x - m.part).abs() < 0.22 {
                    let back = (line[0] - line[1]).normalize_or_zero();
                    line[0] += (back - j.r.n * back.dot(j.r.n)) * (0.014 * j.u[3] * (1.0 - h.first(j.r.q)) * h.k);
                }
                if long {
                    // (it leads up to a shoulder or a collar and off it again: one row lifted alone is a kink)
                    let mut up: Vec<Vec3> = line.iter().zip(&free).map(|(a, b)| *a - *b).collect();
                    for i in (2..rows).chain((1..rows - 1).rev()) {
                        for k in [i - 1, (i + 1).min(rows - 1)] {
                            let want = up[k].length() - 0.30 * (free[k] - free[i]).length();
                            if want > up[i].length() {
                                up[i] = up[k].normalize_or_zero() * want;
                            }
                        }
                    }
                    for i in (1..rows).filter(|&i| free[i].y < sink_chin(h) + 0.03 * h.k) {
                        line[i] = free[i] + up[i];
                    }
                    // (evenly bent over whatever it lies on: a row that jumps shows as a facet)
                    for _ in 0..2 {
                        let (l, f) = (line.clone(), face.clone());
                        for i in 1..rows - 1 {
                            line[i] = l[i].lerp((l[i - 1] + l[i + 1]) * 0.5, 0.4);
                            face[i] = (f[i - 1] + f[i] * 2.0 + f[i + 1]).normalize_or(f[i]);
                        }
                        face[rows - 1] = (f[rows - 1] + f[rows - 2]).normalize_or(f[rows - 1]);
                    }
                    // (which draws it in over the round of the brow: out of the skin again, a turned ribbon's edge too,
                    // or it comes and goes there in dashes)
                    // (over bare skin alone, and each layer over the one before: on the crown the layers have their places)
                    let edge = sag + (roll.abs() * x.wide * 0.0005 + 0.0008 * j.layer) * h.k;
                    for p in line.iter_mut().skip(1).filter(|p| p.y >= sink_chin(h)) {
                        if let Some(hit) = h.around.at(*p)
                            && hit.d < edge
                            && scalp(hit.q, m.back, m.line) < 0.25
                        {
                            *p += hit.n * (edge - hit.d).min(0.008);
                        }
                    }
                }
                // (nor may it dip under the cap between two rows, which it does where the skull is round and its triangles are
                // flat: it would come and go in torn patches)
                if long || up {
                    for i in 0..rows - 1 {
                        let least = (0.0015 + 0.0010 * j.layer) * h.k;
                        let short = [0.25, 0.5, 0.75].iter().filter_map(|&t| h.around.at(line[i].lerp(line[i + 1], t)).filter(|x| x.q.y > 7.3).map(|x| (least - x.d, x.n))).max_by(|a, b| a.0.total_cmp(&b.0));
                        if let Some((s, n)) = short.filter(|x| x.0 > 0.0) {
                            line[i + 1] += n * (s * 1.5).min(0.006);
                            if i > 0 {
                                line[i] += n * (s * 0.7).min(0.003);
                            }
                        }
                    }
                }
                // (the locks of a fringe lie on one another, each at its own height all the way: crossing, they show in patches)
                if long && m.in_fringe(j.r.q) {
                    let own = sag + (0.0012 + 0.0075 * j.layer / 1.2 + 0.0010 * j.u[2]) * h.k;
                    for (i, p) in line.iter_mut().enumerate().skip(1) {
                        if let Some(hit) = h.around.at(*p) {
                            *p += hit.n * (own - hit.d) * if i == 1 { 0.7 } else { 1.0 };
                            face[i] = face[i].lerp(hit.n, 0.7).normalize_or(hit.n);
                        }
                    }
                }
                let lit = face.clone();
                // turned a little about its own length, more towards the tip
                for i in 0..rows {
                    let along = (line[(i + 1).min(rows - 1)] - line[i.saturating_sub(1)]).normalize_or(Vec3::NEG_Y);
                    let t = i as f32 / (rows - 1) as f32;
                    face[i] = glam::Quat::from_axis_angle(along, roll * (0.25 + 0.75 * t)) * face[i];
                }
                let w = x.wide * 0.001 * h.k * d.wide * (0.75 + 0.5 * j.u[3]) * (0.55 + 0.45 * j.r.grow) * if h.man && !up { 0.92 } else { 1.0 };
                // (a fringe is many narrow locks: broad ones are strips of felt)
                let w = w * if long && m.in_fringe(j.r.q) { 0.66 } else { 1.0 };
                // (the ends of fair locks show, each by itself: narrow ones that run out in a point, or they are petals)
                let fair = if matches!(h.style, "short" | "fade") { ink.fair } else { 0.0 };
                let w = w * (1.0 - 0.28 * fair);
                let k = (j.u[1] * 97.0) as usize;
                let wavy = (long && m.wave > 0.55) || curly;
                let tile = match x.kind {
                    // (cropped hair begins with a few hairs at a time: a full lock's root is a block at the hairline)
                    0 | 1 if matches!(h.style, "short" | "fade") && h.man && j.r.grow < 0.30 + 0.4 * j.u[0] => strands::crop(if j.r.grow < 0.25 { 2 } else { 0 } + k % 2),
                    // (the first row of long hair: strands with the skin between them, no blunt roots)
                    0 | 1 if long && j.r.grow < 0.50 + 0.25 * j.u[0] && j.r.q.z > 0.4 => strands::stray(k),
                    0 | 3 if j.r.grow < 0.6 => strands::thin(k),
                    0 | 1 if matches!(h.style, "short" | "fade") && h.man && k % 3 == 0 => strands::crop(k % 2),
                    0 | 3 if wavy => strands::wavy(k),
                    0 | 3 => strands::full(k),
                    1 if wavy && k % 2 == 0 => strands::wavy(k),
                    1 => strands::thin(k),
                    _ if wavy => strands::wavy_stray(),
                    _ => strands::stray(k),
                };
                let calm = if long || curly || up { 1.0 } else { 0.5 };
                let tone = 0.5 + ((g.tone - 0.5) * 0.22 + (j.u[0] - 0.5) * 0.12) * calm * if long || up { 0.45 } else { 1.0 } + 0.06 * (j.layer - 0.5);
                (Ribbon { line, face, lit, shard: if long || curly { 0.08 } else { 0.25 }, wide: [w * if up { 1.0 } else if long { 0.55 } else { 0.8 }, w, w * if up { 0.45 } else if long { 0.30 } else if ragged { 0.36 } else { 0.62 } * (1.0 - 0.75 * fair)], tile, tag: tag(tone, ink.share(j.r.q, j.u[2]), j.u[3]), occl: x.occl, round: 0.45 }, j.r, j.l)
            })
            .collect()
    };
    // (hair that falls to both sides leaves the brow bare: a lock of its first row that crosses the forehead by itself has
    // a strip of skin behind it)
    let strays = |x: &Ribbon| {
        let low = h.ward.body.marks.eyes[0].y + 0.045 * h.k;
        // (between its rows too: they are three centimetres apart)
        x.line.windows(2).flat_map(|w| [w[0].lerp(w[1], 0.5), w[1]]).skip(1).any(|p| p.y > low && h.around.at(p).is_some_and(|q| q.q.z > 0.75 && q.d < 0.02 && scalp(q.q, m.back, m.line) < 0.08))
    };
    // (short hair combed forward may come down over the brow in company, combed back not at all: a lock or two by themselves there are strokes of black paint)
    let brow: Vec<Option<Vec3>> = ribbons
        .iter()
        .map(|(x, _, _)| if h.style != "short" { None } else { x.line.iter().skip(1).rev().copied().find(|p| h.around.at(*p).is_some_and(|q| q.q.z > 0.45 && q.q.x.abs() < 0.52 && q.d < 0.03 && scalp(q.q, m.back, m.line) < 0.06)) })
        .collect();
    let alone = |i: usize| brow[i].is_some_and(|p| matches!(m.way, 1 | 2) || (brow.iter().flatten().filter(|q| (**q - p).length() < 0.016 * h.k).count() as f32) < 1.0 + 2.0 * d.n);
    for (i, (rib, r, l)) in ribbons.iter().enumerate() {
        if long && r.q.z > 0.5 && !m.in_fringe(r.q) && strays(rib) || alone(i) {
            continue;
        }
        // (in a crowd the lowest layer alone has a back)
        sink.both = !up && (d.n > 0.5 || *l == 0);
        let ward = h.ward;
        let ws: Vec<W> = h.weights(sink, &rib.line);
        sink.lay(rib, |i, _| (r.refs, r.w, ws[i]));
    }
    sink.both = false;
}

/// A few strands of long hair that got away: from the hairline at the temples they fall before the rest of it, over the
/// tail of the brow and the cheek. Without them the hair left the face at one clean edge, like a wig's.
fn loose(h: &Head, sink: &mut Sink, rng: &mut Rng, d: &Detail, ink: &Ink) {
    let m = &h.me;
    let eyes = h.ward.body.marks.eyes[0];
    let from = |q: Vec3| {
        let g = scalp(q, m.back, m.line);
        if q.x.abs() > 0.43 && q.z > 0.45 && g > 0.25 && g < 0.95 && !m.in_fringe(q) { 1.0 } else { 0.0 }
    };
    for r in roots(h.ward, 10, rng, |q| q.y > 7.45, from) {
        let u: [f32; 5] = std::array::from_fn(|_| rng.f());
        let s = r.p.x.signum();
        let len = (0.06 + 0.11 * u[0]) * h.k;
        // (how far it stands off the face, and which way it blows)
        let gap = (0.0014 + 0.0022 * u[1]) * h.k;
        let drift = Vec3::new(s * (0.05 - 0.30 * u[2]), -1.0, -0.05 - 0.25 * u[3]);
        let mut dir = (r.n * 0.15 + Vec3::new(0.0, -0.45, 0.55)).normalize_or(r.n);
        let mut p = r.p + r.n * h.above_cap(&r);
        let mut line = vec![p];
        for i in 0..(len / DS) as usize {
            let t = i as f32 * DS / len;
            // (a slow bend out and in again: hair is never quite straight)
            let sway = Vec3::X * (s * 0.22 * (t * 5.0 + 6.0 * u[4]).sin());
            dir = (dir * 0.80 + (drift + sway).normalize_or(Vec3::NEG_Y) * 0.20).normalize_or(dir);
            let mut x = p + dir * DS;
            // (beside the eye, not before it)
            let level = sstep(0.034, 0.018, (x.y - eyes.y).abs() / h.k);
            x.x += s * ((0.045 * h.k - x.x * s).clamp(0.0, 0.5 * DS)) * level;
            for _ in 0..2 {
                if let Some(q) = h.around.at(x) {
                    if q.d < gap {
                        x += q.n * (gap - q.d).min(1.2 * DS);
                    }
                }
            }
            p = h.around.off_ears(x, 0.002);
            line.push(p);
        }
        let line = even(&line, 7);
        let face: Vec<Vec3> = line.iter().map(|p| h.out_of(*p).0).collect();
        let ws: Vec<W> = h.weights(sink, &line);
        let w = 0.0042 * h.k * d.wide.sqrt();
        let rib = Ribbon { line, face, lit: vec![], shard: 0.3, wide: [w * 0.6, w, w * 0.5], tile: strands::stray((u[3] * 8.0) as usize), tag: tag(0.5 + 0.2 * (u[1] - 0.5), ink.share(r.q, u[2]), u[4]), occl: [0.85, 1.0], round: 0.2 };
        sink.lay(&rib, |i, _| (r.refs, r.w, ws[i]));
    }
}

fn sink_chin(h: &Head) -> f32 {
    h.ward.body.marks.chin_y
}

impl Head<'_> {
    /// Hair drawn back over the skull to the tie.
    fn gathered(&self, r: &Root, high: f32) -> Vec<Vec3> {
        let to = place(self.ward.body, self.tie);
        let out = (to - self.skull).normalize_or(Vec3::NEG_Z);
        let tie = to + out * (0.009 * self.k);
        let mut p = r.p + r.n * self.above_cap(r);
        let mut line = vec![p];
        let mut dir = r.n * 0.2;
        for i in 0..60 {
            let d = tie - p;
            let far = d.length();
            if far < DS * 1.2 {
                break;
            }
            let hit = self.around.at(p);
            let n = hit.map_or(out, |h| h.n);
            let near = sstep(0.034, 0.012, far);
            let want = d - n * (d.dot(n) * (1.0 - near));
            dir = (dir * 0.35 + want.normalize_or(d) * 0.65).normalize_or(d);
            p += dir * DS.min(far);
            if let Some(h) = self.around.at(p) {
                // (behind the ears it lies close, over the back of the head it bulges a little)
                let up = high * sstep(0.0, 3.0, i as f32) + 0.004 * self.me.full * sstep(0.0, 1.0, near) * self.k;
                if near < 0.9 || h.d < up {
                    p += h.n * (up.max(0.001) - h.d) * if h.d < up { 1.0 } else { 0.8 * (1.0 - near) };
                }
            }
            p = self.around.off_ears(p, 0.0005);
            line.push(p);
        }
        line.push(tie);
        line
    }
}

/// What hangs from the tie, or is wound up on it.
fn tail(h: &Head, sink: &mut Sink, rng: &mut Rng, d: &Detail, ink: &Ink) {
    let (k, m) = (h.k, &h.me);
    let to = place(h.ward.body, h.tie);
    let out = (to - h.skull).normalize_or(Vec3::NEG_Z);
    let tie = to + out * (0.009 * k);
    let q = h.tie;
    let side = out.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = side.cross(out);
    let head = sink.head;
    let refs = {
        let v = h.out_of(to).1;
        ([v; 3], [1.0, 0.0, 0.0])
    };
    // (under a scarf it is part of the shape of the head)
    if h.scarf {
        return;
    }
    if h.style == "bun" {
        // strands wound round and over a flattened ball
        let rad = Vec3::new(0.036, 0.033, 0.026) * k * (0.9 + 0.25 * (m.full - 0.8));
        let c = tie + out * (rad.z * 0.55);
        let n = (300.0 * d.n) as usize;
        for i in 0..n {
            let u = [rng.f(), rng.f(), rng.f(), rng.f(), rng.f()];
            let loose = i % 9 == 8;
            let lay = 0.84 + 0.18 * u[0] + if loose { 0.06 } else { 0.0 };
            let (a0, sweep) = (u[1] * 6.283, 1.6 + 1.6 * u[2]);
            let (tilt, lift) = ((u[3] - 0.5) * 0.9, (u[4] - 0.35) * 1.1);
            let rows = ((9.0 * d.rows) as usize).max(4);
            let mut line = vec![];
            let mut face = vec![];
            for j in 0..rows {
                let t = j as f32 / (rows - 1) as f32;
                let a = a0 + sweep * t * m.turn;
                // the winding climbs from the rim to the middle
                let la = lift + (t - 0.5) * 0.55 + tilt * (a * 1.0).sin() * 0.35;
                let dirn = side * (a.cos() * la.cos()) + up * (a.sin() * la.cos()) + out * la.sin();
                let local = side * (dirn.dot(side) * rad.x) + up * (dirn.dot(up) * rad.y) + out * (dirn.dot(out) * rad.z);
                line.push(c + local * lay);
                face.push(dirn);
            }
            let w = (0.009 + 0.004 * u[3]) * k * d.wide * if loose { 0.8 } else { 1.0 };
            let ti = (u[2] * 91.0) as usize;
            let tile = if loose { strands::stray(ti) } else if i % 3 == 0 { strands::thin(ti) } else { strands::full(ti) };
            let rib = Ribbon { line, face, lit: vec![], shard: 1.0, wide: [w * 0.7, w, w * 0.6], tile, tag: tag(0.5 + (u[1] - 0.5) * 0.35, ink.share(q, u[3]), u[4]), occl: [0.45 + 0.5 * u[0], 0.45 + 0.5 * u[0]], round: 0.4 };
            sink.lay(&rib, |_, _| (refs.0, refs.1, W::one(head)));
        }
        return;
    }
    // --- the tie itself, wrapped
    for i in 0..((14.0 * d.n.max(0.4)) as usize) {
        let (u, a0) = (rng.f(), i as f32 * 0.9);
        let pts: Vec<(Vec3, Vec3)> = (0..7).map(|j| { let a = a0 + j as f32 * 0.55; let r = side * a.cos() + up * a.sin(); (tie + out * ((u - 0.3) * 0.012 * k) + r * (0.0125 * k), r) }).collect();
        let rib = Ribbon { line: pts.iter().map(|p| p.0).collect(), face: pts.iter().map(|p| p.1).collect(), lit: vec![], shard: 1.0, wide: [0.007 * k; 3], tile: strands::full(i), tag: tag(0.25, ink.share(q, u), u), occl: [0.5, 0.5], round: 0.4 };
        sink.lay(&rib, |_, _| (refs.0, refs.1, W::one(head)));
    }
    sink.both = true;
    let len = (0.17 + 0.20 * (m.long - 0.86) / 0.34) * k * if h.man { 0.7 } else { 1.0 };
    let n = (330.0 * d.n) as usize;
    let coil = m.coil > 0.5;
    for i in 0..n {
        let u = [rng.f(), rng.f(), rng.f(), rng.f(), rng.f()];
        let loose = i % 8 == 7;
        // a place in the tail's cross-section, kept to the tip
        let (a, rr) = (u[0] * 6.283, u[1].sqrt());
        let cross = side * (a.cos() * rr) + up * (a.sin() * rr);
        let l = len * (0.70 + 0.30 * u[2].powf(0.5)) * if loose { 0.8 } else { 1.0 };
        let mut p = tie + cross * (0.011 * k);
        let mut dir = (out * 0.95 + up * (0.35 * (1.0 - m.wave)) + cross * 0.15).normalize_or(out);
        let mut line = vec![p];
        let steps = (l / DS) as usize;
        for s in 0..steps {
            let t = s as f32 / steps as f32;
            // spreading out to its fullest a third of the way down, drawing in at the end
            let swell = cross * (0.115 * (1.0 - 1.9 * t)) * if coil { 2.2 } else { 1.0 };
            dir = (dir * 0.80 + (Vec3::NEG_Y + swell) * 0.20).normalize_or(dir);
            p += dir * DS;
            if let Some(hit) = h.around.at(p) {
                let gap = 0.004 + 0.018 * (0.5 + 0.5 * cross.dot(-out)).clamp(0.0, 1.0) * sstep(0.0, 1.0, 1.0 - rr * 0.5);
                if hit.d < gap {
                    p += hit.n * (gap - hit.d);
                    let into = dir.dot(hit.n);
                    if into < 0.0 {
                        dir = (dir - hit.n * into).normalize_or(dir);
                    }
                }
            }
            line.push(p);
        }
        let rows = ((l / (0.024 * k) * d.rows) as usize).clamp(4, 14);
        let mut line = even(&line, rows);
        let curl = (0.8 + 7.0 * m.wave * m.wave) * 0.001 * k;
        for (j, p) in line.iter_mut().enumerate() {
            let t = j as f32 / (rows - 1) as f32;
            let th = t * l / (0.11 * k) * 6.283 + a * 0.6;
            *p += (side * th.cos() + out * th.sin()) * (curl * t.min(0.5) * 2.0);
        }
        let face: Vec<Vec3> = line.iter().map(|_| (cross + out * 0.35).normalize_or(out)).collect();
        let w = (0.0085 + 0.004 * u[3]) * k * d.wide;
        let ti = (u[4] * 83.0) as usize;
        let tile = match (loose, coil || m.wave > 0.55) {
            (true, true) => strands::wavy_stray(),
            (true, false) => strands::stray(ti),
            (false, true) => strands::wavy(ti),
            _ if i % 3 == 0 => strands::thin(ti),
            _ => strands::full(ti),
        };
        let deep = 0.40 + 0.6 * rr;
        let rib = Ribbon { line, face, lit: vec![], shard: 1.0, wide: [w * 0.6, w, w * 0.55], tile, tag: tag(0.5 + (u[2] - 0.5) * 0.35, ink.share(q, u[3]), u[4]), occl: [deep * 0.75, deep], round: 0.45 };
        let ws: Vec<W> = h.weights(sink, &rib.line);
        sink.lay(&rib, |i, _| (refs.0, refs.1, ws[i]));
    }
}

/// Coiled hair: a soft mass that follows the skull, tufts of coils all over it, frizz at its outline.
fn afro(h: &Head, sink: &mut Sink, rng: &mut Rng, d: &Detail, ink: &Ink, short: bool) {
    let (k, m) = (h.k, &h.me);
    let thick = if short { 0.012 + 0.012 * (m.long - 0.86) / 0.34 } else { 0.042 + 0.035 * (m.long - 0.86) / 0.34 } * k;
    let depth = |q: Vec3, grow: f32| {
        let lump = 1.0 + 0.10 * (q.x * 7.0 + m.line[1] * 5.0).sin() * (q.y * 6.0 + m.line[2] * 7.0).sin() + 0.05 * (q.z * 13.0 + q.y * 9.0).sin();
        // (thinner at the nape and over the ears, fullest on the crown)
        thick * lump * (0.35 + 0.65 * sstep(6.7, 7.9, q.y)) * (0.25 + 0.75 * grow) * (1.0 - 0.4 * m.back.max(0.0) * sstep(7.7, 8.1, q.y))
            // (a headcloth presses it flat and lets it up again before its edge, hats.rs: at its full height right there it
            // swelled over the cloth, which was full of black holes)
            * if h.scarf { 0.12 + 0.88 * sstep(0.02, 0.75, q.z - 0.62 - 0.42 * (q.y - 7.45)) } else { 1.0 }
    };
    let faded = h.faded;
    let grow = |q: Vec3| scalp(q, m.back, m.line) * if faded { sstep(7.72, 7.98, q.y) } else { 1.0 };
    // (a tuft is a whole curl, a finger wide: where the hair begins, a few thin ones alone on the skin are blots. There
    // it is small tufts close together, the last row)
    let full = |q: Vec3| sstep(0.30, 0.75, grow(q));
    let rim = |q: Vec3| {
        let g = grow(q);
        sstep(0.10, 0.35, g) * (1.0 - sstep(0.70, 0.95, g))
    };
    let n = if short { [520, 900, 420, 620] } else { [540, 980, 620, 480] };
    for (l, (n, lo, hi)) in [(n[0], 0.15, 0.55), (n[1], 0.60, 0.95), (n[2], 0.92, 1.16), (n[3], 0.2, 0.9)].into_iter().enumerate() {
        let edge = l == 3;
        let l = if edge { 1 } else { l };
        let grow: &dyn Fn(Vec3) -> f32 = if edge { &rim } else { &full };
        sink.both = l > 0; // (the frizz at the outline is seen from every side, and so is what stands behind it: seen through from
        // inside, there were holes with the sky in them)
        for r in roots(h.ward, (n as f32 * d.n.max(0.22)) as usize, rng, |q| q.y > 6.5, grow) {
            let u = [rng.f(), rng.f(), rng.f(), rng.f(), rng.f()];
            // hair stands off the skull, and fans out from its middle
            let away = (r.n * 0.65 + (r.p - h.skull).normalize_or(r.n) * 0.5 + Vec3::Y * 0.05).normalize_or(r.n);
            let mut p = r.p + away * (depth(r.q, r.grow) * (lo + (hi - lo) * u[0]) + 0.001);
            if h.hat && let Some(hit) = h.around.at(p) && hit.hat > 0.0 && hit.d > hit.hat - 0.004 {
                p -= hit.n * (hit.d - (hit.hat - 0.004).max(0.001));
            }
            p = h.around.off_ears(p, 0.002);
            let lean = Vec3::new(rng.normal(0.35), rng.normal(0.35), rng.normal(0.35));
            let face = (away + lean * [0.9, 1.2, 1.6][l]).normalize_or(away);
            let a = face.any_orthonormal_vector();
            let along = glam::Quat::from_axis_angle(face, u[1] * 6.283) * a;
            let s = (if short { 0.012 } else { 0.019 } + 0.008 * u[2]) * k * d.wide.powf(0.8) * if edge { 0.42 } else { 0.55 + 0.45 * r.grow };
            let line = vec![p - along * (s * 0.5), p + along * (s * 0.5)];
            let lit = away.lerp(face, 0.18).normalize_or(away);
            let rib = Ribbon {
                line,
                face: vec![face; 2],
                lit: vec![],
                shard: 1.0,
                wide: [s; 3],
                tile: strands::coil(match l { 0 => (u[3] * 2.0) as usize, 1 => 1 + (u[3] * 2.0) as usize, _ => 2 + (u[3] * 2.0) as usize }),
                tag: tag(0.45 + (u[4] - 0.5) * 0.4, ink.share(r.q, u[2]), u[3]),
                occl: [[0.35, 0.65, 1.0][l]; 2],
                round: 0.2,
            };
            let first = sink.p.nrm.len();
            let (refs, w, on) = (r.refs, r.w, bound_weight(h.ward.w, &r.refs, &r.w));
            sink.lay(&rib, |_, _| (refs, w, on));
            sink.p.nrm[first..].iter_mut().for_each(|n| *n = lit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{generate, profile, Character};
    use super::*;
    use serde_json::json;

    const STYLES: [&str; 9] = ["buzz", "short", "bob", "long", "ponytail", "fade", "curly", "afro", "bun"];

    fn person(style: &str, sex: u32, age: u32, seed: u32, detail: &str) -> Character {
        let v = json!({"seed": seed, "sex": sex, "age": age, "hair": {"style": style, "color": "brown"}, "detail": detail, "clothing": ["tshirt", "jeans", "shoes"]});
        generate(&profile::resolve(&v).unwrap())
    }
    fn hair_of(c: &Character) -> &Piece {
        c.pieces.iter().find(|p| p.mat == Mat::HairCards).expect("hair")
    }

    #[test]
    fn hair_grows_on_the_scalp_only() {
        let at = |x: f32, y: f32, z: f32| scalp(Vec3::new(x, y, z), 0.0, [0.5, 0.0, 0.5]);
        assert!(at(0.0, 8.49, 0.2) > 0.99, "the crown");
        assert!(at(0.3, 7.6, -0.4) > 0.99, "the back of the head");
        assert!(at(0.0, 7.6, 1.35) < 0.01 && at(0.3, 7.7, 1.2) < 0.01, "the forehead");
        assert!(at(0.0, 6.4, -0.2) < 0.01, "the neck");
        assert!(at(0.8, 7.2, 0.5) < 0.01, "the ears");
        // it recedes at the temples before the middle
        let r = |x: f32, back: f32| scalp(Vec3::new(x, 8.12, 0.95), back, [0.5, 0.0, 0.5]);
        assert!(r(0.36, 0.0) > 0.9 && r(0.36, 0.8) < 0.1);
    }

    /// Curls stay under a headcloth: no corner of a tuft stands out through it. (The very edge aside, where hair comes out.)
    #[test]
    fn no_hair_stands_through_a_headcloth() {
        for (seed, style) in [(3, "afro"), (9, "afro"), (12, "curly"), (5, "short"), (21, "bob")] {
            let v = json!({"seed": seed, "sex": 1, "age": 35, "year": 1200, "region": "middle_east", "hair": {"style": style, "color": "black"}, "clothing": ["robe", "headscarf", "shoes"]});
            let c = generate(&profile::resolve(&v).unwrap());
            let mid = c.body.at("head") + Vec3::Y * 0.09;
            let hats: Vec<[Vec3; 3]> = c.pieces.iter().filter(|p| p.name.starts_with("hat")).flat_map(|p| p.tris.iter().map(|t| t.map(|i| p.pos[i as usize]))).collect();
            let hair = hair_of(&c);
            let (mut under, mut out) = (0, 0);
            for q in hair.pos.iter().step_by(3).filter(|q| q.y > mid.y - 0.09) {
                let (d, far) = ((*q - mid).normalize(), (*q - mid).length());
                // (the outermost cloth on the line from the middle of the head)
                let cloth = hats.iter().filter_map(|[a, b, c]| {
                    let (e, f) = (*b - *a, *c - *a);
                    let h = d.cross(f);
                    let det = e.dot(h);
                    let s = mid - *a;
                    let (u, w) = (s.dot(h) / det, d.dot(s.cross(e)) / det);
                    (det.abs() > 1e-12 && u >= 0.0 && w >= 0.0 && u + w <= 1.0).then(|| f.dot(s.cross(e)) / det)
                }).fold(0.0f32, f32::max);
                under += (cloth > 0.0) as usize;
                out += (cloth > 0.0 && far > cloth + 0.0005) as usize;
            }
            println!("HEADCLOTH {seed} {style}: {out} of {under}");
            assert!(under > 300 && out * 100 <= under, "{style}: {out} of {under} places of the hair stand out through the cloth");
        }
    }

    /// In a bowed or turned head the hair stays on the skin: the back of the head goes partly with the neck there, and hair
    /// that went with the head alone was inside it, a bald neck up to the ears.
    #[test]
    fn hair_stays_on_a_bowed_head() {
        for style in ["buzz", "short", "fade", "afro", "curly"] {
            let v = json!({"seed": 33, "sex": 1, "age": 35, "ancestry": if style == "curly" { "european" } else { "african" }, "hair": {"style": style, "color": "black"}, "clothing": ["tshirt", "jeans", "shoes"]});
            let c = generate(&profile::resolve(&v).unwrap());
            let bones = &c.body.bones;
            let (head, neck) = (c.body.bone("head"), c.body.bone("neck_01"));
            let under = |mut i: usize, of: usize| loop {
                if i == of {
                    return true;
                }
                match bones[i].parent {
                    Some(p) => i = p,
                    None => return false,
                }
            };
            let bow = |p: Vec3, a: f32| glam::Mat4::from_translation(p) * glam::Mat4::from_rotation_x(a) * glam::Mat4::from_translation(-p);
            let pal: Vec<glam::Mat4> = (0..bones.len())
                .map(|i| match (under(i, head), under(i, neck)) {
                    (true, _) => bow(bones[neck].pos, 0.25) * bow(bones[head].pos, 0.45),
                    (_, true) => bow(bones[neck].pos, 0.25),
                    _ => glam::Mat4::IDENTITY,
                })
                .collect();
            let skinned = |p: &Piece, i: usize| {
                let w = &p.weights[i];
                let m = (0..w.n as usize).fold(glam::Mat4::ZERO, |m, k| m + pal[w.b[k] as usize] * w.w[k]);
                (m.transform_point3(p.pos[i]), m.transform_vector3(p.nrm[i]).normalize_or(Vec3::Y))
            };
            let skin = c.pieces.iter().find(|p| p.mat == Mat::Skin).unwrap();
            let at: Vec<usize> = (0..skin.bound.len()).filter(|&i| pack().base[skin.bound[i] as usize].y > 6.4 && pack().base[skin.bound[i] as usize].z < 0.4 && !is_ear(pack().base[skin.bound[i] as usize])).collect();
            let (mut all, mut sunk, mut alone) = (0, 0, 0);
            let hair = hair_of(&c);
            for i in (0..hair.pos.len()).step_by(23) {
                let k = *at.iter().min_by(|&&a, &&b| (skin.pos[a] - hair.pos[i]).length_squared().total_cmp(&(skin.pos[b] - hair.pos[i]).length_squared())).unwrap();
                let was = (hair.pos[i] - skin.pos[k]).dot(skin.nrm[k]);
                if (skin.pos[k] - hair.pos[i]).length() > 0.02 || was < -0.001 {
                    continue;
                }
                let ((s, n), (x, _)) = (skinned(skin, k), skinned(hair, i));
                all += 1;
                sunk += usize::from((x - s).dot(n) < -0.003);
                alone += usize::from((pal[head].transform_point3(hair.pos[i]) - s).dot(n) < -0.003);
            }
            println!("{style}: {sunk} of {all}, with the head alone {alone}");
            assert!(all > 100 && sunk * 50 < all, "{style}: {sunk} of {all} places of the hair are in the bowed head");
        }
    }

    #[test]
    fn hair_lies_outside_the_head_and_off_the_eyes() {
        for (i, style) in STYLES.iter().enumerate() {
            for (sex, age) in [(0, 30), (1, 40), (0, 8)] {
                let c = person(style, sex, age, 100 + i as u32, "crowd");
                let p = hair_of(&c);
                assert!(p.pos.iter().chain(&p.nrm).all(|v| v.is_finite()), "{style}");
                let skin = c.pieces.iter().find(|p| p.mat == Mat::Skin).unwrap();
                // against the skin's own nearest vertex: a lock may touch the scalp, not go into it
                let mut deep = 0;
                for v in p.pos.iter().step_by(7).filter(|v| v.y > c.body.marks.chin_y) {
                    let k = (0..skin.pos.len()).min_by(|&a, &b| (skin.pos[a] - *v).length_squared().total_cmp(&(skin.pos[b] - *v).length_squared())).unwrap();
                    if (*v - skin.pos[k]).dot(skin.nrm[k]) < -0.006 {
                        deep += 1;
                    }
                }
                assert!(deep * 7 * 100 < p.pos.len() * 3, "{style} {sex} {age}: {} of {} places in the head", deep * 7, p.pos.len());
                let e = c.body.marks.eyes[0];
                let over = p.pos.iter().filter(|v| (v.x.abs() - e.x.abs()).abs() < 0.012 && (v.y - e.y).abs() < 0.007 && v.z > e.z).count();
                assert!(over < 12, "{style} {sex} {age}: {over} places before the eyes");
            }
        }
    }

    /// The scalp of a light body has fewer corners than the shade of hair over it: none of it may come out through that
    /// (it did, as pale specks on dark hair).
    #[test]
    fn no_scalp_shows_through_the_hair_of_a_crowd() {
        for (style, sex, seed) in [("long", 0, 60), ("short", 1, 61), ("bob", 0, 66), ("buzz", 1, 7), ("ponytail", 0, 8), ("curly", 0, 9)] {
            let v = json!({"seed": seed, "sex": sex, "age": 28, "hair": {"style": style}, "detail": "crowd"});
            let r = crate::charstudio::human::profile::resolve(&v).unwrap();
            let c = crate::charstudio::human::generate(&r);
            let hid = hides(&r);
            let skin = c.pieces.iter().find(|x| x.mat == Mat::Skin).unwrap();
            let hair = hair_of(&c);
            // the shade is laid first, on the scalp's own triangles
            let shade: Vec<[Vec3; 3]> = hair.tris.iter().filter(|t| t.iter().all(|&i| hair.ref_w[i as usize] == [1.0, 0.0, 0.0] && hid(hair.refs[i as usize][0] as usize) > 0.99)).map(|t| t.map(|i| hair.pos[i as usize])).collect();
            let (mut seen, mut out) = (0, vec![]);
            for t in skin.tris.iter().filter(|t| t.iter().all(|&i| hid(skin.bound[i as usize] as usize) > 0.99)) {
                let at = t.map(|i| skin.pos[i as usize]);
                let n = t.iter().map(|&i| skin.nrm[i as usize]).sum::<Vec3>().normalize();
                for w in [[1.0, 1.0, 1.0], [1.0, 1.0, 0.0], [0.0, 1.0, 1.0], [1.0, 0.0, 1.0], [4.0, 1.0, 1.0], [1.0, 4.0, 1.0], [1.0, 1.0, 4.0]] {
                    let x = (at[0] * w[0] + at[1] * w[1] + at[2] * w[2]) / (w[0] + w[1] + w[2]);
                    // how far under the shade it lies (below nothing: over it)
                    let under = shade.iter().filter_map(|s| {
                        let (a, b) = (s[1] - s[0], s[2] - s[0]);
                        let f = a.cross(b);
                        let d = f.dot(n);
                        if d.abs() < 1e-12 {
                            return None;
                        }
                        let u = f.dot(s[0] - x) / d;
                        let q = x + n * u - s[0];
                        let (i, j) = (q.cross(b).dot(f) / f.dot(f), a.cross(q).dot(f) / f.dot(f));
                        (i >= 0.0 && j >= 0.0 && i + j <= 1.0 && u.abs() < 0.02).then_some(u)
                    }).min_by(|a, b| a.abs().total_cmp(&b.abs()));
                    if let Some(u) = under {
                        seen += 1;
                        if u < 0.0 {
                            out.push(u * 1000.0);
                        }
                    }
                }
            }
            out.sort_by(f32::total_cmp);
            eprintln!("{style}: {} of {seen} places over the shade, at worst {:?} mm", out.len(), out.first());
            assert!(seen > 300 && out.is_empty(), "{style}: {} of {seen} places of the scalp stand out of the hair, by up to {:?} mm", out.len(), out.first());
        }
    }

    #[test]
    fn a_triangle_has_one_colour_number_at_all_its_corners() {
        // (the whole numbers in the uv are not places in the picture: blended between corners they would be)
        for (style, seed) in [("bob", 72), ("buzz", 60), ("bun", 3)] {
            let v = json!({"seed": seed, "sex": 0, "age": 70, "hair": {"style": style, "color": "grey"}, "detail": "crowd"});
            let c = generate(&profile::resolve(&v).unwrap());
            for p in c.pieces.iter().filter(|p| p.tex == "strands") {
                assert!(p.tris.iter().all(|t| (1..3).all(|k| (0..2).all(|i| p.uv[t[0] as usize][i].floor() == p.uv[t[k] as usize][i].floor()))), "{style} {}", p.name);
            }
        }
    }

    #[test]
    fn a_head_of_hair_keeps_to_its_budget() {
        for style in STYLES {
            let n = |d: &str| hair_of(&person(style, 0, 30, 7, d)).pos.len();
            let (crowd, std, hero) = (n("crowd"), n("standard"), n("hero"));
            eprintln!("{style}: {crowd} / {std} / {hero} vertices");
            assert!(crowd < 3_200 && std < 27_000 && hero < 60_000, "{style}: {crowd} / {std} / {hero}");
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_hair_and_another_one_other_hair() {
        let (a, b, c) = (person("bob", 0, 30, 7, "crowd"), person("bob", 0, 30, 7, "crowd"), person("bob", 0, 30, 8, "crowd"));
        assert_eq!(hair_of(&a).pos, hair_of(&b).pos);
        assert_ne!(hair_of(&a).pos.len(), hair_of(&c).pos.len());
    }

    #[test]
    fn grey_hair_is_dark_hair_with_white_ones_in_it() {
        let (c, none) = pigment([0.09, 0.045, 0.02], 30.0);
        assert!(none == 0.0 && c[0] < 0.09 && c[0] > 0.05 && c[0] > c[1] && c[1] > c[2]);
        let (dark, half) = pigment([0.38, 0.37, 0.36], 60.0);
        assert!(dark[0] < 0.14 && half > 0.4 && half < 0.75, "{dark:?} {half}");
        // black hair is not grey hair, whatever the age
        assert!(pigment([0.012, 0.011, 0.010], 70.0).1 < 0.05);
        // what a ribbon says comes back out of its uv
        let t = tag(0.5, 1.0, 0.99);
        assert_eq!(((t[0] % 16.0) as i32, (t[0] / 16.0) as i32, t[1] as i32), (8, 3, 15));
    }
}
