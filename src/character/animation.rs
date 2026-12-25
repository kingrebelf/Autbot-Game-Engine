//! The one place the character talks to the animation system.
//!
//! `drive_animation` gets the character's locomotion state every frame and turns it into animation. Today:
//!
//! - a glTF body (`set_player_character {model}`) whose clips allow it (an idle and a walk or run, by the clip map
//!   or by name) is driven by a default locomotion **animation graph** (`locomotion_graph`, docs/ANIMATION_GRAPHS.md)
//!   through parameters written every frame: `speed`, `direction`, `grounded`, `crouch`, `aim` and `state` (the
//!   index of the action in `SLOTS`), plus `rate`, which stretches the fastest clip above its speed. Idle, walk, run
//!   and sprint blend by speed with their feet in step; crouch, air and swim states are added when the model has
//!   clips for them. A person of the Character Studio has the whole clip library (charstudio/human/clips.rs) and gets
//!   everything it allows: eight-way strafing, turns in place, jump, fall, soft and hard landings, a landing roll,
//!   idle variations and an aiming layer, each clip at its true ground speed (`Gaits`), so the feet do not slide.
//!   The body has `foot_ik` on, so its feet meet slopes;
//! - any other glTF body gets a clip by name from the clip map, with fallbacks when the model lacks a clip
//!   (sprint -> run -> walk, crouch_walk -> walk, fall -> jump -> idle ...), and its `animation_speed` follows the
//!   ground speed so the feet slide as little as the clip allows;
//! - the built-in mannequin (no model) is posed procedurally (mannequin.rs) from the same state.
//!
//! Nothing else in the character code touches clips.

use super::{Character, LocoState};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The clip slots a character model can fill.
pub const SLOTS: &[&str] = &["idle", "walk", "run", "sprint", "jump", "fall", "land", "crouch_idle", "crouch_walk", "swim", "aim", "swim_idle", "roll", "walk_back", "walk_left", "walk_right"];

/// What to try, in order, when a slot has no clip.
pub fn fallbacks(slot: &str) -> &'static [&'static str] {
    match slot {
        "idle" => &["idle"],
        "walk" => &["walk", "run"],
        "run" => &["run", "walk"],
        "sprint" => &["sprint", "run", "walk"],
        "jump" => &["jump", "fall", "idle"],
        "fall" => &["fall", "jump", "idle"],
        "land" => &["land", "idle"],
        "crouch_idle" => &["crouch_idle", "idle"],
        "crouch_walk" => &["crouch_walk", "walk", "crouch_idle", "idle"],
        "swim" => &["swim", "walk", "idle"],
        "aim" => &["aim", "idle"],
        "swim_idle" => &["swim_idle", "swim", "idle"],
        "roll" => &["roll", "land", "idle"],
        "walk_back" => &["walk_back", "walk", "run"],
        "walk_left" => &["walk_left", "walk", "run"],
        "walk_right" => &["walk_right", "walk", "run"],
        _ => &["idle"],
    }
}

/// Ground speed (m/s) at which a slot's clip plays at speed 1, unless the model's config says otherwise.
pub fn reference_speed(slot: &str) -> f32 {
    match slot {
        "walk" | "crouch_walk" | "walk_back" | "walk_left" | "walk_right" => 1.5,
        "run" => 4.2,
        "sprint" => 7.0,
        "swim" => 2.0,
        _ => 0.0,
    }
}

/// A game's player model: `set_player_character`. Saved with scenes.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ModelCfg {
    /// glTF/glb path; "" = the default person (`super::DEFAULT_BODY`), "mannequin" = the plain built-in body
    pub model: String,
    /// uniform scale of the model
    pub scale: f32,
    /// slot -> clip name in the model (missing slots fall back, see `fallbacks`)
    pub clips: BTreeMap<String, String>,
    /// slot -> ground speed (m/s) at which the clip plays at speed 1
    pub clip_speeds: BTreeMap<String, f32>,
    /// degrees added to the model's yaw (glTF models face +Z; use 180 for one that faces -Z)
    pub yaw_offset: f32,
    /// metres the model is raised (negative lowers it) so its feet meet the ground
    pub offset: f32,
    /// colour multiplier (1,1,1 = the model's own colours)
    pub color: [f32; 3],
}

