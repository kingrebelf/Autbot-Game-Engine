//! The sound of the open air: wind and the leaves it moves, rain by how hard it
//! falls and on what, streams, lakes and surf, birds by species (each bird keeps
//! its place, its own voice and its own songs), crickets that keep time with the
//! temperature, cicadas, frogs, owls, and a town's far-off hum.
//!
//! It is all synthesis driven by a few numbers the engine sends every frame
//! (`AmbParams`). It runs on the audio thread in blocks of at most `BLOCK` frames
//! and never allocates.

use crate::audio_prim::{ep, glide, lp_a, sin1, Bq, Lp1, Ping, Pink, Rng, Wander, BLOCK};


/// What the ambience should sound like now; sent by the engine every frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmbParams {
    /// 0..2: wind strength where the listener is (more on peaks and in the air). 1 is a fresh breeze
    /// (about 9 m/s), 2 a gale.
    pub wind: f32,
    /// 0..1: trees and bushes around (leaf rustle, rain on leaves).
    pub forest: f32,
    /// 0..1: how much of the wood is needles (a deeper, smoother rush than leaves).
    pub conifer: f32,
    /// 0..1: open water close by (lapping).
    pub water: f32,
    /// 0..1: a wave-beaten shore close by.
    pub surf: f32,
    /// 0..1: running water close by.
    pub stream: f32,
    /// 0..1: rain; `snow` 0..1 falls silently and hushes everything else.
    pub rain: f32,
    pub snow: f32,
    /// 0..1: how hard the ground is (rain on paving splashes and spatters).
    pub hard: f32,
    /// 0..1: a roof overhead (rain drums on it), and how closed in the listener is.
    pub roof: f32,
    pub indoors: f32,
    /// 0..1: birdsong (day, trees); 0..1: how much of it is night birds; 0..1: sea birds.
    pub birds: f32,
    pub night_birds: f32,
    pub gulls: f32,
    /// 0..1: crickets (warm nights), cicadas (hot days), frogs (wet, warm nights).
    pub insects: f32,
    pub cicadas: f32,
    pub frogs: f32,
    /// Air temperature, C: crickets chirp faster when it is warmer.
    pub temp: f32,
    /// 0..1: a town around (its far-off traffic).
    pub town: f32,
    /// Which way the listener faces (degrees, 0 north): birds and crickets stay where they are.
    pub yaw: f32,
    /// The listener's head is under water: everything is muffled.
    pub underwater: bool,
    /// Bus gains (already including the master volume), 0..1.
    pub bus_gain: [f32; crate::audio_dsp::NBUS],
}

impl Default for AmbParams {
    fn default() -> Self {
        AmbParams {
            wind: 0.0,
            forest: 0.0,
            conifer: 0.0,
            water: 0.0,
            surf: 0.0,
            stream: 0.0,
            rain: 0.0,
            snow: 0.0,
            hard: 0.0,
            roof: 0.0,
            indoors: 0.0,
            birds: 0.0,
            night_birds: 0.0,
            gulls: 0.0,
            insects: 0.0,
            cicadas: 0.0,
            frogs: 0.0,
            temp: 18.0,
            town: 0.0,
            yaw: 0.0,
            underwater: false,
            bus_gain: [0.0; crate::audio_dsp::NBUS],
        }
    }
}

// ------------------------------------------------------------------ birds

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Species {
    GreatTit,
    Blackbird,
    Robin,
    Chiffchaff,
    Wren,
    Woodpigeon,
    Cuckoo,
    Crow,
    Gull,
    Owl,
}

/// One note: whistled from `f0` to `f1` with a bow of `bend` in between, trembling `am` times a second.
#[derive(Clone, Copy, Default, Debug)]
struct Note {
    at: f32,
    len: f32,
    f0: f32,
    f1: f32,
    bend: f32,
    am: f32,
    gain: f32,
    /// 0 pure whistle .. 1 harsh (a crow's caw)
    rough: f32,
}

const NOTES: usize = 48;

struct Phrase {
    notes: [Note; NOTES],
    n: usize,
    len: f32,
}

impl Phrase {
    fn empty() -> Self {
        Phrase { notes: [Note::default(); NOTES], n: 0, len: 0.0 }
    }
    #[allow(clippy::too_many_arguments)]
    fn note(&mut self, gap: f32, len: f32, f0: f32, f1: f32, bend: f32, am: f32, gain: f32, rough: f32) {
        if self.n < NOTES {
            self.notes[self.n] = Note { at: self.len + gap, len, f0, f1, bend, am, gain, rough };
            self.n += 1;
            self.len += gap + len;
        }
    }

