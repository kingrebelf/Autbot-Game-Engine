//! Turning a BeamNG vehicle (its jbeam parts and a `.pc` configuration) into a `VehicleDef`.
//!
//! How BeamNG builds a vehicle, and so how this does:
//! 1. Every `.jbeam` file of the model (and of `vehicles/common`) holds parts by name. Each part fills a slot
//!    type (`slotType`) and may offer slots of its own (`slots`, or the newer `slots2`).
//! 2. A configuration (`.pc`) says which part goes in which slot; slots it leaves out take their default.
//!    Starting from the main part, that gives a tree of parts.
//! 3. Parts declare `variables` with defaults; the configuration can set them. Any value `"$name"` or
//!    `"$=expression"` is replaced.
//! 4. The tables (`nodes`, `beams`, `triangles`, `hydros`, `pressureWheels`, `flexbodies`...) of all parts are
//!    read in tree order. A row is a list matched to the table's header; an object between rows sets options
//!    for every row after it, and those options carry on into the next part's rows.
//! 5. Slot options such as `nodeOffset` move the nodes of the part in the slot (x away from the centre line).
//!
//! Parts a mod needs from the game itself (stock tyres, gearboxes) are found if a BeamNG installation is
//! mounted; otherwise this stands in for them (`substitutes` lists what was done).

use super::def::*;
use super::jbeam::{self, num, Vars};
use super::vfs::Vfs;
use glam::DVec3;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

pub struct Part {
    pub name: String,
    pub file: String,
    pub v: Value,
}

impl Part {
    fn slot_types(&self) -> Vec<String> {
        match &self.v["slotType"] {
            Value::String(s) => vec![s.clone()],
            Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
            _ => vec![],
        }
    }
}

/// All parts in the jbeam files under the given folders, by name.
pub fn load_parts(vfs: &Vfs, dirs: &[String], parts: &mut HashMap<String, Part>, errors: &mut Vec<String>) {
    for d in dirs {
        for f in vfs.list(d) {
            if f.ends_with(".jbeam") {
                load_file(vfs, &f, parts, errors);
            }
        }
    }
}

fn load_file(vfs: &Vfs, f: &str, parts: &mut HashMap<String, Part>, errors: &mut Vec<String>) {
    let text = match vfs.read_text(f) {
        Ok(t) => t,
        Err(e) => return errors.push(e),
    };
    match jbeam::parse(&text) {
        Ok(Value::Object(m)) => {
            for (k, v) in m {
                if v.is_object() && !parts.contains_key(&k) {
                    parts.insert(k.clone(), Part { name: k, file: f.to_string(), v });
                }
            }
        }
        Ok(_) => {}
        Err(e) => errors.push(format!("{f}: {e}")),
    }
}

/// The configurations of a model: `.pc` names (without extension).
pub fn configs(vfs: &Vfs, model: &str) -> Vec<String> {
    let mut v: Vec<String> = vfs
        .list(&format!("vehicles/{model}"))
        .into_iter()
        .filter(|f| f.ends_with(".pc") && f.matches('/').count() == 2)
        .map(|f| f.rsplit('/').next().unwrap().trim_end_matches(".pc").to_string())
        .collect();
    v.sort();
    v
}

#[derive(Clone, Default)]
pub struct Options {
    /// .pc name (as `configs` gives it), or None for the model's default
    pub config: Option<String>,
    /// slot -> part overrides on top of the configuration
    pub parts: HashMap<String, String>,
    pub vars: HashMap<String, f64>,
}

struct Placed {
    part: String,
    slot: String,
    offset: DVec3,
    has_offset: bool,
}

fn vec3(v: &Value) -> Option<DVec3> {
    Some(DVec3::new(num(&v["x"]).unwrap_or(0.0), num(&v["y"]).unwrap_or(0.0), num(&v["z"]).unwrap_or(0.0))).filter(|_| v.is_object())
}

/// The slots a part offers: (slot key the configuration uses, allowed types, default part, options).
fn slots_of(p: &Value) -> Vec<(String, Vec<String>, String, Value)> {
    let mut out = vec![];
    if let Some(rows) = p["slots"].as_array() {
        for (i, r) in rows.iter().enumerate() {
            let Some(a) = r.as_array() else { continue };
            if i == 0 && a.first().and_then(|x| x.as_str()) == Some("type") {
                continue;
            }
            let ty = a.first().and_then(|x| x.as_str()).unwrap_or("").to_string();
            let def = a.get(1).and_then(|x| x.as_str()).unwrap_or("").to_string();
            let opts = a.iter().skip(2).find(|x| x.is_object()).cloned().unwrap_or(Value::Null);
            if !ty.is_empty() {
                out.push((ty.clone(), vec![ty], def, opts));
            }
        }
    }
    if let Some(rows) = p["slots2"].as_array() {
        for (i, r) in rows.iter().enumerate() {
            let Some(a) = r.as_array() else { continue };
            if i == 0 && a.first().and_then(|x| x.as_str()) == Some("name") {
                continue;
            }
            let name = a.first().and_then(|x| x.as_str()).unwrap_or("").to_string();
            let allow: Vec<String> = match a.get(1) {
                Some(Value::Array(t)) => t.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
                Some(Value::String(s)) => vec![s.clone()],
                _ => vec![name.clone()],
            };
            let def = a.get(3).and_then(|x| x.as_str()).unwrap_or("").to_string();
            let opts = a.iter().skip(4).find(|x| x.is_object()).cloned().unwrap_or(Value::Null);
            if !name.is_empty() {
                out.push((name, allow, def, opts));
            }
        }
    }
    out
}

