//! Save games: named slots on top of the scene format, quicksave and quickload
//! (F5 / F9), autosave, and the tools agents use to checkpoint and roll back.
//!
//! A save file is `saves/<slot>.json`:
//!
//! ```json
//! {"autbot_save": 2, "slot": "quicksave", "note": "", "saved_at": 1765000000,
//!  "engine_version": "0.1.0", "play_seconds": 512.3, "body": "Terra",
//!  "position": [x, y, z], "day": 3, "time_of_day": 14.2, "scene": { ...get_scene... }}
//! ```
//!
//! The scene part is exactly what `save_scene` writes, minus the player's quality
//! and display settings: loading a save keeps the machine's own quality choices.
//!
//! Format 2 (world streaming): the scene lists every entity, the live ones and those kept in the world
//! store for far cells (RAM or disk), and has a `world` section with each cell's last visit on the simulation
//! clock (`{cell_size, cells: [{body, layer, face, i, j, last_visit: {day, time}}]}`), which the catch-up
//! simulation of distant districts reads. Terrain edits and destruction records were already in the scene.
//! Everything stays in the one JSON file (written compactly past 5,000 entities): one atomic write, and agents
//! and `scene_diff` read saves as they always did. Format 1 saves load unchanged (no visits recorded).

use crate::engine::Engine;
use crate::settings::{Scope, SETTING_INFO};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Format version written into every save. Bump it and add a migration in
/// `migrate` when the layout changes.
pub const SAVE_FORMAT: u64 = 2;
pub const QUICKSAVE: &str = "quicksave";
pub const AUTOSAVE: &str = "autosave";
/// Largest save file `load_game` reads.
const MAX_SAVE_BYTES: u64 = 256 * 1024 * 1024;
/// At most this many slots in the saves folder (a runaway script cannot fill a disk).
pub const MAX_SLOTS: usize = 500;

pub struct SaveState {
    pub dir: PathBuf,
    /// Minutes between autosaves; 0 = off. main.rs turns it on for windowed play.
    pub autosave_minutes: f32,
    /// Simulated seconds played in this session plus what the loaded save had.
    pub play_seconds: f64,
    since_autosave: f64,
    /// Slot last saved or loaded (shown in the menu, used by "Load last save").
    pub last_slot: Option<String>,
}

impl Default for SaveState {
    fn default() -> Self {
        SaveState { dir: PathBuf::from("saves"), autosave_minutes: 0.0, play_seconds: 0.0, since_autosave: 0.0, last_slot: None }
    }
}

/// Slot names become file names, so they are kept to a safe alphabet.
pub fn check_slot(slot: &str) -> Result<(), String> {
    let ok = !slot.is_empty() && slot.len() <= 64 && slot.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok { Ok(()) } else { Err(format!("slot name '{slot}' must be 1-64 letters, digits, '-' or '_'")) }
}

