//! The highway tools: `plan_highways`, `get_highways`. A network is kept with the settlement plans, so undo, `get_plan`
//! and `clear_settlement` know it by its name as well.

use super::graph::{Exit, Place};
use super::plan::{plan, Meets, Network, Options, Way};
use super::{draw, interpret, Rules};
use crate::architect::agent::{self as store, body_name, EngineGround};
use crate::architect::grade::{Disc, Graded};
use crate::architect::city;
use crate::architect::railways::agent as railways;
use crate::architect::settlement::SettlementPlan;
use crate::architect::{epoch, geom, kit, merge, profile_from};
use crate::engine::{Engine, StampDef};
use crate::procgen::Stamps;
use crate::roadnet::class::RoadInput;
use glam::Vec2;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The name a network is kept under when none is given.
const NAME: &str = "highways";
/// The kind of site that a railway station is: its road to town is its own, highways do not lead to it.
const STATION: &str = "station";
/// Prefix of the plain roads `plan_freight` lays from a port or factory until there is a real network.
const STOPGAP: &str = "freight:";
/// A site no further than this from a city's districts is reached by the city's roads, not by a highway of its own.
const SITE_GAP_M: f32 = 1200.0;

fn text<'a>(p: &'a Value, k: &str) -> Option<&'a str> {
    p.get(k).and_then(|v| v.as_str()).filter(|s| !s.is_empty())
}

/// Ways out of a place whose own roads end at its last house: the ends of its streets that lie furthest out, one to each
/// side; where no street has an open end, the outermost points of its streets.
fn street_ends(plans: &[&SettlementPlan], c: Vec2) -> Vec<Exit> {
    let streets: Vec<(Vec<Vec2>, &crate::architect::roads::Road)> = plans.iter().flat_map(|p| &p.roads).filter(|r| r.points.len() > 1 && r.width_m >= 3.0 && !r.class.contains("foot")).map(|r| (r.xz(), r)).collect();
    let side = |q: Vec2| (((q.y - c.y).atan2(q.x - c.x) / std::f32::consts::FRAC_PI_2).round() as i32).rem_euclid(4) as usize;
    let mut best: [Option<(f32, Exit)>; 4] = Default::default();
    let put = |best: &mut [Option<(f32, Exit)>; 4], q: Vec2, dir: Vec2, y: f32, width_m: f32| {
        let (k, d) = (side(q), q.distance(c));
        if best[k].as_ref().is_none_or(|b| d > b.0) {
            best[k] = Some((d, Exit { p: q.into(), dir: dir.normalize_or(Vec2::X).into(), y: Some(y), width_m, freight: 0.0 }));
        }
    };
    for (i, (xz, r)) in streets.iter().enumerate() {
        let n = xz.len();
        for (e, inner) in [(0, 3.min(n - 1)), (n - 1, n.saturating_sub(4))] {
            let q = xz[e];
            let open = streets.iter().enumerate().all(|(j, (o, _))| j == i || geom::dist_point_poly(q, o).0 > 5.0);
            // (a street that ends towards the middle leads nowhere)
            if open && (q - xz[inner]).dot(q - c) > 0.0 {
                put(&mut best, q, q - xz[inner], r.points[e][1], r.width_m);
            }
        }
    }
    if best.iter().all(|b| b.is_none()) {
        for (xz, r) in &streets {
            for (q, p) in xz.iter().zip(&r.points) {
                put(&mut best, *q, *q - c, p[1], r.width_m);
            }
        }
    }
    best.into_iter().flatten().map(|b| b.1).collect()
}

/// What a settlement or site is to the roads: where it is, how big, and where roads leave it.
/// Where a city stands highest: the middle of the part with the most floors to a building.
fn heart(plans: &[&SettlementPlan]) -> Option<[f32; 2]> {
    let floors = |p: &SettlementPlan| p.buildings.iter().map(|b| b.floors as f32).sum::<f32>() / p.buildings.len() as f32;
    plans.iter().filter(|p| p.facility.is_none() && p.buildings.len() > 9).max_by(|a, b| floors(a).total_cmp(&floors(b))).map(|p| p.centre)
}

