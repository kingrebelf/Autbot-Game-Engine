//! A procedural formant voice: a placeholder that sounds speech-like and follows the phoneme timeline
//! exactly (so lip sync, subtitles and ripple edits can be built and checked before real recordings exist).
//!
//! Source-filter model: a glottal pulse train (Rosenberg pulse, jitter and shimmer, aspiration noise,
//! period-to-period rasp) through a cascade of formant resonators whose targets move from phoneme to
//! phoneme; fricatives are noise bands, plosives a closure, a burst and aspiration; breaths and laughs are
//! shaped noise and pulses. Mono, 48 kHz.

use super::phonemes::{base, is_vowel, PhTime};

pub const RATE: u32 = 48_000;

/// How a voice sounds (from the profile and the direction).
#[derive(Clone, Copy, Debug)]
pub struct SynthVoice {
    /// Formant frequencies are multiplied by this (1 = adult male tract, ~1.17 adult female, ~1.3 child).
    pub formant_scale: f32,
    pub breathiness: f32,
    pub roughness: f32,
    pub nasality: f32,
    /// Period-to-period pitch wobble (fraction).
    pub jitter: f32,
    /// Period-to-period loudness wobble (fraction).
    pub shimmer: f32,
    pub seed: u64,
}

impl Default for SynthVoice {
    fn default() -> Self {
        SynthVoice { formant_scale: 1.0, breathiness: 0.1, roughness: 0.05, nasality: 0.1, jitter: 0.008, shimmer: 0.04, seed: 1 }
    }
}

