//! A procedural formant voice: a placeholder that sounds speech-like and follows the phoneme timeline
//! exactly (so lip sync, subtitles and ripple edits can be built and checked before real recordings exist).
//!
//! Source-filter model after Klatt. The source is the flow through the vocal folds (its derivative: a slow
//! opening and a sharp closing, softer the breathier the voice), with jitter, shimmer, a slow flutter and
//! breath noise that comes and goes with the folds. It runs through a cascade of six formants and a nasal
//! pole and zero. The formants follow tracks laid out for the whole line first (every 2.5 ms): each consonant
//! bends its neighbours' formants towards its own place in the mouth (locus equations), short and unstressed
//! vowels fall short of their targets, and everything glides. Fricatives are noise with the spectrum of the
//! place they are made at; stops have a closure, a burst and, when voiceless, a breath before the voice
//! starts. Whispering has no voice at all, only breath. The level is set by loudness, not by the highest
//! peak. Mono, 48 kHz.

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
    /// The same coefficients the other way round: a dip where the resonator has a peak.
    fn anti(&mut self, x: f32) -> f32 {
        let y = (x - self.b * self.y1 - self.c * self.y2) / self.a.max(1e-6);
        self.y2 = self.y1;
        self.y1 = x;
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

/// Where a consonant's formants point (its place in the mouth): the F2 locus, how much of the vowel's own F2
/// it keeps (the slope of the locus equation), and F3. The constriction itself pulls F1 down.
fn locus(p: &str, f2_vowel: f32) -> Option<(f32, f32, f32)> {
    Some(match base(p) {
        "P" | "B" | "M" | "F" | "V" => (760.0, 0.72, 2150.0),
        "T" | "D" | "N" | "S" | "Z" => (1780.0, 0.40, 2650.0),
        "TH" | "DH" => (1500.0, 0.45, 2550.0),
        "SH" | "ZH" | "CH" | "JH" => (1950.0, 0.35, 2500.0),
        // the tongue's back meets the palate further forward for a front vowel; F2 and F3 pinch together
        "K" | "G" | "NG" => if f2_vowel > 1500.0 { (2300.0, 0.25, 2500.0) } else { (1200.0, 0.60, 2150.0) },
        _ => return None,
    })
}

/// The noise of a fricative or burst: two bands (centre, bandwidth, gain) and a high-pass corner.
#[derive(Clone, Copy, PartialEq)]
struct Hiss {
    a: (f32, f32, f32),
    b: (f32, f32, f32),
    hp: f32,
}

fn hiss(p: &str, f2: f32) -> Hiss {
    let h = |a, b, hp| Hiss { a, b, hp };
    match base(p) {
        "S" | "Z" => h((5400.0, 1300.0, 0.55), (8000.0, 2600.0, 0.75), 3600.0),
        "SH" | "ZH" | "CH" | "JH" => h((2650.0, 700.0, 0.75), (4700.0, 1800.0, 0.55), 1700.0),
        // teeth against the lip, tongue against the teeth: weak and flat
        "F" | "V" => h((1500.0, 3000.0, 0.10), (8200.0, 6000.0, 0.17), 700.0),
        "TH" | "DH" => h((1700.0, 2600.0, 0.08), (6500.0, 6000.0, 0.13), 900.0),
        "P" | "B" => h((900.0, 1400.0, 0.55), (2400.0, 3000.0, 0.20), 150.0),
        "T" | "D" => h((4100.0, 1500.0, 0.62), (6300.0, 3000.0, 0.45), 1800.0),
        "K" | "G" => h((f2.clamp(1100.0, 2600.0) * 1.05, 500.0, 0.85), (4300.0, 2500.0, 0.22), 700.0),
        _ => h((1500.0, 2000.0, 0.2), (4000.0, 3000.0, 0.1), 300.0),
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

/// Samples per control frame (2.5 ms).
const HOP: usize = 120;

/// Everything that moves, at one moment.
#[derive(Clone, Copy, Default)]
struct Frame {
    f: [f32; 3],
    /// voicing, breath through the tract, noise at the constriction
    av: f32,
    ah: f32,
    af: f32,
    /// how much the nose takes part, and where its dip is
    nose: f32,
    nz: f32,
    /// which phoneme the constriction's noise belongs to
    ph: usize,
    f0: f32,
    /// how clearly the line is over: the voice creaks
    creak: f32,
}

fn smooth01(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Low-pass a track forwards and backwards (no delay).
fn soften(x: &mut [f32], frames: f32) {
    let a = 1.0 - (-1.0 / frames.max(0.1)).exp();
    let mut y = x.first().copied().unwrap_or(0.0);
    for v in x.iter_mut() {
        y += a * (*v - y);
        *v = y;
    }
    for v in x.iter_mut().rev() {
        y += a * (*v - y);
        *v = y;
    }
}

/// The formant targets of every phoneme (start, end) with what its neighbours and its length do to them.
fn targets(phs: &[PhTime]) -> Vec<([f32; 3], [f32; 3])> {
    let mut out: Vec<([f32; 3], [f32; 3])> = phs.iter().map(|p| formants(&p.p)).collect();
    for (i, p) in phs.iter().enumerate() {
        if class(&p.p) == Class::Vowel {
            // a short or unstressed vowel does not get all the way there
            let len = p.end - p.start;
            let lazy = (0.42 * (-len / 0.085).exp() + if super::phonemes::stress_of(&p.p) == 0 { 0.14 } else { 0.0 }).min(0.5);
            let rest = [500.0, 1480.0, 2500.0];
            for k in 0..3 {
                out[i].0[k] += (rest[k] - out[i].0[k]) * lazy;
                out[i].1[k] += (rest[k] - out[i].1[k]) * lazy;
            }
        }
    }
    // consonants: at each edge, as far towards their own place as their neighbour lets them
    let vowels = out.clone();
    let open = |i: usize| matches!(class(&phs[i].p), Class::Vowel | Class::Approx);
    for i in 0..phs.len() {
        let before = (i > 0 && open(i - 1)).then(|| vowels[i - 1].1);
        let after = (i + 1 < phs.len() && open(i + 1)).then(|| vowels[i + 1].0);
        let cl = class(&phs[i].p);
        if cl == Class::Aspirate {
            // /h/ is the vowel after it, breathed
            let v = after.or(before).unwrap_or([500.0, 1500.0, 2500.0]);
            out[i] = (before.map_or(v, |b| std::array::from_fn(|k| 0.5 * (b[k] + v[k]))), v);
            continue;
        }
        let edge = |v: Option<[f32; 3]>| -> Option<[f32; 3]> {
            let v = v?;
            let (l, k, f3) = locus(&phs[i].p, v[1])?;
            Some([if cl == Class::Nasal { 280.0 } else { 240.0 + 0.12 * v[0] }, l + k * (v[1] - l), 0.65 * f3 + 0.35 * v[2]])
        };
        if locus(&phs[i].p, 1500.0).is_some() {
            let (a, b) = (edge(before), edge(after));
            if let (Some(x), _) | (None, Some(x)) = (a, b) {
                out[i] = (a.unwrap_or(x), b.unwrap_or(x));
            }
        }
    }
    out
}

/// The control tracks of a line.
fn tracks(phs: &[PhTime], contour: &[[f32; 2]], frames: usize, v: &SynthVoice) -> Vec<Frame> {
    let whisper = smooth01((v.breathiness - 0.7) / 0.2);
    let target = targets(phs);
    let aspirated = |i: usize| {
        // pin, tin, kin breathe out before the vowel; spin does not, and neither does a closed syllable's end
        matches!(class(&phs[i].p), Class::Stop { voiced: false }) && !(i > 0 && base(&phs[i - 1].p) == "S") && phs.get(i + 1).is_some_and(|n| matches!(class(&n.p), Class::Vowel | Class::Approx))
    };
    let mut fr = vec![Frame::default(); frames];
    let mut j = 0usize;
    for (n, o) in fr.iter_mut().enumerate() {
        let t = (n * HOP) as f32 / RATE as f32;
        while j + 1 < phs.len() && t >= phs[j].end {
            j += 1;
        }
        let p = &phs[j];
        let len = (p.end - p.start).max(1e-4);
        let u = ((t - p.start) / len).clamp(0.0, 1.0);
        let cl = class(&p.p);
        let e = p.energy.clamp(0.0, 1.6);
        o.ph = j;
        // steady in the middle, moving at the edges; a diphthong keeps moving
        let (a, b) = target[j];
        let k = smooth01((u - 0.2) / 0.6);
        o.f = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k);
        if cl == Class::Silence || cl == Class::Breath {
            // the mouth goes from where it was to where it will be
            let from = if j > 0 { target[j - 1].1 } else { target[(j + 1).min(phs.len() - 1)].0 };
            let to = target.get(j + 1).map_or(from, |x| x.0);
            o.f = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * smooth01(u));
        }
        let next_silent = phs.get(j + 1).is_none_or(|n| class(&n.p) == Class::Silence);
        let breath = 0.05 + 0.55 * v.breathiness;
        (o.av, o.ah, o.af) = match cl {
            Class::Silence => (0.0, 0.0, 0.0),
            Class::Vowel => (e, breath * e, 0.0),
            Class::Approx => (0.72 * e, breath * 0.8 * e, 0.0),
            Class::Nasal => (0.62 * e, 0.4 * breath * e, 0.0),
            Class::Fric { voiced } => {
                // the noise swells and dies; /z/ and /v/ lose their voice at the end of a phrase
                let w = (u / 0.25).min(1.0) * ((1.0 - u) / 0.2).min(1.0);
                (if voiced { 0.42 * e * if next_silent { 1.0 - u } else { 1.0 } } else { 0.0 }, 0.0, (0.35 + 0.65 * w) * e * if voiced { 0.55 } else { 1.0 })
            }
            Class::Aspirate => (0.12 * e, 0.75 * e, 0.0),
            Class::Stop { voiced } => {
                let hold = if voiced { 0.70 } else { 0.52 };
                let burst = 0.011f32;
                let s = t - p.start - hold * len;
                if s < 0.0 {
                    // the folds go on for a moment behind the closed lips
                    (if voiced { 0.16 * e * (1.0 - 0.5 * u) } else { 0.0 }, 0.0, 0.0)
                } else {
                    let af = if s < burst { 1.0 } else { (-(s - burst) / 0.006).exp() };
                    let ah = if aspirated(j) { 0.75 * smooth01(s / 0.012) } else { 0.15 };
                    (if voiced { 0.5 * e * smooth01(s / 0.015) } else { 0.0 }, ah * e, af * e * if voiced { 0.55 } else { 0.95 } * if next_silent { 0.55 } else { 1.0 })
                }
            }
            Class::Affric { voiced } => {
                if u < 0.38 { (if voiced { 0.14 * e } else { 0.0 }, 0.0, 0.0) } else { (if voiced { 0.36 * e } else { 0.0 }, 0.0, e * if voiced { 0.6 } else { 0.95 } * (-(u - 0.38) * 1.1).exp()) }
            }
            // in through the open mouth
            Class::Breath => (0.0, 0.30 * (std::f32::consts::PI * u).sin().powf(0.7) * (0.6 + 0.4 * u), 0.0),
            Class::Laugh => {
                // "ha ha ha": about five a second, each a puff and then the voice, dying away
                let w = ((t - p.start) * 4.8).fract();
                let fall = 1.0 - 0.55 * u;
                (0.9 * e * fall * smooth01((w - 0.12) / 0.10) * smooth01((0.62 - w) / 0.2), 0.75 * e * fall * smooth01(w / 0.08) * smooth01((0.75 - w) / 0.35), 0.0)
            }
        };
        // the first moments of a vowel after /p t k/ are still breath
        if matches!(cl, Class::Vowel | Class::Approx) && j > 0 && aspirated(j - 1) {
            let vot = (0.022f32).min(len * 0.3);
            let k = smooth01((t - p.start) / vot);
            o.av *= k;
            o.ah = o.ah * k + 0.6 * e * (1.0 - k);
        }
        // the soft palate opens early and closes late: vowels beside /m n ng/ are a little nasal
        let near = |i: Option<usize>| i.and_then(|i| phs.get(i)).is_some_and(|q| class(&q.p) == Class::Nasal);
        o.nose = v.nasality * 0.35;
        if cl == Class::Nasal {
            o.nose = 1.0;
        } else if cl == Class::Vowel {
            if near(Some(j + 1)) {
                o.nose = o.nose.max(0.45 * smooth01((u - 0.4) / 0.6));
            }
            if near(j.checked_sub(1)) {
                o.nose = o.nose.max(0.35 * smooth01((0.4 - u) / 0.4));
            }
        }
        o.nz = match base(&p.p) {
            "M" => 1000.0,
            "N" => 1650.0,
            "NG" => 2800.0,
            _ => 480.0,
        };
        // pitch: the contour, with a dip where the airflow is held back and a lift after a breathy start
        let mut f0 = f0_at(contour, t);
        if matches!(cl, Class::Fric { voiced: true } | Class::Stop { voiced: true } | Class::Affric { voiced: true }) {
            f0 *= 0.95;
        }
        if cl == Class::Laugh {
            f0 *= 1.35 * (1.0 - 0.25 * u) * (1.0 + 0.10 * (0.4 - ((t - p.start) * 4.8).fract()));
        }
        // the last syllable before a pause
        let end = phs[j..].iter().find(|q| class(&q.p) == Class::Silence).map_or(phs[phs.len() - 1].end, |q| q.start);
        o.creak = smooth01(1.0 - (end - t) / 0.14);
        o.av *= 1.0 - whisper;
        o.ah = o.ah * (1.0 + 0.5 * whisper) + whisper * 1.4 * match cl { Class::Vowel => e, Class::Approx => 0.7 * e, Class::Nasal => 0.4 * e, _ => 0.0 };
        o.af *= 1.0 - 0.55 * whisper;
        o.f0 = f0;
    }
    // everything glides, as a tongue does: formants over some 15 ms, the voice faster, the pitch slower
    let mut col = vec![0.0f32; frames];
    let mut glide = |get: &dyn Fn(&mut Frame) -> &mut f32, k: f32| {
        for (c, f) in col.iter_mut().zip(fr.iter_mut()) {
            *c = *get(f);
        }
        soften(&mut col, k);
        for (c, f) in col.iter().zip(fr.iter_mut()) {
            *get(f) = *c;
        }
    };
    for i in 0..3 {
        glide(&|f: &mut Frame| &mut f.f[i], 3.2);
    }
    glide(&|f: &mut Frame| &mut f.av, 1.3);
    glide(&|f: &mut Frame| &mut f.ah, 1.2);
    glide(&|f: &mut Frame| &mut f.nose, 3.0);
    glide(&|f: &mut Frame| &mut f.nz, 2.0);
    glide(&|f: &mut Frame| &mut f.f0, 7.0);
    fr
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
    let frames = total / HOP + 2;
    let fr = tracks(phs, contour, frames, v);
    let fs = v.formant_scale;
    // no two throats are the same length all along
    let own: [f32; 6] = std::array::from_fn(|k| 1.0 + rng.signed() * if k < 3 { 0.015 } else { 0.035 });
    let mut f = [Reson::default(); 6];
    let (mut np, mut nz) = (Reson::default(), Reson::default());
    let mut noise_f = [Reson::default(); 2];
    let mut hp = (0.0f32, 0.0f32, 1.0f32);
    let mut cur = Hiss { a: (0.0, 0.0, 0.0), b: (0.0, 0.0, 0.0), hp: 0.0 };
    let (mut gate, mut tilt) = (0.0f32, 0.0f32);
    let mut phase = 0.0f32;
    let (mut per, mut shim) = (1.0f32, 1.0f32);
    let mut tilt_a = 0.5f32;
    let mut oq = 0.6f32;
    let mut slow = 0.0f32;
    for (n, o) in out.iter_mut().enumerate() {
        let (i, r) = (n / HOP, (n % HOP) as f32 / HOP as f32);
        let (a, b) = (&fr[i], &fr[i + 1]);
        let mix = |x: f32, y: f32| x + (y - x) * r;
        if n % 24 == 0 {
            let form: [f32; 3] = std::array::from_fn(|k| mix(a.f[k], b.f[k]));
            // breath opens the throat to the lungs: the first formants widen
            let air = (0.6 * v.breathiness + 0.5 * mix(a.ah, b.ah) * (1.0 - mix(a.av, b.av)).max(0.0)).min(1.0);
            // (F1 lies above the pitch, or a high voice would whistle between its harmonics)
            f[0].set((form[0] * fs * own[0]).max(mix(a.f0, b.f0) * 1.05), 60.0 + 130.0 * air + form[0] * 0.03);
            f[1].set(form[1] * fs * own[1], 75.0 + 80.0 * air + form[1] * 0.012);
            f[2].set(form[2] * fs * own[2], 110.0 + 60.0 * air + form[2] * 0.012);
            f[3].set(3450.0 * fs * own[3], 230.0);
            f[4].set(4400.0 * fs * own[4], 320.0);
            f[5].set(5600.0 * fs * own[5], 550.0);
            // the nose: a murmur low down and a dip; with the nose shut the two cancel
            let nose = mix(a.nose, b.nose);
            np.set(270.0 * fs.sqrt(), 90.0);
            nz.set((270.0 + (mix(a.nz, b.nz) - 270.0) * nose) * fs.sqrt(), 90.0 + 60.0 * nose);
            let h = hiss(&phs[a.ph].p, form[1]);
            if h != cur && a.af < 0.2 || cur.hp == 0.0 {
                cur = h;
                let up = fs.sqrt();
                noise_f[0].set(h.a.0 * up, h.a.1);
                noise_f[1].set(h.b.0 * up, h.b.1);
                hp.2 = (-2.0 * std::f32::consts::PI * h.hp * dt).exp();
            }
            let eff = mix(a.av, b.av).clamp(0.2, 1.5);
            // a soft or breathy voice closes slowly: less edge
            tilt_a = 1.0 - (-2.0 * std::f32::consts::PI * (6800.0 * eff * (1.0 - 0.8 * v.breathiness.min(1.0))).max(700.0) * dt).exp();
        }
        // ---- the folds
        let t = n as f32 * dt;
        let f0 = mix(a.f0, b.f0);
        let tau = std::f32::consts::TAU;
        let flutter = 1.0 + 0.006 * ((t * 12.7 * tau).sin() + (t * 7.1 * tau).sin() + (t * 4.7 * tau).sin()) / 3.0 * (1.0 + 60.0 * v.jitter);
        let d = f0 * per * flutter * dt;
        phase += d;
        let creak = mix(a.creak, b.creak);
        if phase >= 1.0 {
            phase -= 1.0;
            // periods wander as well as jump; at the end of a phrase the folds slacken
            slow += (rng.signed() - slow) * 0.35;
            let j = v.jitter * (1.0 + 2.5 * creak);
            per = 1.0 + j * (rng.signed() + 1.5 * slow);
            shim = (1.0 + v.shimmer * (1.0 + 2.0 * creak) * 1.6 * rng.signed()) * if rng.unit() < v.roughness * 0.6 { 1.0 - v.roughness * 0.8 } else { 1.0 };
            let eff = mix(a.av, b.av).clamp(0.3, 1.4);
            oq = (0.62 + 0.25 * v.breathiness - 0.14 * (eff - 0.8) - 0.12 * creak - 0.1 * v.roughness).clamp(0.38, 0.9);
        }
        // flow derivative of a pulse that opens as t^2 and shuts at once: 2x - 3x^2, with the step where it
        // shuts rounded over a sample (no aliasing)
        let x = phase / oq;
        let mut src = if x < 1.0 { 2.0 * x - 3.0 * x * x } else { 0.0 };
        src += 0.5 * crate::audio_prim::blep((phase - oq).rem_euclid(1.0), d);
        tilt += tilt_a * (src - tilt);
        let open = if x < 1.0 { (4.0 * x * (1.0 - x)).max(0.0) } else { 0.0 };
        let noise = rng.signed();
        let av = mix(a.av, b.av);
        // breath: strongest while the folds are apart
        let voiced = av.min(1.0);
        let breath = noise * mix(a.ah, b.ah) * (1.0 - voiced * 0.75 * (1.0 - open)) * 0.24;
        let mut y = tilt * shim * av + breath;
        // ---- the tract
        for r in f.iter_mut() {
            y = r.tick(y);
        }
        y = nz.anti(np.tick(y));
        // ---- the constriction
        gate += (mix(a.af, b.af) - gate) * 0.02;
        let z = noise * (1.0 - 0.6 * voiced.min(0.5) * 2.0 * (1.0 - open));
        let k = noise_f[0].tick(z) * cur.a.2 * 6.0 * (700.0 / cur.a.1.max(300.0)).sqrt() + noise_f[1].tick(z) * cur.b.2 * 4.0;
        let k1 = hp.2 * (hp.0 + k - hp.1);
        (hp.0, hp.1) = (k1, k);
        *o = y * 0.5 + k1 * gate * 0.36;
    }
    // DC block, then to a set loudness: the average of the louder half of the line, so that one sharp
    // consonant does not decide how loud the voice is
    let (mut prev_x, mut prev_y) = (0.0, 0.0);
    for s in out.iter_mut() {
        let y = *s - prev_x + 0.995 * prev_y;
        prev_x = *s;
        prev_y = y;
        *s = y;
    }
    let mut parts: Vec<f32> = out.chunks(960).map(|c| c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).collect();
    parts.sort_by(|a, b| b.total_cmp(a));
    let half = parts.len().div_ceil(2);
    let rms = (parts[..half].iter().sum::<f32>() / half as f32).sqrt();
    if rms > 1e-7 {
        let spoken: Vec<f32> = phs.iter().filter(|p| is_vowel(&p.p)).map(|p| p.energy).collect();
        let effort = if spoken.is_empty() { 1.0 } else { spoken.iter().sum::<f32>() / spoken.len() as f32 };
        let g = 0.15 * effort.clamp(0.35, 1.5).powf(0.6) / rms;
        for s in out.iter_mut() {
            // peaks above 0.6 are rounded off towards 0.95
            let x = *s * g;
            let m = x.abs();
            *s = if m > 0.6 { (0.6 + 0.35 * (1.0 - (-(m - 0.6) / 0.35).exp())).copysign(x) } else { x };
        }
        // nothing starts or stops with a click
        let n = out.len();
        for k in 0..96.min(n / 2) {
            let w = k as f32 / 96.0;
            out[k] *= w;
            out[n - 1 - k] *= w;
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
