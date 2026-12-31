//! Procedural vegetation textures, generated on the CPU at startup.
//!
//! Two texture arrays are produced here, each as a pair of RGBA8 images:
//!
//! * surface array (tileable): bark per species, dead wood, end grain, rock, moss.
//!   A = albedo rgb + height, B = normal.xy + roughness + ambient occlusion.
//! * leaf array (alpha cut-outs): one twig/spray/frond per layer.
//!   A = albedo rgb + signed-distance alpha (0.5 = edge), B = normal.xy + translucency + 1.
//!
//! Bark, broad leaves, needles, ferns and flowers are taken from photo scans built into the executable (plantscan.rs)
//! and laid out by the functions below; the rest is drawn by them.

use crate::noise::{hashf, smoothstep};
use crate::plantscan::{self, LeafSet};
use crate::treegen::Rng;
use glam::{Vec2, Vec3};
use rayon::prelude::*;

pub const SURF_OAK: u32 = 0;
pub const SURF_BIRCH: u32 = 1;
pub const SURF_BEECH: u32 = 2;
pub const SURF_MAPLE: u32 = 3;
pub const SURF_PINE: u32 = 4;
pub const SURF_SPRUCE: u32 = 5;
pub const SURF_DEAD: u32 = 6;
pub const SURF_RINGS: u32 = 7;
pub const SURF_ROCK: u32 = 8;
pub const SURF_MOSS: u32 = 9;
pub const SURF_BEDROCK: u32 = 10; // (ground agent) the terrain's bedded rock, for outcrops
pub const SURF_LITTER: u32 = 11; // (ground agent) the terrain's leaf litter, for drifted heaps
pub const SURF_PALM: u32 = 12; // ringed palm stem (also the fibrous trunk of a tree fern)
pub const SURF_CACTUS: u32 = 13; // waxy green skin, two ribs per repeat with their areoles and spines
pub const SURF_BAMBOO: u32 = 14; // green culm, one node per repeat
pub const SURF_BAOBAB: u32 = 15; // smooth folded pink-grey skin
pub const SURF_KAPOK: u32 = 16; // smooth grey-green skin with thorn bosses
pub const SURF_FIG: u32 = 17; // smooth grey, wrinkled, lenticel rows
pub const SURF_COUNT: u32 = 18;

/// The relief rule: how deep each surface really is, in metres, from the highest point of its height
/// map (alpha of the first texture, 1 = top) down to the lowest (0). Up close the shader traces the
/// height map over this depth (parallax, self-shadow, cavity shade) and the mesher pushes near-trunk
/// vertices in by it; 0 means the surface is drawn flat with its normal map only.
/// `relief_depth()` in shaders/veg.wgsl holds the same numbers (checked by a test).
pub const SURF_RELIEF_M: [f32; SURF_COUNT as usize] = [
    0.030, // oak: ridges and furrows
    0.008, // birch: smooth, but the peeling curls, lenticel lips and cracked scars are real
    0.006, // beech: smooth skin with wrinkles, fissures and branch scars
    0.018, // maple
    0.028, // pine: thick plates, deep furrows
    0.015, // spruce: lifted round scales
    0.006, // dead wood: weathering checks
    0.0,   // cut wood (rings)
    0.040, // rock: boulders (the terrain's rock: groundtex::GROUND_LAYERS)
    0.0,   // moss
    0.0,   // bedrock (outcrops): not yet traced, see the rock branch in veg.wgsl
    0.0,   // litter
    0.016, // palm: stepped internodes with raised leaf-scar lips
    0.0,   // cactus: the ribs are geometry
    0.0,   // bamboo
    0.014, // baobab: folds and pits
    0.018, // kapok: thorn bosses
    0.009, // fig: wrinkles and lenticels
];

/// Normal-map strength that matches a relief depth on a surface that repeats every `tile` metres.
pub fn bump_for(depth_m: f32, tile_m: f32) -> f32 {
    256.0 * depth_m / tile_m
}

pub const LEAF_OAK: u32 = 0;
pub const LEAF_BIRCH: u32 = 1;
pub const LEAF_BEECH: u32 = 2;
pub const LEAF_MAPLE: u32 = 3;
pub const LEAF_PINE: u32 = 4;
pub const LEAF_SPRUCE: u32 = 5;
pub const LEAF_SHRUB: u32 = 6;
pub const LEAF_FERN: u32 = 7;
pub const LEAF_GRASS: u32 = 8;
pub const LEAF_FLOWER_W: u32 = 9;
pub const LEAF_FLOWER_Y: u32 = 10;
pub const LEAF_HERB: u32 = 11;
pub const LEAF_DEADTWIG: u32 = 12;
// single leaves (blade + petiole filling the layer) for the foliage one can walk up to
pub const LEAF_OAK1: u32 = 13;
pub const LEAF_BIRCH1: u32 = 14;
pub const LEAF_BEECH1: u32 = 15;
pub const LEAF_MAPLE1: u32 = 16;
pub const LEAF_SHRUB1: u32 = 17;
pub const LEAF_SPRUCE1: u32 = 18;
pub const LEAF_FIR: u32 = 19;
pub const LEAF_LARCH: u32 = 20;
/// a feather-palm frond for a strip `PALM_FROND_ASPECT` times as wide as long
pub const LEAF_PALM: u32 = 21;
pub const LEAF_FAN: u32 = 22;
pub const LEAF_ACACIA: u32 = 23;
pub const LEAF_BAMBOO: u32 = 24;
pub const LEAF_HEATHER: u32 = 25;
pub const LEAF_WILLOW: u32 = 26;
pub const LEAF_YUCCA: u32 = 27;
/// a banana blade for a strip `BANANA_ASPECT` times as wide as long
pub const LEAF_BANANA: u32 = 28;
pub const LEAF_COUNT: u32 = 29;
pub const BANANA_ASPECT: f32 = 0.30;
pub const PALM_FROND_ASPECT: f32 = 0.36;
/// Needle foliage: no roll on the cards, a firmer cut-out and little light through (the same list is in veg.wgsl).
pub fn is_needle(layer: u32) -> bool {
    matches!(layer, LEAF_PINE | LEAF_SPRUCE | LEAF_SPRUCE1 | LEAF_FIR | LEAF_LARCH)
}

/// The single-leaf layer that belongs to a twig-cluster layer, with the length of one
/// leaf (blade and petiole) as a fraction of the cluster card.
pub fn single_leaf_of(cluster: u32) -> Option<(u32, f32)> {
    match cluster {
        LEAF_OAK => Some((LEAF_OAK1, 0.145 * BOUGH)),
        LEAF_BIRCH => Some((LEAF_BIRCH1, 0.135 * BOUGH)),
        LEAF_BEECH => Some((LEAF_BEECH1, 0.155 * BOUGH)),
        LEAF_MAPLE => Some((LEAF_MAPLE1, 0.21 * BOUGH)),
        LEAF_SHRUB => Some((LEAF_SHRUB1, 0.30)),
        _ => None,
    }
}

/// One float image pair. `b` is stored already encoded to 0..1.
#[derive(Clone)]
pub struct Layer {
    pub n: usize,
    pub a: Vec<[f32; 4]>,
    pub b: Vec<[f32; 4]>,
}

/// A packed texture array with full mip chains, ready for upload
/// (layer-major: layer 0 mip 0, layer 0 mip 1, ..., layer 1 mip 0, ...).
pub struct TexArray {
    pub size: u32,
    pub layers: u32,
    pub mips: u32,
    pub a: Vec<u8>,
    pub b: Vec<u8>,
}

fn srgb_lut() -> Vec<u8> {
    (0..4096)
        .map(|i| {
            let x = i as f32 / 4095.0;
            let s = if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
            (s.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
        })
        .collect()
}

/// Edge length of the bark/rock/moss layers and of the leaf cut-outs.
pub const SURF_SIZE: usize = 1024;
pub const LEAF_SIZE: usize = 1024;

/// Fraction of texels that pass the 0.5 cut-out test.
pub fn coverage(a: &[[f32; 4]]) -> f32 {
    a.iter().filter(|p| p[3] > 0.5).count() as f32 / a.len().max(1) as f32
}

/// Rescale the alpha of a minified cut-out so the same fraction of texels passes
/// the 0.5 test as in the full-resolution image. Averaging alone thins fine shapes
/// (needles, petioles) away and fattens dense ones into blobs.
pub fn preserve_coverage(a: &mut [[f32; 4]], target: f32) {
    if target <= 0.0 || target >= 1.0 {
        return;
    }
    let (mut lo, mut hi) = (0.25f32, 8.0f32);
    for _ in 0..14 {
        let s = (lo * hi).sqrt();
        let c = a.iter().filter(|p| p[3] * s > 0.5).count() as f32 / a.len() as f32;
        if c < target { lo = s } else { hi = s }
    }
    let s = (lo * hi).sqrt();
    for p in a.iter_mut() {
        p[3] = (p[3] * s).min(1.0);
    }
}

/// Leaf mips from this level on hold the share of the texel that leaves cover instead of the distance to their
/// rim: a leaf is a few texels wide there, and an averaged distance runs a whole spray together into one lobed
/// plate. veg.wgsl (`leaf_cover`) reads them so.
pub const COVER_MIP: u32 = 3;

/// Where a cut-out covers its image: 1 or 0 for every pixel.
pub fn cutout_mask(a: &[[f32; 4]]) -> Vec<f32> {
    a.iter().map(|p| if p[3] > 0.5 { 1.0 } else { 0.0 }).collect()
}

/// The next smaller mip (`level`) of a cut-out of `n` x `n` pixels, with the mask of what it covers: colours are those
/// of the leaves alone, alpha is their averaged distance field with the coverage `cov` kept, and from `COVER_MIP` on
/// the covered share itself.
#[allow(clippy::type_complexity)]
pub fn shrink_cutout(a: &[[f32; 4]], b: &[[f32; 4]], mask: &[f32], n: usize, level: u32, cov: f32) -> (Vec<[f32; 4]>, Vec<[f32; 4]>, Vec<f32>) {
    let h = n / 2;
    let (mut oa, mut ob, mut om) = (vec![[0.0f32; 4]; h * h], vec![[0.0f32; 4]; h * h], vec![0.0f32; h * h]);
    for y in 0..h {
        for x in 0..h {
            let q = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| (y * 2 + dy) * n + x * 2 + dx);
            let sum: f32 = q.iter().map(|&i| mask[i]).sum();
            let o = y * h + x;
            let w = q.map(|i| if sum > 0.0 { mask[i] / sum } else { 0.25 });
            for (&i, w) in q.iter().zip(w) {
                for c in 0..3 {
                    oa[o][c] += a[i][c] * w;
                }
                oa[o][3] += a[i][3] * 0.25;
                for c in 0..4 {
                    ob[o][c] += b[i][c] * w;
                }
            }
            om[o] = sum * 0.25;
        }
    }
    if level >= COVER_MIP {
        oa.iter_mut().zip(&om).for_each(|(p, m)| p[3] = *m);
    } else {
        preserve_coverage(&mut oa, cov);
    }
    (oa, ob, om)
}

/// Pack square layers of equal size into a mip-mapped array.
pub fn pack(layers: &[Layer], max_mips: u32) -> TexArray {
    pack_impl(layers, max_mips, false)
}

/// As `pack`, for alpha cut-outs whose alpha is a distance field: every mip keeps the coverage of the full image,
/// the small ones (`COVER_MIP`) as the coverage itself, and the colour is that of the leaves, not of the gaps.
pub fn pack_cutout(layers: &[Layer], max_mips: u32) -> TexArray {
    pack_impl(layers, max_mips, true)
}

/// As `pack`, for impostor atlases: a crown is lace at arm's length and a solid mass from a kilometre, because
/// its depth closes the gaps the eye can no longer tell apart. Each mip therefore takes its alpha half from
/// the mean and half from the fullest of the four texels it replaces: the first level is the mesh as it is,
/// and by the time a tree is a dozen pixels tall its crown is closed (seen from the side or from above).
pub fn pack_impostor(layers: &[Layer], max_mips: u32) -> TexArray {
    pack_mode(layers, max_mips, false, true)
}

fn pack_impl(layers: &[Layer], max_mips: u32, cutout: bool) -> TexArray {
    pack_mode(layers, max_mips, cutout, false)
}

