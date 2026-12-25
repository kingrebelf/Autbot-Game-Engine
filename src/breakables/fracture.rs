//! Fracture geometry: things are cut into convex cells that fill them exactly, so volume and mass are conserved.
//!
//! A thing is one or more convex bodies (a box, a cylinder, the panels of a hollow crate, or the separate pieces
//! a kit or glTF mesh is assembled from). Each body is cut into Voronoi cells of seeded points: clustered round
//! the blow, in the plane of thin sheets, and stretched along the grain of wood. The same seed gives the same
//! pieces on every machine. A piece is drawn from a [`Frag`] kept in its entity's `data.kit.s`, so saves and
//! unloaded cells can rebuild its mesh.

use super::material::{Behaviour, BreakMat};
use crate::architect::kit;
use crate::treegen::{Mesh, MAT_SOLID};
use glam::{DVec3, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A repeatable random number stream (splitmix64).
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn f(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.f()
    }
}

pub fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// A convex polyhedron. Faces are counter-clockwise seen from outside.
#[derive(Clone, Debug, Default)]
pub struct Poly {
    pub verts: Vec<DVec3>,
    /// (true: a face made by breaking, corner indices)
    pub faces: Vec<(bool, Vec<u32>)>,
}

const EPS: f64 = 1e-7;

impl Poly {
    pub fn cuboid(half: DVec3) -> Poly {
        let v = |x: f64, y: f64, z: f64| DVec3::new(x, y, z) * half;
        Poly {
            verts: vec![v(-1., -1., -1.), v(1., -1., -1.), v(1., 1., -1.), v(-1., 1., -1.), v(-1., -1., 1.), v(1., -1., 1.), v(1., 1., 1.), v(-1., 1., 1.)],
            faces: [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [3, 7, 6, 2], [0, 4, 7, 3], [1, 2, 6, 5]].iter().map(|f| (false, f.to_vec())).collect(),
        }
    }

    /// An n-sided prism (or pyramid, `top` = 0) of the same volume as the round thing with these half sizes.
    pub fn round(half: DVec3, n: usize, top: f64) -> Poly {
        let k = (std::f64::consts::PI / (n as f64 * 0.5 * (std::f64::consts::TAU / n as f64).sin())).sqrt();
        let ring = |y: f64, r: f64| (0..n).map(move |i| (i as f64 / n as f64 * std::f64::consts::TAU, y, r)).map(|(a, y, r)| DVec3::new(a.cos() * r * k * half.x, y * half.y, a.sin() * r * k * half.z)).collect::<Vec<_>>();
        let mut verts = ring(-1.0, 1.0);
        let mut faces: Vec<(bool, Vec<u32>)> = vec![(false, (0..n as u32).collect())];
        let n32 = n as u32;
        if top <= 0.0 {
            verts.push(DVec3::Y * half.y);
            faces.extend((0..n32).map(|i| (false, vec![(i + 1) % n32, i, n32])));
        } else {
            verts.extend(ring(1.0, top));
            faces.push((false, (0..n32).rev().map(|i| i + n32).collect()));
            faces.extend((0..n32).map(|i| (false, vec![(i + 1) % n32, i, i + n32, (i + 1) % n32 + n32])));
        }
        Poly { verts, faces }
    }

    /// A ball of the same volume as an ellipsoid with these half sizes.
    pub fn ball(half: DVec3) -> Poly {
        let (seg, rings) = (10u32, 6u32);
        let mut pts = vec![DVec3::Y, -DVec3::Y];
        for r in 1..rings {
            let phi = r as f64 / rings as f64 * std::f64::consts::PI;
            for s in 0..seg {
                let a = s as f64 / seg as f64 * std::f64::consts::TAU;
                pts.push(DVec3::new(phi.sin() * a.cos(), phi.cos(), phi.sin() * a.sin()));
            }
        }
        let mut p = Poly::hull(&pts).unwrap_or_else(|| Poly::cuboid(DVec3::ONE));
        let k = (4.0 / 3.0 * std::f64::consts::PI / p.volume().max(1e-9)).cbrt();
        p.verts.iter_mut().for_each(|v| *v = *v * k * half);
        p
    }

    /// The convex hull of points (None when they are flat or too few).
    pub fn hull(pts: &[DVec3]) -> Option<Poly> {
        use rapier3d_f64::parry::transformation::try_convex_hull;
        if pts.len() < 4 {
            return None;
        }
        let v: Vec<rapier3d_f64::prelude::Vector> = pts.iter().map(|p| rapier3d_f64::prelude::Vector::new(p.x, p.y, p.z)).collect();
        let (vs, ts) = try_convex_hull(&v).ok()?;
        let p = Poly { verts: vs.iter().map(|p| DVec3::new(p.x, p.y, p.z)).collect(), faces: ts.iter().map(|t| (false, t.to_vec())).collect() };
        (p.volume() > 1e-9).then_some(p)
    }

