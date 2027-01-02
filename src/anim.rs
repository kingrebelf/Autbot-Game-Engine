//! Skeletal and node animation for glTF models.
//!
//! A model is loaded once: its vertices in bind space, the bones that move them (a skin's joints, or
//! for parts without a skin the node they hang from) and its clips. Each animated entity gets its own
//! copy of the vertices in the entity vertex buffer. Every frame it needs a new pose, the CPU works out the
//! pose and its bone palette (world * inverse bind per bone) and a compute shader skins the vertices on the GPU
//! (src/skin.rs); [`Model::skin`] is the same on the CPU, used as the fallback and as the reference in tests.
//! Changing clip blends from the old pose over a quarter of a second.
//!
//! The seam for pose generation: [`Anims::pose`] gives an entity's local pose (`&[Trs]`, one per node) and
//! [`upload_pose`] skins whatever pose it is handed. [`due`] says whether an entity needs a pose this frame
//! (animation level of detail), so pose work can be skipped for entities far away or out of view.

use crate::treegen::{pack_snorm, Mesh, Vertex, MAT_SOLID};
use glam::{Mat3, Mat4, Quat, Vec3};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// Seconds a change of clip takes to blend.
pub const BLEND: f32 = 0.25;
/// Most vertices one animated model may have. How many all animated entities may have together is the setting
/// `animated_vertex_budget`.
pub const MAX_MODEL_VERTICES: usize = 1_000_000;
/// Within this distance (metres) an animated entity gets a new pose every frame, seen or not (its shadow, a camera
/// that turns).
pub const NEAR_ALWAYS: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trs {
    pub t: Vec3,
    pub r: Quat,
    pub s: Vec3,
}

impl Trs {
    pub fn mat(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.s, self.r, self.t)
    }
    pub fn lerp(&self, o: &Trs, w: f32) -> Trs {
        Trs { t: self.t.lerp(o.t, w), r: self.r.slerp(o.r, w), s: self.s.lerp(o.s, w) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Path {
    T,
    R,
    S,
    /// morph target weights of the node's mesh
    W,
}

#[derive(Clone, Debug)]
struct Channel {
    node: usize,
    path: Path,
    step: bool,
    times: Vec<f32>,
    /// xyz for T and S, xyzw for R
    values: Vec<[f32; 4]>,
    /// W: `wn` weights per key, for the model's morph targets from `wbase` on
    weights: Vec<f32>,
    wbase: usize,
    wn: usize,
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub name: String,
    pub duration: f32,
    /// ground speed (m/s) at which its feet do not slide, played at speed 1; 0 when it stays on the spot or is not known
    pub speed: f32,
    channels: Vec<Channel>,
    /// a clip of the human library, fitted to this body when it first plays (charstudio/human/clips.rs)
    pub lazy: Option<Arc<crate::charstudio::human::clips::Lazy>>,
}

#[derive(Clone, Debug)]
struct Influence {
    bones: [u16; 4],
    weights: [f32; 4],
}

/// How one morph target (blend shape) moves one vertex, in bind space.
#[derive(Clone, Copy, Debug)]
struct Morph {
    vertex: u32,
    target: u32,
    dp: [f32; 3],
    dn: [f32; 3],
}

#[derive(Clone)]
pub struct Model {
    /// vertices in bind space (positions and normals before any bone moves them)
    pub rest: Mesh,
    influences: Vec<Influence>,
    /// (node, inverse bind matrix)
    bones: Vec<(usize, Mat4)>,
    parents: Vec<Option<usize>>,
    /// nodes in an order where every parent comes before its children
    order: Vec<usize>,
    rest_pose: Vec<Trs>,
    pub clips: Vec<Clip>,
    /// farthest a rest-pose vertex is from the origin (culling of animated entities)
    pub reach: f32,
    /// morph targets (blend shapes) of all the model's meshes, one weight each
    pub morph_names: Vec<String>,
    morph_default: Vec<f32>,
    /// sorted by vertex; `morph_ofs[v]..morph_ofs[v + 1]` are vertex v's (empty without morph targets)
    morphs: Vec<Morph>,
    morph_ofs: Vec<u32>,
    /// glTF node names ("" for unnamed nodes), one per node (animgraph bone masks, IK and retargeting)
    pub names: Vec<String>,
    /// twist helper bones (node extras `{"twist": {"driver", "axis", "fraction"}}`): each turns about its axis by a
    /// share of its driver's turn about the same axis, spreading a forearm's or upper arm's roll over its length
    twists: Vec<Twist>,
    /// where each loaded primitive's vertices are in `rest` (cloth.rs finds the garments and hair to simulate)
    pub prims: Vec<PrimRange>,
}

/// One glTF primitive's vertices in a model: `rest.vertices[start..start + count]`.
#[derive(Clone, Debug)]
pub struct PrimRange {
    pub mesh: usize,
    pub prim: usize,
    pub start: u32,
    pub count: u32,
    pub material: String,
}

/// A twist helper bone: `node` turns about `axis` (its own frame) by `fraction` of `driver`'s twist about that axis.
#[derive(Clone, Debug)]
struct Twist {
    node: usize,
    driver: usize,
    axis: Vec3,
    fraction: f32,
}

/// The part of rotation `q` about unit axis `a` (swing-twist decomposition).
fn twist_about(q: Quat, a: Vec3) -> Quat {
    let v = Vec3::new(q.x, q.y, q.z);
    let p = a * v.dot(a);
    let t = Quat::from_xyzw(p.x, p.y, p.z, q.w);
    if t.length_squared() < 1e-12 { Quat::IDENTITY } else { t.normalize() }
}

impl Channel {
    /// Morph weights at time t into `out` (the model's weights).
    fn sample_weights(&self, t: f32, out: &mut [f32]) {
        let (n, wn) = (self.times.len(), self.wn);
        if n == 0 || wn == 0 || self.weights.len() < n * wn || self.wbase + wn > out.len() {
            return;
        }
        let key = |i: usize| &self.weights[i * wn..(i + 1) * wn];
        let (a, b, w) = if t <= self.times[0] {
            (key(0), key(0), 0.0)
        } else if t >= self.times[n - 1] {
            (key(n - 1), key(n - 1), 0.0)
        } else {
            let i = self.times.partition_point(|x| *x <= t).clamp(1, n - 1);
            let (t0, t1) = (self.times[i - 1], self.times[i]);
            let w = if self.step || t1 <= t0 { 0.0 } else { (t - t0) / (t1 - t0) };
            (key(i - 1), key(i), w)
        };
        for k in 0..wn {
            out[self.wbase + k] = a[k] + (b[k] - a[k]) * w;
        }
    }

    fn sample(&self, t: f32) -> [f32; 4] {
        let n = self.times.len();
        if n == 0 || self.values.len() < n {
            return [0.0, 0.0, 0.0, 1.0];
        }
        if t <= self.times[0] {
            return self.values[0];
        }
        if t >= self.times[n - 1] {
            return self.values[n - 1];
        }
        let i = self.times.partition_point(|x| *x <= t).clamp(1, n - 1);
        let (t0, t1) = (self.times[i - 1], self.times[i]);
        let (a, b) = (self.values[i - 1], self.values[i]);
        if self.step || t1 <= t0 {
            return a;
        }
        let w = (t - t0) / (t1 - t0);
        if self.path == Path::R {
            let q = Quat::from_array(a).slerp(Quat::from_array(b), w);
            return q.to_array();
        }
        [a[0] + (b[0] - a[0]) * w, a[1] + (b[1] - a[1]) * w, a[2] + (b[2] - a[2]) * w, 0.0]
    }
}

impl Clip {
    /// A clip from baked tracks sampled at `times`: rotations and translations per node (retarget.rs).
    pub fn baked(name: String, times: Vec<f32>, rotations: Vec<(usize, Vec<Quat>)>, translations: Vec<(usize, Vec<Vec3>)>) -> Clip {
        let duration = times.last().copied().unwrap_or(0.0);
        let mut channels = vec![];
        for (node, v) in rotations {
            channels.push(Channel { node, path: Path::R, step: false, times: times.clone(), values: v.iter().map(|q| q.to_array()).collect(), weights: vec![], wbase: 0, wn: 0 });
        }
        for (node, v) in translations {
            channels.push(Channel { node, path: Path::T, step: false, times: times.clone(), values: v.iter().map(|p| [p.x, p.y, p.z, 0.0]).collect(), weights: vec![], wbase: 0, wn: 0 });
        }
        Clip { name, duration, speed: 0.0, channels, lazy: None }
    }

    /// A clip that is worked out when it first plays.
    pub fn lazy(name: &str, duration: f32, speed: f32, lazy: Arc<crate::charstudio::human::clips::Lazy>) -> Clip {
        Clip { name: name.into(), duration, speed, channels: vec![], lazy: Some(lazy) }
    }

    #[cfg(test)]
    /// The human library's clip behind this one, if that is what it is.
    pub fn fitted(&self) -> Option<&Arc<crate::charstudio::human::clips::Lazy>> {
        self.lazy.as_ref()
    }

    /// Fraction 0..1 of the clip at `t` seconds.
    fn fraction(&self, t: f32) -> f32 {
        t / self.duration.max(1e-6)
    }
}

impl Model {
    /// Node names, parents and rest pose (for IK and retargeting).
    pub fn skeleton(&self) -> crate::skeleton::Skeleton {
        let mut names = self.names.clone();
        names.resize(self.parents.len(), String::new());
        crate::skeleton::Skeleton::new(names, self.parents.clone(), self.rest_pose.clone())
    }

    /// The same model with other clips (a retargeted set, see retarget.rs).
    pub fn with_clips(&self, clips: Vec<Clip>) -> Model {
        Model { clips, ..self.clone() }
    }

    pub fn clip(&self, name: &str) -> Option<usize> {
        self.clips.iter().position(|c| c.name == name)
    }

    pub fn clips_json(&self) -> Value {
        Value::Array(self.clips.iter().map(|c| if c.speed > 0.0 { json!({"name": c.name, "seconds": c.duration, "speed": c.speed}) } else { json!({"name": c.name, "seconds": c.duration}) }).collect())
    }

    /// Local transforms of every node at time `t` of a clip (None: the rest pose).
    pub fn pose(&self, clip: Option<usize>, t: f32) -> Vec<Trs> {
        let mut p = self.rest_pose.clone();
        if let Some(c) = clip.and_then(|c| self.clips.get(c)) {
            if let Some(l) = &c.lazy {
                l.get().sample(c.fraction(t), &mut p);
            }
            for ch in c.channels.iter().filter(|ch| ch.path != Path::W) {
                let v = ch.sample(t);
                let n = &mut p[ch.node];
                match ch.path {
                    Path::T => n.t = Vec3::new(v[0], v[1], v[2]),
                    Path::R => n.r = unit_quat(v),
                    Path::S => n.s = Vec3::new(v[0], v[1], v[2]),
                    Path::W => {}
                }
            }
        }
        p
    }

    /// Morph target weights at time `t` of a clip (None: the meshes' default weights).
    pub fn morph_weights(&self, clip: Option<usize>, t: f32) -> Vec<f32> {
        let mut w = self.morph_default.clone();
        if let Some(c) = clip.and_then(|c| self.clips.get(c)) {
            for ch in c.channels.iter().filter(|ch| ch.path == Path::W) {
                ch.sample_weights(t, &mut w);
            }
        }
        w
    }

    /// Indices of the morph targets a name or index picks ("smile", or "3"); several meshes may share a name.
    pub fn morph_targets(&self, key: &str) -> Vec<usize> {
        let by_name: Vec<usize> = self.morph_names.iter().enumerate().filter(|(_, n)| *n == key).map(|(i, _)| i).collect();
        if !by_name.is_empty() {
            return by_name;
        }
        // other spellings of the same shape (visemes such as mbp or oo, expressions such as brow_raise)
        if let Some(a) = crate::charstudio::human::face::alias(&key.to_ascii_lowercase()).filter(|a| *a != key) {
            let by_alias: Vec<usize> = self.morph_names.iter().enumerate().filter(|(_, n)| *n == a).map(|(i, _)| i).collect();
            if !by_alias.is_empty() {
                return by_alias;
            }
        }
        key.parse::<usize>().ok().filter(|i| *i < self.morph_names.len()).into_iter().collect()
    }

    pub fn blend(a: &[Trs], b: &[Trs], w: f32) -> Vec<Trs> {
        a.iter().zip(b).map(|(x, y)| x.lerp(y, w)).collect()
    }

    /// Bones in the palette ([`Model::palette`]).
    pub fn bone_count(&self) -> usize {
        self.bones.len()
    }

    /// The bone palette of a pose: for every bone, its node's world matrix times its inverse bind matrix.
    pub fn palette(&self, pose: &[Trs], out: &mut Vec<Mat4>) {
        let mut world = vec![Mat4::IDENTITY; self.parents.len()];
        let twisted = self.twisted(pose);
        let pose = twisted.as_deref().unwrap_or(pose);
        for &n in &self.order {
            let local = pose.get(n).unwrap_or(&self.rest_pose[n]).mat();
            world[n] = match self.parents[n] {
                Some(p) => world[p] * local,
                None => local,
            };
        }
        out.clear();
        out.extend(self.bones.iter().map(|(n, ib)| world[*n] * *ib));
    }

    /// The pose with the twist helper bones turned by their drivers (None when the model has none).
    pub fn twisted(&self, pose: &[Trs]) -> Option<Vec<Trs>> {
        if self.twists.is_empty() {
            return None;
        }
        let mut out: Vec<Trs> = (0..self.rest_pose.len()).map(|n| *pose.get(n).unwrap_or(&self.rest_pose[n])).collect();
        for t in &self.twists {
            let d = self.rest_pose[t.driver].r.inverse() * out[t.driver].r;
            let tw = twist_about(d, t.axis);
            let share = Quat::IDENTITY.slerp(tw, t.fraction.abs());
            let share = if t.fraction < 0.0 { share.inverse() } else { share };
            out[t.node].r = (self.rest_pose[t.node].r * share).normalize();
        }
        Some(out)
    }

    /// The vertices moved by a pose (on the CPU), with the morph targets at their default weights.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn skin(&self, pose: &[Trs], out: &mut Vec<Vertex>) {
        let mut mats = vec![];
        self.palette(pose, &mut mats);
        self.skin_palette(&mats, &self.morph_default, out);
    }

    /// The vertices moved by morph target weights (`morph`, one per target; empty: none) and then a bone
    /// palette, on the CPU: the reference for shaders/skin.wgsl.
    pub fn skin_palette(&self, mats: &[Mat4], morph: &[f32], out: &mut Vec<Vertex>) {
        out.clear();
        out.extend_from_slice(&self.rest.vertices);
        let morphed = !morph.is_empty() && !self.morphs.is_empty();
        for (vi, (v, inf)) in out.iter_mut().zip(&self.influences).enumerate() {
            let (mut p0, mut n0) = (Vec3::from(v.pos), unpack_snorm(v.normal));
            if morphed {
                for d in &self.morphs[self.morph_ofs[vi] as usize..self.morph_ofs[vi + 1] as usize] {
                    let w = morph.get(d.target as usize).copied().unwrap_or(0.0);
                    p0 += Vec3::from(d.dp) * w;
                    n0 += Vec3::from(d.dn) * w;
                }
            }
            let mut m = Mat4::ZERO;
            for k in 0..4 {
                if inf.weights[k] > 0.0 {
                    m += mats[inf.bones[k] as usize] * inf.weights[k];
                }
            }
            let p = m.transform_point3(p0);
            let n = skin_normal(&m, n0);
            v.pos = p.to_array();
            v.normal = pack_snorm(n) | (v.normal & 0xff00_0000);
        }
    }

    /// A vertex's four bone influences (indices into the palette) and their weights.
    pub fn influence(&self, v: usize) -> ([u16; 4], [f32; 4]) {
        self.influences.get(v).map_or(([0; 4], [1.0, 0.0, 0.0, 0.0]), |i| (i.bones, i.weights))
    }

    /// The palette bones: (node, inverse bind matrix).
    pub fn bone_nodes(&self) -> &[(usize, Mat4)] {
        &self.bones
    }

    /// The bind-space vertices, influences and morph targets as the skinning shader reads them.
    pub fn gpu_source(&self) -> crate::skin::Source {
        crate::skin::Source {
            verts: self.rest.vertices.iter().zip(&self.influences).map(|(v, inf)| crate::skin::SrcVert::new(v.pos, v.normal, inf.bones, inf.weights)).collect(),
            morph_ofs: if self.morphs.is_empty() { vec![] } else { self.morph_ofs.clone() },
            morphs: self.morphs.iter().map(|d| crate::skin::MorphGpu { target: d.target, dp: d.dp, dn: d.dn, pad: 0 }).collect(),
            targets: self.morph_names.len() as u32,
        }
    }
}

/// Pose access for the animation graph (src/animgraph): sampling one clip into a pose, one node of a
/// clip, the hierarchy and node names.
impl Model {
    pub fn rest_pose(&self) -> &[Trs] {
        &self.rest_pose
    }
    pub fn parent(&self, node: usize) -> Option<usize> {
        self.parents.get(node).copied().flatten()
    }
    /// Overwrite `out` (a pose of every node) with the channels of a clip at time `t`; nodes the clip
    /// does not move keep what `out` held.
    pub fn sample_into(&self, clip: usize, t: f32, out: &mut [Trs]) {
        if let Some(c) = self.clips.get(clip) {
            if let Some(l) = &c.lazy {
                l.get().sample(c.fraction(t), out);
            }
            for ch in &c.channels {
                let v = ch.sample(t);
                let Some(n) = out.get_mut(ch.node) else { continue };
                match ch.path {
                    Path::T => n.t = Vec3::new(v[0], v[1], v[2]),
                    Path::R => n.r = unit_quat(v),
                    Path::S => n.s = Vec3::new(v[0], v[1], v[2]),
                    // (morph weights are not part of a pose: Anims::morph)
                    Path::W => {}
                }
            }
        }
    }
    /// The local transform of one node at time `t` of a clip (the rest pose where the clip does not move it).
    pub fn sample_node(&self, clip: usize, node: usize, t: f32) -> Trs {
        let mut n = self.rest_pose.get(node).copied().unwrap_or(Trs { t: Vec3::ZERO, r: Quat::IDENTITY, s: Vec3::ONE });
        if let Some(c) = self.clips.get(clip) {
            if c.lazy.is_some() {
                return self.pose(Some(clip), t).get(node).copied().unwrap_or(n);
            }
            for ch in c.channels.iter().filter(|ch| ch.node == node) {
                let v = ch.sample(t);
                match ch.path {
                    Path::T => n.t = Vec3::new(v[0], v[1], v[2]),
                    Path::R => n.r = unit_quat(v),
                    Path::S => n.s = Vec3::new(v[0], v[1], v[2]),
                    // (morph weights are not part of a pose: Anims::morph)
                    Path::W => {}
                }
            }
        }
        n
    }
    /// Whether any clip moves (translates) this node.
    pub fn translated(&self, node: usize) -> bool {
        self.clips.iter().any(|c| c.lazy.as_ref().is_some_and(|l| l.mover() == node) || c.channels.iter().any(|ch| ch.node == node && ch.path == Path::T))
    }
    /// The node's parent chain in the rest pose, as one matrix (identity for a root node).
    pub fn parent_rest_matrix(&self, node: usize) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        let mut p = self.parent(node);
        while let Some(q) = p {
            m = self.rest_pose[q].mat() * m;
            p = self.parent(q);
        }
        m
    }
}

