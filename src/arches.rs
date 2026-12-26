//! Natural sandstone arches in canyon country (AUDIT W11).
//!
//! Arches are rock placed on the land, like the boulders of a block field, not cut into the height
//! field. Each is a fin of banded red sandstone standing on a mesa or bench top by its rim, parallel to
//! the edge, with an opening weathered through it: from windows a couple of metres wide in a thick fin to
//! spans of sixty metres under a thin bridge. Both ends of a fin slope down into the ground at about 45
//! degrees, so a walker can climb onto it from either end, cross the bridge and walk under it.
//!
//! Placement is seeded and sparse: the planet is cut into cells of about a kilometre (the cube-face
//! lattice the forest uses), and a cell of canyon country (a biome with `mesas`, scaled by it) holds at
//! most one arch, at a spot found from the height field by rule: high ground with a drop beside it and
//! level enough along the fin. Cells are worked out on worker threads and kept while in reach.
//!
//! A fin's shape lives in unit space (x along it -1..1, y up 0 at its base and 1 at its top, buried to
//! -0.5, z across it -0.5..0.5) and is one of `VARIANTS` shapes; an arch scales it by its span. The
//! same shape gives the mesh (drawn in the entity pass) and the walker's collision (`floor`, `push`).

use crate::procgen::{BodyData, Stamps, WPos};
use crate::treegen::{Mesh, MAT_SOLID};
use crossbeam_channel::{unbounded, Receiver, Sender};
use glam::{DMat3, DVec3, Vec3};
use std::collections::{HashMap, HashSet};
use std::f32::consts::PI;
use std::sync::Arc;

/// Opening height, bridge thickness, pier width and fin thickness, each per metre of span.
/// The first `WINDOWS` are windows through a thick fin, the rest arches.
const TABLE: [[f32; 4]; VARIANTS] = [
    [1.00, 1.40, 1.50, 1.20],
    [0.80, 2.00, 2.00, 1.00],
    [1.20, 1.00, 1.20, 0.90],
    [0.70, 1.60, 1.80, 1.40],
    [0.75, 0.22, 0.35, 0.25],
    [0.55, 0.18, 0.30, 0.20],
    [0.90, 0.30, 0.45, 0.30],
    [0.45, 0.12, 0.25, 0.16],
    [0.65, 0.25, 0.40, 0.28],
    [1.00, 0.35, 0.50, 0.35],
    [0.50, 0.20, 0.30, 0.22],
    [0.80, 0.15, 0.30, 0.20],
];
pub const VARIANTS: usize = 12;
/// The arch shapes a sea arch takes (seastacks.rs).
pub const SEA_VARIANTS: [usize; 4] = [4, 6, 8, 9];
const WINDOWS: usize = 4;
/// Length of each end's slope per metre of the fin's height (about 45 degrees at the steepest).
const RAMP: f32 = 1.8;
/// How far the fin reaches below its base, in heights (it stands on uneven ground).
const BURY: f32 = 0.5;
/// The top at the fin's very ends, in heights (under the ground).
const END: f32 = -0.15;
/// How high a walker steps up onto the rock, metres.
pub const STEP: f32 = 0.6;
/// Cells of about this many metres hold at most one arch.
const CELL_M: f64 = 1000.0;
/// Share of the cells of full canyon country that try for an arch.
const CHANCE: f32 = 0.5;

/// A fin's shape in unit space; `half`, `h`, `thick` are metres per metre of span.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    /// half-width of the opening's ellipse (its centre is at the fin's buried bottom)
    pub a: f32,
    /// top of the opening
    pub ho: f32,
    /// half-length of the level top
    pub flat: f32,
    pub half: f32,
    pub h: f32,
    pub thick: f32,
}

pub fn shape(v: usize) -> Shape {
    let [ho, bt, pw, t] = TABLE[v % VARIANTS];
    let h = ho + bt;
    let flat_half = 0.5 + pw;
    let half = flat_half + RAMP * h;
    let ho_u = ho / h;
    // the opening is 1 (span) wide where it meets the base
    let k = (1.0 - (BURY / (ho_u + BURY)).powi(2)).sqrt();
    Shape { a: 0.5 / (half * k), ho: ho_u, flat: flat_half / half, half, h, thick: t }
}

