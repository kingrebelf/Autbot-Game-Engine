use super::genesis::*;
use super::model::*;
use super::sim::*;
use super::*;
use std::collections::HashMap;

fn place(i: usize, kind: &str, category: &str, door: [f32; 2], households: u32, jobs: u32) -> Place {
    let mut p = Place {
        plan: "town".into(),
        building: i,
        kind: kind.into(),
        category: category.into(),
        label: format!("{kind} {i}"),
        district: if door[0] < 0.0 { "west".into() } else { "east".into() },
        region: "north_america".into(),
        tier: "middle".into(),
        door,
        floor_y: 0.0,
        households,
        occupants: households * 3,
        jobs,
        open: [0.0, 0.0],
        ..Default::default()
    };
    p.open = default_open(&p);
    p
}

pub(super) fn town() -> Vec<Place> {
    let mut v = vec![];
    for i in 0..60 {
        let x = (i % 10) as f32 * 30.0 - 150.0;
        let z = (i / 10) as f32 * 30.0;
        v.push(place(i, "house", "residential", [x, z], 1 + (i % 3) as u32, 0));
    }
    let n = v.len();
    v.push(place(n, "office_tower", "commercial", [200.0, 0.0], 0, 60));
    v.push(place(n + 1, "shop", "commercial", [100.0, 50.0], 0, 8));
    v.push(place(n + 2, "tavern", "leisure", [120.0, 80.0], 0, 6));
    v.push(place(n + 3, "school", "civic", [0.0, 300.0], 0, 10));
    v.push(place(n + 4, "city_park", "leisure", [-50.0, 200.0], 0, 2));
    v.push(place(n + 5, "hospital", "civic", [400.0, 400.0], 0, 30));
    v.push(place(n + 6, "church", "religious", [300.0, 100.0], 0, 2));
    v.push(place(n + 7, "cafe", "commercial", [60.0, 20.0], 0, 4));
    v
}

/// The first `n` people of the test town.
pub fn some_people(n: usize) -> Vec<Resident> {
    populate(&town(), &GenOptions { seed: 6, max: n, first_id: 1, incomers: 0 })
}

#[test]
fn populate_fills_homes_and_jobs_deterministically() {
    let places = town();
    let a = populate(&places, &GenOptions { seed: 3, max: 0, first_id: 1, incomers: 0 });
    let b = populate(&places, &GenOptions { seed: 3, max: 0, first_id: 1, incomers: 0 });
    assert_eq!(a.len(), b.len());
    assert!(a.iter().zip(&b).all(|(x, y)| x.name == y.name && x.home == y.home && x.workplace == y.workplace));
    let c = populate(&places, &GenOptions { seed: 4, max: 0, first_id: 1, incomers: 0 });
    assert!(a.iter().zip(&c).any(|(x, y)| x.name != y.name));
    // every home has people, and nobody lives in a workplace
    for (i, p) in places.iter().enumerate() {
        let n = a.iter().filter(|r| r.home == i).count();
        if p.households > 0 {
            assert!(n >= p.households as usize, "home {i} has {n} people for {} households", p.households);
        } else {
            assert_eq!(n, 0, "{} has residents", p.kind);
        }
    }
    // jobs are filled up to capacity and match the building
    let jobs: u32 = places.iter().map(|p| p.jobs).sum();
    let employed: Vec<&Resident> = a.iter().filter(|r| r.workplace.is_some() && r.occupation != "student").collect();
    assert!(!employed.is_empty() && employed.len() <= jobs as usize);
    for r in &employed {
        let w = &places[r.workplace.unwrap()];
        assert!(w.jobs > 0);
        assert!(jobs_for(&w.kind, &w.category).iter().any(|(o, _)| *o == r.occupation), "{} at a {}", r.occupation, w.kind);
        assert!(r.age >= 18.0 && r.age <= 67.0);
    }
    assert!(a.iter().any(|r| r.occupation == "nurse" || r.occupation == "doctor"), "the hospital has staff");
    // students go to school, ids are unique, families know each other
    assert!(a.iter().filter(|r| r.occupation == "student").all(|r| r.workplace == Some(places.len() - 5)));
    let ids: std::collections::HashSet<u32> = a.iter().map(|r| r.id).collect();
    assert_eq!(ids.len(), a.len());
    let couple = a.iter().find(|r| r.relations.iter().any(|x| x.kind == "partner")).expect("some partners");
    let other = a.iter().find(|r| r.id == couple.relations.iter().find(|x| x.kind == "partner").unwrap().id).unwrap();
    assert_eq!(couple.home, other.home);
    assert!(a.iter().any(|r| r.relations.iter().any(|x| x.kind == "friend")));
    assert!(a.iter().all(|r| r.relations.iter().all(|x| ids.contains(&x.id))));
    // the cap holds
    assert_eq!(populate(&places, &GenOptions { seed: 3, max: 25, first_id: 1, incomers: 0 }).len(), 25);
}

fn run_day(places: &[Place], people: &mut [Resident], from: f64, hours: f64, step_h: f64) -> Vec<HashMap<Activity, usize>> {
    let homes: Lookup<u32, usize> = people.iter().map(|r| (r.id, r.home)).collect();
    let mut log = vec![];
    let mut t = from;
    while t < from + hours {
        t += step_h;
        for r in people.iter_mut() {
            step(r, places, &homes, t, step_h as f32, false, 9);
        }
        let mut m: HashMap<Activity, usize> = HashMap::new();
        for r in people.iter() {
            *m.entry(r.activity).or_default() += 1;
        }
        log.push(m);
    }
    log
}

#[test]
fn people_keep_a_believable_day() {
    let places = town();
    let mut people = populate(&places, &GenOptions { seed: 5, max: 0, first_id: 1, incomers: 0 });
    // Monday 0:00 (day 0), every 15 minutes for two days
    for r in people.iter_mut() {
        r.until = 0.0;
    }
    let log = run_day(&places, &mut people, 0.0, 48.0, 0.25);
    let at = |h: f64, a: Activity| log[((24.0 + h) / 0.25) as usize - 1].get(&a).copied().unwrap_or(0);
    let n = people.len();
    // most sleep at 3 am; at 10:30 on a weekday many work or are at school and few sleep
    assert!(at(3.0, Activity::Sleep) as f32 > n as f32 * 0.6, "3am sleepers {} of {n}", at(3.0, Activity::Sleep));
    let busy = at(10.5, Activity::Work) + at(10.5, Activity::School);
    assert!(busy as f32 > n as f32 * 0.3, "10:30 workers {busy} of {n}");
    assert!((at(10.5, Activity::Sleep) as f32) < n as f32 * 0.25, "10:30 sleepers {}", at(10.5, Activity::Sleep));
    // in the evening some go out (socialise, leisure, eat out, shop)
    let out: usize = (0..16).map(|k| 17.0 + k as f64 * 0.25).map(|h| at(h, Activity::Socialise) + at(h, Activity::Leisure) + at(h, Activity::Shopping)).max().unwrap();
    assert!(out > 0, "nobody went out in the evening");
    // needs stay in range, people eat, and workers earned money
    assert!(people.iter().all(|r| (0.0..=1.0).contains(&r.needs.hunger) && (0.0..=1.0).contains(&r.needs.energy)));
    assert!(people.iter().filter(|r| r.age > 12.0).all(|r| r.needs.hunger < 0.95), "someone starved");
    let nurse_or_worker = people.iter().find(|r| r.occupation == "office worker").unwrap();
    assert!(nurse_or_worker.money > 0.0);
}