/// `own_roads`: the roads to town of the sites in a city, which are there already.
fn place_of(name: &str, plans: &[&SettlementPlan], own_roads: &[&SettlementPlan]) -> Place {
    let main = plans.iter().max_by_key(|p| p.population).unwrap();
    let people: f32 = plans.iter().map(|p| p.population as f32).sum();
    // the middle of the whole, by floor space
    let w = |p: &SettlementPlan| p.radius_m.max(10.0).powi(2);
    let all: f32 = plans.iter().map(|p| w(p)).sum();
    let c = plans.iter().map(|p| Vec2::from(p.centre) * w(p)).sum::<Vec2>() / all;
    // (of a city that lies about in parts, as wide as if they stood together)
    let many = plans.iter().filter(|p| !p.buildings.is_empty()).count() > 1;
    let radius = if many { plans.iter().map(|p| p.radius_m.powi(2)).sum::<f32>().sqrt() * 1.2 } else { plans.iter().map(|p| c.distance(Vec2::from(p.centre)) + p.radius_m).fold(0.0, f32::max) };
    let mut parts = vec![];
    if many {
        for p in plans {
            if !p.buildings.is_empty() {
                parts.push([p.centre[0], p.centre[1], p.radius_m]);
            } else {
                // the arterials: nothing runs in among them or over them without a junction
                parts.extend(p.roads.iter().flat_map(|r| geom::resample(&r.xz(), 60.0)).map(|q| [q.x, q.y, 45.0]));
            }
        }
    }
    let ways: Vec<Vec<Vec2>> = own_roads.iter().flat_map(|p| &p.roads).map(|r| r.xz()).filter(|l| l.len() > 1).collect();
    parts.extend(ways.iter().flat_map(|l| geom::resample(l, 60.0)).map(|q| [q.x, q.y, 45.0]));
    let stat = |p: &SettlementPlan, k: &str| p.stats.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let mut exits = vec![];
    for p in plans {
        // (a port that is part of a city has its own road into it)
        if many && p.facility.is_some() {
            continue;
        }
        let ends: Vec<_> = p.roads.iter().filter(|r| r.role == "exit" && r.points.len() > 1).collect();
        for r in &ends {
            let at = |i: usize| Vec2::new(r.points[i][0], r.points[i][2]);
            let n = r.points.len();
            let own = Vec2::from(p.centre);
            let last = at(n - 1).distance(own) >= at(0).distance(own);
            let (i, j) = if last { (n - 1, n.saturating_sub(4)) } else { (0, 3.min(n - 1)) };
            let q = at(i);
            // a road between two districts of a city is not a way out of it
            if plans.iter().any(|o| !std::ptr::eq(*o, *p) && q.distance(Vec2::from(o.centre)) < o.radius_m) {
                continue;
            }
            // nor one that the city's arterials have come to already
            if plans.iter().filter(|o| !std::ptr::eq(**o, *p)).flat_map(|o| &o.roads).any(|r| r.points.len() > 1 && geom::dist_point_poly(q, &r.xz()).0 < 12.0) {
                continue;
            }
            exits.push(Exit { p: q.into(), dir: (q - at(j)).normalize_or(Vec2::X).into(), y: Some(r.points[i][1]), width_m: r.width_m, freight: stat(p, "trucks_per_day") / ends.len() as f32 });
        }
    }
    if exits.is_empty() {
        exits = street_ends(plans, c);
    }
    // (where the road of a port or works comes in, no other goes out over it)
    let free = |e: &Exit| ways.iter().all(|l| geom::dist_point_poly(Vec2::from(e.p), l).0 > 12.0);
    if exits.iter().any(free) {
        exits.retain(free);
    }
    let of = |f: &dyn Fn(&crate::architect::settlement::Site) -> String, k: &str| main.buildings.first().map(f).filter(|s| !s.is_empty()).or_else(|| main.stats.get(k).and_then(|v| v.as_str()).map(String::from)).unwrap_or_default();
    let keep_clear = plans.iter().flat_map(|p| p.stats.get("keep_clear").and_then(|v| serde_json::from_value::<Vec<[f32; 3]>>(v.clone()).ok()).unwrap_or_default()).collect();
    Place {
        name: name.into(),
        pos: c.into(),
        population: people.max(plans.iter().map(|p| stat(p, "passengers_per_day")).sum::<f32>() * 0.5),
        radius_m: radius,
        era: of(&|b| b.era.clone(), "era"),
        region: of(&|b| b.region.clone(), "region"),
        wealth: String::new(),
        exits,
        freight: plans.iter().map(|p| stat(p, "trucks_per_day")).sum(),
        keep_clear,
        parts,
        heart: many.then(|| heart(plans)).flatten(),
        quarters: vec![],
    }
}

