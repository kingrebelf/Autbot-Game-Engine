//! What makes a sound in the world, and what it sounds like: the weather and the
//! wildlife around the listener (`surroundings`, `ambience`), the engine's
//! events (shots, blasts, crashes, doors, missions...) and things that go on for a
//! while (fires, crowds, sirens). audio.rs places the voices; this file decides
//! which ones there are.

use super::{changed_surface, effect, entity_pos, place, Anchor};
use crate::audio_dsp::{self as dsp, AmbParams, Cmd, Play, Sound};
use crate::audio_foley::{Shoe, Surface};
use crate::audio_fx::{Fx, Gun, Mat, Ui};
use crate::audio_spatial::{self as sp, Falloff, Obstacle};
use crate::engine::Engine;
use glam::{DVec2, DVec3, Vec3};
use serde_json::Value;
use std::collections::HashMap;

/// What the listener's surroundings are like (refreshed a few times a second).
#[derive(Clone, Copy, Debug, Default)]
pub struct Around {
    pub conifer: f32,
    pub surf: f32,
    pub stream: f32,
    pub hard: f32,
    pub roof: f32,
    pub indoors: f32,
    pub temp: f32,
    pub town: f32,
    pub wetland: f32,
    pub coast: f32,
}

/// Which looping thing in the world a voice belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Loop {
    Fire(u32),
    /// a city event, and which of its sounds
    City(u32, u8),
    Siren(u32),
}

#[derive(Default)]
pub struct Heard {
    pub around: Around,
    loops: HashMap<Loop, u64>,
    /// open sea around: (where it was looked for, on which water level; distance, how much of the horizon)
    sea: Option<(DVec3, f64, f64, f32)>,
    /// when each kind of sound last started, so that a burst of events is not a burst of copies
    last: HashMap<&'static str, f64>,
    last_strike: f64,
    timer: f32,
    /// fireworks, hammering: when the next one goes off
    next_bang: HashMap<u32, f64>,
    /// how far each walking character near the listener has come since its last step
    strides: HashMap<u32, (DVec3, f32)>,
    /// how hard the ground is under each vehicle (tyres squeal on it or scrabble)
    pub ground: HashMap<u32, f32>,
    // the menu, for its clicks
    menu: (bool, usize),
    driving: Option<u32>,
}

impl Heard {
    pub fn clear(&mut self) {
        self.loops.clear();
        self.sea = None;
    }
}

/// A number in 0..1 from any integer.
fn hash(x: u64) -> f32 {
    let mut h = x.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h ^= h >> 29;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    ((h >> 40) as f32) / (1u64 << 24) as f32
}

// ------------------------------------------------------------------ the air, the ground, the wildlife

/// How closed in the point is by boxes around it: (a roof overhead 0..1, walls and roof together 0..1).
pub fn shelter(me: DVec3, boxes: &[Obstacle]) -> (f32, f32) {
    // from a little way off the head, so that the box one stands on does not count
    let hit = |d: DVec3, far: f64| boxes.iter().any(|o| sp::segment_hits(me + d * 0.1, me + d * far, o));
    let mut up = 0;
    for (x, z) in [(0.0, 0.0), (0.35, 0.0), (-0.35, 0.0), (0.0, 0.35), (0.0, -0.35)] {
        up += hit(DVec3::new(x, 1.0, z).normalize(), 18.0) as i32;
    }
    let roof = up as f32 / 5.0;
    if roof == 0.0 {
        return (0.0, 0.0);
    }
    let walls = (0..8).filter(|k| hit(DVec3::new((*k as f64 * 0.7854).cos(), 0.05, (*k as f64 * 0.7854).sin()), 14.0)).count() as f32 / 8.0;
    // a roof on posts keeps the rain off but lets the sound in
    (roof, roof * walls * walls)
}

/// How much of the sky over a point (local frame) is kept off by roofs and floors, 0..1: no rain falls on a camera
/// that stands indoors.
pub fn roof_over(e: &Engine, at: DVec3) -> f32 {
    let c = e.scripts.ctx.borrow();
    let mut boxes = vec![];
    for ent in c.entities.iter() {
        let half = Vec3::from(ent.scale).as_dvec3() * 0.5;
        let r = half.length();
        let (x, z) = (ent.position[0] as f64 - at.x, ent.position[2] as f64 - at.z);
        // (a snapped entity's height is not known here: roofs are never snapped)
        let over = ent.position[1] as f64 + half.y.max(half.x).max(half.z) > at.y && ent.position[1] as f64 - half.y < at.y + 18.0;
        if !ent.collider || ent.snap_to_ground || !over || half.x.max(half.z) < 0.5 || x * x + z * z > (r + 6.0) * (r + 6.0) || ent.mesh.starts_with("tree:") {
            continue;
        }
        if let Some(p) = entity_pos(e, ent) {
            boxes.push(Obstacle { center: p, half, rot: ent.rotation_quat().as_dquat() });
        }
    }
    shelter(at, &boxes).0
}

/// Air temperature (C) from the biome's place on the scale from pole (0) to equator (1), the season, the
/// hour and the weather. A rough figure, good enough for a cricket.
pub fn temperature(warmth: f32, winter: f32, sun_deg: f32, rain: f32) -> f32 {
    -16.0 + 44.0 * warmth - 12.0 * winter * (1.0 - 0.6 * warmth) + 7.0 * (sun_deg / 45.0).clamp(-0.7, 1.0) - 3.0 * rain
}