impl ModelCfg {
    /// The default: no model named.
    pub fn standard() -> ModelCfg {
        ModelCfg { model: String::new(), scale: 1.0, color: [1.0; 3], ..Default::default() }
    }
}

/// The clip name in `available` for a slot: the clip map's choice, else a clip named like the slot (any case,
/// "Armature|Walk" counts), following the fallbacks. A model with a single clip plays it for any movement.
pub fn resolve_clip(slot: &str, map: &BTreeMap<String, String>, available: &[String]) -> Option<(String, &'static str)> {
    for &s in fallbacks(slot) {
        if let Some(name) = map.get(s) {
            if available.iter().any(|a| a == name) {
                return Some((name.clone(), s));
            }
            continue;
        }
        let low = s.to_ascii_lowercase();
        if let Some(a) = available.iter().find(|a| a.to_ascii_lowercase() == low) {
            return Some((a.clone(), s));
        }
        // ("Armature|Walk", "Walk_Loop", but not "Walk" for "crouch_walk")
        if let Some(a) = available.iter().find(|a| {
            let l = a.to_ascii_lowercase();
            l.rsplit(['|', ':', '/']).next().is_some_and(|tail| tail == low || tail.starts_with(&format!("{low}_")) || tail.starts_with(&format!("{low} ")))
        }) {
            return Some((a.clone(), s));
        }
    }
    if available.len() == 1 && !matches!(slot, "idle" | "crouch_idle" | "aim" | "land") {
        return Some((available[0].clone(), "walk"));
    }
    None
}

/// Playback speed for a clip filling `slot` at ground speed `speed`: matches the stride to the ground.
pub fn playback_speed(slot: &str, speed: f32, cfg: &ModelCfg) -> f32 {
    let r = cfg.clip_speeds.get(slot).copied().unwrap_or_else(|| reference_speed(slot));
    if r <= 0.0 { 1.0 } else { (speed / r).clamp(0.3, 3.0) }
}

/// What the graph needs to know of a clip: name, ground speed at speed 1 (0 unknown), seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipInfo {
    pub name: String,
    pub speed: f32,
    pub seconds: f32,
}

/// The gaits of one direction, slowest first: (ground speed, metres a cycle covers, seconds it takes).
type Gait = Vec<(f32, f32, f32)>;

/// The ground speeds of the clips in a locomotion graph's blend spaces: how fast a blend has to play so that its feet
/// keep pace with the ground.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gaits {
    /// by direction of travel, degrees from ahead (+ right), in order
    walk: Vec<(f32, Gait)>,
    crouch: Vec<(f32, Gait)>,
    /// how much faster than by itself somebody standing breathes and sways while they are blended with a gait (walking,
    /// crouching): in step with it. A long idle would otherwise stretch the first and the last step, and the feet
    /// slide. 0: the graph has no `still_rate`.
    still: [f32; 2],
}

/// Speed at which clips blended in step (each at weight w) have to play for the ground to go by at `speed`: the blend
/// covers the weighted distance in the weighted time.
fn pace(set: &[(f32, Gait)], direction: f32, speed: f32) -> f32 {
    use crate::animgraph::eval::weights_1d;
    let dirs: Vec<f32> = set.iter().map(|d| d.0).collect();
    let (mut far, mut long) = (0.0, 0.0);
    for ((_, g), wd) in set.iter().zip(weights_1d(&dirs, direction)) {
        let ats: Vec<f32> = g.iter().map(|x| x.0).collect();
        for (x, w) in g.iter().zip(weights_1d(&ats, speed)) {
            far += wd * w * x.1;
            long += wd * w * x.2;
        }
    }
    if far < 1e-3 || long < 1e-3 || speed < 0.05 { 1.0 } else { (speed * long / far).clamp(0.5, 3.0) }
}

