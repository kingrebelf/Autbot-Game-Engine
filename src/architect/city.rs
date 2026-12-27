//! Cities: several districts, each with its own identity, laid out round a centre and joined by arterial roads.
//!
//! A district is a settlement of its own (`settlement::generate`) whose rules come from
//! `rules/architect/districts.json`: the settlement kind, wealth and population of the district, its homes and
//! its workplaces (offices downtown, warehouses and rail yards in the industrial estate, hangars at the airport).
//! Districts are placed deterministically on rings round the centre without overlapping, avoiding water (the
//! waterfront looks for it), and anything one district would build on another's roads or buildings is dropped.

use super::geom::{self, Obb, Rng};
use super::grade::{self, Graded};
use super::roads::{CostField, Road, Router};
use super::rules::{Landmark, RuleSet};
use super::settlement::{generate, Options, SettlementPlan};
use super::terrain::{Ground, HeightCache};
use super::{merge, Library, Profile};
use glam::Vec2;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::OnceLock;

const DISTRICTS: &str = include_str!("../../rules/architect/districts.json");

/// The district rule file (a `rules/architect/districts.json` next to the executable replaces it).
pub fn defs() -> &'static Value {
    static D: OnceLock<Value> = OnceLock::new();
    D.get_or_init(|| serde_json::from_str(&super::read_override("districts.json", DISTRICTS)).expect("rules/architect/districts.json"))
}

