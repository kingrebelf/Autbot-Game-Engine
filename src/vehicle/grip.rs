//! What tyres stand on, and how they hold there.
//!
//! The ground round a car is asphalt, gravel, grass, mud, sand, snow, ice... ([`Under`]), from the roads that are
//! drawn there, the biome, the season's snow and the wetness of the last rain. Each has a grip ([`Grip`]): how well a
//! tyre holds before it slides, how well while it slides, and how much a rolling wheel is held back. Loose
//! ground differs from hard ground in a way a driver feels: on asphalt a locked wheel stops worse than one on the
//! edge of sliding, in gravel and snow it digs in and stops better.
//!
//! The tyre's own law ([`Law`]) is BeamNG's: static grip falls to sliding grip with the sliding speed (the
//! Stribeck curve, `stribeckVelMult`, `stribeckExponent`), grip per newton falls with the load where the mod says
//! so (`noLoadCoef`, `loadSensitivitySlope`, `fullLoadCoef`), and the tread (`treadCoef`) counts on loose and wet ground.

use super::def::TireCoefs;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Under {
    #[default]
    Asphalt,
    Concrete,
    Cobbles,
    Gravel,
    Dirt,
    Grass,
    Leaves,
    Mud,
    Sand,
    Snow,
    Ice,
    Rock,
}

pub const NAMES: [&str; 12] = ["asphalt", "concrete", "cobbles", "gravel", "dirt", "grass", "leaves", "mud", "sand", "snow", "ice", "rock"];
const ALL: [Under; 12] = [Under::Asphalt, Under::Concrete, Under::Cobbles, Under::Gravel, Under::Dirt, Under::Grass, Under::Leaves, Under::Mud, Under::Sand, Under::Snow, Under::Ice, Under::Rock];

/// How a surface holds a tyre, asphalt being 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    /// on the edge of sliding
    pub peak: f64,
    /// factor on the tyre's own sliding grip
    pub slide: f64,
    /// force that holds a rolling wheel back, per newton on it, over what the tyre itself takes
    pub roll: f64,
    /// 0 hard ground .. 1 loose: how much the tread matters
    pub loose: f64,
}

/// (peak, slide, roll, loose) dry, and (peak, slide, roll) soaked. Measured values for road tyres scatter by a
/// tenth or two either way; these are the middle of them.
const TABLE: [([f64; 4], [f64; 3]); 12] = [
    ([1.0, 1.0, 0.0, 0.0], [0.72, 0.66, 0.002]),   // asphalt
    ([0.97, 0.97, 0.0, 0.0], [0.68, 0.62, 0.002]), // concrete
    ([0.85, 0.85, 0.006, 0.0], [0.52, 0.48, 0.008]), // cobbles
    ([0.62, 0.72, 0.012, 0.7], [0.6, 0.68, 0.016]), // gravel
    ([0.7, 0.76, 0.02, 0.6], [0.48, 0.48, 0.05]),  // dirt
    ([0.58, 0.55, 0.035, 0.7], [0.36, 0.32, 0.055]), // grass
    ([0.5, 0.48, 0.03, 0.6], [0.32, 0.28, 0.045]), // leaves
    ([0.45, 0.45, 0.09, 1.0], [0.34, 0.34, 0.12]), // mud
    ([0.55, 0.66, 0.1, 0.9], [0.6, 0.7, 0.05]),    // sand (wet sand is firmer)
    ([0.3, 0.33, 0.04, 1.0], [0.26, 0.27, 0.06]),  // snow
    ([0.12, 0.09, 0.0, 0.3], [0.07, 0.05, 0.0]),   // ice
    ([0.88, 0.85, 0.012, 0.0], [0.62, 0.56, 0.014]), // rock
];

