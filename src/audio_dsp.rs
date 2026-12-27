//! The audio mixer: procedural ambience (audio_nature.rs), procedural sounds
//! (footsteps in audio_foley.rs, effects in audio_fx.rs), WAV playback, vehicle
//! engines, adaptive music and dialogue, mixed on buses (with mute, solo,
//! low-pass and sidechain ducking) and a reverb send, through a look-ahead
//! limiter, with meters.
//!
//! Every voice can be placed in 3D: the engine (audio.rs, audio_spatial.rs)
//! works out each voice's gain, pan, Doppler rate, low-pass (occlusion and air
//! absorption) and reverb send every frame and sends them as `Cmd::Update`; the
//! mixer glides to them, and reads the voice at a fractional rate for the
//! Doppler shift. A voice can also start late, by the time its sound needs to
//! arrive. On loudspeakers a voice is panned by level; on headphones by what a
//! head does: the far ear hears it later and duller.
//!
//! Everything here runs on the audio thread, in pieces of `BLOCK` frames, and
//! neither allocates nor frees memory there: the engine builds voices
//! (`Voice::boxed`) and gets the finished ones back to drop. The engine talks to
//! it only through `Cmd`s and hears back through `Event`s.

#![allow(clippy::needless_range_loop)] // per-channel DSP reads clearest with indices

use crate::audio_engine_synth::{EngineSynth, Profile, Road};
use crate::audio_foley::{Footstep, Shoe, Surface};
use crate::audio_fx::{Fx, FxSynth};
use crate::audio_music::{Music, Stem};
use crate::audio_nature::Nature;
pub use crate::audio_nature::AmbParams;
use crate::audio_prim::{glide, lp_a, sin1, Lp1, BLOCK};
use crate::audio_reverb::{Reverb, ReverbParams};
use crossbeam_channel::Sender;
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
/// Voices that gave way to others and are fading out in a few milliseconds.
const MAX_LEAVING: usize = 16;
pub const MAX_DIALOGUE_QUEUE: usize = 16;
/// The loudest sample the mix lets through (-1 dBFS).
pub const CEILING: f32 = 0.891;

pub fn bus_index(name: &str) -> Option<usize> {
    BUSES.iter().position(|b| *b == name)
}

/// A sound to start.
#[derive(Clone, Debug)]
pub enum Sound {
    Footstep { surface: Surface, shoe: Shoe },
    /// an effect; `seconds` limits one that loops (0 = until stopped)
    Fx { fx: Fx, seconds: f32 },
    Tone { freq: f32, seconds: f32 },
    Sample { data: Arc<Vec<f32>>, channels: usize, rate: f32 },
    /// A running engine (loops until stopped); rpm and load are its first values.
    Engine { profile: Profile, rpm: f32, load: f32 },
}

impl From<Fx> for Sound {
    fn from(fx: Fx) -> Sound {
        Sound::Fx { fx, seconds: 0.0 }
    }
}

/// The sounds `play_sound` knows by name, besides `.wav` files.
pub fn procedural() -> Vec<&'static str> {
    ["footstep", "thud", "chop", "creak", "crash", "splash", "tone"].into_iter().chain(crate::audio_fx::NAMED.iter().map(|x| x.0)).collect()
}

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
    /// seconds before it is heard (sound takes 3 seconds a kilometre)
    pub delay: f32,
    pub dialogue: Option<DialogueTag>,
}

impl Play {
    pub fn new(sound: Sound, gain: f32, pan: f32, bus: usize, name: &str) -> Self {
        Play { sound, gain, pan, pitch: 1.0, bus, name: name.to_string(), id: 0, looping: false, lowpass: 20_000.0, send: 0.0, rate: 1.0, delay: 0.0, dialogue: None }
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
    /// Start a sound, building it here (tests; the engine sends `Start`).
    Play(Play),
    /// Start a sound the engine built (`Voice::boxed`), so nothing is allocated here.
    Start(Box<Voice>),
    StopAll,
    /// Record this many frames of the final mix (stereo) into the buffer (which has room for them)
    /// and send it back.
    Capture(Vec<f32>, usize),
    /// New placement of a voice.
    Update(u64, Spatial),
    /// Stop a voice (quick fade), or take a dialogue line off the queue.
    Stop(u64),
    /// Engine voice: rpm, load (throttle 0..1), a gear shift happened.
    Engine { id: u64, rpm: f32, load: f32, shift: bool },
    /// How the car around an engine voice moves over the road.
    Road(u64, Road),
    /// Headphones: place voices by what a head does to sound instead of by level alone.
    Headphones(bool),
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
    /// how much the limiter turns the mix down now, dB
    pub limit_db: AtomicU32,
    /// share of real time the mixer needs (0.1 = 10%)
    pub cpu: AtomicU32,
    /// names of the voices playing, written now and then (not real-time critical)
    pub playing: std::sync::Mutex<Vec<Name>>,
}

/// A voice's name, held in place so that listing them allocates nothing.
#[derive(Clone, Copy)]
pub struct Name {
    len: u8,
    b: [u8; 47],
}
impl Name {
    pub fn new(s: &str) -> Self {
        let mut len = s.len().min(47);
        while !s.is_char_boundary(len) {
            len -= 1;
        }
        let mut b = [0; 47];
        b[..len].copy_from_slice(&s.as_bytes()[..len]);
        Name { len: len as u8, b }
    }
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.b[..self.len as usize]).unwrap_or("")
    }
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

