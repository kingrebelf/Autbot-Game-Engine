//! Textures baked for each character: the skin's albedo, normal and occlusion-roughness-metal maps in the uv
//! layout of uv.rs, the eyes' iris and sclera, and the eyelashes' strands. All procedural, from the 3D position
//! of each texel, so the same profile gives the same bytes.
//!
//! - **Albedo** (sRGB): the regional colour of tone.rs (melanin and haemoglobin, redder cheeks, nose, ears and lips,
//!   darker under the eyes, freckles, age spots, stubble), interpolated from the vertices, then per texel: pores a
//!   shade darker, fine mottling, thread veins on the nose and cheeks, faint blue veins at the temples, the inner
//!   wrists and the neck.
//! - **Normal** (tangent space, glTF: +x along u, +y against v): the gradient of a height field in metres: pores
//!   (pits about 0.4 mm apart, larger and deeper on the nose and the cheeks, finer elsewhere), the skin's grain,
//!   and wrinkles by age (forehead lines, crow's feet, the folds from the nose to the mouth, lines under the eyes,
//!   the frown lines, lines across the lips and the neck), the eyelid crease and the lip's border.
//! - **ORM** (glTF: occlusion in red, roughness in green, metal in blue): occlusion from the mesh's concavity
//!   (eye sockets, nostrils, the corners of the mouth, ears) and the height field's grooves; roughness oilier on
//!   the forehead and the nose, drier on the cheeks, wet on the lips and the lid margins, rougher in pores.
//!
//! Sizes by detail: crowd 512, standard 2048, hero 4096 (eyes 256 / 1024 / 1024). Texels are filled one band of
//! rows per job on the generator's own thread pool; islands are then padded by copying their edge texels outwards
//! so mip maps do not bleed the background into the skin. Encoded as JPEG (quality 92) to keep files small.

use super::body::Body;
use super::profile::Resolved;
use super::tone::{lip_mask, noise};
use super::uv::{Kind, Unwrap};
use glam::{Vec2, Vec3};
use rayon::prelude::*;

/// An image written into the .glb.
#[derive(Clone)]
pub struct Image {
    pub name: &'static str,
    /// JPEG or PNG bytes
    pub bytes: Vec<u8>,
    pub mime: &'static str,
}

/// Atlas sides of the skin and the eyes for a detail level.
pub fn sizes(detail: &str) -> (u32, u32) {
    match detail {
        "crowd" => (512, 256),
        "hero" => (4096, 1024),
        _ => (2048, 512),
    }
}

fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn gauss(d2: f32, s: f32) -> f32 {
    (-d2 / (2.0 * s * s)).exp()
}

fn to_srgb(x: f32) -> u8 {
    let x = x.clamp(0.0, 1.0);
    let s = if x <= 0.0031308 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}
