//! Side activities and minigames: street races, time trials, deliveries, collection hunts,
//! survival challenges, bounty hunts and custom event-scored games, all as data.
//!
//! ```json
//! {"activities": [
//!   {"id": "harbor_race", "name": "Harbor Sprint", "kind": "race", "start": [10, 0, 5], "start_radius": 4,
//!    "checkpoints": [[50, 0, 5], [90, 0, -30], [10, 0, 5]], "checkpoint_radius": 8, "laps": 2,
//!    "in_vehicle": true, "opponents": 3, "time_limit": 240,
//!    "medal_by": "time", "medals": {"gold": 90, "silver": 120, "bronze": 160},
//!    "rewards": {"gold": [{"do": "money", "amount": 2000}], "silver": [{"do": "money", "amount": 1000}],
//!                "bronze": [{"do": "money", "amount": 400}]},
//!    "on_complete": [{"do": "xp", "amount": 50, "skill": "driving"}]},
//!   {"id": "pizza_run", "kind": "delivery", "pickup": [0, 0, 0], "dropoff": [200, 0, 40], "item": "pizza", "time_limit": 90},
//!   {"id": "graffiti", "kind": "collection", "points": [[1, 0, 1], [40, 0, 3], [70, 0, -20]], "repeatable": false},
//!   {"id": "hold_the_roof", "kind": "survival", "seconds": 60, "area": [0, 10, 0], "area_radius": 15},
//!   {"id": "bounty", "kind": "hunt", "tag": "bounty_target", "count": 3},
//!   {"id": "stunts", "kind": "custom", "time_limit": 120, "target_score": 500,
//!    "scoring": [{"event": "vehicle_jump", "points": 100}, {"event": "near_miss", "where": {"kind": "bus"}, "points": 25}]}
//! ]}
//! ```
//!
//! Kinds and what completes them:
//! - `race` / `time_trial`: pass the `checkpoints` in order, `laps` times (`in_vehicle` fails a
//!   run after 10 s on foot; `opponents` is for the UI only).
//! - `delivery`: reach `pickup` (optional; `item` is given there), then `dropoff` (`item` taken).
//!   Losing the item fails the run.
//! - `collection`: reach every point of `points` in any order (or `count` of them), or carry
//!   `count` more of `item` than at the start.
//! - `survival`: stay alive for `seconds`, inside `area`/`area_radius` if set (5 s grace outside).
//! - `hunt`: kill `count` actors with `tag` (`actor_killed` events).
//! - `custom`: `scoring` rules ({event, where, points}) add up; done at `target_score`, or when
//!   `time_limit` runs out if there is no target.
//!
//! A delivery that fails or is stopped takes its item back. Starting an activity with an action
//! ends the one that is running; the `activity_start` operation refuses instead.
//!
//! Every kind may have `time_limit` (fail when it runs out; custom without a target ends there),
//! `fail_if` (a condition), `requires` (to start), `start`/`start_radius` (a marker for the glue),
//! `repeatable` (default true), `on_start`, `on_complete`, `on_fail`, and medals: `medal_by` time
//! (lower is better; the default) or score (higher is better; the default for custom and survival),
//! thresholds `medals: {gold, silver, bronze}` and the `rewards` per medal (a run gets only the
//! list of the medal it earned). Best results, attempts and a local top-10 leaderboard are saved.
//!
//! Only one activity runs at a time. Progress comes from `view.player_pos` and from the events of
//! the frame: `view.engine_events` plus the game events other systems raised earlier in the same
//! update (like the missions see them).
//!
//! Actions (rewards, on_start...) are queued in `pending`: `Activities::tick` runs them at its end
//! through the `Gameplay` it gets. The framework calls it with the activities taken out of `g`,
//! so a reward that starts another activity would reach the placeholder: [`activities_tick`] puts
//! the activities back first and is the better call for the glue.
//!
//! Events: `activity_started`, `checkpoint_passed`, `activity_progress`, `activity_completed`
//! {id, medal, time, score, new_record, rank}, `activity_failed` {id, reason}.

use super::mission::event_matches;
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const LEADERBOARD: usize = 10;
const MAX_PENDING: usize = 32;
const VEHICLE_GRACE: f64 = 10.0;
const AREA_GRACE: f64 = 5.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Race,
    TimeTrial,
    Delivery,
    Collection,
    Survival,
    Hunt,
    Custom,
}

