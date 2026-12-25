//! The dashboard: gauge readings (speed, rpm, gear, pedals, warning tells) for `vehicle_state`, and the
//! mod's animated props driven from them: the steering wheel turns with the steering, the rev counter and
//! speedometer needles with rpm and speed.
//!
//! BeamNG props say `func` (the electrics value that drives them), `rotation` (degrees per unit), `min`,
//! `max`, `offset` and `multiplier`: angle = rotation * clamp(value * multiplier + offset, min, max). The axis
//! a prop turns about is found from its mesh (flex.rs `thin_axis`: the normal of the wheel's rim or the
//! gauge's face, turned towards the driver), so it does not depend on how the mod oriented the mesh; the
//! sense is clockwise as the driver sees it for a growing value and for steering right.

use super::def::VehicleDef;
use super::flex::{Rig, Visual};
use super::lights::LightState;
use super::sim::Sim;
use serde_json::{json, Value};

/// Steering wheel turn at full lock, degrees each way (BeamNG's `steeringWheelLock`, 450 for most cars).
pub const STEERING_WHEEL_LOCK: f64 = 450.0;

/// Readings the dashboard shows.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Gauges {
    pub speed_kmh: f64,
    pub rpm: f64,
    pub redline_rpm: f64,
    pub gear: String,
    pub throttle: f64,
    pub brake: f64,
    pub clutch: f64,
    /// steering wheel angle, degrees (+ right)
    pub steering_wheel_deg: f64,
    /// share of the tank left, 0..1
    pub fuel: Option<f64>,
    /// turbo or supercharger pressure, psi (null without one)
    pub boost_psi: Option<f64>,
    /// coolant and oil, where the engine has thermals
    pub water_temp_c: Option<f64>,
    pub oil_temp_c: Option<f64>,
    pub tells: Vec<&'static str>,
}

/// "R", "N", "1".., with "A" prefixed when the automatic is choosing (BeamNG shows "D").
pub fn gear_label(gear: i32) -> String {
    match gear {
        g if g < 0 => "R".into(),
        0 => "N".into(),
        g => g.to_string(),
    }
}

pub fn gauges(s: &Sim, lights: &LightState, redline: f64, abs_on: bool) -> Gauges {
    let a = &s.drivetrain.applied;
    // the speedometer reads the wheels the mod marks (speedo), else all of them
    let speedo: Vec<&super::sim::Wheel> = s.wheels.iter().filter(|w| w.def.speedo).collect();
    let ws = if speedo.is_empty() { s.wheels.iter().collect::<Vec<_>>() } else { speedo };
    let v = if ws.is_empty() { s.speed() } else { ws.iter().map(|w| w.omega * w.def.radius).sum::<f64>() / ws.len() as f64 };
    let mut tells = vec![];
    if lights.blink_on() && (lights.indicator < 0 || lights.hazards) {
        tells.push("signal_L");
    }
    if lights.blink_on() && (lights.indicator > 0 || lights.hazards) {
        tells.push("signal_R");
    }
    if lights.headlights == super::lights::Headlights::High {
        tells.push("highbeam");
    }
    if lights.headlights != super::lights::Headlights::Off {
        tells.push("lowbeam");
    }
    if a.handbrake > 0.1 {
        tells.push("parkingbrake");
    }
    if abs_on && s.wheels.iter().any(|w| w.abs_cut > 0.05) {
        tells.push("abs");
    }
    if a.tcs {
        tells.push("tcs");
    }
    if s.wheels.iter().any(|w| w.punctured) {
        tells.push("tyre");
    }
    if s.aids.esc_active {
        tells.push("esc");
    }
    let en = s.drivetrain.engine.as_ref();
    if let Some(e) = en {
        let t = &e.thermal;
        if !e.running {
            tells.push(if e.damage.seized { "engine_failed" } else { "stalled" });
        }
        if t.on && (t.coolant > 112.0 || t.coolant_left < t.coolant_volume * 0.5) {
            tells.push("temp");
        }
        if t.oil_left < t.oil_volume * 0.5 || !e.running {
            tells.push("oil");
        }
        if e.fuel < e.fuel_capacity * 0.1 {
            tells.push("lowfuel");
        }
    }
    let r1 = |x: f64| (x * 10.0).round() / 10.0;
    let engine_hurt = en.is_some_and(|e| e.damage.head_gasket_blown || e.damage.piston_rings_damaged || e.damage.knocks > 0.3 || e.turbo.as_ref().is_some_and(|t| t.broken));
    if engine_hurt || s.wheels.iter().any(|w| w.broken_axle) || s.damage.groups.iter().any(|g| g.contains("engine") || g.contains("radiator")) {
        tells.push("checkengine");
    }
    Gauges {
        speed_kmh: (v.abs() * 3.6 * 10.0).round() / 10.0,
        rpm: a.rpm.round(),
        redline_rpm: redline,
        gear: gear_label(a.gear),
        throttle: (a.throttle * 100.0).round() / 100.0,
        brake: (a.brake * 100.0).round() / 100.0,
        clutch: (a.clutch * 100.0).round() / 100.0,
        steering_wheel_deg: (s.steer_now * STEERING_WHEEL_LOCK).round(),
        fuel: en.map(|e| (e.fuel / e.fuel_capacity * 1000.0).round() / 1000.0),
        boost_psi: en.filter(|e| e.turbo.is_some() || e.sc.is_some()).map(|e| r1(e.boost_psi())),
        water_temp_c: en.filter(|e| e.thermal.on).map(|e| r1(e.thermal.coolant)),
        oil_temp_c: en.filter(|e| e.thermal.on).map(|e| r1(e.thermal.oil)),
        tells,
    }
}

