//! The powertrain the jbeam describes: a combustion engine (engine.rs) and electric motors, a friction clutch
//! or torque converter, a gearbox (manual, sequential, automatic, dual clutch, CVT), a range box, and the shafts,
//! differentials and transfer cases down to the wheels (driveline.rs).
//!
//! [`Drivetrain::frame`] runs once a frame: pedals, gear choice, heat and fuel. [`Drivetrain::torques`] runs at
//! every solver step: engine, clutch, differentials; it allocates nothing.
//!
//! Driving aids follow BeamNG's arcade mode when the game asks for them: an automatic gearbox, the brake pedal
//! selects reverse at a standstill, traction control.

use super::def::*;
use super::driveline::{Coupling, Dev, Kind, Lock, Plan, WheelTorques, MAX_WHEELS};
use super::engine::{val, Engine, Motor, RPM};
use super::jbeam::num;
use super::sim::{Controls, PhysicsCfg, Wheel};
use serde_json::{json, Value};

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
    /// how hard the engine burns now, 0..1 (0 on the limiter's cut, while shifting and when stalled)
    pub load: f64,
    pub boost_psi: f64,
    pub running: bool,
}

/// How the gearbox behaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GearKind {
    Manual,
    Sequential,
    Automatic,
    Dct,
    Cvt { lo: f64, hi: f64 },
    None,
}

/// A torque converter: pump torque grows with the square of engine speed, multiplied at the turbine while it
/// lags behind.
#[derive(Clone, Debug)]
struct Converter {
    /// N m per (rad/s)^2 at stall
    coef: f64,
    stall_ratio: f64,
    /// speed ratio where it stops multiplying
    couple: f64,
    lockup: f64,
    locked: bool,
}

pub struct Drivetrain {
    devs: Vec<Dev>,
    engine_dev: Option<usize>,
    motor_devs: Vec<usize>,
    pub engine: Option<Engine>,
    pub motors: Vec<Motor>,
    plan: Plan,
    /// the engine's clutch, and each motor's shaft
    clutch: Coupling,
    motor_shafts: Vec<Coupling>,
    converter: Option<Converter>,
    pub gearbox: GearKind,
    has_gearbox: bool,
    pub idle_rpm: f64,
    /// rev limit
    pub max_rpm: f64,
    /// what the clutch holds before it slips, N m
    clutch_capacity: f64,
    /// clutch plate temperature, C, and heat since the last frame, J
    pub clutch_temp: f64,
    clutch_heat: f64,
    /// upshift engine speed at full throttle, and what the mod or a tuning set
    shift_up_rpm: f64,
    up_table: Vec<f64>,
    low_up: Vec<f64>,
    high_up: Vec<f64>,
    low_down: Vec<f64>,
    high_down: Vec<f64>,
    /// engine speed the clutch holds when pulling away at full throttle
    launch_rpm: f64,
    launch_asked: f64,
    /// gear ratios with reverse (negative) and neutral (0), as `gearRatios` lists them
    pub ratios: Vec<f64>,
    neutral: usize,
    pub gear: i32,
    ratio_now: f64,
    cvt_ratio: f64,
    pub applied: Applied,
    engagement: f64,
    pedal: f64,
    hold_clutch: bool,
    shift_timer: f64,
    change_time: f64,
    since_shift: f64,
    aggression: f64,
    reverse_hold: f64,
    pub manual_gear: Option<i32>,
    /// automatic downshift engine speed set by a tuning (None: worked out from the upshift point)
    pub shift_down_rpm: Option<f64>,
    /// throttle taken away by traction or stability control (aids.rs), 0..1
    pub cut: f64,
    h: f64,
    pub driven: Vec<bool>,
    /// hub inertia of each wheel, kg m^2 (what the plan is solved with)
    inertia: Vec<f64>,
    cut_wheels: Vec<bool>,
    range_low: bool,
    /// devices bent in a crash, and their friction when whole
    bent: Vec<(usize, f64)>,
    parts_mult: Vec<(usize, f64, f64)>,
}

/// A number or a per-gear list from the `vehicleController` section.
fn per_gear(d: &Value, k: &str) -> Vec<f64> {
    match d.get(k) {
        Some(Value::Array(a)) => a.iter().filter_map(num).filter(|x| x.is_finite()).collect(),
        Some(v) if !v.is_boolean() => num(v).filter(|x| x.is_finite() && *x > 0.0).into_iter().collect(),
        _ => vec![],
    }
}

/// Entry for a gear; a list starts at reverse, neutral, first (as BeamNG's arrays do) when it is longer than one.
fn gear_entry(v: &[f64], gear: i32) -> Option<f64> {
    match v.len() {
        0 => None,
        1 => Some(v[0]),
        n => Some(v[(gear.max(0) as usize).min(n - 1)]).filter(|x| *x > 0.0),
    }
}

