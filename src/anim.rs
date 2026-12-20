//! Skeletal and node animation for glTF models.
//!
//! A model is loaded once: its vertices in bind space, the bones that move them (a skin's joints, or
//! for parts without a skin the node they hang from) and its clips. Each animated entity gets its own
//! copy of the vertices on the GPU, which is skinned on the CPU every frame it is drawn. Changing
//! clip blends from the old pose over a quarter of a second.

use crate::treegen::{pack_snorm, Mesh, Vertex, MAT_SOLID};
use glam::{Mat4, Quat, Vec3};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// Seconds a change of clip takes to blend.
pub const BLEND: f32 = 0.25;
/// Most vertices all animated entities may have together (CPU skinning every frame).
pub const MAX_ANIMATED_VERTICES: usize = 400_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trs {
    pub t: Vec3,
    pub r: Quat,
    pub s: Vec3,
}

impl Trs {
    fn mat(&self) -> Mat4 {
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
}

#[derive(Clone, Debug)]
struct Channel {
    node: usize,
    path: Path,
    step: bool,
    times: Vec<f32>,
    /// xyz for T and S, xyzw for R
    values: Vec<[f32; 4]>,
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub name: String,
    pub duration: f32,
    channels: Vec<Channel>,
}

#[derive(Clone, Debug)]
struct Influence {
    bones: [u16; 4],
    weights: [f32; 4],
}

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
    /// glTF node names ("" for unnamed nodes), one per node (see animgraph for name lookup)
    pub names: Vec<String>,
}

impl Channel {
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

impl Model {
    pub fn clip(&self, name: &str) -> Option<usize> {
        self.clips.iter().position(|c| c.name == name)
    }

    pub fn clips_json(&self) -> Value {
        Value::Array(self.clips.iter().map(|c| json!({"name": c.name, "seconds": c.duration})).collect())
    }

    /// Local transforms of every node at time `t` of a clip (None: the rest pose).
    pub fn pose(&self, clip: Option<usize>, t: f32) -> Vec<Trs> {
        let mut p = self.rest_pose.clone();
        if let Some(c) = clip.and_then(|c| self.clips.get(c)) {
            for ch in &c.channels {
                let v = ch.sample(t);
                let n = &mut p[ch.node];
                match ch.path {
                    Path::T => n.t = Vec3::new(v[0], v[1], v[2]),
                    Path::R => n.r = Quat::from_array(v).normalize(),
                    Path::S => n.s = Vec3::new(v[0], v[1], v[2]),
                }
            }
        }
        p
    }

    pub fn blend(a: &[Trs], b: &[Trs], w: f32) -> Vec<Trs> {
        a.iter().zip(b).map(|(x, y)| x.lerp(y, w)).collect()
    }

