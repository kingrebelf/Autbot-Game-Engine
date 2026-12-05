//! Engine glue for navigation and maps: the agent tools (`make_map`, `find_path`,
//! `nav_add`, `npc_behave`, `spawn_npc`, `set_minimap`, ...), the console commands
//! (`minimap`, `map`, `npc`), the per-frame NPC update and the in-game minimap.

use crate::engine::Engine;
use crate::maps::{self, style::Style, AreaSpec, Overlay, RouteLine};
use crate::nav::agents::{self, Agent, Behaviour, Event, State, Target};
use crate::nav::plan::{locate, End, Planner, Route};
use crate::nav::world::{Building, NavWorld, Obstacle, Place, RoadSpec, P2};
use crate::nav::{BodyProbe, Ground, Profile};
use crate::renderer::Glyph;
use crate::scene::Entity;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

// ------------------------------------------------------------------ state

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct MinimapCfg {
    pub enabled: bool,
    /// map style name or object (see map_styles)
    pub style: Value,
    /// metres from the centre to the edge
    pub radius_m: f32,
    /// fraction of the screen height
    pub size: f32,
    /// rotate with the player (heading up) instead of north up
    pub rotate: bool,
    pub round: bool,
    /// top-right, top-left, bottom-right, bottom-left
    pub corner: String,
    /// cells across (detail; each cell is one quad)
    pub cells: u32,
}

impl Default for MinimapCfg {
    fn default() -> Self {
        MinimapCfg { enabled: true, style: json!("minimal"), radius_m: 300.0, size: 0.26, rotate: false, round: true, corner: "bottom-right".into(), cells: 64 }
    }
}

#[derive(Default)]
struct MiniCache {
    center: [f32; 2],
    heading: f32,
    rev: u64,
    time: f64,
    body: usize,
    n: u32,
    colors: Vec<u32>,
    radius: f32,
}

#[derive(Default)]
pub struct NavState {
    /// navigation data per body name
    pub worlds: HashMap<String, NavWorld>,
    pub agents: BTreeMap<u32, Agent>,
    pub minimap: MinimapCfg,
    mini: MiniCache,
    mini_style: Option<(String, Style)>,
    /// set while the engine renders a still for an agent (no minimap in those)
    pub capturing: bool,
    pub frame: u64,
}

/// What is saved with a scene.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct NavSave {
    worlds: HashMap<String, NavWorld>,
    agents: Vec<AgentSave>,
    minimap: MinimapCfg,
}

#[derive(Serialize, Deserialize)]
struct AgentSave {
    id: u32,
    profile: Profile,
    behaviour: Behaviour,
    #[serde(default = "one")]
    pace: f32,
    #[serde(default)]
    foot_offset: f32,
}

fn one() -> f32 {
    1.0
}

pub fn save(e: &Engine) -> Value {
    let s = NavSave {
        worlds: e.nav.worlds.clone(),
        agents: e.nav.agents.values().map(|a| AgentSave { id: a.id, profile: a.profile.clone(), behaviour: a.behaviour.clone(), pace: a.pace, foot_offset: a.foot_offset }).collect(),
        minimap: e.nav.minimap.clone(),
    };
    serde_json::to_value(s).unwrap_or(Value::Null)
}

pub fn load(e: &mut Engine, v: &Value) -> Result<(), String> {
    let s: NavSave = serde_json::from_value(v.clone()).map_err(|er| format!("nav: {er}"))?;
    e.nav.worlds = s.worlds;
    for w in e.nav.worlds.values_mut() {
        w.reindex();
    }
    e.nav.agents.clear();
    for a in s.agents {
        let mut ag = Agent::new(a.id, a.profile, a.behaviour, a.foot_offset);
        ag.pace = a.pace;
        e.nav.agents.insert(a.id, ag);
    }
    e.nav.minimap = s.minimap;
    e.nav.mini = MiniCache::default();
    e.nav.mini_style = None;
    Ok(())
}

fn body_name(e: &Engine) -> String {
    e.cosmos.bodies[e.frame_body].def.name.clone()
}

fn world(e: &Engine) -> NavWorld {
    e.nav.worlds.get(&body_name(e)).cloned().unwrap_or_default()
}

fn world_mut(e: &mut Engine) -> &mut NavWorld {
    let n = body_name(e);
    e.nav.worlds.entry(n).or_default()
}

fn probe(e: &Engine) -> BodyProbe {
    e.probe(e.frame_body)
}

/// Entities with colliders on this body block paths (not the agents themselves).
fn refresh_obstacles(e: &mut Engine) {
    let fb = e.frame_body;
    let home = e.cosmos.home;
    let agents: std::collections::HashSet<u32> = e.nav.agents.keys().copied().collect();
    let obs: Vec<Obstacle> = {
        let c = e.scripts.ctx.borrow();
        let bn = e.cosmos.bodies[fb].def.name.clone();
        c.entities
            .iter()
            .filter(|x| x.collider && !agents.contains(&x.id) && (if x.body.is_empty() { fb == home } else { x.body == bn }))
            .map(|x| Obstacle { pos: [x.position[0], x.position[2]], radius: x.scale[0].max(x.scale[2]) * 0.5 })
            .collect()
    };
    let w = world_mut(e);
    w.entity_obstacles = obs;
    w.reindex_obstacles();
}

// ------------------------------------------------------------------ targets

fn entity_xyz(e: &Engine, ent: &Entity) -> [f32; 3] {
    let p = ent.position;
    if ent.snap_to_ground { [p[0], e.ground(p[0], p[2]) + p[1], p[2]] } else { p }
}

fn player_xyz(e: &Engine) -> [f32; 3] {
    let p = e.player_local();
    [p.x as f32, p.y as f32, p.z as f32]
}

fn find_entity(e: &Engine, id: u32) -> Option<Entity> {
    e.scripts.ctx.borrow().entities.iter().find(|x| x.id == id).cloned()
}

/// The room a "go to this building" trip ends in: where the front door opens.
fn front_room(b: &Building) -> Option<(i32, usize, P2)> {
    // Only the first entrance counts (same behaviour as before, written so clippy accepts it).
    let (lvl, di, _) = b.entrances().into_iter().next()?;
    let f = b.floor(lvl)?;
    let d = &f.doors[di];
    let name = d.rooms.iter().find(|r| *r != "outside")?;
    let ri = f.rooms.iter().position(|r| &r.name == name)?;
    Some((lvl, ri, f.rooms[ri].clamp_inside(d.pos, 1.5)))
}

/// Turn a target description into a trip end. Returns the end and a label.
fn resolve(e: &Engine, w: &NavWorld, v: &Value) -> Result<(End, String), String> {
    let p2 = |x: f64, z: f64| [x as f32, z as f32];
    match v {
        Value::Array(a) if a.len() == 2 || a.len() == 3 => {
            let n: Vec<f64> = a.iter().map(|x| x.as_f64().ok_or("coordinates must be numbers")).collect::<Result<_, _>>()?;
            let (p, y) = if n.len() == 2 { (p2(n[0], n[1]), None) } else { (p2(n[0], n[2]), Some(n[1] as f32)) };
            Ok((locate(w, p, y), format!("({:.0}, {:.0})", p[0], p[1])))
        }
        Value::Number(n) => {
            let id = n.as_u64().ok_or("an entity id must be a whole number")? as u32;
            let ent = find_entity(e, id).ok_or(format!("no entity {id}"))?;
            let q = entity_xyz(e, &ent);
            Ok((locate(w, [q[0], q[2]], Some(q[1])), if ent.name.is_empty() { format!("entity {id}") } else { ent.name }))
        }
        Value::String(s) if s == "player" || s == "me" => {
            let q = player_xyz(e);
            Ok((locate(w, [q[0], q[2]], Some(q[1])), "the player".into()))
        }
        Value::String(s) => {
            let pl = w.find_place(s).ok_or_else(|| {
                let names: Vec<&str> = w.places.iter().filter(|p| p.room.is_none()).map(|p| p.name.as_str()).take(30).collect();
                format!("no place called '{s}'. Places: {}{}", if names.is_empty() { "none yet (add some with nav_add)".to_string() } else { names.join(", ") }, if w.places.len() > 30 { ", ..." } else { "" })
            })?;
            place_end(w, pl)
        }
        Value::Object(m) => {
            if let Some(id) = m.get("entity") {
                return resolve(e, w, id);
            }
            if let Some(n) = m.get("place") {
                return resolve(e, w, n);
            }
            if let Some(b) = m.get("building").and_then(|x| x.as_str()) {
                let bi = w.building(b).ok_or_else(|| format!("no building '{b}'. Buildings: {}", w.buildings.iter().map(|x| x.id.as_str()).collect::<Vec<_>>().join(", ")))?;
                let bd = &w.buildings[bi];
                if let Some(r) = m.get("room").and_then(|x| x.as_str()) {
                    let want_floor = m.get("floor").and_then(|x| x.as_i64()).map(|x| x as i32);
                    for f in &bd.floors {
                        if want_floor.is_some_and(|wf| wf != f.level) {
                            continue;
                        }
                        if let Some(ri) = f.rooms.iter().position(|x| x.name.eq_ignore_ascii_case(r)) {
                            return Ok((End::In { building: bi, floor: f.level, room: ri, pos: f.rooms[ri].center() }, format!("{}/{}", bd.id, r)));
                        }
                    }
                    return Err(format!("building '{b}' has no room '{r}'"));
                }
                let (lvl, ri, pos) = front_room(bd).ok_or(format!("building '{b}' has no way in"))?;
                return Ok((End::In { building: bi, floor: lvl, room: ri, pos }, bd.id.clone()));
            }
            if let (Some(lat), Some(lon)) = (m.get("lat").and_then(|x| x.as_f64()), m.get("lon").and_then(|x| x.as_f64())) {
                let l = e.site().to_local(crate::universe::dir_from_latlon(lat, lon) * e.site().radius);
                return Ok((End::Out([l.x as f32, l.z as f32]), format!("lat {lat:.3} lon {lon:.3}")));
            }
            if let (Some(x), Some(z)) = (m.get("x").and_then(|x| x.as_f64()), m.get("z").and_then(|x| x.as_f64())) {
                let y = m.get("y").and_then(|x| x.as_f64()).map(|y| y as f32);
                return Ok((locate(w, p2(x, z), y), format!("({x:.0}, {z:.0})")));
            }
            Err("a target object needs x and z, lat and lon, entity, place, or building (and room)".into())
        }
        _ => Err("a target is [x, z], [x, y, z], {x, z}, {lat, lon}, an entity id, \"player\", a place name, or {building, room, floor}".into()),
    }
}

