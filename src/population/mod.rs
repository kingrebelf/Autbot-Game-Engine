//! A persistent population: residents with identities, homes, jobs, relationships, personalities, needs, moods,
//! money, memories and daily routines, made from the buildings of architect plans (towns and cities).
//!
//! Everyone is simulated all the time, in four levels of detail picked by distance from the player:
//! - **full**: an entity that walks by pathfinding (nav agents), sees and reacts (`mind.rs`);
//! - **near**: an entity walking straight between doors, no pathfinding;
//! - **district**: no entity, just which building they are in or which trip they are on, decided by needs;
//! - **remote**: the same, updated in bulk every half hour of game time.
//!
//! Residents are saved with scenes and save games; entities that stand for them are not (tag `lod_transient`)
//! and are made again near the player after loading.

pub mod genesis;
pub mod events;
pub mod mind;
pub mod model;
pub mod sim;
#[cfg(test)]
mod tests;

use crate::engine::Engine;
use crate::nav::agents::{Agent, Behaviour, State, Target};
use crate::nav::profile::Profile;
use crate::scene::Entity;
use model::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PopSettings {
    pub enabled: bool,
    /// residents within this distance get the full tier (pathfinding, perception)
    pub full_m: f32,
    /// and within this one the near tier
    pub near_m: f32,
    pub max_full: usize,
    pub max_near: usize,
    /// beyond this distance from the player residents are remote (bulk updates)
    pub remote_m: f32,
    /// mesh for the entities that stand for residents: "cylinder" or a .glb character
    pub mesh: String,
    /// animation clips to play on a glTF character while walking and standing
    pub walk_clip: String,
    pub idle_clip: String,
    /// dynamic city events (arguments, performers, matches, holidays, accidents, emergency responses)
    pub events: bool,
    /// how often events happen (1 = normal)
    pub event_rate: f32,
}

impl Default for PopSettings {
    fn default() -> Self {
        PopSettings { enabled: true, full_m: 140.0, near_m: 450.0, max_full: 60, max_near: 120, remote_m: 4000.0, mesh: "cylinder".into(), walk_clip: "walk".into(), idle_clip: "idle".into(), events: true, event_rate: 1.0 }
    }
}

#[derive(Clone, Debug)]
pub struct Body {
    pub entity: u32,
    pub tier: Tier,
    /// when they first came within a few metres of where they are going (crowds at doors)
    pub close_since: Option<f64>,
}

#[derive(Default)]
pub struct PopState {
    pub settings: PopSettings,
    pub places: Vec<Place>,
    pub residents: Vec<Resident>,
    pub seed: u64,
    /// resident id -> the entity standing for them
    pub bodies: BTreeMap<u32, Body>,
    /// last game hour each resident was stepped (parallel to residents)
    last: Vec<f64>,
    /// game hour of the last tick
    clock: Option<f64>,
    acc: f32,
    pub next_id: u32,
    /// things that happened recently that people may see or hear
    pub stimuli: Vec<mind::Stimulus>,
    /// how many of `stimuli` have been handed out
    seen: usize,
    /// engine events read up to here
    event_seq: u64,
    last_player: Option<[f32; 2]>,
    mind_clock: Option<f64>,
    /// a stimulus a game raised, waiting for the next tick
    pub(crate) pending: Vec<mind::Stimulus>,
    /// what crowds did (latest first), for population_info and games
    pub reactions: std::collections::VecDeque<Value>,
    /// city events going on now, and the last ones that ended
    pub events: Vec<events::CityEvent>,
    pub event_log: std::collections::VecDeque<events::CityEvent>,
    event_hour: Option<i64>,
    event_id: u32,
}

impl PopState {
    pub fn index(&self) -> HashMap<u32, usize> {
        self.residents.iter().enumerate().map(|(i, r)| (r.id, i)).collect()
    }
    fn homes(&self) -> HashMap<u32, usize> {
        self.residents.iter().map(|r| (r.id, r.home)).collect()
    }
}

/// Absolute game hours.
pub fn now_hours(e: &Engine) -> f64 {
    e.day * 24.0 + e.settings.time_of_day as f64
}

fn player_xz(e: &Engine) -> [f32; 2] {
    let p = e.player_local();
    [p.x as f32, p.z as f32]
}

fn fnum(p: &Value, k: &str) -> Option<f32> {
    p.get(k).and_then(|v| v.as_f64()).map(|v| v as f32)
}

// ------------------------------------------------------------------ places from plans

/// Places from the architect's stored plans (one plan, a city of district plans, or all).
pub fn places_from_plans(name: Option<&str>) -> Vec<Place> {
    crate::architect::agent::stored_buildings(name)
        .into_iter()
        .map(|(plan, s)| {
            let mut p = Place {
                plan,
                building: s.id,
                kind: s.building.clone(),
                category: s.category.clone(),
                label: s.label.clone(),
                district: s.district.clone(),
                region: s.region.clone(),
                tier: s.tier.clone(),
                door: s.door,
                floor_y: s.floor_y,
                households: s.households,
                occupants: s.occupants.max(s.households),
                jobs: s.jobs,
                open: [0.0, 0.0],
            };
            p.open = default_open(&p);
            p
        })
        .collect()
}

/// Add people for these places (keeps residents of other plans).
pub fn add_population(st: &mut PopState, places: Vec<Place>, seed: u64, max: usize, now: f64) -> (usize, usize) {
    // drop the old residents and places of the same plans
    let plans: std::collections::BTreeSet<String> = places.iter().map(|p| p.plan.clone()).collect();
    remove_plans(st, &plans);
    let base = st.places.len();
    let first = st.next_id.max(st.residents.iter().map(|r| r.id).max().unwrap_or(0)) + 1;
    let mut people = genesis::populate(&places, &genesis::GenOptions { seed, max, first_id: first });
    for r in people.iter_mut() {
        r.home += base;
        r.workplace = r.workplace.map(|w| w + base);
        r.at = r.at.map(|w| w + base);
        r.until = now; // decide on the next tick
    }
    let n = people.len();
    st.next_id = first + n as u32;
    st.places.extend(places);
    st.last.extend(std::iter::repeat_n(now, n));
    st.residents.extend(people);
    st.seed = seed;
    (n, st.places.len() - base)
}

fn remove_plans(st: &mut PopState, plans: &std::collections::BTreeSet<String>) {
    if plans.is_empty() {
        return;
    }
    let keep: Vec<bool> = st.places.iter().map(|p| !plans.contains(&p.plan)).collect();
    let mut remap = vec![usize::MAX; st.places.len()];
    let mut k = 0;
    for (i, &kp) in keep.iter().enumerate() {
        if kp {
            remap[i] = k;
            k += 1;
        }
    }
    let gone: std::collections::HashSet<u32> = st.residents.iter().filter(|r| !keep[r.home]).map(|r| r.id).collect();
    let mut last = vec![];
    let mut res = vec![];
    for (r, l) in std::mem::take(&mut st.residents).into_iter().zip(std::mem::take(&mut st.last)) {
        if gone.contains(&r.id) {
            continue;
        }
        let mut r = r;
        r.home = remap[r.home];
        r.workplace = r.workplace.and_then(|w| (remap[w] != usize::MAX).then(|| remap[w]));
        r.at = Some(r.at.map(|w| remap[w]).filter(|w| *w != usize::MAX).unwrap_or(r.home));
        r.relations.retain(|x| !gone.contains(&x.id));
        res.push(r);
        last.push(l);
    }
    st.residents = res;
    st.last = last;
    let mut i = 0;
    st.places.retain(|_| {
        i += 1;
        keep[i - 1]
    });
}

// ------------------------------------------------------------------ per frame

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const TICK_S: f32 = 0.25;
/// remote residents are stepped this often (game hours)
const REMOTE_STEP_H: f64 = 0.5;