    /// A phrase as the species sings it; `v` is this bird's own voice (0..1), `rng` this phrase's.
    fn sing(&mut self, sp: Species, v: f32, rng: &mut Rng) {
        self.n = 0;
        self.len = 0.0;
        let t = 0.95 + 0.1 * v; // every bird is a little sharp or flat
        match sp {
            // "tea-cher, tea-cher, tea-cher": two clear notes, over and over
            Species::GreatTit => {
                let reps = 4 + (rng.unit() * 5.0) as usize;
                let (hi, lo) = ((4900.0 + 900.0 * v) * t, (3500.0 + 500.0 * v) * t);
                for _ in 0..reps {
                    self.note(0.045, 0.095, hi, hi * 0.985, 0.01, 0.0, 0.9, 0.0);
                    self.note(0.025, 0.125, lo, lo * 0.97, -0.01, 0.0, 1.0, 0.0);
                }
            }
            // slow rich fluting, then a hurried squeaky ending
            Species::Blackbird => {
                let n = 4 + (rng.unit() * 4.0) as usize;
                let scale = [1.0, 1.122, 1.26, 1.335, 1.5, 1.68, 1.89];
                let mut f = 1750.0 * t;
                for _ in 0..n {
                    let f1 = 1650.0 * t * scale[(rng.unit() * 7.0) as usize % 7];
                    self.note(0.015 + 0.07 * rng.unit(), 0.09 + 0.17 * rng.unit(), f, f1, 0.05 * rng.next(), if rng.unit() < 0.2 { 28.0 } else { 0.0 }, 0.8 + 0.2 * rng.unit(), 0.0);
                    f = f1;
                }
                for _ in 0..(3.0 + rng.unit() * 6.0) as usize {
                    let f = 4200.0 + 3000.0 * rng.unit();
                    self.note(0.012, 0.03 + 0.03 * rng.unit(), f, f * (0.8 + 0.45 * rng.unit()), 0.0, 0.0, 0.35, 0.1);
                }
            }
            // thin, wistful, falling runs
            Species::Robin => {
                let f = (5600.0 + 1400.0 * rng.unit()) * t;
                self.note(0.0, 0.22 + 0.2 * rng.unit(), f, f * 0.95, 0.02, 0.0, 0.7, 0.0);
                let mut f = f * 0.9;
                for k in 0..(8.0 + rng.unit() * 14.0) as usize {
                    let f1 = (f * (0.80 + 0.36 * rng.unit())).clamp(2300.0, 7600.0);
                    self.note(0.008 + 0.02 * rng.unit(), 0.035 + 0.055 * rng.unit(), f, f1, 0.06 * rng.next(), if k % 5 == 3 { 55.0 } else { 0.0 }, 0.55 + 0.45 * rng.unit(), 0.0);
                    f = f1;
                }
            }
            // its name, in no order
            Species::Chiffchaff => {
                for _ in 0..(8.0 + rng.unit() * 10.0) as usize {
                    let hi = rng.unit() < 0.5;
                    let f = if hi { 5600.0 } else { 4500.0 } * t;
                    self.note(0.13 + 0.02 * rng.unit(), 0.10, f * 1.28, f * 0.88, -0.05, 0.0, if hi { 1.0 } else { 0.85 }, 0.0);
                }
            }
            // absurdly loud and fast: runs of trills
            Species::Wren => {
                for part in 0..4 {
                    let f = (4300.0 + 2600.0 * rng.unit()) * t;
                    let (n, len) = if part == 2 { (13, 0.024) } else { (5 + (rng.unit() * 4.0) as usize, 0.055) };
                    for _ in 0..n {
                        self.note(len * 0.5, len, f * 1.2, f * 0.85, 0.0, 0.0, 0.9, 0.0);
                    }
                }
            }
            // "take TWO cows, Taffy"
            Species::Woodpigeon => {
                let f = 465.0 * t;
                for _ in 0..2 + (rng.unit() * 3.0) as usize {
                    for (gap, len, k, g) in [(0.16, 0.28, 0.98, 0.7), (0.07, 0.62, 1.05, 1.0), (0.06, 0.52, 1.02, 0.95), (0.14, 0.22, 0.98, 0.7), (0.07, 0.26, 0.95, 0.7)] {
                        self.note(gap, len, f * k, f * k * 0.96, 0.04, 21.0, g, 0.12);
                    }
                }
            }
            // a falling minor third
            Species::Cuckoo => {
                for _ in 0..3 + (rng.unit() * 5.0) as usize {
                    self.note(0.75, 0.17, 668.0 * t, 655.0 * t, 0.01, 0.0, 1.0, 0.0);
                    self.note(0.13, 0.30, 545.0 * t, 528.0 * t, 0.01, 0.0, 0.9, 0.0);
                }
            }
            Species::Crow => {
                for _ in 0..2 + (rng.unit() * 3.0) as usize {
                    let f = (1050.0 + 130.0 * rng.next()) * t;
                    self.note(0.22 + 0.15 * rng.unit(), 0.24 + 0.12 * rng.unit(), f * 0.88, f * 0.82, 0.16, 0.0, 0.9, 1.0);
                }
            }
            // the long call: a wail or two, then laughing
            Species::Gull => {
                let f = 1350.0 * t;
                for _ in 0..1 + (rng.unit() * 2.0) as usize {
                    self.note(0.1, 0.55, f * 0.8, f * 0.75, 0.35, 0.0, 0.9, 0.45);
                }
                for k in 0..(3.0 + rng.unit() * 6.0) as usize {
                    let g = 1.0 - 0.06 * k as f32;
                    self.note(0.07, 0.17, f * 0.85 * g, f * 0.75 * g, 0.28, 0.0, g, 0.45);
                }
            }
            // tawny owl: hooo ... hu, hu-hu-hooooo
            Species::Owl => {
                let f = 790.0 * t;
                self.note(0.0, 0.75, f * 0.97, f * 0.92, 0.06, 0.0, 0.8, 0.0);
                self.note(1.6, 0.10, f * 0.95, f * 0.95, 0.0, 0.0, 0.4, 0.0);
                self.note(0.28, 1.25, f * 0.98, f * 0.90, 0.05, 13.0, 1.0, 0.0);
            }
        }
    }
}

struct Bird {
    sp: Species,
    /// where it sits: compass bearing (degrees) and how far (0 near .. 1 far)
    bearing: f32,
    far: f32,
    voice: f32,
    wait: f32,
    /// phrases left before it rests or moves
    left: i32,
    phrase: Phrase,
    t: f32,
    ph: f32,
    singing: bool,
    lp: Lp1,
}

