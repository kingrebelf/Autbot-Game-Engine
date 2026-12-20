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
    };
    p.open = default_open(&p);
    p
}

fn town() -> Vec<Place> {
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

#[test]
fn populate_fills_homes_and_jobs_deterministically() {
    let places = town();
    let a = populate(&places, &GenOptions { seed: 3, max: 0, first_id: 1 });
    let b = populate(&places, &GenOptions { seed: 3, max: 0, first_id: 1 });
    assert_eq!(a.len(), b.len());
    assert!(a.iter().zip(&b).all(|(x, y)| x.name == y.name && x.home == y.home && x.workplace == y.workplace));
    let c = populate(&places, &GenOptions { seed: 4, max: 0, first_id: 1 });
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
    assert_eq!(populate(&places, &GenOptions { seed: 3, max: 25, first_id: 1 }).len(), 25);
}

fn run_day(places: &[Place], people: &mut [Resident], from: f64, hours: f64, step_h: f64) -> Vec<HashMap<Activity, usize>> {
    let homes: HashMap<u32, usize> = people.iter().map(|r| (r.id, r.home)).collect();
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
    let mut people = populate(&places, &GenOptions { seed: 5, max: 0, first_id: 1 });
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
    let mut people = populate(&places, &GenOptions { seed: 5, max: 40, first_id: 1 });
    let homes: HashMap<u32, usize> = people.iter().map(|r| (r.id, r.home)).collect();
    let r = people.iter_mut().find(|r| r.occupation == "office worker").expect("an office worker");
    // just before their shift on a Monday
    let start = r.shift[0] as f64 - 0.5;
    r.until = start;
    r.needs = Needs { energy: 1.0, hunger: 0.0, social: 0.0, fun: 0.0 };
    step(r, &places, &homes, start, 0.0, false, 1);
    assert_eq!(r.activity, Activity::Work, "{:?}", r.activity);
    let t = r.trip.clone().expect("walks to work");
    let dist = d2(t.from, t.to).sqrt();
    assert!(((t.arrive - t.start) * 3600.0 - (dist / if t.by_car { DRIVE_MS } else { WALK_MS }) as f64).abs() < 1.0);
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
    let people = populate(&places, &GenOptions { seed: 2, max: 0, first_id: 1 });
    let homes: HashMap<u32, usize> = people.iter().map(|r| (r.id, r.home)).collect();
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
    let mut r = populate(&places, &GenOptions { seed: 2, max: 1, first_id: 1 }).remove(0);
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
    let people = populate(&places, &GenOptions { seed: 2, max: 30, first_id: 1 });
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
    let people = populate(&places, &GenOptions { seed: 8, max: 0, first_id: 1 });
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
        let mut r = populate(&town(), &GenOptions { seed: 2, max: 1, first_id: 1 }).remove(0);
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
    fn fleeing_people_run_then_go_home_from_where_they_stopped() {
        use super::super::sim::*;
        let places = town();
        let mut r = populate(&places, &GenOptions { seed: 4, max: 1, first_id: 1 }).remove(0);
        let homes = std::collections::HashMap::from([(r.id, r.home)]);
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
        let mut people = populate(&places, &GenOptions { seed: 3, max: 0, first_id: 1 });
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
        let mut people = populate(&places, &GenOptions { seed: 3, max: 0, first_id: 1 });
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
