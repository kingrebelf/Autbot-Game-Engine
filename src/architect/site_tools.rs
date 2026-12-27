//! The tools that put ports, airports and industrial zones into the world and tell others about them: `plan_site`,
//! `plan_sites`, `site_info`, `clear_site`, `flight_procedure`, `shipping_route`, `site_jobs`, `site_cargo`,
//! `site_traffic`. A site is kept as a plan like a town's (`get_plan`, `validate_plan`), and its facility is saved with
//! the scene, so its traffic and its loading places work after a load, also from a save that has no plans.

use super::agent::{self, fnum, in_world, player_xz, EngineGround, ENTITY_LIMIT};
use super::geom::{self, r2, Rng};
use super::Library;
use super::rules::RuleSet;
use super::settlement::SettlementPlan;
use super::sites::{Facility, Gate, SiteOptions, KINDS};
use super::siting::{self, Field, Found, Neighbour};
use super::{airport, epoch, flight, harbour, industry, names, profile_from, site_traffic};
use crate::engine::{Engine, StampDef};
use crate::tools::{arr, boolean, int, num, string, Param, Tool};
use glam::Vec2;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Sites that came with a scene that has no plans: they work all the same.
#[derive(Clone)]
struct Loaded {
    facility: Arc<Facility>,
    stamps: Vec<StampDef>,
}
static LOADED: Mutex<BTreeMap<String, Loaded>> = Mutex::new(BTreeMap::new());
/// Tonnes standing at each loading place, "<site>/<place>", where they differ from the usual.
static STOCK: Mutex<BTreeMap<String, f32>> = Mutex::new(BTreeMap::new());
/// Counts loads, so that others notice.
static LOADS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Changes whenever a site is planned, cleared or loaded.
pub(super) fn generation() -> u64 {
    agent::plans_generation().wrapping_add(LOADS.load(std::sync::atomic::Ordering::Relaxed) << 32)
}

/// Every site: its name and how it works.
pub fn facilities() -> Vec<(String, Arc<Facility>)> {
    let mut out: BTreeMap<String, Arc<Facility>> = LOADED.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(k, v)| (k.clone(), v.facility.clone())).collect();
    out.extend(agent::plans_where(|n, p| p.facility.as_ref().map(|f| (n.to_string(), Arc::new(f.clone())))));
    out.into_iter().collect()
}

/// Where the roads of the sites end: what a highway planner connects to.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct SiteGate {
    pub site: String,
    pub kind: String,
    pub gate: Gate,
    pub centre: [f32; 2],
    pub keep_clear: Vec<[f32; 3]>,
}

#[allow(dead_code)]
pub fn gates() -> Vec<SiteGate> {
    facilities().into_iter().flat_map(|(n, f)| f.gates.iter().map(|g| SiteGate { site: n.clone(), kind: f.kind.clone(), gate: g.clone(), centre: f.centre, keep_clear: f.keep_clear.clone() }).collect::<Vec<_>>()).collect()
}

pub fn save(_e: &Engine) -> Value {
    let mut out = serde_json::Map::new();
    for (n, l) in LOADED.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        out.insert(n.clone(), json!({"facility": *l.facility, "stamps": l.stamps}));
    }
    for (n, f, stamps) in agent::built_sites() {
        out.insert(n, json!({"facility": f, "stamps": stamps}));
    }
    if out.is_empty() {
        return Value::Null;
    }
    json!({"sites": out, "stock": *STOCK.lock().unwrap_or_else(|e| e.into_inner()), "traffic": site_traffic::save()})
}

/// The sites of a scene that was loaded (Null: it has none). Its plans are loaded already (`agent::load`): a site whose
/// plan came with them needs no copy here.
pub fn load(e: &mut Engine, v: &Value) -> Result<(), String> {
    let planned: Vec<String> = agent::built_sites().into_iter().map(|s| s.0).collect();
    let mut l = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    l.clear();
    let mut bad = vec![];
    if let Some(m) = v.get("sites").and_then(|s| s.as_object()) {
        for (n, s) in m.iter().filter(|(n, _)| !planned.contains(n)) {
            match serde_json::from_value::<Facility>(s["facility"].clone()) {
                Ok(f) => {
                    l.insert(n.clone(), Loaded { facility: Arc::new(f), stamps: serde_json::from_value(s["stamps"].clone()).unwrap_or_default() });
                }
                Err(x) => bad.push(format!("site '{n}': {x}")),
            }
        }
    }
    drop(l);
    *STOCK.lock().unwrap_or_else(|e| e.into_inner()) = serde_json::from_value(v["stock"].clone()).unwrap_or_default();
    LOADS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    site_traffic::load(e, &v["traffic"]);
    if bad.is_empty() { Ok(()) } else { Err(bad.join("; ")) }
}

/// Take a site out of the world, planned here or loaded. False if there is none.
fn forget(e: &mut Engine, name: &str) -> bool {
    let was = LOADED.lock().unwrap_or_else(|e| e.into_inner()).remove(name);
    let known = agent::plans_where(|n, p| (n == name && p.facility.is_some()).then_some(())).len() == 1;
    if was.is_none() && !known {
        return false;
    }
    // what its traffic brought is not in the plan's own list
    let tag = format!("settlement:{name}");
    let all = was.is_some();
    crate::world::remove_where(e, &tag, |x| x.tags.contains(&tag) && (all || x.tags.iter().any(|t| t == site_traffic::TAG)));
    if let Some(l) = was {
        agent::remove_built(e, l.stamps);
    }
    agent::forget_plan(e, name);
    STOCK.lock().unwrap_or_else(|e| e.into_inner()).retain(|k, _| !k.starts_with(&format!("{name}/")));
    LOADS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    true
}

struct Town {
    name: String,
    at: Vec2,
    radius: f32,
    people: u32,
}

/// The towns and cities planned so far, a city's districts taken together.
fn towns() -> Vec<Town> {
    let parts = agent::plans_where(|n, p| (p.facility.is_none() && !p.buildings.is_empty()).then(|| (n.split('/').next().unwrap_or(n).to_string(), Vec2::from(p.centre), p.radius_m, p.population)));
    let mut by: BTreeMap<String, Vec<(Vec2, f32, u32)>> = BTreeMap::new();
    for (n, c, r, k) in parts {
        by.entry(n).or_default().push((c, r, k));
    }
    by.into_iter()
        .map(|(name, l)| {
            let at = l.iter().map(|x| x.0).sum::<Vec2>() / l.len() as f32;
            Town { name, at, radius: l.iter().map(|x| x.0.distance(at) + x.1).fold(0.0, f32::max), people: l.iter().map(|x| x.2).sum() }
        })
        .collect()
}

fn neighbours(except: &str) -> Vec<Neighbour> {
    let mut out: Vec<Neighbour> = agent::plans_where(|n, p| (p.facility.is_none() && !p.buildings.is_empty()).then(|| (n.to_string(), Neighbour { at: p.centre, radius: p.radius_m, people: p.population as f32, kind: siting::TOWN }))).into_iter().map(|x| x.1).collect();
    for (n, f) in facilities() {
        if n != except {
            let kind = match f.kind.as_str() { "port" => siting::PORT, "airport" => siting::AIRPORT, "station" => siting::TOWN, _ => siting::INDUSTRY };
            // (the first circle is the site itself, the others its approaches)
            out.extend(f.keep_clear.iter().map(|c| Neighbour { at: [c[0], c[1]], radius: c[2], people: 0.0, kind }));
        }
    }
    out
}

/// The roads outside the towns (a town keeps its own clear by its radius): arterials, highways, freight roads.
fn country_roads() -> Vec<([Vec2; 2], f32)> {
    let ways = agent::plans_where(|_, p| (p.facility.is_none() && p.buildings.is_empty()).then(|| p.roads.iter().filter(|r| r.class != "path").map(|r| (geom::simplify(&r.xz(), 3.0), r.width_m * 0.5)).collect::<Vec<_>>()));
    ways.into_iter().flatten().flat_map(|(l, half)| l.windows(2).map(|w| ([w[0], w[1]], half)).collect::<Vec<_>>()).collect()
}

