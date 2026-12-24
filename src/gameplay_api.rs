//! Engine glue for the gameplay framework (`src/gameplay/`): it feeds the world to the rules each
//! frame, carries out what they ask for, draws the mission HUD, dialogue, wanted level, money and
//! interaction prompts, loads a game's `missions/` and `gameplay/` folders (and reloads them when
//! they change on disk), and offers it all to agents as tools and to scripts as functions.
//!
//! See docs/MISSIONS.md and docs/GAMEPLAY.md.

use crate::engine::Engine;
use crate::gameplay::{self, ActorView, Effect, GameEvent, Gameplay, Out, WorldView};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Entities with one of these tags are actors the systems see (NPCs, police, guards, targets).
/// Any tagged entity within `ACTOR_RANGE` counts, so a mission can follow an actor tagged "ruth".
const ACTOR_RANGE: f64 = 400.0;
const MAX_ACTORS: usize = 512;
/// How often the folders are checked for changed files.
const RELOAD_SECONDS: f64 = 1.0;
/// Seconds after death before the player is sent back.
const RESPAWN_SECONDS: f64 = 6.0;
/// Seconds after a failure in which `mission_retry` tries the mission again.
const RETRY_SECONDS: f64 = 60.0;
/// Seconds after losing the police before the officers sent after the player leave the world.
const RECALL_SECONDS: f64 = 25.0;
/// The tag of officers the law sends (see `gameplay/law.rs`).
const RESPONSE_TAG: &str = "wanted_response";
/// Game input actions the HUD uses (defined when the framework first runs, unless the game did).
const DIALOGUE_ACTIONS: &[(&str, &[&str], &str)] = &[
    ("dialogue_1", &["key:1", "pad:left"], "pick the first dialogue choice"),
    ("dialogue_2", &["key:2", "pad:right"], "pick the second dialogue choice"),
    ("dialogue_3", &["key:3", "pad:down"], "pick the third dialogue choice"),
    ("dialogue_4", &["key:4"], "pick the fourth dialogue choice"),
    ("dialogue_skip", &["key:enter", "pad:rb"], "skip a dialogue line or cinematic"),
    ("mission_retry", &["key:backspace", "pad:up"], "try a mission that just failed again from its checkpoint"),
];

pub struct GameplayHost {
    pub state: Gameplay,
    /// Folders watched for definitions and missions (relative to the game folder).
    pub missions_dir: PathBuf,
    pub defs_dir: PathBuf,
    /// Modified time of every file loaded, to reload only what changed.
    loaded: BTreeMap<PathBuf, SystemTime>,
    reload_in: f64,
    /// Which mission each file holds, to drop it when the file is deleted or its id changes.
    mission_files: BTreeMap<PathBuf, String>,
    /// Agent event sequence already read as engine input, and what was read but not played yet.
    seen_seq: u64,
    inbox: Vec<GameEvent>,
    /// Seconds until officers sent after the player go home.
    recall: Option<f64>,
    prev_actions: Vec<String>,
    actions_defined: bool,
    dead_for: Option<f64>,
    /// Draw the gameplay HUD (objective, dialogue, money, wanted level, prompt).
    pub hud: bool,
    hud_in: f64,
    /// Last errors from loading files, shown by gameplay_state.
    pub load_errors: Vec<String>,
}

impl Default for GameplayHost {
    fn default() -> Self {
        GameplayHost {
            state: Gameplay::default(),
            missions_dir: PathBuf::from("missions"),
            defs_dir: PathBuf::from("gameplay"),
            loaded: BTreeMap::new(),
            reload_in: 0.0,
            mission_files: BTreeMap::new(),
            seen_seq: 0,
            inbox: vec![],
            recall: None,
            prev_actions: vec![],
            actions_defined: false,
            dead_for: None,
            hud: true,
            hud_in: 0.0,
            load_errors: vec![],
        }
    }
}

impl GameplayHost {
    /// True when the game uses the framework at all (nothing runs and nothing is drawn otherwise).
    pub fn in_use(&self) -> bool {
        let g = &self.state;
        !g.missions.defs.is_empty()
            || !g.vars.is_empty()
            || !g.inventory.defs.is_empty()
            || !g.inventory.items.is_empty()
            || !g.economy.shops.is_empty()
            || g.economy.money != 0
            || !g.reputation.factions.is_empty()
            || g.law.wanted_level() > 0
            || !g.interact.defs.is_empty()
            || !g.phone.contacts.is_empty()
            || !g.activities.defs.is_empty()
            || !g.property.defs.is_empty()
            || !g.combat.weapons.is_empty()
    }
}

fn file_mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn json_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Load (or reload) changed files in `gameplay/` and `missions/`. Returns what was loaded.
pub fn reload(e: &mut Engine, force: bool) -> Value {
    let mut loaded = vec![];
    let mut errors = vec![];
    let mut warnings = vec![];
    let defs_dir = e.gameplay.defs_dir.clone();
    let missions_dir = e.gameplay.missions_dir.clone();
    let mut read = vec![]; // every file looked at, so its old errors go
    for path in json_files(&defs_dir) {
        let m = file_mtime(&path);
        if !force && m.is_some() && e.gameplay.loaded.get(&path) == m.as_ref() {
            continue;
        }
        if let Some(m) = m {
            e.gameplay.loaded.insert(path.clone(), m);
        }
        read.push(format!("{}: ", path.display()));
        let r = std::fs::read_to_string(&path).map_err(|x| x.to_string()).and_then(|s| serde_json::from_str::<Value>(&s).map_err(|x| x.to_string())).and_then(|v| e.gameplay.state.define(&v));
        match r {
            Ok(w) => {
                loaded.push(path.display().to_string());
                warnings.extend(w.into_iter().map(|w| format!("{}: {w}", path.display())));
            }
            Err(x) => errors.push(format!("{}: {x}", path.display())),
        }
    }
    let mut missions = vec![];
    let mut mission_paths = vec![];
    let files = json_files(&missions_dir);
    let gone: Vec<PathBuf> = e.gameplay.mission_files.keys().filter(|p| p.parent() == Some(missions_dir.as_path()) && !files.contains(p)).cloned().collect();
    for path in gone {
        e.gameplay.loaded.remove(&path);
        read.push(format!("{}: ", path.display()));
        if let Some(id) = e.gameplay.mission_files.remove(&path) {
            if !e.gameplay.mission_files.values().any(|x| *x == id) && e.gameplay.state.missions.remove(&id) {
                e.console.print(format!("gameplay: {} is gone, mission '{id}' unloaded", path.display()));
            }
        }
    }
    for path in files {
        let m = file_mtime(&path);
        if !force && m.is_some() && e.gameplay.loaded.get(&path) == m.as_ref() {
            continue;
        }
        if let Some(m) = m {
            e.gameplay.loaded.insert(path.clone(), m);
        }
        read.push(format!("{}: ", path.display()));
        let r = std::fs::read_to_string(&path).map_err(|x| x.to_string()).and_then(|s| serde_json::from_str::<Value>(&s).map_err(|x| x.to_string())).and_then(|v| gameplay::mission::Mission::parse(&v));
        match r {
            Ok(mi) => {
                // a file whose mission got another id no longer holds the old one
                if let Some(old) = e.gameplay.mission_files.insert(path.clone(), mi.id.clone()).filter(|old| *old != mi.id) {
                    if !e.gameplay.mission_files.values().any(|x| *x == old) {
                        e.gameplay.state.missions.remove(&old);
                    }
                }
                missions.push(mi);
                mission_paths.push(path.display().to_string());
            }
            Err(x) => errors.push(format!("{}: {x}", path.display())),
        }
    }
    if !missions.is_empty() {
        // validated together; if the set has errors, load them one by one so one broken file does not hold up the rest
        match e.gameplay.state.add_missions(missions.clone()) {
            Ok(w) => {
                warnings.extend(w);
                loaded.extend(mission_paths);
            }
            Err(_) => {
                for (mi, p) in missions.into_iter().zip(mission_paths) {
                    match e.gameplay.state.add_missions(vec![mi]) {
                        Ok(w) => {
                            warnings.extend(w);
                            loaded.push(p);
                        }
                        Err(x) => errors.push(format!("{p}: {x}")),
                    }
                }
            }
        }
    }
    for x in &errors {
        e.console.print(format!("gameplay: {x}"));
    }
    if !loaded.is_empty() {
        e.console.print(format!("gameplay: loaded {}", loaded.join(", ")));
        let t = e.time;
        e.agent.emit(t, "gameplay_reloaded", json!({"files": loaded, "errors": errors, "warnings": warnings}));
    }
    if force {
        e.gameplay.load_errors.clear();
    }
    e.gameplay.load_errors.retain(|x| !read.iter().any(|p| x.starts_with(p.as_str())));
    e.gameplay.load_errors.extend(errors.iter().cloned());
    json!({"loaded": loaded, "errors": errors, "warnings": warnings})
}

