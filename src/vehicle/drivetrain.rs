//! The powertrain the jbeam describes: an engine (torque curve, inertia, friction, engine braking), a clutch,
//! a gearbox, and a tree of shafts, differentials and transfer cases down to the wheels. Each step the wheels'
//! speeds come up the tree, the engine's torque goes down it, and every differential splits it by its type
//! (open, limited slip, viscous, locked).
//!
//! Driving aids follow BeamNG's arcade mode when the game asks for them: an automatic gearbox, the brake pedal
//! selects reverse at a standstill, traction control.

use super::def::*;
use super::jbeam::num;
use super::sim::{Controls, PhysicsCfg, Wheel};

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Engine,
    Gearbox,
    Differential,
    Split,
    Shaft,
}

#[derive(Clone, Debug)]
struct Dev {
    kind: Kind,
    name: String,
    children: Vec<(usize, i64)>,
    ratio: f64,
    diff: String,
    preload: f64,
    lock: f64,
    viscous: f64,
    split: f64,
    wheel: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Applied {
    pub throttle: f64,
    pub brake: f64,
    pub handbrake: f64,
    pub clutch: f64,
    pub gear: i32,
    pub rpm: f64,
    pub engine_torque: f64,
    pub tcs: bool,
}

pub struct Drivetrain {
    devs: Vec<Dev>,
    engine: Option<usize>,
    gearbox: Option<usize>,
    curve: Vec<(f64, f64)>,
    pub idle_rpm: f64,
    pub max_rpm: f64,
    inertia: f64,
    friction: f64,
    dyn_friction: f64,
    engine_brake: f64,
    max_torque: f64,
    shift_up_rpm: f64,
    /// engine speed the clutch holds when pulling away at full throttle
    launch_rpm: f64,
    /// engine speed, rad/s
    pub omega: f64,
    /// gear ratios with reverse (negative) and neutral (0), as `gearRatios` lists them
    pub ratios: Vec<f64>,
    neutral: usize,
    pub gear: i32,
    pub applied: Applied,
    engagement: f64,
    shift_timer: f64,
    reverse_hold: f64,
    pub manual_gear: Option<i32>,
    /// automatic downshift engine speed set by a tuning (None: worked out from the upshift point)
    pub shift_down_rpm: Option<f64>,
    h: f64,
    pub driven: Vec<bool>,
    /// wheel speeds and radii (rad/s, m) the last frame saw, for traction control
    wheel_speed: Vec<f64>,
}

const RPM: f64 = 60.0 / std::f64::consts::TAU;

fn val(d: &serde_json::Value, k: &str, def: f64) -> f64 {
    d.get(k).and_then(num).filter(|x| x.is_finite() && *x < 1e30).unwrap_or(def)
}

impl Drivetrain {
    pub fn new(d: &VehicleDef) -> Drivetrain {
        let mut devs: Vec<Dev> = d
            .devices
            .iter()
            .map(|x| {
                let kind = match x.kind.as_str() {
                    "combustionEngine" | "electricMotor" => Kind::Engine,
                    k if k.ends_with("Gearbox") || k == "gearbox" => Kind::Gearbox,
                    "differential" => Kind::Differential,
                    "splitShaft" | "rangeBox" if x.kind == "splitShaft" => Kind::Split,
                    _ => Kind::Shaft,
                };
                let wheel = x.data.get("connectedWheel").and_then(|w| w.as_str()).and_then(|w| d.wheels.iter().position(|wd| wd.name == w));
                Dev {
                    kind,
                    name: x.name.clone(),
                    children: vec![],
                    ratio: val(&x.data, "gearRatio", 1.0),
                    diff: x.data.get("diffType").and_then(|v| v.as_str()).unwrap_or("open").to_string(),
                    preload: val(&x.data, "lsdPreload", 50.0),
                    lock: val(&x.data, "lsdLockCoef", 0.2),
                    viscous: val(&x.data, "viscousCoef", 0.0),
                    split: val(&x.data, "torqueSplit", 0.5),
                    wheel,
                }
            })
            .collect();
        for (i, x) in d.devices.iter().enumerate() {
            if let Some(p) = d.devices.iter().position(|y| y.name == x.input) {
                devs[p].children.push((i, x.input_index));
            }
        }
        for dv in devs.iter_mut() {
            dv.children.sort_by_key(|c| c.1);
        }
        let engine = devs.iter().position(|x| x.kind == Kind::Engine);
        let gearbox = devs.iter().position(|x| x.kind == Kind::Gearbox);
        let ed = engine.map(|i| &d.devices[i].data).cloned().unwrap_or(serde_json::Value::Null);
        let mut curve: Vec<(f64, f64)> = vec![];
        if let Some(rows) = ed.get("torque").and_then(|t| t.as_array()) {
            for r in rows {
                if let Some(a) = r.as_array() {
                    if let (Some(rpm), Some(t)) = (a.first().and_then(num), a.get(1).and_then(num)) {
                        curve.push((rpm, t));
                    }
                }
            }
        }
        if curve.is_empty() {
            curve = vec![(0.0, 0.0), (1000.0, 150.0), (3000.0, 220.0), (5000.0, 230.0), (6500.0, 190.0)];
        }
        let max_torque = curve.iter().map(|c| c.1).fold(0.0, f64::max);
        let idle_rpm = val(&ed, "idleRPM", 800.0);
        let max_rpm = val(&ed, "maxRPM", curve.last().map(|c| c.0).unwrap_or(6500.0));
        // upshift a little past the power peak
        let mut peak = (0.0, idle_rpm * 4.0);
        for c in &curve {
            if c.0 <= max_rpm && c.0 * c.1 > peak.0 {
                peak = (c.0 * c.1, c.0);
            }
        }
        // pulling away: where the torque curve is near its best, but not past half the rev range
        let launch_rpm = curve.iter().filter(|c| c.1 >= max_torque * 0.92).map(|c| c.0).fold(f64::MAX, f64::min).min(max_rpm * 0.45).max(idle_rpm * 2.5);
        let shift_up_rpm = (peak.1 * 1.08).min(max_rpm * 0.96).max(idle_rpm * 3.0);
        let gd = gearbox.map(|i| &d.devices[i].data).cloned().unwrap_or(serde_json::Value::Null);
        let mut ratios: Vec<f64> = gd.get("gearRatios").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(num).collect()).unwrap_or_default();
        if !ratios.contains(&0.0) {
            ratios = vec![-3.3, 0.0, 3.6, 2.2, 1.55, 1.2, 1.0, 0.82];
        }
        let neutral = ratios.iter().position(|r| *r == 0.0).unwrap_or(0);
        let mut dt = Drivetrain {
            devs,
            engine,
            gearbox,
            curve,
            idle_rpm,
            max_rpm,
            inertia: val(&ed, "inertia", 0.15).max(0.02),
            friction: val(&ed, "friction", 10.0),
            dyn_friction: val(&ed, "dynamicFriction", 0.02),
            engine_brake: val(&ed, "engineBrakeTorque", 40.0),
            max_torque,
            shift_up_rpm,
            launch_rpm,
            omega: idle_rpm / RPM,
            ratios,
            neutral,
            gear: 1,
            applied: Applied::default(),
            engagement: 0.0,
            shift_timer: 0.0,
            reverse_hold: 0.0,
            manual_gear: None,
            shift_down_rpm: None,
            h: 1.0 / super::sim::RATE,
            driven: vec![false; d.wheels.len()],
            wheel_speed: vec![0.0; d.wheels.len()],
        };
        if let Some(e) = dt.engine {
            let mut stack = vec![e];
            while let Some(i) = stack.pop() {
                if let Some(w) = dt.devs[i].wheel {
                    dt.driven[w] = true;
                }
                stack.extend(dt.devs[i].children.iter().map(|c| c.0));
            }
        }
        dt
    }

