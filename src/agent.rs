//! Agent tooling built on top of the engine core: entity queries and bulk edits,
//! batch calls, raycasts and site search, camera paths and multi-view screenshots,
//! deterministic stepping and scripted play-tests with checks, recording, console
//! and event polling, profiling, script linting and scene diffing.
//!
//! Every function here is registered in `tools.rs`. World access goes through a
//! few helpers at the top (`ground`, `water_level`, `entity_pos`) so a change of
//! world model (for example to a sphere) only has to touch those.

use crate::api::{Reply, RpcError};
use crate::engine::Engine;
use crate::player::{Input, Mode};
use crate::scene::Entity;
use glam::{Mat4, Vec2, Vec3};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Instant;

// ---------------------------------------------------------------- world helpers

// Positions are in the local site frame of the body the player is on: x east,
// z south, y = height above the datum sphere. Near the site this behaves like the
// flat world the tools were written for; the planet's curvature is folded into
// the mapping (`Site::to_local` / `to_body`).

fn ground(e: &Engine, x: f32, z: f32) -> f32 {
    e.ground(x, z)
}

fn water_level(e: &Engine) -> f32 {
    e.water_level()
}

/// World position of an entity (applies snap_to_ground).
pub fn entity_pos(e: &Engine, ent: &Entity) -> Vec3 {
    let p = Vec3::from(ent.position);
    if ent.snap_to_ground { Vec3::new(p.x, ground(e, p.x, p.z) + p.y, p.z) } else { p }
}

fn slope_deg(e: &Engine, x: f32, z: f32) -> f32 {
    e.local_normal(x, z, 1.0).y.clamp(-1.0, 1.0).acos().to_degrees()
}

fn terrain_normal(e: &Engine, x: f32, z: f32) -> Vec3 {
    e.local_normal(x, z, 0.5)
}

fn forest_density(e: &Engine, x: f32, z: f32) -> f32 {
    e.local_forest_density(x, z)
}

/// Player feet in local coordinates.
fn ppos(e: &Engine) -> Vec3 {
    e.player_local().as_vec3()
}

/// Camera position in local coordinates.
fn peye(e: &Engine) -> Vec3 {
    e.site().to_local(e.player.eye()).as_vec3()
}

/// Compass yaw in radians (0 = north = -Z, pi/2 = east = +X).
fn pyaw(e: &Engine) -> f32 {
    e.yaw_deg().to_radians()
}

fn pspeed(e: &Engine) -> f32 {
    e.player.vel.length() as f32
}

/// View direction in local axes.
fn pforward(e: &Engine) -> Vec3 {
    let (yaw, pitch) = (pyaw(e), e.player.pitch);
    Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), -yaw.cos() * pitch.cos())
}

fn look_at(e: &mut Engine, target: Vec3) {
    let t = e.site().to_body(target.as_dvec3());
    e.player.look_at(t);
}

// ---------------------------------------------------------------- small JSON helpers

fn f(p: &Value, k: &str) -> Option<f32> {
    p.get(k).and_then(|v| v.as_f64()).map(|v| v as f32)
}

fn v3(p: &Value, k: &str) -> Option<Vec3> {
    p.get(k).and_then(|v| serde_json::from_value::<[f32; 3]>(v.clone()).ok()).map(Vec3::from)
}

fn r3(v: Vec3) -> Value {
    let r = |x: f32| ((x as f64) * 1000.0).round() / 1000.0;
    json!([r(v.x), r(v.y), r(v.z)])
}

fn r2(x: f32) -> f64 {
    ((x as f64) * 100.0).round() / 100.0
}

/// Reject paths that could reach other machines, and (for writes) anything that is
/// not one of the expected file types. Used for every path that arrives over the API.
pub fn check_path(path: &str, write_exts: Option<&[&str]>) -> Result<PathBuf, String> {
    let t = path.trim();
    if t.is_empty() {
        return Err("path is empty".into());
    }
    if t.contains('\0') {
        return Err("path contains a NUL character".into());
    }
    if crate::robust::is_network_path(t) {
        return Err(format!("network paths are not allowed: {t}"));
    }
    let pb = PathBuf::from(t);
    if let Some(exts) = write_exts {
        let ext = pb.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
        if !exts.contains(&ext.as_str()) {
            return Err(format!("path must end in {} (got '{t}')", exts.iter().map(|x| format!(".{x}")).collect::<Vec<_>>().join(" or ")));
        }
    }
    Ok(pb)
}

fn ensure_parent(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("cannot create folder {}: {e}", parent.display()))?;
        }
    Ok(())
}

fn abs_path(p: &Path) -> String {
    let s = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()).display().to_string();
    // Windows canonical paths start with \\?\ which confuses other tools
    s.strip_prefix(r"\\?\").map(String::from).unwrap_or(s)
}

// ---------------------------------------------------------------- state

pub struct Event {
    pub seq: u64,
    pub time: f64,
    pub kind: String,
    pub data: Value,
}

impl Event {
    fn json(&self) -> Value {
        let mut v = json!({"seq": self.seq, "time": (self.time * 1000.0).round() / 1000.0, "type": self.kind});
        if let (Some(m), Some(d)) = (v.as_object_mut(), self.data.as_object()) {
            for (k, x) in d {
                m.insert(k.clone(), x.clone());
            }
        }
        v
    }
}

struct Poll {
    since: u64,
    types: Option<Vec<String>>,
    limit: usize,
    deadline: f64,
    reply: Reply,
}

struct Recording {
    interval: f64,
    max: usize,
    t0: f64,
    next: f64,
    samples: Vec<Value>,
    last: Vec3,
    distance: f32,
}

const MAX_EVENTS: usize = 2000;

#[derive(Default)]
pub struct AgentState {
    events: VecDeque<Event>,
    next_seq: u64,
    dropped: u64,
    /// the entities as they stood in the list at the last tick
    known_ids: Vec<u32>,
    ids_buf: Vec<u32>,
    primed: bool,
    console_seen: u64,
    settings_json: String,
    stamps_ptr: usize,
    last_mode: Option<Mode>,
    was_on_ground: bool,
    was_in_water: bool,
    was_head_under: bool,
    waits: Vec<(f64, Reply, Value)>,
    polls: Vec<Poll>,
    recording: Option<Recording>,
    snapshots: HashMap<String, Value>,
    shot_counter: u32,
    /// Set while a HUD screenshot is being taken: measured ms per frame to show.
    pub capture_ms: Option<f32>,
    /// Simulation paused (pause menu or set_paused). step/play_test still advance.
    pub paused: bool,
    /// Seconds since start; keeps running while paused.
    pub clock: f64,
}

impl AgentState {
    /// Whether a list of `n` entities that ends with `last` is, by the look of it, the one of the last tick.
    pub fn knows_list(&self, n: usize, last: Option<u32>) -> bool {
        self.known_ids.len() == n && self.known_ids.last().copied() == last
    }

    /// Sequence number the next event will get.
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// Kind and data of every kept event from `since` on (for the engine's own listeners, such as audio).
    pub fn events_from(&self, since: u64) -> Vec<(String, Value)> {
        self.events.iter().filter(|ev| ev.seq >= since).map(|ev| (ev.kind.clone(), ev.data.clone())).collect()
    }

    pub fn emit(&mut self, time: f64, kind: &str, data: Value) {
        self.events.push_back(Event { seq: self.next_seq, time, kind: kind.to_string(), data });
        self.next_seq += 1;
        while self.events.len() > MAX_EVENTS {
            self.events.pop_front();
            self.dropped += 1;
        }
    }

    fn collect(&self, since: u64, types: &Option<Vec<String>>, limit: usize) -> Vec<Value> {
        self.events.iter().filter(|ev| ev.seq >= since && types.as_ref().is_none_or(|t| t.iter().any(|x| x == &ev.kind))).take(limit).map(|ev| ev.json()).collect()
    }

    fn events_reply(&self, since: u64, types: &Option<Vec<String>>, limit: usize) -> Value {
        let events = self.collect(since, types, limit);
        // next_seq: one past the last event returned, or the newest if nothing was cut off
        let next = if events.len() >= limit { events.last().and_then(|e| e["seq"].as_u64()).map(|s| s + 1).unwrap_or(self.next_seq) } else { self.next_seq };
        json!({"events": events, "next_seq": next, "dropped": self.dropped})
    }
}

