//! The skyline: how tall a place builds, how many towers it has, and which design each of them gets.
//!
//! A market town has a few blocks of ten storeys, a city of 300,000 a cluster of thirty or forty round its centre, and
//! only the largest cities (or those that ask for it) build past eighty. `tallest` works that out from the people, the
//! region, the wealth and the year; `settle` fits the tall building types of a rule set to it, and `storeys` lets the
//! towers step down from the core to its edge, with a few standing out.
//!
//! `DESIGNS` lists the tower designs the kit draws (kit_towers.rs) with the years they were in fashion. `choose` gives
//! each tower one that suits its height, use and age and that its neighbours do not have.
//!
//! Rules (`rules: {skyline: {...}}`): `tallest_floors`, `boost`, `towers` (more or fewer of them), `spread`, `designs` (weights).

use super::geom::Rng;
use super::rules::{BuildingType, RuleSet};
use glam::Vec2;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SkylineRules {
    /// Storeys of the tallest building (0 = from the population, region, wealth and year).
    pub tallest_floors: u32,
    /// How readily the region builds high (1 = as in North America).
    pub height_factor: f32,
    /// Times the height that would suit the place (what the words low, high and supertall set).
    pub boost: f32,
    /// How many towers among the workplaces: 1 = what suits the height, 0 = none.
    pub towers: f32,
    /// How far the towers reach from the centre before they get low, as a share of the district's radius.
    pub spread: f32,
    /// Weights by design name (`DESIGNS`), 1 where absent, 0 = never.
    pub designs: BTreeMap<String, f32>,
    /// People of the whole city this place is a district of (0 = the place's own).
    pub city_population: u32,
}

impl Default for SkylineRules {
    fn default() -> Self {
        SkylineRules { tallest_floors: 0, height_factor: 1.0, boost: 1.0, towers: 1.0, spread: 0.8, designs: BTreeMap::new(), city_population: 0 }
    }
}

/// The words a caller may give for `skyline`: how it changes the tallest building, and the number of towers.
pub const WORDS: [(&str, f32, f32); 5] = [("none", 0.0, 0.0), ("low", 0.5, 0.6), ("medium", 1.0, 1.0), ("high", 1.6, 1.8), ("supertall", 2.4, 3.0)];

/// The rule overrides for one of `WORDS`.
pub fn word(w: &str) -> Option<serde_json::Value> {
    let (_, tall, towers) = WORDS.iter().find(|x| x.0 == w)?;
    Some(if *tall == 0.0 { serde_json::json!({"skyline": {"tallest_floors": 6, "towers": 0.0}}) } else { serde_json::json!({"skyline": {"boost": tall, "towers": towers}}) })
}

/// Storeys of the tallest building of a place of `people`.
pub fn tallest(rs: &RuleSet, people: u32) -> u32 {
    let k = &rs.skyline;
    if k.tallest_floors > 0 {
        return k.tallest_floors.clamp(1, 160);
    }
    let steps = [(1_000.0f32, 5.0f32), (10_000.0, 12.0), (50_000.0, 20.0), (100_000.0, 27.0), (300_000.0, 40.0), (1_000_000.0, 60.0), (3_000_000.0, 82.0), (10_000_000.0, 112.0)];
    let p = (people.max(1) as f32).clamp(steps[0].0, steps[7].0);
    let i = steps.windows(2).position(|w| p <= w[1].0).unwrap_or(6);
    let t = (p / steps[i].0).ln() / (steps[i + 1].0 / steps[i].0).ln();
    let by_people = steps[i].1 + (steps[i + 1].1 - steps[i].1) * t;
    let wealth = match rs.wealth.as_str() {
        "poor" => 0.6,
        "working" => 0.85,
        "affluent" => 1.1,
        "elite" => 1.2,
        _ => 1.0,
    };
    // steel frames and lifts: ten storeys by 1885, twenty by 1900, forty by 1915, a hundred by 1931
    let y = rs.year as f32;
    let most = if y < 1880.0 { 7.0 } else if y < 1931.0 { 9.0 + (y - 1880.0) / 51.0 * 91.0 } else { 160.0 };
    let later = if y > 2050.0 { 1.0 + ((y - 2050.0) / 200.0).min(1.0) * 0.6 } else { 1.0 };
    (by_people * k.height_factor * k.boost * wealth * later).round().clamp(3.0, most) as u32
}

