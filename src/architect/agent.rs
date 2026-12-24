//! Tool handlers: the architect rules as engine tools. Plans are generated on
//! the engine's own ground, kept by name so an agent can inspect, validate,
//! rebuild or clear them, and drawn into the world as simple primitives.

use super::floorplan::{plan_building as fp_plan, BuildingPlan, Input};
use super::geom::{self, Obb};
use super::junctions::Edge;
use super::roads::{CostField, Router};
use super::settlement::{generate, Options, SettlementPlan};
use super::terrain::Ground;
use super::{profile_from, validate, Library};
use crate::engine::Engine;
use crate::scene::Entity;
use glam::{Vec2, Vec3};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Most entities a build may bring the world to: the world's own limit (a memory one; the renderer draws what is
/// big enough on screen within `entity_budget`, so a big town no longer loses its far half).
const ENTITY_LIMIT: usize = crate::script::MAX_SCRIPT_ENTITIES;

struct EngineGround<'a>(&'a Engine);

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

#[derive(Clone)]
struct Stored {
    plan: SettlementPlan,
    params: Value,
    entities: Vec<u32>,
    /// terrain edits (road beds and vegetation clearings) made when it was built
    stamps: Vec<crate::engine::StampDef>,
    /// trees removed along roads and on outlying sites
    trees: Vec<crate::destruction::ChangeKey>,
}

static PLANS: Mutex<BTreeMap<String, Arc<Stored>>> = Mutex::new(BTreeMap::new());
/// Bumped whenever a plan is stored or removed (the distance tiers re-index on change).
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Cities: name -> the plan names of its districts (and arterials) and its summary.
static CITIES: Mutex<BTreeMap<String, Arc<CityRecord>>> = Mutex::new(BTreeMap::new());

struct CityRecord {
    plans: Vec<String>,
    summary: Value,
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
        out.extend(st.plan.buildings.iter().filter(|b| Vec2::from(b.door).distance(p) <= r).map(|b| (k.clone(), b.clone())));
    }
    out
}

/// The entities each stored plan spawned.
pub(super) fn plan_entities() -> Vec<(String, Vec<u32>)> {
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(_, s)| !s.entities.is_empty()).map(|(k, s)| (k.clone(), s.entities.clone())).collect()
}

/// What a plan's entity broke into belongs to the plan too (src/breakables): clearing it takes them away.
pub fn adopt_entities(of: u32, ids: &[u32]) {
    for s in PLANS.lock().unwrap().values_mut() {
        if s.entities.contains(&of) {
            std::sync::Arc::make_mut(s).entities.extend(ids);
        }
    }
}

/// Draw a stored building's furnished interior inside its shell (the near distance tier). Returns the new ids.
pub(super) fn spawn_interior(e: &mut Engine, plan: &str, b: &super::settlement::Site) -> Result<Vec<u32>, String> {
    let params = PLANS.lock().unwrap_or_else(|e| e.into_inner()).get(plan).map(|s| s.params.clone()).ok_or("no such plan")?;
    let (prof, _) = profile_from(&params);
    let rs = Library::get().resolve(&prof)?;
    let fp = fp_plan(&rs, &Input { building: b.building.clone(), width: Some(b.size[0]), depth: Some(b.size[1]), floors: Some(b.floors), tier: b.tier.clone(), seed: b.seed })?;
    let left = budget(e, 1500);
    if left < 50 {
        return Err("entity budget full".into());
    }
    let body = body_name(e);
    let mut pt = Painter { e, tags: vec!["architect".into(), "lod_transient".into(), "interior".into(), format!("interior:{plan}:{}", b.id)], body, left, ids: vec![], skipped: BTreeMap::new(), meshes: vec![], region: b.region.clone(), era: b.era.clone(), interior: String::new(), shell: false };
    // the plan's own footprint, centred on the building's
    let o = Obb { c: b.obb.c, half: Vec2::new(fp.width * 0.5, fp.depth * 0.5), angle: b.obb.angle };
    draw_interior(&mut pt, &fp, o, b.floor_y, true);
    let meshes = std::mem::take(&mut pt.meshes);
    let ids = std::mem::take(&mut pt.ids);
    e.add_generated_meshes(&meshes);
    Ok(ids)
}

fn body_name(e: &Engine) -> String {
    if e.frame_body == e.cosmos.home { String::new() } else { e.cosmos.bodies[e.frame_body].def.name.clone() }
}

fn fnum(p: &Value, k: &str) -> Option<f32> {
    p.get(k).and_then(|v| v.as_f64()).map(|v| v as f32)
}

fn player_xz(e: &Engine) -> Vec2 {
    let p = e.player_local();
    Vec2::new(p.x as f32, p.z as f32)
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
        "region": "cultural region (country words map onto these)",
        "wealth": "poor | working | middle | affluent | elite: the overall wealth of the place (its mix of rich and poor households follows)",
        "settlement": "farmstead .. metropolis, suburb, informal_settlement, fortress, monastic",
        "population": "people; sets size, services and which civic buildings and landmarks appear",
        "seed": "variation",
        "rules": "overrides of any rule field",
    });
    Ok(c)
}

pub fn describe_rules(_e: &mut Engine, p: &Value) -> Result<Value, String> {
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
        district: String::new(),
    };
    let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("settlement").to_string();
    let plan = {
        let g = EngineGround(e);
        generate(&g, &rs, &opt)
    };
    let report = {
        let g = EngineGround(e);
        validate::settlement(&plan, &rs, &g)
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
        (stamps, trees) = prepare_ground(e, &plan, p.get("clear_vegetation").and_then(|v| v.as_bool()).unwrap_or(true))?;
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
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).insert(name, Arc::new(Stored { plan, params: p.clone(), entities: ids, stamps, trees }));
    bump();
    Ok(out)
}

fn summary(plan: &SettlementPlan) -> Value {
    let mut by_type: BTreeMap<String, u32> = BTreeMap::new();
    for b in &plan.buildings {
        *by_type.entry(b.building.clone()).or_default() += 1;
    }
    let landmarks: Vec<Value> = plan.buildings.iter().filter(|b| b.landmark || b.category != "residential" && b.category != "commercial" && b.category != "agricultural").map(|b| json!({"id": b.id, "building": b.building, "label": b.label, "centre": b.centre, "size": b.size, "height_m": geom::r2(b.height_m), "landmark": b.landmark})).collect();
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
    let (prof, _) = profile_from(&st.params);
    let rs = Library::get().resolve(&prof)?;
    let g = EngineGround(e);
    let rep = validate::settlement(&st.plan, &rs, &g);
    let mut out = report_json(&rep);
    // optionally check the floor plans of some of its buildings
    if let Some(n) = p.get("interiors").and_then(|v| v.as_u64()) {
        let mut res = vec![];
        for b in st.plan.buildings.iter().take(n as usize) {
            let r = fp_plan(&rs, &Input { building: b.building.clone(), width: Some(b.size[0]), depth: Some(b.size[1]), floors: Some(b.floors), tier: b.tier.clone(), seed: b.seed });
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
    let st = PLANS.lock().unwrap_or_else(|e| e.into_inner()).remove(name).ok_or_else(|| format!("no plan named '{name}'"))?;
    bump();
    let (n, c, t) = unbuild(e, &st);
    Ok(json!({"name": name, "removed_entities": n, "removed_clearings": c, "restored_trees": t}))
}

/// Take a built plan out of the world: its entities, clearings and felled trees.
fn unbuild(e: &mut Engine, st: &Stored) -> (usize, usize, usize) {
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

/// Terrain edits kept free for the player and other tools. (Since the spatial edit grid the cap is 65,536 and no
/// longer rations towns; this only matters for a world filled near that cap.)
const STAMP_RESERVE: usize = 32;
/// Most terrain edits one settlement spends on clearing its fields. Not a shortage any more: big field clearings
/// cost every query near them, and fields beyond the biggest ten lose their trees one by one just as well, so
/// towns are built as they always were.
const FIELD_STAMPS: usize = 10;

/// Make room for a settlement: one vegetation clearing over the built-up area, clearings over
/// groups of fields, and trees taken out along roads and on outlying sites.
fn prepare_ground(e: &mut Engine, plan: &SettlementPlan, clear_veg: bool) -> Result<(Vec<crate::engine::StampDef>, Vec<crate::destruction::ChangeKey>), String> {
    let mut edits = road_edits(&plan.roads, &body_name(e), &EngineGround(e));
    if edits.len() + e.stamps.len() > Engine::MAX_TERRAIN_EDITS {
        return Err(format!("grading needs {} terrain edits, only {} available", edits.len(), Engine::MAX_TERRAIN_EDITS.saturating_sub(e.stamps.len())));
    }
    let mut circles = vec![];
    if clear_veg {
        let room = Engine::MAX_TERRAIN_EDITS.saturating_sub(edits.len() + e.stamps.len() + STAMP_RESERVE);
        circles = clearings(e, plan, &mut edits, room);
    }
    if !edits.is_empty() {
        e.stamps.extend(edits.iter().cloned());
        e.compile_stamps();
    }
    let trees = if circles.is_empty() { vec![] } else { crate::destruction::remove_trees_near(e, &circles, "construction") };
    Ok((edits, trees))
}

fn clearings(e: &Engine, plan: &SettlementPlan, stamps: &mut Vec<crate::engine::StampDef>, mut room: usize) -> Vec<(f32,f32,f32)> {
    use crate::engine::StampDef;
    let body = body_name(e);
    let mut circles: Vec<(f32, f32, f32)> = vec![];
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
    // the biggest field groups get clearings, but no more than FIELD_STAMPS, so the next town still has
    // edits for its own built-up area; the rest lose their trees one by one
    let mut field_room = room.min(FIELD_STAMPS);
    for (c, r) in groups {
        if field_room > 0 {
            field_room -= 1;
            stamps.push(StampDef { road_end: None, x: c.x, z: c.y, radius: r + 3.0, height: 0.0, kind: 2.0, falloff: 8.0, body: body.clone() });
            clear.push((c, r + 3.0));
        } else {
            circles.push((c.x, c.y, r + 2.0));
        }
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

/// Read a stored settlement plan (the road network builds from its roads and car parks).
pub fn with_plan<R>(name: &str, f: impl FnOnce(&SettlementPlan) -> R) -> Option<R> {
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).get(name).map(|st| f(&st.plan))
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
            if let Some(id) = p.get("building").and_then(|v| v.as_u64()) {
                v = st.plan.buildings.iter().find(|b| b.id as u64 == id).map(|b| serde_json::to_value(b).unwrap_or_default()).ok_or(format!("no building {id} in '{n}'"))?;
            }
            Ok(v)
        }
    }
}

fn remove_ids(e: &mut Engine, ids: &[u32]) -> usize {
    let set: std::collections::HashSet<u32> = ids.iter().copied().collect();
    let mut c = e.scripts.ctx.borrow_mut();
    let before = c.entities.len();
    // (a plan made in another world lists ids that may be something else here)
    let ours = |x: &crate::scene::Entity| x.tags.iter().any(|t| t == "architect");
    c.entities.retain(|x| !set.contains(&x.id) || !ours(x));
    let n = before - c.entities.len();
    drop(c);
    // and the parts kept in the world store, far from the camera
    n + crate::world::remove_ids_if(e, &set, ours)
}

// ------------------------------------------------------------------ drawing

struct Painter<'a> {
    e: &'a mut Engine,
    tags: Vec<String>,
    body: String,
    left: usize,
    ids: Vec<u32>,
    skipped: BTreeMap<String, u32>,
    /// building-kit meshes made for this build, uploaded together at the end
    meshes: Vec<(String, crate::treegen::Mesh)>,
    region: String,
    era: String,
    /// Non-empty: parts drawn are this building's interior (world streaming keeps them in the interior layer,
    /// live only near the building) unless `shell` is set.
    interior: String,
    /// Drawing the outside of the building (exterior walls, their windows, the roof): seen from afar, so not interior.
    shell: bool,
}

impl Painter<'_> {
    #[allow(clippy::too_many_arguments)]
    fn put(&mut self, what: &str, mesh: &str, pos: Vec3, rot: [f32; 3], scale: Vec3, color: [f32; 3], emissive: f32, collider: bool, data: Value) -> bool {
        if self.left == 0 {
            *self.skipped.entry(what.into()).or_default() += 1;
            return false;
        }
        self.left -= 1;
        // rule colours are written as people pick them (sRGB); entity colours are linear
        let color = color.map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
        let mut tags = self.tags.clone();
        tags.push(what.into());
        let interior = if self.shell { String::new() } else { self.interior.clone() };
        let id = self.e.spawn_entity(Entity { mesh: mesh.into(), position: pos.into(), rotation: rot, scale: scale.into(), color, emissive, tags, data, collider, body: self.body.clone(), interior, ..Default::default() });
        self.ids.push(id);
        true
    }

    /// Make (once) and place a kit mesh. `pos` is the entity position, `scale` its size.
    #[allow(clippy::too_many_arguments)]
    fn put_kit(&mut self, what: &str, name: String, make: impl FnOnce() -> crate::treegen::Mesh, pos: Vec3, rot: [f32; 3], scale: Vec3, color: [f32; 3], collider: bool, data: Value) -> bool {
        if self.left == 0 {
            *self.skipped.entry(what.into()).or_default() += 1;
            return false;
        }
        if !self.e.renderer.ent_meshes.contains_key(&name) && !self.meshes.iter().any(|(n, _)| *n == name) {
            let m = make();
            if m.indices.is_empty() {
                return false;
            }
            self.meshes.push((name.clone(), m));
        }
        self.put(what, &name, pos, rot, scale, color, 0.0, collider, data)
    }

    /// Exact local coordinates of site points in the frame of an entity standing at `origin`: the site
    /// frame curves with the planet, an entity's frame is flat, so long meshes (roads) need this.
    fn local_frame(&self, origin: Vec3) -> impl Fn(Vec3) -> Vec3 + use<> {
        let site = self.e.sites[self.e.frame_body];
        let o = site.to_body(origin.as_dvec3());
        let (ex, eu, ez) = site.axes_at(o);
        move |p: Vec3| {
            let d = site.to_body(p.as_dvec3()) - o;
            Vec3::new(d.dot(ex) as f32, d.dot(eu) as f32, d.dot(ez) as f32)
        }
    }

    /// A box from a to b (centreline), width w and thickness t, its top following the line.
    fn beam(&mut self, what: &str, a: Vec3, b: Vec3, w: f32, t: f32, color: [f32; 3], collider: bool) {
        let d = b - a;
        let flat = Vec2::new(d.x, d.z);
        let len = flat.length();
        if len < 0.05 && d.y.abs() < 0.05 {
            return;
        }
        let yaw = geom::seg_angle(flat).to_degrees();
        let pitch = -(d.y.atan2(len.max(1e-4))).to_degrees();
        let c = (a + b) * 0.5 - Vec3::Y * t * 0.5;
        self.put(what, "cube", c, [yaw, pitch, 0.0], Vec3::new(w, t, (len * len + d.y * d.y).sqrt() + 0.05), color, 0.0, collider, Value::Null);
    }
}