// ------------------------------------------------------------------ voices

/// The sound itself, at its own rate (the voice resamples it for Doppler).
struct Gen {
    sound: Sound,
    pitch: f32,
    t: f32,
    dur: f32,
    phase: f32,
    /// sample read position (frames)
    pos: f64,
    looping: bool,
    foot: Option<Box<Footstep>>,
    fx: Option<Box<FxSynth>>,
    engine: Option<Box<EngineSynth>>,
}

/// Four-point, third-order Hermite interpolation between `b` and `c`.
#[inline]
fn hermite(a: f32, b: f32, c: f32, d: f32, u: f32) -> f32 {
    let c1 = (c - a) * 0.5;
    let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
    let c3 = (d - a) * 0.5 + 1.5 * (b - c);
    ((c3 * u + c2) * u + c1) * u + b
}

impl Gen {
    fn new(sound: Sound, pitch: f32, looping: bool, seed: u32, sr: f32) -> Self {
        let p = pitch.max(0.05);
        let (mut foot, mut fx, mut engine) = (None, None, None);
        let dur = match &sound {
            // a pitched step or effect is the same recipe at another sample rate
            Sound::Footstep { surface, shoe } => {
                let f = Footstep::new(*surface, *shoe, (seed >> 8) as u8 as f32 / 255.0, seed, sr / p);
                let d = f.dur / p;
                foot = Some(Box::new(f));
                d
            }
            Sound::Fx { fx: f, seconds } => {
                let f = FxSynth::new(*f, if looping { 0.0 } else { *seconds * p }, seed, sr / p);
                let d = f.dur / p;
                fx = Some(Box::new(f));
                d
            }
            Sound::Tone { seconds, .. } => *seconds / p,
            Sound::Sample { data, channels, rate } => data.len() as f32 / (*channels).max(1) as f32 / rate.max(1.0) / p,
            Sound::Engine { profile, rpm, load } => {
                let mut e = EngineSynth::new(*profile, sr, seed);
                e.set(*rpm, *load, false);
                e.settle();
                engine = Some(Box::new(e));
                f32::INFINITY
            }
        };
        Gen { sound, pitch: p, t: 0.0, dur, phase: 0.0, pos: 0.0, looping, foot, fx, engine }
    }

    fn done(&self) -> bool {
        !self.looping && self.t >= self.dur
    }

    fn stereo(&self) -> bool {
        matches!(&self.sound, Sound::Sample { channels, .. } if *channels > 1)
    }

