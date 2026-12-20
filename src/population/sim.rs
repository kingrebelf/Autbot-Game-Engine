//! Daily life: needs, moods and money change with what people do, and each person picks what to do next by
//! weighing their needs, personality, schedule, what is open and what they can afford (utility-based choice).
//!
//! Everything here works on absolute game hours (`day * 24 + time_of_day`), with no positions in the world
//! beyond building doors, so it runs the same for someone next to the player and someone across the planet.

use super::genesis::{d2, wage, Rng};
use super::model::*;

/// Rain now (0..1), set by the engine each tick: it keeps people out of parks and squares.
pub static RAIN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn rain() -> f32 {
    f32::from_bits(RAIN.load(std::sync::atomic::Ordering::Relaxed))
}

pub const WALK_MS: f32 = 1.35;
pub const DRIVE_MS: f32 = 9.0;

/// 0 = Monday .. 6 = Sunday
pub fn weekday(day: i64) -> i64 {
    day.rem_euclid(7)
}

pub fn in_window(hour: f32, w: [f32; 2]) -> bool {
    let [a, b] = w;
    if a == b {
        false
    } else if a < b {
        hour >= a && hour < b
    } else {
        hour >= a || hour < b
    }
}

/// Hours from `hour` until the clock next reads `target` (0..24).
pub fn hours_until(hour: f32, target: f32) -> f32 {
    (target - hour).rem_euclid(24.0)
}

pub fn works_today(r: &Resident, day: i64) -> bool {
    match r.occupation.as_str() {
        "student" => weekday(day) < 5,
        "retired" | "unemployed" | "toddler" => false,
        _ if r.workplace.is_none() => false,
        _ => r.weekend_work && (r.id as i64 + day) % 7 != 0 && (r.id as i64 * 3 + day) % 7 != 1 || !r.weekend_work && weekday(day) < 5,
    }
}

/// When this person goes to bed and gets up (hours), from their age, character and job.
pub fn sleep_window(r: &Resident) -> [f32; 2] {
    let lark = r.personality.conscientiousness - 0.5;
    let mut bed = 23.0 - lark * 1.5 + if r.age < 12.0 { -2.5 } else if r.age < 18.0 { 0.0 } else if r.age > 65.0 { -1.0 } else { 0.3 };
    let mut wake = bed + if r.age < 12.0 { 10.5 } else { 7.8 };
    if r.shift != [0.0, 0.0] && r.occupation != "student" {
        let [s, e] = r.shift;
        if s >= 20.0 || s < 4.0 {
            // night shift: sleep after it
            bed = e + 1.0;
            wake = bed + 7.5;
        } else if s < 7.0 {
            wake = s - 1.0;
            bed = wake - 7.8;
        } else if e >= 22.0 {
            bed = (e + 1.5).min(26.0);
            wake = bed + 8.0;
        } else {
            // up in time for work
            if wake.rem_euclid(24.0) > s - 0.75 {
                wake = s - 0.75;
                bed = bed.min(wake + 24.0 - 7.0);
            }
        }
    }
    [bed.rem_euclid(24.0), wake.rem_euclid(24.0)]
}

