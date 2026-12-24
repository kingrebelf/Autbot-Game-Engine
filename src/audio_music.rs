//! Adaptive music: a small procedural score in layers (pad, bass, percussion,
//! arpeggio) that come in as the intensity rises, in a state (explore, tension,
//! combat, chase, stealth, victory, calm, mission_fail) that sets the key's mode,
//! the chord progression, the tempo and the grooves. State, tempo and key
//! changes wait for the next bar line; intensity fades the layers smoothly;
//! stingers land on the next beat. Any layer can be a looping .wav stem instead.
//!
//! Runs on the audio thread: no allocation after `Music::new`.

#![allow(clippy::needless_range_loop)] // per-layer and per-channel DSP reads clearest with indices

use crate::audio_prim::{blep, lp_a, saw, sin1, Bq};
use std::sync::Arc;

pub const STATES: &[&str] = &["explore", "tension", "combat", "chase", "stealth", "victory", "calm", "mission_fail"];
pub const LAYERS: &[&str] = &["pad", "bass", "percussion", "arp"];
pub const STINGERS: &[&str] = &["hit", "success", "fail", "discover", "danger"];
pub const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

const MAJOR: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
const MINOR: [i32; 7] = [0, 2, 3, 5, 7, 8, 10];

/// How a state plays.
#[derive(Clone, Copy)]
pub struct StateDef {
    pub minor: bool,
    pub bpm: f32,
    /// one chord per bar: scale degrees (0 = tonic)
    pub progression: [usize; 4],
    /// per-layer level (pad, bass, percussion, arp)
    pub layers: [f32; 4],
    /// 16-step patterns (bit i = step i)
    pub kick: u16,
    pub snare: u16,
    pub hat: u16,
    pub bass: u16,
    /// arpeggio note every this many 16ths
    pub arp_every: u32,
    /// filter brightness 0..1
    pub bright: f32,
}

pub fn state_def(i: usize) -> StateDef {
    const FOUR: u16 = 0b0001_0001_0001_0001;
    const BACK: u16 = 0b0001_0000_0001_0000;
    const EIGHTHS: u16 = 0b0101_0101_0101_0101;
    const SIXTEENTHS: u16 = 0xffff;
    match i {
        // explore: I V vi IV in major, relaxed
        0 => StateDef { minor: false, bpm: 96.0, progression: [0, 4, 5, 3], layers: [0.8, 0.8, 0.6, 0.6], kick: 0b0000_0001_0000_0001, snare: BACK, hat: EIGHTHS, bass: 0b0001_0100_0001_0001, arp_every: 2, bright: 0.6 },
        // tension: i VI III VII, slower, darker, pulsing
        1 => StateDef { minor: true, bpm: 84.0, progression: [0, 5, 2, 6], layers: [1.0, 0.9, 0.5, 0.7], kick: 0b0000_0000_0000_0001, snare: 0, hat: FOUR << 2, bass: EIGHTHS, arp_every: 4, bright: 0.35 },
        // combat: i VI VII i, driving
        2 => StateDef { minor: true, bpm: 140.0, progression: [0, 5, 6, 0], layers: [0.8, 1.0, 1.0, 0.8], kick: 0b0010_0101_0010_0101 | FOUR, snare: BACK, hat: SIXTEENTHS, bass: SIXTEENTHS & 0b0111_0111_0111_0111, arp_every: 1, bright: 0.85 },
        // chase: i VII VI VII, fastest
        3 => StateDef { minor: true, bpm: 160.0, progression: [0, 6, 5, 6], layers: [0.7, 1.0, 1.0, 0.9], kick: FOUR | 0b0100_0000_0100_0000, snare: BACK | 0b1000_0000_0000_0000, hat: SIXTEENTHS, bass: EIGHTHS | 0b0010_0010_0010_0010, arp_every: 1, bright: 0.9 },
        // stealth: i iv i v, sparse and low
        4 => StateDef { minor: true, bpm: 88.0, progression: [0, 3, 0, 4], layers: [0.9, 0.9, 0.35, 0.3], kick: 0b0000_0000_0000_0001, snare: 0, hat: 0b0100_0100_0100_0100, bass: 0b0000_1000_0000_0001, arp_every: 4, bright: 0.25 },
        // victory: I IV V I, bright fanfare
        5 => StateDef { minor: false, bpm: 120.0, progression: [0, 3, 4, 0], layers: [1.0, 0.9, 0.9, 1.0], kick: FOUR, snare: BACK, hat: EIGHTHS, bass: FOUR | 0b0100_0100_0100_0100, arp_every: 1, bright: 0.95 },
        // calm: I vi IV V, slow and soft
        6 => StateDef { minor: false, bpm: 70.0, progression: [0, 5, 3, 4], layers: [0.9, 0.6, 0.25, 0.5], kick: 0b0000_0000_0000_0001, snare: 0, hat: 0, bass: 0b0000_0001_0000_0001, arp_every: 4, bright: 0.4 },
        // mission_fail: i iv VI v, slow and falling
        _ => StateDef { minor: true, bpm: 66.0, progression: [0, 3, 5, 4], layers: [1.0, 0.8, 0.2, 0.3], kick: 0b0000_0000_0000_0001, snare: 0, hat: 0, bass: 0b0000_0001_0000_0001, arp_every: 4, bright: 0.3 },
    }
}