    pub fn has_engine(&self) -> bool {
        self.engine.is_some()
    }

    fn ratio(&self, gear: i32) -> f64 {
        let i = self.neutral as i64 + gear as i64;
        if i < 0 || i as usize >= self.ratios.len() { 0.0 } else { self.ratios[i as usize] }
    }

    pub fn top_gear(&self) -> i32 {
        (self.ratios.len() - 1 - self.neutral) as i32
    }

    pub fn has_reverse(&self) -> bool {
        self.neutral > 0
    }

    pub fn torque_at(&self, rpm: f64) -> f64 {
        let c = &self.curve;
        if rpm <= c[0].0 {
            return c[0].1;
        }
        for w in c.windows(2) {
            if rpm <= w[1].0 {
                let t = (rpm - w[0].0) / (w[1].0 - w[0].0).max(1e-6);
                return w[0].1 + (w[1].1 - w[0].1) * t;
            }
        }
        c.last().unwrap().1
    }

    /// Forward speed (rad/s) at a device's input from the wheels below it.
    fn speed(&self, i: usize, wheels: &[Wheel]) -> f64 {
        let d = &self.devs[i];
        if let Some(w) = d.wheel {
            return wheels.get(w).map(|w| w.omega).unwrap_or(0.0) * d.ratio;
        }
        let r = if d.kind == Kind::Gearbox { 1.0 } else { d.ratio };
        match d.children.len() {
            0 => 0.0,
            1 => r * self.speed(d.children[0].0, wheels),
            _ => {
                let s1 = self.speed(d.children[0].0, wheels);
                let s2 = self.speed(d.children[1].0, wheels);
                r * (s1 + s2) * 0.5
            }
        }
    }