fn unorm(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// How old the skin looks, 0..1: the wrinkles' depth.
pub fn wrinkle_age(r: &Resolved) -> f32 {
    (sstep(22.0, 80.0, r.age) * 0.75 + r.weathering * 0.35).clamp(0.0, 1.0)
}

/// The face's wrinkles, folds and creases as a height in metres (negative: a groove), at a head-local point (head
/// units). `age` 0..1 from `wrinkle_age`. Also used for the expression lines of the blend shapes (face.rs).
pub fn wrinkles(b: &Body, q: Vec3, age: f32) -> f32 {
    let m = &b.marks;
    let hh = m.head.hh;
    let mut h = 0.0f32;
    let groove = |d: f32, w: f32| gauss(d * d, w);
    // forehead lines: grooves across, 15 mm apart, waving a little
    let fore = sstep(0.12, 0.18, q.y) * (1.0 - sstep(0.33, 0.4, q.y)) * (1.0 - sstep(0.18, 0.28, q.x.abs())) * sstep(0.0, 0.08, q.z);
    if fore > 0.0 {
        let ph = q.y * 95.0 + (q.x * 7.0).sin() * 0.8 + (q.x * 23.0).sin() * 0.15;
        let line = groove(ph.sin(), 0.22) * (0.6 + 0.4 * (q.x * 11.0 + q.y * 30.0).sin().abs());
        h -= fore * line * (0.00005 + 0.00032 * age);
    }
    // frown lines between the brows
    let gl = (1.0 - sstep(0.02, 0.06, (q.x.abs() - 0.03).abs())) * sstep(0.04, 0.08, q.y) * (1.0 - sstep(0.14, 0.18, q.y)) * sstep(0.0, 0.05, q.z);
    h -= gl * 0.00022 * age;
    for sd in [1.0f32, -1.0] {
        let eye = m.head.local(m.eyes[if sd > 0.0 { 0 } else { 1 }]);
        let re = m.eye_r / hh;
        // crow's feet: rays from the outer corner
        let corner = Vec3::new(sd * (eye.x.abs() + re * 1.25), eye.y - 0.01, eye.z - 0.03);
        let d = q - corner;
        if d.x * sd > 0.0 && age > 0.0 {
            let near = gauss(d.length_squared(), 0.045) * sstep(0.0, 0.02, d.x * sd);
            let rays = groove((d.y.atan2(d.x * sd) * 7.0).sin(), 0.3);
            h -= near * rays * 0.00028 * age;
        }
        // under the eye: arcs below the lower lid
        let de = q - eye;
        let rr = (de.x * de.x + de.y * de.y).sqrt();
        let below = sstep(0.0, -0.02, de.y) * sstep(-0.12, -0.05, de.y) * (1.0 - sstep(re * 1.3, re * 2.6, de.x.abs()));
        h -= below * groove((rr / re - 1.75) * 5.0, 0.6) * (0.00006 + 0.00022 * age);
        // the upper lid's crease: a fold above the open lid
        let lid = sstep(0.01, 0.025, de.y) * (1.0 - sstep(re * 0.8, re * 1.25, de.x.abs()));
        h -= lid * groove((rr / re - 1.32) * 9.0, 0.45) * (0.00025 + 0.0002 * age);
        // the fold from beside the nose to past the corner of the mouth
        let a = Vec3::new(sd * 0.075, -0.19, 0.13);
        let bb = Vec3::new(sd * 0.14, -0.37, 0.065);
        let t = ((q - a).dot(bb - a) / (bb - a).length_squared()).clamp(0.0, 1.0);
        let dl = (q - (a + (bb - a) * t)).length();
        h -= groove(dl, 0.008) * (0.0002 + 0.0009 * age) * (1.0 - 0.5 * t);
    }
    // lips: the border of the vermilion a little raised; fine vertical lines across them with age
    let lip = lip_mask(m, q);
    let border = lip * (1.0 - lip) * 4.0;
    h += border * 0.00012;
    h -= lip * groove(((q.x * 160.0).sin() + (q.x * 47.0).sin() * 0.3).abs(), 0.18) * 0.00004 * (0.4 + age);
    // the philtrum: a shallow groove under the nose
    let dm = q.y - m.mouth_v;
    let phil = sstep(0.02, 0.04, dm) * (1.0 - sstep(0.075, 0.1, dm)) * sstep(m.lip_w - 0.1, m.lip_w - 0.04, q.z);
    h -= phil * groove(q.x, 0.012) * 0.0004;
    h += phil * groove(q.x.abs() - 0.026, 0.008) * 0.00025;
    // rings across the neck
    let neck = sstep(-0.62, -0.7, q.y) * (1.0 - sstep(-1.0, -1.15, q.y)) * sstep(-0.1, 0.05, q.z);
    if neck > 0.0 {
        h -= neck * groove((q.y * 60.0).sin(), 0.25) * 0.0003 * age;
    }
    h
}

/// The skin's own height detail (metres) and its gradient: pores and grain, scaled by how dense pores are here.
fn pores(p: Vec3, q: Vec3, face: bool, seed: u32) -> (f32, f32) {
    // pores are larger and deeper on the nose and the cheeks, fine on the forehead, sparse on the body
    let dens = if face {
        let nose = gauss((q - Vec3::new(0.0, -0.15, 0.2)).length_squared(), 0.07);
        let cheek = gauss((Vec3::new(q.x.abs(), q.y, q.z) - Vec3::new(0.15, -0.16, 0.08)).length_squared(), 0.08);
        (0.45 + 0.7 * nose.max(cheek)).min(1.0)
    } else {
        0.35
    };
    let n1 = noise(p, 0.00042, seed + 101);
    let n2 = noise(p, 0.00075, seed + 102);
    let pit = sstep(0.62 - 0.12 * dens, 0.9, n1) + 0.5 * sstep(0.7, 0.95, n2) * dens;
    let grain = noise(p * Vec3::new(1.0, 2.6, 1.0), 0.0009, seed + 103) - 0.5;
    (-pit * 0.000045 * (0.5 + dens) + grain * 0.000025, pit.min(1.0))
}

/// Inputs per vertex of the unwrapped skin.
pub struct SkinIn<'a> {
    pub pos: &'a [Vec3],
    pub col: &'a [[f32; 4]],
    /// occlusion from the mesh's concavity, 0..1
    pub ao: &'a [f32],
}