/// A building type whose height follows the skyline.
pub fn is_tall(bt: &BuildingType) -> bool {
    matches!(bt.form.as_str(), "skyscraper" | "tower_block" | "green_tower")
}

/// Fit the tall building types of a place to its skyline, and drop those it is too small for.
pub fn settle(rs: &mut RuleSet, people: u32) {
    let people = people.max(rs.skyline.city_population);
    let top = tallest(rs, people);
    let mut gone: Vec<String> = vec![];
    for (k, bt) in rs.buildings.iter_mut().filter(|(_, bt)| is_tall(bt)) {
        let least = bt.floors[0];
        if bt.form == "skyscraper" {
            if top < 25 && rs.skyline.tallest_floors == 0 || top < 14 {
                gone.push(k.clone());
            } else {
                bt.floors = [(top * 3 / 5).max(14), top];
            }
        } else {
            let hi = (top as f32 * if bt.category == "residential" { 0.75 } else { 0.7 }).round() as u32;
            if hi < 9 {
                gone.push(k.clone());
            } else {
                bt.floors = [least.min(hi).min(10), hi.clamp(9, 60)];
            }
        }
    }
    // the taller the city, the more of its workplaces stand in towers
    let share = (top as f32 / 60.0).powf(1.4).clamp(0.12, 1.6) * rs.skyline.towers;
    let buildings = &rs.buildings;
    for (k, w) in rs.district.workplaces.iter_mut() {
        match buildings.get(k).map(|b| b.form.as_str()) {
            Some("skyscraper") => *w *= share,
            Some("tower_block" | "green_tower") => *w *= (share * 1.6).clamp(0.0, 1.4),
            _ => {}
        }
    }
    rs.district.workplaces.retain(|k, w| *w > 0.0 && !gone.contains(k));
    rs.landmarks.retain(|l| !gone.contains(&l.building));
    for mix in rs.housing.values_mut() {
        if mix.keys().any(|k| !gone.contains(k)) {
            mix.retain(|k, _| !gone.contains(k));
        }
    }
}

/// Storeys of a tall building `at` metres from the centre of a place of radius `r`: high in the core, lower further
/// out, most of them well under the tallest.
pub fn storeys(rs: &RuleSet, bt: &BuildingType, at: f32, r: f32, landmark: bool, rng: &mut Rng) -> u32 {
    let (lo, hi) = (bt.floors[0] as f32, bt.floors[1].max(bt.floors[0]) as f32);
    let u = rng.f();
    if landmark {
        return (lo + (hi - lo) * (0.55 + 0.45 * u)).round() as u32;
    }
    let core = (-(at / (r * rs.skyline.spread).max(50.0)).powi(2)).exp();
    (lo + (hi - lo) * (core * (0.18 + 0.82 * u * u.sqrt()) + (1.0 - core) * 0.25 * u)).round() as u32
}

// ------------------------------------------------------------------ designs

/// What a tower is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Use {
    Work,
    Homes,
    Both,
}

#[derive(Debug)]
pub struct Design {
    pub name: &'static str,
    /// Years it was being built.
    pub years: [i32; 2],
    pub floors: [u32; 2],
    pub uses: Use,
    pub weight: f32,
}

const fn d(name: &'static str, years: [i32; 2], floors: [u32; 2], uses: Use, weight: f32) -> Design {
    Design { name, years, floors, uses, weight }
}

