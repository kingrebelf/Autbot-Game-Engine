//! Tool handlers: the architect rules as engine tools. Plans are generated on
//! the engine's own ground, kept by name so an agent can inspect, validate,
//! rebuild or clear them, and drawn into the world as simple primitives.

use super::floorplan::{plan_building as fp_plan, BuildingPlan, Input};
use super::geom::{self, Obb};
use super::grade::Graded;
use super::draw::{airfield_edits, draw_approach, draw_building, draw_settlement, draw_storeys, pad_edits, road_edits, Canvas};
use super::roads::{CostField, Router};
use super::settlement::{generate, name_sites, Options, SettlementPlan};
use super::terrain::Ground;
use super::{epoch, names, profile_from, validate, Library};
use crate::engine::Engine;
use crate::scene::Entity;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

/// Most entities a build may bring the world to: the world's own limit (a memory one; the renderer draws what is
/// big enough on screen within `entity_budget`, so a big town no longer loses its far half).
pub(super) const ENTITY_LIMIT: usize = crate::script::MAX_SCRIPT_ENTITIES;

pub(super) struct EngineGround<'a>(pub(super) &'a Engine);

impl Ground for EngineGround<'_> {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.0.ground(x, z)
    }
    fn water_level(&self) -> f32 {
        self.0.water_level()
    }
    fn water_at(&self, x: f32, z: f32) -> f32 {
        self.0.water_level_at(x, z).max(self.0.water_level())
    }
    fn height_water(&self, x: f32, z: f32) -> (f32, f32) {
        let e = self.0;
        let b = e.frame_body;
        let d = &e.cosmos.bodies[b].data;
        let dir = e.sites[b].dir(x as f64, z as f64);
        if !d.has_water {
            return (e.ground(x, z), e.water_level());
        }
        let (h, wl) = d.height_water_dir(dir, &e.body_stamps[b]);
        (h, wl.max(e.water_level()))
    }
    /// The same values as `height_water` at every grid point, on all cores (the terrain is plain data).
    fn fill_grid(&self, origin: Vec2, cell: f32, n: usize, h: &mut [f32], w: &mut [f32]) {
        use rayon::prelude::*;
        let e = self.0;
        let b = e.frame_body;
        let d = &e.cosmos.bodies[b].data;
        let (site, stamps, sea) = (&e.sites[b], &e.body_stamps[b], e.water_level());
        h.par_chunks_mut(n).zip(w.par_chunks_mut(n)).enumerate().for_each(|(j, (hr, wr))| {
            for i in 0..n {
                let dir = site.dir((origin.x + i as f32 * cell) as f64, (origin.y + j as f32 * cell) as f64);
                (hr[i], wr[i]) = if d.has_water {
                    let (h, wl) = d.height_water_dir(dir, stamps);
                    (h, wl.max(sea))
                } else {
                    (d.height_dir(dir, stamps), sea)
                };
            }
        });
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    plan: SettlementPlan,
    params: Value,
    entities: Vec<u32>,
    /// terrain edits (road beds and vegetation clearings) made when it was built
    stamps: Vec<crate::engine::StampDef>,
    /// trees removed along roads and on outlying sites
    trees: Vec<crate::destruction::ChangeKey>,
    /// what its shops and other places are called (`signs`)
    names: BTreeMap<usize, names::Name>,
    /// the roads, when this is a highway network
    network: Option<Arc<super::highways::plan::Network>>,
}

static PLANS: Mutex<BTreeMap<String, Arc<Stored>>> = Mutex::new(BTreeMap::new());
/// Bumped whenever a plan is stored or removed (the distance tiers re-index on change).
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Cities: name -> the plan names of its districts (and arterials) and its summary.
static CITIES: Mutex<BTreeMap<String, Arc<CityRecord>>> = Mutex::new(BTreeMap::new());

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct CityRecord {
    plans: Vec<String>,
    summary: Value,
}

// ------------------------------------------------------------------ saved scenes

/// Every plan and city, for a scene: with them a loaded town keeps its interiors, its signs and its residents' homes,
/// and can still be cleared or built on.
pub fn save(_e: &Engine) -> Value {
    let mut plans = serde_json::Map::new();
    for (k, s) in PLANS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        match super::in_full(&**s) {
            Ok(v) => drop(plans.insert(k.clone(), v)),
            Err(x) => log::error!("save: plan '{k}' cannot be written: {x}"),
        }
    }
    let cities: serde_json::Map<String, Value> = CITIES.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(k, c)| (k.clone(), json!({"plans": c.plans, "summary": c.summary}))).collect();
    if plans.is_empty() && cities.is_empty() {
        return Value::Null;
    }
    json!({"plans": plans, "cities": cities})
}

/// The plans of a scene that replaces the entities (Null: it has none). Those of the world before are forgotten: what
/// they built went with it, and the ids they hold are other things now.
pub fn load(_e: &mut Engine, v: &Value) -> Result<(), String> {
    let mut bad = vec![];
    let list = |k: &str| v.get(k).and_then(|m| m.as_object()).into_iter().flatten();
    let mut plans: BTreeMap<String, Arc<Stored>> = BTreeMap::new();
    for (k, s) in list("plans") {
        match Stored::deserialize(s) {
            Ok(s) => drop(plans.insert(k.clone(), Arc::new(s))),
            Err(x) => bad.push(format!("plan '{k}': {x}")),
        }
    }
    let mut cities: BTreeMap<String, Arc<CityRecord>> = BTreeMap::new();
    for (k, c) in list("cities") {
        match CityRecord::deserialize(c) {
            Ok(c) => drop(cities.insert(k.clone(), Arc::new(c))),
            Err(x) => bad.push(format!("city '{k}': {x}")),
        }
    }
    *PLANS.lock().unwrap_or_else(|e| e.into_inner()) = plans;
    *CITIES.lock().unwrap_or_else(|e| e.into_inner()) = cities;
    bump();
    if bad.is_empty() { Ok(()) } else { Err(bad.join("; ")) }
}

// ------------------------------------------------------------------ undo

/// A plan or city as it stood at some step of the change journal, with the trees that were taken out for it.
#[derive(Clone)]
enum Kept {
    Plan(Arc<Stored>, Arc<Vec<(crate::destruction::ChangeKey, crate::destruction::Change)>>),
    City(Arc<CityRecord>),
}

/// What the journal's plan keys stand for. The journal keeps a number for each plan, this keeps the plan (they are
/// not JSON, and a city's are large). The oldest go first; an undo that far back leaves the plan list as it is.
static KEPT: Mutex<BTreeMap<u64, Kept>> = Mutex::new(BTreeMap::new());
const MAX_KEPT: usize = 256;

/// Every plan and city by journal key (`plan:<name>`, `city:<name>`), each with a number that changes when it is
/// planned again.
pub fn journal_plans(e: &Engine) -> Value {
    let mut out = serde_json::Map::new();
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    // (a kept plan stays allocated, so its address is not used again while the number is known)
    let mut keep = |key: String, at: usize, make: &dyn Fn() -> Kept| {
        let known = kept.iter().find(|(_, k)| match k { Kept::Plan(p, _) => Arc::as_ptr(p) as usize == at, Kept::City(c) => Arc::as_ptr(c) as usize == at }).map(|(n, _)| *n);
        let n = known.unwrap_or_else(|| {
            let n = kept.last_key_value().map(|(n, _)| n + 1).unwrap_or(1);
            kept.insert(n, make());
            n
        });
        out.insert(key, json!(n));
    };
    for (name, p) in PLANS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        keep(format!("plan:{name}"), Arc::as_ptr(p) as usize, &|| Kept::Plan(p.clone(), Arc::new(crate::destruction::changes_of(e, &p.trees))));
    }
    for (name, c) in CITIES.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        keep(format!("city:{name}"), Arc::as_ptr(c) as usize, &|| Kept::City(c.clone()));
    }
    while kept.len() > MAX_KEPT {
        kept.pop_first();
    }
    Value::Object(out)
}

/// Undo and redo: make the plan behind a journal key what it was (`null` = there was none), and take out or put
/// back its trees. The entities and terrain edits are the journal's own.
pub fn restore_plan(e: &mut Engine, key: &str, v: &Value) {
    let kept = match v.as_u64() {
        None => None,
        Some(n) => match KEPT.lock().unwrap_or_else(|e| e.into_inner()).get(&n).cloned() {
            Some(k) => Some(k),
            None => return,
        },
    };
    if let Some(name) = key.strip_prefix("plan:") {
        let old = PLANS.lock().unwrap_or_else(|e| e.into_inner()).remove(name);
        if let Some(o) = old {
            crate::destruction::forget_changes(e, &o.trees);
        }
        if let Some(Kept::Plan(p, trees)) = kept {
            crate::destruction::put_changes(e, &trees);
            PLANS.lock().unwrap_or_else(|e| e.into_inner()).insert(name.to_string(), p);
        }
    } else if let Some(name) = key.strip_prefix("city:") {
        let mut cities = CITIES.lock().unwrap_or_else(|e| e.into_inner());
        cities.remove(name);
        if let Some(Kept::City(c)) = kept {
            cities.insert(name.to_string(), c);
        }
    }
    bump();
}

fn bump() {
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub(super) fn plans_generation() -> u64 {
    GENERATION.load(std::sync::atomic::Ordering::Relaxed)
}

/// Every stored plan's building sites (clones), for other modules (the population system reads homes, jobs and
/// districts here). `name`: one plan, or a city (all its districts); None: every plan.
pub fn stored_buildings(name: Option<&str>) -> Vec<(String, super::settlement::Site)> {
    let city: Option<Vec<String>> = name.and_then(|n| CITIES.lock().unwrap_or_else(|e| e.into_inner()).get(n).map(|c| c.plans.clone()));
    let plans = PLANS.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = vec![];
    for (k, st) in plans.iter() {
        let take = match (name, &city) {
            (None, _) => true,
            (Some(_), Some(list)) => list.contains(k),
            (Some(n), None) => k == n,
        };
        if take {
            out.extend(st.plan.buildings.iter().map(|b| (k.clone(), b.clone())));
        }
    }
    out
}

/// Building sites whose front door lies within `r` of `p` (clones of only those), for the distance tiers.
pub(super) fn sites_near(p: Vec2, r: f32) -> Vec<(String, super::settlement::Site)> {
    let plans = PLANS.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = vec![];
    for (k, st) in plans.iter() {
        if st.entities.is_empty() || Vec2::from(st.plan.centre).distance(p) > st.plan.radius_m * 2.5 + r + 500.0 {
            continue;
        }
        out.extend(st.plan.buildings.iter().filter(|b| super::lod::reach(b, p) <= r).map(|b| (k.clone(), b.clone())));
    }
    out
}

/// The entities each stored plan spawned.
pub(super) fn plan_entities() -> Vec<(String, Vec<u32>)> {
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(_, s)| !s.entities.is_empty()).map(|(k, s)| (k.clone(), s.entities.clone())).collect()
}

/// What the airport a terminal belongs to says about it.
fn terminal_info(plan: &str, b: &super::settlement::Site) -> super::terminal::Info {
    let mut out = super::terminal::Info { site: plan.to_string(), ..Default::default() };
    let known = PLANS.lock().unwrap_or_else(|e| e.into_inner()).get(plan).cloned();
    let Some(st) = known else { return out };
    let Some(f) = &st.plan.facility else { return out };
    let at = |p: Vec2| b.obb.to_local(p) + b.obb.half;
    out.airport = f.name.name.clone();
    out.town = st.params["town_name"].as_str().unwrap_or("").to_string();
    out.airlines = f.operators.iter().filter(|o| !o.trade.to_lowercase().contains("cargo")).cloned().collect();
    out.piers = st.plan.buildings.iter().filter(|q| q.building == "airport_pier").map(|q| at(Vec2::from(q.centre)).x).collect();
    let pier = b.building == "airport_pier";
    let half = b.obb.half;
    out.gates = f.stands.iter().filter(|s| !s.gate.is_empty()).filter_map(|s| {
        let p = at(Vec2::new(s.pos[0], s.pos[2]));
        // a pier has the stands along its sides; a terminal without piers those before its back wall
        let ours = if pier { (p.x - half.x).abs() < half.x + 75.0 && p.y > -30.0 && p.y < half.y * 2.0 } else { p.x > 0.0 && p.x < half.x * 2.0 && p.y > half.y * 2.0 };
        ours.then(|| (s.gate.clone(), p))
    }).collect();
    out
}

/// What a plan's entity broke into belongs to the plan too (src/breakables): clearing it takes them away.
pub fn adopt_entities(of: u32, ids: &[u32]) {
    for s in PLANS.lock().unwrap().values_mut() {
        if s.entities.contains(&of) {
            std::sync::Arc::make_mut(s).entities.extend(ids);
        }
    }
}

/// An interior drawn away from the world (another thread does the planning and the modelling), ready to be put into it.
#[derive(Default)]
pub(super) struct Drawn {
    entities: std::collections::VecDeque<Entity>,
    meshes: HashMap<String, crate::treegen::Mesh>,
    /// The ground in front of the door.
    ground: f32,
}

/// Draw a piece of a room, or leave it out: a lamp still shines out of the windows.
pub(super) fn show_room(x: &mut Entity, shown: bool) {
    if x.light.is_some() { x.unseen = !shown } else { x.hidden = !shown }
}

impl Drawn {
    /// Put the next few entities, with the meshes they need, into the world. True when that was the last. `hidden` keeps
    /// them out of sight, all but the light of the lamps.
    pub fn put(&mut self, e: &mut Engine, ids: &mut Vec<u32>, hidden: bool, (entities, meshes): (usize, usize)) -> bool {
        let mut slice = vec![];
        let mut need: Vec<(String, crate::treegen::Mesh)> = vec![];
        while slice.len() < entities && need.len() < meshes {
            let Some(x) = self.entities.pop_front() else { break };
            if let Some(m) = self.meshes.remove(&x.mesh) {
                if !e.has_mesh(&x.mesh) {
                    need.push((x.mesh.clone(), m));
                }
            }
            slice.push(x);
        }
        e.add_town_meshes(&need);
        for mut x in slice {
            if hidden {
                show_room(&mut x, false);
            }
            ids.push(e.spawn_entity(x));
        }
        self.entities.is_empty()
    }
}

impl Canvas for Drawn {
    fn ground(&self, _: f32, _: f32) -> f32 {
        self.ground
    }
    fn ground_fn(&self) -> Box<dyn Fn(f32, f32) -> f32 + Sync + '_> {
        Box::new(|_, _| self.ground)
    }
    fn water_level(&self) -> f32 {
        f32::MIN
    }
    fn spawn(&mut self, e: Entity) -> u32 {
        self.entities.push_back(e);
        self.entities.len() as u32
    }
    fn has_mesh(&self, name: &str) -> bool {
        self.meshes.contains_key(name)
    }
    fn add_meshes(&mut self, meshes: Vec<(String, crate::treegen::Mesh)>) {
        self.meshes.extend(meshes);
    }
    fn local_frame(&self, origin: Vec3) -> Box<dyn Fn(Vec3) -> Vec3 + Send + Sync> {
        Box::new(move |p| p - origin)
    }
}

