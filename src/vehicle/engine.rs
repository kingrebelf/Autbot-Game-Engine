//! The combustion engine of a vehicle: torque curve with intake and exhaust modifiers, turbocharger,
//! supercharger and nitrous, rev limiter, idle control, stalling and the starter, coolant and oil heat, fuel, and
//! the damage that over-revving, over-torquing, overheating and leaks do.
//!
//! Parameters are the jbeam's (`mainEngine`, `turbocharger`, `supercharger`, `n2o`, the fuel tank). BeamNG
//! publishes what most of them mean but not the turbine's equations, so the turbine here is an energy balance of
//! our own, scaled so that the numbers mods use give the spool-up their efficiency tables describe:
//! exhaust power in, bearing and back-pressure losses out, a wastegate that bleeds the exhaust between
//! `wastegateStart` and `wastegateLimit`. Boost adds 6 % torque per psi times the turbo's efficiency at that
//! engine speed (the figure BeamNG gives its modders).
//!
//! Everything here is plain numbers with no allocation, stepped at the solver rate by drivetrain.rs.

use super::def::VehicleDef;
use super::jbeam::num;
use serde_json::Value;

pub const RPM: f64 = 60.0 / std::f64::consts::TAU;
/// torque gained per psi of boost at an efficiency of 1
const TORQUE_PER_PSI: f64 = 0.06;
const AMBIENT_C: f64 = 20.0;

/// A curve resampled on an even grid: one multiply to look up.
#[derive(Clone, Debug, Default)]
pub struct Curve {
    inv: f64,
    v: Vec<f64>,
}

impl Curve {
    pub fn new(points: &[(f64, f64)], n: usize) -> Curve {
        if points.is_empty() {
            return Curve::default();
        }
        let hi = points.iter().map(|p| p.0).fold(1.0, f64::max);
        let n = n.max(2);
        let step = hi / (n - 1) as f64;
        Curve { inv: 1.0 / step, v: (0..n).map(|i| interp(points, i as f64 * step)).collect() }
    }
    pub fn is_empty(&self) -> bool {
        self.v.is_empty()
    }
    #[inline]
    pub fn at(&self, x: f64) -> f64 {
        let n = self.v.len();
        if n == 0 {
            return 0.0;
        }
        let f = (x * self.inv).max(0.0);
        let i = f as usize;
        if i + 1 >= n {
            return self.v[n - 1];
        }
        let t = f - i as f64;
        self.v[i] + (self.v[i + 1] - self.v[i]) * t
    }
    pub fn max(&self) -> f64 {
        self.v.iter().copied().fold(f64::MIN, f64::max)
    }
}

/// Straight-line interpolation, flat beyond the ends.
pub fn interp(c: &[(f64, f64)], x: f64) -> f64 {
    let Some(first) = c.first() else { return 0.0 };
    if x <= first.0 {
        return first.1;
    }
    for w in c.windows(2) {
        if x <= w[1].0 {
            let t = (x - w[0].0) / (w[1].0 - w[0].0).max(1e-9);
            return w[0].1 + (w[1].1 - w[0].1) * t;
        }
    }
    c[c.len() - 1].1
}

/// A number option: finite, not FLT_MAX, and not `false` (jbeam's way to clear an option).
pub fn val(d: &Value, k: &str, def: f64) -> f64 {
    d.get(k).filter(|v| !v.is_boolean()).and_then(num).filter(|x| x.is_finite() && x.abs() < 1e30).unwrap_or(def)
}

/// Rows `[x, col1, col2...]` of a jbeam table (a header row of words is skipped), column `col` against the first.
pub fn rows(d: &Value, k: &str, col: usize) -> Vec<(f64, f64)> {
    let mut v: Vec<(f64, f64)> = d
        .get(k)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|r| { let r = r.as_array()?; Some((r.first().and_then(num)?, r.get(col).and_then(num)?)) }).collect())
        .unwrap_or_default();
    v.retain(|p| p.0.is_finite() && p.1.is_finite());
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

#[derive(Clone, Debug)]
pub struct Turbo {
    /// psi against turbine rpm
    pressure: Curve,
    max_turbine_rpm: f64,
    /// against engine rpm
    efficiency: Curve,
    exhaust: Curve,
    pub wastegate_start: f64,
    pub wastegate_limit: f64,
    max_power: f64,
    friction: f64,
    back_pressure: f64,
    inertia: f64,
    rate: f64,
    bov: bool,
    /// turbine speed, rad/s
    pub omega: f64,
    pub psi: f64,
    pub broken: bool,
}

impl Turbo {
    fn new(d: &Value) -> Option<Turbo> {
        let p = rows(d, "pressurePSI", 1);
        if p.len() < 2 {
            return None;
        }
        let start = val(d, "wastegateStart", p.last().unwrap().1).max(0.0);
        let limit = val(d, "wastegateLimit", start + 1.0).max(start + 0.2);
        let mut eff = rows(d, "engineDef", 1);
        let mut exh = rows(d, "engineDef", 2);
        if eff.is_empty() {
            eff = vec![(0.0, 0.0), (2000.0, 0.7), (4000.0, 1.0), (9000.0, 0.8)];
            exh = vec![(0.0, 0.0), (2000.0, 0.4), (5000.0, 1.0), (9000.0, 1.0)];
        }
        Some(Turbo {
            max_turbine_rpm: p.last().unwrap().0,
            pressure: Curve::new(&p, 128),
            efficiency: Curve::new(&eff, 128),
            exhaust: Curve::new(&exh, 128),
            wastegate_start: start,
            wastegate_limit: limit,
            max_power: val(d, "maxExhaustPower", 20000.0).max(100.0),
            friction: val(d, "frictionCoef", 25.0).max(1.0),
            back_pressure: val(d, "backPressureCoef", 0.00005).clamp(0.0, 0.01),
            inertia: val(d, "inertia", 4.0).max(0.5) * 2.0e-5,
            rate: val(d, "pressureRatePSI", 30.0).max(1.0),
            bov: d.get("bovEnabled").and_then(Value::as_bool).unwrap_or(true),
            omega: 0.0,
            psi: 0.0,
            broken: false,
        })
    }