/// Called once per engine update (also while paused). Turns world changes into
/// events, completes waits and long-polls, and samples the recorder.
pub fn tick(e: &mut Engine, dt: f32) {
    // children follow their parents, selection, hot reload (sceneedit)
    crate::sceneedit::tick(e, dt);
    e.agent.clock += dt as f64;
    let now = e.time;

    // script emits
    let emitted = std::mem::take(&mut e.scripts.ctx.borrow_mut().emitted);
    for (name, data) in emitted {
        e.agent.emit(now, "script_event", json!({"name": name, "data": data}));
    }

    // entities added / removed (covers the API, the console and scripts)
    let mut ids = std::mem::take(&mut e.agent.ids_buf);
    ids.clear();
    {
        let mut c = e.scripts.ctx.borrow_mut();
        ids.extend(c.entities.iter().map(|x| x.id));
        c.next_id = c.next_id.max(ids.iter().copied().max().unwrap_or(0));
    }
    if !e.agent.primed {
        e.agent.primed = true;
        e.agent.console_seen = e.console.total;
        e.agent.settings_json = serde_json::to_string(&e.settings).unwrap_or_default();
        e.agent.stamps_ptr = e.stamps_rev();
        e.agent.last_mode = Some(e.player.mode);
        e.agent.was_on_ground = e.player.on_ground;
    } else if ids != e.agent.known_ids {
        let crate::follow::Changes { added, removed } = crate::follow::changes(&e.agent.known_ids, &ids);
        if added.len() + removed.len() > 50 {
            e.agent.emit(now, "entities_changed", json!({"added": added.len(), "removed": removed.len(), "total": ids.len()}));
        } else {
            for (id, i) in added {
                let (name, mesh) = e.scripts.ctx.borrow().entities.get(i).map(|x| (x.name.clone(), x.mesh.clone())).unwrap_or_default();
                e.agent.emit(now, "entity_spawned", json!({"id": id, "name": name, "mesh": mesh}));
            }
            for id in removed {
                e.agent.emit(now, "entity_deleted", json!({"id": id}));
            }
        }
    }
    e.agent.ids_buf = std::mem::replace(&mut e.agent.known_ids, ids);

    // console lines
    if e.console.total > e.agent.console_seen {
        let new = (e.console.total - e.agent.console_seen) as usize;
        let start = e.console.log.len().saturating_sub(new);
        let lines: Vec<String> = e.console.log[start..].to_vec();
        let first_seq = e.console.total - lines.len() as u64;
        for (i, l) in lines.into_iter().enumerate() {
            let kind = if l.starts_with("[script]") && l.contains("error") { "script_error" } else { "console" };
            e.agent.emit(now, kind, json!({"text": l, "console_seq": first_seq + i as u64}));
        }
        e.agent.console_seen = e.console.total;
    }

    // settings and terrain. While the clock runs, time_of_day moves every frame: that is not a
    // change of settings, so it is left out of the comparison (and nothing is re-parsed per frame).
    let running = e.clock_rate() != 0.0;
    let sj = if running {
        let mut s = e.settings.clone();
        s.time_of_day = 0.0;
        serde_json::to_string(&s).unwrap_or_default()
    } else {
        serde_json::to_string(&e.settings).unwrap_or_default()
    };
    if sj != e.agent.settings_json {
        let old: Value = serde_json::from_str(&e.agent.settings_json).unwrap_or_default();
        let new: Value = serde_json::from_str(&sj).unwrap_or_default();
        let mut changed = serde_json::Map::new();
        if let (Some(o), Some(n)) = (old.as_object(), new.as_object()) {
            for (k, v) in n {
                // the day cycle moves time_of_day every frame; that is not an event
                if o.get(k) != Some(v) && !(k == "time_of_day" && running) {
                    changed.insert(k.clone(), v.clone());
                }
            }
        }
        if !changed.is_empty() {
            e.agent.emit(now, "settings_changed", json!({"changed": changed}));
        }
        e.agent.settings_json = sj;
    }
    let sp = e.stamps_rev();
    if sp != e.agent.stamps_ptr {
        e.agent.stamps_ptr = sp;
        e.agent.emit(now, "terrain_edited", json!({"edits": e.stamps.len()}));
    }

    // player
    if e.agent.last_mode != Some(e.player.mode) {
        e.agent.last_mode = Some(e.player.mode);
        e.agent.emit(now, "mode_changed", json!({"mode": e.player.mode}));
    }
    if e.player.on_ground && !e.agent.was_on_ground && e.player.mode == Mode::Walk {
        e.agent.emit(now, "landed", json!({"position": r3(ppos(e))}));
    }
    e.agent.was_on_ground = e.player.on_ground;
    let p = ppos(e);
    let in_water = e.player.in_water;
    if in_water != e.agent.was_in_water {
        e.agent.was_in_water = in_water;
        e.agent.emit(now, if in_water { "entered_water" } else { "left_water" }, json!({"position": r3(p)}));
    }
    let under = e.player.head_under_water;
    if under != e.agent.was_head_under {
        e.agent.was_head_under = under;
        e.agent.emit(now, if under { "submerged" } else { "surfaced" }, json!({"position": r3(p), "depth": r2(e.player.eye_depth.max(0.0))}));
    }

    // waits
    let clock = e.agent.clock;
    e.agent.waits.retain(|(until, reply, result)| {
        if clock >= *until {
            let _ = reply.send(Ok(result.clone()));
            false
        } else {
            true
        }
    });
    // long polls
    if !e.agent.polls.is_empty() {
        let polls = std::mem::take(&mut e.agent.polls);
        for poll in polls {
            let have = !e.agent.collect(poll.since, &poll.types, 1).is_empty();
            if have || clock >= poll.deadline {
                let _ = poll.reply.send(Ok(e.agent.events_reply(poll.since, &poll.types, poll.limit)));
            } else {
                e.agent.polls.push(poll);
            }
        }
    }

    // recorder
    let (pp, pyaw_deg, pspd) = (ppos(e), e.yaw_deg(), pspeed(e));
    if let Some(rec) = e.agent.recording.as_mut() {
        rec.distance += pp.distance(rec.last);
        rec.last = pp;
        if clock >= rec.next && rec.samples.len() < rec.max {
            rec.next = clock + rec.interval;
            rec.samples.push(json!({
                "t": ((clock - rec.t0) * 1000.0).round() / 1000.0, "position": r3(pp), "yaw_deg": r2(pyaw_deg),
                "speed": r2(pspd), "on_ground": e.player.on_ground, "mode": e.player.mode,
            }));
        }
    }
}

/// Hook run after every successful tool call.
pub fn after_call(e: &mut Engine, tool: &crate::tools::Tool, result: &Value) {
    let now = e.time;
    if tool.images {
        let paths = image_paths(result);
        if !paths.is_empty() {
            e.agent.emit(now, "screenshot", json!({"paths": paths}));
        }
    }
    if tool.name == "load_scene" {
        e.agent.emit(now, "scene_loaded", json!({"entities": result["entities"]}));
        // a scene load replaces everything; do not report each entity
        e.agent.known_ids = e.scripts.ctx.borrow().entities.iter().map(|x| x.id).collect();
    }
}

/// PNG paths in a tool result: `path`, and `images[].path`.
pub fn image_paths(result: &Value) -> Vec<String> {
    let mut out = vec![];
    if let Some(p) = result.get("path").and_then(|p| p.as_str()) {
        out.push(p.to_string());
    }
    if let Some(a) = result.get("images").and_then(|a| a.as_array()) {
        out.extend(a.iter().filter_map(|i| i.get("path").and_then(|p| p.as_str()).map(String::from)));
    }
    out.retain(|p| [".png", ".jpg", ".jpeg"].iter().any(|x| p.to_ascii_lowercase().ends_with(x)));
    out
}

// ---------------------------------------------------------------- logs and events

pub fn wait(e: &mut Engine, p: &Value, reply: Reply) {
    let secs = p["seconds"].as_f64().unwrap_or(1.0);
    e.agent.waits.push((e.agent.clock + secs, reply, json!({"waited": secs})));
}

pub fn poll_events(e: &mut Engine, p: &Value, reply: Reply) {
    let since = p["since"].as_u64().unwrap_or(0);
    let limit = p["limit"].as_u64().unwrap_or(200) as usize;
    let types: Option<Vec<String>> = match p.get("types") {
        Some(Value::Array(a)) => match a.iter().map(|t| t.as_str().map(String::from)).collect::<Option<Vec<_>>>() {
            Some(t) => Some(t),
            None => {
                let _ = reply.send(Err(RpcError::invalid_params("poll_events: 'types' must be a list of strings".into())));
                return;
            }
        },
        _ => None,
    };
    let timeout = p["timeout"].as_f64().unwrap_or(0.0);
    if timeout <= 0.0 || !e.agent.collect(since, &types, 1).is_empty() {
        let _ = reply.send(Ok(e.agent.events_reply(since, &types, limit)));
    } else {
        e.agent.polls.push(Poll { since, types, limit, deadline: e.agent.clock + timeout, reply });
    }
}

pub fn console_log(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let n = p["lines"].as_u64().unwrap_or(40) as usize;
    let since = p["since"].as_u64().unwrap_or(0);
    let needle = p["contains"].as_str().map(|s| s.to_lowercase());
    let base = e.console.total - e.console.log.len() as u64;
    let mut lines: Vec<Value> = e
        .console
        .log
        .iter()
        .enumerate()
        .map(|(i, l)| (base + i as u64, l))
        .filter(|(seq, l)| *seq >= since && needle.as_ref().is_none_or(|n| l.to_lowercase().contains(n)))
        .map(|(seq, l)| json!({"seq": seq, "text": l}))
        .collect();
    if lines.len() > n {
        lines.drain(0..lines.len() - n);
    }
    Ok(json!({"lines": lines, "next_seq": e.console.total}))
}

// ---------------------------------------------------------------- entities

#[derive(Default)]
struct Filter {
    ids: Option<HashSet<u32>>,
    tag: Option<String>,
    name: Option<String>,
    name_contains: Option<String>,
    mesh: Option<String>,
    near: Option<Vec3>,
    radius: f32,
    has_script: Option<bool>,
}

impl Filter {
    fn parse(p: &Value) -> Result<Filter, String> {
        const KEYS: &[&str] = &["ids", "tag", "name", "name_contains", "mesh", "near", "radius", "has_script"];
        let mut fl = Filter { radius: 50.0, ..Default::default() };
        let Some(map) = p.as_object() else { return Err("filter must be an object".into()) };
        // tolerate the paging/format keys of query_entities
        for k in map.keys() {
            if !KEYS.contains(&k.as_str()) && !["limit", "offset", "full", "include_unloaded"].contains(&k.as_str()) {
                return Err(format!("unknown filter key '{k}' (allowed: {})", KEYS.join(", ")));
            }
        }
        for prm in crate::tools::filter_params() {
            if let Some(v) = map.get(prm.name).filter(|v| !v.is_null()) {
                prm.check(v)?;
            }
        }
        if let Some(a) = map.get("ids").and_then(|v| v.as_array()) {
            let ids: Option<HashSet<u32>> = a.iter().map(|x| x.as_u64().map(|x| x as u32)).collect();
            fl.ids = Some(ids.ok_or("'ids' must be a list of entity ids")?);
        }
        let s = |k: &str| map.get(k).and_then(|v| v.as_str()).map(String::from);
        fl.tag = s("tag");
        fl.name = s("name");
        fl.name_contains = s("name_contains").map(|x| x.to_lowercase());
        fl.mesh = s("mesh");
        fl.near = v3(p, "near");
        if let Some(r) = f(p, "radius") {
            fl.radius = r;
            if fl.near.is_none() {
                return Err("'radius' needs 'near': [x,y,z]".into());
            }
        }
        fl.has_script = map.get("has_script").and_then(|v| v.as_bool());
        Ok(fl)
    }

    fn is_empty(&self) -> bool {
        self.ids.is_none() && self.tag.is_none() && self.name.is_none() && self.name_contains.is_none() && self.mesh.is_none() && self.near.is_none() && self.has_script.is_none()
    }

    fn matches(&self, ent: &Entity, world_pos: Vec3) -> bool {
        self.ids.as_ref().is_none_or(|s| s.contains(&ent.id))
            && self.tag.as_ref().is_none_or(|t| ent.tags.iter().any(|x| x == t))
            && self.name.as_ref().is_none_or(|n| &ent.name == n)
            && self.name_contains.as_ref().is_none_or(|n| ent.name.to_lowercase().contains(n))
            && self.mesh.as_ref().is_none_or(|m| &ent.mesh == m)
            && self.near.is_none_or(|c| c.distance(world_pos) <= self.radius)
            && self.has_script.is_none_or(|h| h != ent.script.is_empty())
    }
}

/// Matching entities with their world positions, nearest first when `near` is set. With `unloaded`, also the
/// entities kept in the world store (far cells): read from RAM or disk, so slower.
fn select(e: &Engine, fl: &Filter, unloaded: bool) -> Vec<(Entity, Vec3)> {
    let mut list: Vec<Entity> = e.scripts.ctx.borrow().entities.clone();
    if unloaded {
        match &fl.ids {
            // by id: only the cells that hold them
            Some(ids) => list.extend(e.world.store.get_many(ids.iter())),
            None => list.extend(e.world.store.all_entities().0),
        }
    }
    let mut out: Vec<(Entity, Vec3)> = list.into_iter().map(|ent| (entity_pos(e, &ent), ent)).filter(|(wp, ent)| fl.matches(ent, *wp)).map(|(wp, ent)| (ent, wp)).collect();
    if let Some(c) = fl.near {
        out.sort_by(|a, b| a.1.distance(c).total_cmp(&b.1.distance(c)));
    }
    out
}

fn short_entity(ent: &Entity, wp: Vec3, near: Option<Vec3>) -> Value {
    let mut v = json!({"id": ent.id, "name": ent.name, "mesh": ent.mesh, "position": ent.position, "world_position": r3(wp), "tags": ent.tags, "has_script": !ent.script.is_empty()});
    if let Some(c) = near {
        v["distance"] = json!(r2(c.distance(wp)));
    }
    v
}

/// Ids of the entities (live and, with `unloaded`, stored) matching a filter object (the keys of query_entities).
pub(crate) fn filter_ids(e: &Engine, filter: &Value, unloaded: bool) -> Result<Vec<u32>, String> {
    let fl = Filter::parse(filter)?;
    if fl.is_empty() {
        return Err("the filter is empty, which would match every entity".into());
    }
    Ok(select(e, &fl, unloaded).into_iter().map(|(ent, _)| ent.id).collect())
}

