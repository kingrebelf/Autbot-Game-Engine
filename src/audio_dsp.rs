//! The audio mixer: procedural ambience (wind, leaves, water, birds, insects),
//! procedural one-shot sounds (footsteps by surface and shoe, chops, creaks,
//! crashes, splashes, thuds, tones), WAV playback, vehicle engines, adaptive
//! music and dialogue, mixed on buses (with mute, solo, low-pass and sidechain
//! ducking) and a reverb send, with meters.
//!
//! Every voice can be placed in 3D: the engine (audio.rs, audio_spatial.rs)
//! works out each voice's gain, equal-power pan, Doppler rate, low-pass
//! (occlusion and air absorption) and reverb send every frame and sends them as
//! `Cmd::Update`; the mixer glides to them sample by sample, and reads the
//! voice at a fractional rate for the Doppler shift.
//!
//! Everything here runs on the audio thread and never allocates in steady state
//! except when a sound starts. The engine talks to it only through `Cmd`s and
//! hears back through `Event`s.

#![allow(clippy::needless_range_loop)] // per-channel DSP reads clearest with indices

use crate::audio_engine_synth::{EngineSynth, Profile};
use crate::audio_foley::{Footstep, Shoe, Surface};
use crate::audio_music::{Music, Stem};
use crate::audio_reverb::{Reverb, ReverbParams};
use crossbeam_channel::Sender;
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

pub const BUS_AMBIENCE: usize = 0;
pub const BUS_EFFECTS: usize = 1;
pub const BUS_MUSIC: usize = 2;
pub const BUS_UI: usize = 3;
pub const BUS_DIALOGUE: usize = 4;
pub const BUS_VEHICLES: usize = 5;
pub const NBUS: usize = 6;
pub const BUSES: [&str; NBUS] = ["ambience", "effects", "music", "ui", "dialogue", "vehicles"];
/// Meter slots after the buses: the reverb return and the final mix.
pub const METER_REVERB: usize = 6;
pub const METER_MASTER: usize = 7;
pub const MAX_VOICES: usize = 96;
pub const MAX_DIALOGUE_QUEUE: usize = 16;

pub fn bus_index(name: &str) -> Option<usize> {
    BUSES.iter().position(|b| *b == name)
}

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
    pub bus_gain: [f32; NBUS],
}

/// A sound to start.
#[derive(Clone, Debug)]
pub enum Sound {
    Footstep { surface: Surface, shoe: Shoe },
    Thud { freq: f32 },
    Chop,
    Creak,
    Crash,
    Splash,
    /// a pane shattering
    Glass,
    /// sheet metal or a post struck
    Clang { freq: f32 },
    /// an explosion; size 1 is a kilogram of TNT, growing with the cube root of the charge
    Boom { size: f32 },
    Tone { freq: f32, seconds: f32 },
    Sample { data: Arc<Vec<f32>>, channels: usize, rate: f32 },
    /// A running engine (loops until stopped); rpm and load are its first values.
    Engine { profile: Profile, rpm: f32, load: f32 },
}

pub const PROCEDURAL: &[&str] = &["footstep", "thud", "chop", "creak", "crash", "splash", "glass", "clang", "boom", "tone"];

/// Where a voice sits for the listener, worked out by the engine every frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spatial {
    /// linear gain (distance, occlusion, volume)
    pub gain: f32,
    /// -1 left .. +1 right (equal-power)
    pub pan: f32,
    /// playback rate from Doppler (1 = none)
    pub rate: f32,
    /// low-pass cutoff in Hz (occlusion, air absorption; 20000 = open)
    pub lowpass: f32,
    /// level sent to the reverb, 0..1
    pub send: f32,
}

impl Default for Spatial {
    fn default() -> Self {
        Spatial { gain: 1.0, pan: 0.0, rate: 1.0, lowpass: 20_000.0, send: 0.0 }
    }
}

/// What a dialogue line does when it cannot play at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// cut a line it outranks; otherwise wait
    Interrupt,
    /// wait for a free voice, never cut anyone
    Queue,
    /// cut a line it outranks; otherwise give up
    Drop,
}

impl Policy {
    pub fn parse(s: &str) -> Option<Policy> {
        match s {
            "interrupt" => Some(Policy::Interrupt),
            "queue" => Some(Policy::Queue),
            "drop" => Some(Policy::Drop),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Policy::Interrupt => "interrupt",
            Policy::Queue => "queue",
            Policy::Drop => "drop",
        }
    }
}

#[derive(Clone, Debug)]
pub struct DialogueTag {
    /// 0..10, higher wins
    pub priority: u8,
    pub speaker: String,
    pub policy: Policy,
}

#[derive(Clone, Debug)]
pub struct Play {
    pub sound: Sound,
    pub gain: f32,
    /// -1 left .. +1 right
    pub pan: f32,
    pub pitch: f32,
    pub bus: usize,
    pub name: String,
    /// handle for `Update`, `Stop` and events (0 = none)
    pub id: u64,
    /// play until stopped
    pub looping: bool,
    /// starting low-pass (Hz) and reverb send
    pub lowpass: f32,
    pub send: f32,
    pub rate: f32,
    pub dialogue: Option<DialogueTag>,
}

impl Play {
    pub fn new(sound: Sound, gain: f32, pan: f32, bus: usize, name: &str) -> Self {
        Play { sound, gain, pan, pitch: 1.0, bus, name: name.to_string(), id: 0, looping: false, lowpass: 20_000.0, send: 0.0, rate: 1.0, dialogue: None }
    }
    pub fn with_spatial(mut self, s: Spatial) -> Self {
        self.gain = s.gain;
        self.pan = s.pan;
        self.lowpass = s.lowpass;
        self.send = s.send;
        self.rate = s.rate;
        self
    }
}

/// Bus settings beyond volume: mute, solo, low-pass and the ducking matrix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixParams {
    pub mute: [bool; NBUS],
    pub solo: [bool; NBUS],
    /// low-pass cutoff per bus (Hz; 20000 = off)
    pub lowpass: [f32; NBUS],
    /// duck[source][target]: dB taken off `target` while `source` has voices playing
    pub duck: [[f32; NBUS]; NBUS],
    /// seconds for ducking to come in and to let go
    pub attack: f32,
    pub release: f32,
}

impl Default for MixParams {
    fn default() -> Self {
        let mut duck = [[0.0; NBUS]; NBUS];
        duck[BUS_DIALOGUE][BUS_MUSIC] = 9.0;
        duck[BUS_DIALOGUE][BUS_AMBIENCE] = 6.0;
        duck[BUS_DIALOGUE][BUS_EFFECTS] = 4.0;
        duck[BUS_DIALOGUE][BUS_VEHICLES] = 5.0;
        MixParams { mute: [false; NBUS], solo: [false; NBUS], lowpass: [20_000.0; NBUS], duck, attack: 0.12, release: 0.6 }
    }
}