const NBIRDS: usize = 9;

impl Bird {
    fn settle(&mut self, p: &AmbParams, rng: &mut Rng) {
        let r = rng.unit();
        let sea = rng.unit() < p.gulls / (p.gulls + p.birds + 1e-3);
        self.sp = if sea {
            Species::Gull
        } else if p.night_birds > 0.5 {
            Species::Owl
        } else if p.forest < 0.25 {
            // open country and towns
            [Species::Blackbird, Species::GreatTit, Species::Crow, Species::Woodpigeon, Species::Robin][(r * 5.0) as usize % 5]
        } else {
            [Species::GreatTit, Species::Blackbird, Species::Robin, Species::Chiffchaff, Species::Wren, Species::Woodpigeon, Species::Robin, Species::Blackbird, Species::Cuckoo, Species::Crow][(r * 10.0) as usize % 10]
        };
        self.bearing = rng.unit() * 360.0;
        self.far = rng.unit().sqrt();
        self.voice = rng.unit();
        self.left = 4 + (rng.unit() * 12.0) as i32;
        self.wait = rng.unit() * 6.0;
    }
}

// ------------------------------------------------------------------ night insects

struct Cricket {
    bearing: f32,
    far: f32,
    f: f32,
    ph: f32,
    /// seconds into its chirp cycle, and how its rate differs from the others'
    t: f32,
    rate: f32,
    rest: f32,
}

const NCRICKETS: usize = 5;

/// Chirps a second at `temp` C (Dolbear's law for a field cricket).
pub fn chirp_rate(temp: f32) -> f32 {
    ((temp - 3.0) * 0.14).clamp(0.0, 4.5)
}

// ------------------------------------------------------------------ everything

const DROPS: usize = 40;
const BUBBLES: usize = 28;

/// Noise beds, in stereo: each ear has its own noise plus some shared, so the wind is around you and not
/// inside your head, and still adds up in mono.
#[derive(Default, Clone, Copy)]
struct Ear {
    pink: Pink,
    wind: [Lp1; 2],
    howl: [Bq; 2],
    leaf_lo: Bq,
    leaf_hi: Bq,
    rain_hp: Lp1,
    rain_lp: Lp1,
    canopy: Bq,
    roof: [Bq; 2],
    /// nothing below what can be heard
    floor: Lp1,
    lap: Bq,
    stream: Bq,
    surf_lo: Lp1,
    surf_hi: Lp1,
    town: Bq,
    walls: [Lp1; 2],
    flutter: [Wander; 2],
}

pub struct Nature {
    rng: Rng,
    ear: [Ear; 2],
    gust: Wander,
    lull: Wander,
    puff: [Wander; 2],
    swell: Wander,
    drift: Wander,
    /// smoothed parameters
    pub cur: AmbParams,
    drops: [Ping; DROPS],
    drop_i: usize,
    drop_wait: [f32; 4],
    bubbles: [Ping; BUBBLES],
    bubble_i: usize,
    bubble_wait: f32,
    wave_t: f32,
    wave_len: f32,
    wave_big: f32,
    birds: [Bird; NBIRDS],
    settled: bool,
    crickets: [Cricket; NCRICKETS],
    cicada: [(f32, f32); 2],
    cicada_bp: [Bq; 2],
    cicada_swell: [Wander; 2],
    frogs: [(f32, f32, f32, f32); 5],
    /// gains reached at the end of the last block (levels glide across a block)
    g: [[f32; 10]; 2],
    /// how many birds sing now, for the meters
    pub singing: u32,
    /// the wind now, gusts and all (for tests and meters)
    pub gust_now: f32,
}

impl Nature {
    pub fn new(sr: f32) -> Self {
        let mut rng = Rng::new(0x1234_5678);
        let ear = |k: f32| Ear {
            leaf_lo: Bq::bp(1450.0 * k, 0.5, sr),
            leaf_hi: Bq::bp(4600.0 * k, 0.55, sr),
            rain_hp: Lp1::new(900.0, sr),
            rain_lp: Lp1::new(8000.0, sr),
            canopy: Bq::bp(1900.0 * k, 0.5, sr),
            roof: [Bq::bp(240.0 * k, 1.3, sr), Bq::bp(780.0 * k, 0.9, sr)],
            floor: Lp1::new(38.0, sr),
            lap: Bq::lp(420.0, 0.7, sr),
            stream: Bq::bp(950.0 * k, 0.45, sr),
            surf_lo: Lp1::new(400.0, sr),
            surf_hi: Lp1::new(1500.0, sr),
            town: Bq::bp(115.0, 0.45, sr),
            walls: [Lp1::new(20_000.0, sr); 2],
            ..Default::default()
        };
        let birds = std::array::from_fn(|_| Bird { sp: Species::Robin, bearing: 0.0, far: 0.5, voice: 0.5, wait: 1.0, left: 0, phrase: Phrase::empty(), t: 0.0, ph: 0.0, singing: false, lp: Lp1::default() });
        let crickets = std::array::from_fn(|k| Cricket { bearing: rng.unit() * 360.0, far: 0.15 + 0.2 * k as f32 * rng.unit().max(0.5), f: rng.range(4150.0, 5150.0), ph: 0.0, t: rng.unit(), rate: rng.range(0.92, 1.08), rest: 0.0 });
        let frogs = std::array::from_fn(|_| (rng.range(0.0, 3.0), rng.range(1150.0, 2300.0), rng.unit() * 360.0, 0.0));
        Nature {
            ear: [ear(0.97), ear(1.03)],
            gust: Wander::default(),
            lull: Wander::default(),
            puff: Default::default(),
            swell: Wander::default(),
            drift: Wander::default(),
            cur: AmbParams::default(),
            drops: [Ping::default(); DROPS],
            drop_i: 0,
            drop_wait: [0.0; 4],
            bubbles: [Ping::default(); BUBBLES],
            bubble_i: 0,
            bubble_wait: 0.0,
            wave_t: 0.0,
            wave_len: 9.0,
            wave_big: 0.7,
            birds,
            settled: false,
            crickets,
            cicada: [(0.0, 5200.0), (0.3, 6100.0)],
            cicada_bp: [Bq::bp(5200.0, 5.0, sr), Bq::bp(6100.0, 5.0, sr)],
            cicada_swell: Default::default(),
            frogs,
            g: [[0.0; 10]; 2],
            singing: 0,
            gust_now: 0.0,
            rng,
        }
    }

