//! The engine voice of the driven car: a procedural sound made from the tuning's sound curves
//! (`SoundProfile`: cylinders, layers of firing-frequency harmonics whose loudness follows rpm and load,
//! exhaust noise, crackle on lift-off, intake whine).
//!
//! `params` turns rpm and throttle into `EngineParams`; an `EngineSynth` glides to them so the pitch never
//! steps. The running engine voices every car through the audio engine's own synthesis (src/audio.rs,
//! `vehicle_engines`), so this synth is kept as the tuning's sound-curve model and its reference renderer
//! (tests, offline previews) until the audio engine reads tuning curves.
#![allow(dead_code)]

use super::tuning::{interp, SoundProfile};

pub const LAYERS: usize = 4;

/// One frame's target for the engine voice. Frequencies in Hz, gains 0..1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EngineParams {
    pub on: bool,
    /// (frequency, gain, roughness) per layer
    pub layers: [(f32, f32, f32); LAYERS],
    /// exhaust noise loudness, and its brightness (low-pass, Hz)
    pub noise: f32,
    pub noise_hz: f32,
    /// pops per second on lift-off
    pub crackle: f32,
    pub gain: f32,
}

/// Targets from rpm and load (throttle 0..1) for this profile.
pub fn params(p: &SoundProfile, rpm: f64, load: f64, volume: f32) -> EngineParams {
    let rpm = rpm.max(0.0);
    let firing = rpm / 60.0 * p.cylinders.max(1) as f64 / 2.0 * p.pitch;
    let mut layers = [(0.0f32, 0.0f32, 0.0f32); LAYERS];
    for (i, l) in p.layers.iter().take(LAYERS).enumerate() {
        let curve: Vec<(f64, f64)> = l.gain.iter().map(|g| (g[0], g[1])).collect();
        let g = interp(&curve, rpm) * (1.0 - l.load.clamp(0.0, 1.0) * (1.0 - load.clamp(0.0, 1.0)));
        layers[i] = ((firing * l.order) as f32, g.clamp(0.0, 2.0) as f32, l.roughness.clamp(0.0, 1.0) as f32);
    }
    let rev = (rpm / 7000.0).clamp(0.0, 1.5);
    EngineParams {
        on: rpm > 50.0,
        layers,
        noise: (p.exhaust * (0.25 + 0.75 * load) * (0.3 + rev)) as f32,
        noise_hz: (400.0 + 2500.0 * rev + p.intake * 2000.0 * load) as f32,
        crackle: if load < 0.05 && rpm > 3500.0 { (p.crackle * 12.0 * (rpm / 7000.0)) as f32 } else { 0.0 },
        gain: (p.volume as f32 * volume).clamp(0.0, 2.0),
    }
}

/// The mixer-side oscillator bank.
#[derive(Clone, Debug, Default)]
pub struct EngineSynth {
    target: EngineParams,
    cur: [(f32, f32); LAYERS],
    phase: [f32; LAYERS],
    noise: f32,
    lp: f32,
    gain: f32,
    rng: u32,
    pop: f32,
}

impl EngineSynth {
    pub fn new() -> EngineSynth {
        EngineSynth { rng: 0x9e37_79b9, ..Default::default() }
    }

    pub fn set(&mut self, p: EngineParams) {
        self.target = p;
    }

    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// One sample (mono).
    pub fn next(&mut self, sr: f32) -> f32 {
        let t = self.target;
        let glide = 1.0 - (-30.0 / sr).exp();
        let want_gain = if t.on { t.gain } else { 0.0 };
        self.gain += (want_gain - self.gain) * glide * 0.3;
        if self.gain < 1e-5 && !t.on {
            return 0.0;
        }
        let mut s = 0.0;
        for i in 0..LAYERS {
            let (f, g, rough) = t.layers[i];
            self.cur[i].0 += (f - self.cur[i].0) * glide;
            self.cur[i].1 += (g - self.cur[i].1) * glide;
            if self.cur[i].0 <= 1.0 || self.cur[i].0 > sr * 0.45 {
                continue;
            }
            self.phase[i] = (self.phase[i] + self.cur[i].0 / sr).fract();
            let ph = self.phase[i] * std::f32::consts::TAU;
            // a sine shaded towards a pulse with roughness: more harmonics, more growl
            let sine = ph.sin();
            let pulse = (sine * (1.0 + rough * 6.0)).tanh();
            s += self.cur[i].1 * (sine * (1.0 - rough) + pulse * rough);
        }
        // exhaust noise, low-passed
        let a = (std::f32::consts::TAU * t.noise_hz / sr).min(1.0);
        self.lp += (self.rand() - self.lp) * a;
        self.noise += (t.noise - self.noise) * glide;
        s += self.lp * self.noise * 1.5;
        // crackle: sparse pops
        if t.crackle > 0.0 && self.rand().abs() < t.crackle / sr {
            self.pop = 1.0;
        }
        if self.pop > 1e-3 {
            s += self.rand() * self.pop * 0.8;
            self.pop *= 0.995;
        }
        (s * 0.18 * self.gain).clamp(-1.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pitch_follows_rpm_and_load_adds_loudness() {
        let p = SoundProfile::default();
        let idle = params(&p, 800.0, 0.0, 1.0);
        let high = params(&p, 6000.0, 1.0, 1.0);
        // six cylinders: firing at rpm / 60 * 3
        assert!((idle.layers[1].0 - 40.0).abs() < 0.5, "{:?}", idle.layers);
        assert!(high.layers[1].0 > idle.layers[1].0 * 7.0);
        assert!(high.layers[1].1 > idle.layers[1].1);
        let off = params(&p, 6000.0, 0.0, 1.0);
        assert!(off.layers[2].1 < high.layers[2].1, "the whine is load");
        assert!(off.crackle > 0.0 && high.crackle == 0.0);
        // the synth makes sound and stays bounded
        let mut s = EngineSynth::new();
        s.set(high);
        let mut e = 0.0;
        for _ in 0..48_000 {
            let x = s.next(48_000.0);
            assert!(x.abs() <= 1.0);
            e += x * x;
        }
        assert!(e > 1.0, "audible: {e}");
    }
}
