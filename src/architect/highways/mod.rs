//! Roads between places: which towns connect, by how many ways and by what kind of road, where each runs over the
//! land, and what stands along it. The kinds, the eras and the regions are data (rules/architect/highways.json).
//!
//! - `graph`: places to links. Traffic between places by a gravity model, loaded onto a proximity graph; what a link
//!   carries decides what it is built as; busy links get other ways (the winding road the highway replaced).
//! - `route`: where a road goes. A least-cost path that weighs length, climb, bends, water and what is in the way,
//!   first coarse over the whole way and then fine along that.
//! - `align`: from a path to a road a car can take at speed. Bends that open and close gradually and are never tighter
//!   than the kind allows, a profile that keeps its grade and its crests, and banking.
//! - `plan`: puts the network together: joins, crossings, interchanges, field-grid roads and lanes.
//! - `dress`: guardrails, posts, signs, poles, walls, trees, by the rules that put them on real roads.
//! - `draw`: the meshes and the terrain edits. `agent`: the tools. `globe`: networks over a whole planet.

pub mod agent;
pub mod align;
pub mod draw;
pub mod dress;
pub mod globe;
pub mod graph;
pub mod pieces;
pub mod plan;
pub mod route;
#[cfg(test)]
mod tests;

use super::geom::Rng;
use super::{merge, Profile};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

const RULES: &str = include_str!("../../../rules/architect/highways.json");

/// One kind of road: its cross-section, what it is designed for and how it takes the land.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Kind {
    pub label: String,
    /// class in the lane network (src/roadnet/class.rs)
    pub net: String,
    /// what gives way to what: a road joins one of its own rank or higher, and crosses the others
    pub rank: i32,
    /// traffic lanes, both ways together; 0 = an unmarked road `width_m` wide
    pub lanes: u32,
    pub lane_m: f32,
    pub shoulder_m: f32,
    pub median_m: f32,
    pub width_m: f32,
    pub speed_kmh: f32,
    pub grade_pct: f32,
    /// tightest bend of a switchback; 0 = the road has none, and no bend tighter than its speed allows
    pub hairpin_m: f32,
    /// no crossings on the level: other roads go over or under, and join by slip roads
    pub separated: bool,
    /// surface by weight
    pub surface: BTreeMap<String, f32>,
    /// surveyed in straight lines
    pub straight: bool,
    /// hills narrower than this are cut through, not followed
    pub smooth_m: f32,
    pub grade_cost: f32,
    pub turn_cost: f32,
    pub wander: f32,
    pub wander_m: f32,
    pub water_cost: f32,
    /// liking for running along a slope instead of up it
    pub contour: f32,
    /// higher than this a fill becomes a bridge
    pub fill_m: f32,
    pub cut_m: f32,
    pub barrier: String,
    pub median_barrier: String,
}

impl Default for Kind {
    fn default() -> Self {
        Kind { label: "Road".into(), net: "main".into(), rank: 2, lanes: 2, lane_m: 3.3, shoulder_m: 0.8, median_m: 0.0, width_m: 0.0, speed_kmh: 60.0, grade_pct: 8.0, hairpin_m: 0.0, separated: false, surface: [("asphalt".to_string(), 1.0)].into(), straight: false, smooth_m: 30.0, grade_cost: 10.0, turn_cost: 6.0, wander: 0.4, wander_m: 500.0, water_cost: 12.0, contour: 0.0, fill_m: 5.0, cut_m: 9.0, barrier: "none".into(), median_barrier: "none".into() }
    }
}

impl Kind {
    pub fn width(&self) -> f32 {
        if self.lanes == 0 { self.width_m.max(1.5) } else { self.lanes as f32 * self.lane_m + 2.0 * self.shoulder_m + self.median_m }
    }
    /// Tightest bend for the design speed: R = V^2 / 127 (e + f), with the banking `align` gives it.
    pub fn min_radius(&self) -> f32 {
        let v = self.speed_kmh.max(8.0);
        (v * v / (127.0 * (0.07 + side_friction(v)))).max(self.width() * 0.9)
    }
    /// Tightest bend anywhere on it.
    pub fn floor_radius(&self) -> f32 {
        if self.hairpin_m > 0.0 { self.hairpin_m } else { self.min_radius() }
    }
    fn pick_surface(&self, rng: &mut Rng) -> String {
        let list: Vec<(String, f32)> = self.surface.iter().map(|(k, w)| (k.clone(), *w)).collect();
        rng.weighted(&list).unwrap_or("asphalt").to_string()
    }
}