/// Every settlement, city and site that is planned, as places. Also the shaping of the land under those not yet built.
pub(in crate::architect) fn known_places() -> (Vec<Place>, Vec<Disc>) {
    store::with_plans(|plans, cities| {
        let mut groups: BTreeMap<String, Vec<&SettlementPlan>> = BTreeMap::new();
        let mut discs = vec![];
        let mut alone: Vec<(String, &SettlementPlan)> = vec![];
        let mut own_roads: Vec<(&str, &SettlementPlan)> = vec![];
        for (k, p, built) in plans {
            if let Some(site) = stopgap_site(k).filter(|_| *built) {
                own_roads.push((site, p));
            }
            let site = p.stats.get("site").is_some();
            let arterials = cities.iter().any(|(_, list)| list.contains(k));
            if k.starts_with(STOPGAP) || p.facility.as_ref().is_some_and(|f| f.kind == STATION) || !site && p.buildings.is_empty() && !arterials {
                continue;
            }
            // (a port or airport is a place of its own, also where a city planned it: its lorries need a road to its gate)
            let g = cities.iter().find(|(_, list)| !site && list.contains(k)).map(|(c, _)| c.clone()).unwrap_or_else(|| k.to_string());
            if g == **k {
                alone.push((k.to_string(), p));
            }
            groups.entry(g).or_default().push(p);
            if !built {
                discs.extend(p.discs.iter().cloned());
            }
        }
        // a town that a city has grown round is a quarter of it, and so is a port or works at its edge: the city's own
        // roads lead there
        let mut quarters: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (k, p) in alone.iter().filter(|(k, _)| !cities.iter().any(|(c, _)| c == k)) {
            let (at, r) = (Vec2::from(p.centre), city::whole_radius(p));
            let host = cities.iter().find(|(c, _)| groups.get(c).is_some_and(|g| g.iter().any(|d| !d.buildings.is_empty() && at.distance(Vec2::from(d.centre)) - d.radius_m - r < if p.facility.is_some() { SITE_GAP_M } else { city::QUARTER_GAP_M })));
            if let Some((c, _)) = host {
                groups.remove(k);
                groups.get_mut(c).unwrap().push(p);
                quarters.entry(c.clone()).or_default().push(k.clone());
            }
        }
        let place = |(k, p): (&String, &Vec<&SettlementPlan>)| {
            let quarters = quarters.remove(k).unwrap_or_default();
            let ways: Vec<_> = own_roads.iter().filter(|(site, _)| quarters.iter().any(|q| q == site)).map(|w| w.1).collect();
            Place { quarters, ..place_of(k, p, &ways) }
        };
        (groups.iter().map(place).collect(), discs)
    })
}

