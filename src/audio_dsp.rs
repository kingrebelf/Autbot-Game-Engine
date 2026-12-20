//! The audio mixer: procedural ambience (wind, leaves, water, birds, insects),
//! procedural one-shot sounds (footsteps, chops, creaks, crashes, splashes,
//! thuds, tones) and WAV playback, mixed on buses with meters.
//!
//! Everything here runs on the audio thread and never allocates in steady state
//! except when a sound starts. The engine talks to it only through `Cmd`s.

#![allow(clippy::needless_range_loop)] // per-channel DSP reads clearest with indices

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

pub const BUS_AMBIENCE: usize = 0;
pub const BUS_EFFECTS: usize = 1;
pub const BUS_MUSIC: usize = 2;
pub const BUS_UI: usize = 3;
pub const BUSES: [&str; 4] = ["ambience", "effects", "music", "ui"];
pub const MAX_VOICES: usize = 96;

/// What the ambience should sound like now; sent by the engine every frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AmbParams {
    /// 0..2: wind strength where the listener is (more on peaks and in the air).
    pub wind: f32,
    /// 0..1: trees and bushes around (leaf rustle, birds).
    pub forest: f32,
    /// 0..1: open water close by (lapping, swell).
    pub water: f32,
    /// 0..1: birdsong (day, trees).
    pub birds: f32,
    /// 0..1: insects (warm nights).
    pub insects: f32,
    /// The listener's head is under water: everything is muffled.
    pub underwater: bool,
    /// Bus gains (already including the master volume), 0..1.
    pub bus_gain: [f32; 4],
}

/// A sound to start.
#[derive(Clone, Debug)]
pub enum Sound {
    /// surface: grass, dirt, rock, sand, snow, wood, water
    Footstep { surface: String },
    Thud { freq: f32 },
    Chop,
    Creak,
    Crash,
    Splash,
    Tone { freq: f32, seconds: f32 },
    Sample { data: Arc<Vec<f32>>, channels: usize, rate: f32 },
}

pub const PROCEDURAL: &[&str] = &["footstep", "thud", "chop", "creak", "crash", "splash", "tone"];

#[derive(Clone, Debug)]
pub struct Play {
    pub sound: Sound,
    pub gain: f32,
    /// -1 left .. +1 right
    pub pan: f32,
    pub pitch: f32,
    pub bus: usize,
    pub name: String,
}

pub enum Cmd {
    Params(AmbParams),
    Play(Play),
    StopAll,
    /// Record this many frames of the final mix (stereo) and send them back.
    Capture(usize),
    /// The driven vehicle's engine voice (src/vehicle/sound.rs).
    Engine(crate::vehicle::sound::EngineParams),
}

/// Meters the engine reads (f32 bits in atomics; written once per block).
#[derive(Default)]
pub struct Meters {
    pub peak: [AtomicU32; 5],
    pub rms: [AtomicU32; 5],
    pub voices: AtomicU32,
    pub blocks: AtomicU32,
    /// names of the voices playing, written now and then (not real-time critical)
    pub playing: std::sync::Mutex<Vec<String>>,
}

impl Meters {
    pub fn read(&self, i: usize) -> (f32, f32) {
        (f32::from_bits(self.peak[i].load(Ordering::Relaxed)), f32::from_bits(self.rms[i].load(Ordering::Relaxed)))
    }
}

// ------------------------------------------------------------------ building blocks

#[derive(Clone, Copy)]
struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        // xorshift32 -> -1..1
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
    fn unit(&mut self) -> f32 {
        self.next() * 0.5 + 0.5
    }
}

#[derive(Clone, Copy, Default)]
struct OnePole {
    y: f32,
}
impl OnePole {
    fn lp(&mut self, x: f32, fc: f32, sr: f32) -> f32 {
        let a = 1.0 - (-TAU * fc.clamp(1.0, sr * 0.45) / sr).exp();
        self.y += a * (x - self.y);
        self.y
    }
    fn hp(&mut self, x: f32, fc: f32, sr: f32) -> f32 {
        x - self.lp(x, fc, sr)
    }
}

