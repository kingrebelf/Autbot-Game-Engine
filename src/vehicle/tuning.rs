//! Vehicle tuning: an overlay on what a mod's jbeam gives a vehicle (engine, gearbox, suspension, tyres,
//! brakes, aero, ballast, damage zones, paint, sound, boat and aircraft profiles), applied to a running car.
//!
//! A `Tuning` is sparse: every field is optional and a missing field means "as the mod has it". The imported
//! values come out as a full `Tuning` too (`imported`), so the effective tuning is the imported one with the
//! overlay laid over it (`overlay`), field by field. That keeps one JSON shape for the agent API, the saved
//! files (`tunings/<name>.json`) and the future visual editor.
//!
//! `Live` holds what a running vehicle needs to apply a tuning again and again without drift: the solver's
//! values at spawn (beam springs and dampers, node friction and mass, brakes, tyre pressures), which beams are
//! springs, dampers and anti-roll bars of which axle, and which damage zone each beam is in.

use super::def::{BeamKind, VehicleDef};
use super::drivetrain::Drivetrain;
use super::sim::Sim;
use glam::DVec3;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

// ------------------------------------------------------------------ the data model

/// Engine: torque curve, speeds, inertia.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct EngineTune {
    /// [[rpm, N m], ...]: replaces the mod's curve
    #[serde(skip_serializing_if = "Option::is_none")]
    pub torque_curve: Option<Vec<[f64; 2]>>,
    /// multiplies the torque curve (1.2 = 20 % more torque and power)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub torque_scale: Option<f64>,
    /// the boost the wastegate holds, psi (turbocharged engines)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boost_psi: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle_rpm: Option<f64>,
    /// where the rev counter's red zone starts (and the highest automatic upshift)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redline_rpm: Option<f64>,
    /// fuel cut: the engine cannot turn faster
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rev_limiter_rpm: Option<f64>,
    /// flywheel and crank, kg m^2: lower revs up faster
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inertia: Option<f64>,
    /// traction control for this vehicle (default: the physics profile's)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tcs: Option<bool>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct GearboxTune {
    /// forward gear ratios, first gear first
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ratios: Option<Vec<f64>>,
    /// reverse ratio (positive number)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reverse: Option<f64>,
    /// the differential ratio; with several differentials (4x4) all are scaled together
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_drive: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift_up_rpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift_down_rpm: Option<f64>,
    /// "auto" or "manual"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

/// One axle's suspension. Rates are per corner, as the jbeam gives them.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct AxleTune {
    /// spring rate, N/m
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spring_rate: Option<f64>,
    /// damping in compression, N s/m
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bump_damping: Option<f64>,
    /// damping in extension, N s/m
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rebound_damping: Option<f64>,
    /// metres up (+) or down (-) from the mod's ride height (lengthens or shortens the springs)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ride_height: Option<f64>,
    /// anti-roll bar stiffness, N m/rad (torsion bars) or N/m (anti-roll beams)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anti_roll: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct SuspensionTune {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub front: Option<AxleTune>,
    /// the rear axle (and any axle behind the front one)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rear: Option<AxleTune>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct TyreTune {
    /// stock, street, sport, slick, offroad or snow (see `COMPOUNDS`)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compound: Option<String>,
    /// multiplies the compound's grip
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grip: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure_front_psi: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure_rear_psi: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct BrakeTune {
    /// all the service brakes together at full pedal, N m
    #[serde(skip_serializing_if = "Option::is_none")]
    pub torque_nm: Option<f64>,
    /// share of the brake torque on the front axle, 0..1
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bias_front: Option<f64>,
    /// all the parking brakes together, N m
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parking_torque_nm: Option<f64>,
    /// anti-lock brakes for this vehicle (default: the physics profile's)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abs: Option<bool>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct AeroTune {
    /// drag coefficient Cd. Setting it (or frontal_area) replaces the mod's per-triangle drag with
    /// 0.5 rho Cd A v^2 at the centre of mass (unless body_aero_scale is set too)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drag_coefficient: Option<f64>,
    /// m^2
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frontal_area: Option<f64>,
    /// downforce on the front axle at 100 km/h, N (grows with the square of speed)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub downforce_front: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub downforce_rear: Option<f64>,
    /// multiplies the mod's own triangle aerodynamics (drag and lift of its panels)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_aero_scale: Option<f64>,
}

/// Extra mass bolted to the car.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Ballast {
    pub mass_kg: f64,
    /// car frame, metres from the reference node: x right, y up, z back
    pub position: [f64; 3],
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
}

/// Strength of one damage zone: multipliers on its beams' deform (dent) and strength (break) forces.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct ZoneTune {
    pub deform: f64,
    pub strength: f64,
}

impl Default for ZoneTune {
    fn default() -> Self {
        ZoneTune { deform: 1.0, strength: 1.0 }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct DamageTune {
    /// front, rear, left, right, roof, underbody
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zones: Option<BTreeMap<String, ZoneTune>>,
}

/// One paint slot (BeamNG has three: body, second and third colour).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct PaintSlot {
    /// "#rrggbb" (sRGB)
    pub color: String,
    /// 0 solid .. 1 metallic flake
    pub metallic: f64,
    /// 0 mirror .. 1 matte
    pub roughness: f64,
    /// 0 none .. 1 full clear coat (glossier, deeper)
    pub clearcoat: f64,
}

impl Default for PaintSlot {
    fn default() -> Self {
        PaintSlot { color: "#808080".into(), metallic: 0.0, roughness: 0.4, clearcoat: 1.0 }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct PaintTune {
    /// a name from `PAINT_PRESETS` (sets slot 1 and the finish)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slots: Option<Vec<PaintSlot>>,
}

/// A layer of the engine voice: a harmonic of the firing frequency whose loudness follows rpm.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct SoundLayer {
    pub name: String,
    /// multiple of the firing frequency (0.5 = half order rumble, 1 = firing, 2 = second order...)
    pub order: f64,
    /// [[rpm, gain 0..1], ...]
    pub gain: Vec<[f64; 2]>,
    /// how much of the layer is throttle (load): 0 always the same, 1 silent off throttle
    pub load: f64,
    /// 0 pure tone .. 1 buzzy (square-ish)
    pub roughness: f64,
}

impl Default for SoundLayer {
    fn default() -> Self {
        SoundLayer { name: "firing".into(), order: 1.0, gain: vec![[800.0, 0.5], [7000.0, 1.0]], load: 0.3, roughness: 0.3 }
    }
}

/// Engine and exhaust sound curves (rpm and load to pitch, volume and layers).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct SoundProfile {
    /// sets the firing frequency: rpm / 60 * cylinders / 2 (four-stroke)
    pub cylinders: u32,
    /// master volume 0..2
    pub volume: f64,
    /// multiplies every pitch
    pub pitch: f64,
    pub layers: Vec<SoundLayer>,
    /// exhaust: noise and pops, 0..1
    pub exhaust: f64,
    /// crackle when lifting off at high rpm, 0..1
    pub crackle: f64,
    /// intake and turbo whine with load, 0..1
    pub intake: f64,
}

impl Default for SoundProfile {
    fn default() -> Self {
        SoundProfile {
            cylinders: 6,
            volume: 1.0,
            pitch: 1.0,
            layers: vec![
                SoundLayer { name: "rumble".into(), order: 0.5, gain: vec![[700.0, 0.8], [3000.0, 0.6], [7500.0, 0.3]], load: 0.2, roughness: 0.6 },
                SoundLayer { name: "firing".into(), order: 1.0, gain: vec![[700.0, 0.5], [4000.0, 0.8], [7500.0, 1.0]], load: 0.4, roughness: 0.35 },
                SoundLayer { name: "whine".into(), order: 2.0, gain: vec![[700.0, 0.05], [4000.0, 0.25], [7500.0, 0.5]], load: 0.6, roughness: 0.0 },
            ],
            exhaust: 0.4,
            crackle: 0.2,
            intake: 0.2,
        }
    }
}

/// A simple boat model for vehicles that float.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct WaterProfile {
    /// lift of the submerged part, in units of its weight (above 1 floats)
    pub buoyancy: f64,
    /// N per (m/s)^2 along the hull
    pub hull_drag: f64,
    /// N per (m/s)^2 sideways (keeps it tracking straight)
    pub lateral_drag: f64,
    /// N at full throttle (brake reverses at half)
    pub propeller_thrust: f64,
    /// turning moment at full steer, N m per m/s of speed
    pub rudder: f64,
}

