//! Dynamic city events: unscripted situations that come out of the population and the clock, so the city does
//! something when the player is not on a mission. Arguments between people who dislike each other, street
//! performers in the evening, weekend matches, public holidays with a parade and fireworks, shops closed for the
//! day, building work on construction sites, rain that empties the parks, traffic accidents at rush hour, and
//! emergency services (police, firefighters, paramedics from the population's own staff) answering witness
//! reports.
//!
//! Each event is also a stimulus (`mind.rs`), so people nearby see or hear it and react in character.

use super::genesis::{d2, Rng};
use super::model::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CityEvent {
    pub id: u32,
    /// argument, performance, match, celebration, closure, construction, weather, accident, emergency
    pub kind: String,
    pub label: String,
    pub at: [f32; 2],
    /// place index, when it happens at a building
    pub place: Option<usize>,
    /// absolute game hours
    pub start: f64,
    pub end: f64,
    /// residents taking part (arguers, performers, responders, fans)
    pub people: Vec<u32>,
    /// the stimulus kind people perceive while it lasts ("" = none)
    pub stimulus: String,
    pub intensity: f32,
    /// last time the stimulus was given out
    #[serde(default)]
    pub pulsed: f64,
    /// opening hours to put back when a closure ends
    #[serde(default)]
    pub saved_open: Option<[f32; 2]>,
}

/// What the director needs to know about the world right now.
pub struct Ctx<'a> {
    pub places: &'a [Place],
    pub residents: &'a [Resident],
    pub now: f64,
    pub rain: f32,
    pub seed: u64,
    /// events per game hour across the whole population, scaled by size (1 = normal)
    pub rate: f32,
    pub active: &'a [CityEvent],
}

fn hour_of(now: f64) -> f32 {
    (now - (now / 24.0).floor() * 24.0) as f32
}

/// A public holiday every few weeks (by day number).
pub fn holiday(day: i64) -> bool {
    day.rem_euclid(28) == 13
}

/// Everyone that `f` picks, in their order: on the frame's threads, since a city has hundreds of thousands of them.
fn those(residents: &[Resident], f: impl Fn(&Resident) -> bool + Sync) -> Vec<usize> {
    use rayon::prelude::*;
    let pick = || residents.par_iter().enumerate().with_min_len(4096).filter(|(_, r)| f(r)).map(|(i, _)| i).collect();
    crate::engine::frame_pool().install(pick)
}

