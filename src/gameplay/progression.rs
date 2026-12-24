//! Progression: experience points and levels, skills that improve with use or with skill points,
//! perks with requirements, and free-form statistics.
//!
//! Configured in the `progression` key of the gameplay definitions (every key optional):
//!
//! ```json
//! {"progression": {
//!   "curve": {"base": 100, "growth": 1.5, "max_level": 50},
//!   "points_per_level": 1, "points_per_spend": 5, "skill_from_xp": 0.1,
//!   "every_level": [{"do": "health", "amount": 100}],
//!   "rewards": {"5": [{"do": "money", "amount": 1000}, {"do": "unlock_mission", "mission": "heist"}]},
//!   "skills": [{"id": "driving", "name": "Driving", "max": 100, "gain": 1.0},
//!              {"id": "shooting"}, {"id": "stamina", "start": 10}],
//!   "perks": [{"id": "steady_aim", "name": "Steady Aim", "level": 5, "skills": {"shooting": 25}, "cost": 1,
//!              "actions": [{"do": "set", "var": "perk_steady_aim", "value": true}]},
//!             {"id": "marathon", "skills": {"stamina": 50}, "auto": true}]
//! }}
//! ```
//!
//! Levels: the player starts at level 1. Going from level n to n+1 takes `base * n^growth` XP
//! (`xp` is the lifetime total). Each level-up gives `points_per_level` skill points and queues
//! the `every_level` actions plus that level's `rewards`. Because adding XP only changes this
//! system, the queued actions wait in `pending_rewards` until [`apply_rewards`] runs them (the
//! framework calls it once per update).
//!
//! Skills: free-form ids (driving, shooting, stealth, stamina, strength, lung, flying,
//! charisma...). While no skills are defined any id works, each from 0 to 100; once skills are
//! defined, unknown ids are errors. A skill rises by use (`skill_use`: `gain x amount x (1 - value /
//! max)`, so the higher it is the slower it grows), by spending skill points (`points_per_spend`
//! each, no slow-down), and by XP given for that skill (`skill_from_xp` per XP point, with the same
//! slow-down as use).
//!
//! Perks: `level`, minimum `skills`, other `perks` and an optional `requires` condition; unlocking
//! costs `cost` skill points (default 1) and queues the perk's `actions`. `auto` perks unlock by
//! themselves, for free, as soon as their level, skill and perk requirements hold (an auto perk
//! with a `requires` condition only unlocks through `perk_unlock`).
//!
//! Stats: any named counter (kills, distance_driven, headshots...) via `stat_add`.
//!
//! Events: `xp_gained`, `level_up`, `skill_up` (a skill passed a whole number), `perk_unlocked`,
//! `points_spent`.

use super::inventory::{arg_f64, arg_opt_str, arg_str, arg_u32, def_list, unknown_id};
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The most rounds of rewards [`apply_rewards`] runs in one call (rewards that give XP that
/// levels up again).
const MAX_REWARD_ROUNDS: usize = 8;
/// Pending reward actions kept at most (a runaway loop guard).
const MAX_PENDING: usize = 256;

fn hundred() -> f64 {
    100.0
}
fn one_f() -> f64 {
    1.0
}
fn one_u() -> u32 {
    1
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "hundred")]
    pub max: f64,
    /// Points per use at value 0.
    #[serde(default = "one_f")]
    pub gain: f64,
    /// Value at the start of the game.
    #[serde(default)]
    pub start: f64,
}

