//! The ground's textures: one texture array of sixteen tileable layers, A = albedo rgb + height,
//! B = normal.xy + roughness + AO.
//!
//! The layers are photo scans (scans.rs), but for the needle carpet, which is built by stamping thousands of
//! needles, cones and twigs with a height order. Each scan is shifted to one mean tone, so the tints of the biomes
//! and of the regional rocks (terrain.wgsl) mean the same whatever scan lies under them.

use crate::scans::srgb;
use crate::texcodec::{self, Chain, Fmt};
use crate::treegen::Rng;
use crate::vegtex::*;
use glam::{Vec2, Vec3};
use rayon::prelude::*;

/// One layer of the ground.
#[cfg_attr(not(test), allow(dead_code))]
pub struct GroundLayer {
    /// its scan in assets/scans/ground; "" for the needle carpet, which is generated
    pub scan: &'static str,
    /// how often it repeats in one far tile (15.3 m); the scan's real size as nearly as whole numbers allow
    pub tiles: u32,
    /// metres between the lowest and the highest point of its height map. Close by the terrain shader traces the
    /// view ray through it (parallax, the layer's own shadow towards the sun, darker cavities). The top of the
    /// relief is the mesh surface, so whatever stands on the mesh still stands on the ground.
    pub relief: f32,
    /// mean colour, linear
    pub tone: [f32; 3],
}

const fn layer(scan: &'static str, tiles: u32, relief: f32, tone: [f32; 3]) -> GroundLayer {
    GroundLayer { scan, tiles, relief, tone }
}

const SOIL_TONE: [f32; 3] = [0.100, 0.072, 0.047];
const STONE_TONE: [f32; 3] = [0.216, 0.195, 0.168];
const ROCK_TONE: [f32; 3] = [0.197, 0.187, 0.171];
const SAND_TONE: [f32; 3] = [0.277, 0.244, 0.174];

/// The layers in the order of the G_ constants of shaders/terrain.wgsl, which holds the same numbers in
/// `ground_relief`, `ground_tiles` and `ground_tone` (checked by a test).
pub const GROUND_LAYERS: [GroundLayer; 16] = [
    layer("litter", 9, 0.014, [0.112, 0.075, 0.047]),
    layer("", 9, 0.008, [0.151, 0.096, 0.046]),
    layer("soil", 8, 0.025, SOIL_TONE),
    layer("moss", 12, 0.030, [0.067, 0.101, 0.025]),
    layer("turf", 11, 0.010, [0.082, 0.108, 0.033]),
    layer("scree", 8, 0.050, STONE_TONE),
    layer("granite", 4, 0.090, ROCK_TONE),
    layer("sand", 5, 0.035, SAND_TONE),
    layer("limestone", 4, 0.120, ROCK_TONE),
    layer("sandstone", 5, 0.080, ROCK_TONE),
    layer("basalt", 4, 0.120, ROCK_TONE),
    layer("shingle", 7, 0.030, STONE_TONE),
    layer("desert", 4, 0.030, SOIL_TONE),
    layer("mud", 4, 0.020, SOIL_TONE),
    layer("snow", 6, 0.040, [0.600, 0.620, 0.650]),
    layer("ripples", 10, 0.011, SAND_TONE),
];

/// One of the two pictures of a layer with all its mips, in the format the GPU takes.
pub struct GroundImage {
    pub chain: Chain,
    pub levels: Vec<Vec<u8>>,
}

/// Raise it when what `layer_pixels` makes of the same scan changes.
const GROUND_VERSION: u64 = 2;

/// Bring the mean height to the middle of the range. Two grounds share a place by which of them stands higher (`hblend`
/// in terrain.wgsl), so a scan whose heights lie low on the whole lost everywhere: soil came up through the turf.
fn level_heights(px: &mut [[u8; 4]]) {
    let mean = px.iter().map(|p| p[3] as f64).sum::<f64>() / (px.len() as f64 * 255.0);
    let power = 0.5f64.ln() / mean.clamp(0.2, 0.8).ln();
    let table: Vec<u8> = (0..256).map(|v| ((v as f64 / 255.0).powf(power) * 255.0 + 0.5) as u8).collect();
    px.iter_mut().for_each(|p| p[3] = table[p[3] as usize]);
}

