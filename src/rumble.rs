//! Controller rumble. The engine asks for pulses (a landing, a hit, a crash, an explosion, a game's
//! own through the `rumble` tool or script function); `Rumble` mixes them into the strength of the
//! two motors, and main.rs sends that to the pad the player holds. A pad or a system without
//! rumble simply gets nothing.

use crate::engine::Engine;
use serde_json::{json, Value};

const MAX_PULSES: usize = 8;

#[derive(Clone, Copy, Debug)]
struct Pulse {
    low: f32,
    high: f32,
    left: f32,
    total: f32,
}

#[derive(Default)]
pub struct Rumble {
    pulses: Vec<Pulse>,
    /// Agent event sequence already read.
    seen: u64,
    /// The fastest the player fell in the last moments (m/s): how hard a landing is.
    fall: f32,
    /// A pad that can rumble is connected (main.rs).
    pub supported: bool,
}

impl Rumble {
    /// Start a pulse: strength 0..1 of the heavy motor (`low`) and of the light one (`high`).
    pub fn play(&mut self, low: f32, high: f32, seconds: f32) {
        let ok = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        let (low, high) = (ok(low), ok(high));
        let s = if seconds.is_finite() { seconds.clamp(0.0, 10.0) } else { 0.0 };
        if s <= 0.0 || low.max(high) < 0.01 {
            return;
        }
        if self.pulses.len() >= MAX_PULSES {
            // the one nearest its end makes room
            let i = (0..self.pulses.len()).min_by(|a, b| self.pulses[*a].left.total_cmp(&self.pulses[*b].left)).unwrap_or(0);
            self.pulses.remove(i);
        }
        self.pulses.push(Pulse { low, high, left: s, total: s });
    }

    pub fn stop(&mut self) {
        self.pulses.clear();
    }

    /// Move the pulses on and return the strength of the motors now (low, high), 0..1.
    pub fn step(&mut self, dt: f32) -> (f32, f32) {
        let (mut low, mut high) = (0.0f32, 0.0f32);
        for p in &mut self.pulses {
            // full strength, then dying away over the second half
            let f = (p.left / p.total * 2.0).clamp(0.0, 1.0);
            low = low.max(p.low * f);
            high = high.max(p.high * f);
            p.left -= dt.max(0.0);
        }
        self.pulses.retain(|p| p.left > 0.0);
        (low, high)
    }
}

/// How something `d` metres away is felt, 1 beside the player to 0 at `reach`.
fn near(d: f32, reach: f32) -> f32 {
    (1.0 - d / reach.max(0.1)).clamp(0.0, 1.0).powi(2)
}

/// The pulse an engine event gives (low, high, seconds), if any. `fall` is the speed the player came down
/// with, `at` the player's place, `driving` the vehicle they drive.
fn feel(kind: &str, d: &Value, fall: f32, at: [f64; 3], driving: Option<u32>) -> Option<(f32, f32, f32)> {
    let num = |k: &str| d.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let dist = || {
        let p: [f64; 3] = serde_json::from_value(d.get("position")?.clone()).ok()?;
        Some((0..3).map(|i| (p[i] - at[i]).powi(2)).sum::<f64>().sqrt() as f32)
    };
    let mine = |k: &str| driving.is_some() && d.get(k).and_then(|v| v.as_u64()) == driving.map(|v| v as u64);
    match kind {
        // an ordinary hop is not felt, a jump from a roof is
        "landed" => {
            let s = ((fall - 4.0) / 12.0).clamp(0.0, 1.0);
            (s > 0.02).then(|| (0.15 + 0.85 * s, 0.25 * s, 0.1 + 0.2 * s))
        }
        "player_fell" => Some((1.0, 0.7, 0.45)),
        "player_damaged" => {
            let s = ((num("amount") + num("armor_lost")) / 40.0).clamp(0.15, 1.0);
            Some((s, 0.6 * s + 0.2, 0.15 + 0.15 * s))
        }
        "player_died" => Some((1.0, 0.8, 0.7)),
        "weapon_fired" if d.get("by").and_then(|b| b.as_str()) == Some("player") => Some((0.12, 0.5, 0.07)),
        "explosion" => {
            let s = near(dist()?, num("radius").max(4.0) * 8.0);
            (s > 0.02).then_some((s, 0.7 * s, 0.25 + 0.45 * s))
        }
        "tree_landed" => {
            let s = 0.6 * near(dist()?, 45.0);
            (s > 0.02).then_some((s, 0.2 * s, 0.35))
        }
        "vehicle_collision" if mine("a") || mine("b") => {
            let s = (num("closing_speed_ms") / 18.0).clamp(0.1, 1.0);
            Some((s, 0.6 * s, 0.15 + 0.35 * s))
        }
        "vehicle_damage" if mine("id") => {
            // about 100 kJ is a small car into a wall at 45 km/h
            let s = (num("energy_j") / 100_000.0).max(0.0).sqrt().clamp(0.0, 1.0);
            (s > 0.05).then_some((s, 0.5 * s, 0.12 + 0.35 * s))
        }
        "vehicle_hit_character" if d.get("id").and_then(|b| b.as_str()) == Some("player") => Some((1.0, 0.8, 0.5)),
        _ => None,
    }
}