/// Change needs, money and mood over `dh` game hours of the current activity.
pub fn live(r: &mut Resident, dh: f32, places: &[Place]) {
    if dh <= 0.0 || r.status == Status::Dead {
        return;
    }
    let n = &mut r.needs;
    let a = r.activity;
    let travelling = r.trip.is_some();
    match a {
        Activity::Sleep if !travelling => {
            n.energy += 0.135 * dh;
            n.hunger += 0.025 * dh;
        }
        _ => {
            n.energy -= if matches!(a, Activity::Work | Activity::School) { 0.07 } else { 0.055 } * dh;
            n.hunger += 0.065 * dh;
        }
    }
    let with_people = matches!(a, Activity::Socialise | Activity::Work | Activity::School | Activity::Eat | Activity::Worship) && !travelling;
    let at_home_together = matches!(a, Activity::Home) && r.relations.iter().any(|x| x.kind == "partner" || x.kind == "family");
    n.social += if with_people { if a == Activity::Socialise { -0.45 } else { -0.08 } } else if at_home_together { -0.03 } else { 0.035 + 0.03 * r.personality.extraversion } * dh;
    n.fun += match a {
        Activity::Leisure | Activity::Socialise if !travelling => -0.4,
        Activity::Shopping | Activity::Eat => -0.1,
        Activity::Home => -0.02,
        Activity::Sleep => 0.0,
        _ => 0.045,
    } * dh;
    if a == Activity::Eat && !travelling {
        n.hunger -= 1.2 * dh;
    }
    n.energy = n.energy.clamp(0.0, 1.0);
    n.hunger = n.hunger.clamp(0.0, 1.0);
    n.social = n.social.clamp(0.0, 1.0);
    n.fun = n.fun.clamp(0.0, 1.0);
    // money: wages at work; meals out and shopping cost
    if !travelling {
        match a {
            Activity::Work => r.money += wage(&r.occupation) * dh,
            Activity::Eat if r.at.is_some_and(|p| p != r.home) => r.money -= 14.0 * dh,
            Activity::Shopping => r.money -= 25.0 * dh * super::genesis::tier_factor(&r.wealth).max(0.5),
            Activity::Socialise if r.at.is_some_and(|p| places[p].offers().contains(&"bar")) => r.money -= 10.0 * dh,
            _ => {}
        }
    }
    // mood drifts towards how well needs are met, quicker for the anxious
    let pressure = (1.0 - n.energy) * 0.8 + n.hunger + n.social * (0.4 + 0.6 * r.personality.extraversion) + n.fun * 0.6;
    let broke = if r.money < 0.0 { 0.4 } else if r.money < 50.0 { 0.15 } else { 0.0 };
    let target = (0.75 - pressure * 0.45 - broke - r.personality.neuroticism * 0.15).clamp(-1.0, 1.0);
    let k = (dh * (0.25 + r.personality.neuroticism * 0.3)).min(1.0);
    let m = &mut r.mood;
    m.valence += (target - m.valence) * k;
    m.arousal += ((if matches!(a, Activity::Sleep) { 0.05 } else { 0.25 }) - m.arousal) * (dh * 0.6).min(1.0);
    m.fear *= (-dh * 1.2).exp();
    m.anger *= (-dh * (0.6 + r.personality.agreeableness)).exp();
    // memories fade (strong ones and the anxious hold on longer)
    let keep = 24.0 * 6.0 * (0.5 + r.personality.neuroticism);
    for mem in r.memory.iter_mut() {
        mem.strength *= (-dh / keep).exp();
    }
    r.memory.retain(|m| m.strength >= 0.05);
}

/// Nearest few places offering `what` that are open at `hour` (and will be for `stay` hours), by door distance.
fn find_place(places: &[Place], from: [f32; 2], what: &str, hour: f32, rng: &mut Rng, max_m: f32) -> Option<usize> {
    let mut best: Vec<(f32, usize)> = places
        .iter()
        .enumerate()
        .filter(|(_, p)| p.offers().contains(&what) && p.is_open(hour) && p.is_open((hour + 0.75).rem_euclid(24.0)))
        .map(|(i, p)| (d2(p.door, from), i))
        .filter(|(d, _)| *d < max_m * max_m)
        .collect();
    best.sort_by(|a, b| a.0.total_cmp(&b.0));
    best.truncate(3);
    if best.is_empty() {
        None
    } else {
        Some(best[rng.below(best.len())].1)
    }
}

/// Where someone is now: their place's door, or along their trip.
pub fn position(r: &Resident, places: &[Place], now: f64) -> [f32; 2] {
    if let Some(t) = &r.trip {
        return t.pos(now);
    }
    if let Some(s) = r.spot {
        return s;
    }
    places.get(r.at.unwrap_or(r.home)).map(|p| p.door).unwrap_or([0.0, 0.0])
}

/// A decision: what to do, where, until when (absolute hours), and why (for debugging and agents).
#[derive(Debug, Clone)]
pub struct Choice {
    pub activity: Activity,
    pub place: usize,
    pub until: f64,
    pub why: String,
}