fn pair(p: &Value, k: &str) -> Option<Vec2> {
    p.get(k).and_then(|v| serde_json::from_value::<[f32; 2]>(v.clone()).ok()).map(Vec2::from)
}

fn words(p: &Value, k: &str) -> Vec<String> {
    p.get(k).and_then(|v| v.as_array()).map_or(vec![], |a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_lowercase().replace([' ', '-'], "_"))).collect())
}

fn one_of(what: &str, v: &str, l: &[&str]) -> Result<(), String> {
    if v.is_empty() || l.contains(&v) { Ok(()) } else { Err(format!("unknown {what} '{v}'{}; use one of: {}", super::did_you_mean(v, l.iter().copied()), l.join(", "))) }
}

/// The kind a word means.
fn kind_of(s: &str) -> String {
    match s.trim().to_lowercase().replace([' ', '-'], "_").as_str() {
        "airfield" | "aerodrome" | "airstrip" | "airports" | "spaceport" => "airport".into(),
        "harbour" | "harbor" | "dock" | "docks" | "shipping_port" | "seaport" | "ports" => "port".into(),
        "industry" | "industrial_zone" | "industrial_estate" | "factories" | "works" => "industrial".into(),
        k => k.into(),
    }
}

/// Plan one site and, if asked, build it and join it to the town's roads.
pub fn plan_site(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let p = &in_world(e, p);
    let kind = kind_of(p.get("kind").and_then(|v| v.as_str()).ok_or("kind is required: airport, port or industrial")?);
    if !KINDS.contains(&kind.as_str()) {
        return Err(format!("unknown kind '{kind}'{}; use airport, port or industrial", super::did_you_mean(&kind, KINDS.iter().copied())));
    }
    let (prof, info) = profile_from(p);
    let rs = Library::get().resolve(&prof)?;
    let tech = rs.technology;
    let text = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    if kind == "airport" && !epoch::has(tech, "airfield") {
        return Err(format!("nobody flies yet at technology {tech:.1} ({}): airfields come at {:.1}. Set a later year, or technology.", rs.year, epoch::from("airfield")));
    }
    let size = text("size");
    one_of("size", &size, match kind.as_str() { "airport" => &["field", "airstrip", "regional", "international", "spaceport"], "port" => &harbour::SIZES, _ => &industry::SIZES })?;
    let parts = words(p, if kind == "port" { "terminals" } else { "works" });
    if kind == "port" {
        for t in &parts {
            one_of("terminal", t, &harbour::TERMINALS)?;
        }
    } else {
        let all: Vec<&str> = industry::WORKS.iter().map(|w| w.kind).collect();
        for t in &parts {
            one_of("works", t, &all)?;
        }
    }
    // ---- the town it serves
    let towns = towns();
    let exact = fnum(p, "x").zip(fnum(p, "z")).map(|(x, z)| Vec2::new(x, z));
    let me = exact.or(pair(p, "near")).unwrap_or_else(|| player_xz(e));
    let town = match text("town") {
        t if !t.is_empty() => Some(towns.iter().find(|x| x.name == t).ok_or_else(|| format!("no town planned under the name '{t}'{}; towns: [{}]", super::did_you_mean(&t, towns.iter().map(|x| x.name.as_str())), towns.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", ")))?),
        _ => towns.iter().filter(|t| t.at.distance(me) < 12_000.0).min_by(|a, b| a.at.distance(me).total_cmp(&b.at.distance(me))),
    };
    let near = if exact.is_some() || p.get("near").is_some() { me } else { town.map_or(me, |t| t.at) };
    let seed = p.get("seed").and_then(|v| v.as_u64()).unwrap_or(1);
    let people = p.get("population").and_then(|v| v.as_u64()).map(|v| v as u32).or_else(|| info["population"].as_u64().map(|v| v as u32)).or(town.map(|t| t.people)).unwrap_or(60_000);
    let name = match text("name") { n if n.is_empty() => kind.clone(), n => n };
    let sites = facilities();
    let town_name = match text("town_name") {
        t if !t.is_empty() => t,
        _ => match town {
            // a plan that was given a name of its own is called that
            Some(t) if !matches!(t.name.as_str(), "settlement" | "city" | "town") => t.name.split(['_', '-']).filter(|w| !w.is_empty()).map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" "),
            // the sites of one place name the same town
            _ => match sites.iter().filter(|(n, f)| *n != name && !f.town.is_empty() && Vec2::from(f.centre).distance(near) < 12_000.0).min_by(|a, b| Vec2::from(a.1.centre).distance(near).total_cmp(&Vec2::from(b.1.centre).distance(near))) {
                Some((_, f)) => f.town.clone(),
                None => names::company("town", seed ^ geom::hash_str(&format!("{:.0},{:.0}", near.x / 4000.0, near.y / 4000.0)), &names::Place::of(&rs, "")).name,
            },
        },
    };
    let beside = match text("beside") {
        b if b.is_empty() && kind == "industrial" => {
            // next to the port, else the airport, if they are near enough to matter
            let has = |k: &str| sites.iter().any(|(_, f)| f.kind == k && Vec2::from(f.centre).distance(near) < 9000.0);
            if has("port") { "port".into() } else if has("airport") { "airport".into() } else { String::new() }
        }
        b => kind_of(&b),
    };
    one_of("beside", &beside, &["port", "airport", "town"])?;
    if !agent::plans_where(|n, q| (n == name && q.facility.is_none()).then_some(())).is_empty() {
        return Err(format!("'{name}' is already the name of a settlement: give the site another name"));
    }
    forget(e, &name);
    let wind = fnum(p, "wind_from").unwrap_or(250.0).rem_euclid(360.0);
    let opt = SiteOptions { seed, plan: name.clone(), size: size.clone(), population: people, town: town_name.clone(), town_at: town.map(|t| t.at), industries: parts, beside: if beside == "town" { String::new() } else { beside.clone() }, wind_from_deg: wind };
    let heading = fnum(p, "heading").map(|h| h.rem_euclid(360.0));
    let others = neighbours(&name);
    let country = country_roads();
    let side_to_town = |o: Vec2, d: Vec2| if town.is_some_and(|t| Vec2::new(-d.y, d.x).dot(t.at - o) < 0.0) { -1.0 } else { 1.0 };
    // ---- where
    // a size nobody asked for may shrink where the land has no room for it
    let sizes: Vec<String> = if size.is_empty() && exact.is_none() {
        let (all, usual): (&[&str], &str) = match kind.as_str() {
            "airport" => (&airport::SIZES, airport::size_for(tech, people)),
            "port" => (&harbour::SIZES, harbour::size_for(tech, people)),
            _ => (&industry::SIZES, industry::size_for(people)),
        };
        let i = all.iter().position(|x| *x == usual).unwrap_or(0);
        all[i.saturating_sub(2)..=i].iter().rev().map(|x| x.to_string()).collect()
    } else {
        vec![size.clone()]
    };
    let lay = |e: &Engine, size: &str| -> Result<(SettlementPlan, Found), String> {
        let opt = SiteOptions { size: size.into(), ..opt.clone() };
        let size = size.to_string();
        let g = EngineGround(e);
        let km = fnum(p, "search_km");
        let read = |c: Vec2, km: f32| Field { roads: country.clone(), ..Field::read(&g, c, km * 1000.0, (km * 1000.0 / 190.0).clamp(15.0, 90.0)) };
        Ok(match kind.as_str() {
            "airport" => {
                let found = match exact {
                    Some(o) => {
                        let d = super::sites::heading_dir(heading.unwrap_or(wind));
                        Found { o, dir: d, side: side_to_town(o, d), score: 0.0, why: "placed as asked".into() }
                    }
                    None => {
                        let big = !matches!(if size.is_empty() { airport::size_for(tech, people) } else { &size }, "field" | "airstrip");
                        let f = read(near, km.unwrap_or(town.map_or(0.0, |t| t.radius / 1000.0) + if big { 9.0 } else { 4.5 }));
                        siting::airport(&f, &rs, &opt, near, fnum(p, "distance_km").unwrap_or(0.0), &others, heading)?
                    }
                };
                (airport::plan(&g, &rs, &opt, found.o, found.dir, found.side), found)
            }
            "port" => {
                let sh = harbour::shape(tech, if size.is_empty() { harbour::size_for(tech, people) } else { &size }, &opt.industries);
                let need = harbour::needs(&sh);
                let f = read(near, km.unwrap_or(if exact.is_some() { 3.0 } else { town.map_or(0.0, |t| t.radius / 1000.0) + 6.0 }));
                let found = siting::port(&f, need, near, &others, heading)?;
                let v = Vec2::new(-found.dir.y, found.dir.x) * found.side;
                let basin = found.o - v * sh.basin * 0.55;
                let shelter = siting::shelter(&f, found.o, found.dir, v);
                let w = harbour::Waters { channel: siting::channel(&f, basin, sh.depth).unwrap_or_default(), shelter };
                (harbour::plan(&g, &rs, &opt, &w, found.o, found.dir, found.side), found)
            }
            _ => {
                let sh = industry::shape(tech, &opt);
                let found = match exact {
                    Some(o) => Found { o, dir: super::sites::heading_dir(heading.unwrap_or(90.0)), side: 1.0, score: 0.0, why: "placed as asked".into() },
                    None => {
                        let place = |by: Option<Neighbour>, km: f32| {
                            let f = read(by.map_or(near, |b| Vec2::from(b.at)), km);
                            siting::industry(&f, sh.width + 60.0, sh.deep + 20.0, near, by, &others, wind)
                        };
                        let by = sites.iter().filter(|(_, f)| f.kind == beside).min_by(|a, b| Vec2::from(a.1.centre).distance(near).total_cmp(&Vec2::from(b.1.centre).distance(near))).and_then(|(_, f)| f.keep_clear.first().map(|c| Neighbour { at: [c[0], c[1]], radius: c[2], people: 0.0, kind: 0 }));
                        let from = by.map_or(town.map_or(0.0, |t| t.radius), |b| b.radius) / 1000.0;
                        match km {
                            Some(km) => place(by, km)?,
                            // beside its neighbour, else farther along, else by the town
                            None => place(by, from + 3.5).or_else(|_| place(by, from + 9.0)).or_else(|x| if by.is_some() { place(None, town.map_or(0.0, |t| t.radius / 1000.0) + 6.0) } else { Err(x) })?,
                        }
                    }
                };
                (industry::plan(&g, &rs, &opt, found.o, found.dir, found.side), found)
            }
        })
    };
    let mut tries = sizes.iter().map(|z| (z, lay(e, z)));
    let (first, got) = tries.next().ok_or("no size to try")?;
    let (plan, found) = match got {
        Ok(x) => x,
        Err(why) => {
            let (z, (plan, mut found)) = tries.find_map(|(z, r)| r.ok().map(|x| (z, x))).ok_or(why)?;
            found.why = format!("{}; there is no room near here for the usual size ({first}), so this is a smaller one ({z})", found.why);
            (plan, found)
        }
    };
    let issues = super::sites::check(&plan, &EngineGround(e));
    let fac = plan.facility.clone().ok_or("the site came out empty")?;
    let mut out = overview(&name, &fac);
    out["interpreted"] = info;
    out["placed"] = json!({"x": r2(found.o.x), "z": r2(found.o.y), "heading": r2(super::sites::compass(found.dir)), "why": found.why, "town": town.map(|t| t.name.clone())});
    out["buildings"] = json!(plan.buildings.len());
    out["objects"] = json!(plan.objects.len());
    out["notes"] = json!(plan.notes);
    out["issues"] = json!(issues);
    if text("detail") == "full" {
        out["plan"] = serde_json::to_value(&plan).map_err(|x| x.to_string())?;
    }
    let build = p.get("build").and_then(|v| v.as_bool()).unwrap_or(false);
    let clear = p.get("clear_vegetation").and_then(|v| v.as_bool()).unwrap_or(true);
    let max = p.get("max_entities").and_then(|v| v.as_u64()).map_or(ENTITY_LIMIT, |v| v as usize);
    let centre = plan.centre;
    let built = agent::keep_plan(e, &name, plan, p.clone(), build, clear, max)?;
    if build {
        out["built"] = built;
        agent::send_nav(e, &json!({"places": [{"name": fac.name.name, "kind": fac.kind, "pos": centre}]}));
        if p.get("connect").and_then(|v| v.as_bool()).unwrap_or(true) {
            out["road_to_town"] = connect(e, &name, &fac, &rs, seed, false);
        }
        let down = agent::join_up(e);
        if down > 0 {
            out["made_way"] = json!(format!("{down} building(s) of the town stood where the site or its road is now"));
        }
    }
    Ok(out)
}

