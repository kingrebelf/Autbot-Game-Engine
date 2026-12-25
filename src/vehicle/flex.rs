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
    /// how the parts of it that belong to a deform group look once that has fired
    pub damage: Vec<DamageLook>,
    /// the built-in cars' panels bend smoothly instead of hanging on `binds` (bend.rs)
    pub bend: Option<std::sync::Arc<super::bend::Bend>>,
}

/// Vertices that change when a deform group fires (`deformMaterialBase` -> `deformMaterialDamaged`): a side
/// window falls out, a windscreen crazes, a lamp goes dark.
pub struct DamageLook {
    pub group: String,
    pub range: std::ops::Range<usize>,
    /// colour and flags of the other state (swapped with the vertices' own); empty: they disappear
    other: Vec<(u32, u32)>,
    pub on: bool,
}

impl DamageLook {
    pub fn new(group: &str, range: std::ops::Range<usize>, other: Vec<(u32, u32)>) -> DamageLook {
        DamageLook { group: group.into(), range, other, on: false }
    }
    /// The same look for a copy of the chunk that is whole.
    pub fn copy(&self) -> DamageLook {
        DamageLook { group: self.group.clone(), range: self.range.clone(), other: self.other.clone(), on: false }
    }
}

/// Show or undo the damaged looks as `fired` says. Returns how many changed.
pub fn show_damage(vis: &mut Visual, fired: impl Fn(&str) -> bool) -> usize {
    let mut n = 0;
    for ch in vis.chunks.iter_mut() {
        for d in ch.damage.iter_mut() {
            if fired(&d.group) == d.on {
                continue;
            }
            d.on = !d.on;
            n += 1;
            ch.dirty = true;
            for (v, o) in ch.verts[d.range.clone()].iter_mut().zip(d.other.iter_mut()) {
                std::mem::swap(&mut v.color, &mut o.0);
                std::mem::swap(&mut v.flags, &mut o.1);
            }
        }
    }
    n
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

impl Rig {
    /// The `prop` of a rig that the car itself makes, with no row in `VehicleDef::props`.
    pub const OWN: usize = usize::MAX;

    /// A built-in car's steering wheel about its middle and axis (towards the driver): the rig, and the points `pos`
    /// with the normals `nor` all hung on one frame of three nodes.
    pub fn steering(rest: &[DVec3], on: &[u32], pos: &[DVec3], nor: &[DVec3], (middle, axis): (DVec3, DVec3)) -> Option<(Vec<Bind>, Rig)> {
        let n = bind(rest, on, middle, axis)?.n;
        let p0 = rest[n[0] as usize];
        let m = frame(p0, rest[n[1] as usize], rest[n[2] as usize]);
        if m.determinant().abs() < 1e-14 {
            return None;
        }
        let inv = m.inverse();
        let binds = pos.iter().zip(nor).map(|(p, v)| Bind { n, c: (inv * (*p - p0)).as_vec3().to_array(), nc: (inv * *v).as_vec3().to_array() }).collect();
        let rig = Rig {
            prop: Rig::OWN,
            func: "steering".into(),
            pivot: middle.as_vec3(),
            axis: axis.as_vec3(),
            m_rest: m.as_mat3(),
            inv_rest: inv.as_mat3(),
            p0_rest: p0.as_vec3(),
            angle: 0.0,
            last_angle: 0.0,
        };
        Some((binds, rig))
    }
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
    /// flexbodies whose vertices did not sit among their nodes as BeamNG reads them (see [`place_flexbody`])
    pub placement: Vec<Placement>,
}

impl Visual {
    /// Nothing to draw.
    pub fn none() -> Visual {
        Visual { mesh: Mesh { vertices: vec![], indices: vec![] }, chunks: vec![], missing_meshes: vec![], missing_textures: vec![], materials: 0, triangles: 0, placement: vec![] }
    }
}

/// A flexbody that did not fit its nodes as read: how far off it was, and what was done about it.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Placement {
    pub mesh: String,
    pub part: String,
    /// the Collada file the mesh was read from
    pub file: String,
    /// how the vertices were read in the end (see [`place_flexbody`])
    pub used: String,
    /// share of vertices outside the box of the flexbody's nodes (with a margin), as BeamNG reads them and as used
    pub outside_as_read: f32,
    pub outside_used: f32,
    /// how far (metres) the middle of the vertices was from the middle of the nodes, as read
    pub offset_as_read_m: f32,
    /// the flexbody's jbeam placement, and the Collada node transform's translation
    pub jbeam_pos: [f32; 3],
    pub jbeam_rot: [f32; 3],
    pub jbeam_scale: [f32; 3],
    pub node_translation: [f32; 3],
    pub up_axis_or_unit_fix: bool,
    /// vertices drawn, and how many of them were bound to the nearest nodes of the whole car because the
    /// flexbody's own groups' nodes were far from it (see [`far_from_groups`])
    pub vertices: usize,
    pub rebound: usize,
    /// the largest bind coefficient: how many times a movement of the nodes a vertex hangs on is magnified at the
    /// vertex (about 1 to 4 for a well bound mesh)
    pub max_coefficient: f32,
}