/// The tower designs, in the order of their number (`form_params.design`). New ones go at the end: saved scenes keep
/// the number.
pub const DESIGNS: [Design; 21] = [
    d("international", [1950, 1986], [10, 70], Use::Work, 1.0),
    d("deco", [1914, 1946], [14, 110], Use::Work, 1.0),
    d("bundled_tubes", [1968, 1994], [34, 120], Use::Work, 0.9),
    d("crystal", [1996, 9999], [26, 160], Use::Work, 1.0),
    d("twisted", [2003, 9999], [24, 130], Use::Both, 0.7),
    d("cylinder", [1960, 9999], [12, 90], Use::Both, 0.5),
    d("octagon", [2000, 9999], [30, 140], Use::Work, 0.8),
    d("postmodern", [1978, 2008], [16, 90], Use::Work, 1.2),
    d("diagrid", [1967, 9999], [18, 120], Use::Work, 0.7),
    d("stacked", [2005, 9999], [12, 70], Use::Both, 0.8),
    d("wedge", [1974, 9999], [14, 80], Use::Work, 0.9),
    d("blades", [1962, 9999], [14, 90], Use::Both, 0.9),
    d("concrete_grid", [1958, 1984], [10, 48], Use::Work, 0.9),
    d("sky_gardens", [2006, 9999], [14, 80], Use::Both, 0.7),
    d("ribbon", [1956, 1998], [9, 48], Use::Work, 0.9),
    d("sail", [1996, 9999], [18, 120], Use::Work, 0.8),
    d("point_block", [1955, 2012], [9, 50], Use::Homes, 1.0),
    d("waves", [2006, 9999], [12, 90], Use::Homes, 0.8),
    d("brick_slab", [1935, 1988], [9, 32], Use::Homes, 1.0),
    d("pencil", [2008, 9999], [26, 130], Use::Homes, 0.8),
    d("chicago", [1880, 1930], [8, 32], Use::Both, 1.0),
];

fn suits(x: &Design, floors: u32, homes: bool) -> bool {
    (x.floors[0]..=x.floors[1]).contains(&floors) && (x.uses == Use::Both || homes == (x.uses == Use::Homes))
}

/// The year a tower that stands in `year` went up, from a draw `u`: most are of the last fifty years, some much older.
pub fn built(year: i32, u: f32) -> i32 {
    (year - (u.powf(1.35) * 95.0) as i32).max(1885).min(year.max(1885))
}

/// The design for a tower that nothing chose one for (a building placed by hand, an old scene): by its seed.
pub fn by_seed(seed: u64, year: i32, floors: u32, homes: bool) -> usize {
    let u = |k: u64| (((seed ^ 0x9E37_79B9).wrapping_mul(0xD1B5_4A32_D192_ED03).rotate_left(k as u32 * 13) >> 40) & 0xffff) as f32 / 65536.0;
    pick(&BTreeMap::new(), built(year, u(1)), floors, homes, u(2), |_| 1.0)
}

fn pick(weights: &BTreeMap<String, f32>, built: i32, floors: u32, homes: bool, u: f32, near: impl Fn(usize) -> f32) -> usize {
    let w = |loose: i32| -> Vec<f32> {
        let of = |(i, x): (usize, &Design)| {
            if !suits(x, floors, homes) || built < x.years[0] - loose || built > x.years[1].saturating_add(loose) { 0.0 } else { x.weight * weights.get(x.name).copied().unwrap_or(1.0).max(0.0) * near(i) }
        };
        DESIGNS.iter().enumerate().map(of).collect()
    };
    // (a height nobody built in its year takes what came nearest to it)
    for loose in [0, 12, 40, 4000] {
        let v = w(loose);
        let sum: f32 = v.iter().sum();
        if sum > 0.0 {
            let mut t = u * sum;
            for (i, x) in v.iter().enumerate() {
                t -= x;
                if t < 0.0 && *x > 0.0 {
                    return i;
                }
            }
            return v.iter().rposition(|x| *x > 0.0).unwrap_or(0);
        }
    }
    if homes { 16 } else { 0 }
}

