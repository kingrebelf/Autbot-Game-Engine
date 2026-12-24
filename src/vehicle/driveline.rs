//! The shafts between engine and wheels as a flat plan, and the couplings (clutches, differentials, transfer
//! cases) solved so that they stay steady at the solver's step.
//!
//! The jbeam's tree of devices is worked out once, when the vehicle is built or a shaft breaks: every
//! differential's input speed is a fixed weighting of the wheel speeds, and torque put in anywhere reaches the
//! wheels by the same weights (power in equals power out). A step is then a few multiplications, with no
//! recursion and no allocation.
//!
//! What locks a differential, holds a clutch or ties the front axle to the rear is a [`Coupling`]: a torsion
//! spring and damper between the two sides that slips at its capacity, like a friction clutch. Its stiffness and
//! damping are bounded by the inertia on both sides of it, so no lock torque, however large, can overshoot in a
//! step, and at rest it holds a torque with no slip.

use super::engine::val;
use serde_json::Value;

pub const MAX_WHEELS: usize = 32;

/// Torques for each wheel, by value (no allocation).
#[derive(Clone, Copy, Debug)]
pub struct WheelTorques {
    t: [f64; MAX_WHEELS],
    n: usize,
}

impl WheelTorques {
    pub fn zero(n: usize) -> WheelTorques {
        WheelTorques { t: [0.0; MAX_WHEELS], n: n.min(MAX_WHEELS) }
    }
}

impl std::ops::Deref for WheelTorques {
    type Target = [f64];
    fn deref(&self) -> &[f64] {
        &self.t[..self.n]
    }
}
impl std::ops::DerefMut for WheelTorques {
    fn deref_mut(&mut self) -> &mut [f64] {
        &mut self.t[..self.n]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Engine,
    Motor,
    Clutch,
    Converter,
    Gearbox,
    Differential,
    /// a transfer case: the first output turns with the input, a clutch or viscous coupling drives the second
    Split,
    RangeBox,
    Shaft,
}

/// How the two outputs of a differential or transfer case are tied together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lock {
    Open,
    /// clutch pack: preload plus a share of the input torque, a different share when coasting
    Lsd { preload: f64, lock: f64, coast: f64 },
    /// torque proportional to the slip (N m per rad/s)
    /// (`one_way`: only while the first output runs faster, as on-demand four-wheel drive)
    Viscous { coef: f64, max: f64, one_way: bool },
    /// solid, up to this torque
    Locked { max: f64 },
    /// electronically closed as slip builds
    Active { max: f64 },
}

impl Lock {
    pub fn parse(d: &Value, split: bool) -> Lock {
        let ty = d.get(if split { "splitType" } else { "diffType" }).and_then(Value::as_str).unwrap_or(if split { "locked" } else { "open" });
        match ty {
            "lsd" | "torsen" => {
                let lock = val(d, "lsdLockCoef", if ty == "torsen" { 0.4 } else { 0.2 }).max(0.0);
                Lock::Lsd { preload: val(d, "lsdPreload", if ty == "torsen" { 0.0 } else { 50.0 }).max(0.0), lock, coast: val(d, "lsdRevLockCoef", lock).max(0.0) }
            }
            "viscous" => Lock::Viscous { coef: val(d, "viscousCoef", 10.0).max(0.0), max: val(d, "viscousTorque", val(d, "viscousCoef", 10.0) * 40.0).max(0.0), one_way: d.get("onDemand").and_then(Value::as_bool).unwrap_or(false) },
            "locked" | "welded" | "spool" | "dually" => Lock::Locked { max: val(d, "lockTorque", 10_000.0).max(0.0) },
            // an electronic clutch pack; torque vectoring is one too as far as slip is concerned
            "activeLock" | "torqueVectoring" | "electronicLock" => Lock::Active { max: val(d, "activeLockTorque", val(d, "lockTorque", 1200.0)).max(0.0) },
            _ => Lock::Open,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Lock::Open => "open",
            Lock::Lsd { .. } => "lsd",
            Lock::Viscous { .. } => "viscous",
            Lock::Locked { .. } => "locked",
            Lock::Active { .. } => "active",
        }
    }