pub fn tick(e: &mut Engine, dt: f32) {
    if e.population.residents.is_empty() || !e.population.settings.enabled {
        if !e.population.bodies.is_empty() {
            despawn_all(e);
        }
        return;
    }
    // embodied walkers move every frame; the rest four times a second
    move_near(e, dt);
    e.population.acc += dt;
    if e.population.acc < TICK_S {
        return;
    }
    e.population.acc = 0.0;
    let now = now_hours(e);
    let st = &mut e.population;
    if st.last.len() != st.residents.len() {
        st.last = vec![now; st.residents.len()];
    }
    // the clock jumped (time set by hand, a long skip): put everyone where they would be
    if let Some(c) = st.clock {
        if now < c - 1e-6 || now - c > 2.0 {
            // a jump of hours: everyone has long since gone home in between
            for (r, l) in st.residents.iter_mut().zip(st.last.iter_mut()) {
                r.trip = None;
                r.spot = None;
                if !matches!(r.status, Status::Arrested | Status::Dead) {
                    r.at = Some(r.home);
                    r.activity = Activity::Home;
                }
                r.until = now;
                *l = now;
            }
        }
    }
    st.clock = Some(now);
    let me = player_xz(e);
    sync_bodies_in(e, now);
    let st = &mut e.population;
    let homes = st.homes();
    let remote2 = st.settings.remote_m * st.settings.remote_m;
    let seed = st.seed;
    let places = std::mem::take(&mut st.places);
    let mut arrivals = 0;
    for (i, r) in st.residents.iter_mut().enumerate() {
        let pos = sim::position(r, &places, now);
        let remote = genesis::d2(pos, me) > remote2;
        let since = now - st.last[i];
        if remote && since < REMOTE_STEP_H {
            continue;
        }
        let embodied = st.bodies.contains_key(&r.id);
        // long gaps are lived through in steps so that needs and plans keep up
        let mut t = st.last[i];
        while t < now {
            let h = (now - t).min(1.0);
            t += h;
            if sim::step(r, &places, &homes, t, h as f32, embodied, seed) {
                arrivals += 1;
            }
        }
        st.last[i] = now;
    }
    st.places = places;
    let _ = arrivals;
    sim::RAIN.store(e.settings.rain.max(e.rain_after).to_bits(), std::sync::atomic::Ordering::Relaxed);
    if e.population.settings.events {
        events_tick(e, now);
    }
    mind_tick(e, now);
    choose_bodies(e, now);
}

/// Start, pulse and end city events; send emergency services.
fn events_tick(e: &mut Engine, now: f64) {
    let hour_slot = now.floor() as i64;
    let mut started: Vec<events::CityEvent> = vec![];
    if e.population.event_hour != Some(hour_slot) {
        e.population.event_hour = Some(hour_slot);
        let rain = e.settings.rain.max(e.rain_after);
        let st = &mut e.population;
        let mut id = st.event_id;
        let ctx = events::Ctx { places: &st.places, residents: &st.residents, now, rain, seed: st.seed, rate: st.settings.event_rate, active: &st.events };
        started = events::roll(&ctx, &mut id);
        st.event_id = id;
    }
    for ev in started {
        start_event(e, ev, now);
    }
    // pulse what can be seen and heard, end what is over
    let st = &mut e.population;
    let mut ended = vec![];
    for ev in st.events.iter_mut() {
        if now >= ev.end {
            ended.push(ev.clone());
            continue;
        }
        if !ev.stimulus.is_empty() && now - ev.pulsed >= 0.15 {
            ev.pulsed = now;
            let r = mind::meaning(&ev.stimulus).3;
            st.pending.push(mind::Stimulus { kind: ev.stimulus.clone(), at: ev.at, time: now, intensity: ev.intensity, radius: r, by: String::new() });
        }
    }
    st.events.retain(|ev| now < ev.end);
    for ev in ended {
        if let (Some(pl), Some(open)) = (ev.place, ev.saved_open) {
            if let Some(p) = e.population.places.get_mut(pl) {
                p.open = open;
            }
        }
        e.agent.emit(e.time, "city_event_ended", json!({"id": ev.id, "kind": ev.kind, "label": ev.label}));
        e.population.event_log.push_front(ev);
        e.population.event_log.truncate(30);
    }
}

fn start_event(e: &mut Engine, mut ev: events::CityEvent, now: f64) {
    let st = &mut e.population;
    let idx = st.index();
    match ev.kind.as_str() {
        "argument" => {
            if let [a, b] = ev.people[..] {
                for (x, y) in [(a, b), (b, a)] {
                    if let Some(&i) = idx.get(&x) {
                        let r = &mut st.residents[i];
                        r.mood.anger = (r.mood.anger + 0.45).min(1.0);
                        match r.relations.iter_mut().find(|q| q.id == y) {
                            Some(q) => q.affinity = (q.affinity - 0.25).max(-1.0),
                            None => r.relations.push(Relation { id: y, kind: "rival".into(), affinity: -0.3 }),
                        }
                    }
                }
            }
        }
        "match" | "celebration" | "fireworks" => {
            // fans and revellers go, if they are free
            let pl = ev.place.unwrap_or(0);
            let places = std::mem::take(&mut st.places);
            let mut going = vec![];
            let mut rng = genesis::Rng::new(genesis::Rng::mix(st.seed, ev.id as u64));
            let cap = if ev.kind == "match" { 250 } else { 400 };
            for r in st.residents.iter_mut() {
                if going.len() >= cap {
                    break;
                }
                let free = matches!(r.activity, Activity::Home | Activity::Leisure | Activity::Socialise | Activity::Shopping) && r.status == Status::Ok && !(r.age < 12.0 && ev.kind == "fireworks");
                let keen = if ev.kind == "match" { ev.people.contains(&r.id) } else { rng.chance(0.15 + r.personality.extraversion * 0.4) };
                if free && keen && genesis::d2(places[r.home].door, ev.at) < 3000.0 * 3000.0 {
                    sim::send_to_place(r, &places, now, pl, Activity::Leisure, ev.end);
                    going.push(r.id);
                }
            }
            st.places = places;
            ev.people = going;
        }
        "closure" => {
            if let Some(p) = ev.place.and_then(|pl| st.places.get_mut(pl)) {
                ev.saved_open = Some(p.open);
                p.open = [0.0, 0.0];
            }
        }
        "weather" => {
            // people at parks and squares head for cover
            let places = std::mem::take(&mut st.places);
            for r in st.residents.iter_mut() {
                if r.trip.is_none() && r.at.is_some_and(|p| places[p].outdoor()) && matches!(r.activity, Activity::Leisure | Activity::Socialise) {
                    r.until = now;
                }
            }
            st.places = places;
        }
        "accident" | "fire" => {
            // someone always calls it in
            ev.people.extend(respond(e, &ev.kind.clone(), ev.at, now));
        }
        _ => {}
    }
    let st = &mut e.population;
    e.agent.emit(e.time, "city_event_started", json!({"id": ev.id, "kind": ev.kind, "label": ev.label, "at": ev.at, "until_hour": ev.end % 24.0, "people": ev.people.len()}));
    st.events.push(ev);
}