/// The pad's next four notes: the root low down, and the chord's tones each in the octave nearest to where
/// that voice is now, so that chords move by steps instead of leaping.
fn lead(now: [i32; 4], ch: [i32; 3], root: i32) -> [i32; 4] {
    if now[1] == 0 {
        return [ch[0] - 12, ch[0], ch[1], ch[2]];
    }
    let near = |from: i32, tone: i32| {
        let up = (tone - from).rem_euclid(12);
        let n = from + if up > 6 { up - 12 } else { up };
        // within an octave and a half of the tonic
        if n > root + 17 { n - 12 } else if n < root - 5 { n + 12 } else { n }
    };
    // which voice takes which tone: the assignment that moves least
    let orders = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
    let best = orders.into_iter().map(|o| std::array::from_fn::<i32, 3, _>(|k| near(now[k + 1], ch[o[k]]))).min_by_key(|v| (0..3).map(|k| (v[k] - now[k + 1]).abs()).sum::<i32>());
    let v = best.unwrap_or(ch);
    [ch[0] - 12, v[0], v[1], v[2]]
}

/// MIDI notes of the triad on scale degree `deg` of a key with tonic `root` (MIDI).
pub fn chord(root: i32, minor: bool, deg: usize) -> [i32; 3] {
    let sc = if minor { MINOR } else { MAJOR };
    let n = |k: usize| root + sc[k % 7] + 12 * (k / 7) as i32;
    [n(deg), n(deg + 2), n(deg + 4)]
}

pub fn parse_key(s: &str) -> Option<i32> {
    let t = s.trim();
    let mut c = t.chars();
    let base = match c.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let acc = match c.next() {
        Some('#') => 1,
        Some('b') => -1,
        _ => 0,
    };
    Some((base + acc + 12) % 12)
}

fn midi_hz(m: f32) -> f32 {
    440.0 * 2f32.powf((m - 69.0) / 12.0)
}

/// A .wav loop for one layer.
#[derive(Clone)]
pub struct Stem {
    pub data: Arc<Vec<f32>>,
    pub channels: usize,
    pub rate: f32,
}

#[derive(Clone, Copy, Default)]
struct Osc {
    phase: f32,
    freq: f32,
}

#[derive(Clone, Copy, Default)]
struct Hit {
    t: f32,
    on: bool,
    freq: f32,
    gain: f32,
    phase: f32,
}

