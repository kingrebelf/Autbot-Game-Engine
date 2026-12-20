//! Scene editing for Autbot Studio and agents: hierarchy (parent/child), a shared selection, gizmo-style
//! transforms, duplication, prefabs and hot reload. Every operation is a tool in the registry (category
//! "editor"), so the Studio UI and agents do exactly the same things. Guide: docs/SCENE_EDITING.md.
//!
//! - [`xform`]: transform math, the parent/child links ([`xform::Links`]) and duplication.
//! - [`prefab`]: prefab files, spawning and pushing prefab changes to instances.
//! - [`hotreload`]: polling the files the world uses.

pub mod hotreload;
pub mod prefab;
pub mod xform;

use crate::engine::Engine;
use crate::scene::Entity;
use glam::Vec3;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use xform::{Pivot, Snap, XformOp};

/// How often hot reload looks at the files.
const POLL: Duration = Duration::from_secs(1);
/// Largest script file hot reload reads.
const MAX_SCRIPT_BYTES: u64 = 1024 * 1024;

/// Engine state of the scene editor (one field of `Engine`).
pub struct SceneEdit {
    pub links: xform::Links,
    /// selected entity ids, in the order they were selected (the last one is the "active" entity)
    pub selection: Vec<u32>,
    pub hot: Hot,
}

impl Default for SceneEdit {
    fn default() -> Self {
        SceneEdit { links: Default::default(), selection: vec![], hot: Hot { enabled: true, ..Default::default() } }
    }
}

#[derive(Default)]
pub struct Hot {
    pub enabled: bool,
    watcher: hotreload::Watcher,
    extra: Vec<PathBuf>,
    scene: Option<PathBuf>,
    last_poll: Option<Instant>,
    /// what each prefab file held when its instances were last made or updated (to tell overrides apart)
    prefabs: HashMap<String, prefab::Prefab>,
    /// the files each .gltf refers to
    deps: HashMap<String, Vec<PathBuf>>,
    last: Vec<Value>,
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Model(String),
    Script(String),
    Prefab(String),
    Scene(String),
    Other(String),
}

fn ents(e: &Engine) -> std::cell::Ref<'_, Vec<Entity>> {
    std::cell::Ref::map(e.scripts.ctx.borrow(), |c| &c.entities)
}

/// Make children follow their parents now, and report links that changed by themselves.
pub fn sync_now(e: &mut Engine) {
    let rep = {
        let mut c = e.scripts.ctx.borrow_mut();
        e.sceneedit.links.sync(&mut c.entities)
    };
    if !rep.reparented.is_empty() || !rep.loops_broken.is_empty() {
        let list: Vec<Value> = rep.reparented.iter().map(|(c, p)| json!({"id": c, "parent": p})).collect();
        e.agent.emit(e.time, "parent_changed", json!({"changes": list, "loops_broken": rep.loops_broken, "reason": "parent deleted or loop"}));
    }
}

/// Every frame (from agent::tick): hierarchy, selection clean-up, hot reload polling.
pub fn tick(e: &mut Engine, _dt: f32) {
    sync_now(e);
    if !e.sceneedit.selection.is_empty() {
        let alive: HashSet<u32> = ents(e).iter().map(|x| x.id).collect();
        let before = e.sceneedit.selection.len();
        e.sceneedit.selection.retain(|id| alive.contains(id));
        if e.sceneedit.selection.len() != before {
            emit_selection(e);
        }
    }
    if e.sceneedit.hot.enabled && e.sceneedit.hot.last_poll.is_none_or(|t| t.elapsed() >= POLL) {
        e.sceneedit.hot.last_poll = Some(Instant::now());
        let r = poll(e, false, None);
        if !r.is_empty() {
            e.agent.emit(e.time, "hot_reloaded", json!({"reloaded": r}));
        }
    }
}

fn emit_selection(e: &mut Engine) {
    let ids = e.sceneedit.selection.clone();
    e.agent.emit(e.time, "selection_changed", json!({"ids": ids, "count": ids.len()}));
}

// ------------------------------------------------------------------ helpers for the tools

fn ids_param(p: &Value, key: &str) -> Result<Option<Vec<u32>>, String> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(a)) => a.iter().map(|x| x.as_u64().filter(|v| *v <= u32::MAX as u64).map(|v| v as u32).ok_or(format!("'{key}' must be a list of entity ids"))).collect::<Result<Vec<_>, _>>().map(Some),
        Some(x) => x.as_u64().map(|v| Some(vec![v as u32])).ok_or(format!("'{key}' must be a list of entity ids")),
    }
}

/// `ids` from the params, else the selection. Every id must exist.
fn target_ids(e: &Engine, p: &Value, what: &str) -> Result<Vec<u32>, String> {
    let ids = match ids_param(p, "ids")? {
        Some(v) => v,
        None => e.sceneedit.selection.clone(),
    };
    if ids.is_empty() {
        return Err(format!("{what}: no entities (pass ids, or select some first)"));
    }
    let have: HashSet<u32> = ents(e).iter().map(|x| x.id).collect();
    if let Some(bad) = ids.iter().find(|i| !have.contains(i)) {
        return Err(format!("{what}: no entity {bad}"));
    }
    let mut seen = HashSet::new();
    Ok(ids.into_iter().filter(|i| seen.insert(*i)).collect())
}

fn vec3_or_num(v: &Value, what: &str) -> Result<Vec3, String> {
    if let Some(x) = v.as_f64() {
        return Ok(Vec3::splat(x as f32));
    }
    match v.as_array() {
        Some(a) if a.len() == 3 && a.iter().all(|x| x.as_f64().is_some_and(|f| f.is_finite())) => Ok(Vec3::new(a[0].as_f64().unwrap() as f32, a[1].as_f64().unwrap() as f32, a[2].as_f64().unwrap() as f32)),
        _ => Err(format!("'{what}' must be a number or [x, y, z]")),
    }
}

fn v3(p: &Value, k: &str) -> Option<Vec3> {
    let a = p.get(k)?.as_array()?;
    Some(Vec3::new(a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32, a.get(2)?.as_f64()? as f32))
}

