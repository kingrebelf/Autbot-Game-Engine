//! Cloth and hair simulation for skinned characters (Character Studio people and any glTF character).
//!
//! [`sim`] is the solver. This module is the engine side: it finds what to simulate in a model (primitives with
//! `extras.cloth` and a `_CLOTH_PIN` attribute, as Character Studio writes them; or an entity's `data.cloth`
//! naming primitives or materials, with pins from vertex colour or from the distance to named bones), keeps a
//! state per entity, and each frame, after the animation tick has posed the entities, steps the near ones in
//! parallel on the frame's own threads and hands their offsets to the skinning shader (skin.rs `set_cloth`).
//!
//! Level of detail by distance (`cloth_distance`, 15 m): full substeps within 60 % of it, fewer up to it, a fade
//! to plain skinning over the next quarter, nothing beyond; the nearest first within `cloth_budget` particles.
//! The entity's motion is fed in with inertia (a share of each particle's place in the world is kept, so a skirt
//! swings when its wearer turns), less of it at vehicle speeds, none on a teleport (reset). Guide:
//! docs/CLOTH_AND_HAIR.md.

pub mod sim;
#[cfg(test)]
mod tests;

use crate::engine::Engine;
use glam::{Mat4, Quat, Vec3};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// Per-entity overrides (set_cloth).
#[derive(Clone, Debug)]
pub struct Over {
    pub enabled: bool,
    pub stiffness: Option<f32>,
    pub damping: Option<f32>,
    pub wind_scale: f32,
    /// parts switched off by name or kind
    pub off: Vec<String>,
}

impl Default for Over {
    fn default() -> Self {
        Over { enabled: true, stiffness: None, damping: None, wind_scale: 1.0, off: vec![] }
    }
}

/// One entity's simulation.
pub struct Inst {
    pub key: String,
    pub state: sim::State,
    /// last world transform: position, rotation, scale
    pub xf: Option<(Vec3, Quat, Vec3)>,
    pub fade: f32,
    pub lod: &'static str,
    pub distance: f32,
    pub resets: u32,
    pub ms: f32,
    pub max_offset: f32,
    pub offsets: Vec<[f32; 8]>,
    /// whether the skinner was given offsets last frame
    pub live: bool,
    /// seconds since its last step (see [`every`])
    pub waited: f32,
}

/// A frame's request: entity, model key, its palette.
struct Job {
    id: u32,
    key: String,
    model: Arc<crate::anim::Model>,
    pal: Vec<Mat4>,
    base_vertex: i32,
}

#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub ms: f32,
    pub simulated: usize,
    pub particles: usize,
    /// whose turn it was not (see [`every`])
    pub held: usize,
    pub over_budget: usize,
    pub faded: usize,
}

/// Every simulated entity and the proxies of their models.
#[derive(Default)]
pub struct ClothWorld {
    /// model key (mesh path, plus the data.cloth description) -> proxy (None: nothing to simulate)
    pub models: HashMap<String, Option<Arc<sim::ClothModel>>>,
    pub inst: HashMap<u32, Inst>,
    pub over: HashMap<u32, Over>,
    jobs: Vec<Job>,
    pub stats: Stats,
}

fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The key of a model's proxy: the mesh, and the entity's own description if it gives one.
fn key_of(mesh: &str, spec: &Value) -> String {
    if spec.is_null() {
        mesh.to_string()
    } else {
        format!("{mesh}#cloth{}", spec)
    }
}