/// The year and the design for a new tower at `c`: what suits it, and not what the towers near it have. `others` are
/// the towers that stand already, with their designs.
pub fn choose(rs: &RuleSet, floors: u32, homes: bool, c: Vec2, others: &[(Vec2, usize)], rng: &mut Rng) -> (i32, usize) {
    let y = built(rs.year, rng.f());
    let near = |i: usize| others.iter().filter(|o| o.1 == i).map(|o| 1.0 - 0.9 * (-(o.0.distance(c) / 260.0).powi(2)).exp()).product::<f32>();
    (y, pick(&rs.skyline.designs, y, floors, homes, rng.f(), near))
}

#[cfg(test)]
mod tests {
    use super::super::{Library, Profile};
    use super::*;

    fn rules(region: &str, year: i32) -> RuleSet {
        let p = Profile { region: region.into(), settlement: "city".into(), year, ..Default::default() };
        Library::get().resolve(&p).unwrap()
    }

    #[test]
    fn the_skyline_follows_the_city() {
        let na = rules("north_america", 2020);
        let t: Vec<u32> = [3_000, 30_000, 300_000, 3_000_000].iter().map(|p| tallest(&na, *p)).collect();
        assert!(t.windows(2).all(|w| w[0] < w[1]) && t[0] < 12 && (30..=50).contains(&t[2]) && t[3] > 70, "{t:?}");
        assert!(tallest(&rules("western_europe", 2020), 300_000) < t[2] * 3 / 4);
        assert!(tallest(&rules("north_america", 1900), 3_000_000) < 50);
        // a town has no skyscraper, a city has, and one that is told to has it whatever its size
        let mut town = na.clone();
        settle(&mut town, 20_000);
        assert!(town.landmarks.iter().all(|l| l.building != "skyscraper"));
        let mut told = na.clone();
        told.skyline.tallest_floors = 100;
        settle(&mut told, 20_000);
        assert_eq!(told.buildings["skyscraper"].floors, [60, 100]);
    }

    #[test]
    fn towers_step_down_from_the_core() {
        let mut rs = rules("north_america", 2020);
        settle(&mut rs, 1_000_000);
        let bt = rs.buildings["office_tower"].clone();
        let mut rng = Rng::new(3);
        let mut mean = |at: f32| (0..400).map(|_| storeys(&rs, &bt, at, 600.0, false, &mut rng)).sum::<u32>() as f32 / 400.0;
        let (a, b) = (mean(0.0), mean(900.0));
        assert!(a > b * 1.4, "{a} {b}");
    }

    #[test]
    fn neighbours_differ_and_fit_their_time() {
        let rs = rules("north_america", 2020);
        let mut rng = Rng::new(9);
        let mut others: Vec<(Vec2, usize)> = vec![];
        for i in 0..60 {
            let c = Vec2::new((i % 8) as f32 * 70.0, (i / 8) as f32 * 70.0);
            let floors = 14 + (i * 7) % 60;
            let (y, k) = choose(&rs, floors, i % 3 == 0, c, &others, &mut rng);
            assert!(DESIGNS[k].floors[0] <= floors && floors <= DESIGNS[k].floors[1], "{} with {floors}", DESIGNS[k].name);
            assert!(y <= 2020 && y - 45 < DESIGNS[k].years[1] && y + 45 > DESIGNS[k].years[0], "{} in {y}", DESIGNS[k].name);
            others.push((c, k));
        }
        let kinds: std::collections::BTreeSet<usize> = others.iter().map(|o| o.1).collect();
        assert!(kinds.len() >= 14, "{kinds:?}");
        let same = others.iter().enumerate().flat_map(|(i, a)| others[..i].iter().map(move |b| (a, b))).filter(|(a, b)| a.0.distance(b.0) < 75.0 && a.1 == b.1).count();
        assert!(same <= 8, "{same} pairs of alike neighbours");
        let old: Vec<usize> = (0..40).map(|s| by_seed(s * 977, 1928, 25, false)).collect();
        assert!(old.iter().all(|k| DESIGNS[*k].years[0] <= 1940));
    }
}
