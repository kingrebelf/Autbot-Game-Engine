//! Animation graphs: data-driven state machines, blend spaces, layers with bone masks, additive
//! poses, root motion and animation events, authored as JSON (docs/ANIMATION_GRAPHS.md).
//!
//! An entity with an `anim_graph` field (a graph, or the name of one made with `define_anim_graph`)
//! is driven by it instead of its `animation` clip. Its parameters live in the entity field
//! `anim_params`, so tools, scripts, scenes and save games all see the same values.
//!
//! The seam with the rest of the animation system: every frame `drive` writes the entity's local pose
//! to `anim::Inst::pose`; pose post-processing (IK) runs on that after it, and skinning reads it.

pub mod def;
pub mod eval;
#[cfg(test)]
mod tests;

pub use def::{bind, parse, Graph, Kind, RootMode};
use crate::anim::{Model, Trs};
use eval::{Motion, Rt};
use glam::Vec3;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// One entity's running graph.
pub struct GraphInst {
    pub graph: Arc<Graph>,
    /// parameter values (bools and triggers as 0 or 1), in the graph's order
    pub params: Vec<f32>,
    layers: Vec<Rt>,
    /// root motion of the last frame, model space
    pub motion: Motion,
    /// events of the last frame: (name, clip, layer)
    pub events: Vec<(String, String, String)>,
    /// triggers used up by transitions last frame
    pub consumed: Vec<usize>,
}

impl GraphInst {
    pub fn new(graph: Arc<Graph>) -> GraphInst {
        let params = graph.params.iter().map(|p| p.default).collect();
        let layers = graph.layers.iter().map(|l| Rt::new(&l.node)).collect();
        GraphInst { graph, params, layers, motion: Motion::default(), events: vec![], consumed: vec![] }
    }

    /// Take parameter values from an entity's `anim_params` (names the graph does not have are ignored).
    pub fn read_params(&mut self, m: &Map<String, Value>) {
        for (k, v) in m {
            if let Some(i) = self.graph.param(k)
                && let Ok(x) = self.graph.param_value(i, v)
            {
                self.params[i] = x;
            }
        }
    }

    /// Advance by `dt` seconds and write the pose of every node to `out`.
    pub fn update(&mut self, model: &Model, dt: f32, out: &mut Vec<Trs>) {
        let g = self.graph.clone();
        let before = self.params.clone();
        let mut cx = eval::Cx { model, params: &mut self.params, dt, layer: 0, hits: vec![], root: g.root_motion.as_ref() };
        let mut motion = Motion::default();
        let mut tmp = vec![];
        for (li, (l, rt)) in g.layers.iter().zip(self.layers.iter_mut()).enumerate() {
            cx.layer = li;
            if li == 0 {
                motion = eval::eval(&l.node, rt, &mut cx, 1.0, None, out);
            } else {
                let w = l.over.weight.get(cx.params).clamp(0.0, 1.0);
                eval::eval(&l.node, rt, &mut cx, w, None, &mut tmp);
                eval::overlay(out, &tmp, &l.over, w);
            }
        }
        // events come from the clip with the largest share of each layer
        self.events.clear();
        for (li, l) in g.layers.iter().enumerate() {
            if let Some(h) = cx.hits.iter().filter(|h| h.layer == li && h.weight > 0.0).max_by(|a, b| a.weight.total_cmp(&b.weight)) {
                for e in &h.events {
                    self.events.push((e.clone(), model.clips[h.clip].name.clone(), l.name.clone()));
                }
            }
        }
        self.consumed = (0..self.params.len()).filter(|i| g.params[*i].kind == Kind::Trigger && before[*i] > 0.5 && self.params[*i] <= 0.5).collect();
        self.motion = Motion::default();
        if let Some(rm) = &g.root_motion {
            eval::strip_root(out, rm);
            self.motion = motion;
        }
    }

    /// The current state path of the base layer ("locomotion", "air/fall"), "" without a machine.
    pub fn state(&self) -> String {
        eval::state_path(&self.graph.layers[0].node, &self.layers[0])
    }

