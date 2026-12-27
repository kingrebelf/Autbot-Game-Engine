//! The railway tools: `plan_railways`, `get_railways`. A line is kept with the plans as a network of ways, each of its
//! stations as a site, so scenes, undo and `clear_settlement` know them.

use super::super::agent::{self as store, body_name, fnum, player_xz, EngineGround};
use super::super::grade::Graded;
use super::super::highways::{self, draw, graph::Place, plan::{Network, Way}, Rules};
use super::super::roads::Road;
use super::super::Library;
use super::super::settlement::SettlementPlan;
use super::super::sites::{self, SiteOptions};
use super::super::{epoch, geom, kit, names, profile_from, site_tools};
use super::{running, station, Laid, Path, Rail, Stop, Town, HEADWAY_KM, PLATFORM};
use crate::engine::{Engine, StampDef};
use crate::procgen::Stamps;
use glam::Vec2;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The name a railway is kept under when none is given.
const NAME: &str = "railways";
/// Fewer people than this get no station of their own accord.
const LEAST: f32 = 120.0;
/// Most stops of a line.
const STOPS: usize = 10;

fn text<'a>(p: &'a Value, k: &str) -> Option<&'a str> {
    p.get(k).and_then(|v| v.as_str()).filter(|s| !s.is_empty())
}

pub fn is_railway(params: &Value) -> bool {
    params.get("railway") == Some(&json!(true))
}

pub fn is_station(site: &str) -> bool {
    site_tools::facilities().iter().any(|(n, f)| n == site && f.kind == "station")
}

/// Take the stations of a line out of the world, and their roads.
pub fn clear_stations(e: &mut Engine, name: &str) {
    let own = format!("{name}/");
    for (n, _) in site_tools::facilities().into_iter().filter(|(n, f)| f.kind == "station" && n.starts_with(&own)) {
        // (there is one of that name: nothing to go wrong)
        let _ = site_tools::clear_site(e, &json!({"site": n}));
    }
}

pub fn take_up(e: &mut Engine, name: &str) {
    clear_stations(e, name);
    store::forget(e, name);
}

/// Take up every railway; `relay` lays them again.
pub fn take_up_all(e: &mut Engine) -> Vec<(String, Value)> {
    let all = store::built_railways();
    for (k, _) in &all {
        take_up(e, k);
    }
    all
}

pub fn relay(e: &mut Engine, rails: &mut Vec<(String, Value)>) -> Value {
    let out: Vec<Value> = std::mem::take(rails)
        .into_iter()
        .map(|(k, mut q)| {
            q["name"] = json!(k);
            q["build"] = json!(true);
            q["lanes"] = json!(false);
            match plan_railways(e, &q) {
                Ok(v) => json!({"name": k, "length_km": v["length_km"], "stations": v["stations"]}),
                Err(x) => json!({"name": k, "error": x}),
            }
        })
        .collect();
    json!(out)
}

fn title(plan: &str) -> String {
    plan.split(['_', '-', ' ']).filter(|w| !w.is_empty()).map(|w| w.chars().next().unwrap().to_uppercase().chain(w.chars().skip(1)).collect::<String>()).collect::<Vec<_>>().join(" ")
}

/// A town's road as the planner of ways sees it.
fn as_way(r: &Road) -> Way {
    Way {
        name: r.label.clone(),
        kind: r.class.clone(),
        width_m: r.width_m + r.sidewalk_m * 2.0,
        length_m: r.length_m,
        points: r.points.clone(),
        bank: vec![0.0; r.points.len()],
        ground: if r.ground.len() == r.points.len() { r.ground.clone() } else { r.points.iter().map(|p| p[1]).collect() },
        water: if r.water.len() == r.points.len() { r.water.clone() } else { vec![-1e9; r.points.len()] },
        bridges: r.structures.iter().filter(|s| s.kind == "bridge").map(|s| [s.from_m, s.to_m]).collect(),
        ..Default::default()
    }
}

/// Every road outside the line's own stations, and what the line has to keep out of.
fn surroundings(own: &str) -> (Vec<Way>, Vec<(Vec2, f32)>) {
    let mut roads: Vec<Way> = store::networks_where(|n, net| (n != own).then(|| net.ways.clone())).into_iter().flatten().collect();
    roads.extend(store::plans_where(|_, p| Some(p.roads.iter().filter(|r| r.points.len() > 1 && r.class != "path").map(as_way).collect::<Vec<_>>())).into_iter().flatten());
    let keep = site_tools::facilities().into_iter().flat_map(|(_, f)| f.keep_clear.iter().map(|c| (Vec2::new(c[0], c[1]), c[2])).collect::<Vec<_>>()).collect();
    (roads, keep)
}

