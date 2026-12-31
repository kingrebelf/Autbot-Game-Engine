//! Weather by place: the state of the sky over every place of the home planet, from its climate, its latitude
//! and the weather clock. Fronts are large swirled shapes that drift east with the clock (in the westerlies) and
//! change shape as they go; in the wet tropics showers build in cells and turn to storms in the afternoon;
//! deserts stay clear; cold lands are grey. The engine reads the camera's place into the weather settings
//! (`Settings::weather_regional`), and the clouds (`place_cover` in shaders/lighting.wgsl, the twin of `state`)
//! draw every place's own cover. A weather setting given by hand turns it off and covers the whole planet.

use crate::noise::smoothstep;
use crate::procgen::{fbm3, fbm3g, WPos};
use glam::Vec3;

/// The weather clock (days) wraps at this: the GPU gets it as an f32.
pub const WRAP_DAYS: f64 = 512.0;

/// Weather systems grow with the planet, as the cloud deck's do (shaders/lighting.wgsl `deck_density`):
/// 130 km fields on Terra (320 km), 16 times that on an Earth-sized body.
pub fn size_step(radius: f64) -> u32 {
    (radius / 320_000.0).log2().round().clamp(0.0, 5.0) as u32
}

/// Size of a front (m) on a body of this radius.
pub fn front_size(radius: f64) -> f64 {
    (1u64 << (19 + size_step(radius))) as f64 / 4.0
}

/// The two clock values the field needs: (days wrapped, the angle the fronts have drifted east round the pole axis).
/// Fronts move about half their own size a day.
pub fn clock(days: f64, radius: f64) -> (f32, f32) {
    let rate = 0.5 * front_size(radius) / radius.max(1.0);
    (days.rem_euclid(WRAP_DAYS) as f32, (days * rate).rem_euclid(std::f64::consts::TAU) as f32)
}

/// Cloud cover (0..1) for a state of the sky (0 settled .. 1 storm); the same curve as `weather_at`.
pub fn cover_of(s: f32) -> f32 {
    0.06 + 0.94 * smoothstep(0.28, 0.70, s)
}

/// Rain or snow (0..1) falling for a state of the sky.
pub fn precip_of(s: f32) -> f32 {
    smoothstep(0.70, 0.92, s)
}

/// The state of the sky (0 settled .. 1 storm) over the place `u` (unit, body frame) of a body of `radius` m,
/// with climate moisture `moist` (0 desert .. 1 rainforest) and coldness `cold` (0 warm .. 1 frozen or deep
/// winter), the sun at `sun_b` (unit, body frame) and the clock `t` (days, wrapped) and `ang` (drift).
/// Twin of `wx_state` in shaders/lighting.wgsl.
pub fn state(u: Vec3, radius: f32, t: f32, ang: f32, moist: f32, cold: f32, sun_b: Vec3) -> f32 {
    // dry land is clear: no water to make cloud from (so dry and warm that nothing can make cloud: no noise needed)
    let dry = 0.22 + 0.78 * smoothstep(0.10, 0.70, moist);
    if dry * 1.1 <= 0.28 && cold <= 0.0 {
        return dry * 0.40;
    }
    let sz = size_step(radius as f64);
    let feat = (1u32 << (19 + sz)) as f32 / 4.0;
    let lat = u.y.abs();
    // fronts in the westerlies (none in the tropics): swirled by a warp and drifting east, changing shape as they go
    let (mut front, mut mid) = (0.0, 0.0);
    if lat > 0.22 {
        let (sa, ca) = ang.sin_cos();
        let ur = Vec3::new(u.x * ca - u.z * sa, u.y, u.x * sa + u.z * ca);
        let pf = WPos::from_d((ur * radius + Vec3::new(0.0, t * feat * 0.35, 0.0)).as_dvec3());
        // (the warp runs along the slope of a coarser noise: its gradient per metre times its cell size)
        let w = fbm3g(pf, 4, 20 + sz, 2, 0x2a1);
        let f = fbm3(pf.add(Vec3::new(w.y, w.z, w.w) * (feat * 2.0) * (feat * 0.5)), 4, 19 + sz, 3, 0x2a0);
        front = smoothstep(-0.20, 0.70, f);
        mid = smoothstep(0.40, 0.62, lat + 0.15 * f);
    }
    // the heat of the day: most in the afternoon, with the sun high and in the west
    let east = Vec3::new(u.z, 0.0, -u.x).normalize_or_zero();
    let aft = smoothstep(0.35, 1.05, u.dot(sun_b) - 0.6 * east.dot(sun_b));
    // the tropics: showers in cells a sixteenth of a front, each living some hours, growing to storms by afternoon
    let mut s_trop = 0.0;
    if mid < 1.0 {
        let pc = WPos::from_d((u * radius + Vec3::new(0.0, t * feat * 0.9, 0.0)).as_dvec3());
        let c = fbm3(pc, 4, 15 + sz, 3, 0x2a3);
        let conv = smoothstep(-0.25, 0.55, c + 0.30 * (aft - 0.5));
        s_trop = 0.40 + 0.30 * aft * conv + 0.40 * conv;
    }
    let s_mid = 0.16 + 0.80 * front;
    let mut s = (s_trop + (s_mid - s_trop) * mid) * dry;
    // cold land lies under grey skies
    s += (s.max(0.64) - s) * cold;
    s
}

