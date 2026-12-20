//! The one place the character talks to the animation system.
//!
//! `drive_animation` gets the character's locomotion state every frame and turns it into animation. Today:
//!
//! - a glTF body (`set_player_character {model}`) whose clips allow it (an idle and a walk or run, by the clip map
//!   or by name) is driven by a default locomotion **animation graph** (`locomotion_graph`, docs/ANIMATION_GRAPHS.md)
//!   through parameters written every frame: `speed`, `direction`, `grounded`, `crouch`, `aim` and `state` (the
//!   index of the action in `SLOTS`), plus `rate`, which stretches the fastest clip above its speed. Idle, walk, run
//!   and sprint blend by speed with their feet in step; crouch, air and swim states are added when the model has
//!   clips for them. The body has `foot_ik` on, so its feet meet slopes;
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
pub const SLOTS: &[&str] = &["idle", "walk", "run", "sprint", "jump", "fall", "land", "crouch_idle", "crouch_walk", "swim", "aim"];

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
        _ => &["idle"],
    }
}

/// Ground speed (m/s) at which a slot's clip plays at speed 1, unless the model's config says otherwise.
pub fn reference_speed(slot: &str) -> f32 {
    match slot {
        "walk" | "crouch_walk" => 1.5,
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
    /// glTF/glb path; "" = the built-in mannequin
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
    pub fn mannequin() -> ModelCfg {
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

/// The default locomotion graph for a model's clips, or None when the clips do not allow one (no idle, or no walk
/// or run: those models play clips by name). Parameters: `speed` (m/s), `direction` (degrees), `grounded`, `crouch`,
/// `aim`, `state` (index of the action in `SLOTS`) and `rate` (playback multiplier of the locomotion clips).
pub fn locomotion_graph(cfg: &ModelCfg, available: &[String]) -> Option<serde_json::Value> {
    use serde_json::json;
    // a slot's clip only when the model really has one for it (not a fallback to another slot)
    let own = |slot: &str| resolve_clip(slot, &cfg.clips, available).filter(|(_, used)| *used == slot).map(|p| p.0);
    let at = |slot: &str| cfg.clip_speeds.get(slot).copied().unwrap_or_else(|| reference_speed(slot));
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
    let idx = |slot: &str| SLOTS.iter().position(|s| *s == slot).unwrap_or(0);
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
        states.insert("crouch".into(), blend(&kids));
        tr.push(json!({"from": "*", "to": "crouch", "when": ["crouch", "grounded"], "duration": 0.2}));
        tr.push(json!({"from": "crouch", "to": "locomotion", "when": "!crouch", "duration": 0.2}));
    }
    Some(json!({
        "params": {"speed": 0.0, "direction": 0.0, "grounded": true, "crouch": false, "aim": false, "state": 0.0, "rate": 1.0},
        "node": {"type": "machine", "start": "locomotion", "states": states, "transitions": tr}
    }))
}

/// The parameters the locomotion graph reads, from the locomotion state.
pub fn graph_params(s: &LocoState, graph: &serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
    use serde_json::json;
    // the fastest locomotion clip plays faster above its own speed (sprinting on a run clip)
    let top = graph.pointer("/node/states/locomotion/children").and_then(|c| c.as_array()).and_then(|c| c.last()).and_then(|c| c["at"].as_f64()).unwrap_or(0.0) as f32;
    let rate = if top > 0.0 && s.speed > top && !s.swimming { (s.speed / top).min(3.0) } else { 1.0 };
    let state = SLOTS.iter().position(|x| *x == s.action).unwrap_or(0);
    let crouch = matches!(s.stance, super::Stance::Crouch);
    let mut m = serde_json::Map::new();
    for (k, v) in [("speed", json!(s.speed)), ("direction", json!(s.direction)), ("grounded", json!(s.grounded)), ("crouch", json!(crouch)), ("aim", json!(s.aiming)), ("state", json!(state)), ("rate", json!(rate))] {
        m.insert(k.into(), v);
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
    if ch.cfg.model.is_empty() {
        return;
    }
    let path = ch.cfg.model.clone();
    let model = match e.anims.model(&path) {
        Ok(m) => m,
        Err(_) => return,
    };
    let names: Vec<String> = model.clips.iter().map(|c| c.name.clone()).collect();
    // the graph for this model and clip map (built again when either changes)
    let key = format!("{path}|{:?}|{:?}", e.character.cfg.clips, e.character.cfg.clip_speeds);
    if e.character.graph.as_ref().is_none_or(|g| g.0 != key) {
        e.character.graph = Some((key, locomotion_graph(&e.character.cfg, &names)));
    }
    if let Some((_, Some(graph))) = &e.character.graph {
        let params = graph_params(s, graph);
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
        let cfg = ModelCfg::mannequin();
        // idle, walk, run: a graph that blends them by speed; it parses and its parameters are the documented ones
        let g = locomotion_graph(&cfg, &names(&["Idle", "Walk", "Run", "Jump"])).expect("graph");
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
        assert!(locomotion_graph(&cfg, &names(&["Survey", "Walk", "Run"])).is_none());
        assert!(locomotion_graph(&cfg, &names(&["clip0"])).is_none());
        // ...unless the clip map names an idle
        let mut c = cfg.clone();
        c.clips.insert("idle".into(), "Survey".into());
        assert!(locomotion_graph(&c, &names(&["Survey", "Walk", "Run"])).is_some());
        // parameters: sprinting on a run clip stretches it
        let s = LocoState { speed: 8.4, grounded: true, action: "sprint", ..Default::default() };
        let p = graph_params(&s, &g);
        assert!((p["rate"].as_f64().unwrap() - 2.0).abs() < 1e-3);
        assert_eq!(p["state"].as_u64(), Some(SLOTS.iter().position(|x| *x == "sprint").unwrap() as u64));
    }

    #[test]
    fn playback_follows_ground_speed() {
        let cfg = ModelCfg::mannequin();
        assert!((playback_speed("walk", 1.5, &cfg) - 1.0).abs() < 1e-6);
        assert!((playback_speed("run", 8.4, &cfg) - 2.0).abs() < 1e-6);
        assert_eq!(playback_speed("run", 100.0, &cfg), 3.0);
        assert_eq!(playback_speed("idle", 0.0, &cfg), 1.0);
        let mut c = cfg.clone();
        c.clip_speeds.insert("walk".into(), 3.0);
        assert!((playback_speed("walk", 1.5, &c) - 0.5).abs() < 1e-6);
    }
}