/// Start drawing a stored building's furnished interior on another thread (the near distance tier). `level`: furnish
/// that storey and the ones above and below it, not all of them. Nothing arrives if its rooms cannot be planned.
pub(super) fn draw_interior(e: &mut Engine, plan: &str, b: &super::settlement::Site, level: Option<u32>) -> Result<std::sync::mpsc::Receiver<Drawn>, String> {
    let info = terminal_info(plan, b);
    let params = PLANS.lock().unwrap_or_else(|e| e.into_inner()).get(plan).map(|s| s.params.clone()).ok_or("no such plan")?;
    let left = budget(e, 9000);
    if left < 50 {
        return Err("entity budget full".into());
    }
    let (body, b) = (body_name(e), b.clone());
    let tags = vec!["architect".into(), "lod_transient".into(), "interior".into(), format!("interior:{plan}:{}", b.id)];
    let out = b.obb.to_world(Vec2::new(0.0, -b.obb.half.y - 1.0));
    let mut drawn = Drawn { ground: Canvas::ground(e, out.x, out.y), ..Default::default() };
    let (tx, rx) = std::sync::mpsc::channel();
    let work = move || -> Result<Drawn, String> {
        let (prof, _) = profile_from(&params);
        let rs = Library::get().resolve(&prof)?;
        // behind the turbine and boiler houses of a power station stand its chimneys and cooling towers
        let deep = if b.form == "power_station" { b.size[1] * 0.5 } else { b.size[1] };
        let inp = Input { building: b.building.clone(), width: Some(b.size[0]), depth: Some(deep), floors: Some(b.floors), tier: b.tier.clone(), seed: b.seed, trade: b.trade.clone() };
        let mut fp = if super::terminal::plans(&b.building) { super::terminal::plan(&rs, &inp, &info)? } else { fp_plan(&rs, &inp)? };
        if !b.name.is_empty() {
            fp.name = b.name.clone();
        }
        // the plan's own footprint, centred on the building's
        let o = Obb { c: b.obb.to_world(Vec2::new(0.0, (deep - b.size[1]) * 0.5)), half: Vec2::new(fp.width * 0.5, fp.depth * 0.5), angle: b.obb.angle };
        let n = draw_approach(&mut drawn, &b, tags.clone(), body.clone(), left).len();
        draw_storeys(&mut drawn, &fp, o, b.floor_y, true, tags, body, left.saturating_sub(n), b.region.clone(), b.era.clone(), String::new(), level.map(|l| (l.saturating_sub(1), l + 1)));
        Ok(drawn)
    };
    std::thread::Builder::new()
        .name("interior".into())
        .spawn(move || match { crate::robust::step_back(); work() } {
            Ok(d) => {
                let _ = tx.send(d);
            }
            Err(m) => log::debug!("interior: {m}"),
        })
        .map_err(|e| e.to_string())?;
    Ok(rx)
}

/// Every stored plan by name: (name, plan). Cheap: the plans are shared.
pub(super) fn plans_where<R>(f: impl Fn(&str, &SettlementPlan) -> Option<R>) -> Vec<R> {
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(|(n, s)| f(n, &s.plan)).collect()
}

/// Keep a plan under a name in place of an earlier one, and build it if asked. What was built, or null.
pub(super) fn keep_plan(e: &mut Engine, name: &str, plan: SettlementPlan, params: Value, build: bool, clear: bool, max: usize) -> Result<Value, String> {
    forget_plan(e, name);
    let (mut ids, mut stamps, mut trees, mut out) = (vec![], vec![], vec![], Value::Null);
    if build {
        (stamps, trees) = prepare_ground(e, &plan, clear, 0)?;
        let (built, skipped) = build_settlement(e, &plan, name, max, false);
        ids = built;
        out = json!({"entities": ids.len(), "skipped": skipped, "tag": format!("settlement:{name}"), "terrain_edits": stamps.len(), "trees_removed": trees.len()});
    }
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).insert(name.to_string(), Arc::new(Stored { plan, params, entities: ids, stamps, trees, network: None, names: BTreeMap::new() }));
    bump();
    Ok(out)
}

/// The sites that stand in the world: name, facility and terrain edits.
pub(super) fn built_sites() -> Vec<(String, super::sites::Facility, Vec<crate::engine::StampDef>)> {
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(_, s)| !s.entities.is_empty()).filter_map(|(n, s)| Some((n.clone(), s.plan.facility.clone()?, s.stamps.clone()))).collect()
}

/// Remove terrain edits that belong to no stored plan.
pub(super) fn remove_built(e: &mut Engine, stamps: Vec<crate::engine::StampDef>) {
    unbuild(e, &Stored { plan: SettlementPlan::empty(), params: Value::Null, entities: vec![], stamps, trees: vec![], network: None, names: BTreeMap::new() });
}

/// Take a stored plan out of the world. False if there is none of that name.
pub(super) fn forget_plan(e: &mut Engine, name: &str) -> bool {
    let old = PLANS.lock().unwrap_or_else(|e| e.into_inner()).remove(name);
    if let Some(o) = &old {
        bump();
        unbuild(e, o);
    }
    old.is_some()
}

pub(super) fn body_name(e: &Engine) -> String {
    if e.frame_body == e.cosmos.home { String::new() } else { e.cosmos.bodies[e.frame_body].def.name.clone() }
}

fn text<'a>(p: &'a Value, k: &str) -> &'a str {
    p.get(k).and_then(|v| v.as_str()).map_or("", str::trim)
}

pub(super) fn fnum(p: &Value, k: &str) -> Option<f32> {
    p.get(k).and_then(|v| v.as_f64()).map(|v| v as f32)
}

pub(super) fn player_xz(e: &Engine) -> Vec2 {
    let p = e.player_local();
    Vec2::new(p.x as f32, p.z as f32)
}

/// Tool parameters with the world's year and technology filled in where the call leaves them open.
pub(crate) fn in_world(e: &Engine, p: &Value) -> Value {
    epoch::with_world(e.settings.world_year, e.settings.technology, p)
}

/// What the time period and technology allow (`technology` tool). With `set: true` it moves the world's sliders.
pub fn technology(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (prof, _) = profile_from(&in_world(e, p));
    let mut out = epoch::describe(prof.year, &prof.era, prof.technology);
    if p.get("set").and_then(|v| v.as_bool()).unwrap_or(false) {
        // (technology keeps following the year unless this call gave it one of its own)
        let own = p.get("technology").and_then(|v| v.as_f64()).unwrap_or(-1.0);
        crate::tools::call(e, "set_settings", &json!({"world_year": prof.year, "technology": own})).map_err(|x| x.message)?;
    }
    out["world"] = json!({"world_year": e.settings.world_year, "technology": e.settings.technology});
    Ok(out)
}

/// `make_names`: names for a kind of company, shop, ship or town.
pub fn make_names(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (prof, _) = profile_from(&in_world(e, p));
    names::make_names(prof.year, &prof.region, p)
}

/// `lore`: the names an agent has chosen.
pub fn lore(e: &mut Engine, p: &Value) -> Result<Value, String> {
    if p.get("clear").and_then(|v| v.as_bool()).unwrap_or(false) {
        names::set_lore(&Value::Null);
    }
    let part: serde_json::Map<String, Value> = ["kinds", "sites", "words"].iter().filter_map(|k| Some((k.to_string(), p.get(*k).filter(|v| !v.is_null())?.clone()))).collect();
    let changed = p.get("clear").and_then(|v| v.as_bool()).unwrap_or(false) || !part.is_empty();
    if !part.is_empty() {
        names::add_lore(&Value::Object(part))?;
    }
    let signs = if changed { rehang(e) } else { 0 };
    Ok(json!({"lore": names::lore(), "signs_changed": signs}))
}

/// Hang the signs of every built town anew where the lore book has changed them. Returns how many towns changed.
fn rehang(e: &mut Engine) -> usize {
    let plans: Vec<(String, Arc<Stored>)> = PLANS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(_, s)| !s.entities.is_empty()).map(|(k, s)| (k.clone(), s.clone())).collect();
    let mut n = 0;
    for (name, st) in plans {
        let new = super::signs::names_of(&st.plan, &name);
        if new == st.names || new.is_empty() {
            continue;
        }
        let set: std::collections::HashSet<u32> = st.entities.iter().copied().collect();
        let sign = |x: &crate::scene::Entity| x.tags.iter().any(|t| t == "architect") && x.data.get("sign").is_some();
        e.scripts.ctx.borrow_mut().entities.retain(|x| !set.contains(&x.id) || !sign(x));
        crate::world::remove_ids_if(e, &set, sign);
        let body = st.params.get("body").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let ids = super::draw::draw_signs(e, &st.plan, &name, body, ENTITY_LIMIT);
        let entities = st.entities.iter().copied().chain(ids).collect();
        let st = Stored { plan: st.plan.clone(), params: st.params.clone(), entities, stamps: st.stamps.clone(), trees: st.trees.clone(), network: st.network.clone(), names: new };
        PLANS.lock().unwrap_or_else(|e| e.into_inner()).insert(name, Arc::new(st));
        n += 1;
    }
    e.gc_generated_meshes();
    n
}

// ------------------------------------------------------------------ catalogue and rules

pub fn architect_options(_e: &mut Engine, _p: &Value) -> Result<Value, String> {
    let lib = Library::get();
    let mut c = lib.catalogue();
    c["how_to"] = json!([
        "Describe the place in words: plan_settlement {describe: \"a poor riverside fishing village in medieval Japan\", build: true}.",
        "Or set the four knobs: era, region, wealth, settlement (ids below). Knobs you pass win over the description.",
        "Fine-tune any rule with 'rules' (deep-merged over the resolved rule set; see describe_rules for every field), e.g. {rules: {roads: {pattern: \"grid\"}, population: {density_per_ha: 60}}}.",
        "Same seed + same knobs = the same place. Change seed for another take.",
        "plan_building plans one building's interior to code; plan_road routes one road over the land; validate_plan re-checks a stored plan; clear_settlement removes one.",
    ]);
    c["knobs"] = json!({
        "describe": "free text; recognises era, region/country, wealth, settlement kind, 'river'/'coast', 'hill', 'walled', 'grid', 'organic', 'linear', 'radial', 'car-free' and a population number",
        "era": "prehistoric .. far_future",
        "year": "calendar year, negative = BCE; picks the era when none is given (default: the setting world_year)",
        "technology": "0 stone age .. 10 spaceflight: what can be built at all; follows the year unless set (see the technology tool)",
        "region": "cultural region (country words map onto these)",
        "wealth": "poor | working | middle | affluent | elite: the overall wealth of the place (its mix of rich and poor households follows)",
        "settlement": "farmstead .. metropolis, suburb, informal_settlement, fortress, monastic",
        "population": "people; sets size, services and which civic buildings and landmarks appear",
        "seed": "variation",
        "rules": "overrides of any rule field",
    });
    c["props"] = super::props::list();
    Ok(c)
}

pub fn describe_rules(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let p = &in_world(e, p);
    let (prof, info) = profile_from(p);
    let rs = Library::get().resolve(&prof)?;
    let v = serde_json::to_value(&rs).map_err(|e| e.to_string())?;
    let out = match p.get("section").and_then(|s| s.as_str()) {
        Some(s) => v.get(s).cloned().ok_or_else(|| {
            let keys: Vec<&str> = v.as_object().map(|m| m.keys().map(|k| k.as_str()).collect()).unwrap_or_default();
            format!("no section '{s}'{}; sections: {}", super::did_you_mean(s, keys.iter().copied()), keys.join(", "))
        })?,
        None => {
            // without a section: everything except the large libraries, which are listed by key
            let mut m = v.as_object().cloned().unwrap_or_default();
            for k in ["buildings", "rooms", "furniture"] {
                if let Some(Value::Object(x)) = m.get(k) {
                    let keys: Vec<String> = x.keys().cloned().collect();
                    m.insert(k.into(), json!({"_ask_with_section": k, "keys": keys}));
                }
            }
            Value::Object(m)
        }
    };
    Ok(json!({"interpreted": info, "rules": out}))
}

// ------------------------------------------------------------------ settlements

pub fn plan_settlement(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let p = &in_world(e, p);
    let (prof, info) = profile_from(p);
    let rs = Library::get().resolve(&prof)?;
    let centre = match (fnum(p, "x"), fnum(p, "z")) {
        (Some(x), Some(z)) => Vec2::new(x, z),
        _ => player_xz(e),
    };
    let population = p.get("population").and_then(|v| v.as_u64()).map(|v| v as u32).or_else(|| info["population"].as_u64().map(|v| v as u32));
    let opt = Options {
        centre,
        population,
        seed: p.get("seed").and_then(|v| v.as_u64()).unwrap_or(1),
        find_site: p.get("find_site").and_then(|v| v.as_bool()).unwrap_or(true),
        max_buildings: p.get("max_buildings").and_then(|v| v.as_u64()).unwrap_or(1200) as usize,
        essentials_only: p.get("essentials_only").and_then(|v| v.as_bool()).unwrap_or(false),
        graded: false,
        district: String::new(),
        taken: vec![],
    };
    let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("settlement").to_string();
    // it keeps off the built places round it, and a highway through its ground goes round it from now on
    let (towns, fixed) = built_places();
    let taken = fixed.into_iter().chain(towns.iter().filter(|t| t.name != name).map(|t| (t.centre, t.radius))).filter(|(c, r)| c.distance(centre) > *r).collect();
    let opt = Options { taken, ..opt };
    let build = p.get("build").and_then(|v| v.as_bool()).unwrap_or(false);
    let highways = if build { take_up_highways(e, centre, super::settlement::core_radius(&rs, population.unwrap_or(rs.population.default), opt.max_buildings) * 1.3) } else { vec![] };
    let mut plan = {
        let g = EngineGround(e);
        generate(&g, &rs, &opt)
    };
    name_sites(&mut plan, &rs.region, rs.year, text(p, "town"), opt.seed, &name);
    // a town big enough for an airport gets a whole one, planned as a site of its own
    let flies = |b: &super::settlement::Site| rs.buildings.get(&b.building).is_some_and(|t| t.form_params.contains_key("runway_m"));
    let airport = p.get("sites").and_then(|v| v.as_bool()).unwrap_or(true) && plan.buildings.iter().any(flies);
    if airport {
        plan.buildings.retain(|b| !flies(b));
    }
    let report = {
        let land = EngineGround(e);
        validate::settlement(&plan, &rs, &Graded::new(&land, &plan.discs))
    };
    let mut out = summary(&plan);
    out["name"] = json!(name);
    out["interpreted"] = info;
    out["validation"] = report_json(&report);
    if p.get("detail").and_then(|v| v.as_str()) == Some("full") {
        out["plan"] = serde_json::to_value(&plan).map_err(|e| e.to_string())?;
    }
    // replace any earlier plan with this name
    let old = PLANS.lock().unwrap_or_else(|e| e.into_inner()).remove(&name);
    if let Some(o) = old {
        bump();
        unbuild(e, &o);
    }
    let mut ids = vec![];
    let (mut stamps, mut trees) = (vec![], vec![]);
    if p.get("build").and_then(|v| v.as_bool()).unwrap_or(false) {
        let budget = p.get("max_entities").and_then(|v| v.as_u64()).map(|v| v as usize).unwrap_or(ENTITY_LIMIT);
        (stamps, trees) = prepare_ground(e, &plan, p.get("clear_vegetation").and_then(|v| v.as_bool()).unwrap_or(true), 0)?;
        let planes = p.get("field_planes").and_then(|v| v.as_bool()).unwrap_or(false);
        let (built, skipped) = build_settlement(e, &plan, &name, budget, planes);
        ids = built;
        out["built"] = json!({"entities": ids.len(), "skipped": skipped, "tag": format!("settlement:{name}"), "clearings": stamps.len(), "trees_removed": trees.len(), "note": "Entities are ordinary entities tagged 'architect' and 'settlement:<name>'; edit them like any other, or clear_settlement to remove them (and put the forest back)."});
    }
    if p.get("nav").and_then(|v| v.as_bool()).unwrap_or(false) {
        let nav = nav_settlement(&plan);
        out["nav_sent"] = send_nav(e, &nav);
        out["nav"] = nav;
    }
    let people = plan.population;
    let names = super::signs::names_of(&plan, &name);
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).insert(name.clone(), Arc::new(Stored { plan, params: p.clone(), entities: ids, stamps, trees, network: None, names }));
    bump();
    let own = format!("{name}/airport");
    if super::site_tools::is_site(&own) {
        super::site_tools::clear_site(e, &json!({"site": own}))?;
    }
    if airport {
        let build = p.get("build").and_then(|v| v.as_bool()).unwrap_or(false);
        let q = json!({"kind": "airport", "town": name, "name": own, "year": prof.year, "technology": prof.technology, "region": prof.region, "population": people.max(1), "seed": opt.seed, "build": build});
        match super::site_tools::plan_site(e, &q) {
            Ok(v) => out["airport"] = v,
            Err(x) => out["airport"] = json!({"left_out": x}),
        }
    }
    if !highways.is_empty() {
        out["roads"] = json!(relay_highways(e, &highways, &[], &name));
    } else if p.get("build").and_then(|v| v.as_bool()).unwrap_or(false) {
        join_up(e);
    }
    Ok(out)
}