    /// The most torque it passes from the faster to the slower side: `t_in` through the differential (positive
    /// when it drives), `dw` the slip.
    #[inline]
    fn capacity(&self, t_in: f64, dw: f64) -> f64 {
        match *self {
            Lock::Open => 0.0,
            Lock::Lsd { preload, lock, coast } => preload + if t_in >= 0.0 { lock * t_in } else { -coast * t_in },
            Lock::Viscous { coef, max, .. } => (coef * dw.abs()).min(max),
            Lock::Locked { max } => max,
            Lock::Active { max } => max * (0.05 + dw.abs() * 0.2).min(1.0),
        }
    }
}

/// A slipping connection between two sides that turn at different speeds.
#[derive(Clone, Debug)]
pub struct Coupling {
    /// wind-up, rad
    pub theta: f64,
    /// spring (N m/rad) it would like; the step's stability may lower it
    k: f64,
    pub torque: f64,
}

impl Coupling {
    pub fn new(k: f64) -> Coupling {
        Coupling { theta: 0.0, k, torque: 0.0 }
    }

    /// Torque it passes for a slip speed `dw`, at most `cap`. `inv_i`: 1/I of one side plus 1/I of the other,
    /// both seen at the coupling. The spring and the damper stay below what those inertias can take in a step.
    #[inline]
    pub fn solve(&mut self, dw: f64, cap: f64, inv_i: f64, h: f64) -> f64 {
        if cap <= 0.0 {
            self.theta = 0.0;
            self.torque = 0.0;
            return 0.0;
        }
        let inv_i = inv_i.max(1e-6);
        let k = self.k.min(0.15 / (h * h * inv_i));
        let c = (1.6 * (k / inv_i).sqrt()).min(0.8 / (h * inv_i));
        let lim = cap / k;
        self.theta = (self.theta + dw * h).clamp(-lim, lim);
        let t = (k * self.theta + c * dw).clamp(-cap, cap);
        self.torque = t;
        t
    }

    /// A viscous torque `coef * dw`, solved for the end of the step.
    #[inline]
    pub fn viscous(&mut self, dw: f64, coef: f64, max: f64, inv_i: f64, h: f64) -> f64 {
        self.theta = 0.0;
        self.torque = (coef * dw / (1.0 + h * coef * inv_i)).clamp(-max, max);
        self.torque
    }
}

/// A device as the plan is built from it.
#[derive(Clone, Debug)]
pub struct Dev {
    pub kind: Kind,
    pub name: String,
    pub children: Vec<(usize, i64)>,
    pub ratio: f64,
    pub lock: Lock,
    /// share of the torque the first output of a differential gets
    pub split: f64,
    pub wheel: Option<usize>,
    pub friction: f64,
    pub dyn_friction: f64,
    /// its beam (`breakTriggerBeam`) snapped: nothing passes
    pub broken: bool,
}

#[derive(Clone, Debug)]
struct Diff {
    /// the device
    dev: usize,
    lock: Lock,
    /// (wheel, coefficient): first output's speed less the second's
    row: (u32, u32),
    /// couplings after this one get input torque from its bias: index into `gain`
    inv_i: f64,
    c: Coupling,
    t_in: f64,
}

/// A source's connection: its shaft speed is `gear * row . wheel speeds`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Source {
    row: (u32, u32),
    /// a gearbox sits between it and the wheels
    pub geared: bool,
    /// sum of row^2 / I
    pub inv_i: f64,
    pub connected: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    rows: Vec<(u32, f64)>,
    diffs: Vec<Diff>,
    pub sources: Vec<Source>,
    /// input torque of diff `d` per unit from source `s`: [s * nd + d]
    src_gain: Vec<f64>,
    /// input torque of diff `d` per unit biased by diff `k`: [k * nd + d]
    diff_gain: Vec<f64>,
    /// friction (N m, N m per rad/s) of the shafts seen at each wheel
    drag: Vec<(f64, f64)>,
    inv_wheel: Vec<f64>,
    pub wheels: usize,
}

struct Build<'a> {
    devs: &'a [Dev],
    nw: usize,
    cut: &'a [bool],
}

