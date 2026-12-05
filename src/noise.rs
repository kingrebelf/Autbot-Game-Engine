//! Procedural world functions shared with the GPU.
//!
//! Every function here has a bit-for-bit twin in `shaders/common.wgsl`
//! (same integer hash, same f32 math), so the CPU (physics, placement,
//! agent queries) and the GPU (terrain vertices, far canopy) agree on the
//! shape of the world without ever storing a heightmap. That is what lets
//! the world be 80 km across without gigabytes of data.

use glam::{Vec2, Vec3};

#[inline]
pub fn hash2(ix: i32, iy: i32, seed: u32) -> u32 {
    let mut h = (ix as u32).wrapping_mul(0x8da6_b343)
        ^ (iy as u32).wrapping_mul(0xd816_3841)
        ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    h
}

#[inline]
pub fn hashf(ix: i32, iy: i32, seed: u32) -> f32 {
    (hash2(ix, iy, seed) >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// Value noise with analytic derivatives. Returns (value in [-1,1], d/dx, d/dy).
#[inline]
pub fn vnoise_d(p: Vec2, seed: u32) -> Vec3 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let (ix, iy) = (i.x as i32, i.y as i32);
    let a = hashf(ix, iy, seed) * 2.0 - 1.0;
    let b = hashf(ix + 1, iy, seed) * 2.0 - 1.0;
    let c = hashf(ix, iy + 1, seed) * 2.0 - 1.0;
    let d = hashf(ix + 1, iy + 1, seed) * 2.0 - 1.0;
    let k1 = b - a;
    let k2 = c - a;
    let k4 = a - b - c + d;
    let v = a + k1 * u.x + k2 * u.y + k4 * u.x * u.y;
    Vec3::new(v, du.x * (k1 + k4 * u.y), du.y * (k2 + k4 * u.x))
}

#[inline]
fn rot(p: Vec2) -> Vec2 {
    // 2x scale + rotation between octaves (breaks up lattice alignment)
    Vec2::new(1.6 * p.x - 1.2 * p.y, 1.2 * p.x + 1.6 * p.y)
}

/// Plain fBm in roughly [-1,1].
pub fn fbm(mut p: Vec2, octaves: u32, seed: u32) -> f32 {
    let mut a = 0.0;
    let mut b = 0.5;
    for o in 0..octaves {
        a += b * vnoise_d(p, seed.wrapping_add(o)).x;
        b *= 0.5;
        p = rot(p);
    }
    a * 2.0 * (1.0 / (1.0 - 0.5f32.powi(octaves as i32)))
}

/// Derivative-damped fBm ("erosion" look): slopes suppress small detail,
/// giving sharp ridges and smooth valleys.
pub fn erosion_fbm(mut p: Vec2, octaves: u32, seed: u32) -> f32 {
    let mut a = 0.0;
    let mut b = 1.0;
    let mut d = Vec2::ZERO;
    for o in 0..octaves {
        let n = vnoise_d(p, seed.wrapping_add(o));
        d += Vec2::new(n.y, n.z);
        a += b * n.x / (1.0 + d.dot(d));
        b *= 0.5;
        p = rot(p);
    }
    a
}

#[inline]
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// World parameters needed by the shared functions.
#[derive(Clone, Copy, Debug)]
pub struct WorldParams {
    pub seed: u32,
    pub size: f32,
    pub water_level: f32,
}

/// Agent/editor terrain edits, applied on top of the procedural height.
/// kind 0 = flatten to `height`, 1 = raise/lower by `height`.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Stamp {
    pub x: f32,
    pub z: f32,
    pub radius: f32,
    pub height: f32,
    pub kind: f32,
    pub falloff: f32,
    pub _pad0: f32,
    pub _pad1: f32,
}

