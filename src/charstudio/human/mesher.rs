//! Signed distance to triangles: surface nets on a rectilinear grid that is fine where detail lives (the face,
//! the mouth, the hands) and coarse elsewhere, so one closed mesh carries both without seams.
//!
//! Only space near the surface is evaluated: the grid is cut into blocks, a block whose centre lies further from
//! the surface than its size (with a margin) is skipped, and each kept block evaluates only the parts that can
//! reach it. Every vertex is then pulled onto the surface with a Newton step and given the distance field's
//! gradient as its normal. A pass of mesh simplification (meshoptimizer) then takes out the triangles flat
//! regions do not need.

use super::body::Body;
use glam::Vec3;
use rayon::prelude::*;
use std::collections::HashMap;

/// A region of finer spacing on one axis: from, to, spacing (metres).
pub type Band = (f32, f32, f32);

/// Grid coordinates on one axis from `lo` to `hi`: `coarse` spacing, finer inside bands, growing smoothly
/// (spacing rises by `grow` per metre away from a band).
pub fn axis(lo: f32, hi: f32, coarse: f32, bands: &[Band]) -> Vec<f32> {
    let grow = 0.35;
    let h_at = |x: f32| -> f32 {
        let mut h = coarse;
        for &(a, b, s) in bands {
            let d = if x < a { a - x } else if x > b { x - b } else { 0.0 };
            h = h.min(s + grow * d);
        }
        h
    };
    let mut v = vec![lo];
    let mut x = lo;
    while x < hi {
        x += h_at(x);
        v.push(x);
    }
    v
}

/// A grid whose x and z node positions may differ from one y layer to the next (a curvilinear grid): each
/// layer puts its nodes where that height needs them, so the face's fine columns do not run down the body.
pub struct Grid {
    pub ys: Vec<f32>,
    /// per y layer: x node positions (every layer has the same count)
    pub xs: Vec<Vec<f32>>,
    /// per y layer: z node positions
    pub zs: Vec<Vec<f32>>,
}

/// `n` positions from `lo` to `hi` spaced in proportion to `h` (the wanted spacing at x).
pub fn spread(lo: f32, hi: f32, n: usize, h: &dyn Fn(f32) -> f32) -> Vec<f32> {
    // integrate the density 1/h finely, then invert
    let steps = 2000;
    let dx = (hi - lo) / steps as f32;
    let mut cdf = vec![0.0f32; steps + 1];
    for i in 0..steps {
        let x = lo + (i as f32 + 0.5) * dx;
        cdf[i + 1] = cdf[i] + dx / h(x);
    }
    // nodes beyond what this layer needs go to the outer edges, which are always empty air
    let edge = (hi - lo) * 0.02;
    let extra = ((n - 1) as f32 - cdf[steps]).max(0.0);
    if extra > 0.0 {
        for i in 0..steps {
            let x = lo + (i as f32 + 0.5) * dx;
            let e = if x < lo + edge || x > hi - edge { extra / (2.0 * edge) * dx } else { 0.0 };
            cdf[i + 1] = cdf[i] + dx / h(x) + e;
        }
    }
    let total = cdf[steps];
    let mut out = Vec::with_capacity(n);
    let mut j = 0;
    for i in 0..n {
        let target = total * i as f32 / (n - 1) as f32;
        while j < steps - 1 && cdf[j + 1] < target {
            j += 1;
        }
        let t = ((target - cdf[j]) / (cdf[j + 1] - cdf[j]).max(1e-12)).clamp(0.0, 1.0);
        out.push(lo + (j as f32 + t) * dx);
    }
    out
}

/// How many nodes `spread` needs for spacing h over lo..hi.
pub fn count(lo: f32, hi: f32, h: &dyn Fn(f32) -> f32) -> usize {
    let steps = 1000;
    let dx = (hi - lo) / steps as f32;
    ((0..steps).map(|i| dx / h(lo + (i as f32 + 0.5) * dx)).sum::<f32>().ceil() as usize + 1).max(2)
}

