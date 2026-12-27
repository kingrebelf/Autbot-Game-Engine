//! The air and the clouds' raw material (docs/RENDERING.md, "Sky, sun, stars and clouds").
//!
//! - Two tables of the atmosphere, worked out once on the CPU: how much sunlight reaches a height at a sun angle
//!   (`transmittance_table`) and the light scattered more than once there (`multi_table`, after Hillaire 2020,
//!   "A Scalable and Production Ready Sky and Atmosphere Rendering Technique"). shaders/sky.wgsl marches the sky
//!   with them every frame. `sun_transmittance` gives the engine the sun's colour from the same air.
//! - Two tiling 3D noises the clouds are cut from (`cloud_noise`, `cloud_detail`; lighting.wgsl `cloud_shape`).
//! - Two small maps made every frame from the sky and its clouds (`Env`): what a mirror sees of the sky, and the
//!   light it sheds on a surface facing any way (lighting.wgsl `sky_env_at`, common.wgsl `sky_ambient`).

use glam::{DVec3, Vec3};
use rayon::prelude::*;

// The air of an Earth-sized planet; twin of the constants in shaders/sky.wgsl (test `air_matches_the_shader`).
pub const R_GROUND: f64 = 6_360_000.0;
pub const R_ATMO: f64 = 6_460_000.0;
const BETA_R: DVec3 = DVec3::new(5.802e-6, 13.558e-6, 33.1e-6);
const BETA_MS: f64 = 1.6e-5;
const BETA_ME: f64 = 1.8e-5;
const BETA_O: DVec3 = DVec3::new(0.650e-6, 1.881e-6, 0.085e-6);
const H_R: f64 = 8000.0;
const H_M: f64 = 1200.0;
const GROUND_ALBEDO: f64 = 0.25;

pub const TRANS_W: u32 = 256;
pub const TRANS_H: u32 = 64;
pub const MULTI_N: u32 = 32;
pub const NOISE_N: u32 = 128;
pub const DETAIL_N: u32 = 64;
pub const ENV_W: u32 = 256;
pub const ENV_H: u32 = 128;
/// Half, quarter and eighth size maps of the clouds alone, for rough mirrors (water): the env map's mips 1 to 3.
pub const ENV_BLURS: u32 = 3;
pub const IRR_W: u32 = 32;
pub const IRR_H: u32 = 16;
/// The sky map with clouds is refreshed in this many shares, one a frame.
pub const ENV_SLICES: u32 = 16;

/// (Rayleigh scattering, Mie scattering, extinction) per metre at height `h`.
fn medium(h: f64) -> (DVec3, f64, DVec3) {
    let h = h.max(0.0);
    let r = BETA_R * (-h / H_R).exp();
    let m = (-h / H_M).exp();
    let o = BETA_O * (1.0 - (h - 25_000.0).abs() / 15_000.0).max(0.0);
    (r, BETA_MS * m, r + DVec3::splat(BETA_ME * m) + o)
}

/// Distance along a ray from radius `r` with cosine `mu` to the sphere `rs` (the far crossing).
fn far_hit(r: f64, mu: f64, rs: f64) -> f64 {
    let d = r * r * (mu * mu - 1.0) + rs * rs;
    -r * mu + d.max(0.0).sqrt()
}

fn hits_ground(r: f64, mu: f64) -> bool {
    mu < 0.0 && r * r * (mu * mu - 1.0) + R_GROUND * R_GROUND >= 0.0
}

/// How much light crosses the air from height `h` out to space at the cosine `mu` from straight up (the ground in
/// the way is not looked at).
pub fn transmittance(h: f64, mu: f64) -> DVec3 {
    let r = R_GROUND + h;
    let len = far_hit(r, mu, R_ATMO);
    const N: usize = 48;
    let mut od = DVec3::ZERO;
    let mut t0 = 0.0;
    for i in 0..N {
        // (short steps first: the air is thickest near the start)
        let f = (i + 1) as f64 / N as f64;
        let t1 = len * f * f;
        let t = 0.5 * (t0 + t1);
        let q = (r * r + t * t + 2.0 * r * t * mu).sqrt() - R_GROUND;
        od += medium(q).2 * (t1 - t0);
        t0 = t1;
    }
    (-od).exp()
}

