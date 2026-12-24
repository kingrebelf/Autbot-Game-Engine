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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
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
    /// Where the player stood; `retry` puts them back there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 3]>,
    /// Seconds the mission had run (its time limit keeps counting from there).
    #[serde(default)]
    pub elapsed: f64,
    /// What missions had done by then (see [`Done`]): what others did later survives a retry.
    #[serde(default)]
    pub seq: u64,
}

/// Actions a mission ran. A retry goes back to an old copy of the game state; what other missions
/// gave the player since then is done again from this list, so retrying one mission never takes
/// back the reward of another.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Done {
    pub seq: u64,
    pub mission: String,
    pub actions: Vec<Action>,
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
    /// Goals the auto-player or the simulator declared met: these are not checked again.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forced: Vec<bool>,
    /// The choices on offer now (indices in the node), as they were last checked with the world.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub offered: Vec<usize>,
    /// Retries so far.
    pub attempts: u32,
    /// This node's warning was given (once is enough).
    #[serde(skip)]
    warned: bool,
    /// The mission was reported to run in circles.
    #[serde(skip)]
    looped: bool,
    /// Events of the next tick that happened before the current node was entered.
    #[serde(skip)]
    since: usize,
}

impl Run {
    /// Count goal `i` as met whatever the game state says (the auto-player and the simulator).
    pub fn force(&mut self, i: usize) {
        if self.forced.len() <= i {
            self.forced.resize(i + 1, false);
        }
        self.forced[i] = true;
    }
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
            forced: vec![],
            offered: vec![],
            attempts: 0,
            warned: false,
            looped: false,
            since: 0,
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
    #[serde(default)]
    pub attempts: u32,
    /// Its `start_when` stopped holding since it failed, so it may start by itself again (the
    /// player walked away from the marker and came back).
    #[serde(default)]
    pub armed: bool,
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
    /// Counts what missions did, and the part of it an open checkpoint may need (see [`Done`]).
    pub seq: u64,
    pub done: Vec<Done>,
}

/// Restore point: the game state minus the missions themselves.
pub fn snapshot(g: &Gameplay) -> Value {
    let mut v = serde_json::to_value(g).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("missions");
        o.remove("time");
        // definitions are not state: `restore` keeps the current ones
        for (system, keys) in DEFINITIONS {
            if let Some(s) = o.get_mut(*system).and_then(|s| s.as_object_mut()) {
                keys.iter().for_each(|k| {
                    s.remove(*k);
                });
            }
        }
    }
    v
}

/// What each system holds that comes from the game's files and not from playing.
const DEFINITIONS: &[(&str, &[&str])] = &[
    ("inventory", &["defs", "config"]),
    ("economy", &["shops", "config", "start_money"]),
    ("property", &["defs"]),
    ("progression", &["config"]),
    ("reputation", &["factions", "config"]),
    ("law", &["crimes", "config", "custom_crimes"]),
    ("stealth", &["config"]),
    ("combat", &["weapons", "config"]),
    ("interact", &["defs"]),
    ("phone", &["contacts", "scheduled", "apps"]),
    ("activities", &["defs"]),
];

