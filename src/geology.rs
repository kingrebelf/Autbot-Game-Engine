//! The making of a planet: plate tectonics, erosion by running water, climate and rivers, simulated once per planet
//! on a map that the terrain is then drawn from.
//!
//! The steps, each fed by the ones before it:
//!
//! 1. **Plates** (`plates`): a dozen or two rigid plates, each turning about its own pole. Where two close, mountains
//!    rise: a wide range with a plateau where continents collide, a coastal range with a trench off it where sea bed
//!    goes under a continent, an arc of islands where it goes under sea bed. Where two part there is a mid-ocean ridge
//!    or, on land, a rift valley. A second, older set of plates leaves worn-down ranges inside the continents.
//! 2. **Climate** (`climate`): the winds of the three circulation cells carry water from the seas over the land. It
//!    rains out over the years' warm belt, where the air climbs a range, and less and less inland; it is dry under the
//!    sinking air near 27 degrees and in the lee of mountains.
//! 3. **Erosion** (`erode`): the land rises by its uplift while rivers cut it down, in proportion to the slope and the
//!    square root of the water that comes down them (the stream power law, solved implicitly), on grids 2 km to 500 m
//!    a cell for a planet of 320 km. What is left has the branching valleys and sharp divides of real land.
//! 4. **Lakes and rivers** (`hydrology`): hollows left by ice, rifts and dry basins fill to their brim or, where more
//!    dries up than runs in, to where the two are equal. Every river runs downhill from its springs to the sea or to
//!    such a basin, and is as wide as the water in it asks for.
//!
//! The result (`GeoMap`) holds, per cell of a latitude/longitude grid: height, temperature, moisture and relief, as the
//! Earth map does (earth.rs), and the river that runs there: where in the cell, which way, how wide, how high.
//!
//! Everything follows from the seed, the planet's radius and the rules (`GeoRules`): the same every
//! time. (Between kinds of machines the last digits of a few functions differ, so a coast may move by a cell.)

use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

pub const W: usize = 4096;
pub const H: usize = 2048;
/// metres added to the height in the map's first channel
pub const OFFSET: f32 = 11000.0;
/// levels (rivers, lakes) are kept in eighths of a metre above the sea
pub const LEVEL_STEP: f32 = 0.125;
/// widths of rivers are kept in sixteenths of a metre
pub const WIDTH_STEP: f32 = 1.0 / 16.0;
/// the smallest stream the map keeps, m3/s (finer water is the terrain detail's: gullies)
pub const Q_MIN: f32 = 0.10;
/// temperature (0 polar .. 1 equatorial) lost per metre of height
pub const LAPSE: f32 = 1.0 / 7000.0;

type V3 = [f32; 3];

/// What a designer may ask of the simulation. Every field follows through to what comes after it: a wetter world has
/// more and wider rivers, deeper valleys and more forest.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GeoRules {
    /// share of the planet under the sea, 0.05..0.95
    pub ocean: f32,
    /// number of plates, 0 = by the seed
    pub plates: u32,
    /// how fast mountains rise, 1 = Earth-like (the highest range about 3 to 4 km)
    pub uplift: f32,
    /// how long the rivers have worked, 1 = Earth-like: below it young and rough, above it old and worn
    pub age: f32,
    /// rainfall, 1 = Earth-like
    pub rain: f32,
    /// warmth added everywhere, in units of the pole-to-equator scale
    pub warmth: f32,
    /// how much colder the poles are, 1 = Earth-like
    pub contrast: f32,
    /// how many lakes, 1 = Earth-like, 0 none
    pub lakes: f32,
    /// land forms asked for by hand
    pub features: Vec<Feature>,
}

impl Default for GeoRules {
    fn default() -> Self {
        GeoRules { ocean: 0.62, plates: 0, uplift: 1.0, age: 1.0, rain: 1.0, warmth: 0.0, contrast: 1.0, lakes: 1.0, features: vec![] }
    }
}

impl GeoRules {
    /// `old` (or the defaults) with the fields that `patch` names changed.
    pub fn patched(old: Option<&GeoRules>, patch: &serde_json::Value) -> Result<GeoRules, String> {
        let o = patch.as_object().ok_or("geology: expected an object, such as {\"ocean\": 0.7, \"age\": 2}, or null")?;
        let mut v = serde_json::to_value(old.cloned().unwrap_or_default()).map_err(|e| e.to_string())?;
        for (k, x) in o {
            // (whole numbers come as 14.0 from the console)
            v[k] = match (k.as_str(), x.as_f64()) {
                ("plates", Some(n)) if n >= 0.0 && n.fract() == 0.0 => serde_json::json!(n as u32),
                _ => x.clone(),
            };
        }
        let r: GeoRules = serde_json::from_value(v).map_err(|e| format!("geology: {e}"))?;
        r.check()?;
        Ok(r)
    }