/// Roll for new events for the game hour that `now` falls in (call once per game hour; deterministic).
pub fn roll(c: &Ctx, next_id: &mut u32) -> Vec<CityEvent> {
    let day = (c.now / 24.0).floor() as i64;
    let hour = hour_of(c.now);
    let slot = (c.now.floor()) as u64;
    let mut rng = Rng::new(Rng::mix(c.seed ^ 0xe7e7_e7e7, slot));
    let mut out = vec![];
    let busy = |kind: &str| c.active.iter().any(|e| e.kind == kind);
    let scale = (c.residents.len() as f32 / 500.0).clamp(0.2, 8.0) * c.rate;
    let weekend = day.rem_euclid(7) >= 5;
    let mut new = |kind: &str, label: String, at: [f32; 2], place: Option<usize>, hours: f32, people: Vec<u32>, stimulus: &str, intensity: f32, next: &mut u32| {
        *next += 1;
        CityEvent { id: *next, kind: kind.into(), label, at, place, start: c.now, end: c.now + hours as f64, people, stimulus: stimulus.into(), intensity, pulsed: f64::MIN, saved_open: None }
    };
    // arguments: two people who are out, angry or who dislike each other
    if hour > 8.0 && rng.chance((0.25 * scale).min(0.9)) {
        let out_now: Vec<&Resident> = those(c.residents, |r| r.age >= 14.0 && r.trip.is_none() && matches!(r.activity, Activity::Socialise | Activity::Leisure | Activity::Shopping | Activity::Eat) && r.at.is_some()).into_iter().map(|i| &c.residents[i]).collect();
        if out_now.len() >= 2 {
            let a = out_now[rng.below(out_now.len())];
            if let Some(b) = out_now.iter().filter(|b| b.id != a.id && b.at == a.at).min_by(|x, y| (x.mood.anger + x.personality.agreeableness).total_cmp(&(y.mood.anger + y.personality.agreeableness))) {
                let heat = (1.0 - a.personality.agreeableness) + (1.0 - b.personality.agreeableness) + a.mood.anger + b.mood.anger;
                if heat > 1.0 || rng.chance(0.3) {
                    let pl = a.at.unwrap();
                    out.push(new("argument", format!("{} and {} argue at {}", a.name, b.name, c.places[pl].label), c.places[pl].door, Some(pl), 0.25, vec![a.id, b.id], "argument", (0.3 + heat * 0.15).min(0.8), next_id));
                }
            }
        }
    }
    // street performers in the evening at a park, square or shopping street
    if (16.0..21.0).contains(&hour) && !busy("performance") && rng.chance((0.35 * scale).min(0.9)) {
        let spots: Vec<usize> = c.places.iter().enumerate().filter(|(_, p)| p.outdoor() || p.offers().contains(&"shopping")).map(|(i, _)| i).collect();
        if !spots.is_empty() {
            let pl = spots[rng.below(spots.len())];
            let act = *rng.pick(&["a busker plays guitar", "a street magician", "a jazz trio", "a breakdance crew", "a living statue"]);
            out.push(new("performance", format!("{act} at {}", c.places[pl].label), c.places[pl].door, Some(pl), rng.range(1.0, 2.0), vec![], "performance", 0.6, next_id));
        }
    }
    // weekend matches at a sports ground
    if weekend && (13.0..15.0).contains(&hour) && !busy("match") {
        if let Some(pl) = c.places.iter().position(|p| p.kind.contains("sports") || p.kind.contains("stadium") || p.kind.contains("pitch")) {
            let fans: Vec<u32> = c.residents.iter().filter(|r| r.likes.iter().any(|l| l == "sport") && r.status == Status::Ok).take(200).map(|r| r.id).collect();
            out.push(new("match", format!("a match at {}", c.places[pl].label), c.places[pl].door, Some(pl), 2.0, fans, "celebration", 0.7, next_id));
        }
    }
    // public holidays: a parade at midday and fireworks at night in the city centre
    if holiday(day) {
        let centre = c.places.iter().position(|p| p.district.contains("owntown") || p.kind.contains("plaza") || p.kind.contains("square") || p.kind.contains("town_hall")).or(c.places.iter().position(|p| p.outdoor()));
        if let Some(pl) = centre {
            if (11.0..12.0).contains(&hour) && !busy("celebration") {
                out.push(new("celebration", format!("holiday parade at {}", c.places[pl].label), c.places[pl].door, Some(pl), 2.0, vec![], "parade", 0.8, next_id));
            }
            if (21.0..22.0).contains(&hour) && !busy("fireworks") {
                out.push(new("fireworks", format!("holiday fireworks over {}", c.places[pl].label), c.places[pl].door, Some(pl), 0.5, vec![], "fireworks", 0.9, next_id));
            }
        }
    }
    // a shop or bar closed for the day (repairs, a family matter, a holiday)
    if (hour - 6.0).abs() < 0.5 {
        let shops: Vec<usize> = c.places.iter().enumerate().filter(|(_, p)| p.open != [0.0, 0.0] && p.category == "commercial").map(|(i, _)| i).collect();
        let n = ((shops.len() as f32 * 0.03).round() as usize).max(if shops.is_empty() { 0 } else { 1 });
        for _ in 0..n {
            let pl = shops[rng.below(shops.len())];
            let why = *rng.pick(&["closed for repairs", "closed for a family matter", "closed for stocktaking", "closed: burst pipe"]);
            out.push(new("closure", format!("{} {why}", c.places[pl].label), c.places[pl].door, Some(pl), 24.0 - hour, vec![], "", 0.0, next_id));
        }
    }
    // building work on construction sites, on working days
    if !weekend && (7.0..8.0).contains(&hour) {
        for (i, p) in c.places.iter().enumerate().filter(|(_, p)| p.kind.contains("construction")) {
            out.push(new("construction", format!("building work at {}", p.label), p.door, Some(i), 8.5, vec![], "construction", 0.3, next_id));
        }
    }
    // rain: parks empty, people hurry (one event while it lasts)
    if c.rain > 0.35 && !busy("weather") {
        out.push(new("weather", if c.rain > 0.75 { "a downpour clears the streets".into() } else { "rain sends people indoors".into() }, [0.0, 0.0], None, 1.0, vec![], "", c.rain, next_id));
    }
    // traffic accidents, likelier at rush hour, where people drive
    let rush = (7.0..9.5).contains(&hour) || (16.5..19.0).contains(&hour);
    if rng.chance(((if rush { 0.12 } else { 0.03 }) * scale).min(0.5)) {
        let drivers = those(c.residents, |r| r.trip.as_ref().is_some_and(|t| t.by_car));
        if !drivers.is_empty() {
            let d = &c.residents[drivers[rng.below(drivers.len())]];
            let at = d.trip.as_ref().unwrap().pos(c.now);
            out.push(new("accident", format!("{} has a car accident", d.name), at, None, 0.75, vec![d.id], "accident", 0.7, next_id));
        }
    }
    out
}

/// Which occupations answer which emergencies.
pub fn responders_for(kind: &str) -> &'static [&'static str] {
    match kind {
        "fire" | "explosion" | "blast" => &["firefighter", "nurse", "doctor", "police officer"],
        "accident" | "crash" | "collision" => &["nurse", "police officer", "firefighter"],
        "gunshot" | "gunfire" | "shooting" | "fight" | "assault" | "attack" | "theft" | "robbery" | "mugging" => &["police officer", "nurse"],
        "scream" => &["police officer"],
        _ => &[],
    }
}

/// Pick the nearest on-duty responders (at work now) for an emergency at `at`: up to `per_trade` of each trade.
pub fn dispatch(places: &[Place], residents: &[Resident], kind: &str, at: [f32; 2], per_trade: usize) -> Vec<(usize, f32)> {
    let mut out = vec![];
    let trades = responders_for(kind);
    if trades.is_empty() {
        return out;
    }
    let on_duty = those(residents, |r| r.activity == Activity::Work && r.trip.is_none() && r.status == Status::Ok && trades.contains(&r.occupation.as_str()));
    for trade in trades {
        let mut cands: Vec<(f32, usize)> = on_duty
            .iter()
            .map(|&i| (i, &residents[i]))
            .filter(|(_, r)| r.occupation == *trade)
            .map(|(i, r)| (d2(places[r.at.unwrap_or(r.home)].door, at), i))
            .collect();
        cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.extend(cands.into_iter().take(per_trade).map(|(d, i)| (i, d.sqrt())));
    }
    out
}