pub fn terrain_height_base(p: Vec2, w: &WorldParams) -> f32 {
    let s = w.seed;
    let continental = fbm(p / 21000.0, 3, s ^ 0x11);
    let mmask = smoothstep(-0.15, 0.45, fbm(p / 9000.0 + Vec2::splat(17.3), 3, s ^ 0x22));
    let e = erosion_fbm(p / 2600.0, 9, s ^ 0x33) * 0.5 + 0.5;
    let hills = erosion_fbm(p / 420.0, 5, s ^ 0x44);
    let mid = erosion_fbm(p / 1500.0, 4, s ^ 0x4a);
    let detail = fbm(p / 38.0, 3, s ^ 0x55);
    let mut h = 95.0 + continental * 120.0 + mmask * e.max(0.0).powf(1.7) * 1250.0
        + hills * (40.0 + 40.0 * mmask) + mid * 75.0
        + detail * 1.2;
    // Rivers: thin channels along the zero set of a low-frequency noise.
    let r = fbm(p / 7000.0 + Vec2::splat(91.7), 4, s ^ 0x66).abs();
    let carve = (1.0 - smoothstep(0.0, 0.045, r)) * (1.0 - mmask * 0.6);
    h = mix(h, w.water_level - 5.0, carve * smoothstep(w.water_level - 10.0, w.water_level + 60.0, h));
    // Ocean border around the playable square.
    let half = w.size * 0.5;
    let edge = (p.x.abs().max(p.y.abs()) - half) / 3000.0;
    let border = smoothstep(-1.0, 0.6, edge);
    mix(h, w.water_level - 60.0, border)
}

pub fn apply_stamps(p: Vec2, mut h: f32, stamps: &[Stamp]) -> f32 {
    for st in stamps {
        let d = (p - Vec2::new(st.x, st.z)).length();
        let inner = st.radius;
        let outer = st.radius + st.falloff.max(0.01);
        let t = 1.0 - smoothstep(inner, outer, d);
        if t <= 0.0 {
            continue;
        }
        if st.kind < 0.5 {
            h = mix(h, st.height, t);
        } else {
            h += st.height * t;
        }
    }
    h
}

pub fn terrain_height(p: Vec2, w: &WorldParams, stamps: &[Stamp]) -> f32 {
    apply_stamps(p, terrain_height_base(p, w), stamps)
}

pub fn terrain_normal(p: Vec2, w: &WorldParams, stamps: &[Stamp], eps: f32) -> Vec3 {
    let hx0 = terrain_height(p - Vec2::X * eps, w, stamps);
    let hx1 = terrain_height(p + Vec2::X * eps, w, stamps);
    let hz0 = terrain_height(p - Vec2::Y * eps, w, stamps);
    let hz1 = terrain_height(p + Vec2::Y * eps, w, stamps);
    Vec3::new(hx0 - hx1, 2.0 * eps, hz0 - hz1).normalize()
}

/// Forest density in [0,1] from position, height and slope (1 - normal.y).
pub fn forest_density(p: Vec2, h: f32, slope: f32, w: &WorldParams) -> f32 {
    let n = fbm(p / 1700.0 + Vec2::splat(3.1), 4, w.seed ^ 0x77) * 0.5 + 0.5;
    let mut d = smoothstep(0.30, 0.52, n);
    d *= 1.0 - smoothstep(1050.0, 1300.0, h);
    d *= smoothstep(w.water_level + 1.5, w.water_level + 5.0, h);
    d *= 1.0 - smoothstep(0.45, 0.75, slope);
    d *= 1.0 - clearing(p, w.seed);
    let half = w.size * 0.5;
    if p.x.abs() > half || p.y.abs() > half {
        d = 0.0;
    }
    d
}

/// Natural clearings and glades inside the forest (1 = open ground).
pub fn clearing(p: Vec2, seed: u32) -> f32 {
    smoothstep(0.60, 0.72, fbm(p / 170.0 + Vec2::splat(7.7), 3, seed ^ 0x79) * 0.5 + 0.5)
}

/// 0 = broadleaf, 1 = conifer mix factor.
pub fn conifer_factor(p: Vec2, h: f32, w: &WorldParams) -> f32 {
    let n = fbm(p / 2300.0 + Vec2::splat(41.0), 3, w.seed ^ 0x88);
    (smoothstep(260.0, 650.0, h) + n * 0.6).clamp(0.0, 1.0)
}