/// Once per engine update: what happened that the player would feel.
pub fn tick(e: &mut Engine, dt: f32) {
    let up = e.player.pos.normalize_or_zero();
    let down = -(e.player.vel.dot(up)) as f32;
    let fall = (e.rumble.fall * (-dt * 6.0).exp()).max(if down.is_finite() { down } else { 0.0 });
    e.rumble.fall = fall;
    let p = e.player_local();
    let news = e.agent.events_from(e.rumble.seen);
    e.rumble.seen = e.agent.next_seq();
    let k = e.settings.rumble.clamp(0.0, 1.0);
    for (kind, d) in news {
        if let Some((low, high, s)) = feel(&kind, &d, fall, [p.x, p.y, p.z], e.vehicles.driving) {
            e.rumble.play(low * k, high * k, s);
        }
        if kind == "landed" {
            e.rumble.fall = 0.0;
        }
    }
}

/// A pulse a game asks for, at the strength the player allows.
pub fn request(e: &mut Engine, low: f32, high: f32, seconds: f32) {
    let k = e.settings.rumble.clamp(0.0, 1.0);
    e.rumble.play(low * k, high * k, seconds);
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{num, Tool};
    vec![Tool::new("rumble", "input", "Shake the player's gamepad for a moment. The engine does this by itself for hard landings, hits, crashes, shots and explosions; use it for a game's own moments. Scaled by the player's rumble setting; does nothing without a pad that can rumble. Script: rumble(strength, seconds).")
        .param(num("low", "Strength of the heavy, slow motor, 0..1 (default 0.5).").range(0.0, 1.0))
        .param(num("high", "Strength of the light, fast motor, 0..1 (default: the same as low).").range(0.0, 1.0))
        .param(num("seconds", "How long (default 0.25; 0 stops everything).").range(0.0, 10.0))
        .returns("{supported}: whether a connected pad can rumble")
        .run(|e, p| {
            let low = p["low"].as_f64().unwrap_or(if p["high"].is_null() { 0.5 } else { 0.0 }) as f32;
            let high = p["high"].as_f64().map(|v| v as f32).unwrap_or(low);
            match p["seconds"].as_f64() {
                Some(s) if s <= 0.0 => e.rumble.stop(),
                s => request(e, low, high, s.unwrap_or(0.25) as f32),
            }
            Ok(json!({"supported": e.rumble.supported}))
        })]
}

/// The motors of the connected pads, driven once a frame.
#[derive(Default)]
pub struct Motors {
    /// the pads and the looping effects (heavy, light) whose gain is the strength
    fx: Option<(Vec<gilrs::GamepadId>, gilrs::ff::Effect, gilrs::ff::Effect)>,
    sent: (f32, f32),
    playing: bool,
    /// making the effects failed: do not try again until a pad is plugged in
    off: bool,
}

impl Motors {
    /// A pad came or went.
    pub fn pads_changed(&mut self) {
        *self = Motors::default();
    }