/// Lay a site's own road to town again, for a site from which a highway network leads to no town.
pub(super) fn join_town(e: &mut Engine, name: &str) -> Option<Value> {
    let (_, f) = facilities().into_iter().find(|(n, _)| n == name)?;
    let (prof, _) = profile_from(&json!({"year": f.year, "technology": f.technology, "region": f.region}));
    let rs = Library::get().resolve(&prof).ok()?;
    Some(connect(e, name, &f, &rs, f.year as u64, true))
}

/// End a line where it first comes onto one of these roads, in its middle, rather than run along on it.
fn stop_at_first(way: &mut Vec<Vec2>, there: &[(Vec<Vec2>, f32)]) {
    let pts = geom::resample(way, 4.0);
    for (i, p) in pts.iter().enumerate().skip(12) {
        let on = there.iter().filter(|(l, _)| l.len() > 1).find_map(|(l, w)| {
            let (d, s) = geom::dist_point_poly(*p, l);
            (d < w * 0.5).then(|| geom::poly_at(l, s).0)
        });
        if let Some(q) = on {
            // (on from a little before, so that it comes in without a kink)
            *way = pts[..i.saturating_sub(2)].to_vec();
            way.push(q);
            return;
        }
    }
}

/// A way that crosses itself goes on straight from where it comes back to. (Where the land falls away before a gate the
/// cheapest climb back to its level can be right round and past the gate again.) The way out of the gate stays.
fn cut_loops(way: &mut Vec<Vec2>) {
    let mut i = 0;
    while i + 3 < way.len() {
        match (i + 2..way.len() - 1).rev().find(|&j| geom::seg_intersect(way[i], way[i + 1], way[j], way[j + 1]).is_some()) {
            Some(mut j) => {
                let from = way[i + 1];
                while j + 2 < way.len() && way[j + 1].distance(from) < 130.0 {
                    j += 1;
                }
                way.drain(i + 2..=j);
            }
            None => i += 1,
        }
    }
}

