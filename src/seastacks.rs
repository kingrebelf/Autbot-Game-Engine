//! Sea stacks (AUDIT W11): pillars, stumps and arches of rock standing off cliffed coasts, where the sea has cut
//! the cliff back and left its harder parts behind.
//!
//! Like the canyon arches (`arches.rs`) they are placed rock, not part of the height field, in the same cells of
//! about a kilometre. A cell tries for a group of them only on an exposed, cliffed coast: a point in shallow water
//! with a cliff rising behind it within a short way, open sea in front and to the sides (no calm bays), and no
//! sandy beach, marsh or mangrove on the shore. A group is a main stack (a pillar, or a sea arch parallel to the
//! shore) with a stump or two beside it. The rock takes the colour of the region's rock (`BodyData::rock_kind`).
//!
//! A stack's shape lives in unit space: y from the water line (0) to its top (1), buried to -0.5 under the sea
//! floor, radius 1 at the water line; it is scaled by its radius across and its height up. A wave-cut notch runs
//! round it at the water line, and a collar of broken white water lies round its foot (a separate mesh, a metre
//! tall whatever the stack's size); the water shader adds the surf on the seaward face and the wake in the lee of
//! the nearest ones (`sea`, water.wgsl stack_surf).

use crate::arches::{Arch, Cell, CellKey};
use crate::procgen::{BodyData, Stamps, WPos};
use crate::treegen::{Mesh, MAT_SOLID};
use glam::{DMat3, DVec3, Vec3};
use std::f32::consts::TAU;

pub const VARIANTS: usize = 6;
const PILLARS: usize = 4;
/// How far a stack reaches under the sea floor, in heights.
const BURY: f32 = 0.5;
/// How high a walker (or a swimmer climbing out) steps up onto the top.
const STEP: f32 = 0.6;

/// Radius at the top (per radius at the water line), lean (top offset per radius), a step in the profile (at
/// this height, to this share), how ragged the top is.
const TABLE: [[f32; 5]; VARIANTS] = [
    [0.92, 0.00, 0.00, 1.00, 0.10],
    [0.62, 0.30, 0.00, 1.00, 0.14],
    [0.80, 0.05, 0.55, 0.68, 0.12],
    [0.50, 0.10, 0.00, 1.00, 0.22],
    [0.95, 0.00, 0.00, 1.00, 0.12],
    [0.75, 0.00, 0.00, 1.00, 0.45],
];
/// The cut of each shape: faces round it (its joints), how far it is drawn out along x, the thickness of its beds
/// (in heights) and how deep the flutes run down its faces. 0 a broad block, 1 a leaning pillar, 2 a tiered pillar,
/// 3 a needle, 4 a flat stump, 5 a ragged stump.
const CUT: [(usize, f32, f32, f32); VARIANTS] = [
    (5, 1.18, 0.070, 0.025),
    (6, 1.00, 0.055, 0.045),
    (7, 1.08, 0.050, 0.035),
    (6, 1.00, 0.042, 0.055),
    (5, 1.12, 0.150, 0.030),
    (6, 1.06, 0.130, 0.040),
];

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash(a: u32, b: u32) -> u32 {
    crate::procgen::hash3(a as i32, b as i32, 0x5eac, 0x57a)
}

fn rnd(a: u32, b: u32) -> f32 {
    (hash(a, b) >> 8) as f32 / 16_777_216.0
}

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

/// The mean radius of a stack at unit height `y` (radius 1 at the water line), without its faces and beds.
pub fn profile(v: usize, y: f32) -> f32 {
    let [top, _, step_at, step_k, _] = TABLE[v % VARIANTS];
    let mut r = if y < 0.0 {
        // (under water it widens into its platform)
        1.0 + 0.35 * (-y / BURY)
    } else {
        1.0 + (top - 1.0) * smooth(0.0, 1.0, y).powf(0.8)
    };
    // the wave-cut notch: a hollow at the water line under a sharp roof
    let notch = if y < 0.02 { 1.0 - smooth(0.0, 0.05, 0.02 - y) } else { 1.0 - smooth(0.0, 0.018, y - 0.02) };
    r *= 1.0 - 0.24 * notch;
    if step_at > 0.0 {
        r *= 1.0 + (step_k - 1.0) * smooth(step_at - 0.012, step_at + 0.012, y);
    }
    r
}

/// The centre of a stack's section at unit height `y` (a leaning stack's top stands off its foot).
fn lean(v: usize, y: f32) -> f32 {
    TABLE[v % VARIANTS][1] * y.max(0.0).powf(1.6)
}

/// The bed a unit height falls in, and how far up it (0..1). The beds run from about half to one and a half times
/// the shape's mean thickness (a warp of the height that never turns back).
fn bed(v: usize, y: f32) -> (i32, f32) {
    let t = CUT[v % VARIANTS].2;
    let x = y / t;
    let w = x + 0.5 * vnoise(Vec3::new(x * 0.45, 0.5, 0.5), 0x5eb + v as u32);
    let b = w.floor();
    (b as i32, w - b)
}

