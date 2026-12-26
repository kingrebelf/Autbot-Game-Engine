//! The tool registry: the single list of everything an agent can call.
//!
//! `describe`, MCP `tools/list`, argument validation, the HTTP dispatcher and the
//! generated reference (`autbot tools --markdown`) all read this one table, so
//! they cannot drift apart.
//!
//! To add a tool, add ONE entry to `build()` below:
//!
//! ```ignore
//! Tool::new("planet_info", "world", "Radius, gravity and seed of a planet.")
//!     .param(int("planet", "Planet index.").min(0.0))
//!     .run(|e, p| Ok(json!({"radius": e.planet_radius(p["planet"].as_u64().unwrap_or(0))}))),
//! ```
//!
//! The handler gets the engine and the already-validated params. Types, ranges,
//! required and unknown parameters are checked before it runs.

use crate::api::{ApiRequest, Reply, RpcError};
use crate::engine::Engine;
use serde_json::{json, Value};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ty {
    Num,
    Int,
    Str,
    Bool,
    /// Array of exactly N numbers.
    Vec(usize),
    /// Array of anything.
    Arr,
    Obj,
    Any,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: &'static str,
    pub ty: Ty,
    pub required: bool,
    pub doc: &'static str,
    pub choices: &'static [&'static str],
    pub min: f64,
    pub max: f64,
    /// Physical quantities (a planet's mass in kg) may exceed `MAX_MAGNITUDE`; they stay f64.
    pub big: bool,
}

/// Largest number any tool accepts. The world is far smaller than this.
pub const MAX_MAGNITUDE: f64 = 1.0e9;

impl Param {
    fn new(name: &'static str, ty: Ty, doc: &'static str) -> Self {
        Param { name, ty, required: false, doc, choices: &[], min: f64::NEG_INFINITY, max: f64::INFINITY, big: false }
    }
    pub fn req(mut self) -> Self {
        self.required = true;
        self
    }
    pub fn min(mut self, v: f64) -> Self {
        self.min = v;
        self
    }
    pub fn big(mut self) -> Self {
        self.big = true;
        self
    }
    pub fn range(mut self, a: f64, b: f64) -> Self {
        self.min = a;
        self.max = b;
        self
    }
    pub fn choices(mut self, c: &'static [&'static str]) -> Self {
        self.choices = c;
        self
    }

    pub fn schema(&self) -> Value {
        let mut s = match self.ty {
            Ty::Num => json!({"type": "number"}),
            Ty::Int => json!({"type": "integer"}),
            Ty::Str => json!({"type": "string"}),
            Ty::Bool => json!({"type": "boolean"}),
            Ty::Vec(n) => json!({"type": "array", "items": {"type": "number"}, "minItems": n, "maxItems": n}),
            Ty::Arr => json!({"type": "array"}),
            Ty::Obj => json!({"type": "object"}),
            Ty::Any => json!({}),
        };
        s["description"] = json!(self.doc);
        if !self.choices.is_empty() {
            s["enum"] = json!(self.choices);
        }
        if matches!(self.ty, Ty::Num | Ty::Int) {
            if self.min.is_finite() {
                s["minimum"] = json!(self.min);
            }
            if self.max.is_finite() {
                s["maximum"] = json!(self.max);
            }
        }
        s
    }

    fn type_name(&self) -> String {
        match self.ty {
            Ty::Num => "number".into(),
            Ty::Int => "integer".into(),
            Ty::Str => "string".into(),
            Ty::Bool => "boolean".into(),
            Ty::Vec(n) => format!("[{}]", vec!["number"; n].join(", ")),
            Ty::Arr => "array".into(),
            Ty::Obj => "object".into(),
            Ty::Any => "any".into(),
        }
    }

    pub fn check(&self, v: &Value) -> Result<(), String> {
        let n = self.name;
        let bad = |got: &Value| {
            let g = match got {
                Value::Null => "null".to_string(),
                Value::Bool(_) => "a boolean".into(),
                Value::Number(_) => "a number".into(),
                Value::String(s) => format!("the string \"{}\"", s.chars().take(40).collect::<String>()),
                Value::Array(a) => format!("an array of {}", a.len()),
                Value::Object(_) => "an object".into(),
            };
            format!("'{n}' must be {}, got {g}", match self.ty {
                Ty::Num => "a number".to_string(),
                Ty::Int => "an integer".to_string(),
                Ty::Str => "a string".to_string(),
                Ty::Bool => "true or false".to_string(),
                Ty::Vec(k) => format!("an array of {k} numbers"),
                Ty::Arr => "an array".to_string(),
                Ty::Obj => "an object".to_string(),
                Ty::Any => "anything".to_string(),
            })
        };
        let range = |x: f64| -> Result<(), String> {
            // anything bigger turns into infinity or loses all precision as an f32
            if !x.is_finite() || (x.abs() > MAX_MAGNITUDE && !self.big) {
                return Err(format!("'{n}' is too large (numbers must be within +/-1e9, got {x})"));
            }
            if x < self.min || x > self.max {
                return Err(match (self.min.is_finite(), self.max.is_finite()) {
                    (true, true) => format!("'{n}' must be between {} and {} (got {x})", self.min, self.max),
                    (true, false) => format!("'{n}' must be at least {} (got {x})", self.min),
                    _ => format!("'{n}' must be at most {} (got {x})", self.max),
                });
            }
            Ok(())
        };
        match self.ty {
            Ty::Num => range(v.as_f64().ok_or_else(|| bad(v))?),
            Ty::Int => {
                let x = v.as_f64().ok_or_else(|| bad(v))?;
                if x.fract() != 0.0 {
                    return Err(format!("'{n}' must be a whole number (got {x})"));
                }
                range(x)
            }
            Ty::Str => {
                let s = v.as_str().ok_or_else(|| bad(v))?;
                if !self.choices.is_empty() && !self.choices.contains(&s) {
                    return Err(format!("'{n}' must be one of {} (got \"{s}\")", self.choices.join(" | ")));
                }
                Ok(())
            }
            Ty::Bool => v.as_bool().map(|_| ()).ok_or_else(|| bad(v)),
            Ty::Vec(k) => {
                let a = v.as_array().ok_or_else(|| bad(v))?;
                if a.len() != k || !a.iter().all(|x| x.as_f64().is_some_and(|f| f.is_finite())) {
                    return Err(bad(v));
                }
                if a.iter().any(|x| x.as_f64().is_some_and(|f| f.abs() > MAX_MAGNITUDE)) {
                    return Err(format!("'{n}' is too large (numbers must be within +/-1e9)"));
                }
                Ok(())
            }
            Ty::Arr => v.as_array().map(|_| ()).ok_or_else(|| bad(v)),
            Ty::Obj => v.as_object().map(|_| ()).ok_or_else(|| bad(v)),
            Ty::Any => Ok(()),
        }
    }
}

pub fn num(name: &'static str, doc: &'static str) -> Param {
    Param::new(name, Ty::Num, doc)
}
pub fn int(name: &'static str, doc: &'static str) -> Param {
    Param::new(name, Ty::Int, doc)
}
pub fn string(name: &'static str, doc: &'static str) -> Param {
    Param::new(name, Ty::Str, doc)
}
pub fn boolean(name: &'static str, doc: &'static str) -> Param {
    Param::new(name, Ty::Bool, doc)
}
pub fn vec2(name: &'static str, doc: &'static str) -> Param {
    Param::new(name, Ty::Vec(2), doc)
}
pub fn vec3(name: &'static str, doc: &'static str) -> Param {
    Param::new(name, Ty::Vec(3), doc)
}
pub fn arr(name: &'static str, doc: &'static str) -> Param {
    Param::new(name, Ty::Arr, doc)
}
pub fn obj(name: &'static str, doc: &'static str) -> Param {
    Param::new(name, Ty::Obj, doc)
}
pub fn any(name: &'static str, doc: &'static str) -> Param {
    Param::new(name, Ty::Any, doc)
}

pub type RunFn = fn(&mut Engine, &Value) -> Result<Value, String>;
pub type DeferFn = fn(&mut Engine, &Value, Reply);
/// A handler shared by many tools: it gets the tool's name (the gameplay systems' operations).
pub type NamedFn = fn(&mut Engine, &str, &Value) -> Result<Value, String>;

#[derive(Clone, Copy)]
pub enum Handler {
    /// Implemented in `Engine::api` under the tool's `method` name.
    Core,
    Run(RunFn),
    /// Replies later (wait, long-poll). Not allowed inside `batch`.
    Deferred(DeferFn),
    Named(NamedFn),
}

#[derive(Clone)]
pub struct Tool {
    /// Tool name (MCP `tools/list`, and accepted by the HTTP API).
    pub name: &'static str,
    /// Older JSON-RPC method name, if it differs from `name`. Both are accepted.
    pub alias: &'static str,
    pub category: &'static str,
    pub doc: &'static str,
    pub params: Vec<Param>,
    /// Accept parameters that are not listed (for example setting names).
    pub open: bool,
    /// The result holds PNG paths (`path` or `images[].path`) to return as images over MCP.
    pub images: bool,
    pub returns: &'static str,
    pub handler: Handler,
    /// Whether successful calls change the world and are journaled for undo (see editor/mod.rs);
    /// `None` = decided by the tool's name (`editor::mutates`).
    pub edits: Option<bool>,
}

impl Tool {
    pub fn new(name: &'static str, category: &'static str, doc: &'static str) -> Self {
        Tool { name, alias: "", category, doc, params: vec![], open: false, images: false, returns: "", handler: Handler::Core, edits: None }
    }
    pub fn alias(mut self, a: &'static str) -> Self {
        self.alias = a;
        self
    }
    pub fn param(mut self, p: Param) -> Self {
        self.params.push(p);
        self
    }
    pub fn params(mut self, ps: Vec<Param>) -> Self {
        self.params.extend(ps);
        self
    }
    pub fn open(mut self) -> Self {
        self.open = true;
        self
    }
    pub fn images(mut self) -> Self {
        self.images = true;
        self
    }
    pub fn returns(mut self, r: &'static str) -> Self {
        self.returns = r;
        self
    }
    pub fn run_named(mut self, f: NamedFn) -> Self {
        self.handler = Handler::Named(f);
        self
    }
    /// Journal this tool's changes (undo, history), whatever its name.
    #[allow(dead_code)]
    pub fn edits(mut self) -> Self {
        self.edits = Some(true);
        self
    }
    /// Never journal this tool.
    pub fn read_only(mut self) -> Self {
        self.edits = Some(false);
        self
    }
    pub fn run(mut self, f: RunFn) -> Self {
        self.handler = Handler::Run(f);
        self
    }
    pub fn deferred(mut self, f: DeferFn) -> Self {
        self.handler = Handler::Deferred(f);
        self
    }

    /// The name `Engine::api` knows this tool by.
    pub fn core_method(&self) -> &'static str {
        if self.alias.is_empty() { self.name } else { self.alias }
    }

    pub fn input_schema(&self) -> Value {
        let mut props = serde_json::Map::new();
        for p in &self.params {
            props.insert(p.name.to_string(), p.schema());
        }
        let required: Vec<&str> = self.params.iter().filter(|p| p.required).map(|p| p.name).collect();
        json!({"type": "object", "properties": props, "required": required, "additionalProperties": self.open})
    }

    /// One line: `name {a, b?, c?} -> returns`.
    pub fn signature(&self) -> String {
        let ps: Vec<String> = self.params.iter().map(|p| if p.required { p.name.to_string() } else { format!("{}?", p.name) }).collect();
        let mut s = format!("{} {{{}{}}}", self.name, ps.join(", "), if self.open { if ps.is_empty() { "..." } else { ", ..." } } else { "" });
        if !self.returns.is_empty() {
            s.push_str(" -> ");
            s.push_str(self.returns);
        }
        s
    }

    pub fn describe(&self) -> Value {
        json!({
            "name": self.name,
            "alias": if self.alias.is_empty() { Value::Null } else { json!(self.alias) },
            "category": self.category,
            "description": self.doc,
            "signature": self.signature(),
            "returns": self.returns,
            "input_schema": self.input_schema(),
        })
    }

    /// Check `params` against this tool's parameter list.
    pub fn validate(&self, params: &Value) -> Result<(), String> {
        let empty = serde_json::Map::new();
        let map = match params {
            Value::Object(m) => m,
            Value::Null => &empty,
            _ => return Err(format!("{}: params must be a JSON object, for example {}", self.name, self.example())),
        };
        for p in &self.params {
            match map.get(p.name) {
                None | Some(Value::Null) => {
                    if p.required {
                        return Err(format!("{}: missing required parameter '{}' ({}). Usage: {}", self.name, p.name, p.type_name(), self.signature()));
                    }
                }
                Some(v) => p.check(v).map_err(|e| format!("{}: {e}", self.name))?,
            }
        }
        if !self.open {
            for k in map.keys() {
                if !self.params.iter().any(|p| p.name == k) {
                    let hint = crate::settings::suggest(k, self.params.iter().map(|p| p.name)).map(|s| format!(" Did you mean '{s}'?")).unwrap_or_default();
                    return Err(format!("{}: unknown parameter '{k}'.{hint} Usage: {}", self.name, self.signature()));
                }
            }
        }
        Ok(())
    }

    fn example(&self) -> String {
        let mut m = serde_json::Map::new();
        for p in self.params.iter().filter(|p| p.required) {
            m.insert(p.name.to_string(), match p.ty {
                Ty::Num | Ty::Int => json!(0),
                Ty::Str => json!(p.choices.first().copied().unwrap_or("...")),
                Ty::Bool => json!(true),
                Ty::Vec(n) => json!(vec![0; n]),
                Ty::Arr => json!([]),
                Ty::Obj | Ty::Any => json!({}),
            });
        }
        Value::Object(m).to_string()
    }
}