/// Utility-based choice of the next activity.
pub fn decide(r: &Resident, places: &[Place], homes: &std::collections::HashMap<u32, usize>, now: f64, rng: &mut Rng) -> Choice {
    let day = (now / 24.0).floor() as i64;
    let hour = (now - day as f64 * 24.0) as f32;
    let here = position(r, places, now);
    let n = r.needs;
    let p = r.personality;
    let child = r.age < 13.0;
    let [bed, wake] = sleep_window(r);
    let night = in_window(hour, [bed, wake]);
    let mut options: Vec<(f32, Activity, usize, f32, String)> = vec![];
    let home = r.home;
    // sleep
    {
        // at night: to bed until morning; in the day only the exhausted nap, for an hour or so
        let s = if night { 6.0 } else { 0.0 } + (0.4 - n.energy).max(0.0) * 10.0;
        let how_long = if night { hours_until(hour, wake).max(0.5) } else { 1.0 + (0.4 - n.energy).max(0.0) * 3.0 };
        options.push((s, Activity::Sleep, home, how_long, if night { "bedtime".into() } else { "exhausted, a nap".into() }));
    }
    // work or school
    if let Some(w) = r.workplace {
        let [s, e] = r.shift;
        let soon = hours_until(hour, s) < 0.6 || in_window(hour, [s, e]);
        if works_today(r, if hour < e && s > e { day - 1 } else { day }) && soon {
            let left = hours_until(hour, e).max(0.25);
            let act = if r.occupation == "student" { Activity::School } else { Activity::Work };
            options.push((7.0 + p.conscientiousness * 2.0 - (1.0 - n.energy) * 2.0, act, w, left, format!("shift {:.0}-{:.0}", s, e)));
        }
    }
    // eating
    {
        let meal = [(7.0, 8.5), (12.0, 13.5), (18.0, 20.0)].iter().any(|(a, b)| hour >= *a && hour < *b);
        let s = n.hunger * 3.0 + if meal { 1.2 } else { 0.0 };
        let out = !child && r.money > 40.0 && rng.chance(0.15 + 0.3 * p.extraversion + 0.2 * (super::genesis::tier_factor(&r.wealth) - 1.0).max(0.0));
        let place = if out { find_place(places, here, "eat", hour, rng, 1500.0) } else { None };
        options.push((s, Activity::Eat, place.unwrap_or(home), 0.75, if place.is_some() { "hungry, eating out".into() } else { "hungry".into() }));
    }
    if !night && !(child && !(8.0..19.0).contains(&hour)) {
        // socialising: visit a friend or meet at a bar, cafe or park
        let friends: Vec<&Relation> = r.relations.iter().filter(|x| x.kind == "friend" && x.affinity > 0.2).collect();
        if !friends.is_empty() || p.extraversion > 0.5 {
            let s = n.social * (1.0 + 1.5 * p.extraversion) + rng.range(-0.2, 0.2);
            let want = if r.likes.iter().any(|l| l == "bar") && hour >= 17.0 { "bar" } else if r.likes.iter().any(|l| l == "cafe") && hour < 18.0 { "cafe" } else { "park" };
            let venue = find_place(places, here, want, hour, rng, 1200.0).or_else(|| find_place(places, here, "socialise", hour, rng, 1200.0));
            let place = match (venue, friends.first()) {
                (Some(v), _) if rng.chance(0.6) => Some(v),
                (_, Some(f)) => homes.get(&f.id).copied(),
                (v, None) => v,
            };
            if let Some(pl) = place {
                options.push((s, Activity::Socialise, pl, rng.range(1.0, 2.5), format!("lonely ({:.2}), meeting people at {}", n.social, places[pl].label)));
            }
        }
        // leisure from what they like
        for like in r.likes.iter() {
            let what = match like.as_str() {
                "park" => "park",
                "sport" => "sport",
                "reading" => "reading",
                "shopping" => continue,
                "cafe" => "cafe",
                _ => continue,
            };
            if let Some(pl) = find_place(places, here, what, hour, rng, 1500.0) {
                options.push((n.fun * (1.3 + p.openness * 0.5) + rng.range(-0.15, 0.15), Activity::Leisure, pl, rng.range(0.75, 2.0), format!("bored, likes {like}")));
                break;
            }
        }
        // shopping
        if !child && r.money > 30.0 {
            let s = 0.35 + if r.likes.iter().any(|l| l == "shopping") { 0.6 } else { 0.0 } + n.fun * 0.3 + rng.range(-0.2, 0.2);
            if let Some(pl) = find_place(places, here, "shopping", hour, rng, 2000.0) {
                options.push((s, Activity::Shopping, pl, rng.range(0.5, 1.5), "errands and shopping".into()));
            }
        }
        // worship on the weekly day
        if weekday(day) == 6 && (8.0..13.0).contains(&hour) && r.likes.iter().any(|l| l == "worship") {
            if let Some(pl) = find_place(places, here, "worship", hour, rng, 3000.0) {
                options.push((2.5, Activity::Worship, pl, 1.5, "weekly service".into()));
            }
        }
        // the odd errand at a civic building
        if !child && weekday(day) < 5 && rng.chance(0.04) {
            if let Some(pl) = find_place(places, here, "errand", hour, rng, 3000.0) {
                options.push((1.0, Activity::Errand, pl, 0.75, "an errand".into()));
            }
        }
    }
    // home is the fallback
    options.push((0.6 + if hour >= 20.0 { 0.6 } else { 0.0 } + if child { 0.5 } else { 0.0 } + r.mood.fear * 6.0, Activity::Home, home, rng.range(0.5, 1.5), "at home".into()));
    // rain makes the open air less tempting
    let wet = rain();
    if wet > 0.05 {
        for o in options.iter_mut() {
            if matches!(o.1, Activity::Leisure | Activity::Socialise) && places[o.2].outdoor() {
                o.0 -= wet * 2.5;
            }
        }
    }
    let best = options.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
    Choice { activity: best.1, place: best.2, until: now + best.3 as f64, why: best.4 }
}

