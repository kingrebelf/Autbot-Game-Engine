//! Time period and technology level: two sliders every architect tool understands.
//!
//! `year` is the calendar year (negative = BCE). It picks the era, which decides what things look like and how people
//! live. `technology` runs from 0 (stone age) to 10 (spaceflight as transport) and decides what can be built at all:
//! railways from 5, airfields from 6, container ports from 7.3. It follows the year unless it is set, so a world may
//! be ahead of its time (1850 with airships and airports) or behind it. The numbers are in
//! `rules/architect/technology.json`; the world's own sliders are the settings `world_year` and `technology`.

use super::{Library, Profile};
use serde_json::{json, Value};
use std::sync::OnceLock;

const TECHNOLOGY: &str = include_str!("../../rules/architect/technology.json");

/// The settings' default year: "today".
pub const TODAY: i32 = 2025;

/// The technology rule file (a `rules/architect/technology.json` next to the executable replaces it).
pub fn defs() -> &'static Value {
    static D: OnceLock<Value> = OnceLock::new();
    D.get_or_init(|| serde_json::from_str(&super::read_override("technology.json", TECHNOLOGY)).expect("rules/architect/technology.json"))
}

fn pairs(key: &str) -> Vec<(f32, f32)> {
    defs()[key].as_array().into_iter().flatten().filter_map(|p| Some((p[0].as_f64()? as f32, p[1].as_f64()? as f32))).collect()
}

fn along(c: impl Iterator<Item = (f32, f32)>, x: f32) -> f32 {
    let mut last: Option<(f32, f32)> = None;
    for (a, v) in c {
        if x <= a {
            return last.map_or(v, |(b, w)| if a > b { w + (v - w) * (x - b) / (a - b) } else { v });
        }
        last = Some((a, v));
    }
    last.map_or(0.0, |l| l.1)
}

/// The usual technology level of a year.
pub fn tech_of(year: i32) -> f32 {
    along(pairs("curve").into_iter(), year as f32)
}

/// The year in which a technology level was usual.
pub fn year_of(tech: f32) -> i32 {
    along(pairs("curve").into_iter().map(|(y, t)| (t, y)), tech).round() as i32
}

/// The architect era of a year: the latest one that has begun.
pub fn era_of(year: i32) -> String {
    let lib = Library::get();
    let start = |k: &str| lib.eras[k]["years"][0].as_i64().unwrap_or(0) as i32;
    let begun = lib.eras().into_iter().filter(|k| start(k) <= year).max_by_key(|k| start(k));
    begun.or_else(|| lib.eras().into_iter().min_by_key(|k| start(k))).unwrap_or("modern").to_string()
}

/// A typical year of an era.
pub fn year_in(era: &str) -> i32 {
    defs()["era_year"][era].as_i64().map(|y| y as i32).or_else(|| Library::get().eras.get(era).and_then(|v| Some(((v["years"][0].as_i64()? + v["years"][1].as_i64()?) / 2) as i32))).unwrap_or(TODAY)
}

/// The level from which a capability exists (unknown names: never).
pub fn from(capability: &str) -> f32 {
    defs()["capabilities"][capability]["from"].as_f64().map_or(f32::MAX, |v| v as f32)
}

/// Can this be built at that technology level? (`rail`, `airfield`, `container`...: technology.json)
pub fn has(tech: f32, capability: &str) -> bool {
    tech + 1e-4 >= from(capability)
}

/// Can this building type exist at that level?
pub fn allows(tech: f32, building: &str) -> bool {
    defs()["needs"][building].as_str().is_none_or(|c| has(tech, c))
}

/// "needs technology 6 (about 1912): grass airfields", for messages.
pub fn needs(capability: &str) -> String {
    let t = from(capability);
    format!("{} need technology {t} (usual from about {})", defs()["capabilities"][capability]["label"].as_str().unwrap_or(capability), year_of(t))
}

/// Settle year, technology and era of a profile from tool parameters. `named_era` is an era given outright or found in
/// the description. Whatever is missing follows from the rest.
pub(super) fn settle(prof: &mut Profile, p: &Value, named_era: bool) {
    let year = p.get("year").and_then(|v| v.as_f64()).map(|v| v.round() as i32);
    let tech = p.get("technology").and_then(|v| v.as_f64()).filter(|t| *t >= 0.0).map(|t| (t as f32).min(10.0));
    prof.year = match (year, named_era, tech) {
        (Some(y), _, _) => y,
        (None, true, _) => year_in(&prof.era),
        (None, false, Some(t)) => year_of(t),
        _ => TODAY,
    };
    if !named_era {
        prof.era = era_of(prof.year);
    }
    prof.technology = tech.unwrap_or_else(|| tech_of(prof.year));
}