    pub fn params_json(&self) -> Value {
        Value::Object(self.graph.params.iter().enumerate().map(|(i, p)| (p.name.clone(), self.graph.param_json(i, self.params[i]))).collect())
    }

    pub fn state_json(&self, model: &Model) -> Value {
        let g = &self.graph;
        json!({
            "state": self.state(),
            "params": self.params_json(),
            "layers": g.layers.iter().zip(&self.layers).map(|(l, rt)| {
                let mut v = eval::node_json(&l.node, rt, g, model, &self.params);
                v["layer"] = json!(l.name);
                v["layer_weight"] = json!(l.over.weight.get(&self.params));
                v
            }).collect::<Vec<_>>(),
            "root_motion": g.root_motion.as_ref().map(|rm| json!({
                "node": model.names.get(rm.idx), "mode": if rm.mode == RootMode::Apply { "apply" } else { "in_place" },
                "delta": [self.motion.t.x, self.motion.t.y, self.motion.t.z], "yaw_deg": self.motion.yaw.to_degrees(),
            })),
            "events": self.events.iter().map(|e| json!({"name": e.0, "clip": e.1, "layer": e.2})).collect::<Vec<_>>(),
        })
    }
}

/// What scripts can read about an entity's graph (refreshed every frame).
#[derive(Clone, Debug, Default)]
pub struct AnimView {
    pub state: String,
    pub events: Vec<String>,
    /// root motion of the last frame in the site frame: dx, dy, dz metres and yaw degrees
    pub root: [f32; 4],
}

/// Named graphs (define_anim_graph) and graphs made ready for models.
#[derive(Default)]
pub struct Library {
    pub graphs: std::collections::BTreeMap<String, Value>,
    cache: HashMap<(String, String), Result<Arc<Graph>, String>>,
}

impl Library {
    /// The graph JSON an entity field stands for: the field itself, or the graph of that name.
    pub fn resolve(&self, v: &Value) -> Result<Value, String> {
        match v {
            Value::String(n) => self.graphs.get(n).cloned().ok_or_else(|| {
                let hint = crate::settings::suggest(n, self.graphs.keys().map(String::as_str)).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
                format!("no animation graph called '{n}'{hint} (define_anim_graph)")
            }),
            Value::Object(_) => Ok(v.clone()),
            _ => Err("anim_graph must be a graph object or the name of one".into()),
        }
    }

    /// Parse and bind a graph for a model (kept for the next entity with the same model and graph).
    pub fn compile(&mut self, mesh: &str, model: &Model, v: &Value) -> Result<Arc<Graph>, String> {
        let key = (mesh.to_string(), v.to_string());
        if let Some(g) = self.cache.get(&key) {
            return g.clone();
        }
        if self.cache.len() > 256 {
            self.cache.clear();
        }
        let g = parse(v).and_then(|g| bind(&g, model)).map(Arc::new);
        self.cache.insert(key, g.clone());
        g
    }
}

/// What one frame of graphs asks of the engine, done once the entities can be borrowed again.
#[derive(Default)]
pub struct FrameOut {
    events: Vec<Value>,
    /// (id, trigger names to clear)
    consumed: Vec<(u32, Vec<String>)>,
    /// (id, model-space motion, apply to the entity)
    motion: Vec<(u32, Motion, bool)>,
    /// (id, graph JSON to store in place of a name)
    inline: Vec<(u32, Value)>,
    views: Vec<(u32, AnimView)>,
}

/// One animated entity's graph fields for this frame (taken while the entities are borrowed).
pub struct Fields {
    /// Some when the entity's `anim_graph` differs from what its graph was built from
    pub changed: Option<Value>,
    pub has_graph: bool,
    pub params: Map<String, Value>,
    pub dynamic: bool,
}

impl Fields {
    pub fn of(x: &crate::scene::Entity, inst: Option<&crate::anim::Inst>) -> Fields {
        let has_graph = !x.anim_graph.is_null();
        let changed = match inst {
            Some(i) if i.graph_src == x.anim_graph => None,
            None if !has_graph => None,
            _ => Some(x.anim_graph.clone()),
        };
        Fields { changed, has_graph, params: if has_graph { x.anim_params.clone() } else { Map::new() }, dynamic: x.dynamic }
    }
}

