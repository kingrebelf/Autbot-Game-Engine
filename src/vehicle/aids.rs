//! Brakes and driving aids, run at the solver's rate so that stopping distance does not depend on the frame
//! rate: the brake's pressure delay, heat and fade; anti-lock brakes per wheel; stability control (a yaw-rate
//! reference from steering and speed, braking one wheel); traction control (engine cut and brake).
//!
//! The controllers sample at [`HZ`] like a car's, and the wheels' brake torque comes from
//! [`brake_torque`], used by the soft body and the rigid level alike.

use super::def::WheelDef;
use super::jbeam::num;
use super::drivetrain::Applied;
use super::sim::{PhysicsCfg, Wheel};
use serde_json::{Map, Value};

/// Control rate of ABS, ESC and TCS.
pub const HZ: f64 = 250.0;
const AMBIENT_C: f64 = 20.0;

/// Brake and tyre options of a wheel row (`pressureWheels`), with the documented defaults.
#[derive(Clone, Debug)]
pub struct BrakeDef {
    /// the mod's `enableABS`; None: the row does not say
    pub abs: Option<bool>,
    pub abs_slip: f64,
    /// pedal position of the knee, and how much of the rate is left beyond it
    pub input_split: f64,
    pub split_coef: f64,
    pub in_delay: f64,
    pub out_delay: f64,
    pub thermals: bool,
    pub mass: f64,
    pub diameter: f64,
    pub venting: f64,
    /// J/(kg K)
    pub heat: f64,
    pub drum: bool,
    pub vented: bool,
    pub pad: Pad,
}

impl Default for BrakeDef {
    fn default() -> Self {
        BrakeDef { abs: None, abs_slip: 0.18, input_split: 1.0, split_coef: 1.0, in_delay: 0.04, out_delay: 0.04, thermals: false, mass: 10.0, diameter: 0.35, venting: 1.0, heat: 480.0, drum: false, vented: true, pad: Pad::Basic }
    }
}

