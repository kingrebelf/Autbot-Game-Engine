//! Forces a tuning adds on top of the soft-body simulation, worked out once a frame and held for its steps
//! (`Sim::extra_force`): body drag (Cd and frontal area), downforce on each axle, and the optional boat and
//! aircraft profiles. Forces through the centre of mass are shared by node mass (they push without turning);
//! moments are spread as a rigid body's angular acceleration would need them.

use super::sim::Sim;
use super::tuning::{AircraftProfile, Tuning, WaterProfile};
use glam::DVec3;

/// Aircraft controls (`vehicle_control {pitch, roll, yaw}`), -1..1.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FlightControls {
    pub pitch: f64,
    pub roll: f64,
    pub yaw: f64,
}

/// What the profiles did this frame, for `vehicle_state`.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Report {
    pub drag_n: f64,
    pub downforce_n: f64,
    pub buoyancy_n: f64,
    pub thrust_n: f64,
    pub lift_n: f64,
    pub angle_of_attack_deg: f64,
    pub submerged: f64,
}

fn push_through_com(sim: &Sim, out: &mut [DVec3], f: DVec3, filter: impl Fn(usize) -> bool) {
    let total: f64 = (0..sim.m.len()).filter(|&i| filter(i)).map(|i| sim.m[i]).sum();
    if total <= 0.0 {
        return;
    }
    for i in (0..sim.m.len()).filter(|&i| filter(i)) {
        out[i] += f * (sim.m[i] / total);
    }
}

/// A moment `tau` (N m) as node forces: each node pushed as the body's angular acceleration about the axis
/// through the centre of mass needs.
fn push_moment(sim: &Sim, out: &mut [DVec3], tau: DVec3) {
    let t = tau.length();
    if t < 1e-9 {
        return;
    }
    let a = tau / t;
    let mut inertia = 0.0;
    for i in 0..sim.x.len() {
        let r = sim.x[i] - sim.com;
        inertia += sim.m[i] * a.cross(r).length_squared();
    }
    if inertia <= 1e-9 {
        return;
    }
    let alpha = t / inertia;
    for i in 0..sim.x.len() {
        let r = sim.x[i] - sim.com;
        out[i] += a.cross(r) * (sim.m[i] * alpha);
    }
}

/// Work out the extra forces for this frame. `overlay` is the vehicle's own tuning (what it changed), `eff`
/// the effective one. Returns what was applied.
pub fn apply(sim: &mut Sim, overlay: &Tuning, eff: &Tuning, fc: &FlightControls) -> Report {
    let mut rep = Report::default();
    let parametric = overlay.aero.as_ref().is_some_and(|a| a.drag_coefficient.is_some() || a.frontal_area.is_some());
    let aero = eff.aero.clone().unwrap_or_default();
    let (df, dr) = (aero.downforce_front.unwrap_or(0.0), aero.downforce_rear.unwrap_or(0.0));
    if !parametric && df == 0.0 && dr == 0.0 && overlay.water.is_none() && overlay.aircraft.is_none() {
        sim.extra_force.clear();
        return rep;
    }
    let n = sim.x.len();
    let mut out = vec![DVec3::ZERO; n];
    let (fwd, up, left) = sim.axes();
    let v = sim.com_v;
    let speed = v.length();
    let rho = sim.air_density;
    if parametric && speed > 0.1 {
        let cda = aero.drag_coefficient.unwrap_or(0.33) * aero.frontal_area.unwrap_or(2.0);
        let f = -v * (0.5 * rho * cda * speed);
        rep.drag_n = f.length();
        push_through_com(sim, &mut out, f, |_| true);
    }
    if df != 0.0 || dr != 0.0 {
        // newtons at 100 km/h, with the square of the forward speed, on the nodes ahead of and behind the
        // centre of mass
        let k = (v.dot(fwd) / (100.0 / 3.6)).powi(2) * rho / 1.225;
        let com = sim.com;
        let ahead: Vec<bool> = (0..n).map(|i| (sim.x[i] - com).dot(fwd) > 0.0).collect();
        push_through_com(sim, &mut out, -up * df * k, |i| ahead[i]);
        push_through_com(sim, &mut out, -up * dr * k, |i| !ahead[i]);
        rep.downforce_n = (df + dr) * k;
    }
    if let Some(w) = &overlay.water {
        water(sim, &mut out, eff.water.as_ref().unwrap_or(w), fwd, left, up, &mut rep);
    }
    if let Some(a) = &overlay.aircraft {
        air(sim, &mut out, eff.aircraft.as_ref().unwrap_or(a), fc, fwd, left, up, &mut rep);
    }
    sim.extra_force = out;
    rep
}