    pub fn shifted(mut self, d: DVec3) -> Poly {
        self.verts.iter_mut().for_each(|v| *v += d);
        self
    }

    pub fn bounds(&self) -> (DVec3, DVec3) {
        self.verts.iter().fold((DVec3::splat(f64::MAX), DVec3::splat(f64::MIN)), |(a, b), v| (a.min(*v), b.max(*v)))
    }

    /// Volume and centre of mass.
    pub fn mass_centre(&self) -> (f64, DVec3) {
        let Some(&o) = self.verts.first() else { return (0.0, DVec3::ZERO) };
        let (mut vol, mut c) = (0.0, DVec3::ZERO);
        for (_, f) in &self.faces {
            for k in 1..f.len().saturating_sub(1) {
                let (a, b, d) = (self.verts[f[0] as usize] - o, self.verts[f[k] as usize] - o, self.verts[f[k + 1] as usize] - o);
                let v = a.dot(b.cross(d)) / 6.0;
                vol += v;
                c += (a + b + d) * 0.25 * v;
            }
        }
        (vol, if vol.abs() > 1e-15 { o + c / vol } else { o })
    }

    pub fn volume(&self) -> f64 {
        self.mass_centre().0
    }

    /// The part on the near side of a plane: points with `n . x <= d`. None when nothing is left.
    pub fn clip(&self, n: DVec3, d: f64) -> Option<Poly> {
        let len = n.length();
        if len < 1e-12 {
            return Some(self.clone());
        }
        let (n, d) = (n / len, d / len);
        let side: Vec<f64> = self.verts.iter().map(|v| n.dot(*v) - d).collect();
        if side.iter().all(|s| *s <= EPS) {
            return Some(self.clone());
        }
        if side.iter().all(|s| *s >= -EPS) {
            return None;
        }
        let mut out = Poly::default();
        let mut map: Vec<u32> = vec![u32::MAX; self.verts.len()];
        let mut cut: HashMap<(u32, u32), u32> = HashMap::new();
        // edges of the new face, from corner to corner
        let mut rim: HashMap<u32, u32> = HashMap::new();
        for (made, f) in &self.faces {
            let mut g: Vec<u32> = Vec::with_capacity(f.len() + 2);
            let mut on: Vec<bool> = Vec::with_capacity(f.len() + 2);
            for k in 0..f.len() {
                let (a, b) = (f[k], f[(k + 1) % f.len()]);
                let (sa, sb) = (side[a as usize], side[b as usize]);
                if sa <= EPS {
                    if map[a as usize] == u32::MAX {
                        map[a as usize] = out.verts.len() as u32;
                        out.verts.push(self.verts[a as usize]);
                    }
                    g.push(map[a as usize]);
                    on.push(sa.abs() <= EPS);
                }
                if (sa < -EPS && sb > EPS) || (sa > EPS && sb < -EPS) {
                    let key = (a.min(b), a.max(b));
                    let i = *cut.entry(key).or_insert_with(|| {
                        let (p, q, s, t) = (self.verts[key.0 as usize], self.verts[key.1 as usize], side[key.0 as usize], side[key.1 as usize]);
                        out.verts.push(p + (q - p) * (s / (s - t)));
                        out.verts.len() as u32 - 1
                    });
                    g.push(i);
                    on.push(true);
                }
            }
            if g.len() < 3 {
                continue;
            }
            // an edge of this face lying in the plane is walked the other way round by the new face
            for k in 0..g.len() {
                let j = (k + 1) % g.len();
                if on[k] && on[j] {
                    rim.insert(g[j], g[k]);
                }
            }
            out.faces.push((*made, g));
        }
        if let Some((&start, _)) = rim.iter().min_by_key(|x| *x.0) {
            let mut face = vec![start];
            let mut at = start;
            while let Some(&nx) = rim.get(&at) {
                if nx == start || face.len() > rim.len() {
                    break;
                }
                face.push(nx);
                at = nx;
            }
            if face.len() >= 3 {
                out.faces.push((true, face));
            }
        }
        (out.faces.len() >= 4 && out.volume() > 1e-10).then_some(out)
    }
}

/// How a body's own surface is drawn on its pieces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub mat: u32,
    pub layer: u32,
    pub col: [f32; 3],
    /// the entity's colour multiplies it
    pub tint: bool,
}

