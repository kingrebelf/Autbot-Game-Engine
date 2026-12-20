//! The vehicle as it is drawn: BeamNG flexbodies (meshes bent by the nodes they sit among), props (meshes
//! carried rigidly by three nodes) and tyres (made here, since stock tyre meshes are not in mods).
//!
//! Each vertex is bound, once, to three nearby nodes of its flexbody's node groups: the nearest, and two more
//! chosen so the three span a good frame. The vertex is stored as coefficients in that frame
//! (`p = n0 + a (n1 - n0) + b (n2 - n0) + c e3`, with `e3` the frame's normal scaled to a length), so it
//! follows the nodes wherever they go: dents, broken-off panels and spinning wheels come out of the soft-body
//! simulation for free. This is how BeamNG's flexbodies work too.
//!
//! Vertices are written in the car's own frame (from its reference nodes), so a part only needs uploading
//! again when its nodes have moved relative to the car: a body panel after a crash, a wheel as it turns.

use super::dae::{self, DaeMesh};
use super::def::VehicleDef;
use super::materials::{Kind, MatLib, M_VEH};
use super::vfs::Vfs;
use crate::treegen::{pack_snorm, Mesh, Vertex};
use glam::{DMat3, DMat4, DVec3, Vec2, Vec3};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Default)]
pub struct Bind {
    pub n: [u32; 3],
    pub c: [f32; 3],
    pub nc: [f32; 3],
}

/// One flexbody, prop or tyre: a run of vertices in the vehicle's mesh.
pub struct Chunk {
    pub name: String,
    pub first: u32,
    pub binds: Vec<Bind>,
    /// the vertices as first built (colour, uv and flags are kept; position and normal are rewritten)
    pub verts: Vec<Vertex>,
    /// nodes this chunk depends on, and where they were (car frame) when it was last written
    pub nodes: Vec<u32>,
    pub last: Vec<Vec3>,
    pub dirty: bool,
    /// an animated prop (steering wheel, gauge needle): turned about an axis by `angle` (dash.rs sets it)
    pub rig: Option<Rig>,
}

/// How an animated prop turns: about `axis` through `pivot` (vehicle space at rest), carried by the frame of
/// its three nodes.
#[derive(Clone, Debug)]
pub struct Rig {
    /// the prop's index in `VehicleDef::props`, and its function (steering, rpm, wheelspeed...)
    pub prop: usize,
    pub func: String,
    pub pivot: Vec3,
    pub axis: Vec3,
    /// the three nodes' frame at rest, and its inverse
    pub m_rest: glam::Mat3,
    pub inv_rest: glam::Mat3,
    pub p0_rest: Vec3,
    /// radians, right-handed about `axis`
    pub angle: f32,
    last_angle: f32,
}

/// Paint finish per slot (tuning.rs `PaintSlot`): metallic, roughness, clear coat, all 0..1.
#[derive(Clone, Copy, Debug)]
pub struct Finish {
    pub metallic: f32,
    pub roughness: f32,
    pub clearcoat: f32,
}

impl Default for Finish {
    fn default() -> Self {
        Finish { metallic: 0.0, roughness: 0.4, clearcoat: 1.0 }
    }
}

/// Prop functions that move a mesh, and whether they turn like a steering wheel (true) or a needle.
pub fn animated(func: &str) -> Option<bool> {
    match func {
        "steering" => Some(true),
        "rpm" | "rpmTacho" | "rpmtacho" | "tacho" | "wheelspeed" | "airspeed" | "speedo" | "fuel" | "watertemp" | "oiltemp" | "turboBoost" | "boost" => Some(false),
        _ => None,
    }
}

/// The direction a mesh is thinnest in (the normal of a steering wheel's rim or a gauge face), by the
/// smallest eigenvector of the covariance of its points.
pub fn thin_axis(pts: &[Vec3]) -> (Vec3, Vec3) {
    let n = pts.len().max(1) as f32;
    let c = pts.iter().copied().sum::<Vec3>() / n;
    let mut m = [[0.0f32; 3]; 3];
    for p in pts {
        let d = *p - c;
        let a = d.to_array();
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += a[i] * a[j];
            }
        }
    }
    let cov = glam::Mat3::from_cols_array_2d(&m);
    // power iteration on (trace I - cov) finds the smallest eigenvector of cov
    let tr = cov.x_axis.x + cov.y_axis.y + cov.z_axis.z + 1e-6;
    let shifted = glam::Mat3::from_diagonal(Vec3::splat(tr)) - cov;
    let mut v = Vec3::new(0.3, 0.9, 0.2).normalize();
    for _ in 0..64 {
        v = (shifted * v).normalize_or(Vec3::Y);
    }
    (c, v)
}