/// Send the nearest on-duty responders to an emergency; returns their ids.
fn respond(e: &mut Engine, kind: &str, at: [f32; 2], now: f64) -> Vec<u32> {
    let st = &mut e.population;
    // one response per place and kind at a time
    if st.events.iter().any(|x| x.kind == "emergency" && x.stimulus.is_empty() && x.label.contains(kind) && genesis::d2(x.at, at) < 60.0 * 60.0) {
        return vec![];
    }
    let picks = events::dispatch(&st.places, &st.residents, kind, at, 2);
    if picks.is_empty() {
        return vec![];
    }
    let places = std::mem::take(&mut st.places);
    let mut who = vec![];
    for (i, dist) in &picks {
        let r = &mut st.residents[*i];
        let spot = mind::short_of(sim::position(r, &places, now), at, 3.0);
        sim::go_to_spot(r, &places, now, spot, true, now + 1.0 + (*dist / 12.0 / 3600.0) as f64);
        // responders drive when it is far
        if *dist > 600.0 {
            if let Some(t) = r.trip.as_mut() {
                t.by_car = true;
                t.arrive = t.start + (*dist / 14.0 / 3600.0) as f64;
            }
        }
        who.push(json!({"id": r.id, "name": r.name, "occupation": r.occupation, "distance_m": dist.round(), "eta_min": (r.trip.as_ref().map(|t| (t.arrive - t.start) * 60.0).unwrap_or(0.0)).round()}));
    }
    st.places = places;
    st.event_id += 1;
    let ids: Vec<u32> = picks.iter().map(|(i, _)| st.residents[*i].id).collect();
    st.events.push(events::CityEvent { id: st.event_id, kind: "emergency".into(), label: format!("emergency response to {kind}"), at, place: None, start: now, end: now + 1.0, people: ids.clone(), stimulus: String::new(), intensity: 0.0, pulsed: f64::MIN, saved_open: None });
    e.agent.emit(e.time, "emergency_response", json!({"kind": kind, "at": at, "responders": who}));
    ids
}


/// Perception and reactions (see mind.rs): gather what happened, let people notice it, feel, remember,
/// react and tell their friends.
fn mind_tick(e: &mut Engine, now: f64) {
    let me = player_xz(e);
    let dt_h = e.population.mind_clock.map(|c| (now - c).clamp(0.0, 1.0) as f32).unwrap_or(0.0);
    e.population.mind_clock = Some(now);
    // 1. what the engine reported since last time
    let since = e.population.event_seq;
    e.population.event_seq = e.agent.next_seq();
    let driving = e.vehicles.driving;
    for (kind, data) in e.agent.events_from(since) {
        match kind.as_str() {
            "vehicle_damage" => {
                let energy = data.get("energy_j").and_then(|x| x.as_f64()).unwrap_or(0.0);
                let id = data.get("id").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                if energy > 15_000.0 {
                    if let Some(v) = e.vehicles.get(id) {
                        let c = v.sim.com;
                        let k = (energy / 200_000.0).clamp(0.3, 1.0) as f32;
                        e.population.pending.push(mind::Stimulus { kind: "crash".into(), at: [c.x as f32, c.z as f32], time: now, intensity: k, radius: 60.0 + 140.0 * k, by: if driving == Some(id) { "player".into() } else { String::new() } });
                    }
                }
            }
            "entity_hit" => {
                let sp = data.get("speed").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                if let Some(p) = data.get("position").and_then(|x| serde_json::from_value::<[f32; 3]>(x.clone()).ok()) {
                    if sp > 6.0 {
                        e.population.pending.push(mind::Stimulus { kind: "crash".into(), at: [p[0], p[2]], time: now, intensity: (sp / 25.0).clamp(0.15, 0.6), radius: 40.0, by: String::new() });
                    }
                }
            }
            "script_event" => {
                // emit("gunshot", "x,z") or emit("gunshot", "x,z,by_player") from scripts
                let name = data.get("name").and_then(|x| x.as_str()).unwrap_or("");
                let d = data.get("data").and_then(|x| x.as_str()).unwrap_or("");
                let parts: Vec<&str> = d.split(',').map(|x| x.trim()).collect();
                let known = mind::known(name);
                if known && parts.len() >= 2 {
                    if let (Ok(x), Ok(z)) = (parts[0].parse::<f32>(), parts[1].parse::<f32>()) {
                        let by = if parts.get(2).is_some_and(|b| b.contains("player")) { "player" } else { "" };
                        e.population.pending.push(mind::Stimulus { kind: name.into(), at: [x, z], time: now, intensity: 0.8, radius: mind::meaning(name).3, by: by.into() });
                    }
                }
            }
            _ => {}
        }
    }
    // 2. the player's own behaviour around people: reckless driving, barging into them
    let pv = e.population.last_player.map(|l| {
        let d = genesis::d2(l, me).sqrt();
        d / (TICK_S.max(1e-3))
    });
    e.population.last_player = Some(me);
    if let Some(speed) = pv {
        let near: Vec<[f32; 2]> = {
            let c = e.scripts.ctx.borrow();
            let ids: std::collections::HashSet<u32> = e.population.bodies.values().map(|b| b.entity).collect();
            c.entities.iter().filter(|x| ids.contains(&x.id)).map(|x| [x.position[0], x.position[2]]).collect()
        };
        let close = |r: f32| near.iter().any(|p| genesis::d2(*p, me) < r * r);
        if driving.is_some() && speed > 11.0 && speed < 120.0 && close(7.0) {
            e.population.pending.push(mind::Stimulus { kind: "near_miss".into(), at: me, time: now, intensity: (speed / 30.0).clamp(0.4, 1.0), radius: 15.0, by: "player".into() });
        } else if driving.is_none() && speed > 4.5 && speed < 15.0 && close(1.0) {
            e.population.pending.push(mind::Stimulus { kind: "bumped".into(), at: me, time: now, intensity: 0.4, radius: 3.0, by: "player".into() });
        }
    }
    let new: Vec<mind::Stimulus> = std::mem::take(&mut e.population.pending);
    // 3. hand each new stimulus out
    let day = e.day as i64;
    let hour = e.settings.time_of_day;
    let night = !(6.5..19.5).contains(&hour);
    let facing: HashMap<u32, f32> = {
        let c = e.scripts.ctx.borrow();
        let by_ent: HashMap<u32, u32> = e.population.bodies.iter().map(|(r, b)| (b.entity, *r)).collect();
        c.entities.iter().filter_map(|x| by_ent.get(&x.id).map(|r| (*r, (-x.rotation[0]).to_radians()))).collect()
    };
    for s in new {
        let mut tally: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut reports = vec![];
        let reach = s.radius.max(60.0);
        let seed = e.population.seed;
        let st = &mut e.population;
        let places = std::mem::take(&mut st.places);
        for r in st.residents.iter_mut() {
            if !matches!(r.status, Status::Ok | Status::Injured) {
                continue;
            }
            let pos = sim::position(r, &places, now);
            if genesis::d2(pos, s.at) > reach * reach {
                continue;
            }
            let indoors = !outside(r, &places) || r.trip.as_ref().is_some_and(|t| t.by_car);
            let k = mind::perceive(pos, facing.get(&r.id).copied(), indoors, night, &s);
            if k < 0.05 {
                continue;
            }
            *tally.entry("perceived").or_default() += 1;
            mind::feel(r, &s, k, day, hour);
            let mut rng = genesis::Rng::new(genesis::Rng::mix(genesis::Rng::mix(seed, r.id as u64), (s.time * 3600.0) as u64));
            let (reaction, report) = mind::choose(r, &s, k, &mut rng);
            if report {
                reports.push(json!({"resident": r.id, "name": r.name, "kind": s.kind, "at": s.at, "by": s.by}));
            }
            if indoors && reaction != mind::Reaction::Flee {
                continue;
            }
            match reaction {
                mind::Reaction::Flee => {
                    let to = mind::away(pos, s.at, if indoors { 0.0 } else { 70.0 + 50.0 * k });
                    if indoors {
                        // stay in and keep away from the windows
                        r.activity = Activity::Home;
                        r.until = now + 0.5;
                    } else {
                        sim::go_to_spot(r, &places, now, to, true, now + 0.3);
                    }
                }
                mind::Reaction::Help => sim::go_to_spot(r, &places, now, mind::short_of(pos, s.at, 1.8), true, now + 0.35),
                mind::Reaction::Watch => sim::go_to_spot(r, &places, now, mind::short_of(pos, s.at, 10.0 + rng.f() * 6.0), false, now + 0.12 + rng.f() as f64 * 0.1),
                mind::Reaction::Enjoy => sim::go_to_spot(r, &places, now, mind::short_of(pos, s.at, 5.0 + rng.f() * 5.0), false, now + 0.25 + rng.f() as f64 * 0.25),
                mind::Reaction::Ignore => {}
            }
            *tally.entry(reaction.name()).or_default() += 1;
        }
        st.places = places;
        let ev = json!({"kind": s.kind, "at": s.at, "by": s.by, "intensity": s.intensity, "reactions": tally, "reports": reports.len()});
        st.reactions.push_front(ev.clone());
        st.reactions.truncate(20);
        st.stimuli.push(s.clone());
        if tally.get("perceived").copied().unwrap_or(0) > 0 {
            e.agent.emit(e.time, "crowd_reaction", ev);
        }
        let reported = !reports.is_empty();
        for rep in reports {
            e.agent.emit(e.time, "witness_report", rep);
        }
        if reported && e.population.settings.events && !events::responders_for(&s.kind).is_empty() {
            respond(e, &s.kind, s.at, now);
        }
    }
    let st = &mut e.population;
    st.stimuli.retain(|s| now - s.time < 0.5);
    st.seen = st.stimuli.len();
    // 4. gossip between friends who are together
    if dt_h > 0.0 {
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (i, r) in st.residents.iter().enumerate() {
            if r.activity == Activity::Socialise && r.trip.is_none() {
                if let Some(p) = r.at {
                    groups.entry(p).or_default().push(i);
                }
            }
        }
        for g in groups.values() {
            for a in g.iter().take(6) {
                for b in g.iter().take(6) {
                    if a != b {
                        let teller = st.residents[*a].clone();
                        mind::gossip(&teller, &mut st.residents[*b], dt_h);
                    }
                }
            }
        }
    }
}