fn place_end(w: &NavWorld, pl: &Place) -> Result<(End, String), String> {
    if let Some(bid) = &pl.building {
        let bi = w.building(bid).ok_or("the place's building is gone")?;
        let b = &w.buildings[bi];
        if let (Some(fl), Some(room)) = (pl.floor, &pl.room) {
            let f = b.floor(fl).ok_or("the place's floor is gone")?;
            let ri = f.rooms.iter().position(|r| &r.name == room).ok_or("the place's room is gone")?;
            return Ok((End::In { building: bi, floor: fl, room: ri, pos: f.rooms[ri].center() }, pl.name.clone()));
        }
        if let Some((lvl, ri, pos)) = front_room(b) {
            return Ok((End::In { building: bi, floor: lvl, room: ri, pos }, pl.name.clone()));
        }
    }
    Ok((End::Out(pl.pos), pl.name.clone()))
}

fn target_value(t: &Target) -> Value {
    match t {
        Target::Point(p) => json!(p),
        Target::Name(n) => json!(n),
        Target::Entity(id) => json!(id),
    }
}

fn plan(e: &Engine, w: &NavWorld, profile: &Profile, from: &End, to: &End, cell: Option<f32>) -> Result<Route, String> {
    let g = probe(e);
    Planner { ground: &g, world: w, profile, cell }.plan(from, to)
}

fn route_json(r: &Route, max_points: usize) -> Value {
    let n = r.waypoints.len();
    let pts: Vec<Value> = if n <= max_points {
        r.waypoints.iter().map(|w| serde_json::to_value(w).unwrap()).collect()
    } else {
        // keep the ends, doors and stairs; thin the rest evenly
        let keep = |i: usize| i == 0 || i == n - 1 || r.waypoints[i].kind != "ground" && r.waypoints[i].kind != "road";
        let stride = (n / max_points.max(2)).max(1);
        r.waypoints.iter().enumerate().filter(|(i, _)| keep(*i) || i % stride == 0).map(|(_, w)| serde_json::to_value(w).unwrap()).collect()
    };
    json!({"waypoints": pts, "count": n, "length_m": (r.length_m * 10.0).round() / 10.0, "time_s": (r.time_s * 10.0).round() / 10.0, "legs": r.legs, "searched_nodes": r.searched_nodes, "terrain_samples": r.terrain_samples})
}

// ------------------------------------------------------------------ tools

pub fn find_path(e: &mut Engine, p: &Value) -> Result<Value, String> {
    refresh_obstacles(e);
    let w = world(e);
    let profile = Profile::resolve(p.get("profile").unwrap_or(&Value::Null))?;
    let (from, from_l) = match p.get("from") {
        Some(v) => resolve(e, &w, v)?,
        None => resolve(e, &w, &json!("player"))?,
    };
    let (to, to_l) = resolve(e, &w, p.get("to").ok_or("to is required")?)?;
    let cell = p.get("cell").and_then(|x| x.as_f64()).map(|x| x as f32);
    let t = std::time::Instant::now();
    let r = plan(e, &w, &profile, &from, &to, cell)?;
    let mut out = route_json(&r, p.get("max_points").and_then(|x| x.as_u64()).unwrap_or(400) as usize);
    out["from"] = json!(from_l);
    out["to"] = json!(to_l);
    out["profile"] = json!(profile.name);
    out["search_ms"] = json!((t.elapsed().as_secs_f64() * 1000.0).round());
    if p.get("show").and_then(|x| x.as_bool()).unwrap_or(false) {
        // drop marker cubes along the route so it can be seen in screenshots
        let pts: Vec<[f32; 3]> = r.waypoints.iter().map(|w| [w.x, w.y, w.z]).collect();
        let mut c = e.scripts.ctx.borrow_mut();
        let mut ids = vec![];
        for q in pts.iter().step_by((pts.len() / 60).max(1)) {
            c.next_id += 1;
            let id = c.next_id;
            c.entities.push(Entity { id, name: format!("route_{id}"), mesh: "sphere".into(), position: [q[0], q[1] + 0.6, q[2]], scale: [0.5; 3], color: [1.0, 0.85, 0.1], emissive: 2.0, tags: vec!["route_marker".into()], ..Default::default() });
            ids.push(id);
        }
        out["markers"] = json!({"ids": ids, "tag": "route_marker", "remove_with": "delete_entities {tag: \"route_marker\"}"});
    }
    Ok(out)
}

pub fn nav_add(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let mut added = json!({});
    let roads: Vec<RoadSpec> = match p.get("roads") {
        Some(v) => serde_json::from_value(v.clone()).map_err(|er| format!("roads: {er} (each road: {{points: [[x,z],...], kind?, width?, speed?, oneway?, bridge?, name?}})"))?,
        None => vec![],
    };
    let buildings: Vec<Building> = match p.get("buildings") {
        Some(v) => serde_json::from_value(v.clone()).map_err(|er| format!("buildings: {er}"))?,
        None => vec![],
    };
    let places: Vec<Place> = match p.get("places") {
        Some(v) => serde_json::from_value(v.clone()).map_err(|er| format!("places: {er} (each place: {{name, pos: [x,z], kind?}})"))?,
        None => vec![],
    };
    let obstacles: Vec<Obstacle> = match p.get("obstacles") {
        Some(v) => serde_json::from_value(v.clone()).map_err(|er| format!("obstacles: {er} (each: {{pos: [x,z], radius}})"))?,
        None => vec![],
    };
    // heights for building bases
    let bases: Vec<f32> = buildings.iter().map(|b| {
        let c = if b.footprint.len() >= 3 { b.center() } else {
            b.floors.first().and_then(|f| f.rooms.first()).map(|r| r.center()).unwrap_or([0.0; 2])
        };
        e.ground(c[0], c[1])
    }).collect();
    let w = world_mut(e);
    if !roads.is_empty() {
        let n = w.roads.add(&roads)?;
        added["road_segments"] = json!(n);
    }
    let mut nb = 0;
    for (b, base) in buildings.into_iter().zip(bases) {
        w.add_building(b, base)?;
        nb += 1;
    }
    if nb > 0 {
        added["buildings"] = json!(nb);
    }
    if !places.is_empty() {
        added["places"] = json!(places.len());
        for pl in places {
            w.places.retain(|x| x.name != pl.name);
            w.places.push(pl);
        }
    }
    if !obstacles.is_empty() {
        added["obstacles"] = json!(obstacles.len());
        w.obstacles.extend(obstacles);
    }
    w.reindex();
    Ok(json!({"added": added, "world": w.summary()}))
}

pub fn nav_clear(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let what = p.get("what").and_then(|x| x.as_str()).unwrap_or("all");
    let w = world_mut(e);
    match what {
        "all" => *w = NavWorld::default(),
        "roads" => w.roads = Default::default(),
        "buildings" => {
            w.buildings.clear();
            w.places.retain(|p| p.building.is_none());
        }
        "places" => w.places.clear(),
        "obstacles" => w.obstacles.clear(),
        o => return Err(format!("what: unknown '{o}' (all, roads, buildings, places, obstacles)")),
    }
    w.reindex();
    Ok(json!({"cleared": what, "world": w.summary()}))
}

pub fn nav_info(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let w = world(e);
    let detail = p.get("detail").and_then(|x| x.as_bool()).unwrap_or(false);
    let mut out = json!({
        "body": body_name(e),
        "world": w.summary(),
        "places": w.places.iter().filter(|p| detail || p.room.is_none()).map(|p| json!({"name": p.name, "kind": p.kind, "pos": p.pos})).collect::<Vec<_>>(),
        "buildings": w.buildings.iter().map(|b| json!({"id": b.id, "name": b.name, "kind": b.kind, "floors": b.floors.iter().map(|f| f.level).collect::<Vec<_>>(), "rooms": b.floors.iter().flat_map(|f| f.rooms.iter().map(|r| r.name.clone())).collect::<Vec<_>>()})).collect::<Vec<_>>(),
        "profiles": crate::nav::profile::PRESETS,
        "road_kinds": crate::nav::world::ROAD_KINDS,
        "npcs": e.nav.agents.len(),
    });
    if detail {
        out["roads"] = serde_json::to_value(&w.roads).unwrap();
    }
    Ok(out)
}

fn parse_behaviour(p: &Value, here: [f32; 2]) -> Result<Behaviour, String> {
    if let Some(b) = p.get("behaviour") {
        return serde_json::from_value(b.clone()).map_err(|er| format!("behaviour: {er}. Types: idle, go_to {{target}}, wander {{center, radius, pause}}, patrol {{points, looped, pause}}, schedule {{entries: [[hour, target], ...]}}, follow {{target, distance}}"));
    }
    let tgt = |v: &Value| -> Result<Target, String> { serde_json::from_value(v.clone()).map_err(|_| "targets in npc_behave are [x, z], a place name, \"player\" or an entity id".to_string()) };
    if let Some(t) = p.get("goto") {
        return Ok(Behaviour::GoTo { target: tgt(t)? });
    }
    if let Some(r) = p.get("wander") {
        let radius = r.as_f64().unwrap_or(30.0) as f32;
        let center = match p.get("center") {
            Some(c) => serde_json::from_value(c.clone()).map_err(|_| "center must be [x, z]")?,
            None => here,
        };
        return Ok(Behaviour::Wander { center, radius, pause: [2.0, 8.0] });
    }
    if let Some(pts) = p.get("patrol") {
        let points: Vec<Target> = pts.as_array().ok_or("patrol must be a list of targets")?.iter().map(tgt).collect::<Result<_, _>>()?;
        return Ok(Behaviour::Patrol { points, looped: p.get("looped").and_then(|x| x.as_bool()).unwrap_or(true), pause: p.get("pause").and_then(|x| x.as_f64()).unwrap_or(2.0) as f32 });
    }
    if let Some(s) = p.get("schedule") {
        let entries: Vec<(f32, Target)> = serde_json::from_value(s.clone()).map_err(|_| "schedule is [[hour, target], ...], for example [[8, \"market\"], [18, \"tavern\"], [22, \"home\"]]")?;
        return Ok(Behaviour::Schedule { entries });
    }
    if let Some(t) = p.get("follow") {
        return Ok(Behaviour::Follow { target: tgt(t)?, distance: p.get("distance").and_then(|x| x.as_f64()).unwrap_or(3.0) as f32 });
    }
    if p.get("stop").and_then(|x| x.as_bool()).unwrap_or(false) {
        return Ok(Behaviour::Idle);
    }
    Err("say what to do: goto, wander, patrol, schedule, follow, stop, or a full behaviour object".into())
}