/// Do the filter tools reach unloaded entities? `include_unloaded` says; without it, only a filter by `ids` does.
fn include_unloaded(p: &Value, fl: &Filter) -> bool {
    p["include_unloaded"].as_bool().unwrap_or(fl.ids.is_some())
}

pub fn query_entities(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let fl = Filter::parse(p)?;
    let unloaded = p["include_unloaded"].as_bool().unwrap_or(false);
    let all = select(e, &fl, unloaded);
    let total = all.len();
    let limit = p["limit"].as_u64().unwrap_or(200) as usize;
    let offset = p["offset"].as_u64().unwrap_or(0) as usize;
    let full = p["full"].as_bool().unwrap_or(false);
    let entities: Vec<Value> = all
        .iter()
        .skip(offset)
        .take(limit)
        .map(|(ent, wp)| {
            let mut v = if full {
                let mut v = serde_json::to_value(ent).unwrap_or_default();
                v["world_position"] = r3(*wp);
                v
            } else {
                short_entity(ent, *wp, fl.near)
            };
            if unloaded && e.world.store.contains(ent.id) {
                v["unloaded"] = json!(true);
            }
            v
        })
        .collect();
    Ok(json!({"total": total, "returned": entities.len(), "entities": entities}))
}

fn guarded_filter(p: &Value, what: &str) -> Result<Filter, String> {
    let fl = Filter::parse(&p["filter"])?;
    if fl.is_empty() && p["all"].as_bool() != Some(true) {
        return Err(format!("{what}: the filter is empty, which would match every entity. Pass all: true if that is what you want."));
    }
    Ok(fl)
}

pub fn update_entities(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let fl = guarded_filter(p, "update_entities")?;
    let set = p.get("set").cloned().unwrap_or(json!({}));
    let translate = v3(p, "translate");
    if set.as_object().is_none_or(|m| m.is_empty()) && translate.is_none() {
        return Err("update_entities: pass 'set' and/or 'translate'".into());
    }
    if set.get("id").is_some() {
        return Err("update_entities: 'set' cannot change ids".into());
    }
    // validate once, before touching anything
    let tool = crate::tools::find("update_entity").ok_or("update_entity is not registered")?;
    let mut probe = set.clone();
    probe["id"] = json!(0);
    tool.validate(&probe).map_err(|m| m.replace("update_entity:", "update_entities: set:"))?;
    let mut updated = vec![];
    let unloaded = include_unloaded(p, &fl);
    // unloaded matches are changed where they are kept, a cell at a time
    if unloaded {
        if let Some(m) = set.get("mesh").and_then(|m| m.as_str()) {
            e.check_mesh(m)?;
        }
        if let Some(m) = set.get("material").and_then(|m| m.as_str()) {
            crate::physics::check_material(m)?;
        }
        let ids: HashSet<u32> = select(e, &fl, true).into_iter().map(|(ent, _)| ent.id).filter(|id| e.world.store.contains(*id)).collect();
        let changed = crate::world::edit_stored(e, &ids, |ent| {
            let mut v = serde_json::to_value(&*ent).map_err(|x| x.to_string())?;
            for (k, val) in set.as_object().into_iter().flatten() {
                v[k] = val.clone();
            }
            if let Some(t) = translate {
                let base = v3(&set, "position").unwrap_or(Vec3::from(ent.position));
                v["position"] = json!((base + t).to_array());
            }
            *ent = serde_json::from_value(v).map_err(|x| format!("update_entities: {x}"))?;
            ent.sanitize();
            Ok(true)
        })?;
        updated.extend(changed);
    }
    for (ent, _) in select(e, &fl, false) {
        let mut call = set.clone();
        call["id"] = json!(ent.id);
        if let Some(t) = translate {
            let base = v3(&set, "position").unwrap_or(Vec3::from(ent.position));
            call["position"] = json!((base + t).to_array());
        }
        e.api("update_entity", &call)?;
        updated.push(ent.id);
    }
    Ok(json!({"updated": updated, "count": updated.len()}))
}

pub fn delete_entities(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let fl = guarded_filter(p, "delete_entities")?;
    let ids: HashSet<u32> = select(e, &fl, include_unloaded(p, &fl)).into_iter().map(|(ent, _)| ent.id).collect();
    let mut deleted = crate::sceneedit::delete_with_children(&mut e.scripts.ctx.borrow_mut().entities, &ids, p["children"].as_str() == Some("delete"));
    // (and those world streaming has put away: their children, if any, stay where they are)
    crate::world::remove_ids(e, &ids);
    deleted.extend(ids.iter().copied());
    deleted.sort_unstable();
    deleted.dedup();
    Ok(json!({"count": deleted.len(), "deleted": deleted}))
}

pub fn batch(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let calls = p["calls"].as_array().ok_or("calls must be an array")?;
    if calls.len() > 5000 {
        return Err(format!("batch: at most 5000 calls per request (got {})", calls.len()));
    }
    let stop = p["stop_on_error"].as_bool().unwrap_or(true);
    let mut results = Vec::with_capacity(calls.len());
    let mut failed = 0;
    for (i, c) in calls.iter().enumerate() {
        let r = match c.get("method").and_then(|m| m.as_str()) {
            None => Err(RpcError::invalid_params(format!("calls[{i}] needs a 'method' string, for example {{\"method\": \"spawn_entity\", \"params\": {{\"mesh\": \"cube\"}}}}"))),
            Some("batch") => Err(RpcError::invalid_params("batch cannot contain batch".into())),
            Some(m) => crate::tools::call(e, m, c.get("params").unwrap_or(&Value::Null)),
        };
        match r {
            Ok(v) => results.push(json!({"ok": true, "result": v})),
            Err(err) => {
                failed += 1;
                results.push(json!({"ok": false, "index": i, "error": err.message, "code": err.code}));
                if stop {
                    break;
                }
            }
        }
    }
    Ok(json!({"ok": failed == 0, "count": calls.len(), "ran": results.len(), "failed": failed, "results": results}))
}

// ---------------------------------------------------------------- spatial queries

struct RayHit {
    t: f32,
    normal: Vec3,
}

/// Ray against a unit primitive under the entity's transform. `t` is in world units
/// because the ray direction is kept un-normalised in local space.
fn ray_entity(ent: &Entity, wp: Vec3, o: Vec3, d: Vec3, max_t: f32) -> Option<RayHit> {
    let tree = ent.mesh.starts_with("tree:");
    let scale = if tree { Vec3::new(0.6, 9.0, 0.6) * ent.scale[1].max(0.01) } else { Vec3::from(ent.scale) };
    let scale = if ent.mesh == "plane" { Vec3::new(scale.x, 0.02, scale.z) } else { scale };
    if scale.abs().min_element() < 1e-5 {
        return None;
    }
    let centre = if tree { wp + Vec3::Y * scale.y * 0.5 } else { wp };
    let m = Mat4::from_scale_rotation_translation(scale, ent.rotation_quat(), centre);
    let inv = m.inverse();
    let lo = inv.transform_point3(o);
    let ld = inv.transform_vector3(d);
    
    let t;
    let local_n = if ent.mesh == "sphere" {
        // |lo + t ld|^2 = 0.25
        let a = ld.length_squared();
        let b = 2.0 * lo.dot(ld);
        let c = lo.length_squared() - 0.25;
        let disc = b * b - 4.0 * a * c;
        if disc < 0.0 || a < 1e-12 {
            return None;
        }
        let s = disc.sqrt();
        let t0 = (-b - s) / (2.0 * a);
        let t1 = (-b + s) / (2.0 * a);
        t = if t0 >= 0.0 { t0 } else { t1 };
        if t < 0.0 || t > max_t {
            return None;
        }
        (lo + ld * t).normalize_or_zero()
    } else {
        let mut tmin = 0.0f32;
        let mut tmax = max_t;
        let mut axis = 1;
        let mut sign = 1.0;
        for i in 0..3 {
            if ld[i].abs() < 1e-9 {
                if lo[i].abs() > 0.5 {
                    return None;
                }
                continue;
            }
            let inv_d = 1.0 / ld[i];
            let (mut t0, mut t1) = ((-0.5 - lo[i]) * inv_d, (0.5 - lo[i]) * inv_d);
            let mut s = -1.0;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
                s = 1.0;
            }
            if t0 > tmin {
                tmin = t0;
                axis = i;
                sign = s;
            }
            tmax = tmax.min(t1);
            if tmin > tmax {
                return None;
            }
        }
        t = tmin;
        let mut n = Vec3::ZERO;
        n[axis] = sign;
        n
    };
    let normal = inv.transpose().transform_vector3(local_n).normalize_or_zero();
    Some(RayHit { t, normal })
}

/// March the terrain height field; returns the distance of the first crossing.
pub fn ray_terrain(e: &Engine, o: Vec3, d: Vec3, max_t: f32) -> Option<f32> {
    let mut t = 0.0f32;
    let above = |t: f32| {
        let p = o + d * t;
        p.y - ground(e, p.x, p.z)
    };
    let mut prev_t = 0.0;
    let mut prev_h = above(0.0);
    if prev_h < 0.0 {
        return Some(0.0);
    }
    for _ in 0..4000 {
        // step with the clearance, but never more than a few metres so thin ridges are not skipped
        let step = (prev_h * 0.5).clamp(0.25, 1.0 + t * 0.02);
        t = (t + step).min(max_t);
        let h = above(t);
        if h < 0.0 {
            let (mut a, mut b) = (prev_t, t);
            for _ in 0..24 {
                let m = 0.5 * (a + b);
                if above(m) < 0.0 { b = m } else { a = m }
            }
            return Some(0.5 * (a + b));
        }
        if t >= max_t {
            return None;
        }
        prev_t = t;
        prev_h = h;
    }
    None
}

/// How far one can see from `a` towards `b`: infinite, or the distance to the ground or the first solid block in
/// between (`skip` are entities to look through). Models are left out: their boxes are mostly air.
pub fn sight(e: &Engine, a: Vec3, b: Vec3, skip: &[u32]) -> f32 {
    let Some(d) = (b - a).try_normalize() else { return f32::INFINITY };
    let mut far = a.distance(b);
    let mut best = f32::INFINITY;
    if let Some(t) = ray_terrain(e, a, d, far) {
        far = t;
        best = t;
    }
    for ent in &e.scripts.ctx.borrow().entities {
        if !matches!(ent.mesh.as_str(), "cube" | "sphere" | "plane") || skip.contains(&ent.id) {
            continue;
        }
        if let Some(h) = ray_entity(ent, entity_pos(e, ent), a, d, far)
            && h.t > 0.0 {
                far = h.t;
                best = h.t;
            }
    }
    best
}

