//! The engine's own cars, so a game does not need a BeamNG mod for every car on the road: a sedan, a hatchback,
//! a van and a small bus, made here from a few numbers ([`Spec`]).
//!
//! They are soft bodies like the mods (frame.rs): a cage that crumples at the ends and holds round the people, a
//! bonnet on hinges and a latch, bumpers that tear off, an engine block, wishbones with springs and shock absorbers,
//! a steering rack and air-filled tyres. So they take every simulation level (levels.rs): full soft body for the
//! player's car and for cars in a crash, cheaper levels for the rest, with the dents kept.
//!
//! What is drawn (skin.rs) is modelled round that cage and bound to its nodes the way BeamNG flexbodies are
//! (flex.rs): it bends where the metal bends, the glass crazes and the lamps go out.

use super::def::*;
use super::flex::Visual;
use crate::treegen::Mesh;
use glam::Vec3;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

mod frame;
mod skin;
pub use frame::LAMPS;
#[cfg(test)]
mod tests;

/// The kinds on offer, for tools and docs.
pub const KINDS: &[&str] = &["sedan", "hatch", "van", "bus"];

#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub length: f64,
    pub width: f64,
    /// body box height (the cabin sits on it)
    pub body_h: f64,
    pub cabin_h: f64,
    pub mass: f64,
    pub wheelbase: f64,
    pub track: f64,
    pub wheel_r: f64,
    /// engine peak torque, N m
    pub torque: f64,
}

pub fn spec(kind: &str) -> Option<Spec> {
    Some(match kind {
        "sedan" | "" | "car" => Spec { length: 4.5, width: 1.8, body_h: 0.75, cabin_h: 0.5, mass: 1300.0, wheelbase: 2.7, track: 1.55, wheel_r: 0.31, torque: 220.0 },
        "hatch" => Spec { length: 3.9, width: 1.72, body_h: 0.72, cabin_h: 0.55, mass: 1050.0, wheelbase: 2.45, track: 1.48, wheel_r: 0.29, torque: 160.0 },
        "van" => Spec { length: 5.0, width: 1.95, body_h: 1.05, cabin_h: 0.75, mass: 2000.0, wheelbase: 3.1, track: 1.68, wheel_r: 0.33, torque: 320.0 },
        // (a town's small bus: some twenty seats)
        "bus" => Spec { length: 7.3, width: 2.1, body_h: 1.05, cabin_h: 1.32, mass: 5200.0, wheelbase: 4.35, track: 1.78, wheel_r: 0.37, torque: 640.0 },
        _ => return None,
    })
}

/// The car's shape in numbers, in BeamNG's vehicle frame (+X left, +Y back, +Z up, ground at 0): what the frame and
/// the skin are both built to.
#[derive(Clone, Copy, Debug)]
struct Look {
    hl: f64,
    hw: f64,
    /// how square the outline is seen from above: (along, across)
    corner: (f64, f64),
    /// underside, bonnet's leading edge, the waistline under the windows, the tail's top edge, the roof
    floor: f64,
    nose: f64,
    belt: f64,
    deck: f64,
    top: f64,
    /// foot of the windscreen, end of the cabin's cage, foot of the rear window
    cowl: f64,
    back: f64,
    tail: f64,
    /// the roof's front and rear edge, and how much narrower it is than the waist (each side)
    roof_f: f64,
    roof_r: f64,
    tumble: f64,
    axle_f: f64,
    axle_r: f64,
    /// the bonnet's half width as a share of the car's
    hood_edge: f64,
    tyre: f64,
}

impl Look {
    fn of(kind: &str, s: &Spec) -> Look {
        let floor = s.wheel_r * 0.75;
        let belt = floor + s.body_h;
        let l = Look {
            hl: s.length * 0.5,
            hw: s.width * 0.5,
            corner: (10.0, 3.0),
            floor,
            nose: belt - 0.24,
            belt,
            deck: belt + 0.02,
            top: belt + s.cabin_h,
            cowl: -0.78,
            back: 1.12,
            tail: 1.62,
            roof_f: 0.0,
            roof_r: 0.92,
            tumble: 0.17,
            axle_f: -s.wheelbase * 0.5,
            axle_r: s.wheelbase * 0.5,
            hood_edge: 0.84,
            tyre: 0.205,
        };
        match kind {
            "hatch" => Look { corner: (14.0, 3.2), nose: belt - 0.2, cowl: -0.76, back: 1.25, tail: 1.8, roof_f: -0.08, roof_r: 1.42, tumble: 0.15, tyre: 0.185, ..l },
            "van" => Look { corner: (16.0, 4.0), nose: belt - 0.3, cowl: -1.62, back: 1.8, tail: 2.32, roof_f: -0.92, roof_r: 2.24, tumble: 0.14, hood_edge: 0.82, tyre: 0.215, ..l },
            "bus" => Look { corner: (22.0, 5.0), nose: belt - 0.26, cowl: -2.72, back: 2.9, tail: 3.5, roof_f: -1.95, roof_r: 3.44, tumble: 0.13, hood_edge: 0.82, tyre: 0.235, ..l },
            _ => l,
        }
    }
    /// Half the car's width at `y`, seen from above.
    fn half_width(&self, y: f64) -> f64 {
        self.hw * (1.0 - (y / self.hl).abs().min(1.0).powf(self.corner.0)).max(0.0).powf(1.0 / self.corner.1)
    }
    /// Where the front (`end` -1) or rear (1) face is, `x` from the middle.
    fn end_y(&self, x: f64, end: f64) -> f64 {
        end * self.hl * (1.0 - (x / self.hw).abs().min(1.0).powf(self.corner.1)).max(0.0).powf(1.0 / self.corner.0)
    }
    /// Height of the body's shoulder: the bonnet's edge, the waistline, the boot.
    fn shoulder(&self, y: f64) -> f64 {
        if y < self.cowl {
            let t = ((y + self.hl) / (self.cowl + self.hl)).clamp(0.0, 1.0);
            self.nose + (self.belt - self.nose) * (t * std::f64::consts::FRAC_PI_2).sin().powf(0.85)
        } else {
            let t = ((y - self.cowl) / (self.hl - self.cowl)).clamp(0.0, 1.0);
            self.belt + (self.deck - self.belt) * t + 0.02 * (t * std::f64::consts::PI).sin()
        }
    }
}