#[test]
fn trips_take_time_and_end_at_the_door() {
    let places = town();
    let mut people = populate(&places, &GenOptions { seed: 5, max: 40, first_id: 1, incomers: 0 });
    let homes: Lookup<u32, usize> = people.iter().map(|r| (r.id, r.home)).collect();
    let r = people.iter_mut().find(|r| r.occupation == "office worker").expect("an office worker");
    // just before their shift on a Monday
    let start = r.shift[0] as f64 - 0.5;
    r.until = start;
    r.needs = Needs { energy: 1.0, hunger: 0.0, social: 0.0, fun: 0.0 };
    step(r, &places, &homes, start, 0.0, false, 1);
    assert_eq!(r.activity, Activity::Work, "{:?}", r.activity);
    let t = r.trip.clone().expect("walks to work");
    let dist = d2(t.from, t.to).sqrt();
    assert!(((t.arrive - t.start) * 3600.0 - (dist / if t.by_car { DRIVE_MS } else { walk_speed(r, false) }) as f64).abs() < 1.0);
    let mid = t.pos((t.start + t.arrive) / 2.0);
    assert!((d2(mid, t.from).sqrt() - dist / 2.0).abs() < 1.0);
    step(r, &places, &homes, t.arrive + 0.01, 0.0, false, 1);
    assert!(r.trip.is_none());
    assert_eq!(position(r, &places, t.arrive + 0.01), places[r.workplace.unwrap()].door);
    // an embodied walker's trip only ends when its entity arrives
    let mut q = people.iter().find(|r| r.occupation == "office worker").unwrap().clone();
    q.trip = Some(Trip { from: [0.0, 0.0], to: [100.0, 0.0], start: 0.0, arrive: 0.01, by_car: false, hurry: false });
    q.until = 100.0;
    step(&mut q, &places, &homes, 1.0, 0.0, true, 1);
    assert!(q.trip.is_some());
}

#[test]
fn utility_choice_follows_needs() {
    let places = town();
    let people = populate(&places, &GenOptions { seed: 2, max: 0, first_id: 1, incomers: 0 });
    let homes: Lookup<u32, usize> = people.iter().map(|r| (r.id, r.home)).collect();
    let mut r = people.iter().find(|r| r.occupation == "retired" || r.occupation == "unemployed").expect("someone free").clone();
    let mut rng = Rng::new(1);
    // starving at lunchtime on a Saturday: eat
    r.needs = Needs { energy: 0.9, hunger: 0.95, social: 0.1, fun: 0.1 };
    assert_eq!(decide(&r, &places, &homes, 5.0 * 24.0 + 12.5, &mut rng).activity, Activity::Eat);
    // exhausted at 2 am: sleep at home
    r.needs = Needs { energy: 0.1, hunger: 0.1, social: 0.2, fun: 0.2 };
    let c = decide(&r, &places, &homes, 5.0 * 24.0 + 2.0, &mut rng);
    assert_eq!(c.activity, Activity::Sleep);
    assert_eq!(c.place, r.home);
    // lonely, rested and fed in the afternoon: out with people (or doing what they like)
    r.needs = Needs { energy: 1.0, hunger: 0.0, social: 1.0, fun: 0.9 };
    r.personality.extraversion = 0.9;
    let c = decide(&r, &places, &homes, 5.0 * 24.0 + 15.0, &mut rng);
    assert!(matches!(c.activity, Activity::Socialise | Activity::Leisure), "{c:?}");
    assert_ne!(c.place, r.home);
}

#[test]
fn moods_and_memories_change_and_fade() {
    let places = town();
    let mut r = populate(&places, &GenOptions { seed: 2, max: 1, first_id: 1, incomers: 0 }).remove(0);
    r.memory.push(Memory { day: 0, hour: 1.0, what: "saw a fight".into(), who: "player".into(), at: [0.0, 0.0], strength: 1.0, feeling: -0.8 });
    r.mood.fear = 0.9;
    r.activity = Activity::Home;
    live(&mut r, 2.0, &places);
    assert!(r.mood.fear < 0.2, "fear fades within hours: {}", r.mood.fear);
    assert_eq!(r.memory.len(), 1);
    live(&mut r, 24.0 * 30.0, &places);
    assert!(r.memory.is_empty(), "forgotten after a month");
    // hunger and loneliness make people unhappy
    r.needs = Needs { energy: 0.1, hunger: 1.0, social: 1.0, fun: 1.0 };
    r.mood.valence = 0.5;
    live(&mut r, 3.0, &places);
    assert!(r.mood.valence < 0.2, "{}", r.mood.valence);
}

#[test]
fn removing_a_plan_keeps_the_others_consistent() {
    let mut st = PopState::default();
    let a = town();
    let mut b = town();
    for p in b.iter_mut() {
        p.plan = "other".into();
        p.door[0] += 5000.0;
    }
    add_population(&mut st, a, 1, 0, 0.0);
    let n1 = st.residents.len();
    add_population(&mut st, b, 2, 0, 0.0);
    assert!(st.residents.len() > n1);
    let plans: std::collections::BTreeSet<String> = ["town".to_string()].into_iter().collect();
    remove_plans(&mut st, &plans);
    assert!(st.places.iter().all(|p| p.plan == "other"));
    assert!(!st.residents.is_empty());
    for r in &st.residents {
        assert_eq!(st.places[r.home].plan, "other");
        assert!(r.workplace.is_none_or(|w| w < st.places.len()));
        assert!(r.relations.iter().all(|x| st.residents.iter().any(|o| o.id == x.id)));
    }
    // re-populating the same plan replaces, ids stay unique
    let again = st.places.clone();
    add_population(&mut st, again, 3, 0, 0.0);
    let ids: std::collections::HashSet<u32> = st.residents.iter().map(|r| r.id).collect();
    assert_eq!(ids.len(), st.residents.len());
    assert!(st.places.len() == town().len());
}

#[test]
fn residents_survive_a_save_round_trip() {
    let places = town();
    let people = populate(&places, &GenOptions { seed: 2, max: 30, first_id: 1, incomers: 0 });
    let j = serde_json::to_value(&people).unwrap();
    let back: Vec<Resident> = serde_json::from_value(j).unwrap();
    assert_eq!(back.len(), people.len());
    assert_eq!(back[3].name, people[3].name);
    assert_eq!(back[3].relations, people[3].relations);
    let pj = serde_json::to_value(&places).unwrap();
    let pb: Vec<Place> = serde_json::from_value(pj).unwrap();
    assert_eq!(pb, places);
}

#[test]
fn sleep_windows_fit_shifts() {
    let places = town();
    let people = populate(&places, &GenOptions { seed: 8, max: 0, first_id: 1, incomers: 0 });
    for r in &people {
        let [bed, wake] = sleep_window(r);
        if r.shift != [0.0, 0.0] && r.occupation != "student" {
            // never asleep in the middle of the shift
            let [s, e] = r.shift;
            let mid = if s < e { (s + e) / 2.0 } else { ((s + e + 24.0) / 2.0) % 24.0 };
            assert!(!in_window(mid, [bed, wake]), "{} {:?} sleeps {bed}-{wake}", r.occupation, r.shift);
        }
    }
}

mod mind_tests {
    use super::super::genesis::*;
    use super::super::mind::*;
    use super::super::model::*;
    use super::town;

    fn someone() -> Resident {
        let mut r = populate(&town(), &GenOptions { seed: 2, max: 1, first_id: 1, incomers: 0 }).remove(0);
        r.age = 35.0;
        r
    }

    fn st(kind: &str, at: [f32; 2], by: &str) -> Stimulus {
        Stimulus { kind: kind.into(), at, time: 0.0, intensity: 0.9, radius: meaning(kind).3, by: by.into() }
    }

    #[test]
    fn people_see_ahead_and_hear_all_round() {
        let s = st("argument", [0.0, -20.0], "");
        // facing north (towards it) sees it; facing south only hears it (argument heard to 25 m)
        let ahead = perceive([0.0, 0.0], Some(0.0), false, false, &s);
        let behind = perceive([0.0, 0.0], Some(std::f32::consts::PI), false, false, &s);
        assert!(ahead > behind && behind > 0.0, "{ahead} {behind}");
        // too far to see or hear a quiet thing; a gunshot carries
        assert_eq!(perceive([0.0, 200.0], None, false, false, &s), 0.0);
        assert!(perceive([0.0, 200.0], None, true, false, &st("gunshot", [0.0, -20.0], "")) > 0.0, "heard through walls");
        // walls muffle
        let g = st("gunshot", [0.0, -20.0], "");
        assert!(perceive([0.0, 0.0], None, true, false, &g) < perceive([0.0, 0.0], None, false, false, &g));
    }

