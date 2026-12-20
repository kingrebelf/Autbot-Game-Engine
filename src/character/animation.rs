//! The one place the character talks to the animation system.
//!
//! `drive_animation` gets the character's locomotion state every frame and turns it into animation. Today:
//!
//! - a glTF body (`set_player_character {model}`) gets a clip by name from the clip map, with fallbacks when the
//!   model lacks a clip (sprint -> run -> walk, crouch_walk -> walk, fall -> jump -> idle ...), and its
//!   `animation_speed` follows the ground speed so the feet slide as little as the clip allows;
//! - the built-in mannequin (no model) is posed procedurally (mannequin.rs) from the same state.
//!
//! **When the animation graph lands**, replace the glTF branch of `drive_animation` with parameter writes such as
//! `set_anim_param(id, "speed", s.speed)`, `("direction", s.direction)`, `("grounded", s.grounded)`,
//! `("crouch", s.crouch)`, `("aim", s.aiming)` and `("state", s.action)`: `LocoState` already carries them.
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

/// Drive the body's animation from the locomotion state. THE ONLY PLACE THE CHARACTER TALKS TO THE ANIMATION
/// SYSTEM (see the module comment for how to switch it to the animation graph).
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