fn summary(plan: &SettlementPlan) -> Value {
    let mut by_type: BTreeMap<String, u32> = BTreeMap::new();
    for b in &plan.buildings {
        *by_type.entry(b.building.clone()).or_default() += 1;
    }
    let landmarks: Vec<Value> = plan.buildings.iter().filter(|b| b.landmark || b.category != "residential" && b.category != "commercial" && b.category != "agricultural").map(|b| json!({"id": b.id, "building": b.building, "label": b.label, "name": b.name, "centre": b.centre, "size": b.size, "height_m": geom::r2(b.height_m), "landmark": b.landmark})).collect();
    let mut roads: BTreeMap<String, (u32, f32)> = BTreeMap::new();
    for r in &plan.roads {
        let e = roads.entry(r.label.clone()).or_default();
        e.0 += 1;
        e.1 += r.length_m;
    }
    let mut feats: BTreeMap<String, u32> = BTreeMap::new();
    for f in &plan.features {
        *feats.entry(f.kind.clone()).or_default() += 1;
    }
    json!({
        "label": plan.label,
        "town": plan.town,
        "rules": plan.rules,
        "seed": plan.seed,
        "centre": plan.centre,
        "radius_m": plan.radius_m,
        "population": plan.population,
        "households": plan.households,
        "housed_households": plan.housed_households,
        "road_pattern": plan.pattern,
        "buildings": plan.buildings.len(),
        "buildings_by_type": by_type,
        "civic_and_landmarks": landmarks,
        "roads": roads.into_iter().map(|(k, (n, l))| json!({"class": k, "count": n, "length_m": l.round()})).collect::<Vec<_>>(),
        "walls": plan.walls.len(),
        "features": feats,
        "fields": plan.fields.len(),
        "notes": plan.notes,
        "stats": plan.stats,
    })
}

fn report_json(r: &validate::Report) -> Value {
    json!({
        "ok": r.ok,
        "errors": r.errors.iter().take(20).collect::<Vec<_>>(),
        "error_count": r.errors.len(),
        "warnings": r.warnings.iter().take(20).collect::<Vec<_>>(),
        "warning_count": r.warnings.len(),
        "checked": r.checked,
    })
}

pub fn validate_plan(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("settlement");
    let plans = PLANS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = plans.get(name) else {
        let names: Vec<&str> = plans.keys().map(|s| s.as_str()).collect();
        return Err(format!("no plan named '{name}'{}; plans: [{}]", super::did_you_mean(name, names.iter().copied()), names.join(", ")));
    };
    if st.plan.facility.is_some() {
        let issues = {
            let land = EngineGround(e);
            // (once it is built its pads are part of the land)
            super::sites::check(&st.plan, &land)
        };
        return Ok(json!({"ok": issues.is_empty(), "errors": issues, "error_count": issues.len(), "warnings": [], "warning_count": 0}));
    }
    let (prof, _) = profile_from(&st.params);
    let rs = Library::get().resolve(&prof)?;
    // (a plan that is not built yet stands on the land as it will be shaped)
    let land = EngineGround(e);
    let g = Graded::new(&land, if st.stamps.is_empty() { &st.plan.discs } else { &[] });
    let rep = validate::settlement(&st.plan, &rs, &g);
    let mut out = report_json(&rep);
    // optionally check the floor plans of some of its buildings
    if let Some(n) = p.get("interiors").and_then(|v| v.as_u64()) {
        let mut res = vec![];
        for b in st.plan.buildings.iter().take(n as usize) {
            let r = fp_plan(&rs, &Input { building: b.building.clone(), width: Some(b.size[0]), depth: Some(b.size[1]), floors: Some(b.floors), tier: b.tier.clone(), seed: b.seed, trade: b.trade.clone() });
            res.push(json!({"id": b.id, "building": b.building, "ok": r.is_ok(), "error": r.err()}));
        }
        out["interiors"] = json!(res);
    }
    Ok(out)
}

pub fn clear_settlement(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("settlement");
    if CITIES.lock().unwrap_or_else(|e| e.into_inner()).contains_key(name) {
        return clear_city(e, p);
    }
    if super::site_tools::is_site(name) {
        return super::site_tools::clear_site(e, &json!({"site": name}));
    }
    let st = PLANS.lock().unwrap_or_else(|e| e.into_inner()).remove(name).ok_or_else(|| format!("no plan named '{name}'"))?;
    bump();
    let (n, c, t) = unbuild(e, &st);
    if st.network.as_ref().is_some_and(|n| n.rail.is_some()) {
        super::railways::agent::clear_stations(e, name);
    }
    let own = format!("{name}/airport");
    if super::site_tools::is_site(&own) {
        super::site_tools::clear_site(e, &json!({"site": own}))?;
    }
    Ok(json!({"name": name, "removed_entities": n, "removed_clearings": c, "restored_trees": t}))
}

/// What a plan told navigation (and with it the minimap) goes with it: its streets, houses and places.
fn forget_nav(e: &mut Engine, st: &Stored) {
    let body = body_name(e);
    let Some(w) = e.nav.worlds.get_mut(&body).filter(|w| !w.roads.edges.is_empty() || !w.buildings.is_empty()) else { return };
    let cell = |x: f32, z: f32| ((x / 4.0).floor() as i32, (z / 4.0).floor() as i32);
    let mut on = std::collections::HashSet::new();
    let ways = st.network.iter().flat_map(|n| n.ways.iter().map(|w| w.xz()));
    for line in st.plan.roads.iter().map(|r| r.xz()).chain(ways) {
        for p in geom::resample(&line, 2.0) {
            let (x, z) = cell(p.x, p.y);
            on.extend((-1..=1).flat_map(|i| (-1..=1).map(move |j| (x + i, z + j))));
        }
    }
    let mut houses: std::collections::HashMap<(i32, i32), Vec<&Obb>> = Default::default();
    for b in &st.plan.buildings {
        houses.entry(((b.obb.c.x / 64.0).floor() as i32, (b.obb.c.y / 64.0).floor() as i32)).or_default().push(&b.obb);
    }
    let gone = |p: Vec2, grow: f32| {
        let (x, z) = ((p.x / 64.0).floor() as i32, (p.y / 64.0).floor() as i32);
        (-1..=1).any(|i| (-1..=1).any(|j| houses.get(&(x + i, z + j)).is_some_and(|v| v.iter().any(|o| o.grow(grow).contains(p)))))
    };
    let w = Arc::make_mut(w);
    let nodes = &w.roads.nodes;
    // (the lane network's own streets, `rn:`, are its business: it is built again)
    w.roads.edges.retain(|ed| {
        let (a, b) = (nodes[ed.a], nodes[ed.b]);
        ed.name.starts_with("rn:") || ![a, b, [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]].iter().all(|p| on.contains(&cell(p[0], p[1])))
    });
    w.buildings.retain(|b| {
        let r = b.bounds();
        !gone(Vec2::new(r[0] + r[2], r[1] + r[3]) * 0.5, 0.0)
    });
    w.places.retain(|q| !gone(Vec2::new(q.pos[0], q.pos[1]), 3.0));
    w.reindex();
}

/// Take a built plan out of the world: its entities, clearings and felled trees.
fn unbuild(e: &mut Engine, st: &Stored) -> (usize, usize, usize) {
    forget_nav(e, st);
    let n = remove_ids(e, &st.entities);
    crate::breakables::forget(e, &st.entities);
    e.gc_generated_meshes();
    let before = e.stamps.len();
    // Identical edits can belong to separate plans. Remove only this
    // plan's multiplicity and avoid scanning all edits once per segment.
    let key = |s: &crate::engine::StampDef| (s.body.clone(), [s.x, s.z, s.radius, s.height, s.kind, s.falloff].map(f32::to_bits), s.road_end.map(|p| p.map(f32::to_bits)));
    let mut remove = std::collections::HashMap::new();
    for s in &st.stamps { *remove.entry(key(s)).or_insert(0usize) += 1; }
    e.stamps.retain(|s| {
        if let Some(n) = remove.get_mut(&key(s)) && *n > 0 {
            *n -= 1;
            return false;
        }
        true
    });
    let c = before - e.stamps.len();
    if c > 0 {
        e.compile_stamps();
    }
    let t = crate::destruction::forget_changes(e, &st.trees);
    (n, c, t)
}

/// Terrain edits kept free for the player and other tools. (Since the spatial edit grid the cap no longer rations
/// towns; this only matters for a world filled near that cap.)
const STAMP_RESERVE: usize = 32;
/// Terrain edits a city's districts leave for each of its sites (port, airport, industry and the roads to them),
/// which are built last.
const SITE_STAMPS: usize = 4000;
/// Most terrain edits one settlement spends on clearing its fields. Not a shortage any more: big field clearings
/// cost every query near them, and fields beyond the biggest ten lose their trees one by one just as well, so
/// towns are built as they always were.
const FIELD_STAMPS: usize = 10;
/// Most fields of one settlement whose crops stand; they do not overlap, so a place in one reads one edit more.
const CROP_STAMPS: usize = 400;

/// Make room for a settlement: one vegetation clearing over the built-up area, clearings over
/// groups of fields, and trees taken out along roads and on outlying sites. `keep` terrain edits are left for what
/// comes after. Nothing is changed when there are too few.
fn prepare_ground(e: &mut Engine, plan: &SettlementPlan, clear_veg: bool, keep: usize) -> Result<(Vec<crate::engine::StampDef>, Vec<crate::destruction::ChangeKey>), String> {
    let body = body_name(e);
    let mut edits = road_edits(&plan.roads, &body, &plan.ground(&EngineGround(e)));
    // the land is shaped under everything already built, but over what a person raised or lowered there by hand
    // (a site's level pads lie on the graded land in the order they were planned)
    let discs: Vec<_> = plan.discs.iter().map(|d| d.stamp(&body)).chain(plan.pads.iter().map(|p| p.stamp(&body))).collect();
    let mut pads = airfield_edits(plan, &body, &Graded::new(&EngineGround(e), &plan.discs));
    pads.extend(pad_edits(plan, &body));
    let left = Engine::MAX_TERRAIN_EDITS.saturating_sub(e.stamps.len() + STAMP_RESERVE + keep);
    let need = edits.len() + discs.len() + pads.len();
    if need > left {
        return Err(format!("the ground needs {need} terrain edits (roads {}, land {}, plots {}), only {left} of {} are left", edits.len(), discs.len(), pads.len(), Engine::MAX_TERRAIN_EDITS));
    }
    let circles = if clear_veg { clearings(e, plan, &mut edits, left - need) } else { vec![] };
    if !discs.is_empty() {
        let at = e.stamps.iter().position(|s| s.road_end.is_some() || s.kind < 0.5).unwrap_or(e.stamps.len());
        e.stamps.splice(at..at, discs.iter().cloned());
    }
    // building pads go in under every road, those of a city's other districts too
    if !edits.is_empty() || !pads.is_empty() || !discs.is_empty() {
        let at = e.stamps.iter().position(|s| s.road_end.is_some() && s.kind < 3.5).unwrap_or(e.stamps.len());
        e.stamps.splice(at..at, pads.iter().cloned());
        e.stamps.extend(edits.iter().cloned());
        e.compile_stamps();
    }
    edits.extend(pads);
    edits.extend(discs);
    let trees = if circles.is_empty() { vec![] } else { crate::destruction::remove_trees_near(e, &circles, "construction") };
    Ok((edits, trees))
}