/// The sun's colour for the engine: `transmittance` for a sun `sin_el` above the horizontal seen from `alt` metres.
pub fn sun_transmittance(alt: f64, sin_el: f64) -> Vec3 {
    screen_colour(transmittance(alt.clamp(0.0, R_ATMO - R_GROUND - 1.0), sin_el.clamp(-1.0, 1.0)).as_vec3())
}

/// Three wavelengths stand for the whole spectrum in `transmittance`. After a long way through the air that makes the
/// sun a pure red no eye ever sees, since each colour of a screen covers a broad band of wavelengths: green takes in
/// some of the light that goes with red, blue some of both. White stays white.
fn screen_colour(t: Vec3) -> Vec3 {
    Vec3::new(t.x * 0.96 + t.y * 0.04, t.x * 0.17 + t.y * 0.83, t.x * 0.05 + t.y * 0.17 + t.z * 0.78)
}

/// (height, cosine) of a texel of the transmittance table (Bruneton's mapping; sky.wgsl `trans_uv` goes the other way).
fn trans_texel(x: u32, y: u32) -> (f64, f64) {
    let u = x as f64 / (TRANS_W - 1) as f64;
    let v = y as f64 / (TRANS_H - 1) as f64;
    let hh = (R_ATMO * R_ATMO - R_GROUND * R_GROUND).sqrt();
    let rho = hh * v;
    let r = (rho * rho + R_GROUND * R_GROUND).sqrt();
    let dmin = R_ATMO - r;
    let dmax = rho + hh;
    let d = dmin + u * (dmax - dmin);
    let mu = if d <= 0.0 { 1.0 } else { ((hh * hh - rho * rho - d * d) / (2.0 * r * d)).clamp(-1.0, 1.0) };
    (r - R_GROUND, mu)
}

pub fn transmittance_table() -> Vec<Vec3> {
    (0..TRANS_W * TRANS_H).into_par_iter().map(|i| { let (h, mu) = trans_texel(i % TRANS_W, i / TRANS_W); transmittance(h, mu).as_vec3() }).collect()
}

/// Light scattered twice and more, per unit of sun, at a height (rows, 0 .. top) and sun cosine (columns, -1 .. 1).
pub fn multi_table() -> Vec<Vec3> {
    let n = MULTI_N;
    (0..n * n)
        .into_par_iter()
        .map(|i| {
            let mus = -1.0 + 2.0 * (i % n) as f64 / (n - 1) as f64;
            let h = ((i / n) as f64 / (n - 1) as f64 * (R_ATMO - R_GROUND)).clamp(10.0, R_ATMO - R_GROUND - 10.0);
            let o = DVec3::new(0.0, R_GROUND + h, 0.0);
            let sun = DVec3::new((1.0 - mus * mus).max(0.0).sqrt(), mus, 0.0);
            const DIRS: usize = 64;
            const STEPS: usize = 20;
            let (mut l2, mut fms) = (DVec3::ZERO, DVec3::ZERO);
            for k in 0..DIRS {
                // an even spread over the sphere
                let y = 1.0 - 2.0 * (k as f64 + 0.5) / DIRS as f64;
                let a = k as f64 * 2.399_963_229_728_653;
                let s = (1.0 - y * y).sqrt();
                let d = DVec3::new(s * a.cos(), y, s * a.sin());
                let ground = hits_ground(o.y, d.y);
                let len = if ground { -o.y * d.y - (o.y * o.y * (d.y * d.y - 1.0) + R_GROUND * R_GROUND).max(0.0).sqrt() } else { far_hit(o.y, d.y, R_ATMO) };
                let mut t = DVec3::ONE;
                let ds = len / STEPS as f64;
                for j in 0..STEPS {
                    let p = o + d * (ds * (j as f64 + 0.5));
                    let r = p.length();
                    let (sr, sm, ext) = medium(r - R_GROUND);
                    let sc = sr + DVec3::splat(sm);
                    let st = (-ext * ds).exp();
                    let int = t * sc * (DVec3::ONE - st) / ext;
                    let mu = p.dot(sun) / r;
                    if !hits_ground(r, mu) {
                        l2 += int * transmittance(r - R_GROUND, mu) / (4.0 * std::f64::consts::PI);
                    }
                    fms += int;
                    t *= st;
                }
                if ground {
                    let mu = (o + d * len).normalize().dot(sun);
                    if mu > 0.0 {
                        l2 += t * transmittance(0.0, mu) * (mu * GROUND_ALBEDO / std::f64::consts::PI);
                    }
                }
            }
            let k = 1.0 / DIRS as f64;
            (l2 * k / (DVec3::ONE - fms * k)).as_vec3()
        })
        .collect()
}