impl Build<'_> {
    /// Input speed of device `i` as weights of the wheel speeds, or None when nothing holds it (every path below
    /// is broken).
    fn row(&self, i: usize, depth: usize) -> Option<(Vec<f64>, bool)> {
        let d = &self.devs[i];
        if d.broken || depth > 40 {
            return None;
        }
        if let Some(w) = d.wheel {
            if self.cut.get(w).copied().unwrap_or(false) || w >= self.nw {
                return None;
            }
            let mut v = vec![0.0; self.nw];
            v[w] = d.ratio;
            return Some((v, false));
        }
        let kids: Vec<_> = d.children.iter().map(|c| self.row(c.0, depth + 1)).collect();
        let r = if d.kind == Kind::Gearbox { 1.0 } else { d.ratio };
        let own = d.kind == Kind::Gearbox;
        let scale = |(v, g): (Vec<f64>, bool)| (v.into_iter().map(|x| x * r).collect::<Vec<_>>(), g || own);
        if kids.len() < 2 {
            return kids.into_iter().next().flatten().map(scale);
        }
        let mut it = kids.into_iter();
        let (a, b) = (it.next().unwrap(), it.next().unwrap());
        // more than two outputs: the first two count
        match (a, b) {
            (Some(a), Some(_)) if d.kind == Kind::Split => Some(scale(a)),
            (Some(a), Some(b)) => {
                let s = d.split;
                Some(scale((a.0.iter().zip(&b.0).map(|(x, y)| x * s + y * (1.0 - s)).collect(), a.1 || b.1)))
            }
            // one side broken: an open differential spins it and drives nothing, a tied one drives the other
            (Some(x), None) | (None, Some(x)) if d.kind == Kind::Split || d.lock != Lock::Open => Some(scale(x)),
            _ => None,
        }
    }

    /// Torque through every device for `t` put into device `i`.
    fn flow(&self, i: usize, t: f64, out: &mut [f64], depth: usize) {
        let d = &self.devs[i];
        if d.broken || depth > 40 {
            return;
        }
        let t = t * if d.kind == Kind::Gearbox { 1.0 } else { d.ratio };
        out[i] += t;
        match d.children.len() {
            0 => {}
            1 => self.flow(d.children[0].0, t, out, depth + 1),
            _ => {
                let s = if d.kind == Kind::Split { 1.0 } else { d.split };
                self.flow(d.children[0].0, t * s, out, depth + 1);
                self.flow(d.children[1].0, t * (1.0 - s), out, depth + 1);
            }
        }
    }
}

