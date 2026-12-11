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
use crate::procgen::{BodyData, Stamp, WPos};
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
    [0.78, 0.00, 0.00, 1.00, 0.10],
    [0.62, 0.30, 0.00, 1.00, 0.14],
    [0.80, 0.05, 0.55, 0.68, 0.12],
    [0.50, 0.10, 0.00, 1.00, 0.20],
    [0.90, 0.00, 0.00, 1.00, 0.18],
    [0.75, 0.00, 0.00, 1.00, 0.45],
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

/// The mean radius of a stack at unit height `y` (radius 1 at the water line), without its lumps.
pub fn profile(v: usize, y: f32) -> f32 {
    let [top, _, step_at, step_k, _] = TABLE[v % VARIANTS];
    let mut r = if y < 0.0 {
        // (under water it widens into its platform)
        1.0 + 0.35 * (-y / BURY)
    } else {
        1.0 + (top - 1.0) * smooth(0.0, 1.0, y).powf(0.8)
    };
    // the wave-cut notch
    r *= 1.0 - 0.16 * (1.0 - smooth(0.0, 0.05, (y - 0.025).abs()));
    if step_at > 0.0 {
        r *= 1.0 + (step_k - 1.0) * smooth(step_at - 0.03, step_at + 0.03, y);
    }
    r
}

/// The centre of a stack's section at unit height `y` (a leaning stack's top stands off its foot).
fn lean(v: usize, y: f32) -> f32 {
    TABLE[v % VARIANTS][1] * y.max(0.0).powf(1.6)
}

