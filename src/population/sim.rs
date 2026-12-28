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

/// A steady number 0..1 of a person for a purpose (and day): the same each time it is asked for.
pub fn quirk(id: u32, salt: u64) -> f32 {
    Rng::new(Rng::mix(id as u64 ^ 0x51ab_c0de, salt)).f()
}

/// How fast this person walks now, m/s: by age, size, character, tiredness, mood, the weather and whether they
/// hurry. Adults average about 1.35 (children and the old are slower), and spread as people measured on real
/// pavements do (roughly 0.15 either way).
pub fn walk_speed(r: &Resident, hurry: bool) -> f32 {
    let own = 1.0 + (quirk(r.id, 1) - 0.5) * 0.3;
    let age = if r.age < 13.0 {
        0.62 + r.age * 0.024
    } else if r.age < 60.0 {
        1.0
    } else {
        (1.0 - (r.age - 60.0) * 0.011).max(0.6)
    };
    if hurry {
        // running
        return (3.6 * own * if r.age < 13.0 { 0.75 } else if r.age > 60.0 { age * age * 0.75 } else { 1.0 }).max(1.3);
    }
    let sex = if r.female { 0.97 } else { 1.03 };
    let mind = 0.96 + r.personality.conscientiousness * 0.08 - (0.5 - r.needs.energy).max(0.0) * 0.25 - (-0.3 - r.mood.valence).max(0.0) * 0.15 + r.mood.fear * 0.25;
    WALK_MS * own * age * sex * mind * (1.0 + 0.12 * rain())
}

/// Hours it takes to walk or drive `m` metres.
fn travel_hours(r: &Resident, m: f32, by_car: bool) -> f32 {
    m / if by_car { DRIVE_MS } else { walk_speed(r, false) } / 3600.0
}

/// Lunch at work: when (None: they work through, or the shift has no midday). A city's offices go in turns, so its
/// pavements are full from before noon until past one.
pub fn lunch(r: &Resident) -> Option<f32> {
    let [s, e] = r.shift;
    (s < 10.5 && e > 14.0 && s < e).then(|| 11.5 + quirk(r.id, 2) * 1.5)
}

/// Is it lunch to take away today, rather than at a table?
fn takes_away(r: &Resident, day: i64) -> bool {
    quirk(r.id, day as u64 + 700) < 0.55
}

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
        "retired" | "unemployed" | "homemaker" | "visitor" | "toddler" => false,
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

/// An evening in town, to eat, drink and walk about: from and until when (hours of `day`, past 24 after midnight). One
/// grown-up in six on a working day, one in four on Fridays and Saturdays; the outgoing rather than the
/// shy, the young rather than the old.
pub fn evening_out(r: &Resident, day: i64) -> Option<[f32; 2]> {
    let free = |d: i64| !works_today(r, d) || r.shift[0] >= 7.0 && r.shift[1] <= 19.0 && r.shift[0] < r.shift[1];
    if r.age < 18.0 || r.status != Status::Ok || r.money < 40.0 || !free(day) || works_today(r, day + 1) && r.shift[0] < 7.0 {
        return None;
    }
    let late = matches!(weekday(day), 4 | 5);
    let share = if late { 0.26 } else { 0.17 } * (0.5 + r.personality.extraversion) * if r.age > 65.0 { 0.4 } else if r.age < 35.0 { 1.3 } else { 1.0 };
    if quirk(r.id, day as u64 + 1100) >= share {
        return None;
    }
    let from = 18.2 + 2.6 * quirk(r.id, day as u64 + 1200);
    Some([from, (from + 1.8 + 2.4 * quirk(r.id, day as u64 + 1300) + if late { 0.8 } else { 0.0 }).min(25.6)])
}