impl BrakeDef {
    /// From a `pressureWheels` row.
    pub fn parse(r: &Map<String, Value>) -> BrakeDef {
        let d = BrakeDef::default();
        let n = |k: &str, def: f64| r.get(k).filter(|v| !v.is_boolean()).and_then(num).filter(|x| x.is_finite() && x.abs() < 1.0e30).unwrap_or(def);
        let t = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("");
        let kind = t("brakeType");
        BrakeDef {
            abs: r.get("enableABS").and_then(Value::as_bool),
            abs_slip: n("absSlipRatioTarget", d.abs_slip),
            input_split: n("brakeInputSplit", 1.0).clamp(0.0, 1.0),
            split_coef: n("brakeSplitCoef", 1.0).clamp(0.0, 4.0),
            in_delay: n("brakePressureInDelay", d.in_delay).clamp(0.0, 1.0),
            out_delay: n("brakePressureOutDelay", d.out_delay).clamp(0.0, 1.0),
            thermals: r.get("enableBrakeThermals").and_then(Value::as_bool).unwrap_or(false),
            mass: n("brakeMass", d.mass).max(0.5),
            diameter: n("brakeDiameter", d.diameter).clamp(0.05, 2.0),
            venting: n("brakeVentingCoef", 1.0).clamp(0.0, 10.0),
            heat: match t("rotorMaterial") { "aluminum" | "aluminium" => 900.0, "carbon-ceramic" => 850.0, _ => 480.0 },
            drum: kind == "drum",
            vented: kind.is_empty() || kind.contains("vented"),
            pad: Pad::parse(t("padMaterial")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pad {
    Basic,
    Premium,
    Sport,
    SemiRace,
    FullRace,
    Carbon,
    God,
}

impl Pad {
    pub fn parse(s: &str) -> Pad {
        match s {
            "premium" => Pad::Premium,
            "sport" => Pad::Sport,
            "semi-race" => Pad::SemiRace,
            "full-race" => Pad::FullRace,
            "carbon-ceramic" => Pad::Carbon,
            "godmode" => Pad::God,
            _ => Pad::Basic,
        }
    }
    /// Share of the brake's torque left at a rotor temperature: race pads want heat, road pads fade in it.
    pub fn grip(self, t: f64) -> f64 {
        // cold grip, temperature it is fully awake at, where fade starts, where little is left
        let (cold, warm, fade, gone) = match self {
            Pad::Basic => (0.97, 60.0, 330.0, 650.0),
            Pad::Premium => (0.96, 80.0, 400.0, 720.0),
            Pad::Sport => (0.93, 110.0, 480.0, 820.0),
            Pad::SemiRace => (0.82, 180.0, 580.0, 920.0),
            Pad::FullRace => (0.65, 280.0, 700.0, 1020.0),
            Pad::Carbon => (0.75, 250.0, 850.0, 1300.0),
            Pad::God => return 1.0,
        };
        let c = cold + (1.0 - cold) * ((t - AMBIENT_C) / (warm - AMBIENT_C)).clamp(0.0, 1.0);
        c * (1.0 - 0.7 * ((t - fade) / (gone - fade)).clamp(0.0, 1.0))
    }
}

/// What the brake and the aids keep per wheel.
#[derive(Clone, Copy, Debug)]
pub struct WheelAid {
    /// pedal as the caliper feels it, 0..1
    pub pressure: f64,
    /// rotor temperature, C
    pub temp: f64,
    /// torque ESC or TCS ask of this wheel alone, N m
    pub extra: f64,
    /// ABS pressure share (1: all of it)
    pub hold: f64,
    slip_last: f64,
    pub abs_active: bool,
    /// ABS: building pressure again; the hold where the wheel last let go; tyre load, smoothed
    pub building: bool,
    pub peak: f64,
    pub load: f64,
    /// brake power now, W (glow, sound)
    pub power: f64,
    /// how far a driven wheel runs ahead of the road, m/s, without the tremble of axle and tread
    ahead: f64,
}

impl Default for WheelAid {
    fn default() -> Self {
        WheelAid { pressure: 0.0, temp: AMBIENT_C + 30.0, extra: 0.0, hold: 1.0, slip_last: 0.0, abs_active: false, building: false, peak: 1.0, load: 2000.0, power: 0.0, ahead: 0.0 }
    }
}

/// The torque a wheel's brakes can put against its spin now, N m.
#[inline]
pub fn brake_torque(def: &WheelDef, a: &WheelAid, abs_cut: f64, handbrake: f64, rear: bool, fade: bool) -> f64 {
    let b = &def.brake;
    let p = a.pressure;
    // the pedal's curve: a knee at `brakeInputSplit`
    let u = if p <= b.input_split { p } else { b.input_split + (p - b.input_split) * b.split_coef };
    let mut t = def.brake_torque * u * (1.0 - abs_cut);
    if handbrake > 0.0 {
        t += def.parking_torque * handbrake;
        if t <= 0.0 && def.parking_torque <= 0.0 && rear {
            t = def.brake_torque * handbrake * 0.6;
        }
    }
    t = (t + a.extra).min((def.brake_torque + def.parking_torque) * 1.2 + 1.0);
    if fade && b.thermals { t * b.pad.grip(a.temp) } else { t }
}

/// The car's side of the controllers.
#[derive(Clone, Debug, Default)]
pub struct Aids {
    clock: f64,
    /// stability control is acting now
    pub esc_active: bool,
    pub tcs_active: bool,
    pub yaw_ref: f64,
    /// the car has stability and traction control of its own (the built-in ones), whatever the settings add
    pub own: bool,
    tcs_i: f64,
    /// longest and widest distance between wheels, and the steering angle at full lock (learned from the wheels)
    pub wheelbase: f64,
    pub lock: f64,
}

/// What the vehicle is doing, measured where the caller can do it cheaply.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    /// forward and leftward speed of the body, m/s, and its yaw rate (rad/s, positive turning right)
    pub speed: f64,
    pub side: f64,
    pub yaw_rate: f64,
}

impl Aids {
    pub fn new(d: &super::def::VehicleDef) -> Aids {
        let y = |w: &WheelDef| (d.nodes[w.node1].pos.y + d.nodes[w.node2].pos.y) * 0.5;
        let (lo, hi) = d.wheels.iter().map(y).fold((f64::MAX, f64::MIN), |a, v| (a.0.min(v), a.1.max(v)));
        Aids { wheelbase: if hi > lo { hi - lo } else { 0.0 }, lock: 0.6, own: d.model == "procedural", ..Default::default() }
    }

    /// One solver step. `hub_speed`: forward speed of each hub along its own rolling direction, m/s.
    /// `steer`: -1..1 as applied. Returns the share of throttle to take away.
    pub fn step(&mut self, h: f64, wheels: &mut [Wheel], a: &Applied, steer: f64, cfg: &PhysicsCfg, m: Motion, hub_speed: impl Fn(&Wheel) -> f64, mu: f64) -> Option<f64> {
        for w in wheels.iter_mut() {
            let b = &w.def.brake;
            let tau = if a.brake > w.aid.pressure { b.in_delay } else { b.out_delay };
            w.aid.pressure += (a.brake - w.aid.pressure) * (h / tau.max(h)).min(1.0);
            w.aid.power += (w.brake.min(w.def.brake_torque * 1.3) * w.omega.abs() - w.aid.power) * 0.02;
        }
        self.clock += h;
        let dt = 1.0 / HZ;
        if self.clock < dt {
            return None;
        }
        let dt = self.clock;
        self.clock = 0.0;
        let moving = m.speed.abs() > 2.0;
        for w in wheels.iter_mut() {
            w.aid.extra = 0.0;
            if cfg.brake_fade && w.def.brake.thermals {
                heat(&w.def, &mut w.aid, m.speed.abs(), dt);
            }
            // anti-lock: let pressure go as slip passes the target, hold while the wheel comes back, build again
            let on = if cfg.mod_aids { cfg.abs && w.def.brake.abs.unwrap_or(true) } else { cfg.abs };
            let v = hub_speed(w).abs().max(m.speed.abs() * 0.5);
            if !on || w.aid.pressure < 0.05 || !moving {
                w.aid.hold = (w.aid.hold + dt * 10.0).min(1.0);
                w.aid.abs_active = false;
                w.aid.slip_last = 0.0;
            } else {
                let slip = 1.0 - (w.omega * w.def.radius).abs() / v.max(1.0);
                let target = w.def.brake.abs_slip.clamp(0.05, 0.4);
                let rise = (slip - w.aid.slip_last) / dt;
                w.aid.slip_last = slip;
                // slip a hundredth of a second from now
                let ahead = slip + rise.clamp(-20.0, 20.0) * 0.006;
                // the share of the brake the tyre can hold: what the valves work in, however strong the brake is
                w.aid.load += (w.load - w.aid.load) * (dt * 12.0).min(1.0);
                let full = w.def.brake_torque.max(1.0) * w.aid.pressure.max(0.05);
                let unit = (w.aid.load.max(300.0) * w.def.radius / full).clamp(0.02, 1.0);
                if ahead > target {
                    if !w.aid.abs_active || w.aid.building {
                        // remember where it let go
                        w.aid.peak = w.aid.hold.min(unit * 1.6);
                        w.aid.hold = w.aid.peak;
                    }
                    w.aid.abs_active = true;
                    w.aid.building = false;
                    w.aid.hold -= unit * (15.0 + 80.0 * (ahead - target).min(0.6)) * dt;
                } else if rise < -1.0 && slip > target * 0.6 {
                    // the wheel is coming back: hold
                } else {
                    // build: quickly to just under where it let go, then feel for the limit
                    w.aid.building = true;
                    let rate = if !w.aid.abs_active { 12.0 } else if w.aid.hold < w.aid.peak * 0.88 { unit * 25.0 } else { unit * 1.6 };
                    w.aid.hold += rate * dt;
                }
                w.aid.hold = w.aid.hold.clamp(unit * 0.1, 1.0);
                if w.aid.hold >= 1.0 {
                    w.aid.abs_active = false;
                }
            }
            w.abs_cut = 1.0 - w.aid.hold;
        }
        // stability control: the yaw rate the steering asks for (limited by grip) against the one there is
        self.esc_active = false;
        let mut cut: f64 = 0.0;
        if (cfg.esc || self.own) && m.speed > 6.0 && wheels.len() >= 4 && self.wheelbase > 0.5 {
            let v = m.speed;
            // an understeer gradient of a tame road car: the characteristic speed is about 25 m/s
            let want = v / self.wheelbase * (steer * self.lock).tan() / (1.0 + (v / 25.0).powi(2));
            let most = 0.85 * 9.81 * mu.max(0.1) / v;
            self.yaw_ref = want.clamp(-most, most);
            let err = m.yaw_rate - self.yaw_ref;
            let beta = (m.side / v).atan();
            let over = err * m.yaw_rate.signum();
            let dead = 0.10 + 0.6 / v;
            let f = |w: &Wheel| w.def.front;
            if over > dead || (beta.abs() > 0.12 && m.yaw_rate.abs() > 0.1) {
                // spinning out: brake the outer front wheel (turning right, the left one)
                self.esc_active = true;
                let ask = ((over - dead).max(0.0) * 6000.0 + (beta.abs() - 0.12).max(0.0) * 8000.0).min(3500.0);
                let right = m.yaw_rate < 0.0;
                for w in wheels.iter_mut().filter(|w| f(w) && w.def.right == right) {
                    w.aid.extra = ask;
                }
                cut = cut.max((over - dead).clamp(0.0, 1.0) * 2.0);
            } else if over < -dead {
                // running wide: brake the inner rear wheel and ease the engine
                self.esc_active = true;
                let ask = ((-over - dead) * 3000.0).min(1200.0);
                let right = self.yaw_ref > 0.0;
                for w in wheels.iter_mut().filter(|w| !f(w) && w.def.right == right) {
                    w.aid.extra = ask;
                }
                cut = cut.max((-over - dead).clamp(0.0, 0.5));
            }
        }
        // traction control: the engine eases off while driven wheels run ahead of the road, and a brake catches
        // the one that spins alone
        self.tcs_active = false;
        if (cfg.tcs || self.own) && a.throttle > 0.02 {
            let mut worst: f64 = -3.0;
            for w in wheels.iter_mut() {
                if !w.driven {
                    continue;
                }
                let v = hub_speed(w).abs();
                w.aid.ahead += ((w.omega * w.def.radius).abs() - v - w.aid.ahead) * (dt * 25.0).min(1.0);
                let s = w.aid.ahead;
                // the launch wants some spin, and tyres pull hardest at about a tenth of slip
                let allow = 1.1 + v * 0.08;
                worst = worst.max(s - allow);
                if s > allow * 3.0 && (cfg.esc || self.own) {
                    w.aid.extra = w.aid.extra.max(((s - allow * 3.0) * 150.0).min(800.0));
                }
            }
            self.tcs_i = (self.tcs_i + if worst > 0.0 { worst.min(3.0) * 1.2 } else { worst.max(-1.0) * 2.5 } * dt).clamp(0.0, 0.9);
            let c = (worst * 0.12).max(0.0) + self.tcs_i;
            self.tcs_active = c > 0.03;
            cut = cut.max(c);
        } else {
            self.tcs_i = 0.0;
        }
        Some(cut.clamp(0.0, 0.97))
    }
}

/// Heat of braking into the rotor, out to the air: vanes and speed help, glowing rotors radiate.
fn heat(def: &WheelDef, a: &mut WheelAid, speed: f64, dt: f64) {
    let b = &def.brake;
    let area = std::f64::consts::FRAC_PI_2 * b.diameter * b.diameter * if b.vented { 1.8 } else { 1.0 };
    let conv = (12.0 + 5.0 * speed.powf(0.8)) * b.venting * if b.drum { 0.45 } else { 1.0 };
    let tk = a.temp + 273.0;
    let rad = 5.67e-8 * 0.7 * (tk.powi(4) - 293.0f64.powi(4));
    a.temp += (a.power * 0.93 - area * (conv * (a.temp - AMBIENT_C) + rad)) * dt / (b.mass.max(0.5) * b.heat);
    a.temp = a.temp.clamp(AMBIENT_C, 1500.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_fade_with_heat_and_race_pads_need_it() {
        assert!(Pad::Basic.grip(700.0) < 0.35 && Pad::Basic.grip(150.0) > 0.99);
        assert!(Pad::FullRace.grip(20.0) < 0.7 && Pad::FullRace.grip(600.0) > 0.99);
        assert_eq!(Pad::God.grip(2000.0), 1.0);
    }

    #[test]
    fn rotors_heat_by_the_cars_energy_and_cool() {
        // 1500 kg from 200 km/h, a third on each front brake: 0.77 MJ into 10 kg of steel, about 160 K
        let def = WheelDef { brake: BrakeDef { thermals: true, ..Default::default() }, ..Default::default() };
        let mut a = WheelAid { temp: 20.0, ..Default::default() };
        let e: f64 = 0.5 * 1500.0 * 55.6 * 55.6 / 3.0;
        for i in 0..1000 {
            a.power = e / 4.0;
            heat(&def, &mut a, 55.6 * (1.0 - i as f64 / 1000.0), 0.004);
        }
        let hot = a.temp;
        println!("one stop from 200 km/h: {hot:.0} C");
        assert!(hot > 130.0 && hot < 190.0);
        a.power = 0.0;
        for _ in 0..(60.0 / 0.004) as usize {
            heat(&def, &mut a, 30.0, 0.004);
        }
        println!("after a minute at 108 km/h: {:.0} C", a.temp);
        assert!(a.temp < hot * 0.75);
    }
}