    /// The vertices moved by a pose.
    pub fn skin(&self, pose: &[Trs], out: &mut Vec<Vertex>) {
        let mut world = vec![Mat4::IDENTITY; pose.len()];
        for &n in &self.order {
            let local = pose[n].mat();
            world[n] = match self.parents[n] {
                Some(p) => world[p] * local,
                None => local,
            };
        }
        let mats: Vec<Mat4> = self.bones.iter().map(|(n, ib)| world[*n] * *ib).collect();
        out.clear();
        out.extend_from_slice(&self.rest.vertices);
        for (v, inf) in out.iter_mut().zip(&self.influences) {
            let mut m = Mat4::ZERO;
            for k in 0..4 {
                if inf.weights[k] > 0.0 {
                    m += mats[inf.bones[k] as usize] * inf.weights[k];
                }
            }
            let p = m.transform_point3(Vec3::from(v.pos));
            let n0 = unpack_snorm(v.normal);
            let n = m.transform_vector3(n0).normalize_or(Vec3::Y);
            v.pos = p.to_array();
            v.normal = pack_snorm(n) | (v.normal & 0xff00_0000);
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
            for ch in &c.channels {
                let v = ch.sample(t);
                let Some(n) = out.get_mut(ch.node) else { continue };
                match ch.path {
                    Path::T => n.t = Vec3::new(v[0], v[1], v[2]),
                    Path::R => n.r = Quat::from_array(v).normalize(),
                    Path::S => n.s = Vec3::new(v[0], v[1], v[2]),
                }
            }
        }
    }
    /// The local transform of one node at time `t` of a clip (the rest pose where the clip does not move it).
    pub fn sample_node(&self, clip: usize, node: usize, t: f32) -> Trs {
        let mut n = self.rest_pose.get(node).copied().unwrap_or(Trs { t: Vec3::ZERO, r: Quat::IDENTITY, s: Vec3::ONE });
        if let Some(c) = self.clips.get(clip) {
            for ch in c.channels.iter().filter(|ch| ch.node == node) {
                let v = ch.sample(t);
                match ch.path {
                    Path::T => n.t = Vec3::new(v[0], v[1], v[2]),
                    Path::R => n.r = Quat::from_array(v).normalize(),
                    Path::S => n.s = Vec3::new(v[0], v[1], v[2]),
                }
            }
        }
        n
    }
    /// Whether any clip moves (translates) this node.
    pub fn translated(&self, node: usize) -> bool {
        self.clips.iter().any(|c| c.channels.iter().any(|ch| ch.node == node && ch.path == Path::T))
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

fn unpack_snorm(n: u32) -> Vec3 {
    let f = |x: u32| ((x & 0xff) as u8 as i8) as f32 / 127.0;
    Vec3::new(f(n), f(n >> 8), f(n >> 16))
}

/// Load a glTF/GLB for animation. Errors if it has no clips.
pub fn load(path: &str) -> anyhow::Result<Model> {
    crate::scene::check_gltf_path(path)?;
    let (doc, buffers, images) = gltf::import(path)?;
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
            Trs { t: Vec3::from(t), r: Quat::from_array(r).normalize(), s: Vec3::from(s) }
        })
        .collect();

    let mut rest = Mesh::default();
    let mut influences = vec![];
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
            if rest.vertices.len() + positions.len() > MAX_ANIMATED_VERTICES {
                anyhow::bail!("an animated model may have at most {MAX_ANIMATED_VERTICES} vertices");
            }
            let normals: Option<Vec<[f32; 3]>> = reader.read_normals().map(|n| n.collect());
            let cols = crate::scene::vertex_colors(&prim, &buffers, &images, positions.len());
            let js: Option<Vec<[u16; 4]>> = reader.read_joints(0).map(|j| j.into_u16().collect());
            let ws: Option<Vec<[f32; 4]>> = reader.read_weights(0).map(|w| w.into_f32().collect());
            let start = rest.vertices.len() as u32;
            let own = bone(node.index(), Mat4::IDENTITY, &mut bones);
            for (i, p) in positions.iter().enumerate() {
                let n = normals.as_ref().and_then(|n| n.get(i)).copied().unwrap_or([0.0, 1.0, 0.0]);
                rest.vert(Vec3::from(*p), Vec3::from(n), cols[i], 0.0, [0.0, 0.0], MAT_SOLID, 1.0);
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
                _ => continue,
            };
            let r = ch.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let Some(times) = r.read_inputs() else { continue };
            let times: Vec<f32> = times.collect();
            let Some(out) = r.read_outputs() else { continue };
            use gltf::animation::util::ReadOutputs;
            let mut values: Vec<[f32; 4]> = match out {
                ReadOutputs::Translations(it) | ReadOutputs::Scales(it) => it.map(|v| [v[0], v[1], v[2], 0.0]).collect(),
                ReadOutputs::Rotations(it) => it.into_f32().collect(),
                _ => continue,
            };
            let interp = ch.sampler().interpolation();
            // cubic splines store in-tangent, value, out-tangent: keep the values
            if interp == gltf::animation::Interpolation::CubicSpline && values.len() == times.len() * 3 {
                values = values.chunks(3).map(|c| c[1]).collect();
            }
            if times.is_empty() || values.len() < times.len() || times.iter().any(|t| !t.is_finite()) {
                continue;
            }
            duration = duration.max(*times.last().unwrap());
            channels.push(Channel { node: ch.target().node().index(), path, step: interp == gltf::animation::Interpolation::Step, times, values });
        }
        let name = a.name().map(|s| s.to_string()).filter(|s| !s.is_empty()).unwrap_or(format!("clip{ai}"));
        clips.push(Clip { name, duration, channels });
    }
    let names = nodes.iter().map(|n| n.name().unwrap_or("").to_string()).collect();
    Ok(Model { rest, influences, bones, parents, order, rest_pose, clips, names })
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
    /// The local pose of every node this frame. Written by `advance` (plain clip) or by the
    /// animation graph (`animgraph::GraphInst::update`); post-process steps (IK) may change it after
    /// that; skinning reads it.
    pub pose: Vec<Trs>,
    /// The animation graph driving this entity (the entity field `anim_graph`), if it has one.
    pub graph: Option<Box<crate::animgraph::GraphInst>>,
    /// The `anim_graph` value the graph was built from (rebuilt when the entity's field changes).
    pub graph_src: Value,
}