/// The three skin maps, encoded.
pub fn bake_skin(r: &Resolved, b: &Body, s: &SkinIn, un: &Unwrap) -> Vec<Image> {
    let size = un.size as usize;
    let m = &b.marks;
    let hf = &m.head;
    let seed = r.seed as u32;
    let age = wrinkle_age(r);
    let rough0 = r.skin_roughness * 0.5 + 0.3;
    // triangles by band of rows
    const BAND: usize = 32;
    let nb = size.div_ceil(BAND);
    let mut buckets: Vec<Vec<u32>> = vec![vec![]; nb];
    let uvp = |v: u32| Vec2::from(un.uv[v as usize]) * size as f32;
    for (i, t) in un.tris.iter().enumerate() {
        let ys = t.map(|v| uvp(v).y);
        let lo = (ys[0].min(ys[1]).min(ys[2]).floor().max(0.0) as usize) / BAND;
        let hi = ((ys[0].max(ys[1]).max(ys[2]).ceil() as usize).min(size - 1)) / BAND;
        for bucket in buckets.iter_mut().take(hi + 1).skip(lo) {
            bucket.push(i as u32);
        }
    }
    let mut alb = vec![0u8; size * size * 3];
    let mut nor = vec![0u8; size * size * 3];
    let mut orm = vec![0u8; size * size * 3];
    let mut mask = vec![false; size * size];
    // per texel: its height (m) and island, for the normals of the second pass
    let mut hgt = vec![0.0f32; size * size];
    let mut isl_of = vec![u32::MAX; size * size];
    let row3 = size * 3;
    alb.par_chunks_mut(BAND * row3)
        .zip(hgt.par_chunks_mut(BAND * size))
        .zip(orm.par_chunks_mut(BAND * row3))
        .zip(mask.par_chunks_mut(BAND * size).zip(isl_of.par_chunks_mut(BAND * size)))
        .enumerate()
        .for_each(|(band, (((al, hg), or), (mk, io)))| {
            let y0 = band * BAND;
            let rows = mk.len() / size;
            for &ti in &buckets[band] {
                let t = un.tris[ti as usize];
                let island = un.tri_island[ti as usize];
                let isl = &un.islands[island as usize];
                let face = isl.kind != Kind::Body;
                let [a, bq, c] = t.map(uvp);
                let area = (bq - a).perp_dot(c - a);
                if area.abs() < 1e-12 {
                    continue;
                }
                let xlo = a.x.min(bq.x).min(c.x).floor().max(0.0) as usize;
                let xhi = (a.x.max(bq.x).max(c.x).ceil() as usize).min(size - 1);
                let ylo = (a.y.min(bq.y).min(c.y).floor().max(y0 as f32) as usize).max(y0);
                let yhi = (a.y.max(bq.y).max(c.y).ceil() as usize).min(y0 + rows - 1);
                if ylo > yhi {
                    continue;
                }
                for y in ylo..=yhi {
                    for x in xlo..=xhi {
                        let p2 = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                        let w0 = (bq - p2).perp_dot(c - p2) / area;
                        let w1 = (c - p2).perp_dot(a - p2) / area;
                        let w2 = 1.0 - w0 - w1;
                        let e = -0.02;
                        if w0 < e || w1 < e || w2 < e {
                            continue;
                        }
                        let (i0, i1, i2) = (t[0] as usize, t[1] as usize, t[2] as usize);
                        let p = s.pos[i0] * w0 + s.pos[i1] * w1 + s.pos[i2] * w2;
                        let col = [0, 1, 2].map(|k| s.col[i0][k] * w0 + s.col[i1][k] * w1 + s.col[i2][k] * w2);
                        let ao_v = s.ao[i0] * w0 + s.ao[i1] * w1 + s.ao[i2] * w2;
                        let q = hf.local(p);
                        let in_head = q.y > -1.2 && q.length() < 1.3;
                        let (hp, pit) = pores(p, q, face, seed);
                        let h0 = hp + if in_head { wrinkles(b, q, age) } else { 0.0 };
                        // albedo detail
                        let mottle = noise(p, 0.0016, seed + 111) - 0.5;
                        let mut k = [1.0f32; 3];
                        let dark = 1.0 - pit * 0.12 + mottle * 0.06;
                        for kk in k.iter_mut() {
                            *kk *= dark;
                        }
                        if in_head {
                            // thread veins on the nose and the cheeks, more with weathering
                            let nc = gauss((q - Vec3::new(0.0, -0.17, 0.19)).length_squared(), 0.06).max(gauss((Vec3::new(q.x.abs(), q.y, q.z) - Vec3::new(0.14, -0.15, 0.08)).length_squared(), 0.05));
                            let thread = if nc > 0.02 { sstep(0.9, 0.97, 1.0 - (noise(p * Vec3::new(1.0, 1.7, 1.0), 0.0035, seed + 113) - 0.5).abs() * 2.0) * nc * (0.2 + r.weathering) } else { 0.0 };
                            k[0] *= 1.0 + thread * 0.12;
                            k[1] *= 1.0 - thread * 0.12;
                            k[2] *= 1.0 - thread * 0.08;
                            // temples: faint blue veins
                            let temple = gauss((Vec3::new(q.x.abs(), q.y, q.z) - Vec3::new(0.3, 0.08, -0.08)).length_squared(), 0.06);
                            let vein = if temple > 0.02 { sstep(0.93, 0.98, 1.0 - (noise(p, 0.006, seed + 117) - 0.5).abs() * 2.0) * temple * (1.0 - r.melanin) } else { 0.0 };
                            k[0] *= 1.0 - vein * 0.08;
                            k[1] *= 1.0 - vein * 0.03;
                            k[2] *= 1.0 + vein * 0.05;
                            // the caruncle: the small pink, wet mound in the inner corner of each eye
                            for c in m.eyes {
                                let e = hf.local(c);
                                let re = m.eye_r / hf.hh;
                                let ic = Vec3::new(e.x - e.x.signum() * re * 1.02, e.y - re * 0.12, e.z - re * 0.25);
                                let car = gauss((q - ic).length_squared(), re * 0.22);
                                k[0] *= 1.0 + car * 0.25;
                                k[1] *= 1.0 - car * 0.22;
                                k[2] *= 1.0 - car * 0.12;
                            }
                        }
                        // roughness: oily T-zone, drier cheeks, wet lips and lid margins
                        let mut rough = rough0 + if face { 0.0 } else { 0.06 };
                        if in_head {
                            let tz = (1.0 - sstep(0.08, 0.16, q.x.abs())) * sstep(-0.25, -0.15, q.y) * (1.0 - sstep(0.35, 0.4, q.y));
                            rough -= tz * 0.14;
                            let cheek = gauss((Vec3::new(q.x.abs(), q.y, q.z) - Vec3::new(0.17, -0.13, 0.05)).length_squared(), 0.06);
                            rough += cheek * 0.06;
                            let lip = lip_mask(m, q);
                            rough = rough + (0.32 - rough) * lip;
                            for c in m.eyes {
                                let d = (p - c).length() / m.eye_r;
                                let margin = 1.0 - sstep(1.06, 1.3, d);
                                rough = rough + (0.12 - rough) * margin;
                            }
                        }
                        rough += pit * 0.06;
                        let groove = (-(h0 - hp) / 0.0006).clamp(0.0, 1.0);
                        let ao = ao_v * (1.0 - 0.25 * pit) * (1.0 - 0.35 * groove);
                        let o = ((y - y0) * size + x) * 3;
                        al[o] = to_srgb(col[0] * k[0]);
                        al[o + 1] = to_srgb(col[1] * k[1]);
                        al[o + 2] = to_srgb(col[2] * k[2]);
                        hg[(y - y0) * size + x] = h0;
                        io[(y - y0) * size + x] = island;
                        or[o] = unorm(ao);
                        or[o + 1] = unorm(rough);
                        or[o + 2] = 0;
                        mk[(y - y0) * size + x] = true;
                    }
                }
            }
        });
    // normals: the slope of the height between neighbouring texels of the same island (one-sided at its edges),
    // in the island's projection (+x along u, +y against v, as glTF's tangent space has it)
    nor.par_chunks_mut(row3).enumerate().for_each(|(y, row)| {
        for x in 0..size {
            let i = y * size + x;
            let id = isl_of[i];
            if id == u32::MAX {
                continue;
            }
            let at = |xx: i64, yy: i64| -> Option<f32> {
                if xx < 0 || yy < 0 || xx >= size as i64 || yy >= size as i64 {
                    return None;
                }
                let j = yy as usize * size + xx as usize;
                (isl_of[j] == id).then_some(hgt[j])
            };
            let (xi, yi) = (x as i64, y as i64);
            let slope = |a: Option<f32>, b: Option<f32>| -> f32 {
                match (a, b) {
                    (Some(a), Some(b)) => (b - a) * 0.5,
                    (None, Some(b)) => b - hgt[i],
                    (Some(a), None) => hgt[i] - a,
                    _ => 0.0,
                }
            };
            let k = un.islands[id as usize].scale;
            let du = slope(at(xi - 1, yi), at(xi + 1, yi)) * k;
            let dv = slope(at(xi, yi - 1), at(xi, yi + 1)) * k;
            let tn = Vec3::new(-du, dv, 1.0).normalize();
            row[x * 3] = unorm(tn.x * 0.5 + 0.5);
            row[x * 3 + 1] = unorm(tn.y * 0.5 + 0.5);
            row[x * 3 + 2] = unorm(tn.z * 0.5 + 0.5);
        }
    });
    drop(hgt);
    drop(isl_of);
    let pad = if size <= 512 { 3 } else { 6 };
    dilate(&mut [&mut alb, &mut nor, &mut orm], &mut mask, size, pad);
    // texels nobody uses: the average of the nearest skin (push-pull), so the coarse mip levels the renderer
    // samples a metre away do not blend black into thin parts of the atlas (the walls of the eye sockets, the
    // nostrils, the lips' inner edge); normals flat
    let (alb_f, orm_f) = rayon::join(|| fill_empty(&alb, &mask, size), || fill_empty(&orm, &mask, size));
    alb.par_chunks_exact_mut(3).zip(orm.par_chunks_exact_mut(3)).zip(nor.par_chunks_exact_mut(3)).enumerate().for_each(|(i, ((a, o), n))| {
        if !mask[i] {
            a.copy_from_slice(&alb_f[i]);
            o.copy_from_slice(&orm_f[i]);
            n.copy_from_slice(&[128, 128, 255]);
        }
    });
    let enc = |name: &'static str, px: &[u8]| Image { name, bytes: jpeg(px, size as u32), mime: "image/jpeg" };
    let ((a, n), o) = rayon::join(|| rayon::join(|| enc("skin_albedo", &alb), || enc("skin_normal", &nor)), || enc("skin_orm", &orm));
    vec![a, n, o]
}