impl Look {
    pub const PLAIN: Look = Look { mat: MAT_SOLID, layer: 0, col: [1.0; 3], tint: true };
}

/// One convex body a thing is made of.
#[derive(Clone, Debug)]
pub struct Body {
    pub poly: Poly,
    pub look: Look,
}

/// The breaking material a kit material stands for.
pub fn mat_of_kit(id: u32) -> Option<&'static str> {
    Some(match id {
        kit::M_PLASTER | kit::M_MUD => "plaster",
        kit::M_BRICK | kit::M_TILE => "brick",
        kit::M_STONE | kit::M_RUBBLE | kit::M_SLATE | kit::M_PAVING | kit::M_CURB => "stone",
        kit::M_SIDING | kit::M_WOOD | kit::M_THATCH | kit::M_TIMBER | kit::M_DOOR => "wood",
        kit::M_METAL => "metal",
        kit::M_GLASS => "glass",
        kit::M_CONCRETE | kit::M_ROOFING | kit::M_FACADE => "concrete",
        _ => return None,
    })
}

/// The panels of a hollow box or drum with walls `t` thick, not overlapping.
pub fn hollow_panels(half: DVec3, t: f64, round: bool) -> Vec<Poly> {
    let t = t.min(half.min_element() * 0.5);
    let mut v = vec![];
    if round {
        for s in [-1.0, 1.0] {
            v.push(Poly::round(DVec3::new(half.x, t * 0.5, half.z), 12, 1.0).shifted(DVec3::Y * s * (half.y - t * 0.5)));
        }
        let n = 10;
        let r = half.x.min(half.z);
        for i in 0..n {
            // a stave: a slab between two radial planes
            let a = |k: f64| (i as f64 + k) / n as f64 * std::f64::consts::TAU;
            let p = |ang: f64, r: f64, y: f64| DVec3::new(ang.cos() * r, y, ang.sin() * r);
            let y = half.y - t;
            let pts: Vec<DVec3> = [a(0.0), a(1.0)].iter().flat_map(|&g| [p(g, r, -y), p(g, r, y), p(g, r - t, -y), p(g, r - t, y)]).collect();
            v.extend(Poly::hull(&pts));
        }
        return v;
    }
    let mut add = |h: DVec3, c: DVec3| v.push(Poly::cuboid(h).shifted(c));
    for s in [-1.0, 1.0] {
        add(DVec3::new(half.x, t * 0.5, half.z), DVec3::Y * s * (half.y - t * 0.5));
        add(DVec3::new(half.x, half.y - t, t * 0.5), DVec3::Z * s * (half.z - t * 0.5));
        add(DVec3::new(t * 0.5, half.y - t, half.z - t), DVec3::X * s * (half.x - t * 0.5));
    }
    v
}

/// Which connected piece each triangle of a mesh belongs to. Corners in the same place are one corner, if they are
/// at most `within` places apart in the vertex list.
pub fn pieces_of(m: &Mesh, within: u32) -> Vec<u32> {
    fn find(up: &mut [u32], mut i: u32) -> u32 {
        while up[i as usize] != i {
            up[i as usize] = up[up[i as usize] as usize];
            i = up[i as usize];
        }
        i
    }
    // (half a millimetre in things of a metre: kit meshes are in a unit box)
    let mut ids: HashMap<[i32; 3], (u32, u32)> = HashMap::new();
    let mut n = 0;
    let vid: Vec<u32> = m
        .vertices
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let e = ids.entry(v.pos.map(|x| (x * 2000.0).round() as i32)).or_insert((u32::MAX, 0));
            if e.0 == u32::MAX || i as u32 - e.1 > within {
                e.0 = n;
                n += 1;
            }
            e.1 = i as u32;
            e.0
        })
        .collect();
    let mut up: Vec<u32> = (0..n).collect();
    for t in m.indices.chunks_exact(3) {
        let a = find(&mut up, vid[t[0] as usize]);
        for k in 1..3 {
            let b = find(&mut up, vid[t[k] as usize]);
            up[b as usize] = a;
        }
    }
    m.indices.chunks_exact(3).map(|t| find(&mut up, vid[t[0] as usize])).collect()
}