pub struct Visual {
    pub mesh: Mesh,
    pub chunks: Vec<Chunk>,
    pub missing_meshes: Vec<String>,
    pub missing_textures: Vec<String>,
    pub materials: usize,
    pub triangles: usize,
}

#[inline]
fn frame(p0: DVec3, p1: DVec3, p2: DVec3) -> DMat3 {
    let e1 = p1 - p0;
    let e2 = p2 - p0;
    let c = e1.cross(e2);
    let e3 = c / c.length().max(1e-12).sqrt();
    DMat3::from_cols(e1, e2, e3)
}

#[inline]
fn frame_f(p0: Vec3, p1: Vec3, p2: Vec3) -> (Vec3, Vec3, Vec3) {
    let e1 = p1 - p0;
    let e2 = p2 - p0;
    let c = e1.cross(e2);
    (e1, e2, c / c.length().max(1e-12).sqrt())
}

/// Bind a point (and its normal) to three of the candidate nodes.
pub(crate) fn bind(rest: &[DVec3], cand: &[u32], p: DVec3, n: DVec3) -> Option<Bind> {
    if cand.len() < 3 {
        return None;
    }
    // the nearest few
    let mut near: Vec<(f64, u32)> = cand.iter().map(|&i| (rest[i as usize].distance_squared(p), i)).collect();
    let k = near.len().min(10);
    near.select_nth_unstable_by(k - 1, |a, b| a.0.partial_cmp(&b.0).unwrap());
    near.truncate(k);
    near.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let n0 = near[0].1;
    let p0 = rest[n0 as usize];
    let mut best: Option<(f64, u32, u32)> = None;
    let mut fallback: Option<(f64, u32, u32)> = None;
    for i in 1..near.len() {
        for j in i + 1..near.len() {
            let (a, b) = (near[i].1, near[j].1);
            let e1 = rest[a as usize] - p0;
            let e2 = rest[b as usize] - p0;
            let (l1, l2) = (e1.length(), e2.length());
            if l1 < 0.01 || l2 < 0.01 {
                continue;
            }
            let sin = e1.cross(e2).length() / (l1 * l2);
            let reach = near[i].0.sqrt() + near[j].0.sqrt();
            if sin > 0.35 && best.is_none_or(|bb| reach < bb.0) {
                best = Some((reach, a, b));
            }
            if fallback.is_none_or(|f| -sin < f.0) {
                fallback = Some((-sin, a, b));
            }
        }
    }
    let (_, a, b) = best.or(fallback)?;
    let m = frame(p0, rest[a as usize], rest[b as usize]);
    if m.determinant().abs() < 1e-14 {
        return None;
    }
    let inv = m.inverse();
    let c = inv * (p - p0);
    let nc = inv * n;
    Some(Bind { n: [n0, a, b], c: c.as_vec3().to_array(), nc: nc.as_vec3().to_array() })
}

fn rot_matrix(rot_deg: DVec3) -> DMat4 {
    let r = rot_deg * (std::f64::consts::PI / 180.0);
    DMat4::from_rotation_z(r.z) * DMat4::from_rotation_y(r.y) * DMat4::from_rotation_x(r.x)
}

/// Build the drawable vehicle. `paints` are the configuration's paints (linear RGBA).
#[cfg_attr(not(test), allow(dead_code))]
pub fn build(vfs: &Vfs, d: &VehicleDef, paints: &[[f32; 4]]) -> Visual {
    build_with(vfs, d, paints, &[])
}

