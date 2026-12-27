//! Functional vehicle lights: headlights (parking, low and high beam), tail, brake and reverse lights,
//! indicators and hazards, fog lights.
//!
//! Three things are driven from one `LightState`:
//! - the glow of the lamp meshes: every lamp vertex carries a light function in its material's layer byte
//!   (`material_function`, from the mod's `glowMap` or the material's name), and the vehicle's draw passes the
//!   functions that are on as a bit mask (`LightState::mask`), which shaders/entity.wgsl reads;
//! - real local lights (src/lights.rs, 64 per frame in all): the mod's `SPOTLIGHT` / `POINTLIGHT` props, or
//!   stand-ins at the corners of the body when it has none (`lamps`);
//! - the dashboard tells (indicator arrows, high beam) in `vehicle_state`.

use super::def::VehicleDef;
use super::tuning::Bounds;
use glam::DVec3;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Light functions: bit numbers in the lamp mask (and the layer byte of a lamp vertex).
pub const F_GENERIC: u32 = 0;
pub const F_RUNNING: u32 = 1;
pub const F_LOWBEAM: u32 = 2;
pub const F_HIGHBEAM: u32 = 3;
pub const F_TAIL: u32 = 4;
pub const F_BRAKE: u32 = 5;
pub const F_REVERSE: u32 = 6;
pub const F_SIGNAL_L: u32 = 7;
pub const F_SIGNAL_R: u32 = 8;
pub const F_FOG: u32 = 9;

pub const FUNCTION_NAMES: &[&str] = &["generic", "running", "lowbeam", "highbeam", "tail", "brake", "reverse", "signal_L", "signal_R", "fog"];

/// Seconds for one indicator flash cycle (on, then off): 85 flashes a minute, inside the 60-120 the
/// regulations (UN R48 / FMVSS 108) allow.
pub const BLINK_PERIOD: f64 = 0.7;

/// The light function of a BeamNG electrics name (glowMap `simpleFunction` keys, prop `func`).
pub fn electric_function(name: &str) -> Option<u32> {
    Some(match name.to_lowercase().as_str() {
        "running" | "parkinglights" => F_RUNNING,
        "lowbeam" => F_LOWBEAM,
        "highbeam" => F_HIGHBEAM,
        "lowhighbeam" | "taillight" | "taillights" | "tail" => F_TAIL,
        "brake" | "brakelight" | "brakelights" | "brake_lights" => F_BRAKE,
        "reverse" | "reverselight" | "reverse_lights" => F_REVERSE,
        "signal_l" | "turnsignal_l" | "signal_left" | "left_signal" => F_SIGNAL_L,
        "signal_r" | "turnsignal_r" | "signal_right" | "right_signal" => F_SIGNAL_R,
        "fog" | "foglights" | "foglight" => F_FOG,
        _ => return None,
    })
}

/// The light function of a lamp material: from the mod's glowMap (the electric with the largest weight in
/// its `simpleFunction`), else from the material's name. None: not a lamp the logic drives.
pub fn material_function(material: &str, glow: &serde_json::Map<String, Value>) -> Option<u32> {
    if let Some(g) = glow.get(material) {
        if let Some(sf) = g.get("simpleFunction").and_then(Value::as_object) {
            let mut best: Option<(f64, u32)> = None;
            let keys: Vec<&str> = sf.keys().map(|k| k.as_str()).collect();
            if keys.contains(&"lowbeam") && keys.contains(&"highbeam") {
                // lit with either beam: the headlight lens
                return Some(F_LOWBEAM);
            }
            for (k, w) in sf {
                let w = w.as_f64().unwrap_or(0.0);
                if let Some(f) = electric_function(k) {
                    if w > 0.0 && best.is_none_or(|b| w > b.0) {
                        best = Some((w, f));
                    }
                }
            }
            if let Some(b) = best {
                return Some(b.1);
            }
        }
        if let Some(f) = g.get("simpleFunction").and_then(Value::as_str).and_then(electric_function) {
            return Some(f);
        }
    }
    name_function(material)
}