/// Is this resident out in the open (walking somewhere on foot, or at an outdoor place)?
fn outside(r: &Resident, places: &[Place]) -> bool {
    match &r.trip {
        Some(t) => !t.by_car,
        None => r.spot.is_some() || r.at.is_some_and(|p| places[p].outdoor()) && r.activity != Activity::Sleep,
    }
}

/// Pick who gets an entity, and spawn and remove entities to match.
fn choose_bodies(e: &mut Engine, now: f64) {
    let me = player_xz(e);
    let st = &e.population;
    let s = &st.settings;
    let mut cands: Vec<(f32, u32)> = st
        .residents
        .iter()
        .filter(|r| matches!(r.status, Status::Ok | Status::Injured) && outside(r, &st.places))
        .map(|r| (genesis::d2(sim::position(r, &st.places, now), me), r.id))
        .filter(|(d, _)| *d < s.near_m * s.near_m)
        .collect();
    cands.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut want: BTreeMap<u32, Tier> = BTreeMap::new();
    let (mut nf, mut nn) = (0, 0);
    for (d, id) in cands {
        if d < s.full_m * s.full_m && nf < s.max_full {
            want.insert(id, Tier::Full);
            nf += 1;
        } else if nn < s.max_near {
            want.insert(id, Tier::Near);
            nn += 1;
        }
    }
    // a little slack before removing, so people at the edge don't flicker
    let keep_r2 = (s.near_m * 1.1).powi(2);
    let idx = st.index();
    let gone: Vec<u32> = st
        .bodies
        .keys()
        .copied()
        .filter(|id| {
            if want.contains_key(id) {
                return false;
            }
            let Some(&i) = idx.get(id) else { return true };
            let r = &st.residents[i];
            !(outside(r, &st.places) && genesis::d2(sim::position(r, &st.places, now), me) < keep_r2 && st.bodies.len() <= s.max_full + s.max_near + 10)
        })
        .collect();
    for id in gone {
        despawn(e, id);
    }
    for (id, tier) in want {
        match e.population.bodies.get(&id).map(|b| b.tier) {
            None => spawn_body(e, id, tier, now),
            Some(t) if t != tier => set_tier(e, id, tier, now),
            Some(Tier::Full) => {
                // a new trip (or a stay after one): give the walker its new behaviour
                let b = e.population.bodies[&id].clone();
                let r = &e.population.residents[idx[&id]];
                let want_goto = r.trip.as_ref().map(|t| t.to);
                let has = e.nav.agents.get(&b.entity).map(|a| match &a.behaviour {
                    Behaviour::GoTo { target: Target::Point(p) } => Some(*p),
                    _ => None,
                });
                if has != Some(want_goto) {
                    set_tier(e, id, Tier::Full, now);
                }
            }
            _ => {}
        }
    }
}

fn body_color(r: &Resident) -> [f32; 3] {
    let c = r.looks.clothes;
    [0.15 + c[0] * 0.7, 0.15 + c[1] * 0.6, 0.15 + c[2] * 0.7]
}

fn spawn_body(e: &mut Engine, id: u32, tier: Tier, now: f64) {
    let Some(&i) = e.population.index().get(&id) else { return };
    let r = e.population.residents[i].clone();
    let p = sim::position(&r, &e.population.places, now);
    let h = r.looks.height_m.clamp(0.8, 2.1);
    let generated = e.population.settings.mesh == "generated";
    let mesh = if generated {
        // a Character Studio person from the pool that fits them (sex, age, skin)
        match crate::charstudio::resident_model(r.female, r.age, r.looks.skin, r.id) {
            Ok(path) => path,
            Err(_) => "cylinder".to_string(),
        }
    } else {
        e.population.settings.mesh.clone()
    };
    let glb = mesh.ends_with(".glb") || mesh.ends_with(".gltf");
    let (scale, foot) = if glb { ([h / 1.75; 3], 0.0) } else { ([0.42 * h / 1.75, h, 0.42 * h / 1.75], h * 0.5) };
    let y = e.ground(p[0], p[1]) + foot;
    let ent = Entity {
        name: r.name.clone(),
        mesh,
        position: [p[0], y, p[1]],
        scale,
        color: if generated { [1.0; 3] } else { body_color(&r) },
        tags: vec!["npc".into(), "resident".into(), "lod_transient".into(), format!("resident:{id}")],
        data: json!({"resident": id, "occupation": r.occupation, "activity": r.activity.name()}),
        animation: if glb { e.population.settings.walk_clip.clone() } else { String::new() },
        ..Default::default()
    };
    let eid = e.spawn_entity(ent);
    e.population.bodies.insert(id, Body { entity: eid, tier: Tier::Near, close_since: None });
    let _ = foot;
    if tier == Tier::Full {
        set_tier(e, id, Tier::Full, now);
    }
}

fn profile_for(r: &Resident) -> Profile {
    let name = if r.age < 13.0 { "child" } else if r.age > 72.0 { "elder" } else { "walker" };
    Profile::preset(name).unwrap_or_default()
}

/// Full tier: a nav agent walks them by pathfinding. Near: no agent, `move_near` walks them straight.
fn set_tier(e: &mut Engine, id: u32, tier: Tier, now: f64) {
    let Some(b) = e.population.bodies.get(&id).cloned() else { return };
    let Some(&i) = e.population.index().get(&id) else { return };
    let r = &e.population.residents[i];
    match tier {
        Tier::Full => {
            let beh = match &r.trip {
                Some(t) => Behaviour::GoTo { target: Target::Point(t.to) },
                None if r.spot.is_some() => Behaviour::Idle,
                None => {
                    let c = r.at.map(|p| e.population.places[p].door).unwrap_or(sim::position(r, &e.population.places, now));
                    Behaviour::Wander { center: c, radius: 14.0, pause: [3.0, 12.0] }
                }
            };
            let foot = e.scripts.ctx.borrow().entities.iter().find(|x| x.id == b.entity).map(|x| if x.mesh.ends_with(".glb") || x.mesh.ends_with(".gltf") { 0.0 } else { x.scale[1] * 0.5 }).unwrap_or(0.9);
            let mut a = Agent::new(b.entity, profile_for(r), beh, foot);
            a.pace = 0.85 + r.personality.conscientiousness * 0.3 - (1.0 - r.needs.energy) * 0.2;
            if r.trip.as_ref().is_some_and(|t| t.hurry) {
                a.pace *= 2.4;
            }
            e.nav.agents.insert(b.entity, a);
        }
        _ => {
            e.nav.agents.remove(&b.entity);
        }
    }
    if let Some(b) = e.population.bodies.get_mut(&id) {
        b.tier = tier;
    }
}