/// Coldness for the field (0 warm .. 1 frozen or deep winter) from a place's climate temperature and its winter
/// snow (`settings::winter_snow`).
pub fn coldness(temp: f32, winter_snow: f32) -> f32 {
    (1.0 - smoothstep(0.25, 0.45, temp)).max(winter_snow)
}

/// Share of what falls that comes down as snow.
pub fn snow_share(temp: f32, winter_snow: f32) -> f32 {
    (1.0 - smoothstep(0.12, 0.26, temp)).max(winter_snow)
}

/// How wet the world's open surfaces are, and how much water stands in their low spots (both 0..1). Surfaces
/// get a film of water within a minute or two of rain (sooner the harder it rains); puddles fill more slowly. When
/// the rain stops the film evaporates at a steady rate, faster in sun and wind, and the puddles, being deeper, last
/// about three times as long. Real seconds (`Engine::update`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wetness {
    pub surface: f32,
    pub puddles: f32,
}

/// Seconds a soaked surface takes to dry under a grey, still sky (sun and wind shorten it).
pub const DRY_S: f32 = 1200.0;

impl Wetness {
    /// The state after it has rained a while at `rain` (a scene or a screenshot that starts in rain).
    pub fn soaked(rain: f32) -> Self {
        if rain > 0.02 { Wetness { surface: 1.0, puddles: (0.6 + 0.4 * rain).min(1.0) } } else { Wetness::default() }
    }

    /// One step of `dt` seconds with rain `rain` (0..1), the sun's strength on the ground `sun` (0 night or
    /// overcast .. 1 a clear noon) and the wind (the `wind` setting, 1 normal).
    pub fn step(self, rain: f32, dt: f32, sun: f32, wind: f32) -> Self {
        let dt = dt.max(0.0);
        if rain > 0.02 {
            // (wetting runs towards full: a drizzle soaks too, only more slowly; puddles fill to a level set by the rain)
            let ks = (0.25 + rain) / 75.0;
            let kp = (0.1 + rain) / 240.0;
            let top = (0.6 + 0.4 * rain).min(1.0);
            let surface = 1.0 - (1.0 - self.surface) * (-ks * dt).exp();
            let puddles = if self.puddles < top { top - (top - self.puddles) * (-kp * dt).exp() } else { self.puddles };
            Wetness { surface, puddles }
        } else {
            let rate = (1.0 + 2.0 * sun.clamp(0.0, 1.0) + 0.4 * wind.clamp(0.0, 10.0)) / DRY_S;
            Wetness { surface: (self.surface - rate * dt).max(0.0), puddles: (self.puddles - rate / 3.0 * dt).max(0.0) }
        }
    }
}

/// Snow lying in the open where the camera is, following the weather: it piles up while it snows, settles, and melts
/// when it is warmer than freezing, faster in sun, wind and rain. Streets hold less of it than open ground: tyres
/// and salt clear them. Real seconds times the setting `snow_speed` (`Engine::update`).
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Snowpack {
    /// metres of it on open, level ground
    pub depth: f32,
    /// the same on streets
    pub road: f32,
    /// 0 dry and white .. 1 thawing: wet, grey at the edges, water running from it
    pub slush: f32,
}