impl Default for WaterProfile {
    fn default() -> Self {
        WaterProfile { buoyancy: 1.6, hull_drag: 60.0, lateral_drag: 600.0, propeller_thrust: 6000.0, rudder: 1500.0 }
    }
}

/// A simple aircraft model: wing lift and drag, thrust, and control moments.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct AircraftProfile {
    pub wing_area: f64,
    /// lift coefficient per radian of angle of attack
    pub lift_slope: f64,
    /// lift coefficient at zero angle of attack
    pub cl0: f64,
    /// stall: lift coefficient no higher than this
    pub cl_max: f64,
    /// parasitic drag coefficient (on the wing area)
    pub cd0: f64,
    /// induced drag factor: cd = cd0 + k cl^2
    pub induced: f64,
    /// N at full throttle
    pub thrust: f64,
    /// control moments at full deflection and 50 m/s, N m (they grow with the square of speed)
    pub pitch_authority: f64,
    pub roll_authority: f64,
    pub yaw_authority: f64,
}

impl Default for AircraftProfile {
    fn default() -> Self {
        AircraftProfile { wing_area: 16.0, lift_slope: 5.0, cl0: 0.25, cl_max: 1.4, cd0: 0.03, induced: 0.05, thrust: 4000.0, pitch_authority: 6000.0, roll_authority: 8000.0, yaw_authority: 3000.0 }
    }
}

/// A vehicle tuning: every field optional, missing = as imported.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Tuning {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<EngineTune>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gearbox: Option<GearboxTune>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suspension: Option<SuspensionTune>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tyres: Option<TyreTune>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brakes: Option<BrakeTune>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aero: Option<AeroTune>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ballast: Option<Vec<Ballast>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub damage: Option<DamageTune>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paint: Option<PaintTune>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<SoundProfile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub water: Option<WaterProfile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aircraft: Option<AircraftProfile>,
    /// jbeam variables ($spring_F, $springheight_R...): the vehicle is assembled again
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vars: Option<BTreeMap<String, f64>>,
}

/// Tyre compounds: (name, grip multiplier, sliding grip multiplier, about).
pub const COMPOUNDS: &[(&str, f64, f64, &str)] = &[
    ("stock", 1.0, 1.0, "as the mod has it"),
    ("street", 1.0, 1.0, "road tyre: the mod's grip"),
    ("sport", 1.08, 1.05, "softer road tyre, 8 % more grip"),
    ("slick", 1.25, 1.12, "racing slick: 25 % more grip on a dry road"),
    ("offroad", 0.9, 0.95, "knobbly: less grip on tarmac"),
    ("snow", 0.82, 0.9, "winter tyre: less grip on dry tarmac"),
];

pub const ZONES: &[&str] = &["front", "rear", "left", "right", "roof", "underbody"];

/// Paint presets: (name, colour, metallic, roughness, clearcoat).
pub const PAINT_PRESETS: &[(&str, &str, f64, f64, f64)] = &[
    ("bayside blue", "#1a4fd6", 0.6, 0.25, 1.0),
    ("midnight purple", "#3a1f5c", 0.7, 0.22, 1.0),
    ("pearl white", "#f2f0ea", 0.3, 0.2, 1.0),
    ("racing red", "#c8102e", 0.0, 0.3, 1.0),
    ("gunmetal", "#4a4e54", 0.8, 0.3, 1.0),
    ("silver", "#b8bcc2", 0.85, 0.25, 1.0),
    ("gloss black", "#0b0b0d", 0.0, 0.15, 1.0),
    ("matte black", "#151517", 0.0, 0.85, 0.0),
    ("lime green", "#7bd12e", 0.2, 0.3, 1.0),
    ("sunset orange", "#f06a14", 0.4, 0.28, 1.0),
    ("british racing green", "#0f3d26", 0.3, 0.28, 1.0),
    ("primer grey", "#7b7d7f", 0.0, 0.9, 0.0),
];

/// Merge `top` into `base`: objects key by key, everything else replaced; `null` removes the key.
pub fn merge(base: &mut Value, top: &Value) {
    match (base, top) {
        (Value::Object(b), Value::Object(t)) => {
            for (k, v) in t {
                if v.is_null() {
                    b.remove(k);
                } else if let Some(x) = b.get_mut(k) {
                    merge(x, v);
                } else {
                    b.insert(k.clone(), v.clone());
                }
            }
        }
        (b, t) => *b = t.clone(),
    }
}

impl Tuning {
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    pub fn from_json(v: &Value) -> Result<Tuning, String> {
        serde_json::from_value(v.clone()).map_err(|e| format!("tuning: {e}"))
    }

    /// This tuning with `top` laid over it (fields `top` sets win; `null` in a patch clears a field).
    pub fn overlay(&self, top: &Value) -> Result<Tuning, String> {
        let mut b = self.to_json();
        merge(&mut b, top);
        Tuning::from_json(&b)
    }

    /// Fields that cannot change on a running vehicle (it is assembled and spawned again in place).
    pub fn needs_rebuild(&self) -> Vec<&'static str> {
        let mut v = vec![];
        if self.vars.as_ref().is_some_and(|m| !m.is_empty()) {
            v.push("vars");
        }
        v
    }

    /// Check values are sane; returns the problems.
    pub fn check(&self) -> Result<(), String> {
        let mut bad = vec![];
        let pos = |x: Option<f64>, n: &str, bad: &mut Vec<String>| {
            if let Some(v) = x {
                if !(v.is_finite() && v > 0.0) {
                    bad.push(format!("{n} must be a positive number"));
                }
            }
        };
        if let Some(e) = &self.engine {
            pos(e.torque_scale, "engine.torque_scale", &mut bad);
            pos(e.idle_rpm, "engine.idle_rpm", &mut bad);
            pos(e.rev_limiter_rpm, "engine.rev_limiter_rpm", &mut bad);
            pos(e.redline_rpm, "engine.redline_rpm", &mut bad);
            pos(e.inertia, "engine.inertia", &mut bad);
            if let Some(c) = &e.torque_curve {
                if c.len() < 2 || c.iter().any(|p| !p[0].is_finite() || !p[1].is_finite() || p[0] < 0.0) {
                    bad.push("engine.torque_curve: at least two [rpm, N m] points".into());
                }
            }
        }
        if let Some(g) = &self.gearbox {
            if let Some(r) = &g.ratios {
                if r.is_empty() || r.iter().any(|x| !(x.is_finite() && *x > 0.0)) {
                    bad.push("gearbox.ratios: positive numbers, first gear first".into());
                }
            }
            pos(g.reverse, "gearbox.reverse", &mut bad);
            pos(g.final_drive, "gearbox.final_drive", &mut bad);
            if let Some(m) = &g.mode {
                if m != "auto" && m != "manual" {
                    bad.push("gearbox.mode: auto or manual".into());
                }
            }
        }
        if let Some(t) = &self.tyres {
            if let Some(c) = &t.compound {
                if !COMPOUNDS.iter().any(|x| x.0 == c) {
                    bad.push(format!("tyres.compound: one of {}", COMPOUNDS.iter().map(|x| x.0).collect::<Vec<_>>().join(", ")));
                }
            }
            pos(t.grip, "tyres.grip", &mut bad);
        }
        if let Some(b) = &self.brakes {
            if let Some(x) = b.bias_front {
                if !(0.0..=1.0).contains(&x) {
                    bad.push("brakes.bias_front: 0..1".into());
                }
            }
        }
        if let Some(d) = &self.damage {
            for k in d.zones.iter().flat_map(|z| z.keys()) {
                if !ZONES.contains(&k.as_str()) {
                    bad.push(format!("damage.zones: unknown zone '{k}' (zones: {})", ZONES.join(", ")));
                }
            }
        }
        if let Some(p) = &self.paint {
            if let Some(n) = &p.preset {
                if paint_preset(n).is_none() {
                    bad.push(format!("paint.preset: one of {}", PAINT_PRESETS.iter().map(|x| x.0).collect::<Vec<_>>().join(", ")));
                }
            }
            for s in p.slots.iter().flatten() {
                if hex_linear(&s.color).is_none() {
                    bad.push(format!("paint slot colour '{}': use #rrggbb", s.color));
                }
            }
        }
        if bad.is_empty() { Ok(()) } else { Err(bad.join("; ")) }
    }
}