pub fn raycast(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let o = v3(p, "origin").unwrap_or_else(|| peye(e));
    let d = if let Some(d) = v3(p, "direction") {
        d
    } else if f(p, "yaw").is_some() || f(p, "pitch").is_some() {
        let yaw = f(p, "yaw").unwrap_or(e.yaw_deg()).to_radians();
        let pitch = f(p, "pitch").unwrap_or(0.0).to_radians();
        Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), -yaw.cos() * pitch.cos())
    } else {
        pforward(e)
    };
    let d = d.try_normalize().ok_or("raycast: direction has zero length")?;
    let max_t = f(p, "max_distance").unwrap_or(5000.0);
    let mut best: Option<(f32, Value)> = None;
    if let Some(t) = ray_terrain(e, o, d, max_t) {
        let hp = o + d * t;
        best = Some((t, json!({"hit": "terrain", "normal": r3(terrain_normal(e, hp.x, hp.z)), "slope_deg": r2(slope_deg(e, hp.x, hp.z))})));
    }
    if p["water"].as_bool().unwrap_or(true) && d.y.abs() > 1e-6 {
        let wl = water_level(e);
        let t = (wl - o.y) / d.y;
        let limit = best.as_ref().map(|b| b.0).unwrap_or(max_t);
        if t >= 0.0 && t < limit && o.y >= wl {
            best = Some((t, json!({"hit": "water", "normal": [0, 1, 0]})));
        }
    }
    if p["entities"].as_bool().unwrap_or(true) {
        let list: Vec<Entity> = e.scripts.ctx.borrow().entities.clone();
        for ent in &list {
            let limit = best.as_ref().map(|b| b.0).unwrap_or(max_t);
            let wp = entity_pos(e, ent);
            // cheap reject: bounding sphere
            let reach = Vec3::from(ent.scale).length() * if ent.mesh.starts_with("tree:") { 10.0 } else { 1.0 } + 1.0;
            let to = wp - o;
            let along = to.dot(d);
            if along < -reach || along > limit + reach || (to - d * along).length() > reach {
                continue;
            }
            if let Some(h) = ray_entity(ent, wp, o, d, limit) {
                let exact = matches!(ent.mesh.as_str(), "cube" | "sphere" | "plane");
                best = Some((h.t, json!({"hit": "entity", "normal": r3(h.normal), "entity": {"id": ent.id, "name": ent.name, "mesh": ent.mesh, "tags": ent.tags}, "exact": exact})));
            }
        }
    }
    Ok(match best {
        Some((t, mut v)) => {
            v["position"] = r3(o + d * t);
            v["distance"] = json!(((t as f64) * 1000.0).round() / 1000.0);
            v["origin"] = r3(o);
            v["direction"] = r3(d);
            v
        }
        None => json!({"hit": null, "origin": r3(o), "direction": r3(d), "max_distance": max_t}),
    })
}

pub fn find_sites(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let cx = f(p, "x").unwrap_or(ppos(e).x);
    let cz = f(p, "z").unwrap_or(ppos(e).z);
    let radius = f(p, "radius").unwrap_or(500.0);
    let count = p["count"].as_u64().unwrap_or(5) as usize;
    let max_slope = f(p, "max_slope_deg").unwrap_or(8.0);
    let (min_f, max_f) = (f(p, "min_forest").unwrap_or(0.0), f(p, "max_forest").unwrap_or(1.0));
    if min_f > max_f {
        return Err("find_sites: min_forest is larger than max_forest".into());
    }
    let clear = f(p, "clear_radius").unwrap_or(10.0);
    let spacing = f(p, "min_spacing").unwrap_or(clear * 2.0);
    let wl = water_level(e);
    let half = (e.site().radius * 1.5) as f32; // the local frame is only meaningful well short of the antipode
    let n = 3000;
    let mut cands: Vec<(f32, Value, Vec2)> = vec![];
    for i in 0..n {
        // golden-angle spiral: even coverage of the disc
        let a = i as f32 * 2.399_963;
        let r = radius * ((i as f32 + 0.5) / n as f32).sqrt();
        let (x, z) = (cx + a.cos() * r, cz + a.sin() * r);
        if x.abs() > half || z.abs() > half {
            continue;
        }
        let h = ground(e, x, z);
        // (above the sea, and out of any river that runs here)
        if h < wl + 0.5 || h < e.water_level_at(x, z) + 0.5 {
            continue;
        }
        let s = slope_deg(e, x, z);
        if s > max_slope {
            continue;
        }
        let dens = forest_density(e, x, z);
        if dens < min_f || dens > max_f {
            continue;
        }
        let (mut lo, mut hi) = (h, h);
        if clear > 0.0 {
            for k in 0..8 {
                let b = k as f32 * std::f32::consts::FRAC_PI_4;
                let hh = ground(e, x + b.cos() * clear, z + b.sin() * clear);
                lo = lo.min(hh);
                hi = hi.max(hh);
            }
            if lo < wl + 0.5 || (hi - lo) > 2.0 * clear * max_slope.to_radians().tan() + 0.05 {
                continue;
            }
        }
        cands.push((s + (hi - lo), json!({"x": r2(x), "z": r2(z), "height": r2(h), "slope_deg": r2(s), "forest_density": r2(dens), "height_range": r2(hi - lo), "distance": r2(r)}), Vec2::new(x, z)));
    }
    let found = cands.len();
    cands.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut picked: Vec<(Value, Vec2)> = vec![];
    for (_, v, pos) in cands {
        if picked.len() >= count {
            break;
        }
        if picked.iter().all(|(_, q)| q.distance(pos) >= spacing) {
            picked.push((v, pos));
        }
    }
    Ok(json!({"sites": picked.into_iter().map(|(v, _)| v).collect::<Vec<_>>(), "sampled": n, "candidates": found}))
}

// ---------------------------------------------------------------- camera and images

pub(crate) struct CamSave {
    pos: glam::DVec3,
    heading: glam::DVec3,
    up: glam::DVec3,
    pitch: f32,
    mode: Mode,
    vel: glam::DVec3,
    tod: f32,
}

pub(crate) fn cam_save(e: &Engine) -> CamSave {
    CamSave { pos: e.player.pos, heading: e.player.heading, up: e.player.up, pitch: e.player.pitch, mode: e.player.mode, vel: e.player.vel, tod: e.settings.time_of_day }
}

pub(crate) fn cam_restore(e: &mut Engine, s: &CamSave, restore_time: bool) {
    e.player.pos = s.pos;
    e.player.heading = s.heading;
    e.player.up = s.up;
    e.player.pitch = s.pitch;
    e.player.mode = s.mode;
    e.player.vel = s.vel;
    if restore_time {
        e.settings.time_of_day = s.tod;
    }
}

fn set_eye(e: &mut Engine, eye: Vec3) {
    // never put the camera under the ground
    let g = ground(e, eye.x, eye.z) + 0.3;
    let feet = Vec3::new(eye.x, eye.y.max(g) - e.player.eye_height, eye.z);
    e.set_player_local(feet.x as f64, feet.y as f64, feet.z as f64);
}

fn image_dir(e: &Engine, p: &Value) -> Result<PathBuf, String> {
    match p["dir"].as_str() {
        Some(d) => check_path(d, None),
        None => Ok(e.screenshot_dir.clone()),
    }
}

fn size(p: &Value) -> (u32, u32) {
    (p["width"].as_u64().unwrap_or(1280) as u32, p["height"].as_u64().unwrap_or(720) as u32)
}

/// Save a rendered image as PNG or JPEG (JPEG has no alpha: the image crate refuses RGBA for it).
pub fn save_image(img: &image::RgbaImage, path: &Path) -> image::ImageResult<()> {
    let jpeg = path.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("jpg") || x.eq_ignore_ascii_case("jpeg"));
    if jpeg { image::DynamicImage::ImageRgba8(img.clone()).to_rgb8().save(path) } else { img.save(path) }
}

/// Render the current view and save it. Returns the absolute path.
fn shoot(e: &mut Engine, w: u32, h: u32, path: &Path) -> Result<String, String> {
    e.settle(20.0);
    // (in third person too: from where the tool put the eye, not from behind the character)
    e.photo = (e.settings.view == "third").then(|| (e.player.eye(), e.player.forward()));
    let img = e.screenshot(w, h, false);
    e.photo = None;
    ensure_parent(path)?;
    save_image(&img, path).map_err(|err| format!("cannot save {}: {err}", path.display()))?;
    Ok(abs_path(path))
}

pub fn multi_view(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let target = if let Some(t) = v3(p, "target") {
        t
    } else if let Some(id) = p["entity"].as_u64() {
        let ent = e.scripts.ctx.borrow().entities.iter().find(|x| x.id as u64 == id).cloned().ok_or(format!("no entity {id}"))?;
        entity_pos(e, &ent)
    } else {
        ppos(e) + Vec3::Y
    };
    let dist = f(p, "distance").unwrap_or(15.0);
    let elev = f(p, "elevation").unwrap_or(25.0).to_radians();
    let default_views = json!(["north", "east", "south", "west", "top"]);
    let views = p.get("views").filter(|v| !v.is_null()).unwrap_or(&default_views).as_array().cloned().unwrap_or_default();
    if views.is_empty() || views.len() > 16 {
        return Err("multi_view: 'views' needs 1 to 16 entries".into());
    }
    // camera side -> compass bearing of the camera as seen from the target (0 = north = -Z)
    let mut plan = vec![];
    for v in &views {
        let name = v.as_str().ok_or("multi_view: views must be strings")?;
        let bearing: Option<f32> = match name {
            "north" => Some(0.0),
            "ne" => Some(45.0),
            "east" => Some(90.0),
            "se" => Some(135.0),
            "south" => Some(180.0),
            "sw" => Some(225.0),
            "west" => Some(270.0),
            "nw" => Some(315.0),
            "top" => None,
            other => return Err(format!("multi_view: unknown view '{other}' (north, east, south, west, ne, se, sw, nw, top)")),
        };
        plan.push((name.to_string(), bearing));
    }
    let dir = image_dir(e, p)?;
    let (w, h) = size(p);
    let save = cam_save(e);
    if let Some(t) = f(p, "time_of_day") {
        e.settings.time_of_day = t;
    }
    e.agent.shot_counter += 1;
    let run = e.agent.shot_counter;
    let mut images = vec![];
    let mut result = Ok(());
    for (name, bearing) in plan {
        let eye = match bearing {
            Some(b) => {
                let b = b.to_radians();
                // look down more steeply where the ground between the camera and the target would hide it
                // (a slope behind the target), as little as clears the line of sight by 2 m (W12)
                let (sx, sz) = (b.sin(), -b.cos());
                let mut el = elev;
                for i in 1..=12 {
                    let x = dist * i as f32 / 12.0 * elev.cos();
                    let g = e.ground(target.x + sx * x, target.z + sz * x);
                    el = el.max(((g + 2.0 - target.y) / x).atan());
                }
                let el = el.min(80f32.to_radians());
                target + Vec3::new(sx * el.cos(), el.sin(), sz * el.cos()) * dist
            }
            // a hair off vertical so "up" on screen is north
            None => target + Vec3::new(0.0, dist, dist * 0.01),
        };
        set_eye(e, eye);
        look_at(e, target);
        let path = dir.join(format!("view_{run:03}_{name}.png"));
        match shoot(e, w, h, &path) {
            Ok(abs) => images.push(json!({"view": name, "path": abs, "eye": r3(peye(e)), "yaw_deg": r2(e.yaw_deg()), "pitch_deg": r2(e.player.pitch.to_degrees())})),
            Err(err) => {
                result = Err(err);
                break;
            }
        }
    }
    cam_restore(e, &save, f(p, "time_of_day").is_none());
    result?;
    Ok(json!({"target": r3(target), "distance": dist, "width": w, "height": h, "images": images}))
}

