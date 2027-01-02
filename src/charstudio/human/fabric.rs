//! What clothes are made of, and the pictures of their making.
//!
//! `Stuff` is what the renderer needs to draw a cloth or a leather from close by: the kind (its threads, stitches or
//! grain are made in shaders/entity.wgsl `cloth_close`, sharp at any distance) and the pattern in it. A garment's
//! seams, stitching, pockets, creases and wear are painted here in code, once per kind of garment: `cut_<kind>` (a grey
//! that multiplies the dye) and `cut_<kind>_n` (their relief). Patterns are laid out on the neutral body (cut.rs), so
//! one picture serves everybody.

use super::tailor::{Sheet, LEGS, LONG, TOPS};

/// Kinds of stuff, by their number in the shader.
pub const STUFFS: &[(&str, u32)] = &[
    ("cotton", 1), ("twill", 2), ("denim", 3), ("jersey", 4), ("knit", 5), ("wool", 6), ("leather", 7), ("satin", 8), ("corduroy", 9), ("linen", 10), ("suede", 11),
];
/// Patterns, by theirs ("denim" and "knit" of older profiles are stuffs, not patterns).
pub const WEAVES: &[(&str, u32)] = &[
    ("plain", 0), ("stripes", 1), ("check", 2), ("pinstripe", 3), ("breton", 4), ("tartan", 5), ("herringbone", 6), ("dots", 7), ("floral", 8), ("windowpane", 9), ("fairisle", 10),
    // (11 to 16 have their place on the garment: a chest, a sleeve)
    ("print", 11), ("chest_band", 12), ("contrast_sleeves", 13), ("colour_block", 14), ("side_stripes", 15), ("tipped", 16), ("marl", 17), ("camo", 18), ("quilted", 19),
];

/// What a piece is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stuff {
    pub kind: u32,
    pub pattern: u32,
    /// which of a pattern's designs (entity.wgsl `chest_print`: what is printed, and which word or number); without
    /// a print, what it is worn as (`worn_as`)
    pub design: u32,
    pub second: [f32; 3],
    /// metres one picture (uv 0..1) spans
    pub span: [f32; 2],
}

/// Added to what a garment is `worn_as` for the skirt of a dress: it has no picture of its own, so its tint is the bodice's times the mean of that
/// one's picture (pack.rs `mean_color`), and both must take the same new dye.
pub const BELOW: u32 = 4;

/// What a garment is `worn_as` that keeps the colour it has, whoever wears it.
pub const AS_IT_IS: u32 = 16;

/// What a garment is worn as, for the dyes of people who share a body (entity.wgsl `redye`): 1 a jacket or coat over
/// something else, 2 a part of a suit, jacket and trousers of one cloth, 8 what covers the whole person (a robe, a dress):
/// its colour is the last four bits of their own number, so that who gives the numbers out can keep neighbours apart.
pub fn worn_as(g: &super::profile::Garment, all: &[super::profile::Garment]) -> u32 {
    let slot = |g: &super::profile::Garment| super::profile::slot(&g.kind);
    let suit = all.iter().find(|x| x.kind == "suit").filter(|s| all.iter().any(|x| slot(x) == "legs" && x.color == s.color));
    match slot(g) {
        "outer" | "legs" if suit.is_some_and(|s| s.color == g.color) => 2,
        "outer" => 1,
        // (black or navy: in the pale dyes of chinos they were legs of plaster)
        _ if g.kind == "leggings" => AS_IT_IS,
        "dress" => 8,
        _ => 0,
    }
}

impl Stuff {
    pub fn new(kind: &str, pattern: &str, second: [f32; 3], span: [f32; 2]) -> Stuff {
        let f = |l: &[(&str, u32)], n: &str, d| l.iter().find(|x| x.0 == n).map_or(d, |x| x.1);
        Stuff { kind: f(STUFFS, kind, 1), pattern: f(WEAVES, pattern, 0), design: 0, second, span }
    }
    pub fn name(&self) -> &'static str {
        STUFFS.iter().find(|x| x.1 == self.kind).map_or("cotton", |x| x.0)
    }
    /// As the renderer takes it (entity.wgsl `cloth_close`): four numbers, the second colour as square roots in 24 bits.
    pub fn packed(&self) -> [f32; 4] {
        let c = self.second.map(|x| (x.clamp(0.0, 1.0).sqrt() * 255.0).round() as u32);
        [(self.kind + 16 * self.pattern + 1024 * (self.design & 63)) as f32, self.span[0], self.span[1], ((c[0] << 16) + (c[1] << 8) + c[2]) as f32]
    }
    /// How rough it is, and how much light its fuzz catches at the rim (a share of its colour, and its roughness).
    pub fn surface(&self) -> (f32, f32, f32) {
        match self.name() {
            "cotton" => (0.90, 0.14, 0.55),
            "twill" => (0.80, 0.28, 0.5),
            "denim" => (0.86, 0.22, 0.6),
            "jersey" => (0.92, 0.25, 0.58),
            "knit" => (0.94, 0.75, 0.6),
            "wool" => (0.93, 0.65, 0.55),
            "leather" => (0.50, 0.0, 0.5),
            "satin" => (0.56, 0.30, 0.4),
            "corduroy" => (0.90, 0.8, 0.45),
            "suede" => (0.92, 0.7, 0.45),
            _ => (0.90, 0.25, 0.6),
        }
    }
    /// How stiffly it bends (drape.rs `Hand`).
    pub fn stiff(&self) -> f32 {
        match self.name() {
            "satin" => 0.10,
            "cotton" => 0.26,
            "jersey" => 0.20,
            "linen" => 0.34,
            "twill" => 0.36,
            "knit" => 0.42,
            "corduroy" => 0.5,
            "wool" => 0.5,
            "denim" => 0.55,
            _ => 0.75,
        }
    }
}

/// A picture being painted, in decimetres of pattern: a grey and a height (millimetres).
struct Canvas {
    w: usize,
    h: usize,
    s: Sheet,
    grey: Vec<f32>,
    high: Vec<f32>,
}