/// The world as the gameplay systems see it this frame.
struct Frame {
    actors: Vec<ActorView>,
    /// Engine events since the last update (only the update itself takes them).
    events: Vec<GameEvent>,
    actions: Vec<String>,
    player: [f64; 3],
    yaw: f64,
    crouch: bool,
    run: bool,
    in_vehicle: bool,
    speed: f64,
    light: f64,
    time_of_day: f64,
    day: f64,
}

/// Take in the engine events since the last look. The gameplay's own events are skipped: it knows
/// them already (`Gameplay::carry` keeps the ones its missions have not seen).
fn pull(e: &mut Engine) {
    let mut events = vec![];
    for (kind, data) in e.agent.events_from(e.gameplay.seen_seq) {
        match kind.as_str() {
            // a script's emit("job_taken", ...) is the game event "job_taken"
            "script_event" => {
                if let Some(n) = data.get("name").and_then(|n| n.as_str()) {
                    events.push(GameEvent::new(n, data.get("data").cloned().unwrap_or(Value::Null)));
                }
            }
            // a cutscene that ends finishes the mission's cinematic node of the same name
            "cutscene_finished" => {
                events.push(GameEvent::new("cinematic_finished", json!({"name": data.get("name").cloned().unwrap_or(Value::Null)})));
                events.push(GameEvent::new(&kind, data));
            }
            "console" | "settings_changed" | "screenshot" => {}
            _ => events.push(GameEvent::new(&kind, data)),
        }
    }
    e.gameplay.seen_seq = e.agent.next_seq();
    let host = &mut e.gameplay;
    host.inbox.extend(events);
    let extra = host.inbox.len().saturating_sub(4096);
    host.inbox.drain(..extra);
}

fn frame(e: &mut Engine) -> Frame {
    let p = e.player_local();
    let player = [p.x, p.y, p.z];
    let mut actors: Vec<ActorView> = {
        let c = e.scripts.ctx.borrow();
        c.entities
            .iter()
            .filter(|x| !x.tags.is_empty() && x.body.is_empty())
            .filter_map(|x| {
                let wp = crate::agent::entity_pos(e, x);
                let pos = [wp.x as f64, wp.y as f64, wp.z as f64];
                (gameplay::dist2d(pos, player) <= ACTOR_RANGE).then(|| ActorView { id: x.id, pos, yaw: x.rotation[0] as f64, tags: x.tags.clone(), name: x.name.clone() })
            })
            .collect()
    };
    if actors.len() > MAX_ACTORS {
        actors.sort_by(|a, b| gameplay::dist2d(a.pos, player).total_cmp(&gameplay::dist2d(b.pos, player)));
        actors.truncate(MAX_ACTORS);
    }
    let actions: Vec<String> = e.scripts.ctx.borrow().actions.iter().filter(|(_, v)| **v > 0.5).map(|(k, _)| k.clone()).collect();
    let speed = e.player.vel.length();
    let sun = e.scripts.ctx.borrow().phys.sun_elevation;
    let light = ((sun + 6.0) / 30.0).clamp(0.05, 1.0);
    Frame {
        actors,
        events: vec![],
        actions,
        player,
        yaw: e.yaw_deg() as f64,
        crouch: e.input.crouch,
        run: e.input.run,
        in_vehicle: e.vehicles.driving.is_some(),
        speed,
        light,
        time_of_day: e.tod_exact,
        day: e.day as f64,
    }
}

/// Line of sight over the terrain between two points (eye height added).
fn terrain_los(e: &Engine, a: [f64; 3], b: [f64; 3]) -> bool {
    let o = glam::Vec3::new(a[0] as f32, a[1] as f32 + 1.6, a[2] as f32);
    let t = glam::Vec3::new(b[0] as f32, b[1] as f32 + 1.2, b[2] as f32);
    let d = t - o;
    let len = d.length();
    if len < 0.5 {
        return true;
    }
    crate::agent::ray_terrain(e, o, d / len, len).is_none()
}

/// Once per engine update.
pub fn tick(e: &mut Engine, dt: f32) {
    // the game folder's definitions and missions, at start and whenever a file changes
    e.gameplay.reload_in -= dt as f64;
    if e.gameplay.reload_in <= 0.0 {
        e.gameplay.reload_in = RELOAD_SECONDS;
        reload(e, false);
    }
    if !e.gameplay.in_use() {
        e.gameplay.seen_seq = e.agent.next_seq();
        e.gameplay.inbox.clear();
        return;
    }
    if !e.gameplay.actions_defined {
        e.gameplay.actions_defined = true;
        for (name, keys, doc) in DIALOGUE_ACTIONS {
            if !e.input_map.custom.contains_key(*name) {
                let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
                if let Err(x) = e.input_map.define(name, &keys, doc) {
                    e.console.print(format!("gameplay: action {name}: {x}"));
                }
            }
        }
    }
    pull(e);
    let mut f = frame(e);
    f.events = std::mem::take(&mut e.gameplay.inbox);
    let pressed: Vec<String> = f.actions.iter().filter(|a| !e.gameplay.prev_actions.contains(a)).cloned().collect();
    let mut out = Out::default();
    // the host is taken out while the rules run, so sight lines and script conditions can read the engine
    let mut host = std::mem::take(&mut e.gameplay);
    {
        let eng: &Engine = e;
        let eval = |src: &str| eng.scripts.eval_bool(src);
        let los = |a: [f64; 3], b: [f64; 3]| terrain_los(eng, a, b);
        let view = WorldView {
            time: host.state.time,
            time_of_day: f.time_of_day,
            day: f.day,
            player_pos: f.player,
            player_yaw: f.yaw,
            player_crouched: f.crouch,
            player_running: f.run,
            player_in_vehicle: f.in_vehicle,
            player_speed: f.speed,
            light: f.light,
            actors: &f.actors,
            engine_events: &f.events,
            actions: &f.actions,
            line_of_sight: Some(&los),
            eval_script: Some(&eval),
        };
        host.state.tick(dt as f64, &view, &mut out);
        // dialogue choices and skips from the keyboard or pad
        for a in &pressed {
            let _ = match a.as_str() {
                "dialogue_1" | "dialogue_2" | "dialogue_3" | "dialogue_4" => {
                    let i = (a.as_bytes()[9] - b'1') as usize;
                    host.state.with_missions(|ms, g| ms.choose(None, i, g, &view, &mut out)).map(|_| ())
                }
                "dialogue_skip" => host.state.with_missions(|ms, g| ms.skip(None, g, &view, &mut out)),
                "mission_retry" => match host.state.missions.retry_offer(host.state.time, RETRY_SECONDS).map(String::from) {
                    Some(id) => host.state.with_missions(|ms, g| ms.retry(&id, g, &view, &mut out)).map(|_| ()),
                    None => Ok(()),
                },
                _ => Ok(()),
            };
        }
        host.state.flush_mission_ops(&view, &mut out);
        follow_up(&mut host, &view, &mut out, dt as f64);
        host.state.carry(&out);
        host.prev_actions = f.actions.clone();
    }
    e.gameplay = host;
    apply(e, out);
    e.gameplay.hud_in -= dt as f64;
    if e.gameplay.hud_in <= 0.0 {
        e.gameplay.hud_in = 0.1;
        draw_hud(e, &f);
    }
}