fn clearings(e: &Engine, plan: &SettlementPlan, stamps: &mut Vec<crate::engine::StampDef>, mut room: usize) -> Vec<(f32,f32,f32)> {
    use crate::engine::StampDef;
    let body = body_name(e);
    let mut circles: Vec<(f32, f32, f32)> = vec![];
    if plan.facility.is_some() {
        // a site's pads are bare already; only its roads beyond them run through trees
        for road in &plan.roads {
            let r = road.width_m * 0.5 + 3.0;
            circles.extend(geom::resample(&road.xz(), r).into_iter().filter(|p| plan.pads.iter().all(|q| q.at(*p).0 > 0.0)).map(|p| (p.x, p.y, r)));
        }
        return circles;
    }
    let centre = Vec2::from(plan.centre);
    let half_diag = |s: [f32; 2]| 0.5 * (s[0] * s[0] + s[1] * s[1]).sqrt();
    // the built-up area: everything within the town radius, plus the buildings just outside it
    let mut town_r = 0.0f32;
    for b in &plan.buildings {
        let d = Vec2::from(b.centre).distance(centre) + half_diag(b.size);
        if d <= plan.radius_m * 1.25 {
            town_r = town_r.max(d);
        }
    }
    for q in &plan.squares {
        town_r = town_r.max(Vec2::from(q.centre).distance(centre) + half_diag(q.size));
    }
    for w in &plan.walls {
        for q in &w.points {
            town_r = town_r.max(Vec2::from(*q).distance(centre) + w.thickness_m);
        }
    }
    let mut clear: Vec<(Vec2, f32)> = vec![];
    if town_r > 0.0 && room > 0 {
        let r = town_r + 8.0;
        stamps.push(StampDef { road_end: None, x: centre.x, z: centre.y, radius: r, height: 0.0, kind: 2.0, falloff: 12.0, body: body.clone() });
        clear.push((centre, r));
        room -= 1;
    }
    let inside = |clear: &[(Vec2, f32)], p: Vec2, r: f32| clear.iter().any(|(c, cr)| c.distance(p) + r <= *cr);
    // fields, gathered into groups no wider than 260 m
    let mut groups: Vec<(Vec2, f32)> = vec![];
    for f in &plan.fields {
        let (c, r) = (Vec2::from(f.centre), half_diag(f.size));
        if inside(&clear, c, r) {
            continue;
        }
        if let Some(g) = groups.iter_mut().find(|(gc, gr)| {
            let d = gc.distance(c);
            (d + r).max(*gr) <= 130.0 || d + r <= *gr
        }) {
            // smallest circle holding both
            let d = g.0.distance(c);
            if d + r > g.1 {
                let nr = (g.1 + d + r) * 0.5;
                let dir = if d > 1e-3 { (c - g.0) / d } else { Vec2::X };
                g.0 += dir * (nr - g.1);
                g.1 = nr;
            }
        } else {
            groups.push((c, r));
        }
    }
    groups.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    // the biggest field groups get glades, but no more than FIELD_STAMPS, so the next town still has
    // edits for its own built-up area; the rest lose their trees one by one
    let mut field_room = room.min(FIELD_STAMPS);
    for (c, r) in groups {
        if field_room > 0 {
            field_room -= 1;
            // (a glade: the woods are felled, and between the fields and round them the land's own rough grass, herbs and
            // bushes stay. Roads and buildings out there lose the trees in their way one by one, as anywhere else)
            stamps.push(StampDef { road_end: None, x: c.x, z: c.y, radius: r + 6.0, height: 0.0, kind: crate::procgen::GLADE, falloff: (r + 6.0) * 0.65, body: body.clone() });
        } else {
            circles.push((c.x, c.y, r + 2.0));
        }
    }
    // what each field bears: its plants grow out of the ground (grass.wgsl)
    let (region, era) = super::draw::place_of(plan);
    for (i, f) in plan.fields.iter().enumerate().filter(|(_, f)| f.kind != "cemetery").take(room.min(CROP_STAMPS)) {
        let (crop, _) = super::draw::field_crop(f, i, &region, &era);
        // (bare furrows, 3, and vines, 6, are laid out too: nothing grows from those edits, but nothing wild does either)
        let (c, a) = (Vec2::from(f.centre), f.angle_deg.to_radians());
        let half = Vec2::new(a.sin(), a.cos()) * f.size[1] * 0.5;
        let (p, q) = (c - half, c + half);
        stamps.push(StampDef { road_end: Some([q.x, 0.0, q.y]), x: p.x, z: p.y, radius: f.size[0] * 0.5, height: 0.0, kind: crate::procgen::CROP + crop as f32, falloff: 1.0, body: body.clone() });
    }
    // outlying buildings and features
    for b in &plan.buildings {
        let (c, r) = (Vec2::from(b.centre), half_diag(b.size) + 4.0);
        if !inside(&clear, c, r) {
            circles.push((c.x, c.y, r));
        }
    }
    // roads: a corridor a few metres wider than the carriageway
    for road in &plan.roads {
        let r = road.width_m * 0.5 + 3.0;
        let step = (r * 0.8).max(2.0);
        let xz = road.xz();
        let (mut next, mut acc) = (0.0f32, 0.0f32);
        for w in xz.windows(2) {
            let len = w[0].distance(w[1]);
            while next <= acc + len {
                let p = w[0].lerp(w[1], ((next - acc) / len.max(1e-4)).clamp(0.0, 1.0));
                if !inside(&clear, p, r) {
                    circles.push((p.x, p.y, r));
                }
                next += step;
            }
            acc += len;
        }
    }
    circles
}

/// The plans a name stands for: the plan itself, or every plan of the city of that name.
pub fn plans_of(name: &str) -> Vec<String> {
    match CITIES.lock().unwrap_or_else(|e| e.into_inner()).get(name) {
        Some(c) => c.plans.clone(),
        None => vec![name.to_string()],
    }
}

/// Read a stored settlement plan (the road network builds from its roads and car parks).
pub fn with_plan<R>(name: &str, f: impl FnOnce(&SettlementPlan) -> R) -> Option<R> {
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).get(name).map(|st| f(&st.plan))
}

/// Where the features of a kind stand (`bus_stop`...), in every plan.
pub fn features_of(kind: &str) -> Vec<[f32; 2]> {
    let plans = PLANS.lock().unwrap_or_else(|e| e.into_inner());
    plans.values().flat_map(|s| s.plan.features.iter().filter(|f| f.kind == kind).map(|f| [f.pos[0], f.pos[2]])).collect()
}

/// What building a highway network put in the world.
#[derive(Default)]
pub(super) struct Made {
    pub entities: Vec<u32>,
    pub stamps: Vec<crate::engine::StampDef>,
}

/// Keep a highway network under a name, with the plans.
pub(super) fn keep_network(name: &str, plan: SettlementPlan, params: Value, made: Made, net: Arc<super::highways::plan::Network>) {
    let st = Stored { plan, params, entities: made.entities, stamps: made.stamps, trees: vec![], network: Some(net), names: BTreeMap::new() };
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).insert(name.into(), Arc::new(st));
    bump();
}

pub(super) fn with_network<R>(name: &str, f: impl FnOnce(&super::highways::plan::Network) -> R) -> Option<R> {
    let net = PLANS.lock().unwrap_or_else(|e| e.into_inner()).get(name).and_then(|s| s.network.clone())?;
    Some(f(&net))
}

/// What `f` makes of every network of rails and roads that is kept.
pub(super) fn networks_where<R>(f: impl Fn(&str, &super::highways::plan::Network) -> Option<R>) -> Vec<R> {
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(|(n, s)| f(n, s.network.as_ref()?)).collect()
}

/// The names of the railways that stand in the world, and what they were planned with.
pub(super) fn built_railways() -> Vec<(String, Value)> {
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(_, s)| !s.stamps.is_empty() && s.network.as_ref().is_some_and(|n| n.rail.is_some())).map(|(k, s)| (k.clone(), s.params.clone())).collect()
}

/// Take a plan out of the list and the world, if there is one of this name.
pub(super) fn forget(e: &mut Engine, name: &str) {
    let old = PLANS.lock().unwrap_or_else(|e| e.into_inner()).remove(name);
    if let Some(o) = old {
        bump();
        unbuild(e, &o);
    }
}

pub fn plan_names() -> Vec<String> {
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect()
}

/// How much of a lit town lies round a place, 0 (open country) to 1 (the middle of a big city), from the people of the
/// plans built near it: what colours the night sky and washes out the stars. Before electric light there is none of it.
pub fn city_light(x: f32, z: f32) -> f32 {
    let plans = PLANS.lock().unwrap_or_else(|e| e.into_inner());
    let people: f32 = plans.values().filter(|s| s.network.is_none() && !s.entities.is_empty()).map(|s| {
        let p = &s.plan;
        let away = ((p.centre[0] - x).hypot(p.centre[1] - z) - p.radius_m).max(0.0) / 2500.0;
        p.population as f32 * crate::noise::smoothstep(1885.0, 1965.0, p.year as f32) / (1.0 + away * away)
    }).sum();
    // (the glow over a town grows more slowly than its people: a suburb has its lamps in every street too)
    1.0 - (-(people / 40_000.0).powf(0.6)).exp()
}

/// How built up a place is, for what its cars mirror: 0 from 250 m outside a town that stands to 1 inside it, and there
/// up to 1 more the taller the houses round the place are than a suburb's.
pub fn built_up(x: f32, z: f32) -> f32 {
    let plans = PLANS.lock().unwrap_or_else(|e| e.into_inner());
    let mut near = f32::MAX;
    let mut here = Vec::new();
    for s in plans.values().filter(|s| s.network.is_none() && !s.entities.is_empty()) {
        let away = (s.plan.centre[0] - x).hypot(s.plan.centre[1] - z) - s.plan.radius_m;
        near = near.min(away);
        if away < TALL_REACH {
            here.push(s);
        }
    }
    let there = 1.0 - crate::noise::smoothstep(0.0, 250.0, near);
    // (a city has thousands of houses: gone through again only after some metres)
    type Seen = ((i32, i32, usize), f32);
    static TALL: Mutex<Seen> = Mutex::new(((i32::MIN, 0, 0), 0.0));
    let key = ((x / 8.0).round() as i32, (z / 8.0).round() as i32, here.len());
    let mut seen = TALL.lock().unwrap_or_else(|e| e.into_inner());
    if seen.0 != key {
        let (mut sum, mut weight) = (0.0, 0.0);
        for b in here.iter().flat_map(|s| &s.plan.buildings) {
            let w = (1.0 - (b.centre[0] - x).hypot(b.centre[1] - z) / TALL_REACH).max(0.0).powi(2);
            sum += w * b.height_m;
            weight += w;
        }
        *seen = (key, if weight > 0.0 { crate::noise::smoothstep(8.0, 40.0, sum / weight) } else { 0.0 });
    }
    there * (1.0 + seen.1)
}

/// How far round a place its houses count for `built_up`, metres.
const TALL_REACH: f32 = 160.0;

/// Look at every settlement plan (name, plan, whether it is built) and the cities' plan lists.
#[allow(clippy::type_complexity)]
pub fn with_plans<R>(f: impl FnOnce(&[(&String, &SettlementPlan, bool)], &[(String, Vec<String>)]) -> R) -> R {
    let cities: Vec<_> = CITIES.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(k, c)| (k.clone(), c.plans.clone())).collect();
    let plans = PLANS.lock().unwrap_or_else(|e| e.into_inner());
    let list: Vec<_> = plans.iter().filter(|(_, s)| s.network.is_none()).map(|(k, s)| (k, &s.plan, !s.entities.is_empty())).collect();
    f(&list, &cities)
}

pub fn get_plan(_e: &mut Engine, p: &Value) -> Result<Value, String> {
    let plans = PLANS.lock().unwrap_or_else(|e| e.into_inner());
    match p.get("name").and_then(|v| v.as_str()) {
        None => Ok(json!({"plans": plans.iter().map(|(k, s)| json!({"name": k, "label": s.plan.label, "buildings": s.plan.buildings.len(), "entities": s.entities.len()})).collect::<Vec<_>>(), "cities": CITIES.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect::<Vec<_>>()})),
        Some(n) if !plans.contains_key(n) && CITIES.lock().unwrap_or_else(|e| e.into_inner()).contains_key(n) => {
            let summary = CITIES.lock().unwrap_or_else(|e| e.into_inner()).get(n).map(|c| c.summary.clone()).unwrap_or(Value::Null);
            Ok(summary)
        }
        Some(n) => {
            let st = plans.get(n).ok_or_else(|| format!("no plan named '{n}'"))?;
            let mut v = serde_json::to_value(&st.plan).map_err(|e| e.to_string())?;
            // what the shops, inns and offices are called
            for b in v["buildings"].as_array_mut().into_iter().flatten() {
                if let Some(n) = b["id"].as_u64().and_then(|id| st.names.get(&(id as usize))) {
                    b["name"] = json!(n.name);
                }
            }
            if let Some(id) = p.get("building").and_then(|v| v.as_u64()) {
                v = v["buildings"].as_array().and_then(|l| l.iter().find(|b| b["id"].as_u64() == Some(id))).cloned().ok_or(format!("no building {id} in '{n}'"))?;
            }
            Ok(v)
        }
    }
}

fn remove_ids(e: &mut Engine, ids: &[u32]) -> usize {
    remove_ids_if(e, ids, |_| true)
}

fn remove_ids_if(e: &mut Engine, ids: &[u32], pred: impl Fn(&crate::scene::Entity) -> bool) -> usize {
    let set: std::collections::HashSet<u32> = ids.iter().copied().collect();
    let mut c = e.scripts.ctx.borrow_mut();
    let before = c.entities.len();
    // (a plan made in another world lists ids that may be something else here)
    let ours = |x: &crate::scene::Entity| x.tags.iter().any(|t| t == "architect") && pred(x);
    c.entities.retain(|x| !set.contains(&x.id) || !ours(x));
    let n = before - c.entities.len();
    drop(c);
    // and the parts kept in the world store, far from the camera
    n + crate::world::remove_ids_if(e, &set, ours)
}


impl Canvas for Engine {
    fn ground(&self, x: f32, z: f32) -> f32 {
        Engine::ground(self, x, z)
    }
    fn ground_fn(&self) -> Box<dyn Fn(f32, f32) -> f32 + Sync + '_> {
        Box::new(Engine::ground_fn(self))
    }
    fn water_level(&self) -> f32 {
        Engine::water_level(self)
    }
    fn water_here(&self, x: f32, z: f32) -> Option<f32> {
        let l = self.water_level_at(x, z);
        (Engine::ground(self, x, z) < l).then_some(l)
    }
    fn spawn(&mut self, e: Entity) -> u32 {
        self.spawn_entity(e)
    }
    fn has_mesh(&self, name: &str) -> bool {
        self.renderer.ent_meshes.contains_key(name)
    }
    fn in_view(&self, at: Vec3) -> bool {
        // (a cell or two more than is live)
        let r = self.world.effective_radius.max(self.settings.stream_radius as f64) + 600.0;
        !self.settings.world_streaming || self.player_local().distance(at.as_dvec3()) < r
    }
    fn add_meshes(&mut self, meshes: Vec<(String, crate::treegen::Mesh)>) {
        self.add_meshes_in_use(meshes);
    }
    fn local_frame(&self, origin: Vec3) -> Box<dyn Fn(Vec3) -> Vec3 + Send + Sync> {
        let site = self.sites[self.frame_body];
        let o = site.to_body(origin.as_dvec3());
        let (ex, eu, ez) = site.axes_at(o);
        Box::new(move |p: Vec3| {
            let d = site.to_body(p.as_dvec3()) - o;
            Vec3::new(d.dot(ex) as f32, d.dot(eu) as f32, d.dot(ez) as f32)
        })
    }
}

fn build_settlement(e: &mut Engine, plan: &SettlementPlan, name: &str, max: usize, field_planes: bool) -> (Vec<u32>, BTreeMap<String, u32>) {
    let left = budget(e, max);
    let body = body_name(e);
    draw_settlement(e, plan, name, body, left, field_planes)
}

pub(super) fn budget(e: &Engine, want: usize) -> usize {
    let n = e.scripts.ctx.borrow().entities.len();
    want.min(ENTITY_LIMIT.saturating_sub(n + 32))
}


// ------------------------------------------------------------------ buildings