fn despawn(e: &mut Engine, id: u32) {
    let Some(b) = e.population.bodies.remove(&id) else { return };
    e.nav.agents.remove(&b.entity);
    e.scripts.ctx.borrow_mut().entities.retain(|x| x.id != b.entity);
}

pub fn despawn_all(e: &mut Engine) {
    let ids: Vec<u32> = e.population.bodies.keys().copied().collect();
    for id in ids {
        despawn(e, id);
    }
    // stray bodies (after loading a scene that still had some)
    let stray: Vec<u32> = e.scripts.ctx.borrow().entities.iter().filter(|x| x.tags.iter().any(|t| t == "resident")).map(|x| x.id).collect();
    if !stray.is_empty() {
        for id in &stray {
            e.nav.agents.remove(id);
        }
        e.scripts.ctx.borrow_mut().entities.retain(|x| !stray.contains(&x.id));
    }
}

/// Read embodied residents' positions back into their trips, and finish trips whose walkers arrived.
fn sync_bodies_in(e: &mut Engine, now: f64) {
    let idx = e.population.index();
    let pos: HashMap<u32, [f32; 3]> = {
        let c = e.scripts.ctx.borrow();
        let want: std::collections::HashSet<u32> = e.population.bodies.values().map(|b| b.entity).collect();
        c.entities.iter().filter(|x| want.contains(&x.id)).map(|x| (x.id, x.position)).collect()
    };
    let mut lost = vec![];
    let bodies: Vec<(u32, Body)> = e.population.bodies.iter().map(|(k, v)| (*k, v.clone())).collect();
    for (id, b) in bodies {
        let Some(&i) = idx.get(&id) else {
            lost.push(id);
            continue;
        };
        let Some(p) = pos.get(&b.entity) else {
            // the entity was deleted by someone else
            e.population.bodies.remove(&id);
            e.nav.agents.remove(&b.entity);
            continue;
        };
        let here = [p[0], p[2]];
        let agent_done = e.nav.agents.get(&b.entity).map(|a| matches!(a.state, State::Arrived | State::Failed));
        let r = &mut e.population.residents[i];
        if let Some(t) = r.trip.as_mut() {
            let left = genesis::d2(here, t.to).sqrt();
            let speed = if t.by_car { sim::DRIVE_MS } else if t.hurry { sim::WALK_MS * 2.5 } else { sim::WALK_MS };
            t.from = here;
            t.start = now;
            t.arrive = now + (left / speed / 3600.0) as f64;
            // a crowd at a door: close enough, and no point jostling for long
            let close_since = if left < 12.0 { Some(b.close_since.unwrap_or(now)) } else { None };
            let arrived = left < 3.0 || (b.tier == Tier::Full && agent_done == Some(true) && left < 25.0) || close_since.is_some_and(|c| now - c > 0.02);
            if arrived || (b.tier == Tier::Full && agent_done == Some(true)) {
                // arrived (or the path failed: they find their own way in)
                sim::finish_trip(r, &e.population.places);
            }
            if let Some(bb) = e.population.bodies.get_mut(&id) {
                bb.close_since = if arrived { None } else { close_since };
            }
        }
    }
    for id in lost {
        despawn(e, id);
    }
}

/// Near-tier walkers: straight towards the door at walking pace, on the ground.
fn move_near(e: &mut Engine, dt: f32) {
    if e.population.bodies.is_empty() {
        return;
    }
    let idx = e.population.index();
    let mut moves: Vec<(u32, [f32; 2], f32)> = vec![];
    {
        let c = e.scripts.ctx.borrow();
        let st = &e.population;
        for (id, b) in st.bodies.iter() {
            if b.tier != Tier::Near {
                continue;
            }
            let Some(&i) = idx.get(id) else { continue };
            let Some(t) = &st.residents[i].trip else { continue };
            let Some(ent) = c.entities.iter().find(|x| x.id == b.entity) else { continue };
            let here = [ent.position[0], ent.position[2]];
            let d = genesis::d2(here, t.to).sqrt();
            if d < 0.05 {
                continue;
            }
            let step = (sim::WALK_MS * if t.hurry { 2.5 } else { 1.0 } * dt).min(d);
            let np = [here[0] + (t.to[0] - here[0]) / d * step, here[1] + (t.to[1] - here[1]) / d * step];
            let yaw = (t.to[0] - here[0]).atan2(-(t.to[1] - here[1])).to_degrees();
            moves.push((b.entity, np, yaw));
        }
    }
    let ys: Vec<f32> = moves.iter().map(|(_, p, _)| e.ground(p[0], p[1])).collect();
    let mut c = e.scripts.ctx.borrow_mut();
    for ((id, p, yaw), y) in moves.into_iter().zip(ys) {
        if let Some(x) = c.entities.iter_mut().find(|x| x.id == id) {
            let foot = if x.mesh.ends_with(".glb") || x.mesh.ends_with(".gltf") { 0.0 } else { x.scale[1] * 0.5 };
            x.position = [p[0], y + foot, p[1]];
            x.rotation[0] = -yaw;
        }
    }
}

// ------------------------------------------------------------------ save / load

pub fn save(e: &Engine) -> Value {
    let st = &e.population;
    if st.residents.is_empty() {
        return Value::Null;
    }
    json!({"settings": st.settings, "seed": st.seed, "next_id": st.next_id, "places": st.places, "residents": st.residents})
}

pub fn load(e: &mut Engine, v: &Value) -> Result<(), String> {
    despawn_all(e);
    let now = now_hours(e);
    let st = &mut e.population;
    if v.is_null() {
        st.residents.clear();
        st.places.clear();
        st.last.clear();
        return Ok(());
    }
    if let Some(s) = v.get("settings") {
        st.settings = serde_json::from_value(s.clone()).map_err(|er| format!("population settings: {er}"))?;
    }
    st.places = serde_json::from_value(v.get("places").cloned().unwrap_or(json!([]))).map_err(|er| format!("population places: {er}"))?;
    st.residents = serde_json::from_value(v.get("residents").cloned().unwrap_or(json!([]))).map_err(|er| format!("population residents: {er}"))?;
    let n = st.places.len();
    st.residents.retain(|r| r.home < n && r.workplace.is_none_or(|w| w < n) && r.at.is_none_or(|w| w < n));
    st.seed = v.get("seed").and_then(|x| x.as_u64()).unwrap_or(1);
    st.next_id = v.get("next_id").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    st.last = vec![now; st.residents.len()];
    st.clock = Some(now);
    Ok(())
}

// ------------------------------------------------------------------ tools

fn brief(st: &PopState, r: &Resident, now: f64, me: [f32; 2]) -> Value {
    let pos = sim::position(r, &st.places, now);
    let tier = match st.bodies.get(&r.id) {
        Some(b) => b.tier,
        None if genesis::d2(pos, me) > st.settings.remote_m.powi(2) => Tier::Remote,
        None => Tier::District,
    };
    json!({
        "id": r.id, "name": r.name, "age": r.age, "occupation": r.occupation, "activity": r.activity.name(),
        "mood": r.mood.label(), "place": r.at.map(|p| st.places[p].label.clone()), "travelling": r.trip.is_some(),
        "district": st.places[r.home].district, "pos": [pos[0].round(), pos[1].round()], "tier": tier.name(),
        "entity": st.bodies.get(&r.id).map(|b| b.entity),
    })
}