fn budget(e: &Engine, want: usize) -> usize {
    let n = e.scripts.ctx.borrow().entities.len();
    want.min(ENTITY_LIMIT.saturating_sub(n + 32))
}

/// `field_planes`: draw each field as a flat coloured plane (a diagram look). Off by default: a flat untextured
/// card over rolling ground read as a yellow sheet with a floating edge, so fields are open cleared ground instead.
fn build_settlement(e: &mut Engine, plan: &SettlementPlan, name: &str, max: usize, field_planes: bool) -> (Vec<u32>, BTreeMap<String, u32>) {
    let left = budget(e, max);
    let body = body_name(e);
    // a plan without buildings (one road) carries its era and region in its stats
    let from_stats = |k: &str| plan.stats.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let region = plan.buildings.first().map(|b| b.region.clone()).unwrap_or_else(|| from_stats("region"));
    let era = plan.buildings.first().map(|b| b.era.clone()).unwrap_or_else(|| from_stats("era"));
    let mut pt = Painter { e, tags: vec!["architect".into(), format!("settlement:{name}")], body, left, ids: vec![], skipped: BTreeMap::new(), meshes: vec![], region, era, interior: String::new(), shell: false };
    for r in &plan.roads {
        draw_road(&mut pt, r);
    }
    // squares: paving draped on the ground
    for s in &plan.squares {
        let surface = plan.roads.iter().find(|r| r.class != "path" && r.class != "lane").map(|r| r.surface.clone()).unwrap_or_else(|| "stone_paving".into());
        let surface = if surface == "asphalt" { "stone_paving".to_string() } else { surface };
        draw_patch(&mut pt, "square", Vec2::from(s.centre), Vec2::from(s.size), s.angle_deg, &surface);
    }
    // walls and towers
    for w in &plan.walls {
        let wall_stuff = match w.kind.as_str() {
            k if k.contains("palisade") || k.contains("timber") => "timber".to_string(),
            k if k.contains("mud") || k.contains("earth") => "mud".to_string(),
            k if k.contains("brick") => "brick".to_string(),
            _ => "stone".to_string(),
        };
        let pts: Vec<Vec2> = w.points.iter().map(|q| Vec2::from(*q)).collect();
        let closed: Vec<Vec2> = pts.iter().copied().chain(pts.first().copied()).collect();
        let gates: Vec<Vec2> = w.gates.iter().map(|g| Vec2::from(*g)).collect();
        for s in closed.windows(2) {
            let len = s[0].distance(s[1]);
            let n = (len / 20.0).ceil().max(1.0) as usize;
            for i in 0..n {
                let a = s[0].lerp(s[1], i as f32 / n as f32);
                let b = s[0].lerp(s[1], (i + 1) as f32 / n as f32);
                let mid = (a + b) * 0.5;
                if gates.iter().any(|g| g.distance(mid) < 8.0) {
                    continue;
                }
                // the foot at the lower end, the top level; pieces overlap a little at the joints
                let ya = pt.e.ground(a.x, a.y).min(pt.e.ground(b.x, b.y)).min(pt.e.ground(mid.x, mid.y));
                let yb = pt.e.ground(a.x, a.y).max(pt.e.ground(b.x, b.y)).max(pt.e.ground(mid.x, mid.y));
                let spec = super::kit::WallSpec { kind: "wall".into(), len: ((a.distance(b) + w.thickness_m) * 2.0).round() / 2.0, height: ((w.height_m + yb - ya) * 2.0).round() / 2.0, thick: w.thickness_m, material: wall_stuff.clone(), roof: false, seed: 0 };
                let size = spec.size();
                let yaw = geom::seg_angle(b - a).to_degrees();
                let data = json!({"kit": {"w": spec}});
                let sp = spec.clone();
                pt.put_kit("wall", spec.key(), move || super::kit::wall_piece(&sp), Vec3::new(mid.x, ya + size.y * 0.5 - 1.0, mid.y), [yaw, 0.0, 0.0], size, [1.0; 3], true, data);
            }
        }
        for t in &w.towers {
            let y = pt.e.ground(t[0], t[1]);
            let spec = super::kit::WallSpec { kind: "tower".into(), len: (w.thickness_m * 3.0).max(5.0), height: w.height_m + 4.0, thick: w.thickness_m, material: wall_stuff.clone(), roof: true, seed: 0 };
            let size = spec.size();
            let data = json!({"kit": {"w": spec}});
            let sp = spec.clone();
            pt.put_kit("tower", spec.key(), move || super::kit::wall_piece(&sp), Vec3::new(t[0], y + size.y * 0.5 - 1.5, t[1]), [0.0; 3], size, [1.0; 3], true, data);
        }
    }
    // buildings: landmarks first so they survive a tight budget
    let mut order: Vec<&super::settlement::Site> = plan.buildings.iter().collect();
    order.sort_by_key(|b| (!b.landmark, b.category == "residential"));
    for b in order {
        draw_site(&mut pt, b);
    }
    let footprints: Vec<Obb> = plan.buildings.iter().map(|b| b.obb).collect();
    for f in &plan.features {
        draw_feature(&mut pt, f, &footprints);
    }
    let meshes = std::mem::take(&mut pt.meshes);
    pt.e.add_generated_meshes(&meshes);
    if !field_planes {
        for (i, f) in plan.fields.iter().enumerate() {
            draw_field(&mut pt, f, i);
        }
    }
    for f in plan.fields.iter().filter(|_| field_planes) {
        let c = Vec2::from(f.centre);
        let col = match f.kind.as_str() {
            "paddy" | "rice" => [0.42, 0.6, 0.35],
            "vineyard" | "orchard" => [0.35, 0.45, 0.25],
            "pasture" | "meadow" => [0.45, 0.58, 0.3],
            _ => [0.62, 0.55, 0.32],
        };
        // tilted to the best plane through the ground under it, so it neither floats nor sinks
        let a = f.angle_deg.to_radians();
        let (ax, az) = (Vec2::new(a.cos(), -a.sin()), Vec2::new(a.sin(), a.cos()));
        let (hw, hd) = (f.size[0] * 0.5, f.size[1] * 0.5);
        let h = |p: Vec2| pt.e.ground(p.x, p.y);
        let (hx0, hx1, hz0, hz1, h0) = (h(c - ax * hw), h(c + ax * hw), h(c - az * hd), h(c + az * hd), h(c));
        let gx = (hx1 - hx0) / (2.0 * hw).max(0.1);
        let gz = (hz1 - hz0) / (2.0 * hd).max(0.1);
        let y = (hx0 + hx1 + hz0 + hz1 + 2.0 * h0) / 6.0 + 0.1;
        let rot = [f.angle_deg, -gz.atan().to_degrees(), gx.atan().to_degrees()];
        pt.put("field", "plane", Vec3::new(c.x, y, c.y), rot, Vec3::new(f.size[0], 1.0, f.size[1]), col, 0.0, false, json!({"kind": f.kind}));
    }
    (pt.ids, pt.skipped)
}

/// The kit description of a planned building.
pub fn kit_spec(b: &super::settlement::Site) -> super::kit::KitSpec {
    let body_top = b.floor_y + b.floors as f32 * b.floor_height_m;
    let roof_h = (b.floor_y + b.height_m - body_top).max(0.0);
    let q = |x: f32, s: f32| (x / s).ceil() * s;
    super::kit::KitSpec {
        form: b.form.clone(),
        category: b.category.clone(),
        building: b.building.clone(),
        era: b.era.clone(),
        region: b.region.clone(),
        tier: b.tier.clone(),
        wall: b.wall_material.clone(),
        roof_mat: b.roof_material.clone(),
        roof: b.roof.clone(),
        w: b.size[0],
        d: b.size[1],
        floors: b.floors.max(1),
        floor_h: b.floor_height_m,
        roof_h: (roof_h * 10.0).round() / 10.0,
        // from the ground floor down to below the lowest ground under the footprint
        plinth: q(b.floor_y - b.ground_min + 0.6, 0.25),
        roof_color: b.roof_color,
        landmark: b.landmark,
        party_wall: b.party_wall,
        stilts: b.stilts,
        seed: b.seed,
        params: b.form_params.iter().map(|(k, v)| (k.clone(), *v)).collect(),
        door_drop: 0.0,
    }
}

