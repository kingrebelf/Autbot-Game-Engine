//! Tree impostors, baked on the CPU at startup.
//!
//! Each tree archetype's full-detail mesh is rasterised orthographically from
//! eight directions around the trunk plus straight down, using the same
//! procedural bark and leaf textures as the real mesh. The result is one
//! 1024x1024 atlas layer per tree:
//!
//!   A = albedo rgb + coverage, B = view-space normal.xy + translucency + AO
//!
//! Layout: eight 256x384 side views in a 4x2 grid, one 256x256 top view below.
//! The mid/far LODs draw these as billboards and light them with the same
//! shading code as the geometry, so colour and lighting match across the switch.

use crate::treegen::{Archetype, MAT_BARK, MAT_LEAF, MAT_TRIPLANAR};
use crate::vegtex::{half, sample, Layer};
use crate::noise::hashf;
use glam::{Vec2, Vec3};
use rayon::prelude::*;

pub const ATLAS: usize = 1024;
pub const TILE_W: usize = 256;
pub const TILE_H: usize = 384;
pub const VIEWS: usize = 8;
const SS: usize = 3;

/// Mip pyramids for the CPU rasteriser. Cut-out layers keep their coverage
/// at every level, so thin leaves and needles neither vanish nor clot.
pub fn pyramids(layers: &[Layer], cutout: bool) -> Vec<Vec<Layer>> {
    layers
        .par_iter()
        .map(|l| {
            let cov = crate::vegtex::coverage(&l.a);
            let mut mask = crate::vegtex::cutout_mask(&l.a);
            let mut v = vec![l.clone()];
            while v.last().unwrap().n > 8 {
                let last = v.last().unwrap();
                let h = if cutout {
                    let (a, b, m) = crate::vegtex::shrink_cutout(&last.a, &last.b, &mask, last.n, v.len() as u32, cov);
                    mask = m;
                    Layer { n: last.n / 2, a, b }
                } else {
                    half(last)
                };
                v.push(h);
            }
            v
        })
        .collect()
}

pub struct Target {
    pub w: usize,
    pub h: usize,
    pub depth: Vec<f32>,
    pub col: Vec<Vec3>,
    pub nrm: Vec<Vec3>,
    pub misc: Vec<Vec2>, // translucency, ao
}

/// Orthographic view of a mesh: a rectangle of `half` extents around `origin`
/// in the plane spanned by `right`/`up`, looking along `-fwd`.
pub struct View {
    pub right: Vec3,
    pub up: Vec3,
    pub fwd: Vec3, // towards the camera
    pub origin: Vec3,
    pub half: Vec2,
    /// apply the texture normal maps (close-up previews; the atlas keeps the smooth vertex normals)
    pub detail: bool,
}