/// The unit height of the foot of bed `b` (the inverse of `bed`'s warp, by bisection).
fn bed_foot(v: usize, b: i32) -> f32 {
    let t = CUT[v % VARIANTS].2;
    let (mut lo, mut hi) = ((b as f32 - 2.0) * t, (b as f32 + 2.0) * t);
    for _ in 0..30 {
        let mid = 0.5 * (lo + hi);
        if bed(v, mid).0 < b {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

/// The joint faces round the stack at unit height `y`: the face a direction `a` (radians) meets, and its distance
/// along `a` (radius 1 for the mean). Every three beds the faces shift a little in and out and turn a little, so the
/// faces step and overhang up the stack.
fn faces(v: usize, a: f32, y: f32) -> (usize, f32) {
    let (n, ..) = CUT[v % VARIANTS];
    let seed = 0x57ac + v as u32 * 97;
    // (the joint blocks are one to four beds tall, each its own)
    let b = bed(v, y).0;
    let g = ((b as f32 + 3.0 * rnd(seed, 3)) / (1.0 + 3.0 * rnd(seed + (b.div_euclid(4) as u32 & 255), 4))).floor() as i32 as u32;
    let turn = (rnd(seed.wrapping_add(g), 7) - 0.5) * 0.30;
    let (mut best, mut at) = (f32::MAX, 0usize);
    // (the faces meet in rounded arrises: a soft minimum over them)
    let k = 0.025;
    let mut sum = 0.0f32;
    let mut ds = [f32::MAX; 8];
    for i in 0..n {
        let th = (i as f32 + 0.5 * (rnd(seed, 20 + i as u32) - 0.5)) / n as f32 * TAU + turn;
        let c = (a - th).cos();
        if c > 0.05 {
            // (not every face moves with the block: some joints run on through it)
            let moves = rnd(seed.wrapping_add(g.wrapping_mul(17)), 60 + i as u32) < 0.6;
            let gg = if moves { g } else { g / 3 };
            let d = 0.9 * (1.0 + 0.12 * (rnd(seed.wrapping_add(gg.wrapping_mul(31)), 40 + i as u32) - 0.5)) / c;
            ds[i] = d;
            if d < best {
                best = d;
                at = i;
            }
        }
    }
    for d in ds.iter().take(n) {
        if *d < f32::MAX {
            sum += (-(d - best) / k).exp();
        }
    }
    (at, best - k * sum.ln())
}

/// How far a stack's beds stand above the level at angle `a` (unit heights): they dip a little one way and wander,
/// so the ledges run tilted and wavy round it; none at the water line.
fn tilt(v: usize, a: f32, yt: f32) -> f32 {
    let seed = 0x57ac + v as u32 * 97;
    let dip = 0.015 + 0.035 * rnd(seed, 11);
    let dir = rnd(seed, 12) * TAU;
    let t = CUT[v % VARIANTS].2;
    (dip * (a - dir).cos() + 0.35 * t * vnoise(Vec3::new(a.cos() * 1.3, yt * 2.0, a.sin() * 1.3), seed + 13)) * smooth(0.03, 0.12, yt)
}

/// The point of a stack's surface towards angle `a` at bed height `yt` (the height in the tilted beds; the point
/// stands `tilt` lower), before the ragged top cuts it.
fn surface(v: usize, a: f32, yt: f32) -> Vec3 {
    let (_, sx, _, flute) = CUT[v % VARIANTS];
    let seed = 0x57ac + v as u32 * 97;
    let y = yt - tilt(v, a, yt);
    let (face, d) = faces(v, a, yt);
    let (b, f) = bed(v, yt);
    // soft beds weather back under the hard ones: a recess at the foot of each, under the ledge of the one below;
    // a recess fades out round the stack and comes back (the beds pinch out)
    let soft = rnd(seed + 5, b as u32 & 1023);
    let pinch = smooth(-0.35, 0.35, vnoise(Vec3::new(a.cos() * 1.7, b as f32 * 0.71, a.sin() * 1.7), seed + 14));
    let ledge = 1.0 - 0.08 * smooth(0.4, 1.0, soft) * pinch * (1.0 - smooth(0.0, 0.5, f));
    let shift = 1.0 + 0.03 * (rnd(seed + 6, b as u32 & 1023) - 0.5) * pinch;
    // flutes: shallow grooves straight down the faces where the rain and the spray run
    let m = (11 + 2 * v) as f32;
    let fl = 1.0 - flute * (0.5 + 0.5 * (a * m + 0.6 * vnoise(Vec3::new(0.0, y * 3.0, a), seed + 8)).cos()).powf(6.0);
    // rounded erosion: broad hollows and bulges, and the rough skin
    let (ca, sa) = (a.cos(), a.sin());
    let erode = 0.05 * vnoise(Vec3::new(ca * 2.2, y * 5.0, sa * 2.2), seed + 15) + 0.03 * vnoise(Vec3::new(ca * 4.0, y * 14.0, sa * 4.0), seed + 1);
    // broken corners: where two faces meet, chips and bites out of the arris
    let (_, d_off) = faces(v, a + 0.12, yt);
    let (face2, _) = faces(v, a + 0.12, yt);
    let corner = if face2 != face { 1.0 } else { 1.0 - smooth(0.0, 0.06, (d_off - d).abs()) };
    let chip = corner * smooth(0.0, 0.6, vnoise(Vec3::new(ca * 6.0, y * 9.0, sa * 6.0), seed + 16)) * 0.09;
    let r = profile(v, y) * d * ledge * shift * fl * (1.0 + erode) * (1.0 - chip);
    Vec3::new(lean(v, y) + ca * r * sx, y, sa * r / sx)
}

/// A stack's rock in unit space: rings of points up it, closed by a ragged cap. `lod` 0 near, 1 far. Jointed flat
/// faces that step out and in every few beds, bed ledges over soft recesses, flutes, a wave-cut notch and a top in
/// steps; flat shaded at the joints and ledges (normals smoothed only across a face). Grey, darker and wet near the
/// water; the entity colour gives the region's rock and entity.wgsl `sea_rock` the texture.
pub fn mesh(v: usize, lod: u32) -> Mesh {
    let (_, _, t, _) = CUT[v % VARIANTS];
    let k = if lod == 0 { 44usize } else { 14 };
    let seed = 0x57ac + v as u32 * 97;
    let rag = TABLE[v % VARIANTS][4];
    // rings: a few under water, close round the notch, then at each bed's foot (doubled, so its ledge is sharp)
    // and twice inside it
    let mut ys: Vec<f32> = vec![-BURY, -0.3, -0.12, -0.04, -0.015, 0.0, 0.012, 0.022, 0.03, 0.045];
    if lod == 0 {
        let mut b = bed(v, 0.06).0 + 1;
        loop {
            let (y0, y1) = (bed_foot(v, b), bed_foot(v, b + 1));
            if y0 >= 1.0 {
                break;
            }
            for o in [-0.003, 0.003, 0.35 * (y1 - y0), 0.7 * (y1 - y0)] {
                ys.push(y0 + o);
            }
            b += 1;
        }
    } else {
        ys.extend((1..=12).map(|i| 0.06 + 0.94 * i as f32 / 12.0));
    }
    ys.push(1.0);
    ys.retain(|y| *y <= 1.0);
    ys.sort_by(|a, b| a.total_cmp(b));
    ys.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    let ny = ys.len() - 1;
    // the top of each column: blocks in whole beds, one level to a face
    let top_at = |j: usize| {
        let a = j as f32 / k as f32 * TAU;
        let (face, _) = faces(v, a, 0.9);
        let drop = rag * rnd(seed + 9, face as u32);
        1.0 - (drop / t).round() * t - 0.004
    };
    let mut ps = vec![];
    for &y in &ys {
        for j in 0..k {
            let a = j as f32 / k as f32 * TAU;
            ps.push(surface(v, a, y.min(top_at(j))));
        }
    }
    let at = |i: usize, j: usize| ps[i * k + (j % k)];
    let colour = |p: Vec3| -> (Vec3, f32) {
        let (b, f) = bed(v, p.y);
        let shade = rnd(seed + 4, b as u32 & 1023);
        let lam = vnoise(Vec3::new(p.x * 3.0, p.y * 40.0, p.z * 3.0), seed + 4);
        let mut c = (0.48 + 0.12 * shade + 0.04 * lam) * (0.93 + 0.07 * smooth(0.0, 0.4, f));
        // wet and dark from the water up a little
        c *= 0.55 + 0.45 * smooth(-0.02, 0.08, p.y);
        // the recess at a bed's foot and the notch are in shade
        let ao = (0.62 + 0.38 * smooth(0.0, 0.45, f)) * (0.7 + 0.3 * smooth(-0.05, 0.06, p.y));
        (Vec3::splat(c), ao)
    };
    // the face normal of each quad, then each corner smoothed only with the quads beside it that face nearly the
    // same way (the joints and ledges stay sharp)
    let qn = |i: usize, j: usize| -> Vec3 {
        let (a, b, c, d) = (at(i, j), at(i, j + 1), at(i + 1, j + 1), at(i + 1, j));
        let n = (c - a).cross(d - b);
        let mut n = -n.normalize_or_zero();
        let cen = Vec3::new(lean(v, a.y), a.y, 0.0);
        if n != Vec3::ZERO && n.dot((a + c) * 0.5 - cen) < 0.0 {
            n = -n;
        }
        n
    };
    let mut qns = vec![Vec3::ZERO; ny * k];
    for i in 0..ny {
        for j in 0..k {
            qns[i * k + j] = qn(i, j);
        }
    }
    let q = |i: isize, j: isize| -> Vec3 {
        if i < 0 || i >= ny as isize {
            return Vec3::ZERO;
        }
        qns[i as usize * k + (j.rem_euclid(k as isize)) as usize]
    };
    let mut m = Mesh::default();
    for i in 0..ny {
        for j in 0..k {
            let me = qns[i * k + j];
            let (a, c) = (at(i, j), at(i + 1, j + 1));
            if me == Vec3::ZERO || (c - a).length_squared() < 1e-10 {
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
                let p = at(i + di, j + dj);
                let (col, ao) = colour(p);
                idx[n_] = m.vert(p, n, col, 1.0, [(j + dj) as f32 / k as f32, p.y], MAT_SOLID, ao);
            }
            m.quad(idx[0], idx[1], idx[2], idx[3]);
        }
    }
    orient(&mut m, 0, |p| Vec3::new(lean(v, p.y.min(1.0)), p.y.min(0.9), 0.0));
    // the cap: flat over the top ring (its blocks step down to the rim)
    let ring = ny;
    let first = m.indices.len();
    let mean_top = (0..k).map(top_at).sum::<f32>() / k as f32;
    let cap = Vec3::new(lean(v, mean_top), mean_top, 0.0);
    let (col, ao) = colour(cap);
    let ci = m.vert(cap, Vec3::Y, col * 1.05, 1.0, [0.5, 1.0], MAT_SOLID, ao);
    let mut rim = vec![];
    for j in 0..k {
        let p = at(ring, j);
        let (col, ao) = colour(p);
        rim.push(m.vert(p, Vec3::Y, col * 1.05, 1.0, [j as f32 / k as f32, p.y], MAT_SOLID, ao));
    }
    for j in 0..k {
        m.tri(ci, rim[(j + 1) % k], rim[j]);
    }
    orient(&mut m, first, |p| p - Vec3::Y);
    m
}

/// Make every triangle face away from the axis that `centre` gives for a point.
fn orient(m: &mut Mesh, first: usize, centre: impl Fn(Vec3) -> Vec3) {
    for t in m.indices[first..].chunks_mut(3) {
        let (a, b, c) = (Vec3::from(m.vertices[t[0] as usize].pos), Vec3::from(m.vertices[t[1] as usize].pos), Vec3::from(m.vertices[t[2] as usize].pos));
        let mid = (a + b + c) / 3.0;
        let n = (b - a).cross(c - a);
        let out = mid - centre(mid);
        let out = if out.length_squared() < 1e-8 { Vec3::Y } else { out };
        if n.dot(out) < 0.0 {
            t.swap(1, 2);
        }
    }
}

/// The broken white water round a stack's foot, in unit space across (radius 1 at the water line) and metres up:
/// a thin lumpy rim hugging the rock at the water line, out to 0.1..0.35 past it and no more than 0.15 m over the
/// water. Drawn only round stacks the water shader does not know (beyond the nearest twelve), which make their own
/// surf (water.wgsl stack_surf).
pub fn foam_mesh(v: usize, lod: u32) -> Mesh {
    let k = if lod == 0 { 64usize } else { 20 };
    let rows = 4usize;
    let seed = 0xf0a + v as u32 * 31;
    let mut m = Mesh::default();
    for j in 0..k {
        let a = j as f32 / k as f32 * TAU;
        let dir = Vec3::new(a.cos(), 0.0, a.sin());
        let n1 = vnoise(Vec3::new(dir.x * 3.0, 0.0, dir.z * 3.0), seed) * 0.5 + 0.5;
        let n2 = vnoise(Vec3::new(dir.x * 9.0, 1.0, dir.z * 9.0), seed + 1) * 0.5 + 0.5;
        let p0 = surface(v, a, 0.0) * Vec3::new(1.0, 0.0, 1.0);
        let tall = 0.05 + 0.10 * n2;
        for r in 0..=rows {
            let t = r as f32 / rows as f32;
            let y = -0.2 + (tall + 0.2) * (1.0 - t * t);
            let p = p0 * (1.0 + t * (0.10 + 0.25 * n1)) + Vec3::new(0.0, y, 0.0);
            let n = (Vec3::Y * 1.0 + dir * (0.4 * t + 0.1)).normalize();
            let c = 0.80 + 0.14 * vnoise(Vec3::new(dir.x * 14.0, t * 3.0, dir.z * 14.0), seed + 2) - 0.25 * t * t;
            m.vert(p, n, Vec3::splat(c), 1.0, [j as f32 / k as f32, t], MAT_SOLID, 1.0);
        }
    }
    let w = rows + 1;
    for j in 0..k {
        for r in 0..rows {
            let a = (j * w + r) as u32;
            let b = (((j + 1) % k) * w + r) as u32;
            m.quad(a, a + 1, b + 1, b);
        }
    }
    orient(&mut m, 0, |p| Vec3::new(p.x * 0.0, -5.0, p.z * 0.0));
    m
}

/// One sea stack on a body.
#[derive(Clone, Copy, Debug)]
pub struct Stack {
    /// the centre of its foot at the water line (sea level), body frame
    pub base: DVec3,
    pub ex: DVec3,
    pub up: DVec3,
    pub ez: DVec3,
    /// radius at the water line and height above it, metres
    pub radius: f32,
    pub height: f32,
    pub variant: u8,
    /// colour of the region's rock
    pub tint: [f32; 3],
    /// the way out to sea, across (unit, body frame): the surf breaks on that face and its wake runs off the other
    /// (water.wgsl stack_surf)
    pub sea: DVec3,
    /// the place's temperature (`settings::place_temp`: 0 polar .. 1 equatorial), for the turf on its top
    pub temp: f32,
}

impl Stack {
    /// How much the sea birds whiten it, 0..1 (entity.wgsl sea_rock): many stacks hold a colony, some none.
    pub fn guano(&self) -> f32 {
        let h = crate::procgen::hash3((self.base.x * 7.0) as i32, (self.base.y * 7.0) as i32, (self.base.z * 7.0) as i32, 0x6a0);
        let r = (h >> 8) as f32 / 16_777_216.0;
        smooth(0.25, 0.9, r)
    }
    pub fn local(&self, p: DVec3) -> Vec3 {
        let d = p - self.base;
        Vec3::new(d.dot(self.ex) as f32, d.dot(self.up) as f32, d.dot(self.ez) as f32)
    }
    /// The rotation (columns) and the scale of the unit mesh.
    pub fn frame(&self) -> (DMat3, Vec3) {
        (DMat3::from_cols(self.ex, self.up, self.ez), Vec3::new(self.radius, self.height, self.radius))
    }
    /// The top under a walker at `p`, as the rise from the feet to it (see `Arch::floor`).
    pub fn floor(&self, p: DVec3) -> Option<f32> {
        let l = self.local(p);
        let v = self.variant as usize;
        let rag = TABLE[v][4];
        let top = (1.0 - 0.5 * rag) * self.height;
        let c = lean(v, 1.0) * self.radius;
        let d = ((l.x - c).powi(2) + l.z * l.z).sqrt();
        if d > profile(v, 0.95) * self.radius * 0.85 {
            return None;
        }
        let rise = top - l.y;
        (rise <= STEP && rise > -1.0).then_some(rise)
    }
    /// Push a walker or swimmer (feet at `p`) out of the rock, across.
    pub fn push(&self, p: DVec3, radius: f32, height: f32) -> DVec3 {
        let l = self.local(p);
        let v = self.variant as usize;
        let h = self.height;
        if l.y >= h * (1.0 - 0.5 * TABLE[v][4]) - STEP || l.y + height < -BURY * h {
            return p;
        }
        let y = ((l.y + 0.5 * height) / h).clamp(-BURY, 1.0);
        let c = lean(v, y) * self.radius;
        let (dx, dz) = (l.x - c, l.z);
        let d = (dx * dx + dz * dz).sqrt();
        let (_, sx, ..) = CUT[v];
        let sp = surface(v, (dz * sx).atan2(dx / sx), y);
        let min = Vec3::new(sp.x - lean(v, y), 0.0, sp.z).length() * self.radius * 0.97 + radius;
        if d >= min {
            return p;
        }
        let (ux, uz) = if d > 1e-4 { (dx / d, dz / d) } else { (1.0, 0.0) };
        let k = (min - d) as f64;
        p + self.ex * (ux as f64 * k) + self.ez * (uz as f64 * k)
    }
}

/// Shapes of fallen block (`block_mesh`).
pub const BLOCKS: usize = 4;

/// A block fallen from a stack or a sea arch, lying in the shallows at its foot: angular rock broken along its
/// joints, partly under water.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    /// its middle, body frame
    pub centre: DVec3,
    /// its axes (tumbled as it fell)
    pub ex: DVec3,
    pub up: DVec3,
    pub ez: DVec3,
    /// half-sizes along its axes, metres
    pub half: Vec3,
    /// how high its middle stands over the water, metres (entity.wgsl sea_rock: the water line on it)
    pub above: f32,
    pub variant: u8,
    pub tint: [f32; 3],
    pub temp: f32,
}

impl Block {
    pub fn frame(&self) -> (DMat3, Vec3) {
        (DMat3::from_cols(self.ex, self.up, self.ez), self.half)
    }
    /// The block's planes in metres about its middle, in its own axes: (unit outward normal, distance).
    fn planes_m(&self) -> Vec<(Vec3, f32)> {
        block_planes(self.variant as usize)
            .into_iter()
            .map(|(n, d)| {
                let m = n / self.half;
                let k = m.length();
                (m / k, d / k)
            })
            .collect()
    }
    /// A body-frame point in the block's axes, metres from its middle.
    fn local(&self, p: DVec3) -> Vec3 {
        let d = p - self.centre;
        Vec3::new(d.dot(self.ex) as f32, d.dot(self.up) as f32, d.dot(self.ez) as f32)
    }
    /// The top of the block under a walker whose feet are at `p` (`up` the way up there): the rise from the feet to
    /// it, as `Arch::floor`, if the walker's middle is over it and it is within a step.
    pub fn floor(&self, p: DVec3, up: DVec3) -> Option<f32> {
        if p.distance(self.centre) > (self.half.max_element() * 1.8) as f64 + 2.0 {
            return None;
        }
        let q = self.local(p);
        let u = Vec3::new(up.dot(self.ex) as f32, up.dot(self.up) as f32, up.dot(self.ez) as f32);
        // the vertical line through the feet: where it leaves the rock going up
        let (mut lo, mut hi) = (f32::MIN, f32::MAX);
        for (n, d) in self.planes_m() {
            let nu = n.dot(u);
            let room = d - n.dot(q);
            if nu > 1e-4 {
                hi = hi.min(room / nu);
            } else if nu < -1e-4 {
                lo = lo.max(room / nu);
            } else if room < 0.0 {
                return None;
            }
        }
        (hi >= lo && hi <= STEP && hi > -1.0).then_some(hi)
    }
    /// Push a walker or swimmer (feet at `p`, `radius`, `height` tall, `up` the way up) out of the block, across:
    /// its body from a step over the feet to its head is a column the rock may not enter.
    pub fn push(&self, p: DVec3, radius: f32, height: f32, up: DVec3) -> DVec3 {
        if p.distance(self.centre) > (self.half.max_element() * 1.8 + radius + height) as f64 {
            return p;
        }
        let u = Vec3::new(up.dot(self.ex) as f32, up.dot(self.up) as f32, up.dot(self.ez) as f32);
        let planes = self.planes_m();
        let mut q = self.local(p);
        for k in 0..5 {
            let y = STEP + (height - STEP) * k as f32 / 4.0;
            let c = q + u * y;
            // inside the rock grown by the radius across: the smallest move across that takes it out
            let mut best: Option<(f32, Vec3)> = None;
            let mut inside = true;
            for &(n, d) in &planes {
                let nh = n - u * n.dot(u);
                let lh = nh.length();
                let over = n.dot(c) - d - radius * lh;
                if over >= 0.0 {
                    inside = false;
                    break;
                }
                if lh > 0.3 {
                    let mv = -over / lh;
                    if best.map_or(true, |b| mv < b.0) {
                        best = Some((mv, nh / lh));
                    }
                }
            }
            if inside {
                if let Some((mv, dir)) = best {
                    q += dir * (mv + 1e-3);
                }
            }
        }
        self.centre + self.ex * q.x as f64 + self.up * q.y as f64 + self.ez * q.z as f64
    }
}

/// The planes that cut a fallen block (unit space, `block_mesh`): each (outward normal, distance), the rock is
/// where every n·p <= d. The mesh and the walker's collision (`Block::floor`, `Block::push`) share them.
pub fn block_planes(v: usize) -> Vec<(Vec3, f32)> {
    let seed = 0xb10c + v as u32 * 53;
    let r = |k: u32| rnd(seed, k) * 2.0 - 1.0;
    let mut planes: Vec<(Vec3, f32)> = vec![];
    // the six joint faces, each a little out of square
    for (i, a) in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z].into_iter().enumerate() {
        let k = i as u32 * 4;
        let n = (a + Vec3::new(r(k), r(k + 1), r(k + 2)) * 0.35).normalize();
        planes.push((n, 0.88 + 0.14 * r(k + 3)));
    }
    // breaks that take off edges and corners
    for i in 0..9u32 {
        let k = 40 + i * 4;
        let n = Vec3::new(r(k), r(k + 1), r(k + 2)).normalize_or_zero();
        if n == Vec3::ZERO {
            continue;
        }
        let corner = n.x.abs() + n.y.abs() + n.z.abs();
        planes.push((n, corner * (0.5 + 0.25 * rnd(seed, k + 3)).min(0.95)));
    }
    planes
}

/// A fallen block in unit space (about -1..1 each way): a solid cut by the planes of its joints and of the
/// breaks across them, flat faces meeting at sharp edges with a few corners knocked off.
pub fn block_mesh(v: usize) -> Mesh {
    let seed = 0xb10c + v as u32 * 53;
    let planes = block_planes(v);
    let g = 7usize;
    let mut m = Mesh::default();
    let at = |face: usize, i: usize, j: usize| -> Vec3 {
        let (u, w) = (i as f32 / g as f32 * 2.0 - 1.0, j as f32 / g as f32 * 2.0 - 1.0);
        let d = match face {
            0 => Vec3::new(1.0, u, w),
            1 => Vec3::new(-1.0, w, u),
            2 => Vec3::new(w, 1.0, u),
            3 => Vec3::new(u, -1.0, w),
            4 => Vec3::new(u, w, 1.0),
            _ => Vec3::new(w, u, -1.0),
        }
        .normalize();
        let t = planes.iter().filter(|(n, _)| n.dot(d) > 1e-3).map(|(n, dd)| dd / n.dot(d)).fold(f32::MAX, f32::min);
        // (the faces a little rough)
        d * t * (1.0 + 0.012 * vnoise(d * 6.0, seed + 1))
    };
    for face in 0..6 {
        for i in 0..g {
            for j in 0..g {
                let (a, b, c, d) = (at(face, i, j), at(face, i + 1, j), at(face, i + 1, j + 1), at(face, i, j + 1));
                let mut n = (c - a).cross(d - b).normalize_or_zero();
                if n.dot(a + c) < 0.0 {
                    n = -n;
                }
                let shade = 0.5 + 0.06 * vnoise((a + c) * 2.0, seed + 2);
                let col = Vec3::splat(shade);
                let idx: Vec<u32> = [a, b, c, d].iter().map(|p| m.vert(*p, n, col, 1.0, [p.x + p.z, p.y], MAT_SOLID, 1.0)).collect();
                m.quad(idx[0], idx[1], idx[2], idx[3]);
            }
        }
    }
    orient(&mut m, 0, |_| Vec3::ZERO);
    m
}

pub fn block_name(variant: usize) -> String {
    format!("seablock:{variant}")
}

/// The colour of a region's rock as albedo (the terrain's rock colours times its grey rock texture; see `rock_mul`
/// in terrain.wgsl), for the grey stack and sea-arch meshes.
pub fn rock_tint(body: &BodyData, dir: DVec3) -> [f32; 3] {
    let w = body.rock_kind(WPos::from_d(dir * body.radius));
    let cols = [[0.42, 0.39, 0.38], [0.50, 0.48, 0.43], [0.47, 0.32, 0.20], [0.14, 0.14, 0.15]];
    let mut c = [0.0f32; 3];
    for k in 0..4 {
        for i in 0..3 {
            c[i] += w[k] * cols[k][i];
        }
    }
    // (the meshes' grey is about 0.7 at mid height: darker than inland rock)
    c
}

#[cfg(test)]
pub static STAGES: [std::sync::atomic::AtomicUsize; 8] = [const { std::sync::atomic::AtomicUsize::new(0) }; 8];
fn stage(_i: usize) {
    #[cfg(test)]
    STAGES[_i].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// The sea stacks (and sea arches) of a cell on an exposed, cliffed coast, into `out`.
pub fn cell_coast(key: CellKey, depth: u32, body: &BodyData, stamps: &Stamps, out: &mut Cell) {
    if !body.has_water || body.climate.is_none() {
        return;
    }
    let r = body.radius;
    let sea = body.sea_level;
    let geo = crate::forest::tile_geo(key.face as usize, depth, key.x, key.y, r);
    let (ex, up, ez) = (geo.frame.col(0), geo.frame.col(1), geo.frame.col(2));
    let cell = r * std::f64::consts::FRAC_PI_2 / (1u64 << depth) as f64;
    let id = (key.face as u32).wrapping_mul(0x2545_f491) ^ key.x.wrapping_mul(0x9e37_79b9) ^ key.y.wrapping_mul(0x85eb_ca6b) ^ body.seed.wrapping_mul(0xc2b2_ae35);
    let dir_at = |o: DVec3| (geo.origin + o).normalize();
    let height = |o: DVec3| body.height_dir(dir_at(o), stamps);
    // a coast at all: land well above the sea and water in the cell
    let probes: Vec<f32> = (0..9).map(|i| height(ex * (((i % 3) as f64 - 1.0) * 0.45 * cell) + ez * (((i / 3) as f64 - 1.0) * 0.45 * cell))).collect();
    let (lo, hi) = probes.iter().fold((f32::MAX, f32::MIN), |(a, b), h| (a.min(*h), b.max(*h)));
    if lo > sea - 2.0 || hi < sea + 8.0 || rnd(id, 1) > 0.6 {
        return;
    }
    let _ = up;
    stage(0);
    for attempt in 0..20u32 {
        let off = ex * ((rnd(id, 10 + attempt) as f64 - 0.5) * 0.9 * cell) + ez * ((rnd(id, 30 + attempt) as f64 - 0.5) * 0.9 * cell);
        let h0 = height(off);
        if !(sea - 9.0..sea - 1.2).contains(&h0) {
            continue;
        }
        // the way to the land, and the cliff there
        let dirs: Vec<DVec3> = (0..12).map(|k| { let a = k as f64 / 12.0 * std::f64::consts::TAU; ex * a.cos() + ez * a.sin() }).collect();
        let (mut best, mut land) = (f32::MIN, DVec3::ZERO);
        for d in &dirs {
            let h = height(off + *d * 160.0);
            if h > best {
                best = h;
                land = *d;
            }
        }
        stage(1);
        if best < sea + 14.0 {
            continue;
        }
        stage(2);
        let (mut shore, mut top) = (-1.0, -1.0);
        let mut e = 8.0;
        while e <= 260.0 {
            let h = height(off + land * e);
            if shore < 0.0 && h > sea {
                shore = e;
            }
            if h > sea + 10.0 {
                top = e;
                break;
            }
            e += 8.0;
        }
        // a cliff close behind: the land rises 10 m within 90 m of the water's edge, 16 to 300 m off
        if shore < 16.0 || top < 0.0 || top - shore > 90.0 || shore > 300.0 {
            continue;
        }
        stage(3);
        let sp = dir_at(off + land * (shore + 12.0));
        let name = body.biome_name(WPos::from_d(sp * r), sp.as_vec3(), height(off + land * (shore + 12.0)), 0.3);
        if matches!(name, "sandy_beach" | "mangrove" | "marsh" | "bog" | "river_floodplain" | "salt_flat") {
            continue;
        }
        stage(4);
        // open sea in front and to the sides, not a calm bay
        let open = dirs.iter().filter(|d| height(off + **d * 500.0) < sea - 3.0).count();
        let far = dirs.iter().filter(|d| height(off + **d * 1600.0) < sea - 3.0).count();
        if open < 6 || far < 5 || height(off - land * 450.0) > sea - 3.0 || height(off - land * 1200.0) > sea - 3.0 {
            continue;
        }
        stage(5);
        let along = up.cross(land).normalize();
        let tint = rock_tint(body, dir_at(off));
        let temp_at = |d: DVec3| crate::settings::place_temp(body.climate.as_ref().map(|c| c.point(body, WPos::from_d(d * r), d.as_vec3(), sea).temp), d.y as f32);
        // blocks fallen from the rock into the shallows round its foot: `spot(k, reach)` where block k lies (cell
        // offset), clear of the rock by `reach`. Each stands partly out of the water, its top 0.3 to 1 m over it
        // (deeper water takes a bigger block); one that would lie almost all under water is left out.
        let fall = |out: &mut Cell, n: u32, seed: u32, scale: f32, temp: f32, spot: &dyn Fn(u32, f32) -> DVec3| {
            for k in 0..n {
                let q = |i: u32| rnd(seed, k * 16 + i);
                let s = (0.8 + 1.6 * q(1).powf(1.5)) * scale;
                let mut half = Vec3::new(s * (0.8 + 0.5 * q(2)), s * (0.55 + 0.35 * q(3)), s * (0.7 + 0.5 * q(4)));
                let o = spot(k, half.x.max(half.z));
                let g = height(o);
                let wd = sea - g;
                if !(0.25..4.2).contains(&wd) {
                    continue;
                }
                // (a share of it sunk in the floor)
                let sink = 0.12 + 0.22 * q(5);
                let need = (wd + 0.3 + 0.7 * q(6)) / (2.0 * (1.0 - sink));
                if need > half.y {
                    if need > 2.8 {
                        continue;
                    }
                    let f = (need / half.y).sqrt();
                    half = Vec3::new(half.x * f, need, half.z * f);
                }
                let mid = g - sink * 2.0 * half.y + half.y;
                let above = mid - sea;
                if above + half.y < 0.25 + 0.2 * half.y {
                    continue;
                }
                let d = dir_at(o);
                let c = d * (r + mid as f64);
                if out.blocks.iter().any(|b| b.centre.distance(c) < (b.half.x.max(b.half.z) + half.x.max(half.z)) as f64 * 0.85) {
                    continue;
                }
                // (lying as it fell: any way round, tipped up to about 25 degrees)
                let tx = (ex - d * d.dot(ex)).normalize();
                let tz = tx.cross(d);
                let a = q(7) as f64 * std::f64::consts::TAU;
                let x1 = tx * a.cos() + tz * a.sin();
                let z1 = x1.cross(d);
                let upv = (d + z1 * ((q(8) as f64 - 0.5) * 0.9) + x1 * ((q(9) as f64 - 0.5) * 0.9)).normalize();
                let bx = (x1 - upv * upv.dot(x1)).normalize();
                let bz = bx.cross(upv);
                out.blocks.push(Block { centre: c, ex: bx, up: upv, ez: bz, half, above, variant: (hash(seed, k * 16 + 10) % BLOCKS as u32) as u8, tint, temp });
            }
        };
        let place = |o: DVec3, out: &mut Cell, n: u32, stump: bool| -> bool {
            let d = dir_at(o);
            let floor = height(o);
            let depth = sea - floor;
            if !(0.6..10.0).contains(&depth) {
                return false;
            }
            let v = if stump { PILLARS + ((hash(id, n + 60) >> 9) % (VARIANTS - PILLARS) as u32) as usize } else { ((hash(id, n + 60) >> 9) % PILLARS as u32) as usize };
            // (sizes from slim needles to great stacks a hundred metres tall, so a group reads from far off: one in
            // five is a big one)
            let (rad, hgt) = if stump {
                let rad = 3.0 + 6.0 * rnd(id, n + 70);
                (rad, rad * (0.5 + 0.9 * rnd(id, n + 80)))
            } else if rnd(id, n + 75) < 0.2 {
                let rad = 13.0 + 9.0 * rnd(id, n + 70);
                (rad, (rad * (2.8 + 2.0 * rnd(id, n + 80))).clamp(45.0, 105.0))
            } else {
                let rad = 4.0 + 10.0 * rnd(id, n + 70).powf(1.3);
                (rad, (rad * (2.4 + 2.8 * rnd(id, n + 80))).clamp(16.0, 75.0))
            };
            // (a broad block stands lower for its girth than a pillar)
            let hgt = if v == 0 { (hgt * 0.6).max(14.0) } else { hgt };
            // standing in the water all round its foot, and deep enough in the floor
            if depth > BURY * hgt * 0.9 || (0..6).any(|k| { let a = k as f64 / 6.0 * std::f64::consts::TAU; height(o + (ex * a.cos() + ez * a.sin()) * (rad as f64 * 1.3)) > sea - 0.2 }) {
                return false;
            }
            if out.stacks.iter().any(|s| s.base.distance(d * r) < (s.radius + rad) as f64 * 1.6) {
                return false;
            }
            let a = rnd(id, n + 90) as f64 * std::f64::consts::TAU;
            let sx = (along * a.cos() + land * a.sin()).normalize();
            let sz = sx.cross(d).normalize();
            let sx = d.cross(sz).normalize();
            let seaward = (-land - d * d.dot(-land)).normalize_or_zero();
            let temp = temp_at(d);
            out.stacks.push(Stack { base: d * (r + sea as f64), ex: sx, up: d, ez: sz, radius: rad, height: hgt, variant: v as u8, tint, sea: seaward, temp });
            // (more and bigger blocks round a bigger stack)
            let nb = (5.0 + rad * 0.6).min(18.0) as u32;
            fall(out, nb, id ^ n.wrapping_mul(0x9e37) ^ 0xb10c, (0.7 + 0.03 * rad).min(1.4), temp, &|k, reach| {
                let a = rnd(id ^ 0xfa11, n * 64 + k) as f64 * std::f64::consts::TAU;
                let dist = rad as f64 * (1.12 + 0.5 * rnd(id ^ 0xfa12, n * 64 + k).powf(1.5) as f64) + reach as f64;
                o + (ex * a.cos() + ez * a.sin()) * dist
            });
            true
        };
        let mut made = false;
        if rnd(id, 50 + attempt) < 0.3 {
            // a sea arch, along the shore
            let variant = crate::arches::SEA_VARIANTS[((hash(id, 55) >> 9) % 4) as usize];
            let s = crate::arches::shape(variant);
            let mut span = 10.0 + 22.0 * rnd(id, 56);
            while span >= 7.0 && !made {
                let (hl, hgt) = (s.half * span, s.h * span);
                let ends_ok = [-1.0f64, -0.6, 0.6, 1.0].iter().all(|x| {
                    let h = height(off + along * (x * hl as f64));
                    h < sea - 0.4 && h > sea - 0.45 * hgt
                });
                if ends_ok {
                    let d = dir_at(off);
                    let ez2 = along.cross(d).normalize();
                    out.arches.push(Arch { base: d * (r + sea as f64 - 0.3), ex: along, up: d, ez: ez2, span, variant: variant as u8, sea: true, tint });
                    made = true;
                    // blocks fallen from it along both sides, most under the piers
                    let t = s.thick * span;
                    fall(out, (6.0 + span * 0.4).min(18.0) as u32, id ^ 0xa4c, (0.6 + 0.03 * span).min(1.3), temp_at(d), &|k, reach| {
                        let u = rnd(id ^ 0xa4d, k) * 2.0 - 1.0;
                        let x = u.signum() * (s.a + (1.0 - s.a) * u.abs().powf(0.7)) * 0.95 * hl;
                        let side = if rnd(id ^ 0xa4e, k) < 0.5 { -1.0 } else { 1.0 };
                        let z = side * (0.5 * t + reach + 2.5 * rnd(id ^ 0xa4f, k));
                        off + along * x as f64 + ez2 * z as f64
                    });
                }
                span *= 0.75;
            }
        } else {
            made = place(off, out, 0, rnd(id, 51 + attempt) < 0.3);
        }
        if !made {
            continue;
        }
        stage(6);
        // a stump or two beside it, further out or along the shore
        for n in 1..=((hash(id, 99) >> 9) % 3) {
            let o = off + along * ((rnd(id, 100 + n) as f64 - 0.5) * 140.0) - land * (rnd(id, 110 + n) as f64 * 60.0);
            place(o, out, n * 7, true);
        }
        // and off some headlands a group: one or two more pillars along the line of the old cliff, 40 to 130 m on
        if rnd(id, 120) < 0.45 {
            for n in 1..=(1 + (hash(id, 121) >> 9) % 2) {
                let side = if (hash(id, 122 + n) >> 9) & 1 == 0 { 1.0 } else { -1.0 };
                let o = off + along * (side * (40.0 + 90.0 * rnd(id, 130 + n) as f64)) - land * ((rnd(id, 140 + n) as f64 - 0.3) * 50.0);
                place(o, out, 200 + n * 11, false);
            }
        }
        return;
    }
}

/// The names of the stack meshes among the entity meshes.
pub fn mesh_name(variant: usize, lod: u32) -> String {
    format!("seastack:{variant}:{lod}")
}
pub fn foam_name(variant: usize, lod: u32) -> String {
    format!("seafoam:{variant}:{lod}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacks_push_out_and_carry_walkers() {
        let s = Stack { base: DVec3::new(0.0, 1000.0, 0.0), ex: DVec3::X, up: DVec3::Y, ez: DVec3::Z, radius: 6.0, height: 24.0, variant: 0, tint: [0.4; 3], sea: DVec3::X, temp: 0.5 };
        // a swimmer at the water line against the rock is pushed off it
        let p = DVec3::new(4.0, 1000.0 - 1.5, 0.0);
        let q = s.push(p, 0.4, 1.7);
        assert!(s.local(q).x > 4.5, "{q:?}");
        assert!(s.push(q, 0.4, 1.7).distance(q) < 1e-3);
        // far off, nothing
        let far = DVec3::new(20.0, 1000.0, 0.0);
        assert_eq!(s.push(far, 0.4, 1.7), far);
        // on the top a walker stands
        let top = DVec3::new(0.0, 1000.0 + 24.0 * 0.95 + 0.1, 0.0);
        assert!(s.floor(top).is_some());
    }

    #[test]
    fn meshes_are_sound() {
        for v in 0..VARIANTS {
            for lod in 0..2 {
                for m in [mesh(v, lod), foam_mesh(v, lod)] {
                    assert!(m.vertices.iter().all(|x| x.normal & 0xff_ffff != 0), "variant {v}: a vertex without a normal");
                    assert!(!m.indices.is_empty() && m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
                    let (lo, hi) = m.bounds();
                    assert!(lo.y >= -0.6 && hi.y <= 1.1 && hi.x < 2.0, "variant {v}: {lo:?} {hi:?}");
                }
                // the fallen blocks: closed, faces outwards, about 2 across
                if lod == 0 && v < BLOCKS {
                    let m = block_mesh(v);
                    let (lo, hi) = m.bounds();
                    assert!(lo.min_element() > -1.6 && hi.max_element() < 1.6 && hi.y - lo.y > 1.0, "block {v}: {lo:?} {hi:?}");
                    let p = |i: u32| Vec3::from(m.vertices[i as usize].pos);
                    assert!(m.indices.chunks(3).all(|t| { let mid = (p(t[0]) + p(t[1]) + p(t[2])) / 3.0; (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0])).dot(mid) >= 0.0 }), "block {v} faces in");
                }
                // the cap faces up
                let m = mesh(v, lod);
                let p = |i: u32| Vec3::from(m.vertices[i as usize].pos);
                for t in m.indices.chunks(3).rev().take(8) {
                    assert!((p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0])).y > 0.0, "variant {v}: cap faces down");
                }
            }
        }
    }
}