impl SkillDef {
    fn free(id: &str) -> SkillDef {
        SkillDef { id: id.to_string(), name: String::new(), description: String::new(), max: 100.0, gain: 1.0, start: 0.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerkDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Minimum player level.
    #[serde(default)]
    pub level: u32,
    /// Minimum skill values.
    #[serde(default)]
    pub skills: BTreeMap<String, f64>,
    /// Perks needed first.
    #[serde(default)]
    pub perks: Vec<String>,
    /// Skill points it costs.
    #[serde(default = "one_u")]
    pub cost: u32,
    /// Unlocks by itself (for free) once its requirements hold.
    #[serde(default)]
    pub auto: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<Cond>,
    /// Run once when unlocked.
    #[serde(default)]
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgressionConfig {
    pub base: f64,
    pub growth: f64,
    pub max_level: u32,
    pub points_per_level: u32,
    pub points_per_spend: f64,
    pub skill_from_xp: f64,
    pub every_level: Vec<Action>,
    /// Level -> actions run on reaching it.
    pub rewards: BTreeMap<u32, Vec<Action>>,
    pub skills: BTreeMap<String, SkillDef>,
    pub perks: BTreeMap<String, PerkDef>,
}

impl Default for ProgressionConfig {
    fn default() -> Self {
        ProgressionConfig {
            base: 100.0,
            growth: 1.5,
            max_level: 50,
            points_per_level: 1,
            points_per_spend: 5.0,
            skill_from_xp: 0.1,
            every_level: vec![],
            rewards: BTreeMap::new(),
            skills: BTreeMap::new(),
            perks: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Curve {
    base: Option<f64>,
    growth: Option<f64>,
    max_level: Option<u32>,
}

/// The `progression` definition as written (every key optional).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ProgressionDefine {
    curve: Option<Curve>,
    points_per_level: Option<u32>,
    points_per_spend: Option<f64>,
    skill_from_xp: Option<f64>,
    every_level: Option<Vec<Action>>,
    rewards: Option<BTreeMap<u32, Vec<Action>>>,
    skills: Option<Value>,
    perks: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Progression {
    /// Current level (starts at 1).
    pub level: u32,
    /// Lifetime experience points.
    pub xp: u64,
    pub skills: BTreeMap<String, f64>,
    /// Unspent skill points.
    pub points: u32,
    pub perks: BTreeSet<String>,
    pub stats: BTreeMap<String, f64>,
    /// Level-up and perk actions waiting for [`apply_rewards`].
    pub pending_rewards: Vec<Action>,
    pub config: ProgressionConfig,
}

impl Default for Progression {
    fn default() -> Self {
        Progression {
            level: 1,
            xp: 0,
            skills: BTreeMap::new(),
            points: 0,
            perks: BTreeSet::new(),
            stats: BTreeMap::new(),
            pending_rewards: vec![],
            config: ProgressionConfig::default(),
        }
    }
}

impl Progression {
    /// Apply a `progression` definition (see the module docs); keys left out keep their values.
    pub fn define(&mut self, v: &Value) -> Result<(), String> {
        let d: ProgressionDefine = serde_json::from_value(v.clone()).map_err(|e| format!("progression: {e}"))?;
        let mut c = self.config.clone();
        if let Some(cv) = d.curve {
            if let Some(b) = cv.base {
                if !(b.is_finite() && b > 0.0) {
                    return Err("progression curve: base must be more than 0".into());
                }
                c.base = b;
            }
            if let Some(gr) = cv.growth {
                if !(gr.is_finite() && (0.0..=5.0).contains(&gr)) {
                    return Err("progression curve: growth must be between 0 and 5".into());
                }
                c.growth = gr;
            }
            if let Some(m) = cv.max_level {
                if !(1..=1000).contains(&m) {
                    return Err("progression curve: max_level must be 1 to 1000".into());
                }
                c.max_level = m;
            }
        }
        if let Some(x) = d.points_per_level {
            c.points_per_level = x;
        }
        if let Some(x) = d.points_per_spend {
            if !(x.is_finite() && x > 0.0) {
                return Err("progression: points_per_spend must be more than 0".into());
            }
            c.points_per_spend = x;
        }
        if let Some(x) = d.skill_from_xp {
            if !(x.is_finite() && x >= 0.0) {
                return Err("progression: skill_from_xp must be 0 or more".into());
            }
            c.skill_from_xp = x;
        }
        if let Some(x) = d.every_level {
            c.every_level = x;
        }
        if let Some(x) = d.rewards {
            if let Some(l) = x.keys().find(|l| **l < 2 || **l > c.max_level) {
                return Err(format!("progression rewards: level {l} can never be reached (levels 2 to {})", c.max_level));
            }
            c.rewards = x;
        }
        if let Some(sv) = d.skills {
            for s in def_list(&sv, "skill")? {
                let id = s["id"].as_str().unwrap_or_default().to_string();
                let def: SkillDef = serde_json::from_value(s).map_err(|e| format!("skill '{id}': {e}"))?;
                if !(def.max.is_finite() && def.max > 0.0) || !(def.gain.is_finite() && def.gain >= 0.0) || !(0.0..=def.max).contains(&def.start) {
                    return Err(format!("skill '{id}': max must be more than 0, gain 0 or more, start between 0 and max"));
                }
                c.skills.insert(id, def);
            }
        }
        if let Some(pv) = d.perks {
            for p in def_list(&pv, "perk")? {
                let id = p["id"].as_str().unwrap_or_default().to_string();
                let def: PerkDef = serde_json::from_value(p).map_err(|e| format!("perk '{id}': {e}"))?;
                c.perks.insert(id, def);
            }
        }
        // perk references are checked once everything is in
        for p in c.perks.values() {
            for s in p.skills.keys() {
                if !c.skills.is_empty() && !c.skills.contains_key(s) {
                    return Err(format!("perk '{}': {}", p.id, unknown_id("skill", s, c.skills.keys())));
                }
            }
            for q in &p.perks {
                if !c.perks.contains_key(q) {
                    return Err(format!("perk '{}' needs {}", p.id, unknown_id("perk", q, c.perks.keys())));
                }
                if *q == p.id {
                    return Err(format!("perk '{}' needs itself", p.id));
                }
            }
        }
        for s in c.skills.values() {
            self.skills.entry(s.id.clone()).or_insert(s.start);
        }
        self.config = c;
        Ok(())
    }

    pub fn level(&self) -> u32 {
        self.level
    }

    /// XP needed to go from level `n` to `n + 1`.
    pub fn xp_for_level(&self, n: u32) -> u64 {
        (self.config.base * (n.max(1) as f64).powf(self.config.growth)).round().max(1.0) as u64
    }

    /// Lifetime XP needed to reach `level`.
    pub fn total_xp_for(&self, level: u32) -> u64 {
        (1..level).fold(0u64, |a, n| a.saturating_add(self.xp_for_level(n)))
    }

    pub fn skill(&self, s: &str) -> f64 {
        self.skills.get(s).copied().unwrap_or(0.0)
    }

    pub fn stat(&self, s: &str) -> f64 {
        self.stats.get(s).copied().unwrap_or(0.0)
    }

    fn skill_def(&self, s: &str) -> Result<SkillDef, String> {
        check_id("skill", s)?;
        match self.config.skills.get(s) {
            Some(d) => Ok(d.clone()),
            None if self.config.skills.is_empty() => Ok(SkillDef::free(s)),
            None => Err(unknown_id("skill", s, self.config.skills.keys())),
        }
    }

    fn queue(&mut self, actions: &[Action]) {
        let room = MAX_PENDING.saturating_sub(self.pending_rewards.len());
        self.pending_rewards.extend(actions.iter().take(room).cloned());
    }

    /// Give experience (also to a skill when `s` is not empty); levels up as often as it reaches.
    pub fn add_xp(&mut self, a: u64, s: &str, o: &mut Out) {
        if a == 0 {
            return;
        }
        self.xp = self.xp.saturating_add(a);
        o.event("xp_gained", json!({"amount": a, "xp": self.xp, "skill": s}));
        if !s.is_empty() {
            match self.skill_def(s) {
                Ok(d) => {
                    let pts = a as f64 * self.config.skill_from_xp;
                    self.raise_skill(&d, pts, true, o);
                }
                Err(e) => o.event("action_failed", json!({"error": e})),
            }
        }
        self.check_level(o);
    }

    fn check_level(&mut self, o: &mut Out) {
        let mut need = self.total_xp_for(self.level + 1);
        let mut leveled = false;
        while self.level < self.config.max_level && self.xp >= need {
            self.level += 1;
            self.points = self.points.saturating_add(self.config.points_per_level);
            let every = self.config.every_level.clone();
            self.queue(&every);
            if let Some(r) = self.config.rewards.get(&self.level).cloned() {
                self.queue(&r);
            }
            o.event("level_up", json!({"level": self.level, "points": self.points}));
            need = need.saturating_add(self.xp_for_level(self.level));
            leveled = true;
        }
        if leveled {
            o.toast(format!("Level up! You are now level {}", self.level));
            self.check_auto_perks(o);
        }
    }

    /// Raise a skill; `diminishing` slows gains as it nears its max. Returns the new value.
    fn raise_skill(&mut self, d: &SkillDef, pts: f64, diminishing: bool, o: &mut Out) -> f64 {
        let old = self.skills.get(&d.id).copied().unwrap_or(d.start);
        let gain = if diminishing { pts * (1.0 - old / d.max).max(0.0) } else { pts };
        let new = (old + gain).clamp(0.0, d.max);
        self.skills.insert(d.id.clone(), new);
        if new.floor() > old.floor() {
            o.event("skill_up", json!({"skill": d.id, "value": new.floor(), "max": d.max}));
        }
        new
    }

    /// The player used a skill (drove, shot, swam...): it rises by its gain x `amount`, more slowly
    /// the higher it is. Returns the new value.
    pub fn skill_use(&mut self, s: &str, amount: f64, o: &mut Out) -> Result<f64, String> {
        if !(amount.is_finite() && amount >= 0.0) {
            return Err("amount must be 0 or more".into());
        }
        let d = self.skill_def(s)?;
        let v = self.raise_skill(&d, d.gain * amount, true, o);
        self.check_auto_perks(o);
        Ok(v)
    }

    /// Spend skill points on a skill (`points_per_spend` each, no slow-down).
    pub fn spend_points(&mut self, s: &str, points: u32, o: &mut Out) -> Result<f64, String> {
        let d = self.skill_def(s)?;
        if points == 0 {
            return Err("points must be at least 1".into());
        }
        if self.points < points {
            return Err(format!("not enough skill points: have {}, need {points}", self.points));
        }
        if self.skill(s) >= d.max {
            return Err(format!("'{s}' is already at its maximum {}", d.max));
        }
        self.points -= points;
        let v = self.raise_skill(&d, points as f64 * self.config.points_per_spend, false, o);
        o.event("points_spent", json!({"skill": s, "points": points, "value": v}));
        self.check_auto_perks(o);
        Ok(v)
    }

    /// What is still missing to unlock a perk (level, skills, perks; not its condition or cost).
    pub fn perk_missing(&self, perk: &PerkDef) -> Vec<String> {
        let mut m = vec![];
        if self.level < perk.level {
            m.push(format!("level {} (you are {})", perk.level, self.level));
        }
        for (s, v) in &perk.skills {
            if self.skill(s) < *v {
                m.push(format!("{s} {v} (you have {:.0})", self.skill(s).floor()));
            }
        }
        for q in &perk.perks {
            if !self.perks.contains(q) {
                m.push(format!("perk '{q}'"));
            }
        }
        m
    }

    fn grant_perk(&mut self, perk: &PerkDef, o: &mut Out) {
        self.perks.insert(perk.id.clone());
        self.queue(&perk.actions);
        o.event("perk_unlocked", json!({"perk": perk.id, "name": perk.name}));
    }

    fn check_auto_perks(&mut self, o: &mut Out) {
        // repeat: one perk may be what another needs
        for _ in 0..4 {
            let ready: Vec<PerkDef> = self
                .config
                .perks
                .values()
                .filter(|p| p.auto && p.requires.is_none() && !self.perks.contains(&p.id) && self.perk_missing(p).is_empty())
                .cloned()
                .collect();
            if ready.is_empty() {
                return;
            }
            for p in ready {
                self.grant_perk(&p, o);
            }
        }
    }

    /// Set the level directly (cheats, tests, new game+): XP becomes the minimum for it; no
    /// rewards or points are given.
    pub fn set_level(&mut self, level: u32) -> Result<(), String> {
        if !(1..=self.config.max_level).contains(&level) {
            return Err(format!("level must be 1 to {}", self.config.max_level));
        }
        self.level = level;
        self.xp = self.total_xp_for(level);
        Ok(())
    }

    /// Add to a named statistic (kills, distance_driven...). Returns the new value.
    pub fn stat_add(&mut self, s: &str, amount: f64) -> Result<f64, String> {
        check_id("stat", s)?;
        if !amount.is_finite() {
            return Err("amount must be a number".into());
        }
        let v = self.stats.entry(s.to_string()).or_insert(0.0);
        *v = super::finite(*v + amount);
        Ok(*v)
    }

    pub fn summary(&self) -> Value {
        let this = self.total_xp_for(self.level);
        let next = if self.level >= self.config.max_level { None } else { Some(self.total_xp_for(self.level + 1)) };
        let progress = next.map(|n| (self.xp.saturating_sub(this)) as f64 / (n - this).max(1) as f64).unwrap_or(1.0);
        let skills: BTreeMap<&String, f64> = self.skills.iter().map(|(k, v)| (k, (v * 10.0).round() / 10.0)).collect();
        json!({"level": self.level, "xp": self.xp, "xp_level_start": this, "xp_next_level": next, "progress": (progress * 1000.0).round() / 1000.0,
               "max_level": self.config.max_level, "points": self.points, "skills": skills, "perks": self.perks, "stats": self.stats})
    }
}

/// Run the actions queued by level-ups and perks. The framework calls this once per update
/// (from `Gameplay::tick`).
pub fn apply_rewards(g: &mut Gameplay, view: &WorldView, out: &mut Out) {
    for _ in 0..MAX_REWARD_ROUNDS {
        if g.progression.pending_rewards.is_empty() {
            return;
        }
        let acts = std::mem::take(&mut g.progression.pending_rewards);
        g.run_actions(&acts, view, out);
    }
}

/// Unlock a perk: checks its level, skill, perk and condition requirements and its cost.
pub fn unlock_perk(g: &mut Gameplay, perk: &str, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    let pr = &g.progression;
    let def = pr.config.perks.get(perk).cloned().ok_or_else(|| unknown_id("perk", perk, pr.config.perks.keys()))?;
    if pr.perks.contains(perk) {
        return Err(format!("perk '{perk}' is already unlocked"));
    }
    let mut missing = pr.perk_missing(&def);
    if let Some(c) = &def.requires {
        if !c.eval(g, view) {
            missing.push("its special condition".into());
        }
    }
    if !missing.is_empty() {
        return Err(format!("perk '{perk}' needs {}", missing.join(", ")));
    }
    if pr.points < def.cost {
        return Err(format!("perk '{perk}' costs {} skill points, you have {}", def.cost, pr.points));
    }
    g.progression.points -= def.cost;
    g.progression.grant_perk(&def, out);
    g.progression.check_auto_perks(out);
    Ok(json!({"perk": perk, "points": g.progression.points}))
}

pub fn ops() -> Vec<OpSpec> {
    vec![
        OpSpec { name: "progression_state", doc: "Level, XP and progress to the next level, unspent skill points, skills, perks and stats.", params: &[], returns: "{level, xp, xp_level_start, xp_next_level, progress, max_level, points, skills: {id: value}, perks: [id], stats: {id: value}}" },
        OpSpec { name: "xp_add", doc: "Give experience points, optionally also training a skill. Level-ups raise `level_up`; their reward actions run on the next update.", params: const { &[p("amount", "int", true, "XP to give"), p("skill", "str", false, "Skill that also improves")] }, returns: "{level, xp, points}" },
        OpSpec { name: "skill_use", doc: "The player used a skill (drove, shot, swam...): it improves by its gain times amount, more slowly the higher it is.", params: const { &[p("skill", "str", true, "Skill id"), p("amount", "num", false, "How much use (default 1)")] }, returns: "{skill, value}" },
        OpSpec { name: "skill_spend", doc: "Spend unspent skill points on a skill (each point adds points_per_spend, default 5).", params: const { &[p("skill", "str", true, "Skill id"), p("points", "int", false, "Points to spend (default 1)")] }, returns: "{skill, value, points}" },
        OpSpec { name: "perk_unlock", doc: "Unlock a perk if its level, skill, perk and condition requirements hold and the player has the skill points; its actions run on the next update.", params: const { &[p("perk", "str", true, "Perk id")] }, returns: "{perk, points}" },
        OpSpec { name: "perk_list", doc: "Every perk with whether it is unlocked, what it still needs and its cost.", params: &[], returns: "[{id, name, unlocked, cost, missing: [..]}]" },
        OpSpec { name: "stat_add", doc: "Add to a named statistic such as kills or distance_driven (created at 0).", params: const { &[p("stat", "str", true, "Stat id"), p("amount", "num", false, "Amount (default 1)")] }, returns: "{stat, value}" },
        OpSpec { name: "progression_set_level", doc: "Set the level directly (testing, cheats). XP becomes the minimum for that level; no rewards or points are given.", params: const { &[p("level", "int", true, "Level, 1 to max_level")] }, returns: "{level, xp}" },
        OpSpec { name: "progression_define", doc: "Change the XP curve, level rewards, skills and perks (the same object as the `progression` definition key; keys left out keep their values).", params: const { &[p("progression", "obj", true, "Progression definition")] }, returns: "{max_level, skills: [id], perks: [id]}" },
    ]
}

pub fn call(g: &mut Gameplay, op: &str, p: &Value, v: &WorldView, o: &mut Out) -> Result<Value, String> {
    match op {
        "progression_state" => Ok(g.progression.summary()),
        "xp_add" => {
            let a = p.get("amount").and_then(|x| x.as_u64()).ok_or("'amount' must be a whole number, 0 or more")?;
            let s = arg_opt_str(p, "skill").unwrap_or("");
            if !s.is_empty() {
                g.progression.skill_def(s)?;
            }
            g.progression.add_xp(a, s, o);
            Ok(json!({"level": g.progression.level, "xp": g.progression.xp, "points": g.progression.points}))
        }
        "skill_use" => {
            let s = arg_str(p, "skill")?;
            let val = g.progression.skill_use(s, arg_f64(p, "amount").unwrap_or(1.0), o)?;
            Ok(json!({"skill": s, "value": val}))
        }
        "skill_spend" => {
            let s = arg_str(p, "skill")?;
            let val = g.progression.spend_points(s, arg_u32(p, "points", 1, 1)?, o)?;
            Ok(json!({"skill": s, "value": val, "points": g.progression.points}))
        }
        "perk_unlock" => unlock_perk(g, arg_str(p, "perk")?, v, o),
        "perk_list" => {
            let pr = &g.progression;
            let list: Vec<Value> = pr
                .config
                .perks
                .values()
                .map(|d| {
                    let mut missing = pr.perk_missing(d);
                    if d.requires.as_ref().is_some_and(|c| !c.eval(g, v)) {
                        missing.push("its special condition".into());
                    }
                    json!({"id": d.id, "name": d.name, "description": d.description, "unlocked": pr.perks.contains(&d.id), "cost": d.cost, "auto": d.auto, "missing": missing})
                })
                .collect();
            Ok(json!(list))
        }
        "stat_add" => {
            let s = arg_str(p, "stat")?;
            let val = g.progression.stat_add(s, arg_f64(p, "amount").unwrap_or(1.0))?;
            Ok(json!({"stat": s, "value": val}))
        }
        "progression_set_level" => {
            let l = arg_u32(p, "level", 1, 1)?;
            g.progression.set_level(l)?;
            Ok(json!({"level": g.progression.level, "xp": g.progression.xp}))
        }
        "progression_define" => {
            g.progression.define(p.get("progression").ok_or("missing parameter 'progression'")?)?;
            let c = &g.progression.config;
            Ok(json!({"max_level": c.max_level, "skills": c.skills.keys().collect::<Vec<_>>(), "perks": c.perks.keys().collect::<Vec<_>>()}))
        }
        _ => Err(format!("no progression operation '{op}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def() -> Value {
        json!({
            "curve": {"base": 100, "growth": 1.0, "max_level": 5},
            "points_per_level": 2,
            "every_level": [{"do": "add", "var": "levelups", "amount": 1}],
            "rewards": {"3": [{"do": "set", "var": "reached_3", "value": true}]},
            "skills": [{"id": "shooting"}, {"id": "stamina", "start": 10, "gain": 2}],
            "perks": [
                {"id": "steady_aim", "level": 2, "skills": {"shooting": 10}, "cost": 1, "actions": [{"do": "set", "var": "steady", "value": true}]},
                {"id": "deadeye", "perks": ["steady_aim"], "cost": 2},
                {"id": "runner", "skills": {"stamina": 11}, "auto": true}
            ]
        })
    }

    fn prog() -> Progression {
        let mut p = Progression::default();
        p.define(&def()).unwrap();
        p
    }

    #[test]
    fn definition_parses_and_errors_are_clear() {
        let p = prog();
        assert_eq!(p.level, 1);
        assert_eq!(p.config.max_level, 5);
        assert_eq!(p.skill("stamina"), 10.0);
        let mut q = Progression::default();
        assert!(q.define(&json!({"curv": {}})).unwrap_err().contains("curv"));
        assert!(q.define(&json!({"curve": {"base": 0}})).unwrap_err().contains("base"));
        assert!(q.define(&json!({"rewards": {"99": []}})).unwrap_err().contains("never be reached"));
        let e = q.define(&json!({"skills": ["driving"]})).unwrap_err();
        assert!(e.contains("skill"), "{e}");
        let e = q.define(&json!({"skills": {"driving": {}}, "perks": [{"id": "a", "skills": {"drivng": 5}}]})).unwrap_err();
        assert!(e.contains("did you mean 'driving'"), "{e}");
        assert!(q.define(&json!({"perks": [{"id": "a", "perks": ["b"]}]})).unwrap_err().contains("no perk 'b'"));
    }

    #[test]
    fn xp_curve_levels_and_queued_rewards() {
        let mut g = Gameplay::default();
        g.progression.define(&def()).unwrap();
        let mut o = Out::default();
        let v = WorldView::empty();
        // level n -> n+1 costs 100 * n: L2 at 100, L3 at 300, L4 at 600, L5 at 1000
        assert_eq!(g.progression.total_xp_for(3), 300);
        g.progression.add_xp(99, "", &mut o);
        assert_eq!(g.progression.level, 1);
        g.progression.add_xp(250, "", &mut o);
        assert_eq!(g.progression.level, 3);
        assert_eq!(g.progression.points, 4);
        assert_eq!(o.events.iter().filter(|e| e.kind == "level_up").count(), 2);
        // rewards wait until apply_rewards
        assert!(!g.flag("reached_3"));
        apply_rewards(&mut g, &v, &mut o);
        assert!(g.flag("reached_3"));
        assert_eq!(g.num("levelups"), 2.0);
        assert!(g.progression.pending_rewards.is_empty());
        // capped at max level
        g.progression.add_xp(1_000_000, "", &mut o);
        assert_eq!(g.progression.level, 5);
        let s = g.progression.summary();
        assert_eq!(s["progress"], 1.0);
    }

    #[test]
    fn skills_rise_with_diminishing_returns_and_points() {
        let mut p = prog();
        let mut o = Out::default();
        let a = p.skill_use("shooting", 10.0, &mut o).unwrap();
        assert!((a - 10.0).abs() < 1e-9);
        let b = p.skill_use("shooting", 10.0, &mut o).unwrap();
        assert!((b - 19.0).abs() < 1e-9); // 10 * (1 - 0.1)
        assert!(o.events.iter().any(|e| e.kind == "skill_up"));
        assert!(p.skill_use("shootin", 1.0, &mut o).unwrap_err().contains("did you mean 'shooting'"));
        assert!(p.spend_points("shooting", 1, &mut o).unwrap_err().contains("not enough skill points"));
        p.points = 3;
        assert_eq!(p.spend_points("shooting", 2, &mut o).unwrap(), 29.0);
        assert_eq!(p.points, 1);
        // free-form skills while none are defined
        let mut q = Progression::default();
        assert_eq!(q.skill_use("lung", 5.0, &mut o).unwrap(), 5.0);
        // xp to a skill
        q.add_xp(100, "lung", &mut o);
        assert!(q.skill("lung") > 5.0);
    }

    #[test]
    fn perks_requirements_cost_and_auto() {
        let mut g = Gameplay::default();
        g.progression.define(&def()).unwrap();
        let mut o = Out::default();
        let v = WorldView::empty();
        let e = unlock_perk(&mut g, "steady_aim", &v, &mut o).unwrap_err();
        assert!(e.contains("level 2") && e.contains("shooting 10"), "{e}");
        g.progression.add_xp(100, "", &mut o);
        g.progression.skill_use("shooting", 10.0, &mut o).unwrap();
        unlock_perk(&mut g, "steady_aim", &v, &mut o).unwrap();
        assert_eq!(g.progression.points, 1);
        assert!(unlock_perk(&mut g, "deadeye", &v, &mut o).unwrap_err().contains("costs 2"));
        assert!(unlock_perk(&mut g, "steady_aim", &v, &mut o).unwrap_err().contains("already"));
        apply_rewards(&mut g, &v, &mut o);
        assert!(g.flag("steady"));
        // auto perk: stamina 10 -> 12 with gain 2
        g.progression.skill_use("stamina", 1.0, &mut o).unwrap();
        assert!(g.progression.perks.contains("runner"));
        assert!(o.events.iter().any(|e| e.kind == "perk_unlocked" && e.data["perk"] == "runner"));
    }

    #[test]
    fn stats_and_set_level() {
        let mut p = prog();
        assert_eq!(p.stat_add("kills", 1.0).unwrap(), 1.0);
        assert_eq!(p.stat_add("kills", 2.0).unwrap(), 3.0);
        assert!(p.stat_add("bad stat", 1.0).is_err());
        p.set_level(4).unwrap();
        assert_eq!(p.xp, 600);
        assert!(p.set_level(6).is_err());
    }

    #[test]
    fn save_round_trip() {
        let mut p = prog();
        let mut o = Out::default();
        p.add_xp(350, "shooting", &mut o);
        p.stat_add("kills", 4.0).unwrap();
        let v = serde_json::to_value(&p).unwrap();
        let back: Progression = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), v);
        assert_eq!(back.config, p.config);
        assert_eq!(back.pending_rewards.len(), p.pending_rewards.len());
        let old: Progression = serde_json::from_value(json!({"xp": 5})).unwrap();
        assert_eq!(old.level, 1);
    }

    #[test]
    fn ops_and_actions_dispatch() {
        let mut g = Gameplay::default();
        let mut o = Out::default();
        let v = WorldView::empty();
        g.call_op("progression_define", &json!({"progression": def()}), &v, &mut o).unwrap();
        let r = g.call_op("xp_add", &json!({"amount": 150}), &v, &mut o).unwrap();
        assert_eq!(r["level"], 2);
        assert!(g.call_op("xp_add", &json!({"amount": 1, "skill": "nope"}), &v, &mut o).is_err());
        g.call_op("skill_use", &json!({"skill": "shooting", "amount": 12}), &v, &mut o).unwrap();
        g.call_op("perk_unlock", &json!({"perk": "steady_aim"}), &v, &mut o).unwrap();
        let l = g.call_op("perk_list", &json!({}), &v, &mut o).unwrap();
        assert_eq!(l.as_array().unwrap().len(), 3);
        g.call_op("stat_add", &json!({"stat": "headshots"}), &v, &mut o).unwrap();
        let s = g.call_op("progression_state", &json!({}), &v, &mut o).unwrap();
        assert_eq!(s["stats"]["headshots"], 1.0);
        // the mission action path
        let acts: Vec<Action> = serde_json::from_value(json!([{"do": "xp", "amount": 1000}])).unwrap();
        g.run_actions(&acts, &v, &mut o);
        assert_eq!(g.progression.level, 5);
    }
}
