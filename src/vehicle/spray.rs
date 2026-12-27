//! What wheels throw up: smoke from a tyre that slides on tarmac, spray on a wet road, dust, gravel dust, sand,
//! snow and mud on open ground, water in a ford or a marsh. It says what the tyres are doing at a glance: a burnout, a locked wheel, a
//! drift. How much depends on how fast the wheel slides or rolls, on what (grip.rs) and how wet it is.
//!
//! Every car has one emitter per kind, standing where it began, and wheels add particles to it.

use super::grip::Under;
use super::levels::Level;
use crate::engine::Engine;
use glam::{DVec3, Vec3};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Metres from the player beyond which nobody sees it.
const REACH: f64 = 180.0;
/// An emitter's particles are placed relative to it: a car farther than this from it gets a new one.
const LEASH: f64 = 400.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Smoke,
    Spray,
    Dust,
    Sand,
    Snow,
    Mud,
    /// the water itself, off a wheel that runs in it
    Wash,
}

struct Plume {
    emitter: u32,
    at: DVec3,
    /// part of a particle still owed
    owed: f32,
}

#[derive(Default)]
pub struct Sprays {
    plumes: BTreeMap<(u32, Kind), Plume>,
}

impl Kind {
    fn style(self) -> (&'static str, Value) {
        match self {
            // (white and dense where the rubber burns, rolling out low and hanging about in the lee of the car)
            Kind::Smoke => ("smoke", json!({"rate": 0.0, "life": [1.6, 4.6], "speed": [0.2, 0.9], "spread": 80.0, "radius": 0.14, "gravity": -0.012, "drag": 1.5, "wind": 0.35, "turbulence": 0.7, "size": [0.38, 3.4], "color": ["#dededeb0", "#ececec00"], "max": 700})),
            Kind::Spray => ("steam", json!({"rate": 0.0, "life": [0.25, 0.8], "speed": [0.2, 1.3], "spread": 60.0, "radius": 0.12, "gravity": 0.22, "drag": 1.6, "wind": 0.5, "turbulence": 0.6, "kind": "mist", "size": [0.16, 1.7], "color": ["#ccd4d926", "#d4dbdf00"], "max": 900})),
            Kind::Dust => ("dust", json!({"burst": 0, "duration": 0.0, "life": [2.0, 5.5], "speed": [0.2, 1.1], "spread": 75.0, "radius": 0.2, "gravity": -0.004, "drag": 1.1, "wind": 0.6, "turbulence": 0.6, "size": [0.4, 4.4], "color": ["#a08c6c90", "#b4a48800"], "max": 800})),
            Kind::Sand => ("dust", json!({"burst": 0, "duration": 0.0, "life": [0.9, 2.6], "speed": [0.4, 1.8], "spread": 60.0, "radius": 0.18, "gravity": 0.10, "drag": 1.3, "size": [0.3, 2.4], "color": ["#c9ae7cb0", "#d2bc9200"], "max": 700})),
            Kind::Snow => ("dust", json!({"burst": 0, "duration": 0.0, "life": [0.7, 2.2], "speed": [0.4, 2.0], "spread": 60.0, "radius": 0.18, "gravity": 0.13, "drag": 1.4, "size": [0.25, 1.9], "color": ["#eef4fab8", "#f4f8fc00"], "max": 700})),
            Kind::Mud => ("splash", json!({"burst": 0, "duration": 0.0, "life": [0.5, 1.1], "speed": [0.5, 2.5], "spread": 40.0, "radius": 0.12, "gravity": 1.0, "drag": 0.2, "kind": "chip", "spin": 300.0, "size": [0.05, 0.035], "color": ["#33271bf0", "#33271b80"], "bounce": -1.0, "max": 500})),
            Kind::Wash => ("splash", json!({"burst": 0, "duration": 0.0, "life": [0.35, 0.9], "speed": [0.8, 3.6], "spread": 45.0, "radius": 0.1, "gravity": 0.8, "drag": 0.9, "size": [0.10, 0.42], "kind": "puff", "color": ["#eaf1f5b8", "#f0f5f800"], "bounce": -1.0, "max": 1800})),
        }
    }
}