/// The roads from a site's gates: from the busiest to the nearest road of a town, or to a nearer site's gate unless only
/// a town will do, and from the others to that road.
fn connect(e: &mut Engine, name: &str, f: &Facility, rs: &RuleSet, seed: u64, town: bool) -> Value {
    let Some(g) = f.gates.iter().max_by(|a, b| a.vehicles_per_day.total_cmp(&b.vehicles_per_day)) else { return Value::Null };
    let gate = Vec2::new(g.pos[0], g.pos[2]);
    let from = gate + Vec2::from(g.out) * 45.0;
    let near = agent::plans_where(|n, p| {
        (n != name && !n.starts_with("freight:") && !(town && p.facility.is_some())).then(|| {
            // (another site's roads end at its gate, a town's anywhere)
            let gates: Option<Vec<Vec2>> = p.facility.as_ref().map(|f| f.gates.iter().map(|g| Vec2::new(g.pos[0], g.pos[2])).collect());
            let pts = gates.unwrap_or_else(|| p.roads.iter().filter(|r| r.class != "path" && r.class != "lane").flat_map(|r| r.xz()).collect());
            pts.into_iter().map(|q| (q.distance(from) * if p.facility.is_some() { 1.6 } else { 1.0 }, q, n.to_string())).min_by(|a, b| a.0.total_cmp(&b.0))
        })?
    });
    let Some((d, to, whose)) = near.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)) else { return json!({"note": "no town with roads is planned yet; the gates say where a road should start"}) };
    if d > 14_000.0 {
        return json!({"note": format!("the nearest road is {:.0} km away, too far to join by itself", d / 1000.0)});
    }
    // the streets a road from the gate could come to
    let mut there: Vec<(Vec<Vec2>, f32)> = agent::plans_where(|n, p| (n == whose || !n.starts_with("freight:") && p.facility.is_none()).then(|| p.roads.iter().filter(|r| r.class != "path" && r.class != "lane").map(|r| (r.xz(), r.width_m)).collect::<Vec<_>>())).into_iter().flatten().collect();
    let r = match gate_road(e, name, g, to, &there, rs, seed) {
        Err(x) => return json!({"note": x}),
        Ok(r) => r,
    };
    let (len, steep, main) = (r.length_m, r.steepest_pct, r.xz());
    let mut lay = |e: &mut Engine, n: usize, r: super::roads::Road| {
        let plan = SettlementPlan { roads: vec![r], year: rs.year, centre: from.into(), label: format!("Road to {}", f.name.name), stats: json!({"era": rs.era, "region": rs.region}), ..SettlementPlan::empty() };
        agent::keep_plan(e, &format!("freight:{name}:{n}"), plan, json!({"site": name}), true, true, 4000)
    };
    there.push((main.clone(), r.width_m));
    let mut out = match lay(e, 1, r) {
        Ok(b) => json!({"plan": format!("freight:{name}:1"), "to": whose, "length_m": len.round(), "steepest_pct": steep, "class": g.road_class, "entities": b["entities"]}),
        Err(x) => return json!({"note": x}),
    };
    // the other gates come out on the same road, or it would pass them by and theirs end in the grass
    let mut more = vec![];
    for (i, other) in f.gates.iter().filter(|o| o.id != g.id).enumerate() {
        let at = Vec2::new(other.pos[0], other.pos[2]);
        let (_, s) = geom::dist_point_poly(at + Vec2::from(other.out) * 45.0, &main);
        // (not into the bend before the first gate)
        let to = geom::poly_at(&main, s.max(60.0f32.min(len * 0.5))).0;
        let laid = gate_road(e, name, other, to, &there, rs, seed).and_then(|r| {
            there.push((r.xz(), r.width_m));
            let len = r.length_m;
            lay(e, i + 2, r).map(|_| json!({"gate": other.id, "plan": format!("freight:{name}:{}", i + 2), "length_m": len.round()}))
        });
        more.push(laid.unwrap_or_else(|x| json!({"gate": other.id, "note": x})));
    }
    if !more.is_empty() {
        out["other_gates"] = json!(more);
    }
    out
}

/// A short straight road from the middle of the site's own road that leads to this gate, for a site whose gate looks away
/// from the nearest road of the town: that one, beside the site's own, with no house between them.
fn side_way(e: &Engine, name: &str, g: &super::sites::Gate, there: &[(Vec<Vec2>, f32)], rs: &RuleSet, seed: u64) -> Option<super::roads::Road> {
    let (gate, out) = (Vec2::new(g.pos[0], g.pos[2]), Vec2::from(g.out).normalize_or(Vec2::X));
    let (own, houses) = agent::plans_where(|n, p| {
        let r = (n == name).then(|| p.roads.iter().find(|r| [r.xz().first(), r.xz().last()].into_iter().flatten().any(|q| q.distance(gate) < 6.0)).cloned())??;
        Some((r, p.buildings.iter().map(|b| b.obb.c).collect::<Vec<_>>()))
    })
    .pop()?;
    let line = own.xz();
    let len = geom::poly_len(&line);
    let ahead = gate + out * 45.0;
    // (no nearer to a road straight on)
    let least = there.iter().flat_map(|(l, _)| l).map(|q| q.distance(ahead)).fold(120.0f32, f32::min) + 45.0;
    let spots = there.iter().flat_map(|(l, _)| l).filter_map(|&to| {
        let (d, s) = geom::dist_point_poly(to, &line);
        let from = geom::poly_at(&line, s).0;
        // on the side away from the site's houses, and well inside both ends
        let free = houses.iter().all(|h| (*h - from).dot(to - from) < 0.0);
        (free && d > own.width_m && d < least && s > own.width_m && s < len - own.width_m && (to - gate).dot(out) < -20.0).then_some((d, from, to))
    });
    let (_, from, to) = spots.min_by(|a, b| a.0.total_cmp(&b.0))?;
    if !agent::plans_where(|_, p| p.buildings.iter().any(|b| b.obb.hits_segment(from, to, own.width_m * 0.5)).then_some(())).is_empty() {
        return None;
    }
    let ground = EngineGround(e);
    let mut r = (super::roads::Router { g: &ground, rs, seed }).build_line(0, &g.road_class, &[from, to], "exit").ok()?;
    let y = own.points.iter().min_by(|a, b| Vec2::new(a[0], a[2]).distance(from).total_cmp(&Vec2::new(b[0], b[2]).distance(from)))?[1];
    super::grading::start_level(&mut r, y);
    Some(r)
}