/// A built-in car of a kind (one of [`KINDS`]), in BeamNG's vehicle frame (+X left, +Y back, +Z up, the
/// ground at z = 0 under the wheels).
pub fn def(kind: &str) -> Option<VehicleDef> {
    let s = spec(kind)?;
    let kind = if kind.is_empty() || kind == "car" { "sedan" } else { kind };
    let mut d = frame::build(kind, &s);
    let t = s.torque;
    let dev = |kind: &str, name: &str, input: &str, idx: i64, data: serde_json::Value| DeviceDef { kind: kind.into(), name: name.into(), input: input.into(), input_index: idx, data };
    d.devices = vec![
        dev("combustionEngine", "mainEngine", "dummy", 0, json!({"torque": [[0, 0], [1000, t * 0.7], [3000, t * 0.95], [4500, t], [6000, t * 0.85], [6500, t * 0.75]], "idleRPM": 800, "maxRPM": 6500, "inertia": 0.15})),
        dev("manualGearbox", "gearbox", "mainEngine", 1, json!({"gearRatios": [-3.4, 0, 3.5, 2.1, 1.45, 1.1, 0.88]})),
        dev("differential", "differential_R", "gearbox", 1, json!({"gearRatio": 3.9, "diffType": "open"})),
        dev("shaft", "wheelaxleRL", "differential_R", 1, json!({"connectedWheel": "RL"})),
        dev("shaft", "wheelaxleRR", "differential_R", 2, json!({"connectedWheel": "RR"})),
    ];
    d.camera = json!({"distance": s.length * 1.2, "offset": {"z": s.body_h + s.cabin_h - 0.4}});
    d.info = json!({"Name": d.name, "procedural": true});
    Some(d)
}

const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

/// The drawn car in `paints[0]`. Its shape is made once per kind and copied after that.
pub fn visual(d: &VehicleDef, paints: &[[f32; 4]]) -> Visual {
    static MADE: OnceLock<Mutex<HashMap<String, Arc<Visual>>>> = OnceLock::new();
    let made = MADE.get_or_init(Default::default);
    let have = made.lock().unwrap_or_else(|p| p.into_inner()).get(&d.config).cloned();
    let one = have.unwrap_or_else(|| {
        let v = Arc::new(skin::near(d, &look(&d.config)));
        made.lock().unwrap_or_else(|p| p.into_inner()).insert(d.config.clone(), v.clone());
        v
    });
    skin::painted(&one, paints.first().copied().unwrap_or([0.5, 0.5, 0.52, 1.0]))
}

fn look(kind: &str) -> Look {
    Look::of(kind, &spec(kind).or_else(|| spec("sedan")).unwrap())
}

/// The car as one simple mesh for distant traffic (traffic/world.rs draws one instance per car), in the car frame
/// (right, up, back; the ground under its middle at the origin). The paint is white with alpha 1, so the
/// instance's colour paints it; glass, tyres and lamps keep their colours.
pub fn far_mesh(kind: &str) -> Option<Mesh> {
    let s = spec(kind)?;
    Some(in_car_frame(skin::far(&Look::of(kind, &s), &s)))
}

/// The same for a car without a body of its own that stands close by: the whole model, undamaged.
pub fn near_mesh(kind: &str) -> Option<Mesh> {
    Some(in_car_frame(visual(&def(kind)?, &[WHITE]).mesh))
}

fn in_car_frame(mut m: Mesh) -> Mesh {
    for v in &mut m.vertices {
        let p = v.pos;
        let b = |k: u32| ((v.normal >> (8 * k)) & 255) as u8 as i8 as f32 / 127.0;
        v.pos = [-p[0], p[2], p[1]];
        v.normal = crate::treegen::pack_snorm(Vec3::new(-b(0), b(2), b(1)));
    }
    m
}