/// Metres a second that heavy snowfall (`snow` 1) adds: two centimetres a minute, much faster than nature, so that a
/// player sees the ground turn white in a few minutes.
pub const SNOW_RATE: f32 = 0.02 / 60.0;
/// The deepest it gets.
pub const SNOW_MOST: f32 = 0.45;
/// The deepest it gets on a street with traffic.
pub const SNOW_ROAD_MOST: f32 = 0.05;
/// Seconds of `Snowpack::step` that stand for an hour of the world's clock skipped at once.
pub const SNOW_HOUR_S: f32 = 150.0;
/// The depth that hides about two thirds of what it lies on.
const SNOW_HIDES: f32 = 0.02;

impl Snowpack {
    /// A world that starts while it snows has had snow for a while.
    pub fn start(snow: f32) -> Self {
        if snow > 0.02 { Snowpack { depth: 0.12, road: 0.02, slush: 0.0 } } else { Snowpack::default() }
    }

    /// How white `depth` metres make level ground: 0 none .. 1 all of it.
    pub fn cover_of(depth: f32) -> f32 {
        1.0 - (-depth.max(0.0) / SNOW_HIDES).exp()
    }

    /// The depth that makes the ground this white: the inverse of `cover_of`, up to 25 cm.
    pub fn depth_of(cover: f32) -> f32 {
        (-SNOW_HIDES * (1.0 - cover.clamp(0.0, 1.0)).max(1e-9).ln()).clamp(0.0, 0.25)
    }

    /// Snow set by hand to this cover (the setting `snow_cover`).
    pub fn laid(cover: f32) -> Self {
        let depth = Self::depth_of(cover);
        Snowpack { depth, road: (depth * 0.3).min(SNOW_ROAD_MOST), slush: 0.0 }
    }

    /// Is water running from it?
    pub fn thawing(&self) -> bool {
        self.slush > 0.3 && self.depth.max(self.road) > 0.001
    }

    /// One step of `dt` seconds with snowfall `snow` and rain `rain` (0..1), `warm` 0 (well below freezing) .. 1 (a
    /// place where it never freezes), the sun on the ground `sun` 0..1 and the `wind` setting.
    pub fn step(self, snow: f32, rain: f32, warm: f32, sun: f32, wind: f32, dt: f32) -> Self {
        let dt = dt.max(0.0);
        let falls = if snow > 0.02 { snow.min(1.0) * SNOW_RATE } else { 0.0 };
        // (what falls while it is warm lies all the same, or snow set by hand in summer would never show)
        let thaw = if falls > 0.0 { 0.0 } else { warm.clamp(0.0, 1.0) * (0.5 + 1.5 * sun.clamp(0.0, 1.0) + 0.15 * wind.clamp(0.0, 10.0)) * 0.01 / 60.0 };
        let washed = rain.clamp(0.0, 1.0) * 0.015 / 60.0;
        // (deep snow settles under its own weight, so it grows ever more slowly)
        let grow = |now: f32, rate: f32, most: f32| most - (most - now.min(most)) * (-rate * dt / most).exp();
        let mut depth = if falls > 0.0 { grow(self.depth, falls, SNOW_MOST) } else { self.depth };
        let mut road = if falls > 0.0 { grow(self.road, falls * 0.6, SNOW_ROAD_MOST) } else { self.road };
        depth -= (thaw + washed) * dt;
        road -= (thaw * 1.4 + washed + if falls > 0.0 { 0.0 } else { 0.0025 / 60.0 }) * dt;
        let wet = if thaw + washed > 0.0005 / 60.0 { ((thaw + washed) * 60.0 / 0.006).min(1.0) } else { 0.0 };
        Snowpack { depth: depth.max(0.0), road: road.max(0.0), slush: wet + (self.slush - wet) * (-dt / 90.0).exp() }
    }