/// Advance one resident to `now`. Returns true when they arrived somewhere or started a trip.
/// `embodied`: their movement is done by an entity in the world, so trips end when that entity arrives,
/// not by the clock.
pub fn step(r: &mut Resident, places: &[Place], homes: &std::collections::HashMap<u32, usize>, now: f64, dh: f32, embodied: bool, seed: u64) -> bool {
    if matches!(r.status, Status::Dead | Status::Arrested) {
        return false;
    }
    live(r, dh, places);
    let mut changed = false;
    if let Some(t) = &r.trip {
        if !embodied && now >= t.arrive {
            finish_trip(r, places);
            changed = true;
        }
    }
    if r.trip.is_none() && now >= r.until {
        let mut rng = Rng::new(Rng::mix(Rng::mix(seed, r.id as u64), (now * 4.0) as u64));
        let c = decide(r, places, homes, now, &mut rng);
        let from = position(r, places, now);
        let to = places[c.place].door;
        r.activity = c.activity;
        r.until = c.until;
        if r.at != Some(c.place) || r.spot.is_some() {
            let dist = d2(from, to).sqrt();
            let by_car = r.owns_car && dist > 1200.0;
            let travel_h = dist / if by_car { DRIVE_MS } else if r.age > 70.0 { WALK_MS * 0.75 } else { WALK_MS } / 3600.0;
            r.trip = Some(Trip { from, to, start: now, arrive: now + travel_h as f64, by_car, hurry: false });
            r.spot = None;
            r.at = Some(c.place);
            // the activity starts on arrival, so it lasts as long as planned
            r.until += travel_h as f64;
            changed = true;
        }
    }
    changed
}

/// Send someone to a place for an activity until `until` (an event they go to: a match, a parade).
pub fn send_to_place(r: &mut Resident, places: &[Place], now: f64, place: usize, activity: Activity, until: f64) {
    let from = position(r, places, now);
    let to = places[place].door;
    let dist = d2(from, to).sqrt();
    let by_car = r.owns_car && dist > 1200.0;
    let h = dist / if by_car { DRIVE_MS } else { WALK_MS } / 3600.0;
    r.trip = if dist > 0.5 { Some(Trip { from, to, start: now, arrive: now + h as f64, by_car, hurry: false }) } else { None };
    r.spot = None;
    r.at = Some(place);
    r.activity = activity;
    r.until = until.max(now + h as f64 + 0.25);
}

/// The trip is over: they are at its end, which is a door or a spot in the open.
pub fn finish_trip(r: &mut Resident, places: &[Place]) {
    if let Some(t) = r.trip.take() {
        let door = places.get(r.at.unwrap_or(r.home)).map(|p| p.door).unwrap_or(t.to);
        r.spot = if d2(t.to, door) > 1.0 { Some(t.to) } else { None };
    }
}

/// Send someone off on foot to a spot in the open (fleeing, going to watch or help) until `until`.
pub fn go_to_spot(r: &mut Resident, places: &[Place], now: f64, to: [f32; 2], hurry: bool, until: f64) {
    let from = position(r, places, now);
    let dist = d2(from, to).sqrt();
    let speed = if hurry { WALK_MS * 2.5 } else { WALK_MS };
    r.trip = if dist > 0.5 { Some(Trip { from, to, start: now, arrive: now + (dist / speed / 3600.0) as f64, by_car: false, hurry }) } else { None };
    r.spot = Some(to);
    r.activity = Activity::React;
    r.until = until;
}