impl Placement {
    /// A note for a flexbody that fitted as read (kept only if binding finds something, see `needs_note`).
    fn fitting(m: &DaeMesh, f: &super::def::FlexDef) -> Placement {
        Placement {
            mesh: f.mesh.clone(),
            part: f.part.clone(),
            file: String::new(),
            used: "raw vertices (as BeamNG)".into(),
            outside_as_read: 0.0,
            outside_used: 0.0,
            offset_as_read_m: 0.0,
            jbeam_pos: f.pos.as_vec3().to_array(),
            jbeam_rot: f.rot.as_vec3().to_array(),
            jbeam_scale: f.scale.as_vec3().to_array(),
            node_translation: (m.fix.inverse() * m.world).w_axis.truncate().as_vec3().to_array(),
            up_axis_or_unit_fix: !m.fix.abs_diff_eq(DMat4::IDENTITY, 1e-9),
            vertices: 0,
            rebound: 0,
            max_coefficient: 0.0,
        }
    }
    fn needs_note(&self) -> bool {
        self.outside_as_read > 0.25 || self.used != "raw vertices (as BeamNG)" || self.rebound > 0 || self.max_coefficient > MAX_COEFFICIENT
    }
}

/// A bind coefficient above this means the vertex hangs far from the nodes it is bound to (noted in vehicle_info).
const MAX_COEFFICIENT: f32 = 20.0;

