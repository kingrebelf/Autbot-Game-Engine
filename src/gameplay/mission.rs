//! Mission graphs: a mission is a set of named nodes joined by `next` links. The engine walks the
//! graph as the player plays. Designers and agents write missions as JSON (a file in `missions/`,
//! or the `create_mission` tool) and change them while the game runs; nothing is compiled.
//!
//! ```json
//! {"id": "meet_contact", "title": "Meet the Contact", "start": "go",
//!  "nodes": {
//!   "go":    {"type": "objective", "text": "Meet Ruth at the diner", "goals": [{"reach": [120, 0, -40], "radius": 6}], "next": "intro"},
//!   "intro": {"type": "cinematic", "name": "diner_intro", "seconds": 6, "next": "talk"},
//!   "talk":  {"type": "dialogue", "lines": [{"speaker": "Ruth", "text": "The driver needs help. Are you in?"}],
//!             "choices": [{"text": "Help the driver", "next": "chase", "actions": [{"do": "faction", "faction": "drivers", "amount": 10}]},
//!                         {"text": "Walk away", "next": "lose_trust"}]},
//!   "chase": {"type": "objective", "text": "Reach the garage", "goals": [{"reach": [400, 0, 90], "radius": 8}], "time_limit": 120, "next": "safe"},
//!   "lose_trust": {"type": "action", "actions": [{"do": "reputation", "axis": "ruth_trust", "amount": -20}], "next": "new_job"},
//!   "new_job": {"type": "objective", "text": "Find other work", "goals": [{"event": "job_taken"}], "next": "safe"},
//!   "safe":  {"type": "checkpoint", "save": true, "next": "done"},
//!   "done":  {"type": "end", "outcome": "finished", "actions": [{"do": "money", "amount": 500}]}
//!  }}
//! ```
//!
//! Node types: `objective` (goals to meet), `dialogue` (lines, then choices), `branch` (first true
//! condition wins), `action` (do things), `wait`, `checkpoint` (retry point, optional save),
//! `cinematic` (raises `cinematic_started` and waits for its length or `cinematic_finished`),
//! `random` (weighted pick), `fail` and `end`.
//!
//! Goals: `reach` a point, `reach_actor` (an actor with a tag), `event` (any game or engine event,
//! optionally matching `where` fields, `count` times), `kill` (actors with a tag), `item` (carry
//! `count`), `interact` (an interaction id), `when` (a condition), `survive` (seconds).