impl Under {
    pub fn name(self) -> &'static str {
        NAMES[self as usize]
    }

    pub fn of_index(i: u8) -> Under {
        ALL.get(i as usize).copied().unwrap_or_default()
    }

    /// From the surface name of a drawn road or square (architect rules).
    pub fn of_road(surface: &str) -> Under {
        match surface {
            "asphalt" | "permeable" => Under::Asphalt,
            "concrete" | "composite" | "stone_paving" | "paving" | "flags" | "squares" => Under::Concrete,
            "cobbles" | "setts" => Under::Cobbles,
            "gravel" => Under::Gravel,
            "grass" => Under::Grass,
            // (earth, dirt and fields)
            _ => Under::Dirt,
        }
    }

    /// Open ground, from its biome, how steep it is, the wood on it and the snow that lies.
    pub fn of_ground(biome: &str, slope_deg: f64, forest: f64, season: f32, snow: f32) -> Under {
        use crate::audio_foley::Surface as S;
        let b = biome.to_ascii_lowercase();
        if b == "water" {
            return Under::Mud;
        }
        if ["glacier", "ice_sheet", "ice_cap", "sea_ice"].iter().any(|k| b.contains(k)) {
            return if snow > 0.4 { Under::Snow } else { Under::Ice };
        }
        match crate::audio::surface_for(&b, slope_deg as f32, forest as f32, season, snow) {
            S::Snow => Under::Snow,
            S::Sand => Under::Sand,
            S::Mud => Under::Mud,
            S::Gravel => Under::Gravel,
            S::Rock => Under::Rock,
            S::Leaves => Under::Leaves,
            S::Grass => Under::Grass,
            _ => Under::Dirt,
        }
    }

    /// The grip now: `wet` 0 dry .. 1 soaked, `puddles` 0..1, at `speed` m/s (standing water lifts fast tyres).
    pub fn grip(self, wet: f64, puddles: f64, speed: f64) -> Grip {
        let (d, w) = TABLE[self as usize];
        let t = wet.clamp(0.0, 1.0);
        let mix = |a: f64, b: f64| a + (b - a) * t;
        // aquaplaning: from about 70 km/h, worst from 130
        let s = ((speed - 19.0) / 17.0).clamp(0.0, 1.0);
        let float = if d[3] == 0.0 { 1.0 - 0.45 * puddles.clamp(0.0, 1.0) * s * s * (3.0 - 2.0 * s) } else { 1.0 };
        Grip { peak: mix(d[0], w[0]) * float, slide: mix(d[1], w[1]) * float, roll: mix(d[2], w[2]), loose: d[3].max(0.6 * t) }
    }
}

/// The grips of every surface for the weather and speed of a frame.
#[derive(Clone, Debug)]
pub struct Grips([Grip; 12]);

impl Default for Grips {
    fn default() -> Self {
        Grips::now(0.0, 0.0, 0.0)
    }
}

impl Grips {
    pub fn now(wet: f64, puddles: f64, speed: f64) -> Grips {
        Grips(ALL.map(|u| u.grip(wet, puddles, speed)))
    }
    /// With fallen snow on the streets (`Engine::snow_on_roads`, 0..1): paved and beaten ground turns slippery, though
    /// never as bad as open snow, for tyres keep finding the road under it.
    pub fn snowed(mut self, roads: f64) -> Grips {
        let k = 0.75 * roads.clamp(0.0, 1.0);
        let s = self.0[Under::Snow as usize];
        for u in [Under::Asphalt, Under::Concrete, Under::Cobbles, Under::Gravel, Under::Dirt] {
            let g = &mut self.0[u as usize];
            let mix = |a: f64, b: f64| a + (b - a) * k;
            *g = Grip { peak: mix(g.peak, s.peak), slide: mix(g.slide, s.slide), roll: mix(g.roll, s.roll), loose: mix(g.loose, s.loose) };
        }
        self
    }
    #[inline]
    pub fn of(&self, u: Under) -> &Grip {
        &self.0[u as usize]
    }
}

/// A tyre's friction law.
#[derive(Clone, Copy, Debug)]
pub struct Law {
    /// sliding speed over which grip falls, m/s
    vs: f64,
    exponent: f64,
    /// tread, 0 slick .. 1 off-road
    tread: f64,
    no_load: f64,
    slope: f64,
    full_load: f64,
}

/// Speed scale of the fall from static to sliding grip when the mod does not change it. A tyre holds best at 8 to
/// 12 % slip and has lost most of the difference at 30 %: at town speeds that is a few metres a second.
const STRIBECK: f64 = 3.5;

impl Default for Law {
    fn default() -> Self {
        Law::of(&TireCoefs::default())
    }
}