/// Guess a lamp's function from its material name.
pub fn name_function(material: &str) -> Option<u32> {
    let n = material.to_lowercase();
    let has = |w: &str| n.contains(w);
    Some(if has("signal_l") || has("indicator_l") || has("blinker_l") || has("turn_l") {
        F_SIGNAL_L
    } else if has("signal_r") || has("indicator_r") || has("blinker_r") || has("turn_r") {
        F_SIGNAL_R
    } else if has("reverse") {
        F_REVERSE
    } else if has("brake") && !has("disc") && !has("caliper") && !has("rotor") {
        F_BRAKE
    } else if has("highbeam") || has("high_beam") {
        F_HIGHBEAM
    } else if has("headlight") || has("lowbeam") {
        F_LOWBEAM
    } else if has("tail") {
        F_TAIL
    } else if has("fog") {
        F_FOG
    } else if has("running") || has("drl") {
        F_RUNNING
    } else {
        return None;
    })
}

/// Headlight switch positions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Headlights {
    #[default]
    Off,
    /// side and tail lights
    Parking,
    Low,
    High,
}

/// What the driver has switched on, and what follows from driving (brake, reverse).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LightState {
    pub headlights: Headlights,
    /// left (-1), off (0), right (+1)
    pub indicator: i8,
    pub hazards: bool,
    pub fog: bool,
    /// indicators switch themselves off when the steering comes back after a turn
    pub auto_cancel: bool,
    #[serde(skip)]
    pub brake: bool,
    #[serde(skip)]
    pub reverse: bool,
    #[serde(skip)]
    blink: f64,
    #[serde(skip)]
    turned: bool,
}

impl LightState {
    pub fn new() -> LightState {
        LightState { auto_cancel: true, ..Default::default() }
    }

    /// Follow the car: brake pedal (as applied, after the automatic gearbox swapped pedals in reverse),
    /// gear, and the steering for the indicators' self-cancelling.
    pub fn update(&mut self, dt: f64, brake: f64, gear: i32, steer: f64) {
        self.brake = brake > 0.05;
        self.reverse = gear < 0;
        if self.indicator != 0 || self.hazards {
            self.blink = (self.blink + dt) % (BLINK_PERIOD * 1000.0);
        } else {
            self.blink = 0.0;
        }
        if self.indicator != 0 && self.auto_cancel {
            let toward = steer * self.indicator as f64;
            if toward > 0.35 {
                self.turned = true;
            } else if self.turned && toward < 0.08 {
                self.indicator = 0;
                self.turned = false;
            }
        } else {
            self.turned = false;
        }
    }

    /// The indicator lamps are lit now (they start lit when switched on).
    pub fn blink_on(&self) -> bool {
        (self.blink % BLINK_PERIOD) < BLINK_PERIOD * 0.5
    }

    pub fn set_indicator(&mut self, dir: i8) {
        if dir != self.indicator {
            self.blink = 0.0;
            self.turned = false;
        }
        self.indicator = dir.clamp(-1, 1);
    }

    /// The light functions that are lit, as bits (see F_*).
    pub fn mask(&self) -> u32 {
        let mut m = 0u32;
        let on = |m: &mut u32, f: u32| *m |= 1 << f;
        if self.headlights != Headlights::Off {
            on(&mut m, F_RUNNING);
            on(&mut m, F_TAIL);
            on(&mut m, F_GENERIC);
        }
        if self.headlights == Headlights::Low || self.headlights == Headlights::High {
            on(&mut m, F_LOWBEAM);
        }
        if self.headlights == Headlights::High {
            on(&mut m, F_HIGHBEAM);
        }
        if self.brake {
            on(&mut m, F_BRAKE);
        }
        if self.reverse {
            on(&mut m, F_REVERSE);
        }
        if self.fog {
            on(&mut m, F_FOG);
        }
        if self.blink_on() {
            if self.indicator < 0 || self.hazards {
                on(&mut m, F_SIGNAL_L);
            }
            if self.indicator > 0 || self.hazards {
                on(&mut m, F_SIGNAL_R);
            }
        }
        m
    }