    /// The next samples; the right ear's only for stereo files.
    fn fill(&mut self, l: &mut [f32], r: &mut [f32], sr: f32) {
        let n = l.len();
        let t0 = self.t;
        self.t += n as f32 / sr;
        if let Some(e) = self.engine.as_mut() {
            for o in l.iter_mut() {
                *o = e.next();
            }
            return;
        }
        if let Some(f) = self.foot.as_mut() {
            for c in l.chunks_mut(BLOCK) {
                f.fill(c);
            }
            return;
        }
        if let Some(f) = self.fx.as_mut() {
            for c in l.chunks_mut(BLOCK) {
                f.fill(c, sr / self.pitch);
            }
            return;
        }
        match &self.sound {
            Sound::Tone { freq, .. } => {
                let d = freq * self.pitch / sr;
                for (i, o) in l.iter_mut().enumerate() {
                    let t = t0 + i as f32 / sr;
                    self.phase = (self.phase + d).fract();
                    let mut env = (t / 0.005).min(1.0);
                    if !self.looping {
                        env *= (-t / (self.dur * 0.4)).exp() * ((self.dur - t) / 0.01).clamp(0.0, 1.0);
                    }
                    *o = sin1(self.phase) * env * 0.5;
                }
            }
            Sound::Sample { data, channels, rate } => {
                let ch = (*channels).max(1);
                let frames = (data.len() / ch) as i64;
                let step = (*rate as f64 / sr as f64) * self.pitch as f64;
                let get = |i: i64, c: usize| -> f32 {
                    let i = if self.looping { i.rem_euclid(frames.max(1)) } else { i };
                    if i < 0 || i >= frames { 0.0 } else { data[i as usize * ch + c] }
                };
                for i in 0..n {
                    if frames == 0 || (!self.looping && self.pos >= frames as f64) {
                        l[i] = 0.0;
                        r[i.min(r.len() - 1)] = 0.0;
                        continue;
                    }
                    let k = self.pos.floor();
                    let (u, k) = ((self.pos - k) as f32, k as i64);
                    l[i] = if u == 0.0 { get(k, 0) } else { hermite(get(k - 1, 0), get(k, 0), get(k + 1, 0), get(k + 2, 0), u) };
                    if ch > 1 {
                        r[i] = if u == 0.0 { get(k, 1) } else { hermite(get(k - 1, 1), get(k, 1), get(k + 1, 1), get(k + 2, 1), u) };
                    }
                    self.pos += step;
                    if self.looping && self.pos >= frames as f64 {
                        self.pos %= frames as f64;
                    }
                }
            }
            _ => {}
        }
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
    if fc >= 19_000.0 { 1.0 } else { lp_a(fc.max(20.0), sr) }
}

/// A head between the ears (Brown and Duda's sphere): the ear turned away hears a sound up to 0.7 ms
/// later and loses the highs the head is in the way of; the ear turned to it gains some.
struct Head {
    line: [f32; 64],
    i: usize,
    /// per ear: delay (samples), shelf gain at high frequencies, filter state
    delay: [f32; 2],
    alpha: [f32; 2],
    z: [f32; 2],
    fresh: bool,
}

impl Head {
    const RADIUS: f32 = 0.0875;
    fn new() -> Self {
        Head { line: [0.0; 64], i: 0, delay: [0.0; 2], alpha: [1.0; 2], z: [0.0; 2], fresh: true }
    }
    /// (delay in seconds, high-frequency gain) for an ear at `x` = cosine of the angle between the
    /// ear's axis and the source (-1 behind the head .. 1 straight into it).
    fn ear(x: f32) -> (f32, f32) {
        let th = x.clamp(-1.0, 1.0).acos();
        let c = Self::RADIUS / 343.0;
        let half = std::f32::consts::FRAC_PI_2;
        let d = if th < half { c * (1.0 - th.cos()) } else { c * (1.0 + th - half) };
        // the far ear is dullest at 150 degrees and a little brighter right behind
        (d, 1.05 + 0.95 * (th * 1.2).cos())
    }
    fn run(&mut self, x: &[f32], pan: f32, l: &mut [f32], r: &mut [f32], sr: f32) {
        let n = x.len();
        let ears = [Self::ear(-pan), Self::ear(pan)];
        let want: [(f32, f32); 2] = std::array::from_fn(|c| ((ears[c].0 * sr).min(60.0), ears[c].1));
        if self.fresh {
            self.fresh = false;
            (self.delay, self.alpha) = ([want[0].0, want[1].0], [want[0].1, want[1].1]);
        }
        let k = 0.06f32; // about 20 ms: a head turn, not a jump
        let from = (self.delay, self.alpha);
        for c in 0..2 {
            self.delay[c] += (want[c].0 - self.delay[c]) * k;
            self.alpha[c] += (want[c].1 - self.alpha[c]) * k;
        }
        let beta = 2.0 * 343.0 / Self::RADIUS;
        let (k2, inv) = (2.0 * sr, 1.0 / (2.0 * sr + beta));
        let a1 = (beta - k2) * inv;
        let start = self.i;
        for c in 0..2 {
            let out: &mut [f32] = if c == 0 { &mut *l } else { &mut *r };
            let (d0, dd) = (from.0[c], (self.delay[c] - from.0[c]) / n as f32);
            let al = self.alpha[c];
            let (b0, b1) = ((al * k2 + beta) * inv, (beta - al * k2) * inv);
            let mut z = self.z[c];
            let mut i = start;
            for (j, o) in out.iter_mut().enumerate() {
                self.line[i] = x[j];
                let d = d0 + dd * j as f32;
                let k = d as usize;
                let u = d - k as f32;
                let a = self.line[(i + 64 - k) & 63];
                let b = self.line[(i + 63 - k) & 63];
                let s = a + (b - a) * u;
                let y = b0 * s + z;
                z = b1 * s - a1 * y;
                *o += y;
                i = (i + 1) & 63;
            }
            self.z[c] = z;
        }
        self.i = (start + n) & 63;
    }
}

/// The most source samples one piece can take (a rate of 4).
const SRC: usize = BLOCK * 4 + 8;

/// A sound being played. The engine builds it (`boxed`); the mixer renders it and hands it back.
pub struct Voice {
    pub id: u64,
    bus: usize,
    name: Name,
    dialogue: Option<DialogueTag>,
    sound: Gen,
    /// samples to wait before it starts (the time its sound is on its way)
    delay: u32,
    // fractional-rate reader: the last four source samples and where between the middle two we are
    frac: f32,
    hist: [[f32; 4]; 2],
    // placement now, and where it is going
    gain: f32,
    pan: f32,
    send: f32,
    rate: f32,
    lp_a: f32,
    to: Spatial,
    t_lp_a: f32,
    lp: [[f32; 2]; 2],
    head: Head,
    /// stopping: fades out, then ends (quietly when it was interrupted)
    fading: bool,
    fade: f32,
    fade_seconds: f32,
    silent_end: bool,
    /// how loud it has been lately: the quietest voice gives way when there are too many
    loud: f32,
    age: u32,
}

impl Voice {
    /// Build a voice, on any thread but the audio thread.
    pub fn boxed(play: Play, seed: u32, sr: f32) -> Box<Voice> {
        let lp_a = lp_coef(play.lowpass, sr);
        let rate = play.rate.clamp(0.25, 4.0);
        let sound = Gen::new(play.sound, play.pitch, play.looping, seed, sr);
        Box::new(Voice {
            id: play.id,
            bus: play.bus.min(NBUS - 1),
            name: Name::new(&play.name),
            dialogue: play.dialogue,
            sound,
            delay: (play.delay.clamp(0.0, 120.0) * sr) as u32,
            frac: 0.0,
            hist: [[0.0; 4]; 2],
            gain: play.gain,
            pan: play.pan,
            send: play.send,
            rate,
            lp_a,
            to: Spatial { gain: play.gain, pan: play.pan, rate, lowpass: play.lowpass, send: play.send },
            t_lp_a: lp_a,
            lp: [[0.0; 2]; 2],
            head: Head::new(),
            fading: false,
            fade: 1.0,
            fade_seconds: 0.04,
            silent_end: false,
            loud: play.gain,
            age: 0,
        })
    }

