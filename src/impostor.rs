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
use glam::{Vec2, Vec3};
use rayon::prelude::*;

pub const ATLAS: usize = 1024;
pub const TILE_W: usize = 256;
pub const TILE_H: usize = 384;
pub const VIEWS: usize = 8;
const SS: usize = 2;

pub fn pyramids(layers: &[Layer]) -> Vec<Vec<Layer>> {
    layers
        .par_iter()
        .map(|l| {
            let mut v = vec![l.clone()];
            while v.last().unwrap().n > 8 {
                let h = half(v.last().unwrap());
                v.push(h);
            }
            v
        })
        .collect()
}

struct Target {
    w: usize,
    h: usize,
    depth: Vec<f32>,
    col: Vec<Vec3>,
    nrm: Vec<Vec3>,
    misc: Vec<Vec2>, // translucency, ao
}

struct View {
    right: Vec3,
    up: Vec3,
    fwd: Vec3, // towards the camera
    top: bool,
}

fn raster(arch: &Archetype, view: &View, w: usize, h: usize, surf: &[Vec<Layer>], leaf: &[Vec<Layer>]) -> Target {
    let info = arch.impostor.unwrap();
    let mesh = &arch.lods[0];
    let mut t = Target { w, h, depth: vec![f32::MIN; w * h], col: vec![Vec3::ZERO; w * h], nrm: vec![Vec3::ZERO; w * h], misc: vec![Vec2::ZERO; w * h] };
    let r2 = info.radius * 2.0;
    let project = |p: Vec3| -> Vec3 {
        if view.top {
            Vec3::new((0.5 + p.x / r2) * w as f32, (0.5 + p.z / r2) * h as f32, p.y)
        } else {
            Vec3::new((0.5 + p.dot(view.right) / r2) * w as f32, (p.y - info.y0) / (info.y1 - info.y0) * h as f32, p.dot(view.fwd))
        }
    };
    let unpack_n = |n: u32| Vec3::new((n & 0xff) as u8 as i8 as f32, ((n >> 8) & 0xff) as u8 as i8 as f32, ((n >> 16) & 0xff) as u8 as i8 as f32) / 127.0;
    let unpack_c = |c: u32| Vec3::new((c & 0xff) as f32, ((c >> 8) & 0xff) as f32, ((c >> 16) & 0xff) as f32) / 255.0;
    for tri in mesh.indices.chunks_exact(3) {
        let v = [&mesh.vertices[tri[0] as usize], &mesh.vertices[tri[1] as usize], &mesh.vertices[tri[2] as usize]];
        let p = [project(Vec3::from(v[0].pos)), project(Vec3::from(v[1].pos)), project(Vec3::from(v[2].pos))];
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
        let mat = v[0].flags & 0xff;
        let layer = ((v[0].flags >> 20) & 0xff) as usize;
        let uv = [Vec2::from(v[0].uv), Vec2::from(v[1].uv), Vec2::from(v[2].uv)];
        let uv_area = ((uv[1].x - uv[0].x) * (uv[2].y - uv[0].y) - (uv[2].x - uv[0].x) * (uv[1].y - uv[0].y)).abs();
        let pyr = if mat == MAT_LEAF { leaf.get(layer) } else { surf.get(layer) };
        let Some(pyr) = pyr else { continue };
        let texels = (uv_area * (pyr[0].n * pyr[0].n) as f32 / area.abs()).sqrt().max(1.0);
        let lvl = (texels.log2().round() as usize).min(pyr.len() - 1);
        let tex = &pyr[lvl];
        let nr = [unpack_n(v[0].normal), unpack_n(v[1].normal), unpack_n(v[2].normal)];
        let cl = [unpack_c(v[0].color), unpack_c(v[1].color), unpack_c(v[2].color)];
        let ao = [((v[0].flags >> 8) & 0xff) as f32 / 255.0, ((v[1].flags >> 8) & 0xff) as f32 / 255.0, ((v[2].flags >> 8) & 0xff) as f32 / 255.0];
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
                let n = (nr[0] * w0 + nr[1] * w1 + nr[2] * w2).normalize_or_zero();
                let tint = cl[0] * w0 + cl[1] * w1 + cl[2] * w2;
                let a = ao[0] * w0 + ao[1] * w1 + ao[2] * w2;
                let (ta, tb) = if mat == MAT_TRIPLANAR { sample(tex, tuv.x * 0.5, tuv.y * 0.5) } else { sample(tex, tuv.x, tuv.y) };
                let (col, tr, cav) = if mat == MAT_LEAF {
                    if ta[3] < 0.5 {
                        continue;
                    }
                    (Vec3::new(ta[0], ta[1], ta[2]) * tint, tb[2], 1.0)
                } else if mat == MAT_BARK || mat == MAT_TRIPLANAR {
                    (Vec3::new(ta[0], ta[1], ta[2]) * tint.x, 0.0, tb[3])
                } else {
                    (tint, 0.0, 1.0)
                };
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
fn resolve(t: &Target, out: &mut Layer, ox: usize, oy: usize) {
    let (w, h) = (t.w / SS, t.h / SS);
    let mut a = vec![[0.0f32; 4]; w * h];
    let mut b = vec![[0.5f32, 0.5, 0.0, 1.0]; w * h];
    for y in 0..h {
        for x in 0..w {
            let (mut c, mut n, mut m, mut cov) = (Vec3::ZERO, Vec3::ZERO, Vec2::ZERO, 0.0f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let i = (y * SS + sy) * t.w + x * SS + sx;
                    if t.depth[i] > f32::MIN {
                        c += t.col[i];
                        n += t.nrm[i];
                        m += t.misc[i];
                        cov += 1.0;
                    }
                }
            }
            if cov > 0.0 {
                let c = c / cov;
                let mut n = n / cov;
                n.z = n.z.abs().max(0.15); // normals facing away are folded towards the viewer
                let n = n.normalize_or_zero();
                let m = m / cov;
                a[y * w + x] = [c.x, c.y, c.z, cov / (SS * SS) as f32];
                b[y * w + x] = [n.x * 0.5 + 0.5, n.y * 0.5 + 0.5, m.x, m.y];
            }
        }
    }
    // dilate colour/normal into empty texels so mips and bilinear taps stay clean
    for _ in 0..10 {
        let (pa, pb) = (a.clone(), b.clone());
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if pa[i][3] > 0.0 || pa[i][0] + pa[i][1] + pa[i][2] > 0.0 {
                    continue;
                }
                let (mut c, mut bb, mut k) = ([0.0f32; 3], [0.0f32; 4], 0.0f32);
                for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                    let (xx, yy) = (x as i32 + dx, y as i32 + dy);
                    if xx < 0 || yy < 0 || xx >= w as i32 || yy >= h as i32 {
                        continue;
                    }
                    let j = yy as usize * w + xx as usize;
                    if pa[j][0] + pa[j][1] + pa[j][2] > 0.0 {
                        for ch in 0..3 {
                            c[ch] += pa[j][ch];
                        }
                        for ch in 0..4 {
                            bb[ch] += pb[j][ch];
                        }
                        k += 1.0;
                    }
                }
                if k > 0.0 {
                    a[i] = [c[0] / k, c[1] / k, c[2] / k, 0.0];
                    b[i] = [bb[0] / k, bb[1] / k, bb[2] / k, bb[3] / k];
                }
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            out.a[(oy + y) * out.n + ox + x] = a[y * w + x];
            out.b[(oy + y) * out.n + ox + x] = b[y * w + x];
        }
    }
}