    /// Change from a `vehicle_control` / `vehicle_lights` call: headlights (off, parking, low, high, or a bool),
    /// high_beam, indicator (left, right, off, or -1/0/1), hazards, fog.
    pub fn control(&mut self, p: &Value) -> Result<bool, String> {
        let mut changed = false;
        if let Some(h) = p.get("headlights") {
            self.headlights = match h {
                Value::Bool(true) => Headlights::Low,
                Value::Bool(false) => Headlights::Off,
                Value::String(s) => match s.as_str() {
                    "off" => Headlights::Off,
                    "parking" | "side" | "running" => Headlights::Parking,
                    "low" | "on" | "dipped" => Headlights::Low,
                    "high" | "full" => Headlights::High,
                    _ => return Err(format!("headlights: off, parking, low or high (not '{s}')")),
                },
                _ => return Err("headlights: off, parking, low, high or true/false".into()),
            };
            changed = true;
        }
        if let Some(b) = p.get("high_beam").and_then(Value::as_bool) {
            self.headlights = if b { Headlights::High } else if self.headlights == Headlights::High { Headlights::Low } else { self.headlights };
            changed = true;
        }
        if let Some(i) = p.get("indicator") {
            let d = match i {
                Value::String(s) => match s.as_str() {
                    "left" | "l" => -1,
                    "right" | "r" => 1,
                    "off" | "none" => 0,
                    _ => return Err(format!("indicator: left, right or off (not '{s}')")),
                },
                Value::Number(n) => n.as_f64().unwrap_or(0.0).signum() as i8,
                Value::Null => 0,
                _ => return Err("indicator: left, right or off".into()),
            };
            self.set_indicator(d);
            changed = true;
        }
        if let Some(b) = p.get("hazards").and_then(Value::as_bool) {
            self.hazards = b;
            self.blink = 0.0;
            changed = true;
        }
        if let Some(b) = p.get("fog_lights").and_then(Value::as_bool) {
            self.fog = b;
            changed = true;
        }
        Ok(changed)
    }

    pub fn to_json(&self) -> Value {
        let m = self.mask();
        json!({
            "headlights": self.headlights, "high_beam": self.headlights == Headlights::High, "indicator": match self.indicator { -1 => "left", 1 => "right", _ => "off" },
            "hazards": self.hazards, "fog_lights": self.fog, "brake_lights": self.brake, "reverse_lights": self.reverse,
            "lit": FUNCTION_NAMES.iter().enumerate().filter(|(i, _)| m & (1 << i) != 0 && *i != 0).map(|(_, n)| *n).collect::<Vec<_>>(),
        })
    }
}

/// A light source on the vehicle (vehicle space).
#[derive(Clone, Debug)]
pub struct Lamp {
    pub function: u32,
    /// the node it rides on, and its place relative to that node (vehicle space)
    pub node: usize,
    pub offset: DVec3,
    /// spot direction (vehicle space), or zero for a point light
    pub dir: DVec3,
    /// full cone angle, degrees (0 = every way)
    pub spot: f32,
    pub color: [f32; 3],
    pub brightness: f32,
    pub range: f32,
    /// where it came from: "prop" or "fallback"
    pub source: &'static str,
    /// its deform group(s), and whether one has fired: it gives no light then
    pub group: String,
    pub broken: bool,
}

fn colour(v: Option<&Value>, def: [f32; 3]) -> [f32; 3] {
    let Some(c) = v else { return def };
    let g = |k: &str| c.get(k).and_then(Value::as_f64).map(|x| (x / 255.0) as f32);
    match (g("r"), g("g"), g("b")) {
        (Some(r), Some(gg), Some(b)) => [r, gg, b],
        _ => def,
    }
}