/// The default locomotion graph for a model's clips, or None when the clips do not allow one (no idle, or no walk
/// or run: those models play clips by name). Parameters: `speed` (m/s), `direction` (degrees), `grounded`, `crouch`,
/// `aim`, `state` (index of the action in `SLOTS`) and `rate` (playback multiplier of the locomotion clips); with the
/// human clip library also `aim_w` (0..1, the aiming arms), `turn` (degrees a second on the spot), `turn_rate`,
/// `fall` (m/s, the last landing) and `fidget` (which idle variation starts).
pub fn locomotion_graph(cfg: &ModelCfg, available: &[ClipInfo]) -> Option<(serde_json::Value, Gaits)> {
    use serde_json::json;
    if cfg.clips.is_empty() && ["walk_fwd_right", "turn_left", "land_soft", "pistol_idle", "idle_look"].iter().all(|n| available.iter().any(|c| c.name == *n)) {
        return Some(human_graph(cfg, available));
    }
    let names: Vec<String> = available.iter().map(|c| c.name.clone()).collect();
    let info = |name: &str| available.iter().find(|c| c.name == name);
    // a slot's clip only when the model really has one for it (not a fallback to another slot)
    let own = |slot: &str| resolve_clip(slot, &cfg.clips, &names).filter(|(_, used)| *used == slot).map(|p| p.0);
    let at = |slot: &str| {
        cfg.clip_speeds.get(slot).copied().or_else(|| own(slot).and_then(|n| info(&n).map(|c| c.speed)).filter(|v| *v > 0.0)).unwrap_or_else(|| reference_speed(slot))
    };
    let gait = |v: f32, name: &str| {
        let t = info(name).map_or(1.0, |c| c.seconds.max(1e-3));
        (v, v * t, t)
    };
    let idle = own("idle")?;
    let mut loco: Vec<(f32, String)> = vec![(0.0, idle.clone())];
    for slot in ["walk", "run", "sprint"] {
        if let Some(c) = own(slot)
            && !loco.iter().any(|(_, n)| *n == c)
            && at(slot) > loco.last().map_or(0.0, |l| l.0)
        {
            loco.push((at(slot), c));
        }
    }
    if loco.len() < 2 {
        return None;
    }
    let clip = |name: &str| json!({"type": "clip", "clip": name, "speed": "rate"});
    let blend = |kids: &[(f32, String)]| json!({"type": "blend1d", "param": "speed", "children": kids.iter().map(|(a, n)| json!({"at": a, "node": clip(n)})).collect::<Vec<_>>()});
    let idx = slot_index;
    let mut gaits = Gaits { walk: vec![(0.0, loco.iter().map(|(v, n)| gait(*v, n)).collect())], ..Default::default() };
    let mut states = serde_json::Map::new();
    states.insert("locomotion".into(), blend(&loco));
    let mut tr = vec![];
    let swim = own("swim");
    if let Some(c) = &swim {
        states.insert("swim".into(), clip(c));
        tr.push(json!({"from": "*", "to": "swim", "when": format!("state == {}", idx("swim")), "duration": 0.3, "priority": 2}));
        tr.push(json!({"from": "swim", "to": "locomotion", "when": format!("state != {}", idx("swim")), "duration": 0.3}));
    }
    let not_swim = format!("state != {}", idx("swim"));
    if let Some(c) = own("fall").or_else(|| own("jump")) {
        states.insert("air".into(), json!({"type": "clip", "clip": c}));
        tr.push(json!({"from": "*", "to": "air", "when": ["!grounded", not_swim], "duration": 0.2, "priority": 1}));
        tr.push(json!({"from": "air", "to": "locomotion", "when": ["grounded", "!crouch"], "duration": 0.15, "curve": "ease_out"}));
    }
    if let Some(ci) = own("crouch_idle") {
        let mut kids = vec![(0.0, ci.clone())];
        if let Some(cw) = own("crouch_walk").filter(|c| *c != ci) {
            kids.push((at("crouch_walk"), cw));
        }
        gaits.crouch = vec![(0.0, kids.iter().map(|(v, n)| gait(*v, n)).collect())];
        states.insert("crouch".into(), blend(&kids));
        tr.push(json!({"from": "*", "to": "crouch", "when": ["crouch", "grounded"], "duration": 0.2}));
        tr.push(json!({"from": "crouch", "to": "locomotion", "when": "!crouch", "duration": 0.2}));
    }
    let graph = json!({
        "params": {"speed": 0.0, "direction": 0.0, "grounded": true, "crouch": false, "aim": false, "state": 0.0, "rate": 1.0},
        "node": {"type": "machine", "start": "locomotion", "states": states, "transitions": tr}
    });
    Some((graph, gaits))
}