pub fn paint_preset(name: &str) -> Option<PaintSlot> {
    let n = name.to_lowercase();
    PAINT_PRESETS.iter().find(|p| p.0 == n).map(|p| PaintSlot { color: p.1.into(), metallic: p.2, roughness: p.3, clearcoat: p.4 })
}

/// "#rrggbb" (sRGB) to linear RGBA.
pub fn hex_linear(s: &str) -> Option<[f32; 4]> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok().map(|x| srgb_to_linear(x as f32 / 255.0));
    Some([c(0)?, c(2)?, c(4)?, 1.0])
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// Linear RGB to "#rrggbb" (sRGB).
pub fn linear_hex(c: [f32; 4]) -> String {
    let f = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        let s = if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
        (s * 255.0).round() as u8
    };
    format!("#{:02x}{:02x}{:02x}", f(c[0]), f(c[1]), f(c[2]))
}

// ------------------------------------------------------------------ what the vehicle is made of

/// An axle: its wheels and where it is (vehicle space y; front has the smallest).
#[derive(Clone, Debug)]
pub struct Axle {
    pub y: f64,
    pub wheels: Vec<usize>,
}

/// The rest-shape bounds of the body (wheels left out), vehicle space.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub min: DVec3,
    pub max: DVec3,
}

impl Bounds {
    pub fn of(def: &VehicleDef) -> Bounds {
        let mut min = DVec3::splat(f64::MAX);
        let mut max = DVec3::splat(f64::MIN);
        let mut any = false;
        for n in def.nodes.iter().filter(|n| n.wheel.is_none()) {
            min = min.min(n.pos);
            max = max.max(n.pos);
            any = true;
        }
        if !any {
            for n in &def.nodes {
                min = min.min(n.pos);
                max = max.max(n.pos);
            }
        }
        if def.nodes.is_empty() {
            return Bounds { min: DVec3::new(-0.9, -2.2, 0.0), max: DVec3::new(0.9, 2.2, 1.4) };
        }
        Bounds { min, max }
    }
    pub fn size(&self) -> DVec3 {
        self.max - self.min
    }
    pub fn center(&self) -> DVec3 {
        (self.min + self.max) * 0.5
    }
}

/// Group the wheels into axles by their place along the car, front first.
pub fn axles(def: &VehicleDef) -> Vec<Axle> {
    let mut list: Vec<Axle> = vec![];
    for (wi, w) in def.wheels.iter().enumerate() {
        let c = (def.nodes[w.node1].pos + def.nodes[w.node2].pos) * 0.5;
        match list.iter_mut().find(|a| (a.y - c.y).abs() < 0.45) {
            Some(a) => {
                a.y = (a.y * a.wheels.len() as f64 + c.y) / (a.wheels.len() + 1) as f64;
                a.wheels.push(wi);
            }
            None => list.push(Axle { y: c.y, wheels: vec![wi] }),
        }
    }
    list.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal));
    list
}

/// The damage zone a point (vehicle space) is in.
pub fn zone_of(p: DVec3, b: &Bounds) -> &'static str {
    let c = b.center();
    let h = (b.size() * 0.5).max(DVec3::splat(0.05));
    // -1..1 across: left +, front +; 0..1 up
    let fx = (p.x - c.x) / h.x;
    let fy = (c.y - p.y) / h.y;
    let fz = (p.z - b.min.z) / (b.size().z.max(0.1));
    if fy.abs() >= 0.6 {
        if fy > 0.0 { "front" } else { "rear" }
    } else if fz >= 0.7 {
        "roof"
    } else if fz <= 0.15 || fx.abs() < 0.2 {
        if fz > 0.5 { "roof" } else { "underbody" }
    } else if fx > 0.0 {
        "left"
    } else {
        "right"
    }
}

fn lname(s: &str) -> String {
    s.to_lowercase()
}

/// Which beams and torsion bars are the suspension of which axle, and which zone every other beam is in.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub axles: Vec<(f64, Vec<usize>)>,
    pub springs: Vec<(usize, usize)>,
    pub dampers: Vec<(usize, usize)>,
    pub arb_torsion: Vec<(usize, usize)>,
    pub arb_beams: Vec<(usize, usize)>,
    /// zone index (into ZONES) per beam; None for wheel beams
    pub zone: Vec<Option<u8>>,
    pub tyre_nodes: Vec<usize>,
    /// how the springs were found: "named" (spring_*, shock_*) or "guessed"
    pub found_by: &'static str,
}

impl Layout {
    pub fn of(def: &VehicleDef) -> Layout {
        let ax = axles(def);
        let b = Bounds::of(def);
        let axle_of = |y: f64| -> usize {
            ax.iter().enumerate().min_by(|a, c| (a.1.y - y).abs().partial_cmp(&(c.1.y - y).abs()).unwrap_or(std::cmp::Ordering::Equal)).map(|x| x.0).unwrap_or(0)
        };
        let is_wheel = |i: usize| def.nodes[i].wheel.is_some();
        let mut l = Layout { axles: ax.iter().map(|a| (a.y, a.wheels.clone())).collect(), found_by: "named", ..Default::default() };
        let wheel_c: Vec<DVec3> = def.wheels.iter().map(|w| (def.nodes[w.node1].pos + def.nodes[w.node2].pos) * 0.5).collect();
        let near_wheel = |p: DVec3| wheel_c.iter().any(|c| (DVec3::new(p.x - c.x, p.y - c.y, 0.0)).length() < 0.9 && (p.z - c.z).abs() < 0.9);
        for (i, bd) in def.beams.iter().enumerate() {
            let mid = (def.nodes[bd.a].pos + def.nodes[bd.b].pos) * 0.5;
            let n = lname(&bd.name);
            let axle = axle_of(mid.y);
            if !ax.is_empty() {
                if n.contains("spring") && !n.contains("bump") {
                    l.springs.push((i, axle));
                } else if n.contains("shock") || n.contains("damper") {
                    l.dampers.push((i, axle));
                } else if n.contains("arb") || n.contains("sway") || n.contains("antiroll") || n.contains("anti_roll") || n.contains("stabil") {
                    l.arb_beams.push((i, axle));
                }
            }
            l.zone.push(if is_wheel(bd.a) || is_wheel(bd.b) { None } else { ZONES.iter().position(|z| *z == zone_of(mid, &b)).map(|x| x as u8) });
        }
        if l.springs.is_empty() && !ax.is_empty() {
            // no BeamNG names: springs are the precompressed, moderately stiff beams by the wheels; dampers the
            // beams that only damp
            l.found_by = "guessed";
            for (i, bd) in def.beams.iter().enumerate() {
                let (pa, pb) = (def.nodes[bd.a].pos, def.nodes[bd.b].pos);
                let mid = (pa + pb) * 0.5;
                let len = (pb - pa).length();
                if is_wheel(bd.a) && is_wheel(bd.b) || !near_wheel(mid) || !(0.08..1.0).contains(&len) {
                    continue;
                }
                let pre = (bd.precompression - 1.0).abs() > 1e-3 || bd.precompression_range.abs() > 1e-4;
                if pre && (5_000.0..600_000.0).contains(&bd.spring) {
                    l.springs.push((i, axle_of(mid.y)));
                } else if bd.spring < 1_000.0 && bd.damp > 400.0 {
                    l.dampers.push((i, axle_of(mid.y)));
                }
            }
        }
        if !ax.is_empty() {
            for (i, t) in def.torsion.iter().enumerate() {
                let mid = (def.nodes[t.n[1]].pos + def.nodes[t.n[2]].pos) * 0.5;
                l.arb_torsion.push((i, axle_of(mid.y)));
            }
        }
        l.tyre_nodes = def.nodes.iter().enumerate().filter(|(_, n)| n.tire).map(|(i, _)| i).collect();
        l
    }