/// The places asked for: names of plans, or `{pos: [x, z], population?, radius_m?, name?}`. None asked: all there are.
fn places(p: &Value) -> Result<(Vec<Place>, Vec<Disc>), String> {
    let (known, discs) = known_places();
    let Some(list) = p.get("places").and_then(|v| v.as_array()) else {
        return Ok((known, discs));
    };
    let mut out = vec![];
    for (i, v) in list.iter().enumerate() {
        if let Some(n) = v.as_str() {
            let k = known.iter().find(|k| k.name == n || k.quarters.iter().any(|q| q == n)).ok_or_else(|| format!("no plan named '{n}'{}; plans: {}", crate::architect::did_you_mean(n, known.iter().map(|k| k.name.as_str())), known.iter().map(|k| k.name.clone()).collect::<Vec<_>>().join(", ")))?;
            if !out.iter().any(|o: &Place| o.name == k.name) {
                out.push(k.clone());
            }
            continue;
        }
        let v = if v.is_array() { json!({"pos": v}) } else { v.clone() };
        if !v.get("pos").and_then(|q| q.as_array()).is_some_and(|q| q.len() == 2) {
            return Err(format!("places[{i}]: a plan's name, [x, z] or {{pos: [x, z], population?, radius_m?, name?}}"));
        }
        let mut q: Place = serde_json::from_value(v).map_err(|e| format!("places[{i}]: {e}"))?;
        if q.name.is_empty() {
            q.name = format!("place {}", i + 1);
        }
        out.push(q);
    }
    Ok((out, discs))
}

/// The site whose own road to town a plan is: `freight:<site>:<n>`.
fn stopgap_site(plan: &str) -> Option<&str> {
    plan.strip_prefix(STOPGAP)?.rsplit_once(':').map(|(site, _)| site)
}

/// The places that the roads of a network join to this one, itself included.
fn together(net: &Network, name: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::from([name.to_string()]);
    loop {
        let n = found.len();
        for w in net.ways.iter().filter(|w| w.between.iter().all(|b| !b.is_empty())) {
            if w.between.iter().any(|b| found.contains(b)) {
                found.extend(w.between.iter().cloned());
            }
        }
        if found.len() == n {
            return found;
        }
    }
}

/// Those of the sites from which a network leads to no town, only to other sites or nowhere.
fn without_town(net: &Network, sites: &[String]) -> Vec<String> {
    let site = |n: &String| crate::architect::site_tools::is_site(n);
    sites.iter().filter(|s| together(net, s).iter().all(site)).cloned().collect()
}

/// The era and region most of the people live in, where the caller names none.
fn commonest(places: &[Place], f: fn(&Place) -> &str) -> Option<String> {
    let mut n: BTreeMap<&str, f32> = BTreeMap::new();
    for p in places.iter().filter(|p| !f(p).is_empty()) {
        *n.entry(f(p)).or_default() += p.population.max(1.0);
    }
    n.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|(k, _)| k.to_string())
}

/// The caller's knobs with the era and region that most of the places are of where the caller names none.
pub(in crate::architect) fn period(e: &Engine, p: &Value, places: &[Place]) -> Value {
    let world = crate::architect::agent::in_world(e, p);
    let mut q = p.clone();
    let (_, said) = profile_from(p);
    let knobs: [(&str, fn(&Place) -> &str); 2] = [("era", |p| &p.era), ("region", |p| &p.region)];
    for (k, f) in knobs {
        if text(p, k).is_none() && said.get(k).is_none_or(|v| v.is_null()) && let Some(v) = commonest(places, f) {
            q[k] = json!(v);
        }
    }
    // the world's own year and technology count where they are of the places' period
    let set = |v: &Value, k: &str| v.get(k).is_some_and(|x| !x.is_null());
    if set(p, "year") {
        q = p.clone();
    } else if q.get("era").is_none_or(|v| v.as_str() == Some(profile_from(&world).0.era.as_str())) {
        for k in ["year", "technology"] {
            if !set(&q, k) && set(&world, k) {
                q[k] = world[k].clone();
            }
        }
    }
    q
}