/// Side friction drivers use without discomfort at a speed (AASHTO's curve, roughly).
pub fn side_friction(v: f32) -> f32 {
    (0.36 - 0.0031 * v).clamp(0.08, 0.3)
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Era {
    /// [vehicles or carts a day (as a modern road would count them), kind], the busiest first
    pub ladder: Vec<(f32, String)>,
    /// how likely a link gets another way beside it, 0 to 1
    pub alternates: f32,
    pub other_ways: BTreeMap<String, f32>,
    /// the kind of the lanes between farms
    pub web: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Traffic {
    pub per_person: f32,
    pub exponent: f32,
    pub half_km: f32,
    pub min: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Network {
    /// how readily places are linked directly: 2 = hardly more than one way to each, 1 = several, below 1 = dense
    pub beta: f32,
    pub nearest: usize,
    pub max_detour: f32,
    pub interchange_m: f32,
    /// a road that would run this close beside another joins it instead
    pub merge_m: f32,
    pub web_m: f32,
}

impl Default for Network {
    fn default() -> Self {
        Network { beta: 1.0, nearest: 1, max_detour: 1.35, interchange_m: 1800.0, merge_m: 45.0, web_m: 1700.0 }
    }
}

/// The rules of one network, with the era, region and wealth folded in and what the caller asked for on top.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Rules {
    pub kinds: BTreeMap<String, Kind>,
    pub era: Era,
    pub traffic: Traffic,
    pub network: Network,
    /// share of the open land's roads that keep to a survey grid, and its spacing
    pub grid: f32,
    pub grid_m: f32,
    /// how many lanes there are between the farms, 0 to 1.5
    pub web: f32,
    pub hedges: bool,
    /// how worn the surfaces are: 0 = new, 1 = broken up
    pub condition: [f32; 2],
    /// share of the places that should have a barrier that do
    pub barriers: f32,
}

fn data() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| super::parse("highways.json", &super::read_override("highways.json", RULES)))
}

pub fn kind_names() -> Vec<String> {
    data()["kinds"].as_object().map(|m| m.keys().filter(|k| *k != "ramp").cloned().collect()).unwrap_or_default()
}

impl Rules {
    pub fn resolve(p: &Profile, over: &Value) -> Result<Rules, String> {
        let d = data();
        let era = &d["eras"][&p.era];
        if era.is_null() {
            return Err(format!("no highway rules for era '{}'; eras: {}", p.era, d["eras"].as_object().map(|m| m.keys().cloned().collect::<Vec<_>>().join(", ")).unwrap_or_default()));
        }
        let mut v = json!({"kinds": d["kinds"], "era": era, "traffic": d["traffic"], "network": d["network"], "grid": 0.0, "grid_m": 1609.0, "web": 0.6, "condition": [0.15, 0.55], "barriers": 1.0});
        if let Some(r) = d["regions"].get(&p.region) {
            let mut r = r.clone();
            let eras = r.as_object_mut().and_then(|o| o.remove("eras")).unwrap_or(Value::Null);
            merge(&mut v, &r);
            if let Some(e) = eras.get(&p.era) {
                merge(&mut v["era"], e);
            }
        }
        if let Some(w) = d["wealth"].get(&p.wealth) {
            merge(&mut v, w);
        }
        // a survey grid came with the surveyors
        if matches!(p.era.as_str(), "prehistoric" | "ancient" | "medieval" | "early_modern" | "far_future") {
            v["grid"] = json!(0.0);
        }
        if over.is_object() {
            merge(&mut v, over);
        }
        let mut r: Rules = serde_json::from_value(v).map_err(|e| format!("highway rules: {e}"))?;
        for k in r.era.ladder.iter().map(|(_, k)| k).chain(r.era.other_ways.keys()).chain([&r.era.web]) {
            if !r.kinds.contains_key(k) {
                return Err(format!("highway rules name the road kind '{k}', which does not exist{}", super::did_you_mean(k, r.kinds.keys().map(|s| s.as_str()))));
            }
        }
        // before there were motorways, or asphalt, the busiest roads were what came next
        use crate::architect::epoch::has;
        if !has(p.technology, "motorway") && r.era.ladder.iter().any(|(_, k)| !r.kind(k).separated) {
            let keep: Vec<_> = r.era.ladder.iter().filter(|(_, k)| !r.kind(k).separated).cloned().collect();
            r.era.ladder = keep;
        }
        if !has(p.technology, "asphalt") {
            for k in r.kinds.values_mut() {
                if k.surface.remove("asphalt").is_some() && k.surface.is_empty() {
                    k.surface.insert("gravel".into(), 1.0);
                }
            }
        }
        if r.era.ladder.is_empty() {
            return Err("highway rules: the era's ladder is empty".into());
        }
        Ok(r)
    }