/// Run an entity's graph for one frame and write its pose to `inst.pose`. Returns false when the
/// entity has no (working) graph, so its plain `animation` clip plays instead.
pub fn drive(e: &mut crate::engine::Engine, id: u32, mesh: &str, model: &Model, mut f: Fields, dt: f32, out: &mut FrameOut) -> bool {
    // the model the graph was compiled against changed (animation_source set or cleared): build it again, since
    // its clip indices belong to the old model
    if f.changed.is_none()
        && let Some(i) = e.anims.inst.get(&id)
        && i.graph.is_some()
        && i.graph_key != mesh
    {
        f.changed = Some(i.graph_src.clone());
    }
    if let Some(src) = f.changed {
        let built = if src.is_null() {
            None
        } else {
            let r = e.anims.library.resolve(&src).and_then(|v| {
                if src.is_string() {
                    out.inline.push((id, v.clone()));
                }
                e.anims.library.compile(mesh, model, &v)
            });
            match r {
                Ok(g) => Some(Box::new(GraphInst::new(g))),
                Err(err) => {
                    e.console.print(format!("animation graph of entity {id}: {err}"));
                    None
                }
            }
        };
        let Some(i) = e.anims.inst.get_mut(&id) else { return false };
        i.graph = built;
        i.graph_src = src;
        i.graph_key = mesh.to_string();
    }
    if !f.has_graph {
        return false;
    }
    let Some(i) = e.anims.inst.get_mut(&id) else { return false };
    let Some(g) = i.graph.as_mut() else { return false };
    g.read_params(&f.params);
    g.update(model, dt, &mut i.pose);
    for (name, clip, layer) in &g.events {
        out.events.push(json!({"id": id, "name": name, "clip": clip, "layer": layer}));
    }
    if !g.consumed.is_empty() {
        out.consumed.push((id, g.consumed.iter().map(|k| g.graph.params[*k].name.clone()).collect()));
    }
    let apply = g.graph.root_motion.as_ref().is_some_and(|r| r.mode == RootMode::Apply) && !f.dynamic;
    out.motion.push((id, g.motion, apply));
    out.views.push((id, AnimView { state: g.state(), events: g.events.iter().map(|e| e.0.clone()).collect(), root: [0.0; 4] }));
    true
}

/// After every entity's graph ran: apply root motion, clear used triggers, raise `anim_event`s and
/// refresh what scripts read.
pub fn finish(e: &mut crate::engine::Engine, mut out: FrameOut) {
    {
        let mut c = e.scripts.ctx.borrow_mut();
        let mut index: HashMap<u32, usize> = HashMap::new();
        let ids: std::collections::HashSet<u32> = out.motion.iter().map(|m| m.0).chain(out.consumed.iter().map(|m| m.0)).chain(out.inline.iter().map(|m| m.0)).collect();
        if !ids.is_empty() {
            for (k, x) in c.entities.iter().enumerate() {
                if ids.contains(&x.id) {
                    index.insert(x.id, k);
                }
            }
        }
        for (id, v) in out.inline.drain(..) {
            if let Some(&k) = index.get(&id) {
                c.entities[k].anim_graph = v.clone();
                if let Some(i) = e.anims.inst.get_mut(&id) {
                    i.graph_src = v;
                }
            }
        }
        for (id, names) in &out.consumed {
            if let Some(&k) = index.get(id) {
                for n in names {
                    c.entities[k].anim_params.insert(n.clone(), Value::Bool(false));
                }
            }
        }
        let mut world: HashMap<u32, [f32; 4]> = HashMap::new();
        for (id, m, apply) in &out.motion {
            let Some(&k) = index.get(id) else { continue };
            let x = &mut c.entities[k];
            let d = x.rotation_quat() * (m.t * Vec3::from(x.scale));
            let yaw = m.yaw.to_degrees();
            world.insert(*id, [d.x, 0.0, d.z, yaw]);
            if *apply && (d.x != 0.0 || d.z != 0.0 || yaw != 0.0) {
                x.position[0] += d.x;
                x.position[2] += d.z;
                x.rotation[0] = (x.rotation[0] + yaw).rem_euclid(360.0);
            }
        }
        c.anim_out.clear();
        for (id, mut v) in out.views.drain(..) {
            if let Some(r) = world.get(&id) {
                v.root = *r;
            }
            c.anim_out.insert(id, v);
        }
    }
    for ev in out.events {
        e.agent.emit(e.time, "anim_event", ev);
    }
}