fn ids_from(e: &Engine, p: &Value) -> Result<Vec<u32>, String> {
    let mut ids: Vec<u32> = vec![];
    if let Some(i) = p.get("id").and_then(|x| x.as_u64()) {
        ids.push(i as u32);
    }
    if let Some(a) = p.get("ids").and_then(|x| x.as_array()) {
        ids.extend(a.iter().filter_map(|x| x.as_u64()).map(|x| x as u32));
    }
    if let Some(t) = p.get("tag").and_then(|x| x.as_str()) {
        ids.extend(e.scripts.ctx.borrow().entities.iter().filter(|x| x.tags.iter().any(|g| g == t)).map(|x| x.id));
    }
    if let Some(n) = p.get("name").and_then(|x| x.as_str()) {
        ids.extend(e.scripts.ctx.borrow().entities.iter().filter(|x| x.name == n).map(|x| x.id));
    }
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return Err("which NPC? Give id, ids, tag or name".into());
    }
    Ok(ids)
}

fn attach(e: &mut Engine, id: u32, profile: Profile, beh: Behaviour, pace: f32) -> Result<(), String> {
    let ent = find_entity(e, id).ok_or(format!("no entity {id}"))?;
    let feet = if ent.snap_to_ground { ent.position[1] } else { ent.position[1] - e.ground(ent.position[0], ent.position[2]) };
    let foot = if ent.mesh.ends_with(".glb") || ent.mesh.ends_with(".gltf") || ent.mesh.starts_with("tree:") { feet.clamp(0.0, 2.0) } else { ent.scale[1] * 0.5 };
    {
        // the agent sets the height from now on
        let mut c = e.scripts.ctx.borrow_mut();
        if let Some(x) = c.entities.iter_mut().find(|x| x.id == id) {
            if x.snap_to_ground {
                x.snap_to_ground = false;
                x.position[1] += crate::engine::Engine::ground(e, x.position[0], x.position[2]);
            }
            x.dynamic = false;
        }
    }
    let mut a = Agent::new(id, profile, beh, foot);
    a.pace = pace;
    e.nav.agents.insert(id, a);
    Ok(())
}

pub fn npc_behave(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let ids = ids_from(e, p)?;
    let mut out = vec![];
    for id in ids {
        let ent = find_entity(e, id).ok_or(format!("no entity {id}"))?;
        let q = entity_xyz(e, &ent);
        let beh = parse_behaviour(p, [q[0], q[2]])?;
        let profile = match p.get("profile") {
            Some(v) => Profile::resolve(v)?,
            None => e.nav.agents.get(&id).map(|a| a.profile.clone()).unwrap_or_default(),
        };
        let pace = p.get("pace").and_then(|x| x.as_f64()).map(|x| x as f32).or(e.nav.agents.get(&id).map(|a| a.pace)).unwrap_or(1.0).clamp(0.05, 10.0);
        if matches!(beh, Behaviour::Idle) && p.get("remove").and_then(|x| x.as_bool()).unwrap_or(false) {
            e.nav.agents.remove(&id);
            out.push(json!({"id": id, "removed": true}));
            continue;
        }
        attach(e, id, profile, beh.clone(), pace)?;
        out.push(json!({"id": id, "behaviour": beh}));
    }
    Ok(json!({"npcs": out, "tip": "npc_state shows progress; poll_events reports npc_arrived and npc_failed"}))
}

pub fn spawn_npc(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let count = p.get("count").and_then(|x| x.as_u64()).unwrap_or(1).clamp(1, 500) as usize;
    let w = world(e);
    let at = match p.get("at") {
        Some(v) => resolve(e, &w, v)?.0.p2(),
        None => {
            let q = player_xyz(e);
            [q[0] + 4.0, q[2] - 4.0]
        }
    };
    let spread = p.get("spread").and_then(|x| x.as_f64()).unwrap_or(if count > 1 { 6.0 } else { 0.0 }) as f32;
    let profile = Profile::resolve(p.get("profile").unwrap_or(&Value::Null))?;
    let height = p.get("height").and_then(|x| x.as_f64()).unwrap_or(match profile.name.as_str() {
        "child" => 1.2,
        "deer" | "wolf" => 1.1,
        "horse" => 1.7,
        "car" | "cart" | "truck" => 1.6,
        "boat" => 1.2,
        _ => 1.8,
    }) as f32;
    let wide = (profile.radius * 2.0).max(0.4);
    let mesh = p.get("mesh").and_then(|x| x.as_str()).unwrap_or(if matches!(profile.name.as_str(), "car" | "cart" | "truck" | "boat") { "cube" } else { "cylinder" }).to_string();
    let color: [f32; 3] = p.get("color").and_then(|c| serde_json::from_value(c.clone()).ok()).unwrap_or([0.85, 0.55, 0.25]);
    let name = p.get("name").and_then(|x| x.as_str()).unwrap_or("npc").to_string();
    let tags: Vec<String> = p.get("tags").and_then(|t| serde_json::from_value(t.clone()).ok()).unwrap_or_default();
    let mut ids = vec![];
    for k in 0..count {
        let a = k as f32 * 2.399_963;
        let r = spread * ((k as f32 + 0.5) / count as f32).sqrt();
        let (x, z) = (at[0] + a.cos() * r, at[1] + a.sin() * r);
        let y = e.ground(x, z);
        let scale = if matches!(profile.name.as_str(), "car" | "truck" | "cart") { [wide, height * 0.8, wide * 2.2] } else { [wide, height, wide] };
        let id = {
            let mut c = e.scripts.ctx.borrow_mut();
            c.next_id = c.next_id.max(c.entities.iter().map(|x| x.id).max().unwrap_or(0)) + 1;
            let id = c.next_id;
            let mut all_tags = tags.clone();
            all_tags.push("npc".into());
            let nm = if count > 1 { format!("{name}_{}", k + 1) } else { name.clone() };
            c.entities.push(Entity { id, name: nm, mesh: mesh.clone(), position: [x, y + scale[1] * 0.5, z], scale, color, tags: all_tags, ..Default::default() });
            id
        };
        ids.push(id);
    }
    let beh_given = ["behaviour", "goto", "wander", "patrol", "schedule", "follow"].iter().any(|k| p.get(*k).is_some());
    for &id in &ids {
        let beh = if beh_given { parse_behaviour(p, at)? } else { Behaviour::Idle };
        attach(e, id, profile.clone(), beh, p.get("pace").and_then(|x| x.as_f64()).unwrap_or(1.0) as f32)?;
    }
    Ok(json!({"ids": ids, "profile": profile.name, "at": at}))
}

pub fn npc_state(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let want: Option<Vec<u32>> = if p.get("id").is_some() || p.get("ids").is_some() || p.get("tag").is_some() || p.get("name").is_some() { Some(ids_from(e, p)?) } else { None };
    let mut out = vec![];
    for (id, a) in &e.nav.agents {
        if want.as_ref().is_some_and(|w| !w.contains(id)) {
            continue;
        }
        let pos = find_entity(e, *id).map(|x| x.position);
        let remaining: f32 = if a.state == State::Moving && !a.route.is_empty() {
            let pos2 = pos.map(|q| [q[0], q[2]]).unwrap_or([0.0; 2]);
            let n = a.next.min(a.route.len() - 1);
            crate::nav::world::dist(pos2, a.route[n].p2()) + a.route[n..].windows(2).map(|w| crate::nav::world::dist(w[0].p2(), w[1].p2())).sum::<f32>()
        } else {
            0.0
        };
        out.push(json!({
            "id": id, "state": a.state, "behaviour": a.behaviour, "profile": a.profile.name, "goal": a.goal.as_ref().map(target_value),
            "position": pos, "remaining_m": (remaining * 10.0).round() / 10.0, "waypoints_left": a.route.len().saturating_sub(a.next), "reason": a.reason,
        }));
    }
    Ok(json!({"npcs": out}))
}

pub fn set_minimap(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let mut cur = serde_json::to_value(&e.nav.minimap).unwrap();
    for (k, v) in p.as_object().ok_or("expected an object")? {
        if cur.get(k).is_none() {
            return Err(format!("unknown minimap field '{k}'. Fields: enabled, style, radius_m, size, rotate, round, corner, cells"));
        }
        cur[k] = v.clone();
    }
    let m: MinimapCfg = serde_json::from_value(cur).map_err(|er| format!("minimap: {er}"))?;
    Style::resolve(&m.style)?;
    if !["top-right", "top-left", "bottom-right", "bottom-left"].contains(&m.corner.as_str()) {
        return Err("corner: top-right, top-left, bottom-right or bottom-left".into());
    }
    e.nav.minimap = MinimapCfg { radius_m: m.radius_m.clamp(20.0, 200_000.0), size: m.size.clamp(0.08, 0.9), cells: m.cells.clamp(16, 96), ..m };
    e.nav.mini = MiniCache::default();
    e.nav.mini_style = None;
    Ok(serde_json::to_value(&e.nav.minimap).unwrap())
}

pub fn map_styles(_e: &mut Engine, _p: &Value) -> Result<Value, String> {
    Ok(Style::catalogue())
}

fn markers(p: &Value) -> Result<Vec<maps::Marker>, String> {
    match p.get("markers") {
        Some(v) => serde_json::from_value(v.clone()).map_err(|er| format!("markers: {er} (each: {{pos: [x,z] or lat/lon, label, icon, color, size}})")),
        None => Ok(vec![]),
    }
}