/// For every texel: the average colour of the used texels in the smallest power-of-two block around it that has
/// any (a push-pull fill; used texels keep their own).
fn fill_empty(px: &[u8], mask: &[bool], size: usize) -> Vec<[u8; 3]> {
    // pyramid of sums and counts from 2x2 blocks up (level 0, the texels themselves, is not stored)
    let half = (size / 2).max(1);
    let first: Vec<[f32; 4]> = (0..half * half)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % half * 2, i / half * 2);
            let mut a = [0.0f32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let j = (y + dy).min(size - 1) * size + (x + dx).min(size - 1);
                if mask[j] {
                    for k in 0..3 {
                        a[k] += px[j * 3 + k] as f32;
                    }
                    a[3] += 1.0;
                }
            }
            a
        })
        .collect();
    let mut levels: Vec<(usize, Vec<[f32; 4]>)> = vec![(half, first)];
    while levels.last().unwrap().0 > 1 {
        let (n, prev) = levels.last().unwrap();
        let (n, m) = (*n, n / 2);
        let next: Vec<[f32; 4]> = (0..m * m)
            .into_par_iter()
            .map(|i| {
                let (x, y) = (i % m * 2, i / m * 2);
                let mut a = [0.0f32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let v = prev[(y + dy) * n + x + dx];
                    for k in 0..4 {
                        a[k] += v[k];
                    }
                }
                a
            })
            .collect();
        levels.push((m, next));
    }
    (0..size * size)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % size, i / size);
            if mask[i] {
                return [px[i * 3], px[i * 3 + 1], px[i * 3 + 2]];
            }
            for (l, (n, v)) in levels.iter().enumerate() {
                let c = v[(y >> (l + 1)) * n + (x >> (l + 1))];
                if c[3] > 0.0 {
                    return [0, 1, 2].map(|k| (c[k] / c[3]).round().clamp(0.0, 255.0) as u8);
                }
            }
            [128, 128, 128]
        })
        .collect()
}

