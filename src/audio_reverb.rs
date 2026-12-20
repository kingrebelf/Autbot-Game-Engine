//! The reverb on the mixer's send bus: a stereo Freeverb-style network (eight
//! damped feedback combs and four series all-passes per channel, with a
//! pre-delay), whose parameters glide to new values so moving between rooms
//! crossfades the space instead of switching it.
//!
//! Runs on the audio thread: every buffer is allocated once, in `Reverb::new`.

#![allow(clippy::needless_range_loop)] // per-channel DSP reads clearest with indices

/// What a space sounds like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReverbParams {
    /// Seconds for the tail to fall by 60 dB (RT60), 0.1..12.
    pub decay: f32,
    /// Room size, 0.2..2: scales the delay lengths (echo density and colour).
    pub size: f32,
    /// 0..1: how quickly high frequencies die in the tail (soft rooms are high).
    pub damping: f32,
    /// 0..1: level of the reverb return.
    pub wet: f32,
    /// Seconds before the tail starts, 0..0.2 (large spaces have more).
    pub predelay: f32,
}

impl Default for ReverbParams {
    fn default() -> Self {
        preset("outdoor_open").unwrap()
    }
}

/// Built-in spaces: name, (decay, size, damping, wet, predelay).
pub const PRESETS: &[(&str, ReverbParams)] = &[
    ("outdoor_open", ReverbParams { decay: 0.6, size: 1.6, damping: 0.7, wet: 0.06, predelay: 0.06 }),
    ("forest", ReverbParams { decay: 1.1, size: 1.2, damping: 0.75, wet: 0.14, predelay: 0.03 }),
    ("street_canyon", ReverbParams { decay: 1.6, size: 1.4, damping: 0.35, wet: 0.2, predelay: 0.04 }),
    ("small_room", ReverbParams { decay: 0.4, size: 0.35, damping: 0.55, wet: 0.2, predelay: 0.004 }),
    ("bathroom", ReverbParams { decay: 1.1, size: 0.3, damping: 0.1, wet: 0.32, predelay: 0.002 }),
    ("hall", ReverbParams { decay: 2.4, size: 1.3, damping: 0.4, wet: 0.3, predelay: 0.025 }),
    ("cathedral", ReverbParams { decay: 6.5, size: 2.0, damping: 0.3, wet: 0.4, predelay: 0.06 }),
    ("cave", ReverbParams { decay: 3.5, size: 1.6, damping: 0.2, wet: 0.42, predelay: 0.035 }),
    ("tunnel", ReverbParams { decay: 2.8, size: 1.0, damping: 0.25, wet: 0.38, predelay: 0.015 }),
    ("garage", ReverbParams { decay: 1.8, size: 0.9, damping: 0.25, wet: 0.3, predelay: 0.01 }),
    ("car_interior", ReverbParams { decay: 0.15, size: 0.2, damping: 0.9, wet: 0.12, predelay: 0.0 }),
    ("underwater", ReverbParams { decay: 1.8, size: 0.8, damping: 0.95, wet: 0.35, predelay: 0.01 }),
];

pub fn preset(name: &str) -> Option<ReverbParams> {
    PRESETS.iter().find(|(n, _)| *n == name).map(|(_, p)| *p)
}

pub fn preset_names() -> Vec<&'static str> {
    PRESETS.iter().map(|(n, _)| *n).collect()
}