    /// Glide towards the engine's numbers (no zipper noise, no jumps).
    fn smooth(&mut self, t: &AmbParams, n: usize, sr: f32) {
        let a = glide(0.4, sr / n as f32);
        let c = &mut self.cur;
        macro_rules! go { ($($f:ident),*) => { $( c.$f += a * (t.$f - c.$f); )* } }
        go!(wind, forest, conifer, water, surf, stream, rain, snow, hard, roof, indoors, birds, night_birds, gulls, insects, cicadas, frogs, temp, town);
        c.yaw = t.yaw;
        c.underwater = t.underwater;
    }

    /// The birds that carry far keep their distance from their own kind: one pigeon, one cuckoo, one crow
    /// within earshot, or their calls run together into a drone.
    fn apart(&mut self, k: usize) {
        let sp = self.birds[k].sp;
        if matches!(sp, Species::Woodpigeon | Species::Cuckoo | Species::Crow | Species::Owl) && (0..NBIRDS).any(|j| j != k && self.birds[j].sp == sp) {
            self.birds[k].sp = match sp {
                Species::Owl => Species::Robin, // it sings under street lamps and the moon
                _ if self.birds[k].voice < 0.5 => Species::GreatTit,
                _ => Species::Robin,
            };
        }
    }

    /// Add the next block to both ears. `send` gets what goes to the reverb.
    pub fn render(&mut self, target: &AmbParams, l: &mut [f32], r: &mut [f32], send: &mut [f32], sr: f32) {
        let n = l.len();
        debug_assert!(n <= BLOCK && r.len() == n && send.len() == n);
        self.smooth(target, n, sr);
        let dt = n as f32 / sr;
        let c = self.cur;
        let open = 1.0 - c.indoors;
        // gusts: a slow weather of lulls, gusts every several seconds, and puffs that reach one ear first
        let lull = self.lull.step(&mut self.rng, 0.05, dt);
        let gust = self.gust.step(&mut self.rng, 0.22, dt);
        let base = c.wind.max(0.0) * (0.35 + 0.5 * lull + 0.9 * gust * gust + 0.12);
        self.gust_now = base;
        // the wash of a wave: gathers, breaks, runs up and drains
        self.wave_t += dt;
        if self.wave_t > self.wave_len {
            self.wave_t = 0.0;
            self.wave_len = self.rng.range(6.5, 11.5);
            self.wave_big = 0.45 + 0.55 * self.rng.unit();
        }
        let wu = self.wave_t / self.wave_len;
        let wave = self.wave_big * if wu < 0.28 { (wu / 0.28).powi(3) } else { (-(wu - 0.28) * 4.2).exp() - 0.0486 * (wu - 0.28) / 0.72 };
        let swell = self.swell.step(&mut self.rng, 0.45, dt);
        let drift = self.drift.step(&mut self.rng, 0.4, dt);
        let mut buf = [[0.0f32; BLOCK]; 2];
        let mut shared = [0.0f32; BLOCK];
        for s in shared[..n].iter_mut() {
            *s = self.rng.next();
        }
        let beds = c.wind > 1e-3 || c.rain > 1e-3 || c.water > 1e-3 || c.surf > 1e-3 || c.stream > 1e-3 || c.town > 1e-3 || self.g.iter().flatten().any(|g| *g > 1e-5);
        if beds {
            for ch in 0..2 {
                let puff = self.puff[ch].step(&mut self.rng, 1.1, dt);
                let w = base * (0.82 + 0.36 * puff);
                let e = &mut self.ear[ch];
                let fl = [e.flutter[0].step(&mut self.rng, 3.2, dt), e.flutter[1].step(&mut self.rng, 7.5, dt)];
                // wind in the ear is pressure from eddies: a red spectrum whose corner climbs with speed
                e.wind[0].set(90.0 + 260.0 * w, sr);
                e.wind[1].set(260.0 + 1500.0 * w * w.min(1.6), sr);
                // it whistles round edges and twigs: tones near 0.2 U / d
                e.howl[0].set_bp(230.0 + 330.0 * w, 9.0, sr);
                e.howl[1].set_bp(520.0 + 560.0 * w, 12.0, sr);
                let hush = 1.0 - 0.6 * c.snow;
                let rain = c.rain * open.max(0.08);
                // heavier rain has bigger drops: lower and rougher
                e.rain_hp.set(1000.0 - 500.0 * c.rain, sr);
                e.rain_lp.set((5600.0 - 2200.0 * c.rain) * (0.5 + 0.5 * c.hard), sr);
                e.surf_lo.set(180.0 + 800.0 * wave, sr);
                e.surf_hi.set(700.0 + 5200.0 * wave, sr);
                let fol = c.forest * w.min(2.0).powf(1.7) * hush;
                let needles = c.conifer;
                let want: [f32; 10] = [
                    // wind: loudness goes with about the square of the speed
                    0.066 * w.powf(1.75).min(3.7) * hush,
                    0.055 * (w - 0.7).max(0.0).powi(2).min(1.2) * (0.3 + drift),
                    fol * (0.10 + 0.14 * needles) * (0.45 + 0.75 * fl[0]),
                    fol * 0.105 * (1.0 - 0.75 * needles) * (0.15 + 1.1 * fl[1] * fl[0] + 0.25 * fl[1]),
                    0.23 * rain.powf(1.35) * (0.75 + 0.35 * c.hard),
                    0.26 * rain.powf(1.1) * c.forest * (0.8 + 0.4 * fl[0]),
                    0.30 * c.rain.powf(1.1) * c.roof,
                    0.45 * c.water * (0.12 + 0.88 * swell * swell),
                    0.17 * c.stream * (0.85 + 0.3 * drift),
                    0.075 * c.town * (0.7 + 0.6 * drift),
                ];
                let g0 = self.g[ch];
                self.g[ch] = want;
                let surf = c.surf;
                let mut g = g0;
                let step: [f32; 10] = std::array::from_fn(|i| (want[i] - g0[i]) / n as f32);
                let out = &mut buf[ch];
                for i in 0..n {
                    for (g, s) in g.iter_mut().zip(&step) {
                        *g += s;
                    }
                    let own = self.rng.next();
                    let x = own * 0.88 + shared[i] * 0.47;
                    let p = e.floor.hp(e.pink.run(x));
                    let wd = e.wind[0].lp(p) * 1.6 + p * 0.35;
                    let wd = e.wind[1].lp(wd);
                    let mut s = wd * g[0] + (e.howl[0].run(p) + e.howl[1].run(p) * 0.7) * g[1] * 9.0;
                    s += e.leaf_lo.run(x) * g[2] + e.leaf_hi.run(x) * g[3];
                    if c.rain > 1e-3 {
                        let hiss = e.rain_lp.lp(e.rain_hp.hp(x));
                        s += hiss * g[4] + e.canopy.run(x) * g[5];
                        s += (e.roof[0].run(x) * 1.5 + e.roof[1].run(x)) * g[6];
                    }
                    if c.water > 1e-3 {
                        s += e.lap.run(p) * g[7];
                    }
                    if surf > 1e-3 {
                        s += (e.surf_lo.lp(p) * 0.9 * (0.12 + wave) + e.surf_hi.lp(x) * 0.16 * (0.05 + wave * wave + 0.35 * wave)) * surf * 0.6;
                    }
                    if c.stream > 1e-3 {
                        s += e.stream.run(x) * g[8];
                    }
                    if c.town > 1e-3 {
                        s += e.town.run(p) * g[9] * 1.4;
                    }
                    out[i] = s;
                }
            }
        }
        let (bl, br) = buf.split_at_mut(1);
        let (bl, br) = (&mut bl[0][..n], &mut br[0][..n]);
        self.rain_drops(bl, br, dt, sr);
        self.brook(bl, br, dt, sr);
        // walls keep the weather out: mostly the low end comes through
        if c.indoors > 0.01 {
            let fc = 20_000.0 * 0.028f32.powf(c.indoors);
            let g = 1.0 - 0.72 * c.indoors;
            // the drumming on the roof is heard from below, so it is spared
            for (ch, b) in [&mut *bl, &mut *br].into_iter().enumerate() {
                let w = &mut self.ear[ch].walls;
                w[0].set(fc, sr);
                w[1].set(fc, sr);
                let roof = c.roof * (c.rain > 0.02) as i32 as f32;
                for s in b.iter_mut() {
                    let y = w[0].lp(*s);
                    let y = w[1].lp(y);
                    *s = y * g + *s * roof * 0.35;
                }
            }
        }
        let mut sing = [0.0f32; BLOCK];
        self.sing(bl, br, &mut sing[..n], dt, sr, open);
        self.creatures(bl, br, dt, sr, open);
        for i in 0..n {
            l[i] += bl[i];
            r[i] += br[i];
            send[i] += (bl[i] + br[i]) * 0.03 + sing[i];
        }
    }