// ------------------------------------------------------------------ cloud noise

fn hash(x: i32, y: i32, z: i32, s: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8da6b343) ^ (y as u32).wrapping_mul(0xd8163841) ^ (z as u32).wrapping_mul(0xcb1ab31f) ^ s.wrapping_mul(0x9e3779b1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a2d39);
    h ^ (h >> 15)
}

/// Cells of a tiling Worley noise with `f` cells on a side: a point in each.
struct Cells {
    f: i32,
    p: Vec<Vec3>,
}

impl Cells {
    fn new(f: i32, seed: u32) -> Self {
        let p = (0..f * f * f)
            .map(|i| {
                let h = hash(i % f, i / f % f, i / (f * f), seed);
                Vec3::new((h & 1023) as f32, (h >> 10 & 1023) as f32, (h >> 20 & 1023) as f32) / 1023.0
            })
            .collect();
        Cells { f, p }
    }
    /// 1 at a cell's point falling to 0 away from all: billows. `u` 0..1.
    fn at(&self, u: Vec3) -> f32 {
        let q = u * self.f as f32;
        let c = q.floor();
        let fr = q - c;
        let c = c.as_ivec3();
        let mut best = 9.0f32;
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    let i = (c.x + x).rem_euclid(self.f) + self.f * ((c.y + y).rem_euclid(self.f) + self.f * (c.z + z).rem_euclid(self.f));
                    let d = Vec3::new(x as f32, y as f32, z as f32) + self.p[i as usize] - fr;
                    best = best.min(d.length_squared());
                }
            }
        }
        (1.0 - best.sqrt()).max(0.0)
    }
}

/// Tiling gradient noise with `f` cells on a side, about -1..1.
fn perlin(u: Vec3, f: i32, seed: u32) -> f32 {
    let q = u * f as f32;
    let c = q.floor();
    let t = q - c;
    let c = c.as_ivec3();
    let w = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let g = |x: i32, y: i32, z: i32| {
        let h = hash((c.x + x).rem_euclid(f), (c.y + y).rem_euclid(f), (c.z + z).rem_euclid(f), seed);
        let v = Vec3::new((h & 1023) as f32, (h >> 10 & 1023) as f32, (h >> 20 & 1023) as f32) / 511.5 - Vec3::ONE;
        v.normalize_or_zero().dot(t - Vec3::new(x as f32, y as f32, z as f32))
    };
    let l = |a: f32, b: f32, k: f32| a + (b - a) * k;
    let z0 = l(l(g(0, 0, 0), g(1, 0, 0), w.x), l(g(0, 1, 0), g(1, 1, 0), w.x), w.y);
    let z1 = l(l(g(0, 0, 1), g(1, 0, 1), w.x), l(g(0, 1, 1), g(1, 1, 1), w.x), w.y);
    l(z0, z1, w.z) * 1.5
}