/// Deterministic noise.
#[derive(Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    /// -1..1
    pub fn signed(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
    /// 0..1
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Two-pole resonator (Klatt).
#[derive(Clone, Copy, Default)]
struct Reson {
    a: f32,
    b: f32,
    c: f32,
    y1: f32,
    y2: f32,
}

impl Reson {
    fn set(&mut self, f: f32, bw: f32) {
        let t = 1.0 / RATE as f32;
        let f = f.clamp(50.0, RATE as f32 * 0.45);
        let c = -(-2.0 * std::f32::consts::PI * bw * t).exp();
        let b = 2.0 * (-std::f32::consts::PI * bw * t).exp() * (2.0 * std::f32::consts::PI * f * t).cos();
        self.a = 1.0 - b - c;
        self.b = b;
        self.c = c;
    }
    fn tick(&mut self, x: f32) -> f32 {
        let y = self.a * x + self.b * self.y1 + self.c * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Silence,
    Vowel,
    Approx,
    Nasal,
    Fric { voiced: bool },
    Stop { voiced: bool },
    Affric { voiced: bool },
    Aspirate,
    Breath,
    Laugh,
}

fn class(p: &str) -> Class {
    match base(p) {
        "sil" | "" => Class::Silence,
        "BR" => Class::Breath,
        "LAUGH" => Class::Laugh,
        "L" | "R" | "W" | "Y" => Class::Approx,
        "M" | "N" | "NG" => Class::Nasal,
        "S" | "SH" | "F" | "TH" => Class::Fric { voiced: false },
        "Z" | "ZH" | "V" | "DH" => Class::Fric { voiced: true },
        "P" | "T" | "K" => Class::Stop { voiced: false },
        "B" | "D" | "G" => Class::Stop { voiced: true },
        "CH" => Class::Affric { voiced: false },
        "JH" => Class::Affric { voiced: true },
        "HH" => Class::Aspirate,
        b if is_vowel(b) => Class::Vowel,
        _ => Class::Silence,
    }
}

/// Formant targets (F1, F2, F3) at the start and end of a phoneme, adult male tract.
fn formants(p: &str) -> ([f32; 3], [f32; 3]) {
    let s = |a: [f32; 3]| (a, a);
    match base(p) {
        "IY" => s([270.0, 2290.0, 3010.0]),
        "IH" => s([390.0, 1990.0, 2550.0]),
        "EH" => s([530.0, 1840.0, 2480.0]),
        "AE" => s([660.0, 1720.0, 2410.0]),
        "AA" => s([730.0, 1090.0, 2440.0]),
        "AO" => s([570.0, 840.0, 2410.0]),
        "UH" => s([440.0, 1020.0, 2240.0]),
        "UW" => s([300.0, 870.0, 2240.0]),
        "AH" => s([640.0, 1190.0, 2390.0]),
        "ER" => s([490.0, 1350.0, 1690.0]),
        "EY" => ([480.0, 1720.0, 2520.0], [330.0, 2200.0, 2900.0]),
        "AY" => ([660.0, 1200.0, 2550.0], [360.0, 2100.0, 2800.0]),
        "AW" => ([660.0, 1200.0, 2550.0], [400.0, 900.0, 2300.0]),
        "OW" => ([500.0, 900.0, 2400.0], [330.0, 870.0, 2250.0]),
        "OY" => ([570.0, 840.0, 2410.0], [360.0, 2000.0, 2700.0]),
        "L" => s([360.0, 1300.0, 2700.0]),
        "R" => s([420.0, 1300.0, 1600.0]),
        "W" => s([300.0, 610.0, 2200.0]),
        "Y" => s([260.0, 2100.0, 3000.0]),
        "M" => s([280.0, 1000.0, 2200.0]),
        "N" => s([280.0, 1500.0, 2500.0]),
        "NG" => s([280.0, 2000.0, 2700.0]),
        "B" | "P" | "F" | "V" => s([300.0, 900.0, 2200.0]),
        "D" | "T" | "S" | "Z" | "TH" | "DH" => s([350.0, 1700.0, 2600.0]),
        "G" | "K" => s([350.0, 1900.0, 2400.0]),
        "SH" | "ZH" | "CH" | "JH" => s([350.0, 1900.0, 2500.0]),
        "LAUGH" => s([700.0, 1200.0, 2500.0]),
        _ => s([500.0, 1500.0, 2500.0]),
    }
}

/// Noise band (centre, bandwidth, gain) of a fricative or burst.
fn noise_band(p: &str) -> (f32, f32, f32) {
    match base(p) {
        "S" | "Z" => (6200.0, 2200.0, 0.55),
        "SH" | "ZH" | "CH" | "JH" => (3000.0, 1600.0, 0.6),
        "F" | "V" => (6500.0, 5000.0, 0.18),
        "TH" | "DH" => (5500.0, 4500.0, 0.14),
        "P" | "B" => (1100.0, 1500.0, 0.5),
        "T" | "D" => (4000.0, 2500.0, 0.55),
        "K" | "G" => (2000.0, 1500.0, 0.55),
        _ => (1500.0, 2000.0, 0.2),
    }
}

/// The pitch contour at t: log-linear between points (t, Hz).
pub fn f0_at(contour: &[[f32; 2]], t: f32) -> f32 {
    if contour.is_empty() {
        return 120.0;
    }
    let i = contour.partition_point(|p| p[0] <= t);
    if i == 0 {
        return contour[0][1];
    }
    if i >= contour.len() {
        return contour[contour.len() - 1][1];
    }
    let (a, b) = (contour[i - 1], contour[i]);
    let u = ((t - a[0]) / (b[0] - a[0]).max(1e-6)).clamp(0.0, 1.0);
    (a[1].max(1.0).ln() * (1.0 - u) + b[1].max(1.0).ln() * u).exp()
}

/// Render the phonemes to samples. The result has exactly `round(duration * 48000)` samples.
pub fn render(phs: &[PhTime], contour: &[[f32; 2]], duration: f32, v: &SynthVoice) -> Vec<f32> {
    let total = (duration * RATE as f32).round().max(0.0) as usize;
    let mut out = vec![0.0f32; total];
    if phs.is_empty() || total == 0 {
        return out;
    }
    let dt = 1.0 / RATE as f32;
    let mut rng = Rng::new(v.seed);
    let mut f = [Reson::default(); 4];
    let mut nasal = Reson::default();
    let mut noise_f = Reson::default();
    let mut cur_form = formants(&phs[0].p).0;
    let mut amp_v = 0.0f32; // voicing amplitude (smoothed)
    let mut amp_n = 0.0f32; // noise amplitude (smoothed)
    let mut phase = 0.0f32;
    let mut period_jit = 1.0f32;
    let mut period_shim = 1.0f32;
    let mut rasp_flip = 1.0f32;
    let mut prev_pulse = 0.0f32;
    let mut j = 0usize;
    let fs = v.formant_scale;
    let mut noise_set = (0.0f32, 0.0f32);
    for (n, o) in out.iter_mut().enumerate() {
        let t = n as f32 * dt;
        while j + 1 < phs.len() && t >= phs[j].end {
            j += 1;
        }
        let p = &phs[j];
        let len = (p.end - p.start).max(1e-4);
        let u = ((t - p.start) / len).clamp(0.0, 1.0);
        let cl = class(&p.p);
        // targets for this sample
        let (fa, fb) = formants(&p.p);
        let mut target = [fa[0] + (fb[0] - fa[0]) * u, fa[1] + (fb[1] - fa[1]) * u, fa[2] + (fb[2] - fa[2]) * u];
        if cl == Class::Aspirate {
            // /h/ takes the shape of the vowel after it
            if let Some(nx) = phs.get(j + 1) {
                target = formants(&nx.p).0;
            }
        }
        let e = p.energy.clamp(0.0, 1.6);
        let (mut tv, mut tn) = match cl {
            Class::Silence => (0.0, 0.0),
            Class::Vowel => (1.0 * e, 0.0),
            Class::Approx => (0.7 * e, 0.0),
            Class::Nasal => (0.45 * e, 0.0),
            Class::Fric { voiced } => (if voiced { 0.3 } else { 0.0 } * e, 0.6 * e),
            Class::Aspirate => (0.05, 0.35 * e),
            Class::Stop { voiced } => {
                // closure, then a burst (and aspiration when voiceless)
                if u < 0.55 {
                    (if voiced { 0.12 } else { 0.0 }, 0.0)
                } else {
                    let k = (u - 0.55) / 0.45;
                    let burst = (-k * 6.0).exp();
                    (if voiced { 0.5 * k } else { 0.0 }, burst * 0.9 + if voiced { 0.0 } else { 0.25 * (1.0 - k) })
                }
            }
            Class::Affric { voiced } => {
                if u < 0.35 { (if voiced { 0.12 } else { 0.0 }, 0.0) } else { (if voiced { 0.3 } else { 0.0 }, 0.7 * e) }
            }
            Class::Breath => (0.0, 0.12 * (std::f32::consts::PI * u).sin()),
            Class::Laugh => {
                // "ha ha ha": bursts at about 4.5 per second
                let ph = (t - p.start) * 4.5;
                let w = ph.fract();
                let on = if w < 0.55 { (std::f32::consts::PI * w / 0.55).sin() } else { 0.0 };
                (0.8 * on * (1.0 - 0.4 * u), 0.25 * on)
            }
        };
        if matches!(cl, Class::Vowel | Class::Approx | Class::Nasal) {
            tn = v.breathiness * 0.15 * e;
        }
        if matches!(cl, Class::Stop { .. } | Class::Silence) {
            target = cur_form;
        }
        // formants glide (about 12 ms), amplitudes ramp (about 4 ms): no clicks, natural transitions
        let kf = 1.0 - (-dt / 0.012f32).exp();
        for k in 0..3 {
            cur_form[k] += (target[k] - cur_form[k]) * kf;
        }
        let ka = 1.0 - (-dt / 0.004f32).exp();
        tv = tv.max(0.0);
        amp_v += (tv - amp_v) * ka;
        amp_n += (tn - amp_n) * ka;
        if n % 32 == 0 {
            let bws = [60.0 + 40.0 * v.breathiness, 90.0 + 30.0 * v.breathiness, 130.0, 200.0];
            f[0].set(cur_form[0] * fs, bws[0]);
            f[1].set(cur_form[1] * fs, bws[1]);
            f[2].set(cur_form[2] * fs, bws[2]);
            f[3].set(3500.0 * fs, bws[3]);
            nasal.set(260.0 * fs.sqrt(), 100.0);
            let (nc, nb, _) = noise_band(&p.p);
            if (nc, nb) != noise_set {
                noise_f.set(nc * fs.sqrt(), nb);
                noise_set = (nc, nb);
            }
        }
        // glottal source
        let f0 = if matches!(cl, Class::Laugh) { f0_at(contour, t) * 1.35 } else { f0_at(contour, t) };
        phase += f0 * period_jit * dt;
        if phase >= 1.0 {
            phase -= 1.0;
            period_jit = 1.0 + v.jitter * rng.signed() * 1.7;
            period_shim = 1.0 + v.shimmer * rng.signed() * 1.7;
            rasp_flip = if rng.unit() < v.roughness * 0.6 { 1.0 - v.roughness * 0.9 } else { 1.0 };
        }
        let x = phase;
        let pulse = if x < 0.6 { 0.5 * (1.0 - (std::f32::consts::PI * x / 0.6).cos()) } else if x < 0.8 { (std::f32::consts::PI * (x - 0.6) / 0.4 * 0.5).cos() } else { 0.0 };
        let dpulse = (pulse - prev_pulse) * (RATE as f32 / (f0.max(40.0) * 8.0));
        prev_pulse = pulse;
        let noise = rng.signed();
        let aspir = noise * v.breathiness * (0.3 + 0.7 * pulse) * 0.6;
        let voiced_src = (dpulse * period_shim * rasp_flip + aspir) * amp_v;
        // vocal tract
        let mut y = voiced_src;
        for r in f.iter_mut() {
            y = r.tick(y);
        }
        if matches!(cl, Class::Nasal) || v.nasality > 0.0 {
            let k = if matches!(cl, Class::Nasal) { 0.8 } else { v.nasality * 0.35 };
            y += nasal.tick(voiced_src) * k;
        }
        // noise sources: aspiration goes through the tract, frication through its band
        let (_, _, ng) = noise_band(&p.p);
        let fric = match cl {
            Class::Aspirate | Class::Breath | Class::Laugh => {
                let mut z = noise * amp_n;
                for r in f.iter_mut().take(2) {
                    z = r.tick(z) * 0.5 + z * 0.5;
                }
                z
            }
            Class::Vowel | Class::Approx | Class::Nasal => 0.0,
            _ => noise_f.tick(noise * amp_n) * ng * 2.0,
        };
        *o = y * 0.35 + fric + noise * amp_n * if matches!(cl, Class::Vowel | Class::Approx | Class::Nasal) { 0.05 } else { 0.0 };
    }
    // DC block, then normalise to a comfortable peak
    let mut prev_x = 0.0;
    let mut prev_y = 0.0;
    for s in out.iter_mut() {
        let y = *s - prev_x + 0.995 * prev_y;
        prev_x = *s;
        prev_y = y;
        *s = y;
    }
    let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if peak > 1e-6 {
        let g = 0.8 / peak;
        for s in out.iter_mut() {
            *s *= g;
        }
    }
    out
}

/// Pitch of a stretch of samples by autocorrelation, in Hz (0 if it is not periodic).
pub fn autocorr_pitch(x: &[f32], rate: f32, fmin: f32, fmax: f32) -> f32 {
    if x.len() < 64 {
        return 0.0;
    }
    let mean = x.iter().sum::<f32>() / x.len() as f32;
    let y: Vec<f32> = x.iter().map(|s| s - mean).collect();
    let e0: f32 = y.iter().map(|s| s * s).sum();
    if e0 <= 1e-9 {
        return 0.0;
    }
    let (lo, hi) = ((rate / fmax) as usize, ((rate / fmin) as usize).min(y.len() / 2));
    let mut best = (0usize, 0.0f32);
    let mut r = vec![0.0f32; hi + 2];
    for (lag, slot) in r.iter_mut().enumerate().take(hi + 1).skip(lo) {
        let mut s = 0.0;
        for i in 0..y.len() - lag {
            s += y[i] * y[i + lag];
        }
        *slot = s / e0;
    }
    // the first strong peak (avoids octave errors from later, slightly higher peaks)
    let top = r[lo..=hi].iter().fold(0.0f32, |m, v| m.max(*v));
    for lag in lo.max(1)..hi {
        if r[lag] > 0.85 * top && r[lag] >= r[lag - 1] && r[lag] >= r[lag + 1] {
            best = (lag, r[lag]);
            break;
        }
    }
    if best.0 == 0 || best.1 < 0.25 {
        return 0.0;
    }
    rate / best.0 as f32
}