pub fn restore(g: &mut Gameplay, state: &Value) {
    if let Ok(mut back) = serde_json::from_value::<Gameplay>(state.clone()) {
        use std::mem::{swap, take};
        back.missions = take(&mut g.missions);
        back.time = g.time;
        // definitions may have changed since the checkpoint (hot reload): keep the current ones
        swap(&mut back.inventory.defs, &mut g.inventory.defs);
        swap(&mut back.inventory.config, &mut g.inventory.config);
        swap(&mut back.economy.shops, &mut g.economy.shops);
        swap(&mut back.economy.config, &mut g.economy.config);
        swap(&mut back.economy.start_money, &mut g.economy.start_money);
        swap(&mut back.property.defs, &mut g.property.defs);
        swap(&mut back.progression.config, &mut g.progression.config);
        swap(&mut back.reputation.factions, &mut g.reputation.factions);
        swap(&mut back.reputation.config, &mut g.reputation.config);
        swap(&mut back.law.crimes, &mut g.law.crimes);
        swap(&mut back.law.config, &mut g.law.config);
        swap(&mut back.law.custom_crimes, &mut g.law.custom_crimes);
        swap(&mut back.stealth.config, &mut g.stealth.config);
        swap(&mut back.combat.weapons, &mut g.combat.weapons);
        swap(&mut back.combat.config, &mut g.combat.config);
        swap(&mut back.interact.defs, &mut g.interact.defs);
        swap(&mut back.phone.contacts, &mut g.phone.contacts);
        swap(&mut back.phone.scheduled, &mut g.phone.scheduled);
        swap(&mut back.phone.apps, &mut g.phone.apps);
        swap(&mut back.activities.defs, &mut g.activities.defs);
        // what the runtime is in the middle of
        back.missions_out = g.missions_out;
        back.mission_ops = take(&mut g.mission_ops);
        back.mission_view = take(&mut g.mission_view);
        back.carried = take(&mut g.carried);
        back.out_base = g.out_base;
        *g = back;
    }
}

/// The part of an action list that changes the game state a checkpoint keeps (not messages, sounds,
/// spawns and other things in the world, which a retry does not undo).
fn state_changes(actions: &[Action]) -> Vec<Action> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::If { cond, then, otherwise } => {
                let (then, otherwise) = (state_changes(then), state_changes(otherwise));
                (!then.is_empty() || !otherwise.is_empty()).then(|| Action::If { cond: cond.clone(), then, otherwise })
            }
            Action::Set { .. }
            | Action::Add { .. }
            | Action::GiveItem { .. }
            | Action::TakeItem { .. }
            | Action::Money { .. }
            | Action::Reputation { .. }
            | Action::Faction { .. }
            | Action::Xp { .. }
            | Action::GiveWeapon { .. }
            | Action::Property { .. }
            | Action::Text { .. }
            | Action::Contact { .. }
            | Action::Enable { .. } => Some(a.clone()),
            _ => None,
        })
        .collect()
}

/// What a list of actions gives the player: money, experience, items, weapons, properties.
fn rewards(actions: &[Action], g: &Gameplay, w: &WorldView, r: &mut Value) {
    fn bump(r: &mut Value, group: &str, id: &str, n: u32) {
        let old = r[group][id].as_u64().unwrap_or(0);
        r[group][id] = json!(old + n as u64);
    }
    for a in actions {
        match a {
            Action::Money { amount, .. } => r["money"] = json!(r["money"].as_i64().unwrap_or(0).saturating_add(*amount)),
            Action::Xp { amount, .. } => r["xp"] = json!(r["xp"].as_u64().unwrap_or(0).saturating_add(*amount)),
            Action::GiveItem { item, count } => bump(r, "items", item, *count),
            Action::GiveWeapon { weapon, .. } => bump(r, "weapons", weapon, 1),
            Action::Property { property, owned: true } => bump(r, "properties", property, 1),
            Action::If { cond, then, otherwise } => rewards(if cond.eval(g, w) { then } else { otherwise }, g, w, r),
            _ => {}
        }
    }
}

/// Nodes a run remembers in its `path` (a mission that loops for hours must not grow for ever).
const MAX_PATH: usize = 2000;
/// Entries of [`Missions::done`] kept.
const MAX_DONE: usize = 512;

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

impl Missions {
    /// Run a mission's actions and remember what they changed for as long as a checkpoint needs it.
    fn act(&mut self, id: &str, actions: &[Action], g: &mut Gameplay, w: &WorldView, out: &mut Out) {
        if actions.is_empty() {
            return;
        }
        g.run_actions(actions, w, out);
        let kept = state_changes(actions);
        if !kept.is_empty() {
            self.seq += 1;
            self.done.push(Done { seq: self.seq, mission: id.into(), actions: kept });
            if self.done.len() > MAX_DONE {
                self.done.remove(0);
            }
        }
    }

