//! Footsteps by surface and by shoe, synthesised.
//!
//! A step is two strikes (heel, then the ball of the foot) whose sharpness and
//! weight come from the shoe, shaped by the surface: its body noise, its
//! texture (gravel crunch, snow squeak, leaf crackle), its resonant modes (wood
//! boards, metal plate, tiles) and whether it is wet (mud, water).

use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Grass,
    Dirt,
    Gravel,
    Rock,
    Concrete,
    Asphalt,
    Tile,
    Wood,
    Metal,
    Carpet,
    Sand,
    Snow,
    Mud,
    Water,
    Leaves,
}

pub const SURFACES: &[&str] = &["grass", "dirt", "gravel", "rock", "concrete", "asphalt", "tile", "wood", "metal", "carpet", "sand", "snow", "mud", "water", "leaves"];
pub const ALL_SURFACES: [Surface; 15] = [
    Surface::Grass,
    Surface::Dirt,
    Surface::Gravel,
    Surface::Rock,
    Surface::Concrete,
    Surface::Asphalt,
    Surface::Tile,
    Surface::Wood,
    Surface::Metal,
    Surface::Carpet,
    Surface::Sand,
    Surface::Snow,
    Surface::Mud,
    Surface::Water,
    Surface::Leaves,
];

impl Surface {
    pub fn parse(s: &str) -> Option<Surface> {
        SURFACES.iter().position(|n| n.eq_ignore_ascii_case(s)).map(|i| ALL_SURFACES[i])
    }
    pub fn name(self) -> &'static str {
        SURFACES[ALL_SURFACES.iter().position(|x| *x == self).unwrap_or(0)]
    }
    /// The surface a material name suggests (an entity's `material` or `data.surface`).
    pub fn from_material(m: &str) -> Option<Surface> {
        let m = m.to_ascii_lowercase();
        if let Some(s) = Surface::parse(&m) {
            return Some(s);
        }
        Some(match m.as_str() {
            "stone" | "granite" | "marble" | "brick" => Surface::Concrete,
            "iron" | "steel" | "aluminium" | "aluminum" | "copper" | "gold" | "lead" | "titanium" => Surface::Metal,
            "oak" | "pine" | "plank" | "timber" | "bamboo" => Surface::Wood,
            "ice" => Surface::Tile,
            "rubber" | "cloth" | "fabric" | "wool" => Surface::Carpet,
            "soil" | "earth" | "clay" => Surface::Dirt,
            "glass" | "ceramic" | "porcelain" => Surface::Tile,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shoe {
    Barefoot,
    Sneaker,
    Boot,
    Heel,
    Dress,
}

pub const SHOES: &[&str] = &["barefoot", "sneaker", "boot", "heel", "dress_shoe"];
pub const ALL_SHOES: [Shoe; 5] = [Shoe::Barefoot, Shoe::Sneaker, Shoe::Boot, Shoe::Heel, Shoe::Dress];

impl Shoe {
    pub fn parse(s: &str) -> Option<Shoe> {
        let s = s.to_ascii_lowercase().replace([' ', '-'], "_");
        let s = match s.as_str() {
            "dress" | "dressshoe" | "oxford" | "leather" => "dress_shoe",
            "heels" | "high_heel" | "stiletto" => "heel",
            "boots" => "boot",
            "sneakers" | "trainer" | "trainers" | "shoe" | "shoes" => "sneaker",
            "none" | "bare" => "barefoot",
            o => o,
        }
        .to_string();
        SHOES.iter().position(|n| *n == s).map(|i| ALL_SHOES[i])
    }
    pub fn name(self) -> &'static str {
        SHOES[ALL_SHOES.iter().position(|x| *x == self).unwrap_or(0)]
    }
}

/// How a surface sounds.
#[derive(Clone, Copy)]
struct SurfaceModel {
    /// low-pass of the body noise (Hz) and its level
    body_fc: f32,
    body: f32,
    /// band of the texture noise, its Q, level, and how grainy (0 smooth .. 1 sparse crackle)
    tex_fc: f32,
    tex_q: f32,
    tex: f32,
    grain: f32,
    /// how long the texture lasts after each strike (s)
    tex_decay: f32,
    /// how much of the shoe's hard click the surface lets through (0 soft .. 1 hard)
    hard: f32,
    /// two resonant modes (Hz) and their ring time (s), level
    modes: [f32; 2],
    ring: f32,
    mode: f32,
    /// wet squelch / slosh
    wet: f32,
}

#[allow(clippy::too_many_arguments)]
const fn sm(body_fc: f32, body: f32, tex_fc: f32, tex_q: f32, tex: f32, grain: f32, tex_decay: f32, hard: f32, modes: [f32; 2], ring: f32, mode: f32, wet: f32) -> SurfaceModel {
    SurfaceModel { body_fc, body, tex_fc, tex_q, tex, grain, tex_decay, hard, modes, ring, mode, wet }
}

fn surface_model(s: Surface) -> SurfaceModel {
    match s {
        Surface::Grass => sm(700.0, 0.5, 3200.0, 0.8, 0.8, 0.0, 0.05, 0.1, [0.0, 0.0], 0.0, 0.0, 0.0),
        Surface::Dirt => sm(650.0, 1.0, 1400.0, 1.0, 0.25, 0.0, 0.03, 0.25, [0.0, 0.0], 0.0, 0.0, 0.0),
        Surface::Gravel => sm(900.0, 0.5, 2600.0, 1.2, 2.6, 0.85, 0.12, 0.35, [0.0, 0.0], 0.0, 0.0, 0.0),
        Surface::Rock => sm(900.0, 0.4, 1800.0, 2.0, 0.4, 0.3, 0.02, 0.9, [1500.0, 2900.0], 0.02, 0.5, 0.0),
        Surface::Concrete => sm(1000.0, 0.45, 2200.0, 1.2, 0.3, 0.0, 0.02, 1.0, [0.0, 0.0], 0.0, 0.0, 0.0),
        Surface::Asphalt => sm(800.0, 0.5, 1700.0, 1.0, 0.45, 0.5, 0.025, 0.8, [0.0, 0.0], 0.0, 0.0, 0.0),
        Surface::Tile => sm(1500.0, 0.3, 3000.0, 2.0, 0.2, 0.0, 0.01, 1.0, [1850.0, 3400.0], 0.035, 0.7, 0.0),
        Surface::Wood => sm(500.0, 0.6, 1200.0, 1.5, 0.15, 0.0, 0.02, 0.8, [190.0, 430.0], 0.06, 1.1, 0.0),
        Surface::Metal => sm(1200.0, 0.25, 4000.0, 2.0, 0.2, 0.0, 0.02, 1.0, [920.0, 2350.0], 0.35, 0.9, 0.0),
        Surface::Carpet => sm(260.0, 1.0, 900.0, 0.7, 0.1, 0.0, 0.02, 0.0, [0.0, 0.0], 0.0, 0.0, 0.0),
        Surface::Sand => sm(1200.0, 0.2, 4200.0, 0.7, 1.1, 0.4, 0.09, 0.0, [0.0, 0.0], 0.0, 0.0, 0.0),
        Surface::Snow => sm(900.0, 0.5, 1700.0, 1.5, 1.6, 0.92, 0.12, 0.0, [0.0, 0.0], 0.0, 0.0, 0.0),
        Surface::Mud => sm(380.0, 1.0, 700.0, 1.5, 0.3, 0.0, 0.15, 0.0, [0.0, 0.0], 0.0, 0.0, 1.0),
        Surface::Water => sm(1800.0, 0.6, 1100.0, 0.8, 0.5, 0.0, 0.2, 0.0, [0.0, 0.0], 0.0, 0.0, 0.7),
        Surface::Leaves => sm(1000.0, 0.3, 5200.0, 1.0, 2.2, 0.8, 0.1, 0.05, [0.0, 0.0], 0.0, 0.0, 0.0),
    }
}

/// How a shoe strikes.
#[derive(Clone, Copy)]
struct ShoeModel {
    /// 0 soft .. 1 hard: attack/decay of the strike and how bright its click is
    hardness: f32,
    /// seconds between the heel and the ball of the foot
    gap: f32,
    heel: f32,
    toe: f32,
    /// low thump (weight)
    thump: f32,
    /// centre of the click (Hz)
    click_fc: f32,
}

fn shoe_model(s: Shoe) -> ShoeModel {
    match s {
        Shoe::Barefoot => ShoeModel { hardness: 0.05, gap: 0.05, heel: 0.8, toe: 0.6, thump: 0.7, click_fc: 700.0 },
        Shoe::Sneaker => ShoeModel { hardness: 0.3, gap: 0.07, heel: 0.9, toe: 0.6, thump: 0.7, click_fc: 1500.0 },
        Shoe::Boot => ShoeModel { hardness: 0.6, gap: 0.09, heel: 1.0, toe: 0.8, thump: 1.4, click_fc: 900.0 },
        Shoe::Heel => ShoeModel { hardness: 1.0, gap: 0.12, heel: 1.1, toe: 0.35, thump: 0.25, click_fc: 3800.0 },
        Shoe::Dress => ShoeModel { hardness: 0.85, gap: 0.1, heel: 1.0, toe: 0.7, thump: 0.5, click_fc: 2500.0 },
    }
}

#[derive(Clone, Copy, Default)]
struct Biquad {
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
    b0: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Biquad {
    /// constant-peak band-pass
    fn bandpass(fc: f32, q: f32, sr: f32) -> Self {
        let w = TAU * fc.clamp(10.0, sr * 0.45) / sr;
        let alpha = w.sin() / (2.0 * q.max(0.1));
        let a0 = 1.0 + alpha;
        Biquad { b0: alpha / a0, b2: -alpha / a0, a1: -2.0 * w.cos() / a0, a2: (1.0 - alpha) / a0, ..Default::default() }
    }
    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

#[derive(Clone, Copy)]
struct Lp {
    a: f32,
    y: f32,
}
impl Lp {
    fn new(fc: f32, sr: f32) -> Self {
        Lp { a: 1.0 - (-TAU * fc.clamp(1.0, sr * 0.45) / sr).exp(), y: 0.0 }
    }
    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        self.y += self.a * (x - self.y);
        self.y
    }
}

/// One footstep being played.
pub struct Footstep {
    s: SurfaceModel,
    h: ShoeModel,
    t: f32,
    rng: u32,
    click: Biquad,
    tex: Biquad,
    mode: [Biquad; 2],
    body: Lp,
    thump: Lp,
    wet_lp: Lp,
    bubble: f32,
    vary: f32,
    pub dur: f32,
}

impl Footstep {
    /// `vary` 0..1 changes the detail so repeated steps are not identical.
    pub fn new(surface: Surface, shoe: Shoe, vary: f32, seed: u32, sr: f32) -> Self {
        let s = surface_model(surface);
        let h = shoe_model(shoe);
        let v = 0.92 + 0.16 * vary;
        let q_mode = |f: f32| (f * s.ring * 3.0).clamp(2.0, 400.0);
        let dur = h.gap + (s.tex_decay * 6.0).max(s.ring * 5.0).max(0.12) + s.wet * 0.25;
        Footstep {
            s,
            h,
            t: 0.0,
            rng: seed | 1,
            click: Biquad::bandpass(h.click_fc * v, 1.4 + h.hardness * 2.0, sr),
            tex: Biquad::bandpass(s.tex_fc * v, s.tex_q, sr),
            mode: [Biquad::bandpass(s.modes[0].max(20.0) * v, q_mode(s.modes[0]), sr), Biquad::bandpass(s.modes[1].max(20.0) * v, q_mode(s.modes[1]), sr)],
            body: Lp::new(s.body_fc * v, sr),
            thump: Lp::new(90.0 + 160.0 * s.hard, sr),
            wet_lp: Lp::new(900.0, sr),
            bubble: 0.0,
            vary,
            dur,
        }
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

    #[cfg(test)]
    pub fn done(&self) -> bool {
        self.t >= self.dur
    }

    /// The strike envelope `t` seconds after a strike (0 before it).
    #[inline]
    fn strike(&self, t: f32) -> f32 {
        if t < 0.0 {
            return 0.0;
        }
        let a = 0.0006 + (1.0 - self.h.hardness) * 0.006;
        let d = 0.004 + (1.0 - self.h.hardness) * 0.022 + (1.0 - self.s.hard) * 0.02;
        (t / a).min(1.0) * (-(t - a).max(0.0) / d).exp()
    }

    pub fn next(&mut self, sr: f32) -> f32 {
        let t = self.t;
        self.t += 1.0 / sr;
        let (s, h) = (self.s, self.h);
        let toe_t = t - h.gap;
        let e = self.strike(t) * h.heel + self.strike(toe_t) * h.toe;
        // texture lasts longer than the strike (gravel settling, snow compressing)
        let te = |x: f32| if x < 0.0 { 0.0 } else { (x / 0.004).min(1.0) * (-x / s.tex_decay.max(0.005)).exp() };
        let tenv = te(t) * h.heel + te(toe_t) * h.toe * 0.8;
        let n = self.noise();
        // the shoe: a click (let through by hard surfaces) and a thump (weight)
        let ex = n * e;
        let click = self.click.run(ex) * h.hardness * s.hard * 3.0;
        let thump = self.thump.run(ex) * h.thump * (0.5 + s.hard) * 2.0;
        // the surface's own sound
        let body = self.body.run(n) * e * s.body * (0.6 + 0.4 * (1.0 - h.hardness));
        let g = if s.grain > 0.0 {
            let r = self.noise() * 0.5 + 0.5;
            if r > s.grain { 1.0 / (1.0 - s.grain).max(0.05).sqrt() } else { 0.0 }
        } else {
            1.0
        };
        let tex = self.tex.run(n * g) * tenv * s.tex * (0.7 + 0.3 * h.thump.min(1.0));
        let modes = if s.mode > 0.0 { (self.mode[0].run(ex) + self.mode[1].run(ex) * 0.6) * s.mode * (0.4 + h.hardness) * 4.0 } else { 0.0 };
        let wet = if s.wet > 0.0 {
            let w = (te(t - 0.01) + te(toe_t) * 0.6) * s.wet;
            self.bubble += TAU * (180.0 + 500.0 * (t / self.dur) + 120.0 * self.vary) / sr;
            (self.wet_lp.run(n) * 1.5 + self.bubble.sin() * 0.25) * w
        } else {
            0.0
        };
        (click + thump + body + tex + modes + wet) * 0.9
    }
}

#[cfg(test)]
pub(crate) fn render_step(surface: Surface, shoe: Shoe, seed: u32) -> Vec<f32> {
    let sr = 48_000.0;
    let mut f = Footstep::new(surface, shoe, 0.5, seed, sr);
    let mut v = vec![];
    while !f.done() {
        v.push(f.next(sr));
    }
    v
}

/// Spectral centroid (Hz) of a signal, by DFT over 64 bands up to 12 kHz.
#[cfg(test)]
pub(crate) fn centroid(x: &[f32], sr: f32) -> f32 {
    let (mut num, mut den) = (0.0f64, 0.0f64);
    for k in 1..=96 {
        let f = k as f64 * 125.0;
        let w = std::f64::consts::TAU * f / sr as f64;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        let (c, sn) = (w.cos(), w.sin());
        let (mut pr, mut pi) = (1.0f64, 0.0f64);
        for s in x.iter() {
            re += *s as f64 * pr;
            im += *s as f64 * pi;
            let r = pr * c - pi * sn;
            pi = pr * sn + pi * c;
            pr = r;
        }
        let p = re * re + im * im;
        num += f * p;
        den += p;
    }
    (num / den.max(1e-20)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_footstep_names_round_trip() {
        for s in ALL_SURFACES {
            assert_eq!(Surface::parse(s.name()), Some(s));
        }
        for s in ALL_SHOES {
            assert_eq!(Shoe::parse(s.name()), Some(s));
        }
        assert_eq!(Shoe::parse("high heel"), Some(Shoe::Heel));
        assert_eq!(Surface::from_material("steel"), Some(Surface::Metal));
    }

    #[test]
    fn audio_footstep_surfaces_differ_in_spectral_centroid() {
        let c: Vec<(Surface, f32)> = ALL_SURFACES.iter().map(|&s| (s, centroid(&render_step(s, Shoe::Sneaker, 7), 48_000.0))).collect();
        for (s, x) in &c {
            let pcm = render_step(*s, Shoe::Sneaker, 7);
            assert!(pcm.iter().all(|v| v.is_finite()) && pcm.iter().any(|v| v.abs() > 1e-3), "{s:?} silent");
            assert!(*x > 50.0, "{s:?} {x}");
        }
        let get = |s: Surface| c.iter().find(|x| x.0 == s).unwrap().1;
        assert!(get(Surface::Metal) > get(Surface::Carpet) * 2.0, "{c:?}");
        assert!(get(Surface::Leaves) > get(Surface::Mud) * 2.0, "{c:?}");
        assert!(get(Surface::Gravel) > get(Surface::Dirt), "{c:?}");
        assert!(get(Surface::Tile) > get(Surface::Wood), "{c:?}");
        // most pairs are clearly different
        let mut distinct = 0;
        let mut total = 0;
        for i in 0..c.len() {
            for j in i + 1..c.len() {
                total += 1;
                if (c[i].1 / c[j].1 - 1.0).abs() > 0.03 {
                    distinct += 1;
                }
            }
        }
        assert!(distinct as f32 >= total as f32 * 0.9, "{distinct}/{total}: {c:?}");
    }

    #[test]
    fn audio_footstep_shoes_differ() {
        let c: Vec<(Shoe, f32, f32)> = ALL_SHOES
            .iter()
            .map(|&h| {
                let pcm = render_step(Surface::Concrete, h, 3);
                let lp = pcm.len() as f32 / 48_000.0;
                (h, centroid(&pcm, 48_000.0), lp)
            })
            .collect();
        let get = |h: Shoe| c.iter().find(|x| x.0 == h).unwrap().1;
        assert!(get(Shoe::Heel) > get(Shoe::Barefoot) * 1.5, "{c:?}");
        assert!(get(Shoe::Dress) > get(Shoe::Sneaker), "{c:?}");
        assert!(get(Shoe::Heel) > get(Shoe::Boot), "{c:?}");
        for i in 0..c.len() {
            for j in i + 1..c.len() {
                assert!((c[i].1 / c[j].1 - 1.0).abs() > 0.03, "{:?} vs {:?}: {c:?}", c[i].0, c[j].0);
            }
        }
    }
}