fn slot_index(slot: &str) -> usize {
    SLOTS.iter().position(|s| *s == slot).unwrap_or(0)
}

/// The idles somebody standing about falls into now and then (`fidget` 1, 2, 3 ...).
pub const FIDGETS: [&str; 5] = ["idle_shift", "idle_look", "idle_fold_arms", "idle_hip", "idle_clasp"];

/// The locomotion graph of a generated person, who has the whole clip library.
fn human_graph(cfg: &ModelCfg, clips: &[ClipInfo]) -> (serde_json::Value, Gaits) {
    use serde_json::json;
    let info = |n: &str| clips.iter().find(|c| c.name == n);
    let speed = |n: &str| cfg.clip_speeds.get(n).copied().or_else(|| info(n).map(|c| c.speed)).unwrap_or(0.0);
    let once = |n: &str| json!({"type": "clip", "clip": n, "loop": false});
    // a blend by speed for each direction, then a blend by direction
    let space = |sets: &[(f32, &[&str])]| -> (serde_json::Value, Vec<(f32, Gait)>, f32) {
        let mut kids = vec![];
        let mut gaits = vec![];
        let seconds = |n: &str| info(n).map_or(1.0, |c| c.seconds.max(1e-3));
        // (a cycle of the slowest gait ahead: as long as the standing clip lasts in a blend with any of them)
        let step = sets.iter().find(|s| s.0 == 0.0).and_then(|s| s.1.get(1)).map_or(1.0, |n| seconds(n));
        for (deg, names) in sets {
            let mut by_speed = vec![];
            let mut g: Gait = vec![];
            for n in *names {
                let v = if g.is_empty() { 0.0 } else { speed(n) };
                if g.last().is_some_and(|l| v < l.0 + 0.05) || info(n).is_none() {
                    continue;
                }
                let still = g.is_empty();
                let t = if still { step } else { seconds(n) };
                g.push((v, v * t, t));
                by_speed.push(json!({"at": v, "node": {"type": "clip", "clip": n, "speed": if still { "still_rate" } else { "rate" }}}));
            }
            kids.push(json!({"at": deg, "node": {"type": "blend1d", "param": "speed", "children": by_speed}}));
            gaits.push((*deg, g));
        }
        (json!({"type": "blend1d", "param": "direction", "children": kids}), gaits, seconds(sets[0].1[0]) / step)
    };
    let (walk, gw, still_w) = space(&[
        (-180.0, &["idle", "walk_back", "run_back"]),
        (-135.0, &["idle", "walk_back_left", "run_back_left"]),
        (-90.0, &["idle", "walk_left", "run_left"]),
        (-45.0, &["idle", "walk_fwd_left", "run_fwd_left"]),
        (0.0, &["idle", "walk_slow", "walk", "walk_fast", "jog", "run", "sprint"]),
        (45.0, &["idle", "walk_fwd_right", "run_fwd_right"]),
        (90.0, &["idle", "walk_right", "run_right"]),
        (135.0, &["idle", "walk_back_right", "run_back_right"]),
        (180.0, &["idle", "walk_back", "run_back"]),
    ]);
    let (crouch, gc, still_c) = space(&[
        (-180.0, &["crouch_idle", "crouch_back"]),
        (-90.0, &["crouch_idle", "crouch_left"]),
        (0.0, &["crouch_idle", "crouch_walk"]),
        (90.0, &["crouch_idle", "crouch_right"]),
        (180.0, &["crouch_idle", "crouch_back"]),
    ]);
    let (swim, jump) = (slot_index("swim"), slot_index("jump"));
    let dry = format!("state != {swim}");
    let mut states = json!({
        "locomotion": walk,
        "crouch": crouch,
        "swim": {"type": "blend1d", "param": "speed", "sync": false, "children": [{"at": 0.0, "node": "swim_idle"}, {"at": 1.2, "node": "swim"}]},
        "jump": once("jump"),
        "air": "fall",
        "land": once("land"),
        "land_soft": once("land_soft"),
        "roll": {"type": "clip", "clip": "roll", "loop": false, "speed": 1.35},
        "turn_left": {"type": "clip", "clip": "turn_left", "speed": "turn_rate"},
        "turn_right": {"type": "clip", "clip": "turn_right", "speed": "turn_rate"},
    });
    let mut tr = vec![
        json!({"from": "*", "to": "swim", "when": format!("state == {swim}"), "duration": 0.35, "priority": 5}),
        json!({"from": "swim", "to": "locomotion", "when": dry, "duration": 0.35}),
        json!({"from": "*", "to": "jump", "when": ["!grounded", format!("state == {jump}")], "duration": 0.08, "priority": 3}),
        json!({"from": "jump", "to": "air", "exit_time": 0.85, "duration": 0.25, "when": ["!grounded"]}),
        json!({"from": "*", "to": "crouch", "when": ["crouch", "grounded", dry], "duration": 0.22}),
        json!({"from": "crouch", "to": "locomotion", "when": "!crouch", "duration": 0.22, "match_phase": true}),
        json!({"from": "roll", "to": "locomotion", "exit_time": 0.72, "duration": 0.25}),
    ];
    for s in ["locomotion", "land", "land_soft", "roll", "turn_left", "turn_right"].iter().chain(&FIDGETS) {
        tr.push(json!({"from": s, "to": "air", "when": ["!grounded", dry, format!("state != {jump}")], "duration": 0.22, "priority": 2}));
    }
    for s in ["air", "jump"] {
        // running out of a high jump rolls; standing, a hard landing takes a moment to get up from
        tr.push(json!({"from": s, "to": "roll", "when": ["grounded", "fall > 8.5", "speed > 2.5"], "duration": 0.08, "priority": 4}));
        tr.push(json!({"from": s, "to": "land", "when": ["grounded", "fall > 7", "speed < 1.5"], "duration": 0.07, "priority": 3}));
        tr.push(json!({"from": s, "to": "land_soft", "when": ["grounded", "fall > 2.5", "speed < 1.5"], "duration": 0.07, "priority": 2}));
        tr.push(json!({"from": s, "to": "locomotion", "when": ["grounded"], "duration": 0.14, "curve": "ease_out"}));
    }
    for s in ["land", "land_soft"] {
        tr.push(json!({"from": s, "to": "locomotion", "when": "speed > 0.4", "duration": 0.2}));
        tr.push(json!({"from": s, "to": "locomotion", "exit_time": 0.8, "duration": 0.3}));
    }
    for (s, on, off) in [("turn_left", "turn < -40", "turn > -15"), ("turn_right", "turn > 40", "turn < 15")] {
        tr.push(json!({"from": "locomotion", "to": s, "when": [on, "speed < 0.2"], "duration": 0.12}));
        tr.push(json!({"from": s, "to": "locomotion", "when": off, "duration": 0.22}));
        tr.push(json!({"from": s, "to": "locomotion", "when": "speed > 0.2", "duration": 0.15}));
    }
    for (i, n) in FIDGETS.iter().enumerate() {
        states[*n] = once(n);
        tr.push(json!({"from": "locomotion", "to": n, "when": [format!("fidget == {}", i + 1), "speed < 0.05"], "duration": 0.6}));
        tr.push(json!({"from": n, "to": "locomotion", "when": "speed > 0.05", "duration": 0.2, "priority": 1}));
        tr.push(json!({"from": n, "to": "locomotion", "when": "fidget < 0", "duration": 0.25, "priority": 1}));
        tr.push(json!({"from": n, "to": "locomotion", "exit_time": 0.88, "duration": 0.6}));
    }
    let graph = json!({
        "params": {"speed": 0.0, "direction": 0.0, "grounded": true, "crouch": false, "aim": false, "state": 0.0, "rate": 1.0, "still_rate": 1.0,
                   "aim_w": 0.0, "turn": 0.0, "turn_rate": 1.0, "fall": 0.0, "fidget": 0.0},
        "layers": [
            {"name": "base", "node": {"type": "machine", "start": "locomotion", "states": states, "transitions": tr}},
            {"name": "aim", "node": "pistol_idle", "weight": "aim_w", "mask": {"include": ["clavicle_l", "clavicle_r"]}}
        ]
    });
    (graph, Gaits { walk: gw, crouch: gc, still: [still_w, still_c] })
}