impl ReverbParams {
    pub fn clamped(self) -> Self {
        ReverbParams {
            decay: self.decay.clamp(0.1, 12.0),
            size: self.size.clamp(0.2, 2.0),
            damping: self.damping.clamp(0.0, 1.0),
            wet: self.wet.clamp(0.0, 1.0),
            predelay: self.predelay.clamp(0.0, 0.2),
        }
    }
    pub fn lerp(self, o: ReverbParams, t: f32) -> Self {
        if t >= 1.0 {
            return o;
        }
        let l = |a: f32, b: f32| a + (b - a) * t;
        ReverbParams { decay: l(self.decay, o.decay), size: l(self.size, o.size), damping: l(self.damping, o.damping), wet: l(self.wet, o.wet), predelay: l(self.predelay, o.predelay) }
    }
    pub fn to_json(self) -> serde_json::Value {
        let r = |x: f32| (x * 1000.0).round() / 1000.0;
        serde_json::json!({"decay": r(self.decay), "size": r(self.size), "damping": r(self.damping), "wet": r(self.wet), "predelay": r(self.predelay)})
    }
    /// Read from JSON, starting from `base` for any missing field.
    pub fn from_json(v: &serde_json::Value, base: ReverbParams) -> Self {
        let g = |k: &str, d: f32| v.get(k).and_then(|x| x.as_f64()).map(|x| x as f32).unwrap_or(d);
        ReverbParams { decay: g("decay", base.decay), size: g("size", base.size), damping: g("damping", base.damping), wet: g("wet", base.wet), predelay: g("predelay", base.predelay) }.clamped()
    }
}

// Freeverb's tunings at 44.1 kHz.
const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASSES: [usize; 4] = [556, 441, 341, 225];
const SPREAD: usize = 23;
const MAX_SIZE: f32 = 2.0;

struct Comb {
    buf: Vec<f32>,
    len: usize,
    i: usize,
    store: f32,
    fb: f32,
}

impl Comb {
    #[inline]
    fn run(&mut self, x: f32, damp: f32) -> f32 {
        let y = self.buf[self.i];
        self.store = y * (1.0 - damp) + self.store * damp;
        self.buf[self.i] = x + self.store * self.fb;
        self.i += 1;
        if self.i >= self.len {
            self.i = 0;
        }
        y
    }
}

struct Allpass {
    buf: Vec<f32>,
    len: usize,
    i: usize,
}

impl Allpass {
    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let b = self.buf[self.i];
        let y = b - x;
        self.buf[self.i] = x + b * 0.5;
        self.i += 1;
        if self.i >= self.len {
            self.i = 0;
        }
        y
    }
}

pub struct Reverb {
    sr: f32,
    combs: [Vec<Comb>; 2],
    allpasses: [Vec<Allpass>; 2],
    pre: Vec<f32>,
    pre_i: usize,
    /// what it sounds like now (gliding to `target`)
    pub cur: ReverbParams,
    pub target: ReverbParams,
    /// seconds for a change of space to be (about 63%) complete
    pub glide: f32,
}

impl Reverb {
    pub fn new(sr: f32) -> Self {
        let scale = sr / 44_100.0;
        let mk_combs = |off: usize| -> Vec<Comb> {
            COMBS
                .iter()
                .map(|&n| {
                    let cap = ((n + off) as f32 * scale * MAX_SIZE) as usize + 2;
                    Comb { buf: vec![0.0; cap], len: cap / 2, i: 0, store: 0.0, fb: 0.0 }
                })
                .collect()
        };
        let mk_ap = |off: usize| -> Vec<Allpass> {
            ALLPASSES
                .iter()
                .map(|&n| {
                    let len = ((n + off) as f32 * scale) as usize + 1;
                    Allpass { buf: vec![0.0; len], len, i: 0 }
                })
                .collect()
        };
        let p = ReverbParams::default();
        let mut r = Reverb {
            sr,
            combs: [mk_combs(0), mk_combs(SPREAD)],
            allpasses: [mk_ap(0), mk_ap(SPREAD)],
            pre: vec![0.0; (sr * 0.21) as usize + 1],
            pre_i: 0,
            cur: p,
            target: p,
            glide: 0.8,
        };
        r.apply();
        r
    }

    /// Jump straight to `p` (no glide).
    #[cfg(test)]
    pub fn set_now(&mut self, p: ReverbParams) {
        self.cur = p.clamped();
        self.target = self.cur;
        self.apply();
    }

