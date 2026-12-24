//! Player reputation and factions.
//!
//! Reputation has two parts:
//! - **Axes**: free-form numbers such as `respect`, `notoriety`, `police` or a district name
//!   (`downtown`). Any action or crime can move any axis; the first change creates it. Every axis is
//!   clamped to the configured range (default -100..100).
//! - **Factions**: gangs, the police, corporations. Each has a name, a map colour, a territory
//!   (circles on the map), relations to the other factions (-100 hated .. 100 sworn allies), and a
//!   standing towards the player that moves with what the player does. Standing falls into named
//!   tiers (default `hostile < -50 <= unfriendly < -10 <= neutral < 10 <= friendly < 50 <= allied`).
//!   Helping or hurting one faction spreads to its allies (who share the feeling) and its enemies
//!   (who feel the opposite): `share = relation / 100 * amount * spread` (spread default 0.5).
//!
//! JSON (the `factions` key of the game definitions). A list or an object keyed by id is a list of
//! factions; an object with a `factions` key also carries the settings:
//!
//! ```json
//! {"tiers": [{"name": "hostile", "min": -100}, {"name": "unfriendly", "min": -50}, {"name": "neutral", "min": -10},
//!            {"name": "friendly", "min": 10}, {"name": "allied", "min": 50}],
//!  "range": [-100, 100], "spread": 0.5, "hostile_on_sight": -50,
//!  "axes": {"respect": 0, "notoriety": 0},
//!  "factions": [
//!   {"id": "triads", "name": "Red Triads", "color": "#c0392b", "standing": -5,
//!    "territory": [{"center": [120, 0, -300], "radius": 150}],
//!    "relations": {"police": -80, "dockers": 40}},
//!   {"id": "police", "name": "City Police", "color": "#2e86de", "standing": 0, "hostile_on_sight": -30},
//!   {"id": "dockers", "name": "Dock Union", "color": "#f1c40f"}
//!  ]}
//! ```
//!
//! Relations are symmetric unless both sides give their own value. `hostile_on_sight` is the
//! standing below which members of a faction attack the player when they see them (`is_hostile`).
//!
//! Events: `reputation_changed` {axis, old, value, amount}, `faction_changed` {faction, old, value,
//! amount, old_tier, tier, via?}, `tier_changed` {faction, old_tier, tier, rising}.

use super::*;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// A named band of standing: the faction is in this tier while its standing is at least `min`
/// (and below the next tier's `min`). The lowest tier also covers everything below its `min`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tier {
    pub name: String,
    pub min: f64,
}

/// A circle on the map (horizontal distance).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub center: [f64; 3],
    pub radius: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

