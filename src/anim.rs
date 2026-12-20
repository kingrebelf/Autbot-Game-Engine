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
    fn lerp(&self, o: &Trs, w: f32) -> Trs {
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
    /// farthest a rest-pose vertex is from the origin (culling of animated entities)
    pub reach: f32,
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

    /// Bones in the palette ([`Model::palette`]).
    pub fn bone_count(&self) -> usize {
        self.bones.len()
    }

    /// The bone palette of a pose: for every bone, its node's world matrix times its inverse bind matrix.
    pub fn palette(&self, pose: &[Trs], out: &mut Vec<Mat4>) {
        let mut world = vec![Mat4::IDENTITY; self.parents.len()];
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

    /// The vertices moved by a pose (on the CPU).
    pub fn skin(&self, pose: &[Trs], out: &mut Vec<Vertex>) {
        let mut mats = vec![];
        self.palette(pose, &mut mats);
        self.skin_palette(&mats, out);
    }

    /// The vertices moved by a bone palette, on the CPU: the reference for shaders/skin.wgsl.
    pub fn skin_palette(&self, mats: &[Mat4], out: &mut Vec<Vertex>) {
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
            let n = skin_normal(&m, unpack_snorm(v.normal));
            v.pos = p.to_array();
            v.normal = pack_snorm(n) | (v.normal & 0xff00_0000);
        }
    }

    /// The bind-space vertices and influences as the skinning shader reads them.
    pub fn gpu_source(&self) -> Vec<crate::skin::SrcVert> {
        self.rest.vertices.iter().zip(&self.influences).map(|(v, inf)| crate::skin::SrcVert::new(v.pos, v.normal, inf.bones, inf.weights)).collect()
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

pub fn unpack_snorm(n: u32) -> Vec3 {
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
            if rest.vertices.len() + positions.len() > MAX_MODEL_VERTICES {
                anyhow::bail!("an animated model may have at most {MAX_MODEL_VERTICES} vertices");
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
    let reach = rest.vertices.iter().map(|v| Vec3::from(v.pos).length()).fold(0.0, f32::max);
    Ok(Model { rest, influences, bones, parents, order, rest_pose, clips, reach })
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
}

/// Every animated entity and the models they use.
#[derive(Default)]
pub struct Anims {
    pub models: HashMap<String, Result<Arc<Model>, String>>,
    pub inst: HashMap<u32, Inst>,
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
        self.inst.insert(id, Inst { mesh: mesh.to_string(), range, clip: None, time: 0.0, from: None, finished: false, rested: false });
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
        let want = model.clip(clip);
        if want != i.clip {
            i.rested = false;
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

    /// An entity's local pose now (one transform per node of the model): its clip, blended from the old one.
    pub fn pose(&self, id: u32, model: &Model) -> Option<Vec<Trs>> {
        let i = self.inst.get(&id)?;
        let pose = model.pose(i.clip, i.time);
        Some(match i.from {
            Some((c, t, w)) => Model::blend(&pose, &model.pose(c, t), w.clamp(0.0, 1.0)),
            None => pose,
        })
    }

    /// Skin one entity's vertices for its current pose on the CPU.
    pub fn skin(&mut self, id: u32, model: &Model) -> Option<(crate::renderer::MeshRange, &[Vertex])> {
        let pose = self.pose(id, model)?;
        model.skin(&pose, &mut self.scratch);
        Some((self.inst.get(&id)?.range, &self.scratch))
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
    let every = lod_every(e.renderer.skin.seen.get(&i.range.base_vertex).copied(), e.settings.anim_lod_distance);
    (e.anims.frame + id as u64).is_multiple_of(every)
}

/// Skin entity `id` in a pose (local transforms, one per node of its model, as from [`Anims::pose`]): on the GPU,
/// only its bone palette is uploaded; on the CPU fallback, its skinned vertices.
pub fn upload_pose(e: &mut crate::engine::Engine, id: u32, model: &Model, pose: &[Trs]) {
    let Some(i) = e.anims.inst.get_mut(&id) else { return };
    i.rested = i.clip.is_none() && i.from.is_none();
    let range = i.range;
    if e.renderer.skin.has(id) {
        model.palette(pose, &mut e.anims.palette);
        e.renderer.skin.set_palette(id, &e.anims.palette);
    } else {
        model.skin(pose, &mut e.anims.scratch);
        e.renderer.write_entity_vertices(range, &e.anims.scratch);
    }
    e.anims.posed += 1;
}

/// Every frame: advance the clips of animated entities and give the ones that need it a new pose.
pub fn tick(e: &mut crate::engine::Engine, dt: f32) {
    let list: Vec<(u32, String, String, f32, bool)> = e
        .scripts
        .ctx
        .borrow()
        .entities
        .iter()
        .filter(|x| is_model(&x.mesh) && (!x.animation.is_empty() || e.anims.inst.contains_key(&x.id)))
        .map(|x| (x.id, x.mesh.clone(), x.animation.clone(), x.animation_speed, x.animation_once))
        .collect();
    // entities that went away, or changed model, give their vertices back
    let ids: std::collections::HashMap<u32, &str> = list.iter().map(|l| (l.0, l.1.as_str())).collect();
    let gone: Vec<u32> = e.anims.inst.iter().filter(|(id, i)| ids.get(*id) != Some(&i.mesh.as_str())).map(|(id, _)| *id).collect();
    for id in gone {
        e.anims.remove(id);
        e.renderer.skin.unregister(id);
    }
    // GPU skinning, unless it is turned off or the entity vertex buffer is too big to bind
    let gpu = e.settings.gpu_skinning && e.renderer.gpu_skinning_ok();
    if !gpu && e.renderer.skin.len() > 0 {
        e.renderer.skin.clear();
        for i in e.anims.inst.values_mut() {
            i.rested = false;
        }
    }
    e.anims.frame += 1;
    e.anims.posed = 0;
    let budget = e.settings.animated_vertex_budget as usize;
    let mut finished = vec![];
    for (id, mesh, clip, speed, once) in list {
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
            if e.anims.vertices() + model.rest.vertices.len() > budget {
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
        }
        if gpu && !e.renderer.skin.has(id) {
            let range = e.anims.inst[&id].range;
            e.renderer.skin.register(id, &mesh, model.bone_count() as u32, || model.gpu_source(), range);
            e.anims.inst.get_mut(&id).unwrap().rested = false;
        }
        if !clip.is_empty() && model.clip(&clip).is_none() && first {
            e.console.print(format!("{mesh} has no clip '{clip}' (list_animations)"));
        }
        if e.anims.advance(id, &model, &clip, speed, once, dt) {
            finished.push(json!({"id": id, "clip": clip}));
        }
        if due(e, id)
            && let Some(pose) = e.anims.pose(id, &model) {
                upload_pose(e, id, &model, &pose);
            }
    }
    // which ranges the renderer should watch for the level of detail
    let watch: std::collections::HashMap<i32, f32> = e.anims.inst.values().filter_map(|i| Some((i.range.base_vertex, e.anims.models.get(&i.mesh)?.as_ref().ok()?.reach))).collect();
    e.renderer.skin.watch = watch;
    e.anims.total_vertices = e.anims.vertices();
    for f in finished {
        e.agent.emit(e.time, "animation_finished", f);
    }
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
        let order: Vec<usize> = (0..bones).collect();
        let pose: Vec<Trs> = (0..bones)
            .map(|i| Trs {
                t: rest_pose[i].t + Vec3::new(rnd() - 0.5, rnd() - 0.5, rnd() - 0.5) * 0.1,
                r: Quat::from_euler(glam::EulerRot::XYZ, rnd() - 0.5, rnd() - 0.5, rnd() - 0.5),
                s: Vec3::new(0.8 + rnd() * 0.4, 0.8 + rnd() * 0.4, 0.8 + rnd() * 0.4),
            })
            .collect();
        (Model { rest, influences, bones: bone_list, parents, order, rest_pose, clips: vec![], reach }, pose)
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
        assert_eq!(m.gpu_source().len(), 50);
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
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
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
                let range = crate::renderer::MeshRange { first_index: id * 1000, index_count: 0, base_vertex: base as i32 };
                skinner.register(id, name, m.bone_count() as u32, || m.gpu_source(), range);
                skinner.set_palette(id, &pal);
                let mut out = vec![];
                m.skin_palette(&pal, &mut out);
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