fn r3(v: Vec3) -> Value {
    let r = |x: f32| (x as f64 * 1000.0).round() / 1000.0;
    json!([r(v.x), r(v.y), r(v.z)])
}

fn frame_body_name(e: &Engine) -> String {
    if e.frame_body == e.cosmos.home { String::new() } else { e.cosmos.bodies[e.frame_body].def.name.clone() }
}

fn room_for(e: &Engine, n: usize) -> Result<(), String> {
    let have = ents(e).len();
    if have + n > crate::script::MAX_SCRIPT_ENTITIES {
        return Err(format!("entity limit reached ({}): {have} exist and {n} more were asked for", crate::script::MAX_SCRIPT_ENTITIES));
    }
    Ok(())
}

/// Approximate world box of an entity: its unit box (primitives are 1 m across) through its transform.
fn entity_box(x: &Entity) -> (Vec3, Vec3) {
    let m = xform::matrix(x);
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for i in 0..8 {
        let c = Vec3::new(if i & 1 == 0 { -0.5 } else { 0.5 }, if i & 2 == 0 { -0.5 } else { 0.5 }, if i & 4 == 0 { -0.5 } else { 0.5 });
        let w = m.transform_point3(c);
        lo = lo.min(w);
        hi = hi.max(w);
    }
    (lo, hi)
}

// ------------------------------------------------------------------ hierarchy

fn node_json(x: &Entity) -> Value {
    let mut v = json!({"id": x.id, "name": x.name, "mesh": x.mesh});
    if !x.tags.is_empty() {
        v["tags"] = json!(x.tags);
    }
    v
}

fn hierarchy(e: &mut Engine, p: &Value) -> Result<Value, String> {
    sync_now(e);
    let list = ents(e);
    let root = p.get("root").and_then(|v| v.as_u64()).map(|v| v as u32);
    let depth = p.get("depth").and_then(|v| v.as_u64()).unwrap_or(u64::MAX) as usize;
    let limit = p.get("limit").and_then(|v| v.as_u64()).unwrap_or(2000) as usize;
    let filter = p.get("filter").and_then(|v| v.as_str()).map(|s| s.to_lowercase()).filter(|s| !s.is_empty());
    let by: HashMap<u32, &Entity> = list.iter().map(|x| (x.id, x)).collect();
    let kids = xform::children_map(&list);
    // with a filter: the matching entities and their ancestors
    let keep: Option<HashSet<u32>> = filter.as_ref().map(|f| {
        let mut k = HashSet::new();
        for x in list.iter() {
            let hit = x.name.to_lowercase().contains(f) || x.mesh.to_lowercase().contains(f) || x.tags.iter().any(|t| t.to_lowercase().contains(f));
            if hit {
                let mut cur = x.id;
                let mut steps = 0;
                while cur != 0 && k.insert(cur) && steps < 100_000 {
                    cur = by.get(&cur).map(|y| y.parent).unwrap_or(0);
                    steps += 1;
                }
            }
        }
        k
    });
    let roots: Vec<u32> = match root {
        Some(r) => {
            if !by.contains_key(&r) {
                return Err(format!("hierarchy: no entity {r}"));
            }
            vec![r]
        }
        None => list.iter().filter(|x| x.parent == 0 || !by.contains_key(&x.parent)).map(|x| x.id).collect(),
    };
    let mut emitted = 0usize;
    let mut truncated = false;
    fn count(kids: &HashMap<u32, Vec<u32>>, id: u32) -> usize {
        let mut n = 0;
        let mut stack = vec![id];
        let mut seen = HashSet::new();
        while let Some(i) = stack.pop() {
            if let Some(k) = kids.get(&i) {
                for c in k {
                    if seen.insert(*c) {
                        n += 1;
                        stack.push(*c);
                    }
                }
            }
        }
        n
    }
    struct Ctx<'a> {
        by: &'a HashMap<u32, &'a Entity>,
        kids: &'a HashMap<u32, Vec<u32>>,
        keep: &'a Option<HashSet<u32>>,
        depth: usize,
        limit: usize,
    }
    fn walk(c: &Ctx, id: u32, level: usize, emitted: &mut usize, truncated: &mut bool) -> Option<Value> {
        if c.keep.as_ref().is_some_and(|k| !k.contains(&id)) {
            return None;
        }
        if *emitted >= c.limit {
            *truncated = true;
            return None;
        }
        *emitted += 1;
        let x = c.by.get(&id)?;
        let mut v = node_json(x);
        if let Some(k) = c.kids.get(&id) {
            if level + 1 >= c.depth {
                v["descendants"] = json!(count(c.kids, id));
            } else {
                let ch: Vec<Value> = k.iter().filter_map(|k| walk(c, *k, level + 1, emitted, truncated)).collect();
                if !ch.is_empty() {
                    v["children"] = json!(ch);
                }
            }
        }
        Some(v)
    }
    let ctx = Ctx { by: &by, kids: &kids, keep: &keep, depth: depth.max(1), limit };
    let tree: Vec<Value> = roots.iter().filter_map(|r| walk(&ctx, *r, 0, &mut emitted, &mut truncated)).collect();
    Ok(json!({"total": list.len(), "parented": list.iter().filter(|x| x.parent != 0).count(), "returned": emitted, "truncated": truncated, "tree": tree}))
}