    /// Tuning axle (0 front, 1 rear) of a vehicle axle.
    pub fn side(&self, axle: usize) -> usize {
        if axle == 0 { 0 } else { 1 }
    }
}

fn mean(it: impl Iterator<Item = f64>) -> Option<f64> {
    let (mut s, mut n) = (0.0, 0usize);
    for x in it {
        if x.is_finite() {
            s += x;
            n += 1;
        }
    }
    (n > 0).then(|| s / n as f64)
}

fn r2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// BeamNG vehicle space (x left, y back, z up) relative to the reference node, to the car frame
/// (x right, y up, z back).
pub fn to_car(p: DVec3, refp: DVec3) -> DVec3 {
    let d = p - refp;
    DVec3::new(-d.x, d.z, d.y)
}

/// The car frame back to vehicle space.
pub fn from_car(c: DVec3, refp: DVec3) -> DVec3 {
    refp + DVec3::new(-c.x, c.z, c.y)
}

pub fn ref_pos(def: &VehicleDef) -> DVec3 {
    def.ref_nodes[0].and_then(|i| def.nodes.get(i)).map(|n| n.pos).unwrap_or(DVec3::ZERO)
}

/// The vehicle as the mod builds it, as a fully filled tuning.
pub fn imported(def: &VehicleDef) -> Tuning {
    let dt = Drivetrain::new(def);
    let l = Layout::of(def);
    let neutral = dt.ratios.iter().position(|r| *r == 0.0).unwrap_or(0);
    let fwd: Vec<f64> = dt.ratios[neutral + 1..].to_vec();
    let rev = dt.ratios[..neutral].last().map(|r| r.abs()).unwrap_or(0.0);
    let diffs = dt.diff_ratios();
    let axle = |side: usize| -> AxleTune {
        let on = |a: usize| l.side(a) == side;
        AxleTune {
            spring_rate: mean(l.springs.iter().filter(|s| on(s.1)).map(|s| def.beams[s.0].spring)).map(r2),
            bump_damping: mean(l.dampers.iter().filter(|s| on(s.1)).map(|s| def.beams[s.0].damp)).map(r2),
            rebound_damping: mean(l.dampers.iter().filter(|s| on(s.1)).map(|s| def.beams[s.0].damp_rebound)).map(r2),
            ride_height: Some(0.0),
            anti_roll: mean(l.arb_torsion.iter().filter(|s| on(s.1)).map(|s| def.torsion[s.0].spring)).or_else(|| mean(l.arb_beams.iter().filter(|s| on(s.1)).map(|s| def.beams[s.0].spring))).map(r2),
        }
    };
    let front_wheels: Vec<usize> = l.axles.first().map(|a| a.1.clone()).unwrap_or_default();
    let psi = |front: bool| mean(def.wheels.iter().enumerate().filter(|(i, _)| front_wheels.contains(i) == front).map(|(_, w)| w.pressure_psi));
    let brake_total: f64 = def.wheels.iter().map(|w| w.brake_torque).sum();
    let brake_front: f64 = def.wheels.iter().enumerate().filter(|(i, _)| front_wheels.contains(i)).map(|(_, w)| w.brake_torque).sum();
    let park: f64 = def.wheels.iter().map(|w| w.parking_torque).sum();
    let b = Bounds::of(def);
    let paints = def.paints.iter().map(|p| PaintSlot { color: linear_hex(*p), ..Default::default() }).collect::<Vec<_>>();
    Tuning {
        name: String::new(),
        description: String::new(),
        engine: Some(EngineTune {
            torque_curve: Some(dt.curve().iter().map(|c| [c.0, r2(c.1)]).collect()),
            torque_scale: Some(1.0),
            boost_psi: dt.boost_limit().map(r2),
            idle_rpm: Some(dt.idle_rpm),
            redline_rpm: Some(dt.max_rpm),
            rev_limiter_rpm: Some(dt.max_rpm),
            inertia: Some(dt.inertia()),
            tcs: None,
        }),
        gearbox: Some(GearboxTune {
            ratios: Some(fwd),
            reverse: Some(rev),
            final_drive: Some(diffs.first().copied().unwrap_or(1.0)),
            shift_up_rpm: Some(dt.shift_up_rpm().round()),
            shift_down_rpm: Some((dt.shift_up_rpm() * 0.68).round()),
            mode: Some("auto".into()),
        }),
        suspension: Some(SuspensionTune { front: Some(axle(0)), rear: Some(axle(1)) }),
        tyres: Some(TyreTune { compound: Some("stock".into()), grip: Some(1.0), pressure_front_psi: psi(true).map(r2), pressure_rear_psi: psi(false).map(r2) }),
        brakes: Some(BrakeTune { torque_nm: Some(brake_total.round()), bias_front: Some(if brake_total > 0.0 { r2(brake_front / brake_total) } else { 0.5 }), parking_torque_nm: Some(park.round()), abs: None }),
        aero: Some(AeroTune { drag_coefficient: Some(0.33), frontal_area: Some(r2(b.size().x * b.size().z * 0.82)), downforce_front: Some(0.0), downforce_rear: Some(0.0), body_aero_scale: Some(1.0) }),
        ballast: Some(vec![]),
        damage: Some(DamageTune { zones: Some(ZONES.iter().map(|z| (z.to_string(), ZoneTune::default())).collect()) }),
        paint: Some(PaintTune { preset: None, slots: Some(paints) }),
        sound: Some(SoundProfile { cylinders: guess_cylinders(def), ..Default::default() }),
        water: None,
        aircraft: None,
        vars: Some(def.variables.iter().map(|v| (v.name.clone(), v.value)).collect()),
    }
}

/// Cylinder count from the engine's data or its name (BeamNG engines rarely say).
pub fn guess_cylinders(def: &VehicleDef) -> u32 {
    for d in &def.devices {
        if d.kind == "combustionEngine" {
            if let Some(c) = d.data.get("cylinders").and_then(Value::as_u64) {
                return c as u32;
            }
        }
    }
    let names: String = def.parts.iter().map(|(s, p)| format!("{s} {p} ")).collect::<String>().to_lowercase();
    for (k, n) in [("v12", 12), ("v10", 10), ("v8", 8), ("i6", 6), ("v6", 6), ("rb26", 6), ("i5", 5), ("i4", 4), ("i3", 3), ("rotary", 2)] {
        if names.contains(k) {
            return n;
        }
    }
    6
}

