//! The voice director: voice profiles, performance direction, takes, timing a line (words and phonemes),
//! rendering its audio (procedural formant voice, a recorded take aligned to its text, or an external TTS
//! command), and playing it.

use super::phonemes::{self, PhTime};
use super::synth::{self, SynthVoice};
use super::timeline::{DialogueLine, Direction, WordTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Texture {
    /// 0..1 air in the voice.
    pub breathiness: f32,
    /// 0..1 rasp, gravel.
    pub roughness: f32,
    /// 0..1 nasal resonance.
    pub nasality: f32,
}

impl Default for Texture {
    fn default() -> Self {
        Texture { breathiness: 0.15, roughness: 0.05, nasality: 0.1 }
    }
}

/// How the voice changes under stress (angry, afraid, urgent lines), scaled by the direction's intensity.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StressResponse {
    /// Words in plain language ("sharper, clipped, louder").
    pub description: String,
    /// Tempo multiplier at full stress.
    pub pace: f32,
    /// Semitones up at full stress.
    pub pitch: f32,
    /// Pitch range multiplier.
    pub range: f32,
    /// Loudness multiplier.
    pub energy: f32,
    /// Extra rasp.
    pub roughness: f32,
}

impl Default for StressResponse {
    fn default() -> Self {
        StressResponse { description: String::new(), pace: 1.1, pitch: 1.5, range: 1.2, energy: 1.15, roughness: 0.05 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VoiceProfile {
    pub name: String,
    pub apparent_age: f32,
    /// feminine, masculine or neutral (sets the vocal tract size and the default pitch).
    pub timbre: String,
    /// Speaking pitch in Hz; 0 = from age and timbre.
    pub pitch_base: f32,
    /// Typical pitch movement in semitones.
    pub pitch_range: f32,
    pub personality: String,
    pub texture: Texture,
    /// Words per minute.
    pub pace_wpm: f32,
    /// The emotion lines lean towards when directed "neutral".
    pub emotional_baseline: String,
    pub baseline_intensity: f32,
    pub stress_response: StressResponse,
    /// How this character relates to others: {name: description}.
    pub relationships: BTreeMap<String, String>,
    /// word -> ARPAbet ("R UW1 TH"), tried before the dictionary and the letter rules.
    pub pronunciations: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

impl Default for VoiceProfile {
    fn default() -> Self {
        VoiceProfile {
            name: String::new(),
            apparent_age: 35.0,
            timbre: "neutral".into(),
            pitch_base: 0.0,
            pitch_range: 4.0,
            personality: String::new(),
            texture: Texture::default(),
            pace_wpm: 160.0,
            emotional_baseline: "neutral".into(),
            baseline_intensity: 0.3,
            stress_response: StressResponse::default(),
            relationships: BTreeMap::new(),
            pronunciations: BTreeMap::new(),
            notes: String::new(),
        }
    }
}

pub const TIMBRES: &[&str] = &["feminine", "masculine", "neutral"];

impl VoiceProfile {
    pub fn check(&self) -> Result<(), String> {
        super::timeline::check_name(&self.name)?;
        if !TIMBRES.contains(&self.timbre.as_str()) {
            return Err(format!("timbre must be one of {}", TIMBRES.join(", ")));
        }
        let t = &self.texture;
        if !(1.0..=110.0).contains(&self.apparent_age) || !(0.0..=600.0).contains(&self.pitch_base) || !(40.0..=400.0).contains(&self.pace_wpm) {
            return Err("apparent_age 1..110, pitch_base 0..600 Hz (0 = automatic), pace_wpm 40..400".into());
        }
        if ![t.breathiness, t.roughness, t.nasality].iter().all(|x| (0.0..=1.0).contains(x)) || !(0.0..=24.0).contains(&self.pitch_range) {
            return Err("texture values are 0..1, pitch_range 0..24 semitones".into());
        }
        if emotion(&self.emotional_baseline).is_none() {
            return Err(format!("emotional_baseline '{}' is not one of {}", self.emotional_baseline, EMOTIONS.join(", ")));
        }
        for (w, p) in &self.pronunciations {
            for s in p.split_whitespace() {
                let b = phonemes::base(&s.to_ascii_uppercase()).to_string();
                if !phonemes::VOWELS.contains(&b.as_str()) && !CONSONANTS.contains(&b.as_str()) {
                    return Err(format!("pronunciation of '{w}': '{s}' is not an ARPAbet phoneme"));
                }
            }
        }
        Ok(())
    }

    /// Speaking pitch in Hz.
    pub fn pitch_hz(&self) -> f32 {
        if self.pitch_base > 0.0 {
            return self.pitch_base;
        }
        let a = self.apparent_age;
        if a < 12.0 {
            return 280.0 - a * 4.0;
        }
        match self.timbre.as_str() {
            // women's voices fall with age; men's fall to middle age and rise a little after
            "feminine" => 215.0 - (a - 25.0).max(0.0) * 0.55,
            "masculine" => 125.0 - (a - 25.0).clamp(0.0, 30.0) * 0.3 + (a - 60.0).max(0.0) * 0.5,
            _ => 165.0 - (a - 25.0).max(0.0) * 0.35,
        }
    }

    pub fn formant_scale(&self) -> f32 {
        let a = self.apparent_age;
        if a < 12.0 {
            return 1.3;
        }
        let s = match self.timbre.as_str() {
            "feminine" => 1.17,
            "masculine" => 1.0,
            _ => 1.08,
        };
        if a > 60.0 { s * 0.98 } else { s }
    }
}

const CONSONANTS: &[&str] = &["B", "CH", "D", "DH", "F", "G", "HH", "JH", "K", "L", "M", "N", "NG", "P", "R", "S", "SH", "T", "TH", "V", "W", "Y", "Z", "ZH"];

pub const EMOTIONS: &[&str] = &["neutral", "happy", "sad", "angry", "afraid", "tender", "sarcastic", "tired", "excited", "surprised", "stern", "warm", "worried", "amused", "whisper", "composed"];

/// What an emotion does to a voice at full intensity.
#[derive(Clone, Copy, Debug)]
pub struct Emo {
    /// Semitones up or down.
    pub pitch: f32,
    pub range: f32,
    pub tempo: f32,
    pub energy: f32,
    pub breath: f32,
    pub rough: f32,
    pub jitter: f32,
    /// Stress: applies the profile's stress response.
    pub stress: bool,
}

pub fn emotion(name: &str) -> Option<Emo> {
    let e = |pitch, range, tempo, energy, breath, rough, jitter, stress| Emo { pitch, range, tempo, energy, breath, rough, jitter, stress };
    Some(match name {
        "neutral" => e(0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, false),
        "happy" => e(1.5, 1.35, 1.08, 1.15, 0.0, 0.0, 0.0, false),
        "sad" => e(-1.5, 0.6, 0.82, 0.75, 0.15, 0.0, 0.004, false),
        "angry" => e(1.0, 1.4, 1.1, 1.4, 0.0, 0.2, 0.004, true),
        "afraid" => e(2.5, 1.2, 1.18, 0.9, 0.12, 0.0, 0.012, true),
        "tender" => e(-0.5, 0.8, 0.88, 0.7, 0.2, 0.0, 0.0, false),
        "sarcastic" => e(0.0, 1.55, 0.92, 1.0, 0.0, 0.05, 0.0, false),
        "tired" => e(-1.5, 0.55, 0.8, 0.65, 0.18, 0.08, 0.004, false),
        "excited" => e(2.0, 1.5, 1.15, 1.3, 0.0, 0.0, 0.0, false),
        "surprised" => e(2.5, 1.6, 1.05, 1.2, 0.05, 0.0, 0.0, false),
        "stern" => e(-0.8, 0.8, 0.95, 1.15, 0.0, 0.05, 0.0, true),
        "warm" => e(-0.3, 1.1, 0.95, 0.9, 0.08, 0.0, 0.0, false),
        "worried" => e(1.0, 0.9, 1.05, 0.85, 0.1, 0.0, 0.008, true),
        "amused" => e(1.0, 1.3, 1.0, 1.05, 0.05, 0.0, 0.0, false),
        "whisper" => e(0.0, 0.5, 0.9, 0.45, 0.8, 0.0, 0.0, false),
        "composed" => e(-0.3, 0.85, 0.97, 1.0, 0.0, 0.0, 0.0, false),
        _ => return None,
    })
}

/// FNV-1a, stable across runs and platforms.
pub fn hash(parts: &[&str]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in p.bytes().chain([0xff]) {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

/// A timed performance of a line (no audio).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Performance {
    pub line: String,
    pub text: String,
    pub voice: String,
    pub take: u32,
    pub emotion: String,
    pub intensity: f32,
    /// synth, recording or tts
    pub source: String,
    pub duration: f32,
    pub words: Vec<WordTime>,
    pub phonemes: Vec<PhTime>,
    /// Pitch contour points (seconds, Hz).
    pub pitch: Vec<[f32; 2]>,
}

impl Performance {
    pub fn visemes(&self, fps: f32) -> Vec<[f32; 15]> {
        phonemes::viseme_frames(&self.phonemes, self.duration, fps)
    }

    /// Lowest and highest pitch targets.
    pub fn pitch_range(&self) -> (f32, f32) {
        let v: Vec<f32> = self.phonemes.iter().filter(|p| p.f0 > 0.0).map(|p| p.f0).collect();
        (v.iter().cloned().fold(f32::INFINITY, f32::min), v.iter().cloned().fold(0.0, f32::max))
    }
}

/// The voice of a profile under a direction.
pub fn synth_voice(p: &VoiceProfile, d: &Direction, take: u32) -> SynthVoice {
    let emo = blended(p, d);
    let stress = if emo.1 { d.intensity.clamp(0.0, 1.0) } else { 0.0 };
    let age = p.apparent_age;
    let old = ((age - 50.0) / 40.0).clamp(0.0, 1.0);
    SynthVoice {
        formant_scale: p.formant_scale(),
        breathiness: (p.texture.breathiness + emo.0.breath).clamp(0.0, 1.0),
        roughness: (p.texture.roughness + emo.0.rough + stress * p.stress_response.roughness).clamp(0.0, 1.0),
        nasality: p.texture.nasality,
        jitter: 0.006 + old * 0.012 + p.texture.roughness * 0.02 + emo.0.jitter,
        shimmer: 0.03 + old * 0.05 + p.texture.roughness * 0.08,
        seed: hash(&[&p.name, &take.to_string()]),
    }
}

/// The emotion of a direction, scaled by intensity (neutral lines lean to the profile's baseline), and
/// whether it is a stressed one.
fn blended(p: &VoiceProfile, d: &Direction) -> (Emo, bool) {
    let (name, k) = if d.emotion == "neutral" || d.emotion.is_empty() { (p.emotional_baseline.as_str(), p.baseline_intensity) } else { (d.emotion.as_str(), d.intensity) };
    let e = emotion(name).unwrap_or(emotion("neutral").unwrap());
    let k = k.clamp(0.0, 1.0);
    let l = |a: f32, n: f32| n + (a - n) * k;
    (Emo { pitch: l(e.pitch, 0.0), range: l(e.range, 1.0), tempo: l(e.tempo, 1.0), energy: l(e.energy, 1.0), breath: e.breath * k, rough: e.rough * k, jitter: e.jitter * k, stress: e.stress }, e.stress)
}

/// Time a line: words, phonemes, pauses, breaths and laughs, pitch targets and loudness.
pub fn plan(line_id: &str, text: &str, p: &VoiceProfile, d: &Direction, take: u32) -> Performance {
    let mut tokens = phonemes::tokenize(text);
    let cut = d.interruption.as_ref().map(|i| i.cut_at_word).unwrap_or(0);
    let cut_off = cut > 0 && cut < tokens.len();
    if cut_off {
        tokens.truncate(cut);
        if let Some(l) = tokens.last_mut() {
            l.punct = String::new();
        }
    }
    let (emo, stressed) = blended(p, d);
    let s = if stressed { d.intensity.clamp(0.0, 1.0) } else { 0.0 };
    let sr = &p.stress_response;
    let mut rng = synth::Rng::new(hash(&[line_id, text, &take.to_string()]));
    // takes differ a little in tempo, pitch and which syllables get the accents
    let take_tempo = if take == 0 { 1.0 } else { 1.0 + 0.05 * rng.signed() };
    let take_pitch = if take == 0 { 0.0 } else { 0.7 * rng.signed() };
    let tempo = (d.pace.clamp(0.25, 4.0) * emo.tempo * (1.0 + (sr.pace - 1.0) * s) * take_tempo).max(0.2);
    let emph: Vec<String> = d.emphasis.iter().map(|w| phonemes::normalize_word(w)).collect();
    let words_ph: Vec<Vec<String>> = tokens.iter().map(|t| phonemes::word_phonemes(&t.word, &p.pronunciations)).collect();
    let natural: f32 = words_ph.iter().flatten().map(|x| phonemes::inherent(x)).sum::<f32>().max(0.05);
    let nw = tokens.len().max(1) as f32;
    let wpm = p.pace_wpm.max(40.0);
    // proportional to 1/wpm (and 1/tempo) both ways: half from this line's own sounds, half from a fixed scale
    let scale = (0.5 * (nw * 60.0 / wpm * 0.85 / natural) + 0.5 * (1.15 * 160.0 / wpm)) / tempo;
    let base_f0 = p.pitch_hz() * 2f32.powf((d.pitch + emo.pitch + sr.pitch * s + take_pitch) / 12.0);
    let range = p.pitch_range * emo.range * (1.0 + (sr.range - 1.0) * s);
    let energy = emo.energy * (1.0 + (sr.energy - 1.0) * s);
    let mut phs: Vec<PhTime> = vec![];
    let mut words = vec![];
    let mut t = 0.0f32;
    let pause_scale = 1.0 / tempo.sqrt();
    let push_item = |phs: &mut Vec<PhTime>, t: &mut f32, p: &str, dur: f32| {
        phs.push(PhTime { p: p.into(), start: *t, end: *t + dur, word: -1, f0: 0.0, energy: 0.0 });
        *t += dur;
    };
    // phrases (for declination) end at punctuation
    let mut phrase_start_word = 0usize;
    for (wi, tok) in tokens.iter().enumerate() {
        if d.breaths.contains(&wi) {
            push_item(&mut phs, &mut t, "BR", 0.38 * pause_scale);
        }
        let ph = &words_ph[wi];
        let is_emph = emph.contains(&phonemes::normalize_word(&tok.word));
        let final_word = !tok.punct.is_empty() || wi + 1 == tokens.len();
        let last_vowel = ph.iter().rposition(|x| phonemes::is_vowel(x));
        let w_start = t;
        let function_word = ph.iter().filter(|x| phonemes::is_vowel(x)).count() <= 1 && tok.word.len() <= 3 && !is_emph;
        for (k, x) in ph.iter().enumerate() {
            let vowel = phonemes::is_vowel(x);
            let st = phonemes::stress_of(x);
            let mut dur = phonemes::inherent(x) * scale;
            if vowel {
                dur *= match st {
                    1 => 1.0,
                    2 => 0.85,
                    _ => 0.62,
                };
                if function_word {
                    dur *= 0.8;
                }
            }
            if is_emph {
                dur *= if vowel { 1.35 } else { 1.1 };
            }
            if final_word && last_vowel.is_some_and(|lv| k >= lv) && !(cut_off && wi + 1 == tokens.len()) {
                dur *= 1.3; // phrase-final lengthening
            }
            let voiced = phonemes::is_voiced(x);
            let mut e = energy * if vowel { if st >= 1 { 1.0 } else { 0.8 } } else { 0.9 };
            if is_emph {
                e *= 1.25;
            }
            phs.push(PhTime { p: x.clone(), start: t, end: t + dur, word: wi as i32, f0: if voiced { 1.0 } else { 0.0 }, energy: e.min(1.6) });
            t += dur;
        }
        words.push(WordTime { word: tok.display.clone(), start: w_start, end: t });
        // pitch targets of this phrase once it ends
        if final_word {
            let q = tok.punct == "?";
            let excl = tok.punct == "!";
            let phrase: Vec<usize> = phs.iter().enumerate().filter(|(_, x)| x.word >= phrase_start_word as i32 && x.word <= wi as i32).map(|(i, _)| i).collect();
            if let (Some(&a), Some(&b)) = (phrase.first(), phrase.last()) {
                let (t0, t1) = (phs[a].start, phs[b].end.max(phs[a].start + 1e-3));
                let last_stressed = phrase.iter().rev().find(|i| phonemes::stress_of(&phs[**i].p) == 1).copied();
                for &i in &phrase {
                    if phs[i].f0 <= 0.0 {
                        continue;
                    }
                    let mid = (phs[i].start + phs[i].end) * 0.5;
                    let u = (mid - t0) / (t1 - t0);
                    // declination: start a little high, fall through the phrase
                    let mut semi = range * (0.3 - 0.7 * u);
                    let wi2 = phs[i].word as usize;
                    let w_emph = emph.contains(&phonemes::normalize_word(&tokens[wi2].word));
                    let content = words_ph[wi2].iter().filter(|x| phonemes::is_vowel(x)).count() > 1 || tokens[wi2].word.len() > 3;
                    if phonemes::stress_of(&phs[i].p) == 1 {
                        let jitter = if take == 0 { 0.0 } else { 0.25 * rng.signed() };
                        if w_emph {
                            semi += range * (0.9 + jitter) + 2.0 * d.intensity.max(0.4);
                        } else if content {
                            semi += range * (0.4 + jitter);
                        }
                        if excl {
                            semi += range * 0.3;
                        }
                    }
                    if q && last_stressed.is_some_and(|ls| i >= ls) {
                        let ls = phs[last_stressed.unwrap()].start;
                        semi += range * (0.6 + 1.2 * ((mid - ls) / (t1 - ls).max(1e-3))) + 1.5;
                    }
                    phs[i].f0 = base_f0 * 2f32.powf(semi / 12.0);
                }
            }
            phrase_start_word = wi + 1;
        }
        let mut pause = if cut_off && wi + 1 == tokens.len() { 0.0 } else { phonemes::pause_after(&tok.punct) * pause_scale };
        if wi + 1 == tokens.len() {
            pause = 0.0;
        }
        for pz in d.pauses.iter().filter(|pz| pz.after_word == wi) {
            pause += pz.seconds.clamp(0.0, 10.0);
        }
        if pause > 0.0 {
            push_item(&mut phs, &mut t, "sil", pause);
        }
        for l in d.laughter.iter().filter(|l| l.after_word == wi) {
            let dur = l.seconds.clamp(0.2, 5.0);
            phs.push(PhTime { p: "LAUGH".into(), start: t, end: t + dur, word: -1, f0: base_f0 * 1.3, energy: energy * 0.8 });
            t += dur;
            push_item(&mut phs, &mut t, "sil", 0.12);
        }
    }
    // a short tail so the last sound decays (none when cut off mid-line)
    let duration = if cut_off { t } else { t + 0.06 };
    let pitch: Vec<[f32; 2]> = phs.iter().filter(|x| x.f0 > 0.0).map(|x| [(x.start + x.end) * 0.5, x.f0]).collect();
    Performance {
        line: line_id.into(),
        text: text.into(),
        voice: p.name.clone(),
        take,
        emotion: d.emotion.clone(),
        intensity: d.intensity,
        source: "synth".into(),
        duration,
        words,
        phonemes: phs,
        pitch,
    }
}

/// Synthesise a performance (mono, 48 kHz, exactly the timeline's length).
pub fn render(perf: &Performance, p: &VoiceProfile, d: &Direction) -> Vec<f32> {
    synth::render(&perf.phonemes, &perf.pitch, perf.duration, &synth_voice(p, d, perf.take))
}

// ------------------------------------------------------------------ recorded takes

/// Mono 48 kHz from interleaved samples at any rate.
pub fn to_mono_48k(data: &[f32], channels: usize, rate: f32) -> Vec<f32> {
    let ch = channels.max(1);
    let mono: Vec<f32> = data.chunks(ch).map(|c| c.iter().sum::<f32>() / ch as f32).collect();
    if (rate - synth::RATE as f32).abs() < 1.0 || mono.is_empty() {
        return mono;
    }
    let n = (mono.len() as f64 * synth::RATE as f64 / rate as f64).round() as usize;
    (0..n)
        .map(|i| {
            let x = i as f64 * rate as f64 / synth::RATE as f64;
            let j = x.floor() as usize;
            let u = (x - j as f64) as f32;
            let a = mono[j.min(mono.len() - 1)];
            let b = mono[(j + 1).min(mono.len() - 1)];
            a + (b - a) * u
        })
        .collect()
}

pub fn read_wav(path: &std::path::Path) -> Result<Vec<f32>, String> {
    let mut r = hound::WavReader::open(path).map_err(|e| format!("cannot open '{}': {e}", path.display()))?;
    let spec = r.spec();
    if r.duration() as u64 > 48_000 * 600 {
        return Err("recordings longer than 10 minutes are refused".into());
    }
    if !(1_000..=768_000).contains(&spec.sample_rate) {
        return Err(format!("'{}' has an impossible sample rate ({} Hz)", path.display(), spec.sample_rate));
    }
    let data: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(|s| s.map(|v| if v.is_finite() { v.clamp(-8.0, 8.0) } else { 0.0 })).collect::<Result<_, _>>().map_err(|e| e.to_string())?,
        hound::SampleFormat::Int => {
            let k = 1.0 / (1u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            r.samples::<i32>().map(|s| s.map(|v| v as f32 * k)).collect::<Result<_, _>>().map_err(|e| e.to_string())?
        }
    };
    Ok(to_mono_48k(&data, spec.channels as usize, spec.sample_rate as f32))
}

pub fn write_wav(path: &std::path::Path, mono: &[f32]) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let spec = hound::WavSpec { channels: 1, sample_rate: synth::RATE, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    for s in mono {
        w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16).map_err(|e| e.to_string())?;
    }
    w.finalize().map_err(|e| e.to_string())
}

/// Stretches of speech in a recording: (start, end) seconds, from a 10 ms energy envelope. Gaps shorter
/// than `min_gap` seconds do not split speech.
pub fn speech_segments(x: &[f32], min_gap: f32) -> Vec<(f32, f32)> {
    let hop = (synth::RATE / 100) as usize;
    let env: Vec<f32> = x.chunks(hop).map(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len().max(1) as f32).sqrt()).collect();
    if env.is_empty() {
        return vec![];
    }
    let mut sorted = env.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let floor = sorted[sorted.len() / 10];
    let peak = sorted[sorted.len() - 1];
    let thr = (floor * 3.0).max(peak * 0.06).max(1e-4);
    let mut segs: Vec<(usize, usize)> = vec![];
    let mut start = None;
    for (i, e) in env.iter().enumerate() {
        match (start, *e > thr) {
            (None, true) => start = Some(i),
            (Some(s), false) => {
                segs.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        segs.push((s, env.len()));
    }
    let gap = (min_gap * 100.0).round() as usize;
    let mut merged: Vec<(usize, usize)> = vec![];
    for s in segs {
        if let Some(l) = merged.last_mut()
            && s.0 - l.1 < gap {
                l.1 = s.1;
                continue;
            }
        merged.push(s);
    }
    // drop clicks shorter than 40 ms
    merged.retain(|s| s.1 - s.0 >= 4);
    merged.into_iter().map(|(a, b)| (a as f32 / 100.0, b as f32 / 100.0)).collect()
}

/// Align a line's words to a recording: speech stretches between pauses get whole words, chosen so the
/// share of expected speaking time in each matches its share of the audio (dynamic programming over where
/// the groups split), then words and phonemes within a stretch are spread by their expected lengths.
pub fn align(line_id: &str, text: &str, audio: &[f32], p: &VoiceProfile, d: &Direction, take: u32) -> Performance {
    let mut perf = plan(line_id, text, p, d, take);
    let duration = audio.len() as f32 / synth::RATE as f32;
    let n = perf.words.len();
    let mut segs = speech_segments(audio, 0.12);
    if segs.is_empty() {
        segs.push((0.0, duration));
    }
    // more pauses than words: join across the shortest gaps
    while segs.len() > n.max(1) {
        let k = (0..segs.len() - 1).min_by(|a, b| (segs[a + 1].0 - segs[*a].1).total_cmp(&(segs[b + 1].0 - segs[*b].1))).unwrap();
        segs[k].1 = segs[k + 1].1;
        segs.remove(k + 1);
    }
    let m = segs.len();
    let wlen: Vec<f32> = perf.words.iter().map(|w| (w.end - w.start).max(0.01)).collect();
    let total_w: f32 = wlen.iter().sum();
    let total_s: f32 = segs.iter().map(|s| s.1 - s.0).sum::<f32>().max(1e-3);
    let mut groups: Vec<(usize, usize)> = vec![];
    if n > 0 {
        // cost[j][i]: best for the first i words in the first j segments
        let mut pre = vec![0.0f32; n + 1];
        for i in 0..n {
            pre[i + 1] = pre[i] + wlen[i];
        }
        let inf = f32::INFINITY;
        let mut cost = vec![vec![inf; n + 1]; m + 1];
        let mut from = vec![vec![0usize; n + 1]; m + 1];
        cost[0][0] = 0.0;
        for j in 1..=m {
            let target = (segs[j - 1].1 - segs[j - 1].0) / total_s;
            for i in j..=n {
                for k in (j - 1)..i {
                    if cost[j - 1][k] == inf {
                        continue;
                    }
                    let share = (pre[i] - pre[k]) / total_w;
                    let c = cost[j - 1][k] + (share - target).powi(2);
                    if c < cost[j][i] {
                        cost[j][i] = c;
                        from[j][i] = k;
                    }
                }
            }
        }
        let mut i = n;
        for j in (1..=m).rev() {
            let k = from[j][i];
            groups.push((k, i));
            i = k;
        }
        groups.reverse();
    }
    // place words and their phonemes
    let mut phs: Vec<PhTime> = vec![];
    let mut words = vec![];
    let mut last_end = 0.0f32;
    for (g, (a, b)) in groups.iter().enumerate() {
        let (s0, s1) = segs[g];
        if s0 > last_end + 1e-3 {
            phs.push(PhTime { p: "sil".into(), start: last_end, end: s0, word: -1, f0: 0.0, energy: 0.0 });
        }
        let gw: f32 = wlen[*a..*b].iter().sum::<f32>().max(1e-3);
        let mut t = s0;
        for (wi, wl) in wlen.iter().enumerate().take(*b).skip(*a) {
            let w_dur = (s1 - s0) * wl / gw;
            let src: Vec<&PhTime> = perf.phonemes.iter().filter(|x| x.word == wi as i32).collect();
            let sum: f32 = src.iter().map(|x| x.end - x.start).sum::<f32>().max(1e-4);
            let w0 = t;
            for x in src {
                let dd = w_dur * (x.end - x.start) / sum;
                phs.push(PhTime { start: t, end: t + dd, ..x.clone() });
                t += dd;
            }
            words.push(WordTime { word: perf.words[wi].word.clone(), start: w0, end: w0 + w_dur });
            t = w0 + w_dur;
        }
        last_end = s1;
    }
    if duration > last_end + 1e-3 {
        phs.push(PhTime { p: "sil".into(), start: last_end, end: duration, word: -1, f0: 0.0, energy: 0.0 });
    }
    // pitch of the recording itself, where it is voiced
    let mut pitch = vec![];
    let win = 2048usize;
    let mut i = 0;
    while i + win < audio.len() {
        let f = synth::autocorr_pitch(&audio[i..i + win], synth::RATE as f32, 60.0, 500.0);
        if f > 0.0 {
            pitch.push([(i + win / 2) as f32 / synth::RATE as f32, f]);
        }
        i += win / 2;
    }
    perf.phonemes = phs;
    perf.words = words;
    perf.duration = duration;
    perf.pitch = pitch;
    perf.source = "recording".into();
    perf
}

// ------------------------------------------------------------------ an external TTS

/// The external TTS command, from the environment variable `AUTBOT_TTS_COMMAND` (never from a tool call,
/// so an agent cannot make the engine run a program). `{in}` is replaced by a JSON request file
/// ({text, profile, direction, out}), `{out}` by the .wav path it must write.
pub fn tts_command() -> Option<String> {
    std::env::var("AUTBOT_TTS_COMMAND").ok().filter(|s| !s.trim().is_empty())
}

/// Run the external TTS for a line; returns the mono 48 kHz audio.
pub fn run_tts(cmd: &str, text: &str, p: &VoiceProfile, d: &Direction, dir: &std::path::Path) -> Result<Vec<f32>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let id = hash(&[text, &p.name, &serde_json::to_string(d).unwrap_or_default()]);
    let inp = dir.join(format!("tts_{id:016x}.json"));
    let out = dir.join(format!("tts_{id:016x}.wav"));
    let req = serde_json::json!({"text": text, "profile": p, "direction": d, "out": out.display().to_string()});
    std::fs::write(&inp, req.to_string()).map_err(|e| e.to_string())?;
    let line = cmd.replace("{in}", &inp.display().to_string()).replace("{out}", &out.display().to_string());
    let mut c = std::process::Command::new(if cfg!(windows) { "cmd" } else { "sh" });
    c.args([if cfg!(windows) { "/C" } else { "-c" }, &line]);
    let o = crate::robust::output_within(&mut c, std::time::Duration::from_secs(120)).map_err(|e| format!("tts command: {e}"))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        return Err(format!("tts command failed ({}): {}", o.status, err.trim().lines().last().unwrap_or("it said nothing")));
    }
    read_wav(&out)
}

// ------------------------------------------------------------------ the line as a whole

/// A line ready to play: its performance and audio.
#[derive(Clone, Debug)]
pub struct Rendered {
    pub perf: Performance,
    pub audio: Arc<Vec<f32>>,
}

/// The cache key of a line's rendering: anything that changes the result changes the key.
pub fn line_key(l: &DialogueLine, p: &VoiceProfile) -> u64 {
    hash(&[&l.id, &l.text, &l.take.to_string(), &l.audio, &serde_json::to_string(&l.direction).unwrap_or_default(), &serde_json::to_string(p).unwrap_or_default()])
}

/// Time and voice one line. `audio_root` resolves a relative recording path.
pub fn render_line(l: &DialogueLine, p: &VoiceProfile, audio_root: &std::path::Path) -> Result<Rendered, String> {
    if !l.audio.is_empty() {
        let path = crate::agent::check_path(&l.audio, None)?;
        let path = if path.is_relative() && !path.exists() { audio_root.join(path) } else { path };
        let audio = read_wav(&path)?;
        let perf = align(&l.id, &l.text, &audio, p, &l.direction, l.take);
        return Ok(Rendered { perf, audio: Arc::new(audio) });
    }
    if let Some(cmd) = tts_command() {
        match run_tts(&cmd, &l.text, p, &l.direction, &audio_root.join("voices").join(".tts")) {
            Ok(audio) => {
                let mut perf = align(&l.id, &l.text, &audio, p, &l.direction, l.take);
                perf.source = "tts".into();
                return Ok(Rendered { perf, audio: Arc::new(audio) });
            }
            Err(e) => log::warn!("external TTS failed ({e}); using the built-in voice"),
        }
    }
    let perf = plan(&l.id, &l.text, p, &l.direction, l.take);
    let audio = render(&perf, p, &l.direction);
    Ok(Rendered { perf, audio: Arc::new(audio) })
}

/// Play a line's audio. THE ONE PLACE dialogue reaches the mixer: the dialogue bus of audio.rs (placed at
/// `position`, ducking music, ambience and effects; a higher priority cuts or waits for a lower line).
/// Returns the line's handle (`audio::dialogue_playing`, `audio::stop_dialogue`).
pub fn play_line_audio(e: &mut crate::engine::Engine, audio: Arc<Vec<f32>>, speaker: &str, position: Option<[f32; 3]>, priority: i32) -> Option<u64> {
    // dialogue bus: ducks music, ambience and effects; a higher-priority line cuts or waits for a lower one
    debug_assert_eq!(synth::RATE, 48_000);
    let mut req = crate::audio::DialogueRequest::buffer(audio, speaker, priority.clamp(0, 10) as u8);
    req.position = position.map(|p| [p[0] as f64, p[1] as f64, p[2] as f64]);
    crate::audio::play_dialogue(e, req).ok()
}