    #[test]
    fn the_behaviour_tree_fits_the_person() {
        let mut timid = someone();
        timid.personality = Personality { openness: 0.5, conscientiousness: 0.5, extraversion: 0.2, agreeableness: 0.5, neuroticism: 0.95 };
        let mut rng = Rng::new(1);
        assert_eq!(choose(&timid, &st("gunshot", [0.0, 0.0], ""), 0.9, &mut rng).0, Reaction::Flee);
        // a calm, caring person goes to help at an accident (most of the time)
        let mut kind = someone();
        kind.personality = Personality { openness: 0.5, conscientiousness: 0.9, extraversion: 0.5, agreeableness: 0.95, neuroticism: 0.05 };
        kind.mood.fear = 0.0;
        let helps = (0..40).filter(|i| choose(&kind, &st("accident", [0.0, 0.0], ""), 0.6, &mut Rng::new(*i)).0 == Reaction::Help).count();
        assert!(helps > 15, "{helps}/40 helped");
        // music draws people who like company, and nobody flees from it
        let enjoy = (0..40).map(|i| choose(&kind, &st("music", [0.0, 0.0], ""), 0.6, &mut Rng::new(i)).0).collect::<Vec<_>>();
        assert!(enjoy.contains(&Reaction::Enjoy) && !enjoy.contains(&Reaction::Flee));
        // serious things get reported by the conscientious
        let reports = (0..40).filter(|i| choose(&kind, &st("gunshot", [0.0, 0.0], ""), 0.9, &mut Rng::new(*i)).1).count();
        assert!(reports > 15, "{reports}");
    }

    #[test]
    fn what_the_player_does_shapes_their_reputation_and_spreads() {
        let mut a = someone();
        a.personality.agreeableness = 0.2;
        assert!(feel(&mut a, &st("fight", [0.0, 0.0], "player"), 0.8, 0, 12.0));
        assert!(a.opinion_of_player < -0.2 && a.mood.fear > 0.0 && a.mood.anger > 0.0);
        assert_eq!(a.memory.len(), 1);
        assert_eq!(a.memory[0].who, "player");
        // the same event seen again is one memory, not two
        feel(&mut a, &st("fight", [0.0, 0.0], "player"), 0.9, 0, 12.05);
        assert_eq!(a.memory.len(), 1);
        // a gift makes them like the player more
        let mut c = someone();
        feel(&mut c, &st("gift", [0.0, 0.0], "player"), 1.0, 0, 12.0);
        assert!(c.opinion_of_player > 0.3);
        // gossip: a friend who heard about the fight thinks less of the player
        let mut b = someone();
        b.id = 99;
        b.relations.push(Relation { id: a.id, kind: "friend".into(), affinity: 0.8 });
        let before = b.opinion_of_player;
        for _ in 0..8 {
            gossip(&a, &mut b, 0.5);
        }
        assert!(b.opinion_of_player < before - 0.05, "{} -> {}", before, b.opinion_of_player);
        // strangers don't pass it on
        let mut d = someone();
        d.id = 100;
        gossip(&a, &mut d, 1.0);
        assert_eq!(d.opinion_of_player, 0.0);
    }

    #[test]
    fn flee_and_watch_spots() {
        let p = away([0.0, 0.0], [10.0, 0.0], 50.0);
        assert!((p[0] + 50.0).abs() < 1e-3 && p[1].abs() < 1e-3);
        let w = short_of([0.0, 0.0], [30.0, 0.0], 10.0);
        assert!((w[0] - 20.0).abs() < 1e-3);
        assert_eq!(short_of([0.0, 0.0], [5.0, 0.0], 10.0), [0.0, 0.0]);
    }

    #[test]
    fn people_go_in_when_the_step_in_front_of_the_door_moves() {
        use super::super::sim::*;
        let mut places = town();
        let mut r = populate(&places, &GenOptions { seed: 4, max: 1, first_id: 1, incomers: 0 }).remove(0);
        let n = (0..places.len()).find(|p| *p != r.home).unwrap();
        r.trip = None;
        r.spot = None;
        r.at = Some(r.home);
        send_to_place(&mut r, &places, 10.0, n, Activity::Eat, 11.0);
        assert!(r.trip.is_some());
        let old: Vec<[f32; 2]> = places.iter().map(|p| p.front()).collect();
        places[n].front = Some([old[n][0] + 3.0, old[n][1]]);
        let mut late = r.clone();
        door_moved(&mut r, &old, &places);
        finish_trip(&mut r, &places);
        assert!(r.spot.is_none() && !left_outside(&r, &places, false), "inside");
        // who has got there all the same without a way in is noticed, unless they have something to do out there
        finish_trip(&mut late, &places);
        assert!(late.spot.is_some() && left_outside(&late, &places, false) && !left_outside(&late, &places, true));
        late.activity = Activity::React;
        assert!(!left_outside(&late, &places, false), "watching something");
    }

    /// Whoever got on a bus is gone when the way to its door ends; who walked to a place to wait at stands there.
    #[test]
    fn who_gets_on_a_bus_is_gone() {
        use super::super::sim::*;
        let mut places = town();
        let n = places.len();
        places.push(Place { kind: BUS_OUT.into(), door: [50.0, 50.0], front: Some([50.0, 50.0]), ..places[0].clone() });
        let mut r = someone();
        (r.at, r.activity) = (Some(n), Activity::Work);
        walk_to(&mut r, &places, 10.0, [52.0, 50.0], false);
        finish_trip(&mut r, &places);
        assert!(r.spot.is_some() && !gone_to_work(&r, &places), "waits");
        walk_to(&mut r, &places, 10.1, [54.0, 47.0], false);
        r.spot = None;
        finish_trip(&mut r, &places);
        assert!(gone_to_work(&r, &places), "on the bus: {:?}", r.spot);
    }

    #[test]
    fn fleeing_people_run_then_go_home_from_where_they_stopped() {
        use super::super::sim::*;
        let places = town();
        let mut r = populate(&places, &GenOptions { seed: 4, max: 1, first_id: 1, incomers: 0 }).remove(0);
        let homes = super::Lookup::from_iter([(r.id, r.home)]);
        r.trip = None;
        r.spot = None;
        r.at = Some(r.home);
        let start = position(&r, &places, 10.0);
        let to = away(start, [start[0] + 5.0, start[1]], 80.0);
        go_to_spot(&mut r, &places, 10.0, to, true, 10.3);
        let t = r.trip.clone().unwrap();
        assert!(t.hurry && (t.arrive - t.start) * 3600.0 < 80.0 / WALK_MS as f64);
        step(&mut r, &places, &homes, t.arrive + 0.001, 0.0, false, 1);
        assert_eq!(position(&r, &places, t.arrive + 0.001), to, "stands where they ran to");
        r.mood.fear = 0.9;
        step(&mut r, &places, &homes, 10.31, 0.0, false, 1);
        let back = r.trip.clone().expect("walks off again");
        assert_eq!(back.from, to, "from the spot, not teleported to a door");
        assert_eq!(r.activity, Activity::Home, "scared people go home");
    }
}

mod event_tests {
    use super::super::events::*;
    use super::super::genesis::*;
    use super::super::model::*;
    use super::town;