/// `build` with a finish (metallic, roughness, clear coat) per paint slot.
pub fn build_with(vfs: &Vfs, d: &VehicleDef, paints: &[[f32; 4]], finish: &[Finish]) -> Visual {
    let rest: Vec<DVec3> = d.nodes.iter().map(|n| n.pos).collect();
    // which meshes are wanted, and from which files
    let wanted: HashSet<String> = d.flexbodies.iter().map(|f| f.mesh.clone()).chain(d.props.iter().map(|p| p.mesh.clone())).filter(|m| !m.is_empty() && m != "SPOTLIGHT" && m != "POINTLIGHT").collect();
    let mut meshes: HashMap<String, DaeMesh> = HashMap::new();
    // the model's main file first (named after the model), then the rest
    let mut files = d.mesh_files.clone();
    files.sort_by_key(|f| (!f.rsplit('/').next().unwrap_or("").starts_with(&d.model.to_lowercase()), f.len()));
    for f in &files {
        let still: HashSet<String> = wanted.iter().filter(|w| !meshes.contains_key(*w)).cloned().collect();
        if still.is_empty() {
            break;
        }
        let Ok(text) = vfs.read_text(f) else { continue };
        if let Ok(list) = dae::load(&text, Some(&still)) {
            for m in list {
                meshes.entry(m.name.clone()).or_insert(m);
            }
        }
    }
    let mut mats = MatLib::load(vfs, &d.material_files);
    let mut vm_cache: HashMap<String, super::materials::VMat> = HashMap::new();
    let mut vis = Visual { mesh: Mesh::default(), chunks: vec![], missing_meshes: vec![], missing_textures: vec![], materials: mats.len(), triangles: 0 };

    // node candidates by group
    let mut by_group: HashMap<&str, Vec<u32>> = HashMap::new();
    for (i, n) in d.nodes.iter().enumerate() {
        for g in &n.groups {
            by_group.entry(g.as_str()).or_default().push(i as u32);
        }
    }
    let all: Vec<u32> = (0..d.nodes.len() as u32).collect();

    // (name, mesh parts in vehicle space, candidate nodes or a fixed frame)
    enum Anchor {
        Groups(Vec<u32>),
        Frame([u32; 3]),
    }
    let mut jobs: Vec<(String, Vec<dae::Part>, Anchor, Option<(usize, Vec3)>)> = vec![];
    for f in &d.flexbodies {
        let Some(m) = meshes.get(&f.mesh) else {
            if wanted.contains(&f.mesh) {
                vis.missing_meshes.push(f.mesh.clone());
            }
            continue;
        };
        let mut parts = m.parts.clone();
        let placed = f.pos != DVec3::ZERO || f.rot != DVec3::ZERO || f.scale != DVec3::ONE;
        {
            // BeamNG reads a flexbody's vertices as they are in the mesh, without its node's transform (a hood
            // whose node sits at its hinge is still modelled in place); placed by the jbeam, pos, rot and scale
            // apply on top
            let back = m.fix * (m.fix.inverse() * m.world).inverse();
            let place = if placed { DMat4::from_translation(f.pos) * rot_matrix(f.rot) * DMat4::from_scale(f.scale) } else { DMat4::IDENTITY };
            let t = place * back;
            let nt = DMat3::from_mat4(t).inverse().transpose();
            for p in parts.iter_mut() {
                for v in p.pos.iter_mut() {
                    *v = t.transform_point3(v.as_dvec3()).as_vec3();
                }
                for n in p.nrm.iter_mut() {
                    *n = (nt * n.as_dvec3()).normalize_or_zero().as_vec3();
                }
            }
        }
        let mut cand: Vec<u32> = f.groups.iter().flat_map(|g| by_group.get(g.as_str()).cloned().unwrap_or_default()).collect();
        cand.sort_unstable();
        cand.dedup();
        if cand.len() < 3 {
            cand = all.clone();
        }
        jobs.push((f.mesh.clone(), parts, Anchor::Groups(cand), None));
    }
    for (pi, p) in d.props.iter().enumerate() {
        let Some(m) = meshes.get(&p.mesh) else { continue };
        let mut parts = m.parts.clone();
        // the point a needle turns about: the mesh's own origin
        let mut origin = m.world.w_axis.truncate().as_vec3();
        if m.world.w_axis.truncate().length() < 0.02 {
            // modelled at the origin: it sits at the reference node, moved by baseTranslation
            let at = rest[p.id_ref] + p.base_translation;
            origin = at.as_vec3();
            for q in parts.iter_mut() {
                for v in q.pos.iter_mut() {
                    *v += at.as_vec3();
                }
            }
        }
        jobs.push((p.mesh.clone(), parts, Anchor::Frame([p.id_ref as u32, p.id_x as u32, p.id_y as u32]), Some((pi, origin))));
    }

    for (name, parts, anchor, prop) in jobs {
        let mut verts: Vec<Vertex> = vec![];
        let mut binds: Vec<Bind> = vec![];
        let mut idx: Vec<u32> = vec![];
        for part in &parts {
            let vm = vm_cache.entry(part.material.clone()).or_insert_with(|| mats.get(vfs, &d.model, &part.material)).clone();
            if vm.kind == Kind::Hidden {
                continue;
            }
            // lamps: which light function lights this material (the layer byte of a lamp vertex)
            let glow_lamp = d.glow_map.get(&part.material).is_some_and(|g| {
                let on = g.get("on").and_then(|x| x.as_str()).unwrap_or("").to_lowercase();
                ["light", "lamp", "signal", "glow"].iter().any(|w| on.contains(w))
            });
            let lamp_fn = if vm.kind == Kind::Lamp || glow_lamp { Some(super::lights::material_function(&part.material, &d.glow_map).unwrap_or(super::lights::F_GENERIC)) } else { None };
            let b: Vec<Option<Bind>> = match &anchor {
                Anchor::Groups(cand) => part.pos.par_iter().zip(part.nrm.par_iter()).map(|(p, n)| bind(&rest, cand, p.as_dvec3(), n.as_dvec3())).collect(),
                Anchor::Frame(f) => {
                    let m = frame(rest[f[0] as usize], rest[f[1] as usize], rest[f[2] as usize]);
                    if m.determinant().abs() < 1e-14 {
                        continue;
                    }
                    let inv = m.inverse();
                    let p0 = rest[f[0] as usize];
                    part.pos.iter().zip(part.nrm.iter()).map(|(p, n)| Some(Bind { n: *f, c: (inv * (p.as_dvec3() - p0)).as_vec3().to_array(), nc: (inv * n.as_dvec3()).as_vec3().to_array() })).collect()
                }
            };
            let base = verts.len() as u32;
            // vertices that could not be bound are dropped with their triangles
            let mut remap = vec![u32::MAX; part.pos.len()];
            for (i, bb) in b.into_iter().enumerate() {
                let Some(bb) = bb else { continue };
                let mut s = vm.shade_with(part.uv[i], paints, finish);
                if let Some(f) = lamp_fn {
                    s.material = super::materials::M_VEH_LAMP;
                    s.layer = f;
                }
                remap[i] = base + (verts.len() as u32 - base);
                verts.push(Vertex {
                    pos: part.pos[i].to_array(),
                    normal: pack_snorm(part.nrm[i]),
                    color: pack_rgba([s.color[0], s.color[1], s.color[2], 0.0]),
                    uv: part.uv[i].to_array(),
                    // (a textured material's index is 12 bits: layer byte and LOD nibble, see pbr::split_index)
                    flags: s.material | (((s.ao * 255.0) as u32).min(255) << 8) | ((s.layer & 255) << 20) | (((s.layer >> 8) & 15) << 16),
                });
                binds.push(bb);
            }
            for t in part.idx.chunks(3) {
                let (a, b2, c) = (remap[t[0] as usize], remap[t[1] as usize], remap[t[2] as usize]);
                if a != u32::MAX && b2 != u32::MAX && c != u32::MAX {
                    idx.extend_from_slice(&[a, b2, c]);
                }
            }
        }
        let rig = match (&anchor, prop) {
            (Anchor::Frame(f), Some((pi, origin))) if !verts.is_empty() => d.props.get(pi).and_then(|p| animated(&p.func).map(|wheel| (p, wheel))).and_then(|(p, wheel)| {
                let pts: Vec<Vec3> = verts.iter().map(|v| Vec3::from(v.pos)).collect();
                let (centre, mut axis) = thin_axis(&pts);
                // towards the driver (+y is the back of the car in vehicle space)
                if axis.y < 0.0 {
                    axis = -axis;
                }
                let m = frame(rest[f[0] as usize], rest[f[1] as usize], rest[f[2] as usize]);
                (m.determinant().abs() > 1e-14).then(|| Rig {
                    prop: pi,
                    func: p.func.clone(),
                    pivot: if wheel { centre } else { origin },
                    axis,
                    m_rest: m.as_mat3(),
                    inv_rest: m.inverse().as_mat3(),
                    p0_rest: rest[f[0] as usize].as_vec3(),
                    angle: 0.0,
                    last_angle: 0.0,
                })
            }),
            _ => None,
        };
        push_chunk(&mut vis, name, verts, binds, idx);
        if let Some(r) = rig {
            if let Some(c) = vis.chunks.last_mut() {
                c.rig = Some(r);
            }
        }
    }

    // tyres
    for (wi, w) in d.wheels.iter().enumerate() {
        if !w.has_tire || w.tire_nodes.len() < 6 {
            continue;
        }
        let (verts, binds, idx) = tyre_mesh(&rest, d, wi);
        push_chunk(&mut vis, format!("tyre {}", w.name), verts, binds, idx);
    }
    vis.missing_textures = std::mem::take(&mut mats.missing_textures);
    vis.missing_textures.sort();
    vis.missing_textures.dedup();
    vis
}