static REGISTRY: OnceLock<Vec<Tool>> = OnceLock::new();

pub fn registry() -> &'static [Tool] {
    REGISTRY.get_or_init(build)
}

pub fn find(name: &str) -> Option<&'static Tool> {
    registry().iter().find(|t| t.name == name || (!t.alias.is_empty() && t.alias == name))
}

const GEOLOGY_HELP: &str = "How a simulated planet was made (preset `simulated`): {ocean, plates, uplift, age, rain, warmth, contrast, lakes, features}, each optional. ocean = share under the sea (0.62), plates = number of tectonic plates (0 = the seed's own), uplift = how fast mountains rise (1), age = how long rivers have worn them down (1; low is young and sharp, high old and rounded), rain (1), warmth added everywhere (0), contrast between equator and poles (1), lakes (1). features = land forms asked for by hand: [{kind: range|rift|land|sea|plateau|plain|lake|rain, path: [[lat, lon], ...], width_km (40), strength (1)}]; they go into the simulation, so valleys, rivers and climate form round them. Fields change only what they name; null goes back to the preset's. Takes up to a minute (a map made before is kept).";

fn unknown(name: &str) -> RpcError {
    let names = registry().iter().flat_map(|t| [t.name, t.alias]).filter(|s| !s.is_empty());
    let hint = crate::settings::suggest(name, names).map(|s| format!(" Did you mean '{s}'?")).unwrap_or_default();
    RpcError::method_not_found(format!("unknown method '{name}'.{hint} Call 'describe' for the list."))
}

/// Validate and run one call. Deferred tools are refused here (see `handle`).
/// The knobs every architect tool shares.
fn place_params() -> Vec<Param> {
    vec![
        string("describe", "The place in words, e.g. 'a poor riverside fishing village in medieval Japan' or 'rich modern American suburb of 20000'. Knobs you also pass win."),
        string("era", "prehistoric, ancient, medieval, early_modern, industrial, modern, near_future, far_future."),
        num("year", "Calendar year, negative = BCE (default: the setting world_year). Picks the era when none is given.").range(-10000.0, 3000.0),
        num("technology", "Technology level, 0 stone age to 10 spaceflight: decides what can be built at all (rail from 5, airfields from 6, containers from 7.3). Default: usual for the year. See the technology tool.").range(0.0, 10.0),
        string("region", "western_europe, mediterranean, middle_east, east_asia, south_asia, sub_saharan_africa, north_america, latin_america."),
        string("wealth", "poor, working, middle, affluent, elite."),
        string("settlement", "farmstead, hamlet, village, town, city, metropolis, suburb, informal_settlement, fortress, monastic."),
        string("skyline", "How high the place builds: none, low, medium, high or supertall. Default: what its people, region, wealth and year would have (about 40 storeys for 300,000 people in North America today, 80 for 3 million, half that in Europe)."),
        obj("rules", "Overrides deep-merged over the resolved rules (any field of describe_rules), e.g. {\"roads\": {\"pattern\": \"grid\"}}."),
    ]
}

pub fn call(e: &mut Engine, method: &str, params: &Value) -> Result<Value, RpcError> {
    let tool = find(method).ok_or_else(|| unknown(method))?;
    // `_agent` and `_workspace` (author and workspace for the change journal) are accepted by every tool
    let stripped = crate::editor::strip_meta(params).map_err(|m| RpcError::invalid_params(format!("{method}: {m}")))?;
    let (params, meta) = match &stripped {
        Some((p, m)) => (p, m.clone()),
        None => (params, Default::default()),
    };
    tool.validate(params).map_err(RpcError::invalid_params)?;
    let null_obj = json!({});
    let params = if params.is_null() { &null_obj } else { params };
    let r = crate::editor::run_tool(e, tool, params, &meta, |e, params| {
        // a fault in one tool is that call's error, not the end of the engine for everyone else
        let run = || match tool.handler {
            Handler::Core => e.api(tool.core_method(), params),
            Handler::Run(f) => f(e, params),
            Handler::Named(f) => f(e, tool.name, params),
            Handler::Deferred(_) => Err(format!("{} cannot be used here because it replies later; call it on its own", tool.name)),
        };
        crate::robust::guard_result(tool.name, run)
    });
    if let Ok(v) = &r {
        crate::agent::after_call(e, tool, v);
    }
    r.map_err(RpcError::failed)
}

/// Entry point for requests from the HTTP server.
pub fn handle(e: &mut Engine, req: ApiRequest) {
    let ApiRequest { method, params, reply } = req;
    if let Some(tool) = find(&method)
        && let Handler::Deferred(f) = tool.handler {
            let params = match crate::editor::strip_meta(&params) {
                Ok(Some((p, _))) => p,
                Ok(None) => params,
                Err(m) => {
                    let _ = reply.send(Err(RpcError::invalid_params(format!("{method}: {m}"))));
                    return;
                }
            };
            match tool.validate(&params) {
                Ok(()) => {
                    let again = reply.clone();
                    if let Err(m) = crate::robust::guard(tool.name, || f(e, &params, reply)) {
                        let _ = again.try_send(Err(RpcError::failed(m)));
                    }
                }
                Err(m) => {
                    let _ = reply.send(Err(RpcError::invalid_params(m)));
                }
            }
            return;
        }
    let r = call(e, &method, &params);
    let _ = reply.send(r);
}

/// Compact overview for `describe`.
pub fn summary() -> Value {
    let mut cats: Vec<&str> = vec![];
    for t in registry() {
        if !cats.contains(&t.category) {
            cats.push(t.category);
        }
    }
    let mut out = serde_json::Map::new();
    for c in cats {
        let list: Vec<Value> = registry().iter().filter(|t| t.category == c).map(|t| json!({"tool": t.signature(), "about": t.doc})).collect();
        out.insert(c.to_string(), Value::Array(list));
    }
    Value::Object(out)
}

/// MCP `tools/list` payload.
pub fn mcp_tools() -> Value {
    Value::Array(registry().iter().map(|t| json!({"name": t.name, "description": t.doc, "inputSchema": t.input_schema()})).collect())
}

/// Markdown reference, generated from the registry (`autbot tools --markdown`).
pub fn markdown() -> String {
    let mut s = String::from("# Autbot Engine tool reference\n\n<!-- Generated by `autbot tools --markdown`. Do not edit by hand. -->\n\n");
    s.push_str("Every tool is available three ways with the same name and parameters:\n\n");
    s.push_str("- MCP: `autbot mcp` (stdio), tool name as below.\n");
    s.push_str("- HTTP: `POST http://127.0.0.1:7777/rpc` with `{\"method\": \"<name>\", \"params\": {...}}`.\n");
    s.push_str("- Shell: `autbot call <name> '{...}'`.\n\n");
    let mut cats: Vec<&str> = vec![];
    for t in registry() {
        if !cats.contains(&t.category) {
            cats.push(t.category);
        }
    }
    for c in cats {
        s.push_str(&format!("## {c}\n\n"));
        for t in registry().iter().filter(|t| t.category == c) {
            s.push_str(&format!("### `{}`\n\n{}\n\n", t.name, t.doc));
            if !t.alias.is_empty() {
                s.push_str(&format!("Also accepted as `{}`.\n\n", t.alias));
            }
            if t.params.is_empty() {
                s.push_str(if t.open { "Parameters: any (see description).\n\n" } else { "No parameters.\n\n" });
            } else {
                s.push_str("| Parameter | Type | Required | Description |\n| --- | --- | --- | --- |\n");
                for p in &t.params {
                    let mut d = p.doc.replace('|', "\\|");
                    if !p.choices.is_empty() {
                        d.push_str(&format!(" One of: {}.", p.choices.join(", ")));
                    }
                    match (p.min.is_finite(), p.max.is_finite()) {
                        (true, true) => d.push_str(&format!(" Range {} to {}.", p.min, p.max)),
                        (true, false) => d.push_str(&format!(" Minimum {}.", p.min)),
                        (false, true) => d.push_str(&format!(" Maximum {}.", p.max)),
                        _ => {}
                    }
                    s.push_str(&format!("| `{}` | {} | {} | {} |\n", p.name, p.type_name().replace('|', "\\|"), if p.required { "yes" } else { "no" }, d));
                }
                if t.open {
                    s.push_str("\nOther parameters are accepted (see description).\n");
                }
                s.push('\n');
            }
            if !t.returns.is_empty() {
                s.push_str(&format!("Returns: `{}`\n\n", t.returns));
            }
        }
    }
    s
}

const MODES: &[&str] = &["walk", "fly", "noclip", "orbit"];
const PRESET_NAMES: &[&str] = &["low", "medium", "high", "ultra", "extreme"];

fn camera_params() -> Vec<Param> {
    vec![
        num("x", "Local X (east) in metres, in the site frame of the body."),
        num("y", "Local Y: height above the body's datum radius in metres. Leave out to stand on the ground."),
        num("z", "Local Z (south) in metres."),
        string("body", "Planet or moon to go to first (see list_bodies). Default: the body you are on."),
        num("lat", "Latitude in degrees, instead of x/z.").range(-90.0, 90.0),
        num("lon", "Longitude in degrees, instead of x/z.").range(-360.0, 360.0),
        num("alt", "With lat/lon (or alone): metres above the ground. Large values give a view from orbit.").range(0.0, 5.0e8),
        num("yaw", "Heading in degrees. 0 looks towards -Z (north), 90 towards +X (east)."),
        num("pitch", "Degrees above (+) or below (-) the horizon.").range(-89.0, 89.0),
        vec3("look_at", "World point [x,y,z] to look at (overrides yaw and pitch)."),
    ]
}

fn image_params() -> Vec<Param> {
    vec![int("width", "Image width in pixels (default 1280).").range(64.0, 7680.0), int("height", "Image height in pixels (default 720).").range(64.0, 4320.0)]
}

/// Entity fields, shared by spawn_entity, update_entity and update_entities.
pub fn entity_fields() -> Vec<Param> {
    vec![
        string("name", "Name, used by find(name) in scripts."),
        vec3("position", "[x,y,z] in metres. With snap_to_ground, y is the height above the terrain."),
        vec3("rotation", "[yaw,pitch,roll] in degrees."),
        vec3("scale", "[x,y,z] size multiplier. Primitives are 1 m across at scale 1."),
        vec3("color", "[r,g,b], each 0 to 1."),
        num("emissive", "Glow strength. 0 is off.").range(0.0, 1000.0),
        boolean("snap_to_ground", "Keep the entity on the terrain surface."),
        string("script", "Rhai source. May define fn init() and fn update(dt). ID is the entity id."),
        arr("tags", "List of strings, for tagged(tag) and filters."),
        any("data", "Any JSON you want to keep on the entity (health, quest state...)."),
        boolean("collider", "Whether the player and dynamic entities collide with it (default true)."),
        string("body", "Planet or moon the entity is on (default: the body the player is on). Its position is in that body's site frame."),
        boolean("dynamic", "Simulate it as a rigid body: it falls under the body's gravity, tumbles, rolls, stacks and hits other entities, tree trunks and the player, is slowed by air and water, and floats or sinks by its density. Default false (static, free)."),
        string("material", "What it is made of: gives density, bounce and friction (see list_materials), for example wood, stone, iron, ice, rubber. Default: stone, or wood for trees."),
        num("density", "Density in kg/m^3 instead of the material's. Mass = density times the volume of the shape at its scale.").range(0.0, 1.0e6),
        num("mass", "Mass in kg instead of density times volume. With density as well, the two fix how much material there is (a hollow shape).").range(0.0, 1.0e15).big(),
        vec3("velocity", "[x,y,z] in m/s (dynamic entities)."),
        num("restitution", "Bounce, 0 (none) to 1 (perfect). Default: from the material.").range(0.0, 1.0),
        num("friction", "Sliding friction coefficient. Default: from the material.").range(0.0, 10.0),
        boolean("upright", "A dynamic entity that never tips over: it falls, slides and is pushed but does not rotate. Default false."),
        string("animation", "Clip of the entity's glTF model to loop (list_animations); \"\" for the rest pose."),
        num("animation_speed", "Playback speed of the clip, 1 as authored; negative plays backwards.").range(-100.0, 100.0),
        boolean("animation_once", "Play the clip once and hold its last pose (event animation_finished)."),
        any("anim_graph", "Animation graph driving the model instead of animation: a graph object or a define_anim_graph name (docs/ANIMATION_GRAPHS.md); null for none."),
        obj("anim_params", "Animation graph parameter values, {name: number | bool}."),
        boolean("foot_ik", "Plant the feet of a humanoid glTF model on the ground and props under them, turned to the slope, with the hips lowered and feet locked while the clip has them down (see humanoid_map; global setting foot_ik)."),
        string("animation_source", "Play the clips of another humanoid glTF model on this one, retargeted by humanoid bone map (list_animations then lists those clips). \"\" for the model's own."),
        any("lifecycle", "What happens to it over game days: {preset: \"storefront\", state: \"damaged\", since: <day>} or {state, since, rules: [{from, to, after_days, chance?, set?}]}. Easier with set_lifecycle; see lifecycle_presets."),
        string("interior", "Name or id of the building whose interior this is part of: world streaming keeps it live only within interior_radius of the camera (its own layer of cells)."),
        boolean("stream", "World streaming: false keeps the entity live wherever the camera is; true lets it be unloaded with its cell even with a script or while moving. Leave it out for the default (static and resting entities without a script stream)."),
    ]
}