/// A normal moved by a (blended) bone matrix: by its inverse transpose, which is the cofactor matrix up to scale
/// and the sign of the determinant, so non-uniform scale keeps normals perpendicular to the surface.
pub fn skin_normal(m: &Mat4, n: Vec3) -> Vec3 {
    let (c0, c1, c2) = (m.x_axis.truncate(), m.y_axis.truncate(), m.z_axis.truncate());
    let cof = Mat3::from_cols(c1.cross(c2), c2.cross(c0), c0.cross(c1));
    let sign = if c0.dot(c1.cross(c2)) < 0.0 { -1.0 } else { 1.0 };
    (cof * n * sign).normalize_or(Vec3::Y)
}

/// A rotation from a file: exporters write zero quaternions for bones they do not know.
fn unit_quat(v: [f32; 4]) -> Quat {
    let q = Quat::from_array(v);
    let l = q.length_squared();
    if l.is_finite() && l > 1e-12 { q.normalize() } else { Quat::IDENTITY }
}

pub fn unpack_snorm(n: u32) -> Vec3 {
    let f = |x: u32| ((x & 0xff) as u8 as i8) as f32 / 127.0;
    Vec3::new(f(n), f(n >> 8), f(n >> 16))
}

/// Load a glTF/GLB for animation. Errors if it has no clips.
pub fn load(path: &str) -> anyhow::Result<Model> {
    crate::robust::guard_result("the animated model loader", || load_inner(path)).map_err(anyhow::Error::msg)
}

