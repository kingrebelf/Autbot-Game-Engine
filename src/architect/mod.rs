//! Architect: rule-driven procedural settlements, roads and buildings.
//!
//! The rules live in `rules/architect/*.json` (compiled into the binary; a
//! folder of the same name next to the executable overrides them). A place is
//! described by a `Profile`: era, region, wealth and settlement kind, plus
//! optional overrides. `Library::resolve` merges the layers into one
//! `RuleSet`, and the generators (`roads`, `settlement`, `floorplan`) read
//! every number from it. `validate` checks any plan, generated or hand-made,
//! against the same rules.
//!
//! Everything is deterministic: the same profile, seed and terrain give the
//! same plan on every machine.

pub mod agent;
pub mod airport;
pub mod city;
pub mod civic;
pub mod clash;
mod clutter;
pub mod craft;
pub mod doorplates;
pub mod draw;
pub(crate) mod ends;
pub mod epoch;
mod fittings;
mod fittings_civic;
mod fittings_public;
mod fittings_service;
mod fittings_works;
pub mod flight;
mod fittings_trade;
pub mod floorplan;
pub mod furniture;
pub mod geom;
mod gardens;
mod greenery;
pub mod grade;
mod grading;
pub mod highways;
pub mod railways;
pub mod interior;
mod grounds;
pub(crate) mod halls;
mod halls_fill;
mod hydrant;
pub(crate) mod junctions;
pub mod kit;
pub mod harbour;
pub mod industry;
pub mod kit_sites;
pub mod lettering;
pub mod lod;
pub mod names;
pub mod props;
pub mod roads;
pub mod rules;
pub mod settlement;
mod shapes;
pub mod fittings_transport;
pub mod terminal;
pub mod site_tools;
pub mod site_traffic;
pub mod sitedraw;
pub mod sitekit;
pub mod sites;
pub mod siting;
pub mod signs;
mod open_ground;
mod apron;
mod terraces;
mod trails;
pub mod skyline;
mod stock;
mod streets;
pub mod trades;
pub mod yards;
pub mod terrain;
pub mod validate;
pub(crate) mod wheeled;
#[cfg(test)]
mod tests;

use rules::RuleSet;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

const BASE: &str = include_str!("../../rules/architect/base.json");
const ROOMS: &str = include_str!("../../rules/architect/rooms.json");
const BUILDINGS: &str = include_str!("../../rules/architect/buildings.json");
const ERAS: &str = include_str!("../../rules/architect/eras.json");
const REGIONS: &str = include_str!("../../rules/architect/regions.json");
const TRADES: &str = include_str!("../../rules/architect/trades.json");
const WEALTH: &str = include_str!("../../rules/architect/wealth.json");
const SETTLEMENTS: &str = include_str!("../../rules/architect/settlements.json");

pub const TIERS: [&str; 5] = ["poor", "working", "middle", "affluent", "elite"];

/// What to build: the four knobs plus free-form overrides.
#[derive(Clone, Debug)]
pub struct Profile {
    pub era: String,
    pub region: String,
    pub wealth: String,
    pub settlement: String,
    /// Calendar year (negative = BCE) and technology level 0 to 10 (`epoch`): what can be built at all.
    pub year: i32,
    pub technology: f32,
    /// Deep-merged last: any field of the RuleSet (see describe_rules).
    pub overrides: Value,
}

impl Default for Profile {
    fn default() -> Self {
        Profile { era: "modern".into(), region: "north_america".into(), wealth: "middle".into(), settlement: "town".into(), year: epoch::TODAY, technology: epoch::tech_of(epoch::TODAY), overrides: Value::Null }
    }
}

pub struct Library {
    base: Value,
    eras: Map<String, Value>,
    regions: Map<String, Value>,
    wealth: Map<String, Value>,
    settlements: Map<String, Value>,
}

fn parse(name: &str, s: &str) -> Value {
    serde_json::from_str(s).unwrap_or_else(|e| panic!("rules/architect/{name}: {e}"))
}