fn set_parent(e: &mut Engine, p: &Value) -> Result<Value, String> {
    sync_now(e);
    let ids = ids_param(p, "ids")?.ok_or("set_parent: 'ids' is required")?;
    let parent = p["parent"].as_u64().ok_or("set_parent: 'parent' is required (0 = no parent)")? as u32;
    let keep_world = p.get("keep_world").and_then(|v| v.as_bool()).unwrap_or(true);
    let mut c = e.scripts.ctx.borrow_mut();
    let index: HashMap<u32, usize> = c.entities.iter().enumerate().map(|(i, x)| (x.id, i)).collect();
    if parent != 0 && !index.contains_key(&parent) {
        return Err(format!("set_parent: no entity {parent}"));
    }
    // check everything first, so a refused call changes nothing
    let mut trial = c.entities.clone();
    for id in &ids {
        let &i = index.get(id).ok_or(format!("set_parent: no entity {id}"))?;
        if parent != 0 {
            if xform::would_loop(&trial, *id, parent) {
                return Err(format!("set_parent: {parent} is {id} itself or one of its descendants; that would make a loop"));
            }
            if trial[i].body != trial[index[&parent]].body {
                return Err(format!("set_parent: {id} and {parent} are on different bodies"));
            }
        }
        trial[i].parent = parent;
    }
    let pm = if parent != 0 { xform::matrix(&c.entities[index[&parent]]) } else { glam::Mat4::IDENTITY };
    for id in &ids {
        let i = index[id];
        c.entities[i].parent = parent;
        if !keep_world && parent != 0 {
            // the entity's transform is read as relative to the parent
            let m = pm * xform::matrix(&c.entities[i]);
            xform::set_matrix(&mut c.entities[i], m);
        }
        e.sceneedit.links.forget(*id);
    }
    drop(c);
    sync_now(e);
    e.agent.emit(e.time, "parent_changed", json!({"changes": ids.iter().map(|i| json!({"id": i, "parent": parent})).collect::<Vec<_>>(), "reason": "set_parent"}));
    Ok(json!({"ids": ids, "parent": parent, "keep_world": keep_world}))
}

// ------------------------------------------------------------------ selection

fn select(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let before = e.sceneedit.selection.clone();
    let have: HashSet<u32> = ents(e).iter().map(|x| x.id).collect();
    let check = |v: Vec<u32>| -> Result<Vec<u32>, String> {
        if let Some(bad) = v.iter().find(|i| !have.contains(i)) {
            return Err(format!("select: no entity {bad}"));
        }
        Ok(v)
    };
    let mut picked: Option<Vec<u32>> = ids_param(p, "ids")?.map(check).transpose()?;
    if let Some(f) = p.get("filter").filter(|f| !f.is_null()) {
        if !f.is_object() {
            return Err("select: 'filter' must be an object like query_entities takes".into());
        }
        let mut q = f.clone();
        q["limit"] = json!(u32::MAX);
        let r = crate::agent::query_entities(e, &q)?;
        let found: Vec<u32> = r["entities"].as_array().into_iter().flatten().filter_map(|x| x["id"].as_u64().map(|v| v as u32)).collect();
        picked = Some(match picked {
            Some(mut a) => {
                a.extend(found);
                a
            }
            None => found,
        });
    }
    let add = ids_param(p, "add")?.map(check).transpose()?;
    let remove = ids_param(p, "remove")?;
    let mut sel = if p.get("clear").and_then(|v| v.as_bool()) == Some(true) { vec![] } else { e.sceneedit.selection.clone() };
    if let Some(v) = picked {
        sel = v;
    }
    if p.get("children").and_then(|v| v.as_bool()) == Some(true) {
        sel = xform::with_descendants(&ents(e), &sel);
    }
    if let Some(a) = add {
        sel.extend(a);
    }
    if let Some(r) = remove {
        sel.retain(|i| !r.contains(i));
    }
    let mut seen = HashSet::new();
    sel.retain(|i| seen.insert(*i));
    e.sceneedit.selection = sel;
    if e.sceneedit.selection != before {
        emit_selection(e);
    }
    get_selection(e, &json!({}))
}

fn get_selection(e: &mut Engine, _p: &Value) -> Result<Value, String> {
    sync_now(e);
    let sel = e.sceneedit.selection.clone();
    let list = ents(e);
    let chosen: Vec<&Entity> = sel.iter().filter_map(|id| list.iter().find(|x| x.id == *id)).collect();
    if chosen.is_empty() {
        return Ok(json!({"ids": [], "count": 0, "bounds": null, "pivot": null, "active": null}));
    }
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for x in &chosen {
        let (a, b) = entity_box(x);
        lo = lo.min(a);
        hi = hi.max(b);
    }
    let tops = xform::top_level(&list, &sel);
    let pts: Vec<Vec3> = tops.iter().filter_map(|id| list.iter().find(|x| x.id == *id)).map(|x| Vec3::from(x.position)).collect();
    let pivot = xform::center(&pts);
    Ok(json!({
        "ids": sel, "count": chosen.len(), "active": sel.last(),
        "bounds": {"min": r3(lo), "max": r3(hi), "center": r3((lo + hi) * 0.5), "size": r3(hi - lo)},
        "pivot": r3(pivot),
        "entities": chosen.iter().take(50).map(|x| json!({"id": x.id, "name": x.name, "mesh": x.mesh, "position": x.position, "parent": x.parent})).collect::<Vec<_>>(),
    }))
}

// ------------------------------------------------------------------ transforms