fn town_of(p: &Place) -> Town {
    let parts = if p.parts.is_empty() { vec![(Vec2::from(p.pos), p.radius_m)] } else { p.parts.iter().map(|c| (Vec2::new(c[0], c[1]), c[2])).collect() };
    Town { name: p.name.clone(), at: p.heart.unwrap_or(p.pos).into(), people: p.population, parts }
}

/// The towns a line calls at: those asked for, else the bigger ones within reach of the player.
fn towns(e: &Engine, p: &Value, known: &[Place]) -> Result<Vec<Place>, String> {
    if let Some(list) = p.get("places").and_then(|v| v.as_array()) {
        let mut out: Vec<Place> = vec![];
        for v in list {
            let n = v.as_str().ok_or("places: names of planned towns or cities, e.g. [\"springfield\", \"riverton\"]")?;
            let k = known.iter().find(|k| k.name == n || k.quarters.iter().any(|q| q == n)).ok_or_else(|| format!("no town named '{n}'{}; towns: {}", crate::architect::did_you_mean(n, known.iter().map(|k| k.name.as_str())), known.iter().map(|k| k.name.clone()).collect::<Vec<_>>().join(", ")))?;
            if !out.iter().any(|o| o.name == k.name) {
                out.push(k.clone());
            }
        }
        return Ok(out);
    }
    let me = player_xz(e);
    let reach = fnum(p, "max_km").unwrap_or(40.0) * 1000.0;
    let old = |k: &Place| matches!(k.era.as_str(), "prehistoric" | "ancient" | "medieval" | "early_modern");
    let mut l: Vec<Place> = known.iter().filter(|k| !old(k) && k.population >= LEAST && Vec2::from(k.pos).distance(me) < reach).cloned().collect();
    l.sort_by(|a, b| b.population.total_cmp(&a.population));
    l.truncate(STOPS);
    Ok(l)
}