    fn distribute(&self, i: usize, t: f64, wheels: &[Wheel], out: &mut [f64]) {
        let d = &self.devs[i];
        if let Some(w) = d.wheel {
            if let Some(o) = out.get_mut(w) {
                *o += t * d.ratio;
            }
            return;
        }
        let r = if d.kind == Kind::Gearbox { 1.0 } else { d.ratio };
        let t = t * r;
        match d.children.len() {
            0 => {}
            1 => self.distribute(d.children[0].0, t, wheels, out),
            _ => {
                let (c1, c2) = (d.children[0].0, d.children[1].0);
                let (s1, s2) = (self.speed(c1, wheels), self.speed(c2, wheels));
                let dw = s1 - s2;
                let (mut t1, mut t2) = if d.kind == Kind::Split { (t * d.split, t * (1.0 - d.split)) } else { (t * 0.5, t * 0.5) };
                // torque moved from the faster side to the slower one
                let bias = match (d.kind == Kind::Split, d.diff.as_str()) {
                    (true, _) => (d.viscous.max(20.0) * dw).clamp(-t.abs().max(400.0), t.abs().max(400.0)),
                    (false, "lsd") => (150.0 * dw).clamp(-(d.preload + d.lock * t.abs()), d.preload + d.lock * t.abs()),
                    (false, "activeLock") => (250.0 * dw).clamp(-(200.0 + 0.6 * t.abs()), 200.0 + 0.6 * t.abs()),
                    (false, "viscous") => d.viscous.max(10.0) * dw,
                    (false, "locked") | (false, "welded") | (false, "spool") => (600.0 * dw).clamp(-6000.0, 6000.0),
                    _ => 0.0,
                };
                t1 -= bias * 0.5;
                t2 += bias * 0.5;
                self.distribute(c1, t1, wheels, out);
                self.distribute(c2, t2, wheels, out);
            }
        }
    }