/// The parts of a model to simulate: Character Studio's (primitive extras + `_CLOTH_PIN`), or those an entity's
/// `data.cloth` names: `{materials?: [...], primitives?: [index...], meshes?: [name...], kind?: "cloth"|"hair",
/// pin?: "vertex_color" | "bone_distance" | number, pin_bones?: [names], pin_radius?: m}`.
fn parts_of(path: &str, model: &crate::anim::Model, spec: &Value) -> Result<Vec<sim::PartSrc>, String> {
    let (doc, buffers, _) = crate::robust::import_gltf(path)?;
    let meshes: Vec<gltf::Mesh> = doc.meshes().collect();
    let want_mat: Vec<String> = spec.get("materials").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_lowercase)).collect()).unwrap_or_default();
    let want_mesh: Vec<String> = spec.get("meshes").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_lowercase)).collect()).unwrap_or_default();
    let want_prim: Vec<u64> = spec.get("primitives").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
    let spec_kind = spec.get("kind").and_then(Value::as_str).unwrap_or("cloth");
    let mut out = vec![];
    for (k, pr) in model.prims.iter().enumerate() {
        let Some(prim) = meshes.get(pr.mesh).and_then(|m| m.primitives().nth(pr.prim)) else { continue };
        let mesh_name = meshes[pr.mesh].name().unwrap_or("").to_lowercase();
        let extras: Value = prim.extras().as_ref().and_then(|r| serde_json::from_str(r.get()).ok()).unwrap_or(Value::Null);
        let named = (!want_mat.is_empty() && want_mat.contains(&pr.material.to_lowercase())) || (!want_mesh.is_empty() && want_mesh.contains(&mesh_name)) || want_prim.contains(&(k as u64));
        let painted = extras.get("cloth").is_some();
        if !named && !(painted && spec.is_null()) {
            continue;
        }
        let n = pr.count as usize;
        let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
        let attr = prim.get(&gltf::Semantic::Extras("CLOTH_PIN".into())).and_then(|a| gltf::accessor::Iter::<f32>::new(a, |b: gltf::Buffer| buffers.get(b.index()).map(|d| &d.0[..]))).map(|it| it.collect::<Vec<f32>>());
        let pin: Vec<f32> = match spec.get("pin") {
            _ if !named => attr.clone().unwrap_or_else(|| vec![1.0; n]),
            Some(Value::String(s)) if s == "vertex_color" => match reader.read_colors(0) {
                Some(c) => c.into_rgba_f32().map(|c| c[0]).collect(),
                None => return Err(format!("{path}: data.cloth.pin is vertex_color but primitive {k} has no COLOR_0")),
            },
            Some(Value::String(s)) if s == "bone_distance" => {
                let bones: Vec<String> = spec.get("pin_bones").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_lowercase)).collect()).unwrap_or_default();
                if bones.is_empty() {
                    return Err("data.cloth.pin bone_distance needs pin_bones, e.g. [\"spine_03\", \"clavicle_l\", \"clavicle_r\"]".into());
                }
                let radius = spec.get("pin_radius").and_then(Value::as_f64).unwrap_or(0.15) as f32;
                let segs = bone_segments(model, &bones);
                if segs.is_empty() {
                    return Err(format!("none of pin_bones {bones:?} is a bone of {path}"));
                }
                (0..n).map(|i| sim::pin_from_bones(glam::Vec3::from(model.rest.vertices[pr.start as usize + i].pos), &segs, radius)).collect()
            }
            Some(v) if v.is_number() => vec![v.as_f64().unwrap_or(0.0) as f32; n],
            _ => attr.clone().unwrap_or_else(|| vec![0.5; n]),
        };
        let kind = if named { if spec_kind == "hair" { "hair".to_string() } else { format!("cloth:{spec_kind}") } } else { extras["cloth"]["kind"].as_str().unwrap_or("cloth").to_string() };
        let name = extras["cloth"]["piece"].as_str().map(str::to_string).unwrap_or_else(|| if pr.material.is_empty() { format!("primitive{k}") } else { pr.material.clone() });
        let mut pin = pin;
        pin.resize(n, 1.0);
        out.push(sim::PartSrc { name, kind, start: pr.start, count: pr.count, pin });
    }
    Ok(out)
}

/// Bind-space segments (head to farthest child) of the bones whose node names are in `names` (lower case).
fn bone_segments(model: &crate::anim::Model, names: &[String]) -> Vec<(Vec3, Vec3)> {
    let bones = bones_of(model);
    bones.iter().filter(|b| names.contains(&b.name.to_lowercase())).map(|b| (b.head, b.tail.unwrap_or(b.head))).collect()
}