pub struct Music {
    sr: f32,
    pub on: bool,
    gain: f32,
    pub volume: f32,
    pub state: usize,
    pending_state: Option<usize>,
    pub intensity: f32,
    intensity_now: f32,
    pub tempo: f32,
    pending_tempo: Option<f32>,
    /// tonic pitch class (0 = C)
    pub key: i32,
    pending_key: Option<i32>,
    /// position: samples since start, 16ths since start, fraction of the current 16th
    pub pos: u64,
    pub step: u64,
    step_pos: f64,
    /// sample at which the last state/tempo/key change took effect, and its bar number
    pub last_change_at: Option<u64>,
    pub bars_at_last_change: u64,
    pub layer_gain: [f32; 4],
    pub stems: [Option<Stem>; 4],
    stem_pos: u64,
    rng: u32,
    // voices
    pad: [[Osc; 2]; 4],
    pad_lp: [[f32; 2]; 2],
    /// the pad's notes now (MIDI): each voice moves to the nearest tone of the next chord
    pad_notes: [i32; 4],
    /// slow coefficients, worked out every 32 samples
    ctl: u32,
    a_pad: f32,
    a_bass: f32,
    a_arp: f32,
    bass: Osc,
    bass_vel: f32,
    arp_vel: f32,
    arp_pan: f32,
    open_hat: bool,
    snare_f: Bq,
    /// a stereo echo for the arpeggio, three 16ths long
    echo: Vec<[f32; 2]>,
    echo_i: usize,
    bass_env: f32,
    bass_lp: f32,
    arp: Osc,
    arp_env: f32,
    arp_lp: f32,
    arp_i: usize,
    kick: Hit,
    snare: Hit,
    hat: Hit,
    hat_hp: f32,
    stinger: [Hit; 4],
    stinger_queue: Option<usize>,
}

impl Music {
    pub fn new(sr: f32) -> Self {
        Music {
            sr,
            on: false,
            gain: 0.0,
            volume: 0.8,
            state: 0,
            pending_state: None,
            intensity: 0.3,
            intensity_now: 0.3,
            tempo: 0.0,
            pending_tempo: None,
            key: 9,
            pending_key: None,
            pos: 0,
            step: 0,
            step_pos: 0.0,
            last_change_at: None,
            bars_at_last_change: 0,
            layer_gain: [0.0; 4],
            stems: Default::default(),
            stem_pos: 0,
            rng: 0x5eed_1234,
            pad: Default::default(),
            pad_lp: Default::default(),
            pad_notes: [0; 4],
            ctl: 0,
            a_pad: 0.1,
            a_bass: 0.05,
            a_arp: 0.1,
            bass_vel: 1.0,
            arp_vel: 1.0,
            arp_pan: 0.0,
            open_hat: false,
            snare_f: Bq::bp(2100.0, 0.55, sr),
            echo: vec![[0.0; 2]; (sr * 1.2) as usize + 1],
            echo_i: 0,
            bass: Osc::default(),
            bass_env: 0.0,
            bass_lp: 0.0,
            arp: Osc::default(),
            arp_env: 0.0,
            arp_lp: 0.0,
            arp_i: 0,
            kick: Hit::default(),
            snare: Hit::default(),
            hat: Hit::default(),
            hat_hp: 0.0,
            stinger: Default::default(),
            stinger_queue: None,
        }
    }

    pub fn set_state(&mut self, s: usize) {
        if !self.on {
            // starting: take effect at once
            self.state = s.min(STATES.len() - 1);
            self.pending_state = None;
        } else if s != self.state {
            self.pending_state = Some(s.min(STATES.len() - 1));
        }
    }
    pub fn set_tempo(&mut self, bpm: f32) {
        self.pending_tempo = Some(if bpm <= 0.0 { 0.0 } else { bpm.clamp(40.0, 220.0) });
    }
    pub fn set_key(&mut self, pc: i32) {
        self.pending_key = Some(pc.rem_euclid(12));
    }
    pub fn stinger(&mut self, k: usize) {
        self.stinger_queue = Some(k.min(STINGERS.len() - 1));
    }
    pub fn pending(&self) -> bool {
        self.pending_state.is_some() || self.pending_tempo.is_some() || self.pending_key.is_some()
    }

    pub fn bpm(&self) -> f32 {
        if self.tempo > 0.0 { self.tempo } else { state_def(self.state).bpm }
    }

    /// Samples per 16th note at the current tempo.
    pub fn step_len(&self) -> f64 {
        self.sr as f64 * 60.0 / self.bpm() as f64 / 4.0
    }