pub fn plan_highways(e: &mut Engine, p: &Value) -> Result<Value, String> {
    // railways go over the roads: they are taken up first and laid again over the new ones
    let mut rails = if p.get("build").and_then(|v| v.as_bool()).unwrap_or(false) { railways::take_up_all(e) } else { vec![] };
    let out = lay_highways(e, p, &mut rails);
    if !rails.is_empty() {
        railways::relay(e, &mut rails);
    }
    out
}

fn lay_highways(e: &mut Engine, p: &Value, rails: &mut Vec<(String, Value)>) -> Result<Value, String> {
    let t0 = std::time::Instant::now();
    let name = text(p, "name").unwrap_or(NAME).to_string();
    let (mut places, discs) = places(p)?;
    if places.len() < 2 {
        return Err("roads need at least two places to join: plan_settlement or plan_city first, or pass places: [{pos: [x, z], population}, ...]".into());
    }
    // era and region: as asked, else those of the places
    let words = text(p, "describe").unwrap_or("");
    let q = period(e, p, &places);
    let said = profile_from(p).1;
    let set = |v: &Value, k: &str| v.get(k).is_some_and(|x| !x.is_null());
    let (prof, info) = profile_from(&q);
    // roads of a period asked for are of that period all the way; otherwise each suits the places it joins
    if ["era", "year"].iter().any(|k| set(p, k) || said.get(k).is_some_and(|v| !v.is_null())) {
        places.iter_mut().for_each(|p| p.era.clear());
    }
    let (mut over, wish) = interpret(words);
    let mut surface = over.as_object_mut().and_then(|o| o.remove("surface")).and_then(|v| v.as_str().map(String::from));
    if let Some(r) = p.get("rules") {
        merge(&mut over, r);
    }
    if let Some(w) = p.get("wear").and_then(|v| v.as_f64()) {
        let w = w.clamp(0.0, 1.0);
        over["condition"] = json!([(w - 0.1).max(0.0), (w + 0.1).min(1.0)]);
    }
    if let Some(b) = p.get("guardrails").and_then(|v| v.as_f64()) {
        over["barriers"] = json!(b.clamp(0.0, 1.0));
    }
    let r = Rules::resolve(&prof, &over)?;
    let asked = |k: &str| text(p, k).map(String::from).or_else(|| wish.get(k).and_then(|v| v.as_str()).map(String::from));
    if let Some(s) = text(p, "surface") {
        surface = Some(s.into());
    }
    let kind = asked("kind");
    if let Some(k) = &kind && !r.kinds.contains_key(k) {
        return Err(format!("unknown kind of road '{k}'{}; kinds: {}", crate::architect::did_you_mean(k, r.kinds.keys().map(|s| s.as_str())), super::kind_names().join(", ")));
    }
    let o = Options {
        seed: p.get("seed").and_then(|v| v.as_u64()).unwrap_or(1),
        kind,
        style: asked("style").unwrap_or_else(|| "mixed".into()),
        ways: p.get("ways").and_then(|v| v.as_u64()).map(|v| v.clamp(1, 4) as usize),
        surface,
        max_km: p.get("max_km").and_then(|v| v.as_f64()).unwrap_or(200.0) as f32,
        left_hand: p.get("left_hand").and_then(|v| v.as_bool()).unwrap_or_else(|| kit::drives_left(&prof.region)),
        web: p.get("lanes").and_then(|v| v.as_bool()).unwrap_or(true),
    };
    // (the old network's cuttings and banks are not the land)
    store::forget(e, &name);
    let build = p.get("build").and_then(|v| v.as_bool()).unwrap_or(false);
    // sites whose own road to town makes way for the network
    let mut had_road: Vec<String> = vec![];
    let in_city: Vec<String> = places.iter().flat_map(|p| p.quarters.iter().cloned()).filter(|q| crate::architect::site_tools::is_site(q)).collect();
    if build {
        let has = store::plan_names();
        for site in in_city.iter().filter(|s| !has.iter().any(|k| stopgap_site(k) == Some(s))) {
            crate::architect::site_tools::join_town(e, site);
        }
        for k in has.into_iter().filter(|k| stopgap_site(k).is_some_and(|s| !in_city.iter().any(|q| q == s))) {
            store::forget(e, &k);
            had_road.extend(stopgap_site(&k).map(str::to_string));
        }
    }
    let net = {
        let land = EngineGround(e);
        plan(&Graded::new(&land, &discs), places, &r, &o, &prof.region)
    };
    if net.ways.is_empty() {
        for site in &had_road {
            crate::architect::site_tools::join_town(e, site);
        }
        return Err(format!("no road could be laid: {}", net.notes.join("; ")));
    }
    let mut out = json!({"name": name, "interpreted": info, "network": net.summary(&r)});
    out["plan_ms"] = json!(t0.elapsed().as_millis() as u64);
    let mut made = store::Made::default();
    if build {
        let t1 = std::time::Instant::now();
        let body = body_name(e);
        let edits = draw::earthworks(&net, &r, &body, &|new: &[StampDef]| {
            let b = e.frame_body;
            let (data, site) = (e.cosmos.bodies[b].data.clone(), e.sites[b]);
            let stamps: Stamps = e.stamps_with(new);
            Box::new(move |x: f32, z: f32| data.height_dir(site.dir(x as f64, z as f64), &stamps))
        });
        if edits.len() + e.stamps.len() + 32 > Engine::MAX_TERRAIN_EDITS {
            return Err(format!("the roads need {} terrain edits and only {} are left: join fewer places, or set max_km lower than {:.0}", edits.len(), Engine::MAX_TERRAIN_EDITS.saturating_sub(e.stamps.len() + 32), net.km()));
        }
        e.stamps.extend(edits.iter().cloned());
        e.compile_stamps();
        let left = store::budget(e, p.get("max_entities").and_then(|v| v.as_u64()).unwrap_or(120_000) as usize);
        let (ids, skipped) = draw::draw_network(e, &net, &r, &prof.era, &prof.region, &name, body, left, o.seed);
        out["built"] = json!({"entities": ids.len(), "skipped": skipped, "terrain_edits": edits.len(), "tag": format!("highways:{name}"), "build_ms": t1.elapsed().as_millis() as u64, "note": "Pieces are ordinary entities tagged 'architect' and 'highways:<name>'. clear_settlement with this name takes the whole network out again."});
        made = store::Made { entities: ids, stamps: edits };
        // where the land was too steep for a highway, the site gets its own humbler road back
        let mut own = vec![];
        let mut cut_off = without_town(&net, &had_road);
        while let Some(site) = cut_off.first().cloned() {
            let Some(v) = crate::architect::site_tools::join_town(e, &site) else { break };
            let done = v.get("plan").is_some();
            own.push(json!({"site": site, "road": v}));
            // one road serves all the sites that the network joins to this one
            let with = together(&net, &site);
            cut_off.retain(|s| *s != site && !(done && with.contains(s)));
        }
        if !own.is_empty() {
            out["own_roads"] = json!(own);
        }
    }
    let joined: Vec<String> = net.places.iter().flat_map(|p| p.quarters.iter().chain([&p.name]).cloned()).collect();
    store::keep_network(&name, SettlementPlan { label: "Highways".into(), year: prof.year, seed: o.seed, stats: json!({"era": prof.era, "region": prof.region, "highways": joined}), ..store::empty_plan() }, p.clone(), made, Arc::new(net));
    if build {
        store::join_up(e);
        if !rails.is_empty() {
            out["railways"] = railways::relay(e, rails);
        }
    }
    if build && p.get("traffic").and_then(|v| v.as_bool()).unwrap_or(true) {
        // lanes, junction rules and navigation over the towns and the roads between them
        match crate::tools::call(e, "road_network_build", &json!({"highways": name})) {
            Ok(v) => out["lanes"] = json!({"stats": v["stats"], "check": v["check"], "nav": v["nav"]}),
            Err(er) => out["lanes"] = json!({"error": er.message}),
        }
    }
    if text(p, "detail") == Some("full") {
        out["roads"] = store::with_network(&name, |n| n.ways.iter().map(way_json).collect::<Vec<_>>()).map(Value::from).unwrap_or(Value::Null);
    }
    Ok(out)
}