impl Area {
    pub fn contains(&self, p: [f64; 3]) -> bool {
        dist2d(self.center, p) <= self.radius
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FactionDef {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Map / HUD colour, e.g. "#c0392b".
    pub color: String,
    pub territory: Vec<Area>,
    /// How this faction feels about other factions, -100..100 (positive: allies, negative: enemies).
    pub relations: BTreeMap<String, f64>,
    /// Standing towards the player when the game starts.
    #[serde(alias = "base", alias = "base_standing")]
    pub standing: f64,
    /// Members attack the player on sight while standing is below this (default: the global setting).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hostile_on_sight: Option<f64>,
}

/// Reputation settings (`configure`, or keys beside `factions`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RepConfig {
    /// [min, max] every axis and standing is clamped to.
    pub range: [f64; 2],
    /// Tiers from lowest to highest.
    pub tiers: Vec<Tier>,
    /// Share of a standing change passed on to allies (and, reversed, to enemies), 0..1.
    pub spread: f64,
    /// Default `hostile_on_sight` threshold for factions that do not set their own.
    pub hostile_on_sight: f64,
}

impl Default for RepConfig {
    fn default() -> Self {
        let t = |n: &str, m: f64| Tier { name: n.into(), min: m };
        RepConfig {
            range: [-100.0, 100.0],
            tiers: vec![t("hostile", -100.0), t("unfriendly", -50.0), t("neutral", -10.0), t("friendly", 10.0), t("allied", 50.0)],
            spread: 0.5,
            hostile_on_sight: -50.0,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Reputation {
    pub factions: BTreeMap<String, FactionDef>,
    pub axes: BTreeMap<String, f64>,
    /// Current standing of each faction towards the player.
    pub standing: BTreeMap<String, f64>,
    pub config: RepConfig,
}

const CONFIG_KEYS: &[&str] = &["tiers", "range", "spread", "hostile_on_sight", "axes"];

/// Turns a list of objects with an `id` field, or an object keyed by id, into (id, object) pairs
/// (the id is written into each object). Used by the reputation, law and stealth definitions.
pub(crate) fn entries_by_id(v: &Value, what: &str) -> Result<Vec<(String, Value)>, String> {
    let mut out = vec![];
    match v {
        Value::Array(list) => {
            for (i, e) in list.iter().enumerate() {
                let id = e
                    .get("id")
                    .and_then(|x| x.as_str())
                    .ok_or_else(|| format!("{what} #{} needs an \"id\" string field, got {e}", i + 1))?;
                check_id(what, id)?;
                out.push((id.to_string(), e.clone()));
            }
        }
        Value::Object(m) => {
            for (id, e) in m {
                check_id(what, id)?;
                let mut e = e.clone();
                match e.as_object_mut() {
                    Some(o) => {
                        if let Some(inner) = o.get("id").and_then(|x| x.as_str()) {
                            if inner != id {
                                return Err(format!("{what} '{id}': its \"id\" field says '{inner}'"));
                            }
                        }
                        o.insert("id".into(), json!(id));
                    }
                    None => return Err(format!("{what} '{id}' must be an object, got {e}")),
                }
                out.push((id.clone(), e));
            }
        }
        _ => return Err(format!("{what}s must be a list of objects with an id, or an object keyed by id")),
    }
    Ok(out)
}

/// Overlays the keys of `v` on the current settings and parses the result, so a partial
/// `configure` keeps everything it does not mention.
pub(crate) fn merge_config<T: Serialize + DeserializeOwned>(cur: &T, v: &Value, what: &str) -> Result<T, String> {
    let patch = v.as_object().ok_or_else(|| format!("{what} settings must be a JSON object, got {v}"))?;
    let mut base = serde_json::to_value(cur).map_err(|e| e.to_string())?;
    if let Some(o) = base.as_object_mut() {
        for (k, x) in patch {
            o.insert(k.clone(), x.clone());
        }
    }
    serde_json::from_value(base).map_err(|e| format!("{what} settings: {e}"))
}

/// Reads a `[x, y, z]` parameter (also accepts `[x, z]` on the ground).
pub(crate) fn vec3_param(params: &Value, name: &str) -> Result<Option<[f64; 3]>, String> {
    let Some(v) = params.get(name) else { return Ok(None) };
    if v.is_null() {
        return Ok(None);
    }
    let a = v.as_array().ok_or_else(|| format!("'{name}' must be [x, y, z], got {v}"))?;
    let n: Vec<f64> = a.iter().filter_map(|x| x.as_f64()).collect();
    match (a.len(), n.len()) {
        (3, 3) => Ok(Some([n[0], n[1], n[2]])),
        (2, 2) => Ok(Some([n[0], 0.0, n[1]])),
        _ => Err(format!("'{name}' must be [x, y, z] numbers, got {v}")),
    }
}

pub(crate) fn str_param<'a>(params: &'a Value, name: &str) -> Result<&'a str, String> {
    params.get(name).and_then(|x| x.as_str()).ok_or_else(|| format!("missing string parameter '{name}'"))
}

pub(crate) fn num_param(params: &Value, name: &str) -> Result<f64, String> {
    let x = params.get(name).and_then(|x| x.as_f64()).ok_or_else(|| format!("missing number parameter '{name}'"))?;
    if x.is_finite() { Ok(x) } else { Err(format!("'{name}' must be a finite number")) }
}

impl Reputation {
    /// Load factions (and optionally settings). Factions with the same id replace the old
    /// definitions; the player's current standing with them is kept.
    pub fn define(&mut self, v: &Value) -> Result<(), String> {
        let config_form = v.as_object().is_some_and(|o| o.contains_key("factions") || (!o.is_empty() && o.keys().all(|k| CONFIG_KEYS.contains(&k.as_str()))));
        let list = if config_form {
            let o = v.as_object().ok_or("factions must be an object")?;
            let mut settings = serde_json::Map::new();
            for (k, x) in o {
                if k == "factions" {
                    continue;
                }
                if !CONFIG_KEYS.contains(&k.as_str()) {
                    return Err(format!("faction settings: unknown key '{k}' (known: factions, {})", CONFIG_KEYS.join(", ")));
                }
                settings.insert(k.clone(), x.clone());
            }
            self.configure(&Value::Object(settings))?;
            match o.get("factions") {
                Some(f) => entries_by_id(f, "faction")?,
                None => vec![],
            }
        } else {
            entries_by_id(v, "faction")?
        };
        let mut new = BTreeMap::new();
        for (id, raw) in list {
            let def: FactionDef = serde_json::from_value(raw).map_err(|e| format!("faction '{id}': {e}"))?;
            for a in &def.territory {
                if !(a.radius > 0.0) {
                    return Err(format!("faction '{id}': territory radius must be above 0, got {}", a.radius));
                }
            }
            if !def.standing.is_finite() {
                return Err(format!("faction '{id}': standing must be a number"));
            }
            new.insert(id, def);
        }
        // relations must name known factions (old or new) and stay in -100..100
        let known: Vec<String> = self.factions.keys().chain(new.keys()).cloned().collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        for (id, def) in &new {
            for (other, rel) in &def.relations {
                if !known.contains(other) {
                    return Err(format!("faction '{id}' relation '{other}': no such faction (factions: {})", known.join(", ")));
                }
                if other == id {
                    return Err(format!("faction '{id}': a faction cannot have a relation to itself"));
                }
                if !(-100.0..=100.0).contains(rel) {
                    return Err(format!("faction '{id}' relation '{other}': {rel} is outside -100..100"));
                }
            }
        }
        for (id, def) in new {
            let s = self.clamp(def.standing);
            self.standing.entry(id.clone()).or_insert(s);
            self.factions.insert(id, def);
        }
        Ok(())
    }