    /// Once per frame: pedals, gear changes, aids.
    pub fn frame(&mut self, c: &Controls, speed: f64, cfg: &PhysicsCfg, wheels: &[Wheel], dt: f64) {
        self.h = 1.0 / cfg.rate.clamp(500.0, 8000.0);
        let (mut thr, mut brk) = (c.throttle.clamp(0.0, 1.0), c.brake.clamp(0.0, 1.0));
        if self.engine.is_none() {
            self.applied = Applied { throttle: 0.0, brake: brk, handbrake: c.handbrake, ..Default::default() };
            return;
        }
        let auto = cfg.auto_gearbox && self.manual_gear.is_none();
        if let Some(g) = self.manual_gear {
            if g != self.gear {
                self.gear = g.clamp(-(self.neutral as i32), self.top_gear());
                self.shift_timer = 0.12;
            }
        }
        if auto {
            if self.gear < 0 {
                // in reverse the pedals swap, as in BeamNG's arcade mode
                std::mem::swap(&mut thr, &mut brk);
                if c.throttle > 0.1 && speed > -0.6 {
                    self.gear = 1;
                    self.shift_timer = 0.1;
                    std::mem::swap(&mut thr, &mut brk);
                }
            } else {
                if self.gear == 0 {
                    self.gear = 1;
                }
                if c.brake > 0.1 && c.throttle < 0.05 && speed < 0.4 && self.has_reverse() {
                    self.reverse_hold += dt;
                    if self.reverse_hold > 0.3 {
                        self.gear = -1;
                        self.reverse_hold = 0.0;
                        self.shift_timer = 0.1;
                    }
                } else {
                    self.reverse_hold = 0.0;
                }
                // upshift past the power peak, downshift when the next gear down would not over-rev
                if self.shift_timer <= 0.0 && self.gear > 0 {
                    let rpm_in = |g: i32| self.ratio(g) * self.input_speed(wheels) * RPM;
                    let rpm = rpm_in(self.gear);
                    if self.gear < self.top_gear() && rpm > self.shift_up_rpm && thr > 0.05 {
                        self.gear += 1;
                        self.shift_timer = 0.15;
                    } else if self.gear > 1 {
                        let lower = rpm_in(self.gear - 1);
                        let down_at = match self.shift_down_rpm {
                            Some(d) => if thr > 0.6 { d } else { (self.idle_rpm * 1.9).max(d * 0.56) },
                            None => if thr > 0.6 { self.shift_up_rpm * 0.68 } else { (self.idle_rpm * 1.9).max(self.shift_up_rpm * 0.38) },
                        };
                        if rpm < down_at && lower < self.shift_up_rpm * 0.9 {
                            self.gear -= 1;
                            self.shift_timer = 0.15;
                        }
                    }
                }
            }
        }
        self.shift_timer -= dt;
        // traction control: ease off while driven wheels spin faster than the car goes
        let mut tcs = false;
        if cfg.tcs && thr > 0.0 {
            let mut spin: f64 = 0.0;
            for (i, w) in wheels.iter().enumerate() {
                if self.driven.get(i).copied().unwrap_or(false) {
                    spin = spin.max((w.omega * w.def.radius).abs() - speed.abs());
                }
            }
            if spin > 2.5 {
                thr *= (1.0 - (spin - 2.5) / 4.0).clamp(0.15, 1.0);
                tcs = true;
            }
        }
        for (i, w) in wheels.iter().enumerate() {
            if let Some(s) = self.wheel_speed.get_mut(i) {
                *s = w.omega;
            }
        }
        self.applied.throttle = thr;
        self.applied.brake = brk;
        self.applied.handbrake = c.handbrake.clamp(0.0, 1.0);
        self.applied.gear = self.gear;
        self.applied.tcs = tcs;
        // the clutch: let in by engine speed when pulling away, out while shifting, by the pedal if a driver uses it
        let rpm = self.omega * RPM;
        let mut want = if self.shift_timer > 0.0 || self.ratio(self.gear) == 0.0 {
            0.0
        } else if c.clutch > 0.0 {
            1.0 - c.clutch
        } else {
            // pulling away the clutch slips, holding the engine near a launch speed that rises with the
            // throttle, until the wheels have caught up with it
            let in_rpm = (self.ratio(self.gear) * self.input_speed(wheels) * RPM).abs();
            let launch = self.idle_rpm + thr * (self.launch_rpm - self.idle_rpm);
            if in_rpm > launch.max(self.idle_rpm * 1.15) {
                1.0
            } else if thr > 0.02 {
                // slip control: let in more as the engine rises above the launch speed, less as it falls below
                (self.engagement + dt * 3.0 * (rpm - launch) / launch).clamp(0.0, 0.98)
            } else if in_rpm > self.idle_rpm * 1.05 {
                1.0
            } else {
                0.0
            }
        };
        if self.applied.handbrake > 0.5 && speed.abs() < 3.0 && c.clutch == 0.0 {
            want = want.min(0.0);
        }
        let rate = if want > self.engagement { 8.0 } else { 12.0 };
        self.engagement += (want - self.engagement).clamp(-rate * dt, rate * dt);
        self.applied.clutch = self.engagement;
    }

    fn input_speed(&self, wheels: &[Wheel]) -> f64 {
        match self.gearbox.or(self.engine) {
            Some(g) => self.devs[g].children.first().map(|c| self.speed(c.0, wheels)).unwrap_or(0.0),
            None => 0.0,
        }
    }