fn draw_site(pt: &mut Painter, b: &super::settlement::Site) {
    if matches!(b.form.as_str(), "park" | "pitch" | "construction_site" | "rail_yard") {
        draw_open_site(pt, b);
        return;
    }
    if !matches!(b.form.as_str(), "airfield" | "airport" | "vertiport" | "parking" | "fountain" | "stepwell") {
        let mut spec = kit_spec(b);
        // ground in front of the door (stairs lead down to it), to 0.1 m so similar houses share meshes
        let out = b.obb.to_world(Vec2::new(0.0, -b.obb.half.y - 1.0));
        spec.door_drop = ((b.floor_y - pt.e.ground(out.x, out.y)) * 10.0).round() / 10.0;
        let (size, cy) = super::kit::building_box(&spec);
        let what = if b.landmark { "landmark" } else { "building" };
        let data = json!({"building": b.building, "label": b.label, "site": b.id, "tier": b.tier, "floors": b.floors, "kit": {"b": spec}});
        let pos = Vec3::new(b.obb.c.x, b.floor_y + cy, b.obb.c.y);
        let name = spec.key();
        let sp = spec.clone();
        pt.put_kit(what, name, move || super::kit::building_unit(&sp), pos, [b.angle_deg, 0.0, 0.0], size, b.color, true, data);
        if b.form == "marina" {
            draw_marina(pt, b);
        }
        return;
    }
    let o: Obb = b.obb;
    let c = o.c;
    let (w, d) = (b.size[0], b.size[1]);
    let yaw = b.angle_deg;
    let base = b.ground_min - 0.6;
    let body_top = b.floor_y + b.floors as f32 * b.floor_height_m;
    let roof_h = (b.floor_y + b.height_m - body_top).max(0.0);
    let data = json!({"building": b.building, "label": b.label, "site": b.id, "tier": b.tier, "floors": b.floors});
    let what = if b.landmark { "landmark" } else { "building" };
    let fp = |k: &str, dflt: f32| b.form_params.get(k).copied().unwrap_or(dflt);
    let solid = |pt: &mut Painter, pos: Vec3, scale: Vec3, color: [f32; 3], mesh: &str| {
        pt.put(what, mesh, pos, [yaw, 0.0, 0.0], scale, color, 0.0, true, data.clone());
    };
    let at = |lx: f32, lz: f32| o.to_world(Vec2::new(lx, lz));
    match b.form.as_str() {
        "round" | "lighthouse" | "windmill" | "mill" | "capsule" | "cylinder_frame" => {
            let h = body_top - base;
            solid(pt, Vec3::new(c.x, base + h * 0.5, c.y), Vec3::new(w, h, d.min(w)), b.color, "cylinder");
            if b.roof != "flat" && b.roof != "none" {
                solid(pt, Vec3::new(c.x, body_top + roof_h.max(w * 0.4) * 0.5, c.y), Vec3::new(w * 1.1, roof_h.max(w * 0.4), d.min(w) * 1.1), b.roof_color, "cone");
            }
            if b.form == "windmill" {
                let hub = Vec3::new(c.x, body_top + 1.0, c.y);
                let face = o.to_world(Vec2::new(0.0, -w * 0.6)) - c;
                let p = Vec3::new(face.x, 0.0, face.y) + hub;
                pt.put(what, "cube", p, [yaw, 0.0, 45.0], Vec3::new(w * 2.2, 0.5, 0.3), [0.4, 0.3, 0.2], 0.0, false, data.clone());
                pt.put(what, "cube", p, [yaw, 0.0, -45.0], Vec3::new(w * 2.2, 0.5, 0.3), [0.4, 0.3, 0.2], 0.0, false, data.clone());
            }
        }
        "stadium" | "arena" | "bowl" | "half_bowl" | "racetrack" | "enclosure" | "theatre" => {
            // a ring of stands round an open field
            let h = (body_top - b.floor_y).max(6.0);
            let ring = fp("stand_depth_m", (w.min(d) * 0.16).max(6.0));
            let field_col = if b.form == "racetrack" { [0.3, 0.3, 0.32] } else { [0.3, 0.55, 0.28] };
            solid(pt, Vec3::new(c.x, b.floor_y - 0.2, c.y), Vec3::new(w, 0.5, d), field_col, "cube");
            for (lx, lz, sw, sd) in [(0.0, -(d - ring) * 0.5, w, ring), (0.0, (d - ring) * 0.5, w, ring), (-(w - ring) * 0.5, 0.0, ring, d - 2.0 * ring), ((w - ring) * 0.5, 0.0, ring, d - 2.0 * ring)] {
                if b.form == "half_bowl" && lz > 0.0 {
                    continue;
                }
                let q = at(lx, lz);
                solid(pt, Vec3::new(q.x, base + (b.floor_y + h - base) * 0.5, q.y), Vec3::new(sw, b.floor_y + h - base, sd), b.color, "cube");
            }
        }
        "dome" | "domes" | "geodesic_dome" | "domed_church" | "mosque" | "sahel_mosque" | "torus_hall" | "shells" => {
            let h = body_top - base;
            solid(pt, Vec3::new(c.x, base + h * 0.5, c.y), Vec3::new(w, h, d), b.color, "cube");
            let r = w.min(d) * 0.8;
            solid(pt, Vec3::new(c.x, body_top, c.y), Vec3::new(r, r * 0.9, r), b.roof_color, "sphere");
            if b.form == "mosque" || b.form == "sahel_mosque" {
                let q = at(w * 0.5 - 2.0, -d * 0.5 + 2.0);
                let mh = fp("minaret_m", (body_top - base) * 2.2);
                solid(pt, Vec3::new(q.x, base + mh * 0.5, q.y), Vec3::new(3.0, mh, 3.0), b.color, "cylinder");
            }
        }
        "church" | "cathedral" | "temple" | "clock_tower" | "gatehouse" | "castle" | "palace" => {
            let h = body_top - base;
            solid(pt, Vec3::new(c.x, base + h * 0.5, c.y), Vec3::new(w, h, d), b.color, "cube");
            roof(pt, what, &data, c, yaw, w, d, body_top, b);
            // a tower at the front (a keep in the middle for castles)
            let (tl, ts) = if b.form == "castle" { (0.0, w.min(d) * 0.35) } else { (-d * 0.5 + w.min(d) * 0.2, w.min(d) * 0.4) };
            let th = fp("tower_m", (body_top - b.floor_y) * if b.form == "cathedral" { 3.0 } else { 2.0 }) + b.floor_y - base;
            let q = at(0.0, tl);
            solid(pt, Vec3::new(q.x, base + th * 0.5, q.y), Vec3::new(ts, th, ts), b.color, "cube");
            if b.form == "church" || b.form == "cathedral" {
                solid(pt, Vec3::new(q.x, base + th + ts * 0.9, q.y), Vec3::new(ts, ts * 1.8, ts), b.roof_color, "cone");
            }
        }
        "pyramid" | "stepped" | "pagoda" | "temple_east" | "shikhara" | "mound" | "terraced_green" => {
            let steps = if b.form == "pagoda" { b.floors.max(3) } else { 5 };
            let total = (b.height_m).max(6.0);
            let sh = total / steps as f32;
            for i in 0..steps {
                let f = 1.0 - i as f32 / steps as f32 * if b.form == "pagoda" { 0.45 } else { 0.85 };
                let y0 = b.floor_y + i as f32 * sh;
                let lo = if i == 0 { base } else { y0 };
                let col = if b.form == "pagoda" && i % 2 == 1 { b.roof_color } else { b.color };
                solid(pt, Vec3::new(c.x, (lo + y0 + sh) * 0.5, c.y), Vec3::new(w * f, y0 + sh - lo, d * f), col, "cube");
            }
        }
        "needle" | "tower" | "skyscraper" | "tower_block" | "green_tower" | "sculpted" | "arcology" | "tether" => {
            // a podium and a tower that steps in (setbacks) as it rises
            let h = body_top - base;
            let tiers = if h > 120.0 { 3 } else if h > 40.0 { 2 } else { 1 };
            let mut y = base;
            for i in 0..tiers {
                let f = 1.0 - i as f32 * 0.18;
                let th = if i + 1 == tiers { body_top - y } else { h / tiers as f32 };
                solid(pt, Vec3::new(c.x, y + th * 0.5, c.y), Vec3::new(w * f, th, d * f), b.color, "cube");
                y += th;
            }
            if b.form == "needle" || b.form == "tether" {
                solid(pt, Vec3::new(c.x, body_top + roof_h.max(20.0) * 0.5, c.y), Vec3::new(1.5, roof_h.max(20.0), 1.5), [0.8, 0.8, 0.82], "cylinder");
            }
        }
        "stone_circle" => {
            let n = 12;
            for i in 0..n {
                let a = i as f32 / n as f32 * std::f32::consts::TAU;
                let q = c + Vec2::new(a.cos(), a.sin()) * w * 0.45;
                let y = pt.e.ground(q.x, q.y);
                pt.put(what, "cube", Vec3::new(q.x, y + 1.8, q.y), [a.to_degrees(), 0.0, 0.0], Vec3::new(1.2, 4.0, 0.7), b.color, 0.0, true, data.clone());
            }
        }
        "airfield" | "airport" | "vertiport" | "parking" | "fountain" | "stepwell" => {
            // the runway, pads or water are features; here only the building
            let h = (body_top - base).max(1.0);
            let s = if b.form == "airport" || b.form == "airfield" { Vec3::new(w.min(120.0), h, d.min(60.0)) } else { Vec3::new(w, h, d) };
            solid(pt, Vec3::new(c.x, base + h * 0.5, c.y), s, b.color, "cube");
        }
        _ => {
            let h = body_top - base;
            solid(pt, Vec3::new(c.x, base + h * 0.5, c.y), Vec3::new(w, h, d), b.color, "cube");
            roof(pt, what, &data, c, yaw, w, d, body_top, b);
        }
    }
    if b.stilts {
        // the floor stands on posts above the flood line
        for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let q = at(sx * (w * 0.5 - 0.3), sz * (d * 0.5 - 0.3));
            let g = pt.e.ground(q.x, q.y).min(b.ground_min) - 1.0;
            pt.put(what, "cylinder", Vec3::new(q.x, (g + b.floor_y) * 0.5, q.y), [0.0; 3], Vec3::new(0.3, b.floor_y - g, 0.3), [0.35, 0.27, 0.2], 0.0, true, data.clone());
        }
    }
}

/// Pontoons out over the water in front of a marina office, with boats moored along them.
fn draw_marina(pt: &mut Painter, b: &super::settlement::Site) {
    let o = b.obb;
    let data = json!({"building": b.building, "site": b.id, "part": "pontoon"});
    let wl = pt.e.water_level();
    let yaw = b.angle_deg;
    let n = 3;
    for i in 0..n {
        let lx = (i as f32 - (n - 1) as f32 * 0.5) * (o.half.x * 2.0 / n as f32).max(8.0);
        let len = 36.0;
        // behind the building (the side away from the street), where marinas meet the water
        let q = o.to_world(Vec2::new(lx, o.half.y + 2.0 + len * 0.5));
        let y = pt.e.ground(q.x, q.y).max(wl) + 0.35;
        pt.put("pontoon", "cube", Vec3::new(q.x, y, q.y), [yaw, 0.0, 0.0], Vec3::new(2.4, 0.3, len), [0.55, 0.45, 0.35], 0.0, true, data.clone());
        for k in 0..3 {
            let side = if k % 2 == 0 { 1.0 } else { -1.0 };
            let bq = o.to_world(Vec2::new(lx + side * 3.4, o.half.y + 8.0 + k as f32 * 10.0));
            let by = pt.e.ground(bq.x, bq.y).max(wl) + 0.5;
            let hull = [[0.95, 0.95, 0.95], [0.2, 0.3, 0.55], [0.8, 0.2, 0.15]][(b.seed as usize + i + k) % 3];
            pt.put("boat", "cube", Vec3::new(bq.x, by, bq.y), [yaw, 0.0, 0.0], Vec3::new(2.6, 1.0, 8.0), hull, 0.0, false, data.clone());
            pt.put("boat", "cylinder", Vec3::new(bq.x, by + 5.0, bq.y), [0.0; 3], Vec3::new(0.15, 9.0, 0.15), [0.85, 0.85, 0.85], 0.0, false, data.clone());
        }
    }
}