    /// Change settings: `tiers`, `range`, `spread`, `hostile_on_sight`, and `axes` (starting
    /// values for axes the player does not have yet).
    pub fn configure(&mut self, v: &Value) -> Result<(), String> {
        let mut patch = v.as_object().ok_or("reputation settings must be a JSON object")?.clone();
        let axes = patch.remove("axes");
        let mut cfg: RepConfig = merge_config(&self.config, &Value::Object(patch), "reputation")?;
        if !(cfg.range[0] < cfg.range[1]) {
            return Err(format!("reputation range must be [min, max] with min < max, got {:?}", cfg.range));
        }
        if !(0.0..=1.0).contains(&cfg.spread) {
            return Err(format!("reputation spread must be 0..1, got {}", cfg.spread));
        }
        if cfg.tiers.is_empty() {
            return Err("reputation tiers: give at least one tier like {\"name\": \"neutral\", \"min\": -10}".into());
        }
        cfg.tiers.sort_by(|a, b| a.min.total_cmp(&b.min));
        for (i, t) in cfg.tiers.iter().enumerate() {
            check_id("tier", &t.name)?;
            if cfg.tiers[..i].iter().any(|o| o.name == t.name) {
                return Err(format!("reputation tiers: '{}' is listed twice", t.name));
            }
        }
        self.config = cfg;
        if let Some(a) = axes {
            let m = a.as_object().ok_or("reputation axes must be an object like {\"respect\": 0}")?;
            for (k, x) in m {
                let n = x.as_f64().ok_or_else(|| format!("reputation axis '{k}' needs a number, got {x}"))?;
                let n = self.clamp(n);
                self.axes.entry(k.clone()).or_insert(n);
            }
        }
        Ok(())
    }

    fn clamp(&self, x: f64) -> f64 {
        if x.is_nan() { 0.0f64.clamp(self.config.range[0], self.config.range[1]) } else { x.clamp(self.config.range[0], self.config.range[1]) }
    }

    /// Move an axis (created at 0 on first use) and report `reputation_changed`.
    pub fn change(&mut self, a: &str, d: f64, o: &mut Out) {
        if a.is_empty() || !d.is_finite() {
            return;
        }
        let old = self.get(a);
        let new = self.clamp(old + d);
        self.axes.insert(a.to_string(), new);
        if (new - old).abs() > 1e-9 {
            o.event("reputation_changed", json!({"axis": a, "old": old, "value": new, "amount": new - old}));
        }
    }