    fn update(&mut self, s: Spatial, sr: f32) {
        self.to = Spatial { rate: s.rate.clamp(0.25, 4.0), send: s.send.clamp(0.0, 1.0), ..s };
        self.t_lp_a = lp_coef(s.lowpass, sr);
        if self.delay > 0 {
            // still on its way: it arrives where things are by then
            (self.gain, self.pan, self.send, self.rate, self.lp_a) = (s.gain, s.pan, self.to.send, self.to.rate, self.t_lp_a);
            self.loud = s.gain;
        }
    }

    fn stop(&mut self, seconds: f32) {
        self.fading = true;
        self.fade_seconds = self.fade_seconds.min(seconds);
        if self.delay > 0 {
            self.fade = 0.0;
        }
    }

    /// Add the next `l.len()` (at most `BLOCK`) samples: left, right and the reverb send.
    fn render(&mut self, l: &mut [f32], r: &mut [f32], send: &mut [f32], sr: f32, headphones: bool) {
        let mut from = 0;
        if self.delay > 0 {
            let d = (self.delay as usize).min(l.len());
            self.delay -= d as u32;
            from = d;
            if from == l.len() {
                return;
            }
        }
        let (l, r, send) = (&mut l[from..], &mut r[from..], &mut send[from..]);
        let n = l.len();
        self.age = self.age.saturating_add(n as u32);
        let tau = |s: f32| 1.0 - (-(n as f32) / (s * sr)).exp();
        let (kg, kr) = (tau(0.02), tau(0.06));
        let rate1 = self.rate + (self.to.rate - self.rate) * kr;
        let rate = (self.rate + rate1) * 0.5;
        self.rate = rate1;
        // read the source at a fractional rate
        let stereo = self.sound.stereo();
        let ears = if stereo { 2 } else { 1 };
        let end = self.frac + rate * n as f32;
        let need = end as usize;
        let mut src = [[0.0f32; SRC]; 2];
        {
            let (a, b) = src.split_at_mut(1);
            let (a, b) = (&mut a[0], &mut b[0]);
            a[..4].copy_from_slice(&self.hist[0]);
            b[..4].copy_from_slice(&self.hist[1]);
            let mut at = 4;
            while at < 4 + need {
                let m = (4 + need - at).min(BLOCK);
                self.sound.fill(&mut a[at..at + m], &mut b[at..at + m], sr);
                at += m;
            }
        }
        let mut x = [[0.0f32; BLOCK]; 2];
        for c in 0..ears {
            let s = &src[c];
            if rate == 1.0 && self.frac == 0.0 {
                x[c][..n].copy_from_slice(&s[1..1 + n]);
            } else {
                for (i, o) in x[c][..n].iter_mut().enumerate() {
                    let p = self.frac + rate * i as f32;
                    let k = p as usize;
                    *o = hermite(s[k], s[k + 1], s[k + 2], s[k + 3], p - k as f32);
                }
            }
            self.hist[c].copy_from_slice(&s[need..need + 4]);
        }
        self.frac = end - need as f32;
        // occlusion and air
        let a0 = self.lp_a;
        self.lp_a += (self.t_lp_a - self.lp_a) * kg;
        if self.t_lp_a - self.lp_a < 1e-3 && self.t_lp_a >= 1.0 {
            self.lp_a = 1.0;
        }
        for c in 0..ears {
            let z = &mut self.lp[c];
            if a0 < 1.0 || self.lp_a < 1.0 {
                let da = (self.lp_a - a0) / n as f32;
                let mut a = a0;
                for o in x[c][..n].iter_mut() {
                    a += da;
                    z[0] += a * (*o - z[0]);
                    z[1] += a * (z[0] - z[1]);
                    *o = z[1];
                }
            } else {
                *z = [x[c][n - 1]; 2];
            }
        }
        // level, with the fade of a stopped voice
        let g0 = self.gain;
        self.gain += (self.to.gain - self.gain) * kg;
        let (f0, f1) = if self.fading {
            let f = self.fade;
            self.fade -= n as f32 / (self.fade_seconds * sr);
            (f.max(0.0), self.fade.max(0.0))
        } else {
            (1.0, 1.0)
        };
        let (ga, gb) = (g0 * f0, self.gain * f1);
        let step = (gb - ga) / n as f32;
        let mut peak = 0.0f32;
        for c in 0..ears {
            for (i, o) in x[c][..n].iter_mut().enumerate() {
                *o *= ga + step * i as f32;
                peak = peak.max(o.abs());
            }
        }
        self.loud = peak.max(self.loud * (1.0 - n as f32 / (0.15 * sr)));
        let p0 = self.pan;
        self.pan += (self.to.pan - self.pan) * kg;
        let s0 = self.send;
        self.send += (self.to.send - self.send) * kg;
        if self.send > 0.0 || s0 > 0.0 {
            for i in 0..n {
                let m = if stereo { (x[0][i] + x[1][i]) * 0.5 } else { x[0][i] };
                send[i] += m * (s0 + (self.send - s0) * i as f32 / n as f32);
            }
        }
        if headphones && !stereo && self.bus != BUS_UI {
            self.head.run(&x[0][..n], self.pan, l, r, sr);
            return;
        }
        let ((l0, r0), (l1, r1)) = (pan_gains(1.0, p0), pan_gains(1.0, self.pan));
        let (dl, dr) = ((l1 - l0) / n as f32, (r1 - r0) / n as f32);
        let (a, b) = (&x[0], if stereo { &x[1] } else { &x[0] });
        for i in 0..n {
            l[i] += a[i] * (l0 + dl * i as f32);
            r[i] += b[i] * (r0 + dr * i as f32);
        }
    }