fn bones_of(model: &crate::anim::Model) -> Vec<sim::BoneSrc> {
    let bn = model.bone_nodes();
    let head_of = |ib: &Mat4| ib.inverse().w_axis.truncate();
    bn.iter()
        .enumerate()
        .map(|(k, (node, ib))| {
            let head = head_of(ib);
            let tail = bn.iter().filter(|(c, _)| model.parent(*c) == Some(*node)).map(|(_, cib)| head_of(cib)).max_by(|a, b| (*a - head).length_squared().total_cmp(&(*b - head).length_squared()));
            sim::BoneSrc { palette: k as u16, name: model.names.get(*node).cloned().unwrap_or_default(), head, tail }
        })
        .collect()
}

/// Build (or fetch) the proxy of a model.
fn model_for(w: &mut ClothWorld, path: &str, model: &crate::anim::Model, spec: &Value, console: &mut Vec<String>) -> Option<Arc<sim::ClothModel>> {
    let key = key_of(path, spec);
    if let Some(m) = w.models.get(&key) {
        return m.clone();
    }
    let built = build(path, model, spec, console);
    w.models.insert(key, built.clone());
    built
}

/// Whether a material is that of a Character Studio garment worn on the legs (hung for each person, not simulated).
fn on_legs(material: &str) -> bool {
    let kind = material.strip_prefix("cloth_").or_else(|| material.strip_prefix("leather_")).unwrap_or("");
    ["trousers", "chinos", "jeans", "joggers", "leggings", "hose", "breeches", "shorts", "stockings", "overalls"].contains(&kind)
}

/// The proxy of a model (None: nothing of it is simulated). Reads the file again and takes a few milliseconds: for
/// models that come while the game runs, away from the frame.
pub fn build(path: &str, model: &crate::anim::Model, spec: &Value, console: &mut Vec<String>) -> Option<Arc<sim::ClothModel>> {
    let t0 = std::time::Instant::now();
    let parts = match parts_of(path, model, spec) {
        Ok(p) => p,
        Err(e) => {
            console.push(format!("cloth for {path}: {e}"));
            vec![]
        }
    };
    if parts.iter().any(|p| p.pin.iter().any(|w| *w < 0.999)) {
        let pos: Vec<Vec3> = model.rest.vertices.iter().map(|v| Vec3::from(v.pos)).collect();
        let tris: Vec<[u32; 3]> = model.rest.indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
        let mut simulated = vec![false; pos.len()];
        for p in &parts {
            for k in p.start..p.start + p.count {
                simulated[k as usize] = true;
            }
        }
        // the body the capsules are fitted to: the primitives that are not simulated and are not hair or
        // clothes laid over it (named skin, or anything when nothing is called skin), and what covers the legs: the skin
        // under trousers is not in the model, and a coat over them would find no legs there
        let skin: Vec<u32> = model.prims.iter().filter(|p| p.material.to_lowercase().contains("skin") || on_legs(&p.material)).flat_map(|p| p.start..p.start + p.count).collect();
        let body: Vec<u32> = if skin.is_empty() { (0..pos.len() as u32).filter(|v| !simulated[*v as usize]).collect() } else { skin };
        let inf = |v: usize| model.influence(v);
        let src = sim::ModelSrc { pos: &pos, tris: &tris, inf: &inf, parts, bones: bones_of(model), body, cell_cloth: 0.05, cell_hair: 0.032 };
        let m = sim::build(&src);
        if m.rest.len() > 65_000 {
            console.push(format!("cloth for {path}: {} particles is more than 65000; not simulated", m.rest.len()));
            None
        } else {
            log::info!("cloth: {path}: {} particles ({} free), {} edges, {} bends, {} capsules, {:.1} ms", m.rest.len(), sim::free_particles(&m), m.edges.len(), m.bends.len(), m.capsules.len(), t0.elapsed().as_secs_f32() * 1000.0);
            Some(Arc::new(m))
        }
    } else {
        None
    }
}

/// Whether entity `id` (posed this frame) has cloth to simulate: then it keeps being posed (never rests).
pub fn wants(e: &Engine, id: u32) -> bool {
    e.settings.cloth && (e.anims.cloth.inst.contains_key(&id) || e.anims.inst.get(&id).is_some_and(|i| matches!(e.anims.cloth.models.get(&i.mesh), Some(Some(_)))))
}