impl Plan {
    /// `sources`: engines and motors (indices into `devs`); `inertia`: what turns at each wheel, kg m^2 (use the
    /// smallest honest figure: the hub's); `cut`: wheels with a broken axle.
    pub fn build(devs: &[Dev], sources: &[usize], inertia: &[f64], cut: &[bool]) -> Plan {
        let nw = inertia.len().min(MAX_WHEELS);
        let b = Build { devs, nw, cut };
        let mut p = Plan { inv_wheel: inertia[..nw].iter().map(|i| 1.0 / i.max(0.05)).collect(), wheels: nw, drag: vec![(0.0, 0.0); nw], ..Default::default() };
        let mut push = |rows: &mut Vec<(u32, f64)>, v: &[f64]| {
            let a = rows.len() as u32;
            rows.extend(v.iter().enumerate().filter(|(_, x)| x.abs() > 1e-12).map(|(i, x)| (i as u32, *x)));
            (a, rows.len() as u32)
        };
        // differentials from the engine down
        let mut order = vec![];
        let mut stack: Vec<usize> = (0..devs.len()).filter(|&i| !devs.iter().any(|d| d.children.iter().any(|c| c.0 == i))).collect();
        let mut seen = vec![false; devs.len()];
        while let Some(i) = stack.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            order.push(i);
            stack.extend(devs[i].children.iter().map(|c| c.0));
        }
        let mut dense: Vec<Vec<f64>> = vec![];
        for &i in &order {
            let d = &devs[i];
            if d.children.len() < 2 || d.lock == Lock::Open || d.broken {
                continue;
            }
            let (Some(x), Some(y)) = (b.row(d.children[0].0, 0), b.row(d.children[1].0, 0)) else { continue };
            let v: Vec<f64> = x.0.iter().zip(&y.0).map(|(a, b)| a - b).collect();
            let row = push(&mut p.rows, &v);
            p.diffs.push(Diff { dev: i, lock: d.lock, row, inv_i: v.iter().zip(&p.inv_wheel).map(|(a, m)| a * a * m).sum(), c: Coupling::new(9000.0), t_in: 0.0 });
            dense.push(v);
        }
        let mut src_dense = vec![];
        for &s in sources {
            let r = devs[s].children.iter().find_map(|c| b.row(c.0, 0)).or_else(|| if devs[s].wheel.is_some() { b.row(s, 0) } else { None });
            let (v, geared) = r.unwrap_or((vec![0.0; nw], false));
            let inv_i: f64 = v.iter().zip(&p.inv_wheel).map(|(a, m)| a * a * m).sum();
            let row = push(&mut p.rows, &v);
            p.sources.push(Source { row, geared, inv_i, connected: inv_i > 0.0 });
            src_dense.push(v);
        }
        // couplings that act on the same motion of the same wheels share those wheels' inertia between them
        let dot = |a: &[f64], c: &[f64]| a.iter().zip(c).zip(&p.inv_wheel).map(|((x, y), m)| x * y * m).sum::<f64>();
        let share = |v: &[f64], all: &[&Vec<f64>]| 1.0 + all.iter().filter(|o| dot(v, o).abs() > 0.05 * (dot(v, v) * dot(o, o)).sqrt()).count().saturating_sub(1) as f64;
        let all: Vec<&Vec<f64>> = dense.iter().chain(src_dense.iter()).collect();
        let ds: Vec<f64> = dense.iter().map(|v| share(v, &all)).collect();
        let ss: Vec<f64> = src_dense.iter().map(|v| share(v, &all)).collect();
        for (d, k) in p.diffs.iter_mut().zip(ds) {
            d.inv_i *= k;
        }
        for (s, k) in p.sources.iter_mut().zip(ss) {
            s.inv_i *= k;
        }
        // input torque of each differential
        let nd = p.diffs.len();
        let gains = |from: &dyn Fn(&mut [f64])| -> Vec<f64> {
            let mut out = vec![0.0; devs.len()];
            from(&mut out);
            p.diffs.iter().map(|d| out[d.dev]).collect()
        };
        let mut sg = vec![];
        for &s in sources {
            sg.extend(gains(&|o| if let Some(c) = devs[s].children.first() { b.flow(c.0, 1.0, o, 0) }));
        }
        let mut dg = vec![];
        for k in 0..nd {
            let c = &devs[p.diffs[k].dev].children;
            dg.extend(gains(&|o| {
                b.flow(c[0].0, -1.0, o, 0);
                b.flow(c[1].0, 1.0, o, 0);
            }));
        }
        (p.src_gain, p.diff_gain) = (sg, dg);
        // shaft friction at the wheels it reaches
        for (i, d) in devs.iter().enumerate() {
            if d.friction <= 0.0 && d.dyn_friction <= 0.0 || matches!(d.kind, Kind::Engine | Kind::Motor) {
                continue;
            }
            if let Some((v, _)) = b.row(i, 0) {
                for (w, x) in v.iter().enumerate() {
                    p.drag[w].0 += d.friction * x.abs();
                    p.drag[w].1 += d.dyn_friction * x * x;
                }
            }
        }
        p
    }

    #[inline]
    pub fn source_speed(&self, s: usize, w: &[f64]) -> f64 {
        let (a, b) = self.sources[s].row;
        self.rows[a as usize..b as usize].iter().map(|&(i, x)| x * w[i as usize]).sum()
    }

    /// Torque `t` from source `s` (already through its gear) to the wheels.
    #[inline]
    pub fn feed(&mut self, s: usize, t: f64, out: &mut [f64]) {
        let (a, b) = self.sources[s].row;
        for &(i, x) in &self.rows[a as usize..b as usize] {
            out[i as usize] += t * x;
        }
        let nd = self.diffs.len();
        for (d, g) in self.diffs.iter_mut().zip(&self.src_gain[s * nd..]) {
            d.t_in += t * g;
        }
    }

    /// Differentials and transfer cases, then shaft friction. `dir`: sign of travel (a car reversing under power
    /// has negative torque that still drives).
    #[inline]
    pub fn solve(&mut self, w: &[f64], h: f64, dir: f64, out: &mut [f64]) {
        let nd = self.diffs.len();
        for k in 0..nd {
            let d = &mut self.diffs[k];
            let r = &self.rows[d.row.0 as usize..d.row.1 as usize];
            let dw: f64 = r.iter().map(|&(i, x)| x * w[i as usize]).sum();
            let t = match d.lock {
                Lock::Viscous { one_way: true, .. } if dw * dir <= 0.0 => {
                    d.c.torque = 0.0;
                    0.0
                }
                Lock::Viscous { coef, max, .. } => d.c.viscous(dw, coef, max, d.inv_i, h),
                l => d.c.solve(dw, l.capacity(d.t_in * dir, dw), d.inv_i, h),
            };
            d.t_in = 0.0;
            for &(i, x) in r {
                out[i as usize] -= t * x;
            }
            for (j, g) in self.diff_gain[k * nd..(k + 1) * nd].iter().enumerate() {
                if j > k {
                    self.diffs[j].t_in += t * g;
                }
            }
        }
        for i in 0..self.wheels {
            let (f, v) = self.drag[i];
            if f > 0.0 || v > 0.0 {
                let x = w[i];
                out[i] -= (f + v * x.abs()).min(x.abs() / (self.inv_wheel[i] * h) * 0.4) * x.signum();
            }
        }
    }

    /// (device, lock kind, torque it passes now) of each tied differential, for the state tools.
    pub fn locks(&self) -> Vec<(usize, &'static str, f64)> {
        self.diffs.iter().map(|d| (d.dev, d.lock.name(), d.c.torque)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(kind: Kind, kids: &[usize], ratio: f64, lock: Lock, wheel: Option<usize>) -> Dev {
        Dev { kind, name: String::new(), children: kids.iter().enumerate().map(|(i, k)| (*k, i as i64 + 1)).collect(), ratio, lock, split: 0.5, wheel, friction: 0.0, dyn_friction: 0.0, broken: false }
    }

    /// engine - diff (ratio 4) - two wheels
    fn axle(lock: Lock) -> Vec<Dev> {
        vec![dev(Kind::Engine, &[1], 1.0, Lock::Open, None), dev(Kind::Differential, &[2, 3], 4.0, lock, None), dev(Kind::Shaft, &[], 1.0, Lock::Open, Some(0)), dev(Kind::Shaft, &[], 1.0, Lock::Open, Some(1))]
    }

    /// One wheel on a brake that can hold `grip0`, the other `grip1`: speeds after a second of `t` at the input.
    fn bench(lock: Lock, t: f64, grip: [f64; 2]) -> ([f64; 2], [f64; 2]) {
        let i = [1.0, 1.0];
        let mut p = Plan::build(&axle(lock), &[0], &i, &[false; 2]);
        let mut w = [0.0f64; 2];
        let mut mean = [0.0; 2];
        let h = 1.0 / 2000.0;
        for s in 0..2000 {
            let mut o = [0.0; 2];
            p.feed(0, t, &mut o);
            p.solve(&w, h, 1.0, &mut o);
            for k in 0..2 {
                let free = w[k] + o[k] * h / i[k];
                let db = grip[k] * h / i[k];
                w[k] = if free.abs() <= db { 0.0 } else { free - db * free.signum() };
                if s >= 1000 {
                    mean[k] += o[k] / 1000.0;
                }
            }
            assert!(w.iter().all(|x| x.is_finite() && x.abs() < 1e5), "{lock:?} blew up");
        }
        (w, mean)
    }

    #[test]
    fn differentials_share_torque_as_their_type_says() {
        // 1000 N m at the outputs, one wheel on ice (100), the other on a grippy road (holds 5000)
        let ice = [100.0, 5000.0];
        let (w, _) = bench(Lock::Open, 250.0, ice);
        assert!(w[0] > 100.0 && w[1] == 0.0, "open: the iced wheel spins {w:?}");
        // lock coefficient 0.5: the clutches can carry everything to the grippy side
        let (w, t) = bench(Lock::Lsd { preload: 0.0, lock: 0.5, coast: 0.5 }, 250.0, ice);
        assert!(w[0].abs() < 1.0 && t[1] > 890.0 && (t[0] + t[1] - 1000.0).abs() < 1.0, "lsd 0.5 {w:?} {t:?}");
        // 0.2: 500 -+ 200
        let (w, t) = bench(Lock::Lsd { preload: 0.0, lock: 0.2, coast: 0.2 }, 250.0, ice);
        assert!(w[0] > 50.0 && (t[1] - 700.0).abs() < 10.0, "lsd 0.2 {w:?} {t:?}");
        let (w, _) = bench(Lock::Locked { max: 1.0e4 }, 1000.0, [100.0, 1500.0]);
        assert!(w[0] > 10.0 && (w[0] - w[1]).abs() < 0.05, "locked: together {w:?}");
        let (w, _) = bench(Lock::Viscous { coef: 50.0, max: 1.0e5, one_way: false }, 250.0, ice);
        assert!(w[0] > 5.0 && w[0] < 20.0, "viscous: some slip {w:?}");
        // absurd stiffness stays put
        bench(Lock::Viscous { coef: 1.0e9, max: 1.0e9, one_way: false }, 2000.0, [10.0, 50.0]);
        bench(Lock::Locked { max: 1.0e9 }, 2000.0, [10.0, 50.0]);
        bench(Lock::Active { max: 1.0e6 }, 2000.0, [10.0, 50.0]);
    }

    #[test]
    fn coast_lock_and_broken_shafts() {
        let ice = [100.0, 5000.0];
        // engine braking uses the coast coefficient
        let (_, t) = bench(Lock::Lsd { preload: 0.0, lock: 0.5, coast: 0.0 }, -250.0, ice);
        assert!((t[1] + 500.0).abs() < 5.0, "no lock coasting {t:?}");
        let mut a = axle(Lock::Open);
        a[2].broken = true;
        let p = Plan::build(&a, &[0], &[1.0; 2], &[false; 2]);
        assert!(!p.sources[0].connected, "an open differential with a broken half shaft drives nothing");
        let mut a = axle(Lock::Locked { max: 1.0e4 });
        a[2].broken = true;
        let mut p = Plan::build(&a, &[0], &[1.0; 2], &[false; 2]);
        let mut o = [0.0; 2];
        p.feed(0, 100.0, &mut o);
        assert_eq!(o, [0.0, 400.0], "a locked one still drives the other wheel");
    }

    #[test]
    fn transfer_case_follows_the_rear_and_ties_the_front() {
        // gearbox - split - rear diff (0, 1) / front diff (2, 3)
        let devs = |lock: Lock| {
            vec![
                dev(Kind::Engine, &[1], 1.0, Lock::Open, None),
                dev(Kind::Split, &[2, 5], 1.0, lock, None),
                dev(Kind::Differential, &[3, 4], 3.0, Lock::Open, None),
                dev(Kind::Shaft, &[], 1.0, Lock::Open, Some(0)),
                dev(Kind::Shaft, &[], 1.0, Lock::Open, Some(1)),
                dev(Kind::Differential, &[6, 7], 3.0, Lock::Open, None),
                dev(Kind::Shaft, &[], 1.0, Lock::Open, Some(2)),
                dev(Kind::Shaft, &[], 1.0, Lock::Open, Some(3)),
            ]
        };
        let mut p = Plan::build(&devs(Lock::Viscous { coef: 40.0, max: 1e4, one_way: false }), &[0], &[1.0; 4], &[false; 4]);
        assert!((p.source_speed(0, &[2.0, 4.0, 0.0, 0.0]) - 9.0).abs() < 1e-12, "it turns with the rear shaft");
        let h = 1.0 / 2000.0;
        let mut w = [0.0f64; 4];
        for _ in 0..4000 {
            let mut o = [0.0; 4];
            p.feed(0, 200.0, &mut o);
            p.solve(&w, h, 1.0, &mut o);
            for k in 0..4 {
                w[k] += (o[k] - 20.0 * w[k]) * h;
            }
        }
        println!("viscous centre: wheels {w:?}");
        assert!(w[2] > 1.0 && w[2] < w[0], "the front gets some through the coupling");
        // on demand: a rear that spins drives the front, a front that runs ahead (a bend, a shorter final drive) is free
        let front = |w: [f64; 4], dir: f64| {
            let mut p = Plan::build(&devs(Lock::Viscous { coef: 40.0, max: 1e4, one_way: true }), &[0], &[1.0; 4], &[false; 4]);
            let mut o = [0.0; 4];
            p.solve(&w, h, dir, &mut o);
            o[2]
        };
        assert!(front([10.0, 10.0, 8.0, 8.0], 1.0) > 0.0 && front([8.0, 8.0, 10.0, 10.0], 1.0) == 0.0);
        assert!(front([-10.0, -10.0, -8.0, -8.0], -1.0) < 0.0 && front([-8.0, -8.0, -10.0, -10.0], -1.0) == 0.0, "backwards too");
    }
}
