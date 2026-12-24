//! Small building blocks shared by the synthesisers that run on the audio thread:
//! noise, filters, a cheap sine and slow random movement. Nothing here allocates.

use std::f32::consts::{PI, TAU};

/// The mixer renders in pieces of at most this many frames (1.3 ms): levels and filters move once a
/// piece, glided across it.
pub const BLOCK: usize = 64;

/// xorshift32 noise.
#[derive(Clone, Copy, Debug)]
pub struct Rng(pub u32);

impl Rng {
    /// Seeds that are close together give unrelated streams.
    pub fn new(seed: u32) -> Self {
        let mut x = seed.wrapping_add(0x9e37_79b9);
        x = (x ^ (x >> 16)).wrapping_mul(0x85eb_ca6b);
        x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
        Rng((x ^ (x >> 16)) | 1)
    }
    /// -1..1
    #[inline]
    pub fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x as i32 as f32 * (1.0 / 2_147_483_648.0)
    }
    /// 0..1
    #[inline]
    pub fn unit(&mut self) -> f32 {
        self.next() * 0.5 + 0.5
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }
    /// Time to the next event of a Poisson process with this many events a second.
    pub fn wait(&mut self, per_second: f32) -> f32 {
        -(self.unit().max(1e-6)).ln() / per_second.max(1e-4)
    }
}

/// Pink noise (Kellet's economy filter, about -3 dB an octave from 20 Hz up), roughly unit peak.
#[derive(Clone, Copy, Default)]
pub struct Pink {
    b: [f32; 3],
}
impl Pink {
    #[inline]
    pub fn run(&mut self, white: f32) -> f32 {
        self.b[0] = 0.99765 * self.b[0] + white * 0.099_046;
        self.b[1] = 0.963 * self.b[1] + white * 0.296_516_4;
        self.b[2] = 0.57 * self.b[2] + white * 1.052_691_3;
        (self.b[0] + self.b[1] + self.b[2] + white * 0.1848) * 0.25
    }
}

/// Coefficient of a one-pole low-pass (or of a glide with time constant 1 / (TAU fc)).
#[inline]
pub fn lp_a(fc: f32, sr: f32) -> f32 {
    1.0 - (-TAU * fc.clamp(0.0, sr * 0.45) / sr).exp()
}

/// Coefficient that moves about 63% of the way in `seconds`.
#[inline]
pub fn glide(seconds: f32, sr: f32) -> f32 {
    1.0 - (-1.0 / (seconds.max(1e-5) * sr)).exp()
}

#[derive(Clone, Copy, Default)]
pub struct Lp1 {
    pub a: f32,
    pub y: f32,
}
impl Lp1 {
    pub fn new(fc: f32, sr: f32) -> Self {
        Lp1 { a: lp_a(fc, sr), y: 0.0 }
    }
    pub fn set(&mut self, fc: f32, sr: f32) {
        self.a = lp_a(fc, sr);
    }
    #[inline]
    pub fn lp(&mut self, x: f32) -> f32 {
        self.y += self.a * (x - self.y);
        self.y
    }
    #[inline]
    pub fn hp(&mut self, x: f32) -> f32 {
        x - self.lp(x)
    }
}