const KINDS: &str = "race, time_trial, delivery, collection, survival, hunt, custom";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MedalBy {
    #[default]
    Time,
    Score,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Medals {
    pub gold: Option<f64>,
    pub silver: Option<f64>,
    pub bronze: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rewards {
    pub gold: Vec<Action>,
    pub silver: Vec<Action>,
    pub bronze: Vec<Action>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScoreRule {
    pub event: String,
    #[serde(default, rename = "where", skip_serializing_if = "Option::is_none")]
    pub matching: Option<Value>,
    #[serde(default = "one")]
    pub points: f64,
}

fn one() -> f64 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ActivityDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: Kind,
    pub start: Option<[f64; 3]>,
    pub start_radius: f64,
    pub requires: Option<Cond>,
    pub repeatable: bool,
    pub time_limit: Option<f64>,
    pub fail_if: Option<Cond>,
    pub checkpoints: Vec<[f64; 3]>,
    pub checkpoint_radius: f64,
    pub laps: u32,
    pub in_vehicle: bool,
    pub opponents: u32,
    pub pickup: Option<[f64; 3]>,
    pub dropoff: Option<[f64; 3]>,
    pub item: String,
    pub points: Vec<[f64; 3]>,
    pub count: u32,
    pub seconds: f64,
    pub area: Option<[f64; 3]>,
    pub area_radius: f64,
    pub tag: String,
    pub scoring: Vec<ScoreRule>,
    pub target_score: Option<f64>,
    pub medal_by: Option<MedalBy>,
    pub medals: Medals,
    pub rewards: Rewards,
    pub on_start: Vec<Action>,
    pub on_complete: Vec<Action>,
    pub on_fail: Vec<Action>,
}

impl Default for ActivityDef {
    fn default() -> Self {
        ActivityDef {
            id: String::new(),
            name: String::new(),
            description: String::new(),
            kind: Kind::Race,
            start: None,
            start_radius: 3.0,
            requires: None,
            repeatable: true,
            time_limit: None,
            fail_if: None,
            checkpoints: vec![],
            checkpoint_radius: 8.0,
            laps: 1,
            in_vehicle: false,
            opponents: 0,
            pickup: None,
            dropoff: None,
            item: String::new(),
            points: vec![],
            count: 0,
            seconds: 0.0,
            area: None,
            area_radius: 0.0,
            tag: String::new(),
            scoring: vec![],
            target_score: None,
            medal_by: None,
            medals: Medals::default(),
            rewards: Rewards::default(),
            on_start: vec![],
            on_complete: vec![],
            on_fail: vec![],
        }
    }
}

impl ActivityDef {
    pub fn parse(v: &Value) -> Result<ActivityDef, String> {
        let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("?").to_string();
        let kind = v.get("kind").ok_or_else(|| format!("activity '{id}': needs a kind ({KINDS})"))?;
        if serde_json::from_value::<Kind>(kind.clone()).is_err() {
            return Err(format!("activity '{id}': unknown kind {kind} (kinds: {KINDS})"));
        }
        let mut d: ActivityDef = serde_json::from_value(v.clone()).map_err(|e| format!("activity '{id}': {e}"))?;
        check_id("activity", &d.id)?;
        if d.name.is_empty() {
            d.name = d.id.replace('_', " ");
        }
        let kn = serde_json::to_value(d.kind).ok().and_then(|k| k.as_str().map(String::from)).unwrap_or_default();
        let err = |m: &str| Err(format!("activity '{}' ({kn}): {m}", d.id));
        match d.kind {
            Kind::Race | Kind::TimeTrial if d.checkpoints.is_empty() => return err("needs checkpoints [[x, y, z], ...]"),
            Kind::Delivery if d.dropoff.is_none() => return err("needs a dropoff [x, y, z]"),
            Kind::Collection if d.points.is_empty() && (d.item.is_empty() || d.count == 0) => return err("needs points, or an item and a count"),
            Kind::Survival if d.seconds <= 0.0 => return err("needs seconds (above 0)"),
            Kind::Hunt if d.tag.is_empty() || d.count == 0 => return err("needs a tag and a count"),
            Kind::Custom if d.scoring.is_empty() => return err("needs scoring rules [{event, where?, points}]"),
            Kind::Custom if d.target_score.is_none() && d.time_limit.is_none() => return err("needs a target_score or a time_limit to end"),
            _ => {}
        }
        if d.laps == 0 || d.checkpoint_radius <= 0.0 {
            return err("laps must be at least 1 and checkpoint_radius above 0");
        }
        if d.count as usize > d.points.len() && !d.points.is_empty() {
            return err("count is larger than the number of points");
        }
        if !d.item.is_empty() {
            check_id("item", &d.item)?;
        }
        let m = &d.medals;
        let ordered = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => if d.medal_by() == MedalBy::Time { a <= b } else { a >= b },
            _ => true,
        };
        if !(ordered(m.gold, m.silver) && ordered(m.silver, m.bronze) && ordered(m.gold, m.bronze)) {
            return err(if d.medal_by() == MedalBy::Time { "medal times must be gold <= silver <= bronze" } else { "medal scores must be gold >= silver >= bronze" });
        }
        Ok(d)
    }

    pub fn medal_by(&self) -> MedalBy {
        self.medal_by.unwrap_or(match self.kind {
            Kind::Custom | Kind::Survival => MedalBy::Score,
            _ => MedalBy::Time,
        })
    }

    /// gold, silver, bronze or none (when it has thresholds and none is met), or complete (no thresholds).
    pub fn medal(&self, time: f64, score: f64) -> &'static str {
        let m = &self.medals;
        if m.gold.is_none() && m.silver.is_none() && m.bronze.is_none() {
            return "complete";
        }
        let by = self.medal_by();
        let meets = |t: Option<f64>| t.is_some_and(|t| if by == MedalBy::Time { time <= t } else { score >= t });
        if meets(m.gold) {
            "gold"
        } else if meets(m.silver) {
            "silver"
        } else if meets(m.bronze) {
            "bronze"
        } else {
            "none"
        }
    }
}

fn medal_rank(m: &str) -> u8 {
    match m {
        "gold" => 4,
        "silver" => 3,
        "bronze" => 2,
        "complete" => 1,
        _ => 0,
    }
}

