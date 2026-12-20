//! The animation graph definition: JSON in, a checked tree out.
//!
//! `parse` checks the shape of a graph without a model (types, names of states and parameters,
//! ranges) and gives errors with the path of the bad value and a "did you mean". `bind` then checks it
//! against one model (clip and bone names) and works out what depends on the model: clip indices,
//! bone masks, additive reference poses and the root motion bone.

use crate::anim::{Model, Trs};
use crate::settings::suggest;
use glam::{Mat4, Quat, Vec3};
use serde_json::{Map, Value};

/// Most nodes (clips, blends, states...) one graph may have.
pub const MAX_NODES: usize = 1024;
const MAX_DEPTH: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Float,
    Bool,
    Trigger,
}

#[derive(Clone, Debug)]
pub struct ParamDef {
    pub name: String,
    pub kind: Kind,
    /// floats as they are, bools and triggers as 0 or 1
    pub default: f32,
}

/// A number written in the graph, or the name of a float parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Const(f32),
    Param(usize),
}

impl Num {
    pub fn get(&self, params: &[f32]) -> f32 {
        match self {
            Num::Const(x) => *x,
            Num::Param(i) => params.get(*i).copied().unwrap_or(0.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EventDef {
    pub name: String,
    /// seconds into the clip
    pub time: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    Linear,
    Smooth,
    EaseIn,
    EaseOut,
}

impl Curve {
    pub fn apply(&self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Curve::Linear => x,
            Curve::Smooth => x * x * (3.0 - 2.0 * x),
            Curve::EaseIn => x * x,
            Curve::EaseOut => 1.0 - (1.0 - x) * (1.0 - x),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cond {
    Cmp(usize, Op, f32),
    Bool(usize, bool),
    Trigger(usize),
}

impl Cond {
    pub fn test(&self, p: &[f32]) -> bool {
        let g = |i: &usize| p.get(*i).copied().unwrap_or(0.0);
        match self {
            Cond::Cmp(i, op, v) => {
                let x = g(i);
                match op {
                    Op::Lt => x < *v,
                    Op::Le => x <= *v,
                    Op::Gt => x > *v,
                    Op::Ge => x >= *v,
                    Op::Eq => (x - v).abs() < 1e-6,
                    Op::Ne => (x - v).abs() >= 1e-6,
                }
            }
            Cond::Bool(i, want) => (g(i) > 0.5) == *want,
            Cond::Trigger(i) => g(i) > 0.5,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Transition {
    /// None: from any state
    pub from: Option<usize>,
    pub to: usize,
    pub when: Vec<Cond>,
    /// normalised time of the source state (1 = the end of its first pass) it must have reached
    pub exit_time: Option<f32>,
    pub duration: f32,
    pub curve: Curve,
    pub priority: i32,
    /// start the target at the source's phase (keeps walk and run feet in step)
    pub match_phase: bool,
    /// an any-state transition may restart the state it is already in
    pub to_self: bool,
}

#[derive(Clone, Debug)]
pub struct Machine {
    pub states: Vec<(String, Node)>,
    pub start: usize,
    /// in the order they are tried: priority (high first), any-state first, then as written
    pub transitions: Vec<Transition>,
}

#[derive(Clone, Debug, Default)]
pub struct Mask {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    /// per node, 0 or 1 (bound)
    pub weights: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct Additive {
    /// clip and time of the reference pose (None: the first frame of the layer's clip, or the rest pose)
    pub reference: Option<(String, f32)>,
    /// bound
    pub pose: Vec<Trs>,
}

/// How a pose is put over another: weight, bone mask, override or additive.
#[derive(Clone, Debug)]
pub struct Overlay {
    pub weight: Num,
    pub mask: Option<Mask>,
    pub additive: Option<Additive>,
}

#[derive(Clone, Debug)]
pub enum Node {
    Clip { clip: String, idx: usize, speed: Num, looping: bool, events: Vec<EventDef> },
    Blend1d { param: usize, points: Vec<(f32, Node)>, sync: bool },
    Blend2d { x: usize, y: usize, points: Vec<([f32; 2], Node)>, directional: bool, sync: bool },
    Blend { base: Box<Node>, top: Box<Node>, over: Overlay },
    Machine(Machine),
}

#[derive(Clone, Debug)]
pub struct Layer {
    pub name: String,
    pub node: Node,
    pub over: Overlay,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RootMode {
    /// the root's horizontal motion (and yaw) is taken out of the pose and reported, the entity stays
    InPlace,
    /// taken out of the pose and applied to the entity's position and yaw
    Apply,
}

#[derive(Clone, Debug)]
pub struct RootMotion {
    pub node: Option<String>,
    pub mode: RootMode,
    pub yaw: bool,
    /// bound: the node, its parents' rest matrix and its rest transform
    pub idx: usize,
    pub parent: Mat4,
    pub rest: Trs,
}

#[derive(Clone, Debug)]
pub struct Graph {
    pub params: Vec<ParamDef>,
    pub layers: Vec<Layer>,
    pub root_motion: Option<RootMotion>,
    /// events by clip name, added to every clip node that plays the clip
    pub events: Vec<(String, Vec<EventDef>)>,
}

impl Graph {
    pub fn param(&self, name: &str) -> Option<usize> {
        self.params.iter().position(|p| p.name == name)
    }

    /// Unknown parameter name, with a "did you mean".
    pub fn unknown_param(&self, name: &str) -> String {
        let hint = suggest(name, self.params.iter().map(|p| p.name.as_str())).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
        let all: Vec<&str> = self.params.iter().map(|p| p.name.as_str()).collect();
        format!("the graph has no parameter '{name}'{hint}; it has: {}", if all.is_empty() { "none".into() } else { all.join(", ") })
    }

    /// A parameter value from JSON, checked against the parameter's kind.
    pub fn param_value(&self, i: usize, v: &Value) -> Result<f32, String> {
        let p = &self.params[i];
        match (p.kind, v) {
            (Kind::Float, Value::Number(n)) => n.as_f64().filter(|x| x.is_finite()).map(|x| x.clamp(-1e6, 1e6) as f32).ok_or(format!("'{}' must be a finite number", p.name)),
            (Kind::Float, Value::Bool(b)) => Ok(if *b { 1.0 } else { 0.0 }),
            (Kind::Bool | Kind::Trigger, Value::Bool(b)) => Ok(if *b { 1.0 } else { 0.0 }),
            (Kind::Bool | Kind::Trigger, Value::Number(n)) => Ok(if n.as_f64().unwrap_or(0.0) != 0.0 { 1.0 } else { 0.0 }),
            (k, _) => Err(format!("'{}' is a {} parameter: pass {}", p.name, kind_name(k), if k == Kind::Float { "a number" } else { "true or false" })),
        }
    }

    pub fn param_json(&self, i: usize, x: f32) -> Value {
        match self.params[i].kind {
            Kind::Float => serde_json::json!(x),
            _ => Value::Bool(x > 0.5),
        }
    }

    /// State names of every machine in the graph (for summaries).
    pub fn state_names(&self) -> Vec<String> {
        fn walk(n: &Node, prefix: &str, out: &mut Vec<String>) {
            match n {
                Node::Machine(m) => {
                    for (name, s) in &m.states {
                        let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
                        out.push(path.clone());
                        walk(s, &path, out);
                    }
                }
                Node::Blend1d { points, .. } => points.iter().for_each(|p| walk(&p.1, prefix, out)),
                Node::Blend2d { points, .. } => points.iter().for_each(|p| walk(&p.1, prefix, out)),
                Node::Blend { base, top, .. } => {
                    walk(base, prefix, out);
                    walk(top, prefix, out);
                }
                Node::Clip { .. } => {}
            }
        }
        let mut out = vec![];
        for l in &self.layers {
            walk(&l.node, "", &mut out);
        }
        out
    }
}

pub fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Float => "float",
        Kind::Bool => "bool",
        Kind::Trigger => "trigger",
    }
}

fn did_you_mean<'a>(what: &str, name: &str, all: impl Iterator<Item = &'a str> + Clone) -> String {
    let hint = suggest(name, all.clone()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
    let list: Vec<&str> = all.collect();
    format!("unknown {what} '{name}'{hint}; known: {}", if list.is_empty() { "none".into() } else { list.join(", ") })
}

struct Parser {
    params: Vec<ParamDef>,
    nodes: usize,
}

fn obj<'a>(v: &'a Value, path: &str, what: &str) -> Result<&'a Map<String, Value>, String> {
    v.as_object().ok_or(format!("{path}: {what} must be an object, got {}", short(v)))
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 60 { format!("{}...", &s[..s.char_indices().nth(57).map(|c| c.0).unwrap_or(s.len())]) } else { s }
}

fn keys(m: &Map<String, Value>, path: &str, allowed: &[&str]) -> Result<(), String> {
    for k in m.keys() {
        if !allowed.contains(&k.as_str()) {
            let hint = suggest(k, allowed.iter().copied()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
            return Err(format!("{path}: unknown key '{k}'{hint}; allowed: {}", allowed.join(", ")));
        }
    }
    Ok(())
}

fn number(v: &Value, path: &str, lo: f32, hi: f32) -> Result<f32, String> {
    let x = v.as_f64().ok_or(format!("{path}: must be a number, got {}", short(v)))? as f32;
    if !x.is_finite() || x < lo || x > hi {
        return Err(format!("{path}: {x} is out of range ({lo} to {hi})"));
    }
    Ok(x)
}

fn boolean(v: &Value, path: &str) -> Result<bool, String> {
    v.as_bool().ok_or(format!("{path}: must be true or false, got {}", short(v)))
}

fn string<'a>(v: &'a Value, path: &str) -> Result<&'a str, String> {
    v.as_str().ok_or(format!("{path}: must be a string, got {}", short(v)))
}

fn strings(v: &Value, path: &str) -> Result<Vec<String>, String> {
    match v {
        Value::String(s) => Ok(vec![s.clone()]),
        Value::Array(a) => a.iter().enumerate().map(|(i, x)| string(x, &format!("{path}[{i}]")).map(str::to_string)).collect(),
        _ => Err(format!("{path}: must be a bone name or a list of bone names, got {}", short(v))),
    }
}

impl Parser {
    fn param(&self, name: &str, path: &str, kinds: &[Kind]) -> Result<usize, String> {
        let Some(i) = self.params.iter().position(|p| p.name == name) else {
            let hint = suggest(name, self.params.iter().map(|p| p.name.as_str())).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
            return Err(format!("{path}: unknown parameter '{name}'{hint}; declare it in \"params\", e.g. \"params\": {{\"{name}\": 0}}"));
        };
        if !kinds.contains(&self.params[i].kind) {
            return Err(format!("{path}: '{name}' is a {} parameter; a {} is needed here", kind_name(self.params[i].kind), kinds.iter().map(|k| kind_name(*k)).collect::<Vec<_>>().join(" or ")));
        }
        Ok(i)
    }

    fn num(&self, v: &Value, path: &str, lo: f32, hi: f32) -> Result<Num, String> {
        match v {
            Value::String(s) => Ok(Num::Param(self.param(s, path, &[Kind::Float])?)),
            _ => number(v, path, lo, hi).map(Num::Const).map_err(|e| format!("{e} (or the name of a float parameter)")),
        }
    }

    fn events(&self, v: &Value, path: &str) -> Result<Vec<EventDef>, String> {
        let mut out = vec![];
        match v {
            Value::Array(a) => {
                for (i, e) in a.iter().enumerate() {
                    let p = format!("{path}[{i}]");
                    let m = obj(e, &p, "an event")?;
                    keys(m, &p, &["name", "time"])?;
                    let name = string(m.get("name").ok_or(format!("{p}: needs a name"))?, &format!("{p}.name"))?;
                    let time = number(m.get("time").ok_or(format!("{p}: needs a time (seconds into the clip)"))?, &format!("{p}.time"), 0.0, 1e5)?;
                    out.push(EventDef { name: name.into(), time });
                }
            }
            Value::Object(m) => {
                for (name, t) in m {
                    let p = format!("{path}.{name}");
                    match t {
                        Value::Array(ts) => {
                            for (i, t) in ts.iter().enumerate() {
                                out.push(EventDef { name: name.clone(), time: number(t, &format!("{p}[{i}]"), 0.0, 1e5)? });
                            }
                        }
                        _ => out.push(EventDef { name: name.clone(), time: number(t, &p, 0.0, 1e5)? }),
                    }
                }
            }
            _ => return Err(format!("{path}: events must be a list of {{name, time}} or a map name -> seconds")),
        }
        if out.iter().any(|e| e.name.is_empty() || e.name.len() > 64) {
            return Err(format!("{path}: event names must be 1 to 64 characters"));
        }
        out.sort_by(|a, b| a.time.total_cmp(&b.time));
        Ok(out)
    }

    fn overlay(&self, m: &Map<String, Value>, path: &str) -> Result<Overlay, String> {
        let weight = match m.get("weight") {
            Some(w) => self.num(w, &format!("{path}.weight"), 0.0, 1.0)?,
            None => Num::Const(1.0),
        };
        let mask = match m.get("mask") {
            None | Some(Value::Null) => None,
            Some(Value::Object(mm)) => {
                let p = format!("{path}.mask");
                keys(mm, &p, &["include", "exclude"])?;
                let include = match mm.get("include") {
                    Some(v) => strings(v, &format!("{p}.include"))?,
                    None => vec![],
                };
                let exclude = match mm.get("exclude") {
                    Some(v) => strings(v, &format!("{p}.exclude"))?,
                    None => vec![],
                };
                Some(Mask { include, exclude, weights: vec![] })
            }
            Some(v) => Some(Mask { include: strings(v, &format!("{path}.mask"))?, exclude: vec![], weights: vec![] }),
        };
        let additive = match m.get("mode").map(|v| string(v, &format!("{path}.mode"))).transpose()? {
            None | Some("override") => {
                if m.contains_key("reference") {
                    return Err(format!("{path}.reference: only an additive blend has a reference pose (set \"mode\": \"additive\")"));
                }
                None
            }
            Some("additive") => {
                let reference = match m.get("reference") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(c)) => Some((c.clone(), 0.0)),
                    Some(Value::Object(r)) => {
                        let p = format!("{path}.reference");
                        keys(r, &p, &["clip", "time"])?;
                        let c = string(r.get("clip").ok_or(format!("{p}: needs a clip"))?, &format!("{p}.clip"))?;
                        let t = match r.get("time") {
                            Some(t) => number(t, &format!("{p}.time"), 0.0, 1e5)?,
                            None => 0.0,
                        };
                        Some((c.to_string(), t))
                    }
                    Some(v) => return Err(format!("{path}.reference: a clip name or {{clip, time}}, got {}", short(v))),
                };
                Some(Additive { reference, pose: vec![] })
            }
            Some(o) => {
                let hint = suggest(o, ["override", "additive"].into_iter()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
                return Err(format!("{path}.mode: unknown mode '{o}'{hint}; use override or additive"));
            }
        };
        Ok(Overlay { weight, mask, additive })
    }

    fn cond(&self, v: &Value, path: &str) -> Result<Cond, String> {
        let (name, op, val): (String, Option<Op>, Option<Value>) = match v {
            Value::String(s) => {
                let s = s.trim();
                let ops = [("<=", Op::Le), (">=", Op::Ge), ("==", Op::Eq), ("!=", Op::Ne), ("<", Op::Lt), (">", Op::Gt)];
                match ops.iter().find_map(|(t, o)| s.find(t).map(|i| (i, t.len(), *o))) {
                    Some((i, n, o)) => {
                        let rhs = s[i + n..].trim();
                        let val = match rhs {
                            "true" => Value::Bool(true),
                            "false" => Value::Bool(false),
                            _ => serde_json::from_str::<f64>(rhs).map(|x| serde_json::json!(x)).map_err(|_| format!("{path}: '{rhs}' in \"{s}\" is not a number, true or false"))?,
                        };
                        (s[..i].trim().to_string(), Some(o), Some(val))
                    }
                    None => match s.strip_prefix('!') {
                        Some(n) => (n.trim().to_string(), Some(Op::Eq), Some(Value::Bool(false))),
                        None => (s.to_string(), None, None),
                    },
                }
            }
            Value::Object(m) => {
                keys(m, path, &["param", "op", "value"])?;
                let n = string(m.get("param").ok_or(format!("{path}: a condition needs a param"))?, &format!("{path}.param"))?;
                let op = match m.get("op") {
                    None => None,
                    Some(o) => Some(match string(o, &format!("{path}.op"))? {
                        "<" => Op::Lt,
                        "<=" => Op::Le,
                        ">" => Op::Gt,
                        ">=" => Op::Ge,
                        "==" => Op::Eq,
                        "!=" => Op::Ne,
                        o => return Err(format!("{path}.op: unknown operator '{o}'; use <, <=, >, >=, == or !=")),
                    }),
                };
                (n.to_string(), op, m.get("value").cloned())
            }
            _ => return Err(format!("{path}: a condition is \"speed > 0.5\", \"grounded\", \"!grounded\", \"jump\" or {{param, op, value}}, got {}", short(v))),
        };
        let i = self.param(&name, path, &[Kind::Float, Kind::Bool, Kind::Trigger])?;
        match self.params[i].kind {
            Kind::Float => {
                let (Some(op), Some(val)) = (op, val) else {
                    return Err(format!("{path}: '{name}' is a float: compare it, e.g. \"{name} > 0.5\""));
                };
                Ok(Cond::Cmp(i, op, number(&val, &format!("{path}.value"), -1e6, 1e6)?))
            }
            Kind::Bool => {
                let want = match val {
                    None => true,
                    Some(v) => boolean(&v, &format!("{path}.value"))?,
                };
                match op {
                    None | Some(Op::Eq) => Ok(Cond::Bool(i, want)),
                    Some(Op::Ne) => Ok(Cond::Bool(i, !want)),
                    _ => Err(format!("{path}: '{name}' is a bool: use \"{name}\", \"!{name}\" or == / !=")),
                }
            }
            Kind::Trigger => {
                if op.is_some() || val.is_some() {
                    return Err(format!("{path}: '{name}' is a trigger: name it alone (\"{name}\"); it is used up when the transition fires"));
                }
                Ok(Cond::Trigger(i))
            }
        }
    }

    fn node(&mut self, v: &Value, path: &str, depth: usize) -> Result<Node, String> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(format!("{path}: the graph has more than {MAX_NODES} nodes"));
        }
        if depth > MAX_DEPTH {
            return Err(format!("{path}: nodes are nested more than {MAX_DEPTH} deep"));
        }
        if let Value::String(c) = v {
            if c.is_empty() {
                return Err(format!("{path}: empty clip name"));
            }
            return Ok(Node::Clip { clip: c.clone(), idx: 0, speed: Num::Const(1.0), looping: true, events: vec![] });
        }
        let m = obj(v, path, "a node (a clip name or {type: ...})")?;
        const TYPES: [&str; 5] = ["clip", "blend1d", "blend2d", "blend", "machine"];
        let ty = match m.get("type") {
            Some(t) => string(t, &format!("{path}.type"))?,
            None if m.contains_key("clip") => "clip",
            None if m.contains_key("states") => "machine",
            None => return Err(format!("{path}: a node needs a \"type\": {}", TYPES.join(", "))),
        };
        match ty {
            "clip" => {
                keys(m, path, &["type", "clip", "speed", "loop", "events"])?;
                let clip = string(m.get("clip").ok_or(format!("{path}: a clip node needs \"clip\""))?, &format!("{path}.clip"))?.to_string();
                let speed = match m.get("speed") {
                    Some(s) => self.num(s, &format!("{path}.speed"), -100.0, 100.0)?,
                    None => Num::Const(1.0),
                };
                let looping = match m.get("loop") {
                    Some(l) => boolean(l, &format!("{path}.loop"))?,
                    None => true,
                };
                let events = match m.get("events") {
                    Some(e) => self.events(e, &format!("{path}.events"))?,
                    None => vec![],
                };
                Ok(Node::Clip { clip, idx: 0, speed, looping, events })
            }
            "blend1d" => {
                keys(m, path, &["type", "param", "children", "sync"])?;
                let param = self.param(string(m.get("param").ok_or(format!("{path}: a blend1d needs \"param\" (a float parameter)"))?, &format!("{path}.param"))?, &format!("{path}.param"), &[Kind::Float])?;
                let ch = m.get("children").and_then(|c| c.as_array()).ok_or(format!("{path}: a blend1d needs \"children\": [{{at, node}}, ...]"))?;
                if ch.is_empty() {
                    return Err(format!("{path}.children: needs at least one child"));
                }
                let mut points = vec![];
                for (i, c) in ch.iter().enumerate() {
                    let p = format!("{path}.children[{i}]");
                    let cm = obj(c, &p, "a blend child {at, node}")?;
                    keys(cm, &p, &["at", "node"])?;
                    let at = number(cm.get("at").ok_or(format!("{p}: needs \"at\" (the parameter value where this child plays alone)"))?, &format!("{p}.at"), -1e6, 1e6)?;
                    let n = self.node(cm.get("node").ok_or(format!("{p}: needs \"node\""))?, &format!("{p}.node"), depth + 1)?;
                    points.push((at, n));
                }
                points.sort_by(|a, b| a.0.total_cmp(&b.0));
                if points.windows(2).any(|w| (w[1].0 - w[0].0).abs() < 1e-6) {
                    return Err(format!("{path}.children: two children are at the same value"));
                }
                let sync = match m.get("sync") {
                    Some(s) => boolean(s, &format!("{path}.sync"))?,
                    None => true,
                };
                Ok(Node::Blend1d { param, points, sync })
            }
            "blend2d" => {
                keys(m, path, &["type", "x", "y", "children", "mode", "sync"])?;
                let px = |s: &Self, k: &str| -> Result<usize, String> { s.param(string(m.get(k).ok_or(format!("{path}: a blend2d needs \"{k}\" (a float parameter)"))?, &format!("{path}.{k}"))?, &format!("{path}.{k}"), &[Kind::Float]) };
                let (x, y) = (px(self, "x")?, px(self, "y")?);
                let ch = m.get("children").and_then(|c| c.as_array()).ok_or(format!("{path}: a blend2d needs \"children\": [{{at: [x, y], node}}, ...]"))?;
                if ch.is_empty() {
                    return Err(format!("{path}.children: needs at least one child"));
                }
                let mut points: Vec<([f32; 2], Node)> = vec![];
                for (i, c) in ch.iter().enumerate() {
                    let p = format!("{path}.children[{i}]");
                    let cm = obj(c, &p, "a blend child {at: [x, y], node}")?;
                    keys(cm, &p, &["at", "node"])?;
                    let at = cm.get("at").and_then(|a| a.as_array()).filter(|a| a.len() == 2).ok_or(format!("{p}.at: must be [x, y]"))?;
                    let at = [number(&at[0], &format!("{p}.at[0]"), -1e6, 1e6)?, number(&at[1], &format!("{p}.at[1]"), -1e6, 1e6)?];
                    if points.iter().any(|q| (q.0[0] - at[0]).abs() < 1e-6 && (q.0[1] - at[1]).abs() < 1e-6) {
                        return Err(format!("{p}.at: another child is already at {at:?}"));
                    }
                    let n = self.node(cm.get("node").ok_or(format!("{p}: needs \"node\""))?, &format!("{p}.node"), depth + 1)?;
                    points.push((at, n));
                }
                let directional = match m.get("mode").map(|v| string(v, &format!("{path}.mode"))).transpose()? {
                    None | Some("cartesian") => false,
                    Some("directional") => true,
                    Some(o) => {
                        let hint = suggest(o, ["cartesian", "directional"].into_iter()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
                        return Err(format!("{path}.mode: unknown mode '{o}'{hint}; use cartesian or directional"));
                    }
                };
                let sync = match m.get("sync") {
                    Some(s) => boolean(s, &format!("{path}.sync"))?,
                    None => true,
                };
                Ok(Node::Blend2d { x, y, points, directional, sync })
            }
            "blend" => {
                keys(m, path, &["type", "base", "top", "weight", "mask", "mode", "reference"])?;
                let base = self.node(m.get("base").ok_or(format!("{path}: a blend needs \"base\""))?, &format!("{path}.base"), depth + 1)?;
                let top = self.node(m.get("top").ok_or(format!("{path}: a blend needs \"top\""))?, &format!("{path}.top"), depth + 1)?;
                let over = self.overlay(m, path)?;
                Ok(Node::Blend { base: Box::new(base), top: Box::new(top), over })
            }
            "machine" => {
                keys(m, path, &["type", "states", "start", "transitions"])?;
                let sm = obj(m.get("states").ok_or(format!("{path}: a machine needs \"states\": {{name: node, ...}}"))?, &format!("{path}.states"), "states")?;
                if sm.is_empty() {
                    return Err(format!("{path}.states: needs at least one state"));
                }
                let mut states = vec![];
                for (name, n) in sm {
                    if name.is_empty() || name == "*" || name.contains('/') || name.len() > 64 {
                        return Err(format!("{path}.states: '{name}' is not a usable state name (1-64 characters, no '/' or '*')"));
                    }
                    states.push((name.clone(), self.node(n, &format!("{path}.states.{name}"), depth + 1)?));
                }
                let names = || states.iter().map(|s| s.0.as_str());
                let find = |n: &str, p: &str| -> Result<usize, String> { states.iter().position(|s| s.0 == n).ok_or_else(|| format!("{p}: {}", did_you_mean("state", n, names()))) };
                let start = match m.get("start") {
                    Some(s) => find(string(s, &format!("{path}.start"))?, &format!("{path}.start"))?,
                    None if states.len() == 1 => 0,
                    None => return Err(format!("{path}: a machine with several states needs \"start\" (one of: {})", names().collect::<Vec<_>>().join(", "))),
                };
                let mut transitions = vec![];
                if let Some(tv) = m.get("transitions") {
                    let ta = tv.as_array().ok_or(format!("{path}.transitions: must be a list"))?;
                    for (i, t) in ta.iter().enumerate() {
                        let p = format!("{path}.transitions[{i}]");
                        let tm = obj(t, &p, "a transition")?;
                        keys(tm, &p, &["from", "to", "when", "exit_time", "duration", "curve", "priority", "match_phase", "self"])?;
                        let from = match tm.get("from").map(|f| string(f, &format!("{p}.from"))).transpose()? {
                            None => return Err(format!("{p}: needs \"from\" (a state, or \"*\" for any state)")),
                            Some("*") | Some("any") => None,
                            Some(f) => Some(find(f, &format!("{p}.from"))?),
                        };
                        let to = find(string(tm.get("to").ok_or(format!("{p}: needs \"to\""))?, &format!("{p}.to"))?, &format!("{p}.to"))?;
                        let when = match tm.get("when") {
                            None | Some(Value::Null) => vec![],
                            Some(Value::Array(a)) => a.iter().enumerate().map(|(k, c)| self.cond(c, &format!("{p}.when[{k}]"))).collect::<Result<_, _>>()?,
                            Some(c) => vec![self.cond(c, &format!("{p}.when"))?],
                        };
                        let exit_time = tm.get("exit_time").map(|e| number(e, &format!("{p}.exit_time"), 0.0, 1e4)).transpose()?;
                        if when.is_empty() && exit_time.is_none() {
                            return Err(format!("{p}: needs \"when\" (conditions) or \"exit_time\", or it would fire every frame"));
                        }
                        let duration = match tm.get("duration") {
                            Some(d) => number(d, &format!("{p}.duration"), 0.0, 60.0)?,
                            None => 0.2,
                        };
                        let curve = match tm.get("curve").map(|c| string(c, &format!("{p}.curve"))).transpose()? {
                            None | Some("smooth") => Curve::Smooth,
                            Some("linear") => Curve::Linear,
                            Some("ease_in") => Curve::EaseIn,
                            Some("ease_out") => Curve::EaseOut,
                            Some(c) => {
                                let all = ["linear", "smooth", "ease_in", "ease_out"];
                                let hint = suggest(c, all.into_iter()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
                                return Err(format!("{p}.curve: unknown curve '{c}'{hint}; use {}", all.join(", ")));
                            }
                        };
                        let priority = match tm.get("priority") {
                            Some(v) => number(v, &format!("{p}.priority"), -1000.0, 1000.0)? as i32,
                            None => 0,
                        };
                        let match_phase = tm.get("match_phase").map(|v| boolean(v, &format!("{p}.match_phase"))).transpose()?.unwrap_or(false);
                        let to_self = tm.get("self").map(|v| boolean(v, &format!("{p}.self"))).transpose()?.unwrap_or(false);
                        transitions.push((i, Transition { from, to, when, exit_time, duration, curve, priority, match_phase, to_self }));
                    }
                }
                transitions.sort_by_key(|(i, t)| (-t.priority, t.from.is_some(), *i));
                Ok(Node::Machine(Machine { states, start, transitions: transitions.into_iter().map(|t| t.1).collect() }))
            }
            t => Err(format!("{path}.type: {}", did_you_mean("node type", t, TYPES.into_iter()))),
        }
    }
}

/// Check a graph's JSON (without a model). See docs/ANIMATION_GRAPHS.md for the schema.
pub fn parse(v: &Value) -> Result<Graph, String> {
    let m = obj(v, "graph", "the graph")?;
    keys(m, "graph", &["params", "node", "layers", "root_motion", "events"])?;
    let mut params = vec![];
    if let Some(pv) = m.get("params") {
        let pm = obj(pv, "graph.params", "params ({name: default})")?;
        if pm.len() > 256 {
            return Err("graph.params: at most 256 parameters".into());
        }
        for (name, d) in pm {
            let p = format!("graph.params.{name}");
            if name.is_empty() || name.len() > 64 {
                return Err(format!("{p}: parameter names are 1 to 64 characters"));
            }
            let (kind, default) = match d {
                Value::Number(_) => (Kind::Float, number(d, &p, -1e6, 1e6)?),
                Value::Bool(b) => (Kind::Bool, if *b { 1.0 } else { 0.0 }),
                Value::String(s) if s == "trigger" => (Kind::Trigger, 0.0),
                Value::String(s) if s == "float" => (Kind::Float, 0.0),
                Value::String(s) if s == "bool" => (Kind::Bool, 0.0),
                _ => return Err(format!("{p}: a default number (float), true/false (bool), or \"trigger\"; got {}", short(d))),
            };
            params.push(ParamDef { name: name.clone(), kind, default });
        }
    }
    let mut ps = Parser { params, nodes: 0 };
    let layers = match (m.get("node"), m.get("layers")) {
        (Some(_), Some(_)) => return Err("graph: give \"node\" (one layer) or \"layers\", not both".into()),
        (None, None) => return Err("graph: needs \"node\" (a clip, blend or machine) or \"layers\": [{name, node, ...}]".into()),
        (Some(n), None) => vec![Layer { name: "base".into(), node: ps.node(n, "graph.node", 0)?, over: Overlay { weight: Num::Const(1.0), mask: None, additive: None } }],
        (None, Some(lv)) => {
            let la = lv.as_array().ok_or("graph.layers: must be a list of {name, node, weight?, mask?, mode?, reference?}")?;
            if la.is_empty() || la.len() > 16 {
                return Err("graph.layers: 1 to 16 layers".into());
            }
            let mut out: Vec<Layer> = vec![];
            for (i, l) in la.iter().enumerate() {
                let p = format!("graph.layers[{i}]");
                let lm = obj(l, &p, "a layer")?;
                keys(lm, &p, &["name", "node", "weight", "mask", "mode", "reference"])?;
                if i == 0 && (lm.contains_key("weight") || lm.contains_key("mask") || lm.contains_key("mode")) {
                    return Err(format!("{p}: the first layer is the base pose: weight, mask and mode apply to the layers above it"));
                }
                let name = match lm.get("name") {
                    Some(n) => string(n, &format!("{p}.name"))?.to_string(),
                    None => format!("layer{i}"),
                };
                if out.iter().any(|o| o.name == name) {
                    return Err(format!("{p}.name: two layers are called '{name}'"));
                }
                let node = ps.node(lm.get("node").ok_or(format!("{p}: needs \"node\""))?, &format!("{p}.node"), 0)?;
                let over = ps.overlay(lm, &p)?;
                out.push(Layer { name, node, over });
            }
            out
        }
    };
    let root_motion = match m.get("root_motion") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(RootMotion { node: None, mode: RootMode::Apply, yaw: true, idx: 0, parent: Mat4::IDENTITY, rest: rest_trs() }),
        Some(Value::String(s)) => Some(RootMotion { node: None, mode: root_mode(s, "graph.root_motion")?, yaw: true, idx: 0, parent: Mat4::IDENTITY, rest: rest_trs() }),
        Some(Value::Object(r)) => {
            keys(r, "graph.root_motion", &["node", "mode", "yaw"])?;
            let node = r.get("node").map(|n| string(n, "graph.root_motion.node").map(str::to_string)).transpose()?;
            let mode = match r.get("mode") {
                Some(md) => root_mode(string(md, "graph.root_motion.mode")?, "graph.root_motion.mode")?,
                None => RootMode::Apply,
            };
            let yaw = r.get("yaw").map(|y| boolean(y, "graph.root_motion.yaw")).transpose()?.unwrap_or(true);
            Some(RootMotion { node, mode, yaw, idx: 0, parent: Mat4::IDENTITY, rest: rest_trs() })
        }
        Some(v) => return Err(format!("graph.root_motion: true, \"apply\", \"in_place\" or {{node, mode, yaw}}, got {}", short(v))),
    };
    let mut events = vec![];
    if let Some(ev) = m.get("events") {
        let em = obj(ev, "graph.events", "events ({clip: [{name, time}]})")?;
        for (clip, list) in em {
            events.push((clip.clone(), ps.events(list, &format!("graph.events.{clip}"))?));
        }
    }
    Ok(Graph { params: ps.params, layers, root_motion, events })
}

fn rest_trs() -> Trs {
    Trs { t: Vec3::ZERO, r: Quat::IDENTITY, s: Vec3::ONE }
}

fn root_mode(s: &str, path: &str) -> Result<RootMode, String> {
    match s {
        "apply" => Ok(RootMode::Apply),
        "in_place" => Ok(RootMode::InPlace),
        o => {
            let hint = suggest(o, ["apply", "in_place"].into_iter()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
            Err(format!("{path}: unknown mode '{o}'{hint}; use apply (move the entity) or in_place (report only)"))
        }
    }
}

/// Node index by glTF node name, with a "did you mean" over the model's names.
pub fn node_by_name(model: &Model, name: &str) -> Result<usize, String> {
    model.names.iter().position(|n| n == name).ok_or_else(|| did_you_mean("bone", name, model.names.iter().map(String::as_str).filter(|n| !n.is_empty())))
}

/// 1 for the named nodes and everything below them (all nodes when `include` is empty), 0 for the
/// excluded subtrees.
pub fn mask_weights(model: &Model, include: &[String], exclude: &[String]) -> Result<Vec<f32>, String> {
    let n = model.names.len();
    let under = |roots: &[usize], i: usize| -> bool {
        let mut p = Some(i);
        let mut guard = 0;
        while let Some(q) = p {
            if roots.contains(&q) {
                return true;
            }
            p = model.parent(q);
            guard += 1;
            if guard > 128 {
                break;
            }
        }
        false
    };
    let inc: Vec<usize> = include.iter().map(|s| node_by_name(model, s)).collect::<Result<_, _>>()?;
    let exc: Vec<usize> = exclude.iter().map(|s| node_by_name(model, s)).collect::<Result<_, _>>()?;
    Ok((0..n).map(|i| if (inc.is_empty() || under(&inc, i)) && !under(&exc, i) { 1.0 } else { 0.0 }).collect())
}

fn clip_index(model: &Model, name: &str, path: &str) -> Result<usize, String> {
    model.clip(name).ok_or_else(|| format!("{path}: {}", did_you_mean("clip", name, model.clips.iter().map(|c| c.name.as_str()))))
}

fn first_clip(n: &Node) -> Option<usize> {
    match n {
        Node::Clip { idx, .. } => Some(*idx),
        Node::Blend1d { points, .. } => points.first().and_then(|p| first_clip(&p.1)),
        Node::Blend2d { points, .. } => points.first().and_then(|p| first_clip(&p.1)),
        Node::Blend { base, .. } => first_clip(base),
        Node::Machine(m) => first_clip(&m.states[m.start].1),
    }
}

fn bind_overlay(over: &mut Overlay, top: &Node, model: &Model, path: &str) -> Result<(), String> {
    if let Some(mask) = &mut over.mask {
        mask.weights = mask_weights(model, &mask.include, &mask.exclude).map_err(|e| format!("{path}.mask: {e}"))?;
    }
    if let Some(a) = &mut over.additive {
        let mut pose = model.rest_pose().to_vec();
        match &a.reference {
            Some((clip, t)) => model.sample_into(clip_index(model, clip, &format!("{path}.reference"))?, *t, &mut pose),
            None => {
                if let Some(c) = first_clip(top) {
                    model.sample_into(c, 0.0, &mut pose);
                }
            }
        }
        a.pose = pose;
    }
    Ok(())
}

fn bind_node(n: &mut Node, model: &Model, events: &[(String, Vec<EventDef>)], path: &str) -> Result<(), String> {
    match n {
        Node::Clip { clip, idx, events: ev, .. } => {
            *idx = clip_index(model, clip, &format!("{path}.clip"))?;
            if let Some((_, more)) = events.iter().find(|e| e.0 == *clip) {
                ev.extend(more.iter().cloned());
                ev.sort_by(|a, b| a.time.total_cmp(&b.time));
            }
            let d = model.clips[*idx].duration;
            if let Some(e) = ev.iter().find(|e| e.time > d + 1e-4) {
                return Err(format!("{path}: event '{}' at {} s is past the end of '{clip}' ({d:.3} s)", e.name, e.time));
            }
        }
        Node::Blend1d { points, .. } => {
            for (i, p) in points.iter_mut().enumerate() {
                bind_node(&mut p.1, model, events, &format!("{path}.children[{i}].node"))?;
            }
        }
        Node::Blend2d { points, .. } => {
            for (i, p) in points.iter_mut().enumerate() {
                bind_node(&mut p.1, model, events, &format!("{path}.children[{i}].node"))?;
            }
        }
        Node::Blend { base, top, over } => {
            bind_node(base, model, events, &format!("{path}.base"))?;
            bind_node(top, model, events, &format!("{path}.top"))?;
            bind_overlay(over, top, model, path)?;
        }
        Node::Machine(m) => {
            for (name, s) in m.states.iter_mut() {
                bind_node(s, model, events, &format!("{path}.states.{name}"))?;
            }
        }
    }
    Ok(())
}

/// The graph made ready for one model: clip and bone names resolved, masks and reference poses made.
pub fn bind(g: &Graph, model: &Model) -> Result<Graph, String> {
    let mut g = g.clone();
    for (clip, _) in &g.events {
        clip_index(model, clip, &format!("graph.events.{clip}"))?;
    }
    let events = g.events.clone();
    let single = g.layers.len() == 1 && g.layers[0].name == "base";
    for (i, l) in g.layers.iter_mut().enumerate() {
        let p = if single { "graph.node".to_string() } else { format!("graph.layers[{i}].node") };
        bind_node(&mut l.node, model, &events, &p)?;
        let lp = format!("graph.layers[{i}]");
        let top = l.node.clone();
        bind_overlay(&mut l.over, &top, model, &lp)?;
    }
    if let Some(rm) = &mut g.root_motion {
        rm.idx = match &rm.node {
            Some(n) => node_by_name(model, n).map_err(|e| format!("graph.root_motion.node: {e}"))?,
            None => {
                // the highest node that a clip moves
                let depth = |mut i: usize| {
                    let mut d = 0;
                    while let Some(p) = model.parent(i) {
                        i = p;
                        d += 1;
                        if d > 128 {
                            break;
                        }
                    }
                    d
                };
                (0..model.names.len()).filter(|i| model.translated(*i)).min_by_key(|i| (depth(*i), *i)).ok_or("graph.root_motion: no clip of this model moves a node; name the root with root_motion.node")?
            }
        };
        rm.parent = model.parent_rest_matrix(rm.idx);
        rm.rest = model.rest_pose()[rm.idx];
    }
    Ok(g)
}