impl Shape {
    /// Top of the fin at x.
    pub fn top(&self, x: f32) -> f32 {
        let ax = x.abs();
        if ax <= self.flat {
            return 1.0;
        }
        let t = ((ax - self.flat) / (1.0 - self.flat)).min(1.0);
        1.0 - (1.0 - END) * 0.5 * (1.0 - (PI * t).cos())
    }
    /// Bottom of the rock at x: the underside of the bridge over the opening, else the buried base.
    pub fn lower(&self, x: f32) -> f32 {
        if x.abs() >= self.a {
            -BURY
        } else {
            -BURY + (self.ho + BURY) * (1.0 - (x / self.a).powi(2)).sqrt()
        }
    }
    /// Where the opening is wider than `y` (unit) high: |x| below this, else 0.
    pub fn open_at(&self, y: f32) -> f32 {
        let q = (y + BURY) / (self.ho + BURY);
        if q >= 1.0 { 0.0 } else { self.a * (1.0 - q.max(0.0).powi(2)).sqrt() }
    }
    /// Half-thickness at (x, y): the fin thins upwards and the bridge is slimmer than the piers.
    pub fn half_w(&self, x: f32, y: f32) -> f32 {
        let up = ((y + BURY) / (1.0 + BURY)).clamp(0.0, 1.0);
        let bridge = 1.0 - smooth(self.a * 0.6, self.a * 1.1, x.abs());
        0.5 * (1.0 - 0.22 * up) * (1.0 - 0.2 * bridge)
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash(a: u32, b: u32) -> u32 {
    crate::procgen::hash3(a as i32, b as i32, 0x41c3, 0x7a3)
}

fn rnd(a: u32, b: u32) -> f32 {
    (hash(a, b) >> 8) as f32 / 16_777_216.0
}

/// Smooth value noise in 3D from the hash (for the lumps of the rock).
fn vnoise(p: Vec3, s: u32) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let h = |dx: i32, dy: i32, dz: i32| (crate::procgen::hash3(i.x as i32 + dx, i.y as i32 + dy, i.z as i32 + dz, s) >> 8) as f32 / 8_388_608.0 - 1.0;
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x0 = l(l(h(0, 0, 0), h(1, 0, 0), u.x), l(h(0, 1, 0), h(1, 1, 0), u.x), u.y);
    let x1 = l(l(h(0, 0, 1), h(1, 0, 1), u.x), l(h(0, 1, 1), h(1, 1, 1), u.x), u.y);
    l(x0, x1, u.z)
}

/// A sea arch's top and the slopes of its ends (unit space): the height `y` of a point on them, or high on a wall,
/// worn down by an amount that wanders along the fin (the ends more, in hollows and spurs), then broken into steps of
/// uneven height (each bed breaks at one or two levels: a fifth of a bed to a half) with sloping treads and rounded
/// noses; `cz` across the fin, -1..1. Over the opening it takes no more than a third of the bridge's thickness.
pub fn sea_top(v: usize, x: f32, y: f32, cz: f32) -> f32 {
    let s = shape(v);
    let seed = 0x5a17 + v as u32 * 131;
    let nb = 3.5 + 2.0 * rnd(seed, 19);
    let dip = (rnd(seed, 18) - 0.5) * 0.12;
    let wear = 0.015 + 0.045 * (0.5 + 0.5 * vnoise(Vec3::new(x * 3.0, 0.3, 0.0), seed + 30)) + 0.015 * vnoise(Vec3::new(x * 11.0, cz * 1.5, 0.0), seed + 31);
    // (the slopes of the ends eroded unevenly: hollows and spurs, so no two treads are alike)
    let ends = smooth(s.flat * 0.9, s.flat + 0.1, x.abs());
    let yr = y - wear - ends * (0.05 * (vnoise(Vec3::new(x * 6.0, 0.7, 0.0), seed + 37) + 0.6) + 0.02 * vnoise(Vec3::new(x * 17.0, cz * 2.0, 0.0), seed + 38));
    // (the step edges wander across the fin)
    let wob = 0.22 * vnoise(Vec3::new(x * 5.0, cz * 1.2, 0.0), seed + 32);
    let u = (yr + dip * x) * nb + wob;
    let b = u.floor();
    let f = u - b;
    let bi = b as i32 as u32 & 1023;
    // (each bed breaks at one or two levels part way up: steps a fifth of a bed to a half, never a run alike)
    let cut1 = 0.2 + 0.3 * rnd(seed + 34, bi);
    let cut2 = if rnd(seed + 35, bi) < 0.6 { (cut1 + 0.2 + 0.25 * rnd(seed + 36, bi)).min(1.0) } else { 1.0 };
    let (lo, hi) = if f < cut1 { (0.0, cut1) } else if f < cut2 { (cut1, cut2) } else { (cut2, 1.0) };
    let t = (f - lo) / (hi - lo).max(1e-4);
    // (treads that slope down outwards, rounded noses)
    let q = b + lo + (hi - lo) * (0.3 * t + 0.7 * smooth(0.6, 1.0, t));
    let yq = (q - wob) / nb - dip * x;
    let most = 0.33 * (1.0 - s.ho) + (1.0 - 0.33 * (1.0 - s.ho)) * smooth(s.a * 0.9, s.a * 1.3, x.abs());
    // (and never down through the rock under it, where the fin's ends thin into the ground)
    let lower = s.lower(x);
    let w = yq.max(y - most).max(lower + 0.6 * (y - lower)).min(y);
    // (none where the ends flatten out under the water: there the steps would stand the wrong way round, teeth)
    y + (w - y) * (1.0 - smooth(0.76, 0.86, x.abs()))
}

/// A point of a fin's rock (unit space) at x along it and (cz, cy) round its cross-section (each -1..1: across it
/// and from its underside up to its top, after the section's own rounding), as the mesh draws it; and (cy, cz).
/// The walker's collision samples the same rock (`Prof`).
fn ring(s: &Shape, v: usize, neutral: bool, x: f32, cz: f32, cy: f32) -> (Vec3, f32, f32) {
    let seed = 0x5a17 + v as u32 * 131;
    let up_ = s.top(x);
    let lo = s.lower(x);
    let mid = 0.5 * (up_ + lo);
    let hh = 0.5 * (up_ - lo);
    let c = cz;
    let y = mid + hh * cy;
    if neutral {
        // a sea arch in the stacks' shape language (seastacks.rs): beds that dip and wander, ledges over soft
        // beds that pinch out along the fin, blocks between joints that stand a little in or out on each wall,
        // rounded erosion
        // (massive beds, a fifth to a third of the height: the rings up the walls resolve each)
        let nb = 3.5 + 2.0 * rnd(seed, 19);
        let dip = (rnd(seed, 18) - 0.5) * 0.12;
        let byt = (y + dip * x) * nb + 0.45 * vnoise(Vec3::new(x * 1.2, y * 2.0, 0.0), seed + 20);
        let b = byt.floor();
        let bf = byt - b;
        // (every bed's foot is cut back, the soft ones deep: real ledges, wide enough to hold the snow)
        let soft = rnd(seed + 21, b as i32 as u32 & 1023);
        let pinch = 0.55 + 0.45 * smooth(-0.3, 0.3, vnoise(Vec3::new(x * 1.5, b * 0.7, c.signum()), seed + 22));
        let ledge = 1.0 - (0.1 + 0.26 * smooth(0.3, 1.0, soft)) * pinch * (1.0 - smooth(0.0, 0.4, bf));
        let g = ((b + 3.0 * rnd(seed, 23)) / (1.0 + 2.0 * rnd(seed.wrapping_add(b.div_euclid(4.0) as i32 as u32), 28))).floor();
        let bx = x * (5.0 + 2.0 * rnd(seed, 24)) + 0.35 * vnoise(Vec3::new(x * 2.0, g * 0.9, 0.0), seed + 25) + 0.8 * rnd(seed.wrapping_add(g as i32 as u32), 26);
        let blk = bx.floor() as i32 as u32;
        let side = if c >= 0.0 { 1u32 } else { 2 };
        // (a block bulges out or in a little, eased into the next across the joint and to nothing at the bed's top and
        // foot: no dark step down the wall and no little ledges, the joints are thin lines in the material,
        // entity.wgsl sea_rock)
        let offb = |bk: u32| (rnd(seed + side * 977 + (bk & 1023) * 7 + (g as i32 as u32 & 255) * 131, 27) - 0.5) * 0.08;
        let off = (offb(blk) + (offb(blk.wrapping_add(1)) - offb(blk)) * smooth(0.8, 1.0, bx - bx.floor())) * smooth(0.0, 0.3, bf) * (1.0 - smooth(0.7, 1.0, bf));
        let erode = 0.09 * vnoise(Vec3::new(x * 4.0, y * 5.0, cz * 2.0), seed + 1) + 0.04 * vnoise(Vec3::new(x * 15.0, y * 14.0, cz * 3.0), seed + 2);
        let hw = s.half_w(x, y) * ledge * (1.0 + off * smooth(0.3, 0.8, cz.abs())) * (1.0 + erode);
        // the top and the ends worn and broken in uneven steps (sea_top)
        // (the top's drop carried down the wall's top part, over a band at least twice as deep as the drop, so the
        // rings stay in order and nothing folds over)
        let drop = up_ - sea_top(v, x, up_, cz);
        let band = (2.0 * drop).max(0.05);
        let yy = y - drop * smooth(up_ - band, up_, y);
        return (Vec3::new(x, yy, hw * cz), cy, cz);
    }
    // beds that weather back by turns, and lumps
    // beds about a ninth of the height thick: each stands out at its top and is worn back below
    let by = y * 9.0 + 0.35 * vnoise(Vec3::new(x * 3.0, 0.0, 0.0), seed);
    let bf = by - by.floor();
    let bed = smooth(0.0, 0.12, bf) - 1.6 * smooth(0.55, 1.0, bf) + 0.3;
    let lump = vnoise(Vec3::new(x * 7.0, y * 6.0, cz * 2.0), seed + 1) * 0.7 + vnoise(Vec3::new(x * 23.0, y * 17.0, cz * 3.0), seed + 2) * 0.3;
    let hw = s.half_w(x, y) * (1.0 + 0.09 * bed * cz.abs() + 0.14 * lump);
    let yy = y + if cy > 0.0 { 0.03 * lump * cy } else { 0.0 };
    (Vec3::new(x, yy, hw * cz), cy, cz)
}

/// The rock of a fin in unit space: a tube of rings round the fin's cross-section, one per column
/// along it. `lod` 0 is the near mesh, 1 the far one. `neutral`: grey beds for a sea arch, coloured by its
/// entity colour (the region's rock), instead of the banded red sandstone of canyon country.
pub fn mesh(v: usize, lod: u32, neutral: bool) -> Mesh {
    let s = shape(v);
    let (nx, k) = if lod == 0 { (160usize, if neutral { 160usize } else { 48 }) } else { (40, if neutral { 24 } else { 14 }) };
    let seed = 0x5a17 + v as u32 * 131;
    // columns crowd where the opening's sides are
    let xs: Vec<f32> = (0..=nx)
        .map(|i| {
            let t = i as f32 / nx as f32 * 2.0 - 1.0;
            let w = t.signum() * (t.abs().powf(0.8));
            w.clamp(-1.0, 1.0)
        })
        .collect();
    // (red and buff sandstone as albedo; desert varnish darkens streaks down the walls)
    let red = Vec3::new(0.34, 0.13, 0.065);
    let buff = Vec3::new(0.50, 0.30, 0.17);
    let pos = |x: f32, j: usize| -> (Vec3, f32, f32) {
        let phi = j as f32 / k as f32 * std::f32::consts::TAU;
        let (c, sn) = (phi.cos(), phi.sin());
        // (a sea arch is squarer in section: flat jointed walls and a flat top)
        let e = 0.32;
        let (mut cz, mut cy) = (c.signum() * c.abs().powf(e), sn.signum() * sn.abs().powf(e));
        if neutral {
            // (a sea arch: a squarish section walked round at even steps, most of them up the two walls, so the
            // beds and ledges there have rings to show on)
            let u = j as f32 / k as f32;
            let seg = [0.0f32, 0.40, 0.50, 0.90, 1.0];
            let f = |a: f32, b: f32| ((u - a) / (b - a)).clamp(0.0, 1.0);
            (cz, cy) = if u < seg[1] {
                (1.0, -1.0 + 2.0 * f(seg[0], seg[1]))
            } else if u < seg[2] {
                (1.0 - 2.0 * f(seg[1], seg[2]), 1.0)
            } else if u < seg[3] {
                (-1.0, 1.0 - 2.0 * f(seg[2], seg[3]))
            } else {
                (-1.0 + 2.0 * f(seg[3], seg[4]), -1.0)
            };
            // (the arrises a little rounded, the top's the most: worn, not square-shouldered)
            cz *= 1.0 - 0.06 * smooth(0.85, 1.0, cy.abs()) - 0.08 * smooth(0.6, 1.0, cy);
            cy *= 1.0 - 0.04 * smooth(0.85, 1.0, cz.abs()) - 0.05 * smooth(0.0, 1.0, cy) * smooth(0.3, 1.0, cz.abs());
        }
        ring(&s, v, neutral, x, cz, cy)
    };
    let mut ps = vec![];
    for &x in &xs {
        for j in 0..k {
            ps.push(pos(x, j));
        }
    }
    let at = |i: usize, j: usize| ps[i * k + (j % k)].0;
    let mut m = Mesh::default();
    let mut normals = vec![];
    let mut cols = vec![];
    for (i, &x) in xs.iter().enumerate() {
        for j in 0..k {
            let p = at(i, j);
            let tx = at((i + 1).min(nx), j) - at(i.saturating_sub(1), j);
            let tr = at(i, j + 1) - at(i, j + k - 1);
            let mut n = tx.cross(tr).normalize_or_zero();
            // outward: away from the section's middle line
            let mid = Vec3::new(p.x, 0.5 * (s.top(x) + s.lower(x)), 0.0);
            if n.dot(p - mid) < 0.0 {
                n = -n;
            }
            let (_, cy, cz) = ps[i * k + j];
            // colour: bands from buff to red with the height, varnish streaks on the walls
            // each bed its own shade between buff and red, redder low down; fine laminae within
            let by = p.y * 9.0 + 0.35 * vnoise(Vec3::new(p.x * 3.0, 0.0, 0.0), seed);
            let bi = by.floor() as i32;
            let shade = (crate::procgen::hash3(bi, v as i32, 3, seed) >> 8) as f32 / 16_777_216.0;
            let lam = vnoise(Vec3::new(p.x * 2.0, p.y * 60.0, 0.0), seed + 4);
            let mut col = if neutral {
                // (a sea arch: grey beds, darker and wet towards the water, the colour from the entity)
                Vec3::splat((0.68 + 0.12 * shade + 0.05 * lam) * (0.55 + 0.45 * smooth(-0.05, 0.12, p.y)))
            } else {
                buff.lerp(red, (0.25 + 0.6 * shade + 0.25 * (1.0 - p.y) + 0.12 * lam).clamp(0.0, 1.0))
            };
            let streak = (vnoise(Vec3::new(p.x * 40.0, p.y * 1.5, 0.0), seed + 5) * 0.5 + 0.5).powf(3.0);
            col *= (1.0 - 0.55 * streak * cz.abs() * smooth(0.1, 0.8, 1.0 - p.y.max(0.0))) * (0.9 + 0.2 * vnoise(Vec3::new(p.x * 7.0, p.y * 6.0, 0.0), seed + 6));
            // the underside of a bridge and the opening's walls are in their own shade
            let inside = if x.abs() < s.a && cy < 0.0 { (-cy).min(1.0) } else { 0.0 };
            let ao = 1.0 - 0.45 * inside - 0.15 * (1.0 - smooth(-0.1, 0.4, p.y));
            normals.push(n);
            cols.push((col, ao));
            m.vert(p, n, col, 1.0, [x, p.y], MAT_SOLID, ao);
        }
    }
    if neutral {
        // (a sea arch: flat shaded at its joints and ledges, as the stacks: each quad its own corners, a corner's
        // normal smoothed only with the quads beside it that face nearly the same way)
        let flat = m;
        let fv = |i: usize, j: usize| &flat.vertices[i * k + (j % k)];
        // (outward: the grid's own winding, turned once for the whole tube so that on the whole it faces away from
        // the section's middle line; risers between steps face along the fin and keep the same winding)
        let raw = |i: usize, j: usize| -> Vec3 {
            let (a, b, c, d) = (at(i, j), at(i, j + 1), at(i + 1, j + 1), at(i + 1, j));
            (c - a).cross(d - b).normalize_or_zero()
        };
        let mut vote = 0.0f32;
        for i in 0..nx {
            for j in 0..k {
                let ctr = (at(i, j) + at(i + 1, j + 1)) * 0.5;
                let mid = Vec3::new(ctr.x, 0.5 * (s.top(xs[i]) + s.lower(xs[i])), 0.0);
                vote += raw(i, j).dot(ctr - mid).signum();
            }
        }
        let flip = if vote < 0.0 { -1.0 } else { 1.0 };
        let qn = |i: usize, j: usize| -> Vec3 { raw(i, j) * flip };
        let mut qns = vec![Vec3::ZERO; nx * k];
        for i in 0..nx {
            for j in 0..k {
                qns[i * k + j] = qn(i, j);
            }
        }
        let q = |i: isize, j: isize| -> Vec3 {
            if i < 0 || i >= nx as isize {
                return Vec3::ZERO;
            }
            qns[i as usize * k + j.rem_euclid(k as isize) as usize]
        };
        let mut out = Mesh::default();
        for i in 0..nx {
            for j in 0..k {
                let me = qns[i * k + j];
                if me == Vec3::ZERO {
                    continue;
                }
                let mut idx = [0u32; 4];
                for (n_, (di, dj)) in [(0usize, 0usize), (0, 1), (1, 1), (1, 0)].into_iter().enumerate() {
                    let (vi, vj) = ((i + di) as isize, (j + dj) as isize);
                    let mut sum = Vec3::ZERO;
                    for (oi, oj) in [(-1isize, -1isize), (-1, 0), (0, -1), (0, 0)] {
                        let o = q(vi + oi, vj + oj);
                        if o.dot(me) > 0.8 {
                            sum += o;
                        }
                    }
                    let n = if sum == Vec3::ZERO { me } else { sum.normalize() };
                    let src = fv(i + di, j + dj);
                    let (col, ao) = cols[(i + di) * k + (j + dj) % k];
                    idx[n_] = out.vert(Vec3::from(src.pos), n, col, 1.0, src.uv, MAT_SOLID, ao);
                }
                // (winding outwards, the same for every quad)
                let (pa, pb, pc) = (at(nx / 2, k / 4), at(nx / 2, k / 4 + 1), at(nx / 2 + 1, k / 4 + 1));
                if (pb - pa).cross(pc - pa).dot(raw(nx / 2, k / 4) * flip) < 0.0 {
                    out.quad(idx[0], idx[3], idx[2], idx[1]);
                } else {
                    out.quad(idx[0], idx[1], idx[2], idx[3]);
                }
            }
        }
        return out;
    }
    for i in 0..nx {
        for j in 0..k {
            let a = (i * k + j) as u32;
            let b = (i * k + (j + 1) % k) as u32;
            let c = ((i + 1) * k + (j + 1) % k) as u32;
            let d = ((i + 1) * k + j) as u32;
            m.quad(a, b, c, d);
        }
    }
    // (the ends are under the ground: no caps). Make the winding face outwards.
    let (a, b, c) = (m.indices[0] as usize, m.indices[1] as usize, m.indices[2] as usize);
    let pa = Vec3::from(m.vertices[a].pos);
    let fnrm = (Vec3::from(m.vertices[b].pos) - pa).cross(Vec3::from(m.vertices[c].pos) - pa);
    let vn = normals[a];
    if fnrm.dot(vn) < 0.0 {
        for t in m.indices.chunks_mut(3) {
            t.swap(1, 2);
        }
    }
    m
}

/// The walker's collision for one fin shape, sampled from the rock the mesh draws (`ring`): the walls' half-widths
/// up the fin on each side and the top across it, so the piers, the opening and a sea arch's worn, stepped top
/// collide where they are drawn (a smooth fin of `Shape::half_w` let walkers stand on air beside the drawn top and
/// pass into the walls' bulges).
pub struct Prof {
    /// half-width (unit z) on the +z and the -z side at (x, y): x in NX columns over -1..1, y in NY rows over
    /// -BURY..1; 0 where there is no rock (the opening, above the top)
    hw: [Vec<f32>; 2],
    /// the top across the fin: NT points per column, each (z, y) in unit space, from the -z wall to the +z one
    top: Vec<[(f32, f32); PROF_NT]>,
}

const PROF_NX: usize = 241;
const PROF_NY: usize = 48;
const PROF_NT: usize = 9;

impl Prof {
    fn build(v: usize, neutral: bool) -> Prof {
        let s = shape(v);
        let mut hw = [vec![0.0f32; PROF_NX * PROF_NY], vec![0.0f32; PROF_NX * PROF_NY]];
        let mut top = vec![[(0.0f32, 0.0f32); PROF_NT]; PROF_NX];
        let e = 0.32f32;
        for i in 0..PROF_NX {
            let x = i as f32 / (PROF_NX - 1) as f32 * 2.0 - 1.0;
            let (up_, lo) = (s.top(x), s.lower(x));
            let (mid, hh) = (0.5 * (up_ + lo), 0.5 * (up_ - lo));
            for j in 0..PROF_NY {
                let y = -BURY + (1.0 + BURY) * j as f32 / (PROF_NY - 1) as f32;
                if hh <= 1e-4 || y < lo || y > up_ {
                    continue;
                }
                let cy = ((y - mid) / hh).clamp(-1.0, 1.0);
                for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
                    // the wall at that height: the section's side (a sea arch's square one rounded at its arrises
                    // as the mesh rounds it; a canyon arch's superellipse)
                    let cz = if neutral {
                        side * (1.0 - 0.06 * smooth(0.85, 1.0, cy.abs()) - 0.08 * smooth(0.6, 1.0, cy))
                    } else {
                        let sn = cy.abs().powf(1.0 / e);
                        side * (1.0 - sn * sn).max(0.0).sqrt().powf(e)
                    };
                    hw[k][i * PROF_NY + j] = ring(&s, v, neutral, x, cz, cy).0.z.abs();
                }
            }
            for (t, slot) in top[i].iter_mut().enumerate() {
                let cz = t as f32 / (PROF_NT - 1) as f32 * 2.0 - 1.0;
                let cz = if neutral { cz * (1.0 - 0.14) } else { cz.signum() * cz.abs().powf(e) * 0.9 };
                let p = ring(&s, v, neutral, x, cz, 1.0).0;
                *slot = (p.z, p.y);
            }
        }
        Prof { hw, top }
    }
    /// The half-width (unit) on the `side` (+1 or -1) of the fin at unit (x, y): 0 out of the rock.
    pub fn half_w(&self, x: f32, y: f32, side: f32) -> f32 {
        let fx = ((x.clamp(-1.0, 1.0) + 1.0) * 0.5 * (PROF_NX - 1) as f32).min((PROF_NX - 1) as f32 - 1e-3);
        let fy = (y + BURY) / (1.0 + BURY) * (PROF_NY - 1) as f32;
        if fy < 0.0 || fy > (PROF_NY - 1) as f32 {
            return 0.0;
        }
        let fy = fy.min((PROF_NY - 1) as f32 - 1e-3);
        let (i, j) = (fx as usize, fy as usize);
        let (tx, ty) = (fx - i as f32, fy - j as f32);
        let h = &self.hw[if side >= 0.0 { 0 } else { 1 }];
        let g = |a: usize, b: usize| h[a * PROF_NY + b];
        let a = g(i, j) + (g(i + 1, j) - g(i, j)) * tx;
        let b = g(i, j + 1) + (g(i + 1, j + 1) - g(i, j + 1)) * tx;
        // (where one corner has no rock the wall ends there: the nearest sample, not a blend into the air)
        if a == 0.0 || b == 0.0 { if ty < 0.5 { a } else { b } } else { a + (b - a) * ty }
    }
    /// The top (unit y) at unit (x, z) and how far z is out past the top's edge on that side (unit, 0 inside).
    pub fn top(&self, x: f32, z: f32) -> (f32, f32) {
        let fx = ((x.clamp(-1.0, 1.0) + 1.0) * 0.5 * (PROF_NX - 1) as f32).min((PROF_NX - 1) as f32 - 1e-3);
        let i = fx as usize;
        let tx = fx - i as f32;
        let at = |t: usize| {
            let (a, b) = (self.top[i][t], self.top[i + 1][t]);
            (a.0 + (b.0 - a.0) * tx, a.1 + (b.1 - a.1) * tx)
        };
        let (first, last) = (at(0), at(PROF_NT - 1));
        if z <= first.0 {
            return (first.1, first.0 - z);
        }
        if z >= last.0 {
            return (last.1, z - last.0);
        }
        let mut prev = first;
        for t in 1..PROF_NT {
            let c = at(t);
            if z <= c.0 {
                let f = (z - prev.0) / (c.0 - prev.0).max(1e-6);
                return (prev.1 + (c.1 - prev.1) * f, 0.0);
            }
            prev = c;
        }
        (last.1, 0.0)
    }
}