    pub fn kind(&self, k: &str) -> Kind {
        self.kinds.get(k).cloned().unwrap_or_default()
    }

    /// What a road with this much traffic is built as.
    pub fn built_as(&self, traffic: f32) -> &str {
        self.era.ladder.iter().find(|(t, _)| traffic >= *t).or(self.era.ladder.last()).map(|(_, k)| k.as_str()).unwrap_or("dirt")
    }
}

/// What words ask for: "a winding old mountain road in bad repair", "gravel", "motorways", "a dense grid".
/// Returns rule overrides and wishes for `plan_highways`.
pub fn interpret(text: &str) -> (Value, Map<String, Value>) {
    let t = format!(" {} ", text.to_lowercase().replace([',', '.', ';', '!', '?', '(', ')', '-'], " "));
    let has = |ws: &[&str]| ws.iter().any(|w| t.contains(&format!(" {w} ")) || t.contains(&format!(" {w}s ")));
    let mut over = json!({});
    let mut wish = Map::new();
    let kinds: [(&[&str], &str); 12] = [
        (&["motorway", "freeway", "interstate", "autobahn", "autostrada"], "motorway"),
        (&["dual carriageway", "expressway", "divided highway"], "expressway"),
        (&["dirt", "mud", "unpaved", "dirt track"], "dirt"),
        (&["gravel"], "gravel"),
        (&["roman", "roman road"], "via"),
        (&["cobbled", "cobblestone", "chaussee"], "chaussee"),
        (&["turnpike", "macadam", "coach road", "toll road"], "turnpike"),
        (&["setts", "setted"], "setts_road"),
        (&["guideway"], "guideway"),
        (&["country lane", "back road", "backroad"], "byroad"),
        (&["two lane", "highway"], "highway"),
        (&["cart track", "cart road"], "cart_road"),
    ];
    if let Some((_, k)) = kinds.iter().find(|(w, _)| has(w)) {
        wish.insert("kind".into(), json!(k));
    }
    if has(&["winding", "windy", "twisty", "scenic", "touge", "mountain pass", "curvy", "twists", "racing", "race", "rally", "serpentine"]) {
        wish.insert("style".into(), json!("winding"));
    } else if has(&["grid", "gridded", "section line", "straight"]) {
        wish.insert("style".into(), json!("grid"));
    }
    if has(&["abandoned", "ruined", "derelict", "post apocalyptic", "crumbling", "broken"]) {
        merge(&mut over, &json!({"condition": [0.82, 1.0], "barriers": 0.6}));
    } else if has(&["old", "aging", "ageing", "decaying", "worn", "potholed", "neglected", "poor", "weathered"]) {
        merge(&mut over, &json!({"condition": [0.55, 0.9]}));
    } else if has(&["new", "pristine", "fresh", "smooth", "perfect"]) {
        merge(&mut over, &json!({"condition": [0.0, 0.08]}));
    }
    if has(&["concrete"]) {
        merge(&mut over, &json!({"surface": "concrete"}));
    }
    if has(&["sparse", "few", "remote", "empty"]) {
        merge(&mut over, &json!({"network": {"beta": 1.7}, "web": 0.15}));
    } else if has(&["dense", "intricate", "many", "maze", "busy"]) {
        merge(&mut over, &json!({"network": {"beta": 0.85, "max_detour": 1.2}, "web": 1.2}));
    }
    if has(&["no guardrail", "without guardrail", "no barrier"]) {
        merge(&mut over, &json!({"barriers": 0.0}));
    }
    (over, wish)
}
