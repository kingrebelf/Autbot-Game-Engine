//! Vehicle engines, synthesised from rpm and load.
//!
//! A four-stroke engine fires `cylinders` times every two crank revolutions, so
//! its fundamental is `rpm * cylinders / 120` Hz. Each firing is a pressure
//! pulse (sharper under load), with a per-cylinder level that gives each layout
//! its character (the cross-plane V8's uneven burble, the flat-six's rasp, the
//! V12's smooth wail), through exhaust and intake resonances. On top: intake
//! noise, a turbo's whistle and blow-off valve, crackles and pops on lift-off,
//! and a dip when the gearbox shifts. Electric motors whine instead.

use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Inline4,
    V6,
    V8,
    Flat6,
    V12,
    Electric,
}

pub const PROFILES: &[&str] = &["inline4", "v6", "v8", "flat6", "v12", "electric"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Profile {
    pub layout: Layout,
    pub cylinders: u32,
    pub turbo: bool,
    pub idle_rpm: f32,
    pub redline: f32,
    /// centre of the exhaust resonance, Hz
    pub exhaust_fc: f32,
    /// per-cylinder pulse level (firing order character), repeating
    pub pattern: [f32; 8],
}

impl Profile {
    pub fn parse(name: &str) -> Option<Profile> {
        let n = name.to_ascii_lowercase().replace(['-', '_', ' '], "");
        let layout = match n.as_str() {
            "inline4" | "i4" | "4" | "straight4" => Layout::Inline4,
            "v6" | "6" => Layout::V6,
            "v8" | "8" => Layout::V8,
            "flat6" | "boxer6" | "f6" | "h6" => Layout::Flat6,
            "v12" | "12" => Layout::V12,
            "electric" | "ev" | "motor" => Layout::Electric,
            _ => return None,
        };
        Some(Profile::of(layout))
    }

    pub fn of(layout: Layout) -> Profile {
        let flat = [1.0; 8];
        match layout {
            Layout::Inline4 => Profile { layout, cylinders: 4, turbo: true, idle_rpm: 850.0, redline: 7000.0, exhaust_fc: 520.0, pattern: [1.0, 0.94, 1.0, 0.96, 1.0, 0.94, 1.0, 0.96] },
            Layout::V6 => Profile { layout, cylinders: 6, turbo: false, idle_rpm: 750.0, redline: 6800.0, exhaust_fc: 420.0, pattern: [1.0, 0.9, 0.97, 0.92, 1.0, 0.9, 0.97, 0.92] },
            // cross-plane crank: the two banks fire unevenly, which is the burble
            Layout::V8 => Profile { layout, cylinders: 8, turbo: false, idle_rpm: 650.0, redline: 6500.0, exhaust_fc: 300.0, pattern: [1.0, 0.82, 0.95, 0.78, 0.9, 1.0, 0.8, 0.88] },
            Layout::Flat6 => Profile { layout, cylinders: 6, turbo: true, idle_rpm: 900.0, redline: 8500.0, exhaust_fc: 640.0, pattern: [1.0, 0.86, 0.98, 0.88, 1.0, 0.86, 0.98, 0.88] },
            Layout::V12 => Profile { layout, cylinders: 12, turbo: false, idle_rpm: 800.0, redline: 8500.0, exhaust_fc: 700.0, pattern: flat },
            Layout::Electric => Profile { layout, cylinders: 0, turbo: false, idle_rpm: 0.0, redline: 16_000.0, exhaust_fc: 0.0, pattern: flat },
        }
    }

    pub fn name(&self) -> &'static str {
        match self.layout {
            Layout::Inline4 => "inline4",
            Layout::V6 => "v6",
            Layout::V8 => "v8",
            Layout::Flat6 => "flat6",
            Layout::V12 => "v12",
            Layout::Electric => "electric",
        }
    }

    /// Firing frequency (Hz) at `rpm`; for an electric motor, its main whine.
    pub fn fundamental(&self, rpm: f32) -> f32 {
        if self.layout == Layout::Electric {
            rpm / 60.0 * 8.0
        } else {
            rpm * self.cylinders as f32 / 120.0
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Bp {
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}
impl Bp {
    #[inline]
    fn run(&mut self, x: f32, c: &BpCoef) -> f32 {
        let y = c.b0 * x - c.b0 * self.x2 - c.a1 * self.y1 - c.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}
#[derive(Clone, Copy, Default)]
struct BpCoef {
    b0: f32,
    a1: f32,
    a2: f32,
}
impl BpCoef {
    fn new(fc: f32, q: f32, sr: f32) -> Self {
        let w = TAU * fc.clamp(10.0, sr * 0.45) / sr;
        let alpha = w.sin() / (2.0 * q.max(0.1));
        let a0 = 1.0 + alpha;
        BpCoef { b0: alpha / a0, a1: -2.0 * w.cos() / a0, a2: (1.0 - alpha) / a0 }
    }
}

/// One running engine.
pub struct EngineSynth {
    pub profile: Profile,
    sr: f32,
    rpm: f32,
    pub rpm_target: f32,
    load: f32,
    pub load_target: f32,
    /// position in the 720-degree cycle, 0..1
    cycle: f64,
    rng: u32,
    dc: f32,
    lp: f32,
    exhaust: Bp,
    intake: Bp,
    bov: Bp,
    ex_c: BpCoef,
    in_c: BpCoef,
    bov_c: BpCoef,
    coef_timer: u32,
    spool: f32,
    whistle: f32,
    bov_env: f32,
    pops: f32,
    pop_env: f32,
    pop_lp: f32,
    dip: f32,
    /// load a moment ago (lift-off detection)
    load_slow: f32,
    whine: [f32; 3],
    pub last_shift: bool,
}

impl EngineSynth {
    pub fn new(profile: Profile, sr: f32, seed: u32) -> Self {
        let idle = profile.idle_rpm.max(1.0);
        EngineSynth {
            profile,
            sr,
            rpm: idle,
            rpm_target: idle,
            load: 0.0,
            load_target: 0.0,
            cycle: 0.0,
            rng: seed | 1,
            dc: 0.0,
            lp: 0.0,
            exhaust: Bp::default(),
            intake: Bp::default(),
            bov: Bp::default(),
            ex_c: BpCoef::new(profile.exhaust_fc.max(50.0), 1.2, sr),
            in_c: BpCoef::new(1800.0, 0.9, sr),
            bov_c: BpCoef::new(3200.0, 1.5, sr),
            coef_timer: 0,
            spool: 0.0,
            whistle: 0.0,
            bov_env: 0.0,
            pops: 0.0,
            pop_env: 0.0,
            pop_lp: 0.0,
            dip: 0.0,
            load_slow: 0.0,
            whine: [0.0; 3],
            last_shift: false,
        }
    }

    /// New targets for this frame. `load` is throttle, 0..1; `shift` marks a gear change.
    pub fn set(&mut self, rpm: f32, load: f32, shift: bool) {
        self.rpm_target = rpm.clamp(0.0, 20_000.0);
        self.load_target = load.clamp(0.0, 1.0);
        if shift {
            self.dip = 1.0;
        }
        self.last_shift = shift;
    }

    /// Jump to the targets (no glide), for tests and the first frame.
    pub fn settle(&mut self) {
        self.rpm = self.rpm_target;
        self.load = self.load_target;
        self.load_slow = self.load;
    }

    #[cfg(test)]
    pub fn rpm(&self) -> f32 {
        self.rpm
    }

    #[inline]
    fn noise(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    pub fn next(&mut self) -> f32 {
        let sr = self.sr;
        let p = self.profile;
        self.rpm += (self.rpm_target - self.rpm) * (1.0 - (-1.0 / (0.03 * sr)).exp());
        self.load += (self.load_target - self.load) * (1.0 - (-1.0 / (0.04 * sr)).exp());
        let lifted = self.load_slow - self.load;
        self.load_slow += (self.load - self.load_slow) * (1.0 / (0.25 * sr));
        let rpm = self.rpm.max(0.0);
        let load = self.load;
        let rev = (rpm / p.redline.max(1.0)).clamp(0.0, 1.2);
        // a shift dip
        self.dip *= 1.0 - 1.0 / (0.12 * sr);
        let dip = 1.0 - 0.65 * self.dip;

        if p.layout == Layout::Electric {
            let f = p.fundamental(rpm);
            for (k, m) in [1.0f32, 2.0, 3.5].iter().enumerate() {
                self.whine[k] = (self.whine[k] + f * m / sr).fract();
            }
            let n = self.noise();
            self.lp += (n - self.lp) * 0.05;
            let s = (self.whine[0] * TAU).sin() * 0.5 + (self.whine[1] * TAU).sin() * 0.2 * (0.3 + load) + (self.whine[2] * TAU).sin() * 0.08 * load + self.lp * 0.15 * (0.2 + rev);
            return s * (0.25 + 0.5 * load + 0.25 * rev) * dip * 0.6;
        }

        // the firing cycle
        let cyl = p.cylinders.max(1) as f64;
        self.cycle = (self.cycle + rpm as f64 / 120.0 / sr as f64).fract();
        let fire = self.cycle * cyl;
        let k = fire as usize;
        let u = (fire - k as f64) as f32;
        let level = p.pattern[k % 8];
        // a smooth pulse per firing: raised cosine, sharper (more harmonics) under load and at revs
        let sharp = 1.0 + 3.0 * load + 1.5 * rev;
        let rc = 0.5 - 0.5 * (TAU * u).cos();
        let pulse = rc.powf(sharp) * level;
        // remove the pulse train's DC
        self.dc += (pulse - self.dc) * (1.0 - (-TAU * 15.0 / sr).exp());
        let pulse = pulse - self.dc;
        let fund = p.fundamental(rpm);

        // filter coefficients follow rpm, now and then
        if self.coef_timer == 0 {
            self.coef_timer = 64;
            self.ex_c = BpCoef::new(p.exhaust_fc * (0.85 + 0.4 * rev) + fund * 0.5, 1.4, sr);
            self.in_c = BpCoef::new(900.0 + 2200.0 * rev, 0.8, sr);
        }
        self.coef_timer -= 1;

        let n = self.noise();
        let exhaust = self.exhaust.run(pulse, &self.ex_c) * (0.6 + 0.8 * load);
        let intake = self.intake.run(n * (0.3 + pulse.max(0.0)), &self.in_c) * (0.05 + 0.25 * load) * rev;
        let body = pulse * (0.9 + 0.3 * load);
        let mut s = body + exhaust * 1.2 + intake;

        // turbo: spools with rpm and load, whistles, and dumps through the blow-off valve on lift
        if p.turbo {
            let target = (rev * load * 1.3).clamp(0.0, 1.0);
            let rate = if target > self.spool { 0.6 } else { 0.25 };
            self.spool += (target - self.spool) * (1.0 / (rate * sr));
            if lifted > 0.35 && self.spool > 0.4 && self.bov_env < 0.05 {
                self.bov_env = self.spool;
                self.spool *= 0.3;
            }
            self.whistle = (self.whistle + (2500.0 + 7500.0 * self.spool) / sr).fract();
            s += (self.whistle * TAU).sin() * self.spool * self.spool * 0.06;
            self.bov_env *= 1.0 - 1.0 / (0.3 * sr);
            s += self.bov.run(n, &self.bov_c) * self.bov_env * 0.9;
        }

        // crackles and pops after lifting off at revs
        if lifted > 0.3 && rpm > p.redline * 0.45 {
            self.pops = 1.0;
        }
        self.pops *= 1.0 - 1.0 / (0.9 * sr);
        if self.pops > 0.05 && load < 0.15 && (self.noise() * 0.5 + 0.5) < 0.0009 * self.pops {
            self.pop_env = 0.6 + 0.4 * (self.noise() * 0.5 + 0.5);
        }
        self.pop_env *= 1.0 - 1.0 / (0.012 * sr);
        self.pop_lp += (n * self.pop_env - self.pop_lp) * 0.35;
        s += self.pop_lp * 3.0;

        let idle_quiet = 0.35 + 0.45 * load + 0.2 * rev.min(1.0);
        s * idle_quiet * dip * 0.5
    }
}

#[cfg(test)]
pub(crate) fn render(profile: &str, rpm: f32, load: f32, seconds: f32) -> Vec<f32> {
    let mut e = EngineSynth::new(Profile::parse(profile).unwrap(), 48_000.0, 99);
    e.set(rpm, load, false);
    e.settle();
    (0..(48_000.0 * seconds) as usize).map(|_| e.next()).collect()
}

/// Strongest frequency between `lo` and `hi` Hz (1 Hz steps), by Goertzel.
#[cfg(test)]
pub(crate) fn peak_hz(x: &[f32], sr: f32, lo: f32, hi: f32) -> f32 {
    let mut best = (0.0f64, lo);
    let mut f = lo;
    while f <= hi {
        let w = std::f64::consts::TAU * f as f64 / sr as f64;
        let c = 2.0 * w.cos();
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        for v in x {
            let s = *v as f64 + c * s1 - s2;
            s2 = s1;
            s1 = s;
        }
        let p = s1 * s1 + s2 * s2 - c * s1 * s2;
        if p > best.0 {
            best = (p, f);
        }
        f += 1.0;
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_engine_fundamental_tracks_rpm_and_cylinders() {
        for (profile, cyl) in [("inline4", 4.0), ("v6", 6.0), ("v8", 8.0), ("flat6", 6.0), ("v12", 12.0)] {
            for rpm in [1500.0f32, 3000.0] {
                let x = render(profile, rpm, 0.2, 0.5);
                let want = rpm * cyl / 120.0;
                let got = peak_hz(&x[4800..], 48_000.0, 20.0, 700.0);
                assert!((got / want - 1.0).abs() < 0.04, "{profile} at {rpm} rpm: peak {got} Hz, expected {want} Hz");
            }
        }
    }

    #[test]
    fn audio_engine_is_finite_and_louder_under_load() {
        for p in PROFILES {
            let idle = render(p, 1000.0, 0.0, 0.3);
            let wot = render(p, 5000.0, 1.0, 0.3);
            let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
            assert!(idle.iter().chain(wot.iter()).all(|v| v.is_finite() && v.abs() < 4.0), "{p}");
            assert!(rms(&wot) > rms(&idle), "{p}: idle {} wot {}", rms(&idle), rms(&wot));
        }
    }

    #[test]
    fn audio_engine_lift_off_pops_and_blow_off() {
        let mut e = EngineSynth::new(Profile::parse("inline4").unwrap(), 48_000.0, 5);
        e.set(6000.0, 1.0, false);
        e.settle();
        for _ in 0..48_000 {
            e.next();
        }
        assert!(e.spool > 0.5, "spool {}", e.spool);
        e.set(5500.0, 0.0, false);
        for _ in 0..24_000 {
            e.next();
        }
        assert!(e.pops > 0.1, "pops armed");
        assert!(e.spool < 0.3, "blow-off dumped the boost: {}", e.spool);
    }
}