    /// Change how a faction feels about the player; allies get a share, enemies the opposite.
    pub fn change_faction(&mut self, f: &str, d: f64, o: &mut Out) -> Result<(), String> {
        if !self.factions.contains_key(f) {
            return Err(self.no_faction(f));
        }
        if !d.is_finite() {
            return Err(format!("faction '{f}': amount must be a number"));
        }
        self.apply_faction(f, d, None, o);
        let spread = self.config.spread;
        let others: Vec<(String, f64)> = self.factions.keys().filter(|k| k.as_str() != f).map(|k| (k.clone(), self.relation(f, k))).collect();
        for (other, rel) in others {
            let share = rel / 100.0 * d * spread;
            if share.abs() > 1e-9 {
                self.apply_faction(&other, share, Some(f), o);
            }
        }
        Ok(())
    }

    fn apply_faction(&mut self, f: &str, d: f64, via: Option<&str>, o: &mut Out) {
        let old = self.faction_standing(f);
        let new = self.clamp(old + d);
        self.standing.insert(f.to_string(), new);
        if (new - old).abs() <= 1e-9 {
            return;
        }
        let old_tier = self.tier_of(old).to_string();
        let tier = self.tier_of(new).to_string();
        let mut data = json!({"faction": f, "old": old, "value": new, "amount": new - old, "old_tier": old_tier, "tier": tier});
        if let Some(v) = via {
            data["via"] = json!(v);
        }
        o.event("faction_changed", data);
        if old_tier != tier {
            o.event("tier_changed", json!({"faction": f, "old_tier": old_tier, "tier": tier, "rising": new > old}));
        }
    }

    fn no_faction(&self, f: &str) -> String {
        let names: Vec<&str> = self.factions.keys().map(|s| s.as_str()).collect();
        format!("no such faction '{f}' (factions: {})", if names.is_empty() { "none defined".to_string() } else { names.join(", ") })
    }

    /// An axis value (0 if never changed).
    pub fn get(&self, a: &str) -> f64 {
        self.axes.get(a).copied().unwrap_or(0.0)
    }

    /// The faction's standing towards the player (its starting standing, or 0 if unknown).
    pub fn faction_standing(&self, f: &str) -> f64 {
        self.standing.get(f).copied().or_else(|| self.factions.get(f).map(|d| d.standing)).unwrap_or(0.0)
    }

    /// The name of the tier a standing value falls in.
    pub fn tier_of(&self, value: f64) -> &str {
        let mut name = self.config.tiers.first().map(|t| t.name.as_str()).unwrap_or("neutral");
        for t in &self.config.tiers {
            if value >= t.min {
                name = &t.name;
            }
        }
        name
    }

    /// The faction's current tier name.
    pub fn faction_tier(&self, f: &str) -> &str {
        self.tier_of(self.faction_standing(f))
    }

    fn tier_index(&self, name: &str) -> Option<usize> {
        self.config.tiers.iter().position(|t| t.name == name)
    }

    /// True when the faction's tier is `t` or a higher one (false for an unknown tier).
    pub fn at_least(&self, f: &str, t: &str) -> bool {
        match (self.tier_index(t), self.tier_index(self.faction_tier(f))) {
            (Some(want), Some(have)) => have >= want,
            _ => false,
        }
    }

    /// How faction `a` feels about faction `b` (-100..100); symmetric unless both sides set it.
    pub fn relation(&self, a: &str, b: &str) -> f64 {
        self.factions
            .get(a)
            .and_then(|d| d.relations.get(b))
            .or_else(|| self.factions.get(b).and_then(|d| d.relations.get(a)))
            .copied()
            .unwrap_or(0.0)
    }

    /// Set the relation between two factions (both directions).
    pub fn set_relation(&mut self, a: &str, b: &str, value: f64) -> Result<(), String> {
        if a == b {
            return Err("a faction cannot have a relation to itself".into());
        }
        for f in [a, b] {
            if !self.factions.contains_key(f) {
                return Err(self.no_faction(f));
            }
        }
        let v = if value.is_finite() { value.clamp(-100.0, 100.0) } else { 0.0 };
        if let Some(d) = self.factions.get_mut(a) {
            d.relations.insert(b.to_string(), v);
        }
        if let Some(d) = self.factions.get_mut(b) {
            d.relations.insert(a.to_string(), v);
        }
        Ok(())
    }