fn load_inner(path: &str) -> anyhow::Result<Model> {
    crate::scene::check_gltf_path(path)?;
    let (doc, buffers, images) = crate::robust::import_gltf(path).map_err(anyhow::Error::msg)?;
    let nodes: Vec<gltf::Node> = doc.nodes().collect();
    let mut parents = vec![None; nodes.len()];
    for n in &nodes {
        for c in n.children() {
            parents[c.index()] = Some(n.index());
        }
    }
    // parents before children
    let mut order = vec![];
    let mut depth = vec![0usize; nodes.len()];
    for i in 0..nodes.len() {
        let (mut d, mut p) = (0, parents[i]);
        while let Some(q) = p {
            d += 1;
            if d > 64 {
                anyhow::bail!("node hierarchy is deeper than 64 levels or has a cycle");
            }
            p = parents[q];
        }
        depth[i] = d;
        order.push(i);
    }
    order.sort_by_key(|i| depth[*i]);
    let rest_pose: Vec<Trs> = nodes
        .iter()
        .map(|n| {
            let (t, r, s) = n.transform().decomposed();
            Trs { t: Vec3::from(t), r: unit_quat(r), s: Vec3::from(s) }
        })
        .collect();

    let mut rest = Mesh::default();
    let mut prims: Vec<PrimRange> = vec![];
    let mut influences = vec![];
    // morph targets: each mesh's take a run of the model's weights
    let file = gltf_json(path).unwrap_or(Value::Null);
    let names_in_file = target_names(&file);
    let mut mesh_targets: HashMap<usize, (usize, usize)> = HashMap::new();
    let mut morph_names: Vec<String> = vec![];
    let mut morph_default: Vec<f32> = vec![];
    let mut morphs: Vec<Morph> = vec![];
    let mut bones: Vec<(usize, Mat4)> = vec![];
    let mut bone_of: HashMap<(usize, [u32; 16]), u16> = HashMap::new();
    let mut bone = |node: usize, ib: Mat4, bones: &mut Vec<(usize, Mat4)>| -> u16 {
        let key = (node, ib.to_cols_array().map(f32::to_bits));
        *bone_of.entry(key).or_insert_with(|| {
            bones.push((node, ib));
            (bones.len() - 1) as u16
        })
    };
    for node in &nodes {
        let Some(m) = node.mesh() else { continue };
        let (tbase, _) = *mesh_targets.entry(m.index()).or_insert_with(|| {
            let n = m.primitives().map(|p| p.morph_targets().len()).max().unwrap_or(0).max(m.weights().map_or(0, |w| w.len()));
            let base = morph_names.len();
            for k in 0..n {
                let name = names_in_file.get(&m.index()).and_then(|v| v.get(k)).cloned().unwrap_or(format!("target{}", base + k));
                morph_names.push(name);
                morph_default.push(m.weights().and_then(|w| w.get(k)).copied().unwrap_or(0.0));
            }
            (base, n)
        });
        let skin = node.skin();
        let (joints, ibms): (Vec<usize>, Vec<Mat4>) = match &skin {
            Some(s) => {
                let j: Vec<usize> = s.joints().map(|j| j.index()).collect();
                let r = s.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
                let ib: Vec<Mat4> = match r.read_inverse_bind_matrices() {
                    Some(it) => it.map(|m| Mat4::from_cols_array_2d(&m)).collect(),
                    None => vec![Mat4::IDENTITY; j.len()],
                };
                (j, ib)
            }
            None => (vec![], vec![]),
        };
        for prim in m.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let Some(positions) = reader.read_positions() else { continue };
            let positions: Vec<[f32; 3]> = positions.collect();
            let count = positions.len() as u32;
            let indices: Vec<u32> = match reader.read_indices() {
                Some(idx) => idx.into_u32().collect(),
                None => (0..count).collect(),
            };
            if indices.iter().any(|i| *i >= count) || !indices.len().is_multiple_of(3) {
                continue;
            }
            if rest.vertices.len() + positions.len() > MAX_MODEL_VERTICES {
                anyhow::bail!("an animated model may have at most {MAX_MODEL_VERTICES} vertices");
            }
            let normals: Option<Vec<[f32; 3]>> = reader.read_normals().map(|n| n.collect());
            let cols = crate::scene::vertex_colors(&prim, &buffers, &images, positions.len());
            // ambient occlusion per vertex, if the file has it (`_OCCLUSION`, 0..1: Character Studio's hair cards)
            let occl = crate::scene::vertex_occlusion(&prim, &buffers, positions.len());
            let pbr = crate::scene::gltf_pbr(path, &prim, &buffers, &images);
            let js: Option<Vec<[u16; 4]>> = reader.read_joints(0).map(|j| j.into_u16().collect());
            let ws: Option<Vec<[f32; 4]>> = reader.read_weights(0).map(|w| w.into_f32().collect());
            let start = rest.vertices.len() as u32;
            prims.push(PrimRange { mesh: m.index(), prim: prim.index(), start, count, material: prim.material().name().unwrap_or("").to_string() });
            let own = bone(node.index(), Mat4::IDENTITY, &mut bones);
            for (i, p) in positions.iter().enumerate() {
                let n = normals.as_ref().and_then(|n| n.get(i)).copied().unwrap_or([0.0, 1.0, 0.0]);
                match &pbr {
                    Some((mi, uv)) => {
                        let (layer, lod) = crate::pbr::split_index(*mi);
                        rest.vert_ex(Vec3::from(*p), Vec3::from(n), cols[i], 0.0, uv.get(i).copied().unwrap_or([0.0, 0.0]), crate::pbr::M_PBR, occl.as_ref().map_or(1.0, |o| o[i]), lod, layer);
                    }
                    None => {
                        rest.vert(Vec3::from(*p), Vec3::from(n), cols[i], 0.0, [0.0, 0.0], MAT_SOLID, occl.as_ref().map_or(1.0, |o| o[i]));
                    }
                }
                let mut inf = Influence { bones: [own; 4], weights: [1.0, 0.0, 0.0, 0.0] };
                if let (false, Some(j), Some(w)) = (joints.is_empty(), js.as_ref().and_then(|j| j.get(i)), ws.as_ref().and_then(|w| w.get(i))) {
                    let total: f32 = w.iter().sum();
                    if total > 1e-6 {
                        for k in 0..4 {
                            let ji = j[k] as usize;
                            if w[k] > 0.0 && ji < joints.len() {
                                inf.bones[k] = bone(joints[ji], ibms.get(ji).copied().unwrap_or(Mat4::IDENTITY), &mut bones);
                                inf.weights[k] = w[k] / total;
                            } else {
                                inf.weights[k] = 0.0;
                            }
                        }
                    }
                }
                influences.push(inf);
            }
            for (k, (dps, dns, _)) in reader.read_morph_targets().enumerate() {
                let dps: Vec<[f32; 3]> = dps.map(|i| i.collect()).unwrap_or_default();
                let dns: Vec<[f32; 3]> = dns.map(|i| i.collect()).unwrap_or_default();
                for i in 0..positions.len() {
                    let dp = dps.get(i).copied().unwrap_or([0.0; 3]);
                    let dn = dns.get(i).copied().unwrap_or([0.0; 3]);
                    if dp.iter().chain(&dn).any(|x| *x != 0.0 && x.is_finite()) && dp.iter().chain(&dn).all(|x| x.is_finite()) {
                        morphs.push(Morph { vertex: start + i as u32, target: (tbase + k) as u32, dp, dn });
                    }
                }
            }
            rest.indices.extend(indices.into_iter().map(|i| i + start));
        }
    }
    if rest.indices.is_empty() {
        anyhow::bail!("no triangle meshes found in {path}");
    }

    let mut clips = vec![];
    for (ai, a) in doc.animations().enumerate() {
        let mut channels = vec![];
        let mut duration: f32 = 0.0;
        for ch in a.channels() {
            let path = match ch.target().property() {
                gltf::animation::Property::Translation => Path::T,
                gltf::animation::Property::Rotation => Path::R,
                gltf::animation::Property::Scale => Path::S,
                gltf::animation::Property::MorphTargetWeights => Path::W,
            };
            let r = ch.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let Some(times) = r.read_inputs() else { continue };
            let times: Vec<f32> = times.collect();
            let Some(out) = r.read_outputs() else { continue };
            use gltf::animation::util::ReadOutputs;
            let interp = ch.sampler().interpolation();
            let cubic = interp == gltf::animation::Interpolation::CubicSpline;
            if let ReadOutputs::MorphTargetWeights(it) = out {
                let Some(&(wbase, wn)) = ch.target().node().mesh().and_then(|m| mesh_targets.get(&m.index())) else { continue };
                let mut weights: Vec<f32> = it.into_f32().collect();
                if wn == 0 || times.is_empty() || times.iter().any(|t| !t.is_finite()) {
                    continue;
                }
                // cubic splines store in-tangents, values, out-tangents per key: keep the values
                if cubic && weights.len() == times.len() * wn * 3 {
                    weights = weights.chunks(wn * 3).flat_map(|c| c[wn..2 * wn].to_vec()).collect();
                }
                if weights.len() < times.len() * wn {
                    continue;
                }
                duration = duration.max(*times.last().unwrap());
                channels.push(Channel { node: ch.target().node().index(), path, step: interp == gltf::animation::Interpolation::Step, times, values: vec![], weights, wbase, wn });
                continue;
            }
            let mut values: Vec<[f32; 4]> = match out {
                ReadOutputs::Translations(it) | ReadOutputs::Scales(it) => it.map(|v| [v[0], v[1], v[2], 0.0]).collect(),
                ReadOutputs::Rotations(it) => it.into_f32().collect(),
                _ => continue,
            };
            // cubic splines store in-tangent, value, out-tangent: keep the values
            if cubic && values.len() == times.len() * 3 {
                values = values.chunks(3).map(|c| c[1]).collect();
            }
            if times.is_empty() || values.len() < times.len() || times.iter().any(|t| !t.is_finite()) {
                continue;
            }
            duration = duration.max(*times.last().unwrap());
            channels.push(Channel { node: ch.target().node().index(), path, step: interp == gltf::animation::Interpolation::Step, times, values, weights: vec![], wbase: 0, wn: 0 });
        }
        let name = a.name().map(|s| s.to_string()).filter(|s| !s.is_empty()).unwrap_or(format!("clip{ai}"));
        clips.push(Clip { name, duration, speed: 0.0, channels, lazy: None });
    }
    // (a morph can reach further than the rest pose)
    let mut far = vec![0.0f32; rest.vertices.len()];
    for d in &morphs {
        far[d.vertex as usize] += Vec3::from(d.dp).length();
    }
    let reach = rest.vertices.iter().zip(&far).map(|(v, f)| Vec3::from(v.pos).length() + f).fold(0.0, f32::max);
    let morph_ofs = morph_offsets(&mut morphs, rest.vertices.len());
    let names: Vec<String> = nodes.iter().map(|n| n.name().unwrap_or("").to_string()).collect();
    let twists = node_twists(&file, &names);
    let mut model = Model { rest, influences, bones, parents, order, rest_pose, clips, reach, morph_names, morph_default, morphs, morph_ofs, names, twists, prims };
    // a person of the Character Studio moves with the shared clip library
    let profile = &file["asset"]["extras"]["autbot_character"];
    if profile.is_object() {
        crate::charstudio::human::clips::attach(&mut model, profile);
    }
    Ok(model)
}

/// Sort morphs by vertex and give each vertex's first (n + 1 offsets).
fn morph_offsets(morphs: &mut [Morph], n: usize) -> Vec<u32> {
    morphs.sort_by_key(|d| (d.vertex, d.target));
    let mut ofs = vec![0u32; n + 1];
    for d in morphs.iter() {
        ofs[d.vertex as usize + 1] += 1;
    }
    for i in 0..n {
        ofs[i + 1] += ofs[i];
    }
    ofs
}

/// Twist helper bones declared in node extras (`{"twist": {"driver": "<node name>", "axis": [x, y, z], "fraction": f}}`).
fn node_twists(v: &Value, names: &[String]) -> Vec<Twist> {
    let mut out = vec![];
    for (i, n) in v["nodes"].as_array().into_iter().flatten().enumerate() {
        let t = &n["extras"]["twist"];
        let (Some(driver), Some(axis), Some(fraction)) = (t["driver"].as_str(), t["axis"].as_array(), t["fraction"].as_f64()) else { continue };
        let Some(d) = names.iter().position(|x| x == driver) else { continue };
        let a: Vec<f32> = axis.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect();
        if a.len() != 3 || i >= names.len() || d == i {
            continue;
        }
        let axis = Vec3::new(a[0], a[1], a[2]).normalize_or_zero();
        if axis != Vec3::ZERO && fraction.is_finite() {
            out.push(Twist { node: i, driver: d, axis, fraction: (fraction as f32).clamp(-1.0, 1.0) });
        }
    }
    out
}

/// The JSON of a .gltf file or a .glb's JSON chunk.
fn gltf_json(path: &str) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    let json: &[u8] = if bytes.starts_with(b"glTF") && bytes.len() >= 20 {
        let len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
        bytes.get(20..20 + len).unwrap_or(&[])
    } else {
        &bytes
    };
    serde_json::from_slice::<Value>(json).ok()
}

/// Morph target names by mesh index (`mesh.extras.targetNames`, the usual place exporters put them), read from the
/// file's JSON (the .gltf itself, or a .glb's JSON chunk).
fn target_names(v: &Value) -> HashMap<usize, Vec<String>> {
    let mut out = HashMap::new();
    for (i, m) in v["meshes"].as_array().into_iter().flatten().enumerate() {
        if let Some(names) = m["extras"]["targetNames"].as_array() {
            out.insert(i, names.iter().map(|n| n.as_str().unwrap_or("").to_string()).collect());
        }
    }
    out
}

/// One animated entity.
pub struct Inst {
    pub mesh: String,
    pub range: crate::renderer::MeshRange,
    clip: Option<usize>,
    time: f32,
    /// the pose being blended away from, and how much of the blend is left (1 -> 0)
    from: Option<(Option<usize>, f32, f32)>,
    finished: bool,
    /// the rest pose has been uploaded and nothing plays: no new pose is needed
    rested: bool,
    /// morph target weights set by hand (set_morph_weights), over what the clip says
    pub morph_set: Vec<(usize, f32)>,
    /// The local pose of every node this frame. Written by `advance` (plain clip) or by the
    /// animation graph (`animgraph::GraphInst::update`); post-process steps (IK) may change it after
    /// that; skinning reads it.
    pub pose: Vec<Trs>,
    /// The animation graph driving this entity (the entity field `anim_graph`), if it has one.
    pub graph: Option<Box<crate::animgraph::GraphInst>>,
    /// The `anim_graph` value the graph was built from (rebuilt when the entity's field changes).
    pub graph_src: Value,
    /// the model key (mesh, or retargeted model) the graph was compiled against
    pub graph_key: String,
    /// seconds since IK last ran on it (animation level of detail skips frames)
    ik_dt: f32,
}

/// Every animated entity and the models they use.
#[derive(Default)]
pub struct Anims {
    pub models: HashMap<String, Result<Arc<Model>, String>>,
    pub inst: rustc_hash::FxHashMap<u32, Inst>,
    /// GPU vertex ranges of removed entities, kept for the next entity of the same model
    free: HashMap<String, Vec<crate::renderer::MeshRange>>,
    scratch: Vec<Vertex>,
    palette: Vec<Mat4>,
    /// animation ticks so far (spreads the entities updated at a lower rate over frames)
    pub frame: u64,
    /// entities given a new pose by the last tick
    pub posed: usize,
    /// vertices of all animated entities
    pub total_vertices: usize,
    /// entities to animate although they play no clip (their morph weights were set)
    pub wanted: std::collections::HashSet<u32>,
    /// named animation graphs and graphs made ready for models (see animgraph)
    pub library: crate::animgraph::Library,
    /// inverse kinematics state (ik.rs)
    pub ik: crate::ik::IkWorld,
    /// rag dolls (ragdoll.rs)
    pub ragdolls: crate::ragdoll::Ragdolls,
    /// cloth and hair simulation (cloth/)
    pub cloth: crate::cloth::ClothWorld,
    /// what the GPU skinner takes of models made away from the frame, until the first entity shows one
    pub sources: HashMap<String, crate::skin::Source>,
}