pub fn plan_building(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let p = &in_world(e, p);
    let (prof, info) = profile_from(p);
    let rs = Library::get().resolve(&prof)?;
    let building = p.get("building").and_then(|v| v.as_str()).ok_or("building is required (see architect_options buildings_by_category)")?.to_string();
    let trade = p.get("trade").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if !trade.is_empty() && !rs.trades.contains_key(&trade) {
        return Err(format!("unknown trade '{trade}' for this era{}. Choose from: {}", super::did_you_mean(&trade, rs.trades.keys().map(|s| s.as_str())), rs.trades.keys().cloned().collect::<Vec<_>>().join(", ")));
    }
    let inp = Input {
        building,
        width: fnum(p, "width"),
        depth: fnum(p, "depth"),
        floors: p.get("floors").and_then(|v| v.as_u64()).map(|v| v as u32),
        tier: p.get("tier").and_then(|v| v.as_str()).unwrap_or(&prof.wealth).to_string(),
        seed: p.get("seed").and_then(|v| v.as_u64()).unwrap_or(1),
        trade,
    };
    let mut plan = fp_plan(&rs, &inp)?;
    if super::civic::has(&inp.building) {
        let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("building");
        plan.name = match text(p, "title") {
            "" => names::company(&inp.building, inp.seed, &names::Place::of(&rs, text(p, "town")).at(name)).name,
            t => t.to_string(),
        };
    }
    let rep = validate::building(&plan, &rs);
    let mut out = building_summary(&plan);
    out["interpreted"] = info;
    out["validation"] = report_json(&rep);
    if p.get("detail").and_then(|v| v.as_str()) == Some("full") {
        out["plan"] = serde_json::to_value(&plan).map_err(|e| e.to_string())?;
    }
    if p.get("build").and_then(|v| v.as_bool()).unwrap_or(false) {
        let c = match (fnum(p, "x"), fnum(p, "z")) {
            (Some(x), Some(z)) => Vec2::new(x, z),
            _ => player_xz(e) + Vec2::new(0.0, -plan.depth * 0.5 - 6.0),
        };
        let yaw = fnum(p, "yaw").unwrap_or(0.0).to_radians();
        let o = Obb { c, half: Vec2::new(plan.width * 0.5, plan.depth * 0.5), angle: yaw };
        let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("building").to_string();
        let left = budget(e, p.get("max_entities").and_then(|v| v.as_u64()).unwrap_or(3000) as usize);
        let body = body_name(e);
        // level ground under it, with nothing growing through its floor
        let (pad, top) = super::draw::building_pad(&EngineGround(e), &o);
        let mut floor = top + 0.15;
        if p.get("clear").and_then(|v| v.as_bool()).unwrap_or(true) && e.stamps.len() + 16 < Engine::MAX_TERRAIN_EDITS {
            floor = pad.ya + 0.15;
            // no tree so near that its branches come through the walls
            let lawn = super::draw::footprint_edits(&Obb { half: o.half + Vec2::splat(5.0), ..o }, 0.0, 2.0, 2.0, &body);
            out["terrain_edits"] = json!(lawn.len() + 1);
            e.stamps.extend(lawn);
            // (under the roads, as in a town)
            let at = e.stamps.iter().position(|s| s.road_end.is_some() && s.kind < 3.5).unwrap_or(e.stamps.len());
            e.stamps.insert(at, pad.stamp(&body));
            e.compile_stamps();
        }
        // the rooms, inner walls, furniture and stairs are the interior: live only near the building
        let interior = if p.get("stream_interior").and_then(|v| v.as_bool()).unwrap_or(true) { name.clone() } else { String::new() };
        let tags = vec!["architect".into(), format!("building:{name}")];
        let roof = p.get("roof").and_then(|v| v.as_bool()).unwrap_or(false);
        let (ids, skipped) = draw_building(e, &plan, o, floor, roof, tags, body, left, prof.region.clone(), prof.era.clone(), interior);
        let ids = ids.len();
        if p.get("nav").and_then(|v| v.as_bool()).unwrap_or(false) {
            let nav = nav_building(&plan, o, floor, &name);
            out["nav_sent"] = send_nav(e, &nav);
            out["nav"] = nav;
        }
        out["built"] = json!({"entities": ids, "skipped": skipped, "tag": format!("building:{name}"), "floor_y": floor, "centre": [c.x, c.y], "note": "Walls are drawn without a roof so you can look in from above; delete_entities {tag} removes it."});
    }
    Ok(out)
}

/// The rooms of a public building by the part of it they belong to, with who may go there. Empty for other buildings.
fn departments(p: &BuildingPlan) -> Value {
    let mut out: BTreeMap<&str, (&str, Vec<String>)> = BTreeMap::new();
    for l in &p.levels {
        for r in l.rooms.iter().filter(|r| !r.dept.is_empty()) {
            let d = out.entry(&r.dept).or_insert((&r.zone, vec![]));
            d.1.push(r.id.clone());
        }
    }
    out.into_iter().map(|(k, (zone, rooms))| (k.to_string(), json!({"zone": zone, "rooms": rooms}))).collect()
}

fn building_summary(p: &BuildingPlan) -> Value {
    let levels: Vec<Value> = p
        .levels
        .iter()
        .map(|l| {
            json!({
                "level": l.index,
                "rooms": l.rooms.iter().map(|r| json!({"id": r.id, "room": r.kind, "label": r.label, "area_m2": geom::r2(r.area_m2), "lux": r.lux_planned, "unit": r.unit.as_ref().map(|u| json!({"building": u.plan.building, "rooms": u.plan.levels.iter().map(|x| x.rooms.len()).sum::<usize>()}))})).collect::<Vec<_>>(),
                "doors": l.doors.len(),
                "windows": l.windows.len(),
                "items": l.items.len(),
            })
        })
        .collect();
    json!({
        "building": p.building,
        "label": p.label,
        "name": p.name,
        "departments": departments(p),
        "plan": p.plan,
        "width": p.width,
        "depth": p.depth,
        "floors": p.floors,
        "floor_height_m": p.floor_height_m,
        "occupants": p.occupants,
        "bedrooms": p.bedrooms,
        "wcs_required": p.wcs_required,
        "levels": levels,
        "stairs": p.stairs.iter().map(|s| json!({"kind": s.kind, "from": s.from_level, "to": s.to_level, "width": s.width, "risers": s.risers, "riser_mm": (s.riser_m * 1000.0).round(), "tread_mm": (s.tread_m * 1000.0).round(), "landings": s.landings.len(), "railings": s.railings.len()})).collect::<Vec<_>>(),
        "notes": p.notes,
    })
}

// ------------------------------------------------------------------ roads

pub fn plan_road(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let p = &in_world(e, p);
    let (prof, info) = profile_from(p);
    let mut rs = Library::get().resolve(&prof)?;
    let get2 = |k: &str| -> Option<Vec2> { p.get(k).and_then(|v| serde_json::from_value::<[f32; 2]>(v.clone()).ok()).map(Vec2::from) };
    let a = get2("from").unwrap_or_else(|| player_xz(e));
    let b = get2("to").ok_or("to [x, z] is required")?;
    let class = p.get("class").and_then(|v| v.as_str()).map(String::from).unwrap_or(rs.roads.arterial_class.clone());
    if !rs.roads.classes.contains_key(&class) {
        return Err(format!("unknown road class '{class}'{}; classes: {}", super::did_you_mean(&class, rs.roads.classes.keys().map(|s| s.as_str())), rs.roads.classes.keys().cloned().collect::<Vec<_>>().join(", ")));
    }
    if let Some(al) = p.get("alignment").and_then(|v| v.as_str()) {
        if !rs.roads.alignments.contains_key(al) {
            return Err(format!("unknown alignment '{al}'{}; alignments: {}", super::did_you_mean(al, rs.roads.alignments.keys().map(|s| s.as_str())), rs.roads.alignments.keys().cloned().collect::<Vec<_>>().join(", ")));
        }
        rs.roads.classes.get_mut(&class).unwrap().alignment = al.into();
    }
    let seed = p.get("seed").and_then(|v| v.as_u64()).unwrap_or(1);
    let road = {
        let half = a.distance(b) * 0.75 + 300.0;
        let g = EngineGround(e);
        let cache = super::terrain::HeightCache::new(&g, (a + b) * 0.5, half, (half / 600.0).clamp(1.5, 20.0));
        let router = Router { g: &cache, rs: &rs, seed };
        router.road(0, &class, a, b, &CostField::default(), "road")?
    };
    let mut out = json!({
        "interpreted": info,
        "class": road.class,
        "label": road.label,
        "alignment": road.alignment,
        "width_m": road.width_m,
        "design_speed_kmh": road.design_speed_kmh,
        "length_m": road.length_m.round(),
        "steepest_pct": road.steepest_pct,
        "max_grade_pct": road.max_grade_pct,
        "structures": road.structures,
        "bends": road.bends,
    });
    if p.get("detail").and_then(|v| v.as_str()) == Some("full") {
        out["points"] = serde_json::to_value(&road.points).unwrap_or_default();
    }
    if p.get("build").and_then(|v| v.as_bool()).unwrap_or(false) {
        let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("road").to_string();
        let plan = SettlementPlan { roads: vec![road], year: rs.year, stats: json!({"era": rs.era, "region": rs.region}), ..SettlementPlan::empty() };
        let (stamps, trees) = prepare_ground(e, &plan, true, 0)?;
        let (ids, skipped) = build_settlement(e, &plan, &name, p.get("max_entities").and_then(|v| v.as_u64()).unwrap_or(2000) as usize, p.get("field_planes").and_then(|v| v.as_bool()).unwrap_or(false));
        let mut plans = PLANS.lock().unwrap_or_else(|e| e.into_inner());
        let mut key = name.clone();
        let mut suffix = 1;
        while plans.contains_key(&key) {
            suffix += 1;
            key = format!("{name}-{suffix}");
        }
        out["built"] = json!({"entities": ids.len(), "skipped": skipped, "tag": format!("settlement:{name}"), "plan": key, "terrain_edits": stamps.len()});
        plans.insert(key, Arc::new(Stored { plan, params: p.clone(), entities: ids, stamps, trees, network: None, names: BTreeMap::new() }));
        bump();
    }
    Ok(out)
}

pub(super) fn empty_plan() -> SettlementPlan {
    SettlementPlan::empty()
}

// ------------------------------------------------------------------ navigation export

/// Road class to the navigation road kind (see the nav_add tool).
fn nav_kind(class: &str, label: &str) -> &'static str {
    match class {
        "highway" => "highway",
        "main" => "road",
        "street" => "street",
        "lane" => "lane",
        "path" => if label.to_lowercase().contains("track") { "track" } else { "footpath" },
        _ => "road",
    }
}

fn nav_roads(roads: &[super::roads::Road]) -> Vec<Value> {
    roads
        .iter()
        .map(|r| {
            let xz = r.xz();
            let pts: Vec<[f32; 2]> = geom::simplify(&xz, 0.5).iter().map(|p| [geom::r2(p.x), geom::r2(p.y)]).collect();
            json!({"points": pts, "kind": nav_kind(&r.class, &r.label), "width": r.width_m, "speed": geom::r2(r.design_speed_kmh / 3.6), "bridge": r.structures.iter().any(|s| s.kind == "bridge"), "name": format!("{} {}", r.label, r.id)})
        })
        .collect()
}