/// A run in progress.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Run {
    pub id: String,
    pub elapsed: f64,
    pub checkpoint: usize,
    pub lap: u32,
    pub score: f64,
    pub count: u32,
    pub reached: Vec<bool>,
    pub picked_up: bool,
    /// Item count at the start (collection by item).
    pub baseline: u32,
    pub grace: f64,
    pub name: String,
    /// The delivery's item was handed over by this run (and goes back if the run fails).
    pub given: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    pub attempts: u32,
    pub completions: u32,
    pub best_time: Option<f64>,
    pub best_score: Option<f64>,
    pub best_medal: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub name: String,
    pub time: f64,
    pub score: f64,
    pub medal: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Activities {
    pub defs: BTreeMap<String, ActivityDef>,
    /// Completed at least once.
    pub done: BTreeSet<String>,
    pub active: Option<String>,
    pub run: Option<Run>,
    pub records: BTreeMap<String, Record>,
    pub leaderboards: BTreeMap<String, Vec<Entry>>,
    /// Name on leaderboard entries when a run gives none.
    pub player_name: String,
    pub pending: Vec<Vec<Action>>,
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn near(a: [f64; 3], b: [f64; 3], r: f64) -> bool {
    dist2d(a, b) <= r && (a[1] - b[1]).abs() <= r.max(4.0)
}

impl Activities {
    /// Load activities (a list with ids or an object keyed by id); same ids replace old ones.
    pub fn define(&mut self, v: &Value) -> Result<(), String> {
        let list: Vec<Value> = match v {
            Value::Array(a) => a.clone(),
            Value::Object(m) => m
                .iter()
                .map(|(k, x)| {
                    let mut x = x.clone();
                    if let Some(o) = x.as_object_mut() {
                        o.entry("id").or_insert_with(|| json!(k));
                    }
                    x
                })
                .collect(),
            _ => return Err("activities must be a list of objects with an 'id' or an object keyed by id".into()),
        };
        let mut parsed = vec![];
        for (i, x) in list.iter().enumerate() {
            if x.get("id").is_none() {
                return Err(format!("activities[{i}] needs an 'id'"));
            }
            parsed.push(ActivityDef::parse(x)?);
        }
        for d in parsed {
            self.defs.insert(d.id.clone(), d);
        }
        Ok(())
    }

    fn queue(&mut self, a: &[Action]) {
        if !a.is_empty() && self.pending.len() < MAX_PENDING {
            self.pending.push(a.to_vec());
        }
    }

    /// Why an activity cannot start now (None = it can).
    pub fn why_not(&self, a: &str, g: &Gameplay, v: &WorldView) -> Option<String> {
        let Some(d) = self.defs.get(a) else {
            return Some(format!("no activity '{a}' (activities: {})", self.defs.keys().cloned().collect::<Vec<_>>().join(", ")));
        };
        if let Some(cur) = &self.active {
            return Some(format!("activity '{cur}' is running (abort it first)"));
        }
        if !g.enabled(a) {
            return Some(format!("activity '{a}' is disabled"));
        }
        if !d.repeatable && self.done.contains(a) {
            return Some(format!("activity '{a}' is done and not repeatable"));
        }
        if let Some(c) = &d.requires {
            if !c.eval(g, v) {
                return Some(format!("activity '{a}': its requires condition does not hold ({})", c.raw()));
            }
        }
        None
    }

    pub fn start(&mut self, a: &str, g: &mut Gameplay, v: &WorldView, o: &mut Out) -> Result<(), String> {
        self.start_named(a, "", g, v, o)
    }

    /// Start an activity, with the name its leaderboard entry will carry.
    pub fn start_named(&mut self, a: &str, name: &str, g: &mut Gameplay, v: &WorldView, o: &mut Out) -> Result<(), String> {
        if let Some(e) = self.why_not(a, g, v) {
            return Err(e);
        }
        let Some(d) = self.defs.get(a).cloned() else { return Err(format!("no activity '{a}'")) };
        let mut run = Run { id: a.into(), name: name.into(), reached: vec![false; d.points.len()], ..Run::default() };
        if d.kind == Kind::Collection && !d.item.is_empty() {
            run.baseline = g.inventory.count(&d.item);
        }
        let mut actions = d.on_start.clone();
        if d.kind == Kind::Delivery && d.pickup.is_none() {
            run.picked_up = true;
            if !d.item.is_empty() {
                actions.push(Action::GiveItem { item: d.item.clone(), count: 1 });
                run.given = true;
            }
        }
        self.records.entry(a.into()).or_default().attempts += 1;
        self.active = Some(a.into());
        self.run = Some(run);
        o.event("activity_started", json!({"id": a, "name": d.name, "kind": d.kind, "time_limit": d.time_limit, "opponents": d.opponents, "laps": d.laps}));
        // actions run now: we have the game state
        g.run_actions(&actions, v, o);
        Ok(())
    }

    /// Stop the running activity as failed.
    pub fn fail(&mut self, reason: &str, o: &mut Out) -> bool {
        let Some(run) = self.run.take() else { return false };
        self.active = None;
        o.event("activity_failed", json!({"id": run.id, "reason": reason, "time": round2(run.elapsed), "score": run.score}));
        if let Some(d) = self.defs.get(&run.id) {
            let a = d.on_fail.clone();
            if run.given {
                // the goods go back: starting and aborting deliveries must not fill the bag
                let item = d.item.clone();
                self.pending.push(vec![Action::If { cond: Cond::carrying(&item), then: vec![Action::TakeItem { item, count: 1 }], otherwise: vec![] }]);
            }
            self.queue(&a);
        }
        true
    }

    pub fn abort(&mut self, o: &mut Out) -> bool {
        self.fail("aborted", o)
    }

    fn complete(&mut self, o: &mut Out) {
        let Some(run) = self.run.take() else { return };
        self.active = None;
        let Some(d) = self.defs.get(&run.id).cloned() else { return };
        let time = round2(run.elapsed);
        let score = round2(run.score);
        let medal = d.medal(time, score);
        let by = d.medal_by();
        let rec = self.records.entry(run.id.clone()).or_default();
        rec.completions += 1;
        let new_record = match by {
            MedalBy::Time => rec.best_time.is_none_or(|b| time < b),
            MedalBy::Score => rec.best_score.is_none_or(|b| score > b),
        };
        rec.best_time = Some(rec.best_time.map_or(time, |b| b.min(time)));
        rec.best_score = Some(rec.best_score.map_or(score, |b| b.max(score)));
        if medal_rank(medal) > medal_rank(&rec.best_medal) {
            rec.best_medal = medal.into();
        }
        let name = if !run.name.is_empty() { run.name.clone() } else if self.player_name.is_empty() { "Player".into() } else { self.player_name.clone() };
        let board = self.leaderboards.entry(run.id.clone()).or_default();
        board.push(Entry { name, time, score, medal: medal.into() });
        match by {
            MedalBy::Time => board.sort_by(|a, b| a.time.total_cmp(&b.time)),
            MedalBy::Score => board.sort_by(|a, b| b.score.total_cmp(&a.score)),
        }
        // the newest equal result ranks after older ones (stable sort): find it from the end
        let rank = board.iter().rposition(|e| e.time == time && e.score == score).map(|i| i + 1);
        board.truncate(LEADERBOARD);
        let rank = rank.filter(|r| *r <= LEADERBOARD);
        self.done.insert(run.id.clone());
        o.event("activity_completed", json!({"id": run.id, "name": d.name, "medal": medal, "time": time, "score": score, "new_record": new_record, "rank": rank}));
        let rewards = match medal {
            "gold" => d.rewards.gold.clone(),
            "silver" => d.rewards.silver.clone(),
            "bronze" => d.rewards.bronze.clone(),
            _ => vec![],
        };
        self.queue(&rewards);
        self.queue(&d.on_complete);
    }

    /// Advance the running activity (no actions run here).
    pub fn advance(&mut self, dt: f64, v: &WorldView, g: &Gameplay, o: &mut Out) {
        let Some(id) = self.active.clone() else { return };
        let Some(d) = self.defs.get(&id) else {
            self.active = None;
            self.run = None;
            return;
        };
        let Some(run) = self.run.as_mut() else {
            self.active = None;
            return;
        };
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        run.elapsed += dt;
        let pos = v.player_pos;
        let mut done = false;
        let mut failed: Option<&'static str> = None;
        let events = v.engine_events.iter().chain(o.events.iter());
        match d.kind {
            Kind::Race | Kind::TimeTrial => {
                if d.in_vehicle && !v.player_in_vehicle {
                    run.grace += dt;
                    if run.grace > VEHICLE_GRACE {
                        failed = Some("left_vehicle");
                    }
                } else {
                    run.grace = 0.0;
                }
                if let Some(cp) = d.checkpoints.get(run.checkpoint) {
                    if near(pos, *cp, d.checkpoint_radius) && (!d.in_vehicle || v.player_in_vehicle) {
                        let idx = run.checkpoint;
                        run.checkpoint += 1;
                        if run.checkpoint >= d.checkpoints.len() {
                            run.checkpoint = 0;
                            run.lap += 1;
                            if run.lap >= d.laps {
                                done = true;
                            }
                        }
                        o.event("checkpoint_passed", json!({"id": id, "index": idx, "of": d.checkpoints.len(), "lap": run.lap.min(d.laps.saturating_sub(1)) + 1, "laps": d.laps, "time": round2(run.elapsed)}));
                    }
                }
            }
            Kind::Delivery => {
                if !run.picked_up {
                    if let Some(p) = d.pickup {
                        if near(pos, p, d.checkpoint_radius) {
                            run.picked_up = true;
                            if !d.item.is_empty() {
                                run.given = true;
                                let a = [Action::GiveItem { item: d.item.clone(), count: 1 }];
                                if self.pending.len() < MAX_PENDING {
                                    self.pending.push(a.to_vec());
                                }
                            }
                            o.event("activity_progress", json!({"id": id, "stage": "picked_up"}));
                        }
                    }
                } else if let Some(p) = d.dropoff {
                    // the item is given through pending actions at the end of the frame: check from the next
                    if !d.item.is_empty() && run.elapsed > dt && g.inventory.count(&d.item) == 0 && !g.inventory.waiting.contains_key(&d.item) && self.pending.is_empty() {
                        failed = Some("lost_item");
                    } else if near(pos, p, d.checkpoint_radius) {
                        if !d.item.is_empty() {
                            let a = [Action::TakeItem { item: d.item.clone(), count: 1 }];
                            if self.pending.len() < MAX_PENDING {
                                self.pending.push(a.to_vec());
                            }
                        }
                        done = true;
                    }
                }
            }
            Kind::Collection => {
                if !d.points.is_empty() {
                    let need = if d.count > 0 { d.count } else { d.points.len() as u32 };
                    for (i, p) in d.points.iter().enumerate() {
                        if !run.reached.get(i).copied().unwrap_or(true) && near(pos, *p, d.checkpoint_radius) {
                            if let Some(x) = run.reached.get_mut(i) {
                                *x = true;
                            }
                            run.count += 1;
                            o.event("activity_progress", json!({"id": id, "index": i, "count": run.count, "of": need}));
                        }
                    }
                    done = run.count >= need;
                } else {
                    let have = g.inventory.count(&d.item).saturating_sub(run.baseline);
                    if have != run.count {
                        run.count = have;
                        o.event("activity_progress", json!({"id": id, "count": have, "of": d.count}));
                    }
                    done = have >= d.count;
                }
            }
            Kind::Survival => {
                if let Some(a) = d.area {
                    if d.area_radius > 0.0 && dist2d(pos, a) > d.area_radius {
                        run.grace += dt;
                        if run.grace > AREA_GRACE {
                            failed = Some("left_area");
                        }
                    } else {
                        run.grace = 0.0;
                    }
                }
                for e in events {
                    for r in &d.scoring {
                        if r.event == e.kind && event_matches(&e.data, r.matching.as_ref()) {
                            run.score = super::finite(run.score + r.points);
                        }
                    }
                }
                done = run.elapsed >= d.seconds;
            }
            Kind::Hunt => {
                let m = json!({"tag": d.tag});
                for e in events {
                    if e.kind == "actor_killed" && event_matches(&e.data, Some(&m)) {
                        run.count += 1;
                    }
                }
            }
            Kind::Custom => {
                let before = run.score;
                for e in events {
                    for r in &d.scoring {
                        if r.event == e.kind && event_matches(&e.data, r.matching.as_ref()) {
                            run.score = super::finite(run.score + r.points);
                        }
                    }
                }
                if run.score != before {
                    o.event("activity_progress", json!({"id": id, "score": run.score, "target": d.target_score}));
                }
                if d.target_score.is_some_and(|t| run.score >= t) {
                    done = true;
                }
            }
        }
        if d.kind == Kind::Hunt {
            // count changes are reported here (the event loop above borrowed the output)
            let prev = run.score as u32;
            if run.count != prev {
                run.score = run.count as f64;
                o.event("activity_progress", json!({"id": id, "count": run.count, "of": d.count}));
            }
            done = run.count >= d.count;
        }
        if !done && failed.is_none() {
            if let Some(t) = d.time_limit {
                if run.elapsed >= t {
                    if d.kind == Kind::Custom && d.target_score.is_none() {
                        done = true;
                    } else {
                        failed = Some("out_of_time");
                    }
                }
            }
            if g.combat.player.dead {
                failed = Some("player_died");
            } else if d.fail_if.as_ref().is_some_and(|c| c.eval(g, v)) {
                failed = Some("fail_condition");
            }
        }
        if let Some(r) = failed {
            self.fail(r, o);
        } else if done {
            self.complete(o);
        }
    }

    /// Advance, then run queued actions through `g` (the framework calls this with the activities out of `g`).
    pub fn tick(&mut self, dt: f64, v: &WorldView, g: &mut Gameplay, o: &mut Out) {
        self.advance(dt, v, g, o);
        for _ in 0..4 {
            let pending = std::mem::take(&mut self.pending);
            if pending.is_empty() {
                break;
            }
            for a in pending {
                g.run_actions(&a, v, o);
            }
        }
    }

    pub fn is_active(&self, a: &str) -> bool {
        self.active.as_deref() == Some(a)
    }

    pub fn is_done(&self, a: &str) -> bool {
        self.done.contains(a)
    }

    /// The running activity for the HUD.
    pub fn hud(&self, v: &WorldView) -> Option<Value> {
        let run = self.run.as_ref()?;
        let d = self.defs.get(&run.id)?;
        let mut h = json!({"id": run.id, "name": d.name, "kind": d.kind, "elapsed": round2(run.elapsed), "score": run.score, "count": run.count});
        if let Some(t) = d.time_limit {
            h["time_left"] = json!(round2((t - run.elapsed).max(0.0)));
        }
        let marker = match d.kind {
            Kind::Race | Kind::TimeTrial => {
                h["checkpoint"] = json!(run.checkpoint + 1);
                h["of"] = json!(d.checkpoints.len());
                h["lap"] = json!((run.lap + 1).min(d.laps));
                h["laps"] = json!(d.laps);
                d.checkpoints.get(run.checkpoint).copied()
            }
            Kind::Delivery => {
                h["stage"] = json!(if run.picked_up { "dropoff" } else { "pickup" });
                if run.picked_up { d.dropoff } else { d.pickup }
            }
            Kind::Collection => {
                h["of"] = json!(if d.count > 0 { d.count as usize } else { d.points.len() });
                d.points.iter().enumerate().filter(|(i, _)| !run.reached.get(*i).copied().unwrap_or(true)).map(|(_, p)| *p).min_by(|a, b| dist2d(*a, v.player_pos).total_cmp(&dist2d(*b, v.player_pos)))
            }
            Kind::Survival => {
                h["time_left"] = json!(round2((d.seconds - run.elapsed).max(0.0)));
                d.area
            }
            Kind::Hunt => {
                h["of"] = json!(d.count);
                None
            }
            Kind::Custom => {
                h["target"] = json!(d.target_score);
                None
            }
        };
        if let Some(m) = marker {
            h["marker"] = json!(m);
            h["distance"] = json!((dist2d(m, v.player_pos) * 10.0).round() / 10.0);
        }
        Some(h)
    }

    pub fn summary(&self) -> Value {
        json!({
            "active": self.hud(&WorldView::empty()),
            "done": self.done,
            "records": self.records,
        })
    }
}

/// One frame with the activities put back into `g` before their actions run (so a reward can
/// start another activity). The glue may call this instead of the framework's take-out-and-tick.
pub fn activities_tick(g: &mut Gameplay, dt: f64, view: &WorldView, out: &mut Out) {
    let mut acts = std::mem::take(&mut g.activities);
    acts.advance(dt, view, g, out);
    g.activities = acts;
    for _ in 0..4 {
        let pending = std::mem::take(&mut g.activities.pending);
        if pending.is_empty() {
            break;
        }
        for a in pending {
            g.run_actions(&a, view, out);
        }
    }
}

/// Start an activity for a mission or another action: it takes over from one that is running
/// (which ends as aborted), so a mission's delivery is not refused because of a race.
pub fn start_from_action(g: &mut Gameplay, id: &str, view: &WorldView, out: &mut Out) -> Result<(), String> {
    let mut acts = std::mem::take(&mut g.activities);
    let running = acts.active.take();
    let mut r = Err(format!("activity '{id}' is already running"));
    let mut dropped = vec![];
    if running.as_deref() != Some(id) {
        // would it start if nothing else ran?
        r = match acts.why_not(id, g, view) {
            Some(e) => Err(e),
            None => {
                acts.active = running.clone();
                if running.is_some() {
                    acts.fail("replaced", out);
                    dropped = std::mem::take(&mut acts.pending);
                }
                Ok(())
            }
        };
    }
    if r.is_err() {
        acts.active = running;
    }
    g.activities = acts;
    r?;
    for a in dropped {
        g.run_actions(&a, view, out);
    }
    let mut acts = std::mem::take(&mut g.activities);
    let r = acts.start(id, g, view, out);
    g.activities = acts;
    r
}

pub fn ops() -> Vec<OpSpec> {
    vec![
        OpSpec {
            name: "activity_start",
            doc: "Start a side activity by id (only one runs at a time). Checks it is enabled, repeatable or not done yet, and its requires condition.",
            params: const { &[p("id", "str", true, "Activity id."), p("name", "str", false, "Name for the leaderboard entry."), p("near", "bool", false, "Also require the player to be at its start marker.")] },
            returns: "{started, hud}",
        },
        OpSpec { name: "activity_abort", doc: "Stop the running activity (it counts as failed with reason 'aborted').", params: &[], returns: "{aborted}" },
        OpSpec { name: "activity_state", doc: "The running activity: time, time left, checkpoint or count, score and the next marker.", params: &[], returns: "{active: {id, kind, elapsed, time_left?, marker?, distance?, ...} | null}" },
        OpSpec {
            name: "activity_list",
            doc: "Every activity with its kind, start marker, whether it can start now (and why not), best results, attempts and leaderboard.",
            params: &[],
            returns: "{activities: [{id, name, kind, start, available, reason, record, leaderboard}]}",
        },
    ]
}

pub fn call(g: &mut Gameplay, op: &str, p: &Value, v: &WorldView, o: &mut Out) -> Result<Value, String> {
    match op {
        "activity_start" => {
            let id = p.get("id").and_then(|x| x.as_str()).ok_or("id is required")?;
            let name = p.get("name").and_then(|x| x.as_str()).unwrap_or("");
            if p.get("near").and_then(|x| x.as_bool()).unwrap_or(false) {
                if let Some(d) = g.activities.defs.get(id) {
                    if let Some(s) = d.start {
                        if dist2d(s, v.player_pos) > d.start_radius {
                            return Err(format!("activity '{id}': the player is {:.1} m from its start (radius {})", dist2d(s, v.player_pos), d.start_radius));
                        }
                    }
                }
            }
            let mut acts = std::mem::take(&mut g.activities);
            let r = acts.start_named(id, name, g, v, o);
            g.activities = acts;
            r?;
            Ok(json!({"started": true, "hud": g.activities.hud(v)}))
        }
        "activity_abort" => {
            let ok = g.activities.abort(o);
            let pending = std::mem::take(&mut g.activities.pending);
            for a in pending {
                g.run_actions(&a, v, o);
            }
            Ok(json!({"aborted": ok}))
        }
        "activity_state" => Ok(json!({"active": g.activities.hud(v)})),
        "activity_list" => {
            let a = &g.activities;
            Ok(json!({"activities": a.defs.values().map(|d| {
                let why = a.why_not(&d.id, g, v);
                json!({"id": d.id, "name": d.name, "kind": d.kind, "description": d.description, "start": d.start, "start_radius": d.start_radius,
                       "available": why.is_none(), "reason": why, "done": a.is_done(&d.id), "active": a.is_active(&d.id),
                       "record": a.records.get(&d.id), "leaderboard": a.leaderboards.get(&d.id).cloned().unwrap_or_default()})
            }).collect::<Vec<_>>()}))
        }
        _ => Err(format!("no activities op '{op}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defs() -> Value {
        json!([
            {"id": "race", "kind": "race", "checkpoints": [[10, 0, 0], [20, 0, 0]], "checkpoint_radius": 2, "laps": 2,
             "medals": {"gold": 5, "silver": 10, "bronze": 20}, "rewards": {"gold": [{"do": "add", "var": "golds", "amount": 1}], "silver": [{"do": "add", "var": "silvers", "amount": 1}]},
             "on_complete": [{"do": "add", "var": "races", "amount": 1}]},
            {"id": "pizza", "kind": "delivery", "pickup": [0, 0, 0], "dropoff": [50, 0, 0], "item": "pizza", "time_limit": 30, "checkpoint_radius": 2},
            {"id": "tags", "kind": "collection", "points": [[5, 0, 0], [-5, 0, 0]], "checkpoint_radius": 1, "repeatable": false},
            {"id": "bounty", "kind": "hunt", "tag": "target", "count": 2, "requires": {"flag": "licensed"}},
            {"id": "stunts", "kind": "custom", "time_limit": 10, "scoring": [{"event": "jump", "points": 50}, {"event": "near_miss", "where": {"kind": "bus"}, "points": 10}]},
            {"id": "roof", "kind": "survival", "seconds": 3, "area": [0, 0, 0], "area_radius": 5}
        ])
    }

    fn setup() -> Gameplay {
        let mut g = Gameplay::default();
        g.define(&json!({"activities": defs()})).unwrap();
        g
    }

    fn at(x: f64) -> WorldView<'static> {
        let mut w = WorldView::empty();
        w.player_pos = [x, 0.0, 0.0];
        w
    }

    fn step(g: &mut Gameplay, x: f64, dt: f64, out: &mut Out) {
        activities_tick(g, dt, &at(x), out);
    }

    #[test]
    fn parses_and_explains_errors() {
        let g = setup();
        assert_eq!(g.activities.defs.len(), 6);
        assert_eq!(g.activities.defs["stunts"].medal_by(), MedalBy::Score);
        let mut a = Activities::default();
        let e = a.define(&json!([{"id": "r", "kind": "race"}])).unwrap_err();
        assert!(e.contains("activity 'r'") && e.contains("checkpoints"), "{e}");
        assert!(a.define(&json!([{"id": "r", "kind": "drift"}])).unwrap_err().contains("time_trial"));
        assert!(a.define(&json!([{"id": "r"}])).unwrap_err().contains("needs a kind"));
        let e = a.define(&json!({"r": {"kind": "hunt", "tag": "x", "count": 1, "medals": {"gold": 30, "silver": 10}}})).unwrap_err();
        assert!(e.contains("gold <= silver"), "{e}");
        assert!(a.define(&json!([{"id": "r", "kind": "hunt", "tag": "x", "count": 1, "lap": 2}])).unwrap_err().contains("lap"));
    }

    #[test]
    fn race_laps_medals_rewards_and_leaderboard() {
        let mut g = setup();
        let mut out = Out::default();
        call(&mut g, "activity_start", &json!({"id": "race", "name": "Ana"}), &at(0.0), &mut out).unwrap();
        assert!(g.activities.is_active("race"));
        assert!(call(&mut g, "activity_start", &json!({"id": "pizza"}), &at(0.0), &mut out).unwrap_err().contains("running"));
        // passing checkpoint 2 first does nothing (order matters)
        step(&mut g, 20.0, 1.0, &mut out);
        assert_eq!(g.activities.run.as_ref().unwrap().checkpoint, 0);
        for x in [10.0, 20.0, 10.0, 20.0] {
            step(&mut g, x, 1.0, &mut out);
        }
        assert!(!g.activities.is_active("race") && g.activities.is_done("race"));
        let c = out.events.iter().find(|e| e.kind == "activity_completed").unwrap();
        assert_eq!(c.data["medal"], json!("gold")); // 5 s
        assert_eq!(out.events.iter().filter(|e| e.kind == "checkpoint_passed").count(), 4);
        assert_eq!(g.num("golds"), 1.0);
        assert_eq!(g.num("silvers"), 0.0);
        assert_eq!(g.num("races"), 1.0);
        // a slower second run: silver, rank 2
        let mut out = Out::default();
        call(&mut g, "activity_start", &json!({"id": "race"}), &at(0.0), &mut out).unwrap();
        for x in [0.0, 0.0, 10.0, 20.0, 10.0, 20.0] {
            step(&mut g, x, 1.5, &mut out);
        }
        let c = out.events.iter().find(|e| e.kind == "activity_completed").unwrap();
        assert_eq!(c.data["medal"], json!("silver"));
        assert_eq!(c.data["rank"], json!(2));
        assert_eq!(c.data["new_record"], json!(false));
        let r = &g.activities.records["race"];
        assert_eq!((r.attempts, r.completions, r.best_time, r.best_medal.as_str()), (2, 2, Some(5.0), "gold"));
        assert_eq!(g.activities.leaderboards["race"][0].name, "Ana");
    }

    #[test]
    fn delivery_gives_and_takes_item_and_times_out() {
        let mut g = setup();
        let mut out = Out::default();
        call(&mut g, "activity_start", &json!({"id": "pizza"}), &at(0.0), &mut out).unwrap();
        step(&mut g, 0.0, 1.0, &mut out);
        assert_eq!(g.inventory.count("pizza"), 1);
        step(&mut g, 25.0, 1.0, &mut out);
        step(&mut g, 50.0, 1.0, &mut out);
        assert_eq!(g.inventory.count("pizza"), 0);
        assert!(g.activities.is_done("pizza"));
        // too slow
        let mut out = Out::default();
        call(&mut g, "activity_start", &json!({"id": "pizza"}), &at(0.0), &mut out).unwrap();
        step(&mut g, 0.0, 1.0, &mut out);
        for _ in 0..40 {
            step(&mut g, 25.0, 1.0, &mut out);
        }
        let f = out.events.iter().find(|e| e.kind == "activity_failed").unwrap();
        assert_eq!(f.data["reason"], json!("out_of_time"));
    }

    #[test]
    fn collection_any_order_and_not_repeatable() {
        let mut g = setup();
        let mut out = Out::default();
        call(&mut g, "activity_start", &json!({"id": "tags"}), &at(0.0), &mut out).unwrap();
        step(&mut g, -5.0, 1.0, &mut out);
        step(&mut g, 5.0, 1.0, &mut out);
        assert!(g.activities.is_done("tags"));
        assert_eq!(out.events.iter().filter(|e| e.kind == "activity_progress").count(), 2);
        assert!(call(&mut g, "activity_start", &json!({"id": "tags"}), &at(0.0), &mut out).unwrap_err().contains("not repeatable"));
    }

    #[test]
    fn hunt_counts_kills_and_requires() {
        let mut g = setup();
        let mut out = Out::default();
        assert!(call(&mut g, "activity_start", &json!({"id": "bounty"}), &at(0.0), &mut out).unwrap_err().contains("requires"));
        g.vars.insert("licensed".into(), json!(true));
        call(&mut g, "activity_start", &json!({"id": "bounty"}), &at(0.0), &mut out).unwrap();
        let evs = [
            GameEvent::new("actor_killed", json!({"id": 1, "tags": ["target"]})),
            GameEvent::new("actor_killed", json!({"id": 2, "tags": ["civilian"]})),
        ];
        let mut w = at(0.0);
        w.engine_events = &evs;
        activities_tick(&mut g, 0.1, &w, &mut out);
        assert_eq!(g.activities.run.as_ref().unwrap().count, 1);
        // a kill raised by another system earlier in the same update counts too
        let mut out2 = Out::default();
        out2.event("actor_killed", json!({"id": 3, "tags": ["target", "enemy"]}));
        activities_tick(&mut g, 0.1, &at(0.0), &mut out2);
        assert!(g.activities.is_done("bounty"));
    }

    #[test]
    fn custom_scores_events_until_time_and_survival() {
        let mut g = setup();
        let mut out = Out::default();
        call(&mut g, "activity_start", &json!({"id": "stunts"}), &at(0.0), &mut out).unwrap();
        let evs = [GameEvent::new("jump", json!({})), GameEvent::new("near_miss", json!({"kind": "bus"})), GameEvent::new("near_miss", json!({"kind": "car"}))];
        let mut w = at(0.0);
        w.engine_events = &evs;
        activities_tick(&mut g, 1.0, &w, &mut out);
        assert_eq!(g.activities.run.as_ref().unwrap().score, 60.0);
        for _ in 0..10 {
            step(&mut g, 0.0, 1.0, &mut out);
        }
        let c = out.events.iter().find(|e| e.kind == "activity_completed").unwrap();
        assert_eq!((c.data["score"].clone(), c.data["medal"].clone()), (json!(60.0), json!("complete")));
        // survival: leaving the area too long fails
        let mut out = Out::default();
        call(&mut g, "activity_start", &json!({"id": "roof"}), &at(0.0), &mut out).unwrap();
        step(&mut g, 0.0, 1.0, &mut out);
        step(&mut g, 0.0, 1.0, &mut out);
        step(&mut g, 0.0, 1.5, &mut out);
        assert!(g.activities.is_done("roof"));
        call(&mut g, "activity_start", &json!({"id": "roof"}), &at(0.0), &mut out).unwrap();
        for _ in 0..3 {
            step(&mut g, 50.0, 0.9, &mut out);
        }
        assert!(g.activities.is_active("roof"));
        g.combat.player.dead = true;
        step(&mut g, 0.0, 0.1, &mut out);
        assert_eq!(out.events.iter().rev().find(|e| e.kind == "activity_failed").unwrap().data["reason"], json!("player_died"));
    }

    #[test]
    fn framework_tick_ops_and_save_round_trip() {
        let mut g = setup();
        let mut out = Out::default();
        // start through an action, progress through Gameplay::tick (activities taken out)
        g.run_actions(&[Action::StartActivity { activity: "tags".into() }], &at(0.0), &mut out);
        assert!(g.activities.is_active("tags"));
        g.tick(0.1, &at(5.0), &mut out);
        let st = call(&mut g, "activity_state", &json!({}), &at(5.0), &mut out).unwrap();
        assert_eq!(st["active"]["count"], json!(1));
        assert_eq!(st["active"]["marker"], json!([-5.0, 0.0, 0.0]));
        let s = serde_json::to_value(&g.activities).unwrap();
        let back: Activities = serde_json::from_value(s).unwrap();
        assert_eq!(back.defs, g.activities.defs);
        assert_eq!(back.run, g.activities.run);
        let r = call(&mut g, "activity_abort", &json!({}), &at(0.0), &mut out).unwrap();
        assert_eq!(r["aborted"], json!(true));
        assert!(out.events.iter().any(|e| e.kind == "activity_failed" && e.data["reason"] == json!("aborted")));
        let l = call(&mut g, "activity_list", &json!({}), &at(0.0), &mut out).unwrap();
        assert_eq!(l["activities"].as_array().unwrap().len(), 6);
        assert!(call(&mut g, "activity_start", &json!({"id": "race", "near": true}), &at(0.0), &mut out).is_ok());
        assert!(call(&mut g, "activity_nope", &json!({}), &at(0.0), &mut out).is_err());
    }
}
