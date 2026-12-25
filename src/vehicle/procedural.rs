//! The engine's own cars, so a game does not need a BeamNG mod for every car on the road: a sedan, a hatchback,
//! a van and a small bus, made here from a few numbers ([`Spec`]).
//!
//! They are soft bodies like the mods (frame.rs): a cage that crumples at the ends and holds round the people, a
//! bonnet on hinges and a latch, bumpers that tear off, an engine block, wishbones with springs and shock absorbers,
//! a steering rack and air-filled tyres. So they take every simulation level (levels.rs): full soft body for the
//! player's car and for cars in a crash, cheaper levels for the rest, with the dents kept.
//!
//! What is drawn is modelled round that cage: coachwork cut from curved surfaces (sheet.rs, coach.rs), cabin
//! (fitout.rs), wheels (rims.rs). A whole car is drawn from meshes it shares with every other of its kind, simpler
//! ones further off (models.rs). Once it is bent it gets a mesh of its own, bound to its nodes the way BeamNG
//! flexbodies are (skin.rs, flex.rs): it bends where the metal bends, the glass crazes and the lamps go out.

use super::def::*;
use super::flex::Visual;
use crate::treegen::Mesh;
use glam::Vec3;
use serde_json::json;

pub(crate) mod coach;
pub mod debris;
pub mod drivers;
mod citybus;
mod fitout;
mod frame;
pub(crate) mod look;
pub mod models;
pub(crate) mod piece;
pub(crate) mod rims;
pub(crate) mod sheet;
mod skin;
pub(crate) mod standing;
mod vintage;
pub use frame::LAMPS;
/// Entity meshes that lie on the road and are blended over it before the glass (renderer.rs, entity.wgsl fs_on_road).
pub const ON_ROAD: [&str; 2] = ["car:shade", "car:left:Pool"];
use look::Look;
#[cfg(test)]
mod tests;

/// The kinds on offer, for tools and docs.
pub const KINDS: &[&str] = &["sedan", "hatch", "van", "bus", "estate", "suv", "pickup", "classic", "vintage", "delivery", "omnibus"];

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
        "estate" => Spec { length: 4.65, width: 1.8, body_h: 0.74, cabin_h: 0.53, mass: 1420.0, wheelbase: 2.72, track: 1.55, wheel_r: 0.315, torque: 230.0 },
        "suv" => Spec { length: 4.55, width: 1.87, body_h: 0.82, cabin_h: 0.58, mass: 1680.0, wheelbase: 2.68, track: 1.6, wheel_r: 0.36, torque: 300.0 },
        "classic" => Spec { length: 4.45, width: 1.68, body_h: 0.76, cabin_h: 0.60, mass: 1150.0, wheelbase: 2.62, track: 1.40, wheel_r: 0.325, torque: 130.0 },
        "vintage" => Spec { length: 4.10, width: 1.65, body_h: 0.82, cabin_h: 0.72, mass: 1050.0, wheelbase: 2.63, track: 1.42, wheel_r: 0.36, torque: 128.0 },
        "delivery" => Spec { length: 4.10, width: 1.65, body_h: 0.82, cabin_h: 0.86, mass: 1180.0, wheelbase: 2.63, track: 1.42, wheel_r: 0.36, torque: 128.0 },
        "pickup" => Spec { length: 5.4, width: 1.92, body_h: 0.84, cabin_h: 0.66, mass: 2050.0, wheelbase: 3.3, track: 1.64, wheel_r: 0.385, torque: 420.0 },
        "van" => Spec { length: 5.0, width: 1.95, body_h: 1.05, cabin_h: 0.75, mass: 2000.0, wheelbase: 3.1, track: 1.68, wheel_r: 0.33, torque: 320.0 },
        // (a town's small bus: some twenty seats)
        "bus" | "omnibus" => Spec { length: 7.3, width: 2.2, body_h: 1.05, cabin_h: 1.42, mass: 5200.0, wheelbase: 4.35, track: 1.84, wheel_r: 0.37, torque: 640.0 },
        _ => return None,
    })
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

/// The drawn car in `paints[0]`, bound to its nodes, as fine as it gets. Its shape is made once per kind and copied
/// after that. (In the engine cars share meshes while they are whole: [`models`].)
pub fn visual(d: &VehicleDef, paints: &[[f32; 4]]) -> Visual {
    skin::painted(&models::soft_now(&d.config, 0), paints.first().copied().unwrap_or([0.5, 0.5, 0.52, 1.0]))
}

pub use skin::beams;

/// Work out in the background where every kind's lamps shine from and its driver sits: all kinds together take 50 to
/// 150 ms, which used to fall on the frame that drew the first driver or made the first car of a kind.
pub fn warm_up() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        crate::robust::later("car seats", || _ = drivers::hips(0));
        crate::robust::later("car lamps", || KINDS.iter().for_each(|k| _ = beams(k)));
    });
}

fn look(kind: &str) -> (Look, Spec) {
    let s = spec(kind).or_else(|| spec("sedan")).unwrap();
    (Look::of(kind, &s), s)
}

/// From the frame the cars are made in (left, back, up) to the car frame (right, up, back).
fn in_car_frame(mut m: Mesh) -> Mesh {
    for v in &mut m.vertices {
        let p = v.pos;
        let b = |k: u32| ((v.normal >> (8 * k)) & 255) as u8 as i8 as f32 / 127.0;
        v.pos = [-p[0], p[2], p[1]];
        v.normal = crate::treegen::pack_snorm(Vec3::new(-b(0), b(2), b(1)));
    }
    m
}