// ------------------------------------------------------------------ tools

fn entity_model(e: &mut crate::engine::Engine, id: u32) -> Result<(String, Arc<Model>), String> {
    let (mesh, source) = {
        let c = e.scripts.ctx.borrow();
        c.entities.iter().find(|x| x.id == id).map(|x| (x.mesh.clone(), x.animation_source.clone())).ok_or(format!("no entity {id}"))?
    };
    let lower = mesh.to_ascii_lowercase();
    if !lower.ends_with(".gltf") && !lower.ends_with(".glb") {
        return Err(format!("entity {id} has mesh '{mesh}', not a glTF model: only .gltf and .glb models are animated"));
    }
    crate::agent::check_path(&mesh, None)?;
    // (with animation_source the graph runs on the retargeted clips: anim::tick compiles it against them)
    // (returns the key graphs are compiled under: the mesh, or the retargeted model's key)
    if source.is_empty() {
        let m = e.anims.model(&mesh)?;
        Ok((mesh, m))
    } else {
        let m = crate::retarget::model_for(e, &mesh, &source)?;
        Ok((crate::retarget::key(&mesh, &source), m))
    }
}

fn summary(g: &Graph) -> Value {
    json!({
        "params": g.params.iter().map(|p| json!({"name": p.name, "kind": def::kind_name(p.kind)})).collect::<Vec<_>>(),
        "layers": g.layers.iter().map(|l| l.name.clone()).collect::<Vec<_>>(),
        "states": g.state_names(),
        "root_motion": g.root_motion.is_some(),
    })
}

/// The graph an entity has now (its compiled one, or its field made ready).
fn entity_graph(e: &mut crate::engine::Engine, id: u32) -> Result<Arc<Graph>, String> {
    let (mesh, model) = entity_model(e, id)?;
    let field = {
        let c = e.scripts.ctx.borrow();
        c.entities.iter().find(|x| x.id == id).map(|x| x.anim_graph.clone()).unwrap_or(Value::Null)
    };
    if field.is_null() {
        return Err(format!("entity {id} has no animation graph (set_anim_graph)"));
    }
    if let Some(g) = e.anims.inst.get(&id).and_then(|i| i.graph.as_ref()).filter(|_| e.anims.inst[&id].graph_src == field) {
        return Ok(g.graph.clone());
    }
    let v = e.anims.library.resolve(&field)?;
    e.anims.library.compile(&mesh, &model, &v)
}