/// The vehicle's light sources: its SPOTLIGHT and POINTLIGHT props with a light function, plus stand-ins
/// for headlights, brake, tail and reverse lights and indicators it has no prop for.
pub fn lamps(d: &VehicleDef) -> Vec<Lamp> {
    let mut out = vec![];
    for p in &d.props {
        if p.mesh != "SPOTLIGHT" && p.mesh != "POINTLIGHT" {
            continue;
        }
        let Some(f) = electric_function(&p.func) else { continue };
        let data = &p.data;
        let num = |k: &str| data.get(k).and_then(Value::as_f64);
        let spot = p.mesh == "SPOTLIGHT";
        let dir = match f {
            F_LOWBEAM | F_HIGHBEAM | F_FOG => DVec3::new(0.0, -1.0, if f == F_LOWBEAM { -0.06 } else { -0.02 }),
            F_BRAKE | F_TAIL | F_REVERSE => DVec3::new(0.0, 1.0, -0.1),
            _ => DVec3::ZERO,
        };
        let bng = num("lightBrightness").unwrap_or(0.7) as f32;
        let range = num("lightRange").unwrap_or(match f { F_HIGHBEAM => 80.0, F_LOWBEAM => 50.0, _ => 8.0 }) as f32;
        let (brightness, range) = scale_light(f, bng, range);
        out.push(Lamp {
            function: f,
            node: p.id_ref,
            offset: p.base_translation,
            dir: if spot { dir.normalize_or_zero() } else { DVec3::ZERO },
            spot: if spot && dir != DVec3::ZERO { num("lightOuterAngle").unwrap_or(70.0).clamp(20.0, 150.0) as f32 } else { 0.0 },
            color: colour(data.get("lightColor"), default_colour(f)),
            brightness,
            range,
            source: "prop",
            group: match data.get("deformGroup") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(","),
                _ => String::new(),
            },
            broken: false,
        });
    }
    // stand-ins at the corners of the body, on the nearest node, for what the props do not give
    let b = Bounds::of(d);
    let have = |f: u32, out: &Vec<Lamp>| out.iter().any(|l| l.function == f || (f == F_LOWBEAM && l.function == F_HIGHBEAM));
    let mut want: Vec<(u32, f64, f64, f64)> = vec![];
    let (w, l) = (b.size().x * 0.5, b.size().y * 0.5);
    let c = b.center();
    let zf = b.min.z + b.size().z * 0.42;
    let zr = b.min.z + b.size().z * 0.55;
    if !have(F_LOWBEAM, &out) {
        want.extend([(F_LOWBEAM, 0.72, -0.97, zf), (F_LOWBEAM, -0.72, -0.97, zf)]);
    }
    if !have(F_HIGHBEAM, &out) {
        want.extend([(F_HIGHBEAM, 0.66, -0.97, zf), (F_HIGHBEAM, -0.66, -0.97, zf)]);
    }
    if !have(F_BRAKE, &out) {
        want.extend([(F_BRAKE, 0.75, 0.97, zr), (F_BRAKE, -0.75, 0.97, zr)]);
    }
    if !have(F_TAIL, &out) {
        want.extend([(F_TAIL, 0.75, 0.97, zr), (F_TAIL, -0.75, 0.97, zr)]);
    }
    if !have(F_REVERSE, &out) {
        want.push((F_REVERSE, 0.0, 0.97, zr));
    }
    if !have(F_SIGNAL_L, &out) {
        want.extend([(F_SIGNAL_L, 0.85, -0.95, zf), (F_SIGNAL_L, 0.85, 0.95, zr)]);
    }
    if !have(F_SIGNAL_R, &out) {
        want.extend([(F_SIGNAL_R, -0.85, -0.95, zf), (F_SIGNAL_R, -0.85, 0.95, zr)]);
    }
    let drawn = if d.model == "procedural" { super::procedural::beams(&d.config) } else { [None; 2] };
    for (f, fx, fy, z) in want {
        let mut at = DVec3::new(c.x + fx * w, c.y + fy * l, z);
        // (the built-in cars' lenses are known; cars of old have one lamp for both beams)
        if let Some(lens) = match f { F_LOWBEAM => drawn[0], F_HIGHBEAM => drawn[1].or(drawn[0]), _ => None } {
            at = DVec3::new(lens.x * fx.signum(), lens.y, lens.z);
        }
        let Some(node) = d.nodes.iter().enumerate().filter(|(_, n)| n.wheel.is_none()).min_by(|a, bb| a.1.pos.distance_squared(at).partial_cmp(&bb.1.pos.distance_squared(at)).unwrap_or(std::cmp::Ordering::Equal)).map(|x| x.0) else { continue };
        let dir = match f {
            F_LOWBEAM | F_HIGHBEAM => DVec3::new(0.0, -1.0, if f == F_LOWBEAM { -0.06 } else { -0.02 }).normalize(),
            F_REVERSE | F_BRAKE | F_TAIL => DVec3::new(0.0, 1.0, -0.1).normalize(),
            _ => DVec3::ZERO,
        };
        // the built-in cars' lamps die with the corner they sit in
        let group = match (d.model == "procedural", fx > 0.0) {
            (true, left) if fx != 0.0 => super::procedural::LAMPS[if fy < 0.0 { 0 } else { 2 } + if left { 0 } else { 1 }].to_string(),
            _ => String::new(),
        };
        let (brightness, range) = scale_light(f, 0.7, if f == F_HIGHBEAM { 80.0 } else if f == F_LOWBEAM { 50.0 } else { 8.0 });
        out.push(Lamp { function: f, node, offset: at - d.nodes[node].pos, dir, spot: if dir == DVec3::ZERO { 0.0 } else if f == F_REVERSE || f == F_BRAKE || f == F_TAIL { 140.0 } else { 70.0 }, color: default_colour(f), brightness, range, source: "fallback", group, broken: false });
    }
    out
}