    /// Forget what no open checkpoint can go back past.
    fn prune_done(&mut self) {
        let oldest = self.active.values().filter_map(|r| r.checkpoint.as_ref()).chain(self.failed.values().filter_map(|f| f.retry.as_ref())).map(|c| c.seq).min();
        match oldest {
            Some(s) => self.done.retain(|d| d.seq > s),
            None => self.done.clear(),
        }
    }

    fn checkpoint(&self, node: &str, name: &str, elapsed: f64, g: &Gameplay, w: &WorldView) -> Checkpoint {
        Checkpoint { node: node.into(), name: name.into(), state: snapshot(g), position: Some(w.player_pos), elapsed, seq: self.seq }
    }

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
        self.failed.remove(id);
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
            checkpoint: Some(self.checkpoint(&def.start, "start", 0.0, g, w)),
            autoplay,
            auto_choices,
            ..Default::default()
        };
        self.active.insert(id.into(), run);
        self.focus = Some(id.into());
        g.mission_view.insert(id.into(), ("active".into(), self.outcome(id).map(String::from)));
        out.event("mission_started", json!({"id": id, "title": def.display_title(), "category": def.category}));
        self.log(g.time, id, "started", &def.display_title());
        if depth <= super::MAX_ACTION_DEPTH && !def.on_start.is_empty() {
            self.act(id, &def.on_start, g, w, out);
        }
        // a retry from the start keeps what `on_start` gave (and does not run it again)
        if !def.on_start.is_empty() {
            let cp = self.checkpoint(&def.start, "start", 0.0, g, w);
            if let Some(run) = self.active.get_mut(id) {
                run.checkpoint = Some(cp);
            }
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
            self.prune_done();
        }
    }

    /// The mission the player can try again with one key: the one that failed last, if it can be
    /// retried and failed less than `within` seconds ago.
    pub fn retry_offer(&self, now: f64, within: f64) -> Option<&str> {
        self.failed.iter().filter(|(k, f)| f.retry.is_some() && now - f.time <= within && self.defs.contains_key(*k)).max_by(|a, b| a.1.time.total_cmp(&b.1.time)).map(|(k, _)| k.as_str())
    }

    /// Start again from the last checkpoint (or the start) of a failed or running mission.
    pub fn retry(&mut self, id: &str, g: &mut Gameplay, w: &WorldView, out: &mut Out) -> Result<String, String> {
        let def = self.defs.get(id).cloned().ok_or_else(|| format!("no mission '{id}'"))?;
        if def.retry == Retry::None {
            return Err(format!("mission '{id}' cannot be retried"));
        }
        let (cp, attempts) = match (self.failed.get(id), self.active.get(id)) {
            (Some(f), _) => (f.retry.clone(), f.attempts),
            (None, Some(r)) => (r.checkpoint.clone(), r.attempts),
            _ => return Err(format!("mission '{id}' is not failed or running")),
        };
        let mut cp = cp.unwrap_or_else(|| self.checkpoint(&def.start, "start", 0.0, g, w));
        // a hot reload may have taken the checkpoint's node away
        if def.retry == Retry::Start || !def.nodes.contains_key(&cp.node) {
            cp.node = def.start.clone();
        }
        restore(g, &cp.state);
        // this mission's own later actions are undone with the state; the others' are not
        self.done.retain(|d| d.seq <= cp.seq || d.mission != id);
        let mut quiet = Out::default();
        for d in self.done.iter().filter(|d| d.seq > cp.seq) {
            g.run_actions(&d.actions, w, &mut quiet);
        }
        self.failed.remove(id);
        let old = self.active.remove(id);
        // the clock goes on from the checkpoint, but always leaves a fair part of the limit
        let elapsed = def.time_limit.map_or(cp.elapsed, |t| cp.elapsed.min(t * 0.75));
        let run = Run {
            mission: id.into(),
            node: cp.node.clone(),
            checkpoint: Some(cp.clone()),
            elapsed,
            attempts: attempts + 1,
            autoplay: old.as_ref().map(|o| o.autoplay).unwrap_or_default(),
            auto_choices: old.map(|o| o.auto_choices).unwrap_or_default(),
            ..Default::default()
        };
        self.active.insert(id.into(), run);
        self.focus = Some(id.into());
        g.mission_view.insert(id.into(), ("active".into(), self.outcome(id).map(String::from)));
        out.event("mission_retried", json!({"id": id, "node": cp.node, "checkpoint": cp.name, "attempt": attempts + 1}));
        // back to where the checkpoint was, or a goal the player failed next to would be met at once
        let pos = cp.position.unwrap_or(w.player_pos);
        if dist2d(pos, w.player_pos) > 2.0 {
            out.effect(Effect::Teleport { position: pos });
        }
        self.advance(id, 0.0, &WorldView { player_pos: pos, ..*w }, &[], g, out);
        Ok(cp.node)
    }

    /// Pick a dialogue choice (index into the choices offered, as `dialogue` lists them).
    pub fn choose(&mut self, id: Option<&str>, index: usize, g: &mut Gameplay, w: &WorldView, out: &mut Out) -> Result<Value, String> {
        let id = self.waiting_id(id)?;
        let offered = self.offered_choices(&id, g, w);
        let Some((_, real)) = offered.iter().find(|(shown, _)| *shown == index) else {
            return Err(if offered.is_empty() {
                format!("mission '{id}' offers no choice now (their conditions do not hold)")
            } else {
                format!("mission '{id}' offers choices 0..{}", offered.len() - 1)
            });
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
        if run.awaiting_choice && !run.offered.is_empty() {
            // what the runtime last offered: the HUD, the keys and the tools then always agree
            return run.offered.iter().copied().filter(|i| *i < choices.len()).enumerate().collect();
        }
        choices.iter().enumerate().filter(|(_, c)| c.cond.as_ref().is_none_or(|k| k.eval(g, w))).map(|(i, _)| i).enumerate().collect()
    }

    /// Every frame: start missions whose trigger holds, then move each running one along.
    pub fn tick(&mut self, dt: f64, w: &WorldView, events: &[GameEvent], g: &mut Gameplay, out: &mut Out) {
        self.tick_from(dt, w, events, 0, g, out);
    }

    /// `tick` with the first `carried` events kept from before this frame: a mission node entered in
    /// the meantime skips the ones that happened before it.
    pub fn tick_from(&mut self, dt: f64, w: &WorldView, events: &[GameEvent], carried: usize, g: &mut Gameplay, out: &mut Out) {
        let running: Vec<String> = self.active.keys().cloned().collect();
        // a mission that failed starts by itself again only after its trigger was left
        let left: Vec<String> = self
            .failed
            .iter()
            .filter(|(_, f)| !f.armed)
            .filter(|(id, _)| self.defs.get(*id).and_then(|d| d.start_when.as_ref()).is_some_and(|c| !c.eval(g, w)))
            .map(|(id, _)| id.clone())
            .collect();
        for id in left {
            if let Some(f) = self.failed.get_mut(&id) {
                f.armed = true;
            }
        }
        let starts: Vec<String> = self
            .defs
            .values()
            .filter(|d| d.start_when.is_some() && !self.active.contains_key(&d.id))
            .filter(|d| !self.completed.contains_key(&d.id) || d.repeatable)
            .filter(|d| self.failed.get(&d.id).is_none_or(|f| f.armed))
            .filter(|d| self.available(d, g, w) && d.start_when.as_ref().is_some_and(|c| c.eval(g, w)))
            .map(|d| d.id.clone())
            .collect();
        for id in starts {
            if let Err(e) = self.start(&id, g, w, out, 0) {
                out.event("action_failed", json!({"error": e}));
            }
        }
        for id in running {
            let Some(run) = self.active.get_mut(&id) else { continue };
            let skip = std::mem::take(&mut run.since).min(carried).min(events.len());
            self.advance(&id, dt, w, &events[skip..], g, out);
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
        let mut won = json!({});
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
                if !std::mem::replace(&mut run.looped, true) {
                    out.event("mission_warning", json!({"id": id, "node": run.node, "warning": "too many instant steps in one frame (a loop?)"}));
                }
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
                run.offered.clear();
                run.since = g.events_so_far(out);
                run.path.push(run.node.clone());
                if run.path.len() > MAX_PATH {
                    run.path.drain(..MAX_PATH / 4);
                }
                out.event("mission_node", json!({"id": id, "node": run.node, "type": node.type_name()}));
            } else {
                run.node_time += dt;
            }
            let next: Option<String> = match &node {
                NodeDef::Objective { text, goals, mode, next, actions, on_complete, time_limit, on_timeout, fail_if, .. } => {
                    if first {
                        run.progress = vec![0; goals.len()];
                        run.met = vec![false; goals.len()];
                        run.forced = vec![];
                        out.event("objective_started", json!({"id": id, "node": run.node, "text": text, "goals": goals.iter().map(|g| g.label()).collect::<Vec<_>>()}));
                        self.log(g.time, id, "objective", text);
                        self.act(id, actions, g, w, out);
                    }
                    // the mission may have been changed while this objective was running
                    run.progress.resize(goals.len(), 0);
                    run.met.resize(goals.len(), false);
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
                        let winner = self.update_goals(id, &mut run, goals, *mode, w, events, g, out);
                        let required: Vec<usize> = (0..goals.len()).filter(|&i| !goals[i].optional).collect();
                        let done = match mode {
                            GoalMode::All => required.iter().all(|&i| run.met[i]),
                            GoalMode::Any => winner.is_some() || required.is_empty() && !goals.is_empty() && run.met.iter().any(|m| *m),
                        };
                        if done {
                            out.event("objective_completed", json!({"id": id, "node": run.node, "text": text}));
                            self.act(id, on_complete, g, w, out);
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
                        run.choice = run.choice.filter(|c| *c < choices.len());
                        let offered: Vec<usize> = choices.iter().enumerate().filter(|(_, c)| c.cond.as_ref().is_none_or(|k| k.eval(g, w))).map(|(i, _)| i).collect();
                        run.offered.clone_from(&offered);
                        if !run.awaiting_choice && !offered.is_empty() {
                            run.awaiting_choice = true;
                            run.line_time = 0.0;
                            out.event(
                                "dialogue_choices",
                                json!({"id": id, "node": run.node, "choices": offered.iter().enumerate().map(|(shown, &i)| json!({"index": shown, "text": choices[i].text})).collect::<Vec<_>>()}),
                            );
                        } else if !first && run.awaiting_choice {
                            run.line_time += dt;
                        }
                        if auto && run.choice.is_none() {
                            let k = run.choices.len();
                            let want = run.auto_choices.get(k).copied().unwrap_or(0);
                            run.choice = offered.get(want).or(offered.first()).copied();
                        }
                        if run.choice.is_none() && choice_seconds.is_some_and(|s| run.line_time >= s) {
                            run.choice = Some(*default_choice).filter(|c| offered.contains(c)).or(offered.first().copied());
                        }
                        if offered.is_empty() && next.is_some() {
                            // nothing to choose: the dialogue's own `next` is the way on
                            run.awaiting_choice = false;
                            next.clone()
                        } else if offered.is_empty() {
                            if !run.warned {
                                run.warned = true;
                                out.event("mission_warning", json!({"id": id, "node": run.node, "warning": "no choice is available"}));
                            }
                            None
                        } else if let Some(c) = run.choice.take() {
                            run.awaiting_choice = false;
                            let ch = &choices[c];
                            run.choices.push((run.node.clone(), c));
                            out.event("choice_made", json!({"id": id, "node": run.node, "index": c, "text": ch.text}));
                            self.log(g.time, id, "choice", &ch.text);
                            self.act(id, &ch.actions, g, w, out);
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
                    self.act(id, actions, g, w, out);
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
                    if def.retry != Retry::Start {
                        run.checkpoint = Some(self.checkpoint(next, &label, run.elapsed, g, w));
                    }
                    out.event("checkpoint_reached", json!({"id": id, "name": label}));
                    if *save {
                        out.effect(Effect::Save { slot: "checkpoint".into() });
                    }
                    Some(next.clone())
                }
                NodeDef::Cinematic { name, seconds, actions, skippable, next } => {
                    if first {
                        out.event("cinematic_started", json!({"id": id, "name": name, "seconds": seconds}));
                        self.act(id, actions, g, w, out);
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
                    let mut r = self.roll(g.time) * total;
                    let mut pick = options.iter().rfind(|o| o.weight > 0.0).or(options.last()).map(|o| o.next.clone());
                    for o in options.iter().filter(|o| o.weight > 0.0) {
                        r -= o.weight;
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
                    rewards(actions, g, w, &mut won);
                    self.act(id, actions, g, w, out);
                    result = Some(Ok(outcome.clone()));
                    None
                }
            };
            match next {
                Some(n) => {
                    run.node = n;
                    run.entered = false;
                    run.skip = false;
                    run.warned = false;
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
                rewards(&def.on_complete, g, w, &mut won);
                out.event(
                    "mission_completed",
                    json!({"id": id, "title": def.display_title(), "outcome": outcome, "seconds": run.elapsed, "path": run.path, "simulated": run.simulated, "rewards": won, "attempts": run.attempts}),
                );
                self.log(g.time, id, "completed", &format!("{} ({})", def.display_title(), if outcome.is_empty() { "done" } else { &outcome }));
                g.mission_view.insert(id.into(), ("done".into(), Some(outcome.clone())));
                self.completed.insert(id.to_string(), Completion { outcome, time: g.time, times, path: run.path.clone() });
                self.failed.remove(id);
                self.act(id, &def.on_complete, g, w, out);
                out.effect(Effect::UiRemove { prefix: format!("mission.{id}") });
                if self.focus.as_deref() == Some(id) {
                    self.focus = self.active.keys().next().cloned();
                }
                self.prune_done();
            }
            Some(Err(reason)) => {
                let retry = match def.retry {
                    Retry::None => None,
                    _ => run.checkpoint.clone(),
                };
                out.event(
                    "mission_failed",
                    json!({"id": id, "title": def.display_title(), "reason": reason, "node": run.node, "path": run.path, "can_retry": retry.is_some(), "checkpoint": retry.as_ref().map(|c| c.name.clone()), "attempts": run.attempts}),
                );
                self.log(g.time, id, "failed", &reason);
                g.mission_view.insert(id.into(), ("failed".into(), self.outcome(id).map(String::from)));
                self.failed.insert(id.to_string(), Failure { reason, time: g.time, retry, attempts: run.attempts, armed: false });
                self.act(id, &def.on_fail, g, w, out);
                out.effect(Effect::UiRemove { prefix: format!("mission.{id}") });
                if self.focus.as_deref() == Some(id) {
                    self.focus = self.active.keys().next().cloned();
                }
            }
        }
    }

    /// Update each goal of an objective; returns the index of a goal met this frame.
    #[allow(clippy::too_many_arguments)]
    fn update_goals(&mut self, id: &str, run: &mut Run, goals: &[Goal], mode: GoalMode, w: &WorldView, events: &[GameEvent], g: &mut Gameplay, out: &mut Out) -> Option<usize> {
        let mut winner = None;
        let auto = run.autoplay == AutoPlay::On;
        for (i, goal) in goals.iter().enumerate() {
            if run.met.get(i).copied().unwrap_or(true) {
                // with several goals to meet, one about how things stand must still hold at the end:
                // the item was sold again, the police are back
                let holds = match goal.kind() {
                    _ if mode == GoalMode::Any || goal.optional || run.forced.get(i).copied().unwrap_or(false) => true,
                    Some(GoalKind::Item) => g.inventory.count(goal.item.as_deref().unwrap_or("")) >= goal.count,
                    Some(GoalKind::When) => goal.when.as_ref().is_none_or(|c| c.momentary() || c.eval(g, w)),
                    _ => true,
                };
                if !holds {
                    run.met[i] = false;
                    out.event("goal_lost", json!({"id": id, "node": run.node, "goal": i, "text": goal.label()}));
                }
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
                        run.progress[i] = run.progress[i].saturating_add(n);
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
                    run.force(i);
                    true
                });
            if met {
                run.met[i] = true;
                if goal.optional {
                    if let Some(v) = &goal.bonus_var {
                        let set = [Action::Set { var: v.clone(), value: json!(true) }];
                        self.act(id, &set, g, w, out);
                    }
                    out.event("bonus_met", json!({"id": id, "node": run.node, "goal": i, "text": goal.label()}));
                } else if winner.is_none() {
                    winner = Some(i);
                }
            }
        }
        winner
    }

    /// The next random number, 0..1. The game's clock is mixed in, so two games do not both take
    /// the same way through a `random` node.
    fn roll(&mut self, time: f64) -> f64 {
        self.rng = self.rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng ^ time.to_bits();
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Where a goal is in the world now, if it is anywhere: the point to reach, the nearest actor to
    /// find or take out, the interaction to use, the place a condition names.
    pub fn goal_position(goal: &Goal, g: &Gameplay, w: &WorldView) -> Option<[f64; 3]> {
        let nearest = |tag: &str| {
            w.actors
                .iter()
                .filter(|a| a.has_tag(tag) && g.combat.actors.get(&a.id).is_none_or(|f| !f.dead))
                .min_by(|a, b| dist2d(a.pos, w.player_pos).total_cmp(&dist2d(b.pos, w.player_pos)))
                .map(|a| a.pos)
        };
        match goal.kind()? {
            GoalKind::Reach => goal.reach,
            GoalKind::ReachActor => nearest(goal.reach_actor.as_deref()?),
            GoalKind::Kill => nearest(goal.kill.as_deref()?),
            GoalKind::Interact => match g.interact.defs.get(goal.interact.as_deref()?)?.place() {
                (Some(p), _) => Some(p),
                (None, Some(tag)) => nearest(tag),
                _ => None,
            },
            GoalKind::When => match goal.when.as_ref()?.place()? {
                (Some(p), _) => Some(p),
                (None, tag) => nearest(tag?),
            },
            _ => None,
        }
    }

    /// Everything the HUD can show about one goal.
    fn goal_view(i: usize, goal: &Goal, run: &Run, marker: bool, g: &Gameplay, w: &WorldView) -> Value {
        let met = run.met.get(i).copied().unwrap_or(false);
        let counted = run.progress.get(i).copied().unwrap_or(0).min(goal.count);
        let mut v = json!({"text": goal.label(), "met": met, "optional": goal.optional, "kind": goal.kind()});
        let mut progress = 0.0;
        if goal.count > 1 {
            let n = if goal.kind() == Some(GoalKind::Item) { g.inventory.count(goal.item.as_deref().unwrap_or("")).min(goal.count) } else { counted };
            v["count"] = json!(n);
            v["of"] = json!(goal.count);
            progress = n as f64 / goal.count as f64;
        }
        if let Some(s) = goal.survive {
            v["seconds_left"] = json!(round1((s - run.node_time).max(0.0)));
            progress = if s > 0.0 { (run.node_time / s).clamp(0.0, 1.0) } else { 1.0 };
        }
        v["progress"] = json!(if met { 1.0 } else { (progress * 1000.0).round() / 1000.0 });
        if matches!(goal.kind(), Some(GoalKind::Reach) | Some(GoalKind::ReachActor)) {
            v["radius"] = json!(goal.radius);
        }
        if marker {
            if let Some(p) = Self::goal_position(goal, g, w) {
                v["marker"] = json!(p);
                v["position"] = json!(p);
                v["distance"] = json!(round1(dist2d(w.player_pos, p)));
                if goal.kind() == Some(GoalKind::ReachActor) {
                    v["actor"] = json!(true);
                }
            }
        }
        v
    }

    /// What the HUD shows for the followed mission: title, objective, goals with progress and
    /// marker positions, the dialogue line and choices.
    pub fn hud(&self, g: &Gameplay, w: &WorldView) -> Option<Value> {
        self.view_of(self.focus.as_ref()?, g, w)
    }

    /// What the HUD would show for one running mission.
    pub fn view_of(&self, id: &str, g: &Gameplay, w: &WorldView) -> Option<Value> {
        let run = self.active.get(id)?;
        let def = self.defs.get(id)?;
        let node = def.nodes.get(&run.node)?;
        let mut v = json!({"id": id, "title": def.display_title(), "node": run.node, "type": node.type_name(), "elapsed": run.elapsed, "attempts": run.attempts});
        if let Some(t) = def.time_limit {
            v["time_left"] = json!((t - run.elapsed).max(0.0));
            v["time_total"] = json!(t);
        }
        match node {
            NodeDef::Objective { text, goals, marker, time_limit, mode, .. } => {
                v["objective"] = json!(text);
                if let Some(t) = time_limit {
                    v["time_left"] = json!((t - run.node_time).max(0.0));
                    v["time_total"] = json!(t);
                }
                let views: Vec<Value> = goals.iter().enumerate().map(|(i, gl)| Self::goal_view(i, gl, run, *marker, g, w)).collect();
                let required: Vec<&Value> = views.iter().filter(|v| v["optional"] != json!(true)).collect();
                // how far along: the average of the goals, or the best one when any will do
                let each = required.iter().map(|v| v["progress"].as_f64().unwrap_or(0.0));
                let progress = if *mode == GoalMode::Any { each.fold(0.0, f64::max) } else if required.is_empty() { 0.0 } else { each.sum::<f64>() / required.len() as f64 };
                v["progress"] = json!((progress * 1000.0).round() / 1000.0);
                // the place to go next: the nearest goal still open
                let near = required.iter().filter(|v| v["met"] == json!(false) && !v["marker"].is_null()).min_by(|a, b| a["distance"].as_f64().unwrap_or(0.0).total_cmp(&b["distance"].as_f64().unwrap_or(0.0)));
                if let Some(n) = near {
                    v["marker"] = n["marker"].clone();
                    v["distance"] = n["distance"].clone();
                }
                v["goals"] = json!(views);
            }
            NodeDef::Dialogue { lines, choices, choice_seconds, .. } => {
                // the last line stays up while the player picks a choice
                if let Some(l) = lines.get(run.line).or(if run.awaiting_choice { lines.last() } else { None }) {
                    v["speaker"] = json!(l.speaker);
                    v["mood"] = json!(l.mood);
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
            "completed": self.completed.iter().map(|(k, c)| json!({"id": k, "outcome": c.outcome, "times": c.times, "time": c.time})).collect::<Vec<_>>(),
            "failed": self.failed.iter().map(|(k, f)| json!({"id": k, "reason": f.reason, "can_retry": f.retry.is_some(), "checkpoint": f.retry.as_ref().map(|c| c.name.as_str()), "attempts": f.attempts})).collect::<Vec<_>>(),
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