/// Tool parameters with the world's own year and technology (settings `world_year`, `technology`) filled in where the
/// call names neither an era nor a year. The result is what gets stored with a plan, so it keeps its period when the
/// sliders move later.
pub fn with_world(world_year: f32, technology: f32, p: &Value) -> Value {
    let mut p = p.clone();
    let named = p.get("era").is_some_and(|v| v.is_string()) || p.get("describe").and_then(|d| d.as_str()).is_some_and(|d| !Library::get().interpret(d).1["recognised"]["era"].is_null());
    if let Some(o) = p.as_object_mut() {
        let has = |o: &serde_json::Map<String, Value>, k: &str| o.get(k).is_some_and(|v| !v.is_null());
        if !named && !has(o, "year") {
            let own_tech = has(o, "technology");
            if !own_tech || technology >= 0.0 || world_year.round() as i32 != TODAY {
                o.insert("year".into(), json!(world_year.round() as i32));
            }
            if !own_tech && technology >= 0.0 {
                o.insert("technology".into(), json!(technology));
            }
        }
    }
    p
}

/// What a period can build, for agents.
pub fn describe(year: i32, era: &str, tech: f32) -> Value {
    let caps = defs()["capabilities"].as_object();
    let list = |on: bool| -> Vec<Value> {
        let mut v: Vec<(f32, Value)> = caps
            .into_iter()
            .flatten()
            .map(|(k, c)| (c["from"].as_f64().unwrap_or(0.0) as f32, k, c))
            .filter(|(f, _, _)| (tech + 1e-4 >= *f) == on)
            .map(|(f, k, c)| (f, json!({"id": k, "label": c["label"], "technology": crate::architect::geom::r2(f), "usual_from_year": year_of(f)})))
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.into_iter().map(|x| x.1).collect()
    };
    let age = defs()["ages"].as_array().into_iter().flatten().rfind(|a| a[0].as_f64().is_some_and(|f| f as f32 <= tech + 1e-4)).map(|a| a[1].clone());
    json!({"year": year, "era": era, "technology": super::geom::r2(tech), "usual_for_year": super::geom::r2(tech_of(year)), "age": age, "can_build": list(true), "not_yet": list(false)})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architect::profile_from;

    #[test]
    fn year_and_technology_follow_each_other() {
        let mut last = -1.0;
        for y in (-10000..3000).step_by(50) {
            let t = tech_of(y);
            assert!(t >= last && (0.0..=10.0).contains(&t), "{y}: {t}");
            last = t;
        }
        assert!((year_of(tech_of(1912)) - 1912).abs() <= 1);
        for (y, era) in [(-9000, "prehistoric"), (-2000, "ancient"), (900, "medieval"), (1650, "early_modern"), (1850, "industrial"), (2025, "modern"), (2050, "near_future"), (2500, "far_future")] {
            assert_eq!(era_of(y), era, "{y}");
            assert_eq!(era_of(year_in(era)), era);
        }
    }

    #[test]
    fn profiles_settle_their_period() {
        let f = |v: Value| profile_from(&v).0;
        let p = f(json!({}));
        assert_eq!((p.era.as_str(), p.year), ("modern", TODAY));
        // a year given wins over the period that the words sound like
        let p = f(json!({"describe": "a coastal industrial city", "year": 2015}));
        assert_eq!((p.era.as_str(), p.year), ("modern", 2015));
        assert!(has(p.technology, "container") && !has(p.technology, "vertiport"));
        let p = f(json!({"describe": "a fishing village in medieval Japan"}));
        assert_eq!(p.era, "medieval");
        assert!(!has(p.technology, "rail") && has(p.technology, "sail"));
        assert_eq!(f(json!({"technology": 5.4})).era, "industrial");
        // ahead of its time: Victorian looks, with airports
        let p = f(json!({"year": 1850, "technology": 7.2}));
        assert_eq!(p.era, "industrial");
        assert!(allows(p.technology, "regional_airport"));
        // the building lists follow
        let rs = Library::get().resolve(&f(json!({"era": "modern", "technology": 5.0, "settlement": "city"}))).unwrap();
        assert!(!rs.landmarks.iter().any(|l| l.building.contains("airport")));
    }

    #[test]
    fn the_world_sliders_fill_in_only_what_a_call_leaves_open() {
        assert_eq!(with_world(1200.0, -1.0, &json!({}))["year"], 1200);
        assert!(with_world(1200.0, 3.0, &json!({"era": "modern"})).get("year").is_none());
        assert!(with_world(1200.0, 3.0, &json!({"describe": "a Roman town"})).get("technology").is_none());
        assert_eq!(with_world(2025.0, 9.5, &json!({}))["technology"], 9.5);
        assert_eq!(profile_from(&with_world(2025.0, -1.0, &json!({"technology": 3.0}))).0.era, "medieval");
    }

    #[test]
    fn every_name_in_the_file_exists() {
        let lib = Library::get();
        for (b, c) in defs()["needs"].as_object().unwrap() {
            assert!(lib.base["buildings"].get(b).is_some(), "no building {b}");
            assert!(from(c.as_str().unwrap()) < 11.0, "no capability {c}");
        }
        for e in lib.eras() {
            assert!(defs()["era_year"][e].is_i64(), "{e}");
        }
    }
}