pub fn raster(mesh: &crate::treegen::Mesh, view: &View, w: usize, h: usize, surf: &[Vec<Layer>], leaf: &[Vec<Layer>]) -> Target {
    let mut t = Target { w, h, depth: vec![f32::MIN; w * h], col: vec![Vec3::ZERO; w * h], nrm: vec![Vec3::ZERO; w * h], misc: vec![Vec2::ZERO; w * h] };
    let project = |p: Vec3| -> Vec3 {
        let q = p - view.origin;
        Vec3::new((0.5 + q.dot(view.right) / (2.0 * view.half.x)) * w as f32, (0.5 + q.dot(view.up) / (2.0 * view.half.y)) * h as f32, q.dot(view.fwd))
    };
    let unpack_n = |n: u32| Vec3::new((n & 0xff) as u8 as i8 as f32, ((n >> 8) & 0xff) as u8 as i8 as f32, ((n >> 16) & 0xff) as u8 as i8 as f32) / 127.0;
    let unpack_c = |c: u32| Vec3::new((c & 0xff) as f32, ((c >> 8) & 0xff) as f32, ((c >> 16) & 0xff) as f32) / 255.0;
    for tri in mesh.indices.chunks_exact(3) {
        let v = [&mesh.vertices[tri[0] as usize], &mesh.vertices[tri[1] as usize], &mesh.vertices[tri[2] as usize]];
        let wp = [Vec3::from(v[0].pos), Vec3::from(v[1].pos), Vec3::from(v[2].pos)];
        let p = [project(wp[0]), project(wp[1]), project(wp[2])];
        let area = (p[1].x - p[0].x) * (p[2].y - p[0].y) - (p[2].x - p[0].x) * (p[1].y - p[0].y);
        if area.abs() < 1e-5 {
            continue;
        }
        let x0 = p.iter().map(|q| q.x).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
        let x1 = (p.iter().map(|q| q.x).fold(f32::MIN, f32::max).ceil() as i64).clamp(0, w as i64 - 1) as usize;
        let y0 = p.iter().map(|q| q.y).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
        let y1 = (p.iter().map(|q| q.y).fold(f32::MIN, f32::max).ceil() as i64).clamp(0, h as i64 - 1) as usize;
        if x0 > x1 || y0 > y1 {
            continue;
        }
        if v[0].flags & crate::treegen::FLAG_NEAR != 0 {
            continue; // leaf-by-leaf foliage has a card twin, which is what is seen from afar
        }
        if crate::treegen::is_litter(v[0]) {
            continue; // the shed leaves on the ground are not part of the crown
        }
        let mat = v[0].flags & 0xff;
        let layer = ((v[0].flags >> 20) & 0xff) as usize;
        let uv = [Vec2::from(v[0].uv), Vec2::from(v[1].uv), Vec2::from(v[2].uv)];
        let uv_det = (uv[1].x - uv[0].x) * (uv[2].y - uv[0].y) - (uv[2].x - uv[0].x) * (uv[1].y - uv[0].y);
        let uv_area = uv_det.abs();
        let pyr = if mat == MAT_LEAF { leaf.get(layer) } else { surf.get(layer) };
        let Some(pyr) = pyr else { continue };
        let texels = (uv_area * (pyr[0].n * pyr[0].n) as f32 / area.abs()).sqrt().max(1.0);
        let lvl = (texels.log2().round() as usize).min(pyr.len() - 1);
        let tex = &pyr[lvl];
        let nr = [unpack_n(v[0].normal), unpack_n(v[1].normal), unpack_n(v[2].normal)];
        let cl = [unpack_c(v[0].color), unpack_c(v[1].color), unpack_c(v[2].color)];
        let ao = [((v[0].flags >> 8) & 0xff) as f32 / 255.0, ((v[1].flags >> 8) & 0xff) as f32 / 255.0, ((v[2].flags >> 8) & 0xff) as f32 / 255.0];
        // tangent frame of the triangle, for the detail normal
        let (e1, e2) = (wp[1] - wp[0], wp[2] - wp[0]);
        let (d1, d2) = (uv[1] - uv[0], uv[2] - uv[0]);
        let tan = ((e1 * d2.y - e2 * d1.y) / if uv_det.abs() > 1e-12 { uv_det } else { 1.0 }).normalize_or_zero();
        let bit = ((e2 * d1.x - e1 * d2.x) / if uv_det.abs() > 1e-12 { uv_det } else { 1.0 }).normalize_or_zero();
        let geo = e1.cross(e2).normalize_or_zero();
        for y in y0..=y1 {
            for x in x0..=x1 {
                let q = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let w0 = ((p[1].x - q.x) * (p[2].y - q.y) - (p[2].x - q.x) * (p[1].y - q.y)) / area;
                let w1 = ((p[2].x - q.x) * (p[0].y - q.y) - (p[0].x - q.x) * (p[2].y - q.y)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = p[0].z * w0 + p[1].z * w1 + p[2].z * w2;
                let i = y * w + x;
                if z <= t.depth[i] {
                    continue;
                }
                let tuv = uv[0] * w0 + uv[1] * w1 + uv[2] * w2;
                let mut n = (nr[0] * w0 + nr[1] * w1 + nr[2] * w2).normalize_or_zero();
                let tint = cl[0] * w0 + cl[1] * w1 + cl[2] * w2;
                let a = ao[0] * w0 + ao[1] * w1 + ao[2] * w2;
                let (ta, tb) = if mat == MAT_TRIPLANAR { sample(tex, tuv.x * 0.5, tuv.y * 0.5) } else { sample(tex, tuv.x, tuv.y) };
                let (col, tr, cav) = if mat == MAT_LEAF {
                    // (the small mips hold the share leaves cover: that share of the samples is leaf)
                    let cut = if lvl >= crate::vegtex::COVER_MIP as usize { 0.06 + 0.88 * hashf(x as i32 + tri[0] as i32 * 7, y as i32, 211) } else { 0.5 };
                    if ta[3] < cut {
                        continue;
                    }
                    // every leaf has a lean and a tone of its own, as in veg.wgsl
                    let (cx, cy) = ((tuv.x * 13.0).floor() as i32 + tri[0] as i32 * 3, (tuv.y * 13.0).floor() as i32);
                    n = (n + (Vec3::new(hashf(cx, cy, 213), hashf(cx, cy, 214), hashf(cx, cy, 215)) - 0.5) * 0.9).normalize_or_zero();
                    (Vec3::new(ta[0], ta[1], ta[2]) * tint * (0.82 + 0.36 * hashf(cx, cy, 216)), tb[2], 1.0)
                } else if mat == MAT_BARK || mat == MAT_TRIPLANAR {
                    (Vec3::new(ta[0], ta[1], ta[2]) * tint.x * if mat == MAT_BARK { 1.0 / crate::treegen::BARK_TINT } else { 1.0 }, 0.0, tb[3])
                } else {
                    (tint, 0.0, 1.0)
                };
                if view.detail && (mat == MAT_BARK || mat == MAT_LEAF) {
                    let tn = Vec3::new(tb[0] * 2.0 - 1.0, tb[1] * 2.0 - 1.0, 0.0);
                    let base = if mat == MAT_LEAF { if geo.dot(view.fwd) < 0.0 { -geo } else { geo } } else { n };
                    n = (tan * tn.x + bit * tn.y + base * (1.0 - tn.length_squared()).max(0.05).sqrt()).normalize_or_zero();
                }
                t.depth[i] = z;
                t.col[i] = col;
                t.nrm[i] = Vec3::new(n.dot(view.right), n.dot(view.up), n.dot(view.fwd));
                t.misc[i] = Vec2::new(tr, a * cav);
            }
        }
    }
    t
}

/// Downsample a supersampled view into an atlas tile and bleed colour outwards.
/// `out` receives albedo + coverage and normal + translucency + AO, `outc.b` the
/// depth of the surface in front of the card plane (0.5 = on the plane, +-0.5 = +-`reach` metres).
/// The card shows what the mesh shows, holes and all: a card that closed the gaps in a crown would be
/// a different tree from the mesh it takes over from.
fn resolve(t: &Target, view: &View, reach: f32, fill: bool, out: &mut Layer, outc: &mut Layer, ox: usize, oy: usize) {
    let (w, h) = (t.w / SS, t.h / SS);
    let mut a = vec![[0.0f32; 4]; w * h];
    let mut b = vec![[0.5f32, 0.5, 0.0, 1.0]; w * h];
    let mut z = vec![0.0f32; w * h];
    let mut nv = vec![Vec3::Z; w * h];
    for y in 0..h {
        for x in 0..w {
            let (mut c, mut n, mut m, mut cov, mut d) = (Vec3::ZERO, Vec3::ZERO, Vec2::ZERO, 0.0f32, 0.0f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let i = (y * SS + sy) * t.w + x * SS + sx;
                    if t.depth[i] > f32::MIN {
                        c += t.col[i];
                        n += t.nrm[i];
                        m += t.misc[i];
                        d += t.depth[i];
                        cov += 1.0;
                    }
                }
            }
            if cov > 0.0 {
                let c = c / cov;
                let mut n = n / cov;
                n.z = n.z.abs().max(0.15); // normals facing away are folded towards the viewer
                let m = m / cov;
                a[y * w + x] = [c.x, c.y, c.z, cov / (SS * SS) as f32];
                b[y * w + x] = [0.5, 0.5, m.x, m.y];
                nv[y * w + x] = n.normalize_or_zero();
                z[y * w + x] = d / cov;
            }
        }
    }
    // Crown fill, for the view from above only. Seen from the side the card shows what the mesh shows, holes
    // and all (a card that closed the gaps would be a different tree from the mesh it takes over from). From
    // above the leaf cards are mostly edge-on and the ground shows through everywhere, which a real crown,
    // many leaf layers deep, never allows: wherever the surroundings are mostly foliage the holes are closed
    // with the dark inside of the crown, set back behind the lit leaves.
    if fill {
        let fol: Vec<f32> = (0..w * h).map(|i| if a[i][3] > 0.0 && b[i][2] > 0.1 { 1.0 } else { 0.0 }).collect();
        let ones = vec![1.0f32; w * h];
        let r = 7;
        let dens = box_blur(&box_blur(&fol, &ones, w, h, r).0, &ones, w, h, r).0;
        let mean = |f: &dyn Fn(usize) -> f32| -> Vec<f32> {
            let src: Vec<f32> = (0..w * h).map(|i| f(i)).collect();
            let (m1, w1) = box_blur(&src, &fol, w, h, r);
            box_blur(&m1, &w1, w, h, r).0
        };
        let (mr, mg, mb, mz) = (mean(&|i| a[i][0]), mean(&|i| a[i][1]), mean(&|i| a[i][2]), mean(&|i| z[i]));
        for i in 0..w * h {
            let f = smooth((dens[i] - 0.40) / 0.20);
            let have = a[i][3];
            if f <= have || mr[i] + mg[i] + mb[i] <= 0.0 {
                continue;
            }
            let k = have / f; // share of the texel that the real leaves cover
            let inner = [mr[i] * 0.46, mg[i] * 0.46, mb[i] * 0.42];
            a[i] = [a[i][0] * k + inner[0] * (1.0 - k), a[i][1] * k + inner[1] * (1.0 - k), a[i][2] * k + inner[2] * (1.0 - k), f];
            b[i] = [0.5, 0.5, b[i][2] * k + 0.30 * (1.0 - k), b[i][3] * k + 0.42 * (1.0 - k)];
            nv[i] = (nv[i] * k + Vec3::Z * (1.0 - k)).normalize_or_zero();
            z[i] = z[i] * k + (mz[i] - 0.5) * (1.0 - k);
        }
    }
    // Crown relief: a blurred copy of the depth gives the lumps of the leaf masses. Its slope bends
    // the baked normals (so each clump has a lit and a shaded side) and hollows between clumps get darker.
    let blur = {
        let w0: Vec<f32> = a.iter().map(|p| if p[3] > 0.0 { 1.0 } else { 0.0 }).collect();
        box_blur(&z, &w0, w, h, 3).0
    };
    let px = Vec2::new(2.0 * view.half.x / w as f32, 2.0 * view.half.y / h as f32);
    let mut c = vec![[0.5f32, 0.0, 0.0, 1.0]; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if a[i][3] <= 0.0 {
                continue;
            }
            let at = |xx: i32, yy: i32| -> f32 {
                let j = yy.clamp(0, h as i32 - 1) as usize * w + xx.clamp(0, w as i32 - 1) as usize;
                if a[j][3] > 0.0 { blur[j] } else { blur[i] }
            };
            let foliage = smooth(b[i][2] * 3.0);
            let dx = ((at(x as i32 + 1, y as i32) - at(x as i32 - 1, y as i32)) / (2.0 * px.x)).clamp(-1.6, 1.6);
            let dy = ((at(x as i32, y as i32 + 1) - at(x as i32, y as i32 - 1)) / (2.0 * px.y)).clamp(-1.6, 1.6);
            let lump = Vec3::new(-dx, -dy, 1.0).normalize();
            let n = (nv[i] + lump * 0.9 * foliage).normalize_or_zero();
            let hollow = (blur[i] - z[i]).max(0.0);
            let ao = b[i][3] * (1.0 - foliage * (hollow * 0.45).min(0.5));
            b[i] = [n.x * 0.5 + 0.5, n.y * 0.5 + 0.5, b[i][2], ao];
            c[i][0] = (0.5 + z[i] / (2.0 * reach)).clamp(0.0, 1.0);
        }
    }
    // dilate colour/normal/depth into empty texels so mips and bilinear taps stay clean
    for _ in 0..10 {
        let (pa, pb, pc) = (a.clone(), b.clone(), c.clone());
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if pa[i][3] > 0.0 || pa[i][0] + pa[i][1] + pa[i][2] > 0.0 {
                    continue;
                }
                let (mut col, mut bb, mut cc, mut k) = ([0.0f32; 3], [0.0f32; 4], 0.0f32, 0.0f32);
                for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                    let (xx, yy) = (x as i32 + dx, y as i32 + dy);
                    if xx < 0 || yy < 0 || xx >= w as i32 || yy >= h as i32 {
                        continue;
                    }
                    let j = yy as usize * w + xx as usize;
                    if pa[j][0] + pa[j][1] + pa[j][2] > 0.0 {
                        for ch in 0..3 {
                            col[ch] += pa[j][ch];
                        }
                        for ch in 0..4 {
                            bb[ch] += pb[j][ch];
                        }
                        cc += pc[j][0];
                        k += 1.0;
                    }
                }
                if k > 0.0 {
                    a[i] = [col[0] / k, col[1] / k, col[2] / k, 0.0];
                    b[i] = [bb[0] / k, bb[1] / k, bb[2] / k, bb[3] / k];
                    c[i][0] = cc / k;
                }
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            out.a[(oy + y) * out.n + ox + x] = a[y * w + x];
            out.b[(oy + y) * out.n + ox + x] = b[y * w + x];
            outc.b[(oy + y) * out.n + ox + x] = c[y * w + x];
        }
    }
}