/// A road from a gate of the site `name` towards `to`, as far as the first of the roads `there`.
fn gate_road(e: &Engine, name: &str, g: &super::sites::Gate, to: Vec2, there: &[(Vec<Vec2>, f32)], rs: &RuleSet, seed: u64) -> Result<super::roads::Road, String> {
    let gate = Vec2::new(g.pos[0], g.pos[2]);
    // the site was levelled: its own road says how high the gate lies, not the land that was there
    let level = agent::plans_where(|n, p| {
        (n == name).then(|| p.roads.iter().flat_map(|r| &r.points).map(|q| (Vec2::new(q[0], q[2]).distance(gate), q[1])).min_by(|a, b| a.0.total_cmp(&b.0)))?
    });
    let level = level.first().filter(|l| l.0 < 6.0).map_or(g.pos[1], |l| l.1);
    let done = |mut r: super::roads::Road| {
        super::grading::start_level(&mut r, level);
        r
    };
    // straight on, where a road passes the gate
    let out = Vec2::from(g.out).normalize_or(Vec2::X);
    let ahead = gate + out * 160.0;
    let square = |w: &&[Vec2]| (w[1] - w[0]).normalize_or(out).perp_dot(out).abs() > 0.6;
    let passing = there.iter().flat_map(|(l, _)| l.windows(2)).filter(square).filter_map(|w| geom::seg_intersect(gate, ahead, w[0], w[1])).map(|h| h.0).min_by(|a, b| a.distance(gate).total_cmp(&b.distance(gate)));
    if let Some(p) = passing.filter(|p| p.distance(gate) > 12.0) {
        let ground = EngineGround(e);
        if let Ok(r) = (super::roads::Router { g: &ground, rs, seed }).build_line(0, &g.road_class, &[gate, p], "exit") {
            return Ok(done(r));
        }
    }
    // a road that lies behind the gate, beside the site's own: from the middle of that one, or it would turn back on
    // itself just outside
    if let Some(r) = side_way(e, name, g, there, rs, seed) {
        return Ok(r);
    }
    let from = gate + Vec2::from(g.out) * 45.0;
    let half = from.distance(to) * 0.75 + 400.0;
    let g0 = EngineGround(e);
    let cache = super::terrain::HeightCache::new(&g0, (from + to) * 0.5, half, (half / 500.0).clamp(2.0, 24.0));
    let mut field = super::roads::CostField::default();
    for (_, s) in facilities() {
        field.avoid.extend(s.keep_clear.first().map(|c| (Vec2::new(c[0], c[1]), c[2] * 0.85)).filter(|(c, r)| c.distance(from) > *r && c.distance(to) > *r));
    }
    // round houses, not over them
    let mid = (from + to) * 0.5;
    for near in agent::plans_where(|_, p| {
        let of = |b: &super::settlement::Site| (b.obb.c, b.obb.half.length() + 16.0);
        Some(p.buildings.iter().map(of).filter(|(c, r)| c.distance(mid) < half + r && c.distance(from) > *r && c.distance(to) > *r).collect::<Vec<_>>())
    }) {
        field.avoid.extend(near);
    }
    // no road over the rails, but under their bridges
    for near in agent::networks_where(|_, n| {
        n.rail.as_ref()?;
        let land = |w: &super::highways::plan::Way| {
            let (mut s, mut last, mut out) = (0.0, None::<Vec2>, vec![]);
            for q in w.xz() {
                s += last.map_or(0.0, |l| l.distance(q));
                last = Some(q);
                if q.distance(mid) < half + 10.0 && !w.bridges.iter().any(|b| s > b[0] && s < b[1]) {
                    out.push((q, w.width_m * 0.5 + 5.0));
                }
            }
            out
        };
        Some(n.ways.iter().flat_map(land).collect::<Vec<_>>())
    }) {
        field.avoid.extend(near);
    }
    // and out by the gate, not back through the site
    for own in agent::plans_where(|n, p| {
        (n == name).then(|| {
            let of = |r: &super::roads::Road| super::geom::resample(&r.xz(), 20.0).into_iter().map(|q| (q, r.width_m * 0.5 + 14.0)).collect::<Vec<_>>();
            p.roads.iter().filter(|r| r.points.len() > 1).flat_map(of).filter(|(c, r)| c.distance(from) > *r && c.distance(gate) > *r).collect::<Vec<_>>()
        })
    }) {
        field.avoid.extend(own);
    }
    // lorries need a road also over rough land: deeper cuttings and higher banks where the usual ones do not do
    let mut road = Err(String::new());
    for deeper in [1.0, 2.0, 3.5, 6.0] {
        let mut rs = rs.clone();
        for al in rs.roads.alignments.values_mut() {
            al.max_cut_m *= deeper;
            al.max_fill_m *= deeper;
        }
        let router = super::roads::Router { g: &cache, rs: &rs, seed };
        road = router.route(&g.road_class, from, to, &field).ok_or_else(|| "no way over the land".to_string()).and_then(|mut way| {
            // (room for a wide bend where it turns away from the gate)
            let last = way.len() - 1;
            let mut i = 0;
            way.retain(|p| {
                i += 1;
                i == 1 || i > last || p.distance(from) > 55.0
            });
            way.insert(0, gate);
            cut_loops(&mut way);
            stop_at_first(&mut way, there);
            router.build(0, &g.road_class, &way, "exit")
        });
        if road.is_ok() {
            break;
        }
    }
    road.map(done)
}

/// The sites a town of this size and time has: a port where there is water, an airport once there are any, industry
/// beside them.
pub fn plan_sites(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let q = in_world(e, p);
    let (prof, _) = profile_from(&q);
    let rs = Library::get().resolve(&prof)?;
    let mut kinds: Vec<String> = words(p, "kinds").iter().map(|k| kind_of(k)).collect();
    if kinds.is_empty() {
        kinds = vec!["port".into(), "airport".into(), "industrial".into()];
        if !epoch::has(rs.technology, "airfield") {
            kinds.remove(1);
        }
    }
    // industry last: it goes beside the others
    kinds.sort_by_key(|k| KINDS.iter().position(|x| x == k).map_or(9, |i| [1, 0, 2][i]));
    let prefix = p.get("name").and_then(|v| v.as_str()).map_or(String::new(), |n| if n.ends_with('/') { n.to_string() } else { format!("{n} ") });
    let (mut done, mut left) = (vec![], vec![]);
    for k in kinds {
        let mut c = q.clone();
        for x in ["kinds", "size", "x", "z", "heading"] {
            c.as_object_mut().map(|o| o.remove(x));
        }
        c["kind"] = json!(k);
        c["name"] = json!(format!("{prefix}{k}"));
        match plan_site(e, &c) {
            Ok(v) => done.push(v),
            Err(x) => left.push(json!({"kind": k, "why": x})),
        }
    }
    if done.is_empty() {
        return Err(left.iter().filter_map(|l| l["why"].as_str()).collect::<Vec<_>>().join("; "));
    }
    Ok(json!({"sites": done, "left_out": left}))
}

/// The short account of a site.
fn overview(name: &str, f: &Facility) -> Value {
    let mut v = json!({
        "name": name, "kind": f.kind, "size": f.size, "title": f.name.name, "code": f.name.code, "year": f.year, "technology": r2(f.technology), "centre": f.centre, "elevation_m": f.elevation_m,
        "freight_t_per_day": f.freight_t_per_day.round(), "trucks_per_day": f.trucks_per_day.round(), "passengers_per_day": f.passengers_per_day.round(),
        "gates": f.gates, "loading_places": f.loading.len(), "noise_m": f.noise_m,
    });
    match f.kind.as_str() {
        "airport" => {
            v["runways"] = json!(f.runways.iter().map(|r| json!({"id": r.id, "length_m": r.length_m, "surface": r.surface, "aids": r.aids, "lights": r.lights})).collect::<Vec<_>>());
            v["stands"] = json!(f.stands.len());
            v["flights_per_day"] = json!(f.flights_per_day);
            v["airlines"] = json!(f.operators.iter().map(|o| &o.name).collect::<Vec<_>>());
        }
        "port" => {
            v["berths"] = json!(f.berths.iter().map(|b| json!({"id": b.id, "kind": b.kind, "max_ship_m": b.max_ship_m, "max_draught_m": b.max_draught_m, "operator": b.operator})).collect::<Vec<_>>());
            v["channel_depth_m"] = json!(f.channel_depth_m);
            v["ships_per_day"] = json!(f.ships_per_day);
            v["lines"] = json!(f.operators.iter().map(|o| &o.name).collect::<Vec<_>>());
        }
        _ => {}
    }
    if !f.firms.is_empty() {
        v["firms"] = json!(f.firms.iter().map(|x| json!({"name": x.name.name, "kind": x.kind, "makes": x.makes, "needs": x.needs, "pos": x.pos})).collect::<Vec<_>>());
    }
    v
}

/// Whether a site is kept under this name.
pub(super) fn is_site(name: &str) -> bool {
    facilities().iter().any(|(n, _)| n == name)
}

fn site(name: &str) -> Result<(String, Arc<Facility>), String> {
    let all = facilities();
    all.iter().find(|(n, f)| n == name || f.name.name.eq_ignore_ascii_case(name)).cloned().ok_or_else(|| {
        let l: Vec<&str> = all.iter().map(|x| x.0.as_str()).collect();
        format!("no site named '{name}'{}; sites: [{}]", super::did_you_mean(name, l.iter().copied()), l.join(", "))
    })
}

/// The site a call means: by name, or the nearest of a kind.
fn site_for(e: &Engine, p: &Value, kind: &str) -> Result<(String, Arc<Facility>), String> {
    if let Some(n) = p.get("site").and_then(|v| v.as_str()) {
        let s = site(n)?;
        return if s.1.kind == kind { Ok(s) } else { Err(format!("'{n}' is an {}, not an {kind}", s.1.kind).replace("an port", "a port")) };
    }
    let me = player_xz(e);
    facilities().into_iter().filter(|(_, f)| f.kind == kind).min_by(|a, b| Vec2::from(a.1.centre).distance(me).total_cmp(&Vec2::from(b.1.centre).distance(me))).ok_or_else(|| format!("there is no {kind} yet: plan_site {{kind: \"{kind}\", build: true}} makes one"))
}

