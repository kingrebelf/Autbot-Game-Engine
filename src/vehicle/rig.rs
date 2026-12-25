//! A virtual test rig: what a car's suspension and steering do, measured on its own soft body, so the rigid
//! level (and the stability control) drives like the car and not like a made-up average.
//!
//! The body is clamped, gravity off, and each axle is pushed as the ground would push it: a static load, a step
//! (spring rate from where it settles, damping from how long that takes), a roll (anti-roll bars), no load and
//! four times the load (travel), and the steering from lock to lock (the angle each wheel turns).
//!
//! A run takes a few thousand solver steps, so [`start`] does it once per model and configuration on a thread of
//! its own; until it is done (and for cars without a soft body) callers keep their defaults.

use super::def::VehicleDef;
use super::sim::{PhysicsCfg, Sim};
use glam::DVec3;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct WheelRig {
    /// load it was measured at, N
    pub load: f64,
    /// spring rate at the wheel, N/m, both sides moving together (tyre not included)
    pub spring: f64,
    /// extra rate when the two sides of the axle move against each other
    pub roll: f64,
    /// N s/m at the wheel, near ride height
    pub damp: f64,
    /// travel from the loaded position to the stops, m
    pub bump: f64,
    pub droop: f64,
    /// how far it turns at full steering left and right, radians (positive: to the right)
    pub steer: [f64; 2],
    /// tyre's vertical rate, N/m (from its size and pressure)
    pub tyre: f64,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Rig {
    pub wheels: Vec<WheelRig>,
    /// road-wheel angle at full lock (mean of the steered wheels), radians
    pub lock: f64,
}

type Slot = Option<Arc<Rig>>;
static CACHE: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Default::default);

fn key(d: &VehicleDef) -> String {
    // (the tuning variables change springs and lock)
    let k: f64 = d.beams.iter().map(|b| b.spring + b.damp * 3.0 + b.precompression * 1.0e5 + b.precompression_range * 1.0e6).filter(|x| x.is_finite() && x.abs() < 1.0e20).sum();
    let h: f64 = d.hydros.iter().map(|h| h.factor.abs()).sum();
    format!("{}/{}/{}/{}/{k:.3}/{h:.4}", d.model, d.config, d.nodes.len(), d.beams.len())
}

/// Start measuring a vehicle unless that has been done; the key to ask [`get`] with (empty: nothing to measure).
pub fn start(d: &VehicleDef) -> String {
    if d.wheels.is_empty() || d.beams.is_empty() || d.wheels.iter().all(|w| w.hub_nodes.is_empty()) || d.ref_nodes.contains(&None) {
        return String::new();
    }
    let k = key(d);
    // (tests measure in the open: a thread finishing at its own time would make them differ from run to run)
    if cfg!(test) {
        return k;
    }
    let Ok(mut c) = CACHE.lock() else { return k };
    if c.contains_key(&k) {
        return k;
    }
    c.insert(k.clone(), None);
    drop(c);
    let (d, key) = (d.clone(), k.clone());
    let _ = std::thread::Builder::new().name("suspension rig".into()).spawn(move || {
        crate::robust::step_back();
        if let Some(r) = std::panic::catch_unwind(|| measure(&d)).ok().flatten() {
            if let Ok(mut c) = CACHE.lock() {
                c.insert(key, Some(Arc::new(r)));
            }
        }
    });
    k
}

pub fn get(key: &str) -> Option<Arc<Rig>> {
    if key.is_empty() { None } else { CACHE.lock().ok()?.get(key).cloned().flatten() }
}

