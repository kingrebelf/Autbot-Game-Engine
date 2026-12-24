//! Sound effects synthesised from what makes them: gunshots, explosions, thunder,
//! impacts by material, breaking glass, doors, sirens, horns, fire, crowds, tools
//! and the interface.
//!
//! One-shots are recipes for one small renderer: blast waves (Friedlander pulses:
//! a sudden rise of pressure and a longer fall below normal), struck modes (damped
//! sines), noise bands that open or close as they fade, and grains (many little
//! impacts at random moments: shards, gravel, splinters). Loops (siren, horn, crowd,
//! fire) have generators of their own.
//!
//! Everything is built when the sound starts; rendering never allocates.

use crate::audio_prim::{blep, lp_a, sin1, Bq, Lp1, Ping, Pink, Rng, Wander, BLOCK};

/// What a gun sounds like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gun {
    Pistol,
    Smg,
    Rifle,
    Shotgun,
    Sniper,
    Suppressed,
}
pub const GUNS: &[&str] = &["pistol", "smg", "rifle", "shotgun", "sniper", "suppressed"];
impl Gun {
    pub fn parse(s: &str) -> Option<Gun> {
        use Gun::*;
        const ALL: [Gun; 6] = [Pistol, Smg, Rifle, Shotgun, Sniper, Suppressed];
        GUNS.iter().position(|n| *n == s).map(|i| ALL[i])
    }
    /// From a weapon's id, name or kind ("silenced 9mm pistol", "ak47", "pump shotgun").
    pub fn guess(name: &str) -> Gun {
        let n = name.to_ascii_lowercase();
        let has = |k: &[&str]| k.iter().any(|k| n.contains(k));
        if has(&["suppress", "silence"]) {
            Gun::Suppressed
        } else if has(&["shotgun", "pump", "buck"]) {
            Gun::Shotgun
        } else if has(&["sniper", "marksman", ".50", "awp", "bolt"]) {
            Gun::Sniper
        } else if has(&["smg", "uzi", "mp5", "mac10"]) {
            Gun::Smg
        } else if has(&["rifle", "ak", "m4", "carbine", "minigun", "lmg"]) {
            Gun::Rifle
        } else {
            Gun::Pistol
        }
    }
}

