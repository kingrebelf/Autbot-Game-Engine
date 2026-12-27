//! Towns and cities come alive by themselves: when what the planner builds stands (just built, or loaded with a scene),
//! its people move in, its streets get lanes, lights and crossings, and traffic starts, as many of each as the
//! place calls for. Nothing here does more than the tools `populate_district`, `road_network_build` and `traffic_start`
//! do; whoever uses those, or their opposites, has the say from then on. The setting `city_life` turns it off.
//!
//! The people are made on another thread (a city of 300,000 takes seconds); the road network is made in one go, right
//! after the last building stands, when the game stops for the building work anyway.

use crate::architect::agent as plans;
use crate::engine::Engine;
use crate::population::{genesis, model::{Place, Resident}};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::mpsc;

/// Seconds without another plan before the work starts: whoever builds a town in many calls is not interrupted.
const QUIET_S: f32 = 1.5;

/// A town, or a city of several plans, whose people were made here: the same plans and seed make the same people.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub plans: Vec<String>,
    pub seed: u64,
    /// what the plans were like: another plan under the same name gets new people
    pub like: u64,
}

struct Job {
    group: Group,
    places: Vec<Place>,
    people: mpsc::Receiver<Vec<Resident>>,
}

#[derive(Default)]
pub struct CityLife {
    /// the plans as last seen, and the wait for the next one
    seen: Option<u64>,
    wait: f32,
    job: Option<Job>,
    /// whose people were made here
    pub groups: Vec<Group>,
    /// the towns' roads as the network was made from (None: not made here)
    roads: Option<u64>,
    /// plans that stood when somebody made the network by hand: whether it has their streets was up to them
    left_out: BTreeSet<String>,
    /// someone sent the people away, stopped the traffic: not brought back until other plans come
    pub no_people: BTreeSet<String>,
    pub no_traffic: bool,
    /// the traffic that runs was started here
    pub traffic: bool,
    /// someone turned the setting off: a scene that says otherwise does not turn it on again
    pub off: bool,
    /// what a save changes about the people made again
    pub changed: Option<Value>,
}

fn mix(h: u64, x: u64) -> u64 {
    (h ^ x).wrapping_mul(0x100_0000_01b3).rotate_left(23)
}

/// A town as the planner holds it.
struct Town {
    name: String,
    plans: Vec<String>,
    homes: u32,
    like: u64,
}

/// The plans with streets for cars, and a number that changes with them.
#[derive(Default)]
struct Streets {
    of: BTreeSet<String>,
    like: u64,
}

/// The built towns and cities, and their streets.
fn towns() -> (Vec<Town>, Streets) {
    plans::with_plans(|list, cities| {
        let mut out: Vec<Town> = vec![];
        let mut roads = Streets::default();
        for (name, plan, _) in list.iter().filter(|x| x.2) {
            let mut like = mix(plan.buildings.len() as u64, plan.seed);
            for x in [plan.centre[0], plan.centre[1], plan.radius_m, plan.population as f32] {
                like = mix(like, x.to_bits() as u64);
            }
            let motor = plan.roads.iter().any(|r| r.points.len() > 1) && plan.year_or_era() >= crate::roadnet::CARS_FROM;
            if motor {
                roads.of.insert(name.to_string());
                roads.like = mix(mix(roads.like, like), plan.roads.len() as u64);
            }
            let homes = plan.buildings.iter().map(|b| b.households).sum::<u32>();
            let city = cities.iter().find(|c| c.1.contains(name)).map_or_else(|| name.to_string(), |c| c.0.clone());
            match out.iter_mut().find(|t| t.name == city) {
                Some(t) => {
                    t.plans.push(name.to_string());
                    t.homes += homes;
                    t.like = mix(t.like, like);
                }
                None => out.push(Town { name: city, plans: vec![name.to_string()], homes, like }),
            }
        }
        (out, roads)
    })
}

/// Does any built town have homes?
pub fn any_town() -> bool {
    plans::with_plans(|list, _| list.iter().any(|(_, plan, built)| *built && plan.buildings.iter().any(|b| b.households > 0)))
}