/// The collision profile of a fin shape (`neutral`: a sea arch's), built once.
pub fn prof(v: usize, neutral: bool) -> &'static Prof {
    static P: std::sync::OnceLock<Vec<Prof>> = std::sync::OnceLock::new();
    let all = P.get_or_init(|| (0..2 * VARIANTS).map(|k| Prof::build(k % VARIANTS, k >= VARIANTS)).collect());
    &all[(v % VARIANTS) + if neutral { VARIANTS } else { 0 }]
}

/// One arch on a body.
#[derive(Clone, Copy, Debug)]
pub struct Arch {
    /// the middle of the fin's base, body frame
    pub base: DVec3,
    /// along the fin, up, across it
    pub ex: DVec3,
    pub up: DVec3,
    pub ez: DVec3,
    /// width of the opening at the base, metres
    pub span: f32,
    pub variant: u8,
    /// a sea arch: grey mesh coloured `tint` (the region's rock); else red sandstone
    pub sea: bool,
    pub tint: [f32; 3],
}

impl Arch {
    pub fn shape(&self) -> Shape {
        shape(self.variant as usize)
    }
    /// (half-length, height, thickness) in metres.
    pub fn dims(&self) -> (f32, f32, f32) {
        let s = self.shape();
        (s.half * self.span, s.h * self.span, s.thick * self.span)
    }
    /// The top along the fin's middle line at x (unit): a sea arch's worn and stepped (`sea_top`).
    pub fn top(&self, x: f32) -> f32 {
        let t = self.shape().top(x);
        if self.sea { sea_top(self.variant as usize, x, t, 0.0) } else { t }
    }
    pub fn is_window(&self) -> bool {
        (self.variant as usize) < WINDOWS
    }
    /// A body-frame point in the fin's frame, metres.
    pub fn local(&self, p: DVec3) -> Vec3 {
        let d = p - self.base;
        Vec3::new(d.dot(self.ex) as f32, d.dot(self.up) as f32, d.dot(self.ez) as f32)
    }
    /// The rotation (columns) and scale of the unit mesh.
    pub fn frame(&self) -> (DMat3, Vec3) {
        let (hl, h, t) = self.dims();
        (DMat3::from_cols(self.ex, self.up, self.ez), Vec3::new(hl, h, t))
    }
    /// The top of the rock under a walker whose feet are at `p`, if they stand on it or can step onto
    /// it: how far the feet must rise to stand there (metres, up to `STEP`; negative when the top is
    /// below the feet).
    pub fn floor(&self, p: DVec3, radius: f32) -> Option<f32> {
        let (hl, h, t) = self.dims();
        let l = self.local(p);
        let x = l.x / hl;
        if x.abs() >= 1.0 {
            return None;
        }
        // the top as drawn there, across the fin too (a sea arch's worn steps); a walker stands on the rock while
        // their middle is over it (the top is rounded off at its edges)
        let (top, out) = prof(self.variant as usize, self.sea).top(x, l.z / t);
        if out * t > radius * 0.3 {
            return None;
        }
        // (where the top is under the base, the ground is usually higher: the larger of the two counts)
        let rise = top * h - l.y;
        (rise <= STEP && rise > -1.0).then_some(rise)
    }
    /// Push a walker (feet at `p`, `radius`, `height` tall) out of the rock: the smallest move along or
    /// across the fin, or down from under the bridge. Returns the moved point and whether the head hit
    /// the underside.
    pub fn push(&self, p: DVec3, radius: f32, height: f32) -> (DVec3, bool) {
        let s = self.shape();
        let (hl, h, t) = self.dims();
        let l = self.local(p);
        let r = radius;
        if l.x.abs() >= hl + r {
            return (p, false);
        }
        let x = (l.x / hl).clamp(-1.0, 1.0);
        let pr = prof(self.variant as usize, self.sea);
        let (top_u, _) = pr.top(x, l.z / t);
        let top = top_u * h;
        // standing on the rock, or above it
        if l.y >= top - STEP {
            return (p, false);
        }
        let lower = s.lower(x) * h;
        if l.y + height <= lower {
            return (p, false);
        }
        // the wall as drawn on this side, at the highest of the body's heights it reaches (from a step up off the
        // feet to the head, below the top): the walls bulge and are cut back in ledges
        let side = if l.z >= 0.0 { 1.0 } else { -1.0 };
        let (y0, y1) = ((l.y + STEP).max(lower), (l.y + height).min(top));
        let hw = (0..5).map(|k| pr.half_w(x, (y0 + (y1 - y0) * k as f32 / 4.0) / h, side)).fold(0.0f32, f32::max) * t;
        if hw <= 0.0 || l.z.abs() >= hw + r {
            return (p, false);
        }
        let mut best = (f32::MAX, Vec3::ZERO, false);
        let mut take = |d: f32, v: Vec3, ceil: bool| {
            if d < best.0 {
                best = (d, v, ceil);
            }
        };
        // out of the fin's side
        let dz = (hw + r - l.z.abs()) * l.z.signum();
        take(dz.abs(), Vec3::new(0.0, 0.0, dz), false);
        // into the opening, where it is high enough for the head
        let xa = s.open_at((l.y + height) / h) * hl - r;
        if xa > 0.0 && l.x.abs() > xa {
            let dx = (xa - l.x.abs()) * l.x.signum();
            take(dx.abs(), Vec3::new(dx, 0.0, 0.0), false);
        }
        // out past an end, to where the slope is low enough to step onto
        let mut xo = l.x.abs();
        while xo < hl + r && self.top((xo / hl).min(1.0)) * h > l.y + STEP {
            xo += 0.25;
        }
        let dx = (xo + r * 0.0 - l.x.abs()) * l.x.signum();
        take(dx.abs(), Vec3::new(dx, 0.0, 0.0), false);
        // a head into the underside of the bridge from below: back down
        if l.y < lower && l.y + height > lower {
            let dy = lower - (l.y + height);
            take(dy.abs(), Vec3::new(0.0, dy, 0.0), true);
        }
        let v = best.1;
        (p + self.ex * v.x as f64 + self.up * v.y as f64 + self.ez * v.z as f64, best.2)
    }
}