impl Anims {
    pub fn model(&mut self, path: &str) -> Result<Arc<Model>, String> {
        self.models.entry(path.to_string()).or_insert_with(|| load(path).map(Arc::new).map_err(|e| e.to_string())).clone()
    }

    /// Move an entity's looping clip to a part of its cycle (0..1), so a crowd playing one clip is not in step.
    pub fn set_phase(&mut self, id: u32, f: f32) {
        if let Some(i) = self.inst.get_mut(&id)
            && let Some(Ok(m)) = self.models.get(&i.mesh)
            && let Some(c) = i.clip.and_then(|c| m.clips.get(c))
        {
            i.time = f.rem_euclid(1.0) * c.duration;
        }
    }

    /// Where an entity's clip is in its cycle, 0..1.
    #[cfg(test)]
    pub fn phase(&self, id: u32) -> Option<f32> {
        let i = self.inst.get(&id)?;
        let m = self.models.get(&i.mesh)?.as_ref().ok()?;
        Some(i.time / m.clips.get(i.clip?)?.duration)
    }

    pub fn vertices(&self) -> usize {
        self.inst.values().filter_map(|i| self.models.get(&i.mesh).and_then(|m| m.as_ref().ok())).map(|m| m.rest.vertices.len()).sum()
    }

    /// The vertices of those of `ids` that are animated, and how many of them are.
    pub fn vertices_of(&self, ids: impl Iterator<Item = u32>) -> (usize, usize) {
        ids.filter_map(|id| self.models.get(&self.inst.get(&id)?.mesh)?.as_ref().ok()).fold((0, 0), |(v, n), m| (v + m.rest.vertices.len(), n + 1))
    }

    pub fn take_free(&mut self, mesh: &str) -> Option<crate::renderer::MeshRange> {
        self.free.get_mut(mesh).and_then(|v| v.pop())
    }

    pub fn add(&mut self, id: u32, mesh: &str, range: crate::renderer::MeshRange) {
        self.inst.insert(id, Inst { mesh: mesh.to_string(), range, clip: None, time: 0.0, from: None, finished: false, rested: false, morph_set: vec![], pose: vec![], graph: None, graph_src: Value::Null, graph_key: String::new(), ik_dt: 0.0 });
    }

    /// Follow entity mesh ranges that moved when the renderer closed gaps in its buffer.
    pub fn remap(&mut self, moved: &HashMap<u32, crate::renderer::MeshRange>) {
        for i in self.inst.values_mut() {
            if let Some(r) = moved.get(&i.range.first_index) {
                i.range = *r;
            }
        }
        for v in self.free.values_mut() {
            for r in v.iter_mut() {
                if let Some(n) = moved.get(&r.first_index) {
                    *r = *n;
                }
            }
        }
    }

    /// Is anyone animated with this model?
    pub fn uses(&self, mesh: &str) -> bool {
        self.inst.values().any(|i| i.mesh == mesh)
    }

    /// Drop a model and every instance of it (hot reload): the next frame loads it again.
    pub fn forget(&mut self, mesh: &str) {
        self.models.remove(mesh);
        self.inst.retain(|_, i| i.mesh != mesh);
        self.free.remove(mesh);
    }

    /// Take an entity out; its vertices are kept for the next one of the model.
    pub fn remove(&mut self, id: u32) -> Option<Inst> {
        let i = self.inst.remove(&id)?;
        self.free.entry(i.mesh.clone()).or_default().push(i.range);
        Some(i)
    }

    /// Let an entity that has changed to a model with the same skeleton and clips go on where it was.
    pub(crate) fn carry_on(&mut self, id: u32, was: Inst) {
        let of = |m: &str| self.models.get(m).and_then(|m| m.as_ref().ok());
        let (Some(a), Some(i)) = (of(&was.mesh), self.inst.get(&id)) else { return };
        let Some(b) = of(&i.mesh) else { return };
        if a.names != b.names || a.clips.len() != b.clips.len() || a.clips.iter().zip(&b.clips).any(|(a, b)| a.name != b.name) {
            return;
        }
        if let Some(i) = self.inst.get_mut(&id) {
            (i.clip, i.time, i.from, i.finished, i.pose) = (was.clip, was.time, was.from, was.finished, was.pose);
        }
    }

    /// Follow the entity's `animation` field: start, change (with a blend) or advance its clip.
    /// Returns true once when a clip that does not loop reaches its end.
    pub fn advance(&mut self, id: u32, model: &Model, clip: &str, speed: f32, once: bool, dt: f32) -> bool {
        let Some(i) = self.inst.get_mut(&id) else { return false };
        Self::advance_clip(i, model, clip, speed, once, dt)
    }

    fn advance_clip(i: &mut Inst, model: &Model, clip: &str, speed: f32, once: bool, dt: f32) -> bool {
        let want = model.clip(clip);
        if want != i.clip {
            i.rested = false;
            // (somebody who has just come has no pose yet to come out of: no first moment with the arms held out)
            i.from = (i.clip.is_some() || !i.pose.is_empty()).then_some((i.clip, i.time, 1.0));
            // from one gait to another the legs carry on where they were in the stride
            let gait = |c: Option<usize>| c.and_then(|c| model.clips.get(c)).filter(|c| c.speed > 0.0);
            let phase = gait(i.clip).zip(gait(want)).map(|(a, b)| i.time / a.duration.max(1e-3) * b.duration);
            i.clip = want;
            i.time = phase.unwrap_or(0.0);
            i.finished = false;
        }
        if let Some(f) = &mut i.from {
            f.2 -= dt / BLEND;
            if f.2 <= 0.0 {
                i.from = None;
            }
        }
        let Some(c) = i.clip.and_then(|c| model.clips.get(c)) else { return false };
        i.time += dt * speed;
        let d = c.duration.max(1e-3);
        if once {
            if i.time >= d && !i.finished {
                i.finished = true;
                i.time = d;
                return true;
            }
            i.time = i.time.clamp(0.0, d);
        } else {
            i.time = i.time.rem_euclid(d);
        }
        false
    }

    /// An entity's local pose now (one transform per node of the model): its clip, blended from the old one.
    pub fn pose(&self, id: u32, model: &Model) -> Option<Vec<Trs>> {
        let i = self.inst.get(&id)?;
        // an animation graph wrote this frame's pose already (animgraph::drive)
        if i.graph.is_some() && i.pose.len() == model.rest_pose.len() {
            return Some(i.pose.clone());
        }
        let pose = model.pose(i.clip, i.time);
        Some(match i.from {
            Some((c, t, w)) => Model::blend(&pose, &model.pose(c, t), w.clamp(0.0, 1.0)),
            None => pose,
        })
    }

    /// An entity's morph target weights now: its clip's (blended from the old one like the pose), then those set
    /// by hand. Empty for a model without morph targets.
    pub fn morph(&self, id: u32, model: &Model) -> Vec<f32> {
        self.morph_with(id, model, &[])
    }

    /// The same with what the face does of itself (charlife/: morph target and weight) over the clip and under what is
    /// set by hand.
    pub fn morph_with(&self, id: u32, model: &Model, face: &[(usize, f32)]) -> Vec<f32> {
        let Some(i) = self.inst.get(&id) else { return vec![] };
        if model.morph_names.is_empty() {
            return vec![];
        }
        let mut w = model.morph_weights(i.clip, i.time);
        if let Some((c, t, b)) = i.from {
            let old = model.morph_weights(c, t);
            let b = b.clamp(0.0, 1.0);
            w.iter_mut().zip(&old).for_each(|(x, o)| *x += (o - *x) * b);
        }
        for (k, v) in face {
            if let Some(x) = w.get_mut(*k) {
                *x = (*x + v).clamp(x.min(0.0), x.max(1.0));
            }
        }
        for (k, v) in &i.morph_set {
            if let Some(x) = w.get_mut(*k) {
                *x = *v;
            }
        }
        w
    }

    /// Set morph target weights by hand (None removes the override); the next tick poses the entity again.
    pub fn set_morph(&mut self, id: u32, target: usize, w: Option<f32>) {
        let Some(i) = self.inst.get_mut(&id) else { return };
        i.morph_set.retain(|(k, _)| *k != target);
        if let Some(w) = w {
            i.morph_set.push((target, w));
        }
        i.rested = false;
    }

    /// Skin one entity's vertices for its current pose on the CPU.
    #[cfg(test)]
    pub fn skin(&mut self, id: u32, model: &Model) -> Option<(crate::renderer::MeshRange, &[Vertex])> {
        let pose = self.pose(id, model)?;
        let morph = self.morph(id, model);
        let mut mats = vec![];
        model.palette(&pose, &mut mats);
        model.skin_palette(&mats, &morph, &mut self.scratch);
        Some((self.inst.get(&id)?.range, &self.scratch))
    }

    /// Skin one entity's vertices for a pose on the CPU (no morph weights).
    #[cfg(test)]
    pub fn skin_pose(&mut self, id: u32, model: &Model, pose: &[Trs]) -> Option<(crate::renderer::MeshRange, &[Vertex])> {
        let range = self.inst.get(&id)?.range;
        model.skin(pose, &mut self.scratch);
        Some((range, &self.scratch))
    }

    pub fn state(&self, id: u32, model: &Model) -> Value {
        match self.inst.get(&id) {
            Some(i) => json!({
                "clip": i.clip.and_then(|c| model.clips.get(c)).map(|c| c.name.clone()),
                "time": i.time,
                "seconds": i.clip.and_then(|c| model.clips.get(c)).map(|c| c.duration),
                "finished": i.finished,
                "blending": i.from.is_some(),
                "morph_weights": if model.morph_names.is_empty() { Value::Null } else { morph_json(model, &self.morph(id, model)) },
            }),
            None => Value::Null,
        }
    }
}

fn morph_json(m: &Model, w: &[f32]) -> Value {
    let mut o = serde_json::Map::new();
    for (k, n) in m.morph_names.iter().enumerate() {
        let key = if n.is_empty() || o.contains_key(n) { k.to_string() } else { n.clone() };
        o.insert(key, json!(w.get(k).copied().unwrap_or(0.0)));
    }
    Value::Object(o)
}

fn is_model(mesh: &str) -> bool {
    // (asked of every entity every frame: no copy of the name is made for it)
    let b = mesh.as_bytes();
    let ends = |suffix: &[u8]| b.len() >= suffix.len() && b[b.len() - suffix.len()..].eq_ignore_ascii_case(suffix);
    ends(b".gltf") || ends(b".glb")
}

/// How often an animated entity gets a new pose (animation level of detail), from what the last rendered frame
/// saw of it (`seen`: inside the main view, distance in metres; None: not drawn yet). Every frame within
/// `lod_distance` (and within [`NEAR_ALWAYS`] even out of view), then every 2nd, 4th and 8th frame at 2 and 4 times
/// that distance and beyond, and every 16th frame out of view. `lod_distance` 0 poses everything every frame.
pub fn lod_every(seen: Option<(bool, f32)>, lod_distance: f32) -> u64 {
    match seen {
        _ if lod_distance <= 0.0 => 1,
        None => 1,
        Some((_, d)) if d < NEAR_ALWAYS => 1,
        Some((false, _)) => 16,
        Some((true, d)) if d < lod_distance => 1,
        Some((true, d)) if d < lod_distance * 2.0 => 2,
        Some((true, d)) if d < lod_distance * 4.0 => 4,
        _ => 8,
    }
}

/// Whether entity `id` gets a new pose this frame (deterministic: the frame counter and what was last seen;
/// entities on the same rate are spread over the frames by id).
pub fn due(e: &crate::engine::Engine, id: u32) -> bool {
    let Some(i) = e.anims.inst.get(&id) else { return false };
    if i.rested {
        return false;
    }
    let every = lod_every(e.skin.seen.get(&i.range.base_vertex).copied(), e.settings.anim_lod_distance);
    (e.anims.frame + id as u64).is_multiple_of(every)
}

