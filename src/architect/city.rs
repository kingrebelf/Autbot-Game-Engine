//! Cities: several districts, each with its own identity, laid out round a centre and joined by arterial roads.
//!
//! A district is a settlement of its own (`settlement::generate`) whose rules come from
//! `rules/architect/districts.json`: the settlement kind, wealth and population of the district, its homes and
//! its workplaces (offices downtown, warehouses and rail yards in the industrial estate, hangars at the airport).
//! Districts are placed deterministically on rings round the centre without overlapping, avoiding water (the
//! waterfront looks for it), and anything one district would build on another's roads or buildings is dropped.

use super::geom::{self, Obb, Rng};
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
            def_for(&kind, "modern")?;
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
    if def.get("skip").and_then(|v| v.as_bool()).unwrap_or(false) {
        return Ok(None);
    }
    // a district is as big as asked: the settlement kind's population range does not apply
    let mut over = json!({"population": {"range": [1, 50_000_000]}});
    merge(&mut over, &def.get("rules").cloned().unwrap_or_else(|| json!({})));
    if !base.overrides.is_null() {
        merge(&mut over, &base.overrides);
    }
    let prof = Profile {
        era: base.era.clone(),
        region: base.region.clone(),
        wealth: req.wealth.clone().or_else(|| def.get("wealth").and_then(|v| v.as_str()).map(String::from)).unwrap_or_else(|| base.wealth.clone()),
        settlement: def.get("settlement").and_then(|v| v.as_str()).unwrap_or("town").to_string(),
        overrides: over,
    };
    let mut rs = Library::get().resolve(&prof)?;
    let known = |rs: &RuleSet, k: &str| rs.buildings.contains_key(k);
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
/// in the input order. Deterministic for a seed.
pub fn layout(g: &dyn Ground, centre: Vec2, items: &[(String, f32, bool)], seed: u64) -> Vec<Vec2> {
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
            for k in 0..9 {
                let q = if k == 0 { centre } else {
                    let a = k as f32 / 8.0 * std::f32::consts::TAU;
                    centre + Vec2::new(a.cos(), a.sin()) * r * 0.6
                };
                let (w, _) = water_share(g, q, r);
                let s = w * 10.0 + q.distance(centre) / r.max(1.0) * 0.5;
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
        let free = |q: Vec2| placed.iter().all(|(c, pr)| c.distance(q) >= pr + r + DISTRICT_GAP_M);
        let mut fallback: Option<(f32, Vec2)> = None;
        let mut chosen = None;
        let mut d = d0;
        for _ring_step in 0..80 {
            let steps = 24;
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
            d += (r * 0.35).max(60.0);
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
                let rad = district_radius(&rs, &def, pop);
                prepared.push((r.clone(), rs, def, pop, rad));
            }
            None => notes.push(format!("No {} district in the {} era.", r.kind, base.era)),
        }
    }
    if prepared.is_empty() {
        return Err("no district can be planned for this era".into());
    }
    let items: Vec<(String, f32, bool)> = prepared.iter().map(|(_, _, d, _, r)| (d["ring"].as_str().unwrap_or("inner").to_string(), *r, d.get("needs_water").and_then(|v| v.as_bool()).unwrap_or(false))).collect();
    let centres = layout(g, opt.centre, &items, opt.seed);
    // names: the kind's list in turn, never twice
    let mut used: Vec<String> = vec![];
    let mut districts = vec![];
    for (i, (req, rs, def, pop, rad)) in prepared.iter().enumerate() {
        let names: Vec<String> = def["names"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        let name = req.name.clone().unwrap_or_else(|| {
            names.iter().find(|n| !used.contains(n)).cloned().unwrap_or_else(|| format!("{} {}", def["label"].as_str().unwrap_or(&req.kind), i + 1))
        });
        used.push(name.clone());
        let o = Options {
            centre: centres[i],
            population: Some(*pop),
            seed: opt.seed.wrapping_mul(31).wrapping_add(i as u64 * 7919 + 1),
            find_site: false,
            max_buildings: opt.max_buildings.max(10),
            essentials_only: opt.essentials_only && req.kind != "rural",
            district: name.clone(),
        };
        let plan = generate(g, rs, &o);
        districts.push(District { name, kind: req.kind.clone(), label: def["label"].as_str().unwrap_or(&req.kind).to_string(), wealth: rs.wealth.clone(), centre: [geom::r2(centres[i].x), geom::r2(centres[i].y)], radius_m: geom::r2(*rad), population: *pop, plan });
    }
    // arterials: each district to the nearest one placed before it (a tree of main roads), highways when far
    let mut arterials: Vec<Road> = vec![];
    if districts.len() > 1 {
        let city_prof = Profile { settlement: "city".into(), overrides: base.overrides.clone(), ..base.clone() };
        let rs = Library::get().resolve(&city_prof)?;
        let c = opt.centre;
        let half = districts.iter().map(|d| Vec2::from(d.centre).distance(c) + d.radius_m).fold(0.0f32, f32::max) + 300.0;
        let cache = HeightCache::new(g, c, half, (half / 600.0).clamp(2.0, 20.0));
        let router = Router { g: &cache, rs: &rs, seed: opt.seed };
        let mut order: Vec<usize> = (0..districts.len()).collect();
        order.sort_by(|&a, &b| Vec2::from(districts[a].centre).distance(c).partial_cmp(&Vec2::from(districts[b].centre).distance(c)).unwrap());
        for k in 1..order.len() {
            let i = order[k];
            let a = Vec2::from(districts[i].centre);
            let j = order[..k].iter().copied().min_by(|&x, &y| Vec2::from(districts[x].centre).distance(a).partial_cmp(&Vec2::from(districts[y].centre).distance(a)).unwrap()).unwrap();
            let b = Vec2::from(districts[j].centre);
            let class = if a.distance(b) > 2500.0 && rs.roads.classes.contains_key("highway") { "highway".to_string() } else { rs.roads.arterial_class.clone() };
            // from the edge of one district's streets to the other's, so the road meets their street grids
            match router.road(arterials.len(), &class, a, b, &CostField::default(), "arterial") {
                Ok(r) => arterials.push(r),
                Err(e) => notes.push(format!("No arterial from {} to {}: {e}", districts[i].name, districts[j].name)),
            }
        }
    }
    super::junctions::reach_roads(&mut arterials, &[], g);
    let mut roads: Vec<_> = arterials.iter_mut().chain(districts.iter_mut().flat_map(|d| &mut d.plan.roads)).collect();
    super::grading::join(&mut roads);
    resolve_conflicts(&mut districts, &arterials, &mut notes);
    let label = format!("{}-district {} city", districts.len(), base.era.replace('_', " "));
    Ok(CityPlan { label, centre: [geom::r2(opt.centre.x), geom::r2(opt.centre.y)], seed: opt.seed, districts, arterials, notes })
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