pub(crate) fn read_override(name: &str, builtin: &'static str) -> String {
    // A rules/architect folder next to the executable (or in the working
    // directory) replaces the built-in file of the same name.
    let mut paths = vec![std::path::PathBuf::from("rules/architect").join(name)];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("rules/architect").join(name));
        }
    }
    for p in paths {
        if let Ok(s) = std::fs::read_to_string(&p) {
            if serde_json::from_str::<Value>(&s).is_ok_and(|v| v.is_object()) {
                return s;
            }
            log::warn!("architect: {} is not a JSON object, using the built-in rules", p.display());
        }
    }
    builtin.to_string()
}

/// Deep merge: objects merge key by key, everything else is replaced.
pub fn merge(dst: &mut Value, src: &Value) {
    match (dst, src) {
        (Value::Object(d), Value::Object(s)) => {
            for (k, v) in s {
                if k.starts_with('_') {
                    continue;
                }
                match d.get_mut(k) {
                    Some(dv) if dv.is_object() && v.is_object() => merge(dv, v),
                    _ => {
                        d.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (d, s) => *d = s.clone(),
    }
}

fn strip(v: &Value, keys: &[&str]) -> Value {
    let mut v = v.clone();
    if let Some(o) = v.as_object_mut() {
        for k in keys {
            o.remove(*k);
        }
    }
    v
}

thread_local! {
    static IN_FULL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `skip_serializing_if` of the fields of a plan that tools do not show, but that a saved scene needs: left out unless
/// the plan is being written by `in_full`.
pub(crate) fn brief<T>(_: &T) -> bool {
    !IN_FULL.with(|f| f.get())
}

/// A plan with every field, to be read back later.
pub(crate) fn in_full(v: &impl serde::Serialize) -> Result<Value, String> {
    let old = IN_FULL.with(|f| f.replace(true));
    let out = serde_json::to_value(v);
    IN_FULL.with(|f| f.set(old));
    out.map_err(|e| e.to_string())
}

static LIB: OnceLock<Library> = OnceLock::new();

impl Library {
    pub fn get() -> &'static Library {
        LIB.get_or_init(Library::load)
    }

    pub fn load() -> Library {
        let mut base = parse("base.json", &read_override("base.json", BASE));
        let rooms = parse("rooms.json", &read_override("rooms.json", ROOMS));
        let b = parse("buildings.json", &read_override("buildings.json", BUILDINGS));
        merge(&mut base, &json!({"furniture": rooms["furniture"], "rooms": rooms["rooms"]}));
        merge(&mut base, &json!({"buildings": b["buildings"], "rooms": b["rooms"]}));
        merge(&mut base, &json!({"buildings": b["units"]}));
        // the rooms and furniture of public buildings live beside their briefs
        let civic = parse("civic.json", &read_override("civic.json", civic::RULES));
        merge(&mut base, &json!({"furniture": civic["furniture"], "rooms": civic["rooms"]}));
        let t = parse("trades.json", &read_override("trades.json", TRADES));
        merge(&mut base, &json!({"trades": t["trades"]}));
        let take = |name: &str, s: &'static str, key: &str| -> Map<String, Value> { parse(name, &read_override(name, s))[key].as_object().cloned().unwrap_or_default() };
        Library { base, eras: take("eras.json", ERAS, "eras"), regions: take("regions.json", REGIONS, "regions"), wealth: take("wealth.json", WEALTH, "wealth"), settlements: take("settlements.json", SETTLEMENTS, "settlements") }
    }

    /// What the floor of a shop of this trade is laid with: tiles, boards, stone or "".
    pub fn trade_floor(&self, trade: &str) -> &str {
        self.base["trades"][trade]["floor"].as_str().unwrap_or("")
    }

    /// The category of a type of building (residential, industrial, transport...), "" if it is unknown.
    pub fn category(&self, building: &str) -> &str {
        self.base["buildings"][building]["category"].as_str().unwrap_or("")
    }

    /// What the outside walls of a type of building are made of, "" if its rules do not say.
    pub fn wall_of(&self, building: &str) -> &str {
        self.base["buildings"][building]["wall_material"].as_str().unwrap_or("")
    }

    pub fn eras(&self) -> Vec<&str> {
        self.eras.keys().map(|s| s.as_str()).collect()
    }
    pub fn regions(&self) -> Vec<&str> {
        self.regions.keys().map(|s| s.as_str()).collect()
    }
    pub fn wealth_levels(&self) -> Vec<&str> {
        self.wealth.keys().map(|s| s.as_str()).collect()
    }
    pub fn settlement_kinds(&self) -> Vec<&str> {
        self.settlements.keys().map(|s| s.as_str()).collect()
    }

    fn check(&self, p: &Profile) -> Result<(), String> {
        let chk = |what: &str, v: &str, m: &Map<String, Value>| -> Result<(), String> {
            if m.contains_key(v) { Ok(()) } else { Err(format!("unknown {what} '{v}'{}. Choose from: {}", did_you_mean(v, m.keys().map(|s| s.as_str())), m.keys().cloned().collect::<Vec<_>>().join(", "))) }
        };
        chk("era", &p.era, &self.eras)?;
        chk("region", &p.region, &self.regions)?;
        chk("wealth", &p.wealth, &self.wealth)?;
        chk("settlement", &p.settlement, &self.settlements)
    }

    /// Merge the layers for a profile into one RuleSet.
    pub fn resolve(&self, p: &Profile) -> Result<RuleSet, String> {
        self.check(p)?;
        let meta = ["label", "keywords", "by_era", "notes", "wealth_shift"];
        let mut v = self.base.clone();
        let mut notes: Vec<Value> = vec![];
        let mut shift: Option<Value> = None;
        let era = &self.eras[&p.era];
        let layers: Vec<&Value> = vec![era, &self.regions[&p.region], &self.wealth[&p.wealth], &self.settlements[&p.settlement]];
        for (i, l) in layers.into_iter().enumerate() {
            // a region's homes for a tier replace the era's (Japanese villagers live in minka,
            // not in English cottages with a minka among them)
            let replace_homes = |v: &mut Value, src: &Value| {
                // a settlement kind that names its wealth mix names all of it (a shanty town
                // has no villas because the base mix had a few)
                if i == 3 && src.get("wealth_mix").is_some_and(|w| w.is_object()) {
                    if let Some(o) = v.as_object_mut() {
                        o.remove("wealth_mix");
                    }
                }
                if i == 1 {
                    if let (Some(h), Some(dst)) = (src.get("housing").and_then(|h| h.as_object()), v.get_mut("housing").and_then(|h| h.as_object_mut())) {
                        for tier in h.keys() {
                            dst.remove(tier);
                        }
                    }
                }
            };
            let flat = strip(l, &meta);
            replace_homes(&mut v, &flat);
            merge(&mut v, &flat);
            if let Some(be) = l.get("by_era").and_then(|b| b.get(&p.era)) {
                replace_homes(&mut v, be);
                merge(&mut v, be);
            }
            if let Some(n) = l.get("notes").and_then(|n| n.as_array()) {
                notes.extend(n.iter().cloned());
            }
            if let Some(s) = l.get("wealth_shift") {
                shift = Some(s.clone());
            }
        }
        if !p.overrides.is_null() {
            merge(&mut v, &p.overrides);
        }
        v["notes"] = Value::Array(notes);
        let label = format!(
            "{} {} {}, {}",
            self.wealth[&p.wealth]["label"].as_str().unwrap_or(&p.wealth),
            era["label"].as_str().unwrap_or(&p.era).split(" (").next().unwrap_or(""),
            self.settlements[&p.settlement]["label"].as_str().unwrap_or(&p.settlement).to_lowercase(),
            self.regions[&p.region]["label"].as_str().unwrap_or(&p.region)
        );
        let mut rs: RuleSet = serde_json::from_value(v).map_err(|e| format!("rules do not fit the schema: {e}"))?;
        rs.id = format!("{}/{}/{}/{}", p.era, p.region, p.wealth, p.settlement);
        rs.label = label;
        rs.era = p.era.clone();
        rs.region = p.region.clone();
        rs.wealth = p.wealth.clone();
        rs.settlement = p.settlement.clone();
        rs.year = p.year;
        rs.technology = p.technology;
        for r in rs.rooms.values_mut() {
            r.furniture.retain(|f| civic::exists(&f.item, p.technology));
        }
        trades::settle(&mut rs);
        // substitutions (a region's church is a temple or a mosque)
        let sub = rs.substitute.clone();
        let swap = |b: &str| -> String { sub.get(b).cloned().unwrap_or_else(|| b.to_string()) };
        for mix in rs.housing.values_mut() {
            let old = std::mem::take(mix);
            for (k, w) in old {
                *mix.entry(swap(&k)).or_insert(0.0) += w;
            }
        }
        for c in rs.civic.iter_mut() {
            c.building = swap(&c.building);
        }
        for l in rs.landmarks.iter_mut() {
            l.building = swap(&l.building);
        }
        // the same building can now be listed twice; keep the first
        let mut seen = std::collections::HashSet::new();
        rs.civic.retain(|c| seen.insert(c.building.clone()));
        let mut seen = std::collections::HashSet::new();
        rs.landmarks.retain(|c| seen.insert(c.building.clone()));
        // drop anything that names a building the catalogue lacks
        let known: std::collections::HashSet<String> = rs.buildings.keys().cloned().collect();
        for mix in rs.housing.values_mut() {
            mix.retain(|k, w| known.contains(k) && *w > 0.0);
        }
        rs.civic.retain(|c| known.contains(&c.building));
        rs.landmarks.retain(|c| known.contains(&c.building));
        // nor anything nobody can build yet
        rs.civic.retain(|c| epoch::allows(p.technology, &c.building));
        rs.landmarks.retain(|c| epoch::allows(p.technology, &c.building));
        // wealth mix, shifted by how rich the place is
        if let Some(s) = shift {
            for (t, w) in rs.wealth_mix.iter_mut() {
                *w *= s.get(t).and_then(|x| x.as_f64()).unwrap_or(1.0) as f32;
            }
        }
        let total: f32 = rs.wealth_mix.values().sum();
        if total > 0.0 {
            for w in rs.wealth_mix.values_mut() {
                *w /= total;
            }
        }
        // a tier with no housing borrows the nearest tier's
        for (i, t) in TIERS.iter().enumerate() {
            if rs.housing.get(*t).map(|m| m.is_empty()).unwrap_or(true) {
                let near = (1..5).flat_map(|d| [i as i32 - d, i as i32 + d]).filter(|j| (0..5).contains(j)).map(|j| TIERS[j as usize]).find(|n| rs.housing.get(*n).map(|m| !m.is_empty()).unwrap_or(false));
                if let Some(n) = near {
                    let m = rs.housing[n].clone();
                    rs.housing.insert(t.to_string(), m);
                }
            }
        }
        Ok(rs)
    }

    /// Turn a description in words ("a poor riverside fishing village in medieval
    /// Japan") into a profile. Returns the profile and what was recognised.
    pub fn interpret(&self, text: &str) -> (Profile, Value) {
        let t = format!(" {} ", text.to_lowercase().replace([',', '.', ';', '!', '?', '(', ')'], " "));
        let pick = |m: &Map<String, Value>, default: &str| -> (String, Option<String>) {
            let mut best: Option<(usize, String, String)> = None;
            for (k, v) in m {
                let mut words: Vec<String> = v["keywords"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                words.push(k.replace('_', " "));
                for w in words {
                    if t.contains(&format!(" {w} ")) || t.contains(&format!(" {w}s ")) {
                        if best.as_ref().map(|b| w.len() > b.0).unwrap_or(true) {
                            best = Some((w.len(), k.clone(), w));
                        }
                    }
                }
            }
            match best {
                Some((_, k, w)) => (k, Some(w)),
                None => (default.to_string(), None),
            }
        };
        let (era, e_w) = pick(&self.eras, "modern");
        let (region, r_w) = pick(&self.regions, "north_america");
        let (wealth, w_w) = pick(&self.wealth, "middle");
        let (settlement, s_w) = pick(&self.settlements, "town");
        let mut over = json!({});
        let mut features = vec![];
        let has = |ws: &[&str]| ws.iter().any(|w| t.contains(&format!(" {w} ")) || t.contains(&format!(" {w}s ")));
        if has(&["river", "riverside", "waterfront", "lake", "lakeside", "harbour", "harbor", "port", "coastal", "seaside", "fishing", "beach", "canal"]) {
            merge(&mut over, &json!({"site": {"water_distance": [10, 200], "water_weight": 1.6}}));
            features.push("near water");
        }
        if has(&["hill", "hilltop", "hillside", "mountain", "mountains", "alpine", "cliff"]) {
            merge(&mut over, &json!({"site": {"high_ground_weight": 1.2, "max_building_slope_deg": 18}}));
            features.push("high ground");
        }
        if has(&["walled", "fortified", "defended", "walls"]) {
            merge(&mut over, &json!({"fortification": {"min_population": 0}}));
            features.push("walled");
        }
        if has(&["grid", "planned", "gridded"]) {
            merge(&mut over, &json!({"roads": {"pattern": "grid"}}));
            features.push("grid plan");
        }
        if has(&["winding", "organic", "twisty", "meandering", "maze"]) {
            merge(&mut over, &json!({"roads": {"pattern": "organic"}}));
            features.push("organic streets");
        }
        if has(&["linear", "strung", "roadside", "one street", "main street"]) {
            merge(&mut over, &json!({"roads": {"pattern": "linear"}}));
            features.push("one main street");
        }
        if has(&["radial", "star", "concentric", "ring"]) {
            merge(&mut over, &json!({"roads": {"pattern": "radial"}}));
            features.push("radial plan");
        }
        if has(&["no cars", "car free", "car-free", "pedestrian"]) {
            merge(&mut over, &json!({"services": {"parking_per_dwelling": 0}}));
            features.push("car-free");
        }
        let tall = [("supertall", vec!["supertall", "supertalls", "megacity", "megacities"]), ("high", vec!["skyscraper", "high rise", "high-rise", "highrise", "metropolis", "towering"]), ("low", vec!["low rise", "low-rise", "lowrise"]), ("none", vec!["no skyscrapers", "no towers", "no high rises"])];
        if let Some((k, _)) = tall.iter().rev().find(|(_, w)| has(w)) {
            merge(&mut over, &skyline::word(k).unwrap_or_default());
            features.push(match *k { "supertall" => "supertall skyline", "high" => "high-rise skyline", "low" => "low skyline", _ => "no towers" });
        }
        let mut pop: Option<u64> = None;
        let words: Vec<&str> = t.split_whitespace().collect();
        for (i, w) in words.iter().enumerate() {
            let clean = w.replace(['_', '\''], "");
            let (num, mult) = if let Some(n) = clean.strip_suffix('k') { (n.to_string(), 1000.0) } else if let Some(n) = clean.strip_suffix('m') { (n.to_string(), 1.0e6) } else { (clean.clone(), 1.0) };
            if let Ok(n) = num.parse::<f64>() {
                let next = words.get(i + 1).copied().unwrap_or("");
                let mult = match next {
                    "thousand" => 1000.0,
                    "million" => 1.0e6,
                    _ => mult,
                };
                let after = if matches!(next, "thousand" | "million") { words.get(i + 2).copied().unwrap_or("") } else { next };
                if mult > 1.0 || ["people", "residents", "inhabitants", "population", "souls", "villagers", "citizens", "persons"].contains(&after) {
                    pop = Some((n * mult) as u64);
                }
            }
        }
        let p = Profile { era, region, wealth, settlement, overrides: over.clone(), ..Default::default() };
        let found = json!({"era": e_w, "region": r_w, "wealth": w_w, "settlement": s_w, "features": features, "population": pop});
        (p, json!({"recognised": found, "population": pop, "overrides": over}))
    }

    /// The menu an agent reads: every knob with its choices.
    pub fn catalogue(&self) -> Value {
        let list = |m: &Map<String, Value>| -> Value {
            Value::Array(m.iter().map(|(k, v)| json!({"id": k, "label": v["label"], "years": v.get("years"), "keywords": v.get("keywords"), "notes": v.get("notes")})).collect())
        };
        let mut buildings: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        if let Some(b) = self.base["buildings"].as_object() {
            for (k, v) in b {
                buildings.entry(v["category"].as_str().unwrap_or("residential").to_string()).or_default().push(json!({"id": k, "label": v["label"], "form": v.get("form"), "plan": v.get("plan")}));
            }
        }
        json!({
            "eras": list(&self.eras),
            "regions": list(&self.regions),
            "wealth": list(&self.wealth),
            "settlements": list(&self.settlements),
            "road_patterns": ["organic", "grid", "radial", "linear", "cul_de_sac", "cluster", "none"],
            "road_alignments": self.base["roads"]["alignments"].as_object().map(|m| m.iter().map(|(k, v)| json!({"id": k, "label": v["label"]})).collect::<Vec<_>>()),
            "buildings_by_category": buildings,
            "rooms": self.base["rooms"].as_object().map(|m| m.keys().cloned().collect::<Vec<_>>()),
            "furniture": self.base["furniture"].as_object().map(|m| m.keys().cloned().collect::<Vec<_>>()),
        })
    }
}

pub fn did_you_mean<'a>(s: &str, opts: impl Iterator<Item = &'a str>) -> String {
    let lev = |a: &str, b: &str| -> usize {
        let b: Vec<char> = b.chars().collect();
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in a.chars().enumerate() {
            let mut cur = vec![i + 1];
            for (j, cb) in b.iter().enumerate() {
                cur.push((prev[j] + (ca != *cb) as usize).min(prev[j + 1] + 1).min(cur[j] + 1));
            }
            prev = cur;
        }
        prev[b.len()]
    };
    opts.map(|o| (lev(s, o), o)).filter(|(d, o)| *d <= 3.max(o.len() / 3)).min_by_key(|(d, _)| *d).map(|(_, o)| format!(" (did you mean '{o}'?)")).unwrap_or_default()
}

/// Profile from tool parameters: `describe` text first, then explicit knobs win.
pub fn profile_from(p: &Value) -> (Profile, Value) {
    let lib = Library::get();
    let (mut prof, mut info) = match p.get("describe").and_then(|d| d.as_str()) {
        Some(d) => lib.interpret(d),
        None => (Profile::default(), json!({})),
    };
    for (k, slot) in [("era", &mut prof.era), ("region", &mut prof.region), ("wealth", &mut prof.wealth), ("settlement", &mut prof.settlement)] {
        if let Some(v) = p.get(k).and_then(|v| v.as_str()) {
            *slot = v.to_string();
        }
    }
    // (a year given as a knob wins over a period the words name: "an industrial city" in 2015 is not one of 1890)
    let named_era = p.get("era").is_some_and(|v| v.is_string()) || !info["recognised"]["era"].is_null() && p.get("year").is_none_or(|v| v.is_null());
    epoch::settle(&mut prof, p, named_era);
    if let Some(o) = p.get("skyline").and_then(|v| v.as_str()).and_then(skyline::word) {
        if prof.overrides.is_null() {
            prof.overrides = json!({});
        }
        merge(&mut prof.overrides, &o);
    }
    if let Some(o) = p.get("rules") {
        if prof.overrides.is_null() {
            prof.overrides = json!({});
        }
        merge(&mut prof.overrides, o);
    }
    info["profile"] = json!({"era": prof.era, "region": prof.region, "wealth": prof.wealth, "settlement": prof.settlement, "year": prof.year, "technology": geom::r2(prof.technology)});
    (prof, info)
}

/// Bumped whenever a settlement plan is stored or removed (vehicle/decks.rs rebuilds the drawn road surfaces).
pub fn plans_generation() -> u64 {
    agent::plans_generation()
}