fn set_params(e: &mut crate::engine::Engine, id: u32, values: &Map<String, Value>) -> Result<Value, String> {
    let g = entity_graph(e, id)?;
    let mut checked = vec![];
    for (k, v) in values {
        let i = g.param(k).ok_or_else(|| g.unknown_param(k))?;
        let x = g.param_value(i, v)?;
        checked.push((k.clone(), g.param_json(i, x)));
    }
    let mut c = e.scripts.ctx.borrow_mut();
    let x = c.entities.iter_mut().find(|x| x.id == id).ok_or(format!("no entity {id}"))?;
    for (k, v) in checked {
        x.anim_params.insert(k, v);
    }
    let all: Map<String, Value> = g.params.iter().enumerate().map(|(i, p)| (p.name.clone(), x.anim_params.get(&p.name).cloned().unwrap_or_else(|| g.param_json(i, p.default)))).collect();
    Ok(json!({"id": id, "params": all}))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, int, obj, string, Tool};
    vec![
        Tool::new("define_anim_graph", "animation", "Check an animation graph (state machines, blend spaces, layers with bone masks, additive poses, root motion, events; JSON schema in docs/ANIMATION_GRAPHS.md) and keep it under a name for set_anim_graph. Pass mesh (or id) to check clip and bone names against a model too.")
            .param(string("name", "Name to keep it under.").req())
            .param(obj("graph", "The graph: {params, node | layers, root_motion?, events?}.").req())
            .param(string("mesh", "A .gltf/.glb model to check clip and bone names against."))
            .param(int("id", "Or an entity whose model to check against.").min(0.0))
            .returns("{name, params: [{name, kind}], layers, states, root_motion}")
            .run(|e, p| {
                let name = p["name"].as_str().unwrap_or("").trim().to_string();
                if name.is_empty() || name.len() > 64 {
                    return Err("name must be 1 to 64 characters".into());
                }
                let g = parse(&p["graph"])?;
                let model = match (p.get("id").and_then(|v| v.as_u64()), p.get("mesh").and_then(|v| v.as_str())) {
                    (Some(id), _) => Some(entity_model(e, id as u32)?.1),
                    (None, Some(m)) => {
                        crate::agent::check_path(m, None)?;
                        Some(e.anims.model(m)?)
                    }
                    _ => None,
                };
                if let Some(m) = model {
                    bind(&g, &m)?;
                }
                if e.anims.library.graphs.len() >= 256 && !e.anims.library.graphs.contains_key(&name) {
                    return Err("at most 256 named graphs".into());
                }
                e.anims.library.graphs.insert(name.clone(), p["graph"].clone());
                let mut s = summary(&g);
                s["name"] = json!(name);
                Ok(s)
            }),
        Tool::new("set_anim_graph", "animation", "Drive an entity's glTF model with an animation graph (an object, or the name of one from define_anim_graph); null or \"\" goes back to the plain animation clip. Checked against the model's clips and bones. Stored on the entity (field anim_graph), so scenes and saves keep it.")
            .param(int("id", "The entity.").min(0.0).req())
            .param(any("graph", "Graph object, a defined graph's name, or null to remove.").req())
            .param(obj("params", "Parameter values to start with, {name: value}."))
            .returns("{id, params, layers, states, root_motion}")
            .run(|e, p| {
                let id = p["id"].as_u64().unwrap_or(0) as u32;
                let (mesh, model) = entity_model(e, id)?;
                let field = &p["graph"];
                if field.is_null() || field.as_str() == Some("") {
                    let mut c = e.scripts.ctx.borrow_mut();
                    let x = c.entities.iter_mut().find(|x| x.id == id).ok_or(format!("no entity {id}"))?;
                    x.anim_graph = Value::Null;
                    return Ok(json!({"id": id, "graph": null}));
                }
                let v = e.anims.library.resolve(field)?;
                let g = e.anims.library.compile(&mesh, &model, &v)?;
                {
                    let mut c = e.scripts.ctx.borrow_mut();
                    let x = c.entities.iter_mut().find(|x| x.id == id).ok_or(format!("no entity {id}"))?;
                    x.anim_graph = v;
                    x.anim_params.retain(|k, _| g.param(k).is_some());
                }
                if let Some(pm) = p.get("params").and_then(|v| v.as_object()) {
                    set_params(e, id, pm)?;
                }
                let mut s = summary(&g);
                s["id"] = json!(id);
                Ok(s)
            }),
        Tool::new("set_anim_param", "animation", "Set parameters of an entity's animation graph: one (name, value) or many (params: {name: value}). Floats take numbers, bools true/false; a trigger set to true is used up by the transition it fires.")
            .param(int("id", "The entity.").min(0.0).req())
            .param(string("name", "Parameter name."))
            .param(any("value", "Its value (number, or true/false)."))
            .param(obj("params", "Several at once: {name: value, ...}."))
            .returns("{id, params: {every parameter: value}}")
            .run(|e, p| {
                let id = p["id"].as_u64().unwrap_or(0) as u32;
                let mut m = p.get("params").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                if let Some(n) = p.get("name").and_then(|v| v.as_str()) {
                    let v = p.get("value").cloned().ok_or("value is required with name")?;
                    m.insert(n.to_string(), v);
                }
                if m.is_empty() {
                    return Err("pass name and value, or params: {name: value}".into());
                }
                set_params(e, id, &m)
            }),
        Tool::new("anim_graph_state", "animation", "What an entity's animation graph is doing: current state, every layer's machines (states being blended, weights, normalised times, transition progress), blend weights and clip times, parameters, root motion and events of the last frame.")
            .param(int("id", "The entity.").min(0.0).req())
            .returns("{state, params, layers: [...], root_motion: {node, mode, delta, yaw_deg}, events}")
            .run(|e, p| {
                let id = p["id"].as_u64().unwrap_or(0) as u32;
                let (_, model) = entity_model(e, id)?;
                match e.anims.inst.get(&id).and_then(|i| i.graph.as_ref()) {
                    Some(g) => Ok(g.state_json(&model)),
                    None => {
                        let g = entity_graph(e, id)?;
                        Ok(json!({"state": null, "pending": true, "note": "the graph starts on the next frame", "graph": summary(&g)}))
                    }
                }
            }),
    ]
}

