//! The mission simulator: plays a mission through every branch without the engine, and reports
//! what a player could run into.
//!
//! It runs the real mission runtime and the real game systems on copies of the game state, and
//! stands in for the world: it puts the player at `reach` goals, puts a stand-in actor next to the
//! player for `reach_actor`, raises the events `event`, `kill` and `interact` goals wait for, hands
//! over items a goal needs when the game can give them, and lets time pass for `survive`, `wait`,
//! dialogue lines and cinematics. At every decision it copies the game and follows each way on:
//! every dialogue choice, every `random` option, every goal of an `any` objective that leads
//! somewhere of its own, success and time-out of timed objectives, and both outcomes of branch cases
//! that depend on the world (where the player is, the time, what guards see, a script).
//!
//! The report lists every path (choices made, nodes visited, how it ended, what it gave the player),
//! the endings reached and missed, node and choice coverage, and the problems found: paths that get
//! stuck, loops, actions that fail (an unknown item, not enough money) and mission warnings.
//! `simulate_campaign` plays every mission of a game in the order their requirements allow.

use super::cond::Cond;
use super::mission::{GoalKind, GoalMode, Mission, NodeDef};
use super::{Action, ActorView, GameEvent, Gameplay, Out, WorldView};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SimOptions {
    /// Stop after this many paths.
    pub max_paths: usize,
    /// Simulated steps (decisions and waits) per path.
    pub max_steps: usize,
    /// A node visited more often than this on one path is reported as a loop.
    pub loop_limit: usize,
    /// Treat conditions that depend on the world as things a player can make true (default true).
    /// When false, a `when` goal on such a condition that does not hold is reported as stuck.
    pub assume_world: bool,
}