    fn pan(&self, bearing: f32) -> f32 {
        sin1((bearing - self.cur.yaw) / 360.0) * 0.85
    }

    /// The drops you can tell apart, over the hiss of all the others.
    fn rain_drops(&mut self, l: &mut [f32], r: &mut [f32], dt: f32, sr: f32) {
        let c = self.cur;
        let open = 1.0 - c.indoors;
        if c.rain > 0.004 {
            // on the ground, on paving, dripping from leaves, on the roof
            let rates = [(20.0 + 150.0 * c.rain) * open * (1.0 - 0.6 * c.forest), 130.0 * c.rain * c.hard * open, 70.0 * c.rain.sqrt() * c.forest * open, 160.0 * c.rain * c.roof];
            for (k, rate) in rates.into_iter().enumerate() {
                if rate < 0.5 {
                    self.drop_wait[k] = 0.0;
                    continue;
                }
                self.drop_wait[k] -= dt;
                let mut most = 6;
                while self.drop_wait[k] <= 0.0 && most > 0 {
                    most -= 1;
                    let rng = &mut self.rng;
                    let near = rng.unit().powi(5);
                    let (f, ring, g) = match k {
                        0 => (rng.range(1500.0, 5200.0), rng.range(0.0006, 0.0018), 0.012 + 0.10 * near),
                        1 => (rng.range(2600.0, 8200.0), rng.range(0.0008, 0.0035), 0.010 + 0.11 * near),
                        2 => (rng.range(480.0, 1900.0), rng.range(0.0015, 0.004), 0.018 + 0.15 * near),
                        _ => (rng.range(210.0, 1300.0), rng.range(0.003, 0.009), 0.015 + 0.10 * near),
                    };
                    let (gl, gr) = ep(rng.next() * 0.95);
                    let g = g * (0.55 + 0.45 * c.rain) * rng.next().signum();
                    self.drops[self.drop_i] = Ping::strike(f, ring, g * gl, g * gr, sr).after(dt + self.drop_wait[k], sr);
                    self.drop_i = (self.drop_i + 1) % DROPS;
                    self.drop_wait[k] += self.rng.wait(rate);
                }
                self.drop_wait[k] = self.drop_wait[k].max(0.0);
            }
        }
        for d in self.drops.iter_mut().filter(|d| d.left > 0) {
            d.add(l, r);
        }
    }