// ------------------------------------------------------------------ applying it to a running vehicle

#[derive(Clone, Debug)]
struct BeamBase {
    k: f64,
    c: f64,
    c_reb: f64,
    c_fast: f64,
    c_reb_fast: f64,
    deform: f64,
    strength: f64,
}

/// A running vehicle's tuning state: the overlay, the imported values, and the solver as spawned.
pub struct Live {
    pub tuning: Tuning,
    pub imported: Tuning,
    pub layout: Layout,
    beams: Vec<BeamBase>,
    torsion: Vec<(f64, f64)>,
    fric: Vec<(f64, f64)>,
    mass: Vec<f64>,
    brakes: Vec<(f64, f64)>,
    aero: Vec<(f64, f64)>,
    diffs: Vec<f64>,
    /// ride height offset applied per tuning side (front, rear)
    ride: [f64; 2],
}

/// What applying a tuning did.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Applied {
    pub applied: Vec<String>,
    /// fields that need the vehicle assembled again (`vehicle_tune {..., rebuild: true}`)
    pub needs_rebuild: Vec<String>,
    pub warnings: Vec<String>,
    /// the paint changed: the drawn mesh must be rebuilt
    #[serde(skip)]
    pub repaint: bool,
}

impl Live {
    pub fn new(def: &VehicleDef, sim: &Sim) -> Live {
        Live {
            tuning: Tuning::default(),
            imported: imported(def),
            layout: Layout::of(def),
            beams: sim.beams.iter().map(|b| BeamBase { k: b.k, c: b.c, c_reb: b.c_reb, c_fast: b.c_fast, c_reb_fast: b.c_reb_fast, deform: b.deform, strength: b.strength }).collect(),
            torsion: sim.torsion.iter().map(|t| (t.k, t.c)).collect(),
            fric: sim.fric.iter().zip(sim.sfric.iter()).map(|(a, b)| (*a, *b)).collect(),
            mass: sim.m.clone(),
            brakes: sim.wheels.iter().map(|w| (w.def.brake_torque, w.def.parking_torque)).collect(),
            aero: sim.aero.iter().map(|t| (t.drag, t.lift)).collect(),
            diffs: sim.drivetrain.diff_ratios(),
            ride: [0.0; 2],
        }
    }

    /// The effective tuning: imported values with the overlay on top.
    pub fn effective(&self) -> Tuning {
        self.imported.overlay(&self.tuning.to_json()).unwrap_or_else(|_| self.imported.clone())
    }