    /// `step` over a long time at once.
    pub fn pass(mut self, snow: f32, rain: f32, warm: f32, sun: f32, wind: f32, seconds: f32) -> Self {
        let n = (seconds / 60.0).ceil().clamp(0.0, 600.0);
        for _ in 0..n as usize {
            self = self.step(snow, rain, warm, sun, wind, seconds / n);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Snow builds up while it falls, whitens the ground within minutes, stays where it is cold and melts where it is
    /// not, first from the streets; sun and rain hurry it.
    #[test]
    fn snow_builds_up_and_melts() {
        let run = |mut p: Snowpack, snow: f32, rain: f32, warm: f32, sun: f32, s: usize| {
            for _ in 0..s {
                p = p.step(snow, rain, warm, sun, 1.0, 1.0);
            }
            p
        };
        let one = run(Snowpack::default(), 0.55, 0.0, 1.0, 0.0, 60);
        let c = Snowpack::cover_of(one.depth);
        assert!(c > 0.2 && c < 0.7, "a minute: patches, {one:?} {c}");
        let five = run(one, 0.55, 0.0, 1.0, 0.0, 240);
        assert!(Snowpack::cover_of(five.depth) > 0.9 && five.depth < 0.08, "five minutes: white, {five:?}");
        let hour = run(five, 1.0, 0.0, 0.0, 0.0, 3600);
        assert!(hour.depth > 0.35 && hour.depth <= SNOW_MOST && hour.road < 0.06, "an hour of heavy snow: {hour:?}");
        // it lies where it is freezing, melts elsewhere, faster in sun and rain, and is gone in the end
        let cold = run(hour, 0.0, 0.0, 0.0, 1.0, 3600);
        assert!((cold.depth - hour.depth).abs() < 1e-4 && cold.slush < 0.01, "{cold:?}");
        let (grey, sun, rain) = (run(hour, 0.0, 0.0, 1.0, 0.0, 600), run(hour, 0.0, 0.0, 1.0, 1.0, 600), run(hour, 0.0, 1.0, 1.0, 0.0, 600));
        assert!(grey.depth < hour.depth - 0.03 && sun.depth < grey.depth && rain.depth < grey.depth, "{grey:?} {sun:?} {rain:?}");
        assert!(grey.thawing() && !hour.thawing() && grey.road < 0.5 * hour.road);
        let end = run(sun, 0.0, 0.0, 1.0, 1.0, 7200);
        assert!(end.depth == 0.0 && end.road == 0.0 && !end.thawing(), "{end:?}");
        // the same in one go; and the cover set by hand comes back
        let at_once = hour.pass(0.0, 0.0, 1.0, 0.0, 1.0, 600.0);
        assert!((at_once.depth - grey.depth).abs() < 2e-3, "{at_once:?} {grey:?}");
        for c in [0.0, 0.2, 0.5, 0.85, 0.99] {
            assert!((Snowpack::cover_of(Snowpack::laid(c).depth) - c).abs() < 1e-3);
        }
        assert!(Snowpack::laid(1.0).depth == 0.25 && Snowpack::start(0.0) == Snowpack::default());
        assert_eq!(hour.pass(0.0, 0.0, 1.0, 0.0, 1.0, 0.0), hour);
    }

    /// Surfaces wet within minutes of rain, puddles fill more slowly; after the rain the surfaces dry first,
    /// faster in sun, and the puddles last longer.
    #[test]
    fn wetness_rises_and_dries() {
        let mut w = Wetness::default();
        for _ in 0..60 {
            w = w.step(1.0, 1.0, 0.0, 1.0);
        }
        assert!(w.surface > 0.5 && w.surface < 1.0, "a minute of downpour: {w:?}");
        assert!(w.puddles < w.surface, "puddles fill more slowly: {w:?}");
        let mut d = Wetness::default();
        for _ in 0..60 {
            d = d.step(0.15, 1.0, 0.0, 1.0);
        }
        assert!(d.surface < w.surface, "a drizzle wets more slowly: {d:?}");
        for _ in 0..600 {
            w = w.step(1.0, 1.0, 0.0, 1.0);
        }
        assert!(w.surface > 0.99 && w.puddles > 0.9, "soaked: {w:?}");
        // after: ten minutes of grey sky, then the same in sun
        let (mut grey, mut sunny) = (w, w);
        for _ in 0..600 {
            grey = grey.step(0.0, 1.0, 0.0, 1.0);
            sunny = sunny.step(0.0, 1.0, 1.0, 1.0);
        }
        assert!(grey.surface > 0.2 && grey.surface < 0.8, "drying under cloud: {grey:?}");
        assert!(sunny.surface < grey.surface, "the sun dries faster: {sunny:?} {grey:?}");
        assert!(grey.puddles > grey.surface, "puddles outlast the film: {grey:?}");
        for _ in 0..7200 {
            grey = grey.step(0.0, 1.0, 0.0, 1.0);
        }
        assert_eq!(grey, Wetness::default(), "dry in the end");
        assert_eq!(Wetness::soaked(0.0), Wetness::default());
        assert_eq!(Wetness::soaked(0.6).surface, 1.0);
    }

    fn at(lat: f32, lon: f32) -> Vec3 {
        let (la, lo) = (lat.to_radians(), lon.to_radians());
        Vec3::new(la.cos() * lo.cos(), la.sin(), -la.cos() * lo.sin())
    }

    /// Deserts stay clear, rainforests rain often (most in the afternoon), the westerlies see fronts come and go.
    #[test]
    fn weather_follows_climate() {
        let r = 320_000.0;
        let mut desert = 0.0;
        let mut forest = [0.0f32; 2];
        let mut mid = vec![];
        let n = 400;
        for i in 0..n {
            let days = i as f64 * 0.137;
            let (t, ang) = clock(days, r as f64);
            // the sun: overhead at the place's noon, round the pole axis once a day (towards the west)
            let h = (days.fract() as f32 - 0.5) * std::f32::consts::TAU;
            let place = |lat: f32, lon: f32| {
                let u = at(lat, lon);
                let sun = at(0.0, lon - h.to_degrees());
                (u, sun)
            };
            let (u, s) = place(22.0, 30.0);
            desert += precip_of(state(u, r, t, ang, 0.05, 0.0, s));
            let (u, s) = place(2.0, 10.0);
            let p = precip_of(state(u, r, t, ang, 0.95, 0.0, s));
            let afternoon = (days.fract() > 0.55 && days.fract() < 0.75) as usize;
            forest[afternoon] += p;
            let (u, s) = place(48.0, 80.0);
            mid.push(cover_of(state(u, r, t, ang, 0.6, 0.0, s)));
        }
        assert!(desert / (n as f32) < 0.01, "desert rain {}", desert / n as f32);
        assert!(forest[0] + forest[1] > 0.05 * n as f32, "rainforest rain {forest:?}");
        // (an afternoon is a fifth of the samples)
        assert!(forest[1] / 0.2 > forest[0] / 0.8, "rainforest storms are in the afternoon: {forest:?}");
        let (lo, hi) = (mid.iter().cloned().fold(1.0, f32::min), mid.iter().cloned().fold(0.0, f32::max));
        assert!(lo < 0.3 && hi > 0.9, "fronts come and go in the westerlies: {lo}..{hi}");
        // cold land is grey
        let (t, ang) = clock(3.0, r as f64);
        assert!(cover_of(state(at(66.0, 80.0), r, t, ang, 0.4, 1.0, Vec3::Y)) > 0.7);
    }

    /// The shader's twin uses the same numbers.
    #[test]
    fn twin_in_shader() {
        let src = include_str!("../shaders/lighting.wgsl");
        for k in [
            "fbm3g(pf, 4, 20u + sz, 2u, 0x2a1u)", "w.yzw * (feat * 2.0) * (feat * 0.5)), 4, 19u + sz, 3u, 0x2a0u)", "dry * 1.1 <= 0.28 && cold <= 0.0",
            "if (lat > 0.22)", "if (mid < 1.0)",
            "smoothstep(-0.20, 0.70, f)", "t * feat * 0.35", "t * feat * 0.9", "fbm3(pc, 4, 15u + sz, 3u, 0x2a3u)",
            "smoothstep(0.35, 1.05, dot(u, sun_b) - 0.6 * dot(east, sun_b))", "smoothstep(-0.25, 0.55, c + 0.30 * (aft - 0.5))",
            "smoothstep(0.40, 0.62, lat + 0.15 * f)", "0.40 + 0.30 * aft * conv + 0.40 * conv", "0.16 + 0.80 * front",
            "0.22 + 0.78 * smoothstep(0.10, 0.70, moist)", "(max(s, 0.64) - s) * cold", "0.06 + 0.94 * smoothstep(0.28, 0.70, s)",
        ] {
            assert!(src.contains(k), "weather field differs between weather.rs and lighting.wgsl: {k}");
        }
    }
}