    /// Running water is bubbles: each rings at a pitch set by its size.
    fn brook(&mut self, l: &mut [f32], r: &mut [f32], dt: f32, sr: f32) {
        let c = self.cur;
        let k = c.stream + 0.16 * c.water + 0.5 * c.underwater as i32 as f32;
        if k > 0.01 {
            self.bubble_wait -= dt;
            let mut most = 5;
            while self.bubble_wait <= 0.0 && most > 0 {
                most -= 1;
                let rng = &mut self.rng;
                let u = rng.unit();
                let f = 380.0 * 9.0f32.powf(u);
                let g = (0.012 + 0.07 * rng.unit().powi(4)) * k.min(1.0).sqrt();
                let (gl, gr) = ep(rng.next() * 0.8);
                // Q of a bubble in water is about 30 at 1 kHz
                self.bubbles[self.bubble_i] = Ping::strike(f, (9.0 / f).clamp(0.003, 0.022), g * gl, g * gr, sr).after(dt + self.bubble_wait, sr);
                self.bubble_i = (self.bubble_i + 1) % BUBBLES;
                self.bubble_wait += self.rng.wait(20.0 + 260.0 * k.min(1.0));
            }
            self.bubble_wait = self.bubble_wait.max(0.0);
        }
        for d in self.bubbles.iter_mut().filter(|d| d.left > 0) {
            d.add(l, r);
        }
    }

    fn sing(&mut self, l: &mut [f32], r: &mut [f32], send: &mut [f32], dt: f32, sr: f32, open: f32) {
        let c = self.cur;
        // rain, wind and a head under water quieten them; the engine has already counted the hour
        let quiet = (1.0 - 1.6 * c.rain).clamp(0.0, 1.0) * (1.25 - 0.55 * c.wind).clamp(0.15, 1.0);
        let life = (c.birds.max(c.gulls)) * quiet;
        self.singing = 0;
        if life < 0.02 {
            self.settled = false;
        } else if !self.settled {
            self.settled = true;
            for k in 0..NBIRDS {
                self.birds[k].settle(&c, &mut self.rng);
                self.apart(k);
            }
        }
        // how many of them are out: all at dawn, one or two on a grey afternoon
        let out = (life * NBIRDS as f32).ceil() as usize;
        for k in 0..NBIRDS {
            let pan = self.pan(self.birds[k].bearing);
            let b = &mut self.birds[k];
            if !b.singing {
                if life < 0.02 || k >= out {
                    continue;
                }
                b.wait -= dt;
                if b.wait > 0.0 {
                    continue;
                }
                if b.left <= 0 {
                    // somewhere else, or another bird
                    b.settle(&c, &mut self.rng);
                    self.apart(k);
                    continue;
                }
                b.left -= 1;
                let (sp, v) = (b.sp, b.voice);
                b.phrase.sing(sp, v, &mut self.rng);
                b.t = 0.0;
                b.singing = true;
                b.lp = Lp1 { a: lp_a(12_000.0 - 8_500.0 * b.far, sr), y: 0.0 };
                // birds of a species pace their songs; more so at a chorus
                let pause = match sp {
                    Species::Robin | Species::Blackbird => 3.5,
                    Species::Wren | Species::Chiffchaff => 5.0,
                    Species::GreatTit => 3.0,
                    Species::Woodpigeon | Species::Cuckoo => 14.0,
                    Species::Crow | Species::Gull => 7.0,
                    Species::Owl => 14.0,
                };
                b.wait = pause * (0.6 + 0.9 * self.rng.unit()) * (1.6 - 0.9 * life.min(1.0));
            }
            self.singing += 1;
            let level = match b.sp {
                Species::Wren | Species::Blackbird => 0.075,
                Species::Woodpigeon => 0.05,
                Species::Owl => 0.085,
                Species::Crow => 0.065,
                Species::Gull => 0.07,
                _ => 0.055,
            } * (1.0 - 0.85 * b.far)
                * open.max(0.12);
            let (gl, gr) = ep(pan);
            let step = 1.0 / sr;
            let mut k = b.phrase.notes[..b.phrase.n].iter().position(|x| b.t < x.at + x.len).unwrap_or(b.phrase.n);
            for i in 0..l.len() {
                b.t += step;
                while k < b.phrase.n && b.t >= b.phrase.notes[k].at + b.phrase.notes[k].len {
                    k += 1;
                }
                if k >= b.phrase.n {
                    b.singing = false;
                    break;
                }
                let nt = &b.phrase.notes[k];
                let t = b.t - nt.at;
                if t < 0.0 {
                    continue;
                }
                let u = t / nt.len;
                let f = nt.f0 + (nt.f1 - nt.f0) * u + nt.f0 * nt.bend * 4.0 * u * (1.0 - u);
                b.ph = (b.ph + f * step) % 2.0;
                // notes swell and close: the syrinx does not click
                let edge = (nt.len * 0.3).min(0.018);
                let a = (t / edge).min(1.0);
                let z = ((nt.len - t) / (edge * 1.4)).clamp(0.0, 1.0);
                let mut e = a * a * (3.0 - 2.0 * a) * z * z * (3.0 - 2.0 * z) * nt.gain;
                if nt.am > 0.0 {
                    e *= 0.62 + 0.38 * sin1(t * nt.am);
                }
                let s = if nt.rough > 0.0 {
                    // a caw: a low rattle of pulses through the throat's formant
                    let n1 = self.rng.next();
                    let base = sin1(b.ph * 0.5 + 0.13 * n1 * nt.rough);
                    let y = sin1(b.ph) * (1.0 - 0.5 * nt.rough) + base * nt.rough * 0.9 + sin1(b.ph * 1.5) * 0.45 * nt.rough + n1 * 0.18 * nt.rough;
                    y * (1.0 - nt.rough * 0.45 * (0.5 + 0.5 * sin1(t * 72.0)))
                } else {
                    sin1(b.ph) + 0.05 * sin1(b.ph * 2.0)
                };
                let y = b.lp.lp(s * e * level);
                l[i] += y * gl;
                r[i] += y * gr;
                send[i] += y * (0.10 + 0.30 * b.far);
            }
        }
    }