/// What was hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mat {
    Metal,
    /// a hollow metal thing: a car body, a bin, a barrel
    Panel,
    Wood,
    Stone,
    Glass,
    Plastic,
    Soil,
    Flesh,
}
pub const MATS: &[&str] = &["metal", "panel", "wood", "stone", "glass", "plastic", "soil", "flesh"];
impl Mat {
    pub fn parse(s: &str) -> Option<Mat> {
        use Mat::*;
        const ALL: [Mat; 8] = [Metal, Panel, Wood, Stone, Glass, Plastic, Soil, Flesh];
        MATS.iter().position(|n| *n == s).map(|i| ALL[i])
    }
    /// From an entity's material name (scene materials, physics materials), any spelling.
    pub fn guess(material: &str) -> Mat {
        if let Some(m) = Mat::parse(material) {
            return m;
        }
        let n = material.to_ascii_lowercase();
        let has = |k: &[&str]| k.iter().any(|k| n.contains(k));
        if has(&["iron", "steel", "alumin", "copper", "gold", "lead", "titan", "brass", "chrome"]) {
            Mat::Metal
        } else if has(&["glass", "ceramic", "porcelain", "ice", "crystal"]) {
            Mat::Glass
        } else if has(&["plastic", "rubber", "foam", "pvc"]) {
            Mat::Plastic
        } else if has(&["soil", "earth", "clay", "sand", "snow", "dirt", "mud", "cloth", "fabric", "grass", "wool"]) {
            Mat::Soil
        } else if has(&["flesh", "body", "skin", "meat"]) {
            Mat::Flesh
        } else if has(&["wood", "oak", "pine", "plank", "timber", "bamboo", "cardboard"]) {
            Mat::Wood
        } else {
            Mat::Stone
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ui {
    Click,
    Hover,
    Back,
    Open,
    Confirm,
    Error,
    Notify,
    Pickup,
    Cash,
}

/// A sound effect, with what shapes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fx {
    Gunshot(Gun),
    /// an empty gun's click; a magazine change
    Empty,
    Reload,
    /// 1 = a hand grenade; a car's tank is about 2
    Explosion(f32),
    /// distance of the strike in metres: near ones crack, far ones roll
    Thunder(f32),
    /// how hard, 0..1
    Impact(Mat, f32),
    /// how much glass, 0..1
    GlassBreak(f32),
    /// how bad, 0..1
    CarCrash(f32),
    DoorOpen,
    DoorClose,
    MetalDoor,
    CarDoor,
    Punch,
    Whoosh,
    Splash(f32),
    Chop,
    Crash,
    Creak,
    Thud(f32),
    Firework,
    Ui(Ui),
    // loops (play until stopped, or for the seconds given)
    Siren(u8),
    Horn,
    Alarm,
    /// voices together: how many, 0..1, and how excited, 0..1
    Crowd(f32, f32),
    Applause,
    /// size, 0..1
    Fire(f32),
}

/// Every effect `play_sound` knows by name, with what it is.
pub const NAMED: &[(&str, Fx)] = &[
    ("gunshot", Fx::Gunshot(Gun::Pistol)),
    ("gun_empty", Fx::Empty),
    ("gun_reload", Fx::Reload),
    ("explosion", Fx::Explosion(1.0)),
    ("thunder", Fx::Thunder(1500.0)),
    ("impact", Fx::Impact(Mat::Stone, 0.6)),
    ("glass_break", Fx::GlassBreak(0.7)),
    ("car_crash", Fx::CarCrash(0.7)),
    ("door_open", Fx::DoorOpen),
    ("door_close", Fx::DoorClose),
    ("door_metal", Fx::MetalDoor),
    ("car_door", Fx::CarDoor),
    ("punch", Fx::Punch),
    ("whoosh", Fx::Whoosh),
    ("firework", Fx::Firework),
    ("siren", Fx::Siren(0)),
    ("siren_yelp", Fx::Siren(1)),
    ("siren_two_tone", Fx::Siren(2)),
    ("horn", Fx::Horn),
    ("alarm", Fx::Alarm),
    ("crowd", Fx::Crowd(0.6, 0.2)),
    ("cheer", Fx::Crowd(0.9, 1.0)),
    ("applause", Fx::Applause),
    ("fire", Fx::Fire(0.6)),
    ("ui_click", Fx::Ui(Ui::Click)),
    ("ui_hover", Fx::Ui(Ui::Hover)),
    ("ui_back", Fx::Ui(Ui::Back)),
    ("ui_open", Fx::Ui(Ui::Open)),
    ("ui_confirm", Fx::Ui(Ui::Confirm)),
    ("ui_error", Fx::Ui(Ui::Error)),
    ("ui_notify", Fx::Ui(Ui::Notify)),
    ("pickup", Fx::Ui(Ui::Pickup)),
    ("cash", Fx::Ui(Ui::Cash)),
];

pub fn named(name: &str) -> Option<Fx> {
    NAMED.iter().find(|(n, _)| *n == name).map(|(_, f)| *f)
}

impl Fx {
    /// Runs on until stopped (`seconds` limits it).
    pub fn is_loop(self) -> bool {
        matches!(self, Fx::Siren(_) | Fx::Horn | Fx::Alarm | Fx::Crowd(..) | Fx::Applause | Fx::Fire(_))
    }

    /// How far it carries: full level up to the first distance (m), silent from the second. In
    /// proportion to how loud the real thing is (a shot is some 150 dB, a footstep 50).
    pub fn reach(self) -> (f32, f32) {
        match self {
            Fx::Gunshot(Gun::Suppressed) => (4.0, 250.0),
            Fx::Gunshot(_) => (15.0, 2500.0),
            Fx::Explosion(s) => (25.0 * s.max(0.3), 6000.0),
            Fx::Firework => (30.0, 4000.0),
            Fx::Thunder(_) => (3000.0, 40_000.0),
            Fx::Siren(_) => (12.0, 1500.0),
            Fx::Horn | Fx::Alarm => (8.0, 700.0),
            Fx::CarCrash(e) => (8.0 + 8.0 * e, 900.0),
            Fx::Crash => (8.0, 800.0),
            Fx::GlassBreak(_) => (5.0, 350.0),
            Fx::Crowd(n, x) => (6.0 + 14.0 * n * x, 500.0),
            Fx::Applause => (8.0, 400.0),
            Fx::Fire(s) => (2.0 + 5.0 * s, 200.0),
            Fx::Punch | Fx::Empty | Fx::Reload | Fx::Whoosh => (2.0, 60.0),
            Fx::DoorOpen | Fx::DoorClose => (2.0, 90.0),
            Fx::MetalDoor | Fx::CarDoor => (3.0, 150.0),
            _ => (4.0, 400.0),
        }
    }
}

// ------------------------------------------------------------------ the one-shot renderer

/// A blast wave: overpressure, then a shallower, longer dip. `t` seconds to where it crosses zero.
#[derive(Clone, Copy, Default)]
struct Blast {
    at: f32,
    t: f32,
    gain: f32,
}

/// A band of noise that fades, its corner gliding from `fc0` to `fc1` as it does.
#[derive(Clone, Copy, Default)]
struct Noise {
    at: f32,
    atk: f32,
    dec: f32,
    gain: f32,
    fc0: f32,
    fc1: f32,
    /// 0 = low-pass, else band-pass with this Q
    q: f32,
    f: Bq,
}

/// A struck mode: its pitch may glide by `bend` (1 = steady).
#[derive(Clone, Copy, Default)]
struct Mode {
    at: f32,
    f: f32,
    dec: f32,
    gain: f32,
    bend: f32,
    atk: f32,
    ph: f32,
}

/// A shower of small impacts: `rate` a second at `at`, thinning out over `dec` seconds.
#[derive(Clone, Copy, Default)]
struct Grains {
    at: f32,
    dec: f32,
    rate: f32,
    f: (f32, f32),
    ring: (f32, f32),
    gain: f32,
    next: f32,
}

const NB: usize = 3;
const NN: usize = 5;
const NM: usize = 8;
const NG: usize = 2;
const PINGS: usize = 24;

#[derive(Default)]
struct Shot {
    blast: [Blast; NB],
    noise: [Noise; NN],
    mode: [Mode; NM],
    grains: [Grains; NG],
    pings: [Ping; PINGS],
    ping_i: usize,
    nb: usize,
    nn: usize,
    nm: usize,
    ng: usize,
    /// saturation (0 = clean) and overall level
    drive: f32,
    level: f32,
}

impl Shot {
    fn blast(&mut self, at: f32, t: f32, gain: f32) -> &mut Self {
        if self.nb < NB {
            self.blast[self.nb] = Blast { at, t, gain };
            self.nb += 1;
        }
        self
    }
    fn lp(&mut self, at: f32, atk: f32, dec: f32, gain: f32, fc0: f32, fc1: f32) -> &mut Self {
        self.band(at, atk, dec, gain, fc0, fc1, 0.0)
    }
    #[allow(clippy::too_many_arguments)]
    fn band(&mut self, at: f32, atk: f32, dec: f32, gain: f32, fc0: f32, fc1: f32, q: f32) -> &mut Self {
        if self.nn < NN {
            self.noise[self.nn] = Noise { at, atk, dec, gain, fc0, fc1, q, f: Bq::default() };
            self.nn += 1;
        }
        self
    }
    fn mode(&mut self, at: f32, f: f32, dec: f32, gain: f32) -> &mut Self {
        self.bent(at, f, dec, gain, 1.0, 0.0004)
    }
    fn bent(&mut self, at: f32, f: f32, dec: f32, gain: f32, bend: f32, atk: f32) -> &mut Self {
        if self.nm < NM {
            self.mode[self.nm] = Mode { at, f, dec, gain, bend, atk, ph: 0.0 };
            self.nm += 1;
        }
        self
    }
    #[allow(clippy::too_many_arguments)]
    fn grains(&mut self, at: f32, dec: f32, rate: f32, f: (f32, f32), ring: (f32, f32), gain: f32) -> &mut Self {
        if self.ng < NG {
            self.grains[self.ng] = Grains { at, dec, rate, f, ring, gain, next: at };
            self.ng += 1;
        }
        self
    }

    /// When everything has faded below about -60 dB.
    fn seconds(&self) -> f32 {
        let mut e = 0.02f32;
        for b in &self.blast[..self.nb] {
            e = e.max(b.at + b.t * 9.0);
        }
        for n in &self.noise[..self.nn] {
            e = e.max(n.at + n.atk + n.dec * 7.0);
        }
        for m in &self.mode[..self.nm] {
            e = e.max(m.at + m.dec * 7.0);
        }
        for g in &self.grains[..self.ng] {
            e = e.max(g.at + g.dec * 5.0 + g.ring.1 * 7.0);
        }
        e
    }

    fn fill(&mut self, out: &mut [f32], t0: f32, sr: f32, rng: &mut Rng) {
        let dt = 1.0 / sr;
        let n = out.len();
        let end = t0 + n as f32 * dt;
        let on = |at: f32| at < end;
        for b in self.blast[..self.nb].iter().filter(|b| on(b.at)) {
            for (i, o) in out.iter_mut().enumerate() {
                let x = (t0 + i as f32 * dt - b.at) / b.t;
                if (0.0..9.0).contains(&x) {
                    *o += b.gain * (1.0 - x) * (-x).exp() * (x * 12.0).min(1.0);
                }
            }
        }
        for l in self.noise[..self.nn].iter_mut().filter(|l| on(l.at)) {
            let env = |t: f32| if t <= 0.0 { 0.0 } else { (t / l.atk).min(1.0) * (-(t - l.atk).max(0.0) / l.dec).exp() };
            let t = (t0 - l.at).max(0.0);
            let (e0, e1) = (env(t0 - l.at), env(end - l.at));
            if e0.max(e1) < 1e-5 && t > l.atk {
                continue;
            }
            let k = (-t / (l.dec * 0.8)).exp();
            let fc = l.fc1 * (l.fc0 / l.fc1).powf(k);
            if l.q > 0.0 { l.f.set_bp(fc, l.q, sr) } else { l.f.set_lp(fc, 0.6, sr) }
            // narrow bands of noise carry less: bring them back up
            let g = l.gain * (9000.0 / fc.max(60.0)).sqrt().min(9.0) * if l.q > 0.0 { l.q.max(0.5).sqrt() } else { 0.7 };
            let step = (e1 - e0) / n as f32;
            for (i, o) in out.iter_mut().enumerate() {
                *o += l.f.run(rng.next()) * g * (e0 + step * i as f32);
            }
        }
        for m in self.mode[..self.nm].iter_mut().filter(|m| on(m.at)) {
            let k = (-dt / m.dec).exp();
            let ts = t0 - m.at;
            let mut e = (-ts.max(0.0) / m.dec).exp();
            if e < 1e-4 {
                continue;
            }
            let f = m.f * (1.0 + (m.bend - 1.0) * (1.0 - e));
            for (i, o) in out.iter_mut().enumerate() {
                let t = ts + i as f32 * dt;
                if t < 0.0 {
                    continue;
                }
                m.ph += f * dt;
                e *= k;
                *o += sin1(m.ph) * e * m.gain * (t / m.atk).min(1.0);
            }
        }
        for g in self.grains[..self.ng].iter_mut() {
            while g.next < end {
                let u = (g.next - g.at) / g.dec;
                if u > 5.0 {
                    g.next = f32::INFINITY;
                    break;
                }
                let r = rng.unit();
                let f = g.f.0 * (g.f.1 / g.f.0).powf(rng.unit());
                let ring = g.ring.0 + (g.ring.1 - g.ring.0) * rng.unit();
                // many little ones, a few big ones
                let gain = g.gain * (0.12 + r * r * r) * (-u * 0.6).exp();
                let gain = if rng.next() < 0.0 { -gain } else { gain };
                self.pings[self.ping_i] = Ping::strike(f, ring, gain, 0.0, sr).after(g.next - t0, sr);
                self.ping_i = (self.ping_i + 1) % PINGS;
                g.next += rng.wait(g.rate * (-u).exp().max(0.02));
            }
        }
        for p in self.pings.iter_mut().filter(|p| p.left > 0) {
            p.add_mono(out);
        }
        if self.drive > 0.0 {
            let k = self.level / self.drive;
            for o in out.iter_mut() {
                let x = *o * self.drive;
                *o = x / (1.0 + x.abs()) * k * (1.0 + self.drive);
            }
        } else {
            for o in out.iter_mut() {
                *o *= self.level;
            }
        }
    }
}

/// The recipe of a one-shot. `v` 0..1 varies it so no two are the same.
fn recipe(fx: Fx, v: f32, rng: &mut Rng) -> Shot {
    let mut s = Shot { level: 1.0, ..Default::default() };
    let vary = 0.93 + 0.14 * v;
    match fx {
        // muzzle blast (its length grows with the charge), the hot gas behind it, the action, and
        // the shot coming back off the ground and everything around
        Fx::Gunshot(g) => {
            let (t, bright, body, low, low_dec, tail, tail_dec, crack) = match g {
                Gun::Pistol => (0.0007, 9000.0, 0.030, 155.0, 0.040, 0.10, 0.28, 0.0),
                Gun::Smg => (0.0006, 9500.0, 0.024, 170.0, 0.032, 0.08, 0.24, 0.0),
                Gun::Rifle => (0.0012, 11000.0, 0.045, 110.0, 0.065, 0.15, 0.50, 0.7),
                Gun::Shotgun => (0.0017, 6000.0, 0.075, 80.0, 0.095, 0.16, 0.50, 0.0),
                Gun::Sniper => (0.0020, 10000.0, 0.080, 68.0, 0.120, 0.20, 0.85, 0.9),
                Gun::Suppressed => (0.0011, 2600.0, 0.020, 210.0, 0.022, 0.015, 0.10, 0.0),
            };
            let k = if g == Gun::Suppressed { 0.22 } else { 1.0 };
            if crack > 0.0 {
                // the bullet's own shock: a much shorter wave
                s.blast(0.0, 0.00016, crack);
            }
            s.blast(0.0006, t * vary, 1.5 * k);
            // the ground sends it back a few milliseconds later
            s.blast(0.0006 + 0.0065 + 0.004 * v, t * 1.3, -0.5 * k);
            s.lp(0.0, 0.0004, body * vary, 0.95 * k, bright, 900.0);
            s.bent(0.0005, low * vary, low_dec, 0.6 * k, 0.6, 0.001);
            s.lp(0.012, 0.03, tail_dec, tail, 2400.0, 320.0);
            // the slide or bolt
            let at = 0.028 + 0.03 * v;
            s.mode(at, 2750.0 * vary, 0.006, 0.10).mode(at + 0.022, 1900.0 * vary, 0.009, 0.08);
            s.drive = if g == Gun::Suppressed { 0.6 } else { 3.2 };
            s.level = 0.92;
        }
        Fx::Empty => {
            s.mode(0.0, 3300.0 * vary, 0.005, 0.3).mode(0.001, 1650.0 * vary, 0.008, 0.25);
            s.band(0.0, 0.0003, 0.004, 0.2, 5000.0, 3000.0, 1.0);
        }
        Fx::Reload => {
            for (k, (at, f)) in [(0.0, 1500.0), (0.42, 1150.0), (0.75, 2100.0), (0.84, 1500.0)].into_iter().enumerate() {
                let at = at * vary;
                s.mode(at, f * vary, 0.012, 0.22).mode(at + 0.001, f * 2.31, 0.007, 0.14);
                if k < 3 {
                    s.band(at, 0.001, 0.018, 0.16, 3800.0, 1800.0, 0.9);
                }
            }
            s.band(0.22, 0.08, 0.03, 0.05, 2600.0, 3400.0, 1.2); // the magazine sliding in
        }
        Fx::Explosion(size) => {
            let k = size.clamp(0.2, 4.0).powf(0.4);
            s.blast(0.0, 0.007 * k * vary, 1.8);
            s.blast(0.018 * k, 0.016 * k, -0.6);
            s.lp(0.0, 0.001, 0.16 * k, 1.0, 7000.0, 180.0);
            s.lp(0.01, 0.03, 0.75 * k, 0.55, 700.0, 55.0);
            s.lp(0.12, 0.25, 1.2 * k, 0.11, 420.0, 140.0); // rolling away over the land
            s.bent(0.0, 62.0 / k, 0.34 * k, 1.3, 0.5, 0.003);
            // earth and splinters coming down
            s.grains(0.35 * k, 0.75 * k, 70.0, (300.0, 3500.0), (0.002, 0.012), 0.09);
            s.drive = 4.0;
            s.level = 0.97;
        }
        Fx::Firework => {
            s.blast(0.0, 0.004, 1.4);
            s.lp(0.0, 0.001, 0.10, 0.8, 5000.0, 200.0);
            s.lp(0.02, 0.05, 0.8, 0.18, 600.0, 150.0);
            s.bent(0.0, 95.0, 0.16, 0.9, 0.5, 0.002);
            s.grains(0.45, 0.55, 90.0, (1500.0, 7000.0), (0.0008, 0.004), 0.5); // the crackle of the stars
            s.drive = 2.5;
            s.level = 0.9;
        }
        Fx::Impact(m, e) => impact(&mut s, m, e.clamp(0.02, 1.0), vary, v, rng),
        Fx::GlassBreak(e) => {
            let e = e.clamp(0.1, 1.0);
            s.band(0.0, 0.0004, 0.018, 0.6 * e, 7500.0, 4500.0, 0.6);
            s.mode(0.0, 1250.0 * vary, 0.02, 0.35 * e).mode(0.0, 2830.0 * vary, 0.03, 0.25 * e).mode(0.001, 180.0, 0.025, 0.4 * e);
            s.grains(0.008, 0.09, 520.0 * e + 80.0, (2600.0, 11_000.0), (0.004, 0.035), 0.45);
            s.grains(0.28, 0.28, 60.0 * e + 12.0, (3200.0, 9000.0), (0.01, 0.06), 0.22); // pieces landing
            s.level = 0.8;
        }
        Fx::CarCrash(e) => {
            let e = e.clamp(0.05, 1.0);
            s.lp(0.0, 0.002, 0.10 + 0.08 * e, 1.0, 1400.0, 90.0);
            s.bent(0.0, 72.0 * vary, 0.11, 1.2, 0.6, 0.003);
            // sheet metal folding: a dense run of low, short rings
            for f in [212.0, 341.0, 505.0, 790.0, 1130.0] {
                s.mode(0.002 + 0.012 * rng.unit(), f * vary, 0.05 + 0.07 * rng.unit(), 0.22 * e);
            }
            s.grains(0.0, 0.10 + 0.12 * e, 380.0, (380.0, 3600.0), (0.003, 0.02), 0.5);
            if e > 0.35 {
                s.grains(0.03, 0.22, 420.0 * e, (3000.0, 10_000.0), (0.004, 0.03), 0.28 * e); // glass
            }
            s.band(0.05, 0.05, 0.16, 0.14 * e, 2300.0, 900.0, 1.1); // scraping to a stop
            s.drive = 1.6;
            s.level = 0.55 + 0.4 * e;
        }
        Fx::DoorOpen => {
            s.mode(0.0, 1480.0 * vary, 0.010, 0.22).mode(0.002, 620.0 * vary, 0.018, 0.22).mode(0.075, 1130.0 * vary, 0.009, 0.16);
            s.band(0.0, 0.0008, 0.008, 0.18, 4000.0, 2000.0, 0.8);
            s.lp(0.09, 0.18, 0.12, 0.05, 500.0, 300.0); // the leaf moving air
            s.bent(0.14, 340.0 * vary, 0.16, 0.035, 1.35, 0.06); // a hinge
        }
        Fx::DoorClose => {
            s.bent(0.0, 96.0 * vary, 0.055, 0.85, 0.85, 0.002).mode(0.0, 187.0 * vary, 0.045, 0.45).mode(0.001, 410.0 * vary, 0.022, 0.2);
            s.lp(0.0, 0.001, 0.022, 0.5, 2600.0, 500.0);
            s.mode(0.016, 1350.0 * vary, 0.010, 0.22).mode(0.031, 2050.0 * vary, 0.007, 0.14); // the latch
            s.level = 0.9;
        }
        Fx::MetalDoor => {
            for (f, d, g) in [(88.0, 0.14, 0.7), (173.0, 0.30, 0.35), (297.0, 0.42, 0.24), (521.0, 0.34, 0.18), (846.0, 0.22, 0.13), (1370.0, 0.12, 0.09)] {
                s.mode(0.0, f * vary, d, g);
            }
            s.lp(0.0, 0.001, 0.02, 0.5, 4500.0, 700.0);
            s.mode(0.03, 2300.0, 0.012, 0.18);
            s.level = 0.85;
        }
        Fx::CarDoor => {
            s.bent(0.0, 78.0 * vary, 0.050, 0.9, 0.85, 0.002).mode(0.0, 155.0 * vary, 0.032, 0.4).mode(0.0, 330.0 * vary, 0.022, 0.2);
            s.lp(0.0, 0.0015, 0.016, 0.5, 1800.0, 400.0);
            s.mode(0.011, 1750.0 * vary, 0.008, 0.16).mode(0.019, 2600.0, 0.005, 0.1);
        }
        Fx::Punch => {
            s.bent(0.0, 115.0 * vary, 0.035, 1.0, 0.55, 0.002);
            s.lp(0.0, 0.0015, 0.018, 0.8, 2600.0, 350.0);
            s.band(0.002, 0.001, 0.012, 0.35, 1400.0, 900.0, 1.0);
        }
        Fx::Whoosh => {
            s.band(0.0, 0.09, 0.05, 0.4, 500.0, 1500.0, 1.3);
            s.band(0.02, 0.09, 0.06, 0.2, 1500.0, 700.0, 1.0);
        }
        Fx::Splash(e) => {
            let e = e.clamp(0.1, 1.0);
            s.band(0.0, 0.004, 0.06 + 0.05 * e, 0.5, 2600.0, 1100.0, 0.5);
            s.lp(0.0, 0.004, 0.05, 0.5 * e, 500.0, 200.0);
            s.bent(0.015, 130.0, 0.07, 0.4 * e, 1.7, 0.01); // the cavity closing
            s.band(0.07, 0.07, 0.20 + 0.1 * e, 0.16 * e, 3600.0, 2600.0, 0.6); // spray falling back
            s.grains(0.05, 0.25, 160.0 * e + 40.0, (420.0, 3200.0), (0.004, 0.022), 0.30); // bubbles
            s.level = 0.75;
        }
        Fx::Chop => {
            s.band(0.0, 0.0003, 0.0035, 0.8, 5200.0, 2800.0, 0.6);
            for (f, d, g) in [(172.0, 0.034, 0.65), (395.0, 0.026, 0.55), (742.0, 0.017, 0.4), (1230.0, 0.011, 0.3), (2150.0, 0.006, 0.2)] {
                s.mode(0.0, f * vary, d, g);
            }
            s.grains(0.004, 0.022, 420.0, (900.0, 4200.0), (0.0015, 0.005), 0.28); // fibres giving way
            s.lp(0.0, 0.001, 0.016, 0.35, 900.0, 250.0);
            s.level = 0.85;
        }
        Fx::Crash => {
            // a tree comes down: branches first, the trunk, then leaves settling
            s.bent(0.05, 52.0 * vary, 0.20, 1.1, 0.7, 0.006).bent(0.24, 44.0 * vary, 0.16, 0.5, 0.7, 0.006);
            s.lp(0.03, 0.01, 0.28, 0.7, 900.0, 80.0);
            s.band(0.0, 0.06, 0.30, 0.38, 5200.0, 3000.0, 0.5);
            s.band(0.45, 0.35, 0.45, 0.10, 5600.0, 4200.0, 0.6);
            s.grains(0.0, 0.32, 150.0, (420.0, 3400.0), (0.002, 0.012), 0.75);
            s.grains(0.5, 0.6, 24.0, (900.0, 4500.0), (0.001, 0.006), 0.35);
            s.drive = 0.8;
            s.level = 0.85;
        }
        Fx::Creak => {}
        Fx::Thud(f) => {
            s.bent(0.0, f * vary, 0.075, 1.0, 0.6, 0.0025);
            s.lp(0.0, 0.0015, 0.024, 0.6, 1500.0, 160.0);
            s.mode(0.0, f * 2.7 * vary, 0.028, 0.25);
            s.level = 0.85;
        }
        Fx::Ui(u) => {
            match u {
                Ui::Click => s.mode(0.0, 1750.0, 0.009, 0.42).mode(0.0, 3520.0, 0.005, 0.16).mode(0.0, 620.0, 0.010, 0.18),
                Ui::Hover => s.bent(0.0, 2350.0, 0.007, 0.12, 1.0, 0.0015),
                Ui::Back => s.mode(0.0, 1120.0, 0.012, 0.36).mode(0.034, 830.0, 0.014, 0.30),
                Ui::Open => s.bent(0.0, 587.0, 0.05, 0.22, 1.0, 0.004).bent(0.05, 880.0, 0.08, 0.24, 1.0, 0.004),
                Ui::Confirm => s.bent(0.0, 659.3, 0.10, 0.26, 1.0, 0.003).bent(0.085, 987.8, 0.18, 0.28, 1.0, 0.003).bent(0.085, 1975.5, 0.08, 0.06, 1.0, 0.003),
                Ui::Error => s.bent(0.0, 233.1, 0.07, 0.42, 1.0, 0.004).bent(0.0, 246.9, 0.07, 0.30, 1.0, 0.004).bent(0.13, 185.0, 0.11, 0.42, 1.0, 0.004).bent(0.13, 196.0, 0.11, 0.28, 1.0, 0.004),
                Ui::Notify => s.bent(0.0, 1046.5, 0.16, 0.24, 1.0, 0.002).bent(0.12, 1568.0, 0.26, 0.22, 1.0, 0.002),
                Ui::Pickup => s.bent(0.0, 740.0, 0.035, 0.26, 1.25, 0.002).bent(0.045, 1110.0, 0.06, 0.24, 1.1, 0.002),
                Ui::Cash => {
                    s.grains(0.0, 0.07, 95.0, (3800.0, 8200.0), (0.015, 0.05), 0.24);
                    s.mode(0.09, 2637.0, 0.22, 0.22).mode(0.09, 5290.0, 0.12, 0.08)
                }
            };
            if u == Ui::Click {
                s.band(0.0, 0.0002, 0.002, 0.14, 6000.0, 4000.0, 0.7);
            }
        }
        _ => {}
    }
    s
}

/// Struck things ring at their own modes; harder hits are louder and brighter.
fn impact(s: &mut Shot, m: Mat, e: f32, vary: f32, v: f32, rng: &mut Rng) {
    // the size of the thing hit is not known: a random one, up to an octave apart
    let size = vary * (0.75 + 0.5 * rng.unit());
    let (modes, ring): (&[(f32, f32, f32)], f32) = match m {
        Mat::Metal => (&[(612.0, 0.9, 0.35), (1687.0, 0.7, 0.30), (3307.0, 0.45, 0.22), (5466.0, 0.25, 0.14), (8160.0, 0.12, 0.08)], 0.32),
        Mat::Panel => (&[(118.0, 0.5, 0.55), (237.0, 0.8, 0.35), (411.0, 1.0, 0.25), (688.0, 0.7, 0.16), (1240.0, 0.4, 0.10)], 0.13),
        Mat::Wood => (&[(182.0, 1.0, 0.65), (436.0, 0.7, 0.45), (905.0, 0.45, 0.28), (1630.0, 0.25, 0.15)], 0.032),
        Mat::Stone => (&[(330.0, 0.5, 0.65), (1420.0, 1.0, 0.60), (2650.0, 0.7, 0.45), (4100.0, 0.5, 0.22)], 0.013),
        Mat::Glass => (&[(1190.0, 0.8, 0.30), (2780.0, 1.0, 0.30), (4870.0, 0.7, 0.20), (7420.0, 0.4, 0.12)], 0.11),
        Mat::Plastic => (&[(265.0, 1.0, 0.55), (610.0, 0.7, 0.35), (1180.0, 0.4, 0.16)], 0.019),
        Mat::Soil => (&[(74.0, 1.0, 0.9), (152.0, 0.6, 0.35)], 0.040),
        Mat::Flesh => (&[(96.0, 1.0, 0.9), (214.0, 0.6, 0.3)], 0.028),
    };
    let hard = !matches!(m, Mat::Soil | Mat::Flesh);
    for (k, (f, d, g)) in modes.iter().enumerate() {
        // high modes need a sharp blow
        let up = (0.25 + 0.75 * e).powf(k as f32 * 0.8);
        s.bent(0.0, f * size, d * ring, g * up, if hard { 1.0 } else { 0.7 }, 0.0003 + (1.0 - e) * 0.0015 + if hard { 0.0 } else { 0.002 });
    }
    // the contact itself, and the ground giving a thump
    s.lp(0.0, 0.0004, if hard { 0.005 } else { 0.016 }, if hard { 0.45 } else { 0.55 }, 1200.0 + 8000.0 * e * if hard { 1.0 } else { 0.25 }, 400.0);
    s.bent(0.0, 88.0 * vary, 0.045, if hard { 0.15 * e } else { 0.5 * e }, 0.7, 0.002);
    if matches!(m, Mat::Stone) {
        s.grains(0.01, 0.06, 130.0 * e, (900.0, 5200.0), (0.001, 0.004), 0.25);
    }
    if matches!(m, Mat::Soil) {
        s.grains(0.015, 0.06, 110.0 * e, (350.0, 1800.0), (0.001, 0.004), 0.2);
    }
    // it may bounce
    if hard && v > 0.45 {
        let at = 0.09 + 0.14 * v * e;
        let (f, d, g) = modes[1.min(modes.len() - 1)];
        s.mode(at, f * size, d * ring * 0.8, g * 0.35 * e);
    }
    s.level = (0.25 + 0.75 * e.sqrt()) * 0.95;
}

// ------------------------------------------------------------------ thunder

/// Lightning is a crooked line kilometres long that heats all at once: its sound arrives piece by
/// piece, nearest first, and the air (which eats the highs) stretches a crack into a roll.
struct Thunder {
    /// arrivals: (seconds, pulse length, gain)
    claps: [(f32, f32, f32); 48],
    n: usize,
    lp: [Lp1; 2],
    rumble: Bq,
    pink: Pink,
    roll: Wander,
    roll_v: f32,
    dec: f32,
    near: f32,
}

impl Thunder {
    fn new(dist: f32, sr: f32, rng: &mut Rng) -> Self {
        let d = dist.clamp(80.0, 20_000.0);
        let near = (1.0 - (d - 200.0) / 2500.0).clamp(0.0, 1.0);
        let spread = 0.7 + 2.2 * (d / 4000.0).min(1.0) + rng.unit() * 1.2;
        let mut claps = [(0.0, 0.0, 0.0); 48];
        let mut n = 0;
        // three or four main bends, each a cluster of segments
        let bends = 3 + (rng.unit() * 2.0) as usize;
        for b in 0..bends {
            let at = if b == 0 { 0.0 } else { spread * rng.unit() };
            let g = if b == 0 { 1.0 } else { 0.35 + 0.5 * rng.unit() };
            for k in 0..12 {
                if n < claps.len() {
                    let jitter = if k == 0 { 0.0 } else { (0.02 + 0.25 * (1.0 - near)) * rng.unit() * (k as f32 / 4.0) };
                    claps[n] = (at + jitter, 0.003 + 0.010 * rng.unit() + 0.012 * (1.0 - near), g * (0.3 + 0.7 * rng.unit()) * if rng.unit() < 0.3 { -1.0 } else { 1.0 });
                    n += 1;
                }
            }
        }
        let fc = (3_800_000.0 / (d * d.sqrt()) * 10.0).clamp(95.0, 9000.0);
        Thunder { claps, n, lp: [Lp1::new(fc, sr), Lp1::new(fc * 1.6, sr)], rumble: Bq::lp((fc * 0.6).clamp(60.0, 170.0), 0.8, sr), pink: Pink::default(), roll: Wander::default(), roll_v: 0.5, dec: 1.6 + 1.6 * (d / 5000.0).min(1.0), near }
    }
    fn seconds(&self) -> f32 {
        self.dec * 5.5
    }
    fn fill(&mut self, out: &mut [f32], t0: f32, sr: f32, rng: &mut Rng) {
        let dt = 1.0 / sr;
        let n = out.len();
        let r0 = self.roll_v;
        self.roll_v = self.roll.step(rng, 3.0, n as f32 * dt).powi(2) * 2.0;
        let env = |t: f32| (t / 0.05).min(1.0) * (-t / self.dec).exp();
        let (e0, e1) = (env(t0) * (0.25 + r0), env(t0 + n as f32 * dt) * (0.25 + self.roll_v));
        let mut x = [0.0f32; BLOCK];
        for (at, len, g) in &self.claps[..self.n] {
            if t0 + n as f32 * dt < *at || t0 > at + len * 8.0 {
                continue;
            }
            for (i, x) in x[..n].iter_mut().enumerate() {
                let u = (t0 + i as f32 * dt - at) / len;
                if (0.0..8.0).contains(&u) {
                    *x += g * (1.0 - u) * (-u).exp() * (u * 8.0).min(1.0);
                }
            }
        }
        // a near strike tears: noise rides on the front
        let tear = self.near * self.near * (-t0 / 0.09).exp() * 0.9;
        for (i, o) in out.iter_mut().enumerate() {
            let w = rng.next();
            let y = self.lp[0].lp(x[i] + w * tear);
            let y = self.lp[1].lp(y);
            let r = self.rumble.run(self.pink.run(w)) * (e0 + (e1 - e0) * i as f32 / n as f32) * 5.5;
            let s = y * (0.9 + 0.9 * self.near) + r;
            *o += s / (1.0 + 0.45 * s.abs()) * 0.95;
        }
    }
}

// ------------------------------------------------------------------ loops

struct Talker {
    f0: f32,
    f0_t: f32,
    ph: f32,
    form: [f32; 2],
    want: [f32; 2],
    bp: [Bq; 2],
    env: f32,
    env_t: f32,
    left: f32,
    gain: f32,
    scale: f32,
}

const TALKERS: usize = 14;
const VOWELS: [[f32; 2]; 6] = [[730.0, 1150.0], [530.0, 1840.0], [300.0, 2250.0], [560.0, 880.0], [330.0, 900.0], [620.0, 1250.0]];

enum Loop {
    Siren { kind: u8, ph: f32, t: f32, f: f32, bp: [Bq; 2] },
    Horn { ph: [f32; 2], bp: Bq, hp: Lp1 },
    Alarm { ph: f32, t: f32, bp: Bq },
    Crowd { talk: Box<[Talker; TALKERS]>, n: usize, bed: Bq, pink: Pink, swell: Wander, excited: f32, density: f32 },
    Clap { next: f32, pings: [Ping; PINGS], i: usize, swell: Wander, bed: Bq },
    Fire { size: f32, roar: Bq, pink: Pink, hiss: Bq, w: [Wander; 2], next: f32, pings: [Ping; PINGS], i: usize },
}

impl Loop {
    fn new(fx: Fx, sr: f32, rng: &mut Rng) -> Option<Loop> {
        Some(match fx {
            Fx::Siren(kind) => Loop::Siren { kind, ph: 0.0, t: rng.unit() * 4.0, f: 600.0, bp: [Bq::bp(1150.0, 1.1, sr), Bq::bp(2600.0, 1.6, sr)] },
            Fx::Horn => Loop::Horn { ph: [0.0, 0.3], bp: Bq::bp(2100.0, 0.7, sr), hp: Lp1::new(260.0, sr) },
            Fx::Alarm => Loop::Alarm { ph: 0.0, t: 0.0, bp: Bq::bp(2500.0, 0.8, sr) },
            Fx::Crowd(density, excited) => {
                let mut one = |_: usize| {
                    let woman = rng.unit() < 0.5;
                    let f0 = if woman { rng.range(175.0, 245.0) } else { rng.range(92.0, 145.0) } * (1.0 + 0.55 * excited);
                    let gain = rng.unit();
                    let v = VOWELS[(rng.unit() * 6.0) as usize % 6];
                    Talker { f0, f0_t: f0, ph: rng.unit(), form: v, want: v, bp: Default::default(), env: 0.0, env_t: 0.0, left: rng.unit() * 0.4, gain: 0.25 + 0.75 * gain * gain, scale: if woman { 1.16 } else { 1.0 } }
                };
                Loop::Crowd { talk: Box::new(std::array::from_fn(&mut one)), n: 4 + (density * 10.0) as usize, bed: Bq::bp(560.0 + 500.0 * excited, 0.5, sr), pink: Pink::default(), swell: Wander::default(), excited, density }
            }
            Fx::Applause => Loop::Clap { next: 0.0, pings: Default::default(), i: 0, swell: Wander::default(), bed: Bq::bp(1700.0, 0.5, sr) },
            Fx::Fire(size) => Loop::Fire { size, roar: Bq::bp(150.0 + 160.0 * size, 0.45, sr), pink: Pink::default(), hiss: Bq::bp(3800.0, 0.5, sr), w: Default::default(), next: 0.0, pings: Default::default(), i: 0 },
            _ => return None,
        })
    }

    fn fill(&mut self, out: &mut [f32], sr: f32, rng: &mut Rng) {
        let n = out.len();
        let dt = 1.0 / sr;
        let block = n as f32 * dt;
        match self {
            Loop::Siren { kind, ph, t, f, bp } => {
                *t += block;
                // how an electronic siren sweeps: up fast and down slowly, or a quick yelp, or two notes
                let want = match kind {
                    0 => {
                        let u = (*t / 4.6).fract();
                        let k = if u < 0.35 { u / 0.35 } else { 1.0 - (u - 0.35) / 0.65 };
                        620.0 * (1450.0f32 / 620.0).powf(k * k * (3.0 - 2.0 * k))
                    }
                    1 => {
                        let u = (*t / 0.34).fract();
                        650.0 * (1500.0f32 / 650.0).powf(if u < 0.4 { u / 0.4 } else { 1.0 - (u - 0.4) / 0.6 })
                    }
                    _ => if (*t / 1.0).fract() < 0.5 { 580.0 } else { 435.0 },
                };
                let k = 1.0 - (-block / if *kind > 1 { 0.006 } else { 0.02 }).exp();
                let f1 = *f + (want - *f) * k;
                for (i, o) in out.iter_mut().enumerate() {
                    let d = (*f + (f1 - *f) * i as f32 / n as f32) * dt;
                    *ph += d;
                    *ph -= ph.floor();
                    // a square wave driving a horn
                    let half = (*ph + 0.5).fract();
                    let sq = if *ph < 0.5 { 1.0 } else { -1.0 } + blep(*ph, d) - blep(half, d);
                    *o += (bp[0].run(sq) * 0.75 + bp[1].run(sq) * 0.45 + sq * 0.08) * 0.17;
                }
                *f = f1;
            }
            Loop::Horn { ph, bp, hp } => {
                for o in out.iter_mut() {
                    let mut s = 0.0;
                    for (p, f) in ph.iter_mut().zip([405.0f32, 510.0]) {
                        *p = (*p + f * dt).fract();
                        // a diaphragm slapping its stop: a narrow pulse, all harmonics
                        let x = sin1(*p) * 2.6 + 0.8;
                        s += x / (1.0 + x.abs());
                    }
                    let y = hp.hp(s);
                    *o += (y * 0.28 + bp.run(y) * 0.5) * 0.5;
                }
            }
            Loop::Alarm { ph, t, bp } => {
                for o in out.iter_mut() {
                    *t += dt;
                    let u = (*t * 2.6).fract();
                    let d = (1500.0 + 1300.0 * u) * dt;
                    *ph = (*ph + d).fract();
                    let half = (*ph + 0.5).fract();
                    let sq = if *ph < 0.5 { 1.0 } else { -1.0 } + blep(*ph, d) - blep(half, d);
                    *o += bp.run(sq) * 0.14 * (u * 60.0).min(1.0) * ((1.0 - u) * 60.0).min(1.0);
                }
            }
            Loop::Crowd { talk, n: people, bed, pink, swell, excited, density } => {
                let x = *excited;
                let sw = swell.step(rng, 0.35, block);
                for k in talk[..(*people).min(TALKERS)].iter_mut() {
                    k.left -= block;
                    if k.left <= 0.0 {
                        // the next syllable, or a breath
                        let talks = rng.unit() < 0.68 + 0.3 * x;
                        k.env_t = if talks { 0.5 + 0.5 * rng.unit() } else { 0.0 };
                        k.left = if x > 0.6 { rng.range(0.35, 1.1) } else if talks { rng.range(0.09, 0.24) } else { rng.range(0.15, 0.7) };
                        k.want = if x > 0.6 { VOWELS[[0, 3, 5][(rng.unit() * 3.0) as usize % 3]] } else { VOWELS[(rng.unit() * 6.0) as usize % 6] };
                        k.f0_t = k.f0 * 2f32.powf(rng.next() * (0.25 + 0.25 * x));
                    }
                    let g = 1.0 - (-block / 0.03).exp();
                    for j in 0..2 {
                        k.form[j] += (k.want[j] - k.form[j]) * g;
                        k.bp[j].set_bp(k.form[j] * k.scale, [6.0, 9.0][j], sr);
                    }
                    let e1 = k.env + (k.env_t - k.env) * g;
                    k.f0_t = k.f0_t.max(60.0);
                    let d = k.f0_t * dt;
                    for (i, o) in out.iter_mut().enumerate() {
                        k.ph = (k.ph + d).fract();
                        let e = k.env + (e1 - k.env) * i as f32 / n as f32;
                        let src = 1.0 - 2.0 * k.ph + blep(k.ph, d);
                        *o += (k.bp[0].run(src) + k.bp[1].run(src) * 0.5) * e * k.gain * (0.15 - 0.07 * x);
                    }
                    k.env = e1;
                }
                let g = (0.05 + 0.10 * *density) * (0.6 + 0.8 * sw) * (1.0 + 0.3 * x);
                for o in out.iter_mut() {
                    *o += bed.run(pink.run(rng.next())) * g * 3.0;
                }
            }
            Loop::Clap { next, pings, i, swell, bed } => {
                let sw = 0.5 + swell.step(rng, 0.25, block);
                *next -= block;
                while *next <= 0.0 {
                    let g = (0.08 + 0.22 * rng.unit().powi(3)) * rng.next().signum();
                    pings[*i] = Ping::strike(rng.range(900.0, 2700.0), rng.range(0.0008, 0.0028), g, 0.0, sr).after(block + *next, sr);
                    *i = (*i + 1) % PINGS;
                    *next += rng.wait(260.0 * sw);
                }
                for p in pings.iter_mut().filter(|p| p.left > 0) {
                    p.add_mono(out);
                }
                for o in out.iter_mut() {
                    *o += bed.run(rng.next()) * 0.16 * sw;
                }
            }
            Loop::Fire { size, roar, pink, hiss, w, next, pings, i } => {
                let a = w[0].step(rng, 2.6, block);
                let b = w[1].step(rng, 0.5, block);
                *next -= block;
                while *next <= 0.0 {
                    let big = rng.unit();
                    pings[*i] = Ping::strike(700.0 * 9f32.powf(rng.unit()), rng.range(0.0006, 0.004), 0.05 + 0.55 * big.powi(6), 0.0, sr).after(block + *next, sr);
                    *i = (*i + 1) % PINGS;
                    *next += rng.wait((7.0 + 26.0 * *size) * (0.3 + 1.6 * b));
                }
                for p in pings.iter_mut().filter(|p| p.left > 0) {
                    p.add_mono(out);
                }
                let (gr, gh) = ((0.2 + 0.6 * *size) * (0.35 + 1.1 * a), (0.025 + 0.06 * *size) * (0.4 + b));
                for o in out.iter_mut() {
                    let x = rng.next();
                    *o += roar.run(pink.run(x)) * gr + hiss.run(x) * gh;
                }
            }
        }
    }
}

// ------------------------------------------------------------------ the tree's creak

/// Fibres slipping and catching: a run of small cracks that speeds up as the trunk goes, ringing the wood.
struct Creak {
    next: f32,
    modes: [Bq; 4],
    ex: f32,
}

impl Creak {
    fn fill(&mut self, out: &mut [f32], t0: f32, dur: f32, sr: f32, rng: &mut Rng) {
        let dt = 1.0 / sr;
        let k = (-dt / 0.0007f32).exp();
        for (i, o) in out.iter_mut().enumerate() {
            let t = t0 + i as f32 * dt;
            let u = (t / dur).min(1.0);
            self.next -= dt;
            if self.next <= 0.0 {
                // stick-slip: nearly regular, 25 a second rising to 140, with bursts
                let rate = 25.0 + 120.0 * u * u;
                let big = rng.unit();
                self.next = (0.55 + 0.9 * rng.unit()) / rate + if big > 0.93 { 0.12 * (1.0 - u) } else { 0.0 };
                self.ex += (0.25 + 0.75 * rng.unit()) * if big > 0.985 { 3.0 } else { 1.0 };
            }
            self.ex *= k;
            let x = self.ex * (0.6 + 0.4 * rng.next());
            let e = (t / 0.25).min(1.0) * (1.0 - u.powi(5));
            *o += (self.modes[0].run(x) * 1.6 + self.modes[1].run(x) * 1.5 + self.modes[2].run(x) * 0.9 + self.modes[3].run(x) * 0.5) * e * 1.5;
        }
    }
}

// ------------------------------------------------------------------ the effect

enum Body {
    Shot(Box<Shot>),
    Thunder(Box<Thunder>),
    Creak(Box<Creak>),
    Loop(Box<Loop>),
}

pub struct FxSynth {
    body: Body,
    rng: Rng,
    t: f32,
    /// seconds it lasts (infinite for a loop without a length)
    pub dur: f32,
    /// a loop fades in and out
    fades: bool,
    dc: Lp1,
}

impl FxSynth {
    /// Build a sound. `seconds` limits a loop (0 = until stopped); one-shots know their own length.
    pub fn new(fx: Fx, seconds: f32, seed: u32, sr: f32) -> Self {
        let mut rng = Rng::new(seed);
        let v = rng.unit();
        let (body, dur) = if let Some(l) = Loop::new(fx, sr, &mut rng) {
            (Body::Loop(Box::new(l)), if seconds > 0.0 { seconds } else { f32::INFINITY })
        } else if let Fx::Thunder(d) = fx {
            let t = Thunder::new(d, sr, &mut rng);
            let s = t.seconds();
            (Body::Thunder(Box::new(t)), s)
        } else if fx == Fx::Creak {
            let k = 0.85 + 0.3 * v;
            let modes = [Bq::bp(165.0 * k, 7.0, sr), Bq::bp(390.0 * k, 8.0, sr), Bq::bp(870.0 * k, 7.0, sr), Bq::bp(1900.0 * k, 4.0, sr)];
            (Body::Creak(Box::new(Creak { next: 0.0, modes, ex: 0.0 })), 1.9)
        } else {
            let s = recipe(fx, v, &mut rng);
            let d = s.seconds();
            (Body::Shot(Box::new(s)), d)
        };
        let fades = matches!(body, Body::Loop(_));
        FxSynth { body, rng, t: 0.0, dur, fades, dc: Lp1 { a: lp_a(12.0, sr), y: 0.0 } }
    }

    /// The next samples, at most `BLOCK` of them.
    pub fn fill(&mut self, out: &mut [f32], sr: f32) {
        debug_assert!(out.len() <= BLOCK);
        out.fill(0.0);
        match &mut self.body {
            Body::Shot(s) => s.fill(out, self.t, sr, &mut self.rng),
            Body::Thunder(s) => s.fill(out, self.t, sr, &mut self.rng),
            Body::Creak(s) => s.fill(out, self.t, self.dur, sr, &mut self.rng),
            Body::Loop(l) => l.fill(out, sr, &mut self.rng),
        }
        let dt = 1.0 / sr;
        let (fi, fo) = if self.fades { (0.03, 0.08) } else { (0.0002, 0.012) };
        let near_edge = self.t < fi || self.t + out.len() as f32 * dt > self.dur - fo;
        for (i, o) in out.iter_mut().enumerate() {
            *o = self.dc.hp(*o);
            if near_edge {
                let t = self.t + i as f32 * dt;
                *o *= (t / fi).min(1.0) * ((self.dur - t) / fo).clamp(0.0, 1.0);
            }
        }
        self.t += out.len() as f32 * dt;
    }
}


#[cfg(test)]
pub(crate) fn render(fx: Fx, seconds: f32, seed: u32) -> Vec<f32> {
    let sr = 48_000.0;
    let mut f = FxSynth::new(fx, if fx.is_loop() { seconds } else { 0.0 }, seed, sr);
    let mut out = vec![0.0; (seconds * sr) as usize];
    for c in out.chunks_mut(64) {
        f.fill(c, sr);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt()
    }
    /// Mean frequency weighted by energy, from the ratio of the differences to the signal.
    fn brightness(v: &[f32]) -> f32 {
        let d: f32 = v.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
        let e: f32 = v.iter().map(|x| x * x).sum();
        (d / e.max(1e-12)).sqrt() * 48_000.0 / std::f32::consts::TAU
    }

    #[test]
    fn audio_fx_all_are_sound_and_end() {
        for (name, fx) in NAMED {
            for seed in [1, 7, 99] {
                let v = render(*fx, 6.0, seed);
                let peak = v.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(v.iter().all(|x| x.is_finite()), "{name}");
                assert!(peak > 0.03 && peak < 2.0, "{name}: peak {peak}");
                let dc = v.iter().sum::<f32>() / v.len() as f32;
                assert!(dc.abs() < 0.01, "{name}: dc {dc}");
                // starts and ends at silence: no click
                assert!(v[0].abs() < 0.02, "{name} starts at {}", v[0]);
                let f = FxSynth::new(*fx, 6.0, seed, 48_000.0);
                assert!(fx.is_loop() || f.dur < 12.0, "{name} lasts {}", f.dur);
            }
        }
    }

    #[test]
    fn audio_fx_no_two_the_same() {
        let (a, b) = (render(Fx::Gunshot(Gun::Rifle), 0.5, 1), render(Fx::Gunshot(Gun::Rifle), 0.5, 2));
        assert!(a.iter().zip(&b).any(|(x, y)| (x - y).abs() > 0.05));
    }

    #[test]
    fn audio_fx_far_thunder_is_duller_than_near() {
        let (near, far) = (render(Fx::Thunder(300.0), 8.0, 3), render(Fx::Thunder(6000.0), 8.0, 3));
        assert!(brightness(&near) > 2.0 * brightness(&far), "{} {}", brightness(&near), brightness(&far));
        assert!(rms(&far[48_000..96_000]) > 0.01, "far thunder rolls on");
    }

    #[test]
    fn audio_fx_harder_hits_are_louder_and_brighter() {
        for m in [Mat::Metal, Mat::Wood, Mat::Stone, Mat::Glass] {
            let (soft, hard) = (render(Fx::Impact(m, 0.1), 0.5, 4), render(Fx::Impact(m, 1.0), 0.5, 4));
            assert!(rms(&hard) > 1.5 * rms(&soft), "{m:?}");
            assert!(brightness(&hard) > brightness(&soft), "{m:?}: {} {}", brightness(&hard), brightness(&soft));
        }
        // metal rings, stone does not
        let tail = |m| rms(&render(Fx::Impact(m, 0.8), 0.5, 4)[7200..12_000]);
        assert!(tail(Mat::Metal) > 8.0 * tail(Mat::Stone));
    }

    #[test]
    fn audio_fx_guesses() {
        assert_eq!(Gun::guess("Silenced 9mm Pistol"), Gun::Suppressed);
        assert_eq!(Gun::guess("pump_shotgun"), Gun::Shotgun);
        assert_eq!(Gun::guess("ak47"), Gun::Rifle);
        assert_eq!(Mat::guess("steel"), Mat::Metal);
        assert_eq!(Mat::guess("oak"), Mat::Wood);
        assert_eq!(Mat::guess("granite"), Mat::Stone);
    }
}
