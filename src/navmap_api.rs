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
use std::sync::Arc;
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
    /// cells across (detail of the map image)
    pub cells: u32,
    /// name buildings (hospital, school, house...), districts and places
    pub labels: bool,
}

impl Default for MinimapCfg {
    fn default() -> Self {
        MinimapCfg { enabled: true, style: json!("minimap"), radius_m: 250.0, size: 0.2, rotate: false, round: true, corner: "bottom-right".into(), cells: 288, labels: true }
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
    colors: std::sync::Arc<Vec<u32>>,
    radius: f32,
    /// metres from the image's centre to its edge: more than `radius`, so the image can slide
    /// and turn under the minimap until the next one is ready
    extent: f32,
    /// changes whenever the image does (the renderer uploads it then)
    ver: u64,
    /// the route the image shows (`RouteState::rev`)
    route: u64,
}

/// The way to the marker the player is sent to, drawn on the minimap.
#[derive(Default)]
struct RouteState {
    /// where the route leads, on which body, and by car or on foot
    goal: Option<(P2, usize, bool)>,
    points: Vec<P2>,
    color: Option<[f32; 3]>,
    /// changes whenever the points do
    rev: u64,
    /// being planned on another thread
    job: Option<std::sync::mpsc::Receiver<Vec<P2>>>,
    /// when it was last planned
    time: f64,
}

static MINIMAP_VER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Default)]
pub struct NavState {
    /// navigation data per body name
    /// (shared: scripts, planners and the minimap read them on other threads; an edit copies one only if it is in use)
    pub worlds: HashMap<String, Arc<NavWorld>>,
    pub agents: BTreeMap<u32, Agent>,
    pub minimap: MinimapCfg,
    mini: MiniCache,
    /// where the people on the minimap stand in the entity list
    mini_people: std::cell::RefCell<crate::follow::Finder>,
    mini_style: Option<(String, Style)>,
    /// the minimap image being drawn on another thread
    mini_job: Option<std::sync::mpsc::Receiver<MiniCache>>,
    /// set while the engine renders a still for an agent (no minimap in those)
    pub capturing: bool,
    /// a person is watching in real time: routes are planned on other threads (stills and `step` plan at once, so
    /// that they come out the same every time)
    pub live: bool,
    plans: Vec<PlanJob>,
    route: RouteState,
    pub frame: u64,
    /// where the player was last frame and when (for their velocity in avoidance)
    prev_player: Option<(P2, f64)>,
    movers: Vec<(P2, P2, f32)>,
    movers_at: Option<f64>,
}

/// A route being planned on another thread.
struct PlanJob {
    agent: u32,
    goal: String,
    rx: std::sync::mpsc::Receiver<Result<Route, String>>,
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
        worlds: e.nav.worlds.iter().map(|(k, w)| (k.clone(), NavWorld::clone(w))).collect(),
        agents: e.nav.agents.values().filter(|a| !a.external).map(|a| AgentSave { id: a.id, profile: a.profile.clone(), behaviour: a.behaviour.clone(), pace: a.pace, foot_offset: a.foot_offset }).collect(),
        minimap: e.nav.minimap.clone(),
    };
    serde_json::to_value(s).unwrap_or(Value::Null)
}

pub fn load(e: &mut Engine, v: &Value) -> Result<(), String> {
    let s: NavSave = serde_json::from_value(v.clone()).map_err(|er| format!("nav: {er}"))?;
    e.nav.worlds = s
        .worlds
        .into_iter()
        .map(|(k, mut w)| {
            w.reindex();
            (k, Arc::new(w))
        })
        .collect();
    e.nav.plans.clear();
    e.nav.route = RouteState { rev: e.nav.route.rev + 1, ..Default::default() };
    e.nav.agents.clear();
    for a in s.agents {
        let mut ag = Agent::new(a.id, a.profile, a.behaviour, a.foot_offset);
        ag.pace = a.pace;
        e.nav.agents.insert(a.id, ag);
    }
    e.nav.minimap = s.minimap;
    e.nav.mini = MiniCache::default();
    e.nav.mini_style = None;
    e.nav.mini_job = None;
    Ok(())
}

fn body_name(e: &Engine) -> String {
    e.cosmos.bodies[e.frame_body].def.name.clone()
}

fn world(e: &Engine) -> Arc<NavWorld> {
    e.nav.worlds.get(&body_name(e)).cloned().unwrap_or_default()
}

fn world_mut(e: &mut Engine) -> &mut NavWorld {
    let n = body_name(e);
    Arc::make_mut(e.nav.worlds.entry(n).or_default())
}

/// The railways that maps show: (body, points) each. They replace the ones before.
pub fn set_rails(e: &mut Engine, lines: Vec<(String, Vec<[f32; 2]>)>) {
    let bodies: Vec<String> = e.nav.worlds.iter().filter(|(_, w)| !w.rails.is_empty()).map(|(n, _)| n.clone()).chain(lines.iter().map(|l| l.0.clone())).collect();
    for n in bodies {
        let new: Vec<_> = lines.iter().filter(|l| l.0 == n).map(|l| l.1.clone()).collect();
        if e.nav.worlds.get(&n).is_some_and(|w| w.rails == new) {
            continue;
        }
        let w = Arc::make_mut(e.nav.worlds.entry(n).or_default());
        w.rails = new;
        w.rev += 1;
    }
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
            return Err(format!("unknown minimap field '{k}'. Fields: enabled, style, radius_m, size, rotate, round, corner, cells, labels"));
        }
        cur[k] = v.clone();
    }
    let m: MinimapCfg = serde_json::from_value(cur).map_err(|er| format!("minimap: {er}"))?;
    Style::resolve(&m.style)?;
    if !["top-right", "top-left", "bottom-right", "bottom-left"].contains(&m.corner.as_str()) {
        return Err("corner: top-right, top-left, bottom-right or bottom-left".into());
    }
    e.nav.minimap = MinimapCfg { radius_m: m.radius_m.clamp(20.0, 200_000.0), size: m.size.clamp(0.08, 0.9), cells: m.cells.clamp(16, crate::renderer::MINIMAP_TEX), ..m };
    e.nav.mini = MiniCache::default();
    e.nav.mini_style = None;
    e.nav.mini_job = None;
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
    // the major cities of an Earth body (earth.rs) on its world maps
    if kind == "world" && e.cosmos.bodies[e.frame_body].data.earth && p.get("cities").and_then(|x| x.as_bool()).unwrap_or(true) {
        for c in &crate::earth::CITIES {
            ov.markers.push(maps::Marker { lat: Some(c.lat), lon: Some(c.lon), label: c.name.to_string(), icon: "dot".into(), size: 9.0, ..Default::default() });
        }
    }
    // and the planned cities and roads of any other (architect/highways/globe.rs)
    if matches!(kind, "world" | "globe" | "planet")
        && p.get("cities").and_then(|x| x.as_bool()).unwrap_or(true)
        && let Some(plan) = crate::architect::highways::globe::world_of(&e.cosmos.bodies[e.frame_body].def.name)
    {
        for (i, c) in plan.cities.iter().enumerate() {
            let label = if i < 40 { c.name.clone() } else { String::new() };
            ov.markers.push(maps::Marker { lat: Some(c.lat), lon: Some(c.lon), label, icon: "dot".into(), size: if i < 8 { 9.0 } else { 6.0 }, ..Default::default() });
        }
        ov.lines = plan.roads.iter().map(|r| (r.line.clone(), if r.ferry { 0 } else if r.vehicles_per_day > 15_000.0 { 2 } else { 1 })).collect();
    }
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
            let pb = BodyProbe { data: b.data.clone(), stamps: std::sync::Arc::new(Default::default()), site: crate::universe::Site::new(i, b.def.radius, 0.0, 0.0) };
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
            e.nav.mini_job = None;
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