// ------------------------------------------------------------------ placement

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct CellKey {
    pub face: u8,
    pub x: u32,
    pub y: u32,
}

/// The cube-face lattice depth whose cells are about `CELL_M` across.
pub fn depth_for(radius: f64) -> u32 {
    ((radius * std::f64::consts::FRAC_PI_2 / CELL_M).log2().round().max(1.0)) as u32
}

pub fn cell_of(dir: DVec3, depth: u32) -> CellKey {
    let (face, u, v) = crate::terrain::dir_to_face_uv(dir.normalize_or_zero());
    let n = 1u64 << depth;
    let c = |t: f64| (((t + 1.0) * 0.5 * n as f64).floor() as i64).clamp(0, n as i64 - 1) as u32;
    CellKey { face: face as u8, x: c(u), y: c(v) }
}

/// How much canyon country is at a place: the `mesas` of its biome (0 elsewhere).
pub fn canyon_at(body: &BodyData, dir: DVec3, h: f32) -> f32 {
    if body.climate.is_none() || (body.has_water && h < body.sea_level) {
        return 0.0;
    }
    let name = body.biome_name(WPos::from_d(dir * body.radius), dir.as_vec3(), h, 0.0);
    crate::biomes::BIOMES.iter().find(|b| b.name == name).map(|b| b.mesas).unwrap_or(0.0)
}