fn catmull(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    let (t2, t3) = (t * t, t * t * t);
    0.5 * ((2.0 * p1) + (-p0 + p2) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2 + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let d = (b - a + 180.0).rem_euclid(360.0) - 180.0;
    a + d * t
}

pub fn camera_path(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let keys = p["keyframes"].as_array().ok_or("keyframes must be an array")?;
    if keys.len() < 2 || keys.len() > 200 {
        return Err("camera_path: needs 2 to 200 keyframes".into());
    }
    struct Key {
        pos: Vec3,
        yaw: Option<f32>,
        pitch: Option<f32>,
        look_at: Option<Vec3>,
    }
    let mut ks = vec![];
    for (i, k) in keys.iter().enumerate() {
        let m = k.as_object().ok_or(format!("keyframes[{i}] must be an object like {{\"position\": [x,y,z], \"yaw\": 90}}"))?;
        for key in m.keys() {
            if !["position", "yaw", "pitch", "look_at"].contains(&key.as_str()) {
                return Err(format!("keyframes[{i}]: unknown key '{key}' (position, yaw, pitch, look_at)"));
            }
        }
        let pos = v3(k, "position").ok_or(format!("keyframes[{i}] needs position: [x,y,z]"))?;
        if !pos.is_finite() {
            return Err(format!("keyframes[{i}]: position must be finite"));
        }
        ks.push(Key { pos, yaw: f(k, "yaw"), pitch: f(k, "pitch"), look_at: v3(k, "look_at") });
    }
    let frames = p["frames"].as_u64().unwrap_or(8) as usize;
    let (w, h) = size(p);
    let dir = image_dir(e, p)?;
    let prefix: String = p["prefix"].as_str().unwrap_or("path").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
    let prefix = if prefix.is_empty() { "path".to_string() } else { prefix };
    let save = cam_save(e);
    let mut images = vec![];
    let mut result = Ok(());
    let segs = ks.len() - 1;
    for fi in 0..frames {
        let u = fi as f32 / (frames - 1) as f32 * segs as f32;
        let s = (u.floor() as usize).min(segs - 1);
        let t = u - s as f32;
        let at = |i: isize| ks[i.clamp(0, segs as isize) as usize].pos;
        let si = s as isize;
        let pos = catmull(at(si - 1), at(si), at(si + 1), at(si + 2), t);
        set_eye(e, pos);
        let (a, b) = (&ks[s], &ks[s + 1]);
        if let (Some(la), Some(lb)) = (a.look_at, b.look_at) {
            look_at(e, la.lerp(lb, t));
        } else if let Some(l) = a.look_at.or(b.look_at).filter(|_| a.yaw.is_none() && b.yaw.is_none()) {
            look_at(e, l);
        } else if a.yaw.is_some() || b.yaw.is_some() {
            let ya = a.yaw.or(b.yaw).unwrap_or(0.0);
            let yb = b.yaw.or(a.yaw).unwrap_or(0.0);
            let pa = a.pitch.or(b.pitch).unwrap_or(0.0);
            let pb = b.pitch.or(a.pitch).unwrap_or(0.0);
            e.set_yaw_deg(lerp_angle(ya, yb, t));
            e.player.pitch = (pa + (pb - pa) * t).clamp(-89.0, 89.0).to_radians();
        } else {
            // look along the path
            let ahead = catmull(at(si - 1), at(si), at(si + 1), at(si + 2), (t + 0.05).min(1.0));
            let back = catmull(at(si - 1), at(si), at(si + 1), at(si + 2), (t - 0.05).max(0.0));
            if (ahead - back).length() > 1e-4 {
                let eye = peye(e);
                look_at(e, eye + (ahead - back));
            }
        }
        let path = dir.join(format!("{prefix}_{fi:03}.png"));
        match shoot(e, w, h, &path) {
            Ok(abs) => images.push(json!({"frame": fi, "path": abs, "eye": r3(peye(e)), "yaw_deg": r2(e.yaw_deg()), "pitch_deg": r2(e.player.pitch.to_degrees())})),
            Err(err) => {
                result = Err(err);
                break;
            }
        }
    }
    cam_restore(e, &save, true);
    result?;
    Ok(json!({"frames": images.len(), "width": w, "height": h, "images": images}))
}

// ---------------------------------------------------------------- profiling

/// Render `n` frames at the renderer's current size into an off-screen target and
/// return the wall time of each (CPU frame build + GPU, waited to completion).
pub fn time_frames(e: &mut Engine, w: u32, h: u32, n: usize) -> Vec<f32> {
    let tex = e.renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("profile"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: e.renderer.out_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let t0 = Instant::now();
        let fr = e.build_frame(w, h, false);
        e.renderer.render(&fr.as_frame(), &view);
        let _ = e.renderer.device.poll(wgpu::PollType::wait_indefinitely());
        out.push(t0.elapsed().as_secs_f32() * 1000.0);
    }
    out
}

pub fn profile(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let frames = p["frames"].as_u64().unwrap_or(60) as usize;
    let warmup = p["warmup"].as_u64().unwrap_or(5) as usize;
    let (ow, oh) = (e.renderer.width, e.renderer.height);
    let w = p["width"].as_u64().map(|v| v as u32).unwrap_or(ow);
    let h = p["height"].as_u64().map(|v| v as u32).unwrap_or(oh);
    if p["settle"].as_bool().unwrap_or(true) {
        e.settle(20.0);
    }
    if (w, h) != (ow, oh) {
        e.renderer.resize(w, h);
    }
    time_frames(e, w, h, warmup);
    let t0 = Instant::now();
    let fr = e.build_frame(w, h, false);
    let cpu_build = t0.elapsed().as_secs_f32() * 1000.0;
    drop(fr);
    let mut times = time_frames(e, w, h, frames);
    if (w, h) != (ow, oh) {
        e.renderer.resize(ow, oh);
    }
    times.sort_by(|a, b| a.total_cmp(b));
    let avg = times.iter().sum::<f32>() / times.len().max(1) as f32;
    // per-stage breakdown: GPU passes (when the GPU has timers) and CPU steps, smoothed
    let stage = |v: Vec<(&'static str, f32)>| v.into_iter().map(|(k, ms)| (k.to_string(), json!(r2(ms)))).collect::<serde_json::Map<_, _>>();
    let stages = json!({"gpu_ms": stage(e.renderer.perf.gpu_ms()), "cpu_ms": stage(e.renderer.perf.cpu_ms()), "gpu_timers": e.renderer.perf.gpu_available(),
                        "note": "cpu_ms includes the simulation steps (labels starting with 'sim') from the last frames the engine ran"});
    let pct = |q: f32| times[((times.len() as f32 * q) as usize).min(times.len() - 1)];
    e.renderer.stats.resident_tiles = e.forest.resident_tiles() as u32;
    e.renderer.stats.resident_instances = e.forest.instance_count() as u32;
    Ok(json!({
        "frames": frames, "resolution": [w, h],
        "avg_ms": r2(avg), "median_ms": r2(pct(0.5)), "p99_ms": r2(pct(0.99)), "min_ms": r2(times[0]), "max_ms": r2(times[times.len() - 1]),
        "fps": r2(1000.0 / avg.max(1e-4)),
        "cpu_frame_build_ms": r2(cpu_build),
        "stages": stages,
        "render": e.renderer.stats,
        "streaming": {"resident_tiles": e.forest.resident_tiles(), "pending_tiles": e.forest.pending_count(), "instances": e.forest.instance_count()},
        "entities": e.scripts.ctx.borrow().entities.len(),
        "gpu": e.renderer.adapter_name,
        "note": "Each frame is waited to completion, so this is the full frame cost without vsync. Other programs using the GPU add noise.",
    }))
}

// ---------------------------------------------------------------- simulation

fn run_updates(e: &mut Engine, frames: usize, dt: f32) {
    let was = e.agent.paused;
    e.agent.paused = false;
    for _ in 0..frames {
        e.update(dt);
        // (no frame is rendered between these updates: release queued writes and dropped buffers after each one,
        // for an update in which a traffic car gets or loses its body rebuilds the whole entity vertex buffer)
        e.renderer.flush_gpu();
    }
    e.agent.paused = was;
}

fn player_json(e: &Engine) -> Value {
    json!({"position": r3(ppos(e)), "yaw_deg": r2(e.yaw_deg()), "pitch_deg": r2(e.player.pitch.to_degrees()), "mode": e.player.mode, "on_ground": e.player.on_ground, "speed": r2(pspeed(e)),
           "in_water": e.player.in_water, "swimming": e.player.swimming, "head_under_water": e.player.head_under_water, "water_depth": r2(e.player.water_depth)})
}

pub fn step(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let dt = f(p, "dt").unwrap_or(1.0 / 60.0);
    let frames = match (p["frames"].as_u64(), f(p, "seconds")) {
        (Some(_), Some(_)) => return Err("step: pass either frames or seconds, not both".into()),
        (Some(n), None) => n as usize,
        (None, Some(s)) => (s / dt).round().max(1.0) as usize,
        (None, None) => 1,
    };
    if frames > 36_000 {
        return Err(format!("step: {frames} steps is too many for one call (limit 36000); use a larger dt or several calls"));
    }
    run_updates(e, frames, dt);
    Ok(json!({"frames": frames, "dt": dt, "advanced_seconds": r2(frames as f32 * dt), "sim_time": e.time, "player": player_json(e)}))
}

pub fn set_paused(e: &mut Engine, p: &Value) -> Result<Value, String> {
    e.agent.paused = p["paused"].as_bool().unwrap_or(false);
    Ok(json!({"paused": e.agent.paused}))
}

fn apply_look(e: &mut Engine, v: &Value) {
    if let Some(y) = f(v, "yaw") {
        e.set_yaw_deg(y);
    }
    if let Some(pt) = f(v, "pitch") {
        e.player.pitch = pt.clamp(-89.0, 89.0).to_radians();
    }
    if let Some(t) = v3(v, "look_at") {
        look_at(e, t);
    }
}

pub fn play_test(e: &mut Engine, p: &Value) -> Result<Value, String> {
    const STEP_KEYS: &[&str] = &["seconds", "forward", "right", "up", "run", "jump", "crouch", "sprint", "walk", "aim", "yaw", "pitch", "look_at", "command", "label"];
    let steps = p["steps"].as_array().ok_or("steps must be an array")?;
    if steps.is_empty() || steps.len() > 500 {
        return Err("play_test: needs 1 to 500 steps".into());
    }
    let dt = f(p, "dt").unwrap_or(1.0 / 60.0);
    // validate everything before changing the world
    let mut total = 0.0f32;
    for (i, s) in steps.iter().enumerate() {
        let m = s.as_object().ok_or(format!("steps[{i}] must be an object like {{\"seconds\": 2, \"forward\": 1}}"))?;
        for (k, v) in m {
            if !STEP_KEYS.contains(&k.as_str()) {
                let hint = crate::settings::suggest(k, STEP_KEYS.iter().copied()).map(|x| format!(" Did you mean '{x}'?")).unwrap_or_default();
                return Err(format!("steps[{i}]: unknown key '{k}'.{hint} Allowed: {}", STEP_KEYS.join(", ")));
            }
            let ok = match k.as_str() {
                "run" | "jump" | "crouch" | "sprint" | "walk" | "aim" => v.is_boolean(),
                "command" | "label" => v.is_string(),
                "look_at" => v3(s, "look_at").is_some(),
                _ => v.as_f64().is_some_and(|x| x.is_finite()),
            };
            if !ok {
                return Err(format!("steps[{i}]: '{k}' has the wrong type"));
            }
        }
        let secs = f(s, "seconds").unwrap_or(0.0);
        if !(0.0..=600.0).contains(&secs) {
            return Err(format!("steps[{i}]: seconds must be between 0 and 600"));
        }
        total += secs;
    }
    if total / dt > 200_000.0 {
        return Err(format!("play_test: {total} s at dt {dt} is too many steps for one call (limit 200000)"));
    }
    if let Some(c) = p.get("checks").filter(|c| !c.is_null()) {
        validate_checks(c)?;
    }
    if let Some(st) = p.get("start").filter(|s| !s.is_null()) {
        let m = st.as_object().ok_or("start must be an object")?;
        for k in m.keys() {
            if !["x", "y", "z", "yaw", "pitch", "look_at", "mode"].contains(&k.as_str()) {
                return Err(format!("start: unknown key '{k}' (x, y, z, yaw, pitch, look_at, mode)"));
            }
        }
        if let Some(md) = st.get("mode") {
            serde_json::from_value::<Mode>(md.clone()).map_err(|_| "start.mode must be walk, fly or noclip")?;
        }
    }

    let save = cam_save(e);
    let saved_input = e.input;
    if let Some(st) = p.get("start").filter(|s| !s.is_null()) {
        let here = ppos(e);
        let x = f(st, "x").unwrap_or(here.x);
        let z = f(st, "z").unwrap_or(here.z);
        let y = f(st, "y").unwrap_or_else(|| ground(e, x, z));
        e.set_player_local(x as f64, y as f64, z as f64);
        if let Some(md) = st.get("mode").and_then(|m| serde_json::from_value::<Mode>(m.clone()).ok()) {
            e.player.mode = md;
        }
        apply_look(e, st);
    }
    if p["settle"].as_bool().unwrap_or(true) {
        e.settle(10.0);
    }
    let console_start = e.console.total;
    let event_start = e.agent.next_seq;
    let t_start = e.time;
    let begin = ppos(e);
    let interval = 1.0 / f(p, "sample_hz").unwrap_or(4.0);
    let mut samples = vec![json!({"t": 0.0, "position": r3(ppos(e)), "speed": 0.0, "on_ground": e.player.on_ground})];
    let mut next_sample = interval;
    let mut t = 0.0f32;
    let mut distance = 0.0f32;
    let mut max_speed = 0.0f32;
    let mut step_reports = vec![];
    let was_paused = e.agent.paused;
    e.agent.paused = false;
    for s in steps {
        apply_look(e, s);
        let mut out = Value::Null;
        if let Some(cmd) = s["command"].as_str() {
            out = match e.exec(cmd) {
                Ok(o) => json!(o),
                Err(err) => json!(format!("error: {err}")),
            };
        }
        e.input = Input { forward: f(s, "forward").unwrap_or(0.0).clamp(-1.0, 1.0), right: f(s, "right").unwrap_or(0.0).clamp(-1.0, 1.0), up: f(s, "up").unwrap_or(0.0).clamp(-1.0, 1.0), run: s["run"].as_bool().unwrap_or(false), jump: s["jump"].as_bool().unwrap_or(false), crouch: s["crouch"].as_bool().unwrap_or(false), sprint: s["sprint"].as_bool().unwrap_or(false), walk: s["walk"].as_bool().unwrap_or(false), aim: s["aim"].as_bool().unwrap_or(false) };
        let from = ppos(e);
        let n = (f(s, "seconds").unwrap_or(0.0) / dt).round() as usize;
        for _ in 0..n {
            let before = ppos(e);
            e.update(dt);
            t += dt;
            distance += ppos(e).distance(before);
            max_speed = max_speed.max(pspeed(e));
            if t + 1e-6 >= next_sample && samples.len() < 5000 {
                next_sample += interval;
                samples.push(json!({"t": r2(t), "position": r3(ppos(e)), "speed": r2(pspeed(e)), "on_ground": e.player.on_ground}));
            }
        }
        let mut rep = json!({"seconds": r2(n as f32 * dt), "moved": r2(ppos(e).distance(from)), "end": r3(ppos(e)), "on_ground": e.player.on_ground});
        if let Some(l) = s["label"].as_str() {
            rep["label"] = json!(l);
        }
        if !out.is_null() {
            rep["command_output"] = out;
        }
        step_reports.push(rep);
    }
    e.input = Input::default();
    // one more tick so console lines and events from the last frame are collected
    tick(e, 0.0);
    e.agent.paused = was_paused;
    let checks = match p.get("checks").filter(|c| !c.is_null()) {
        Some(c) => run_checks(e, c, console_start)?,
        None => json!({"passed": true, "failed": 0, "results": []}),
    };
    let console: Vec<String> = {
        let new = (e.console.total - console_start) as usize;
        let start = e.console.log.len().saturating_sub(new);
        e.console.log[start..].to_vec()
    };
    let events = e.agent.collect(event_start, &None, 500);
    let fin = json!({"player": player_json(e), "ground_height": r2(ground(e, ppos(e).x, ppos(e).z)), "displacement": r2(ppos(e).distance(begin))});
    if p["restore"].as_bool().unwrap_or(false) {
        cam_restore(e, &save, false);
        e.input = saved_input;
    }
    Ok(json!({
        "passed": checks["passed"], "checks": checks, "steps": step_reports, "simulated_seconds": r2((e.time - t_start) as f32), "dt": dt,
        "distance": r2(distance), "max_speed": r2(max_speed), "samples": samples, "final": fin, "console": console, "events": events,
    }))
}

// ---------------------------------------------------------------- checks

const OPS: &[&str] = &["==", "!=", "<", "<=", ">", ">=", "contains"];

/// Walk a dotted path ("player.position.1") through JSON.
pub fn json_path<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = v;
    for part in path.split('.').filter(|s| !s.is_empty()) {
        cur = match cur {
            Value::Array(a) => a.get(part.parse::<usize>().ok()?)?,
            Value::Object(m) => m.get(part)?,
            _ => return None,
        };
    }
    Some(cur)
}

/// Compare two JSON values. Returns Err for a comparison that makes no sense.
pub fn compare(actual: &Value, op: &str, expected: &Value, tol: f64) -> Result<bool, String> {
    if let (Some(a), Some(b)) = (actual.as_f64(), expected.as_f64()) {
        return Ok(match op {
            "==" => (a - b).abs() <= tol,
            "!=" => (a - b).abs() > tol,
            "<" => a < b,
            "<=" => a <= b + tol,
            ">" => a > b,
            ">=" => a >= b - tol,
            _ => return Err(format!("op '{op}' does not work on numbers")),
        });
    }
    match op {
        "==" | "!=" => {
            let eq = match (actual, expected) {
                (Value::Array(a), Value::Array(b)) if a.len() == b.len() => a.iter().zip(b).all(|(x, y)| compare(x, "==", y, tol).unwrap_or(false)),
                _ => actual == expected,
            };
            Ok(eq == (op == "=="))
        }
        "contains" => match (actual, expected) {
            (Value::String(a), Value::String(b)) => Ok(a.contains(b.as_str())),
            (Value::Array(a), b) => Ok(a.iter().any(|x| compare(x, "==", b, tol).unwrap_or(false))),
            (Value::Object(a), Value::String(b)) => Ok(a.contains_key(b)),
            _ => Err("'contains' needs a string, array or object on the left".into()),
        },
        _ => Err(format!("cannot compare {actual} {op} {expected}: both sides must be numbers")),
    }
}

fn validate_checks(checks: &Value) -> Result<(), String> {
    let list = checks.as_array().ok_or("checks must be an array")?;
    if list.len() > 500 {
        return Err("at most 500 checks".into());
    }
    for (i, c) in list.iter().enumerate() {
        let m = c.as_object().ok_or(format!("checks[{i}] must be an object"))?;
        let kinds = ["state", "entity", "script", "near", "console_contains", "console_absent"];
        let n = kinds.iter().filter(|k| m.contains_key(**k)).count();
        // {entity, near} is one check (entity near a point)
        let n = if m.contains_key("entity") && m.contains_key("near") { n - 1 } else { n };
        if n != 1 {
            return Err(format!("checks[{i}] must have exactly one of: state, entity, script, near, console_contains, console_absent"));
        }
        for k in m.keys() {
            if !kinds.contains(&k.as_str()) && !["op", "value", "tolerance", "field", "within", "label"].contains(&k.as_str()) {
                return Err(format!("checks[{i}]: unknown key '{k}'"));
            }
        }
        if m.contains_key("state") || (m.contains_key("entity") && !m.contains_key("near")) {
            let op = m.get("op").and_then(|o| o.as_str()).ok_or(format!("checks[{i}] needs op: one of {}", OPS.join(" ")))?;
            if !OPS.contains(&op) {
                return Err(format!("checks[{i}]: unknown op '{op}' (one of {})", OPS.join(" ")));
            }
            if !m.contains_key("value") {
                return Err(format!("checks[{i}] needs a value to compare against"));
            }
            if m.contains_key("entity") && m.get("field").and_then(|x| x.as_str()).is_none() {
                return Err(format!("checks[{i}] needs field, for example \"position.1\" or \"data.hp\""));
            }
        }
        if m.contains_key("near") && (v3(c, "near").is_none() || f(c, "within").is_none()) {
            return Err(format!("checks[{i}]: near needs [x,y,z] and within: metres"));
        }
    }
    Ok(())
}

fn run_checks(e: &mut Engine, checks: &Value, console_from: u64) -> Result<Value, String> {
    validate_checks(checks)?;
    let state = e.state_json();
    let mut results = vec![];
    let mut failed = 0;
    for c in checks.as_array().into_iter().flatten() {
        let tol = c["tolerance"].as_f64().unwrap_or(1e-4);
        let op = c["op"].as_str().unwrap_or("==");
        let expected = c.get("value").cloned().unwrap_or(Value::Null);
        let (ok, actual, what): (Result<bool, String>, Value, String) = if let Some(path) = c["state"].as_str() {
            match json_path(&state, path) {
                Some(a) => (compare(a, op, &expected, tol), a.clone(), format!("state {path} {op} {expected}")),
                None => (Err(format!("get_state has no '{path}'")), Value::Null, format!("state {path}")),
            }
        } else if let Some(pt) = v3(c, "near") {
            let within = f(c, "within").unwrap_or(1.0);
            let (pos, who) = match c["entity"].as_u64() {
                Some(id) => match e.scripts.ctx.borrow().entities.iter().find(|x| x.id as u64 == id).cloned() {
                    Some(ent) => (Some(entity_pos(e, &ent)), format!("entity {id}")),
                    None => (None, format!("entity {id}")),
                },
                None => (Some(ppos(e)), "player".to_string()),
            };
            match pos {
                Some(pos) => {
                    let d = pos.distance(pt);
                    (Ok(d <= within), json!({"position": r3(pos), "distance": r2(d)}), format!("{who} within {within} m of {}", r3(pt)))
                }
                None => (Err(format!("{who} does not exist")), Value::Null, who),
            }
        } else if let Some(id) = c["entity"].as_u64() {
            let field = c["field"].as_str().unwrap_or("");
            let ent = e.scripts.ctx.borrow().entities.iter().find(|x| x.id as u64 == id).cloned();
            match ent {
                Some(ent) => {
                    let mut v = serde_json::to_value(&ent).unwrap_or_default();
                    v["world_position"] = r3(entity_pos(e, &ent));
                    match json_path(&v, field) {
                        Some(a) => (compare(a, op, &expected, tol), a.clone(), format!("entity {id} {field} {op} {expected}")),
                        None => (Err(format!("entity {id} has no field '{field}'")), Value::Null, format!("entity {id} {field}")),
                    }
                }
                None => (Err(format!("entity {id} does not exist")), Value::Null, format!("entity {id} {field}")),
            }
        } else if let Some(src) = c["script"].as_str() {
            match e.scripts.eval(src) {
                Ok(out) => {
                    let v: Value = serde_json::from_str(&out).unwrap_or(Value::String(out));
                    match v.as_bool() {
                        Some(b) => (Ok(b), v, format!("script: {src}")),
                        None => (Err("the script must evaluate to true or false".into()), v, format!("script: {src}")),
                    }
                }
                Err(err) => (Err(format!("script error: {err}")), Value::Null, format!("script: {src}")),
            }
        } else {
            let (needle, want) = match (c["console_contains"].as_str(), c["console_absent"].as_str()) {
                (Some(n), _) => (n, true),
                (_, Some(n)) => (n, false),
                _ => ("", true),
            };
            let new = (e.console.total.saturating_sub(console_from)) as usize;
            let start = e.console.log.len().saturating_sub(new);
            let hit = e.console.log[start..].iter().find(|l| l.to_lowercase().contains(&needle.to_lowercase())).cloned();
            (Ok(hit.is_some() == want), json!(hit), format!("console {} \"{needle}\"", if want { "contains" } else { "does not contain" }))
        };
        let passed = matches!(ok, Ok(true));
        if !passed {
            failed += 1;
        }
        let mut r = json!({"ok": passed, "check": what, "actual": actual});
        if let Some(l) = c["label"].as_str() {
            r["label"] = json!(l);
        }
        match ok {
            Err(m) => r["message"] = json!(m),
            Ok(false) => r["message"] = json!(format!("expected {}, got {}", r["check"].as_str().unwrap_or(""), r["actual"])),
            Ok(true) => {}
        }
        results.push(r);
    }
    Ok(json!({"passed": failed == 0, "failed": failed, "results": results}))
}

pub fn assert_state(e: &mut Engine, p: &Value) -> Result<Value, String> {
    run_checks(e, &p["checks"], 0)
}

// ---------------------------------------------------------------- recording

pub fn record_start(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let hz = p["hz"].as_f64().unwrap_or(10.0);
    let max = p["max_samples"].as_u64().unwrap_or(20_000) as usize;
    let clock = e.agent.clock;
    let replaced = e.agent.recording.is_some();
    e.agent.recording = Some(Recording { interval: 1.0 / hz, max, t0: clock, next: clock, samples: vec![], last: ppos(e), distance: 0.0 });
    Ok(json!({"recording": true, "hz": hz, "max_samples": max, "replaced_previous": replaced}))
}

pub fn record_stop(e: &mut Engine, _p: &Value) -> Result<Value, String> {
    let rec = e.agent.recording.take().ok_or("not recording; call record_start first")?;
    Ok(json!({"duration": r2((e.agent.clock - rec.t0) as f32), "distance": r2(rec.distance), "count": rec.samples.len(), "samples": rec.samples}))
}

// ---------------------------------------------------------------- scripts

pub fn list_scripts(e: &mut Engine, _p: &Value) -> Result<Value, String> {
    let globals: Vec<Value> = e.scripts.globals.iter().map(|(n, s)| json!({"name": n, "source": s, "error": e.scripts.last_error(&format!("global:{n}"))})).collect();
    let ents: Vec<Value> = e.scripts.ctx.borrow().entities.iter().filter(|x| !x.script.is_empty()).map(|x| json!({"id": x.id, "name": x.name, "lines": x.script.lines().count(), "error": e.scripts.last_error(&format!("entity:{}", x.id))})).collect();
    Ok(json!({"globals": globals, "entities": ents}))
}

pub fn lint_script(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let src = p["source"].as_str().unwrap_or("");
    let kind = p["kind"].as_str().unwrap_or("entity");
    Ok(crate::script::lint(&e.scripts.rhai, src, kind))
}

// ---------------------------------------------------------------- scenes

pub fn scene_snapshot(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let name = p["name"].as_str().unwrap_or("default").to_string();
    if name == "current" || name.to_ascii_lowercase().ends_with(".json") {
        return Err("snapshot names cannot be 'current' or end in .json".into());
    }
    if e.agent.snapshots.len() >= 32 && !e.agent.snapshots.contains_key(&name) {
        return Err("at most 32 snapshots are kept; reuse a name".into());
    }
    let scene = e.scene_json()?;
    let n = scene["entities"].as_array().map(|a| a.len()).unwrap_or(0);
    e.agent.snapshots.insert(name.clone(), scene);
    let mut names: Vec<&String> = e.agent.snapshots.keys().collect();
    names.sort();
    Ok(json!({"name": name, "entities": n, "snapshots": names}))
}

fn resolve_scene(e: &Engine, which: &str) -> Result<Value, String> {
    if which == "current" {
        return e.scene_json();
    }
    if let Some(s) = e.agent.snapshots.get(which) {
        return Ok(s.clone());
    }
    if which.to_ascii_lowercase().ends_with(".json") {
        let path = check_path(which, None)?;
        let text = std::fs::read_to_string(&path).map_err(|err| format!("cannot read {which}: {err}"))?;
        return serde_json::from_str(&text).map_err(|err| format!("{which} is not valid JSON: {err}"));
    }
    let mut names: Vec<&String> = e.agent.snapshots.keys().collect();
    names.sort();
    Err(format!("no snapshot named '{which}'. Snapshots: {names:?}. Use scene_snapshot first, or pass 'current' or a .json path."))
}

pub fn scene_diff(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let from = p["from"].as_str().unwrap_or("default");
    let to = p["to"].as_str().unwrap_or("current");
    let a = resolve_scene(e, from)?;
    let b = resolve_scene(e, to)?;
    let mut d = diff_scenes(&a, &b);
    d["from"] = json!(from);
    d["to"] = json!(to);
    Ok(d)
}

fn close(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() <= 1e-5 * x.abs().max(y.abs()).max(1.0),
            _ => x == y,
        },
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| close(p, q)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| close(v, w))),
        _ => a == b,
    }
}