use super::cond::Cond;
use super::{check_id, dist2d, Action, Effect, GameEvent, Gameplay, Out, WorldView};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// A node may hand over to the next one at most this many times in one frame (a loop of
/// instant nodes would otherwise hang the game).
const MAX_STEPS_PER_FRAME: usize = 64;
/// Journal entries kept.
const MAX_JOURNAL: usize = 300;
/// Missions running at once.
pub const MAX_ACTIVE: usize = 32;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Mission {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// story, side, activity... (shown in the journal; free text).
    #[serde(default)]
    pub category: String,
    /// Who gives it (a contact or NPC name, for the journal).
    #[serde(default)]
    pub giver: String,
    /// The mission can start only while this holds (for example `{"mission": "intro"}`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<Cond>,
    /// Hidden until an `unlock_mission` action.
    #[serde(default)]
    pub locked: bool,
    /// Can be played again after it ends.
    #[serde(default)]
    pub repeatable: bool,
    /// Starts by itself as soon as this holds and the mission is available (for example the player
    /// walking into a marker: `{"near": [x, y, z], "radius": 4}`, or `true` to start at once).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_when: Option<Cond>,
    /// The first node.
    pub start: String,
    pub nodes: BTreeMap<String, NodeDef>,
    /// Fails the mission whenever one of these holds (the target dies, the player is spotted...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fail_if: Vec<FailRule>,
    /// Seconds for the whole mission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_limit: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_start: Vec<Action>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_fail: Vec<Action>,
    /// Run when it ends, whichever ending (each `end` node has its own actions too).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_complete: Vec<Action>,
    /// Where `retry` starts again: the last checkpoint (default), the start, or nowhere.
    #[serde(default)]
    pub retry: Retry,
    /// Editor data (node positions in the visual mission editor); the game ignores it.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub editor: Value,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Retry {
    #[default]
    Checkpoint,
    Start,
    None,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FailRule {
    #[serde(rename = "if")]
    pub cond: Cond,
    #[serde(default)]
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum NodeDef {
    Objective {
        text: String,
        #[serde(default)]
        goals: Vec<Goal>,
        /// all (default): every goal; any: the first goal met wins (and its own `next`, if it has one).
        #[serde(default)]
        mode: GoalMode,
        #[serde(default)]
        next: Option<String>,
        /// Run when the objective starts.
        #[serde(default)]
        actions: Vec<Action>,
        #[serde(default)]
        on_complete: Vec<Action>,
        #[serde(default)]
        time_limit: Option<f64>,
        /// Node to go to when time runs out (default: the mission fails).
        #[serde(default)]
        on_timeout: Option<String>,
        #[serde(default)]
        fail_if: Vec<FailRule>,
        /// Show the goal's position on the HUD and minimap.
        #[serde(default = "yes")]
        marker: bool,
    },
    Dialogue {
        #[serde(default)]
        lines: Vec<Line>,
        #[serde(default)]
        choices: Vec<Choice>,
        /// Where to go after the lines when there are no choices.
        #[serde(default)]
        next: Option<String>,
        /// Pick choice `default_choice` after this many seconds of waiting (timed decisions).
        #[serde(default)]
        choice_seconds: Option<f64>,
        #[serde(default)]
        default_choice: usize,
    },
    Branch {
        cases: Vec<Case>,
        #[serde(default, rename = "else")]
        otherwise: Option<String>,
    },
    Action {
        actions: Vec<Action>,
        next: String,
    },
    Wait {
        seconds: f64,
        next: String,
    },
    Checkpoint {
        #[serde(default)]
        name: String,
        /// Also write a save game (slot `checkpoint`).
        #[serde(default)]
        save: bool,
        next: String,
    },
    Cinematic {
        #[serde(default)]
        name: String,
        seconds: f64,
        #[serde(default)]
        actions: Vec<Action>,
        #[serde(default = "yes")]
        skippable: bool,
        next: String,
    },
    Random {
        options: Vec<RandomOption>,
    },
    Fail {
        #[serde(default)]
        reason: String,
    },
    End {
        #[serde(default)]
        outcome: String,
        #[serde(default)]
        actions: Vec<Action>,
    },
}

fn yes() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GoalMode {
    #[default]
    All,
    Any,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Line {
    #[serde(default)]
    pub speaker: String,
    pub text: String,
    /// How long the line stays up (default from its length).
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Emotion or delivery note for voice and face (passed on in the `dialogue_line` event).
    #[serde(default)]
    pub mood: String,
    /// Recorded or generated voice clip to play.
    #[serde(default)]
    pub voice: String,
}

impl Line {
    pub fn duration(&self) -> f64 {
        self.seconds.unwrap_or(1.5 + self.text.chars().count() as f64 * 0.055).clamp(0.2, 60.0)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub text: String,
    pub next: String,
    /// Offered only while this holds.
    #[serde(default, rename = "if", skip_serializing_if = "Option::is_none")]
    pub cond: Option<Cond>,
    #[serde(default)]
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Case {
    #[serde(rename = "if")]
    pub cond: Cond,
    pub next: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RandomOption {
    #[serde(default = "one_f")]
    pub weight: f64,
    pub next: String,
}

fn one_f() -> f64 {
    1.0
}
fn one_u() -> u32 {
    1
}
fn five() -> f64 {
    5.0
}

/// One goal of an objective. Exactly one of `reach`, `reach_actor`, `event`, `kill`, `item`,
/// `interact`, `when` or `survive`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Goal {
    /// Shown under the objective (default made from the goal).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach_actor: Option<String>,
    #[serde(default = "five")]
    pub radius: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    /// Fields the event's data must have (`{"tag": "target"}` also matches a `tags` list).
    #[serde(default, rename = "where", skip_serializing_if = "Option::is_none")]
    pub matching: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interact: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<Cond>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub survive: Option<f64>,
    #[serde(default = "one_u")]
    pub count: u32,
    /// In `any` mode, where to go when this goal is the one met.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// Not needed to complete the objective (shown as a bonus; sets `bonus_var` when met).
    #[serde(default)]
    pub optional: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bonus_var: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalKind {
    Reach,
    ReachActor,
    Event,
    Kill,
    Item,
    Interact,
    When,
    Survive,
}

impl Goal {
    /// The kinds this goal sets; a valid goal has exactly one.
    pub fn kinds(&self) -> Vec<GoalKind> {
        let mut k = vec![];
        if self.reach.is_some() {
            k.push(GoalKind::Reach);
        }
        if self.reach_actor.is_some() {
            k.push(GoalKind::ReachActor);
        }
        if self.event.is_some() {
            k.push(GoalKind::Event);
        }
        if self.kill.is_some() {
            k.push(GoalKind::Kill);
        }
        if self.item.is_some() {
            k.push(GoalKind::Item);
        }
        if self.interact.is_some() {
            k.push(GoalKind::Interact);
        }
        if self.when.is_some() {
            k.push(GoalKind::When);
        }
        if self.survive.is_some() {
            k.push(GoalKind::Survive);
        }
        k
    }

    pub fn kind(&self) -> Option<GoalKind> {
        let k = self.kinds();
        if k.len() == 1 { Some(k[0]) } else { None }
    }

    pub fn label(&self) -> String {
        if !self.text.is_empty() {
            return self.text.clone();
        }
        let n = if self.count > 1 { format!(" ({})", self.count) } else { String::new() };
        match self.kind() {
            Some(GoalKind::Reach) => "Reach the marker".into(),
            Some(GoalKind::ReachActor) => format!("Go to {}", self.reach_actor.as_deref().unwrap_or("")),
            Some(GoalKind::Event) => format!("{}{n}", self.event.as_deref().unwrap_or("").replace('_', " ")),
            Some(GoalKind::Kill) => format!("Take out {}{n}", self.kill.as_deref().unwrap_or("")),
            Some(GoalKind::Item) => format!("Get {}{n}", self.item.as_deref().unwrap_or("")),
            Some(GoalKind::Interact) => format!("Use {}", self.interact.as_deref().unwrap_or("")),
            Some(GoalKind::When) => "Make it happen".into(),
            Some(GoalKind::Survive) => format!("Survive {:.0} s", self.survive.unwrap_or(0.0)),
            None => "?".into(),
        }
    }

    /// Does this event count towards the goal?
    pub fn matches_event(&self, ev: &GameEvent) -> bool {
        match self.kind() {
            Some(GoalKind::Event) => self.event.as_deref() == Some(ev.kind.as_str()) && event_matches(&ev.data, self.matching.as_ref()),
            Some(GoalKind::Kill) => {
                ev.kind == "actor_killed" && event_matches(&ev.data, Some(&json!({"tag": self.kill.clone().unwrap_or_default()})))
            }
            Some(GoalKind::Interact) => ev.kind == "interacted" && ev.data.get("id").and_then(|v| v.as_str()) == self.interact.as_deref(),
            _ => false,
        }
    }
}

/// `where` matching: every key must be equal, or contained when the event's field is a list. The
/// key `tag` also looks in `tags`.
pub fn event_matches(data: &Value, matching: Option<&Value>) -> bool {
    let Some(m) = matching.and_then(|m| m.as_object()) else { return true };
    m.iter().all(|(k, want)| {
        let got = data.get(k).or_else(|| if k == "tag" { data.get("tags") } else { None });
        match got {
            Some(Value::Array(a)) => a.contains(want) || Some(&Value::Array(a.clone())) == Some(want),
            Some(v) => v == want || (v.as_f64().is_some() && v.as_f64() == want.as_f64()),
            None => false,
        }
    })
}

impl NodeDef {
    pub fn type_name(&self) -> &'static str {
        match self {
            NodeDef::Objective { .. } => "objective",
            NodeDef::Dialogue { .. } => "dialogue",
            NodeDef::Branch { .. } => "branch",
            NodeDef::Action { .. } => "action",
            NodeDef::Wait { .. } => "wait",
            NodeDef::Checkpoint { .. } => "checkpoint",
            NodeDef::Cinematic { .. } => "cinematic",
            NodeDef::Random { .. } => "random",
            NodeDef::Fail { .. } => "fail",
            NodeDef::End { .. } => "end",
        }
    }

    /// Every node this one can lead to, with what leads there.
    pub fn exits(&self) -> Vec<(String, String)> {
        let mut v = vec![];
        match self {
            NodeDef::Objective { goals, next, on_timeout, mode, .. } => {
                if let Some(n) = next {
                    v.push((n.clone(), "complete".into()));
                }
                if *mode == GoalMode::Any {
                    for (i, g) in goals.iter().enumerate() {
                        if let Some(n) = &g.next {
                            v.push((n.clone(), format!("goal {i}")));
                        }
                    }
                }
                if let Some(n) = on_timeout {
                    v.push((n.clone(), "timeout".into()));
                }
            }
            NodeDef::Dialogue { choices, next, .. } => {
                for (i, c) in choices.iter().enumerate() {
                    v.push((c.next.clone(), format!("choice {i}")));
                }
                if let Some(n) = next {
                    v.push((n.clone(), "after lines".into()));
                }
            }
            NodeDef::Branch { cases, otherwise } => {
                for (i, c) in cases.iter().enumerate() {
                    v.push((c.next.clone(), format!("case {i}")));
                }
                if let Some(n) = otherwise {
                    v.push((n.clone(), "else".into()));
                }
            }
            NodeDef::Action { next, .. } | NodeDef::Wait { next, .. } | NodeDef::Checkpoint { next, .. } | NodeDef::Cinematic { next, .. } => {
                v.push((next.clone(), "next".into()))
            }
            NodeDef::Random { options } => {
                for (i, o) in options.iter().enumerate() {
                    v.push((o.next.clone(), format!("option {i}")));
                }
            }
            NodeDef::Fail { .. } | NodeDef::End { .. } => {}
        }
        v
    }

    /// Every action list in the node, for the validator.
    pub fn actions(&self) -> Vec<&Action> {
        let mut v: Vec<&Action> = vec![];
        match self {
            NodeDef::Objective { actions, on_complete, .. } => {
                v.extend(actions.iter());
                v.extend(on_complete.iter());
            }
            NodeDef::Dialogue { choices, .. } => choices.iter().for_each(|c| v.extend(c.actions.iter())),
            NodeDef::Action { actions, .. } | NodeDef::Cinematic { actions, .. } | NodeDef::End { actions, .. } => v.extend(actions.iter()),
            _ => {}
        }
        v
    }
}

impl Mission {
    /// Parse a mission from JSON. `nodes` may be an object keyed by node id or a list of nodes
    /// with an `id` each; `start` defaults to the first node of a list.
    pub fn parse(v: &Value) -> Result<Mission, String> {
        let mut v = v.clone();
        if let Some(Value::Array(list)) = v.get("nodes").cloned() {
            let mut map = serde_json::Map::new();
            for (i, n) in list.into_iter().enumerate() {
                let mut n = n;
                let id = n.get("id").and_then(|x| x.as_str()).map(String::from).ok_or_else(|| format!("nodes[{i}] needs an 'id' when nodes is a list"))?;
                n.as_object_mut().map(|o| o.remove("id"));
                if i == 0 && v.get("start").is_none() {
                    v["start"] = json!(id);
                }
                if map.insert(id.clone(), n).is_some() {
                    return Err(format!("two nodes are called '{id}'"));
                }
            }
            v["nodes"] = Value::Object(map);
        }
        let m: Mission = serde_json::from_value(v).map_err(|e| format!("mission: {e}"))?;
        check_id("mission", &m.id)?;
        for k in m.nodes.keys() {
            check_id("node", k)?;
        }
        Ok(m)
    }

    pub fn display_title(&self) -> String {
        if self.title.is_empty() { self.id.replace('_', " ") } else { self.title.clone() }
    }
}

/// A saved copy of the game state (everything but the missions) to go back to on retry.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Checkpoint {
    pub node: String,
    pub name: String,
    pub state: Value,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AutoPlay {
    /// A person plays.
    #[default]
    Off,
    /// The engine plays: walks (teleports) to goals, takes choices from `auto_choices` (then the
    /// first offered), skips lines, waits and cinematics, and stands in for goals it cannot do itself.
    On,
}

/// A mission being played.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Run {
    pub mission: String,
    pub node: String,
    /// Seconds in the current node and in the mission.
    pub node_time: f64,
    pub elapsed: f64,
    pub entered: bool,
    /// Per goal of the current objective: events counted, met.
    pub progress: Vec<u32>,
    pub met: Vec<bool>,
    /// Dialogue: the line showing, how long it has shown, waiting for a choice.
    pub line: usize,
    pub line_time: f64,
    pub awaiting_choice: bool,
    pub choice: Option<usize>,
    /// A request to skip the current line, cinematic or wait.
    pub skip: bool,
    pub checkpoint: Option<Checkpoint>,
    /// Nodes visited, in order.
    pub path: Vec<String>,
    /// Choices made, as (node, choice index).
    pub choices: Vec<(String, usize)>,
    pub autoplay: AutoPlay,
    pub auto_choices: Vec<usize>,
    /// Goals the auto-player stood in for (not done for real).
    pub simulated: Vec<String>,
}

impl Default for Run {
    fn default() -> Self {
        Run {
            mission: String::new(),
            node: String::new(),
            node_time: 0.0,
            elapsed: 0.0,
            entered: false,
            progress: vec![],
            met: vec![],
            line: 0,
            line_time: 0.0,
            awaiting_choice: false,
            choice: None,
            skip: false,
            checkpoint: None,
            path: vec![],
            choices: vec![],
            autoplay: AutoPlay::Off,
            auto_choices: vec![],
            simulated: vec![],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Completion {
    pub outcome: String,
    pub time: f64,
    pub times: u32,
    pub path: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Failure {
    pub reason: String,
    pub time: f64,
    /// Where `retry` starts and the state it restores.
    pub retry: Option<Checkpoint>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct JournalEntry {
    pub time: f64,
    pub mission: String,
    pub kind: String,
    pub text: String,
}

/// Every mission the game knows and how far the player got.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Missions {
    pub defs: BTreeMap<String, Mission>,
    pub active: BTreeMap<String, Run>,
    pub completed: BTreeMap<String, Completion>,
    pub failed: BTreeMap<String, Failure>,
    pub unlocked: BTreeSet<String>,
    /// The mission the HUD follows (the latest started, unless the player picks another).
    pub focus: Option<String>,
    pub journal: Vec<JournalEntry>,
    pub rng: u64,
}

/// Restore point: the game state minus the missions themselves.
pub fn snapshot(g: &Gameplay) -> Value {
    let mut v = serde_json::to_value(g).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("missions");
        o.remove("time");
    }
    v
}

pub fn restore(g: &mut Gameplay, state: &Value) {
    if let Ok(mut back) = serde_json::from_value::<Gameplay>(state.clone()) {
        back.missions = std::mem::take(&mut g.missions);
        back.time = g.time;
        // definitions may have changed since the checkpoint (hot reload): keep the current ones
        back.inventory.defs = std::mem::take(&mut g.inventory.defs);
        back.economy.shops = std::mem::take(&mut g.economy.shops);
        back.reputation.factions = std::mem::take(&mut g.reputation.factions);
        back.law.crimes = std::mem::take(&mut g.law.crimes);
        back.combat.weapons = std::mem::take(&mut g.combat.weapons);
        back.property.defs = std::mem::take(&mut g.property.defs);
        back.phone.contacts = std::mem::take(&mut g.phone.contacts);
        back.activities.defs = std::mem::take(&mut g.activities.defs);
        back.phone.scheduled = std::mem::take(&mut g.phone.scheduled);
        back.combat.config = std::mem::take(&mut g.combat.config);
        back.interact.defs = std::mem::take(&mut g.interact.defs);
        *g = back;
    }
}

impl Missions {
    pub fn add(&mut self, m: Mission) {
        // a running mission whose current node vanished goes back to the start
        if let Some(run) = self.active.get_mut(&m.id) {
            if !m.nodes.contains_key(&run.node) {
                run.node = m.start.clone();
                run.entered = false;
            }
        }
        self.defs.insert(m.id.clone(), m);
    }

    pub fn remove(&mut self, id: &str) -> bool {
        self.active.remove(id);
        if self.focus.as_deref() == Some(id) {
            self.focus = self.active.keys().next().cloned();
        }
        self.defs.remove(id).is_some()
    }

    pub fn outcome(&self, id: &str) -> Option<&str> {
        self.completed.get(id).map(|c| c.outcome.as_str())
    }

    /// done, active, failed, available or locked.
    pub fn state_of(&self, id: &str, g: &Gameplay, w: &WorldView) -> String {
        if self.active.contains_key(id) {
            return "active".into();
        }
        let Some(def) = self.defs.get(id) else {
            return if self.completed.contains_key(id) { "done".into() } else { "locked".into() };
        };
        if self.completed.contains_key(id) && !def.repeatable {
            return "done".into();
        }
        if self.failed.contains_key(id) {
            return "failed".into();
        }
        if self.available(def, g, w) {
            return if self.completed.contains_key(id) { "done".into() } else { "available".into() };
        }
        "locked".into()
    }

    fn available(&self, def: &Mission, g: &Gameplay, w: &WorldView) -> bool {
        (!def.locked || self.unlocked.contains(&def.id)) && g.enabled(&def.id) && def.requires.as_ref().is_none_or(|c| c.eval(g, w))
    }

    fn log(&mut self, time: f64, mission: &str, kind: &str, text: &str) {
        if text.is_empty() {
            return;
        }
        self.journal.push(JournalEntry { time, mission: mission.into(), kind: kind.into(), text: text.into() });
        if self.journal.len() > MAX_JOURNAL {
            let cut = self.journal.len() - MAX_JOURNAL;
            self.journal.drain(..cut);
        }
    }

    pub fn unlock(&mut self, id: &str, out: &mut Out) -> Result<(), String> {
        if !self.defs.contains_key(id) {
            return Err(format!("no mission '{id}'"));
        }
        if self.unlocked.insert(id.to_string()) {
            out.event("mission_unlocked", json!({"id": id}));
        }
        Ok(())
    }

    /// Start a mission (it must be available unless `force`).
    pub fn start(&mut self, id: &str, g: &mut Gameplay, w: &WorldView, out: &mut Out, depth: usize) -> Result<(), String> {
        self.start_opts(id, g, w, out, depth, false, AutoPlay::Off, vec![])
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_opts(&mut self, id: &str, g: &mut Gameplay, w: &WorldView, out: &mut Out, depth: usize, force: bool, autoplay: AutoPlay, auto_choices: Vec<usize>) -> Result<(), String> {
        let def = self.defs.get(id).cloned().ok_or_else(|| {
            let names: Vec<&String> = self.defs.keys().collect();
            format!("no mission '{id}' (missions: {names:?})")
        })?;
        if self.active.contains_key(id) {
            return Err(format!("mission '{id}' is already running"));
        }
        if !force {
            match self.state_of(id, g, w).as_str() {
                "available" | "failed" => {}
                "done" if def.repeatable => {}
                s => return Err(format!("mission '{id}' is {s}")),
            }
        }
        if self.active.len() >= MAX_ACTIVE {
            return Err(format!("{MAX_ACTIVE} missions are running already"));
        }
        self.failed.remove(id);
        let run = Run {
            mission: id.into(),
            node: def.start.clone(),
            checkpoint: Some(Checkpoint { node: def.start.clone(), name: "start".into(), state: snapshot(g) }),
            autoplay,
            auto_choices,
            ..Default::default()
        };
        self.active.insert(id.into(), run);
        self.focus = Some(id.into());
        g.mission_view.insert(id.into(), ("active".into(), None));
        out.event("mission_started", json!({"id": id, "title": def.display_title(), "category": def.category}));
        self.log(g.time, id, "started", &def.display_title());
        if depth <= super::MAX_ACTION_DEPTH {
            g.run_actions(&def.on_start, w, out);
        }
        // the first node runs at once, so a mission that opens with dialogue shows it this frame
        self.advance(id, 0.0, w, &[], g, out);
        Ok(())
    }

    pub fn stop(&mut self, id: &str, out: &mut Out) {
        if self.active.remove(id).is_some() {
            out.event("mission_stopped", json!({"id": id}));
            out.effect(Effect::UiRemove { prefix: format!("mission.{id}") });
            if self.focus.as_deref() == Some(id) {
                self.focus = self.active.keys().next().cloned();
            }
        }
    }

    /// Start again from the last checkpoint (or the start) of a failed or running mission.
    pub fn retry(&mut self, id: &str, g: &mut Gameplay, w: &WorldView, out: &mut Out) -> Result<String, String> {
        let def = self.defs.get(id).cloned().ok_or_else(|| format!("no mission '{id}'"))?;
        if def.retry == Retry::None {
            return Err(format!("mission '{id}' cannot be retried"));
        }
        let cp = match (self.failed.get(id), self.active.get(id)) {
            (Some(f), _) => f.retry.clone(),
            (None, Some(r)) => r.checkpoint.clone(),
            _ => return Err(format!("mission '{id}' is not failed or running")),
        };
        let mut cp = cp.unwrap_or(Checkpoint { node: def.start.clone(), name: "start".into(), state: snapshot(g) });
        if def.retry == Retry::Start {
            cp.node = def.start.clone();
        }
        restore(g, &cp.state);
        self.failed.remove(id);
        let old = self.active.remove(id);
        let run = Run {
            mission: id.into(),
            node: cp.node.clone(),
            checkpoint: Some(cp.clone()),
            autoplay: old.as_ref().map(|o| o.autoplay).unwrap_or_default(),
            auto_choices: old.map(|o| o.auto_choices).unwrap_or_default(),
            ..Default::default()
        };
        self.active.insert(id.into(), run);
        self.focus = Some(id.into());
        out.event("mission_retried", json!({"id": id, "node": cp.node, "checkpoint": cp.name}));
        self.advance(id, 0.0, w, &[], g, out);
        Ok(cp.node)
    }

    /// Pick a dialogue choice (index into the choices offered, as `dialogue` lists them).
    pub fn choose(&mut self, id: Option<&str>, index: usize, g: &mut Gameplay, w: &WorldView, out: &mut Out) -> Result<Value, String> {
        let id = self.waiting_id(id)?;
        let offered = self.offered_choices(&id, g, w);
        let Some((_, real)) = offered.iter().find(|(shown, _)| *shown == index) else {
            return Err(format!("mission '{id}' offers choices 0..{}", offered.len().saturating_sub(1)));
        };
        let real = *real;
        if let Some(run) = self.active.get_mut(&id) {
            run.choice = Some(real);
        }
        self.advance(&id, 0.0, w, &[], g, out);
        Ok(json!({"mission": id, "node": self.active.get(&id).map(|r| r.node.clone())}))
    }

    /// Skip the current line, wait or cinematic.
    pub fn skip(&mut self, id: Option<&str>, g: &mut Gameplay, w: &WorldView, out: &mut Out) -> Result<(), String> {
        let id = match id {
            Some(i) => i.to_string(),
            None => self.focus.clone().ok_or("no mission is running")?,
        };
        let run = self.active.get_mut(&id).ok_or_else(|| format!("mission '{id}' is not running"))?;
        run.skip = true;
        self.advance(&id, 0.0, w, &[], g, out);
        Ok(())
    }

    fn waiting_id(&self, id: Option<&str>) -> Result<String, String> {
        match id {
            Some(i) => {
                let r = self.active.get(i).ok_or_else(|| format!("mission '{i}' is not running"))?;
                if !r.awaiting_choice {
                    return Err(format!("mission '{i}' is not waiting for a choice (node '{}')", r.node));
                }
                Ok(i.into())
            }
            None => {
                if let Some(f) = &self.focus {
                    if self.active.get(f).is_some_and(|r| r.awaiting_choice) {
                        return Ok(f.clone());
                    }
                }
                self.active.iter().find(|(_, r)| r.awaiting_choice).map(|(k, _)| k.clone()).ok_or_else(|| "no mission is waiting for a choice".into())
            }
        }
    }

    /// The choices a dialogue node offers now: (index shown, index in the node).
    pub fn offered_choices(&self, id: &str, g: &Gameplay, w: &WorldView) -> Vec<(usize, usize)> {
        let Some(run) = self.active.get(id) else { return vec![] };
        let Some(NodeDef::Dialogue { choices, .. }) = self.defs.get(id).and_then(|d| d.nodes.get(&run.node)) else { return vec![] };
        choices.iter().enumerate().filter(|(_, c)| c.cond.as_ref().is_none_or(|k| k.eval(g, w))).map(|(i, _)| i).enumerate().collect()
    }

    /// Every frame: start missions whose trigger holds, then move each running one along.
    pub fn tick(&mut self, dt: f64, w: &WorldView, events: &[GameEvent], g: &mut Gameplay, out: &mut Out) {
        let starts: Vec<String> = self
            .defs
            .values()
            .filter(|d| d.start_when.is_some() && !self.active.contains_key(&d.id))
            .filter(|d| !self.completed.contains_key(&d.id) || d.repeatable)
            .filter(|d| !self.failed.contains_key(&d.id))
            .filter(|d| self.available(d, g, w) && d.start_when.as_ref().is_some_and(|c| c.eval(g, w)))
            .map(|d| d.id.clone())
            .collect();
        for id in starts {
            if let Err(e) = self.start(&id, g, w, out, 0) {
                out.event("action_failed", json!({"error": e}));
            }
        }
        let ids: Vec<String> = self.active.keys().cloned().collect();
        for id in ids {
            self.advance(&id, dt, w, events, g, out);
        }
    }

    /// Move one mission along: as many nodes as finish this frame.
    pub fn advance(&mut self, id: &str, dt: f64, w: &WorldView, events: &[GameEvent], g: &mut Gameplay, out: &mut Out) {
        let Some(def) = self.defs.get(id).cloned() else {
            self.active.remove(id);
            return;
        };
        let Some(mut run) = self.active.remove(id) else { return };
        run.elapsed += dt;
        let mut dt = dt;
        let mut events = events;
        let mut result: Option<Result<String, String>> = None; // Ok(outcome) / Err(reason)
        // mission-wide failure rules and time limit
        if let Some(r) = def.fail_if.iter().find(|r| r.cond.eval(g, w)) {
            result = Some(Err(if r.reason.is_empty() { "Mission failed".into() } else { r.reason.clone() }));
        } else if def.time_limit.is_some_and(|t| run.elapsed >= t) {
            result = Some(Err("Out of time".into()));
        }
        let mut steps = 0;
        while result.is_none() {
            steps += 1;
            if steps > MAX_STEPS_PER_FRAME {
                out.event("mission_warning", json!({"id": id, "node": run.node, "warning": "too many instant steps in one frame (a loop?)"}));
                break;
            }
            let Some(node) = def.nodes.get(&run.node).cloned() else {
                result = Some(Err(format!("node '{}' does not exist", run.node)));
                break;
            };
            let first = !run.entered;
            if first {
                run.entered = true;
                run.node_time = 0.0;
                run.path.push(run.node.clone());
                out.event("mission_node", json!({"id": id, "node": run.node, "type": node.type_name()}));
            } else {
                run.node_time += dt;
            }
            let next: Option<String> = match &node {
                NodeDef::Objective { text, goals, mode, next, actions, on_complete, time_limit, on_timeout, fail_if, .. } => {
                    if first {
                        run.progress = vec![0; goals.len()];
                        run.met = vec![false; goals.len()];
                        out.event("objective_started", json!({"id": id, "node": run.node, "text": text, "goals": goals.iter().map(|g| g.label()).collect::<Vec<_>>()}));
                        self.log(g.time, id, "objective", text);
                        g.run_actions(actions, w, out);
                    }
                    if let Some(r) = fail_if.iter().find(|r| r.cond.eval(g, w)) {
                        result = Some(Err(if r.reason.is_empty() { "Objective failed".into() } else { r.reason.clone() }));
                        None
                    } else if time_limit.is_some_and(|t| run.node_time >= t) {
                        match on_timeout {
                            Some(n) => {
                                out.event("objective_timeout", json!({"id": id, "node": run.node}));
                                Some(n.clone())
                            }
                            None => {
                                result = Some(Err("Out of time".into()));
                                None
                            }
                        }
                    } else {
                        let winner = self.update_goals(id, &mut run, goals, w, events, g, out);
                        let required: Vec<usize> = (0..goals.len()).filter(|&i| !goals[i].optional).collect();
                        let done = match mode {
                            GoalMode::All => required.iter().all(|&i| run.met[i]),
                            GoalMode::Any => winner.is_some() || required.is_empty() && !goals.is_empty() && run.met.iter().any(|m| *m),
                        };
                        if done {
                            out.event("objective_completed", json!({"id": id, "node": run.node, "text": text}));
                            g.run_actions(on_complete, w, out);
                            let via = winner.and_then(|i| goals[i].next.clone()).filter(|_| *mode == GoalMode::Any);
                            match via.or_else(|| next.clone()) {
                                Some(n) => Some(n),
                                None => {
                                    result = Some(Err(format!("objective '{}' has no next node", run.node)));
                                    None
                                }
                            }
                        } else {
                            None
                        }
                    }
                }
                NodeDef::Dialogue { lines, choices, next, choice_seconds, default_choice } => {
                    if first {
                        run.line = 0;
                        run.line_time = 0.0;
                        run.awaiting_choice = false;
                        run.choice = None;
                        if let Some(l) = lines.first() {
                            emit_line(id, &run.node, 0, l, out);
                        }
                    } else if !run.awaiting_choice {
                        run.line_time += dt;
                    }
                    let auto = run.autoplay == AutoPlay::On;
                    // lines run one after another
                    while run.line < lines.len() && (run.line_time >= lines[run.line].duration() || run.skip || auto) {
                        run.skip = false;
                        run.line_time = 0.0;
                        run.line += 1;
                        if let Some(l) = lines.get(run.line) {
                            emit_line(id, &run.node, run.line, l, out);
                        }
                    }
                    if run.line < lines.len() {
                        None
                    } else if choices.is_empty() {
                        match next {
                            Some(n) => Some(n.clone()),
                            None => {
                                result = Some(Err(format!("dialogue '{}' has no choices and no next node", run.node)));
                                None
                            }
                        }
                    } else {
                        let offered: Vec<usize> = choices.iter().enumerate().filter(|(_, c)| c.cond.as_ref().is_none_or(|k| k.eval(g, w))).map(|(i, _)| i).collect();
                        if !run.awaiting_choice {
                            run.awaiting_choice = true;
                            run.line_time = 0.0;
                            out.event(
                                "dialogue_choices",
                                json!({"id": id, "node": run.node, "choices": offered.iter().enumerate().map(|(shown, &i)| json!({"index": shown, "text": choices[i].text})).collect::<Vec<_>>()}),
                            );
                        } else if !first {
                            run.line_time += dt;
                        }
                        if auto && run.choice.is_none() {
                            let k = run.choices.iter().filter(|_| true).count();
                            let want = run.auto_choices.get(k).copied().unwrap_or(0);
                            run.choice = offered.get(want).or(offered.first()).copied();
                        }
                        if run.choice.is_none() && choice_seconds.is_some_and(|s| run.line_time >= s) {
                            run.choice = Some(*default_choice).filter(|c| offered.contains(c)).or(offered.first().copied());
                        }
                        if offered.is_empty() {
                            out.event("mission_warning", json!({"id": id, "node": run.node, "warning": "no choice is available"}));
                            None
                        } else if let Some(c) = run.choice.take() {
                            run.awaiting_choice = false;
                            let ch = &choices[c];
                            run.choices.push((run.node.clone(), c));
                            out.event("choice_made", json!({"id": id, "node": run.node, "index": c, "text": ch.text}));
                            self.log(g.time, id, "choice", &ch.text);
                            g.run_actions(&ch.actions, w, out);
                            Some(ch.next.clone())
                        } else {
                            None
                        }
                    }
                }
                NodeDef::Branch { cases, otherwise } => match cases.iter().find(|c| c.cond.eval(g, w)) {
                    Some(c) => Some(c.next.clone()),
                    None => match otherwise {
                        Some(n) => Some(n.clone()),
                        None => {
                            if first {
                                out.event("mission_warning", json!({"id": id, "node": run.node, "warning": "no case holds and there is no else; waiting"}));
                            }
                            None
                        }
                    },
                },
                NodeDef::Action { actions, next } => {
                    g.run_actions(actions, w, out);
                    Some(next.clone())
                }
                NodeDef::Wait { seconds, next } => {
                    if run.node_time >= *seconds || run.skip || run.autoplay == AutoPlay::On {
                        run.skip = false;
                        Some(next.clone())
                    } else {
                        None
                    }
                }
                NodeDef::Checkpoint { name, save, next } => {
                    let label = if name.is_empty() { run.node.clone() } else { name.clone() };
                    run.checkpoint = Some(Checkpoint { node: next.clone(), name: label.clone(), state: snapshot(g) });
                    out.event("checkpoint_reached", json!({"id": id, "name": label}));
                    if *save {
                        out.effect(Effect::Save { slot: "checkpoint".into() });
                    }
                    Some(next.clone())
                }
                NodeDef::Cinematic { name, seconds, actions, skippable, next } => {
                    if first {
                        out.event("cinematic_started", json!({"id": id, "name": name, "seconds": seconds}));
                        g.run_actions(actions, w, out);
                    }
                    let finished = events.iter().any(|e| e.kind == "cinematic_finished" && e.data.get("name").and_then(|n| n.as_str()) == Some(name.as_str()));
                    if run.node_time >= *seconds || finished || (run.skip && *skippable) || run.autoplay == AutoPlay::On {
                        run.skip = false;
                        out.event("cinematic_ended", json!({"id": id, "name": name}));
                        Some(next.clone())
                    } else {
                        None
                    }
                }
                NodeDef::Random { options } => {
                    let total: f64 = options.iter().map(|o| o.weight.max(0.0)).sum();
                    self.rng = self.rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    let mut r = ((self.rng >> 33) as f64 / (1u64 << 31) as f64) * total;
                    let mut pick = options.last().map(|o| o.next.clone());
                    for o in options {
                        r -= o.weight.max(0.0);
                        if r < 0.0 {
                            pick = Some(o.next.clone());
                            break;
                        }
                    }
                    pick
                }
                NodeDef::Fail { reason } => {
                    result = Some(Err(if reason.is_empty() { "Mission failed".into() } else { reason.clone() }));
                    None
                }
                NodeDef::End { outcome, actions } => {
                    g.run_actions(actions, w, out);
                    result = Some(Ok(outcome.clone()));
                    None
                }
            };
            match next {
                Some(n) => {
                    run.node = n;
                    run.entered = false;
                    run.skip = false;
                    // events and time belong to the node that used them
                    dt = 0.0;
                    events = &[];
                }
                None => break,
            }
        }
        match result {
            None => {
                self.active.insert(id.to_string(), run);
            }
            Some(Ok(outcome)) => {
                let times = self.completed.get(id).map(|c| c.times).unwrap_or(0) + 1;
                out.event("mission_completed", json!({"id": id, "title": def.display_title(), "outcome": outcome, "seconds": run.elapsed, "path": run.path, "simulated": run.simulated}));
                self.log(g.time, id, "completed", &format!("{} ({})", def.display_title(), if outcome.is_empty() { "done" } else { &outcome }));
                g.mission_view.insert(id.into(), ("done".into(), Some(outcome.clone())));
                self.completed.insert(id.to_string(), Completion { outcome, time: g.time, times, path: run.path.clone() });
                self.failed.remove(id);
                g.run_actions(&def.on_complete, w, out);
                out.effect(Effect::UiRemove { prefix: format!("mission.{id}") });
                if self.focus.as_deref() == Some(id) {
                    self.focus = self.active.keys().next().cloned();
                }
            }
            Some(Err(reason)) => {
                out.event("mission_failed", json!({"id": id, "title": def.display_title(), "reason": reason, "node": run.node, "path": run.path}));
                self.log(g.time, id, "failed", &reason);
                let retry = match def.retry {
                    Retry::None => None,
                    _ => run.checkpoint.clone(),
                };
                g.mission_view.insert(id.into(), ("failed".into(), None));
                self.failed.insert(id.to_string(), Failure { reason, time: g.time, retry });
                g.run_actions(&def.on_fail, w, out);
                out.effect(Effect::UiRemove { prefix: format!("mission.{id}") });
                if self.focus.as_deref() == Some(id) {
                    self.focus = self.active.keys().next().cloned();
                }
            }
        }
    }

    /// Update each goal of an objective; returns the index of a goal met this frame.
    #[allow(clippy::too_many_arguments)]
    fn update_goals(&mut self, id: &str, run: &mut Run, goals: &[Goal], w: &WorldView, events: &[GameEvent], g: &Gameplay, out: &mut Out) -> Option<usize> {
        let mut winner = None;
        let auto = run.autoplay == AutoPlay::On;
        for (i, goal) in goals.iter().enumerate() {
            if run.met.get(i).copied().unwrap_or(true) {
                continue;
            }
            let met = match goal.kind() {
                Some(GoalKind::Reach) => {
                    let p = goal.reach.unwrap_or_default();
                    let near = dist2d(w.player_pos, p) <= goal.radius;
                    if !near && auto && winner.is_none() {
                        out.effect(Effect::Teleport { position: p });
                    }
                    near
                }
                Some(GoalKind::ReachActor) => {
                    let tag = goal.reach_actor.as_deref().unwrap_or("");
                    let near = w.actors.iter().any(|a| a.has_tag(tag) && dist2d(a.pos, w.player_pos) <= goal.radius);
                    if !near && auto {
                        if let Some(a) = w.actors.iter().find(|a| a.has_tag(tag)) {
                            out.effect(Effect::Teleport { position: a.pos });
                        }
                    }
                    near
                }
                Some(GoalKind::Event) | Some(GoalKind::Kill) | Some(GoalKind::Interact) => {
                    let n = events.iter().filter(|e| goal.matches_event(e)).count() as u32;
                    if n > 0 {
                        run.progress[i] += n;
                        out.event("objective_progress", json!({"id": id, "node": run.node, "goal": i, "count": run.progress[i].min(goal.count), "of": goal.count}));
                    }
                    run.progress[i] >= goal.count
                }
                Some(GoalKind::Item) => g.inventory.count(goal.item.as_deref().unwrap_or("")) >= goal.count,
                Some(GoalKind::When) => goal.when.as_ref().is_some_and(|c| c.eval(g, w)),
                Some(GoalKind::Survive) => run.node_time >= goal.survive.unwrap_or(0.0),
                None => false,
            };
            // the auto-player stands in for goals it cannot do itself after a moment
            let met = met
                || (auto && run.node_time >= 0.5 && !matches!(goal.kind(), Some(GoalKind::Reach) | Some(GoalKind::ReachActor)) && {
                    run.simulated.push(format!("{}:{}", run.node, goal.label()));
                    true
                });
            if met {
                run.met[i] = true;
                if goal.optional {
                    if let Some(v) = &goal.bonus_var {
                        out.event("var_changed", json!({"var": v, "value": true}));
                    }
                    out.event("bonus_met", json!({"id": id, "node": run.node, "goal": i, "text": goal.label()}));
                } else if winner.is_none() {
                    winner = Some(i);
                }
            }
        }
        winner
    }

    /// What the HUD shows for the followed mission: title, objective, goals with progress and
    /// marker positions, the dialogue line and choices.
    pub fn hud(&self, g: &Gameplay, w: &WorldView) -> Option<Value> {
        let id = self.focus.as_ref()?;
        let run = self.active.get(id)?;
        let def = self.defs.get(id)?;
        let node = def.nodes.get(&run.node)?;
        let mut v = json!({"id": id, "title": def.display_title(), "node": run.node, "type": node.type_name(), "elapsed": run.elapsed});
        if let Some(t) = def.time_limit {
            v["time_left"] = json!((t - run.elapsed).max(0.0));
        }
        match node {
            NodeDef::Objective { text, goals, marker, time_limit, .. } => {
                v["objective"] = json!(text);
                if let Some(t) = time_limit {
                    v["time_left"] = json!((t - run.node_time).max(0.0));
                }
                v["goals"] = json!(goals
                    .iter()
                    .enumerate()
                    .map(|(i, gl)| {
                        let mut gv = json!({"text": gl.label(), "met": run.met.get(i).copied().unwrap_or(false), "optional": gl.optional});
                        if gl.count > 1 {
                            gv["count"] = json!(run.progress.get(i).copied().unwrap_or(0).min(gl.count));
                            gv["of"] = json!(gl.count);
                        }
                        if *marker {
                            if let Some(p) = gl.reach {
                                gv["marker"] = json!(p);
                                gv["distance"] = json!((dist2d(w.player_pos, p) * 10.0).round() / 10.0);
                            } else if let Some(tag) = &gl.reach_actor {
                                if let Some(a) = w.actors.iter().find(|a| a.has_tag(tag)) {
                                    gv["marker"] = json!(a.pos);
                                    gv["actor"] = json!(true);
                                    gv["distance"] = json!((dist2d(w.player_pos, a.pos) * 10.0).round() / 10.0);
                                }
                            }
                        }
                        gv
                    })
                    .collect::<Vec<_>>());
            }
            NodeDef::Dialogue { lines, choices, choice_seconds, .. } => {
                // the last line stays up while the player picks a choice
                if let Some(l) = lines.get(run.line).or(if run.awaiting_choice { lines.last() } else { None }) {
                    v["speaker"] = json!(l.speaker);
                    v["line"] = json!(l.text);
                }
                if run.awaiting_choice {
                    let offered = self.offered_choices(id, g, w);
                    if let Some(s) = choice_seconds {
                        v["choice_seconds"] = json!(s);
                        v["choice_time_left"] = json!((s - run.line_time).max(0.0));
                    }
                    v["choices"] = json!(offered.iter().map(|(shown, real)| json!({"index": shown, "text": choices[*real].text})).collect::<Vec<_>>());
                }
            }
            NodeDef::Cinematic { name, .. } => v["cinematic"] = json!(name),
            _ => {}
        }
        Some(v)
    }

    pub fn summary(&self) -> Value {
        json!({
            "defined": self.defs.values().map(|d| json!({"id": d.id, "title": d.display_title(), "category": d.category, "nodes": d.nodes.len()})).collect::<Vec<_>>(),
            "active": self.active.values().map(|r| json!({"id": r.mission, "node": r.node, "elapsed": r.elapsed, "awaiting_choice": r.awaiting_choice, "autoplay": r.autoplay})).collect::<Vec<_>>(),
            "completed": self.completed.iter().map(|(k, c)| json!({"id": k, "outcome": c.outcome, "times": c.times})).collect::<Vec<_>>(),
            "failed": self.failed.iter().map(|(k, f)| json!({"id": k, "reason": f.reason, "can_retry": f.retry.is_some()})).collect::<Vec<_>>(),
            "focus": self.focus,
            "journal": self.journal.iter().rev().take(20).collect::<Vec<_>>(),
        })
    }
}

fn emit_line(id: &str, node: &str, index: usize, l: &Line, out: &mut Out) {
    out.event("dialogue_line", json!({"id": id, "node": node, "index": index, "speaker": l.speaker, "text": l.text, "mood": l.mood, "voice": l.voice, "seconds": l.duration()}));
    if !l.voice.is_empty() {
        out.effect(Effect::Sound { name: l.voice.clone(), position: None });
    }
}

impl Gameplay {
    /// Run something that needs both the missions and the rest of the game state.
    /// Mission starts, stops and unlocks that actions ask for meanwhile are queued and carried out
    /// afterwards (by `flush_mission_ops`, which `tick` calls).
    pub fn with_missions<R>(&mut self, f: impl FnOnce(&mut Missions, &mut Gameplay) -> R) -> R {
        if self.missions_out {
            // already out (nested): work on the placeholder; the real missions come back later
            let mut ms = std::mem::take(&mut self.missions);
            let r = f(&mut ms, self);
            self.missions = ms;
            return r;
        }
        let view: BTreeMap<String, (String, Option<String>)> = self
            .missions
            .defs
            .keys()
            .chain(self.missions.completed.keys())
            .map(|id| (id.clone(), (self.missions.state_of(id, self, &WorldView::empty()), self.missions.outcome(id).map(String::from))))
            .collect();
        self.mission_view = view;
        let mut ms = std::mem::take(&mut self.missions);
        self.missions_out = true;
        let r = f(&mut ms, self);
        self.missions_out = false;
        self.missions = ms;
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn diner() -> Value {
        json!({
            "id": "meet_contact", "title": "Meet the Contact", "start": "go",
            "nodes": {
                "go": {"type": "objective", "text": "Meet Ruth at the diner", "goals": [{"reach": [100, 0, 0], "radius": 5}], "next": "talk"},
                "talk": {"type": "dialogue", "lines": [{"speaker": "Ruth", "text": "Are you in?", "seconds": 1}],
                         "choices": [{"text": "Help", "next": "chase", "actions": [{"do": "set", "var": "helped", "value": true}]},
                                     {"text": "Walk away", "next": "walk"}]},
                "chase": {"type": "objective", "text": "Reach the garage", "goals": [{"reach": [200, 0, 0]}], "time_limit": 60, "next": "cp"},
                "cp": {"type": "checkpoint", "next": "won"},
                "won": {"type": "end", "outcome": "helped", "actions": [{"do": "money", "amount": 500}]},
                "walk": {"type": "action", "actions": [{"do": "add", "var": "trust", "amount": -1}], "next": "lost"},
                "lost": {"type": "end", "outcome": "walked"}
            }
        })
    }

    fn view_at(x: f64) -> WorldView<'static> {
        let mut w = WorldView::empty();
        w.player_pos = [x, 0.0, 0.0];
        w
    }

    #[test]
    fn plays_the_help_branch() {
        let mut g = Gameplay::default();
        g.missions.add(Mission::parse(&diner()).unwrap());
        let mut out = Out::default();
        g.with_missions(|ms, g| ms.start("meet_contact", g, &view_at(0.0), &mut out, 0)).unwrap();
        // not there yet
        let mut ms = std::mem::take(&mut g.missions);
        ms.tick(1.0, &view_at(0.0), &[], &mut g, &mut out);
        assert_eq!(ms.active["meet_contact"].node, "go");
        ms.tick(1.0, &view_at(99.0), &[], &mut g, &mut out);
        assert_eq!(ms.active["meet_contact"].node, "talk");
        ms.tick(1.5, &view_at(99.0), &[], &mut g, &mut out);
        assert!(ms.active["meet_contact"].awaiting_choice);
        ms.choose(None, 0, &mut g, &view_at(99.0), &mut out).unwrap();
        assert!(g.flag("helped"));
        assert_eq!(ms.active["meet_contact"].node, "chase");
        ms.tick(1.0, &view_at(200.0), &[], &mut g, &mut out);
        assert!(ms.active.is_empty());
        assert_eq!(ms.completed["meet_contact"].outcome, "helped");
        assert!(out.events.iter().any(|e| e.kind == "mission_completed"));
    }

    #[test]
    fn time_limit_fails_and_retry_restores_checkpoint() {
        let mut g = Gameplay::default();
        g.missions.add(Mission::parse(&diner()).unwrap());
        let mut out = Out::default();
        let mut ms = std::mem::take(&mut g.missions);
        ms.start("meet_contact", &mut g, &view_at(100.0), &mut out, 0).unwrap();
        ms.tick(2.0, &view_at(100.0), &[], &mut g, &mut out);
        ms.choose(None, 0, &mut g, &view_at(100.0), &mut out).unwrap();
        g.vars.insert("helped".into(), json!("changed later"));
        ms.tick(61.0, &view_at(100.0), &[], &mut g, &mut out);
        assert_eq!(ms.failed["meet_contact"].reason, "Out of time");
        ms.retry("meet_contact", &mut g, &view_at(100.0), &mut out).unwrap();
        // the start checkpoint had no 'helped' yet
        assert!(!g.vars.contains_key("helped"));
        assert!(ms.active.contains_key("meet_contact"));
    }

    #[test]
    fn event_goals_count_and_match() {
        let m = json!({"id": "hits", "start": "o", "nodes": [
            {"id": "o", "type": "objective", "text": "Hit 2 targets", "goals": [{"event": "entity_hit", "where": {"tag": "target"}, "count": 2}], "next": "e"},
            {"id": "e", "type": "end"}
        ]});
        let mut g = Gameplay::default();
        g.missions.add(Mission::parse(&m).unwrap());
        let mut out = Out::default();
        let w = WorldView::empty();
        let mut ms = std::mem::take(&mut g.missions);
        ms.start("hits", &mut g, &w, &mut out, 0).unwrap();
        let hit = GameEvent::new("entity_hit", json!({"id": 3, "tags": ["target"]}));
        let miss = GameEvent::new("entity_hit", json!({"id": 4, "tags": ["crate"]}));
        ms.tick(0.1, &w, &[hit.clone(), miss], &mut g, &mut out);
        assert!(ms.active.contains_key("hits"));
        ms.tick(0.1, &w, &[hit], &mut g, &mut out);
        assert!(ms.completed.contains_key("hits"));
    }

    #[test]
    fn autoplay_walks_through() {
        let mut g = Gameplay::default();
        g.missions.add(Mission::parse(&diner()).unwrap());
        let mut out = Out::default();
        let mut ms = std::mem::take(&mut g.missions);
        ms.start_opts("meet_contact", &mut g, &view_at(0.0), &mut out, 0, false, AutoPlay::On, vec![1]).unwrap();
        assert!(out.effects.iter().any(|e| matches!(e, Effect::Teleport { .. })));
        ms.tick(0.1, &view_at(100.0), &[], &mut g, &mut out);
        assert_eq!(ms.completed["meet_contact"].outcome, "walked");
    }

    #[test]
    fn start_when_triggers_and_requires_gate() {
        let m = json!({"id": "two", "requires": {"mission": "one"}, "start_when": {"near": [0, 0, 0], "radius": 3}, "start": "e", "nodes": {"e": {"type": "end"}}});
        let one = json!({"id": "one", "start": "e", "nodes": {"e": {"type": "end", "outcome": "ok"}}});
        let mut g = Gameplay::default();
        g.missions.add(Mission::parse(&m).unwrap());
        g.missions.add(Mission::parse(&one).unwrap());
        let mut out = Out::default();
        let w = WorldView::empty();
        g.tick(0.1, &w, &mut out);
        assert!(!g.missions.completed.contains_key("two"), "locked until 'one' is done");
        g.with_missions(|ms, g| ms.start("one", g, &w, &mut out, 0)).unwrap();
        assert_eq!(g.missions.outcome("one"), Some("ok"));
        g.tick(0.1, &w, &mut out);
        assert!(g.missions.completed.contains_key("two"));
    }
}
