//! Static checks of a mission graph: broken links, unreachable nodes, dead ends, goals that can
//! never be met, unknown items or factions, missing endings. `create_mission` refuses errors and
//! reports warnings; `validate_mission` reports both.

use super::cond::Cond;
use super::mission::{GoalKind, GoalMode, Mission, NodeDef};
use super::{Action, Gameplay};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub ok: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub nodes: usize,
    pub endings: Vec<String>,
    pub unreachable: Vec<String>,
    /// Nodes from which no ending can be reached.
    pub dead_ends: Vec<String>,
}

/// Items, money and so on the mission itself hands out (so a goal "carry 3 keys" is possible).
fn given_items(actions: &[&Action], out: &mut BTreeSet<String>) {
    for a in actions {
        match a {
            Action::GiveItem { item, .. } => {
                out.insert(item.clone());
            }
            Action::If { then, otherwise, .. } => {
                let v: Vec<&Action> = then.iter().chain(otherwise.iter()).collect();
                given_items(&v, out);
            }
            _ => {}
        }
    }
}

fn action_refs(a: &Action, known: &super::KnownIds, where_: &str, w: &mut Vec<String>) {
    let mut check = |kind: &str, id: &str, set: &BTreeSet<String>| {
        if !set.contains(id) {
            w.push(format!("{where_}: action uses unknown {kind} '{id}'"));
        }
    };
    match a {
        Action::GiveItem { item, .. } | Action::TakeItem { item, .. } => check("item", item, &known.items),
        Action::Faction { faction, .. } => check("faction", faction, &known.factions),
        Action::Crime { crime, .. } => check("crime", crime, &known.crimes),
        Action::GiveWeapon { weapon, .. } => check("weapon", weapon, &known.weapons),
        Action::Property { property, .. } => check("property", property, &known.properties),
        Action::Contact { contact, .. } => check("contact", contact, &known.contacts),
        Action::StartMission { mission } | Action::StopMission { mission } | Action::UnlockMission { mission } => check("mission", mission, &known.missions),
        Action::StartActivity { activity } => check("activity", activity, &known.activities),
        Action::If { cond, then, otherwise } => {
            cond.check_refs(known, where_, w);
            for x in then.iter().chain(otherwise.iter()) {
                action_refs(x, known, where_, w);
            }
        }
        _ => {}
    }
}