pub fn populate_district(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let name = p.get("plan").or(p.get("city")).or(p.get("name")).and_then(|x| x.as_str());
    let places = places_from_plans(name);
    if places.is_empty() {
        let plans: Vec<String> = crate::architect::agent::stored_buildings(None).into_iter().map(|x| x.0).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        return Err(match name {
            Some(n) => format!("no stored plan or city named '{n}'; plans: [{}]", plans.join(", ")),
            None => "no towns or cities yet: build one with plan_settlement or plan_city first".into(),
        });
    }
    let seed = p.get("seed").and_then(|x| x.as_u64()).unwrap_or(7);
    let max = p.get("max").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
    let now = now_hours(e);
    let homes = places.iter().filter(|x| x.households > 0).count();
    let work = places.iter().filter(|x| x.jobs > 0).count();
    let jobs: u32 = places.iter().map(|x| x.jobs).sum();
    let (n, np) = add_population(&mut e.population, places, seed, max, now);
    let st = &e.population;
    let fresh = &st.residents[st.residents.len() - n..];
    let mut occ: BTreeMap<String, usize> = BTreeMap::new();
    for r in fresh {
        *occ.entry(r.occupation.clone()).or_default() += 1;
    }
    let mut occ: Vec<(String, usize)> = occ.into_iter().collect();
    occ.sort_by(|a, b| b.1.cmp(&a.1));
    let districts: std::collections::BTreeSet<&str> = st.places[st.places.len() - np..].iter().map(|x| x.district.as_str()).filter(|d| !d.is_empty()).collect();
    Ok(json!({
        "residents": n, "total_residents": st.residents.len(), "places": np, "homes": homes, "workplaces": work, "jobs": jobs,
        "employed": fresh.iter().filter(|r| r.workplace.is_some() && r.occupation != "student").count(),
        "students": fresh.iter().filter(|r| r.occupation == "student").count(),
        "retired": fresh.iter().filter(|r| r.occupation == "retired").count(),
        "unemployed": fresh.iter().filter(|r| r.occupation == "unemployed").count(),
        "occupations": occ.into_iter().take(15).map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "districts": districts,
        "tip": "population_info for what everyone is doing; query_residents and get_resident for people",
    }))
}

pub fn population_info(e: &mut Engine, _p: &Value) -> Result<Value, String> {
    let now = now_hours(e);
    let me = player_xz(e);
    let st = &e.population;
    let mut by_act: BTreeMap<&str, usize> = BTreeMap::new();
    let mut by_mood: BTreeMap<&str, usize> = BTreeMap::new();
    let mut by_tier: BTreeMap<&str, usize> = BTreeMap::new();
    let mut by_district: BTreeMap<String, usize> = BTreeMap::new();
    let mut travelling = 0;
    let mut money = 0.0;
    for r in &st.residents {
        *by_act.entry(r.activity.name()).or_default() += 1;
        *by_mood.entry(r.mood.label()).or_default() += 1;
        let pos = sim::position(r, &st.places, now);
        let t = match st.bodies.get(&r.id) {
            Some(b) => b.tier,
            None if genesis::d2(pos, me) > st.settings.remote_m.powi(2) => Tier::Remote,
            None => Tier::District,
        };
        *by_tier.entry(t.name()).or_default() += 1;
        let d = &st.places[r.home].district;
        *by_district.entry(if d.is_empty() { st.places[r.home].plan.clone() } else { d.clone() }).or_default() += 1;
        travelling += r.trip.is_some() as usize;
        money += r.money as f64;
    }
    let n = st.residents.len().max(1) as f32;
    let avg = |f: &dyn Fn(&Resident) -> f32| (st.residents.iter().map(f).sum::<f32>() / n * 100.0).round() / 100.0;
    Ok(json!({
        "residents": st.residents.len(), "places": st.places.len(), "day": e.day, "hour": e.settings.time_of_day,
        "weekday": WEEKDAYS[sim::weekday(e.day as i64) as usize],
        "tiers": by_tier, "activities": by_act, "moods": by_mood, "travelling": travelling, "districts": by_district,
        "average": {"energy": avg(&|r| r.needs.energy), "hunger": avg(&|r| r.needs.hunger), "social": avg(&|r| r.needs.social), "fun": avg(&|r| r.needs.fun), "valence": avg(&|r| r.mood.valence), "opinion_of_player": avg(&|r| r.opinion_of_player)},
        "money": money.round(), "entities": st.bodies.len(), "settings": st.settings,
    }))
}

pub fn query_residents(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let now = now_hours(e);
    let me = player_xz(e);
    let st = &e.population;
    let s = |k: &str| p.get(k).and_then(|x| x.as_str()).map(|x| x.to_lowercase());
    let (occ, dist, act, mood, name, tier) = (s("occupation"), s("district"), s("activity"), s("mood"), s("name"), s("tier"));
    let near: Option<[f32; 2]> = p.get("near").and_then(|x| serde_json::from_value(x.clone()).ok());
    let radius = fnum(p, "radius").unwrap_or(100.0);
    let limit = p.get("limit").and_then(|x| x.as_u64()).unwrap_or(50).min(1000) as usize;
    let mut out = vec![];
    let mut total = 0;
    for r in &st.residents {
        let b = brief(st, r, now, me);
        let ok = occ.as_ref().is_none_or(|o| r.occupation.to_lowercase().contains(o.as_str()))
            && dist.as_ref().is_none_or(|d| st.places[r.home].district.to_lowercase().contains(d.as_str()))
            && act.as_ref().is_none_or(|a| r.activity.name() == a)
            && mood.as_ref().is_none_or(|m| r.mood.label() == m)
            && name.as_ref().is_none_or(|n| r.name.to_lowercase().contains(n.as_str()))
            && tier.as_ref().is_none_or(|t| b["tier"] == t.as_str())
            && near.is_none_or(|c| genesis::d2(sim::position(r, &st.places, now), c) < radius * radius);
        if ok {
            total += 1;
            if out.len() < limit {
                out.push(b);
            }
        }
    }
    Ok(json!({"count": total, "residents": out}))
}

pub fn find_resident(st: &PopState, p: &Value) -> Result<usize, String> {
    if let Some(id) = p.get("id").and_then(|x| x.as_u64()) {
        return st.residents.iter().position(|r| r.id == id as u32).ok_or(format!("no resident {id}"));
    }
    if let Some(ent) = p.get("entity").and_then(|x| x.as_u64()) {
        let rid = st.bodies.iter().find(|(_, b)| b.entity == ent as u32).map(|(k, _)| *k).ok_or(format!("entity {ent} is not a resident"))?;
        return st.residents.iter().position(|r| r.id == rid).ok_or("resident gone".into());
    }
    if let Some(n) = p.get("name").and_then(|x| x.as_str()) {
        let n = n.to_lowercase();
        return st.residents.iter().position(|r| r.name.to_lowercase() == n).or_else(|| st.residents.iter().position(|r| r.name.to_lowercase().contains(&n))).ok_or(format!("nobody called '{n}'"));
    }
    Err("which resident? Give id, entity or name".into())
}

pub fn get_resident(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let now = now_hours(e);
    let me = player_xz(e);
    let st = &e.population;
    let i = find_resident(st, p)?;
    let r = &st.residents[i];
    let idx = st.index();
    let place = |k: usize| json!({"label": st.places[k].label, "kind": st.places[k].kind, "district": st.places[k].district, "door": st.places[k].door, "plan": st.places[k].plan, "building": st.places[k].building});
    let mut v = serde_json::to_value(r).map_err(|er| er.to_string())?;
    let o = v.as_object_mut().unwrap();
    o.insert("home".into(), place(r.home));
    o.insert("workplace".into(), r.workplace.map(place).unwrap_or(Value::Null));
    o.insert("at".into(), r.at.map(place).unwrap_or(Value::Null));
    o.insert("mood_label".into(), json!(r.mood.label()));
    o.insert("sleep".into(), json!(sim::sleep_window(r)));
    o.insert("works_today".into(), json!(sim::works_today(r, e.day as i64)));
    o.insert("relations".into(), json!(r.relations.iter().map(|x| json!({"id": x.id, "name": idx.get(&x.id).map(|&j| st.residents[j].name.clone()), "kind": x.kind, "affinity": (x.affinity * 100.0).round() / 100.0})).collect::<Vec<_>>()));
    o.insert("now".into(), brief(st, r, now, me));
    Ok(v)
}