/// Called by the animation tick after an entity was posed (its palette is in `e.anims` palette scratch).
pub fn queue(e: &mut Engine, id: u32, mesh: &str, model: &Arc<crate::anim::Model>, pal: Vec<Mat4>) {
    if !e.settings.cloth || model.prims.is_empty() {
        return;
    }
    let Some(inst) = e.anims.inst.get(&id) else { return };
    let base_vertex = inst.range.base_vertex;
    let spec = e.scripts.ctx.borrow().entity(id).and_then(|x| x.data.get("cloth").cloned()).unwrap_or(Value::Null);
    let mut console = vec![];
    let m = model_for(&mut e.anims.cloth, mesh, model, &spec, &mut console);
    for c in console {
        e.console.print(c);
    }
    if m.is_none() {
        return;
    }
    e.anims.cloth.jobs.push(Job { id, key: key_of(mesh, &spec), model: model.clone(), pal, base_vertex });
}

/// The wind at a place and time, in world space (m/s): the same travelling gust fronts the trees sway in
/// (shaders/veg.wgsl `wind_offset`).
pub fn wind_at(p: Vec3, t: f32, strength: f32) -> Vec3 {
    let wd = glam::Vec2::new(0.9439, 0.3304);
    let xz = glam::Vec2::new(p.x, p.z);
    let ga = xz.dot(wd) - t * 9.0;
    let gc = xz.dot(glam::Vec2::new(-wd.y, wd.x));
    let gv = sstep(-0.3, 0.8, 0.7 * (ga * 0.05 + 1.7 * (gc * 0.017 + 0.8).sin()).sin() + 0.4 * (ga * 0.021 + gc * 0.031 + 2.0).sin());
    let flutter = (t * 1.9 + p.x * 0.3).sin() * 0.25 + (t * 3.7 + p.z * 0.5).sin() * 0.15;
    let speed = strength * 3.5 * (0.35 + 1.0 * gv + flutter * (0.5 + gv));
    Vec3::new(wd.x, 0.0, wd.y).normalize() * speed.max(0.0)
}

/// The fastest rise or fall of a wearer that their cloth lags behind (m/s).
const LIFT: f32 = 1.0;

/// Whether an entity's move in one frame is a teleport (the simulation starts again on the body): more than
/// 2.5 m, a turn of more than 75 degrees, or a new scale.
pub fn teleported(moved: Vec3, turn_degrees: f32, scale_change: f32) -> bool {
    moved.length() > 2.5 || turn_degrees > 75.0 || scale_change > 1e-3
}

/// How often a character's cloth is stepped, in frames: every frame up close, every 2nd past half of `reach` (where
/// it has fewer substeps too), every 4th out of view (a crowd stands behind the camera as well as before it, and its
/// shadows and reflections still move). In between the offsets stay as they were, relative to the moving body.
/// `strides`: somebody walks in cloth down to the shoes. A heel swings back faster than held cloth gives way to it and
/// stood out through the back of a robe for a frame, ten times as often as with a step in every frame.
pub fn every(seen: Option<(bool, f32)>, reach: f32, strides: bool) -> u64 {
    match seen {
        Some((false, _)) => 4,
        Some((true, d)) if d > reach * 0.5 && !strides => 2,
        _ => 1,
    }
}

