//! Vehicle engines, synthesised from rpm and load.
//!
//! A four-stroke engine fires `cylinders` times every two crank revolutions, so
//! its fundamental is `rpm * cylinders / 120` Hz. Each firing is a pressure
//! pulse down one of two exhaust pipes (sharper under load, never twice the
//! same), whose echoes give the car resonances that stay put as the revs climb;
//! the order the banks fire in gives each layout its character (the cross-plane
//! V8's uneven burble, the V12's smooth wail). A silencer opens with the
//! throttle. On top: the intake, valve gear, a turbo's whistle and blow-off
//! valve, crackles and pops on lift-off, and a dip when the gearbox shifts.
//! Electric motors whine instead. Under it all the car itself: tyres on the
//! road, wind, and the squeal or scrabble of a skid.

use crate::audio_prim::{glide, sin1, Bq, Lp1, Pink, Rng, Wander};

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

/// Which exhaust bank each cylinder in the firing order empties into: a cross-plane V8 fires twice
/// running into the same bank, which is its burble.
fn banks(l: Layout) -> &'static [usize] {
    match l {
        Layout::V8 => &[0, 1, 1, 0, 1, 0, 0, 1],
        Layout::V6 | Layout::Flat6 | Layout::V12 => &[0, 1],
        _ => &[0],
    }
}

const PIPE: usize = 1024;

/// An exhaust pipe: a pressure wave runs to its open end, comes back upside down and duller, and meets
/// the next one. That gives an engine resonances that stay put while its pitch climbs.
struct Pipe {
    buf: [f32; PIPE],
    i: usize,
    len: usize,
    lp: f32,
    /// the exhaust valve opening: two smoothing stages turn each firing into a rounded pulse
    y1: f32,
    y2: f32,
}

impl Pipe {
    fn new(seconds: f32, sr: f32) -> Self {
        Pipe { buf: [0.0; PIPE], i: 0, len: ((seconds * sr) as usize).clamp(8, PIPE - 1), lp: 0.0, y1: 0.0, y2: 0.0 }
    }
    #[inline]
    fn run(&mut self, fire: f32, a: f32, refl: f32) -> f32 {
        self.y1 += a * (fire - self.y1);
        self.y2 += a * (self.y1 - self.y2);
        let back = self.buf[(self.i + PIPE - self.len) % PIPE];
        self.lp += 0.32 * (back - self.lp);
        let y = self.y2 - self.lp * refl;
        self.buf[self.i] = y;
        self.i = (self.i + 1) % PIPE;
        y
    }
}

/// How the car is moving over the road: tyres, wind and skidding.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Road {
    /// m/s
    pub speed: f32,
    /// how fast the worst tyre slides over the ground, m/s
    pub slip: f32,
    /// 1 paved (tyres squeal) .. 0 loose (they scrabble)
    pub hard: f32,
    /// 0..1
    pub wet: f32,
}

/// One running engine, and the car under it.
pub struct EngineSynth {
    pub profile: Profile,
    sr: f32,
    rpm: f32,
    pub rpm_target: f32,
    load: f32,
    pub load_target: f32,
    /// position in the 720-degree cycle, 0..1
    cycle: f64,
    rng: Rng,
    pipes: [Pipe; 2],
    bank: &'static [usize],
    muffler: Bq,
    tone: Bq,
    intake: Bq,
    valves: Bq,
    pink: Pink,
    dc: Lp1,
    out_hp: Lp1,
    puff: f32,
    tick: f32,
    timer: u32,
    /// slow wandering of the idle
    hunt: Wander,
    spool: f32,
    whistle: f32,
    bov: Bq,
    bov_env: f32,
    pops: f32,
    pop_env: f32,
    dip: f32,
    /// load a moment ago (lift-off detection)
    load_slow: f32,
    whine: [f32; 4],
    /// smoothing coefficients (fixed for the sample rate)
    k_rpm: f32,
    k_load: f32,
    k_slow: f32,
    k_dip: f32,
    k_pop: f32,
    // the road
    road: Road,
    road_t: Road,
    tyre: Bq,
    air: Lp1,
    scrub: Bq,
    squeal_ph: f32,
    squeal_f: f32,
    squeal: f32,
    wob: Wander,
    pub last_shift: bool,
}