    /// Make `overlay` the vehicle's tuning and apply everything that can change while it runs.
    pub fn apply(&mut self, def: &VehicleDef, sim: &mut Sim, overlay: Tuning) -> Applied {
        let mut out = Applied::default();
        let old_vars = self.tuning.vars.clone();
        let old_paint = self.tuning.paint.clone();
        self.tuning = overlay;
        let eff = self.effective();
        let imp = self.imported.clone();
        let t = &self.tuning;
        // engine
        let ee = eff.engine.clone().unwrap_or_default();
        let (eg, ig) = (eff.gearbox.clone().unwrap_or_default(), imp.gearbox.clone().unwrap_or_default());
        if sim.drivetrain.has_engine() {
            let scale = ee.torque_scale.unwrap_or(1.0);
            let curve: Vec<(f64, f64)> = ee.torque_curve.clone().unwrap_or_default().iter().map(|p| (p[0], p[1] * scale)).collect();
            if let Some(b) = ee.boost_psi {
                sim.drivetrain.set_boost_limit(b);
            }
            let shift_up = t.gearbox.as_ref().and_then(|g| g.shift_up_rpm).or_else(|| t.engine.as_ref().and_then(|e| e.redline_rpm).map(|r| r * 0.97));
            sim.drivetrain.set_engine(curve, ee.idle_rpm.unwrap_or(800.0), ee.rev_limiter_rpm.unwrap_or(6500.0), ee.inertia.unwrap_or(0.15), shift_up);
            if t.engine.is_some() {
                out.applied.push("engine".into());
            }
            // gearbox
            let fwd = eg.ratios.clone().unwrap_or_default();
            let mut ratios: Vec<f64> = vec![];
            if eg.reverse.unwrap_or(0.0) > 0.0 {
                ratios.push(-eg.reverse.unwrap_or(0.0));
            }
            ratios.push(0.0);
            ratios.extend(fwd);
            sim.drivetrain.set_ratios(ratios);
            let fd0 = ig.final_drive.unwrap_or(1.0);
            let fd = eg.final_drive.unwrap_or(fd0);
            let k = if fd0.abs() > 1e-9 { fd / fd0 } else { 1.0 };
            sim.drivetrain.set_diff_ratios(&self.diffs.iter().map(|r| r * k).collect::<Vec<_>>());
            sim.drivetrain.shift_down_rpm = t.gearbox.as_ref().and_then(|g| g.shift_down_rpm);
            if t.gearbox.is_some() {
                out.applied.push("gearbox".into());
            }
        } else if t.engine.is_some() || t.gearbox.is_some() {
            out.warnings.push("this vehicle has no engine: engine and gearbox are ignored".into());
        }
        // suspension
        let (es, is) = (eff.suspension.clone().unwrap_or_default(), imp.suspension.clone().unwrap_or_default());
        let sides = [(es.front.clone().unwrap_or_default(), is.front.clone().unwrap_or_default()), (es.rear.clone().unwrap_or_default(), is.rear.clone().unwrap_or_default())];
        let ratio = |e: Option<f64>, i: Option<f64>| -> f64 {
            match (e, i) {
                (Some(e), Some(i)) if i.abs() > 1e-9 => e / i,
                _ => 1.0,
            }
        };
        for &(bi, a) in &self.layout.springs {
            let s = self.layout.side(a);
            let k = ratio(sides[s].0.spring_rate, sides[s].1.spring_rate);
            let bb = &self.beams[bi];
            let b = &mut sim.beams[bi];
            b.k = bb.k * k;
            if b.kind == BeamKind::Anisotropic {
                b.k_exp = b.k;
            }
        }
        for s in 0..2 {
            let want = sides[s].0.ride_height.unwrap_or(0.0).clamp(-0.3, 0.3);
            let d = want - self.ride[s];
            if d.abs() > 1e-6 {
                for &(bi, a) in self.layout.springs.iter().filter(|x| self.layout.side(x.1) == s) {
                    let b = &mut sim.beams[bi];
                    b.rest = (b.rest + d).max(0.01);
                    b.rest0 = (b.rest0 + d).max(0.01);
                    let _ = a;
                }
                for &(bi, _) in self.layout.dampers.iter().filter(|x| self.layout.side(x.1) == s) {
                    let b = &mut sim.beams[bi];
                    b.short = (b.short + d).max(0.0);
                    b.long += d;
                    b.rest = (b.rest + d).max(0.01);
                    b.rest0 = (b.rest0 + d).max(0.01);
                }
                self.ride[s] = want;
            }
        }
        for &(bi, a) in &self.layout.dampers {
            let s = self.layout.side(a);
            let kb = ratio(sides[s].0.bump_damping, sides[s].1.bump_damping);
            let kr = ratio(sides[s].0.rebound_damping, sides[s].1.rebound_damping);
            let bb = &self.beams[bi];
            let b = &mut sim.beams[bi];
            b.c = bb.c * kb;
            b.c_fast = bb.c_fast * kb;
            b.c_reb = bb.c_reb * kr;
            b.c_reb_fast = bb.c_reb_fast * kr;
        }
        for &(ti, a) in &self.layout.arb_torsion {
            let s = self.layout.side(a);
            let k = ratio(sides[s].0.anti_roll, sides[s].1.anti_roll);
            sim.torsion[ti].k = self.torsion[ti].0 * k;
        }
        for &(bi, a) in &self.layout.arb_beams {
            let s = self.layout.side(a);
            let k = ratio(sides[s].0.anti_roll, sides[s].1.anti_roll);
            sim.beams[bi].k = self.beams[bi].k * k;
        }
        if let Some(st) = &t.suspension {
            if self.layout.springs.is_empty() && self.layout.dampers.is_empty() {
                out.warnings.push("no springs or dampers found (beams named spring_* / shock_*): suspension not changed; try its jbeam vars".into());
            } else {
                out.applied.push(format!("suspension ({} springs, {} dampers, {} anti-roll, {})", self.layout.springs.len(), self.layout.dampers.len(), self.layout.arb_torsion.len() + self.layout.arb_beams.len(), self.layout.found_by));
            }
            let _ = st;
        }
        // tyres: grip on the tread nodes, pressure per axle
        let et = eff.tyres.clone().unwrap_or_default();
        let (cg, cs) = COMPOUNDS.iter().find(|c| Some(c.0) == et.compound.as_deref()).map(|c| (c.1, c.2)).unwrap_or((1.0, 1.0));
        let g = et.grip.unwrap_or(1.0);
        for &i in &self.layout.tyre_nodes {
            sim.fric[i] = self.fric[i].0 * cg * g;
            sim.sfric[i] = self.fric[i].1 * cs * g;
        }
        let front: Vec<usize> = self.layout.axles.first().map(|a| a.1.clone()).unwrap_or_default();
        for (wi, w) in sim.wheels.iter_mut().enumerate() {
            let p = if front.contains(&wi) { et.pressure_front_psi } else { et.pressure_rear_psi };
            if let Some(p) = p {
                w.def.pressure_psi = p.clamp(0.0, 200.0);
            }
        }
        if t.tyres.is_some() {
            out.applied.push("tyres".into());
        }
        // brakes
        let (eb, ib) = (eff.brakes.clone().unwrap_or_default(), imp.brakes.clone().unwrap_or_default());
        let total = eb.torque_nm.unwrap_or(0.0).max(0.0);
        let bias = eb.bias_front.unwrap_or(0.5).clamp(0.0, 1.0);
        let nf = sim.wheels.iter().enumerate().filter(|(i, w)| front.contains(i) && self.brakes[*i].0 > 0.0 || front.contains(i) && w.def.brake_torque > 0.0).count().max(1);
        let nr = sim.wheels.iter().enumerate().filter(|(i, _)| !front.contains(i) && self.brakes[*i].0 > 0.0).count().max(1);
        let tuned_brakes = t.brakes.as_ref().is_some_and(|b| b.torque_nm.is_some() || b.bias_front.is_some());
        let park_k = ratio(eb.parking_torque_nm, ib.parking_torque_nm);
        for (wi, w) in sim.wheels.iter_mut().enumerate() {
            let (b0, p0) = self.brakes[wi];
            w.def.brake_torque = if tuned_brakes && b0 > 0.0 {
                if front.contains(&wi) { total * bias / nf as f64 } else { total * (1.0 - bias) / nr as f64 }
            } else {
                b0
            };
            w.def.parking_torque = p0 * park_k;
        }
        if t.brakes.is_some() {
            out.applied.push("brakes".into());
        }
        // body aero
        let ea = eff.aero.clone().unwrap_or_default();
        let parametric = t.aero.as_ref().is_some_and(|a| a.drag_coefficient.is_some() || a.frontal_area.is_some());
        let body = t.aero.as_ref().and_then(|a| a.body_aero_scale).unwrap_or(if parametric { 0.0 } else { ea.body_aero_scale.unwrap_or(1.0) });
        for (tri, base) in sim.aero.iter_mut().zip(self.aero.iter()) {
            tri.drag = base.0 * body;
            tri.lift = base.1 * body;
        }
        if t.aero.is_some() {
            out.applied.push("aero".into());
        }
        // ballast: added to the nearest body nodes
        let refp = ref_pos(def);
        for (i, m) in self.mass.iter().enumerate() {
            sim.m[i] = *m;
        }
        let mut added = 0.0;
        for bl in eff.ballast.iter().flatten() {
            if !(bl.mass_kg.is_finite() && bl.mass_kg > 0.0) {
                continue;
            }
            let at = from_car(DVec3::from(bl.position), refp);
            let mut near: Vec<(f64, usize)> = def.nodes.iter().enumerate().filter(|(_, n)| n.wheel.is_none()).map(|(i, n)| (n.pos.distance_squared(at), i)).collect();
            near.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            near.truncate(6);
            let wsum: f64 = near.iter().map(|x| 1.0 / (x.0.sqrt() + 0.05)).sum();
            for (d2, i) in near {
                sim.m[i] += bl.mass_kg * (1.0 / (d2.sqrt() + 0.05)) / wsum;
            }
            added += bl.mass_kg;
        }
        for i in 0..sim.m.len() {
            sim.inv_m[i] = 1.0 / sim.m[i].max(1e-3);
        }
        sim.mass = sim.m.iter().sum();
        if t.ballast.is_some() {
            out.applied.push(format!("ballast ({added:.0} kg)"));
        }
        // damage zones
        let zones = eff.damage.as_ref().and_then(|d| d.zones.clone()).unwrap_or_default();
        let zm: Vec<ZoneTune> = ZONES.iter().map(|z| zones.get(*z).cloned().unwrap_or_default()).collect();
        for (bi, z) in self.layout.zone.iter().enumerate() {
            let Some(z) = z else { continue };
            let (bb, zt) = (&self.beams[bi], &zm[*z as usize]);
            let b = &mut sim.beams[bi];
            if bb.deform.is_finite() && bb.deform < f64::MAX {
                b.deform = bb.deform * zt.deform.max(0.01);
            }
            if bb.strength < f64::MAX {
                b.strength = (bb.strength * zt.strength.max(0.01)).max(1.0);
            }
        }
        if t.damage.is_some() {
            out.applied.push("damage zones".into());
        }
        // paint and the rest
        if t.paint != old_paint {
            out.repaint = true;
            out.applied.push("paint".into());
        }
        for (k, on) in [("sound", t.sound.is_some()), ("water", t.water.is_some()), ("aircraft", t.aircraft.is_some())] {
            if on {
                out.applied.push(k.into());
            }
        }
        if t.vars != old_vars && t.vars.as_ref().is_some_and(|v| !v.is_empty()) {
            out.needs_rebuild.push("vars".into());
        }
        out
    }

    /// Paints (linear RGBA) and finishes for drawing.
    pub fn paints(&self, fallback: &[[f32; 4]]) -> (Vec<[f32; 4]>, Vec<PaintSlot>) {
        let p = self.tuning.paint.clone().unwrap_or_default();
        let mut slots: Vec<PaintSlot> = match &p.slots {
            Some(s) if !s.is_empty() => s.clone(),
            _ => fallback.iter().map(|c| PaintSlot { color: linear_hex(*c), ..Default::default() }).collect(),
        };
        if let Some(pr) = p.preset.as_deref().and_then(paint_preset) {
            if slots.is_empty() {
                slots.push(pr);
            } else {
                slots[0] = pr;
            }
        }
        let cols = slots.iter().map(|s| hex_linear(&s.color).unwrap_or([0.5, 0.5, 0.5, 1.0])).collect();
        (cols, slots)
    }
}