fn transform_entities(e: &mut Engine, p: &Value) -> Result<Value, String> {
    sync_now(e);
    let ids = target_ids(e, p, "transform_entities")?;
    let mut op = XformOp::default();
    if let Some(t) = v3(p, "translate") {
        op.translate = t;
    }
    if let Some(r) = v3(p, "rotate") {
        op.rotate = r.to_array();
    }
    if let Some(s) = p.get("scale").filter(|v| !v.is_null()) {
        op.scale = vec3_or_num(s, "scale")?;
        if op.scale.min_element() <= 1e-4 || op.scale.max_element() > 1e4 {
            return Err("transform_entities: 'scale' factors must be between 0.0001 and 10000 (no zero or mirroring)".into());
        }
    }
    op.pivot = match p.get("pivot") {
        None | Some(Value::Null) => Pivot::Center,
        Some(Value::String(s)) if s == "center" => Pivot::Center,
        Some(Value::String(s)) if s == "each" => Pivot::Each,
        Some(v) => Pivot::Point(v3(&json!({"p": v}), "p").ok_or("transform_entities: 'pivot' must be \"center\", \"each\" or [x, y, z]")?),
    };
    op.local = match p.get("space").and_then(|v| v.as_str()) {
        None | Some("world") => false,
        Some("local") => true,
        Some(s) => return Err(format!("transform_entities: 'space' must be world or local (got {s})")),
    };
    if let Some(s) = p.get("snap").filter(|v| !v.is_null()) {
        let g = |k: &str| -> Result<f32, String> {
            match s.get(k) {
                None | Some(Value::Null) => Ok(0.0),
                Some(v) => v.as_f64().filter(|x| x.is_finite() && *x >= 0.0 && *x <= 1e6).map(|x| x as f32).ok_or(format!("transform_entities: snap.{k} must be a number >= 0")),
            }
        };
        if let Some(bad) = s.as_object().and_then(|m| m.keys().find(|k| !["move", "angle", "scale", "absolute"].contains(&k.as_str()))) {
            return Err(format!("transform_entities: unknown snap key '{bad}' (move, angle, scale, absolute)"));
        }
        op.snap = Snap { mv: g("move")?, angle: g("angle")?, scale: g("scale")?, absolute: s.get("absolute").and_then(|v| v.as_bool()).unwrap_or(false) };
    }
    let (moved, followers) = {
        let mut c = e.scripts.ctx.borrow_mut();
        let tops = xform::top_level(&c.entities, &ids);
        let index: HashMap<u32, usize> = c.entities.iter().enumerate().map(|(i, x)| (x.id, i)).collect();
        let idx: Vec<usize> = tops.iter().map(|id| index[id]).collect();
        xform::apply(&mut c.entities, &idx, &op);
        for &i in &idx {
            c.entities[i].sanitize();
        }
        let rep = e.sceneedit.links.sync(&mut c.entities);
        (tops, rep.moved)
    };
    let list = ents(e);
    let out: Vec<Value> = moved.iter().filter_map(|id| list.iter().find(|x| x.id == *id)).map(|x| json!({"id": x.id, "position": x.position, "rotation": x.rotation, "scale": x.scale})).take(200).collect();
    Ok(json!({"count": moved.len(), "children_moved": followers.len(), "entities": out}))
}

fn duplicate_entities(e: &mut Engine, p: &Value) -> Result<Value, String> {
    sync_now(e);
    let ids = target_ids(e, p, "duplicate_entities")?;
    let offset = v3(p, "offset").unwrap_or(Vec3::ZERO);
    let n = xform::with_descendants(&ents(e), &ids).len();
    room_for(e, n)?;
    let pairs = {
        let mut c = e.scripts.ctx.borrow_mut();
        let mut next = c.next_id;
        let pairs = xform::duplicate(&mut c.entities, &mut next, &ids, offset);
        c.next_id = next;
        pairs
    };
    sync_now(e);
    let new_ids: Vec<u32> = pairs.iter().map(|(_, n)| *n).collect();
    let tops: Vec<u32> = {
        let l = ents(e);
        xform::top_level(&l, &new_ids)
    };
    if p.get("select").and_then(|v| v.as_bool()).unwrap_or(true) {
        e.sceneedit.selection = tops.clone();
        emit_selection(e);
    }
    Ok(json!({"ids": new_ids, "roots": tops, "map": pairs.iter().map(|(o, n)| (o.to_string(), json!(n))).collect::<serde_json::Map<_, _>>()}))
}

// ------------------------------------------------------------------ prefabs

fn prefab_path(p: &Value) -> Result<(String, String), String> {
    let name = p.get("name").and_then(|v| v.as_str());
    let path = p.get("path").and_then(|v| v.as_str());
    match (name, path) {
        (_, Some(path)) => {
            crate::agent::check_path(path, Some(&["json"]))?;
            let n = name.map(String::from).unwrap_or_else(|| std::path::Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("prefab").to_string());
            Ok((n, path.replace('\\', "/")))
        }
        (Some(n), None) => {
            prefab::check_name(n)?;
            Ok((n.to_string(), prefab::default_path(n)))
        }
        (None, None) => Err("pass 'name' (prefabs/<name>.json) or 'path'".into()),
    }
}

fn read_prefab(path: &str) -> Result<prefab::Prefab, String> {
    let pb = crate::agent::check_path(path, None)?;
    let meta = std::fs::metadata(&pb).map_err(|e| format!("cannot open prefab '{path}': {e}"))?;
    if meta.len() > 64 * 1024 * 1024 {
        return Err(format!("prefab '{path}' is too large"));
    }
    let text = std::fs::read_to_string(&pb).map_err(|e| format!("cannot read prefab '{path}': {e}"))?;
    prefab::parse(&text).map_err(|e| format!("{path}: {e}"))
}

fn write_prefab(path: &str, pf: &prefab::Prefab) -> Result<(), String> {
    let pb = crate::agent::check_path(path, Some(&["json"]))?;
    if let Some(dir) = pb.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create folder {}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(pf).map_err(|e| e.to_string())?;
    let tmp = pb.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &pb).map_err(|e| format!("cannot write {}: {e}", pb.display()))
}

fn create_prefab(e: &mut Engine, p: &Value) -> Result<Value, String> {
    sync_now(e);
    let (name, path) = prefab_path(p)?;
    if p.get("overwrite").and_then(|v| v.as_bool()) == Some(false) && std::path::Path::new(&path).exists() {
        return Err(format!("create_prefab: {path} exists (overwrite: true replaces it)"));
    }
    let ids = target_ids(e, p, "create_prefab")?;
    let pf = prefab::build(&ents(e), &name, &ids)?;
    write_prefab(&path, &pf)?;
    e.sceneedit.hot.watcher.remember(std::path::Path::new(&path));
    let n = pf.entities.len();
    e.sceneedit.hot.prefabs.insert(path.clone(), pf);
    Ok(json!({"name": name, "path": path, "entities": n}))
}