pub struct Raw {
    pub pos: Vec<Vec3>,
    pub nrm: Vec<Vec3>,
    pub tris: Vec<[u32; 3]>,
}

const B: usize = 4;

struct BlockOut {
    /// node values ((B+1)^3), None if the block is skipped
    vals: Option<Vec<f32>>,
    /// the sign of a skipped block
    inside: bool,
    parts: Vec<u32>,
}

/// The surface of the body over a grid.
pub fn mesh(body: &Body, g: &Grid) -> Raw {
    let (nx, ny, nz) = (g.xs[0].len(), g.ys.len(), g.zs[0].len());
    let (bx, by, bz) = ((nx - 1).div_ceil(B), (ny - 1).div_ceil(B), (nz - 1).div_ceil(B));
    let nb = bx * by * bz;
    let all: Vec<u32> = (0..body.parts.len() as u32).collect();
    let coord = |i: usize, j: usize, k: usize| {
        let j = j.min(ny - 1);
        Vec3::new(g.xs[j][i.min(nx - 1)], g.ys[j], g.zs[j][k.min(nz - 1)])
    };
    // two levels: super blocks of S x S x S blocks skip big empty spaces with one evaluation of every part
    const S: usize = 4;
    let (sx, sy, sz) = (bx.div_ceil(S), by.div_ceil(S), bz.div_ceil(S));
    // parts that can change the surface in a box (centre c, half diagonal `half`): those whose own distance
    // could come within their blend width of the body's (each part's distance changes no faster than 1 per m)
    let max_attach = body.attach_k.iter().copied().fold(0.0, f32::max);
    let near = |c: Vec3, half: f32, dc: f32, from: &[u32]| -> Vec<u32> {
        let ds: Vec<(u32, f32)> = from.iter().map(|&p| (p, body.parts[p as usize].shape.dist(c, &body.lofts))).collect();
        let torso = ds.iter().filter(|(p, _)| body.parts[*p as usize].group == super::body::G_TORSO).map(|x| x.1).fold(f32::MAX, f32::min);
        // limbs blend into the torso only near it
        let near_torso = torso - half < dc + half + max_attach;
        ds.into_iter()
            .filter(|&(p, d)| {
                let pt = &body.parts[p as usize];
                let attach = if !near_torso { 0.0 } else if pt.group == super::body::G_TORSO { max_attach } else { body.attach_k[pt.group] };
                d - half < dc + half + pt.k + attach + body.finger_k + 0.002
            })
            .map(|x| x.0)
            .collect()
    };
    let span = |i0: usize, j0: usize, k0: usize, n: usize| {
        // (layers differ: take the box of the eight corners)
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for c in 0..8 {
            let p = coord(i0 + (c & 1) * n, j0 + ((c >> 1) & 1) * n, k0 + ((c >> 2) & 1) * n);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        ((lo + hi) * 0.5, (hi - lo).length() * 0.5, (hi - lo).max_element())
    };
    let done: Vec<Vec<(usize, BlockOut)>> = (0..sx * sy * sz)
        .into_par_iter()
        .map(|si| {
            let (ux, uy, uz) = (si % sx, (si / sx) % sy, si / (sx * sy));
            let mut out = vec![];
            let (c, half, _) = span(ux * S * B, uy * S * B, uz * S * B, S * B);
            let dc = body.dist_with(c, Some(&all));
            let skip_all = dc.abs() > half * 1.1 + 0.003;
            let list = if skip_all { vec![] } else { near(c, half, dc, &all) };
            for iz in uz * S..((uz + 1) * S).min(bz) {
                for iy in uy * S..((uy + 1) * S).min(by) {
                    for ix in ux * S..((ux + 1) * S).min(bx) {
                        let bi = ix + bx * (iy + by * iz);
                        if skip_all {
                            out.push((bi, BlockOut { vals: None, inside: dc < 0.0, parts: vec![] }));
                            continue;
                        }
                        let (i0, j0, k0) = (ix * B, iy * B, iz * B);
                        let (c, half, _) = span(i0, j0, k0, B);
                        let dc = body.dist_with(c, Some(&list));
                        if dc.abs() > half * 1.1 + 0.002 {
                            out.push((bi, BlockOut { vals: None, inside: dc < 0.0, parts: vec![] }));
                            continue;
                        }
                        let parts = near(c, half, dc, &list);
                        out.push((bi, BlockOut { vals: Some(vec![]), inside: false, parts }));
                    }
                }
            }
            out
        })
        .collect();
    let mut slots: Vec<Option<BlockOut>> = (0..nb).map(|_| None).collect();
    for list in done {
        for (bi, b) in list {
            slots[bi] = Some(b);
        }
    }
    let blocks: Vec<BlockOut> = slots.into_iter().map(|b| b.unwrap_or(BlockOut { vals: None, inside: false, parts: vec![] })).collect();
    // node values: each active block evaluates the nodes it owns (local 0..B, and B on the grid's last
    // block), then takes its far faces from the neighbours that own them, or evaluates them itself
    let n1 = B + 1;
    let own: Vec<Option<Vec<f32>>> = blocks
        .par_iter()
        .enumerate()
        .map(|(bi, b)| {
            b.vals.as_ref()?;
            let (ix, iy, iz) = (bi % bx, (bi / bx) % by, bi / (bx * by));
            let (i0, j0, k0) = (ix * B, iy * B, iz * B);
            let lim = |_: usize, last: bool| if last { B } else { B - 1 };
            let (li, lj, lk) = (lim(i0, ix == bx - 1), lim(j0, iy == by - 1), lim(k0, iz == bz - 1));
            let mut v = vec![f32::NAN; n1 * n1 * n1];
            for k in 0..=lk {
                for j in 0..=lj {
                    for i in 0..=li {
                        v[i + n1 * (j + n1 * k)] = body.dist_with(coord(i0 + i, j0 + j, k0 + k), Some(&b.parts));
                    }
                }
            }
            Some(v)
        })
        .collect();
    let filled: Vec<Option<Vec<f32>>> = (0..nb)
        .into_par_iter()
        .map(|bi| {
            let mut v = own[bi].clone()?;
            let (ix, iy, iz) = (bi % bx, (bi / bx) % by, bi / (bx * by));
            for k in 0..n1 {
                for j in 0..n1 {
                    for i in 0..n1 {
                        let at = i + n1 * (j + n1 * k);
                        if !v[at].is_nan() {
                            continue;
                        }
                        let (gi, gj, gk) = (ix * B + i, iy * B + j, iz * B + k);
                        let (ox, oy, oz) = ((gi / B).min(bx - 1), (gj / B).min(by - 1), (gk / B).min(bz - 1));
                        let ob = ox + bx * (oy + by * oz);
                        let from = own[ob].as_ref().map(|o| o[(gi - ox * B) + n1 * ((gj - oy * B) + n1 * (gk - oz * B))]);
                        v[at] = match from {
                            Some(x) if !x.is_nan() => x,
                            _ => body.dist_with(coord(gi, gj, gk), Some(&blocks[bi].parts)),
                        };
                    }
                }
            }
            Some(v)
        })
        .collect();
    drop(own);
    let blocks: Vec<BlockOut> = blocks.into_iter().zip(filled).map(|(b, v)| BlockOut { vals: v, ..b }).collect();
    let val = |i: usize, j: usize, k: usize| -> f32 {
        let (ix, iy, iz) = ((i / B).min(bx - 1), (j / B).min(by - 1), (k / B).min(bz - 1));
        let b = &blocks[ix + bx * (iy + by * iz)];
        match &b.vals {
            Some(v) => v[(i - ix * B) + (B + 1) * ((j - iy * B) + (B + 1) * (k - iz * B))],
            None => {
                if b.inside {
                    -1.0
                } else {
                    1.0
                }
            }
        }
    };
    // vertices: one per cell the surface passes through, at the mean of its edge crossings
    let cells: Vec<Vec<(u64, Vec3, u32)>> = (0..nb)
        .into_par_iter()
        .map(|bi| {
            let mut out = vec![];
            if blocks[bi].vals.is_none() {
                return out;
            }
            let (ix, iy, iz) = (bi % bx, (bi / bx) % by, bi / (bx * by));
            for k in iz * B..((iz + 1) * B).min(nz - 1) {
                for j in iy * B..((iy + 1) * B).min(ny - 1) {
                    for i in ix * B..((ix + 1) * B).min(nx - 1) {
                        let mut v = [0.0f32; 8];
                        let mut neg = 0;
                        for (c, vc) in v.iter_mut().enumerate() {
                            *vc = val(i + (c & 1), j + ((c >> 1) & 1), k + ((c >> 2) & 1));
                            neg += (*vc < 0.0) as usize;
                        }
                        if neg == 0 || neg == 8 {
                            continue;
                        }
                        let mut sum = Vec3::ZERO;
                        let mut n = 0.0;
                        for (a, b2) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
                            if (v[a] < 0.0) != (v[b2] < 0.0) {
                                let t = v[a] / (v[a] - v[b2]);
                                let pa = coord(i + (a & 1), j + ((a >> 1) & 1), k + ((a >> 2) & 1));
                                let pb = coord(i + (b2 & 1), j + ((b2 >> 1) & 1), k + ((b2 >> 2) & 1));
                                sum += pa + (pb - pa) * t;
                                n += 1.0;
                            }
                        }
                        out.push(((i + nx * (j + ny * k)) as u64, sum / n, bi as u32));
                    }
                }
            }
            out
        })
        .collect();
    let mut index: HashMap<u64, u32> = HashMap::new();
    let mut pos = vec![];
    let mut home = vec![];
    for list in &cells {
        for (id, p, bi) in list {
            index.insert(*id, pos.len() as u32);
            pos.push(*p);
            home.push(*bi);
        }
    }
    // faces: one quad per edge the surface crosses
    let quads: Vec<Vec<[u32; 4]>> = (0..nb)
        .into_par_iter()
        .map(|bi| {
            let mut out = vec![];
            if blocks[bi].vals.is_none() {
                return out;
            }
            let (ix, iy, iz) = (bi % bx, (bi / bx) % by, bi / (bx * by));
            let cell = |i: usize, j: usize, k: usize| index.get(&((i + nx * (j + ny * k)) as u64)).copied();
            for k in iz * B..((iz + 1) * B).min(nz) {
                for j in iy * B..((iy + 1) * B).min(ny) {
                    for i in ix * B..((ix + 1) * B).min(nx) {
                        let a = val(i, j, k);
                        for ax in 0..3 {
                            let (i2, j2, k2) = match ax {
                                0 => (i + 1, j, k),
                                1 => (i, j + 1, k),
                                _ => (i, j, k + 1),
                            };
                            if i2 >= nx || j2 >= ny || k2 >= nz {
                                continue;
                            }
                            let b2 = val(i2, j2, k2);
                            if (a < 0.0) == (b2 < 0.0) {
                                continue;
                            }
                            // the four cells around the edge, counter-clockwise about +axis
                            let q = match ax {
                                0 => {
                                    if j == 0 || k == 0 {
                                        continue;
                                    }
                                    [cell(i, j - 1, k - 1), cell(i, j, k - 1), cell(i, j, k), cell(i, j - 1, k)]
                                }
                                1 => {
                                    if i == 0 || k == 0 {
                                        continue;
                                    }
                                    [cell(i - 1, j, k - 1), cell(i - 1, j, k), cell(i, j, k), cell(i, j, k - 1)]
                                }
                                _ => {
                                    if i == 0 || j == 0 {
                                        continue;
                                    }
                                    [cell(i - 1, j - 1, k), cell(i, j - 1, k), cell(i, j, k), cell(i - 1, j, k)]
                                }
                            };
                            let (Some(c0), Some(c1), Some(c2), Some(c3)) = (q[0], q[1], q[2], q[3]) else { continue };
                            if a < 0.0 {
                                out.push([c0, c1, c2, c3]);
                            } else {
                                out.push([c3, c2, c1, c0]);
                            }
                        }
                    }
                }
            }
            out
        })
        .collect();
    // pull each vertex onto the surface; normal from the gradient
    let eps = 0.0004;
    let grad = |p: Vec3, parts: &[u32]| -> (f32, Vec3) {
        let k1 = Vec3::new(1.0, -1.0, -1.0);
        let k2 = Vec3::new(-1.0, -1.0, 1.0);
        let k3 = Vec3::new(-1.0, 1.0, -1.0);
        let k4 = Vec3::new(1.0, 1.0, 1.0);
        let d1 = body.dist_with(p + k1 * eps, Some(parts));
        let d2 = body.dist_with(p + k2 * eps, Some(parts));
        let d3 = body.dist_with(p + k3 * eps, Some(parts));
        let d4 = body.dist_with(p + k4 * eps, Some(parts));
        ((d1 + d2 + d3 + d4) * 0.25, (k1 * d1 + k2 * d2 + k3 * d3 + k4 * d4) / (4.0 * eps))
    };
    let moved: Vec<(Vec3, Vec3)> = pos
        .par_iter()
        .zip(home.par_iter())
        .map(|(p, bi)| {
            let parts = &blocks[*bi as usize].parts;
            let (d, gr) = grad(*p, parts);
            let l2 = gr.length_squared();
            let mut q = *p;
            if l2 > 1e-8 {
                let step = gr * (d / l2);
                // stay near the cell (a bad gradient in a crease must not throw the vertex away)
                let max = 0.0012;
                q -= if step.length() > max { step.normalize() * max } else { step };
            }
            // (the gradient a step of at most a millimetre away serves as the normal)
            (q, gr.normalize_or(Vec3::Y))
        })
        .collect();
    let pos: Vec<Vec3> = moved.iter().map(|m| m.0).collect();
    let nrm: Vec<Vec3> = moved.iter().map(|m| m.1).collect();
    let mut tris = Vec::with_capacity(quads.iter().map(|q| q.len()).sum::<usize>() * 2);
    for list in quads {
        for [a, b2, c, d] in list {
            // split along the shorter diagonal
            if (pos[a as usize] - pos[c as usize]).length_squared() <= (pos[b2 as usize] - pos[d as usize]).length_squared() {
                tris.push([a, b2, c]);
                tris.push([a, c, d]);
            } else {
                tris.push([a, b2, d]);
                tris.push([b2, c, d]);
            }
        }
    }
    tris.retain(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]);
    Raw { pos, nrm, tris }
}