/// The road network was built by hand: it is theirs.
pub fn roads_by_hand(e: &mut Engine) {
    e.city_life.roads = None;
    e.city_life.left_out = towns().1.of;
}

/// The people of a town (all when None) were sent away by hand.
pub fn sent_away(e: &mut Engine, name: Option<&str>) {
    let (towns, _) = towns();
    let hit = |n: &str, plans: &[String]| name.is_none_or(|x| x == n || plans.iter().any(|p| p == x));
    let l = &mut e.city_life;
    l.no_people.extend(towns.iter().filter(|t| hit(&t.name, &t.plans)).map(|t| t.name.clone()));
    l.groups.retain(|g| !hit(&g.name, &g.plans));
    if l.job.as_ref().is_some_and(|j| hit(&j.group.name, &j.group.plans)) {
        l.job = None;
    }
}

/// What a scene keeps: what somebody decided, not what is made again.
pub fn save(e: &Engine) -> Value {
    let l = &e.city_life;
    json!({"no_people": l.no_people, "no_traffic": l.no_traffic, "traffic": l.traffic})
}

/// Before the other sections of a scene: a new world, with what its scene says about it.
pub fn load(e: &mut Engine, v: &Value) {
    e.city_life = CityLife {
        no_people: serde_json::from_value(v["no_people"].clone()).unwrap_or_default(),
        no_traffic: v["no_traffic"].as_bool().unwrap_or(false),
        off: e.city_life.off,
        // (scenes from before this was written down had it from here nearly always)
        traffic: v["traffic"].as_bool().unwrap_or(v["no_traffic"] == json!(false)),
        ..Default::default()
    };
}

/// Is the road network there now one made here (from the plans, so that a scene need not hold it)?
pub fn made_roads(e: &Engine) -> bool {
    e.city_life.roads.is_some()
}

/// The setting is off: who and what came by itself goes, and comes back when it is on again.
fn put_away(e: &mut Engine) {
    let l = &mut e.city_life;
    if l.seen.is_none() && l.groups.is_empty() && !l.traffic {
        return;
    }
    let plans = std::mem::take(&mut l.groups).into_iter().flat_map(|g| g.plans).collect::<BTreeSet<String>>();
    let traffic = std::mem::take(&mut l.traffic);
    (l.seen, l.wait, l.job) = (None, 0.0, None);
    if !plans.is_empty() {
        crate::population::leave(e, &plans);
    }
    if traffic {
        crate::traffic::world::forget(e);
    }
}

pub fn tick(e: &mut Engine, dt: f32) {
    if e.city_life.off && e.settings.city_life {
        e.settings.city_life = false;
    }
    if !e.settings.city_life {
        put_away(e);
    }
    if !e.settings.city_life || e.frame_body != e.cosmos.home || !e.pending_builds.is_empty() {
        return;
    }
    let now = crate::architect::plans_generation();
    if e.city_life.seen != Some(now) {
        // (what a scene brought or has just built stands there already: at once)
        e.city_life.wait = if e.city_life.seen.is_none() { 0.0 } else { QUIET_S };
        e.city_life.seen = Some(now);
    }
    if e.city_life.wait >= 0.0 {
        e.city_life.wait -= dt;
        if e.city_life.wait >= 0.0 {
            return;
        }
        let (towns, roads) = towns();
        leave_gone(e, &towns);
        streets(e, &roads);
        next_people(e, &towns);
        return;
    }
    if let Some(job) = e.city_life.job.take() {
        match job.people.try_recv() {
            Ok(people) => {
                crate::population::settle(e, job.places, people, job.group.seed);
                e.console.print(format!("{} people live in {}", crate::population::count(e), job.group.name));
                e.city_life.groups.push(job.group);
                let (towns, _) = towns();
                next_people(e, &towns);
                if e.city_life.job.is_none() {
                    let more = (e.settings.animated_vertex_budget as usize).saturating_sub(e.anims.vertices() + crate::population::bodies::CLOSE_VERTICES);
                    e.renderer.make_room_for_bodies(more + crate::population::bodies::CLOSE_VERTICES);
                }
                if e.city_life.job.is_none() && let Some(c) = e.city_life.changed.take() {
                    crate::population::change_back(e, &c);
                }
            }
            Err(mpsc::TryRecvError::Empty) => e.city_life.job = Some(job),
            Err(mpsc::TryRecvError::Disconnected) => {
                e.city_life.no_people.insert(job.group.name.clone());
                log::warn!("the people of {} could not be made", job.group.name);
            }
        }
    }
}