#[inline]
pub(crate) fn frame(p0: DVec3, p1: DVec3, p2: DVec3) -> DMat3 {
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
    near.select_nth_unstable_by(k - 1, |a, b| a.0.total_cmp(&b.0));
    near.truncate(k);
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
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

/// Whether a flexbody hangs far from the nodes of its own groups: most of its vertices (a sample) more than a
/// metre from every one of them, with a node of the car at least three times nearer. A vertex bound to far nodes
/// is placed right at rest but magnifies every movement of them (the frame's coefficients grow with the
/// distance), so such a panel flies off as soon as the car settles. BeamNG's own groups never do that, so it
/// means the groups did not come through as meant; the whole flexbody is then bound to the car's nearest nodes
/// (all of it, so it does not tear; an engine or dashboard with a few vertices far from its nodes keeps them).
pub(crate) fn far_from_groups(parts: &[dae::Part], rest: &[DVec3], cand: &[u32], all: &[u32]) -> bool {
    if cand.len() >= all.len() {
        return false;
    }
    let pts: Vec<DVec3> = parts.iter().flat_map(|p| p.pos.iter().map(|v| v.as_dvec3())).collect();
    if pts.is_empty() {
        return false;
    }
    let stride = (pts.len() / 500).max(1);
    let near = |set: &[u32], p: DVec3| set.iter().map(|&i| rest[i as usize].distance_squared(p)).fold(f64::MAX, f64::min).sqrt();
    let (mut n, mut far) = (0usize, 0usize);
    for p in pts.iter().step_by(stride) {
        n += 1;
        let dc = near(cand, *p);
        if dc > 1.0 && near(all, *p) * 3.0 < dc {
            far += 1;
        }
    }
    far * 2 > n
}

fn rot_matrix(rot_deg: DVec3) -> DMat4 {
    let r = rot_deg * (std::f64::consts::PI / 180.0);
    DMat4::from_rotation_z(r.z) * DMat4::from_rotation_y(r.y) * DMat4::from_rotation_x(r.x)
}

/// Share of `pts` outside the box (with a margin) of the nodes `cand`, and the distance between the middles.
fn fit(pts: &[DVec3], rest: &[DVec3], cand: &[u32]) -> (f32, f32) {
    let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
    for &i in cand {
        lo = lo.min(rest[i as usize]);
        hi = hi.max(rest[i as usize]);
    }
    if pts.is_empty() || lo.x > hi.x {
        return (0.0, 0.0);
    }
    // panels stand a little proud of their nodes: a margin of 0.3 m or a tenth of the box
    let m = DVec3::splat((0.1 * (hi - lo).length()).max(0.3));
    let (lo2, hi2) = (lo - m, hi + m);
    let out = pts.iter().filter(|p| p.cmplt(lo2).any() || p.cmpgt(hi2).any()).count();
    let (mut plo, mut phi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
    for p in pts {
        plo = plo.min(*p);
        phi = phi.max(*p);
    }
    (out as f32 / pts.len() as f32, ((plo + phi) * 0.5).distance((lo + hi) * 0.5) as f32)
}

/// A flexbody's mesh parts in vehicle space, and a note when they did not fit their nodes as read.
///
/// BeamNG reads a flexbody's vertices as they are in the mesh, without its Collada node's transform (a hood
/// whose node sits at its hinge is still modelled in place), with the document's unit and up axis, and the
/// jbeam's `pos`, `rot` and `scale` on top. Stock and modded content does not always agree with that reading
/// (vertices modelled about the node's origin, an up axis or unit the game ignores, a placement option that
/// carried over from another part), and a panel read the wrong way is drawn metres away from its nodes, bound
/// to them as it is. So the vertices are checked against the box of the nodes they bind to: when more than a
/// quarter lie outside it and another reading fits at least twice as well, that one is used and noted.
/// `AUTBOT_FLEX_PLACE=raw` turns the check off (BeamNG's reading only); `=node` prefers the node transform.
pub(crate) fn place_flexbody(m: &DaeMesh, f: &super::def::FlexDef, rest: &[DVec3], cand: &[u32]) -> (Vec<dae::Part>, Option<Placement>) {
    let placed = f.pos != DVec3::ZERO || f.rot != DVec3::ZERO || f.scale != DVec3::ONE;
    let place = if placed { DMat4::from_translation(f.pos) * rot_matrix(f.rot) * DMat4::from_scale(f.scale) } else { DMat4::IDENTITY };
    // the parts as loaded are `world * raw`, world = fix * node
    let winv = m.world.inverse();
    let has_fix = !m.fix.abs_diff_eq(DMat4::IDENTITY, 1e-9);
    let has_node = !(m.fix.inverse() * m.world).abs_diff_eq(DMat4::IDENTITY, 1e-9);
    let mut readings: Vec<(&str, DMat4)> = vec![("raw vertices (as BeamNG)", place * m.fix * winv)];
    if placed {
        readings.push(("raw vertices, jbeam pos/rot/scale left out", m.fix * winv));
    }
    if has_node {
        readings.push(("with the Collada node transform", place));
        if placed {
            readings.push(("with the Collada node transform, jbeam pos/rot/scale left out", DMat4::IDENTITY));
        }
    }
    if has_fix {
        readings.push(("raw vertices, no unit or up-axis fix", place * winv));
        if has_node {
            readings.push(("with the node transform, no unit or up-axis fix", place * m.fix.inverse()));
        }
    }
    let mode = std::env::var("AUTBOT_FLEX_PLACE").unwrap_or_default();
    if mode == "node" && has_node {
        readings.swap(0, if placed { 2 } else { 1 });
    }
    // a sample of the vertices is enough to judge
    let all_pts: Vec<DVec3> = m.parts.iter().flat_map(|p| p.pos.iter().map(|v| v.as_dvec3())).collect();
    let stride = (all_pts.len() / 4000).max(1);
    let sample: Vec<DVec3> = all_pts.iter().step_by(stride).copied().collect();
    let score = |t: &DMat4| fit(&sample.iter().map(|p| t.transform_point3(*p)).collect::<Vec<_>>(), rest, cand);
    let first = score(&readings[0].1);
    let mut pick = 0;
    let mut best = first;
    if mode != "raw" && first.0 > 0.25 {
        for (k, (_, t)) in readings.iter().enumerate().skip(1) {
            let s = score(t);
            if s.0 < best.0 {
                best = s;
                pick = k;
            }
        }
        if best.0 > first.0 * 0.5 {
            pick = 0;
            best = first;
        }
    }
    let t = readings[pick].1;
    let nt = DMat3::from_mat4(t).inverse().transpose();
    let mut parts = m.parts.clone();
    for p in parts.iter_mut() {
        for v in p.pos.iter_mut() {
            *v = t.transform_point3(v.as_dvec3()).as_vec3();
        }
        for n in p.nrm.iter_mut() {
            *n = (nt * n.as_dvec3()).normalize_or_zero().as_vec3();
        }
    }
    let note = (first.0 > 0.25 || pick != 0).then(|| Placement {
        mesh: f.mesh.clone(),
        part: f.part.clone(),
        file: String::new(),
        used: readings[pick].0.to_string(),
        outside_as_read: first.0,
        outside_used: best.0,
        offset_as_read_m: first.1,
        jbeam_pos: f.pos.as_vec3().to_array(),
        jbeam_rot: f.rot.as_vec3().to_array(),
        jbeam_scale: f.scale.as_vec3().to_array(),
        node_translation: (m.fix.inverse() * m.world).w_axis.truncate().as_vec3().to_array(),
        up_axis_or_unit_fix: has_fix,
        vertices: 0,
        rebound: 0,
        max_coefficient: 0.0,
    });
    (parts, note)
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
    let mut source: HashMap<String, String> = HashMap::new();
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
                source.entry(m.name.clone()).or_insert_with(|| f.clone());
                meshes.entry(m.name.clone()).or_insert(m);
            }
        }
    }
    // meshes the model takes from the game's shared content (wheels, tyres, brakes, plates): BeamNG finds
    // them by node name in any Collada file under vehicles/common, whatever the file is called
    let still: HashSet<String> = wanted.iter().filter(|w| !meshes.contains_key(*w)).cloned().collect();
    if !still.is_empty() {
        let mut common: Vec<String> = vfs.list("vehicles/common").into_iter().filter(|f| f.ends_with(".dae")).collect();
        common.sort();
        for f in common {
            let still: HashSet<String> = wanted.iter().filter(|w| !meshes.contains_key(*w)).cloned().collect();
            if still.is_empty() {
                break;
            }
            let names = vfs.dae_node_names(&f);
            let here: HashSet<String> = still.iter().filter(|w| names.contains(*w)).cloned().collect();
            if here.is_empty() {
                continue;
            }
            let Ok(text) = vfs.read_text(&f) else { continue };
            if let Ok(list) = dae::load(&text, Some(&here)) {
                for m in list {
                    source.entry(m.name.clone()).or_insert_with(|| f.clone());
                    meshes.entry(m.name.clone()).or_insert(m);
                }
            }
        }
    }
    let mut mats = MatLib::load(vfs, &d.material_files);
    let mut vm_cache: HashMap<String, super::materials::VMat> = HashMap::new();
    let mut vis = Visual { mesh: Mesh::default(), chunks: vec![], missing_meshes: vec![], missing_textures: vec![], materials: mats.len(), triangles: 0, placement: vec![] };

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
    // (the last: deform group, the material it changes, and what to)
    type Look = Option<(String, String, String)>;
    let mut jobs: Vec<(String, Vec<dae::Part>, Anchor, Option<(usize, Vec3)>, Option<Placement>, Look)> = vec![];
    for f in &d.flexbodies {
        let Some(m) = meshes.get(&f.mesh) else {
            if wanted.contains(&f.mesh) {
                vis.missing_meshes.push(f.mesh.clone());
            }
            continue;
        };
        let mut cand: Vec<u32> = f.groups.iter().flat_map(|g| by_group.get(g.as_str()).cloned().unwrap_or_default()).collect();
        cand.sort_unstable();
        cand.dedup();
        if cand.len() < 3 {
            cand = all.clone();
        }
        let (parts, note) = place_flexbody(m, f, &rest, &cand);
        let mut note = note.or_else(|| Some(Placement::fitting(m, f)));
        if let Some(n) = note.as_mut() {
            n.file = source.get(&f.mesh).cloned().unwrap_or_default();
        }
        if far_from_groups(&parts, &rest, &cand, &all) {
            // its groups' nodes are not where the mesh is: bound to the car's nearest nodes instead
            cand = all.clone();
            if let Some(n) = note.as_mut() {
                n.rebound = parts.iter().map(|p| p.pos.len()).sum();
            }
        }
        jobs.push((f.mesh.clone(), parts, Anchor::Groups(cand), None, note, (!f.deform_group.is_empty() && !f.deform_damaged.is_empty()).then(|| (f.deform_group.clone(), f.deform_base.clone(), f.deform_damaged.clone()))));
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
        jobs.push((p.mesh.clone(), parts, Anchor::Frame([p.id_ref as u32, p.id_x as u32, p.id_y as u32]), Some((pi, origin)), None, None));
    }

    for (name, parts, anchor, prop, mut note, look) in jobs {
        let mut damage: Vec<DamageLook> = vec![];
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
                Anchor::Groups(cand) => {
                    let out: Vec<Option<Bind>> = part.pos.par_iter().zip(part.nrm.par_iter()).map(|(p, n)| bind(&rest, cand, p.as_dvec3(), n.as_dvec3())).collect();
                    if let Some(nt) = note.as_mut() {
                        nt.vertices += out.len();
                        nt.max_coefficient = out.iter().flatten().flat_map(|b| b.c).fold(nt.max_coefficient, |m, c| m.max(c.abs()));
                    }
                    out
                }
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
            if let Some((group, base_mat, damaged)) = look.as_ref().filter(|l| l.1.is_empty() || l.1.eq_ignore_ascii_case(&part.material)) {
                let range = base as usize..verts.len();
                let glass = vm.kind == Kind::Glass;
                let low = damaged.to_lowercase();
                let lamp = lamp_fn.is_some();
                let laminated = group.contains("windshield") || low.contains("windshield");
                let other: Option<Vec<(u32, u32)>> = if low == "invis" || (glass && low.contains("dmg") && !laminated && !lamp) {
                    // tempered glass falls out in crumbs
                    Some(vec![])
                } else if laminated && glass {
                    // a windscreen crazes white and stays in its frame
                    Some(verts[range.clone()].iter().map(|v| (pack_rgba([0.42, 0.44, 0.45, 0.0]), v.flags)).collect())
                } else if lamp && low.contains("dmg") {
                    // a broken lamp: the dark inside of its housing
                    Some(verts[range.clone()].iter().map(|_| (pack_rgba([0.05, 0.05, 0.055, 0.0]), M_VEH | (180 << 8) | (170 << 20))).collect())
                } else {
                    let _ = base_mat;
                    None
                };
                if let Some(other) = other.filter(|_| !range.is_empty()) {
                    damage.push(DamageLook { group: group.clone(), range, other, on: false });
                }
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
        if let Some(n) = note.filter(|n| n.needs_note()) {
            log::warn!(
                "{} flexbody '{}' ({}): {:.0}% of its vertices outside its nodes (centre {:.2} m off) as read; drawn as '{}' ({:.0}% outside); {} of {} vertices bound to the nearest nodes of the car (none of its own groups' nodes near), largest bind coefficient {:.1}",
                d.model, n.mesh, n.part, n.outside_as_read * 100.0, n.offset_as_read_m, n.used, n.outside_used * 100.0, n.rebound, n.vertices, n.max_coefficient
            );
            vis.placement.push(n);
        }
        let had = vis.chunks.len();
        push_chunk(&mut vis, name, verts, binds, idx);
        if vis.chunks.len() > had {
            vis.chunks[had].damage = damage;
        }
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
    vis.chunks.push(Chunk { name, first, binds, verts, nodes, last, dirty: true, rig: None, damage: vec![], bend: None });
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
    update_of(vis, local, eps, |_| true)
}

/// The same for the chunks whose names `of` accepts.
/// (Shares a large chunk out among the threads of the pool it is called on.)
pub fn update_of(vis: &mut Visual, local: &[Vec3], eps: f32, of: impl Fn(&str) -> bool) -> Vec<(u32, Vec<Vertex>)> {
    let mut out = vec![];
    for ch in vis.chunks.iter_mut().filter(|c| of(&c.name)) {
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
                    .iter()
                    .zip(&ch.verts)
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
                out.push((ch.first, gone(&ch.damage, verts)));
                continue;
            }
        }
        for (k, &n) in ch.nodes.iter().enumerate() {
            ch.last[k] = local[n as usize];
        }
        ch.dirty = false;
        if let Some(b) = &ch.bend {
            out.push((ch.first, gone(&ch.damage, b.vertices(local, &ch.verts))));
            continue;
        }
        let verts: Vec<Vertex> = ch
            .binds
            .par_iter()
            .with_min_len(1024)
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
        out.push((ch.first, gone(&ch.damage, verts)));
    }
    out
}