    #[test]
    fn the_director_makes_events_that_fit_the_hour() {
        let mut places = town();
        let n = places.len();
        places.push(super::place(n, "sports_ground", "leisure", [-200.0, 300.0], 0, 2));
        places.push(super::place(n + 1, "construction_site", "industrial", [500.0, 0.0], 0, 20));
        let mut people = populate(&places, &GenOptions { seed: 3, max: 0, first_id: 1, incomers: 0 });
        for r in people.iter_mut().take(40) {
            r.activity = Activity::Socialise;
            r.at = Some(n - 6); // the tavern
            r.trip = None;
            r.mood.anger = 0.8;
        }
        let mut id = 0;
        let mut kinds = std::collections::BTreeSet::new();
        // a week, hour by hour, at a high rate
        for h in 0..(24 * 7) {
            let ctx = Ctx { places: &places, residents: &people, now: h as f64 + 0.2, rain: if h == 30 { 0.9 } else { 0.0 }, seed: 5, rate: 3.0, active: &[] };
            for ev in roll(&ctx, &mut id) {
                let hour = (h % 24) as f32;
                match ev.kind.as_str() {
                    "performance" => assert!((16.0..21.0).contains(&hour)),
                    "match" => assert!(h / 24 >= 5, "matches at weekends"),
                    "construction" => assert!(h / 24 < 5 && hour == 7.0),
                    "argument" => assert_eq!(ev.people.len(), 2),
                    _ => {}
                }
                assert!(ev.end > ev.start);
                kinds.insert(ev.kind);
            }
        }
        for k in ["argument", "performance", "match", "closure", "construction", "weather"] {
            assert!(kinds.contains(k), "no {k} in a week: {kinds:?}");
        }
        // the same seed and hour give the same events
        let ctx = Ctx { places: &places, residents: &people, now: 18.2, rain: 0.0, seed: 5, rate: 3.0, active: &[] };
        let (mut a, mut b) = (0, 0);
        assert_eq!(roll(&ctx, &mut a), roll(&ctx, &mut b));
        assert!(holiday(13) && !holiday(14));
    }

    #[test]
    fn emergencies_bring_the_right_people() {
        let places = town();
        let mut people = populate(&places, &GenOptions { seed: 3, max: 0, first_id: 1, incomers: 0 });
        let hospital = places.iter().position(|p| p.kind == "hospital").unwrap();
        for r in people.iter_mut() {
            if r.workplace == Some(hospital) {
                r.activity = Activity::Work;
                r.at = Some(hospital);
                r.trip = None;
            }
        }
        let picks = dispatch(&places, &people, "accident", [0.0, 0.0], 2);
        assert!(!picks.is_empty());
        assert!(picks.iter().all(|(i, _)| matches!(people[*i].occupation.as_str(), "nurse" | "police officer" | "firefighter")));
        assert!(picks.len() <= 6);
        // off-duty staff are not sent; nobody answers a concert
        for r in people.iter_mut() {
            r.activity = Activity::Home;
        }
        assert!(dispatch(&places, &people, "accident", [0.0, 0.0], 2).is_empty());
        assert!(responders_for("music").is_empty());
    }
}

mod week {
    use super::super::genesis::*;
    use super::super::model::*;
    use super::super::sim::*;
    use super::super::*;
    use super::town;

    /// Five weekdays and a weekend against what time-use surveys find.
    #[test]
    fn a_week_looks_like_real_time_use() {
        let mut st = PopState::default();
        add_population(&mut st, town(), 11, 0, 0.0);
        let n = st.residents.len();
        // (a walk across this town takes two or three minutes: coarser steps would never see anyone on the way)
        let step = 0.02;
        // (hour of the week, share asleep, at work or school, away from home, on the way)
        let mut log: Vec<[f32; 5]> = vec![];
        let mut last_out: Vec<f64> = vec![0.0; n];
        let mut slept = vec![0.0f32; n];
        for k in 1..=(9 * 1200) {
            let now = k as f64 * step;
            st.live_on(now, [0.0, 0.0], n, 1.0 / 3600.0);
            if now < 48.0 {
                continue; // settling in
            }
            let mut s = [((now - 48.0) % 168.0) as f32, 0.0, 0.0, 0.0, 0.0];
            for (i, r) in st.residents.iter().enumerate() {
                let moving = r.trip.as_ref().is_some_and(|t| t.start <= now);
                if r.activity == Activity::Sleep && !moving {
                    s[1] += 1.0;
                    slept[i] += step as f32;
                }
                s[2] += matches!(r.activity, Activity::Work | Activity::School) as i32 as f32;
                let away = moving || r.at != Some(r.home);
                s[3] += away as i32 as f32;
                s[4] += moving as i32 as f32;
                if away {
                    last_out[i] = now;
                }
                assert!(r.trip.as_ref().is_none_or(|t| t.arrive - now < 3.0), "{} is on a trip that never ends: {:?}", r.name, r.trip);
                assert!(r.until < now + 26.0, "{} plans {} hours of {:?}", r.name, r.until - now, r.activity);
                let q = &r.needs;
                assert!([q.energy, q.hunger, q.social, q.fun].iter().all(|x| (0.0..=1.0).contains(x)));
            }
            for x in s[1..].iter_mut() {
                *x /= n as f32;
            }
            log.push(s);
        }
        // the log starts on a Wednesday: hours into it for a weekday-counted-from-Monday
        let at = |day: usize, h: f32, col: usize| -> f32 {
            let t = ((day + 7 - 2) % 7) as f32 * 24.0 + h;
            log.iter().min_by(|a, b| (a[0] - t).abs().total_cmp(&(b[0] - t).abs())).unwrap()[col]
        };
        for day in 0..5 {
            let [z3, z7, z11, z22, z2359] = [3.0, 7.0, 11.0, 22.0, 23.9].map(|h| at(day, h, 1));
            assert!(z3 > 0.85, "day {day}: {z3} asleep at 3");
            assert!((0.05..0.75).contains(&z7), "day {day}: {z7} asleep at 7");
            assert!(z11 < 0.12, "day {day}: {z11} asleep at 11");
            assert!((0.05..0.75).contains(&z22), "day {day}: {z22} asleep at 22");
            assert!(z2359 > 0.5, "day {day}: {z2359} asleep at midnight");
            let work = at(day, 10.5, 2);
            assert!((0.3..0.8).contains(&work), "day {day}: {work} at work at 10:30");
            assert!(at(day, 21.0, 2) < 0.2 && at(day, 3.0, 2) < 0.1);
            let out = at(day, 18.5, 3);
            assert!((0.04..0.7).contains(&out), "day {day}: {out} away from home at 18:30");
            // some leave the office at noon
            assert!(at(day, 10.5, 2) > at(day, 12.6, 2) + 0.02, "nobody has lunch on day {day}");
        }
        // Saturday: a lie-in, hardly anyone at work, more people out in the afternoon than on a Tuesday morning at home
        assert!(at(5, 8.5, 1) > at(1, 8.5, 1) + 0.05, "Saturday {} Tuesday {}", at(5, 8.5, 1), at(1, 8.5, 1));
        assert!(at(5, 10.5, 2) < at(1, 10.5, 2) * 0.6);
        // and someone is up late in town on the night to Saturday
        assert!(at(4, 23.5, 3) > 0.01, "nobody out on Friday night");
        // the street always has someone on it by day, never everyone
        for h in [8.2, 12.5, 15.2, 17.5] {
            let m = at(1, h, 4);
            assert!((0.002..0.35).contains(&m), "{m} on the move at {h}");
        }
        // nobody is stuck indoors for good, nobody is worn out by the week, everybody sleeps
        let now = 216.0;
        let shut_in = st.residents.iter().zip(&last_out).filter(|(r, l)| r.age > 5.0 && now - **l > 96.0).count();
        assert!((shut_in as f32) < n as f32 * 0.1, "{shut_in} of {n} have not been out for four days");
        for (r, s) in st.residents.iter().zip(&slept) {
            let per_night = s / 7.0;
            assert!((4.5..13.0).contains(&per_night), "{} ({}, {}) sleeps {per_night} h a night", r.name, r.age, r.occupation);
        }
        let mean = |f: &dyn Fn(&Resident) -> f32| st.residents.iter().map(f).sum::<f32>() / n as f32;
        let (e, h, s, f) = (mean(&|r| r.needs.energy), mean(&|r| r.needs.hunger), mean(&|r| r.needs.social), mean(&|r| r.needs.fun));
        assert!(e > 0.45 && h < 0.6 && s < 0.85 && f < 0.85, "energy {e} hunger {h} social {s} fun {f}");
    }