// ------------------------------------------------------------------ derived numbers

/// Centre of mass (vehicle space) and mass of the nodes (with the sim's current masses).
pub fn centre_of_mass(def: &VehicleDef, masses: &[f64]) -> (DVec3, f64) {
    let mut c = DVec3::ZERO;
    let mut m = 0.0;
    for (n, &mm) in def.nodes.iter().zip(masses.iter()) {
        c += n.pos * mm;
        m += mm;
    }
    (c / m.max(1e-6), m)
}

/// The numbers an editor shows next to a tuning: power and torque peaks, top speed per gear, weight split,
/// centre of mass, and a 0-100 km/h estimate.
pub fn derived(def: &VehicleDef, eff: &Tuning, masses: &[f64]) -> Value {
    let e = eff.engine.clone().unwrap_or_default();
    let g = eff.gearbox.clone().unwrap_or_default();
    let scale = e.torque_scale.unwrap_or(1.0);
    let limit = e.rev_limiter_rpm.unwrap_or(6500.0);
    let mut dt = Drivetrain::new(def);
    let curve: Vec<(f64, f64)> = e.torque_curve.clone().unwrap_or_default().iter().map(|p| (p[0], p[1] * scale)).collect();
    // what reaches the clutch: with the boost it settles at, less the engine's own friction
    let curve: Vec<(f64, f64)> = if dt.has_engine() && !curve.is_empty() {
        if let Some(b) = e.boost_psi {
            dt.set_boost_limit(b);
        }
        dt.set_engine(curve, e.idle_rpm.unwrap_or(800.0), limit, e.inertia.unwrap_or(0.15), None);
        (0..=(limit / 100.0) as usize).map(|i| (i as f64 * 100.0, dt.full_torque(i as f64 * 100.0).max(0.0))).collect()
    } else {
        curve
    };
    let (mut tq, mut tq_rpm, mut pw, mut pw_rpm) = (0.0, 0.0, 0.0, 0.0);
    // sample finely between the points
    let tq_at = |rpm: f64| interp(&curve, rpm);
    let mut rpm = curve.first().map(|c| c.0).unwrap_or(0.0).max(500.0);
    while rpm <= limit {
        let t = tq_at(rpm);
        let p = t * rpm * std::f64::consts::TAU / 60.0;
        if t > tq {
            tq = t;
            tq_rpm = rpm;
        }
        if p > pw {
            pw = p;
            pw_rpm = rpm;
        }
        rpm += 50.0;
    }
    let (com, mass) = centre_of_mass(def, masses);
    let refp = ref_pos(def);
    let l = Layout::of(def);
    let (front_y, rear_y) = (l.axles.first().map(|a| a.0).unwrap_or(-1.3), l.axles.last().map(|a| a.0).unwrap_or(1.3));
    let wb = (rear_y - front_y).abs().max(0.5);
    let front_share = ((rear_y - com.y) / (rear_y - front_y)).clamp(0.0, 1.0);
    let b = Bounds::of(def);
    let left_share = (0.5 + (com.x - b.center().x) / b.size().x.max(0.5)).clamp(0.0, 1.0);
    // driven wheel radius
    let radius = mean(def.wheels.iter().enumerate().filter(|(i, _)| dt.driven.get(*i).copied().unwrap_or(false)).map(|(_, w)| w.radius)).or_else(|| mean(def.wheels.iter().map(|w| w.radius))).unwrap_or(0.32);
    let fd = g.final_drive.unwrap_or(1.0);
    let ratios = g.ratios.clone().unwrap_or_default();
    let a = eff.aero.clone().unwrap_or_default();
    let cda = a.drag_coefficient.unwrap_or(0.33) * a.frontal_area.unwrap_or(2.0);
    let drag_top = drag_limited_speed(pw * 0.85, cda, mass);
    let per_gear: Vec<Value> = ratios.iter().enumerate().map(|(i, r)| {
        let v = limit / (r * fd).max(1e-6) * std::f64::consts::TAU / 60.0 * radius;
        json!({"gear": i + 1, "ratio": r, "top_speed_kmh": (v.min(drag_top) * 3.6).round(), "rev_limited_kmh": (v * 3.6).round()})
    }).collect();
    let top = ratios.iter().map(|r| limit / (r * fd).max(1e-6) * std::f64::consts::TAU / 60.0 * radius).fold(0.0, f64::max).min(drag_top);
    let driven_share = {
        // weight on the driven axles
        let fdrive = l.axles.first().is_some_and(|a| a.1.iter().any(|w| dt.driven.get(*w).copied().unwrap_or(false)));
        let rdrive = l.axles.len() > 1 && l.axles.last().is_some_and(|a| a.1.iter().any(|w| dt.driven.get(*w).copied().unwrap_or(false)));
        match (fdrive, rdrive) {
            (true, true) => 1.0,
            (true, false) => front_share,
            (false, true) => 1.0 - front_share,
            _ => 0.5,
        }
    };
    let grip = eff.tyres.as_ref().and_then(|t| t.grip).unwrap_or(1.0) * COMPOUNDS.iter().find(|c| Some(c.0) == eff.tyres.as_ref().and_then(|t| t.compound.as_deref())).map(|c| c.1).unwrap_or(1.0);
    let launch = launch_estimate(&curve, &ratios, fd, radius, mass, limit, e.idle_rpm.unwrap_or(800.0), driven_share * grip, cda);
    json!({
        "mass_kg": mass.round(),
        "centre_of_mass": {"car_frame": to_car(com, refp).to_array().map(r2), "vehicle_space": com.to_array().map(r2)},
        "weight_distribution": {"front": r2(front_share), "rear": r2(1.0 - front_share), "left": r2(left_share), "right": r2(1.0 - left_share)},
        "wheelbase_m": r2(wb),
        "torque_peak": {"nm": tq.round(), "rpm": tq_rpm},
        "power_peak": {"kw": (pw / 1000.0).round(), "hp": (pw / 745.7).round(), "rpm": pw_rpm},
        "power_to_weight_kw_per_tonne": r2(pw / mass.max(1.0)),
        "wheel_radius_m": (radius * 1000.0).round() / 1000.0,
        "gears": per_gear,
        "top_speed_kmh": (top * 3.6).round(),
        "zero_to_100_kmh_s": launch.map(r2),
        "note": "estimates from the curve, ratios, mass and drag (straight line, no wheelspin model beyond a grip cap)",
    })
}

pub fn interp(c: &[(f64, f64)], x: f64) -> f64 {
    if c.is_empty() {
        return 0.0;
    }
    if x <= c[0].0 {
        return c[0].1;
    }
    for w in c.windows(2) {
        if x <= w[1].0 {
            let t = (x - w[0].0) / (w[1].0 - w[0].0).max(1e-9);
            return w[0].1 + (w[1].1 - w[0].1) * t;
        }
    }
    c.last().unwrap().1
}

fn drag_limited_speed(power: f64, cda: f64, mass: f64) -> f64 {
    // power = (0.5 rho CdA v^2 + crr m g) v
    let (mut lo, mut hi) = (0.0, 150.0);
    for _ in 0..60 {
        let v = (lo + hi) * 0.5;
        let need = (0.5 * 1.225 * cda * v * v + 0.012 * mass * 9.81) * v;
        if need > power { hi = v } else { lo = v }
    }
    lo
}