fn default_colour(f: u32) -> [f32; 3] {
    match f {
        F_BRAKE | F_TAIL => [1.0, 0.05, 0.03],
        F_SIGNAL_L | F_SIGNAL_R => [1.0, 0.55, 0.05],
        F_REVERSE => [1.0, 1.0, 1.0],
        // (a camera set for a street at night sees them white, a little warm; bluish they dyed the whole wet road)
        _ => [1.0, 0.97, 0.92],
    }
}

/// The headlamp patterns of shaders/lighting.wgsl (`headlamp`).
pub fn beam(f: u32) -> Option<f32> {
    match f {
        F_LOWBEAM => Some(2.0),
        F_HIGHBEAM => Some(3.0),
        F_FOG => Some(4.0),
        _ => None,
    }
}

/// BeamNG's light brightness and range to the engine's (src/lights.rs: brightness 1 = the noon sun at 1 m).
fn scale_light(f: u32, bng: f32, range: f32) -> (f32, f32) {
    match f {
        // (at 10 m a pair gives the road about half a street lamp's light: 10 lux beside 15 to 20)
        F_LOWBEAM => (65.0 * bng / 0.7, range.clamp(20.0, 60.0)),
        F_HIGHBEAM => (120.0 * bng / 0.8, range.clamp(40.0, 100.0)),
        F_FOG => (10.0, range.clamp(10.0, 30.0)),
        // (a wet road shows a lamp a third of the way from the car to the eye: a reach of 4 m cut that streak down to a round
        // blot behind every car)
        F_BRAKE => (0.35, 13.0),
        F_TAIL => (0.05, 10.0),
        F_REVERSE => (1.0, 10.0),
        F_SIGNAL_L | F_SIGNAL_R => (0.4, 5.0),
        _ => (0.4, 4.0),
    }
}

/// The share of a headlamp's light that is used with the sun `sun` degrees up. Lamps here are as bright against each
/// other as they look by night, hundreds of times too bright beside the sun: in rain at noon a pair of low beams
/// turned the air white.
pub fn by_day(sun: f32) -> f32 {
    let t = ((sun + 4.0) / 12.0).clamp(0.0, 1.0);
    1.0 - 0.9 * t * t * (3.0 - 2.0 * t)
}