pub fn make_map(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let kind = p.get("kind").and_then(|x| x.as_str()).unwrap_or("area");
    let st = Style::resolve(p.get("style").unwrap_or(&Value::Null))?;
    let width = p.get("width").and_then(|x| x.as_u64()).unwrap_or(1024).clamp(64, 4096) as u32;
    let height = p.get("height").and_then(|x| x.as_u64()).unwrap_or(width as u64).clamp(64, 4096) as u32;
    let title = p.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let t0 = std::time::Instant::now();
    refresh_obstacles(e);
    let w = world(e);
    let g = probe(e);
    let pl = player_xyz(e);
    let yaw = e.yaw_deg();
    let show_npcs = p.get("npcs").and_then(|x| x.as_bool()).unwrap_or(true);
    let show_player = p.get("player").and_then(|x| x.as_bool()).unwrap_or(true);
    let mut ov = Overlay { markers: markers(p)?, ..Default::default() };
    if show_player {
        ov.player = Some(([pl[0], pl[2]], yaw));
        let (lat, lon) = crate::universe::latlon_from_dir(e.player.pos);
        ov.player_ll = Some([lat, lon]);
    }
    if show_npcs {
        let c = e.scripts.ctx.borrow();
        for id in e.nav.agents.keys() {
            if let Some(x) = c.entities.iter().find(|x| x.id == *id) {
                ov.npcs.push(([x.position[0], x.position[2]], if p.get("npc_names").and_then(|x| x.as_bool()).unwrap_or(false) { x.name.clone() } else { String::new() }));
            }
        }
    }
    // routes: {from?, to, profile?, color?, label?} or {points: [[x,z],...]}
    let mut route_info = vec![];
    if let Some(rs) = p.get("routes").and_then(|x| x.as_array()) {
        for r in rs {
            let color = match r.get("color") {
                Some(c) => Some(serde_json::from_value::<maps::style::Col>(c.clone()).map_err(|er| format!("route color: {er}"))?.0),
                None => None,
            };
            let label = r.get("label").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if let Some(pts) = r.get("points") {
                let points: Vec<[f32; 2]> = serde_json::from_value(pts.clone()).map_err(|_| "route points are [[x,z],...]")?;
                ov.routes.push(RouteLine { points, color, label });
                continue;
            }
            let profile = Profile::resolve(r.get("profile").unwrap_or(&Value::Null))?;
            let (from, _) = resolve(e, &w, r.get("from").unwrap_or(&json!("player")))?;
            let (to, to_l) = resolve(e, &w, r.get("to").ok_or("each route needs `to` (or `points`)")?)?;
            let route = plan(e, &w, &profile, &from, &to, None)?;
            route_info.push(json!({"to": to_l, "length_m": route.length_m.round(), "time_s": route.time_s.round(), "legs": route.legs}));
            ov.routes.push(RouteLine { points: route.waypoints.iter().map(|w| w.p2()).collect(), color, label });
        }
    }
    let (cv, georef) = match kind {
        "area" | "local" | "region" | "city" | "town" => {
            let (center, _) = match p.get("center") {
                Some(v) => resolve(e, &w, v).map(|(en, l)| (en.p2(), l))?,
                None => match (p.get("x").and_then(|x| x.as_f64()), p.get("z").and_then(|x| x.as_f64())) {
                    (Some(x), Some(z)) => ([x as f32, z as f32], String::new()),
                    _ => ([pl[0], pl[2]], String::new()),
                },
            };
            let size = p.get("size").and_then(|x| x.as_f64()).unwrap_or(1000.0).clamp(10.0, 2.0e6) as f32;
            let spec = AreaSpec {
                center,
                size_m: size,
                width,
                height,
                title: title.clone(),
                heading: p.get("heading").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
                labels: p.get("labels").and_then(|x| x.as_bool()).unwrap_or(true),
                plans_below_mpp: p.get("plans_below_mpp").and_then(|x| x.as_f64()).unwrap_or(0.12) as f32,
                bare: false,
            };
            maps::render_area(&g, &w, &spec, &st, &ov)
        }
        "world" | "globe" | "planet" => {
            let (plat, plon) = crate::universe::latlon_from_dir(e.player.pos);
            let center = [p.get("lat").and_then(|x| x.as_f64()).unwrap_or(plat), p.get("lon").and_then(|x| x.as_f64()).unwrap_or(plon)];
            let projection = p.get("projection").and_then(|x| x.as_str()).unwrap_or(if kind == "globe" { "globe" } else if width as f32 >= height as f32 * 1.6 { "flat" } else { "globe" }).to_string();
            let t = if title.is_empty() { body_name(e) } else { title.clone() };
            let site = g.site();
            let places: Vec<([f64; 2], String)> = w.places.iter().filter(|x| x.room.is_none()).map(|x| {
                let (la, lo) = crate::universe::latlon_from_dir(site.dir(x.pos[0] as f64, x.pos[1] as f64));
                ([la, lo], x.name.clone())
            }).take(60).collect();
            maps::render_world(&g, &places, &maps::WorldSpec { projection, center, width, height, title: t, graticule: p.get("graticule").and_then(|x| x.as_f64()).unwrap_or(30.0) }, &st, &ov)?
        }
        "system" | "solar_system" => {
            let bodies = system_bodies(e);
            let name = e.cosmos.universe.system().map(|s| s.name.clone()).unwrap_or_default();
            let t = if title.is_empty() { if name.is_empty() { "Star system".into() } else { format!("The {name} system") } } else { title.clone() };
            maps::render_system(&bodies, &maps::SystemSpec { width, height, title: t, scale: p.get("scale").and_then(|x| x.as_str()).unwrap_or("log").into(), labels: p.get("labels").and_then(|x| x.as_bool()).unwrap_or(true) }, &st)
        }
        "galaxy" => {
            let u = &e.cosmos.universe;
            let gi = u.active[0].min(u.galaxies.len().saturating_sub(1));
            let gal = u.galaxies.get(gi).ok_or("the universe has no galaxy")?;
            let info = maps::GalaxyInfo {
                name: if gal.name.is_empty() { "Galaxy".into() } else { gal.name.clone() },
                systems: gal.systems.iter().enumerate().map(|(i, s)| (if s.name.is_empty() { format!("System {}", i + 1) } else { s.name.clone() }, s.position, i == u.active[1])).collect(),
                radius_ly: p.get("radius_ly").and_then(|x| x.as_f64()).unwrap_or(50_000.0),
                arms: p.get("arms").and_then(|x| x.as_u64()).unwrap_or(4) as u32,
                seed: p.get("seed").and_then(|x| x.as_u64()).unwrap_or(e.settings.seed as u64) as u32,
            };
            maps::render_galaxy(&info, width, height, &title, &st)
        }
        "interior" | "floor_plan" | "building" => {
            let b = p.get("building").and_then(|x| x.as_str()).ok_or("interior maps need `building` (see nav_info)")?;
            let bi = w.building(b).ok_or(format!("no building '{b}'"))?;
            let floor = p.get("floor").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
            // routes and NPCs inside the building, on this floor
            ov.player = None;
            maps::render_interior(&w.buildings[bi], &maps::InteriorSpec { floor, width, height, title: title.clone() }, &st, &ov)?
        }
        k => return Err(format!("unknown map kind '{k}'. Kinds: {}", maps::KINDS.join(", "))),
    };
    let path = match p.get("path").and_then(|x| x.as_str()) {
        Some(s) => crate::agent::check_path(s, Some(&["png", "jpg", "jpeg"]))?,
        None => {
            let d = e.screenshot_dir.clone();
            let n = std::fs::read_dir(&d).map(|r| r.count()).unwrap_or(0);
            d.join(format!("map_{kind}_{}_{n}.png", st.name))
        }
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|er| format!("cannot create {}: {er}", parent.display()))?;
    }
    cv.to_image().save(&path).map_err(|er| format!("cannot save {}: {er}", path.display()))?;
    let abs = std::fs::canonicalize(&path).unwrap_or(path.clone());
    Ok(json!({"path": abs.to_string_lossy(), "width": width, "height": height, "kind": kind, "style": st.name, "georef": georef, "routes": route_info, "ms": t0.elapsed().as_millis()}))
}

/// Every body of the active system, for the system map.
fn system_bodies(e: &Engine) -> Vec<maps::SysBody> {
    system_bodies_of(&e.cosmos, e.utime(), e.frame_body)
}

pub fn system_bodies_of(cosmos: &crate::universe::Cosmos, t: f64, here: usize) -> Vec<maps::SysBody> {
    let pos = cosmos.positions(t);
    let star = cosmos.star().unwrap_or(0);
    let n = cosmos.bodies.len();
    // one orbit of every body, sampled from the simulation clock (relative to its parent)
    let mut out = vec![];
    for i in 0..n {
        let b = &cosmos.bodies[i];
        let parent = if i == star { None } else { b.parent.or(Some(star)) };
        let mut orbit = vec![];
        if let Some(pi) = parent {
            if b.period.is_finite() && b.period > 0.0 {
                for k in 0..96 {
                    let ps = cosmos.positions(t + b.period * k as f64 / 96.0);
                    orbit.push(ps[i] - ps[pi]);
                }
            }
        }
        let color = if i == star {
            [1.0, 0.92, 0.7]
        } else {
            // the average colour of the surface, from points spread evenly over the sphere
            let pb = BodyProbe { data: b.data.clone(), stamps: std::sync::Arc::new(vec![]), site: crate::universe::Site::new(i, b.def.radius, 0.0, 0.0) };
            let mut acc = [0.0f32; 3];
            let k = 120;
            for s in 0..k {
                let z = 1.0 - 2.0 * (s as f64 + 0.5) / k as f64;
                let a = s as f64 * 2.399_963;
                let r = (1.0 - z * z).sqrt();
                let su = pb.surface_dir(glam::DVec3::new(a.cos() * r, z, a.sin() * r));
                let c = if su.water > 0.0 { [0.12, 0.3, 0.55] } else { su.color };
                for j in 0..3 {
                    acc[j] += c[j] / k as f32;
                }
            }
            acc.map(|v| (v * 1.4).min(1.0))
        };
        out.push(maps::SysBody {
            name: b.def.name.clone(),
            kind: format!("{:?}", b.def.kind).to_lowercase(),
            radius: b.def.radius,
            parent,
            pos: pos[i] - pos[star],
            orbit,
            color,
            here: i == here,
            period_days: b.period / 86_400.0,
        });
    }
    out
}

// ------------------------------------------------------------------ console