/// What a wheel at `speed` m/s over the ground, sliding at `slip` m/s, throws up, and how many particles a second.
pub fn thrown(under: Under, wet: f64, speed: f64, slip: f64) -> Option<(Kind, f64)> {
    let (roll, slide) = ((speed - 4.0).max(0.0), (slip - 1.5).max(0.0));
    let dry = 1.0 - wet.clamp(0.0, 1.0);
    let (kind, rate) = match under {
        // rubber smokes when it slides faster than a braking tyre on its edge does
        Under::Asphalt | Under::Concrete | Under::Cobbles | Under::Rock if wet < 0.3 => (Kind::Smoke, (slip - 3.0).max(0.0) * 9.0),
        // a low fine mist at the tyres in town, a plume on the motorway (`mist`): always many small puffs, never a few big ones
        Under::Asphalt | Under::Concrete | Under::Cobbles | Under::Rock => (Kind::Spray, wet * (roll * 8.0 + slide * 4.0)),
        Under::Gravel | Under::Dirt if wet < 0.5 => (Kind::Dust, dry * (roll * 1.7 + slide * 6.0)),
        Under::Gravel => (Kind::Spray, wet * (roll * 1.5 + slide * 3.0)),
        Under::Dirt | Under::Mud => (Kind::Mud, roll * 3.0 + slide * 7.0),
        // turf holds its soil until a wheel tears it
        Under::Grass | Under::Leaves if wet < 0.4 => (Kind::Dust, (slip - 3.0).max(0.0) * 3.0),
        Under::Grass | Under::Leaves => (Kind::Mud, (slip - 2.5).max(0.0) * 4.0),
        Under::Sand => (Kind::Sand, dry * (roll * 2.5 + slide * 8.0)),
        Under::Snow => (Kind::Snow, roll * 2.5 + slide * 8.0),
        Under::Ice => (Kind::Snow, slide * 1.0),
    };
    (rate > 0.5).then_some((kind, rate.min(110.0)))
}

/// How large the puffs of spray are at `speed` m/s against those of a car on the motorway.
pub fn mist(speed: f64) -> f64 {
    (speed / 24.0).clamp(0.25, 1.15)
}

/// The water a wheel throws aside that runs `depth` metres deep in it, particles a second: a wet film is `thrown`'s
/// business, a hub-deep wheel throws no more than one half as deep.
pub fn wash(depth: f64, speed: f64, slip: f64) -> f64 {
    if depth <= 0.0 { 0.0 } else { ((depth / 0.12).min(1.0) * ((speed - 1.5).max(0.0) * 24.0 + (slip - 1.5).max(0.0) * 10.0)).min(360.0) }
}