fn spawn_prefab(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (_, path) = prefab_path(p)?;
    let pf = read_prefab(&path)?;
    room_for(e, pf.entities.len())?;
    let meshes: HashSet<String> = pf.entities.iter().map(|x| x.mesh.clone()).collect();
    for m in meshes {
        if !m.starts_with("arch:") {
            e.check_mesh(&m)?;
        }
    }
    let snap = p.get("snap_to_ground").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut pos = match v3(p, "position") {
        Some(v) => v,
        None => {
            let q = e.site().to_local(e.player.pos + e.player.heading * 6.0);
            let (x, z) = (q.x as f32, q.z as f32);
            Vec3::new(x, if snap { 0.0 } else { e.ground(x, z) }, z)
        }
    };
    if snap || p.get("position").is_none() {
        pos.y += if snap { e.ground(pos.x, pos.z) } else { 0.0 };
    }
    let rot = v3(p, "rotation").map(|r| r.to_array()).unwrap_or([0.0; 3]);
    let scale = match p.get("scale").filter(|v| !v.is_null()) {
        Some(s) => vec3_or_num(s, "scale")?,
        None => Vec3::ONE,
    };
    if scale.min_element() <= 1e-4 {
        return Err("spawn_prefab: 'scale' must be positive".into());
    }
    let body = frame_body_name(e);
    let ids = {
        let mut c = e.scripts.ctx.borrow_mut();
        let mut next = c.next_id;
        let ids = prefab::instantiate(&mut c.entities, &mut next, &pf, &path, prefab::spawn_place(pos, rot, scale), &body);
        c.next_id = next;
        ids
    };
    sync_now(e);
    e.sceneedit.hot.prefabs.insert(path.clone(), pf.clone());
    e.sceneedit.hot.watcher.remember(std::path::Path::new(&path));
    if p.get("select").and_then(|v| v.as_bool()).unwrap_or(false) {
        e.sceneedit.selection = vec![ids[0]];
        emit_selection(e);
    }
    Ok(json!({"name": pf.name, "path": path, "root": ids[0], "ids": ids, "position": r3(pos)}))
}

fn list_prefabs(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let dir = p.get("dir").and_then(|v| v.as_str()).unwrap_or(prefab::DIR).to_string();
    crate::agent::check_path(&dir, None)?;
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut files: Vec<PathBuf> = rd.filter_map(|d| d.ok().map(|d| d.path())).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
        files.sort();
        let list = ents(e);
        for f in files {
            let path = format!("{}/{}", dir.trim_end_matches(['/', '\\']), f.file_name().and_then(|n| n.to_str()).unwrap_or(""));
            match read_prefab(&path) {
                Ok(pf) => {
                    let inst = prefab::instances(&list, &path).len();
                    out.push(json!({"name": pf.name, "path": path, "entities": pf.entities.len(), "root_mesh": pf.entities[0].mesh, "instances": inst}));
                }
                Err(err) => out.push(json!({"path": path, "error": err})),
            }
        }
    }
    Ok(json!({"dir": dir, "prefabs": out}))
}

fn push_prefab(e: &mut Engine, path: &str, new: prefab::Prefab) -> Value {
    let old = e.sceneedit.hot.prefabs.get(path).cloned();
    let rep = {
        let mut c = e.scripts.ctx.borrow_mut();
        let mut next = c.next_id;
        let r = prefab::push(&mut c.entities, &mut next, path, old.as_ref(), &new);
        c.next_id = next;
        r
    };
    e.sceneedit.hot.prefabs.insert(path.to_string(), new);
    sync_now(e);
    json!({"path": path, "instances": rep.instances, "updated": rep.updated, "added": rep.added, "removed": rep.removed, "overrides_kept": rep.kept_overrides})
}

fn update_prefab(e: &mut Engine, p: &Value) -> Result<Value, String> {
    sync_now(e);
    let (name, path) = prefab_path(p)?;
    let new = match p.get("from").and_then(|v| v.as_u64()) {
        Some(root) => {
            // save the edited instance back to the file first
            let root = root as u32;
            let list = ents(e);
            let x = list.iter().find(|x| x.id == root).ok_or(format!("update_prefab: no entity {root}"))?;
            if x.data["prefab"]["path"].as_str() != Some(path.as_str()) || x.data["prefab"]["node"].as_u64() != Some(1) {
                return Err(format!("update_prefab: entity {root} is not the root of an instance of {path}"));
            }
            let mut pf = prefab::build(&list, &name, &[root])?;
            drop(list);
            // keep the node numbers of the instance, so the other instances can be matched
            let nodes: Vec<u32> = {
                let l = ents(e);
                xform::with_descendants(&l, &[root]).iter().map(|id| l.iter().find(|x| x.id == *id).and_then(|x| x.data["prefab"]["node"].as_u64()).unwrap_or(0) as u32).collect()
            };
            renumber(&mut pf, &nodes);
            write_prefab(&path, &pf)?;
            e.sceneedit.hot.watcher.remember(std::path::Path::new(&path));
            pf
        }
        None => read_prefab(&path)?,
    };
    Ok(push_prefab(e, &path, new))
}

/// Give the nodes of a prefab built from an instance the node numbers they had in the instance (new
/// entities get fresh numbers), so the other instances still match.
fn renumber(pf: &mut prefab::Prefab, nodes: &[u32]) {
    let mut used: HashSet<u32> = nodes.iter().copied().filter(|n| *n != 0).collect();
    let mut fresh = used.iter().max().copied().unwrap_or(0);
    let mut map: HashMap<u32, u32> = HashMap::new();
    for (i, x) in pf.entities.iter().enumerate() {
        let want = nodes.get(i).copied().unwrap_or(0);
        let n = if want != 0 && (i == 0) == (want == 1) {
            want
        } else {
            fresh += 1;
            while used.contains(&fresh) || fresh == 1 {
                fresh += 1;
            }
            used.insert(fresh);
            fresh
        };
        map.insert(x.id, n);
    }
    for x in pf.entities.iter_mut() {
        x.id = map[&x.id];
        if x.parent != 0 {
            x.parent = map.get(&x.parent).copied().unwrap_or(1);
        }
    }
}

// ------------------------------------------------------------------ hot reload