/// Rules that join systems together: crimes the combat system notices, money for fines and bribes,
/// the dead getting up again.
fn follow_up(host: &mut GameplayHost, view: &WorldView, out: &mut Out, dt: f64) {
    let g = &mut host.state;
    let mut i = 0;
    while i < out.events.len() {
        let ev = out.events[i].clone();
        i += 1;
        // what the combat system saw the player do may be a crime
        if matches!(ev.kind.as_str(), "weapon_fired" | "actor_damaged" | "actor_killed") && ev.data.get("by").and_then(|b| b.as_str()) == Some("player") {
            if let Some(c) = ev.data.get("crime").and_then(|c| c.as_str()) {
                let pos = ev.data.get("position").and_then(|p| serde_json::from_value::<[f64; 3]>(p.clone()).ok()).unwrap_or(view.player_pos);
                let _ = g.commit_combat_crime(c, pos, false, view, out);
            }
        }
        match ev.kind.as_str() {
            "busted" => {
                let fine = ev.data.get("fine").and_then(|f| f.as_i64()).unwrap_or(0).min(g.economy.money).max(0);
                if fine > 0 {
                    let _ = g.economy.add_money(-fine, "fine", out);
                }
                let taken: Vec<String> = g.inventory.confiscate_illegal(out).into_iter().map(|(k, n)| if n > 1 { format!("{k} x{n}") } else { k }).collect();
                let taken = if taken.is_empty() { String::new() } else { format!(". They took {}", taken.join(", ").replace('_', " ")) };
                out.effect(Effect::Toast { text: format!("Busted. Fine ${fine}{taken}"), seconds: 5.0 });
            }
            // officers chase whom they see, search where they lost them, and go home in the end
            "player_spotted" => police(out, json!({"follow": "player", "distance": 1.5})),
            "search_started" => {
                if let Some(p) = ev.data.get("position").and_then(|p| serde_json::from_value::<[f64; 3]>(p.clone()).ok()) {
                    let r = ev.data.get("radius").and_then(|r| r.as_f64()).unwrap_or(40.0);
                    police(out, json!({"wander": r.clamp(10.0, 200.0), "center": [p[0], p[2]]}));
                }
            }
            "police_dispatched" => host.recall = None,
            "wanted_cleared" => {
                host.recall = Some(RECALL_SECONDS);
                police(out, json!({"wander": 80.0}));
            }
            "mission_failed" => {
                let reason = ev.data.get("reason").and_then(|r| r.as_str()).unwrap_or("Mission failed");
                let hint = if ev.data.get("can_retry").and_then(|r| r.as_bool()) == Some(true) { "  {mission_retry} Try again" } else { "" };
                out.effect(Effect::Toast { text: format!("Mission failed: {reason}{hint}"), seconds: 8.0 });
            }
            "mission_completed" => {
                let t = ev.data.get("title").and_then(|r| r.as_str()).unwrap_or("Mission");
                out.effect(Effect::Toast { text: format!("{t} complete{}", reward_text(&ev.data["rewards"], g)), seconds: 6.0 });
            }
            "mission_started" => {
                let t = ev.data.get("title").and_then(|r| r.as_str()).unwrap_or("Mission");
                out.effect(Effect::Toast { text: t.to_string(), seconds: 3.0 });
            }
            "level_up" => {
                let l = ev.data.get("level").and_then(|r| r.as_u64()).unwrap_or(0);
                out.effect(Effect::Toast { text: format!("Level {l}"), seconds: 3.0 });
            }
            "text_received" => {
                let from = ev.data.get("from").and_then(|r| r.as_str()).unwrap_or("");
                out.effect(Effect::Toast { text: format!("New message from {from}"), seconds: 3.0 });
            }
            "call_incoming" => {
                let from = ev.data.get("name").and_then(|r| r.as_str()).unwrap_or("Somebody");
                out.effect(Effect::Toast { text: format!("{from} is calling"), seconds: 4.0 });
            }
            "purchase_failed" | "property_purchase_failed" => {
                if let Some(why) = ev.data.get("reason").or(ev.data.get("error")).and_then(|r| r.as_str()) {
                    let mut c = why.chars();
                    let why: String = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
                    out.effect(Effect::Toast { text: why, seconds: 3.0 });
                }
            }
            // a mission cinematic node plays the cutscene of the same name, when there is one
            "cinematic_started" => {
                if let Some(name) = ev.data.get("name").and_then(|n| n.as_str()).filter(|n| !n.is_empty()) {
                    out.effect(Effect::Call { method: "cutscene_play".into(), params: json!({"name": name, "if_exists": true}) });
                }
            }
            "actor_killed" => {
                if let Some(id) = ev.data.get("id").and_then(|i| i.as_u64()) {
                    // the body falls over and stops walking
                    out.effect(Effect::Call { method: "update_entities".into(), params: json!({"filter": {"ids": [id]}, "set": {"dynamic": true}}) });
                    out.effect(Effect::Call { method: "npc_behave".into(), params: json!({"id": id, "stop": true}) });
                }
            }
            _ => {}
        }
        if i > 4096 {
            break;
        }
    }
    // the officers go home once the player has been left alone for a while
    if host.state.law.wanted_level() > 0 {
        host.recall = None;
    } else if let Some(t) = host.recall.as_mut() {
        *t -= dt;
        if *t <= 0.0 {
            host.recall = None;
            out.effect(Effect::Call { method: "delete_entities".into(), params: json!({"filter": {"tag": RESPONSE_TAG}}) });
        }
    }
    // death is read from the state, not from its event, so a game saved while dead goes on too
    if !host.state.combat.player.dead {
        host.dead_for = None;
    } else {
        let t = host.dead_for.get_or_insert(0.0);
        *t += dt;
        if *t >= RESPAWN_SECONDS {
            host.dead_for = None;
            let _ = host.state.call_op("combat_respawn", &json!({}), view, out);
        }
    }
}

/// Tell the officers sent after the player what to do. None may be around: that is no error.
fn police(out: &mut Out, mut order: Value) {
    order["tag"] = json!(RESPONSE_TAG);
    out.effect(Effect::Call { method: "npc_behave".into(), params: order });
}

/// "  +$800  +120 XP  Lockpick x2" for the message at the end of a mission.
fn reward_text(r: &Value, g: &Gameplay) -> String {
    let mut t = String::new();
    match r["money"].as_i64() {
        Some(m) if m > 0 => t += &format!("  +${m}"),
        Some(m) if m < 0 => t += &format!("  -${}", m.unsigned_abs()),
        _ => {}
    }
    if let Some(x) = r["xp"].as_u64().filter(|x| *x > 0) {
        t += &format!("  +{x} XP");
    }
    for group in ["items", "weapons", "properties"] {
        for (id, n) in r[group].as_object().into_iter().flatten() {
            let name = match group {
                "items" => g.inventory.defs.get(id).map(|d| d.name.clone()),
                "weapons" => g.combat.weapons.get(id).map(|d| d.name.clone()),
                _ => g.property.defs.get(id).map(|d| d.name.clone()),
            };
            let name = name.filter(|n| !n.is_empty()).unwrap_or_else(|| id.replace('_', " "));
            let n = n.as_u64().unwrap_or(1);
            t += &if n > 1 { format!("  {name} x{n}") } else { format!("  {name}") };
        }
    }
    t
}

/// Carry out effects and report events.
fn apply(e: &mut Engine, out: Out) {
    // engine events up to here are read before the gameplay's own are added and skipped
    pull(e);
    let now = e.time;
    for ev in out.events {
        e.agent.emit(now, &ev.kind, ev.data);
    }
    e.gameplay.seen_seq = e.agent.next_seq();
    for fx in out.effects {
        let r: Result<(), String> = match fx {
            Effect::Toast { text, seconds } => e.game_ui.toast(&text, seconds).map(|_| ()),
            Effect::Ui { id, fields } => e.game_ui.show(&id, &fields),
            Effect::UiRemove { prefix } => {
                e.game_ui.widgets.retain(|k, _| !k.starts_with(&prefix));
                Ok(())
            }
            Effect::Call { method, params } => {
                if method == "cutscene_play" && params.get("if_exists").is_some() {
                    let name = params["name"].as_str().unwrap_or("");
                    if e.cinematic.list().iter().any(|n| n == name) {
                        crate::tools::call(e, "cutscene_play", &json!({"name": name})).map(|_| ()).map_err(|x| format!("cutscene_play: {x}"))
                    } else {
                        Ok(())
                    }
                } else if params.get("tag").and_then(|t| t.as_str()) == Some(RESPONSE_TAG) && !e.scripts.ctx.borrow().entities.iter().any(|x| x.tags.iter().any(|t| t == RESPONSE_TAG)) {
                    Ok(()) // no officer is around to be told
                } else if method.starts_with("mission") || method == "batch" {
                    Err(format!("'{method}' cannot be called from a gameplay action"))
                } else {
                    crate::tools::call(e, &method, &params).map(|_| ()).map_err(|x| format!("{method}: {x}"))
                }
            }
            Effect::Script { source } => crate::tools::call(e, "run_script", &json!({"source": source})).map(|_| ()).map_err(|x| x.to_string()),
            Effect::Save { slot } => crate::savegame::save(e, &slot, "checkpoint").map(|_| ()),
            Effect::Sound { name, position } => {
                let mut p = json!({"sound": name});
                if let Some(pos) = position {
                    p["position"] = json!(pos);
                }
                crate::tools::call(e, "play_sound", &p).map(|_| ()).map_err(|x| x.to_string())
            }
            Effect::Teleport { position } => {
                crate::tools::call(e, "set_camera", &json!({"x": position[0], "z": position[2]})).map(|_| ()).map_err(|x| x.to_string())
            }
        };
        if let Err(x) = r {
            e.console.print(format!("gameplay: {x}"));
            let t = e.time;
            e.agent.emit(t, "action_failed", json!({"error": x}));
        }
    }
}

/// The gameplay HUD: objective (top right), money and wanted level (top right, under it),
/// dialogue with choices (bottom), the interaction prompt (centre), activity progress.
fn draw_hud(e: &mut Engine, f: &Frame) {
    let want = hud_widgets(&e.gameplay, f);
    // replace only what changed, remove what is gone
    let stale: Vec<String> = e.game_ui.widgets.keys().filter(|k| k.starts_with("hud.") && !want.contains_key(*k)).cloned().collect();
    for k in stale {
        e.game_ui.widgets.remove(&k);
    }
    for (id, fields) in want {
        let _ = e.game_ui.show(&id, &fields);
    }
}