pub(super) fn rnd(x: i32, y: i32, s: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ s.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / 16_777_216.0
}
fn noise(x: f32, y: f32, s: u32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let f = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (f(x - i), f(y - j));
    let (i, j) = (i as i32, j as i32);
    let g = |a, b| rnd(i + a, j + b, s) * 2.0 - 1.0;
    (g(0, 0) * (1.0 - u) + g(1, 0) * u) * (1.0 - v) + (g(0, 1) * (1.0 - u) + g(1, 1) * u) * v
}
fn sm(a: f32, b: f32, x: f32) -> f32 {
    super::rig::sstep(a, b, x)
}

impl Canvas {
    fn new(s: Sheet, w: usize, h: usize) -> Canvas {
        Canvas { w, h, s, grey: vec![1.0; w * h], high: vec![0.0; w * h] }
    }
    fn per(&self) -> f32 {
        self.w as f32 / self.s.w
    }
    /// Every texel within `r` of the box between two corners (sheet decimetres from the top left).
    fn over(&mut self, lo: [f32; 2], hi: [f32; 2], mut f: impl FnMut(f32, f32, &mut f32, &mut f32)) {
        let k = self.per();
        let (x0, x1) = ((lo[0] * k).max(0.0) as usize, ((hi[0] * k).ceil().max(0.0) as usize).min(self.w));
        let (y0, y1) = ((lo[1] * k).max(0.0) as usize, ((hi[1] * k).ceil().max(0.0) as usize).min(self.h));
        for y in y0..y1 {
            for x in x0..x1 {
                let i = y * self.w + x;
                f((x as f32 + 0.5) / k, (y as f32 + 0.5) / k, &mut self.grey[i], &mut self.high[i]);
            }
        }
    }
    /// Along a line of points: `f(distance across (signed), length along, grey, height)` within `r`.
    fn line(&mut self, p: &[[f32; 2]], r: f32, f: impl Fn(f32, f32, &mut f32, &mut f32)) {
        let mut run = 0.0;
        for q in p.windows(2) {
            let (a, b) = (q[0], q[1]);
            let d = [b[0] - a[0], b[1] - a[1]];
            let l = d[0].hypot(d[1]).max(1e-6);
            let (dx, dy) = (d[0] / l, d[1] / l);
            self.over([a[0].min(b[0]) - r, a[1].min(b[1]) - r], [a[0].max(b[0]) + r, a[1].max(b[1]) + r], |x, y, g, h| {
                let (px, py) = (x - a[0], y - a[1]);
                let t = px * dx + py * dy;
                if t >= 0.0 && t < l {
                    let c = py * dx - px * dy;
                    if c.abs() < r {
                        f(c, run + t, g, h);
                    }
                }
            });
            run += l;
        }
    }
    /// A seam: two edges sewn together, one side pressed over the other, puckered along the thread.
    fn seam(&mut self, p: &[[f32; 2]]) {
        self.seam_of(p, 1.0);
    }
    /// The same, `k` as dark and as thick: cloth sewn by hand and never pressed open lies flatter.
    fn seam_of(&mut self, p: &[[f32; 2]], k: f32) {
        self.line(p, 0.22, |c, t, g, h| {
            *g *= 1.0 - k * (0.42 * (-(c / 0.008).powi(2)).exp() + 0.17 * (-(c / 0.06).powi(2)).exp());
            *h += k * 0.5 * sm(-0.012, 0.012, c) * (1.0 - sm(0.05, 0.10, c)) - k * 0.35 * (-(c / 0.010).powi(2)).exp();
            // (the thread draws the cloth together)
            *h += 0.16 * noise(t * 9.0, 3.0, 71) * (-(c / 0.10).powi(2)).exp();
        });
    }
    /// The seam on top of a shoulder: cloth lies flat there and the picture is drawn out wide, so that a seam as thick as
    /// the others stood up as a plank with square ends. It comes and goes softly.
    fn shoulder_seam(&mut self, u: f32, from: f32, to: f32) {
        self.line(&[[u, from], [u, to]], 0.10, |c, t, g, h| {
            let k = sm(0.0, 0.25, t) * sm(0.0, 0.25, (to - from).abs() - t);
            *g *= 1.0 - k * (0.30 * (-(c / 0.008).powi(2)).exp() + 0.08 * (-(c / 0.03).powi(2)).exp());
            *h -= 0.30 * k * (-(c / 0.012).powi(2)).exp();
        });
    }
    /// A row of stitches: thread lying in little dents. `tone`: the thread against the cloth.
    fn stitch(&mut self, p: &[[f32; 2]], tone: f32) {
        self.line(p, 0.05, |c, t, g, h| {
            let s = (t / 0.032).fract();
            let on = sm(0.12, 0.22, s) * (1.0 - sm(0.80, 0.92, s));
            let k = (-(c / 0.0055).powi(2)).exp();
            // (the dent it lies in, and the shade of the ridge it draws up: seen when the thread itself is not)
            *g *= 1.0 - 0.20 * (-(c / 0.016).powi(2)).exp() - 0.07 * (-(c / 0.05).powi(2)).exp();
            *g = *g * (1.0 - k * on * 0.9) + tone * k * on * 0.9;
            *h += 0.32 * k * on - 0.28 * (-(c / 0.016).powi(2)).exp();
        });
    }
    /// A hem or a band folded over and sewn down: thicker as far as the stitching. `d` = which side of the line.
    fn fold(&mut self, p: &[[f32; 2]], width: f32, d: f32) {
        self.line(p, width + 0.05, |c, t, g, h| {
            let c = c * d;
            if c > 0.0 {
                *h += 0.55 * (1.0 - sm(width - 0.02, width + 0.01, c));
            }
            *h += 0.20 * noise(t * 6.0 + c * 5.0, 9.0, 72) * sm(0.0, width, c.max(0.0)) * (1.0 - sm(width, width + 0.05, c));
            *g *= 1.0 - 0.18 * (-((c - width) / 0.035).powi(2)).exp();
        });
    }
    /// Ribbing (welts, cuffs) in a box.
    fn ribs(&mut self, lo: [f32; 2], hi: [f32; 2], period: f32) {
        self.over(lo, hi, |x, _, g, h| {
            let c = (x / period * std::f32::consts::TAU).cos();
            *h += 0.55 * c.max(-0.6);
            *g *= 0.90 + 0.10 * c;
        });
        for y in [lo[1], hi[1]] {
            self.line(&[[lo[0], y], [hi[0], y]], 0.06, |c, _, g, h| {
                *g *= 1.0 - 0.22 * (-(c / 0.012).powi(2)).exp();
                *h -= 0.5 * (-(c / 0.014).powi(2)).exp();
            });
        }
    }
    /// Creases that cloth keeps where a joint bends it: `n` of them fanned round `at`, each `len` long, `turn` the angle
    /// they run at. Finer than the folds of the mesh.
    fn creases(&mut self, at: [f32; 2], n: usize, step: f32, len: f32, turn: f32, amp: f32, seed: u32) {
        self.folds(at, n, step, len, turn, amp, 1.0, seed);
    }
    /// The same, `wide` times as wide: the folds that legs of cloth fall in, deep enough to lie in their own shade.
    #[allow(clippy::too_many_arguments)]
    fn folds(&mut self, at: [f32; 2], n: usize, step: f32, len: f32, turn: f32, amp: f32, wide: f32, seed: u32) {
        for i in 0..n {
            let r = |k: u32| rnd(i as i32, k as i32, seed) - 0.5;
            let o = (i as f32 - (n as f32 - 1.0) * 0.5) * step + r(1) * step * 0.9;
            let a = turn + o / (step * n as f32) * 0.7 + r(2) * 0.5;
            let l = len * (0.7 + r(3));
            let c = [at[0] - turn.sin() * o + r(4) * len * 0.5, at[1] + turn.cos() * o];
            let bow = r(5) * 0.35 * l;
            let w = (0.085 + 0.13 * (r(6) + 0.5)) * wide;
            // (one side of a crease falls steeper than the other, and it is highest somewhere along the way)
            let (lean, peak) = (0.75 + 0.5 * (r(7) + 0.5), 0.35 + 0.3 * (r(8) + 0.5));
            let (ca, sa) = (a.cos(), a.sin());
            let far = l * 0.5 + bow.abs() + w * 4.0;
            self.over([c[0] - far, c[1] - far], [c[0] + far, c[1] + far], |x, y, g, h| {
                let (px, py) = (x - c[0], y - c[1]);
                let t = (px * ca + py * sa) / l + 0.5;
                if !(0.0..1.0).contains(&t) {
                    return;
                }
                let q = t * 2.0 - 1.0;
                let across = py * ca - px * sa - bow * (1.0 - q * q) - 0.06 * noise(t * l * 2.2, i as f32 * 3.7, seed ^ 5);
                let e = sm(0.0, peak, t) * (1.0 - sm(peak, 1.0, t));
                // (it narrows towards its ends)
                let w = w * (0.55 + 0.45 * e);
                let u = across / if across > 0.0 { w } else { w * lean };
                // (a deep fold comes to an edge, from which the cloth falls away straight, then slower: evenly round it
                // would be a dent in foam)
                let k = if wide > 1.2 { (0.35 - (u * u * 2.2 + 0.1225).sqrt()).exp() } else { (-u * u).exp() } * e;
                let valley = (-((across - w * 1.9) / (w * 1.1)).powi(2)).exp() * e;
                *h += amp * 4.6 * (k - 0.55 * valley);
                // (the broad folds of a robe run into each other: as dark as narrow ones, they were two stains on the thighs)
                let deep = if wide > 2.4 { 0.025 } else { 0.085 };
                *g *= 1.0 + 0.35 * deep * wide * k - deep * wide * valley;
            });
        }
    }
    /// How far cloth at a place of the sheet hangs free: a trouser leg, a skirt below the waist.
    fn hangs(&self, x: f32, y: f32) -> f32 {
        let v = self.s.top - y;
        if self.s.top == LEGS.top {
            1.0 - sm(-0.6, 0.6, v)
        } else if x < 10.4 {
            1.0 - sm(0.2, 1.6, v)
        } else {
            0.0
        }
    }
    /// The cloth is never quite flat nor quite evenly dyed.
    /// `rumple`: how much of the day it has been worn stays in it, millimetres.
    fn finish(&mut self, mottle: f32, rumple: f32) {
        let k = 1.0 / self.per();
        for y in 0..self.h {
            for x in 0..self.w {
                let (fx, fy) = (x as f32 * k, y as f32 * k);
                let i = y * self.w + x;
                let n = noise(fx * 1.3, fy * 1.3, 81) * 0.6 + noise(fx * 4.1, fy * 3.7, 82) * 0.4;
                self.grey[i] *= 0.95 + mottle * n;
                self.high[i] += 0.32 * noise(fx * 2.6, fy * 2.1, 83) + 0.10 * noise(fx * 8.0, fy * 6.5, 84);
                // soft ridges a few centimetres apart that run into each other: round an arm or a waist, and down the cloth
                // that hangs free, where they are wider and lower (ridges across a skirt or a trouser leg look like worms)
                let (wx, wy) = (noise(fx * 0.9, fy * 0.9, 85), noise(fx * 0.9, fy * 0.9, 86));
                let hang = self.hangs(fx, fy);
                // (long ones: from a rounder noise they closed into rings and arches, outlines of puddles on a shirt's back)
                let round = (noise(fx * 0.34 + wx * 0.35, fy * 1.35 + wy * 0.45, 87) * 2.6).powi(2);
                let long = (noise(fx * 1.25 + wx * 0.35, fy * 0.30 + wy * 0.3, 89) * 2.4).powi(2);
                let ridge = (-round).exp() * 0.7 * (1.0 - hang) + (-long).exp() * 0.75 * hang;
                self.high[i] += rumple * ridge * (0.5 + 0.5 * noise(fx * 0.7, fy * 0.7 - 0.45 * hang, 88));
            }
        }
    }
    /// The picture of a top ends at the middle of the back, where its two edges meet: broad folds and shades die away
    /// towards it, or each half of the back is lit as if it were another cloth. What is finer than a finger stays.
    fn meet(&mut self) {
        const REACH: f32 = 1.1;
        let per = self.per();
        let wide = ((5.2 * 2.0 * per) as usize).min(self.w) - 1;
        let reach = (REACH * per) as usize;
        // (twice: what is evened out leaves a little of its own behind)
        for tone in [false, false, true] {
            if tone {
                std::mem::swap(&mut self.grey, &mut self.high);
            }
            let broad = self.blurred((0.12 * per) as usize);
            for y in 0..self.h {
                let row = y * self.w;
                let edge = (0.3 * per) as usize;
                let both = (broad[row + edge] + broad[row + wide - edge]) * 0.5;
                for d in 0..reach {
                    let k = 1.0 - sm(0.0, 1.0, (d as f32 / reach as f32 - 0.15) / 0.85);
                    for i in [row + d, row + wide - d] {
                        self.high[i] += (both - broad[i]) * k;
                    }
                }
            }
            if tone {
                std::mem::swap(&mut self.grey, &mut self.high);
            }
        }
    }
    /// Denim loses its blue where it is rubbed: on what stands up, thread by thread, most of all where the wearer sits,
    /// kneels and reaches (`places`: middle, reach, how much), and along the `seams`, whose thread has shrunk and draws
    /// them into a rope of pale humps and dark hollows.
    fn rubbed(&mut self, places: &[([f32; 2], [f32; 2], f32)], seams: &[&[[f32; 2]]]) {
        let mut wear = vec![0.0f32; self.w * self.h];
        std::mem::swap(&mut wear, &mut self.high);
        // (`high` is lent to the wear while it is laid on)
        for (k, &(at, r, much)) in places.iter().enumerate() {
            self.over([at[0] - r[0] * 2.2, at[1] - r[1] * 2.2], [at[0] + r[0] * 2.2, at[1] + r[1] * 2.2], |x, y, _, w| {
                let (wx, wy) = (noise(x * 1.7, y * 1.1, 91 + k as u32) * 0.35, noise(x * 1.1, y * 1.3, 101 + k as u32) * 0.35);
                let d = ((x - at[0]) / r[0] + wx).powi(2) + ((y - at[1]) / r[1] + wy).powi(2);
                *w = 1.0 - (1.0 - *w) * (1.0 - much * (-d).exp());
            });
        }
        for p in seams {
            self.line(p, 0.24, |c, t, g, _| {
                // (slanting humps, no two alike)
                let hump = noise(t * 5.5 + c * 9.0, 2.0, 73) * 0.7 + noise(t * 13.0 + c * 14.0, 5.0, 74) * 0.4;
                let k = (-((c - 0.035) / 0.075).powi(2)).exp();
                *g *= 1.0 + k * (0.06 + 0.42 * hump);
            });
        }
        std::mem::swap(&mut wear, &mut self.high);
        // what stands up out of its surroundings, a centimetre and a half about
        let mean = self.blurred((0.16 * self.per()) as usize);
        let k = 1.0 / self.per();
        for y in 0..self.h {
            for x in 0..self.w {
                let i = y * self.w + x;
                let (fx, fy) = (x as f32 * k, y as f32 * k);
                let up = ((self.high[i] - mean[i]) * 0.9).clamp(-0.8, 0.8);
                // (warp threads thick and thin, a hand long)
                // (finer than a few millimetres: broader and stronger, dark jeans looked painted with a dry brush)
                let warp = noise(fx * 62.0, fy * 2.6, 97) * 0.7 + noise(fx * 31.0, fy * 1.4, 98) * 0.3;
                let w = wear[i];
                // (a rubbed place is no cloud: it is made of threads, and between them the blue stays)
                let bare = (0.85 + 0.6 * warp).clamp(0.0, 1.5);
                self.grey[i] += w * 0.17 * bare + 0.07 * up + 0.028 * warp;
            }
        }
    }
    /// The relief, evened out over `r` texels either way.
    fn blurred(&self, r: usize) -> Vec<f32> {
        let run = |src: &[f32], n: usize, step: usize, at: usize, out: &mut [f32]| {
            let v = |i: isize| src[at + i.clamp(0, n as isize - 1) as usize * step];
            let r = r as isize;
            let mut sum: f32 = (-r..=r).map(v).sum();
            for i in 0..n as isize {
                out[at + i as usize * step] = sum / (2 * r + 1) as f32;
                sum += v(i + r + 1) - v(i - r);
            }
        };
        let (mut a, mut b) = (vec![0.0; self.high.len()], vec![0.0; self.high.len()]);
        (0..self.h).for_each(|y| run(&self.high, self.w, 1, y * self.w, &mut a));
        (0..self.w).for_each(|x| run(&a, self.h, self.w, x, &mut b));
        b
    }
    fn grey_picture(&self) -> image::RgbaImage {
        image::RgbaImage::from_fn(self.w as u32, self.h as u32, |x, y| {
            let g = self.grey[y as usize * self.w + x as usize].clamp(0.0, 1.0);
            let v = if g <= 0.0031308 { g * 12.92 } else { 1.055 * g.powf(1.0 / 2.4) - 0.055 };
            let v = (v * 255.0 + 0.5) as u8;
            image::Rgba([v, v, v, 255])
        })
    }
    fn normal_picture(&self) -> image::RgbaImage {
        let mm = 100.0 / self.per(); // a texel's millimetres
        let at = |x: i64, y: i64| self.high[y.clamp(0, self.h as i64 - 1) as usize * self.w + x.rem_euclid(self.w as i64) as usize];
        image::RgbaImage::from_fn(self.w as u32, self.h as u32, |x, y| {
            let (x, y) = (x as i64, y as i64);
            let (dx, dy) = ((at(x + 1, y) - at(x - 1, y)) / (2.0 * mm), (at(x, y + 1) - at(x, y - 1)) / (2.0 * mm));
            let n = glam::Vec3::new(-dx, dy, 1.0).normalize() * 0.5 + 0.5;
            image::Rgba([(n.x * 255.0 + 0.5) as u8, (n.y * 255.0 + 0.5) as u8, (n.z * 255.0 + 0.5) as u8, 255])
        })
    }
}