fn pack_rgba(c: [f32; 4]) -> u32 {
    let f = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u32;
    f(c[0]) | (f(c[1]) << 8) | (f(c[2]) << 16) | (f(c[3]) << 24)
}

fn push_chunk(vis: &mut Visual, name: String, verts: Vec<Vertex>, binds: Vec<Bind>, idx: Vec<u32>) {
    if idx.is_empty() {
        return;
    }
    let first = vis.mesh.vertices.len() as u32;
    vis.mesh.indices.extend(idx.iter().map(|i| i + first));
    vis.mesh.vertices.extend_from_slice(&verts);
    vis.triangles += idx.len() / 3;
    let mut nodes: Vec<u32> = binds.iter().flat_map(|b| b.n).collect();
    nodes.sort_unstable();
    nodes.dedup();
    let last = vec![Vec3::splat(f32::MAX); nodes.len()];
    vis.chunks.push(Chunk { name, first, binds, verts, nodes, last, dirty: true, rig: None });
}

/// A tyre of the wheel's size, bound to its tyre and hub nodes, so it squashes, rolls and goes flat.
fn tyre_mesh(rest: &[DVec3], d: &VehicleDef, wi: usize) -> (Vec<Vertex>, Vec<Bind>, Vec<u32>) {
    let w = &d.wheels[wi];
    let axis = (rest[w.node2] - rest[w.node1]).normalize_or(DVec3::X);
    let centre = w.tire_nodes.iter().map(|&i| rest[i]).sum::<DVec3>() / w.tire_nodes.len() as f64;
    let u = axis.any_orthonormal_vector();
    let v = axis.cross(u);
    let (r, hub, hw) = (w.radius, w.hub_radius.min(w.radius * 0.9), w.width * 0.5);
    // the cross-section, from the rim on one side over the tread to the rim on the other: (radius, axial)
    let side = |k: f64| -> [(f64, f64); 6] {
        [(hub + 0.005, k * hw * 0.9), (hub + (r - hub) * 0.45, k * hw * 1.02), (r - (r - hub) * 0.12, k * hw * 0.98), (r - 0.008, k * hw * 0.85), (r, k * hw * 0.6), (r, k * hw * 0.2)]
    };
    let mut prof: Vec<(f64, f64)> = side(-1.0).to_vec();
    prof.extend(side(1.0).iter().rev());
    let segs = 64;
    let mut cand: Vec<u32> = w.tire_nodes.iter().chain(w.hub_nodes.iter()).map(|&i| i as u32).collect();
    cand.sort_unstable();
    cand.dedup();
    let mut verts = vec![];
    let mut binds = vec![];
    let np = prof.len();
    for s in 0..segs {
        let a = s as f64 / segs as f64 * std::f64::consts::TAU;
        let radial = u * a.cos() + v * a.sin();
        for (k, &(rr, ax)) in prof.iter().enumerate() {
            let p = centre + radial * rr + axis * ax;
            // the profile's normal from its neighbours
            let (pa, pb) = (prof[k.saturating_sub(1)], prof[(k + 1).min(np - 1)]);
            let t = radial * (pb.0 - pa.0) + axis * (pb.1 - pa.1);
            let tangent_round = axis.cross(radial);
            let mut n = t.cross(tangent_round).normalize_or(radial);
            if n.dot(p - centre - axis * axis.dot(p - centre)) < 0.0 && rr > r - 0.02 {
                n = -n;
            }
            if (ax.abs() > hw * 0.7) && n.dot(axis * ax.signum()) < 0.0 {
                n = -n;
            }
            let Some(b) = bind(rest, &cand, p, n) else { continue };
            // tread darker and rougher than the sidewall
            let tread = rr > r - 0.01 && ax.abs() < hw * 0.7;
            let col = if tread { 0.022 } else { 0.035 };
            let rough = if tread { 0.92 } else { 0.75 };
            verts.push(Vertex {
                pos: p.as_vec3().to_array(),
                normal: pack_snorm(n.as_vec3()),
                color: pack_rgba([col, col, col * 1.05, 0.0]),
                uv: Vec2::new(s as f32 / segs as f32, k as f32 / np as f32).to_array(),
                flags: M_VEH | (230 << 8) | (((rough * 255.0) as u32) << 20),
            });
            binds.push(b);
        }
    }
    if verts.len() != segs * np {
        // a vertex could not be bound: no tyre rather than a torn one
        return (vec![], vec![], vec![]);
    }
    let mut idx = vec![];
    for s in 0..segs {
        let s2 = (s + 1) % segs;
        for k in 0..np - 1 {
            let (a, b, c, e) = ((s * np + k) as u32, (s2 * np + k) as u32, (s2 * np + k + 1) as u32, (s * np + k + 1) as u32);
            idx.extend_from_slice(&[a, b, c, a, c, e]);
        }
    }
    // face outwards: check one triangle against the radial direction at the tread
    let k = np / 2;
    let (a, b, c) = (Vec3::from(verts[k].pos), Vec3::from(verts[np + k].pos), Vec3::from(verts[np + k + 1].pos));
    let out = (a - centre.as_vec3()) - axis.as_vec3() * axis.as_vec3().dot(a - centre.as_vec3());
    if (b - a).cross(c - a).dot(out) < 0.0 {
        for t in idx.chunks_mut(3) {
            t.swap(1, 2);
        }
    }
    (verts, binds, idx)
}