/// Copy edge texels outwards `n` times, so filtering and mip maps near an island's edge see skin.
fn dilate(maps: &mut [&mut Vec<u8>], mask: &mut [bool], size: usize, n: usize) {
    for _ in 0..n {
        let old = &*mask;
        let add: Vec<(usize, usize)> = (0..size)
            .into_par_iter()
            .flat_map_iter(|y| {
                (0..size).filter_map(move |x| {
                    let i = y * size + x;
                    if old[i] {
                        return None;
                    }
                    for (dx, dy) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1), (1, -1), (-1, 1)] {
                        let (xx, yy) = (x as i32 + dx, y as i32 + dy);
                        if xx >= 0 && yy >= 0 && (xx as usize) < size && (yy as usize) < size && old[yy as usize * size + xx as usize] {
                            return Some((i, yy as usize * size + xx as usize));
                        }
                    }
                    None
                })
            })
            .collect();
        if add.is_empty() {
            break;
        }
        for (i, s) in add {
            for m in maps.iter_mut() {
                for k in 0..3 {
                    m[i * 3 + k] = m[s * 3 + k];
                }
            }
            mask[i] = true;
        }
    }
}

fn encode_rgb(rgb: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut out = vec![];
    let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
    e.encode(rgb, width, height, image::ExtendedColorType::Rgb8).expect("RGB atlas dimensions");
    out
}

