//! Scene files in the Studio: which file the world came from, whether it has changes that are not saved, new, open,
//! save, and a recovery copy so that a crash or a closed window does not lose the work.

use super::{call, set_physics_preview, set_play, toast, Saved};
use crate::engine::Engine;
use crate::player::Mode;
use serde_json::{json, Value};
use std::sync::Arc;

/// Where work that was not saved is kept.
pub const RECOVERY: &str = "saves/studio_recovery.json";
/// Seconds between recovery copies while there are unsaved changes.
const AUTOSAVE_S: f64 = 180.0;

/// The world is now what this file holds. `ahead`: journal entries still to come for the same action (loading a
/// scene is itself journaled, after it has finished).
pub fn mark(e: &mut Engine, path: Option<&str>, ahead: u64) {
    e.studio.scene = path.filter(|p| *p != RECOVERY).map(|p| p.replace('\\', "/"));
    e.studio.saved_seq = e.editor.last_seq() + ahead;
    e.studio.autosave_seq = e.studio.saved_seq;
    e.studio.files_at = 0.0;
}

/// Something changed since the scene was opened or saved.
pub fn dirty(e: &Engine) -> bool {
    let (now, saved) = (e.editor.last_seq(), e.studio.saved_seq);
    saved == u64::MAX || now > saved
}

/// Run `f` with the world as the game has it: with the Studio open the player stands where they were, not at the
/// editor camera.
pub fn as_game<T>(e: &mut Engine, f: impl FnOnce(&mut Engine) -> T) -> T {
    let Some(game) = e.studio.saved.clone().filter(|_| e.studio.open) else { return f(e) };
    let cam = Saved::of(e);
    game.restore(e);
    let v = f(e);
    cam.restore(e);
    v
}

/// Leave play-in-editor and the physics preview, which show a world that is not the scene.
fn settle(e: &mut Engine) {
    set_play(e, false);
    set_physics_preview(e, false);
}

pub fn save(e: &mut Engine, path: &str) -> Result<(), String> {
    settle(e);
    call(e, "save_scene", json!({"path": path}))?;
    let _ = std::fs::remove_file(RECOVERY);
    toast(e, format!("saved {path}"));
    Ok(())
}

/// Load a scene and stand the editor camera where its player is.
fn load(e: &mut Engine, params: Value) -> Result<(), String> {
    settle(e);
    // plans belong to the world that goes away
    let plans = std::mem::take(&mut e.studio.plans);
    for p in plans.iter().filter(|_| params.get("scene").is_some()) {
        let _ = call(e, if p.city { "clear_city" } else { "clear_settlement" }, json!({"name": p.name}));
    }
    e.studio.selection.clear();
    let view = e.studio.saved.as_ref().map(|s| s.view.clone());
    let r = call(e, "load_scene", params)?;
    if e.studio.open {
        let mut game = Saved::of(e);
        if game.mode == Mode::Noclip {
            game.mode = Mode::Walk;
        }
        if let Some(v) = view {
            game.view = v;
        }
        e.studio.saved = Some(game);
        e.player.mode = Mode::Noclip;
        e.settings.view = "first".into();
    }
    e.studio.nodes_dirty = true;
    e.studio.grid = None;
    if let Some(w) = r["warnings"].as_array().and_then(|w| w.first()).and_then(Value::as_str) {
        toast(e, w.to_string());
    }
    Ok(())
}

pub fn open(e: &mut Engine, path: &str) -> Result<(), String> {
    load(e, json!({"path": path}))?;
    if path == RECOVERY {
        // it is still unsaved work
        e.studio.saved_seq = u64::MAX;
    }
    toast(e, format!("opened {path}"));
    Ok(())
}

/// Start again from one of `panels::STARTS`.
pub fn new_scene(e: &mut Engine, id: &str) -> Result<(), String> {
    if let Some(file) = super::panels::STARTS.iter().find(|s| s.0 == id).and_then(|s| s.3) {
        load(e, json!({"path": file}))?;
    } else {
        super::refresh_plans(e);
        load(e, json!({"scene": {"universe": {}, "entities": [], "terrain_edits": [], "scripts": [], "nav": {}, "population": {}, "destruction": {}, "vehicles": {}, "gameplay": {}, "roads": {}, "traffic": {}}}))?;
        if id == "flat" {
            let body = e.cosmos.bodies[e.frame_body].def.name.clone();
            call(e, "set_terrain", json!({"body": body, "shape": "flat"}))?;
        }
    }
    // a start is not a file of the person's own: Save asks for a name
    mark(e, None, 0);
    toast(e, "new scene");
    Ok(())
}

/// Scene files a person can open, their own first.
fn scan() -> Vec<String> {
    let mut out = vec![];
    for dir in ["scenes", "examples", "."] {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        let mut v: Vec<String> = rd.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).map(|p| p.to_string_lossy().replace('\\', "/").trim_start_matches("./").to_string()).collect();
        // (the working folder also holds files that are not scenes)
        if dir == "." {
            v.retain(|p| std::fs::File::open(p).is_ok_and(|mut f| {
                let mut head = [0u8; 200];
                let n = std::io::Read::read(&mut f, &mut head).unwrap_or(0);
                String::from_utf8_lossy(&head[..n]).contains("\"engine\"")
            }));
        }
        v.sort();
        out.append(&mut v);
    }
    if std::path::Path::new(RECOVERY).exists() {
        out.insert(0, RECOVERY.into());
    }
    out
}

/// Once a frame while the Studio is open: the file lists, and the recovery copy.
pub fn tick(e: &mut Engine, wanted: bool) {
    if e.studio.files_at == 0.0 || (wanted && e.time - e.studio.files_at > 3.0) {
        e.studio.files_at = e.time.max(1e-3);
        e.studio.scenes = Arc::new(scan());
        let r = call(e, "list_prefabs", json!({})).unwrap_or_default();
        e.studio.prefabs = Arc::new(r["prefabs"].as_array().into_iter().flatten().filter_map(|p| p["name"].as_str().map(String::from)).collect());
    }
    if e.studio.window && dirty(e) && e.time - e.studio.autosave_at > AUTOSAVE_S {
        e.studio.autosave_at = e.time;
        recover(e);
    }
}

/// Write the recovery copy if there is anything new to keep.
pub fn recover(e: &mut Engine) {
    let seq = e.editor.last_seq();
    if !e.studio.open || !dirty(e) || e.studio.autosave_seq == seq || e.studio.play || e.studio.preview.is_some() {
        return;
    }
    e.studio.autosave_seq = seq;
    let shot = match as_game(e, |e| crate::world::snapshot::Snapshot::take(e, |scene| scene)) {
        Ok(s) => s,
        Err(er) => return log::warn!("studio recovery copy: {er}"),
    };
    // writing a big world takes a while: not on the frame's time
    std::thread::spawn(move || {
        let r = shot.text().and_then(|t| crate::robust::write_atomic(std::path::Path::new(RECOVERY), t));
        if let Err(er) = r {
            log::warn!("studio recovery copy: {er}");
        }
    });
}