/// Rewrite the chunks whose nodes moved (in the car frame) by more than `eps` metres since they were last
/// written. `local` are the node positions in the car frame. Returns (first vertex, vertices) per chunk written.
pub fn update(vis: &mut Visual, local: &[Vec3], eps: f32) -> Vec<(u32, Vec<Vertex>)> {
    let mut out = vec![];
    for ch in vis.chunks.iter_mut() {
        let turned = ch.rig.as_ref().is_some_and(|r| (r.angle - r.last_angle).abs() > 0.002);
        let moved = turned || ch.dirty || ch.nodes.iter().zip(ch.last.iter()).any(|(&n, l)| (local[n as usize] - *l).length_squared() > eps * eps);
        if !moved {
            continue;
        }
        if let Some(r) = ch.rig.as_mut() {
            r.last_angle = r.angle;
            if r.angle.abs() > 1e-4 {
                // turn in rest space, then carry by the nodes' frame
                let rot = glam::Mat3::from_axis_angle(r.axis.normalize_or(Vec3::Z), r.angle);
                let r = r.clone();
                for (k, &n) in ch.nodes.iter().enumerate() {
                    ch.last[k] = local[n as usize];
                }
                ch.dirty = false;
                let verts: Vec<Vertex> = ch
                    .binds
                    .par_iter()
                    .zip(ch.verts.par_iter())
                    .map(|(b, v0)| {
                        let p0 = local[b.n[0] as usize];
                        let (e1, e2, e3) = frame_f(p0, local[b.n[1] as usize], local[b.n[2] as usize]);
                        let q = rot * (Vec3::from(v0.pos) - r.pivot) + r.pivot;
                        let c = r.inv_rest * (q - r.p0_rest);
                        let nr = rot * (r.m_rest * Vec3::from(b.nc));
                        let nc = r.inv_rest * nr;
                        let p = p0 + e1 * c.x + e2 * c.y + e3 * c.z;
                        let nn = (e1 * nc.x + e2 * nc.y + e3 * nc.z).normalize_or_zero();
                        let mut v = *v0;
                        if p.is_finite() {
                            v.pos = p.to_array();
                            v.normal = pack_snorm(nn);
                        }
                        v
                    })
                    .collect();
                out.push((ch.first, verts));
                continue;
            }
        }
        for (k, &n) in ch.nodes.iter().enumerate() {
            ch.last[k] = local[n as usize];
        }
        ch.dirty = false;
        let verts: Vec<Vertex> = ch
            .binds
            .par_iter()
            .zip(ch.verts.par_iter())
            .map(|(b, v0)| {
                let p0 = local[b.n[0] as usize];
                let (e1, e2, e3) = frame_f(p0, local[b.n[1] as usize], local[b.n[2] as usize]);
                let p = p0 + e1 * b.c[0] + e2 * b.c[1] + e3 * b.c[2];
                let n = (e1 * b.nc[0] + e2 * b.nc[1] + e3 * b.nc[2]).normalize_or_zero();
                let mut v = *v0;
                if p.is_finite() {
                    v.pos = p.to_array();
                    v.normal = pack_snorm(n);
                }
                v
            })
            .collect();
        out.push((ch.first, verts));
    }
    out
}