fn diff_fields(a: &Value, b: &Value) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    let empty = serde_json::Map::new();
    let (ma, mb) = (a.as_object().unwrap_or(&empty), b.as_object().unwrap_or(&empty));
    for (k, v) in mb {
        match ma.get(k) {
            Some(old) if close(old, v) => {}
            old => {
                out.insert(k.clone(), json!({"from": old.cloned().unwrap_or(Value::Null), "to": v}));
            }
        }
    }
    for (k, v) in ma {
        if !mb.contains_key(k) {
            out.insert(k.clone(), json!({"from": v, "to": null}));
        }
    }
    out
}

/// Structural diff of two scene JSON documents (pure; no engine needed).
pub fn diff_scenes(a: &Value, b: &Value) -> Value {
    let empty = vec![];
    let ents = |v: &'_ Value| -> Vec<Value> { v["entities"].as_array().unwrap_or(&empty).clone() };
    let (ea, eb) = (ents(a), ents(b));
    let index = |l: &[Value]| -> HashMap<u64, Value> { l.iter().filter_map(|x| Some((x["id"].as_u64()?, x.clone()))).collect() };
    let (ia, ib) = (index(&ea), index(&eb));
    let short = |x: &Value| json!({"id": x["id"], "name": x["name"], "mesh": x["mesh"], "position": x["position"]});
    let mut added: Vec<Value> = eb.iter().filter(|x| x["id"].as_u64().is_some_and(|id| !ia.contains_key(&id))).map(short).collect();
    let mut removed: Vec<Value> = ea.iter().filter(|x| x["id"].as_u64().is_some_and(|id| !ib.contains_key(&id))).map(short).collect();
    let mut changed = vec![];
    for x in &eb {
        let Some(id) = x["id"].as_u64() else { continue };
        if let Some(old) = ia.get(&id) {
            let fields = diff_fields(old, x);
            if !fields.is_empty() {
                changed.push(json!({"id": id, "name": x["name"], "fields": fields}));
            }
        }
    }
    let by_id = |v: &Value| v["id"].as_u64().unwrap_or(0);
    added.sort_by_key(by_id);
    removed.sort_by_key(by_id);
    changed.sort_by_key(by_id);
    let settings = diff_fields(&a["settings"], &b["settings"]);
    let stamps = |v: &Value| -> Vec<Value> { v["terrain_edits"].as_array().unwrap_or(&empty).clone() };
    let (sa, sb) = (stamps(a), stamps(b));
    let common = sa.iter().zip(&sb).take_while(|(x, y)| close(x, y)).count();
    let scripts = |v: &Value| -> HashMap<String, String> { v["scripts"].as_array().unwrap_or(&empty).iter().filter_map(|s| Some((s["name"].as_str()?.to_string(), s["source"].as_str()?.to_string()))).collect() };
    let (ca, cb) = (scripts(a), scripts(b));
    let mut s_added: Vec<&String> = cb.keys().filter(|k| !ca.contains_key(*k)).collect();
    let mut s_removed: Vec<&String> = ca.keys().filter(|k| !cb.contains_key(*k)).collect();
    let mut s_changed: Vec<&String> = cb.iter().filter(|(k, v)| ca.get(*k).is_some_and(|o| o != *v)).map(|(k, _)| k).collect();
    s_added.sort();
    s_removed.sort();
    s_changed.sort();
    let player = diff_fields(&a["player"], &b["player"]);
    let terrain_same = sa.len() == sb.len() && common == sa.len();
    let identical = added.is_empty() && removed.is_empty() && changed.is_empty() && settings.is_empty() && terrain_same && s_added.is_empty() && s_removed.is_empty() && s_changed.is_empty() && player.is_empty();
    json!({
        "identical": identical,
        "summary": format!("{} added, {} removed, {} changed entities; {} settings; terrain edits {} -> {}; {} script changes{}",
            added.len(), removed.len(), changed.len(), settings.len(), sa.len(), sb.len(), s_added.len() + s_removed.len() + s_changed.len(), if player.is_empty() { "" } else { "; player moved" }),
        "entities": {"added": added, "removed": removed, "changed": changed, "count_from": ea.len(), "count_to": eb.len()},
        "settings": settings,
        "terrain_edits": {"count_from": sa.len(), "count_to": sb.len(), "unchanged_prefix": common, "removed": sa[common..].to_vec(), "added": sb[common..].to_vec()},
        "scripts": {"added": s_added, "removed": s_removed, "changed": s_changed},
        "player": player,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_rules() {
        assert!(check_path("out/a.png", Some(&["png"])).is_ok());
        assert!(check_path("C:/x/Scene.JSON", Some(&["json"])).is_ok());
        assert!(check_path("a.exe", Some(&["png"])).unwrap_err().contains("must end in .png"));
        assert!(check_path("startup.bat", Some(&["json"])).is_err());
        assert!(check_path("noext", Some(&["json"])).is_err());
        assert!(check_path(r"\\evil\share\a.json", Some(&["json"])).unwrap_err().contains("network"));
        assert!(check_path("//evil/share/a.json", None).is_err());
        assert!(check_path("", None).is_err());
        assert!(check_path("a\0.png", Some(&["png"])).is_err());
        assert!(check_path("models/tree.glb", None).is_ok());
    }

    #[test]
    fn json_path_walks_objects_and_arrays() {
        let v = json!({"player": {"position": [1.0, 2.0, 3.0], "mode": "walk"}, "fps": 60});
        assert_eq!(json_path(&v, "player.position.1"), Some(&json!(2.0)));
        assert_eq!(json_path(&v, "player.mode"), Some(&json!("walk")));
        assert_eq!(json_path(&v, "fps"), Some(&json!(60)));
        assert!(json_path(&v, "player.position.9").is_none());
        assert!(json_path(&v, "player.nope").is_none());
        assert!(json_path(&v, "fps.x").is_none());
    }

    #[test]
    fn compare_ops() {
        assert!(compare(&json!(1.00001), "==", &json!(1), 1e-3).unwrap());
        assert!(!compare(&json!(1.1), "==", &json!(1), 1e-3).unwrap());
        assert!(compare(&json!(5), ">", &json!(4.5), 0.0).unwrap());
        assert!(compare(&json!(5), "<=", &json!(5), 0.0).unwrap());
        assert!(compare(&json!("walk"), "==", &json!("walk"), 0.0).unwrap());
        assert!(compare(&json!("walk"), "!=", &json!("fly"), 0.0).unwrap());
        assert!(compare(&json!(true), "==", &json!(true), 0.0).unwrap());
        assert!(compare(&json!([1.0, 2.0]), "==", &json!([1, 2]), 1e-6).unwrap());
        assert!(compare(&json!("hello world"), "contains", &json!("lo w"), 0.0).unwrap());
        assert!(compare(&json!(["a", "b"]), "contains", &json!("b"), 0.0).unwrap());
        assert!(compare(&json!("a"), "<", &json!(1), 0.0).is_err());
        assert!(compare(&json!(1), "contains", &json!(1), 0.0).is_err());
    }

    #[test]
    fn checks_are_validated() {
        assert!(validate_checks(&json!([{"state": "fps", "op": ">", "value": 1}])).is_ok());
        assert!(validate_checks(&json!([{"script": "1 == 1", "label": "x"}])).is_ok());
        assert!(validate_checks(&json!([{"near": [0, 0, 0], "within": 2}])).is_ok());
        assert!(validate_checks(&json!([{"entity": 3, "near": [0, 0, 0], "within": 2}])).is_ok());
        assert!(validate_checks(&json!([{"entity": 3, "field": "data.hp", "op": "==", "value": 1}])).is_ok());
        assert!(validate_checks(&json!([{"state": "fps", "op": "~", "value": 1}])).unwrap_err().contains("unknown op"));
        assert!(validate_checks(&json!([{"state": "fps"}])).unwrap_err().contains("needs op"));
        assert!(validate_checks(&json!([{"state": "fps", "script": "true", "op": "==", "value": 1}])).unwrap_err().contains("exactly one"));
        assert!(validate_checks(&json!([{}])).is_err());
        assert!(validate_checks(&json!([{"near": [0, 0], "within": 2}])).is_err());
        assert!(validate_checks(&json!([{"state": "fps", "op": ">", "value": 1, "tolerence": 1}])).unwrap_err().contains("unknown key"));
        assert!(validate_checks(&json!({})).is_err());
    }

    #[test]
    fn filter_parsing_and_matching() {
        let ent = Entity { id: 7, name: "Lantern_A".into(), mesh: "sphere".into(), tags: vec!["light".into()], script: "fn update(dt) {}".into(), ..Default::default() };
        let m = |v: Value| Filter::parse(&v).unwrap().matches(&ent, Vec3::new(10.0, 0.0, 0.0));
        assert!(m(json!({})));
        assert!(m(json!({"tag": "light", "mesh": "sphere", "has_script": true})));
        assert!(!m(json!({"tag": "dark"})));
        assert!(m(json!({"name_contains": "lantern"})));
        assert!(!m(json!({"name": "lantern_a"})));
        assert!(m(json!({"ids": [1, 7]})));
        assert!(!m(json!({"ids": [1]})));
        assert!(m(json!({"near": [0, 0, 0], "radius": 10})));
        assert!(!m(json!({"near": [0, 0, 0], "radius": 9.9})));
        assert!(!m(json!({"has_script": false})));
        assert!(Filter::parse(&json!({"tga": "x"})).err().unwrap().contains("unknown filter key"));
        assert!(Filter::parse(&json!({"radius": 5})).err().unwrap().contains("needs 'near'"));
        assert!(Filter::parse(&json!({"ids": ["a"]})).is_err());
        assert!(Filter::parse(&json!({"tag": 5})).is_err());
        assert!(Filter::parse(&json!({})).unwrap().is_empty());
        assert!(!Filter::parse(&json!({"tag": "x"})).unwrap().is_empty());
    }

    #[test]
    fn ray_hits_primitives() {
        let cube = Entity { mesh: "cube".into(), scale: [2.0, 2.0, 2.0], ..Default::default() };
        let h = ray_entity(&cube, Vec3::ZERO, Vec3::new(-10.0, 0.0, 0.0), Vec3::X, 100.0).unwrap();
        assert!((h.t - 9.0).abs() < 1e-4, "{}", h.t);
        assert!((h.normal - Vec3::new(-1.0, 0.0, 0.0)).length() < 1e-4);
        assert!(ray_entity(&cube, Vec3::ZERO, Vec3::new(-10.0, 5.0, 0.0), Vec3::X, 100.0).is_none());
        assert!(ray_entity(&cube, Vec3::ZERO, Vec3::new(-10.0, 0.0, 0.0), Vec3::X, 5.0).is_none(), "beyond max distance");
        assert!(ray_entity(&cube, Vec3::ZERO, Vec3::new(-10.0, 0.0, 0.0), -Vec3::X, 100.0).is_none(), "pointing away");
        // rotated 45 degrees about Y: the corner is sqrt(2) from the centre
        let rot = Entity { mesh: "cube".into(), scale: [2.0, 2.0, 2.0], rotation: [45.0, 0.0, 0.0], ..Default::default() };
        let h = ray_entity(&rot, Vec3::ZERO, Vec3::new(-10.0, 0.0, 0.0), Vec3::X, 100.0).unwrap();
        assert!((h.t - (10.0 - 2f32.sqrt())).abs() < 1e-3, "{}", h.t);
        let sphere = Entity { mesh: "sphere".into(), scale: [4.0, 4.0, 4.0], ..Default::default() };
        let h = ray_entity(&sphere, Vec3::new(0.0, 10.0, 0.0), Vec3::new(0.0, 30.0, 0.0), -Vec3::Y, 100.0).unwrap();
        assert!((h.t - 18.0).abs() < 1e-3);
        assert!((h.normal - Vec3::Y).length() < 1e-3);
        assert!(ray_entity(&sphere, Vec3::new(0.0, 10.0, 0.0), Vec3::new(2.5, 30.0, 0.0), -Vec3::Y, 100.0).is_none());
        let flat = Entity { mesh: "cube".into(), scale: [1.0, 0.0, 1.0], ..Default::default() };
        assert!(ray_entity(&flat, Vec3::ZERO, Vec3::new(0.0, 5.0, 0.0), -Vec3::Y, 100.0).is_none(), "zero scale must not divide by zero");
    }

    #[test]
    fn spline_and_angles() {
        let (a, b) = (Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0));
        assert!((catmull(a, a, b, b, 0.0) - a).length() < 1e-5);
        assert!((catmull(a, a, b, b, 1.0) - b).length() < 1e-5);
        assert!((lerp_angle(350.0, 10.0, 0.5).rem_euclid(360.0) - 0.0).abs() < 1e-3, "takes the short way round");
        assert!((lerp_angle(0.0, 90.0, 0.5) - 45.0).abs() < 1e-4);
    }

    #[test]
    fn image_paths_from_results() {
        assert_eq!(image_paths(&json!({"path": "a.png"})), vec!["a.png"]);
        assert_eq!(image_paths(&json!({"images": [{"path": "a.png"}, {"path": "b.PNG"}, {"path": "c.jpg"}, {"x": 1}]})), vec!["a.png", "b.PNG", "c.jpg"]);
        assert!(image_paths(&json!({"path": "scene.json"})).is_empty());
        assert!(image_paths(&json!("x")).is_empty());
    }

    fn scene(entities: Value) -> Value {
        json!({"settings": {"seed": 1, "fov": 70.0}, "terrain_edits": [{"x": 1.0, "z": 2.0}], "entities": entities, "scripts": [{"name": "a", "source": "1"}], "player": {"position": [0.0, 0.0, 0.0], "yaw": 0.0}})
    }

    #[test]
    fn scene_diff_reports_each_kind_of_change() {
        let a = scene(json!([{"id": 1, "name": "a", "mesh": "cube", "position": [0.0, 0.0, 0.0], "color": [1.0, 0.0, 0.0]}, {"id": 2, "name": "b", "mesh": "cube", "position": [5.0, 0.0, 0.0]}]));
        assert_eq!(diff_scenes(&a, &a)["identical"], true);
        let mut b = scene(json!([{"id": 1, "name": "a", "mesh": "cube", "position": [0.0, 3.0, 0.0], "color": [1.0, 0.0, 0.0]}, {"id": 3, "name": "c", "mesh": "sphere", "position": [1.0, 1.0, 1.0]}]));
        b["settings"]["fov"] = json!(90.0);
        b["terrain_edits"] = json!([{"x": 1.0, "z": 2.0}, {"x": 9.0, "z": 9.0}]);
        b["scripts"] = json!([{"name": "a", "source": "2"}, {"name": "n", "source": "x"}]);
        b["player"]["yaw"] = json!(45.0);
        let d = diff_scenes(&a, &b);
        assert_eq!(d["identical"], false);
        assert_eq!(d["entities"]["added"][0]["id"], 3);
        assert_eq!(d["entities"]["removed"][0]["id"], 2);
        assert_eq!(d["entities"]["changed"][0]["id"], 1);
        assert_eq!(d["entities"]["changed"][0]["fields"]["position"]["to"], json!([0.0, 3.0, 0.0]));
        assert!(d["entities"]["changed"][0]["fields"].get("color").is_none());
        assert_eq!(d["settings"]["fov"]["to"], 90.0);
        assert_eq!(d["terrain_edits"]["added"].as_array().unwrap().len(), 1);
        assert_eq!(d["terrain_edits"]["unchanged_prefix"], 1);
        assert_eq!(d["scripts"]["changed"], json!(["a"]));
        assert_eq!(d["scripts"]["added"], json!(["n"]));
        assert_eq!(d["player"]["yaw"]["to"], 45.0);
    }

    #[test]
    fn scene_diff_ignores_float_noise_and_bad_input() {
        let a = scene(json!([{"id": 1, "position": [0.1, 0.2, 0.3]}]));
        let b = scene(json!([{"id": 1, "position": [0.1 + 1e-9, 0.2, 0.3]}]));
        assert_eq!(diff_scenes(&a, &b)["identical"], true);
        // not scenes at all: must not panic
        let d = diff_scenes(&json!(null), &json!({"entities": "nope"}));
        assert_eq!(d["identical"], true);
    }

    #[test]
    fn event_buffer_is_bounded_and_filtered() {
        let mut s = AgentState::default();
        for i in 0..(MAX_EVENTS + 10) {
            s.emit(i as f64, if i % 2 == 0 { "a" } else { "b" }, json!({"i": i}));
        }
        assert_eq!(s.events.len(), MAX_EVENTS);
        assert_eq!(s.dropped, 10);
        let r = s.events_reply(0, &None, 5);
        assert_eq!(r["events"].as_array().unwrap().len(), 5);
        assert_eq!(r["events"][0]["seq"], 10);
        assert_eq!(r["next_seq"], 15, "paging continues after the last returned event");
        let only_b = s.collect(0, &Some(vec!["b".into()]), 3);
        assert!(only_b.iter().all(|e| e["type"] == "b"));
        let tail = s.events_reply(s.next_seq, &None, 5);
        assert!(tail["events"].as_array().unwrap().is_empty());
        assert_eq!(tail["next_seq"], s.next_seq);
        assert_eq!(s.events_reply(s.next_seq - 1, &None, 5)["events"][0]["i"], MAX_EVENTS + 9);
    }
}