fn way_json(w: &Way) -> Value {
    let pts: Vec<[f32; 3]> = w.points.iter().map(|p| p.map(geom::r2)).collect();
    let mut v = way_line(w);
    v["points"] = json!(pts);
    v["bank"] = json!(w.bank.iter().map(|b| (b * 1000.0).round() / 1000.0).collect::<Vec<_>>());
    v["bridges"] = json!(w.bridges);
    v["crossings"] = serde_json::to_value(&w.crossings).unwrap_or_default();
    v
}

fn way_line(w: &Way) -> Value {
    let end = |m: Meets| match m {
        Meets::Nothing => json!("open end"),
        Meets::Town => json!("town"),
        Meets::Side(o) => json!({"joins": o}),
        Meets::On(o) => json!({"continues_as": o}),
        Meets::Slip(o) => json!({"slip_road_of": o}),
    };
    json!({"id": w.id, "name": w.name, "kind": w.kind, "role": w.role, "between": w.between, "surface": w.surface, "wear": geom::r2(w.wear), "width_m": geom::r2(w.width_m), "oneway": w.oneway, "length_m": w.length_m.round(), "vehicles_per_day": w.traffic.round(), "trucks_per_day": w.freight.round(), "steepest_pct": geom::r2(w.steepest_pct), "tightest_bend_m": w.tightest_m.round(), "bridges": w.bridges.len(), "from": end(w.meets[0]), "to": end(w.meets[1])})
}