/// Where the hems of tops lie on the base body (dm): the pictures have their stitches and ribs there, the patterns are cut
/// there (garments.rs). Were one moved without the other, the cloth would end in a bare cut.
pub const HEM_TEE: f32 = 0.16;
pub const HEM_KNIT: f32 = 0.18;
/// A sweater over a skirt ends at the hip bone: down to the seat it left so little of the skirt to be seen that the legs looked
/// short and the walk half sitting.
pub const HEM_SHORT: f32 = 0.98;
pub const HEM_HOODIE: f32 = 0.15;
pub const HEM_JACKET: f32 = 0.40;

/// The kinds of garment with a picture of their own.
pub const CUTS: &[&str] = &["tee", "shirt", "knitwear", "knitwear_short", "hoodie", "jacket", "suit", "coat", "tunic", "gown", "jeans", "trousers", "chinos", "joggers", "breeches"];

pub fn sheet(kind: &str) -> Sheet {
    match kind {
        "jeans" | "trousers" | "chinos" | "joggers" | "breeches" => LEGS,
        "coat" | "tunic" | "gown" => LONG,
        _ => TOPS,
    }
}

/// `cut_<kind>` or `cut_<kind>_n`, as pack.rs `texture` asks for them.
pub fn picture(name: &str) -> Option<image::RgbaImage> {
    let name = name.strip_prefix("cut_")?;
    let (kind, relief) = name.strip_suffix("_n").map_or((name, false), |k| (k, true));
    if !CUTS.contains(&kind) {
        return None;
    }
    let c = paint(kind);
    Some(if relief { c.normal_picture() } else { c.grey_picture() })
}