/// The parameters the locomotion graph reads, from the locomotion state.
pub fn graph_params(s: &LocoState, graph: &serde_json::Value, gaits: &Gaits) -> serde_json::Map<String, serde_json::Value> {
    use serde_json::json;
    let crouch = matches!(s.stance, super::Stance::Crouch);
    let set = if crouch && !gaits.crouch.is_empty() { &gaits.crouch } else { &gaits.walk };
    let rate = if s.swimming || !s.grounded { 1.0 } else { pace(set, s.direction, s.speed) };
    let state = slot_index(s.action);
    let mut m = serde_json::Map::new();
    for (k, v) in [("speed", json!(s.speed)), ("direction", json!(s.direction)), ("grounded", json!(s.grounded)), ("crouch", json!(crouch)), ("aim", json!(s.aiming)), ("state", json!(state)), ("rate", json!(rate))] {
        m.insert(k.into(), v);
    }
    if graph.pointer("/params/still_rate").is_some() {
        let k = if s.speed < 0.05 { 1.0 } else { gaits.still[(crouch && !gaits.crouch.is_empty()) as usize] * rate };
        m.insert("still_rate".into(), json!(k));
    }
    if graph.pointer("/params/aim_w").is_some() {
        // (the turn clips step round by 90 degrees in 0.9 s)
        for (k, v) in [("aim_w", s.aim_w), ("turn", s.turn), ("turn_rate", (s.turn.abs() / 100.0).clamp(0.6, 3.0)), ("fall", s.fall), ("fidget", s.fidget)] {
            m.insert(k.into(), json!(v));
        }
    }
    m
}