pub fn get_highways(_e: &mut Engine, p: &Value) -> Result<Value, String> {
    let name = text(p, "name").unwrap_or(NAME);
    let near = p.get("near").and_then(|v| serde_json::from_value::<[f32; 2]>(v.clone()).ok()).map(Vec2::from);
    store::with_network(name, |n| {
        if let Some(id) = p.get("road").and_then(|v| v.as_u64()) {
            return n.ways.get(id as usize).map(way_json).ok_or_else(|| format!("no road {id}: there are {}", n.ways.len()));
        }
        let mut ways: Vec<&Way> = n.ways.iter().filter(|w| text(p, "kind").is_none_or(|k| w.kind == k) && text(p, "between").is_none_or(|b| w.between.iter().any(|x| x == b))).collect();
        let mut out = json!({"name": name, "places": n.places.iter().map(|p| json!({"name": p.name, "pos": p.pos, "population": p.population, "exits": p.exits.len()})).collect::<Vec<_>>(), "length_km": geom::r2(n.km()), "interchanges": n.interchanges, "notes": n.notes});
        if let Some(q) = near {
            let d = |w: &Way| geom::dist_point_poly(q, &w.xz());
            ways.sort_by(|a, b| d(a).0.total_cmp(&d(b).0));
            ways.truncate(8);
            out["roads"] = json!(ways.iter().map(|w| { let mut v = way_line(w); let (m, s) = d(w); let (c, t, y, _) = w.at(s); v["distance_m"] = json!(geom::r2(m)); v["at"] = json!({"pos": [geom::r2(c.x), geom::r2(y), geom::r2(c.y)], "heading_deg": geom::r2(t.x.atan2(-t.y).to_degrees()), "along_m": geom::r2(s)}); v }).collect::<Vec<_>>());
        } else {
            out["roads"] = json!(ways.iter().map(|w| way_line(w)).collect::<Vec<_>>());
        }
        Ok(out)
    })
    .ok_or_else(|| format!("no highways named '{name}': plan_highways makes them"))?
}