    /// One step: the engine turns, the clutch passes what it can, the tree shares it among the wheels.
    pub fn torques(&mut self, wheels: &[Wheel]) -> Vec<f64> {
        let mut out = vec![0.0; wheels.len()];
        let Some(_e) = self.engine else { return out };
        let h = self.h;
        let r = if self.gearbox.is_some() { self.ratio(self.gear) } else { 1.0 };
        let below = self.gearbox.or(self.engine).and_then(|g| self.devs[g].children.first().map(|c| c.0));
        let w_in = below.map(|b| self.speed(b, wheels)).unwrap_or(0.0) * r;
        let rpm = self.omega * RPM;
        let mut thr = self.applied.throttle;
        // idle governor and rev limiter
        let idle_thr = ((self.idle_rpm - rpm) / (self.idle_rpm * 0.25)).clamp(0.0, 1.0) * 0.35;
        thr = thr.max(idle_thr);
        if rpm > self.max_rpm {
            thr = 0.0;
        }
        let w = self.omega.max(0.0);
        let te = self.torque_at(rpm) * thr - (self.friction + self.dyn_friction * w) * (w > 0.1) as i32 as f64 - (1.0 - thr) * self.engine_brake * (rpm / self.max_rpm).clamp(0.0, 1.0);
        let cap = self.engagement * self.max_torque.max(50.0) * 1.3;
        let slip = self.omega - w_in;
        let tc;
        if self.engagement > 0.995 && slip.abs() < 4.0 && te.abs() < cap && r != 0.0 {
            // clutch locked: the engine turns with the wheels and all its torque goes through
            self.omega = w_in.max(self.idle_rpm * 0.5 / RPM);
            tc = te;
        } else {
            tc = cap * (slip / 3.0).clamp(-1.0, 1.0);
            self.omega += (te - tc) / self.inertia * h;
            self.omega = self.omega.clamp(0.0, self.max_rpm * 1.08 / RPM);
        }
        self.applied.rpm = self.omega * RPM;
        self.applied.engine_torque = te;
        if r != 0.0 {
            if let Some(b) = below {
                self.distribute(b, tc * r, wheels, &mut out);
            }
        }
        out
    }

    // ---------------------------------------------------------------- tuning (tuning.rs)

    /// The torque curve, (rpm, N m) points.
    pub fn curve(&self) -> &[(f64, f64)] {
        &self.curve
    }

    /// Engine inertia (kg m^2).
    pub fn inertia(&self) -> f64 {
        self.inertia
    }

    /// Automatic upshift engine speed.
    pub fn shift_up_rpm(&self) -> f64 {
        self.shift_up_rpm
    }

    /// A new torque curve, idle, rev limit and inertia; the shift and launch points follow, as at build time,
    /// unless `shift_up` is given.
    pub fn set_engine(&mut self, curve: Vec<(f64, f64)>, idle_rpm: f64, max_rpm: f64, inertia: f64, shift_up: Option<f64>) {
        let mut curve: Vec<(f64, f64)> = curve.into_iter().filter(|c| c.0.is_finite() && c.1.is_finite()).collect();
        curve.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        if curve.is_empty() {
            return;
        }
        self.curve = curve;
        self.idle_rpm = idle_rpm.max(100.0);
        self.max_rpm = max_rpm.max(self.idle_rpm + 500.0);
        self.inertia = inertia.max(0.02);
        self.max_torque = self.curve.iter().map(|c| c.1).fold(0.0, f64::max);
        let mut peak = (0.0, self.idle_rpm * 4.0);
        for c in &self.curve {
            if c.0 <= self.max_rpm && c.0 * c.1 > peak.0 {
                peak = (c.0 * c.1, c.0);
            }
        }
        let mt = self.max_torque;
        self.launch_rpm = self.curve.iter().filter(|c| c.1 >= mt * 0.92).map(|c| c.0).fold(f64::MAX, f64::min).min(self.max_rpm * 0.45).max(self.idle_rpm * 2.5);
        self.shift_up_rpm = shift_up.unwrap_or((peak.1 * 1.08).min(self.max_rpm * 0.96).max(self.idle_rpm * 3.0)).min(self.max_rpm);
    }

    /// The ratio of each differential (the final drives), in device order.
    pub fn diff_ratios(&self) -> Vec<f64> {
        self.devs.iter().filter(|d| d.kind == Kind::Differential && d.wheel.is_none()).map(|d| d.ratio).collect()
    }

    /// Set the differential ratios (as `diff_ratios` lists them).
    pub fn set_diff_ratios(&mut self, r: &[f64]) {
        let mut it = r.iter();
        for d in self.devs.iter_mut().filter(|d| d.kind == Kind::Differential && d.wheel.is_none()) {
            if let Some(x) = it.next() {
                d.ratio = *x;
            }
        }
    }

    /// Gear ratios: reverse gears (negative), neutral (0), forward gears.
    pub fn set_ratios(&mut self, ratios: Vec<f64>) {
        if !ratios.contains(&0.0) {
            return;
        }
        self.neutral = ratios.iter().position(|r| *r == 0.0).unwrap_or(0);
        self.ratios = ratios;
        self.gear = self.gear.clamp(-(self.neutral as i32), self.top_gear());
        if let Some(g) = self.manual_gear {
            self.manual_gear = Some(g.clamp(-(self.neutral as i32), self.top_gear()));
        }
    }

    pub fn shift(&mut self, gear: Option<i32>) {
        self.manual_gear = gear.map(|g| g.clamp(-(self.neutral as i32), self.top_gear()));
    }
}