/// Every frame, after the cars have moved.
pub fn tick(e: &mut Engine, dt: f64) {
    let me = e.sites[e.frame_body].to_local(e.player.pos);
    let wet = if e.settings.wetness >= 0.0 { e.settings.wetness } else { e.wetness.unwrap_or_default().surface } as f64;
    let mut out: Vec<((u32, Kind), DVec3, Vec3, f64, DVec3)> = vec![];
    for v in e.vehicles.list.iter().filter(|v| v.body == e.frame_body && v.lv.level != Level::Abstract) {
        let s = &v.sim;
        let d = s.com.distance(me);
        let speed = s.com_v.length();
        if d > REACH || s.flood.wet > 0.6 {
            continue;
        }
        let (fwd, up, _) = s.axes();
        let physical = v.lv.level.physical();
        for w in &s.wheels {
            // (a car that only follows its lane has no tyres to slide; it still throws up the rain)
            let (under, slip) = if physical {
                let p = (s.x[w.def.node1] + s.x[w.def.node2]) * 0.5;
                if w.contacts == 0 || w.broken_axle {
                    continue;
                }
                (s.ground.under(p.x, p.z), w.slip)
            } else {
                (Under::Asphalt, 0.0)
            };
            let hub = (s.x[w.def.node1] + s.x[w.def.node2]) * 0.5;
            let foot = hub - up * (w.def.radius * 0.92);
            // thrown off the tread backwards by a wheel that spins, dragged along behind one that is locked
            let spin = w.omega * w.def.radius - s.com_v.dot(fwd);
            let along = if physical { fwd * (-spin * 0.3).clamp(-9.0, 9.0) } else { DVec3::ZERO };
            let vel = s.com_v * 0.22 + along + DVec3::Y * (0.3 + 0.04 * (speed + slip).min(25.0));
            // fewer for cars farther off
            let far = 1.0 - d / REACH * 0.7;
            let surface = s.flood.water.map(|w| w.at.y).or(s.ground.sea).unwrap_or(f64::MIN);
            // (marsh mud lies in a few centimetres of water that is only drawn)
            let deep = (surface - foot.y).max(if under == Under::Mud { 0.02 } else { 0.0 });
            let washed = if physical { wash(deep, speed, slip) } else { 0.0 };
            if washed > 0.5 {
                let away = (foot - s.com).normalize_or_zero();
                let side = DVec3::new(away.x, 0.0, away.z) * (speed * 0.12).min(3.0);
                out.push(((v.id, Kind::Wash), foot, (vel + side).as_vec3(), washed * far, s.com_v));
            }
            // (under water there is no dust and no smoke)
            if surface - foot.y < 0.05
                && let Some((kind, rate)) = thrown(under, wet, speed, slip)
            {
                let lift = if kind == Kind::Spray { DVec3::Y * vel.y * (mist(speed) - 1.0) } else { DVec3::ZERO };
                out.push(((v.id, kind), foot, (vel + lift).as_vec3(), rate * far, s.com_v));
            }
        }
    }
    let mut sprays = std::mem::take(&mut e.vehicles.sprays);
    // plumes that have blown away
    sprays.plumes.retain(|_, p| {
        let gone = e.particles.emitters.get(&p.emitter).is_none_or(|m| m.alive() == 0);
        if gone {
            e.particles.emitters.remove(&p.emitter);
        }
        !gone
    });
    for (key, at, vel, rate, way) in out {
        if sprays.plumes.get(&key).is_some_and(|p| p.at.distance(at) > LEASH) {
            // what still hangs there ends by itself
            if let Some(old) = sprays.plumes.remove(&key).and_then(|p| e.particles.emitters.get_mut(&p.emitter)) {
                old.running = false;
            }
        }
        if !sprays.plumes.contains_key(&key) {
            let (preset, style) = key.1.style();
            let Ok(id) = e.particles.add_one(preset, &style, at.to_array()) else { continue };
            sprays.plumes.insert(key, Plume { emitter: id, at, owed: 1.0 });
        }
        let Some(p) = sprays.plumes.get_mut(&key) else { continue };
        let Some(em) = e.particles.emitters.get_mut(&p.emitter) else { continue };
        p.owed += (rate * dt) as f32;
        while p.owed >= 1.0 {
            p.owed -= 1.0;
            // (strung out along the way the wheel came this frame, not all at one spot)
            let back = way * (p.owed as f64 / (rate * dt).max(1.0)).min(1.0) * dt;
            em.throw((at - back - p.at).as_vec3(), vel, if key.1 == Kind::Spray { mist(way.length()) as f32 } else { 1.0 });
        }
    }
    e.vehicles.sprays = sprays;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheels_throw_up_what_they_run_on() {
        let kind = |u, wet, v, slip| thrown(u, wet, v, slip).map(|t| t.0);
        // rolling along a dry road throws up nothing; a burnout smokes; rain sprays
        assert_eq!(kind(Under::Asphalt, 0.0, 30.0, 0.3), None);
        assert_eq!(kind(Under::Asphalt, 0.0, 2.0, 12.0), Some(Kind::Smoke));
        assert_eq!(kind(Under::Asphalt, 1.0, 25.0, 0.3), Some(Kind::Spray));
        assert_eq!(kind(Under::Dirt, 0.0, 20.0, 0.5), Some(Kind::Dust));
        assert_eq!(kind(Under::Dirt, 1.0, 20.0, 0.5), Some(Kind::Mud));
        assert_eq!(kind(Under::Snow, 0.0, 15.0, 0.5), Some(Kind::Snow));
        assert_eq!(kind(Under::Sand, 0.0, 1.0, 0.0), None);
        // in town the spray is a fine mist: as many puffs as on the motorway or nearly, but small ones
        let wet = |v| thrown(Under::Asphalt, 1.0, v, 0.3).unwrap().1;
        assert!(wet(9.0) >= 35.0 && wet(25.0) > wet(9.0) && mist(9.0) < 0.5 && mist(30.0) > 1.0);
        // a ford splashes with speed and depth, and only when there is water
        assert_eq!(wash(-0.1, 20.0, 0.0), 0.0);
        assert!(wash(0.1, 12.0, 0.0) > wash(0.1, 5.0, 0.0) && wash(0.1, 12.0, 0.0) > wash(0.03, 12.0, 0.0));
        // more slip, more smoke, up to a limit
        let r = |s| thrown(Under::Asphalt, 0.0, 10.0, s).unwrap().1;
        assert!(r(10.0) > r(5.0) && r(500.0) <= 110.0);
    }
}