    /// Exhaust power reaching the turbine less what it loses, W, at turbine speed `w` and boost `psi`.
    #[inline]
    fn net_power(&self, w: f64, psi: f64, rpm: f64, load: f64) -> f64 {
        // the gas follows the air the engine breathes: more of it with boost
        let flow = (14.7 + psi.max(-3.5)) / (14.7 + self.wastegate_limit);
        let gate = ((psi - self.wastegate_start) / (self.wastegate_limit - self.wastegate_start)).clamp(0.0, 1.0);
        let p_in = self.max_power * self.exhaust.at(rpm) * (0.1 + 0.8 * load) * load * flow * (1.0 - gate);
        p_in - self.friction * 0.0074 * w - self.back_pressure * 0.4 * w * w
    }

    fn step(&mut self, h: f64, rpm: f64, load: f64, throttle: f64) {
        if self.broken {
            self.psi += (0.0 - self.psi).clamp(-self.rate * h, self.rate * h);
            self.omega *= 1.0 - 2.0 * h;
            return;
        }
        let w = self.omega.max(50.0);
        self.omega = (w + self.net_power(w, self.psi, rpm, load) / (self.inertia * w) * h).clamp(0.0, self.max_turbine_rpm / RPM);
        // the compressor makes pressure; the throttle plate lets it into the engine, and a closed one dumps it
        // through the blow-off valve (or, without one, back through the compressor, which brakes the turbine)
        let made = self.pressure.at(self.omega * RPM);
        let target = if throttle > 0.03 { made } else { made.min(0.0) };
        if throttle <= 0.03 && !self.bov && made > 1.0 {
            self.omega *= 1.0 - 1.5 * h;
        }
        let rate = if target < self.psi { self.rate * 3.0 } else { self.rate };
        self.psi += (target - self.psi).clamp(-rate * h, rate * h);
    }

    /// The boost it settles at with full throttle held at `rpm`.
    fn steady_psi(&self, rpm: f64) -> f64 {
        let (mut lo, mut hi) = (0.0, self.max_turbine_rpm / RPM);
        if self.broken {
            return 0.0;
        }
        for _ in 0..40 {
            let w = 0.5 * (lo + hi);
            if self.net_power(w, self.pressure.at(w * RPM), rpm, 1.0) > 0.0 { lo = w } else { hi = w }
        }
        self.pressure.at(lo * RPM)
    }
}

#[derive(Clone, Debug)]
pub struct Supercharger {
    ratio: f64,
    pressure: Curve,
    /// crank torque it takes, against its own rpm
    loss: Curve,
    engage_rpm: f64,
    rate: f64,
    pub psi: f64,
}