/// Fold away the vertices that a deform group took off.
fn gone(damage: &[DamageLook], mut verts: Vec<Vertex>) -> Vec<Vertex> {
    for d in damage.iter().filter(|d| d.on && d.other.is_empty()) {
        if let Some(p) = verts.get(d.range.start).map(|v| v.pos) {
            verts[d.range.clone()].iter_mut().for_each(|v| v.pos = p);
        }
    }
    verts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vehicle::def::FlexDef;

    /// A box of nodes 1.4 m wide round (0, -1.5, 0.8) (a hood), and a mesh of a slab filling it.
    fn hood() -> (Vec<DVec3>, Vec<u32>, Vec<Vec3>) {
        let c = DVec3::new(0.0, -1.5, 0.8);
        let mut rest = vec![];
        for x in [-0.7, 0.7] {
            for y in [-0.5, 0.5] {
                for z in [-0.05, 0.05] {
                    rest.push(c + DVec3::new(x, y, z));
                }
            }
        }
        let cand = (0..rest.len() as u32).collect();
        let mut pts = vec![];
        for i in 0..=10 {
            for j in 0..=10 {
                pts.push(Vec3::new(-0.7 + 0.14 * i as f32, -1.5 - 0.5 + 0.1 * j as f32, 0.82));
            }
        }
        (rest, cand, pts)
    }

    fn mesh(raw: &[Vec3], fix: DMat4, node: DMat4) -> DaeMesh {
        let world = fix * node;
        let pos: Vec<Vec3> = raw.iter().map(|p| world.transform_point3(p.as_dvec3()).as_vec3()).collect();
        let n = pos.len();
        DaeMesh { name: "hood".into(), world, fix, parts: vec![dae::Part { material: "m".into(), pos, nrm: vec![Vec3::Z; n], uv: vec![Vec2::ZERO; n], idx: vec![0, 1, 2] }] }
    }

    fn flex() -> FlexDef {
        FlexDef { mesh: "hood".into(), groups: vec![], pos: DVec3::ZERO, rot: DVec3::ZERO, scale: DVec3::ONE, non_flex: vec![], deform_group: String::new(), deform_base: String::new(), deform_damaged: String::new(), part: "p".into() }
    }

    fn centre(parts: &[dae::Part]) -> Vec3 {
        let p = &parts[0].pos;
        p.iter().copied().sum::<Vec3>() / p.len() as f32
    }

    #[test]
    fn flexbody_modelled_in_place_ignores_its_node() {
        // vertices in place, the node at the hinge (BeamNG's reading: the node transform is ignored)
        let (rest, cand, pts) = hood();
        let m = mesh(&pts, DMat4::IDENTITY, DMat4::from_translation(DVec3::new(0.0, -1.0, 0.9)));
        let (parts, note) = place_flexbody(&m, &flex(), &rest, &cand);
        assert!(note.is_none());
        assert!(centre(&parts).distance(Vec3::new(0.0, -1.5, 0.82)) < 0.01);
    }

    #[test]
    fn flexbody_modelled_about_its_node_is_put_back() {
        // vertices about the node's origin: as BeamNG reads them they would sit 1.7 m off, so the node
        // transform is used and noted
        let (rest, cand, pts) = hood();
        let at = DVec3::new(0.0, -1.5, 0.8);
        let local: Vec<Vec3> = pts.iter().map(|p| *p - at.as_vec3()).collect();
        let m = mesh(&local, DMat4::IDENTITY, DMat4::from_translation(at));
        let (parts, note) = place_flexbody(&m, &flex(), &rest, &cand);
        let note = note.expect("a note");
        assert!(note.outside_as_read > 0.9 && note.outside_used < 0.05, "{note:?}");
        assert!(note.used.contains("node transform"), "{note:?}");
        assert!(centre(&parts).distance(Vec3::new(0.0, -1.5, 0.82)) < 0.01);
    }

    #[test]
    fn y_up_document_with_a_node_is_read_raw() {
        // a Y-up document: raw vertices are corrected to Z up once (it used to be twice with a node offset)
        let (rest, cand, pts) = hood();
        let fix = DMat4::from_cols_array(&[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        // the vertices as written in the file (Y up)
        let yup: Vec<Vec3> = pts.iter().map(|p| fix.inverse().transform_point3(p.as_dvec3()).as_vec3()).collect();
        let m = mesh(&yup, fix, DMat4::from_translation(DVec3::new(0.3, 0.2, -0.4)));
        let (parts, note) = place_flexbody(&m, &flex(), &rest, &cand);
        assert!(note.is_none(), "{note:?}");
        assert!(centre(&parts).distance(Vec3::new(0.0, -1.5, 0.82)) < 0.01, "{:?}", centre(&parts));
    }

    #[test]
    fn leaked_jbeam_offset_is_left_out() {
        // a pos that does not belong to this flexbody (carried over from another part's options)
        let (rest, cand, pts) = hood();
        let m = mesh(&pts, DMat4::IDENTITY, DMat4::IDENTITY);
        let mut f = flex();
        f.pos = DVec3::new(0.0, 0.0, 6.0);
        let (parts, note) = place_flexbody(&m, &f, &rest, &cand);
        assert!(note.is_some_and(|n| n.used.contains("left out")));
        assert!(centre(&parts).distance(Vec3::new(0.0, -1.5, 0.82)) < 0.01);
    }

    #[test]
    fn panel_far_from_its_groups_is_bound_to_the_nearest_nodes() {
        // the hood's own nodes, plus four far away (2.5 m up) that a wrong group named
        let (mut rest, _, pts) = hood();
        let own: Vec<u32> = (0..rest.len() as u32).collect();
        for k in 0..4 {
            rest.push(DVec3::new(k as f64 * 0.3, -1.5, 3.3));
        }
        let all: Vec<u32> = (0..rest.len() as u32).collect();
        let far: Vec<u32> = (8..12).collect();
        let n = pts.len();
        let parts = vec![dae::Part { material: "m".into(), pos: pts, nrm: vec![Vec3::Z; n], uv: vec![Vec2::ZERO; n], idx: vec![] }];
        assert!(far_from_groups(&parts, &rest, &far, &all));
        assert!(!far_from_groups(&parts, &rest, &own, &all));
    }
}