// JPEG restart intervals reset DC prediction. Encode whole rows of 8x8 blocks independently
// and join their scans in order. Only use this for the encoder's baseline 4:4:4 layout with
// identical tables in every strip. Fall back to the ordinary encoder if that ever changes.
fn jpeg(rgb: &[u8], size: u32) -> Vec<u8> {
    const ROWS: u32 = 64;
    if size < 1024 || !size.is_multiple_of(ROWS) {
        return encode_rgb(rgb, size, size);
    }
    let strips: Vec<_> = rgb.par_chunks_exact((size * ROWS * 3) as usize)
        .map(|rows| encode_rgb(rows, size, ROWS)).collect();
    join_scans(&strips, size as u16, ROWS as u16).unwrap_or_else(|| encode_rgb(rgb, size, size))
}

fn join_scans(strips: &[Vec<u8>], size: u16, rows: u16) -> Option<Vec<u8>> {
    let first = strips.first()?;
    let mut pos = 2;
    let mut height = None;
    let scan = loop {
        let marker = first.get(pos..pos + 2)?;
        let len = u16::from_be_bytes(first.get(pos + 2..pos + 4)?.try_into().ok()?) as usize;
        match marker {
            [255, 192] if len == 17 && [11, 14, 17].iter().all(|k| first.get(pos + k) == Some(&0x11)) => height = Some(pos + 5),
            [255, 218] if len == 12 => break pos,
            [255, 224 | 219 | 196] => {}
            _ => return None,
        }
        pos += 2 + len;
    };
    let header = first.get(..scan + 14)?;
    let mut out = first[..scan].to_vec();
    let h = height?;
    out[h..h + 2].copy_from_slice(&size.to_be_bytes());
    out.extend_from_slice(&[255, 221, 0, 4]); // DRI in minimum coded units
    out.extend_from_slice(&((size / 8) * (rows / 8)).to_be_bytes());
    out.extend_from_slice(&header[scan..]);
    for (i, strip) in strips.iter().enumerate() {
        if i > 0 {
            out.extend_from_slice(&[255, 208 + ((i - 1) % 8) as u8]);
        }
        let data = strip.strip_prefix(header)?.strip_suffix(&[255, 217])?;
        out.extend_from_slice(data);
    }
    out.extend_from_slice(&[255, 217]);
    Some(out)
}

#[test]
fn restarted_scans_decode_like_a_single_scan() {
    let pixels: Vec<_> = (0..1024 * 1024 * 3).map(|i| (i ^ (i >> 11)) as u8).collect();
    let parallel = jpeg(&pixels, 1024);
    assert!(parallel.windows(2).any(|w| w == [255, 221]));
    let decode = |bytes: &[u8]| image::load_from_memory(bytes).unwrap().to_rgb8();
    assert!(decode(&parallel) == decode(&encode_rgb(&pixels, 1024, 1024)));
}