    /// The rules are ones the simulation can work with.
    pub fn check(&self) -> Result<(), String> {
        let ok = |name: &str, v: f32, lo: f32, hi: f32| if (lo..=hi).contains(&v) { Ok(()) } else { Err(format!("geology.{name} must be {lo} to {hi}, got {v}")) };
        ok("ocean", self.ocean, 0.02, 0.98)?;
        ok("uplift", self.uplift, 0.0, 4.0)?;
        ok("age", self.age, 0.1, 3.0)?;
        ok("rain", self.rain, 0.0, 5.0)?;
        ok("warmth", self.warmth, -0.8, 0.8)?;
        ok("contrast", self.contrast, 0.0, 2.0)?;
        ok("lakes", self.lakes, 0.0, 4.0)?;
        if self.plates > 60 || self.plates == 1 {
            return Err(format!("geology.plates must be 2 to 60, or 0 for the seed's own number, got {}", self.plates));
        }
        if self.features.len() > 64 {
            return Err(format!("geology.features: at most 64, got {}", self.features.len()));
        }
        for (i, f) in self.features.iter().enumerate() {
            let at = |s: String| format!("geology.features[{i}]: {s}");
            if f.path.is_empty() || f.path.len() > 64 {
                return Err(at("path needs 1 to 64 places [lat, lon]".into()));
            }
            if let Some(p) = f.path.iter().find(|p| !(p[0].abs() <= 90.0 && p[1].abs() <= 360.0)) {
                return Err(at(format!("[{}, {}] is not a latitude and longitude in degrees", p[0], p[1])));
            }
            ok("features.width_km", f.width_km, 1.0, 20000.0)?;
            ok("features.strength", f.strength, -3.0, 3.0)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FeatureKind {
    /// a mountain range along the path
    Range,
    /// a rift valley or a deep basin along the path
    Rift,
    /// land raised out of the sea (a continent, an island)
    Land,
    /// land sunk under the sea (a gulf, a strait, an inland sea)
    Sea,
    /// a level high tableland
    Plateau,
    /// low, level country
    Plain,
    /// a hollow that fills to a lake if the climate lets it
    Lake,
    /// more rain than the climate gives (negative strength: less)
    Rain,
}

/// A land form asked for by hand: a path of places (one place = a spot) and how far to both sides it reaches. It goes
/// into the simulation as uplift, crust or rain, so rivers, valleys, climate and biomes form round it by themselves.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feature {
    pub kind: FeatureKind,
    /// latitude, longitude in degrees
    pub path: Vec<[f32; 2]>,
    #[serde(default = "width_default")]
    pub width_km: f32,
    /// 1 = as strong as nature's own strong ones
    #[serde(default = "one")]
    pub strength: f32,
}

fn width_default() -> f32 {
    40.0
}
fn one() -> f32 {
    1.0
}

/// Coarse fields for maps and reports, `CW` x `CH`.
pub const CW: usize = 1024;
pub const CH: usize = 512;
#[derive(Clone, Default)]
pub struct Overview {
    pub plate: Vec<u8>,
    /// metres of uplift per unit of time; negative where the crust sinks
    pub uplift: Vec<f32>,
    /// mm a year
    pub rain: Vec<f32>,
}

pub struct GeoMap {
    /// per cell: height + OFFSET (m), temperature, moisture, relief (the last three 0..65535 for 0..1)
    pub land: Vec<[u16; 4]>,
    /// per cell: [level of the water (LEVEL_STEP above the sea), way, width (WIDTH_STEP m), lake level + 1 or 0]
    /// way: bits 0-2 the neighbour downstream, bit 3 a river is here, bits 4-9 and 10-15 the river's place in the cell
    pub water: Vec<[u16; 4]>,
    pub overview: Overview,
}

// ------------------------------------------------------------------ small tools

fn norm(v: V3) -> V3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
    [v[0] / l, v[1] / l, v[2] / l]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn add(a: V3, b: V3, k: f32) -> V3 {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}
fn ss(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn bump(x: f32, mid: f32, w: f32) -> f32 {
    let t = (x - mid) / w;
    (-t * t).exp()
}

fn hash(x: i32, y: i32, z: i32, s: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ (z as u32).wrapping_mul(0xcb1a_b31f) ^ s.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

struct Rng(u32, i32);
impl Rng {
    fn f(&mut self) -> f32 {
        self.1 += 1;
        (hash(self.1, 77, 13, self.0) >> 8) as f32 / 16_777_216.0
    }
    fn dir(&mut self) -> V3 {
        let z = self.f() * 2.0 - 1.0;
        let a = self.f() * std::f32::consts::TAU;
        let r = (1.0 - z * z).max(0.0).sqrt();
        [r * a.cos(), z, r * a.sin()]
    }
}

/// Gradient noise, about -1..1.
fn noise(p: V3, s: u32) -> f32 {
    let f = [p[0].floor(), p[1].floor(), p[2].floor()];
    let i = [f[0] as i32, f[1] as i32, f[2] as i32];
    let t = [p[0] - f[0], p[1] - f[1], p[2] - f[2]];
    let e = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let u = [e(t[0]), e(t[1]), e(t[2])];
    let g = |dx: i32, dy: i32, dz: i32| -> f32 {
        let h = hash(i[0] + dx, i[1] + dy, i[2] + dz, s);
        let (x, y, z) = (t[0] - dx as f32, t[1] - dy as f32, t[2] - dz as f32);
        match h & 15 {
            0 | 12 => x + y,
            1 | 13 => -x + y,
            2 => x - y,
            3 => -x - y,
            4 => x + z,
            5 => -x + z,
            6 => x - z,
            7 => -x - z,
            8 => y + z,
            9 | 14 => -y + z,
            10 => y - z,
            _ => -y - z,
        }
    };
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = l(g(0, 0, 0), g(1, 0, 0), u[0]);
    let x10 = l(g(0, 1, 0), g(1, 1, 0), u[0]);
    let x01 = l(g(0, 0, 1), g(1, 0, 1), u[0]);
    let x11 = l(g(0, 1, 1), g(1, 1, 1), u[0]);
    l(l(x00, x10, u[1]), l(x01, x11, u[1]), u[2])
}

fn fbm(d: V3, freq: f32, oct: u32, s: u32) -> f32 {
    let (mut a, mut k, mut f, mut n) = (0.0, 1.0, freq, 0.0);
    for o in 0..oct {
        a += k * noise([d[0] * f, d[1] * f, d[2] * f], s.wrapping_add(o * 131));
        n += k;
        k *= 0.5;
        f *= 2.03;
    }
    a / n * 1.5
}

fn fbm_v(d: V3, freq: f32, oct: u32, s: u32) -> V3 {
    [fbm(d, freq, oct, s), fbm(d, freq, oct, s ^ 0x5151), fbm(d, freq, oct, s ^ 0xa2a2)]
}

/// Neighbours in the order of the way bits: east, north-east, north, ... (row numbers grow southwards).
pub const NB: [(i32, i32); 8] = [(1, 0), (1, -1), (0, -1), (-1, -1), (-1, 0), (-1, 1), (0, 1), (1, 1)];

#[derive(Clone)]
struct Grid {
    w: usize,
    h: usize,
    r: f32,
    /// north-south and (per row) east-west size of a cell in metres
    dy: f32,
    dx: Vec<f32>,
}

impl Grid {
    fn new(w: usize, h: usize, r: f32) -> Grid {
        let dy = std::f32::consts::PI * r / h as f32;
        let dx = (0..h).map(|y| (dy * ((90.0 - 180.0 * (y as f32 + 0.5) / h as f32).to_radians()).cos()).max(dy * 0.2)).collect();
        Grid { w, h, r, dy, dx }
    }
    fn n(&self) -> usize {
        self.w * self.h
    }
    fn lat(&self, y: usize) -> f32 {
        std::f32::consts::FRAC_PI_2 - std::f32::consts::PI * (y as f32 + 0.5) / self.h as f32
    }
    fn dir(&self, i: usize) -> V3 {
        let (x, y) = (i % self.w, i / self.w);
        let lat = self.lat(y);
        let lon = std::f32::consts::TAU * (x as f32 + 0.5) / self.w as f32 - std::f32::consts::PI;
        [lat.cos() * lon.cos(), lat.sin(), -lat.cos() * lon.sin()]
    }
    fn nb(&self, i: usize, k: usize) -> Option<usize> {
        let (x, y) = ((i % self.w) as i32, (i / self.w) as i32);
        let (dx, dy) = NB[k];
        let ny = y + dy;
        if ny < 0 || ny >= self.h as i32 {
            return None;
        }
        Some(ny as usize * self.w + (x + dx).rem_euclid(self.w as i32) as usize)
    }
    fn len(&self, i: usize, k: usize) -> f32 {
        let dx = self.dx[i / self.w];
        match k & 3 {
            0 => dx,
            2 => self.dy,
            _ => (dx * dx + self.dy * self.dy).sqrt(),
        }
    }
    fn area(&self, i: usize) -> f32 {
        self.dx[i / self.w] * self.dy
    }
    fn index(&self, d: V3) -> usize {
        let lat = d[1].clamp(-1.0, 1.0).asin();
        let lon = (-d[2]).atan2(d[0]);
        let x = ((lon / std::f32::consts::TAU + 0.5) * self.w as f32) as i32;
        let y = ((0.5 - lat / std::f32::consts::PI) * self.h as f32) as i32;
        y.clamp(0, self.h as i32 - 1) as usize * self.w + x.rem_euclid(self.w as i32) as usize
    }
    fn fill<T: Send, F: Fn(usize) -> T + Sync + Send>(&self, f: F) -> Vec<T> {
        (0..self.n()).into_par_iter().with_min_len(4096).map(f).collect()
    }
}

/// `v` on grid `a` read at cell `i` of grid `b` (smooth: Catmull-Rom, or linear).
fn resample(a: &Grid, v: &[f32], b: &Grid, smooth: bool) -> Vec<f32> {
    if a.w == b.w && a.h == b.h {
        return v.to_vec();
    }
    let kern = |t: f32| -> [f32; 4] {
        if smooth {
            [
                -0.5 * t + t * t - 0.5 * t * t * t,
                1.0 - 2.5 * t * t + 1.5 * t * t * t,
                0.5 * t + 2.0 * t * t - 1.5 * t * t * t,
                -0.5 * t * t + 0.5 * t * t * t,
            ]
        } else {
            [0.0, 1.0 - t, t, 0.0]
        }
    };
    b.fill(|i| {
        let (x, y) = (i % b.w, i / b.w);
        let fx = (x as f32 + 0.5) * a.w as f32 / b.w as f32 - 0.5;
        let fy = (y as f32 + 0.5) * a.h as f32 / b.h as f32 - 0.5;
        let (x0, y0) = (fx.floor(), fy.floor());
        let (kx, ky) = (kern(fx - x0), kern(fy - y0));
        let mut s = 0.0;
        for (j, wy) in ky.iter().enumerate() {
            let yy = (y0 as i32 + j as i32 - 1).clamp(0, a.h as i32 - 1) as usize;
            for (k, wx) in kx.iter().enumerate() {
                let xx = (x0 as i32 + k as i32 - 1).rem_euclid(a.w as i32) as usize;
                s += wy * wx * v[yy * a.w + xx];
            }
        }
        s
    })
}

/// A few passes of a 1-2-1 blur.
fn blur(g: &Grid, v: &[f32], passes: usize) -> Vec<f32> {
    let mut a = v.to_vec();
    for _ in 0..passes {
        let t: Vec<f32> = g.fill(|i| {
            let (x, y) = (i % g.w, i / g.w);
            let r = y * g.w;
            0.25 * a[r + (x + g.w - 1) % g.w] + 0.5 * a[i] + 0.25 * a[r + (x + 1) % g.w]
        });
        a = g.fill(|i| {
            let y = i / g.w;
            let (u, d) = (if y > 0 { i - g.w } else { i }, if y + 1 < g.h { i + g.w } else { i });
            0.25 * t[u] + 0.5 * t[i] + 0.25 * t[d]
        });
    }
    a
}

// ------------------------------------------------------------------ hand-made features

/// How much of a feature is at a direction: 1 along its path, 0 from its width on (its edge frayed by a noise).
fn feature_at(f: &Feature, d: V3, radius: f32, seed: u32) -> f32 {
    let p = |ll: [f32; 2]| -> V3 {
        let (la, lo) = (ll[0].to_radians(), ll[1].to_radians());
        [la.cos() * lo.cos(), la.sin(), -la.cos() * lo.sin()]
    };
    let w = (f.width_km * 1000.0 / radius).max(1e-4);
    let mut best = f32::MAX;
    if f.path.len() == 1 {
        best = 2.0 * (0.5 * (1.0 - dot(d, p(f.path[0]))).max(0.0).sqrt() * std::f32::consts::SQRT_2).min(1.0).asin();
    }
    for s in f.path.windows(2) {
        let (a, b) = (p(s[0]), p(s[1]));
        let ab = add(b, a, -1.0);
        let t = (dot(add(d, a, -1.0), ab) / dot(ab, ab).max(1e-9)).clamp(0.0, 1.0);
        let q = norm(add(a, ab, t));
        let e = add(d, q, -1.0);
        best = best.min(dot(e, e).sqrt());
    }
    let fray = 1.0 + 0.35 * fbm(d, 1.5 / w, 4, seed ^ 0xfea7);
    1.0 - ss(0.35, 1.0, best / w / fray.max(0.3))
}

fn features(rules: &GeoRules, kind: FeatureKind, d: V3, r: f32, seed: u32) -> f32 {
    rules.features.iter().filter(|f| f.kind == kind && !f.path.is_empty()).map(|f| f.strength * feature_at(f, d, r, seed)).sum()
}

// ------------------------------------------------------------------ 1. plates

struct Crust {
    /// uplift, metres per unit of time (young mountains about 1)
    uplift: Vec<f32>,
    /// the height the crust floats at: the sea bed, and the start of the land
    base: Vec<f32>,
    /// > 0 inside a continent
    cont: Vec<f32>,
    /// 1 where a rift or a sinking basin holds water back
    basin: Vec<f32>,
    plate: Vec<u8>,
}

struct Plate {
    at: V3,
    weight: f32,
    /// angular velocity (the axis is the plate's pole)
    spin: V3,
}

fn make_plates(n: usize, rng: &mut Rng) -> Vec<Plate> {
    let mut out: Vec<Plate> = vec![];
    for _ in 0..n {
        // (the candidate furthest from the plates so far, of a few: plates of like size, not all alike)
        let mut best = (rng.dir(), -1.0f32);
        for _ in 0..4 {
            let c = rng.dir();
            let d = out.iter().map(|p| 1.0 - dot(p.at, c)).fold(4.0f32, f32::min);
            if d > best.1 {
                best = (c, d);
            }
        }
        let s = rng.dir();
        let k = 0.4 + 0.9 * rng.f();
        out.push(Plate { at: best.0, weight: 0.75 + 0.6 * rng.f(), spin: [s[0] * k, s[1] * k, s[2] * k] });
    }
    out
}

/// Which plate a place is on, its edges bent by noise.
fn plate_of(plates: &[Plate], d: V3, seed: u32) -> usize {
    let q = add(add(d, fbm_v(d, 1.7, 3, seed ^ 0x91), 0.34), fbm_v(d, 9.0, 3, seed ^ 0x92), 0.035);
    let q = norm(q);
    let mut best = (0, f32::MAX);
    for (i, p) in plates.iter().enumerate() {
        let a = (1.0 - dot(q, p.at)) * p.weight;
        if a < best.1 {
            best = (i, a);
        }
    }
    best.0
}

/// Distance (in radii) to the nearest plate edge, and the edge cell it is measured from.
fn edge_distance(g: &Grid, plate: &[u8]) -> (Vec<f32>, Vec<u32>) {
    let mut dist = vec![f32::MAX; g.n()];
    let mut from = vec![u32::MAX; g.n()];
    let mut heap = BinaryHeap::new();
    let key = |d: f32| Reverse((d * 1.0e6) as u32);
    for i in 0..g.n() {
        if (0..8).any(|k| g.nb(i, k).is_some_and(|j| plate[j] != plate[i])) {
            dist[i] = 0.0;
            from[i] = i as u32;
            heap.push((key(0.0), i as u32));
        }
    }
    while let Some((Reverse(k), i)) = heap.pop() {
        let i = i as usize;
        if k > (dist[i] * 1.0e6) as u32 {
            continue;
        }
        for q in 0..8 {
            let Some(j) = g.nb(i, q) else { continue };
            // (measured straight to the edge cell, not along the grid's steps)
            let e = add(g.dir(j), g.dir(from[i] as usize), -1.0);
            let d = dot(e, e).sqrt();
            if plate[j] == plate[i] && d < dist[j] - 1.0e-6 {
                dist[j] = d;
                from[j] = from[i];
                heap.push((key(d), j as u32));
            }
        }
    }
    (dist, from)
}

/// Per edge cell: how fast the plates close (> 0) or part (< 0) there, and the plate on the other side.
fn edge_motion(g: &Grid, plate: &[u8], plates: &[Plate], from: &[u32]) -> Vec<(f32, u8)> {
    let mut edges: Vec<u32> = from.iter().copied().filter(|&f| f != u32::MAX).collect();
    edges.par_sort_unstable();
    edges.dedup();
    let mut out = vec![(0.0, 0u8); g.n()];
    let found: Vec<(u32, f32, u8)> = edges
        .par_iter()
        .map(|&e| {
            let i = e as usize;
            let (x, y) = ((i % g.w) as i32, (i / g.w) as i32);
            let c = g.dir(i);
            // the neighbours across, over a window: the edge's own direction, free of its small bends
            let (rx, ry) = ((9.0 * g.dy / g.dx[y as usize]).min(45.0) as i32, 9);
            let mut n = [0.0f32; 3];
            let mut other = [0u32; 64];
            for dy in -ry..=ry {
                let yy = y + dy;
                if yy < 0 || yy >= g.h as i32 {
                    continue;
                }
                for dx in (-rx..=rx).step_by((rx / 9).max(1) as usize) {
                    let j = yy as usize * g.w + (x + dx).rem_euclid(g.w as i32) as usize;
                    if plate[j] != plate[i] {
                        n = add(n, add(g.dir(j), c, -1.0), 1.0);
                        other[plate[j] as usize & 63] += 1;
                    }
                }
            }
            let n = norm(add(n, c, -dot(n, c)));
            let o = (0..64).max_by_key(|&k| other[k]).unwrap_or(0);
            let v = add(cross(plates[plate[i] as usize].spin, c), cross(plates[o].spin, c), -1.0);
            (e, dot(v, n), o as u8)
        })
        .collect();
    for (e, c, o) in found {
        out[e as usize] = (c, o);
    }
    out
}

fn crust(g: &Grid, seed: u32, rules: &GeoRules) -> Crust {
    let mut rng = Rng(seed ^ 0x7ec7, 0);
    let n = if rules.plates > 0 { rules.plates.clamp(2, 60) as usize } else { 13 + (rng.f() * 7.0) as usize };
    let plates = make_plates(n, &mut rng);
    let plate: Vec<u8> = g.fill(|i| plate_of(&plates, g.dir(i), seed) as u8);

    // the continents: old cores riding on some of the plates, their outlines noise; as much of them as the rules ask
    let cores: Vec<(V3, f32, f32)> = (0..n).filter(|k| k * 5 % n < (n * 3).div_ceil(5)).map(|k| {
        let j = rng.dir();
        (norm(add(plates[k].at, j, 0.35)), 0.38 + 0.40 * rng.f(), 0.7 + 0.5 * rng.f())
    }).collect();
    let raw: Vec<f32> = g.fill(|i| {
        let d = g.dir(i);
        let q = norm(add(d, fbm_v(d, 2.2, 4, seed ^ 0xc0), 0.28));
        let mut c = 0.0f32;
        for (at, w, s) in &cores {
            let e = add(q, *at, -1.0);
            c = c.max(s * (-dot(e, e) / (w * w)).exp());
        }
        c + 0.34 * fbm(d, 1.6, 7, seed ^ 0xc1) + 0.10 * fbm(d, 7.0, 6, seed ^ 0xc2)
    });
    let mut srt: Vec<(f32, f32)> = (0..g.n()).step_by(7).map(|i| (raw[i], g.area(i))).collect();
    srt.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f32 = srt.iter().map(|s| s.1).sum();
    let mut acc = 0.0;
    let cut = srt.iter().find(|s| { acc += s.1; acc >= rules.ocean.clamp(0.02, 0.98) * total }).map_or(0.0, |s| s.0);
    let spread = 0.3f32;
    let cont: Vec<f32> = g.fill(|i| {
        let d = g.dir(i);
        let c = (raw[i] - cut) / spread;
        let l = features(rules, FeatureKind::Land, d, g.r, seed);
        let s = features(rules, FeatureKind::Sea, d, g.r, seed);
        c + 1.2 * l - 1.4 * s
    });

    let (dist, from) = edge_distance(g, &plate);
    let motion = edge_motion(g, &plate, &plates, &from);
    // the plates of an older age: their seams are the worn ranges inside the continents
    let mut rng2 = Rng(seed ^ 0x01d5, 0);
    let old_plates = make_plates(11, &mut rng2);
    let old: Vec<u8> = g.fill(|i| plate_of(&old_plates, g.dir(i), seed ^ 0x01d) as u8);
    let (odist, ofrom) = edge_distance(g, &old);
    let omotion = edge_motion(g, &old, &old_plates, &ofrom);

    let cells: Vec<(f32, f32, f32)> = g.fill(|i| {
        let d = g.dir(i);
        let c = cont[i];
        let land = ss(-0.10, 0.12, c);
        let mut up = 0.0f32;
        let mut sink = 0.0f32;
        let mut basin = 0.0f32;
        // along a range its strength comes and goes: massifs and passes, and its line sways
        let along = (0.75 + 1.0 * fbm(d, 5.0, 3, seed ^ 0xa1)).clamp(0.15, 1.5);
        if from[i] != u32::MAX {
            let e = from[i] as usize;
            let (close, other) = motion[e];
            let l = (dist[i] + 0.012 * fbm(d, 12.0, 3, seed ^ 0xa2)).max(0.0);
            // the other side's crust, a little way across the edge
            let x = g.dir(e);
            let away = norm(add(x, d, -1.0));
            let oc = cont[g.index(norm(add(x, away, if dist[i] > 1e-4 { 0.045 } else { 0.0 })))];
            let oland = ss(-0.10, 0.12, oc);
            let over = plate[i] < other; // which of two like plates rides over
            if close > 0.12 {
                let s = ((close - 0.12) * 1.3).min(1.35);
                // continent against continent: a broad high range, a plateau behind it on the side that rides over
                let wide = if over { 1.25 } else { 0.8 };
                let coll = bump(l, 0.02, 0.055 * wide) + if over { 0.42 * ss(0.03, 0.07, l) * (1.0 - ss(0.15, 0.22, l)) } else { 0.0 };
                // sea bed under a continent: a range along the coast, a lower one inland
                let ande = 0.95 * bump(l, 0.034, 0.024) + 0.30 * bump(l, 0.095, 0.022);
                up += s * land * along * (oland * coll + (1.0 - oland) * ande);
                // sea bed under sea bed: an arc of volcanic islands, and the trench before it
                if over {
                    let isl = ss(0.05, 0.45, fbm(d, 22.0, 2, seed ^ 0xa3));
                    up += s * (1.0 - land) * (1.0 - oland) * 0.85 * bump(l, 0.032, 0.011) * (0.25 + 1.2 * isl);
                } else {
                    sink += s * (1.0 - land) * 2600.0 * bump(l, 0.006, 0.011);
                }
                sink += s * (1.0 - land) * oland * 2600.0 * bump(l, 0.006, 0.011);
            } else if close < -0.12 {
                let s = ((-close - 0.12) * 1.3).min(1.2);
                // parting on land: a rift, its floor sunk between raised shoulders; at sea the ridge (in `base`)
                let wid = (0.6 + 1.1 * fbm(d, 7.0, 3, seed ^ 0xa5)).clamp(0.0, 1.4);
                let floor = bump(l, 0.0, 0.0035 + 0.0065 * wid) * ss(0.1, 0.5, wid);
                up += s * land * oland * (0.32 * bump(l, 0.024, 0.012) - 0.25 * floor);
                basin = basin.max(s * land * oland * floor);
                sink -= (1.0 - land) * s * 900.0 * (-l / 0.07).exp();
            }
        }
        if ofrom[i] != u32::MAX && omotion[ofrom[i] as usize].0 > 0.05 {
            let s = (omotion[ofrom[i] as usize].0 * 0.42).min(0.42);
            up += land * s * (bump(odist[i], 0.0, 0.030) + 0.4 * bump(odist[i], 0.06, 0.02)) * along;
        }
        up *= 0.62 * rules.uplift * (0.8 + 0.7 * fbm(d, 26.0, 4, seed ^ 0xa4)).clamp(0.25, 1.6);
        up += 0.9 * features(rules, FeatureKind::Range, d, g.r, seed) * (0.6 + 0.6 * along);
        let pl = features(rules, FeatureKind::Plateau, d, g.r, seed);
        let rf = features(rules, FeatureKind::Rift, d, g.r, seed);
        let lk = features(rules, FeatureKind::Lake, d, g.r, seed);
        let plain = features(rules, FeatureKind::Plain, d, g.r, seed).clamp(0.0, 1.0);
        up += 0.5 * pl - 0.35 * rf;
        up *= 1.0 - 0.95 * plain;
        basin = basin.max(rf).max(lk);
        // the slow swell of the continents: tablelands and low basins, so inland country is not all one height
        let swell = fbm(d, 3.1, 4, seed ^ 0xb1);
        up += land * (0.028 + 0.075 * ss(0.05, 0.5, swell) + 0.03 * ss(0.1, 0.6, c)) * (1.0 - plain);
        // the sea bed: a shelf, a slope, the deep plains, deeper the older the crust
        let deep = 1.0 - ss(-0.42, -0.13, c);
        let bed = -90.0 * ss(0.0, 0.13, -c) - 2300.0 * deep - 500.0 * deep * ss(0.0, 0.5, dist[i]) + 260.0 * fbm(d, 14.0, 5, seed ^ 0xb2) * (0.15 + deep);
        let base = if c > 0.0 { 25.0 * ss(0.0, 0.3, c) + 8.0 } else { bed.min(-1.5) } - sink * (1.0 - land);
        (up, base, basin)
    });
    Crust { uplift: cells.iter().map(|c| c.0).collect(), base: cells.iter().map(|c| c.1).collect(), basin: cells.iter().map(|c| c.2).collect(), cont, plate }
}

// ------------------------------------------------------------------ 2. climate

struct Climate {
    /// 0 polar .. 1 equatorial, at sea level (the height is taken off where it is used)
    temp0: Vec<f32>,
    /// mm a year
    rain: Vec<f32>,
}

/// Temperature at sea level: by latitude (Terra's own scale, biomes.rs `far_tm`), colder far inland in high latitudes.
fn sea_temp(lat: f32, rules: &GeoRules) -> f32 {
    let phi = lat.abs() / std::f32::consts::FRAC_PI_2;
    1.0 + rules.warmth - 1.08 * phi.powf(1.35) * rules.contrast
}

fn climate(g: &Grid, h: &[f32], seed: u32, rules: &GeoRules) -> Climate {
    let hs = blur(g, &h.iter().map(|h| h.max(0.0)).collect::<Vec<_>>(), 14);
    // the winds (east, north; about 1 a unit): trades, westerlies, polar easterlies, each leaning towards or away
    // from the equator, bent by the great pressure systems (noise)
    let wind: Vec<(f32, f32)> = g.fill(|i| {
        let lat = g.lat(i / g.w);
        let d = g.dir(i);
        let a = lat.abs().to_degrees() + 5.0 * fbm(d, 2.5, 2, seed ^ 0xd1);
        let u = -(1.0 - ss(24.0, 33.0, a)) + ss(27.0, 38.0, a) * (1.0 - ss(56.0, 66.0, a)) * 1.25 - 0.6 * ss(60.0, 72.0, a);
        let v = -0.45 * (1.0 - ss(22.0, 32.0, a)) * ss(1.0, 9.0, a) + 0.32 * ss(32.0, 42.0, a) * (1.0 - ss(55.0, 65.0, a)) - 0.25 * ss(62.0, 74.0, a);
        (u + 0.35 * fbm(d, 3.3, 2, seed ^ 0xd2), v * lat.signum() + 0.35 * fbm(d, 3.3, 2, seed ^ 0xd3))
    });
    let temp0: Vec<f32> = (0..g.n()).map(|i| sea_temp(g.lat(i / g.w), rules) + 0.03 * fbm(g.dir(i), 3.0, 3, seed ^ 0xd4)).collect();
    // how readily air gives up its water: rising near the equator and along the polar front, sinking near 27 degrees
    let belt: Vec<f32> = g.fill(|i| {
        let a = g.lat(i / g.w).abs().to_degrees() + 4.0 * fbm(g.dir(i), 3.0, 2, seed ^ 0xd5);
        0.42 + 1.5 * bump(a, 0.0, 12.0) + 1.0 * bump(a, 50.0, 14.0) - 0.30 * bump(a, 26.0, 9.0) + 0.1 * ss(60.0, 90.0, a)
    });
    // the climb of the air along the wind, metres a cell
    let climb: Vec<f32> = g.fill(|i| {
        let (x, y) = (i % g.w, i / g.w);
        let r = y * g.w;
        let gx = (hs[r + (x + 1) % g.w] - hs[r + (x + g.w - 1) % g.w]) * 0.5 * (g.dy / g.dx[y]);
        let gy = (hs[if y > 0 { i - g.w } else { i }] - hs[if y + 1 < g.h { i + g.w } else { i }]) * 0.5;
        gx * wind[i].0 + gy * wind[i].1
    });
    // water in the air, carried downwind one cell a step until it settles
    let mut q: Vec<f32> = g.fill(|i| if h[i] <= 0.0 { 0.5 } else { 0.2 });
    let sat: Vec<f32> = (0..g.n()).map(|i| (3.0 * (temp0[i] - hs[i] * LAPSE - 0.55)).exp().clamp(0.05, 4.2)).collect();
    let mut rain = vec![0.0f32; g.n()];
    let steps = g.w;
    for s in 0..steps {
        let next: Vec<(f32, f32)> = g.fill(|i| {
            let (x, y) = ((i % g.w) as f32, (i / g.w) as f32);
            let (u, v) = wind[i];
            let fx = x - u * (g.dy / g.dx[i / g.w]).min(4.0);
            let fy = (y + v).clamp(0.0, g.h as f32 - 1.001);
            let (x0, y0) = (fx.floor(), fy.floor());
            let (tx, ty) = (fx - x0, fy - y0);
            let at = |xx: f32, yy: f32| q[(yy as usize).min(g.h - 1) * g.w + (xx as i32).rem_euclid(g.w as i32) as usize];
            let mut w = (at(x0, y0) * (1.0 - tx) + at(x0 + 1.0, y0) * tx) * (1.0 - ty) + (at(x0, y0 + 1.0) * (1.0 - tx) + at(x0 + 1.0, y0 + 1.0) * tx) * ty;
            let sea = h[i] <= 0.0;
            // the sea fills the air up; wet ground gives some back
            w += (sat[i] - w).max(0.0) * if sea { 0.10 } else { 0.022 };
            let rate = (0.016 * belt[i] * (0.4 + 0.9 * (w / sat[i]).min(1.6)) + 0.0008 * climb[i].max(0.0)) * if climb[i] < 0.0 { 1.0 / (1.0 - 0.012 * climb[i]) } else { 1.0 };
            let over = (w - 1.25 * sat[i]).max(0.0) * 0.5;
            let p = (w * rate.clamp(0.0, 0.5) + over).min(w);
            (w - p, p)
        });
        q = next.iter().map(|n| n.0).collect();
        if s + 60 >= steps {
            for (r, n) in rain.iter_mut().zip(&next) {
                *r += n.1 / 60.0;
            }
        }
    }
    let rain = blur(g, &rain, 6);
    // (in mm: the middle of the land's rain is Earth's, about 720)
    let (mut a, mut w) = (0.0f64, 0.0f64);
    for i in 0..g.n() {
        if h[i] > 0.0 {
            a += (rain[i] * g.area(i)) as f64;
            w += g.area(i) as f64;
        }
    }
    let k = if w > 0.0 { 760.0 / (a / w).max(1e-9) } else { 1.0 } as f32;
    let rain = g.fill(|i| {
        let f = features(rules, FeatureKind::Rain, g.dir(i), g.r, seed);
        ((rain[i] * k).min(6500.0) * rules.rain * (1.0 + 0.9 * f).max(0.0) + 900.0 * f.max(0.0)).max(5.0)
    });
    Climate { temp0, rain }
}

/// What the sun could dry up in a year, mm.
fn thirst(t: f32) -> f32 {
    350.0 + 1000.0 * t.max(0.0)
}
/// The engine's moisture scale (biomes.rs) from rain and warmth: about 0.6 where rain and thirst are equal.
fn moisture(rain: f32, t: f32) -> f32 {
    1.0 - (-0.95 * rain / thirst(t)).exp()
}
/// Water that runs off, mm a year.
fn runoff(rain: f32, t: f32) -> f32 {
    let r = rain / thirst(t);
    rain * r / (1.0 + r)
}

// ------------------------------------------------------------------ 3. erosion

struct Flow {
    /// the cell each cell drains to (itself: the sea)
    to: Vec<u32>,
    /// land cells, each after the one it drains to
    order: Vec<u32>,
    /// height with every hollow filled to its brim
    fill: Vec<f32>,
}

/// Fill the hollows from the sea inland (priority flood) and find which way every cell drains.
fn drain(g: &Grid, h: &[f32], sea: &[bool]) -> Flow {
    let n = g.n();
    let mut fill = h.to_vec();
    let mut seen: Vec<bool> = sea.to_vec();
    let mut heap: BinaryHeap<(Reverse<i32>, Reverse<u32>)> = BinaryHeap::new();
    let mut order: Vec<u32> = vec![];
    // (millimetres: whole numbers sort the same everywhere)
    let key = |v: f32| Reverse((v * 1000.0) as i32);
    for i in 0..n {
        if sea[i] && (0..8).any(|k| g.nb(i, k).is_some_and(|j| !sea[j])) {
            heap.push((key(h[i].min(0.0)), Reverse(i as u32)));
        }
    }
    // (a planet without a sea: the lowest place drains it)
    if heap.is_empty() {
        let low = (0..n).min_by(|a, b| h[*a].total_cmp(&h[*b])).unwrap_or(0);
        seen[low] = true;
        heap.push((key(h[low]), Reverse(low as u32)));
    }
    while let Some((_, Reverse(i))) = heap.pop() {
        let i = i as usize;
        if !sea[i] {
            order.push(i as u32);
        }
        let lv = if sea[i] { 0.0 } else { fill[i] };
        for k in 0..8 {
            let Some(j) = g.nb(i, k) else { continue };
            if !seen[j] {
                seen[j] = true;
                fill[j] = h[j].max(lv + 0.004);
                heap.push((key(fill[j]), Reverse(j as u32)));
            }
        }
    }
    let to = g.fill(|i| {
        if sea[i] {
            return i as u32;
        }
        let mut best = (i, 0.0f32);
        for k in 0..8 {
            let Some(j) = g.nb(i, k) else { continue };
            let jit = 0.62 + 0.76 * (hash(i as i32, k as i32, 9, 0x31) & 0xffff) as f32 / 65535.0;
            let s = (fill[i] - if sea[j] { fill[j].min(0.0) } else { fill[j] }) / g.len(i, k) * jit;
            if s > best.1 {
                best = (j, s);
            }
        }
        best.0 as u32
    });
    Flow { to, order, fill }
}

fn step_len(g: &Grid, i: usize, j: usize) -> f32 {
    let dx = ((i % g.w) as i32 - (j % g.w) as i32).unsigned_abs();
    let ew = if dx == 0 { 0.0 } else { g.dx[i / g.w] };
    let ns = if i / g.w == j / g.w { 0.0 } else { g.dy };
    (ew * ew + ns * ns).sqrt().max(1.0)
}

#[allow(clippy::too_many_arguments)]
fn erode(g: &Grid, h: &mut Vec<f32>, sea: &[bool], uplift: &[f32], wet: &[f32], hard: &[f32], steps: usize, dt: f32) {
    // slope 0.3 on two square kilometres of land that rises by one unit a unit of time (for Terra; the same shape on
    // a planet of any size, since slope times length is what the law keeps)
    let k = 1.0 / (0.3 * 1414.0) * 320_000.0 / g.r * (g.r / 320_000.0);
    let steepest = 0.72 * 320_000.0 / g.r;
    for _ in 0..steps {
        let f = drain(g, h, sea);
        let mut a: Vec<f32> = (0..g.n()).map(|i| g.area(i) * wet[i]).collect();
        for &i in f.order.iter().rev() {
            let j = f.to[i as usize] as usize;
            if j != i as usize {
                a[j] += a[i as usize];
            }
        }
        for &i in &f.order {
            let i = i as usize;
            let j = f.to[i] as usize;
            if i == j {
                continue;
            }
            let l = step_len(g, i, j);
            let base = if sea[j] { 0.0 } else { h[j] };
            let c = k * dt * a[i].sqrt() / l / hard[i];
            let v = (h[i] + dt * uplift[i] + c * base) / (1.0 + c);
            h[i] = v.min(base + steepest * hard[i].min(1.3) * l).max(base + 0.02);
        }
    }
}

// ------------------------------------------------------------------ 4. lakes and rivers

struct Hydro {
    /// m3/s
    flow: Vec<f32>,
    to: Vec<u32>,
    /// level of the lake over a cell, or NaN
    lake: Vec<f32>,
    order: Vec<u32>,
}

fn hydrology(g: &Grid, h: &mut [f32], sea: &[bool], run: &[f32], dry: &[f32]) -> Hydro {
    let f = drain(g, h, sea);
    // the hollows, each with its cells; its brim is where its lowest cell in drainage order spills
    let mut id = vec![0u32; g.n()];
    let mut lakes: Vec<Vec<u32>> = vec![vec![]];
    for &i in &f.order {
        let i = i as usize;
        if f.fill[i] > h[i] + 1.5 && id[i] == 0 {
            let n = lakes.len() as u32;
            let mut cells = vec![i as u32];
            id[i] = n;
            let mut at = 0;
            while at < cells.len() {
                let c = cells[at] as usize;
                at += 1;
                for k in 0..8 {
                    if let Some(j) = g.nb(c, k)
                        && id[j] == 0 && !sea[j] && f.fill[j] > h[j] + 0.05 && (f.fill[j] - f.fill[c]).abs() < 1.0
                    {
                        id[j] = n;
                        cells.push(j as u32);
                    }
                }
            }
            lakes.push(cells);
        }
    }
    let secs = 3.156e7f32;
    let mut flow: Vec<f32> = (0..g.n()).map(|i| if sea[i] { 0.0 } else { g.area(i) * run[i] * 0.001 / secs }).collect();
    let mut lake = vec![f32::NAN; g.n()];
    // upstream first; a lake's cells come together where the water leaves it: its first cell in `order`
    let mut out_of = vec![0u32; g.n()];
    for (n, l) in lakes.iter().enumerate().skip(1) {
        out_of[l[0] as usize] = n as u32;
    }
    for &i in f.order.iter().rev() {
        let i = i as usize;
        if out_of[i] != 0 {
            let cells = &lakes[out_of[i] as usize];
            let brim = f.fill[i];
            let need = |c: usize| g.area(c) * dry[c].max(0.0) * 0.001 / secs;
            let all: f32 = cells.iter().map(|&c| need(c as usize)).sum();
            let deep = cells.iter().map(|&c| brim - h[c as usize]).fold(0.0f32, f32::max);
            if cells.len() < 5 || deep < 4.0 {
                // (too small to be a lake: silted up)
                for &c in cells {
                    h[c as usize] = f.fill[c as usize];
                }
            } else if flow[i] >= all {
                flow[i] -= all;
                for &c in cells {
                    lake[c as usize] = brim;
                }
            } else {
                // more dries up than runs in: the lake stands lower, and nothing leaves it
                let mut by: Vec<u32> = cells.clone();
                by.sort_by(|a, b| h[*a as usize].total_cmp(&h[*b as usize]).then(a.cmp(b)));
                let mut used = 0.0;
                let mut lv = h[by[0] as usize];
                for &c in &by {
                    used += need(c as usize);
                    if used > flow[i] {
                        break;
                    }
                    lv = h[c as usize] + 0.5;
                }
                if by.iter().filter(|c| h[**c as usize] < lv).count() >= 4 {
                    for &c in cells {
                        lake[c as usize] = lv;
                    }
                }
                flow[i] = 0.0;
            }
        }
        let j = f.to[i] as usize;
        if j != i {
            flow[j] += flow[i];
        }
    }
    Hydro { flow, to: f.to, lake, order: f.order }
}

// ------------------------------------------------------------------ the whole

pub fn river_width(q: f32) -> f32 {
    // (Leopold and Maddock's rule for rivers at their banks, a little wide so that brooks show)
    (4.6 * q.max(0.0).sqrt()).clamp(1.5, 190.0)
}

/// Make a planet. `progress` is told what is being worked on, 0..1.
pub fn generate(seed: u32, radius: f64, rules: &GeoRules, progress: &(dyn Fn(&str, f32) + Sync)) -> GeoMap {
    let r = radius as f32;
    let g0 = Grid::new(CW, CH, r);
    progress("moving the plates", 0.02);
    let c = crust(&g0, seed, rules);
    let sea0: Vec<bool> = c.cont.iter().zip(&c.base).zip(&c.uplift).map(|((k, b), u)| *k <= 0.0 && b + u * 2600.0 <= 0.0).collect();
    let rock = |d: V3| ((fbm(d, 9.0, 4, seed ^ 0xe1) * 0.9 + fbm(d, 45.0, 3, seed ^ 0xe5) * 0.8).exp()).clamp(0.3, 3.0);
    let hard0: Vec<f32> = g0.fill(|i| rock(g0.dir(i)));
    // the first land: the crust's own height, with the noise that starts the valleys
    let mut h: Vec<f32> = g0.fill(|i| if sea0[i] { c.base[i] + c.uplift[i].max(0.0) * 2600.0 } else { c.base[i].max(4.0) + 30.0 * (1.0 + fbm(g0.dir(i), 30.0, 5, seed ^ 0xe2)) + c.uplift[i].max(0.0) * 500.0 });
    let even = vec![0.6f32; g0.n()];
    progress("raising mountains", 0.10);
    let n0 = (90.0 * rules.age.clamp(0.1, 3.0)) as usize;
    erode(&g0, &mut h, &sea0, &c.uplift, &even, &hard0, n0 / 2, 60.0);
    progress("wind and rain", 0.25);
    let gc = Grid::new(CW / 2, CH / 2, r);
    let cl = climate(&gc, &resample(&g0, &h, &gc, false), seed, rules);
    let wet = |g: &Grid, cl: &Climate| -> Vec<f32> { resample(&gc, &cl.rain, g, false).iter().map(|p| (p / 1200.0).clamp(0.12, 2.5)).collect() };
    let w0 = wet(&g0, &cl);
    progress("rivers at work", 0.35);
    erode(&g0, &mut h, &sea0, &c.uplift, &w0, &hard0, n0 - n0 / 2, 60.0);

    // finer and finer: the coarse land, with new small noise for the new small valleys to begin from
    let mut g = g0.clone();
    for (w, hh, steps, dt) in [(2048usize, 1024usize, 12usize, 40.0f32), (W, H, 5, 30.0)] {
        let gn = Grid::new(w, hh, r);
        let mut hn = resample(&g, &h, &gn, true);
        let cont = resample(&g0, &c.cont, &gn, true);
        let up = resample(&g0, &c.uplift, &gn, true);
        let base = resample(&g0, &c.base, &gn, true);
        let rough: Vec<f32> = gn.fill(|i| {
            let d = gn.dir(i);
            // (some coasts are smooth, others cut to pieces)
            fbm(d, 38.0, if w == W { 5 } else { 4 }, seed ^ 0xe3) * (0.35 + 1.3 * ss(-0.3, 0.5, fbm(d, 5.0, 2, seed ^ 0xe6)))
        });
        let sea: Vec<bool> = gn.fill(|i| cont[i] + 0.06 * rough[i] <= 0.0 && base[i] + up[i] * 2600.0 + 40.0 * rough[i] <= 0.0);
        for i in 0..gn.n() {
            if !sea[i] {
                hn[i] = (hn[i].max(1.0) * (1.0 + 0.10 * rough[i]) + 3.0 * rough[i]).max(0.5);
            } else {
                hn[i] = hn[i].min(-1.0);
            }
        }
        let hard: Vec<f32> = gn.fill(|i| {
            let d = gn.dir(i);
            (rock(d) * (0.8 * fbm(d, 130.0, 3, seed ^ 0xe4)).exp()).clamp(0.25, 3.5)
        });
        progress(if w == W { "cutting small valleys" } else { "cutting valleys" }, if w == W { 0.60 } else { 0.48 });
        erode(&gn, &mut hn, &sea, &up, &wet(&gn, &cl), &hard, (steps as f32 * rules.age.clamp(0.4, 2.0)) as usize, dt);
        h = hn;
        g = gn;
    }
    let cont = resample(&g0, &c.cont, &g, true);
    progress("the climate of the finished land", 0.80);
    let cl = climate(&gc, &resample(&g, &h, &gc, false), seed, rules);
    let rain = resample(&gc, &cl.rain, &g, true);
    let temp0 = resample(&gc, &cl.temp0, &g, true);
    let sea: Vec<bool> = h.iter().map(|h| *h < 0.0).collect();

    progress("lakes and rivers", 0.86);
    // hollows: where ice has scoured cold lands, in rifts and sunken basins, and a few old ones anywhere
    let basin = resample(&g0, &c.basin, &g, false);
    let lk = rules.lakes.clamp(0.0, 4.0);
    let hollow: Vec<f32> = g.fill(|i| {
        if sea[i] || lk <= 0.0 && rules.features.is_empty() {
            return 0.0;
        }
        let d = g.dir(i);
        let ice = ss(0.42, 0.24, temp0[i] - 0.6 * h[i].max(0.0) * LAPSE);
        let n1 = fbm(d, 95.0, 4, seed ^ 0xf1);
        let n2 = fbm(d, 24.0, 4, seed ^ 0xf2);
        let glacial = ice * lk.min(1.5) * 95.0 * ss(0.52 - 0.18 * lk.min(2.0), 0.95, n1);
        let old = 120.0 * lk.min(1.0) * ss(0.86 - 0.08 * lk, 1.15, n2 + 0.12 * n1);
        let rift = 260.0 * ss(0.35, 0.95, basin[i] + 0.45 * n2) * ss(0.02, 0.10, cont[i]);
        (glacial + old + rift).min(h[i].max(0.0) * 0.8 + 25.0)
    });
    for i in 0..g.n() {
        h[i] -= hollow[i];
    }
    let t_at: Vec<f32> = g.fill(|i| temp0[i] - h[i].max(0.0) * LAPSE);
    let run: Vec<f32> = g.fill(|i| runoff(rain[i].max(5.0), t_at[i]));
    let dry: Vec<f32> = g.fill(|i| thirst(t_at[i]) * 1.25 - rain[i]);
    let hy = hydrology(&g, &mut h, &sea, &run, &dry);

    // the ground between grid points is a smooth surface through these heights: what it is at the points themselves
    let smooth = blur(&g, &h, 1);
    let relief_hi = blur(&g, &h, 6);
    let var: Vec<f32> = g.fill(|i| (h[i] - relief_hi[i]).abs());
    let var = blur(&g, &var, 5);

    progress("drawing the map", 0.95);
    // the rivers: the level comes down with the water, never up
    let is_river: Vec<bool> = g.fill(|i| !sea[i] && hy.flow[i] >= Q_MIN && hy.to[i] as usize != i && g.lat(i / g.w).abs() < 1.43
        // (none across a lake: only where its water leaves it)
        && !(hy.lake[i].is_finite() && hy.lake[hy.to[i] as usize] == hy.lake[i]));
    let mut level = vec![0.0f32; g.n()];
    for &i in &hy.order {
        let i = i as usize;
        let j = hy.to[i] as usize;
        let down = if sea[j] || i == j { 0.0 } else { level[j] };
        let depth = 1.2 + 0.05 * river_width(hy.flow[i]);
        level[i] = if hy.lake[i].is_finite() {
            // (a lake that has no outlet lies lower than the brim beyond it)
            hy.lake[i]
        } else {
            (h[i].min(smooth[i]) - depth).max(down + if is_river[i] { LEVEL_STEP } else { 0.0 })
        };
    }
    // (a lake that dries up lets nothing out over the higher ground round it)
    let is_river: Vec<bool> = g.fill(|i| is_river[i] && (!hy.lake[i].is_finite() || sea[hy.to[i] as usize] || level[i] > level[hy.to[i] as usize]));
    // where in its cell each river runs: the zigzag of the grid drawn out into bends
    let mut ups: Vec<u32> = vec![u32::MAX; g.n()];
    for &i in &hy.order {
        let (i, j) = (i as usize, hy.to[i as usize] as usize);
        if is_river[i] && j != i && (ups[j] == u32::MAX || hy.flow[ups[j] as usize] < hy.flow[i]) {
            ups[j] = i as u32;
        }
    }
    let mut at: Vec<[f32; 2]> = g.fill(|i| {
        let u = hash((i % g.w) as i32, (i / g.w) as i32, 5, seed);
        [((u & 0xffff) as f32 / 65535.0 - 0.5) * 0.7, ((u >> 16) as f32 / 65535.0 - 0.5) * 0.7]
    });
    let off = |a: usize, b: usize| -> [f32; 2] {
        let mut dx = (b % g.w) as i32 - (a % g.w) as i32;
        if dx > 1 {
            dx -= g.w as i32;
        } else if dx < -1 {
            dx += g.w as i32;
        }
        [dx as f32, (b / g.w) as f32 - (a / g.w) as f32]
    };
    for _ in 0..3 {
        at = g.fill(|i| {
            let j = hy.to[i] as usize;
            let u = ups[i] as usize;
            if !is_river[i] || j == i || ups[i] == u32::MAX {
                return at[i];
            }
            let (a, b) = (off(i, j), off(i, u));
            let m = |k: usize| 0.5 * (a[k] + at[j][k] + b[k] + at[u][k]);
            [(0.45 * at[i][0] + 0.55 * m(0)).clamp(-0.5, 0.5), (0.45 * at[i][1] + 0.55 * m(1)).clamp(-0.5, 0.5)]
        });
    }
    let q16 = |v: f32| (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
    let land: Vec<[u16; 4]> = g.fill(|i| {
        let t = temp0[i] - h[i].max(0.0) * LAPSE;
        let rel = ss(5.0, 180.0, var[i] * 320_000.0f32.max(r * 0.05) / 320_000.0);
        [(h[i] + OFFSET).round().clamp(0.0, 65535.0) as u16, q16(t), q16(moisture(rain[i], t)), q16(rel)]
    });
    let water: Vec<[u16; 4]> = g.fill(|i| {
        let lv = (level[i].max(0.0) / LEVEL_STEP).round().min(65534.0) as u16;
        let lake = if hy.lake[i].is_finite() { (hy.lake[i].max(0.0) / LEVEL_STEP).round().min(65534.0) as u16 + 1 } else { 0 };
        let j = hy.to[i] as usize;
        let p = |v: f32| (((v + 0.5) * 63.0).round() as u16).min(63);
        let mut way = p(at[i][0]) << 4 | p(at[i][1]) << 10;
        if is_river[i] {
            way |= 8 | (0..8).find(|&k| g.nb(i, k) == Some(j)).unwrap_or(0) as u16;
        }
        [lv, way, if is_river[i] { (river_width(hy.flow[i]) / WIDTH_STEP).round() as u16 } else { 0 }, lake]
    });
    progress("done", 1.0);
    GeoMap { land, water, overview: Overview { plate: c.plate, uplift: c.uplift, rain: resample(&gc, &cl.rain, &g0, false) } }
}