/// The files to watch, each with what it is for.
fn watch_list(e: &mut Engine) -> Vec<(PathBuf, Kind)> {
    let mut out: Vec<(PathBuf, Kind)> = vec![];
    let (models, scripts, prefabs) = {
        let list = ents(e);
        let mut m: HashSet<String> = HashSet::new();
        let mut s: HashSet<String> = HashSet::new();
        let mut p: HashSet<String> = HashSet::new();
        for x in list.iter() {
            if hotreload::is_model(&x.mesh) {
                m.insert(x.mesh.clone());
            }
            if let Some(f) = x.data.get("script_file").and_then(|v| v.as_str()) {
                s.insert(f.to_string());
            }
            if let Some(f) = x.data.get("prefab").and_then(|v| v.get("path")).and_then(|v| v.as_str()) {
                p.insert(f.to_string());
            }
        }
        (m, s, p)
    };
    let hot = &mut e.sceneedit.hot;
    hot.deps.retain(|k, _| models.contains(k));
    for m in models {
        let deps = hot.deps.entry(m.clone()).or_insert_with(|| hotreload::gltf_dependencies(std::path::Path::new(&m))).clone();
        out.push((PathBuf::from(&m), Kind::Model(m.clone())));
        out.extend(deps.into_iter().map(|d| (d, Kind::Model(m.clone()))));
    }
    out.extend(scripts.into_iter().map(|s| (PathBuf::from(&s), Kind::Script(s))));
    for pth in prefabs {
        if !hot.prefabs.contains_key(&pth)
            && let Ok(pf) = read_prefab(&pth)
        {
            hot.prefabs.insert(pth.clone(), pf);
        }
        out.push((PathBuf::from(&pth), Kind::Prefab(pth)));
    }
    if let Some(s) = &hot.scene {
        out.push((s.clone(), Kind::Scene(s.display().to_string())));
    }
    for x in &hot.extra {
        let s = x.display().to_string();
        let k = if hotreload::is_model(&s) {
            Kind::Model(s)
        } else if s.to_ascii_lowercase().ends_with(".rhai") {
            Kind::Script(s)
        } else if s.to_ascii_lowercase().ends_with(".json") && read_prefab(&s).is_ok() {
            Kind::Prefab(s)
        } else {
            Kind::Other(s)
        };
        out.push((x.clone(), k));
    }
    out
}

/// Look at the files; reload what changed (or everything watched with `force`, or only `only`).
fn poll(e: &mut Engine, force: bool, only: Option<&[PathBuf]>) -> Vec<Value> {
    let list = watch_list(e);
    let paths: Vec<PathBuf> = list.iter().map(|(p, _)| p.clone()).collect();
    let mut changed = e.sceneedit.hot.watcher.poll(&paths);
    if force {
        changed = match only {
            Some(o) => o.to_vec(),
            None => paths.clone(),
        };
    }
    let mut kinds: Vec<Kind> = vec![];
    for c in &changed {
        for (p, k) in &list {
            if p == c && !kinds.contains(k) {
                kinds.push(k.clone());
            }
        }
        if force && only.is_some() && !list.iter().any(|(p, _)| p == c) {
            let s = c.display().to_string();
            let k = if hotreload::is_model(&s) { Kind::Model(s) } else if s.ends_with(".rhai") { Kind::Script(s) } else { Kind::Prefab(s) };
            if !kinds.contains(&k) {
                kinds.push(k);
            }
        }
    }
    let mut out = vec![];
    for k in kinds {
        out.push(reload(e, &k));
    }
    if !out.is_empty() {
        for r in &out {
            e.console.print(format!("hot reload: {} {}{}", r["kind"].as_str().unwrap_or(""), r["path"].as_str().unwrap_or(""), r["error"].as_str().map(|x| format!(" failed: {x}")).unwrap_or_default()));
        }
        e.sceneedit.hot.last = out.clone();
    }
    out
}

fn reload(e: &mut Engine, k: &Kind) -> Value {
    match k {
        Kind::Model(m) => {
            e.sceneedit.hot.deps.remove(m);
            let users = ents(e).iter().filter(|x| &x.mesh == m).count();
            match e.reload_mesh(m) {
                Ok(()) => json!({"kind": "model", "path": m, "entities": users}),
                Err(err) => json!({"kind": "model", "path": m, "entities": users, "error": err}),
            }
        }
        Kind::Script(s) => {
            let text = std::fs::metadata(s).map_err(|e| e.to_string()).and_then(|m| if m.len() > MAX_SCRIPT_BYTES { Err("larger than 1 MB".to_string()) } else { std::fs::read_to_string(s).map_err(|e| e.to_string()) });
            match text {
                Ok(src) => {
                    let ids: Vec<u32> = ents(e).iter().filter(|x| x.data.get("script_file").and_then(|v| v.as_str()) == Some(s.as_str()) && x.script != src).map(|x| x.id).collect();
                    for id in &ids {
                        let _ = e.api("update_entity", &json!({"id": id, "script": src}));
                    }
                    json!({"kind": "script", "path": s, "entities": ids})
                }
                Err(err) => json!({"kind": "script", "path": s, "error": err}),
            }
        }
        Kind::Prefab(pth) => match read_prefab(pth) {
            Ok(pf) => {
                let mut r = push_prefab(e, pth, pf);
                r["kind"] = json!("prefab");
                r
            }
            Err(err) => json!({"kind": "prefab", "path": pth, "error": err}),
        },
        Kind::Scene(s) => {
            let text = std::fs::read_to_string(s).unwrap_or_default();
            let ours = serde_json::to_string_pretty(&e.scene_json()).unwrap_or_default();
            if text == ours {
                return json!({"kind": "scene", "path": s, "skipped": "the file is what this engine last saved"});
            }
            match e.load_scene_file(s) {
                Ok(w) => {
                    e.sceneedit.links.clear();
                    json!({"kind": "scene", "path": s, "warnings": w})
                }
                Err(err) => json!({"kind": "scene", "path": s, "error": err}),
            }
        }
        Kind::Other(s) => json!({"kind": "file", "path": s, "note": "changed; nothing in the world reloads it"}),
    }
}