impl EngineSynth {
    pub fn new(profile: Profile, sr: f32, seed: u32) -> Self {
        let idle = profile.idle_rpm.max(1.0);
        // hot gas carries sound at about 500 m/s: 1.5 to 3 m of pipe, there and back
        let pipe = (1.55 / profile.exhaust_fc.max(200.0)).clamp(0.002, 0.008);
        EngineSynth {
            profile,
            sr,
            rpm: idle,
            rpm_target: idle,
            load: 0.0,
            load_target: 0.0,
            cycle: 0.0,
            rng: Rng::new(seed),
            pipes: [Pipe::new(pipe, sr), Pipe::new(pipe * 1.09, sr)],
            bank: banks(profile.layout),
            muffler: Bq::lp(900.0, 0.7, sr),
            tone: Bq::bp(profile.exhaust_fc.max(50.0), 1.1, sr),
            intake: Bq::bp(900.0, 0.8, sr),
            valves: Bq::bp(3100.0, 1.6, sr),
            pink: Pink::default(),
            dc: Lp1::new(16.0, sr),
            out_hp: Lp1::new(24.0, sr),
            puff: 0.0,
            tick: 0.0,
            timer: 0,
            hunt: Wander::default(),
            spool: 0.0,
            whistle: 0.0,
            bov: Bq::bp(3200.0, 1.2, sr),
            bov_env: 0.0,
            pops: 0.0,
            pop_env: 0.0,
            dip: 0.0,
            load_slow: 0.0,
            whine: [0.0; 4],
            k_rpm: glide(0.03, sr),
            k_load: glide(0.04, sr),
            k_slow: glide(0.25, sr),
            k_dip: 1.0 - 1.0 / (0.12 * sr),
            k_pop: 1.0 - 1.0 / (0.010 * sr),
            road: Road::default(),
            road_t: Road::default(),
            tyre: Bq::bp(850.0, 0.6, sr),
            air: Lp1::new(300.0, sr),
            scrub: Bq::bp(1200.0, 0.8, sr),
            squeal_ph: 0.0,
            squeal_f: 800.0,
            squeal: 0.0,
            wob: Wander::default(),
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

    pub fn set_road(&mut self, r: Road) {
        self.road_t = Road { speed: r.speed.clamp(0.0, 120.0), slip: r.slip.clamp(0.0, 40.0), hard: r.hard.clamp(0.0, 1.0), wet: r.wet.clamp(0.0, 1.0) };
    }

    /// Jump to the targets (no glide), for tests and the first frame.
    pub fn settle(&mut self) {
        self.rpm = self.rpm_target;
        self.load = self.load_target;
        self.load_slow = self.load;
        self.road = self.road_t;
    }

    #[cfg(test)]
    pub fn rpm(&self) -> f32 {
        self.rpm
    }

    /// Filters and slow things, every 32 samples.
    fn control(&mut self) {
        const N: f32 = 32.0;
        let (p, sr) = (self.profile, self.sr);
        let dt = N / sr;
        let rev = (self.rpm / p.redline.max(1.0)).clamp(0.0, 1.2);
        let load = self.load;
        // the silencer lets more through the harder it is blown
        self.muffler.set_lp(420.0 + 2300.0 * load * (0.4 + 0.6 * rev) + 900.0 * rev, 0.75, sr);
        self.tone.set_bp(p.exhaust_fc * (0.9 + 0.25 * rev), 1.1, sr);
        self.intake.set_bp(650.0 + 1900.0 * rev, 0.8, sr);
        self.hunt.step(&mut self.rng, 0.9, dt);
        let (r, t) = (&mut self.road, self.road_t);
        let k = 1.0 - (-dt / 0.06).exp();
        r.speed += (t.speed - r.speed) * k;
        r.slip += (t.slip - r.slip) * k;
        r.hard += (t.hard - r.hard) * k;
        r.wet += (t.wet - r.wet) * k;
        self.tyre.set_bp(620.0 + 9.0 * r.speed + 500.0 * r.wet, 0.55, sr);
        self.air.set(120.0 + 16.0 * r.speed, sr);
        self.scrub.set_bp(700.0 + 60.0 * r.slip, 0.7, sr);
        // tyres squeal once they slide: the pitch drifts and drops as they slide faster
        let w = self.wob.step(&mut self.rng, 5.0, dt);
        self.squeal_f = (930.0 - 14.0 * r.slip) * (0.90 + 0.2 * w);
        let on = ((r.slip - 1.6) / 3.0).clamp(0.0, 1.0) * r.hard * (1.0 - 0.8 * r.wet) * (r.speed + r.slip).min(6.0) / 6.0;
        self.squeal += (on * (0.55 + 0.7 * w) - self.squeal) * (1.0 - (-dt / 0.03).exp());
    }

    /// Tyres, wind and skidding (0 for a car that stands still).
    #[inline]
    fn rolling(&mut self, n: f32, pink: f32) -> f32 {
        let r = self.road;
        if r.speed < 0.3 && r.slip < 0.3 {
            return 0.0;
        }
        let v = r.speed / 30.0; // 108 km/h
        // rolling noise grows with about the cube of the speed's root: +9 dB for twice as fast
        let g = v * v.sqrt();
        let mut s = self.tyre.run(n) * g * (0.13 + 0.10 * (1.0 - r.hard) + 0.12 * r.wet) + self.air.lp(pink) * g * v * 0.42;
        if r.slip > 0.8 {
            let k = ((r.slip - 0.8) / 6.0).min(1.0);
            s += self.scrub.run(n) * k * (0.22 + 0.45 * (1.0 - r.hard));
            if self.squeal > 1e-4 {
                let d = self.squeal_f / self.sr;
                self.squeal_ph = (self.squeal_ph + d * (1.0 + 0.05 * n)).fract();
                // stick, slip: a leaning wave with a rough edge
                s += (sin1(self.squeal_ph) + 0.42 * sin1(self.squeal_ph * 2.0) + 0.22 * sin1(self.squeal_ph * 3.0)) * self.squeal * 0.16 * (0.85 + 0.3 * n);
            }
        }
        s
    }

    pub fn next(&mut self) -> f32 {
        if self.timer == 0 {
            self.timer = 32;
            self.control();
        }
        self.timer -= 1;
        let sr = self.sr;
        let p = self.profile;
        self.rpm += (self.rpm_target - self.rpm) * self.k_rpm;
        self.load += (self.load_target - self.load) * self.k_load;
        let lifted = self.load_slow - self.load;
        self.load_slow += (self.load - self.load_slow) * self.k_slow;
        let rpm = self.rpm.max(0.0);
        let load = self.load;
        let rev = (rpm / p.redline.max(1.0)).clamp(0.0, 1.2);
        // a shift dip
        self.dip *= self.k_dip;
        let dip = 1.0 - 0.65 * self.dip;
        let n = self.rng.next();
        let pink = self.pink.run(n);
        let road = self.rolling(n, pink);

        if p.layout == Layout::Electric {
            // the motor's slot order, its harmonics, the reduction gear, and the inverter's carrier
            let f = p.fundamental(rpm);
            let mut s = 0.0;
            for (k, (m, g)) in [(1.0f32, 0.5), (2.0, 0.2 * (0.3 + load)), (3.5, 0.09 * load), (0.37, 0.16)].into_iter().enumerate() {
                self.whine[k] = (self.whine[k] + f * m / sr).fract();
                if f * m < sr * 0.45 {
                    s += sin1(self.whine[k]) * g;
                }
            }
            self.whistle = (self.whistle + 8000.0 / sr).fract();
            s += sin1(self.whistle) * (0.6 + 0.4 * sin1(self.whine[0])) * 0.03 * load;
            let spin = (rpm / 400.0).min(1.0);
            return s * spin * (0.10 + 0.34 * load + 0.24 * rev) * dip * 0.34 + road;
        }

        // the crank turns; each cylinder that fires sends a pulse down its pipe
        let cyl = p.cylinders.max(1) as f64;
        let idle = (1.0 - (rpm - p.idle_rpm) / 1200.0).clamp(0.0, 1.0);
        let turn = rpm as f64 * (1.0 + (self.hunt.v - 0.5) as f64 * 0.05 * idle as f64) / 120.0 / sr as f64;
        let before = self.cycle * cyl;
        self.cycle += turn;
        let after = self.cycle * cyl;
        let mut fire = [0.0f32; 2];
        if rpm > 60.0 && after.floor() > before.floor() {
            let k = after.floor() as usize % p.cylinders.max(1) as usize;
            // no two burns are alike, least of all at idle
            let burn = p.pattern[k % 8] * (1.0 + self.rng.next() * (0.05 + 0.17 * idle));
            // an impulse as strong as the time between firings is long, so the pulses fill the cycle
            fire[self.bank[k % self.bank.len()]] = burn * (1.0 / (turn * cyl)) as f32;
            self.tick = 1.0;
        }
        if self.cycle >= 1.0 {
            self.cycle -= 1.0;
        }
        // the valve is open for a fixed part of the turn, so the pulse shortens with revs, and a cylinder
        // full of pressure opens it with a crack
        let width = 0.16 / (1.0 + 1.9 * load * load + 0.4 * rev);
        let a = (turn as f32 * cyl.min(8.0) as f32 / width).min(0.6);
        let refl = 0.14 + 0.38 * load;
        let mut gas = self.pipes[0].run(fire[0], a, refl);
        if self.bank.len() > 1 {
            let other = self.pipes[1].run(fire[1], a, refl);
            gas += other;
        }
        self.puff += (gas - self.puff) * 0.05;
        let gas = self.dc.hp(gas);
        // out through the silencer; hard driving saturates the gas column (the growl)
        let drive = 0.35 + 0.9 * load;
        let x = (gas * 0.55 + self.tone.run(gas) * (0.3 + 0.9 * load)) * drive;
        let x = x / (1.0 + 0.55 * x.abs());
        let exhaust = self.muffler.run(x) / drive.sqrt();
        // the engine breathing in, and its valve gear ticking over
        let intake = self.intake.run(n) * (0.35 + self.puff.clamp(0.0, 1.5)) * (0.05 + 0.42 * load) * (0.15 + rev);
        self.tick *= 0.995;
        let valves = self.valves.run(n) * (0.018 + 0.09 * self.tick) * (0.5 + 0.9 * rev);
        let mut s = exhaust * (6.0 / cyl as f32).powf(0.3) * (0.62 + 0.10 * load - 0.10 * rev) + intake + valves;

        // turbo: spools with rpm and load, whistles, and dumps through the blow-off valve on lift
        if p.turbo {
            let target = (rev * load * 1.3).clamp(0.0, 1.0);
            let rate = if target > self.spool { 0.6 } else { 0.25 };
            self.spool += (target - self.spool) * (1.0 / (rate * sr));
            if lifted > 0.35 && self.spool > 0.4 && self.bov_env < 0.05 {
                self.bov_env = self.spool;
                self.spool *= 0.3;
            }
            self.whistle = (self.whistle + (2500.0 + 7500.0 * self.spool) * (1.0 + 0.01 * n) / sr).fract();
            s += (sin1(self.whistle) * 0.022 + n * 0.012) * self.spool * self.spool;
            self.bov_env *= 1.0 - 1.0 / (0.16 * sr);
            s += self.bov.run(n) * self.bov_env * 0.42;
        }

        // crackles and pops after lifting off at revs: fuel burning in the hot pipe
        if lifted > 0.3 && rpm > p.redline * 0.45 {
            self.pops = 1.0;
        }
        self.pops *= 1.0 - 1.0 / (0.9 * sr);
        if self.pops > 0.05 && load < 0.15 && self.rng.unit() < 14.0 * self.pops / sr {
            let k = self.rng.unit();
            self.pop_env = 0.35 + 0.65 * k * k;
            // it goes down the pipe like any other pulse
            self.pipes[0].y1 += self.pop_env * 1.1;
        }
        self.pop_env *= self.k_pop;
        s += self.tone.run(n * self.pop_env) * 0.7;

        self.out_hp.hp(s) * dip * (0.27 - 0.10 * load) + road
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