/// The HUD widgets (game_ui fields by id) for the current game state.
fn hud_widgets(host: &GameplayHost, f: &Frame) -> BTreeMap<String, Value> {
    let mut want: BTreeMap<String, Value> = BTreeMap::new();
    if host.hud {
        let g = &host.state;
        let view = WorldView { player_pos: f.player, time_of_day: f.time_of_day, day: f.day, actors: &f.actors, ..WorldView::empty() };
        // money and wanted level
        let w = g.law.wanted_level();
        let mut status = format!("${}", g.economy.money);
        if w > 0 {
            status.push_str(&format!("   WANTED {w}/{}", gameplay::law::MAX_WANTED));
        }
        want.insert("hud.status".into(), json!({"kind": "text", "anchor": "top_right", "offset": [-24, 24], "text": status, "scale": 1.3, "color": if w > 0 { "#ff6a5a" } else { "#b8f07a" }, "layer": 50}));
        if let Some(h) = g.missions.hud(g, &view) {
            let mut lines = vec![h["title"].as_str().unwrap_or("").to_uppercase()];
            if let Some(o) = h["objective"].as_str() {
                lines.push(o.to_string());
            }
            for gl in h["goals"].as_array().into_iter().flatten() {
                if gl["met"].as_bool() == Some(true) {
                    continue;
                }
                let mut s = format!("- {}", gl["text"].as_str().unwrap_or(""));
                if let (Some(c), Some(of)) = (gl["count"].as_u64(), gl["of"].as_u64()) {
                    s.push_str(&format!(" {c}/{of}"));
                }
                if let Some(d) = gl["distance"].as_f64() {
                    s.push_str(&format!("  {:.0} m", d));
                }
                if gl["optional"].as_bool() == Some(true) {
                    s.push_str(" (bonus)");
                }
                lines.push(s);
            }
            if let Some(t) = h["time_left"].as_f64() {
                lines.push(format!("{}:{:02}", (t as u64) / 60, (t as u64) % 60));
            }
            if h["type"] == "objective" || h.get("time_left").is_some() {
                want.insert(
                    "hud.objective".into(),
                    json!({"kind": "text", "anchor": "top_right", "offset": [-24, 64], "text": lines.join("\n"), "scale": 1.0, "background": "#0f1626c0", "layer": 50}),
                );
            }
            if let Some(line) = h["line"].as_str() {
                let speaker = h["speaker"].as_str().unwrap_or("");
                let mut t = if speaker.is_empty() { line.to_string() } else { format!("{speaker}: {line}") };
                for c in h["choices"].as_array().into_iter().flatten() {
                    let i = c["index"].as_u64().unwrap_or(0);
                    if i < 4 {
                        t.push_str(&format!("\n{{dialogue_{}}} {}", i + 1, c["text"].as_str().unwrap_or("")));
                    }
                }
                want.insert("hud.dialogue".into(), json!({"kind": "text", "anchor": "bottom", "offset": [0, -140], "text": t, "scale": 1.15, "background": "#0f1626d8", "layer": 60}));
            } else if let Some(cs) = h["choices"].as_array() {
                let t: Vec<String> = cs.iter().filter(|c| c["index"].as_u64().unwrap_or(9) < 4).map(|c| format!("{{dialogue_{}}} {}", c["index"].as_u64().unwrap_or(0) + 1, c["text"].as_str().unwrap_or(""))).collect();
                want.insert("hud.dialogue".into(), json!({"kind": "text", "anchor": "bottom", "offset": [0, -140], "text": t.join("\n"), "scale": 1.15, "background": "#0f1626d8", "layer": 60}));
            }
        }
        if let Some((_, prompt, hold)) = g.interact.focus() {
            let mut t = prompt;
            if hold > 0.0 && hold < 1.0 {
                t.push_str(&format!("  {:.0}%", hold * 100.0));
            }
            want.insert("hud.prompt".into(), json!({"kind": "text", "anchor": "center", "offset": [0, 80], "text": t, "scale": 1.1, "background": "#0f1626b0", "layer": 55}));
        }
        if let Some(a) = g.activities.hud(&view) {
            let t = a.get("text").and_then(|t| t.as_str()).map(String::from).unwrap_or_else(|| a.to_string());
            want.insert("hud.activity".into(), json!({"kind": "text", "anchor": "top", "offset": [0, 24], "text": t, "scale": 1.1, "background": "#0f1626c0", "layer": 50}));
        }
        let hp = g.combat.player.health;
        let max = g.combat.player.max_health.max(1.0);
        if hp < max {
            want.insert("hud.health".into(), json!({"kind": "bar", "anchor": "bottom_left", "offset": [24, -24], "size": [260, 16], "value": hp, "max": max, "color": "#d04040", "text": "Health", "layer": 50}));
        }
    }
    want
}

// ------------------------------------------------------------------ saves and scenes

pub fn save(e: &Engine) -> Value {
    if !e.gameplay.in_use() {
        return Value::Null;
    }
    serde_json::to_value(&e.gameplay.state).unwrap_or(Value::Null)
}

pub fn load(e: &mut Engine, v: &Value) -> Result<(), String> {
    if v.is_null() {
        return Ok(());
    }
    let mut g: Gameplay = serde_json::from_value(v.clone()).map_err(|x| format!("gameplay: {x}"))?;
    if g.economy.start_money.is_none() {
        // a save from before it was recorded: the definitions must not reset the money
        g.economy.start_money = e.gameplay.state.economy.start_money;
    }
    let host = &mut e.gameplay;
    host.state = g;
    host.dead_for = None;
    host.recall = None;
    host.inbox.clear();
    // the game's files are applied again on the next update, so a save made before they were edited
    // plays with the current missions and definitions
    host.loaded.clear();
    host.reload_in = 0.0;
    Ok(())
}

// ------------------------------------------------------------------ scripts

/// What scripts can read about the game this frame (refreshed before scripts run).
pub fn script_mirror(e: &Engine) -> Value {
    if !e.gameplay.in_use() {
        return Value::Null;
    }
    let g = &e.gameplay.state;
    let w = WorldView::empty();
    json!({
        "vars": g.vars,
        "money": g.economy.money,
        "wanted": g.law.wanted_level(),
        "items": g.inventory.items,
        "level": g.progression.level,
        "health": g.combat.player.health,
        "missions": g.missions.defs.keys().map(|k| (k.clone(), json!(g.missions.state_of(k, g, &w)))).collect::<serde_json::Map<_, _>>(),
        "focus": g.missions.focus,
    })
}

/// Requests scripts queued with game(op, map), set_var, mission_start...: carried out after the scripts ran.
pub fn script_requests(e: &mut Engine) {
    let reqs = std::mem::take(&mut e.scripts.ctx.borrow_mut().game_requests);
    for (op, params) in reqs {
        let r = run_op(e, &op, &params);
        if let Err(x) = r {
            e.console.print(format!("[script] game({op}): {x}"));
        }
    }
}

/// Run a gameplay operation, mission call or variable change from a tool or a script.
fn run_op(e: &mut Engine, op: &str, p: &Value) -> Result<Value, String> {
    on_host(e, |host, view, out| {
        let r = match op {
            "set_var" => {
                let var = p["var"].as_str().ok_or("set_var needs var")?;
                let a = gameplay::Action::Set { var: var.into(), value: p.get("value").cloned().unwrap_or(Value::Bool(true)) };
                host.state.run_actions(&[a], view, out);
                Ok(json!({"var": var, "value": host.state.vars.get(var)}))
            }
            "actions" => {
                let acts: Vec<gameplay::Action> = serde_json::from_value(p["actions"].clone()).map_err(|x| format!("actions: {x}"))?;
                host.state.run_actions(&acts, view, out);
                Ok(json!({"ran": acts.len()}))
            }
            "mission_start" => host.state.with_missions(|ms, g| ms.start(p["id"].as_str().unwrap_or(""), g, view, out, 0)).map(|_| json!({})),
            "mission_choose" => host.state.with_missions(|ms, g| ms.choose(p["id"].as_str(), p["index"].as_u64().unwrap_or(0) as usize, g, view, out)),
            "mission_stop" => {
                host.state.missions.stop(p["id"].as_str().unwrap_or(""), out);
                Ok(json!({}))
            }
            _ => host.state.call_op(op, p, view, out),
        };
        host.state.flush_mission_ops(view, out);
        r
    })
}

/// Run something on the game state with the world as it is now, then report and carry out what it
/// did. Events it raises also reach the missions, on the next update.
fn on_host<R>(e: &mut Engine, run: impl FnOnce(&mut GameplayHost, &WorldView, &mut Out) -> R) -> R {
    let f = frame(e);
    let mut out = Out::default();
    let mut host = std::mem::take(&mut e.gameplay);
    let r = {
        let eng: &Engine = e;
        let eval = |src: &str| eng.scripts.eval_bool(src);
        let los = |a: [f64; 3], b: [f64; 3]| terrain_los(eng, a, b);
        let view = WorldView {
            time: host.state.time,
            time_of_day: f.time_of_day,
            day: f.day,
            player_pos: f.player,
            player_yaw: f.yaw,
            player_crouched: f.crouch,
            player_running: f.run,
            player_in_vehicle: f.in_vehicle,
            player_speed: f.speed,
            light: f.light,
            actors: &f.actors,
            engine_events: &[],
            actions: &f.actions,
            line_of_sight: Some(&los),
            eval_script: Some(&eval),
        };
        let r = run(&mut host, &view, &mut out);
        follow_up(&mut host, &view, &mut out, 0.0);
        host.state.carry(&out);
        r
    };
    e.gameplay = host;
    apply(e, out);
    r
}

