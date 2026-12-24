//! Conditions on the game state, written in JSON. Missions branch on them, dialogue choices and
//! shop items are gated by them, interactions and phone messages wait for them.
//!
//! ```json
//! {"all": [{"flag": "met_ruth"}, {"money": 500}, {"not": {"wanted": 0, "op": ">"}}]}
//! ```
//!
//! Forms (numbers compare with `op`, one of `== != < <= > >=`; the default is `>=` except where noted):
//! - `true` / `false`
//! - `{"all": [..]}`, `{"any": [..]}`, `{"not": cond}`
//! - `{"flag": "var"}`: the variable is set (not false, 0, "" or missing)
//! - `{"var": "name", "op": "==", "value": 3}`: compare a variable (default op `==`, default value `true`)
//! - `{"item": "keycard", "count": 1}`: carrying at least `count` (or compare with `op`)
//! - `{"money": 500}`
//! - `{"rep": "respect", "value": 20}`, `{"faction": "triads", "value": 10}` or `{"faction": "triads", "standing": "friendly"}`
//! - `{"wanted": 0}` (default op `==`)
//! - `{"level": 3}`, `{"skill": "driving", "value": 2}`, `{"health": 50}`
//! - `{"mission": "intro", "state": "done"}` (done, active, failed, available, locked), optionally `"outcome": "helped"`
//! - `{"owns": "garage"}`, `{"weapon": "pistol"}`, `{"contact": "ruth"}`
//! - `{"activity": "street_race", "state": "done"}` (done or active)
//! - `{"time_between": [20, 6]}`: solar hours, wrapping past midnight
//! - `{"near": [x, y, z], "radius": 10}`: the player is within `radius` metres (horizontal)
//! - `{"near_actor": "tag", "radius": 10}`: the player is near an actor with that tag
//! - `{"dead": "marco"}`: an actor with that tag was killed (for "keep him alive" missions)
//! - `{"in_vehicle": true}`, `{"detected": true}` (a guard or witness has spotted the player)
//! - `{"script": "rhai expression"}`: evaluated by the engine's scripting