    fn creatures(&mut self, l: &mut [f32], r: &mut [f32], dt: f32, sr: f32, open: f32) {
        let c = self.cur;
        let n = l.len();
        let step = 1.0 / sr;
        let quiet = (1.0 - 1.3 * c.rain).clamp(0.0, 1.0) * open.max(0.1);
        let rate = chirp_rate(c.temp);
        if c.insects > 0.01 && rate > 0.05 && quiet > 0.01 {
            // wings rub faster in the warm, and a little higher
            let warm = ((c.temp - 20.0) * 0.012).clamp(-0.15, 0.15);
            for k in 0..NCRICKETS {
                let pan = self.pan(self.crickets[k].bearing);
                let q = &mut self.crickets[k];
                if q.rest > 0.0 {
                    q.rest -= dt;
                    continue;
                }
                let (gl, gr) = ep(pan);
                let g = 0.034 * c.insects * quiet * (1.0 - 0.8 * q.far);
                let period = 1.0 / (rate * q.rate);
                // three or four strokes to a chirp, 17 ms apart at 20 C
                let stroke = 0.030 * (1.0 - 1.5 * warm);
                for i in 0..n {
                    q.t += step;
                    if q.t >= period {
                        q.t -= period;
                        if self.rng.unit() < 0.012 {
                            q.rest = self.rng.range(1.0, 7.0);
                            break;
                        }
                    }
                    let s = q.t / stroke;
                    let u = s.fract();
                    // each stroke sags a little in pitch
                    q.ph = (q.ph + q.f * (1.0 + warm) * (1.0 - 0.012 * u) * step).fract();
                    if s < 4.0 {
                        let e = (u / 0.18).min(1.0) * ((0.72 - u) / 0.3).clamp(0.0, 1.0) * (0.6 + 0.13 * s);
                        let y = (sin1(q.ph) + 0.10 * sin1(q.ph * 2.0)) * e * g;
                        l[i] += y * gl;
                        r[i] += y * gr;
                    }
                }
            }
        }
        if c.cicadas > 0.01 && quiet > 0.01 {
            for k in 0..2 {
                let sw = self.cicada_swell[k].step(&mut self.rng, 0.09, dt);
                let e = ((sw - 0.28) * 2.2).clamp(0.0, 1.0).powi(2) * c.cicadas * quiet * 0.2;
                if e < 1e-5 {
                    continue;
                }
                let (gl, gr) = ep(if k == 0 { -0.5 } else { 0.6 });
                let (ph, _) = &mut self.cicada[k];
                for i in 0..n {
                    // the drum on its flank buckles some 200 times a second, in and out
                    *ph = (*ph + (205.0 + 26.0 * k as f32) * step).fract();
                    let u = *ph;
                    let tick = (1.0 - u * 3.2).max(0.0) + 0.6 * (1.0 - (u - 0.5).abs() * 9.0).max(0.0);
                    let y = self.cicada_bp[k].run(self.rng.next() * tick) * e * 2.0;
                    l[i] += y * gl;
                    r[i] += y * gr;
                }
            }
        }
        if c.frogs > 0.01 && open > 0.2 {
            for k in 0..self.frogs.len() {
                let pan = self.pan(self.frogs[k].2);
                let (t, f, _, ph) = &mut self.frogs[k];
                *t -= dt;
                if *t < 0.0 {
                    let (gl, gr) = ep(pan);
                    let g = 0.045 * c.frogs * open;
                    let len = 0.32;
                    let t0 = -*t - dt;
                    for i in 0..n {
                        let u = (t0 + i as f32 * step) / len;
                        if !(0.0..1.0).contains(&u) {
                            continue;
                        }
                        *ph = (*ph + *f * (0.94 + 0.10 * u) * step).fract();
                        // a rapid pulse train: "rrrib-bit"
                        let pulse = (0.5 + 0.5 * sin1(u * len * 62.0)).powi(3);
                        let e = (u / 0.1).min(1.0) * ((1.0 - u) / 0.15).min(1.0) * pulse;
                        let y = (sin1(*ph) + 0.35 * sin1(*ph * 2.0)) * e * g;
                        l[i] += y * gl;
                        r[i] += y * gr;
                    }
                    if -*t > len {
                        *t = self.rng.range(0.45, 2.6);
                    }
                }
            }
        }
    }
}