/// The separate pieces a mesh is assembled from, each as its convex hull, in the mesh's space times `scale`.
/// Flat sheets are given 8 mm of thickness. At most `max`, the largest. `within`: see [`pieces_of`].
pub fn bodies_of_mesh(m: &Mesh, scale: DVec3, max: usize, within: u32) -> Vec<Body> {
    let of = pieces_of(m, within);
    let mut comps: std::collections::BTreeMap<u32, Vec<u32>> = Default::default();
    for (t, p) in m.indices.chunks_exact(3).zip(of) {
        comps.entry(p).or_default().extend_from_slice(t);
    }
    let mut out: Vec<(f64, Body)> = vec![];
    for tris in comps.values() {
        let pt = |i: u32| DVec3::from(Vec3::from(m.vertices[i as usize].pos)) * scale;
        let mut pts: Vec<DVec3> = tris.iter().map(|&i| pt(i)).collect();
        pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)).then(a.z.total_cmp(&b.z)));
        pts.dedup_by(|a, b| a.distance_squared(*b) < 1e-10);
        let n = (pt(tris[1]) - pt(tris[0])).cross(pt(tris[2]) - pt(tris[0])).normalize_or_zero();
        let flat = pts.iter().all(|p| (*p - pts[0]).dot(n).abs() < 0.004);
        if flat {
            let more: Vec<DVec3> = pts.iter().map(|p| *p - n * 0.008).collect();
            pts.extend(more);
        }
        let Some(poly) = Poly::hull(&pts) else { continue };
        let v = &m.vertices[tris[0] as usize];
        let c = v.color.to_le_bytes();
        let mat = v.flags & 255;
        let kit_mat = mat_of_kit(mat).is_some() || mat == kit::M_PAINT;
        let look = Look { mat: if kit_mat { mat } else { MAT_SOLID }, layer: if kit_mat { (v.flags >> 20) & 255 } else { 0 }, col: [c[0], c[1], c[2]].map(|x| x as f32 / 255.0), tint: !kit_mat || c[3] > 127 };
        out.push((poly.volume(), Body { poly, look }));
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.truncate(max);
    out.into_iter().map(|x| x.1).collect()
}

/// How many pieces a body of this size breaks into (at least 1).
pub fn piece_count(size: DVec3, m: &BreakMat) -> usize {
    let mut d = [size.x, size.y, size.z];
    d.sort_by(f64::total_cmp);
    let p = m.piece;
    let n = match m.behaviour {
        // splinters run the length: the count grows with the section and, slower, the length
        Behaviour::Splinter => (d[1] / (p * 0.45)).max(1.0) * (d[0] / (p * 0.45)).max(1.0) * (d[2] / (p * 3.0)).max(1.0) + 1.0,
        _ => (d[2] / p).max(1.0) * (d[1] / p).max(1.0) * (d[0] / p).max(1.0),
    };
    (n.round() as usize).clamp(1, m.max_pieces)
}

/// Cut a convex body into `n` cells that fill it. `hit` is where the blow landed (body space): pieces are
/// smallest there. Deterministic in all of its arguments.
pub fn fracture(body: &Poly, m: &BreakMat, n: usize, hit: DVec3, seed: u64) -> Vec<Poly> {
    if n <= 1 {
        return vec![body.clone()];
    }
    let (lo, hi) = body.bounds();
    let size = hi - lo;
    let axis = |i: usize| [DVec3::X, DVec3::Y, DVec3::Z][i];
    let dims = [size.x, size.y, size.z];
    let order = {
        let mut o = [0usize, 1, 2];
        o.sort_by(|a, b| dims[*a].total_cmp(&dims[*b]));
        o
    };
    // a sheet cracks through its thickness: its cells are prisms
    let thin = dims[order[0]] < dims[order[1]] * 0.25;
    // wood splits along the grain, which runs the long way
    let stretch = if m.behaviour == Behaviour::Splinter { DVec3::ONE + axis(order[2]) * 4.0 } else { DVec3::ONE };
    let mut rng = Rng(seed ^ 0x6272_6561_6b61_626c);
    let mid = (lo + hi) * 0.5;
    let hit = hit.clamp(lo, hi);
    let pull = match m.behaviour {
        Behaviour::Shatter => 1.0,
        Behaviour::Splinter => 0.0,
        _ => 0.5,
    };
    let mut seeds: Vec<DVec3> = Vec::with_capacity(n);
    for _ in 0..n * 20 {
        if seeds.len() == n {
            break;
        }
        let mut p = lo + size * DVec3::new(rng.f(), rng.f(), rng.f());
        p = hit + (p - hit) * rng.f().powf(pull * 0.8);
        if thin {
            let a = axis(order[0]);
            p += a * (mid - p).dot(a);
        }
        // (no two seeds on top of each other: slivers)
        let gap = (size.length() / (n as f64).sqrt() * 0.12).max(0.01);
        if seeds.iter().any(|q| ((*q - p) / stretch).length() < gap * 0.6) {
            continue;
        }
        seeds.push(p);
    }
    let mut out = vec![];
    for (i, si) in seeds.iter().enumerate() {
        let mut cell = Some(body.clone());
        // nearest first: later planes mostly miss
        let mut near: Vec<(f64, DVec3)> = seeds.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, q)| (((*q - *si) / stretch).length_squared(), *q)).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, sj) in near {
            let Some(c) = cell else { break };
            let k = 1.0 / (stretch * stretch);
            let nrm = (sj - *si) * k * 2.0;
            let d = (sj * sj * k).element_sum() - (*si * *si * k).element_sum();
            cell = c.clip(nrm, d);
        }
        out.extend(cell);
    }
    if out.is_empty() {
        out.push(body.clone());
    }
    out
}