/// Take out triangles flat regions do not need (meshoptimizer), keeping the vertices in `lock`.
pub fn simplify(raw: &Raw, target_tris: usize, error_m: f32, lock: &[bool]) -> Raw {
    let positions: Vec<[f32; 3]> = raw.pos.iter().map(|p| p.to_array()).collect();
    let idx: Vec<u32> = raw.tris.iter().flatten().copied().collect();
    let extent = {
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for p in &raw.pos {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        (hi - lo).max_element().max(1e-3)
    };
    let bytes: &[u8] = bytemuck::cast_slice(&positions);
    let Ok(adapter) = meshopt::VertexDataAdapter::new(bytes, 12, 0) else { return Raw { pos: raw.pos.clone(), nrm: raw.nrm.clone(), tris: raw.tris.clone() } };
    let out = meshopt::simplify_with_locks(&idx, &adapter, lock, target_tris * 3, error_m / extent, meshopt::SimplifyOptions::None, None);
    // compact the vertices still used
    let mut remap = vec![u32::MAX; raw.pos.len()];
    let mut pos = vec![];
    let mut nrm = vec![];
    let mut tris = vec![];
    for t in out.chunks_exact(3) {
        let mut tri = [0u32; 3];
        for (k, &v) in t.iter().enumerate() {
            if remap[v as usize] == u32::MAX {
                remap[v as usize] = pos.len() as u32;
                pos.push(raw.pos[v as usize]);
                nrm.push(raw.nrm[v as usize]);
            }
            tri[k] = remap[v as usize];
        }
        tris.push(tri);
    }
    Raw { pos, nrm, tris }
}