/// The arch a cell holds, if any (the same every time for the same body and edits).
#[cfg(test)]
pub static STAGES: [std::sync::atomic::AtomicUsize; 5] = [const { std::sync::atomic::AtomicUsize::new(0) }; 5];
fn stage(_i: usize) {
    #[cfg(test)]
    STAGES[_i].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub fn cell_arch(key: CellKey, depth: u32, body: &BodyData, stamps: &Stamps) -> Option<Arch> {
    let r = body.radius;
    let geo = crate::forest::tile_geo(key.face as usize, depth, key.x, key.y, r);
    let (ex, up, ez) = (geo.frame.col(0), geo.frame.col(1), geo.frame.col(2));
    let cell = r * std::f64::consts::FRAC_PI_2 / (1u64 << depth) as f64;
    let id = (key.face as u32).wrapping_mul(0x9e37_79b9) ^ key.x.wrapping_mul(0x85eb_ca6b) ^ key.y.wrapping_mul(0xc2b2_ae35) ^ body.seed.wrapping_mul(0x27d4_eb2f);
    let dir_at = |o: DVec3| (geo.origin + o).normalize();
    let height = |d: DVec3| body.height_dir(d, stamps);
    let c0 = up;
    let mesas = canyon_at(body, c0, height(c0));
    if mesas <= 0.0 || rnd(id, 1) > CHANCE * mesas {
        return None;
    }
    for attempt in 0..3u32 {
        let off = ex * ((rnd(id, 10 + attempt) as f64 - 0.5) * 0.8 * cell) + ez * ((rnd(id, 20 + attempt) as f64 - 0.5) * 0.8 * cell);
        let p = geo.origin + off;
        let d0 = p.normalize();
        let h0 = height(d0);
        stage(0);
        if canyon_at(body, d0, h0) <= 0.0 {
            continue;
        }
        stage(1);
        // the way the ground falls away most within 70 m, with level ground behind
        let mut best: Option<(f32, DVec3)> = None;
        for k in 0..12 {
            let a = k as f64 / 12.0 * std::f64::consts::TAU;
            let dir = ex * a.cos() + ez * a.sin();
            let drop = h0 - height(dir_at(off + dir * 70.0));
            let behind = (h0 - height(dir_at(off - dir * 30.0))).abs();
            if drop > 18.0 && behind < 6.0 && best.is_none_or(|b| drop > b.0) {
                best = Some((drop, dir));
            }
        }
        let Some((_, out)) = best else { continue };
        stage(2);
        // the rim: where the drop starts
        let mut edge = 0.0;
        let mut e = 4.0;
        while e <= 70.0 {
            if h0 - height(dir_at(off + out * e)) > 3.0 {
                edge = e;
                break;
            }
            e += 4.0;
        }
        if edge <= 0.0 {
            continue;
        }
        stage(3);
        let along = up.cross(out).normalize();
        // windows in a fin are small, arches from small to great: try the size drawn, then smaller ones
        let window = rnd(id, 30 + attempt) < 0.4;
        let variant = if window { (hash(id, 40 + attempt) % WINDOWS as u32) as usize } else { WINDOWS + (hash(id, 40 + attempt) % (VARIANTS - WINDOWS) as u32) as usize };
        let s = shape(variant);
        let mut span = if window { 2.0 + 4.0 * rnd(id, 50 + attempt) } else { 8.0 * 7.5f32.powf(rnd(id, 50 + attempt).powf(1.6)) };
        while span >= if window { 1.8 } else { 6.0 } {
            let (hl, hgt, th) = (s.half * span, s.h * span, s.thick * span);
            let set = (edge - 0.5 * th as f64 - 1.5).max(0.0);
            let centre = off + out * set;
            // level enough along the fin: its level top on ground within a quarter of its height; the ends
            // may run onto higher ground (they are buried) but not off over a drop deeper than the fin is buried
            let gs: Vec<(f32, f32)> = (0..=16)
                .map(|i| {
                    let x = i as f32 / 8.0 - 1.0;
                    (x, height(dir_at(centre + along * (x * hl) as f64)))
                })
                .collect();
            let flat: Vec<f32> = gs.iter().filter(|(x, _)| x.abs() <= s.flat.max(0.13)).map(|g| g.1).collect();
            let lo = flat.iter().copied().fold(f32::MAX, f32::min);
            let hi = flat.iter().copied().fold(f32::MIN, f32::max);
            let y0 = lo - 0.3;
            let deep = gs.iter().all(|(_, g)| *g > y0 - 0.4 * hgt);
            if hi - lo < 0.25 * hgt && deep {
                stage(4);
                let dir = dir_at(centre);
                let base = dir * (r + y0 as f64);
                let ez2 = along.cross(dir).normalize();
                return Some(Arch { base, ex: along, up: dir, ez: ez2, span, variant: variant as u8, sea: false, tint: [1.0; 3] });
            }
            span *= 0.7;
        }
    }
    None
}

// ------------------------------------------------------------------ the arches in reach

/// The placed rock of one cell: canyon arches, sea arches and sea stacks.
#[derive(Clone, Default, Debug)]
pub struct Cell {
    pub arches: Vec<Arch>,
    pub stacks: Vec<crate::seastacks::Stack>,
    /// blocks fallen into the sea at the feet of the stacks and sea arches
    pub blocks: Vec<crate::seastacks::Block>,
    /// (ground agent) cave mouths at the feet of the walls (caves.rs)
    pub caves: Vec<crate::caves::Cave>,
}

/// Everything a cell holds (the same every time for the same body and edits).
pub fn cell_rocks(key: CellKey, depth: u32, body: &BodyData, stamps: &Stamps) -> Cell {
    let mut c = Cell::default();
    c.arches.extend(cell_arch(key, depth, body, stamps));
    crate::seastacks::cell_coast(key, depth, body, stamps, &mut c);
    crate::caves::cell_caves(key, depth, body, stamps, &mut c.caves);
    c
}

/// Keep plants out of the rock: drop the trees, shrubs, stones and litter of a tile that stand in or under an arch
/// (or a sea stack) and lay a few fallen blocks round its feet. `out` is in the tile's frame.
pub fn clear_tile(key: crate::forest::TileKey, depth: u32, body: &BodyData, stamps: &Stamps, out: &mut Vec<crate::forest::Instance>) {
    use crate::treegen::{ARCH_DRYBOULDER, ARCH_FAUNA};
    if body.climate.is_none() {
        return;
    }
    let r = body.radius;
    let tile = r * std::f64::consts::FRAC_PI_2 / (1u64 << depth) as f64;
    // (far tiles: the trees there are too small to show through a rock, and finding the cells costs)
    if tile > 2600.0 {
        return;
    }
    let geo = crate::forest::tile_geo(key.face as usize, depth, key.x, key.y, r);
    let cdepth = depth_for(r);
    let (ex, ez) = (geo.frame.col(0), geo.frame.col(2));
    let mut keys = vec![];
    let reach = tile * 0.5 + 300.0;
    let n = (reach / 400.0).ceil() as i32;
    for j in -n..=n {
        for i in -n..=n {
            let k = cell_of(geo.origin + ex * (i as f64 * reach / n as f64) + ez * (j as f64 * reach / n as f64), cdepth);
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
    }
    // (ground agent) nothing grows in the water of a cenote (shape.rs, field_extra): where the tile is in warm karst,
    // the plants whose spot is on one's floor go
    let up = geo.frame.col(1);
    if let Some((k, t, _, _)) = body.karst_at(WPos::from_d(up * r), up.as_vec3()) {
        if t > 0.1 {
            let seed = body.seed ^ 0xca55;
            out.retain(|inst| {
                let p = WPos::from_d(geo.frame * Vec3::from(inst.pos).as_dvec3() + geo.origin);
                let dc = crate::shape::karst_cell(p, 7, seed);
                !(dc.w < 0.125 && dc.y < 0.8 * k && dc.x < 0.9 * (0.12 + 0.2 * dc.z))
            });
        }
    }
    let mut rocks: Vec<Arch> = vec![];
    let mut caves: Vec<crate::caves::Cave> = vec![];
    for k in keys {
        let c = cell_rocks(k, cdepth, body, stamps);
        rocks.extend(c.arches);
        caves.extend(c.caves);
    }
    if rocks.is_empty() && caves.is_empty() {
        return;
    }
    let to_body = |p: Vec3| geo.frame * p.as_dvec3() + geo.origin;
    let inv = geo.frame.transpose();
    // (no plant grows out of a cave mouth's buttress or in front of its opening)
    for c in &caves {
        let (_, _, f) = c.dims();
        // (the buttress flares to about 2 widths across where it runs into the wall)
        let half_x = 2.0 * c.w + 1.0;
        out.retain(|inst| {
            if inst.arch() == ARCH_FAUNA {
                return true;
            }
            let d = to_body(Vec3::from(inst.pos)) - c.base;
            let (x, z) = (d.dot(c.ex) as f32, d.dot(c.ez) as f32);
            !(x.abs() < half_x && z > -1.5 * c.w && z < f + 2.0 + 0.3 * c.w)
        });
    }
    for a in &rocks {
        let (hl, h, t) = a.dims();
        let apron = 2.5 + 0.06 * a.span;
        let half_x = hl + apron;
        let half_z = 0.5 * t + apron;
        let before = out.len();
        out.retain(|inst| {
            if inst.arch() == ARCH_FAUNA {
                return true;
            }
            let l = a.local(to_body(Vec3::from(inst.pos)));
            !(l.x.abs() < half_x && l.z.abs() < half_z && l.y < h + 2.0)
        });
        if before == out.len() && (a.base.normalize() * r).distance(geo.origin) > tile * 1.0 + hl as f64 {
            continue;
        }
        // fallen blocks round the feet of the fin, where they lie in this tile (a sea arch's lie in the water: they
        // are placed with it, seastacks.rs)
        if a.sea {
            continue;
        }
        let s = a.shape();
        let id = (a.base.x.to_bits() ^ a.base.z.to_bits().rotate_left(21)) as u32;
        let stone = ARCH_DRYBOULDER;
        let blocks = 6 + (a.span / 6.0) as u32;
        for k in 0..blocks.min(24) {
            let side = if rnd(id, 200 + k) < 0.5 { -1.0 } else { 1.0 };
            let x = (rnd(id, 230 + k) * 2.0 - 1.0) * (s.flat + 0.6 * (1.0 - s.flat)) * hl;
            let z = side * (0.5 * s.half_w(x / hl, 0.0) * t * 2.0 + 0.6 + 2.5 * rnd(id, 260 + k));
            let w = a.base + a.ex * x as f64 + a.ez * z as f64;
            let d = w.normalize();
            let g = body.height_dir(d, stamps);
            if body.has_water && g < body.sea_level - 0.5 && !a.sea {
                continue;
            }
            // (each block in the one tile it lies in)
            let ck = cell_of(d, depth);
            if (ck.face, ck.x, ck.y) != (key.face, key.x, key.y) {
                continue;
            }
            let lp = (inv * (d * (r + g as f64) - geo.origin)).as_vec3();
            let sc = crate::forest::Instance::quantize_scale((0.35 + 0.9 * rnd(id, 290 + k).powf(2.0)) * (0.6 + 0.02 * a.span).min(1.6));
            out.push(crate::forest::Instance::new(lp - Vec3::Y * 0.15 * sc, stone, rnd(id, 320 + k), sc));
        }
    }
}

struct CellResult {
    key: CellKey,
    tag: usize,
    cell: Cell,
}

/// The arches round the camera: cells worked out on worker threads, kept while in reach.
pub struct Arches {
    cells: HashMap<CellKey, Cell>,
    pending: HashSet<CellKey>,
    tx: Sender<CellResult>,
    rx: Receiver<CellResult>,
    /// the body and edits the cells were worked out for
    tag: usize,
    depth: u32,
    last_scan: Option<DVec3>,
    wanted: Vec<CellKey>,
    /// how far from the camera arches are found and drawn, metres
    pub reach: f64,
}

impl Default for Arches {
    fn default() -> Self {
        let (tx, rx) = unbounded();
        Arches { cells: HashMap::new(), pending: HashSet::new(), tx, rx, tag: 0, depth: 0, last_scan: None, wanted: vec![], reach: 12_000.0 }
    }
}

impl Arches {
    /// Find the cells round `cam` (body frame) and collect finished ones.
    pub fn update(&mut self, cam: DVec3, body: &Arc<BodyData>, stamps: &Arc<Stamps>) {
        let tag = Arc::as_ptr(body) as usize ^ (Arc::as_ptr(stamps) as usize).rotate_left(17);
        if tag != self.tag {
            self.tag = tag;
            self.cells.clear();
            self.pending.clear();
            self.wanted.clear();
            self.last_scan = None;
            self.depth = depth_for(body.radius);
        }
        while let Ok(r) = self.rx.try_recv() {
            self.pending.remove(&r.key);
            if r.tag == self.tag {
                self.cells.insert(r.key, r.cell);
            }
        }
        if body.climate.is_none() {
            return;
        }
        let r = body.radius;
        let cam_s = cam.normalize_or_zero() * r;
        if cam_s == DVec3::ZERO || cam.length() - r > self.reach * 2.0 {
            return;
        }
        if self.last_scan.is_none_or(|q| q.distance(cam_s) > 150.0) {
            self.last_scan = Some(cam_s);
            let keep = self.reach * 1.3 + CELL_M;
            let depth = self.depth;
            self.cells.retain(|k, _| {
                let g = crate::forest::tile_geo(k.face as usize, depth, k.x, k.y, r);
                g.origin.distance(cam_s) < keep
            });
            // the cells under a grid of points round the camera, nearest first
            let up = cam_s.normalize();
            let e = up.any_orthonormal_vector();
            let s = up.cross(e);
            let step = CELL_M * 0.45;
            let n = (self.reach / step).ceil() as i32;
            let mut seen = HashSet::new();
            let mut want = vec![];
            for j in -n..=n {
                for i in -n..=n {
                    let o = e * (i as f64 * step) + s * (j as f64 * step);
                    let d2 = o.length_squared();
                    if d2 > self.reach * self.reach {
                        continue;
                    }
                    let k = cell_of(cam_s + o, depth);
                    if seen.insert(k) && !self.cells.contains_key(&k) {
                        want.push((d2, k));
                    }
                }
            }
            want.sort_by(|a, b| b.0.total_cmp(&a.0));
            self.wanted = want.into_iter().map(|w| w.1).collect();
        }
        while self.pending.len() < 16 {
            let Some(k) = self.wanted.pop() else { break };
            if self.cells.contains_key(&k) || !self.pending.insert(k) {
                continue;
            }
            let (tx, tag, depth) = (self.tx.clone(), self.tag, self.depth);
            let (body, stamps) = (body.clone(), stamps.clone());
            rayon::spawn(move || {
                let cell = crate::robust::guard("a rock cell", || cell_rocks(k, depth, &body, &stamps)).unwrap_or_default();
                let _ = tx.send(CellResult { key: k, tag, cell });
            });
        }
    }

    /// The arches within `dist` metres of `p` (body frame).
    pub fn near(&self, p: DVec3, dist: f64) -> Vec<Arch> {
        self.cells.values().flat_map(|c| c.arches.iter()).filter(|a| a.base.distance(p) < dist + (a.dims().0 as f64)).copied().collect()
    }

    /// The sea stacks within `dist` metres of `p` (body frame).
    pub fn near_stacks(&self, p: DVec3, dist: f64) -> Vec<crate::seastacks::Stack> {
        self.cells.values().flat_map(|c| c.stacks.iter()).filter(|s| s.base.distance(p) < dist + s.radius as f64 * 2.0).copied().collect()
    }

    /// The fallen sea blocks within `dist` metres of `p` (body frame).
    pub fn near_blocks(&self, p: DVec3, dist: f64) -> Vec<crate::seastacks::Block> {
        self.cells.values().flat_map(|c| c.blocks.iter()).filter(|b| b.centre.distance(p) < dist).copied().collect()
    }

    /// (ground agent) The cave mouths within `dist` metres of `p` (body frame).
    pub fn near_caves(&self, p: DVec3, dist: f64) -> Vec<crate::caves::Cave> {
        self.cells.values().flat_map(|c| c.caves.iter()).filter(|c| c.base.distance(p) < dist).copied().collect()
    }

    pub fn count(&self) -> usize {
        self.cells.values().map(|c| c.arches.len()).sum()
    }
}

/// The name of an arch mesh among the entity meshes.
pub fn mesh_name(variant: usize, lod: u32, sea: bool) -> String {
    format!("rockarch:{}{variant}:{lod}", if sea { "s" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arch(v: u8, span: f32) -> Arch {
        Arch { base: DVec3::new(0.0, 1000.0, 0.0), ex: DVec3::X, up: DVec3::Y, ez: DVec3::Z, span, variant: v, sea: false, tint: [1.0; 3] }
    }

    /// The opening is a span wide at the base, lies inside the level top, and the ends are walkable.
    #[test]
    fn shapes_are_sound() {
        for v in 0..VARIANTS {
            let s = shape(v);
            let w = 2.0 * s.open_at(0.0) * s.half;
            assert!((w - 1.0).abs() < 1e-3, "variant {v}: opening {w}");
            assert!(s.a < s.flat, "variant {v}: opening past the level top");
            assert!(s.lower(0.0) < 1.0 - 0.05, "variant {v}: no bridge");
            // steepest end slope in metres per metre
            let mut steep = 0.0f32;
            for i in 0..200 {
                let x0 = i as f32 / 200.0;
                let x1 = x0 + 0.005;
                steep = steep.max(((s.top(x0) - s.top(x1)) * s.h) / ((x1 - x0) * s.half));
            }
            assert!(steep < 1.1, "variant {v}: ends too steep to walk ({steep})");
        }
    }

    /// A walker can stand on the bridge, walk under it, and is pushed out of a pier.
    #[test]
    fn walkers_stand_on_it_and_pass_under() {
        let a = arch(4, 20.0);
        let (hl, h, _) = a.dims();
        // on top of the bridge
        // (the top as drawn: the beds and lumps of the rock stand a little over the smooth fin)
        let drawn = prof(4, false).top(0.0, 0.0).0 * h;
        assert!((drawn - h).abs() < 0.05 * h, "the drawn top is near the fin's: {drawn} {h}");
        let top = DVec3::new(0.0, 1000.0 + drawn as f64 + 0.2, 0.0);
        let f = a.floor(top, 0.4).expect("stands on the bridge");
        assert!((f + 0.2).abs() < 1e-3);
        // under it: no floor, no push
        let under = DVec3::new(0.0, 1000.0, 0.0);
        assert!(a.floor(under, 0.4).is_none());
        assert_eq!(a.push(under, 0.4, 1.7).0, under);
        // inside a pier: pushed out by less than the fin is thick
        let s = a.shape();
        let px = (s.a + (s.flat - s.a) * 0.5) * hl;
        let inp = DVec3::new(px as f64, 1001.0, 0.1);
        let (out, _) = a.push(inp, 0.4, 1.7);
        assert!(out.distance(inp) > 0.1 && out.distance(inp) < 1.0 + a.dims().2 as f64, "{out:?}");
        let (again, _) = a.push(out, 0.4, 1.7);
        assert!(again.distance(out) < 1e-3, "pushed out once is out");
        // at the foot of an end a walker can step on
        let xf = (0..1000).map(|i| i as f32 / 1000.0).find(|&x| s.top(x) * h < 1.0).unwrap();
        let foot = DVec3::new((hl * xf) as f64, 1000.0 + (prof(4, false).top(xf, 0.0).0 * h) as f64 - 0.3, 0.0);
        assert!(a.floor(foot, 0.4).is_some());
        // a sea arch: the walker stands on the worn, stepped top as it is drawn, not on the smooth fin
        let sa = Arch { sea: true, ..arch(6, 20.0) };
        let (hl, h, _) = sa.dims();
        for i in 0..40 {
            let x = -0.9 + 1.8 * i as f32 / 39.0;
            let t = sa.top(x);
            assert!(t <= sa.shape().top(x) + 1e-6 && t > sa.shape().lower(x));
            let p = DVec3::new((x * hl) as f64, 1000.0 + (t * h) as f64 + 0.1, 0.0);
            let f = sa.floor(p, 0.4).expect("stands on the sea arch's top");
            // (the collision samples the drawn top: off by no more than the samples' spacing across a step's riser)
            assert!((f + 0.1).abs() < 0.05 * h, "x {x}: {f}");
        }
        let near = (0..400).filter(|i| {
            let x = -0.9 + 1.8 * *i as f32 / 399.0;
            (prof(6, true).top(x, 0.0).0 - sa.top(x)).abs() < 0.01
        });
        assert!(near.count() > 360, "the sampled top follows the drawn steps");
    }

    #[test]
    fn meshes_are_closed_tubes_facing_out() {
        for v in [0, 5] {
            let m = mesh(v, 1, v == 5);
            assert!(!m.indices.is_empty() && m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
            let (lo, hi) = m.bounds();
            assert!(lo.x >= -1.01 && hi.x <= 1.01 && lo.y >= -0.6 && hi.y <= 1.1, "{lo:?} {hi:?}");
        }
    }

    /// The arches round a site and how long a cell takes:
    /// `SITE=-18.99,-105.73 SEED=7 SPAN=6000 cargo test --release arches_map -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn arches_map() {
        use crate::universe::{Cosmos, Universe};
        let (lat, lon): (f64, f64) = match std::env::var("SITE") { Ok(v) => { let p: Vec<f64> = v.split(',').map(|x| x.parse().unwrap()).collect(); (p[0], p[1]) } _ => (-18.990075745458462, -105.73077439037408) };
        let span: f64 = std::env::var("SPAN").ok().and_then(|v| v.parse().ok()).unwrap_or(5000.0);
        let seed: u32 = std::env::var("SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(7);
        let mut u = Universe::default_system(seed, 320_000.0);
        let terra = u.system_mut().unwrap().bodies.iter_mut().find(|b| b.name == "Terra").unwrap();
        terra.biomes = Some(crate::biomes::BiomeSel::Name("all".into()));
        let cosmos = Cosmos::build(u, seed, 40.0).unwrap();
        let site = cosmos.site(cosmos.home, lat, lon);
        let body = cosmos.bodies[cosmos.home].data.clone();
        let depth = depth_for(body.radius);
        let mut seen = HashSet::new();
        let (mut n, mut cells, mut ms, mut canyon) = (0, 0, 0.0, 0);
        let step = 450.0;
        let k = (span / step) as i32;
        for j in -k..=k {
            for i in -k..=k {
                let d = site.dir(i as f64 * step, j as f64 * step);
                let key = cell_of(d, depth);
                if !seen.insert(key) {
                    continue;
                }
                cells += 1;
                let g = crate::forest::tile_geo(key.face as usize, depth, key.x, key.y, body.radius);
                let up = g.frame.col(1);
                if canyon_at(&body, up, body.height_dir(up, crate::procgen::Stamps::none())) > 0.0 { canyon += 1; }
                let t = std::time::Instant::now();
                let c = cell_rocks(key, depth, &body, crate::procgen::Stamps::none());
                ms += t.elapsed().as_secs_f64() * 1000.0;
                let xz = |b: DVec3| {
                    let rel = b.normalize() * body.radius - site.up * site.radius;
                    (rel.dot(site.east), rel.dot(site.south))
                };
                for a in &c.arches {
                    n += 1;
                    let (x, z) = xz(a.base);
                    let (hl, h, t) = a.dims();
                    println!("{} v{} span {:.1} at {:.0},{:.0} ground {:.1}  len {:.0} h {:.1} t {:.1}  along {:.2},{:.2}", if a.sea { "sea arch" } else { "arch" }, a.variant, a.span, x, z, a.base.length() - body.radius, 2.0 * hl, h, t, a.ex.dot(site.east), a.ex.dot(site.south));
                }
                for st in &c.stacks {
                    n += 1;
                    let (x, z) = xz(st.base);
                    println!("stack v{} r {:.1} h {:.1} at {:.0},{:.0} tint {:?}", st.variant, st.radius, st.height, x, z, st.tint);
                }
                if !c.blocks.is_empty() {
                    let (x, z) = xz(c.blocks[0].centre);
                    println!("  {} fallen blocks, first at {:.0},{:.0}, tops {:?}", c.blocks.len(), x, z, c.blocks.iter().map(|b| (b.above + b.half.y * 10.0).round() / 10.0).collect::<Vec<_>>());
                }
            }
        }
        println!("coast {:?}", crate::seastacks::STAGES.iter().map(|a| a.load(std::sync::atomic::Ordering::Relaxed)).collect::<Vec<_>>());
        println!("stages {:?}", STAGES.iter().map(|a| a.load(std::sync::atomic::Ordering::Relaxed)).collect::<Vec<_>>());
        println!("{n} arches in {cells} cells ({canyon} of canyon country), {:.2} ms a cell", ms / cells.max(1) as f64);
    }

    /// No tree, shrub or stone stands in or under the big arch by the canyonlands site, and blocks lie round its feet.
    #[test]
    fn plants_keep_out_of_an_arch() {
        use crate::forest::{generate_tile, lattice_of, TileKey, TREE_CELL, TREE_TILE};
        use crate::treegen::{ARCH_DRYBOULDER, ARCH_FAUNA};
        use crate::universe::{Cosmos, Universe};
        let mut u = Universe::default_system(7, 320_000.0);
        u.system_mut().unwrap().bodies.iter_mut().find(|b| b.name == "Terra").unwrap().biomes = Some(crate::biomes::BiomeSel::Name("all".into()));
        let cosmos = Cosmos::build(u, 7, 40.0).unwrap();
        let site = cosmos.site(cosmos.home, -18.990075745458462, -105.73077439037408);
        let body = cosmos.bodies[cosmos.home].data.clone();
        // (an arch on low ground, where the shape of the high mountains, `crest_breakup`, does not reach; if the ground
        // changes and it is gone, `arches_map` lists the others)
        let d0 = site.dir(-11699.0, -626.0);
        let a = cell_rocks(cell_of(d0, depth_for(body.radius)), depth_for(body.radius), &body, crate::procgen::Stamps::none()).arches[0];
        let (hl, h, t) = a.dims();
        let (depth, cells) = lattice_of(body.radius, TREE_TILE, TREE_CELL);
        let (face, u0, v0) = crate::terrain::dir_to_face_uv(a.base.normalize());
        let s = 2.0 / (1u64 << depth) as f64;
        let (tx, ty) = (((u0 + 1.0) / s) as i64, ((v0 + 1.0) / s) as i64);
        let (mut inside, mut blocks, mut near) = (0, 0, 0);
        for dy in -2..=2 {
            for dx in -2..=2 {
                let key = TileKey { layer: 0, face: face as u8, x: (tx + dx) as u32, y: (ty + dy) as u32 };
                let geo = crate::forest::tile_geo(face, depth, key.x, key.y, body.radius);
                for i in generate_tile(key, depth, cells, &body, crate::procgen::Stamps::none()) {
                    let l = a.local(geo.frame * Vec3::from(i.pos).as_dvec3() + geo.origin);
                    if l.x.abs() < hl + 2.0 && l.z.abs() < 0.5 * t + 4.0 && l.y < h && i.arch() == ARCH_DRYBOULDER {
                        blocks += 1;
                    } else if l.x.abs() < hl + 2.0 && l.z.abs() < 0.5 * t + 2.0 && l.y < h {
                        if i.arch() != ARCH_FAUNA {
                            inside += 1;
                        }
                    } else if l.x.abs() < hl + 30.0 && l.z.abs() < 0.5 * t + 30.0 && i.arch() != ARCH_FAUNA {
                        near += 1;
                    }
                }
            }
        }
        println!("arch span {:.0}: {inside} plants inside, {blocks} blocks at its feet, {near} plants round it", a.span);
        assert_eq!(inside, 0, "plants in or under the arch");
        assert!(blocks >= 4, "fallen blocks round the feet: {blocks}");
    }
}