fn pack_mode(layers: &[Layer], max_mips: u32, cutout: bool, close: bool) -> TexArray {
    let n = layers[0].n;
    let full = (n as f32).log2() as u32 + 1;
    let mips = full.min(max_mips).max(1);
    let lut = srgb_lut();
    let packed: Vec<(Vec<u8>, Vec<u8>)> = layers
        .par_iter()
        .map(|l| {
            let (mut a, mut b, mut m) = (l.a.clone(), l.b.clone(), l.n);
            let cov = if cutout { coverage(&a) } else { 0.0 };
            let mut mask = if cutout { cutout_mask(&a) } else { vec![] };
            let (mut oa, mut ob) = (Vec::with_capacity(n * n * 6), Vec::with_capacity(n * n * 6));
            for level in 0..mips {
                for p in &a {
                    for c in 0..3 {
                        oa.push(lut[(p[c].clamp(0.0, 1.0) * 4095.0) as usize]);
                    }
                    oa.push((p[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                }
                for p in &b {
                    for c in 0..4 {
                        ob.push((p[c].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                    }
                }
                if level + 1 < mips {
                    let h = m / 2;
                    let down = |src: &Vec<[f32; 4]>, close: bool| -> Vec<[f32; 4]> {
                        let mut out = vec![[0.0; 4]; h * h];
                        for y in 0..h {
                            for x in 0..h {
                                let mut s = [0.0f32; 4];
                                let mut top = 0.0f32;
                                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                                    let p = src[(y * 2 + dy) * m + x * 2 + dx];
                                    for c in 0..4 {
                                        s[c] += p[c] * 0.25;
                                    }
                                    top = top.max(p[3]);
                                }
                                if close {
                                    s[3] = 0.5 * (s[3] + top);
                                }
                                out[y * h + x] = s;
                            }
                        }
                        out
                    };
                    if cutout {
                        (a, b, mask) = shrink_cutout(&a, &b, &mask, m, level + 1, cov);
                    } else {
                        a = down(&a, close);
                        b = down(&b, false);
                    }
                    m = h;
                }
            }
            (oa, ob)
        })
        .collect();
    let mut a = vec![];
    let mut b = vec![];
    for (pa, pb) in packed {
        a.extend_from_slice(&pa);
        b.extend_from_slice(&pb);
    }
    TexArray { size: n as u32, layers: layers.len() as u32, mips, a, b }
}

// ------------------------------------------------------------ tileable noise

fn pvn(x: f32, y: f32, px: i32, py: i32, s: u32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (fx, fy) = (x - xi, y - yi);
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let w = |i: i32, j: i32| hashf((xi as i32 + i).rem_euclid(px), (yi as i32 + j).rem_euclid(py), s);
    let (a, b, c, d) = (w(0, 0), w(1, 0), w(0, 1), w(1, 1));
    (a + (b - a) * ux + (c - a) * uy + (a - b - c + d) * ux * uy) * 2.0 - 1.0
}

/// Periodic fBm over the unit square, roughly [-1, 1]. `fx`/`fy` = base lattice cells.
pub fn pfbm(u: f32, v: f32, fx: i32, fy: i32, oct: u32, s: u32) -> f32 {
    let (mut amp, mut sum, mut norm) = (0.5, 0.0, 0.0);
    let (mut px, mut py) = (fx, fy);
    for o in 0..oct {
        sum += amp * pvn(u * px as f32, v * py as f32, px, py, s.wrapping_add(o * 17));
        norm += amp;
        amp *= 0.5;
        px *= 2;
        py *= 2;
    }
    sum / norm
}

/// Periodic cellular noise: (nearest distance, second nearest, cell id 0..1).
pub fn pworley(u: f32, v: f32, fx: i32, fy: i32, s: u32) -> (f32, f32, f32) {
    let (x, y) = (u * fx as f32, v * fy as f32);
    let (xi, yi) = (x.floor() as i32, y.floor() as i32);
    let (mut f1, mut f2, mut id) = (9.0f32, 9.0f32, 0.0);
    for j in -1..=1 {
        for i in -1..=1 {
            let (cx, cy) = ((xi + i).rem_euclid(fx), (yi + j).rem_euclid(fy));
            let jx = hashf(cx, cy, s);
            let jy = hashf(cx, cy, s ^ 0x9e37);
            let d = Vec2::new((xi + i) as f32 + 0.15 + jx * 0.7 - x, (yi + j) as f32 + 0.15 + jy * 0.7 - y).length();
            if d < f1 {
                f2 = f1;
                f1 = d;
                id = hashf(cx, cy, s ^ 0x51f1);
            } else if d < f2 {
                f2 = d;
            }
        }
    }
    (f1, f2, id)
}

fn mix3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

/// Build a tileable surface layer from a per-texel function returning
/// (albedo, height 0..1, roughness). Normals and AO are derived from height.
pub fn surface<F: Fn(f32, f32) -> (Vec3, f32, f32) + Sync>(n: usize, bump: f32, f: F) -> Layer {
    let texels: Vec<(Vec3, f32, f32)> = (0..n * n)
        .into_par_iter()
        .map(|i| f((i % n) as f32 / n as f32, (i / n) as f32 / n as f32))
        .collect();
    let h: Vec<f32> = texels.iter().map(|t| t.1).collect();
    finish_surface(n, bump, &texels.iter().map(|t| t.0).collect::<Vec<_>>(), &h, &texels.iter().map(|t| t.2).collect::<Vec<_>>(), None)
}

/// Shared tail for tileable layers: normal from height (plus an optional
/// per-texel detail normal), cavity AO from a blurred height.
pub fn finish_surface(n: usize, bump: f32, col: &[Vec3], h: &[f32], rough: &[f32], detail: Option<&[Vec2]>) -> Layer {
    let at = |x: i32, y: i32| h[(y.rem_euclid(n as i32) as usize) * n + x.rem_euclid(n as i32) as usize];
    // separable box blur of the height for cavity AO
    let r = (n / 96).max(2) as i32;
    let mut tmp = vec![0.0f32; n * n];
    tmp.par_chunks_mut(n).enumerate().for_each(|(y, row)| {
        for x in 0..n {
            let mut s = 0.0;
            for k in -r..=r {
                s += at(x as i32 + k, y as i32);
            }
            row[x] = s / (2 * r + 1) as f32;
        }
    });
    let mut blur = vec![0.0f32; n * n];
    blur.par_chunks_mut(n).enumerate().for_each(|(y, row)| {
        for x in 0..n {
            let mut s = 0.0;
            for k in -r..=r {
                s += tmp[((y as i32 + k).rem_euclid(n as i32) as usize) * n + x];
            }
            row[x] = s / (2 * r + 1) as f32;
        }
    });
    let scale = bump * n as f32 / 512.0;
    let mut a = vec![[0.0f32; 4]; n * n];
    let mut b = vec![[0.0f32; 4]; n * n];
    a.par_iter_mut().zip(b.par_iter_mut()).enumerate().for_each(|(i, (pa, pb))| {
        let (x, y) = ((i % n) as i32, (i / n) as i32);
        let dx = (at(x + 1, y) - at(x - 1, y)) * scale;
        let dy = (at(x, y + 1) - at(x, y - 1)) * scale;
        let mut nv = Vec3::new(-dx, -dy, 1.0);
        if let Some(d) = detail {
            nv += Vec3::new(d[i].x, d[i].y, 0.0);
        }
        let nv = nv.normalize();
        let ao = (1.0 - (blur[i] - h[i]).max(0.0) * 2.2).clamp(0.25, 1.0);
        *pa = [col[i].x, col[i].y, col[i].z, h[i].clamp(0.0, 1.0)];
        *pb = [nv.x * 0.5 + 0.5, nv.y * 0.5 + 0.5, rough[i], ao];
    });
    Layer { n, a, b }
}

// --------------------------------------------------------------------- bark

/// As `pworley`, also returning the vector from the sample to the nearest feature point (lattice units).
pub fn pworley_v(u: f32, v: f32, fx: i32, fy: i32, s: u32) -> (f32, f32, f32, Vec2) {
    let (x, y) = (u * fx as f32, v * fy as f32);
    let (xi, yi) = (x.floor() as i32, y.floor() as i32);
    let (mut f1, mut f2, mut id, mut off) = (9.0f32, 9.0f32, 0.0, Vec2::ZERO);
    for j in -1..=1 {
        for i in -1..=1 {
            let (cx, cy) = ((xi + i).rem_euclid(fx), (yi + j).rem_euclid(fy));
            let jx = hashf(cx, cy, s);
            let jy = hashf(cx, cy, s ^ 0x9e37);
            let o = Vec2::new((xi + i) as f32 + 0.12 + jx * 0.76 - x, (yi + j) as f32 + 0.12 + jy * 0.76 - y);
            let d = o.length();
            if d < f1 {
                f2 = f1;
                f1 = d;
                off = o;
                id = hashf(cx, cy, s ^ 0x51f1);
            } else if d < f2 {
                f2 = d;
            }
        }
    }
    (f1, f2, id, off)
}

/// One texel of a bark layer: (albedo, height 0..1, roughness). The trunk mesher
/// samples the same function to displace the near trunk, so geometry and texture agree.
pub fn bark_texel(layer: u32, u: f32, v: f32) -> (Vec3, f32, f32) {
    let (u, v) = (u.rem_euclid(1.0), v.rem_euclid(1.0));
    plantscan::bark(layer).map_or((Vec3::splat(0.15), 0.5, 0.9), |b| b.at(u, v))
}

/// Baobab: smooth, slightly glossy pink-grey skin drawn into broad vertical folds, with shallow pits
/// and healed scars; no furrows and no scales.
fn baobab_texel(u: f32, v: f32) -> (Vec3, f32, f32) {
    let fold = pfbm(u + pfbm(u, v, 3, 3, 2, 301) * 0.05, v, 7, 2, 3, 302);
    let fold2 = pfbm(u, v, 17, 3, 2, 303);
    let dimple = pfbm(u, v, 14, 12, 3, 304);
    let fine = pfbm(u, v, 120, 90, 2, 305);
    let (p1, _, pid) = pworley(u, v, 9, 8, 306);
    let pit = (1.0 - smoothstep(0.05, 0.22, p1)) * smoothstep(0.55, 0.7, pid);
    let rimp = ((1.0 - smoothstep(0.22, 0.34, p1)) * smoothstep(0.55, 0.7, pid) - pit).max(0.0);
    // faint horizontal growth creases
    let crease = 1.0 - smoothstep(0.0, 0.10, pfbm(u, v, 3, 40, 2, 307).abs());
    let h = (0.62 + fold * 0.26 + fold2 * 0.08 + dimple * 0.05 + fine * 0.02 - pit * 0.30 + rimp * 0.08 - crease * 0.05).clamp(0.0, 1.0);
    let mott = pfbm(u, v, 4, 4, 4, 308) * 0.5 + 0.5;
    let mut c = mix3(Vec3::new(0.158, 0.134, 0.116), Vec3::new(0.222, 0.192, 0.168), mott);
    c = mix3(c, Vec3::new(0.19, 0.14, 0.105), smoothstep(0.5, 0.85, pfbm(u, v, 6, 5, 3, 309) * 0.5 + 0.5) * 0.35);
    c *= (0.93 + 0.10 * fine + 0.06 * fold) * (1.0 - pit * 0.35) * (1.0 - crease * 0.08);
    (c, h, 0.62 + 0.2 * pit)
}

/// Young kapok: smooth grey-green skin studded with stout conical thorns, each on a corky boss.
fn kapok_texel(u: f32, v: f32) -> (Vec3, f32, f32) {
    let (f1, _, id, _) = pworley_v(u + pfbm(u, v, 5, 5, 2, 321) * 0.03, v, 9, 8, 322);
    let has = smoothstep(0.42, 0.50, id);
    let size = 0.20 + 0.16 * id;
    let cone = (1.0 - f1 / size).max(0.0) * has;
    let boss = smoothstep(0.0, 0.5, cone);
    let fine = pfbm(u, v, 130, 60, 2, 323);
    let streak = pfbm(u, v, 60, 4, 3, 324);
    let swell = pfbm(u, v, 3, 3, 3, 325);
    let crease = 1.0 - smoothstep(0.0, 0.08, pfbm(u, v, 3, 30, 2, 326).abs());
    let h = (0.22 + swell * 0.07 + fine * 0.02 + streak * 0.02 - crease * 0.04 + 0.16 * boss + 0.56 * cone.powf(1.6)).clamp(0.0, 1.0);
    let mott = pfbm(u, v, 4, 4, 4, 327) * 0.5 + 0.5;
    let mut c = mix3(Vec3::new(0.142, 0.143, 0.112), Vec3::new(0.205, 0.196, 0.166), mott) * (0.92 + 0.10 * fine + 0.08 * streak);
    c = mix3(c, Vec3::new(0.150, 0.120, 0.095), boss * 0.7);
    c = mix3(c, Vec3::new(0.085, 0.065, 0.050), smoothstep(0.6, 0.95, cone));
    (c, h, 0.66 + 0.2 * boss)
}

/// Cactus skin for ribbed stems and for pads. Two ribs to a repeat (crests at u = 0.25 and 0.75), the
/// areoles of neighbouring ribs staggered; each areole a felted cushion with a star of spines.
fn cactus_texel(u: f32, v: f32) -> (Vec3, f32, f32) {
    let ru = u * 2.0;
    let k = ru.floor();
    let fu = ru - k;
    let crest = 1.0 - (fu - 0.5).abs() * 2.0;
    let vv = v * 4.0 + k * 0.5;
    let row = vv.floor();
    let fv = vv - row;
    let (du, dv) = ((fu - 0.5) / 2.0, (fv - 0.5) / 4.0);
    let d = (du * du + dv * dv).sqrt();
    let areole = 1.0 - smoothstep(0.012, 0.022, d);
    let ang = dv.atan2(du);
    let turn = hashf(k as i32, row.rem_euclid(4.0) as i32, 311) * 6.28;
    let star = (ang * 3.5 + turn).cos().abs().powf(30.0) * (1.0 - smoothstep(0.055, 0.105, d)) * smoothstep(0.008, 0.02, d);
    let central = (1.0 - smoothstep(0.0, 0.004, (du - dv * 0.3).abs())) * (1.0 - smoothstep(0.0, 0.07, d)) * if dv < 0.0 { 1.0 } else { 0.0 };
    let spine = star.max(central);
    let big = pfbm(u, v, 3, 3, 3, 301) * 0.5 + 0.5;
    let fine = pfbm(u, v, 90, 90, 2, 302);
    let streak = pfbm(u, v, 40, 3, 2, 303);
    let mut c = mix3(Vec3::new(0.060, 0.105, 0.048), Vec3::new(0.095, 0.150, 0.062), (0.25 + 0.55 * crest + 0.3 * big).clamp(0.0, 1.0));
    c *= 0.92 + 0.10 * fine + 0.08 * streak;
    // old skin corks over in brown patches
    let cork = smoothstep(0.66, 0.84, big + 0.25 * pfbm(u, v, 17, 17, 2, 304));
    c = mix3(c, Vec3::new(0.17, 0.135, 0.085) * (0.85 + 0.3 * fine), cork * 0.55);
    c = mix3(c, Vec3::new(0.40, 0.36, 0.27), areole * 0.9);
    c = mix3(c, Vec3::new(0.50, 0.45, 0.34), spine * 0.85);
    let h = (0.40 + 0.22 * crest + areole * 0.30 + spine * 0.22 + fine * 0.03 - cork * 0.04).clamp(0.0, 1.0);
    (c, h, (0.46 + 0.4 * areole + 0.3 * cork + 0.25 * spine).min(0.95))
}

/// Bamboo culm: one node per repeat (near v = 0.05) with its sheath scar, a ring of pale wax bloom
/// below it, and long faint streaks.
fn bamboo_texel(u: f32, v: f32) -> (Vec3, f32, f32) {
    let wob = pfbm(u, v, 3, 1, 2, 401) * 0.006;
    let dn = v - 0.05 + wob;
    let ring = 1.0 - smoothstep(0.0, 0.007, dn.abs());
    let swell = (-(dn / 0.022) * (dn / 0.022)).exp();
    let bloom = smoothstep(-0.075, -0.012, dn) * (1.0 - smoothstep(-0.012, -0.004, dn));
    let streak = pfbm(u, v, 64, 1, 3, 402);
    let tone = pfbm(u, v, 2, 2, 3, 403) * 0.5 + 0.5;
    let spot = smoothstep(0.62, 0.80, pfbm(u, v, 9, 6, 3, 404) * 0.5 + 0.5 + 0.2 * swell);
    let mut c = mix3(Vec3::new(0.070, 0.135, 0.030), Vec3::new(0.150, 0.185, 0.045), (tone * 0.8 + 0.25 * (v - 0.5)).clamp(0.0, 1.0));
    c *= 0.92 + 0.10 * streak;
    c = mix3(c, Vec3::new(0.25, 0.29, 0.21), bloom * 0.6);
    c = mix3(c, Vec3::new(0.10, 0.085, 0.045), spot * 0.45);
    c = mix3(c, Vec3::new(0.045, 0.038, 0.022), ring * 0.85);
    let h = (0.45 + 0.45 * swell - ring * 0.30 + streak * 0.03).clamp(0.0, 1.0);
    (c, h, (0.34 + 0.4 * bloom + 0.3 * spot + 0.3 * ring).min(0.9))
}

fn bark_dead(n: usize) -> Layer {
    surface(n, 5.0, |u, v| {
        let warp = pfbm(u, v, 3, 2, 3, 81) * 0.025;
        let grain = pfbm(u + warp, v, 44, 2, 4, 82);
        let cw = ((u * 7.0 + pfbm(u, v, 2, 3, 3, 83) * 1.3).fract() - 0.5).abs() * 2.0;
        let crack = (1.0 - smoothstep(0.0, 0.07, cw)) * smoothstep(-0.1, 0.25, pfbm(u, v, 3, 2, 3, 85));
        let stain = pfbm(u, v, 3, 3, 3, 84);
        let mut c = Vec3::new(0.34, 0.32, 0.29) * (0.78 + 0.3 * grain);
        c = mix3(c, Vec3::new(0.20, 0.15, 0.11), smoothstep(0.1, 0.6, stain) * 0.55);
        c = mix3(c, Vec3::new(0.05, 0.04, 0.035), crack);
        let h = (0.55 + grain * 0.22 - crack * 0.5).clamp(0.0, 1.0);
        (c, h, 0.85)
    })
}

fn wood_rings(n: usize) -> Layer {
    surface(n, 3.0, |u, v| {
        let p = Vec2::new(u - 0.5, v - 0.5);
        let wob = pfbm(u, v, 3, 3, 3, 91) * 0.03;
        let r = p.length() + wob;
        let ang = p.y.atan2(p.x);
        let ring = (r * 150.0 + pfbm(u, v, 5, 5, 2, 92) * 3.0).sin() * 0.5 + 0.5;
        let mut c = mix3(Vec3::new(0.42, 0.30, 0.17), Vec3::new(0.27, 0.17, 0.09), ring * 0.7);
        c = mix3(c, Vec3::new(0.22, 0.13, 0.07), 1.0 - smoothstep(0.0, 0.2, r)); // heartwood
        let ray = ((ang * 9.0 + pfbm(u, v, 4, 4, 2, 93) * 2.0).sin().abs()).powf(40.0) * smoothstep(0.08, 0.3, r);
        c = mix3(c, Vec3::new(0.05, 0.035, 0.025), ray * 0.9);
        let weather = pfbm(u, v, 6, 6, 3, 94) * 0.5 + 0.5;
        c = mix3(c, Vec3::new(0.30, 0.29, 0.27), weather * 0.45);
        let bark = smoothstep(0.44, 0.47, r);
        c = mix3(c, Vec3::new(0.08, 0.06, 0.045), bark);
        (c, (0.5 + ring * 0.12 - ray * 0.4).clamp(0.0, 1.0), 0.8)
    })
}

pub fn build_surfaces(n: usize) -> Vec<Layer> {
    let bark = move |layer: u32, bump: f32| -> Box<dyn Fn() -> Layer + Send + Sync> { Box::new(move || surface(n, bump, move |u, v| bark_texel(layer, u, v))) };
    let scan = move |name: &'static str, tone: [f32; 3]| -> Box<dyn Fn() -> Layer + Send + Sync> {
        Box::new(move || {
            let mut s = crate::scans::load("ground", name, Some(n as u32)).unwrap_or_else(|| panic!("the scan ground/{name} is missing"));
            s.recolour(tone);
            let mut l = s.layer();
            l.b.iter_mut().for_each(|p| p[2] = 0.7 + 0.3 * p[2]);
            l
        })
    };
    let jobs: Vec<Box<dyn Fn() -> Layer + Send + Sync>> = vec![
        bark(SURF_OAK, bump_for(SURF_RELIEF_M[SURF_OAK as usize], 0.9)),
        bark(SURF_BIRCH, 2.6),
        bark(SURF_BEECH, 2.6),
        bark(SURF_MAPLE, bump_for(SURF_RELIEF_M[SURF_MAPLE as usize], 1.1)),
        bark(SURF_PINE, bump_for(SURF_RELIEF_M[SURF_PINE as usize], 1.3)),
        bark(SURF_SPRUCE, bump_for(SURF_RELIEF_M[SURF_SPRUCE as usize], 0.7)),
        Box::new(move || bark_dead(n)),
        Box::new(move || wood_rings(n)),
        // (photo scans, the ones the ground is laid with: a boulder is a piece of the rock it lies on)
        scan("granite", [0.193, 0.185, 0.172]),
        scan("moss", [0.064, 0.101, 0.024]),
        scan("limestone", [0.197, 0.187, 0.171]),
        scan("litter", [0.112, 0.075, 0.047]),
        Box::new(move || surface(n, bump_for(SURF_RELIEF_M[SURF_PALM as usize], 0.5), |u, v| bark_texel(SURF_PALM, u, v))),
        Box::new(move || surface(n, 6.0, cactus_texel)),
        Box::new(move || surface(n, 3.0, bamboo_texel)),
        Box::new(move || surface(n, bump_for(SURF_RELIEF_M[SURF_BAOBAB as usize], 1.2), baobab_texel)),
        Box::new(move || surface(n, bump_for(SURF_RELIEF_M[SURF_KAPOK as usize], 1.1), kapok_texel)),
        Box::new(move || surface(n, bump_for(SURF_RELIEF_M[SURF_FIG as usize], 1.0), |u, v| bark_texel(SURF_FIG, u, v))),
    ];
    let mut layers: Vec<Layer> = jobs.par_iter().map(|j| j()).collect();
    // Dead wood is painted brighter than its reflectance; the bark layers are authored as albedo.
    for p in layers[SURF_DEAD as usize].a.iter_mut() {
        p[0] *= 0.42;
        p[1] *= 0.42;
        p[2] *= 0.42;
    }
    layers
}

// --------------------------------------------------------------- cut-outs

#[derive(Clone, Copy, PartialEq)]
pub enum LeafKind {
    Oak,
    Birch,
    Beech,
    Maple,
    Ovate,
    Lance,
    /// as slender, and limp: it bows over towards the tip of its twig (willow)
    Limp,
    Pinna,
}

#[derive(Clone, Copy)]
pub struct LeafStyle {
    pub kind: LeafKind,
    pub col: Vec3,
    pub vein: Vec3,
    pub fold: f32,
    pub veins: f32,
    /// photographed leaves of this kind, in place of a drawn one: `col` is then the mean colour they are brought to
    pub photo: Option<LeafSet>,
}

/// A raster canvas for stamping leaves and twigs. `sd` is the signed distance
/// to the nearest shape edge in pixels (positive inside).
pub struct Canvas {
    pub n: usize,
    pub wrap: bool,
    pub col: Vec<Vec3>,
    pub sd: Vec<f32>,
    pub nrm: Vec<Vec2>,
    pub tr: Vec<f32>,
    pub hgt: Vec<f32>,
    /// photographed leaves are drawn slimmer and bowed (`LeafKind::Limp`)
    limp: bool,
}

impl Canvas {
    pub fn new(n: usize, wrap: bool) -> Self {
        Canvas { n, wrap, col: vec![Vec3::ZERO; n * n], sd: vec![-1e3; n * n], nrm: vec![Vec2::ZERO; n * n], tr: vec![0.0; n * n], hgt: vec![0.0; n * n], limp: false }
    }

    #[inline]
    fn plot(&mut self, x: i32, y: i32, d: f32, col: Vec3, nrm: Vec2, tr: f32, h: f32) {
        let n = self.n as i32;
        let (x, y) = if self.wrap {
            (x.rem_euclid(n), y.rem_euclid(n))
        } else {
            if x < 0 || y < 0 || x >= n || y >= n {
                return;
            }
            (x, y)
        };
        let i = (y * n + x) as usize;
        if d > 0.0 {
            // soft edge blend so shapes anti-alias against what is below
            let k = d.min(1.0);
            self.col[i] = if self.sd[i] > 0.0 { self.col[i].lerp(col, k) } else { col };
            self.nrm[i] = nrm;
            self.tr[i] = tr;
            self.hgt[i] = self.hgt[i] + (h - self.hgt[i]) * k;
            self.sd[i] = self.sd[i].max(d);
        } else if d > self.sd[i] {
            if self.sd[i] <= 0.0 {
                self.col[i] = col; // colour bleed outside the silhouette (clean mips)
                self.tr[i] = tr;
            }
            self.sd[i] = d;
        }
    }

    /// Tapered capsule from `a` to `b` (pixels).
    pub fn seg(&mut self, a: Vec2, b: Vec2, ra: f32, rb: f32, ca: Vec3, cb: Vec3, tr: f32, h: f32) {
        let pad = ra.max(rb) + 6.0;
        let lo = a.min(b) - Vec2::splat(pad);
        let hi = a.max(b) + Vec2::splat(pad);
        let ab = b - a;
        let l2 = ab.length_squared().max(1e-6);
        for y in lo.y.floor() as i32..=hi.y.ceil() as i32 {
            for x in lo.x.floor() as i32..=hi.x.ceil() as i32 {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let t = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
                let q = a + ab * t;
                let r = ra + (rb - ra) * t;
                let off = p - q;
                let dist = off.length();
                let d = r - dist;
                if d < -6.0 {
                    continue;
                }
                let round = (dist / r.max(0.3)).min(1.0);
                let nrm = off / dist.max(1e-3) * round * 0.75;
                let c = ca.lerp(cb, t) * (1.0 - 0.3 * round * round);
                self.plot(x, y, d, c, nrm, tr, h + (1.0 - round * round) * r * 0.01);
            }
        }
    }

    /// One photographed leaf or twig: `base` at its foot, pointing along `ang`, `len` pixels long from foot to tip, on a
    /// canvas whose x is drawn out `wide` times. `mean` is the colour the photographs are brought to. What lies under it
    /// is shaded by it, close along its rim, as leaves lying over each other do.
    #[allow(clippy::too_many_arguments)]
    pub fn photo(&mut self, set: LeafSet, base: Vec2, ang: f32, len: f32, wide: f32, mean: Vec3, tint: Vec3, fold: f32, seed: u32) {
        let src = plantscan::leaves(set);
        let grade = src.grade(mean) * tint;
        let pick = (hashf(seed as i32, 21, 77) * src.count as f32) as usize;
        let flip = if hashf(seed as i32, 23, 77) > 0.5 { 1.0 } else { -1.0 };
        let (s, c) = ang.sin_cos();
        let (ax, ay) = (Vec2::new(c, s), Vec2::new(-s, c) * flip);
        let mid = ax * len * 0.5;
        let (ex, ey) = ((ax.x.abs() * 0.5 + ay.x.abs() * 0.5) * len + 8.0, (ax.y.abs() * 0.5 + ay.y.abs() * 0.5) * len + 8.0);
        let tilt = if len <= self.n as f32 * 0.45 { Vec2::new(hashf(seed as i32, 11, 77) - 0.5, hashf(seed as i32, 13, 77) - 0.5) * 1.1 } else { Vec2::ZERO };
        let e = (1.0 / len).max(0.004);
        // (the scanned willow is a broad-leaved one: a weeping willow's leaf is ten times as long as it is wide)
        let slim = if self.limp { 0.68 } else { 1.0 };
        // (and it is limp: it bows over towards the tip of its twig, which hangs, each leaf by its own amount)
        let bow = if self.limp { ay.y * (0.12 + 0.42 * hashf(seed as i32, 25, 77)) } else { 0.0 };
        let (ex, ey) = (ex + bow.abs() * len, ey + bow.abs() * len);
        // (caterpillars and wind: some limp leaves have lost their tip, some a bite of their edge)
        let torn = hashf(seed as i32, 43, 77);
        let tip = if self.limp && torn < 0.14 { 0.45 + 2.5 * torn } else { 9.0 };
        let bite = if self.limp && torn > 0.86 { Some((0.35 + 2.5 * (torn - 0.86), if torn > 0.93 { 0.09 } else { -0.09 })) } else { None };
        for py in (base.y + mid.y - ey).floor() as i32..=(base.y + mid.y + ey).ceil() as i32 {
            for px in (base.x + (mid.x - ex) * wide).floor() as i32..=(base.x + (mid.x + ex) * wide).ceil() as i32 {
                let p = Vec2::new((px as f32 + 0.5 - base.x) / wide, py as f32 + 0.5 - base.y);
                let x = p.dot(ax) / len;
                let y = (p.dot(ay) / len - bow * x * x.abs()) / slim;
                let Some(t) = src.at(pick, x, y, len) else { continue };
                let mut d = t.dist * len * slim;
                if tip < 2.0 {
                    d = d.min((tip + 0.022 * (y * 95.0).sin() - x) * len);
                }
                if let Some((bx, by)) = bite {
                    d = d.min((Vec2::new((x - bx) * 0.7, y - by).length() - 0.062) * len);
                }
                if d < -6.0 {
                    continue;
                }
                if d < 0.0 {
                    self.shade_under(px, py, 1.0 - 0.38 * (1.0 + d / 6.0));
                }
                // the relief of the scan, a leaf's fold along its midrib and its gentle arch
                let h = |x: f32, y: f32| src.at(pick, x, y, len).map_or(t.height, |q| q.height);
                let (gx, gy) = if d > 0.0 { ((h(x + e, y) - h(x - e, y)) / (2.0 * e), (h(x, y + e) - h(x, y - e)) / (2.0 * e)) } else { (0.0, 0.0) };
                let nl = Vec2::new(-gx * 0.018, -gy * 0.018 + y.signum() * fold * 0.6 + y * 0.35);
                let nl = nl * (0.8 / nl.length().max(0.8));
                let nrm = ax * nl.x + ay * nl.y + tilt;
                let nrm = nrm * (0.88 / nrm.length().max(0.88));
                self.plot(px, py, d, t.col * grade, nrm, t.through, 0.004);
            }
        }
    }

    /// Darken what is already drawn at a pixel.
    fn shade_under(&mut self, x: i32, y: i32, k: f32) {
        let n = self.n as i32;
        if x >= 0 && y >= 0 && x < n && y < n {
            let i = (y * n + x) as usize;
            if self.sd[i] > 0.0 {
                self.col[i] *= k;
            }
        }
    }

    /// One leaf: `base` at the petiole end, pointing along `ang`, `len` pixels long.
    pub fn leaf(&mut self, base: Vec2, ang: f32, len: f32, st: &LeafStyle, tint: Vec3, h0: f32, seed: u32) {
        if let Some(set) = st.photo {
            self.limp = st.kind == LeafKind::Limp;
            // (`len` is the blade; the photograph has its stalk as well. A drawn leaf's mean is a little darker than `col`)
            let whole = len / (1.0 - plantscan::leaves(set).stalk);
            let foot = base - Vec2::from_angle(ang) * (whole - len);
            return self.photo(set, foot, ang, whole, 1.0, st.col * Vec3::new(0.80, 0.76, 0.86) * 1.04, tint, st.fold, seed);
        }
        let (s, c) = ang.sin_cos();
        let ax = Vec2::new(c, s);
        let ay = Vec2::new(-s, c);
        let ext = len * 1.05;
        let cx = base + ax * len * 0.5;
        let (x0, x1) = ((cx.x - ext).floor() as i32, (cx.x + ext).ceil() as i32);
        let (y0, y1) = ((cx.y - ext).floor() as i32, (cx.y + ext).ceil() as i32);
        let phase = hashf(seed as i32, 3, 77);
        let cluster = len <= self.n as f32 * 0.45;
        let blem = if cluster { hashf(seed as i32, 5, 77) } else { 0.0 };
        for py in y0..=y1 {
            for px in x0..=x1 {
                let p = Vec2::new(px as f32 + 0.5, py as f32 + 0.5) - base;
                let x = p.dot(ax) / len;
                let y = p.dot(ay) / len;
                if !(-0.08..=1.08).contains(&x) || y.abs() > 0.62 {
                    continue;
                }
                let (d, vein, bulge, w) = leaf_eval(st, x, y, phase);
                let d_px = d * len * 0.9;
                if d_px < -6.0 {
                    continue;
                }
                let nz = pvn(px as f32 * 0.09, py as f32 * 0.09, 4096, 4096, seed);
                let nz2 = pvn(px as f32 * 0.35, py as f32 * 0.35, 4096, 4096, seed ^ 0x77);
                let mut col = st.col * tint * (0.86 + 0.20 * nz + 0.08 * nz2) * Vec3::new(0.80, 0.76, 0.86);
                let rel = (y.abs() / w.max(1e-3)).min(1.0);
                col *= 1.0 - 0.18 * smoothstep(0.75, 1.0, rel); // darker margin
                col = col.lerp(st.vein * tint.max_element() * 0.8, vein * 0.45);
                // the blade is a little paler and yellower between the veins, darker along the midrib
                col *= 1.0 + 0.08 * leaf_relief(st, x, y, phase) / 0.005;
                let fs = 512.0 / self.n as f32;
                if blem > 0.93 {
                    // a few dry spots with a dark rim, and browning that starts at the margin
                    let sn = pvn(px as f32 * 0.11 * fs, py as f32 * 0.11 * fs, 4096, 4096, seed ^ 0x99);
                    let spot = smoothstep(0.71, 0.75, sn);
                    let rim = smoothstep(0.64, 0.71, sn) * (1.0 - spot);
                    // dead tissue is dull grey-brown and mottled, with a narrow yellowed halo: never a flat orange dot
                    col = col.lerp(Vec3::new(0.075, 0.055, 0.032) * (0.7 + 0.6 * nz2), spot * 0.9).lerp(Vec3::new(0.12, 0.125, 0.035), rim * 0.55);
                    let tipburn = smoothstep(0.80, 1.0, rel) * smoothstep(0.1, 0.5, sn + (blem - 0.8) * 3.0) * smoothstep(0.3, 0.9, x);
                    col = col.lerp(Vec3::new(0.095, 0.068, 0.03) * (0.8 + 0.4 * nz2), tipburn * 0.6);
                }
                // surface relief: the blade is quilted between the side veins and the veins lie in grooves
                let _ = bulge;
                let e = (0.8 / len).max(0.003);
                let gx = (leaf_relief(st, x + e, y, phase) - leaf_relief(st, x - e, y, phase)) / (2.0 * e);
                let gy = (leaf_relief(st, x, y + e, phase) - leaf_relief(st, x, y - e, phase)) / (2.0 * e);
                let nl = Vec2::new(-gx, -gy + y.signum() * st.fold * 0.7 + (y / w.max(0.02)).clamp(-1.0, 1.0) * 0.10);
                let nl = nl * (0.8 / nl.length().max(0.8));
                // every leaf of a spray is turned its own way: one card must not shade as one plane
                let tilt = if cluster { Vec2::new(hashf(seed as i32, 11, 77) - 0.5, hashf(seed as i32, 13, 77) - 0.5) * 1.1 } else { Vec2::ZERO };
                let nrm = ax * nl.x + ay * nl.y + tilt;
                let nrm = nrm * (0.88 / nrm.length().max(0.88));
                self.plot(px, py, d_px, col, nrm, 0.92 - 0.5 * vein, h0 + (1.0 - rel) * 0.004);
            }
        }
    }

    /// Convert an alpha cut-out canvas into a texture layer.
    pub fn into_cutout(self) -> Layer {
        let n = self.n;
        let mut a = vec![[0.0f32; 4]; n * n];
        let mut b = vec![[0.0f32; 4]; n * n];
        for i in 0..n * n {
            let c = self.col[i];
            a[i] = [c.x, c.y, c.z, (0.5 + self.sd[i] / 10.0).clamp(0.0, 1.0)];
            let nv = Vec3::new(self.nrm[i].x, self.nrm[i].y, 1.0).normalize();
            b[i] = [nv.x * 0.5 + 0.5, nv.y * 0.5 + 0.5, self.tr[i], 1.0];
        }
        Layer { n, a, b }
    }
}

/// Height of the upper leaf surface in leaf lengths (see `Canvas::leaf`).
fn leaf_relief(st: &LeafStyle, x: f32, y: f32, phase: f32) -> f32 {
    let (d, vein, _, _) = leaf_eval(st, x, y, phase);
    let inside = smoothstep(0.0, 0.06, d);
    let quilt = if st.veins > 0.5 {
        let slant = if st.kind == LeafKind::Pinna { 0.4 } else { 0.85 };
        let fr = ((x - y.abs() * slant) * st.veins).fract();
        0.5 - 0.5 * (fr * std::f32::consts::TAU).cos()
    } else {
        0.5
    };
    (quilt * 0.005 - vein * 0.006) * inside
}

fn tri(x: f32) -> f32 {
    (x.fract() - 0.5).abs() * 2.0
}

/// Leaf shape in leaf space (x along the midrib 0..1, y across).
/// Returns (signed distance in leaf lengths, vein mask, bulge slope, local half width).
fn leaf_eval(st: &LeafStyle, x: f32, y: f32, phase: f32) -> (f32, f32, f32, f32) {
    let ya = y.abs();
    if st.kind == LeafKind::Maple {
        // palmate: five pointed lobes around a centre near the base
        let q = Vec2::new(x - 0.34, y);
        let r = q.length();
        let th = q.y.atan2(q.x);
        let lobes: [(f32, f32, f32); 6] = [(0.0, 0.66, 0.72), (0.98, 0.58, 0.70), (-0.98, 0.58, 0.70), (1.95, 0.42, 0.66), (-1.95, 0.42, 0.66), (std::f32::consts::PI, 0.24, 0.9)];
        let (mut rr, mut vein) = (0.33f32, 0.0f32);
        for (a, l, w) in lobes {
            let mut dth = (th - a).abs();
            if dth > std::f32::consts::PI {
                dth = std::f32::consts::TAU - dth;
            }
            let k = (1.0 - dth / w).max(0.0);
            let teeth = 1.0 + 0.10 * tri(dth * 7.0 / w + phase) * (1.0 - k);
            rr = rr.max(l * k.powf(0.75) * teeth);
            vein = vein.max(1.0 - smoothstep(0.0, 0.012, dth * r) - smoothstep(l * 0.8, l, r));
            let sub = ((dth - w * 0.35).abs() * r).min(1.0);
            vein = vein.max((1.0 - smoothstep(0.0, 0.006, sub)) * 0.5 * (1.0 - smoothstep(l * 0.3, l * 0.7, r)));
        }
        let stalk = if x < 0.34 { 1.0 - smoothstep(0.0, 0.01, ya) } else { 0.0 };
        return (rr - r, vein.max(stalk).clamp(0.0, 1.0), (th * 5.0).sin() * 0.3, rr.max(0.05));
    }
    if !(0.0..=1.0).contains(&x) {
        return (-(x.min(0.0).abs() + (x - 1.0).max(0.0)) - ya * 0.5 - 0.01, 0.0, 0.0, 0.01);
    }
    let shape = |p: f32, q: f32, w: f32| -> f32 {
        let m = p / (p + q);
        let peak = m.powf(p) * (1.0 - m).powf(q);
        w * x.powf(p) * (1.0 - x).powf(q) / peak
    };
    let w = match st.kind {
        LeafKind::Beech => shape(0.75, 0.75, 0.30) * (1.0 + 0.035 * (x * st.veins * std::f32::consts::TAU).cos()),
        LeafKind::Birch => shape(0.5, 1.05, 0.37) * (1.0 + 0.09 * tri(x * 15.0 + phase) * smoothstep(0.1, 0.3, x)),
        LeafKind::Ovate => shape(0.8, 0.8, 0.27) * (1.0 + 0.06 * tri(x * 13.0 + phase)),
        LeafKind::Oak => {
            // lobes point forward towards the tip (the sinus between two is a rounded bay, not a step)
            let xs = x - ya * 0.75;
            let lobe = (0.5 + 0.5 * (std::f32::consts::TAU * (xs * 3.4 + phase * 0.3 + if y < 0.0 { 0.38 } else { 0.0 })).cos()).powf(1.3);
            shape(1.15, 0.50, 0.34) * (0.50 + 0.50 * lobe * smoothstep(0.0, 0.2, x) + 0.3 * (1.0 - smoothstep(0.0, 0.2, x)))
        }
        LeafKind::Lance | LeafKind::Limp => shape(0.6, 0.9, 0.13),
        LeafKind::Pinna => shape(0.25, 0.9, 0.062) * (0.35 + 0.65 * (std::f32::consts::PI * x * 11.0).sin().abs().powf(0.7)),
        LeafKind::Maple => 0.0,
    };
    let d = (w - ya).min(x * 0.9).min((1.0 - x) * 0.9);
    let mid = 1.0 - smoothstep(0.0, 0.014 * (1.15 - x), ya);
    let slant = if st.kind == LeafKind::Pinna { 0.4 } else { 0.85 };
    let sv = (x - ya * slant) * st.veins;
    let fr = sv.fract();
    let dv = fr.min(1.0 - fr) / st.veins;
    let lat = (1.0 - smoothstep(0.0, 0.007, dv)) * (1.0 - smoothstep(w * 0.75, w, ya)) * if st.veins > 0.5 { 1.0 } else { 0.0 };
    let bulge = (fr * std::f32::consts::TAU).sin();
    (d, mid.max(lat * 0.7), bulge, w)
}

struct TwigCfg {
    style: LeafStyle,
    /// 1 = a twig with its leaves; less = a whole bough end, with leaves this much smaller on the card and twigs on its
    /// twigs to carry them (treegen.rs `BOUGH` makes the cards larger by as much)
    fine: f32,
    leaf_len: (f32, f32),
    spacing: f32,
    spread: (f32, f32),
    petiole: f32,
    opposite: bool,
    side_twigs: f32,
    twig_col: Vec3,
    hue_var: f32,
}

struct LeafSpec {
    /// where its petiole leaves the twig (the terminal leaf has none of its own)
    from: Option<Vec2>,
    base: Vec2,
    ang: f32,
    len: f32,
    tint: Vec3,
    order: f32,
}

fn grow_twig(cv: &mut Canvas, rng: &Rng, cfg: &TwigCfg, start: Vec2, ang0: f32, length: f32, width: f32, depth: u32, out: &mut Vec<LeafSpec>) {
    let n = cv.n as f32;
    let steps = (length / (cfg.spacing * n)).max(2.0) as u32;
    let mut p = start;
    let mut ang = ang0;
    let mut side = if rng.next() > 0.5 { 1.0 } else { -1.0 };
    let margin = 6.0;
    for i in 0..steps {
        let t = i as f32 / steps as f32;
        ang += rng.range(-0.12, 0.12);
        let q = p + Vec2::new(ang.cos(), ang.sin()) * (length / steps as f32);
        if q.x < margin * 3.0 || q.x > n - margin * 3.0 || q.y > n - margin * 3.0 {
            break;
        }
        let (w0, w1) = (width * (1.0 - t * 0.7), width * (1.0 - (t + 1.0 / steps as f32) * 0.7));
        cv.seg(p, q, w0.max(0.9), w1.max(0.8), cfg.twig_col, cfg.twig_col * 1.1, 0.05, 0.0);
        p = q;
        let sides: &[f32] = if cfg.opposite { &[1.0, -1.0] } else { &[1.0] };
        for &sgn in sides {
            let sd = side * sgn;
            let la = ang + sd * rng.range(cfg.spread.0, cfg.spread.1);
            let len = rng.range(cfg.leaf_len.0, cfg.leaf_len.1) * n * (1.0 - 0.25 * t * (depth as f32));
            let pet = cfg.petiole * n * rng.range(0.7, 1.3);
            let dir = Vec2::new(la.cos(), la.sin());
            let base = p + dir * pet;
            let tip = base + dir * len;
            if tip.x < margin || tip.x > n - margin || tip.y < margin || tip.y > n - margin {
                continue;
            }
            let v = rng.range(-1.0, 1.0) * cfg.hue_var;
            let tint = Vec3::new(1.0 + v * 0.9, 1.0 + v * 0.35, 1.0 - v * 0.5) * rng.range(0.82, 1.12);
            out.push(LeafSpec { from: Some(p), base, ang: la + rng.range(-0.15, 0.15), len, tint, order: rng.next() });
        }
        side = -side;
        if depth == 0 && i > 0 && i + 1 < steps && rng.next() < cfg.side_twigs {
            if cfg.fine == 1.0 {
                let sa = ang + side * rng.range(0.5, 0.9);
                grow_twig(cv, rng, cfg, p, sa, length * (1.0 - t) * rng.range(0.45, 0.7), width * 0.6, 1, out);
            } else {
                // (side boughs of every length, so the outline is ragged and the sky shows between them)
                let sa = ang + side * rng.range(0.55, 1.0);
                grow_twig(cv, rng, cfg, p, sa, length * (1.0 - 0.75 * t) * rng.range(0.35, 0.80), width * 0.55, 1, out);
            }
        } else if depth == 1 && cfg.fine < 1.0 && i > 0 && i + 2 < steps && rng.next() < 0.42 {
            let sa = ang + side * rng.range(0.5, 0.9);
            grow_twig(cv, rng, cfg, p, sa, length * (1.0 - t) * rng.range(0.35, 0.7), width * 0.6, 2, out);
        }
    }
    // terminal leaf
    let len = rng.range(cfg.leaf_len.0, cfg.leaf_len.1) * n;
    let dir = Vec2::new(ang.cos(), ang.sin());
    let tip = p + dir * (len + 3.0);
    if tip.x > margin && tip.x < n - margin && tip.y < n - margin && tip.y > margin {
        out.push(LeafSpec { from: None, base: p + dir * 2.0, ang, len, tint: Vec3::splat(rng.range(0.9, 1.1)), order: 2.0 });
    }
}

/// A bough in leaf is no closed fan: leaves keep out of each other's way and leave the twigs bare where the ones above
/// take the light, so the sky shows through a hand's breadth from any leaf. Grown leaf on leaf, a spray is a solid disc, and
/// a crown of discs has the outline of torn plates. (`leaves` in the order they are painted; `n`: edge of the image.)
fn open_bough(leaves: &mut Vec<LeafSpec>, n: f32, seed: u32, gaps: f32, apart: f32) {
    let mut kept: Vec<Vec2> = vec![];
    leaves.retain(|l| {
        let mid = l.base + Vec2::new(l.ang.cos(), l.ang.sin()) * l.len * 0.45;
        let (u, v) = (mid.x / n, mid.y / n);
        let bare = pvn(u * 7.0, v * 7.0, 64, 64, seed + 900) > gaps;
        let crowded = kept.iter().any(|q| q.distance(mid) < l.len * apart);
        if bare || crowded {
            return false;
        }
        kept.push(mid);
        true
    });
}

fn twig_cluster(n: usize, cfg: TwigCfg, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let mut leaves = vec![];
    let nf = n as f32;
    let k = cfg.fine;
    let cfg = TwigCfg { leaf_len: (cfg.leaf_len.0 * k, cfg.leaf_len.1 * k), spacing: cfg.spacing * k, petiole: cfg.petiole * k, ..cfg };
    grow_twig(&mut cv, &rng, &cfg, Vec2::new(nf * 0.5, 0.0), std::f32::consts::FRAC_PI_2 + rng.range(-0.08, 0.08), nf * if k < 1.0 { 0.88 } else { 0.78 }, nf * 0.011, 0, &mut leaves);
    leaves.sort_by(|a, b| a.order.partial_cmp(&b.order).unwrap());
    if k < 1.0 {
        // (the narrow leaves of oak, beech and birch cover less each than a maple's: more of them stay)
        let (gaps, apart) = if cfg.style.kind == LeafKind::Maple { (0.46, 0.47) } else { (0.62, 0.36) };
        open_bough(&mut leaves, nf, seed as u32, gaps, apart);
    }
    for l in &leaves {
        if let Some(p) = l.from {
            cv.seg(p, l.base, nf * 0.0030, nf * 0.0022, cfg.style.vein * 0.75, cfg.style.vein, 0.3, 0.0);
        }
    }
    let count = leaves.len().max(1) as f32;
    for (i, l) in leaves.iter().enumerate() {
        // leaves underneath are shaded by the ones drawn over them
        let depth = 0.66 + 0.34 * (i as f32 / count).powf(0.7);
        let id = seed as u32 * 131 + i as u32;
        let mut tint = l.tint;
        if cfg.style.kind == LeafKind::Limp {
            // a willow sheds all summer: gaps along the whip, leaves gone yellow, a few dead ones still hanging on
            // (which leaves are torn: `Canvas::photo`)
            let fate = hashf(id as i32, 41, 77);
            if fate < 0.09 {
                continue;
            } else if fate < 0.145 {
                tint *= Vec3::new(1.85, 1.22, 0.78);
            } else if fate < 0.165 {
                tint *= Vec3::new(1.30, 0.70, 0.72);
            }
        }
        cv.leaf(l.base, l.ang, l.len, &cfg.style, tint * depth, 0.0, id);
    }
    cv.into_cutout()
}

/// One leaf with its petiole, pointing up the layer. `len` is the blade length as a fraction of the layer.
fn single_leaf(n: usize, st: LeafStyle, len: f32, petiole: f32, seed: u32) -> Layer {
    let mut cv = Canvas::new(n, false);
    let nf = n as f32;
    let base = Vec2::new(nf * 0.5, nf * petiole);
    // a palmate blade is attached at the centre of its fan
    let reach = if st.kind == LeafKind::Maple { nf * len * 0.3 } else { nf * 0.02 };
    cv.seg(Vec2::new(nf * 0.5, 0.0), base + Vec2::new(0.0, reach), nf * 0.011, nf * 0.008, st.vein * 0.7, st.vein, 0.3, 0.0);
    cv.leaf(base, std::f32::consts::FRAC_PI_2, nf * len, &st, Vec3::ONE, 0.0, seed);
    cv.into_cutout()
}

/// A pine twig end: a leader and side shoots, every one a photographed shoot with its needles, the ones behind darker.
fn pine_spray(n: usize, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    let twig = Vec3::new(0.10, 0.070, 0.050);
    let mean = Vec3::new(0.040, 0.066, 0.026);
    let up = std::f32::consts::FRAC_PI_2;
    let top = Vec2::new(nf * 0.5, nf * 0.50);
    cv.seg(Vec2::new(nf * 0.5, 0.0), top, nf * 0.012, nf * 0.007, twig, twig * 1.2, 0.0, 0.0);
    for (i, (t, a, l)) in [(0.30f32, 0.95f32, 0.44f32), (0.36, -1.0, 0.44), (0.50, 0.20, 0.46), (0.55, -0.24, 0.46), (0.60, 0.62, 0.46), (0.68, -0.66, 0.46), (0.86, 0.30, 0.47), (0.90, -0.34, 0.47), (0.97, 0.0, 0.50)].into_iter().enumerate() {
        let shade = 0.72 + 0.28 * i as f32 / 8.0;
        cv.photo(LeafSet::Pine, Vec2::new(nf * 0.5, 0.0).lerp(top, t), up + a + rng.range(-0.06, 0.06), nf * l * rng.range(0.94, 1.0), 1.0, mean, Vec3::splat(shade), 0.0, seed as u32 * 7 + i as u32);
    }
    cv.into_cutout()
}


/// A spruce bough end as it hangs on the tree: a leader and long side twigs turning to run along it, each a photographed
/// twig, shorter towards the tip. Drawn for a card half as wide as it is long (x is drawn out twice here).
fn spruce_spray(n: usize, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    let m = |w: Vec2| Vec2::new(nf * (0.5 + 2.0 * w.x), nf * w.y);
    let twig = Vec3::new(0.10, 0.068, 0.045);
    let mean = Vec3::new(0.034, 0.060, 0.026);
    let up = std::f32::consts::FRAC_PI_2;
    cv.seg(m(Vec2::ZERO), m(Vec2::new(0.0, 0.80)), nf * 0.007, nf * 0.003, twig, twig * 1.2, 0.0, 0.0);
    let rows = 9;
    for k in 0..rows {
        let t = k as f32 / rows as f32;
        for sgn in [-1.0f32, 1.0] {
            let at = Vec2::new(0.0, 0.02 + 0.70 * (t + rng.range(0.0, 0.07)));
            let len = (0.36 * (1.0 - 0.50 * t)) * rng.range(0.85, 1.08);
            let a = sgn * rng.range(0.34, 0.62);
            let shade = rng.range(0.70, 0.86) + 0.20 * t;
            cv.photo(LeafSet::Fir, m(at), up - a, nf * len, 2.0, mean, Vec3::splat(shade), 0.0, seed as u32 * 97 + k as u32 * 2 + (sgn > 0.0) as u32);
        }
        if k % 2 == 1 {
            cv.photo(LeafSet::Fir, m(Vec2::new(0.0, 0.06 + 0.66 * t)), up + rng.range(-0.10, 0.10), nf * 0.30, 2.0, mean, Vec3::splat(0.92 + 0.12 * t), 0.0, seed as u32 * 97 + 40 + k as u32);
        }
    }
    cv.photo(LeafSet::Fir, m(Vec2::new(0.0, 0.68)), up, nf * 0.31, 2.0, mean, Vec3::splat(1.08), 0.0, seed as u32 * 97 + 77);
    cv.into_cutout()
}


/// A length of spruce shoot that repeats along u, `SHOOT_TILE` times as long as it is wide: the twig lies along the middle
/// (v = 0.5), needles stand off it all round and lean towards its tip (treegen.rs, emit_shoots). At a width of 4.6 cm a
/// needle is some two centimetres long and a millimetre wide.
pub const SHOOT_TILE: f32 = 3.0;
fn needle_shoot(n: usize, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, true);
    let rng = Rng::new(seed);
    let nf = n as f32;
    let m = |w: Vec2| Vec2::new(nf * w.x / SHOOT_TILE, nf * (0.5 + w.y));
    // (the photographed twig's own colours, needle by needle)
    let src = plantscan::leaves(LeafSet::Fir);
    let mean = Vec3::new(0.035, 0.060, 0.027);
    let grade = src.grade(mean);
    let count = 300;
    // front: 1 towards the eye, -1 behind the twig. The ones behind are drawn first, the twig among them.
    let mut needles: Vec<(f32, f32, f32)> = (0..count).map(|i| {
        let a = rng.range(0.0f32, std::f32::consts::TAU);
        ((i as f32 + rng.range(0.0, 1.0)) / count as f32 * SHOOT_TILE, a.sin(), a.cos())
    }).collect();
    needles.sort_by(|a, b| a.2.total_cmp(&b.2));
    let mut wood = false;
    for (x, side, front) in needles {
        if front > -0.1 && !wood {
            wood = true;
            let twig = Vec3::new(0.085, 0.054, 0.032);
            cv.seg(m(Vec2::new(-0.2, 0.0)), m(Vec2::new(SHOOT_TILE + 0.2, 0.0)), nf * 0.022, nf * 0.022, twig, twig, 0.0, 0.0);
        }
        let lean = rng.range(0.62, 1.12);
        let nl = rng.range(0.36, 0.53);
        let base = Vec2::new(x, side * 0.03);
        let reach = Vec2::new(lean.cos(), lean.sin() * side) * nl;
        // (a little curved, towards the tip of the shoot)
        let mid = base + reach * 0.55 + Vec2::new(-0.02, 0.02 * side);
        let tip = base + reach;
        let mut c = mean;
        for _ in 0..4 {
            if let Some(t) = src.at(0, rng.range(0.25, 0.9), rng.range(-0.3, 0.3), 512.0).filter(|t| t.dist > 0.0) {
                c = t.col * grade;
                break;
            }
        }
        // each its own green, now and then a yellowed one; those behind the twig in the shade of those before it
        if rng.next() < 0.007 {
            c = Vec3::new(0.080, 0.070, 0.030);
        }
        let c = c * (0.62 + 0.38 * (0.5 + 0.5 * front)) * rng.range(0.55, 1.45);
        let r = nf * 0.0052;
        cv.seg(m(base), m(mid), r * 0.9, r, c * 0.75, c, 0.35, 0.0);
        cv.seg(m(mid), m(tip), r, r * 0.45, c, c * 1.2, 0.45, 0.0);
        // the pale line of pores down the middle, on those that show that side
        if rng.next() < 0.45 {
            let pale = c.lerp(Vec3::new(0.085, 0.115, 0.085), 0.55);
            cv.seg(m(base.lerp(mid, 0.4)), m(mid.lerp(tip, 0.7)), r * 0.28, r * 0.22, pale, pale, 0.40, 0.0);
        }
    }
    cv.into_cutout()
}


/// A frond is drawn for a card this much longer than it is wide (treegen.rs: `fern`, and the fronds of tree ferns).
const FROND_WIDE: f32 = 2.45;

/// A fern's frond: rows of narrow leaflets, each a photographed one, with the light between them.
fn fern_frond(n: usize, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    let mean = Vec3::new(0.050, 0.107, 0.025);
    let rachis = Vec3::new(0.10, 0.12, 0.04);
    let pairs = 30;
    // (the sheet holds slender leaflets and broad ones, from two ferns: a frond has one kind)
    let slender = |s: u32| (s..s + 64).find(|&q| matches!((hashf(q as i32, 21, 77) * 5.0) as u32, 0 | 2 | 3)).unwrap_or(s);
    for k in 0..pairs {
        // (closer together towards the tip, where the leaflets are small)
        let f = k as f32 / pairs as f32;
        let t = 0.10 + 0.87 * f * (1.24 - 0.24 * f);
        let prof = (smoothstep(0.02, 0.36, t) * (1.0 - t).powf(0.85) * 1.55).min(1.0);
        let len = nf * 0.47 / FROND_WIDE * prof * rng.range(0.92, 1.05);
        if len < 5.0 {
            continue;
        }
        for sgn in [-1.0f32, 1.0] {
            let p = Vec2::new(nf * 0.5, nf * (t + rng.range(-0.004, 0.004) + 0.006 * sgn));
            let a = std::f32::consts::FRAC_PI_2 + sgn * (1.32 - 0.50 * t + rng.range(-0.07, 0.07));
            let tint = Vec3::splat(rng.range(0.85, 1.12)) * Vec3::new(1.0 + 0.2 * t, 1.0 + 0.08 * t, 1.0);
            // (the lowest leaflets of a photographed pinna stand far apart: they go behind the stem)
            let back = Vec2::from_angle(a) * len * 0.10 * Vec2::new(FROND_WIDE, 1.0);
            cv.photo(LeafSet::Fern, p - back, a, len * 1.10, FROND_WIDE, mean, tint, 0.25, slender(seed as u32 * 17 + k as u32 * 64 + 31 * (sgn > 0.0) as u32));
        }
    }
    cv.seg(Vec2::new(nf * 0.5, 0.0), Vec2::new(nf * 0.5, nf * 0.985), nf * 0.009, nf * 0.003, rachis * 0.8, rachis * 1.3, 0.2, 0.0);
    cv.into_cutout()
}

fn grass_tuft(n: usize, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    // (blades of two to four millimetres on a card half a metre wide)
    for i in 0..150 {
        let x0 = nf * (0.5 + rng.range(-0.11, 0.11));
        let lean = rng.range(-1.0, 1.0);
        let h = nf * (0.22 + 0.72 * rng.next().powf(0.8));
        let x1 = x0 + lean * nf * 0.34;
        let straw = rng.next();
        let base = Vec3::new(0.050, 0.105, 0.022).lerp(Vec3::new(0.10, 0.16, 0.035), rng.next());
        let col = if straw > 0.82 { Vec3::new(0.30, 0.25, 0.11) } else { base };
        let w = nf * rng.range(0.0024, 0.0044);
        let mut prev = Vec2::new(x0, 0.0);
        let segs = 9;
        for s in 1..=segs {
            let t = s as f32 / segs as f32;
            let p = Vec2::new(x0 + (x1 - x0) * t * t, h * (t - 0.18 * t * t * lean.abs()));
            if p.x < 6.0 || p.x > nf - 6.0 || p.y > nf - 6.0 {
                break;
            }
            let (ra, rb) = (w * (1.0 - (t - 1.0 / segs as f32) * 0.85), w * (1.0 - t * 0.85));
            cv.seg(prev, p, ra.max(0.7), rb.max(0.6), col * (0.6 + 0.5 * t), col * (0.65 + 0.5 * t), 0.8, 0.0);
            prev = p;
        }
        if i % 9 == 0 && prev.y > nf * 0.5 {
            // seed head: slender, some still full, some shed
            let (full, long) = (rng.range(0.35, 1.0), rng.range(0.007, 0.012));
            for k in 0..14 {
                if rng.next() > full {
                    continue;
                }
                let q = prev - Vec2::new(0.0, k as f32 * nf * long);
                let a = rng.range(0.2, 0.8) * if k % 2 == 0 { 1.0 } else { -1.0 };
                cv.seg(q, q + Vec2::new(a.sin(), a.cos().abs()) * nf * 0.018, nf * 0.0032, nf * 0.0014, Vec3::new(0.33, 0.27, 0.13), Vec3::new(0.40, 0.33, 0.17), 0.6, 0.0);
            }
        }
    }
    cv.into_cutout()
}

/// Flowers on their stems above a few leaves: photographed heads of `set`, turned this way and that.
fn flower_plant(n: usize, set: LeafSet, size: (f32, f32), stems: u32, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    let leaf = LeafStyle { kind: LeafKind::Ovate, col: Vec3::new(0.055, 0.115, 0.03), vein: Vec3::new(0.10, 0.17, 0.05), fold: 0.2, veins: 6.0, photo: Some(LeafSet::Dock) };
    let stem = Vec3::new(0.065, 0.110, 0.032);
    let mut heads = vec![];
    for i in 0..stems {
        let x0 = nf * (0.5 + rng.range(-0.05, 0.05));
        let top = Vec2::new(nf * (0.12 + 0.76 * (i as f32 + 0.5) / stems as f32 + rng.range(-0.03, 0.03)), nf * rng.range(0.50, 0.88));
        let mut prev = Vec2::new(x0, 0.0);
        for s in 1..=10 {
            let t = s as f32 / 10.0;
            let p = Vec2::new(x0 + (top.x - x0) * t * t.sqrt(), top.y * t);
            cv.seg(prev, p, nf * 0.0050, nf * 0.0042, stem, stem * 1.05, 0.3, 0.0);
            if s <= 2 {
                for k in 0..2 {
                    let sgn = if (k + i) % 2 == 0 { 1.0 } else { -1.0 };
                    cv.leaf(p, std::f32::consts::FRAC_PI_2 + sgn * rng.range(0.35, 1.25), nf * rng.range(0.16, 0.26), &leaf, Vec3::splat(rng.range(0.78, 1.1)), 0.0, seed as u32 + i * 31 + s * 7 + k);
                }
            }
            prev = p;
        }
        heads.push((top, nf * rng.range(size.0, size.1)));
    }
    let mean = plantscan::leaves(set).mean * 0.86;
    for (i, (top, d)) in heads.into_iter().enumerate() {
        // (a head seen from its side is flatter than from above)
        let wide = rng.range(1.0, 1.45);
        cv.photo(set, top - Vec2::new(0.0, d * 0.5 / wide), std::f32::consts::FRAC_PI_2, d / wide, wide, mean, Vec3::splat(rng.range(0.92, 1.05)), 0.0, seed as u32 * 5 + i as u32);
    }
    cv.into_cutout()
}


fn herb_rosette(n: usize, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    let st = LeafStyle { kind: LeafKind::Ovate, col: Vec3::new(0.092, 0.168, 0.036), vein: Vec3::new(0.13, 0.21, 0.07), fold: 0.45, veins: 5.0, photo: Some(LeafSet::Dock) };
    let c = Vec2::splat(nf * 0.5);
    for ring in 0..2 {
        let count = if ring == 0 { 8 } else { 5 };
        for k in 0..count {
            let a = k as f32 / count as f32 * std::f32::consts::TAU + rng.range(-0.2, 0.2) + ring as f32 * 0.4;
            let len = nf * if ring == 0 { rng.range(0.36, 0.45) } else { rng.range(0.2, 0.28) };
            let d = Vec2::new(a.cos(), a.sin());
            cv.seg(c, c + d * nf * 0.05, 2.0, 1.5, st.vein, st.vein, 0.3, 0.0);
            let v = rng.range(-0.1, 0.1);
            cv.leaf(c + d * nf * 0.035, a, len, &st, Vec3::new(1.0 + v, 1.0 + v * 0.3, 1.0) * rng.range(0.68, 1.22), 0.0, seed as u32 + k + ring * 50);
        }
    }
    cv.into_cutout()
}

fn dead_twigs(n: usize, seed: u64) -> Layer {
    fn rec(cv: &mut Canvas, rng: &Rng, p: Vec2, ang: f32, len: f32, w: f32, depth: u32) {
        let nf = cv.n as f32;
        let segs = 4;
        let mut p = p;
        let mut a = ang;
        for s in 0..segs {
            a += rng.range(-0.22, 0.22);
            let q = p + Vec2::new(a.cos(), a.sin()) * len / segs as f32;
            if q.x < 6.0 || q.x > nf - 6.0 || q.y > nf - 6.0 || q.y < 2.0 {
                return;
            }
            let (w0, w1) = (w * (1.0 - s as f32 / segs as f32 * 0.5), w * (1.0 - (s + 1) as f32 / segs as f32 * 0.5));
            let c = Vec3::new(0.13, 0.105, 0.085) * rng.range(0.8, 1.2);
            cv.seg(p, q, w0.max(0.8), w1.max(0.7), c, c, 0.0, 0.0);
            p = q;
            if depth < 4 && rng.next() < 0.75 {
                let sgn = if rng.next() > 0.5 { 1.0 } else { -1.0 };
                rec(cv, rng, p, a + sgn * rng.range(0.4, 0.9), len * rng.range(0.45, 0.7), w1 * 0.7, depth + 1);
            }
        }
    }
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    rec(&mut cv, &rng, Vec2::new(nf * 0.5, 0.0), std::f32::consts::FRAC_PI_2, nf * 0.9, nf * 0.012, 0);
    cv.into_cutout()
}

/// Needles standing off both sides of the twig `a`..`b` (layer units, y up), drawn through `m`.
/// `lean` is their angle from the twig, `around` 0 for a flat two-ranked comb and 1 for a brush.
#[allow(clippy::too_many_arguments)]

/// A fir bough end: flat, the side twigs in one plane and leaning forwards, photographed sprays of soft needles.
fn fir_spray(n: usize, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    let twig = Vec3::new(0.090, 0.064, 0.042);
    let mean = Vec3::new(0.019, 0.043, 0.020);
    let up = std::f32::consts::FRAC_PI_2;
    cv.seg(Vec2::new(nf * 0.5, 0.0), Vec2::new(nf * 0.5, nf * 0.75), nf * 0.007, nf * 0.003, twig, twig * 1.2, 0.0, 0.0);
    let rows = 6;
    for k in 0..rows {
        let t = k as f32 / rows as f32;
        for sgn in [-1.0f32, 1.0] {
            let at = Vec2::new(0.5, 0.05 + 0.66 * (t + rng.range(0.0, 0.08)));
            let len = (0.50 * (1.0 - t).powf(0.55) + 0.10) * rng.range(0.90, 1.04);
            let a = sgn * (1.02 - 0.35 * t + rng.range(-0.07, 0.07));
            let len = len.min(0.46 / a.sin().abs().max(0.3));
            cv.photo(LeafSet::Flat, at * nf, up - a, nf * len, 1.0, mean, Vec3::splat(rng.range(0.74, 0.90) + 0.18 * t), 0.0, seed as u32 * 91 + k as u32 * 2 + (sgn > 0.0) as u32);
        }
    }
    cv.photo(LeafSet::Flat, Vec2::new(nf * 0.5, nf * 0.44), up + rng.range(-0.04, 0.04), nf * 0.53, 1.0, mean, Vec3::splat(1.06), 0.0, seed as u32 * 91 + 50);
    cv.into_cutout()
}


/// A larch twig as it hangs: long shoots with a rosette of soft pale needles on every short spur.
fn larch_spray(n: usize, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    let twig = Vec3::new(0.17, 0.12, 0.07);
    let dir = |a: f32| Vec2::new(a.cos(), a.sin());
    let up = std::f32::consts::FRAC_PI_2;
    let mut twigs: Vec<(Vec2, Vec2)> = vec![(Vec2::new(0.5, 0.0), Vec2::new(0.5 + rng.range(-0.04, 0.04), 0.93))];
    for k in 0..11 {
        let sgn = if k % 2 == 0 { 1.0f32 } else { -1.0 };
        let t = 0.04 + 0.75 * (k as f32 + rng.range(0.0, 0.6)) / 11.0;
        let p = twigs[0].0.lerp(twigs[0].1, t);
        let len = rng.range(0.30, 0.52) * (1.0 - 0.4 * t);
        let mut e = p + dir(up - sgn * rng.range(0.35, 0.7)) * len;
        e.x = e.x.clamp(0.06, 0.94);
        e.y = e.y.min(0.94);
        twigs.push((p, e));
    }
    let mut spurs: Vec<Vec2> = vec![];
    for (a, b) in &twigs {
        cv.seg(*a * nf, *b * nf, nf * 0.0045, nf * 0.0025, twig, twig * 1.15, 0.0, 0.0);
        let l = (*b - *a).length();
        let cnt = (l / 0.034) as u32;
        let d = (*b - *a) / l.max(1e-4);
        let side = Vec2::new(d.y, -d.x);
        for i in 1..=cnt {
            spurs.push(a.lerp(*b, i as f32 / cnt as f32) + side * rng.range(-0.012, 0.012));
        }
    }
    for coat in 0..2 {
        for s in &spurs {
            let r0 = rng.next();
            let cnt = if coat == 0 { 9 } else { 12 };
            for k in 0..cnt {
                let a = k as f32 / cnt as f32 * std::f32::consts::TAU + rng.range(-0.3, 0.3);
                let nl = rng.range(0.024, 0.040);
                let tip = *s + dir(a) * nl;
                if tip.x < 0.006 || tip.x > 0.994 || tip.y < 0.004 || tip.y > 0.996 {
                    continue;
                }
                let c = Vec3::new(0.036, 0.074, 0.027).lerp(Vec3::new(0.060, 0.104, 0.036), r0 * 0.6 + 0.4 * rng.next()) * if coat == 0 { 0.6 } else { 1.0 };
                cv.seg(*s * nf, tip * nf, nf * 0.0026, nf * 0.0012, c * 0.9, c * 1.2, 0.6, 0.0);
            }
        }
    }
    cv.into_cutout()
}

/// A feather-palm frond for a strip `PALM_FROND_ASPECT` times as wide as long: the rachis up the
/// middle, long narrow leaflets to both sides.
fn palm_frond(n: usize, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    let m = |w: Vec2| Vec2::new(nf * (0.5 + w.x / PALM_FROND_ASPECT), nf * w.y);
    let rachis = Vec3::new(0.15, 0.15, 0.055);
    let pairs = 54;
    let mut leaflets = vec![];
    for k in 0..pairs {
        let t = 0.10 + 0.885 * (k as f32 + rng.range(0.0, 0.5)) / pairs as f32;
        let prof = (smoothstep(0.06, 0.30, t) * 0.75 + 0.25) * (1.0 - smoothstep(0.55, 1.05, t) * 0.72);
        for sgn in [-1.0f32, 1.0] {
            if rng.next() < 0.04 {
                continue; // torn off
            }
            let a = (1.15 - 0.7 * t) * rng.range(0.9, 1.1);
            let len = 0.172 * prof * rng.range(0.88, 1.0);
            leaflets.push((Vec2::new(0.0, t), Vec2::new(sgn * a.sin(), a.cos()) * len, rng.next()));
        }
    }
    for (p, d, r) in &leaflets {
        let tip = *p + *d;
        if tip.y > 0.995 || tip.x.abs() > PALM_FROND_ASPECT * 0.49 {
            continue;
        }
        let c = Vec3::new(0.040, 0.092, 0.020).lerp(Vec3::new(0.070, 0.130, 0.028), *r);
        let mid = *p + *d * 0.45;
        cv.seg(m(*p), m(mid), nf * 0.0030, nf * 0.0042, c * 0.9, c, 0.6, 0.0);
        cv.seg(m(mid), m(tip), nf * 0.0042, nf * 0.0010, c, c * 1.15 + Vec3::new(0.01, 0.008, 0.0), 0.6, 0.0);
    }
    cv.seg(m(Vec2::new(0.0, 0.0)), m(Vec2::new(0.0, 0.99)), nf * 0.016, nf * 0.003, rachis * 0.8, rachis * 1.2, 0.15, 0.0);
    cv.into_cutout()
}

/// A fan-palm leaf: the petiole up to the hub, and the pleated blade radiating from it, its segments
/// joined for the inner half and free, narrowing to points, beyond.
fn fan_leaf(n: usize, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    let hub = Vec2::new(0.5, 0.30);
    let rays = 46;
    let span = 2.15f32;
    for k in 0..rays {
        let f = k as f32 / (rays - 1) as f32;
        let a = (f * 2.0 - 1.0) * span;
        let len = (0.64 - 0.17 * (a / span).abs().powf(1.5)) * rng.range(0.93, 1.0);
        let d = Vec2::new(a.sin(), a.cos());
        let tone = if k % 2 == 0 { 0.82 } else { 1.08 } * rng.range(0.92, 1.08);
        let c = Vec3::new(0.050, 0.098, 0.034) * tone;
        let mid = hub + d * len * 0.52;
        let tip = hub + d * len;
        let w = len * 0.52 * span / rays as f32 * 1.15;
        cv.seg(hub * nf, mid * nf, nf * 0.006, nf * w, c * 0.9, c, 0.55, 0.0);
        cv.seg(mid * nf, tip * nf, nf * w, nf * 0.0015, c, c * 1.12, 0.55, 0.0);
    }
    let pet = Vec3::new(0.13, 0.14, 0.05);
    cv.seg(Vec2::new(0.5, 0.0) * nf, hub * nf, nf * 0.014, nf * 0.011, pet * 0.8, pet, 0.1, 0.0);
    cv.into_cutout()
}

/// An acacia twig: photographed twice-pinnate leaves of tiny leaflets, a pair of pale thorns at every node.
fn acacia_spray(n: usize, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    let mean = Vec3::new(0.054, 0.092, 0.027);
    let twig = Vec3::new(0.11, 0.08, 0.055);
    let dir = |a: f32| Vec2::new(a.cos(), a.sin());
    let up = std::f32::consts::FRAC_PI_2;
    let mut stems: Vec<(Vec2, f32, f32)> = vec![(Vec2::new(0.5, 0.0), up + rng.range(-0.05, 0.05), 0.80)];
    stems.push((Vec2::new(0.5, 0.16), up + 0.75, 0.36));
    stems.push((Vec2::new(0.5, 0.30), up - 0.8, 0.34));
    let mut k0 = 0u32;
    for (start, ang0, length) in stems {
        let nodes = (length / 0.058) as u32;
        let mut p = start;
        let mut ang = ang0;
        for i in 0..nodes {
            ang += rng.range(-0.16, 0.16) + if i % 2 == 0 { 0.10 } else { -0.10 };
            let q = p + dir(ang) * (length / nodes as f32);
            cv.seg(p * nf, q * nf, nf * 0.0050, nf * 0.0040, twig, twig * 1.1, 0.0, 0.0);
            p = q;
            let sgn = if i % 2 == 0 { 1.0f32 } else { -1.0 };
            for th in [-1.0f32, 1.0] {
                let e = p + dir(ang + th * 1.1) * 0.022;
                cv.seg(p * nf, e * nf, nf * 0.0022, nf * 0.0008, Vec3::new(0.36, 0.33, 0.27), Vec3::new(0.45, 0.42, 0.35), 0.0, 0.0);
            }
            let la = ang + sgn * rng.range(0.7, 1.15);
            let ll = rng.range(0.22, 0.30);
            let le = p + dir(la) * ll;
            if le.x < 0.06 || le.x > 0.94 || le.y < 0.05 || le.y > 0.95 {
                continue;
            }
            k0 += 1;
            cv.photo(LeafSet::Pinnate, p * nf, la, nf * ll, 1.0, mean, Vec3::splat(rng.range(0.80, 1.14)), 0.0, seed as u32 * 57 + k0);
        }
    }
    cv.into_cutout()
}


/// A sprig of heather: wiry upright shoots clothed in scale leaves, the upper part of each strung with bells.
fn heather_sprig(n: usize, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    let stem = Vec3::new(0.085, 0.062, 0.045);
    let mut shoots: Vec<Vec<Vec2>> = vec![];
    for i in 0..15 {
        let x0 = 0.5 + rng.range(-0.06, 0.06);
        let top = Vec2::new(0.07 + 0.86 * (i as f32 + rng.range(0.1, 0.9)) / 15.0, rng.range(0.55, 0.95));
        let pts: Vec<Vec2> = (0..=9).map(|s| { let t = s as f32 / 9.0; Vec2::new(x0 + (top.x - x0) * t.powf(1.4), top.y * t) }).collect();
        shoots.push(pts);
    }
    for pts in &shoots {
        for w in pts.windows(2) {
            cv.seg(w[0] * nf, w[1] * nf, nf * 0.0030, nf * 0.0026, stem, stem * 1.1, 0.0, 0.0);
        }
    }
    for pts in &shoots {
        let flowering = rng.next() < 0.8;
        let total = 150;
        for i in 0..total {
            let f = 0.22 + 0.78 * i as f32 / total as f32;
            let g = f * 9.0;
            let k = (g as usize).min(8);
            let p = pts[k].lerp(pts[k + 1], g - k as f32);
            let d = (pts[k + 1] - pts[k]).normalize_or_zero();
            let side = Vec2::new(d.y, -d.x) * if i % 2 == 0 { 1.0 } else { -1.0 };
            let tip = p + (d * 0.75 + side * rng.range(0.5, 1.0)) * rng.range(0.010, 0.017);
            let c = Vec3::new(0.030, 0.062, 0.022).lerp(Vec3::new(0.055, 0.095, 0.030), rng.next());
            cv.seg(p * nf, tip * nf, nf * 0.0030, nf * 0.0015, c * 0.9, c * 1.15, 0.3, 0.0);
            if flowering && f > 0.52 && i % 3 == 0 {
                let b = p + side * rng.range(0.008, 0.016) + d * rng.range(-0.004, 0.004);
                let pc = Vec3::new(0.36, 0.13, 0.30).lerp(Vec3::new(0.50, 0.24, 0.42), rng.next());
                cv.seg(b * nf, (b - Vec2::new(0.0, 0.007)) * nf, nf * 0.0052, nf * 0.0040, pc, pc * 0.85, 0.7, 0.0);
            }
        }
    }
    cv.into_cutout()
}

/// A rosette of stiff sword leaves seen from the side (yucca, the tufts of a Joshua tree).
fn sword_rosette(n: usize, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    let hub = Vec2::new(0.5, 0.14);
    let mut blades: Vec<(f32, f32, f32)> = (0..64).map(|_| (rng.range(-1.0f32, 1.0), rng.range(0.55, 0.82), rng.next())).collect();
    // the ones pointing at the viewer are drawn last and shortest
    blades.sort_by(|a, b| b.0.abs().partial_cmp(&a.0.abs()).unwrap());
    for (i, (s, len, r)) in blades.iter().enumerate() {
        let a = s.signum() * s.abs().powf(0.7) * 1.9;
        let fore = 1.0 - 0.45 * (i as f32 / 64.0).powf(2.0);
        let len = len * fore * if a.abs() > 1.45 { 0.72 } else { 1.0 };
        let d = Vec2::new(a.sin(), a.cos());
        let tip = hub + d * len * 0.80;
        if tip.x < 0.02 || tip.x > 0.98 || tip.y < 0.01 || tip.y > 0.985 {
            continue;
        }
        let dead = a.abs() > 1.5 && *r > 0.35;
        let c = if dead { Vec3::new(0.20, 0.165, 0.10) * (0.8 + 0.4 * r) } else { Vec3::new(0.050, 0.092, 0.045).lerp(Vec3::new(0.085, 0.130, 0.060), *r) * (0.72 + 0.28 * i as f32 / 64.0) };
        let mid = hub + d * len * 0.22;
        cv.seg(hub * nf, mid * nf, nf * 0.010, nf * 0.014, c * 0.75, c, 0.35, 0.0);
        cv.seg(mid * nf, tip * nf, nf * 0.014, nf * 0.0012, c, c * 1.15 + Vec3::new(0.02, 0.015, 0.0), 0.35, 0.0);
    }
    cv.seg(Vec2::new(0.5, 0.0) * nf, hub * nf, nf * 0.03, nf * 0.03, Vec3::new(0.14, 0.11, 0.07), Vec3::new(0.16, 0.13, 0.08), 0.0, 0.0);
    cv.into_cutout()
}

/// A banana leaf for a strip `BANANA_ASPECT` times as wide as long: a broad oblong blade on a stout
/// midrib, its veins running straight out to the margin, torn along them here and there by the wind.
fn banana_blade(n: usize, seed: u64) -> Layer {
    let mut cv = Canvas::new(n, false);
    let rng = Rng::new(seed);
    let nf = n as f32;
    let m = |w: Vec2| Vec2::new(nf * (0.5 + w.x / BANANA_ASPECT), nf * w.y);
    let strips = 150;
    let mut tear = [0.0f32; 2];
    for k in 0..strips {
        let t = 0.13 + 0.86 * k as f32 / strips as f32;
        let u = (t - 0.13) / 0.86;
        let hw = 0.142 * (u.powf(0.45) * (1.0 - u).powf(0.33) / 0.70).min(1.0);
        for (si, sgn) in [-1.0f32, 1.0].into_iter().enumerate() {
            // a tear runs from the margin in to the midrib and leaves a gap a strip or two wide
            if rng.next() < 0.055 {
                tear[si] = rng.range(1.0, 2.6);
            }
            if tear[si] > 0.0 {
                tear[si] -= 1.0;
                continue;
            }
            let r = rng.next();
            let c = Vec3::new(0.060, 0.135, 0.026).lerp(Vec3::new(0.090, 0.170, 0.034), r) * if k % 2 == 0 { 0.94 } else { 1.04 };
            let tip = Vec2::new(sgn * hw * rng.range(0.95, 1.0), t + 0.012);
            let rad = nf * 0.86 / strips as f32 * 0.72;
            cv.seg(m(Vec2::new(0.0, t)), m(tip), rad, rad * 0.9, c * 0.95, c * 1.05, 0.7, 0.0);
        }
    }
    let rib = Vec3::new(0.16, 0.20, 0.07);
    cv.seg(m(Vec2::new(0.0, 0.0)), m(Vec2::new(0.0, 0.985)), nf * 0.020, nf * 0.004, rib * 0.85, rib * 1.1, 0.25, 0.0);
    cv.into_cutout()
}

/// Size of the leaves on the four broadleaf tree cards, against a twig drawn at full size.
pub const BOUGH: f32 = 0.70;

pub fn build_leaves(n: usize) -> Vec<Layer> {
    let twig = Vec3::new(0.075, 0.055, 0.04);
    let jobs: Vec<Box<dyn Fn() -> Layer + Send + Sync>> = vec![
        Box::new(move || {
            twig_cluster(n, TwigCfg {
                fine: BOUGH,
                style: LeafStyle { kind: LeafKind::Oak, col: Vec3::new(0.050, 0.115, 0.026), vein: Vec3::new(0.12, 0.19, 0.06), fold: 0.22, veins: 7.0, photo: Some(LeafSet::Oak) },
                leaf_len: (0.088, 0.128), spacing: 0.050, spread: (0.55, 1.15), petiole: 0.012, opposite: false, side_twigs: 0.85, twig_col: twig, hue_var: 0.10,
            }, 11)
        }),
        Box::new(move || {
            twig_cluster(n, TwigCfg {
                fine: BOUGH,
                style: LeafStyle { kind: LeafKind::Birch, col: Vec3::new(0.085, 0.165, 0.034), vein: Vec3::new(0.15, 0.22, 0.07), fold: 0.18, veins: 8.0, photo: Some(LeafSet::Birch) },
                leaf_len: (0.075, 0.105), spacing: 0.046, spread: (0.6, 1.3), petiole: 0.035, opposite: false, side_twigs: 0.8, twig_col: Vec3::new(0.10, 0.07, 0.055), hue_var: 0.12,
            }, 12)
        }),
        Box::new(move || {
            twig_cluster(n, TwigCfg {
                fine: BOUGH,
                style: LeafStyle { kind: LeafKind::Beech, col: Vec3::new(0.058, 0.135, 0.030), vein: Vec3::new(0.12, 0.20, 0.06), fold: 0.2, veins: 9.0, photo: Some(LeafSet::Beech) },
                leaf_len: (0.085, 0.115), spacing: 0.044, spread: (0.7, 1.0), petiole: 0.012, opposite: false, side_twigs: 0.62, twig_col: twig, hue_var: 0.08,
            }, 13)
        }),
        Box::new(move || {
            twig_cluster(n, TwigCfg {
                fine: BOUGH,
                style: LeafStyle { kind: LeafKind::Maple, col: Vec3::new(0.066, 0.135, 0.028), vein: Vec3::new(0.14, 0.20, 0.06), fold: 0.12, veins: 0.0, photo: Some(LeafSet::Maple) },
                leaf_len: (0.120, 0.160), spacing: 0.085, spread: (0.7, 1.1), petiole: 0.055, opposite: true, side_twigs: 1.0, twig_col: Vec3::new(0.14, 0.08, 0.06), hue_var: 0.10,
            }, 14)
        }),
        Box::new(move || pine_spray(n, 15)),
        Box::new(move || spruce_spray(n, 16)),
        Box::new(move || {
            twig_cluster(n, TwigCfg {
                fine: 1.0,
                style: LeafStyle { kind: LeafKind::Ovate, col: Vec3::new(0.066, 0.14, 0.032), vein: Vec3::new(0.13, 0.20, 0.07), fold: 0.2, veins: 7.0, photo: Some(LeafSet::Shrub) },
                leaf_len: (0.19, 0.26), spacing: 0.08, spread: (0.6, 1.1), petiole: 0.02, opposite: false, side_twigs: 0.6, twig_col: twig, hue_var: 0.12,
            }, 17)
        }),
        Box::new(move || fern_frond(n, 18)),
        Box::new(move || grass_tuft(n, 19)),
        Box::new(move || flower_plant(n, LeafSet::Daisy, (0.115, 0.150), 6, 20)),
        Box::new(move || flower_plant(n, LeafSet::Yellow, (0.110, 0.140), 7, 21)),
        Box::new(move || herb_rosette(n, 22)),
        Box::new(move || dead_twigs(n, 23)),
        Box::new(move || single_leaf(n, LeafStyle { kind: LeafKind::Oak, col: Vec3::new(0.050, 0.115, 0.026), vein: Vec3::new(0.12, 0.19, 0.06), fold: 0.22, veins: 7.0, photo: Some(LeafSet::Oak) }, 0.90, 0.06, 31)),
        Box::new(move || single_leaf(n, LeafStyle { kind: LeafKind::Birch, col: Vec3::new(0.085, 0.165, 0.034), vein: Vec3::new(0.15, 0.22, 0.07), fold: 0.18, veins: 8.0, photo: Some(LeafSet::Birch) }, 0.70, 0.27, 32)),
        Box::new(move || single_leaf(n, LeafStyle { kind: LeafKind::Beech, col: Vec3::new(0.058, 0.135, 0.030), vein: Vec3::new(0.12, 0.20, 0.06), fold: 0.2, veins: 9.0, photo: Some(LeafSet::Beech) }, 0.86, 0.10, 33)),
        Box::new(move || single_leaf(n, LeafStyle { kind: LeafKind::Maple, col: Vec3::new(0.066, 0.135, 0.028), vein: Vec3::new(0.14, 0.20, 0.06), fold: 0.12, veins: 0.0, photo: Some(LeafSet::Maple) }, 0.74, 0.02, 34)),
        Box::new(move || single_leaf(n, LeafStyle { kind: LeafKind::Ovate, col: Vec3::new(0.066, 0.14, 0.032), vein: Vec3::new(0.13, 0.20, 0.07), fold: 0.2, veins: 7.0, photo: Some(LeafSet::Shrub) }, 0.86, 0.10, 35)),
        Box::new(move || needle_shoot(n, 31)),
        Box::new(move || fir_spray(n, 41)),
        Box::new(move || larch_spray(n, 42)),
        Box::new(move || palm_frond(n, 43)),
        Box::new(move || fan_leaf(n, 44)),
        Box::new(move || acacia_spray(n, 45)),
        Box::new(move || {
            twig_cluster(n, TwigCfg {
                fine: 1.0,
                style: LeafStyle { kind: LeafKind::Lance, col: Vec3::new(0.066, 0.150, 0.030), vein: Vec3::new(0.14, 0.20, 0.06), fold: 0.28, veins: 0.0, photo: Some(LeafSet::Willow) },
                leaf_len: (0.20, 0.29), spacing: 0.075, spread: (0.35, 0.75), petiole: 0.008, opposite: false, side_twigs: 0.65, twig_col: Vec3::new(0.11, 0.15, 0.04), hue_var: 0.10,
            }, 46)
        }),
        Box::new(move || heather_sprig(n, 47)),
        Box::new(move || {
            twig_cluster(n, TwigCfg {
                fine: 1.0,
                style: LeafStyle { kind: LeafKind::Limp, col: Vec3::new(0.072, 0.142, 0.042), vein: Vec3::new(0.15, 0.21, 0.08), fold: 0.2, veins: 0.0, photo: Some(LeafSet::Willow) },
                leaf_len: (0.065, 0.21), spacing: 0.025, spread: (0.15, 0.95), petiole: 0.008, opposite: false, side_twigs: 0.55, twig_col: Vec3::new(0.105, 0.110, 0.050), hue_var: 0.24,
            }, 48)
        }),
        Box::new(move || sword_rosette(n, 49)),
        Box::new(move || banana_blade(n, 50)),
    ];
    jobs.par_iter().map(|j| j()).collect()
}

/// Bilinear sample of a layer's A and B images (used by the impostor baker).
pub fn sample(l: &Layer, u: f32, v: f32) -> ([f32; 4], [f32; 4]) {
    let n = l.n as i32;
    let x = u * l.n as f32 - 0.5;
    let y = v * l.n as f32 - 0.5;
    let (xi, yi) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - xi as f32, y - yi as f32);
    let mut a = [0.0; 4];
    let mut b = [0.0; 4];
    for (dx, dy, w) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
        let i = ((yi + dy).rem_euclid(n) * n + (xi + dx).rem_euclid(n)) as usize;
        for c in 0..4 {
            a[c] += l.a[i][c] * w;
            b[c] += l.b[i][c] * w;
        }
    }
    (a, b)
}

/// Half-resolution copy of a layer (cheap prefilter for the impostor baker).
pub fn half(l: &Layer) -> Layer {
    let h = l.n / 2;
    let mut a = vec![[0.0f32; 4]; h * h];
    let mut b = vec![[0.0f32; 4]; h * h];
    for y in 0..h {
        for x in 0..h {
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let i = (y * 2 + dy) * l.n + x * 2 + dx;
                for c in 0..4 {
                    a[y * h + x][c] += l.a[i][c] * 0.25;
                    b[y * h + x][c] += l.b[i][c] * 0.25;
                }
            }
        }
    }
    Layer { n: h, a, b }
}

#[cfg(test)]
mod relief_tests {
    /// The shader keeps its own copy of the relief depths: it must be the table above.
    #[test]
    fn shader_relief_table_matches() {
        let src = include_str!("../shaders/veg.wgsl");
        let a = src.find("var d = array<f32, 18>(").expect("relief table in veg.wgsl") + 23;
        let b = a + src[a..].find(")").unwrap();
        let vals: Vec<f32> = src[a..b].split(",").map(|x| x.trim().parse().unwrap()).collect();
        assert_eq!(vals.as_slice(), &super::SURF_RELIEF_M[..]);
    }
}