use super::{dist2d, Gameplay, KnownIds, WorldView};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Const(bool),
    All(Vec<Cond>),
    Any(Vec<Cond>),
    Not(Box<Cond>),
    Flag(String),
    Var { var: String, op: Op, value: Value },
    Item { item: String, op: Op, count: f64 },
    Money { op: Op, value: f64 },
    Rep { axis: String, op: Op, value: f64 },
    Faction { faction: String, op: Op, value: f64 },
    Standing { faction: String, tier: String },
    Wanted { op: Op, value: f64 },
    Level { op: Op, value: f64 },
    Skill { skill: String, op: Op, value: f64 },
    Health { op: Op, value: f64 },
    Mission { mission: String, state: String, outcome: Option<String> },
    Owns(String),
    Weapon(String),
    Contact(String),
    Activity { activity: String, state: String },
    TimeBetween(f64, f64),
    Near { pos: [f64; 3], radius: f64 },
    NearActor { tag: String, radius: f64 },
    /// An actor with this tag was killed (and its body is still around).
    Dead(String),
    InVehicle(bool),
    Detected(bool),
    Script(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Op {
    fn parse(s: &str) -> Result<Op, String> {
        Ok(match s {
            "==" | "=" | "eq" => Op::Eq,
            "!=" | "ne" => Op::Ne,
            "<" | "lt" => Op::Lt,
            "<=" | "le" => Op::Le,
            ">" | "gt" => Op::Gt,
            ">=" | "ge" => Op::Ge,
            _ => return Err(format!("unknown op '{s}' (use ==, !=, <, <=, >, >=)")),
        })
    }
    pub fn test(self, a: f64, b: f64) -> bool {
        match self {
            Op::Eq => (a - b).abs() < 1e-9,
            Op::Ne => (a - b).abs() >= 1e-9,
            Op::Lt => a < b,
            Op::Le => a <= b,
            Op::Gt => a > b,
            Op::Ge => a >= b,
        }
    }
}

/// A parsed condition that remembers the JSON it came from (so it saves exactly as written).
#[derive(Clone, Debug)]
pub struct Cond {
    pub node: Node,
    raw: Value,
}

impl PartialEq for Cond {
    fn eq(&self, o: &Self) -> bool {
        self.node == o.node
    }
}

impl Default for Cond {
    fn default() -> Self {
        Cond { node: Node::Const(true), raw: Value::Bool(true) }
    }
}

impl Serialize for Cond {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.raw.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Cond {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        Cond::parse(&v).map_err(serde::de::Error::custom)
    }
}

const FORMS: &str = "all, any, not, flag, var, item, money, rep, faction, wanted, level, skill, health, mission, owns, weapon, contact, activity, time_between, near, near_actor, dead, in_vehicle, detected, script";

fn num(v: &Value, what: &str) -> Result<f64, String> {
    v.as_f64().ok_or_else(|| format!("condition '{what}' needs a number, got {v}"))
}

fn s(v: &Value, what: &str) -> Result<String, String> {
    v.as_str().map(String::from).ok_or_else(|| format!("condition '{what}' needs a string, got {v}"))
}

impl Cond {
    pub fn always() -> Cond {
        Cond::default()
    }

    /// `{"item": item}`: the player carries at least one.
    pub fn carrying(item: &str) -> Cond {
        Cond { node: Node::Item { item: item.into(), op: Op::Ge, count: 1.0 }, raw: serde_json::json!({"item": item}) }
    }

    pub fn parse(v: &Value) -> Result<Cond, String> {
        Ok(Cond { node: Self::parse_node(v)?, raw: v.clone() })
    }

    fn parse_node(v: &Value) -> Result<Node, String> {
        if let Some(b) = v.as_bool() {
            return Ok(Node::Const(b));
        }
        if let Some(a) = v.as_array() {
            // a bare list means "all of these"
            return Ok(Node::All(a.iter().map(Cond::parse).collect::<Result<_, _>>()?));
        }
        let o = v.as_object().ok_or_else(|| format!("a condition is true, false, a list or an object, not {v}"))?;
        let op = |default: Op| -> Result<Op, String> {
            match o.get("op") {
                Some(x) => Op::parse(x.as_str().ok_or("op must be a string")?),
                None => Ok(default),
            }
        };
        let val = |key: &str| -> Result<f64, String> { num(o.get("value").ok_or_else(|| format!("condition '{key}' needs a value"))?, key) };
        let known = |keys: &[&str]| -> Result<(), String> {
            for k in o.keys() {
                if !keys.contains(&k.as_str()) {
                    return Err(format!("condition {v}: unexpected key '{k}'"));
                }
            }
            Ok(())
        };
        let lists = |x: &Value, k: &str| -> Result<Vec<Cond>, String> {
            x.as_array().ok_or_else(|| format!("'{k}' needs a list of conditions"))?.iter().map(Cond::parse).collect()
        };
        if let Some(x) = o.get("all") {
            known(&["all"])?;
            return Ok(Node::All(lists(x, "all")?));
        }
        if let Some(x) = o.get("any") {
            known(&["any"])?;
            return Ok(Node::Any(lists(x, "any")?));
        }
        if let Some(x) = o.get("not") {
            known(&["not"])?;
            return Ok(Node::Not(Box::new(Cond::parse(x)?)));
        }
        if let Some(x) = o.get("flag") {
            known(&["flag"])?;
            return Ok(Node::Flag(s(x, "flag")?));
        }
        if let Some(x) = o.get("var") {
            known(&["var", "op", "value"])?;
            return Ok(Node::Var { var: s(x, "var")?, op: op(Op::Eq)?, value: o.get("value").cloned().unwrap_or(Value::Bool(true)) });
        }
        if let Some(x) = o.get("item") {
            known(&["item", "count", "op"])?;
            return Ok(Node::Item { item: s(x, "item")?, op: op(Op::Ge)?, count: o.get("count").map(|c| num(c, "count")).transpose()?.unwrap_or(1.0) });
        }
        if let Some(x) = o.get("money") {
            known(&["money", "op"])?;
            return Ok(Node::Money { op: op(Op::Ge)?, value: num(x, "money")? });
        }
        if let Some(x) = o.get("rep") {
            known(&["rep", "op", "value"])?;
            return Ok(Node::Rep { axis: s(x, "rep")?, op: op(Op::Ge)?, value: val("rep")? });
        }
        if let Some(x) = o.get("faction") {
            if let Some(t) = o.get("standing") {
                known(&["faction", "standing"])?;
                return Ok(Node::Standing { faction: s(x, "faction")?, tier: s(t, "standing")? });
            }
            known(&["faction", "op", "value"])?;
            return Ok(Node::Faction { faction: s(x, "faction")?, op: op(Op::Ge)?, value: val("faction")? });
        }
        if let Some(x) = o.get("wanted") {
            known(&["wanted", "op"])?;
            return Ok(Node::Wanted { op: op(Op::Eq)?, value: num(x, "wanted")? });
        }
        if let Some(x) = o.get("level") {
            known(&["level", "op"])?;
            return Ok(Node::Level { op: op(Op::Ge)?, value: num(x, "level")? });
        }
        if let Some(x) = o.get("skill") {
            known(&["skill", "op", "value"])?;
            return Ok(Node::Skill { skill: s(x, "skill")?, op: op(Op::Ge)?, value: val("skill")? });
        }
        if let Some(x) = o.get("health") {
            known(&["health", "op"])?;
            return Ok(Node::Health { op: op(Op::Ge)?, value: num(x, "health")? });
        }
        if let Some(x) = o.get("mission") {
            known(&["mission", "state", "outcome"])?;
            let state = o.get("state").map(|x| s(x, "state")).transpose()?.unwrap_or_else(|| "done".into());
            if !["done", "active", "failed", "available", "locked"].contains(&state.as_str()) {
                return Err(format!("mission state '{state}' (use done, active, failed, available or locked)"));
            }
            return Ok(Node::Mission { mission: s(x, "mission")?, state, outcome: o.get("outcome").map(|x| s(x, "outcome")).transpose()? });
        }
        if let Some(x) = o.get("owns") {
            known(&["owns"])?;
            return Ok(Node::Owns(s(x, "owns")?));
        }
        if let Some(x) = o.get("weapon") {
            known(&["weapon"])?;
            return Ok(Node::Weapon(s(x, "weapon")?));
        }
        if let Some(x) = o.get("contact") {
            known(&["contact"])?;
            return Ok(Node::Contact(s(x, "contact")?));
        }
        if let Some(x) = o.get("activity") {
            known(&["activity", "state"])?;
            let state = o.get("state").map(|x| s(x, "state")).transpose()?.unwrap_or_else(|| "done".into());
            if !["done", "active"].contains(&state.as_str()) {
                return Err(format!("activity state '{state}' (use done or active)"));
            }
            return Ok(Node::Activity { activity: s(x, "activity")?, state });
        }
        if let Some(x) = o.get("time_between") {
            known(&["time_between"])?;
            let a = x.as_array().filter(|a| a.len() == 2).ok_or("time_between needs [from_hour, to_hour]")?;
            return Ok(Node::TimeBetween(num(&a[0], "time_between")?, num(&a[1], "time_between")?));
        }
        if let Some(x) = o.get("near") {
            known(&["near", "radius"])?;
            let a = x.as_array().filter(|a| a.len() == 3).ok_or("near needs [x, y, z]")?;
            let p = [num(&a[0], "near")?, num(&a[1], "near")?, num(&a[2], "near")?];
            return Ok(Node::Near { pos: p, radius: o.get("radius").map(|r| num(r, "radius")).transpose()?.unwrap_or(5.0) });
        }
        if let Some(x) = o.get("near_actor") {
            known(&["near_actor", "radius"])?;
            return Ok(Node::NearActor { tag: s(x, "near_actor")?, radius: o.get("radius").map(|r| num(r, "radius")).transpose()?.unwrap_or(5.0) });
        }
        if let Some(x) = o.get("dead") {
            known(&["dead"])?;
            return Ok(Node::Dead(s(x, "dead")?));
        }
        if let Some(x) = o.get("in_vehicle") {
            known(&["in_vehicle"])?;
            return Ok(Node::InVehicle(x.as_bool().ok_or("in_vehicle needs true or false")?));
        }
        if let Some(x) = o.get("detected") {
            known(&["detected"])?;
            return Ok(Node::Detected(x.as_bool().ok_or("detected needs true or false")?));
        }
        if let Some(x) = o.get("script") {
            known(&["script"])?;
            return Ok(Node::Script(s(x, "script")?));
        }
        Err(format!("unknown condition {v} (forms: {FORMS})"))
    }

    pub fn eval(&self, g: &Gameplay, w: &WorldView) -> bool {
        match &self.node {
            Node::Const(b) => *b,
            Node::All(c) => c.iter().all(|c| c.eval(g, w)),
            Node::Any(c) => c.iter().any(|c| c.eval(g, w)),
            Node::Not(c) => !c.eval(g, w),
            Node::Flag(v) => g.flag(v),
            Node::Var { var, op, value } => {
                let cur = g.vars.get(var);
                match (value.as_f64(), cur.and_then(|c| c.as_f64())) {
                    (Some(b), _) => op.test(g.num(var), b),
                    (None, _) if value.is_boolean() && matches!(op, Op::Eq | Op::Ne) => {
                        let eq = g.flag(var) == value.as_bool().unwrap_or(false);
                        if *op == Op::Eq { eq } else { !eq }
                    }
                    _ => {
                        let eq = cur == Some(value);
                        match op {
                            Op::Ne => !eq,
                            _ => eq,
                        }
                    }
                }
            }
            Node::Item { item, op, count } => op.test(g.inventory.count(item) as f64, *count),
            Node::Money { op, value } => op.test(g.economy.money as f64, *value),
            Node::Rep { axis, op, value } => op.test(g.reputation.get(axis), *value),
            Node::Faction { faction, op, value } => op.test(g.reputation.faction_standing(faction), *value),
            Node::Standing { faction, tier } => g.reputation.at_least(faction, tier),
            Node::Wanted { op, value } => op.test(g.law.wanted_level() as f64, *value),
            Node::Level { op, value } => op.test(g.progression.level as f64, *value),
            Node::Skill { skill, op, value } => op.test(g.progression.skill(skill), *value),
            Node::Health { op, value } => op.test(g.combat.player.health, *value),
            Node::Mission { mission, state, outcome } => {
                // "done" stays true while a repeatable mission is played again (or that try fails):
                // it was done, and what it opened stays open
                let holds = |st: &str, oc: Option<&str>| (st == state.as_str() || state.as_str() == "done" && oc.is_some()) && outcome.as_ref().is_none_or(|o| oc == Some(o.as_str()));
                if g.missions_out {
                    let (st, oc) = g.mission_view.get(mission).cloned().unwrap_or(("locked".into(), None));
                    return holds(&st, oc.as_deref());
                }
                holds(&g.missions.state_of(mission, g, w), g.missions.outcome(mission))
            }
            Node::Owns(p) => g.property.owns(p),
            Node::Weapon(x) => g.combat.has_weapon(x),
            Node::Contact(x) => g.phone.has_contact(x),
            Node::Activity { activity, state } => match state.as_str() {
                "active" => g.activities.is_active(activity),
                _ => g.activities.is_done(activity),
            },
            Node::TimeBetween(a, b) => {
                let t = w.time_of_day.rem_euclid(24.0);
                if a <= b { t >= *a && t < *b } else { t >= *a || t < *b }
            }
            Node::Near { pos, radius } => dist2d(w.player_pos, *pos) <= *radius,
            Node::NearActor { tag, radius } => w.actors.iter().any(|a| a.has_tag(tag) && dist2d(a.pos, w.player_pos) <= *radius),
            Node::Dead(tag) => g.combat.actors.values().any(|f| f.dead && f.tags.iter().any(|t| t == tag)),
            Node::InVehicle(b) => w.player_in_vehicle == *b,
            Node::Detected(b) => g.stealth.detected() == *b,
            Node::Script(src) => match w.eval_script {
                Some(f) => f(src).unwrap_or(false),
                None => false,
            },
        }
    }

    /// True when the condition depends on the world (where the player is, the time, what guards
    /// see, a script) and not only on the game state. The simulator treats those as things a
    /// player can make true.
    pub fn world_dependent(&self) -> bool {
        match &self.node {
            Node::All(c) | Node::Any(c) => c.iter().any(|c| c.world_dependent()),
            Node::Not(c) => c.world_dependent(),
            Node::TimeBetween(..) | Node::Near { .. } | Node::NearActor { .. } | Node::Dead(_) | Node::InVehicle(_) | Node::Detected(_) | Node::Script(_) | Node::Health { .. } | Node::Wanted { .. } => true,
            _ => false,
        }
    }

    /// True when the condition is about a passing moment (where the player is, the hour, a script)
    /// and not about how things stand. A `when` goal on a moment stays met once it held; one on how
    /// things stand (no wanted level, enough money) must still hold when the objective completes.
    pub fn momentary(&self) -> bool {
        match &self.node {
            Node::All(c) | Node::Any(c) => c.iter().any(|c| c.momentary()),
            Node::Not(c) => c.momentary(),
            Node::TimeBetween(..) | Node::Near { .. } | Node::NearActor { .. } | Node::Dead(_) | Node::InVehicle(_) | Node::Script(_) => true,
            _ => false,
        }
    }

    /// The place a condition is about: a point, or the tag of an actor to be near.
    pub fn place(&self) -> Option<(Option<[f64; 3]>, Option<&str>)> {
        match &self.node {
            Node::Near { pos, .. } => Some((Some(*pos), None)),
            Node::NearActor { tag, .. } => Some((None, Some(tag))),
            Node::All(c) | Node::Any(c) => c.iter().find_map(|c| c.place()),
            _ => None,
        }
    }

    /// Something ordinary play can bring about (earning money, buying an item, losing the police), so
    /// the simulator may assume it. A flag or a mission's state needs something in the game to set it.
    pub fn achievable(&self) -> bool {
        match &self.node {
            Node::All(c) => c.iter().all(|c| c.achievable()),
            Node::Any(c) => c.iter().any(|c| c.achievable()),
            Node::Not(c) => c.achievable(),
            Node::Const(_) | Node::Mission { .. } | Node::Flag { .. } | Node::Var { .. } => false,
            _ => true,
        }
    }

    /// Every id the condition refers to, for the validator.
    pub fn refs(&self, out: &mut Vec<(&'static str, String)>) {
        match &self.node {
            Node::All(c) | Node::Any(c) => c.iter().for_each(|c| c.refs(out)),
            Node::Not(c) => c.refs(out),
            Node::Flag(v) | Node::Var { var: v, .. } => out.push(("var", v.clone())),
            Node::Item { item, .. } => out.push(("item", item.clone())),
            Node::Faction { faction, .. } | Node::Standing { faction, .. } => out.push(("faction", faction.clone())),
            Node::Mission { mission, .. } => out.push(("mission", mission.clone())),
            Node::NearActor { tag, .. } | Node::Dead(tag) => out.push(("actor", tag.clone())),
            Node::Owns(p) => out.push(("property", p.clone())),
            Node::Weapon(w) => out.push(("weapon", w.clone())),
            Node::Contact(c) => out.push(("contact", c.clone())),
            Node::Activity { activity, .. } => out.push(("activity", activity.clone())),
            _ => {}
        }
    }

    /// Unknown ids this condition uses, as warnings.
    pub fn check_refs(&self, known: &KnownIds, where_: &str, warnings: &mut Vec<String>) {
        let mut refs = vec![];
        self.refs(&mut refs);
        for (kind, id) in refs {
            let set = match kind {
                "item" => &known.items,
                "faction" => &known.factions,
                "mission" => &known.missions,
                "property" => &known.properties,
                "weapon" => &known.weapons,
                "contact" => &known.contacts,
                "activity" => &known.activities,
                _ => continue,
            };
            if !set.contains(&id) {
                warnings.push(format!("{where_}: condition uses unknown {kind} '{id}'"));
            }
        }
    }

    pub fn raw(&self) -> &Value {
        &self.raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_and_evaluates() {
        let mut g = Gameplay::default();
        let w = WorldView::empty();
        let c = Cond::parse(&json!({"all": [{"flag": "a"}, {"var": "n", "op": ">", "value": 2}]})).unwrap();
        assert!(!c.eval(&g, &w));
        g.vars.insert("a".into(), json!(true));
        g.vars.insert("n".into(), json!(3));
        assert!(c.eval(&g, &w));
        assert!(Cond::parse(&json!({"any": [false, {"not": false}]})).unwrap().eval(&g, &w));
        assert!(Cond::parse(&json!({"var": "name", "value": "ruth"})).is_ok());
        g.vars.insert("name".into(), json!("ruth"));
        assert!(Cond::parse(&json!({"var": "name", "value": "ruth"})).unwrap().eval(&g, &w));
    }

    #[test]
    fn rejects_typos_with_a_useful_message() {
        let e = Cond::parse(&json!({"flagg": "x"})).unwrap_err();
        assert!(e.contains("forms"), "{e}");
        let e = Cond::parse(&json!({"flag": "x", "value": 2})).unwrap_err();
        assert!(e.contains("unexpected key"), "{e}");
        assert!(Cond::parse(&json!({"money": 5, "op": "=>"})).is_err());
    }

    #[test]
    fn time_wraps_midnight_and_round_trips() {
        let g = Gameplay::default();
        let mut w = WorldView::empty();
        let c = Cond::parse(&json!({"time_between": [20, 6]})).unwrap();
        w.time_of_day = 23.0;
        assert!(c.eval(&g, &w));
        w.time_of_day = 12.0;
        assert!(!c.eval(&g, &w));
        assert!(c.world_dependent());
        let back = serde_json::to_value(&c).unwrap();
        assert_eq!(back, json!({"time_between": [20, 6]}));
    }
}