/// Things that move but do not give way to walkers: the player, vehicles, dynamic entities that are moving.
/// What walkers have to look out for: the player on foot, vehicles, rolling things (position, velocity, radius).
/// Worked out once a frame.
pub fn movers(e: &mut Engine) -> Vec<(P2, P2, f32)> {
    if e.nav.movers_at != Some(e.time) {
        let agents = std::mem::take(&mut e.nav.agents);
        e.nav.movers = moving_obstacles(e, &agents);
        e.nav.agents = agents;
        e.nav.movers_at = Some(e.time);
    }
    e.nav.movers.clone()
}

/// The same without the cars: those who need their outlines have `traffic::world::cars_about`.
pub fn movers_on_foot(e: &mut Engine) -> Vec<(P2, P2, f32)> {
    movers(e).into_iter().filter(|m| m.2 != CAR_R).collect()
}

/// How far from the middle of a car people keep who know nothing of its shape, m.
const CAR_R: f32 = 2.2;

fn moving_obstacles(e: &mut Engine, agents: &BTreeMap<u32, Agent>) -> Vec<(P2, P2, f32)> {
    let mut out = vec![];
    let me = player_xyz(e);
    let p = [me[0], me[2]];
    let v = match e.nav.prev_player {
        Some((q, t)) if e.time > t => {
            let h = (e.time - t) as f32;
            let v = [(p[0] - q[0]) / h, (p[1] - q[1]) / h];
            // a teleport is not a speed
            if v[0].abs() + v[1].abs() < 80.0 { v } else { [0.0, 0.0] }
        }
        _ => [0.0, 0.0],
    };
    e.nav.prev_player = Some((p, e.time));
    let in_car = e.vehicles.driving.is_some();
    if !in_car {
        out.push((p, v, 0.35));
    }
    for veh in &e.vehicles.list {
        if veh.body != e.frame_body {
            continue;
        }
        let c = veh.sim.com;
        let w = veh.sim.com_v;
        out.push(([c.x as f32, c.z as f32], [w.x as f32, w.z as f32], CAR_R));
    }
    let c = e.scripts.ctx.borrow();
    for x in c.entities.iter().filter(|x| x.dynamic && !agents.contains_key(&x.id)) {
        let sp = x.velocity[0].abs() + x.velocity[2].abs();
        if sp > 0.5 {
            out.push(([x.position[0], x.position[2]], [x.velocity[0], x.velocity[2]], (x.scale[0].max(x.scale[2]) * 0.5).min(4.0)));
        }
    }
    out
}

const PLANS_PER_FRAME: usize = 3;
/// Routes being planned on other threads at once.
const MAX_PLAN_JOBS: usize = 4;

pub fn tick(e: &mut Engine, dt: f32) {
    e.nav.frame += 1;
    script_requests(e);
    if !e.nav.agents.is_empty() {
        tick_agents(e, dt);
    }
    // what scripts can read back
    {
        let w = world(e);
        let mut c = e.scripts.ctx.borrow_mut();
        c.nav_status.clear();
        c.nav_status.extend(e.nav.agents.iter().map(|(id, a)| (*id, a.state.name())));
        c.nav_world = Some(w);
    }
    if e.nav.minimap.enabled {
        refresh_route(e);
        refresh_minimap(e);
    }
}