fn slot_path(dir: &Path, slot: &str) -> PathBuf {
    dir.join(format!("{slot}.json"))
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Keep only world settings: quality and display belong to the machine, not the save.
fn world_settings(settings: &Value) -> Value {
    let mut out = settings.clone();
    if let Some(m) = out.as_object_mut() {
        for i in SETTING_INFO.iter().filter(|i| i.scope != Scope::World) {
            m.remove(i.key);
        }
    }
    out
}

/// Build the save document for the current game.
pub fn build(e: &Engine, slot: &str, note: &str) -> Value {
    let mut scene = e.scene_json();
    if let Some(s) = scene.get("settings").cloned() {
        scene["settings"] = world_settings(&s);
    }
    let player = scene["player"].clone();
    json!({
        "autbot_save": SAVE_FORMAT,
        "slot": slot,
        "note": note,
        "saved_at": unix_now(),
        "engine_version": crate::engine::VERSION,
        "play_seconds": (e.saves.play_seconds * 10.0).round() / 10.0,
        "body": player["body"],
        "position": player["position"],
        "day": scene["day"],
        "time_of_day": e.settings.time_of_day,
        "scene": scene,
    })
}

/// Bring an older save up to the current format. Returns the save or why it cannot be read.
pub fn migrate(mut v: Value) -> Result<Value, String> {
    let fmt = v.get("autbot_save").and_then(|f| f.as_u64()).ok_or("not an Autbot save file (no autbot_save field)")?;
    if fmt > SAVE_FORMAT {
        return Err(format!("this save was written by a newer engine (save format {fmt}, this engine reads up to {SAVE_FORMAT})"));
    }
    if !v.get("scene").is_some_and(|s| s.is_object()) {
        return Err("save file has no scene".into());
    }
    // migrations, oldest first
    if fmt < 2 {
        // 1 -> 2: the world section (cell visits) is new; a format 1 scene already lists all its entities
        if v["scene"].get("world").is_none() {
            v["scene"]["world"] = json!({"cells": []});
        }
    }
    v["autbot_save"] = json!(SAVE_FORMAT);
    Ok(v)
}

fn write_atomic(path: &Path, v: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create folder {}: {e}", parent.display()))?;
    }
    let text = crate::world::file_text(v)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn read_save(path: &Path) -> Result<Value, String> {
    let meta = std::fs::metadata(path).map_err(|_| format!("no save called '{}'", path.file_stem().and_then(|s| s.to_str()).unwrap_or("?")))?;
    if meta.len() > MAX_SAVE_BYTES {
        return Err(format!("save {} is too large ({} MB)", path.display(), meta.len() / 1024 / 1024));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("save {} is not valid JSON: {e}", path.display()))?;
    migrate(v)
}

/// Summary of one save, without its scene.
fn summary(v: &Value, path: &Path) -> Value {
    let mut s = json!({});
    for k in ["slot", "note", "saved_at", "engine_version", "play_seconds", "body", "position", "day", "time_of_day"] {
        s[k] = v.get(k).cloned().unwrap_or(Value::Null);
    }
    s["entities"] = json!(v["scene"]["entities"].as_array().map(|a| a.len()).unwrap_or(0));
    s["path"] = json!(path.display().to_string());
    s["bytes"] = json!(std::fs::metadata(path).map(|m| m.len()).unwrap_or(0));
    s
}

/// Every save in the folder, newest first.
pub fn list(dir: &Path) -> Vec<Value> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<Value> = rd
        .flatten()
        .map(|d| d.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("json"))
        .filter_map(|p| read_save(&p).ok().map(|v| summary(&v, &p)))
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse(s["saved_at"].as_u64().unwrap_or(0)));
    out
}

// ------------------------------------------------------------------ operations

pub fn save(e: &mut Engine, slot: &str, note: &str) -> Result<Value, String> {
    check_slot(slot)?;
    let path = slot_path(&e.saves.dir, slot);
    if !path.exists() && list(&e.saves.dir).len() >= MAX_SLOTS {
        return Err(format!("the saves folder already holds {MAX_SLOTS} saves; delete some with delete_save"));
    }
    let v = build(e, slot, note);
    write_atomic(&path, &v)?;
    e.saves.last_slot = Some(slot.to_string());
    if slot == AUTOSAVE {
        e.saves.since_autosave = 0.0;
    }
    let s = summary(&v, &path);
    let t = e.time;
    e.agent.emit(t, "game_saved", json!({"slot": slot, "path": s["path"]}));
    Ok(s)
}

pub fn load(e: &mut Engine, slot: &str) -> Result<Value, String> {
    check_slot(slot)?;
    let path = slot_path(&e.saves.dir, slot);
    let v = read_save(&path)?;
    let mut scene = v["scene"].clone();
    // the save's world settings, with this machine's quality and display choices
    let mut settings = world_settings(scene.get("settings").unwrap_or(&json!({})));
    if let (Some(m), Some(user)) = (settings.as_object_mut(), e.settings.user_subset().as_object()) {
        for (k, val) in user {
            m.insert(k.clone(), val.clone());
        }
    }
    scene["settings"] = settings;
    let warnings = e.load_scene(&scene)?;
    e.saves.play_seconds = v["play_seconds"].as_f64().filter(|x| x.is_finite() && *x >= 0.0).unwrap_or(0.0);
    e.saves.since_autosave = 0.0;
    e.saves.last_slot = Some(slot.to_string());
    let t = e.time;
    e.agent.emit(t, "game_loaded", json!({"slot": slot}));
    let mut s = summary(&v, &path);
    s["warnings"] = json!(warnings);
    Ok(s)
}

pub fn delete(e: &mut Engine, slot: &str) -> Result<Value, String> {
    check_slot(slot)?;
    let path = slot_path(&e.saves.dir, slot);
    // only ever delete files that really are saves
    read_save(&path)?;
    std::fs::remove_file(&path).map_err(|err| format!("cannot delete {}: {err}", path.display()))?;
    if e.saves.last_slot.as_deref() == Some(slot) {
        e.saves.last_slot = None;
    }
    Ok(json!({"deleted": slot}))
}