/// A settlement in the navigation format: roads, building footprints with
/// their front doors, and named places (squares, landmarks, water points).
pub fn nav_settlement(plan: &SettlementPlan) -> Value {
    let buildings: Vec<Value> = plan
        .buildings
        .iter()
        .map(|b| {
            let fp: Vec<[f32; 2]> = b.obb.corners().iter().map(|p| [geom::r2(p.x), geom::r2(p.y)]).collect();
            let (mut x0, mut z0, mut x1, mut z1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for p in &fp {
                x0 = x0.min(p[0]);
                z0 = z0.min(p[1]);
                x1 = x1.max(p[0]);
                z1 = z1.max(p[1]);
            }
            json!({
                "id": b.id, "name": format!("{} {}", b.label, b.id), "kind": b.building, "footprint": fp,
                "floors": [{"level": 0, "elevation": b.floor_y,
                    "rooms": [{"name": "inside", "kind": b.category, "rect": [x0, z0, x1, z1]}],
                    "doors": [{"pos": b.door, "width": 1.0, "rooms": ["inside", "outside"]}],
                    "stairs": []}],
            })
        })
        .collect();
    let mut places: Vec<Value> = plan.squares.iter().map(|s| json!({"name": s.kind.replace('_', " "), "kind": s.kind, "pos": s.centre})).collect();
    places.extend(plan.buildings.iter().filter(|b| b.landmark || b.households == 0 && b.category != "agricultural").map(|b| json!({"name": format!("{} {}", b.label, b.id), "kind": b.building, "pos": b.door})));
    places.extend(plan.features.iter().filter(|f| matches!(f.kind.as_str(), "well" | "fountain" | "standpipe" | "pump" | "bus_stop" | "metro_entrance")).map(|f| json!({"name": f.kind.replace('_', " "), "kind": f.kind, "pos": [f.pos[0], f.pos[2]]})));
    json!({"roads": nav_roads(&plan.roads), "buildings": buildings, "places": places})
}

/// A floor plan in the navigation format, placed in the world by `o`.
pub fn nav_building(p: &BuildingPlan, o: Obb, floor: f32, name: &str) -> Value {
    let w = |x: f32, z: f32| o.to_world(Vec2::new(x - p.width * 0.5, z - p.depth * 0.5));
    let rect = |r: [f32; 4]| {
        let (a, b) = (w(r[0], r[1]), w(r[2], r[3]));
        [geom::r2(a.x.min(b.x)), geom::r2(a.y.min(b.y)), geom::r2(a.x.max(b.x)), geom::r2(a.y.max(b.y))]
    };
    let floors: Vec<Value> = p
        .levels
        .iter()
        .map(|l| {
            let stairs: Vec<Value> = p
                .stairs
                .iter()
                .filter(|s| s.from_level == l.index)
                .filter_map(|s| {
                    let room = l.rooms.iter().find(|r| r.kind == "stair" && r.r.overlaps(&s.slot_r.shrink(0.05)))?;
                    let up = p.levels.get(s.to_level as usize)?.rooms.iter().find(|r| r.kind == "stair" && r.r.overlaps(&s.slot_r.shrink(0.05)))?;
                    let first = s.flights.first()?;
                    let last = s.flights.last()?;
                    let a = w((first.rect[0] + first.rect[2]) * 0.5, (first.rect[1] + first.rect[3]) * 0.5);
                    let b = w((last.rect[0] + last.rect[2]) * 0.5, (last.rect[1] + last.rect[3]) * 0.5);
                    Some(json!({"pos": [geom::r2(a.x), geom::r2(a.y)], "to_pos": [geom::r2(b.x), geom::r2(b.y)], "room": room.id, "to_floor": s.to_level, "to_room": up.id, "kind": if s.kind == "ladder" { "ladder" } else { "stairs" }}))
                })
                .collect();
            json!({
                "level": l.index,
                "elevation": floor + l.y,
                "rooms": l.rooms.iter().map(|r| json!({"name": r.id, "kind": r.kind, "rect": rect(r.rect)})).collect::<Vec<_>>(),
                "doors": l.doors.iter().map(|d| { let q = d.pos(); let q = w(q.x, q.y); json!({"pos": [geom::r2(q.x), geom::r2(q.y)], "width": d.width, "rooms": [d.a, d.b]}) }).collect::<Vec<_>>(),
                "stairs": stairs,
            })
        })
        .collect();
    let fp: Vec<[f32; 2]> = o.corners().iter().map(|q| [geom::r2(q.x), geom::r2(q.y)]).collect();
    json!({"roads": [], "buildings": [{"id": 0, "name": name, "kind": p.building, "footprint": fp, "floors": floors}], "places": []})
}

/// Hand the navigation data to the engine's navigation tool when it has one.
pub(super) fn send_nav(e: &mut Engine, nav: &Value) -> Value {
    if crate::tools::find("nav_add").is_some() {
        match crate::tools::call(e, "nav_add", nav) {
            Ok(v) => json!({"sent_to": "nav_add", "result": v}),
            Err(err) => json!({"sent_to": "nav_add", "error": err.message}),
        }
    } else {
        json!({"sent_to": null, "note": "This build has no nav_add tool; the data is in 'nav'."})
    }
}

// ------------------------------------------------------------------ cities

/// Plan (and build) a city of districts. Each district is kept as a plan of its own, `<city>/<district>`, so
/// get_plan, validate_plan and the population system see it like any settlement; `clear_city` removes them all.
pub fn plan_city(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let p = &in_world(e, p);
    use super::city;
    let (prof, info) = profile_from(p);
    Library::get().resolve(&prof)?;
    let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("city").to_string();
    let centre = match (fnum(p, "x"), fnum(p, "z")) {
        (Some(x), Some(z)) => Vec2::new(x, z),
        _ => player_xz(e),
    };
    let water_near = {
        let g = EngineGround(e);
        (0..24).any(|k| {
            let a = k as f32 / 24.0 * std::f32::consts::TAU;
            [1200.0f32, 2400.0, 3600.0].iter().any(|r| {
                let q = centre + Vec2::new(a.cos(), a.sin()) * *r;
                g.is_water(q.x, q.y)
            })
        })
    };
    let mut reqs = city::requests(p, water_near)?;
    // the port, the airport and the industry are sites of their own, each where it belongs (site_tools.rs)
    let with_sites = p.get("sites").and_then(|v| v.as_bool()).unwrap_or(true);
    let mut sites: Vec<&str> = vec![];
    for k in ["port", "airport", "industrial"] {
        let asked = reqs.iter().any(|r| r.kind == k);
        if k == "port" || with_sites {
            reqs.retain(|r| r.kind != k);
        }
        if asked && with_sites && (k != "airport" || super::epoch::has(prof.technology, "airfield")) {
            sites.push(k);
        }
    }
    if reqs.is_empty() {
        reqs.push(city::DistrictReq { kind: "downtown".into(), ..Default::default() });
    }
    // a total population scales the districts' defaults
    let mut scale = 1.0f32;
    if let Some(total) = p.get("population").and_then(|v| v.as_u64()).or_else(|| info["population"].as_u64()) {
        let mut fixed = 0u64;
        let mut free = 0u64;
        for r in &reqs {
            let def = city::def_for(&r.kind, &prof.era)?;
            match r.population {
                Some(n) => fixed += n as u64,
                None => free += city::district_population(r, &def, 1.0) as u64,
            }
        }
        if free > 0 {
            scale = ((total.saturating_sub(fixed)) as f32 / free as f32).clamp(0.05, 50.0);
        }
    }
    let opt = city::CityOptions {
        centre,
        seed: p.get("seed").and_then(|v| v.as_u64()).unwrap_or(1),
        population_scale: scale,
        max_buildings: p.get("max_buildings").and_then(|v| v.as_u64()).unwrap_or(1500) as usize,
        essentials_only: p.get("essentials_only").and_then(|v| v.as_bool()).unwrap_or(false),
        taken: vec![],
        older: vec![],
    };
    let build = p.get("build").and_then(|v| v.as_bool()).unwrap_or(false);
    // replace an earlier city of this name
    let _ = clear_city(e, &json!({"name": name}));
    // what stands here already: the city's heart takes the place of a town under it, the rest of it grows round
    let mut opt = opt;
    let made_way = older_places(e, &prof, &reqs, &mut opt, build)?;
    // the highways lead elsewhere once the city is there: they are taken up now and laid again round it
    let highways = if build { take_up_highways(e, centre, 12_000.0) } else { vec![] };
    let planned = city::plan_city(&EngineGround(e), &prof, &reqs, &opt);
    let mut plan = match planned {
        Ok(p) => p,
        Err(why) => {
            relay_highways(e, &highways, &made_way, &name);
            return Err(why);
        }
    };
    if !made_way.is_empty() {
        plan.notes.push(format!("{} made way for the heart of the city{}.", made_way.join(", "), if build { " (undo brings it back)" } else { "" }));
    }
    for d in &mut plan.districts {
        name_sites(&mut d.plan, &prof.region, prof.year, text(p, "town"), opt.seed, &city::district_key(&name, &d.name));
    }
    let clear_veg = p.get("clear_vegetation").and_then(|v| v.as_bool()).unwrap_or(true);
    let total_budget = budget(e, p.get("max_entities").and_then(|v| v.as_u64()).map(|v| v as usize).unwrap_or(ENTITY_LIMIT));
    let mut plans: Vec<String> = vec![];
    let mut built: Vec<Value> = vec![];
    let mut entities_total = 0usize;
    let mut nav_places: Vec<Value> = vec![];
    // arterials first: the roads between districts matter more than one more house
    let art_key = format!("{name}/arterials");
    let art_plan = SettlementPlan { roads: plan.arterials.clone(), year: prof.year, stats: json!({"era": prof.era, "region": prof.region}), label: "Arterial roads".into(), discs: if plan.arterials.is_empty() { vec![] } else { std::mem::take(&mut plan.discs) }, ..SettlementPlan::empty() };
    if let Some(d) = plan.districts.first_mut() {
        d.plan.discs = std::mem::take(&mut plan.discs);
    }
    // (the sites come last, where the finished city leaves them room: their share is set aside before)
    let keep = SITE_STAMPS * sites.len();
    let mut art_ids = vec![];
    let mut art_trees = vec![];
    let mut art_stamps = vec![];
    if build && !art_plan.roads.is_empty() {
        (art_stamps, art_trees) = prepare_ground(e, &art_plan, clear_veg, keep)?;
        art_ids = build_settlement(e, &art_plan, &art_key, total_budget / 8, false).0;
        entities_total += art_ids.len();
    }
    let n_buildings: usize = plan.districts.iter().map(|d| d.plan.buildings.len() + d.plan.features.len() + 1).sum::<usize>().max(1);
    let left_after_roads = (total_budget - total_budget / 16 * sites.len()).saturating_sub(entities_total);
    let mut summaries = vec![];
    for d in &plan.districts {
        let key = city::district_key(&name, &d.name);
        let def = city::def_for(&d.kind, &prof.era).unwrap_or_default();
        let params = json!({"era": prof.era, "year": prof.year, "technology": prof.technology, "region": prof.region, "wealth": d.wealth, "settlement": def.get("settlement").and_then(|v| v.as_str()).unwrap_or("town"), "city": name, "district": d.name, "kind": d.kind});
        let mut ids = vec![];
        let (mut stamps, mut trees) = (vec![], vec![]);
        let mut sum = city::district_summary(d);
        if build {
            // (one district too many does not take the rest of the city with it)
            match prepare_ground(e, &d.plan, clear_veg, keep) {
                Err(why) => sum["not_built"] = json!(why),
                Ok(done) => {
                    (stamps, trees) = done;
                    let share = (d.plan.buildings.len() + d.plan.features.len() + 1) as f32 / n_buildings as f32;
                    let (b, skipped) = build_settlement(e, &d.plan, &key, ((left_after_roads as f32 * share) as usize).max(50), p.get("field_planes").and_then(|v| v.as_bool()).unwrap_or(false));
                    sum["entities"] = json!(b.len());
                    if !skipped.is_empty() {
                        sum["skipped"] = json!(skipped);
                    }
                    entities_total += b.len();
                    ids = b;
                }
            }
        }
        sum["plan"] = json!(key);
        built.push(json!({"district": d.name, "entities": ids.len()}));
        nav_places.push(json!({"name": d.name, "kind": "district", "pos": d.centre}));
        summaries.push(sum);
        PLANS.lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone(), Arc::new(Stored { plan: d.plan.clone(), params, entities: ids, stamps, trees, network: None, names: super::signs::names_of(&d.plan, &key) }));
        plans.push(key);
    }
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).insert(art_key.clone(), Arc::new(Stored { plan: art_plan, params: json!({"era": prof.era, "region": prof.region, "wealth": prof.wealth, "settlement": "city"}), entities: art_ids, stamps: art_stamps, trees: art_trees, network: None, names: BTreeMap::new() }));
    plans.push(art_key);
    bump();
    let (mut site_list, mut sites_left) = (vec![], vec![]);
    if !sites.is_empty() {
        let people: u32 = plan.districts.iter().map(|d| d.plan.population).sum();
        let q = json!({"kinds": sites, "town": name, "name": format!("{name}/"), "year": prof.year, "technology": prof.technology, "region": prof.region, "population": people.max(1), "seed": opt.seed, "build": build, "clear_vegetation": clear_veg});
        match super::site_tools::plan_sites(e, &q) {
            Ok(v) => {
                site_list = v["sites"].as_array().cloned().unwrap_or_default();
                sites_left = v["left_out"].as_array().cloned().unwrap_or_default();
            }
            Err(x) => sites_left.push(json!({"why": x})),
        }
        for s in &site_list {
            if let Some(n) = s["name"].as_str() {
                plans.push(n.to_string());
            }
            nav_places.push(json!({"name": s["title"], "kind": s["kind"], "pos": s["centre"]}));
        }
    }
    let jobs: u32 = plan.districts.iter().flat_map(|d| d.plan.buildings.iter()).map(|b| b.jobs).sum();
    let households: u32 = plan.districts.iter().map(|d| d.plan.housed_households).sum();
    let buildings: usize = plan.districts.iter().map(|d| d.plan.buildings.len()).sum();
    let mut out = json!({
        "name": name,
        "label": plan.label,
        "town": plan.districts.first().map(|d| d.plan.town.clone()),
        "centre": plan.centre,
        "seed": plan.seed,
        "interpreted": info,
        "districts": summaries,
        "arterials": plan.arterials.iter().map(|r| json!({"class": r.class, "length_m": r.length_m.round(), "bridges": r.structures.iter().filter(|s| s.kind == "bridge").count()})).collect::<Vec<_>>(),
        "totals": {"buildings": buildings, "jobs": jobs, "housed_households": households, "population": plan.districts.iter().map(|d| d.plan.population).sum::<u32>()},
        "plans": plans,
        "sites": site_list,
        "sites_left_out": sites_left,
        "notes": plan.notes,
    });
    if build {
        out["built"] = json!({"entities": entities_total, "render_cap": ENTITY_LIMIT, "by_district": built, "tag": format!("settlement:{name}/<district>"), "note": "Far blocks are swapped for merged proxies and nearby buildings get furnished interiors: see city_lod."});
        // district names for maps and the minimap (and NPC destinations)
        let mut nav = json!({"places": nav_places});
        if p.get("nav").and_then(|v| v.as_bool()).unwrap_or(false) {
            let mut roads: Vec<Value> = nav_roads(&plan.arterials);
            let mut bl: Vec<Value> = vec![];
            for d in &plan.districts {
                let n = nav_settlement(&d.plan);
                roads.extend(n["roads"].as_array().cloned().unwrap_or_default());
                bl.extend(n["buildings"].as_array().cloned().unwrap_or_default());
                if let Some(pl) = n["places"].as_array() {
                    nav["places"].as_array_mut().unwrap().extend(pl.iter().cloned());
                }
            }
            nav["roads"] = json!(roads);
            nav["buildings"] = json!(bl);
        }
        out["nav_sent"] = send_nav(e, &nav);
    }
    let mut summary = out.clone();
    summary.as_object_mut().map(|o| o.remove("interpreted"));
    CITIES.lock().unwrap_or_else(|e| e.into_inner()).insert(name.clone(), Arc::new(CityRecord { plans: out["plans"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default(), summary }));
    if build {
        let mut laid = relay_highways(e, &highways, &made_way, &name);
        if laid.is_empty() {
            join_up(e);
        }
        if laid.is_empty() && p.get("lanes").and_then(|v| v.as_bool()).unwrap_or(true) {
            // lanes, signals, paint and the streets on the minimap (a highway network brings them for all it joins)
            laid = vec![match crate::tools::call(e, "road_network_build", &json!({"settlement": name})) {
                Ok(v) => json!({"lanes": {"stats": v["stats"], "check": v["check"]}}),
                Err(x) => json!({"lanes": {"error": x.message}}),
            }];
        }
        out["roads"] = json!(laid);
    }
    if let Some(v) = report(&clashes(|k| plans.iter().any(|p| p == k) || !build || k.starts_with("freight:"), build)) {
        out["clashes"] = v;
    }
    Ok(out)
}

/// Clashes as tools return them, if there are any.
fn report(found: &[super::clash::Clash]) -> Option<Value> {
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    found.iter().for_each(|c| *kinds.entry(c.kind).or_default() += 1);
    (!found.is_empty()).then(|| json!({"count": found.len(), "kinds": kinds, "first": found.iter().take(40).collect::<Vec<_>>()}))
}

/// What is wrong between and in all the plans that stand in the world, highways included.
pub(crate) fn world_clashes() -> Value {
    report(&clashes(|_| true, true)).unwrap_or_else(|| json!({"count": 0}))
}