/// Replace every value by its rank, 0..1: then the share of the sky above a threshold t is 1 - t exactly, and the
/// cloud cover asked for is the cover drawn.
fn equalise(v: &mut [f32]) {
    const N: usize = 4096;
    let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    let k = (N - 1) as f32 / (hi - lo).max(1e-9);
    let mut hist = vec![0u32; N];
    for x in v.iter() {
        hist[((x - lo) * k) as usize] += 1;
    }
    let mut cdf = vec![0.0f32; N + 1];
    for i in 0..N {
        cdf[i + 1] = cdf[i] + hist[i] as f32 / v.len() as f32;
    }
    for x in v.iter_mut() {
        let f = (*x - lo) * k;
        let i = (f as usize).min(N - 1);
        *x = cdf[i] + (cdf[i + 1] - cdf[i]) * (f - i as f32).clamp(0.0, 1.0);
    }
}

fn rgba(n: u32, f: impl Fn(Vec3) -> [f32; 4] + Sync) -> Vec<[f32; 4]> {
    crate::engine::frame_pool().install(|| {
        (0..n * n * n).into_par_iter().map(|i| f((Vec3::new((i % n) as f32, (i / n % n) as f32, (i / (n * n)) as f32) + 0.5) / n as f32)).collect()
    })
}

/// The clouds' large shapes: r billows on a slow drift of thick and thin (ranked, see `equalise`), g b a billows of
/// 8, 16 and 32 across the tile.
pub fn cloud_noise() -> Vec<[f32; 4]> {
    let w: Vec<Cells> = [4, 8, 16, 32].iter().map(|&f| Cells::new(f, 11 + f as u32)).collect();
    let mut v = rgba(NOISE_N, |u| {
        let c = [w[0].at(u), w[1].at(u), w[2].at(u), w[3].at(u)];
        let p = perlin(u, 4, 1) + 0.5 * perlin(u, 8, 2) + 0.25 * perlin(u, 16, 3) + 0.125 * perlin(u, 32, 4);
        let p = (p * 0.6 + 0.5).clamp(0.0, 1.0);
        let wf = c[0] * 0.55 + c[1] * 0.30 + c[2] * 0.15;
        // (the smooth noise lifted onto the billows: connected masses with cauliflower edges)
        let pw = wf + p * (1.0 - wf) * 0.8 + 0.25 * p;
        [pw, c[1], c[2], c[3]]
    });
    let mut r: Vec<f32> = v.iter().map(|t| t[0]).collect();
    equalise(&mut r);
    for (t, r) in v.iter_mut().zip(r) {
        t[0] = r;
    }
    v
}

/// What frays the clouds' edges: r billows with two finer sizes on them, g the finer ones alone, a wisps (a smooth
/// noise without the billows' round cells, ranked).
pub fn cloud_detail() -> Vec<[f32; 4]> {
    let w: Vec<Cells> = [4, 8, 16].iter().map(|&f| Cells::new(f, 71 + f as u32)).collect();
    let mut v = rgba(DETAIL_N, |u| {
        let c = [w[0].at(u), w[1].at(u), w[2].at(u)];
        let p = perlin(u, 4, 41) + 0.6 * perlin(u, 8, 42) + 0.4 * perlin(u, 16, 43);
        [c[0] * 0.6 + c[1] * 0.28 + c[2] * 0.12, c[1] * 0.65 + c[2] * 0.35, c[2], (p * 0.5 + 0.5).clamp(0.0, 1.0)]
    });
    let mut a: Vec<f32> = v.iter().map(|t| t[3]).collect();
    equalise(&mut a);
    for (t, a) in v.iter_mut().zip(a) {
        t[3] = a;
    }
    v
}

