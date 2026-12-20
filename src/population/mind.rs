//! Perception and reactions: residents see and hear what happens around them (the player, crashes, gunfire,
//! fights, explosions, anything a game reports with `population_stimulus`), feel something about it, remember
//! it, tell their friends, and react: flee, watch from a distance, go and help, or report it.
//!
//! The choice of reaction is a small behaviour tree per resident, weighted by personality:
//!
//! ```text
//! selector
//! ├─ sequence: threat? → afraid enough? → FLEE (run away, then home)
//! ├─ sequence: someone hurt (accident)? → caring and brave? → HELP (go to it)
//! ├─ sequence: curious and not afraid? → WATCH (stop at a distance, face it)
//! └─ IGNORE (carry on, but remember)
//! ```
//! plus, in parallel, REPORT (a `witness_report` event) for serious things, by the conscientious.

use super::genesis::{d2, Rng};
use super::model::*;
use serde::{Deserialize, Serialize};

/// Something that can be seen or heard.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Stimulus {
    /// gunshot, explosion, fight, accident, crash, scream, fire, siren, music, performance, near_miss, bumped, theft,
    /// gift, help, or any word a game uses
    pub kind: String,
    pub at: [f32; 2],
    /// game hours (absolute) when it happened
    pub time: f64,
    /// 0..1 how strong (a scuffle 0.3, a gunshot 0.9)
    pub intensity: f32,
    /// heard up to this far (metres); seen up to the sight range
    pub radius: f32,
    /// who did it: "player", a resident id, or ""
    #[serde(default)]
    pub by: String,
}

/// What a kind of stimulus means: (threat 0..1, someone hurt, how it feels -1..1, default hearing radius, serious).
pub fn meaning(kind: &str) -> (f32, bool, f32, f32, bool) {
    match kind {
        "gunshot" | "gunfire" | "shooting" => (1.0, false, -0.9, 450.0, true),
        "explosion" | "blast" => (1.0, true, -0.9, 900.0, true),
        "fight" | "assault" | "attack" => (0.7, true, -0.6, 40.0, true),
        "accident" | "crash" | "collision" => (0.35, true, -0.5, 120.0, true),
        "fire" => (0.6, false, -0.6, 60.0, true),
        "scream" => (0.5, true, -0.5, 80.0, false),
        "theft" | "robbery" | "mugging" => (0.6, false, -0.7, 25.0, true),
        "near_miss" | "reckless_driving" => (0.6, false, -0.5, 15.0, false),
        "bumped" | "shove" => (0.15, false, -0.3, 3.0, false),
        "siren" | "alarm" => (0.2, false, -0.1, 300.0, false),
        "argument" => (0.15, false, -0.2, 25.0, false),
        "music" | "performance" | "celebration" | "parade" | "fireworks" => (0.0, false, 0.5, 60.0, false),
        "gift" | "help" | "kindness" => (0.0, false, 0.7, 5.0, false),
        _ => (0.2, false, -0.1, 40.0, false),
    }
}

/// Kinds the population understands by name (others are treated as a mild disturbance).
pub fn known(kind: &str) -> bool {
    matches!(kind, "gunshot" | "gunfire" | "shooting" | "explosion" | "blast" | "fight" | "assault" | "attack" | "accident" | "crash" | "collision" | "fire" | "scream" | "theft" | "robbery" | "mugging" | "near_miss" | "reckless_driving" | "bumped" | "shove" | "siren" | "alarm" | "argument" | "music" | "performance" | "celebration" | "parade" | "fireworks" | "gift" | "help" | "kindness")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reaction {
    Flee,
    Help,
    Watch,
    Enjoy,
    Ignore,
}

impl Reaction {
    pub fn name(&self) -> &'static str {
        match self {
            Reaction::Flee => "flee",
            Reaction::Help => "help",
            Reaction::Watch => "watch",
            Reaction::Enjoy => "enjoy",
            Reaction::Ignore => "ignore",
        }
    }
}

/// Can this resident perceive the stimulus? `facing`: their heading (radians, 0 = north/-z) if they have a body.
/// Returns how strongly (0 = not at all): seeing it counts fully, only hearing it counts less, indoors less again.
pub fn perceive(pos: [f32; 2], facing: Option<f32>, indoors: bool, night: bool, s: &Stimulus) -> f32 {
    let d = d2(pos, s.at).sqrt();
    let sight = if night { 25.0 } else { 60.0 };
    let mut seen = false;
    if !indoors && d < sight {
        seen = match facing {
            Some(yaw) => {
                if d < 4.0 {
                    true
                } else {
                    let dir = [yaw.sin(), -yaw.cos()];
                    let to = [(s.at[0] - pos[0]) / d, (s.at[1] - pos[1]) / d];
                    dir[0] * to[0] + dir[1] * to[1] > 80f32.to_radians().cos()
                }
            }
            None => true,
        };
    }
    let heard = d < s.radius;
    if !seen && !heard {
        return 0.0;
    }
    let fall = if seen { 1.0 - d / sight * 0.4 } else { (1.0 - d / s.radius).max(0.0) * 0.8 };
    let walls = if indoors { 0.5 } else { 1.0 };
    (s.intensity * fall * walls).clamp(0.0, 1.0)
}