// ------------------------------------------------------------------ tools

fn ops_tool(e: &mut Engine, name: &str, p: &Value) -> Result<Value, String> {
    run_op(e, name, p)
}

fn mission_arg(e: &Engine, p: &Value) -> Result<gameplay::mission::Mission, String> {
    if let Some(m) = p.get("mission").filter(|m| m.is_object()) {
        return gameplay::mission::Mission::parse(m);
    }
    let id = p["id"].as_str().ok_or("pass the mission as 'mission' (JSON) or the id of a loaded mission as 'id'")?;
    e.gameplay.state.missions.defs.get(id).cloned().ok_or_else(|| format!("no mission '{id}' (missions: {:?})", e.gameplay.state.missions.defs.keys().collect::<Vec<_>>()))
}

fn save_mission_file(e: &Engine, m: &gameplay::mission::Mission) -> Result<String, String> {
    std::fs::create_dir_all(&e.gameplay.missions_dir).map_err(|x| x.to_string())?;
    let path = e.gameplay.missions_dir.join(format!("{}.json", m.id));
    let text = serde_json::to_string_pretty(m).map_err(|x| x.to_string())?;
    std::fs::write(&path, text).map_err(|x| format!("{}: {x}", path.display()))?;
    Ok(path.display().to_string())
}

