//! Autbot Character Studio: rigged, animatable people made from a profile, with no art files.
//!
//! [`human`] does the work (body, face, skin, hair, clothes, skeleton, weights, blend shapes, clips, glb).
//! This module is the engine side: a cache of generated `.glb` files keyed by the profile's hash
//! (`characters/cache/<hash>.glb`), a registry of named characters (`character:<name>` for
//! `set_player_character`), the pool population residents draw from, and the tools.
//! Guide: docs/CHARACTER_STUDIO.md.

pub mod human;
#[cfg(test)]
mod tests;

use crate::engine::Engine;
use crate::scene::Entity;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

/// Where generated characters are kept (one file per profile hash).
pub const CACHE_DIR: &str = "characters/cache";

/// A generated (or cached) character file.
#[derive(Clone, Debug)]
pub struct Made {
    pub name: String,
    pub path: String,
    pub hash: u64,
    /// the profile as given (what `edit_character` changes)
    pub input: Value,
    pub resolved: Value,
    /// generation numbers, when it was made now (None: taken from the cache)
    pub stats: Option<human::Stats>,
    pub ms: f32,
}

impl Made {
    pub fn to_json(&self) -> Value {
        let mut v = json!({
            "name": self.name,
            "path": self.path,
            "model": format!("character:{}", self.name),
            "hash": format!("{:016x}", self.hash),
            "cached": self.stats.is_none(),
            "ms": (self.ms * 10.0).round() / 10.0,
            "profile": self.resolved,
        });
        if let Some(s) = &self.stats {
            v["stats"] = json!({
                "ms_total": (s.ms_total * 10.0).round() / 10.0,
                "ms_mesh": (s.ms_mesh * 10.0).round() / 10.0,
                "vertices": s.vertices,
                "triangles": s.triangles,
                "body_vertices": s.body_vertices,
                "raw_vertices": s.raw_vertices,
                "skin_edges": s.skin_edges,
                "open_edges": s.open_edges,
                "ms_textures": (s.ms_textures * 10.0).round() / 10.0,
                "texture_size": s.texture_size,
                "eye_texture_size": s.eye_texture_size,
                "texture_kb": s.texture_bytes / 1024,
                "uv_islands": s.uv_islands,
                "ms_steps": s.stages.iter().map(|(k, v)| (k.to_string(), json!((v * 10.0).round() / 10.0))).collect::<Map<String, Value>>(),
            });
        }
        v
    }
}

/// Named characters made this session: name -> (input profile, file).
fn registry() -> &'static Mutex<BTreeMap<String, (Value, String)>> {
    static R: OnceLock<Mutex<BTreeMap<String, (Value, String)>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// The cache file of a resolved profile.
pub fn cache_path(r: &human::profile::Resolved) -> String {
    format!("{CACHE_DIR}/{:016x}.glb", r.hash())
}

/// Resolve a profile and make sure its `.glb` exists (made now, or found in the cache). `out` also copies it there.
pub fn make(input: &Value, out: Option<&str>) -> Result<Made, String> {
    let made = build(input, out)?;
    register(&made);
    Ok(made)
}

fn register(made: &Made) {
    registry().lock().unwrap_or_else(|e| e.into_inner()).insert(made.name.clone(), (made.input.clone(), made.path.clone()));
}

fn key(name: &str) -> String {
    name.trim().to_lowercase().replace(' ', "_")
}

fn build(input: &Value, out: Option<&str>) -> Result<Made, String> {
    let t0 = std::time::Instant::now();
    let r = human::profile::resolve(input)?;
    let path = cache_path(&r);
    let mut stats = None;
    if !std::path::Path::new(&path).exists() {
        let c = human::generate(&r);
        let bytes = human::glb::write(&c);
        std::fs::create_dir_all(CACHE_DIR).map_err(|e| format!("cannot create {CACHE_DIR}: {e}"))?;
        // (written aside, then moved: a reader never sees half a file)
        let tmp = format!("{path}.{}.tmp", std::process::id());
        std::fs::write(&tmp, &bytes).map_err(|e| format!("cannot write {tmp}: {e}"))?;
        std::fs::rename(&tmp, &path).map_err(|e| format!("cannot write {path}: {e}"))?;
        stats = Some(c.stats);
    }
    if let Some(o) = out {
        crate::agent::check_path(o, Some(&["glb"]))?;
        if let Some(dir) = std::path::Path::new(o).parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        // (the cached file carries no clips, the engine has them; a copy for elsewhere takes a core set along)
        human::clips::export(&path, o)?;
    }
    let name = if r.name.is_empty() { format!("character_{}", r.seed) } else { key(&r.name) };
    Ok(Made { name, path, hash: r.hash(), input: input.clone(), resolved: r.to_json(), stats, ms: t0.elapsed().as_secs_f32() * 1000.0 })
}