fn hot_reload(e: &mut Engine, p: &Value) -> Result<Value, String> {
    if let Some(b) = p.get("enabled").and_then(|v| v.as_bool()) {
        e.sceneedit.hot.enabled = b;
    }
    if let Some(a) = p.get("paths").and_then(|v| v.as_array()) {
        let mut v = vec![];
        for x in a {
            let s = x.as_str().ok_or("hot_reload: 'paths' must be a list of file paths")?;
            v.push(crate::agent::check_path(s, None)?);
        }
        e.sceneedit.hot.extra = v;
    }
    if let Some(s) = p.get("scene") {
        e.sceneedit.hot.scene = match s.as_str() {
            Some("") | None => None,
            Some(s) => Some(crate::agent::check_path(s, Some(&["json"]))?),
        };
    }
    let force = p.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
    let now = p.get("now").and_then(|v| v.as_bool()).unwrap_or(false) || force;
    let only: Option<Vec<PathBuf>> = if force { p.get("paths").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(PathBuf::from)).collect()) } else { None };
    let reloaded = if now {
        let r = poll(e, force, only.as_deref());
        if !r.is_empty() {
            e.agent.emit(e.time, "hot_reloaded", json!({"reloaded": r}));
        }
        Some(r)
    } else {
        None
    };
    let mut files: Vec<String> = e.sceneedit.hot.watcher.files().map(|f| f.display().to_string()).collect();
    files.sort();
    let h = &e.sceneedit.hot;
    Ok(json!({
        "enabled": h.enabled,
        "watching": files.len(),
        "files": files.into_iter().take(200).collect::<Vec<_>>(),
        "scene": h.scene.as_ref().map(|s| s.display().to_string()),
        "reloaded": reloaded,
        "last": h.last,
    }))
}

/// Delete `ids` and, with `delete_children`, everything below them. Without, the children go to the
/// deleted entity's parent and keep their place. Used by delete_entity / delete_entities.
pub fn delete_with_children(ents: &mut Vec<Entity>, ids: &HashSet<u32>, delete_children: bool) -> Vec<u32> {
    let gone: HashSet<u32> = if delete_children {
        let roots: Vec<u32> = ids.iter().copied().collect();
        xform::with_descendants(ents, &roots).into_iter().collect()
    } else {
        ids.clone()
    };
    let parent_of: HashMap<u32, u32> = ents.iter().map(|x| (x.id, x.parent)).collect();
    for x in ents.iter_mut().filter(|x| !gone.contains(&x.id) && gone.contains(&x.parent)) {
        let mut p = x.parent;
        let mut steps = 0;
        while p != 0 && gone.contains(&p) && steps < 100_000 {
            p = parent_of.get(&p).copied().unwrap_or(0);
            steps += 1;
        }
        x.parent = p;
    }
    ents.retain(|x| !gone.contains(&x.id));
    let mut v: Vec<u32> = gone.into_iter().collect();
    v.sort_unstable();
    v
}