pub fn kinds() -> Vec<String> {
    defs()["kinds"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default()
}

/// One district asked for.
#[derive(Clone, Debug, Default)]
pub struct DistrictReq {
    pub kind: String,
    pub name: Option<String>,
    pub wealth: Option<String>,
    pub population: Option<u32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct District {
    pub name: String,
    pub kind: String,
    pub label: String,
    pub wealth: String,
    pub centre: [f32; 2],
    /// Radius reserved for it in the layout.
    pub radius_m: f32,
    pub population: u32,
    pub plan: SettlementPlan,
}

#[derive(Clone, Debug, Serialize)]
pub struct CityPlan {
    pub label: String,
    pub centre: [f32; 2],
    pub seed: u64,
    pub districts: Vec<District>,
    /// Arterial roads and highways between district centres.
    pub arterials: Vec<Road>,
    pub notes: Vec<String>,
    /// How the land under the whole city is shaped (`grade`).
    #[serde(skip)]
    pub discs: Vec<super::grade::Disc>,
}

/// The district's definition with the era's block applied (fields of the block replace the base fields).
pub fn def_for(kind: &str, era: &str) -> Result<Value, String> {
    let d = defs();
    let Some(base) = d["kinds"].get(kind) else {
        let ks = kinds();
        return Err(format!("unknown district kind '{kind}'{}. Choose from: {}", super::did_you_mean(kind, ks.iter().map(|s| s.as_str())), ks.join(", ")));
    };
    let mut v = base.clone();
    if let Some(block) = d["era_blocks"].get(era).and_then(|b| b.as_str()).and_then(|b| base["by_era"].get(b)) {
        if let (Some(o), Some(b)) = (v.as_object_mut(), block.as_object()) {
            for (k, x) in b {
                o.insert(k.clone(), x.clone());
            }
        }
    }
    Ok(v)
}

/// Districts from tool parameters: `districts: [{kind, wealth?, population?, name?}]`, else the kinds named in
/// `describe`, else a full city. `water_near` says whether the default set gets a waterfront.
pub fn requests(p: &Value, water_near: bool) -> Result<Vec<DistrictReq>, String> {
    if let Some(a) = p.get("districts").and_then(|v| v.as_array()) {
        let mut out = vec![];
        for d in a {
            let (kind, o) = match d {
                Value::String(s) => (s.clone(), &Value::Null),
                Value::Object(_) => (d.get("kind").and_then(|k| k.as_str()).ok_or("each district needs a kind")?.to_string(), d),
                _ => return Err("districts: each entry is a kind name or {kind, wealth?, population?, name?}".into()),
            };
            // (a port is not a district: plan_city makes it a site by the shore)
            if kind != "port" {
                def_for(&kind, "modern")?;
            }
            out.push(DistrictReq {
                kind,
                name: o.get("name").and_then(|v| v.as_str()).map(String::from),
                wealth: o.get("wealth").and_then(|v| v.as_str()).map(String::from),
                population: o.get("population").and_then(|v| v.as_u64()).map(|v| v as u32),
            });
        }
        if out.is_empty() {
            return Err("districts is empty".into());
        }
        return Ok(out);
    }
    if let Some(text) = p.get("describe").and_then(|v| v.as_str()) {
        let t = format!(" {} ", text.to_lowercase().replace([',', '.', ';', '!', '?', '(', ')'], " "));
        let mut out = vec![];
        for k in kinds() {
            let def = &defs()["kinds"][&k];
            let mut words: Vec<String> = def["keywords"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            words.push(k.clone());
            if words.iter().any(|w| t.contains(&format!(" {w} "))) {
                out.push(DistrictReq { kind: k.clone(), ..Default::default() });
            }
        }
        if [" port ", " harbour ", " harbor ", " docks ", " seaport ", " shipyard "].iter().any(|w| t.contains(w)) {
            out.push(DistrictReq { kind: "port".into(), ..Default::default() });
        }
        if !out.is_empty() {
            if !out.iter().any(|d| d.kind == "downtown") {
                out.insert(0, DistrictReq { kind: "downtown".into(), ..Default::default() });
            }
            if !out.iter().any(|d| d.kind == "residential") {
                out.push(DistrictReq { kind: "residential".into(), ..Default::default() });
            }
            return Ok(out);
        }
    }
    let mut out: Vec<DistrictReq> = vec![];
    let mut add = |k: &str, w: Option<&str>| out.push(DistrictReq { kind: k.into(), wealth: w.map(String::from), ..Default::default() });
    add("downtown", None);
    add("residential", Some("affluent"));
    add("residential", Some("middle"));
    add("residential", Some("working"));
    add("shopping", None);
    add("industrial", None);
    if water_near {
        add("waterfront", None);
        add("port", None);
    }
    add("parks", None);
    add("construction", None);
    add("rural", None);
    if p.get("airport").and_then(|v| v.as_bool()).unwrap_or(true) {
        add("airport", None);
    }
    Ok(out)
}

/// The resolved rules of one district, and its definition.
pub fn district_rules(base: &Profile, req: &DistrictReq) -> Result<Option<(RuleSet, Value)>, String> {
    let def = def_for(&req.kind, &base.era)?;
    let too_early = def.get("needs").and_then(|v| v.as_str()).is_some_and(|c| !super::epoch::has(base.technology, c));
    if too_early || def.get("skip").and_then(|v| v.as_bool()).unwrap_or(false) {
        return Ok(None);
    }
    // a district is as big as asked: the settlement kind's population range does not apply
    let mut over = json!({"population": {"range": [1, 50_000_000]}});
    merge(&mut over, &def.get("rules").cloned().unwrap_or_else(|| json!({})));
    // (what holds in one era alone, such as streets with parking lanes)
    if let Some(o) = def.get("rules_in").and_then(|r| r.get(&base.era)) {
        merge(&mut over, o);
    }
    if !base.overrides.is_null() {
        merge(&mut over, &base.overrides);
    }
    let prof = Profile {
        era: base.era.clone(),
        region: base.region.clone(),
        wealth: req.wealth.clone().or_else(|| def.get("wealth").and_then(|v| v.as_str()).map(String::from)).unwrap_or_else(|| base.wealth.clone()),
        settlement: def.get("settlement").and_then(|v| v.as_str()).unwrap_or("town").to_string(),
        year: base.year,
        technology: base.technology,
        overrides: over,
    };
    let mut rs = Library::get().resolve(&prof)?;
    let known = |rs: &RuleSet, k: &str| rs.buildings.contains_key(k) && super::epoch::allows(rs.technology, k);
    let swap = |rs: &RuleSet, k: &str| rs.substitute.get(k).cloned().unwrap_or_else(|| k.to_string());
    if let Some(h) = def.get("housing").and_then(|v| v.as_object()) {
        let mix: std::collections::BTreeMap<String, f32> = h.iter().map(|(k, w)| (swap(&rs, k), w.as_f64().unwrap_or(0.0) as f32)).filter(|(k, w)| *w > 0.0 && known(&rs, k)).collect();
        if !mix.is_empty() {
            for t in super::TIERS {
                rs.housing.insert(t.to_string(), mix.clone());
            }
        }
    }
    if let Some(w) = def.get("workplaces").and_then(|v| v.as_object()) {
        rs.district.workplaces = w.iter().map(|(k, x)| (swap(&rs, k), x.as_f64().unwrap_or(0.0) as f32)).filter(|(k, x)| *x > 0.0 && known(&rs, k)).collect();
        rs.district.workplace_share = def.get("workplace_share").and_then(|v| v.as_f64()).unwrap_or(0.3) as f32;
        rs.district.max_workplaces = def.get("max_workplaces").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        rs.district.prefers = def.get("prefers").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    }
    if let Some(c) = def.get("civic").and_then(|v| v.as_array()) {
        let keep: Vec<String> = c.iter().filter_map(|x| x.as_str()).map(|k| swap(&rs, k)).collect();
        rs.civic.retain(|r| keep.contains(&r.building));
    }
    if let Some(l) = def.get("landmarks") {
        let mut ls: Vec<Landmark> = serde_json::from_value(l.clone()).map_err(|e| format!("districts.json {}: landmarks: {e}", req.kind))?;
        for x in ls.iter_mut() {
            x.building = swap(&rs, &x.building);
        }
        ls.retain(|x| known(&rs, &x.building));
        rs.landmarks = ls;
    }
    rs.id = format!("{}+district:{}", rs.id, req.kind);
    rs.label = format!("{} ({})", def["label"].as_str().unwrap_or(&req.kind), rs.label);
    Ok(Some((rs, def)))
}

/// People in a district: asked for, else the kind's default.
pub fn district_population(req: &DistrictReq, def: &Value, scale: f32) -> u32 {
    req.population.unwrap_or_else(|| ((def.get("population").and_then(|v| v.as_u64()).unwrap_or(1000) as f32) * scale).round().max(20.0) as u32)
}

/// The ground a district takes: its built-up radius as the generator sizes it, plus room to spread.
pub fn district_radius(rs: &RuleSet, def: &Value, pop: u32) -> f32 {
    let area_ha = pop as f32 / rs.population.density_per_ha.max(1.0);
    let mut r = (area_ha * 10_000.0 / std::f32::consts::PI).sqrt().max(25.0);
    if !rs.district.workplaces.is_empty() {
        r /= (1.0 - rs.district.workplace_share.clamp(0.0, 0.95)).sqrt();
    }
    // the generator lets a place spread up to half again its radius to house everyone
    let mut out = (r * 1.3).max(def.get("min_radius_m").and_then(|v| v.as_f64()).unwrap_or(150.0) as f32);
    // an airfield is laid out beyond the built-up area: keep its runway inside the district's ground
    for l in &rs.landmarks {
        if let Some(len) = rs.buildings.get(&l.building).and_then(|b| b.form_params.get("runway_m")).copied() {
            out = out.max(r * 1.15 + len * 1.05 + 150.0);
        }
    }
    out.min(4000.0)
}

/// The same for a district of which at most `max_buildings` are planned.
fn ground_for(rs: &RuleSet, def: &Value, pop: u32, max_buildings: usize) -> f32 {
    let all = district_radius(rs, def, pop);
    if rs.landmarks.iter().any(|l| rs.buildings.get(&l.building).is_some_and(|b| b.form_params.contains_key("runway_m"))) {
        return all;
    }
    let least = def.get("min_radius_m").and_then(|v| v.as_f64()).unwrap_or(150.0) as f32;
    all.min((super::settlement::core_radius(rs, pop, max_buildings) * 1.3).max(least))
}

/// Where a district wants to be, inner first.
pub fn ring_rank(ring: &str) -> u32 {
    match ring {
        "core" => 0,
        "water" => 1,
        "inner" => 2,
        "outer" => 3,
        _ => 4,
    }
}

/// Share of points over a disc that are under water, and whether water lies just beyond its edge.
fn water_share(g: &dyn Ground, c: Vec2, r: f32) -> (f32, bool) {
    let mut wet = 0;
    let mut n = 0;
    for i in -2..=2 {
        for j in -2..=2 {
            let q = c + Vec2::new(i as f32, j as f32) * r * 0.38;
            if q.distance(c) > r {
                continue;
            }
            n += 1;
            wet += g.is_water(q.x, q.y) as i32;
        }
    }
    let shore = (0..12).any(|k| {
        let a = k as f32 / 12.0 * std::f32::consts::TAU;
        let q = c + Vec2::new(a.cos(), a.sin()) * r * 1.25;
        g.is_water(q.x, q.y)
    });
    (wet as f32 / n.max(1) as f32, shore)
}

/// How uneven a disc is (height range over a few points).
fn relief(g: &dyn Ground, c: Vec2, r: f32) -> f32 {
    let mut lo = f32::MAX;
    let mut hi = f32::MIN;
    for k in 0..9 {
        let q = if k == 0 { c } else {
            let a = k as f32 / 8.0 * std::f32::consts::TAU;
            c + Vec2::new(a.cos(), a.sin()) * r * 0.7
        };
        let h = g.height(q.x, q.y);
        lo = lo.min(h);
        hi = hi.max(h);
    }
    hi - lo
}

/// Gap between neighbouring districts (room for the arterial roads).
pub const DISTRICT_GAP_M: f32 = 40.0;

/// Place discs of the given radii round `centre` without overlap: (ring, radius, needs water). Returns the centres
/// in the input order. All keep off the ground that is `taken`. Deterministic for a seed.
pub fn layout(g: &dyn Ground, centre: Vec2, items: &[(String, f32, bool)], taken: &[(Vec2, f32)], seed: u64) -> Vec<Vec2> {
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&i| ring_rank(&items[i].0));
    let mut rng = Rng::new(seed ^ 0xC17E);
    let mut out = vec![Vec2::ZERO; items.len()];
    let mut placed: Vec<(Vec2, f32)> = vec![];
    for (n, &i) in order.iter().enumerate() {
        let (ring, r, wants_water) = (&items[i].0, items[i].1, items[i].2);
        if n == 0 {
            // the first (the core, when there is one) stands on the centre, or the driest spot near it
            let mut best = (f32::MAX, centre);
            for k in 0..17 {
                let q = if k == 0 { centre } else {
                    let a = k as f32 / 8.0 * std::f32::consts::TAU;
                    centre + Vec2::new(a.cos(), a.sin()) * r * if k > 8 { 0.3 } else { 0.6 }
                };
                let (w, _) = water_share(g, q, r);
                let on: f32 = taken.iter().map(|(c, t)| ((t + r - c.distance(q)) / t.max(1.0)).clamp(0.0, 1.0)).sum();
                let s = w * 10.0 + on * 4.0 + q.distance(centre) / r.max(1.0) * 0.5;
                if s < best.0 {
                    best = (s, q);
                }
            }
            out[i] = best.1;
            placed.push((best.1, r));
            continue;
        }
        let extent = placed.iter().map(|(c, pr)| c.distance(centre) + pr).fold(0.0f32, f32::max);
        let d0 = match ring.as_str() {
            "edge" => extent + r + DISTRICT_GAP_M,
            "outer" => (extent * 0.6).max(r),
            _ => r,
        };
        let a0 = rng.f() * std::f32::consts::TAU;
        let free = |q: Vec2| placed.iter().chain(taken).all(|(c, pr)| c.distance(q) >= pr + r + DISTRICT_GAP_M);
        let mut fallback: Option<(f32, Vec2)> = None;
        let mut chosen = None;
        let mut d = d0;
        for _ring_step in 0..240 {
            let steps = 36;
            let mut best: Option<(f32, Vec2)> = None;
            for k in 0..steps {
                let a = a0 + k as f32 / steps as f32 * std::f32::consts::TAU;
                let q = centre + Vec2::new(a.cos(), a.sin()) * d;
                if !free(q) {
                    continue;
                }
                let (w, shore) = water_share(g, q, r);
                let rel = relief(g, q, r);
                let mut s = rel / r.max(1.0) * 4.0 + w * 6.0;
                let ok = if wants_water { shore && w < 0.5 } else { w < 0.25 };
                if wants_water && shore {
                    s -= 2.0;
                }
                if fallback.map(|f| s + d / 1000.0 < f.0).unwrap_or(true) {
                    fallback = Some((s + d / 1000.0, q));
                }
                if ok && best.map(|b| s < b.0).unwrap_or(true) {
                    best = Some((s, q));
                }
            }
            if let Some(b) = best {
                chosen = Some(b.1);
                break;
            }
            d += (r * 0.12).max(25.0);
        }
        let q = chosen.or(fallback.map(|f| f.1)).unwrap_or_else(|| centre + Vec2::new(d, 0.0));
        out[i] = q;
        placed.push((q, r));
    }
    out
}

fn slug(s: &str) -> String {
    s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>().trim_matches('_').to_string()
}

/// The plan key of a district of a city.
pub fn district_key(city: &str, district: &str) -> String {
    format!("{city}/{}", slug(district))
}

pub struct CityOptions {
    pub centre: Vec2,
    pub seed: u64,
    /// Scales every district's default population.
    pub population_scale: f32,
    /// Most buildings in any one district (bigger districts are planned as their core).
    pub max_buildings: usize,
    pub essentials_only: bool,
    /// Older places the city grows round: centre and radius.
    pub taken: Vec<(Vec2, f32)>,
    /// Older towns whose streets the arterials lead on to.
    pub older: Vec<Older>,
}

/// A town that was there before the city.
#[derive(Clone, Debug)]
pub struct Older {
    pub name: String,
    pub centre: Vec2,
    pub radius: f32,
    pub plan: std::sync::Arc<SettlementPlan>,
}

/// Farthest an older town may lie from a district and still be a part of the city.
pub const QUARTER_GAP_M: f32 = 400.0;

/// How far a place reaches with its last house, field and road.
pub fn whole_radius(plan: &SettlementPlan) -> f32 {
    let c = Vec2::from(plan.centre);
    let roads = plan.roads.iter().flat_map(|r| r.points.iter().map(move |p| Vec2::new(p[0], p[2]).distance(c) + r.width_m * 0.5));
    let rest = plan.buildings.iter().map(|b| b.obb).chain(plan.fields.iter().map(|f| f.obb)).map(|o| o.c.distance(c) + o.half.length());
    roads.chain(rest).fold(plan.radius_m, f32::max)
}

/// Where the heart of a city would stand, and how much ground it takes: what is there has to make way.
pub fn heart(g: &dyn Ground, base: &Profile, reqs: &[DistrictReq], opt: &CityOptions) -> Result<Option<(Vec2, f32)>, String> {
    let mut items = vec![];
    for r in reqs {
        if let Some((rs, def)) = district_rules(base, r)? {
            let rad = ground_for(&rs, &def, district_population(r, &def, opt.population_scale), opt.max_buildings);
            items.push((def["ring"].as_str().unwrap_or("inner").to_string(), rad, false));
        }
    }
    let first = items.iter().enumerate().min_by_key(|(_, i)| ring_rank(&i.0)).map(|(k, _)| k);
    Ok(first.map(|k| (layout(g, opt.centre, &items[k..=k], &opt.taken, opt.seed)[0], items[k].1)))
}

/// Plan a whole city on the ground.
pub fn plan_city(g: &dyn Ground, base: &Profile, reqs: &[DistrictReq], opt: &CityOptions) -> Result<CityPlan, String> {
    let mut notes = vec![];
    // resolve every district first: its rules decide its size
    let mut prepared: Vec<(DistrictReq, RuleSet, Value, u32, f32)> = vec![];
    for r in reqs {
        match district_rules(base, r)? {
            Some((rs, def)) => {
                let pop = district_population(r, &def, opt.population_scale);
                let rad = ground_for(&rs, &def, pop, opt.max_buildings);
                prepared.push((r.clone(), rs, def, pop, rad));
            }
            None => notes.push(format!("No {} district in the {} era.", r.kind, base.era)),
        }
    }
    // the skyline is the whole city's, not that of the few thousand who live in its centre
    let people: u32 = prepared.iter().map(|p| p.3).sum();
    prepared.iter_mut().for_each(|p| p.1.skyline.city_population = people);
    if prepared.is_empty() {
        return Err("no district can be planned for this era".into());
    }
    let item = |d: &Value, r: f32| (d["ring"].as_str().unwrap_or("inner").to_string(), r, d.get("needs_water").and_then(|v| v.as_bool()).unwrap_or(false));
    let items: Vec<(String, f32, bool)> = prepared.iter().map(|(_, _, d, _, r)| item(d, *r)).collect();
    let mut centres = layout(g, opt.centre, &items, &opt.taken, opt.seed);
    // names: the kind's list in turn, never twice
    let mut used: Vec<String> = vec![];
    let mut named = vec![];
    for (i, (req, _, def, _, _)) in prepared.iter().enumerate() {
        let names: Vec<String> = def["names"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        let name = req.name.clone().unwrap_or_else(|| {
            names.iter().find(|n| !used.contains(n)).cloned().unwrap_or_else(|| format!("{} {}", def["label"].as_str().unwrap_or(&req.kind), i + 1))
        });
        used.push(name.clone());
        named.push(name);
    }
    // one shape of the land for the whole city, so districts and the roads between them meet at one height
    let shape = |centres: &[Vec2], radii: &[f32]| {
        let areas: Vec<(Vec2, f32)> = centres.iter().zip(radii).map(|(c, r)| (*c, r + 30.0)).collect();
        grade::plan(g, &areas, grade::limit("grid"), grade::most("grid"))
    };
    let plan_all = |centres: &[Vec2], radii: &[f32], g: &dyn Ground| -> Vec<SettlementPlan> {
        let one = |i: usize| {
            let (req, rs, _, pop, _) = &prepared[i];
            generate(g, rs, &Options {
                centre: centres[i],
                population: Some(*pop),
                seed: opt.seed.wrapping_mul(31).wrapping_add(i as u64 * 7919 + 1),
                find_site: false,
                max_buildings: opt.max_buildings.max(10),
                essentials_only: opt.essentials_only && req.kind != "rural",
                graded: true,
                district: named[i].clone(),
                // half the gap between two districts is each one's own
                taken: opt.taken.iter().map(|(c, r)| (*c, r + 10.0)).chain((0..prepared.len()).filter(|k| *k != i).map(|k| (centres[k], radii[k] + DISTRICT_GAP_M * 0.4))).collect(),
            })
        };
        (0..prepared.len()).map(one).collect()
    };
    // The first plans show how much ground each district really takes; the city is then set out again with those
    // sizes, so its districts stand against each other instead of lying apart like villages.
    let mut radii: Vec<f32> = prepared.iter().map(|p| p.4).collect();
    let mut shaped = shape(&centres, &radii);
    let mut plans = plan_all(&centres, &radii, &Graded::new(g, shaped.as_ref().map_or(&[], |s| &s.discs)));
    if prepared.len() > 1 {
        for (i, plan) in plans.iter().enumerate() {
            // (one that found no land here says nothing about its size)
            let settled = plan.housed_households * 3 > plan.households || plan.buildings.len() > 60;
            if settled {
                radii[i] = built_radius(plan, centres[i]).clamp(60.0, radii[i].max(60.0));
            }
        }
        let items: Vec<(String, f32, bool)> = prepared.iter().zip(&radii).map(|(p, r)| item(&p.2, *r)).collect();
        centres = layout(g, opt.centre, &items, &opt.taken, opt.seed);
        shaped = shape(&centres, &radii);
        plans = plan_all(&centres, &radii, &Graded::new(g, shaped.as_ref().map_or(&[], |s| &s.discs)));
    }
    let discs = shaped.as_ref().map(|s| s.discs.clone()).unwrap_or_default();
    if let Some(s) = shaped {
        notes.push(format!("The land was graded for the streets: up to {:.0} m of cut and {:.0} m of fill.", s.cut, s.fill));
    }
    let land = g;
    let graded = Graded::new(g, &discs);
    let g: &dyn Ground = &graded;
    let mut districts = vec![];
    for (i, plan) in plans.into_iter().enumerate() {
        let (req, rs, def, pop, _) = &prepared[i];
        districts.push(District { name: named[i].clone(), kind: req.kind.clone(), label: def["label"].as_str().unwrap_or(&req.kind).to_string(), wealth: rs.wealth.clone(), centre: [geom::r2(centres[i].x), geom::r2(centres[i].y)], radius_m: geom::r2(radii[i]), population: *pop, plan });
    }
    // arterials: each district to the nearest one placed before it, and to its other neighbours, so the main roads
    // form loops and no district hangs on one road; highways when far
    let mut arterials: Vec<Road> = vec![];
    // (centre, radius, plan, name) of the districts and of the older towns among them
    let mut nodes: Vec<(Vec2, f32, &SettlementPlan, &str)> = districts.iter().map(|d| (Vec2::from(d.centre), d.radius_m, &d.plan, d.name.as_str())).collect();
    let near: Vec<&Older> = opt.older.iter().filter(|o| nodes.iter().any(|n| n.0.distance(o.centre) - n.1 - o.radius < QUARTER_GAP_M)).collect();
    nodes.extend(near.iter().map(|o| (o.centre, o.radius, &*o.plan, o.name.as_str())));
    let rs = Library::get().resolve(&Profile { settlement: "city".into(), overrides: base.overrides.clone(), ..base.clone() })?;
    if nodes.len() > 1 {
        let c = opt.centre;
        let half = nodes.iter().map(|d| d.0.distance(c) + d.1).fold(0.0f32, f32::max) + 300.0;
        let cache = HeightCache::new(g, c, half, (half / 600.0).clamp(2.0, 20.0));
        let router = Router { g: &cache, rs: &rs, seed: opt.seed };
        let mut order: Vec<usize> = (0..nodes.len()).collect();
        order.sort_by(|&a, &b| nodes[a].0.distance(c).total_cmp(&nodes[b].0.distance(c)));
        let at = |i: usize| nodes[i].0;
        let mut links: Vec<(usize, usize)> = vec![];
        for k in 1..order.len() {
            let i = order[k];
            let a = at(i);
            let j = order[..k].iter().copied().min_by(|&x, &y| (at(x).distance(a) - nodes[x].1).total_cmp(&(at(y).distance(a) - nodes[y].1))).unwrap();
            links.push((i, j));
        }
        for i in 0..nodes.len() {
            for j in 0..i {
                let (a, b) = (at(i), at(j));
                let gap = a.distance(b) - nodes[i].1 - nodes[j].1;
                // neighbours: nothing else stands between them (the circle over the line from one to the other is empty)
                let clear = (0..nodes.len()).all(|k| k == i || k == j || at(k).distance((a + b) * 0.5) >= a.distance(b) * 0.5);
                if gap < 500.0 && clear && !links.contains(&(i, j)) && !links.contains(&(j, i)) {
                    links.push((i, j));
                }
            }
        }
        for (i, j) in links {
            let (a, b) = (at(i), at(j));
            // from the way out of one district to the way into the other, so the road runs on from their own main
            // streets and goes round their houses
            let (pa, pb) = (gate(nodes[i].2, b), gate(nodes[j].2, a));
            let class = if pa.distance(pb) > 2500.0 && rs.roads.classes.contains_key("highway") { "highway".to_string() } else { rs.roads.arterial_class.clone() };
            // round the districts and older places in between, not through them
            let mut avoid = built_up(&nodes, pa, pb);
            for (k, &(c, r, ..)) in nodes.iter().enumerate() {
                let own = [(i, pa), (j, pb)].iter().filter(|(q, _)| *q == k).map(|(_, p)| c.distance(*p) - 12.0).fold(r, f32::min);
                avoid.push((c, own.max(0.0)));
            }
            avoid.extend(opt.taken.iter().filter(|(c, _)| nodes.iter().all(|n| n.0.distance(*c) > 1.0)).copied());
            let field = CostField { avoid, ..Default::default() };
            let line = match router.road(0, &class, pa, pb, &field, "arterial") {
                Ok(r) => r.xz(),
                Err(e) => {
                    notes.push(format!("No arterial from {} to {}: {e}", nodes[i].3, nodes[j].3));
                    continue;
                }
            };
            // where there is a road along the way already, that road is the way
            let there: Vec<(Vec<Vec2>, f32)> = arterials.iter().chain(nodes.iter().flat_map(|n| &n.2.roads)).filter(|r| r.class != "path").map(|r| (r.xz(), r.width_m)).collect();
            let width = rs.roads.classes.get(&class).map_or(12.0, |c| c.total_width());
            for part in new_ground(&line, width, &there) {
                // (one that leaves a road only to come back to it a few steps on leads nowhere)
                let (p, q) = (part[0], part[part.len() - 1]);
                if geom::poly_len(&part) < 80.0 && there.iter().any(|(l, w)| [p, q].iter().all(|v| geom::dist_point_poly(*v, l).0 < w * 0.5 + 1.0)) {
                    continue;
                }
                if let Ok(r) = router.build_line(arterials.len(), &class, &part, "arterial") {
                    arterials.push(r);
                }
            }
        }
    }
    // streets and arterials that stop just short of each other's middle go on to it, across the districts too
    let own = arterials.len();
    let counts: Vec<usize> = districts.iter().map(|d| d.plan.roads.len()).collect();
    let houses: Vec<super::settlement::Site> = districts.iter().flat_map(|d| d.plan.buildings.iter().cloned()).collect();
    let mut all = arterials;
    districts.iter_mut().for_each(|d| all.append(&mut d.plan.roads));
    super::junctions::reach_roads(&mut all, &houses, g);
    let solid = super::ends::solids(districts.iter().map(|d| &d.plan).chain(near.iter().map(|o| &*o.plan)));
    super::ends::gather(&mut all, g);
    super::ends::untangle(&mut all, &[], &solid, g);
    super::ends::ease_jogs(&mut all, &[], &solid, g);
    // streets that stop short of each other are joined, across the districts too; what still leads nowhere closes in a
    // turning place, and those that an arterial has come to open again
    let whose: Vec<Option<usize>> = std::iter::repeat_n(None, own).chain(counts.iter().enumerate().flat_map(|(i, n)| std::iter::repeat_n(Some(i), *n))).collect();
    let more = super::ends::link(&all, &|k| whose[k].map_or(&rs, |i| &prepared[i].1), &solid, g, opt.seed, own);
    if !more.is_empty() {
        notes.push(format!("{} street(s) were carried on to others near their ends.", more.len()));
    }
    let others: Vec<Road> = more.iter().chain(near.iter().flat_map(|o| &o.plan.roads)).cloned().collect();
    let mut was: Vec<_> = all.iter().map(|r| r.finish).collect();
    super::ends::close(&mut all, &others, &solid, g);
    // (what only a street over a cliff led to is not built)
    let stays: Vec<bool> = all.iter().map(|r| r.points.len() > 1).collect();
    let gone = |of: std::ops::Range<usize>| stays[of].iter().filter(|s| !**s).count();
    let mut from = own;
    let counts: Vec<usize> = counts.into_iter().map(|n| { from += n; n - gone(from - n..from) }).collect();
    let own = own - gone(0..own);
    let mut keep = stays.iter();
    was.retain(|_| *keep.next().unwrap());
    all.retain(|r| r.points.len() > 1);
    let mut rest = all.split_off(own);
    let mut arterials = all;
    arterials.extend(more);
    for (d, n) in districts.iter_mut().zip(counts) {
        let next = rest.split_off(n);
        d.plan.roads = std::mem::replace(&mut rest, next);
    }
    let mut roads: Vec<_> = arterials.iter_mut().chain(districts.iter_mut().flat_map(|d| &mut d.plan.roads)).collect();
    super::grading::join(&mut roads);
    // the land follows the finished streets, and the houses the land
    let discs = super::grade::follow(land, &discs, &roads.iter().map(|r| &**r).collect::<Vec<_>>());
    if !discs.is_empty() {
        let g = Graded::new(land, &discs);
        roads.iter_mut().for_each(|r| r.reground(&g));
        districts.iter_mut().for_each(|d| super::settlement::seat(&mut d.plan, &g));
    }
    let mut at = own;
    for d in &mut districts {
        let n = d.plan.roads.len();
        super::ends::follow_kerb(&mut d.plan.features, &d.plan.roads, &was[at..at + n]);
        at += n;
    }
    resolve_conflicts(&mut districts, &arterials, &mut notes);
    let label = format!("{}-district {} city", districts.len(), base.era.replace('_', " "));
    Ok(CityPlan { label, centre: [geom::r2(opt.centre.x), geom::r2(opt.centre.y)], seed: opt.seed, districts, arterials, notes, discs })
}

/// How far the built-up ground of a plan reaches from `c`: nearly all of its buildings, its airfields, half its fields.
fn built_radius(plan: &SettlementPlan, c: Vec2) -> f32 {
    let part = |mut v: Vec<f32>, q: f32| {
        v.sort_by(f32::total_cmp);
        v.get(((v.len() as f32 * q) as usize).min(v.len().saturating_sub(1))).copied().unwrap_or(0.0)
    };
    let homes = part(plan.buildings.iter().map(|b| b.obb.c.distance(c) + b.obb.half.min_element()).collect(), 0.97);
    let fields = part(plan.fields.iter().map(|f| f.obb.c.distance(c)).collect(), 0.5);
    let air = plan.features.iter().filter(|f| f.kind.contains("runway")).map(|f| Vec2::new(f.pos[0], f.pos[2]).distance(c) + f.size[0].max(f.size[2]) * 0.5).fold(0.0, f32::max);
    homes.max(fields).max(air) + 25.0
}

/// Where a road towards `to` leaves a district: the end of a street on that side, the wider the better, else the point
/// of its streets nearest to `to`.
fn gate(plan: &SettlementPlan, to: Vec2) -> Vec2 {
    let c = Vec2::from(plan.centre);
    let lines: Vec<(Vec<Vec2>, f32)> = plan.roads.iter().map(|r| (r.xz(), r.width_m)).filter(|(p, _)| p.len() > 1).collect();
    let free = |k: usize, e: Vec2| lines.iter().enumerate().all(|(j, (p, w))| j == k || p.windows(2).all(|s| geom::dist_point_seg(e, s[0], s[1]).0 > w * 0.5 + 3.0));
    let ends = lines.iter().enumerate().flat_map(|(k, (p, w))| [(k, p[0], *w), (k, p[p.len() - 1], *w)]);
    let out = (to - c).normalize_or(Vec2::X);
    ends.filter(|(k, e, _)| (*e - c).normalize_or(Vec2::ZERO).dot(out) > 0.35 && free(*k, *e))
        .min_by(|a, b| (a.1.distance(to) - a.2 * 12.0).total_cmp(&(b.1.distance(to) - b.2 * 12.0)))
        .map(|(_, e, _)| e)
        .or_else(|| lines.iter().flat_map(|(p, _)| p.iter().copied()).min_by(|a, b| a.distance(to).total_cmp(&b.distance(to))))
        .unwrap_or(c)
}

/// The parts of a line that lie on ground of their own: what runs along on a road that is there already is left out, and
/// the rest is led on to that road's middle.
fn new_ground(line: &[Vec2], width: f32, there: &[(Vec<Vec2>, f32)]) -> Vec<Vec<Vec2>> {
    const STEP: f32 = 4.0;
    let pts = geom::resample(line, STEP);
    let n = pts.len();
    if n < 2 {
        return vec![];
    }
    let (lo, hi) = pts.iter().fold((pts[0], pts[0]), |(a, b), p| (a.min(*p), b.max(*p)));
    let near: Vec<&(Vec<Vec2>, f32)> = there.iter().filter(|(p, _)| p.iter().any(|q| q.cmpgt(lo - 60.0).all() && q.cmplt(hi + 60.0).all())).collect();
    // the road under each point that goes its way
    let on: Vec<Option<Vec2>> = (0..n)
        .map(|i| {
            let dir = (pts[(i + 1).min(n - 1)] - pts[i.saturating_sub(1)]).normalize_or_zero();
            near.iter().find_map(|(p, w)| {
                let (d, s) = geom::dist_point_poly(pts[i], p);
                let (q, t) = geom::poly_at(p, s);
                (d < (w + width) * 0.5 + 3.0 && t.dot(dir).abs() > 0.8).then_some(q)
            })
        })
        .collect();
    let mut out: Vec<Vec<Vec2>> = vec![];
    let mut i = 0;
    while i < n {
        if on[i].is_some() {
            i += 1;
            continue;
        }
        let from = i;
        while i < n && on[i].is_none() {
            i += 1;
        }
        let mut part = pts[from..i].to_vec();
        if from > 0 {
            part.insert(0, on[from - 1].unwrap());
        }
        if i < n {
            part.push(on[i].unwrap());
        }
        for _ in 0..2 {
            unhook(&mut part);
            square_up(&mut part, width, &near);
            part.reverse();
        }
        // (a short piece that leaves a road only to come back to it is no road)
        if geom::poly_len(&part) > if from > 0 && i < n { 60.0 } else { 20.0 } {
            out.push(part);
        }
    }
    out
}

/// A line that goes past its end and turns back to it goes straight there instead.
fn unhook(part: &mut Vec<Vec2>) {
    let Some(&end) = part.last() else { return };
    let mut left = 0.0;
    let mut cut = None;
    for i in (1..part.len()).rev() {
        left += part[i].distance(part[i - 1]);
        let d = part[i - 1].distance(end);
        if left > 120.0 {
            break;
        }
        if d < 30.0 && left > d * 1.8 + 8.0 {
            cut = Some(i);
        }
    }
    if let Some(i) = cut {
        part.truncate(i);
        part.push(end);
    }
}

/// A line `width` wide that ends in the middle of a road meets it where it first comes onto it, not after a stretch
/// along it, and turns in to it rather than run into it at a sharp angle.
fn square_up(part: &mut Vec<Vec2>, width: f32, near: &[&(Vec<Vec2>, f32)]) {
    let n = part.len();
    let Some(&end) = part.last() else { return };
    let mut first = n;
    for (p, w) in near {
        if geom::dist_point_poly(end, p).0 < 1.0 {
            let k = part.iter().rposition(|q| geom::dist_point_poly(*q, p).0 > w * 0.5 + 2.0).map_or(0, |k| k + 1);
            if k > 0 && k < first && geom::poly_len(&part[k..]) > w * 0.5 + 6.0 {
                first = k;
                let from = part[k - 1];
                let dir = (part[k] - from).normalize_or_zero();
                let ahead = p.windows(2).filter_map(|s| geom::seg_intersect(from, from + dir * (w * 1.2 + 8.0), s[0], s[1])).map(|(q, ..)| q).min_by(|a, b| a.distance(from).total_cmp(&b.distance(from)));
                let at = ahead.unwrap_or_else(|| geom::poly_at(p, geom::dist_point_poly(from, p).1).0);
                part.truncate(k);
                part.push(at);
                break;
            }
        }
    }
    turn_in(part, width, near);
}

/// See `square_up`: the last metres of a line that comes in at less than some 40 degrees are led straight across.
fn turn_in(part: &mut Vec<Vec2>, width: f32, near: &[&(Vec<Vec2>, f32)]) {
    let Some(&end) = part.last() else { return };
    let Some((p, w)) = near.iter().find(|(p, _)| geom::dist_point_poly(end, p).0 < 1.0) else { return };
    let off = (w + width) * 0.5 + 6.0;
    let Some(k) = part.iter().rposition(|q| geom::dist_point_poly(*q, p).0 > off) else { return };
    let from = part[k];
    let (d, s) = geom::dist_point_poly(from, p);
    let left = from.distance(part[k + 1]) + geom::poly_len(&part[k + 1..]);
    // (not round the end of the road)
    if left > d * 1.55 && s > width && s < geom::poly_len(p) - width {
        part.truncate(k + 1);
        part.push(geom::poly_at(p, s).0);
    }
}

/// The buildings and squares a road between `a` and `b` keeps off.
fn built_up(nodes: &[(Vec2, f32, &SettlementPlan, &str)], a: Vec2, b: Vec2) -> Vec<(Vec2, f32)> {
    let clear = |c: Vec2, r: f32| c.distance(a) > r && c.distance(b) > r;
    let boxes = nodes.iter().flat_map(|d| d.2.buildings.iter().map(|b| (b.obb.c, b.obb.half.length() + 8.0)).chain(d.2.squares.iter().map(|s| (Vec2::from(s.centre), Vec2::from(s.size).length() * 0.5 + 8.0))));
    boxes.filter(|(c, r)| clear(*c, *r)).collect()
}

/// Drop what one district would build on another's roads or buildings (and on the arterials).
pub fn resolve_conflicts(districts: &mut [District], arterials: &[Road], notes: &mut Vec<String>) {
    let roads_of = |d: &District| -> Vec<(Vec<Vec2>, f32)> { d.plan.roads.iter().map(|r| (r.xz(), r.width_m * 0.5)).collect() };
    let art: Vec<(Vec<Vec2>, f32)> = arterials.iter().map(|r| (r.xz(), r.width_m * 0.5 + 1.0)).collect();
    let all_roads: Vec<Vec<(Vec<Vec2>, f32)>> = districts.iter().map(roads_of).collect();
    let hits = |o: &Obb, roads: &[(Vec<Vec2>, f32)]| roads.iter().any(|(pts, hw)| pts.windows(2).any(|w| o.hits_segment(w[0], w[1], *hw)));
    let mut kept_obbs: Vec<Vec<Obb>> = vec![];
    for i in 0..districts.len() {
        let before = districts[i].plan.buildings.len();
        let fields_before = districts[i].plan.fields.len();
        let others: Vec<&(Vec<Vec2>, f32)> = all_roads.iter().enumerate().filter(|(j, _)| *j != i).flat_map(|(_, r)| r.iter()).collect();
        let others: Vec<(Vec<Vec2>, f32)> = others.into_iter().cloned().collect();
        let earlier: Vec<Obb> = kept_obbs.iter().flatten().copied().collect();
        districts[i].plan.buildings.retain(|b| !hits(&b.obb, &others) && !hits(&b.obb, &art) && !earlier.iter().any(|o| o.grow(1.0).overlaps(&b.obb)));
        districts[i].plan.fields.retain(|f| !hits(&f.obb, &others) && !hits(&f.obb, &art) && !earlier.iter().any(|o| o.grow(2.0).overlaps(&f.obb)));
        // a car park goes whole, with its way in; so do pocket plazas and parks
        let ground = |f: &super::settlement::Feature| super::settlement::obb_from(Vec2::new(f.pos[0], f.pos[2]), f.size[0], f.size[2], f.yaw_deg.to_radians());
        let clash = |o: &Obb| hits(o, &others) || hits(o, &art) || earlier.iter().any(|e| e.overlaps(o));
        districts[i].plan.squares.retain(|s| !s.kind.starts_with("pocket") || !clash(&s.obb));
        districts[i].plan.features.retain(|f| f.kind != "parking" || !clash(&ground(f)));
        let lots: Vec<Obb> = districts[i].plan.features.iter().filter(|f| f.kind == "parking").map(ground).collect();
        districts[i].plan.features.retain(|f| f.kind != "drive" || lots.iter().any(|o| o.overlaps(&ground(f))) && !hits(&ground(f), &others));
        let dropped = before - districts[i].plan.buildings.len();
        let dropped_f = fields_before - districts[i].plan.fields.len();
        if dropped + dropped_f > 0 {
            notes.push(format!("{}: left out {dropped} building(s) and {dropped_f} field(s) that met a neighbouring district or an arterial road.", districts[i].name));
        }
        let p = &mut districts[i].plan;
        p.housed_households = p.buildings.iter().map(|b| b.households).sum();
        let mut mine: Vec<Obb> = p.buildings.iter().map(|b| b.obb).collect();
        mine.extend(p.fields.iter().map(|f| f.obb));
        kept_obbs.push(mine);
    }
}

/// Jobs and homes per district (for the summary and the population system).
pub fn district_summary(d: &District) -> Value {
    let p = &d.plan;
    let jobs: u32 = p.buildings.iter().map(|b| b.jobs).sum();
    let mut by_type: std::collections::BTreeMap<String, u32> = Default::default();
    for b in &p.buildings {
        *by_type.entry(b.building.clone()).or_default() += 1;
    }
    json!({
        "name": d.name, "kind": d.kind, "label": d.label, "wealth": d.wealth, "centre": d.centre, "radius_m": d.radius_m,
        "population": p.population, "households": p.households, "housed_households": p.housed_households,
        "buildings": p.buildings.len(), "jobs": jobs, "workplaces": p.buildings.iter().filter(|b| b.jobs > 0).count(),
        "homes": p.buildings.iter().filter(|b| b.households > 0).count(),
        "roads": p.roads.len(), "features": p.features.len(), "fields": p.fields.len(),
        "buildings_by_type": by_type,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_road_ends_where_it_meets_another() {
        // past the end and back: straight there
        let mut l: Vec<Vec2> = [(0.0, 0.0), (0.0, 100.0), (0.0, 120.0), (6.0, 128.0), (12.0, 120.0), (12.0, 100.0)].map(Vec2::from).to_vec();
        unhook(&mut l);
        assert!(geom::poly_len(&l) < 115.0, "{l:?}");
        assert_eq!(l.last(), Some(&Vec2::new(12.0, 100.0)));
        // along the last metres of a street to its middle: onto it at once
        let street = (vec![Vec2::new(0.0, 0.0), Vec2::new(200.0, 0.0)], 12.0);
        let mut l: Vec<Vec2> = (0..=20).map(|i| Vec2::new(i as f32 * 4.0, 40.0 - i as f32 * 2.0)).chain([Vec2::new(120.0, 0.0)]).collect();
        square_up(&mut l, 12.0, &[&street]);
        assert!(l.last().unwrap().y.abs() < 0.01 && geom::poly_len(&l) < 95.0, "{l:?}");
    }

    #[test]
    fn an_arterial_leaves_out_what_is_there_already() {
        let street = (vec![Vec2::new(100.0, 0.0), Vec2::new(300.0, 0.0)], 12.0);
        let line = [Vec2::new(0.0, 0.0), Vec2::new(400.0, 0.0)];
        let parts = new_ground(&line, 20.0, std::slice::from_ref(&street));
        assert_eq!(parts.len(), 2, "{parts:?}");
        let len: f32 = parts.iter().map(|p| geom::poly_len(p)).sum();
        assert!((150.0..240.0).contains(&len), "{len}");
    }
}