    /// Set the motors of `pad` (the one in the player's hands) to these strengths.
    pub fn drive(&mut self, g: &mut gilrs::Gilrs, pad: Option<gilrs::GamepadId>, low: f32, high: f32) {
        use gilrs::ff::{BaseEffect, BaseEffectType, EffectBuilder, Repeat, Replay, Ticks};
        let on = low.max(high) > 0.0;
        let ids: Vec<gilrs::GamepadId> = pad.filter(|id| g.connected_gamepad(*id).is_some_and(|p| p.is_ff_supported())).into_iter().collect();
        if ids.is_empty() || self.off || (!on && !self.playing) {
            return;
        }
        if self.fx.as_ref().is_none_or(|f| f.0 != ids) {
            let mut make = |kind: BaseEffectType| {
                EffectBuilder::new()
                    .add_effect(BaseEffect { kind, scheduling: Replay { play_for: Ticks::from_ms(1000), ..Default::default() }, envelope: Default::default() })
                    .repeat(Repeat::Infinitely)
                    .gain(0.0)
                    .gamepads(&ids)
                    .finish(g)
            };
            match (make(BaseEffectType::Strong { magnitude: u16::MAX }), make(BaseEffectType::Weak { magnitude: u16::MAX })) {
                (Ok(a), Ok(b)) => {
                    self.fx = Some((ids, a, b));
                    self.playing = false;
                    self.sent = (0.0, 0.0);
                }
                (a, b) => {
                    log::info!("no rumble: {:?} {:?}", a.err(), b.err());
                    self.off = true;
                    return;
                }
            }
        }
        let Some((_, strong, weak)) = &self.fx else { return };
        // (the errors only say that gilrs' own thread has ended: nothing to do about it)
        if on {
            if (low - self.sent.0).abs() > 0.02 || (high - self.sent.1).abs() > 0.02 || !self.playing {
                let _ = strong.set_gain(low);
                let _ = weak.set_gain(high);
                self.sent = (low, high);
            }
            if !self.playing {
                let _ = strong.play();
                let _ = weak.play();
                self.playing = true;
            }
        } else {
            let _ = strong.stop();
            let _ = weak.stop();
            self.playing = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulses_mix_and_die_away() {
        let mut r = Rumble::default();
        assert_eq!(r.step(0.1), (0.0, 0.0));
        r.play(0.5, 0.2, 1.0);
        r.play(0.1, 0.9, 0.2);
        assert_eq!(r.step(0.1), (0.5, 0.9), "the stronger wins on each motor");
        assert_eq!(r.step(0.15).0, 0.5);
        let (low, high) = r.step(0.5);
        assert!(low == 0.5 && high <= 0.2, "{low} {high}");
        let (low, _) = r.step(0.2);
        assert!(low > 0.0 && low < 0.5, "fades: {low}");
        r.step(0.2);
        assert_eq!(r.step(0.1), (0.0, 0.0), "over");
        for _ in 0..50 {
            r.play(1.0, 1.0, 5.0);
        }
        assert!(r.pulses.len() <= MAX_PULSES);
        r.play(f32::NAN, 9.0, f32::INFINITY);
        assert!(r.step(0.0).0 <= 1.0);
        r.stop();
        assert_eq!(r.step(0.0), (0.0, 0.0));
    }

    #[test]
    fn events_are_felt_as_hard_as_they_are() {
        let at = [0.0; 3];
        let f = |k: &str, d: Value, fall: f32, car: Option<u32>| feel(k, &d, fall, at, car).map(|p| p.0).unwrap_or(0.0);
        assert_eq!(f("landed", json!({}), 3.0, None), 0.0, "a hop");
        assert!(f("landed", json!({}), 14.0, None) > f("landed", json!({}), 7.0, None));
        let boom = |x: f64| json!({"position": [x, 0, 0], "radius": 5});
        assert!(f("explosion", boom(3.0), 0.0, None) > 0.7);
        assert!(f("explosion", boom(20.0), 0.0, None) < 0.5);
        assert_eq!(f("explosion", boom(400.0), 0.0, None), 0.0);
        let crash = json!({"a": 7, "b": 9, "closing_speed_ms": 12.0});
        assert!(f("vehicle_collision", crash.clone(), 0.0, Some(9)) > 0.5);
        assert_eq!(f("vehicle_collision", crash.clone(), 0.0, Some(3)), 0.0, "somebody else's crash");
        assert_eq!(f("vehicle_collision", crash, 0.0, None), 0.0);
        assert!(f("player_damaged", json!({"amount": 30.0}), 0.0, None) > f("player_damaged", json!({"amount": 5.0}), 0.0, None));
        assert_eq!(f("weapon_fired", json!({"by": 12}), 0.0, None), 0.0);
        assert_eq!(f("console", json!({}), 0.0, None), 0.0);
        assert!(feel("explosion", &json!({}), 0.0, at, None).is_none(), "no place given");
    }
}