fn paint(kind: &str) -> Canvas {
    let (kind, hem_knit) = if kind == "knitwear_short" { ("knitwear", HEM_SHORT) } else { (kind, HEM_KNIT) };
    let s = sheet(kind);
    let px = 128.0;
    let mut c = Canvas::new(s, (s.w * px) as usize & !3, (s.h * px) as usize & !3);
    // (places on the pattern pieces, as tailor.rs `on_sheet` lays them out)
    let t = |u: f32, v: f32| [5.2 + u, s.top - v];
    let a = |u: f32, along: f32| [13.3 + u, 0.4 + along];
    let l = |u: f32, v: f32| [3.3 + u, s.top - v];
    use std::f32::consts::FRAC_PI_2 as Q;
    if s.top == LEGS.top {
        let jean = kind == "jeans";
        let hem = if kind == "breeches" { -4.3 } else { -7.35 };
        // outer and inner seams, the seat's and the fly's
        c.seam(&[l(0.0, 1.8), l(0.0, hem)]);
        c.seam(&[l(3.27, -0.3), l(3.27, hem)]);
        c.seam(&[l(-3.27, -0.3), l(-3.27, hem)]);
        // (right where the two legs meet, `cut::leg_turn` of the body's middle: a few millimetres past it they are not on the cloth)
        c.seam(&[l(2.35, 1.8), l(2.34, 0.94), l(2.36, 0.61), l(2.46, 0.31), l(2.52, 0.07), l(2.64, -0.25), l(2.75, -0.37), l(2.91, -0.42), l(3.23, -0.42)]);
        c.seam(&[l(-2.70, 1.8), l(-2.63, 1.58), l(-2.51, 1.12), l(-2.47, 0.70), l(-2.48, 0.52), l(-2.59, 0.34), l(-2.68, 0.09), l(-2.81, -0.13), l(-2.98, -0.30), l(-3.23, -0.42)]);
        let thread = if jean { 1.25 } else { 0.62 };
        if kind != "joggers" {
            // (the fly's stitching is on one side only, and both legs share this picture: garments.rs sews it on)
            c.fold(&[l(-3.3, 1.40), l(3.3, 1.40)], 0.36, -1.0);
        }
        if jean {
            c.stitch(&[l(0.05, 1.3), l(0.05, -1.0)], thread);
            c.stitch(&[l(-3.22, -0.4), l(-3.22, hem)], thread);
            for o in [0.0, 0.06] {
                c.stitch(&[l(-2.5, 0.88 - o), l(-0.02, 1.16 - o)], thread);
                let p = [l(0.12, 0.72 - o), l(0.42, 0.62 - o), l(0.85, 0.80 - o), l(1.12, 1.18 - o), l(1.17, 1.40)];
                c.stitch(&p, thread);
            }
            c.seam(&[l(-2.5, 0.92), l(-0.02, 1.20)]);
            c.line(&[l(0.10, 0.78), l(0.42, 0.68), l(0.88, 0.85), l(1.17, 1.22), l(1.22, 1.40)], 0.10, |d, _, g, h| {
                *g *= 1.0 - 0.45 * (-(d / 0.016).powi(2)).exp();
                *h += 0.7 * sm(-0.01, 0.01, -d) * (1.0 - sm(0.04, 0.1, -d));
            });
            for o in [0.0f32, 0.055] {
                // the patch pockets on the seat
                let p = |x: f32, y: f32| l(-1.42 + x * (1.0 - o * 1.3), 0.02 + y * (1.0 - o * 1.3));
                c.stitch(&[p(-0.66, 0.70), p(-0.62, -0.45), p(0.0, -0.78), p(0.62, -0.45), p(0.66, 0.70), p(-0.66, 0.70)], thread);
            }
            let b = |x: f32, y: f32| l(-1.42 + x, 0.02 + y);
            c.line(&[b(-0.70, 0.74), b(-0.66, -0.48), b(0.0, -0.83), b(0.66, -0.48), b(0.70, 0.74), b(-0.70, 0.74)], 0.09, |d, _, g, h| {
                *g *= 1.0 - 0.35 * (-(d / 0.012).powi(2)).exp();
                *h += 0.8 * sm(-0.012, 0.012, -d) * (1.0 - sm(0.05, 0.09, -d));
            });
            // (paler all of it than its darkest dye; where it is worn paler still is up to `rubbed`)
            c.grey.iter_mut().for_each(|g| *g *= 0.57);
        } else if kind != "joggers" {
            // slanted pockets, a buttoned one behind
            c.seam(&[l(0.78, 1.38), l(0.12, 0.05)]);
            if kind == "chinos" {
                c.stitch(&[l(0.84, 1.36), l(0.18, 0.05)], 0.7);
            }
            for y in [0.62, 0.58] {
                c.seam(&[l(-2.05, y), l(-0.85, y)]);
            }
            if kind == "trousers" {
                // pressed creases, front and back
                for u in [1.65, -1.65] {
                    c.line(&[l(u, 0.6), l(u, hem)], 0.25, |d, t, g, h| {
                        let k = sm(0.0, 1.0, t);
                        *h += 1.1 * (-(d.abs() / 0.045)).exp() * k;
                        *g *= 1.0 + 0.03 * (-(d / 0.02).powi(2)).exp() * k;
                    });
                }
            }
        } else {
            c.ribs(l(-3.3, hem + 0.55), l(3.3, hem), 0.055);
            c.ribs(l(-3.3, 1.8), l(3.3, 1.35), 0.055);
            c.seam(&[l(0.7, 1.3), l(0.15, 0.2)]);
        }
        if !matches!(kind, "joggers" | "breeches") {
            for y in [0.20, if jean { 0.26 } else { 0.20 }] {
                c.stitch(&[l(-3.3, hem + y), l(3.3, hem + y)], thread);
            }
            c.fold(&[l(-3.3, hem), l(3.3, hem)], 0.2, -1.0);
        }
        // creases at the crotch, behind the knee, above the shoe
        let k = if jean { 0.55 } else { 0.42 };
        // (denim keeps many small ones; softer cloth falls out of them, and with them pale trousers looked like foil)
        let small = if jean { k } else { k * 0.35 };
        c.creases(l(2.3, -0.35), 6, 0.17, 1.5, -0.42, small, 11);
        c.creases(l(-2.3, -0.75), 5, 0.20, 1.6, 0.35, small, 12);
        if kind != "breeches" {
            c.creases(l(-1.65, -3.55), 9, 0.17, 1.9, 0.12, small * 1.1, 13);
            c.creases(l(1.5, -3.2), 5, 0.24, 1.2, -0.2, small * 0.6, 14);
            c.creases(l(1.2, -6.5), 7, 0.17, 1.6, 0.25, small, 15);
            c.creases(l(-1.4, -6.6), 7, 0.17, 1.6, -0.2, small, 16);
            // Long folds from where the cloth is held to where it is free, few and with an edge. (Many short ones that cross
            // are crumpled paper, evenly round ones dents in foam.)
            // from the crotch out over the thigh, in front and down the back of it
            // (soft cloth hangs flat between the places that hold it: its folds are short, narrow and keep to them)
            let (len, deep, wide) = if jean { (1.0, 1.0, 1.0) } else { (0.72, 0.62, 0.82) };
            c.folds(l(2.0, -0.75), 4, 0.40, 2.6 * len, -0.50, k * 2.6 * deep, 1.5 * wide, 21);
            c.folds(l(-2.2, -1.1), 4, 0.46, 3.0 * len, 0.55, k * 2.6 * deep, 1.6 * wide, 27);
            // from the hip bone down the outside
            c.folds(l(0.55, -1.0), 2, 0.55, 3.0, -1.15, k * 1.7 * deep * deep, 1.6, 28);
            // behind the knee, and what runs round from there to over it
            c.folds(l(-1.65, -3.55), 5, 0.34, 2.9 * len, 0.14, k * 3.0 * deep, 1.5 * wide, 19);
            // (they cross over the kneecap: deep in soft cloth, they left dents there)
            let knee = if jean { k } else { k * 0.55 };
            c.folds(l(2.3, -3.5), 3, 0.40, 2.2, 0.38, knee * 2.2 * deep, 1.5 * wide, 26);
            c.folds(l(0.8, -3.7), 3, 0.42, 2.0, -0.34, knee * 2.0 * deep, 1.5 * wide, 29);
            // a break over the shoe, and the cloth pushed up from there
            c.folds(l(1.6, -6.65), 4, 0.30, 3.0 * len, 0.10, k * 3.2 * deep, 1.5 * wide, 17);
            c.folds(l(-1.6, -6.75), 4, 0.32, 2.9 * len, -0.14, k * 3.0 * deep, 1.5 * wide, 18);
        }
        if jean {
            // whiskers across the lap, the knee's own folds in front, honeycombs behind it
            c.folds(l(1.55, -0.35), 6, 0.21, 2.0, -0.20, 0.22, 0.7, 22);
            c.folds(l(1.6, -3.75), 6, 0.25, 1.9, 0.06, 0.28, 0.9, 23);
            c.folds(l(-1.65, -3.7), 7, 0.24, 1.9, -0.05, 0.30, 0.8, 24);
            c.folds(l(1.5, -5.6), 4, 0.40, 1.7, 0.30, 0.40, 1.4, 25);
        }
        c.finish(if kind == "trousers" { 0.008 } else if jean { 0.07 } else { 0.035 }, match kind { "jeans" => 0.9, "trousers" => 0.3, _ => 0.45 });
        if jean {
            c.rubbed(
                &[(l(1.55, -1.7), [0.75, 1.7], 1.0), (l(1.6, -3.7), [0.62, 0.62], 1.0), (l(-1.45, -0.3), [0.8, 0.7], 0.9), (l(-1.6, -4.6), [0.7, 1.7], 0.45), (l(1.6, -5.4), [0.55, 1.4], 0.45)],
                &[&[l(0.0, 1.4), l(0.0, hem)], &[l(3.27, -0.3), l(3.27, hem)], &[l(-3.27, -0.3), l(-3.27, hem)], &[l(-2.5, 0.90), l(-0.02, 1.18)], &[l(0.12, 0.76), l(0.42, 0.66), l(0.86, 0.83), l(1.15, 1.20)], &[l(-3.3, hem + 0.10), l(3.3, hem + 0.10)], &[l(-3.3, 1.42), l(3.3, 1.42)]],
            );
        }
        return c;
    }
    // --- the upper body: sides, shoulders, sleeves
    let long = s.h > 9.0;
    let low = if long { -9.6 } else { -1.6 };
    let knit = matches!(kind, "knitwear" | "hoodie" | "tee");
    for u in [2.6, -2.6] {
        // (down a robe or a gown it was a ruled dark line from the belt to the hem, seen from across the street)
        c.seam_of(&[t(u, 4.0), t(u, low)], if matches!(kind, "tunic" | "gown") { 0.3 } else { 1.0 });
        let (p, q) = (t(u, 6.0), t(u, 4.9));
        c.shoulder_seam(p[0], p[1], q[1]);
    }
    c.seam(&[a(2.47, 0.2), a(2.47, 4.6)]);
    c.seam(&[a(-2.47, 0.2), a(-2.47, 4.6)]);
    match kind {
        "tee" => {
            for o in [0.18, 0.23] {
                c.stitch(&[a(-2.5, 1.5 - o), a(2.5, 1.5 - o)], 0.85);
                c.stitch(&[t(-5.2, HEM_TEE + o), t(5.2, HEM_TEE + o)], 0.85);
            }
            c.fold(&[a(-2.5, 1.5), a(2.5, 1.5)], 0.18, -1.0);
            c.fold(&[t(-5.2, HEM_TEE), t(5.2, HEM_TEE)], 0.18, -1.0);
        }
        "shirt" => {
            // a yoke across the shoulder blades with two pleats, darts, cuffs
            c.seam(&[t(-5.2, 4.75), t(-3.4, 4.8), t(-2.8, 5.0)]);
            c.seam(&[t(5.2, 4.75), t(3.4, 4.8), t(2.8, 5.0)]);
            c.seam(&[a(-2.5, 3.92), a(2.5, 3.92)]);
            c.stitch(&[a(-2.5, 3.97), a(2.5, 3.97)], 0.88);
            c.stitch(&[a(-2.5, 4.5), a(2.5, 4.5)], 0.88);
            c.fold(&[a(-2.5, 4.55), a(2.5, 4.55)], 0.62, -1.0);
            for u in [-1.4, -1.0] {
                // tucks into the cuff
                c.line(&[a(u, 3.92), a(u + 0.05, 3.2)], 0.14, |d, t, _, h| *h += 0.8 * (-(d / 0.03).powi(2)).exp() * (1.0 - sm(0.1, 0.75, t)));
            }
            for o in [0.09] {
                c.stitch(&[t(-5.2, o), t(5.2, o)], 0.88);
            }
            c.fold(&[t(-5.2, 0.0), t(5.2, 0.0)], 0.09, -1.0);
        }
        "knitwear" => {
            c.ribs(a(-2.5, 4.0), a(2.5, 4.7), 0.045);
            c.ribs(t(-5.2, hem_knit + 0.52), t(5.2, hem_knit - 0.60), 0.05);
        }
        "hoodie" => {
            c.ribs(a(-2.5, 4.0), a(2.5, 4.7), 0.05);
            c.ribs(t(-5.2, HEM_HOODIE + 0.50), t(5.2, -0.5), 0.055);
            for u in [2.55, -2.55] {
                c.stitch(&[t(u, 4.0), t(u, HEM_HOODIE + 0.5)], 0.85);
            }
        }
        "jacket" => {
            for o in [0.0, 0.06] {
                c.stitch(&[a(-2.5, 4.30 + o), a(2.5, 4.30 + o)], 0.7);
                c.stitch(&[t(-5.2, -0.05 + o), t(5.2, -0.05 + o)], 0.7);
                c.stitch(&[t(-5.2, HEM_JACKET + 0.26 + o), t(5.2, HEM_JACKET + 0.26 + o)], 0.7);
            }
            c.seam(&[t(-2.6, 4.6), t(-5.2, 4.55)]);
            c.seam(&[t(2.6, 4.6), t(5.2, 4.55)]);
            c.seam(&[t(-2.6, 4.45), t(-0.3, 4.40)]);
            c.seam(&[t(2.6, 4.45), t(0.3, 4.40)]);
        }
        "suit" | "coat" => {
            // the long seams that shape the waist, the vent, the sleeve's back seam
            for u in [1.55, -1.55] {
                c.seam(&[t(u, 3.6), t(u, 1.0)]);
                c.seam(&[t(u * 2.55, 4.6), t(u * 2.35, 2.0), t(u * 2.45, low)]);
            }
            c.seam(&[t(5.18, 5.6), t(5.18, low)]);
            c.seam(&[a(-1.5, 0.3), a(-1.4, 2.3), a(-1.5, 4.6)]);
        }
        "gown" => {
            for u in [1.35, -1.35] {
                c.seam(&[t(u, 4.6), t(u * 0.95, 3.4), t(u * 0.72, 2.0)]);
                c.seam(&[t(u * 3.1, 4.8), t(u * 3.2, 2.0)]);
            }
        }
        _ => {}
    }
    // creases: the armpits, the crook of the arm, the wrists, round the waist
    let k = match kind {
        "knitwear" => 0.25,
        "hoodie" => 0.38,
        "suit" | "coat" => 0.30,
        "jacket" => 0.5,
        _ => 0.46,
    };
    for (m, seed) in [(1.0f32, 21u32), (-1.0, 31)] {
        c.creases(t(2.05 * m, 4.0), 6, 0.17, 1.4, 0.75 * m, k, seed);
        c.creases(t(3.3 * m, 4.0), 5, 0.20, 1.5, -0.7 * m, k, seed + 1);
        c.creases(t(2.4 * m, 1.9), 6, 0.22, 2.0, 0.12 * m, k * 0.7, seed + 2);
        c.creases(t(4.3 * m, 1.8), 6, 0.20, 1.9, -0.1 * m, k * 0.8, seed + 3);
    }
    c.creases(a(1.0, 2.25), 9, 0.17, 1.8, 0.1, k * 1.15, 41);
    c.creases(a(-1.6, 2.5), 6, 0.19, 1.3, -0.35, k * 0.8, 42);
    c.creases(a(-2.0, 0.7), 5, 0.2, 1.2, 0.9 - Q, k, 43);
    c.creases(a(0.6, 3.55), 6, 0.16, 1.7, -0.12, k, 44);
    if matches!(kind, "jacket" | "suit" | "coat") {
        // thick cloth falls in few folds, long and deep: from the armpits, over the belly, across the back, round the elbow
        for (m, seed) in [(1.0f32, 51u32), (-1.0, 61)] {
            c.folds(t(1.75 * m, 3.5), 3, 0.55, 2.6, 0.95 * m, k * 2.3, 1.8, seed);
            c.folds(t(1.7 * m, 1.5), 3, 0.60, 2.4, 0.30 * m, k * 2.0, 1.9, seed + 1);
            c.folds(t(3.9 * m, 2.6), 3, 0.70, 2.9, -0.35 * m, k * 2.0, 2.0, seed + 2);
        }
        c.folds(a(0.7, 2.2), 4, 0.46, 2.4, 0.16, k * 3.4, 1.8, 71);
        c.folds(a(-1.5, 2.6), 3, 0.50, 2.0, -0.30, k * 2.9, 1.8, 72);
        c.folds(a(0.9, 0.9), 3, 0.52, 2.2, 0.55, k * 2.6, 1.8, 73);
        if kind == "suit" {
            // the closed button at the waist draws the fronts together: narrow lines that run from it to both sides
            for (m, seed) in [(1.0f32, 111u32), (-1.0, 121)] {
                c.folds(t(0.85 * m, 2.22), 2, 0.26, 1.5, -0.24 * m, k * 1.5, 1.1, seed);
                c.folds(t(0.80 * m, 1.72), 2, 0.28, 1.4, 0.34 * m, k * 1.3, 1.1, seed + 1);
            }
        }
    }
    if kind == "shirt" {
        // a shirt worn loose is drawn from the armpits and gathers at the waist in a few soft folds: with none of them one of
        // a strong colour was a smooth skin of rubber
        for (m, seed) in [(1.0f32, 81u32), (-1.0, 91)] {
            c.folds(t(1.70 * m, 3.4), 3, 0.50, 2.5, 0.90 * m, k * 2.5, 1.7, seed);
            c.folds(t(1.25 * m, 1.3), 4, 0.48, 2.3, 0.35 * m, k * 2.4, 1.8, seed + 1);
            c.folds(t(3.8 * m, 2.0), 4, 0.60, 2.6, -0.30 * m, k * 2.4, 1.8, seed + 2);
        }
        c.folds(a(0.7, 2.2), 4, 0.42, 2.2, 0.16, k * 2.5, 1.6, 101);
        c.folds(a(-1.5, 2.6), 3, 0.46, 1.8, -0.30, k * 2.2, 1.6, 102);
    }
    if matches!(kind, "hoodie" | "knitwear") {
        // thick soft cloth: a few round folds from the armpit, where it slouches on its ribbed edge, and round the elbow
        let k = if kind == "hoodie" { 1.35 } else { 1.0 };
        for (m, seed) in [(1.0f32, 151u32), (-1.0, 161)] {
            c.folds(t(1.75 * m, 3.3), 3, 0.62, 2.6, 0.95 * m, k, 2.0, seed);
            c.folds(t(1.5 * m, 0.5), 3, 0.50, 2.8, 0.16 * m, k * 1.1, 2.1, seed + 1);
            c.folds(t(3.5 * m, 1.0), 4, 0.60, 2.3, -0.14 * m, k * 1.1, 2.1, seed + 2);
        }
        c.folds(a(0.7, 2.25), 4, 0.46, 2.3, 0.16, k * 1.1, 1.9, 171);
        c.folds(a(-1.5, 2.6), 3, 0.52, 2.0, -0.30, k, 1.9, 172);
        c.folds(a(0.2, 3.6), 3, 0.36, 2.8, -0.08, k, 1.8, 173);
    }
    if kind == "tunic" {
        // what hangs from a belt falls in a few long soft folds, no two alike: without them a robe is a smooth tube. (Drawn, not
        // hung: wider cloth sagged into ripples across)
        for (m, seed) in [(1.0f32, 131u32), (-1.0, 141)] {
            c.folds(t(1.15 * m, -3.6), 3, 0.72, 6.0, Q + 0.05 * m, k * 3.6, 2.6, seed);
            c.folds(t(3.7 * m, -4.0), 3, 0.80, 6.4, Q - 0.04 * m, k * 3.8, 2.8, seed + 1);
            // (it is gathered by the belt, and a wide sleeve hangs in folds of its own from the elbow: without them it was a cone)
            c.folds(t(1.35 * m, 3.0), 4, 0.46, 1.9, Q + 0.22 * m, k * 2.4, 1.6, seed + 2);
            c.folds(t(3.9 * m, 3.0), 4, 0.50, 1.9, Q - 0.16 * m, k * 2.4, 1.6, seed + 3);
            c.folds(a(1.25 * m, 3.45), 3, 0.62, 2.9, Q + 0.05 * m, k * 3.2, 2.1, seed + 4);
        }
    }
    // (suiting is dyed evenly: clouds of it looked like dust on a dark back)
    c.finish(if matches!(kind, "suit" | "coat") { 0.008 } else if knit { 0.03 } else { 0.035 }, match kind { "suit" | "coat" => 0.5, "knitwear" => 0.3, "hoodie" => 0.8, "tee" => 0.8, _ => 1.0 });
    c.meet();
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two edges of a top's picture meet at the middle of the back: no change of shade there.
    #[test]
    fn the_back_is_one_cloth() {
        for kind in ["jacket", "coat", "shirt", "knitwear"] {
            let c = paint(kind);
            let wide = (10.4 * c.per()) as usize - 1;
            let broad = c.blurred((0.12 * c.per()) as usize);
            let at = |x: usize, y: usize| broad[y * c.w + x];
            // (a centimetre and a half from the seam: as near as the evening out leaves clean)
            let far = (0.15 * c.per()) as usize;
            for y in (c.h / 5..c.h * 3 / 4).step_by(7) {
                let (l, r) = (at(far, y), at(wide - far, y));
                assert!((l - r).abs() < 0.12, "{kind}: {l} and {r} mm on the two sides of the back seam, row {y}");
            }
        }
    }
}