    pub fn bar(&self) -> u64 {
        self.step / 16
    }
    pub fn beat(&self) -> u64 {
        (self.step / 4) % 4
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

    fn root(&self) -> i32 {
        48 + self.key
    }

    /// A new 16th starts: apply bar-line changes, trigger notes.
    fn on_step(&mut self) {
        let s = (self.step % 16) as u32;
        if s == 0 && self.pending() {
            if let Some(st) = self.pending_state.take() {
                self.state = st;
                self.stem_pos = 0;
            }
            if let Some(t) = self.pending_tempo.take() {
                self.tempo = t;
            }
            if let Some(k) = self.pending_key.take() {
                self.key = k;
            }
            self.last_change_at = Some(self.pos);
            self.bars_at_last_change = self.bar();
        }
        let d = state_def(self.state);
        let bar = (self.bar() % 4) as usize;
        let ch = chord(self.root(), d.minor, d.progression[bar]);
        if s == 0 {
            // pad: the root an octave down, and the chord in whichever inversion lies nearest
            self.pad_notes = lead(self.pad_notes, ch, self.root());
            for (k, n) in self.pad_notes.iter().enumerate() {
                let f = midi_hz(*n as f32);
                let wide = 0.0022 + 0.0012 * (k as f32);
                self.pad[k][0].freq = f * (1.0 + wide);
                self.pad[k][1].freq = f * (1.0 - wide);
            }
        }
        // no two notes are played alike; strong beats are stronger
        let human = 0.88 + 0.12 * self.noise();
        let accent = human * if s.is_multiple_of(4) { 1.0 } else if s.is_multiple_of(2) { 0.8 } else { 0.64 };
        // the last beat of every fourth bar leads into the next phrase
        let fill = bar == 3 && s >= 12 && self.intensity_now > 0.55 && d.snare != 0;
        let bit = |m: u16| m & (1 << s) != 0;
        if bit(d.bass) {
            // the root, now and then its fifth, and a step towards the next chord at the end of the bar
            let next = chord(self.root(), d.minor, d.progression[(bar + 1) % 4])[0];
            let n = if s >= 14 && next != ch[0] { ch[0] + (next - ch[0]).signum() * 2 } else if s % 8 == 6 { ch[2] } else { ch[0] };
            // (the passing note stays in the key)
            let sc = if d.minor { MINOR } else { MAJOR };
            let n = if sc.contains(&(n - self.root()).rem_euclid(12)) { n } else { n - 1 };
            self.bass.freq = midi_hz((n - 24) as f32);
            self.bass_env = 1.0;
            self.bass_vel = accent.max(0.7);
        }
        if s.is_multiple_of(d.arp_every.max(1)) {
            // up, up and down, or broken, by the phrase; with a rest here and there
            const SHAPES: [[usize; 8]; 3] = [[0, 1, 2, 3, 4, 5, 4, 3], [0, 2, 1, 3, 2, 4, 3, 5], [5, 3, 4, 2, 3, 1, 2, 0]];
            let tones = [ch[0], ch[1], ch[2], ch[0] + 12, ch[1] + 12, ch[2] + 12];
            let shape = SHAPES[(self.bar() / 4 % 3) as usize];
            let n = tones[shape[self.arp_i % 8]] + 12;
            self.arp_i = self.arp_i.wrapping_add(1);
            if self.noise() < 0.8 {
                self.arp.freq = midi_hz(n as f32);
                self.arp_env = 1.0;
                self.arp_vel = accent;
                self.arp_pan = self.noise() * 0.5;
            }
        }
        if bit(d.kick) {
            self.kick = Hit { t: 0.0, on: true, freq: 0.0, gain: 0.85 + 0.15 * accent, phase: 0.0 };
        }
        if bit(d.snare) || fill {
            let gain = if fill && !bit(d.snare) { 0.35 + 0.15 * (s - 12) as f32 } else { human };
            self.snare = Hit { t: 0.0, on: true, freq: 190.0, gain, phase: 0.0 };
        }
        if bit(d.hat) {
            self.hat = Hit { t: 0.0, on: true, freq: 0.0, gain: accent, phase: 0.0 };
            self.open_hat = s == 14 && bar % 2 == 1;
        }
        if s.is_multiple_of(4)
            && let Some(k) = self.stinger_queue.take()
        {
            self.fire_stinger(k);
        }
    }

    fn fire_stinger(&mut self, k: usize) {
        let r = self.root() + 12;
        let notes: [i32; 4] = match k {
            0 => [r, r + 1, r + 6, r + 12],             // hit: a stab
            1 => [r, r + 4, r + 7, r + 12],             // success: major rising
            2 => [r + 12, r + 8, r + 3, r - 1],         // fail: falling
            3 => [r + 7, r + 14, r + 17, r + 21],       // discover: suspended shimmer
            _ => [r - 12, r - 6, r - 12 + 1, r - 6 + 1], // danger: low tritones
        };
        for (i, n) in notes.iter().enumerate() {
            self.stinger[i] = Hit { t: -(i as f32) * if k == 0 || k == 4 { 0.0 } else { 0.09 }, on: true, freq: midi_hz(*n as f32), gain: 1.0, phase: 0.0 };
        }
    }

    pub fn next(&mut self) -> (f32, f32) {
        let sr = self.sr;
        let target = if self.on { self.volume } else { 0.0 };
        self.gain += (target - self.gain) * (1.0 / (0.6 * sr));
        if !self.on && self.gain < 1e-4 {
            self.gain = 0.0;
            // no score to wait for: a stinger plays at once
            if let Some(k) = self.stinger_queue.take() {
                self.fire_stinger(k);
            }
            let s = self.stingers() * self.volume;
            return (s, s);
        }
        // time
        if self.step_pos <= 0.0 {
            self.on_step();
        }
        self.pos += 1;
        self.step_pos += 1.0;
        let sl = self.step_len();
        if self.step_pos >= sl {
            self.step_pos -= sl;
            self.step += 1;
            self.on_step();
        }
        let d = state_def(self.state);
        // layer levels follow intensity (fast enough to follow, slow enough not to jump)
        self.intensity_now += (self.intensity - self.intensity_now) * (1.0 / (0.5 * sr));
        let x = self.intensity_now;
        let ramp = |th: f32| ((x - th) / 0.2).clamp(0.0, 1.0);
        let want = [0.45 + 0.55 * x, ramp(0.2), ramp(0.45), ramp(0.7)];
        if self.ctl == 0 {
            self.ctl = 32;
            self.a_pad = lp_a(500.0 + 1800.0 * d.bright * (0.4 + 0.6 * x), sr);
            self.a_bass = lp_a(300.0 + 350.0 * d.bright, sr);
            self.a_arp = lp_a(900.0 + 2800.0 * self.arp_env * d.bright * self.arp_vel, sr);
        }
        self.ctl -= 1;
        for i in 0..4 {
            self.layer_gain[i] += (want[i] * d.layers[i] - self.layer_gain[i]) * (1.0 / (0.25 * sr));
        }
        let g = self.layer_gain;
        let mut out = [0.0f32; 2];
        let bar_t = (self.step % 16) as f32 * sl as f32 + self.step_pos as f32;
        let bar_len = sl as f32 * 16.0;

        // pad
        let pad = if let Some(s) = &self.stems[0] {
            stem_read(s, self.stem_pos, sr)
        } else {
            // the voices lean into each new chord instead of stopping for it
            let env = 0.45 + 0.55 * (bar_t / (0.30 * sr)).min(1.0) * ((bar_len - bar_t) / (0.20 * sr)).clamp(0.0, 1.0);
            let mut ps = [0.0f32; 2];
            for (k, pair) in self.pad.iter_mut().enumerate() {
                for (j, o) in pair.iter_mut().enumerate() {
                    let dt = o.freq / sr;
                    o.phase = (o.phase + dt).fract();
                    ps[j] += saw(o.phase, dt) * if k == 0 { 0.8 } else { 0.5 };
                }
            }
            for j in 0..2 {
                let z = &mut self.pad_lp[j];
                z[0] += self.a_pad * 1.5f32.min(1.0 / self.a_pad) * (ps[j] - z[0]);
                z[1] += self.a_pad * 1.5f32.min(1.0 / self.a_pad) * (z[0] - z[1]);
            }
            (self.pad_lp[0][1] * env * 0.17, self.pad_lp[1][1] * env * 0.17)
        };
        out[0] += pad.0 * g[0];
        out[1] += pad.1 * g[0];

        // bass
        let bass = if let Some(s) = &self.stems[1] {
            stem_read(s, self.stem_pos, sr).0
        } else {
            self.bass.phase = (self.bass.phase + self.bass.freq / sr).fract();
            self.bass_env *= 1.0 - 1.0 / (0.22 * sr);
            let raw = sin1(self.bass.phase) + saw(self.bass.phase, self.bass.freq / sr) * 0.4;
            self.bass_lp += (raw - self.bass_lp) * self.a_bass;
            self.bass_lp * self.bass_env.sqrt() * self.bass_vel * 0.3
        };
        out[0] += bass * g[1];
        out[1] += bass * g[1];

        // percussion
        let perc = if let Some(s) = &self.stems[2] {
            stem_read(s, self.stem_pos, sr).0
        } else {
            let mut p = 0.0;
            if self.kick.on {
                let t = self.kick.t;
                self.kick.t += 1.0 / sr;
                let f = 45.0 + 85.0 * (-t / 0.03).exp();
                self.kick.phase = (self.kick.phase + f / sr).fract();
                p += sin1(self.kick.phase) * (-t / 0.18).exp() * 0.5 * self.kick.gain;
                self.kick.on = t < 0.6;
            }
            let n = self.noise();
            if self.snare.on {
                let t = self.snare.t;
                self.snare.t += 1.0 / sr;
                self.snare.phase = (self.snare.phase + self.snare.freq / sr).fract();
                let body = sin1(self.snare.phase) * 0.35 * (-t / 0.06).exp();
                p += (self.snare_f.run(n) * 1.5 * (-t / 0.10).exp() + body) * 0.33 * self.snare.gain;
                self.snare.on = t < 0.4;
            }
            if self.hat.on {
                let t = self.hat.t;
                self.hat.t += 1.0 / sr;
                self.hat_hp += (n - self.hat_hp) * 0.6;
                p += (n - self.hat_hp) * (-t / if self.open_hat { 0.11 } else { 0.022 }).exp() * 0.10 * self.hat.gain;
                self.hat.on = t < if self.open_hat { 0.6 } else { 0.15 };
            }
            p
        };
        out[0] += perc * g[2];
        out[1] += perc * g[2];

        // arpeggio, with its echo from side to side
        let arp = if let Some(s) = &self.stems[3] {
            stem_read(s, self.stem_pos, sr)
        } else {
            let dt = self.arp.freq / sr;
            self.arp.phase = (self.arp.phase + dt).fract();
            self.arp_env *= 1.0 - 1.0 / (0.11 * sr);
            let half = (self.arp.phase + 0.5).fract();
            let sq = if self.arp.phase < 0.5 { 1.0 } else { -1.0 } + blep(self.arp.phase, dt) - blep(half, dt);
            self.arp_lp += (sq - self.arp_lp) * self.a_arp;
            let y = self.arp_lp * self.arp_env * self.arp_vel * 0.10;
            let n = self.echo.len();
            let back = self.echo[(self.echo_i + n - ((sl * 3.0) as usize).clamp(1, n - 1)) % n];
            self.echo[self.echo_i] = [y * 0.8 + back[1] * 0.42, back[0] * 0.42];
            self.echo_i = (self.echo_i + 1) % n;
            (y * (1.0 - self.arp_pan) + back[0] * 0.38, y * (1.0 + self.arp_pan) + back[1] * 0.38)
        };
        out[0] += arp.0 * g[3];
        out[1] += arp.1 * g[3];

        self.stem_pos += 1;
        // stingers are at full level whatever the intensity
        let st = self.stingers() * self.volume;
        (out[0] * self.gain + st, out[1] * self.gain + st)
    }

    #[inline]
    fn stingers(&mut self) -> f32 {
        let sr = self.sr;
        let mut out = 0.0;
        for h in self.stinger.iter_mut().filter(|h| h.on) {
            let t = h.t;
            h.t += 1.0 / sr;
            if t < 0.0 {
                continue;
            }
            h.phase += h.freq / sr;
            // a struck bar: its second mode dies first
            let s = sin1(h.phase) + sin1(h.phase * 2.0) * 0.18 * (-t / 0.4).exp() + sin1(h.phase * 2.76) * 0.3 * (-t / 0.12).exp();
            out += s * (t / 0.004).min(1.0) * (-t / 0.7).exp() * 0.18;
            h.on = t < 5.0;
        }
        out
    }
}

fn stem_read(s: &Stem, pos: u64, sr: f32) -> (f32, f32) {
    let ch = s.channels.max(1);
    let frames = s.data.len() / ch;
    if frames == 0 {
        return (0.0, 0.0);
    }
    let i = ((pos as f64 * s.rate as f64 / sr as f64) as usize) % frames;
    let l = s.data[i * ch];
    let r = if ch > 1 { s.data[i * ch + 1] } else { l };
    (l, r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(m: &mut Music, secs: f32) -> f32 {
        let n = (48_000.0 * secs) as usize;
        let mut acc = 0.0;
        for _ in 0..n {
            let (l, r) = m.next();
            acc += l * l + r * r;
        }
        (acc / (2 * n) as f32).sqrt()
    }

    #[test]
    fn audio_music_layers_add_energy_with_intensity() {
        let level = |x: f32| {
            let mut m = Music::new(48_000.0);
            m.set_state(2);
            m.on = true;
            m.intensity = x;
            m.intensity_now = x;
            rms(&mut m, 1.0);
            rms(&mut m, 4.0)
        };
        let (lo, mid, hi) = (level(0.0), level(0.5), level(1.0));
        assert!(lo > 1e-3, "{lo}");
        assert!(mid > lo * 1.15 && hi > mid * 1.1, "{lo} {mid} {hi}");
    }

    #[test]
    fn audio_music_changes_land_on_bar_lines() {
        let mut m = Music::new(48_000.0);
        m.set_state(0);
        m.on = true;
        rms(&mut m, 1.37);
        m.set_state(2);
        m.set_tempo(0.0);
        assert!(m.pending());
        let before = m.pos;
        let bar_len = m.step_len() * 16.0;
        rms(&mut m, 3.0);
        let at = m.last_change_at.expect("changed");
        assert!(at > before && m.state == 2);
        // the change sits on a bar line (within a sample of the grid)
        let bars = at as f64 / bar_len;
        assert!((bars - bars.round()).abs() * bar_len <= 1.5, "change at {at}, {bars} bars");
        assert!((at - before) as f64 <= bar_len + 1.0, "waited at most one bar");
    }

    #[test]
    fn audio_music_score_stays_in_key() {
        for s in 0..STATES.len() {
            let d = state_def(s);
            let sc = if d.minor { MINOR } else { MAJOR };
            for key in 0..12 {
                for deg in d.progression {
                    for n in chord(48 + key, d.minor, deg) {
                        let pc = (n - 48 - key).rem_euclid(12);
                        assert!(sc.contains(&pc), "state {s} key {key}: {n}");
                    }
                }
            }
            // the progression starts on the tonic
            assert_eq!(d.progression[0], 0);
        }
        assert_eq!(parse_key("F#"), Some(6));
        assert_eq!(parse_key("Bb"), Some(10));
    }

    #[test]
    fn audio_music_chords_move_by_steps() {
        for (i, _) in STATES.iter().enumerate() {
            let d = state_def(i);
            let mut now = [0; 4];
            for bar in 0..16 {
                let ch = chord(57, d.minor, d.progression[bar % 4]);
                let next = lead(now, ch, 57);
                for t in ch {
                    assert!(next[1..].iter().any(|n| (n - t).rem_euclid(12) == 0), "state {i} bar {bar}: {ch:?} -> {next:?}");
                }
                if bar > 0 {
                    let moved: i32 = (1..4).map(|k| (next[k] - now[k]).abs()).sum();
                    assert!(moved <= 14, "state {i} bar {bar}: {now:?} -> {next:?}");
                }
                now = next;
            }
        }
    }

    #[test]
    fn audio_music_stinger_plays_without_a_score() {
        let mut m = Music::new(48_000.0);
        assert_eq!(rms(&mut m, 0.2), 0.0);
        m.stinger(1);
        assert!(rms(&mut m, 0.7) > 0.01);
        rms(&mut m, 6.0);
        assert_eq!(rms(&mut m, 0.2), 0.0, "it ends");
    }

    #[test]
    fn audio_music_stinger_plays_on_next_beat() {
        let mut m = Music::new(48_000.0);
        m.on = true;
        m.intensity = 0.0;
        rms(&mut m, 0.5);
        m.stinger(1);
        rms(&mut m, 0.7);
        assert!(m.stinger.iter().any(|h| h.on));
    }
}