    /// Moving the clock (the time slider) finds people in the middle of their day: some on their way, all along the
    /// ways, out for a walk past houses that are nobody's errand, and no more tired for it however often it is done.
    #[test]
    fn a_jump_of_the_clock_lands_in_the_middle_of_life() {
        let mut st = PopState::default();
        add_population(&mut st, town(), 11, 0, 0.0);
        let n = st.residents.len();
        let mut walks = 0;
        for k in 0..12 {
            let now = 48.0 + [10.5, 17.5, 12.8][k % 3];
            st.rewind(now);
            st.live_on(now, [0.0, 0.0], n, 1.0 / 3600.0);
            let going: Vec<f64> = st.residents.iter().filter_map(|r| r.trip.as_ref()).filter(|t| t.start <= now).map(|t| (now - t.start) / (t.arrive - t.start)).collect();
            assert!(going.len() * 100 > n, "{} of {n} on the way at {now}", going.len());
            assert!(going.iter().any(|f| *f > 0.1 && *f < 0.6) && going.iter().any(|f| *f > 0.5), "{going:?}");
            walks += st.residents.iter().filter(|r| sim::strolling(r)).count();
        }
        assert!(walks > n / 10, "{walks} walks");
        let naps = st.residents.iter().filter(|r| r.activity == Activity::Sleep).count();
        assert!(naps * 6 < n, "{naps} of {n} asleep by day");
    }

    /// A town with too few jobs: most of the rest work elsewhere, by bus from the nearest stop or by car, are gone by
    /// day and back in the evening. Before cars they work the fields.
    #[test]
    fn those_without_a_job_in_town_work_elsewhere() {
        let extra = |kind: &str, door: [f32; 2]| Place { plan: "town".into(), building: usize::MAX - 1, kind: kind.into(), category: "away".into(), door, ..Default::default() };
        let mut places: Vec<Place> = town().into_iter().filter(|p| p.kind != "office_tower").collect();
        let town_only = populate(&places, &GenOptions { seed: 11, max: 0, first_id: 1, incomers: 0 });
        let idle = |v: &[Resident]| v.iter().filter(|r| r.occupation == "unemployed").count();
        let adults = town_only.iter().filter(|r| (18.0..67.0).contains(&r.age)).count();
        assert!(idle(&town_only) * 2 > adults, "the test town has work after all");
        places.push(extra(BUS_OUT, [0.0, 60.0]));
        places.push(extra(ROAD_OUT, [900.0, 0.0]));
        let mut st = PopState::default();
        add_population(&mut st, places.clone(), 11, 0, 0.0);
        assert!(idle(&st.residents) * 8 < adults, "{} of {adults} without work", idle(&st.residents));
        let going = |st: &PopState, kind: &str| st.residents.iter().filter(|r| r.workplace.is_some_and(|w| st.places[w].kind == kind)).count();
        assert!(going(&st, BUS_OUT) > 10 && going(&st, ROAD_OUT) > 10);
        let n = st.residents.len();
        let (mut waited, mut drove, mut walked) = (0, 0, 0);
        for k in 1..=3600 {
            // two days to settle, then Wednesday
            let now = k as f64 * 0.02;
            st.live_on(now, [0.0, 0.0], n, 1.0 / 3600.0);
            if now < 48.0 {
                continue;
            }
            let hour = (now % 24.0) as f32;
            for r in st.residents.iter().filter(|r| r.workplace.is_some_and(|w| st.places[w].way_out())) {
                if let Some(t) = &r.trip {
                    let out = st.places[r.at.unwrap()].kind.as_str();
                    drove += (out == ROAD_OUT && t.by_car) as usize;
                    walked += (out == BUS_OUT && !t.by_car) as usize;
                    assert!(out != ROAD_OUT || t.by_car, "{} walks to the next town", r.name);
                }
                waited += (r.trip.is_none() && r.at.is_some_and(|p| st.places[p].kind == BUS_OUT) && street::shows(r, &st.places[r.at.unwrap()], hour, 0.0).is_some()) as usize;
            }
            let gone = st.residents.iter().filter(|r| sim::gone_to_work(r, &st.places)).count();
            if (hour - 11.0).abs() < 0.011 {
                assert!(gone * 3 > going(&st, BUS_OUT) + going(&st, ROAD_OUT), "{gone} away at 11");
            }
            if (hour - 3.0).abs() < 0.011 {
                assert!(gone * 6 < n, "{gone} of {n} away at 3 in the night");
            }
        }
        assert!(waited > 10 && drove > 10 && walked > 10, "{waited} {drove} {walked}");
        // the same town in 1250
        let mut old = places;
        old.retain(|p| !p.way_out());
        old.push(Place { centre: [500.0, 0.0], size: [80.0, 80.0], ..extra(FARMLAND, [500.0, -40.0]) });
        old.iter_mut().for_each(|p| p.year = Some(1250));
        let folk = populate(&old, &GenOptions { seed: 11, max: 0, first_id: 1, incomers: 0 });
        assert!(folk.iter().all(|r| !r.owns_car) && idle(&folk) * 8 < adults);
        let phones = |places: &[Place]| folk.iter().filter(|r| street::shows(&Resident { activity: Activity::Eat, ..(*r).clone() }, &places[r.home], 12.0, 0.0) == Some(street::Stance::Phone)).count();
        let mut today = old.clone();
        today.iter_mut().for_each(|p| (p.year, p.kind) = (None, "restaurant".into()));
        old.iter_mut().for_each(|p| p.kind = "restaurant".into());
        assert!(phones(&today) > 0 && phones(&old) == 0, "nobody phones in 1250");
        assert!(folk.iter().filter(|r| r.occupation == "farmhand").count() > 10 && folk.iter().any(|r| r.occupation == "weaver"));
    }

    #[test]
    fn an_office_does_not_empty_all_at_once() {
        let mut st = PopState::default();
        add_population(&mut st, town(), 11, 0, 0.0);
        let office = st.places.iter().position(|p| p.kind == "office_tower").unwrap();
        let mut left: Vec<f64> = vec![];
        let mut arrive: Vec<f64> = vec![];
        let mut was: Vec<bool> = vec![false; st.residents.len()];
        let n = st.residents.len();
        for k in 1..(24 * 240) {
            let now = k as f64 / 240.0;
            st.live_on(now, [0.0, 0.0], n, 1.0 / 3600.0);
            for (i, r) in st.residents.iter().enumerate() {
                let there = r.activity == Activity::Work && r.workplace == Some(office) && r.trip.is_none();
                if there != was[i] {
                    if there { arrive.push(now) } else if now > 15.0 { left.push(now) }
                    was[i] = there;
                }
            }
        }
        assert!(left.len() >= 15, "{}", left.len());
        let peak = |l: &[f64], w: f64| l.iter().map(|t| l.iter().filter(|u| **u >= *t && **u < *t + w).count()).max().unwrap();
        // no more than a third within any two minutes, and it takes a good while
        assert!(peak(&left, 2.0 / 60.0) * 3 <= left.len() + 2, "{} of {} left within two minutes", peak(&left, 2.0 / 60.0), left.len());
        assert!(left.last().unwrap() - left[0] > 0.2);
        let morning: Vec<f64> = arrive.iter().copied().filter(|t| *t < 9.5).collect();
        assert!(peak(&morning, 2.0 / 60.0) * 3 <= morning.len() + 2, "{} of {} came within two minutes", peak(&morning, 2.0 / 60.0), morning.len());
        // nearly all in time (8:30), few very early
        assert!(morning.iter().filter(|t| **t < 8.6).count() * 10 >= morning.len() * 8 && morning.iter().filter(|t| **t < 8.0).count() * 5 <= morning.len());
    }

