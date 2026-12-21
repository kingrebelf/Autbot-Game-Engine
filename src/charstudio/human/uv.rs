//! A texture layout for the skin: charts made by projection, packed into one square atlas.
//!
//! Every triangle is given a chart: the front of the face is one planar chart seen from in front (so it is one
//! island with no seam across it, and gets the most texels), the rest of the head and the body are box projections
//! (six directions) in the head's frame and in the body's own. A triangle only goes to a chart it faces, so no
//! triangle is flipped. Connected triangles of one chart form an island; an island is grown one triangle at a time
//! and a triangle that would land on texels it already holds (an ear over the side of the head, a lid fold over the
//! lid) starts another island, so islands never overlap themselves. The islands are packed in shelves, at texel
//! densities by region (face 1, rest of the head about a half, the body about a seventh), scaled until they fill
//! the atlas. Seam vertices are duplicated; every map is baked from the 3D position (bake.rs), so the two sides of
//! a seam agree.

use super::body::{HeadFrame, G_HEAD};
use glam::{Vec2, Vec3};
use rayon::prelude::*;

/// What part of the body an island covers (its texel density).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Face,
    Head,
    Body,
}

impl Kind {
    /// texels per metre, relative to the face
    pub fn density(self) -> f32 {
        match self {
            Kind::Face => 1.0,
            Kind::Head => 0.5,
            Kind::Body => 0.14,
        }
    }
}

/// One island: its projection and where it lies in the atlas.
#[derive(Clone, Debug)]
pub struct Island {
    pub kind: Kind,
    /// projection axes (model space, unit): u along `u`, v along `v`; `u x v` is the outward axis
    pub u: Vec3,
    pub v: Vec3,
    /// texels per metre in the atlas
    pub scale: f32,
    /// atlas texel of the projected origin
    pub offset: Vec2,
}

impl Island {
    /// Atlas texel coordinates of a model-space point.
    pub fn texel(&self, p: Vec3) -> Vec2 {
        Vec2::new(p.dot(self.u), p.dot(self.v)) * self.scale + self.offset
    }
}

/// The result: new vertices (each an old vertex, `remap`), their uvs, the triangles in new indices, the islands
/// and which island each triangle is in.
pub struct Unwrap {
    pub remap: Vec<u32>,
    pub uv: Vec<[f32; 2]>,
    pub tris: Vec<[u32; 3]>,
    pub tri_island: Vec<u32>,
    pub islands: Vec<Island>,
    pub size: u32,
}

/// Box chart axes in a frame: (outward axis, u, v) for +x, -x, +y, -y, +z, -z.
fn box_axes(x: Vec3, y: Vec3, z: Vec3) -> [(Vec3, Vec3, Vec3); 6] {
    let one = |a: Vec3, refv: Vec3| {
        let u = refv.cross(a).normalize();
        (a, u, a.cross(u))
    };
    [one(x, y), one(-x, y), one(y, z), one(-y, z), one(z, y), one(-z, y)]
}