fn png_rgba(px: &[u8], w: u32, h: u32) -> Vec<u8> {
    use image::ImageEncoder;
    let mut out = vec![];
    let e = image::codecs::png::PngEncoder::new_with_quality(&mut out, image::codecs::png::CompressionType::Fast, image::codecs::png::FilterType::Sub);
    let _ = e.write_image(px, w, h, image::ExtendedColorType::Rgba8);
    out
}

/// Where a direction from the eye's centre (eye frame, +z out of the pupil) lands in the eye texture: an azimuthal
/// equidistant map round the front, so the iris is a disc in the middle and the back of the eye the rim.
pub fn eye_uv(d: Vec3) -> [f32; 2] {
    let a = d.z.clamp(-1.0, 1.0).acos() / std::f32::consts::PI;
    let t = d.y.atan2(d.x);
    [0.5 + 0.5 * a * t.cos(), 0.5 - 0.5 * a * t.sin()]
}

/// Iris half angle and pupil half angle (radians), shared with the eye mesh.
pub const IRIS_A: f32 = 0.52;
pub const PUPIL_A: f32 = 0.17;

/// The eye's albedo: pupil; iris with radial fibres, crypts, a lighter collarette, a darker limbal ring; a sclera
/// slightly yellow-grey with age, pinker and veined towards the corners.
pub fn bake_eye(iris: [f32; 3], age: f32, seed: u32, size: u32) -> Image {
    let n = size as usize;
    let mut px = vec![0u8; n * n * 3];
    let sclera = {
        let old = sstep(30.0, 80.0, age);
        [0.70 - 0.08 * old, 0.67 - 0.09 * old, 0.62 - 0.14 * old]
    };
    px.par_chunks_mut(n * 3).enumerate().for_each(|(y, row)| {
        for x in 0..n {
            let u = (x as f32 + 0.5) / n as f32 - 0.5;
            let v = -((y as f32 + 0.5) / n as f32 - 0.5);
            let rr = (u * u + v * v).sqrt() * 2.0;
            let a = rr.min(1.0) * std::f32::consts::PI;
            let t = v.atan2(u);
            let d = Vec3::new(a.sin() * t.cos(), a.sin() * t.sin(), a.cos());
            let c: [f32; 3] = if a < PUPIL_A {
                [0.003, 0.003, 0.003]
            } else if a < IRIS_A + 0.02 {
                let f = ((a - PUPIL_A) / (IRIS_A - PUPIL_A)).clamp(0.0, 1.0);
                // fibres: noise stretched along the radius; crypts: darker pits in the middle band
                let fib = noise(Vec3::new(t.cos() * 0.4, t.sin() * 0.4, f * 0.02), 0.012, seed + 201);
                let fib2 = noise(Vec3::new(t.cos(), t.sin(), f * 0.05) * 0.7, 0.012, seed + 202);
                let crypt = sstep(0.68, 0.85, noise(Vec3::new(t.cos() * 0.05, t.sin() * 0.05, f * 0.05), 0.006, seed + 203)) * sstep(0.25, 0.4, f) * (1.0 - sstep(0.7, 0.85, f));
                let collar = gauss((f - 0.3) * (f - 0.3), 0.06);
                let rim = sstep(0.82, 1.0, f);
                let pupil_edge = 1.0 - sstep(0.0, 0.06, f);
                let inner = [iris[0] * 1.6 + 0.06, iris[1] * 1.35 + 0.04, iris[2] * 0.7 + 0.01];
                let mut c = [0, 1, 2].map(|k| iris[k] + (inner[k] - iris[k]) * collar * 0.8);
                let k = (0.7 + 0.45 * fib + 0.25 * fib2) * (1.0 - 0.45 * crypt) * (1.0 - 0.75 * rim) * (1.0 - 0.6 * pupil_edge);
                for ch in c.iter_mut() {
                    *ch *= k;
                }
                // blend into the sclera across the limbus
                let out = sstep(IRIS_A - 0.01, IRIS_A + 0.02, a);
                [0, 1, 2].map(|k2| c[k2] * (1.0 - out) + sclera[k2] * 0.55 * out)
            } else {
                // vessels: thin lines that wander in from the corners (left and right), redder near the rim
                let side = d.x.abs();
                let vein = sstep(0.9, 0.975, 1.0 - (noise(d * Vec3::new(0.25, 1.0, 1.0), 0.06, seed + 211) - 0.5).abs() * 2.0) * sstep(0.95, 1.7, a) * (0.4 + 0.6 * side);
                let pink = sstep(1.3, 2.2, a) * 0.5 * side;
                let limbus = 1.0 - 0.35 * (1.0 - sstep(IRIS_A + 0.02, IRIS_A + 0.14, a));
                let fine = 0.97 + 0.06 * noise(d, 0.08, seed + 212);
                [sclera[0] * limbus * fine * (1.0 + 0.1 * pink), sclera[1] * limbus * fine * (1.0 - 0.45 * vein - 0.15 * pink), sclera[2] * limbus * fine * (1.0 - 0.5 * vein - 0.15 * pink)]
            };
            row[x * 3] = to_srgb(c[0]);
            row[x * 3 + 1] = to_srgb(c[1]);
            row[x * 3 + 2] = to_srgb(c[2]);
        }
    });
    Image { name: "eye_albedo", bytes: jpeg(&px, size), mime: "image/jpeg" }
}