    /// Glide the parameters towards the target; call once per block of `frames`.
    pub fn update(&mut self, frames: usize) {
        if self.cur == self.target {
            return;
        }
        let a = 1.0 - (-(frames as f32) / (self.glide.max(0.01) * self.sr)).exp();
        let mut c = self.cur.lerp(self.target, a);
        // snap when close, so `cur == target` again
        if (c.decay - self.target.decay).abs() < 1e-3 && (c.size - self.target.size).abs() < 1e-3 && (c.wet - self.target.wet).abs() < 1e-4 {
            c = self.target;
        }
        self.cur = c;
        self.apply();
    }

    fn apply(&mut self) {
        let scale = self.sr / 44_100.0;
        let p = self.cur;
        for (ch, combs) in self.combs.iter_mut().enumerate() {
            for (k, c) in combs.iter_mut().enumerate() {
                let len = (((COMBS[k] + ch * SPREAD) as f32) * scale * p.size).max(8.0) as usize;
                c.len = len.min(c.buf.len());
                if c.i >= c.len {
                    c.i = 0;
                }
                // feedback for a 60 dB fall in `decay` seconds
                c.fb = 10f32.powf(-3.0 * c.len as f32 / (self.sr * p.decay.max(0.05))).min(0.995);
            }
        }
    }

    /// One stereo sample in, the reverb's wet output out (already scaled by `wet`).
    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let p = self.cur;
        let x = (l + r) * 0.5 * 0.2; // Freeverb's fixed input gain
        let n = self.pre.len();
        let d = ((p.predelay * self.sr) as usize).min(n - 1);
        self.pre[self.pre_i] = x;
        let read = (self.pre_i + n - d) % n;
        let x = self.pre[read];
        self.pre_i = (self.pre_i + 1) % n;
        let damp = p.damping * 0.4 + 0.05;
        let mut out = [0.0f32; 2];
        for ch in 0..2 {
            let mut s = 0.0;
            for c in self.combs[ch].iter_mut() {
                s += c.run(x, damp);
            }
            for a in self.allpasses[ch].iter_mut() {
                s = a.run(s);
            }
            out[ch] = s;
        }
        (out[0] * p.wet * 3.0, out[1] * p.wet * 3.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seconds until the impulse response's envelope has fallen 30 dB below its peak.
    fn t30(name: &str) -> f32 {
        let sr = 48_000.0;
        let mut r = Reverb::new(sr);
        r.set_now(preset(name).unwrap());
        let n = (sr * 10.0) as usize;
        let mut env = Vec::with_capacity(n / 480);
        let mut acc = 0.0f32;
        for i in 0..n {
            let x = if i == 0 { 1.0 } else { 0.0 };
            let (l, rr) = r.process(x, x);
            acc += l * l + rr * rr;
            if i % 480 == 479 {
                env.push((acc / 960.0).sqrt());
                acc = 0.0;
            }
        }
        let peak = env.iter().cloned().fold(0.0, f32::max);
        let last = env.iter().rposition(|&e| e > peak * 10f32.powf(-30.0 / 20.0)).unwrap_or(0);
        last as f32 * 0.01
    }

    #[test]
    fn audio_reverb_cathedral_tail_is_longer_than_small_room() {
        let (small, cath) = (t30("small_room"), t30("cathedral"));
        assert!(cath > small * 4.0, "small_room {small} s, cathedral {cath} s");
        assert!(cath > 1.5 && small < 0.6, "small_room {small} s, cathedral {cath} s");
    }

    #[test]
    fn audio_reverb_glides_between_spaces() {
        let mut r = Reverb::new(48_000.0);
        r.set_now(preset("small_room").unwrap());
        r.target = preset("cathedral").unwrap();
        r.update(4800);
        assert!(r.cur.decay > 0.4 && r.cur.decay < 6.0, "{}", r.cur.decay);
        for _ in 0..200 {
            r.update(4800);
        }
        assert_eq!(r.cur, r.target);
    }

    #[test]
    fn audio_reverb_presets_are_valid() {
        for (n, p) in PRESETS {
            assert_eq!(*p, p.clamped(), "{n}");
        }
        assert_eq!(PRESETS.len(), 12);
    }
}