/// A stack's rock in unit space: rings of points up it, closed by a ragged cap. `lod` 0 near, 1 far. Grey beds,
/// darker and wet near the water, pale at the top; the entity colour gives the region's rock.
pub fn mesh(v: usize, lod: u32) -> Mesh {
    let (ny, k) = if lod == 0 { (56usize, 40usize) } else { (16, 12) };
    let seed = 0x57ac + v as u32 * 97;
    let rag = TABLE[v % VARIANTS][4];
    let ys: Vec<f32> = (0..=ny).map(|i| -BURY + (1.0 + BURY) * (i as f32 / ny as f32).powf(0.85)).collect();
    // the top of each column of the ring (ragged)
    let top_at = |j: usize| 1.0 - rag * (0.5 + 0.5 * vnoise(Vec3::new(j as f32 / k as f32 * 6.0, 0.0, 0.0), seed + 9));
    let pos = |y: f32, j: usize| -> Vec3 {
        let a = j as f32 / k as f32 * TAU;
        let yy = y.min(top_at(j));
        let dir = Vec3::new(a.cos(), 0.0, a.sin());
        // beds and joints: the section is not round, and changes up the stack
        let bed = ((yy * 11.0 + 0.4 * vnoise(Vec3::new(a, 0.0, 0.0), seed)).fract() - 0.5).abs();
        let lump = vnoise(Vec3::new(dir.x * 1.6, yy * 5.0, dir.z * 1.6), seed + 1) * 0.16 + vnoise(Vec3::new(dir.x * 5.0, yy * 17.0, dir.z * 5.0), seed + 2) * 0.06;
        let joint = (0.5 + 0.5 * (a * 3.0 + vnoise(Vec3::new(0.0, yy * 2.0, 0.0), seed + 3) * 2.0).cos()).powf(6.0) * 0.08;
        let r = profile(v, yy) * (1.0 + lump - joint + 0.05 * bed);
        Vec3::new(lean(v, yy) + dir.x * r, yy, dir.z * r)
    };
    let mut ps = vec![];
    for &y in &ys {
        for j in 0..k {
            ps.push(pos(y, j));
        }
    }
    let at = |i: usize, j: usize| ps[i * k + (j % k)];
    let mut m = Mesh::default();
    let colour = |p: Vec3| -> (Vec3, f32) {
        let shade = (crate::procgen::hash3((p.y * 11.0).floor() as i32, v as i32, 5, seed) >> 8) as f32 / 16_777_216.0;
        let lam = vnoise(Vec3::new(p.x * 3.0, p.y * 40.0, p.z * 3.0), seed + 4);
        // (sea rock is darker than the same rock inland: wet, weathered and streaked)
        let streak = (0.5 + 0.5 * vnoise(Vec3::new(p.x * 9.0, p.y * 1.5, p.z * 9.0), seed + 5)).powf(3.0);
        let mut c = (0.68 + 0.12 * shade + 0.05 * lam) * (1.0 - 0.3 * streak);
        // wet and dark from the water up to the reach of the spray; pale (salt, lichen, birds) on the top
        c *= 0.50 + 0.50 * smooth(-0.02, 0.10, p.y);
        c *= 1.0 + 0.18 * smooth(0.85, 1.0, p.y);
        let ao = 0.75 + 0.25 * smooth(-0.05, 0.3, p.y);
        (Vec3::splat(c), ao)
    };
    for i in 0..=ny {
        for j in 0..k {
            let p = at(i, j);
            let ty = at((i + 1).min(ny), j) - at(i.saturating_sub(1), j);
            let tr = at(i, j + 1) - at(i, j + k - 1);
            let mut n = tr.cross(ty).normalize_or_zero();
            let c = Vec3::new(lean(v, p.y), p.y, 0.0);
            if n.dot(p - c) < 0.0 {
                n = -n;
            }
            // (where the ragged top has cut a column short, its rings fold into one point: the rim of the cap)
            if n == Vec3::ZERO || p.y >= top_at(j) - 1e-4 {
                n = ((p - c).normalize_or_zero() * 0.5 + Vec3::Y).normalize();
            }
            let (col, ao) = colour(p);
            m.vert(p, n, col, 1.0, [j as f32 / k as f32, p.y], MAT_SOLID, ao);
        }
    }
    for i in 0..ny {
        for j in 0..k {
            let a = (i * k + j) as u32;
            let b = (i * k + (j + 1) % k) as u32;
            let c = ((i + 1) * k + (j + 1) % k) as u32;
            let d = ((i + 1) * k + j) as u32;
            m.quad(a, b, c, d);
        }
    }
    orient(&mut m, 0, |p| Vec3::new(lean(v, p.y.min(1.0)), p.y.min(0.9), 0.0));
    // the cap: a low dome over the top ring
    let ring = ny * k;
    let first = m.indices.len();
    let mean_top = (0..k).map(top_at).sum::<f32>() / k as f32;
    let cap = Vec3::new(lean(v, mean_top), mean_top + 0.02, 0.0);
    let (col, ao) = colour(cap);
    let ci = m.vertices.len() as u32;
    m.vert(cap, Vec3::Y, col, 1.0, [0.5, 1.0], MAT_SOLID, ao);
    for j in 0..k {
        m.tri(ci, (ring + (j + 1) % k) as u32, (ring + j) as u32);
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
/// a lumpy collar from the rock out to 1.15..1.45, from 0.3 m under the water to 0.3..0.9 m over it.
pub fn foam_mesh(v: usize, lod: u32) -> Mesh {
    let k = if lod == 0 { 64usize } else { 20 };
    let rows = 5usize;
    let seed = 0xf0a + v as u32 * 31;
    let mut m = Mesh::default();
    for j in 0..k {
        let a = j as f32 / k as f32 * TAU;
        let dir = Vec3::new(a.cos(), 0.0, a.sin());
        let n1 = vnoise(Vec3::new(dir.x * 3.0, 0.0, dir.z * 3.0), seed) * 0.5 + 0.5;
        let n2 = vnoise(Vec3::new(dir.x * 9.0, 1.0, dir.z * 9.0), seed + 1) * 0.5 + 0.5;
        let inner = profile(v, 0.0) * 0.97;
        let outer = inner + 0.12 + 0.3 * n1;
        let tall = 0.3 + 0.6 * n2;
        for r in 0..=rows {
            let t = r as f32 / rows as f32;
            // a half-lens: highest by the rock, under the water at the outer edge
            let rad = inner + (outer - inner) * t;
            let y = -0.3 + (tall + 0.3) * (1.0 - t * t) * (0.6 + 0.4 * (1.0 - t));
            let p = Vec3::new(dir.x * rad, y, dir.z * rad);
            let n = (Vec3::Y * 1.0 + dir * (0.6 * t + 0.2)).normalize();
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
}

impl Stack {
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
        let min = profile(v, y) * self.radius * 0.95 + radius;
        if d >= min {
            return p;
        }
        let (ux, uz) = if d > 1e-4 { (dx / d, dz / d) } else { (1.0, 0.0) };
        let k = (min - d) as f64;
        p + self.ex * (ux as f64 * k) + self.ez * (uz as f64 * k)
    }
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
pub fn cell_coast(key: CellKey, depth: u32, body: &BodyData, stamps: &[Stamp], out: &mut Cell) {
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
            out.stacks.push(Stack { base: d * (r + sea as f64), ex: sx, up: d, ez: sz, radius: rad, height: hgt, variant: v as u8, tint, sea: seaward });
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
        let s = Stack { base: DVec3::new(0.0, 1000.0, 0.0), ex: DVec3::X, up: DVec3::Y, ez: DVec3::Z, radius: 6.0, height: 24.0, variant: 0, tint: [0.4; 3], sea: DVec3::X };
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