fn tick_agents(e: &mut Engine, dt: f32) {
    let fb = e.frame_body;
    let home = e.cosmos.home;
    let bname = body_name(e);
    let hour = e.settings.time_of_day;
    let now = e.time;
    if e.nav.agents.values().all(|a| a.external) {
        // only people the population walks: nothing to do but forget those whose entity is gone
        if e.nav.frame.is_multiple_of(120) {
            let alive: std::collections::HashSet<u32> = e.scripts.ctx.borrow().entities.iter().map(|x| x.id).collect();
            e.nav.agents.retain(|id, _| alive.contains(id));
        }
        return;
    }
    // (planned for further down; the entity list is walked once, and entities are found by their place in it)
    let obstacles = movers(e);
    let mut agents = std::mem::take(&mut e.nav.agents);
    // forget agents whose entity is gone; skip those on other bodies
    let mut slots: HashMap<u32, usize> = HashMap::with_capacity(agents.len());
    let positions: HashMap<u32, [f32; 3]> = {
        let c = e.scripts.ctx.borrow();
        for (i, x) in c.entities.iter().enumerate() {
            if agents.contains_key(&x.id) {
                slots.insert(x.id, i);
            }
        }
        slots.values().map(|i| &c.entities[*i]).filter(|x| if x.body.is_empty() { fb == home } else { x.body == bname }).map(|x| (x.id, entity_xyz(e, x))).collect()
    };
    agents.retain(|id, _| slots.contains_key(id));
    let mut events = vec![];
    for a in agents.values_mut().filter(|a| !a.external) {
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
    // routes planned on other threads that are ready (dropped if the agent has changed its mind since)
    let mut plans = std::mem::take(&mut e.nav.plans);
    plans.retain(|job| {
        let r = match job.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return true,
            Err(_) => Err("the planner stopped".into()),
        };
        if let (Some(a), Some(me)) = (agents.get_mut(&job.agent), positions.get(&job.agent))
            && a.state == State::Planning
            && !a.want_plan
        {
            events.push(match r {
                Ok(route) => {
                    a.take_route(route, [me[0], me[2]]);
                    Event::Departed(a.id, job.goal.clone())
                }
                Err(er) => a.fail(er),
            });
        }
        false
    });
    e.nav.plans = plans;
    // planning, a few per frame
    let room = if e.nav.live { MAX_PLAN_JOBS.saturating_sub(e.nav.plans.len()) } else { PLANS_PER_FRAME };
    let pending: Vec<u32> = agents.values().filter(|a| a.want_plan && positions.contains_key(&a.id) && !e.nav.plans.iter().any(|j| j.agent == a.id)).map(|a| a.id).take(room).collect();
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
            let to = resolve(e, &w, &target_value(&goal)).map(|(to, _)| to);
            if e.nav.live && let Ok(to) = &to {
                let (tx, rx) = std::sync::mpsc::channel();
                let (g, w, profile, to) = (probe(e), w.clone(), a.profile.clone(), to.clone());
                crate::engine::side_pool().spawn(move || {
                    let r = crate::robust::guard_result("the route planner", || Planner { ground: &g, world: &w, profile: &profile, cell: None }.plan(&from, &to));
                    let _ = tx.send(r);
                });
                e.nav.plans.push(PlanJob { agent: id, goal: goal.describe(), rx });
                continue;
            }
            let r = to.and_then(|to| plan(e, &w, &a.profile, &from, &to, None));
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
    let moving: Vec<u32> = agents.values().filter(|a| !a.external && a.state == State::Moving && positions.contains_key(&a.id)).map(|a| a.id).collect();
    let mut sep = agents::separation(&moving.iter().map(|id| ([positions[id][0], positions[id][2]], agents[id].profile.radius)).collect::<Vec<_>>());
    // predictive avoidance: of each other, and of things that do not give way (player, vehicles, rolling things)
    let standing: Vec<u32> = agents.values().filter(|a| (a.external || a.state != State::Moving) && positions.contains_key(&a.id) && a.profile.radius < 1.0).map(|a| a.id).collect();
    let all: Vec<(P2, P2, f32)> = moving
        .iter()
        .chain(standing.iter())
        .map(|id| {
            let p = [positions[id][0], positions[id][2]];
            (p, agents[id].desired_velocity(p), agents[id].profile.radius)
        })
        .collect();
    let avoid = agents::avoidance(&all, &obstacles, 3.0);
    for (k, s) in sep.iter_mut().enumerate() {
        s[0] += avoid[k][0];
        s[1] += avoid[k][1];
    }
    // people standing about step out of the way too
    let mut sidesteps: Vec<(u32, P2)> = vec![];
    for (k, id) in standing.iter().enumerate() {
        let f = avoid[moving.len() + k];
        if f[0].abs() + f[1].abs() > 0.05 && !agents[id].external {
            sidesteps.push((*id, [f[0] * dt, f[1] * dt]));
        }
    }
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
    for (id, d) in sidesteps {
        let q = positions[&id];
        let np = [q[0] + d[0], q[2] + d[1]];
        let foot = agents[&id].foot_offset;
        updates.push((id, [np[0], e.ground(np[0], np[1]) + foot, np[1]], None));
    }
    {
        let mut c = e.scripts.ctx.borrow_mut();
        for (id, p, yaw) in updates {
            let Some(i) = c.find(id as i64) else { continue };
            let x = &mut c.entities[i];
            x.position = p;
            if let Some(y) = yaw {
                // `y` is a compass bearing; characters face +z and most other models -z
                let person = x.mesh.contains("characters/") || e.anims.models.get(&x.mesh).is_some_and(|m| m.as_ref().is_ok_and(|m| m.clip("walk").is_some() && m.clip("idle").is_some()));
                let want = if person { 180.0 - y } else { -y };
                // nobody turns on the spot in one frame
                let d = (want - x.rotation[0] + 180.0).rem_euclid(360.0) - 180.0;
                x.rotation[0] += (d * (1.0 - (-10.0 * dt).exp())).clamp(-400.0 * dt, 400.0 * dt);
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

/// Distance from `p` to the line through `pts`, and the segment it is nearest to.
fn off_route(p: P2, pts: &[P2]) -> (f32, usize) {
    let mut best = (f32::INFINITY, 0);
    for (i, s) in pts.windows(2).enumerate() {
        let (a, b) = (s[0], s[1]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let len2 = d[0] * d[0] + d[1] * d[1];
        let t = if len2 > 1e-6 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2).clamp(0.0, 1.0) } else { 0.0 };
        let q = crate::nav::world::dist(p, [a[0] + d[0] * t, a[1] + d[1] * t]);
        if q < best.0 {
            best = (q, i);
        }
    }
    best
}

/// Plan the way to the marker with `route`, on another thread, when there is one worth planning: again when the
/// goal moves, the player strays or changes between walking and driving, and never more than every two seconds.
fn refresh_route(e: &mut Engine) {
    let p = player_xyz(e);
    let me = [p[0], p[2]];
    let driving = e.vehicles.driving.is_some();
    let want = e.game_ui.widgets.values().filter(|w| w.kind == "marker" && w.route && w.visible).find_map(|w| {
        let q = w.position?;
        Some(([q[0] as f32, q[2] as f32], crate::game_ui::color(&w.color).ok()))
    });
    let far = |q: P2| crate::nav::world::dist(q, me);
    let want = want.filter(|(q, _)| (25.0..6000.0).contains(&far(*q)));
    let r = &mut e.nav.route;
    let Some((goal, color)) = want else {
        if r.goal.is_some() || !r.points.is_empty() {
            *r = RouteState { rev: r.rev + 1, ..Default::default() };
        }
        return;
    };
    if let Some(rx) = &r.job {
        match rx.try_recv() {
            Ok(points) => {
                r.points = points;
                r.rev += 1;
                r.job = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => r.job = None,
        }
    }
    r.color = color.map(|c| [(c & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c >> 16 & 255) as f32 / 255.0]);
    let body = e.frame_body;
    let same = r.goal.is_some_and(|(g, b, d)| b == body && d == driving && crate::nav::world::dist(g, goal) < 15.0);
    let strayed = !r.points.is_empty() && off_route(me, &r.points).0 > 35.0;
    // (no way was found: try again now and then, from wherever the player is by then)
    let stale = r.points.is_empty() && e.time - r.time > 15.0;
    if same && !strayed && !stale || e.time - r.time < 2.0 && r.goal.is_some() && r.time <= e.time {
        return;
    }
    if !same {
        r.points.clear();
        r.rev += 1;
    }
    r.goal = Some((goal, body, driving));
    r.time = e.time;
    let (tx, rx) = std::sync::mpsc::channel();
    r.job = Some(rx);
    let (w, g) = (world(e), probe(e));
    std::thread::spawn(move || {
        crate::robust::step_back();
        let profile = Profile::preset(if driving { "car" } else { "walker" }).unwrap_or_default();
        let (a, b) = (locate(&w, me, None), locate(&w, goal, None));
        let end = |x: End| if driving { End::Out(x.p2()) } else { x };
        let points = Planner { ground: &g, world: &w, profile: &profile, cell: None }.plan(&end(a), &end(b)).map(|r| r.waypoints.iter().map(|q| [q.x, q.z]).collect()).unwrap_or_default();
        let _ = tx.send(points);
    });
}

/// Which corner the minimap is in and how much of it (height, in pixels at 1080p and normal HUD size) it takes.
pub fn minimap_space(e: &Engine) -> Option<(String, f32)> {
    let m = &e.nav.minimap;
    (m.enabled && !e.nav.mini.colors.is_empty()).then(|| (m.corner.clone(), m.size * 1080.0 + 62.0))
}

fn refresh_minimap(e: &mut Engine) {
    let m = e.nav.minimap.clone();
    let p = player_xyz(e);
    let heading = if m.rotate { e.yaw_deg() } else { 0.0 };
    let rev = e.nav.worlds.get(&body_name(e)).map(|w| w.rev).unwrap_or(0);
    let c = &e.nav.mini;
    let moved = crate::nav::world::dist(c.center, [p[0], p[2]]);
    let turn = ((heading - c.heading + 540.0).rem_euclid(360.0) - 180.0).abs();
    let same = !c.colors.is_empty() && c.body == e.frame_body && c.radius == m.radius_m && c.n == m.cells;
    // the image slides under the arrow, so it only needs redrawing before its spare edge runs out
    let spare = c.extent - m.radius_m;
    let route = e.nav.route.rev;
    // with a route the image is drawn again a little sooner, so the line starts at the player
    let reach = if e.nav.route.points.is_empty() { spare * 0.35 } else { (spare * 0.35).min(m.radius_m * 0.04) };
    let fresh = same && c.rev == rev && c.route == route && moved < reach && turn < 25.0 && e.time - c.time < 10.0;
    if fresh || same && e.time - c.time < 0.12 {
        return;
    }
    // the image is drawn on another thread so walking never stalls a frame
    if let Some(rx) = &e.nav.mini_job {
        match rx.try_recv() {
            Ok(done) => {
                e.nav.mini_job = None;
                if done.body == e.frame_body && done.radius == m.radius_m && done.n == m.cells {
                    e.nav.mini = done;
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => e.nav.mini_job = None,
        }
        return;
    }
    let key = serde_json::to_string(&m.style).unwrap_or_default();
    let st = match &e.nav.mini_style {
        Some((k, s)) if *k == key => s.clone(),
        _ => {
            let s = minimap_style(&m.style);
            e.nav.mini_style = Some((key, s.clone()));
            s
        }
    };
    let w = world(e);
    let g = probe(e);
    let (time, body) = (e.time, e.frame_body);
    let extent = minimap_extent(&m);
    let spec = AreaSpec { center: [p[0], p[2]], size_m: extent * 2.0, width: m.cells, height: m.cells, heading, labels: false, bare: true, ..Default::default() };
    let (tx, rx) = std::sync::mpsc::channel();
    e.nav.mini_job = Some(rx);
    let r = &e.nav.route;
    let mut ov = Overlay::default();
    if r.points.len() > 1 {
        // what lies behind the player is not shown
        let (_, at) = off_route(spec.center, &r.points);
        let points = std::iter::once(spec.center).chain(r.points[at + 1..].iter().copied()).collect();
        ov.routes.push(RouteLine { points, color: r.color, label: String::new() });
    }
    std::thread::spawn(move || {
        // (the drawing shares its rows out; on rayon's own pool that woke every core about twice a second in a flight,
        // and each time the frame, crowded out, took 10 to 20 ms longer)
        let (cv, _) = crate::engine::side_pool().install(|| maps::render_area(&g, &w, &spec, &st, &ov));
        let colors = std::sync::Arc::new(cv.px.iter().map(|c| pack(*c, 1.0)).collect());
        let ver = MINIMAP_VER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let _ = tx.send(MiniCache { center: spec.center, heading, rev, time, body, n: spec.width, colors, radius: m.radius_m, extent, ver, route });
    });
}

/// How far the minimap image reaches from its centre: the minimap's radius plus a spare edge
/// (a square heading-up minimap needs more, for its corners when it turns).
fn minimap_extent(m: &MinimapCfg) -> f32 {
    m.radius_m * if m.round || !m.rotate { 1.25 } else { 1.6 }
}

/// The style the minimap draws its image with: the named style, without paper, wobble,
/// vignette or pixelation (the frame and edge are drawn by the HUD).
fn minimap_style(v: &Value) -> Style {
    let mut s = Style::resolve(v).unwrap_or_else(|_| Style::preset("minimap").unwrap());
    s.paper = 0.0;
    s.wobble = 0.0;
    s.vignette = 0.0;
    s.round = false;
    s.pixelate = 0;
    s.route_width = 5.0;
    s.route_dash = None;
    s
}

/// What a building is called on the minimap: its name, or else what it is.
fn building_label(b: &Building) -> String {
    if !b.name.is_empty() {
        return b.name.clone();
    }
    let k = if b.kind.is_empty() { "building" } else { b.kind.as_str() };
    let mut out = String::new();
    for (i, wd) in k.split(['_', '-', ' ']).filter(|x| !x.is_empty()).enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let mut ch = wd.chars();
        if let Some(f) = ch.next() {
            out.extend(f.to_uppercase());
            out.push_str(ch.as_str());
        }
    }
    out
}

/// Places that name an area (drawn larger, in capitals) rather than a spot.
fn is_area_place(kind: &str) -> bool {
    matches!(kind.to_ascii_lowercase().as_str(), "district" | "zone" | "neighbourhood" | "neighborhood" | "quarter" | "suburb" | "ward" | "borough" | "area" | "region" | "town" | "city" | "village" | "hamlet" | "park")
}

/// A label the minimap may draw: where (world x, z), the text, how important (lower first) and its look.
struct MiniLabel {
    at: P2,
    text: String,
    rank: u32,
    big: bool,
    accent: Option<[f32; 3]>,
}

/// Labels for the minimap around `center` within `radius` metres, most important first.
fn minimap_labels(w: &NavWorld, center: P2, radius: f32) -> Vec<MiniLabel> {
    let mut out = vec![];
    let near = |q: P2| crate::nav::world::dist(q, center) < radius * 1.05;
    for p in w.places.iter().filter(|p| p.room.is_none() && p.building.is_none() && near(p.pos)) {
        let area = is_area_place(&p.kind);
        out.push(MiniLabel { at: p.pos, text: if area { p.name.to_uppercase() } else { p.name.clone() }, rank: if area { 0 } else { 3 }, big: area, accent: None });
    }
    for b in &w.buildings {
        if b.footprint.is_empty() {
            continue;
        }
        let n = b.footprint.len() as f32;
        let at = [b.footprint.iter().map(|q| q[0]).sum::<f32>() / n, b.footprint.iter().map(|q| q[1]).sum::<f32>() / n];
        if !near(at) {
            continue;
        }
        let group = maps::style::building_group(&b.kind);
        let rank = match group {
            "medical" | "civic" => 1,
            "worship" | "transit" | "commercial" => 2,
            "industrial" => 4,
            _ => 5,
        };
        // houses only when zoomed in far enough to tell them apart
        if rank == 5 && radius > 180.0 {
            continue;
        }
        out.push(MiniLabel { at, text: building_label(b), rank, big: false, accent: maps::style::building_group_color(group) });
    }
    out.sort_by(|a, b| a.rank.cmp(&b.rank).then(crate::nav::world::dist(a.at, center).total_cmp(&crate::nav::world::dist(b.at, center))));
    out
}

fn quad(pos: [f32; 2], size: [f32; 2], color: u32, radius: f32, ring: f32) -> Glyph {
    Glyph { pos, size, ch: 0, color, _pad: [radius.to_bits(), ring.to_bits()] }
}

/// Glyph code of the minimap image and of the player arrow (see shaders/text.wgsl).
const CH_MINIMAP: u32 = 0xFFFF_FF01;
const CH_ARROW: u32 = 0xFFFF_FF02;

/// Font size of a label whose capitals are about `chh` pixels tall.
fn label_size(chh: f32) -> f32 {
    chh * 1.3
}

/// Label text centred on `c`, capitals about `chh` pixels tall.
fn smooth_text(g: &mut Vec<Glyph>, c: [f32; 2], text: &str, chh: f32, color: u32) {
    crate::uikit::text_centre(g, c[0], c[1], text, crate::uikit::Style::new(crate::uikit::Font::Sans, label_size(chh), color).bold(0.45));
}

/// Draws the minimap into the HUD glyphs (colours 0xAABBGGRR, sRGB) and returns its image
/// for the renderer: (version, cells across, pixels).
pub fn minimap_glyphs(e: &Engine, w: u32, h: u32, g: &mut Vec<Glyph>) -> Option<(u64, u32, std::sync::Arc<Vec<u32>>, [f32; 4])> {
    let m = &e.nav.minimap;
    let c = &e.nav.mini;
    if !m.enabled || e.nav.capturing || c.colors.is_empty() || c.body != e.frame_body {
        return None;
    }
    let st = e.nav.mini_style.as_ref().map(|s| s.1.clone()).unwrap_or_else(|| Style::preset("minimap").unwrap());
    let ctx = e.scripts.ctx.borrow();
    let npcs = places_of(&ctx.entities, e.nav.agents.keys().copied(), &mut e.nav.mini_people.borrow_mut());
    let heading = if m.rotate { e.yaw_deg() } else { 0.0 };
    let blips: Vec<Blip> = e.game_ui.widgets.values().filter(|w| w.kind == "marker" && w.visible).filter_map(|w| {
        let q = w.position?;
        Some(Blip { at: [q[0] as f32, q[2] as f32], color: crate::game_ui::color(&w.color).unwrap_or(u32::MAX), main: w.route })
    }).collect();
    let view = MiniView { scale: e.settings.hud_scale, blips: &blips, cfg: m, heading, radius: m.radius_m, n: c.n, image_center: c.center, image_heading: c.heading, image_extent: c.extent, player: player_xyz(e), yaw_deg: e.yaw_deg(), style: &st, world: e.nav.worlds.get(&body_name(e)).map(|w| &**w), npcs: &npcs };
    draw_minimap(&view, w, h, g);
    Some((c.ver, c.n, c.colors.clone(), minimap_image_view(&view)))
}

/// Where these entities stand (x, z). A city has hundreds of people among tens of thousands of entities: looking for each
/// by itself took 2 ms a frame, a walk through the whole list still half of one.
fn places_of(entities: &[crate::scene::Entity], ids: impl Iterator<Item = u32>, finder: &mut crate::follow::Finder) -> Vec<P2> {
    finder.find(ids, entities.len(), |i| entities[i].id).into_iter().map(|i| [entities[i].position[0], entities[i].position[2]]).collect()
}

/// Something to go to: a marker of the game UI.
pub struct Blip {
    pub at: P2,
    pub color: u32,
    /// the one the route leads to (drawn larger)
    pub main: bool,
}

/// Everything the minimap frame needs, apart from the image itself.
pub struct MiniView<'a> {
    pub cfg: &'a MinimapCfg,
    /// degrees that point up now (0 = north up)
    pub heading: f32,
    pub radius: f32,
    pub n: u32,
    /// the point (x, z) the image is centred on: the player when it was drawn
    pub image_center: P2,
    /// the heading the image was drawn with
    pub image_heading: f32,
    /// metres from the image's centre to its edge
    pub image_extent: f32,
    pub player: [f32; 3],
    pub yaw_deg: f32,
    pub style: &'a Style,
    pub world: Option<&'a NavWorld>,
    pub npcs: &'a [P2],
    pub blips: &'a [Blip],
    /// the player's HUD size
    pub scale: f32,
}

/// How the shader finds the minimap image under the screen minimap (see shaders/text.wgsl):
/// [shift u, shift v, scale, rotation]. The player stays in the middle of the minimap and the
/// image, drawn a moment ago around where they were then, slides and turns under them.
pub fn minimap_image_view(v: &MiniView) -> [f32; 4] {
    let a = v.image_heading.to_radians();
    let (ca, sa) = (a.cos(), a.sin());
    let (dx, dz) = (v.player[0] - v.image_center[0], v.player[2] - v.image_center[1]);
    let side = v.image_extent * 2.0;
    [(dx * ca + dz * sa) / side, (-dx * sa + dz * ca) / side, v.radius / v.image_extent, (v.image_heading - v.heading).to_radians()]
}

/// The minimap's quads: shadow, image, frame, labels, NPCs, the player arrow and north.
pub fn draw_minimap(v: &MiniView, w: u32, h: u32, g: &mut Vec<Glyph>) {
    let m = v.cfg;
    let st = v.style;
    // one "unit" is a pixel at 1440p, so the frame keeps its look at every resolution
    let u = (h as f32 / 1440.0).max(0.6);
    let size = (h as f32 * m.size * v.scale).min(w.min(h) as f32 * 0.9).round();
    let margin = (24.0 * u).round();
    let x0 = if m.corner.ends_with("left") { margin } else { w as f32 - size - margin };
    let y0 = if m.corner.starts_with("bottom") { h as f32 - size - margin - 44.0 * u } else { margin };
    let r = size * 0.5;
    let corner = if m.round { r } else { 14.0 * u };
    let center = [x0 + r, y0 + r];
    let frame = pack(st.border_color.0, 0.92);
    let ring_w = (3.0 * u).max(2.0);
    // soft shadow, the map, then a thin frame
    for (grow, a) in [(6.0 * u, 0.10), (3.5 * u, 0.16), (1.5 * u, 0.22)] {
        g.push(quad([x0 - grow, y0 - grow + 2.0 * u], [size + grow * 2.0, size + grow * 2.0], pack([0.0; 3], a), corner + grow, 0.0));
    }
    g.push(Glyph { pos: [x0, y0], size: [size, size], ch: CH_MINIMAP, color: pack([1.0; 3], 1.0), _pad: [corner.to_bits(), v.n] });
    g.push(quad([x0, y0], [size, size], frame, corner, ring_w));
    g.push(quad([x0 + ring_w, y0 + ring_w], [size - ring_w * 2.0, size - ring_w * 2.0], pack([1.0; 3], 0.18), (corner - ring_w).max(0.0), (1.0 * u).max(1.0)));

    let mpp = v.radius * 2.0 / size;
    let a = v.heading.to_radians();
    let (ca, sa) = (a.cos(), a.sin());
    let p = v.player;
    let inside = |q: [f32; 2], pad: f32| -> bool {
        let (du, dv) = (q[0] - center[0], q[1] - center[1]);
        if m.round {
            (du * du + dv * dv).sqrt() <= r - pad
        } else {
            du.abs() <= r - pad && dv.abs() <= r - pad
        }
    };
    let to_px = |q: [f32; 2]| -> [f32; 2] {
        let (dx, dz) = (q[0] - p[0], q[1] - p[2]);
        [center[0] + (dx * ca + dz * sa) / mpp, center[1] + (-dx * sa + dz * ca) / mpp]
    };
    // NPCs: small dots with a dark rim
    let npc = pack(st.npc.0, 1.0);
    let rim = pack([0.08, 0.08, 0.1], 0.85);
    let nd = (7.0 * u).max(5.0);
    for q in v.npcs {
        let q = to_px(*q);
        if inside(q, ring_w + nd) {
            g.push(quad([q[0] - nd * 0.5 - 1.5 * u, q[1] - nd * 0.5 - 1.5 * u], [nd + 3.0 * u, nd + 3.0 * u], rim, nd, 0.0));
            g.push(quad([q[0] - nd * 0.5, q[1] - nd * 0.5], [nd, nd], npc, nd, 0.0));
        }
    }
    // labels: districts, then hospitals, schools and other civic buildings, then shops and
    // the like, then houses when zoomed in; any that would overlap are left out
    if let Some(wd) = v.world.filter(|_| m.labels) {
        let chh = (11.0 * u).round().max(8.0);
        let pad = (4.0 * u).round();
        let around = |q: [f32; 2], s: f32| [q[0] - s * u, q[1] - s * u, q[0] + s * u, q[1] + s * u];
        let mut taken: Vec<[f32; 4]> = vec![around(center, 14.0)];
        taken.extend(v.blips.iter().map(|b| around(to_px(b.at), 13.0)));
        let mut drawn = 0;
        for l in minimap_labels(wd, [p[0], p[2]], v.radius) {
            if drawn >= 8 {
                break;
            }
            let sz = if l.big { (chh * 1.2).round() } else { chh };
            let q = to_px(l.at);
            let tw = crate::uikit::width(&l.text, crate::uikit::Font::Sans, label_size(sz));
            let dot = if l.accent.is_some() { sz * 0.55 + pad * 0.5 } else { 0.0 };
            let (bw, bh) = (tw + pad * 2.0 + dot, sz + pad * 1.4);
            // the building itself stays visible: the label sits just above it
            let cy = if l.big { q[1] } else { q[1] - bh * 0.5 - 3.0 * u };
            let rect = [q[0] - bw * 0.5, cy - bh * 0.5, q[0] + bw * 0.5, cy + bh * 0.5];
            let corners = [[rect[0], rect[1]], [rect[2], rect[1]], [rect[0], rect[3]], [rect[2], rect[3]]];
            if !corners.iter().all(|k| inside(*k, ring_w + 2.0 * u)) {
                continue;
            }
            if taken.iter().any(|t| !(rect[2] < t[0] || rect[0] > t[2] || rect[3] < t[1] || rect[1] > t[3])) {
                continue;
            }
            taken.push(rect);
            drawn += 1;
            let bg_a = if l.big { 0.45 } else { 0.78 };
            g.push(quad([rect[0], rect[1]], [bw, bh], pack(st.halo.map(|h| h.0).unwrap_or([0.08, 0.1, 0.12]), bg_a), bh * 0.5, 0.0));
            if let Some(ac) = l.accent {
                let d = sz * 0.55;
                g.push(quad([rect[0] + pad, cy - d * 0.5], [d, d], pack(ac, 1.0), d * 0.5, 0.0));
            }
            let ink = if l.big { pack([1.0, 0.93, 0.72], 1.0) } else { pack(st.ink.0, 1.0) };
            smooth_text(g, [q[0] + dot * 0.5, cy + 0.5 * u], &l.text, sz, ink);
        }
    }
    // where to go: on the spot, or on the rim in its direction when it is off the map
    for b in v.blips {
        let q = to_px(b.at);
        let d = (if b.main { 22.0 } else { 18.0 } * u).round();
        let edge = r - ring_w - d * 0.35;
        let (dx, dy) = (q[0] - center[0], q[1] - center[1]);
        let over = if m.round { dx.hypot(dy) } else { dx.abs().max(dy.abs()) } / edge.max(1.0);
        let (q, d) = if over > 1.0 { ([center[0] + dx / over, center[1] + dy / over], (d * 0.85).round()) } else { (q, d) };
        let o = d + 5.0 * u;
        g.push(quad([q[0] - o * 0.5, q[1] - o * 0.5], [o, o], pack([0.05, 0.06, 0.08], 0.9), o, 0.0));
        g.push(quad([q[0] - d * 0.5, q[1] - d * 0.5], [d, d], b.color | 0xff00_0000, d, 0.0));
        if over <= 1.0 {
            let c = d * 0.36;
            g.push(quad([q[0] - c * 0.5, q[1] - c * 0.5], [c, c], pack([0.05, 0.06, 0.08], 0.9), c, 0.0));
        }
    }
    // the player: an arrow pointing where they face
    let yaw = (v.yaw_deg - v.heading).to_radians();
    let ar = (30.0 * u).round();
    let me = center;
    g.push(quad([me[0] - ar * 0.42, me[1] - ar * 0.42 + 1.5 * u], [ar * 0.84, ar * 0.84], pack([0.0; 3], 0.25), ar, 0.0));
    g.push(Glyph { pos: [me[0] - ar * 0.5, me[1] - ar * 0.5], size: [ar, ar], ch: CH_ARROW, color: pack(st.player.0, 1.0), _pad: [yaw.to_bits(), 0] });
    // north: a small badge on the rim
    let nr = r - ring_w * 0.5;
    let nn = [center[0] - a.sin() * nr, center[1] - a.cos() * nr];
    let bd = (22.0 * u).round();
    g.push(quad([nn[0] - bd * 0.5, nn[1] - bd * 0.5], [bd, bd], frame, bd, 0.0));
    smooth_text(g, [nn[0] + 0.5 * u, nn[1] + 0.5 * u], "N", (bd * 0.55).round(), pack([1.0; 3], 1.0));
}

// ------------------------------------------------------------------ tool registry

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, arr, boolean, int, num, obj, string, Tool};
    const TARGET: &str = "[x, z], [x, y, z], {x, z}, {lat, lon}, an entity id, \"player\", a place name (\"tavern\", \"The Inn/kitchen\") or {building, room, floor}";
    vec![
        // ------------------------------------------------------------ maps
        Tool::new("make_map", "maps and navigation", "Draw a map and save it as a PNG: an area map (town, forest, region), a world map (globe or flat), the solar system, the galaxy, or a building's floor plan. Pick a built-in style (modern, dark, satellite, topo, scroll, blueprint, hologram, pixel, minimal, sketch, minimap) and override any of its fields to reskin it. Can draw routes (planned for you), markers, NPCs and the player.")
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
            .param(boolean("cities", "World maps of an Earth body: mark its major cities (default true)."))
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
        Tool::new("set_minimap", "maps and navigation", "The in-game minimap (the player toggles it with M): on/off, style, zoom, heading-up, round or square, corner, size, labels.")
            .param(boolean("enabled", "Show it."))
            .param(any("style", "Style name or object, as for make_map (default minimap)."))
            .param(num("radius_m", "Metres from the centre to the edge (default 250; houses are named below 180).").range(20.0, 200_000.0))
            .param(num("size", "Fraction of the screen height (default 0.2).").range(0.08, 0.9))
            .param(boolean("rotate", "Heading up instead of north up."))
            .param(boolean("round", "Round (default) or square."))
            .param(string("corner", "Where on screen.").choices(&["top-right", "top-left", "bottom-right", "bottom-left"]))
            .param(int("cells", "Detail: pixels across the map image, smoothed on screen (16-384, default 288).").range(16.0, 384.0))
            .param(boolean("labels", "Name districts, hospitals, schools, police, shops, stations and other buildings, and places; houses when zoomed in (default true)."))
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

    #[test]
    fn people_on_the_minimap_are_found() {
        let ent = |id: u32| crate::scene::Entity { id, position: [id as f32, 5.0, -(id as f32)], ..Default::default() };
        let all: Vec<_> = (1..50).map(ent).collect();
        // those that are gone (or never were) are left out, and nobody shows twice
        assert_eq!(places_of(&all, [40, 7, 999, 7].into_iter(), &mut Default::default()), vec![[7.0, -7.0], [40.0, -40.0]]);
        assert!(places_of(&all, std::iter::empty(), &mut Default::default()).is_empty());
    }

    /// The default star system, and a probe on the home planet at its spawn site.
    fn planet() -> (Cosmos, BodyProbe) {
        let mut cosmos = Cosmos::build(Universe::default(), 1337, 40.0).unwrap();
        let home = cosmos.home;
        let sp = cosmos.pick_spawn(home);
        cosmos.bodies[home].def.spawn = Some(sp);
        let site = cosmos.site(home, sp[0], sp[1]);
        let probe = BodyProbe { data: cosmos.bodies[home].data.clone(), stamps: std::sync::Arc::new(Default::default()), site };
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
        for name in ["minimap", "dark", "scroll"] {
            let st = minimap_style(&json!(name));
            let (cv, _) = maps::render_area(&g, &w, &AreaSpec { center: c, size_m: 600.0, width: 160, height: 160, labels: false, bare: true, ..Default::default() }, &st, &Overlay::default());
            image::imageops::resize(&cv.to_image(), 256, 256, image::imageops::FilterType::Nearest).save(format!("{dir}/minimap_{name}.png")).unwrap();
        }
    }

    /// AUTBOT_MAP_PREVIEW=<folder> [AUTBOT_MINIMAP_BG=<screenshot.png>] cargo test --release preview_minimap -- --ignored --nocapture
    /// draws the in-game minimap with the real HUD shader (needs a GPU or lavapipe) over a
    /// screenshot, for a town at the default zoom and zoomed in.
    #[test]
    #[ignore]
    fn preview_minimap() {
        let dir = std::env::var("AUTBOT_MAP_PREVIEW").unwrap_or_else(|_| "map_preview".into());
        std::fs::create_dir_all(&dir).unwrap();
        let (_cosmos, g) = planet();
        let (c, mut w) = hamlet(&g);
        // a bigger town: civic buildings, shops, a station and two districts
        let b = |id: &str, n: &str, k: &str, dx: f32, dz: f32| house(id, n, k, c[0] + dx, c[1] + dz, false);
        for bd in [
            b("hosp", "", "hospital", 70.0, -80.0),
            b("school", "", "school", -90.0, -85.0),
            b("police", "", "police_station", 95.0, 40.0),
            b("shop", "Corner Shop", "shop", -60.0, 55.0),
            b("station", "", "train_station", 180.0, -30.0),
            b("h1", "", "house", -30.0, 60.0),
            b("h2", "", "house", 50.0, 70.0),
            b("h3", "", "house", -140.0, -20.0),
            b("mill", "", "mill", -200.0, 30.0),
        ] {
            let cc = bd.floors[0].rooms[0].center();
            let base = g.height(cc[0] as f64, cc[1] as f64);
            w.add_building(bd, base).unwrap();
        }
        w.places.push(Place { name: "Old Town".into(), kind: "district".into(), pos: [c[0] - 70.0, c[1] - 140.0], ..Default::default() });
        w.places.push(Place { name: "Riverside".into(), kind: "district".into(), pos: [c[0] + 150.0, c[1] + 140.0], ..Default::default() });
        w.reindex();
        let bg = match std::env::var("AUTBOT_MINIMAP_BG") {
            Ok(p) => image::open(p).unwrap().to_rgba8(),
            Err(_) => image::RgbaImage::from_pixel(2560, 1440, image::Rgba([60, 90, 50, 255])),
        };
        let (bw, bh) = bg.dimensions();
        let player = [c[0] - 5.0, 0.0, c[1] + 10.0];
        let npcs = vec![[c[0] + 30.0, c[1] - 20.0], [c[0] - 70.0, c[1] + 40.0]];
        // one HUD frame: the image drawn around `img_at` with `img_heading`, shown for the player at `player` facing `heading`
        let frame = |cfg: &MinimapCfg, st: &Style, heading: f32, img_at: P2, img_heading: f32| {
            let extent = minimap_extent(cfg);
            let goal = [c[0] + 180.0, c[1] - 30.0];
            let profile = Profile::preset("walker").unwrap();
            let route = Planner { ground: &g, world: &w, profile: &profile, cell: None }.plan(&End::Out(img_at), &End::Out(goal)).unwrap();
            let ov = Overlay { routes: vec![RouteLine { points: route.waypoints.iter().map(|q| [q.x, q.z]).collect(), color: Some([1.0, 0.82, 0.4]), label: String::new() }], ..Default::default() };
            let blips = [Blip { at: goal, color: 0xff66_d1ff, main: true }, Blip { at: [c[0] - 400.0, c[1] - 200.0], color: 0xffff_c47f, main: false }];
            let (cv, _) = maps::render_area(&g, &w, &AreaSpec { center: img_at, size_m: extent * 2.0, width: cfg.cells, height: cfg.cells, heading: img_heading, labels: false, bare: true, ..Default::default() }, st, &ov);
            let px: Vec<u32> = cv.px.iter().map(|q| pack(*q, 1.0)).collect();
            let view = MiniView { scale: 1.0, blips: &blips, cfg, heading, radius: cfg.radius_m, n: cfg.cells, image_center: img_at, image_heading: img_heading, image_extent: extent, player, yaw_deg: 35.0, style: st, world: Some(&w), npcs: &npcs };
            let mut glyphs = vec![];
            draw_minimap(&view, bw, bh, &mut glyphs);
            let n = glyphs.len();
            (crate::renderer::hud_preview(&bg, &glyphs, Some((cfg.cells, &px)), minimap_image_view(&view)), n)
        };
        for cells in [160, 288, 384] {
            let st = minimap_style(&json!("minimap"));
            let t = std::time::Instant::now();
            for _ in 0..5 {
                maps::render_area(&g, &w, &AreaSpec { center: c, size_m: 625.0, width: cells, height: cells, labels: false, bare: true, ..Default::default() }, &st, &Overlay::default());
            }
            println!("minimap image {cells} x {cells}: {:.0} ms", t.elapsed().as_secs_f64() * 200.0);
        }
        for (name, radius, style, rotate) in [("town", 250.0, "minimap", false), ("zoomed", 110.0, "minimap", false), ("heading_up", 250.0, "minimap", true), ("dark", 250.0, "dark", false)] {
            let cfg = MinimapCfg { radius_m: radius, style: json!(style), rotate, ..Default::default() };
            let st = minimap_style(&cfg.style);
            let heading = if rotate { 35.0 } else { 0.0 };
            let t = std::time::Instant::now();
            let (img, quads) = frame(&cfg, &st, heading, [player[0], player[2]], heading);
            let ms = t.elapsed().as_millis();
            img.save(format!("{dir}/minimap_hud_{name}.png")).unwrap();
            // and a close crop of the corner
            let size = (bh as f32 * cfg.size) as u32 + 120;
            let crop = image::imageops::crop_imm(&img, bw - size, bh - size - 60, size, size + 60).to_image();
            crop.save(format!("{dir}/minimap_crop_{name}.png")).unwrap();
            // moving fast: an image drawn 40 m back (and 10 degrees ago) must look the same as a fresh one
            let (stale, _) = frame(&cfg, &st, heading, [player[0] - 32.0, player[2] + 24.0], heading - if rotate { 10.0 } else { 0.0 });
            let (mut diff, mut cnt) = (0.0f64, 0u32);
            let (cx, cy, r) = (bw as f32 - 24.0 * bh as f32 / 1440.0 - bh as f32 * cfg.size * 0.5, bh as f32 - (24.0 + 44.0) * bh as f32 / 1440.0 - bh as f32 * cfg.size * 0.5, bh as f32 * cfg.size * 0.5 - 8.0);
            for y in (cy - r) as u32..(cy + r) as u32 {
                for x in (cx - r) as u32..(cx + r) as u32 {
                    if ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() < r {
                        let (p0, p1) = (img.get_pixel(x, y), stale.get_pixel(x, y));
                        diff += (0..3).map(|k| (p0[k] as f64 - p1[k] as f64).abs()).sum::<f64>() / 3.0;
                        cnt += 1;
                    }
                }
            }
            let mean = diff / cnt as f64;
            image::imageops::crop_imm(&stale, bw - size, bh - size - 60, size, size + 60).to_image().save(format!("{dir}/minimap_crop_{name}_moving.png")).unwrap();
            println!("minimap {name}: {ms} ms, {quads} quads, moving vs fresh mean difference {mean:.2}/255");
            assert!(mean < 6.0, "{name}: the sliding image does not line up ({mean:.2})");
        }
    }
}