    #[test]
    fn people_walk_at_their_own_pace() {
        let mut folk = populate(&town(), &GenOptions { seed: 3, max: 0, first_id: 1, incomers: 0 });
        for r in folk.iter_mut() {
            r.needs.energy = 0.9;
        }
        let of = |f: &dyn Fn(&Resident) -> bool| {
            let v: Vec<f32> = folk.iter().filter(|r| f(r)).map(|r| walk_speed(r, false)).collect();
            let m = v.iter().sum::<f32>() / v.len() as f32;
            (m, (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt())
        };
        let (adult, spread) = of(&|r| (20.0..60.0).contains(&r.age));
        let (old, _) = of(&|r| r.age > 72.0);
        let (small, _) = of(&|r| r.age < 8.0);
        assert!((1.2..1.5).contains(&adult) && (0.06..0.25).contains(&spread), "{adult} +- {spread}");
        assert!(old < adult * 0.9 && small < adult * 0.9, "{old} {small}");
        assert!(folk.iter().all(|r| walk_speed(r, true) > walk_speed(r, false)));
    }

    #[test]
    fn families_go_out_together() {
        let mut st = PopState::default();
        add_population(&mut st, town(), 11, 0, 0.0);
        let n = st.residents.len();
        let (mut with, mut small_alone) = (0, 0);
        for k in 1..=(240 * 7) {
            let now = k as f64 / 10.0;
            st.live_on(now, [0.0, 0.0], n, 1.0 / 3600.0);
            for r in &st.residents {
                if let (Some(l), Some(t)) = (r.with, &r.trip) {
                    let l = &st.residents[st.cache.index[&l]];
                    if let Some(lt) = &l.trip {
                        if lt.to == t.to {
                            with += 1;
                            assert!((lt.start - t.start).abs() < 1e-6 && lt.from == t.from);
                        }
                    }
                }
                small_alone += (r.age < 7.0 && r.with.is_none() && !st.leaders.contains(&r.id) && r.trip.as_ref().is_some_and(|t| t.start <= now && t.to == st.places[r.at.unwrap()].front() && r.at != Some(r.home)) && r.activity != Activity::School) as i32;
            }
        }
        assert!(with > 50, "{with} company steps in a week");
        println!("small children out alone: {small_alone} resident steps");
    }

    /// Cost of daily life for 3,000 people (run with --ignored --nocapture).
    #[test]
    #[ignore]
    fn life_cost() {
        let mut places = vec![];
        for k in 0..12 {
            for mut p in town() {
                p.door[0] += k as f32 * 900.0;
                p.building += k * 1000;
                places.push(p);
            }
        }
        let mut st = PopState::default();
        add_population(&mut st, places, 5, 3000, 0.0);
        let n = st.residents.len();
        st.live_on(8.0, [0.0, 0.0], n, 1.0 / 3600.0);
        // sixty frames a second for a minute at one game minute a second
        let t = std::time::Instant::now();
        let (frames, mut worst) = (3600, 0.0f64);
        for f in 0..frames {
            let t1 = std::time::Instant::now();
            st.live_on(8.0 + f as f64 / 3600.0, [0.0, 0.0], n / 15, 1.0 / 60.0);
            worst = worst.max(t1.elapsed().as_secs_f64() * 1000.0);
        }
        println!("{n} residents, {} places: {:.4} ms a frame, worst {worst:.3} ms", st.places.len(), t.elapsed().as_secs_f64() * 1000.0 / frames as f64);
    }
}

/// A big downtown: `n` blocks of flats and as many offices and cafes, a station.
fn metropolis(n: usize) -> Vec<Place> {
    let mut v = vec![];
    for i in 0..n {
        let (x, z) = ((i % 40) as f32 * 45.0, (i / 40) as f32 * 45.0);
        v.push(place(v.len(), "apartment_block", "residential", [x, z], 8, 0));
        v.push(place(v.len(), "office_block", "commercial", [x + 12.0, z], 0, 40));
        if i % 4 == 0 {
            v.push(place(v.len(), "cafe", "commercial", [x + 25.0, z], 0, 4));
        }
        if i % 25 == 0 {
            v.push(place(v.len(), "city_park", "leisure", [x + 30.0, z + 20.0], 0, 1));
        }
    }
    v.push(place(v.len(), "metro_station", "transport", [400.0, 200.0], 0, 10));
    work_outside(&mut v);
    v
}

#[test]
fn people_come_in_from_elsewhere_to_empty_desks() {
    let places = metropolis(700);
    let people = populate(&places, &GenOptions { seed: 3, max: 0, first_id: 1, incomers: 3000 });
    let theirs: Vec<&Resident> = people.iter().filter(|r| places[r.home].way_out()).collect();
    // (a few offices are too far from the only station)
    assert!(theirs.len() > 2400, "{}", theirs.len());
    // nearly all of them to work here, by day, some to look round; nobody comes as a child on their own
    let workers = theirs.iter().filter(|r| r.workplace.is_some_and(|w| !places[w].way_out())).count();
    assert!(workers * 10 > theirs.len() * 7, "{workers} of {}", theirs.len());
    assert!(theirs.iter().all(|r| r.age >= 16.0));
    let mut ids: Vec<u32> = people.iter().map(|r| r.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), people.len());
}

/// After a jump of the clock everyone in a big city is caught up with, and at noon the streets near the player are full.
#[test]
fn a_big_city_catches_up_with_the_clock() {
    let places = metropolis(1200);
    let mut st = PopState::default();
    let start = 24.0 * 3.0 + 3.0;
    add_people(&mut st, places, None, 5, 0, 4000, start);
    let me = [600.0, 400.0];
    st.move_in(start, me);
    let noon = start + 9.5;
    st.put_in_line(me);
    while !st.behind.is_empty() {
        st.catch_up(noon, 1.0 / 3600.0);
    }
    assert!(st.last.iter().all(|t| (*t - noon).abs() < 1e-6));
    st.live_on(noon + 0.001, me, st.residents.len(), 1.0 / 3600.0);
    let near = st.reach.near.iter().filter(|i| bodies::outside(&st.residents[**i as usize], noon)).count();
    let at_work = st.residents.iter().filter(|r| r.activity == Activity::Work).count();
    println!("{} people, {near} out near the player, {at_work} at work", st.residents.len());
    assert!(near > 200, "{near}");
    assert!(at_work * 5 > st.residents.len(), "{at_work}");
    // who is near is known without looking at everyone
    assert!(st.reach.near.len() < st.residents.len());
    assert!(st.reach.near.iter().all(|i| st.reach.is_near[*i as usize]));
}

/// The people of a big city are not written into a save; what the player did to them is, and it finds them again.
#[test]
fn the_same_places_and_seed_make_the_same_people() {
    let places = metropolis(300);
    let make = || populate(&places, &GenOptions { seed: 7, max: 0, first_id: 1, incomers: 500 });
    let (a, b) = (make(), make());
    assert_eq!(a.len(), b.len());
    assert!(a.iter().zip(&b).all(|(x, y)| x.id == y.id && x.name == y.name && x.home == y.home && x.workplace == y.workplace && x.shift == y.shift));
}