/// Slot of the newest save, if any (for "Load last save" and `loadgame` with no name).
pub fn newest(e: &Engine) -> Option<String> {
    list(&e.saves.dir).first().and_then(|s| s["slot"].as_str().map(|s| s.to_string()))
}

/// Called every simulated frame (not while paused).
pub fn tick(e: &mut Engine, dt: f32) {
    e.saves.play_seconds += dt as f64;
    if e.saves.autosave_minutes <= 0.0 {
        return;
    }
    e.saves.since_autosave += dt as f64;
    if e.saves.since_autosave >= e.saves.autosave_minutes as f64 * 60.0 {
        e.saves.since_autosave = 0.0;
        match save(e, AUTOSAVE, "") {
            Ok(_) => e.console.print("autosaved".to_string()),
            Err(err) => e.console.print(format!("autosave failed: {err}")),
        }
    }
}

// ------------------------------------------------------------------ console

pub fn console(e: &mut Engine, cmd: &str, args: &[&str]) -> Result<String, String> {
    match cmd {
        "quicksave" => save(e, QUICKSAVE, "").map(|_| "quicksaved (F9 loads it)".to_string()),
        "quickload" => load(e, QUICKSAVE).map(|_| "quickloaded".to_string()),
        "savegame" => {
            let slot = args.first().copied().unwrap_or(QUICKSAVE);
            let note = args.get(1..).map(|a| a.join(" ")).unwrap_or_default();
            save(e, slot, &note).map(|_| format!("saved game '{slot}'"))
        }
        "loadgame" => {
            let slot = match args.first() {
                Some(s) => s.to_string(),
                None => newest(e).ok_or("there are no saves yet")?,
            };
            load(e, &slot).map(|_| format!("loaded game '{slot}'"))
        }
        "saves" => {
            let l = list(&e.saves.dir);
            if l.is_empty() {
                return Ok("no saves yet (F5 quicksaves)".into());
            }
            Ok(l.iter()
                .map(|s| format!("{:<16} {} {:.0} min played", s["slot"].as_str().unwrap_or("?"), s["body"].as_str().unwrap_or(""), s["play_seconds"].as_f64().unwrap_or(0.0) / 60.0))
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "autosave" => {
            if let Some(a) = args.first() {
                let m: f32 = if *a == "off" { 0.0 } else { a.parse().map_err(|_| format!("'{a}' is not a number of minutes"))? };
                if !(0.0..=1440.0).contains(&m) {
                    return Err("autosave minutes must be between 0 (off) and 1440".into());
                }
                e.saves.autosave_minutes = m;
            }
            Ok(if e.saves.autosave_minutes > 0.0 { format!("autosave every {} min", e.saves.autosave_minutes) } else { "autosave off".into() })
        }
        _ => Err(format!("unknown command '{cmd}'")),
    }
}

// ------------------------------------------------------------------ tools

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{num, string, Tool};
    vec![
        Tool::new("save_game", "saves", "Save the game to a named slot in the saves folder (default 'quicksave'): the whole world as save_scene writes it, minus this machine's quality and display settings, plus play time and where the player is. Use it to checkpoint before a risky change and load_game to roll back.")
            .param(string("slot", "Slot name: letters, digits, '-' or '_' (default quicksave). 'autosave' is the autosave slot."))
            .param(string("note", "Free text shown in list_saves."))
            .returns("{slot, path, saved_at, play_seconds, body, position, entities, bytes}")
            .run(|e, p| {
                let slot = p["slot"].as_str().unwrap_or(QUICKSAVE).to_string();
                save(e, &slot, p["note"].as_str().unwrap_or(""))
            }),
        Tool::new("load_game", "saves", "Load a saved game. Keeps this machine's quality and display settings. Without a slot, loads the newest save.")
            .param(string("slot", "Slot name (default: the newest save)."))
            .returns("{slot, saved_at, play_seconds, body, position, warnings}")
            .run(|e, p| {
                let slot = match p["slot"].as_str() {
                    Some(s) => s.to_string(),
                    None => newest(e).ok_or("there are no saves yet")?,
                };
                load(e, &slot)
            }),
        Tool::new("list_saves", "saves", "Every save in the saves folder, newest first, with play time, place and size; also the autosave interval.")
            .returns("{dir, autosave_minutes, saves: [{slot, note, saved_at, play_seconds, body, position, day, entities}]}")
            .run(|e, _| Ok(json!({"dir": e.saves.dir.display().to_string(), "autosave_minutes": e.saves.autosave_minutes, "play_seconds": e.saves.play_seconds, "saves": list(&e.saves.dir)}))),
        Tool::new("delete_save", "saves", "Delete one save.")
            .param(string("slot", "Slot name.").req())
            .returns("{deleted}")
            .run(|e, p| delete(e, p["slot"].as_str().unwrap_or(""))),
        Tool::new("set_autosave", "saves", "How often the game saves itself to the 'autosave' slot while playing. On by default (5 minutes) in a game window, off when headless.")
            .param(num("minutes", "Minutes between autosaves; 0 turns autosave off.").range(0.0, 1440.0).req())
            .returns("{autosave_minutes}")
            .run(|e, p| {
                e.saves.autosave_minutes = p["minutes"].as_f64().unwrap_or(0.0) as f32;
                e.saves.since_autosave = 0.0;
                Ok(json!({"autosave_minutes": e.saves.autosave_minutes}))
            }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_names() {
        assert!(check_slot("quicksave").is_ok());
        assert!(check_slot("slot-2_b").is_ok());
        assert!(check_slot("").is_err());
        assert!(check_slot("../evil").is_err());
        assert!(check_slot("a/b").is_err());
        assert!(check_slot("C:").is_err());
        assert!(check_slot(&"x".repeat(65)).is_err());
    }

    #[test]
    fn world_settings_drop_quality_and_display() {
        let s = serde_json::to_value(crate::settings::Settings::default()).unwrap();
        let w = world_settings(&s);
        assert!(w.get("time_of_day").is_some(), "world settings stay");
        assert!(w.get("tree_distance").is_none(), "quality goes");
        assert!(w.get("fov").is_none(), "display goes");
    }

    #[test]
    fn migrate_checks_format() {
        assert!(migrate(json!({"scene": {}})).unwrap_err().contains("not an Autbot save"));
        assert!(migrate(json!({"autbot_save": 99, "scene": {}})).unwrap_err().contains("newer engine"));
        assert!(migrate(json!({"autbot_save": 1})).unwrap_err().contains("no scene"));
        assert!(migrate(json!({"autbot_save": 1, "scene": {"entities": []}})).is_ok());
    }

    #[test]
    fn format_1_saves_migrate_to_2() {
        let v = migrate(json!({"autbot_save": 1, "scene": {"entities": [{"id": 3}]}})).unwrap();
        assert_eq!(v["autbot_save"], 2);
        assert_eq!(v["scene"]["world"]["cells"], json!([]));
        assert_eq!(v["scene"]["entities"][0]["id"], 3, "entities untouched");
        // a format 2 world section is kept as it is
        let w = json!({"cell_size": 256.0, "cells": [{"body": "", "face": 2, "i": 1, "j": 2, "last_visit": {"day": 1.0, "time": 6.0}}]});
        let v = migrate(json!({"autbot_save": 2, "scene": {"entities": [], "world": w.clone()}})).unwrap();
        assert_eq!(v["scene"]["world"], w);
    }

    #[test]
    fn big_saves_are_written_compactly() {
        let small = json!({"scene": {"entities": [{"id": 1}]}});
        assert!(crate::world::file_text(&small).unwrap().contains('\n'));
        let big = json!({"scene": {"entities": (0..6000).map(|i| json!({"id": i})).collect::<Vec<_>>()}});
        assert!(!crate::world::file_text(&big).unwrap().contains('\n'));
    }

    #[test]
    fn list_reads_only_saves_newest_first() {
        let dir = std::env::temp_dir().join(format!("autbot_saves_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_atomic(&slot_path(&dir, "old"), &json!({"autbot_save": 1, "slot": "old", "saved_at": 100, "scene": {"entities": [{}]}})).unwrap();
        write_atomic(&slot_path(&dir, "new"), &json!({"autbot_save": 1, "slot": "new", "saved_at": 200, "scene": {}})).unwrap();
        std::fs::write(dir.join("not_a_save.json"), "{\"hello\": 1}").unwrap();
        std::fs::write(dir.join("readme.txt"), "x").unwrap();
        let l = list(&dir);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0]["slot"], "new");
        assert_eq!(l[1]["entities"], 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