/// A layer's two pictures as RGBA8, `side` pixels square.
fn layer_pixels(l: &GroundLayer, side: u32) -> [Vec<[u8; 4]>; 2] {
    if !l.scan.is_empty() {
        let mut s = crate::scans::load("ground", l.scan, Some(side)).unwrap_or_else(|| panic!("the scan ground/{} is missing", l.scan));
        s.recolour(l.tone);
        level_heights(&mut s.color_height);
        // (scans are measured glossy for lack of a true reference: dry earth and stone have no sheen)
        if l.scan != "snow" {
            s.normal_rough_ao.iter_mut().for_each(|p| p[2] = 178 + (p[2] as u32 * 77 / 255) as u8);
        }
        return [s.color_height, s.normal_rough_ao];
    }
    let n = needle_litter(1024);
    let mut h: Vec<f32> = n.a.iter().map(|p| p[3]).collect();
    h.sort_by(f32::total_cmp);
    let (lo, hi) = (h[h.len() / 50], h[h.len() - h.len() / 50]);
    let a = n.a.iter().flat_map(|p| [srgb(p[0]), srgb(p[1]), srgb(p[2]), (((p[3] - lo) / (hi - lo)).clamp(0.0, 1.0) * 255.0) as u8]).collect();
    let b = n.b.iter().flat_map(|p| p.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)).collect();
    [a, b].map(|px: Vec<u8>| {
        let img = image::RgbaImage::from_raw(1024, 1024, px).unwrap();
        image::imageops::resize(&img, side, side, image::imageops::FilterType::CatmullRom).pixels().map(|p| p.0).collect()
    })
}

/// Cells along one side of the noise volume before it repeats.
pub const NOISE_CELLS: usize = 32;
/// Texels per cell of the noise volume.
pub const NOISE_FINE: usize = 4;

/// The 3D value noise of `procgen::vnoise3` with its slopes, worked out ahead: `NOISE_CELLS` cells each way, then over again,
/// four half floats (value, d/dx, d/dy, d/dz per cell) a texel. terrain.wgsl reads it (`tnoise3`) for what is look alone:
/// one filtered read in place of eight hashes. Heights never come from it.
pub fn noise_volume() -> Vec<u16> {
    use glam::{IVec3, Vec3, Vec4};
    let (n, side) = (NOISE_CELLS as i32, NOISE_CELLS * NOISE_FINE);
    let at = |c: IVec3| crate::procgen::hashf3(c.x.rem_euclid(n), c.y.rem_euclid(n), c.z.rem_euclid(n), 0x701e) * 2.0 - 1.0;
    let corners: Vec<f32> = (0..n * n * n).map(|i| at(IVec3::new(i % n, i / n % n, i / (n * n)))).collect();
    let val = |x: usize, y: usize, z: usize| corners[(z % NOISE_CELLS * NOISE_CELLS + y % NOISE_CELLS) * NOISE_CELLS + x % NOISE_CELLS];
    // (texel centres)
    let split = |t: usize| ((t / NOISE_FINE), (t % NOISE_FINE) as f32 / NOISE_FINE as f32 + 0.5 / NOISE_FINE as f32);
    let mut out = Vec::with_capacity(side * side * side * 4);
    for z in 0..side {
        for y in 0..side {
            for x in 0..side {
                let ((cx, fx), (cy, fy), (cz, fz)) = (split(x), split(y), split(z));
                let f = Vec3::new(fx, fy, fz);
                let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
                let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
                let mut r = Vec4::ZERO;
                for k in 0..8usize {
                    let o = [k & 1, k >> 1 & 1, k >> 2];
                    let w = |i: usize| if o[i] == 1 { (u[i], du[i]) } else { (1.0 - u[i], -du[i]) };
                    let ((wx, dx), (wy, dy), (wz, dz)) = (w(0), w(1), w(2));
                    r += Vec4::new(wx * wy * wz, dx * wy * wz, wx * dy * wz, wx * wy * dz) * val(cx + o[0], cy + o[1], cz + o[2]);
                }
                out.extend(r.to_array().map(crate::skyatmo::f16));
            }
        }
    }
    out
}