/// Seconds from standstill to 100 km/h, flat out, shifting at the limiter: a straight-line sum of forces
/// (engine through the gears, capped by the grip on the driven wheels, less drag and rolling resistance).
#[allow(clippy::too_many_arguments)]
pub fn launch_estimate(curve: &[(f64, f64)], ratios: &[f64], fd: f64, r: f64, mass: f64, limit: f64, idle: f64, grip_share: f64, cda: f64) -> Option<f64> {
    if curve.is_empty() || ratios.is_empty() || mass <= 0.0 {
        return None;
    }
    let (mut v, mut t, mut gear) = (0.0f64, 0.0f64, 0usize);
    let dt = 0.01;
    let cap = 1.05 * 9.81 * mass * grip_share.clamp(0.05, 1.5);
    while v < 100.0 / 3.6 {
        let ratio = ratios[gear] * fd;
        let mut rpm = v / r * ratio * 60.0 / std::f64::consts::TAU;
        if rpm > limit * 0.98 && gear + 1 < ratios.len() {
            gear += 1;
            t += 0.15;
            continue;
        }
        // slipping clutch at launch: the engine holds near peak torque
        rpm = rpm.max(idle * 2.5);
        let f = (interp(curve, rpm) * ratio * 0.9 / r).min(cap) - 0.5 * 1.225 * cda * v * v - 0.012 * mass * 9.81;
        if f <= 0.0 && rpm >= limit * 0.98 {
            return None;
        }
        v += f.max(0.0) / mass * dt;
        t += dt;
        if t > 60.0 {
            return None;
        }
    }
    Some(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vehicle::def::*;

    #[test]
    fn tuning_round_trips_as_json() {
        let t = Tuning {
            name: "track".into(),
            engine: Some(EngineTune { torque_scale: Some(1.3), torque_curve: Some(vec![[1000.0, 200.0], [6000.0, 300.0]]), rev_limiter_rpm: Some(7800.0), ..Default::default() }),
            gearbox: Some(GearboxTune { ratios: Some(vec![3.2, 2.1, 1.5, 1.1, 0.9]), final_drive: Some(4.1), mode: Some("manual".into()), ..Default::default() }),
            suspension: Some(SuspensionTune { front: Some(AxleTune { spring_rate: Some(80_000.0), ride_height: Some(-0.02), ..Default::default() }), rear: None }),
            tyres: Some(TyreTune { compound: Some("slick".into()), ..Default::default() }),
            brakes: Some(BrakeTune { bias_front: Some(0.65), abs: Some(false), ..Default::default() }),
            aero: Some(AeroTune { downforce_rear: Some(400.0), ..Default::default() }),
            ballast: Some(vec![Ballast { mass_kg: 40.0, position: [0.0, 0.2, 1.5], name: "spare".into() }]),
            damage: Some(DamageTune { zones: Some([("front".to_string(), ZoneTune { deform: 2.0, strength: 1.5 })].into_iter().collect()) }),
            paint: Some(PaintTune { preset: Some("midnight purple".into()), slots: None }),
            sound: Some(SoundProfile::default()),
            water: Some(WaterProfile::default()),
            aircraft: None,
            vars: Some([("$spring_F".to_string(), 90000.0)].into_iter().collect()),
            description: String::new(),
        };
        t.check().unwrap();
        let text = serde_json::to_string_pretty(&t.to_json()).unwrap();
        let back = Tuning::from_json(&serde_json::from_str(&text).unwrap()).unwrap();
        assert_eq!(t, back);
        // a sparse overlay stays sparse
        let sparse = Tuning::from_json(&json!({"engine": {"torque_scale": 1.5}})).unwrap();
        assert_eq!(sparse.to_json(), json!({"engine": {"torque_scale": 1.5}}));
        // patches merge field by field; null clears
        let p = t.overlay(&json!({"engine": {"torque_scale": 2.0}, "aero": null})).unwrap();
        assert_eq!(p.engine.as_ref().unwrap().torque_scale, Some(2.0));
        assert_eq!(p.engine.as_ref().unwrap().rev_limiter_rpm, Some(7800.0));
        assert!(p.aero.is_none());
        // typos are refused, not silently ignored
        assert!(Tuning::from_json(&json!({"engine": {"torqe_scale": 2}})).is_err());
        assert!(Tuning::from_json(&json!({"tyres": {"compound": "glue"}})).unwrap().check().is_err());
        assert_eq!(p.needs_rebuild(), vec!["vars"]);
    }

    #[test]
    fn colours_round_trip() {
        for h in ["#1a4fd6", "#000000", "#ffffff", "#7b7d7f"] {
            assert_eq!(linear_hex(hex_linear(h).unwrap()), h);
        }
        assert!(paint_preset("Bayside Blue").is_some());
    }

    fn node(id: &str, p: DVec3, wheel: Option<usize>) -> NodeDef {
        NodeDef { id: id.into(), pos: p, mass: 10.0, friction: 1.0, sliding_friction: 0.8, collision: true, self_collision: false, static_collision: true, groups: vec![], tire: false, wheel }
    }

    #[test]
    fn damage_zones_follow_node_positions() {
        let b = Bounds { min: DVec3::new(-0.9, -2.2, 0.2), max: DVec3::new(0.9, 2.2, 1.4) };
        // BeamNG space: +x left, +y back, +z up
        assert_eq!(zone_of(DVec3::new(0.0, -2.1, 0.6), &b), "front");
        assert_eq!(zone_of(DVec3::new(0.3, 2.1, 0.9), &b), "rear");
        assert_eq!(zone_of(DVec3::new(0.85, 0.0, 0.7), &b), "left");
        assert_eq!(zone_of(DVec3::new(-0.85, 0.3, 0.7), &b), "right");
        assert_eq!(zone_of(DVec3::new(0.2, 0.0, 1.38), &b), "roof");
        assert_eq!(zone_of(DVec3::new(0.5, 0.2, 0.22), &b), "underbody");
        // a layout of a box gives every zone some beams
        let mut d = VehicleDef::default();
        let mut k = 0;
        for x in [-0.9, 0.0, 0.9] {
            for y in [-2.2, -1.1, 0.0, 1.1, 2.2] {
                for z in [0.2, 0.8, 1.4] {
                    d.nodes.push(node(&format!("n{k}"), DVec3::new(x, y, z), None));
                    k += 1;
                }
            }
        }
        let n = d.nodes.len();
        for a in 0..n {
            for bb in a + 1..n {
                if d.nodes[a].pos.distance(d.nodes[bb].pos) < 1.2 {
                    d.beams.push(beam(a, bb));
                }
            }
        }
        let l = Layout::of(&d);
        for (zi, z) in ZONES.iter().enumerate() {
            assert!(l.zone.iter().any(|x| *x == Some(zi as u8)), "no beams in zone {z}");
        }
    }

    pub(crate) fn beam(a: usize, b: usize) -> BeamDef {
        BeamDef { a, b, deform: 1e5, strength: 2e5, ..Default::default() }
    }

    #[test]
    fn more_torque_and_shorter_gears_launch_faster() {
        let curve = vec![(1000.0, 200.0), (3000.0, 300.0), (6000.0, 280.0), (7000.0, 240.0)];
        let ratios = [3.5, 2.2, 1.5, 1.1, 0.9];
        let base = launch_estimate(&curve, &ratios, 3.7, 0.32, 1400.0, 7000.0, 800.0, 0.55, 0.7).unwrap();
        let strong: Vec<(f64, f64)> = curve.iter().map(|c| (c.0, c.1 * 1.5)).collect();
        let more = launch_estimate(&strong, &ratios, 3.7, 0.32, 1400.0, 7000.0, 800.0, 0.55, 0.7).unwrap();
        let tall = launch_estimate(&curve, &ratios, 2.5, 0.32, 1400.0, 7000.0, 800.0, 0.55, 0.7).unwrap();
        assert!(base > 3.0 && base < 15.0, "{base}");
        assert!(more < base, "more torque {more} vs {base}");
        assert!(tall > base, "taller final drive {tall} vs {base}");
    }
}