/// `character:<name>` as a model path: a character made this session, or a preset (made now if needed).
/// Anything else is returned as it is.
pub fn model_path(m: &str) -> Result<String, String> {
    let Some(name) = m.strip_prefix("character:") else { return Ok(m.to_string()) };
    let key = key(name);
    if let Some((_, path)) = registry().lock().unwrap_or_else(|e| e.into_inner()).get(&key)
        && std::path::Path::new(path).exists()
    {
        return Ok(path.clone());
    }
    let input = registry().lock().unwrap_or_else(|e| e.into_inner()).get(&key).map(|x| x.0.clone());
    let input = match input {
        Some(i) => i,
        None if human::profile::presets().iter().any(|p| p.0 == key) => json!({"preset": key}),
        None => {
            let known: Vec<String> = registry().lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().chain(human::profile::presets().iter().map(|p| p.0.to_string())).collect();
            return Err(format!("no character '{name}': make it with create_character first, or use a preset ({})", known.join(", ")));
        }
    };
    Ok(make(&input, None)?.path)
}

/// The generated body a population resident wears: one of a pool of crowd-detail people chosen by sex, age and
/// skin, so a district needs a few dozen files at most. Made on first use (and kept in the cache).
pub fn resident_model(female: bool, age: f32, skin: f32, id: u32) -> Result<String, String> {
    make(&resident_profile(female, age, skin, id), None).map(|m| m.path)
}

/// The pool profile for a resident (2 variants per sex, age band and skin band).
pub fn resident_profile(female: bool, age: f32, skin: f32, id: u32) -> Value {
    let band = if age < 13.0 { 0 } else if age < 30.0 { 1 } else if age < 60.0 { 2 } else { 3 };
    let band_age = [9.0, 24.0, 44.0, 71.0][band];
    let tone = (skin.clamp(0.0, 1.0) * 2.99) as usize;
    let variant = id % 2;
    const TONES: [&str; 3] = ["light", "medium", "deep"];
    let seed = 7000 + (female as u64) * 1000 + band as u64 * 100 + tone as u64 * 10 + variant as u64;
    json!({
        "seed": seed,
        "sex": if female { "female" } else { "male" },
        "age": band_age,
        "skin": {"tone": TONES[tone]},
        "detail": "crowd",
    })
}

/// Make the whole resident pool at once (in parallel), so walking into a district does not stall on it.
pub fn warm_resident_pool() -> usize {
    use rayon::prelude::*;
    let mut list = vec![];
    for female in [false, true] {
        for age in [9.0, 24.0, 44.0, 71.0] {
            for skin in [0.1, 0.5, 0.9] {
                for id in 0..2 {
                    list.push(resident_profile(female, age, skin, id));
                }
            }
        }
    }
    list.par_iter().filter(|p| make(p, None).is_ok()).count()
}

fn input_of(p: &Value) -> Result<Value, String> {
    let mut o: Map<String, Value> = match p.get("profile") {
        Some(Value::Object(m)) => m.clone(),
        Some(Value::Null) | None => Map::new(),
        Some(_) => return Err("profile must be an object, e.g. {\"age\": 40, \"hair\": {\"style\": \"short\"}}".into()),
    };
    for k in ["preset", "seed", "name", "describe", "detail"] {
        if let Some(v) = p.get(k) {
            o.insert(k.into(), v.clone());
        }
    }
    if o.is_empty() {
        return Err("give a profile, a preset or a seed, e.g. {\"seed\": 7} or {\"preset\": \"ruth\"}".into());
    }
    Ok(Value::Object(o))
}