pub fn validate(m: &Mission, g: &Gameplay) -> Report {
    let mut r = Report { nodes: m.nodes.len(), ..Default::default() };
    let mut known = g.known_ids();
    known.missions.insert(m.id.clone());
    if m.nodes.is_empty() {
        r.errors.push("the mission has no nodes".into());
    }
    if !m.nodes.contains_key(&m.start) {
        r.errors.push(format!("start node '{}' does not exist (nodes: {:?})", m.start, m.nodes.keys().collect::<Vec<_>>()));
    }
    if m.time_limit.is_some_and(|t| t <= 0.0) {
        r.errors.push("time_limit must be more than 0".into());
    }
    let conds = |c: &Cond, where_: &str, w: &mut Vec<String>| c.check_refs(&known, where_, w);
    if let Some(c) = &m.requires {
        conds(c, "requires", &mut r.warnings);
        let mut refs = vec![];
        c.refs(&mut refs);
        if refs.iter().any(|(k, id)| *k == "mission" && id == &m.id) {
            r.errors.push("the mission requires itself".into());
        }
    }
    if let Some(c) = &m.start_when {
        conds(c, "start_when", &mut r.warnings);
    }
    for f in &m.fail_if {
        conds(&f.cond, "fail_if", &mut r.warnings);
    }
    let mission_actions: Vec<&Action> = m.on_start.iter().chain(m.on_fail.iter()).chain(m.on_complete.iter()).collect();
    for a in &mission_actions {
        action_refs(a, &known, "mission actions", &mut r.warnings);
    }
    let mut given = BTreeSet::new();
    given_items(&mission_actions, &mut given);
    for n in m.nodes.values() {
        given_items(&n.actions(), &mut given);
    }

    // links
    let mut edges: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (id, n) in &m.nodes {
        let w = format!("node '{id}'");
        for (to, via) in n.exits() {
            if !m.nodes.contains_key(&to) {
                r.errors.push(format!("{w} ({via}) leads to '{to}', which does not exist"));
            }
        }
        edges.insert(id.as_str(), n.exits().into_iter().map(|(t, _)| t).collect());
        for a in n.actions() {
            action_refs(a, &known, &w, &mut r.warnings);
        }
        match n {
            NodeDef::Objective { goals, mode, next, time_limit, fail_if, text, .. } => {
                if text.trim().is_empty() {
                    r.warnings.push(format!("{w}: objective has no text for the HUD"));
                }
                if goals.is_empty() {
                    r.errors.push(format!("{w}: objective has no goals"));
                }
                if goals.iter().all(|g| g.optional) && !goals.is_empty() {
                    r.errors.push(format!("{w}: every goal is optional, so the objective completes at once"));
                }
                if next.is_none() && (*mode == GoalMode::All || goals.iter().any(|g| g.next.is_none() && !g.optional)) {
                    r.errors.push(format!("{w}: objective has no 'next' node"));
                }
                if time_limit.is_some_and(|t| t <= 0.0) {
                    r.errors.push(format!("{w}: time_limit must be more than 0"));
                }
                for f in fail_if {
                    conds(&f.cond, &w, &mut r.warnings);
                }
                for (i, gl) in goals.iter().enumerate() {
                    let gw = format!("{w} goal {i}");
                    match gl.kinds().len() {
                        0 => r.errors.push(format!("{gw}: needs one of reach, reach_actor, event, kill, item, interact, when, survive")),
                        1 => {}
                        _ => r.errors.push(format!("{gw}: sets several kinds of goal ({:?}); use one per goal", gl.kinds())),
                    }
                    if gl.count == 0 {
                        r.errors.push(format!("{gw}: count must be at least 1"));
                    }
                    if gl.next.is_some() && *mode == GoalMode::All {
                        r.warnings.push(format!("{gw}: a goal's 'next' is only used in mode 'any'"));
                    }
                    match gl.kind() {
                        Some(GoalKind::Reach) | Some(GoalKind::ReachActor) if gl.radius <= 0.0 => r.errors.push(format!("{gw}: radius must be more than 0")),
                        Some(GoalKind::Survive) if gl.survive.unwrap_or(0.0) <= 0.0 => r.errors.push(format!("{gw}: survive must be more than 0 seconds")),
                        Some(GoalKind::Survive) if time_limit.is_some_and(|t| t < gl.survive.unwrap_or(0.0)) && *mode == GoalMode::All => {
                            r.errors.push(format!("{gw}: survive {}s is longer than the objective's time limit", gl.survive.unwrap_or(0.0)))
                        }
                        Some(GoalKind::Item) => {
                            let it = gl.item.clone().unwrap_or_default();
                            if !known.items.contains(&it) && !given.contains(&it) {
                                r.warnings.push(format!("{gw}: item '{it}' is not defined and nothing in the mission gives it"));
                            }
                        }
                        Some(GoalKind::When) => {
                            if let Some(c) = &gl.when {
                                conds(c, &gw, &mut r.warnings);
                                if matches!(c.node, super::cond::Node::Const(false)) {
                                    r.errors.push(format!("{gw}: condition is always false"));
                                }
                            }
                        }
                        Some(GoalKind::Interact) => {
                            let id = gl.interact.clone().unwrap_or_default();
                            if !g.interact.has(&id) {
                                r.warnings.push(format!("{gw}: interaction '{id}' is not defined (yet)"));
                            }
                        }
                        _ => {}
                    }
                }
            }
            NodeDef::Dialogue { lines, choices, next, default_choice, choice_seconds } => {
                if lines.is_empty() && choices.is_empty() {
                    r.errors.push(format!("{w}: dialogue has no lines and no choices"));
                }
                if choices.is_empty() && next.is_none() {
                    r.errors.push(format!("{w}: dialogue has no choices and no 'next'"));
                }
                let gated = !choices.is_empty() && choices.iter().all(|c| c.cond.is_some());
                if !choices.is_empty() && next.is_some() && !gated {
                    r.warnings.push(format!("{w}: 'next' is not used when there are choices"));
                }
                if gated && next.is_none() {
                    r.warnings.push(format!("{w}: every choice has a condition; if none holds the dialogue waits forever (add an unconditional choice, or a 'next' to take then)"));
                }
                if choice_seconds.is_some() && *default_choice >= choices.len() {
                    r.errors.push(format!("{w}: default_choice {default_choice} is out of range"));
                }
                for (i, c) in choices.iter().enumerate() {
                    if c.text.trim().is_empty() {
                        r.errors.push(format!("{w} choice {i}: no text"));
                    }
                    if let Some(k) = &c.cond {
                        conds(k, &w, &mut r.warnings);
                    }
                }
                for (i, l) in lines.iter().enumerate() {
                    if l.text.trim().is_empty() {
                        r.warnings.push(format!("{w} line {i}: empty text"));
                    }
                }
            }
            NodeDef::Branch { cases, otherwise } => {
                if cases.is_empty() && otherwise.is_none() {
                    r.errors.push(format!("{w}: branch has no cases"));
                }
                if otherwise.is_none() && !cases.iter().any(|c| matches!(c.cond.node, super::cond::Node::Const(true))) {
                    r.warnings.push(format!("{w}: branch has no 'else'; if no case holds the mission waits there"));
                }
                for c in cases {
                    conds(&c.cond, &w, &mut r.warnings);
                }
            }
            NodeDef::Wait { seconds, .. } if *seconds < 0.0 => r.errors.push(format!("{w}: seconds must not be negative")),
            NodeDef::Cinematic { seconds, .. } if *seconds <= 0.0 => r.errors.push(format!("{w}: seconds must be more than 0")),
            NodeDef::Random { options } => {
                if options.is_empty() {
                    r.errors.push(format!("{w}: random has no options"));
                }
                if options.iter().all(|o| o.weight <= 0.0) {
                    r.errors.push(format!("{w}: every option has weight 0"));
                }
            }
            NodeDef::End { outcome, .. } => r.endings.push(if outcome.is_empty() { id.clone() } else { outcome.clone() }),
            _ => {}
        }
        if matches!(n, NodeDef::Action { next, .. } | NodeDef::Checkpoint { next, .. } if next == id) {
            r.errors.push(format!("{w}: leads to itself and would loop forever"));
        }
    }
    if r.endings.is_empty() && !m.nodes.is_empty() {
        r.errors.push("the mission has no 'end' node, so it can never be completed".into());
    }

    // reachable from the start
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut q: VecDeque<&str> = VecDeque::new();
    if m.nodes.contains_key(&m.start) {
        q.push_back(m.start.as_str());
    }
    while let Some(n) = q.pop_front() {
        if !seen.insert(n) {
            continue;
        }
        for t in edges.get(n).into_iter().flatten() {
            if let Some((k, _)) = m.nodes.get_key_value(t) {
                q.push_back(k.as_str());
            }
        }
    }
    r.unreachable = m.nodes.keys().filter(|k| !seen.contains(k.as_str())).cloned().collect();
    for u in &r.unreachable {
        r.warnings.push(format!("node '{u}' can never be reached from the start"));
    }
    // nodes that cannot reach an ending (fail counts as an ending of sorts, but a mission stuck in a
    // loop of instant nodes or that only ever fails is reported)
    let mut can_end: BTreeSet<&str> = m.nodes.iter().filter(|(_, n)| matches!(n, NodeDef::End { .. } | NodeDef::Fail { .. })).map(|(k, _)| k.as_str()).collect();
    loop {
        let before = can_end.len();
        for (k, ts) in &edges {
            if !can_end.contains(k) && ts.iter().any(|t| can_end.contains(t.as_str())) {
                can_end.insert(k);
            }
        }
        if can_end.len() == before {
            break;
        }
    }
    r.dead_ends = m.nodes.keys().filter(|k| seen.contains(k.as_str()) && !can_end.contains(k.as_str())).cloned().collect();
    for d in &r.dead_ends {
        r.errors.push(format!("node '{d}' can never reach an end or fail node (a dead end or a loop with no way out)"));
    }
    let mut can_win: BTreeSet<&str> = m.nodes.iter().filter(|(_, n)| matches!(n, NodeDef::End { .. })).map(|(k, _)| k.as_str()).collect();
    loop {
        let before = can_win.len();
        for (k, ts) in &edges {
            if !can_win.contains(k) && ts.iter().any(|t| can_win.contains(t.as_str())) {
                can_win.insert(k);
            }
        }
        if can_win.len() == before {
            break;
        }
    }
    if m.nodes.contains_key(&m.start) && !can_win.contains(m.start.as_str()) {
        r.errors.push("no path from the start reaches an 'end' node: the mission can only fail".into());
    }
    // dependency cycles between missions
    if let Some(cycle) = dependency_cycle(m, g) {
        r.errors.push(format!("missions require each other in a circle: {}", cycle.join(" -> ")));
    }
    r.ok = r.errors.is_empty();
    r
}