pub(crate) fn inputs_of(n: &Network, name: &str, era: &str, year: i32) -> Vec<RoadInput> {
    n.ways.iter().map(|w| RoadInput { year: Some(year.min(epoch::year_in(n.period(w, era)))), ..road_input(n, w, name) }).collect()
}

/// The network's roads for the lane network, and the plans of the places it joins.
pub fn road_inputs(name: &str) -> Option<(Vec<RoadInput>, Vec<String>, String, String)> {
    let (era, year) = store::with_plan(name, |p| (p.stats.get("era").and_then(|v| v.as_str()).unwrap_or("").to_string(), p.year))?;
    let year = if year != 0 { year } else { epoch::year_in(&era) };
    if store::with_network(name, |n| n.rail.is_some())? {
        return None;
    }
    store::with_network(name, |n| {
        let inputs = inputs_of(n, name, &era, year);
        // (each plan once: a city's port or airport is a place of its own and also one of the city's plans)
        let mut plans: BTreeSet<String> = n.places.iter().flat_map(|p| p.quarters.iter().chain([&p.name]).flat_map(|q| store::plans_of(q))).collect();
        // and the road to town of a site that the network does not reach
        plans.extend(store::plan_names().into_iter().filter(|k| stopgap_site(k).is_some_and(|site| n.places.iter().any(|p| p.name == site || p.quarters.iter().any(|q| q == site)) || crate::architect::railways::agent::is_station(site))));
        // and the stations, whose forecourts those roads come from
        plans.extend(store::plan_names().into_iter().filter(|k| crate::architect::railways::agent::is_station(k)));
        (inputs, plans.into_iter().collect::<Vec<_>>())
    })
    .map(|(i, mut p)| {
        // (a bare point has no plan)
        p.retain(|n| store::with_plan(n, |_| ()).is_some());
        let s = |k: &str| store::with_plan(name, |p| p.stats.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string()).unwrap_or_default();
        (i, p, s("era"), s("region"))
    })
}

fn road_input(n: &Network, w: &Way, name: &str) -> RoadInput {
    let k = n.rules.kind(&w.kind);
    let mut points: Vec<Vec<f32>> = w.points.iter().map(|p| p.to_vec()).collect();
    let mut bridges = w.bridges.clone();
    // a slip road ends beside the motorway: its lane runs on into it
    for (e, m) in w.meets.iter().enumerate() {
        let Meets::Slip(o) = m else { continue };
        let (at, end) = if e == 0 { (0, w.at(0.0)) } else { (points.len() - 1, w.at(w.length_m)) };
        let ahead = if e == 0 { -end.1 } else { end.1 };
        let main = &n.ways[*o];
        let (_, s) = geom::dist_point_poly(Vec2::new(points[at][0], points[at][2]) + ahead * 45.0, &main.xz());
        let (q, _, y, _) = main.at(s);
        if e == 0 {
            let add = q.distance(end.0);
            points.insert(0, vec![q.x, y, q.y]);
            bridges.iter_mut().flatten().for_each(|b| *b += add);
        } else {
            points.push(vec![q.x, y, q.y]);
        }
    }
    RoadInput {
        points,
        class: Some(k.net.clone()),
        lanes: Some(k.lanes),
        oneway: w.oneway,
        width: Some(w.width_m),
        speed_kmh: Some((k.speed_kmh / 10.0).round() * 10.0),
        sidewalk_m: Some(0.0),
        parking: Some(false),
        lane_m: (k.lanes > 0).then_some(k.lane_m),
        median_m: (k.lanes > 0).then_some(if w.oneway { 0.0 } else { k.median_m }),
        name: w.name.clone(),
        surface: Some(w.surface.clone()),
        bridges,
        source: format!("architect:{name}#{}", w.id),
        ease: w.ease(),
        ..Default::default()
    }
}