    /// Factions this one likes (relation above 0).
    pub fn allies(&self, f: &str) -> Vec<String> {
        self.factions.keys().filter(|k| k.as_str() != f && self.relation(f, k) > 0.0).cloned().collect()
    }

    /// Factions this one dislikes (relation below 0).
    pub fn enemies(&self, f: &str) -> Vec<String> {
        self.factions.keys().filter(|k| k.as_str() != f && self.relation(f, k) < 0.0).cloned().collect()
    }

    /// Do members of this faction attack the player on sight?
    pub fn is_hostile(&self, f: &str) -> bool {
        match self.factions.get(f) {
            Some(d) => self.faction_standing(f) < d.hostile_on_sight.unwrap_or(self.config.hostile_on_sight),
            None => false,
        }
    }

    /// The faction whose territory contains this point (the smallest area wins where they overlap).
    pub fn territory_at(&self, pos: [f64; 3]) -> Option<&str> {
        let mut best: Option<(&str, f64)> = None;
        for (id, d) in &self.factions {
            for a in &d.territory {
                if a.contains(pos) && best.is_none_or(|(_, r)| a.radius < r) {
                    best = Some((id, a.radius));
                }
            }
        }
        best.map(|(id, _)| id)
    }

    fn faction_json(&self, id: &str) -> Value {
        let d = self.factions.get(id).cloned().unwrap_or_default();
        json!({
            "name": if d.name.is_empty() { id.to_string() } else { d.name.clone() },
            "color": d.color,
            "standing": self.faction_standing(id),
            "tier": self.faction_tier(id),
            "hostile": self.is_hostile(id),
        })
    }