pub fn plan_railways(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let t0 = std::time::Instant::now();
    let name = text(p, "name").unwrap_or(NAME).to_string();
    if name.contains('/') || !store::plans_where(|n, _| (n == name).then_some(())).is_empty() && store::with_network(&name, |n| n.rail.is_some()) != Some(true) {
        return Err(format!("'{name}' is already the name of something else, or has a '/' in it: give the railway another name"));
    }
    let build = p.get("build").and_then(|v| v.as_bool()).unwrap_or(false);
    let (known, discs) = highways::agent::known_places();
    let known: Vec<Place> = known.into_iter().filter(|k| !site_tools::is_site(&k.name)).collect();
    let places = towns(e, p, &known)?;
    if places.len() < 2 {
        return Err(format!("a railway needs at least two towns of the age of steam or later: {} found. plan_settlement or plan_city first, or name them in places", places.len()));
    }
    let q = highways::agent::period(e, p, &places);
    let (prof, info) = profile_from(&q);
    let rs = Library::get().resolve(&prof)?;
    let tech = rs.technology;
    if !epoch::has(tech, "rail") {
        return Err(format!("nobody has railways yet at technology {tech:.1} ({}): they come at {:.1}. Set a later year, or technology.", rs.year, epoch::from("rail")));
    }
    let seed = p.get("seed").and_then(|v| v.as_u64()).unwrap_or(1);
    let r = Rules::resolve(&prof, &json!({}))?;
    let mut kind = super::kind(tech);
    if let Some(v) = fnum(p, "speed_kmh") {
        kind.speed_kmh = v.clamp(20.0, 400.0);
    }
    // (the old line's banks are not the land)
    if build {
        take_up(e, &name);
    }
    let list: Vec<Town> = places.iter().map(town_of).collect();
    let (roads, keep) = surroundings(&name);
    let Laid { ways, halts, towns: calls, notes } = {
        let land = EngineGround(e);
        super::lay(&Graded::new(&land, &discs), &list, &roads, &keep, tech, &kind, &r, seed)?
    };
    // (what the stations are called: as asked, or after their towns)
    let called = |town: &str| {
        let own = p.get("names").and_then(|v| v.get(town)).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
        own.map_or_else(|| title(town), |c| c.chars().take(24).collect())
    };
    let company = names::company("railway", seed, &names::Place::of(&rs, &called(&list[calls[0]].name)));
    let mut net = Network { ways, rules: r, ..Default::default() };
    net.rules.kinds.insert("railway".into(), kind.clone());
    let path = Path::of(&net);
    let n = calls.len();
    let stops: Vec<Stop> = calls
        .iter()
        .zip(&halts)
        .map(|(t, h)| {
            let town = list[*t].name.clone();
            Stop { name: called(&town), site: format!("{name}/{town}"), s: path.nearest(h.p), town }
        })
        .collect();
    let left = p.get("left_hand").and_then(|v| v.as_bool()).unwrap_or_else(|| kit::drives_left(&prof.region));
    let km = path.length() / 1000.0;
    let mut rail = Rail { stops, speed_kmh: kind.speed_kmh, left, trains: 0, year: rs.year, technology: tech, region: prof.region.clone(), seed, livery: sites::livery(&company), company: company.name.clone(), body: body_name(e) };
    // by day a train every so often, more where more people live
    let people: f32 = calls.iter().map(|t| list[*t].people).sum();
    rail.trains = p.get("trains").and_then(|v| v.as_u64()).map_or_else(|| ((km / HEADWAY_KM).ceil() as usize + usize::from(people > 20_000.0)).max(2), |v| v as usize);
    let table = super::timetable::Timetable::new(&rail, tech < 6.2);
    rail.trains = table.trains;
    net.rail = Some(rail.clone());
    let mut out = json!({
        "name": name, "interpreted": info, "company": company.name, "length_km": geom::r2(km), "speed_kmh": kind.speed_kmh, "trains": rail.trains, "round_trip_min": geom::r2(table.cycle as f32 / 60.0),
        "bridges": net.ways.iter().map(|w| w.bridges.len()).sum::<usize>(), "steepest_pct": net.ways.iter().map(|w| w.steepest_pct).fold(0.0, f32::max), "tightest_bend_m": net.ways.iter().map(|w| w.tightest_m).fold(9999.0, f32::min).round(),
        "stations": rail.stops.iter().zip(&halts).map(|(s, h)| json!({"town": s.town, "name": s.name, "site": s.site, "pos": [geom::r2(h.p.x), geom::r2(h.y), geom::r2(h.p.y)], "km": geom::r2(s.s / 1000.0)})).collect::<Vec<_>>(),
        "notes": notes,
    });
    out["plan_ms"] = json!(t0.elapsed().as_millis() as u64);
    let mut params = p.clone();
    params["railway"] = json!(true);
    let stats = json!({"era": prof.era, "region": prof.region});
    let plan = SettlementPlan { label: "Railway".into(), year: prof.year, seed, stats, ..store::empty_plan() };
    if !build {
        return Ok(out);
    }
    let t1 = std::time::Instant::now();
    // ---- the line
    let body = body_name(e);
    let edits = draw::earthworks(&net, &net.rules, &body, &|new: &[StampDef]| {
        let b = e.frame_body;
        let (data, site) = (e.cosmos.bodies[b].data.clone(), e.sites[b]);
        let stamps: Stamps = e.stamps_with(new);
        Box::new(move |x: f32, z: f32| data.height_dir(site.dir(x as f64, z as f64), &stamps))
    });
    let spare = 32 + 400 * n;
    if edits.len() + e.stamps.len() + spare > Engine::MAX_TERRAIN_EDITS {
        return Err(format!("the line needs {} terrain edits and only {} are left: join fewer towns", edits.len(), Engine::MAX_TERRAIN_EDITS.saturating_sub(e.stamps.len() + spare)));
    }
    e.stamps.extend(edits.iter().cloned());
    e.compile_stamps();
    let left = store::budget(e, 60_000);
    let tags = vec!["architect".into(), "railway".into(), format!("railway:{name}")];
    let (ids, skipped) = draw::draw_bare(e, &net, tags, &prof.era, &prof.region, body, left);
    out["built"] = json!({"entities": ids.len(), "skipped": skipped, "terrain_edits": edits.len(), "tag": format!("railway:{name}")});
    store::keep_network(&name, plan, params, store::Made { entities: ids, stamps: edits }, Arc::new(net));
    // ---- its stations, each with a road to its town
    let mut built = vec![];
    for (i, (h, s)) in halts.iter().zip(&rail.stops).enumerate() {
        let t = &list[calls[i]];
        let across = Vec2::new(-h.dir.y, h.dir.x);
        let near = store::plans_where(|_, p| (p.facility.is_none() && !p.buildings.is_empty()).then(|| p.roads.iter().filter(|r| r.class != "path" && r.class != "lane").flat_map(|r| r.xz()).min_by(|a, b| a.distance(h.p).total_cmp(&b.distance(h.p))))?).into_iter().min_by(|a, b| a.distance(h.p).total_cmp(&b.distance(h.p))).unwrap_or(t.at);
        // (its front to the ground it was put beside, which may be a quarter of a city)
        let (town, _) = t.parts.iter().map(|(c, r)| (*c, c.distance(h.p) - r)).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((t.at, 0.0));
        let side = if (town - h.p).dot(across) < 0.0 { -1.0 } else { 1.0 };
        let gate = if (near - h.p).dot(h.dir) < 0.0 { -1.0 } else { 1.0 };
        let opt = SiteOptions { seed: seed.wrapping_add(i as u64), plan: s.site.clone(), population: t.people as u32, town: s.name.clone(), town_at: Some(t.at), wind_from_deg: 250.0, ..Default::default() };
        let plan = station::plan(&EngineGround(e), &rs, &opt, h, side, gate, &rail, [i == 0, i + 1 == n]);
        let one = store::keep_plan(e, &s.site, plan, json!({"railway": name, "town": s.town}), true, true, 6000);
        let road = one.is_ok().then(|| site_tools::join_town(e, &s.site)).flatten();
        built.push(match one {
            Ok(v) => json!({"site": s.site, "entities": v["entities"], "road_to_town": road}),
            Err(x) => json!({"site": s.site, "error": x}),
        });
    }
    out["built"]["stations"] = json!(built);
    let down = store::join_up(e);
    if down > 0 {
        out["made_way"] = json!(format!("{down} building(s) stood where the line, a station or its road is now"));
    }
    store::send_nav(e, &json!({"places": rail.stops.iter().zip(&halts).map(|(s, h)| json!({"name": format!("{} Station", s.name), "kind": "station", "pos": [h.p.x, h.p.y]})).collect::<Vec<_>>()}));
    out["built"]["build_ms"] = json!(t1.elapsed().as_millis() as u64);
    // the stations' roads carry traffic too
    if p.get("lanes").and_then(|v| v.as_bool()).unwrap_or(true) && let Some(h) = store::networks_where(|k, n| n.rail.is_none().then(|| k.to_string())).first() {
        match crate::tools::call(e, "road_network_build", &json!({"highways": h})) {
            Ok(v) => out["lanes"] = json!({"stats": v["stats"], "check": v["check"]}),
            Err(x) => out["lanes"] = json!({"error": x.message}),
        }
    }
    Ok(out)
}