fn create(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let input = input_of(p)?;
    let made = make(&input, p.get("out").and_then(Value::as_str))?;
    let mut out = made.to_json();
    if let Some(s) = p.get("spawn") {
        let s = s.as_object().ok_or("spawn must be an object like {\"position\": [0, 0, 5]}")?;
        let pos = s.get("position").cloned().unwrap_or(json!([0.0, 0.0, 0.0]));
        let yaw = s.get("yaw").and_then(Value::as_f64).unwrap_or(0.0);
        let anim = s.get("animation").and_then(Value::as_str).unwrap_or("idle");
        let mut sp = json!({
            "mesh": made.path,
            "name": made.resolved["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&made.name),
            "position": pos,
            "rotation": [yaw, 0.0, 0.0],
            "snap_to_ground": s.get("snap_to_ground").and_then(Value::as_bool).unwrap_or(true),
            // (the model's own colours: an entity's colour multiplies its textures, and the default is 0.8)
            "color": [1.0, 1.0, 1.0],
            "animation": anim,
            "tags": ["character", format!("character:{}", made.name)],
            "data": {"character": made.name, "character_profile": made.input},
        });
        for k in ["body", "lat", "lon", "height"] {
            if let Some(v) = s.get(k) {
                sp[k] = v.clone();
            }
        }
        let r = crate::tools::call(e, "spawn_entity", &sp).map_err(|er| er.message)?;
        out["entity"] = r.get("id").cloned().unwrap_or(r);
    }
    Ok(out)
}

/// The input profile and name behind an entity or a name.
fn find(e: &mut Engine, p: &Value) -> Result<(Option<u64>, String, Value), String> {
    if let Some(id) = p.get("id").and_then(Value::as_u64) {
        let ent = crate::tools::call(e, "get_entity", &json!({"id": id})).map_err(|er| er.message)?;
        let d = &ent["data"];
        let prof = d.get("character_profile").cloned().ok_or(format!("entity {id} is not a generated character (no data.character_profile)"))?;
        return Ok((Some(id), d["character"].as_str().unwrap_or("").to_string(), prof));
    }
    let name = key(p.get("name").and_then(Value::as_str).ok_or("give id (an entity) or name (a character)")?);
    if let Some((input, _)) = registry().lock().unwrap_or_else(|e| e.into_inner()).get(&name) {
        return Ok((None, name, input.clone()));
    }
    // After a restart the session registry is empty, but scenes keep the input on each copy.
    if let Some(input) = find_copy(e, |ent| {
        (ent.data["character"] == name).then(|| ent.data.get("character_profile").cloned()).flatten()
    })? {
        return Ok((None, name, input));
    }
    if human::profile::presets().iter().any(|x| x.0 == name) {
        return Ok((None, name.clone(), json!({"preset": name})));
    }
    Err(format!("no character named '{name}'"))
}

// Visit stored cells one at a time. Never bring a distant character back into the live scene to edit it.
fn find_copy<T>(e: &Engine, mut visit: impl FnMut(&Entity) -> Option<T>) -> Result<Option<T>, String> {
    if let Some(v) = e.scripts.ctx.borrow().entities.iter().find_map(&mut visit) {
        return Ok(Some(v));
    }
    for (&cell, state) in &e.world.store.cells {
        if !state.live && state.count > 0
            && let Some(v) = e.world.store.read(cell)?.iter().find_map(&mut visit) {
            return Ok(Some(v));
        }
    }
    Ok(None)
}

fn linked(ent: &Entity, name: &str, old: &str) -> bool {
    if let Some(k) = ent.data["character"].as_str() {
        return k == name && ent.data.get("character_profile").is_some();
    }
    // A caller can also spawn the returned cache path directly.
    ent.mesh == old && (ent.data.is_null() || ent.data.is_object()) && !ent.tags.iter().any(|t| t == crate::character::BODY_TAG)
}

fn replace_body(ent: &mut Entity, name: &str, made: &Made) {
    ent.mesh.clone_from(&made.path);
    ent.data["character"] = json!(made.name);
    ent.data["character_profile"] = made.input.clone();
    if name != made.name {
        let tag = format!("character:{name}");
        for t in &mut ent.tags {
            if *t == tag {
                *t = format!("character:{}", made.name);
            }
        }
    }
}

fn edit(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (id, name, input) = find(e, p)?;
    let changes = p.get("changes").and_then(Value::as_object).ok_or("changes must be an object of profile fields, e.g. {\"age\": 60, \"hair\": {\"color\": \"grey\"}}")?;
    let mut o = input.as_object().cloned().unwrap_or_default();
    human::profile::merge(&mut o, changes);
    let old = cache_path(&human::profile::resolve(&input)?);
    let made = build(&Value::Object(o), None)?;
    let mut out = made.to_json();
    let mut ids = std::collections::HashSet::new();
    if let Some(id) = id {
        ids.insert(id as u32);
        out["entity"] = json!(id);
    } else {
        find_copy::<()>(e, |ent| {
            if linked(ent, &name, &old) {
                ids.insert(ent.id);
            }
            None
        })?;
    }
    if !ids.is_empty() {
        e.check_mesh(&made.path)?;
        crate::world::edit_stored(e, &ids, |ent| {
            replace_body(ent, &name, &made);
            Ok(true)
        })?;
        for ent in &mut e.scripts.ctx.borrow_mut().entities {
            if ids.contains(&ent.id) {
                replace_body(ent, &name, &made);
            }
        }
    }
    out["updated"] = json!(ids.len());
    if id.is_none() {
        if old == e.character.cfg.model && old != made.path {
            crate::tools::call(e, "set_player_character", &json!({"model": made.path})).map_err(|er| er.message)?;
            out["player"] = json!(true);
        }
        register(&made);
    }
    Ok(out)
}

fn profile_tool(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (id, name, input) = find(e, p)?;
    let r = human::profile::resolve(&input)?;
    Ok(json!({"id": id, "name": name, "input": input, "profile": r.to_json(), "path": cache_path(&r), "hash": format!("{:016x}", r.hash())}))
}

pub const DETAIL_CHANNELS: [&str; 4] = ["dirt", "sweat", "blood", "injury"];

/// Four six-bit weights fit exactly in the unused float of Ent.shade (entity.wgsl).
pub fn pack_detail(detail: &Value) -> f32 {
    let mut bits = 0u32;
    for (i, k) in DETAIL_CHANNELS.iter().enumerate() {
        let amount = detail[k].as_f64().unwrap_or(0.0).clamp(0.0, 1.0);
        bits |= ((amount * 63.0).round() as u32) << (i * 6);
    }
    bits as f32
}

fn patch_detail(data: &mut Value, p: &Value) -> Result<(), String> {
    if !(data.is_object() || data.is_null()) || !(data["character_detail"].is_object() || data["character_detail"].is_null()) {
        return Err("data and data.character_detail must be objects".into());
    }
    for k in DETAIL_CHANNELS {
        if let Some(v) = p.get(k) {
            data["character_detail"][k] = v.clone();
        }
    }
    Ok(())
}

fn set_detail(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let id = &p["id"];
    let entity = crate::tools::call(e, "get_entity", &json!({"id": id})).map_err(|er| er.message)?;
    let mut data = entity["data"].clone();
    patch_detail(&mut data, p)?;
    if data != entity["data"] {
        crate::tools::call(e, "update_entity", &json!({"id": id, "data": data})).map_err(|er| er.message)?;
    }
    let mut out = json!({"id": id});
    for k in DETAIL_CHANNELS {
        out[k] = json!(data["character_detail"][k].as_f64().unwrap_or(0.0).clamp(0.0, 1.0));
    }
    Ok(out)
}

fn presets_tool(_e: &mut Engine, _p: &Value) -> Result<Value, String> {
    let list: Vec<Value> = human::profile::presets().into_iter().map(|(n, d, v)| json!({"name": n, "description": d, "profile": v})).collect();
    Ok(json!({
        "presets": list,
        "sliders": {
            "body": human::profile::BODY,
            "face": human::profile::FACE,
        },
        "hair_styles": human::profile::HAIR_STYLES,
        "facial_hair": human::profile::FACIAL_HAIR,
        "garments": human::profile::GARMENTS,
        "patterns": human::profile::PATTERNS,
        "skin_tones": human::profile::TONES.iter().map(|t| t.0).collect::<Vec<_>>(),
        "colors": human::profile::COLORS.iter().map(|c| c.0).collect::<Vec<_>>(),
        "details": human::profile::DETAILS,
        "blend_shapes": human::face::morph_names(),
    }))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{int, num, obj, string, Tool};
    vec![
        Tool::new("create_character", "character", "Make a rigged, animated person from a profile (Character Studio): body, face with eyes, teeth and 28 blend shapes (blinks, brows, smile, frown, jaw, 14 visemes), skin, hair, facial hair and clothes, on a UE-style humanoid skeleton. In the engine it has the whole library of about ninety human motions, fitted to its body, age and build (docs/CHARACTER_STUDIO.md, Animation); a copy written with out carries a core set of 26 for other programs. Written as a .glb (cached by the profile's hash in characters/cache/). Anything the profile leaves out is drawn from its seed. Use the result's model (character:<name>) with set_player_character, its path as a mesh, or pass spawn to place it. Profile fields: docs/CHARACTER_STUDIO.md and character_presets.")
            .param(obj("profile", "The person: {name, seed, describe, sex, age, height, weight, muscle, posture, body: {sliders}, face: {sliders}, skin: {tone, melanin, redness, freckles, weathering}, eyes: {color}, hair: {style, color}, facial_hair, clothing: [{garment, color, pattern}], detail}. All optional."))
            .param(string("preset", "Start from a preset (character_presets), e.g. ruth, marcus; profile fields go over it."))
            .param(int("seed", "Seed for everything the profile leaves out (same seed, same person).").min(0.0))
            .param(string("name", "Name (also the registry key for character:<name>)."))
            .param(string("describe", "The person in words, e.g. \"a tall weathered old man with a grey beard in a jacket\"."))
            .param(string("detail", "crowd (about 24k vertices), standard (default, about 75k) or hero (about 220k).").choices(&["crowd", "standard", "hero"]))
            .param(string("out", "Also copy the .glb to this path."))
            .param(obj("spawn", "Place it in the world: {position: [x, y, z], yaw?, animation? (idle, walk, run; default idle), snap_to_ground? (default true), body?, lat?, lon?}."))
            .returns("{name, model, path, hash, cached, ms, profile, stats?, entity?}")
            .run(create),
        Tool::new("character_presets", "character", "The Character Studio presets (example people such as Ruth, 72, warm and weathered) with their profiles, and every choice a profile can make: body and face sliders, hair styles, facial hair, garments, patterns, skin tones, colours, detail levels and the blend shape names.")
            .returns("{presets: [{name, description, profile}], sliders, hair_styles, facial_hair, garments, patterns, skin_tones, colors, details, blend_shapes}")
            .run(presets_tool),
        Tool::new("edit_character", "character", "Change a generated character: changes are merged into its profile (objects key by key) and it is made again. An id changes one entity. A name updates all linked copies (including unloaded ones) and the player if wearing it. Copies keep their position and animation.")
            .param(int("id", "A character entity (made with create_character spawn).").min(0.0))
            .param(string("name", "A character's name (or a preset)."))
            .param(obj("changes", "Profile fields to change, e.g. {\"age\": 70, \"hair\": {\"color\": \"grey\"}, \"face\": {\"jaw_width\": 0.5}}.").req())
            .returns("{name, model, path, hash, cached, ms, profile, updated, entity?, player?}")
            .run(edit),
        Tool::new("set_character_detail", "character", "Change one entity's skin without regenerating the model. Omitted channels keep their values. Pass id alone to read all four. Saved in data.character_detail.")
            .param(int("id", "Entity with a skin material.").range(0.0, u32::MAX as f64).req())
            .param(num("dirt", "Rough patches of grime.").range(0.0, 1.0))
            .param(num("sweat", "Damp sheen and beads.").range(0.0, 1.0))
            .param(num("blood", "Fresh blood spatters.").range(0.0, 1.0))
            .param(num("injury", "Bruising and abrasions.").range(0.0, 1.0))
            .returns("{id, dirt, sweat, blood, injury}")
            .run(set_detail),
        Tool::new("character_profile", "character", "The profile of a generated character: the input as given, and every value resolved (seeded choices filled in).")
            .param(int("id", "A character entity.").min(0.0))
            .param(string("name", "A character's name (or a preset)."))
            .returns("{id, name, input, profile, path, hash}")
            .run(profile_tool),
    ]
}