/// Every animated entity and the models they use.
#[derive(Default)]
pub struct Anims {
    pub models: HashMap<String, Result<Arc<Model>, String>>,
    pub inst: HashMap<u32, Inst>,
    /// GPU vertex ranges of removed entities, kept for the next entity of the same model
    free: HashMap<String, Vec<crate::renderer::MeshRange>>,
    scratch: Vec<Vertex>,
    /// named animation graphs and graphs made ready for models (see animgraph)
    pub library: crate::animgraph::Library,
}

impl Anims {
    pub fn model(&mut self, path: &str) -> Result<Arc<Model>, String> {
        self.models.entry(path.to_string()).or_insert_with(|| load(path).map(Arc::new).map_err(|e| e.to_string())).clone()
    }

    pub fn vertices(&self) -> usize {
        self.inst.values().filter_map(|i| self.models.get(&i.mesh).and_then(|m| m.as_ref().ok())).map(|m| m.rest.vertices.len()).sum()
    }

    pub fn take_free(&mut self, mesh: &str) -> Option<crate::renderer::MeshRange> {
        self.free.get_mut(mesh).and_then(|v| v.pop())
    }

    pub fn add(&mut self, id: u32, mesh: &str, range: crate::renderer::MeshRange) {
        self.inst.insert(id, Inst { mesh: mesh.to_string(), range, clip: None, time: 0.0, from: None, finished: false, pose: vec![], graph: None, graph_src: Value::Null });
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

    pub fn remove(&mut self, id: u32) {
        if let Some(i) = self.inst.remove(&id) {
            self.free.entry(i.mesh).or_default().push(i.range);
        }
    }

    /// Follow the entity's `animation` field: start, change (with a blend) or advance its clip.
    /// Returns true once when a clip that does not loop reaches its end.
    pub fn advance(&mut self, id: u32, model: &Model, clip: &str, speed: f32, once: bool, dt: f32) -> bool {
        let Some(i) = self.inst.get_mut(&id) else { return false };
        let done = Self::advance_clip(i, model, clip, speed, once, dt);
        // the pose: the clip, blended from the one before
        let pose = model.pose(i.clip, i.time);
        i.pose = match i.from {
            Some((c, t, w)) => Model::blend(&pose, &model.pose(c, t), w.clamp(0.0, 1.0)),
            None => pose,
        };
        done
    }

    fn advance_clip(i: &mut Inst, model: &Model, clip: &str, speed: f32, once: bool, dt: f32) -> bool {
        let want = model.clip(clip);
        if want != i.clip {
            i.from = Some((i.clip, i.time, 1.0));
            i.clip = want;
            i.time = 0.0;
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

    /// Skin one entity's vertices for its current pose.
    pub fn skin(&mut self, id: u32, model: &Model) -> Option<(crate::renderer::MeshRange, &[Vertex])> {
        let i = self.inst.get(&id)?;
        if i.pose.len() == model.rest_pose.len() {
            model.skin(&i.pose, &mut self.scratch);
        } else {
            model.skin(&model.rest_pose, &mut self.scratch);
        }
        Some((i.range, &self.scratch))
    }

    pub fn state(&self, id: u32, model: &Model) -> Value {
        match self.inst.get(&id) {
            Some(i) => json!({
                "clip": i.clip.and_then(|c| model.clips.get(c)).map(|c| c.name.clone()),
                "time": i.time,
                "seconds": i.clip.and_then(|c| model.clips.get(c)).map(|c| c.duration),
                "finished": i.finished,
                "blending": i.from.is_some(),
            }),
            None => Value::Null,
        }
    }
}

fn is_model(mesh: &str) -> bool {
    // (asked of every entity every frame: no copy of the name is made for it)
    let b = mesh.as_bytes();
    let ends = |suffix: &[u8]| b.len() >= suffix.len() && b[b.len() - suffix.len()..].eq_ignore_ascii_case(suffix);
    ends(b".gltf") || ends(b".glb")
}

/// Every frame: advance the clips of animated entities and upload their skinned vertices.
pub fn tick(e: &mut crate::engine::Engine, dt: f32) {
    let inst = &e.anims.inst;
    let list: Vec<(u32, String, String, f32, bool, crate::animgraph::Fields)> = e
        .scripts
        .ctx
        .borrow()
        .entities
        .iter()
        .filter(|x| is_model(&x.mesh) && (!x.animation.is_empty() || !x.anim_graph.is_null() || inst.contains_key(&x.id)))
        .map(|x| (x.id, x.mesh.clone(), x.animation.clone(), x.animation_speed, x.animation_once, crate::animgraph::Fields::of(x, inst.get(&x.id))))
        .collect();
    // entities that went away, or changed model, give their vertices back
    let gone: Vec<u32> = e.anims.inst.iter().filter(|(id, i)| !list.iter().any(|l| l.0 == **id && l.1 == i.mesh)).map(|(id, _)| *id).collect();
    for id in gone {
        e.anims.remove(id);
    }
    let mut finished = vec![];
    let mut graphs = crate::animgraph::FrameOut::default();
    for (id, mesh, clip, speed, once, fields) in list {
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
            if e.anims.vertices() + model.rest.vertices.len() > MAX_ANIMATED_VERTICES {
                continue;
            }
            let range = match e.anims.take_free(&mesh) {
                Some(r) => r,
                None => e.renderer.add_entity_mesh(&format!("{mesh}#anim{id}"), &model.rest),
            };
            e.anims.add(id, &mesh, range);
        }
        // the pose: the entity's animation graph, or else its plain clip
        if !crate::animgraph::drive(e, id, &mesh, &model, fields, dt, &mut graphs) {
            if !clip.is_empty() && model.clip(&clip).is_none() && first {
                e.console.print(format!("{mesh} has no clip '{clip}' (list_animations)"));
            }
            if e.anims.advance(id, &model, &clip, speed, once, dt) {
                finished.push(json!({"id": id, "clip": clip}));
            }
        }
        // (pose post-processing such as IK goes here: it reads and changes e.anims.inst[&id].pose)
        if let Some((range, verts)) = e.anims.skin(id, &model) {
            e.renderer.write_entity_vertices(range, verts);
        }
    }
    for f in finished {
        e.agent.emit(e.time, "animation_finished", f);
    }
    crate::animgraph::finish(e, graphs);
}

fn model_of(e: &mut crate::engine::Engine, p: &Value) -> Result<(Option<u32>, String, Arc<Model>), String> {
    let (id, mesh) = match (p.get("id").and_then(|v| v.as_u64()), p.get("mesh").and_then(|v| v.as_str())) {
        (Some(id), _) => {
            let c = e.scripts.ctx.borrow();
            let x = c.entities.iter().find(|x| x.id == id as u32).ok_or(format!("no entity {id}"))?;
            (Some(id as u32), x.mesh.clone())
        }
        (None, Some(m)) => (None, m.to_string()),
        _ => return Err("pass id or mesh".into()),
    };
    if !is_model(&mesh) {
        return Err(format!("'{mesh}' is not a glTF model: only .gltf and .glb models have animations"));
    }
    crate::agent::check_path(&mesh, None)?;
    let m = e.anims.model(&mesh)?;
    Ok((id, mesh, m))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{boolean, int, num, string, Tool};
    vec![
        Tool::new("list_animations", "animation", "The clips of a glTF model (by entity id or by file): name and length in seconds.")
            .param(int("id", "An entity whose mesh is a .gltf/.glb model."))
            .param(string("mesh", "Or the model file itself."))
            .returns("{mesh, clips: [{name, seconds}]}")
            .run(|e, p| {
                let (_, mesh, m) = model_of(e, p)?;
                Ok(json!({"mesh": mesh, "clips": m.clips_json()}))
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
            .returns("{clip, time, seconds, finished, blending} or null when it has not been animated")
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
        let r = crate::renderer::MeshRange { first_index: 0, index_count: 12, base_vertex: 0 };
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
}