/// Entity filter, shared by query_entities, update_entities and delete_entities.
pub fn filter_params() -> Vec<Param> {
    vec![
        arr("ids", "Only these entity ids."),
        string("tag", "Only entities with this tag."),
        string("name", "Only entities with exactly this name."),
        string("name_contains", "Only entities whose name contains this text (case-insensitive)."),
        string("mesh", "Only entities with this mesh, for example cube or tree:oak."),
        vec3("near", "Centre [x,y,z] for a distance filter. Results are sorted nearest first."),
        num("radius", "Maximum distance from 'near' in metres (default 50).").min(0.0),
        boolean("has_script", "Only entities with (true) or without (false) a script."),
    ]
}

fn build() -> Vec<Tool> {
    use crate::agent as a;
    use crate::architect::agent as ar;
    let mut v = vec![
        // ------------------------------------------------------------ start here
        Tool::new("describe_engine", "start here", "Start here. Engine overview: coordinate conventions, every tool by category, console commands, settings, species, scripting reference and current state.")
            .alias("describe")
            .returns("{engine, version, coordinates, tools, console_commands, settings, species, primitives, scripting, state}"),
        Tool::new("describe_tool", "start here", "Full description and JSON schema of one tool.")
            .param(string("name", "Tool name.").req())
            .returns("{name, description, signature, input_schema}")
            .run(|_, p| {
                let n = p["name"].as_str().unwrap_or("");
                find(n).map(|t| t.describe()).ok_or_else(|| unknown(n).message)
            }),
        Tool::new("get_state", "start here", "Player position and mode (with in_water, swimming, head_under_water, water_depth), the body and its gravity here, the simulation clock (day, time of day, rate), the sun, whether the camera is under water, FPS, GPU, streaming and render stats, pause state.").returns("{player, ground_height, body: {name, radius, gravity, sea_level, air_density}, camera: {underwater, water_depth}, sun: {elevation_deg, eclipse}, clock: {universe_time, rate, running, day_length_s, year_s}, time_of_day, day, sim_time, fps, frame_ms, gpu, resolution, streaming, render, entities, paused}"),
        Tool::new("command", "start here", "Run an in-game console command, for example 'fly', 'tp 1200 -800', 'time 18.5', 'preset ultra' or 'help'.")
            .param(string("line", "The command line.").req())
            .returns("string (the command's output)"),
        // ------------------------------------------------------------ camera and images
        Tool::new("screenshot", "camera and images", "Render the world and return the image. Optionally move the camera first and set the time of day. Waits for streaming to finish unless settle is false.")
            .params(camera_params())
            .param(num("time_of_day", "Hour 0-24 to set before rendering.").range(0.0, 24.0))
            .params(image_params())
            .param(boolean("hud", "Draw the stats HUD (FPS is measured over a few warm-up frames)."))
            .param(boolean("settle", "Wait for vegetation streaming to finish first (default true)."))
            .param(num("settle_seconds", "Longest time to wait for streaming (default 20).").range(0.0, 600.0))
            .param(string("path", "Where to save the PNG. Default: screenshots/shot_<n>.png."))
            .images()
            .returns("{path, width, height, camera}"),
        Tool::new("set_camera", "camera and images", "Move the player/camera. x,y,z is the feet position.")
            .alias("teleport")
            .params(camera_params())
            .param(string("mode", "Movement mode.").choices(MODES))
            .returns("{position, eye, yaw_deg, pitch_deg, mode, on_ground, velocity}"),
        Tool::new("multi_view", "camera and images", "Screenshots of one spot from several sides (for checking something you built). The camera is put back afterwards.")
            .param(vec3("target", "Point [x,y,z] to look at. Default: the given entity, or the player."))
            .param(int("entity", "Look at this entity instead of a point.").min(0.0))
            .param(num("distance", "Camera distance from the target in metres (default 15).").range(0.5, 20000.0))
            .param(arr("views", "Any of: north, east, south, west, top, ne, se, sw, nw. Default: north, east, south, west, top."))
            .param(num("elevation", "Camera angle above the horizon in degrees for side views (default 25).").range(-10.0, 89.0))
            .params(image_params())
            .param(num("time_of_day", "Hour 0-24 to set before rendering.").range(0.0, 24.0))
            .param(string("dir", "Folder for the PNGs. Default: screenshots."))
            .images()
            .returns("{images: [{view, path, eye, yaw_deg, pitch_deg}]}")
            .run(a::multi_view),
        Tool::new("camera_path", "camera and images", "Render frames along a smooth path through keyframes (a fly-through). The camera is put back afterwards.")
            .param(arr("keyframes", "At least 2 of {position: [x,y,z], yaw?, pitch?, look_at?: [x,y,z]}.").req())
            .param(int("frames", "How many frames to render along the path (default 8).").range(2.0, 240.0))
            .params(image_params())
            .param(string("dir", "Folder for the PNGs. Default: screenshots."))
            .param(string("prefix", "File name prefix (default 'path')."))
            .images()
            .returns("{images: [{frame, path, eye, yaw_deg, pitch_deg}]}")
            .run(a::camera_path),
        // ------------------------------------------------------------ world queries
        Tool::new("query_terrain", "world queries", "Height, slope, forest density and biome at one point {x,z} or many {points: [[x,z],...]}.")
            .param(num("x", "Local X."))
            .param(num("z", "Local Z."))
            .param(arr("points", "List of [x,z] pairs (up to 10000)."))
            .param(num("lat", "Latitude in degrees, instead of x/z.").range(-90.0, 90.0))
            .param(num("lon", "Longitude in degrees, instead of x/z.").range(-360.0, 360.0))
            .param(arr("latlon", "List of [lat,lon] pairs, instead of points."))
            .param(string("body", "Body to query (default: the one the player is on)."))
            .returns("[{x, z, height, slope_deg, forest_density, biome, underwater}]"),
        Tool::new("raycast", "world queries", "Cast a ray and report the first thing it hits: terrain, water or an entity. Default: from the camera, in the view direction.")
            .param(vec3("origin", "Start point [x,y,z]. Default: the camera eye."))
            .param(vec3("direction", "Direction [x,y,z] (any length). Default: yaw/pitch, or the view direction."))
            .param(num("yaw", "Heading in degrees, instead of direction."))
            .param(num("pitch", "Pitch in degrees, instead of direction.").range(-90.0, 90.0))
            .param(num("max_distance", "How far to look in metres (default 5000).").range(0.01, 200_000.0))
            .param(boolean("entities", "Test entities (default true)."))
            .param(boolean("water", "Stop at the water surface (default true)."))
            .returns("{hit: terrain|water|entity|null, position, distance, normal, entity?: {id, name}}")
            .run(a::raycast),
        Tool::new("find_sites", "world queries", "Find building sites: flat, dry ground near a point, sorted flattest first.")
            .param(num("x", "Centre X. Default: the player."))
            .param(num("z", "Centre Z. Default: the player."))
            .param(num("radius", "Search radius in metres (default 500).").range(1.0, 50_000.0))
            .param(int("count", "How many sites to return (default 5).").range(1.0, 100.0))
            .param(num("max_slope_deg", "Steepest ground allowed (default 8).").range(0.0, 90.0))
            .param(num("min_forest", "Lowest forest density allowed, 0-1 (default 0).").range(0.0, 1.0))
            .param(num("max_forest", "Highest forest density allowed, 0-1 (default 1).").range(0.0, 1.0))
            .param(num("clear_radius", "Radius in metres that must be flat around the site (default 10).").range(0.0, 500.0))
            .param(num("min_spacing", "Smallest distance between returned sites (default 2 x clear_radius).").min(0.0))
            .returns("{sites: [{x, z, height, slope_deg, forest_density, height_range}], sampled}")
            .run(a::find_sites),
        Tool::new("census", "world queries", "Count streamed vegetation and animals by species around x,z within radius, and say where the nearest animal of each kind stands. Only tiles that are loaded are counted.")
            .param(num("x", "Centre X. Default: the player."))
            .param(num("z", "Centre Z. Default: the player."))
            .param(num("radius", "Radius in metres (default 100).").min(0.0))
            .returns("{radius, counts: {species: n}, fauna: {kind: n}, nearest: {kind: [x, z]}}"),
        // ------------------------------------------------------------ terrain
        Tool::new("edit_terrain", "terrain", "Stamp a terrain edit. flatten: set the ground to 'height' and clear vegetation. raise: lift (or lower, if negative) by 'height'. clear: remove vegetation only (it becomes lawn). glade: a wild clearing in the woods: no trees, but meadow, flowers and a ragged edge of bushes and young trees. Up to 262,144 edits; a height query only visits the edits near the point, so thousands (a flatten per plot, a string along each road) cost about what a few do.")
            .param(string("kind", "What to do.").choices(&["flatten", "raise", "clear", "glade"]).req())
            .param(num("x", "Centre X (or pass lat/lon)."))
            .param(num("z", "Centre Z (or pass lat/lon)."))
            .param(num("lat", "Latitude in degrees, instead of x/z.").range(-90.0, 90.0))
            .param(num("lon", "Longitude in degrees, instead of x/z.").range(-360.0, 360.0))
            .param(string("body", "Body to edit (default: the one the player is on)."))
            .param(num("radius", "Radius of the full-strength area in metres (default 20).").range(0.1, 5000.0))
            .param(num("height", "flatten: target height (default: current ground height). raise: metres to add.").range(-10_000.0, 10_000.0))
            .param(num("falloff", "Width of the blend ring outside the radius (default radius/2).").range(0.0, 5000.0))
            .returns("{edits}"),
        Tool::new("undo_terrain", "terrain", "Remove the most recent terrain edit.").returns("string"),
        // ------------------------------------------------------------ entities
        Tool::new("spawn_entity", "entities", "Create an entity. mesh is cube, sphere, cylinder, cone, plane, tree:<species>, a path to a .gltf/.glb file or prop:<id> (street furniture and yard goods, listed by architect_options under props; the position is its foot and scale multiplies its real size). Without a position it appears on the ground in front of the player.")
            .alias("spawn")
            .param(string("mesh", "Mesh name or glTF path.").req())
            .params(entity_fields())
            .param(num("lat", "Latitude in degrees: place it on the ground there instead of at 'position'.").range(-90.0, 90.0))
            .param(num("lon", "Longitude in degrees (with lat).").range(-360.0, 360.0))
            .param(num("height", "With lat/lon: metres above the ground (default 0).").range(-10_000.0, 1.0e7))
            .returns("{id}"),
        Tool::new("update_entity", "entities", "Change fields of one entity. Only the fields you pass change.").param(int("id", "Entity id.").min(0.0).req()).param(string("mesh", "New mesh.")).params(entity_fields()).returns("{id}"),
        Tool::new("apply_impulse", "entities", "Push a dynamic entity: add momentum (impulse, in newton seconds = kg m/s; the velocity changes by impulse / mass) and/or add velocity directly.")
            .param(int("id", "Entity id.").min(0.0).req())
            .param(vec3("impulse", "[x,y,z] in newton seconds, site frame (y up)."))
            .param(vec3("velocity", "[x,y,z] in m/s to add, whatever the mass."))
            .returns("{id, velocity, mass}"),
        Tool::new("list_materials", "entities", "The materials table: density (kg/m^3), bounce and friction of each material an entity can be made of.").returns("{materials: [{name, density, restitution, friction, floats_in_water}]}"),
        Tool::new("delete_entity", "entities", "Delete one entity. Its children go to its parent (keeping their place) unless children is \"delete\".").param(int("id", "Entity id.").min(0.0).req()).param(string("children", "reparent (default) or delete (the whole subtree).").choices(&["reparent", "delete"])).returns("string"),
        Tool::new("get_entity", "entities", "Full JSON of one entity, also one unloaded by world streaming (then unloaded: true and its cell).").param(int("id", "Entity id.").min(0.0).req()).returns("entity"),
        Tool::new("list_entities", "entities", "Short list of live entities (id, name, mesh, position, tags), optionally with one tag. Use query_entities for more filters, and its include_unloaded for entities world streaming has put away.").param(string("tag", "Only entities with this tag.")).returns("[{id, name, mesh, position, tags, has_script}]"),
        Tool::new("query_entities", "entities", "Find entities by id, tag, name, mesh, distance or script. All filters must match.")
            .params(filter_params())
            .param(int("limit", "Most entities to return (default 200).").range(1.0, 10_000.0))
            .param(int("offset", "Skip this many matches first (default 0).").min(0.0))
            .param(boolean("full", "Return every field instead of the short form."))
            .param(boolean("include_unloaded", "Also search the entities of far cells that world streaming has unloaded into the world store (default false: only live entities; slower, as stored cells are read). Those are marked unloaded: true."))
            .returns("{total, entities: [...]}")
            .run(a::query_entities),
        Tool::new("update_entities", "entities", "Change the same fields on every entity that matches a filter, and/or move them all by an offset.")
            .param(obj("filter", "Which entities: {ids?, tag?, name?, name_contains?, mesh?, near?, radius?, has_script?}. Use {} with all: true for every entity.").req())
            .param(obj("set", "Fields to set (same fields as spawn_entity)."))
            .param(vec3("translate", "Move each entity by [dx,dy,dz]."))
            .param(boolean("all", "Required to be true when the filter is empty."))
            .param(boolean("include_unloaded", "Also change entities of far cells unloaded by world streaming (default: only when the filter is by ids)."))
            .returns("{updated: [ids]}")
            .run(a::update_entities),
        Tool::new("delete_entities", "entities", "Delete every entity that matches a filter.")
            .param(obj("filter", "Which entities: {ids?, tag?, name?, name_contains?, mesh?, near?, radius?, has_script?}.").req())
            .param(boolean("all", "Required to be true when the filter is empty (deletes everything)."))
            .param(boolean("include_unloaded", "Also delete entities of far cells unloaded by world streaming (default: only when the filter is by ids)."))
            .param(string("children", "Children of deleted entities: reparent (default, to the deleted entity's parent) or delete.").choices(&["reparent", "delete"]))
            .returns("{deleted: [ids]}")
            .run(a::delete_entities),
        Tool::new("batch", "entities", "Run many calls in one request, in order, within one frame. Use it to build things fast (hundreds of spawns) or to make a group of edits appear at once.")
            .param(arr("calls", "List of {method, params}. Up to 5000.").req())
            .param(boolean("stop_on_error", "Stop at the first failing call (default true)."))
            .returns("{ok, count, failed, results: [{ok, result | error}]}")
            .run(a::batch),
        // ------------------------------------------------------------ scripts
        Tool::new("run_script", "scripts", "Evaluate Rhai code once and return the result as JSON text. See describe_engine for the scripting API.").param(string("source", "Rhai code.").req()).returns("string"),
        Tool::new("set_script", "scripts", "Install, replace or (with empty source) remove a named global script. fn init() runs once, fn update(dt) every frame.")
            .param(string("name", "Script name.").req())
            .param(string("source", "Rhai source. Empty removes the script."))
            .returns("{scripts: [names]}"),
        Tool::new("lint_script", "scripts", "Check a script without running it: syntax errors with line and column, unknown functions, wrong init/update signatures.")
            .param(string("source", "Rhai source.").req())
            .param(string("kind", "entity or global scripts should define init/update; snippet is code for run_script (default entity).").choices(&["entity", "global", "snippet"]))
            .returns("{ok, errors: [{line, column, message}], warnings: [{line, message}], functions}")
            .run(a::lint_script),
        Tool::new("list_scripts", "scripts", "Global scripts with their source, entities that have scripts, and each script's last error.").returns("{globals: [{name, source, error}], entities: [{id, name, error}]}").run(a::list_scripts),
        // ------------------------------------------------------------ play-testing
        Tool::new("set_input", "play-testing", "Hold movement input like a player. Inputs you leave out are released, so {} stops. Combine with wait or step.")
            .param(num("forward", "1 forward, -1 back.").range(-1.0, 1.0))
            .param(num("right", "1 right, -1 left.").range(-1.0, 1.0))
            .param(num("up", "Fly mode: 1 up, -1 down.").range(-1.0, 1.0))
            .param(boolean("run", "Hold run."))
            .param(boolean("jump", "Hold jump. In water: swim up."))
            .param(boolean("crouch", "Hold crouch. In water: dive and swim down."))
            .param(boolean("sprint", "Third person: hold sprint."))
            .param(boolean("walk", "Third person: hold walk (slow)."))
            .param(boolean("aim", "Third person: hold aim (camera over the shoulder, the character faces where the camera looks)."))
            .param(arr("actions", "Input actions to hold: game actions from define_action, or press-once actions such as quicksave or fly (each runs once when it starts being held). Use the fields above for movement."))
            .returns("{ok}"),
        Tool::new("wait", "play-testing", "Let the simulation run for N seconds of real time, then reply.")
            .param(num("seconds", "How long to wait.").range(0.0, 300.0).req())
            .returns("{waited}")
            .deferred(a::wait),
        Tool::new("step", "play-testing", "Advance the simulation by fixed time steps right now, without waiting for real time. Deterministic, and much faster than wait.")
            .param(num("seconds", "Simulated time to advance (default: one frame).").range(0.0, 600.0))
            .param(int("frames", "Number of steps, instead of seconds.").range(1.0, 36_000.0))
            .param(num("dt", "Step length in seconds (default 1/60).").range(0.001, 0.1))
            .returns("{frames, sim_time, player}")
            .run(a::step),
        Tool::new("play_test", "play-testing", "Scripted play-test: hold inputs for a time, step by step, with fixed time steps, then check the outcome. Returns the recorded path, the console output and pass/fail for every check.")
            .param(obj("start", "Where to begin: {x, z, y?, yaw?, pitch?, mode?}. Default: where the player is."))
            .param(arr("steps", "List of {seconds, forward?, right?, up?, run?, jump?, crouch?, sprint?, walk?, aim?, yaw?, pitch?, look_at?, command?, label?}. Inputs hold for that step only.").req())
            .param(arr("checks", "Checks to run at the end (same format as assert_state)."))
            .param(num("dt", "Step length in seconds (default 1/60).").range(0.001, 0.1))
            .param(num("sample_hz", "Path samples per simulated second (default 4).").range(0.1, 60.0))
            .param(boolean("settle", "Wait for streaming at the start so tree collisions are loaded (default true)."))
            .param(boolean("restore", "Put the player back afterwards (default false)."))
            .returns("{passed, checks, steps, samples, distance, final, console, events}")
            .run(a::play_test),
        Tool::new("assert_state", "play-testing", "Check conditions and report pass/fail for each. A check is {state: \"player.position.1\", op, value, tolerance?} against get_state, {entity: id, field, op, value}, {script: \"rhai expression that is true\"}, {near: [x,y,z], within: metres} for the player, or {console_contains: text}. Every check can have a 'label'.")
            .param(arr("checks", "List of checks. op is one of == != < <= > >= contains.").req())
            .returns("{passed, failed, results: [{ok, label, actual, expected, message}]}")
            .run(a::assert_state),
        Tool::new("record_start", "play-testing", "Start recording the player (position, speed, mode) in real time, for example while a person plays or during wait.")
            .param(num("hz", "Samples per second (default 10).").range(0.1, 120.0))
            .param(int("max_samples", "Stop after this many samples (default 20000).").range(1.0, 200_000.0))
            .returns("{recording}")
            .run(a::record_start),
        Tool::new("record_stop", "play-testing", "Stop recording and return the samples.").returns("{samples: [{t, position, yaw_deg, speed, on_ground, mode}], duration, distance}").run(a::record_stop),
        Tool::new("set_paused", "play-testing", "Pause or resume the simulation (player, scripts, day cycle). step and play_test still advance it.").param(boolean("paused", "true to pause.").req()).returns("{paused}").run(a::set_paused),
        // ------------------------------------------------------------ logs and events
        Tool::new("console_log", "logs and events", "Recent console output, including script logs and errors. Pass the returned next_seq as 'since' to get only new lines.")
            .param(int("lines", "Most lines to return (default 40).").range(1.0, 400.0))
            .param(int("since", "Only lines with seq >= this.").min(0.0))
            .param(string("contains", "Only lines containing this text (case-insensitive)."))
            .returns("{lines: [{seq, text}], next_seq}")
            .run(a::console_log),
        Tool::new("poll_events", "logs and events", "Events since a sequence number: entity_spawned, entity_deleted, console, script_error, settings_changed, terrain_edited, scene_loaded, screenshot, mode_changed, landed, player_hit (a falling tree), entity_hit, entity_splash, entered_water, left_water, submerged, surfaced (the head going under and coming up), tree_damaged, tree_felled, tree_landed, tree_limbed, tree_regrown, area_cleared, destruction_changed, entity_damaged, entity_broken (id, name, material, how, position, cause, pieces, mass, part, building), building_damaged (a building opened into parts), windows_broken, collapse_started, collapse_finished, explosion, vehicle_blasted, blast_felt, entity_hit (a dynamic entity hit something at more than 3 m/s: id, speed, position), animation_finished (a clip played once reached its end: id, clip), particles_finished (a burst or stopped emitter is gone: id), changed (the change journal moved: seq, tool, action edit|undo|redo|rollback|abort, author, workspace), lifecycle_changed (id, from, to, at_day), cell_caught_up (a cell came back and its lifecycles caught up: cell, elapsed_days, changed, removed, transitions), time_skipped. With timeout, waits until an event arrives.")
            .param(int("since", "Only events with seq >= this (default: everything still kept).").min(0.0))
            .param(arr("types", "Only these event types."))
            .param(num("timeout", "Seconds to wait for an event if there is none yet (default 0).").range(0.0, 120.0))
            .param(int("limit", "Most events to return (default 200).").range(1.0, 2000.0))
            .returns("{events: [{seq, time, type, ...}], next_seq, dropped}")
            .deferred(a::poll_events),
        // ------------------------------------------------------------ settings and performance
        Tool::new("get_settings", "settings and performance", "Current value of every setting.").returns("{key: value}"),
        Tool::new("describe_settings", "settings and performance", "Every setting with its type, value, default, allowed range, unit and meaning, plus what each quality preset sets.")
            .returns("{settings: [{key, type, value, default, min, max, unit, scope, live, doc}], presets, current_preset}")
            .run(|e, _| Ok(e.settings.describe())),
        Tool::new("set_settings", "settings and performance", "Change settings, for example {\"tree_distance\": 5000, \"time_of_day\": 19} or {\"preset\": \"ultra\"}. Values are range-checked; nothing changes if any value is bad.")
            .param(string("preset", "Quality preset to apply first.").choices(PRESET_NAMES))
            .param(string("physics", "Physics preset to apply first: realistic (gravity as the masses give it, air drag, real-time days) or arcade (firm jumps, no air drag, 20-minute days).").choices(crate::settings::PHYSICS_PRESETS))
            .param(string("weather", "Weather preset to apply first; sets cloud_cover, rain, fog_density and wind together.").choices(crate::settings::WEATHER_PRESETS))
            .open()
            .returns("{key: value} (all settings)"),
        Tool::new("profile", "settings and performance", "Render a number of frames off-screen from the current camera and report frame times, render stats and a per-stage breakdown: GPU passes and CPU steps, including the simulation (player, scripts, NPCs, destruction, audio). Compare two runs to see what got slower.")
            .param(int("frames", "Frames to time (default 60).").range(1.0, 2000.0))
            .param(int("warmup", "Frames to render first without timing (default 5).").range(0.0, 200.0))
            .params(image_params())
            .param(boolean("settle", "Wait for streaming first (default true)."))
            .returns("{frames, avg_ms, median_ms, p99_ms, min_ms, max_ms, fps, resolution, render, streaming, entities, gpu, cpu_frame_build_ms, stages: {gpu_ms, cpu_ms, gpu_timers}}")
            .run(a::profile),
        // ------------------------------------------------------------ universe and procedural generation
        Tool::new("list_bodies", "universe and procgen", "Every star, planet and moon of the active star system, with radius, gravity, orbit and where it is now.").returns("[{name, kind, parent, radius, surface_gravity, ...}]"),
        Tool::new("get_body", "universe and procgen", "Full definition of one body, including the terrain recipe and biome in effect.")
            .param(string("body", "Body name (default: the one the player is on)."))
            .returns("{name, kind, parent, radius, mass, surface_gravity, rotation_period, axial_tilt, orbit, preset, terrain, biome, biomes, climate, flora, shape, atmosphere, seed, spawn, climate_in_effect, flora_in_effect, shape_in_effect: {relief, ruggedness, mountain_height, valley_depth, flatness, cliffiness, max_slope, valley_width, preset, biomes}, walkability (share of the land under 30 degrees, 0..1), physical: {mass, radius, density, surface_gravity, escape_velocity, low_orbit_speed, rotation_period, day_length, orbit_period, orbital_speed, year, sphere_of_influence, air_density}}"),
        Tool::new("gravity_at", "universe and procgen", "Gravity at a point: the total from every body's mass, each body's share, the tide, air density, escape velocity and circular orbit speed there. Without a position: where the player is.")
            .param(string("body", "Body the point is given on (default: the one the player is on)."))
            .param(num("lat", "Latitude in degrees (with lon).").range(-90.0, 90.0))
            .param(num("lon", "Longitude in degrees.").range(-360.0, 360.0))
            .param(num("alt", "Metres above the ground (default 0)."))
            .param(num("x", "Site-frame x (with z) instead of lat/lon."))
            .param(num("y", "Site-frame height above the datum (default: on the ground)."))
            .param(num("z", "Site-frame z."))
            .returns("{body, altitude, gravity, by_body: [{name, acceleration}], tide, air_density, escape_velocity, circular_orbit_speed, circular_orbit_period}"),
        Tool::new("get_sky", "universe and procgen", "The sky from a place, worked out from where the bodies are on the simulation clock: sun elevation and azimuth, each planet and moon with its position, size, phase and whether it is in shadow, and solar eclipses. Without a position: where the player is.")
            .param(string("body", "Body to stand on (default: the one the player is on)."))
            .param(num("lat", "Latitude in degrees (with lon).").range(-90.0, 90.0))
            .param(num("lon", "Longitude in degrees.").range(-360.0, 360.0))
            .param(num("alt", "Metres above the ground (default 0)."))
            .returns("{body, lat, lon, clock: {universe_time, day, time_of_day, rate, day_length_s, year_s, year_fraction}, sun: {elevation_deg, azimuth_deg, up, eclipse, eclipsed_by}, bodies: [{name, elevation_deg, azimuth_deg, angular_diameter, phase, in_shadow}]}"),
        Tool::new("define_body", "universe and procgen", "Add a planet or moon, or change fields of an existing one (matched by name). Size and weight: pass any two of radius, mass, density, surface_gravity and escape_velocity and the rest is derived (g = G M / r^2); values that contradict each other are refused. The orbital period always follows from the parent's mass and the orbit's size. The universe is rebuilt; the player stays in place when possible.")
            .param(string("name", "Body name.").req())
            .param(string("kind", "star, planet or moon."))
            .param(string("parent", "Body it orbits (default: the star)."))
            .param(num("radius", "Radius in metres.").range(1000.0, 1.0e8))
            .param(num("surface_gravity", "Gravity at the surface in m/s^2.").range(0.0, 1000.0))
            .param(num("mass", "Mass in kg.").range(0.0, 1.0e40).big())
            .param(num("density", "Mean density in kg/m^3 (Earth 5,514; the default bodies are small and much denser).").range(0.0, 1.0e12).big())
            .param(num("escape_velocity", "Escape velocity from the surface in m/s.").range(0.0, 3.0e8))
            .param(num("rotation_period", "Seconds for one turn against the stars (sidereal). 0 = no spin, negative = backwards.").range(-1.0e12, 1.0e12).big())
            .param(num("day_length", "Seconds from noon to noon, instead of rotation_period (which is then derived from it and the year).").range(1.0, 1.0e12).big())
            .param(num("axial_tilt", "Degrees between the spin axis and the orbit's axis: the cause of seasons.").range(-180.0, 180.0))
            .param(obj("orbit", "Orbit elements: semi_major_axis (m) or period (s; the other one follows from the parent's mass), eccentricity, inclination, ascending_node, arg_periapsis, mean_anomaly (degrees). Only the fields you pass change."))
            .param(string("preset", "Terrain preset name (see procgen_presets)."))
            .param(any("terrain", "Terrain recipe: {base, sea_level, layers: [...]}. null returns to the preset."))
            .param(any("biome", "Biome rules (forest, tree line, snow line, tints). null returns to the preset."))
            .param(num("atmosphere", "0 (none) to 1 (earth-like).").range(0.0, 1.0))
            .param(int("seed", "Terrain seed.").min(0.0))
            .param(arr("spawn", "[lat, lon] of the body's site frame origin, in degrees."))
            .param(any("flora", "Dials for the size and density of plants and stones, saved with the body: a preset name (earth, jurassic, carboniferous, ice_age, miniature, overgrown) or {preset, tree_scale, tree_density, size_variance, undergrowth_scale, undergrowth_density, grass_height, rock_scale, rock_density, variation, species: {name: weight}, biomes: {biome: {same dials}}, fauna_scale}, each optional and 1 by default. Naming a preset starts again from it; other fields change only what they name; null removes the block. See list_biomes for ranges."))
            .param(any("shape", "Terrain shape knobs, saved with the body: a preset name (default, gentle, flat, dramatic, plateau, playable) or {preset, relief, ruggedness, mountain_height, valley_depth, flatness, cliffiness, max_slope, valley_width, biomes: {biome: {same knobs}}}, each optional. All are 1 by default (no change) except max_slope (degrees, 0 = off). relief = overall height range, ruggedness = hills and small features, flatness = share of near-level land, cliffiness 0 = walkable slopes everywhere and above 1 = terraces and mesas, max_slope = gameplay slope cap. Naming a preset starts again from it; other fields change only what they name; null removes the block. get_body shows shape_in_effect and walkability. See list_biomes or describe_engine for ranges."))
            .param(any("geology", GEOLOGY_HELP))
            .open()
            .returns("the body, as get_body"),
        Tool::new("remove_body", "universe and procgen", "Remove a planet or moon (not the home planet, and not one that others orbit).").param(string("name", "Body name.").req()).returns("{bodies}"),
        Tool::new("set_terrain", "universe and procgen", "Change how a body's terrain is generated: pick a preset, pass a layered noise recipe and/or biome rules, a biome mix, or shape knobs (how drastic or level the land is).")
            .param(string("body", "Body to change (default: the one the player is on)."))
            .param(string("preset", "Preset name (see procgen_presets). Clears a custom recipe."))
            .param(any("terrain", "Terrain recipe {base, sea_level, layers: [{noise, wavelength, octaves, amplitude, ...}]}; null removes it."))
            .param(any("biome", "Biome rules; null removes them."))
            .param(int("seed", "Terrain seed.").min(0.0))
            .param(any("biomes", "Biomes from the library (list_biomes), placed by climate: \"all\", one name, a list of names, or weights such as {\"forest\": 3, \"tundra\": 1, \"hot_desert\": 1}. Biomes left out are replaced by the nearest one chosen. null returns to the single-biome rules. With `seed`, this makes a new planet in one call."))
            .param(any("climate", "The planet's own climate rules for placing biomes: {tilt, temperature, contrast, wetness}, each optional. tilt = axial tilt in degrees (0 to 90; the poles are the ends of the spin axis; more tilt means a weaker fall of temperature from equator to pole). temperature, contrast and wetness are factors from 0 to 2 where 1 is Earth-like. showcase_km (0.5 to 50) shrinks the climate to that scale so every chosen biome gets a fair share in flowing regions a few times that size (0 = off). home_forest: true keeps the temperate broadleaf forest round the spawn, the planet's own climate beyond (the default world's Terra). null returns to Earth-like rules."))
            .param(any("flora", "Dials for the size and density of plants and stones, saved with the body: a preset name (earth, jurassic, carboniferous, ice_age, miniature, overgrown) or {preset, tree_scale, tree_density, size_variance, undergrowth_scale, undergrowth_density, grass_height, rock_scale, rock_density, variation, species: {name: weight}, biomes: {biome: {same dials}}, fauna_scale}, each optional and 1 by default. Naming a preset starts again from it; other fields change only what they name; null removes the block. See list_biomes for ranges."))
            .param(any("shape", "Terrain shape knobs, saved with the body: a preset name (default, gentle, flat, dramatic, plateau, playable) or {preset, relief, ruggedness, mountain_height, valley_depth, flatness, cliffiness, max_slope, valley_width, biomes: {biome: {same knobs}}}, each optional. All are 1 by default (no change) except max_slope (degrees, 0 = off). relief = overall height range, ruggedness = hills and small features, flatness = share of near-level land, cliffiness 0 = walkable slopes everywhere and above 1 = terraces and mesas, max_slope = gameplay slope cap. Naming a preset starts again from it; other fields change only what they name; null removes the block. get_body shows shape_in_effect and walkability. See list_biomes or describe_engine for ranges."))
            .param(any("geology", GEOLOGY_HELP))
            .returns("the body, as get_body"),
        Tool::new("planet_report", "universe and procgen", "A simulated planet in numbers: share of land, continents, mountain ranges, the longest rivers with source and mouth, the biggest lakes, climate, each with [lat, lon]. With `map` it also draws the planet: the land, or one of the things that made it (plates, uplift, rain ...).")
            .param(string("body", "Body to report on (default: the one the player is on)."))
            .param(int("count", "How many continents, ranges, rivers and lakes to list (default 6).").range(1.0, 50.0))
            .param(string("map", "Also save a picture of the whole planet.").choices(crate::planet_tools::MAPS))
            .param(string("path", "Where to save that picture (default: screenshots/planet_<map>.png)."))
            .param(int("width", "Its width in pixels (default 2048; the height is half of it).").range(256.0, 4096.0))
            .returns("{body, seed, rules, land_share, highest, continents, ranges, rivers, lakes, climate, map?}"),
        Tool::new("find_places", "universe and procgen", "Find places of a kind on a simulated planet, the best first: a harbour for a port, a confluence or a river mouth for a town, a pass for a road, a plain for a farm. Use the result's lat and lon with teleport, screenshot, scatter or a body's spawn.")
            .param(string("kind", "What to look for.").choices(crate::planet_tools::PLACES).req())
            .param(string("body", "Body to search (default: the one the player is on)."))
            .param(int("count", "How many (default 5).").range(1.0, 100.0))
            .param(num("lat", "Search round this latitude (with lon).").range(-90.0, 90.0))
            .param(num("lon", "Search round this longitude.").range(-360.0, 360.0))
            .param(num("within_km", "How far round lat and lon, or round the player without them (default 100 with lat and lon, else the whole planet).").range(1.0, 1.0e6))
            .param(num("apart_km", "Least distance between two results (default 20).").range(0.0, 1.0e6))
            .param(arr("height", "[lowest, highest] metres above the sea."))
            .param(arr("temperature", "[lowest, highest], 0 polar to 1 equatorial (0.3 is about the edge of the taiga, 0.7 warm temperate)."))
            .param(arr("moisture", "[lowest, highest], 0 desert to 1 rainforest."))
            .returns("{body, kind, places: [{lat, lon, height_m, temperature, moisture, relief, river_width_m?, lake?, distance_km?}]}"),
        Tool::new("list_biomes", "universe and procgen", "The biome library: every Earth biome with its climate envelope, ground, grass and plant list. Use the names in set_terrain {biomes} or define_body {biomes}.")
            .returns("{biomes: [{name, aliases, about, placed_by, climate, ground, forest, conifer_share, vegetation: [{species, density}]}], flora: {usage, knobs, species, presets}, shape: {usage, knobs, presets}, usage}"),
        Tool::new("procgen_presets", "universe and procgen", "Terrain presets with their full recipes and biomes (good starting points for set_terrain), and the noise kinds, remaps and layer ops that recipes can use.")
            .param(num("radius", "Body radius the presets are scaled for (default: the current body).").range(1000.0, 1.0e8))
            .returns("{presets: {name: {terrain, biome}}, noise_kinds, remaps, ops, max_layers}"),
        Tool::new("sample_noise", "universe and procgen", "Evaluate one world-anchored noise function at local points, to preview a recipe layer or drive your own placement rules.")
            .param(string("noise", "Kind of noise (default fbm).").choices(&["fbm", "erosion", "ridged", "craters"]))
            .param(num("wavelength", "Size of the largest features in metres (default 100).").range(0.01, 1.0e8))
            .param(int("octaves", "Detail levels, 1-12 (default 4).").range(1.0, 12.0))
            .param(int("seed", "Noise seed (default 1).").min(0.0))
            .param(arr("points", "List of [x,z] local points.").req())
            .param(string("body", "Body whose surface is sampled (default: the one the player is on)."))
            .returns("[number] (-1..1 for fbm)"),
        Tool::new("scatter", "universe and procgen", "Place many copies of a mesh by rule (slope, height, forest density, spacing, clumping noise). Without a mesh, or with dry_run, it only returns the points.")
            .param(string("mesh", "Mesh to spawn at each point. Leave out to only get the points."))
            .param(int("count", "How many to place (default 10).").range(1.0, 5000.0))
            .param(num("x", "Centre X (default: the player)."))
            .param(num("z", "Centre Z (default: the player)."))
            .param(num("lat", "Centre latitude in degrees, instead of x/z.").range(-90.0, 90.0))
            .param(num("lon", "Centre longitude in degrees.").range(-360.0, 360.0))
            .param(num("radius", "Radius of the area in metres (default 100).").range(0.1, 1.0e6))
            .param(obj("rule", "{min_height, max_height, max_slope_deg, min_forest, max_forest, spacing, allow_water, noise_wavelength, noise_threshold, scale: [min,max], align: up|normal, random_yaw}"))
            .param(int("seed", "Placement seed (default 1).").min(0.0))
            .param(num("height", "Metres above the ground for each item (default 0).").range(-1000.0, 10_000.0))
            .param(obj("entity", "Template of entity fields (color, scale, script, tags...) for every item."))
            .param(boolean("dry_run", "Only return the points."))
            .param(string("body", "Body to scatter on (default: the one the player is on)."))
            .returns("{placed, requested, spawned, points: [{x, z, height, yaw, scale, id?}]}"),
        // ------------------------------------------------------------ architect
        Tool::new("architect_options", "architect", "Start here to build places. Every choice the architect rules offer: eras (prehistoric to far future), regions, wealth levels, settlement kinds, road alignments, building types by category, rooms and furniture, with what each knob does.")
            .returns("{eras, regions, wealth, settlements, road_patterns, road_alignments, buildings_by_category, rooms, furniture, knobs, how_to}")
            .run(ar::architect_options),
        Tool::new("describe_rules", "architect", "The resolved rule set for a place (era + region + wealth + settlement + your overrides): site rules, roads and their curves and grades, layout, walls, services, population, housing by wealth tier, civic buildings and landmarks with their population thresholds, interior codes (doors, stairs, corridors, light). Pass section to see one part in full (buildings, rooms, furniture, interior, roads...). Every field shown can be overridden with 'rules'.")
            .params(place_params())
            .param(string("section", "One section in full, for example interior, roads, buildings, rooms, furniture, civic, landmarks, housing, tiers."))
            .returns("{interpreted, rules}")
            .run(ar::describe_rules),
        Tool::new("technology", "architect", "What a time period can build: give a year, an era or a technology level (0 stone age to 10 spaceflight) and get the other two, what exists by then (paved roads, sailing ships, railways, airfields, container ports, vertiports...) and what does not yet. Without parameters: the world's own period. With set: true it moves the world's sliders (settings world_year and technology), which every planning tool follows when a call names no period of its own.")
            .param(num("year", "Calendar year, negative = BCE.").range(-10000.0, 3000.0))
            .param(string("era", "prehistoric, ancient, medieval, early_modern, industrial, modern, near_future, far_future."))
            .param(num("technology", "Technology level; with a year or era it makes a world ahead of or behind its time.").range(0.0, 10.0))
            .param(boolean("set", "Make this the world's period."))
            .returns("{year, era, technology, usual_for_year, age, can_build: [{id, label, technology, usual_from_year}], not_yet, world}")
            .run(ar::technology),
        Tool::new("make_names", "architect", "Made-up names that fit a time and a place: airlines, shipping lines, factories, shops of every trade, pubs, hotels, banks, ships, towns, newspapers, product brands. Each comes with its trade, a short code and three colours, and the same seed always gives the same name. Signs in the world use the same names; change them with the lore tool. Without kind: the list of kinds (any other word works too).")
            .params(place_params())
            .param(string("kind", "What is named: airline, shipping_line, steelworks, bakery, pub, hotel, ship, town..."))
            .param(int("count", "How many different ones (default 5).").range(1.0, 200.0))
            .param(int("seed", "Variation seed (default 1).").min(0.0))
            .param(string("town", "The town they belong to (some names use it)."))
            .returns("{kind, year, region, rules_of, names: [{name, trade, code, colors, lore}]}")
            .run(ar::make_names),
        Tool::new("lore", "architect", "The world's own names. Whatever is in the lore book wins over made-up names, on every desk, ship and aircraft planned from then on and on the signs of towns that stand already, and it is saved with the scene. kinds: names for a kind of company, e.g. {airline: [{name: \"Skylark Air\", code: \"SK\", colors: [\"#12315c\", \"#ffffff\", \"#d8412f\"]}, \"Meridian\"]}. sites: the name of one building or site by its id, <plan>/<building id> as in get_plan, e.g. {\"Dorn/12\": \"The Gilded Eel\"}. words: words to build names from, e.g. {family: [\"Holt\", \"Varga\"], place: [\"Dunmere\"], coined: [\"Zentra\"]}. Entries are merged; null removes one; clear empties the book. Without parameters: the book as it is.")
            .param(obj("kinds", "{<kind>: [name or {name, trade?, code?, colors?: [main, second, accent]}]}"))
            .param(obj("sites", "{<site or building id>: name or {name, ...}}"))
            .param(obj("words", "{family | given | place | coined | geo | adj | beast | thing: [words]}"))
            .param(boolean("clear", "Empty the book first."))
            .returns("{lore, signs_changed: towns whose signs were hung anew}")
            .run(ar::lore),
        Tool::new("plan_settlement", "architect", "Plan a whole place by rule and optionally build it: site, roads over the land, squares, walls and gates, civic buildings and landmarks sized to the population, plots, homes by wealth tier, wells, lights, bus stops, hydrants, fields. Describe it in words and/or set the knobs. Every plan is validated; anything that breaks a rule is dropped before you see it. Kept by name for validate_plan, get_plan and clear_settlement.")
            .params(place_params())
            .param(string("town", "The town's name, used on the signs of its public buildings (default: made up from the seed). Name single buildings with the lore tool: sites {\"<plan name>/<building id>\": \"Holt Memorial Hospital\"}."))
            .param(num("x", "Centre X (default: the player)."))
            .param(num("z", "Centre Z (default: the player)."))
            .param(int("population", "People (default from the settlement kind, or a number in describe).").range(1.0, 5.0e7))
            .param(int("seed", "Variation seed (default 1). Same seed and knobs give the same place.").min(0.0))
            .param(boolean("find_site", "Move to the best nearby site for this kind of place (water, flat, high ground). Default true."))
            .param(int("max_buildings", "Most buildings to plan (default 1200). Big cities are planned as their core.").range(1.0, 20000.0))
            .param(boolean("essentials_only", "Leave out fields and street furniture."))
            .param(string("name", "Name to keep the plan under (default 'settlement'). Planning again with the same name replaces it."))
            .param(boolean("build", "Spawn it in the world as simple shapes (roads, buildings with roofs, walls, wells, lights, fields)."))
            .param(boolean("clear_vegetation", "When building: clear the forest from the built-up area and the fields, and fell the trees along roads and on outlying sites (default true). clear_settlement puts them back."))
            .param(boolean("sites", "Give a town that is big enough its airport, see plan_site (default true)."))
            .param(boolean("field_planes", "When building: also lay each field as a flat coloured plane, a diagram look (default false: fields are left as open cleared ground)."))
            .param(boolean("nav", "Also return the plan in the navigation format (roads, buildings with doors, places) and pass it to nav_add when the engine has it, so NPCs can route through the place."))
            .param(int("max_entities", "Most entities to spawn when building (default: up to the world's limit of 262144).").range(1.0, 262144.0))
            .param(string("detail", "summary (default) or full (the whole plan: every road point, plot and building).").choices(&["summary", "full"]))
            .returns("{name, label, rules, centre, radius_m, population, buildings_by_type, civic_and_landmarks, roads, features, notes, validation, airport?, built?}")
            .run(ar::plan_settlement),
        Tool::new("plan_building", "architect", "Plan one building's interior to the era's codes: rooms sized by use, corridors, doors sized by kind, stairs with landings, handrails and guards, windows by glazing ratio, washrooms by fixture ratio, lights by lux, furniture with clearances so every door and item can be reached. Optionally build it as walls, floors, stairs and furniture on levelled ground.")
            .params(place_params())
            .param(string("building", "Building type id (architect_options buildings_by_category).").req())
            .param(num("width", "Footprint width in metres (default: sized from the programme).").range(2.0, 500.0))
            .param(num("depth", "Footprint depth in metres.").range(2.0, 500.0))
            .param(int("floors", "Storeys (default from the building type).").range(1.0, 200.0))
            .param(string("tier", "Wealth tier of the household: poor, working, middle, affluent, elite (default: the wealth knob)."))
            .param(string("trade", "What the shop on the ground floor deals in, such as bakery, bookshop, barber or cookshop (default: picked by era, wealth and seed; a wrong name lists the trades of the era)."))
            .param(int("seed", "Variation seed (default 1).").min(0.0))
            .param(boolean("build", "Draw it in the world (no roof unless roof is true, so you can look in)."))
            .param(num("x", "Centre X when building (default: in front of the player)."))
            .param(num("z", "Centre Z when building."))
            .param(num("yaw", "Heading in degrees; the front faces yaw + 180 (default 0: front faces north).").range(-360.0, 360.0))
            .param(boolean("roof", "Put a flat roof on when building."))
            .param(boolean("nav", "With build: also return the placed interior in the navigation format (rooms, doors, stairs per floor) and pass it to nav_add when the engine has it."))
            .param(string("name", "Tag suffix for the spawned entities (default 'building')."))
            .param(string("title", "Public buildings (police_station, hospital, school, library, courthouse, prison, water_treatment, stadium...): the name on the signs, for example 'Holt Memorial Library'. Default: made up to fit the period and region, or taken from the lore book (kinds.<building>, sites.<name>)."))
            .param(string("town", "Town the made-up name belongs to."))
            .param(boolean("clear", "With build: level the ground under the building and clear it of plants. Default true; false leaves the land as it is and sets the floor above its highest point."))
            .param(boolean("stream_interior", "With build: the rooms, inner walls, furniture, lights and stairs get interior = name, so world streaming keeps them live only within interior_radius (80 m) of the building; the exterior walls and roof stream with the surface. Default true."))
            .param(int("max_entities", "Most entities to spawn (default 3000).").range(1.0, 262144.0))
            .param(string("detail", "summary (default) or full (every room, door, window, stair flight, railing and item).").choices(&["summary", "full"]))
            .returns("{building, name, departments: {<part>: {zone: public | staff | secure, rooms}}, width, depth, floors, levels, stairs, validation, built?}")
            .run(ar::plan_building),
        Tool::new("plan_road", "architect", "Route one road over the land by the era and region's rules: straight Roman roads, contour-hugging lanes, mountain switchbacks, highways that cut and bridge. Returns its length, grades, bends (with advisory speeds where tighter than the design radius), cuts, fills, bridges and tunnels.")
            .params(place_params())
            .param(arr("from", "[x, z] start (default: the player)."))
            .param(arr("to", "[x, z] end.").req())
            .param(string("class", "Road class (default: the arterial class): see describe_rules section roads."))
            .param(string("alignment", "Override the class's alignment: roman, contour, track, footpath, town_street, mountain, highway, section_line, boulevard, suburban."))
            .param(int("seed", "Variation seed (default 1).").min(0.0))
            .param(boolean("build", "Draw it in the world."))
            .param(string("name", "Tag suffix (default 'road')."))
            .param(int("max_entities", "Most entities to spawn (default 2000).").range(1.0, 262144.0))
            .param(string("detail", "summary (default) or full (every centreline point).").choices(&["summary", "full"]))
            .returns("{class, alignment, length_m, steepest_pct, structures, bends, built?}")
            .run(ar::plan_road),
        Tool::new("plan_highways", "architect", "Join towns, cities, ports and other places by a whole network of roads, and build it: main roads as big as the traffic between the places calls for (a farm track up to a motorway with interchanges, slip roads and overpasses), other ways beside them (the winding road over the hill, lanes, a survey grid), junctions, bridges and cuttings, banked bends with no bend tighter than the road's speed allows, guardrails where the drop or the bend calls for them, signs, poles, hedges and surfaces from new asphalt and concrete slabs to gravel, dirt and Roman paving, worn by age. Everything follows from the places, their era and region and the land; ask for anything different in 'describe' or the other knobs. With build, traffic and navigation can use it at once. See docs/HIGHWAYS.md.")
            .param(string("describe", "What is wanted, in words, e.g. 'old winding mountain roads for racing, gravel lanes' or 'new concrete motorways'. The other knobs win over it."))
            .param(arr("places", "What to join: names of plans, or [x, z], or {pos: [x, z], population?, radius_m?, name?}. Default: every settlement, city and site that is planned."))
            .param(string("era", "prehistoric, ancient, medieval, early_modern, industrial, modern, near_future, far_future (default: the places' own)."))
            .param(num("year", "Calendar year, negative = BCE (default: the setting world_year where it fits). Picks the era when none is given.").range(-10000.0, 3000.0))
            .param(num("technology", "Technology level, 0 stone age to 10 spaceflight (default: usual for the year). No asphalt before 6.2 and no motorways before 6.8.").range(0.0, 10.0))
            .param(string("region", "western_europe, mediterranean, middle_east, east_asia, south_asia, sub_saharan_africa, north_america, latin_america (default: the places' own)."))
            .param(string("wealth", "poor, working, middle, affluent, elite: how well the roads are kept."))
            .param(string("kind", "Build every main road as this kind instead of by its traffic: motorway, expressway, highway, secondary, scenic, county, byroad, gravel, dirt, turnpike, chaussee, via (Roman), cart_road, guideway..."))
            .param(string("style", "mixed (default: as the land and region suggest), winding (roads for the drive), grid (survey lines) or direct.").choices(&["mixed", "winding", "grid", "direct"]))
            .param(int("ways", "Different ways between two joined places (default: by era and traffic).").range(1.0, 4.0))
            .param(string("surface", "One surface for all.").choices(&["asphalt", "concrete", "gravel", "dirt", "cobbles", "setts", "stone_paving"]))
            .param(num("wear", "How aged the surfaces are: 0 new, 0.5 cracked and patched, 1 broken up (default: by wealth and region).").range(0.0, 1.0))
            .param(num("guardrails", "Share of the places that need a barrier that have one (default 1, less where roads are poor).").range(0.0, 1.0))
            .param(boolean("lanes", "Also the small lanes that serve the land between (default true)."))
            .param(num("max_km", "Stop laying roads after this many km (default 200).").range(1.0, 1000.0))
            .param(boolean("left_hand", "Traffic keeps left (default: as the region does)."))
            .param(int("seed", "Variation seed (default 1).").min(0.0))
            .param(string("name", "Name to keep it under (default 'highways'). Planning again with the same name replaces it."))
            .param(boolean("build", "Build it in the world."))
            .param(boolean("traffic", "With build: also make the lane network and navigation over the towns and these roads (road_network_build; default true)."))
            .param(int("max_entities", "Most entities to spawn (default 120000).").range(100.0, 262144.0))
            .param(obj("rules", "Overrides merged over rules/architect/highways.json as resolved, e.g. {\"network\": {\"beta\": 0.8}, \"kinds\": {\"scenic\": {\"hairpin_m\": 9}}}."))
            .param(string("detail", "summary (default) or full (every road with its centreline, banking and bridges).").choices(&["summary", "full"]))
            .returns("{name, network: {length_km, kinds, links, interchanges, bridges, bends_under_40_m, steepest_pct, notes}, built?: {entities, terrain_edits}, lanes?}")
            .run(crate::architect::highways::agent::plan_highways),
        Tool::new("plan_world", "architect", "Plan a whole planet's cities and the roads between them, on the body the player is on: cities on low, level, watered land that people can live on, few big ones and many smaller, and between neighbours the easiest way over the land, with ferries where there is only sea. Seconds for any planet; nothing is built. World maps (make_map kind world or globe) show it, and build_world_area builds any part of it. Kept with the scene.")
            .params(place_params().into_iter().filter(|p| p.name != "settlement").collect())
            .param(int("cities", "How many cities (default: by the area of land).").range(2.0, 400.0))
            .param(num("largest_city", "People in the biggest (default: by era).").range(100.0, 5.0e7))
            .param(int("seed", "Variation seed (default 1).").min(0.0))
            .param(boolean("map", "Also draw the world map."))
            .param(boolean("clear", "Forget the plan instead."))
            .returns("{body, plan, cities: [{name, lat, lon, population, coast, distance_km}], roads: [{from, to, kind, km, vehicles_per_day}], road_km, ferries, map?}")
            .run(crate::architect::highways::globe::plan_world),
        Tool::new("build_world_area", "architect", "Build the inhabited land round a spot in one call: the planned city there if there is one (plan_world), the towns and villages between, each a full settlement, and the whole network of highways, winding roads, lanes and bridges that joins them, with the planet's main roads running on past the edge. The same spot always gives the same towns. What is already built is kept and joined. Several towns take a minute or more.")
            .param(string("city", "Round this city of the plan."))
            .param(num("x", "Middle X (default: the player)."))
            .param(num("z", "Middle Z (default: the player)."))
            .param(num("radius_km", "How far out (default 8).").range(1.0, 25.0))
            .param(int("max_places", "Most towns and villages (default 7).").range(1.0, 40.0))
            .param(num("max_population", "Build no place larger than this many people (default 4000).").range(40.0, 100000.0))
            .param(string("describe", "What is wanted, in words (as for plan_settlement and plan_highways)."))
            .param(string("era", "Default: the world plan's, else modern."))
            .param(num("year", "Calendar year, negative = BCE (default: the setting world_year where it fits). Picks the era when none is given.").range(-10000.0, 3000.0))
            .param(num("technology", "Technology level, 0 stone age to 10 spaceflight (default: usual for the year). No asphalt before 6.2 and no motorways before 6.8.").range(0.0, 10.0))
            .param(string("region", "Default: the world plan's."))
            .param(string("wealth", "poor, working, middle, affluent, elite."))
            .param(string("style", "Roads: mixed, winding, grid or direct.").choices(&["mixed", "winding", "grid", "direct"]))
            .param(string("kind", "Build every main road as this kind."))
            .param(string("surface", "One road surface for all.").choices(&["asphalt", "concrete", "gravel", "dirt", "cobbles", "setts", "stone_paving"]))
            .param(num("wear", "How aged the roads are, 0 to 1.").range(0.0, 1.0))
            .param(int("ways", "Different ways between two joined places.").range(1.0, 4.0))
            .param(num("max_km", "Stop laying roads after this many km (default 200).").range(1.0, 1000.0))
            .param(string("name", "Name of the road network (default 'highways')."))
            .param(int("seed", "Seed of the world plan, when there is none yet.").min(0.0))
            .param(boolean("build", "Build it (default true); false only plans it."))
            .returns("{area, places, joined, roads}")
            .run(crate::architect::highways::globe::build_world_area),
        Tool::new("get_highways", "architect", "The roads of a highway network: name, kind, surface, wear, traffic, length, steepest grade and tightest bend of each, and what its ends join. 'near' gives the nearest ones with the spot and heading to put a car at; 'road' gives one in full.")
            .param(string("name", "Its name (default 'highways')."))
            .param(arr("near", "[x, z]: the eight nearest roads, nearest first."))
            .param(string("kind", "Only this kind."))
            .param(string("between", "Only roads that serve this place."))
            .param(int("road", "One road by id, with its centreline, banking, bridges and crossings.").min(0.0))
            .returns("{places, length_km, interchanges, notes, roads: [...]} | road")
            .run(crate::architect::highways::agent::get_highways),
        Tool::new("plan_railways", "architect", "Join towns by a railway, and build it: a double track with easy grades and wide bends that goes over the roads and rivers on bridges, a station at the edge of every town with platforms, building, footbridge, forecourt and a road to town, and trains of the period (steam engine and wooden carriages, steel railcars, or modern electric units) that run between them by timetable, stop at the platforms and go on. Trains near the player are entities tagged 'railway_train'; the rest exist in the timetable alone. Highways planned later take the railway up and lay it again over them. Needs towns of the age of steam or later. See docs/RAILWAYS.md.")
            .param(arr("places", "Names of the towns and cities to call at (default: the biggest within max_km that are of the age of steam or later, up to 10). The order is worked out."))
            .param(string("describe", "Era and region in words, as for plan_settlement."))
            .param(string("era", "industrial, modern, near_future, far_future (default: the towns' own)."))
            .param(num("year", "Calendar year (default: the setting world_year where it fits).").range(-10000.0, 3000.0))
            .param(num("technology", "Technology level, 0 to 10 (default: usual for the year). Railways come at 5.").range(0.0, 10.0))
            .param(string("region", "As for plan_settlement (default: the towns' own)."))
            .param(num("speed_kmh", "Top speed of the trains (default by technology: 70 to 160).").range(20.0, 400.0))
            .param(int("trains", "How many trains run (default: by the length of the line and its people; never closer than the timetable allows).").range(1.0, 40.0))
            .param(boolean("left_hand", "Trains keep to the left-hand track (default: as the region drives)."))
            .param(num("max_km", "Without places: how far from the player a town may lie (default 40).").range(1.0, 200.0))
            .param(boolean("lanes", "With build: make the lane network anew, for the stations' roads (default true)."))
            .param(int("seed", "Variation seed (default 1).").min(0.0))
            .param(obj("names", "What the stations are called, by town: {coal_town: \"Millbrook\"} (default: after the towns)."))
            .param(string("name", "Name to keep it under (default 'railways'). Planning again with the same name replaces it; clear_settlement removes it."))
            .param(boolean("build", "Build it in the world."))
            .returns("{name, company, length_km, speed_kmh, trains, round_trip_min, bridges, stations: [{town, name, site, pos, km}], notes, built?}")
            .run(crate::architect::railways::agent::plan_railways),
        Tool::new("get_railways", "architect", "The railways of the world: company, length, stations, and every train with its place, speed, the station it stands at or goes to next and the seconds until it leaves or arrives.")
            .param(string("name", "Only this railway."))
            .param(string("detail", "summary (default) or full (also the centreline).").choices(&["summary", "full"]))
            .returns("{railways: {name: {company, length_km, stations}}, trains: [{railway, train, pos, speed_kmh, standing_at, next, leaves_in_s | arrives_in_s, entities}]}")
            .run(crate::architect::railways::agent::get_railways),
        Tool::new("ride_train", "architect", "Put the player on a train, or off it. board: into the nearest train (or the one named), whether it stands or runs; sit: on the nearest seat on the side the player looks to, for the view; stand; leave: onto the platform, while it stands at one; state: which train, its speed, the next stop and when. Aboard, set_input walks the player along the aisle through the carriages. A player boards by walking up to a train at a platform and pressing interact. Events train_boarded, train_left.")
            .param(string("action", "What to do; state (default) only looks.").choices(&["state", "board", "leave", "sit", "stand"]))
            .param(string("railway", "The railway (default: any)."))
            .param(int("train", "The train's number in get_railways (default: the nearest)."))
            .returns("{aboard: null | {railway, train, sitting, along_train_m, speed_kmh, standing_at, next, leaves_in_s | arrives_in_s}}")
            .run(crate::architect::railways::riding::ride_train),
        Tool::new("validate_plan", "architect", "Check a stored settlement plan against its rules again: buildings clear of roads, walls and each other, on buildable ground above floods, near a road; road grades, water crossings and bend signs; water within walking distance. With interiors: N, also plans and checks the floor plans of its first N buildings.")
            .param(string("name", "Plan name (default 'settlement')."))
            .param(int("interiors", "Also check the floor plans of this many buildings.").range(0.0, 2000.0))
            .returns("{ok, errors, warnings, checked, interiors?}")
            .run(ar::validate_plan),
        Tool::new("get_plan", "architect", "A stored settlement plan in full (or one building of it). Without a name: the list of stored plans.")
            .param(string("name", "Plan name."))
            .param(int("building", "Only this building (its id in the plan).").min(0.0))
            .returns("plan | {plans}")
            .run(ar::get_plan),
        Tool::new("clear_settlement", "architect", "Forget a stored plan and delete the entities it spawned.")
            .param(string("name", "Plan name (default 'settlement')."))
            .returns("{name, removed_entities}")
            .run(ar::clear_settlement),
        Tool::new("plan_city", "architect", "Plan a city of interconnected districts, each with its own identity, and optionally build it: a downtown financial core (office towers, plazas), residential neighbourhoods by wealth, an industrial estate (warehouses, factories, rail yards), a waterfront with a marina where water is near, a shopping district, parks and sports grounds, construction sites (fenced lot, tower crane, scaffolding), a rural fringe with farms and an airport (runway, terminal, hangars). Districts are laid out round the centre without overlapping, avoiding water (the waterfront seeks it), joined by arterial roads and highways, and named on maps and the minimap. Every building records its district and its jobs. Each district is kept as the plan '<city>/<district>' (get_plan, validate_plan); clear_city removes it all. A town that stands where the heart of the city goes makes way for it (undo brings it back); older towns further out stay and become quarters joined to its main roads. 'clashes' lists any building or kerb left on a road.")
            .params(place_params())
            .param(string("town", "The town's name, used on the signs of its public buildings (default: made up from the seed). Name single buildings with the lore tool: sites {\"<plan name>/<building id>\": \"Holt Memorial Hospital\"}."))
            .param(arr("districts", "[{kind, wealth?, population?, name?}] or kind names. Kinds: downtown, residential, industrial, waterfront, shopping, parks, rural, construction, airport, port. Default: the kinds named in describe, else a full city (three residential districts: affluent, middle, working; a waterfront and a port only when water is near)."))
            .param(num("x", "Centre X (default: the player)."))
            .param(num("z", "Centre Z (default: the player)."))
            .param(int("population", "Total people; scales the districts' default sizes (districts given a population keep it).").range(1.0, 5.0e7))
            .param(int("seed", "Variation seed (default 1). Same seed and knobs give the same city.").min(0.0))
            .param(int("max_buildings", "Most buildings in any one district (default 1500); a bigger district is planned as its core.").range(10.0, 20000.0))
            .param(boolean("airport", "Include an airport in the default set (default true; never before the industrial era)."))
            .param(boolean("sites", "Give the city a real airport, port and industrial zone, each planned as a site of its own where it belongs, see plan_site (default true). False: plain districts."))
            .param(boolean("essentials_only", "Leave out street furniture (fields stay on the rural fringe)."))
            .param(string("name", "Name to keep the city under (default 'city'). Planning again with the same name replaces it."))
            .param(boolean("build", "Spawn it in the world."))
            .param(boolean("clear_vegetation", "When building: clear the forest from the districts and fell trees along the roads (default true)."))
            .param(boolean("field_planes", "When building: draw fields as flat coloured planes."))
            .param(boolean("nav", "Also pass every road, building and place to navigation (district names are always sent when building)."))
            .param(boolean("lanes", "When building: also lay the lane network over the city (lanes, signals, crossings, streets on the minimap; default true). Where a highway network was near, it is laid again round the city and brings the lanes."))
            .param(int("max_entities", "Most entities to spawn when building (the engine draws the nearest 16384).").range(1.0, 16384.0))
            .returns("{name, label, centre, districts: [{name, kind, wealth, centre, radius_m, population, buildings, homes, workplaces, jobs, entities?, plan}], arterials, totals, plans, sites, sites_left_out, notes, built?, roads?, clashes?}")
            .run(ar::plan_city),
        Tool::new("clear_city", "architect", "Forget a stored city and delete everything it built: its districts, arterial roads, clearings and felled trees.")
            .param(string("name", "City name (default 'city')."))
            .returns("{name, removed_plans, removed_entities}")
            .run(ar::clear_city),
        Tool::new("city_lod", "architect", "Building distance tiers for every built settlement and city. Beyond cluster_m each 200 m block is drawn as one merged proxy; facade_m..cluster_m the exterior kit meshes; near_m..facade_m the same with window interiors (rooms behind the glass, lamps at night); within near_m of a door the furnished interior is spawned (nearest first, at most max_interiors); within enter_m of the door the shell opens so the player walks in. Pass any setting to change it; returns the settings and what is loaded now.")
            .param(num("near_m", "Interiors within this distance of a front door (default 100).").range(0.0, 2000.0))
            .param(num("facade_m", "Detailed facades within this distance (default 500).").range(0.0, 20000.0))
            .param(num("cluster_m", "Blocks beyond this distance become merged proxies (default 2000).").range(0.0, 100000.0))
            .param(num("enter_m", "The shell opens within this distance of the door, or inside the footprint (default 6).").range(0.0, 50.0))
            .param(int("max_interiors", "Most interiors loaded at once (default 3).").range(0.0, 16.0))
            .param(boolean("enabled", "Turn the tiers off (everything drawn as built, no interiors) or on."))
            .returns("{settings, changed, loaded: {blocks_by_tier, clustered_blocks, proxies, interiors, shells_open, entities}}")
            .run(crate::architect::lod::city_lod),
        // ------------------------------------------------------------ scenes
        Tool::new("save_scene", "scenes", "Save settings, terrain edits, entities, scripts and the player to a .json file.").param(string("path", "File path ending in .json.").req()).returns("{path}"),
        Tool::new("load_scene", "scenes", "Load a scene from a .json file, or from an inline scene object. A scene with a `universe` replaces the whole world: whatever it does not list is gone (settings stay). Without one, only the sections it has are replaced.").param(string("path", "File path.")).param(obj("scene", "Scene object, instead of a path.")).returns("{entities, warnings}"),
        Tool::new("get_scene", "scenes", "The whole scene as JSON (the same data save_scene writes).").returns("{engine, version, settings, terrain_edits, entities, scripts, player}"),
        Tool::new("scene_snapshot", "scenes", "Remember the current scene in memory under a name, to compare against later with scene_diff.")
            .param(string("name", "Snapshot name (default 'default')."))
            .returns("{name, entities, snapshots: [names]}")
            .run(a::scene_snapshot),
        Tool::new("scene_diff", "scenes", "What changed between two scenes: entities added, removed and changed (field by field), settings, terrain edits, scripts and the player. Each side is 'current', a snapshot name or a .json file path.")
            .param(string("from", "Older side (default: the snapshot 'default')."))
            .param(string("to", "Newer side (default 'current')."))
            .returns("{identical, entities: {added, removed, changed}, settings, terrain_edits, scripts, player}")
            .run(a::scene_diff),
    ];
    v.extend(crate::architect::site_tools::tools(place_params()));
    v.extend(crate::navmap_api::tools());
    v.extend(crate::population::tools());
    v.extend(crate::destruction::tools());
    v.extend(crate::breakables::tools());
    v.extend(crate::vehicle::world::tools());
    v.extend(crate::roadnet::tools::tools());
    v.extend(crate::traffic::tools::tools());
    v.extend(crate::savegame::tools());
    v.extend(crate::input::tools());
    v.extend(crate::audio::tools());
    v.extend(crate::package::tools());
    v.extend(crate::game_ui::tools());
    v.extend(crate::rumble::tools());
    v.extend(crate::anim::tools());
    v.extend(crate::animgraph::tools());
    v.extend(crate::ik::tools());
    v.extend(crate::ragdoll::tools());
    v.extend(crate::interact::tools());
    v.extend(crate::retarget::tools());
    v.extend(crate::particles::tools());
    v.extend(crate::lights::tools());
    v.extend(crate::gameplay_api::tools());
    v.extend(crate::editor::tools());
    v.extend(crate::sceneedit::tools());
    v.extend(crate::placement::tools());
    v.extend(crate::validate::tools());
    v.extend(crate::builds::tools());
    v.extend(crate::assets::tools());
    v.extend(crate::studio::tools());
    v.extend(crate::cinematic::tools::tools());
    v.extend(crate::world::tools());
    v.extend(crate::character::tools());
    v.extend(crate::charstudio::tools());
    v.extend(crate::cloth::tools());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_documented() {
        let mut seen = std::collections::HashSet::new();
        for t in registry() {
            assert!(seen.insert(t.name), "duplicate tool name {}", t.name);
            if !t.alias.is_empty() {
                assert!(seen.insert(t.alias), "duplicate alias {}", t.alias);
            }
            assert!(t.doc.len() > 15, "{} needs a description", t.name);
            assert!(t.name.chars().all(|c| c.is_ascii_lowercase() || c == '_'), "{}", t.name);
            let mut ps = std::collections::HashSet::new();
            for p in &t.params {
                assert!(ps.insert(p.name), "{}: duplicate parameter {}", t.name, p.name);
                assert!(!p.doc.is_empty(), "{}.{} needs a description", t.name, p.name);
                assert!(p.min <= p.max);
            }
        }
        assert!(registry().len() >= 40);
    }

    #[test]
    fn schemas_are_valid_json_schema_objects() {
        for t in registry() {
            let s = t.input_schema();
            assert_eq!(s["type"], "object", "{}", t.name);
            assert!(s["properties"].is_object());
            for r in s["required"].as_array().unwrap() {
                assert!(s["properties"].get(r.as_str().unwrap()).is_some(), "{}: required {} not in properties", t.name, r);
            }
            for (k, p) in s["properties"].as_object().unwrap() {
                assert!(p["description"].as_str().is_some_and(|d| !d.is_empty()), "{}.{k}", t.name);
            }
        }
        let tools = mcp_tools();
        assert_eq!(tools.as_array().unwrap().len(), registry().len());
        assert!(tools[0]["inputSchema"].is_object() && tools[0]["description"].is_string());
    }

    #[test]
    fn find_accepts_name_and_alias() {
        assert_eq!(find("describe").unwrap().name, "describe_engine");
        assert_eq!(find("describe_engine").unwrap().core_method(), "describe");
        assert_eq!(find("spawn").unwrap().name, "spawn_entity");
        assert!(find("nope").is_none());
        let e = unknown("spwan_entity");
        assert_eq!(e.code, -32601);
        assert!(e.message.contains("Did you mean 'spawn_entity'"), "{}", e.message);
    }

    #[test]
    fn validation_catches_bad_arguments() {
        let v = |tool: &str, p: Value| find(tool).unwrap().validate(&p);
        // good
        v("edit_terrain", json!({"kind": "flatten", "x": 1, "z": 2.5, "radius": 30})).unwrap();
        v("get_state", json!({})).unwrap();
        v("get_state", Value::Null).unwrap();
        v("set_settings", json!({"preset": "ultra", "tree_distance": 100})).unwrap();
        v("spawn_entity", json!({"mesh": "cube", "position": [1, 2, 3], "data": {"hp": 3}, "tags": ["a"]})).unwrap();
        v("wait", json!({"seconds": 0.5})).unwrap();
        // missing required
        let e = v("edit_terrain", json!({"x": 1, "z": 2})).unwrap_err();
        assert!(e.contains("missing required parameter 'kind'") && e.contains("Usage:"), "{e}");
        // wrong types
        assert!(v("edit_terrain", json!({"kind": "flatten", "x": "1", "z": 2})).unwrap_err().contains("'x' must be a number"));
        assert!(v("spawn_entity", json!({"mesh": 5})).unwrap_err().contains("'mesh' must be a string"));
        assert!(v("spawn_entity", json!({"mesh": "cube", "position": [1, 2]})).unwrap_err().contains("array of 3 numbers"));
        assert!(v("spawn_entity", json!({"mesh": "cube", "position": [1, "a", 2]})).unwrap_err().contains("array of 3 numbers"));
        assert!(v("get_entity", json!({"id": 1.5})).unwrap_err().contains("whole number"));
        assert!(v("get_entity", json!({"id": -1})).unwrap_err().contains("at least 0"));
        assert!(v("screenshot", json!({"hud": "yes"})).unwrap_err().contains("true or false"));
        // enums and ranges
        assert!(v("edit_terrain", json!({"kind": "dig", "x": 1, "z": 2})).unwrap_err().contains("flatten | raise | clear"));
        assert!(v("screenshot", json!({"width": 100000})).unwrap_err().contains("between 64 and 7680"));
        assert!(v("wait", json!({"seconds": -1})).unwrap_err().contains("between"));
        assert!(v("set_settings", json!({"preset": "max"})).is_err());
        // unknown parameter, with a hint
        let e = v("screenshot", json!({"widht": 640})).unwrap_err();
        assert!(e.contains("unknown parameter 'widht'") && e.contains("Did you mean 'width'"), "{e}");
        // params not an object
        assert!(v("command", json!("fly")).unwrap_err().contains("must be a JSON object"));
        assert!(v("command", json!([1])).is_err());
    }

    #[test]
    fn signature_and_markdown_cover_every_tool() {
        assert_eq!(find("delete_entity").unwrap().signature(), "delete_entity {id, children?} -> string");
        assert!(find("set_settings").unwrap().signature().starts_with("set_settings {preset?, physics?, weather?, ...}"));
        let md = markdown();
        for t in registry() {
            assert!(md.contains(&format!("### `{}`", t.name)), "{} missing from markdown", t.name);
        }
        let s = summary();
        let n: usize = s.as_object().unwrap().values().map(|v| v.as_array().unwrap().len()).sum();
        assert_eq!(n, registry().len());
    }

    /// Writes docs/tools-reference.md (the same text as `autbot tools --markdown`).
    #[test]
    #[ignore]
    fn regenerate_tools_reference() {
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/tools-reference.md"), markdown()).unwrap();
    }

    /// docs/tools-reference.md is generated; this fails when it is stale.
    /// Regenerate with: autbot tools --markdown > docs/tools-reference.md
    #[test]
    fn generated_reference_is_up_to_date() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/tools-reference.md");
        let on_disk = std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n");
        assert!(on_disk.trim() == markdown().trim(), "docs/tools-reference.md is stale. Run: autbot tools --markdown > docs/tools-reference.md");
    }
}