/// Refresh `Around` (a few times a second).
pub fn surroundings(e: &mut Engine) {
    let me = e.player_local();
    let head = e.audio.listener.pos;
    let biome = e.audio.biome.to_ascii_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|k| biome.contains(k));
    let mut a = Around::default();
    a.conifer = if has(&["taiga", "boreal", "conifer", "pine", "spruce", "alpine", "subalpine"]) { 0.9 } else if has(&["montane", "mediterranean"]) { 0.5 } else { 0.1 };
    a.wetland = if has(&["marsh", "swamp", "wetland", "bog", "mangrove", "fen"]) { 1.0 } else { 0.0 };
    // water: the sea breaks on its shore, a lake laps, a river runs
    let body = e.body().clone();
    if body.has_water {
        let sea = body.sea_level as f64;
        let known = e.audio.heard.sea.filter(|k| k.1 == sea && (k.0 - me).length() < 6.0);
        let (mut near_sea, mut near) = known.map_or((0.0f32, f64::MAX), |k| (k.3, k.2));
        for r in [15.0f64, 45.0, 110.0, 260.0].into_iter().filter(|_| known.is_none()) {
            for k in 0..8 {
                let an = k as f64 * 0.7854 + r;
                let q = e.query_point((me.x + an.cos() * r) as f32, (me.z + an.sin() * r) as f32);
                if q["underwater"].as_bool() == Some(true) && q["height"].as_f64().unwrap_or(1e9) < sea {
                    near = near.min(r);
                    near_sea += 1.0 / 8.0;
                }
            }
            if near < f64::MAX {
                break;
            }
        }
        if known.is_none() {
            e.audio.heard.sea = Some((me, sea, near, near_sea));
        }
        let above = (me.y - sea).max(0.0) as f32;
        if near < f64::MAX && above < 200.0 {
            let d = (near as f32).max(above);
            // enough open water one way means waves; the setting for wind drives their height
            a.coast = 1.0 / (1.0 + d / 120.0);
            let waves = (0.35 + 0.5 * e.settings.wind).min(1.2);
            a.surf = (near_sea.clamp(0.25, 0.6) / 0.6) * waves / (1.0 + d / 45.0);
        }
        // the water audio.rs found close by, if it is not the sea
        if let Some((d, fall)) = e.falls.nearest(me.x, me.z) {
            let k = 1.0 / (1.0 + (d as f32 / 14.0).powi(2));
            a.stream = k * if fall { 1.0 } else { 0.55 };
        }
    }
    // paving
    let surface = e.audio.surface;
    a.hard = match surface {
        Surface::Asphalt | Surface::Concrete | Surface::Tile | Surface::Metal => 1.0,
        Surface::Rock => 0.8,
        Surface::Wood | Surface::Gravel => 0.5,
        _ => 0.0,
    };
    // a roof, walls, a zone that says it is a room, a car around us
    let (roof, indoors) = {
        let mut boxes = vec![];
        let c = e.scripts.ctx.borrow();
        for ent in c.entities.iter() {
            let (x, z) = (ent.position[0] as f64 - head.x, ent.position[2] as f64 - head.z);
            let r = ent.scale[0].max(ent.scale[2]) as f64;
            if !ent.collider || r < 1.0 || x * x + z * z > (r + 16.0) * (r + 16.0) || ent.mesh.starts_with("tree:") {
                continue;
            }
            if let Some(p) = entity_pos(e, ent) {
                let q = ent.rotation_quat().as_dquat();
                boxes.push(Obstacle { center: p, half: DVec3::new(ent.scale[0] as f64, ent.scale[1] as f64, ent.scale[2] as f64) * 0.5, rot: q });
                if boxes.len() >= 400 {
                    break;
                }
            }
        }
        shelter(head, &boxes)
    };
    a.roof = roof;
    a.indoors = indoors;
    if let Some(z) = e.audio.zone_now.and_then(|i| e.audio.zones.get(i)) {
        let depth = (z.depth(head) / 1.5).clamp(0.0, 1.0) as f32;
        match z.preset.as_str() {
            "small_room" | "bathroom" | "hall" | "cathedral" | "garage" | "car_interior" => {
                a.indoors = a.indoors.max(depth);
                a.roof = a.roof.max(depth);
            }
            "cave" | "tunnel" => a.indoors = a.indoors.max(depth), // rock overhead: nothing drums on it
            _ => {}
        }
    }
    if e.vehicles.driving.is_some() {
        a.roof = a.roof.max(0.8);
        a.indoors = a.indoors.max(0.55);
        a.hard = 1.0;
    }
    // a town: tall things around, or people and traffic
    let people = e.population.events.len().min(4) as f32 * 0.1;
    let cars = crate::traffic::world::with_manager(e, |m| m.sim.cars.len()).unwrap_or(0);
    a.town = (e.audio.tall_neighbours as f32 / 10.0 + (cars as f32 / 60.0) + people).min(1.0) * (cars > 0 || !e.population.places.is_empty()) as i32 as f32;
    let sun = e.scripts.ctx.borrow().phys.sun_elevation as f32;
    let warmth = e.wx_place.map(|w| w.3).unwrap_or(0.5);
    let winter = ((e.settings.season - 3.5).abs() < 0.75) as i32 as f32;
    a.temp = temperature(warmth, winter, sun, e.settings.rain);
    if e.settings.snow_cover > 0.4 {
        a.temp = a.temp.min(1.0);
    }
    e.audio.heard.around = a;
    // the ground under the cars that can be heard
    let cars: Vec<(u32, DVec3)> = e.vehicles.list.iter().filter(|v| v.body == e.frame_body && (v.sim.com - head).length() < 250.0).map(|v| (v.id, v.sim.com)).collect();
    let mut under = HashMap::new();
    for (id, p) in cars {
        let hard = matches!(changed_surface(e, p), Surface::Asphalt | Surface::Concrete | Surface::Rock);
        under.insert(id, hard as i32 as f32);
    }
    e.audio.heard.ground = under;
}