pub fn site_info(_e: &mut Engine, p: &Value) -> Result<Value, String> {
    match p.get("site").and_then(|v| v.as_str()) {
        None => Ok(json!({"sites": facilities().iter().map(|(n, f)| overview(n, f)).collect::<Vec<_>>()})),
        Some(n) => {
            let (n, f) = site(n)?;
            let mut v = overview(&n, &f);
            if let Some(s) = p.get("section").and_then(|v| v.as_str()) {
                let all = serde_json::to_value(&*f).map_err(|x| x.to_string())?;
                if s == "all" {
                    v["facility"] = all;
                } else {
                    let keys: Vec<&str> = all.as_object().map_or(vec![], |o| o.keys().map(|k| k.as_str()).collect());
                    v[s] = all.get(s).cloned().ok_or_else(|| format!("no section '{s}'{}; sections: all, {}", super::did_you_mean(s, keys.iter().copied()), keys.join(", ")))?;
                }
            }
            Ok(v)
        }
    }
}

pub fn clear_site(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let name = p.get("site").and_then(|v| v.as_str()).ok_or("site is required")?;
    let (n, _) = site(name)?;
    forget(e, &n);
    let mut road = false;
    for r in agent::plans_where(|k, _| k.starts_with(&format!("freight:{n}:")).then(|| k.to_string())) {
        road |= agent::forget_plan(e, &r);
    }
    Ok(json!({"cleared": n, "road_cleared": road}))
}

pub fn flight_procedure(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (n, f) = site_for(e, p, "airport")?;
    let what = p.get("procedure").and_then(|v| v.as_str()).unwrap_or("circuit");
    let model = p.get("aircraft").and_then(|v| v.as_str()).unwrap_or(match f.size.as_str() { "field" => "biplane", "airstrip" => "light", _ => "narrow" });
    let h = flight::handling(model);
    let wind = fnum(p, "wind_from").unwrap_or(250.0);
    // a runway is asked for by its number as spoken on the radio: "27L"; without one, into the wind
    let (r, end) = match p.get("runway").and_then(|v| v.as_str()) {
        Some(id) => f.runways.iter().find_map(|r| r.ident.iter().position(|i| i.trim_start_matches('0').eq_ignore_ascii_case(id.trim_start_matches('0'))).map(|k| (r, k))).ok_or_else(|| format!("no runway {id}; there are {}", f.runways.iter().flat_map(|r| r.ident.clone()).collect::<Vec<_>>().join(", ")))?,
        None => f.runways.first().map(|r| (r, flight::into_wind(r, wind))).ok_or("this airport has no runway")?,
    };
    let stand = || match p.get("stand").and_then(|v| v.as_str()) {
        Some(s) => f.stands.iter().find(|x| x.id.eq_ignore_ascii_case(s)).ok_or_else(|| format!("no stand {s}; there are {}", f.stands.iter().map(|x| x.id.as_str()).collect::<Vec<_>>().join(", "))),
        None => f.stands.first().ok_or_else(|| "this airport has no stands".to_string()),
    };
    let far = fnum(p, "distance_m").unwrap_or(9000.0);
    let legs = match what {
        "approach" => flight::approach(r, end, &h, far),
        "departure" => flight::departure(r, end, &h, far),
        "circuit" => flight::circuit(&f, r, end, &h),
        "hold" => flight::hold(&f, r, end, &h),
        "taxi_in" => flight::taxi_in(&f, flight::approach(r, end, &h, far).last().map_or(glam::Vec3::ZERO, |l| l.pos.into()), stand()?, &h),
        "taxi_out" => {
            let (mut a, b) = flight::taxi_out(&f, stand()?, r, end, &h);
            a.extend(b);
            a
        }
        x => return Err(format!("unknown procedure '{x}'{}; use approach, departure, circuit, hold, taxi_in or taxi_out", super::did_you_mean(x, ["approach", "departure", "circuit", "hold", "taxi_in", "taxi_out"].into_iter()))),
    };
    let t = flight::Track::new(legs.clone());
    Ok(json!({"site": n, "runway": r.ident[end], "heading_deg": r2((r.heading_deg + end as f32 * 180.0) % 360.0), "length_m": r.length_m, "aids": r.aids, "circuit": f.circuit, "aircraft": model, "handling": h, "seconds": t.duration().round(), "points": legs,
        "note": "points are [x, y, z] in the site frame with the speed (m/s) at each and the phase that begins there"}))
}

pub fn shipping_route(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (n, f) = site_for(e, p, "port")?;
    let ids = || f.berths.iter().map(|b| format!("{} ({})", b.id, b.kind)).collect::<Vec<_>>().join(", ");
    let b = match p.get("berth").and_then(|v| v.as_str()) {
        Some(k) => f.berths.iter().find(|b| b.id == k || b.kind == k).ok_or_else(|| format!("no berth {k}; there are {}", ids()))?,
        None => f.berths.first().ok_or("this port has no berths")?,
    };
    let mut legs = flight::ship_route(&f, b, e.water_level());
    let out = p.get("direction").and_then(|v| v.as_str()) == Some("out");
    if out {
        legs.reverse();
    }
    let t = flight::Track::new(legs.clone());
    Ok(json!({"site": n, "berth": b, "direction": if out { "out" } else { "in" }, "channel_depth_m": f.channel_depth_m, "turning_circle": f.turning, "anchorage": f.anchorage, "minutes": (t.duration() / 6.0).round() / 10.0, "points": legs}))
}

// ------------------------------------------------------------------ goods

/// What stands at a loading place now.
fn stock(key: &str, l: &super::sites::Loading) -> f32 {
    STOCK.lock().unwrap_or_else(|e| e.into_inner()).get(key).copied().unwrap_or(l.tonnes_per_day.min(l.capacity_t))
}

