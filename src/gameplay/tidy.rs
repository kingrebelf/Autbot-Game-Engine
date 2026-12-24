//! Missions as a person would write them: `get_mission` and saved files leave out every field that
//! has its default value, and files are laid out to be read (known fields first, nodes in the order
//! they are played, short things on one line).

use super::mission::{Mission, NodeDef};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

/// The order of known fields; others follow by name.
const ORDER: &[&str] = &[
    "id", "do", "type", "title", "description", "category", "giver", "locked", "repeatable", "requires", "start_when", "start", "speaker", "from", "name", "text", "mood", "voice",
    "reach", "reach_actor", "event", "kill", "item", "interact", "when", "survive", "near", "near_actor", "dead", "flag", "mission", "state", "faction", "axis", "skill", "weapon", "contact", "radius", "count", "where", "if", "reason", "method", "params", "var", "op", "value", "weight", "amount",
    "lines", "mode", "goals", "choices", "cases", "options", "actions", "then", "else", "seconds", "choice_seconds", "default_choice", "time_limit", "fail_if", "retry", "on_start",
    "on_complete", "on_fail", "on_timeout", "outcome", "optional", "bonus_var", "marker", "save", "next", "nodes", "editor",
];

/// Where fields without a place in `ORDER` go: before `next`.
const LAST: usize = ORDER.len() - 3;

/// Leave out every field that changes nothing when it is missing.
fn strip<T: Serialize + DeserializeOwned + PartialEq>(x: &T) -> Value {
    fn paths(v: &Value, at: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
        match v {
            Value::Object(o) => {
                for (k, x) in o {
                    at.push(k.clone());
                    out.push(at.clone());
                    paths(x, at, out);
                    at.pop();
                }
            }
            Value::Array(a) => {
                for (i, x) in a.iter().enumerate() {
                    at.push(i.to_string());
                    paths(x, at, out);
                    at.pop();
                }
            }
            _ => {}
        }
    }
    let mut v = serde_json::to_value(x).unwrap_or_default();
    let mut all = vec![];
    paths(&v, &mut vec![], &mut all);
    for p in all {
        let (Some(k), at) = (p.last(), &p[..p.len() - 1]) else { continue };
        let ptr: String = at.iter().map(|s| format!("/{}", s.replace('~', "~0").replace('/', "~1"))).collect();
        // only empty things and plain values are defaults
        let Some(o) = v.pointer_mut(&ptr).and_then(|o| o.as_object_mut()) else { continue };
        if !o.get(k).is_some_and(|x| match x {
            Value::Object(o) => o.is_empty(),
            Value::Array(a) => a.is_empty(),
            _ => true,
        }) {
            continue;
        }
        let Some(old) = o.remove(k) else { continue };
        if serde_json::from_value::<T>(v.clone()).ok().as_ref() != Some(x) {
            if let Some(o) = v.pointer_mut(&ptr).and_then(|o| o.as_object_mut()) {
                o.insert(k.clone(), old);
            }
        }
    }
    v
}

/// The mission as JSON without the fields that have their default value.
pub fn value(m: &Mission) -> Value {
    let mut head = m.clone();
    head.nodes.clear();
    head.editor = Value::Null;
    let mut v = strip(&head);
    v["nodes"] = Value::Object(m.nodes.iter().map(|(k, n)| (k.clone(), strip::<NodeDef>(n))).collect::<Map<_, _>>());
    if !m.editor.is_null() {
        v["editor"] = m.editor.clone();
    }
    v
}

/// Node ids as the player comes to them, then the ones nothing leads to.
fn play_order(m: &Mission) -> Vec<&String> {
    let mut seen = BTreeSet::new();
    let mut order: Vec<&String> = vec![];
    let mut queue: std::collections::VecDeque<&String> = [&m.start].into();
    let exits: std::collections::BTreeMap<&String, Vec<String>> = m.nodes.iter().map(|(k, n)| (k, n.exits().into_iter().map(|e| e.0).collect())).collect();
    while let Some(id) = queue.pop_front() {
        let Some((id, to)) = exits.get_key_value(id) else { continue };
        if seen.insert(*id) {
            order.push(id);
            queue.extend(to.iter().filter_map(|t| m.nodes.get_key_value(t)).map(|(k, _)| k));
        }
    }
    order.extend(m.nodes.keys().filter(|k| !seen.contains(k)));
    order
}