/// The behaviour tree: pick a reaction to a perceived stimulus of strength `k`.
pub fn choose(r: &Resident, s: &Stimulus, k: f32, rng: &mut Rng) -> (Reaction, bool) {
    let (threat, hurt, feeling, _, serious) = meaning(&s.kind);
    let p = r.personality;
    let fear = r.mood.fear.max(threat * k * (0.55 + p.neuroticism * 0.6 - p.extraversion * 0.1)) + if r.age < 13.0 || r.age > 75.0 { 0.2 } else { 0.0 };
    let reaction = if threat > 0.0 && fear > 0.45 {
        Reaction::Flee
    } else if hurt && p.agreeableness > 0.55 && fear < 0.4 && r.age >= 16.0 && rng.chance(0.4 + p.agreeableness * 0.4) {
        Reaction::Help
    } else if feeling > 0.2 && threat == 0.0 {
        if rng.chance(0.3 + p.extraversion * 0.5) { Reaction::Enjoy } else { Reaction::Ignore }
    } else if fear < 0.45 && rng.chance(0.2 + p.openness * 0.6) && k > 0.15 {
        Reaction::Watch
    } else {
        Reaction::Ignore
    };
    // report serious things (and things the player did) when conscientious enough
    let report = serious && k > 0.12 && rng.chance(0.15 + p.conscientiousness * 0.5);
    (reaction, report)
}

/// Feel, remember and change opinions; returns true when it was about the player.
pub fn feel(r: &mut Resident, s: &Stimulus, k: f32, day: i64, hour: f32) -> bool {
    let (threat, _, feeling, _, _) = meaning(&s.kind);
    let p = r.personality;
    r.mood.fear = (r.mood.fear + threat * k * (0.6 + p.neuroticism * 0.6)).min(1.0);
    r.mood.arousal = (r.mood.arousal + k * 0.6).min(1.0);
    r.mood.valence = (r.mood.valence + feeling * k * 0.5).clamp(-1.0, 1.0);
    let by_player = s.by == "player";
    if by_player {
        r.opinion_of_player = (r.opinion_of_player + feeling * k * 0.6).clamp(-1.0, 1.0);
        if feeling < 0.0 {
            r.mood.anger = (r.mood.anger + k * (1.0 - p.agreeableness) * 0.8).min(1.0);
        }
    }
    // one memory per event: a stronger sight of the same thing replaces a weaker one
    let what = format!("{} {}", if k > 0.5 { "saw" } else { "heard" }, s.kind.replace('_', " "));
    if let Some(m) = r.memory.iter_mut().find(|m| m.at == s.at && m.day == day && (m.hour - hour).abs() < 0.2 && m.who == s.by) {
        if k > m.strength {
            m.strength = k;
            m.what = what;
        }
    } else {
        r.memory.push(Memory { day, hour, what, who: s.by.clone(), at: s.at, strength: k.max(0.1), feeling });
        if r.memory.len() > 32 {
            let weakest = r.memory.iter().enumerate().min_by(|a, b| a.1.strength.total_cmp(&b.1.strength)).map(|x| x.0).unwrap();
            r.memory.remove(weakest);
        }
    }
    by_player
}

/// Gossip: what a resident remembers about the player rubs off on a friend they spend time with.
pub fn gossip(teller: &Resident, listener: &mut Resident, dh: f32) {
    let trust = listener.relations.iter().find(|x| x.id == teller.id).map(|x| x.affinity.max(0.0)).unwrap_or(0.0);
    if trust <= 0.0 {
        return;
    }
    let news: f32 = teller.memory.iter().filter(|m| m.who == "player").map(|m| m.feeling * m.strength).sum();
    if news.abs() < 0.01 {
        return;
    }
    let k = (dh * 0.5 * trust).min(0.5);
    let target = (news * 0.5).clamp(-1.0, 1.0);
    if (target < 0.0 && listener.opinion_of_player > target) || (target > 0.0 && listener.opinion_of_player < target) {
        listener.opinion_of_player += (target - listener.opinion_of_player) * k;
    }
}

/// A point `dist` metres from `from`, directly away from `threat`.
pub fn away(from: [f32; 2], threat: [f32; 2], dist: f32) -> [f32; 2] {
    let d = d2(from, threat).sqrt().max(0.1);
    let (ux, uz) = if d > 0.2 { ((from[0] - threat[0]) / d, (from[1] - threat[1]) / d) } else { (1.0, 0.0) };
    [from[0] + ux * dist, from[1] + uz * dist]
}

/// A spot `dist` metres short of `target`, on the line from `from`.
pub fn short_of(from: [f32; 2], target: [f32; 2], dist: f32) -> [f32; 2] {
    let d = d2(from, target).sqrt();
    if d <= dist {
        return from;
    }
    let f = (d - dist) / d;
    [from[0] + (target[0] - from[0]) * f, from[1] + (target[1] - from[1]) * f]
}