/// Skin entity `id` in a pose (local transforms, one per node of its model, as from [`Anims::pose`]) with morph
/// target weights (`morph`, one per target as from [`Anims::morph`]; empty: none): on the GPU, only its bone
/// palette and weights are uploaded; on the CPU fallback, its skinned vertices.
pub fn upload_pose(e: &mut crate::engine::Engine, id: u32, model: &Model, pose: &[Trs], morph: &[f32]) {
    // (nothing plays, no graph and no IK at work: this pose stays until something changes)
    let ik = e.charlife.has(id) || e.anims.ik.ents.contains_key(&id) || e.anims.ragdolls.active(id) || e.interact.posing(id) || crate::cloth::wants(e, id);
    let Some(i) = e.anims.inst.get_mut(&id) else { return };
    i.rested = i.clip.is_none() && i.from.is_none() && i.graph.is_none() && !ik;
    let range = i.range;
    if e.skin.ids.contains(&id) {
        model.palette(pose, &mut e.anims.palette);
        let (palette, morph) = (e.anims.palette.clone(), morph.to_vec());
        e.skin.later(move |s| {
            s.set_palette(id, &palette);
            s.set_morph(id, &morph);
        });
    } else {
        model.palette(pose, &mut e.anims.palette);
        model.skin_palette(&e.anims.palette, morph, &mut e.anims.scratch);
        e.renderer.write_entity_vertices(range, &e.anims.scratch);
    }
    e.anims.posed += 1;
}

/// Pose entities that only play a clip, on all the frame's threads, and hand their palettes to the GPU skinner.
fn pose_plain(e: &mut crate::engine::Engine, list: Vec<(u32, String, Arc<Model>)>) {
    use rayon::prelude::*;
    let (anims, carry) = (&e.anims, &e.carry);
    let one = |(id, mesh, model): &(u32, String, Arc<Model>)| {
        let mut pose = anims.pose(*id, model)?;
        carry.arms(*id, mesh, &mut pose);
        let mut palette = vec![];
        model.palette(&pose, &mut palette);
        let things = carry.places(*id, mesh, &pose);
        Some((pose, anims.morph(*id, model), palette, things))
    };
    let out: Vec<_> = if list.len() < 8 { list.iter().map(one).collect() } else { crate::engine::frame_pool().install(|| list.par_iter().with_min_len(4).map(one).collect()) };
    for ((id, mesh, model), done) in list.into_iter().zip(out) {
        let Some((pose, morph, palette, things)) = done else { continue };
        e.carry.keep(id, &mesh, things);
        let mats = palette.clone();
        e.skin.later(move |s| {
            s.set_palette(id, &mats);
            s.set_morph(id, &morph);
        });
        e.anims.posed += 1;
        crate::cloth::queue(e, id, &mesh, &model, palette);
        let cloth = crate::cloth::wants(e, id);
        if let Some(i) = e.anims.inst.get_mut(&id) {
            i.ik_dt = 0.0;
            i.pose = pose;
            i.rested = i.clip.is_none() && i.from.is_none() && !cloth;
        }
    }
}

/// Every frame: advance the clips of animated entities and give the ones that need it a new pose.
pub fn tick(e: &mut crate::engine::Engine, dt: f32) {
    let t = crate::perf::Stopwatch::new();
    if e.skin.waiting() || !e.skin.looked {
        e.skin.catch_up(&mut e.renderer.skin);
        e.skin.look(&e.renderer);
    }
    let (inst, wanted) = (&e.anims.inst, &e.anims.wanted);
    let list: Vec<(u32, String, String, f32, bool, crate::animgraph::Fields, String, bool, Option<crate::charlife::Near>, (usize, Option<crate::carry::Wanted>))> = {
        use rayon::prelude::*;
        let ctx = e.scripts.ctx.borrow();
        let all: &[crate::scene::Entity] = &ctx.entities;
        let animated = |x: &&crate::scene::Entity| is_model(&x.mesh) && (!x.animation.is_empty() || !x.anim_graph.is_null() || inst.contains_key(&x.id) || wanted.contains(&x.id));
        // (looking through a city takes a millisecond on one core)
        // (and what they carry is read from their data there)
        let look = |(at, x)| animated(&x).then(|| (at, x, crate::carry::wanted(x)));
        let found: Vec<(usize, &crate::scene::Entity, Option<crate::carry::Wanted>)> = if all.len() > 2048 { crate::engine::frame_pool().install(|| all.par_iter().enumerate().with_min_len(512).filter_map(look).collect()) } else { all.iter().enumerate().filter_map(look).collect() };
        found.into_iter().map(|(at, x, things)| (x.id, x.mesh.clone(), x.animation.clone(), x.animation_speed, x.animation_once, crate::animgraph::Fields::of(x, inst.get(&x.id)), x.animation_source.clone(), x.foot_ik, crate::charlife::near(e, x), (at, things))).collect()
    };
    // entities that went away, or changed model, give their vertices back
    let ids: std::collections::HashMap<u32, &str> = list.iter().map(|l| (l.0, l.1.as_str())).collect();
    // (the same person in another level of detail goes on with what they were doing)
    let mut carried: rustc_hash::FxHashMap<u32, Inst> = Default::default();
    let gone: Vec<u32> = e.anims.inst.iter().filter(|(id, i)| ids.get(*id) != Some(&i.mesh.as_str())).map(|(id, _)| *id).collect();
    for id in gone {
        let was = e.anims.remove(id);
        if ids.contains_key(&id) && let Some(was) = was {
            carried.insert(id, was);
        }
        e.anims.wanted.remove(&id);
        e.skin.unregister(id);
        crate::ik::forget(&mut e.anims.ik, id);
    }
    let gpu = e.settings.gpu_skinning && e.skin.looked;
    if !gpu && !e.skin.ids.is_empty() {
        e.skin.ids.clear();
        e.skin.later(|s| s.clear());
        for i in e.anims.inst.values_mut() {
            i.rested = false;
        }
    }
    e.anims.frame += 1;
    e.anims.posed = 0;
    e.perf.cpu("anim list", t.ms());
    let t = crate::perf::Stopwatch::new();
    let budget = e.settings.animated_vertex_budget as usize;
    let mut finished = vec![];
    let mut graphs = crate::animgraph::FrameOut::default();
    // who near the camera lives, and what goes on between them (charlife/)
    crate::charlife::frame(e, list.iter().map(|l| (l.0, l.1.as_str(), l.2.as_str(), &l.8)), dt);
    let mut plain: Vec<(u32, String, Arc<Model>)> = vec![];
    e.carry.begin();
    for (id, mesh, clip, speed, once, fields, source, feet, _, (at, things)) in list {
        if !e.anims.models.contains_key(&mesh)
            && let Err(err) = crate::agent::check_path(&mesh, None) {
                e.anims.models.insert(mesh.clone(), Err(err));
            }
        let first = !e.anims.models.contains_key(&mesh);
        let model = match e.anims.model(&mesh) {
            Ok(m) => m,
            Err(err) => {
                if first {
                    e.console.print(format!("animation of {mesh} failed: {err}"));
                }
                continue;
            }
        };
        if !e.anims.inst.contains_key(&id) {
            // (a crowd fills the budget by itself; whoever a game or a tool puts there is not left standing with their
            // arms held out for it: they may take a third more)
            let one_of_many = e.scripts.ctx.borrow().entities.get(at).is_some_and(|x| x.id == id && x.tags.iter().any(|t| t == "resident"));
            let room = if one_of_many { budget } else { budget + budget / 3 };
            if e.anims.vertices() + model.rest.vertices.len() > room {
                if first {
                    e.console.print(format!("animated entities would pass animated_vertex_budget ({budget} vertices): {mesh} is not animated"));
                }
                continue;
            }
            let range = match e.anims.take_free(&mesh) {
                Some(r) => r,
                None => e.renderer.add_entity_mesh(&format!("{mesh}#anim{id}"), &model.rest),
            };
            e.anims.add(id, &mesh, range);
            if let Some(was) = carried.remove(&id) {
                e.anims.carry_on(id, was);
            }
        }
        if gpu && !e.skin.ids.contains(&id) {
            let range = e.anims.inst[&id].range;
            let ready = e.anims.sources.remove(&mesh);
            e.skin.catch_up(&mut e.renderer.skin);
            e.skin.ids.insert(id);
            e.renderer.skin.register(id, &mesh, model.bone_count() as u32, || ready.unwrap_or_else(|| model.gpu_source()), range);
            e.renderer.entity_mesh_deforms(range);
            e.anims.inst.get_mut(&id).unwrap().rested = false;
        }
        // clips from another model, retargeted onto this one (retarget.rs); the graph and IK use it too
        let (model, model_key) = if source.is_empty() {
            (model, mesh.clone())
        } else {
            let key = crate::retarget::key(&mesh, &source);
            let fresh = !e.anims.models.contains_key(&key);
            match crate::retarget::model_for(e, &mesh, &source) {
                Ok(m) => (m, key),
                Err(err) => {
                    if fresh {
                        e.console.print(format!("animation_source {source} on {mesh} failed: {err}"));
                    }
                    (model, mesh.clone())
                }
            }
        };
        // what they carry comes out, or goes away (carry/)
        if (things.is_some() || e.carry.has(id)) && e.carry.meet(id, at, things.unwrap_or_default(), &mesh, &model, dt) && let Some(i) = e.anims.inst.get_mut(&id) {
            i.rested = false;
        }
        // 1. the pose: the entity's animation graph (which runs every frame: its states, events and root
        // motion stay exact), or else its plain clip, whose clock advances every frame
        if !crate::animgraph::drive(e, id, &model_key, &model, fields, dt, &mut graphs) {
            if !clip.is_empty() && model.clip(&clip).is_none() && first {
                e.console.print(format!("{mesh} has no clip '{clip}' (list_animations)"));
            }
            if e.anims.advance(id, &model, &clip, speed, once, dt) {
                finished.push(json!({"id": id, "clip": clip}));
            }
        }
        // 2. level of detail: far and unseen entities are posed less often; IK and skinning are skipped when
        // not due (IK gets the time since it last ran)
        if let Some(i) = e.anims.inst.get_mut(&id) {
            i.ik_dt += dt;
        }
        if !due(e, id) {
            continue;
        }
        // (most of a crowd: a clip and nothing else, worked out on all the frame's threads after this loop)
        if gpu && !feet && !e.charlife.has(id) && Some(id) != e.character.body_entity && !e.interact.posing(id) && !e.anims.ik.ents.contains_key(&id) && !e.anims.ragdolls.ents.contains_key(&id) && e.anims.inst.get(&id).is_some_and(|i| i.graph.is_none()) {
            plain.push((id, mesh, model));
            continue;
        }
        let Some(mut pose) = e.anims.pose(id, &model) else { continue };
        e.carry.arms(id, &mesh, &mut pose);
        // 3. post-processing: inverse kinematics (ik.rs) on the decided pose
        let ik_dt = e.anims.inst.get_mut(&id).map(|i| std::mem::take(&mut i.ik_dt)).unwrap_or(dt);
        // the player's own body: leaning, landing, aiming, looking (character/body.rs)
        crate::character::body::apply(e, id, &model, &mut pose);
        // breath, looks and the face of people near the camera (charlife/)
        let face = crate::charlife::apply(e, id, &mut pose);
        e.carry.with_the_head(id, &mesh, &mut pose);
        // contextual interactions (interact/): sitting, carrying, stepping over... before IK, reaches after it
        crate::interact::pose_pre(e, id, &model, &mut pose);
        crate::ik::apply(e, id, &model, &mut pose, ik_dt);
        crate::interact::pose_post(e, id, &model, &mut pose);
        // 3b. the rag doll (ragdoll.rs): the physics pose wins by weight
        crate::ragdoll::apply_entity(e, id, &model, &mut pose, ik_dt);
        let things = e.carry.places(id, &mesh, &pose);
        e.carry.keep(id, &mesh, things);
        // 4. skinning: GPU palette, or CPU fallback
        let morph = e.anims.morph_with(id, &model, &face);
        upload_pose(e, id, &model, &pose, &morph);
        // 5. cloth and hair (cloth/): queued with this pose's palette, stepped together after the loop
        let pal = std::mem::take(&mut e.anims.palette);
        crate::cloth::queue(e, id, &mesh, &model, pal);
        let cloth = crate::cloth::wants(e, id);
        if let Some(i) = e.anims.inst.get_mut(&id) {
            i.pose = pose;
            if cloth {
                i.rested = false;
            }
        }
    }
    let life = e.charlife.ms;
    e.perf.cpu("sim life", life);
    e.perf.cpu("anim each", t.ms());
    let t = crate::perf::Stopwatch::new();
    pose_plain(e, plain);
    e.perf.cpu("anim poses", t.ms());
    let t = crate::perf::Stopwatch::new();
    crate::cloth::run(e, dt);
    e.perf.cpu("anim cloth", t.ms());
    // which ranges the renderer should watch for the level of detail
    let watch: std::collections::HashMap<i32, f32> = e.anims.inst.values().filter_map(|i| Some((i.range.base_vertex, e.anims.models.get(&i.mesh)?.as_ref().ok()?.reach))).collect();
    e.skin.later(move |s| s.watch = watch);
    e.anims.total_vertices = e.anims.vertices();
    for f in finished {
        e.agent.emit(e.time, "animation_finished", f);
    }
    crate::animgraph::finish(e, graphs);
}