fn with_view<R>(e: &mut Engine, f: impl FnOnce(&mut Gameplay, &WorldView, &mut Out) -> R) -> R {
    on_host(e, |host, view, out| {
        let r = f(&mut host.state, view, out);
        host.state.flush_mission_ops(view, out);
        r
    })
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, arr, boolean, int, num, obj, string, vec3, Tool};
    let mut v = vec![
        Tool::new("create_mission", "missions", "Add or replace a mission from its JSON graph (nodes: objective, dialogue, branch, action, wait, checkpoint, cinematic, random, fail, end). It is validated first: errors refuse it, warnings come back. With save: true it is also written to missions/<id>.json, which the engine reloads whenever the file changes. See docs/MISSIONS.md for the format.")
            .param(obj("mission", "The mission graph: {id, title, start, nodes: {name: {type, ...}}, requires?, start_when?, fail_if?, time_limit?, on_start?, on_complete?, on_fail?}.").req())
            .param(boolean("save", "Also write missions/<id>.json (default false)."))
            .returns("{id, nodes, endings, warnings, path?}")
            .run(|e, p| {
                let m = gameplay::mission::Mission::parse(&p["mission"])?;
                let w = e.gameplay.state.add_missions(vec![m.clone()])?;
                let report = gameplay::validate::validate(&m, &e.gameplay.state);
                let mut r = json!({"id": m.id, "nodes": m.nodes.len(), "endings": report.endings, "warnings": w});
                if p["save"].as_bool() == Some(true) {
                    let path = save_mission_file(e, &m)?;
                    let mt = file_mtime(Path::new(&path));
                    if let Some(mt) = mt {
                        e.gameplay.loaded.insert(PathBuf::from(&path), mt);
                    }
                    r["path"] = json!(path);
                }
                Ok(r)
            }),
        Tool::new("update_mission", "missions", "Change part of a loaded mission: replace or add nodes (a node set to null is removed) and top-level fields such as title, start, requires or time_limit. Validated like create_mission.")
            .param(string("id", "The mission.").req())
            .param(obj("nodes", "Nodes to add or replace, by name; null removes one."))
            .param(obj("set", "Top-level fields to replace, for example {\"title\": \"...\", \"time_limit\": 300}."))
            .param(boolean("save", "Also write missions/<id>.json."))
            .returns("{id, nodes, warnings, path?}")
            .run(|e, p| {
                let id = p["id"].as_str().unwrap_or("");
                let cur = e.gameplay.state.missions.defs.get(id).cloned().ok_or_else(|| format!("no mission '{id}'"))?;
                let mut v = serde_json::to_value(&cur).map_err(|x| x.to_string())?;
                if let Some(ns) = p["nodes"].as_object() {
                    for (k, n) in ns {
                        if n.is_null() {
                            v["nodes"].as_object_mut().map(|o| o.remove(k));
                        } else {
                            v["nodes"][k] = n.clone();
                        }
                    }
                }
                if let Some(s) = p["set"].as_object() {
                    for (k, x) in s {
                        if k == "id" || k == "nodes" {
                            return Err(format!("set cannot change '{k}'"));
                        }
                        v[k] = x.clone();
                    }
                }
                let m = gameplay::mission::Mission::parse(&v)?;
                let w = e.gameplay.state.add_missions(vec![m.clone()])?;
                let mut r = json!({"id": m.id, "nodes": m.nodes.len(), "warnings": w});
                if p["save"].as_bool() == Some(true) {
                    r["path"] = json!(save_mission_file(e, &m)?);
                }
                Ok(r)
            }),
        Tool::new("validate_mission", "missions", "Check a mission without loading it (pass 'mission') or a loaded one (pass 'id'): broken links, unreachable nodes, dead ends and loops with no way out, goals that can never be met, unknown items, factions, weapons or missions, endings.")
            .param(obj("mission", "A mission graph."))
            .param(string("id", "A loaded mission."))
            .returns("{ok, errors, warnings, nodes, endings, unreachable, dead_ends}")
            .run(|e, p| {
                let m = mission_arg(e, p)?;
                Ok(serde_json::to_value(gameplay::validate::validate(&m, &e.gameplay.state)).unwrap_or_default())
            }),
        Tool::new("simulate_player", "missions", "Play a mission automatically down every branch, headless and in moments: every dialogue choice, random pick, alternative goal, timeout and world-dependent branch, standing in for the world (walking to markers, events, kills). Reports each path's choices, nodes, outcome, money and items, which endings were reached, node and choice coverage, and stuck paths. With campaign: true plays every loaded mission in the order their requirements allow. With live: true it plays the mission for real in the running engine instead (teleporting to goals) and returns at once; watch with mission_state and poll_events.")
            .param(obj("mission", "A mission graph to test (not loaded)."))
            .param(string("id", "A loaded mission."))
            .param(boolean("campaign", "Play every loaded mission in dependency order."))
            .param(boolean("live", "Play it in the running engine (auto-player)."))
            .param(arr("choices", "live: the dialogue choices to take, in order (then the first offered)."))
            .param(int("max_paths", "Paths to explore at most (default 256).").range(1.0, 5000.0))
            .param(int("max_steps", "Steps per path at most (default 500).").range(10.0, 100000.0))
            .returns("{ok, paths, endings_reached, endings_unreached, node_coverage, choice_coverage, issues}")
            .run(|e, p| {
                let mut opts = gameplay::simulate::SimOptions::default();
                if let Some(n) = p["max_paths"].as_u64() {
                    opts.max_paths = n as usize;
                }
                if let Some(n) = p["max_steps"].as_u64() {
                    opts.max_steps = n as usize;
                }
                if p["campaign"].as_bool() == Some(true) {
                    return Ok(gameplay::simulate::simulate_campaign(&e.gameplay.state, &opts));
                }
                let m = mission_arg(e, p)?;
                if p["live"].as_bool() == Some(true) {
                    let choices: Vec<usize> = p["choices"].as_array().map(|a| a.iter().filter_map(|x| x.as_u64().map(|x| x as usize)).collect()).unwrap_or_default();
                    if !e.gameplay.state.missions.defs.contains_key(&m.id) {
                        e.gameplay.state.add_missions(vec![m.clone()])?;
                    }
                    let id = m.id.clone();
                    with_view(e, |g, view, out| g.with_missions(|ms, g| ms.start_opts(&id, g, view, out, 0, true, gameplay::mission::AutoPlay::On, choices)))?;
                    return Ok(json!({"live": true, "id": m.id, "note": "the auto-player runs as the engine updates; read mission_state or poll_events for mission_completed / mission_failed"}));
                }
                Ok(serde_json::to_value(gameplay::simulate::simulate(&m, &e.gameplay.state, &opts)).unwrap_or_default())
            }),
        Tool::new("list_missions", "missions", "Every loaded mission with its state (available, locked, active, done, failed), title, category and size, plus the journal.")
            .returns("{missions: [{id, title, description, category, giver, state, outcome, nodes, start_at (where its marker is, or null), can_retry}], active, focus, journal, load_errors}")
            .run(|e, _| {
                let g = &e.gameplay.state;
                let w = WorldView::empty();
                Ok(json!({
                    "missions": g.missions.defs.values().map(|d| json!({"id": d.id, "title": d.display_title(), "category": d.category, "giver": d.giver, "state": g.missions.state_of(&d.id, g, &w), "outcome": g.missions.outcome(&d.id), "nodes": d.nodes.len(), "description": d.description, "start_at": d.start_when.as_ref().and_then(|c| c.place()).and_then(|p| p.0), "can_retry": g.missions.failed.get(&d.id).is_some_and(|f| f.retry.is_some())})).collect::<Vec<_>>(),
                    "active": g.missions.active.keys().collect::<Vec<_>>(),
                    "focus": g.missions.focus,
                    "journal": g.missions.journal.iter().rev().take(30).collect::<Vec<_>>(),
                    "load_errors": e.gameplay.load_errors,
                }))
            }),
        Tool::new("get_mission", "missions", "A loaded mission's whole graph as JSON (what create_mission takes).")
            .param(string("id", "The mission.").req())
            .returns("{mission}")
            .run(|e, p| Ok(json!({"mission": mission_arg(e, p)?}))),
        Tool::new("delete_mission", "missions", "Unload a mission (and stop it if it runs). With file: true also delete missions/<id>.json.")
            .param(string("id", "The mission.").req())
            .param(boolean("file", "Also delete the file."))
            .returns("{removed, file_removed}")
            .run(|e, p| {
                let id = p["id"].as_str().unwrap_or("");
                let removed = e.gameplay.state.missions.remove(id);
                let mut file_removed = false;
                if p["file"].as_bool() == Some(true) {
                    gameplay::check_id("mission", id)?;
                    let path = e.gameplay.missions_dir.join(format!("{id}.json"));
                    file_removed = std::fs::remove_file(&path).is_ok();
                    e.gameplay.loaded.remove(&path);
                    e.gameplay.mission_files.remove(&path);
                }
                Ok(json!({"removed": removed, "file_removed": file_removed}))
            }),
        Tool::new("start_mission", "missions", "Start a mission now (it must be available unless force: true). autoplay: true lets the engine play it (teleporting to goals, taking 'choices' in order).")
            .param(string("id", "The mission.").req())
            .param(boolean("force", "Start even if it is locked or done."))
            .param(boolean("autoplay", "The engine plays it."))
            .param(arr("choices", "autoplay: dialogue choices to take, in order."))
            .returns("{id, node}")
            .run(|e, p| {
                let id = p["id"].as_str().unwrap_or("").to_string();
                let auto = if p["autoplay"].as_bool() == Some(true) { gameplay::mission::AutoPlay::On } else { gameplay::mission::AutoPlay::Off };
                let choices: Vec<usize> = p["choices"].as_array().map(|a| a.iter().filter_map(|x| x.as_u64().map(|x| x as usize)).collect()).unwrap_or_default();
                let force = p["force"].as_bool() == Some(true);
                with_view(e, |g, view, out| g.with_missions(|ms, g| ms.start_opts(&id, g, view, out, 0, force, auto, choices)))?;
                let node = e.gameplay.state.missions.active.get(&id).map(|r| r.node.clone());
                Ok(json!({"id": id, "node": node, "state": if node.is_some() { "active" } else { "finished" }}))
            }),
        Tool::new("stop_mission", "missions", "Stop a running mission without completing or failing it.")
            .param(string("id", "The mission.").req())
            .returns("{}")
            .run(|e, p| {
                let id = p["id"].as_str().unwrap_or("").to_string();
                with_view(e, |g, _, out| g.missions.stop(&id, out));
                Ok(json!({}))
            }),
        Tool::new("retry_mission", "missions", "Start a failed (or running) mission again from its last checkpoint, restoring the game state saved there (money, items, variables...).")
            .param(string("id", "The mission.").req())
            .returns("{id, node}")
            .run(|e, p| {
                let id = p["id"].as_str().unwrap_or("").to_string();
                let node = with_view(e, |g, view, out| g.with_missions(|ms, g| ms.retry(&id, g, view, out)))?;
                Ok(json!({"id": id, "node": node}))
            }),
        Tool::new("mission_choose", "missions", "Pick a dialogue choice (the index as mission_state lists the choices) in the mission waiting for one (or 'id'). The player does the same with keys 1-4 or the d-pad.")
            .param(int("index", "Choice index, from 0.").req().min(0.0))
            .param(string("id", "The mission (default: the one waiting)."))
            .returns("{mission, node}")
            .run(|e, p| run_op(e, "mission_choose", p)),
        Tool::new("mission_skip", "missions", "Skip the current dialogue line, wait or cinematic of a mission (default the followed one).")
            .param(string("id", "The mission."))
            .returns("{}")
            .run(|e, p| {
                let id = p["id"].as_str().map(String::from);
                with_view(e, |g, view, out| g.with_missions(|ms, g| ms.skip(id.as_deref(), g, view, out)))?;
                Ok(json!({}))
            }),
        Tool::new("mission_state", "missions", "What the player sees of a mission: title, current node and type, objective with goals, progress, marker positions and distance, time left, the dialogue line and choices; plus the run's path and choices so far, or why it failed. Every goal has kind, met, progress (0..1), and position and distance when it is somewhere in the world.")
            .param(string("id", "The mission (default: the followed one)."))
            .returns("{id, state, hud: {title, objective, goals: [{text, kind, met, optional, progress, position?, distance?, radius?, count?, of?, seconds_left?}], marker?, distance?, progress, time_left?, time_total?, speaker?, line?, choices?}, run, outcome, failure}")
            .run(|e, p| {
                let fr = frame(e);
                let g = &e.gameplay.state;
                let view = WorldView { player_pos: fr.player, time_of_day: fr.time_of_day, actors: &fr.actors, ..WorldView::empty() };
                let id = p["id"].as_str().map(String::from).or_else(|| g.missions.focus.clone());
                let hud = id.as_ref().and_then(|i| g.missions.view_of(i, g, &view));
                let run = id.as_ref().and_then(|i| g.missions.active.get(i)).map(|r| json!({"node": r.node, "path": r.path, "choices": r.choices, "elapsed": r.elapsed, "awaiting_choice": r.awaiting_choice, "autoplay": r.autoplay, "simulated": r.simulated}));
                let state = id.as_ref().map(|i| g.missions.state_of(i, g, &view));
                Ok(json!({"id": id, "state": state, "hud": hud, "run": run, "outcome": id.as_ref().and_then(|i| g.missions.outcome(i)), "failure": id.as_ref().and_then(|i| g.missions.failed.get(i)).map(|f| json!({"reason": f.reason, "time": f.time, "attempts": f.attempts, "can_retry": f.retry.is_some(), "retry": f.retry.as_ref().map(|c| json!({"node": c.node, "name": c.name, "position": c.position}))}))}))
            }),
        Tool::new("mission_graph", "missions", "A mission's graph as a Mermaid flowchart (paste into any Mermaid viewer) or Graphviz DOT, for reviewing the flow. The visual editor is at http://127.0.0.1:7777/missions/editor.")
            .param(string("id", "The mission.").req())
            .param(string("format", "mermaid (default) or dot.").choices(&["mermaid", "dot"]))
            .returns("{text}")
            .run(|e, p| {
                let m = mission_arg(e, p)?;
                Ok(json!({"text": graph_text(&m, p["format"].as_str() == Some("dot"))}))
            }),
        Tool::new("gameplay_define", "gameplay", "Load game definitions from JSON: vars, items, shops, money, properties, progression, factions, crimes, law, stealth, weapons, combat, interactions, contacts, activities and missions (any subset; same ids replace). With file, also write gameplay/<file>.json so the game loads it on start (and reloads it when it changes).")
            .param(obj("defs", "Definitions, for example {\"items\": [{\"id\": \"keycard\", \"name\": \"Keycard\"}], \"shops\": [...], \"factions\": [...]}.").req())
            .param(string("file", "Also save as gameplay/<file>.json (letters, digits, '-', '_')."))
            .returns("{warnings, path?}")
            .run(|e, p| {
                let w = e.gameplay.state.define(&p["defs"])?;
                let mut r = json!({"warnings": w});
                if let Some(f) = p["file"].as_str() {
                    gameplay::check_id("file", f)?;
                    std::fs::create_dir_all(&e.gameplay.defs_dir).map_err(|x| x.to_string())?;
                    let path = e.gameplay.defs_dir.join(format!("{f}.json"));
                    std::fs::write(&path, serde_json::to_string_pretty(&p["defs"]).unwrap_or_default()).map_err(|x| x.to_string())?;
                    if let Some(mt) = file_mtime(&path) {
                        e.gameplay.loaded.insert(path.clone(), mt);
                    }
                    r["path"] = json!(path.display().to_string());
                }
                Ok(r)
            }),
        Tool::new("gameplay_state", "gameplay", "The whole game state: variables, money, missions and journal, inventory, properties, level and skills, reputation and factions, wanted level and police, stealth, health and weapons, interactions, phone, activities.")
            .returns("{vars, money, missions, inventory, properties, progression, reputation, law, stealth, combat, interactions, phone, activities}")
            .run(|e, _| {
                let mut v = e.gameplay.state.summary();
                v["load_errors"] = json!(e.gameplay.load_errors);
                v["hud"] = json!(e.gameplay.hud);
                Ok(v)
            }),
        Tool::new("gameplay_ids", "gameplay", "Everything a mission or definition can name, with display names: items, shops, weapons, factions, reputation axes, crimes, properties, contacts, activities, interactions, missions, skills, variables, speakers, moods and voices in use, cutscenes, the tags of the entities near the player with where they are, and the player's position. The mission editor fills its lists from it.")
            .returns("{items: [{id, name}], shops, weapons, factions, axes, crimes, properties, contacts, activities, interactions, missions, skills, vars, speakers, moods, voices, cutscenes, actors: [{tag, name, count, position}], player: [x, y, z]}")
            .run(|e, _| {
                let f = frame(e);
                let mut v = e.gameplay.state.catalog();
                // nearest entity of each tag
                let mut tags: BTreeMap<&str, (&ActorView, usize)> = BTreeMap::new();
                for a in &f.actors {
                    for t in &a.tags {
                        let x = tags.entry(t.as_str()).or_insert((a, 0));
                        x.1 += 1;
                        if gameplay::dist2d(a.pos, f.player) < gameplay::dist2d(x.0.pos, f.player) {
                            x.0 = a;
                        }
                    }
                }
                let r2 = |p: [f64; 3]| p.map(|x| (x * 100.0).round() / 100.0);
                v["actors"] = json!(tags.iter().map(|(t, (a, n))| json!({"tag": t, "name": if *n == 1 { a.name.as_str() } else { "" }, "count": n, "position": r2(a.pos)})).collect::<Vec<_>>());
                v["player"] = json!(r2(f.player));
                v["cutscenes"] = json!(e.cinematic.list());
                Ok(v)
            }),
        Tool::new("gameplay_var", "gameplay", "Read a world-state variable, or set it with value (flags are variables set to true). Missions, conditions and scripts share them.")
            .param(string("var", "Variable name.").req())
            .param(any("value", "New value (number, text, true/false)."))
            .returns("{var, value}")
            .run(|e, p| {
                if p.get("value").is_some() {
                    return run_op(e, "set_var", p);
                }
                let var = p["var"].as_str().unwrap_or("");
                Ok(json!({"var": var, "value": e.gameplay.state.vars.get(var)}))
            }),
        Tool::new("gameplay_actions", "gameplay", "Run gameplay actions now, as a mission node would: [{\"do\": \"give_item\", \"item\": \"keycard\"}, {\"do\": \"money\", \"amount\": 500}, {\"do\": \"wanted\", \"level\": 2}, ...]. See docs/GAMEPLAY.md for every action.")
            .param(arr("actions", "The actions.").req())
            .returns("{ran}")
            .run(|e, p| run_op(e, "actions", p)),
        Tool::new("gameplay_reload", "gameplay", "Load the game's gameplay/*.json and missions/*.json again (all files, or only the changed ones with changed: true). The engine also does this by itself whenever a file changes.")
            .param(boolean("changed", "Only files changed since they were loaded."))
            .returns("{loaded, errors, warnings}")
            .run(|e, p| Ok(reload(e, p["changed"].as_bool() != Some(true)))),
        Tool::new("gameplay_reset", "gameplay", "Forget the whole game state and every definition (then reload the folders unless keep_empty: true).")
            .param(boolean("keep_empty", "Do not reload the folders."))
            .returns("{}")
            .run(|e, p| {
                e.gameplay.state = Gameplay::default();
                e.gameplay.loaded.clear();
                e.gameplay.mission_files.clear();
                e.gameplay.inbox.clear();
                e.gameplay.dead_for = None;
                e.gameplay.recall = None;
                e.game_ui.widgets.retain(|k, _| !k.starts_with("hud.") && !k.starts_with("mission."));
                if p["keep_empty"].as_bool() != Some(true) {
                    reload(e, true);
                }
                Ok(json!({}))
            }),
        Tool::new("gameplay_hud", "gameplay", "Show or hide the gameplay HUD (objective, dialogue, money and wanted level, interaction prompt, activity, health). A game that draws its own can turn it off and read mission_state instead.")
            .param(boolean("on", "Show it.").req())
            .returns("{on}")
            .run(|e, p| {
                e.gameplay.hud = p["on"].as_bool().unwrap_or(true);
                Ok(json!({"on": e.gameplay.hud}))
            }),
    ];
    // every system operation becomes a tool of the same name
    for (sys, op) in gameplay::all_ops() {
        let mut t = Tool::new(op.name, category_of(sys), op.doc).returns(op.returns).run_named(ops_tool);
        for pp in op.params {
            let mut q = match pp.ty {
                "num" => num(pp.name, pp.doc),
                "int" => int(pp.name, pp.doc),
                "str" => string(pp.name, pp.doc),
                "bool" => boolean(pp.name, pp.doc),
                "vec3" => vec3(pp.name, pp.doc),
                "arr" => arr(pp.name, pp.doc),
                "obj" => obj(pp.name, pp.doc),
                _ => any(pp.name, pp.doc),
            };
            if pp.required {
                q = q.req();
            }
            t = t.param(q);
        }
        v.push(t);
    }
    v
}