impl Supercharger {
    fn new(d: &Value) -> Option<Supercharger> {
        let p = rows(d, "pressurePSI", 1);
        if p.len() < 2 {
            return None;
        }
        Some(Supercharger {
            ratio: val(d, "gearRatio", 1.0).max(0.01),
            pressure: Curve::new(&p, 128),
            loss: Curve::new(&rows(d, "crankLoss", 1), 128),
            engage_rpm: val(d, "clutchEngageRPM", 0.0),
            rate: val(d, "pressureRatePSI", 50.0).max(1.0),
            psi: 0.0,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Nitrous {
    /// W
    pub power: f64,
    cut_in_rpm: f64,
    min_gear: i32,
    /// kg
    pub capacity: f64,
    pub left: f64,
    /// the driver has armed it: it sprays at full throttle above the cut-in speed
    pub armed: bool,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Limiter {
    None,
    /// ignition cut for a set time each time the limit is reached
    Time(f64),
    /// cut until the engine has dropped this many rpm
    Drop(f64),
    /// torque fades out over this many rpm
    Soft(f64),
}

/// Heat, W, J/K and degrees C.
#[derive(Clone, Debug)]
pub struct Thermal {
    pub on: bool,
    pub block: f64,
    pub coolant: f64,
    pub oil: f64,
    block_cap: f64,
    oil_cap: f64,
    air_cooling: f64,
    /// litres, as built and now
    pub coolant_volume: f64,
    pub coolant_left: f64,
    pub oil_volume: f64,
    pub oil_left: f64,
    radiator_wk: f64,
    fan_speed: f64,
    fan_temp: f64,
    thermostat: f64,
    wall_limit: f64,
    pub radiator_leak: bool,
    pub oil_leak: bool,
}

/// What is broken. The engine's torque is multiplied by `power()`.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct EngineDamage {
    pub over_rev: f64,
    pub over_torque: f64,
    pub head_gasket: f64,
    pub piston_rings: f64,
    pub head_gasket_blown: bool,
    pub piston_rings_damaged: bool,
    /// valves, rods or a dry sump: it will not turn again
    pub seized: bool,
    /// deformed block, intake: a rougher engine (friction multiplier - 1)
    pub knocks: f64,
}

#[derive(Clone, Debug)]
pub struct Engine {
    /// engine speed, rad/s
    pub omega: f64,
    pub curve_points: Vec<(f64, f64)>,
    curve: Curve,
    pub idle_rpm: f64,
    /// the rev limit
    pub limit_rpm: f64,
    /// past this it hurts itself
    pub safe_rpm: f64,
    limiter: Limiter,
    cut: f64,
    dropping: bool,
    pub inertia: f64,
    pub friction: f64,
    pub dyn_friction: f64,
    pub engine_brake: f64,
    pub turbo: Option<Turbo>,
    pub sc: Option<Supercharger>,
    pub n2o: Option<Nitrous>,
    pub ignition: bool,
    pub running: bool,
    crank_time: f64,
    /// restart by itself this long after a stall (automatic gearbox mode)
    stalled_for: f64,
    pub thermal: Thermal,
    burn_eff: Vec<(f64, f64)>,
    /// J per litre
    fuel_energy: f64,
    /// litres
    pub fuel_capacity: f64,
    pub fuel: f64,
    pub has_tank: bool,
    pub tank_leak: bool,
    max_torque_rating: f64,
    max_over_torque: f64,
    max_over_rev: f64,
    gasket_limit: f64,
    rings_limit: f64,
    pub damage: EngineDamage,
    /// combustion torque and heat since the last `slow` call (J)
    work: f64,
    burnt: f64,
    pub load: f64,
    pub torque_now: f64,
    /// from the game's settings
    pub cfg_damage: bool,
    pub cfg_fuel: bool,
    pub cfg_stall: bool,
}

impl Engine {
    pub fn new(ed: &Value, d: &VehicleDef) -> Engine {
        let sec = |k: &str| d.sections.get(k).cloned().unwrap_or(Value::Null);
        let base = {
            let b = rows(ed, "torque", 1);
            if b.is_empty() { vec![(0.0, 0.0), (1000.0, 150.0), (3000.0, 220.0), (5000.0, 230.0), (6500.0, 190.0)] } else { b }
        };
        // torqueModMult* tables multiply, torqueMod* tables add
        let (mut add, mut mul) = (vec![], vec![]);
        if let Some(m) = ed.as_object() {
            for k in m.keys() {
                if let Some(rest) = k.strip_prefix("torqueMod") {
                    let r = rows(ed, k, 1);
                    if r.len() >= 2 {
                        if rest.starts_with("Mult") { mul.push(r) } else { add.push(r) }
                    }
                }
            }
        }
        let curve_points: Vec<(f64, f64)> = if add.is_empty() && mul.is_empty() {
            base
        } else {
            let mut xs: Vec<f64> = base.iter().chain(add.iter().flatten()).chain(mul.iter().flatten()).map(|p| p.0).collect();
            xs.sort_by(f64::total_cmp);
            xs.dedup();
            xs.into_iter().map(|x| (x, interp(&base, x) * mul.iter().map(|m| interp(m, x)).product::<f64>() + add.iter().map(|a| interp(a, x)).sum::<f64>())).collect()
        };
        let idle_rpm = val(ed, "idleRPM", 800.0).max(100.0);
        let safe = val(ed, "maxRPM", curve_points.last().map(|c| c.0).unwrap_or(6500.0)).max(idle_rpm + 500.0);
        let has_limiter = ed.get("hasRevLimiter").and_then(Value::as_bool).unwrap_or(true);
        let limit_rpm = if has_limiter { val(ed, "revLimiterRPM", safe).clamp(idle_rpm + 500.0, safe) } else { safe };
        let limiter = if !has_limiter {
            Limiter::None
        } else {
            match ed.get("revLimiterType").and_then(Value::as_str).unwrap_or("timeBased") {
                "rpmDrop" => Limiter::Drop(val(ed, "revLimiterRPMDrop", 200.0).max(10.0)),
                "soft" => Limiter::Soft((val(ed, "revLimiterMaxRPM", limit_rpm * 1.02) - limit_rpm).max(50.0)),
                _ => Limiter::Time(val(ed, "revLimiterCutTime", 0.1).clamp(0.0, 1.0)),
            }
        };
        let induct = |key: &str| ed.get(key).and_then(Value::as_str).map(|n| sec(n)).filter(|v| v.is_object());
        let turbo = induct("turbocharger").and_then(|t| Turbo::new(&t));
        let sc = induct("supercharger").and_then(|t| Supercharger::new(&t));
        // tanks: fuel for this engine, and the nitrous bottle
        let stores: Vec<(String, Value)> = d.sections.get("energyStorage").and_then(Value::as_array).map(|a| a.iter().map(|r| (r["type"].as_str().unwrap_or("").to_string(), sec(r["name"].as_str().unwrap_or("")))).collect()).unwrap_or_default();
        let tank = stores.iter().find(|(t, _)| t == "fuelTank").map(|s| s.1.clone());
        let bottle = stores.iter().find(|(t, _)| t.starts_with("n2o")).map(|s| s.1.clone());
        let n2o = induct("nitrousOxideInjection").and_then(|n| {
            let p = val(&n, "addedPower", 0.0) * 1000.0;
            let cap = bottle.as_ref().map(|b| val(b, "capacity", 10.0)).unwrap_or(10.0) * 0.75;
            (p > 0.0).then(|| Nitrous { power: p, cut_in_rpm: val(&n, "cutInRPM", 3000.0), min_gear: val(&n, "minimumGear", 1.0) as i32, capacity: cap, left: cap, armed: false, active: false })
        });
        let fuel_type = ed.get("requiredEnergyType").and_then(Value::as_str).unwrap_or("gasoline").to_string();
        let fuel_capacity = tank.as_ref().map(|t| val(t, "fuelCapacity", 60.0)).unwrap_or(60.0).max(1.0);
        let fuel = tank.as_ref().map(|t| val(t, "startingFuelCapacity", fuel_capacity)).unwrap_or(fuel_capacity).clamp(0.0, fuel_capacity);
        let mut burn_eff = rows(ed, "burnEfficiency", 1);
        if burn_eff.is_empty() {
            let x = val(ed, "burnEfficiency", 0.0);
            burn_eff = if x > 0.0 { vec![(0.0, x)] } else { vec![(0.0, 0.15), (0.05, 0.3), (0.5, 0.4), (1.0, 0.32)] };
        }
        let iron = ed.get("engineBlockMaterial").and_then(Value::as_str) == Some("iron");
        let coolant = val(ed, "coolantVolume", 8.0).max(0.5);
        let oil = val(ed, "oilVolume", 5.0).max(0.5);
        let mut e = Engine {
            omega: idle_rpm / RPM,
            curve: Curve::new(&curve_points, 256),
            curve_points,
            idle_rpm,
            limit_rpm,
            safe_rpm: safe,
            limiter,
            cut: 0.0,
            dropping: false,
            inertia: val(ed, "inertia", 0.15).max(0.02),
            friction: val(ed, "friction", 10.0).max(0.0),
            dyn_friction: val(ed, "dynamicFriction", 0.02).max(0.0),
            engine_brake: val(ed, "engineBrakeTorque", 40.0).max(0.0),
            turbo,
            sc,
            n2o,
            ignition: true,
            running: true,
            crank_time: 0.0,
            stalled_for: 0.0,
            thermal: Thermal {
                on: ed.get("thermalsEnabled").and_then(Value::as_bool).unwrap_or(false),
                // a car is handed over warm, as BeamNG spawns it
                block: 88.0,
                coolant: 85.0,
                oil: 85.0,
                block_cap: if iron { 110.0 * 460.0 } else { 70.0 * 900.0 },
                oil_cap: 1700.0,
                air_cooling: val(ed, "engineBlockAirCoolingEfficiency", 30.0).max(0.0),
                coolant_volume: coolant,
                coolant_left: coolant,
                oil_volume: oil,
                oil_left: oil,
                radiator_wk: val(ed, "radiatorArea", 0.3).max(0.0) * val(ed, "radiatorEffectiveness", 10000.0).max(0.0),
                fan_speed: val(ed, "radiatorFanMaxAirSpeed", 2.5).max(0.0),
                fan_temp: val(ed, "radiatorFanTemperature", 100.0),
                thermostat: val(ed, "thermostatTemperature", 85.0),
                wall_limit: val(ed, "cylinderWallTemperatureDamageThreshold", 150.0).max(100.0),
                radiator_leak: false,
                oil_leak: false,
            },
            burn_eff,
            fuel_energy: if fuel_type == "diesel" { 38.6e6 } else { 34.2e6 },
            fuel_capacity,
            fuel,
            has_tank: tank.is_some(),
            tank_leak: false,
            max_torque_rating: val(ed, "maxTorqueRating", f64::INFINITY),
            max_over_torque: val(ed, "maxOverTorqueDamage", 300.0).max(1.0),
            max_over_rev: val(ed, "maxOverRevDamage", 1500.0).max(1.0),
            gasket_limit: val(ed, "headGasketDamageThreshold", 1.5e6).max(1.0),
            rings_limit: val(ed, "pistonRingDamageThreshold", 1.5e6).max(1.0),
            damage: EngineDamage::default(),
            work: 0.0,
            burnt: 0.0,
            load: 0.0,
            torque_now: 0.0,
            cfg_damage: false,
            cfg_fuel: false,
            cfg_stall: true,
        };
        // a stock long block that is not in the mod (forged internals the turbo parts count on) leaves the
        // basic engine's torque rating: raise it to what this build makes, or the engine would blow for want of
        // a part nobody could see
        if d.missing.iter().any(|m| m.contains("internals")) {
            let peak = (0..80).map(|i| e.full_torque(i as f64 * e.limit_rpm / 79.0)).fold(0.0, f64::max);
            e.max_torque_rating = e.max_torque_rating.max(peak * 1.15);
        }
        e
    }

    pub fn set_curve(&mut self, pts: Vec<(f64, f64)>) {
        self.curve = Curve::new(&pts, 256);
        self.curve_points = pts;
    }

    pub fn torque_at(&self, rpm: f64) -> f64 {
        self.curve.at(rpm)
    }

    /// Torque multiplier for the boost there is now.
    fn boost_factor(&self, rpm: f64) -> f64 {
        let mut k = 1.0;
        if let Some(t) = &self.turbo {
            k += TORQUE_PER_PSI * t.psi * t.efficiency.at(rpm);
        }
        if let Some(s) = &self.sc {
            k += TORQUE_PER_PSI * s.psi;
        }
        k.max(0.05)
    }

    /// Flywheel torque at full throttle held at `rpm` with the boost settled (no nitrous), N m: what a
    /// dynamometer shows.
    pub fn full_torque(&self, rpm: f64) -> f64 {
        let mut k = 1.0;
        if let Some(t) = &self.turbo {
            k += TORQUE_PER_PSI * t.steady_psi(rpm) * t.efficiency.at(rpm);
        }
        let mut loss = 0.0;
        if let Some(s) = &self.sc {
            if rpm >= s.engage_rpm {
                k += TORQUE_PER_PSI * s.pressure.at(rpm * s.ratio);
                loss = s.loss.at(rpm * s.ratio).max(0.0);
            }
        }
        self.curve.at(rpm) * k - loss - self.friction - self.dyn_friction * rpm / RPM
    }

    /// The boost full throttle settles at, psi.
    pub fn full_boost(&self, rpm: f64) -> f64 {
        self.turbo.as_ref().map(|t| t.steady_psi(rpm)).unwrap_or(0.0) + self.sc.as_ref().map(|s| s.pressure.at(rpm * s.ratio)).unwrap_or(0.0)
    }

    /// Largest torque it can put on the clutch.
    pub fn peak_torque(&self) -> f64 {
        (0..64).map(|i| self.full_torque(self.limit_rpm * i as f64 / 63.0)).fold(0.0, f64::max)
    }

    pub fn boost_psi(&self) -> f64 {
        self.turbo.as_ref().map(|t| t.psi).unwrap_or(0.0) + self.sc.as_ref().map(|s| s.psi).unwrap_or(0.0)
    }

    pub fn power_factor(&self) -> f64 {
        let d = &self.damage;
        if d.seized {
            return 0.0;
        }
        (if d.head_gasket_blown { 0.75 } else { 1.0 }) * (if d.piston_rings_damaged { 0.8 } else { 1.0 })
    }

    /// The torque on the crankshaft this step (N m, before what the clutch takes).
    #[inline]
    pub fn torque(&mut self, h: f64, throttle: f64, gear: i32) -> f64 {
        let w = self.omega;
        let rpm = w * RPM;
        if self.damage.seized {
            // locked solid: whatever stops it
            self.load = 0.0;
            self.torque_now = 0.0;
            return -w * self.inertia / h * 0.5;
        }
        let fr = (self.friction + self.dyn_friction * w.abs()) * (1.0 + self.damage.knocks);
        // friction can stop the crank, not turn it backwards
        let drag = |t: f64| t.min(w.abs() * self.inertia / h) * w.signum();
        if !self.running {
            self.load = 0.0;
            let mut t = -drag(fr + self.engine_brake * 0.5);
            if self.crank_time > 0.0 {
                // the starter turns it at about 250 rpm
                self.crank_time -= h;
                t += ((280.0 - rpm) * 1.2).clamp(0.0, 160.0) + fr;
                let has_fuel = !self.cfg_fuel || self.fuel > 0.0;
                if rpm > 200.0 && self.crank_time < 0.35 && self.ignition && has_fuel {
                    self.running = true;
                    self.stalled_for = 0.0;
                }
            } else if self.ignition && rpm > self.idle_rpm * 0.6 && (!self.cfg_fuel || self.fuel > 0.0) {
                // bump started
                self.running = true;
            }
            self.torque_now = t;
            if let Some(tb) = self.turbo.as_mut() {
                tb.step(h, rpm.max(0.0), 0.0, 0.0);
            }
            return t;
        }
        if !self.ignition || (self.cfg_fuel && self.fuel <= 0.0) || (self.cfg_stall && rpm < (self.idle_rpm * 0.3).clamp(150.0, 220.0)) {
            self.running = false;
            self.stalled_for = 0.0;
        }
        // idle: enough throttle to carry the friction, more as the speed sags
        let full = (self.curve.at(rpm) * self.boost_factor(rpm)).max(1.0);
        let err = (self.idle_rpm - rpm) / self.idle_rpm;
        let idle = if err > -0.25 { (fr / full * (1.0 + 4.0 * err) + 0.8 * err).clamp(0.0, 0.5) } else { 0.0 };
        let mut load = throttle.max(idle);
        // rev limiter
        if self.cut > 0.0 {
            self.cut -= h;
            load = 0.0;
        }
        match self.limiter {
            Limiter::None => {}
            Limiter::Time(t) => {
                if rpm >= self.limit_rpm && self.cut <= 0.0 {
                    self.cut = t.max(h);
                    load = 0.0;
                }
            }
            Limiter::Drop(d) => {
                if rpm >= self.limit_rpm {
                    self.dropping = true;
                } else if rpm < self.limit_rpm - d {
                    self.dropping = false;
                }
                if self.dropping {
                    load = 0.0;
                }
            }
            Limiter::Soft(range) => load *= (1.0 - (rpm - self.limit_rpm) / range).clamp(0.0, 1.0),
        }
        self.load = load;
        // forced induction
        let mut sc_loss = 0.0;
        if let Some(t) = self.turbo.as_mut() {
            t.step(h, rpm, load, throttle);
        }
        if let Some(s) = self.sc.as_mut() {
            let on = rpm >= s.engage_rpm;
            let target = if on { s.pressure.at(rpm * s.ratio) * (0.15 + 0.85 * load) } else { 0.0 };
            s.psi += (target - s.psi).clamp(-s.rate * h, s.rate * h);
            sc_loss = if on { s.loss.at(rpm * s.ratio).max(0.0) * (0.25 + 0.75 * load) } else { 0.0 };
        }
        let mut comb = self.curve.at(rpm) * self.boost_factor(rpm) * load * self.power_factor();
        if let Some(n) = self.n2o.as_mut() {
            n.active = n.armed && n.left > 0.0 && throttle > 0.95 && load > 0.95 && rpm > n.cut_in_rpm && gear >= n.min_gear;
            if n.active {
                comb += n.power / w.max(50.0);
                // about 0.9 g/s for each kilowatt added
                n.left = (n.left - n.power * 0.9e-6 * h).max(0.0);
            }
        }
        // closed throttle: pumping losses hold it back, less near idle
        let pump = self.engine_brake * (1.0 - load) * ((rpm - self.idle_rpm) / self.idle_rpm).clamp(0.0, 1.0);
        let p = comb * w.max(0.0) * h;
        self.work += p;
        self.burnt += p / interp(&self.burn_eff, load).max(0.05);
        if self.cfg_damage {
            if comb > self.max_torque_rating {
                self.damage.over_torque += (comb - self.max_torque_rating) * h;
                if self.damage.over_torque > self.max_over_torque {
                    self.damage.seized = true;
                }
            }
            if rpm > self.safe_rpm * 1.01 {
                self.damage.over_rev += (rpm - self.safe_rpm) * h;
                if self.damage.over_rev > self.max_over_rev {
                    self.damage.seized = true;
                }
            }
        }
        let t = comb - drag(fr + pump + sc_loss);
        self.torque_now = t;
        t
    }

    /// Turn the key: `on` starts the engine (the starter runs for a second), off stops it.
    pub fn key(&mut self, on: bool) {
        self.ignition = on;
        if on && !self.running {
            self.crank_time = 1.0;
        }
    }

    /// Once a frame: heat, fuel, leaks, restarting after a stall. `speed` in m/s.
    pub fn slow(&mut self, dt: f64, speed: f64, auto_restart: bool) {
        if dt <= 0.0 {
            return;
        }
        if !self.running && self.ignition && auto_restart && !self.damage.seized {
            self.stalled_for += dt;
            if self.stalled_for > 0.5 && self.crank_time <= 0.0 {
                self.crank_time = 1.0;
                self.stalled_for = 0.0;
            }
        }
        let (work, burnt) = (std::mem::take(&mut self.work), std::mem::take(&mut self.burnt));
        if self.cfg_fuel {
            self.fuel = (self.fuel - burnt / self.fuel_energy - if self.tank_leak { 0.15 * dt } else { 0.0 }).max(0.0);
        }
        let t = &mut self.thermal;
        if !t.on {
            return;
        }
        // a quarter of the fuel's heat goes into the metal; the rest is work and exhaust
        let q = burnt * 0.25 + (burnt - work).max(0.0) * 0.02;
        let cool_cap = (t.coolant_left * 3900.0).max(200.0);
        let full = (t.coolant_left / t.coolant_volume).clamp(0.0, 1.0);
        let q_bc = (9000.0 * full * (t.block - t.coolant)) * dt;
        let q_bo = (900.0 * (t.oil_left / t.oil_volume).clamp(0.05, 1.0) * (t.block - t.oil)) * dt;
        let lim = |q: f64, d: f64, c: f64| q.clamp(-d.abs() * c * 0.5, d.abs() * c * 0.5);
        let q_bc = lim(q_bc, t.block - t.coolant, cool_cap.min(t.block_cap));
        let q_bo = lim(q_bo, t.block - t.oil, (t.oil_left * t.oil_cap).max(100.0).min(t.block_cap));
        let air = speed.abs().max(if t.coolant > t.fan_temp - 5.0 { t.fan_speed } else { 0.3 });
        let open = ((t.coolant - t.thermostat) / 8.0).clamp(0.02, 1.0);
        let q_rad = t.radiator_wk * full * open * (air / (air + 10.0)) * (t.coolant - AMBIENT_C).max(0.0) * dt;
        let q_air = t.air_cooling * (1.0 + speed.abs() * 0.1) * (t.block - AMBIENT_C) * dt;
        t.block += (q - q_bc - q_bo - q_air) / t.block_cap;
        t.coolant += (q_bc - q_rad.min(cool_cap * 20.0 * dt.max(0.01))) / cool_cap;
        t.oil += (q_bo - 12.0 * (t.oil - AMBIENT_C) * dt) / (t.oil_left * t.oil_cap).max(100.0);
        // leaks, and boiling over
        if t.radiator_leak {
            t.coolant_left = (t.coolant_left - 0.25 * dt).max(0.0);
        }
        if t.coolant > 122.0 {
            t.coolant_left = (t.coolant_left - (t.coolant - 122.0) * 0.02 * dt).max(0.0);
            t.coolant = t.coolant.min(135.0);
        }
        if self.damage.head_gasket_blown {
            t.coolant_left = (t.coolant_left - 0.03 * dt).max(0.0);
        }
        if t.oil_leak {
            t.oil_left = (t.oil_left - 0.12 * dt).max(0.0);
        }
        if self.cfg_damage && self.running {
            let wall = t.block + burnt / dt * 4.0e-5;
            let over = (wall - t.wall_limit).max(0.0) * 5000.0 * dt;
            let d = &mut self.damage;
            d.head_gasket += over;
            d.piston_rings += over * 0.6;
            d.head_gasket_blown |= d.head_gasket > self.gasket_limit;
            d.piston_rings_damaged |= d.piston_rings > self.rings_limit;
            if t.block > t.wall_limit + 60.0 || (t.oil_left < t.oil_volume * 0.08 && self.omega * RPM > self.idle_rpm * 1.5) {
                d.knocks += dt * 0.25;
                if d.knocks > 3.0 {
                    d.seized = true;
                }
            }
        }
    }

    /// Whole, full and warm again.
    pub fn repair(&mut self) {
        self.damage = EngineDamage::default();
        let t = &mut self.thermal;
        (t.block, t.coolant, t.oil) = (88.0, 85.0, 85.0);
        (t.coolant_left, t.oil_left) = (t.coolant_volume, t.oil_volume);
        (t.radiator_leak, t.oil_leak, self.tank_leak) = (false, false, false);
        if let Some(tb) = self.turbo.as_mut() {
            (tb.broken, tb.omega, tb.psi) = (false, 0.0, 0.0);
        }
        if let Some(n) = self.n2o.as_mut() {
            n.left = n.capacity;
        }
        self.fuel = self.fuel.max(self.fuel_capacity * 0.5);
        self.running = self.ignition;
        self.omega = if self.running { self.idle_rpm / RPM } else { 0.0 };
        (self.cut, self.crank_time, self.stalled_for, self.dropping) = (0.0, 0.0, 0.0, false);
    }
}

/// An electric motor: the torque its table gives, regenerative braking when the throttle is closed.
#[derive(Clone, Debug)]
pub struct Motor {
    pub omega: f64,
    curve: Curve,
    max_rpm: f64,
    pub inertia: f64,
    friction: f64,
    dyn_friction: f64,
    regen_torque: f64,
    regen_power: f64,
    pub load: f64,
}

impl Motor {
    pub fn new(d: &Value) -> Motor {
        let mut c = rows(d, "torque", 1);
        if c.is_empty() {
            c = vec![(0.0, 300.0), (4500.0, 300.0), (9000.0, 150.0), (14000.0, 60.0)];
        }
        let peak = c.iter().map(|p| p.1).fold(0.0, f64::max);
        let power = c.iter().map(|p| p.0 / RPM * p.1).fold(0.0, f64::max);
        Motor {
            omega: 0.0,
            max_rpm: val(d, "maxRPM", c.last().unwrap().0).max(100.0),
            curve: Curve::new(&c, 128),
            inertia: val(d, "inertia", 0.05).max(0.02),
            friction: val(d, "friction", 2.0).max(0.0),
            dyn_friction: val(d, "dynamicFriction", 0.0005).max(0.0),
            regen_torque: val(d, "maxRegenTorque", peak * 0.35).max(0.0),
            regen_power: val(d, "maxRegenPower", power / 1000.0 * 0.4).max(0.0) * 1000.0,
            load: 0.0,
        }
    }
    pub fn peak_torque(&self) -> f64 {
        self.curve.max().max(0.0)
    }
    pub fn full_torque(&self, rpm: f64) -> f64 {
        if rpm > self.max_rpm { 0.0 } else { self.curve.at(rpm) }
    }
    /// Torque at the shaft; `dir` is -1 in reverse, `brake` the pedal (it asks for more regeneration).
    #[inline]
    pub fn torque(&mut self, h: f64, throttle: f64, brake: f64, dir: f64) -> f64 {
        let w = self.omega;
        let rpm = w.abs() * RPM;
        let drive = self.full_torque(rpm) * throttle * dir;
        let ask = if throttle < 0.02 { (0.35 + brake).min(1.0) } else { 0.0 };
        // regeneration fades out at walking pace and is limited by power
        let regen = (self.regen_torque * ask * (rpm / 300.0).min(1.0)).min(self.regen_power / w.abs().max(1.0));
        let hold: f64 = (regen + self.friction + self.dyn_friction * w.abs()).min(w.abs() * self.inertia / h);
        self.load = throttle - ask * (regen > 1.0) as i32 as f64;
        drive - hold * w.signum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn turbo_engine() -> Engine {
        let mut d = VehicleDef::default();
        d.sections.insert("turbocharger".into(), json!({"wastegateStart": 8, "wastegateLimit": 9, "maxExhaustPower": 30000, "backPressureCoef": 0.00006, "frictionCoef": 40, "inertia": 5, "pressureRatePSI": 35,
            "pressurePSI": [[0, -3.5], [30000, 1], [60000, 4], [90000, 8], [150000, 11], [200000, 13]],
            "engineDef": [[0, 0, 0], [1400, 0.6, 0.2], [3000, 0.95, 0.8], [6000, 0.9, 1.0], [9000, 0.6, 1.0]]}));
        Engine::new(&json!({"torque": [["rpm", "torque"], [0, 0], [1000, 200], [4000, 300], [7000, 250]], "idleRPM": 800, "maxRPM": 7500, "revLimiterRPM": 7000, "revLimiterCutTime": 0.1, "inertia": 0.15, "friction": 15, "dynamicFriction": 0.02, "turbocharger": "turbocharger",
            "torqueModIntake": [["rpm", "torque"], [0, 0], [4000, 10], [7000, 20]], "torqueModMultExhaust": [["rpm", "m"], [0, 1], [7000, 1.1]], "thermalsEnabled": true, "maxTorqueRating": 600, "maxOverTorqueDamage": 100, "maxOverRevDamage": 500}), &d)
    }

    #[test]
    fn modifiers_change_the_curve() {
        let e = turbo_engine();
        assert!((e.torque_at(7000.0) - (250.0 * 1.1 + 20.0)).abs() < 3.0, "{}", e.torque_at(7000.0));
        assert!((e.torque_at(4000.0) - (300.0 * (1.0 + 0.1 * 4.0 / 7.0) + 10.0)).abs() < 3.0, "{}", e.torque_at(4000.0));
    }

    #[test]
    fn boost_lags_and_the_wastegate_holds_it() {
        let mut e = turbo_engine();
        let h = 1.0 / 2000.0;
        let hold = |e: &mut Engine, rpm: f64, thr: f64, secs: f64| {
            let mut out = vec![];
            for _ in 0..(secs / h) as usize {
                e.omega = rpm / RPM;
                let t = e.torque(h, thr, 3);
                out.push((e.boost_psi(), t));
            }
            out
        };
        hold(&mut e, 4000.0, 0.0, 1.0);
        let run = hold(&mut e, 4000.0, 1.0, 5.0);
        let end = run.last().unwrap().0;
        let t90 = run.iter().position(|r| r.0 > end * 0.9).unwrap() as f64 * h;
        println!("boost at 4000 rpm: {end:.2} psi, 90 % after {t90:.2} s; torque {:.0} -> {:.0} N m", run[10].1, run.last().unwrap().1);
        assert!(end > 7.8 && end < 9.0, "held by the wastegate: {end}");
        assert!(t90 > 0.15 && t90 < 3.0, "lag {t90}");
        assert!(run.last().unwrap().1 > run[10].1 * 1.3);
        assert!((e.full_torque(4000.0) - run.last().unwrap().1).abs() < 10.0, "the dyno curve is what it settles at");
        // off the throttle the boost goes at once
        let off = hold(&mut e, 4000.0, 0.0, 0.4);
        assert!(off.last().unwrap().0 < 0.5);
        // low revs: little boost
        assert!(e.full_boost(1400.0) < e.full_boost(4000.0));
    }

    #[test]
    fn limiter_stall_starter_and_damage() {
        let mut e = turbo_engine();
        e.cfg_damage = true;
        let h = 1.0 / 2000.0;
        // free revving at full throttle bounces off the limiter
        let mut top: f64 = 0.0;
        let mut low = f64::MAX;
        for i in 0..8000 {
            let t = e.torque(h, 1.0, 0);
            e.omega += t / e.inertia * h;
            top = top.max(e.omega * RPM);
            if i > 4000 {
                low = low.min(e.omega * RPM);
            }
        }
        println!("limiter 7000: {low:.0} to {top:.0} rpm");
        assert!(top < 7150.0 && low > 5000.0 && low < 6950.0);
        assert!(!e.damage.seized);
        // it idles
        for _ in 0..8000 {
            let t = e.torque(h, 0.0, 0);
            e.omega += t / e.inertia * h;
        }
        assert!((e.omega * RPM - 800.0).abs() < 80.0, "idles at {}", e.omega * RPM);
        // held too slow it stalls, and the key starts it
        e.omega = 100.0 / RPM;
        e.torque(h, 0.0, 1);
        assert!(!e.running);
        e.omega = 0.0;
        e.key(true);
        for _ in 0..4000 {
            let t = e.torque(h, 0.0, 0);
            e.omega = (e.omega + t / e.inertia * h).max(0.0);
        }
        assert!(e.running && e.omega * RPM > 600.0, "started: {}", e.omega * RPM);
        // spun past its safe speed by the wheels it breaks
        for _ in 0..4000 {
            e.omega = 8200.0 / RPM;
            e.torque(h, 0.0, 2);
        }
        assert!(e.damage.seized);
        e.repair();
        assert!(e.running && !e.damage.seized);
    }

    #[test]
    fn heat_radiator_and_leak() {
        let mut e = turbo_engine();
        e.cfg_damage = true;
        let h = 1.0 / 2000.0;
        let drive = |e: &mut Engine, rpm: f64, thr: f64, speed: f64, secs: f64| {
            for i in 0..(secs / h) as usize {
                e.omega = rpm / RPM;
                e.torque(h, thr, 4);
                if i % 33 == 0 {
                    e.slow(33.0 * h, speed, false);
                }
            }
        };
        drive(&mut e, 5500.0, 1.0, 45.0, 90.0);
        println!("90 s flat out at 45 m/s: coolant {:.0} C, block {:.0} C, oil {:.0} C", e.thermal.coolant, e.thermal.block, e.thermal.oil);
        assert!(e.thermal.coolant > 80.0 && e.thermal.coolant < 118.0);
        assert!(!e.damage.head_gasket_blown);
        e.thermal.radiator_leak = true;
        drive(&mut e, 5500.0, 1.0, 45.0, 120.0);
        println!("leaking 2 min: coolant left {:.1} l, block {:.0} C, {:?}", e.thermal.coolant_left, e.thermal.block, e.damage);
        assert!(e.thermal.coolant_left < 1.0);
        assert!(e.damage.head_gasket_blown);
    }
}