/// After the animation tick: step the queued entities and give the skinner their offsets.
pub fn run(e: &mut Engine, dt: f32) {
    let t0 = std::time::Instant::now();
    let jobs = std::mem::take(&mut e.anims.cloth.jobs);
    let mut stats = Stats::default();
    // entities that were simulated but are not now (gone, out of range, cloth off) go back to plain skinning
    let queued: std::collections::HashSet<u32> = jobs.iter().map(|j| j.id).collect();
    let stale: Vec<u32> = e.anims.cloth.inst.iter().filter(|(id, i)| !queued.contains(id) && (i.live || !e.anims.inst.contains_key(id))).map(|(id, _)| *id).collect();
    for id in stale {
        e.skin.later(move |s| s.set_cloth(id, "", Vec::new, None));
        if let Some(i) = e.anims.cloth.inst.get_mut(&id) {
            i.live = false;
            i.state = sim::State::default();
        }
        if !e.anims.inst.contains_key(&id) {
            e.anims.cloth.inst.remove(&id);
        }
    }
    if jobs.is_empty() {
        e.anims.cloth.stats = Stats { ms: t0.elapsed().as_secs_f32() * 1000.0, ..stats };
        return;
    }
    let dist_max = e.settings.cloth_distance.max(0.5);
    let budget = e.settings.cloth_budget as usize;
    let time = e.time as f32;
    let wind = e.settings.wind;
    // the entities' transforms, sit and rag doll state
    let xfs: HashMap<u32, (Vec3, Quat, Vec3, bool)> = {
        let c = e.scripts.ctx.borrow();
        queued.iter().filter_map(|id| c.entity(*id)).map(|x| (x.id, (Vec3::from(x.position), x.rotation_quat(), Vec3::from(x.scale), x.snap_to_ground))).collect()
    };
    let cam = e.skin.seen.clone();
    // nearest first, within the budget
    let mut order: Vec<(f32, Job)> = jobs.into_iter().map(|j| (cam.get(&j.base_vertex).map_or(0.0, |s| s.1), j)).collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    struct Work {
        id: u32,
        dt: f32,
        key: String,
        m: Arc<sim::ClothModel>,
        pal: Vec<Mat4>,
        state: sim::State,
        prm: sim::Params,
        fade: f32,
        reset: bool,
        shift: Option<(Mat4, f32)>,
        lod: &'static str,
        distance: f32,
        out: Vec<[f32; 8]>,
        ms: f32,
        model: Arc<crate::anim::Model>,
    }
    let mut work: Vec<Work> = vec![];
    let on_gpu = !e.skin.ids.is_empty();
    let (frame, body) = (e.anims.frame, e.character.body_entity);
    let mut used = 0usize;
    for (d, j) in order {
        let Some(Some(m)) = e.anims.cloth.models.get(&j.key).cloned() else { continue };
        let over = e.anims.cloth.over.get(&j.id).cloned().unwrap_or_default();
        let fade = 1.0 - sstep(dist_max, dist_max * 1.25, d);
        let free = sim::free_particles(&m);
        if fade <= 0.0 || !over.enabled {
            stats.faded += 1;
            continue;
        }
        if used + free > budget {
            stats.over_budget += 1;
            continue;
        }
        used += free;
        let (pos, rot, scale, snap) = xfs.get(&j.id).copied().unwrap_or((Vec3::ZERO, Quat::IDENTITY, Vec3::ONE, false));
        let inst = e.anims.cloth.inst.entry(j.id).or_insert_with(|| Inst { key: j.key.clone(), state: sim::State::new(&m), xf: None, fade: 0.0, lod: "off", distance: d, resets: 0, ms: 0.0, max_offset: 0.0, offsets: vec![], live: false, waited: 0.0 });
        if inst.key != j.key {
            inst.key = j.key.clone();
            inst.state = sim::State::new(&m);
        }
        inst.waited += dt;
        // (the skinner keeps the offsets it has; skinning on the processor starts from none in every frame)
        let strides = m.long && inst.xf.is_some_and(|(p0, ..)| Vec3::new(pos.x - p0.x, 0.0, pos.z - p0.z).length() > 0.2 * inst.waited);
        let pace = if on_gpu && inst.live && inst.state.ready() && Some(j.id) != body { every(cam.get(&j.base_vertex).copied(), dist_max, strides) } else { 1 };
        if !(frame + j.id as u64).is_multiple_of(pace) {
            stats.held += 1;
            continue;
        }
        let dt = std::mem::take(&mut inst.waited);
        let mut state = std::mem::take(&mut inst.state);
        state.off = m.parts.iter().map(|p| over.off.iter().any(|o| o == &p.name || o == &p.kind || p.kind.strip_prefix("cloth:") == Some(o.as_str()))).collect();
        // the entity's motion: teleports reset, the rest is fed in with inertia
        let mut reset = !state.ready();
        let mut shift = None;
        if let Some((p0, r0, s0)) = inst.xf {
            let mut dp = pos - p0;
            if snap {
                dp.y = 0.0;
            }
            let turn = r0.angle_between(rot).to_degrees();
            let speed = dp.length() / dt.max(1e-3);
            if teleported(dp, turn, (s0 - scale).length()) {
                reset = true;
                inst.resets += 1;
            } else if dp.length() > 1e-6 || turn > 1e-3 {
                // a particle's world place under the old transform, seen from the new one
                let m0 = Mat4::from_scale_rotation_translation(s0, r0, p0);
                // (up and down only as fast as a step: somebody set down on lower ground in a frame or two left a long robe
                // hanging in the air behind, about the knees)
                let bob = LIFT * dt;
                let m1 = Mat4::from_scale_rotation_translation(scale, rot, p0 + Vec3::new(dp.x, dp.y.clamp(-bob, bob), dp.z));
                let inertia = 0.75 * (1.0 - sstep(5.0, 12.0, speed));
                shift = Some((m1.inverse() * m0, inertia));
            }
        }
        inst.xf = Some((pos, rot, scale));
        let inv_rot = rot.inverse();
        let s = scale.max_element().max(1e-3);
        let lod = if d < dist_max * 0.6 { "full" } else { "reduced" };
        let mut prm = sim::Params { gravity: inv_rot * Vec3::new(0.0, -9.81, 0.0) / s, wind: inv_rot * wind_at(pos, time, wind * over.wind_scale) / s, straps: e.carry.straps(j.id), ..Default::default() };
        if let Some(st) = over.stiffness {
            prm.stiffness = st;
        }
        if let Some(dm) = over.damping {
            prm.damping = dm;
        }
        if lod == "reduced" {
            prm.substeps = 2;
            prm.iterations = 1;
        }
        prm.floor = Some(m.floor - 0.01);
        // sitting: a seat under the thighs (the skirt or coat lies on it)
        let sit = e.interact.layers.get(&j.id).map_or(0.0, |l| l.sit);
        if sit > 0.5 {
            let thighs: Vec<(Vec3, Vec3, f32)> = m.capsules.iter().filter(|c| { let n = c.name.to_lowercase(); (n.contains("thigh") || n.contains("upleg")) && !n.contains("twist") }).filter_map(|c| { let mat = j.pal.get(c.palette as usize)?; Some((mat.transform_point3(c.a), mat.transform_point3(c.b), c.r)) }).collect();
            if !thighs.is_empty() {
                let (mut x0, mut x1, mut z0, mut z1, mut y) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN, f32::MAX);
                for (a, b, r) in &thighs {
                    for p in [a, b] {
                        x0 = x0.min(p.x - r - 0.12);
                        x1 = x1.max(p.x + r + 0.12);
                        z0 = z0.min(p.z - r - 0.12);
                        z1 = z1.max(p.z + r + 0.12);
                        y = y.min(p.y - r);
                    }
                }
                prm.seat = Some([x0, x1, z0, z1, y - 0.005]);
            }
        }
        work.push(Work { dt, id: j.id, key: j.key, m, pal: j.pal, state, prm, fade, reset, shift, lod, distance: d, out: vec![], ms: 0.0, model: j.model });
    }
    {
        use rayon::prelude::*;
        crate::engine::frame_pool().install(|| {
            work.par_iter_mut().for_each(|w| {
                let t = std::time::Instant::now();
                if w.reset {
                    sim::reset(&w.m, &mut w.state, &w.pal);
                } else {
                    if let Some((mx, k)) = w.shift {
                        sim::shift(&mut w.state, |x| x.lerp(mx.transform_point3(x), k));
                    }
                    sim::step(&w.m, &mut w.state, &w.pal, &w.prm, w.dt.clamp(1e-4, 1.0 / 15.0));
                }
                sim::offsets(&w.m, &w.state, w.fade, &mut w.out);
                w.ms = t.elapsed().as_secs_f32() * 1000.0;
            });
        });
    }
    let gpu = !e.skin.ids.is_empty();
    for w in work {
        stats.simulated += 1;
        stats.particles += w.m.rest.len();
        let max_offset = w.out.iter().map(|o| Vec3::new(o[0], o[1], o[2]).length()).fold(0.0, f32::max);
        if gpu && e.skin.ids.contains(&w.id) {
            let m = w.m.clone();
            let (id, key, out) = (w.id, w.key.clone(), w.out.clone());
            e.skin.later(move |s| s.set_cloth(id, &key, || m.map.clone(), Some(&out)));
        } else if let Some(range) = e.anims.inst.get(&w.id).map(|i| i.range) {
            // CPU skinning: skin again and add the offsets
            let morph = e.anims.morph(w.id, &w.model);
            let mut verts = vec![];
            w.model.skin_palette(&w.pal, &morph, &mut verts);
            for (v, mp) in verts.iter_mut().zip(&w.m.map) {
                if let Some((dp, dn)) = sim::vertex_offset(*mp, &w.out) {
                    v.pos = (Vec3::from(v.pos) + dp).to_array();
                    let n = (crate::anim::unpack_snorm(v.normal) + dn).normalize_or(Vec3::Y);
                    v.normal = crate::treegen::pack_snorm(n) | (v.normal & 0xff00_0000);
                }
            }
            e.renderer.write_entity_vertices(range, &verts);
        }
        if let Some(i) = e.anims.cloth.inst.get_mut(&w.id) {
            i.state = w.state;
            i.fade = w.fade;
            i.lod = w.lod;
            i.distance = w.distance;
            i.ms = w.ms;
            i.max_offset = max_offset;
            i.offsets = w.out;
            i.live = true;
        }
    }
    stats.ms = t0.elapsed().as_secs_f32() * 1000.0;
    e.anims.cloth.stats = stats;
}