/// Jobs for lorries, ships and aircraft: goods that lie somewhere and are wanted elsewhere.
pub fn jobs(all: &[(String, Arc<Facility>)], town: Option<(&str, Vec2)>, by: &str, count: usize, seed: u64) -> Vec<Value> {
    let places: Vec<(&String, &Facility, &super::sites::Loading)> = all.iter().flat_map(|(n, f)| f.loading.iter().map(move |l| (n, &**f, l))).collect();
    let mut r = Rng::new(seed ^ 0x10ad);
    let mut out: Vec<Value> = vec![];
    if places.is_empty() {
        return out;
    }
    for _ in 0..count * 12 {
        if out.len() >= count {
            break;
        }
        let (n, f, a) = places[r.int(0, places.len() as i64 - 1) as usize];
        let fits = match by { "ship" => a.kind == "quay", "aircraft" => a.kind == "air_cargo", "lorry" => a.kind != "quay" || f.technology < 5.0, _ => true };
        let Some(goods) = (!a.out.is_empty() && fits).then(|| a.out[r.int(0, a.out.len() as i64 - 1) as usize].clone()) else { continue };
        let takers: Vec<_> = places.iter().filter(|(m, _, b)| (*m != n || b.firm != a.firm) && b.needs.contains(&goods) && match by { "ship" => b.kind == "quay" && *m != n, "aircraft" => b.kind == "air_cargo" && *m != n, _ => true }).collect();
        let vehicle = match (by, a.kind.as_str()) { ("ship", _) => "ship", ("aircraft", _) | (_, "air_cargo") if by != "lorry" => "aircraft", _ => if epoch::has(f.technology, "motor_road") { "lorry" } else { "cart" } };
        let load = match vehicle { "ship" => 4000.0, "aircraft" => 18.0, "lorry" => if epoch::has(f.technology, "motorway") { 24.0 } else { 5.0 }, _ => 0.9 };
        let tonnes = r2((load * r.range([0.45, 1.0])).min(a.capacity_t.max(0.5)));
        let from = Vec2::new(a.pos[0], a.pos[2]);
        let (to, at) = if let Some((m, g, b)) = (!takers.is_empty()).then(|| takers[r.int(0, takers.len() as i64 - 1) as usize]) {
            (json!({"site": m, "title": g.name.name, "place": b.id, "firm": b.firm, "pos": b.pos, "zone": b.zone, "yaw_deg": b.yaw_deg}), Vec2::new(b.pos[0], b.pos[2]))
        } else if let Some((t, c)) = town.filter(|_| matches!(vehicle, "lorry" | "cart")) {
            (json!({"town": t, "pos": [r2(c.x), Value::Null, r2(c.y)]}), c)
        } else if matches!(vehicle, "ship" | "aircraft") {
            // nobody here takes it: it goes abroad, out of the channel or up the departure
            (json!({"abroad": names::company("town", seed ^ out.len() as u64, &names::Place::new(&f.region, f.year, "")).name}), from + Vec2::X * 20_000.0)
        } else {
            continue;
        };
        let d = from.distance(at);
        let pay = (30.0 + tonnes * (1.5 + d / 1000.0 * 0.9) * if vehicle == "ship" { 0.12 } else if vehicle == "aircraft" { 6.0 } else { 1.0 }).round();
        let id = format!("job-{:x}", (seed ^ geom::hash_str(&format!("{n}{}{goods}{at}", a.id))) & 0xff_ffff);
        if out.iter().any(|o| o["id"] == json!(id)) {
            continue;
        }
        out.push(json!({"id": id, "vehicle": vehicle, "goods": goods, "tonnes": tonnes, "from": {"site": n, "title": f.name.name, "place": a.id, "firm": a.firm, "pos": a.pos, "zone": a.zone, "yaw_deg": a.yaw_deg}, "to": to, "distance_m": d.round(), "pay": pay, "load_seconds": (tonnes / a.tonnes_per_hour.max(1.0) * 3600.0).round()}));
    }
    out
}

pub fn site_jobs(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let all = match p.get("site").and_then(|v| v.as_str()) {
        // jobs that start at one site may still end at another
        Some(n) => { site(n)?; facilities() }
        None => facilities(),
    };
    if all.is_empty() {
        return Err("there are no sites yet: plan_site makes a port, an airport or an industrial zone".into());
    }
    let me = player_xz(e);
    let t = towns().into_iter().min_by(|a, b| a.at.distance(me).total_cmp(&b.at.distance(me)));
    let by = p.get("vehicle").and_then(|v| v.as_str()).unwrap_or("any");
    let count = p.get("count").and_then(|v| v.as_u64()).unwrap_or(6).min(60) as usize;
    // (new ones every hour of the game's clock)
    let seed = p.get("seed").and_then(|v| v.as_u64()).unwrap_or((e.time / 3600.0) as u64);
    let only = p.get("site").and_then(|v| v.as_str()).map(|n| site(n).map(|s| s.0)).transpose()?;
    let mut l = jobs(&all, t.as_ref().map(|t| (t.name.as_str(), t.at)), by, if only.is_some() { count * 6 } else { count }, seed);
    if let Some(n) = only {
        l.retain(|j| j["from"]["site"] == json!(n));
        l.truncate(count);
    }
    Ok(json!({"jobs": l, "note": "Drive, sail or fly to from.pos and stop inside its zone; site_cargo takes the goods up and puts them down."}))
}

pub fn site_cargo(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (n, f) = site(p.get("site").and_then(|v| v.as_str()).ok_or("site is required")?)?;
    let id = p.get("place").and_then(|v| v.as_str()).ok_or("place is required: a loading place of the site (site_info section loading)")?;
    let l = f.loading.iter().find(|l| l.id == id).ok_or_else(|| format!("no loading place '{id}'{}", super::did_you_mean(id, f.loading.iter().map(|l| l.id.as_str()))))?;
    if let Some(at) = pair(p, "pos") {
        // inside the marked ground, with half a metre to spare
        let d = at - Vec2::new(l.pos[0], l.pos[2]);
        let u = flight::yaw_dir(l.yaw_deg);
        let (x, z) = (d.perp_dot(u).abs(), d.dot(u).abs());
        if x > l.zone[0] * 0.5 + 0.5 || z > l.zone[1] * 0.5 + 0.5 {
            return Ok(json!({"ok": false, "why": format!("{:.0} m away from the loading place: stop at {:?}", d.length(), [l.pos[0], l.pos[2]]), "pos": l.pos, "zone": l.zone, "yaw_deg": l.yaw_deg}));
        }
    }
    let key = format!("{n}/{id}");
    let have = stock(&key, l);
    let take = fnum(p, "load").unwrap_or(0.0).max(0.0).min(have);
    let give = fnum(p, "unload").unwrap_or(0.0).max(0.0).min((l.capacity_t - have + take).max(0.0));
    let now = have - take + give;
    if take + give > 0.0 {
        STOCK.lock().unwrap_or_else(|e| e.into_inner()).insert(key, now);
        e.agent.emit(e.time, "site_cargo", json!({"site": n, "place": id, "loaded_t": take, "unloaded_t": give, "stock_t": now}));
    }
    Ok(json!({"ok": true, "site": n, "place": id, "firm": l.firm, "goods_out": l.out, "goods_in": l.needs, "loaded_t": r2(take), "unloaded_t": r2(give), "stock_t": r2(now), "capacity_t": l.capacity_t, "seconds": ((take + give) / l.tonnes_per_hour.max(1.0) * 3600.0).round()}))
}