    fn done(&self) -> bool {
        self.sound.done() || (self.fading && self.fade <= 0.0)
    }
}

// ------------------------------------------------------------------ the limiter

/// Keeps the mix under `CEILING` without the crunch of clipping: it hears each peak 3 ms before it lets
/// it out, has turned down by then, and comes back over a fifth of a second.
struct Limiter {
    line: Vec<[f32; 2]>,
    held: Vec<f32>,
    sum: f64,
    i: usize,
    gain: f32,
    hold: usize,
    release: f32,
}

impl Limiter {
    fn new(sr: f32) -> Self {
        let n = (sr * 0.003) as usize + 1;
        Limiter { line: vec![[0.0; 2]; n], held: vec![1.0; n], sum: n as f64, i: 0, gain: 1.0, hold: 0, release: glide(0.2, sr) }
    }
    #[inline]
    fn run(&mut self, x: [f32; 2]) -> [f32; 2] {
        let n = self.line.len();
        let peak = x[0].abs().max(x[1].abs());
        let want = if peak > CEILING { CEILING / peak } else { 1.0 };
        if want <= self.gain {
            self.gain = want;
            self.hold = n;
        } else if self.hold > 0 {
            self.hold -= 1;
        } else {
            self.gain += (want - self.gain) * self.release;
        }
        // the average of the last n gains reaches a peak's gain just as the peak comes out
        self.sum += (self.gain - self.held[self.i]) as f64;
        self.held[self.i] = self.gain;
        let y = std::mem::replace(&mut self.line[self.i], x);
        self.i += 1;
        if self.i == n {
            self.i = 0;
            self.sum = self.held.iter().map(|g| *g as f64).sum(); // no drift
        }
        let g = (self.sum / n as f64) as f32;
        [(y[0] * g).clamp(-1.0, 1.0), (y[1] * g).clamp(-1.0, 1.0)]
    }
}

/// Tiny numbers at the end of a filter's tail are slow to work with: treat them as zero while mixing.
struct NoDenormals {
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    old: u64,
}
impl NoDenormals {
    #[allow(unsafe_code)]
    fn new() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            let mut old = 0u32;
            // SAFETY: reads and writes this thread's floating point control word (MXCSR); only the
            // flush-to-zero and denormals-are-zero bits change, and `drop` puts it back.
            unsafe {
                std::arch::asm!("stmxcsr [{}]", in(reg) &mut old, options(nostack));
                let new = old | 0x8040;
                std::arch::asm!("ldmxcsr [{}]", in(reg) &new, options(nostack));
            }
            NoDenormals { old: old as u64 }
        }
        #[cfg(target_arch = "aarch64")]
        {
            let mut old = 0u64;
            // SAFETY: as above, with FPCR's flush-to-zero bit.
            unsafe {
                std::arch::asm!("mrs {}, fpcr", out(reg) old, options(nomem, nostack));
                std::arch::asm!("msr fpcr, {}", in(reg) old | (1 << 24), options(nomem, nostack));
            }
            NoDenormals { old }
        }
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        NoDenormals {}
    }
}
impl Drop for NoDenormals {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: puts back the word `new` read.
        unsafe {
            let old = self.old as u32;
            std::arch::asm!("ldmxcsr [{}]", in(reg) &old, options(nostack));
        }
        #[cfg(target_arch = "aarch64")]
        // SAFETY: puts back the word `new` read.
        unsafe {
            std::arch::asm!("msr fpcr, {}", in(reg) self.old, options(nomem, nostack));
        }
    }
}

// ------------------------------------------------------------------ mixer

pub struct Mixer {
    pub sr: f32,
    target: AmbParams,
    pub nature: Nature,
    voices: Vec<Box<Voice>>,
    seed: u32,
    /// 0 above water .. 1 under it (glides), and its low-pass
    deep: f32,
    muffle: [Lp1; 2],
    meters: Arc<Meters>,
    capture: Option<(Vec<f32>, usize)>,
    pub captured: Option<Vec<f32>>,
    blocks: u32,
    pub mix: MixParams,
    pub headphones: bool,
    bus_gain: [f32; NBUS],
    /// mute/solo gain per bus now (glides, no clicks)
    ms_gain: [f32; NBUS],
    /// gain of each bus at the end of the last piece
    last_gain: [f32; NBUS],
    bus_lp: [[f32; 2]; NBUS],
    /// ducking: how much each bus's key is "on" now, and the gain it leaves each bus
    key: [f32; NBUS],
    duck_db: [f32; NBUS],
    pub reverb: Reverb,
    pub music: Music,
    limiter: Limiter,
    events: Option<Sender<Event>>,
    trash: Option<Sender<Box<Voice>>>,
    pub dialogue_max: usize,
    queue: Vec<Box<Voice>>,
}