fn state_tool(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let w = &e.anims.cloth;
    let s = &w.stats;
    let global = json!({
        "enabled": e.settings.cloth, "budget": e.settings.cloth_budget, "distance": e.settings.cloth_distance,
        "simulated": s.simulated, "particles": s.particles, "ms": (s.ms * 1000.0).round() / 1000.0,
        "held": s.held, "over_budget": s.over_budget, "faded_out": s.faded,
        "models": w.models.iter().filter_map(|(k, m)| m.as_ref().map(|m| json!({"model": k, "particles": m.rest.len(), "free": sim::free_particles(m), "parts": m.parts.len(), "capsules": m.capsules.len()}))).collect::<Vec<_>>(),
    });
    let Some(id) = p.get("id").and_then(Value::as_u64) else { return Ok(global) };
    let id = id as u32;
    let mesh = e.scripts.ctx.borrow().entities.iter().find(|x| x.id == id).map(|x| x.mesh.clone()).ok_or(format!("no entity {id}"))?;
    let over = w.over.get(&id).cloned().unwrap_or_default();
    let Some(i) = w.inst.get(&id) else {
        let has = w.models.iter().any(|(k, m)| m.is_some() && (k == &mesh || k.starts_with(&format!("{mesh}#cloth"))));
        return Ok(json!({"id": id, "simulated": false, "has_cloth": has, "enabled": over.enabled,
            "why": if !e.settings.cloth { "the cloth setting is off" } else if !over.enabled { "set_cloth enabled: false" } else if has { "not posed yet, or beyond cloth_distance" } else { "no cloth or long hair in this model (or not loaded yet)" }}));
    };
    let m = w.models.get(&i.key).cloned().flatten();
    let parts: Vec<Value> = m
        .as_ref()
        .map(|m| {
            m.parts
                .iter()
                .enumerate()
                .map(|(k, pt)| {
                    let r = pt.first as usize..(pt.first + pt.count) as usize;
                    let moved = i.offsets.get(r.clone()).map(|o| o.iter().map(|o| Vec3::new(o[0], o[1], o[2]).length()).fold(0.0, f32::max)).unwrap_or(0.0);
                    json!({"name": pt.name, "kind": pt.kind, "particles": pt.count, "render_vertices": pt.render_vertices,
                        "pinned": m.pin[r].iter().filter(|x| **x >= 0.999).count(), "enabled": !i.state.off.get(k).copied().unwrap_or(false),
                        "max_offset": (moved * 1000.0).round() / 1000.0})
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({
        "id": id, "simulated": i.live, "lod": if i.live { i.lod } else { "off" }, "distance": (i.distance * 10.0).round() / 10.0,
        "fade": (i.fade * 100.0).round() / 100.0, "particles": m.as_ref().map_or(0, |m| m.rest.len()),
        "capsules": m.as_ref().map_or(0, |m| m.capsules.len()), "parts": parts, "resets": i.resets, "steps": i.state.steps,
        "ms": (i.ms * 1000.0).round() / 1000.0, "max_offset": (i.max_offset * 1000.0).round() / 1000.0,
        "settings": {"enabled": over.enabled, "stiffness": over.stiffness.unwrap_or(sim::Params::default().stiffness), "damping": over.damping.unwrap_or(sim::Params::default().damping), "wind_scale": over.wind_scale, "off": over.off},
    }))
}

fn set_tool(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let id = p.get("id").and_then(Value::as_u64).ok_or("give id (a character entity)")? as u32;
    if !e.scripts.ctx.borrow().entities.iter().any(|x| x.id == id) {
        return Err(format!("no entity {id}"));
    }
    let o = e.anims.cloth.over.entry(id).or_default();
    let num = |k: &str, lo: f64, hi: f64| -> Result<Option<f32>, String> {
        match p.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => {
                let x = v.as_f64().ok_or(format!("{k} must be a number"))?;
                if !(lo..=hi).contains(&x) {
                    return Err(format!("{k} must be {lo} .. {hi}"));
                }
                Ok(Some(x as f32))
            }
        }
    };
    if let Some(g) = p.get("garment").and_then(Value::as_str) {
        // a part on its own: enabled applies to it
        let on = p.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        o.off.retain(|x| x != g);
        if !on {
            o.off.push(g.to_string());
        }
    } else if let Some(b) = p.get("enabled").and_then(Value::as_bool) {
        o.enabled = b;
    }
    if let Some(x) = num("stiffness", 0.0, 1.0)? {
        o.stiffness = Some(x);
    }
    if let Some(x) = num("damping", 0.0, 50.0)? {
        o.damping = Some(x);
    }
    if let Some(x) = num("wind_scale", 0.0, 10.0)? {
        o.wind_scale = x;
    }
    if p.get("reset").and_then(Value::as_bool).unwrap_or(false)
        && let Some(i) = e.anims.cloth.inst.get_mut(&id)
    {
        i.state = sim::State::default();
        i.resets += 1;
    }
    state_tool(e, &json!({"id": id}))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{boolean, int, num, string, Tool};
    vec![
        Tool::new("cloth_state", "character", "Cloth and hair simulation: with id, one character's (whether it is simulated, level of detail, distance, particles, collision capsules, each simulated part with its pinned particles and how far it moved, resets, milliseconds); without, the totals (simulated characters, particles, ms this frame, over budget) and every model's proxy. Skirts, coat tails, dresses, shirt and jacket hems and long hair (Character Studio) move; glTF characters name their own parts in data.cloth.")
            .param(int("id", "A character entity (optional).").min(0.0))
            .returns("{id, simulated, lod, distance, fade, particles, capsules, parts: [{name, kind, particles, pinned, enabled, max_offset}], resets, ms, settings} or {enabled, budget, distance, simulated, particles, ms, models}")
            .run(state_tool),
        Tool::new("set_cloth", "character", "Tune one character's cloth and hair simulation: enabled (all of it, or with garment only that part: a garment kind such as skirt or coat, hair, or a part name from cloth_state), stiffness 0..1 (stretch and bending), damping per second, wind_scale (0 no wind), reset (put everything back on the body now). Lasts until the engine stops.")
            .param(int("id", "The character entity.").min(0.0).req())
            .param(string("garment", "A part to switch: a garment kind (skirt, coat, dress, jacket, shirt, trousers...), hair, or a part name from cloth_state."))
            .param(boolean("enabled", "Simulate (true) or plain skinning (false); for the garment if given."))
            .param(num("stiffness", "0 soft .. 1 stiff (default 0.8).").range(0.0, 1.0))
            .param(num("damping", "Velocity damping per second (default 0.6).").range(0.0, 50.0))
            .param(num("wind_scale", "How much the wind moves it (default 1).").range(0.0, 10.0))
            .param(boolean("reset", "Put every particle back on the body now."))
            .returns("the character's cloth_state")
            .run(set_tool),
    ]
}