/// Towns move in one after the other: the look-up tables grow with them and are the same as if made at once.
#[test]
fn towns_joining_keep_the_lookups_right() {
    let named = |plan: &str| {
        let mut l = town();
        l.iter_mut().for_each(|p| p.plan = plan.into());
        l
    };
    let mut st = super::PopState::default();
    for (k, plan) in ["a", "b", "c"].iter().enumerate() {
        let (n, places) = super::add_population(&mut st, named(plan), 3 + k as u64, 500, 8.0);
        assert!(n > 0 && places == town().len());
        st.recache();
    }
    let right = |st: &super::PopState| {
        assert_eq!(st.cache.index.len(), st.residents.len());
        for (i, r) in st.residents.iter().enumerate() {
            assert_eq!(st.cache.index[&r.id], i);
            assert_eq!(st.cache.homes[&r.id], r.home);
            assert!(st.cache.households[&r.household].contains(&i));
        }
        assert_eq!(st.cache.households.values().map(|l| l.len()).sum::<usize>(), st.residents.len());
    };
    right(&st);
    // one of them goes: everybody after them moves up
    super::remove_plans(&mut st, &std::collections::BTreeSet::from(["a".to_string()]));
    st.recache();
    right(&st);
    assert!(st.residents.iter().all(|r| st.places[r.home].plan != "a"));
}

/// Setting the clock back by a minute, as a second picture of the same hour does, must not empty the streets.
#[test]
fn a_clock_put_back_a_little_leaves_people_where_they_are() {
    let minute = 1.0 / 60.0;
    // a minute passes and is taken back, over and over
    let (mut last, mut ahead) = (Some(13.0), 0.0);
    for _ in 0..20 {
        for world in [13.0 + minute, 13.0] {
            let (now, a, jumped) = super::follow_clock(last, ahead, world);
            assert!(!jumped && now >= last.unwrap() && (now - world - a).abs() < 1e-9 && a <= super::AHEAD, "{now} {a}");
            (last, ahead) = (Some(now), a);
        }
    }
    assert!(ahead > 0.2, "they ran on: {ahead}");
    // time that passes brings them back to the world's
    for k in 0..600 {
        let (now, a, jumped) = super::follow_clock(last, ahead, 13.0 + k as f64 * minute);
        assert!(!jumped && now >= last.unwrap());
        (last, ahead) = (Some(now), a);
    }
    assert_eq!(ahead, 0.0);
    // another part of the day is a jump, either way
    assert_eq!(super::follow_clock(Some(13.0), 0.2, 8.0), (8.0, 0.0, true));
    assert_eq!(super::follow_clock(Some(13.0), 0.2, 17.5), (17.5, 0.0, true));
}

/// A hand held out needs somebody or something to hold it out to.
#[test]
fn nobody_gestures_at_nothing() {
    use super::street::Stance;
    let out = ["yes", "interact", "consume", "idle_talk", "sit_talk", "idle_no"];
    for stance in [Stance::Stand, Stance::FoldArms, Stance::Phone, Stance::Talk, Stance::Sit, Stance::Eat, Stance::Window, Stance::Queue, Stance::Lean, Stance::Work, Stance::Watch] {
        for id in 0..200 {
            for k in 0..20 {
                let clip = stance.clips(id, k as f64 * 9.0, false, false)[0];
                assert!(!out.contains(&clip), "{stance:?} alone: {clip}");
            }
        }
    }
}

/// A shower keeps people in for a few minutes after it, not when the clock has moved on by hours.
#[test]
fn rain_of_hours_ago_keeps_nobody_in() {
    assert!(after_rain(1.0, 5.0, 0.0) > 0.8);
    assert!(after_rain(1.0, 3.0 * 3600.0, 0.0) < 0.01);
    assert!(after_rain(0.0, 3.0 * 3600.0, 0.7) == 0.7);
}

/// In a town from before there were cars somebody of each house is always on the way to the well or the baker.
#[test]
fn old_towns_fetch_their_water() {
    let out = |year: Option<i32>| {
        let mut places = town();
        places.iter_mut().for_each(|p| p.year = year);
        let mut went = 0;
        for mut r in some_people(600).into_iter().filter(|r| r.age >= 18.0 && r.age < 70.0).take(200) {
            (r.workplace, r.at, r.activity) = (None, Some(r.home), Activity::Home);
            (r.needs.hunger, r.needs.energy) = (0.2, 0.8);
            let c = decide(&r, &places, &Default::default(), 24.0 + 10.0, &mut Rng::new(r.id as u64 + 7));
            went += c.stroll as u32;
        }
        went
    };
    let (old, new) = (out(Some(1400)), out(None));
    println!("of 200 at home at 10:00 {old} set off on foot in 1400, {new} today");
    assert!((60..130).contains(&old) && new < 45, "{old} of 200 in 1400, {new} today");
}

/// Whoever is shopping looks into the next shop as well, and some go home after one.
#[test]
fn shoppers_go_from_shop_to_shop() {
    let mut places = town();
    let first = places.len();
    for k in 0..3 {
        places.push(place(first + k, "shop", "commercial", [600.0 + 45.0 * k as f32, 600.0], 0, 4));
    }
    let mut went = 0;
    for mut r in some_people(400).into_iter().filter(|r| r.age >= 18.0).take(100) {
        (r.workplace, r.at, r.activity, r.money) = (None, Some(first), Activity::Shopping, 500.0);
        let mut rng = Rng::new(r.id as u64 + 7);
        let c = decide(&r, &places, &Default::default(), 24.0 + 11.0, &mut rng);
        went += (c.activity == Activity::Shopping && c.place > first) as u32;
    }
    assert!((30..90).contains(&went), "{went} of 100 went on to another shop");
}

/// After lunch out, many take a turn round the block, and then they go back to work rather than home.
#[test]
fn lunch_leads_round_the_block_and_back_to_work() {
    let mut places = town();
    let cafe = places.len();
    places.push(place(cafe, "cafe", "commercial", [600.0, 600.0], 0, 4));
    let shops = places.len();
    for k in 0..3 {
        places.push(place(shops + k, "shop", "commercial", [800.0 + 45.0 * k as f32, 600.0], 0, 4));
    }
    let work = places.iter().position(|p| p.kind == "office_tower").unwrap();
    let (mut walks, mut n) = (0, 0);
    for mut r in some_people(400).into_iter().filter(|r| r.age >= 18.0 && r.age < 65.0).take(100) {
        (r.workplace, r.shift, r.occupation, r.money) = (Some(work), [9.0, 17.0], "office worker".into(), 500.0);
        (r.at, r.activity, r.needs.energy, r.weekend_work) = (Some(cafe), Activity::Eat, 0.8, false);
        let Some(l) = super::sim::lunch(&r) else { continue };
        let now = 24.0 + l as f64 + 0.5;
        (r.until, r.trip, r.spot) = (now, None, None);
        n += 1;
        // round one corner or two, or into a shop, and to work again before the afternoon has gone
        let (mut t, mut walked) = (now, false);
        while r.activity != Activity::Work {
            step(&mut r, &places, &Default::default(), t, 0.0, false, 5);
            let known = matches!(r.activity, Activity::Leisure | Activity::Shopping | Activity::Work);
            assert!(known, "{:?} after lunch", r.activity);
            walked |= r.activity == Activity::Leisure;
            t += 1.0 / 60.0;
            assert!(t < 24.0 + l as f64 + 1.8, "still out {:.1} h after lunch began", t - 24.0 - l as f64);
        }
        assert_eq!(r.at, Some(work));
        walks += walked as i32;
    }
    assert!(n > 80 && walks * 10 > n * 4 && walks * 10 < n * 9, "{walks} of {n} went for a walk after lunch");
}