/// The lamps lit now; a high beam replaces the low beams it would sit on.
pub fn lit<'a>(lamps: &'a [Lamp], mask: u32) -> impl Iterator<Item = &'a Lamp> + 'a {
    let high = mask & (1 << F_HIGHBEAM) != 0;
    lamps.iter().filter(move |l| !l.broken && mask & (1 << l.function) != 0 && !(high && l.function == F_LOWBEAM && lamps.iter().any(|x| x.function == F_HIGHBEAM)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headlamps_are_no_floodlights_by_day() {
        assert_eq!((by_day(-10.0), by_day(-4.0)), (1.0, 1.0));
        assert!((by_day(8.0) - 0.1).abs() < 1e-6 && by_day(2.0) > by_day(4.0));
    }

    #[test]
    fn indicators_blink_at_the_legal_rate() {
        let mut s = LightState::new();
        s.set_indicator(1);
        let mut flips = 0;
        let mut last = s.mask() & (1 << F_SIGNAL_R) != 0;
        assert!(last, "the lamp lights at once");
        let dt = 1.0 / 60.0;
        for _ in 0..600 {
            s.update(dt, 0.0, 1, 0.0);
            let now = s.mask() & (1 << F_SIGNAL_R) != 0;
            if now != last {
                flips += 1;
            }
            last = now;
            assert_eq!(s.mask() & (1 << F_SIGNAL_L), 0, "only the right side");
        }
        // 10 s: 60-120 flashes a minute = 10-20 flashes = 20-40 changes
        assert!((20..=40).contains(&flips), "{flips} changes in 10 s");
        // hazards light both sides together
        s.set_indicator(0);
        s.hazards = true;
        s.update(0.01, 0.0, 1, 0.0);
        let m = s.mask();
        assert!(m & (1 << F_SIGNAL_L) != 0 && m & (1 << F_SIGNAL_R) != 0);
    }

    #[test]
    fn indicator_cancels_after_the_turn() {
        let mut s = LightState::new();
        s.set_indicator(-1);
        for steer in [0.0, -0.2, -0.5, -0.8, -0.5, -0.2] {
            s.update(0.1, 0.0, 1, steer);
            assert_eq!(s.indicator, -1);
        }
        s.update(0.1, 0.0, 1, 0.0);
        assert_eq!(s.indicator, 0, "cancelled when the wheel came back");
    }

    #[test]
    fn brake_and_reverse_lights_follow_the_car() {
        let mut s = LightState::new();
        s.update(0.1, 0.0, 1, 0.0);
        assert_eq!(s.mask() & (1 << F_BRAKE), 0);
        s.update(0.1, 0.6, 1, 0.0);
        assert!(s.mask() & (1 << F_BRAKE) != 0);
        assert_eq!(s.mask() & (1 << F_REVERSE), 0);
        s.update(0.1, 0.0, -1, 0.0);
        assert!(s.mask() & (1 << F_REVERSE) != 0);
        assert_eq!(s.mask() & (1 << F_BRAKE), 0);
        // headlights: low lights the tails too; high adds the high beam
        s.control(&json!({"headlights": "low"})).unwrap();
        let m = s.mask();
        assert!(m & (1 << F_LOWBEAM) != 0 && m & (1 << F_TAIL) != 0 && m & (1 << F_HIGHBEAM) == 0);
        s.control(&json!({"high_beam": true})).unwrap();
        assert!(s.mask() & (1 << F_HIGHBEAM) != 0);
        assert!(s.control(&json!({"headlights": "dazzling"})).is_err());
    }

    #[test]
    fn lamp_functions_from_glow_maps_and_names() {
        let g: serde_json::Map<String, Value> = serde_json::from_value(json!({
            "gle_brake": {"simpleFunction": {"brake": 0.49}, "off": "a", "on": "b"},
            "gle_headlight": {"simpleFunction": {"lowbeam": 0.49, "highbeam": 1}},
            "gle_runninglight": {"simpleFunction": {"running": 1, "signal_L": -0.1}},
            "gle_signal_R": {"simpleFunction": {"signal_R": 0.5}},
        })).unwrap();
        assert_eq!(material_function("gle_brake", &g), Some(F_BRAKE));
        assert_eq!(material_function("gle_headlight", &g), Some(F_LOWBEAM));
        assert_eq!(material_function("gle_runninglight", &g), Some(F_RUNNING));
        assert_eq!(material_function("gle_signal_R", &g), Some(F_SIGNAL_R));
        assert_eq!(material_function("car_reverselight", &g), Some(F_REVERSE));
        assert_eq!(material_function("car_brakedisc", &g), None);
    }
}