impl Mixer {
    pub fn new(sr: f32, meters: Arc<Meters>) -> Self {
        if let Ok(mut l) = meters.playing.lock() {
            l.reserve(MAX_VOICES + MAX_LEAVING + 16);
        }
        Mixer {
            sr,
            target: AmbParams::default(),
            nature: Nature::new(sr),
            voices: Vec::with_capacity(MAX_VOICES + MAX_LEAVING + 8),
            seed: 0x2545_f491,
            deep: 0.0,
            muffle: Default::default(),
            meters,
            capture: None,
            captured: None,
            blocks: 0,
            mix: MixParams::default(),
            headphones: false,
            bus_gain: [0.0; NBUS],
            ms_gain: [1.0; NBUS],
            last_gain: [0.0; NBUS],
            bus_lp: [[0.0; 2]; NBUS],
            key: [0.0; NBUS],
            duck_db: [0.0; NBUS],
            reverb: Reverb::new(sr),
            music: Music::new(sr),
            limiter: Limiter::new(sr),
            events: None,
            trash: None,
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

    /// Where finished voices go to be dropped (a bounded channel; full, they are dropped here).
    pub fn set_trash(&mut self, tx: Sender<Box<Voice>>) {
        self.trash = Some(tx);
    }

    fn emit(&self, e: Event) {
        if let Some(tx) = &self.events {
            let _ = tx.try_send(e);
        }
    }

    fn retire(&self, v: Box<Voice>) {
        if let Some(tx) = &self.trash {
            let _ = tx.try_send(v);
        }
    }

    pub fn command(&mut self, c: Cmd) {
        match c {
            Cmd::Params(p) => self.target = p,
            Cmd::Play(p) => {
                let seed = self.next_seed();
                self.start(Voice::boxed(p, seed, self.sr));
            }
            Cmd::Start(v) => self.start(v),
            Cmd::StopAll => {
                for i in 0..self.voices.len() {
                    let v = &mut self.voices[i];
                    v.stop(0.012);
                    let id = if v.silent_end { 0 } else { v.id };
                    v.silent_end = true;
                    if id != 0 {
                        self.emit(Event::Ended(id));
                    }
                }
                while let Some(q) = self.queue.pop() {
                    self.emit(Event::Dropped(q.id));
                    self.retire(q);
                }
            }
            Cmd::Capture(buf, frames) => self.capture = Some((buf, frames)),
            Cmd::Update(id, s) => {
                let sr = self.sr;
                if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
                    v.update(s, sr);
                }
            }
            Cmd::Stop(id) => {
                if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
                    v.stop(0.04);
                }
                if let Some(i) = self.queue.iter().position(|q| q.id == id) {
                    let q = self.queue.remove(i);
                    self.retire(q);
                    self.emit(Event::Dropped(id));
                }
            }
            Cmd::Engine { id, rpm, load, shift } => {
                if let Some(e) = self.voices.iter_mut().find(|v| v.id == id).and_then(|v| v.sound.engine.as_mut()) {
                    e.set(rpm, load, shift);
                }
            }
            Cmd::Road(id, r) => {
                if let Some(e) = self.voices.iter_mut().find(|v| v.id == id).and_then(|v| v.sound.engine.as_mut()) {
                    e.set_road(r);
                }
            }
            Cmd::Headphones(on) => self.headphones = on,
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

    fn start(&mut self, v: Box<Voice>) {
        if v.dialogue.is_some() { self.admit_dialogue(v) } else { self.start_voice(v) }
    }

    /// Make room when every voice is taken: the one you would miss least fades out in 5 ms.
    fn make_room(&mut self, new: &Voice) -> bool {
        let busy = self.voices.iter().filter(|v| !v.fading).count();
        if busy < MAX_VOICES {
            return true;
        }
        let worth = |v: &Voice| v.loud.max(if v.age < 2400 { v.gain * 0.5 } else { 0.0 }) + if v.sound.looping { 0.05 } else { 0.0 } + if v.bus == BUS_UI { 1.0 } else { 0.0 };
        let quietest = self.voices.iter().enumerate().filter(|(_, v)| !v.fading && v.dialogue.is_none()).min_by(|a, b| worth(a.1).total_cmp(&worth(b.1))).map(|(i, _)| i);
        let Some(i) = quietest else { return false };
        if new.dialogue.is_none() && worth(&self.voices[i]) > worth(new).max(new.gain) {
            return false;
        }
        if self.voices.len() >= MAX_VOICES + MAX_LEAVING {
            // too many are leaving already: the one furthest gone goes now
            if let Some(j) = self.voices.iter().enumerate().filter(|(_, v)| v.fading).min_by(|a, b| a.1.fade.total_cmp(&b.1.fade)).map(|(j, _)| j) {
                let gone = self.voices.remove(j);
                if gone.id != 0 && !gone.silent_end {
                    self.emit(Event::Ended(gone.id));
                }
                self.retire(gone);
                return self.make_room(new);
            }
        }
        self.voices[i].stop(0.005);
        true
    }

    fn start_voice(&mut self, v: Box<Voice>) {
        let (id, dialogue) = (v.id, v.dialogue.is_some());
        if !self.make_room(&v) {
            self.emit(if dialogue { Event::Dropped(id) } else { Event::Ended(id) });
            self.retire(v);
            return;
        }
        self.voices.push(v);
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

    fn admit_dialogue(&mut self, p: Box<Voice>) {
        let Some(tag) = p.dialogue.as_ref() else { return };
        let Some(b) = self.blocker(tag) else {
            self.start_voice(p);
            return;
        };
        let theirs = self.voices[b].dialogue.as_ref().map(|d| d.priority).unwrap_or(0);
        let same_speaker = !tag.speaker.is_empty() && self.voices[b].dialogue.as_ref().is_some_and(|d| d.speaker == tag.speaker);
        let outranks = tag.priority > theirs || (same_speaker && tag.priority == theirs && tag.policy == Policy::Interrupt);
        if outranks && tag.policy != Policy::Queue {
            let v = &mut self.voices[b];
            v.stop(0.04);
            v.silent_end = true;
            let id = v.id;
            self.emit(Event::Interrupted(id));
            self.start_voice(p);
        } else if tag.policy == Policy::Drop {
            self.emit(Event::Dropped(p.id));
            self.retire(p);
        } else {
            if self.queue.len() >= MAX_DIALOGUE_QUEUE {
                // the queue is full: the lowest priority waiting line goes (maybe this one)
                let (i, low) = self.queue.iter().enumerate().map(|(i, q)| (i, q.dialogue.as_ref().map(|d| d.priority).unwrap_or(0))).min_by_key(|x| x.1).unwrap_or((0, 0));
                if low >= tag.priority {
                    self.emit(Event::Dropped(p.id));
                    self.retire(p);
                    return;
                }
                let q = self.queue.remove(i);
                self.emit(Event::Dropped(q.id));
                self.retire(q);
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
                let Some(tag) = q.dialogue.as_ref() else { continue };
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
        let _fast = NoDenormals::new();
        let t0 = std::time::Instant::now();
        let ch = channels.max(1);
        let frames = out.len() / ch;
        let mut peak = [0.0f32; 8];
        let mut sq = [0.0f32; 8];
        let mut deepest = 1.0f32;
        for piece in out[..frames * ch].chunks_mut(BLOCK * ch) {
            self.piece(piece, ch, &mut peak, &mut sq);
            deepest = deepest.min(self.limiter.gain);
        }
        let m = &self.meters;
        if frames > 0 {
            for i in 0..8 {
                store(&m.peak[i], peak[i]);
                store(&m.rms[i], (sq[i] / frames as f32).sqrt());
            }
            let load_now = t0.elapsed().as_secs_f32() / (frames as f32 / self.sr);
            store(&m.cpu, load(&m.cpu) * 0.95 + load_now * 0.05);
        }
        store(&m.limit_db, -20.0 * deepest.log10());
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
        m.voices.store(self.voices.len() as u32 + self.nature.singing, Ordering::Relaxed);
        m.dialogue_active.store(self.voices.iter().filter(|v| v.dialogue.is_some() && !v.fading).count() as u32, Ordering::Relaxed);
        m.dialogue_queued.store(self.queue.len() as u32, Ordering::Relaxed);
        self.blocks = self.blocks.wrapping_add(1);
        m.blocks.store(self.blocks, Ordering::Relaxed);
        if self.blocks.is_multiple_of(8)
            && let Ok(mut l) = m.playing.try_lock()
        {
            l.clear();
            // (within the capacity reserved in `new`)
            l.extend(self.voices.iter().filter(|v| v.delay == 0).map(|v| v.name));
            l.extend((0..self.nature.singing.min(15)).map(|_| Name::new("bird")));
        }
    }

    /// At most `BLOCK` frames.
    fn piece(&mut self, out: &mut [f32], ch: usize, peak: &mut [f32; 8], sq: &mut [f32; 8]) {
        let sr = self.sr;
        let n = out.len() / ch;
        let dt = n as f32 / sr;
        let ease = |seconds: f32| 1.0 - (-dt / seconds.max(1e-4)).exp();
        let mut bus = [[[0.0f32; BLOCK]; 2]; NBUS];
        let mut send = [[0.0f32; BLOCK]; NBUS];
        // the ambience, the voices and the music, each on its bus
        {
            let [l, r] = &mut bus[BUS_AMBIENCE];
            self.nature.render(&self.target, &mut l[..n], &mut r[..n], &mut send[BUS_AMBIENCE][..n], sr);
        }
        let mut keyed = [false; NBUS];
        for v in self.voices.iter_mut() {
            keyed[v.bus] |= !v.fading && v.delay == 0;
            let [l, r] = &mut bus[v.bus];
            v.render(&mut l[..n], &mut r[..n], &mut send[v.bus][..n], sr, self.headphones);
        }
        for i in 0..n {
            let (l, r) = self.music.next();
            bus[BUS_MUSIC][0][i] += l;
            bus[BUS_MUSIC][1][i] += r;
            send[BUS_MUSIC][i] += (l + r) * 0.06;
        }
        // sidechain ducking, mute and solo, bus volumes
        let (att, rel) = (ease(self.mix.attack.max(0.005)), ease(self.mix.release.max(0.005)));
        for b in 0..NBUS {
            let want = keyed[b] as i32 as f32;
            self.key[b] += (want - self.key[b]) * if want > self.key[b] { att } else { rel };
        }
        let any_solo = self.mix.solo.iter().any(|s| *s);
        self.reverb.update(n);
        let mut mix = [[0.0f32; BLOCK]; 2];
        let mut rv = [0.0f32; BLOCK];
        for b in 0..NBUS {
            self.duck_db[b] = (0..NBUS).map(|s| self.mix.duck[s][b] * self.key[s]).sum();
            let on = if self.mix.mute[b] || (any_solo && !self.mix.solo[b]) { 0.0 } else { 1.0 };
            self.ms_gain[b] += (on - self.ms_gain[b]) * ease(0.01);
            if self.ms_gain[b] < 1e-5 {
                self.ms_gain[b] = 0.0;
            }
            self.bus_gain[b] += (self.target.bus_gain[b] - self.bus_gain[b]) * ease(0.1);
            let duck = if self.duck_db[b] > 0.01 { (-self.duck_db[b] * 0.115_129_25).exp() } else { 1.0 };
            let g0 = self.last_gain[b];
            let g1 = self.bus_gain[b] * self.ms_gain[b] * duck;
            self.last_gain[b] = g1;
            if g0 == 0.0 && g1 == 0.0 {
                continue;
            }
            let a = lp_coef(self.mix.lowpass[b], sr);
            let step = (g1 - g0) / n as f32;
            for c in 0..2 {
                let x = &mut bus[b][c];
                if a < 1.0 {
                    let z = &mut self.bus_lp[b][c];
                    for s in x[..n].iter_mut() {
                        *z += a * (*s - *z);
                        *s = *z;
                    }
                }
                let (mut p, mut e) = (0.0f32, 0.0f32);
                for i in 0..n {
                    let s = x[i] * (g0 + step * i as f32);
                    mix[c][i] += s;
                    p = p.max(s.abs());
                    e += s * s;
                }
                peak[b] = peak[b].max(p);
                sq[b] += e * 0.5;
            }
            for i in 0..n {
                rv[i] += send[b][i] * (g0 + step * i as f32);
            }
        }
        // under water only the low end gets through
        self.deep += (self.nature.cur.underwater as i32 as f32 - self.deep) * ease(0.05);
        let muffled = self.deep > 1e-3;
        if muffled {
            for m in self.muffle.iter_mut() {
                m.set(20_000.0 * (350.0f32 / 20_000.0).powf(self.deep), sr);
            }
        }
        for i in 0..n {
            let (rl, rr) = self.reverb.process(rv[i], rv[i]);
            peak[METER_REVERB] = peak[METER_REVERB].max(rl.abs().max(rr.abs()));
            sq[METER_REVERB] += (rl * rl + rr * rr) * 0.5;
            let mut x = [mix[0][i] + rl, mix[1][i] + rr];
            if muffled {
                let k = 1.0 + 0.4 * self.deep;
                x = [self.muffle[0].lp(x[0]) * k, self.muffle[1].lp(x[1]) * k];
            }
            let y = self.limiter.run(x);
            for c in 0..2 {
                peak[METER_MASTER] = peak[METER_MASTER].max(y[c].abs());
                sq[METER_MASTER] += y[c] * y[c] * 0.5;
            }
            let o = &mut out[i * ch..(i + 1) * ch];
            if ch == 1 {
                o[0] = (y[0] + y[1]) * 0.5;
            } else {
                for (k, s) in o.iter_mut().enumerate() {
                    *s = y[k % 2];
                }
            }
            if let Some((buf, want)) = self.capture.as_mut() {
                buf.push(y[0]);
                buf.push(y[1]);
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
                self.retire(v);
            } else {
                i += 1;
            }
        }
        if dialogue_ended || !self.queue.is_empty() {
            self.pump_queue();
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
            Fx::Thud(80.0).into(),
            Fx::Chop.into(),
            Fx::Creak.into(),
            Fx::Crash.into(),
            Fx::Splash(0.6).into(),
            Fx::Gunshot(crate::audio_fx::Gun::Rifle).into(),
            Sound::Fx { fx: Fx::Horn, seconds: 0.5 },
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
            let out = render(&mut m, 4.5);
            let r = rms(&out);
            assert!(r > 1e-4 && out.iter().all(|x| x.is_finite() && x.abs() <= 1.0), "{s:?}: rms {r}");
            assert!(m.voices.is_empty(), "{s:?} did not end");
        }
    }

    #[test]
    fn pan_moves_sound_to_one_side() {
        let mut m = mixer();
        m.command(Cmd::Params(unity()));
        m.command(Cmd::Play(Play::new(Fx::Chop.into(), 1.0, 1.0, BUS_EFFECTS, "t")));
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
        m.command(Cmd::Capture(Vec::with_capacity(9600), 4800));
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
            let mut r = crate::audio_prim::Rng::new(77);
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
            let mut p = Play::new(Fx::Chop.into(), 1.0, 0.0, BUS_EFFECTS, "chop");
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
            let mut r = crate::audio_prim::Rng::new(3);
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
        let mut times = Vec::with_capacity(blocks);
        for b in 0..blocks {
            let t0 = std::time::Instant::now();
            // every 20 ms block the engine moves every voice (as audio.rs does each frame)
            for i in 0..64u64 {
                let a = (b as f32 * 0.05 + i as f32).sin();
                m.command(Cmd::Update(100 + i, Spatial { gain: 0.05, pan: a, rate: 1.0 + 0.1 * a, lowpass: 3000.0 + 2000.0 * a, send: 0.4 }));
            }
            m.command(Cmd::Engine { id: 10, rpm: 2000.0 + b as f32 * 20.0, load: 0.8, shift: false });
            m.render(&mut buf, 2);
            times.push(t0.elapsed().as_secs_f64());
        }
        // (by the typical block: the other tests take the core away in the middle of some)
        times.sort_by(f64::total_cmp);
        let took = times[blocks / 2] * blocks as f64;
        assert_eq!(m.voices.len(), 66);
        assert!(buf.iter().all(|x| x.is_finite()));
        println!("busy mix: {secs} s of audio (64 voices + 2 engines + reverb + music + ambience) rendered in {:.1} ms ({:.1}% of real time)", took * 1000.0, took / secs * 100.0);
        // must keep up with real time
        if !cfg!(debug_assertions) {
            assert!(took < secs, "took {took} s");
        }
    }
}