pub enum MusicCmd {
    On(bool),
    State(usize),
    Intensity(f32),
    Tempo(f32),
    Key(i32),
    Volume(f32),
    Stem(usize, Option<Stem>),
    Stinger(usize),
}

pub enum Cmd {
    Params(AmbParams),
    Play(Play),
    StopAll,
    /// Record this many frames of the final mix (stereo) and send them back.
    Capture(usize),
    /// New placement of a voice.
    Update(u64, Spatial),
    /// Stop a voice (quick fade), or take a dialogue line off the queue.
    Stop(u64),
    /// Engine voice: rpm, load (throttle 0..1), a gear shift happened.
    Engine { id: u64, rpm: f32, load: f32, shift: bool },
    Mix(MixParams),
    Reverb(ReverbParams),
    Music(MusicCmd),
    /// At most this many dialogue lines at once.
    DialogueMax(usize),
}

/// What happened to a voice with a handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Started(u64),
    Queued(u64),
    Ended(u64),
    Interrupted(u64),
    Dropped(u64),
}

/// Meters the engine reads (f32 bits in atomics; written once per block).
#[derive(Default)]
pub struct Meters {
    /// buses, then the reverb return (METER_REVERB) and the mix (METER_MASTER)
    pub peak: [AtomicU32; 8],
    pub rms: [AtomicU32; 8],
    /// dB each bus is ducked by now
    pub duck_db: [AtomicU32; NBUS],
    /// music: gain, state, bar, beat, intensity, pad, bass, percussion, arp, bpm
    pub music: [AtomicU32; 10],
    /// the reverb now: decay, size, damping, wet, predelay
    pub reverb: [AtomicU32; 5],
    pub voices: AtomicU32,
    pub dialogue_active: AtomicU32,
    pub dialogue_queued: AtomicU32,
    pub blocks: AtomicU32,
    /// names of the voices playing, written now and then (not real-time critical)
    pub playing: std::sync::Mutex<Vec<String>>,
}