/// Make the built plans fit where they meet: houses that a site or its road to town has come to stand on make way, and
/// the kerbs of roads open where the roads of another plan join them. Returns the houses taken down.
pub(super) fn join_up(e: &mut Engine) -> usize {
    let mut all: Vec<(String, Arc<Stored>)> = PLANS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(_, s)| !s.entities.is_empty()).map(|(k, s)| (k.clone(), s.clone())).collect();
    if all.len() < 2 {
        return 0;
    }
    // ---- what is in the way of the sites and their roads
    let strips = |st: &Stored| -> Vec<Obb> {
        let p = &st.plan;
        let ways: Vec<super::roads::Road> = st.network.iter().flat_map(|n| n.ways.iter().map(|w| w.as_road())).collect();
        let bands = p.roads.iter().chain(&ways).flat_map(|r| {
            let l = r.xz();
            // (not under its bridges)
            let mut s = 0.0;
            let on_land = |w: &&[Vec2]| {
                s += w[0].distance(w[1]);
                !super::junctions::separated(r, s)
            };
            l.windows(2).filter(on_land).map(|w| Obb { c: (w[0] + w[1]) * 0.5, half: Vec2::new(w[0].distance(w[1]) * 0.5, r.width_m * 0.5 + 0.5), angle: -(w[1] - w[0]).y.atan2((w[1] - w[0]).x) }).collect::<Vec<_>>()
        });
        bands.chain(p.pads.iter().map(|q| q.obb())).collect()
    };
    let late: Vec<(String, Vec<Obb>)> = all.iter().filter(|(k, s)| s.plan.facility.is_some() || s.network.is_some() || k.starts_with("freight:")).map(|(k, s)| (k.clone(), strips(s))).collect();
    let bounds = |v: &[Obb]| v.iter().fold((Vec2::MAX, Vec2::MIN), |(a, b), o| (a.min(o.c - o.half.length()), b.max(o.c + o.half.length())));
    // (a site's hotel or office block makes way for a road, its works and terminals do not)
    let roads: Vec<(Vec2, Vec2, Vec<Obb>)> = late.iter().filter(|(k, v)| !v.is_empty() && all.iter().any(|(n, s)| n == k && s.plan.facility.is_none())).map(|(_, v)| { let (a, b) = bounds(v); (a, b, v.clone()) }).collect();
    let late: Vec<(Vec2, Vec2, Vec<Obb>)> = late.into_iter().filter(|l| !l.1.is_empty()).map(|(_, v)| { let (a, b) = bounds(&v); (a, b, v) }).collect();
    let mut jobs: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut down = 0;
    for (k, (_, s)) in all.iter_mut().enumerate().filter(|(_, (_, s))| s.plan.facility.is_some()) {
        let hit = |o: &Obb| roads.iter().any(|(a, b, v)| o.c.cmpgt(*a - 40.0).all() && o.c.cmplt(*b + 40.0).all() && v.iter().any(|q| q.overlaps(o)));
        let gone: Vec<usize> = s.plan.buildings.iter().filter(|b| matches!(b.label.as_str(), "Hotel" | "Office building") && hit(&b.obb)).map(|b| b.id).collect();
        if !gone.is_empty() {
            Arc::make_mut(s).plan.buildings.retain(|b| !gone.contains(&b.id));
            remove_ids_if(e, &s.entities, |x| x.data.get("site").and_then(|v| v.as_u64()).is_some_and(|id| gone.contains(&(id as usize))));
            down += gone.len();
            jobs.entry(k).or_default();
        }
    }
    for (k, (name, s)) in all.iter_mut().enumerate().filter(|(_, (n, s))| s.plan.facility.is_none() && s.network.is_none() && !n.starts_with("freight:") && !s.plan.buildings.is_empty()) {
        let hit = |o: &Obb| late.iter().any(|(a, b, v)| o.c.cmpgt(*a - 40.0).all() && o.c.cmplt(*b + 40.0).all() && v.iter().any(|q| q.overlaps(o)));
        let gone: Vec<usize> = s.plan.buildings.iter().filter(|b| hit(&b.obb)).map(|b| b.id).collect();
        // a car park goes whole, with the drive to it
        let ground = |f: &super::settlement::Feature| super::settlement::obb_from(Vec2::new(f.pos[0], f.pos[2]), f.size[0], f.size[2], f.yaw_deg.to_radians());
        let lots: Vec<Obb> = s.plan.features.iter().filter(|f| f.kind == "parking").map(ground).filter(|o| hit(o)).collect();
        // so does a cemetery at the edge of the town: its lawn lay over the road, or hung down a cliff
        let graves: Vec<Vec2> = s.plan.fields.iter().filter(|f| f.kind == "cemetery" && (hit(&f.obb) || super::settlement::over_a_cliff(|q| e.ground(q.x, q.y), &f.obb))).map(|f| f.obb.c).collect();
        if gone.is_empty() && lots.is_empty() && graves.is_empty() {
            continue;
        }
        let st = Arc::make_mut(s);
        let grave = |at: Vec2| graves.iter().any(|c| c.distance(at) < 2.0);
        st.plan.fields.retain(|f| !(f.kind == "cemetery" && grave(f.obb.c)));
        st.plan.features.retain(|f| !(f.kind == "cemetery" && grave(Vec2::new(f.pos[0], f.pos[2]))));
        st.plan.features.retain(|f| !matches!(f.kind.as_str(), "parking" | "drive") || !lots.iter().any(|o| o.overlaps(&ground(f))));
        let mut patches = std::collections::HashSet::new();
        // (what stood against their walls and before their doors goes with them)
        let round: Vec<Obb> = st.plan.buildings.iter().filter(|b| gone.contains(&b.id)).map(|b| b.lot.unwrap_or(b.obb).grow(0.5)).collect();
        for b in st.plan.buildings.iter().filter(|b| gone.contains(&b.id)) {
            patches.extend(super::yards::patches_of(&b.lot.unwrap_or(b.obb).grow(45.0)));
        }
        for o in &lots {
            patches.extend(super::yards::patches_of(&o.grow(45.0)));
        }
        st.plan.buildings.retain(|b| !gone.contains(&b.id));
        st.plan.housed_households = st.plan.buildings.iter().map(|b| b.households).sum();
        st.plan.notes.push(format!("{} building(s) and {} car park(s) made way for a highway, port, airport or works.", gone.len(), lots.len()));
        down += gone.len();
        let body = body_name(e);
        remove_ids_if(e, &st.entities, |x| {
            let at = Vec2::new(x.position[0], x.position[2]);
            let of = |k: &str| x.data.get(k);
            match of("site").and_then(|v| v.as_u64()) {
                Some(id) => gone.contains(&(id as usize)),
                None if of("kind").is_some_and(|v| v == "yards") => patches.contains(&super::yards::patch_at(at)),
                None if of("kind").is_some_and(|v| v == "cemetery" || v == "field_boundary") => grave(at),
                // lamps, trees and benches along what is now a road
                None if of("road").is_some() || of("feature").is_none() => false,
                None if of("feature").is_some_and(|v| v == "parking" || v == "drive") => lots.iter().any(|o| o.overlaps(&foot_of(x))),
                None => x.data.pointer("/kit/p").is_some() && round.iter().any(|o| o.contains(at)) || hit(&foot_of(x)),
            }
        });
        let left = budget(e, 4000);
        let new = super::draw::draw_parts(e, &st.plan, name, body, left, &[], &patches);
        st.entities.extend(new);
        jobs.entry(k).or_default();
    }
    // ---- kerbs
    let Joined { mut own, ways, plan, index, changed, gone } = join_roads(&all, &EngineGround(e));
    for i in (0..own.len()).filter(|&i| changed[i]) {
        jobs.entry(index[i].0).or_default().push(i);
    }
    for &(k, _) in &gone {
        jobs.entry(k).or_default();
    }
    // ---- lamps, benches and trees of one plan that stand in the street of another
    let mut lanes = Lanes::default();
    for (r, k) in own.iter().zip(plan.iter().copied()).chain(ways.iter().map(|r| (r, usize::MAX))) {
        lanes.add(r, k);
    }
    let body = body_name(e);
    for (k, list) in jobs {
        let (name, s) = &mut all[k];
        let st = Arc::make_mut(s);
        // (streets that a highway has taken the place of are no longer in the plan)
        let without: Vec<usize> = gone.iter().filter(|g| g.0 == k).map(|g| g.1).collect();
        if !list.is_empty() || !without.is_empty() {
            let mut moved: Vec<(super::roads::Road, super::roads::Road)> = without.iter().rev().map(|&i| (st.plan.roads.remove(i), Default::default())).collect();
            let place = |i: usize| index[i].1 - without.partition_point(|w| *w < index[i].1);
            let again: Vec<usize> = list.iter().map(|&i| place(i)).collect();
            let ids: Vec<u64> = again.iter().map(|i| st.plan.roads[*i].id as u64).chain(moved.iter().map(|m| m.0.id as u64)).collect();
            for i in list {
                let new = std::mem::take(&mut own[i]);
                let old = std::mem::replace(&mut st.plan.roads[place(i)], new.clone());
                let banks = |r: &super::roads::Road| r.structures.iter().filter(|s| s.kind == "bridge").count();
                if banks(&old) != banks(&new) || old.points.len() != new.points.len() || old.points.iter().zip(&new.points).any(|(a, b)| (a[1] - b[1]).abs() > 0.02) {
                    moved.push((old, new));
                }
            }
            regrade(e, st, moved);
            let of = |x: &crate::scene::Entity, l: &str| x.data.pointer(&format!("/kit/{l}/seed")).and_then(|v| v.as_u64());
            // (its hydrants stand on the pavements: they are set down again on the new ones)
            remove_ids_if(e, &st.entities, |x| x.data.get("feature").is_some_and(|v| v == "hydrant"));
            remove_ids_if(e, &st.entities, |x| x.data.get("road").is_some() && of(x, "r").or_else(|| of(x, "g")).is_some_and(|id| ids.contains(&id)));
            let left = budget(e, 40_000);
            let new = super::draw::draw_parts(e, &st.plan, name, body.clone(), left, &again, &Default::default());
            st.entities.extend(new);
        }
        PLANS.lock().unwrap_or_else(|e| e.into_inner()).insert(name.clone(), s.clone());
    }
    for (k, (_, s)) in all.iter().enumerate() {
        remove_ids_if(e, &s.entities, |x| x.data.get("feature").is_some() && x.data.get("road").is_none() && x.data.get("site").is_none() && lanes.blocked_by(x, k));
    }
    e.gc_generated_meshes();
    bump();
    down
}

/// The roads of finished plans, fitted to each other.
struct Joined {
    /// the streets of the plans, and the highways
    own: Vec<super::roads::Road>,
    ways: Vec<super::roads::Road>,
    /// whose each street and way is (`usize::MAX`: a highway's)
    plan: Vec<usize>,
    /// plan and number in it of each street
    index: Vec<(usize, usize)>,
    /// the streets that are not as they were
    changed: Vec<bool>,
    /// plan and number in it of each street that a highway has taken the place of, in order
    gone: Vec<(usize, usize)>,
}

fn join_roads(all: &[(String, Arc<Stored>)], ground: &dyn Ground) -> Joined {
    let (mut ways, mut own) = (vec![], vec![]);
    let (mut plan, mut index) = (vec![], vec![]);
    for (k, (_, s)) in all.iter().enumerate() {
        if let Some(n) = s.network.as_ref().filter(|n| n.rail.is_none()) {
            ways.extend(n.ways.iter().map(|w| w.as_road()));
        }
        for (i, r) in s.plan.roads.iter().enumerate().filter(|(_, r)| r.points.len() > 1 && r.class != "path") {
            own.push(r.clone());
            plan.push(k);
            index.push((k, i));
        }
    }
    ways.retain(|r| r.points.len() > 1);
    // ---- streets make way for highways that have come since
    let solid = super::ends::solids(all.iter().map(|(_, s)| &s.plan));
    let old: Vec<Vec<Vec2>> = own.iter().map(|r: &super::roads::Road| r.xz()).collect();
    let mut new = super::ends::make_way(&mut own, &ways);
    super::ends::gather(&mut own, ground).into_iter().zip(&mut new).for_each(|(c, n)| *n |= c);
    super::ends::untangle(&mut own, &ways, &solid, ground).into_iter().zip(&mut new).for_each(|(c, n)| *n |= c);
    super::ends::ease_jogs(&mut own, &ways, &solid, ground).into_iter().zip(&mut new).for_each(|(c, n)| *n |= c);
    // (the kerbs that were open for them are made anew)
    let ends: Vec<Vec2> = (0..own.len()).filter(|&i| new[i]).flat_map(|i| [old[i][0], old[i][old[i].len() - 1]]).collect();
    for (i, r) in own.iter_mut().enumerate() {
        if new[i] || ends.iter().any(|p| old[i].iter().any(|q| q.distance_squared(*p) < 100.0) && geom::dist_point_poly(*p, &old[i]).0 < 1.0) {
            r.mouths.clear();
            new[i] = true;
        }
    }
    // (an end that lies on the other road, but short of its middle, goes on to it)
    let before: Vec<f32> = own.iter().map(|r: &super::roads::Road| r.length_m).collect();
    let houses: Vec<super::settlement::Site> = all.iter().flat_map(|(_, s)| s.plan.buildings.iter().cloned()).collect();
    super::junctions::reach_roads(&mut own, &houses, ground);
    let ended = super::ends::close(&mut own, &ways, &solid, ground);
    let banks = super::ends::bank_joints(&mut own);
    let mut changed: Vec<bool> = own.iter().zip(before).zip(ended).zip(banks).zip(new).map(|((((r, l), c), b), n)| c || b || n || r.length_m > l).collect();
    let gone: Vec<(usize, usize)> = (0..own.len()).filter(|&i| own[i].points.len() < 2).map(|i| index[i]).collect();
    let stays: Vec<bool> = own.iter().map(|r| r.points.len() > 1).collect();
    fn sift<T>(v: &mut Vec<T>, stays: &[bool]) {
        let mut s = stays.iter();
        v.retain(|_| *s.next().unwrap());
    }
    sift(&mut own, &stays);
    sift(&mut plan, &stays);
    sift(&mut index, &stays);
    sift(&mut changed, &stays);
    let mut roads: Vec<&mut super::roads::Road> = own.iter_mut().chain(&mut ways).collect();
    plan.resize(roads.len(), usize::MAX);
    // (footpaths open kerbs too, and are not among these)
    let paths: Vec<Vec<Vec2>> = all.iter().flat_map(|(_, s)| &s.plan.roads).filter(|r| r.class == "path" && r.points.len() > 1).map(|r| r.xz()).collect();
    let boxes: Vec<(Vec2, Vec2)> = paths.iter().map(|l| super::junctions::bounds(l)).collect();
    let by_path = |p: Vec2| paths.iter().zip(&boxes).any(|(l, (lo, hi))| p.cmpgt(*lo - 9.0).all() && p.cmplt(*hi + 9.0).all() && geom::dist_point_poly(p, l).0 < 9.0);
    changed.iter_mut().zip(super::grading::seams(&mut roads, &plan, by_path)).for_each(|(c, now)| *c |= now);
    Joined { own, ways, plan, index, changed, gone }
}

/// The beds of roads that have got another height: the old ones out of the ground, the new ones in.
fn regrade(e: &mut Engine, st: &mut Stored, moved: Vec<(super::roads::Road, super::roads::Road)>) {
    if moved.is_empty() {
        return;
    }
    let at = |p: [f32; 2]| p.map(f32::to_bits);
    let bed = |s: &crate::engine::StampDef| s.road_end.filter(|_| s.kind == 3.0).map(|q| (at([s.x, s.z]), at([q[0], q[2]])));
    let mut spots: std::collections::HashSet<[u32; 2]> = Default::default();
    moved.iter().for_each(|(old, _)| spots.extend(old.points.iter().map(|p| at([p[0], p[2]]))));
    let old = |s: &crate::engine::StampDef| bed(s).is_some_and(|(a, b)| spots.contains(&a) && spots.contains(&b));
    let key = |s: &crate::engine::StampDef| (bed(s), s.height.to_bits(), s.body.clone());
    let gone: std::collections::HashSet<_> = st.stamps.iter().filter(|s| old(s)).map(key).collect();
    st.stamps.retain(|s| !old(s));
    e.stamps.retain(|s| !(old(s) && gone.contains(&key(s))));
    e.compile_stamps();
    let new: Vec<super::roads::Road> = moved.into_iter().map(|m| m.1).filter(|r| r.points.len() > 1).collect();
    let edits = road_edits(&new, &body_name(e), &EngineGround(e));
    let room = Engine::MAX_TERRAIN_EDITS.saturating_sub(e.stamps.len());
    let edits = &edits[..edits.len().min(room)];
    e.stamps.extend(edits.iter().cloned());
    st.stamps.extend(edits.iter().cloned());
    e.compile_stamps();
}