/// Drive the body's animation from the locomotion state. THE ONLY PLACE THE CHARACTER TALKS TO THE ANIMATION
/// SYSTEM: parameters of the default locomotion graph when the model's clips allow one, else clips by name.
pub fn drive_animation(e: &mut crate::engine::Engine, s: &LocoState, dt: f32) {
    // the built-in mannequin: procedural pose
    let ch: &mut Character = &mut e.character;
    ch.mannequin.advance(s, dt);
    let Some(id) = ch.body_entity else { return };
    let path = ch.body_model().to_string();
    if path.is_empty() {
        return;
    }
    let model = match e.anims.model(&path) {
        Ok(m) => m,
        Err(_) => return,
    };
    // the graph for this model and clip map (built again when either changes)
    let key = format!("{path}|{:?}|{:?}", e.character.cfg.clips, e.character.cfg.clip_speeds);
    if e.character.graph.as_ref().is_none_or(|g| g.0 != key) {
        let clips: Vec<ClipInfo> = model.clips.iter().map(|c| ClipInfo { name: c.name.clone(), speed: c.speed, seconds: c.duration }).collect();
        e.character.graph = Some((key, locomotion_graph(&e.character.cfg, &clips)));
    }
    if let Some((_, Some((graph, gaits)))) = &e.character.graph {
        let params = graph_params(s, graph, gaits);
        e.character.clip = Some(format!("graph:{}", s.action));
        let mut c = e.scripts.ctx.borrow_mut();
        if let Some(ent) = c.entities.iter_mut().find(|x| x.id == id) {
            if ent.anim_graph != *graph {
                ent.anim_graph = graph.clone();
            }
            ent.anim_params = params;
            ent.animation_speed = 1.0;
        }
        return;
    }
    let names: Vec<String> = model.clips.iter().map(|c| c.name.clone()).collect();
    let slot = s.action;
    let picked = resolve_clip(slot, &e.character.cfg.clips, &names);
    let (clip, speed, once) = match &picked {
        Some((name, used)) => {
            let sp = if matches!(*used, "walk" | "run" | "sprint" | "crouch_walk" | "swim") { playback_speed(used, s.speed.max(0.3), &e.character.cfg) } else { 1.0 };
            (name.clone(), sp, matches!(*used, "land" | "jump"))
        }
        None => (String::new(), 1.0, false),
    };
    e.character.clip = picked.map(|p| p.0);
    let mut c = e.scripts.ctx.borrow_mut();
    if let Some(ent) = c.entities.iter_mut().find(|x| x.id == id) {
        if !ent.anim_graph.is_null() {
            ent.anim_graph = serde_json::Value::Null;
        }
        if ent.animation != clip {
            ent.animation = clip;
            ent.animation_once = once;
        }
        ent.animation_speed = speed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn clips_fall_back_gracefully() {
        let fox = names(&["Survey", "Walk", "Run"]);
        let none = BTreeMap::new();
        assert_eq!(resolve_clip("walk", &none, &fox).unwrap().0, "Walk");
        assert_eq!(resolve_clip("sprint", &none, &fox).unwrap(), ("Run".to_string(), "run"));
        assert_eq!(resolve_clip("crouch_walk", &none, &fox).unwrap().0, "Walk");
        assert!(resolve_clip("idle", &none, &fox).is_none(), "no idle clip: rest pose");
        // the clip map wins, and a wrong name in it falls through to the next slot
        let mut map = BTreeMap::new();
        map.insert("idle".to_string(), "Survey".to_string());
        map.insert("run".to_string(), "Nope".to_string());
        assert_eq!(resolve_clip("idle", &map, &fox).unwrap().0, "Survey");
        assert_eq!(resolve_clip("crouch_idle", &map, &fox).unwrap().0, "Survey");
        assert_eq!(resolve_clip("run", &map, &fox).unwrap().0, "Walk");
        // Blender-style names
        let blend = names(&["Armature|Idle", "Armature|Walk_Loop", "Armature|Crouch_Walk"]);
        assert_eq!(resolve_clip("walk", &none, &blend).unwrap().0, "Armature|Walk_Loop");
        assert_eq!(resolve_clip("idle", &none, &blend).unwrap().0, "Armature|Idle");
        // a single unnamed clip (CesiumMan) plays for movement, not for standing still
        let one = names(&["clip0"]);
        assert_eq!(resolve_clip("run", &none, &one).unwrap().0, "clip0");
        assert!(resolve_clip("idle", &none, &one).is_none());
        assert!(resolve_clip("walk", &none, &[]).is_none());
    }

    #[test]
    fn locomotion_graph_when_clips_allow() {
        let cfg = ModelCfg::standard();
        // idle, walk, run: a graph that blends them by speed; it parses and its parameters are the documented ones
        let infos = |v: &[&str]| v.iter().map(|n| ClipInfo { name: n.to_string(), speed: 0.0, seconds: 1.0 }).collect::<Vec<_>>();
        let (g, gaits) = locomotion_graph(&cfg, &infos(&["Idle", "Walk", "Run", "Jump"])).expect("graph");
        let parsed = crate::animgraph::def::parse(&g).expect("parses");
        for p in ["speed", "direction", "grounded", "crouch", "aim", "state"] {
            assert!(parsed.param(p).is_some(), "param {p}");
        }
        let kids = g.pointer("/node/states/locomotion/children").unwrap().as_array().unwrap();
        assert_eq!(kids.len(), 3);
        assert_eq!(kids[2]["at"].as_f64(), Some(4.2f32 as f64));
        assert!(g.pointer("/node/states/air").is_some(), "jump clip gives an air state");
        assert!(g.pointer("/node/states/crouch").is_none());
        // the fox has no idle, CesiumMan one clip: clips by name instead
        assert!(locomotion_graph(&cfg, &infos(&["Survey", "Walk", "Run"])).is_none());
        assert!(locomotion_graph(&cfg, &infos(&["clip0"])).is_none());
        // ...unless the clip map names an idle
        let mut c = cfg.clone();
        c.clips.insert("idle".into(), "Survey".into());
        assert!(locomotion_graph(&c, &infos(&["Survey", "Walk", "Run"])).is_some());
        // parameters: sprinting on a run clip stretches it
        let s = LocoState { speed: 8.4, grounded: true, action: "sprint", ..Default::default() };
        let p = graph_params(&s, &g, &gaits);
        assert!((p["rate"].as_f64().unwrap() - 2.0).abs() < 1e-3);
        assert_eq!(p["state"].as_u64(), Some(SLOTS.iter().position(|x| *x == "sprint").unwrap() as u64));
    }

    #[test]
    fn a_generated_person_gets_the_whole_graph_at_true_speeds() {
        let clips = crate::charstudio::human::clips::tests::infos();
        let (g, gaits) = locomotion_graph(&ModelCfg::standard(), &clips).expect("graph");
        let parsed = crate::animgraph::def::parse(&g).expect("parses");
        for p in ["speed", "direction", "grounded", "crouch", "aim", "state", "aim_w", "turn", "fall", "fidget"] {
            assert!(parsed.param(p).is_some(), "param {p}");
        }
        crate::animgraph::bind(&parsed, crate::charstudio::human::clips::tests::adult()).expect("every clip and bone is there");
        // a gait at its own speed plays at speed 1, and in between the blend's distance over its time is the ground's
        for (deg, set) in &gaits.walk {
            for x in set.iter().filter(|x| x.0 > 0.0) {
                assert!((pace(&gaits.walk, *deg, x.0) - 1.0).abs() < 1e-3, "{deg} {x:?}");
            }
        }
        for v in [1.0, 1.7, 2.2, 3.4, 4.2, 5.5, 7.0, 8.0] {
            let r = pace(&gaits.walk, 0.0, v);
            assert!((0.75..1.6).contains(&r), "at {v} m/s the blend plays at {r}");
        }
        // starting and stopping: the long idle does not stretch the steps, whichever way
        for (deg, _) in &gaits.walk {
            for v in [0.1, 0.3, 0.6] {
                let r = pace(&gaits.walk, *deg, v);
                assert!((0.6..1.7).contains(&r), "{deg} degrees at {v} m/s the blend plays at {r}");
            }
        }
        let still = |speed| graph_params(&LocoState { speed, grounded: true, action: "walk", ..Default::default() }, &g, &gaits)["still_rate"].as_f64().unwrap();
        assert_eq!(still(0.0), 1.0);
        assert!(still(0.5) > 4.0, "{}", still(0.5));
    }

    #[test]
    fn playback_follows_ground_speed() {
        let cfg = ModelCfg::standard();
        assert!((playback_speed("walk", 1.5, &cfg) - 1.0).abs() < 1e-6);
        assert!((playback_speed("run", 8.4, &cfg) - 2.0).abs() < 1e-6);
        assert_eq!(playback_speed("run", 100.0, &cfg), 3.0);
        assert_eq!(playback_speed("idle", 0.0, &cfg), 1.0);
        let mut c = cfg.clone();
        c.clip_speeds.insert("walk".into(), 3.0);
        assert!((playback_speed("walk", 1.5, &c) - 0.5).abs() < 1e-6);
    }
}
