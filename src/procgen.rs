//! Procedural generation core.
//!
//! Everything a world is made of comes from here: seeded 3D lattice noise,
//! layered terrain recipes, biome rules and scatter rules. All of it is
//! deterministic (same seed, same world) and the terrain/biome part has a
//! twin in `shaders/planet.wgsl`, so the GPU (terrain vertices, far canopy,
//! grass) and the CPU (physics, placement, agent queries) agree on the shape
//! of a planet without ever storing a heightmap.
//!
//! Large-world precision: noise is sampled at a `WPos`, a body-fixed position
//! split into integer metres and an f32 fraction. Lattice cells are derived
//! with integer math, so the result is exact at any planet radius (no f32
//! jitter 300 km from the origin, or 6000 km for an Earth-sized body).

use bytemuck::{Pod, Zeroable};
use glam::{DVec3, IVec3, Vec3, Vec4};
use serde::{Deserialize, Serialize};

pub const MAX_LAYERS: usize = 12;

// ------------------------------------------------------------------ positions

/// Body-fixed position: integer metres + fraction in [0,1).
#[derive(Clone, Copy, Debug)]
pub struct WPos {
    pub i: IVec3,
    pub f: Vec3,
}

impl WPos {
    pub fn from_d(p: DVec3) -> Self {
        let fl = p.floor();
        WPos { i: fl.as_ivec3(), f: (p - fl).as_vec3() }
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn to_d(self) -> DVec3 {
        self.i.as_dvec3() + self.f.as_dvec3()
    }
    /// Offset by a small f32 vector (metres), keeping the fraction normalised.
    pub fn add(self, d: Vec3) -> Self {
        let t = self.f + d;
        let fl = t.floor();
        WPos { i: self.i.wrapping_add(fl.as_ivec3()), f: t - fl }
    }
    /// self - other, in metres.
    pub fn delta(self, o: WPos) -> Vec3 {
        self.i.wrapping_sub(o.i).as_vec3() + (self.f - o.f)
    }
}

// ------------------------------------------------------------------ noise

#[inline]
pub fn hash3(x: i32, y: i32, z: i32, s: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ (z as u32).wrapping_mul(0xcb1a_b31f) ^ s.wrapping_mul(0x9e37_79b1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    h
}

#[inline]
pub(crate) fn hashf3(x: i32, y: i32, z: i32, s: u32) -> f32 {
    (hash3(x, y, z, s) >> 8) as f32 * (1.0 / 16_777_216.0)
}

#[inline]
pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Lattice cell and in-cell fraction of `p` for a lattice of wavelength
/// 2^n / k metres. `shift` moves the lattice (in 1/2^n cell units).
#[inline]
pub fn lattice(p: WPos, k: i32, n: u32, shift: IVec3) -> (IVec3, Vec3) {
    let fk = p.f * k as f32;
    let fi = fk.floor();
    let a = IVec3::new(p.i.x.wrapping_mul(k), p.i.y.wrapping_mul(k), p.i.z.wrapping_mul(k)).wrapping_add(fi.as_ivec3()).wrapping_add(shift);
    let mask = (1i32 << n) - 1;
    let cell = IVec3::new(a.x >> n, a.y >> n, a.z >> n);
    let rem = IVec3::new(a.x & mask, a.y & mask, a.z & mask);
    let f = (rem.as_vec3() + (fk - fi)) * (1.0 / (1u32 << n) as f32);
    (cell, f)
}

/// 3D value noise with analytic derivatives on a lattice of wavelength
/// 2^n / k metres. Returns (value in [-1,1], d/dx, d/dy, d/dz per cell).
pub fn vnoise3_raw(p: WPos, k: i32, n: u32, seed: u32, shift: IVec3) -> Vec4 {
    let (c, f) = lattice(p, k, n, shift);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let v000 = hashf3(c.x, c.y, c.z, seed) * 2.0 - 1.0;
    let v100 = hashf3(c.x.wrapping_add(1), c.y, c.z, seed) * 2.0 - 1.0;
    let v010 = hashf3(c.x, c.y.wrapping_add(1), c.z, seed) * 2.0 - 1.0;
    let v110 = hashf3(c.x.wrapping_add(1), c.y.wrapping_add(1), c.z, seed) * 2.0 - 1.0;
    let v001 = hashf3(c.x, c.y, c.z.wrapping_add(1), seed) * 2.0 - 1.0;
    let v101 = hashf3(c.x.wrapping_add(1), c.y, c.z.wrapping_add(1), seed) * 2.0 - 1.0;
    let v011 = hashf3(c.x, c.y.wrapping_add(1), c.z.wrapping_add(1), seed) * 2.0 - 1.0;
    let v111 = hashf3(c.x.wrapping_add(1), c.y.wrapping_add(1), c.z.wrapping_add(1), seed) * 2.0 - 1.0;
    let x00 = mix(v000, v100, u.x);
    let x10 = mix(v010, v110, u.x);
    let x01 = mix(v001, v101, u.x);
    let x11 = mix(v011, v111, u.x);
    let y0 = mix(x00, x10, u.y);
    let y1 = mix(x01, x11, u.y);
    let v = mix(y0, y1, u.z);
    let dx = du.x * mix(mix(v100 - v000, v110 - v010, u.y), mix(v101 - v001, v111 - v011, u.y), u.z);
    let dy = du.y * mix(x10 - x00, x11 - x01, u.z);
    let dz = du.z * (y1 - y0);
    Vec4::new(v, dx, dy, dz)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn vnoise3(p: WPos, k: i32, n: u32, seed: u32) -> Vec4 {
    vnoise3_raw(p, k, n, seed, IVec3::ZERO)
}

/// Octave `o` of a noise whose base wavelength is 2^n / k: half the
/// wavelength per octave, its own seed, and a lattice shift so that the
/// octaves' cell borders do not line up.
#[inline]
pub fn noise_octave(p: WPos, k: i32, n: u32, o: u32, seed: u32) -> Vec4 {
    let (ko, no) = if n >= o { (k, n - o) } else { (k << (o - n), 0) };
    let unit = (1i32 << no) >> 4;
    let shift = IVec3::new(unit * ((o * 6) & 15) as i32, unit * ((o * 11) & 15) as i32, unit * ((o * 13) & 15) as i32);
    vnoise3_raw(p, ko, no, seed.wrapping_add(o), shift)
}

/// Plain fBm in roughly [-1,1].
pub fn fbm3(p: WPos, k: i32, n: u32, octaves: u32, seed: u32) -> f32 {
    let mut a = 0.0;
    let mut b = 0.5;
    for o in 0..octaves {
        a += b * noise_octave(p, k, n, o, seed).x;
        b *= 0.5;
    }
    a * 2.0 * (1.0 / (1.0 - 0.5f32.powi(octaves as i32)))
}

/// `fbm3` with its gradient per metre: (value, d/dx, d/dy, d/dz). The value is the same as `fbm3`'s.
pub fn fbm3g(p: WPos, k: i32, n: u32, octaves: u32, seed: u32) -> Vec4 {
    let mut a = Vec4::ZERO;
    let mut b = 0.5;
    for o in 0..octaves {
        let (ko, no) = if n >= o { (k, n - o) } else { (k << (o - n), 0) };
        let nz = noise_octave(p, k, n, o, seed);
        let s = ko as f32 / (1u64 << no) as f32;
        a += b * Vec4::new(nz.x, nz.y * s, nz.z * s, nz.w * s);
        b *= 0.5;
    }
    a * (2.0 * (1.0 / (1.0 - 0.5f32.powi(octaves as i32))))
}

// ------------------------------------------------------------------ rivers
// A `river` layer draws rivers along the zero lines of its noise. The water runs a set depth below the
// broad land (the layers 12 km and wider), so it comes down with the land to the sea; the bed, banks,
// flood plain and valley are cut to that level. Twin of the river code in planet.wgsl (river_line,
// river_cut) and terrain.wgsl (terrain_height3): keep the numbers the same, the twin tests compare them.

/// the smallest slope of the river noise that is believed, per metre (flatter than this the lines cross: a pool)
pub const RIVER_GMIN: f32 = 1.2e-4;
/// height of the flood plain above the water
pub const RIVER_BANK: f32 = 1.2;

/// What a river layer found at a place.
#[derive(Clone, Copy, Debug)]
pub struct River {
    /// level of the water surface here, metres above the datum (the sea level away from rivers)
    pub wl: f32,
    /// metres to the middle of the nearest river (f32::MAX far from any)
    pub d: f32,
    /// how far above the sea that river runs, 0 where the land carries none
    pub rise: f32,
    /// for `BodyData::river_clear`: the ground as the river layer met it (the highest, if several layers)
    /// and the level its river would run at here (the lowest); MIN and MAX on a body without rivers
    pub hpre: f32,
    pub w: f32,
    /// and how high the land stands where a river layer's waterfall steps would begin (the highest of the layers,
    /// MIN without rivers): below the sea level here, no river here has steps (`river_steps` starts at a rise of 10 ks)
    pub wmax: f32,
    /// and the largest mask factor of a river layer here
    pub mf: f32,
    /// how much of a waterfall's drop the place is, 0..1 (`river_steps`)
    pub fall: f32,
    /// how much of a river delta's fan the place is, 0..1 (`delta::delta_cut`): its ground and plants
    pub delta: f32,
    /// for `river_flags`: the lowest broad land a river layer met here (MAX on a body without rivers)
    pub land: f32,
}

/// The river's line with its bends: nz = (value, gradient per metre) of the layer's noise, m1, m2, m3 = the
/// three bend noises (512, 256 and 128 m) at the place. Returns (metres to the line, -1..1: where the
/// river narrows and where it pools). Twin of river_bend in planet.wgsl.
pub fn river_bend(nz: Vec4, m1: Vec4, m2: Vec4, m3: Vec4, up: Vec3) -> (f32, f32) {
    let g3 = |v: Vec4| Vec3::new(v.y, v.z, v.w);
    let gt = g3(nz) - up * g3(nz).dot(up);
    let gm0 = gt.length().max(RIVER_GMIN);
    let nv = nz.x + gm0 * (300.0 * m1.x + 160.0 * m2.x + 45.0 * m3.x);
    let gb = g3(m1) * (300.0 / 512.0) + g3(m2) * (160.0 / 256.0) + g3(m3) * (45.0 / 128.0);
    let gv = gt + gm0 * (gb - up * gb.dot(up));
    // (where the bends press the river's lines together more than threefold the distance is taken as if it
    // were threefold: a bound, which is what lets `river_line` stop early)
    (nv.abs() / gv.length().min(3.0 * gm0).max(RIVER_GMIN), m3.x)
}

/// How far from its line a river layer changes the ground at a place, in metres (the flood plain at its
/// widest and the valley side), or 0 where it changes nothing: under the sea, in a hollow far below the
/// river, where its mask is zero. Twin of river_reach in planet.wgsl.
pub fn river_reach(l: &GpuLayer, sea: f32, land: f32, h: f32, mf: f32) -> f32 {
    let ks = l.x[0];
    let x = (land + l.w[3] - sea).max(0.0);
    let w = sea + river_steps(x * x / (x + 4.0 * ks), ks).0;
    if mf <= 0.0 || l.v[0] <= 0.0 || h <= sea - ks || w - h >= 12.0 * ks {
        return 0.0;
    }
    l.v[1] * 4.25 + 3.0 + l.v[2] * (0.4 + (h - w).max(0.0) / (60.0 * ks)).clamp(1.0, 4.0)
}

/// Waterfalls. In the hills a river runs level for a stretch and then drops 7 m (times the relief) at once, over
/// the last 1.5% of the rise between two steps: where the land is steep that is a fall over a cliff, where it is gentle
/// a run of rapids. Near the sea the river runs down smoothly. `rise`: how far above the sea the river would run
/// without its steps. Returns (the rise with the steps, the plunge pool below a drop 0..1, the drop itself 0..1).
/// Twin of river_steps in planet.wgsl.
pub fn river_steps(rise: f32, ks: f32) -> (f32, f32, f32) {
    let u = rise / (7.0 * ks);
    let f = u - u.floor();
    let on = smoothstep(10.0 * ks, 24.0 * ks, rise);
    let stepped = 7.0 * ks * (u.floor() + smoothstep(0.985, 1.0, f));
    let pool = smoothstep(0.86, 0.94, f) * (1.0 - smoothstep(0.978, 0.986, f));
    let fall = smoothstep(0.982, 0.988, f) * (1.0 - smoothstep(0.997, 1.0, f));
    (rise + (stepped - rise) * on, pool * on, fall * on)
}

/// `river_bend` at `p`, or None where the river's line is further off than `rv` metres (`river_reach`).
/// The bends move the line by at most 300, 160 and 45 m, so most places are settled before all three
/// bend noises are read. Also returns, for the tributaries (`river_trib`): which side of the line the place
/// is on (the signed distance where the line is near, else 1e9 with its sign), the distance to the line
/// without its bends (signed, metres) and the selector (`river_sel`).
fn river_line(p: WPos, up: Vec3, k: i32, n: u32, oct: u32, seed: u32, rv: f32) -> (Option<(f32, f32)>, f32, f32, f32) {
    if rv <= 0.0 {
        return (None, 1.0e9, 1.0e9, 0.0);
    }
    let nz = fbm3g(p, k, n, oct, seed);
    let g = Vec3::new(nz.y, nz.z, nz.w);
    let gt = g - up * g.dot(up);
    let gm0 = gt.length().max(RIVER_GMIN);
    let sd0 = nz.x / gm0;
    let sel = river_sel(gt, gm0);
    if nz.x.abs() > gm0 * (3.0 * rv + 505.0) {
        return (None, 1.0e9f32.copysign(nz.x), sd0, sel);
    }
    let m1 = vnoise3_raw(p, 1, 9, seed ^ 0x51ed, IVec3::ZERO);
    let mut nv = nz.x + gm0 * 300.0 * m1.x;
    if nv.abs() > gm0 * (3.0 * rv + 205.0) {
        return (None, 1.0e9f32.copysign(nv), sd0, sel);
    }
    let m2 = vnoise3_raw(p, 1, 8, seed ^ 0x7a3f, IVec3::ZERO);
    nv += gm0 * 160.0 * m2.x;
    if nv.abs() > gm0 * (3.0 * rv + 45.0) {
        return (None, 1.0e9f32.copysign(nv), sd0, sel);
    }
    let m3 = vnoise3_raw(p, 1, 7, seed ^ 0x2c95, IVec3::ZERO);
    let (d, var) = river_bend(nz, m1, m2, m3, up);
    (Some((d, var)), d.copysign(nv + gm0 * 45.0 * m3.x), sd0, sel)
}

/// Where a river has tributaries, 0..1: in the hills, once it runs 8 to 16 m (times the relief) above the sea. `rise`:
/// how far above the sea it runs, before its steps. Twin of river_upland in planet.wgsl.
pub fn river_upland(rise: f32, ks: f32) -> f32 {
    smoothstep(8.0 * ks, 16.0 * ks, rise)
}

/// Which side of a river its tributaries come from, -1..1 (the sign; near 0 none): the way the river's noise rises,
/// against a fixed direction. It turns as the river winds, so the side changes every few kilometres along it, and
/// it costs nothing more than the river's own noise. `gt`: the noise's gradient along the ground. Twin of river_sel
/// in planet.wgsl.
pub fn river_sel(gt: Vec3, gm0: f32) -> f32 {
    gt.dot(Vec3::new(0.48, 0.6, 0.64)) / gm0
}

/// Tributaries: a second network of lines, the zero lines of a noise half as wide as the river's, that joins the
/// river from one side. Each runs from the river out to about a kilometre away, on the side `river_sel` picks (`side`: the
/// signed distance to the river from `river_line`, `sd0` the same without the bends), so that it meets the river and
/// ends in it (a fork), and rises at a source where it fades out. Returns the distance to the tributary's line as
/// `river_cut` takes it (a tributary is narrower: its metres count 1.8 times; and further where it fades), or MAX.
/// `wj`: how far into the river a tributary reaches (the river's width), `up_r`: `river_upland` (tributaries are the
/// headwaters of the hills, none on the coastal plains). Twin of river_trib in planet.wgsl.
#[allow(clippy::too_many_arguments)]
pub fn river_trib(p: WPos, up: Vec3, k: i32, n: u32, seed: u32, rv: f32, side: f32, sd0: f32, sel: f32, wj: f32, up_r: f32) -> f32 {
    if rv <= 0.0 || sd0.abs() > 900.0 || up_r <= 0.0 {
        return f32::MAX;
    }
    let allow = smoothstep(-wj, 0.0, side * sel.signum()) * (1.0 - smoothstep(550.0, 900.0, sd0.abs())) * smoothstep(0.45, 0.60, sel.abs()) * up_r;
    if allow <= 0.0 {
        return f32::MAX;
    }
    let nt = fbm3g(p, k, n - 1, 1, seed ^ 0x3b1d);
    let g = Vec3::new(nt.y, nt.z, nt.w);
    let dt = nt.x.abs() / (g - up * g.dot(up)).length().max(RIVER_GMIN) * 1.8 + (1.0 - allow) * 1.2 * rv;
    if dt > rv {
        return f32::MAX;
    }
    dt
}

/// The cut of a river layer at a place `d` metres from the line: (share of the pull 0..1, the level pulled to,
/// the water level, how far the river is above the sea). `rvar` = the second value of `river_bend`,
/// `land` = the broad land, `h` = the height so far, `mf` = the layer's mask factor, `lmin` = the detail
/// limit (0 on the CPU). The fifth value: how much of a waterfall's drop (`river_steps`) the place is, 0..1.
/// Twin of river_cut in planet.wgsl.
#[allow(clippy::too_many_arguments)]
pub fn river_cut(l: &GpuLayer, sea: f32, land: f32, h: f32, d: f32, rvar: f32, mf: f32, lmin: f32) -> (f32, f32, f32, f32, f32) {
    // (ks: the body's relief knob. Every height here scales with it, so that relief still scales the whole land.)
    let ks = l.x[0];
    let x = (land + l.w[3] - sea).max(0.0);
    let r0 = x * x / (x + 4.0 * ks);
    let (rise, pool, fall) = river_steps(r0, ks);
    let w = sea + rise;
    // small in the hills, full size where it reaches the sea; narrows and pools along the way
    let sz = 1.0 - 0.65 * smoothstep(8.0 * ks, 110.0 * ks, r0);
    let wc = l.v[1] * sz * (1.0 + 0.7 * rvar);
    // (the banks stay walkable: a small stream is a shallow one; below a waterfall it has dug a plunge pool)
    let depth = (l.w[0] * (0.5 + 0.5 * sz) * (1.0 - 0.4 * rvar)).min(0.23 * wc * ks) + 1.6 * ks * pool;
    let bank = RIVER_BANK.min(0.11 * wc) * ks;
    let fp = wc * 2.5 + 3.0;
    let hw = l.v[2] * (0.4 + (h - w).max(0.0) / (60.0 * ks)).clamp(1.0, 4.0);
    // (not out into the sea, and not across a hollow that lies far below the river: it ends at the lip)
    let t = ((1.0 - smoothstep(fp, fp + hw, d)) * mf.clamp(0.0, 1.0) * l.v[0] * smoothstep(sea - ks, sea + 2.5 * ks, h) * (1.0 - smoothstep(0.0, 12.0 * ks, w - h))).clamp(0.0, 1.0);
    // (a grid too coarse to hold the channel gets a wider one, so that far rivers do not break up)
    let wcl = wc.max(0.6 * lmin);
    let tgt = w + bank - (bank + depth) * (1.0 - smoothstep(0.15 * wcl, wcl, d));
    (t, tgt, sea + rise * t, rise, fall * t)
}

/// Ridged fBm in roughly [-1,1] (sharp crests, e.g. dunes and ridgelines).
pub fn ridged3(p: WPos, k: i32, n: u32, octaves: u32, seed: u32) -> f32 {
    let mut a = 0.0;
    let mut b = 0.5;
    for o in 0..octaves {
        a += b * (1.0 - 2.0 * noise_octave(p, k, n, o, seed).x.abs());
        b *= 0.5;
    }
    a * 2.0 * (1.0 / (1.0 - 0.5f32.powi(octaves as i32)))
}

/// Derivative-damped fBm ("erosion" look): slopes suppress small detail,
/// giving sharp ridges and smooth valleys. `up` is the local surface normal
/// of the sphere; only the tangential part of the gradient counts as slope.
pub fn erosion3(p: WPos, k: i32, n: u32, octaves: u32, seed: u32, up: Vec3) -> f32 {
    let mut a = 0.0;
    let mut b = 1.0;
    let mut d = Vec3::ZERO;
    for o in 0..octaves {
        let nz = noise_octave(p, k, n, o, seed);
        let g = Vec3::new(nz.y, nz.z, nz.w);
        d += g - up * g.dot(up);
        a += b * nz.x / (1.0 + d.dot(d));
        b *= 0.5;
    }
    a
}

/// erosion3 with the slope it gives, per metre along the ground: each octave's gradient over the same damping (the
/// damping's own change left out). The gullies run down it (`gully::gully`). Twin of erosion3g in planet.wgsl.
pub fn erosion3g(p: WPos, k: i32, n: u32, octaves: u32, seed: u32, up: Vec3) -> (f32, Vec3) {
    let mut a = 0.0;
    let mut b = 1.0;
    let mut d = Vec3::ZERO;
    let mut gm = Vec3::ZERO;
    for o in 0..octaves {
        let nz = noise_octave(p, k, n, o, seed);
        let g = Vec3::new(nz.y, nz.z, nz.w);
        d += g - up * g.dot(up);
        let dm = 1.0 + d.dot(d);
        a += b * nz.x / dm;
        let (ko, no) = if n >= o { (k, n - o) } else { (k << (o - n), 0) };
        // (octaves 256 m and wider only: the gullies follow the slope of the hills, not of every knoll)
        let wl = (1u32 << no) as f32 / ko as f32;
        gm += g * (b * ((wl >= 256.0) as i32 as f32) / (wl * dm));
        b *= 0.5;
    }
    (a, gm - up * gm.dot(up))
}

/// Alpine ranges, 0..1: a ridged multifractal on a warped domain. The crest lines of the first
/// octave are the ranges (the warp bends and forks them); each further octave is weighted by what
/// the ones before it left, so crests are sharp and carry spurs and horns while the valleys between
/// stay smooth (the look erosion gives: aretes above cirques). Twin of alpine3 in planet.wgsl.
pub fn alpine3(p: WPos, k: i32, n: u32, octaves: u32, seed: u32) -> f32 {
    let wl = (1u64 << n) as f32 / k as f32;
    let wv = vnoise3(p, k, n + 1, seed ^ 0xa1e5);
    let q = p.add(Vec3::new(wv.y, wv.z, wv.w) * (wl * 0.30));
    let mut a = 0.0;
    let mut b = 0.5;
    let mut wgt = 1.0f32;
    for o in 0..octaves {
        let x = noise_octave(q, k, n, o, seed).x;
        let mut r = 1.0 - x.abs().min(1.0);
        r = r * r * wgt;
        wgt = (r * 2.0).clamp(0.0, 1.0);
        a += b * r;
        // (rock breaks at every size: from the fourth octave on a high face keeps its ribs, clefts and ledges)
        if o >= 3 {
            wgt = wgt.max(0.70 * smoothstep(0.10, 0.35, a));
        }
        b *= 0.5;
    }
    a * (1.0 / (1.0 - 0.5f32.powi(octaves as i32)))
}

/// Where a planet's mountains are alpine ranges (1) and where they stay rounded (0), from how rugged the
/// region is (`rugged_region`). Twin of alpine_region in planet.wgsl.
pub fn alpine_region(r: f32) -> f32 {
    smoothstep(-0.24, 0.0, r)
}

/// How rugged a place on the planet is (0.34 on the axis of a mountain belt, falling away to its sides): one field for
/// the body, read by `alpine_region` and `crag_region`. The belts follow the zero lines of a noise 65 km to the cell, so
/// they are some 15 km wide and run for hundreds of kilometres, winding and forking. Inside a belt the mountains are
/// alpine ranges, highest along the axis, and the hills have crags; outside, the old rounded mountains and smooth
/// hills. Twin of rugged_region in planet.wgsl.
pub fn rugged_region(p: WPos, seed: u32) -> f32 {
    0.34 - 2.4 * vnoise3(p, 1, 16, seed ^ RUGGED_SEED).x.abs()
}
/// The same on a simulated planet: its map knows where the mountains are. Twin of geo_rugged in planet.wgsl.
pub fn geo_rugged(relief: f32) -> f32 {
    (relief - 0.5) * 0.9
}
pub const RUGGED_SEED: u32 = 0x2dfc51;

/// Where a planet has crags (see `crag3`): its most rugged regions. Twin of crag_region in planet.wgsl.
pub fn crag_region(r: f32) -> f32 {
    smoothstep(0.10, 0.34, r)
}
/// The middle of a mountain belt (1 within some 2 km of its axis, 0 from about 8 km): where the alpine range
/// is highest and runs on between the massifs. Twin of belt_core in planet.wgsl.
pub fn belt_core(r: f32) -> f32 {
    smoothstep(-0.10, 0.25, r)
}
/// Rivers rise in the ranges: towards the axis of a belt a river's cut no longer holds the range down, so the
/// range stands over the valley and the river comes out of it (its water is under the rock there). 1 outside a
/// belt, 0 on its axis. Costs nothing: the region is asked for the range anyway. Twin of belt_source in planet.wgsl.
pub fn belt_source(r: f32) -> f32 {
    1.0 - smoothstep(-0.05, 0.24, r)
}
/// The main crest of a belt: 0 some 5 km from its axis, 1 on the axis itself, rounded at both ends (the peaks
/// and cols along it come from the layer's own ridges). Twin of belt_crest in planet.wgsl.
pub fn belt_crest(r: f32) -> f32 {
    let t = ((r + 0.10) / 0.44).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// How much of an alpine layer's mask the axis of a belt makes up for (see the layer loop).
pub const ALPINE_JOIN: f32 = 2.6;

/// Broken crests: notches, cols and gully cuts in the upper part of the mountains, with a tooth here and there between
/// them, so that a range seen from far off stands against the sky with a ragged line, not a smooth one. Grows with the
/// height the mountains have here (`mtn`): none below 300 m of it, whole from 1100 m (the horns: 120 m and 450 m); and only on land
/// (`above`, the height above the sea): none below 100 m, whole from 400 m (the sea bed's mountains stay as they were). The cuts are V-shaped grooves
/// along the zero lines of four octaves (2048 m down to 256 m), as deep as 0.2 of the mountains' height (at most
/// `CREST_DEPTH`); the shaders fade each part out with distance by its
/// own width, as they do the noise octaves. Applied after the layers on bodies with alpine ranges (`BodyData::crest`),
/// not under a slope cap, and not in the broad shape of the land; scaled by the relief and mountain_height knobs as
/// k * crest_breakup(p, seed, mtn / k, (h - sea) / k). Twin of crest_breakup in planet.wgsl.
pub const CREST_SEED: u32 = 0x5c3e7;
pub const CREST_DEPTH: f32 = 450.0;
/// How much higher the highest horns can stand (the last line of `crest_breakup` adds at most 0.95 of it).
pub const CREST_HORN: f32 = 900.0;
pub fn crest_breakup(p: WPos, seed: u32, mtn: f32, above: f32) -> f32 {
    let high = smoothstep(100.0, 400.0, above);
    let w = smoothstep(300.0, 1100.0, mtn) * high;
    // (the horns belong to lower ranges as well: a ridge the planet map lifts has few metres of mountains of its own)
    let wh = smoothstep(120.0, 450.0, mtn) * high;
    if wh <= 0.0 {
        return 0.0;
    }
    let mut v = 0.0;
    let mut sharp = 0.0;
    let mut x1 = 0.0;
    for o in 0..4u32 {
        let x = noise_octave(p, 1, 11, o, seed ^ CREST_SEED).x;
        let c = (1.0 - 2.6 * x.abs()).max(0.0);
        v -= c * c * (1.0 - 0.25 * o as f32);
        // (the teeth stand between the 1024 m cuts, where that octave is furthest above them)
        if o == 1 {
            let t = x.max(0.0);
            v += 0.8 * t * t;
            x1 += x;
        } else if o == 2 {
            x1 += x;
        } else if o == 3 {
            x1 += 0.6 * x;
        }
        // (sharp ridges along the zero lines of the two finer octaves, so a horn has an edge and steps in its flanks)
        if o >= 2 {
            let r = 1.0 - (2.2 * x.abs()).min(1.0);
            sharp += (80.0 + 40.0 * o as f32) * (r * r - 0.25);
        }
    }
    let d = (0.2 * mtn).min(CREST_DEPTH) * w * v;
    // (what stands high stands higher still, and most where the teeth are: horns over their shoulders, with
    // saddles between. Summits of one height side by side read as one flat top from afar. From 600 m above the sea.
    // The curve is wide, so the noise hardly ever runs into its ends: a clipped saddle is a level top again.)
    let e = (above + d - 600.0).max(0.0);
    let t = e / (e + 500.0);
    d + wh * t * (CREST_HORN * t * (smoothstep(-0.9, 0.8, x1) - 0.35) + sharp)
}

/// The shape of the mountains the planet map lifts (a simulated planet's): `ribs` of up to 100 m run down their sides
/// from 120 m above the sea, whole from 450 m. Without them a range is one smooth cone. The range's own mountains
/// (`mtn`), which alone are a block with steep walls, are lowered there to 0.4 of their height, and the ribs grow
/// with them instead, so the summit is the place where the ribs meet; creases along the zero lines of three octaves
/// of the crests' noise break them into peaks and cols, and the highest stand higher still. `g`: the map's slope.
/// Twin of range_shape in planet.wgsl.
pub fn range_shape(p: WPos, up: Vec3, seed: u32, mtn: f32, above: f32, g: Vec3) -> f32 {
    let m = mtn.max(0.0);
    let q = m / (1.0 + m / 600.0);
    // (high rock is broken rock: without humps and notches of 16 m to 4 m the faces of the ribs met in ruled lines, the
    // walls had edges cut with a knife and the benches were billiard tables, which snow showed best of all. `bend`
    // moves the place a few metres to and fro, so the ridge lines wind.)
    let j = smoothstep(0.03, 0.12, g.length()) * smoothstep(260.0, 420.0, above);
    let mut jag = 0.0;
    let mut n6 = 0.0;
    let mut bend = Vec3::ZERO;
    if j > 0.0 {
        for o in 6..10u32 {
            let n = noise_octave(p, 1, 11, o, seed ^ CREST_SEED);
            if o == 6 {
                n6 = n.x;
            }
            jag += j * [0.0, 2.6, 1.5, 0.8][o as usize - 6] * n.x;
            bend += Vec3::new(n.y, n.z, n.w) * (j * [2.2, 0.9, 0.0, 0.0][o as usize - 6]);
        }
    }
    let p = p.add(bend);
    let gl = g.length();
    // (the long foot of a mountain is gentle on the map: its spurs and valleys are cut deeper)
    let d = 175.0 * gl.min(0.35).sqrt() * (1.7 - 0.7 * smoothstep(400.0, 900.0, above)) + 0.5 * q;
    let mut cr = 0.0;
    let mut x = Vec3::ZERO;
    for o in 1..4u32 {
        let v = noise_octave(p, 1, 11, o, seed ^ CREST_SEED).x;
        x[o as usize - 1] = v;
        cr += (0.65 - 0.13 * o as f32) * (0.58 - (1.9 * v.abs()).min(1.0));
    }
    let mut s = d * crate::gully::ribs(p, up, g, seed ^ crate::gully::RIB_SEED) + q * cr;
    // (where crests of several sizes and a rib meet in one point they would add up to a thorn: the top is blunted)
    let over = (s - 0.55 * d - 0.3 * q).max(0.0);
    s -= 0.5 * over * over / (over + 50.0);
    // (and broken: grooves of 128 m and 64 m cut what stands up there into towers and steps)
    // (and frost has cut the high flanks into spurs with couloirs between: smooth, they were sugarloaves)
    let hi = smoothstep(700.0, 1100.0, above);
    let mut spurs = 0.0;
    if over > 0.0 || hi > 0.0 {
        let k = smoothstep(0.0, 90.0, over);
        let n4 = noise_octave(p, 1, 11, 4, seed ^ CREST_SEED).x;
        let n5 = noise_octave(p, 1, 11, 5, seed ^ CREST_SEED).x;
        s -= k * (48.0 * (1.0 - (2.4 * n4.abs()).min(1.0)) + 26.0 * (1.0 - (2.4 * n5.abs()).min(1.0)));
        // (the wide ones have a sharp crest, the finer ones a sharp bed: crests of all sizes met in thorns, and with
        // beds alone a ridge fell apart into round pillars)
        spurs = hi * (48.0 * spur(x.z) - 14.0 * spur(n4) - 21.0 * spur(n5) - 11.0 * j * spur(n6));
    }
    let h = s - 0.6 * m;
    let e = (above + h - 600.0).max(0.0);
    let t = e / (e + 500.0);
    let h = h + smoothstep(120.0, 450.0, mtn) * t * t * 200.0 * (smoothstep(-0.9, 0.8, x.x + x.y + 0.6 * x.z) - 0.35) + spurs;
    let h = h + 0.6 * jag;
    // Beds of hard and soft rock: walls and benches in turn, of two sizes, that dip and come and go along a face.
    let w = smoothstep(0.06, 0.2, gl);
    h + 0.6 * jag + w * (smoothstep(-0.7, 0.0, x.z) * bench(above + h, 46.0, 0.6 * x.y) + smoothstep(-0.6, 0.1, x.x - x.y) * bench(above + h, 15.0, 1.4 * x.z))
}

/// A sharp spur along the zero line of a noise `v`, a hollow to both sides. Twin of spur in planet.wgsl.
fn spur(v: f32) -> f32 {
    let r = 1.0 - (2.2 * (v * v + 0.002).sqrt()).min(1.0);
    r * r - 0.3
}

/// Height added by beds of rock about `size` metres thick (0.7 to 2 times that) at a height `y`: six tenths of each a
/// wall, the rest a bench. `dip` shifts them, in beds. Twin of bench in planet.wgsl.
fn bench(y: f32, size: f32, dip: f32) -> f32 {
    let v = y / size + dip;
    let w = v + 0.22 * (2.3 * v).sin();
    let u = w - w.floor();
    0.9 * size * (0.583 * u).min(0.875 * (1.0 - u))
}

/// How much of `range_shape` a place has instead of `crest_breakup`. Twin of range_share in planet.wgsl.
pub fn range_share(relief: f32, above: f32, open: f32) -> f32 {
    smoothstep(0.04, 0.25, relief) * smoothstep(60.0, 300.0, above) * open
}

/// Cirque lakes (tarns): small round lakes in bowls just below the crests of the alpine ranges. Each cell of a 2048 m
/// lattice holds one candidate place (jittered as the craters' are, its middle 512 to 1536 m into the cell); one
/// within 400 m of the datum sphere is projected onto it (`tarn_cell`). There a tarn lies if the alpine range is
/// strong (its share of the place over 0.6), high (more than 700 m of mountains, 1200 m above the sea) and no river
/// or lake cuts it, and the place is a hollow or a bench rather than a spur or a summit (`tarn_level`). Its water is level at `level`: the height of its middle as the first
/// `TARN_CAP` octaves of every layer have it (so the same whatever the distance), less 0.3 of its radius `r0` (55 to
/// 110 m), so that the bowl is cut into the slope, a headwall above it and a lip below. `tarn_shape` gives the
/// ground that replaces the layers' out to 1.3 radii (the bowl, then a rim a few metres above the water) and blends
/// back to them by 2.6 radii; the sums all blend to it (`tarn_blend`), so the shape field leaves it as it is but for
/// the relief, which scales the water with it (as it does a river's). Applied after the layers (and the broken
/// crests) on the bodies that have broken crests, sized by the same knobs. The shaders take the places and levels
/// from the CPU (`Terrain::tarns_near`, `tarn_find` in planet.wgsl); `tarn_shape` and `tarn_blend` have twins there.
pub const TARN_SEED: u32 = 0x7a2e5;
pub const TARN_CAP: u32 = 4;
/// How far below its level the full-detail ground at a cirque lake's middle may lie (metres; see `tarn_level`).
pub const TARN_PERCH: f32 = 12.0;
/// the lattice's cell, metres (2^TARN_N)
pub const TARN_N: u32 = 11;

#[derive(Clone, Copy, Debug)]
pub struct TarnSite {
    /// the middle on the datum sphere, and the up there
    pub c: WPos,
    pub up: Vec3,
    /// radius of the water, metres
    pub r0: f32,
}

/// The candidate place of a lattice cell, None if it lies more than 400 m off the datum sphere (radius `rad`).
pub fn tarn_cell(cell: IVec3, seed: u32, rad: f32) -> Option<TarnSite> {
    let h = hash3(cell.x, cell.y, cell.z, seed ^ TARN_SEED);
    let j = Vec3::new((h & 0x3ff) as f32, ((h >> 10) & 0x3ff) as f32, ((h >> 20) & 0x3ff) as f32) * (1024.0 / 1023.0) + 512.0;
    let pos = IVec3::new(cell.x.wrapping_shl(TARN_N), cell.y.wrapping_shl(TARN_N), cell.z.wrapping_shl(TARN_N)).as_vec3() + j;
    let len = pos.length();
    if (len - rad).abs() > 400.0 {
        return None;
    }
    let up = pos / len;
    let cs = up * rad;
    let fl = cs.floor();
    Some(TarnSite { c: WPos { i: fl.as_ivec3(), f: cs - fl }, up, r0: 55.0 + (55.0 / 3.0) * (h >> 30) as f32 })
}

/// The candidate place whose tarn would reach `p` (within 2.6 radii), and how far it is. Candidates are at least 613 m
/// apart along the sphere (1024 m in 3D, at most 800 m of it across the sphere) and reach at most 286 m: never two.
pub fn tarn_site(p: WPos, seed: u32, rad: f32) -> Option<(TarnSite, f32)> {
    let (c, f) = lattice(p, 1, TARN_N, IVec3::ZERO);
    let b = IVec3::new(if f.x < 0.5 { -1 } else { 0 }, if f.y < 0.5 { -1 } else { 0 }, if f.z < 0.5 { -1 } else { 0 });
    let mut best: Option<(TarnSite, f32)> = None;
    for dz in 0..2 {
        for dy in 0..2 {
            for dx in 0..2 {
                let Some(t) = tarn_cell(c.wrapping_add(b).wrapping_add(IVec3::new(dx, dy, dz)), seed, rad) else { continue };
                let d = p.delta(t.c).length();
                if d < 2.6 * t.r0 && best.is_none_or(|o| d < o.1) {
                    best = Some((t, d));
                }
            }
        }
    }
    best
}

/// (the ground's height, its share of the place, the water's share) at `x` radii from a tarn's middle (`r0`, `level`).
pub fn tarn_shape(x: f32, r0: f32, level: f32) -> (f32, f32, f32) {
    let t = if x < 1.0 { level - (6.0 + 0.2 * r0) * (1.0 - x * x) } else { level + 4.0 * smoothstep(1.0, 1.3, x) };
    (t, 1.0 - smoothstep(1.3, 2.6, x), 1.0 - smoothstep(1.15, 1.3, x))
}

/// Blend the sums to the level ground `t` by `w`: every part the layers added goes by the same share, and the land
/// itself (`hr` less the parts) becomes `t`, so the shape field's knobs find nothing of the layers to scale there.
pub fn tarn_blend(s: &mut crate::shape::Sums, t: f32, w: f32) {
    let k = 1.0 - w;
    s.h = s.h * k + w * t;
    s.hr = s.hr * k + w * t;
    for v in [&mut s.mtn, &mut s.rug, &mut s.carve, &mut s.mtn_r, &mut s.rug_r, &mut s.carve_r, &mut s.tc, &mut s.pm, &mut s.pr, &mut s.pbw, &mut s.pbt, &mut s.pc] {
        *v *= k;
    }
}

// ------------------------------------------------------------------ volcanoes

/// Volcanoes: a few cones per planet, along the alpine belts and on islands in the open ocean (`BodyData::find_volcanoes`,
/// worked out once when the body is made). A cone is laid over the layers as a tarn is (`volcano_shape`, `tarn_blend`):
/// steep stratovolcanoes with a summit crater and big gentle shield volcanoes with a caldera, ribbed by radial gullies.
/// Near the top their ground is lava field (the climate's lava noise is raised there: `volcano_lava`), with tongues of
/// it running down the gullies; lower down the place's own biome comes back. The shaders get the list with the terrain
/// edits (kind: `p` = base, height, kind + 2 if active, crater radius; `cf.w` = radius). Twins in planet.wgsl.
pub const VOLC_SEED: u32 = 0x5e1c7;
/// candidate places tried on a planet
const VOLC_TRIES: u32 = 900;

#[derive(Clone, Copy, Debug)]
pub struct Volcano {
    /// the middle on the datum sphere, and the up there
    pub c: WPos,
    pub up: Vec3,
    /// radius of the foot, metres
    pub r: f32,
    /// the height of the land round the foot (the sea bed for an island), and the rim above it
    pub base: f32,
    pub h: f32,
    /// radius of the summit crater (caldera), metres
    pub crater: f32,
    /// 0 stratovolcano, 1 shield
    pub kind: u32,
    /// a glow in the crater at night
    pub active: bool,
}

/// The cone above its base at `x` foot radii from the middle (crater radius `xr` in foot radii): a stratovolcano's
/// is concave (h (1 - u)^2.5: steep near the top, a long gentle apron), a shield's a low dome; a crater sunk in the
/// top with a small lip at its rim.
pub fn volcano_profile(x: f32, kind: u32, h: f32, xr: f32) -> f32 {
    let cone = |u: f32| {
        if kind == 0 {
            let a = 1.0 - u.min(1.0);
            h * a * a * a.sqrt()
        } else {
            h * (1.0 - smoothstep(0.0, 1.0, u))
        }
    };
    let rim = cone(xr);
    let e = (x - xr) / (0.3 * xr);
    let lip = 0.015 * h * (-e * e).exp();
    if x < xr {
        let q = (x / xr) * (x / xr);
        let wall = if kind == 0 { q * q } else { q * q * q * q };
        rim - volcano_depth(kind, h) * (1.0 - wall) + lip
    } else {
        cone(x) + lip
    }
}

/// How deep the crater is sunk below its rim.
pub fn volcano_depth(kind: u32, h: f32) -> f32 {
    if kind == 0 { 0.12 * h } else { 0.06 * h }
}

/// The bearing of `p` round the middle of a cone, 0..1 for a turn (None at the middle itself).
pub fn volcano_bearing(p: WPos, c: WPos, up: Vec3) -> Option<f32> {
    let d = p.delta(c);
    let t = d - up * d.dot(up);
    if t.length() < 1.0 {
        return None;
    }
    let e1 = up.cross(if up.y.abs() < 0.9 { Vec3::Y } else { Vec3::X }).normalize();
    let e2 = up.cross(e1);
    Some(t.dot(e2).atan2(t.dot(e1)) * (0.5 / std::f32::consts::PI) + 0.5)
}

/// Value noise round a turn of bearing `a`, `m` cells to the turn, -1..1.
pub fn volcano_oct(a: f32, m: i32, s: u32) -> f32 {
    let u = a * m as f32;
    let i = u.floor();
    let f = u - i;
    let i0 = (i as i32).rem_euclid(m);
    let v0 = hashf3(i0, 0, 0, s) * 2.0 - 1.0;
    let v1 = hashf3((i0 + 1) % m, 0, 0, s) * 2.0 - 1.0;
    v0 + (v1 - v0) * (f * f * (3.0 - 2.0 * f))
}

/// A noise that changes only round the cone (-1.5..1.5, mostly within 1): the same along each line down its flank.
/// Value noise of the bearing, `n` and `2n` cells to the turn (cheap on the GPU, where this runs for every height:
/// a 3D noise here cost milliseconds).
pub fn volcano_radial(p: WPos, c: WPos, up: Vec3, n: u32, seed: u32) -> f32 {
    match volcano_bearing(p, c, up) {
        Some(a) => volcano_oct(a, n as i32, seed) + 0.5 * volcano_oct(a, 2 * n as i32, seed ^ 0x9e37),
        None => 0.0,
    }
}

/// Value noise of bearing `a` (`m` cells to the turn) and `y` (one cell a unit), -1..1.
pub fn volcano_n2(a: f32, y: f32, m: i32, s: u32) -> f32 {
    let u = a * m as f32;
    let i = u.floor();
    let f = u - i;
    let i0 = (i as i32).rem_euclid(m);
    let i1 = (i0 + 1) % m;
    let j = y.floor();
    let g = y - j;
    let j0 = j as i32;
    let v00 = hashf3(i0, j0, 0, s) * 2.0 - 1.0;
    let v10 = hashf3(i1, j0, 0, s) * 2.0 - 1.0;
    let v01 = hashf3(i0, j0 + 1, 0, s) * 2.0 - 1.0;
    let v11 = hashf3(i1, j0 + 1, 0, s) * 2.0 - 1.0;
    let (fs, gs) = (f * f * (3.0 - 2.0 * f), g * g * (3.0 - 2.0 * g));
    let a0 = v00 + (v10 - v00) * fs;
    let a1 = v01 + (v11 - v01) * fs;
    a0 + (a1 - a0) * gs
}

/// How worn the cone is at bearing `a`, 0.1..1: one side, from the seed, is the old and wet one, more eroded (and
/// greener lower down).
pub fn volcano_side(a: f32, seed: u32) -> f32 {
    0.55 + 0.45 * ((a - hashf3(4, 0, 0, seed ^ 0x0d)) * std::f32::consts::TAU).cos()
}

/// The ribs and gullies down a cone at bearing `a`, `x` foot radii out (about -2.5..1.5): the lines wander as they
/// go down (the bearing is warped by a noise of both), fine rills high up give way to fewer, broader gullies lower
/// down, so they seem to merge downhill; a few of those are cut deep into barrancas, and the worn side is cut deeper.
pub fn volcano_rib(a: f32, x: f32, seed: u32) -> f32 {
    let aw = a + 0.05 * volcano_n2(a, x * 5.0, 9, seed ^ 0x3c1) + 0.015 * volcano_n2(a, x * 12.0, 17, seed ^ 0x3c3) + 0.02 * volcano_oct(a, 23, seed ^ 0x3c2);
    let fine = 1.2 * (volcano_oct(aw, 46, seed ^ 0x51).abs() - 0.45);
    let midn = volcano_oct(aw, 21, seed ^ 0x52);
    let mid = 1.2 * (midn.abs() - 0.45);
    let wf = 1.0 - smoothstep(0.3, 0.6, x);
    let barr = smoothstep(0.3, 0.7, volcano_oct(aw, 5, seed ^ 0x53)) * smoothstep(0.3, 0.6, x) * (1.0 - smoothstep(0.0, 0.1, midn.abs()));
    let r = 0.6 * volcano_oct(aw, 9, seed) + mid + (fine - mid) * wf - 1.6 * barr;
    r * (0.5 + 0.8 * volcano_side(a, seed))
}

/// Cinder cones on the apron of a cone of foot radius `r` and height `h`, at bearing `a` and `x` foot radii out:
/// (the height they add, how much of a cone's flank the place is, 0..1). Up to five from the seed, 0.45 to 0.85 out,
/// a few hundred metres across, each with a small crater.
pub fn volcano_cinders(a: f32, x: f32, r: f32, h: f32, seed: u32) -> (f32, f32) {
    let (mut t, mut m) = (0.0f32, 0.0f32);
    if !(0.38..0.95).contains(&x) {
        return (t, m);
    }
    for k in 0..5 {
        let hk = hashf3(5, k, 0, seed ^ 0xc1d);
        if hk > 0.8 {
            continue;
        }
        let ak = hashf3(6, k, 0, seed ^ 0xc1d);
        let xk = 0.45 + 0.4 * hashf3(7, k, 0, seed ^ 0xc1d);
        let rk = r * (0.025 + 0.03 * hk);
        let mut da = a - ak;
        da -= da.round();
        let dt = da * std::f32::consts::TAU * x * r;
        let dx = (x - xk) * r;
        let q = (dx * dx + dt * dt).sqrt() / rk;
        if q < 1.0 {
            let ht = (rk * 0.4).min(0.05 * h);
            t += ht * ((1.0 - smoothstep(0.25, 1.0, q)) - 0.45 * (1.0 - smoothstep(0.0, 0.28, q)));
            m = m.max(1.0 - smoothstep(0.7, 1.0, q));
        }
    }
    (t, m)
}

/// The notch in the crater's rim at bearing `a`, 0..1 (a breach a few degrees wide, at a bearing from the seed).
pub fn volcano_notch(a: f32, seed: u32) -> f32 {
    let mut da = a - hashf3(3, 0, 0, seed ^ 0x0c);
    da -= da.round();
    let e = da / 0.03;
    (-e * e).exp()
}

/// (the ground's height, its share of the place) at `p` for volcano `v` over ground `hraw` (the layers' height
/// there), None beyond its reach (1.25 radii). On the apron the land's own peaks stand out of the cone.
pub fn volcano_shape(p: WPos, v: &Volcano, seed: u32, hraw: f32) -> Option<(f32, f32)> {
    let x = p.delta(v.c).length() / v.r;
    if x >= 1.25 {
        return None;
    }
    let xr = v.crater / v.r;
    let mut t = v.base + volcano_profile(x, v.kind, v.h, xr);
    if let Some(a) = volcano_bearing(p, v.c, v.up) {
        let s = seed ^ VOLC_SEED;
        let env = smoothstep(1.3 * xr, 2.5 * xr, x) * (1.0 - smoothstep(0.75, 1.0, x));
        if env > 0.0 {
            t += volcano_rib(a, x, s) * env * v.h * if v.kind == 0 { 0.04 } else { 0.012 };
        }
        t += volcano_cinders(a, x, v.r, v.h, s).0;
        let nd = smoothstep(0.5 * xr, xr, x) * (1.0 - smoothstep(xr, 3.0 * xr, x));
        if nd > 0.0 {
            t -= volcano_notch(a, s) * nd * 0.7 * volcano_depth(v.kind, v.h);
        }
    }
    let keep = smoothstep(0.5, 0.8, x) * smoothstep(-50.0, 250.0, hraw - t);
    Some((t, (1.0 - smoothstep(0.85, 1.25, x)) * (1.0 - keep)))
}

/// How much the lava noise of the climate is raised at `p` by volcano `v`: a lava field over the upper cone, with tongues
/// down the flanks.
pub fn volcano_lava1(p: WPos, v: &Volcano, seed: u32) -> f32 {
    let x = p.delta(v.c).length() / v.r;
    if x >= 1.0 {
        return 0.0;
    }
    let tongue = volcano_radial(p, v.c, v.up, 6, seed ^ VOLC_SEED ^ 0x1a7a);
    let (a, b, k) = if v.kind == 0 { (0.30, 0.55, 0.45) } else { (0.25, 0.65, 0.35) };
    1.2 * (1.0 - smoothstep(a, b, x - k * tongue.max(0.0)))
}

/// Crags, 0..1: rock outcrops, tors and cliff bands at human scale. Whole regions have them and
/// others have none (`crag_region`, applied by the layer loop); inside a region they come in groups
/// about a kilometre across. An outcrop is a step with a wall a few metres wide, some with a second
/// tier, a blocky top and a talus slope at the foot. On a hillside the same step is a band of cliff. Twin of crag3 in planet.wgsl.
pub fn crag3(p: WPos, k: i32, n: u32, seed: u32) -> f32 {
    let m = smoothstep(-0.15, 0.35, vnoise3(p, 1, 10, seed ^ 0xc4ab).x);
    if m <= 0.0 {
        return 0.0;
    }
    let b = noise_octave(p, k, n, 0, seed).x + 0.45 * noise_octave(p, k, n, 1, seed).x + 0.22 * noise_octave(p, k, n, 2, seed).x;
    let th = 0.50 - 0.22 * m;
    // (the wall, and the talus at its foot: the lowest quarter of the step is a slope of some 35 degrees)
    let t1 = 0.72 * smoothstep(th, th + 0.07, b) + 0.28 * smoothstep(th - 0.11, th + 0.01, b);
    if t1 <= 0.0 {
        return 0.0;
    }
    let t2 = smoothstep(th + 0.24, th + 0.30, b);
    let top = 0.10 * noise_octave(p, k, n, 3, seed).x;
    m * (t1 * (0.55 + top) + 0.40 * t2)
}

/// Impact craters: one bowl-with-rim per lattice cell, summed over octaves.
/// Roughly [-1, 0.3].
pub fn craters3(p: WPos, k: i32, n: u32, octaves: u32, seed: u32) -> f32 {
    let mut a = 0.0;
    let mut b = 1.0;
    for o in 0..octaves {
        let (ko, no) = if n >= o { (k, n - o) } else { (k << (o - n), 0) };
        let (c, f) = lattice(p, ko, no, IVec3::ZERO);
        // the 8 cells around the nearest lattice corner
        let bx = if f.x < 0.5 { -1 } else { 0 };
        let by = if f.y < 0.5 { -1 } else { 0 };
        let bz = if f.z < 0.5 { -1 } else { 0 };
        let mut best = 9.0f32;
        for dz in 0..2 {
            for dy in 0..2 {
                for dx in 0..2 {
                    let (ox, oy, oz) = (bx + dx, by + dy, bz + dz);
                    let h = hash3(c.x.wrapping_add(ox), c.y.wrapping_add(oy), c.z.wrapping_add(oz), seed.wrapping_add(o));
                    let jit = Vec3::new((h & 0x3ff) as f32, ((h >> 10) & 0x3ff) as f32, ((h >> 20) & 0x3ff) as f32) * (0.5 / 1023.0) + 0.25;
                    let r = 0.16 + 0.26 * (h >> 30) as f32 * (1.0 / 3.0);
                    let dist = (Vec3::new(ox as f32, oy as f32, oz as f32) + jit - f).length();
                    best = best.min(dist / r);
                }
            }
        }
        let bowl = if best < 1.0 { best * best - 1.0 } else { 0.0 };
        let rim = 0.3 * (1.0 - smoothstep(1.0, 1.5, best)) * smoothstep(0.7, 1.0, best);
        a += b * (bowl + rim);
        b *= 0.5;
    }
    a
}

/// Best (k, n) with wavelength 2^n / k close to `wavelength` metres.
pub fn wavelength_to_kn(wavelength: f32) -> (i32, u32) {
    let w = wavelength.max(0.05) as f64;
    let mut best = (1i32, 0u32, f64::MAX);
    for k in [1i32, 3, 5, 7] {
        let n = (w * k as f64).log2().round().clamp(0.0, 24.0) as u32;
        let err = (((1u64 << n) as f64 / k as f64) / w).ln().abs();
        if err < best.2 {
            best = (k, n, err);
        }
    }
    (best.0, best.1)
}


// ------------------------------------------------------------------ recipes

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum NoiseKind {
    #[default]
    Fbm,
    Erosion,
    Ridged,
    Craters,
    /// ridged multifractal on a warped domain, 0..1: alpine ranges (see `alpine3`); skipped where its mask is not above 0
    Alpine,
    /// rock outcrops and cliff bands at human scale in regions of their own, 0..1 (see `crag3`); skipped where its mask is not above 0, and under water
    Crag,
    /// the Earth map's elevation in metres above the sea (earth.rs): amplitude 1 is the real Earth
    Earth,
    /// the Earth map's relief, 0 (plains) .. 1 (high mountains): a mask for mountain layers
    #[serde(rename = "earth_relief")]
    EarthRelief,
    /// keeps the Earth map's coasts: land the map calls land stays above the sea, sea stays below it, except within
    /// `lo` metres (height in the map) of the shore, where the layers before draw the coast. No amplitude.
    #[serde(rename = "earth_coast")]
    EarthCoast,
    /// the rivers and lakes of a simulated planet (geomap.rs; op river): their beds, banks and water. No amplitude.
    #[serde(rename = "geo_river")]
    GeoRiver,
    /// a simulated planet's open ground: 0 on a valley's floor and in a lake, 1 away from them (a mask)
    #[serde(rename = "geo_open")]
    GeoOpen,
}

impl NoiseKind {
    /// a layer kind that reads the Earth map
    pub fn is_earth(self) -> bool {
        matches!(self, NoiseKind::Earth | NoiseKind::EarthRelief | NoiseKind::EarthCoast)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Remap {
    /// use the noise value as is ([-1,1])
    #[default]
    None,
    /// smoothstep(lo, hi, v) -> [0,1]
    Smoothstep,
    /// max(v * 0.5 + 0.5, 0) -> [0,1]
    Unit,
    /// 1 - smoothstep(lo, hi, |v|): 1 along the zero set of the noise (rivers, canyons)
    Valley,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    /// height += amplitude * (value + bias) * mask
    #[default]
    Add,
    /// no height change; the value (times its own mask) is kept for later layers to use as a mask
    Mask,
    /// height = mix(height, sea_level + target, value * mask [* smoothstep(sea+blend_lo, sea+blend_hi, height)])
    /// (with blend_hi below blend_lo the band works the other way: 1 - smoothstep(sea+blend_hi, sea+blend_lo, height))
    Blend,
    /// rivers along the zero lines of the noise, with water that comes down with the broad land to the sea:
    /// `lo` = half the width of the water at the sea (metres), `hi` = half the width of the valley,
    /// `target` = the river's level against the broad land (negative: below it), `bias` = depth of the water
    River,
}

/// One layer of a terrain recipe. Layers run in order.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Layer {
    pub name: String,
    pub noise: NoiseKind,
    /// base wavelength in metres (snapped to 2^n / k, k in 1,3,5,7)
    pub wavelength: f32,
    pub octaves: u32,
    pub seed: u32,
    pub amplitude: f32,
    pub bias: f32,
    pub remap: Remap,
    pub lo: f32,
    pub hi: f32,
    /// value = pow(max(value, 0), power) after remap (1 = off)
    pub power: f32,
    /// name of an earlier layer whose value scales this one: factor = mask_bias + mask_scale * value
    pub mask: String,
    pub mask_bias: f32,
    pub mask_scale: f32,
    pub op: Op,
    /// Blend: target height relative to sea level, and the optional height band.
    /// Alpine: the share (0..1) of the mountain layers before it that the range replaces.
    /// Crag: blend_lo..blend_hi are the heights above the sea over which crags come in (none on the sea bed).
    pub target: f32,
    pub blend_lo: f32,
    pub blend_hi: f32,
}

impl Default for Layer {
    fn default() -> Self {
        Layer {
            name: String::new(),
            noise: NoiseKind::Fbm,
            wavelength: 1000.0,
            octaves: 4,
            seed: 0,
            amplitude: 100.0,
            bias: 0.0,
            remap: Remap::None,
            lo: 0.0,
            hi: 1.0,
            power: 1.0,
            mask: String::new(),
            mask_bias: 0.0,
            mask_scale: 1.0,
            op: Op::Add,
            target: 0.0,
            blend_lo: 0.0,
            blend_hi: 0.0,
        }
    }
}

/// Layered terrain recipe: `height = base + layers...` (metres above the body's datum radius).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TerrainRecipe {
    pub base: f32,
    /// sea level in metres above the datum radius; None = no water
    pub sea_level: Option<f32>,
    pub layers: Vec<Layer>,
    /// simulate the planet (geology.rs) and draw the map layers (`earth`, `earth_relief`, `earth_coast`, `geo_river`,
    /// `geo_open`) from what comes of it, not from the Earth map
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geology: Option<crate::geology::GeoRules>,
}

impl Default for TerrainRecipe {
    fn default() -> Self {
        TerrainRecipe { base: 0.0, sea_level: None, layers: vec![], geology: None }
    }
}

/// Vegetation and surface-cover rules.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Biome {
    /// trees, ground cover and grass grow here
    pub vegetation: bool,
    pub forest_wavelength: f32,
    /// forest noise thresholds (density ramps from 0 to 1 between them)
    pub forest_lo: f32,
    pub forest_hi: f32,
    /// forests thin out between these heights (metres)
    pub treeline: [f32; 2],
    pub conifer_wavelength: f32,
    /// broadleaf gives way to conifers between these heights
    pub conifer_line: [f32; 2],
    pub snow_line: [f32; 2],
    /// metres added to the height used by the lines above at the poles (cold caps)
    pub polar: f32,
    /// surface colours for bodies without vegetation: plains and rock
    pub tint_a: [f32; 3],
    pub tint_b: [f32; 3],
}

impl Default for Biome {
    fn default() -> Self {
        Biome {
            vegetation: true,
            forest_wavelength: 1700.0,
            forest_lo: 0.30,
            forest_hi: 0.52,
            treeline: [520.0, 700.0],
            conifer_wavelength: 2300.0,
            conifer_line: [260.0, 650.0],
            snow_line: [980.0, 1130.0],
            polar: 1800.0,
            tint_a: [0.30, 0.29, 0.27],
            tint_b: [0.42, 0.40, 0.37],
        }
    }
}

impl Biome {
    pub fn barren(a: [f32; 3], b: [f32; 3]) -> Self {
        Biome { vegetation: false, polar: 0.0, snow_line: [1.0e9, 1.1e9], tint_a: a, tint_b: b, ..Default::default() }
    }
}

// ---- compiled form (what the evaluators and the GPU use)

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct GpuLayer {
    /// noise | remap << 8 | op << 16 | (mask index + 1) << 24 | shape class << 28, k, n, octaves
    /// (shape class: 0 broad land, 1 mountains, 2 rugged, 3 carved valleys; see shape.rs)
    pub u: [u32; 4],
    /// amplitude (blend layers: strength of the pull, 1 unless a shape block changes it), lo, hi, power
    pub v: [f32; 4],
    /// bias, mask_bias, mask_scale, target
    pub w: [f32; 4],
    /// blend_lo, blend_hi, seed (bits), slope potential per metre of amplitude (for the slope cap)
    pub x: [f32; 4],
}

/// Everything needed to evaluate one body's surface, shareable with worker threads.
#[derive(Clone, Debug)]
pub struct BodyData {
    pub name: String,
    pub radius: f64,
    pub seed: u32,
    pub base: f32,
    pub sea_level: f32,
    pub has_water: bool,
    pub layers: Vec<GpuLayer>,
    pub biome: Biome,
    pub forest_kn: (i32, u32),
    pub conifer_kn: (i32, u32),
    pub min_height: f32,
    pub max_height: f32,
    /// biome placement by climate (None: the single-biome rules of `biome` alone, as before)
    pub climate: Option<std::sync::Arc<crate::biomes::Climate>>,
    /// dials for the size and density of plants and stones (None: everything as the biomes say)
    pub flora: Option<std::sync::Arc<crate::biomes::Flora>>,
    /// terrain shape knobs (None: the recipe as it is). The whole-body knobs are already in `layers`.
    pub shape: Option<std::sync::Arc<crate::shape::Shape>>,
    /// share of the land under 30 degrees, measured when first asked for
    pub walk30: std::sync::OnceLock<f32>,
    /// the recipe reads the Earth map (earth.rs)
    pub earth: bool,
    /// the map this planet's simulation made (geomap.rs), for a recipe with `geology`
    pub geo: Option<std::sync::Arc<crate::geomap::PlanetMap>>,
    /// the mountains have broken crests (`crest_breakup`) on bodies whose recipe has alpine ranges, this much of them
    /// (the relief and mountain_height knobs; in 256ths), 0 elsewhere
    pub crest: f32,
    /// the volcanoes (`find_volcanoes`)
    pub volcanoes: Vec<Volcano>,
}

impl BodyData {
    /// Place biomes from the library on this body (see biomes.rs). The tree, conifer and snow
    /// lines of `biome` no longer apply: the climate decides.
    pub fn with_biomes(mut self, sel: &crate::biomes::BiomeSel, rules: &crate::biomes::ClimateRules, tilt_deg: f32) -> Result<BodyData, String> {
        self.biome.vegetation = true;
        self.biome.polar = 0.0;
        self.biome.treeline = [1.0e9, 1.1e9];
        self.biome.snow_line = [1.0e9, 1.1e9];
        self.climate = None;
        let c = crate::biomes::Climate::build(&self, sel, rules, tilt_deg)?;
        self.climate = Some(std::sync::Arc::new(c));
        Ok(self)
    }

    /// Hold a showcase climate (`ClimateRules::showcase_km`) to the land round the body's spawn at `lat`, `lon`
    /// (degrees); beyond it the planet's own climate takes over. The same for the home forest of a planet's own
    /// climate (`ClimateRules::home_forest`). Nothing changes on a body without either.
    pub fn with_climate_home(mut self, lat: f64, lon: f64) -> BodyData {
        if let Some(c) = &self.climate
            && (c.showcase > 0.0 || c.rules.home_forest)
        {
            let mut c2 = (**c).clone();
            c2.home = Some(crate::universe::dir_from_latlon(lat, lon).as_vec3());
            if c.showcase > 0.0 {
                c2.far_remap = c2.plan_far_remap(&self);
            } else {
                c2.home_tm = c2.plan_home_tm();
            }
            self.climate = Some(std::sync::Arc::new(c2));
        }
        self
    }

    /// Apply a `flora` block (see biomes.rs). Call after `with_biomes`: per-biome grass heights go into the biome table.
    pub fn with_flora(mut self, rules: &crate::biomes::FloraRules) -> Result<BodyData, String> {
        let f = crate::biomes::Flora::build(rules)?;
        if let Some(c) = &self.climate {
            if f.per.iter().flatten().any(|p| p.grass_height != f.base.grass_height) || std::iter::once(&f.base).chain(f.per.iter().flatten()).any(|p| p.variation != 1.0) {
                let mut c2 = (**c).clone();
                c2.scale_grass(&f);
                self.climate = Some(std::sync::Arc::new(c2));
            }
        }
        self.flora = Some(std::sync::Arc::new(f));
        Ok(self)
    }

    /// The level heights are counted from: the sea, or the base height of a dry body.
    pub fn zero_level(&self) -> f32 {
        if self.has_water { self.sea_level } else { self.base }
    }

    /// The biome blend at a place, on bodies with a climate.
    pub fn biome_at(&self, p: WPos, up: Vec3, h: f32, slope: f32) -> Option<crate::biomes::BiomeSample> {
        let c = self.climate.as_ref()?;
        let alt = (h - self.zero_level()).max(0.0);
        Some(c.sample(c.point(self, p, up, h), alt, slope))
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn compile(name: &str, radius: f64, seed: u32, recipe: &TerrainRecipe, biome: &Biome) -> Result<BodyData, String> {
        Self::compile_shaped(name, radius, seed, recipe, biome, None)
    }

    /// `compile` with a `shape` block (see shape.rs): the whole-body knobs are folded into the
    /// layers here. Call `finish_shape` after `with_biomes` for the per-biome part and the slope cap.
    pub fn compile_shaped(name: &str, radius: f64, seed: u32, recipe: &TerrainRecipe, biome: &Biome, shape: Option<&crate::shape::ShapeRules>) -> Result<BodyData, String> {
        let shape = match shape {
            Some(r) => Some(crate::shape::Shape::build(r, radius)?),
            None => None,
        };
        // relief, ruggedness, mountain_height, valley_depth, valley_width (all 1 without a shape block)
        let [k_rel, k_rug, k_mtn, k_val, k_wid] = shape.as_ref().map(|s| s.fold).unwrap_or([1.0; 5]);
        if recipe.layers.len() > MAX_LAYERS {
            return Err(format!("terrain recipe has {} layers, the maximum is {MAX_LAYERS}", recipe.layers.len()));
        }
        let geo = recipe.geology.as_ref().map(|g| g.check().map(|_| crate::geomap::get(seed, radius, g))).transpose()?;
        if geo.is_none() && let Some(l) = recipe.layers.iter().find(|l| matches!(l.noise, NoiseKind::GeoRiver | NoiseKind::GeoOpen)) {
            return Err(format!("layer '{}': this kind needs a recipe with `geology`", l.name));
        }
        let mut layers = vec![];
        let sea = recipe.sea_level.unwrap_or(-1.0e6);
        // relief scales every height about the zero level (the sea, or the base of a dry body)
        let base = if k_rel != 1.0 && recipe.sea_level.is_some() { sea + k_rel * (recipe.base - sea) } else { recipe.base };
        let (mut lo, mut hi) = (base, base);
        for (i, l) in recipe.layers.iter().enumerate() {
            let mask = if l.mask.is_empty() {
                0
            } else {
                match recipe.layers[..i].iter().position(|m| m.name == l.mask) {
                    Some(m) => m as u32 + 1,
                    None => return Err(format!("layer '{}': mask '{}' is not an earlier layer", l.name, l.mask)),
                }
            };
            let (k, n) = wavelength_to_kn(l.wavelength);
            let octaves = l.octaves.clamp(1, 12);
            // Shape class of the layer: what a `shape` block's knobs take hold of (see shape.rs).
            // Layers 12 km and wider are the broad land; of the rest, valley-shaped cuts are class 3,
            // layers of 150 m and more are mountains and the others are the rugged small stuff.
            let carve = l.op == Op::River || l.remap == Remap::Valley && (l.op == Op::Blend || l.amplitude < 0.0);
            let class: u32 = match l.op {
                Op::Mask => 0,
                Op::Blend | Op::River => 3,
                Op::Add if carve => 3,
                Op::Add if l.wavelength >= 12_000.0 => 0,
                Op::Add if l.amplitude.abs() >= 150.0 => 1,
                Op::Add => 2,
            };
            let gain = k_rel * [1.0, k_mtn, k_rug, k_val][class as usize];
            // a blend layer has no amplitude: its slot carries the strength of the pull (valley_depth)
            let amplitude = match l.op {
                Op::Blend => k_val,
                Op::River => k_val.min(1.0),
                _ => l.amplitude * gain,
            };
            let wid = if carve { k_wid } else { 1.0 };
            let (rlo, rhi) = (l.lo * wid, l.hi * wid);
            // how steep the layer gets per metre of amplitude, roughly: 1 / wavelength, more for sharpened noise
            // (a valley cut is as steep as it is deep over the width of its wall; the weights 1.7 and 2 were
            // measured on the earthlike recipe, so that mountains, hills and river walls reach a slope cap together)
            // (an alpine crest is sharper still)
            let sharp = match l.noise {
                NoiseKind::Ridged | NoiseKind::Craters => 2.0,
                NoiseKind::Alpine => 4.0,
                // (a crag is a wall whatever its wavelength: it is held to a slope cap in the layer loop itself)
                NoiseKind::Crag | NoiseKind::EarthRelief | NoiseKind::EarthCoast | NoiseKind::GeoOpen => 0.0,
                _ => 1.0,
            };
            let steep = l.power.max(1.0) * sharp * k as f32 / (1u64 << n) as f32
                * if carve { 2.0 / (rhi - rlo).abs().max(1.0e-3) } else if class == 2 { 1.7 } else { 1.0 };
            // (a river's widths are metres already: its valley wall is as steep as it is deep over the valley's half width)
            let steep = if l.noise == NoiseKind::GeoRiver { 1.0 / 60.0 } else if l.op == Op::River { 1.5 / rhi.abs().max(1.0) } else { steep };
            let l = &Layer { amplitude, lo: rlo, hi: rhi, target: if l.noise == NoiseKind::Alpine { l.target } else { l.target * k_rel }, blend_lo: l.blend_lo * k_rel, blend_hi: l.blend_hi * k_rel, ..l.clone() };
            // (a river's depth scales with the relief; the relief itself rides in the slot of blend_lo, see river_cut)
            let l = &if l.op == Op::River { Layer { bias: l.bias * k_rel, blend_lo: k_rel.max(0.01), ..l.clone() } } else { l.clone() };
            // (the map's name rides in the map layer's unused slots: whatever is baked from the layers is baked anew for a new map)
            let l = &if let (NoiseKind::Earth, Some(m)) = (l.noise, &geo) { Layer { lo: (m.id & 0xff_ffff) as f32, hi: (m.id >> 24 & 0xff_ffff) as f32, ..l.clone() } } else { l.clone() };
            layers.push(GpuLayer {
                u: [l.noise as u32 | (l.remap as u32) << 8 | (l.op as u32) << 16 | mask << 24 | class << 28, k as u32, n, octaves],
                v: [l.amplitude, l.lo, if l.hi == l.lo { l.lo + 1e-6 } else { l.hi }, l.power],
                w: [l.bias, l.mask_bias, l.mask_scale, l.target],
                x: [l.blend_lo, l.blend_hi, f32::from_bits(seed ^ l.seed.wrapping_mul(0x9e37_79b9).wrapping_add(i as u32 * 0x101)), steep],
            });
            // height bounds
            let (vlo, vhi): (f32, f32) = match l.remap {
                Remap::None => match l.noise {
                    NoiseKind::Craters => (-2.0, 0.6),
                    NoiseKind::Erosion => (-1.6, 1.6),
                    // (the main crest of a belt takes it up to 1.93: see the layer loop)
                    NoiseKind::Alpine => (0.0, 1.93),
                    NoiseKind::Crag | NoiseKind::EarthRelief | NoiseKind::GeoOpen => (0.0, 1.0),
                    // (the deepest sea and the highest ground of the map, with room)
                    NoiseKind::Earth => (-11000.0, 9000.0),
                    NoiseKind::EarthCoast => (0.0, 0.0),
                    _ => (-1.0, 1.0),
                },
                _ => (0.0, 1.0),
            };
            let (vlo, vhi) = if l.power != 1.0 { (0.0f32, vhi.max(0.0).powf(l.power)) } else { (vlo, vhi) };
            // (the layer loop clamps the mask of an alpine or crag layer to 1)
            let mmax = if mask > 0 && !matches!(l.noise, NoiseKind::Alpine | NoiseKind::Crag) { l.mask_bias.abs().max((l.mask_bias + l.mask_scale).abs()) } else { 1.0 };
            match l.op {
                Op::Add => {
                    let a = l.amplitude * (vlo + l.bias) * mmax;
                    let b = l.amplitude * (vhi + l.bias) * mmax;
                    lo += a.min(b).min(0.0);
                    hi += a.max(b).max(0.0);
                }
                Op::Blend => {
                    lo = lo.min(sea + l.target);
                    hi = hi.max(sea + l.target);
                }
                Op::River => lo = lo.min(sea - l.bias.abs() - 1.0),
                Op::Mask => {}
            }
        }
        // the broken crests (crest_breakup) cut up to 2.5 times their depth into the mountains and add teeth of 0.8 of it
        // (scaled as the mountains are by the relief and mountain_height knobs, in 256ths: the shaders get it in the body's flags)
        let crest = if recipe.layers.iter().any(|l| l.noise == NoiseKind::Alpine) { ((k_rel * k_mtn * 256.0).round() / 256.0).clamp(0.0, 255.0) } else { 0.0 };
        lo -= (2.5 * CREST_DEPTH + if recipe.geology.is_some() { 700.0 } else { 0.0 }) * crest;
        hi += (0.8 * CREST_DEPTH + 0.95 * CREST_HORN) * crest;
        // per-biome overrides can make the land higher than the folded values, terraces shift it a little
        if let Some(s) = shape.as_ref().filter(|s| s.max_gain() > 1.0 || s.cliff > 1.0) {
            let (zl, g) = (if recipe.sea_level.is_some() { sea } else { base }, s.max_gain());
            lo = zl + (lo - zl).min(0.0) * g - 40.0;
            // (above 2 the flatness noise lifts or drops whole blocks, and buttes stand on the plains: see field_apply, field_extra)
            hi = zl + (hi - zl).max(0.0) * g + 40.0 + (s.cliff - 2.0).clamp(0.0, 1.0) * 310.0;
        }
        let mut body = BodyData {
            name: name.to_string(),
            radius,
            seed,
            base,
            sea_level: sea,
            has_water: recipe.sea_level.is_some(),
            layers,
            biome: biome.clone(),
            forest_kn: wavelength_to_kn(biome.forest_wavelength),
            conifer_kn: wavelength_to_kn(biome.conifer_wavelength),
            min_height: lo - 5.0,
            max_height: hi + 5.0,
            climate: None,
            flora: None,
            shape: shape.map(std::sync::Arc::new),
            walk30: std::sync::OnceLock::new(),
            earth: geo.is_none() && recipe.layers.iter().any(|l| l.noise.is_earth()),
            geo,
            crest,
            volcanoes: vec![],
        };
        body.volcanoes = body.find_volcanoes();
        for v in &body.volcanoes {
            body.max_height = body.max_height.max(v.base + v.h * 1.08 + 20.0);
        }
        Ok(body)
    }

    /// Height (metres above the datum radius) at `p`, a point on the datum
    /// sphere, with `up` = normalised p. Twin of `terrain_height_base` in planet.wgsl.
    pub fn height_base(&self, p: WPos, up: Vec3) -> f32 {
        let s = self.height_layers(p, up, u32::MAX);
        match &self.shape {
            Some(sh) if sh.field => {
                let q = sh.field_q(sh.field_cf(self, p, up, s.land()));
                sh.field_extra(self.seed, self.zero_level(), p, &q, s.hr - s.h, sh.field_apply(self.zero_level(), &s, &q))
            }
            _ => s.h,
        }
    }

    /// The broad shape of the land: every layer with its two largest octaves only. Cheap, and
    /// enough to tell a mountain range from a plain (the climate uses it for the rain shadow).
    /// Twin of terrain_height_base with g_octcap = 2 in planet.wgsl. (Without the shape field:
    /// the field asks the climate, and the climate asks this.)
    pub fn height_macro(&self, p: WPos, up: Vec3) -> f32 {
        self.height_layers(p, up, 2).h
    }

    /// The recipe's layers at `p`: the height, and for a `shape` field the parts of it that came
    /// from the mountain, rugged and valley layers. Twin of terrain_layers in planet.wgsl.
    pub fn height_layers(&self, p: WPos, up: Vec3, cap: u32) -> crate::shape::Sums {
        self.height_layers_river(p, up, cap).0
    }

    /// `height_layers`, and what the recipe's river layer (if it has one) found here.
    pub fn height_layers_river(&self, p: WPos, up: Vec3, cap: u32) -> (crate::shape::Sums, River) {
        self.height_layers_reg(p, up, cap, None)
    }

    /// `height_layers_river`; `regs` receives the value each layer left for later layers to use as a mask
    /// (a mask layer's value, a river's cut share, an added layer's noise).
    pub fn height_layers_reg(&self, p: WPos, up: Vec3, cap: u32, regs: Option<&mut [f32; MAX_LAYERS]>) -> (crate::shape::Sums, River) {
        let (mut s, mut river, alp) = self.height_layers_raw(p, up, cap, regs);
        // (the cirque lakes: see tarn_site. Nothing to look for off the alpine ranges and the high ground)
        if cap >= 3 && self.tarns_on() && alp > 0.25 && s.h > self.sea_level + 200.0 * self.crest {
            if let Some((t, d)) = tarn_site(p, self.seed, self.radius as f32) {
                if let Some(level) = self.tarn_level(&t) {
                    let (g, w, wt) = tarn_shape(d / t.r0, t.r0, level);
                    if w > 0.0 {
                        tarn_blend(&mut s, g, w);
                    }
                    if wt > 0.0 {
                        river.wl += (level - river.wl) * wt;
                        river.rise = river.rise.max(level - self.sea_level);
                    }
                }
            }
        }
        // (the volcanoes: see volcano_shape)
        // (no river's water stands on a cone: a crater cut below the level of a river the land had there held it as a lake)
        for v in &self.volcanoes {
            if let Some((t, w)) = volcano_shape(p, v, self.seed, s.h) {
                tarn_blend(&mut s, t, w);
                river.wl = river.wl.min(river.wl + (t - 30.0 - river.wl) * w);
            }
        }
        (s, river)
    }

    /// The volcano whose reach (1.25 radii) holds `p`, and how far out on it (in foot radii).
    pub fn volcano_at(&self, p: WPos) -> Option<(&Volcano, f32)> {
        self.volcanoes.iter().map(|v| (v, p.delta(v.c).length() / v.r)).filter(|(_, x)| *x < 1.25).min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// What the volcanoes add to the climate's lava noise at `p` (see `volcano_lava1`).
    pub fn volcano_lava(&self, p: WPos) -> f32 {
        self.volcanoes.iter().fold(0.0f32, |a, v| a.max(volcano_lava1(p, v, self.seed)))
    }

    /// Find this body's volcanoes: `VOLC_TRIES` places scattered over the sphere by the seed, taken in order. Up to three
    /// on the alpine belts (where the range is strong; three in four of them stratovolcanoes) and up to two on islands
    /// in the open ocean (the sea bed under them and 30 km round deeper than 500 m), each 4 foot radii clear of the
    /// others. One in four is active, and at least one. None on a body drawn from the Earth map.
    pub fn find_volcanoes(&self) -> Vec<Volcano> {
        let mut out: Vec<Volcano> = vec![];
        if self.earth {
            return out;
        }
        let (mut belt, mut isle) = (0, 0);
        let sc = (self.radius as f32 / 320000.0).clamp(0.3, 1.0);
        for i in 0..VOLC_TRIES {
            if belt >= 3 && (isle >= 2 || !self.has_water) {
                break;
            }
            let h = hash3(i as i32, 0, 0, self.seed ^ VOLC_SEED);
            let g = hash3(i as i32, 1, 0, self.seed ^ VOLC_SEED);
            let z = (h & 0xffff) as f64 / 65535.0 * 2.0 - 1.0;
            let phi = (h >> 16) as f64 / 65535.0 * std::f64::consts::TAU;
            let rr = (1.0 - z * z).max(0.0).sqrt();
            let dir = DVec3::new(rr * phi.cos(), z, rr * phi.sin());
            let up = dir.as_vec3();
            let c = WPos::from_d(dir * self.radius);
            let (s, _, alp) = self.height_layers_raw(c, up, 4, None);
            let u1 = (g & 0x3ff) as f32 / 1023.0;
            let u2 = ((g >> 10) & 0x3ff) as f32 / 1023.0;
            let on_belt = belt < 3 && alp >= 0.5 && s.h > self.sea_level + 400.0;
            let on_sea = !on_belt && isle < 2 && self.has_water && s.h < self.sea_level - 500.0;
            if !on_belt && !on_sea {
                continue;
            }
            let kind = if on_belt { u32::from((g >> 20) & 3 == 0) } else { u32::from((g >> 20) & 3 < 2) };
            let r = sc * if kind == 0 { 8000.0 + 3000.0 * u1 } else { 15000.0 + 7000.0 * u1 };
            // (on a simulated planet a cone stands clear of the rivers that make their own way to the sea)
            if self.geo.as_ref().is_some_and(|m| m.around(up, 0.5 * r).0 > 9.0) {
                continue;
            }
            if out.iter().any(|o| (o.c.to_d() - c.to_d()).length() < 4.0 * (o.r.max(r)) as f64) {
                continue;
            }
            // the land round the foot (12 places at 1.1 radii, at the same detail); for an island the sea bed 30 km round
            let (t1, t2) = tangent_basis(up);
            let ring = |dist: f64| -> Vec<f32> {
                (0..12)
                    .map(|k| {
                        let a = k as f64 * std::f64::consts::TAU / 12.0;
                        let q = (dir + (t1.as_dvec3() * a.cos() + t2.as_dvec3() * a.sin()) * (dist / self.radius)).normalize();
                        self.height_layers_raw(WPos::from_d(q * self.radius), q.as_vec3(), 4, None).0.h
                    })
                    .collect()
            };
            let near = ring(1.1 * r as f64);
            let base = near.iter().sum::<f32>() / 12.0;
            let ht = if on_sea {
                if ring(30000.0).iter().chain(near.iter()).any(|&hh| hh > self.sea_level - 500.0) {
                    continue;
                }
                self.sea_level + 900.0 + 900.0 * u2 - base
            } else if kind == 0 {
                sc * (2600.0 + 1000.0 * u2)
            } else {
                sc * (1400.0 + 800.0 * u2)
            };
            let crater = r * if kind == 0 { 0.07 } else { 0.09 };
            out.push(Volcano { c, up, r, base, h: ht, crater, kind, active: (g >> 24) & 3 == 0 });
            if on_belt {
                belt += 1;
            } else {
                isle += 1;
            }
        }
        if !out.is_empty() && !out.iter().any(|v| v.active) {
            out[0].active = true;
        }
        out
    }

    /// Cirque lakes on this body (see `tarn_site`): those with broken crests, not under a slope cap.
    pub fn tarns_on(&self) -> bool {
        self.crest > 0.0 && !self.shape.as_ref().is_some_and(|sh| sh.field && sh.tcap < crate::shape::TCAP_OFF)
    }

    /// The water level of the tarn at a candidate place, None if none lies there (see `tarn_site`).
    pub fn tarn_level(&self, t: &TarnSite) -> Option<f32> {
        // (none on a volcano: the cone is laid over the land after the lakes, and a lake's water would stand above
        // or under the new ground, drawn as a wall of water)
        if self.volcano_at(t.c).is_some() {
            return None;
        }
        let (s, _, alp) = self.height_layers_raw(t.c, t.up, TARN_CAP, None);
        let k = self.crest;
        if !(alp >= 0.6 && s.mtn >= 700.0 * k && s.h >= self.sea_level + 1200.0 * k && s.hr - s.h <= 0.5) {
            return None;
        }
        // (only in a hollow or on a bench, never perched on a spur or a summit: the ground 3 radii round it, at the
        // same detail, is no lower than the middle on average and nowhere far below it)
        let (t1, t2) = tangent_basis(t.up);
        let (mut sum, mut low) = (0.0f32, f32::MAX);
        for d in [t1, -t1, t2, -t2] {
            let q = t.c.add(d * (3.0 * t.r0));
            let (r, _, _) = self.height_layers_raw(q, q.to_d().normalize().as_vec3(), TARN_CAP, None);
            sum += r.h;
            low = low.min(r.h);
        }
        if !(0.25 * sum >= s.h - 0.5 * t.r0 && low >= s.h - 2.5 * t.r0) {
            return None;
        }
        let level = s.h - 0.3 * t.r0;
        // (and only where the full detail agrees: finer layers can cut the land far lower at the middle, a valley or a
        // river's cut the coarse octaves do not have. There height_layers_reg's own gate fails at full detail while the
        // coarse levels still carry the water, drawn as a column of water standing hundreds of metres over the ground)
        let (f, _, falp) = self.height_layers_raw(t.c, t.up, u32::MAX, None);
        (falp > 0.25 && f.h > self.sea_level + 200.0 * k && f.h >= level - TARN_PERCH).then_some(level)
    }

    /// `height_layers_reg` without the cirque lakes, and the share of the place the alpine range has (0 off them).
    pub(crate) fn height_layers_raw(&self, p: WPos, up: Vec3, cap: u32, regs: Option<&mut [f32; MAX_LAYERS]>) -> (crate::shape::Sums, River, f32) {
        let mut alp = 0.0f32;
        let mut river = River { wl: self.sea_level, d: f32::MAX, rise: 0.0, hpre: f32::MIN, w: f32::MAX, wmax: f32::MIN, mf: f32::MIN, fall: 0.0, delta: 0.0, land: f32::MAX };
        let mut h = self.base;
        let mut s = crate::shape::Sums { hr: self.base, ..Default::default() };
        let mut reg = [0.0f32; MAX_LAYERS];
        let mut rugged = None;
        // the largest share any river has cut here so far
        let mut rcut = 0.0f32;
        // how far up the main crest of its belt an alpine layer stands here (0 away from the axis, or under a slope cap)
        let mut crest = 0.0f32;
        // and how far inside the belt (its spurs stand higher there)
        let mut spur = 0.0f32;
        // the Earth map here, read once (layers of the earth kinds)
        let geo = self.geo.as_ref().map(|m| m.at(p, up, cap >= 3));
        let mut em: Option<[f32; 4]> = geo.as_ref().map(|g| g.e);
        // the slope of the hill layers, per metre (erosion3g): the gullies run down it; a body has them if it has rivers
        // (gks: the river layer's relief, 0 without one)
        let mut gs = Vec3::ZERO;
        let mut gks = 0.0f32;
        for (i, l) in self.layers.iter().enumerate() {
            let noise = l.u[0] & 0xff;
            let remap = (l.u[0] >> 8) & 0xff;
            let op = (l.u[0] >> 16) & 0xff;
            let mask = (l.u[0] >> 24) & 0xf;
            let class = l.u[0] >> 28;
            let mut mf = 1.0;
            if mask > 0 {
                mf = l.w[1] + l.w[2] * reg[mask as usize - 1];
            }
            if noise == 9 {
                // a simulated planet's rivers and lakes (see geomap::cut)
                gks = l.x[0];
                let Some(g) = geo.as_ref().filter(|_| cap >= 3) else { continue };
                let (t, tgt, wl) = crate::geomap::cut(g, h, self.sea_level, l.x[0], l.v[0]);
                if t > 0.0 || tgt != h {
                    h = tgt;
                    rcut = t;
                    let keep = 1.0 - t;
                    s.mtn *= keep;
                    s.rug *= keep;
                    s.carve *= keep;
                    s.tc = s.tc * keep + t * tgt;
                    s.pbw += l.x[3];
                    s.pbt += l.x[3] * tgt;
                    river = River { wl, d: if g.lake > 0.02 { 0.0 } else { g.d }, rise: wl - self.sea_level, fall: smoothstep(0.06, 0.15, g.fall) * t, ..river };
                }
                reg[i] = t;
                continue;
            }
            if op == 3 {
                // (for `river_clear`)
                let x = (s.hr - s.mtn_r - s.rug_r - s.carve_r + l.w[3] - self.sea_level).max(0.0);
                river.hpre = river.hpre.max(h);
                river.w = river.w.min(self.sea_level + x * x / (x + 4.0 * l.x[0]));
                // (the steps begin where x * x / (x + 4 ks) passes 10 ks: at x = (5 + sqrt(65)) ks)
                river.wmax = river.wmax.max(s.hr - s.mtn_r - s.rug_r - s.carve_r + l.w[3] - 13.07 * l.x[0]);
                river.mf = river.mf.max(mf);
                river.land = river.land.min(s.hr - s.mtn_r - s.rug_r - s.carve_r);
            }
            if mf == 0.0 || noise == 5 && mf <= 0.0 || noise == 4 && mf <= -ALPINE_JOIN {
                continue;
            }
            if op == 3 && gks == 0.0 {
                gks = l.x[0];
            }
            if noise == 4 || noise == 5 {
                // (the broad shape of the land, cap 2, has neither: the climate reads the old mountains)
                if cap < 3 {
                    continue;
                }
                // crags stand on dry land: none on the sea bed, and they come in over the first metres above the shore
                // (blend_lo, blend_hi: metres above the sea); alpine ranges leave the coasts as they are in the same way
                let bl = if l.x[1] > l.x[0] { smoothstep(self.sea_level + l.x[0], self.sea_level + l.x[1], h) } else { 1.0 };
                // (a belt's range crosses lakes and shallow seas, see below)
                if bl <= 0.0 && (noise == 5 || h <= self.sea_level + l.x[0] - 0.9 * (l.x[1] - l.x[0])) {
                    continue;
                }
                // (one field for both, asked once)
                let r = *rugged.get_or_insert_with(|| geo.as_ref().map_or_else(|| rugged_region(p, self.seed), |g| geo_rugged(g.e[3])));
                let core = crag_region(r);
                if noise == 5 {
                    mf = mf.min(1.0) * bl * core;
                    // a slope cap (max_slope, or cliffiness under 1) holds the crags down: a wall is about 4 m wide
                    if let Some(sh) = self.shape.as_ref().filter(|sh| sh.field && sh.tcap < crate::shape::TCAP_OFF) {
                        mf = mf.min(sh.tcap * 4.0 / l.v[0].abs().max(0.001));
                    }
                } else {
                    // along the axis of a belt the range needs less of the mask, so the massifs of one belt join
                    // into a range; it is highest there; and a river valley stays open through it (a water gap)
                    // (and there it rises from lower ground too, so it crosses the lowlands between them: 80 m above
                    // the sea instead of 320, unless a slope cap is on)
                    let capped = self.shape.as_ref().is_some_and(|sh| sh.field && sh.tcap < crate::shape::TCAP_OFF);
                    let core = belt_core(r);
                    crest = if capped { 0.0 } else { belt_crest(r) };
                    spur = if crest > 0.0 { core } else { 0.0 };
                    // (in the middle of a belt the range comes in 270 m lower: whole from 50 m above the sea, and it
                    // fades over the 250 m below it, so it crosses the lowlands and the lakes and inlets in them; not
                    // the open sea, where the broad land lies 60 m or more under water: that is most of the sea bed,
                    // and the range's nine octaves would be worked out for all of it)
                    let bq = if l.x[1] > l.x[0] && !capped { smoothstep(self.sea_level + l.x[0], self.sea_level + l.x[1], h + 0.9 * (l.x[1] - l.x[0]) * core * smoothstep(self.sea_level - 0.2 * (l.x[1] - l.x[0]), self.sea_level, s.hr - s.mtn_r - s.rug_r - s.carve_r)) } else { bl };
                    // (under a slope cap the range keeps to its mask, where no river runs: the cap's estimate knows neither)
                    // (rivers rise in the ranges: towards the axis a river's cut no longer holds the range down, see belt_source)
                    let (jn, rc) = if capped { (0.0, 0.0) } else { (ALPINE_JOIN, rcut * belt_source(r)) };
                    mf = (mf + jn * core).clamp(0.0, 1.0) * bq * alpine_region(r) * (0.62 + 0.38 * core) * (1.0 - rc);
                    alp = mf;
                }
                if mf <= 0.0 {
                    continue;
                }
            }
            let (k, n, oct, seed) = (l.u[1] as i32, l.u[2], l.u[3].min(cap), l.x[2].to_bits());
            if op == 3 {
                // a river: a blend whose share and target come from the distance to the river's line
                // (the broad shape of the land, cap 2, carries no rivers)
                let land = s.hr - s.mtn_r - s.rug_r - s.carve_r;
                if cap < 3 {
                    continue;
                }
                let rv = river_reach(l, self.sea_level, land, h, mf);
                // (a delta at the river's mouth reaches out into the sea and up to 4 km from the line (a sea's fan, see delta_reach); 160 m more than the fan
                // itself, so its sides fade out (delta_cut) before the line stops being worked out, which cut it straight)
                let (dp, dw, du) = crate::delta::delta_reach(l, self.sea_level, land, h, mf, p, seed, 1.1);
                let rv = if dp > 0.0 { rv.max(0.44 * dw + 160.0) } else { rv };
                let (main, side, sd0, sel) = river_line(p, up, k, n, oct, seed, rv);
                let xr = (land + l.w[3] - self.sea_level).max(0.0);
                let dt = river_trib(p, up, k, n, seed, rv, side, sd0, sel, l.v[1], river_upland(xr * xr / (xr + 4.0 * l.x[0]), l.x[0]));
                let h0 = h;
                let mut found: Option<(f32, f32, f32, f32)> = None;
                let mut tm = 0.0;
                if let Some((d, var)) = main {
                    let (t, tgt, _, rise, fall) = river_cut(l, self.sea_level, land, h0, d, var, mf, 0.0);
                    found = Some((d, rise, fall, t));
                    tm = t;
                    if t > 0.0 {
                        h = mix(h, tgt, t);
                        rcut = rcut.max(t);
                        let keep = 1.0 - t;
                        s.mtn *= keep;
                        s.rug *= keep;
                        s.carve *= keep;
                        s.tc = s.tc * keep + t * tgt;
                        s.pbw += l.x[3];
                        s.pbt += l.x[3] * tgt;
                    }
                }
                // (a tributary only ever cuts down, so it opens into the river and does not fill it)
                if dt < f32::MAX {
                    let (t, tgt, _, rise, fall) = river_cut(l, self.sea_level, land, h0, dt, 0.0, mf, 0.0);
                    let te = t * smoothstep(0.0, 0.5, h - tgt);
                    let (d0, f0, t0) = found.map_or((f32::MAX, 0.0, 0.0), |f| (f.0, f.2, f.3));
                    found = Some((d0.min(dt), rise, f0.max(fall), t0.max(t)));
                    if te > 0.0 {
                        h = mix(h, tgt, te);
                        rcut = rcut.max(te);
                        let keep = 1.0 - te;
                        s.mtn *= keep;
                        s.rug *= keep;
                        s.carve *= keep;
                        s.tc = s.tc * keep + te * tgt;
                        if tm <= 0.0 {
                            s.pbw += l.x[3];
                            s.pbt += l.x[3] * tgt;
                        }
                    }
                    tm = tm.max(te);
                }
                // the delta, over the river's own cut (see delta.rs)
                if dp > 0.0 {
                    let (t, tgt, _, _) = crate::delta::delta_cut(l, self.sea_level, h, side, sd0, dp, dw, du, p, seed, 0.0);
                    if t > 0.0 {
                        h = mix(h, tgt, t);
                        rcut = rcut.max(t);
                        let keep = 1.0 - t;
                        s.mtn *= keep;
                        s.rug *= keep;
                        s.carve *= keep;
                        s.tc = s.tc * keep + t * tgt;
                        if tm <= 0.0 {
                            s.pbw += l.x[3];
                            s.pbt += l.x[3] * tgt;
                        }
                        tm = tm.max(t);
                    }
                    river.delta = river.delta.max(t);
                }
                let Some((d, rise, fall, t)) = found else {
                    reg[i] = tm;
                    continue;
                };
                if d < river.d {
                    river = River { wl: self.sea_level + rise * t, d, rise: if mf > 0.0 { rise } else { 0.0 }, fall, ..river };
                }
                reg[i] = tm;
                continue;
            }
            if noise == 8 {
                // the Earth's coasts (see earth::coast): the band is the layer's `lo`
                let e = *em.get_or_insert_with(|| crate::earth::sample(up));
                let d = crate::earth::coast(e[0], h, self.sea_level, l.v[1]) * mf;
                h += d;
                s.hr += d;
                continue;
            }
            let mut eg = Vec3::ZERO;
            let mut v = match noise {
                1 => {
                    let (v, g) = erosion3g(p, k, n, oct, seed, up);
                    eg = g;
                    v
                }
                2 => ridged3(p, k, n, oct, seed),
                3 => craters3(p, k, n, oct, seed),
                // (the main crest: across the belt the ridges are 40% higher, on its axis 110% and the ground between
                // them a fifth of the layer's height, falling away ever more gently to both sides: the divide is one
                // line of peaks and cols above the tree line, and the spurs that branch off it stand high too)
                4 => {
                    let v = alpine3(p, k, n, oct, seed);
                    (v * (1.0 + 0.4 * spur + 0.7 * crest) + 0.22 * crest).min(1.93)
                }
                5 => crag3(p, k, n, seed),
                6 => em.get_or_insert_with(|| crate::earth::sample(up))[0],
                7 => em.get_or_insert_with(|| crate::earth::sample(up))[3],
                10 => geo.as_ref().map_or(1.0, |g| g.open * crate::geomap::low(g.e[0])),
                _ => fbm3(p, k, n, oct, seed),
            };
            // (the remap's slope, for the gullies' slope: plain and unit remaps only)
            let mut dr = match remap {
                0 => 1.0,
                2 => ((v * 0.5 + 0.5 > 0.0) as i32 as f32) * 0.5,
                _ => 0.0,
            };
            v = match remap {
                1 => smoothstep(l.v[1], l.v[2], v),
                2 => (v * 0.5 + 0.5).max(0.0),
                3 => 1.0 - smoothstep(l.v[1], l.v[2], v.abs()),
                _ => v,
            };
            if l.v[3] != 1.0 {
                dr *= (l.v[3] * v.max(0.001).powf(l.v[3] - 1.0)).min(8.0);
                v = v.max(0.0).powf(l.v[3]);
            }
            match op {
                1 => reg[i] = v * mf,
                2 => {
                    reg[i] = v;
                    let mut t = v * mf * l.v[0];
                    if l.x[1] > l.x[0] {
                        t *= smoothstep(self.sea_level + l.x[0], self.sea_level + l.x[1], h);
                    } else if l.x[1] < l.x[0] {
                        // (a band upside down: the blend takes hold below it, as in filling the basins up)
                        t *= 1.0 - smoothstep(self.sea_level + l.x[1], self.sea_level + l.x[0], h);
                    }
                    let t = t.clamp(0.0, 1.0);
                    let reach = t / v.max(0.000001) * l.x[3];
                    let tgt = self.sea_level + l.w[3];
                    h = mix(h, self.sea_level + l.w[3], t);
                    // the cut takes the same share off everything that was there before it
                    let keep = 1.0 - t;
                    s.mtn *= keep;
                    s.rug *= keep;
                    s.carve *= keep;
                    s.tc = s.tc * keep + t * tgt;
                    s.pbw += reach;
                    s.pbt += reach * tgt;
                }
                _ => {
                    reg[i] = v;
                    let mut d = l.v[0] * (v + l.w[0]) * mf;
                    gs += eg * (l.v[0] * mf * dr);
                    if noise == 4 {
                        // an alpine range stands in place of a share (`target`) of the mountains before it, not on top of them
                        // (its valleys go down to the land the mountains stand on, not below it)
                        d = ((l.v[0] * (v + l.w[0])).max((l.w[3] - 1.0) * s.mtn.max(0.0)) - l.w[3] * s.mtn.max(0.0)) * mf;
                        // (and never under the sea: land stays land)
                        if l.x[1] > l.x[0] {
                            d = d.max((self.sea_level + 0.6 * l.x[0] - h).min(0.0));
                        }
                    }
                    h += d;
                    s.hr += d;
                    if class == 1 {
                        s.mtn += d;
                        s.mtn_r += d;
                        s.pm += (l.v[0] * mf).abs() * l.x[3];
                    } else if class == 2 {
                        s.rug += d;
                        s.rug_r += d;
                        s.pr += (l.v[0] * mf).abs() * l.x[3];
                    } else if class == 3 {
                        s.carve += d;
                        s.carve_r += d;
                        s.pc += (l.v[0] * mf).abs() * l.x[3];
                    }
                }
            }
        }
        // the gullies (gully.rs), after the rivers and under their share: they end on a river valley's floor; not on an
        // alpine range, nor under the sea. They scale with the relief (gks, see river_cut) as every height does, count
        // as rugged ground for the shape field (so the broad land and the biomes do not see them), and like the broken
        // crests there are none under a slope cap, which could not hold them.
        if gks > 0.0 && cap >= 3 && !self.shape.as_ref().is_some_and(|sh| sh.field && sh.tcap < crate::shape::TCAP_OFF) {
            // (without the 16 m order: the terrain leaves it out near the camera, where the walker is and the grass
            // grows, see gully_at in terrain.wgsl; farther off the ground is drawn up to half a metre from this)
            let gd: f32 = crate::gully::gully(p, up, gs / gks, self.seed ^ crate::gully::GULLY_SEED)[..3].iter().sum();
            let d = gks * gd * (1.0 - rcut) * (1.0 - alp.clamp(0.0, 1.0)) * smoothstep(self.sea_level, self.sea_level + 60.0 * gks, h);
            h += d;
            s.hr += d;
            s.rug += d;
            s.rug_r += d;
        }
        // (the broken crests: see crest_breakup)
        if cap >= 3 && self.crest > 0.0 && h > self.sea_level + 100.0 * self.crest && !self.shape.as_ref().is_some_and(|sh| sh.field && sh.tcap < crate::shape::TCAP_OFF) {
            let (m, above) = (s.mtn / self.crest, (h - self.sea_level) / self.crest);
            // (on a simulated planet: see range_shape; none where a river or a lake has cut the ground)
            let share = geo.as_ref().map_or(0.0, |g| range_share(g.e[3], above, g.open * (1.0 - rcut)));
            let mut d = 0.0;
            if share < 1.0 && m > 120.0 {
                d = (1.0 - share) * crest_breakup(p, self.seed, m, above);
            }
            if share > 0.0 {
                d += share * range_shape(p, up, self.seed, m, above, geo.as_ref().unwrap().g);
            }
            d *= self.crest;
            h += d;
            s.hr += d;
            s.mtn += d;
            s.mtn_r += d;
        }
        s.h = h;
        if let Some(r) = regs {
            *r = reg;
        }
        (s, river, alp)
    }

    pub fn height(&self, p: WPos, up: Vec3, stamps: &Stamps) -> f32 {
        apply_stamps(p, self.height_base(p, up), stamps)
    }

    /// The height, and the river and water level there. Compare a height with `River::wl`, not with
    /// `sea_level`, to tell what is under water: rivers run above the sea.
    /// No river layer changes anything on a terrain node: its shaders may skip those layers (bit 14 of the
    /// node's info), which is most of what rivers cost where there are none. `dirs` = the node's nine
    /// points (corners, edge middles, centre), `rivers` = what `height_river` found at them, `arc` = the
    /// node's width in metres. Errs on the side of "not clear": the river's line must be further from
    /// every point than its reach there (`river_reach` at the node's highest ground, three times over as
    /// in `river_line`, and the bends), the node's own width and half as much again.
    /// No alpine range and no crag anywhere on a terrain node: its shaders skip those layers (bit 13 of the node's
    /// info). `dirs` = the node's nine points, `arc` = its width in metres. `rugged_region` changes by less than
    /// 2.4e-4 a metre and no place of the node is further than 0.36 widths from one of the points.
    pub fn mountain_clear(&self, dirs: &[DVec3], arc: f32) -> bool {
        if let Some(m) = &self.geo {
            return geo_rugged(m.around(dirs[0].as_vec3(), arc * 0.75).2) < -0.24;
        }
        !self.layers.iter().any(|l| l.u[0] & 0xff >= 4) || dirs.iter().all(|d| rugged_region(WPos::from_d(*d * self.radius), self.seed) + arc * 1.0e-4 < -0.24)
    }

    pub fn river_clear(&self, dirs: &[DVec3], rivers: &[River], arc: f32) -> bool {
        let (main, trib) = self.river_flags(dirs, rivers, arc);
        main && trib
    }

    /// `river_clear` in its two parts: (no river layer's own line in reach, no tributary the shaders would draw
    /// in reach). A node with only the second skips the tributaries (bit 3 of the node's info).
    pub fn river_flags(&self, dirs: &[DVec3], rivers: &[River], arc: f32) -> (bool, bool) {
        // (terrain nodes are drawn from 3 to 6 times their width away, see terrain.rs: a node of 512 m or more is at
        // least 1.5 km off, beyond where the shaders draw tributaries)
        if let Some(m) = &self.geo {
            let (w, lake, _) = m.around(dirs[0].as_vec3(), arc * 0.75);
            return (w == 0.0 && !lake, true);
        }
        const TRIB_NODE_ARC: f32 = 300.0;
        let top = rivers.iter().fold(f32::MIN, |a, r| a.max(r.hpre));
        // all of it under the sea (deeper than a delta's silt plume reaches: 18 ks, see delta.rs), or where the
        // layers' masks shut rivers out (the mountains), with room for what lies between the points
        let ksx = self.layers.iter().fold(0.0f32, |a, l| a.max(l.x[0]));
        if top + 5.0 + 0.3 * arc < self.sea_level - 18.0 * ksx || rivers.iter().fold(f32::MIN, |a, r| a.max(r.mf)) < -0.5 - arc / 512.0 {
            return (true, true);
        }
        let (mut main, mut trib) = (true, true);
        let hpre = top + 25.0 + 0.12 * arc;
        let w = rivers.iter().fold(f32::MAX, |a, r| a.min(r.w)) - 2.0;
        let bot = rivers.iter().fold(f32::MAX, |a, r| a.min(r.land));
        let delta = !self.delta_clear(dirs, rivers, arc);
        for l in self.layers.iter().filter(|l| (l.u[0] >> 16) & 0xff == 3) {
            let rv = l.v[1] * 4.25 + 3.0 + l.v[2] * (0.4 + (hpre - w).max(0.0) / (60.0 * l.x[0])).clamp(1.0, 4.0);
            // (a delta's silt plume reaches 2.8 times the fan's widest from the line, at most 4.2 km, see delta_cut: where the broad land is low
            // enough for one, 5.63 ks above the sea, see delta_reach)
            let rv = if delta && bot - 5.0 - 0.3 * arc < self.sea_level + 5.7 * l.x[0] { rv.max(1300.0) } else { rv };
            // (a lake's fan reaches 0.44 times its widest (855 m at most) and 160 m from the line, see delta_reach)
            let rv = if delta { rv.max(540.0) } else { rv };
            let need = (3.0 * rv + 505.0 + arc) * (1.0 + arc / 2048.0);
            for dir in dirs {
                let up = dir.as_vec3();
                let p = WPos::from_d(*dir * self.radius);
                let nz = fbm3g(p, l.u[1] as i32, l.u[2], l.u[3], l.x[2].to_bits());
                let g = Vec3::new(nz.y, nz.z, nz.w);
                let gm0 = (g - up * g.dot(up)).length().max(RIVER_GMIN);
                if main && nz.x.abs() <= gm0 * need {
                    main = false;
                }
                // (and the tributaries, within 900 m of the river's line without its bends and in the hills: see river_trib.
                // The shaders draw them only within 1.5 km of the camera (trib_near), where the terrain's nodes are 256 m
                // across or less: a bigger node is further off, so only small nodes look for them. Looking on big nodes too
                // left most of the land near rivers running the whole river layer for nothing.)
                let wtop = rivers.iter().fold(f32::MIN, |a, r| a.max(r.w));
                if trib && arc < TRIB_NODE_ARC && nz.x.abs() <= gm0 * (900.0 + 1.5 * arc) && wtop - self.sea_level + 10.0 + 0.3 * arc > 8.0 * l.x[0] {
                    let nt = fbm3g(p, l.u[1] as i32, l.u[2] - 1, 1, l.x[2].to_bits() ^ 0x3b1d);
                    let gt = Vec3::new(nt.y, nt.z, nt.w);
                    if nt.x.abs() <= (gt - up * gt.dot(up)).length().max(RIVER_GMIN) * (rv / 1.8 + 1.5 * arc) * (1.0 + arc / 2048.0) {
                        trib = false;
                    }
                }
            }
        }
        (main, trib)
    }

    /// No river delta (`delta::delta_reach`) anywhere on a terrain node, nor its plume (bit 16 of the node's info):
    /// the broad land at the node's points (`River::land`) is above a delta's apex or below its plume, with room for
    /// what lies between them, or the coast's 32 km field says no delta there (it changes by well under 1e-4 a metre),
    /// or no river's line runs near enough.
    pub fn delta_clear(&self, dirs: &[DVec3], rivers: &[River], arc: f32) -> bool {
        if self.geo.is_some() {
            return true;
        }
        for l in self.layers.iter().filter(|l| (l.u[0] >> 16) & 0xff == 3) {
            let ks = l.x[0];
            for (dir, r) in dirs.iter().zip(rivers) {
                // (the broad land is smooth: the river layers' lines and the hills' parts are not in it)
                let room = 5.0 + 0.05 * arc;
                let sea_ok = r.land <= self.sea_level + 5.7 * ks + room && r.land >= self.sea_level - 18.0 * ks - room;
                // (or a lake's fan: the broad land above a sea fan's apex but the ground as the river layer met it
                // near the water, between 5.4 ks over it (a big lake's, see delta_reach) and 11 ks under it, where the faint plume ends; the ground
                // varies more between the points than the broad land)
                let lroom = 5.0 + 0.15 * arc;
                let lake_ok = r.land > self.sea_level + 5.6 * ks - room && r.hpre <= self.sea_level + 5.5 * ks + lroom && r.hpre >= self.sea_level - 11.5 * ks - lroom;
                if !sea_ok && !lake_ok {
                    continue;
                }
                let p = WPos::from_d(*dir * self.radius);
                let fr = vnoise3(p, 1, 15, l.x[2].to_bits() ^ 0xde17).x;
                if fr <= -0.06 - arc * 1.0e-4 {
                    continue;
                }
                // (and near a river's line, as `river_flags` judges it: a fan reaches 1.3 times its widest and the
                // bends from it, the plume 2.15 times; most coasts in a delta's field have no river mouth near)
                let wm = (500.0 + 1000.0 * smoothstep(0.1, 0.5, fr + arc * 1.0e-4)) * if sea_ok { 1.0 } else { 0.57 };
                let up = dir.as_vec3();
                let nz = fbm3g(p, l.u[1] as i32, l.u[2], l.u[3], l.x[2].to_bits());
                let g = Vec3::new(nz.y, nz.z, nz.w);
                let gm0 = (g - up * g.dot(up)).length().max(RIVER_GMIN);
                // (only the plume reaches out that far, and only off the shore: u past 0.2, see delta_cut)
                let reach = if r.land - room > self.sea_level + 5.0 * ks - 0.2 * 12.6 * ks { 1.3 } else { 2.2 };
                if nz.x.abs() <= gm0 * ((reach * wm + 505.0 + arc) * (1.0 + arc / 2048.0)) {
                    return false;
                }
            }
        }
        true
    }

    /// No waterfall step (`river_steps`) anywhere on a terrain node: the land stays below where every river
    /// layer's steps begin (`River::wmax`), with room for the land between the points (bit 7 of
    /// the node's info; the lean pipelines leave the steps out). `rivers` = what `height_river` found at the
    /// node's nine points, `arc` = its width in metres.
    pub fn steps_clear(&self, rivers: &[River], arc: f32) -> bool {
        rivers.iter().fold(f32::MIN, |a, r| a.max(r.wmax)) + 10.0 + 0.3 * arc < self.sea_level
    }

    pub fn height_river(&self, p: WPos, up: Vec3, stamps: &Stamps) -> (f32, River) {
        let (s, mut river) = self.height_layers_river(p, up, u32::MAX);
        let h = match &self.shape {
            Some(sh) if sh.field => {
                let q = sh.field_q(sh.field_cf(self, p, up, s.land()));
                // (the field's relief scales the land about the zero level, and the river with it)
                river.wl = self.zero_level() + q.rel * (river.wl - self.zero_level());
                sh.field_extra(self.seed, self.zero_level(), p, &q, s.hr - s.h, sh.field_apply(self.zero_level(), &s, &q))
            }
            _ => s.h,
        };
        // (a delta's fan as the ground takes it: layers after the rivers can raise the ground far above it.
        // Twin of delta_ground in planet.wgsl)
        river.delta *= 1.0 - smoothstep(5.0, 12.0, h - self.sea_level);
        (apply_stamps(p, h, stamps), river)
    }

    /// `height_river` for a direction from the body centre: (height, water level).
    pub fn height_water_dir(&self, dir: DVec3, stamps: &Stamps) -> (f32, f32) {
        let (h, r) = self.height_river(WPos::from_d(dir * self.radius), dir.as_vec3(), stamps);
        (h, r.wl)
    }

    /// The water level at a direction from the body centre (the sea, or the river that runs there).
    pub fn water_level_dir(&self, dir: DVec3) -> f32 {
        self.height_layers_river(WPos::from_d(dir * self.radius), dir.as_vec3(), u32::MAX).1.wl
    }

    /// Height above the datum for a direction from the body centre.
    pub fn height_dir(&self, dir: DVec3, stamps: &Stamps) -> f32 {
        self.height(WPos::from_d(dir * self.radius), dir.as_vec3(), stamps)
    }

    /// Surface normal (body frame) at `dir`, by central differences over `eps` metres.
    pub fn normal_dir(&self, dir: DVec3, stamps: &Stamps, eps: f32) -> Vec3 {
        let up = dir.as_vec3();
        let (t1, t2) = tangent_basis(up);
        let p = WPos::from_d(dir * self.radius);
        let hx0 = self.height(p.add(-t1 * eps), up, stamps);
        let hx1 = self.height(p.add(t1 * eps), up, stamps);
        let hz0 = self.height(p.add(-t2 * eps), up, stamps);
        let hz1 = self.height(p.add(t2 * eps), up, stamps);
        (up * (2.0 * eps) + t1 * (hx0 - hx1) + t2 * (hz0 - hz1)).normalize()
    }

    /// Height used for climate lines (tree line, snow line): colder towards the poles.
    pub fn climate_height(&self, h: f32, up: Vec3) -> f32 {
        h + self.biome.polar * smoothstep(0.6, 0.97, up.y.abs())
    }

    /// Forest density in [0,1] from position, height and slope (1 - normal.up).
    pub fn forest_density(&self, p: WPos, up: Vec3, h: f32, slope: f32) -> f32 {
        self.forest_density_bs(p, up, h, slope, self.biome_at(p, up, h, slope).as_ref())
    }

    /// The same with the biome blend of the place already known (None on bodies without biomes).
    pub fn forest_density_bs(&self, p: WPos, up: Vec3, h: f32, slope: f32, bs: Option<&crate::biomes::BiomeSample>) -> f32 {
        self.forest_density_wl(p, up, h, slope, bs, self.sea_level)
    }

    /// The same where the water level of the place is known (`River::wl`: no trees in a river that runs above the sea).
    pub fn forest_density_wl(&self, p: WPos, up: Vec3, h: f32, slope: f32, bs: Option<&crate::biomes::BiomeSample>, wl: f32) -> f32 {
        if !self.biome.vegetation {
            return 0.0;
        }
        let b = &self.biome;
        let cl = fbm3(p, 3, 9, 3, self.seed ^ 0x79);
        // (the clearings' field also frays the edge of the woods: WOOD_FRAY in planet.wgsl)
        let n = fbm3(p, self.forest_kn.0, self.forest_kn.1, 4, self.seed ^ 0x77) * 0.5 + 0.5 - cl * 0.26;
        let mut glades = 1.0;
        let mut d = match bs {
            // the biome moves the thresholds: 0.5 is the woods-and-clearings default, 1 closed forest, 0 none
            Some(bs) => {
                // (closed forest has no glades: they fill in as the biome's tree cover goes from 0.7 to 0.95)
                glades = 1.0 - smoothstep(0.7, 0.95, bs.forest);
                smoothstep(b.forest_lo + (0.5 - bs.forest) * 0.8, b.forest_hi + (0.5 - bs.forest) * 0.8, n) * smoothstep(0.0, 0.12, bs.forest)
            }
            None => smoothstep(b.forest_lo, b.forest_hi, n),
        };
        d *= 1.0 - smoothstep(b.treeline[0], b.treeline[1], self.climate_height(h, up));
        d *= smoothstep(wl + 1.5, wl + 5.0, h);
        d *= 1.0 - smoothstep(0.45, 0.75, slope);
        d *= 1.0 - smoothstep(0.60, 0.72, cl * 0.5 + 0.5) * glades;
        d
    }

    /// 0 = broadleaf, 1 = conifer mix factor.
    pub fn conifer_factor(&self, p: WPos, up: Vec3, h: f32) -> f32 {
        self.conifer_factor_bs(p, up, h, self.biome_at(p, up, h, 0.0).as_ref())
    }

    pub fn conifer_factor_bs(&self, p: WPos, up: Vec3, h: f32, bs: Option<&crate::biomes::BiomeSample>) -> f32 {
        let b = &self.biome;
        let n = fbm3(p, self.conifer_kn.0, self.conifer_kn.1, 3, self.seed ^ 0x88);
        if let Some(bs) = bs {
            return (bs.conifer + n * 0.3).clamp(0.0, 1.0);
        }
        (smoothstep(b.conifer_line[0], b.conifer_line[1], self.climate_height(h, up)) + n * 0.6).clamp(0.0, 1.0)
    }

    /// The bedrock of a region: weights of (granite, limestone, sandstone, basalt), summing to 1.
    /// `p` is the point on the datum sphere. Twin of rock_kind in terrain.wgsl.
    pub fn rock_kind(&self, p: WPos) -> [f32; 4] {
        let s = self.seed;
        let u = vnoise3(p, 1, 15, s ^ 0x51).x + 0.35 * vnoise3(p, 1, 13, s ^ 0x52).x;
        let v = vnoise3(p, 1, 15, s ^ 0x53).x + 0.35 * vnoise3(p, 1, 13, s ^ 0x54).x;
        let ss = |x: f32| { let t = ((x + 0.05) / 0.10).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
        let (gx, gy) = (ss(u), ss(v));
        [(1.0 - gx) * (1.0 - gy), gx * (1.0 - gy), (1.0 - gx) * gy, gx * gy]
    }

    /// Canyon country, 0..1, at `p` on the datum sphere: its rock is red sandstone. As g_mesa in planet.wgsl.
    pub fn mesa_at(&self, p: WPos, up: Vec3) -> f32 {
        match &self.shape {
            Some(sh) if sh.field => (sh.field_q(sh.field_cf(self, p, up, self.height_layers(p, up, 2).land())).cliff - 2.0).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }

    /// The rock that lies at the surface: the region's, the basalt of a lava field on top of it, or the bedded sandstone
    /// of canyon country. (Lava in a sandstone region was red, and grey blocks lay under red walls.) `up`: the direction
    /// from the body's centre. As in terrain.wgsl.
    pub fn rock_at(&self, p: WPos, up: Vec3) -> [f32; 4] {
        let w = self.rock_kind(p);
        let k = self.climate.as_ref().map_or(0.0, |c| smoothstep(0.30, 0.38, c.point(self, p, up, self.zero_level()).lava));
        let m = self.mesa_at(p, up);
        let a = (1.0 - k) * (1.0 - m);
        [w[0] * a, w[1] * a, w[2] * a + m, (w[3] + (1.0 - w[3]) * k) * (1.0 - m)]
    }

    pub fn rock_name(&self, p: WPos, up: Vec3) -> &'static str {
        let w = self.rock_at(p, up);
        let mut k = 0;
        for i in 1..4 { if w[i] > w[k] { k = i; } }
        ["granite", "limestone", "sandstone", "basalt"][k]
    }

    pub fn biome_name(&self, p: WPos, up: Vec3, h: f32, slope: f32) -> &'static str {
        let ch = self.climate_height(h, up);
        if self.has_water && h < self.sea_level {
            "water"
        } else if let Some(c) = self.climate.as_ref() {
            // (on low ground a river delta may lie here: its fan changes the biome)
            let delta = if h < self.sea_level + 12.0 { self.height_layers_river(p, up, u32::MAX).1.delta * (1.0 - smoothstep(5.0, 12.0, h - self.sea_level)) } else { 0.0 };
            c.name(crate::biomes::ClimatePoint { delta, ..c.point(self, p, up, h) }, (h - self.zero_level()).max(0.0), slope)
        } else if !self.biome.vegetation {
            if slope > 0.4 { "rock" } else { "barren" }
        } else if ch > self.biome.snow_line[0] {
            "alpine"
        } else if self.forest_density(p, up, h, slope) > 0.4 {
            if self.conifer_factor(p, up, h) > 0.5 { "conifer forest" } else { "broadleaf forest" }
        } else {
            "meadow"
        }
    }
}

/// Two unit tangents for a unit `up` (same construction as planet.wgsl).
pub fn tangent_basis(up: Vec3) -> (Vec3, Vec3) {
    let a = if up.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let t1 = a.cross(up).normalize();
    (t1, up.cross(t1))
}

// ------------------------------------------------------------------ stamps

pub use crate::stamp_grid::Stamps;

/// A terrain edit resolved onto a body: a circle or road segment on the surface.
/// kind 0 = flatten to `height`, 1 = raise/lower by `height`, 2 = clear vegetation only, 3 to 3.5 = a road bed
/// (3 = crowned; 3.25 + its cross slope where it is banked, the right-hand side low when positive),
/// 4 = a disc of sloping plane, 5 = a rectangular pad from `center` to the far end of `road`, `radius` to each side,
/// level across and even along (no plants on it), 6 = the same with its grass and flowers left (trees too),
/// `CROP` and up = a field: a rectangle laid out like a pad that leaves the ground as it is and bears a crop.
#[derive(Clone, Copy, Debug)]
pub struct Stamp {
    /// Body-fixed chord and rise to the other end of a graded road.
    pub road: Option<[f32; 4]>,
    pub center: WPos,
    pub radius: f32,
    pub height: f32,
    pub kind: f32,
    pub falloff: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct GpuStamp {
    pub ci: [i32; 4], // xyz centre (integer metres), w body index
    pub cf: [f32; 4], // xyz centre fraction, w radius
    pub p: [f32; 4],  // height, kind, falloff, 1-based road index or 0
}

impl Stamp {
    fn is_glade(&self) -> bool {
        (self.kind - GLADE).abs() < 0.1
    }

    /// Distance, interpolated height and longitudinal weight. Limit the end
    /// blend so banks of wide roads cannot dam streams under bridges.
    fn sample(&self, p: WPos) -> (f32, f32, f32) {
        let delta = p.delta(self.center);
        if let Some([x, y, z, rise]) = self.road {
            let axis = Vec3::new(x, y, z);
            let len2 = axis.length_squared().max(1e-6);
            let u = delta.dot(axis) / len2;
            if self.kind > 4.5 {
                let t = u.clamp(0.0, 1.0);
                let over = (u - t).abs() * len2.sqrt();
                let side = ((delta - axis * u).length() - self.radius).max(0.0);
                return (self.radius + (side * side + over * over).sqrt(), self.height + t * rise, 1.0);
            }
            if self.kind > 3.5 {
                return (delta.length(), self.height + u * rise, 1.0); // a disc of sloping plane
            }
            let t = u.clamp(0.0, 1.0);
            let over = (u-t).abs() * len2.sqrt();
            let off = delta - axis * t;
            let mut height = self.height + t * rise;
            if self.kind > 3.0 {
                // a banked bed: level along the road, sloping across it (the crown below is taken back)
                let up = Vec3::new(self.center.i.x as f32, self.center.i.y as f32, self.center.i.z as f32).normalize_or(Vec3::Y);
                let across = off.dot(axis.cross(up).normalize_or(Vec3::X)).clamp(-self.radius, self.radius);
                height += 0.02 * off.length() - (self.kind - 3.25) * across;
            }
            (off.length(), height, 1.0 - smoothstep(2.0, 6.0, over))
        } else {
            (delta.length(), self.height, 1.0)
        }
    }
}

/// The terrain edits on top of a height. Only the edits that can reach `p` are visited (`Stamps::near`, a hash
/// grid); the rest would change nothing, so this is exactly the loop over all of them, in the order they were made.
pub fn apply_stamps(p: WPos, mut h: f32, stamps: &Stamps) -> f32 {
    // One continuous bed per run of road edits. The nearest centreline
    // controls elevation, the widest bank controls the blend. Applying
    // overlapping capsules in sequence would make a step at each sample.
    let mut best = f32::INFINITY;
    let (mut bed, mut weight) = (0.0, 0.0f32);
    for st in stamps.near(p) {
        let (d, height, end) = st.sample(p);
        let t = end * (1.0 - smoothstep(st.radius, st.radius + st.falloff.max(0.01), d));
        if t <= 0.0 || st.kind > 6.5 {
            continue;
        }
        if st.road.is_some() && st.kind < 3.5 {
            let score = d / st.radius;
            if score < best {
                best = score;
                bed = height - 0.02 * d;
            }
            weight = weight.max(t);
            continue;
        }
        if (st.kind < 1.5 || st.kind > 3.5) && weight > 0.0 {
            h = mix(h, bed, weight);
            best = f32::INFINITY;
            weight = 0.0;
        }
        if st.kind < 0.5 || st.kind > 3.5 {
            h = mix(h, height, t);
        } else if st.kind < 1.5 {
            h += st.height * t;
        }
    }
    if weight > 0.0 { mix(h, bed, weight) } else { h }
}

/// The kind of a "glade" edit: the trees are gone, the wild meadow stays, and the woods come back over a ragged edge.
pub const GLADE: f32 = 2.75;

/// The kind of the first crop's edit: a field is `CROP` + its crop (0 ripe grain, 1 young grain, 2 vegetables,
/// 3 ploughed, 4 pasture, 5 rice, 6 vines, 7 stubble). grass.wgsl grows the plants (crop_ground in planet.wgsl).
pub const CROP: f32 = 7.0;

/// How far a place is from the middle of the glade it lies in or beside: 0 there, 1 at the foot of the first trees,
/// up to 1.6 (None: no glade near). The edge wanders in and out by a third of the glade's radius. (The edit's `falloff`
/// is at least 0.65 of its radius, engine.rs, so that `Stamps::near` finds it as far out as it is felt.)
pub fn glade(p: WPos, stamps: &Stamps) -> Option<f32> {
    let mut t = f32::MAX;
    for s in stamps.near(p).filter(|s| s.is_glade()) {
        let d = s.sample(p).0 / s.radius.max(1.0);
        if d < 1.6 {
            t = t.min(d - 0.42 * fbm3(p, 3, 7, 3, 0x6a1d));
        }
    }
    (t < 1.6).then_some(t.max(0.0))
}

/// True inside flatten/clear edits (no vegetation there).
pub fn cleared(p: WPos, stamps: &Stamps) -> bool {
    stamps.near(p).any(|s| !s.is_glade() && (s.kind < 3.5 && (s.kind >= 1.5 || s.kind < 0.5) || (s.kind > 4.5 && s.kind < 5.5) || s.kind > 6.5) && s.sample(p).0 < s.radius + if s.kind > 4.5 { 0.01 } else if s.kind >= 1.5 { 0.0 } else { s.falloff * 0.5 })
}

// ------------------------------------------------------------------ presets

fn layer(name: &str, noise: NoiseKind, wavelength: f32, octaves: u32, seed: u32, amplitude: f32) -> Layer {
    Layer { name: name.into(), noise, wavelength, octaves, seed, amplitude, ..Default::default() }
}

pub const PRESETS: &[&str] = &["earthlike", "showcase", "simulated", "earth", "moon", "desert", "archipelago", "ice"];
/// The showcase planet: how much later its continents come in than earthlike's (noise units), and its lake districts
/// (the lakes layer's smoothstep lo, hi, wavelength, seed). The band is narrow: a basin is filled all the way or
/// not at all, as a half-filled one is a sheet of water a few metres deep, which from orbit was a shallow lake
/// ringed with turquoise in the middle of the land.
pub const SHOWCASE_SEA_SHIFT: f32 = 0.20;
pub const SHOWCASE_SEA_DEPTH: f32 = 1100.0;
const SHOWCASE_LAKES: (f32, f32, f32, u32) = (-0.445, -0.435, 40000.0, 0x8c);

/// Built-in recipes. `radius` scales the continent-sized features.
pub fn preset(name: &str, radius: f64) -> Option<(TerrainRecipe, Biome)> {
    let r = radius as f32;
    match name {
        // The original 80 km forest playtest terrain, wrapped around a globe
        // with oceans, highland belts and cold poles added.
        "earthlike" | "forest" => Some((
            TerrainRecipe {
                geology: None,
                base: 95.0,
                sea_level: Some(40.0),
                layers: vec![
                    Layer { remap: Remap::Smoothstep, lo: -0.16, hi: 0.06, bias: -1.0, ..layer("continents", NoiseKind::Fbm, r * 0.65, 5, 1, 520.0) },
                    layer("continental", NoiseKind::Fbm, 21000.0, 3, 0x11, 120.0),
                    Layer { remap: Remap::Smoothstep, lo: -0.25, hi: 0.35, op: Op::Mask, ..layer("highlands", NoiseKind::Fbm, r * 0.3, 3, 2, 0.0) },
                    Layer { remap: Remap::Smoothstep, lo: -0.15, hi: 0.45, op: Op::Mask, mask: "highlands".into(), mask_bias: 0.3, mask_scale: 0.7, ..layer("mountain_mask", NoiseKind::Fbm, 9000.0, 3, 0x22, 0.0) },
                    Layer { remap: Remap::Unit, power: 1.7, mask: "mountain_mask".into(), ..layer("mountains", NoiseKind::Erosion, 2600.0, 9, 0x33, 1250.0) },
                    Layer { mask: "mountain_mask".into(), mask_bias: 1.0, mask_scale: 1.0, ..layer("hills", NoiseKind::Erosion, 420.0, 5, 0x44, 40.0) },
                    layer("mid", NoiseKind::Erosion, 1500.0, 4, 0x4a, 75.0),
                    layer("detail", NoiseKind::Fbm, 38.0, 3, 0x55, 1.2),
                    // (the mask ends the rivers where the mountains begin: full below 0.25, none above 0.45)
                    Layer { op: Op::River, lo: 11.0, hi: 110.0, target: -32.0, bias: 2.6, mask: "mountain_mask".into(), mask_bias: 2.25, mask_scale: -5.0, ..layer("rivers", NoiseKind::Fbm, 7000.0, 2, 0x66, 0.0) },
                    // Mountain types by region. (These layers come after the rivers so that everything before
                    // them keeps its place in the list, and with it its seed: the land outside is unchanged.)
                    // Alpine ranges: in regions of their own (alpine_region), and only well inside the mountains (the mask is
                    // 0 at mountain_mask 0.45, where the rivers end, and full from 0.7): ridged ranges take the place of most of the
                    // old domes there. Elsewhere the mountains stay the old rounded ones.
                    Layer { bias: -0.22, target: 0.7, blend_lo: 20.0, blend_hi: 320.0, mask: "mountain_mask".into(), mask_bias: -1.8, mask_scale: 4.0, ..layer("alpine", NoiseKind::Alpine, 5000.0, 9, 0x78, 1700.0) },
                    // Crags: outcrops, tors and cliff bands in regions of their own (see crag3), not in a river's valley.
                    Layer { blend_lo: 3.0, blend_hi: 15.0, mask: "rivers".into(), mask_bias: 1.0, mask_scale: -8.0, ..layer("crags", NoiseKind::Crag, 256.0, 4, 0x7b, 46.0) },
                ],
            },
            Biome::default(),
        )),
        // The real Earth (earth.rs): continents, mountain ranges and the sea floor from the Earth map, about 10 km a
        // pixel; the engine's own mountains, hills, rivers and crags draw the detail where the map says the land is
        // rugged, and the coasts stay where the map has them. Meant for an Earth-sized body (6371 km), where the
        // heights are true; on a smaller one the map shrinks with it and the mountains stand as tall as ever.
        "earth" => Some((
            TerrainRecipe {
                geology: None,
                base: 40.0,
                sea_level: Some(40.0),
                layers: vec![
                    Layer { amplitude: 1.0, ..layer("map", NoiseKind::Earth, 40000.0, 1, 0, 1.0) },
                    Layer { op: Op::Mask, ..layer("relief", NoiseKind::EarthRelief, 40000.0, 1, 0, 0.0) },
                    Layer { remap: Remap::Unit, power: 1.7, mask: "relief".into(), ..layer("mountains", NoiseKind::Erosion, 2600.0, 9, 0x33, 1100.0) },
                    Layer { mask: "relief".into(), mask_bias: 1.0, mask_scale: 1.5, ..layer("hills", NoiseKind::Erosion, 420.0, 5, 0x44, 35.0) },
                    layer("mid", NoiseKind::Erosion, 1500.0, 4, 0x4a, 45.0),
                    layer("detail", NoiseKind::Fbm, 38.0, 3, 0x55, 1.2),
                    // (land the map calls land stays land 25 m above the map's shore, sea stays sea 25 m below it)
                    Layer { lo: 25.0, amplitude: 0.0, ..layer("coast", NoiseKind::EarthCoast, 40000.0, 1, 0, 0.0) },
                    // (rivers end where the mountains begin, as on earthlike)
                    Layer { op: Op::River, lo: 11.0, hi: 110.0, target: -32.0, bias: 2.6, mask: "relief".into(), mask_bias: 2.25, mask_scale: -5.0, ..layer("rivers", NoiseKind::Fbm, 7000.0, 2, 0x66, 0.0) },
                    // (alpine ranges only where the map has mountains: along the axis of a belt the range needs 2.6 less of
                    // its mask (ALPINE_JOIN), so the mask starts well below zero or ranges would rise on the plains:
                    // full along a belt from relief 0.41, elsewhere from 0.79, none under 0.27)
                    Layer { bias: -0.22, target: 0.7, blend_lo: 20.0, blend_hi: 320.0, mask: "relief".into(), mask_bias: -4.5, mask_scale: 7.0, ..layer("alpine", NoiseKind::Alpine, 5000.0, 9, 0x78, 1700.0) },
                    Layer { blend_lo: 3.0, blend_hi: 15.0, mask: "rivers".into(), mask_bias: 1.0, mask_scale: -8.0, ..layer("crags", NoiseKind::Crag, 256.0, 4, 0x7b, 46.0) },
                ],
            },
            Biome::default(),
        )),
        // A planet simulated from its seed (geology.rs): plates, uplift, winds and rain, rivers that cut their valleys and run
        // to the sea, lakes in the hollows. The map gives the land down to half a kilometre; the layers here add what is
        // smaller, most of it where the map is rugged and none of it across a river's way.
        "simulated" => Some((
            TerrainRecipe {
                geology: Some(crate::geology::GeoRules::default()),
                base: 40.0,
                sea_level: Some(40.0),
                layers: vec![
                    Layer { amplitude: 1.0, ..layer("map", NoiseKind::Earth, 40000.0, 1, 0, 1.0) },
                    Layer { op: Op::Mask, ..layer("relief", NoiseKind::EarthRelief, 40000.0, 1, 0, 0.0) },
                    Layer { op: Op::Mask, ..layer("open", NoiseKind::GeoOpen, 40000.0, 1, 0, 0.0) },
                    Layer { op: Op::Mask, mask: "open".into(), ..layer("rough", NoiseKind::EarthRelief, 40000.0, 1, 0, 0.0) },
                    Layer { remap: Remap::Unit, power: 1.7, bias: -0.22, mask: "rough".into(), ..layer("mountains", NoiseKind::Erosion, 1300.0, 8, 0x33, 560.0) },
                    Layer { mask: "open".into(), mask_bias: 0.25, mask_scale: 0.75, ..layer("hills", NoiseKind::Erosion, 420.0, 5, 0x44, 26.0) },
                    Layer { mask: "open".into(), ..layer("mid", NoiseKind::Erosion, 1500.0, 4, 0x4a, 40.0) },
                    layer("detail", NoiseKind::Fbm, 38.0, 3, 0x55, 1.2),
                    Layer { bias: -0.22, target: 0.7, blend_lo: 20.0, blend_hi: 320.0, mask: "rough".into(), mask_bias: -3.4, mask_scale: 5.6, ..layer("alpine", NoiseKind::Alpine, 1800.0, 8, 0x78, 620.0) },
                    // (the shore stays where the map has it, but for what the small hills do to it)
                    Layer { lo: 5.0, amplitude: 0.0, ..layer("coast", NoiseKind::EarthCoast, 40000.0, 1, 0, 0.0) },
                    Layer { op: Op::River, ..layer("rivers", NoiseKind::GeoRiver, 1000.0, 1, 0x66, 0.0) },
                    Layer { blend_lo: 3.0, blend_hi: 15.0, mask: "open".into(), mask_bias: -0.4, mask_scale: 1.4, ..layer("crags", NoiseKind::Crag, 256.0, 4, 0x7b, 46.0) },
                ],
            },
            Biome::default(),
        )),
        // A noise planet for the showcase climate (scenes/flora_test.json): earthlike with more sea and few lakes. The continents
        // come in later (the sea covers about 70% of it, as on Earth), and the basins of the land that lie under the
        // sea's level fill up to a plain a little above it, except in a few lake districts (`lakes`, a blend that pulls
        // the ground below 20 m above the sea up to 12 m above it). Round the showcase's spawn the land is
        // everywhere well inside a continent and in a lake district, so nothing there changes.
        "showcase" => {
            let (mut t, b) = preset("earthlike", radius)?;
            t.layers[0].lo += SHOWCASE_SEA_SHIFT;
            t.layers[0].hi += SHOWCASE_SEA_SHIFT;
            // (and the sea is deeper: the mountains and hills of the sea bed stay under water, and the coasts are firmer;
            // where a continent is whole, the land is as before)
            t.layers[0].amplitude = SHOWCASE_SEA_DEPTH;
            t.layers.push(Layer {
                op: Op::Blend, remap: Remap::Smoothstep, lo: SHOWCASE_LAKES.0, hi: SHOWCASE_LAKES.1, target: 12.0, blend_lo: 20.0, blend_hi: -6.0,
                mask: "continents".into(), mask_bias: 0.0, mask_scale: 1.0,
                ..layer("lakes", NoiseKind::Fbm, SHOWCASE_LAKES.2, 3, SHOWCASE_LAKES.3, 1.0)
            });
            Some((t, b))
        }
        "moon" => Some((
            TerrainRecipe {
                geology: None,
                base: 0.0,
                sea_level: None,
                layers: vec![
                    layer("maria", NoiseKind::Fbm, r * 0.5, 4, 1, 900.0),
                    layer("big_craters", NoiseKind::Craters, r * 0.22, 3, 2, 700.0),
                    layer("craters", NoiseKind::Craters, 2600.0, 4, 3, 160.0),
                    layer("rubble", NoiseKind::Fbm, 300.0, 4, 4, 12.0),
                    layer("detail", NoiseKind::Fbm, 24.0, 3, 5, 0.8),
                ],
            },
            Biome::barren([0.23, 0.23, 0.24], [0.36, 0.35, 0.34]),
        )),
        "desert" => Some((
            TerrainRecipe {
                geology: None,
                base: 200.0,
                sea_level: None,
                layers: vec![
                    layer("basins", NoiseKind::Fbm, r * 0.5, 4, 1, 1400.0),
                    Layer { remap: Remap::Smoothstep, lo: 0.0, hi: 0.5, op: Op::Mask, ..layer("mesa_mask", NoiseKind::Fbm, 30000.0, 3, 2, 0.0) },
                    Layer { remap: Remap::Unit, power: 2.2, mask: "mesa_mask".into(), ..layer("mesas", NoiseKind::Erosion, 5000.0, 8, 3, 1800.0) },
                    Layer { mask: "mesa_mask".into(), mask_bias: 1.0, mask_scale: -0.8, ..layer("dunes", NoiseKind::Ridged, 700.0, 3, 4, 28.0) },
                    Layer { remap: Remap::Valley, lo: 0.0, hi: 0.03, op: Op::Add, bias: 0.0, ..layer("canyons", NoiseKind::Fbm, 12000.0, 4, 5, -260.0) },
                    layer("detail", NoiseKind::Fbm, 30.0, 3, 6, 1.0),
                ],
            },
            Biome::barren([0.46, 0.25, 0.13], [0.33, 0.17, 0.10]),
        )),
        "archipelago" => Some((
            TerrainRecipe {
                geology: None,
                base: 20.0,
                sea_level: Some(40.0),
                layers: vec![
                    Layer { remap: Remap::Smoothstep, lo: 0.1, hi: 0.5, op: Op::Mask, ..layer("islands", NoiseKind::Fbm, 16000.0, 4, 1, 0.0) },
                    layer("seabed", NoiseKind::Fbm, 40000.0, 3, 2, 120.0),
                    Layer { remap: Remap::Unit, power: 1.5, mask: "islands".into(), ..layer("peaks", NoiseKind::Erosion, 3000.0, 8, 3, 700.0) },
                    Layer { mask: "islands".into(), ..layer("hills", NoiseKind::Erosion, 420.0, 5, 4, 45.0) },
                    layer("detail", NoiseKind::Fbm, 38.0, 3, 5, 1.2),
                ],
            },
            Biome { treeline: [500.0, 700.0], snow_line: [900.0, 1000.0], ..Default::default() },
        )),
        "ice" => Some((
            TerrainRecipe {
                geology: None,
                base: 60.0,
                sea_level: None,
                layers: vec![
                    layer("plates", NoiseKind::Fbm, r * 0.4, 4, 1, 500.0),
                    layer("ridges", NoiseKind::Ridged, 9000.0, 6, 2, 220.0),
                    Layer { remap: Remap::Valley, lo: 0.0, hi: 0.02, ..layer("cracks", NoiseKind::Fbm, 5000.0, 4, 3, -90.0) },
                    layer("detail", NoiseKind::Fbm, 40.0, 3, 4, 1.5),
                ],
            },
            Biome::barren([0.74, 0.80, 0.86], [0.50, 0.60, 0.72]),
        )),
        _ => None,
    }
}

// ------------------------------------------------------------------ scatter

/// Where things may be placed. All limits are optional.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ScatterRule {
    /// metres above the datum radius
    pub min_height: f32,
    pub max_height: f32,
    pub max_slope_deg: f32,
    pub min_forest: f32,
    pub max_forest: f32,
    /// minimum distance between placed items (metres)
    pub spacing: f32,
    pub allow_water: bool,
    /// optional clumping: keep points where fbm(noise_wavelength) > noise_threshold
    pub noise_wavelength: f32,
    pub noise_threshold: f32,
    pub scale: [f32; 2],
    /// "up" keeps items vertical, "normal" tilts them with the ground
    pub align: String,
    pub random_yaw: bool,
}

impl Default for ScatterRule {
    fn default() -> Self {
        ScatterRule {
            min_height: -1.0e9,
            max_height: 1.0e9,
            max_slope_deg: 90.0,
            min_forest: 0.0,
            max_forest: 1.0,
            spacing: 0.0,
            allow_water: false,
            noise_wavelength: 0.0,
            noise_threshold: 0.0,
            scale: [1.0, 1.0],
            align: "up".into(),
            random_yaw: true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ScatterPoint {
    /// direction from the body centre
    pub dir: DVec3,
    pub height: f32,
    pub normal: Vec3,
    pub yaw_deg: f32,
    pub scale: f32,
}

/// Deterministic random stream for placement.
pub struct Rng(pub u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x2545_f491_4f6c_dd1d)
    }
    pub fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Scatter up to `count` points inside the circle (`center`, `radius` metres
/// along the surface) that satisfy `rule`. Same inputs, same points.
pub fn scatter(body: &BodyData, stamps: &Stamps, center: DVec3, radius: f64, count: usize, rule: &ScatterRule, seed: u64) -> Vec<ScatterPoint> {
    let mut rng = Rng::new(seed);
    let center = center.normalize();
    let (t1, t2) = tangent_basis(center.as_vec3());
    let (t1, t2) = (t1.as_dvec3(), t2.as_dvec3());
    let mut out: Vec<ScatterPoint> = Vec::with_capacity(count);
    let noise_kn = wavelength_to_kn(rule.noise_wavelength.max(1.0));
    let cos_max = rule.max_slope_deg.to_radians().cos();
    for _ in 0..count.saturating_mul(40).max(200) {
        if out.len() >= count {
            break;
        }
        let ang = rng.next() * std::f64::consts::TAU;
        let dist = radius * rng.next().sqrt();
        let (r_yaw, r_scale) = (rng.next(), rng.next());
        let a = dist / body.radius;
        let dir = (center * a.cos() + (t1 * ang.cos() + t2 * ang.sin()) * a.sin()).normalize();
        let up = dir.as_vec3();
        let p = WPos::from_d(dir * body.radius);
        if rule.noise_wavelength > 0.0 && fbm3(p, noise_kn.0, noise_kn.1, 3, seed as u32 ^ 0x5ca7) < rule.noise_threshold {
            continue;
        }
        let h = body.height(p, up, stamps);
        if h < rule.min_height || h > rule.max_height || (!rule.allow_water && body.has_water && h < body.sea_level) {
            continue;
        }
        let n = body.normal_dir(dir, stamps, 1.0);
        if n.dot(up) < cos_max {
            continue;
        }
        if rule.min_forest > 0.0 || rule.max_forest < 1.0 {
            let d = body.forest_density(p, up, h, 1.0 - n.dot(up));
            if d < rule.min_forest || d > rule.max_forest {
                continue;
            }
        }
        if rule.spacing > 0.0 {
            let min_chord = rule.spacing as f64 / body.radius;
            if out.iter().any(|q| (q.dir - dir).length() < min_chord) {
                continue;
            }
        }
        out.push(ScatterPoint {
            dir,
            height: h,
            normal: n,
            yaw_deg: if rule.random_yaw { (r_yaw * 360.0) as f32 } else { 0.0 },
            scale: rule.scale[0] + (rule.scale[1] - rule.scale[0]) * r_scale as f32,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The river code of planet.wgsl uses the same numbers, in the same order, as the code here.
    #[test]
    fn rock_kinds_cover_the_planet() {
        let (t, b) = preset("earthlike", 320_000.0).unwrap();
        let body = BodyData::compile("t", 320_000.0, 1337, &t, &b).unwrap();
        let mut share = [0.0f32; 4];
        let n = 20_000;
        for k in 0..n {
            let d = DVec3::new(hashf3(k, 0, 0, 9) as f64 - 0.5, hashf3(k, 1, 0, 9) as f64 - 0.5, hashf3(k, 2, 0, 9) as f64 - 0.5).normalize();
            let w = body.rock_kind(WPos::from_d(d * body.radius));
            assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-4 && w.iter().all(|x| *x >= 0.0));
            for i in 0..4 { share[i] += w[i] / n as f32; }
        }
        assert!(share.iter().all(|s| *s > 0.12), "every rock should cover a fair part of the land: {share:?}");
        // the shader twin uses the same fields
        let wgsl = include_str!("../shaders/terrain.wgsl");
        for s in ["vnoise3(p, 1, 15u, s ^ 0x51u).x + 0.35 * vnoise3(p, 1, 13u, s ^ 0x52u).x", "vnoise3(p, 1, 15u, s ^ 0x53u).x + 0.35 * vnoise3(p, 1, 13u, s ^ 0x54u).x", "smoothstep(-0.05, 0.05, u)"] {
            assert!(wgsl.contains(s), "terrain.wgsl rock_kind no longer matches BodyData::rock_kind: {s}");
        }
    }

    #[test]
    fn river_shader_twin_matches() {
        let (cpu, wgsl, terrain) = (include_str!("procgen.rs"), include_str!("../shaders/planet.wgsl"), include_str!("../shaders/terrain.wgsl"));
        let numbers = |s: &str, start: &str, end: &str| -> Vec<String> {
            let a = s.find(start).unwrap_or_else(|| panic!("'{start}' not found"));
            let e = a + s[a..].find(end).unwrap();
            let mut out = vec![];
            let mut cur = String::new();
            for ch in s[a..e].chars() {
                if ch.is_ascii_digit() || (ch == '.' && !cur.is_empty()) {
                    cur.push(ch);
                } else {
                    if cur.contains('.') && cur.len() > 2 {
                        out.push(cur.trim_end_matches('0').trim_end_matches('.').to_string());
                    }
                    cur.clear();
                }
            }
            out
        };
        for f in ["fn river_bend(", "fn river_cut(", "fn river_reach(", "fn river_steps("] {
            let (a, b) = (numbers(cpu, &format!("pub {f}"), "\n}\n"), numbers(wgsl, f, "\n}\n"));
            assert!(a.len() > 5 && a == b, "{f} differs between procgen.rs and planet.wgsl:\n{a:?}\n{b:?}");
        }
        // and the deltas (delta.rs)
        let dcpu = include_str!("delta.rs");
        for f in ["fn delta_reach(", "fn delta_cut("] {
            let (a, b) = (numbers(dcpu, &format!("pub {f}"), "\n}\n"), numbers(wgsl, f, "\n}\n"));
            assert!(a.len() > 5 && a == b, "{f} differs between delta.rs and planet.wgsl:\n{a:?}\n{b:?}");
        }
        // and the gullies (gully.rs)
        let (a, b) = (numbers(include_str!("gully.rs"), "pub fn gully(", "\n}\n"), numbers(wgsl, "fn gully(", "\n}\n"));
        assert!(a.len() > 5 && a == b, "gully differs between gully.rs and planet.wgsl:\n{a:?}\n{b:?}");
        // the ribs and the shape of mapped mountains (written in another order there, so as sets; 800 is the shaders' fade)
        let set = |v: Vec<String>| v.into_iter().filter(|n| n != "800" && !n.contains("..")).collect::<std::collections::BTreeSet<_>>();
        let whole = include_str!("procgen.rs");
        for (rs, a, b) in [(include_str!("gully.rs"), "pub fn ribs(", "fn ribs("), (whole, "pub fn range_shape(", "fn range_shape("), (whole, "\nfn bench(", "fn bench("), (whole, "pub fn range_share(", "fn range_share(")] {
            let (a, b) = (set(numbers(rs, a, "\n}\n")), set(numbers(wgsl, b, "\n}\n")));
            assert!(a.len() > 3 && a == b, "mapped mountains differ between the engine and planet.wgsl:\n{a:?}\n{b:?}");
        }
        // the three bend noises and the reach are the same in all three copies of the layer loop
        let squash = |s: &str| s.replace([' ', '\n'], "");
        for s in [cpu, wgsl, terrain] {
            let s = squash(s);
            for (rs, sh) in [("1,9,seed^0x51ed", "1,9u,0u,s^0x51edu"), ("1,8,seed^0x7a3f", "1,8u,0u,s^0x7a3fu"), ("1,7,seed^0x2c95", "1,7u,0u,s^0x2c95u")] {
                assert!(s.contains(rs) || s.contains(sh) || s.contains(&sh.replace(",0u,s^", ",sd^")), "a bend noise is missing: {rs}");
            }
            for stage in ["(3.0*rv+505.0)", "(3.0*rv+205.0)", "(3.0*rv+45.0)", "gm0*300.0*", "gm0*160.0*"] {
                assert!(s.contains(stage), "an early stop of the river line is missing: {stage}");
            }
        }
    }

    /// The default planet has rivers: water in a bed above the sea, banks that stand out of it, a flood
    /// plain and no trees in the channel; the water level changes smoothly but for rare steps beside a lake.
    #[test]
    fn rivers_run_above_the_sea_between_their_banks() {
        let (t, b) = preset("earthlike", 320_000.0).unwrap();
        let body = BodyData::compile("t", 320_000.0, 1337, &t, &b).unwrap();
        let sea = body.sea_level;
        let at = |d: DVec3| body.height_river(WPos::from_d(d * body.radius), d.as_vec3(), crate::procgen::Stamps::none());
        let (mut mid, mut wet, mut upland, mut banks, mut dry_banks) = (0, 0, 0, 0, 0);
        let (mut sides, mut steps) = (0u32, 0u32);
        let mut k = 0u32;
        while mid < 400 && k < 3_000_000 {
            k += 1;
            let d = DVec3::new(hashf3(k as i32, 0, 0, 5) as f64 - 0.5, hashf3(k as i32, 1, 0, 5) as f64 - 0.5, hashf3(k as i32, 2, 0, 5) as f64 - 0.5).normalize();
            let (h, r) = at(d);
            if r.d > 1.5 || r.rise < 2.0 || h < sea {
                continue;
            }
            mid += 1;
            assert!(r.wl >= sea && r.wl <= sea + r.rise + 0.001, "water level {} outside sea {} .. river {}", r.wl, sea, sea + r.rise);
            if h < r.wl {
                wet += 1;
                upland += (r.wl > sea + 5.0) as u32;
                // no wood grows in the water
                assert_eq!(body.forest_density_wl(WPos::from_d(d * body.radius), d.as_vec3(), h, 0.0, None, r.wl), 0.0);
                // the banks: 60 m to either side the ground stands above the water there
                let (t1, t2) = tangent_basis(d.as_vec3());
                for o in [t1, -t1, t2, -t2] {
                    let e = (d + (o * 60.0).as_dvec3() / body.radius).normalize();
                    let (hb, rb) = at(e);
                    if rb.d > 25.0 {
                        banks += 1;
                        dry_banks += (hb > rb.wl) as u32;
                    }
                    // the water surface has no steps: under 2 m of change over 60 m (but for the odd place
                    // where a river runs beside a lake or the sea and spills into it over a short rapid)
                    sides += 1;
                    steps += ((rb.wl - r.wl).abs() >= 2.0 && hb <= rb.wl) as u32;
                }
            }
        }
        println!("{mid} points on river lines: {wet} wet, {upland} more than 5 m above the sea; {dry_banks} of {banks} bank points dry; {steps} of {sides} steps in the water");
        assert!(mid == 400, "the planet should have rivers (found {mid} points)");
        assert!(wet * 2 > mid, "most of a river's line carries water ({wet} of {mid})");
        assert!(upland * 4 > wet, "rivers run above the sea, not only at its level ({upland} of {wet})");
        assert!(dry_banks as f32 > 0.97 * banks as f32, "banks stand out of the water ({dry_banks} of {banks})");
        assert!(steps * 100 < sides, "the water surface steps in too many places ({steps} of {sides})");
        // away from rivers the water level is the sea's
        assert_eq!(body.height_layers_river(WPos::from_d(DVec3::Y * body.radius), Vec3::Y, 2).1.wl, sea);
    }

    /// A terrain node flagged "no river here" (`river_clear`) really has none: nowhere on it does a
    /// river layer find its line in reach. And the flag is worth having: a fair share of nodes get it.
    #[test]
    fn river_clear_nodes_have_no_river() {
        let (t, b) = preset("earthlike", 320_000.0).unwrap();
        let body = BodyData::compile("t", 320_000.0, 1337, &t, &b).unwrap();
        let (mut nodes, mut clear, mut k) = (0, 0, 0i32);
        let mut truly = 0;
        let mut steps = 0;
        // (per size: nodes, clear)
        let mut per = [(0, 0); 6];
        while nodes < 3000 {
            k += 1;
            let d = DVec3::new(hashf3(k, 0, 0, 9) as f64 - 0.5, hashf3(k, 1, 0, 9) as f64 - 0.5, hashf3(k, 2, 0, 9) as f64 - 0.5).normalize();
            if body.height_dir(d, crate::procgen::Stamps::none()) < body.sea_level - 30.0 {
                continue;
            }
            nodes += 1;
            per[(k % 6) as usize].0 += 1;
            let arc = 32.0 * (1u32 << (k % 6)) as f32;
            let (t1, t2) = tangent_basis(d.as_vec3());
            let at = |u: f32, v: f32| (d + ((t1 * u + t2 * v) * arc).as_dvec3() / body.radius).normalize();
            let dirs: Vec<DVec3> = (0..9).map(|i| at((i % 3) as f32 * 0.5 - 0.5, (i / 3) as f32 * 0.5 - 0.5)).collect();
            let found: Vec<River> = dirs.iter().map(|e| body.height_river(WPos::from_d(*e * body.radius), e.as_vec3(), crate::procgen::Stamps::none()).1).collect();
            // (and "no waterfall step here", bit 7: nowhere on the node does a river layer's level reach the steps)
            if body.steps_clear(&found, arc) {
                steps += 1;
                for j in 0..80 {
                    let e = at(hashf3(k, j, 3, 9) * 1.1 - 0.55, hashf3(k, j, 4, 9) * 1.1 - 0.55);
                    let r = body.height_river(WPos::from_d(e * body.radius), e.as_vec3(), crate::procgen::Stamps::none()).1;
                    assert!(r.wmax < body.sea_level, "a waterfall step can reach a node of {arc} m that was flagged clear of them");
                }
            }
            // (and "no delta here", bit 16)
            if body.delta_clear(&dirs, &found, arc) {
                for j in 0..40 {
                    let e = at(hashf3(k, j, 5, 9) * 1.1 - 0.55, hashf3(k, j, 6, 9) * 1.1 - 0.55);
                    let r = body.height_river(WPos::from_d(e * body.radius), e.as_vec3(), crate::procgen::Stamps::none()).1;
                    assert!(r.delta == 0.0, "a delta reaches a node of {arc} m that was flagged clear of them");
                }
            }
            if !body.river_clear(&dirs, &found, arc) {
                truly += (0..80).all(|j| {
                    let e = at(hashf3(k, j, 1, 9) * 1.1 - 0.55, hashf3(k, j, 2, 9) * 1.1 - 0.55);
                    body.height_river(WPos::from_d(e * body.radius), e.as_vec3(), crate::procgen::Stamps::none()).1.d == f32::MAX
                }) as i32;
                continue;
            }
            clear += 1;
            per[(k % 6) as usize].1 += 1;
            for j in 0..80 {
                // (a little past the edges too: border vertices reach into the neighbour)
                let e = at(hashf3(k, j, 1, 9) * 1.1 - 0.55, hashf3(k, j, 2, 9) * 1.1 - 0.55);
                let r = body.height_river(WPos::from_d(e * body.radius), e.as_vec3(), crate::procgen::Stamps::none()).1;
                assert!(r.d == f32::MAX, "a river {} m away on a node of {arc} m that was flagged clear", r.d);
            }
        }
        println!("{clear} of {nodes} land nodes are clear of rivers ({truly} more have none but are not flagged)");
        println!("by size, 32 m to 1 km (nodes, clear): {per:?}");
        println!("{steps} of {nodes} land nodes are clear of waterfall steps");
        assert!(clear * 3 > nodes, "too few nodes are clear of rivers to be worth the flag ({clear} of {nodes})");
    }

    /// A terrain node flagged "no mountain kinds here" (`mountain_clear`) has no alpine range and no crag
    /// anywhere on it, and a fair share of nodes get the flag.
    #[test]
    fn mountain_clear_nodes_have_no_alpine_or_crag() {
        let (t, b) = preset("earthlike", 320_000.0).unwrap();
        let body = BodyData::compile("t", 320_000.0, 1337, &t, &b).unwrap();
        let (mut clear, nodes) = (0, 3000);
        for k in 1..=nodes {
            let d = DVec3::new(hashf3(k, 0, 0, 9) as f64 - 0.5, hashf3(k, 1, 0, 9) as f64 - 0.5, hashf3(k, 2, 0, 9) as f64 - 0.5).normalize();
            let arc = 32.0 * (1u32 << (k % 6)) as f32;
            let (t1, t2) = tangent_basis(d.as_vec3());
            let at = |u: f32, v: f32| (d + ((t1 * u + t2 * v) * arc).as_dvec3() / body.radius).normalize();
            let dirs: Vec<DVec3> = (0..9).map(|i| at((i % 3) as f32 * 0.5 - 0.5, (i / 3) as f32 * 0.5 - 0.5)).collect();
            if !body.mountain_clear(&dirs, arc) {
                continue;
            }
            clear += 1;
            for j in 0..80 {
                // (a little past the edges too: border vertices reach into the neighbour)
                let e = at(hashf3(k, j, 1, 9) * 1.1 - 0.55, hashf3(k, j, 2, 9) * 1.1 - 0.55);
                let r = rugged_region(WPos::from_d(e * body.radius), body.seed);
                assert!(alpine_region(r) == 0.0 && crag_region(r) == 0.0, "ruggedness {r} on a node of {arc} m that was flagged clear");
            }
        }
        println!("{clear} of {nodes} nodes are clear of alpine ranges and crags");
        assert!(clear * 3 > nodes, "too few nodes are clear of mountain kinds to be worth the flag ({clear} of {nodes})");
    }

    #[test]
    fn noise_is_continuous_and_bounded() {
        let base = DVec3::new(123_456.7, -320_000.3, 77.7);
        let mut prev = vnoise3(WPos::from_d(base), 3, 9, 42).x;
        for s in 1..4000 {
            let p = WPos::from_d(base + DVec3::new(s as f64 * 0.37, s as f64 * 0.11, -(s as f64) * 0.23));
            let v = vnoise3(p, 3, 9, 42).x;
            assert!(v.abs() <= 1.0001);
            assert!((v - prev).abs() < 0.02, "jump at step {s}: {prev} -> {v}");
            prev = v;
        }
    }

    #[test]
    fn wpos_add_matches_f64() {
        let a = DVec3::new(-200_000.25, 1.75, 319_999.9);
        let p = WPos::from_d(a).add(Vec3::new(12.5, -3.25, 0.2));
        assert!((p.to_d() - (a + DVec3::new(12.5, -3.25, 0.2))).length() < 1e-4);
    }

    #[test]
    fn recipes_compile_and_are_deterministic() {
        for name in PRESETS {
            let (t, b) = preset(name, 320_000.0).unwrap();
            let body = BodyData::compile(name, 320_000.0, 1337, &t, &b).unwrap();
            let dir = DVec3::new(0.3, 0.5, -0.8).normalize();
            let h1 = body.height_dir(dir, crate::procgen::Stamps::none());
            let h2 = body.height_dir(dir, crate::procgen::Stamps::none());
            assert_eq!(h1, h2);
            assert!(h1 >= body.min_height && h1 <= body.max_height, "{name}: {h1} outside [{}, {}]", body.min_height, body.max_height);
        }
    }

    #[test]
    fn scatter_is_deterministic_and_respects_rules() {
        let (t, b) = preset("earthlike", 320_000.0).unwrap();
        let body = BodyData::compile("t", 320_000.0, 1337, &t, &b).unwrap();
        let rule = ScatterRule { spacing: 5.0, max_slope_deg: 25.0, ..Default::default() };
        let c = DVec3::new(1.0, 0.1, 0.2);
        let a = scatter(&body, crate::procgen::Stamps::none(), c, 800.0, 50, &rule, 7);
        let b2 = scatter(&body, crate::procgen::Stamps::none(), c, 800.0, 50, &rule, 7);
        assert_eq!(a.len(), b2.len());
        for (p, q) in a.iter().zip(b2.iter()) {
            assert_eq!(p.dir, q.dir);
            assert!(p.height >= body.sea_level);
        }
    }
}

#[cfg(test)]
mod river_probe {
    use super::*;
    /// A map of the land and its rivers around the spawn meadow, and places to look at a river from:
    /// `cargo test --release river_probe -- --ignored --nocapture` (STEP=metres per character, CX, CZ = the middle)
    #[test]
    #[ignore]
    fn river_probe_map() {
        use crate::universe::{Cosmos, Universe};
        let mut cosmos = Cosmos::build(Universe::default_system(1337, 320_000.0), 1337, 40.0).unwrap();
        let home = cosmos.home;
        let sp = match cosmos.bodies[home].def.spawn {
            Some(sp) => sp,
            None => cosmos.pick_spawn(home),
        };
        cosmos.bodies[home].def.spawn = Some(sp);
        let site = cosmos.site(home, sp[0], sp[1]);
        let body = cosmos.bodies[home].data.clone();
        let env = |k: &str, d: f64| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(d);
        let (cx, cz, step) = (env("CX", 34726.0), env("CZ", -13853.0), env("STEP", 250.0));
        let at = |x: f64, z: f64| {
            let dir = site.dir(x, z);
            body.height_river(WPos::from_d(dir * body.radius), dir.as_vec3(), crate::procgen::Stamps::none())
        };
        let mut wet = vec![];
        for zi in -40..=40 {
            let mut line = String::new();
            for xi in -70..=70 {
                let (x, z) = (cx + xi as f64 * step, cz + zi as f64 * step);
                let (h, r) = at(x, z);
                let c = if xi == 0 && zi == 0 {
                    '@'
                } else if h < r.wl && r.wl > 40.01 {
                    wet.push((x, z, h, r));
                    'R'
                } else if r.d < step as f32 * 0.5 {
                    if h < 40.0 { 'r' } else { ':' }
                } else if h < 40.0 {
                    '~'
                } else if h < 45.0 {
                    '.'
                } else if h < 70.0 {
                    '-'
                } else if h < 130.0 {
                    '+'
                } else if h < 300.0 {
                    '#'
                } else {
                    'M'
                };
                line.push(c);
            }
            println!("{line}");
        }
        println!("ground at the middle {:.1}", at(cx, cz).0);
        for (x, z, h, r) in wet.iter().take(40) {
            println!("river water at {x:.0},{z:.0}: bed {h:.1}, water {:.1}, {:.0} m from the line", r.wl, r.d);
        }
        // how much of the river lines carries water, and how often the river stands above the land beside it
        let (mut on, mut water, mut bank_low) = (0, 0, 0);
        let mut k = 0u32;
        while on < 4000 && k < 4_000_000 {
            k += 1;
            let (x, z) = (cx + (hashf3(k as i32, 1, 0, 9) as f64 - 0.5) * 120_000.0, cz + (hashf3(k as i32, 2, 0, 9) as f64 - 0.5) * 120_000.0);
            let (h, r) = at(x, z);
            if r.d > 2.0 || h < 38.0 {
                continue;
            }
            on += 1;
            if h < r.wl {
                water += 1;
                // the land 150 m to either side
                let low = [(150.0, 0.0), (-150.0, 0.0), (0.0, 150.0), (0.0, -150.0)].iter().filter(|o| at(x + o.0, z + o.1).0 < r.wl - 3.0 && at(x + o.0, z + o.1).1.d > 60.0).count();
                if low > 0 {
                    bank_low += 1;
                }
            }
        }
        println!("{on} points on river lines over land: {water} with water, {bank_low} of those with land 150 m away more than 3 m below the water");
    }
}