/// The ground a small thing stands on.
fn foot_of(x: &crate::scene::Entity) -> Obb {
    Obb { c: Vec2::new(x.position[0], x.position[2]), half: Vec2::new(x.scale[0], x.scale[2]).abs() * 0.5, angle: x.rotation[0].to_radians() }
}

/// The carriageways of several plans, in cells of 32 m: ends, half width, plan.
#[derive(Default)]
struct Lanes(HashMap<(i32, i32), Vec<(Vec3, Vec3, f32, usize)>>);

impl Lanes {
    const CELL: f32 = 32.0;

    fn add(&mut self, r: &super::roads::Road, plan: usize) {
        let w = r.width_m * 0.5;
        for s in r.points.windows(2) {
            let (a, b) = (Vec3::from(s[0]), Vec3::from(s[1]));
            let n = (a.distance(b) / Self::CELL).ceil().max(1.0) as usize;
            for i in 0..n {
                let (p, q) = (a.lerp(b, i as f32 / n as f32), a.lerp(b, (i + 1) as f32 / n as f32));
                let lo = ((p.min(q) - w) / Self::CELL).floor().as_ivec3();
                let hi = ((p.max(q) + w) / Self::CELL).floor().as_ivec3();
                for x in lo.x..=hi.x {
                    for z in lo.z..=hi.z {
                        self.0.entry((x, z)).or_default().push((p, q, w, plan));
                    }
                }
            }
        }
    }

    /// Whether the middle of this small thing of plan `own` is on another plan's lanes (not under or over its bridge).
    fn blocked_by(&self, x: &crate::scene::Entity, own: usize) -> bool {
        // (gatehouses, bridges and the like are no furniture)
        if x.scale[0].abs().max(x.scale[2].abs()) > 4.0 && x.data.pointer("/kit/p").is_none() {
            return false;
        }
        let at = Vec2::new(x.position[0], x.position[2]);
        let foot = x.position[1] - x.scale[1].abs() * 0.5;
        let c = (at / Self::CELL).floor().as_ivec2();
        self.0.get(&(c.x, c.y)).into_iter().flatten().any(|&(p, q, w, k)| {
            let (a, b) = (Vec2::new(p.x, p.z), Vec2::new(q.x, q.z));
            let t = ((at - a).dot(b - a) / (b - a).length_squared().max(1e-6)).clamp(0.0, 1.0);
            k != own && a.lerp(b, t).distance(at) < w && (p.y + (q.y - p.y) * t - foot).abs() < 2.5
        })
    }
}

#[cfg(test)]
mod lane_tests {
    use super::*;

    #[test]
    fn furniture_in_another_plans_street_is_found() {
        let mut lanes = Lanes::default();
        lanes.add(&super::super::roads::Road { points: vec![[0.0, 10.0, 0.0], [200.0, 10.0, 0.0]], width_m: 8.0, ..Default::default() }, 1);
        let lamp = |x: f32, y: f32, z: f32| crate::scene::Entity { position: [x, y, z], scale: [0.4, 2.0, 0.4], ..Default::default() };
        assert!(lanes.blocked_by(&lamp(150.0, 11.0, 3.0), 0));
        assert!(!lanes.blocked_by(&lamp(150.0, 11.0, 3.0), 1), "its own street");
        assert!(!lanes.blocked_by(&lamp(150.0, 11.0, 4.6), 0), "on the pavement");
        assert!(!lanes.blocked_by(&lamp(150.0, 3.0, 3.0), 0), "under a bridge");
    }
}

/// The towns that stand in the world, and the ground of its cities' districts and its sites (centre, radius).
fn built_places() -> (Vec<super::city::Older>, Vec<(Vec2, f32)>) {
    let (mut towns, mut fixed) = (vec![], vec![]);
    let cities = CITIES.lock().unwrap_or_else(|e| e.into_inner());
    for (k, s) in PLANS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(_, s)| !s.entities.is_empty() && s.network.is_none()) {
        let at = Vec2::from(s.plan.centre);
        if let Some(f) = &s.plan.facility {
            fixed.extend(f.keep_clear.first().map(|c| (Vec2::new(c[0], c[1]), c[2])));
        } else if !s.plan.buildings.is_empty() {
            let r = super::city::whole_radius(&s.plan);
            if cities.values().any(|c| c.plans.contains(k)) {
                fixed.push((at, r));
            } else {
                towns.push(super::city::Older { name: k.clone(), centre: at, radius: r, plan: Arc::new(s.plan.clone()) });
            }
        }
    }
    (towns, fixed)
}

/// The built places round a city about to be planned, for its options. Towns under its heart make way: they are named
/// (and with `clear` taken out of the world), the rest is ground the city keeps off.
fn older_places(e: &mut Engine, prof: &super::Profile, reqs: &[super::city::DistrictReq], opt: &mut super::city::CityOptions, clear: bool) -> Result<Vec<String>, String> {
    use super::city;
    let (mut towns, fixed) = built_places();
    opt.taken = fixed.iter().copied().chain(towns.iter().map(|t| (t.centre, t.radius))).collect();
    let heart = city::heart(&EngineGround(e), prof, reqs, opt)?;
    let under = |t: &city::Older| heart.is_some_and(|(c, r)| c.distance(t.centre) < r + t.radius);
    let gone: Vec<String> = towns.iter().filter(|t| under(t)).map(|t| t.name.clone()).collect();
    if clear {
        for n in &gone {
            clear_settlement(e, &json!({"name": n}))?;
        }
    }
    towns.retain(|t| !gone.contains(&t.name));
    opt.taken = fixed.into_iter().chain(towns.iter().map(|t| (t.centre, t.radius))).collect();
    opt.older = towns;
    Ok(gone)
}

/// Take out every highway network that comes within `near` of `c`; returns their names and what they were planned with.
fn take_up_highways(e: &mut Engine, c: Vec2, near: f32) -> Vec<(String, Value)> {
    let nets: Vec<(String, Value)> = PLANS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|(_, s)| !s.stamps.is_empty() && s.network.as_ref().is_some_and(|n| n.ways.iter().flat_map(|w| &w.points).any(|p| Vec2::new(p[0], p[2]).distance(c) < near)))
        .map(|(k, s)| (k.clone(), s.params.clone()))
        .collect();
    let (rails, mut nets): (Vec<_>, Vec<_>) = nets.into_iter().partition(|(k, _)| with_network(k, |n| n.rail.is_some()) == Some(true));
    for (k, _) in &nets {
        forget(e, k);
    }
    // (the railways last: they are laid over the roads)
    for (k, params) in rails {
        super::railways::agent::take_up(e, &k);
        nets.push((k, params));
    }
    nets
}

/// Lay the highways again that `take_up_highways` took out, without the places that are `gone` and with the city.
fn relay_highways(e: &mut Engine, nets: &[(String, Value)], gone: &[String], city: &str) -> Vec<Value> {
    let mut out = vec![];
    for (k, params) in nets {
        let mut q = params.clone();
        q["name"] = json!(k);
        q["build"] = json!(true);
        if let Some(a) = q.get_mut("places").and_then(|v| v.as_array_mut()) {
            a.retain(|v| !v.as_str().is_some_and(|n| gone.iter().any(|g| g == n)));
            if plans_of(city).iter().any(|n| with_plan(n, |_| ()).is_some()) && !a.iter().any(|v| v == city) {
                a.push(json!(city));
            }
        }
        if super::railways::agent::is_railway(&q) {
            out.push(match super::railways::agent::plan_railways(e, &q) {
                Ok(v) => json!({"name": k, "railway": v["length_km"], "stations": v["stations"]}),
                Err(x) => json!({"name": k, "error": x}),
            });
            continue;
        }
        out.push(match super::highways::agent::plan_highways(e, &q) {
            Ok(v) => json!({"name": k, "network": v["network"], "lanes": v["lanes"]}),
            Err(x) => json!({"name": k, "error": x}),
        });
    }
    out
}

/// What stands or runs where it must not (`clash`) among the plans that `of` picks.
fn clashes(of: impl Fn(&str) -> bool, built: bool) -> Vec<super::clash::Clash> {
    clashes_among(&PLANS.lock().unwrap_or_else(|e| e.into_inner()), of, built)
}

fn clashes_among(plans: &BTreeMap<String, Arc<Stored>>, of: impl Fn(&str) -> bool, built: bool) -> Vec<super::clash::Clash> {
    let mut list: Vec<(&str, SettlementPlan)> = vec![];
    for (k, s) in plans.iter().filter(|(_, s)| !built || !s.entities.is_empty()) {
        match &s.network {
            // (highways as plain roads, ends and all)
            // (what runs on rails goes over or under the roads)
            Some(n) if n.rail.is_some() => {}
            Some(n) => list.push((k, SettlementPlan { roads: n.ways.iter().map(|w| w.as_road()).collect(), ..SettlementPlan::empty() })),
            None => list.push((k, s.plan.clone())),
        }
    }
    let refs: Vec<(&str, &SettlementPlan)> = list.iter().map(|(k, p)| (*k, p)).collect();
    let mut found = super::clash::find(&refs);
    found.retain(|c| c.plans.iter().any(|p| of(p)));
    found
}

/// Remove a city: every district plan, the arterials, their entities, clearings and felled trees.
pub fn clear_city(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("city");
    // (one lock at a time: the guard of a `lock().remove()` lives to the end of the statement)
    let rec = CITIES.lock().unwrap_or_else(|e| e.into_inner()).remove(name);
    let rec = rec.ok_or_else(|| {
        let names: Vec<String> = CITIES.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect();
        format!("no city named '{name}'; cities: [{}]", names.join(", "))
    })?;
    let (mut n, mut c, mut t) = (0, 0, 0);
    for k in &rec.plans {
        if super::site_tools::is_site(k) {
            super::site_tools::clear_site(e, &json!({"site": k}))?;
            continue;
        }
        let st = PLANS.lock().unwrap_or_else(|e| e.into_inner()).remove(k);
        if let Some(st) = st {
            let (a, b, d) = unbuild(e, &st);
            n += a;
            c += b;
            t += d;
        }
    }
    bump();
    Ok(json!({"name": name, "removed_plans": rec.plans.len(), "removed_entities": n, "removed_clearings": c, "restored_trees": t}))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The land as the roads of finished plans know it.
    struct AlongRoads(HashMap<(i32, i32), Vec<(Vec2, f32, f32)>>);

    impl AlongRoads {
        fn cell(p: Vec2) -> (i32, i32) {
            ((p.x / 32.0).floor() as i32, (p.y / 32.0).floor() as i32)
        }
    }

    impl Ground for AlongRoads {
        fn height(&self, x: f32, z: f32) -> f32 {
            self.height_water(x, z).0
        }
        fn water_level(&self) -> f32 {
            40.0
        }
        fn height_water(&self, x: f32, z: f32) -> (f32, f32) {
            let p = Vec2::new(x, z);
            let (i, j) = Self::cell(p);
            let near = (i - 1..=i + 1).flat_map(|i| (j - 1..=j + 1).map(move |j| (i, j))).filter_map(|c| self.0.get(&c)).flatten();
            near.min_by(|a, b| a.0.distance_squared(p).total_cmp(&b.0.distance_squared(p))).map_or((50.0, 40.0), |q| (q.1, q.2))
        }
    }

    /// The road faults of a world that has been built, and those left once its plans are fitted to each other anew.
    /// AUTBOT_PLANS: a file with the `plans.plans` of a saved scene.
    #[test]
    #[ignore = "needs a saved world"]
    fn road_faults_of_a_saved_world() {
        let text = std::fs::read(std::env::var("AUTBOT_PLANS").expect("AUTBOT_PLANS")).unwrap();
        let mut plans: BTreeMap<String, Arc<Stored>> = serde_json::from_slice(&text).unwrap();
        let mut ground = AlongRoads(HashMap::new());
        for r in plans.values().flat_map(|s| &s.plan.roads) {
            for ((p, h), w) in r.xz().into_iter().zip(&r.ground).zip(&r.water) {
                ground.0.entry(AlongRoads::cell(p)).or_default().push((p, *h, *w));
            }
        }
        let report = |plans: &BTreeMap<String, Arc<Stored>>| {
            for c in clashes_among(plans, |_| true, false) {
                println!("{} {:.0} m at {:?}: {}", c.kind, c.length_m, c.pos.map(|v| v.round()), c.what);
            }
            let mut inputs = vec![];
            let mut cfg = crate::roadnet::tools::config_for_era("modern");
            for (name, s) in plans {
                match &s.network {
                    Some(n) if n.rail.is_some() => {}
                    Some(n) => inputs.extend(super::super::highways::agent::inputs_of(n, name, "modern", 2020)),
                    None => {
                        let (r, _, c) = crate::roadnet::tools::from_settlement(&s.plan, name);
                        cfg.allow(&c);
                        inputs.extend(r);
                    }
                }
            }
            let net = crate::roadnet::RoadNetwork::from_inputs(&inputs, cfg, &|x, z| ground.height(x, z)).0;
            let c = net.check();
            println!("lanes {} largest {} errors {} open ends {} width steps {} bad connectors {}", c.lanes, c.largest_component, c.errors.len(), c.open_ends, c.width_steps, c.bad_connectors);
            c.errors.iter().chain(&c.warnings).for_each(|w| println!("  {w}"));
            println!("pavements in one piece: {:?}", net.walk_graph().pieces().iter().map(|(n, p)| (*n, p.x as i32, p.z as i32)).collect::<Vec<_>>());
        };
        // (AUTBOT_FITTED: write the plans fitted anew to this file, and leave out the report on the old ones)
        let to = std::env::var("AUTBOT_FITTED").ok();
        if to.is_none() {
            println!("---- as built");
            report(&plans);
        }
        let mut all: Vec<(String, Arc<Stored>)> = std::mem::take(&mut plans).into_iter().collect();
        let j = join_roads(&all, &ground);
        for ((r, (k, i)), c) in j.own.into_iter().zip(j.index).zip(j.changed) {
            let old = std::mem::replace(&mut Arc::make_mut(&mut all[k].1).plan.roads[i], r);
            let new = &all[k].1.plan.roads[i];
            if c && (old.points.len() != new.points.len() || (old.length_m - new.length_m).abs() > 1.0 || old.mouths.len() != new.mouths.len()) {
                println!("changed: {} {} of {}: {:.0} m, was {:.0} m; {} kerb openings, was {}", new.label, new.id, all[k].0, new.length_m, old.length_m, new.mouths.len(), old.mouths.len());
            }
        }
        for (k, i) in j.gone.into_iter().rev() {
            let r = Arc::make_mut(&mut all[k].1).plan.roads.remove(i);
            println!("gone: {} {} of {}: {:.0} m", r.label, r.id, all[k].0, r.length_m);
        }
        println!("---- fitted anew");
        let plans = all.into_iter().collect();
        if let Some(to) = to {
            std::fs::write(to, serde_json::to_vec(&plans).unwrap()).unwrap();
        }
        report(&plans);
    }
}