impl Drivetrain {
    pub fn new(d: &VehicleDef) -> Drivetrain {
        let mut devs: Vec<Dev> = d
            .devices
            .iter()
            .map(|x| {
                let split_shaft = x.kind == "splitShaft";
                let kind = match x.kind.as_str() {
                    "combustionEngine" => Kind::Engine,
                    "electricMotor" => Kind::Motor,
                    "frictionClutch" | "viscousClutch" | "centrifugalClutch" => Kind::Clutch,
                    "torqueConverter" => Kind::Converter,
                    k if k.ends_with("Gearbox") || k == "gearbox" => Kind::Gearbox,
                    "differential" => Kind::Differential,
                    "splitShaft" => Kind::Split,
                    "rangeBox" => Kind::RangeBox,
                    // shafts, torsion reactors, wheels' final drives, and anything unknown passes torque on
                    _ => Kind::Shaft,
                };
                let wheel = x.data.get("connectedWheel").and_then(|w| w.as_str()).and_then(|w| d.wheels.iter().position(|wd| wd.name == w));
                Dev {
                    lock: if matches!(kind, Kind::Differential | Kind::Split) { Lock::parse(&x.data, split_shaft) } else { Lock::Open },
                    kind,
                    name: x.name.clone(),
                    children: vec![],
                    ratio: val(&x.data, "gearRatio", 1.0),
                    split: val(&x.data, "diffTorqueSplit", val(&x.data, "torqueSplit", 0.5)).clamp(0.02, 0.98),
                    wheel,
                    friction: val(&x.data, "friction", 0.0).max(0.0),
                    dyn_friction: val(&x.data, "dynamicFriction", 0.0).max(0.0),
                    broken: false,
                }
            })
            .collect();
        for (i, x) in d.devices.iter().enumerate() {
            if let Some(p) = d.devices.iter().position(|y| y.name == x.input) {
                if p != i {
                    devs[p].children.push((i, x.input_index));
                }
            }
        }
        let mut parts_mult = vec![];
        for (i, dv) in devs.iter_mut().enumerate() {
            dv.children.sort_by_key(|c| c.1);
            if dv.kind == Kind::RangeBox {
                let x = &d.devices[i].data;
                let list: Vec<f64> = x.get("gearRatios").and_then(Value::as_array).map(|a| a.iter().filter_map(num).filter(|r| *r > 0.0).collect()).unwrap_or_default();
                let high = val(x, "gearRatioHigh", list.iter().copied().fold(f64::INFINITY, f64::min).min(1.0e6));
                let high = if high >= 1.0e6 { 1.0 } else { high };
                let low = val(x, "gearRatioLow", list.iter().copied().fold(high, f64::max));
                dv.ratio = high;
                parts_mult.push((i, high, low));
            }
        }
        let engine_dev = devs.iter().position(|x| x.kind == Kind::Engine);
        let motor_devs: Vec<usize> = (0..devs.len()).filter(|&i| devs[i].kind == Kind::Motor).collect();
        let gearbox = devs.iter().position(|x| x.kind == Kind::Gearbox);
        let engine = engine_dev.map(|i| Engine::new(&d.devices[i].data, d));
        let motors: Vec<Motor> = motor_devs.iter().map(|&i| Motor::new(&d.devices[i].data)).collect();
        let gd = gearbox.map(|i| d.devices[i].data.clone()).unwrap_or(Value::Null);
        let gk = gearbox.map(|i| d.devices[i].kind.as_str()).unwrap_or("");
        let mut ratios: Vec<f64> = gd.get("gearRatios").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(num).collect()).unwrap_or_default();
        let kind = match gk {
            "automaticGearbox" => GearKind::Automatic,
            "dctGearbox" => GearKind::Dct,
            "sequentialGearbox" => GearKind::Sequential,
            "cvtGearbox" => {
                let (a, b) = (val(&gd, "minGearRatio", 0.5), val(&gd, "maxGearRatio", 3.0));
                GearKind::Cvt { lo: a.min(b).max(0.05), hi: a.max(b).max(0.1) }
            }
            "" => GearKind::None,
            _ => GearKind::Manual,
        };
        if let GearKind::Cvt { hi, .. } = kind {
            ratios = vec![-val(&gd, "gearRatioReverse", hi).abs(), 0.0, hi];
        } else if gearbox.is_none() {
            ratios = vec![-1.0, 0.0, 1.0];
        } else if !ratios.contains(&0.0) {
            if !ratios.is_empty() {
                // no neutral listed: it sits between the reverse and the forward gears
                let at = ratios.iter().position(|r| *r > 0.0).unwrap_or(ratios.len());
                ratios.insert(at, 0.0);
            } else {
                ratios = vec![-3.3, 0.0, 3.6, 2.2, 1.55, 1.2, 1.0, 0.82];
            }
        }
        let neutral = ratios.iter().position(|r| *r == 0.0).unwrap_or(0);
        let idle_rpm = engine.as_ref().map(|e| e.idle_rpm).unwrap_or(800.0);
        let max_rpm = engine.as_ref().map(|e| e.limit_rpm).unwrap_or(6500.0);
        let vc = d.sections.get("vehicleController").cloned().unwrap_or(Value::Null);
        let clutch_data = devs.iter().position(|x| x.kind == Kind::Clutch).map(|i| d.devices[i].data.clone()).unwrap_or(Value::Null);
        let peak = engine.as_ref().map(|e| e.peak_torque().max(50.0)).unwrap_or(200.0);
        let conv = devs.iter().position(|x| x.kind == Kind::Converter).map(|i| d.devices[i].data.clone()).or_else(|| (matches!(kind, GearKind::Automatic | GearKind::Cvt { .. }) && !devs.iter().any(|x| x.kind == Kind::Clutch) && engine.is_some()).then_some(Value::Null));
        let converter = conv.map(|c| {
            // it stalls where the engine is getting into its torque: a pump that takes the engine's torque there
            let stall = val(&c, "stallRPM", (idle_rpm * 2.6).clamp(1600.0, max_rpm * 0.5));
            let t = engine.as_ref().map(|e| e.full_torque(stall)).unwrap_or(200.0).max(40.0);
            let size = val(&c, "converterDiameter", 0.0);
            Converter {
                // the listed diameter, when there is one, stiffens it as the fifth power does, about a 30 cm unit
                coef: t / (stall / RPM).powi(2) * if size > 0.0 { (size / 0.30).powi(5).clamp(0.4, 2.5) } else { 1.0 },
                stall_ratio: val(&c, "stallTorqueRatio", 2.0).clamp(1.0, 4.0),
                couple: val(&c, "couplingAVRatio", 0.9).clamp(0.6, 0.98),
                lockup: val(&c, "lockupClutchTorque", peak * 1.3).max(0.0),
                locked: false,
            }
        });
        let inertia: Vec<f64> = d
            .wheels
            .iter()
            .map(|w| {
                let (Some(a), Some(b)) = (d.nodes.get(w.node1), d.nodes.get(w.node2)) else { return 0.5 };
                let ax = (b.pos - a.pos).normalize_or_zero();
                let c = (a.pos + b.pos) * 0.5;
                w.hub_nodes.iter().map(|&i| { let r = d.nodes[i].pos - c; d.nodes[i].mass * (r - ax * r.dot(ax)).length_squared() }).sum::<f64>().max(0.1)
            })
            .collect();
        let nw = d.wheels.len();
        let mut dt = Drivetrain {
            engine_dev,
            motor_shafts: motors.iter().map(|_| Coupling::new(9000.0)).collect(),
            clutch: Coupling::new(engine.as_ref().map(|e| e.inertia).unwrap_or(0.15) * 70.0 * 70.0),
            clutch_capacity: val(&clutch_data, "lockTorque", val(&clutch_data, "clutchTorque", peak * 1.5)).max(20.0),
            motor_devs,
            engine,
            motors,
            devs,
            plan: Plan::default(),
            converter,
            gearbox: kind,
            has_gearbox: gearbox.is_some(),
            idle_rpm,
            max_rpm,
            clutch_temp: 60.0,
            clutch_heat: 0.0,
            shift_up_rpm: max_rpm * 0.95,
            up_table: vec![],
            low_up: per_gear(&vc, "lowShiftUpRPM"),
            high_up: per_gear(&vc, "highShiftUpRPM"),
            low_down: per_gear(&vc, "lowShiftDownRPM"),
            high_down: per_gear(&vc, "highShiftDownRPM"),
            launch_rpm: 0.0,
            launch_asked: val(&vc, "clutchLaunchTargetRPM", 0.0),
            ratios,
            neutral,
            gear: 1,
            ratio_now: 0.0,
            cvt_ratio: if let GearKind::Cvt { hi, .. } = kind { hi } else { 1.0 },
            applied: Applied::default(),
            engagement: 0.0,
            pedal: 0.0,
            hold_clutch: false,
            shift_timer: 0.0,
            change_time: match kind {
                GearKind::Automatic => val(&gd, "gearChangeTime", 0.4).clamp(0.05, 1.0),
                GearKind::Dct => val(&gd, "gearChangeTime", 0.1).clamp(0.03, 0.5),
                GearKind::Sequential => val(&gd, "gearChangeTime", 0.08).clamp(0.03, 0.5),
                _ => 0.15,
            },
            since_shift: 10.0,
            aggression: 0.0,
            reverse_hold: 0.0,
            manual_gear: None,
            shift_down_rpm: None,
            cut: 0.0,
            h: 1.0 / super::sim::RATE,
            driven: vec![false; nw],
            inertia,
            cut_wheels: vec![false; nw],
            range_low: false,
            bent: vec![],
            parts_mult,
        };
        if val(&vc, "calculateOptimalLoadShiftPoints", 0.0) > 0.0 {
            dt.high_up.clear();
        }
        dt.launch_rpm = dt.launch_speed(dt.launch_asked);
        dt.shift_points(None);
        dt.replan();
        dt.ratio_now = dt.ratio(1);
        for s in 0..dt.sources().len() {
            dt.plan_driven(s);
        }
        dt
    }

    fn sources(&self) -> Vec<usize> {
        self.engine_dev.into_iter().chain(self.motor_devs.iter().copied()).collect()
    }

    fn replan(&mut self) {
        let s = self.sources();
        self.plan = Plan::build(&self.devs, &s, &self.inertia, &self.cut_wheels);
    }

    fn plan_driven(&mut self, s: usize) {
        for w in 0..self.plan.wheels {
            let mut unit = [0.0; MAX_WHEELS];
            unit[w] = 1.0;
            if self.plan.source_speed(s, &unit).abs() > 1e-9 {
                self.driven[w] = true;
            }
        }
        // wheels a transfer case may drive through its clutch count as driven too
        let mut stack: Vec<usize> = self.sources();
        while let Some(i) = stack.pop() {
            if let Some(w) = self.devs[i].wheel {
                if let Some(d) = self.driven.get_mut(w) {
                    *d = true;
                }
            }
            stack.extend(self.devs[i].children.iter().map(|c| c.0));
        }
    }

    /// The speed it holds when pulling away: what the mod asks for, or where the torque curve is near its best,
    /// but not past half the rev range.
    fn launch_speed(&self, asked: f64) -> f64 {
        let Some(e) = &self.engine else { return 1500.0 };
        let mt = e.curve_points.iter().map(|c| c.1).fold(0.0, f64::max);
        let best = e.curve_points.iter().filter(|c| c.1 >= mt * 0.92).map(|c| c.0).fold(f64::MAX, f64::min).min(self.max_rpm * 0.45).max(self.idle_rpm * 2.5);
        if asked > self.idle_rpm { asked.max(best * 0.8) } else { best }
    }

    /// Upshift speeds at full throttle: where the next gear pulls as hard as this one, or near the limiter;
    /// what the mod sets wins, and a tuning over both.
    fn shift_points(&mut self, tuned: Option<f64>) {
        self.up_table.clear();
        let top = self.top_gear();
        for g in 0..=top.max(0) {
            let mut up = self.max_rpm * 0.965;
            if let (Some(e), true) = (&self.engine, g >= 1 && g < top) {
                let (r0, r1) = (self.ratio(g), self.ratio(g + 1));
                let mut rpm = self.max_rpm * 0.6;
                while rpm < self.max_rpm * 0.965 {
                    if e.full_torque(rpm) * r0 <= e.full_torque(rpm * r1 / r0) * r1 {
                        up = rpm;
                        break;
                    }
                    rpm += 50.0;
                }
                if let Some(x) = gear_entry(&self.high_up, g) {
                    up = x.clamp(self.idle_rpm * 2.0, self.max_rpm * 0.985);
                }
            }
            self.up_table.push(tuned.unwrap_or(up).min(self.max_rpm * 0.99));
        }
        self.shift_up_rpm = self.up_table.get(1).copied().unwrap_or(self.max_rpm * 0.965);
    }

    pub fn has_engine(&self) -> bool {
        self.engine.is_some()
    }

    pub fn has_power(&self) -> bool {
        self.engine.is_some() || !self.motors.is_empty()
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

    /// Engine speed, rad/s.
    pub fn omega(&self) -> f64 {
        self.engine.as_ref().map(|e| e.omega).or_else(|| self.motors.first().map(|m| m.omega.abs())).unwrap_or(0.0)
    }

    /// Put engine and clutch at rest at a speed that suits the wheels (after a level change or a teleport).
    #[allow(dead_code)]
    pub fn sync(&mut self) {
        self.clutch.theta = 0.0;
    }

    fn change(&mut self, gear: i32) {
        if gear != self.gear {
            self.gear = gear;
            self.shift_timer = self.change_time;
            self.since_shift = 0.0;
        }
    }

    /// Once per frame: pedals, gear changes, heat, fuel.
    pub fn frame(&mut self, c: &Controls, speed: f64, cfg: &PhysicsCfg, wheels: &[Wheel], dt: f64) {
        self.h = 1.0 / cfg.rate.clamp(500.0, 8000.0);
        let (mut thr, mut brk) = (c.throttle.clamp(0.0, 1.0), c.brake.clamp(0.0, 1.0));
        // broken half shafts take their wheels out of the plan
        if wheels.iter().zip(&self.cut_wheels).any(|(w, c)| w.broken_axle != *c) {
            for (c, w) in self.cut_wheels.iter_mut().zip(wheels) {
                *c = w.broken_axle;
            }
            self.replan();
        }
        if !self.has_power() {
            self.applied = Applied { throttle: 0.0, brake: brk, handbrake: c.handbrake, ..Default::default() };
            return;
        }
        let auto = cfg.auto_gearbox && self.manual_gear.is_none();
        self.since_shift += dt;
        if let Some(g) = self.manual_gear {
            self.change(g.clamp(-(self.neutral as i32), self.top_gear()));
        }
        self.aggression += (thr - self.aggression).clamp(-0.4 * dt, 3.0 * dt);
        if auto {
            if self.gear < 0 {
                // in reverse the pedals swap, as in BeamNG's arcade mode
                std::mem::swap(&mut thr, &mut brk);
                if c.throttle > 0.1 && speed > -0.6 {
                    self.change(1);
                    std::mem::swap(&mut thr, &mut brk);
                }
            } else {
                if self.gear == 0 {
                    self.gear = 1;
                }
                if c.brake > 0.1 && c.throttle < 0.05 && speed < 0.4 && self.has_reverse() {
                    self.reverse_hold += dt;
                    if self.reverse_hold > 0.3 {
                        self.reverse_hold = 0.0;
                        self.change(-1);
                    }
                } else {
                    self.reverse_hold = 0.0;
                }
                if self.shift_timer <= 0.0 && self.gear > 0 && self.since_shift > 0.35 {
                    self.pick_gear(thr, brk, speed, wheels);
                }
            }
        }
        self.applied.throttle = thr;
        self.applied.brake = brk;
        self.applied.handbrake = c.handbrake.clamp(0.0, 1.0);
        self.applied.gear = self.gear;
        self.applied.tcs = self.cut > 0.02;
        self.pedal = c.clutch.clamp(0.0, 1.0);
        self.hold_clutch = self.applied.handbrake > 0.5 && speed.abs() < 3.0 && c.clutch == 0.0;
        self.applied.clutch = self.engagement;
        if let Some(e) = self.engine.as_mut() {
            (e.cfg_damage, e.cfg_fuel, e.cfg_stall) = (cfg.engine_damage, cfg.fuel_use, cfg.engine_stall);
            e.slow(dt, speed, auto || cfg.auto_gearbox);
            self.applied.boost_psi = e.boost_psi();
            self.applied.running = e.running;
        } else {
            self.applied.running = true;
        }
        // the clutch: heat of slipping into about 9 kg of steel, lost to the bell housing's air
        let q = std::mem::take(&mut self.clutch_heat);
        self.clutch_temp += q / 4500.0 - (self.clutch_temp - 60.0) * (0.008 * dt).min(1.0);
        self.clutch_temp = self.clutch_temp.min(900.0);
        if let Some(cv) = self.converter.as_mut() {
            // locked up once cruising above second gear's pull-away, open while it shifts
            cv.locked = self.shift_timer <= 0.0 && self.gear.abs() >= if matches!(self.gearbox, GearKind::Cvt { .. }) { 1 } else { 2 } && speed.abs() > 8.0 && self.applied.rpm > self.idle_rpm * 1.5;
        }
    }

    /// Automatic gear choice: by engine speed, later the harder it is driven.
    fn pick_gear(&mut self, thr: f64, brk: f64, speed: f64, wheels: &[Wheel]) {
        if matches!(self.gearbox, GearKind::Cvt { .. } | GearKind::None) {
            return;
        }
        let g = self.gear;
        let out = self.output_speed(wheels);
        let rpm = self.ratio(g) * out * RPM;
        let a = self.aggression.max(thr * 0.9).clamp(0.0, 1.0);
        let full = self.up_table.get(g as usize).copied().unwrap_or(self.shift_up_rpm);
        let low = gear_entry(&self.low_up, g).unwrap_or((self.max_rpm * 0.36).max(self.idle_rpm * 2.4)).min(full);
        let up = low + (full - low) * a * a.sqrt();
        if g < self.top_gear() && rpm > up && thr > 0.03 {
            // wheelspin is not speed: hold the gear while the driven wheels run far ahead of the car
            let r = wheels.iter().zip(&self.driven).filter(|(_, d)| **d).map(|(w, _)| w.def.radius).fold(0.0, f64::max);
            let ahead = r > 0.0 && speed > 1.0 && out.abs() > 1.0 && {
                let mut sum = 0.0;
                let mut n = 0.0;
                for (w, d) in wheels.iter().zip(&self.driven) {
                    if *d {
                        sum += w.omega * w.def.radius;
                        n += 1.0;
                    }
                }
                sum / f64::max(n, 1.0) > speed * 1.35 + 2.0
            };
            if !ahead {
                self.change(g + 1);
                return;
            }
        }
        if g > 1 {
            let lower = self.ratio(g - 1) * out * RPM;
            let down_at = match self.shift_down_rpm {
                Some(d) => if thr > 0.6 { d } else { (self.idle_rpm * 1.9).max(d * 0.56) },
                None => {
                    let hi = gear_entry(&self.high_down, g).unwrap_or(full * 0.64);
                    let lo = gear_entry(&self.low_down, g).unwrap_or(self.idle_rpm * 1.7).min(hi);
                    // braking keeps the engine up for its drag and the way out of the corner
                    let k = if thr > 0.6 { a } else { a * 0.35 + brk * 0.3 };
                    lo + (hi - lo) * k.min(1.0)
                }
            };
            // never so low that it would shift straight up again
            let back = self.ratio(g) / self.ratio(g - 1);
            if rpm < down_at.min(up * back * 0.97).max(self.idle_rpm * 1.25) && lower < full * 0.93 {
                self.change(g - 1);
            }
        }
    }

    /// Gearbox output speed from the wheels, rad/s.
    fn output_speed(&self, wheels: &[Wheel]) -> f64 {
        let mut w = [0.0; MAX_WHEELS];
        for (a, b) in w.iter_mut().zip(wheels) {
            *a = b.omega;
        }
        if self.plan.sources.is_empty() { 0.0 } else { self.plan.source_speed(0, &w) }
    }

    /// How firmly the clutch is let in, 0..1, moved a step towards what the driver (or the automatic) wants.
    #[inline]
    fn clutch_control(&mut self, in_rpm: f64, rpm: f64, thr: f64, h: f64) {
        let mut want = if self.ratio_now == 0.0 {
            0.0
        } else if self.shift_timer > 0.0 {
            // a dual clutch hands over without letting go
            if self.gearbox == GearKind::Dct && in_rpm > self.idle_rpm { 0.55 } else { 0.0 }
        } else if self.pedal > 0.0 {
            1.0 - self.pedal
        } else {
            // pulling away the clutch slips, holding the engine near a launch speed that rises with the
            // throttle, until the wheels have caught up with it
            let launch = self.idle_rpm + thr * (self.launch_rpm - self.idle_rpm);
            if in_rpm > launch.max(self.idle_rpm * 1.15) {
                1.0
            } else if thr > 0.02 {
                // slip control: let in more as the engine rises above the launch speed, less as it falls below
                (self.engagement + h * 4.0 * (rpm - launch) / launch).clamp(0.0, 0.98)
            } else if in_rpm > self.idle_rpm * 1.05 {
                1.0
            } else {
                0.0
            }
        };
        if self.hold_clutch {
            want = want.min(0.0);
        }
        let rate = match self.gearbox {
            GearKind::Dct | GearKind::Sequential => 20.0,
            _ => if want > self.engagement { 8.0 } else { 14.0 },
        };
        self.engagement += (want - self.engagement).clamp(-rate * h, rate * h);
    }

    /// One step: the engine turns, the clutch or converter passes what it can, the plan shares it among the
    /// wheels and ties them together.
    pub fn torques(&mut self, wheels: &[Wheel]) -> WheelTorques {
        let mut out = WheelTorques::zero(wheels.len());
        if !self.has_power() && self.plan.wheels == 0 {
            return out;
        }
        let h = self.h;
        let mut w = [0.0; MAX_WHEELS];
        let mut sum = 0.0;
        for (a, b) in w.iter_mut().zip(wheels) {
            *a = b.omega;
            sum += b.omega;
        }
        // the gear: at once in a manual, blended over the change in an automatic
        let r1 = if let GearKind::Cvt { .. } = self.gearbox { if self.gear > 0 { self.cvt_ratio } else { self.ratio(self.gear) } } else { self.ratio(self.gear) };
        if self.shift_timer > 0.0 {
            self.shift_timer -= h;
        }
        if self.gearbox == GearKind::Automatic && self.shift_timer > 0.0 && r1 * self.ratio_now > 0.0 {
            self.ratio_now += (r1 - self.ratio_now) * (h / self.shift_timer.max(h)).min(1.0);
        } else {
            self.ratio_now = r1;
        }
        let thr_in = self.applied.throttle * (1.0 - self.cut.clamp(0.0, 1.0));
        let mut s = 0;
        if self.engine.is_some() {
            let src = self.plan.sources[0];
            let g = if !self.has_gearbox { 1.0 } else { self.ratio_now };
            let g_in = if src.geared || self.has_gearbox { g } else { 1.0 };
            let w_in = self.plan.source_speed(0, &w) * g_in;
            let omega = self.engine.as_ref().unwrap().omega;
            let rpm = omega * RPM;
            let mut thr = thr_in;
            if self.shift_timer > 0.0 && self.converter.is_none() && self.gearbox != GearKind::Dct {
                // match the revs to the gear going in
                let target = (w_in * RPM).abs();
                thr = if rpm < target - 80.0 { ((target - rpm) / 900.0).clamp(0.0, 0.8) } else { 0.0 };
            } else if self.shift_timer > 0.0 {
                thr *= 0.75;
            }
            if self.converter.is_none() {
                self.clutch_control((w_in * RPM).abs() * if w_in < 0.0 { 0.0 } else { 1.0 }, rpm, thr_in, h);
            } else {
                self.engagement = if self.pedal > 0.0 { 1.0 - self.pedal } else { 1.0 };
            }
            let gear = self.gear;
            let e = self.engine.as_mut().unwrap();
            let te = e.torque(h, thr, gear);
            let free = e.omega + te / e.inertia * h;
            let inv = 1.0 / e.inertia + g_in * g_in * src.inv_i;
            let slip = free - w_in;
            let (mut t_in, mut t_out) = (0.0, 0.0);
            if g_in != 0.0 && src.connected {
                match self.converter.as_ref() {
                    None => {
                        // a hot clutch loses its bite
                        let fade = (1.0 - (self.clutch_temp - 350.0) / 500.0).clamp(0.3, 1.0);
                        t_in = self.clutch.solve(slip, self.engagement * self.clutch_capacity * fade, inv, h);
                        t_out = t_in;
                        self.clutch_heat += (t_in * slip).abs() * h;
                    }
                    Some(c) => {
                        let we = free.max(1.0);
                        let sr = w_in / we;
                        // pump torque: full at stall, gone when both sides turn alike, reversed when the car
                        // drives the engine
                        let f = if sr < 1.0 { 1.0 - sr.max(0.0).powi(6) } else { -(1.0 - (1.0 / sr).powi(3)) };
                        let drive = if sr < 1.0 { we * we } else { w_in * w_in };
                        t_in = (c.coef * drive * f).clamp(-self.clutch_capacity * 2.0, self.clutch_capacity * 2.0) * self.engagement;
                        // no more than would level the two sides in a step
                        let most = slip.abs() / (inv * h) * 0.5;
                        t_in = t_in.clamp(-most, most);
                        t_out = t_in * if sr < c.couple { 1.0 + (c.stall_ratio - 1.0) * (1.0 - sr.max(0.0) / c.couple) } else { 1.0 };
                        let tl = self.clutch.solve(slip, if c.locked { c.lockup } else { 0.0 }, inv * 2.0, h);
                        t_in += tl;
                        t_out += tl;
                    }
                }
            } else {
                self.clutch.theta = 0.0;
            }
            e.omega = (free - t_in / e.inertia * h).max(0.0);
            self.applied.rpm = e.omega * RPM;
            self.applied.engine_torque = te;
            self.applied.load = e.load;
            self.plan.feed(0, t_out * g_in, &mut out);
            if let GearKind::Cvt { lo, hi } = self.gearbox {
                // hold the engine where the throttle wants it
                let want = self.idle_rpm * 1.8 + (self.max_rpm * 0.9 - self.idle_rpm * 1.8) * thr_in * thr_in.sqrt();
                let o = self.plan.source_speed(0, &w).abs().max(1.0) * RPM;
                let r = (want / o).clamp(lo, hi);
                self.cvt_ratio += (r - self.cvt_ratio).clamp(-1.5 * h, 1.5 * h);
            }
            s = 1;
        }
        let dir: f64 = if self.gear < 0 { -1.0 } else if self.gear == 0 { 0.0 } else { 1.0 };
        for k in 0..self.motors.len() {
            let src = self.plan.sources[s + k];
            let g = if src.geared { self.ratio_now } else { 1.0 };
            let w_in = self.plan.source_speed(s + k, &w) * g;
            let m = &mut self.motors[k];
            let te = m.torque(h, thr_in, self.applied.brake, if src.geared { dir.abs() } else { dir });
            let free = m.omega + te / m.inertia * h;
            let t = if g != 0.0 && src.connected { self.motor_shafts[k].solve(free - w_in, 1.0e5, 1.0 / m.inertia + g * g * src.inv_i, h) } else { 0.0 };
            m.omega = free - t / m.inertia * h;
            self.plan.feed(s + k, t * g, &mut out);
            if s == 0 && k == 0 {
                self.applied.rpm = m.omega.abs() * RPM;
                self.applied.engine_torque = te;
                self.applied.load = m.load.max(0.0);
            }
        }
        self.plan.solve(&w, h, if sum < -0.5 || (sum <= 0.5 && self.gear < 0) { -1.0 } else { 1.0 }, &mut out);
        out
    }

    // ---------------------------------------------------------------- damage and switches

    /// Water in the engine: it stops, and stays stopped while this is called every step.
    pub fn drown(&mut self) {
        self.applied.throttle = 0.0;
        if let Some(e) = self.engine.as_mut() {
            e.running = false;
            e.omega = 0.0;
        }
    }

    /// A device's `breakTriggerBeam` snapped: it passes no more torque. Returns whether that is news.
    pub fn break_device(&mut self, name: &str) -> bool {
        let Some(d) = self.devs.iter_mut().find(|d| d.name == name && !d.broken) else { return false };
        d.broken = true;
        self.replan();
        true
    }

    /// A deformed shaft or differential drags.
    pub fn bend_device(&mut self, name: &str) {
        if let Some(i) = self.devs.iter().position(|d| d.name == name) {
            if self.bent.iter().any(|b| b.0 == i) {
                return;
            }
            let d = &mut self.devs[i];
            self.bent.push((i, d.friction));
            d.friction = d.friction.max(1.0) * 4.0;
            self.replan();
        }
    }

    pub fn repair(&mut self) {
        for (i, f) in std::mem::take(&mut self.bent) {
            self.devs[i].friction = f;
        }
        for d in self.devs.iter_mut() {
            d.broken = false;
        }
        self.cut_wheels.iter_mut().for_each(|c| *c = false);
        self.clutch_temp = 60.0;
        if let Some(e) = self.engine.as_mut() {
            e.repair();
        }
        self.replan();
    }

    /// Low range on or off, if there is a range box. Returns whether it has one.
    pub fn set_range(&mut self, low: bool) -> bool {
        self.range_low = low;
        for &(i, hi, lo) in &self.parts_mult {
            self.devs[i].ratio = if low { lo } else { hi };
        }
        if !self.parts_mult.is_empty() {
            self.replan();
        }
        !self.parts_mult.is_empty()
    }

    /// Flywheel torque at full throttle with the boost settled, N m: engine and the motors that turn with it.
    pub fn full_torque(&self, rpm: f64) -> f64 {
        self.engine.as_ref().map(|e| e.full_torque(rpm)).unwrap_or(0.0) + self.motors.iter().map(|m| m.full_torque(rpm)).sum::<f64>()
    }

    /// Peak power (W) and the speed it comes at, peak torque (N m) and its speed, at full boost, below the limiter.
    pub fn peaks(&self) -> [(f64, f64); 2] {
        let (mut p, mut t) = ((0.0, 0.0), (0.0, 0.0));
        let top = if self.engine.is_some() { self.max_rpm } else { 20000.0 };
        for i in 1..=200 {
            let rpm = top * i as f64 / 200.0;
            let x = self.full_torque(rpm);
            if x > t.0 {
                t = (x, rpm);
            }
            if x * rpm / RPM > p.0 {
                p = (x * rpm / RPM, rpm);
            }
        }
        [p, t]
    }

    /// What the state tools show of engine, clutch and differentials.
    pub fn report(&self) -> Value {
        let r1 = |x: f64| (x * 10.0).round() / 10.0;
        let mut o = json!({"gearbox": format!("{:?}", self.gearbox).split(' ').next().unwrap_or("").to_lowercase().trim_end_matches('_'), "clutch_temp_c": self.clutch_temp.round(),
            "locks": self.plan.locks().iter().map(|(d, k, t)| json!({"device": self.devs[*d].name, "type": k, "torque_nm": t.round()})).collect::<Vec<_>>(),
            "broken_shafts": self.devs.iter().filter(|d| d.broken).map(|d| d.name.clone()).collect::<Vec<_>>()});
        if !self.parts_mult.is_empty() {
            o["range"] = json!(if self.range_low { "low" } else { "high" });
        }
        if let Some(e) = &self.engine {
            let t = &e.thermal;
            o["engine"] = json!({"running": e.running, "ignition": e.ignition, "load": r1(e.load * 10.0) / 10.0, "boost_psi": r1(e.boost_psi()), "torque_nm": e.torque_now.round(),
                "coolant_c": t.on.then(|| t.coolant.round()), "oil_c": t.on.then(|| t.oil.round()), "block_c": t.on.then(|| t.block.round()),
                "coolant_l": r1(t.coolant_left), "oil_l": r1(t.oil_left), "radiator_leak": t.radiator_leak, "oil_leak": t.oil_leak,
                "fuel_l": r1(e.fuel), "fuel_capacity_l": r1(e.fuel_capacity), "fuel_leak": e.tank_leak, "turbo_broken": e.turbo.as_ref().map(|t| t.broken), "damage": e.damage});
            if let Some(n) = &e.n2o {
                o["engine"]["nitrous"] = json!({"armed": n.armed, "active": n.active, "left_kg": (n.left * 100.0).round() / 100.0, "power_kw": (n.power / 1000.0).round()});
            }
        }
        if !self.motors.is_empty() {
            o["motors"] = json!(self.motors.iter().map(|m| json!({"rpm": (m.omega * RPM).round(), "load": r1(m.load * 10.0) / 10.0})).collect::<Vec<_>>());
        }
        o
    }

    // ---------------------------------------------------------------- tuning (tuning.rs)

    /// The torque curve without boost, (rpm, N m) points.
    pub fn curve(&self) -> &[(f64, f64)] {
        self.engine.as_ref().map(|e| e.curve_points.as_slice()).unwrap_or(&[])
    }

    /// Engine inertia (kg m^2).
    pub fn inertia(&self) -> f64 {
        self.engine.as_ref().map(|e| e.inertia).unwrap_or(0.1)
    }

    /// Automatic upshift engine speed at full throttle.
    pub fn shift_up_rpm(&self) -> f64 {
        self.shift_up_rpm
    }

    /// A new torque curve, idle, rev limit and inertia; the shift and launch points follow, as at build time,
    /// unless `shift_up` is given.
    pub fn set_engine(&mut self, curve: Vec<(f64, f64)>, idle_rpm: f64, max_rpm: f64, inertia: f64, shift_up: Option<f64>) {
        let Some(e) = self.engine.as_mut() else { return };
        let mut curve: Vec<(f64, f64)> = curve.into_iter().filter(|c| c.0.is_finite() && c.1.is_finite()).collect();
        curve.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        if curve.is_empty() {
            return;
        }
        let old_peak = e.peak_torque().max(50.0);
        e.set_curve(curve);
        e.idle_rpm = idle_rpm.max(100.0);
        e.limit_rpm = max_rpm.max(e.idle_rpm + 500.0);
        e.safe_rpm = e.safe_rpm.max(e.limit_rpm);
        e.inertia = inertia.max(0.02);
        (self.idle_rpm, self.max_rpm) = (e.idle_rpm, e.limit_rpm);
        // a stronger engine comes with a clutch that holds it
        self.clutch_capacity *= (e.peak_torque().max(50.0) / old_peak).max(1.0);
        self.launch_rpm = self.launch_speed(self.launch_asked);
        self.shift_points(shift_up);
    }

    /// The boost the wastegate holds, psi (None: no turbo).
    pub fn boost_limit(&self) -> Option<f64> {
        self.engine.as_ref()?.turbo.as_ref().map(|t| t.wastegate_start)
    }

    /// Set the wastegate, keeping its opening range.
    pub fn set_boost_limit(&mut self, psi: f64) {
        if let Some(e) = self.engine.as_mut() {
            let old = e.peak_torque().max(50.0);
            if let Some(t) = e.turbo.as_mut() {
                let range = t.wastegate_limit - t.wastegate_start;
                t.wastegate_start = psi.max(0.0);
                t.wastegate_limit = t.wastegate_start + range.max(0.2);
            }
            self.clutch_capacity *= (e.peak_torque().max(50.0) / old).max(1.0);
        }
    }

    /// The ratio of each differential (the final drives), in device order.
    pub fn diff_ratios(&self) -> Vec<f64> {
        self.devs.iter().filter(|d| d.kind == Kind::Differential && d.wheel.is_none()).map(|d| d.ratio).collect()
    }

    /// Set the differential ratios (as `diff_ratios` lists them).
    pub fn set_diff_ratios(&mut self, r: &[f64]) {
        let mut it = r.iter();
        let mut changed = false;
        for d in self.devs.iter_mut().filter(|d| d.kind == Kind::Differential && d.wheel.is_none()) {
            if let Some(x) = it.next() {
                changed |= d.ratio != *x;
                d.ratio = *x;
            }
        }
        if changed {
            self.replan();
        }
    }

    /// Gear ratios: reverse gears (negative), neutral (0), forward gears.
    pub fn set_ratios(&mut self, ratios: Vec<f64>) {
        if !ratios.contains(&0.0) || matches!(self.gearbox, GearKind::Cvt { .. } | GearKind::None) {
            return;
        }
        self.neutral = ratios.iter().position(|r| *r == 0.0).unwrap_or(0);
        self.ratios = ratios;
        self.gear = self.gear.clamp(-(self.neutral as i32), self.top_gear());
        if let Some(g) = self.manual_gear {
            self.manual_gear = Some(g.clamp(-(self.neutral as i32), self.top_gear()));
        }
        self.ratio_now = self.ratio(self.gear);
    }

    pub fn shift(&mut self, gear: Option<i32>) {
        self.manual_gear = gear.map(|g| g.clamp(-(self.neutral as i32), self.top_gear()));
    }

    /// Overall ratio from the gearbox output to each wheel (for checks: every driven wheel should agree).
    #[allow(dead_code)]
    pub fn wheel_ratios(&self) -> Vec<f64> {
        let mut out = vec![0.0; self.driven.len()];
        fn walk(devs: &[Dev], i: usize, r: f64, out: &mut [f64], depth: usize) {
            let d = &devs[i];
            let r = r * if d.kind == Kind::Gearbox { 1.0 } else { d.ratio };
            if let Some(w) = d.wheel {
                out[w] = r;
            }
            if depth < 40 {
                d.children.iter().for_each(|c| walk(devs, c.0, r, out, depth + 1));
            }
        }
        for s in self.sources() {
            walk(&self.devs, s, 1.0, &mut out, 0);
        }
        out
    }
}