pub fn tools(place: Vec<Param>) -> Vec<Tool> {
    vec![
        Tool::new("plan_site", "architect", "Plan a port, an airport or an industrial zone and optionally build it, with everything it needs to work: level ground, runways with numbers, lights and approach aids, taxiways, stands, terminals, tower and hangars; or a dredged basin, quays, cranes, ships, container yards and a buoyed channel; or works with yards, docks, chimneys and tanks. What it is follows the year and technology: a beach with canoes, a Roman mole, steam-age piers or a container terminal from the same call. It is put where it belongs: an airport on flat ground along the wind, clear of houses under its approach; a port on sheltered deep water; industry beside the port or the airport, else down wind of the town. Names of the site, its airlines, shipping lines and firms are made up unless the lore tool sets them ('<site>/<id>').")
            .params(place)
            .param(string("kind", "airport, port or industrial.").req())
            .param(string("size", "airport: field, airstrip, regional, international, spaceport. port: landing, harbour, port, major. industrial: small, medium, large. Default: what the population and the time would have."))
            .param(int("population", "People it serves (default: the town's).").range(1.0, 5.0e7))
            .param(string("town", "The planned settlement or city it belongs to (default: the nearest one)."))
            .param(string("town_name", "What the town is called on signs (default: its plan name if it has one of its own, else made up)."))
            .param(arr("near", "[x, z] to search round (default: the town, else the player)."))
            .param(num("x", "Exact place: middle of the first runway or of the zone. A port still moves to the shore nearest to it."))
            .param(num("z", "Exact place, Z."))
            .param(num("heading", "Compass direction of the runway, quay or zone road in degrees (default: the best one).").range(0.0, 360.0))
            .param(num("search_km", "How far to look for a site.").range(1.0, 30.0))
            .param(num("distance_km", "Airports: distance wanted from the town centre.").range(0.0, 30.0))
            .param(num("wind_from", "Compass direction the wind usually blows from (default 250).").range(0.0, 360.0))
            .param(arr("terminals", "Ports: the waterfront wanted, of tanker, bulk, shipyard, container, general, ro_ro, fishing, ferry, passenger (default: what its size and time would have)."))
            .param(arr("works", "Industrial zones: the works wanted, e.g. refinery, steelworks, vehicle_plant, freight, brewery (default: what the time and the neighbour suggest)."))
            .param(string("beside", "Industrial zones: port, airport or town (default: the port, else the airport, if one is near)."))
            .param(boolean("connect", "When building: also lay a road from its gate to the nearest town road (default true)."))
            .param(int("seed", "Variation seed (default 1).").min(0.0))
            .param(string("name", "Name to keep it under (default: its kind). The same name again replaces it."))
            .param(boolean("build", "Build it in the world."))
            .param(boolean("clear_vegetation", "When building: fell the trees along its roads (default true)."))
            .param(int("max_entities", "Most entities to spawn when building.").range(1.0, 262144.0))
            .param(string("detail", "summary (default) or full (the whole plan).").choices(&["summary", "full"]))
            .returns("{name, kind, size, title, placed: {x, z, heading, why}, runways | berths | firms, gates, freight_t_per_day, trucks_per_day, notes, issues, built?, road_to_town?}")
            .run(plan_site)
            .edits(),
        Tool::new("plan_sites", "architect", "Plan (and build) all the sites a town of its size and time has, each where it belongs: a port if there is water, an airport once people fly, and industry beside them. Takes the parameters of plan_site.")
            .param(arr("kinds", "Which of airport, port, industrial (default: all that the time knows)."))
            .param(string("town", "The planned settlement or city (default: the nearest one)."))
            .param(string("town_name", "What the town is called on signs."))
            .param(arr("near", "[x, z] to search round (default: the town, else the player)."))
            .param(int("population", "People they serve.").range(1.0, 5.0e7))
            .param(num("year", "Calendar year.").range(-10000.0, 3000.0))
            .param(num("technology", "Technology level, 0 to 10 (default: usual for the year).").range(0.0, 10.0))
            .param(string("region", "Region of the rules, e.g. western_europe."))
            .param(int("seed", "Variation seed (default 1).").min(0.0))
            .param(string("name", "Put before the kind in each site's name."))
            .param(boolean("build", "Build them in the world."))
            .param(boolean("connect", "Lay roads to the town (default true)."))
            .returns("{sites: [as plan_site], left_out: [{kind, why}]}")
            .run(plan_sites)
            .edits(),
        Tool::new("site_info", "architect", "The ports, airports and industrial zones there are, or one of them with a section of its working data: runways, taxiways, stands, berths, channel, loading, firms, gates, keep_clear, operators, or all.")
            .param(string("site", "Its name or title (default: a list of all)."))
            .param(string("section", "One section of its data in full."))
            .returns("{sites} | the site with the section")
            .run(site_info)
            .read_only(),
        Tool::new("clear_site", "architect", "Take a port, airport or industrial zone out of the world, with its level ground and the road that was laid to it.")
            .param(string("site", "Its name.").req())
            .returns("{cleared, road_cleared}")
            .run(clear_site)
            .edits(),
        Tool::new("flight_procedure", "architect", "The path an aircraft flies or taxis at an airport, as points with speeds: approach (three-degree slope to the touchdown point and the braking), departure, circuit (upwind, crosswind, downwind, base, final), hold, taxi_in and taxi_out (with the pushback). For autopilots, traffic, markers in the sky and landing guidance.")
            .param(string("site", "The airport (default: the nearest)."))
            .param(string("procedure", "Default circuit.").choices(&["approach", "departure", "circuit", "hold", "taxi_in", "taxi_out"]))
            .param(string("runway", "Runway end by its number, e.g. 27L (default: into the wind)."))
            .param(string("aircraft", "biplane, light, trimotor, airliner2, airliner4, turboprop, narrow, wide, freighter, helicopter, evtol, spaceplane."))
            .param(string("stand", "For taxi_in and taxi_out: the stand (default: the first)."))
            .param(num("distance_m", "How far out an approach begins or a departure ends (default 9000).").range(500.0, 40000.0))
            .param(num("wind_from", "Compass direction the wind blows from (default 250).").range(0.0, 360.0))
            .returns("{site, runway, heading_deg, handling, seconds, points: [{pos, speed, phase}]}")
            .run(flight_procedure)
            .read_only(),
        Tool::new("shipping_route", "architect", "The way of a ship between the open sea and a berth: the buoyed channel, the turning basin and alongside, with speeds, depth and the anchorage.")
            .param(string("site", "The port (default: the nearest)."))
            .param(string("berth", "Berth id or kind (default: the first)."))
            .param(string("direction", "in (default) or out.").choices(&["in", "out"]))
            .returns("{site, berth, channel_depth_m, turning_circle, anchorage, minutes, points}")
            .run(shipping_route)
            .read_only(),
        Tool::new("site_jobs", "architect", "Transport jobs between the loading places of all sites and the town: what is made in one place and needed in another, with pay, distance and loading time. New ones each hour.")
            .param(string("site", "Only jobs that start here."))
            .param(string("vehicle", "any (default), lorry, ship or aircraft.").choices(&["any", "lorry", "ship", "aircraft"]))
            .param(int("count", "How many (default 6).").range(1.0, 60.0))
            .param(int("seed", "Fix the choice.").min(0.0))
            .returns("{jobs: [{id, vehicle, goods, tonnes, from, to, distance_m, pay, load_seconds}]}")
            .run(site_jobs)
            .read_only(),
        Tool::new("site_cargo", "architect", "Load or unload at a loading place of a site: checks that the vehicle stands in its zone (pass pos), moves the goods and says how long it takes. Stocks are saved with the scene. Event site_cargo.")
            .param(string("site", "The site.").req())
            .param(string("place", "The loading place (site_info section loading).").req())
            .param(arr("pos", "[x, z] of the vehicle; outside the zone nothing is moved."))
            .param(num("load", "Tonnes to take from it.").min(0.0))
            .param(num("unload", "Tonnes to put down.").min(0.0))
            .returns("{ok, loaded_t, unloaded_t, stock_t, seconds}")
            .run(site_cargo),
        Tool::new("site_traffic", "architect", "Aircraft and ships that come and go at the airports and ports near the player: they fly the approach, land, taxi to a free stand, turn round, are pushed back and leave; ships use the channel and lie at their berths. On by default. Events aircraft_landed, aircraft_departed, ship_arrived, ship_departed.")
            .param(boolean("on", "Switch it on or off."))
            .param(num("rate", "How busy: 1 is usual, 0 stops new movements.").range(0.0, 10.0))
            .param(num("wind_from", "Compass direction the wind blows from: aircraft land into it.").range(0.0, 360.0))
            .param(string("now", "Start one movement at once where one is possible.").choices(&["arrival", "departure"]))
            .param(string("site", "The site for `now` (default: the nearest)."))
            .returns("{on, rate, wind_from, moving: [{site, id, what, phase, speed_ms, height_m, operator}], waiting}")
            .run(site_traffic::site_traffic),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The way out of an airport's gate went right round and past the gate again, across its own lanes.
    #[test]
    fn a_way_from_a_gate_does_not_cross_itself() {
        let at = |l: &[[f32; 2]]| l.iter().map(|p| Vec2::from(*p)).collect::<Vec<_>>();
        let mut way = at(&[[0.0, 0.0], [0.0, -45.0], [57.0, -145.0], [149.0, -98.0], [149.0, -52.0], [57.0, -6.0], [-82.0, -6.0], [-128.0, -6.0], [-174.0, -6.0], [-900.0, -60.0]]);
        cut_loops(&mut way);
        assert_eq!(way, at(&[[0.0, 0.0], [0.0, -45.0], [-128.0, -6.0], [-174.0, -6.0], [-900.0, -60.0]]));
        let plain = at(&[[0.0, 0.0], [0.0, -45.0], [80.0, -90.0], [160.0, -90.0], [300.0, 40.0]]);
        let mut same = plain.clone();
        cut_loops(&mut same);
        assert_eq!(same, plain);
    }
}