pub fn bake(arch: &Archetype, surf: &[Vec<Layer>], leaf: &[Vec<Layer>]) -> Layer {
    let mut out = Layer { n: ATLAS, a: vec![[0.0; 4]; ATLAS * ATLAS], b: vec![[0.5, 0.5, 0.0, 1.0]; ATLAS * ATLAS] };
    let tiles: Vec<(usize, Target)> = (0..=VIEWS)
        .into_par_iter()
        .map(|k| {
            if k == VIEWS {
                let v = View { right: Vec3::X, up: Vec3::Z, fwd: Vec3::Y, top: true };
                (k, raster(arch, &v, TILE_W * SS, TILE_W * SS, surf, leaf))
            } else {
                let th = k as f32 / VIEWS as f32 * std::f32::consts::TAU;
                let fwd = Vec3::new(th.cos(), 0.0, th.sin());
                let v = View { right: Vec3::Y.cross(fwd), up: Vec3::Y, fwd, top: false };
                (k, raster(arch, &v, TILE_W * SS, TILE_H * SS, surf, leaf))
            }
        })
        .collect();
    for (k, t) in &tiles {
        if *k == VIEWS {
            resolve(t, &mut out, 0, TILE_H * 2);
        } else {
            resolve(t, &mut out, (k % 4) * TILE_W, (k / 4) * TILE_H);
        }
    }
    out
}

pub fn bake_all(archs: &[Archetype], surf: &[Layer], leaf: &[Layer]) -> Vec<Layer> {
    let ps = pyramids(surf);
    let pl = pyramids(leaf);
    let trees: Vec<&Archetype> = archs.iter().filter(|a| a.impostor.is_some()).collect();
    trees.par_iter().map(|a| bake(a, &ps, &pl)).collect()
}