impl Law {
    pub fn of(t: &TireCoefs) -> Law {
        let good = |v: Option<f64>, d: f64, lo: f64, hi: f64| v.filter(|x| x.is_finite() && *x > 0.0).unwrap_or(d).clamp(lo, hi);
        let no_load = good(t.no_load, 1.0, 0.2, 3.0);
        Law {
            vs: STRIBECK * good(t.stribeck_vel_mult, 1.0, 0.1, 10.0),
            exponent: good(t.stribeck_exponent, 1.75, 0.3, 4.0),
            tread: t.tread.filter(|x| x.is_finite()).unwrap_or(0.8).clamp(0.0, 1.0),
            no_load,
            slope: t.load_slope.filter(|x| x.is_finite() && no_load != 1.0).unwrap_or(0.0).clamp(0.0, 1.0),
            full_load: good(t.full_load, no_load.min(1.0) * 0.5, 0.05, 3.0).min(no_load),
        }
    }

    /// Friction coefficient of a tyre with `stat` and `slid` grip of its own, carrying `load` N at the point, sliding
    /// at `v` m/s on `g`.
    #[inline]
    pub fn mu(&self, stat: f64, slid: f64, load: f64, v: f64, g: &Grip) -> f64 {
        // (a slick on wet or loose ground, a mud tyre at home there)
        let tread = 1.0 + g.loose * (self.tread - 0.8) * 0.5;
        let k = tread * if self.slope > 0.0 { (self.no_load - self.slope * load).max(self.full_load) } else { 1.0 };
        let (a, b) = (stat * g.peak * k, slid * g.slide * k);
        if v < 0.05 {
            return a;
        }
        b + (a - b) * (-(v / self.vs).powf(self.exponent)).exp()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_rank_as_drivers_know_them() {
        let p = |u: Under, wet: f64| u.grip(wet, 0.0, 10.0).peak;
        for w in [0.0, 1.0] {
            assert!(p(Under::Asphalt, w) > p(Under::Dirt, w) && p(Under::Dirt, w) > p(Under::Grass, w) && p(Under::Grass, w) > p(Under::Snow, w) && p(Under::Snow, w) > 2.0 * p(Under::Ice, w));
        }
        assert!(Under::Sand.grip(0.0, 0.0, 5.0).roll > 0.05 && Under::Asphalt.grip(0.0, 0.0, 5.0).roll == 0.0);
        // standing water takes the grip of a fast car, not of a slow one
        let g = |v: f64| Under::Asphalt.grip(1.0, 1.0, v).peak;
        assert!(g(10.0) > 0.7 && g(40.0) < 0.45);
    }

    #[test]
    fn a_locked_wheel_digs_in_on_gravel_and_skates_on_asphalt() {
        let law = Law::default();
        let g = Grips::default();
        let at = |u: Under, v: f64| law.mu(1.0, 0.8, 3000.0, v, g.of(u));
        assert!(at(Under::Asphalt, 20.0) < at(Under::Asphalt, 0.0) * 0.85);
        assert!(at(Under::Gravel, 20.0) > at(Under::Gravel, 0.0) * 0.9);
        // no step anywhere on the curve
        let mut last = at(Under::Asphalt, 0.0);
        for i in 1..400 {
            let m = at(Under::Asphalt, i as f64 * 0.05);
            assert!((last - m).abs() < 0.02 && m <= last + 1e-12);
            last = m;
        }
    }

    #[test]
    fn load_and_tread_follow_the_mod() {
        let g = Grips::default();
        let l = Law::of(&TireCoefs { no_load: Some(1.5), load_slope: Some(0.0002), full_load: Some(0.6), ..Default::default() });
        let mu = |n: f64| l.mu(1.0, 0.8, n, 0.0, g.of(Under::Asphalt));
        assert!((mu(0.0) - 1.5).abs() < 1e-9 && (mu(2500.0) - 1.0).abs() < 1e-9 && (mu(1.0e5) - 0.6).abs() < 1e-9);
        let t = |x: f64, u: Under| Law::of(&TireCoefs { tread: Some(x), ..Default::default() }).mu(1.0, 0.8, 1000.0, 0.0, g.of(u));
        assert!(t(0.0, Under::Mud) < t(1.0, Under::Mud) * 0.7 && t(0.0, Under::Asphalt) == t(1.0, Under::Asphalt));
    }
}