/// A plan's squares are places in the open whose way in is on the street side.
#[test]
fn squares_are_places_entered_from_the_street() {
    for k in ["plaza", "green", "forum", "market_square", "pocket_plaza", "pocket_park"] {
        let p = Place { kind: super::square_kind(k), ..Default::default() };
        assert!(p.outdoor() && !p.offers().is_empty(), "{k}");
    }
    // a small one draws from the doors round it, a big one from the blocks round it
    let far = |w: f32| Place { kind: "plaza".into(), category: "away".into(), size: [w, w], ..Default::default() }.draws_from().sqrt();
    assert!((70.0..95.0).contains(&far(16.0)) && (150.0..200.0).contains(&far(70.0)));
    assert_eq!(Place { kind: "city_park".into(), category: "leisure".into(), size: [9.0, 9.0], ..Default::default() }.draws_from(), f32::MAX);
    // a street along x = 30
    let street = |p: [f32; 2]| super::to_line(p, [30.0, -100.0], [30.0, 100.0]);
    let (centre, size, angle, door) = super::square_from([0.0, 0.0], [40.0, 20.0], 0.0, street);
    let p = Place { centre, size, angle, door, ..Default::default() };
    assert!((door[0] - 19.0).abs() < 0.01 && door[1].abs() < 0.01, "{door:?}");
    assert_eq!(size, [20.0, 40.0]);
    assert!((p.outward()[0] - 1.0).abs() < 1e-4, "{:?}", p.outward());
}

/// When the camera jumps across a city, those near its new place are known with the next frame, not one share later.
#[test]
fn a_jump_of_the_camera_finds_who_is_near_at_once() {
    let mut st = PopState::default();
    add_population(&mut st, metropolis(400), 5, 6000, 0.0);
    st.settings.near_m = 100.0;
    st.settings.far_m = 200.0;
    st.live_on(12.0, [0.0, 0.0], st.residents.len(), 1.0 / 3600.0);
    for me in [[1500.0, 300.0], [200.0, 100.0]] {
        st.live_on(12.0, me, 1, 1.0 / 3600.0);
        let want: Vec<u32> = (0..st.residents.len()).filter(|i| st.in_reach(&st.residents[*i], 12.0, me)).map(|i| i as u32).collect();
        let mut near = st.reach.near.clone();
        near.sort_unstable();
        assert!(!want.is_empty() && want.len() < st.residents.len() / 2, "{} of {}", want.len(), st.residents.len());
        assert_eq!(near, want);
    }
}

/// Someone asked what shows of them before their day was caught up is asked again afterwards.
#[test]
fn catching_up_after_a_jump_asks_everyone_again() {
    let mut st = PopState::default();
    add_population(&mut st, metropolis(40), 5, 2000, 0.0);
    st.live_on(8.0, [0.0, 0.0], st.residents.len(), 1.0 / 3600.0);
    st.move_in(12.8, [0.0, 0.0]);
    st.reach.quiet.fill(1e9);
    while !st.behind.is_empty() {
        st.catch_up(12.8, 1.0 / 3600.0);
    }
    assert!(st.reach.quiet.iter().all(|q| *q == 0.0));
}

/// Two towns of different ages side by side: nobody goes to the shops of the other.
#[test]
fn people_keep_to_towns_of_their_own_time() {
    let at = |kind: &str, category: &str, x: f32, year: Option<i32>| Place { kind: kind.into(), category: category.into(), door: [x, 0.0], households: 1, open: [6.0, 23.0], year, ..Default::default() };
    let mut places = vec![at("house", "residential", 0.0, Some(1650)), at("shop", "commercial", 60.0, None), at("shop", "commercial", 300.0, Some(1680))];
    super::model::index_around(&mut places);
    let mut r = genesis::populate(&places[..1], &genesis::GenOptions { seed: 3, max: 1, first_id: 1, incomers: 0 }).remove(0);
    let mut rng = genesis::Rng::new(5);
    let shop = |r: &Resident, rng: &mut genesis::Rng| sim::find_place(r, &places, [0.0, 0.0], "shopping", 12.0, rng, 2000.0);
    for _ in 0..20 {
        assert_eq!(shop(&r, &mut rng), Some(2));
    }
    // (someone from today)
    r.home = 1;
    assert_eq!(shop(&r, &mut rng), Some(1));
}

/// How many of a big city's people are on foot through midday: lived minute by minute, and after a jump of the clock.
#[test]
#[ignore]
fn midday_survey() {
    use rayon::prelude::*;
    let mut places = metropolis(1200);
    for i in (0..places.len()).filter(|i| places[*i].kind == "cafe").step_by(3).collect::<Vec<_>>() {
        let [x, z] = places[i].door;
        for (k, kind) in ["bar", "restaurant"].into_iter().enumerate() {
            places.push(place(places.len(), kind, "commercial", [x + 6.0, z + 12.0 * k as f32], 0, 4));
        }
    }
    work_outside(&mut places);
    let day = 24.0 * std::env::var("DAY").map_or(3.0, |d| d.parse().unwrap());
    let base = populate(&places, &GenOptions { seed: 5, max: 0, first_id: 1, incomers: 4000 });
    let homes: Lookup<u32, usize> = base.iter().map(|r| (r.id, r.home)).collect();
    let mut people = base.clone();
    for r in people.iter_mut() {
        r.until = 0.0;
    }
    let n = |l: &[Resident], t: f64| l.iter().filter(|r| bodies::outside(r, t)).count();
    let mut t = day + 3.0;
    let mut k = 0;
    while t < day + 23.9 {
        t += 1.0 / 60.0;
        k += 1;
        people.par_iter_mut().with_min_len(256).for_each(|r| {
            step(r, &places, &homes, t, 1.0 / 60.0, false, 9);
        });
        if (t > day + 11.0 && t < day + 14.6 || t > day + 16.4) && k % if t > day + 18.1 { 30 } else { 15 } == 0 {
            let mut st = PopState::default();
            add_people(&mut st, places.clone(), None, 5, 0, 4000, day + 3.0);
            st.move_in(t, [600.0, 400.0]);
            st.put_in_line([600.0, 400.0]);
            while !st.behind.is_empty() {
                st.catch_up(t, 1.0 / 3600.0);
            }
            println!("{:.2} h: {} on foot of {}, after a jump {}", t - day, n(&people, t), people.len(), n(&st.residents, t));
            if t > day + 18.1 {
                let mut m: HashMap<(Activity, bool), usize> = HashMap::new();
                people.iter().for_each(|r| *m.entry((r.activity, r.at == Some(r.home) && r.trip.is_none())).or_default() += 1);
                let mut m: Vec<_> = m.into_iter().filter(|x| x.1 > 100).collect();
                m.sort_by_key(|x| std::cmp::Reverse(x.1));
                println!("        {m:?}");
            }
        }
    }
}

/// Residents get no more bodies than the vertices for animated models allow: past that they would stand in their rest pose.
#[test]
fn a_crowd_leaves_room_for_who_else_is_animated() {
    let (budget, each) = (4_500_000, 11_000);
    let fit = |others: usize, n: usize| bodies::that_fit(400, budget, others + n * each, n * each, n);
    assert_eq!(fit(0, 0), 400);
    assert_eq!(fit(0, 400), 400);
    // five close people a game has made
    let n = fit(700_000, 400);
    assert!(n < 400 && 700_000 + n * each <= budget && 700_000 + (n + 2) * each > budget, "{n}");
    // (the same answer once they have made room)
    assert_eq!(fit(700_000, n), n);
    assert_eq!(fit(5_000_000, 10), 0);
}

/// Neighbours in robes differ in colour; who has it to themselves, and who wears clothes of today, keep their own.
#[test]
fn robes_of_neighbours_differ() {
    use bodies::apart_from;
    let old = crate::charstudio::dye(77, true, true);
    let colour = |d: u32| d >> 2 & 15;
    assert_eq!(apart_from(old, std::iter::empty()), old);
    assert_eq!(apart_from(old, [(old, 900.0f32)].into_iter()), old, "thirty metres off is no neighbour");
    let mut group = vec![(old, 4.0f32)];
    for _ in 0..15 {
        let d = apart_from(old, group.iter().copied());
        assert!(group.iter().all(|g| colour(g.0) != colour(d)) && d & !60 == old & !60, "{group:?} {d}");
        group.push((d, 4.0));
    }
    let new = crate::charstudio::dye(77, true, false);
    assert_eq!(apart_from(new, [(new, 1.0f32)].into_iter()), new);
}