pub fn console(e: &mut Engine, cmd: &str, args: &[&str]) -> Result<String, String> {
    match cmd {
        "minimap" => {
            let m = &mut e.nav.minimap;
            match args.first().copied() {
                None => m.enabled = !m.enabled,
                Some("on") => m.enabled = true,
                Some("off") => m.enabled = false,
                Some("zoom") => {
                    let r: f32 = args.get(1).and_then(|x| x.parse().ok()).ok_or("minimap zoom <metres>")?;
                    m.radius_m = r.clamp(20.0, 200_000.0);
                }
                Some("in") => m.radius_m = (m.radius_m * 0.5).max(20.0),
                Some("out") => m.radius_m = (m.radius_m * 2.0).min(200_000.0),
                Some("rotate") => m.rotate = !m.rotate,
                Some("round") => m.round = !m.round,
                Some("style") => {
                    let s = args.get(1).ok_or("minimap style <name>")?;
                    Style::resolve(&json!(s))?;
                    m.style = json!(s);
                }
                Some(o) => return Err(format!("minimap: unknown '{o}' (on, off, zoom <m>, in, out, rotate, round, style <name>)")),
            }
            e.nav.mini = MiniCache::default();
            e.nav.mini_style = None;
            let m = &e.nav.minimap;
            Ok(format!("minimap {} radius {:.0} m style {} {}", if m.enabled { "on" } else { "off" }, m.radius_m, m.style.as_str().unwrap_or("custom"), if m.rotate { "heading-up" } else { "north-up" }))
        }
        "map" => {
            // map [kind] [style] [size]
            let kind = args.first().copied().unwrap_or("area");
            let style = args.get(1).copied().unwrap_or(if kind == "area" { "modern" } else if kind == "world" { "satellite" } else { "hologram" });
            let mut p = json!({"kind": kind, "style": style});
            if let Some(s) = args.get(2).and_then(|x| x.parse::<f64>().ok()) {
                p["size"] = json!(s);
            }
            let r = make_map(e, &p)?;
            Ok(format!("map saved: {}", r["path"].as_str().unwrap_or("")))
        }
        "npc" => {
            // npc spawn [n] [profile] | npc wander [radius] | npc follow | npc goto <place|x z> | npc stop
            let ids: Vec<u32> = e.nav.agents.keys().copied().collect();
            match args.first().copied() {
                Some("spawn") => {
                    let n = args.get(1).and_then(|x| x.parse::<u64>().ok()).unwrap_or(1);
                    let prof = args.get(2).copied().unwrap_or("walker");
                    let r = spawn_npc(e, &json!({"count": n, "profile": prof, "wander": 40}))?;
                    Ok(format!("spawned {} npc(s): {}", n, r["ids"]))
                }
                Some("wander") => {
                    let r: f64 = args.get(1).and_then(|x| x.parse().ok()).unwrap_or(40.0);
                    npc_behave(e, &json!({"ids": ids, "wander": r}))?;
                    Ok(format!("{} npc(s) wander", ids.len()))
                }
                Some("follow") => {
                    npc_behave(e, &json!({"ids": ids, "follow": "player", "distance": 3}))?;
                    Ok(format!("{} npc(s) follow you", ids.len()))
                }
                Some("goto") => {
                    let t = if args.len() >= 3 && args[1].parse::<f64>().is_ok() { json!([args[1].parse::<f64>().unwrap(), args[2].parse::<f64>().map_err(|_| "npc goto <x> <z>")?]) } else { json!(args[1..].join(" ")) };
                    npc_behave(e, &json!({"ids": ids, "goto": t}))?;
                    Ok(format!("{} npc(s) on their way", ids.len()))
                }
                Some("stop") => {
                    npc_behave(e, &json!({"ids": ids, "stop": true}))?;
                    Ok("stopped".into())
                }
                _ => Ok(format!("{} npc(s). npc spawn [n] [profile] | npc wander [radius] | npc follow | npc goto <place | x z> | npc stop", ids.len())),
            }
        }
        _ => Err(format!("unknown command '{cmd}'")),
    }
}

// ------------------------------------------------------------------ scripts

/// Requests queued by scripts (npc_goto and friends), handled after the scripts run.
pub fn script_requests(e: &mut Engine) {
    let reqs = std::mem::take(&mut e.scripts.ctx.borrow_mut().nav_requests);
    for (what, p) in reqs {
        let r = match what.as_str() {
            "behave" => npc_behave(e, &p).map(|_| ()),
            "spawn" => spawn_npc(e, &p).map(|_| ()),
            "minimap" => set_minimap(e, &p).map(|_| ()),
            _ => Ok(()),
        };
        if let Err(er) = r {
            e.console.print(format!("[script] {what}: {er}"));
        }
    }
}

// ------------------------------------------------------------------ per frame

const PLANS_PER_FRAME: usize = 3;

pub fn tick(e: &mut Engine, dt: f32) {
    e.nav.frame += 1;
    script_requests(e);
    if !e.nav.agents.is_empty() {
        tick_agents(e, dt);
    }
    // what scripts can read back
    {
        let st: HashMap<u32, String> = e.nav.agents.iter().map(|(id, a)| (*id, serde_json::to_value(&a.state).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default())).collect();
        let w = std::sync::Arc::new(world(e));
        let mut c = e.scripts.ctx.borrow_mut();
        c.nav_status = st;
        c.nav_world = Some(w);
    }
    if e.nav.minimap.enabled {
        refresh_minimap(e);
    }
}

fn tick_agents(e: &mut Engine, dt: f32) {
    let fb = e.frame_body;
    let home = e.cosmos.home;
    let bname = body_name(e);
    let hour = e.settings.time_of_day;
    let now = e.time;
    let mut agents = std::mem::take(&mut e.nav.agents);
    // forget agents whose entity is gone; skip those on other bodies
    let positions: HashMap<u32, [f32; 3]> = {
        let c = e.scripts.ctx.borrow();
        c.entities.iter().filter(|x| agents.contains_key(&x.id) && (if x.body.is_empty() { fb == home } else { x.body == bname })).map(|x| (x.id, entity_xyz(e, x))).collect()
    };
    let alive: std::collections::HashSet<u32> = e.scripts.ctx.borrow().entities.iter().map(|x| x.id).collect();
    agents.retain(|id, _| alive.contains(id));
    let mut events = vec![];
    for a in agents.values_mut() {
        if !positions.contains_key(&a.id) {
            continue;
        }
        if let Some(ev) = a.think(dt, hour) {
            events.push(ev);
        }
        // follow: re-plan when the target has moved away
        if let Behaviour::Follow { target, distance } = &a.behaviour {
            a.follow_t += dt;
            if a.follow_t > 1.5 && a.state != State::Planning {
                a.follow_t = 0.0;
                let tp = match target {
                    Target::Name(n) if n == "player" => Some(player_xyz(e)),
                    Target::Entity(id) => find_entity(e, *id).map(|x| entity_xyz(e, &x)),
                    Target::Point(p) => Some([p[0], 0.0, p[1]]),
                    _ => None,
                };
                if let (Some(tp), Some(me)) = (tp, positions.get(&a.id)) {
                    let d = crate::nav::world::dist([tp[0], tp[2]], [me[0], me[2]]);
                    let goal_moved = a.route.last().is_none_or(|l| crate::nav::world::dist(l.p2(), [tp[0], tp[2]]) > distance * 0.75);
                    if d > distance * 1.3 && goal_moved {
                        a.set_goal(target.clone());
                    }
                }
            }
        }
    }
    // planning, a few per frame
    let pending: Vec<u32> = agents.values().filter(|a| a.want_plan && positions.contains_key(&a.id)).map(|a| a.id).take(PLANS_PER_FRAME).collect();
    if !pending.is_empty() {
        refresh_obstacles(e);
        let w = world(e);
        for id in pending {
            let a = agents.get_mut(&id).unwrap();
            a.want_plan = false;
            let me = positions[&id];
            let from = locate(&w, [me[0], me[2]], Some(me[1]));
            let goal = a.goal.clone();
            let Some(goal) = goal else { continue };
            let r = resolve(e, &w, &target_value(&goal)).and_then(|(to, _)| plan(e, &w, &a.profile, &from, &to, None));
            match r {
                Ok(route) => {
                    a.take_route(route, [me[0], me[2]]);
                    events.push(Event::Departed(id, goal.describe()));
                }
                Err(er) => events.push(a.fail(er)),
            }
        }
    }
    // separation, then movement
    let moving: Vec<u32> = agents.values().filter(|a| a.state == State::Moving && positions.contains_key(&a.id)).map(|a| a.id).collect();
    let sep = agents::separation(&moving.iter().map(|id| ([positions[id][0], positions[id][2]], agents[id].profile.radius)).collect::<Vec<_>>());
    let ground = |p: P2| e.ground(p[0], p[1]);
    let mut updates: Vec<(u32, [f32; 3], Option<f32>)> = vec![];
    for (k, id) in moving.iter().enumerate() {
        let a = agents.get_mut(id).unwrap();
        let feet = { let q = positions[id]; [q[0], q[1] - a.foot_offset, q[2]] };
        let stop = match &a.behaviour { Behaviour::Follow { distance, .. } => *distance, _ => 0.25 };
        let (np, yaw, ev) = a.advance(dt, feet, sep[k], &ground, stop);
        updates.push((*id, [np[0], np[1] + a.foot_offset, np[2]], yaw));
        if let Some(ev) = ev {
            events.push(ev);
        }
    }
    {
        let mut c = e.scripts.ctx.borrow_mut();
        for (id, p, yaw) in updates {
            if let Some(x) = c.entities.iter_mut().find(|x| x.id == id) {
                x.position = p;
                if let Some(y) = yaw {
                    x.rotation[0] = -y;
                }
            }
        }
    }
    e.nav.agents = agents;
    for ev in events {
        match ev {
            Event::Arrived(id, what) => e.agent.emit(now, "npc_arrived", json!({"id": id, "at": what})),
            Event::Failed(id, why) => e.agent.emit(now, "npc_failed", json!({"id": id, "reason": why})),
            Event::Departed(id, what) => e.agent.emit(now, "npc_departed", json!({"id": id, "to": what})),
        }
    }
}

// ------------------------------------------------------------------ minimap

fn pack(c: [f32; 3], a: f32) -> u32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    (b(a) << 24) | (b(c[2]) << 16) | (b(c[1]) << 8) | b(c[0])
}

fn refresh_minimap(e: &mut Engine) {
    let m = e.nav.minimap.clone();
    let p = player_xyz(e);
    let heading = if m.rotate { e.yaw_deg() } else { 0.0 };
    let rev = e.nav.worlds.get(&body_name(e)).map(|w| w.rev).unwrap_or(0);
    let c = &e.nav.mini;
    let moved = crate::nav::world::dist(c.center, [p[0], p[2]]);
    let turn = ((heading - c.heading + 540.0).rem_euclid(360.0) - 180.0).abs();
    let fresh = !c.colors.is_empty() && c.body == e.frame_body && c.rev == rev && moved < m.radius_m * 2.0 / m.cells as f32 * 1.5 && turn < 3.0 && c.radius == m.radius_m && e.time - c.time < 10.0;
    if fresh || e.time - c.time < 0.12 && !c.colors.is_empty() && c.body == e.frame_body && c.radius == m.radius_m {
        return;
    }
    let key = serde_json::to_string(&m.style).unwrap_or_default();
    let st = match &e.nav.mini_style {
        Some((k, s)) if *k == key => s.clone(),
        _ => {
            let mut s = Style::resolve(&m.style).unwrap_or_else(|_| Style::preset("minimal").unwrap());
            // cells are coarse: no paper or wobble; the round frame is drawn with quads
            s.paper = 0.0;
            s.wobble = 0.0;
            s.vignette = 0.0;
            s.round = false;
            s.pixelate = 0;
            e.nav.mini_style = Some((key, s.clone()));
            s
        }
    };
    let w = world(e);
    let g = probe(e);
    let spec = AreaSpec { center: [p[0], p[2]], size_m: m.radius_m * 2.0, width: m.cells, height: m.cells, heading, labels: false, bare: true, ..Default::default() };
    let (cv, _) = maps::render_area(&g, &w, &spec, &st, &Overlay::default());
    let colors = cv.px.iter().map(|c| pack(*c, 1.0)).collect();
    e.nav.mini = MiniCache { center: [p[0], p[2]], heading, rev, time: e.time, body: e.frame_body, n: m.cells, colors, radius: m.radius_m };
}