/// 8-bit texels of a cube of side `n` with all its smaller mips after it.
fn mips(n: u32, v: &[[f32; 4]]) -> Vec<Vec<u8>> {
    let mut out = vec![];
    let mut cur = v.to_vec();
    let mut n = n as usize;
    loop {
        out.push(cur.iter().flat_map(|t| t.map(|x| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)).collect());
        if n <= 4 {
            return out;
        }
        let h = n / 2;
        cur = (0..h * h * h)
            .map(|i| {
                let (x, y, z) = (i % h * 2, i / h % h * 2, i / (h * h) * 2);
                let mut a = [0.0f32; 4];
                for k in 0..8 {
                    let t = cur[(x + (k & 1)) + n * ((y + (k >> 1 & 1)) + n * (z + (k >> 2)))];
                    for c in 0..4 {
                        a[c] += t[c] * 0.125;
                    }
                }
                a
            })
            .collect();
        n = h;
    }
}

// ------------------------------------------------------------------ on the GPU

/// What the scene's shaders read (group 0, bindings 24 to 29).
#[derive(Clone)]
pub struct SkyViews {
    pub noise: wgpu::TextureView,
    pub detail: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    /// the sky with its clouds, all round (the layout of the sky look-up)
    pub env: wgpu::TextureView,
    /// the light it sheds on a surface facing any way
    pub irr: wgpu::TextureView,
    /// the small waves of open water (waves.rs)
    pub waves: wgpu::TextureView,
    /// a black stand-in for the passes that write the two
    pub dummy: wgpu::TextureView,
}

pub struct SkyAtmo {
    pub views: SkyViews,
    /// the tables, for the sky bake
    pub trans: wgpu::TextureView,
    pub multi: wgpu::TextureView,
    p_env: wgpu::ComputePipeline,
    /// (the first takes the clear sky away, the second only halves the size)
    p_blur: [wgpu::ComputePipeline; 2],
    p_irr: wgpu::ComputePipeline,
    bg_env: wgpu::BindGroup,
    bg_blur: Vec<wgpu::BindGroup>,
    bg_irr: wgpu::BindGroup,
}

pub(crate) fn f16(x: f32) -> u16 {
    crate::raytrace::f16_bits(x) as u16
}

fn table(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, w: u32, h: u32, v: &[Vec3]) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    let data: Vec<u16> = v.iter().flat_map(|c| [f16(c.x), f16(c.y), f16(c.z), f16(1.0)]).collect();
    let desc = wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    };
    device.create_texture_with_data(queue, &desc, Default::default(), bytemuck::cast_slice(&data)).create_view(&Default::default())
}

fn volume(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, n: u32, v: &[[f32; 4]]) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    let m = mips(n, v);
    let data: Vec<u8> = m.concat();
    let desc = wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: n },
        mip_level_count: m.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    };
    device.create_texture_with_data(queue, &desc, wgpu::util::TextureDataOrder::MipMajor, &data).create_view(&Default::default())
}

fn target(device: &wgpu::Device, label: &str, w: u32, h: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

fn tex_entry(binding: u32, vis: wgpu::ShaderStages, dim: wgpu::TextureViewDimension) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: vis, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: dim, multisampled: false }, count: None }
}

/// A write-only Rgba16Float target of a compute pass.
pub fn out_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba16Float, view_dimension: wgpu::TextureViewDimension::D2 },
        count: None,
    }
}

/// The sky bake's own group: 0 the look-up it writes, 1 and 2 the air's tables.
pub fn bake_entries() -> [wgpu::BindGroupLayoutEntry; 3] {
    let c = wgpu::ShaderStages::COMPUTE;
    [out_entry(0), tex_entry(1, c, wgpu::TextureViewDimension::D2), tex_entry(2, c, wgpu::TextureViewDimension::D2)]
}