impl Default for SimOptions {
    fn default() -> Self {
        SimOptions { max_paths: 256, max_steps: 500, loop_limit: 8, assume_world: true }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct PathReport {
    /// Decisions taken: (node, what was picked).
    pub choices: Vec<(String, String)>,
    pub nodes: Vec<String>,
    /// completed, failed, stuck, loop or cut (step limit).
    pub result: String,
    /// The ending's outcome, the failure reason or why it got stuck.
    pub detail: String,
    pub seconds: f64,
    pub money: i64,
    pub xp: i64,
    pub items: BTreeMap<String, i64>,
    /// Things the simulator stood in for (world conditions assumed true, items handed over).
    pub assumed: Vec<String>,
    /// action_failed and mission_warning events, and other notable events.
    pub issues: Vec<String>,
    pub events_of_note: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct SimReport {
    pub mission: String,
    pub ok: bool,
    pub paths: Vec<PathReport>,
    pub paths_completed: usize,
    pub paths_failed: usize,
    pub paths_stuck: usize,
    /// True when max_paths cut the search short.
    pub truncated: bool,
    pub endings_reached: Vec<String>,
    pub endings_unreached: Vec<String>,
    pub node_coverage: Value,
    pub choice_coverage: Value,
    pub issues: Vec<String>,
}

/// One way through, in progress.
#[derive(Clone)]
struct State {
    g: Gameplay,
    time: f64,
    pos: [f64; 3],
    report: PathReport,
    steps: usize,
    visits: BTreeMap<String, usize>,
    stalls: usize,
    /// Set when the next step must follow a decision already taken (node to jump to, or a forced option).
    forced: Option<Forced>,
    /// Final state of a completed path (for the campaign).
    done: bool,
    /// Branch and random nodes the simulator decides itself.
    halts: BTreeSet<String>,
}

#[derive(Clone)]
enum Forced {
    Jump(String),
    Choice(usize),
    Goal(usize),
    Complete,
    Timeout,
}

const NOTABLE: &[&str] = &[
    "mission_completed", "mission_failed", "checkpoint_reached", "choice_made", "item_added", "item_removed", "money_changed", "level_up",
    "faction_changed", "reputation_changed", "wanted_changed", "mission_unlocked", "mission_started", "property_acquired", "contact_unlocked",
    "text_received", "activity_completed",
];

fn view<'a>(time: f64, pos: [f64; 3], actors: &'a [ActorView], events: &'a [GameEvent]) -> WorldView<'a> {
    let mut w = WorldView::empty();
    w.time = time;
    w.player_pos = pos;
    w.actors = actors;
    w.engine_events = events;
    w
}

/// Items the game can give: carried, handed out by an action anywhere, or sold in a shop.
fn obtainable(m: &Mission, g: &Gameplay) -> BTreeSet<String> {
    fn walk(a: &Action, out: &mut BTreeSet<String>) {
        match a {
            Action::GiveItem { item, .. } => {
                out.insert(item.clone());
            }
            Action::If { then, otherwise, .. } => then.iter().chain(otherwise.iter()).for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut s: BTreeSet<String> = g.inventory.items.iter().filter(|(_, n)| **n > 0).map(|(k, _)| k.clone()).collect();
    let all = |m: &Mission, s: &mut BTreeSet<String>| {
        for a in m.on_start.iter().chain(m.on_complete.iter()).chain(m.on_fail.iter()) {
            walk(a, s);
        }
        for n in m.nodes.values() {
            for a in n.actions() {
                walk(a, s);
            }
        }
    };
    all(m, &mut s);
    for other in g.missions.defs.values() {
        all(other, &mut s);
    }
    for shop in g.economy.shops.values() {
        for st in &shop.stock {
            s.insert(st.item.clone());
        }
    }
    s
}

impl State {
    fn tick(&mut self, id: &str, dt: f64, actors: &[ActorView], events: &[GameEvent]) {
        self.time += dt;
        let w = view(self.time, self.pos, actors, events);
        let mut out = Out::default();
        self.g.tick(dt, &w, &mut out);
        self.absorb(id, out);
    }

    fn absorb(&mut self, id: &str, out: Out) {
        for e in out.events {
            match e.kind.as_str() {
                "action_failed" => self.report.issues.push(format!("action failed: {}", e.data.get("error").and_then(|x| x.as_str()).unwrap_or("?"))),
                "mission_warning" if e.data.get("id").and_then(|x| x.as_str()) == Some(id) && !self.halts.contains(e.data["node"].as_str().unwrap_or("")) => {
                    self.report.issues.push(format!("node '{}': {}", e.data["node"].as_str().unwrap_or(""), e.data["warning"].as_str().unwrap_or("")))
                }
                "mission_completed" if e.data.get("id").and_then(|x| x.as_str()) == Some(id) => {
                    self.report.result = "completed".into();
                    self.report.detail = e.data["outcome"].as_str().unwrap_or("").to_string();
                }
                "mission_failed" if e.data.get("id").and_then(|x| x.as_str()) == Some(id) => {
                    self.report.result = "failed".into();
                    self.report.detail = e.data["reason"].as_str().unwrap_or("").to_string();
                    // the way it went, up to the node it failed at
                    self.report.nodes = serde_json::from_value(e.data["path"].clone()).unwrap_or_default();
                }
                _ => {}
            }
            if NOTABLE.contains(&e.kind.as_str()) && self.report.events_of_note.len() < 60 {
                let short = match e.kind.as_str() {
                    "item_added" | "item_removed" => format!("{} {}", e.kind, e.data.get("item").and_then(|x| x.as_str()).unwrap_or("")),
                    "choice_made" => format!("choice: {}", e.data["text"].as_str().unwrap_or("")),
                    "mission_started" | "mission_unlocked" => format!("{} {}", e.kind, e.data["id"].as_str().unwrap_or("")),
                    _ => e.kind.clone(),
                };
                self.report.events_of_note.push(short);
            }
        }
    }

    fn set_node(&mut self, id: &str, node: &str) {
        if let Some(r) = self.g.missions.active.get_mut(id) {
            r.node = node.to_string();
            r.entered = false;
        }
        self.tick(id, 0.0, &[], &[]);
    }

    /// A fingerprint of progress: if a step does not change it, the path is not moving.
    fn progress_key(&self, id: &str) -> String {
        match self.g.missions.active.get(id) {
            Some(r) => format!("{}|{:?}|{:?}|{}|{}|{}", r.node, r.met, r.progress, r.line, r.awaiting_choice, r.path.len()),
            None => "ended".into(),
        }
    }
}

/// Play a mission through every branch. The mission is added to a copy of `g` (replacing one with
/// the same id) and started whatever its requirements say.
pub fn simulate(m: &Mission, g: &Gameplay, opts: &SimOptions) -> SimReport {
    let (report, _) = simulate_full(m, g, opts);
    report
}

fn simulate_full(m: &Mission, g: &Gameplay, opts: &SimOptions) -> (SimReport, Vec<Gameplay>) {
    let id = m.id.clone();
    let mut rep = SimReport { mission: id.clone(), ..Default::default() };
    let mut base = g.clone();
    base.missions.active.remove(&id);
    base.missions.failed.remove(&id);
    // The runtime settles branch and random nodes the moment it reaches them. The simulator wants
    // to stop there and follow every way on, so in its copy those nodes become empty branches (the
    // runtime waits at them) and it decides from the real mission.
    let mut sim_m = m.clone();
    let mut halts: BTreeSet<String> = BTreeSet::new();
    for (k, n) in sim_m.nodes.iter_mut() {
        if matches!(n, NodeDef::Branch { .. } | NodeDef::Random { .. }) {
            *n = NodeDef::Branch { cases: vec![], otherwise: None };
            halts.insert(k.clone());
        }
    }
    base.missions.add(sim_m);
    let items_ok = obtainable(m, &base);
    let mut out = Out::default();
    let w0 = view(0.0, [0.0; 3], &[], &[]);
    let started = base.with_missions(|ms, g| ms.start_opts(&id, g, &w0, &mut out, 0, true, Default::default(), vec![]));
    if let Err(e) = started {
        rep.issues.push(format!("cannot start: {e}"));
        return (rep, vec![]);
    }
    let money0 = g.economy.money;
    let xp0 = g.progression.xp as i64;
    let items0 = g.inventory.items.clone();
    let mut first = State { g: base, time: 0.0, pos: [0.0; 3], report: PathReport::default(), steps: 0, visits: BTreeMap::new(), stalls: 0, forced: None, done: false, halts };
    first.absorb(&id, out);
    first.g.flush_mission_ops(&w0, &mut Out::default());

    let mut stack = vec![first];
    let mut finished: Vec<State> = vec![];
    while let Some(mut st) = stack.pop() {
        if finished.len() >= opts.max_paths {
            rep.truncated = true;
            break;
        }
        loop {
            if !st.g.missions.active.contains_key(&id) {
                if st.report.result.is_empty() {
                    st.report.result = "failed".into();
                    st.report.detail = "the mission stopped".into();
                }
                st.done = st.report.result == "completed";
                break;
            }
            if st.steps >= opts.max_steps {
                st.report.result = "cut".into();
                st.report.detail = format!("more than {} steps", opts.max_steps);
                break;
            }
            st.steps += 1;
            let before = st.progress_key(&id);
            let node_id = st.g.missions.active[&id].node.clone();
            let v = st.visits.entry(node_id.clone()).or_default();
            if st.forced.is_none() {
                *v += 1;
            }
            if *v > opts.loop_limit {
                st.report.result = "loop".into();
                st.report.detail = format!("node '{node_id}' visited more than {} times", opts.loop_limit);
                break;
            }
            let Some(node) = m.nodes.get(&node_id).cloned() else {
                st.report.result = "stuck".into();
                st.report.detail = format!("node '{node_id}' does not exist");
                break;
            };
            let forced = st.forced.take();
            if let Err(stuck) = step(&id, &node_id, &node, &mut st, forced, &mut stack, &items_ok, opts) {
                st.report.result = "stuck".into();
                st.report.detail = stuck;
                break;
            }
            if st.progress_key(&id) == before && st.forced.is_none() {
                st.stalls += 1;
                if st.stalls >= 3 {
                    st.report.result = "stuck".into();
                    st.report.detail = format!("no progress at node '{node_id}' ({})", node.type_name());
                    break;
                }
            } else {
                st.stalls = 0;
            }
        }
        st.report.seconds = (st.time * 10.0).round() / 10.0;
        st.report.money = st.g.economy.money - money0;
        st.report.xp = st.g.progression.xp as i64 - xp0;
        let keys: BTreeSet<&String> = items0.keys().chain(st.g.inventory.items.keys()).collect();
        for k in keys {
            let d = *st.g.inventory.items.get(k).unwrap_or(&0) as i64 - *items0.get(k).unwrap_or(&0) as i64;
            if d != 0 {
                st.report.items.insert(k.clone(), d);
            }
        }
        st.report.nodes = st.g.missions.completed.get(&id).filter(|_| st.report.result == "completed").map(|c| c.path.clone()).unwrap_or_else(|| {
            st.g.missions.active.get(&id).map(|r| r.path.clone()).unwrap_or_else(|| st.report.nodes.clone())
        });
        if st.report.nodes.is_empty() {
            st.report.nodes = st.visits.keys().cloned().collect();
        }
        finished.push(st);
    }
    if !stack.is_empty() {
        rep.truncated = true;
    }

    // summary
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut choices_taken: BTreeSet<(String, String)> = BTreeSet::new();
    let mut endings: BTreeSet<String> = BTreeSet::new();
    for st in &finished {
        visited.extend(st.report.nodes.iter().cloned());
        visited.extend(st.visits.keys().cloned());
        choices_taken.extend(st.report.choices.iter().cloned());
        if st.report.result == "completed" {
            endings.insert(st.report.detail.clone());
        }
    }
    let all_endings: BTreeSet<String> = m.nodes.iter().filter_map(|(k, n)| if let NodeDef::End { outcome, .. } = n { Some(if outcome.is_empty() { k.clone() } else { outcome.clone() }) } else { None }).collect();
    // an ending with an empty outcome is reported by node id
    let endings: BTreeSet<String> = endings
        .into_iter()
        .map(|e| if e.is_empty() { m.nodes.iter().find(|(_, n)| matches!(n, NodeDef::End { outcome, .. } if outcome.is_empty())).map(|(k, _)| k.clone()).unwrap_or_default() } else { e })
        .collect();
    rep.endings_reached = endings.iter().cloned().collect();
    rep.endings_unreached = all_endings.difference(&endings).cloned().collect();
    let unvisited: Vec<&String> = m.nodes.keys().filter(|k| !visited.contains(*k)).collect();
    rep.node_coverage = json!({"visited": m.nodes.len() - unvisited.len(), "total": m.nodes.len(), "unvisited": unvisited});
    let mut total_choices = 0;
    let mut missed = vec![];
    for (k, n) in &m.nodes {
        if let NodeDef::Dialogue { choices, .. } = n {
            for c in choices {
                total_choices += 1;
                if !choices_taken.contains(&(k.clone(), format!("choice: {}", c.text))) {
                    missed.push(format!("{k}: {}", c.text));
                }
            }
        }
    }
    rep.choice_coverage = json!({"taken": total_choices - missed.len(), "total": total_choices, "missed": missed});
    rep.paths_completed = finished.iter().filter(|s| s.report.result == "completed").count();
    rep.paths_failed = finished.iter().filter(|s| s.report.result == "failed").count();
    rep.paths_stuck = finished.iter().filter(|s| matches!(s.report.result.as_str(), "stuck" | "loop" | "cut")).count();
    for st in &finished {
        if matches!(st.report.result.as_str(), "stuck" | "loop" | "cut") {
            rep.issues.push(format!("{} after {}: {}", st.report.result, describe(&st.report.choices), st.report.detail));
        }
        for i in &st.report.issues {
            let s = format!("{i} (after {})", describe(&st.report.choices));
            if !rep.issues.contains(&s) && rep.issues.len() < 100 {
                rep.issues.push(s);
            }
        }
    }
    if rep.paths_completed == 0 {
        rep.issues.push("no path completes the mission".into());
    }
    let errors = finished.iter().any(|s| s.report.issues.iter().any(|i| i.starts_with("action failed")));
    rep.ok = rep.paths_stuck == 0 && rep.paths_completed > 0 && !errors;
    // one end state per ending, for the campaign
    let mut final_states = vec![];
    let mut outcomes = BTreeSet::new();
    for s in finished.iter().filter(|s| s.done) {
        if outcomes.insert(s.report.detail.clone()) {
            let mut g = s.g.clone();
            g.missions.defs.insert(id.clone(), m.clone());
            g.missions.active.clear();
            final_states.push(g);
        }
    }
    rep.paths = finished.into_iter().map(|s| s.report).collect();
    (rep, final_states)
}

fn describe(choices: &[(String, String)]) -> String {
    if choices.is_empty() { "no decisions".into() } else { choices.iter().map(|(n, c)| format!("{n}={c}")).collect::<Vec<_>>().join(", ") }
}

fn fork(st: &State, forced: Forced, label: (String, String), stack: &mut Vec<State>) {
    let mut s = st.clone();
    s.forced = Some(forced);
    s.report.choices.push(label);
    stack.push(s);
}

/// One simulated step at the current node. Decisions push the other ways on to `stack`.
#[allow(clippy::too_many_arguments)]
fn step(id: &str, node_id: &str, node: &NodeDef, st: &mut State, forced: Option<Forced>, stack: &mut Vec<State>, items_ok: &BTreeSet<String>, opts: &SimOptions) -> Result<(), String> {
    let (node_time, line, awaiting) = {
        let r = &st.g.missions.active[id];
        (r.node_time, r.line, r.awaiting_choice)
    };
    match node {
        NodeDef::Objective { goals, mode, time_limit, on_timeout, .. } => {
            let forced = match forced {
                Some(f) => f,
                None => {
                    // the ways on from here
                    let mut ways: Vec<(Forced, String)> = vec![];
                    if *mode == GoalMode::Any {
                        let mut plain = false;
                        for (i, g) in goals.iter().enumerate().filter(|(_, g)| !g.optional) {
                            if g.next.is_some() {
                                ways.push((Forced::Goal(i), format!("goal {i}: {}", g.label())));
                            } else if !plain {
                                plain = true;
                                ways.push((Forced::Goal(i), format!("goal {i}: {}", g.label())));
                            }
                        }
                    } else {
                        ways.push((Forced::Complete, "complete".into()));
                    }
                    if time_limit.is_some() && on_timeout.is_some() {
                        ways.push((Forced::Timeout, "timeout".into()));
                    }
                    let decide = ways.len() > 1;
                    let mut ways = ways.into_iter();
                    let (f0, l0) = ways.next().ok_or("objective has no goals")?;
                    for (f, l) in ways {
                        fork(st, f, (node_id.to_string(), l), stack);
                    }
                    if decide {
                        st.report.choices.push((node_id.to_string(), l0));
                    }
                    f0
                }
            };
            match forced {
                Forced::Timeout => {
                    let dt = time_limit.unwrap_or(0.0) - node_time + 0.01;
                    st.pos = [1.0e6, 0.0, 1.0e6];
                    st.tick(id, dt.max(0.01), &[], &[]);
                }
                Forced::Goal(i) => satisfy(id, node_id, i, &goals[i], st, items_ok, opts)?,
                _ => {
                    for (i, g) in goals.iter().enumerate().filter(|(_, g)| !g.optional) {
                        let still = st.g.missions.active.get(id).is_some_and(|r| r.node == node_id && !r.met.get(i).copied().unwrap_or(true));
                        if still {
                            satisfy(id, node_id, i, g, st, items_ok, opts)?;
                        }
                    }
                }
            }
        }
        NodeDef::Dialogue { lines, .. } => {
            if !awaiting && line < lines.len() {
                let dt = lines[line].duration() + 0.01;
                st.tick(id, dt, &[], &[]);
                return Ok(());
            }
            if !awaiting {
                st.tick(id, 0.01, &[], &[]);
                return Ok(());
            }
            let w = view(st.time, st.pos, &[], &[]);
            let offered = st.g.missions.offered_choices(id, &st.g, &w);
            if offered.is_empty() {
                return Err(format!("dialogue '{node_id}': no choice is available"));
            }
            let pick = match forced {
                Some(Forced::Choice(c)) => c,
                _ => {
                    let NodeDef::Dialogue { choices, .. } = node else { unreachable!() };
                    for (shown, real) in offered.iter().skip(1) {
                        fork(st, Forced::Choice(*shown), (node_id.to_string(), format!("choice: {}", choices[*real].text)), stack);
                    }
                    st.report.choices.push((node_id.to_string(), format!("choice: {}", choices[offered[0].1].text)));
                    offered[0].0
                }
            };
            let mut out = Out::default();
            let r = st.g.with_missions(|ms, g| ms.choose(Some(id), pick, g, &w, &mut out));
            st.absorb(id, out);
            st.g.flush_mission_ops(&w, &mut Out::default());
            r?;
        }
        NodeDef::Branch { cases, otherwise } => {
            if let Some(Forced::Jump(to)) = forced {
                st.set_node(id, &to);
                return Ok(());
            }
            let w = view(st.time, st.pos, &[], &[]);
            let mut targets: Vec<(String, String)> = vec![];
            let mut settled = false;
            for (i, c) in cases.iter().enumerate() {
                if c.cond.world_dependent() {
                    targets.push((c.next.clone(), format!("case {i} (world)")));
                } else if c.cond.eval(&st.g, &w) {
                    targets.push((c.next.clone(), format!("case {i}")));
                    settled = true;
                    break;
                }
            }
            if !settled {
                if let Some(e) = otherwise {
                    targets.push((e.clone(), "else".into()));
                }
            }
            if targets.is_empty() {
                return Err(format!("branch '{node_id}': no case holds and there is no else"));
            }
            let decide = targets.len() > 1;
            for (to, l) in targets.iter().skip(1) {
                fork(st, Forced::Jump(to.clone()), (node_id.to_string(), l.clone()), stack);
            }
            if decide {
                st.report.choices.push((node_id.to_string(), targets[0].1.clone()));
            }
            st.set_node(id, &targets[0].0);
        }
        NodeDef::Random { options } => {
            if let Some(Forced::Jump(to)) = forced {
                st.set_node(id, &to);
                return Ok(());
            }
            let opts_w: Vec<&super::mission::RandomOption> = options.iter().filter(|o| o.weight > 0.0).collect();
            let first = opts_w.first().ok_or_else(|| format!("random '{node_id}' has no options"))?;
            for (i, o) in opts_w.iter().enumerate().skip(1) {
                fork(st, Forced::Jump(o.next.clone()), (node_id.to_string(), format!("option {i}")), stack);
            }
            if opts_w.len() > 1 {
                st.report.choices.push((node_id.to_string(), "option 0".into()));
            }
            let to = first.next.clone();
            st.set_node(id, &to);
        }
        NodeDef::Wait { seconds, .. } | NodeDef::Cinematic { seconds, .. } => {
            let dt = (seconds - node_time).max(0.0) + 0.01;
            st.tick(id, dt, &[], &[]);
        }
        _ => st.tick(id, 0.01, &[], &[]),
    }
    Ok(())
}

/// Make one goal happen in the stand-in world.
fn satisfy(id: &str, node_id: &str, i: usize, g: &super::mission::Goal, st: &mut State, items_ok: &BTreeSet<String>, opts: &SimOptions) -> Result<(), String> {
    match g.kind() {
        Some(GoalKind::Reach) => {
            st.pos = g.reach.unwrap_or_default();
            st.tick(id, 0.1, &[], &[]);
        }
        Some(GoalKind::ReachActor) => {
            let a = ActorView { id: 900_000 + i as u32, pos: st.pos, yaw: 0.0, tags: vec![g.reach_actor.clone().unwrap_or_default()], name: "stand-in".into() };
            st.tick(id, 0.1, &[a], &[]);
        }
        Some(GoalKind::Event) | Some(GoalKind::Kill) | Some(GoalKind::Interact) => {
            let have = st.g.missions.active.get(id).and_then(|r| r.progress.get(i).copied()).unwrap_or(0);
            let need = g.count.saturating_sub(have).max(1);
            let ev = match g.kind() {
                Some(GoalKind::Event) => {
                    let mut data = g.matching.clone().unwrap_or_else(|| json!({}));
                    if let Some(t) = data.get("tag").cloned() {
                        data["tags"] = json!([t]);
                    }
                    GameEvent::new(g.event.as_deref().unwrap_or(""), data)
                }
                Some(GoalKind::Kill) => GameEvent::new("actor_killed", json!({"id": 0, "tags": [g.kill.clone().unwrap_or_default()], "by": "player"})),
                _ => GameEvent::new("interacted", json!({"id": g.interact.clone().unwrap_or_default(), "by": "player"})),
            };
            // an activity that is said to have ended has ended (it may be started again later)
            if ev.kind.starts_with("activity_") && st.g.activities.active.is_some() && st.g.activities.active.as_deref() == ev.data["id"].as_str() {
                let done = st.g.activities.active.take();
                st.g.activities.run = None;
                if ev.kind == "activity_completed" {
                    st.g.activities.done.extend(done);
                }
            }
            let evs: Vec<GameEvent> = (0..need.min(1000)).map(|_| ev.clone()).collect();
            st.tick(id, 0.1, &[], &evs);
        }
        Some(GoalKind::Item) => {
            let item = g.item.clone().unwrap_or_default();
            let have = st.g.inventory.count(&item);
            if have < g.count {
                if !items_ok.contains(&item) {
                    return Err(format!("objective '{node_id}' needs item '{item}', which nothing in the game gives or sells"));
                }
                let mut out = Out::default();
                st.g.inventory.add(&item, g.count - have, &mut out).map_err(|e| format!("objective '{node_id}': cannot carry {item}: {e}"))?;
                st.report.assumed.push(format!("{node_id}: got {} {item}", g.count - have));
                st.absorb(id, out);
            }
            st.tick(id, 0.1, &[], &[]);
        }
        Some(GoalKind::When) => {
            let c: &Cond = g.when.as_ref().ok_or("goal without a condition")?;
            let w = view(st.time, st.pos, &[], &[]);
            if !c.eval(&st.g, &w) {
                if opts.assume_world && (c.world_dependent() || c.achievable()) {
                    if let Some(r) = st.g.missions.active.get_mut(id) {
                        if let Some(m) = r.met.get_mut(i) {
                            *m = true;
                        }
                        r.force(i);
                    }
                    st.report.assumed.push(format!("{node_id}: {}", c.raw()));
                } else {
                    return Err(format!("objective '{node_id}': condition never becomes true: {}", c.raw()));
                }
            }
            st.tick(id, 0.1, &[], &[]);
        }
        Some(GoalKind::Survive) => {
            let t = st.g.missions.active.get(id).map(|r| r.node_time).unwrap_or(0.0);
            st.tick(id, (g.survive.unwrap_or(0.0) - t).max(0.0) + 0.01, &[], &[]);
        }
        None => return Err(format!("objective '{node_id}' goal {i} is not valid")),
    }
    Ok(())
}

/// How many different game states (combinations of mission endings) the campaign explores.
const MAX_WORLDS: usize = 64;

/// Play the whole campaign: start from `g`, play every mission that is available, and carry on
/// from each of its endings (so missions behind any choice are reached), up to 64 different
/// combinations of endings. Reports the order missions first became playable, each mission's
/// simulation (the first time it was played) and the missions that never become available.
pub fn simulate_campaign(g: &Gameplay, opts: &SimOptions) -> Value {
    let w0 = WorldView::empty();
    let mut order: Vec<String> = vec![];
    let mut results = serde_json::Map::new();
    let mut ok = true;
    let mut queue = std::collections::VecDeque::from([g.clone()]);
    let mut seen: BTreeSet<Vec<(String, String)>> = BTreeSet::new();
    let mut worlds = 0;
    while let Some(world) = queue.pop_front() {
        worlds += 1;
        if worlds > MAX_WORLDS {
            break;
        }
        let avail: Vec<String> = world.missions.defs.keys().filter(|id| world.missions.state_of(id, &world, &w0) == "available").cloned().collect();
        for id in avail {
            let m = world.missions.defs[&id].clone();
            let (rep, ends) = simulate_full(&m, &world, opts);
            if !results.contains_key(&id) {
                ok &= rep.ok;
                results.insert(id.clone(), json!({"ok": rep.ok, "paths": rep.paths.len(), "completed": rep.paths_completed, "endings_reached": rep.endings_reached, "endings_unreached": rep.endings_unreached, "issues": rep.issues}));
                order.push(id.clone());
            }
            for end in ends {
                let key: Vec<(String, String)> = end.missions.completed.iter().map(|(k, c)| (k.clone(), c.outcome.clone())).collect();
                if seen.insert(key) {
                    queue.push_back(end);
                }
            }
        }
    }
    let never: Vec<String> = g.missions.defs.keys().filter(|k| !results.contains_key(*k)).cloned().collect();
    if !never.is_empty() {
        ok = false;
    }
    json!({"ok": ok, "order": order, "missions": results, "never_available": never, "worlds_explored": worlds.min(MAX_WORLDS), "truncated": worlds > MAX_WORLDS})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diner() -> Value {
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

    #[test]
    fn diner_explores_both_choices() {
        let m = Mission::parse(&diner()).unwrap();
        let r = simulate(&m, &Gameplay::default(), &SimOptions::default());
        assert!(r.ok, "{:?}", r.issues);
        assert_eq!(r.paths.len(), 2);
        assert_eq!(r.endings_reached, vec!["helped", "walked"]);
        assert!(r.endings_unreached.is_empty());
        assert_eq!(r.node_coverage["visited"], 7);
        assert_eq!(r.choice_coverage["taken"], 2);
        let helped = r.paths.iter().find(|p| p.detail == "helped").unwrap();
        assert_eq!(helped.money, 500);
    }

    #[test]
    fn unobtainable_item_is_stuck() {
        let m = Mission::parse(&json!({"id": "m", "start": "a", "nodes": {
            "a": {"type": "objective", "text": "Find the key", "goals": [{"item": "gold_key"}], "next": "e"},
            "e": {"type": "end"}}}))
        .unwrap();
        let r = simulate(&m, &Gameplay::default(), &SimOptions::default());
        assert!(!r.ok);
        assert_eq!(r.paths_stuck, 1);
        assert!(r.issues.iter().any(|i| i.contains("gold_key")), "{:?}", r.issues);
        // given by the mission itself: fine
        let m2 = Mission::parse(&json!({"id": "m", "start": "g", "nodes": {
            "g": {"type": "action", "actions": [{"do": "give_item", "item": "gold_key"}], "next": "a"},
            "a": {"type": "objective", "text": "Find the key", "goals": [{"item": "gold_key"}], "next": "e"},
            "e": {"type": "end"}}}))
        .unwrap();
        assert!(simulate(&m2, &Gameplay::default(), &SimOptions::default()).ok);
    }

    #[test]
    fn world_dependent_branch_is_explored_both_ways() {
        let m = Mission::parse(&json!({"id": "m", "start": "b", "nodes": {
            "b": {"type": "branch", "cases": [{"if": {"time_between": [20, 6]}, "next": "night"}], "else": "day"},
            "night": {"type": "end", "outcome": "night"},
            "day": {"type": "end", "outcome": "day"}}}))
        .unwrap();
        let r = simulate(&m, &Gameplay::default(), &SimOptions::default());
        assert!(r.ok, "{:?}", r.issues);
        assert_eq!(r.endings_reached, vec!["day", "night"]);
    }

    #[test]
    fn state_branch_follows_state_and_reports_unreached_ending() {
        let m = Mission::parse(&json!({"id": "m", "start": "b", "nodes": {
            "b": {"type": "branch", "cases": [{"if": {"money": 1000}, "next": "rich"}], "else": "poor"},
            "rich": {"type": "end", "outcome": "rich"},
            "poor": {"type": "end", "outcome": "poor"}}}))
        .unwrap();
        let r = simulate(&m, &Gameplay::default(), &SimOptions::default());
        assert_eq!(r.endings_reached, vec!["poor"]);
        assert_eq!(r.endings_unreached, vec!["rich"]);
    }

    #[test]
    fn timeouts_random_any_goals_and_failures() {
        let m = Mission::parse(&json!({"id": "m", "start": "o", "nodes": {
            "o": {"type": "objective", "text": "Escape", "mode": "any", "goals": [
                {"reach": [50, 0, 0], "next": "r"}, {"event": "bribe_paid", "next": "e2"}], "time_limit": 30, "on_timeout": "caught"},
            "r": {"type": "random", "options": [{"next": "e1"}, {"next": "e2"}]},
            "caught": {"type": "fail", "reason": "Caught"},
            "e1": {"type": "end", "outcome": "a"},
            "e2": {"type": "end", "outcome": "b"}}}))
        .unwrap();
        let r = simulate(&m, &Gameplay::default(), &SimOptions::default());
        assert_eq!(r.paths.len(), 4, "{:#?}", r.paths.iter().map(|p| (&p.choices, &p.result)).collect::<Vec<_>>());
        assert_eq!(r.paths_failed, 1);
        let lost = r.paths.iter().find(|p| p.result == "failed").unwrap();
        assert_eq!(lost.nodes, ["o", "caught"], "a failed way is told up to where it failed");
        assert!(r.ok, "{:?}", r.issues);
    }

    #[test]
    fn loops_and_unknown_items_are_reported() {
        let m = Mission::parse(&json!({"id": "m", "start": "d", "nodes": {
            "d": {"type": "dialogue", "lines": [{"text": "again?"}], "choices": [{"text": "Again", "next": "d"}, {"text": "Stop", "next": "e"}]},
            "e": {"type": "end", "actions": [{"do": "money", "amount": -10}]}}}))
        .unwrap();
        let r = simulate(&m, &Gameplay::default(), &SimOptions { max_paths: 64, ..Default::default() });
        assert!(r.paths.iter().any(|p| p.result == "loop"));
        assert!(r.issues.iter().any(|i| i.contains("action failed")), "{:?}", r.issues);
        assert!(!r.ok);
    }

    #[test]
    fn campaign_follows_dependencies() {
        let mut g = Gameplay::default();
        g.define(&json!({"missions": [
            {"id": "one", "start": "e", "nodes": {"e": {"type": "end", "actions": [{"do": "unlock_mission", "mission": "three"}]}}},
            {"id": "two", "requires": {"mission": "one"}, "start": "e", "nodes": {"e": {"type": "end"}}},
            {"id": "three", "locked": true, "start": "e", "nodes": {"e": {"type": "end"}}},
            {"id": "never", "requires": {"flag": "impossible"}, "start": "e", "nodes": {"e": {"type": "end"}}}
        ]}))
        .unwrap();
        let r = simulate_campaign(&g, &SimOptions::default());
        assert_eq!(r["order"], json!(["one", "three", "two"]), "{r:#}");
        assert_eq!(r["never_available"], json!(["never"]));
        assert_eq!(r["ok"], false);
    }

    /// The example game in examples/crime-city: every mission validates and plays through.
    #[test]
    fn crime_city_example_is_sound() {
        let mut g = Gameplay::default();
        let w = g.define(&serde_json::from_str(include_str!("../../examples/crime-city/gameplay/definitions.json")).unwrap()).unwrap();
        assert!(w.is_empty(), "definition warnings: {w:?}");
        let files = [
            include_str!("../../examples/crime-city/missions/meet_the_contact.json"),
            include_str!("../../examples/crime-city/missions/the_chase.json"),
            include_str!("../../examples/crime-city/missions/new_work.json"),
            include_str!("../../examples/crime-city/missions/garage_payday.json"),
            include_str!("../../examples/crime-city/missions/side_debt_collector.json"),
            include_str!("../../examples/crime-city/missions/side_june_delivery.json"),
        ];
        // missions refer to each other, so warnings are checked below once all are loaded
        let all: Vec<Value> = files.iter().map(|f| serde_json::from_str(f).unwrap()).collect();
        g.define(&json!({"missions": all})).unwrap();
        assert_eq!(g.missions.defs.len(), files.len());
        for m in g.missions.defs.values() {
            let r = super::super::validate::validate(m, &g);
            assert!(r.ok && r.warnings.is_empty(), "{}: {:?} {:?}", m.id, r.errors, r.warnings);
            let s = simulate(m, &g, &SimOptions::default());
            assert!(s.ok, "{}: {:?}", m.id, s.issues);
            assert!(s.endings_unreached.is_empty(), "{}: unreached {:?}", m.id, s.endings_unreached);
        }
        let c = simulate_campaign(&g, &SimOptions::default());
        assert_eq!(c["ok"], true, "{c:#}");
    }
}