/// Quads for the minimap, added to the HUD glyphs (colour 0xAABBGGRR, ch 0 = solid).
pub fn minimap_glyphs(e: &Engine, w: u32, h: u32, g: &mut Vec<Glyph>) {
    let m = &e.nav.minimap;
    let c = &e.nav.mini;
    if !m.enabled || e.nav.capturing || c.colors.is_empty() || c.body != e.frame_body {
        return;
    }
    let size = (h as f32 * m.size).round();
    let n = c.n as f32;
    let cell = size / n;
    let margin = 14.0;
    let x0 = if m.corner.ends_with("left") { margin } else { w as f32 - size - margin };
    let y0 = if m.corner.starts_with("bottom") { h as f32 - size - margin - 40.0 } else { margin };
    let st = e.nav.mini_style.as_ref().map(|s| s.1.clone()).unwrap_or_else(Style::modern);
    let inside = |i: f32, j: f32| -> bool { !m.round || ((i + 0.5 - n * 0.5).powi(2) + (j + 0.5 - n * 0.5).powi(2)).sqrt() <= n * 0.5 };
    // frame
    let edge = pack(st.border_color.0, 0.95);
    if m.round {
        let r = size * 0.5 + 3.0;
        let k = 40;
        for s in 0..k {
            let a = s as f32 / k as f32 * std::f32::consts::TAU;
            let (cx, cy) = (x0 + size * 0.5 + a.cos() * (r - 1.5), y0 + size * 0.5 + a.sin() * (r - 1.5));
            g.push(Glyph { pos: [cx - 3.0, cy - 3.0], size: [6.0, 6.0], ch: 0, color: edge, _pad: [0; 2] });
        }
    } else {
        g.push(Glyph { pos: [x0 - 3.0, y0 - 3.0], size: [size + 6.0, size + 6.0], ch: 0, color: edge, _pad: [0; 2] });
    }
    for j in 0..c.n {
        for i in 0..c.n {
            if !inside(i as f32, j as f32) {
                continue;
            }
            g.push(Glyph { pos: [x0 + i as f32 * cell, y0 + j as f32 * cell], size: [cell + 0.6, cell + 0.6], ch: 0, color: c.colors[(j * c.n + i) as usize], _pad: [0; 2] });
        }
    }
    let mpp = c.radius * 2.0 / size;
    let a = c.heading.to_radians();
    let (ca, sa) = (a.cos(), a.sin());
    let p = player_xyz(e);
    let to_px = |q: [f32; 2]| -> Option<[f32; 2]> {
        let (dx, dz) = (q[0] - p[0], q[1] - p[2]);
        let u = (dx * ca + dz * sa) / mpp;
        let v = (-dx * sa + dz * ca) / mpp;
        let r = size * 0.5;
        if (m.round && (u * u + v * v).sqrt() > r - 3.0) || (!m.round && (u.abs() > r - 3.0 || v.abs() > r - 3.0)) {
            return None;
        }
        Some([x0 + r + u, y0 + r + v])
    };
    // NPCs
    let npc = pack(st.npc.0, 1.0);
    let ctx = e.scripts.ctx.borrow();
    for id in e.nav.agents.keys() {
        if let Some(x) = ctx.entities.iter().find(|x| x.id == *id) {
            if let Some(q) = to_px([x.position[0], x.position[2]]) {
                g.push(Glyph { pos: [q[0] - 2.5, q[1] - 2.5], size: [5.0, 5.0], ch: 0, color: npc, _pad: [0; 2] });
            }
        }
    }
    // the player: a dot with a heading tick
    let center = [x0 + size * 0.5, y0 + size * 0.5];
    let yaw = (e.yaw_deg() - c.heading).to_radians();
    let pc = pack(st.player.0, 1.0);
    let halo = pack(st.halo.map(|h| h.0).unwrap_or([1.0; 3]), 1.0);
    g.push(Glyph { pos: [center[0] - 5.0, center[1] - 5.0], size: [10.0, 10.0], ch: 0, color: halo, _pad: [0; 2] });
    g.push(Glyph { pos: [center[0] - 3.5, center[1] - 3.5], size: [7.0, 7.0], ch: 0, color: pc, _pad: [0; 2] });
    for k in 1..4 {
        let d = 4.0 + k as f32 * 3.0;
        let q = [center[0] + yaw.sin() * d, center[1] - yaw.cos() * d];
        g.push(Glyph { pos: [q[0] - 1.6, q[1] - 1.6], size: [3.2, 3.2], ch: 0, color: pc, _pad: [0; 2] });
    }
    // north marker
    let nn = [center[0] - (c.heading.to_radians()).sin() * (size * 0.5 - 9.0), center[1] - (c.heading.to_radians()).cos() * (size * 0.5 - 9.0)];
    let ink = pack(st.ink.0, 1.0);
    let cw = (size / 18.0).clamp(8.0, 16.0);
    g.push(Glyph { pos: [nn[0] - cw * 0.5 - 2.0, nn[1] - cw * 0.5 - 2.0], size: [cw + 4.0, cw + 4.0], ch: 0, color: halo, _pad: [0; 2] });
    g.push(Glyph { pos: [nn[0] - cw * 0.5, nn[1] - cw * 0.5], size: [cw, cw], ch: 'N' as u32, color: ink, _pad: [0; 2] });
}