/// Entries of the globals layout for `SkyViews`.
pub fn layout_entries(vis: wgpu::ShaderStages) -> [wgpu::BindGroupLayoutEntry; 6] {
    use wgpu::TextureViewDimension::{D2, D2Array, D3};
    [
        tex_entry(24, vis, D3),
        tex_entry(25, vis, D3),
        wgpu::BindGroupLayoutEntry { binding: 26, visibility: vis, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
        tex_entry(27, vis, D2),
        tex_entry(28, vis, D2),
        tex_entry(29, vis, D2Array),
    ]
}

impl SkyViews {
    /// `baking`: for the passes that make the two maps (they read a black stand-in there).
    pub fn entries(&self, baking: bool) -> [wgpu::BindGroupEntry<'_>; 6] {
        let t = |binding: u32, v| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) };
        [
            t(24, &self.noise),
            t(25, &self.detail),
            wgpu::BindGroupEntry { binding: 26, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            t(27, if baking { &self.dummy } else { &self.env }),
            t(28, if baking { &self.dummy } else { &self.irr }),
            t(29, &self.waves),
        ]
    }
}

impl SkyAtmo {
    /// `module`: sky.wgsl with the shared prefix; group 0 is the globals.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, module: &wgpu::ShaderModule, bgl_globals: &wgpu::BindGroupLayout) -> Self {
        let ((noise, detail), (trans, multi)) = crate::engine::frame_pool().install(|| rayon::join(|| (cloud_noise(), cloud_detail()), || (transmittance_table(), multi_table())));
        let env = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sky with clouds"),
            size: wgpu::Extent3d { width: ENV_W, height: ENV_H, depth_or_array_layers: 1 },
            mip_level_count: 1 + ENV_BLURS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let env_mips: Vec<_> = (0..=ENV_BLURS).map(|m| env.create_view(&wgpu::TextureViewDescriptor { base_mip_level: m, mip_level_count: Some(1), ..Default::default() })).collect();
        let views = SkyViews {
            noise: volume(device, queue, "cloud noise", NOISE_N, &noise),
            detail: volume(device, queue, "cloud detail", DETAIL_N, &detail),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("cloud noise"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                address_mode_w: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            }),
            env: env.create_view(&Default::default()),
            irr: target(device, "sky light", IRR_W, IRR_H),
            waves: crate::waves::texture(device, queue),
            dummy: target(device, "sky dummy", 1, 1),
        };
        let c = wgpu::ShaderStages::COMPUTE;
        let bgl_env = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("sky env out"), entries: &[out_entry(0)] });
        let bgl_irr = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("sky light out"), entries: &[out_entry(0), tex_entry(3, c, wgpu::TextureViewDimension::D2)] });
        let pipe = |label: &str, bgl: &wgpu::BindGroupLayout, entry: &str| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: &[Some(bgl_globals), Some(bgl)], immediate_size: 0 });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(label), layout: Some(&layout), module, entry_point: Some(entry), compilation_options: Default::default(), cache: None })
        };
        let v = |binding: u32, v| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) };
        SkyAtmo {
            trans: table(device, queue, "air transmittance", TRANS_W, TRANS_H, &trans),
            multi: table(device, queue, "air multiple scattering", MULTI_N, MULTI_N, &multi),
            p_env: pipe("sky env", &bgl_env, "bake_env"),
            p_irr: pipe("sky light", &bgl_irr, "bake_irr"),
            bg_env: device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("sky env out"), layout: &bgl_env, entries: &[v(0, &env_mips[0])] }),
            p_blur: [pipe("sky env clouds", &bgl_irr, "bake_env_clouds"), pipe("sky env blur", &bgl_irr, "bake_env_blur")],
            bg_blur: env_mips.windows(2).map(|m| device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("sky env blur"), layout: &bgl_irr, entries: &[v(0, &m[1]), v(3, &m[0])] })).collect(),
            bg_irr: device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("sky light out"), layout: &bgl_irr, entries: &[v(0, &views.irr), v(3, &env_mips[0])] }),
            views,
        }
    }

    /// After the sky look-up is baked: refresh a share of the map with clouds, then the light from all of it.
    /// `globals`: a globals bind group with the look-up and without the two maps.
    pub fn bake(&self, pass: &mut wgpu::ComputePass, globals: &wgpu::BindGroup) {
        pass.set_pipeline(&self.p_env);
        pass.set_bind_group(0, globals, &[]);
        pass.set_bind_group(1, &self.bg_env, &[]);
        // (each invocation is one of every ENV_SLICES rows, see bake_env)
        pass.dispatch_workgroups(ENV_W / 8, ENV_H / ENV_SLICES / 8, 1);
        for (m, bg) in self.bg_blur.iter().enumerate() {
            pass.set_pipeline(&self.p_blur[m.min(1)]);
            pass.set_bind_group(1, bg, &[]);
            pass.dispatch_workgroups((ENV_W >> (m + 1)).div_ceil(8), (ENV_H >> (m + 1)).div_ceil(8), 1);
        }
        pass.set_pipeline(&self.p_irr);
        pass.set_bind_group(1, &self.bg_irr, &[]);
        pass.dispatch_workgroups(IRR_W / 8, IRR_H / 8, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn air_matches_the_shader() {
        let src = include_str!("../shaders/sky.wgsl");
        let num = |name: &str| -> f64 {
            let at = src.find(&format!("const {name}: f32 = ")).unwrap_or_else(|| panic!("{name}"));
            src[at..].split(" = ").nth(1).unwrap().split(';').next().unwrap().parse().unwrap()
        };
        assert_eq!(num("R_GROUND"), R_GROUND);
        assert_eq!(num("R_ATMO"), R_ATMO);
        assert_eq!(num("BETA_MS"), BETA_MS);
        assert_eq!(num("BETA_ME"), BETA_ME);
        assert_eq!(num("H_R"), H_R);
        assert_eq!(num("H_M"), H_M);
        for (name, v) in [("BETA_R", BETA_R), ("BETA_O", BETA_O)] {
            let at = src.find(&format!("const {name}: vec3f = vec3f(")).unwrap();
            let list = src[at..].split("vec3f(").nth(1).unwrap().split(')').next().unwrap();
            let c: Vec<f64> = list.split(',').map(|x| x.trim().parse().unwrap()).collect();
            assert_eq!(DVec3::new(c[0], c[1], c[2]), v, "{name}");
        }
        for (name, n) in [("ENV_SLICES", ENV_SLICES)] {
            assert!(src.contains(&format!("const {name}: u32 = {n}u;")), "{name}");
        }
    }

    #[test]
    fn the_sun_reddens_as_it_sets() {
        let noon = sun_transmittance(0.0, 1.0);
        assert!(noon.x > 0.88 && noon.z > 0.70 && noon.x > noon.y && noon.y > noon.z, "{noon}");
        let low = sun_transmittance(0.0, 0.02);
        assert!(low.x > 1.6 * low.y && low.y > 1.8 * low.z, "{low}");
        // higher up there is less air in the way
        assert!(sun_transmittance(4000.0, 0.02).x > low.x);
    }

    #[test]
    fn multiple_scattering_is_blue_and_fades_at_night() {
        let t = multi_table();
        let at = |mu: f32| t[((mu * 0.5 + 0.5) * (MULTI_N - 1) as f32) as usize];
        assert!(t.iter().all(|c| c.is_finite() && c.min_element() >= 0.0));
        assert!(at(1.0).z > at(1.0).x);
        assert!(at(1.0).z > 0.01 && at(1.0).z < 0.2, "{}", at(1.0));
        assert!(at(-0.5).z < 1e-3 * at(1.0).z);
    }

    #[test]
    fn cloud_noise_is_ranked_and_tiles() {
        let v = cloud_noise();
        // ranked: a third of it lies above two thirds
        let share = v.iter().filter(|t| t[0] > 0.667).count() as f32 / v.len() as f32;
        assert!((share - 0.333).abs() < 0.02, "{share}");
        // across the seam neighbours differ no more than inside
        let n = NOISE_N as usize;
        let diff = |a: usize, b: usize| (0..n * n).map(|k| (v[a + n * k][0] - v[b + n * k][0]).abs()).sum::<f32>() / (n * n) as f32;
        assert!(diff(n - 1, 0) < 1.5 * diff(60, 61), "{} {}", diff(n - 1, 0), diff(60, 61));
    }
}