/// Everything the mixer's ambience needs, for this frame.
pub fn ambience(e: &Engine, bus_gain: [f32; dsp::NBUS]) -> AmbParams {
    let (air, sun) = {
        let c = e.scripts.ctx.borrow();
        (c.phys.air, c.phys.sun_elevation as f32)
    };
    let has_air = air > 1e-6;
    let under = e.player.head_under_water;
    let base = AmbParams { bus_gain, underwater: under, yaw: e.audio.listener.yaw_deg as f32, ..Default::default() };
    if !has_air {
        return AmbParams { wind: 0.0, ..base };
    }
    let me = e.player_local();
    let ground = e.ground_on(e.frame_body, me.x, me.z);
    let above = (me.y as f32 - ground).max(0.0);
    let low = (1.0 - above / 300.0).clamp(0.0, 1.0);
    let s = &e.settings;
    let a = e.audio.heard.around;
    let forest = e.audio.forest * low;
    let life = life(sun, a.temp, s.rain, s.wind, forest, a.wetland);
    // moving through the air is wind too: a fast car's window, a fall
    let rush = (e.audio.listener.vel.length() as f32 / 28.0).powi(2).min(1.6) * if e.vehicles.driving.is_some() { 0.5 } else { 1.0 };
    AmbParams {
        // the trees around take the wind off the listener; it is stronger on high ground and in the air
        wind: (s.wind * (0.75 + above / 400.0).min(2.0) * (1.0 - 0.35 * e.audio.forest) + rush).min(2.0),
        forest,
        conifer: a.conifer,
        water: (e.audio.water * (1.0 - a.surf)).max(e.player.in_water as i32 as f32 * 0.8) * low,
        surf: a.surf,
        stream: a.stream,
        rain: s.rain.clamp(0.0, 1.0) * low.max(0.25),
        snow: s.snow.clamp(0.0, 1.0).max(0.7 * (s.snow_cover > 0.5) as i32 as f32),
        hard: a.hard,
        roof: a.roof,
        indoors: a.indoors,
        birds: life.birds * low * !under as i32 as f32,
        night_birds: life.night,
        gulls: (a.coast - 0.35).max(0.0) * 1.2 * life.day * (1.0 - s.rain) * low,
        insects: life.crickets * low,
        cicadas: life.cicadas * low,
        frogs: life.frogs * low,
        temp: a.temp,
        town: a.town * low.max(0.3),
        ..base
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Life {
    pub day: f32,
    pub night: f32,
    pub birds: f32,
    pub crickets: f32,
    pub cicadas: f32,
    pub frogs: f32,
}

/// Which animals call: birds from first light (loudest around sunrise, a second, smaller peak at dusk), owls
/// and nightingales after dark, crickets on warm evenings, cicadas in the heat, frogs near water at night.
pub fn life(sun_deg: f32, temp: f32, rain: f32, wind: f32, forest: f32, wetland: f32) -> Life {
    let ss = |a: f32, b: f32, x: f32| crate::noise::smoothstep(a, b, x);
    let day = ss(-7.0, 2.0, sun_deg);
    let chorus = (-((sun_deg - 1.0) / 6.0).powi(2)).exp();
    let calm = (1.15 - 0.45 * wind).clamp(0.1, 1.0);
    let warm = ss(-4.0, 9.0, temp);
    let dry = (1.0 - 1.5 * rain).clamp(0.0, 1.0);
    let trees = 0.15 + 0.85 * forest;
    let night = 1.0 - day;
    Life {
        day,
        night,
        birds: (trees * calm * dry * (0.25 + 0.75 * warm) * (day * (0.42 + 0.7 * chorus) + night * 0.28 * forest)).min(1.0),
        crickets: ss(3.0, -4.0, sun_deg) * ss(9.0, 17.0, temp) * calm * (0.4 + 0.6 * (1.0 - forest)) * (1.0 - rain).max(0.0),
        cicadas: ss(12.0, 30.0, sun_deg) * ss(24.0, 30.0, temp) * forest.sqrt() * dry,
        frogs: ss(4.0, -4.0, sun_deg) * ss(8.0, 15.0, temp) * wetland,
    }
}

// ------------------------------------------------------------------ events

/// Start a sound effect somewhere: it arrives when its sound does.
fn at(e: &mut Engine, fx: Fx, name: &str, pos: DVec3, gain: f32) -> Option<u64> {
    let (min, max) = fx.reach();
    let d = (pos - e.audio.listener.pos).length();
    if d >= max as f64 || gain <= 0.0 {
        return None;
    }
    let mut play = Play::new(fx.into(), 1.0, 0.0, dsp::BUS_EFFECTS, name);
    play.pitch = 0.95 + 0.1 * hash(e.audio.next_id ^ 0x5bd1);
    play.looping = fx.is_loop();
    if !fx.is_loop() {
        play.delay = (d / sp::SPEED_OF_SOUND) as f32;
    }
    Some(place(e, play, Anchor::Fixed(pos), Falloff { min, max, rolloff: 1.0 }, gain))
}

fn ui(e: &mut Engine, u: Ui, gain: f32) {
    e.audio.send(Cmd::Play(Play::new(Fx::Ui(u).into(), gain, 0.0, dsp::BUS_UI, "ui")));
}

/// May a sound of this kind start again?
fn ready(e: &mut Engine, kind: &'static str, gap: f64) -> bool {
    let now = e.time;
    let last = e.audio.heard.last.entry(kind).or_insert(f64::MIN);
    if now - *last < gap && now >= *last {
        return false;
    }
    *last = now;
    true
}

fn position(d: &Value) -> Option<DVec3> {
    let a = d["position"].as_array()?;
    Some(DVec3::new(a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?))
}

fn on_ground(e: &Engine, x: f64, z: f64, up: f64) -> DVec3 {
    DVec3::new(x, e.ground_on(e.frame_body, x, z) as f64 + up, z)
}

/// Where the thing an event names is.
fn whereabouts(e: &Engine, d: &Value) -> Option<DVec3> {
    if let Some(p) = position(d) {
        return Some(p);
    }
    let id = d["id"].as_u64().or(d["entity"].as_u64())? as u32;
    let c = e.scripts.ctx.borrow();
    c.entities.iter().find(|x| x.id == id).and_then(|x| entity_pos(e, x))
}

fn material_of(e: &Engine, id: Option<u64>) -> Option<Mat> {
    let id = id? as u32;
    let c = e.scripts.ctx.borrow();
    let x = c.entities.iter().find(|x| x.id == id)?;
    Some(if x.material.is_empty() { Mat::Stone } else { Mat::guess(&x.material) })
}

fn gunshot(e: &mut Engine, d: &Value) {
    let id = d["weapon"].as_str().unwrap_or("");
    let kind = d["kind"].as_str().unwrap_or("");
    let head = e.audio.listener.pos;
    let mine = d["by"].as_str() == Some("player");
    let pos = position(d).map(|p| p + DVec3::Y * 1.4).unwrap_or(head);
    let fx = match kind {
        "melee" => Fx::Whoosh,
        "thrown" | "grenade" | "throwable" => Fx::Whoosh,
        "launcher" | "rocket" => Fx::Gunshot(Gun::Shotgun),
        _ => Fx::Gunshot(Gun::guess(&format!("{id} {kind}"))),
    };
    let gun = matches!(fx, Fx::Gunshot(_));
    if mine {
        // in the listener's own hands: a step ahead, not inside the head
        let ahead = head + e.audio.listener.forward() * 0.8 - DVec3::Y * 0.2;
        at(e, fx, if gun { "gunshot" } else { "whoosh" }, ahead, if gun { 0.9 } else { 0.5 });
    } else {
        at(e, fx, if gun { "gunshot" } else { "whoosh" }, pos, 1.0);
    }
}

/// One of the engine's events.
pub fn event(e: &mut Engine, kind: &str, d: &Value) {
    let head = e.audio.listener.pos;
    match kind {
        "tree_damaged" | "tree_limbed" => {
            if let Some(p) = position(d) {
                at(e, Fx::Chop, "chop", p, 0.8);
            }
        }
        "tree_felled" => {
            if let Some(p) = position(d) {
                at(e, Fx::Chop, "chop", p, 0.8);
                at(e, Fx::Creak, "creak", p + DVec3::Y * 2.0, 0.8);
            }
        }
        "tree_landed" => {
            let speed = d["crown_speed"].as_f64().unwrap_or(10.0) as f32;
            if let Some(p) = position(d) {
                at(e, Fx::Crash, "crash", p, (0.4 + speed / 30.0).min(1.0));
            }
        }
        "entity_splash" => {
            let (speed, size) = (d["speed"].as_f64().unwrap_or(3.0).abs(), d["size"].as_f64().unwrap_or(1.0));
            if let Some(p) = position(d) {
                let hard = ((speed * size.max(0.1).sqrt()) as f32 / 12.0).clamp(0.08, 1.0);
                at(e, Fx::Splash(hard), "splash", p, hard);
            }
        }
        "entity_hit" => {
            let speed = d["speed"].as_f64().unwrap_or(4.0) as f32;
            let m = material_of(e, d["id"].as_u64()).unwrap_or(Mat::Stone);
            if let Some(p) = position(d) {
                let hard = ((speed - 2.0) / 16.0).clamp(0.05, 1.0);
                at(e, Fx::Impact(m, hard), "impact", p, 0.35 + 0.65 * hard);
                if m == Mat::Glass && speed > 6.0 {
                    at(e, Fx::GlassBreak(hard), "glass_break", p, 0.9);
                }
            }
        }
        "entered_water" => {
            let fall = (e.audio.prev_vy.abs() / 12.0).clamp(0.15, 1.0);
            e.audio.send(effect(Fx::Splash(fall).into(), 0.35 + 0.5 * fall, 0.0, "splash"));
        }
        "game_saved" => ui(e, Ui::Confirm, 0.5),
        // ---- fighting
        "weapon_fired" => gunshot(e, d),
        "weapon_empty" => e.audio.send(effect(Fx::Empty.into(), 0.6, 0.08, "gun_empty")),
        "weapon_reload_started" => e.audio.send(effect(Fx::Reload.into(), 0.6, 0.08, "gun_reload")),
        "explosion" => {
            // (a charge: blasts scale with the cube root of it, and a hand grenade holds about 150 g)
            let size = match d["kg_tnt"].as_f64() {
                Some(kg) => (kg / 0.15).cbrt() as f32,
                None => d["radius"].as_f64().unwrap_or(6.0) as f32 / 7.0,
            };
            if let Some(p) = position(d) {
                at(e, Fx::Explosion(size.clamp(0.3, 4.0)), "explosion", p, 1.0);
            }
        }
        "entity_damaged" => {
            let hard = d["damage"].as_f64().unwrap_or(0.3).clamp(0.1, 1.0) as f32;
            if let Some(p) = position(d) {
                at(e, Fx::Impact(Mat::guess(d["material"].as_str().unwrap_or("")), 0.3 + 0.4 * hard), "impact", p, 0.4 + 0.4 * hard);
            }
        }
        "entity_broken" => {
            let m = Mat::guess(d["material"].as_str().unwrap_or(""));
            // from a flower pot to a wall
            let heavy = ((d["mass"].as_f64().unwrap_or(20.0).max(1.0) as f32).log10() / 3.5).clamp(0.15, 1.0);
            if let Some(p) = position(d) {
                match m {
                    Mat::Glass => at(e, Fx::GlassBreak(heavy), "glass_break", p, 0.9),
                    Mat::Wood => at(e, Fx::Crash, "crash", p, 0.3 + 0.7 * heavy),
                    _ => at(e, Fx::Impact(m, 0.6 + 0.4 * heavy), "impact", p, 0.5 + 0.5 * heavy),
                };
            }
        }
        "windows_broken" => {
            if let Some(p) = position(d) {
                at(e, Fx::GlassBreak(1.0), "glass_break", p, 0.9);
            }
        }
        "building_damaged" => {
            if let Some(p) = position(d) {
                at(e, Fx::Impact(Mat::Stone, 1.0), "impact", p, 1.0);
            }
        }
        "actor_damaged" | "player_damaged" => {
            if kind == "player_damaged" {
                if ready(e, "hurt", 0.08) {
                    e.audio.send(effect(Fx::Impact(Mat::Flesh, 0.6).into(), 0.6, 0.0, "hit"));
                }
            } else if let Some(p) = whereabouts(e, d) {
                at(e, Fx::Impact(Mat::Flesh, 0.5), "hit", p + DVec3::Y * 1.2, 0.7);
            }
        }
        // ---- vehicles
        "vehicle_collision" => {
            let v = d["closing_speed_ms"].as_f64().unwrap_or(0.0) as f32;
            if v > 0.8
                && let Some(p) = position(d)
                && ready(e, "crash", 0.06)
            {
                let bad = ((v - 0.8) / 18.0).clamp(0.03, 1.0);
                let fx = if v < 3.0 { Fx::Impact(Mat::Panel, 0.3 + v * 0.2) } else { Fx::CarCrash(bad) };
                at(e, fx, "car_crash", p, 0.4 + 0.6 * bad);
            }
        }
        "vehicle_damage" => {
            // a wall, a tree or a rock: no other car, so there was no vehicle_collision
            let j = d["energy_j"].as_f64().unwrap_or(0.0) as f32;
            let p = d["id"].as_u64().and_then(|id| e.vehicles.get(id as u32)).map(|v| v.sim.com);
            if let Some(p) = p
                && j > 2500.0
                && ready(e, "crash", 0.12)
            {
                let bad = (j / 90_000.0).sqrt().clamp(0.05, 1.0);
                at(e, if bad < 0.25 { Fx::Impact(Mat::Panel, 0.4 + bad) } else { Fx::CarCrash(bad) }, "car_crash", p, 0.45 + 0.55 * bad);
            }
        }
        "vehicle_part_broken" => {
            let what = d["what"].as_str().unwrap_or("").to_ascii_lowercase();
            let p = d["id"].as_u64().and_then(|id| e.vehicles.get(id as u32)).map(|v| v.sim.com);
            if let Some(p) = p
                && ready(e, "part", 0.05)
            {
                let fx = if ["glass", "window", "windshield", "light", "lamp"].iter().any(|k| what.contains(k)) { Fx::GlassBreak(0.6) } else { Fx::Impact(Mat::Metal, 0.5) };
                at(e, fx, "part", p, 0.7);
            }
        }
        "vehicle_hit_character" => {
            let v = d["speed_ms"].as_f64().unwrap_or(5.0) as f32;
            let p = d["vehicle"].as_u64().and_then(|id| e.vehicles.get(id as u32)).map(|v| v.sim.com).unwrap_or(head);
            at(e, Fx::Impact(Mat::Flesh, (v / 15.0).clamp(0.2, 1.0)), "hit", p, 0.9);
            at(e, Fx::Impact(Mat::Panel, (v / 20.0).clamp(0.1, 0.8)), "impact", p, 0.7);
        }
        "ragdoll_started" | "player_fell" => {
            if ready(e, "body", 0.2) {
                let p = whereabouts(e, d).unwrap_or(head - DVec3::Y * 1.5);
                at(e, Fx::Impact(Mat::Flesh, 0.5), "body", p, 0.6);
            }
        }
        // ---- doors, seats, things
        "door_opened" | "door_closed" => {
            if let Some(p) = position(d) {
                let metal = matches!(material_of(e, d["id"].as_u64()), Some(Mat::Metal | Mat::Panel));
                let (fx, name) = if metal { (Fx::MetalDoor, "door_metal") } else if kind == "door_opened" { (Fx::DoorOpen, "door_open") } else { (Fx::DoorClose, "door_close") };
                at(e, fx, name, p, 0.8);
            }
        }
        "item_added" | "interaction_finished" if kind == "item_added" || d["kind"].as_str() == Some("pickup") => {
            if ready(e, "pickup", 0.15) {
                ui(e, Ui::Pickup, 0.45);
            }
        }
        // ---- the city
        "script_event" => script_event(e, d),
        // ---- missions, money, the phone
        "mission_started" => stinger(e, "discover"),
        "mission_completed" | "activity_completed" => stinger(e, "success"),
        "mission_failed" | "activity_failed" | "busted" => stinger(e, "fail"),
        "detected" => {
            if ready(e, "detected", 4.0) {
                stinger(e, "danger");
            }
        }
        "objective_completed" | "checkpoint_reached" => ui(e, Ui::Confirm, 0.6),
        "objective_started" | "text_received" | "call_incoming" => {
            if ready(e, "notify", 0.4) {
                ui(e, Ui::Notify, 0.5);
            }
        }
        "level_up" => ui(e, Ui::Confirm, 0.8),
        "purchase_failed" => ui(e, Ui::Error, 0.5),
        "money_changed" => {
            if ready(e, "cash", 0.25) {
                ui(e, Ui::Cash, 0.45);
            }
        }
        _ => {}
    }
}

/// Things population and scripts report by name: {name, data: "x,z[,...]"}.
fn script_event(e: &mut Engine, d: &Value) {
    let name = d["name"].as_str().unwrap_or("");
    let fx = match name {
        "gunshot" | "gunfire" => Fx::Gunshot(Gun::Pistol),
        "explosion" => Fx::Explosion(1.0),
        "car_crash" | "accident" => Fx::CarCrash(0.6),
        "horn" => Fx::Horn,
        "glass" | "window_broken" => Fx::GlassBreak(0.7),
        _ => return,
    };
    let text = d["data"].as_str().unwrap_or("");
    let xz: Vec<f64> = text.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    if xz.len() < 2 {
        return;
    }
    let p = on_ground(e, xz[0], xz[1], 1.4);
    if fx == Fx::Horn { horn(e, p) } else { at(e, fx, name, p, 1.0); }
}

/// A driver leans on the horn for a moment.
fn horn(e: &mut Engine, p: DVec3) {
    let (min, max) = Fx::Horn.reach();
    if (p - e.audio.listener.pos).length() > max as f64 {
        return;
    }
    let id = e.audio.next_id;
    let mut play = Play::new(Sound::Fx { fx: Fx::Horn, seconds: 0.25 + 0.9 * hash(id) * hash(id ^ 77) }, 1.0, 0.0, dsp::BUS_VEHICLES, "horn");
    play.pitch = 0.9 + 0.25 * hash(id ^ 5);
    place(e, play, Anchor::Fixed(p), Falloff { min, max, rolloff: 1.0 }, 0.8);
}

/// A short phrase from the band, in the music's key.
fn stinger(e: &mut Engine, name: &str) {
    if let Some(k) = crate::audio_music::STINGERS.iter().position(|s| *s == name) {
        e.audio.send(Cmd::Music(dsp::MusicCmd::Stinger(k)));
    }
}

// ------------------------------------------------------------------ things that go on

/// Getting in and out of a car, and drivers who have waited long enough.
fn cars(e: &mut Engine) {
    let (was, now) = (e.audio.heard.driving, e.vehicles.driving);
    if was != now {
        e.audio.heard.driving = now;
        if let Some(p) = now.or(was).and_then(|id| e.vehicles.get(id)).map(|v| v.sim.com) {
            at(e, Fx::CarDoor, "car_door", p, 0.8);
        }
    }
    let me = e.audio.listener.pos;
    let me2 = glam::Vec2::new(me.x as f32, me.z as f32);
    let t = e.time;
    // some lean on it after a few seconds, some never do
    let angry = crate::traffic::world::with_manager(e, |m| {
        m.sim.cars.iter().filter(|c| c.stuck > 4.0 + 20.0 * hash(c.id as u64) && !c.emergency).find_map(|c| c.pos.filter(|p| (*p - me2).length() < 160.0 && hash(c.id as u64 ^ (t as u64 / 3)) < 0.12))
    })
    .flatten();
    if let Some(p) = angry
        && ready(e, "horn", 2.5)
    {
        let p = on_ground(e, p.x as f64, p.y as f64, 1.0);
        horn(e, p);
    }
}

/// Start, move and stop the voices of fires, city events and emergency vehicles.
pub fn tick(e: &mut Engine, dt: f32) {
    thunder(e);
    steps(e, dt);
    e.audio.heard.timer -= dt;
    let refresh = e.audio.heard.timer <= 0.0;
    if refresh {
        e.audio.heard.timer = 0.25;
        cars(e);
    }
    let me = e.audio.listener.pos;
    let mut want: Vec<(Loop, Fx, &'static str, DVec3, f32)> = vec![];
    for (id, em) in &e.particles.emitters {
        let size = match em.preset.as_str() {
            "fire" => 0.5,
            "campfire" => 0.3,
            _ => continue,
        };
        let size = size * (em.style.size[0].max(em.style.size[1]) / 0.6).clamp(0.5, 2.0);
        if em.running {
            want.push((Loop::Fire(*id), Fx::Fire(size), "fire", DVec3::from_array(em.position), 0.7));
        }
    }
    let now = e.time;
    let mut bangs = vec![];
    for ev in &e.population.events {
        let p = |up: f64| on_ground(e, ev.at[0] as f64, ev.at[1] as f64, up);
        let near = (DVec2::new(ev.at[0] as f64, ev.at[1] as f64) - DVec2::new(me.x, me.z)).length();
        if near > 4000.0 {
            continue;
        }
        let k = ev.intensity.clamp(0.2, 1.0);
        match ev.kind.as_str() {
            "argument" => want.push((Loop::City(ev.id, 0), Fx::Crowd(0.0, 0.75), "argument", p(1.6), 0.5)),
            "performance" => {
                want.push((Loop::City(ev.id, 0), Fx::Crowd(0.4, 0.15), "crowd", p(1.6), 0.6));
                want.push((Loop::City(ev.id, 1), Fx::Applause, "applause", p(1.4), if (now + ev.id as f64 * 7.0).rem_euclid(45.0) < 6.0 { 0.7 } else { 0.0 }));
            }
            "match" | "celebration" => {
                want.push((Loop::City(ev.id, 0), Fx::Crowd(1.0, 0.45), "crowd", p(3.0), 0.9 * k));
                // a goal, a float going by: the crowd roars now and then
                let roar = (now + ev.id as f64 * 13.0).rem_euclid(37.0) as f32;
                want.push((Loop::City(ev.id, 1), Fx::Crowd(1.0, 1.0), "cheer", p(3.0), if roar < 7.0 { (roar / 0.8).min(1.0) * ((7.0 - roar) / 3.0).min(1.0) } else { 0.0 }));
            }
            "accident" => want.push((Loop::City(ev.id, 0), Fx::Alarm, "alarm", p(1.0), 0.5)),
            "fire" => want.push((Loop::City(ev.id, 0), Fx::Fire(1.0), "fire", p(3.0), 1.0)),
            "fireworks" => bangs.push((ev.id, Fx::Firework, "firework", p(90.0 + 60.0 * hash(now as u64) as f64), 0.25, 1.9)),
            "construction" => bangs.push((ev.id, Fx::Impact(if hash(ev.id as u64 ^ (now * 0.2) as u64) < 0.5 { Mat::Metal } else { Mat::Wood }, 0.7), "hammer", p(3.0), 0.45, 1.6)),
            _ => {}
        }
    }
    for (id, fx, name, p, lo, hi) in bangs {
        let next = e.audio.heard.next_bang.get(&id).copied().unwrap_or(now);
        if now >= next {
            e.audio.heard.next_bang.insert(id, now + lo + (hi - lo) * hash(id as u64 ^ (now * 100.0) as u64) as f64);
            at(e, fx, name, p + DVec3::new(hash((now * 91.0) as u64) as f64 - 0.5, 0.0, hash((now * 53.0) as u64) as f64 - 0.5) * 25.0, 0.9);
        }
    }
    // the police car, the ambulance, the fire engine: the siren goes while they are on their way
    let fb = e.frame_body;
    let ems: Vec<(u32, DVec3)> = crate::traffic::world::with_manager(e, |m| {
        m.sim.cars.iter().filter(|c| c.emergency && matches!(c.state, crate::traffic::CarState::Driving)).filter_map(|c| c.pos.map(|p| (c.id, p))).take(8).map(|(id, p)| (id, DVec3::new(p.x as f64, 0.0, p.y as f64))).collect()
    })
    .unwrap_or_default();
    for (id, mut p) in ems {
        p.y = e.ground_on(fb, p.x, p.z) as f64 + 2.0;
        // they yelp close to a crossing and wail on the open road
        want.push((Loop::Siren(id), Fx::Siren((hash(id as u64) * 2.99) as u8), "siren", p, 0.9));
    }
    // start what is missing, follow what is there, stop what is over
    for (key, fx, name, p, gain) in &want {
        let (min, max) = fx.reach();
        let far = (*p - me).length() > max as f64 * 1.05;
        match e.audio.heard.loops.get(key).copied() {
            Some(id) if far || !e.audio.emitters.contains_key(&id) => {
                e.audio.send(Cmd::Stop(id));
                e.audio.emitters.remove(&id);
                e.audio.heard.loops.remove(key);
            }
            Some(id) => {
                if let Some(em) = e.audio.emitters.get_mut(&id) {
                    em.volume = *gain;
                    if em.anchor != Anchor::Fixed(*p) {
                        // its speed comes from how far it moved (Doppler)
                        em.anchor = Anchor::Moving(*p);
                    }
                }
            }
            None if refresh && !far => {
                let mut play = Play::new((*fx).into(), 1.0, 0.0, if matches!(key, Loop::Siren(_)) { dsp::BUS_VEHICLES } else { dsp::BUS_EFFECTS }, name);
                play.looping = true;
                let id = place(e, play, Anchor::Fixed(*p), Falloff { min, max, rolloff: 1.0 }, *gain);
                e.audio.heard.loops.insert(*key, id);
            }
            None => {}
        }
    }
    if e.audio.heard.loops.len() > want.iter().filter(|w| e.audio.heard.loops.contains_key(&w.0)).count() {
        let over: Vec<(Loop, u64)> = e.audio.heard.loops.iter().filter(|(k, _)| !want.iter().any(|w| w.0 == **k)).map(|(k, v)| (*k, *v)).collect();
        for (k, id) in over {
            e.audio.send(Cmd::Stop(id));
            e.audio.emitters.remove(&id);
            e.audio.heard.loops.remove(&k);
        }
    }
}

/// How far off the lightning of the flash at `t` was, metres.
pub fn strike_distance(t: f64) -> f32 {
    let u = hash((t * 2.0) as u64 ^ 0x11f7);
    350.0 + 8500.0 * u * u
}

/// Thunder follows the flash the sky shows, by three seconds a kilometre.
fn thunder(e: &mut Engine) {
    let s = &e.settings;
    if s.rain < 0.5 && s.lightning < 1.999 {
        return;
    }
    let (flash, az) = Engine::lightning(e.time, s.rain, s.lightning);
    let last = e.audio.heard.last_strike;
    if flash < 0.55 || (e.time - last < 0.8 && e.time >= last) {
        return;
    }
    e.audio.heard.last_strike = e.time;
    if s.lightning >= 1.999 && last > 0.0 && e.time >= last && e.time - last < 30.0 {
        return; // held on for a picture
    }
    let d = strike_distance(e.time);
    let mut p = Play::new(Fx::Thunder(d).into(), (700.0 / d).powf(0.5).clamp(0.22, 1.15), 0.0, dsp::BUS_AMBIENCE, "thunder");
    p.pan = (az.sin() * e.audio.listener.right().x as f32 + az.cos() * e.audio.listener.right().z as f32) * 0.5;
    p.delay = d / sp::SPEED_OF_SOUND as f32;
    p.send = 0.25;
    let a = e.audio.heard.around;
    if a.indoors > 0.1 {
        p.gain *= 1.0 - 0.6 * a.indoors;
        p.lowpass = 20_000.0 * 0.04f32.powf(a.indoors);
    }
    e.audio.send(Cmd::Play(p));
}

/// Steps of the characters walking near the listener (those without markers on their clips).
fn steps(e: &mut Engine, dt: f32) {
    const NEAR: f64 = 18.0;
    let me = e.audio.listener.pos;
    let mut seen: Vec<(u32, DVec3, Shoe)> = vec![];
    {
        let c = e.scripts.ctx.borrow();
        for ent in c.entities.iter() {
            let (x, z) = (ent.position[0] as f64 - me.x, ent.position[2] as f64 - me.z);
            if x * x + z * z > NEAR * NEAR || ent.hidden || !e.anims.inst.contains_key(&ent.id) || e.audio.anim_by_entity.contains_key(&ent.id) {
                continue;
            }
            if let Some(p) = entity_pos(e, ent) {
                let shoe = ent.data.get("shoe").and_then(|s| s.as_str()).and_then(Shoe::parse).unwrap_or(if ent.id % 3 == 0 { Shoe::Dress } else { Shoe::Sneaker });
                seen.push((ent.id, p, shoe));
                if seen.len() >= 24 {
                    break;
                }
            }
        }
    }
    let mut fire = vec![];
    let strides = &mut e.audio.heard.strides;
    strides.retain(|id, _| seen.iter().any(|s| s.0 == *id));
    for (id, p, shoe) in seen {
        let (last, walked) = strides.entry(id).or_insert((p, 0.4 * hash(id as u64)));
        let step = DVec2::new(p.x - last.x, p.z - last.z).length() as f32;
        *last = p;
        let v = step / dt.max(1e-3);
        if !(0.35..9.0).contains(&v) {
            continue;
        }
        *walked += step;
        if *walked > if v > 3.0 { 1.15 } else { 0.72 } {
            *walked = 0.0;
            fire.push((p, shoe, v));
        }
    }
    for (p, shoe, v) in fire {
        let surface = if (p.y - e.audio.listener.pos.y).abs() < 2.5 && (p - me).length() < 6.0 { e.audio.surface } else { changed_surface(e, p) };
        let mut play = Play::new(Sound::Footstep { surface, shoe }, 1.0, 0.0, dsp::BUS_EFFECTS, "footstep");
        play.pitch = 0.94 + 0.12 * hash(e.audio.next_id);
        place(e, play, Anchor::Fixed(p), Falloff { min: 1.5, max: 30.0, rolloff: 1.2 }, (0.2 + v / 12.0).min(0.55));
    }
}

// ------------------------------------------------------------------ the menu

/// Every frame, paused or not: the game's menu clicks, and the world behind it goes quiet.
pub fn menu(e: &mut Engine) {
    let (open, sel) = (e.ui.menu_open, e.ui.menu_sel);
    let (was_open, was_sel) = std::mem::replace(&mut e.audio.heard.menu, (open, sel));
    if open != was_open {
        ui(e, if open { Ui::Open } else { Ui::Back }, 0.5);
        let mut p = e.audio.last_params;
        if open {
            for b in [dsp::BUS_AMBIENCE, dsp::BUS_EFFECTS, dsp::BUS_VEHICLES, dsp::BUS_DIALOGUE] {
                p.bus_gain[b] *= 0.12;
            }
            p.bus_gain[dsp::BUS_MUSIC] *= 0.5;
        }
        e.audio.send(Cmd::Params(p));
    } else if open && sel != was_sel {
        ui(e, Ui::Hover, 0.8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DQuat;

    #[test]
    fn audio_world_animals_keep_their_hours() {
        let l = |sun, temp, rain| life(sun, temp, rain, 0.3, 0.8, 1.0);
        let (dawn, noon, night) = (l(1.0, 14.0, 0.0), l(50.0, 20.0, 0.0), l(-30.0, 18.0, 0.0));
        assert!(dawn.birds > noon.birds * 1.3 && noon.birds > night.birds, "{dawn:?} {noon:?} {night:?}");
        assert!(night.birds > 0.0 && night.night > 0.9, "an owl");
        assert!(l(20.0, 18.0, 0.9).birds == 0.0, "no song in heavy rain");
        assert!(night.crickets > 0.2 && noon.crickets == 0.0 && l(-30.0, 5.0, 0.0).crickets == 0.0, "crickets: warm nights only");
        assert!(l(60.0, 32.0, 0.0).cicadas > 0.5 && noon.cicadas == 0.0 && night.cicadas == 0.0);
        assert!(night.frogs > 0.5 && noon.frogs == 0.0);
    }

    #[test]
    fn audio_world_temperature_is_plausible() {
        assert!((18.0..32.0).contains(&temperature(0.85, 0.0, 40.0, 0.0)), "tropics by day");
        assert!((8.0..22.0).contains(&temperature(0.5, 0.0, 30.0, 0.0)), "temperate summer");
        assert!(temperature(0.1, 1.0, -10.0, 0.0) < -10.0, "polar winter night");
    }

    #[test]
    fn audio_world_shelter() {
        let b = |c: [f64; 3], s: [f64; 3]| Obstacle { center: DVec3::from_array(c), half: DVec3::from_array(s) * 0.5, rot: DQuat::IDENTITY };
        let me = DVec3::new(0.0, 1.7, 0.0);
        let floor = b([0.0, -0.1, 0.0], [10.0, 0.2, 10.0]);
        let roof = b([0.0, 3.1, 0.0], [10.0, 0.2, 10.0]);
        let walls = [b([5.0, 1.5, 0.0], [0.2, 3.0, 10.0]), b([-5.0, 1.5, 0.0], [0.2, 3.0, 10.0]), b([0.0, 1.5, 5.0], [10.0, 3.0, 0.2]), b([0.0, 1.5, -5.0], [10.0, 3.0, 0.2])];
        assert_eq!(shelter(me, &[floor]), (0.0, 0.0));
        let (r, i) = shelter(me, &[floor, roof]);
        assert!(r > 0.9 && i < 0.05, "a roof on posts: {r} {i}");
        let mut room = vec![floor, roof];
        room.extend(walls);
        let (r, i) = shelter(me, &room);
        assert!(r > 0.9 && i > 0.9, "a room: {r} {i}");
    }

    #[test]
    fn audio_world_thunder_comes_from_all_distances() {
        let d: Vec<f32> = (0..400).map(|k| strike_distance(k as f64 * 7.3)).collect();
        assert!(d.iter().all(|x| (350.0..=8850.0).contains(x)));
        assert!(d.iter().any(|x| *x < 700.0) && d.iter().any(|x| *x > 6000.0));
    }
}