pub fn set_population(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let mut s = serde_json::to_value(&e.population.settings).unwrap();
    if let (Some(o), Some(po)) = (s.as_object_mut(), p.as_object()) {
        for (k, v) in po {
            if !o.contains_key(k) {
                return Err(format!("unknown population setting '{k}'. Settings: {}", o.keys().cloned().collect::<Vec<_>>().join(", ")));
            }
            o.insert(k.clone(), v.clone());
        }
    }
    let mut ns: PopSettings = serde_json::from_value(s).map_err(|er| er.to_string())?;
    ns.full_m = ns.full_m.clamp(5.0, 2000.0);
    ns.near_m = ns.near_m.clamp(ns.full_m, 5000.0);
    ns.max_full = ns.max_full.min(500);
    ns.max_near = ns.max_near.min(2000);
    let changed_mesh = ns.mesh != e.population.settings.mesh;
    let mut pool = None;
    if changed_mesh && ns.mesh == "generated" {
        // make the whole pool now (in parallel) rather than one stall per new face on the street
        pool = Some(crate::charstudio::warm_resident_pool());
    }
    e.population.settings = ns;
    if changed_mesh || !e.population.settings.enabled {
        despawn_all(e);
    }
    let mut out = json!({"settings": e.population.settings});
    if let Some(n) = pool {
        out["generated_pool"] = json!(n);
    }
    Ok(out)
}

pub fn clear_population(e: &mut Engine, p: &Value) -> Result<Value, String> {
    despawn_all(e);
    let st = &mut e.population;
    let before = st.residents.len();
    match p.get("plan").or(p.get("city")).and_then(|x| x.as_str()) {
        Some(n) => {
            let plans: std::collections::BTreeSet<String> = st.places.iter().map(|x| x.plan.clone()).filter(|x| x == n || x.starts_with(&format!("{n}/"))).collect();
            remove_plans(st, &plans);
        }
        None => {
            st.residents.clear();
            st.places.clear();
            st.last.clear();
        }
    }
    Ok(json!({"removed": before - e.population.residents.len(), "residents": e.population.residents.len()}))
}

pub fn population_stimulus(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let kind = p.get("kind").and_then(|x| x.as_str()).ok_or("kind is required, e.g. gunshot, explosion, fight, accident, fire, theft, music, gift")?.to_string();
    let at: [f32; 2] = match p.get("position").or(p.get("at")) {
        Some(v) => {
            let a: Vec<f32> = serde_json::from_value(v.clone()).map_err(|_| "position is [x, z] or [x, y, z]")?;
            match a.len() {
                2 => [a[0], a[1]],
                3 => [a[0], a[2]],
                _ => return Err("position is [x, z] or [x, y, z]".into()),
            }
        }
        None => player_xz(e),
    };
    let m = mind::meaning(&kind);
    let s = mind::Stimulus {
        kind: kind.clone(),
        at,
        time: now_hours(e),
        intensity: fnum(p, "intensity").unwrap_or(0.8).clamp(0.0, 1.0),
        radius: fnum(p, "radius").unwrap_or(m.3).clamp(1.0, 5000.0),
        by: p.get("by").and_then(|x| x.as_str()).unwrap_or("").to_string(),
    };
    e.population.pending.push(s.clone());
    Ok(json!({"queued": s, "threat": m.0, "someone_hurt": m.1, "feeling": m.2, "tip": "people react on the next tick; poll_events gives crowd_reaction and witness_report"}))
}

pub fn reputation(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let st = &e.population;
    let want = p.get("district").and_then(|x| x.as_str()).map(|x| x.to_lowercase());
    let mut by: BTreeMap<String, (f32, usize, usize, usize)> = BTreeMap::new();
    for r in &st.residents {
        let pl = &st.places[r.home];
        let d = if pl.district.is_empty() { pl.plan.clone() } else { pl.district.clone() };
        if want.as_ref().is_some_and(|w| !d.to_lowercase().contains(w.as_str())) {
            continue;
        }
        let x = by.entry(d).or_default();
        x.0 += r.opinion_of_player;
        x.1 += 1;
        x.2 += r.memory.iter().any(|m| m.who == "player") as usize;
        x.3 += (r.opinion_of_player < -0.3) as usize;
    }
    let label = |o: f32| if o > 0.4 { "admired" } else if o > 0.12 { "liked" } else if o > -0.12 { "unknown" } else if o > -0.4 { "distrusted" } else { "feared" };
    let mut all = (0.0, 0, 0);
    let list: Vec<Value> = by
        .into_iter()
        .map(|(d, (s, n, k, h))| {
            all.0 += s;
            all.1 += n;
            all.2 += k;
            let o = s / n.max(1) as f32;
            json!({"district": d, "opinion": (o * 100.0).round() / 100.0, "standing": label(o), "residents": n, "know_of_player": k, "hostile": h})
        })
        .collect();
    let o = all.0 / all.1.max(1) as f32;
    Ok(json!({"opinion": (o * 100.0).round() / 100.0, "standing": label(o), "know_of_player": all.2, "residents": all.1, "districts": list, "recent": st.reactions.iter().take(8).cloned().collect::<Vec<_>>()}))
}

pub fn city_events(e: &mut Engine, _p: &Value) -> Result<Value, String> {
    let now = now_hours(e);
    let st = &e.population;
    let brief = |ev: &events::CityEvent| json!({"id": ev.id, "kind": ev.kind, "label": ev.label, "at": [ev.at[0].round(), ev.at[1].round()], "people": ev.people.len(), "minutes_left": ((ev.end - now) * 60.0).max(0.0).round()});
    Ok(json!({"active": st.events.iter().map(brief).collect::<Vec<_>>(), "recent": st.event_log.iter().take(15).map(brief).collect::<Vec<_>>(), "holiday_today": events::holiday(e.day as i64), "enabled": st.settings.events, "rate": st.settings.event_rate}))
}