/// People of plans that are gone, or are another place now, leave.
fn leave_gone(e: &mut Engine, towns: &[Town]) {
    let gone: Vec<Group> = e.city_life.groups.iter().filter(|g| !towns.iter().any(|t| t.name == g.name && t.like == g.like && t.plans == g.plans)).cloned().collect();
    if gone.is_empty() {
        return;
    }
    e.city_life.groups.retain(|g| !gone.contains(g));
    crate::population::leave(e, &gone.iter().flat_map(|g| g.plans.iter().cloned()).collect());
}

/// Start making the people of the next town without any, the nearest first.
fn next_people(e: &mut Engine, towns: &[Town]) {
    if e.city_life.job.is_some() {
        return;
    }
    let have = crate::population::plans_with_people(e);
    let p = e.player_local();
    let me = glam::Vec2::new(p.x as f32, p.z as f32);
    let far = |t: &Town| t.plans.iter().filter_map(|n| plans::with_plan(n, |p| glam::Vec2::from(p.centre).distance(me))).fold(f32::MAX, f32::min);
    let next = towns.iter().filter(|t| t.homes > 0 && !e.city_life.no_people.contains(&t.name) && !t.plans.iter().any(|p| have.contains(p))).min_by(|a, b| far(a).total_cmp(&far(b)));
    let Some(t) = next else { return };
    let group = Group { name: t.name.clone(), plans: t.plans.clone(), seed: 7, like: t.like };
    let (places, incomers) = crate::population::places_of(&t.name);
    let (tx, people) = mpsc::channel();
    let (theirs, seed) = (places.clone(), group.seed);
    crate::engine::side_pool().spawn(move || {
        let made = crate::robust::guard("the people of a town", || genesis::populate(&theirs, &genesis::GenOptions { seed, max: 0, first_id: 1, incomers }));
        if let Ok(made) = made {
            let _ = tx.send(made);
        }
    });
    e.city_life.job = Some(Job { group, places, people });
}

/// Lanes, lights and crossings for the streets, and cars on them.
fn streets(e: &mut Engine, roads: &Streets) {
    if roads.of.is_empty() {
        return;
    }
    // whose streets the network has, and whether it has any that no plan drew
    let net = crate::roadnet::tools::with_network(e, |net| {
        let mut has: BTreeSet<String> = BTreeSet::new();
        let mut own = false;
        for r in net.roads_iter() {
            match r.source.split_once(':') {
                Some(("architect", x)) => {
                    let plan = x.split('#').next().unwrap_or(x);
                    if !has.contains(plan) {
                        has.insert(plan.to_string());
                    }
                }
                _ => own = true,
            }
        }
        (has, own)
    });
    let l = &e.city_life;
    let wanted = match &net {
        None => true,
        Some((_, true)) => false,
        Some((has, false)) => l.roads.is_some_and(|r| r != roads.like) || l.roads.is_none() && roads.of.iter().any(|p| !has.contains(p) && !l.left_out.contains(p)),
    };
    if wanted {
        match crate::roadnet::tools::build_all(e) {
            Ok(v) => {
                log::info!("streets for the traffic: {} lanes, {}", v["stats"]["lanes"], v["ms"]);
                e.city_life.roads = Some(roads.like);
            }
            Err(er) => {
                log::warn!("no road network for the towns: {er}");
                return;
            }
        }
    }
    if !e.city_life.no_traffic && !crate::traffic::world::running(e) && !crate::traffic::world::waiting(e) {
        match crate::traffic::world::start(e, Default::default()) {
            Ok(_) => e.city_life.traffic = true,
            Err(er) => log::warn!("no traffic for the towns: {er}"),
        }
    }
}

pub fn state(e: &Engine) -> Value {
    let l = &e.city_life;
    json!({"on": e.settings.city_life, "people_of": l.groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), "making": l.job.as_ref().map(|j| j.group.name.as_str()), "roads": l.roads.is_some()})
}