/// Sites that are mostly open ground: parks, sports grounds, construction sites and rail yards.
fn draw_open_site(pt: &mut Painter, b: &super::settlement::Site) {
    let o = b.obb;
    let c = o.c;
    let (w, d) = (b.size[0], b.size[1]);
    let yaw = b.angle_deg;
    let data = json!({"building": b.building, "label": b.label, "site": b.id, "tier": b.tier, "floors": b.floors});
    let what = "building";
    let at = |lx: f32, lz: f32| o.to_world(Vec2::new(lx, lz));
    let g = |pt: &Painter, q: Vec2| pt.e.ground(q.x, q.y);
    let mut rng = geom::Rng::new(b.seed ^ 0x51DE);
    match b.form.as_str() {
        "park" => {
            draw_patch(pt, "park", c, Vec2::new(w, d), yaw, "grass");
            // paths across, a pond, trees round the edge and in clumps, benches by the paths
            draw_patch(pt, "path", c, Vec2::new(3.0, d * 0.95), yaw, "gravel");
            draw_patch(pt, "path", c, Vec2::new(w * 0.95, 3.0), yaw, "gravel");
            let pond = at(w * 0.22, d * 0.2);
            let pr = (w.min(d) * 0.14).max(6.0);
            pt.put("pond", "cylinder", Vec3::new(pond.x, g(pt, pond) + 0.06, pond.y), [0.0; 3], Vec3::new(pr * 2.0, 0.1, pr * 1.4), [0.12, 0.25, 0.32], 0.0, false, data.clone());
            let species = ["tree:oak", "tree:maple", "tree:beech", "tree:birch"];
            let n = ((w + d) / 9.0) as usize;
            for k in 0..n.min(60) {
                let t = k as f32 / n as f32 * 4.0;
                let (lx, lz) = match t as u32 {
                    0 => (-w * 0.5 + 3.0 + (w - 6.0) * t.fract(), -d * 0.5 + 3.0),
                    1 => (w * 0.5 - 3.0, -d * 0.5 + 3.0 + (d - 6.0) * t.fract()),
                    2 => (w * 0.5 - 3.0 - (w - 6.0) * t.fract(), d * 0.5 - 3.0),
                    _ => (-w * 0.5 + 3.0, d * 0.5 - 3.0 - (d - 6.0) * t.fract()),
                };
                let q = at(lx, lz);
                pt.put("tree", species[k % species.len()], Vec3::new(q.x, g(pt, q), q.y), [rng.f() * 360.0, 0.0, 0.0], Vec3::splat(0.8 + rng.f() * 0.4), [1.0; 3], 0.0, false, data.clone());
            }
            for k in 0..12 {
                let q = at((rng.f() - 0.5) * w * 0.7, (rng.f() - 0.5) * d * 0.7);
                if q.distance(pond) < pr + 3.0 || o.to_local(q).x.abs() < 4.0 || o.to_local(q).y.abs() < 4.0 {
                    continue;
                }
                pt.put("tree", species[(k + 1) % species.len()], Vec3::new(q.x, g(pt, q), q.y), [rng.f() * 360.0, 0.0, 0.0], Vec3::splat(0.9 + rng.f() * 0.4), [1.0; 3], 0.0, false, data.clone());
            }
            for k in 0..4 {
                let spec = super::kit::PropSpec { kind: "bench".into(), era: pt.era.clone(), seed: 0 };
                let (_, size, cy) = super::kit::prop_m(&spec);
                let q = at(3.2, (k as f32 - 1.5) * d * 0.2);
                let bdata = json!({"feature": "bench", "kit": {"x": spec}});
                let sp = spec.clone();
                pt.put_kit("bench", spec.key(), move || super::kit::prop_unit(&sp), Vec3::new(q.x, g(pt, q) + cy, q.y), [yaw + 90.0, 0.0, 0.0], size, [1.0; 3], true, bdata);
            }
        }
        "pitch" => {
            draw_patch(pt, "pitch", c, Vec2::new(w, d), yaw, "grass");
            let line = [0.95, 0.95, 0.95];
            let (pw, pd) = (w * 0.8, d * 0.8);
            for (lx, lz, sw, sd) in [(0.0, -pd * 0.5, pw, 0.12), (0.0, pd * 0.5, pw, 0.12), (-pw * 0.5, 0.0, 0.12, pd), (pw * 0.5, 0.0, 0.12, pd), (0.0, 0.0, pw, 0.12)] {
                let q = at(lx, lz);
                pt.put("pitch_line", "cube", Vec3::new(q.x, g(pt, q) + 0.04, q.y), [yaw, 0.0, 0.0], Vec3::new(sw, 0.05, sd), line, 0.2, false, data.clone());
            }
            for s in [-1.0f32, 1.0] {
                let q = at(0.0, s * pd * 0.5);
                let y = g(pt, q);
                for side in [-1.0f32, 1.0] {
                    let p = at(side * 3.66, s * pd * 0.5);
                    pt.put("goal", "cylinder", Vec3::new(p.x, y + 1.22, p.y), [0.0; 3], Vec3::new(0.12, 2.44, 0.12), line, 0.0, false, data.clone());
                }
                pt.put("goal", "cube", Vec3::new(q.x, y + 2.44, q.y), [yaw, 0.0, 0.0], Vec3::new(7.32, 0.12, 0.12), line, 0.0, false, data.clone());
            }
            let st = at(pw * 0.5 + (w - pw) * 0.25, 0.0);
            let sy = g(pt, st);
            pt.put("stand", "cube", Vec3::new(st.x, sy + 1.5, st.y), [yaw, 0.0, 12.0], Vec3::new(((w - pw) * 0.4).max(3.0), 3.0, pd * 0.5), [0.55, 0.56, 0.6], 0.0, true, data.clone());
        }
        "construction_site" => {
            draw_patch(pt, "site", c, Vec2::new(w, d), yaw, "gravel");
            // hoarding round the lot, with a gate in the front
            let fence = [0.85, 0.85, 0.82];
            let hw = w * 0.5 - 0.5;
            let hd = d * 0.5 - 0.5;
            let corners = [Vec2::new(-hw, -hd), Vec2::new(hw, -hd), Vec2::new(hw, hd), Vec2::new(-hw, hd)];
            for k in 0..4 {
                let (a, bb) = (corners[k], corners[(k + 1) % 4]);
                let n = (a.distance(bb) / 12.0).ceil().max(1.0) as usize;
                for s in 0..n {
                    let la = a.lerp(bb, s as f32 / n as f32);
                    let lb = a.lerp(bb, (s + 1) as f32 / n as f32);
                    let mid = (la + lb) * 0.5;
                    if k == 0 && mid.x.abs() < 4.0 {
                        continue; // the gate
                    }
                    let q = o.to_world(mid);
                    let fy = g(pt, q);
                    pt.beam("fence", Vec3::new(o.to_world(la).x, fy + 2.0, o.to_world(la).y), Vec3::new(o.to_world(lb).x, fy + 2.0, o.to_world(lb).y), 0.1, 2.0, fence, true);
                }
            }
            // the frame going up: columns on a grid, slabs on the floors done so far, scaffolding on two faces
            let floors_done = ((b.floors as f32) * (0.3 + 0.5 * rng.f())).ceil().max(1.0) as u32;
            let fh = b.floor_height_m.max(3.0);
            let (fw, fd) = (w * 0.6, d * 0.55);
            let base = b.floor_y;
            let concrete = [0.7, 0.69, 0.66];
            let nx = (fw / 7.0).ceil().max(1.0) as i32;
            let nz = (fd / 7.0).ceil().max(1.0) as i32;
            for i in 0..=nx {
                for j in 0..=nz {
                    let q = at(-fw * 0.5 + fw * i as f32 / nx as f32, -fd * 0.5 + fd * j as f32 / nz as f32 + d * 0.05);
                    let h = floors_done as f32 * fh;
                    pt.put("frame", "cube", Vec3::new(q.x, base + h * 0.5, q.y), [yaw, 0.0, 0.0], Vec3::new(0.5, h, 0.5), concrete, 0.0, false, data.clone());
                }
            }
            let fc = at(0.0, d * 0.05);
            for f in 1..=floors_done {
                pt.put("frame", "cube", Vec3::new(fc.x, base + f as f32 * fh - 0.15, fc.y), [yaw, 0.0, 0.0], Vec3::new(fw + 0.5, 0.3, fd + 0.5), concrete, 0.0, true, data.clone());
            }
            let scaff = [0.55, 0.57, 0.6];
            let sh = floors_done as f32 * fh + 1.0;
            for (lz, rot) in [(-fd * 0.5 - 1.2 + d * 0.05, 0.0)] {
                let n = (fw / 2.5).ceil() as i32;
                for k in 0..=n {
                    let q = at(-fw * 0.5 + fw * k as f32 / n as f32, lz);
                    pt.put("scaffolding", "cylinder", Vec3::new(q.x, base + sh * 0.5, q.y), [rot, 0.0, 0.0], Vec3::new(0.06, sh, 0.06), scaff, 0.0, false, data.clone());
                }
                for f in 0..=floors_done {
                    let q = at(0.0, lz);
                    pt.put("scaffolding", "cube", Vec3::new(q.x, base + f as f32 * fh + 0.05, q.y), [yaw, 0.0, 0.0], Vec3::new(fw, 0.06, 1.0), [0.6, 0.48, 0.3], 0.0, false, data.clone());
                }
            }
            // a tower crane beside the frame
            let cq = at(fw * 0.5 + (w * 0.5 - fw * 0.5) * 0.5, -fd * 0.2);
            let cy = g(pt, cq);
            let mast = (floors_done as f32 * fh + 18.0).max(30.0);
            let yellow = [0.92, 0.72, 0.1];
            pt.put("crane", "cube", Vec3::new(cq.x, cy + mast * 0.5, cq.y), [yaw, 0.0, 0.0], Vec3::new(1.8, mast, 1.8), yellow, 0.0, true, data.clone());
            let jib_yaw = yaw + rng.f() * 360.0;
            let a = jib_yaw.to_radians();
            let dir = Vec2::new(a.sin(), a.cos());
            let jib = (w.max(d) * 0.8).max(30.0);
            let jc = cq + dir * (jib * 0.5 - 6.0);
            pt.put("crane", "cube", Vec3::new(jc.x, cy + mast + 0.8, jc.y), [jib_yaw, 0.0, 0.0], Vec3::new(1.4, 1.6, jib), yellow, 0.0, false, data.clone());
            let cc = cq - dir * 6.0;
            pt.put("crane", "cube", Vec3::new(cc.x, cy + mast - 0.5, cc.y), [jib_yaw, 0.0, 0.0], Vec3::new(3.0, 2.5, 4.0), [0.45, 0.45, 0.47], 0.0, false, data.clone());
            let cab = cq + dir * 1.8;
            pt.put("crane", "cube", Vec3::new(cab.x, cy + mast - 1.5, cab.y), [jib_yaw, 0.0, 0.0], Vec3::new(2.0, 2.2, 2.0), [0.9, 0.9, 0.9], 0.0, false, data.clone());
            let hook = cq + dir * (jib * 0.6);
            let drop = mast * 0.5;
            pt.put("crane", "cylinder", Vec3::new(hook.x, cy + mast - drop * 0.5, hook.y), [0.0; 3], Vec3::new(0.05, drop, 0.05), [0.2, 0.2, 0.2], 0.0, false, data.clone());
            // site cabins by the gate
            for k in 0..2 {
                let q = at(-w * 0.5 + 5.0, -d * 0.5 + 4.0 + k as f32 * 3.0);
                let y = g(pt, q);
                pt.put("cabin", "cube", Vec3::new(q.x, y + 1.3, q.y), [yaw + 90.0, 0.0, 0.0], Vec3::new(6.0, 2.6, 2.5), [0.25, 0.4, 0.65], 0.0, true, data.clone());
            }
        }
        "rail_yard" => {
            draw_patch(pt, "rail_yard", c, Vec2::new(w, d), yaw, "gravel");
            // tracks run along the long side
            let (long, across, along_x) = if w >= d { (w, d, true) } else { (d, w, false) };
            let tracks = ((across - 8.0) / 5.0).floor().clamp(2.0, 8.0) as i32;
            let rail = [0.35, 0.3, 0.28];
            for t in 0..tracks {
                let off = (t as f32 - (tracks - 1) as f32 * 0.5) * 5.0;
                for r in [-0.72f32, 0.72] {
                    let (lx, lz) = if along_x { (0.0, off + r) } else { (off + r, 0.0) };
                    let q = at(lx, lz);
                    let s = if along_x { Vec3::new(long * 0.95, 0.15, 0.08) } else { Vec3::new(0.08, 0.15, long * 0.95) };
                    pt.put("rail", "cube", Vec3::new(q.x, g(pt, q) + 0.15, q.y), [yaw, 0.0, 0.0], s, rail, 0.0, false, data.clone());
                }
                // wagons on some tracks
                let n = (rng.f() * (long / 18.0) * 0.7) as i32;
                for k in 0..n {
                    let along = -long * 0.4 + k as f32 * 16.0;
                    let (lx, lz) = if along_x { (along, off) } else { (off, along) };
                    let q = at(lx, lz);
                    let col = [[0.45, 0.2, 0.15], [0.2, 0.3, 0.4], [0.4, 0.4, 0.42], [0.55, 0.45, 0.2]][(k as usize + t as usize) % 4];
                    let s = if along_x { Vec3::new(14.0, 3.6, 2.9) } else { Vec3::new(2.9, 3.6, 14.0) };
                    pt.put("wagon", "cube", Vec3::new(q.x, g(pt, q) + 2.1, q.y), [yaw, 0.0, 0.0], s, col, 0.0, true, data.clone());
                }
            }
            // a signal box at one end
            let q = if along_x { at(long * 0.47, across * 0.45) } else { at(across * 0.45, long * 0.47) };
            let y = g(pt, q);
            pt.put(what, "cube", Vec3::new(q.x, y + 3.0, q.y), [yaw, 0.0, 0.0], Vec3::new(5.0, 6.0, 4.0), b.color, 0.0, true, data.clone());
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn roof(pt: &mut Painter, what: &str, data: &Value, c: Vec2, yaw: f32, w: f32, d: f32, top: f32, b: &super::settlement::Site) {
    match b.roof.as_str() {
        "flat" | "none" | "green" | "pads" | "" => {
            // a parapet line
            pt.put(what, "cube", Vec3::new(c.x, top + 0.25, c.y), [yaw, 0.0, 0.0], Vec3::new(w + 0.2, 0.5, d + 0.2), if b.roof == "green" { [0.3, 0.5, 0.25] } else { b.roof_color }, 0.0, true, data.clone());
        }
        "dome" | "vault" | "curved" | "shells" | "ring" | "canopy" => {
            let r = w.min(d);
            pt.put(what, "sphere", Vec3::new(c.x, top, c.y), [yaw, 0.0, 0.0], Vec3::new(r * 0.9, r * 0.5, d.max(r) * 0.9), b.roof_color, 0.0, true, data.clone());
        }
        "cone" | "spire" => {
            let h = (w.min(d) * 0.9).max(2.0);
            pt.put(what, "cone", Vec3::new(c.x, top + h * 0.5, c.y), [yaw, 0.0, 0.0], Vec3::new(w * 1.05, h, d * 1.05), b.roof_color, 0.0, true, data.clone());
        }
        "sawtooth" => {
            let n = (w / 6.0).ceil().max(1.0) as usize;
            let o = b.obb;
            for i in 0..n {
                let lx = -w * 0.5 + (i as f32 + 0.5) * w / n as f32;
                let q = o.to_world(Vec2::new(lx, 0.0));
                let s = w / n as f32 / std::f32::consts::SQRT_2;
                pt.put(what, "cube", Vec3::new(q.x, top, q.y), [yaw, 0.0, 45.0], Vec3::new(s, s, d), b.roof_color, 0.0, true, data.clone());
            }
        }
        _ => {
            // gable, hip, thatch, shed: a ridge along the long side at about 40 degrees
            let (span, along, ry) = if w <= d { (w, d, yaw) } else { (d, w, yaw + 90.0) };
            let s = span / std::f32::consts::SQRT_2 * 1.04;
            let rise = if b.roof == "thatch" { 1.0 } else { 0.8 };
            pt.put(what, "cube", Vec3::new(c.x, top, c.y), [ry, 0.0, 45.0], Vec3::new(s, s * rise, along + 0.4), b.roof_color, 0.0, true, data.clone());
        }
    }
}

/// Rows use the plan stations, including the short final stretch and bends.
/// The crown fades away on the approach to a shared level junction.
struct Bed<'a> {
    road: &'a super::roads::Road,
    xz: Vec<Vec2>,
    dist: Vec<f32>,
    crown: Vec<f32>,
    bridges: Vec<(f32, f32)>,
}

impl<'a> Bed<'a> {
    fn new(r: &'a super::roads::Road) -> Self {
        let xz = r.xz();
        let dist = super::grading::stations(&xz);
        let mut crown: Vec<f32> = r.junction.iter().map(|&flat| if flat { 0.0 } else { 1.0 }).collect();
        for i in 1..dist.len() {
            crown[i] = crown[i].min(crown[i - 1] + (dist[i] - dist[i - 1]) / 12.0);
        }
        for i in (1..dist.len()).rev() {
            crown[i - 1] = crown[i - 1].min(crown[i] + (dist[i] - dist[i - 1]) / 12.0);
        }
        let bridges = r.structures.iter().filter(|st| st.kind == "bridge").map(|st| (st.from_m - 2.0, st.to_m + 2.0)).collect();
        Self { road: r, xz, dist, crown, bridges }
    }

    fn on_bridge(&self, s: f32) -> bool {
        self.bridges.iter().any(|&(a, b)| s >= a && s <= b)
    }

    fn side(&self, i: usize) -> Vec2 {
        let tan = (self.xz[(i + 1).min(self.xz.len() - 1)] - self.xz[i.saturating_sub(1)]).normalize_or(Vec2::X);
        Vec2::new(-tan.y, tan.x)
    }

    // A kerb return adds rows between the planner's stations. Interpolate
    // the same profile and normals used by the pavement and bridge edges.
    fn sample(&self, s: f32) -> Section {
        let j = self.dist.partition_point(|&d| d < s).min(self.dist.len() - 1);
        let i = j.saturating_sub(1);
        let t = ((s - self.dist[i]) / (self.dist[j] - self.dist[i]).max(1e-6)).clamp(0.0, 1.0);
        let y = self.road.points[i][1];
        Section {
            p: self.xz[i].lerp(self.xz[j], t),
            side: self.side(i).lerp(self.side(j), t).normalize_or(self.side(i)),
            y: y + (self.road.points[j][1] - y) * t,
            crown: self.crown[i] + (self.crown[j] - self.crown[i]) * t,
        }
    }

    fn rows(&self) -> Vec<f32> {
        let mut rows = self.dist.clone();
        for m in &self.road.mouths {
            m.samples(&mut rows);
        }
        rows.retain(|s| *s >= 0.0 && *s <= *self.dist.last().unwrap());
        rows.sort_unstable_by(f32::total_cmp);
        rows.dedup_by(|a, b| (*a - *b).abs() < 0.001);
        rows
    }

    fn edge(&self, s: f32, side: f32) -> Edge {
        self.road.mouths.iter().filter(|m| m.side == side).filter_map(|m| m.edge(s))
            .max_by(|a, b| a.open.cmp(&b.open).then(a.out.total_cmp(&b.out))).unwrap_or_default()
    }
}

struct Section {
    p: Vec2,
    side: Vec2,
    y: f32,
    crown: f32,
}

impl Section {
    fn top(&self, o: f32) -> f32 {
        self.y - 0.02 * self.crown * o.abs()
    }
}

// Leave pavement thickness and a shoulder beyond the mesh so nearby
// terrain triangles can interpolate across the edge without clipping it.
const PAVEMENT: f32 = 0.12;
const SHOULDER: f32 = 2.5;

/// Run per rise of a road's embankment (1:2, a bank that grass and a mower can hold).
const BANK_RUN: f32 = 2.0;
/// Widest an embankment gets before the road is held up by a retaining wall instead.
const BANK_MAX_M: f32 = 12.0;
/// How far out the foot of a retaining wall stands from the road edge (kit::road draws a verge this steep as a wall).
pub(crate) const WALL_FOOT_M: f32 = 0.35;

/// How far out from the road edge `e` (going `dir`) the embankment under a road whose edge is at height `top`
/// meets the ground (0.3 m below it, so it is not lost under the drawn terrain), at most 1 in `BANK_RUN`; at least
/// `min`. Where no such bank fits within `BANK_MAX_M` the answer is `WALL_FOOT_M`: a retaining wall.
fn bank_reach(ground: &dyn Fn(f32, f32) -> f32, e: Vec2, dir: Vec2, top: f32, min: f32) -> f32 {
    let drop_at = |d: f32| {
        let q = e + dir * d;
        top - (ground(q.x, q.y) - 0.3)
    };
    // first guess from the fill at the edge, then out a metre at a time (the ground may fall away further)
    let mut d = min.max(drop_at(0.0) * BANK_RUN).min(BANK_MAX_M);
    loop {
        if drop_at(d) <= d / BANK_RUN {
            return d;
        }
        if d >= BANK_MAX_M {
            return WALL_FOOT_M.min(min);
        }
        d = (d + 1.0).min(BANK_MAX_M);
    }
}

fn road_edits(roads: &[super::roads::Road], body: &str, ground: &dyn Ground) -> Vec<crate::engine::StampDef> {
    let mut edits = vec![];
    for r in roads {
        let bed = Bed::new(r);
        let mut i = 0;
        while i + 1 < r.points.len() {
            if bed.on_bridge((bed.dist[i] + bed.dist[i + 1]) * 0.5) || bed.on_bridge(bed.dist[i]) || bed.on_bridge(bed.dist[i + 1]) {
                i += 1;
                continue;
            }
            // Coalesce short straight runs where the chord stays within
            // 2 cm vertically and 10 cm horizontally of every station.
            let mut j = i + 1;
            while j + 1 < r.points.len() && j - i < 4 && !bed.on_bridge(bed.dist[j + 1]) {
                let end = j + 1;
                if !(i + 1..end).all(|k| {
                    let (d, t) = geom::dist_point_seg(bed.xz[k], bed.xz[i], bed.xz[end]);
                    d < 0.1 && (r.points[i][1] + t * (r.points[end][1] - r.points[i][1]) - r.points[k][1]).abs() < 0.02
                }) {
                    break;
                }
                j = end;
            }
            let [x, y, z] = r.points[i];
            let [ex, ey, ez] = r.points[j];
            let mid = (bed.xz[i] + bed.xz[j]) * 0.5;
            let side = bed.side(i.midpoint(j)) * (r.width_m * 0.5 + SHOULDER);
            let mut depth = (i..=j).map(|k| (r.points[k][1] - r.ground[k]).abs()).fold(0.0, f32::max);
            for q in [mid + side, mid - side] {
                depth = depth.max(((y + ey) * 0.5 - ground.height(q.x, q.y)).abs());
            }
            edits.push(crate::engine::StampDef {
                x,
                z,
                height: y - PAVEMENT,
                kind: 3.0,
                body: body.into(),
                radius: r.width_m * 0.5 + SHOULDER,
                falloff: (6.0 + 2.5 * depth).min(48.0),
                road_end: Some([ex, ey - PAVEMENT, ez]),
            });
            i = j;
        }
    }
    edits
}

#[test]
fn road_shoulder_supports_both_edges_over_cuts_and_fills() {
    use super::rules::RuleSet;
    use crate::procgen::{Stamp, WPos, apply_stamps};
    use crate::stamp_grid::Stamps;
    let g = super::terrain::Flat { h: 75.0, water: 0.0 };
    let rs = RuleSet::default();
    let router = Router { g: &g, rs: &rs, seed: 1 };
    let mut r = router.build(0, "street", &[Vec2::ZERO, Vec2::new(120.0, 0.0)], "test").unwrap();
    for p in &mut r.points {
        p[1] += p[0] * 0.05 - 3.0;
    }
    let bed = Bed::new(&r);
    let edits = road_edits(std::slice::from_ref(&r), "Terra", &g);
    assert!(edits.len() < r.points.len() / 2);
    let pos = |x: f32, z: f32| WPos::from_d(glam::DVec3::new(x as f64, 320000.0, z as f64));
    let stamps = Stamps::new(
        edits
            .iter()
            .map(|e| {
                let [x, y, z] = e.road_end.unwrap();
                Stamp {
                    center: pos(e.x, e.z),
                    radius: e.radius,
                    height: e.height,
                    kind: e.kind,
                    falloff: e.falloff,
                    road: Some([x - e.x, 0.0, z - e.z, y - e.height]),
                }
            })
            .collect(),
    );
    for (i, p) in r.points.iter().enumerate() {
        for o in [-0.5 * r.width_m, 0.0, 0.5 * r.width_m] {
            let top = bed.sample(bed.dist[i]).top(o);
            assert!((p[1] - top - 0.02 * o.abs()).abs() < 1e-5);
            let ground = apply_stamps(pos(p[0], o), 75.0 + o, &stamps);
            assert!((top - ground - PAVEMENT).abs() < 1e-4);
        }
        assert_eq!(apply_stamps(pos(p[0], 40.0), 80.0, &stamps), 80.0);
    }
}

/// One cross-section in site coordinates. Collapse the outside columns exactly
/// onto the asphalt edge in an opening, so the kit can omit whole strips there.
fn road_row(bd: &Bed, s: f32, offs: &[f32], ground: &dyn Fn(f32, f32) -> f32) -> Vec<Vec3> {
    let section = bd.sample(s);
    let (p, side) = (section.p, section.side);
    let tan = -side.perp();
    let hw = bd.road.width_m * 0.5;
    let sidewalk = bd.road.drawn_sidewalk();
    let inner = hw - sidewalk;
    let edges = [bd.edge(s, -1.0), bd.edge(s, 1.0)];
    let deck = bd.on_bridge(s);
    offs.iter().map(|&o| {
        let sign = o.signum();
        let e = edges[usize::from(o > 0.0)];
        let normal = side * sign;
        let outside = o.abs() >= inner - 0.001;
        let kerb = if outside {
            p + normal * (inner + e.out) + tan * e.along
        } else {
            p + side * o
        };
        let dir = normal * e.turn.cos() + tan * e.turn.sin();
        // Keep the back of a tight return and its bank inside the arc.
        // Beyond the centre of the circle consecutive rows would fold over.
        let limit = if e.radius > 0.0 { e.radius } else { f32::INFINITY };
        let walk = if outside && !e.open { (o.abs() - inner).clamp(0.0, sidewalk.min(limit * 0.9)) } else { 0.0 };
        let mut q = kerb + dir * walk;
        let offset = if outside { (inner + walk) * sign } else { o };
        let mut y = section.top(offset) + if walk > 0.01 { 0.15 } else { 0.0 };
        if o.abs() > hw + 0.01 && !deck && !e.open {
            let run = bank_reach(ground, q, dir, y, o.abs() - hw).min(limit - walk);
            q += dir * run;
            y = ground(q.x, q.y).min(y) - 0.25;
        }
        Vec3::new(q.x, y, q.y)
    }).collect()
}

fn draw_road(pt: &mut Painter, r: &super::roads::Road) {
    use super::kit;
    let bd = Bed::new(r);
    if bd.xz.len() < 2 || *bd.dist.last().unwrap() < 1.0 { return; }
    let hw = r.width_m * 0.5;
    let sidewalk = r.drawn_sidewalk();
    let offs = kit::road_offsets(r.width_m, sidewalk);
    let stations = bd.rows();
    let n = stations.len() - 1;
    let mut i0 = 0;
    while i0 < n {
        let i1 = (stations.partition_point(|&s| s <= stations[i0] + 160.0) - 1).max(i0 + 1);
        let start = bd.sample(stations[i0]);
        let origin = Vec3::new(start.p.x, start.y, start.p.y);
        let to_local = pt.local_frame(origin);
        let mut dist = stations[i0..=i1].to_vec();
        let bridge_rows: Vec<bool> = dist.iter().map(|&s| bd.on_bridge(s)).collect();
        let mut rows: Vec<Vec<[f32; 3]>> = {
            use rayon::prelude::*;
            let ground = pt.e.ground_fn();
            dist.par_iter().map(|&s| road_row(&bd, s, &offs, &ground).into_iter().map(|v| to_local(v).to_array()).collect()).collect()
        };
        // Close the exposed pavement at dead ends. These vertical faces
        // have zero plan area, so they add no slope to vehicle contacts.
        for end in [0, r.points.len() - 1] {
            if (end == 0 && i0 == 0 || end != 0 && i1 == n) && !r.junction[end] && !bd.on_bridge(bd.dist[end]) {
                let mut cap = if end == 0 { rows[0].clone() } else { rows.last().unwrap().clone() };
                for v in &mut cap { v[1] -= 0.6; }
                let index = if end == 0 { 0 } else { rows.len() };
                rows.insert(index, cap);
                dist.insert(index, bd.dist[end]);
            }
        }
        let spec = kit::RoadSpec { surface: r.surface.clone(), width: r.width_m, lanes: r.lanes, sidewalk, shoulder: 0.0, origin: [0.0; 3], rows, offsets: offs.clone(), dist, seed: r.id as u64 };
        let name = format!("arch:r{:x}", fxhash(&serde_json::to_string(&spec).unwrap_or_default()));
        let region = pt.region.clone();
        let data = json!({"road": r.label, "class": r.class, "surface": r.surface, "kit": {"r": spec, "region": region}});
        let sp = spec.clone();
        let rg = region.clone();
        pt.put_kit("road", name, move || kit::road(&sp, &rg), origin, [0.0; 3], Vec3::ONE, [1.0; 3], false, data);
        // the bridge's structure: deck edges, parapets, soffit and piers, from the kit
        if bridge_rows.iter().any(|b| *b) {
            let old = matches!(pt.era.as_str(), "prehistoric" | "ancient" | "medieval" | "early_modern" | "industrial");
            let mut spans = vec![];
            let mut cur: (Vec<[[f32; 3]; 2]>, Vec<f32>) = (vec![], vec![]);
            for i in i0..=i1 {
                if !bridge_rows[i - i0] {
                    if cur.0.len() >= 2 {
                        spans.push(std::mem::take(&mut cur));
                    }
                    cur = (vec![], vec![]);
                    continue;
                }
                let section = bd.sample(stations[i]);
                let (p, side) = (section.p, section.side);
                let deck = section.top(hw);
                let (l, rr) = (p - side * hw, p + side * hw);
                let g = pt.e.ground(p.x, p.y);
                cur.0.push([to_local(Vec3::new(l.x, deck, l.y)).to_array(), to_local(Vec3::new(rr.x, deck, rr.y)).to_array()]);
                cur.1.push(to_local(Vec3::new(p.x, g, p.y)).y);
            }
            if cur.0.len() >= 2 {
                spans.push(cur);
            }
            for (edges, ground) in spans {
                let spec = kit::BridgeSpec { kind: if old { "stone".into() } else { "concrete".into() }, edges, ground, seed: r.id as u64 };
                let name = format!("arch:g{:x}", fxhash(&serde_json::to_string(&spec).unwrap_or_default()));
                let data = json!({"road": r.label, "kind": "bridge", "kit": {"g": spec}});
                let sp = spec.clone();
                pt.put_kit("bridge", name, move || kit::bridge(&sp), origin, [0.0; 3], Vec3::ONE, [1.0; 3], false, data);
            }
        }
        i0 = i1;
    }
}

/// A paved rectangle (square, yard, car park) draped on the ground.
fn draw_patch(pt: &mut Painter, what: &str, c: Vec2, size: Vec2, angle_deg: f32, surface: &str) {
    draw_patch_ex(pt, what, c, size, angle_deg, surface, 1.5, 2.0);
}

/// `reach`: the surface stays above the highest ground within this many metres (0 = follow the ground);
/// `cell`: grid spacing.
#[allow(clippy::too_many_arguments)]
fn draw_patch_ex(pt: &mut Painter, what: &str, c: Vec2, size: Vec2, angle_deg: f32, surface: &str, reach: f32, cell: f32) {
    use super::kit;
    let round = what == "turning_circle";
    let a = angle_deg.to_radians();
    let (ax, az) = (Vec2::new(a.cos(), -a.sin()), Vec2::new(a.sin(), a.cos()));
    let origin = Vec3::new(c.x, pt.e.ground(c.x, c.y), c.y);
    let to_local = pt.local_frame(origin);
    let nx = (size.x / cell).ceil().max(1.0) as usize;
    let nz = (size.y / cell).ceil().max(1.0) as usize;
    let skirt = 0.6;
    // a grid over the patch plus a skirt all round that runs down under the grass
    let mut offs: Vec<f32> = vec![-size.x * 0.5 - skirt];
    offs.extend((0..=nx).map(|i| -size.x * 0.5 + size.x * i as f32 / nx as f32));
    offs.push(size.x * 0.5 + skirt);
    let mut zs: Vec<f32> = vec![-size.y * 0.5 - skirt];
    zs.extend((0..=nz).map(|j| -size.y * 0.5 + size.y * j as f32 / nz as f32));
    zs.push(size.y * 0.5 + skirt);
    // the paving level at each grid point: above the highest ground within 1.5 m
    let ground = pt.e.ground_fn();
    let level = |q: Vec2| -> f32 {
        let mut g = ground(q.x, q.y);
        if reach > 0.0 {
            for d in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y, Vec2::new(0.7, 0.7), Vec2::new(-0.7, 0.7), Vec2::new(0.7, -0.7), Vec2::new(-0.7, -0.7)] {
                let r = q + d * reach;
                g = g.max(ground(r.x, r.y));
            }
        }
        g + if reach > 0.0 { 0.08 } else { 0.12 }
    };
    use rayon::prelude::*;
    let rows: Vec<Vec<[f32; 3]>> = zs.par_iter().enumerate().map(|(j, &lz)| {
        offs.iter().enumerate().map(|(i, &lx)| {
            let q = c + ax * lx + az * lz;
            // a round patch (turning circle): grid points outside the circle go under the grass
            let out_of_round = round && (lx * lx + lz * lz).sqrt() > size.x.min(size.y) * 0.5;
            let rim = j == 0 || j + 1 == zs.len() || i == 0 || i + 1 == offs.len() || out_of_round;
            let y = if rim { ground(q.x, q.y) - 0.3 } else { level(q) };
            to_local(Vec3::new(q.x, y, q.y)).to_array()
        }).collect()
    }).collect();
    drop(ground);
    let dist = zs.iter().map(|lz| lz + size.y * 0.5).collect();
    // a patch is a "road" with no verges or markings: width covers every column
    let spec = kit::RoadSpec { surface: surface.to_string(), width: size.x + 10.0, lanes: 0, sidewalk: 0.0, shoulder: 0.0, origin: [0.0; 3], rows, offsets: offs, dist, seed: fxhash(&format!("{:.1}{:.1}", c.x, c.y)) };
    let name = format!("arch:p{:x}", fxhash(&serde_json::to_string(&spec).unwrap_or_default()));
    let region = pt.region.clone();
    let data = json!({"kind": what, "kit": {"r": spec, "region": region}});
    let sp = spec.clone();
    let rg = region.clone();
    pt.put_kit(what, name, move || kit::road(&sp, &rg), origin, [0.0; 3], Vec3::ONE, [1.0; 3], false, data);
}

/// A field: crops in rows draped on the ground, and a boundary that suits the place (hedges, dry stone
/// walls, post and rail, paddy bunds; open-field strips have none).
fn draw_field(pt: &mut Painter, f: &super::settlement::Field, i: usize) {
    let h = fxhash(&format!("{:?}{}", f.centre, i));
    let pick = |n: u64| (h >> 8) % n;
    let (crop, boundary) = match f.kind.as_str() {
        "cemetery" => (4, "stone"),
        "paddies" => (5, "bund"),
        "strips" => ([0, 1, 3, 7, 4, 2][pick(6) as usize], ""),
        "open_field" => ([0, 0, 1, 3, 7, 4][pick(6) as usize], if pick(5) == 0 { "hedge" } else { "" }),
        "gardens" => ([2, 2, 1, 3, 6][pick(5) as usize], if matches!(pt.era.as_str(), "prehistoric" | "ancient" | "medieval") { "wattle" } else { "hedge" }),
        "terraces" => ([1, 6, 2][pick(3) as usize], "stone"),
        _ => ([0, 1, 7, 3, 4, 0][pick(6) as usize], if pt.region == "western_europe" { ["hedge", "stone"][pick(2) as usize] } else { "rail" }),
    };
    // rice country: cereal fields are paddies
    let (crop, boundary) = if matches!(pt.region.as_str(), "east_asia" | "south_east_asia") && matches!(crop, 0 | 7) { (5, "bund") } else { (crop, boundary) };
    let c = Vec2::from(f.centre);
    let size = Vec2::from(f.size);
    if f.kind != "cemetery" {
        draw_patch_ex(pt, "field", c, size, f.angle_deg, &format!("crop:{crop}"), 0.0, 4.0);
    }
    if boundary.is_empty() {
        return;
    }
    // posts every ~3 m round the edge, a gap for a gate
    let corners = f.obb.corners();
    let origin = Vec3::new(c.x, pt.e.ground(c.x, c.y), c.y);
    let to_local = pt.local_frame(origin);
    let mut posts = vec![];
    for k in 0..4 {
        let (a, b) = (corners[k], corners[(k + 1) % 4]);
        let n = (a.distance(b) / 3.0).ceil().max(1.0) as usize;
        for j in 0..n {
            let q = a.lerp(b, j as f32 / n as f32);
            posts.push(to_local(Vec3::new(q.x, pt.e.ground(q.x, q.y), q.y)).to_array());
        }
    }
    if let Some(p0) = posts.first().copied() {
        posts.push(p0);
    }
    let spec = super::kit::FenceSpec { kind: boundary.into(), posts, seed: h };
    let name = format!("arch:f{:x}", fxhash(&serde_json::to_string(&spec).unwrap_or_default()));
    let data = json!({"kind": "field_boundary", "boundary": boundary, "kit": {"f": spec}});
    let sp = spec.clone();
    pt.put_kit("fence", name, move || super::kit::fence(&sp), origin, [0.0; 3], Vec3::ONE, [1.0; 3], false, data);
}

fn fxhash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn draw_feature(pt: &mut Painter, f: &super::settlement::Feature, footprints: &[Obb]) {
    let p = Vec3::from(f.pos);
    let s = Vec3::from(f.size);
    let d = json!({"feature": f.kind});
    let yaw = [f.yaw_deg, 0.0, 0.0];
    // props from the kit
    if matches!(f.kind.as_str(), "street_light" | "lamp" | "lantern" | "torch" | "well" | "pump" | "standpipe" | "hydrant" | "bus_stop" | "market_cross" | "statue" | "fountain" | "fire_pit" | "market_stall" | "bench") {
        let spec = super::kit::PropSpec { kind: f.kind.clone(), era: pt.era.clone(), seed: if f.kind == "market_stall" { (f.pos[0].to_bits() as u64) % 4 } else { 0 } };
        let (_, size, cy) = super::kit::prop_m(&spec);
        let g = pt.e.ground(p.x, p.z);
        let data = json!({"feature": f.kind, "kit": {"x": spec}});
        let sp = spec.clone();
        let n_before = pt.ids.len();
        pt.put_kit(&f.kind, spec.key(), move || super::kit::prop_unit(&sp), Vec3::new(p.x, g + cy, p.z), yaw, size, [1.0; 3], !matches!(f.kind.as_str(), "fire_pit"), data);
        // lamps light up
        if pt.ids.len() > n_before && matches!(f.kind.as_str(), "street_light" | "lamp" | "lantern" | "torch") {
            let id = *pt.ids.last().unwrap();
            let modern = !matches!(pt.era.as_str(), "prehistoric" | "ancient" | "medieval" | "early_modern" | "industrial");
            let light = if modern {
                crate::lights::EntityLight { color: "#ffe2b8".into(), brightness: 5.0, range: 22.0, spot: 120.0, offset: [0.0, 7.5 - cy, 1.7], direction: [0.0, -1.0, 0.0], ..Default::default() }
            } else {
                crate::lights::EntityLight { color: "#ffc27a".into(), brightness: 1.2, range: 12.0, offset: [0.0, 3.5 - cy, 0.0], flicker: if pt.era == "industrial" { 0.0 } else { 0.25 }, ..Default::default() }
            };
            let mut c = pt.e.scripts.ctx.borrow_mut();
            if let Some(ent) = c.entities.iter_mut().find(|x| x.id == id) {
                ent.light = Some(light);
            }
        }
        return;
    }
    if matches!(f.kind.as_str(), "runway" | "apron" | "parking" | "yard" | "turning_circle" | "helipad" | "pad" | "cemetery") {
        let surface = match f.kind.as_str() {
            "runway" | "apron" | "parking" | "turning_circle" => "asphalt",
            "helipad" | "pad" => "concrete",
            "cemetery" => "grass",
            _ => "gravel",
        };
        let future = matches!(pt.era.as_str(), "near_future" | "far_future");
        if future && matches!(f.kind.as_str(), "parking" | "yard") && s.x.min(s.z) > 12.0 {
            // the future has fewer cars: lots become shaded plazas with trees in a grid and benches
            draw_patch(pt, "plaza", Vec2::new(p.x, p.z), Vec2::new(s.x, s.z), f.yaw_deg, "stone_paving");
            let a = f.yaw_deg.to_radians();
            let (ax, az) = (Vec2::new(a.cos(), -a.sin()), Vec2::new(a.sin(), a.cos()));
            let step = 9.0f32;
            let (nx, nz) = (((s.x - 6.0) / step).floor().max(0.0) as i32, ((s.z - 6.0) / step).floor().max(0.0) as i32);
            for i in 0..=nx {
                for j in 0..=nz {
                    let q = Vec2::new(p.x, p.z) + ax * ((i as f32 - nx as f32 * 0.5) * step) + az * ((j as f32 - nz as f32 * 0.5) * step);
                    // the lot wraps its building: no trees or benches in or against it
                    if footprints.iter().any(|o| o.grow(3.0).contains(q)) {
                        continue;
                    }
                    let g = pt.e.ground(q.x, q.y);
                    let sp = ["tree:maple", "tree:beech", "tree:oak"][((i * 7 + j * 3) as usize) % 3];
                    pt.put("tree", sp, Vec3::new(q.x, g, q.y), [((i * 37 + j * 91) % 360) as f32, 0.0, 0.0], Vec3::splat(0.8), [1.0; 3], 0.0, false, d.clone());
                    if (i + j) % 2 == 0 {
                        let spec = super::kit::PropSpec { kind: "bench".into(), era: pt.era.clone(), seed: 0 };
                        let (_, size, cy) = super::kit::prop_m(&spec);
                        let bq = q + ax * 2.2;
                        let gb = pt.e.ground(bq.x, bq.y);
                        let data = json!({"feature": "bench", "kit": {"x": spec}});
                        let sp2 = spec.clone();
                        pt.put_kit("bench", spec.key(), move || super::kit::prop_unit(&sp2), Vec3::new(bq.x, gb + cy, bq.y), [f.yaw_deg + 90.0, 0.0, 0.0], size, [1.0; 3], true, data);
                    }
                }
            }
            return;
        }
        draw_patch(pt, &f.kind, Vec2::new(p.x, p.z), Vec2::new(s.x.max(2.0), s.z.max(2.0)), f.yaw_deg, surface);
        return;
    }
    match f.kind.as_str() {
        "street_light" | "lamp" | "lantern" | "torch" => {
            let h = s.y.max(4.0);
            pt.put("street_light", "cylinder", p + Vec3::Y * h * 0.5, yaw, Vec3::new(0.15, h, 0.15), [0.2, 0.2, 0.22], 0.0, false, d.clone());
            pt.put("street_light", "sphere", p + Vec3::Y * h, yaw, Vec3::splat(0.45), [1.0, 0.92, 0.75], 3.0, false, d);
        }
        "well" | "fountain" | "standpipe" | "pump" | "cistern" | "market_cross" | "statue" | "fire_pit" | "hydrant" => {
            let col = match f.kind.as_str() {
                "hydrant" => [0.8, 0.15, 0.1],
                "fountain" => [0.7, 0.72, 0.75],
                "fire_pit" => [0.25, 0.2, 0.18],
                _ => [0.55, 0.52, 0.48],
            };
            pt.put(&f.kind, "cylinder", p + Vec3::Y * s.y * 0.5, yaw, s, col, 0.0, true, d);
        }
        "runway" | "apron" | "parking" | "cemetery" | "yard" | "turning_circle" | "helipad" | "pad" => {
            let col = match f.kind.as_str() {
                "runway" | "apron" => [0.22, 0.22, 0.24],
                "parking" | "turning_circle" | "pad" | "helipad" => [0.3, 0.3, 0.32],
                "cemetery" => [0.36, 0.5, 0.3],
                _ => [0.5, 0.45, 0.36],
            };
            let mesh = if f.kind == "turning_circle" { "cylinder" } else { "cube" };
            pt.put(&f.kind, mesh, p + Vec3::Y * 0.05, yaw, Vec3::new(s.x, s.y.max(0.1) + 0.3, s.z), col, 0.0, false, d);
        }
        "tree" => {
            pt.put("tree", "tree:oak", p, yaw, Vec3::ONE, [1.0; 3], 0.0, false, d);
        }
        _ => {
            pt.put(&f.kind, "cube", p + Vec3::Y * s.y * 0.5, yaw, s.max(Vec3::splat(0.2)), [0.55, 0.45, 0.35], 0.0, true, d);
        }
    }
}

// ------------------------------------------------------------------ buildings

pub fn plan_building(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (prof, info) = profile_from(p);
    let rs = Library::get().resolve(&prof)?;
    let building = p.get("building").and_then(|v| v.as_str()).ok_or("building is required (see architect_options buildings_by_category)")?.to_string();
    let inp = Input {
        building,
        width: fnum(p, "width"),
        depth: fnum(p, "depth"),
        floors: p.get("floors").and_then(|v| v.as_u64()).map(|v| v as u32),
        tier: p.get("tier").and_then(|v| v.as_str()).unwrap_or(&prof.wealth).to_string(),
        seed: p.get("seed").and_then(|v| v.as_u64()).unwrap_or(1),
    };
    let plan = fp_plan(&rs, &inp)?;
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
        let floor = super::settlement::footprint_ground(&EngineGround(e), &o).1 + 0.15;
        let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("building").to_string();
        let left = budget(e, p.get("max_entities").and_then(|v| v.as_u64()).unwrap_or(3000) as usize);
        let body = body_name(e);
        // the rooms, inner walls, furniture and stairs are the interior: live only near the building
        let interior = if p.get("stream_interior").and_then(|v| v.as_bool()).unwrap_or(true) { name.clone() } else { String::new() };
        let mut pt = Painter { e, tags: vec!["architect".into(), format!("building:{name}")], body, left, ids: vec![], skipped: BTreeMap::new(), meshes: vec![], region: String::new(), era: String::new(), interior, shell: false };
        draw_interior(&mut pt, &plan, o, floor, p.get("roof").and_then(|v| v.as_bool()).unwrap_or(false));
        let ids = pt.ids.len();
        let skipped = pt.skipped.clone();
        if p.get("nav").and_then(|v| v.as_bool()).unwrap_or(false) {
            let nav = nav_building(&plan, o, floor, &name);
            out["nav_sent"] = send_nav(e, &nav);
            out["nav"] = nav;
        }
        out["built"] = json!({"entities": ids, "skipped": skipped, "tag": format!("building:{name}"), "floor_y": floor, "centre": [c.x, c.y], "note": "Walls are drawn without a roof so you can look in from above; delete_entities {tag} removes it."});
    }
    Ok(out)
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

/// Draw a floor plan: slabs, walls with door gaps, windows, stairs, railings, furniture.
fn draw_interior(pt: &mut Painter, p: &BuildingPlan, o: Obb, floor: f32, roof: bool) {
    // building-local (x across 0..w, z 0..d from the front) to world
    let w2 = |x: f32, z: f32| o.to_world(Vec2::new(x - p.width * 0.5, z - p.depth * 0.5));
    let yaw = o.angle.to_degrees();
    let put_box = |pt: &mut Painter, what: &str, r: [f32; 4], y0: f32, y1: f32, col: [f32; 3], emissive: f32, collider: bool| {
        let c = w2((r[0] + r[2]) * 0.5, (r[1] + r[3]) * 0.5);
        pt.put(what, "cube", Vec3::new(c.x, (y0 + y1) * 0.5, c.y), [yaw, 0.0, 0.0], Vec3::new((r[2] - r[0]).max(0.02), (y1 - y0).max(0.02), (r[3] - r[1]).max(0.02)), col, emissive, collider, Value::Null);
    };
    let wall_h = p.floor_height_m - SLAB;
    const SLAB: f32 = super::floorplan::SLAB_M;
    for (li, l) in p.levels.iter().enumerate() {
        let y = floor + l.y;
        // slab under each room (voids left open)
        for r in &l.rooms {
            if r.kind == "stair" && li > 0 {
                continue;
            }
            let col = if r.outdoor { [0.55, 0.5, 0.42] } else { [0.72, 0.66, 0.58] };
            put_box(pt, "floor", r.rect, y - SLAB, y, col, 0.0, true);
        }
        // walls: every room edge, minus door openings
        let t = p.interior_wall_m.max(0.08);
        let mut segs: Vec<(geom::Axis, f32, f32, f32, bool)> = vec![]; // axis, at, lo, hi, exterior
        for r in &l.rooms {
            if r.outdoor {
                continue;
            }
            let [x0, z0, x1, z1] = r.rect;
            segs.push((geom::Axis::X, z0, x0, x1, z0 <= p.exterior_wall_m + 0.05));
            segs.push((geom::Axis::X, z1, x0, x1, z1 >= p.depth - p.exterior_wall_m - 0.05));
            segs.push((geom::Axis::Z, x0, z0, z1, x0 <= p.exterior_wall_m + 0.05));
            segs.push((geom::Axis::Z, x1, z0, z1, x1 >= p.width - p.exterior_wall_m - 0.05));
        }
        let open_rooms: Vec<&str> = l.rooms.iter().filter(|r| r.open || r.kind == "stair").map(|r| r.id.as_str()).collect();
        for (axis, at, lo, hi, ext) in segs {
            pt.shell = ext;
            // gaps: doors on this line, windows (drawn as glass)
            let mut cuts: Vec<(f32, f32, bool)> = vec![];
            for d in &l.doors {
                if d.axis == axis && (d.at - at).abs() < p.exterior_wall_m.max(t) + 0.3 {
                    cuts.push((d.centre - d.width * 0.5, d.centre + d.width * 0.5, d.open && (open_rooms.contains(&d.a.as_str()) && open_rooms.contains(&d.b.as_str()))));
                }
            }
            for wnd in &l.windows {
                if wnd.axis == axis && (wnd.at - at).abs() < p.exterior_wall_m.max(t) + 0.3 {
                    let (a, b) = (wnd.centre - wnd.width * 0.5, wnd.centre + wnd.width * 0.5);
                    let r = match axis {
                        geom::Axis::X => [a, at - 0.03, b, at + 0.03],
                        geom::Axis::Z => [at - 0.03, a, at + 0.03, b],
                    };
                    put_box(pt, "window", r, y + wnd.sill, y + wnd.head, [0.55, 0.7, 0.85], 0.2, false);
                    cuts.push((a, b, false));
                }
            }
            cuts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            let thick = if ext { p.exterior_wall_m.max(0.15) } else { t };
            let col = if ext { [0.82, 0.78, 0.7] } else { [0.9, 0.88, 0.84] };
            let mut s = lo;
            let draw = |pt: &mut Painter, a: f32, b: f32, y0: f32, y1: f32| {
                if b - a < 0.05 {
                    return;
                }
                let r = match axis {
                    geom::Axis::X => [a, at - thick * 0.5, b, at + thick * 0.5],
                    geom::Axis::Z => [at - thick * 0.5, a, at + thick * 0.5, b],
                };
                put_box(pt, "wall", r, y0, y1, col, 0.0, true);
            };
            for (a, b, _) in &cuts {
                let (a, b) = (a.max(lo), b.min(hi));
                if b <= s {
                    continue;
                }
                draw(pt, s, a, y, y + wall_h);
                // over the door / around the window
                let is_window = l.windows.iter().any(|wd| wd.axis == axis && ((wd.centre - wd.width * 0.5) - a).abs() < 0.01);
                if is_window {
                    let wnd = l.windows.iter().find(|wd| wd.axis == axis && ((wd.centre - wd.width * 0.5) - a).abs() < 0.01).unwrap();
                    draw(pt, a, b, y, y + wnd.sill);
                    draw(pt, a, b, y + wnd.head, y + wall_h);
                } else {
                    draw(pt, a, b, y + 2.1, y + wall_h);
                }
                s = b;
            }
            draw(pt, s, hi, y, y + wall_h);
        }
        pt.shell = false;
        // furniture and lights
        for it in &l.items {
            let col = pt_colour(&it.kind);
            if it.kind == "light" {
                let yy = y + if it.mount_height > 0.0 { it.mount_height } else { wall_h - 0.05 };
                put_box(pt, "light", it.rect, yy - 0.06, yy, [1.0, 0.95, 0.85], 4.0, false);
            } else if it.mount_height > 0.0 {
                put_box(pt, "furniture", it.rect, y + it.mount_height, y + it.mount_height + it.height.max(0.05), col, 0.0, false);
            } else {
                put_box(pt, "furniture", it.rect, y, y + it.height.max(0.05), col, 0.0, true);
            }
        }
        for r in &l.railings {
            let a = w2(r.from[0], r.from[2]);
            let b = w2(r.to[0], r.to[2]);
            pt.beam("railing", Vec3::new(a.x, floor + r.from[1], a.y), Vec3::new(b.x, floor + r.to[1], b.y), 0.05, 0.05, [0.3, 0.25, 0.2], false);
        }
    }
    // stairs: one box per tread, landings, railings
    for s in &p.stairs {
        for fl in &s.flights {
            let n = fl.risers.max(1);
            let [x0, z0, x1, z1] = fl.rect;
            let run_z = fl.dir[1].abs() > 0.5;
            for i in 0..n {
                let t0 = i as f32 / n as f32;
                let t1 = (i + 1) as f32 / n as f32;
                let r = if run_z {
                    if fl.dir[1] > 0.0 { [x0, z0 + (z1 - z0) * t0, x1, z0 + (z1 - z0) * t1] } else { [x0, z1 - (z1 - z0) * t1, x1, z1 - (z1 - z0) * t0] }
                } else if fl.dir[0] > 0.0 {
                    [x0 + (x1 - x0) * t0, z0, x0 + (x1 - x0) * t1, z1]
                } else {
                    [x1 - (x1 - x0) * t1, z0, x1 - (x1 - x0) * t0, z1]
                };
                let top = floor + fl.y0 + (fl.y1 - fl.y0) * (i + 1) as f32 / n as f32;
                put_box(pt, "stair", r, top - 0.2, top, [0.6, 0.5, 0.4], 0.0, true);
            }
        }
        for l in &s.landings {
            put_box(pt, "stair", l.rect, floor + l.y - 0.2, floor + l.y, [0.6, 0.5, 0.4], 0.0, true);
        }
        for r in &s.railings {
            let a = w2(r.from[0], r.from[2]);
            let b = w2(r.to[0], r.to[2]);
            pt.beam("railing", Vec3::new(a.x, floor + r.from[1], a.y), Vec3::new(b.x, floor + r.to[1], b.y), 0.06, 0.06, [0.3, 0.25, 0.2], false);
        }
    }
    if roof {
        pt.shell = true;
        let top = floor + p.floors as f32 * p.floor_height_m;
        put_box(pt, "roof", [0.0, 0.0, p.width, p.depth], top - SLAB, top, [0.45, 0.35, 0.3], 0.0, true);
    }
}

fn pt_colour(kind: &str) -> [f32; 3] {
    match kind {
        "fixture" => [0.95, 0.95, 0.97],
        "appliance" => [0.8, 0.8, 0.82],
        "hearth" => [0.4, 0.3, 0.25],
        "decor" => [0.7, 0.3, 0.3],
        "bed" => [0.75, 0.7, 0.85],
        "seat" | "seating" => [0.5, 0.35, 0.25],
        "storage" => [0.55, 0.4, 0.28],
        _ => [0.6, 0.45, 0.3],
    }
}

// ------------------------------------------------------------------ roads

pub fn plan_road(e: &mut Engine, p: &Value) -> Result<Value, String> {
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
        let plan = SettlementPlan { roads: vec![road], stats: json!({"era": rs.era, "region": rs.region}), ..empty_plan() };
        let (stamps, trees) = prepare_ground(e, &plan, true)?;
        let (ids, skipped) = build_settlement(e, &plan, &name, p.get("max_entities").and_then(|v| v.as_u64()).unwrap_or(2000) as usize, p.get("field_planes").and_then(|v| v.as_bool()).unwrap_or(false));
        let mut plans = PLANS.lock().unwrap_or_else(|e| e.into_inner());
        let mut key = name.clone();
        let mut suffix = 1;
        while plans.contains_key(&key) {
            suffix += 1;
            key = format!("{name}-{suffix}");
        }
        out["built"] = json!({"entities": ids.len(), "skipped": skipped, "tag": format!("settlement:{name}"), "plan": key, "terrain_edits": stamps.len()});
        plans.insert(key, Arc::new(Stored { plan, params: p.clone(), entities: ids, stamps, trees }));
        bump();
    }
    Ok(out)
}