/// One piece as its entity keeps it (`data.kit.s`): corners in millimetres from the middle of its box, faces with
/// a leading 1 for a broken face, how the old surface and the broken faces are drawn.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Frag {
    pub p: Vec<i32>,
    pub f: Vec<Vec<u32>>,
    /// kit material, texture layer, 1 = tinted by the entity's colour
    pub o: [u32; 3],
    pub oc: [f32; 3],
    /// kit material of the broken faces and their colour
    pub i: u32,
    pub ic: [f32; 3],
}

impl Frag {
    /// The piece, the middle of its box (in the space of `poly`) and its box size.
    pub fn new(poly: &Poly, look: &Look, m: &BreakMat) -> (Frag, DVec3, DVec3) {
        let (lo, hi) = poly.bounds();
        let c = (lo + hi) * 0.5;
        let mm = |x: f64| (x * 1000.0).round() as i32;
        let r3 = |c: [f32; 3]| c.map(|x| (x * 1000.0).round() / 1000.0);
        let f = Frag {
            p: poly.verts.iter().flat_map(|v| [mm(v.x - c.x), mm(v.y - c.y), mm(v.z - c.z)]).collect(),
            f: poly.faces.iter().map(|(cut, f)| std::iter::once(*cut as u32).chain(f.iter().copied()).collect()).collect(),
            o: [look.mat, look.layer, look.tint as u32],
            oc: r3(look.col),
            i: m.inner,
            ic: r3(m.inner_col),
        };
        let size = f.size();
        (f, c, size)
    }

    pub fn points(&self) -> Vec<DVec3> {
        self.p.chunks_exact(3).map(|c| DVec3::new(c[0] as f64, c[1] as f64, c[2] as f64) * 0.001).collect()
    }

    pub fn size(&self) -> DVec3 {
        let half = self.points().iter().fold(DVec3::splat(0.002), |a, p| a.max(p.abs()));
        half * 2.0
    }

    pub fn key(&self) -> String {
        format!("arch:s{:016x}", hash(&serde_json::to_string(self).unwrap_or_default()))
    }

    /// The mesh in the unit box an entity of scale [`Frag::size`] draws.
    pub fn mesh(&self) -> Mesh {
        let mut m = Mesh::default();
        let pts: Vec<Vec3> = self.points().iter().map(|p| p.as_vec3()).collect();
        let size = self.size().as_vec3();
        for f in &self.f {
            let Some((cut, idx)) = f.split_first() else { continue };
            let c: Vec<Vec3> = idx.iter().filter_map(|&i| pts.get(i as usize).copied()).collect();
            if c.len() < 3 {
                continue;
            }
            let mut n = Vec3::ZERO;
            for k in 0..c.len() {
                n += c[k].cross(c[(k + 1) % c.len()]);
            }
            let n = n.normalize_or(Vec3::Y);
            let (mat, layer, col, tint) = if *cut == 1 { (self.i, if self.i == kit::M_GLASS { 255 } else { 0 }, self.ic, 0.0) } else { (self.o[0], self.o[1], self.oc, self.o[2] as f32) };
            let a = n.abs();
            let dom = if a.x >= a.y && a.x >= a.z { 0 } else if a.y >= a.z { 1 } else { 2 };
            // metres on the face, the way the kit's materials take them: v up a wall; u along the grain of wood
            let (mut u, mut v) = match dom {
                0 => (2, 1),
                1 => (0, 2),
                _ => (0, 1),
            };
            if mat == kit::M_WOOD && size[v] > size[u] {
                std::mem::swap(&mut u, &mut v);
            }
            let base = m.vertices.len() as u32;
            for p in &c {
                m.vert_ex(*p, n, Vec3::from(col), tint, [p[u] + size[u] * 0.5, p[v] + size[v] * 0.5], mat, 1.0, 0, layer);
            }
            for k in 1..c.len() as u32 - 1 {
                m.tri(base, base + k, base + k + 1);
            }
        }
        kit::unitize(m, size, 0.0)
    }
}