pub fn trigger_event(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let kind = p.get("kind").and_then(|x| x.as_str()).ok_or("kind: argument, performance, match, celebration, fireworks, closure, construction, accident or fire")?.to_string();
    let now = now_hours(e);
    let st = &e.population;
    if st.places.is_empty() {
        return Err("no population yet: populate_district first".into());
    }
    let me = player_xz(e);
    let at: [f32; 2] = match p.get("position").or(p.get("at")) {
        Some(v) => {
            let a: Vec<f32> = serde_json::from_value(v.clone()).map_err(|_| "position is [x, z]")?;
            if a.len() == 3 { [a[0], a[2]] } else if a.len() == 2 { [a[0], a[1]] } else { return Err("position is [x, z]".into()) }
        }
        None => me,
    };
    // the nearest fitting place
    let fits = |pl: &Place| match kind.as_str() {
        "match" => pl.kind.contains("sports") || pl.kind.contains("stadium") || pl.kind.contains("pitch") || pl.outdoor(),
        "performance" | "celebration" | "fireworks" => pl.outdoor() || pl.offers().contains(&"shopping"),
        "closure" => pl.open != [0.0, 0.0],
        "construction" => pl.kind.contains("construction") || pl.jobs > 0,
        "argument" => true,
        _ => true,
    };
    let place = st.places.iter().enumerate().filter(|(_, pl)| fits(pl)).min_by(|a, b| genesis::d2(a.1.door, at).total_cmp(&genesis::d2(b.1.door, at))).map(|x| x.0);
    let hours = fnum(p, "hours").unwrap_or(match kind.as_str() {
        "match" | "celebration" => 2.0,
        "performance" => 1.5,
        "closure" => 8.0,
        "construction" => 6.0,
        _ => 0.5,
    });
    let (stim, k, people) = match kind.as_str() {
        "argument" => {
            let near: Vec<u32> = st.residents.iter().filter(|r| r.age >= 14.0 && genesis::d2(sim::position(r, &st.places, now), at) < 150.0 * 150.0).take(2).map(|r| r.id).collect();
            ("argument", 0.6, near)
        }
        "performance" => ("performance", 0.6, vec![]),
        "match" => ("celebration", 0.7, st.residents.iter().filter(|r| r.likes.iter().any(|l| l == "sport")).take(200).map(|r| r.id).collect()),
        "celebration" => ("parade", 0.8, vec![]),
        "fireworks" => ("fireworks", 0.9, vec![]),
        "accident" => ("accident", 0.7, vec![]),
        "fire" => ("fire", 0.8, vec![]),
        "construction" => ("construction", 0.3, vec![]),
        "closure" => ("", 0.0, vec![]),
        _ => return Err(format!("unknown event '{kind}': argument, performance, match, celebration, fireworks, closure, construction, accident, fire")),
    };
    let at = if matches!(kind.as_str(), "accident" | "fire" | "argument") || p.get("position").is_some() { at } else { place.map(|i| st.places[i].door).unwrap_or(at) };
    e.population.event_id += 1;
    let label = format!("{kind}{}", place.filter(|_| !matches!(kind.as_str(), "accident" | "fire")).map(|i| format!(" at {}", e.population.places[i].label)).unwrap_or_default());
    let ev = events::CityEvent { id: e.population.event_id, kind: kind.clone(), label, at, place, start: now, end: now + hours as f64, people, stimulus: stim.into(), intensity: k, pulsed: f64::MIN, saved_open: None };
    start_event(e, ev.clone(), now);
    let got = e.population.events.last().cloned().unwrap_or(ev);
    Ok(json!({"id": got.id, "kind": got.kind, "label": got.label, "at": got.at, "people": got.people.len(), "hours": hours}))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{arr, boolean, int, num, string, Tool};
    vec![
        Tool::new("populate_district", "population", "Give a town, city or district built by the architect its people: residents with names, ages, homes (from the buildings' households), jobs (from the buildings' workplace capacity), working hours, family, friends and coworkers, personalities, likes, money and needs. They then live their days by themselves: sleep, work, school, meals, shopping, friends, bars, parks, worship. Calling it again for the same plan replaces its residents.")
            .param(string("plan", "A plan name (plan_settlement) or a city name (plan_city: all its districts). Default: every stored plan."))
            .param(int("seed", "Another set of people for the same buildings (default 7).").min(0.0))
            .param(int("max", "At most this many residents (default: as many as the homes hold).").min(0.0))
            .returns("{residents, places, homes, workplaces, jobs, employed, students, retired, unemployed, occupations, districts}")
            .run(populate_district),
        Tool::new("population_info", "population", "What the population is doing now: counts by simulation tier (full, near, district, remote), activity, mood and district; average needs, mood and opinion of the player; money; how many residents have entities near the player; the settings.")
            .returns("{residents, tiers, activities, moods, districts, average, money, entities, settings}")
            .run(population_info),
        Tool::new("query_residents", "population", "Find residents by occupation, district, activity, mood, name, tier or place: who they are, what they are doing, where and in which tier.")
            .param(string("occupation", "Part of an occupation, e.g. nurse, police, shop."))
            .param(string("district", "Part of a district name."))
            .param(string("activity", "sleep, home, work, school, eat, shopping, socialise, leisure, worship, errand, react."))
            .param(string("mood", "calm, happy, excited, sad, stressed, scared, angry."))
            .param(string("name", "Part of a name."))
            .param(string("tier", "full, near, district or remote."))
            .param(arr("near", "[x, z]: only people within radius of here."))
            .param(num("radius", "Metres around near (default 100).").range(0.0, 1e6))
            .param(int("limit", "Most to list (default 50).").range(1.0, 1000.0))
            .returns("{count, residents: [{id, name, age, occupation, activity, mood, place, travelling, district, pos, tier, entity}]}")
            .run(query_residents),
        Tool::new("get_resident", "population", "Everything about one resident: identity, occupation and hours, home and workplace, relationships (named), personality, likes, money, needs, mood, memories, opinion of the player, what they are doing now and where.")
            .param(int("id", "Resident id.").min(0.0))
            .param(int("entity", "Or the id of the entity standing for them.").min(0.0))
            .param(string("name", "Or their name (or part of it)."))
            .returns("resident")
            .run(get_resident),
        Tool::new("set_population", "population", "Simulation detail settings: full_m and max_full (pathfinding, perception), near_m and max_near (simple walkers), remote_m (bulk updates beyond), mesh (cylinder or a .glb character) with walk_clip and idle_clip, enabled.")
            .param(boolean("enabled", "Simulate at all."))
            .param(num("full_m", "Full tier radius in metres (default 140).").range(5.0, 2000.0))
            .param(num("near_m", "Near tier radius (default 450).").range(5.0, 5000.0))
            .param(int("max_full", "Most residents in the full tier (default 60).").range(0.0, 500.0))
            .param(int("max_near", "Most in the near tier (default 120).").range(0.0, 2000.0))
            .param(num("remote_m", "Beyond this residents are updated in bulk (default 4000).").range(100.0, 1e7))
            .param(string("mesh", "Mesh for resident entities: cylinder (default), a .glb character, or \"generated\" (Character Studio people, a pool of 48 chosen by sex, age and skin; made on first use, cached in characters/cache/)."))
            .param(string("walk_clip", "Walking clip of a glTF character (default walk)."))
            .param(string("idle_clip", "Standing clip (default idle)."))
            .param(boolean("events", "Dynamic city events on or off (default on)."))
            .param(num("event_rate", "How often events happen (default 1).").range(0.0, 20.0))
            .returns("{settings}")
            .run(set_population),
        Tool::new("population_stimulus", "population", "Tell the population something happened (gunshot, explosion, fight, accident, crash, fire, scream, theft, siren, argument, music, performance, celebration, gift, help or your own word). Residents who can see or hear it feel it, remember it, may change their opinion of whoever did it, and react: flee, watch, help or enjoy; some report it (witness_report events). Crashes and hard hits are noticed by themselves; scripts can also emit(\"gunshot\", \"x,z\").")
            .param(string("kind", "What happened.").req())
            .param(arr("position", "[x, z] or [x, y, z] (default: the player)."))
            .param(num("intensity", "0-1, how strong (default 0.8).").range(0.0, 1.0))
            .param(num("radius", "Heard up to this far in metres (default by kind).").range(1.0, 5000.0))
            .param(string("by", "Who did it: \"player\" (changes the player's reputation), a resident id, or nothing."))
            .returns("{queued, threat, someone_hurt, feeling}")
            .run(population_stimulus),
        Tool::new("reputation", "population", "What residents think of the player, overall and per district: average opinion (-1 to 1), standing (feared, distrusted, unknown, liked, admired), how many remember something the player did, how many are hostile, and what crowds did recently. Opinions change with what people see and with gossip between friends.")
            .param(string("district", "Only districts whose name contains this."))
            .returns("{opinion, standing, know_of_player, residents, districts, recent}")
            .run(reputation),
        Tool::new("city_events", "population", "Dynamic city events going on now and the last ones that ended: arguments, street performers, weekend matches, holiday parades and fireworks, shops closed for the day, building work, rain clearing the streets, traffic accidents and emergency responses. Events also come as city_event_started / city_event_ended / emergency_response from poll_events.")
            .returns("{active, recent, holiday_today, enabled, rate}")
            .run(city_events),
        Tool::new("trigger_event", "population", "Start a city event now, at the nearest fitting place to a position (default: the player): argument, performance, match, celebration (a parade), fireworks, closure, construction, accident or fire. Accidents and fires bring the nearest on-duty police, paramedics and firefighters.")
            .param(string("kind", "What kind of event.").req())
            .param(arr("position", "[x, z] (default: the player)."))
            .param(num("hours", "How long it lasts (default by kind).").range(0.05, 48.0))
            .returns("{id, kind, label, at, people, hours}")
            .run(trigger_event),
        Tool::new("clear_population", "population", "Remove residents: those of one plan or city, or everyone.")
            .param(string("plan", "Plan or city name (default: everyone)."))
            .returns("{removed, residents}")
            .run(clear_population),
    ]
}