/// RBJ band-pass (constant 0 dB peak gain).
#[derive(Clone, Copy, Default)]
struct Bp {
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}
impl Bp {
    fn run(&mut self, x: f32, fc: f32, q: f32, sr: f32) -> f32 {
        let w = TAU * fc.clamp(10.0, sr * 0.45) / sr;
        let alpha = w.sin() / (2.0 * q.max(0.1));
        let a0 = 1.0 + alpha;
        let (b0, b2) = (alpha / a0, -alpha / a0);
        let (a1, a2) = (-2.0 * w.cos() / a0, (1.0 - alpha) / a0);
        let y = b0 * x + b2 * self.x2 - a1 * self.y1 - a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// A slowly wandering random value 0..1 (gusts, swells).
#[derive(Clone, Copy)]
struct Wander {
    v: f32,
    target: f32,
    t: f32,
}
impl Wander {
    fn new() -> Self {
        Wander { v: 0.5, target: 0.5, t: 0.0 }
    }
    fn run(&mut self, rng: &mut Rng, rate_hz: f32, sr: f32) -> f32 {
        self.t -= 1.0 / sr;
        if self.t <= 0.0 {
            self.target = rng.unit();
            self.t = (0.5 + rng.unit()) / rate_hz;
        }
        let a = 1.0 - (-TAU * rate_hz * 0.5 / sr).exp();
        self.v += a * (self.target - self.v);
        self.v
    }
}

// ------------------------------------------------------------------ voices

struct Voice {
    play: Play,
    t: f32,
    dur: f32,
    rng: Rng,
    f1: OnePole,
    f2: OnePole,
    bp: Bp,
    bp2: Bp,
    phase: f32,
    /// per-sound random detail (decided at start)
    vary: f32,
    /// sample read position (frames)
    pos: f64,
}

fn duration(s: &Sound) -> f32 {
    match s {
        Sound::Footstep { surface } => match surface.as_str() {
            "sand" | "snow" => 0.22,
            "water" => 0.35,
            _ => 0.14,
        },
        Sound::Thud { .. } => 0.5,
        Sound::Chop => 0.35,
        Sound::Creak => 1.8,
        Sound::Crash => 2.2,
        Sound::Splash => 0.9,
        Sound::Tone { seconds, .. } => *seconds,
        Sound::Sample { data, channels, rate } => data.len() as f32 / (*channels).max(1) as f32 / rate.max(1.0),
    }
}

impl Voice {
    fn new(play: Play, seed: u32) -> Self {
        let mut rng = Rng(seed | 1);
        let vary = rng.unit();
        let dur = duration(&play.sound) / play.pitch.max(0.05);
        Voice { play, t: 0.0, dur, rng, f1: OnePole::default(), f2: OnePole::default(), bp: Bp::default(), bp2: Bp::default(), phase: 0.0, vary, pos: 0.0 }
    }

    /// One mono sample (or a stereo pair for samples), advancing time.
    fn next(&mut self, sr: f32) -> (f32, f32) {
        let t = self.t;
        let p = self.play.pitch.max(0.05);
        self.t += 1.0 / sr;
        let n = self.rng.next();
        let v = self.vary;
        let s = match &self.play.sound {
            Sound::Footstep { surface } => {
                let tt = t * p;
                let env = |a: f32, d: f32| (tt / a).min(1.0) * (-(tt - a).max(0.0) / d).exp();
                match surface.as_str() {
                    "rock" => {
                        let click = env(0.001, 0.012) * n;
                        self.bp.run(click, 1600.0 + 600.0 * v, 3.0, sr) * 2.2 + self.f1.lp(n, 700.0, sr) * env(0.003, 0.03) * 0.5
                    }
                    "wood" => self.bp.run(n * env(0.001, 0.02), 450.0 + 150.0 * v, 4.0, sr) * 3.0,
                    "sand" => self.f1.hp(n, 3500.0, sr) * env(0.02, 0.06) * 0.5,
                    "snow" => {
                        let grain = if self.rng.unit() < 0.08 { 1.0 } else { 0.15 };
                        self.f1.lp(n * grain, 1400.0, sr) * env(0.03, 0.07) * 1.4
                    }
                    "water" => {
                        self.phase += TAU * (300.0 + 900.0 * tt / 0.35 + 200.0 * v) / sr;
                        self.f1.lp(n, 1800.0, sr) * env(0.01, 0.08) * 0.8 + self.phase.sin() * env(0.05, 0.05) * 0.08
                    }
                    "dirt" => self.f1.lp(n, 900.0 + 300.0 * v, sr) * env(0.004, 0.04) * 1.2,
                    // grass and anything else: a soft rustle with a little crunch
                    _ => self.bp.run(n, 2600.0 + 900.0 * v, 0.8, sr) * env(0.012, 0.045) * 0.9 + self.f1.lp(n, 600.0, sr) * env(0.003, 0.02) * 0.6,
                }
            }
            Sound::Thud { freq } => {
                let f = freq * p * (1.0 - 0.5 * (t / 0.3).min(1.0));
                self.phase += TAU * f / sr;
                (self.phase.sin() * 0.9 + self.f1.lp(n, 250.0, sr) * 0.6) * (-t / 0.12).exp()
            }
            Sound::Chop => {
                // axe into wood: sharp transient, woody resonances, a short split crackle
                let click = n * (-t / 0.003).exp();
                let body = self.bp.run(click, 380.0 * p + 120.0 * v, 6.0, sr) * 3.0 + self.bp2.run(click, 1250.0 * p, 5.0, sr) * 1.5;
                body * (-t / 0.09).exp() * 2.0 + self.f1.lp(n, 3000.0, sr) * (-t / 0.02).exp() * 0.5
            }
            Sound::Creak => {
                // fibres tearing as the trunk starts to lean: a rough, wavering tone that rises
                let wob = (t * (7.0 + 5.0 * v)).sin() * 0.15 + n * 0.05;
                let f = (90.0 + 50.0 * v) * p * (1.0 + wob + t * 0.25);
                self.phase += TAU * f / sr;
                let saw = (self.phase / TAU).fract() * 2.0 - 1.0;
                let crack = if self.rng.unit() < 0.004 * (1.0 + t) { 3.0 } else { 0.0 };
                let a = (t / 0.6).min(1.0) * (1.0 - (t / self.dur).powi(4)).max(0.0);
                (self.bp.run(saw, 420.0, 2.5, sr) * 1.6 + self.f1.lp(n * crack, 2500.0, sr)) * a
            }
            Sound::Crash => {
                // a tree hits the ground: deep thump, branches breaking, leaves settling
                self.phase += TAU * 48.0 * p * (1.0 - 0.4 * (t / 0.5).min(1.0)) / sr;
                let thump = self.phase.sin() * (-t / 0.25).exp() * 1.2;
                let snaps = if self.rng.unit() < 0.02 * (-t / 0.5).exp() { 1.0 } else { 0.0 };
                let branches = self.bp.run(n * snaps * 6.0, 1800.0, 2.0, sr);
                let leaves = self.f1.hp(n, 2500.0, sr) * (-t / 0.8).exp() * 0.35;
                let rumble = self.f2.lp(n, 300.0, sr) * (-t / 0.6).exp() * 0.8;
                thump + branches + leaves + rumble
            }
            Sound::Splash => {
                let burst = self.f1.lp(n, 2200.0, sr) * (-t / 0.12).exp();
                let bubble_f = 500.0 + 700.0 * ((t * 23.0).sin() * 0.5 + 0.5) * v;
                self.phase += TAU * bubble_f * p / sr;
                burst * 1.2 + self.phase.sin() * 0.12 * (-t / 0.3).exp() * ((t * 40.0).sin().max(0.0))
            }
            Sound::Tone { freq, .. } => {
                self.phase += TAU * freq * p / sr;
                self.phase.sin() * (t / 0.005).min(1.0) * (-t / (self.dur * 0.4)).exp() * 0.5
            }
            Sound::Sample { data, channels, rate } => {
                let ch = (*channels).max(1);
                let frames = data.len() / ch;
                let i = self.pos as usize;
                self.pos += (*rate as f64 / sr as f64) * p as f64;
                if i >= frames {
                    return (0.0, 0.0);
                }
                let l = data[i * ch];
                let r = if ch > 1 { data[i * ch + 1] } else { l };
                return (l, r);
            }
        };
        (s, s)
    }

    fn done(&self) -> bool {
        self.t >= self.dur
    }
}

// ------------------------------------------------------------------ ambience

struct Ambience {
    rng: [Rng; 2],
    wind_lp: [OnePole; 2],
    wind_lp2: [OnePole; 2],
    gust: Wander,
    leaves_bp: [Bp; 2],
    flutter: Wander,
    water_lp: [OnePole; 2],
    swell: Wander,
    /// smoothed parameters (no zipper noise)
    cur: AmbParams,
    bird_wait: f32,
    insect_phase: f32,
    insect_wait: f32,
}

impl Ambience {
    fn new() -> Self {
        Ambience {
            rng: [Rng(0x1234_5678), Rng(0x9abc_def1)],
            wind_lp: Default::default(),
            wind_lp2: Default::default(),
            gust: Wander::new(),
            leaves_bp: Default::default(),
            flutter: Wander::new(),
            water_lp: Default::default(),
            swell: Wander::new(),
            cur: AmbParams::default(),
            bird_wait: 1.0,
            insect_phase: 0.0,
            insect_wait: 0.0,
        }
    }

    fn smooth(&mut self, target: &AmbParams, sr: f32) {
        let a = 1.0 - (-1.0 / (0.4 * sr)).exp();
        let c = &mut self.cur;
        c.wind += a * (target.wind - c.wind);
        c.forest += a * (target.forest - c.forest);
        c.water += a * (target.water - c.water);
        c.birds += a * (target.birds - c.birds);
        c.insects += a * (target.insects - c.insects);
        for i in 0..4 {
            c.bus_gain[i] += a * 4.0 * (target.bus_gain[i] - c.bus_gain[i]);
        }
        c.underwater = target.underwater;
    }

    /// Stereo ambience sample; may start bird calls as voices.
    fn next(&mut self, sr: f32, starts: &mut Vec<Play>) -> (f32, f32) {
        let c = self.cur;
        let gust = self.gust.run(&mut self.rng[0], 0.25, sr);
        let w = (c.wind * (0.55 + 0.9 * gust)).max(0.0);
        let mut out = [0.0f32; 2];
        let flutter = self.flutter.run(&mut self.rng[1], 6.0, sr);
        let swell = self.swell.run(&mut self.rng[0], 0.15, sr);
        for ch in 0..2 {
            let n = self.rng[ch].next();
            // wind: brown-ish noise whose brightness rises with speed
            let fc = 120.0 + 900.0 * w.min(2.0);
            let wind = self.wind_lp2[ch].lp(self.wind_lp[ch].lp(n, fc, sr), fc * 1.5, sr) * 3.0;
            let mut s = wind * (w.powf(1.5) * 0.32).min(0.6);
            // leaves: bright rustle in gusts, where there are trees
            let leaves = self.leaves_bp[ch].run(n, 4200.0, 0.7, sr);
            s += leaves * c.forest * (w.min(1.5) * (0.3 + 0.7 * flutter)) * 0.09;
            // water lapping
            let lap = self.water_lp[ch].lp(n, 380.0 + 300.0 * swell, sr) * 2.5;
            s += lap * c.water * (0.25 + 0.75 * swell * swell) * 0.35;
            out[ch] = s;
        }
        // birds: calls start at random, more of them where it is wooded in daylight
        self.bird_wait -= 1.0 / sr;
        if self.bird_wait <= 0.0 {
            self.bird_wait = 0.4 + 6.0 * self.rng[1].unit() / (0.05 + c.birds * 3.0);
            if c.birds > 0.03 && !c.underwater {
                let r = &mut self.rng[1];
                let base = 2200.0 + 2600.0 * r.unit();
                let notes = 2 + (r.unit() * 6.0) as usize;
                starts.push(Play {
                    sound: Sound::Tone { freq: 0.0, seconds: 0.0 }, // replaced below
                    gain: (0.05 + 0.1 * r.unit()) * c.birds.min(1.0),
                    pan: r.next() * 0.9,
                    pitch: 1.0,
                    bus: BUS_AMBIENCE,
                    name: format!("bird:{base:.0}:{notes}"),
                });
            }
        }
        // insects: a steady pulsing chirr on warm nights
        if c.insects > 0.01 {
            self.insect_wait -= 1.0 / sr;
            if self.insect_wait < -0.25 {
                self.insect_wait = 0.25 + 0.5 * self.rng[0].unit();
            }
            let on = if self.insect_wait < 0.0 { ((-self.insect_wait) * 33.0 * TAU).sin().max(0.0) } else { 0.0 };
            self.insect_phase += TAU * 4600.0 / sr;
            let s = self.insect_phase.sin() * on * c.insects * 0.025;
            out[0] += s;
            out[1] += s * 0.7;
        }
        (out[0], out[1])
    }
}

/// A bird call: a run of short whistled notes that glide.
struct Bird {
    base: f32,
    notes: usize,
    t: f32,
    phase: f32,
    rng: Rng,
    shape: f32,
}
impl Bird {
    fn dur(&self) -> f32 {
        self.notes as f32 * 0.13
    }
    fn next(&mut self, sr: f32) -> f32 {
        let t = self.t;
        self.t += 1.0 / sr;
        let k = (t / 0.13) as usize;
        let u = (t / 0.13).fract();
        let up = if (k as f32 * 1.7 + self.shape * 5.0).sin() > 0.0 { 1.0 } else { -1.0 };
        let f = self.base * (1.0 + up * 0.25 * u + 0.08 * ((k * 7) % 5) as f32 / 5.0) + 60.0 * self.rng.next();
        self.phase += TAU * f / sr;
        let env = (u / 0.12).min(1.0) * ((0.75 - u) / 0.2).clamp(0.0, 1.0);
        self.phase.sin() * env
    }
}

// ------------------------------------------------------------------ mixer

pub struct Mixer {
    pub sr: f32,
    target: AmbParams,
    amb: Ambience,
    voices: Vec<Voice>,
    birds: Vec<(Bird, f32, f32)>, // bird, gain, pan
    seed: u32,
    muffle: [OnePole; 2],
    meters: Arc<Meters>,
    capture: Option<(Vec<f32>, usize)>,
    pub captured: Option<Vec<f32>>,
    blocks: u32,
    engine: crate::vehicle::sound::EngineSynth,
}

impl Mixer {
    pub fn new(sr: f32, meters: Arc<Meters>) -> Self {
        Mixer { sr, target: AmbParams::default(), amb: Ambience::new(), voices: vec![], birds: vec![], seed: 0x2545_f491, muffle: Default::default(), meters, capture: None, captured: None, blocks: 0, engine: crate::vehicle::sound::EngineSynth::new() }
    }

    pub fn command(&mut self, c: Cmd) {
        match c {
            Cmd::Params(p) => self.target = p,
            Cmd::Play(p) => self.start(p),
            Cmd::StopAll => {
                self.voices.clear();
                self.birds.clear();
            }
            Cmd::Engine(p) => self.engine.set(p),
            Cmd::Capture(frames) => self.capture = Some((Vec::with_capacity(frames.min(48_000 * 60) * 2), frames)),
        }
    }

    fn start(&mut self, p: Play) {
        if let Some(rest) = p.name.strip_prefix("bird:") {
            let mut it = rest.split(':');
            let base = it.next().and_then(|s| s.parse().ok()).unwrap_or(3000.0);
            let notes = it.next().and_then(|s| s.parse().ok()).unwrap_or(3);
            self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            if self.birds.len() < 8 {
                self.birds.push((Bird { base, notes, t: 0.0, phase: 0.0, rng: Rng(self.seed | 1), shape: (self.seed % 97) as f32 / 97.0 }, p.gain, p.pan));
            }
            return;
        }
        if self.voices.len() >= MAX_VOICES {
            // drop the oldest
            self.voices.remove(0);
        }
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.voices.push(Voice::new(p, self.seed));
    }

    /// Fill an interleaved buffer with `channels` channels (1 or more; extra channels get the left/right pair repeated).
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        let ch = channels.max(1);
        let sr = self.sr;
        let mut starts = vec![];
        let mut peak = [0.0f32; 5];
        let mut sq = [0.0f32; 5];
        let frames = out.len() / ch;
        for f in 0..frames {
            self.amb.smooth(&self.target, sr);
            let g = self.amb.cur.bus_gain;
            let mut bus = [[0.0f32; 2]; 4];
            let (al, ar) = self.amb.next(sr, &mut starts);
            bus[BUS_AMBIENCE][0] += al;
            bus[BUS_AMBIENCE][1] += ar;
            for (b, gain, pan) in self.birds.iter_mut() {
                let s = b.next(sr) * *gain;
                bus[BUS_AMBIENCE][0] += s * (1.0 - *pan).min(1.0);
                bus[BUS_AMBIENCE][1] += s * (1.0 + *pan).min(1.0);
            }
            let eng = self.engine.next(sr);
            bus[BUS_EFFECTS][0] += eng;
            bus[BUS_EFFECTS][1] += eng;
            for v in self.voices.iter_mut() {
                let (l, r) = v.next(sr);
                let (gl, gr) = ((1.0 - v.play.pan).min(1.0), (1.0 + v.play.pan).min(1.0));
                let b = v.play.bus.min(3);
                bus[b][0] += l * v.play.gain * gl;
                bus[b][1] += r * v.play.gain * gr;
            }
            let mut mix = [0.0f32; 2];
            for b in 0..4 {
                for c in 0..2 {
                    let s = bus[b][c] * g[b];
                    mix[c] += s;
                    peak[b] = peak[b].max(s.abs());
                    sq[b] += s * s * 0.5;
                }
            }
            // under water: only the low end gets through
            let fc = if self.amb.cur.underwater { 350.0 } else { 20_000.0 };
            for c in 0..2 {
                let m = if self.amb.cur.underwater { self.muffle[c].lp(mix[c], fc, sr) * 1.4 } else { self.muffle[c].lp(mix[c], fc, sr) };
                // gentle limiter
                mix[c] = (m * 0.9).tanh();
                peak[4] = peak[4].max(mix[c].abs());
                sq[4] += mix[c] * mix[c] * 0.5;
            }
            let o = &mut out[f * ch..(f + 1) * ch];
            for (i, s) in o.iter_mut().enumerate() {
                *s = mix[i % 2];
            }
            if ch == 1 {
                o[0] = (mix[0] + mix[1]) * 0.5;
            }
            if let Some((buf, want)) = self.capture.as_mut() {
                buf.push(mix[0]);
                buf.push(mix[1]);
                if buf.len() / 2 >= *want {
                    self.captured = self.capture.take().map(|c| c.0);
                }
            }
        }
        self.voices.retain(|v| !v.done());
        self.birds.retain(|(b, _, _)| b.t < b.dur());
        for p in starts {
            self.start(p);
        }
        if frames > 0 {
            for i in 0..5 {
                self.meters.peak[i].store(peak[i].to_bits(), Ordering::Relaxed);
                self.meters.rms[i].store((sq[i] / frames as f32).sqrt().to_bits(), Ordering::Relaxed);
            }
        }
        self.meters.voices.store((self.voices.len() + self.birds.len()) as u32, Ordering::Relaxed);
        self.blocks = self.blocks.wrapping_add(1);
        self.meters.blocks.store(self.blocks, Ordering::Relaxed);
        if self.blocks.is_multiple_of(8)
            && let Ok(mut l) = self.meters.playing.try_lock() {
                l.clear();
                l.extend(self.voices.iter().map(|v| v.play.name.clone()));
                l.extend(self.birds.iter().map(|_| "bird".to_string()));
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mixer() -> Mixer {
        Mixer::new(48_000.0, Arc::new(Meters::default()))
    }

    fn render(m: &mut Mixer, seconds: f32) -> Vec<f32> {
        let mut out = vec![0.0; (48_000.0 * seconds) as usize * 2];
        for chunk in out.chunks_mut(1024) {
            m.render(chunk, 2);
        }
        out
    }

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt()
    }

    #[test]
    fn silence_without_wind_or_sounds() {
        let mut m = mixer();
        m.command(Cmd::Params(AmbParams { bus_gain: [1.0; 4], ..Default::default() }));
        let out = render(&mut m, 0.5);
        assert!(rms(&out) < 1e-4, "{}", rms(&out));
    }

    #[test]
    fn wind_is_louder_when_stronger() {
        let level = |w: f32| {
            let mut m = mixer();
            m.command(Cmd::Params(AmbParams { wind: w, bus_gain: [1.0; 4], ..Default::default() }));
            render(&mut m, 1.5);
            rms(&render(&mut m, 1.0))
        };
        let (calm, gale) = (level(0.2), level(1.5));
        assert!(gale > calm * 3.0, "calm {calm} gale {gale}");
        assert!(gale < 0.9, "limited: {gale}");
    }

    #[test]
    fn every_procedural_sound_makes_sound_and_ends() {
        for s in [
            Sound::Footstep { surface: "grass".into() },
            Sound::Footstep { surface: "rock".into() },
            Sound::Footstep { surface: "water".into() },
            Sound::Footstep { surface: "snow".into() },
            Sound::Thud { freq: 80.0 },
            Sound::Chop,
            Sound::Creak,
            Sound::Crash,
            Sound::Splash,
            Sound::Tone { freq: 880.0, seconds: 0.2 },
            Sound::Sample { data: Arc::new(vec![0.5; 4800]), channels: 1, rate: 48_000.0 },
        ] {
            let mut m = mixer();
            m.command(Cmd::Params(AmbParams { bus_gain: [1.0; 4], ..Default::default() }));
            m.command(Cmd::Play(Play { sound: s.clone(), gain: 1.0, pan: 0.0, pitch: 1.0, bus: BUS_EFFECTS, name: "t".into() }));
            let out = render(&mut m, 2.5);
            let r = rms(&out);
            assert!(r > 1e-4 && out.iter().all(|x| x.is_finite() && x.abs() <= 1.0), "{s:?}: rms {r}");
            assert!(m.voices.is_empty(), "{s:?} did not end");
        }
    }

    #[test]
    fn pan_moves_sound_to_one_side() {
        let mut m = mixer();
        m.command(Cmd::Params(AmbParams { bus_gain: [1.0; 4], ..Default::default() }));
        m.command(Cmd::Play(Play { sound: Sound::Chop, gain: 1.0, pan: 1.0, pitch: 1.0, bus: BUS_EFFECTS, name: "t".into() }));
        let out = render(&mut m, 0.3);
        let l: Vec<f32> = out.iter().step_by(2).copied().collect();
        let r: Vec<f32> = out.iter().skip(1).step_by(2).copied().collect();
        assert!(rms(&l) < 1e-6 && rms(&r) > 1e-3);
    }

    #[test]
    fn birds_sing_in_the_day_forest() {
        let mut m = mixer();
        m.command(Cmd::Params(AmbParams { birds: 1.0, forest: 1.0, bus_gain: [1.0; 4], ..Default::default() }));
        render(&mut m, 6.0);
        let out = render(&mut m, 6.0);
        assert!(rms(&out) > 1e-3);
    }

    #[test]
    fn capture_records_the_mix() {
        let mut m = mixer();
        m.command(Cmd::Params(AmbParams { wind: 1.0, bus_gain: [1.0; 4], ..Default::default() }));
        m.command(Cmd::Capture(4800));
        render(&mut m, 0.2);
        assert_eq!(m.captured.as_ref().map(|c| c.len()), Some(9600));
    }

    #[test]
    fn muted_bus_is_silent() {
        let mut m = mixer();
        m.command(Cmd::Params(AmbParams { wind: 1.5, bus_gain: [0.0, 1.0, 1.0, 1.0], ..Default::default() }));
        let out = render(&mut m, 1.0);
        assert!(rms(&out) < 1e-4);
    }
}