/// The value BeamNG's electrics would give a prop function.
pub fn electric(func: &str, g: &Gauges) -> Option<f64> {
    Some(match func {
        "steering" => g.steering_wheel_deg,
        "rpm" | "rpmTacho" | "rpmtacho" | "tacho" => g.rpm,
        // m/s, as BeamNG's wheelspeed
        "wheelspeed" | "airspeed" | "speedo" => g.speed_kmh / 3.6,
        "throttle" => g.throttle,
        "brake" => g.brake,
        "clutch" => g.clutch,
        "turboBoost" | "boost" => g.boost_psi?,
        "fuel" => g.fuel?,
        "watertemp" => g.water_temp_c?,
        "oiltemp" => g.oil_temp_c?,
        _ => return None,
    })
}

/// Turn the animated props to the gauges. Returns how many moved.
pub fn animate(vis: &mut Visual, d: &VehicleDef, g: &Gauges) -> usize {
    let mut n = 0;
    for ch in vis.chunks.iter_mut() {
        let Some(r) = ch.rig.as_mut().filter(|r| r.func != "wheel") else { continue };
        let Some(v) = electric(&r.func, g) else { continue };
        let deg = match d.props.get(r.prop) {
            Some(p) => {
                let (lo, hi) = (p.min.min(p.max), p.max.max(p.min));
                (v * p.multiplier + p.offset).clamp(lo, hi) * p.rotation.length().max(1e-9)
            }
            // (the built-in cars' own steering wheel takes the angle as it is)
            None if r.prop == Rig::OWN => v,
            None => continue,
        };
        // clockwise as the driver sees it: negative about an axis pointing at the driver
        let a = (-deg).to_radians() as f32;
        if (a - r.angle).abs() > 1e-4 {
            r.angle = a;
            n += 1;
        }
    }
    n
}

/// The props the dashboard drives, for `vehicle_info`/`vehicle_state`.
pub fn rigs(vis: &Visual) -> Value {
    json!(vis.chunks.iter().filter_map(|c| c.rig.as_ref().filter(|r| r.func != "wheel").map(|r| json!({"mesh": c.name, "func": r.func, "angle_deg": (r.angle.to_degrees() * 10.0).round() / 10.0}))).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gauge_values_feed_props() {
        let g = Gauges { rpm: 3000.0, speed_kmh: 72.0, steering_wheel_deg: 90.0, ..Default::default() };
        assert_eq!(electric("rpm", &g), Some(3000.0));
        assert_eq!(electric("wheelspeed", &g), Some(20.0));
        assert_eq!(electric("steering", &g), Some(90.0));
        assert_eq!(electric("unknown", &g), None);
        assert_eq!(gear_label(-1), "R");
        assert_eq!(gear_label(0), "N");
        assert_eq!(gear_label(3), "3");
    }

    #[test]
    fn thin_axis_finds_a_disc_normal() {
        // a ring in the x-z plane: normal along y
        let pts: Vec<glam::Vec3> = (0..64).map(|i| { let a = i as f32 / 64.0 * std::f32::consts::TAU; glam::Vec3::new(a.cos() * 0.19, 0.01 * (i % 2) as f32, a.sin() * 0.19) }).collect();
        let (c, ax) = super::super::flex::thin_axis(&pts);
        assert!(c.length() < 0.02);
        assert!(ax.y.abs() > 0.99, "{ax:?}");
    }
}