/// Run the rig (about 2.5 s of simulated time).
pub fn measure(d: &VehicleDef) -> Option<Rig> {
    let mut cfg = PhysicsCfg::profile("durable")?;
    cfg.aero = 0.0;
    cfg.steering_assist = false;
    cfg.abs = false;
    let h = 1.0 / cfg.rate;
    let mut s = Sim::new(d, DVec3::ZERO, 0.0, &cfg);
    let nw = d.wheels.len();
    let g = 9.81;
    s.gravity = 0.0;
    let up = DVec3::Y;
    // clamp the body: everything well away from the wheels
    let centre: Vec<DVec3> = d.wheels.iter().map(|w| (s.x[w.node1] + s.x[w.node2]) * 0.5).collect();
    let mut clamped = 0;
    for i in 0..s.x.len() {
        let near = d.wheels.iter().zip(&centre).any(|(w, c)| (s.x[i] - *c).length() < (w.radius * 2.4).clamp(0.6, 1.6));
        if d.nodes[i].wheel.is_none() && !near || d.ref_nodes.contains(&Some(i)) {
            s.inv_m[i] = 0.0;
            clamped += 1;
        }
    }
    if clamped < 4 {
        return None;
    }
    // the wheels' own nodes only add slow-to-settle mass: they stay, but nothing drives or holds them
    s.controls.handbrake = 0.0;
    // static load: least-norm shares for the car's mass at its centre
    let mass = d.mass();
    let com = s.x.iter().zip(&s.m).map(|(x, m)| *x * *m).sum::<DVec3>() / mass;
    let mut aat = glam::DMat3::ZERO;
    for c in &centre {
        let r = DVec3::new(1.0, c.z - com.z, c.x - com.x);
        aat += glam::DMat3::from_cols(r * r.x, r * r.y, r * r.z);
    }
    let load: Vec<f64> = if nw >= 3 && aat.determinant().abs() > 1e-6 {
        let lam = aat.inverse() * DVec3::new(mass * g, 0.0, 0.0);
        centre.iter().map(|c| DVec3::new(1.0, c.z - com.z, c.x - com.x).dot(lam).max(mass * g * 0.03)).collect()
    } else {
        vec![mass * g / nw as f64; nw]
    };
    let height = |s: &Sim, w: usize| ((s.x[d.wheels[w].node1] + s.x[d.wheels[w].node2]) * 0.5).dot(up);
    s.extra_force = vec![DVec3::ZERO; s.x.len()];
    // `run` pushes every axle with its force for `t` seconds; returns heights at the end and the integral of
    // (final - height) for the damping
    let run = |s: &mut Sim, force: &dyn Fn(usize) -> f64, t: f64, mut each: Option<&mut Vec<Vec<f64>>>| {
        for (w, wd) in d.wheels.iter().enumerate() {
            let f = up * (force(w) * 0.5);
            s.extra_force[wd.node1] = f;
            s.extra_force[wd.node2] = f;
        }
        for k in 0..(t / h) as usize {
            s.step(h, &cfg);
            if k % 4 == 0 {
                if let Some(e) = each.as_deref_mut() {
                    (0..nw).for_each(|w| e[w].push(height(s, w)));
                }
            }
        }
        (0..nw).map(|w| height(s, w)).collect::<Vec<f64>>()
    };
    let h0 = run(&mut s, &|w| load[w], 0.7, None);
    let mut trace = vec![vec![]; nw];
    let h1 = run(&mut s, &|w| load[w] * 1.25, 0.5, Some(&mut trace));
    run(&mut s, &|w| load[w], 0.3, None);
    let side = |w: usize| if d.wheels[w].right { 1.0 } else { -1.0 };
    let hr = run(&mut s, &|w| load[w] * (1.0 + 0.25 * side(w)), 0.5, None);
    let hl = run(&mut s, &|w| load[w] * (1.0 - 0.25 * side(w)), 0.5, None);
    let droop = run(&mut s, &|_| 0.0, 0.5, None);
    let bump = run(&mut s, &|w| load[w] * 4.0, 0.4, None);
    // steering, with the wheels at ride height
    run(&mut s, &|w| load[w], 0.4, None);
    let turn = |s: &Sim, w: usize| {
        let a = s.x[d.wheels[w].node2] - s.x[d.wheels[w].node1];
        // the axle as a heading: angle about the vertical
        a.x.atan2(-a.z)
    };
    let mut steer = vec![[0.0; 2]; nw];
    let straight: Vec<f64> = (0..nw).map(|w| turn(&s, w)).collect();
    for (k, dir) in [(0, -1.0), (1, 1.0)] {
        s.controls.steer = dir;
        for _ in 0..70 {
            s.advance(1.0 / 60.0, &cfg);
        }
        for w in 0..nw {
            let mut a = turn(&s, w) - straight[w];
            while a > std::f64::consts::PI {
                a -= std::f64::consts::TAU;
            }
            while a < -std::f64::consts::PI {
                a += std::f64::consts::TAU;
            }
            steer[w][k] = a;
        }
    }
    let mut out = Rig::default();
    for w in 0..nw {
        let dx = (h1[w] - h0[w]).abs().max(1e-5);
        let spring = (load[w] * 0.25 / dx).clamp(3.0e3, 2.0e6);
        // the integral of what is still to go, over the way: c / k of a damped spring
        let dt = h * 4.0;
        let lag: f64 = trace[w].iter().map(|y| (h1[w] - y) * (h1[w] - h0[w]).signum()).sum::<f64>() * dt / dx;
        let anti = {
            let x = (hr[w] - hl[w]).abs().max(1e-5);
            (load[w] * 0.5 / x - spring).clamp(0.0, 1.0e6)
        };
        let wd = &d.wheels[w];
        out.wheels.push(WheelRig {
            load: load[w],
            spring,
            roll: anti,
            damp: (lag * spring).clamp(0.0, spring * 0.5),
            bump: (bump[w] - h0[w]).max(0.01),
            droop: (h0[w] - droop[w]).max(0.0),
            steer: steer[w],
            // an air spring: pressure on a patch that grows as the tyre sinks, plus the carcass
            tyre: wd.pressure_psi * 6894.757 * (2.0 * wd.radius).sqrt() * wd.width * 4.2 + 3.0e4,
        });
    }
    if out.wheels.iter().any(|w| !w.spring.is_finite() || !w.damp.is_finite() || !w.steer[0].is_finite() || !w.steer[1].is_finite()) {
        return None;
    }
    let st: Vec<f64> = out.wheels.iter().flat_map(|w| w.steer).map(f64::abs).filter(|a| *a > 0.1).collect();
    out.lock = if st.is_empty() { 0.0 } else { st.iter().sum::<f64>() / st.len() as f64 };
    Some(out)
}