/// `sleep_window` on a given day: people without work the next morning stay up later and sleep in.
pub fn sleep_window_on(r: &Resident, day: i64, hour: f32) -> [f32; 2] {
    let [bed, wake] = sleep_window(r);
    // the morning that ends this night
    let morning = if hour >= 12.0 { day + 1 } else { day };
    // nobody goes to bed from the middle of an evening out
    let up_late = |bed: f32| {
        let b = if bed < 12.0 { bed + 24.0 } else { bed };
        evening_out(r, morning - 1).map_or(bed, |e| b.max(e[1] + 0.4).rem_euclid(24.0))
    };
    if r.age < 13.0 || works_today(r, morning) || weekday(morning) < 5 || r.occupation == "retired" {
        return [up_late(bed), wake];
    }
    let up = 0.2 + r.personality.extraversion * 0.8;
    [up_late((bed + up).rem_euclid(24.0)), (wake + up * 1.8).rem_euclid(24.0)]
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
            n.energy -= if matches!(a, Activity::Work | Activity::School) { 0.045 } else { 0.033 } * dh;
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
/// (`r` is at or near `from`.)
pub(super) fn find_place(r: &Resident, places: &[Place], from: [f32; 2], what: &str, hour: f32, rng: &mut Rng, max_m: f32) -> Option<usize> {
    let k = OFFERS.iter().position(|o| *o == what)?;
    let bit = 1u16 << k;
    let later = (hour + 0.75).rem_euclid(24.0);
    let ours = |p: &Place| places.get(r.home).is_none_or(|h| h.same_time(p));
    // in a big city what is near is known, and people spread over more than the nearest three
    let known = places.get(r.at.unwrap_or(r.home)).filter(|p| d2(p.door, from) < 600.0 * 600.0).and_then(|p| p.around.as_ref());
    if let Some(a) = known {
        let mut best = [(f32::MAX, 0usize); 8];
        for i in &a.offers[k] {
            let p = &places[*i as usize];
            let d = d2(p.door, from);
            if d < max_m * max_m && d < best[7].0 && d < p.draws_from() && p.is_open(hour) && p.is_open(later) && ours(p) {
                best[7] = (d, *i as usize);
                best.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
        }
        let n = best.iter().filter(|b| b.0 < f32::MAX).count();
        return (n > 0).then(|| best[rng.below(n)].1);
    }
    // the three nearest, without sorting them all
    let mut best = [(f32::MAX, 0usize); 3];
    for (i, p) in places.iter().enumerate() {
        let d = d2(p.door, from);
        if d < max_m * max_m && d < best[2].0 && d < p.draws_from() && p.is_open(hour) && p.is_open(later) && p.offer_bits() & bit != 0 && ours(p) {
            best[2] = (d, i);
            best.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
    }
    let n = best.iter().filter(|b| b.0 < f32::MAX).count();
    (n > 0).then(|| best[rng.below(n)].1)
}

/// Where someone is now: in front of their place's door, or along their trip.
pub fn position(r: &Resident, places: &[Place], now: f64) -> [f32; 2] {
    if let Some(t) = &r.trip {
        if let Some(w) = &r.walk {
            let f = if t.arrive > t.start { ((now - t.start) / (t.arrive - t.start)).clamp(0.0, 1.0) as f32 } else { 1.0 };
            return w.at(f * w.len()).0;
        }
        return t.pos(now);
    }
    if let Some(s) = r.spot {
        return s;
    }
    places.get(r.at.unwrap_or(r.home)).map(|p| p.front()).unwrap_or([0.0, 0.0])
}

/// A decision: what to do, where, until when (absolute hours), and why (for debugging and agents).
#[derive(Debug, Clone)]
pub struct Choice {
    /// not to a place: out through the streets for the sake of it, `place` being where they live
    pub stroll: bool,
    pub activity: Activity,
    pub place: usize,
    pub until: f64,
    pub why: String,
}

/// How long before their shift this person sets off (hours): the way there and a personal margin.
fn lead_time(r: &Resident, places: &[Place], here: [f32; 2]) -> f32 {
    let Some(w) = r.workplace else { return 0.0 };
    let m = d2(here, places[w].front()).sqrt() * 1.25;
    travel_hours(r, m, r.owns_car && m > 1500.0) + 0.03 + r.personality.conscientiousness * 0.14 + quirk(r.id, 4) * 0.08
}

/// Why someone is out walking for its own sake.
const STROLL: &str = "out for a walk";

/// Out of town at work: the bus or the car has gone, and they are nowhere near.
pub fn gone_to_work(r: &Resident, places: &[Place]) -> bool {
    r.trip.is_none() && r.spot.is_none() && r.at.and_then(|p| places.get(p)).is_some_and(|p| p.way_out())
}

/// Out on a walk (home is where they belong meanwhile; see `STROLL`)?
pub fn strolling(r: &Resident) -> bool {
    r.activity == Activity::Leisure && r.at == Some(r.home) && r.spot.is_some()
}

/// How likely someone who is free to choose goes for a walk round the streets: with the dog, for the air, to see
/// who is about. Mornings, midday and evenings more than the hours between.
fn walk_chance(r: &Resident, places: &[Place], hour: f32) -> f32 {
    if r.age < 10.0 || !(6.0..21.5).contains(&hour) || r.needs.energy < 0.2 || r.status != Status::Ok {
        return 0.0;
    }
    if strolling(r) {
        // on round another corner instead of straight back
        // (in old towns on to the next errand: bread after water, a word with someone on the way)
        return if places.get(r.home).is_some_and(|h| h.before_cars()) { 0.55 } else { 0.3 };
    }
    let likes = r.likes.iter().any(|l| l == "park" || l == "sport");
    // straight from work: past the shops rather than straight home
    let after_work = if matches!(r.activity, Activity::Work) && hour > 14.5 { 0.2 } else { 0.0 };
    let c = after_work + 0.08 + 0.07 * r.personality.openness + if likes { 0.05 } else { 0.0 } + if r.occupation == "retired" { 0.05 } else { 0.0 };
    c * if (7.0..9.5).contains(&hour) || (11.5..14.0).contains(&hour) || (16.5..20.0).contains(&hour) { 1.35 } else if hour > 20.0 { 0.4 } else { 1.0 } * (1.0 - rain() * 1.2).max(0.05)
}

/// Why someone of an old town is out for a few minutes.
const CHORE: &str = "fetching water, wood or bread";

/// Before there were taps, stoves and shops with a week's food, somebody of every house was in the street all day long: to
/// the well, for wood, to the baker, over to the neighbours. How likely someone at home sets off for that next.
fn chore_chance(r: &Resident, places: &[Place], hour: f32) -> f32 {
    let old = places.get(r.home).is_some_and(|h| h.before_cars());
    if !old || !(7.0..75.0).contains(&r.age) || !(6.0..20.0).contains(&hour) || r.needs.energy < 0.2 || r.status != Status::Ok || strolling(r) {
        return 0.0;
    }
    0.6 * (1.0 - rain()).max(0.2)
}

/// Where a walk leads next: someone's front a few streets off, rather along shops, cafes and squares than past closed doors.
fn stroll_to(r: &Resident, places: &[Place], from: [f32; 2], rng: &mut Rng) -> Option<[f32; 2]> {
    let known = places.get(r.at.unwrap_or(r.home)).and_then(|p| p.around.as_ref()).filter(|a| !a.fronts.is_empty());
    let any = |rng: &mut Rng| match known {
        Some(a) => a.fronts[rng.below(a.fronts.len())] as usize,
        None => rng.below(places.len()),
    };
    let lively = |p: &Place| p.offer_bits() & (offer("shopping") | offer("park")) != 0 || p.offer_bits() & offer("cafe") != 0;
    let mut first = None;
    let mut seen = 0;
    for _ in 0..40 {
        let p = &places[any(rng)];
        if !(110.0 * 110.0..520.0 * 520.0).contains(&d2(p.front(), from)) || places.get(r.home).is_some_and(|h| !h.same_time(p)) {
            continue;
        }
        if lively(p) {
            return Some(p.front());
        }
        first = first.or(Some(p.front()));
        seen += 1;
        if seen == 4 {
            break;
        }
    }
    first
}

/// One of `OFFERS` as its bit.
fn offer(what: &str) -> u16 {
    OFFERS.iter().position(|o| *o == what).map_or(0, |k| 1 << k)
}

/// Utility-based choice of the next activity.
pub fn decide(r: &Resident, places: &[Place], homes: &super::Lookup<u32, usize>, now: f64, rng: &mut Rng) -> Choice {
    let day = (now / 24.0).floor() as i64;
    let hour = (now - day as f64 * 24.0) as f32;
    let here = position(r, places, now);
    let n = r.needs;
    let p = r.personality;
    let child = r.age < 13.0;
    let [bed, wake] = sleep_window_on(r, day, hour);
    let night = in_window(hour, [bed, wake]);
    let mut options: Vec<(f32, Activity, usize, f32, String)> = vec![];
    let home = r.home;
    // sleep
    {
        // at night: to bed until morning; in the day only the exhausted nap, for an hour or so
        // (but nobody naps with the evening still to come: that would be a quarter of the city at half past six)
        let tired = if night || hours_until(hour, bed) > 7.0 { (0.4 - n.energy).max(0.0) } else { 0.0 };
        let s = if night { 6.0 } else { 0.0 } + tired * 10.0;
        let how_long = if night { hours_until(hour, wake).max(0.5) } else { 1.0 + (0.4 - n.energy).max(0.0) * 3.0 };
        options.push((s, Activity::Sleep, home, how_long, if night { "bedtime".into() } else { "exhausted, a nap".into() }));
    }
    // work or school
    if let Some(w) = r.workplace {
        let [s, e] = r.shift;
        let lead = lead_time(r, places, here);
        let soon = hours_until(hour, s) < lead.max(0.6) || in_window(hour, [s, e]);
        if works_today(r, if hour < e && s > e { day - 1 } else { day }) && soon {
            // nobody downs tools on the dot: most leave within ten minutes, some stay on
            let late = quirk(r.id, day as u64 + 100).powi(3) * if r.occupation == "student" { 0.3 } else { 0.8 } + quirk(r.id, day as u64 + 900) * 0.12;
            let mut left = hours_until(hour, e).max(0.25) + late;
            let act = if r.occupation == "student" { Activity::School } else { Activity::Work };
            let mut on_break = false;
            if let Some(l) = lunch(r) {
                if hour < l && l - hour < left {
                    left = l - hour;
                } else if hour - l < 0.3 && hour >= l && r.activity == act {
                    // out for lunch, or a sandwich where they work
                    on_break = true;
                    let out = r.occupation != "student" && r.money > 40.0 && quirk(r.id, day as u64 + 300) < 0.88;
                    // (not next door every day: from the place they like some streets off)
                    let (turn, off) = (quirk(r.id, day as u64 + 500) * std::f32::consts::TAU, 180.0 + 320.0 * quirk(r.id, day as u64 + 600));
                    let around = [here[0] + turn.cos() * off, here[1] + turn.sin() * off];
                    let place = if out { find_place(r, places, around, "eat", hour, rng, 500.0).or_else(|| find_place(r, places, here, "eat", hour, rng, 700.0)) } else { None };
                    options.push((9.5, Activity::Eat, place.unwrap_or(w), if place.is_some() && takes_away(r, day) { 0.1 } else { 0.45 + quirk(r.id, 3) * 0.3 }, "lunch".into()));
                } else if (0.0..1.1).contains(&(hour - l)) && (strolling(r) || r.activity == Activity::Shopping && r.trip.is_none()) {
                    // on round another corner, or past one more shop, while the hour lasts
                    if rng.chance(0.55 * (1.0 - rain() * 1.2).max(0.05)) {
                        options.push((9.4, Activity::Leisure, w, 0.1, STROLL.into()));
                    }
                } else if (0.0..1.2).contains(&(hour - l)) && r.activity == Activity::Eat && r.at.is_some_and(|a| a != w && !places[a].outdoor()) {
                    // something to buy before going back in
                    if r.money > 30.0 && rng.chance(0.25) && let Some(shop) = find_place(r, places, here, "shopping", hour, rng, 450.0) {
                        options.push((9.42, Activity::Shopping, shop, rng.range(0.08, 0.25), "errands at lunch".into()));
                    }
                    // lunch in hand: to a square nearby if there is one
                    if takes_away(r, day) && rng.chance(0.85 * (1.0 - rain() * 1.4).max(0.0)) && let Some(sq) = find_place(r, places, here, "park", hour, rng, 380.0) {
                        options.push((9.45, Activity::Eat, sq, rng.range(0.2, 0.4), "lunch in the open".into()));
                    }
                    // a turn round the block before going back in, above all with lunch in hand
                    if rng.chance(if takes_away(r, day) { 0.9 } else { 0.6 } * (1.0 - rain() * 1.2).max(0.05)) {
                        options.push((9.4, Activity::Leisure, w, 0.1, STROLL.into()));
                    }
                }
            }
            options.push((if on_break { 0.0 } else { 7.0 } + p.conscientiousness * 2.0 - (1.0 - n.energy) * 2.0, act, w, left, format!("shift {:.0}-{:.0}", s, e)));
        }
    }
    // an evening in town: dinner, a bar, a walk between them
    let evening = [(day, hour), (day - 1, hour + 24.0)].into_iter().find_map(|(d, h)| evening_out(r, d).filter(|e| h >= e[0] && h < e[1] - 0.15).map(|e| e[1] - h));
    if let Some(left) = evening {
        let out = matches!(r.activity, Activity::Eat | Activity::Socialise | Activity::Leisure) && (r.at != Some(home) || r.spot.is_some());
        if out && rng.chance(0.35 * (1.0 - rain() * 1.2).max(0.05)) {
            options.push((5.1, Activity::Leisure, home, 0.1, STROLL.into()));
        }
        let bar = r.activity == Activity::Eat || hour < 6.0 || hour > 20.0 && rng.chance(0.6);
        let order = if bar { ["bar", "eat", "culture"] } else { ["eat", "bar", "culture"] };
        let to = order.iter().find_map(|w| find_place(r, places, here, w, hour, rng, 1200.0).filter(|p| Some(*p) != r.at).map(|p| (*w, p)));
        if let Some((w, pl)) = to {
            options.push((5.0, if w == "eat" { Activity::Eat } else { Activity::Socialise }, pl, rng.range(0.6, 1.5).min(left), "an evening out".into()));
        } else {
            options.push((5.0, Activity::Leisure, home, 0.1, STROLL.into()));
        }
    }
    // eating
    {
        let meal = [(7.0, 8.5), (12.0, 13.5), (18.0, 20.0)].iter().any(|(a, b)| hour >= *a && hour < *b);
        let s = n.hunger * 3.0 + if meal { 1.2 } else { 0.0 };
        let out = !child && r.money > 40.0 && rng.chance(0.15 + 0.3 * p.extraversion + 0.2 * (super::genesis::tier_factor(&r.wealth) - 1.0).max(0.0));
        let place = if out { find_place(r, places, here, "eat", hour, rng, 1500.0) } else { None };
        options.push((s, Activity::Eat, place.unwrap_or(home), 0.75, if place.is_some() { "hungry, eating out".into() } else { "hungry".into() }));
    }
    if !night && !(child && !(8.0..19.0).contains(&hour)) {
        // socialising: visit a friend or meet at a bar, cafe or park
        let friends: Vec<&Relation> = r.relations.iter().filter(|x| x.kind == "friend" && x.affinity > 0.2).collect();
        if !friends.is_empty() || p.extraversion > 0.5 {
            let s = n.social * (1.0 + 1.5 * p.extraversion) + rng.range(-0.2, 0.2);
            let want = if r.likes.iter().any(|l| l == "bar") && hour >= 17.0 { "bar" } else if r.likes.iter().any(|l| l == "cafe") && hour < 18.0 { "cafe" } else { "park" };
            let venue = find_place(r, places, here, want, hour, rng, 1200.0).or_else(|| find_place(r, places, here, "socialise", hour, rng, 1200.0));
            let place = match (venue, friends.first()) {
                (Some(v), _) if rng.chance(0.6) => Some(v),
                (_, Some(f)) => homes.get(&f.id).copied(),
                (v, None) => v,
            };
            if let Some(pl) = place {
                options.push((s, Activity::Socialise, pl, rng.range(1.0, 2.5), format!("lonely ({:.2}), meeting people at {}", n.social, places[pl].label)));
            }
        }
        if rng.chance(walk_chance(r, places, hour)) {
            options.push((1.8 + n.fun, Activity::Leisure, home, 0.1, STROLL.into()));
        }
        if rng.chance(chore_chance(r, places, hour)) {
            // (as good a reason as a meal: it is done before, after and between)
            options.push((2.6 + n.fun, Activity::Leisure, home, 0.1, CHORE.into()));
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
            if let Some(pl) = find_place(r, places, here, what, hour, rng, 1500.0) {
                options.push((n.fun * (1.3 + p.openness * 0.5) + rng.range(-0.15, 0.15), Activity::Leisure, pl, rng.range(0.75, 2.0), format!("bored, likes {like}")));
                break;
            }
        }
        // shopping: from one shop to the next in the same street, two or three of them
        if r.activity == Activity::Shopping && r.trip.is_none() && r.money > 30.0 && rng.chance(0.62) {
            let next = (0..4).filter_map(|_| find_place(r, places, here, "shopping", hour, rng, 260.0)).find(|pl| Some(*pl) != r.at);
            if let Some(pl) = next {
                options.push((2.4, Activity::Shopping, pl, rng.range(0.1, 0.35), "on to the next shop".into()));
            }
        }
        if !child && r.money > 30.0 {
            let s = 0.35 + if r.likes.iter().any(|l| l == "shopping") { 0.6 } else { 0.0 } + n.fun * 0.3 + rng.range(-0.2, 0.2);
            if let Some(pl) = find_place(r, places, here, "shopping", hour, rng, 2000.0) {
                options.push((s, Activity::Shopping, pl, rng.range(0.2, 0.9), "errands and shopping".into()));
            }
        }
        // worship on the weekly day
        if weekday(day) == 6 && (8.0..13.0).contains(&hour) && r.likes.iter().any(|l| l == "worship") {
            if let Some(pl) = find_place(r, places, here, "worship", hour, rng, 3000.0) {
                options.push((2.5, Activity::Worship, pl, 1.5, "weekly service".into()));
            }
        }
        // the odd errand at a civic building
        if !child && weekday(day) < 5 && rng.chance(0.04) {
            if let Some(pl) = find_place(r, places, here, "errand", hour, rng, 3000.0) {
                options.push((1.0, Activity::Errand, pl, 0.75, "an errand".into()));
            }
        }
    }
    // home is the fallback (in old towns by day never for long: the next thing to fetch or to do waits)
    let stay = if chore_chance(r, places, hour) > 0.0 { rng.range(0.15, 0.5) } else { rng.range(0.5, 1.5) };
    options.push((0.6 + if hour >= 20.0 { 0.6 } else { 0.0 } + if child { 0.5 } else { 0.0 } + r.mood.fear * 6.0, Activity::Home, home, stay, "at home".into()));
    // rain makes the open air less tempting
    let wet = rain();
    if wet > 0.05 {
        for o in options.iter_mut() {
            if matches!(o.1, Activity::Leisure | Activity::Socialise) && places[o.2].outdoor() {
                o.0 -= wet * 2.5;
            }
        }
    }
    let mut best = options.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
    // whatever it is, it ends in time to get ready for work
    if r.workplace.is_some() && !matches!(best.1, Activity::Work | Activity::School) {
        let to_go = hours_until(hour, r.shift[0]);
        let tomorrow = if hour + to_go >= 24.0 { day + 1 } else { day };
        let leave = to_go - lead_time(r, places, here);
        if leave > 0.05 && best.3 > leave && works_today(r, tomorrow) {
            best.3 = leave;
        }
    }
    Choice { stroll: best.4 == STROLL || best.4 == CHORE, activity: best.1, place: best.2, until: now + best.3 as f64, why: best.4 }
}

/// Advance one resident to `now`. Returns true when they arrived somewhere or started a trip.
/// `embodied`: their movement is done by an entity in the world, so trips end when that entity arrives,
/// not by the clock.
pub fn step(r: &mut Resident, places: &[Place], homes: &super::Lookup<u32, usize>, now: f64, dh: f32, embodied: bool, seed: u64) -> bool {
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
        r.activity = c.activity;
        r.until = c.until;
        if c.stroll && let Some(to) = stroll_to(r, places, position(r, places, now), &mut rng) {
            walk_to(r, places, now, to, false);
            r.at = Some(r.home);
            r.until = r.trip.as_ref().map_or(now, |t| t.arrive);
            return true;
        }
        if c.stroll && Some(c.place) == r.workplace {
            // (nowhere to walk to: straight back in)
            r.activity = Activity::Work;
        }
        if r.at != Some(c.place) || r.spot.is_some() {
            let mut start = now;
            if matches!(c.activity, Activity::Work | Activity::School) && r.spot.is_none() {
                // not all at once, and not half an hour early: they set off when they need to
                let hour = now.rem_euclid(24.0) as f32;
                let to_go = hours_until(hour, r.shift[0]);
                if to_go < 6.0 {
                    start += (to_go - lead_time(r, places, position(r, places, now))).max(0.0) as f64;
                }
            } else if r.spot.is_none() {
                // coats, keys, goodbyes
                start += rng.range(0.0, 0.05) as f64;
            }
            set_off(r, places, now, start, c.place);
            changed = true;
        }
    }
    changed
}

/// Start a trip to a place at `start` (later than now: they wait where they are until then).
fn set_off(r: &mut Resident, places: &[Place], now: f64, start: f64, place: usize) {
    let from = position(r, places, now);
    let to = places[place].front();
    let dist = d2(from, to).sqrt();
    let road = |p: usize| places.get(p).is_some_and(|p| p.kind == ROAD_OUT);
    let by_car = r.owns_car && dist > 1200.0 || road(place) || r.at.is_some_and(road);
    let h = travel_hours(r, dist, by_car) as f64;
    r.trip = Some(Trip { from, to, start, arrive: start + h, by_car, hurry: false });
    r.walk = None;
    r.with = None;
    r.spot = None;
    r.at = Some(place);
    // the activity starts on arrival, so it lasts as long as planned (work and school end by the clock)
    if !matches!(r.activity, Activity::Work | Activity::School) {
        r.until += h + (start - now);
    }
    r.until = r.until.max(start + h + 0.1);
}

/// Send someone to a place for an activity until `until` (an event they go to: a match, a parade).
pub fn send_to_place(r: &mut Resident, places: &[Place], now: f64, place: usize, activity: Activity, until: f64) {
    r.activity = activity;
    r.until = until;
    if d2(position(r, places, now), places[place].front()).sqrt() > 0.5 {
        set_off(r, places, now, now, place);
        r.until = until.max(r.trip.as_ref().map_or(now, |t| t.arrive) + 0.25);
    } else {
        r.trip = None;
        r.walk = None;
        r.spot = None;
        r.at = Some(place);
    }
}

/// The trip is over: they are at its end, which is a door or a spot in the open.
pub fn finish_trip(r: &mut Resident, places: &[Place]) {
    r.walk = None;
    r.with = None;
    if let Some(t) = r.trip.take() {
        let place = places.get(r.at.unwrap_or(r.home));
        let door = place.map(|p| p.front()).unwrap_or(t.to);
        // (on a bus: gone from where its door was)
        let left = r.spot.is_none() && place.is_some_and(|p| p.way_out());
        r.spot = if d2(t.to, door) > 1.0 && !left { Some(t.to) } else { None };
    }
}

/// The steps in front of the doors have moved from `old` (the pavements are known now, or have changed): whoever is on
/// the way to a door goes to where it is now. Without this they end their way beside it and never go in.
pub fn door_moved(r: &mut Resident, old: &[[f32; 2]], places: &[Place]) {
    let Some(pi) = r.at else { return };
    let (Some(was), Some(p)) = (old.get(pi), places.get(pi)) else { return };
    if let Some(t) = r.trip.as_mut().filter(|t| d2(t.to, *was) < 0.04) {
        t.to = p.front();
        r.walk = None;
    }
}

/// Does this resident stand near the door of the place they are at, though what they do goes on inside? (`stand`: they
/// have something to do out here.)
pub fn left_outside(r: &Resident, places: &[Place], stand: bool) -> bool {
    !stand && r.trip.is_none() && r.activity != Activity::React && !strolling(r) && r.at.and_then(|p| places.get(p)).is_some_and(|p| r.spot.is_some_and(|s| d2(s, p.front()) < 15.0 * 15.0))
}

/// Send someone off on foot to a spot in the open (fleeing, going to watch or help) until `until`.
pub fn go_to_spot(r: &mut Resident, places: &[Place], now: f64, to: [f32; 2], hurry: bool, until: f64) {
    walk_to(r, places, now, to, hurry);
    r.activity = Activity::React;
    r.until = until;
}

/// Send someone on foot to a spot in the open, without changing what they are doing.
pub fn walk_to(r: &mut Resident, places: &[Place], now: f64, to: [f32; 2], hurry: bool) {
    let from = position(r, places, now);
    let dist = d2(from, to).sqrt();
    let h = (dist / walk_speed(r, hurry) / 3600.0) as f64;
    r.trip = if dist > 0.5 { Some(Trip { from, to, start: now, arrive: now + h, by_car: false, hurry }) } else { None };
    r.walk = None;
    r.with = None;
    r.spot = Some(to);
}