/// Lay out the skin. `group` is each vertex's body group (body.rs G_*); `size` the atlas side in texels.
pub fn unwrap(pos: &[Vec3], tris: &[[u32; 3]], group: &[u8], hf: &HeadFrame, size: u32) -> Unwrap {
    let nt = tris.len();
    let (hx, hy, hz) = (hf.dir(Vec3::X), hf.dir(Vec3::Y), hf.dir(Vec3::Z));
    // charts: 0 the face; 1..=6 the head's box; 7..=12 the body's box
    let mut axes: Vec<(Vec3, Vec3, Vec3, Kind)> = vec![(hz, hx, hy, Kind::Face)];
    axes.extend(box_axes(hx, hy, hz).iter().map(|a| (a.0, a.1, a.2, Kind::Head)));
    axes.extend(box_axes(Vec3::X, Vec3::Y, Vec3::Z).iter().map(|a| (a.0, a.1, a.2, Kind::Body)));
    let fnrm: Vec<Vec3> = tris.iter().map(|t| (pos[t[1] as usize] - pos[t[0] as usize]).cross(pos[t[2] as usize] - pos[t[0] as usize]).normalize_or_zero()).collect();
    let head: Vec<bool> = tris.iter().map(|t| t.iter().filter(|&&v| group.get(v as usize).copied().unwrap_or(0) as usize == G_HEAD).count() >= 2).collect();
    // (each limb is its own set of islands: one chart over both legs made U-shaped islands that pack badly)
    let tgroup: Vec<u8> = tris
        .iter()
        .map(|t| {
            let g = t.map(|v| group.get(v as usize).copied().unwrap_or(0));
            if g[1] == g[2] { g[1] } else { g[0] }
        })
        .collect();
    let face_of = |i: usize| -> bool {
        let t = tris[i];
        let c = (pos[t[0] as usize] + pos[t[1] as usize] + pos[t[2] as usize]) / 3.0;
        let q = hf.local(c);
        head[i] && q.z > -0.06 && q.x.abs() < 0.3 && q.y > -0.6 && q.y < 0.42 && fnrm[i].dot(hz) > 0.3
    };
    let best = |i: usize, from: usize| -> usize {
        let n = fnrm[i];
        let mut b = (from, f32::MIN);
        for (k, a) in axes.iter().enumerate().skip(from).take(6) {
            let d = n.dot(a.0);
            if d > b.1 {
                b = (k, d);
            }
        }
        b.0
    };
    let mut chart: Vec<usize> = (0..nt).map(|i| if face_of(i) { 0 } else if head[i] { best(i, 1) } else { best(i, 7) }).collect();
    // triangle neighbours across edges
    let mut edge: std::collections::HashMap<(u32, u32), u32> = std::collections::HashMap::with_capacity(nt * 2);
    let mut nbr: Vec<[u32; 3]> = vec![[u32::MAX; 3]; nt];
    for (i, t) in tris.iter().enumerate() {
        for k in 0..3 {
            let key = (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]));
            if let Some(&j) = edge.get(&key) {
                nbr[i][k] = j;
                let tj = tris[j as usize];
                for kk in 0..3 {
                    if (tj[kk].min(tj[(kk + 1) % 3]), tj[kk].max(tj[(kk + 1) % 3])) == key {
                        nbr[j as usize][kk] = i as u32;
                    }
                }
            } else {
                edge.insert(key, i as u32);
            }
        }
    }
    // (a triangle stays with its own part, head or body, and only joins the face chart near the face)
    let faces = |i: usize, c: usize| fnrm[i].dot(axes[c].0) > 0.05 && (c <= 6) == head[i] && (c != 0 || face_of(i) || fnrm[i].dot(hz) > 0.2);
    // smooth the charts: a triangle takes the chart most of its neighbours have, if it faces it
    for _ in 0..3 {
        let old = chart.clone();
        for i in 0..nt {
            let ns: Vec<usize> = nbr[i].iter().filter(|&&j| j != u32::MAX).map(|&j| old[j as usize]).collect();
            for &c in &ns {
                if c != old[i] && ns.iter().filter(|&&x| x == c).count() >= 2 && faces(i, c) {
                    chart[i] = c;
                }
            }
        }
    }
    // components of one chart, small ones merged into a neighbour's chart where they face it
    let components = |chart: &[usize]| -> (Vec<u32>, Vec<usize>) {
        let mut comp = vec![u32::MAX; nt];
        let mut sizes = vec![];
        for s in 0..nt {
            if comp[s] != u32::MAX {
                continue;
            }
            let id = sizes.len() as u32;
            let mut stack = vec![s];
            comp[s] = id;
            let mut n = 0;
            while let Some(i) = stack.pop() {
                n += 1;
                for &j in &nbr[i] {
                    if j != u32::MAX && comp[j as usize] == u32::MAX && chart[j as usize] == chart[i] && (chart[i] <= 6 || tgroup[j as usize] == tgroup[i]) {
                        comp[j as usize] = id;
                        stack.push(j as usize);
                    }
                }
            }
            sizes.push(n);
        }
        (comp, sizes)
    };
    for _ in 0..4 {
        let (comp, sizes) = components(&chart);
        let mut changed = false;
        for i in 0..nt {
            if sizes[comp[i] as usize] >= 12 {
                continue;
            }
            let mut pick: Option<(usize, usize)> = None;
            for &j in &nbr[i] {
                if j == u32::MAX {
                    continue;
                }
                let (c, sz) = (chart[j as usize], sizes[comp[j as usize] as usize]);
                if c != chart[i] && sz > sizes[comp[i] as usize] && faces(i, c) && pick.is_none_or(|p| sz > p.1) {
                    pick = Some((c, sz));
                }
            }
            if let Some((c, _)) = pick {
                chart[i] = c;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // islands: grow each component, refusing triangles that fall on texels the island already holds
    let (comp, sizes) = components(&chart);
    let mut members: Vec<Vec<u32>> = vec![vec![]; sizes.len()];
    for i in 0..nt {
        members[comp[i] as usize].push(i as u32);
    }
    let mut tri_island = vec![u32::MAX; nt];
    let mut islands: Vec<(usize, Vec<u32>)> = vec![];
    for list in members {
        let c = chart[list[0] as usize];
        let (_, u, v, kind) = axes[c];
        // the overlap test: a coarse grid of cells listing the triangles whose boxes touch them; candidates from it
        // are tested exactly (separating axes)
        let cell = 0.0015 / kind.density();
        let proj = |p: Vec3| Vec2::new(p.dot(u), p.dot(v)) / cell;
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        for &t in &list {
            for &k in &tris[t as usize] {
                let q = proj(pos[k as usize]);
                lo = lo.min(q);
                hi = hi.max(q);
            }
        }
        let w = (hi.x - lo.x).ceil() as usize + 2;
        let h = (hi.y - lo.y).ceil() as usize + 2;
        let mut left: Vec<u32> = list.clone();
        let in_comp: std::collections::HashSet<u32> = list.iter().copied().collect();
        while !left.is_empty() {
            let mut grid: Vec<Vec<u32>> = vec![vec![]; w * h];
            let id = islands.len() as u32;
            let mut mine = vec![];
            let mut stack = vec![left[0]];
            let mut seen: std::collections::HashSet<u32> = std::collections::HashSet::new();
            seen.insert(left[0]);
            while let Some(t) = stack.pop() {
                let tt = tris[t as usize];
                let tri2 = tt.map(|k| proj(pos[k as usize]) - lo);
                let (x0, x1) = (tri2.iter().map(|p| p.x).fold(f32::MAX, f32::min).floor().max(0.0) as usize, (tri2.iter().map(|p| p.x).fold(f32::MIN, f32::max).floor() as usize).min(w - 1));
                let (y0, y1) = (tri2.iter().map(|p| p.y).fold(f32::MAX, f32::min).floor().max(0.0) as usize, (tri2.iter().map(|p| p.y).fold(f32::MIN, f32::max).floor() as usize).min(h - 1));
                let mut clash = false;
                'cells: for y in y0..=y1 {
                    for x in x0..=x1 {
                        for &o in &grid[y * w + x] {
                            let to = tris[o as usize];
                            if to.iter().any(|k| tt.contains(k)) {
                                continue;
                            }
                            if overlap(&tri2, &to.map(|k| proj(pos[k as usize]) - lo)) {
                                clash = true;
                                break 'cells;
                            }
                        }
                    }
                }
                if clash {
                    continue;
                }
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        grid[y * w + x].push(t);
                    }
                }
                tri_island[t as usize] = id;
                mine.push(t);
                for &j in &nbr[t as usize] {
                    if j != u32::MAX && in_comp.contains(&j) && tri_island[j as usize] == u32::MAX && seen.insert(j) {
                        stack.push(j);
                    }
                }
            }
            left.retain(|t| tri_island[*t as usize] == u32::MAX);
            islands.push((c, mine));
        }
    }
    // turn each island to its smallest bounding box (the projection axes turn about the chart's axis)
    let island_axes: Vec<(Vec3, Vec3)> = islands
        .par_iter()
        .map(|(c, list)| {
            let (_, u, v, _) = axes[*c];
            let pts: Vec<Vec2> = list.iter().flat_map(|&t| tris[t as usize]).map(|k| Vec2::new(pos[k as usize].dot(u), pos[k as usize].dot(v))).collect();
            let mut best = (f32::MAX, 0.0f32);
            for step in 0..18 {
                let a = step as f32 * std::f32::consts::FRAC_PI_2 / 18.0;
                let (sn, cs) = a.sin_cos();
                let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
                for p in &pts {
                    let q = Vec2::new(cs * p.x + sn * p.y, -sn * p.x + cs * p.y);
                    lo = lo.min(q);
                    hi = hi.max(q);
                }
                let area = (hi.x - lo.x) * (hi.y - lo.y);
                if area < best.0 - 1e-9 {
                    best = (area, a);
                }
            }
            let (sn, cs) = best.1.sin_cos();
            (u * cs + v * sn, v * cs - u * sn)
        })
        .collect();
    // pack: island rectangles in metres times each kind's density, scaled to fill the atlas
    let pad = if size <= 512 { 2.0 } else { 4.0 };
    let rects: Vec<(Vec2, Vec2)> = islands
        .iter()
        .enumerate()
        .map(|(i, (c, list))| {
            let kind = axes[*c].3;
            let (u, v) = island_axes[i];
            let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
            for &t in list {
                for &k in &tris[t as usize] {
                    let q = Vec2::new(pos[k as usize].dot(u), pos[k as usize].dot(v)) * kind.density();
                    lo = lo.min(q);
                    hi = hi.max(q);
                }
            }
            (lo, (hi - lo).max(Vec2::splat(1e-5)))
        })
        .collect();
    let mut order: Vec<usize> = (0..islands.len()).collect();
    order.sort_by(|&a, &b| rects[b].1.y.total_cmp(&rects[a].1.y).then(a.cmp(&b)));
    let s = size as f32;
    // skyline packing: each rectangle, tallest first, goes where its top ends lowest
    let n_cols = size as usize;
    let pack = |k: f32| -> Option<Vec<Vec2>> {
        let mut at = vec![Vec2::ZERO; rects.len()];
        let mut sky = vec![(0usize, 0.0f32)];
        for &i in &order {
            let r = rects[i].1 * k + Vec2::splat(2.0 * pad);
            let (rw, rh) = (r.x.ceil() as usize, r.y.ceil());
            if rw > n_cols {
                return None;
            }
            // Only a run boundary can improve the lowest window. Within a run, sliding
            // right loses no height on the left and can only add height on the right.
            let mut best = (f32::MAX, 0usize);
            for (start, &(x, mut top)) in sky.iter().enumerate() {
                if x + rw > n_cols {
                    break;
                }
                for &(next, h) in &sky[start + 1..] {
                    if next >= x + rw || top >= best.0 {
                        break;
                    }
                    top = top.max(h);
                }
                if top < best.0 {
                    best = (top, start);
                    if top == 0.0 {
                        break;
                    }
                }
            }
            if best.0 + rh > s {
                return None;
            }
            let x = sky[best.1].0;
            at[i] = Vec2::new(x as f32, best.0);
            let end = sky.partition_point(|&(start, _)| start < x + rw);
            let next_h = sky[end - 1].1;
            sky[best.1].1 = best.0 + rh;
            sky.drain(best.1 + 1..end);
            if x + rw < n_cols && sky.get(best.1 + 1).is_none_or(|p| p.0 != x + rw) {
                sky.insert(best.1 + 1, (x + rw, next_h));
            }
        }
        Some(at)
    };
    let area: f32 = rects.iter().map(|r| r.1.x * r.1.y).sum();
    let (mut lo, mut hi) = (1.0f32, (s * s / area.max(1e-9)).sqrt() * 1.2);
    let mut placed = pack(lo).unwrap_or_else(|| vec![Vec2::ZERO; rects.len()]);
    for _ in 0..14 {
        let mid = (lo + hi) * 0.5;
        match pack(mid) {
            Some(p) => {
                lo = mid;
                placed = p;
            }
            None => hi = mid,
        }
    }
    let k = lo;
    let out_islands: Vec<Island> = islands
        .iter()
        .enumerate()
        .map(|(i, (c, _))| {
            let kind = axes[*c].3;
            let (u, v) = island_axes[i];
            let scale = kind.density() * k;
            let corner = placed[i] + Vec2::splat(pad);
            Island { kind, u, v, scale, offset: corner - rects[i].0 * k }
        })
        .collect();
    // vertices: one per (old vertex, island)
    let mut key: std::collections::HashMap<(u32, u32), u32> = std::collections::HashMap::new();
    let mut remap = vec![];
    let mut uv = vec![];
    let mut new_tris = Vec::with_capacity(nt);
    for (i, t) in tris.iter().enumerate() {
        let isl = tri_island[i];
        let mut nt3 = [0u32; 3];
        for k in 0..3 {
            let v = t[k];
            nt3[k] = *key.entry((v, isl)).or_insert_with(|| {
                let p = out_islands[isl as usize].texel(pos[v as usize]) / s;
                remap.push(v);
                uv.push([p.x, p.y]);
                remap.len() as u32 - 1
            });
        }
        new_tris.push(nt3);
    }
    Unwrap { remap, uv, tris: new_tris, tri_island, islands: out_islands, size }
}

/// Whether two triangles overlap with some area (touching edges and corners do not count).
fn overlap(a: &[Vec2; 3], b: &[Vec2; 3]) -> bool {
    for tri in [a, b] {
        for k in 0..3 {
            let e = tri[(k + 1) % 3] - tri[k];
            let n = Vec2::new(-e.y, e.x);
            let eps = 1e-5 * n.length() * e.length().max(1.0);
            let pa = a.iter().map(|p| p.dot(n));
            let pb = b.iter().map(|p| p.dot(n));
            let (amin, amax) = pa.fold((f32::MAX, f32::MIN), |m, x| (m.0.min(x), m.1.max(x)));
            let (bmin, bmax) = pb.fold((f32::MAX, f32::MIN), |m, x| (m.0.min(x), m.1.max(x)));
            if amax <= bmin + eps || bmax <= amin + eps {
                return false;
            }
        }
    }
    true
}