fn store(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed);
}
pub fn load(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

impl Meters {
    pub fn read(&self, i: usize) -> (f32, f32) {
        (load(&self.peak[i]), load(&self.rms[i]))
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

/// The sound itself, at its own rate (the voice resamples it for Doppler).
struct Gen {
    sound: Sound,
    pitch: f32,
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
    looping: bool,
    foot: Option<Box<Footstep>>,
    engine: Option<Box<EngineSynth>>,
}

fn duration(s: &Sound) -> f32 {
    match s {
        Sound::Footstep { .. } => 1.0, // from the footstep model
        Sound::Thud { .. } => 0.5,
        Sound::Chop => 0.35,
        Sound::Creak => 1.8,
        Sound::Crash => 2.2,
        Sound::Splash => 0.9,
        Sound::Glass => 1.4,
        Sound::Clang { .. } => 1.6,
        Sound::Boom { size } => (1.4 + 1.0 * size).min(2.45),
        Sound::Tone { seconds, .. } => *seconds,
        Sound::Sample { data, channels, rate } => data.len() as f32 / (*channels).max(1) as f32 / rate.max(1.0),
        Sound::Engine { .. } => f32::INFINITY,
    }
}

impl Gen {
    fn new(sound: Sound, pitch: f32, looping: bool, seed: u32, sr: f32) -> Self {
        let mut rng = Rng(seed | 1);
        let vary = rng.unit();
        let p = pitch.max(0.05);
        let mut dur = duration(&sound) / p;
        let foot = match &sound {
            Sound::Footstep { surface, shoe } => {
                let f = Footstep::new(*surface, *shoe, vary, seed, sr / p);
                dur = f.dur / p;
                Some(Box::new(f))
            }
            _ => None,
        };
        let engine = match &sound {
            Sound::Engine { profile, rpm, load } => {
                let mut e = EngineSynth::new(*profile, sr, seed);
                e.set(*rpm, *load, false);
                e.settle();
                Some(Box::new(e))
            }
            _ => None,
        };
        Gen { sound, pitch: p, t: 0.0, dur, rng, f1: OnePole::default(), f2: OnePole::default(), bp: Bp::default(), bp2: Bp::default(), phase: 0.0, vary, pos: 0.0, looping, foot, engine }
    }

    fn done(&self) -> bool {
        !self.looping && self.t >= self.dur
    }

    /// One sample (a stereo pair for stereo samples), advancing time.
    fn next(&mut self, sr: f32) -> (f32, f32) {
        let t = self.t;
        let p = self.pitch;
        self.t += 1.0 / sr;
        if let Some(e) = self.engine.as_mut() {
            let s = e.next();
            return (s, s);
        }
        if let Some(f) = self.foot.as_mut() {
            let s = f.next(sr / p);
            return (s, s);
        }
        let n = self.rng.next();
        let v = self.vary;
        let s = match &self.sound {
            Sound::Footstep { .. } | Sound::Engine { .. } => 0.0,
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
            Sound::Glass => {
                // the crack of the pane, then shards ringing as they land, fewer and fewer
                let crack = self.f1.hp(n, 3000.0, sr) * (-t / 0.025).exp() * 1.4;
                let hit = if self.rng.unit() < 0.006 * (-t / 0.35).exp() { 1.0 } else { 0.0 };
                let f = 2600.0 + 3800.0 * v;
                let ring = self.bp.run(hit * n.signum() * 9.0, f * p, 24.0, sr) * 2.2 + self.bp2.run(hit * 7.0, (f * 1.62).min(9500.0) * p, 28.0, sr) * 1.6;
                crack + ring
            }
            Sound::Clang { freq } => {
                // a struck tube: partials that are not harmonic, the high ones dying first
                self.phase += TAU * freq * p / sr;
                let q = self.phase;
                let a = q.sin() * (-t / 0.45).exp() + (q * 2.76).sin() * 0.6 * (-t / 0.25).exp() + (q * 5.4).sin() * 0.35 * (-t / 0.12).exp();
                a * 0.6 + self.f1.lp(n, 5000.0, sr) * (-t / 0.008).exp() * 0.8
            }
            Sound::Boom { size } => {
                // the front, a deep push that falls in pitch, and debris and echoes rolling after it
                let k = size.clamp(0.3, 8.0);
                let f = 62.0 / k.sqrt() * p * (1.0 - 0.45 * (t / 0.4).min(1.0));
                self.phase += TAU * f / sr;
                let front = n * (-t / 0.006).exp() * 1.3;
                let push = self.phase.sin() * (-t / (0.22 * k.sqrt())).exp() * 1.5;
                let roll = self.f1.lp(n, 220.0 / k.sqrt() + 90.0, sr) * (-t / (0.45 * k.sqrt())).exp() * 2.6;
                let grit = self.f2.hp(n, 1800.0, sr) * (-t / 0.18).exp() * 0.22;
                (front + push + roll + grit) * (1.0 - (t / self.dur).powi(3)).max(0.0)
            }
            Sound::Tone { freq, .. } => {
                self.phase = (self.phase + TAU * freq * p / sr) % TAU;
                let env = if self.looping { (t / 0.005).min(1.0) } else { (t / 0.005).min(1.0) * (-t / (self.dur * 0.4)).exp() };
                self.phase.sin() * env * 0.5
            }
            Sound::Sample { data, channels, rate } => {
                let ch = (*channels).max(1);
                let frames = data.len() / ch;
                if frames == 0 {
                    return (0.0, 0.0);
                }
                let mut i = self.pos as usize;
                self.pos += (*rate as f64 / sr as f64) * p as f64;
                if i >= frames {
                    if !self.looping {
                        return (0.0, 0.0);
                    }
                    self.pos %= frames as f64;
                    i %= frames;
                }
                let l = data[i * ch];
                let r = if ch > 1 { data[i * ch + 1] } else { l };
                return (l, r);
            }
        };
        (s, s)
    }
}

/// Equal-power gains for a pan of -1..1, scaled so the centre keeps unity gain.
#[inline]
pub fn pan_gains(gain: f32, pan: f32) -> (f32, f32) {
    let th = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    let k = gain * std::f32::consts::SQRT_2;
    (th.cos() * k, th.sin() * k)
}

#[inline]
fn lp_coef(fc: f32, sr: f32) -> f32 {
    if fc >= 19_000.0 { 1.0 } else { 1.0 - (-TAU * fc.max(20.0) / sr).exp() }
}

struct Voice {
    id: u64,
    bus: usize,
    name: String,
    dialogue: Option<DialogueTag>,
    sound: Gen,
    // fractional-rate reader
    frac: f32,
    prev: (f32, f32),
    cur: (f32, f32),
    // placement now, and where it is going
    gl: f32,
    gr: f32,
    send: f32,
    rate: f32,
    lp_a: f32,
    t_gl: f32,
    t_gr: f32,
    t_send: f32,
    t_rate: f32,
    t_lp_a: f32,
    lp: [[f32; 2]; 2],
    /// stopping: fades out, then ends (quietly when it was interrupted)
    fading: bool,
    fade: f32,
    silent_end: bool,
}

impl Voice {
    fn new(play: Play, seed: u32, sr: f32) -> Self {
        let (gl, gr) = pan_gains(play.gain, play.pan);
        let lp_a = lp_coef(play.lowpass, sr);
        let rate = play.rate.clamp(0.25, 4.0);
        let sound = Gen::new(play.sound, play.pitch, play.looping, seed, sr);
        Voice {
            id: play.id,
            bus: play.bus.min(NBUS - 1),
            name: play.name,
            dialogue: play.dialogue,
            sound,
            frac: 1.0,
            prev: (0.0, 0.0),
            cur: (0.0, 0.0),
            gl,
            gr,
            send: play.send,
            rate,
            lp_a,
            t_gl: gl,
            t_gr: gr,
            t_send: play.send,
            t_rate: rate,
            t_lp_a: lp_a,
            lp: [[0.0; 2]; 2],
            fading: false,
            fade: 1.0,
            silent_end: false,
        }
    }

    fn update(&mut self, s: Spatial, sr: f32) {
        let (gl, gr) = pan_gains(s.gain, s.pan);
        self.t_gl = gl;
        self.t_gr = gr;
        self.t_send = s.send.clamp(0.0, 1.0);
        self.t_rate = s.rate.clamp(0.25, 4.0);
        self.t_lp_a = lp_coef(s.lowpass, sr);
    }

    /// One output sample: (left, right, reverb send).
    #[inline]
    fn next(&mut self, sr: f32, k_gain: f32, k_rate: f32) -> (f32, f32, f32) {
        self.gl += (self.t_gl - self.gl) * k_gain;
        self.gr += (self.t_gr - self.gr) * k_gain;
        self.send += (self.t_send - self.send) * k_gain;
        self.lp_a += (self.t_lp_a - self.lp_a) * k_gain;
        self.rate += (self.t_rate - self.rate) * k_rate;
        // read the sound at a fractional rate (linear interpolation)
        self.frac += self.rate;
        while self.frac >= 1.0 {
            self.frac -= 1.0;
            self.prev = self.cur;
            self.cur = self.sound.next(sr);
        }
        let f = self.frac;
        let mut l = self.prev.0 + (self.cur.0 - self.prev.0) * f;
        let mut r = self.prev.1 + (self.cur.1 - self.prev.1) * f;
        if self.lp_a < 0.999 || self.t_lp_a < 0.999 {
            let a = self.lp_a;
            self.lp[0][0] += a * (l - self.lp[0][0]);
            self.lp[0][1] += a * (self.lp[0][0] - self.lp[0][1]);
            self.lp[1][0] += a * (r - self.lp[1][0]);
            self.lp[1][1] += a * (self.lp[1][0] - self.lp[1][1]);
            l = self.lp[0][1];
            r = self.lp[1][1];
        } else {
            self.lp = [[l, l], [r, r]];
        }
        if self.fading {
            self.fade -= 1.0 / (0.04 * sr);
            let g = self.fade.max(0.0);
            l *= g;
            r *= g;
        }
        let (l, r) = (l * self.gl, r * self.gr);
        (l, r, (l + r) * 0.5 * self.send)
    }

    fn done(&self) -> bool {
        self.sound.done() || (self.fading && self.fade <= 0.0)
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
        for i in 0..NBUS {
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
                let (gain, pan) = ((0.05 + 0.1 * r.unit()) * c.birds.min(1.0), r.next() * 0.9);
                starts.push(Play::new(Sound::Tone { freq: 0.0, seconds: 0.0 }, gain, pan, BUS_AMBIENCE, &format!("bird:{base:.0}:{notes}")));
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
    pub mix: MixParams,
    /// mute/solo gain per bus now (glides, no clicks)
    ms_gain: [f32; NBUS],
    bus_lp: [[f32; 2]; NBUS],
    /// ducking: how much each bus's key is "on" now, and the gain it leaves each bus
    key: [f32; NBUS],
    duck_db: [f32; NBUS],
    pub reverb: Reverb,
    pub music: Music,
    events: Option<Sender<Event>>,
    pub dialogue_max: usize,
    queue: Vec<Play>,
}

impl Mixer {
    pub fn new(sr: f32, meters: Arc<Meters>) -> Self {
        Mixer {
            sr,
            target: AmbParams::default(),
            amb: Ambience::new(),
            voices: Vec::with_capacity(MAX_VOICES + 8),
            birds: Vec::with_capacity(8),
            seed: 0x2545_f491,
            muffle: Default::default(),
            meters,
            capture: None,
            captured: None,
            blocks: 0,
            mix: MixParams::default(),
            ms_gain: [1.0; NBUS],
            bus_lp: [[0.0; 2]; NBUS],
            key: [0.0; NBUS],
            duck_db: [0.0; NBUS],
            reverb: Reverb::new(sr),
            music: Music::new(sr),
            events: None,
            dialogue_max: 2,
            queue: Vec::with_capacity(MAX_DIALOGUE_QUEUE + 1),
        }
    }

    #[cfg(test)]
    pub fn meters(&self) -> &Meters {
        &self.meters
    }

    /// Where voice events (dialogue started, queued, ended...) go.
    pub fn set_events(&mut self, tx: Sender<Event>) {
        self.events = Some(tx);
    }

    fn emit(&self, e: Event) {
        if let Some(tx) = &self.events {
            let _ = tx.try_send(e);
        }
    }

    pub fn command(&mut self, c: Cmd) {
        match c {
            Cmd::Params(p) => self.target = p,
            Cmd::Play(p) => self.start(p),
            Cmd::StopAll => {
                for v in self.voices.iter() {
                    if v.id != 0 {
                        self.emit(Event::Ended(v.id));
                    }
                }
                for q in self.queue.iter() {
                    self.emit(Event::Dropped(q.id));
                }
                self.voices.clear();
                self.birds.clear();
                self.queue.clear();
            }
            Cmd::Capture(frames) => self.capture = Some((Vec::with_capacity(frames.min(48_000 * 60) * 2), frames)),
            Cmd::Update(id, s) => {
                let sr = self.sr;
                if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
                    v.update(s, sr);
                }
            }
            Cmd::Stop(id) => {
                if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
                    v.fading = true;
                }
                if let Some(i) = self.queue.iter().position(|q| q.id == id) {
                    self.queue.remove(i);
                    self.emit(Event::Dropped(id));
                }
            }
            Cmd::Engine { id, rpm, load, shift } => {
                if let Some(e) = self.voices.iter_mut().find(|v| v.id == id).and_then(|v| v.sound.engine.as_mut()) {
                    e.set(rpm, load, shift);
                }
            }
            Cmd::Mix(m) => self.mix = m,
            Cmd::Reverb(p) => self.reverb.target = p.clamped(),
            Cmd::Music(m) => match m {
                MusicCmd::On(on) => self.music.on = on,
                MusicCmd::State(s) => self.music.set_state(s),
                MusicCmd::Intensity(x) => self.music.intensity = x.clamp(0.0, 1.0),
                MusicCmd::Tempo(t) => self.music.set_tempo(t),
                MusicCmd::Key(k) => self.music.set_key(k),
                MusicCmd::Volume(v) => self.music.volume = v.clamp(0.0, 2.0),
                MusicCmd::Stem(i, s) => {
                    if i < self.music.stems.len() {
                        self.music.stems[i] = s;
                    }
                }
                MusicCmd::Stinger(k) => self.music.stinger(k),
            },
            Cmd::DialogueMax(n) => self.dialogue_max = n.clamp(1, 8),
        }
    }

    fn next_seed(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.seed
    }

    fn start(&mut self, p: Play) {
        if let Some(rest) = p.name.strip_prefix("bird:") {
            let mut it = rest.split(':');
            let base = it.next().and_then(|s| s.parse().ok()).unwrap_or(3000.0);
            let notes = it.next().and_then(|s| s.parse().ok()).unwrap_or(3);
            let seed = self.next_seed();
            if self.birds.len() < 8 {
                self.birds.push((Bird { base, notes, t: 0.0, phase: 0.0, rng: Rng(seed | 1), shape: (seed % 97) as f32 / 97.0 }, p.gain, p.pan));
            }
            return;
        }
        if p.dialogue.is_some() {
            self.admit_dialogue(p);
            return;
        }
        self.start_voice(p);
    }

    fn start_voice(&mut self, p: Play) {
        if self.voices.len() >= MAX_VOICES {
            // make room: the oldest one-shot, else the oldest that is not dialogue
            let i = self.voices.iter().position(|v| v.dialogue.is_none() && !v.sound.looping).or_else(|| self.voices.iter().position(|v| v.dialogue.is_none()));
            match i {
                Some(i) => {
                    let v = self.voices.remove(i);
                    if v.id != 0 {
                        self.emit(Event::Ended(v.id));
                    }
                }
                None => {
                    self.emit(Event::Dropped(p.id));
                    return;
                }
            }
        }
        let seed = self.next_seed();
        let id = p.id;
        let dialogue = p.dialogue.is_some();
        self.voices.push(Voice::new(p, seed, self.sr));
        if dialogue {
            self.emit(Event::Started(id));
        }
    }

    /// The dialogue line that stands in the way of `tag`, if any: the same speaker, or (when every
    /// dialogue voice is busy) the line with the lowest priority.
    fn blocker(&self, tag: &DialogueTag) -> Option<usize> {
        let active = || self.voices.iter().enumerate().filter(|(_, v)| !v.fading).filter_map(|(i, v)| v.dialogue.as_ref().map(|d| (i, d)));
        if !tag.speaker.is_empty()
            && let Some((i, _)) = active().find(|(_, d)| d.speaker == tag.speaker)
        {
            return Some(i);
        }
        if active().count() >= self.dialogue_max {
            return active().min_by_key(|(_, d)| d.priority).map(|(i, _)| i);
        }
        None
    }

    fn admit_dialogue(&mut self, p: Play) {
        let tag = p.dialogue.clone().expect("dialogue");
        let Some(b) = self.blocker(&tag) else {
            self.start_voice(p);
            return;
        };
        let theirs = self.voices[b].dialogue.as_ref().map(|d| d.priority).unwrap_or(0);
        let same_speaker = !tag.speaker.is_empty() && self.voices[b].dialogue.as_ref().is_some_and(|d| d.speaker == tag.speaker);
        let outranks = tag.priority > theirs || (same_speaker && tag.priority == theirs && tag.policy == Policy::Interrupt);
        if outranks && tag.policy != Policy::Queue {
            let v = &mut self.voices[b];
            v.fading = true;
            v.silent_end = true;
            let id = v.id;
            self.emit(Event::Interrupted(id));
            self.start_voice(p);
        } else if tag.policy == Policy::Drop {
            self.emit(Event::Dropped(p.id));
        } else {
            if self.queue.len() >= MAX_DIALOGUE_QUEUE {
                // the queue is full: the lowest priority waiting line goes (maybe this one)
                let (i, low) = self.queue.iter().enumerate().map(|(i, q)| (i, q.dialogue.as_ref().map(|d| d.priority).unwrap_or(0))).min_by_key(|x| x.1).unwrap_or((0, 0));
                if low >= tag.priority {
                    self.emit(Event::Dropped(p.id));
                    return;
                }
                let q = self.queue.remove(i);
                self.emit(Event::Dropped(q.id));
            }
            self.emit(Event::Queued(p.id));
            self.queue.push(p);
        }
    }

    /// Start waiting dialogue lines that can now play (highest priority first, then oldest).
    fn pump_queue(&mut self) {
        while !self.queue.is_empty() {
            let mut best: Option<(usize, u8)> = None;
            for (i, q) in self.queue.iter().enumerate() {
                let tag = q.dialogue.as_ref().expect("dialogue");
                if self.blocker(tag).is_none() && best.is_none_or(|(_, p)| tag.priority > p) {
                    best = Some((i, tag.priority));
                }
            }
            let Some((i, _)) = best else { break };
            let p = self.queue.remove(i);
            self.start_voice(p);
        }
    }

    /// Fill an interleaved buffer with `channels` channels (1 or more; extra channels get the left/right pair repeated).
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        let ch = channels.max(1);
        let sr = self.sr;
        let mut starts = vec![];
        let mut peak = [0.0f32; 8];
        let mut sq = [0.0f32; 8];
        let frames = out.len() / ch;
        let k_gain = 1.0 - (-1.0 / (0.02 * sr)).exp();
        let k_rate = 1.0 - (-1.0 / (0.06 * sr)).exp();
        let k_ms = 1.0 - (-1.0 / (0.01 * sr)).exp();
        let k_att = 1.0 - (-1.0 / (self.mix.attack.max(0.005) * sr)).exp();
        let k_rel = 1.0 - (-1.0 / (self.mix.release.max(0.005) * sr)).exp();
        // per block: what keys the ducking, mute/solo, bus filters
        let mut keyed = [false; NBUS];
        for v in self.voices.iter() {
            if !v.fading {
                keyed[v.bus] = true;
            }
        }
        let any_solo = self.mix.solo.iter().any(|s| *s);
        let ms_target: [f32; NBUS] = std::array::from_fn(|b| if self.mix.mute[b] || (any_solo && !self.mix.solo[b]) { 0.0 } else { 1.0 });
        let bus_lp_a: [f32; NBUS] = std::array::from_fn(|b| lp_coef(self.mix.lowpass[b], sr));
        let duck_any = self.mix.duck.iter().flatten().any(|d| *d > 0.0);
        self.reverb.update(frames);
        for f in 0..frames {
            self.amb.smooth(&self.target, sr);
            let g = self.amb.cur.bus_gain;
            let mut bus = [[0.0f32; 2]; NBUS];
            let mut send = [0.0f32; NBUS];
            let (al, ar) = self.amb.next(sr, &mut starts);
            bus[BUS_AMBIENCE][0] += al;
            bus[BUS_AMBIENCE][1] += ar;
            send[BUS_AMBIENCE] += (al + ar) * 0.04;
            for (b, gain, pan) in self.birds.iter_mut() {
                let s = b.next(sr) * *gain;
                bus[BUS_AMBIENCE][0] += s * (1.0 - *pan).min(1.0);
                bus[BUS_AMBIENCE][1] += s * (1.0 + *pan).min(1.0);
                send[BUS_AMBIENCE] += s * 0.15;
            }
            for v in self.voices.iter_mut() {
                let (l, r, s) = v.next(sr, k_gain, k_rate);
                bus[v.bus][0] += l;
                bus[v.bus][1] += r;
                send[v.bus] += s;
            }
            let (ml, mr) = self.music.next();
            bus[BUS_MUSIC][0] += ml;
            bus[BUS_MUSIC][1] += mr;
            send[BUS_MUSIC] += (ml + mr) * 0.06;
            // sidechain ducking
            if duck_any {
                for b in 0..NBUS {
                    let want = keyed[b] as i32 as f32;
                    let k = if want > self.key[b] { k_att } else { k_rel };
                    self.key[b] += (want - self.key[b]) * k;
                }
                for t in 0..NBUS {
                    let mut db = 0.0;
                    for s in 0..NBUS {
                        db += self.mix.duck[s][t] * self.key[s];
                    }
                    self.duck_db[t] = db;
                }
            }
            let mut mix = [0.0f32; 2];
            let mut rv_in = 0.0f32;
            for b in 0..NBUS {
                self.ms_gain[b] += (ms_target[b] - self.ms_gain[b]) * k_ms;
                let duck = if self.duck_db[b] > 0.01 { (-self.duck_db[b] * 0.115_129_25).exp() } else { 1.0 };
                let gain = g[b] * self.ms_gain[b] * duck;
                if gain == 0.0 {
                    continue;
                }
                let a = bus_lp_a[b];
                for c in 0..2 {
                    let mut s = bus[b][c];
                    if a < 1.0 {
                        self.bus_lp[b][c] += a * (s - self.bus_lp[b][c]);
                        s = self.bus_lp[b][c];
                    }
                    let s = s * gain;
                    mix[c] += s;
                    peak[b] = peak[b].max(s.abs());
                    sq[b] += s * s * 0.5;
                }
                rv_in += send[b] * gain;
            }
            // the reverb return
            let (rl, rr) = self.reverb.process(rv_in, rv_in);
            mix[0] += rl;
            mix[1] += rr;
            peak[METER_REVERB] = peak[METER_REVERB].max(rl.abs().max(rr.abs()));
            sq[METER_REVERB] += (rl * rl + rr * rr) * 0.5;
            // under water: only the low end gets through
            let fc = if self.amb.cur.underwater { 350.0 } else { 20_000.0 };
            for c in 0..2 {
                let m = if self.amb.cur.underwater { self.muffle[c].lp(mix[c], fc, sr) * 1.4 } else { self.muffle[c].lp(mix[c], fc, sr) };
                // gentle limiter
                mix[c] = (m * 0.9).tanh();
                peak[METER_MASTER] = peak[METER_MASTER].max(mix[c].abs());
                sq[METER_MASTER] += mix[c] * mix[c] * 0.5;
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
        // voices that finished
        let mut dialogue_ended = false;
        let mut i = 0;
        while i < self.voices.len() {
            if self.voices[i].done() {
                let v = self.voices.remove(i);
                dialogue_ended |= v.dialogue.is_some();
                if v.id != 0 && !v.silent_end {
                    self.emit(Event::Ended(v.id));
                }
            } else {
                i += 1;
            }
        }
        if dialogue_ended || !self.queue.is_empty() {
            self.pump_queue();
        }
        self.birds.retain(|(b, _, _)| b.t < b.dur());
        for p in starts {
            self.start(p);
        }
        let m = &self.meters;
        if frames > 0 {
            for i in 0..8 {
                store(&m.peak[i], peak[i]);
                store(&m.rms[i], (sq[i] / frames as f32).sqrt());
            }
        }
        for b in 0..NBUS {
            store(&m.duck_db[b], self.duck_db[b]);
        }
        let mu = &self.music;
        let vals = [mu.volume * mu.on as i32 as f32, mu.state as f32, mu.bar() as f32, mu.beat() as f32, mu.intensity, mu.layer_gain[0], mu.layer_gain[1], mu.layer_gain[2], mu.layer_gain[3], mu.bpm()];
        for (a, v) in m.music.iter().zip(vals) {
            store(a, v);
        }
        let r = self.reverb.cur;
        for (a, v) in m.reverb.iter().zip([r.decay, r.size, r.damping, r.wet, r.predelay]) {
            store(a, v);
        }
        m.voices.store((self.voices.len() + self.birds.len()) as u32, Ordering::Relaxed);
        m.dialogue_active.store(self.voices.iter().filter(|v| v.dialogue.is_some() && !v.fading).count() as u32, Ordering::Relaxed);
        m.dialogue_queued.store(self.queue.len() as u32, Ordering::Relaxed);
        self.blocks = self.blocks.wrapping_add(1);
        m.blocks.store(self.blocks, Ordering::Relaxed);
        if self.blocks.is_multiple_of(8)
            && let Ok(mut l) = m.playing.try_lock()
        {
            l.clear();
            l.extend(self.voices.iter().map(|v| v.name.clone()));
            l.extend(self.birds.iter().map(|_| "bird".to_string()));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn mixer() -> Mixer {
        let mut m = Mixer::new(48_000.0, Arc::new(Meters::default()));
        m.reverb.set_now(ReverbParams { wet: 0.0, ..ReverbParams::default() });
        m
    }

    pub(crate) fn render(m: &mut Mixer, seconds: f32) -> Vec<f32> {
        let mut out = vec![0.0; (48_000.0 * seconds) as usize * 2];
        for chunk in out.chunks_mut(1024) {
            m.render(chunk, 2);
        }
        out
    }

    pub(crate) fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt()
    }

    fn unity() -> AmbParams {
        AmbParams { bus_gain: [1.0; NBUS], ..Default::default() }
    }

    fn play(sound: Sound) -> Play {
        Play::new(sound, 1.0, 0.0, BUS_EFFECTS, "t")
    }

    /// Zero crossings per second of the left channel.
    pub(crate) fn zcr(v: &[f32]) -> f32 {
        let l: Vec<f32> = v.iter().step_by(2).copied().collect();
        let n = l.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
        n as f32 / (l.len() as f32 / 48_000.0)
    }

    /// Share of the energy above ~2 kHz, from first differences.
    pub(crate) fn hf_ratio(v: &[f32]) -> f32 {
        let l: Vec<f32> = v.iter().step_by(2).copied().collect();
        let d: f32 = l.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
        let e: f32 = l.iter().map(|x| x * x).sum();
        d / e.max(1e-12)
    }

    #[test]
    fn silence_without_wind_or_sounds() {
        let mut m = mixer();
        m.command(Cmd::Params(unity()));
        let out = render(&mut m, 0.5);
        assert!(rms(&out) < 1e-4, "{}", rms(&out));
    }

    #[test]
    fn wind_is_louder_when_stronger() {
        let level = |w: f32| {
            let mut m = mixer();
            m.command(Cmd::Params(AmbParams { wind: w, ..unity() }));
            render(&mut m, 1.5);
            rms(&render(&mut m, 1.0))
        };
        let (calm, gale) = (level(0.2), level(1.5));
        assert!(gale > calm * 3.0, "calm {calm} gale {gale}");
        assert!(gale < 0.9, "limited: {gale}");
    }

    #[test]
    fn every_procedural_sound_makes_sound_and_ends() {
        let mut sounds = vec![
            Sound::Thud { freq: 80.0 },
            Sound::Chop,
            Sound::Creak,
            Sound::Crash,
            Sound::Splash,
            Sound::Glass,
            Sound::Clang { freq: 400.0 },
            Sound::Boom { size: 0.5 },
            Sound::Tone { freq: 880.0, seconds: 0.2 },
            Sound::Sample { data: Arc::new(vec![0.5; 4800]), channels: 1, rate: 48_000.0 },
        ];
        for s in crate::audio_foley::ALL_SURFACES {
            sounds.push(Sound::Footstep { surface: s, shoe: Shoe::Boot });
        }
        for s in sounds {
            let mut m = mixer();
            m.command(Cmd::Params(unity()));
            m.command(Cmd::Play(play(s.clone())));
            let out = render(&mut m, 2.5);
            let r = rms(&out);
            assert!(r > 1e-4 && out.iter().all(|x| x.is_finite() && x.abs() <= 1.0), "{s:?}: rms {r}");
            assert!(m.voices.is_empty(), "{s:?} did not end");
        }
    }

    #[test]
    fn pan_moves_sound_to_one_side() {
        let mut m = mixer();
        m.command(Cmd::Params(unity()));
        m.command(Cmd::Play(Play::new(Sound::Chop, 1.0, 1.0, BUS_EFFECTS, "t")));
        let out = render(&mut m, 0.3);
        let l: Vec<f32> = out.iter().step_by(2).copied().collect();
        let r: Vec<f32> = out.iter().skip(1).step_by(2).copied().collect();
        assert!(rms(&l) < 1e-5 && rms(&r) > 1e-3, "{} {}", rms(&l), rms(&r));
    }

    #[test]
    fn audio_pan_is_equal_power() {
        for p in [-1.0, -0.5, 0.0, 0.3, 1.0] {
            let (l, r) = pan_gains(1.0, p);
            assert!((l * l + r * r - 2.0).abs() < 1e-4, "{p}");
        }
        assert_eq!(pan_gains(1.0, 0.0).0, pan_gains(1.0, 0.0).1);
    }

    #[test]
    fn birds_sing_in_the_day_forest() {
        let mut m = mixer();
        m.command(Cmd::Params(AmbParams { birds: 1.0, forest: 1.0, ..unity() }));
        render(&mut m, 6.0);
        let out = render(&mut m, 6.0);
        assert!(rms(&out) > 1e-3);
    }

    #[test]
    fn capture_records_the_mix() {
        let mut m = mixer();
        m.command(Cmd::Params(AmbParams { wind: 1.0, ..unity() }));
        m.command(Cmd::Capture(4800));
        render(&mut m, 0.2);
        assert_eq!(m.captured.as_ref().map(|c| c.len()), Some(9600));
    }

    #[test]
    fn muted_bus_is_silent() {
        let mut m = mixer();
        let mut p = AmbParams { wind: 1.5, ..unity() };
        p.bus_gain[BUS_AMBIENCE] = 0.0;
        m.command(Cmd::Params(p));
        let out = render(&mut m, 1.0);
        assert!(rms(&out) < 1e-4);
    }

    fn tone(id: u64, bus: usize, freq: f32) -> Play {
        let mut p = Play::new(Sound::Tone { freq, seconds: 1.0 }, 0.5, 0.0, bus, "tone");
        p.id = id;
        p.looping = true;
        p
    }

    #[test]
    fn audio_doppler_rate_raises_pitch() {
        let measure = |rate: f32| {
            let mut m = mixer();
            m.command(Cmd::Params(unity()));
            m.command(Cmd::Play(tone(1, BUS_EFFECTS, 500.0)));
            m.command(Cmd::Update(1, Spatial { gain: 0.5, rate, ..Default::default() }));
            render(&mut m, 0.3);
            zcr(&render(&mut m, 0.5))
        };
        let (away, still, towards) = (measure(0.85), measure(1.0), measure(1.15));
        assert!((still / 1000.0 - 1.0).abs() < 0.02, "{still}");
        assert!(towards > still * 1.1 && away < still * 0.9, "{away} {still} {towards}");
    }

    #[test]
    fn audio_occlusion_lowpass_removes_high_frequencies() {
        let noise: Vec<f32> = {
            let mut r = Rng(77);
            (0..48_000).map(|_| r.next() * 0.3).collect()
        };
        let measure = |lp: f32| {
            let mut m = mixer();
            m.command(Cmd::Params(unity()));
            let mut p = Play::new(Sound::Sample { data: Arc::new(noise.clone()), channels: 1, rate: 48_000.0 }, 1.0, 0.0, BUS_EFFECTS, "n");
            p.id = 2;
            p.looping = true;
            m.command(Cmd::Play(p));
            m.command(Cmd::Update(2, Spatial { lowpass: lp, ..Default::default() }));
            render(&mut m, 0.2);
            hf_ratio(&render(&mut m, 0.5))
        };
        let (open, occluded) = (measure(20_000.0), measure(700.0));
        assert!(occluded < open * 0.2, "open {open} occluded {occluded}");
    }

    #[test]
    fn audio_dialogue_ducks_music() {
        let mut m = mixer();
        m.command(Cmd::Params(unity()));
        m.command(Cmd::Music(MusicCmd::State(0)));
        m.command(Cmd::Music(MusicCmd::Intensity(0.8)));
        m.command(Cmd::Music(MusicCmd::On(true)));
        let music_rms = |m: &mut Mixer, secs: f32| {
            let mut acc = 0.0;
            let n = (secs * 48_000.0 / 1024.0) as usize;
            let mut buf = vec![0.0; 2048];
            for _ in 0..n {
                m.render(&mut buf, 2);
                acc += m.meters.read(BUS_MUSIC).1.powi(2);
            }
            (acc / n as f32).sqrt()
        };
        music_rms(&mut m, 2.0);
        let before = music_rms(&mut m, 2.0);
        let mut line = Play::new(Sound::Tone { freq: 200.0, seconds: 3.0 }, 0.3, 0.0, BUS_DIALOGUE, "line");
        line.id = 9;
        line.dialogue = Some(DialogueTag { priority: 5, speaker: "a".into(), policy: Policy::Interrupt });
        m.command(Cmd::Play(line));
        music_rms(&mut m, 0.5);
        let during = music_rms(&mut m, 2.0);
        let ducked = load(&m.meters.duck_db[BUS_MUSIC]);
        assert!(during < before * 0.55, "before {before} during {during}");
        assert!(ducked > 8.0, "{ducked}");
        // and it comes back
        music_rms(&mut m, 2.0);
        let after = music_rms(&mut m, 2.0);
        assert!(after > before * 0.7, "before {before} after {after}");
    }

    fn line(id: u64, speaker: &str, priority: u8, policy: Policy) -> Play {
        let mut p = Play::new(Sound::Tone { freq: 300.0, seconds: 0.5 }, 0.2, 0.0, BUS_DIALOGUE, "line");
        p.id = id;
        p.dialogue = Some(DialogueTag { priority, speaker: speaker.into(), policy });
        p
    }

    #[test]
    fn audio_dialogue_priorities_interrupt_queue_drop() {
        let (tx, rx) = crossbeam_channel::bounded(64);
        let mut m = mixer();
        m.set_events(tx);
        m.command(Cmd::DialogueMax(1));
        m.command(Cmd::Play(line(1, "guard", 3, Policy::Interrupt)));
        // lower priority, queue: waits
        m.command(Cmd::Play(line(2, "farmer", 1, Policy::Queue)));
        // lower priority, drop: gone
        m.command(Cmd::Play(line(3, "child", 1, Policy::Drop)));
        // higher priority: cuts the guard
        m.command(Cmd::Play(line(4, "captain", 8, Policy::Interrupt)));
        let ev: Vec<Event> = rx.try_iter().collect();
        assert_eq!(ev, vec![Event::Started(1), Event::Queued(2), Event::Dropped(3), Event::Interrupted(1), Event::Started(4)]);
        render(&mut m, 0.8);
        let ev: Vec<Event> = rx.try_iter().collect();
        // the captain finishes, then the queued farmer plays and finishes
        assert!(ev.contains(&Event::Ended(4)) && ev.contains(&Event::Started(2)), "{ev:?}");
        assert!(!ev.contains(&Event::Ended(1)), "an interrupted line does not also end: {ev:?}");
        render(&mut m, 1.0);
        assert!(rx.try_iter().any(|e| e == Event::Ended(2)));
    }

    #[test]
    fn audio_dialogue_same_speaker_replaces_line() {
        let (tx, rx) = crossbeam_channel::bounded(64);
        let mut m = mixer();
        m.set_events(tx);
        m.command(Cmd::Play(line(1, "bob", 5, Policy::Interrupt)));
        m.command(Cmd::Play(line(2, "ann", 5, Policy::Interrupt)));
        m.command(Cmd::Play(line(3, "bob", 5, Policy::Interrupt)));
        let ev: Vec<Event> = rx.try_iter().collect();
        assert_eq!(ev, vec![Event::Started(1), Event::Started(2), Event::Interrupted(1), Event::Started(3)]);
    }

    #[test]
    fn audio_mix_mute_solo_and_lowpass() {
        let run = |mix: MixParams| {
            let mut m = mixer();
            m.command(Cmd::Params(unity()));
            m.command(Cmd::Mix(mix));
            m.command(Cmd::Play(tone(1, BUS_EFFECTS, 3000.0)));
            m.command(Cmd::Play(tone(2, BUS_UI, 3000.0)));
            render(&mut m, 0.2);
            render(&mut m, 0.3);
            (m.meters.read(BUS_EFFECTS).1, m.meters.read(BUS_UI).1)
        };
        let base = run(MixParams::default());
        assert!(base.0 > 0.1 && base.1 > 0.1, "{base:?}");
        let mut mute = MixParams::default();
        mute.mute[BUS_EFFECTS] = true;
        let r = run(mute);
        assert!(r.0 < 1e-4 && r.1 > 0.1, "{r:?}");
        let mut solo = MixParams::default();
        solo.solo[BUS_EFFECTS] = true;
        let r = run(solo);
        assert!(r.0 > 0.1 && r.1 < 1e-4, "{r:?}");
        let mut lp = MixParams::default();
        lp.lowpass[BUS_UI] = 300.0;
        let r = run(lp);
        assert!(r.1 < base.1 * 0.2, "{r:?}");
    }

    #[test]
    fn audio_engine_voice_follows_rpm() {
        let mut m = mixer();
        m.command(Cmd::Params(unity()));
        let mut p = Play::new(Sound::Engine { profile: Profile::parse("v8").unwrap(), rpm: 1200.0, load: 0.2 }, 1.0, 0.0, BUS_VEHICLES, "engine");
        p.id = 5;
        p.looping = true;
        m.command(Cmd::Play(p));
        render(&mut m, 0.3);
        m.command(Cmd::Engine { id: 5, rpm: 3000.0, load: 0.2, shift: false });
        render(&mut m, 0.5);
        let rpm = m.voices[0].sound.engine.as_ref().unwrap().rpm();
        assert!((rpm - 3000.0).abs() < 30.0, "{rpm}");
        m.command(Cmd::Stop(5));
        render(&mut m, 0.2);
        assert!(m.voices.is_empty());
    }

    #[test]
    fn audio_reverb_send_adds_a_tail() {
        let tail = |send: f32| {
            let mut m = mixer();
            m.reverb.set_now(crate::audio_reverb::preset("hall").unwrap());
            m.command(Cmd::Params(unity()));
            let mut p = Play::new(Sound::Chop, 1.0, 0.0, BUS_EFFECTS, "chop");
            p.send = send;
            m.command(Cmd::Play(p));
            render(&mut m, 0.5);
            rms(&render(&mut m, 0.5))
        };
        let (dry, wet) = (tail(0.0), tail(1.0));
        assert!(wet > dry * 10.0 && wet > 1e-4, "dry {dry} wet {wet}");
        assert!(dry < 1e-4);
    }

    /// A busy mix: 64 voices placed and moving, reverb, music at full intensity, two engines.
    /// Debug builds render a quarter second; release builds a full second and must be well under real time.
    #[test]
    fn audio_busy_mix_renders_faster_than_real_time() {
        let mut m = Mixer::new(48_000.0, Arc::new(Meters::default()));
        m.reverb.set_now(crate::audio_reverb::preset("cathedral").unwrap());
        m.command(Cmd::Params(AmbParams { wind: 1.0, forest: 1.0, water: 0.5, birds: 1.0, ..unity() }));
        m.command(Cmd::Music(MusicCmd::State(2)));
        m.command(Cmd::Music(MusicCmd::Intensity(1.0)));
        m.command(Cmd::Music(MusicCmd::On(true)));
        let noise: Arc<Vec<f32>> = Arc::new({
            let mut r = Rng(3);
            (0..96_000).map(|_| r.next() * 0.1).collect()
        });
        for i in 0..64u64 {
            let mut p = Play::new(Sound::Sample { data: noise.clone(), channels: 1, rate: 44_100.0 }, 0.05, 0.0, BUS_EFFECTS, "busy");
            p.id = 100 + i;
            p.looping = true;
            p.send = 0.5;
            m.command(Cmd::Play(p));
        }
        for i in 0..2u64 {
            let mut p = Play::new(Sound::Engine { profile: Profile::parse(if i == 0 { "v8" } else { "inline4" }).unwrap(), rpm: 3000.0, load: 0.7 }, 0.3, 0.0, BUS_VEHICLES, "engine");
            p.id = 10 + i;
            p.looping = true;
            m.command(Cmd::Play(p));
        }
        let secs = if cfg!(debug_assertions) { 0.25 } else { 1.0 };
        let blocks = (48_000.0 * secs / 960.0) as usize;
        let mut buf = vec![0.0f32; 960 * 2];
        let t0 = std::time::Instant::now();
        for b in 0..blocks {
            // every 20 ms block the engine moves every voice (as audio.rs does each frame)
            for i in 0..64u64 {
                let a = (b as f32 * 0.05 + i as f32).sin();
                m.command(Cmd::Update(100 + i, Spatial { gain: 0.05, pan: a, rate: 1.0 + 0.1 * a, lowpass: 3000.0 + 2000.0 * a, send: 0.4 }));
            }
            m.command(Cmd::Engine { id: 10, rpm: 2000.0 + b as f32 * 20.0, load: 0.8, shift: false });
            m.render(&mut buf, 2);
        }
        let took = t0.elapsed().as_secs_f64();
        assert_eq!(m.voices.len(), 66);
        assert!(buf.iter().all(|x| x.is_finite()));
        println!("busy mix: {secs} s of audio (64 voices + 2 engines + reverb + music + ambience) rendered in {:.1} ms ({:.1}% of real time)", took * 1000.0, took / secs * 100.0);
        // must keep up with real time; CI runners share their cores with the other tests, so no tighter bound
        if !cfg!(debug_assertions) {
            assert!(took < secs, "took {took} s");
        }
    }
}