// ------------------------------------------------------------------ scripts

/// Script functions (registered by script.rs).
pub fn register(r: &mut rhai::Engine, ctx: &std::rc::Rc<std::cell::RefCell<crate::script::ScriptCtx>>) {
    fn set(ctx: &std::rc::Rc<std::cell::RefCell<crate::script::ScriptCtx>>, id: i64, name: &str, v: Value) {
        let mut c = ctx.borrow_mut();
        if let Some(x) = c.entities.iter_mut().find(|x| x.id as i64 == id)
            && (x.anim_params.len() < 256 || x.anim_params.contains_key(name))
            && !name.is_empty()
            && name.len() <= 64
        {
            x.anim_params.insert(name.to_string(), v);
        }
    }
    let c = ctx.clone();
    r.register_fn("set_anim_param", move |id: i64, name: &str, v: f64| {
        if v.is_finite() {
            set(&c, id, name, json!(v));
        }
    });
    let c = ctx.clone();
    r.register_fn("set_anim_param", move |id: i64, name: &str, v: i64| set(&c, id, name, json!(v as f64)));
    let c = ctx.clone();
    r.register_fn("set_anim_param", move |id: i64, name: &str, v: bool| set(&c, id, name, Value::Bool(v)));
    let c = ctx.clone();
    r.register_fn("anim_trigger", move |id: i64, name: &str| set(&c, id, name, Value::Bool(true)));
    let c = ctx.clone();
    r.register_fn("get_anim_param", move |id: i64, name: &str| -> rhai::Dynamic {
        let c = c.borrow();
        match c.entities.iter().find(|x| x.id as i64 == id).and_then(|x| x.anim_params.get(name)) {
            Some(Value::Bool(b)) => rhai::Dynamic::from_bool(*b),
            Some(Value::Number(n)) => rhai::Dynamic::from_float(n.as_f64().unwrap_or(0.0)),
            _ => rhai::Dynamic::UNIT,
        }
    });
    let c = ctx.clone();
    r.register_fn("anim_state", move |id: i64| -> String { c.borrow().anim_out.get(&(id as u32)).map(|v| v.state.clone()).unwrap_or_default() });
    let c = ctx.clone();
    r.register_fn("anim_events", move |id: i64| -> rhai::Array {
        c.borrow().anim_out.get(&(id as u32)).map(|v| v.events.iter().map(|e| rhai::Dynamic::from(e.clone())).collect()).unwrap_or_default()
    });
    let c = ctx.clone();
    r.register_fn("anim_root_motion", move |id: i64| -> rhai::Array {
        c.borrow().anim_out.get(&(id as u32)).map(|v| v.root.iter().map(|x| rhai::Dynamic::from_float(*x as f64)).collect()).unwrap_or_default()
    });
}