/// Render the ambience alone, after `warm` seconds, as interleaved stereo.
#[cfg(test)]
pub(crate) fn render(p: AmbParams, warm: f32, seconds: f32) -> Vec<f32> {
    let sr = 48_000.0;
    let mut m = Nature::new(sr);
    m.cur = p;
    let mut out = vec![];
    let blocks = ((warm + seconds) * sr / BLOCK as f32) as usize;
    let skip = (warm * sr / BLOCK as f32) as usize;
    for b in 0..blocks {
        let (mut l, mut r, mut s) = ([0.0; BLOCK], [0.0; BLOCK], [0.0; BLOCK]);
        m.render(&p, &mut l, &mut r, &mut s, sr);
        if b >= skip {
            for i in 0..BLOCK {
                out.push(l[i]);
                out.push(r[i]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt()
    }
    fn brightness(v: &[f32]) -> f32 {
        let l: Vec<f32> = v.iter().step_by(2).copied().collect();
        let d: f32 = l.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
        let e: f32 = l.iter().map(|x| x * x).sum();
        (d / e.max(1e-12)).sqrt() * 48_000.0 / std::f32::consts::TAU
    }

    #[test]
    fn audio_nature_wind_rises_and_brightens_with_speed() {
        let v: Vec<Vec<f32>> = [0.3, 1.0, 1.9].iter().map(|w| render(AmbParams { wind: *w, ..Default::default() }, 2.0, 12.0)).collect();
        assert!(rms(&v[1]) > 3.0 * rms(&v[0]) && rms(&v[2]) > 1.8 * rms(&v[1]), "{} {} {}", rms(&v[0]), rms(&v[1]), rms(&v[2]));
        assert!(brightness(&v[2]) > brightness(&v[0]), "{} {}", brightness(&v[0]), brightness(&v[2]));
        // gusts: the loudest second is well above the quietest
        let secs: Vec<f32> = v[1].chunks(96_000).map(rms).collect();
        let (lo, hi) = (secs.iter().cloned().fold(9.0, f32::min), secs.iter().cloned().fold(0.0, f32::max));
        assert!(hi > 1.4 * lo, "gusts {lo} {hi}");
    }

    #[test]
    fn audio_nature_rain_follows_intensity_surface_and_shelter() {
        let r = |p: AmbParams| render(p, 1.5, 4.0);
        let (light, heavy) = (r(AmbParams { rain: 0.15, ..Default::default() }), r(AmbParams { rain: 1.0, ..Default::default() }));
        assert!(rms(&heavy) > 3.0 * rms(&light), "{} {}", rms(&light), rms(&heavy));
        let inside = r(AmbParams { rain: 1.0, indoors: 1.0, ..Default::default() });
        assert!(rms(&inside) < 0.3 * rms(&heavy), "walls keep it out: {} {}", rms(&inside), rms(&heavy));
        let roof = r(AmbParams { rain: 1.0, indoors: 1.0, roof: 1.0, ..Default::default() });
        assert!(rms(&roof) > 2.0 * rms(&inside), "and it drums on the roof: {}", rms(&roof));
        assert!(brightness(&roof) < brightness(&heavy));
    }

    #[test]
    fn audio_nature_birds_stop_in_the_rain() {
        let r = |rain: f32| {
            let sr = 48_000.0;
            let mut m = Nature::new(sr);
            let p = AmbParams { birds: 1.0, forest: 1.0, rain, ..Default::default() };
            m.cur = p;
            let mut most = 0;
            for _ in 0..(20.0 * sr) as usize / BLOCK {
                let (mut l, mut r, mut s) = ([0.0; BLOCK], [0.0; BLOCK], [0.0; BLOCK]);
                m.render(&p, &mut l, &mut r, &mut s, sr);
                most = most.max(m.singing);
            }
            most
        };
        assert!(r(0.0) >= 2, "several birds at once in a chorus");
        assert_eq!(r(0.9), 0);
    }

    #[test]
    fn audio_nature_crickets_keep_time_with_the_temperature() {
        assert_eq!(chirp_rate(2.0), 0.0);
        assert!(chirp_rate(28.0) > 1.8 * chirp_rate(15.0));
        let v = |t: f32| rms(&render(AmbParams { insects: 1.0, temp: t, ..Default::default() }, 1.0, 5.0));
        assert!(v(1.0) < 1e-6, "too cold to sing");
        assert!(v(24.0) > 1e-4);
    }

    #[test]
    fn audio_nature_every_song_is_well_formed() {
        let mut rng = Rng::new(3);
        for sp in [Species::GreatTit, Species::Blackbird, Species::Robin, Species::Chiffchaff, Species::Wren, Species::Woodpigeon, Species::Cuckoo, Species::Crow, Species::Gull, Species::Owl] {
            for _ in 0..50 {
                let mut p = Phrase::empty();
                p.sing(sp, rng.unit(), &mut rng);
                assert!(p.n >= 2 && p.len > 0.3 && p.len < 15.0, "{sp:?}: {} notes, {} s", p.n, p.len);
                assert!(p.notes[..p.n].iter().all(|n| n.f0 > 300.0 && n.f0 < 9500.0 && n.f1 > 300.0 && n.f1 < 9500.0), "{sp:?}");
            }
        }
    }
}