/// Every layer's two pictures, `side` pixels square, block-compressed if the GPU takes that (`bc`). They are kept in
/// the texture cache: decoding and compressing them takes some 60 core-seconds.
pub fn build_ground(side: u32, bc: bool) -> Vec<[GroundImage; 2]> {
    let fmt = if bc { Fmt::Bc7 } else { Fmt::Rgba8 };
    let dir = texcodec::cache_dir();
    GROUND_LAYERS
        .par_iter()
        .map(|l| {
            let what = format!("ground {GROUND_VERSION} {:?} {side} {bc} {}", l.tone, if l.scan.is_empty() { env!("AUTBOT_SRC_HASH") } else { "" });
            let mut key = texcodec::hash64(what.as_bytes(), 0);
            for part in ["c", "s", "r"] {
                key = texcodec::hash64(crate::scans::file(&format!("ground/{}_{part}.jpg", l.scan)).unwrap_or_default(), key);
            }
            let path = |k: u64| dir.as_ref().map(|d| texcodec::cache_path(d, key.wrapping_add(k)));
            let cached = |k: u64| -> Option<GroundImage> {
                let p = path(k)?;
                let (chain, at) = texcodec::cache_header(&p)?;
                Some(GroundImage { chain, levels: at.iter().map(|o| texcodec::cache_read(&p, *o)).collect::<Option<_>>()? })
            };
            if let (Some(a), Some(b)) = (cached(0), cached(1)) {
                return [a, b];
            }
            let mut k = 0;
            layer_pixels(l, side).map(|px| {
                let srgb = k == 0;
                let chain = Chain { fmt, srgb, w: side, h: side, levels: texcodec::full_levels(side, side) };
                let img = image::RgbaImage::from_raw(side, side, px.into_flattened()).unwrap();
                let levels: Vec<Vec<u8>> = crate::pbr::mip_chain(img, srgb).iter().enumerate().map(|(i, m)| { let (w, h) = chain.dim(i as u32); texcodec::encode_level(fmt, m, w, h, true, 1) }).collect();
                if let Some(p) = path(k) {
                    if let Err(e) = texcodec::cache_write(&p, &chain, &levels) {
                        log::info!("ground textures not kept ({e}); they will be made again next time");
                    }
                }
                k += 1;
                GroundImage { chain, levels }
            })
        })
        .collect()
}

fn mix3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn soil_color(u: f32, v: f32, s: u32) -> (Vec3, f32) {
    let big = pfbm(u, v, 4, 4, 4, s) * 0.5 + 0.5;
    let fine = pfbm(u, v, 48, 48, 3, s + 5);
    let (f1, _, id) = pworley(u, v, 60, 60, s + 9);
    let crumb = (1.0 - f1 * 1.6).max(0.0);
    let c = mix3(Vec3::new(0.050, 0.036, 0.024), Vec3::new(0.115, 0.085, 0.056), big * 0.7 + fine * 0.3) * (0.85 + 0.3 * id * crumb);
    (c, 0.05 + 0.05 * big + 0.04 * fine + 0.05 * crumb)
}

/// Finish a stamped canvas into a ground layer (wraps). `relief` scales the bump.
fn finish(cv: Canvas, relief: f32, rough: f32) -> Layer {
    let n = cv.n;
    let detail: Vec<Vec2> = cv.nrm.iter().map(|d| *d * 0.6).collect();
    let rough_v = vec![rough; n * n];
    finish_surface(n, relief, &cv.col, &cv.hgt, &rough_v, Some(&detail))
}

fn base_canvas(n: usize, s: u32, tint: Vec3) -> Canvas {
    let mut cv = Canvas::new(n, true);
    let texels: Vec<(Vec3, f32)> = (0..n * n).into_par_iter().map(|i| soil_color((i % n) as f32 / n as f32, (i / n) as f32 / n as f32, s)).collect();
    for (i, (c, h)) in texels.into_iter().enumerate() {
        cv.col[i] = c * tint;
        cv.hgt[i] = h;
        cv.sd[i] = 1.0;
    }
    cv
}