fn empty_plan() -> SettlementPlan {
    SettlementPlan { rules: String::new(), label: String::new(), seed: 0, centre: [0.0; 2], radius_m: 0.0, population: 0, households: 0, housed_households: 0, pattern: String::new(), squares: vec![], roads: vec![], walls: vec![], plots: vec![], buildings: vec![], features: vec![], fields: vec![], notes: vec![], stats: Value::Null }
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
fn send_nav(e: &mut Engine, nav: &Value) -> Value {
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
    let reqs = city::requests(p, water_near)?;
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
    };
    // replace an earlier city of this name
    let _ = clear_city(e, &json!({"name": name}));
    let plan = {
        let g = EngineGround(e);
        city::plan_city(&g, &prof, &reqs, &opt)?
    };
    let build = p.get("build").and_then(|v| v.as_bool()).unwrap_or(false);
    let clear_veg = p.get("clear_vegetation").and_then(|v| v.as_bool()).unwrap_or(true);
    let total_budget = budget(e, p.get("max_entities").and_then(|v| v.as_u64()).map(|v| v as usize).unwrap_or(ENTITY_LIMIT));
    let mut plans: Vec<String> = vec![];
    let mut built: Vec<Value> = vec![];
    let mut entities_total = 0usize;
    let mut nav_places: Vec<Value> = vec![];
    // arterials first: the roads between districts matter more than one more house
    let art_key = format!("{name}/arterials");
    let art_plan = SettlementPlan { roads: plan.arterials.clone(), stats: json!({"era": prof.era, "region": prof.region}), label: "Arterial roads".into(), ..empty_plan() };
    let mut art_ids = vec![];
    let mut art_trees = vec![];
    let mut art_stamps = vec![];
    if build && !art_plan.roads.is_empty() {
        (art_stamps, art_trees) = prepare_ground(e, &art_plan, clear_veg)?;
        art_ids = build_settlement(e, &art_plan, &art_key, total_budget / 8, false).0;
        entities_total += art_ids.len();
    }
    let n_buildings: usize = plan.districts.iter().map(|d| d.plan.buildings.len() + d.plan.features.len() + 1).sum::<usize>().max(1);
    let left_after_roads = total_budget.saturating_sub(entities_total);
    let mut summaries = vec![];
    for d in &plan.districts {
        let key = city::district_key(&name, &d.name);
        let def = city::def_for(&d.kind, &prof.era).unwrap_or_default();
        let params = json!({"era": prof.era, "region": prof.region, "wealth": d.wealth, "settlement": def.get("settlement").and_then(|v| v.as_str()).unwrap_or("town"), "city": name, "district": d.name, "kind": d.kind});
        let mut ids = vec![];
        let (mut stamps, mut trees) = (vec![], vec![]);
        let mut sum = city::district_summary(d);
        if build {
            (stamps, trees) = prepare_ground(e, &d.plan, clear_veg)?;
            let share = (d.plan.buildings.len() + d.plan.features.len() + 1) as f32 / n_buildings as f32;
            let (b, skipped) = build_settlement(e, &d.plan, &key, ((left_after_roads as f32 * share) as usize).max(50), p.get("field_planes").and_then(|v| v.as_bool()).unwrap_or(false));
            sum["entities"] = json!(b.len());
            if !skipped.is_empty() {
                sum["skipped"] = json!(skipped);
            }
            entities_total += b.len();
            ids = b;
        }
        sum["plan"] = json!(key);
        built.push(json!({"district": d.name, "entities": ids.len()}));
        nav_places.push(json!({"name": d.name, "kind": "district", "pos": d.centre}));
        summaries.push(sum);
        PLANS.lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone(), Arc::new(Stored { plan: d.plan.clone(), params, entities: ids, stamps, trees }));
        plans.push(key);
    }
    PLANS.lock().unwrap_or_else(|e| e.into_inner()).insert(art_key.clone(), Arc::new(Stored { plan: art_plan, params: json!({"era": prof.era, "region": prof.region, "wealth": prof.wealth, "settlement": "city"}), entities: art_ids, stamps: art_stamps, trees: art_trees }));
    plans.push(art_key);
    bump();
    let jobs: u32 = plan.districts.iter().flat_map(|d| d.plan.buildings.iter()).map(|b| b.jobs).sum();
    let households: u32 = plan.districts.iter().map(|d| d.plan.housed_households).sum();
    let buildings: usize = plan.districts.iter().map(|d| d.plan.buildings.len()).sum();
    let mut out = json!({
        "name": name,
        "label": plan.label,
        "centre": plan.centre,
        "seed": plan.seed,
        "interpreted": info,
        "districts": summaries,
        "arterials": plan.arterials.iter().map(|r| json!({"class": r.class, "length_m": r.length_m.round(), "bridges": r.structures.iter().filter(|s| s.kind == "bridge").count()})).collect::<Vec<_>>(),
        "totals": {"buildings": buildings, "jobs": jobs, "housed_households": households, "population": plan.districts.iter().map(|d| d.plan.population).sum::<u32>()},
        "plans": plans,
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
    CITIES.lock().unwrap_or_else(|e| e.into_inner()).insert(name, Arc::new(CityRecord { plans: out["plans"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default(), summary }));
    Ok(out)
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
mod road_tests {
    use super::*;
    use crate::architect::{grading, junctions, kit, roads::{Road, Structure}, terrain::Flat};

    fn extend(mut roads: [Road; 2]) -> [Road; 2] {
        junctions::reach_roads(&mut roads, &[], &Flat { h: 60.0, water: 40.0 });
        roads
    }

    fn street(a: Vec2, b: Vec2) -> Road {
        let rs = Library::get().resolve(&Default::default()).unwrap();
        let ground = Flat { h: 60.0, water: 40.0 };
        let router = Router { g: &ground, rs: &rs, seed: 1 };
        let mut r = router.build(1, &rs.roads.street_class, &[a, b], "test").unwrap();
        r.width_m = 10.0;
        r.sidewalk_m = 2.0;
        r
    }

    fn main_road() -> Road {
        street(-Vec2::X * 50.0, Vec2::X * 50.0)
    }

    #[test]
    fn extend_only_towards_an_at_grade_street() {
        for gap in [0.0, 4.0, 15.0, 15.5] {
            let mut side = street(Vec2::Y * (5.0 + gap), Vec2::Y * 80.0);
            side.structures.push(Structure { kind: "bridge".into(), from_m: 35.0, to_m: 45.0, max_m: 3.0 });
            let joined = extend([main_road(), side]);
            let extra = if gap <= 15.0 { gap + 5.0 } else { 0.0 };
            assert!((joined[1].points[0][2] - (gap + 5.0 - extra)).abs() < 0.001);
            assert!((joined[1].structures[0].from_m - 35.0 - extra).abs() < 0.001);
        }
        let parallel = street(Vec2::new(-20.0, 9.0), Vec2::new(20.0, 9.0));
        let mut elevated = street(Vec2::Y * 60.0, Vec2::Y * 9.0);
        elevated.points.last_mut().unwrap()[1] += 6.0;
        for r in [parallel, elevated] {
            assert_eq!(extend([main_road(), r.clone()])[1].points, r.points);
        }
    }

    #[test]
    fn extended_t_on_a_slope_shares_the_graded_surface() {
        struct Slope;
        impl Ground for Slope {
            fn height(&self, x: f32, z: f32) -> f32 { 80.0 + 0.04 * x + 0.06 * z }
            fn water_level(&self) -> f32 { 40.0 }
        }
        let rs = Library::get().resolve(&Default::default()).unwrap();
        let router = Router { g: &Slope, rs: &rs, seed: 1 };
        let make = |a, b| {
            let mut road = router.build(1, &rs.roads.street_class, &[a, b], "test").unwrap();
            road.width_m = 10.0;
            road.sidewalk_m = 2.0;
            road
        };
        let mut roads = [make(-Vec2::X * 90.0, Vec2::X * 90.0), make(Vec2::Y * 17.0, Vec2::Y * 100.0)];
        junctions::reach_roads(&mut roads, &[], &Slope);
        grading::join(&mut roads.iter_mut().collect::<Vec<_>>());
        let [host, arm] = roads.each_ref().map(Bed::new);
        let level = host.sample(90.0).y;
        assert_eq!(arm.sample(0.0).y, level);
        assert!(arm.sample(80.0).y > level + 1.0);
        let offsets = kit::road_offsets(10.0, 2.0);
        let ground = |x, z| Slope.height(x, z);
        let p = road_row(&host, 87.0, &offsets, &ground)[7];
        let q = road_row(&arm, 3.0, &offsets, &ground)[7];
        assert!(p.distance(q) < 0.001 && (p.y - level).abs() < 0.001);
        for r in &roads {
            assert!(r.steepest_pct <= r.max_grade_pct + 0.01);
            assert_eq!(r.ground.len(), r.points.len());
            assert_eq!(r.water.len(), r.points.len());
            assert_eq!(r.junction.len(), r.points.len());
        }
        let edits = road_edits(&roads[1..], "Terra", &Slope);
        assert!(edits[0].z.abs() < 0.001 && (edits[0].height + PAVEMENT - level).abs() < 0.001);
    }

    #[test]
    fn t_mouth_is_asphalt_with_matching_round_returns() {
        let mut roads = extend([main_road(), street(Vec2::Y * 9.0, Vec2::Y * 65.0)]);
        let flat = |_, _| 60.0;
        grading::join(&mut roads.iter_mut().collect::<Vec<_>>());
        let beds = roads.each_ref().map(Bed::new);
        let offsets = kit::road_offsets(10.0, 2.0);
        let row = |k, s| road_row(&beds[k], s, &offsets, &flat);
        let centre = row(0, 50.0);
        assert!(centre[7..].iter().all(|p| *p == centre[7]));
        assert!(centre[2].y > centre[3].y + 0.14, "far kerb stays up");
        assert!(row(1, 0.0)[5].distance(centre[5]) < 0.02);
        for (s, j) in [(47.0, 7), (53.0, 3)] {
            let p = row(0, s)[7];
            assert!(p.distance(row(1, 3.0)[j]) < 0.02);
            let radius = Vec2::new(p.x.abs() - 6.5, p.z - 6.5).length();
            assert!((radius - 3.5).abs() < 0.001);
        }
        let dist = beds[0].rows();
        let rows = dist.iter().map(|&s| row(0, s).iter().map(|v| v.to_array()).collect()).collect();
        let mesh = kit::road(&kit::RoadSpec { width: 10.0, sidewalk: 2.0, lanes: 2, surface: "asphalt".into(), rows, dist, offsets, ..Default::default() }, "");
        assert!(mesh.vertices.iter().any(|v| v.flags & 255 == kit::M_CURB));
        for v in &mesh.vertices {
            if v.pos[0].abs() < 2.99 && v.pos[2] > 0.0 {
                assert_eq!(v.flags & 255, kit::M_ASPHALT);
                let layer = (v.flags >> 20) & 255;
                assert_eq!(layer & 15, 0, "no lane paint across the mouth");
                assert_ne!(layer >> 4, 0, "keep the asphalt width for shading");
            }
        }
    }

    #[test]
    fn elevated_crossing_keeps_its_clearance_and_kerbs() {
        let mut roads = [main_road(), street(-Vec2::Y * 50.0, Vec2::Y * 50.0)];
        for p in &mut roads[1].points {
            p[1] += 6.0;
        }
        grading::join(&mut roads.iter_mut().collect::<Vec<_>>());
        assert!(roads.iter().all(|r| r.mouths.is_empty() && !r.junction.contains(&true)));
        assert_eq!(Bed::new(&roads[1]).sample(50.0).y, 66.0);
    }

    #[test]
    fn through_crossing_opens_all_four_arms_unless_bridged() {
        let mut roads = [main_road(), street(Vec2::new(-30.0, -40.0), Vec2::new(30.0, 40.0))];
        grading::join(&mut roads.iter_mut().collect::<Vec<_>>());
        let beds = roads.each_ref().map(Bed::new);
        for b in &beds {
            assert_eq!(b.road.mouths.len(), 2);
            for side in [-1.0, 1.0] {
                assert!(b.edge(50.0, side).open);
                assert!(!b.edge(65.0, side).open);
            }
        }
        roads[0].structures.push(Structure { kind: "bridge".into(), from_m: 40.0, to_m: 60.0, max_m: 5.0 });
        grading::join(&mut roads.iter_mut().collect::<Vec<_>>());
        assert!(roads.iter().all(|b| b.mouths.is_empty()));
    }
}