/// Eyelash strands for alpha-tested cards: strands run along v (root at v = 0, tip at v = 1), tapering and
/// curling a little; dark colour, alpha the coverage.
pub fn bake_lashes(color: [f32; 3], seed: u32) -> Image {
    let (w, h) = (256usize, 64usize);
    let mut px = vec![0u8; w * h * 4];
    let c = [color[0] * 0.3 + 0.004, color[1] * 0.3 + 0.004, color[2] * 0.3 + 0.004].map(to_srgb);
    let strands = 46;
    for s in 0..strands {
        let r = |k: u32| noise(Vec3::new(s as f32 * 0.37, k as f32 * 0.11, 0.5), 0.05, seed + 300 + k);
        let x0 = (s as f32 + 0.2 + 0.6 * r(1)) / strands as f32 * w as f32;
        let lean = (r(2) - 0.5) * 14.0;
        let len = 0.65 + 0.35 * r(3);
        for y in 0..h {
            let t = y as f32 / h as f32;
            if t > len {
                break;
            }
            let x = x0 + lean * t * t;
            let width = 1.6 * (1.0 - t / len).powf(0.6) + 0.35;
            for xi in (x - 3.0).floor() as i32..=(x + 3.0).ceil() as i32 {
                let xx = xi.rem_euclid(w as i32) as usize;
                let cov = (width - (xi as f32 + 0.5 - x).abs()).clamp(0.0, 1.0);
                let o = (y * w + xx) * 4;
                let a = (px[o + 3] as f32 / 255.0).max(cov);
                px[o] = c[0];
                px[o + 1] = c[1];
                px[o + 2] = c[2];
                px[o + 3] = unorm(a);
            }
        }
    }
    Image { name: "lash_strands", bytes: png_rgba(&px, w as u32, h as u32), mime: "image/png" }
}

/// Occlusion per vertex from how far the surface lies below a smoothed copy of itself (eye sockets, nostrils,
/// the corners of the mouth, behind the ears): 1 open, lower in hollows.
pub fn concavity(pos: &[Vec3], nrm: &[Vec3], tris: &[[u32; 3]]) -> Vec<f32> {
    let n = pos.len();
    let mut nb: Vec<Vec<u32>> = vec![vec![]; n];
    for t in tris {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if !nb[a as usize].contains(&b) {
                nb[a as usize].push(b);
                nb[b as usize].push(a);
            }
        }
    }
    let mut sm = pos.to_vec();
    let mut out = vec![1.0f32; n];
    for pass in 0..12 {
        let old = sm.clone();
        sm.par_iter_mut().enumerate().for_each(|(i, s)| {
            if !nb[i].is_empty() {
                *s = nb[i].iter().map(|&j| old[j as usize]).sum::<Vec3>() / nb[i].len() as f32;
            }
        });
        if pass == 3 || pass == 11 {
            let k = if pass == 3 { 0.0025 } else { 0.006 };
            for i in 0..n {
                let d = (sm[i] - pos[i]).dot(nrm[i]);
                out[i] *= 1.0 - 0.45 * sstep(0.0, k, d);
            }
        }
    }
    out
}