/// Read a table section: header row, option objects, rows. Options carry across calls through `state`.
fn table(rows: &Value, state: &mut Map<String, Value>, out: &mut Vec<Map<String, Value>>) {
    let Some(rows) = rows.as_array() else { return };
    let mut header: Vec<String> = vec![];
    for (i, r) in rows.iter().enumerate() {
        match r {
            Value::Object(o) => {
                for (k, v) in o {
                    // an empty string clears an option (BeamNG uses "" and false for that)
                    state.insert(k.clone(), v.clone());
                }
            }
            Value::Array(a) => {
                if i == 0 || (header.is_empty() && a.iter().all(|x| x.is_string())) {
                    header = a.iter().map(|x| clean_key(x.as_str().unwrap_or(""))).collect();
                    continue;
                }
                // `{"disable": true}` leaves out the rows after it, until it is cleared
                if state.get("disable").is_some_and(|d| d.as_bool() == Some(true)) {
                    continue;
                }
                let mut row = state.clone();
                for (k, v) in a.iter().enumerate() {
                    if let Value::Object(o) = v {
                        if k >= header.len() || !header.get(k).is_some_and(|h| h.ends_with("Options") || h == "options") {
                            for (kk, vv) in o {
                                row.insert(kk.clone(), vv.clone());
                            }
                            continue;
                        }
                    }
                    if let Some(h) = header.get(k) {
                        row.insert(h.clone(), v.clone());
                    }
                }
                scale_row(&mut row);
                out.push(row);
            }
            _ => {}
        }
    }
}

/// `scaleBeamSpring`-style options multiply the option they name.
fn scale_row(row: &mut Map<String, Value>) {
    if !row.keys().any(|k| k.starts_with("scale") && k.len() > 5) {
        return;
    }
    let scales: Vec<(String, f64)> = row.iter().filter_map(|(k, v)| Some((k.strip_prefix("scale").filter(|x| !x.is_empty())?.to_string(), v.as_f64()?))).collect();
    for (k, x) in scales {
        let Some(key) = row.keys().find(|q| q.eq_ignore_ascii_case(&k)).cloned() else { continue };
        if let Some(v) = row.get(&key).and_then(num).filter(|v| v.abs() < 1.0e30) {
            row.insert(key, Value::from(v * x));
        }
    }
}

fn clean_key(k: &str) -> String {
    k.trim_end_matches(':').trim_start_matches('[').replace("]", "").trim_end_matches(':').to_string()
}

fn s(m: &Map<String, Value>, k: &str) -> String {
    match m.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn f(m: &Map<String, Value>, k: &str, d: f64) -> f64 {
    m.get(k).and_then(num).filter(|x| x.is_finite()).unwrap_or(d)
}

fn b(m: &Map<String, Value>, k: &str, d: bool) -> bool {
    match m.get(k) {
        Some(Value::Bool(x)) => *x,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
        _ => d,
    }
}

fn groups(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) if !s.is_empty() => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str()).filter(|x| !x.is_empty()).map(String::from).collect(),
        _ => vec![],
    }
}