fn line(v: &Value) -> String {
    match v {
        Value::Number(n) => match n.as_f64() {
            Some(f) if !n.is_i64() && !n.is_u64() && f.fract() == 0.0 && f.abs() < 1e15 => (f as i64).to_string(),
            _ => n.to_string(),
        },
        Value::Array(a) => format!("[{}]", a.iter().map(line).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!("{{{}}}", sorted(o).iter().map(|(k, x)| format!("{}: {}", json!(k), line(x))).collect::<Vec<_>>().join(", ")),
        v => v.to_string(),
    }
}

fn sorted(o: &Map<String, Value>) -> Vec<(&String, &Value)> {
    let mut v: Vec<_> = o.iter().collect();
    v.sort_by_key(|(k, _)| ORDER.iter().position(|x| x == k).unwrap_or(LAST));
    v
}

fn write(v: &Value, indent: usize, used: usize, out: &mut String) {
    let s = line(v);
    if used + s.chars().count() <= 150 || !matches!(v, Value::Array(_) | Value::Object(_)) {
        out.push_str(&s);
        return;
    }
    let pad = "  ".repeat(indent + 1);
    let (open, close) = if v.is_array() { ('[', ']') } else { ('{', '}') };
    out.push(open);
    let mut item = |key: Option<&String>, x: &Value, first: bool| {
        out.push_str(if first { "\n" } else { ",\n" });
        out.push_str(&pad);
        let k = key.map(|k| format!("{}: ", json!(k))).unwrap_or_default();
        out.push_str(&k);
        write(x, indent + 1, pad.len() + k.len(), out);
    };
    match v {
        Value::Array(a) => a.iter().enumerate().for_each(|(i, x)| item(None, x, i == 0)),
        Value::Object(o) => sorted(o).into_iter().enumerate().for_each(|(i, (k, x))| item(Some(k), x, i == 0)),
        _ => {}
    }
    out.push('\n');
    out.push_str(&"  ".repeat(indent));
    out.push(close);
}

/// The text of a mission file.
pub fn text(m: &Mission) -> String {
    let v = value(m);
    let mut out = String::from("{\n");
    let o = v.as_object().cloned().unwrap_or_default();
    let mut parts = vec![];
    for (k, x) in sorted(&o) {
        let mut s = format!("  {}: ", json!(k));
        if k == "nodes" {
            let nodes: Vec<String> = play_order(m).into_iter().map(|id| {
                let mut s = format!("    {}: ", json!(id));
                let used = s.len();
                write(&x[id.as_str()], 2, used, &mut s);
                s
            }).collect();
            s.push_str(&format!("{{\n{}\n  }}", nodes.join(",\n")));
        } else {
            let used = s.len();
            write(x, 1, used, &mut s);
        }
        parts.push(s);
    }
    out.push_str(&parts.join(",\n"));
    out.push_str("\n}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tidy_mission_is_the_same_mission_without_the_defaults() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/crime-city/missions");
        let dir = if std::path::Path::new(dir).exists() { dir } else { "/home/claude/wt-missions/examples/crime-city/missions" };
        let mut n = 0;
        for f in std::fs::read_dir(dir).unwrap() {
            let v: Value = serde_json::from_str(&std::fs::read_to_string(f.unwrap().path()).unwrap()).unwrap();
            let m = Mission::parse(&v).unwrap();
            let t = text(&m);
            assert!(!t.contains("null") && !t.contains("[]") && !t.contains("\"\""), "{t}");
            assert_eq!(Mission::parse(&serde_json::from_str(&t).unwrap()).unwrap(), m, "{t}");
            assert_eq!(Mission::parse(&value(&m)).unwrap(), m);
            n += 1;
        }
        assert!(n >= 6);
        // what changes something stays, also when it looks like a default
        let v = json!({"id": "m", "start": "b", "editor": {"note": null, "layout": {"a": [0, 0]}}, "nodes": {
            "a": {"type": "end"},
            "b": {"type": "objective", "text": "Go", "goals": [{"reach": [0, 0, 0], "radius": 5}], "marker": false, "next": "c"},
            "c": {"type": "action", "actions": [{"do": "set", "var": "x", "value": null}, {"do": "tool", "method": "t", "params": {"a": null, "b": "", "c": 0}}], "next": "a"}}});
        let m = Mission::parse(&v).unwrap();
        let t = text(&m);
        assert_eq!(Mission::parse(&serde_json::from_str(&t).unwrap()).unwrap(), m);
        let w = value(&m);
        assert_eq!((&w["nodes"]["b"]["marker"], &w["nodes"]["c"]["actions"][1]["params"], &w["editor"]), (&json!(false), &v["nodes"]["c"]["actions"][1]["params"], &v["editor"]));
        assert!(w["nodes"]["b"]["goals"][0].get("radius").is_none() && w.get("retry").is_none());
        assert!(t.find("\"b\": {").unwrap() < t.find("\"c\": {").unwrap() && t.find("\"c\": {").unwrap() < t.find("\"a\": {\"type").unwrap(), "in the order of play: {t}");
    }
}