fn model_of(e: &mut crate::engine::Engine, p: &Value) -> Result<(Option<u32>, String, Arc<Model>), String> {
    let (id, mesh, source) = match (p.get("id").and_then(|v| v.as_u64()), p.get("mesh").and_then(|v| v.as_str())) {
        (Some(id), _) => {
            let c = e.scripts.ctx.borrow();
            let x = c.entities.iter().find(|x| x.id == id as u32).ok_or(format!("no entity {id}"))?;
            (Some(id as u32), x.mesh.clone(), x.animation_source.clone())
        }
        (None, Some(m)) => (None, m.to_string(), String::new()),
        _ => return Err("pass id or mesh".into()),
    };
    if !is_model(&mesh) {
        return Err(format!("'{mesh}' is not a glTF model: only .gltf and .glb models have animations"));
    }
    crate::agent::check_path(&mesh, None)?;
    let m = if source.is_empty() { e.anims.model(&mesh)? } else { crate::retarget::model_for(e, &mesh, &source)? };
    Ok((id, mesh, m))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{boolean, int, num, obj, string, Tool};
    vec![
        Tool::new("list_animations", "animation", "The clips of a glTF model (by entity id or by file): name and length in seconds.")
            .param(int("id", "An entity whose mesh is a .gltf/.glb model."))
            .param(string("mesh", "Or the model file itself."))
            .returns("{mesh, clips: [{name, seconds}], morph_targets: [names]}")
            .run(|e, p| {
                let (_, mesh, m) = model_of(e, p)?;
                Ok(json!({"mesh": mesh, "clips": m.clips_json(), "morph_targets": m.morph_names}))
            }),
        Tool::new("set_morph_weights", "animation", "Set morph target (blend shape) weights of an animated glTF entity, such as facial expressions: they override what its clip says until set to null. Targets by name (list_animations) or index.")
            .param(int("id", "The entity.").req())
            .param(obj("weights", "{target: weight}: a name or index, and a weight (0 none, 1 full; null gives the target back to the clip), e.g. {\"smile\": 1, \"blink\": 0.5}.").req())
            .param(boolean("clear", "First give every target back to the clip."))
            .returns("{id, morph_weights: {name: weight}}")
            .run(|e, p| {
                let (id, mesh, m) = model_of(e, p)?;
                let id = id.unwrap();
                if m.morph_names.is_empty() {
                    return Err(format!("{mesh} has no morph targets"));
                }
                let Some(ws) = p["weights"].as_object() else { return Err("weights must be an object {target: weight}".into()) };
                let mut set = vec![];
                for (k, v) in ws {
                    let targets = m.morph_targets(k);
                    if targets.is_empty() {
                        let hint = crate::settings::suggest(k, m.morph_names.iter().map(|s| s.as_str())).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
                        return Err(format!("{mesh} has no morph target '{k}'{hint}; it has: {}", m.morph_names.join(", ")));
                    }
                    let w = match v {
                        Value::Null => None,
                        _ => Some(v.as_f64().filter(|x| x.is_finite() && x.abs() <= 10.0).ok_or(format!("weight of '{k}' must be a number from -10 to 10, or null"))? as f32),
                    };
                    set.extend(targets.into_iter().map(|t| (t, w)));
                }
                // (an entity starts being animated in the next tick: make sure it is, so the weights have somewhere to go)
                if !e.anims.inst.contains_key(&id) {
                    e.anims.wanted.insert(id);
                    tick(e, 0.0);
                }
                if !e.anims.inst.contains_key(&id) {
                    return Err(format!("entity {id} is not animated (animated_vertex_budget reached?)"));
                }
                if p["clear"].as_bool() == Some(true) {
                    for t in 0..m.morph_names.len() {
                        e.anims.set_morph(id, t, None);
                    }
                }
                for (t, w) in set {
                    e.anims.set_morph(id, t, w);
                }
                Ok(json!({"id": id, "morph_weights": morph_json(&m, &e.anims.morph(id, &m))}))
            }),
        Tool::new("play_animation", "animation", "Play a clip on an entity with a glTF model (changing clip blends over 0.25 s). An empty clip stops and returns to the rest pose. Same as setting the entity's animation fields.")
            .param(int("id", "The entity.").req())
            .param(string("clip", "Clip name (list_animations), or \"\" to stop.").req())
            .param(num("speed", "Playback speed, 1 as authored; negative plays backwards.").range(-100.0, 100.0))
            .param(boolean("once", "Play once and hold the last pose (event animation_finished) instead of looping."))
            .returns("{id, clip, seconds}")
            .run(|e, p| {
                let (id, mesh, m) = model_of(e, p)?;
                let id = id.unwrap();
                let clip = p["clip"].as_str().unwrap_or("").to_string();
                if !clip.is_empty() && m.clip(&clip).is_none() {
                    let names: Vec<&str> = m.clips.iter().map(|c| c.name.as_str()).collect();
                    let hint = crate::settings::suggest(&clip, names.iter().copied()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
                    return Err(format!("{mesh} has no clip '{clip}'{hint}; it has: {}", if names.is_empty() { "none".into() } else { names.join(", ") }));
                }
                let mut c = e.scripts.ctx.borrow_mut();
                let x = c.entities.iter_mut().find(|x| x.id == id).ok_or(format!("no entity {id}"))?;
                x.animation = clip.clone();
                if let Some(s) = p["speed"].as_f64() {
                    x.animation_speed = s as f32;
                }
                if let Some(o) = p["once"].as_bool() {
                    x.animation_once = o;
                }
                Ok(json!({"id": id, "clip": clip, "seconds": m.clip(&clip).map(|i| m.clips[i].duration)}))
            }),
        Tool::new("animation_state", "animation", "What an animated entity is playing: clip, time in it, length, whether it finished or is blending.")
            .param(int("id", "The entity.").req())
            .returns("{clip, time, seconds, finished, blending, morph_weights?} or null when it has not been animated")
            .run(|e, p| {
                let (id, _, m) = model_of(e, p)?;
                Ok(e.anims.state(id.unwrap(), &m))
            }),
    ]
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A bar two metres tall with two bones: the top half bends 90 degrees about Z in the clip "bend".
    pub fn write_bar(dir: &std::path::Path) -> String {
        std::fs::create_dir_all(dir).unwrap();
        let mut bin: Vec<u8> = vec![];
        let put = |bin: &mut Vec<u8>, v: &[f32]| bin.extend(v.iter().flat_map(|x| x.to_le_bytes()));
        // 6 vertices: y = 0, 1, 2 at x = -0.1 and 0.1
        let pos = [-0.1, 0.0, 0.0, 0.1, 0.0, 0.0, -0.1, 1.0, 0.0, 0.1, 1.0, 0.0, -0.1, 2.0, 0.0, 0.1, 2.0, 0.0f32];
        put(&mut bin, &pos); // 0..72
        let joints: [u8; 24] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
        bin.extend(joints); // 72..96
        let w = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0f32];
        put(&mut bin, &w); // 96..192
        let idx: [u16; 12] = [0, 1, 3, 0, 3, 2, 2, 3, 5, 2, 5, 4];
        bin.extend(idx.iter().flat_map(|x| x.to_le_bytes())); // 192..216
        // inverse binds: identity for the root, translate(0,-1,0) for the child at y = 1
        let mut ib = Mat4::IDENTITY.to_cols_array().to_vec();
        ib.extend(Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0)).to_cols_array());
        put(&mut bin, &ib); // 216..344
        put(&mut bin, &[0.0, 1.0]); // times 344..352
        let q = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        put(&mut bin, &[0.0, 0.0, 0.0, 1.0, q.x, q.y, q.z, q.w]); // 352..384
        std::fs::write(dir.join("bar.bin"), &bin).unwrap();
        let gltf = json!({
            "asset": {"version": "2.0"},
            "scene": 0, "scenes": [{"nodes": [0, 2]}],
            "nodes": [
                {"name": "root", "children": [1]},
                {"name": "upper", "translation": [0.0, 1.0, 0.0]},
                {"name": "bar", "mesh": 0, "skin": 0}
            ],
            "skins": [{"joints": [0, 1], "inverseBindMatrices": 4}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2}, "indices": 3}]}],
            "animations": [{"name": "bend", "samplers": [{"input": 5, "output": 6}], "channels": [{"sampler": 0, "target": {"node": 1, "path": "rotation"}}]}],
            "buffers": [{"uri": "bar.bin", "byteLength": bin.len()}],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 72},
                {"buffer": 0, "byteOffset": 72, "byteLength": 24},
                {"buffer": 0, "byteOffset": 96, "byteLength": 96},
                {"buffer": 0, "byteOffset": 192, "byteLength": 24},
                {"buffer": 0, "byteOffset": 216, "byteLength": 128},
                {"buffer": 0, "byteOffset": 344, "byteLength": 8},
                {"buffer": 0, "byteOffset": 352, "byteLength": 32}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 6, "type": "VEC3", "min": [-0.1, 0.0, 0.0], "max": [0.1, 2.0, 0.0]},
                {"bufferView": 1, "componentType": 5121, "count": 6, "type": "VEC4"},
                {"bufferView": 2, "componentType": 5126, "count": 6, "type": "VEC4"},
                {"bufferView": 3, "componentType": 5123, "count": 12, "type": "SCALAR"},
                {"bufferView": 4, "componentType": 5126, "count": 2, "type": "MAT4"},
                {"bufferView": 5, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0.0], "max": [1.0]},
                {"bufferView": 6, "componentType": 5126, "count": 2, "type": "VEC4"}
            ]
        });
        let p = dir.join("bar.gltf");
        std::fs::write(&p, serde_json::to_string(&gltf).unwrap()).unwrap();
        p.to_string_lossy().to_string()
    }

    fn top(v: &[Vertex]) -> Vec3 {
        (Vec3::from(v[4].pos) + Vec3::from(v[5].pos)) * 0.5
    }

    #[test]
    fn a_two_bone_bar_bends() {
        let dir = std::env::temp_dir().join(format!("autbot_anim_{}", std::process::id()));
        let m = load(&write_bar(&dir)).unwrap();
        assert_eq!(m.clips.len(), 1);
        assert_eq!((m.clips[0].name.as_str(), m.clips[0].duration), ("bend", 1.0));
        let mut out = vec![];
        // rest pose: the bar stands straight
        m.skin(&m.pose(None, 0.0), &mut out);
        assert!((top(&out) - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-4, "{:?}", top(&out));
        // end of the clip: the top bends 90 degrees about the joint at y = 1, to (-1, 1, 0)
        m.skin(&m.pose(Some(0), 1.0), &mut out);
        assert!((top(&out) - Vec3::new(-1.0, 1.0, 0.0)).length() < 1e-4, "{:?}", top(&out));
        // the foot never moves
        assert!((Vec3::from(out[0].pos) - Vec3::new(-0.1, 0.0, 0.0)).length() < 1e-5);
        // half way: 45 degrees
        m.skin(&m.pose(Some(0), 0.5), &mut out);
        let a = std::f32::consts::FRAC_PI_4;
        assert!((top(&out) - Vec3::new(-a.sin(), 1.0 + a.cos(), 0.0)).length() < 1e-3, "{:?}", top(&out));
    }

    #[test]
    fn clips_loop_play_once_and_blend() {
        let dir = std::env::temp_dir().join(format!("autbot_anim2_{}", std::process::id()));
        let m = load(&write_bar(&dir)).unwrap();
        let mut a = Anims::default();
        let r = crate::renderer::MeshRange { first_index: 0, index_count: 12, base_vertex: 0, radius: 1.0 };
        a.add(1, "bar", r);
        assert!(!a.advance(1, &m, "bend", 1.0, false, 0.6));
        assert!(!a.advance(1, &m, "bend", 1.0, false, 0.6));
        assert!((a.state(1, &m)["time"].as_f64().unwrap() - 0.2).abs() < 1e-4, "loops");
        // once: reports the end one time and holds the last pose
        a.add(2, "bar", r);
        assert!(!a.advance(2, &m, "bend", 2.0, true, 0.3));
        assert!(a.advance(2, &m, "bend", 2.0, true, 0.3));
        assert!(!a.advance(2, &m, "bend", 2.0, true, 0.3));
        assert_eq!(a.state(2, &m)["finished"], true);
        // stopping blends back to rest over BLEND seconds
        a.advance(2, &m, "", 1.0, false, 0.01);
        assert_eq!(a.state(2, &m)["blending"], true);
        let (_, v) = a.skin(2, &m).unwrap();
        assert!(top(v).y < 1.2, "still mostly bent at the start of the blend: {:?}", top(v));
        a.advance(2, &m, "", 1.0, false, BLEND);
        let (_, v) = a.skin(2, &m).unwrap();
        assert!((top(v) - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-4, "back at rest: {:?}", top(v));
        // removed ranges are reused
        a.remove(1);
        assert!(a.take_free("bar").is_some() && a.take_free("bar").is_none());
    }

    /// A quad with two named morph targets ("raise" lifts vertex 2 by 1 m, "shift" moves every vertex 1 m along
    /// +X) and a clip "talk" that takes "raise" from 0 to 1 over a second. Default weights [0, 0.25].
    pub fn write_morph_quad(dir: &std::path::Path) -> String {
        std::fs::create_dir_all(dir).unwrap();
        let mut bin: Vec<u8> = vec![];
        let put = |bin: &mut Vec<u8>, v: &[f32]| bin.extend(v.iter().flat_map(|x| x.to_le_bytes()));
        put(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0]); // positions 0..48
        put(&mut bin, &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]); // normals 48..96
        put(&mut bin, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0]); // raise 96..144
        put(&mut bin, &[1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0]); // shift 144..192
        bin.extend([0u16, 1, 2, 0, 2, 3].iter().flat_map(|x| x.to_le_bytes())); // 192..204
        put(&mut bin, &[0.0]); // pad to 208
        put(&mut bin, &[0.0, 1.0]); // times 208..216
        put(&mut bin, &[0.0, 0.25, 1.0, 0.25]); // weights per key 216..232
        std::fs::write(dir.join("quad.bin"), &bin).unwrap();
        let view = |o: usize, l: usize| json!({"buffer": 0, "byteOffset": o, "byteLength": l});
        let gltf = json!({
            "asset": {"version": "2.0"},
            "scene": 0, "scenes": [{"nodes": [0]}],
            "nodes": [{"name": "face", "mesh": 0}],
            "meshes": [{
                "primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 4, "targets": [{"POSITION": 2}, {"POSITION": 3}]}],
                "weights": [0.0, 0.25],
                "extras": {"targetNames": ["raise", "shift"]}
            }],
            "animations": [{"name": "talk", "samplers": [{"input": 5, "output": 6}], "channels": [{"sampler": 0, "target": {"node": 0, "path": "weights"}}]}],
            "buffers": [{"uri": "quad.bin", "byteLength": bin.len()}],
            "bufferViews": [view(0, 48), view(48, 48), view(96, 48), view(144, 48), view(192, 12), view(208, 8), view(216, 16)],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]},
                {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3"},
                {"bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0.0, 0.0, 0.0], "max": [0.0, 1.0, 0.0]},
                {"bufferView": 3, "componentType": 5126, "count": 4, "type": "VEC3", "min": [1.0, 0.0, 0.0], "max": [1.0, 0.0, 0.0]},
                {"bufferView": 4, "componentType": 5123, "count": 6, "type": "SCALAR"},
                {"bufferView": 5, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0.0], "max": [1.0]},
                {"bufferView": 6, "componentType": 5126, "count": 4, "type": "SCALAR"}
            ]
        });
        let p = dir.join("quad.gltf");
        std::fs::write(&p, serde_json::to_string(&gltf).unwrap()).unwrap();
        p.to_string_lossy().to_string()
    }

    #[test]
    fn morph_targets_load_play_and_can_be_set() {
        let dir = std::env::temp_dir().join(format!("autbot_morph_{}", std::process::id()));
        let m = load(&write_morph_quad(&dir)).unwrap();
        assert_eq!(m.morph_names, vec!["raise", "shift"]);
        assert_eq!(m.morph_targets("shift"), vec![1]);
        assert_eq!(m.morph_targets("0"), vec![0]);
        assert!(m.morph_targets("frown").is_empty());
        assert_eq!(m.morph_weights(None, 0.0), vec![0.0, 0.25]);
        let w = m.morph_weights(Some(0), 0.5);
        assert!((w[0] - 0.5).abs() < 1e-6 && (w[1] - 0.25).abs() < 1e-6, "{w:?}");
        // default weights: everything 0.25 m along +X
        let mut out = vec![];
        m.skin(&m.pose(None, 0.0), &mut out);
        assert!(Vec3::from(out[0].pos).abs_diff_eq(Vec3::new(0.25, 0.0, 0.0), 1e-5), "{:?}", out[0].pos);
        // the clip's end: vertex 2 lifted a metre
        let mut a = Anims::default();
        a.add(1, "quad", crate::renderer::MeshRange { first_index: 0, index_count: 6, base_vertex: 0, radius: 1.0 });
        a.advance(1, &m, "talk", 1.0, true, 1.0);
        let (_, v) = a.skin(1, &m).unwrap();
        assert!(Vec3::from(v[2].pos).abs_diff_eq(Vec3::new(1.25, 2.0, 0.0), 1e-5), "{:?}", v[2].pos);
        // set by hand: overrides the clip until given back
        a.set_morph(1, 0, Some(0.0));
        a.set_morph(1, 1, Some(1.0));
        assert_eq!(a.morph(1, &m), vec![0.0, 1.0]);
        let (_, v) = a.skin(1, &m).unwrap();
        assert!(Vec3::from(v[2].pos).abs_diff_eq(Vec3::new(2.0, 1.0, 0.0), 1e-5), "{:?}", v[2].pos);
        a.set_morph(1, 0, None);
        assert_eq!(a.morph(1, &m), vec![1.0, 1.0]);
        assert_eq!(a.state(1, &m)["morph_weights"], json!({"raise": 1.0, "shift": 1.0}));
        // and the GPU source carries them
        let src = m.gpu_source();
        assert_eq!((src.targets, src.morphs.len(), src.morph_ofs.len()), (2, 5, 5));
    }

    /// A made-up model: a chain of `bones` nodes (each a child of the last, moved and turned a little), `n`
    /// vertices scattered round them with four random weights each and random normals, and a pose with turns,
    /// moves and non-uniform scales. Deterministic from `seed`.
    pub fn random_model(n: usize, bones: usize, seed: u64) -> (Model, Vec<Trs>) {
        let mut st = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let mut rnd = move || {
            st = st.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((st >> 33) as f32) / (1u64 << 31) as f32
        };
        let parents: Vec<Option<usize>> = (0..bones).map(|i| if i == 0 { None } else { Some(i - 1) }).collect();
        let rest_pose: Vec<Trs> = (0..bones).map(|i| Trs { t: Vec3::new(0.0, if i == 0 { 0.0 } else { 0.3 }, 0.0), r: Quat::IDENTITY, s: Vec3::ONE }).collect();
        let mut world = vec![Mat4::IDENTITY; bones];
        for i in 0..bones {
            world[i] = parents[i].map_or(Mat4::IDENTITY, |p| world[p]) * rest_pose[i].mat();
        }
        let bone_list: Vec<(usize, Mat4)> = (0..bones).map(|i| (i, world[i].inverse())).collect();
        let mut rest = Mesh::default();
        let mut influences = vec![];
        for _ in 0..n {
            let p = Vec3::new(rnd() - 0.5, rnd() * 0.3 * bones as f32, rnd() - 0.5);
            let nn = Vec3::new(rnd() - 0.5, rnd() - 0.5, rnd() - 0.5).normalize_or(Vec3::Y);
            rest.vert(p, nn, Vec3::new(rnd(), rnd(), rnd()), 0.3, [rnd(), rnd()], MAT_SOLID, 0.7);
            let mut w = [rnd(), rnd(), rnd() * 0.5, if rnd() < 0.5 { 0.0 } else { rnd() * 0.2 }];
            let t: f32 = w.iter().sum();
            w.iter_mut().for_each(|x| *x /= t);
            let b = [0, 1, 2, 3].map(|_| ((rnd() * bones as f32) as usize).min(bones - 1) as u16);
            influences.push(Influence { bones: b, weights: w });
        }
        for k in 0..n as u32 / 3 {
            rest.tri(k * 3, k * 3 + 1, k * 3 + 2);
        }
        let reach = rest.vertices.iter().map(|v| Vec3::from(v.pos).length()).fold(0.0, f32::max);
        // three morph targets moving about a third of the vertices each
        let mut morphs = vec![];
        for v in 0..n as u32 {
            for t in 0..3 {
                if rnd() < 0.33 {
                    morphs.push(Morph { vertex: v, target: t, dp: [rnd() - 0.5, rnd() - 0.5, rnd() - 0.5], dn: [rnd() - 0.5, rnd() - 0.5, rnd() - 0.5] });
                }
            }
        }
        let morph_ofs = morph_offsets(&mut morphs, n);
        let order: Vec<usize> = (0..bones).collect();
        let pose: Vec<Trs> = (0..bones)
            .map(|i| Trs {
                t: rest_pose[i].t + Vec3::new(rnd() - 0.5, rnd() - 0.5, rnd() - 0.5) * 0.1,
                r: Quat::from_euler(glam::EulerRot::XYZ, rnd() - 0.5, rnd() - 0.5, rnd() - 0.5),
                s: Vec3::new(0.8 + rnd() * 0.4, 0.8 + rnd() * 0.4, 0.8 + rnd() * 0.4),
            })
            .collect();
        let morph_names = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        (Model { rest, influences, bones: bone_list, parents, order, rest_pose, clips: vec![], reach, morph_names, morph_default: vec![0.5, 0.0, 0.2], morphs, morph_ofs, names: vec![String::new(); bones], twists: vec![], prims: vec![] }, pose)
    }

    #[test]
    fn palettes_are_world_times_inverse_bind() {
        let dir = std::env::temp_dir().join(format!("autbot_anim3_{}", std::process::id()));
        let m = load(&write_bar(&dir)).unwrap();
        // two joints and the mesh node's own bone (for vertices without weights)
        assert_eq!(m.bone_count(), 3);
        let mut pal = vec![];
        // at rest every bone's palette matrix is the identity: vertices stay where they were bound
        m.palette(&m.pose(None, 0.0), &mut pal);
        for x in &pal {
            assert!(x.abs_diff_eq(Mat4::IDENTITY, 1e-5), "{x:?}");
        }
        // bent: the upper bone turns 90 degrees about Z round the joint at y = 1
        m.palette(&m.pose(Some(0), 1.0), &mut pal);
        let upper = pal.iter().find(|x| !x.abs_diff_eq(Mat4::IDENTITY, 1e-5)).expect("a moved bone");
        let want = Mat4::from_translation(Vec3::Y) * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2) * Mat4::from_translation(-Vec3::Y);
        assert!(upper.abs_diff_eq(want, 1e-5), "{upper:?}");
        assert!(upper.transform_point3(Vec3::new(0.0, 2.0, 0.0)).abs_diff_eq(Vec3::new(-1.0, 1.0, 0.0), 1e-5));
        // a short pose (fewer transforms than nodes) uses the rest pose for the others
        m.palette(&[], &mut pal);
        assert_eq!(pal.len(), 3);
        // the made-up chain: each palette matrix is the product down the chain times the inverse bind
        let (rm, pose) = random_model(10, 5, 7);
        rm.palette(&pose, &mut pal);
        let mut w = Mat4::IDENTITY;
        for (i, x) in pal.iter().enumerate() {
            w *= pose[i].mat();
            assert!(x.abs_diff_eq(w * rm.bones[i].1, 1e-4), "bone {i}");
        }
    }

    #[test]
    fn cpu_skinning_keeps_vertex_fields_and_turns_normals_properly() {
        let (m, pose) = random_model(200, 6, 3);
        let mut out = vec![];
        m.skin(&pose, &mut out);
        for (a, b) in out.iter().zip(&m.rest.vertices) {
            assert_eq!((a.color, a.uv, a.flags, a.normal >> 24), (b.color, b.uv, b.flags, b.normal >> 24));
        }
        // a non-uniform scale: a normal of the plane x = y stays perpendicular to it
        let m2 = Mat4::from_scale(Vec3::new(2.0, 1.0, 1.0));
        let n = skin_normal(&m2, Vec3::new(1.0, -1.0, 0.0).normalize());
        let tangent = m2.transform_vector3(Vec3::new(1.0, 1.0, 0.0));
        assert!(n.dot(tangent).abs() < 1e-5 && (n.length() - 1.0).abs() < 1e-5, "{n:?}");
        // a mirror keeps the normal facing outwards
        let n = skin_normal(&Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)), Vec3::X);
        assert!(n.abs_diff_eq(-Vec3::X, 1e-6), "{n:?}");
    }

    #[test]
    fn gpu_source_packs_bones_and_weights() {
        let v = crate::skin::SrcVert::new([1.0, 2.0, 3.0], 0xAB12_3456, [1, 2, 300, 65535], [0.5, 0.25, 0.25, 0.0]);
        assert_eq!(v.bones, [1 | 2 << 16, 300 | 65535 << 16]);
        assert_eq!(v.weights[0], 32768 | 16384 << 16);
        assert_eq!(v.weights[1], 16384);
        assert_eq!(v.normal, 0xAB12_3456);
        assert_eq!(std::mem::size_of::<crate::skin::SrcVert>(), 32);
        let (m, _) = random_model(50, 4, 1);
        let src = m.gpu_source();
        assert_eq!((src.verts.len(), src.morph_ofs.len(), src.targets), (50, 51, 3));
        assert_eq!(*src.morph_ofs.last().unwrap() as usize, src.morphs.len());
    }

    #[test]
    fn far_and_unseen_entities_are_posed_less_often() {
        assert_eq!(lod_every(None, 60.0), 1, "not drawn yet: every frame");
        assert_eq!(lod_every(Some((false, 10.0)), 60.0), 1, "near: every frame even out of view");
        assert_eq!(lod_every(Some((true, 59.0)), 60.0), 1);
        assert_eq!(lod_every(Some((true, 61.0)), 60.0), 2);
        assert_eq!(lod_every(Some((true, 200.0)), 60.0), 4);
        assert_eq!(lod_every(Some((true, 500.0)), 60.0), 8);
        assert_eq!(lod_every(Some((false, 500.0)), 60.0), 16);
        assert_eq!(lod_every(Some((false, 500.0)), 0.0), 1, "0 turns it off");
    }

    /// The compute shader skins like the CPU: several models and instances in one dispatch, written into
    /// ranges of a shared vertex buffer with other meshes around them. Needs a GPU (lavapipe will do):
    /// VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json cargo test --release --bin autbot gpu_skinning_matches_cpu -- --ignored
    #[test]
    #[ignore]
    fn gpu_skinning_matches_cpu() {
        use wgpu::util::DeviceExt;
        let _gpu = crate::robust::gpu_test();
        let instance = crate::robust::gpu_instance();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: None, force_fallback_adapter: false, apply_limit_buckets: false })).expect("adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: None,
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .expect("device");
        let dir = std::env::temp_dir().join(format!("autbot_anim_gpu_{}", std::process::id()));
        let bar = load(&write_bar(&dir)).unwrap();
        let bar_pose = bar.pose(Some(0), 0.7);
        let mut models: Vec<(String, Model, Vec<Trs>)> = vec![("bar".into(), bar, bar_pose)];
        for (k, (n, b)) in [(1000usize, 20usize), (64, 3), (65, 40), (5000, 60)].into_iter().enumerate() {
            let (m, p) = random_model(n, b, k as u64 + 11);
            models.push((format!("random{k}"), m, p));
        }
        // a real character too, when one has been downloaded for testing
        if let Ok(m) = load("/tmp/models/CesiumMan.glb") {
            let p = m.pose(Some(0), 0.9);
            models.push(("cesium".into(), m, p));
        }
        // the buffer: a filler mesh, then three instances of each model (each in its own pose) with filler between
        let mut all: Vec<Vertex> = vec![];
        let filler = |all: &mut Vec<Vertex>, n: usize| all.extend((0..n).map(|i| Vertex { pos: [i as f32, 0.0, 0.0], normal: 7, color: 9, uv: [0.5, 0.5], flags: 3 }));
        filler(&mut all, 37);
        let mut skinner = crate::skin::Skinner::new(&device);
        let mut want: Vec<(usize, Vec<Vertex>)> = vec![];
        let mut id = 1;
        for (name, m, pose) in &models {
            for copy in 0..3 {
                let base = all.len();
                all.extend_from_slice(&m.rest.vertices);
                filler(&mut all, 5 + copy);
                // each copy in a different pose: the pose blended towards rest
                let p = Model::blend(pose, &m.pose(None, 0.0), copy as f32 * 0.3);
                let mut pal = vec![];
                m.palette(&p, &mut pal);
                let morph: Vec<f32> = (0..m.morph_names.len()).map(|t| (copy as f32 * 0.4 + t as f32 * 0.3).sin()).collect();
                let range = crate::renderer::MeshRange { first_index: id * 1000, index_count: 0, base_vertex: base as i32, radius: f32::INFINITY };
                skinner.register(id, name, m.bone_count() as u32, || m.gpu_source(), range);
                skinner.set_palette(id, &pal);
                skinner.set_morph(id, &morph);
                let mut out = vec![];
                m.skin_palette(&pal, &morph, &mut out);
                // the third copy of each model wears cloth: offsets of 7 particles mapped onto its vertices
                if copy == 2 {
                    let map: Vec<[u32; 2]> = (0..m.rest.vertices.len() as u32).map(|k| if k % 5 == 4 { [crate::cloth::sim::NONE, 0] } else { [(k % 7) | ((k + 1) % 7) << 16, ((k + 3) % 7) | if k % 5 == 3 { 200 << 16 | 120 << 24 } else { 100 << 16 | 80 << 24 }] }).collect();
                    let off: Vec<[f32; 8]> = (0..7).map(|p| [0.01 * p as f32, -0.02, 0.005 * p as f32, 0.0, 0.0, 0.1 * p as f32 - 0.3, 0.0, 0.0]).collect();
                    skinner.set_cloth(id, name, || map.clone(), Some(&off));
                    for (k, v) in out.iter_mut().enumerate() {
                        if let Some((dp, dn)) = crate::cloth::sim::vertex_offset(map[k], &off) {
                            v.pos = (Vec3::from(v.pos) + dp).to_array();
                            let n = unpack_snorm(v.normal) + dn;
                            if n.length_squared() > 1e-8 {
                                v.normal = pack_snorm(n.normalize()) | (v.normal & 0xff00_0000);
                            }
                        }
                    }
                }
                want.push((base, out));
                id += 1;
            }
        }
        let expect_all = all.clone();
        let vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&all), usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC });
        let read = |vbuf: &wgpu::Buffer| -> Vec<Vertex> {
            let rb = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: vbuf.size(), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
            let mut enc = device.create_command_encoder(&Default::default());
            enc.copy_buffer_to_buffer(vbuf, 0, &rb, 0, vbuf.size());
            queue.submit(Some(enc.finish()));
            rb.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            let v: Vec<Vertex> = bytemuck::cast_slice(&rb.slice(..).get_mapped_range().expect("map")).to_vec();
            v
        };
        let mut enc = device.create_command_encoder(&Default::default());
        skinner.dispatch(&device, &queue, &mut enc, &vbuf, 1);
        queue.submit(Some(enc.finish()));
        assert_eq!(skinner.last_jobs, models.len() * 3);
        assert_eq!(skinner.last_ranges.len(), skinner.last_jobs, "every skinned range is reported for its ray tracing BLAS");
        let got = read(&vbuf);
        let check = |got: &[Vertex]| {
            let mut worst = 0.0f32;
            for (base, out) in &want {
                for (k, w) in out.iter().enumerate() {
                    let g = &got[base + k];
                    let d = (Vec3::from(g.pos) - Vec3::from(w.pos)).abs().max_element();
                    worst = worst.max(d);
                    assert!(d < 1e-3, "vertex {k} of the range at {base}: gpu {:?} cpu {:?}", g.pos, w.pos);
                    let dn = (unpack_snorm(g.normal) - unpack_snorm(w.normal)).abs().max_element();
                    assert!(dn <= 2.5 / 127.0, "normal {k} of the range at {base}: gpu {:08x} cpu {:08x}", g.normal, w.normal);
                    assert_eq!((g.color, g.uv, g.flags, g.normal >> 24), (w.color, w.uv, w.flags, w.normal >> 24), "other fields kept");
                }
            }
            // the filler around them is untouched
            let mut inside = vec![false; got.len()];
            for (base, out) in &want {
                inside[*base..base + out.len()].iter_mut().for_each(|x| *x = true);
            }
            for (k, g) in got.iter().enumerate().filter(|(k, _)| !inside[*k]) {
                assert_eq!(bytemuck::bytes_of(g), bytemuck::bytes_of(&expect_all[k]), "filler vertex {k} changed");
            }
            worst
        };
        let worst = check(&got);
        eprintln!("{} entities, {} vertices: largest difference {worst:e} m", skinner.last_jobs, skinner.last_vertices);
        // nothing new: no work. A rebuilt vertex buffer (new generation): every entity again, from its last palette.
        let mut enc = device.create_command_encoder(&Default::default());
        skinner.dispatch(&device, &queue, &mut enc, &vbuf, 1);
        assert_eq!(skinner.last_jobs, 0);
        let vbuf2 = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&expect_all), usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC });
        skinner.dispatch(&device, &queue, &mut enc, &vbuf2, 2);
        queue.submit(Some(enc.finish()));
        assert_eq!(skinner.last_jobs, models.len() * 3);
        check(&read(&vbuf2));
        // a vertex buffer larger than one binding may be: the same through several windows
        skinner.max_bytes = 400 << 10;
        assert!(vbuf.size() > skinner.max_bytes);
        let vbuf3 = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&expect_all), usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC });
        let mut enc = device.create_command_encoder(&Default::default());
        skinner.dispatch(&device, &queue, &mut enc, &vbuf3, 3);
        queue.submit(Some(enc.finish()));
        assert_eq!(skinner.last_jobs, models.len() * 3);
        check(&read(&vbuf3));
    }

    /// CPU time of one animation frame for 200 characters: CPU skinning (the old path and today's fallback)
    /// against pose plus bone palette only (what the CPU does with GPU skinning).
    /// MODEL=/tmp/models/CesiumMan.glb cargo test --release --bin autbot anim_cpu_cost -- --ignored --nocapture
    #[test]
    #[ignore]
    fn anim_cpu_cost() {
        let path = std::env::var("MODEL").unwrap_or("/tmp/models/CesiumMan.glb".into());
        let m = load(&path).expect("model");
        let (n, frames) = (200, 30);
        let mut out = vec![];
        let mut pal = vec![];
        let t = std::time::Instant::now();
        for f in 0..frames {
            for i in 0..n {
                let pose = m.pose(Some(0), (f * n + i) as f32 * 0.01);
                m.skin(&pose, &mut out);
            }
        }
        let cpu = t.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        let t = std::time::Instant::now();
        for f in 0..frames {
            for i in 0..n {
                let pose = m.pose(Some(0), (f * n + i) as f32 * 0.01);
                m.palette(&pose, &mut pal);
            }
        }
        let gpu = t.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        eprintln!("{path}: {} vertices, {} bones; {n} instances: CPU skinning {cpu:.2} ms/frame, pose + palette {gpu:.3} ms/frame", m.rest.vertices.len(), m.bone_count());
    }
}