fn required_missions(c: &Option<Cond>) -> Vec<String> {
    let mut refs = vec![];
    if let Some(c) = c {
        c.refs(&mut refs);
    }
    refs.into_iter().filter(|(k, _)| *k == "mission").map(|(_, id)| id).collect()
}

fn dependency_cycle(m: &Mission, g: &Gameplay) -> Option<Vec<String>> {
    let mut deps: BTreeMap<String, Vec<String>> = g.missions.defs.iter().map(|(k, d)| (k.clone(), required_missions(&d.requires))).collect();
    deps.insert(m.id.clone(), required_missions(&m.requires));
    // depth-first from this mission
    fn walk(n: &str, target: &str, deps: &BTreeMap<String, Vec<String>>, path: &mut Vec<String>, seen: &mut BTreeSet<String>) -> bool {
        for d in deps.get(n).into_iter().flatten() {
            path.push(d.clone());
            if d == target {
                return true;
            }
            if seen.insert(d.clone()) && walk(d, target, deps, path, seen) {
                return true;
            }
            path.pop();
        }
        false
    }
    let mut path = vec![m.id.clone()];
    let mut seen = BTreeSet::new();
    if walk(&m.id, &m.id, &deps, &mut path, &mut seen) { Some(path) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn check(v: serde_json::Value) -> Report {
        validate(&Mission::parse(&v).unwrap(), &Gameplay::default())
    }

    #[test]
    fn a_good_mission_passes() {
        let r = check(json!({"id": "m", "start": "a", "nodes": {
            "a": {"type": "objective", "text": "Go", "goals": [{"reach": [1, 0, 1]}], "next": "b"},
            "b": {"type": "end", "outcome": "ok"}}}));
        assert!(r.ok, "{:?}", r.errors);
        assert_eq!(r.endings, vec!["ok"]);
    }

    #[test]
    fn finds_broken_links_dead_ends_and_unreachable_nodes() {
        let r = check(json!({"id": "m", "start": "a", "nodes": {
            "a": {"type": "dialogue", "lines": [{"text": "hi"}], "choices": [{"text": "x", "next": "nowhere"}, {"text": "y", "next": "loop"}]},
            "loop": {"type": "wait", "seconds": 1, "next": "loop2"},
            "loop2": {"type": "wait", "seconds": 1, "next": "loop"},
            "orphan": {"type": "end"}}}));
        assert!(!r.ok);
        assert!(r.errors.iter().any(|e| e.contains("nowhere")), "{:?}", r.errors);
        assert!(r.dead_ends.contains(&"loop".to_string()));
        assert_eq!(r.unreachable, vec!["orphan"]);
        assert!(r.errors.iter().any(|e| e.contains("only fail")));
    }

    #[test]
    fn finds_bad_goals() {
        let r = check(json!({"id": "m", "start": "a", "nodes": {
            "a": {"type": "objective", "text": "x", "goals": [{"reach": [0, 0, 0], "event": "e"}, {"survive": 90}], "time_limit": 30, "next": "b"},
            "b": {"type": "end"}}}));
        assert!(r.errors.iter().any(|e| e.contains("several kinds")), "{:?}", r.errors);
        assert!(r.errors.iter().any(|e| e.contains("longer than")), "{:?}", r.errors);
    }

    #[test]
    fn finds_dependency_cycles() {
        let mut g = Gameplay::default();
        g.missions.add(Mission::parse(&json!({"id": "a", "requires": {"mission": "b"}, "start": "e", "nodes": {"e": {"type": "end"}}})).unwrap());
        let b = Mission::parse(&json!({"id": "b", "requires": {"mission": "a"}, "start": "e", "nodes": {"e": {"type": "end"}}})).unwrap();
        let r = validate(&b, &g);
        assert!(r.errors.iter().any(|e| e.contains("circle")), "{:?}", r.errors);
    }
}