/// Merge `src` into `dst`: objects key by key, anything else replaced. A key may carry a modifier that changes
/// the value an earlier part gave: `$+key` adds, `$*key` multiplies, `$<+key` and `$>+key` put text or rows
/// before or after it.
fn merge(dst: &mut Value, src: &Value) {
    match (dst, src) {
        (Value::Object(d), Value::Object(s)) => {
            for (k, v) in s {
                let (op, key) = ["$+", "$*", "$<+", "$>+"].iter().find_map(|m| k.strip_prefix(m).map(|r| (*m, r))).unwrap_or(("", k.as_str()));
                if !op.is_empty() {
                    modify(d, op, key, v);
                    continue;
                }
                match d.get_mut(k) {
                    Some(dv) if dv.is_object() && v.is_object() => merge(dv, v),
                    _ if v.is_object() => {
                        // (through merge, so that no modifier key stays in the result)
                        let mut o = json!({});
                        merge(&mut o, v);
                        d.insert(k.clone(), o);
                    }
                    _ => {
                        d.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (d, s) => *d = s.clone(),
    }
}

fn modify(d: &mut Map<String, Value>, op: &str, key: &str, v: &Value) {
    let new = match (d.get(key), op) {
        (None, "$*") => return,
        (None, _) => v.clone(),
        (Some(Value::Array(a)), "$<+" | "$>+" | "$+") => {
            let add = v.as_array().cloned().unwrap_or_else(|| vec![v.clone()]);
            Value::Array(if op == "$<+" { add.into_iter().chain(a.iter().cloned()).collect() } else { a.iter().cloned().chain(add).collect() })
        }
        (Some(old), _) => match (num(old), num(v)) {
            (Some(a), Some(b)) => Value::from(if op == "$*" { a * b } else { a + b }),
            _ => match (old.as_str(), v.as_str()) {
                (Some(a), Some(b)) => Value::from(if op == "$<+" { format!("{b}{a}") } else { format!("{a}{b}") }),
                _ => return,
            },
        },
    };
    d.insert(key.to_string(), new);
}

/// Table sections this importer reads or can safely leave alone (text, sounds, editor data).
const READ: &[&str] = &["energyStorage", "slots", "slots2", "variables", "nodes", "beams", "triangles", "quads", "hydros", "torsionbars", "slidenodes", "pressureWheels", "flexbodies", "props", "powertrain", "refNodes", "controller", "camerasInternal", "slotType", "sounds", "couplerNodes"];

const TABLES: &[&str] = &[
    "nodes", "beams", "triangles", "quads", "hydros", "torsionbars", "slidenodes", "pressureWheels", "flexbodies", "props", "powertrain", "refNodes",
    "slots", "slots2", "variables", "information", "slotType", "controller", "soundscape", "camerasInternal", "glowMap", "sounds", "rails",
];

pub fn assemble(vfs: &Vfs, model: &str, opts: &Options) -> Result<VehicleDef, String> {
    let mut parts: HashMap<String, Part> = HashMap::new();
    let mut errors = vec![];
    load_parts(vfs, &[format!("vehicles/{model}"), "vehicles/common".into()], &mut parts, &mut errors);
    if parts.is_empty() {
        return Err(format!("no jbeam parts found for '{model}' ({})", errors.join("; ")));
    }
    let mut d = VehicleDef { model: model.to_string(), ..Default::default() };
    d.warnings.extend(errors.into_iter().map(|e| format!("could not read {e}")));
    d.info = vfs.read_text(&format!("vehicles/{model}/info.json")).ok().and_then(|t| jbeam::parse(&t).ok()).unwrap_or(Value::Null);

    // the configuration
    let cfgs = configs(vfs, model);
    let cfg_name = opts
        .config
        .clone()
        .or_else(|| d.info["default_pc"].as_str().map(String::from).filter(|c| cfgs.iter().any(|x| x.eq_ignore_ascii_case(c))))
        .or_else(|| cfgs.first().cloned());
    let mut pc = Value::Null;
    if let Some(c) = &cfg_name {
        let file = cfgs.iter().find(|x| x.eq_ignore_ascii_case(c)).ok_or_else(|| format!("'{model}' has no configuration '{c}' (it has: {})", cfgs.join(", ")))?;
        pc = jbeam::parse(&vfs.read_text(&format!("vehicles/{model}/{file}.pc"))?).map_err(|e| format!("{file}.pc: {e}"))?;
        d.config = file.clone();
    }
    let mut chosen: HashMap<String, String> = pc["parts"].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect()).unwrap_or_default();
    for (k, v) in &opts.parts {
        chosen.insert(k.clone(), v.clone());
    }
    let main = pc["mainPartName"].as_str().map(String::from).filter(|m| parts.contains_key(m)).or_else(|| {
        parts.values().find(|p| p.slot_types().iter().any(|t| t == "main") && p.name == model).or_else(|| parts.values().find(|p| p.slot_types().iter().any(|t| t == "main"))).map(|p| p.name.clone())
    });
    let main = main.ok_or_else(|| format!("'{model}' has no main part (slotType \"main\")"))?;
    d.paints = pc["paints"]
        .as_array()
        .map(|a| a.iter().filter_map(|p| p["baseColor"].as_array().map(|c| [0, 1, 2, 3].map(|i| c.get(i).and_then(num).unwrap_or(1.0) as f32))).collect())
        .unwrap_or_default();
    if d.paints.is_empty() {
        if let Some(name) = d.info["defaultPaintName1"].as_str() {
            if let Some(c) = d.info["paints"][name]["baseColor"].as_array() {
                d.paints.push([0, 1, 2, 3].map(|i| c.get(i).and_then(num).unwrap_or(1.0) as f32));
            }
        }
    }

    // the part tree, depth first in slot order; parts missing from the mod are looked for in other mounted models
    let mut placed: Vec<Placed> = vec![];
    // other vehicles this one takes parts from: their meshes and materials count too
    let mut donors: Vec<String> = vec![];
    let mut stack: Vec<(String, String, DVec3, bool, usize)> = vec![(main.clone(), "main".into(), DVec3::ZERO, false, 0)];
    let mut slot_offsets: Vec<(String, Value)> = vec![];
    while let Some((pname, slot, offset, has_off, depth)) = stack.pop() {
        if depth > 40 || placed.iter().any(|p| p.part == pname && p.slot == slot) {
            continue;
        }
        if !parts.contains_key(&pname) {
            // a part of another mounted vehicle (another mod's, or the game's): the index says which file
            if let Some(file) = vfs.part_file(&pname) {
                let mut errs = vec![];
                load_file(vfs, &file, &mut parts, &mut errs);
                if let Some(m) = file.strip_prefix("vehicles/").and_then(|r| r.split('/').next()) {
                    if m != model.to_lowercase() && m != "common" && !donors.iter().any(|x| x == m) {
                        donors.push(m.to_string());
                    }
                }
            }
        }
        let mut pname = pname;
        if !parts.contains_key(&pname) {
            d.missing.push(format!("{slot}: {pname}"));
            // a wheel from the game's shared parts: one of this vehicle's own wheels for the same slot stands in
            let Some(own) = own_wheel(&parts, slot.split('|').next().unwrap_or(""), &pname) else { continue };
            d.substitutes.push(format!("wheels: {own} in place of {pname}, which is not in the mod"));
            pname = own;
        }
        let p = &parts[&pname];
        d.parts.push((slot.clone(), pname.clone()));
        placed.push(Placed { part: pname.clone(), slot: slot.clone(), offset, has_offset: has_off });
        let mut children = vec![];
        for (key, allow, def, sopts) in slots_of(&p.v) {
            let mut pick = chosen.get(&key).cloned().or_else(|| allow.iter().find_map(|t| chosen.get(t).cloned())).unwrap_or(def.clone());
            // under a stand-in wheel the tyre slot has another size: the configuration's tyre still says what to fit
            if key.starts_with("tire_") && !chosen.contains_key(&key) && d.substitutes.iter().any(|x| x.starts_with("wheels: ") && x.contains(&pname)) {
                let end = &key[..key.len().min(7)];
                if let Some(t) = chosen.iter().filter(|(k, v)| k.starts_with(end) && !v.is_empty()).map(|(_, v)| v.clone()).min() {
                    pick = t;
                }
            }
            if pick.is_empty() || pick == "none" {
                continue;
            }
            if sopts.get("nodeOffset").is_some() {
                slot_offsets.push((format!("{pname}/{key}"), sopts["nodeOffset"].clone()));
            }
            children.push((pick, key, sopts));
        }
        for (pick, key, sopts) in children.into_iter().rev() {
            // offsets are resolved once the variables are known: keep the raw value with the slot for now
            let off_raw = sopts.get("nodeOffset").cloned();
            let (o, h) = match off_raw {
                Some(_) => (DVec3::NAN, true),
                None => (offset, has_off),
            };
            let _ = o;
            stack.push((pick, format!("{key}|{pname}"), offset, h || has_off, depth + 1));
        }
    }

    // variables: part defaults, then the configuration, then the caller
    let mut vars: Vars = Vars::new();
    for pl in &placed {
        let mut st = Map::new();
        let mut rows = vec![];
        table(&parts[&pl.part].v["variables"], &mut st, &mut rows);
        for r in rows {
            let name = s(&r, "name");
            if !name.is_empty() {
                if let Some(x) = r.get("default").and_then(num) {
                    vars.entry(name).or_insert(x);
                }
            }
        }
    }
    if let Some(m) = pc["vars"].as_object() {
        for (k, v) in m {
            if let Some(x) = num(v) {
                vars.insert(k.clone(), x);
            }
        }
    }
    for (k, v) in &opts.vars {
        vars.insert(if k.starts_with('$') { k.clone() } else { format!("${k}") }, *v);
    }
    // the variables as an editor shows them: declared ranges, and the value this build uses
    for pl in &placed {
        let mut st = Map::new();
        let mut rows = vec![];
        table(&parts[&pl.part].v["variables"], &mut st, &mut rows);
        for r in rows {
            let name = s(&r, "name");
            if name.is_empty() || d.variables.iter().any(|x| x.name == name) {
                continue;
            }
            let default = f(&r, "default", 0.0);
            d.variables.push(VarDef {
                value: vars.get(&name).copied().unwrap_or(default),
                default,
                min: f(&r, "min", default),
                max: f(&r, "max", default),
                unit: s(&r, "unit"),
                category: s(&r, "category"),
                sub_category: s(&r, "subCategory"),
                title: s(&r, "title"),
                description: s(&r, "description"),
                name,
            });
        }
    }

    // resolve every placed part's values; work out the node offset each part's nodes get
    let mut missing_vars = vec![];
    let mut resolved: Vec<(String, Value, DVec3)> = vec![];
    let mut offset_of: HashMap<String, DVec3> = HashMap::new(); // slot path -> offset
    for pl in &placed {
        let mut v = parts[&pl.part].v.clone();
        jbeam::resolve(&mut v, &vars, &mut missing_vars);
        // the slot this part sits in: "key|parent"
        let (key, parent) = pl.slot.split_once('|').unwrap_or((pl.slot.as_str(), ""));
        let parent_off = placed.iter().find(|q| q.part == parent).and_then(|q| offset_of.get(&q.slot).copied()).unwrap_or(DVec3::ZERO);
        let mut off = parent_off;
        if let Some((_, raw)) = slot_offsets.iter().find(|(k, _)| *k == format!("{parent}/{key}")) {
            let mut raw = raw.clone();
            jbeam::resolve(&mut raw, &vars, &mut missing_vars);
            off += vec3(&raw).unwrap_or(DVec3::ZERO);
        }
        let _ = (pl.offset, pl.has_offset);
        offset_of.insert(pl.slot.clone(), off);
        resolved.push((pl.part.clone(), v, off));
    }
    for m in missing_vars {
        d.warnings.push(m);
    }
    d.name = d.info["Name"].as_str().map(String::from).unwrap_or_else(|| model.to_string());

    // named sections (mainEngine, gearbox...) merge, later parts winning key by key
    for (_, v, _) in &resolved {
        if let Some(m) = v.as_object() {
            for (k, x) in m {
                if x.is_object() && !TABLES.contains(&k.as_str()) {
                    let e = d.sections.entry(k.clone()).or_insert(json!({}));
                    merge(e, x);
                }
            }
        }
    }
    // tables that describe devices rather than geometry, as rows: energy stores (fuel tank, nitrous bottle, battery)
    let mut st = Map::new();
    let mut stores = vec![];
    let mut ignored: HashMap<String, usize> = HashMap::new();
    for (_, v, _) in &resolved {
        table(&v["energyStorage"], &mut st, &mut stores);
        for (k, x) in v.as_object().into_iter().flatten() {
            if x.is_array() && !READ.contains(&k.as_str()) {
                *ignored.entry(k.clone()).or_default() += 1;
            }
        }
    }
    d.sections.insert("energyStorage".into(), Value::Array(stores.into_iter().map(Value::Object).collect()));
    d.ignored = ignored.into_iter().collect();
    d.ignored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    d.camera = d.sections.get("cameraChase").cloned().unwrap_or(Value::Null);
    // glow maps (lamp materials and the electrics that light them) and the interior cameras
    for (pname, v, off) in &resolved {
        if let Some(m) = v.get("glowMap").and_then(Value::as_object) {
            for (k, x) in m {
                d.glow_map.insert(k.clone(), x.clone());
            }
        }
        let mut st = Map::new();
        let mut rows = vec![];
        table(&v["camerasInternal"], &mut st, &mut rows);
        for r in rows {
            let ty = s(&r, "type");
            if let (Some(x), Some(y), Some(z)) = (r.get("x").and_then(num), r.get("y").and_then(num), r.get("z").and_then(num)) {
                if !ty.is_empty() {
                    let _ = pname;
                    d.cameras_internal.push((ty, DVec3::new(x, y, z) + *off));
                }
            }
        }
    }

    // nodes
    let mut node_ix: HashMap<String, usize> = HashMap::new();
    let mut st = Map::new();
    for (pname, v, off) in &resolved {
        let mut rows = vec![];
        table(&v["nodes"], &mut st, &mut rows);
        for r in rows {
            let id = s(&r, "id");
            if id.is_empty() {
                continue;
            }
            let mut p = DVec3::new(f(&r, "posX", 0.0), f(&r, "posY", 0.0), f(&r, "posZ", 0.0));
            if *off != DVec3::ZERO {
                let sx = if p.x > 0.0 { 1.0 } else if p.x < 0.0 { -1.0 } else { 0.0 };
                p += DVec3::new(off.x * sx, off.y, off.z);
            }
            if let Some(m) = r.get("nodeMove").and_then(vec3) {
                p += m;
            }
            if let Some(o) = r.get("nodeOffset").and_then(vec3) {
                let sx = if p.x > 0.0 { 1.0 } else if p.x < 0.0 { -1.0 } else { 0.0 };
                p += DVec3::new(o.x * sx, o.y, o.z);
            }
            let fr = f(&r, "frictionCoef", 1.0);
            let n = NodeDef {
                id: id.clone(),
                pos: p,
                mass: f(&r, "nodeWeight", 25.0).max(0.01),
                friction: fr,
                sliding_friction: f(&r, "slidingFrictionCoef", fr),
                collision: b(&r, "collision", true),
                self_collision: b(&r, "selfCollision", false),
                static_collision: b(&r, "staticCollision", true),
                groups: groups(r.get("group")),
                tire: false,
                wheel: None,
            };
            match node_ix.get(&id) {
                Some(&i) => d.nodes[i] = n,
                None => {
                    node_ix.insert(id, d.nodes.len());
                    d.nodes.push(n);
                }
            }
            let _ = pname;
        }
    }
    if d.nodes.is_empty() {
        return Err(format!("'{model}' has no nodes"));
    }

    // beams and hydros
    let mut missing_nodes: HashSet<String> = HashSet::new();
    let lookup = |id: &str, missing: &mut HashSet<String>| -> Option<usize> {
        let r = node_ix.get(id).copied();
        if r.is_none() && !id.is_empty() {
            missing.insert(id.to_string());
        }
        r
    };
    let mut beam_rows = vec![];
    let mut st = Map::new();
    for (_, v, _) in &resolved {
        table(&v["beams"], &mut st, &mut beam_rows);
    }
    for r in &beam_rows {
        let optional = b(r, "optional", false);
        let mut miss = HashSet::new();
        let (Some(a), Some(bn)) = (lookup(&s(r, "id1"), &mut miss), lookup(&s(r, "id2"), &mut miss)) else {
            if !optional {
                missing_nodes.extend(miss);
            }
            continue;
        };
        if a != bn {
            d.beams.push(beam_from(r, a, bn));
        }
    }
    // latches: BeamNG holds doors, bonnets and boots shut with couplers (an `advancedCouplerControl`
    // controller naming a section with `couplerNodes`), which auto-couple when the two nodes meet. Built
    // closed, they start coupled: a stiff link of no length that breaks at `autoCouplingStrength` with its
    // `breakGroup` (BeamNG's "pop open" support beams then swing the door once it lets go).
    for (_, v, _) in &resolved {
        let mut names: Vec<String> = vec![];
        let mut cst = Map::new();
        let mut crow = vec![];
        table(&v["controller"], &mut cst, &mut crow);
        for r in &crow {
            if s(r, "fileName") == "advancedCouplerControl" {
                let n = s(r, "name");
                if !n.is_empty() && !names.contains(&n) {
                    names.push(n);
                }
            }
        }
        for n in names {
            let sec = &v[n.as_str()];
            let mut st = Map::new();
            let mut rows = vec![];
            table(&sec["couplerNodes"], &mut st, &mut rows);
            for r in &rows {
                let mut miss = HashSet::new();
                let (Some(a), Some(bn)) = (lookup(&s(r, "cid1"), &mut miss), lookup(&s(r, "cid2"), &mut miss)) else { continue };
                let reach = f(r, "couplingStartRadius", 0.1).max(f(r, "autoCouplingRadius", 0.01)).max(0.02);
                if a == bn || d.nodes[a].pos.distance(d.nodes[bn].pos) > reach {
                    continue;
                }
                let mut row = Map::new();
                row.insert("beamSpring".into(), Value::from(1_600_800.0));
                row.insert("beamDamp".into(), Value::from(100.0));
                row.insert("beamDeform".into(), Value::from(f64::MAX));
                row.insert("beamStrength".into(), Value::from(f(r, "autoCouplingStrength", 35_000.0)));
                if let Some(g) = r.get("breakGroup") {
                    row.insert("breakGroup".into(), g.clone());
                }
                row.insert("name".into(), Value::from(format!("{n}:latch")));
                d.beams.push(beam_from(&row, a, bn));
                d.latches += 1;
            }
        }
    }
    let mut st = Map::new();
    let mut hrows = vec![];
    for (_, v, _) in &resolved {
        table(&v["hydros"], &mut st, &mut hrows);
    }
    for r in &hrows {
        let mut miss = HashSet::new();
        let (Some(a), Some(bn)) = (lookup(&s(r, "id1"), &mut miss), lookup(&s(r, "id2"), &mut miss)) else {
            missing_nodes.extend(miss);
            continue;
        };
        let mut bd = beam_from(r, a, bn);
        bd.kind = BeamKind::Hydro;
        let input = { let x = s(r, "inputSource"); if x.is_empty() { "steering".to_string() } else { x } };
        let lock = f(r, "steeringWheelLock", 0.0);
        let _ = lock;
        d.hydros.push(HydroDef {
            beam: d.beams.len(),
            factor: f(r, "factor", 0.0),
            input,
            in_rate: f(r, "inRate", 2.0),
            out_rate: f(r, "outRate", 2.0),
            in_limit: f(r, "inLimit", -1.0),
            out_limit: f(r, "outLimit", 1.0),
        });
        d.beams.push(bd);
    }

    // torsion bars, slide nodes
    let mut st = Map::new();
    for (_, v, _) in &resolved {
        let mut rows = vec![];
        table(&v["torsionbars"], &mut st, &mut rows);
        for r in rows {
            let mut miss = HashSet::new();
            let ids: Vec<Option<usize>> = ["id1", "id2", "id3", "id4"].iter().map(|k| lookup(&s(&r, k), &mut miss)).collect();
            if ids.iter().all(|x| x.is_some()) {
                d.torsion.push(TorsionDef {
                    n: [ids[0].unwrap(), ids[1].unwrap(), ids[2].unwrap(), ids[3].unwrap()],
                    spring: f(&r, "spring", 0.0),
                    damp: f(&r, "damp", 0.0),
                    deform: f(&r, "deform", f64::MAX),
                    strength: f(&r, "strength", f64::MAX),
                });
            }
        }
    }
    let rails: Map<String, Value> = resolved.iter().filter_map(|(_, v, _)| v["rails"].as_object().cloned()).flatten().collect();
    let mut st = Map::new();
    for (_, v, _) in &resolved {
        let mut rows = vec![];
        table(&v["slidenodes"], &mut st, &mut rows);
        for r in rows {
            let mut miss = HashSet::new();
            let Some(node) = lookup(&s(&r, "id"), &mut miss) else { continue };
            let rail = &rails[&s(&r, "railName")];
            let links: Vec<usize> = rail["links"].as_array().or(rail["links:"].as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).filter_map(|x| node_ix.get(x).copied()).collect()).unwrap_or_default();
            if links.len() >= 2 {
                d.slides.push(SlideDef { node, rail: links, spring: f(&r, "spring", 1.0e5), strength: f(&r, "strength", f64::MAX), capped: rail["capped"].as_bool().unwrap_or(true) });
            }
        }
    }

    // triangles (and quads as two triangles)
    let mut st = Map::new();
    for (_, v, _) in &resolved {
        let mut rows = vec![];
        table(&v["triangles"], &mut st, &mut rows);
        for r in &rows {
            let mut miss = HashSet::new();
            let ids: Vec<Option<usize>> = ["id1", "id2", "id3"].iter().map(|k| lookup(&s(r, k), &mut miss)).collect();
            if ids.iter().all(|x| x.is_some()) {
                d.triangles.push(TriangleDef {
                    n: [ids[0].unwrap(), ids[1].unwrap(), ids[2].unwrap()],
                    drag: f(r, "dragCoef", 100.0),
                    lift: f(r, "liftCoef", 100.0),
                    collision: s(r, "triangleType") != "NONCOLLIDABLE",
                });
            }
        }
        let mut rows = vec![];
        table(&v["quads"], &mut st, &mut rows);
        for r in &rows {
            let mut miss = HashSet::new();
            let ids: Vec<Option<usize>> = ["id1", "id2", "id3", "id4"].iter().map(|k| lookup(&s(r, k), &mut miss)).collect();
            if ids.iter().all(|x| x.is_some()) {
                let q = [ids[0].unwrap(), ids[1].unwrap(), ids[2].unwrap(), ids[3].unwrap()];
                for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                    d.triangles.push(TriangleDef { n: t, drag: f(r, "dragCoef", 100.0), lift: f(r, "liftCoef", 100.0), collision: true });
                }
            }
        }
    }

    // flexbodies and props
    let mut st = Map::new();
    for (pname, v, off) in &resolved {
        let mut rows = vec![];
        table(&v["flexbodies"], &mut st, &mut rows);
        for r in rows {
            let mesh = s(&r, "mesh");
            if mesh.is_empty() {
                continue;
            }
            let mut pos = r.get("pos").and_then(vec3).unwrap_or(DVec3::ZERO);
            // a flexbody placed with "pos" moves with the slot offset like its nodes do
            if r.get("pos").is_some() && *off != DVec3::ZERO {
                let sx = if pos.x > 0.0 { 1.0 } else if pos.x < 0.0 { -1.0 } else { 0.0 };
                pos += DVec3::new(off.x * sx, off.y, off.z);
            }
            d.flexbodies.push(FlexDef {
                mesh,
                groups: groups(r.get("group")),
                pos,
                rot: r.get("rot").and_then(vec3).unwrap_or(DVec3::ZERO),
                scale: r.get("scale").and_then(vec3).unwrap_or(DVec3::ONE),
                non_flex: groups(r.get("nonFlexMaterials")),
                deform_group: groups(r.get("deformGroup")).join(","),
                deform_base: s(&r, "deformMaterialBase"),
                deform_damaged: s(&r, "deformMaterialDamaged"),
                part: pname.clone(),
            });
        }
    }
    let mut st = Map::new();
    for (_, v, _) in &resolved {
        let mut rows = vec![];
        table(&v["props"], &mut st, &mut rows);
        for r in rows {
            let mut miss = HashSet::new();
            let (Some(ir), Some(ix), Some(iy)) = (lookup(&s(&r, "idRef"), &mut miss), lookup(&s(&r, "idX"), &mut miss), lookup(&s(&r, "idY"), &mut miss)) else { continue };
            d.props.push(PropDef {
                func: s(&r, "func"),
                mesh: s(&r, "mesh"),
                id_ref: ir,
                id_x: ix,
                id_y: iy,
                base_rotation: r.get("baseRotation").and_then(vec3).unwrap_or(DVec3::ZERO),
                rotation: r.get("rotation").and_then(vec3).unwrap_or(DVec3::ZERO),
                translation: r.get("translation").and_then(vec3).unwrap_or(DVec3::ZERO),
                base_translation: r.get("baseTranslation").and_then(vec3).unwrap_or(DVec3::ZERO),
                min: f(&r, "min", -360.0),
                max: f(&r, "max", 360.0),
                offset: f(&r, "offset", 0.0),
                multiplier: f(&r, "multiplier", 1.0),
                data: Value::Object(r.clone()),
            });
        }
    }

    // powertrain devices
    let mut st = Map::new();
    for (_, v, _) in &resolved {
        let mut rows = vec![];
        table(&v["powertrain"], &mut st, &mut rows);
        for r in rows {
            let name = s(&r, "name");
            if name.is_empty() {
                continue;
            }
            let mut data = Value::Object(r.clone());
            if let Some(sec) = d.sections.get(&name) {
                merge(&mut data, sec);
            }
            let dev = DeviceDef { kind: s(&r, "type"), name: name.clone(), input: s(&r, "inputName"), input_index: f(&r, "inputIndex", 1.0) as i64, data };
            match d.devices.iter().position(|x| x.name == name) {
                Some(i) => d.devices[i] = dev,
                None => d.devices.push(dev),
            }
        }
    }

    // reference nodes
    let mut st = Map::new();
    for (_, v, _) in &resolved {
        let mut rows = vec![];
        table(&v["refNodes"], &mut st, &mut rows);
        for r in rows {
            for (i, k) in ["ref", "back", "left", "up"].iter().enumerate() {
                if let Some(&n) = node_ix.get(&s(&r, k)) {
                    d.ref_nodes[i] = Some(n);
                }
            }
        }
    }

    // wheels: the pressureWheels rows (with the options of every part before them, tyres included)
    let mut st = Map::new();
    let mut wrows = vec![];
    for (_, v, _) in &resolved {
        table(&v["pressureWheels"], &mut st, &mut wrows);
    }
    let tire_hint = tire_from_parts(&d.missing);
    super::wheels::build(&mut d, &wrows, &node_ix, tire_hint.as_ref());

    for m in missing_nodes.iter().take(40) {
        d.warnings.push(format!("beam refers to missing node {m}"));
    }
    super::repair::run(&mut d);
    // mesh and material files: the model's, then those of the vehicles it borrows parts from, then the game's
    // shared ones (stock wheels, tyres, brakes, plates); the first definition of a material wins
    let pick = |m: &str, end: &str| vfs.list(&format!("vehicles/{m}")).into_iter().filter(|f| f.ends_with(end)).collect::<Vec<_>>();
    d.mesh_files = pick(model, ".dae");
    d.material_files = pick(model, "materials.json");
    for m in &donors {
        d.mesh_files.extend(pick(m, ".dae"));
        d.material_files.extend(pick(m, "materials.json"));
    }
    d.material_files.extend(pick("common", "materials.json"));
    if !donors.is_empty() {
        d.substitutes.push(format!("parts taken from other mounted vehicles: {}", donors.join(", ")));
    }
    Ok(d)
}

fn beam_from(r: &Map<String, Value>, a: usize, bn: usize) -> BeamDef {
    let ty = s(r, "beamType");
    let kind = match ty.trim_start_matches('|') {
        "SUPPORT" => BeamKind::Support,
        "BOUNDED" => BeamKind::Bounded,
        "HYDRO" => BeamKind::Hydro,
        "ANISOTROPIC" => BeamKind::Anisotropic,
        "PRESSURED" => BeamKind::Pressured,
        _ => BeamKind::Normal,
    };
    let spring = f(r, "beamSpring", 4_300_000.0);
    let damp = f(r, "beamDamp", 580.0);
    let pre = r.get("beamPrecompression").and_then(num).unwrap_or(1.0);
    let range = r.get("precompressionRange").and_then(num).unwrap_or(0.0);
    let lim = |k: &str| r.get(k).and_then(num).filter(|x| *x > 0.0 && x.is_finite()).unwrap_or(f64::INFINITY);
    BeamDef {
        a,
        b: bn,
        kind,
        spring,
        damp,
        deform: f(r, "beamDeform", 220_000.0),
        strength: f(r, "beamStrength", f64::MAX),
        precompression: if pre > 0.0 { pre } else { 1.0 },
        precompression_range: range,
        short_bound: f(r, "beamShortBound", 1.0),
        long_bound: f(r, "beamLongBound", 1.0),
        short_range: r.get("shortBoundRange").and_then(num),
        long_range: r.get("longBoundRange").and_then(num),
        limit_spring: f(r, "beamLimitSpring", 0.0),
        limit_damp: f(r, "beamLimitDamp", 0.0),
        limit_damp_rebound: f(r, "beamLimitDampRebound", f(r, "beamLimitDamp", 0.0)),
        damp_rebound: f(r, "beamDampRebound", damp),
        damp_fast: f(r, "beamDampFast", f64::NAN),
        damp_rebound_fast: f(r, "beamDampReboundFast", f64::NAN),
        damp_split: f(r, "beamDampVelocitySplit", f64::INFINITY),
        spring_expansion: f(r, "springExpansion", spring),
        damp_expansion: f(r, "dampExpansion", damp),
        deform_limit: lim("deformLimit"),
        deform_limit_expansion: if r.get("deformLimitExpansion").and_then(num).is_some() { lim("deformLimitExpansion") } else { lim("deformLimit") },
        break_group: groups(r.get("breakGroup")).join(","),
        break_group_passive: f(r, "breakGroupType", 0.0) >= 1.0,
        deform_group: groups(r.get("deformGroup")).join(","),
        deform_ratio: f(r, "deformationTriggerRatio", 0.02).max(0.0),
        damp_cutoff_hz: f(r, "dampCutoffHz", f(r, "beamDampCutoffHz", 0.0)).clamp(0.0, 1.0e6),
        damp_split_rebound: f(r, "beamDampVelocitySplitRebound", f64::INFINITY),
        bound_zone: f(r, "boundZone", 1.0).clamp(0.0, 1.0e3),
        precompression_time: f(r, "beamPrecompressionTime", 0.0).clamp(0.0, 60.0),
        disable_triangle_breaking: b(r, "disableTriangleBreaking", false),
        name: s(r, "name"),
    }
}

/// The `18x9` in a part name: rim diameter and width in inches.
fn rim_size(name: &str) -> Option<(f64, f64)> {
    name.split('_').find_map(|t| {
        let (a, b) = t.split_once('x')?;
        Some((a.parse().ok()?, b.parse().ok()?))
    })
}

/// The vehicle's own wheel part that fits `slot` and comes nearest in size to the missing one.
fn own_wheel(parts: &HashMap<String, Part>, slot: &str, missing: &str) -> Option<String> {
    if !slot.contains("wheel") || slot.contains("steer") {
        return None;
    }
    let want = rim_size(missing).unwrap_or((17.0, 8.0));
    let fits = |p: &&Part| p.slot_types().iter().any(|t| t == slot) && p.v["pressureWheels"].is_array() && p.v["nodes"].is_array();
    let miss = |p: &Part| {
        // the size of a wheel stands in its name or in that of its tyre slot
        let size = rim_size(&p.name).or_else(|| slots_of(&p.v).iter().find_map(|x| rim_size(&x.0))).unwrap_or((17.0, 8.0));
        (size.0 - want.0).abs() * 2.0 + (size.1 - want.1).abs()
    };
    parts.values().filter(fits).min_by(|a, b| miss(a).total_cmp(&miss(b)).then_with(|| a.name.cmp(&b.name))).map(|p| p.name.clone())
}

/// A tyre size read from the names of missing stock tyre parts ("tire_F_245_35_19_sport"): width (m),
/// sidewall height (m), rim diameter (m), and whether it is a sport or off-road tyre.
#[derive(Clone, Debug)]
pub struct TireHint {
    pub sizes: Vec<(String, f64, f64, f64, String)>,
}

fn tire_from_parts(missing: &[String]) -> Option<TireHint> {
    let mut sizes = vec![];
    for m in missing {
        let Some((slot, part)) = m.split_once(": ") else { continue };
        if !part.starts_with("tire_") {
            continue;
        }
        let nums: Vec<f64> = part.split('_').filter_map(|x| x.parse::<f64>().ok()).collect();
        let kind = part.rsplit('_').next().unwrap_or("").to_string();
        if nums.len() >= 3 && nums[0] < 60.0 {
            // "26.5_8.5_15": overall diameter, width and rim in inches (drag slicks, off-road tyres)
            let (dia, w, rim) = (nums[0] * 0.0254, nums[1] * 0.0254, nums[2] * 0.0254);
            sizes.push((slot.split('|').next().unwrap_or("").to_string(), w, ((dia - rim) * 0.5).max(0.03), rim, kind));
        } else if nums.len() >= 3 {
            let (w, aspect, rim) = (nums[0] / 1000.0, nums[1] / 100.0, nums[2] * 0.0254);
            sizes.push((slot.split('|').next().unwrap_or("").to_string(), w, w * aspect, rim, kind));
        } else if let Some(sz) = part.split('_').find(|x| x.contains('x')) {
            // "31x10.5_15" style (diameter in inches x width)
            let p: Vec<f64> = sz.split('x').filter_map(|x| x.parse().ok()).collect();
            if p.len() == 2 {
                let (dia, w) = (p[0] * 0.0254, p[1] * 0.0254);
                sizes.push((slot.to_string(), w, dia * 0.2, dia * 0.6, kind));
            }
        }
    }
    (!sizes.is_empty()).then_some(TireHint { sizes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_applies_modifiers() {
        let mut a = json!({"maxRPM": 7000, "sub": {"gain": 2.0}, "path": "b", "rows": [1]});
        merge(&mut a, &json!({"$+maxRPM": 200, "$*missing": 2, "$<+path": "a", "$>+rows": [2], "sub": {"$*gain": 1.5}, "new": {"$+x": 1}}));
        assert_eq!(a, json!({"maxRPM": 7200.0, "sub": {"gain": 3.0}, "path": "ab", "rows": [1, 2], "new": {"x": 1}}));
    }

    #[test]
    fn rows_scale_and_disable() {
        let mut st = Map::new();
        let mut out = vec![];
        table(&json!([["id1", "id2"], {"beamSpring": 100}, {"scalebeamSpring": 2}, ["a", "b"], {"disable": true}, ["c", "d"], {"disable": ""}, {"scalebeamSpring": ""}, ["e", "f"]]), &mut st, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!((f(&out[0], "beamSpring", 0.0), f(&out[1], "beamSpring", 0.0)), (200.0, 100.0));
    }

    #[test]
    fn parts_come_from_other_vehicles_by_index() {
        let dir = std::env::temp_dir().join(format!("autbot-donor-{}", std::process::id()));
        let w = |p: &str, t: &str| {
            let f = dir.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        };
        w("vehicles/mycar/mycar.jbeam", r#"{"mycar": {"slotType": "main", "slots": [["type", "default", "description"], ["gear", "zz_gear", "g"]],
            "nodes": [["id", "posX", "posY", "posZ"], ["a", 0, 0, 0]]}}"#);
        w("vehicles/donor/donor_gear.jbeam", "// { a comment\n{\"zz_gear\": {\"slotType\": \"gear\", \"nodes\": [[\"id\", \"posX\", \"posY\", \"posZ\"], [\"z\", 0, 0, 1]]},\n\"other\": {\"zz_not_top\": {}}}");
        w("vehicles/donor/donor.materials.json", "{}");
        let mut v = Vfs::default();
        v.mount(&dir).unwrap();
        assert_eq!(v.part_file("zz_gear").as_deref(), Some("vehicles/donor/donor_gear.jbeam"));
        assert!(v.part_file("zz_not_top").is_none() && v.part_file("other").is_some());
        let d = assemble(&v, "mycar", &Options::default()).unwrap();
        assert!(d.missing.is_empty() && d.nodes.len() == 2, "{:?}", d.missing);
        assert!(d.material_files.iter().any(|f| f.contains("donor")));
        std::fs::remove_dir_all(&dir).ok();
    }
}