    pub fn summary(&self) -> Value {
        let factions: serde_json::Map<String, Value> = self.factions.keys().map(|k| (k.clone(), self.faction_json(k))).collect();
        json!({"axes": self.axes, "standing": self.standing, "factions": factions})
    }
}

/// `const` parameter lists for op specs (`p` is a const fn, so this keeps them `'static`).
macro_rules! params {
    ($($e:expr),* $(,)?) => {{
        const P: &[OpParam] = &[$($e),*];
        P
    }};
}

pub fn ops() -> Vec<OpSpec> {
    vec![
        OpSpec { name: "reputation_state", doc: "The player's reputation axes and every faction's standing, tier and hostility.", params: &[], returns: "{axes: {axis: value}, standing: {faction: value}, factions: {id: {name, color, standing, tier, hostile}}}" },
        OpSpec {
            name: "reputation_change",
            doc: "Move a reputation axis such as respect, notoriety or a district name by an amount (clamped to the range).",
            params: params![p("axis", "str", true, "Axis name, e.g. respect"), p("amount", "num", true, "Change, positive or negative")],
            returns: "{axis, value}",
        },
        OpSpec {
            name: "reputation_faction_change",
            doc: "Change how a faction feels about the player. Allies of the faction get a share of the change and enemies the opposite.",
            params: params![p("faction", "str", true, "Faction id"), p("amount", "num", true, "Change, positive or negative")],
            returns: "{faction, standing, tier, hostile}",
        },
        OpSpec { name: "reputation_faction", doc: "Everything about one faction: definition, standing, tier, hostility, allies and enemies.", params: params![p("faction", "str", true, "Faction id")], returns: "{faction: FactionDef, standing, tier, hostile, allies: [id], enemies: [id]}" },
        OpSpec {
            name: "reputation_set_relation",
            doc: "Set how two factions feel about each other (-100 enemies .. 100 allies), in both directions.",
            params: params![p("a", "str", true, "Faction id"), p("b", "str", true, "Other faction id"), p("value", "num", true, "-100..100")],
            returns: "{a, b, value}",
        },
        OpSpec { name: "reputation_territory", doc: "Which faction's territory a point is in (the player's position if none is given).", params: params![p("position", "vec3", false, "Point in the site frame")], returns: "{faction: id|null, hostile: bool}" },
        OpSpec { name: "reputation_define", doc: "Add or replace factions (list or object keyed by id), optionally with settings (tiers, range, spread, hostile_on_sight, axes).", params: params![p("factions", "any", true, "Faction definitions as in the game's factions key")], returns: "{factions: [id]}" },
    ]
}

pub fn call(g: &mut Gameplay, op: &str, params: &Value, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    let r = &mut g.reputation;
    match op {
        "reputation_state" => Ok(r.summary()),
        "reputation_change" => {
            let axis = str_param(params, "axis")?;
            if axis.is_empty() {
                return Err("axis must not be empty".into());
            }
            r.change(axis, num_param(params, "amount")?, out);
            Ok(json!({"axis": axis, "value": r.get(axis)}))
        }
        "reputation_faction_change" => {
            let f = str_param(params, "faction")?;
            r.change_faction(f, num_param(params, "amount")?, out)?;
            Ok(json!({"faction": f, "standing": r.faction_standing(f), "tier": r.faction_tier(f), "hostile": r.is_hostile(f)}))
        }
        "reputation_faction" => {
            let f = str_param(params, "faction")?;
            let d = r.factions.get(f).ok_or_else(|| r.no_faction(f))?;
            Ok(json!({"faction": d, "standing": r.faction_standing(f), "tier": r.faction_tier(f), "hostile": r.is_hostile(f), "allies": r.allies(f), "enemies": r.enemies(f)}))
        }
        "reputation_set_relation" => {
            let (a, b) = (str_param(params, "a")?, str_param(params, "b")?);
            let v = num_param(params, "value")?;
            if !(-100.0..=100.0).contains(&v) {
                return Err(format!("value {v} is outside -100..100"));
            }
            r.set_relation(a, b, v)?;
            Ok(json!({"a": a, "b": b, "value": v}))
        }
        "reputation_territory" => {
            let pos = vec3_param(params, "position")?.unwrap_or(view.player_pos);
            let f = r.territory_at(pos).map(String::from);
            let hostile = f.as_deref().is_some_and(|f| r.is_hostile(f));
            Ok(json!({"faction": f, "hostile": hostile}))
        }
        "reputation_define" => {
            let v = params.get("factions").ok_or("missing parameter 'factions'")?;
            r.define(v)?;
            Ok(json!({"factions": r.factions.keys().collect::<Vec<_>>()}))
        }
        _ => Err(format!("no reputation operation '{op}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Reputation {
        let mut r = Reputation::default();
        r.define(&json!({
            "spread": 0.5,
            "factions": [
                {"id": "triads", "name": "Red Triads", "color": "#c00", "standing": -5,
                 "territory": [{"center": [0, 0, 0], "radius": 100}], "relations": {"police": -80, "dockers": 40}},
                {"id": "police", "name": "City Police", "hostile_on_sight": -30},
                {"id": "dockers", "territory": [{"center": [20, 0, 0], "radius": 10}]}
            ]
        }))
        .unwrap();
        r
    }

    #[test]
    fn defines_list_and_keyed_object() {
        let r = sample();
        assert_eq!(r.factions.len(), 3);
        assert_eq!(r.faction_standing("triads"), -5.0);
        let mut k = Reputation::default();
        k.define(&json!({"gang": {"name": "Gang", "base": 20}})).unwrap();
        assert_eq!(k.faction_standing("gang"), 20.0);
        assert_eq!(k.faction_tier("gang"), "friendly");
    }

    #[test]
    fn bad_input_errors() {
        let mut r = Reputation::default();
        let e = r.define(&json!([{"id": "a", "relations": {"polise": 10}}])).unwrap_err();
        assert!(e.contains("relation 'polise': no such faction") && e.contains("factions: a"), "{e}");
        let e = r.define(&json!([{"id": "a", "colour": "red"}])).unwrap_err();
        assert!(e.contains("faction 'a'") && e.contains("colour"), "{e}");
        let e = r.define(&json!([{"name": "x"}])).unwrap_err();
        assert!(e.contains("id"), "{e}");
        let e = r.define(&json!({"bad id!": {}})).unwrap_err();
        assert!(e.contains("bad id!"), "{e}");
        assert!(r.configure(&json!({"spread": 2})).is_err());
        let mut out = Out::default();
        assert!(r.change_faction("nobody", 5.0, &mut out).unwrap_err().contains("no such faction"));
    }

    #[test]
    fn axes_clamp_and_events() {
        let mut r = Reputation::default();
        let mut out = Out::default();
        r.change("respect", 70.0, &mut out);
        r.change("respect", 70.0, &mut out);
        assert_eq!(r.get("respect"), 100.0);
        r.change("respect", 5.0, &mut out); // already at max: no event
        assert_eq!(out.events.iter().filter(|e| e.kind == "reputation_changed").count(), 2);
        r.configure(&json!({"range": [0, 10]})).unwrap();
        r.change("respect", -50.0, &mut out);
        assert_eq!(r.get("respect"), 10.0);
        r.change("respect", -50.0, &mut out);
        assert_eq!(r.get("respect"), 0.0);
    }

    #[test]
    fn faction_change_propagates_to_allies_and_enemies() {
        let mut r = sample();
        let mut out = Out::default();
        r.change_faction("triads", 20.0, &mut out).unwrap();
        assert_eq!(r.faction_standing("triads"), 15.0);
        // police relation -80 -> -0.8 * 20 * 0.5 = -8; dockers 40 -> +4
        assert!((r.faction_standing("police") + 8.0).abs() < 1e-9);
        assert!((r.faction_standing("dockers") - 4.0).abs() < 1e-9);
        let tiers: Vec<_> = out.events.iter().filter(|e| e.kind == "tier_changed").collect();
        assert_eq!(tiers.len(), 1);
        assert_eq!(tiers[0].data["faction"], "triads");
        assert_eq!(tiers[0].data["tier"], "friendly");
        let fc = out.events.iter().find(|e| e.kind == "faction_changed" && e.data["faction"] == "police").unwrap();
        assert_eq!(fc.data["via"], "triads");
    }

    #[test]
    fn tiers_hostility_and_territory() {
        let mut r = sample();
        let mut out = Out::default();
        assert!(r.at_least("triads", "unfriendly"));
        assert!(!r.at_least("triads", "friendly"));
        assert!(!r.at_least("triads", "nonsense"));
        assert!(!r.is_hostile("police"));
        r.change_faction("police", -35.0, &mut out).unwrap();
        assert!(r.is_hostile("police")); // own threshold -30
        assert!(!r.is_hostile("triads"));
        assert_eq!(r.territory_at([22.0, 0.0, 0.0]), Some("dockers"));
        assert_eq!(r.territory_at([-50.0, 0.0, 0.0]), Some("triads"));
        assert_eq!(r.territory_at([500.0, 0.0, 0.0]), None);
        r.configure(&json!({"tiers": [{"name": "low", "min": 0}, {"name": "high", "min": 0.5}]})).unwrap();
        assert_eq!(r.tier_of(-99.0), "low");
    }

    #[test]
    fn save_round_trip() {
        let mut r = sample();
        let mut out = Out::default();
        r.change("respect", 12.0, &mut out);
        r.change_faction("dockers", 30.0, &mut out).unwrap();
        let v = serde_json::to_value(&r).unwrap();
        let back: Reputation = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), v);
        assert_eq!(back.faction_standing("dockers"), r.faction_standing("dockers"));
        let old: Reputation = serde_json::from_value(json!({"axes": {"respect": 3}})).unwrap();
        assert_eq!(old.get("respect"), 3.0);
        assert_eq!(old.config.tiers.len(), 5);
    }

    #[test]
    fn ops_dispatch() {
        let mut g = Gameplay::default();
        g.reputation = sample();
        let v = WorldView::empty();
        let mut out = Out::default();
        let r = call(&mut g, "reputation_faction_change", &json!({"faction": "triads", "amount": 60}), &v, &mut out).unwrap();
        assert_eq!(r["tier"], "allied");
        let r = call(&mut g, "reputation_territory", &json!({"position": [21, 0, 1]}), &v, &mut out).unwrap();
        assert_eq!(r["faction"], "dockers");
        let r = call(&mut g, "reputation_faction", &json!({"faction": "triads"}), &v, &mut out).unwrap();
        assert_eq!(r["enemies"], json!(["police"]));
        assert!(call(&mut g, "reputation_set_relation", &json!({"a": "triads", "b": "police", "value": 300}), &v, &mut out).is_err());
        call(&mut g, "reputation_change", &json!({"axis": "notoriety", "amount": 5}), &v, &mut out).unwrap();
        assert_eq!(call(&mut g, "reputation_state", &json!({}), &v, &mut out).unwrap()["axes"]["notoriety"], 5.0);
        for o in ops() {
            assert!(o.name.starts_with("reputation_"));
        }
    }
}