fn water(sim: &Sim, out: &mut [DVec3], w: &WaterProfile, fwd: DVec3, left: DVec3, up: DVec3, rep: &mut Report) {
    let Some(sea) = sim.ground.sea else { return };
    let g = sim.gravity;
    let mut sub_mass = 0.0;
    for i in 0..sim.x.len() {
        let depth = sea - sim.x[i].y;
        if depth > 0.0 {
            let frac = (depth / 0.5).min(1.0);
            let f = DVec3::Y * (w.buoyancy * sim.m[i] * g * frac);
            out[i] += f;
            rep.buoyancy_n += f.y;
            sub_mass += sim.m[i] * frac;
        }
    }
    let sub = (sub_mass / sim.mass.max(1.0)).min(1.0);
    rep.submerged = (sub * 100.0).round() / 100.0;
    if sub <= 0.01 {
        return;
    }
    let v = sim.com_v;
    let (vf, vl) = (v.dot(fwd), v.dot(left));
    let drag = -fwd * (w.hull_drag * vf * vf.abs() * sub) - left * (w.lateral_drag * vl * vl.abs() * sub);
    let c = &sim.controls;
    let thrust = (c.throttle - c.brake * 0.5) * w.propeller_thrust * sub;
    rep.thrust_n = thrust;
    push_through_com(sim, out, drag + fwd * thrust, |_| true);
    // rudder: a turning moment with speed through the water (steer right = clockwise from above)
    let turn = -up * (sim.steer_now * w.rudder * vf * sub);
    push_moment(sim, out, turn);
}

#[allow(clippy::too_many_arguments)]
fn air(sim: &Sim, out: &mut [DVec3], a: &AircraftProfile, fc: &FlightControls, fwd: DVec3, left: DVec3, up: DVec3, rep: &mut Report) {
    let rho = sim.air_density;
    let v = sim.com_v;
    let speed = v.length();
    let c = &sim.controls;
    let thrust = c.throttle * a.thrust;
    rep.thrust_n = thrust;
    let mut f = fwd * thrust;
    if speed > 1.0 {
        let vd = v / speed;
        // angle of attack in the plane of the wings (forward, up)
        let aoa = (-vd.dot(up)).atan2(vd.dot(fwd).max(1e-3));
        let cl = (a.cl0 + a.lift_slope * aoa).clamp(-a.cl_max, a.cl_max);
        let q = 0.5 * rho * speed * speed;
        let lift_dir = vd.cross(left).normalize_or(up);
        let lift_dir = if lift_dir.dot(up) < 0.0 { -lift_dir } else { lift_dir };
        let lift = lift_dir * (q * a.wing_area * cl);
        let drag = -vd * (q * a.wing_area * (a.cd0 + a.induced * cl * cl));
        rep.lift_n = lift.length();
        rep.drag_n = drag.length();
        rep.angle_of_attack_deg = (aoa.to_degrees() * 10.0).round() / 10.0;
        f += lift + drag;
        // control surfaces: moments grow with dynamic pressure, full authority at 50 m/s; steering adds yaw
        let k = (speed / 50.0).powi(2);
        let tau = left * (-fc.pitch * a.pitch_authority * k) + fwd * (fc.roll * a.roll_authority * k) - up * ((fc.yaw + sim.controls.steer * 0.3) * a.yaw_authority * k);
        push_moment(sim, out, tau);
        // weathervane: damp spin so it flies where it points
        let _ = c;
    }
    push_through_com(sim, out, f, |_| true);
}