fn twig_stamp(cv: &mut Canvas, rng: &Rng, len: (f32, f32), r: (f32, f32), h: f32) {
    let nf = cv.n as f32;
    let mut p = Vec2::new(rng.range(0.0, nf), rng.range(0.0, nf));
    let mut a = rng.range(0.0, 6.28);
    let l = nf * rng.range(len.0, len.1);
    let r0 = rng.range(r.0, r.1) * nf / 1024.0;
    let c = mix3(Vec3::new(0.085, 0.060, 0.042), Vec3::new(0.20, 0.17, 0.14), rng.next());
    for s in 0..5 {
        a += rng.range(-0.25, 0.25);
        let q = p + Vec2::new(a.cos(), a.sin()) * l / 5.0;
        let (ra, rb) = (r0 * (1.0 - s as f32 * 0.13), r0 * (1.0 - (s + 1) as f32 * 0.13));
        cv.seg(p, q, ra, rb, c, c * 1.1, 0.0, h + r0 * 0.012);
        if s > 0 && rng.next() < 0.4 {
            let sa = a + rng.range(0.5, 1.0) * if rng.next() > 0.5 { 1.0 } else { -1.0 };
            cv.seg(q, q + Vec2::new(sa.cos(), sa.sin()) * l * 0.25, rb * 0.6, rb * 0.3, c, c, 0.0, h + r0 * 0.008);
        }
        p = q;
    }
}