// ------------------------------------------------------------------ tool registry

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, arr, boolean, int, num, obj, string, Tool};
    const TARGET: &str = "[x, z], [x, y, z], {x, z}, {lat, lon}, an entity id, \"player\", a place name (\"tavern\", \"The Inn/kitchen\") or {building, room, floor}";
    vec![
        // ------------------------------------------------------------ maps
        Tool::new("make_map", "maps and navigation", "Draw a map and save it as a PNG: an area map (town, forest, region), a world map (globe or flat), the solar system, the galaxy, or a building's floor plan. Pick a built-in style (modern, dark, satellite, topo, scroll, blueprint, hologram, pixel, minimal, sketch) and override any of its fields to reskin it. Can draw routes (planned for you), markers, NPCs and the player.")
            .param(string("kind", "area (default), world, system, galaxy or interior.").choices(&["area", "world", "globe", "system", "galaxy", "interior"]))
            .param(any("style", "Style name, or {preset, ...fields} to reskin (see map_styles): colours as \"#rrggbb\", paper_texture as an image path, and so on."))
            .param(any("center", "Area maps: centre of the map. A target: [x, z], a place name, \"player\"... Default: the player."))
            .param(num("x", "Area maps: centre X (instead of center)."))
            .param(num("z", "Area maps: centre Z."))
            .param(num("size", "Area maps: metres across (default 1000).").range(10.0, 2.0e6))
            .param(num("heading", "Area maps: this heading points up (degrees; default 0 = north up).").range(-360.0, 360.0))
            .param(num("lat", "World maps: latitude to centre on (default: the player).").range(-90.0, 90.0))
            .param(num("lon", "World maps: longitude to centre on.").range(-360.0, 360.0))
            .param(string("projection", "World maps: globe (one hemisphere, lit) or flat (the whole planet).").choices(&["globe", "flat"]))
            .param(num("graticule", "World maps: degrees between latitude/longitude lines (0 = none, default 30).").range(0.0, 90.0))
            .param(string("scale", "System maps: log (default; everything fits) or linear distances.").choices(&["log", "linear"]))
            .param(string("building", "Interior maps: building id or name (see nav_info)."))
            .param(int("floor", "Interior maps: floor level (default 0)."))
            .param(arr("markers", "Pins: [{pos: [x,z] (or lat, lon on world maps), label, icon: pin|dot|star|flag|x|house|castle|skull|tree|ring|<path.png>, color, size}]."))
            .param(arr("routes", "Routes to draw: [{to, from? (default the player), profile?, color?, label?}] are planned with find_path; or [{points: [[x,z],...]}]."))
            .param(boolean("labels", "Draw place and road names (default true)."))
            .param(boolean("player", "Show the player (default true)."))
            .param(boolean("npcs", "Show NPCs (default true)."))
            .param(boolean("npc_names", "Label NPCs with their names."))
            .param(string("title", "Title drawn at the top (world and system maps default to the body or system name)."))
            .param(int("width", "Pixels (default 1024).").range(64.0, 4096.0))
            .param(int("height", "Pixels (default = width).").range(64.0, 4096.0))
            .param(string("path", "Where to save the PNG. Default: screenshots/map_<kind>_<style>_<n>.png."))
            .images()
            .returns("{path, width, height, kind, style, georef: {center, metres_per_pixel, rotation_deg, projection, note}, routes: [{to, length_m, time_s, legs}], ms}")
            .run(make_map),
        Tool::new("map_styles", "maps and navigation", "The built-in map styles and every style field with the modern style's values (for reskinning with make_map {style: {preset, ...}} or set_minimap).")
            .returns("{presets: [{name, about}], fields, usage}")
            .run(map_styles),
        Tool::new("set_minimap", "maps and navigation", "The in-game minimap (the player toggles it with M): on/off, style, zoom, heading-up, round or square, corner, size.")
            .param(boolean("enabled", "Show it."))
            .param(any("style", "Style name or object, as for make_map (default minimal)."))
            .param(num("radius_m", "Metres from the centre to the edge (default 300).").range(20.0, 200_000.0))
            .param(num("size", "Fraction of the screen height (default 0.26).").range(0.08, 0.9))
            .param(boolean("rotate", "Heading up instead of north up."))
            .param(boolean("round", "Round (default) or square."))
            .param(string("corner", "Where on screen.").choices(&["top-right", "top-left", "bottom-right", "bottom-left"]))
            .param(int("cells", "Detail: cells across (16-96, default 64).").range(16.0, 96.0))
            .returns("the minimap settings")
            .run(set_minimap),
        // ------------------------------------------------------------ navigation
        Tool::new("find_path", "maps and navigation", "Plan a route for someone or something: across terrain, through forest, around water and cliffs, along roads, through doors and up stairs. The trip is split into legs (indoors, terrain, roads) and each uses the search that fits. Times use Tobler's hiking function for walkers and speed limits on roads.")
            .param(any("from", "Start (default: the player). A target: [x, z], {x, z}, {lat, lon}, an entity id, \"player\", a place name or {building, room, floor}."))
            .param(any("to", "Destination: [x, z], [x, y, z], {x, z}, {lat, lon}, an entity id, \"player\", a place name or {building, room, floor}.").req())
            .param(any("profile", "Who travels: walker (default), runner, hiker, elder, child, soldier, deer, wolf, horse, cart, car, truck, boat, swimmer, climber, drone; or {preset, ...fields} (speed, max_slope_deg, forest_factor, wade_depth, swim, roads_only...)."))
            .param(num("cell", "Terrain grid spacing in metres (default by distance: 2, 4 or 8).").range(0.5, 64.0))
            .param(int("max_points", "Most waypoints to return (default 400; doors and stairs are always kept).").range(2.0, 100_000.0))
            .param(boolean("show", "Drop glowing marker spheres along the route (tag route_marker) to see it in screenshots."))
            .returns("{waypoints: [{x, y, z, kind: ground|road|bridge|water|door|indoor|stairs, building?, floor?}], count, length_m, time_s, legs, from, to, profile, search_ms}")
            .run(find_path),
        Tool::new("nav_add", "maps and navigation", "Tell navigation about roads, buildings (footprints, floors, rooms, doors, stairs), named places and obstacles on the body the player is on. Settlement generators and agents feed this; NPCs and maps use it. Entities with collider: true are obstacles automatically.")
            .param(arr("roads", "[{points: [[x,z],...], kind?: motorway|highway|road|street|avenue|alley|lane|track|path|trail|footpath|bridge|corridor|rail, width?, speed? (m/s), oneway?, bridge?, name?}]. Ends that touch another road make junctions."))
            .param(arr("buildings", "[{id, name?, kind?, footprint?: [[x,z],...], floors?: [{level, elevation?, rooms: [{name, kind, rect: [x0,z0,x1,z1]}], doors: [{pos: [x,z], width, rooms: [a, b|\"outside\"], locked?}], stairs: [{pos, to_pos?, room, to_floor, to_room, kind?: stairs|ramp|ladder|elevator}]}]}]. A footprint alone makes a one-room building with a door in the south wall."))
            .param(arr("places", "[{name, pos: [x,z], kind?}] named spots NPCs can be sent to (\"market\", \"well\")."))
            .param(arr("obstacles", "[{pos: [x,z], radius}] that paths go around."))
            .returns("{added, world: {roads, buildings, rooms, places, obstacles}}")
            .run(nav_add),
        Tool::new("nav_clear", "maps and navigation", "Remove navigation data on this body.")
            .param(string("what", "all (default), roads, buildings, places or obstacles.").choices(&["all", "roads", "buildings", "places", "obstacles"]))
            .returns("{cleared, world}")
            .run(nav_clear),
        Tool::new("nav_info", "maps and navigation", "What navigation knows on this body: places, buildings and rooms, road totals, movement profiles and road kinds.")
            .param(boolean("detail", "Also list rooms as places and the whole road graph."))
            .returns("{body, world, places, buildings, profiles, road_kinds, npcs, roads?}")
            .run(nav_info),
        Tool::new("spawn_npc", "maps and navigation", "Spawn NPCs (people, animals, vehicles) that move by themselves, optionally with a behaviour right away. Without a mesh they are simple shapes sized for the profile; pass a .glb for a real character.")
            .param(int("count", "How many (default 1, at most 500).").range(1.0, 500.0))
            .param(any("at", "Where: a target (default: next to the player)."))
            .param(num("spread", "Spread them over this radius in metres (default 6 for groups).").range(0.0, 10_000.0))
            .param(any("profile", "Movement profile (default walker; see find_path)."))
            .param(string("mesh", "Mesh (default: cylinder for people and animals, cube for vehicles)."))
            .param(arr("color", "[r, g, b] 0-1."))
            .param(num("height", "Height in metres (default by profile).").range(0.1, 50.0))
            .param(string("name", "Name (numbered for groups)."))
            .param(arr("tags", "Extra tags (\"npc\" is always added)."))
            .param(num("pace", "Speed multiplier (default 1).").range(0.05, 10.0))
            .param(any("goto", TARGET))
            .param(num("wander", "Wander within this radius of where they start."))
            .param(arr("patrol", "Targets to walk between in a loop."))
            .param(arr("schedule", "[[hour, target], ...], for example [[8, \"market\"], [18, \"tavern\"], [22, \"home\"]]."))
            .param(any("follow", "Target to follow (\"player\" or an entity id)."))
            .param(obj("behaviour", "Full form: {type: idle|go_to|wander|patrol|schedule|follow, ...}."))
            .returns("{ids, profile, at}")
            .run(spawn_npc),
        Tool::new("npc_behave", "maps and navigation", "Make existing entities walk somewhere, wander, patrol, keep a daily schedule (by the time of day), follow someone, or stop. Any entity can be an NPC. Events npc_departed, npc_arrived and npc_failed are reported by poll_events.")
            .param(int("id", "Entity id.").min(0.0))
            .param(arr("ids", "Several entity ids."))
            .param(string("tag", "Every entity with this tag."))
            .param(string("name", "Every entity with this name."))
            .param(any("goto", TARGET))
            .param(num("wander", "Wander within this radius (around `center`, default where it stands)."))
            .param(arr("center", "[x, z] for wander."))
            .param(arr("patrol", "Targets to walk between."))
            .param(boolean("looped", "Patrol in a loop (default true)."))
            .param(num("pause", "Seconds to wait at each patrol point (default 2).").range(0.0, 3600.0))
            .param(arr("schedule", "[[hour, target], ...]: where to be from each hour on."))
            .param(any("follow", "Target to follow (\"player\" or an entity id)."))
            .param(num("distance", "Follow distance in metres (default 3).").range(0.5, 1000.0))
            .param(boolean("stop", "Stand still (with remove: true, stop being an NPC)."))
            .param(boolean("remove", "With stop: forget the NPC."))
            .param(obj("behaviour", "Full form: {type: idle|go_to|wander|patrol|schedule|follow, ...}."))
            .param(any("profile", "Change the movement profile."))
            .param(num("pace", "Speed multiplier.").range(0.05, 10.0))
            .returns("{npcs: [{id, behaviour}]}")
            .run(npc_behave),
        Tool::new("npc_state", "maps and navigation", "Where NPCs are and what they are doing: state (idle, planning, moving, waiting, arrived, failed), goal, distance left, the reason for a failure.")
            .param(int("id", "One NPC (default: all).").min(0.0))
            .param(arr("ids", "Several."))
            .param(string("tag", "By tag."))
            .returns("{npcs: [{id, state, behaviour, profile, goal, position, remaining_m, waypoints_left, reason}]}")
            .run(npc_state),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::world::{Door, Floor, Room, Stair};
    use crate::universe::{Cosmos, Universe};

    /// The default star system, and a probe on the home planet at its spawn site.
    fn planet() -> (Cosmos, BodyProbe) {
        let mut cosmos = Cosmos::build(Universe::default(), 1337, 40.0).unwrap();
        let home = cosmos.home;
        let sp = cosmos.pick_spawn(home);
        cosmos.bodies[home].def.spawn = Some(sp);
        let site = cosmos.site(home, sp[0], sp[1]);
        let probe = BodyProbe { data: cosmos.bodies[home].data.clone(), stamps: std::sync::Arc::new(vec![]), site };
        (cosmos, probe)
    }

    fn house(id: &str, name: &str, kind: &str, x: f32, z: f32, upstairs: bool) -> Building {
        let r = |n: &str, k: &str, a: [f32; 4]| Room { name: n.into(), kind: k.into(), rect: [x + a[0], z + a[1], x + a[2], z + a[3]] };
        let mut floors = vec![Floor {
            level: 0,
            rooms: vec![r("hall", "hall", [0.0, 0.0, 4.0, 9.0]), r("main", kind, [4.0, 0.0, 12.0, 9.0])],
            doors: vec![Door { pos: [x + 2.0, z + 9.0], width: 1.1, rooms: ["hall".into(), "outside".into()], locked: false }, Door { pos: [x + 4.0, z + 5.0], width: 1.0, rooms: ["hall".into(), "main".into()], locked: false }],
            stairs: vec![],
            ..Default::default()
        }];
        if upstairs {
            floors[0].stairs.push(Stair { pos: [x + 1.2, z + 1.0], to_pos: Some([x + 1.2, z + 5.0]), room: "hall".into(), to_floor: 1, to_room: "landing".into(), kind: "stairs".into() });
            floors.push(Floor {
                level: 1,
                rooms: vec![r("landing", "hall", [0.0, 0.0, 4.0, 9.0]), r("bedroom", "bedroom", [4.0, 0.0, 12.0, 9.0])],
                doors: vec![Door { pos: [x + 4.0, z + 3.0], width: 0.9, rooms: ["landing".into(), "bedroom".into()], locked: false }],
                ..Default::default()
            });
        }
        Building { id: id.into(), name: name.into(), kind: kind.into(), floors, ..Default::default() }
    }

    /// A small hamlet on dry, gentle ground near the spawn site.
    fn hamlet(g: &BodyProbe) -> ([f32; 2], NavWorld) {
        let sea = g.sea_level().unwrap_or(f32::MIN);
        let mut best = ([0.0f32; 2], f32::MAX);
        for i in 0..400 {
            let a = i as f32 * 2.399_963;
            let r = 30.0 * (i as f32).sqrt();
            let c = [a.cos() * r, a.sin() * r];
            let hs: Vec<f32> = [[0.0, 0.0], [120.0, 0.0], [-120.0, 0.0], [0.0, 120.0], [0.0, -120.0]].iter().map(|o| g.height((c[0] + o[0]) as f64, (c[1] + o[1]) as f64)).collect();
            if hs.iter().any(|h| *h < sea + 3.0) {
                continue;
            }
            let rough = hs.iter().cloned().fold(f32::MIN, f32::max) - hs.iter().cloned().fold(f32::MAX, f32::min);
            if rough < best.1 {
                best = (c, rough);
            }
        }
        let c = best.0;
        let mut w = NavWorld::default();
        let road = |pts: Vec<[f32; 2]>, kind: &str, name: &str| RoadSpec { points: pts.iter().map(|p| [c[0] + p[0], c[1] + p[1]]).collect(), kind: Some(kind.into()), width: None, speed: None, oneway: false, bridge: false, name: name.into() };
        w.roads.add(&[
            road(vec![[-900.0, 0.0], [-300.0, 10.0], [0.0, 0.0], [300.0, -15.0], [900.0, -40.0]], "road", "Mill Road"),
            road(vec![[0.0, -400.0], [0.0, 0.0], [10.0, 300.0]], "street", "Church Lane"),
            road(vec![[-120.0, 6.0], [-120.0, 90.0], [60.0, 95.0], [5.0, 95.0]], "lane", ""),
            road(vec![[0.0, 0.0], [160.0, 160.0], [420.0, 380.0]], "path", "Forest Path"),
        ])
        .unwrap();
        w.reindex();
        let b = |id: &str, n: &str, k: &str, dx: f32, dz: f32, up: bool| house(id, n, k, c[0] + dx, c[1] + dz, up);
        for bd in [b("inn", "The Grey Goose", "tavern", 20.0, -30.0, true), b("smithy", "Smithy", "workshop", -40.0, -30.0, false), b("home_a", "Miller's House", "house", -100.0, 20.0, true), b("home_b", "Weaver's House", "house", 30.0, 30.0, false), b("chapel", "Chapel", "temple", -25.0, 110.0, false)] {
            let cc = bd.floors[0].rooms[0].center();
            let base = g.height(cc[0] as f64, cc[1] as f64);
            w.add_building(bd, base).unwrap();
        }
        w.places.push(Place { name: "Market".into(), kind: "market".into(), pos: [c[0] - 10.0, c[1] + 14.0], ..Default::default() });
        w.places.push(Place { name: "Well".into(), kind: "well".into(), pos: [c[0] + 40.0, c[1] + 12.0], ..Default::default() });
        w.reindex();
        (c, w)
    }

    #[test]
    fn real_planet_routes_from_bedroom_to_tavern_and_across_country() {
        let (_cosmos, g) = planet();
        let (c, w) = hamlet(&g);
        let walker = Profile::default();
        let pl = Planner { ground: &g, world: &w, profile: &walker, cell: None };
        let inn = w.building("inn").unwrap();
        let bed = &w.buildings[w.building("home_a").unwrap()];
        let bedroom = bed.floor(1).unwrap().rooms.iter().position(|r| r.name == "bedroom").unwrap();
        let from = End::In { building: w.building("home_a").unwrap(), floor: 1, room: bedroom, pos: bed.floor(1).unwrap().rooms[bedroom].center() };
        let to = End::In { building: inn, floor: 0, room: 1, pos: w.buildings[inn].floors[0].rooms[1].center() };
        let r = pl.plan(&from, &to).unwrap();
        assert_eq!(r.legs.first().map(String::as_str), Some("indoors"));
        assert_eq!(r.legs.last().map(String::as_str), Some("indoors"));
        assert!(r.waypoints.iter().any(|p| p.kind == "stairs"));
        // a 1.5 km cross-country walk stays on land and takes a sensible time
        let far = [c[0] + 1200.0, c[1] - 900.0];
        let r = pl.plan(&End::Out(c), &End::Out(far)).unwrap();
        let sea = g.sea_level().unwrap();
        for p in &r.waypoints {
            assert!(g.height(p.x as f64, p.z as f64) > sea - walker.wade_depth - 0.5, "{p:?} is in the sea");
        }
        let direct = crate::nav::world::dist(c, far);
        assert!(r.time_s > direct / 2.0 && r.time_s < direct / 0.3, "{} s for {} m", r.time_s, direct);
    }

    /// AUTBOT_MAP_PREVIEW=<folder> cargo test --release preview_maps -- --ignored --nocapture
    /// writes every kind of map in every style for the real default planet.
    #[test]
    #[ignore]
    fn preview_maps() {
        let dir = std::env::var("AUTBOT_MAP_PREVIEW").unwrap_or_else(|_| "map_preview".into());
        std::fs::create_dir_all(&dir).unwrap();
        let (cosmos, g) = planet();
        let (c, w) = hamlet(&g);
        let t0 = std::time::Instant::now();
        let walker = Profile::default();
        let pl = Planner { ground: &g, world: &w, profile: &walker, cell: None };
        let bed = &w.buildings[w.building("home_a").unwrap()];
        let from = End::In { building: w.building("home_a").unwrap(), floor: 1, room: 1, pos: bed.floor(1).unwrap().rooms[1].center() };
        let inn = w.building("inn").unwrap();
        let to = End::In { building: inn, floor: 1, room: 1, pos: w.buildings[inn].floors[1].rooms[1].center() };
        let r1 = pl.plan(&from, &to).unwrap();
        let hike_to = [c[0] + 1400.0, c[1] + 1100.0];
        let r2 = Planner { ground: &g, world: &w, profile: &Profile::preset("hiker").unwrap(), cell: None }.plan(&End::Out([c[0] - 60.0, c[1] + 20.0]), &End::Out(hike_to)).unwrap();
        let r3 = Planner { ground: &g, world: &w, profile: &Profile::preset("car").unwrap(), cell: None }.plan(&End::Out([c[0] - 850.0, c[1]]), &End::Out([c[0] + 5.0, c[1] + 280.0])).unwrap();
        println!("routes: bedroom->inn {:.0} m {:.0} s {:?}; hike {:.0} m {:.0} s; car {:.0} m {:.0} s {:?}; {} ms", r1.length_m, r1.time_s, r1.legs, r2.length_m, r2.time_s, r3.length_m, r3.time_s, r3.legs, t0.elapsed().as_millis());
        let line = |r: &Route, col: Option<[f32; 3]>, l: &str| RouteLine { points: r.waypoints.iter().map(|p| p.p2()).collect(), color: col, label: l.into() };
        let mk = |p: [f32; 2], l: &str, i: &str| maps::Marker { pos: Some(p), label: l.into(), icon: i.into(), ..Default::default() };
        let ov = Overlay {
            routes: vec![line(&r1, None, "to the inn"), line(&r3, Some([0.55, 0.2, 0.75]), "by car")],
            markers: vec![mk([c[0] + 120.0, c[1] + 150.0], "Old oak", "tree")],
            player: Some(([c[0] - 95.0, c[1] + 30.0], 60.0)),
            npcs: vec![([c[0] + 5.0, c[1] + 40.0], String::new()), ([c[0] - 20.0, c[1] - 10.0], String::new())],
            ..Default::default()
        };
        for (name, _) in maps::style::PRESETS {
            let st = Style::preset(name).unwrap();
            let t = std::time::Instant::now();
            let (cv, _) = maps::render_area(&g, &w, &AreaSpec { center: [c[0] - 40.0, c[1] + 40.0], size_m: 420.0, width: 1000, height: 760, title: "Goosewick".into(), ..Default::default() }, &st, &ov);
            cv.to_image().save(format!("{dir}/town_{name}.png")).unwrap();
            println!("town {name}: {} ms", t.elapsed().as_millis());
        }
        let hike = Overlay { routes: vec![line(&r2, None, "hike")], markers: vec![mk(hike_to, "Summit camp", "flag")], ..Default::default() };
        for name in ["topo", "scroll", "satellite", "modern"] {
            let st = Style::preset(name).unwrap();
            let (cv, _) = maps::render_area(&g, &w, &AreaSpec { center: [c[0] + 600.0, c[1] + 500.0], size_m: 4000.0, width: 1000, height: 1000, title: "The Goosewick Hills".into(), ..Default::default() }, &st, &hike);
            cv.to_image().save(format!("{dir}/region_{name}.png")).unwrap();
        }
        let (lat, lon) = g.site.latlon();
        let ll = vec![([lat, lon], "Goosewick".to_string())];
        let ovw = Overlay { player_ll: Some([lat, lon]), ..Default::default() };
        for (name, proj, wd, ht) in [("satellite", "globe", 900, 900), ("scroll", "flat", 1200, 640), ("hologram", "globe", 800, 800), ("modern", "flat", 1200, 640)] {
            let st = Style::preset(name).unwrap();
            let t = std::time::Instant::now();
            let (cv, _) = maps::render_world(&g, &ll, &maps::WorldSpec { projection: proj.into(), center: [lat, lon], width: wd, height: ht, title: "Terra".into(), graticule: 30.0 }, &st, &ovw).unwrap();
            cv.to_image().save(format!("{dir}/world_{name}_{proj}.png")).unwrap();
            println!("world {name} {proj}: {} ms", t.elapsed().as_millis());
        }
        let bodies = system_bodies_of(&cosmos, 1.0e6, cosmos.home);
        for name in ["hologram", "scroll", "modern", "dark"] {
            let (cv, _) = maps::render_system(&bodies, &maps::SystemSpec { width: 900, height: 900, title: "The Helion system".into(), scale: "log".into(), labels: true }, &Style::preset(name).unwrap());
            cv.to_image().save(format!("{dir}/system_{name}.png")).unwrap();
        }
        let gi = maps::GalaxyInfo { name: "The Long Spiral".into(), systems: vec![("Helion".into(), [0.0; 3], true)], radius_ly: 50_000.0, arms: 4, seed: 1337 };
        for name in ["hologram", "scroll", "dark"] {
            let (cv, _) = maps::render_galaxy(&gi, 900, 900, "", &Style::preset(name).unwrap());
            cv.to_image().save(format!("{dir}/galaxy_{name}.png")).unwrap();
        }
        let inside = Overlay { routes: vec![RouteLine { points: r1.waypoints.iter().filter(|p| p.building.as_deref() == Some("inn") && p.floor == Some(0)).map(|p| p.p2()).collect(), color: None, label: String::new() }], ..Default::default() };
        for name in ["blueprint", "modern", "scroll"] {
            let (cv, _) = maps::render_interior(&w.buildings[inn], &maps::InteriorSpec { floor: 0, width: 800, height: 600, title: String::new() }, &Style::preset(name).unwrap(), &inside).unwrap();
            cv.to_image().save(format!("{dir}/interior_{name}.png")).unwrap();
        }
        // what the minimap draws (64 cells, scaled up)
        for name in ["minimal", "dark", "scroll"] {
            let mut st = Style::preset(name).unwrap();
            st.paper = 0.0;
            st.wobble = 0.0;
            st.vignette = 0.0;
            let (cv, _) = maps::render_area(&g, &w, &AreaSpec { center: c, size_m: 600.0, width: 64, height: 64, labels: false, bare: true, ..Default::default() }, &st, &Overlay::default());
            image::imageops::resize(&cv.to_image(), 256, 256, image::imageops::FilterType::Nearest).save(format!("{dir}/minimap_{name}.png")).unwrap();
        }
    }
}