/// Biquad, transposed direct form II (behaves well while its coefficients move).
#[derive(Clone, Copy, Default)]
pub struct Bq {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}
impl Bq {
    /// Band-pass with a peak gain of 1.
    pub fn bp(fc: f32, q: f32, sr: f32) -> Self {
        let mut b = Bq::default();
        b.set_bp(fc, q, sr);
        b
    }
    pub fn lp(fc: f32, q: f32, sr: f32) -> Self {
        let mut b = Bq::default();
        b.set_lp(fc, q, sr);
        b
    }
    fn wa(fc: f32, q: f32, sr: f32) -> (f32, f32) {
        let w = TAU * fc.clamp(5.0, sr * 0.46) / sr;
        (w.cos(), w.sin() / (2.0 * q.max(0.05)))
    }
    pub fn set_bp(&mut self, fc: f32, q: f32, sr: f32) {
        let (c, al) = Self::wa(fc, q, sr);
        let k = 1.0 / (1.0 + al);
        (self.b0, self.b1, self.b2) = (al * k, 0.0, -al * k);
        (self.a1, self.a2) = (-2.0 * c * k, (1.0 - al) * k);
    }
    pub fn set_lp(&mut self, fc: f32, q: f32, sr: f32) {
        let (c, al) = Self::wa(fc, q, sr);
        let k = 1.0 / (1.0 + al);
        self.b1 = (1.0 - c) * k;
        self.b0 = self.b1 * 0.5;
        self.b2 = self.b0;
        (self.a1, self.a2) = (-2.0 * c * k, (1.0 - al) * k);
    }
    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// sin(TAU x), any x: a polynomial good to about 0.02% (harmonics below -75 dB).
#[inline]
pub fn sin1(x: f32) -> f32 {
    let mut p = x - x.floor() - 0.5; // -0.5..0.5, sin is negated by the half-turn shift
    if p > 0.25 {
        p = 0.5 - p;
    } else if p < -0.25 {
        p = -0.5 - p;
    }
    let y = p * TAU;
    let y2 = y * y;
    -y * (1.0 + y2 * (-0.166_666_57 + y2 * (0.008_332_95 + y2 * -0.000_198_07)))
}

/// Correction that takes most of the aliasing out of a step of 2 at `t` (0..1) with increment `dt`.
#[inline]
pub fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// A band-limited falling-edge saw, -1..1, at phase `t` (0..1).
#[inline]
pub fn saw(t: f32, dt: f32) -> f32 {
    2.0 * t - 1.0 - blep(t, dt)
}

/// A random value 0..1 that wanders smoothly, stepped once per block of `dt` seconds.
#[derive(Clone, Copy)]
pub struct Wander {
    pub v: f32,
    s: f32,
    target: f32,
    t: f32,
}
impl Default for Wander {
    fn default() -> Self {
        Wander { v: 0.5, s: 0.5, target: 0.5, t: 0.0 }
    }
}
impl Wander {
    pub fn step(&mut self, rng: &mut Rng, rate_hz: f32, dt: f32) -> f32 {
        self.t -= dt;
        if self.t <= 0.0 {
            self.target = rng.unit();
            self.t = (0.4 + 1.2 * rng.unit()) / rate_hz;
        }
        // two poles: no corners in the movement
        let a = 1.0 - (-TAU * rate_hz * 0.8 * dt).exp();
        self.s += a * (self.target - self.s);
        self.v += a * (self.s - self.v);
        self.v
    }
}

/// A damped sine that is struck and rings (a raindrop, a pebble, a bubble, a shard).
#[derive(Clone, Copy, Default)]
pub struct Ping {
    y1: f32,
    y2: f32,
    c1: f32,
    c2: f32,
    pub l: f32,
    pub r: f32,
    pub left: u32,
    /// samples to wait first, so that strikes do not line up with the blocks
    pub wait: u32,
}
impl Ping {
    /// Strike it: `f` Hz, `decay` seconds to 1/e, gain per ear.
    pub fn strike(f: f32, decay: f32, l: f32, r: f32, sr: f32) -> Self {
        let w = TAU * f.clamp(20.0, sr * 0.42) / sr;
        let k = (-1.0 / (decay.max(1e-4) * sr)).exp();
        Ping { y1: 0.0, y2: -w.sin() / k, c1: 2.0 * k * w.cos(), c2: k * k, l, r, left: (decay * sr * 7.0) as u32 + 2, wait: 0 }
    }
    #[inline]
    pub fn run(&mut self) -> f32 {
        let y = self.c1 * self.y1 - self.c2 * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
    /// Strike `seconds` from now.
    pub fn after(mut self, seconds: f32, sr: f32) -> Self {
        self.wait = (seconds.max(0.0) * sr) as u32;
        self
    }
    /// The part of the next `n` samples it sounds in.
    #[inline]
    fn span(&mut self, n: usize) -> std::ops::Range<usize> {
        let from = (self.wait as usize).min(n);
        self.wait -= from as u32;
        let len = (n - from).min(self.left as usize);
        self.left -= len as u32;
        from..from + len
    }
    /// Add its next samples to both ears.
    pub fn add(&mut self, l: &mut [f32], r: &mut [f32]) {
        for i in self.span(l.len()) {
            let y = self.run();
            l[i] += y * self.l;
            r[i] += y * self.r;
        }
    }
    /// Add its next samples, with the left gain.
    pub fn add_mono(&mut self, out: &mut [f32]) {
        for i in self.span(out.len()) {
            out[i] += self.run() * self.l;
        }
    }
}

/// Equal-power gains for a pan of -1..1 (centre 0.707 each).
#[inline]
pub fn ep(pan: f32) -> (f32, f32) {
    let th = (pan.clamp(-1.0, 1.0) + 1.0) * PI * 0.25;
    (th.cos(), th.sin())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_prim_sine_is_accurate() {
        for i in 0..2000 {
            let x = i as f32 * 0.0137 - 9.0;
            assert!((sin1(x) - (x as f64 * std::f64::consts::TAU).sin() as f32).abs() < 1e-3, "{x}");
        }
    }

    #[test]
    fn audio_prim_ping_rings_at_its_frequency_and_dies() {
        let mut p = Ping::strike(1000.0, 0.02, 1.0, 1.0, 48_000.0);
        let v: Vec<f32> = (0..9600).map(|_| p.run()).collect();
        let peak = v.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.9 && peak < 1.01, "{peak}");
        let zc = v[..960].windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
        assert!((38..=41).contains(&zc), "{zc} crossings in 20 ms of 1 kHz");
        assert!(v[9000].abs() < 1e-3);
    }

    #[test]
    fn audio_prim_pink_noise_falls_three_db_an_octave() {
        let mut r = Rng::new(5);
        let mut p = Pink::default();
        let x: Vec<f32> = (0..96_000).map(|_| p.run(r.next())).collect();
        let band = |fc: f32| {
            let mut b = Bq::bp(fc, 1.4, 48_000.0);
            (x.iter().map(|v| b.run(*v).powi(2)).sum::<f32>() / x.len() as f32).sqrt()
        };
        // equal energy per octave
        let (a, b) = (band(200.0), band(3200.0));
        assert!((a / b).log2().abs() < 0.6, "{a} {b}");
    }
}