fn category_of(sys: &str) -> &'static str {
    match sys {
        "inventory" | "economy" | "property" => "gameplay: items and money",
        "progression" | "reputation" => "gameplay: progress and factions",
        "law" | "stealth" | "combat" => "gameplay: crime and combat",
        _ => "gameplay: world",
    }
}

/// A mission graph as Mermaid or DOT text.
pub fn graph_text(m: &gameplay::mission::Mission, dot: bool) -> String {
    use gameplay::mission::NodeDef;
    let label = |id: &str, n: &NodeDef| -> String {
        let extra = match n {
            NodeDef::Objective { text, .. } => text.clone(),
            NodeDef::Dialogue { lines, .. } => lines.first().map(|l| format!("{}: {}", l.speaker, l.text)).unwrap_or_default(),
            NodeDef::End { outcome, .. } => outcome.clone(),
            NodeDef::Fail { reason } => reason.clone(),
            NodeDef::Cinematic { name, .. } | NodeDef::Checkpoint { name, .. } => name.clone(),
            _ => String::new(),
        };
        let extra: String = extra.chars().take(40).collect::<String>().replace(['"', '[', ']', '(', ')', '{', '}'], "'");
        if extra.is_empty() { format!("{id} ({})", n.type_name()) } else { format!("{id} ({})\\n{extra}", n.type_name()) }
    };
    let mut s = String::new();
    if dot {
        s.push_str(&format!("digraph \"{}\" {{\n  rankdir=TB; node [shape=box, style=rounded];\n", m.id));
        for (id, n) in &m.nodes {
            s.push_str(&format!("  \"{id}\" [label=\"{}\"];\n", label(id, n)));
        }
        for (id, n) in &m.nodes {
            for (to, via) in n.exits() {
                s.push_str(&format!("  \"{id}\" -> \"{to}\" [label=\"{via}\"];\n"));
            }
        }
        s.push_str("}\n");
    } else {
        s.push_str("flowchart TD\n");
        for (id, n) in &m.nodes {
            let l = label(id, n).replace("\\n", "<br/>");
            let shape = match n {
                NodeDef::Dialogue { .. } | NodeDef::Branch { .. } | NodeDef::Random { .. } => format!("{{\"{l}\"}}"),
                NodeDef::End { .. } | NodeDef::Fail { .. } => format!("([\"{l}\"])"),
                _ => format!("[\"{l}\"]"),
            };
            s.push_str(&format!("  {}{}\n", id.replace(['-', '.'], "_"), shape));
        }
        for (id, n) in &m.nodes {
            for (to, via) in n.exits() {
                s.push_str(&format!("  {} -->|{}| {}\n", id.replace(['-', '.'], "_"), via, to.replace(['-', '.'], "_")));
            }
        }
    }
    s
}

/// The visual mission editor page (served at /missions/editor).
pub const EDITOR_HTML: &str = include_str!("../tools/mission-editor/index.html");

#[cfg(test)]
mod tests {
    use super::*;

    fn crime_city() -> GameplayHost {
        let mut host = GameplayHost::default();
        let defs: Value = serde_json::from_str(include_str!("../examples/crime-city/gameplay/definitions.json")).unwrap();
        host.state.define(&defs).unwrap();
        let mut list = vec![];
        for src in [
            include_str!("../examples/crime-city/missions/meet_the_contact.json"),
            include_str!("../examples/crime-city/missions/the_chase.json"),
            include_str!("../examples/crime-city/missions/new_work.json"),
            include_str!("../examples/crime-city/missions/garage_payday.json"),
            include_str!("../examples/crime-city/missions/side_debt_collector.json"),
            include_str!("../examples/crime-city/missions/side_june_delivery.json"),
        ] {
            list.push(gameplay::mission::Mission::parse(&serde_json::from_str(src).unwrap()).unwrap());
        }
        host.state.add_missions(list).unwrap();
        host
    }