fn needle_litter(n: usize) -> Layer {
    let mut cv = base_canvas(n, 520, Vec3::new(1.05, 0.85, 0.75));
    let rng = Rng::new(521);
    let nf = n as f32;
    let total = 11000;
    for i in 0..total {
        let p = Vec2::new(rng.range(0.0, nf), rng.range(0.0, nf));
        let a = rng.range(0.0, 6.28);
        let l = nf * rng.range(0.022, 0.05);
        let c = mix3(Vec3::new(0.22, 0.12, 0.05), Vec3::new(0.40, 0.28, 0.13), rng.next()) * rng.range(0.6, 1.1);
        let order = i as f32 / total as f32;
        let bend = rng.range(-0.25, 0.25);
        let mid = p + Vec2::new(a.cos(), a.sin()) * l * 0.5;
        let end = mid + Vec2::new((a + bend).cos(), (a + bend).sin()) * l * 0.5;
        let r = nf / 1024.0 * rng.range(1.1, 1.7);
        let h = 0.2 + order * 0.55 + rng.range(0.0, 0.1);
        cv.seg(p, mid, r, r, c, c, 0.0, h);
        cv.seg(mid, end, r, r * 0.6, c, c * 1.1, 0.0, h);
        if i % 260 == 0 {
            twig_stamp(&mut cv, &rng, (0.05, 0.22), (2.0, 5.0), h + 0.05);
        }
        if i % 900 == 0 {
            // bark flakes and cone scales
            let st = LeafStyle { kind: LeafKind::Ovate, col: Vec3::new(0.16, 0.085, 0.05), vein: Vec3::new(0.10, 0.06, 0.04), fold: 0.3, veins: 0.0, photo: None };
            for _ in 0..5 {
                cv.leaf(p + Vec2::new(rng.range(-30.0, 30.0), rng.range(-30.0, 30.0)), rng.range(0.0, 6.28), nf * rng.range(0.015, 0.03), &st, Vec3::splat(rng.range(0.7, 1.3)), h + 0.05, i as u32);
            }
        }
    }
    finish(cv, 4.0, 0.85)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The noise volume: values within -1..1 and as lively as `vnoise3`, slopes that are the slopes of its values, no seam
    /// where it starts over again.
    #[test]
    fn noise_volume_slopes_fit_its_values() {
        let (v, n) = (noise_volume(), NOISE_CELLS * NOISE_FINE);
        let half = |h: u16| {
            let (e, m) = ((h >> 10 & 31) as i32, (h & 1023) as f32 / 1024.0);
            let a = if e == 0 { m * 2f32.powi(-14) } else { (1.0 + m) * 2f32.powi(e - 15) };
            if h >> 15 == 1 { -a } else { a }
        };
        let at = |x: usize, y: usize, z: usize, k: usize| half(v[(((z % n) * n + y % n) * n + x % n) * 4 + k]);
        assert_eq!(v.len(), n * n * n * 4);
        let (mut sum, mut count) = (0.0, 0);
        for i in 0..4000usize {
            let h = crate::procgen::hash3(i as i32, 0, 0, 7) as usize;
            let (x, y, z) = (h % n, h / n % n, h / (n * n) % n);
            let c = at(x, y, z, 0);
            assert!(c.abs() <= 1.0);
            sum += c * c;
            count += 1;
            for (k, (a, b)) in [((x + 1, y, z), (x + n - 1, y, z)), ((x, y + 1, z), (x, y + n - 1, z)), ((x, y, z + 1), (x, y, z + n - 1))].into_iter().enumerate() {
                // (two texels apart: half a cell)
                let run = (at(a.0, a.1, a.2, 0) - at(b.0, b.1, b.2, 0)) / (2.0 / NOISE_FINE as f32);
                let mean = 0.25 * at(b.0, b.1, b.2, k + 1) + 0.5 * at(x, y, z, k + 1) + 0.25 * at(a.0, a.1, a.2, k + 1);
                assert!((run - mean).abs() < 0.35, "slope {k} at {x} {y} {z}: {run} against {mean}");
            }
        }
        let rms = (sum / count as f32).sqrt();
        assert!((0.36..0.44).contains(&rms), "rms {rms}");
    }

    /// The ground shaders must parse and validate (CPU only; the same front end the
    /// renderer uses at start-up, so a typo fails here instead of on the GPU).
    #[test]
    fn ground_shaders_validate() {
        use wgpu::naga;
        let common = format!("{}\n{}\n{}", include_str!("../shaders/common.wgsl"), include_str!("../shaders/planet.wgsl"), include_str!("../shaders/lighting.wgsl"));
        let cull = format!("{}
{}", include_str!("../shaders/cull_shared.wgsl"), include_str!("../shaders/cull.wgsl"));
        for (name, src) in [("terrain", include_str!("../shaders/terrain.wgsl")), ("grass", include_str!("../shaders/grass.wgsl")), ("veg", include_str!("../shaders/veg.wgsl")), ("water", include_str!("../shaders/water.wgsl")), ("sky", include_str!("../shaders/sky.wgsl")), ("gully_bake", include_str!("../shaders/gully_bake.wgsl")), ("shape_bake", include_str!("../shaders/shape_bake.wgsl")), ("cull", cull.as_str())] {
            let full = format!("{common}\n{src}");
            let module = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("{name}.wgsl: {}", e.emit_to_string(&full)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
                .validate(&module)
                .unwrap_or_else(|e| panic!("{name}.wgsl: {}", e.emit_to_string(&full)));
        }
    }

    /// Every pipeline variant of the terrain and the water must validate too: the lean ones (override constants,
    /// see TERRAIN_LEAN in renderer.rs) and the shaped ones (SHAPE_CODE), each with the switches set as the
    /// renderer sets them.
    #[test]
    fn terrain_and_water_variants_validate() {
        use wgpu::naga;
        let planet = include_str!("../shaders/planet.wgsl");
        let shaped = planet.replace("const SHAPE_CODE: bool = false;", "const SHAPE_CODE: bool = true;");
        assert_ne!(planet, shaped, "planet.wgsl lost its SHAPE_CODE switch");
        let (terrain, water) = (include_str!("../shaders/terrain.wgsl"), include_str!("../shaders/water.wgsl"));
        let no: &[(&str, f64)] = &[];
        let tl = crate::renderer::TERRAIN_LEAN;
        let tr = crate::renderer::TERRAIN_REACH;
        let wl = crate::renderer::WATER_LEAN;
        let mut checked = 0;
        for pl in [planet, shaped.as_str()] {
            assert!(pl.contains(crate::renderer::VOLC_ON), "planet.wgsl lost its VOLC_CODE switch");
            let dl = pl.replace(crate::renderer::VOLC_ON, crate::renderer::VOLC_OFF);
            let nv = dl.replace(crate::renderer::DELTA_ON, crate::renderer::DELTA_OFF);
            assert!(pl.contains(crate::renderer::KARST_OFF), "planet.wgsl lost its KARST_CODE switch");
            let ka = pl.replace(crate::renderer::KARST_OFF, crate::renderer::KARST_ON);
            for (name, src, plv, variants) in [("terrain", terrain, pl, [no].to_vec()), ("terrain", terrain, ka.as_str(), [no].to_vec()), ("terrain", terrain, nv.as_str(), [tl[0], tl[1], tl[2], tr[0], tr[1], tr[2], tr[3]].to_vec()), ("terrain", terrain, dl.as_str(), [tl[0], tl[1], tl[2]].to_vec()), ("water", water, pl, [no, wl].to_vec())] {
                // (vegetation: their modules take no gullies inline, see renderer::planet_for)
                let plv = plv.replace(crate::renderer::GULLY_INLINE_ON, crate::renderer::GULLY_INLINE_OFF);
                let full = format!("{}
{plv}
{}
{src}", include_str!("../shaders/common.wgsl"), include_str!("../shaders/lighting.wgsl"));
                let module = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("{name}.wgsl: {}", e.emit_to_string(&full)));
                let mut v = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
                let info = v.validate(&module).unwrap_or_else(|e| panic!("{name}.wgsl: {}", e.emit_to_string(&full)));
                for c in variants {
                    let mut pc = naga::back::PipelineConstants::default();
                    for (k, x) in c {
                        assert!(full.contains(&format!("override {k}: bool")), "{name}.wgsl has no override {k}");
                        pc.insert(k.to_string(), *x);
                    }
                    let (m, _) = naga::back::pipeline_constants::process_overrides(&module, &info, None, &pc).unwrap_or_else(|e| panic!("{name}.wgsl with {c:?}: {e}"));
                    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
                        .validate(&m)
                        .unwrap_or_else(|e| panic!("{name}.wgsl with {c:?}: {}", e.emit_to_string(&full)));
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 28);
    }

    /// The shader keeps its own copy of the layers' numbers.
    #[test]
    fn shader_ground_tables_match() {
        let src = include_str!("../shaders/terrain.wgsl");
        let numbers = |f: &str| -> Vec<f32> {
            let a = src.find(&format!("fn {f}(layer: i32)")).unwrap_or_else(|| panic!("{f} in terrain.wgsl"));
            let body = &src[a..a + src[a..].find("return d[").unwrap()];
            let body = &body[body.find("16>(").unwrap() + 4..];
            body.lines().flat_map(|l| l.split("//").next().unwrap().replace("vec3f", "").split(|c: char| !(c.is_ascii_digit() || c == '.')).filter_map(|t| t.parse().ok()).collect::<Vec<f32>>()).collect()
        };
        assert_eq!(numbers("ground_relief"), GROUND_LAYERS.iter().map(|l| l.relief).collect::<Vec<_>>());
        assert_eq!(numbers("ground_tiles"), GROUND_LAYERS.iter().map(|l| l.tiles as f32).collect::<Vec<_>>());
        assert_eq!(numbers("ground_tone"), GROUND_LAYERS.iter().flat_map(|l| l.tone).collect::<Vec<_>>());
    }

    /// Every layer is there, uses its whole range of heights and has the tone the shader takes it to have.
    #[test]
    fn ground_layers_have_their_tone() {
        for (i, l) in GROUND_LAYERS.iter().enumerate() {
            let [a, _] = layer_pixels(l, 256);
            let mut h: Vec<u8> = a.iter().map(|p| p[3]).collect();
            h.sort();
            assert!(h[h.len() / 20] < 110 && h[h.len() * 19 / 20] > 140, "layer {i}: heights {}..{}", h[h.len() / 20], h[h.len() * 19 / 20]);
            for k in 0..3 {
                let m = a.iter().map(|p| crate::scans::linear(p[k]) as f64).sum::<f64>() / a.len() as f64;
                assert!((m / l.tone[k] as f64 - 1.0).abs() < 0.15, "layer {i} channel {k}: mean {m:.3}, tone {}", l.tone[k]);
            }
        }
    }

    /// Summits around the far-terrain review spot: where the mountains are and how high.
    #[test]
    #[ignore]
    fn find_far_summits() {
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
        let (cx, cz) = (34726.0, -13853.0);
        let mut tops: Vec<(f32, f64, f64)> = Vec::new();
        for zi in -80..=80 {
            for xi in -80..=80 {
                let (x, z) = (cx + xi as f64 * 250.0, cz + zi as f64 * 250.0);
                let h = body.height_dir(site.dir(x, z), crate::procgen::Stamps::none());
                tops.push((h, x, z));
            }
        }
        tops.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        let mut shown: Vec<(f32, f64, f64)> = Vec::new();
        for t in tops {
            if shown.iter().all(|s| (s.1 - t.1).hypot(s.2 - t.2) > 2500.0) {
                println!("summit {:.0} m at {:.0},{:.0}  ({:.1} km from the spot, yaw {:.0})", t.0, t.1, t.2, (t.1 - cx).hypot(t.2 - cz) / 1000.0, (t.1 - cx).atan2(-(t.2 - cz)).to_degrees());
                shown.push(t);
                if shown.len() >= 12 { break; }
            }
        }
        println!("ground at the spot: {:.0} m, sea level {:.0}", body.height_dir(site.dir(cx, cz), crate::procgen::Stamps::none()), body.sea_level);
        // open, level ground 3 to 6 km short of the highest summit, for an eye-level view of it
        if let Some(top) = shown.first() {
            let mut n = 0;
            'scan: for zi in (-30..=30).rev() {
                for xi in -30..=30 {
                    let (x, z) = (top.1 + xi as f64 * 200.0, top.2 + zi as f64 * 200.0);
                    let d = (x - top.1).hypot(z - top.2);
                    if !(3000.0..6000.0).contains(&d) {
                        continue;
                    }
                    let dir = site.dir(x, z);
                    let up = dir.as_vec3();
                    let h = body.height_dir(dir, crate::procgen::Stamps::none());
                    let nrm = body.normal_dir(dir, crate::procgen::Stamps::none(), 2.0);
                    let slope = 1.0 - nrm.dot(up);
                    let dens = body.forest_density(crate::procgen::WPos::from_d(dir * body.radius), up, h, slope);
                    if h > body.sea_level + 15.0 && dens < 0.02 && slope < 0.01 {
                        println!("meadow at {x:.0},{z:.0} ({h:.0} m), {:.1} km from the summit, yaw to it {:.0}", d / 1000.0, (top.1 - x).atan2(-(top.2 - z)).to_degrees());
                        n += 1;
                        if n >= 12 { break 'scan; }
                    }
                }
            }
        }
    }

    /// Lists camera sites for ground screenshots (flat / 20-30 degree slope, forest / meadow)
    /// on the default home planet: `cargo test --release find_shot_sites -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn find_shot_sites() {
        use crate::procgen::WPos;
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
        let mut found = [0usize; 6];
        let names = ["forest flat", "forest slope", "meadow flat", "meadow slope", "cliff", "conifer flat"];
        for zi in -40..40 {
            for xi in -40..40 {
                let (x, z) = (xi as f64 * 20.0 + 7.0, zi as f64 * 20.0 + 3.0);
                let dir = site.dir(x, z);
                let up = dir.as_vec3();
                let h = body.height_dir(dir, crate::procgen::Stamps::none());
                if h < body.sea_level + 3.0 {
                    continue;
                }
                let n = body.normal_dir(dir, crate::procgen::Stamps::none(), 2.0);
                let slope = 1.0 - n.dot(up);
                let deg = n.dot(up).clamp(-1.0, 1.0).acos().to_degrees();
                let p = WPos::from_d(dir * body.radius);
                let dens = body.forest_density(p, up, h, slope);
                let conif = body.conifer_factor(p, up, h);
                let kind = if deg > 42.0 {
                    4
                } else if dens > 0.7 && deg < 4.0 {
                    if conif > 0.8 { 5 } else if conif < 0.2 { 0 } else { continue }
                } else if dens > 0.6 && (20.0..30.0).contains(&deg) && conif < 0.3 {
                    1
                } else if dens < 0.02 && deg < 4.0 {
                    2
                } else if dens < 0.02 && (20.0..30.0).contains(&deg) {
                    3
                } else {
                    continue;
                };
                if found[kind] >= 3 {
                    continue;
                }
                found[kind] += 1;
                // downhill direction in the site frame -> yaw (0 = -Z, 90 = +X)
                let e = 2.0;
                let (hx, hz) = (body.height_dir(site.dir(x + e, z), crate::procgen::Stamps::none()) - h, body.height_dir(site.dir(x, z + e), crate::procgen::Stamps::none()) - h);
                let yaw_down = (-hx as f64).atan2(hz as f64).to_degrees();
                println!("{:13} x {:7.0} z {:7.0} h {:6.1} slope {:4.1} deg dens {:.2} conif {:.2} downhill yaw {:5.0}", names[kind], x, z, h, deg, dens, conif, yaw_down);
            }
        }
    }

    /// Cameras that look square at a steep rock face from 30 m and 80 m with open ground between
    /// (for ground_shots.sh): `cargo test --release find_cliff_cameras -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn find_cliff_cameras() {
        use crate::procgen::WPos;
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
        let hgt = |x: f64, z: f64| body.height_dir(site.dir(x, z), crate::procgen::Stamps::none());
        let dens = |x: f64, z: f64| {
            let dir = site.dir(x, z);
            let up = dir.as_vec3();
            let n = body.normal_dir(dir, crate::procgen::Stamps::none(), 2.0);
            body.forest_density(WPos::from_d(dir * body.radius), up, body.height_dir(dir, crate::procgen::Stamps::none()), 1.0 - n.dot(up))
        };
        let mut found = 0;
        'grid: for zi in -150..150 {
            for xi in -150..150 {
                let (x, z) = (xi as f64 * 12.0 + 5.0, zi as f64 * 12.0 + 1.0);
                let h = hgt(x, z);
                if h < body.sea_level + 8.0 {
                    continue;
                }
                let (gx, gz) = ((hgt(x + 2.0, z) - hgt(x - 2.0, z)) as f64 / 4.0, (hgt(x, z + 2.0) - hgt(x, z - 2.0)) as f64 / 4.0);
                let g = (gx * gx + gz * gz).sqrt();
                if g < 1.4 {
                    continue; // under about 55 degrees
                }
                let (dx, dz) = (-gx / g, -gz / g); // downhill
                // the face has to stay steep for at least 14 m of height around this point
                let mut rise = 0.0;
                for s in -6..=6 {
                    let (a, b) = (hgt(x + dx * (s as f64 - 0.5) * 2.0, z + dz * (s as f64 - 0.5) * 2.0), hgt(x + dx * (s as f64 + 0.5) * 2.0, z + dz * (s as f64 + 0.5) * 2.0));
                    if a - b > 2.2 {
                        rise += a - b;
                    }
                }
                if rise < 14.0 {
                    continue;
                }
                let mut cams = vec![];
                for dist in [30.0f64, 80.0] {
                    let (cx, cz) = (x + dx * dist, z + dz * dist);
                    let ch = hgt(cx, cz);
                    if ch < body.sea_level + 1.0 || ch > h - 2.0 {
                        break;
                    }
                    let eye = ch + 1.7;
                    let mut clear = dens(cx, cz) < 0.03;
                    let steps = (dist / 4.0) as i32;
                    for s in 1..steps {
                        let t = s as f64 / steps as f64;
                        let (px, pz) = (cx - dx * dist * t, cz - dz * dist * t);
                        if dens(px, pz) > 0.03 || hgt(px, pz) > eye + (h - eye) * t as f32 - 0.5 {
                            clear = false;
                        }
                    }
                    if !clear {
                        break;
                    }
                    let yaw = (-dx).atan2(dz).to_degrees();
                    let pitch = ((h - eye) as f64).atan2(dist).to_degrees();
                    cams.push(format!("{:.0},{:.0},1.7,{:.0},{:.0}", cx, cz, yaw, pitch));
                }
                if cams.len() == 2 {
                    println!("face x {x:.0} z {z:.0} h {h:.0} rise {rise:.0} m: 30 m \"{}\"  80 m \"{}\"", cams[0], cams[1]);
                    found += 1;
                    if found >= 12 {
                        break 'grid;
                    }
                }
            }
        }
    }

    /// Dump the leaf atlas layers used by ground cover (set AUTBOT_DUMP_GROUND).
    #[test]
    #[ignore]
    fn dump_leaf_cards() {
        let Ok(dir) = std::env::var("AUTBOT_DUMP_GROUND") else { return };
        let _ = std::fs::create_dir_all(&dir);
        let layers = crate::vegtex::build_leaves(256);
        let enc = |x: f32| (x.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
        let ids = [8usize, 9, 11, 7];
        let mut img = image::RgbImage::new(256 * ids.len() as u32, 256);
        for (k, &i) in ids.iter().enumerate() {
            let l = &layers[i];
            for y in 0..256 {
                for x in 0..256 {
                    let p = l.a[y * 256 + x];
                    let c = if p[3] > 0.5 { [enc(p[0] * 3.0), enc(p[1] * 3.0), enc(p[2] * 3.0)] } else { [255, 0, 255] };
                    img.put_pixel((k * 256 + x) as u32, (255 - y) as u32, image::Rgb(c));
                }
            }
        }
        for v in [0.3f32, 0.4, 0.47, 0.5, 0.53, 0.6, 0.7] {
            let row: Vec<String> = [0.55f32, 0.6, 0.65, 0.69, 0.74, 0.8].iter().map(|&u| format!("{:.2}", crate::vegtex::sample(&layers[11], u, v).0[3])).collect();
            println!("herb alpha v={v}: {}", row.join(" "));
        }
        let _ = img.save(format!("{dir}/leaf_cards.png"));
    }

}