/// The railways there are, their stations and every train.
pub fn get_railways(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let want = text(p, "name");
    let lines: BTreeMap<String, Value> = store::networks_where(|n, net| {
        let r = net.rail.as_ref().filter(|_| want.is_none_or(|w| w == n))?;
        let path = Path::of(net);
        let stops: Vec<Value> = r.stops.iter().map(|s| { let q = path.point(s.s, 0.0); json!({"town": s.town, "name": s.name, "site": s.site, "km": geom::r2(s.s / 1000.0), "pos": [q.x, q.y, q.z]}) }).collect();
        let mut v = json!({"company": r.company, "length_km": geom::r2(path.length() / 1000.0), "speed_kmh": r.speed_kmh, "year": r.year, "left_hand": r.left, "platform_m": PLATFORM * 2.0, "stations": stops});
        if text(p, "detail") == Some("full") {
            v["line"] = json!(path.pts.iter().map(|q| [geom::r2(q.x), geom::r2(q.y), geom::r2(q.z)]).collect::<Vec<_>>());
        }
        Some((n.to_string(), v))
    })
    .into_iter()
    .collect();
    if let Some(w) = want && lines.is_empty() {
        return Err(format!("no railway named '{w}': plan_railways makes one"));
    }
    Ok(json!({"railways": lines, "trains": running::state(e, want)}))
}