/// Separable box blur of `src` weighted by `wgt`: the weighted mean and the mean weight around each texel.
fn box_blur(src: &[f32], wgt: &[f32], w: usize, h: usize, r: i32) -> (Vec<f32>, Vec<f32>) {
    let pass = |src: &[f32], wgt: &[f32], horiz: bool| -> (Vec<f32>, Vec<f32>) {
        let (mut o, mut ow) = (vec![0.0f32; w * h], vec![0.0f32; w * h]);
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let (mut s, mut k) = (0.0, 0.0);
                for d in -r..=r {
                    let (xx, yy) = if horiz { (x + d, y) } else { (x, y + d) };
                    if xx < 0 || yy < 0 || xx >= w as i32 || yy >= h as i32 {
                        continue;
                    }
                    let j = yy as usize * w + xx as usize;
                    s += src[j] * wgt[j];
                    k += wgt[j];
                }
                let i = y as usize * w + x as usize;
                o[i] = if k > 0.0 { s / k } else { 0.0 };
                ow[i] = k / (2 * r + 1) as f32;
            }
        }
        (o, ow)
    };
    let (m1, w1) = pass(src, wgt, true);
    pass(&m1, &w1, false)
}

fn smooth(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The nine views of an archetype's impostor (eight around the trunk, then straight down).
fn views(info: &crate::treegen::ImpostorInfo) -> Vec<View> {
    let mut v: Vec<View> = (0..VIEWS)
        .map(|k| {
            let th = k as f32 / VIEWS as f32 * std::f32::consts::TAU;
            let fwd = Vec3::new(th.cos(), 0.0, th.sin());
            View { right: Vec3::Y.cross(fwd), up: Vec3::Y, fwd, origin: Vec3::new(0.0, (info.y0 + info.y1) * 0.5, 0.0), half: Vec2::new(info.radius, (info.y1 - info.y0) * 0.5), detail: false }
        })
        .collect();
    v.push(View { right: Vec3::X, up: Vec3::Z, fwd: Vec3::Y, origin: Vec3::new(0.0, info.top_y, 0.0), half: Vec2::splat(info.radius), detail: false });
    v
}

/// Returns the atlas layer (A, B) and the depth layer (in `.b`, red channel).
pub fn bake(arch: &Archetype, surf: &[Vec<Layer>], leaf: &[Vec<Layer>]) -> (Layer, Layer) {
    let info = arch.impostor.unwrap();
    let mut out = Layer { n: ATLAS, a: vec![[0.0; 4]; ATLAS * ATLAS], b: vec![[0.5, 0.5, 0.0, 1.0]; ATLAS * ATLAS] };
    let mut outc = Layer { n: ATLAS, a: vec![[0.0; 4]; ATLAS * ATLAS], b: vec![[0.5, 0.0, 0.0, 1.0]; ATLAS * ATLAS] };
    let vs = views(&info);
    let tiles: Vec<Target> = vs.par_iter().enumerate().map(|(k, v)| raster(&arch.lods[1], v, TILE_W * SS, if k == VIEWS { TILE_W } else { TILE_H } * SS, surf, leaf)).collect();
    for (k, t) in tiles.iter().enumerate() {
        if k == VIEWS {
            resolve(t, &vs[k], info.radius, true, &mut out, &mut outc, 0, TILE_H * 2);
        } else {
            resolve(t, &vs[k], info.radius, false, &mut out, &mut outc, (k % 4) * TILE_W, (k / 4) * TILE_H);
        }
    }
    (out, outc)
}

pub fn bake_all(archs: &[Archetype], surf: &[Layer], leaf: &[Layer]) -> (Vec<Layer>, Vec<Layer>) {
    let ps = pyramids(surf, false);
    let pl = pyramids(leaf, true);
    let trees: Vec<&Archetype> = archs.iter().filter(|a| a.impostor.is_some()).collect();
    trees.par_iter().map(|a| bake(a, &ps, &pl)).unzip()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::treegen::build_archetypes;
    use crate::vegtex::{build_leaves, build_surfaces};

    fn save(t: &Target, path: &str) {
        let sun = Vec3::new(-0.45, 0.62, 0.64).normalize();
        let mut img = image::RgbImage::new(t.w as u32, t.h as u32);
        for y in 0..t.h {
            for x in 0..t.w {
                let i = y * t.w + x;
                let c = if t.depth[i] > f32::MIN {
                    let n = t.nrm[i];
                    let ndl = n.dot(sun);
                    let tr = t.misc[i].x;
                    let lam = ndl.max(0.0) + tr * (0.25 + 0.3 * (-ndl).max(0.0));
                    t.col[i] * (lam * 3.0 + (0.45 + 0.35 * n.y) * t.misc[i].y)
                } else {
                    Vec3::new(0.35, 0.42, 0.5)
                };
                let e = |v: f32| ((v / (1.0 + v) * 1.6).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
                img.put_pixel(x as u32, (t.h - 1 - y) as u32, image::Rgb([e(c.x), e(c.y), e(c.z)]));
            }
        }
        img.save(path).unwrap();
    }

    /// CPU look at the generated assets without the renderer:
    /// `PREVIEW=oak,pine cargo test --release cpu_preview -- --ignored`
    /// writes the textures and orthographic close-ups to screenshots/round3/cpu/.
    #[test]
    #[ignore]
    fn cpu_preview() {
        let dir = "screenshots/round3/cpu";
        std::fs::create_dir_all(dir).unwrap();
        let want = std::env::var("PREVIEW").unwrap_or_else(|_| "oak".into());
        let t0 = std::time::Instant::now();
        let archs = build_archetypes();
        let t1 = t0.elapsed().as_secs_f32();
        let (surf, leaf) = (build_surfaces(crate::vegtex::SURF_SIZE), build_leaves(crate::vegtex::LEAF_SIZE));
        let t2 = t0.elapsed().as_secs_f32();
        println!("archetypes {t1:.2}s, textures {:.2}s", t2 - t1);
        for a in &archs {
            println!("{}: LOD tris {:?}", a.species.name, a.lods.iter().map(|m| m.triangles()).collect::<Vec<_>>());
        }
        if std::env::var("PREVIEW_TEX").is_ok() {
            for (name, set) in [("surf", &surf), ("leaf", &leaf)] {
                for (i, l) in set.iter().enumerate() {
                    let enc = |x: f32| (x.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
                    let mut img = image::RgbImage::new(l.n as u32, l.n as u32);
                    let mut nimg = image::RgbImage::new(l.n as u32, l.n as u32);
                    for y in 0..l.n {
                        for x in 0..l.n {
                            let p = l.a[y * l.n + x];
                            let q = l.b[y * l.n + x];
                            let cut = name == "leaf" && p[3] < 0.5;
                            let k = if name == "surf" { 3.0 } else { 2.5 };
                            img.put_pixel(x as u32, (l.n - 1 - y) as u32, if cut { image::Rgb([150, 160, 190]) } else { image::Rgb([enc(p[0] * k), enc(p[1] * k), enc(p[2] * k)]) });
                            // lit from the upper left, to judge the relief
                            let n = Vec3::new(q[0] * 2.0 - 1.0, q[1] * 2.0 - 1.0, 0.0);
                            let n = Vec3::new(n.x, n.y, (1.0 - n.length_squared()).max(0.0).sqrt());
                            let s = (n.dot(Vec3::new(-0.6, 0.5, 0.62)).max(0.0) * 0.9 + 0.15) * if name == "surf" { q[3] } else { 1.0 };
                            nimg.put_pixel(x as u32, (l.n - 1 - y) as u32, if cut { image::Rgb([40, 40, 60]) } else { image::Rgb([enc(s * s), enc(s * s), enc(s * s)]) });
                        }
                    }
                    img.save(format!("{dir}/{name}_{i}.png")).unwrap();
                    nimg.save(format!("{dir}/{name}_{i}_relief.png")).unwrap();
                }
            }
        }
        let (ps, pl) = (pyramids(&surf, false), pyramids(&leaf, true));
        for a in archs.iter().filter(|a| want.split(',').any(|w| w == a.species.name)) {
            let name = a.species.name;
            let h = a.species.height;
            let fwd = Vec3::new(0.5, 0.0, 0.866);
            let side = |origin: Vec3, half: Vec2, mesh: usize, pitch: f32| {
                let f = (fwd * pitch.cos() + Vec3::Y * pitch.sin()).normalize();
                let right = Vec3::Y.cross(f).normalize();
                View { right, up: f.cross(right), fwd: f, origin, half, detail: true }
            };
            // trunk foot as seen from about 1.5 m, breast height close-up, lowest foliage, whole tree, LOD1
            let shots: Vec<(&str, View, usize)> = vec![
                ("foot", side(Vec3::new(0.0, 0.9, 0.0), Vec2::new(1.6, 1.2), 0, 0.15), 0),
                ("bark", side(Vec3::new(0.0, 1.5, 0.0), Vec2::new(0.5, 0.375), 0, 0.0), 0),
                ("whole", side(Vec3::new(0.0, h * 0.5, 0.0), Vec2::new(h * 0.55, h * 0.55), 0, 0.0), 0),
                ("whole_lod1", side(Vec3::new(0.0, h * 0.5, 0.0), Vec2::new(h * 0.55, h * 0.55), 1, 0.0), 1),
            ];
            for (tag, v, lod) in shots {
                let (w, hh) = if v.half.x > v.half.y * 1.1 { (1280, 960) } else { (1000, 1000) };
                save(&raster(&a.lods[lod.min(a.lods.len() - 1)], &v, w, hh, &ps, &pl), &format!("{dir}/{name}_{tag}.png"));
            }
            // the lowest leaves, close: find the lowest leaf vertex cluster
            let m = &a.lods[0];
            let mut best = Vec3::new(0.0, h * 0.5, 0.0);
            for vtx in &m.vertices {
                if vtx.flags & 0xff == MAT_LEAF && vtx.pos[1] < best.y {
                    best = Vec3::from(vtx.pos);
                }
            }
            for (tag, half) in [("leaves", 0.9f32), ("leaf_macro", 0.28)] {
                let v = side(best + Vec3::Y * half * 0.5, Vec2::new(half * 1.333, half), 0, -0.5);
                save(&raster(m, &v, 1280, 960, &ps, &pl), &format!("{dir}/{name}_{tag}.png"));
            }
            if a.impostor.is_some() {
                let (ia, ic) = bake(a, &ps, &pl);
                let mut img = image::RgbImage::new(ATLAS as u32, ATLAS as u32);
                let mut dimg = image::RgbImage::new(ATLAS as u32, ATLAS as u32);
                let sun = Vec3::new(-0.45, 0.62, 0.64).normalize();
                for i in 0..ATLAS * ATLAS {
                    let (p, q) = (ia.a[i], ia.b[i]);
                    let n = Vec3::new(q[0] * 2.0 - 1.0, q[1] * 2.0 - 1.0, 0.0);
                    let n = Vec3::new(n.x, n.y, (1.0 - n.length_squared()).max(0.0).sqrt());
                    let c = Vec3::new(p[0], p[1], p[2]) * (n.dot(sun).max(0.0) * 3.0 + 0.6 * q[3]);
                    let e = |v: f32| ((v / (1.0 + v) * 1.6).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
                    let (x, y) = ((i % ATLAS) as u32, (ATLAS - 1 - i / ATLAS) as u32);
                    img.put_pixel(x, y, if p[3] > 0.3 { image::Rgb([e(c.x), e(c.y), e(c.z)]) } else { image::Rgb([90, 107, 128]) });
                    let d = (ic.b[i][0] * 255.0) as u8;
                    dimg.put_pixel(x, y, if p[3] > 0.3 { image::Rgb([d, d, d]) } else { image::Rgb([60, 0, 0]) });
                }
                img.save(format!("{dir}/{name}_impostor.png")).unwrap();
                dimg.save(format!("{dir}/{name}_impostor_depth.png")).unwrap();
            }
        }
    }
}