// ------------------------------------------------------------------ the tools

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, arr, boolean, int, obj, string, vec3, Tool};
    vec![
        Tool::new("hierarchy", "editor", "The entity tree: id, name, mesh, tags and children. Compact for big worlds: limit the depth (deeper levels collapse to a descendant count), start at one root, or filter by text in name, mesh or tag (matches are shown with their ancestors).")
            .param(int("root", "Start at this entity (default: every top-level entity).").min(0.0))
            .param(int("depth", "Levels to show (1 = only the roots, with descendant counts).").range(1.0, 1000.0))
            .param(string("filter", "Only entities whose name, mesh or a tag contains this text (case-insensitive), with their ancestors."))
            .param(int("limit", "Most nodes to return (default 2000).").range(1.0, 100_000.0))
            .returns("{total, parented, returned, truncated, tree: [{id, name, mesh, tags?, children?, descendants?}]}")
            .run(hierarchy),
        Tool::new("set_parent", "editor", "Make entities children of another entity (parent 0 makes them top-level again). Children follow their parent wherever it moves (tools, scripts, physics). Loops are refused.")
            .param(arr("ids", "The entities to re-parent.").req())
            .param(int("parent", "The new parent's id, or 0 for none.").min(0.0).req())
            .param(boolean("keep_world", "true (default): they stay where they are. false: their position/rotation/scale are read as relative to the parent."))
            .returns("{ids, parent, keep_world}")
            .run(set_parent),
        Tool::new("select", "editor", "Set the editor selection that the Studio UI and agents share (event selection_changed). ids or filter replace it; add and remove change it; clear empties it first; children adds every descendant.")
            .param(arr("ids", "Select exactly these entities."))
            .param(obj("filter", "Select what query_entities would find: {ids?, tag?, name?, name_contains?, mesh?, near?, radius?, has_script?}."))
            .param(arr("add", "Add these ids to the selection."))
            .param(arr("remove", "Take these ids out of the selection."))
            .param(boolean("clear", "Empty the selection first."))
            .param(boolean("children", "Also select every descendant of the selected entities."))
            .returns("same as get_selection")
            .run(select),
        Tool::new("get_selection", "editor", "The selected entities: ids (last is the active one), their combined bounds (approximate: each entity's unit box through its transform) and the pivot transform_entities uses for \"center\".")
            .returns("{ids, count, active, bounds: {min, max, center, size}, pivot, entities}")
            .run(get_selection),
        Tool::new("transform_entities", "editor", "Move, rotate and scale entities like a gizmo does (default: the selection). Children follow. Rotation is Euler degrees [yaw, pitch, roll]; scale is a factor (number or [x,y,z]).")
            .param(arr("ids", "Entities to transform (default: the selection). Children of listed entities move with them."))
            .param(vec3("translate", "Offset in metres [x, y, z]."))
            .param(vec3("rotate", "Rotation [yaw, pitch, roll] in degrees."))
            .param(any("scale", "Scale factor: a number or [x, y, z]. Entities also spread from the pivot."))
            .param(any("pivot", "\"center\" (default: centre of the entities' positions), \"each\" (every entity around its own origin) or a point [x, y, z]."))
            .param(string("space", "world (default): along the world axes. local: along each entity's own axes.").choices(&["world", "local"]))
            .param(obj("snap", "{move: metres, angle: degrees, scale: step, absolute?: bool}. Rounds the deltas; with absolute: true rounds the resulting positions, angles and scales to the grid instead."))
            .returns("{count, children_moved, entities: [{id, position, rotation, scale}]}")
            .run(transform_entities),
        Tool::new("duplicate_entities", "editor", "Copy entities with everything below them (default: the selection). Copies keep the hierarchy; copied roots stay siblings of the originals. The copies become the selection.")
            .param(arr("ids", "Entities to copy (default: the selection)."))
            .param(vec3("offset", "Move the copies by [x, y, z] metres (default none)."))
            .param(boolean("select", "Select the copies (default true)."))
            .returns("{ids, roots, map: {old: new}}")
            .run(duplicate_entities),
        Tool::new("create_prefab", "editor", "Save entities (default: the selection) with their children, scripts, data, lights and materials as a reusable prefab in prefabs/<name>.json, relative to the first root's position. With several roots the first becomes the prefab's root.")
            .param(string("name", "Prefab name (letters, digits, _ - . and spaces).").req())
            .param(arr("ids", "Entities (default: the selection)."))
            .param(string("path", "Write here instead of prefabs/<name>.json (.json)."))
            .param(boolean("overwrite", "Replace an existing file (default true)."))
            .returns("{name, path, entities}")
            .run(create_prefab),
        Tool::new("spawn_prefab", "editor", "Place a copy of a prefab: root entity plus children, all tagged prefab:<name> and linked through data.prefab (for update_prefab). Without a position it lands on the ground in front of the player.")
            .param(string("name", "Prefab name (prefabs/<name>.json)."))
            .param(string("path", "Or the prefab file."))
            .param(vec3("position", "Where the prefab's root goes [x, y, z]."))
            .param(vec3("rotation", "Turn the whole prefab [yaw, pitch, roll] degrees."))
            .param(any("scale", "Scale the whole prefab: a number or [x, y, z]."))
            .param(boolean("snap_to_ground", "Put the root on the terrain; position[1] is then the height above it."))
            .param(boolean("select", "Select the new root."))
            .returns("{name, path, root, ids, position}")
            .run(spawn_prefab),
        Tool::new("list_prefabs", "editor", "The prefabs in prefabs/ (or another folder) with their entity count, root mesh and how many instances are in the world.")
            .param(string("dir", "Folder (default prefabs)."))
            .returns("{dir, prefabs: [{name, path, entities, root_mesh, instances}]}")
            .run(list_prefabs),
        Tool::new("update_prefab", "editor", "Push a prefab to every instance in the world. With from, first save that edited instance back to the prefab file. Fields an instance changed itself (overrides) are kept; nodes added to or removed from the prefab are added and removed.")
            .param(string("name", "Prefab name."))
            .param(string("path", "Or the prefab file."))
            .param(int("from", "Root id of an edited instance to save into the prefab first.").min(0.0))
            .returns("{path, instances, updated, added, removed, overrides_kept}")
            .run(update_prefab),
        Tool::new("hot_reload", "editor", "Reload files the world uses when they change on disk, without a restart: glTF/GLB models of entities (and their .bin and textures), .rhai files named by an entity's data.script_file, prefab files of instances, a scene file if given, and extra paths. Polled once a second; on by default. Event hot_reloaded.")
            .param(boolean("enabled", "Turn watching on or off."))
            .param(arr("paths", "Extra files to watch (replaces the previous list). With force: reload exactly these."))
            .param(string("scene", "Watch this scene file and load it again when it changes (\"\" stops)."))
            .param(boolean("now", "Check the files now instead of waiting for the next poll."))
            .param(boolean("force", "Reload every watched file (or the given paths) now, changed or not."))
            .returns("{enabled, watching, files, scene, reloaded: [{kind, path, ...}], last}")
            .run(hot_reload),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_hands_children_up_or_takes_them_along() {
        let mk = |id, parent| Entity { id, parent, ..Default::default() };
        let mut v = vec![mk(1, 0), mk(2, 1), mk(3, 2), mk(4, 3), mk(5, 0)];
        let gone = delete_with_children(&mut v, &[2].into_iter().collect(), false);
        assert_eq!(gone, vec![2]);
        assert_eq!(v.iter().find(|x| x.id == 3).unwrap().parent, 1);
        let gone = delete_with_children(&mut v, &[1].into_iter().collect(), true);
        assert_eq!(gone, vec![1, 3, 4]);
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn renumber_keeps_instance_nodes() {
        let mk = |id, parent| Entity { id, parent, ..Default::default() };
        let mut pf = prefab::Prefab { autbot_prefab: 1, name: "x".into(), pivot: [0.0; 3], entities: vec![mk(1, 0), mk(2, 1), mk(3, 2)] };
        // the instance had nodes 1, 4, and a new entity (0)
        renumber(&mut pf, &[1, 4, 0]);
        let ids: Vec<u32> = pf.entities.iter().map(|x| x.id).collect();
        assert_eq!(ids, vec![1, 4, 5]);
        assert_eq!(pf.entities[1].parent, 1);
        assert_eq!(pf.entities[2].parent, 4);
    }

    #[test]
    fn tool_params_validate() {
        let v = |tool: &str, p: Value| crate::tools::find(tool).unwrap().validate(&p);
        v("transform_entities", json!({"translate": [1, 0, 0], "pivot": "each", "space": "local", "snap": {"move": 0.5}})).unwrap();
        assert!(v("transform_entities", json!({"space": "screen"})).is_err());
        v("set_parent", json!({"ids": [1, 2], "parent": 0})).unwrap();
        assert!(v("set_parent", json!({"ids": [1]})).is_err());
        v("select", json!({"filter": {"tag": "house"}, "add": [3]})).unwrap();
        v("spawn_prefab", json!({"name": "house", "position": [1, 2, 3], "scale": 2})).unwrap();
        v("hot_reload", json!({"enabled": true, "now": true})).unwrap();
        for t in ["hierarchy", "set_parent", "select", "get_selection", "transform_entities", "duplicate_entities", "create_prefab", "spawn_prefab", "list_prefabs", "update_prefab", "hot_reload"] {
            assert_eq!(crate::tools::find(t).unwrap().category, "editor", "{t}");
        }
    }
}