    fn frame_at(p: [f64; 3]) -> Frame {
        Frame { actors: vec![], events: vec![], actions: vec![], player: p, yaw: 0.0, crouch: false, run: false, in_vehicle: false, speed: 0.0, light: 1.0, time_of_day: 14.0, day: 0.0 }
    }

    #[test]
    fn hud_shows_objective_then_dialogue_with_choices() {
        let mut host = crime_city();
        let mut out = Out::default();
        let f = frame_at([0.0, 0.0, 0.0]);
        let w = WorldView { player_pos: f.player, ..WorldView::empty() };
        host.state.with_missions(|ms, g| ms.start_opts("meet_the_contact", g, &w, &mut out, 0, true, Default::default(), vec![])).unwrap();
        let hud = hud_widgets(&host, &f);
        let obj = hud["hud.objective"]["text"].as_str().unwrap();
        assert!(obj.contains("Meet Ruth") && obj.contains(" m"), "{obj}");
        assert!(hud["hud.status"]["text"].as_str().unwrap().starts_with('$'));
        // walk in, sit through the cinematic and the lines
        let w = WorldView { player_pos: [40.0, 0.0, -30.0], ..WorldView::empty() };
        for _ in 0..200 {
            host.state.tick(0.5, &w, &mut out);
        }
        let hud = hud_widgets(&host, &frame_at([40.0, 0.0, -30.0]));
        let d = hud["hud.dialogue"]["text"].as_str().unwrap();
        assert!(d.contains("{dialogue_1}") && d.contains("{dialogue_2}"), "{d}");
    }

    /// A tool named by an action is only called while playing, so a typo in it would show late.
    #[test]
    fn tools_the_example_calls_exist_and_take_these_parameters() {
        fn walk(v: &Value, n: &mut usize, bad: &mut Vec<String>) {
            match v {
                Value::Object(o) => {
                    if o.get("do").and_then(|d| d.as_str()) == Some("tool") {
                        *n += 1;
                        let m = o["method"].as_str().unwrap_or("");
                        match crate::tools::find(m) {
                            None => bad.push(format!("no tool '{m}'")),
                            Some(t) => bad.extend(t.validate(&o["params"]).err().map(|e| format!("{m}: {e}"))),
                        }
                    }
                    o.values().for_each(|x| walk(x, n, bad));
                }
                Value::Array(a) => a.iter().for_each(|x| walk(x, n, bad)),
                _ => {}
            }
        }
        let g = crime_city().state;
        let (mut n, mut bad) = (0, vec![]);
        for v in [serde_json::to_value(&g.missions.defs), serde_json::to_value(&g.interact.defs), serde_json::to_value(&g.activities.defs)] {
            walk(&v.unwrap(), &mut n, &mut bad);
        }
        assert!(n >= 8 && bad.is_empty(), "{n} calls: {bad:?}");
        // and the ones the law and the HUD glue make
        let mut out = Out::default();
        let mut host = crime_city();
        let v = WorldView::empty();
        host.state.law.set_wanted(3, &v, &mut out);
        out.event("player_spotted", json!({}));
        out.event("search_started", json!({"position": [1, 2, 3], "radius": 50}));
        out.event("wanted_cleared", json!({}));
        out.event("actor_killed", json!({"id": 4, "by": "player"}));
        follow_up(&mut host, &v, &mut out, 0.0);
        let mut calls = 0;
        for fx in &out.effects {
            if let Effect::Call { method, params } = fx {
                calls += 1;
                crate::tools::find(method).unwrap_or_else(|| panic!("no tool '{method}'")).validate(params).unwrap_or_else(|e| panic!("{method}: {e}"));
            }
        }
        assert!(calls >= 6, "{calls}");
    }

    #[test]
    fn a_player_saved_while_dead_gets_up_again() {
        let mut host = crime_city();
        let v = WorldView::empty();
        let mut out = Out::default();
        host.state.combat.damage_player(1000.0, gameplay::combat::DamageType::Explosion, "test", &mut out);
        assert!(host.state.combat.player.dead);
        host.state = serde_json::from_value(serde_json::to_value(&host.state).unwrap()).unwrap();
        host.state.law.wanted = 2;
        for _ in 0..70 {
            let mut out = Out::default();
            host.state.tick(0.1, &v, &mut out);
            follow_up(&mut host, &v, &mut out, 0.1);
        }
        assert!(!host.state.combat.player.dead);
        assert_eq!(host.state.law.wanted, 0, "the police do not wait at the hospital");
    }

    #[test]
    fn busted_players_lose_what_is_illegal() {
        let mut host = crime_city();
        let v = WorldView::empty();
        let mut out = Out::default();
        host.state.inventory.add("stolen_watch", 1, &mut out).unwrap();
        host.state.inventory.add("medkit", 1, &mut out).unwrap();
        out.event("busted", json!({"fine": 50}));
        follow_up(&mut host, &v, &mut out, 0.0);
        assert_eq!((host.state.inventory.count("stolen_watch"), host.state.inventory.count("medkit"), host.state.economy.money), (0, 1, 150));
        assert!(out.effects.iter().any(|e| matches!(e, Effect::Toast { text, .. } if text.contains("stolen watch"))));
    }

    #[test]
    fn dialogue_actions_are_valid_and_free() {
        let mut map = crate::input::InputMap::new(crate::input::InputConfig::default());
        for (name, keys, doc) in DIALOGUE_ACTIONS {
            map.define(name, &keys.iter().map(|k| k.to_string()).collect::<Vec<_>>(), doc).unwrap();
        }
    }

    #[test]
    fn every_op_is_a_tool_with_a_unique_name() {
        let names: Vec<&str> = tools().iter().map(|t| t.name).collect();
        let mut seen = std::collections::HashSet::new();
        for n in &names {
            assert!(seen.insert(*n), "duplicate tool {n}");
        }
        for (_, op) in gameplay::all_ops() {
            assert!(names.contains(&op.name));
            assert!(!op.doc.is_empty(), "{} has no doc", op.name);
        }
        assert!(names.contains(&"create_mission") && names.contains(&"simulate_player"));
    }

    #[test]
    fn graph_text_has_every_edge() {
        let host = crime_city();
        let m = &host.state.missions.defs["meet_the_contact"];
        let t = graph_text(m, false);
        assert!(t.starts_with("flowchart TD") && t.contains("talk -->"), "{t}");
        assert!(graph_text(m, true).contains("digraph"));
    }

    /// Renders the gameplay HUD over a picture:
    /// `AUTBOT_GAMEPLAY_PREVIEW=dir AUTBOT_PROMPT_BG=shot.jpg cargo test --release --bin autbot preview_gameplay_hud -- --ignored`
    #[test]
    #[ignore]
    fn preview_gameplay_hud() {
        let dir = PathBuf::from(std::env::var("AUTBOT_GAMEPLAY_PREVIEW").unwrap_or_else(|_| "gameplay_preview".into()));
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (1920u32, 1080u32);
        let bg = std::env::var("AUTBOT_PROMPT_BG").ok().and_then(|p| image::open(p).ok()).map(|i| image::imageops::resize(&i.into_rgba8(), w, h, image::imageops::FilterType::Triangle))
            .unwrap_or_else(|| image::RgbaImage::from_fn(w, h, |_, y| image::Rgba([60, 90 + (y / 30) as u8, 110, 255])));
        let mut map = crate::input::InputMap::new(crate::input::InputConfig::default());
        for (name, keys, doc) in DIALOGUE_ACTIONS {
            map.define(name, &keys.iter().map(|k| k.to_string()).collect::<Vec<_>>(), doc).unwrap();
        }
        map.define("interact", &["key:e".into(), "pad:west".into()], "").unwrap();
        let shoot = |host: &GameplayHost, f: &Frame, name: &str| {
            let mut ui = crate::game_ui::GameUi::default();
            for (id, fields) in hud_widgets(host, f) {
                ui.show(&id, &fields).unwrap();
            }
            let mut g = vec![];
            ui.glyphs(w, h, &map, &mut g);
            crate::renderer::hud_preview(&bg, &g, None, [0.0; 4]).save(dir.join(name)).unwrap();
        };
        let mut host = crime_city();
        let mut out = Out::default();
        let f = frame_at([0.0, 0.0, 0.0]);
        let wv = WorldView { player_pos: f.player, ..WorldView::empty() };
        host.state.with_missions(|ms, g| ms.start_opts("meet_the_contact", g, &wv, &mut out, 0, true, Default::default(), vec![])).unwrap();
        shoot(&host, &f, "gameplay_objective.png");
        let wv = WorldView { player_pos: [40.0, 0.0, -30.0], ..WorldView::empty() };
        for _ in 0..200 {
            host.state.tick(0.5, &wv, &mut out);
        }
        host.state.law.set_wanted(2, &wv, &mut out);
        shoot(&host, &frame_at([40.0, 0.0, -30.0]), "gameplay_dialogue.png");
        println!("previews in {}", dir.display());
    }
}
