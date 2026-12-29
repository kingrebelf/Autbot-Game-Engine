//! A persistent population: residents with identities, homes, jobs, relationships, personalities, needs, moods,
//! money, memories and daily routines, made from the buildings of architect plans (towns and cities).
//!
//! Everyone is simulated all the time, in four levels of detail picked by distance from the player:
//! - **full**: an entity on the pavements with full steering, sees and reacts (`mind.rs`);
//! - **near**: the same with less looking around;
//! - **district**: no entity, just which building they are in or which trip they are on, decided by needs;
//! - **remote**: the same, updated in bulk every half hour of game time.
//!
//! Residents are saved with scenes and save games; entities that stand for them are not (tag `lod_transient`)
//! and are made again near the player after loading.

pub mod bodies;
pub mod events;
pub mod genesis;
pub mod mind;
pub mod model;
pub mod sim;
pub mod street;
pub mod things;
#[cfg(test)]
mod tests;
pub mod figures;
pub mod town;

use crate::engine::Engine;
use bodies::Body;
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
    /// out to here people in the open who have no body are drawn as simple figures
    pub far_m: f32,
    pub max_full: usize,
    pub max_near: usize,
    /// beyond this distance from the player residents are remote (bulk updates)
    pub remote_m: f32,
    /// mesh for the entities that stand for residents: "generated" (Character Studio people), "cylinder" or a .glb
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
        PopSettings { enabled: true, full_m: 140.0, near_m: 450.0, far_m: 700.0, max_full: 100, max_near: 300, remote_m: 4000.0, mesh: "generated".into(), walk_clip: "walk".into(), idle_clip: "idle".into(), events: true, event_rate: 1.0 }
    }
}

/// Asked for tens of thousands of people a second.
pub type Lookup<K, V> = rustc_hash::FxHashMap<K, V>;

/// Things looked up all the time, made again only when people come or go.
#[derive(Default)]
pub struct Cache {
    /// resident id -> where they are in the list
    pub index: Lookup<u32, usize>,
    homes: Lookup<u32, usize>,
    households: Lookup<u64, Vec<usize>>,
    key: (usize, u32, u32),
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
    /// which of the things done four times a second is next (4: none)
    duty: u8,
    pub next_id: u32,
    /// things that happened recently that people may see or hear
    pub stimuli: Vec<mind::Stimulus>,
    /// how many of `stimuli` have been handed out
    seen: usize,
    /// engine events read up to here
    event_seq: u64,
    last_player: Option<[f32; 2]>,
    /// a stimulus a game raised, waiting for the next tick
    pub(crate) pending: Vec<mind::Stimulus>,
    /// what crowds did (latest first), for population_info and games
    pub reactions: std::collections::VecDeque<Value>,
    /// city events going on now, and the last ones that ended
    pub events: Vec<events::CityEvent>,
    pub event_log: std::collections::VecDeque<events::CityEvent>,
    event_hour: Option<i64>,
    /// events of this hour that have yet to start
    starting: std::collections::VecDeque<events::CityEvent>,
    event_id: u32,
    pub cache: Cache,
    /// how the people with bodies walk (a body knows its place in here)
    pub crowd: Vec<crate::nav::crowd::Walker>,
    where_w: HashMap<u32, usize>,
    hash: crate::nav::crowd::Hash,
    pub town: town::Town,
    pub street: street::Street,
    pub wardrobe: crate::charstudio::Wardrobe,
    /// residents someone else moves this frame
    lent: Vec<u32>,
    cands: Vec<(f32, u32, usize)>,
    /// `cands` are new: bodies for them are due
    chosen: bool,
    /// those in the open further off or beyond the number of bodies, drawn as simple figures (figures.rs)
    pub figures: Vec<u32>,
    heights: figures::Heights,
    /// residents who get a body in the next frames, the nearest last
    to_spawn: Vec<(u32, Tier)>,
    /// (resident, stay) for which there was no room outside
    no_room: HashMap<u32, i64>,
    /// who is near enough to matter this second
    reach: Reach,
    /// (parts of the list still to be lived up to now after a jump of the clock, the nearest last)
    behind: Vec<u32>,
    /// got on a bus: not at the stop again before this time
    boarded: HashMap<u32, f64>,
    /// on the way to a bus's door, and the stop it stands at
    to_door: HashMap<u32, [f32; 2]>,
    /// how many got on a bus since the population was made or loaded
    bus_riders: u64,
    /// residents others walk with
    leaders: std::collections::HashSet<u32>,
    seats_at: f64,
    seats_from: Option<P2>,
    /// until this engine time people are put where they belong rather than walking there
    settle_until: f64,
    /// how far the people's time is ahead of the world's, hours (`follow_clock`)
    ahead: f64,
    /// where the player was when it was last chosen who is seen
    chosen_at: P2,
    /// a picture waits for them: no holding back for the sake of the frame
    at_once: bool,
    /// winter clothes
    cold: bool,
    /// the next resident to step
    cursor: usize,
    /// per place, when the door is free for the next one out
    door_free: HashMap<usize, f64>,
    gossip_clock: Option<f64>,
    cost: Cost,
    parts: Parts,
}

/// Of a hundred thousand people only those near the player are looked at all the time. Everyone else is looked at when
/// what they are doing ends.
#[derive(Default)]
struct Reach {
    /// everyone within `far_m`, by index
    near: Vec<u32>,
    is_near: Vec<bool>,
    /// when the next thing happens to each (game hours)
    due: Vec<f64>,
    /// engine time until which nothing about someone indoors shows from the street
    quiet: Vec<f64>,
    place_near: Vec<bool>,
    at: P2,
    /// the clock has jumped: once all have been lived up to now, who is near is looked up for everyone
    stale: bool,
    cursor: usize,
    round: usize,
    look: bodies::LookOut,
}

type P2 = [f32; 2];

impl PopState {
    pub fn index(&self) -> HashMap<u32, usize> {
        self.residents.iter().enumerate().map(|(i, r)| (r.id, i)).collect()
    }
    /// Bring the look-up tables up to date (cheap when nobody came or went).
    pub fn recache(&mut self) {
        let key = (self.residents.len(), self.residents.first().map_or(0, |r| r.id), self.residents.last().map_or(0, |r| r.id));
        if self.cache.key == key && self.cache.index.len() == key.0 {
            return;
        }
        // (a city of 300,000: all three at once, and only for those who are new when a town joins others)
        let mut c = std::mem::take(&mut self.cache);
        let known = c.key.0;
        let grown = known > 0 && known < key.0 && c.index.len() == known && self.residents[known - 1].id == c.key.2 && c.key.1 == key.1;
        let from = if grown { known } else { 0 };
        if from == 0 {
            c = Cache::default();
        }
        c.key = key;
        let list = &self.residents[from..];
        let Cache { index, homes, households, .. } = &mut c;
        crate::engine::frame_pool().scope(|s| {
            s.spawn(|_| index.extend(list.iter().enumerate().map(|(i, r)| (r.id, from + i))));
            s.spawn(|_| homes.extend(list.iter().map(|r| (r.id, r.home))));
            s.spawn(|_| {
                households.reserve(list.len() / 3);
                for (i, r) in list.iter().enumerate() {
                    households.entry(r.household).or_default().push(from + i);
                }
            });
        });
        self.cache = c;
    }

    /// Where someone is now: their body, or where the simulation has them.
    pub fn whereabouts(&self, r: &Resident, now: f64) -> [f32; 2] {
        match self.where_w.get(&r.id).and_then(|w| self.crowd.get(*w)) {
            Some(q) => q.pos,
            None => sim::position(r, &self.places, now),
        }
    }
}

/// Absolute game hours.
pub fn now_hours(e: &Engine) -> f64 {
    world_hours(e) + e.population.ahead
}

fn world_hours(e: &Engine) -> f64 {
    e.day * 24.0 + e.settings.time_of_day as f64
}

/// How far (hours) the people's time may run ahead of the world's.
const AHEAD: f64 = 0.5;

/// The people's time follows the world's clock, which can be set by hand. Put back a few minutes (pictures of 13:00, one
/// after the other) it stands still for the people, who then run ahead of the world by that much and lose it again bit by
/// bit: the alternative is to take everyone off the street. From the people's last time, how far they are ahead and
/// the world's time: their time, how far they are ahead now, and whether it is another part of the day altogether.
fn follow_clock(last: Option<f64>, ahead: f64, world: f64) -> (f64, f64, bool) {
    let Some(last) = last else { return (world, 0.0, false) };
    let passed = world + ahead - last;
    if passed > 2.0 || ahead - passed > AHEAD {
        (world, 0.0, true)
    } else if passed < 0.0 {
        (last, ahead - passed, false)
    } else {
        let ahead = (ahead - passed * 0.1).max(0.0);
        ((world + ahead).max(last), ahead, false)
    }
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
                centre: s.centre,
                size: s.size,
                angle: s.angle_deg.to_radians(),
                ..Default::default()
            };
            let o = p.outward();
            // (checked against walls and roads once the pavements are known)
            p.front = Some([p.door[0] + o[0] * 1.5, p.door[1] + o[1] * 1.5]);
            p.year = crate::architect::agent::with_plan(&p.plan, |x| x.year_or_era());
            p.mask = p.offer_bits();
            p.open = default_open(&p);
            p
        })
        .collect()
}

/// Where people of these plans go besides the buildings: bus stops and the road out of town, the fields, the squares.
fn work_outside(places: &mut Vec<Place>) {
    let station = |k: &str| k.contains("metro") || k.contains("station") && ["train", "rail", "bus", "tram"].iter().any(|w| k.contains(w));
    let trains: Vec<Place> = places
        .iter()
        .filter(|p| station(&p.kind))
        .map(|p| Place {
            // (a number of its own beside the building's)
            building: usize::MAX - 10_000 - p.building.min(1 << 20),
            kind: TRAIN_OUT.into(),
            category: "away".into(),
            label: format!("{}, out of town", p.label),
            households: 0,
            occupants: 0,
            jobs: 0,
            open: [0.0; 2],
            size: [0.0; 2],
            mask: 0,
            ..p.clone()
        })
        .collect();
    places.extend(trains);
    let plans: BTreeMap<String, String> = places.iter().map(|p| (p.plan.clone(), p.region.clone())).collect();
    for (plan, region) in plans {
        let made = crate::architect::agent::with_plan(&plan, |s| {
            let mut n = usize::MAX;
            let mut new = |kind: &str, label: &str, door: [f32; 2]| {
                // (no building has such a number; it stays the same as long as the plan does)
                n -= 1;
                Place { plan: plan.clone(), building: n, kind: kind.into(), category: "away".into(), label: label.into(), region: region.clone(), tier: "middle".into(), door, front: Some(door), year: Some(s.year_or_era()), ..Default::default() }
            };
            let mut out = vec![];
            for f in s.features.iter().filter(|f| f.kind == "bus_stop").take(40) {
                out.push(new(BUS_OUT, "Bus stop, out of town", [f.pos[0], f.pos[2]]));
            }
            // the widest road's far end
            let far = |p: &[f32; 3]| genesis::d2([p[0], p[2]], s.centre);
            let end = |r: &crate::architect::roads::Road| r.points.first().into_iter().chain(r.points.last()).max_by(|a, b| far(a).total_cmp(&far(b))).copied();
            if let Some(p) = s.roads.iter().filter_map(|r| Some((r.width_m, end(r)?))).max_by(|a, b| a.0.total_cmp(&b.0).then(far(&a.1).total_cmp(&far(&b.1)))) {
                out.push(new(ROAD_OUT, "Out of town", [p.1[0], p.1[2]]));
            }
            for f in s.fields.iter().filter(|f| f.size[0].min(f.size[1]) > 12.0).take(40) {
                let o = [-f.angle_deg.to_radians().sin(), -f.angle_deg.to_radians().cos()];
                let door = [f.centre[0] + o[0] * f.size[1] * 0.5, f.centre[1] + o[1] * f.size[1] * 0.5];
                let mut p = new(FARMLAND, "Fields", door);
                (p.centre, p.size, p.angle) = (f.centre, f.size, f.angle_deg.to_radians());
                p.mask = p.offer_bits();
                out.push(p);
            }
            for q in s.squares.iter().filter(|q| q.size[0].min(q.size[1]) > 8.0).take(2000) {
                let way = |p: [f32; 2]| s.roads.iter().map(|r| r.points.windows(2).map(|w| to_line(p, [w[0][0], w[0][2]], [w[1][0], w[1][2]])).fold(f32::MAX, f32::min) - r.width_m * 0.5).fold(f32::MAX, f32::min);
                let mut p = new(&square_kind(&q.kind), if q.kind.contains("park") || q.kind == "green" { "Small park" } else { "Square" }, q.centre);
                (p.centre, p.size, p.angle, p.door) = square_from(q.centre, q.size, q.angle_deg.to_radians(), way);
                p.front = Some(p.door);
                p.mask = p.offer_bits();
                p.open = default_open(&p);
                out.push(p);
            }
            out
        });
        places.extend(made.unwrap_or_default());
    }
}

/// The kind of place a plan's square is (one that `Place::outdoor` knows).
fn square_kind(kind: &str) -> String {
    match kind {
        k if ["park", "plaza", "square"].iter().any(|s| k.contains(s)) => k.into(),
        "green" => "park_green".into(),
        k => format!("{k}_square"),
    }
}

/// How far a point is from the line between two others.
fn to_line(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (p, a, b) = (glam::Vec2::from(p), glam::Vec2::from(a), glam::Vec2::from(b));
    let d = b - a;
    p.distance(a + d * ((p - a).dot(d) / d.length_squared().max(1e-6)).clamp(0.0, 1.0))
}

/// Centre, size, angle and way in of a square, turned so that the way in (the middle of its -z side, as a building's
/// door) is the side with the shortest way to a street.
fn square_from(centre: [f32; 2], size: [f32; 2], angle: f32, way: impl Fn([f32; 2]) -> f32) -> ([f32; 2], [f32; 2], f32, [f32; 2]) {
    let side = |k: usize| {
        let a = angle + k as f32 * std::f32::consts::FRAC_PI_2;
        let size = if k % 2 == 0 { size } else { [size[1], size[0]] };
        let l = size[1] * 0.5 - 1.0;
        (centre, size, a, [centre[0] - a.sin() * l, centre[1] - a.cos() * l])
    };
    (0..4).map(side).min_by(|a, b| way(a.3).total_cmp(&way(b.3))).unwrap()
}

/// How many come in from outside: some of those the plans count as the city's people and have no home for.
pub fn incomers(places: &[Place]) -> usize {
    let plans: std::collections::BTreeSet<&str> = places.iter().map(|p| p.plan.as_str()).collect();
    let all: u32 = plans.iter().filter_map(|p| crate::architect::agent::with_plan(p, |s| s.population)).sum();
    // (some 2.6 to a household; `occupants` of a tower are those who work there)
    let housed = places.iter().map(|p| p.households as f32 * 2.6).sum::<f32>();
    ((all as f32 - housed).max(0.0) * 0.55) as usize
}

/// Add people for these places (keeps residents of other plans).
pub fn add_population(st: &mut PopState, places: Vec<Place>, seed: u64, max: usize, now: f64) -> (usize, usize) {
    add_people(st, places, None, seed, max, 0, now)
}

/// The same with the people made already (by `genesis::populate` from the same places, ids from `first_id` 1), and with people
/// who come in from outside.
fn add_people(st: &mut PopState, places: Vec<Place>, made: Option<Vec<Resident>>, seed: u64, max: usize, incomers: usize, now: f64) -> (usize, usize) {
    // drop the old residents and places of the same plans
    let plans: std::collections::BTreeSet<String> = places.iter().map(|p| p.plan.clone()).collect();
    remove_plans(st, &plans);
    let base = st.places.len();
    let first = st.next_id.max(st.residents.iter().map(|r| r.id).max().unwrap_or(0)) + 1;
    let mut people = made.unwrap_or_else(|| genesis::populate(&places, &genesis::GenOptions { seed, max, first_id: 1, incomers }));
    for r in people.iter_mut() {
        r.id += first - 1;
        r.relations.iter_mut().for_each(|x| x.id += first - 1);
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
    index_around(&mut st.places);
    st.reach = Default::default();
    (n, st.places.len() - base)
}

fn remove_plans(st: &mut PopState, plans: &std::collections::BTreeSet<String>) {
    if plans.is_empty() {
        return;
    }
    let keep: Vec<bool> = st.places.iter().map(|p| !plans.contains(&p.plan)).collect();
    if keep.iter().all(|k| *k) {
        return; // (nobody lives there yet)
    }
    // (while the numbers of the places still mean what they did)
    town::tell(st, usize::MAX);
    st.figures.clear();
    st.starting.clear();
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
    st.cache.key = Default::default();
    st.street = Default::default();
    st.door_free.clear();
    st.leaders.clear();
    let mut i = 0;
    st.places.retain(|_| {
        i += 1;
        keep[i - 1]
    });
    index_around(&mut st.places);
    st.reach = Default::default();
}

// ------------------------------------------------------------------ per frame

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const TICK_S: f32 = 0.25;
/// remote residents are stepped this often (game hours)
const REMOTE_STEP_H: f64 = 0.5;
/// How many of the people far away are looked at in a second.
const LOOKED_AT: f32 = 100_000.0;
/// People a thread catches up with at a time.
const CHUNK: usize = 32;

/// What the tick costs: (sum of ms, frames, worst ms) since population_info was last asked.
#[derive(Default, Clone, Copy)]
pub struct Cost(f64, u32, f64);

/// The parts of a tick and the longest each took (ms) since population_info was last asked.
#[derive(Default)]
struct Parts(Vec<(&'static str, f64)>, Vec<(&'static str, f64)>);

impl Parts {
    fn note(&mut self, name: &'static str, from: std::time::Instant) -> std::time::Instant {
        let now = std::time::Instant::now();
        let ms = (now - from).as_secs_f64() * 1000.0;
        match self.0.iter_mut().find(|p| p.0 == name) {
            Some(p) => p.1 = p.1.max(ms),
            None => self.0.push((name, ms)),
        }
        // (and for the frame's profile)
        self.1.push((name, ms));
        now
    }
}

pub fn tick(e: &mut Engine, dt: f32) {
    let t = std::time::Instant::now();
    tick_all(e, dt);
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let c = &mut e.population.cost;
    *c = Cost(c.0 + ms, c.1 + 1, c.2.max(ms));
    for (name, ms) in std::mem::take(&mut e.population.parts.1) {
        e.perf.cpu(name, ms as f32);
    }
}

/// What is left of a shower `passed` seconds later, with `rain` falling now.
fn after_rain(left: f32, passed: f32, rain: f32) -> f32 {
    rain.max(left * (-passed / crate::engine::RAIN_AFTER_S).exp())
}

fn tick_all(e: &mut Engine, dt: f32) {
    if e.population.residents.is_empty() || !e.population.settings.enabled {
        if !e.population.bodies.is_empty() {
            bodies::despawn_all(e);
        }
        return;
    }
    let t = std::time::Instant::now();
    let (now, ahead, jumped) = follow_clock(e.population.clock, e.population.ahead, world_hours(e));
    e.population.ahead = ahead;
    // the clock jumped (time set by hand, a long skip): put everyone where they would be
    if jumped {
        // (the rain of hours ago keeps nobody at home: the air has dried meanwhile)
        let passed = e.population.clock.map_or(0.0, |c| (now - c).abs() * 3600.0) as f32;
        e.rain_after = after_rain(e.rain_after, passed, e.settings.rain);
        sim::RAIN.store(e.rain_after.to_bits(), std::sync::atomic::Ordering::Relaxed);
        bodies::despawn_all(e);
        e.population.rewind(now);
        e.population.settle_until = e.time + 4.0;
        e.population.put_in_line(player_xz(e));
    }
    e.population.clock = Some(now);
    e.population.recache();
    let t = e.population.parts.note("people: clock", t);
    town::tell(&mut e.population, town::TOLD);
    let t = e.population.parts.note("people: doors", t);
    if std::mem::take(&mut e.population.chosen) {
        bodies::embody(e, now);
    }
    // embodied walkers move every frame; daily life goes on a share of the people at a time, everyone within a
    // quarter of a second, so no frame carries them all
    bodies::spawn_some(e);
    let t = e.population.parts.note("people: spawn", t);
    bodies::frame(e, dt);
    let t = e.population.parts.note("people: walk", t);
    let me = player_xz(e);
    let rate = (e.clock_rate() / 3600.0) as f64;
    // (after a jump of the clock hours are to be lived through: a few people at a time then, within a frame's means)
    while !e.population.behind.is_empty() && t.elapsed().as_secs_f32() < 0.004 {
        e.population.catch_up(now, rate);
    }
    // (a city's worth of people within a second or two)
    let share = ((e.population.residents.len() as f32 * (dt / TICK_S)).ceil() as usize).min((LOOKED_AT * dt).ceil() as usize);
    let mut left = share;
    while left > 0 && t.elapsed().as_secs_f32() < 0.004 {
        let n = left.min(256);
        e.population.live_on(now, me, n, rate);
        left -= n;
    }
    let near = (e.population.reach.near.len() as f32 * (dt / TICK_S)).ceil() as usize;
    e.population.live_near(now, near, rate);
    let t = e.population.parts.note("people: live", t);
    bodies::look_out(&mut e.population, now, e.time, me, near);
    e.population.parts.note("people: look", t);
    // four times a second: what happens, who notices, the pavements, who is to be seen. One of them a frame, so that no
    // frame has them all (all at once when frames are long)
    e.population.acc += dt;
    if e.population.acc >= TICK_S {
        e.population.acc = 0.0;
        e.population.duty = 0;
    }
    let first = e.population.duty;
    let last = if dt * 5.0 > TICK_S { 4 } else { (first + 1).min(4) };
    e.population.duty = last;
    for duty in first..last {
        four_times_a_second(e, now, duty);
    }
}

fn four_times_a_second(e: &mut Engine, now: f64, duty: u8) {
    let t = std::time::Instant::now();
    match duty {
        0 => {
            sim::RAIN.store(e.settings.rain.max(e.rain_after).to_bits(), std::sync::atomic::Ordering::Relaxed);
            e.population.cold = (2.6..3.5).contains(&e.settings.season.rem_euclid(4.0)) || e.settings.snow > 0.1;
            bodies::sync(e, now);
            let t = e.population.parts.note("people: arrivals", t);
            if e.population.settings.events {
                events_tick(e, now);
            }
            e.population.parts.note("people: events", t);
        }
        1 => {
            mind_tick(e, now);
            e.population.parts.note("people: mind", t);
        }
        2 => {
            town::Town::refresh(e);
            e.population.parts.note("people: pavements", t);
        }
        _ => {
            bodies::choose(e, now);
            e.population.parts.note("people: choose", t);
        }
    }
}

/// Is anything of this person to be seen from where the player is (`me`)?
fn in_reach(r: &Resident, places: &[Place], place_near: &[bool], now: f64, me: P2, far: f32) -> bool {
    if r.trip.is_none() && r.spot.is_none() {
        return place_near.get(r.at.unwrap_or(r.home)).copied().unwrap_or(false);
    }
    genesis::d2(sim::position(r, places, now), me) < far * far
}

/// Live one person from `last` to `now`. True when they set off or arrived.
#[allow(clippy::too_many_arguments)]
fn live_one(r: &mut Resident, last: &mut f64, due: &mut f64, places: &[Place], homes: &Lookup<u32, usize>, embodied: bool, seed: u64, now: f64) -> bool {
    if now <= *last {
        *last = now;
        *due = now;
        return false;
    }
    // long gaps are lived through in steps so that needs and plans keep up, from one thing they do to the next:
    // so whoever set off a few minutes ago is on the way now
    let mut t = *last;
    let mut moved = false;
    while t < now {
        let next = r.trip.as_ref().map_or(r.until, |x| x.arrive);
        let h = (now - t).min((next - t).clamp(0.02, 0.5));
        t = if now - t - h < 1e-9 { now } else { t + h };
        moved |= sim::step(r, places, homes, t, h as f32, embodied, seed);
    }
    *last = now;
    *due = r.trip.as_ref().map_or(r.until, |x| x.arrive).min(now + REMOTE_STEP_H);
    moved
}

impl PopState {
    /// Go back a few hours and live them again, so that at `now` people are where such a day would have them.
    fn rewind(&mut self, now: f64) {
        use rayon::prelude::*;
        let from = now - 3.0;
        let back = |(r, l): (&mut Resident, &mut f64)| {
            r.trip = None;
            r.walk = None;
            r.with = None;
            r.spot = None;
            if !matches!(r.status, Status::Arrested | Status::Dead) {
                r.at = Some(r.home);
                r.activity = Activity::Home;
                // as rested and fed as such an hour finds them, however often the clock has been moved
                let (day, hour) = ((from / 24.0).floor() as i64, from.rem_euclid(24.0) as f32);
                let [bed, wake] = sim::sleep_window_on(r, day, hour);
                let since = |h: f32| (hour - h).rem_euclid(24.0);
                let e = if sim::in_window(hour, [bed, wake]) { 0.4 + 0.135 * since(bed) } else { 1.0 - 0.037 * since(wake) };
                r.needs.energy = e.clamp(0.1, 1.0);
                r.needs.hunger = r.needs.hunger.min(0.2 + 0.4 * sim::quirk(r.id, 62));
            }
            // (nights in the middle of the past: whoever would be at work since long goes there first)
            r.until = from + sim::quirk(r.id, 61) as f64 * 0.5;
            *l = from;
        };
        crate::engine::frame_pool().install(|| self.residents.par_iter_mut().zip(self.last.par_iter_mut()).with_min_len(2048).for_each(back));
        self.street = Default::default();
        self.door_free.clear();
        self.leaders.clear();
        self.cursor = 0;
        self.reach.due.fill(f64::MIN);
        self.reach.quiet.fill(0.0);
    }

    /// New people have been here all day: where they are now comes from living the last hours.
    fn move_in(&mut self, now: f64, me: P2) {
        self.clock = Some(now);
        self.fit();
        self.rewind(now);
        self.put_in_line(me);
    }

    /// After a jump of the clock: those who live near the player are the first to be lived up to now.
    fn put_in_line(&mut self, me: P2) {
        let far = |c: &[Resident]| {
            let d = |p: usize| self.places.get(p).map_or(f32::MAX, |p| genesis::d2(p.door, me));
            c.iter().step_by(CHUNK / 8).map(|r| d(r.home).min(r.workplace.map_or(f32::MAX, d))).fold(f32::MAX, f32::min)
        };
        let mut l: Vec<(f32, u32)> = self.residents.chunks(CHUNK).enumerate().map(|(k, c)| (far(c), k as u32)).collect();
        l.sort_by(|a, b| b.0.total_cmp(&a.0));
        self.behind = l.into_iter().map(|x| x.1).collect();
        self.reach.stale = true;
    }

    /// Who is near, for everyone at once, when the camera or the clock has jumped: a share a frame takes seconds to
    /// come round to the last of a big city, and the street fills that much later.
    fn look_anew(&mut self, now: f64, me: P2) {
        use rayon::prelude::*;
        let (residents, places, place_near, far) = (&self.residents, &self.places, &self.reach.place_near, self.reach_m());
        let is_near: Vec<bool> = crate::engine::frame_pool().install(|| residents.par_iter().with_min_len(4096).map(|r| in_reach(r, places, place_near, now, me, far)).collect());
        for (i, near) in is_near.iter().enumerate() {
            if *near != self.reach.is_near[i] {
                self.reach.quiet[i] = 0.0;
            }
        }
        self.reach.near = (0..is_near.len()).filter(|i| is_near[*i]).map(|i| i as u32).collect();
        self.reach.is_near = is_near;
        self.reach.stale = false;
    }

    /// Live the next few chunks of `behind` up to now, on all the frame's threads.
    fn catch_up(&mut self, now: f64, rate: f64) {
        use rayon::prelude::*;
        self.fit();
        self.recache();
        let from = self.behind.len().saturating_sub(16);
        let mut now_: Vec<u32> = self.behind.split_off(from);
        now_.sort_unstable();
        let (places, homes, bodies, seed) = (&self.places, &self.cache.homes, &self.bodies, self.seed);
        let mut work = vec![];
        let mut want = now_.iter().peekable();
        for (k, ((r, l), d)) in self.residents.chunks_mut(CHUNK).zip(self.last.chunks_mut(CHUNK)).zip(self.reach.due.chunks_mut(CHUNK)).enumerate() {
            if want.peek() == Some(&&(k as u32)) {
                want.next();
                work.push((k, r, l, d));
            }
        }
        let gone: Vec<Vec<usize>> = crate::engine::frame_pool().install(|| {
            work.into_par_iter()
                .map(|(k, r, l, d)| {
                    let mut out = vec![];
                    for (j, ((r, l), d)) in r.iter_mut().zip(l).zip(d).enumerate() {
                        if live_one(r, l, d, places, homes, bodies.contains_key(&r.id), seed, now) {
                            out.push(k * CHUNK + j);
                        }
                    }
                    out
                })
                .collect()
        });
        // (whoever was asked what shows of them before their day was caught up is somewhere else now: ask again)
        for k in now_ {
            let from = k as usize * CHUNK;
            let to = (from + CHUNK).min(self.reach.quiet.len());
            self.reach.quiet[from.min(to)..to].fill(0.0);
        }
        for i in gone.into_iter().flatten() {
            self.off_they_go(i, now, rate);
        }
    }

    /// The lists beside `residents` are as long as it.
    fn fit(&mut self) {
        let n = self.residents.len();
        if self.last.len() != n {
            self.last = vec![self.clock.unwrap_or(0.0); n];
        }
        if self.reach.due.len() != n {
            self.reach = Reach { is_near: vec![false; n], due: vec![f64::MIN; n], quiet: vec![0.0; n], at: [f32::MAX; 2], ..Default::default() };
        }
    }

    /// How far off people are looked at all the time.
    fn reach_m(&self) -> f32 {
        self.settings.far_m.max(self.settings.near_m)
    }

    fn in_reach(&self, r: &Resident, now: f64, me: P2) -> bool {
        in_reach(r, &self.places, &self.reach.place_near, now, me, self.reach_m())
    }

    /// Step the next `share` residents through the time since they were last looked at. `rate`: game hours that
    /// pass in a real second.
    pub fn live_on(&mut self, now: f64, me: [f32; 2], share: usize, rate: f64) {
        let n = self.residents.len();
        if n == 0 {
            return;
        }
        self.fit();
        self.recache();
        let moved = genesis::d2(self.reach.at, me);
        if moved > 20.0 * 20.0 || self.reach.place_near.len() != self.places.len() {
            let r2 = (self.settings.far_m.max(self.settings.near_m) + 30.0).powi(2);
            self.reach.at = me;
            self.reach.place_near = self.places.iter().map(|p| genesis::d2(p.front(), me) < r2).collect();
        }
        if moved > 150.0 * 150.0 || self.reach.stale && self.behind.is_empty() {
            self.look_anew(now, me);
        }
        for _ in 0..share.min(n) {
            self.cursor = if self.cursor + 1 >= n { 0 } else { self.cursor + 1 };
            let i = self.cursor;
            if now >= self.reach.due[i] || self.reach.is_near[i] {
                self.live(i, now, rate);
            }
            let near = self.in_reach(&self.residents[i], now, me);
            if near != self.reach.is_near[i] {
                self.reach.is_near[i] = near;
                self.reach.quiet[i] = 0.0;
                if near {
                    self.reach.near.push(i as u32);
                } else if let Some(k) = self.reach.near.iter().position(|x| *x == i as u32) {
                    self.reach.near.swap_remove(k);
                }
            }
        }
    }

    /// The same for the next few of those near the player.
    fn live_near(&mut self, now: f64, share: usize, rate: f64) {
        let n = self.reach.near.len();
        let share = share.min(n);
        if share == 0 {
            return;
        }
        let t = std::time::Instant::now();
        let from = (self.reach.cursor + 1) % n;
        self.reach.cursor = (from + share - 1) % n;
        // (nearly all of them sit indoors until their time comes: thousands to look at for the few who move)
        let (residents, due, near) = (&self.residents, &self.reach.due, &self.reach.near);
        let moves = |k: usize| {
            let i = near[(from + k) % n] as usize;
            (now >= due[i] || residents[i].trip.is_some() || residents[i].spot.is_some()).then_some((k, i))
        };
        let list: Vec<(usize, usize)> = if share < 2048 {
            (0..share).filter_map(moves).collect()
        } else {
            use rayon::prelude::*;
            crate::engine::frame_pool().install(|| (0..share).into_par_iter().with_min_len(1024).filter_map(moves).collect())
        };
        for (done, (k, i)) in list.into_iter().enumerate() {
            // (when many are due at once the rest have their turn in the next frames)
            if done % 16 == 15 && t.elapsed().as_secs_f32() > 0.003 {
                self.reach.cursor = (from + k + n - 1) % n;
                break;
            }
            self.live(i, now, rate);
        }
    }

    fn live(&mut self, i: usize, now: f64, rate: f64) {
        let r = &mut self.residents[i];
        let (until, act) = (r.until, r.activity);
        let embodied = self.bodies.contains_key(&r.id);
        let moved = live_one(r, &mut self.last[i], &mut self.reach.due[i], &self.places, &self.cache.homes, embodied, self.seed, now);
        if moved || r.until != until || r.activity != act {
            self.reach.quiet[i] = 0.0;
        }
        if moved || r.trip.is_none() && r.with.is_none() {
            self.off_they_go(i, now, rate);
        }
    }

    fn off_they_go(&mut self, i: usize, now: f64, rate: f64) {
        let r = &self.residents[i];
        if r.trip.is_none() {
            self.leaders.remove(&r.id);
        } else {
            self.leave_together(i, now);
            self.door_flow(i, now, rate);
        }
    }

    /// Family who have time come along (and small children never go out alone).
    fn leave_together(&mut self, i: usize, now: f64) {
        let r = &self.residents[i];
        let Some(t) = r.trip.clone() else { return };
        if r.with.is_some() || r.spot.is_some() || t.start < now - 0.05 {
            return;
        }
        let going_out = matches!(r.activity, Activity::Shopping | Activity::Eat | Activity::Leisure | Activity::Socialise | Activity::Worship);
        let small = r.age < 10.0;
        if !going_out && !(small && r.activity == Activity::School) || r.at == Some(r.home) {
            return;
        }
        let home = self.places[r.home].front();
        if genesis::d2(t.from, home) > 4.0 {
            return;
        }
        let (id, until, act, at, age) = (r.id, r.until, r.activity, r.at, r.age);
        let Some(kin) = self.cache.households.get(&r.household).cloned() else { return };
        let mut rng = genesis::Rng::new(genesis::Rng::mix(id as u64, (now * 60.0) as u64));
        let mut n = 0;
        // whom the others keep level with: the grown-up
        let mut lead = id;
        for k in kin {
            let o = &self.residents[k];
            if k == i || n >= 3 || o.trip.is_some() || o.spot.is_some() || o.at != Some(o.home) || o.activity != Activity::Home || o.status != Status::Ok || o.age < 2.0 {
                continue;
            }
            let adult = o.age >= 18.0;
            let come = if small && !adult {
                o.age >= 10.0 && lead == id
            } else if small {
                lead == id
            } else if o.age < 10.0 && age >= 18.0 {
                rng.chance(0.75)
            } else {
                going_out && rng.chance(0.35 + 0.25 * o.personality.extraversion)
            };
            if !come {
                continue;
            }
            // a parent only takes a child to school and is off again; the rest stay as long as the first does
            let (a, u) = if act == Activity::School { (Activity::Errand, t.arrive + 0.05) } else { (act, until) };
            if small && lead == id && o.age >= 10.0 {
                lead = o.id;
            }
            let o = &mut self.residents[k];
            o.trip = Some(t.clone());
            o.walk = None;
            o.at = at;
            o.activity = a;
            o.until = u;
            o.with = Some(id);
            if let Some(q) = self.reach.quiet.get_mut(k) {
                *q = 0.0;
            }
            n += 1;
        }
        if n > 0 {
            self.leaders.insert(id);
        }
    }

    /// People come out of a door one after the other.
    fn door_flow(&mut self, i: usize, now: f64, rate: f64) {
        let r = &mut self.residents[i];
        let Some(t) = r.trip.as_mut().filter(|t| t.start >= now - 0.02 && !t.hurry && r.spot.is_none()) else { return };
        let Some(p) = self.town.place_at(t.from) else { return };
        let free = self.door_free.entry(p).or_insert(0.0);
        let start = t.start.max(*free);
        // (never held up by more than a few minutes: a big building has more than one way out)
        let start = start.min(t.start + 0.08);
        *free = start + rate.max(1.0 / 3600.0) * (0.8 + 2.2 * sim::quirk(r.id, (now * 30.0) as u64) as f64);
        t.arrive += start - t.start;
        t.start = start;
        let (id, start, arrive) = (r.id, t.start, t.arrive);
        if self.leaders.contains(&id)
            && let Some(kin) = self.cache.households.get(&r.household)
        {
            for k in kin {
                let o = &mut self.residents[*k];
                if o.with == Some(id) && let Some(t) = o.trip.as_mut() {
                    (t.start, t.arrive) = (start, arrive);
                }
            }
        }
    }

    /// Who could come and see something at `at`: awake, free, on foot or indoors nearby; nearest first.
    fn onlookers(&self, at: [f32; 2], reach: f32, now: f64) -> Vec<usize> {
        use rayon::prelude::*;
        let (places, where_w, crowd) = (&self.places, &self.where_w, &self.crowd);
        let spot = |r: &Resident| where_w.get(&r.id).and_then(|w| crowd.get(*w)).map_or_else(|| sim::position(r, places, now), |q| q.pos);
        let residents = &self.residents;
        let pick = || {
            residents
            .par_iter()
            .enumerate()
            .with_min_len(4096)
            .filter(|(_, r)| r.status == Status::Ok && r.age >= 5.0 && !matches!(r.activity, Activity::Sleep | Activity::React | Activity::School) && !r.trip.as_ref().is_some_and(|t| t.by_car && t.start <= now))
            .filter(|(_, r)| r.activity != Activity::Work || bodies::outside(r, now))
            .map(|(i, r)| (genesis::d2(spot(r), at), i))
            .filter(|x| x.0 < reach * reach)
            .collect()
        };
        let mut l: Vec<(f32, usize)> = crate::engine::frame_pool().install(pick);
        l.sort_by(|a, b| a.0.total_cmp(&b.0));
        l.into_iter().map(|x| x.1).collect()
    }

    /// Open ground for something that draws a crowd, near `at`.
    fn stage(&self, at: [f32; 2], place: Option<usize>, crowd: usize) -> [f32; 2] {
        let Some(net) = &self.town.net else { return at };
        let from = match place.map(|p| &self.places[p]) {
            Some(p) if p.outdoor() && p.size != [0.0; 2] => p.centre,
            Some(p) => p.front(),
            None => at,
        };
        net.open_area(from, 2.5 + (crowd as f32).sqrt() * 0.75, 70.0)
    }
}

/// Start, pulse and end city events; send emergency services.
fn events_tick(e: &mut Engine, now: f64) {
    let hour_slot = now.floor() as i64;
    if e.population.event_hour != Some(hour_slot) {
        e.population.event_hour = Some(hour_slot);
        let rain = e.settings.rain.max(e.rain_after);
        let st = &mut e.population;
        let mut id = st.event_id;
        let ctx = events::Ctx { places: &st.places, residents: &st.residents, now, rain, seed: st.seed, rate: st.settings.event_rate, active: &st.events };
        let new = events::roll(&ctx, &mut id);
        st.event_id = id;
        st.starting.extend(new);
    }
    // (each calls people together from all over town: not more than one in a frame)
    if let Some(ev) = e.population.starting.pop_front() {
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
    st.recache();
    match ev.kind.as_str() {
        "argument" => {
            if let [a, b] = ev.people[..] {
                let idx = [a, b].map(|x| st.cache.index.get(&x).copied());
                for (i, y) in [(idx[0], b), (idx[1], a)] {
                    if let Some(i) = i {
                        let r = &mut st.residents[i];
                        r.mood.anger = (r.mood.anger + 0.45).min(1.0);
                        match r.relations.iter_mut().find(|q| q.id == y) {
                            Some(q) => q.affinity = (q.affinity - 0.25).max(-1.0),
                            None => r.relations.push(Relation { id: y, kind: "rival".into(), affinity: -0.3 }),
                        }
                    }
                }
                // they have it out in the open, face to face
                ev.at = st.stage(ev.at, None, 4);
                for (k, x) in [a, b].into_iter().enumerate() {
                    if let Some(i) = idx[k] {
                        let s = if k == 0 { 0.45 } else { -0.45 };
                        let spot = [ev.at[0] + s, ev.at[1]];
                        st.street.leave(x);
                        sim::go_to_spot(&mut st.residents[i], &st.places, now, spot, false, ev.end);
                        st.street.stands.insert(x, street::Stand::new(street::Stance::Argue, spot, [ev.at[0] - s, ev.at[1]]));
                    }
                }
            }
        }
        "performance" => {
            // those who are about stop and watch: the more people there are, the bigger the ring
            let around = st.onlookers(ev.at, 160.0, now);
            let keen: Vec<usize> = around.iter().copied().filter(|&i| sim::quirk(st.residents[i].id, 7000 + ev.id as u64) < 0.35 + st.residents[i].personality.extraversion * 0.5).collect();
            let acts = if ev.label.contains("trio") || ev.label.contains("crew") { 3 } else { 1 };
            let at = st.stage(ev.at, ev.place, keen.len().min(40));
            ev.at = at;
            let mut who: Vec<usize> = keen.iter().copied().filter(|&i| (16.0..60.0).contains(&st.residents[i].age)).take(acts).collect();
            let audience: Vec<usize> = keen.iter().copied().filter(|i| !who.contains(i)).take(40).collect();
            // the act looks at the middle of its audience: away from the nearest wall
            let facing = sim::quirk(ev.id, 71) * std::f32::consts::TAU;
            for (k, &i) in who.iter().enumerate() {
                let side = (k as f32 - (acts as f32 - 1.0) * 0.5) * 1.3;
                let spot = [at[0] + facing.cos() * side, at[1] - facing.sin() * side];
                let r = &mut st.residents[i];
                st.street.leave(r.id);
                sim::go_to_spot(r, &st.places, now, spot, false, ev.end);
                st.street.stands.insert(r.id, street::Stand::new(street::Stance::Dance, spot, [spot[0] + facing.sin() * 5.0, spot[1] + facing.cos() * 5.0]));
            }
            ev.people = who.drain(..).map(|i| st.residents[i].id).collect();
            let came = bodies::gather(st, &audience, at, 2.8, 4.4, facing, street::Stance::Cheer, now, ev.end);
            ev.people.extend(came);
        }
        "match" | "celebration" | "fireworks" => {
            // fans and revellers go, if they are free
            let pl = ev.place.unwrap_or(0);
            let places = std::mem::take(&mut st.places);
            let mut going = vec![];
            let mut rng = genesis::Rng::new(genesis::Rng::mix(st.seed, ev.id as u64));
            let cap = if ev.kind == "match" { 250 } else { 400 };
            // (the fans of a match are named already: no need to go through the whole city for them)
            let named: Vec<usize> = ev.people.iter().filter_map(|x| st.cache.index.get(x).copied()).collect();
            let all = if ev.kind == "match" { 0 } else { st.residents.len() };
            for i in named.into_iter().filter(|_| all == 0).chain(0..all) {
                let r = &mut st.residents[i];
                if going.len() >= cap {
                    break;
                }
                let free = matches!(r.activity, Activity::Home | Activity::Leisure | Activity::Socialise | Activity::Shopping) && r.status == Status::Ok && !(r.age < 12.0 && ev.kind == "fireworks");
                let keen = if ev.kind == "match" { true } else { rng.chance(0.15 + r.personality.extraversion * 0.4) };
                if free && keen && genesis::d2(places[r.home].door, ev.at) < 3000.0 * 3000.0 {
                    sim::send_to_place(r, &places, now, pl, Activity::Leisure, ev.end);
                    going.push(r.id);
                }
            }
            st.places = places;
            // those close by stand round it; the rest make their way to the place
            let near: Vec<usize> = st.onlookers(ev.at, 250.0, now).into_iter().filter(|&i| st.residents[i].activity != Activity::Leisure || going.contains(&st.residents[i].id)).take(if ev.kind == "match" { 60 } else { 90 }).collect();
            ev.at = st.stage(ev.at, ev.place, near.len());
            let ring = if ev.kind == "match" { 12.0 } else { 4.0 };
            for id in bodies::gather(st, &near, ev.at, ring, 6.0, 0.0, street::Stance::Cheer, now, ev.end) {
                if !going.contains(&id) {
                    going.push(id);
                }
            }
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
            use rayon::prelude::*;
            let residents = &mut st.residents;
            crate::engine::frame_pool().install(|| {
                residents.par_iter_mut().with_min_len(4096).for_each(|r| {
                    if r.trip.is_none() && r.at.is_some_and(|p| places[p].outdoor()) && matches!(r.activity, Activity::Leisure | Activity::Socialise) {
                        r.until = now;
                    }
                });
            });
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
    // round the spot, not on top of one another
    let net = st.town.net.clone();
    let spots = net.map(|n| street::ring(&n, at, 0.0, 6.0, 1.9, picks.len(), &[])).unwrap_or_default();
    let places = std::mem::take(&mut st.places);
    let mut who = vec![];
    for (k, (i, dist)) in picks.iter().enumerate() {
        let r = &mut st.residents[*i];
        let spot = spots.get(k).copied().unwrap_or_else(|| mind::short_of(sim::position(r, &places, now), at, 3.0));
        st.street.leave(r.id);
        let stance = if matches!(r.occupation.as_str(), "nurse" | "doctor" | "orderly") { street::Stance::Work } else if k % 2 == 0 { street::Stance::Watch } else { street::Stance::Report };
        st.street.stands.insert(r.id, street::Stand::new(stance, spot, at));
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
        let near: Vec<[f32; 2]> = e.population.crowd.iter().map(|q| q.pos).filter(|p| genesis::d2(*p, me) < 64.0).collect();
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
    // compass heading of everyone with a body
    let facing: HashMap<u32, f32> = if new.is_empty() { HashMap::new() } else { e.population.crowd.iter().map(|q| (q.id, std::f32::consts::PI - q.yaw)).collect() };
    let real = (e.clock_rate() / 3600.0) as f64;
    let time = e.time;
    for s in new {
        let mut tally: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut reports = vec![];
        let reach = s.radius.max(60.0);
        let seed = e.population.seed;
        let st = &mut e.population;
        let places = std::mem::take(&mut st.places);
        let net = st.town.net.clone();
        let threat = mind::meaning(&s.kind).0;
        // where those who stop to look will stand, handed out nearest first
        let mut watchers: Vec<(f32, usize, bool)> = vec![];
        // (a whole city looked through on all threads; few are near enough)
        let near: Vec<usize> = {
            use rayon::prelude::*;
            let (residents, where_w, crowd, places, r2) = (&st.residents, &st.where_w, &st.crowd, &places, reach * reach);
            let there = |r: &Resident| {
                let pos = where_w.get(&r.id).and_then(|w| crowd.get(*w)).map_or_else(|| sim::position(r, places, now), |q| q.pos);
                genesis::d2(pos, s.at) <= r2
            };
            crate::engine::frame_pool().install(|| residents.par_iter().enumerate().with_min_len(4096).filter(|(_, r)| there(r)).map(|(i, _)| i).collect())
        };
        for i in near {
            let r = &st.residents[i];
            if !matches!(r.status, Status::Ok | Status::Injured) || sim::gone_to_work(r, &places) {
                continue;
            }
            let pos = match st.where_w.get(&r.id).and_then(|w| st.crowd.get(*w)) {
                Some(q) => q.pos,
                None => sim::position(r, &places, now),
            };
            let dist2 = genesis::d2(pos, s.at);
            if dist2 > reach * reach {
                continue;
            }
            // those already there for it carry on
            if threat == 0.0 && st.street.stands.get(&r.id).and_then(|x| x.look).is_some_and(|l| genesis::d2(l, s.at) < 36.0) && r.activity == Activity::React {
                continue;
            }
            let indoors = !bodies::outside(r, now);
            let k = mind::perceive(pos, facing.get(&r.id).copied(), indoors, night, &s);
            if k < 0.05 {
                continue;
            }
            *tally.entry("perceived").or_default() += 1;
            let r = &mut st.residents[i];
            mind::feel(r, &s, k, day, hour);
            let mut rng = genesis::Rng::new(genesis::Rng::mix(genesis::Rng::mix(seed, r.id as u64), (s.time * 3600.0) as u64));
            let (reaction, report) = mind::choose(r, &s, k, &mut rng);
            if report {
                reports.push(json!({"resident": r.id, "name": r.name, "kind": s.kind, "at": s.at, "by": s.by}));
            }
            let (id, nerves, brave) = (r.id, r.personality.neuroticism, r.personality.openness);
            if indoors {
                // stay in and keep away from the windows; the curious come to the door
                if reaction == mind::Reaction::Flee {
                    if r.trip.is_none() || r.trip.as_ref().is_some_and(|t| t.start > now) {
                        r.trip = None;
                        r.walk = None;
                        r.until = r.until.max(now + 0.4);
                    }
                    *tally.entry(reaction.name()).or_default() += 1;
                } else if matches!(reaction, mind::Reaction::Watch | mind::Reaction::Enjoy) && dist2 < 70.0 * 70.0 && r.activity != Activity::Sleep && r.activity != Activity::Work && brave > 0.45 {
                    watchers.push((dist2, i, reaction == mind::Reaction::Enjoy));
                }
                continue;
            }
            if s.kind == "bumped" || s.kind == "shove" {
                if dist2 < 1.3 * 1.3 {
                    bodies::stumble(st, id, time, s.at);
                    *tally.entry("stumble").or_default() += 1;
                }
                continue;
            }
            // the sound takes its time to them, and they take theirs
            let delay = dist2.sqrt() / 340.0 + 0.12 + 0.35 * rng.f();
            match reaction {
                mind::Reaction::Flee => {
                    // the most fearful a little way off freeze and crouch where they are; most run, each their own way
                    let far = dist2 > 35.0 * 35.0;
                    st.street.leave(id);
                    if nerves > 0.8 && far && rng.chance(0.5) {
                        let p = net.as_ref().and_then(|n| n.open_spot(pos, 4.0, &[], 0.0, 0.0)).unwrap_or(pos);
                        let r = &mut st.residents[i];
                        sim::go_to_spot(r, &places, now, p, true, now + (40.0 + 40.0 * rng.f() as f64) * real.max(1.0 / 3600.0));
                        st.street.stands.insert(id, street::Stand::new(street::Stance::Cower, p, s.at));
                        *tally.entry("cower").or_default() += 1;
                    } else {
                        let run = 60.0 + 60.0 * k + 30.0 * rng.f();
                        let to = match &net {
                            Some(n) => n.open_spot(n.flee_to(pos, s.at, run, rng.f()), 8.0, &st.street.stands.values().map(|x| x.at).filter(|p| genesis::d2(*p, pos) < 200.0 * 200.0).collect::<Vec<_>>(), 1.2, rng.f() * 6.0).unwrap_or_else(|| mind::away(pos, s.at, run)),
                            None => mind::away(pos, s.at, run),
                        };
                        let r = &mut st.residents[i];
                        sim::go_to_spot(r, &places, now, to, true, now + 0.3);
                        let end = if nerves > 0.6 { street::Stance::Cower } else if report { street::Stance::Report } else { street::Stance::Watch };
                        st.street.stands.insert(id, street::Stand::new(end, to, s.at));
                        *tally.entry(reaction.name()).or_default() += 1;
                    }
                    bodies::startle(st, id, time, delay, 0.35 + 0.5 * rng.f(), s.at, threat > 0.8);
                    continue;
                }
                mind::Reaction::Help => {
                    let to = net.as_ref().and_then(|n| street::ring(n, s.at, street::yaw_to(s.at, pos), 2.0, 1.6, 1, &st.street.stands.values().map(|x| x.at).collect::<Vec<_>>()).first().copied()).unwrap_or(mind::short_of(pos, s.at, 1.8));
                    st.street.leave(id);
                    sim::go_to_spot(&mut st.residents[i], &places, now, to, true, now + 0.35);
                    st.street.stands.insert(id, street::Stand::new(if rng.chance(0.6) { street::Stance::Work } else { street::Stance::Report }, to, s.at));
                    bodies::startle(st, id, time, delay, 0.4, s.at, false);
                }
                mind::Reaction::Watch if dist2 < 90.0 * 90.0 => {
                    watchers.push((dist2, i, false));
                    bodies::startle(st, id, time, delay, 0.8 + rng.f(), s.at, false);
                    continue;
                }
                mind::Reaction::Enjoy => {
                    watchers.push((dist2, i, true));
                    continue;
                }
                // even those who carry on turn to look at a loud noise
                _ => {
                    if k > 0.25 && threat > 0.1 {
                        bodies::startle(st, id, time, delay, 0.7 + rng.f(), s.at, false);
                    }
                }
            }
            *tally.entry(reaction.name()).or_default() += 1;
        }
        // rings of onlookers: close round a show, well back from trouble
        st.places = places;
        watchers.sort_by(|a, b| a.0.total_cmp(&b.0));
        for joy in [true, false] {
            let who: Vec<usize> = watchers.iter().filter(|w| w.2 == joy).map(|w| w.1).take(60).collect();
            if who.is_empty() {
                continue;
            }
            let first = if joy { 3.0 } else { 7.0 + 10.0 * threat };
            let until = now + if joy { 0.3 } else { 0.14 };
            let came = bodies::gather(st, &who, s.at, first, 6.0, sim::quirk(who[0] as u32, 5) * 6.0, if joy { street::Stance::Cheer } else { street::Stance::Watch }, now, until);
            if !came.is_empty() {
                *tally.entry(if joy { "enjoy" } else { "watch" }).or_default() += came.len();
            }
        }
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
    // (about once a minute of game time, and only where there is news: copying a memory costs more than the talk)
    let since = now - st.gossip_clock.unwrap_or(now);
    if st.gossip_clock.is_none() || !(0.0..0.02).contains(&since) {
        st.gossip_clock = Some(now);
        let dt_h = since.clamp(0.0, 1.0) as f32;
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let talking: Vec<(usize, usize)> = {
            use rayon::prelude::*;
            let residents = &st.residents;
            let at = |(i, r): (usize, &Resident)| (r.activity == Activity::Socialise && r.trip.is_none()).then_some(r.at?).map(|p| (p, i));
            crate::engine::frame_pool().install(|| residents.par_iter().enumerate().with_min_len(4096).filter_map(at).collect())
        };
        for (p, i) in talking {
            groups.entry(p).or_default().push(i);
        }
        for g in groups.values().filter(|_| dt_h > 0.0) {
            for a in g.iter().take(6) {
                if !st.residents[*a].memory.iter().any(|m| m.who == "player") {
                    continue;
                }
                let teller = st.residents[*a].clone();
                for b in g.iter().take(6) {
                    if a != b {
                        mind::gossip(&teller, &mut st.residents[*b], dt_h);
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ save / load

/// More people than this who came by themselves (city_life.rs) are not written out: they are made again from the plans,
/// with what the player changed about them.
const WRITTEN_OUT: usize = 4000;

pub fn save(e: &Engine) -> Value {
    let st = &e.population;
    if st.residents.is_empty() {
        return Value::Null;
    }
    let theirs: std::collections::HashSet<&str> = e.city_life.groups.iter().flat_map(|g| g.plans.iter().map(|p| p.as_str())).collect();
    if st.residents.len() > WRITTEN_OUT && st.places.iter().all(|p| theirs.contains(p.plan.as_str())) {
        // (by home and name: the towns may get their people in another order next time)
        let mut changed = vec![];
        for r in &st.residents {
            if r.opinion_of_player != 0.0 || r.status != Status::Ok || r.memory.iter().any(|m| m.who == "player") {
                let h = &st.places[r.home];
                changed.push(json!({"plan": h.plan, "building": h.building, "name": r.name, "opinion": r.opinion_of_player, "status": r.status, "memory": r.memory, "money": r.money}));
            }
        }
        return json!({"settings": st.settings, "seed": st.seed, "made_again": true, "changed": changed});
    }
    json!({"settings": st.settings, "seed": st.seed, "next_id": st.next_id, "places": st.places, "residents": st.residents})
}

pub fn load(e: &mut Engine, v: &Value) -> Result<(), String> {
    bodies::despawn_all(e);
    let now = world_hours(e);
    // (nothing of the people before stays: their events, what they saw, who was about to step out)
    let old = std::mem::take(&mut e.population);
    let st = &mut e.population;
    (st.wardrobe, st.event_seq) = (old.wardrobe, old.event_seq);
    if v.is_null() {
        return Ok(());
    }
    if let Some(s) = v.get("settings") {
        st.settings = serde_json::from_value(s.clone()).map_err(|er| format!("population settings: {er}"))?;
    }
    if v.get("made_again").is_some() {
        st.seed = v.get("seed").and_then(|x| x.as_u64()).unwrap_or(1);
        e.city_life.changed = v.get("changed").cloned();
        return Ok(());
    }
    st.places = serde_json::from_value(v.get("places").cloned().unwrap_or(json!([]))).map_err(|er| format!("population places: {er}"))?;
    st.residents = serde_json::from_value(v.get("residents").cloned().unwrap_or(json!([]))).map_err(|er| format!("population residents: {er}"))?;
    let n = st.places.len();
    st.residents.retain(|r| r.home < n && r.workplace.is_none_or(|w| w < n) && r.at.is_none_or(|w| w < n));
    st.seed = v.get("seed").and_then(|x| x.as_u64()).unwrap_or(1);
    st.next_id = v.get("next_id").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    st.last = vec![now; st.residents.len()];
    st.clock = Some(now);
    st.cache = Default::default();
    st.town = Default::default();
    st.street = Default::default();
    st.door_free.clear();
    st.leaders.clear();
    st.no_room.clear();
    st.starting.clear();
    st.boarded.clear();
    st.to_door.clear();
    st.bus_riders = 0;
    st.settle_until = e.time + 4.0;
    Ok(())
}

// ------------------------------------------------------------------ people who come by themselves (city_life.rs)

/// Where the people of a town or city live and work, and how many come in from elsewhere.
pub fn places_of(name: &str) -> (Vec<Place>, usize) {
    let mut places = places_from_plans(Some(name));
    work_outside(&mut places);
    let n = incomers(&places);
    (places, n)
}

/// People made by `genesis::populate` for these places move in, and have been about their day for hours.
pub fn settle(e: &mut Engine, places: Vec<Place>, people: Vec<Resident>, seed: u64) {
    let now = now_hours(e);
    add_people(&mut e.population, places, Some(people), seed, 0, 0, now);
    e.population.move_in(now, player_xz(e));
    e.population.settle_until = e.time + 4.0;
}

/// While a world with towns loads: have the first bodies made for the people who will live there.
pub fn dress_ahead(e: &mut Engine) {
    let s = &e.population.settings;
    if s.enabled && s.mesh == "generated" && e.settings.city_life && e.settings.world_year >= 1960.0 && crate::city_life::any_town() {
        e.population.wardrobe.open(&mut e.anims);
    }
}

/// The camera was put somewhere else, or the clock, and a picture is about to be taken: the people of the place come at
/// once instead of over the next seconds.
pub fn arrive(e: &mut Engine) {
    let st = &e.population;
    let jumped = follow_clock(st.clock, st.ahead, world_hours(e)).2;
    if st.residents.is_empty() || !st.settings.enabled || !jumped && e.time >= st.settle_until && genesis::d2(st.chosen_at, player_xz(e)) < 40.0 * 40.0 {
        return;
    }
    let t = std::time::Instant::now();
    e.population.settle_until = e.time + 4.0;
    e.population.at_once = true;
    let mut done = 0;
    // (their ways are found on another thread: a few rounds until all have one)
    // (and a full body for each of those right in front of the camera, a second or so apiece the first time)
    while done < 6 && t.elapsed().as_secs_f32() < if e.population.wardrobe.sewing_close() { 20.0 } else { 4.0 } {
        tick_all(e, TICK_S);
        std::thread::sleep(std::time::Duration::from_millis(5));
        done = if e.population.behind.is_empty() && e.population.to_spawn.is_empty() && !e.population.wardrobe.filling() && !e.population.wardrobe.sewing_close() { done + 1 } else { 0 };
    }
    e.population.at_once = false;
    // (whoever is new stands with the arms out until the first pose)
    for _ in 0..3 {
        crate::anim::tick(e, 1.0 / 60.0);
    }
}

pub fn count(e: &Engine) -> usize {
    e.population.residents.len()
}

/// The plans that have places in the population.
pub fn plans_with_people(e: &Engine) -> std::collections::BTreeSet<String> {
    e.population.places.iter().map(|p| p.plan.clone()).collect()
}

/// The people of these plans leave.
pub fn leave(e: &mut Engine, plans: &std::collections::BTreeSet<String>) {
    bodies::despawn_all(e);
    remove_plans(&mut e.population, plans);
}

/// What the player had changed about people who have been made again from the plans (see `save`).
pub fn change_back(e: &mut Engine, changed: &Value) {
    let st = &mut e.population;
    let mut of: HashMap<(&str, u64, &str), &Value> = HashMap::new();
    let s = |v: &'_ Value| v.as_str().unwrap_or("").to_string();
    let list: Vec<(String, u64, String, &Value)> = changed.as_array().into_iter().flatten().map(|c| (s(&c["plan"]), c["building"].as_u64().unwrap_or(0), s(&c["name"]), c)).collect();
    for (p, b, n, c) in &list {
        of.insert((p, *b, n), c);
    }
    if of.is_empty() {
        return;
    }
    let places = &st.places;
    for r in st.residents.iter_mut() {
        let h = &places[r.home];
        let Some(c) = of.get(&(h.plan.as_str(), h.building as u64, r.name.as_str())) else { continue };
        r.opinion_of_player = c["opinion"].as_f64().unwrap_or(0.0) as f32;
        r.money = c["money"].as_f64().map_or(r.money, |m| m as f32);
        r.status = serde_json::from_value(c["status"].clone()).unwrap_or_default();
        r.memory = serde_json::from_value(c["memory"].clone()).unwrap_or_default();
    }
}

// ------------------------------------------------------------------ tools

fn brief(st: &PopState, r: &Resident, now: f64, me: [f32; 2]) -> Value {
    let pos = st.whereabouts(r, now);
    let tier = match st.bodies.get(&r.id) {
        Some(b) => b.tier,
        None if genesis::d2(pos, me) > st.settings.remote_m.powi(2) => Tier::Remote,
        None => Tier::District,
    };
    json!({
        "id": r.id, "name": r.name, "age": r.age, "occupation": r.occupation, "activity": r.activity.name(),
        "doing": match (&r.trip, st.street.stands.get(&r.id)) {
            (Some(t), _) if t.start > now => "getting ready",
            (Some(t), _) if t.by_car => "driving",
            (Some(t), _) if t.hurry => "running",
            (Some(_), _) => "walking",
            (None, Some(s)) if bodies::outside(r, now) => s.stance.name(),
            _ if sim::gone_to_work(r, &st.places) => "out of town",
            _ => "indoors",
        },
        "mood": r.mood.label(), "place": r.at.map(|p| st.places[p].label.clone()), "travelling": r.trip.is_some(),
        "district": st.places[r.home].district, "pos": [pos[0].round(), pos[1].round()], "tier": tier.name(),
        "entity": st.bodies.get(&r.id).map(|b| b.entity),
    })
}

pub fn populate_district(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let name = p.get("plan").or(p.get("city")).or(p.get("name")).and_then(|x| x.as_str());
    let mut places = places_from_plans(name);
    if places.is_empty() {
        let plans: Vec<String> = crate::architect::agent::stored_buildings(None).into_iter().map(|x| x.0).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        return Err(match name {
            Some(n) => format!("no stored plan or city named '{n}'; plans: [{}]", plans.join(", ")),
            None => "no towns or cities yet: build one with plan_settlement or plan_city first".into(),
        });
    }
    // (made by hand: theirs to keep)
    let theirs: std::collections::BTreeSet<String> = places.iter().map(|x| x.plan.clone()).collect();
    e.city_life.groups.retain(|g| !g.plans.iter().any(|p| theirs.contains(p)));
    let seed = p.get("seed").and_then(|x| x.as_u64()).unwrap_or(7);
    let max = p.get("max").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
    let now = now_hours(e);
    let homes = places.iter().filter(|x| x.households > 0).count();
    let work = places.iter().filter(|x| x.jobs > 0).count();
    let jobs: u32 = places.iter().map(|x| x.jobs).sum();
    work_outside(&mut places);
    let incomers = if max == 0 { incomers(&places) } else { 0 };
    let (n, np) = add_people(&mut e.population, places, None, seed, max, incomers, now);
    // (they have been about their day for hours)
    e.population.move_in(now, player_xz(e));
    e.population.settle_until = e.time + 4.0;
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
        "commuters": fresh.iter().filter(|r| r.workplace.is_some_and(|w| st.places[w].way_out())).count(),
        "incomers": fresh.iter().filter(|r| st.places[r.home].way_out()).count(),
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
    // what those with a body are seen doing
    let mut doing: BTreeMap<&str, usize> = BTreeMap::new();
    for id in st.bodies.keys() {
        let Some(r) = st.cache.index.get(id).and_then(|i| st.residents.get(*i)) else { continue };
        *doing.entry(match (&r.trip, st.street.stands.get(id)) {
            (Some(t), _) if t.hurry => "running",
            (Some(_), _) => "walking",
            (None, Some(s)) => s.stance.name(),
            _ => "standing",
        }).or_default() += 1;
    }
    let cost = std::mem::take(&mut e.population.cost);
    let parts = std::mem::take(&mut e.population.parts);
    let st = &e.population;
    let r3 = |x: f64| (x * 1000.0).round() / 1000.0;
    let n = st.residents.len().max(1) as f32;
    let avg = |f: &dyn Fn(&Resident) -> f32| (st.residents.iter().map(f).sum::<f32>() / n * 100.0).round() / 100.0;
    Ok(json!({
        "residents": st.residents.len(), "places": st.places.len(), "day": e.day, "hour": e.settings.time_of_day,
        "weekday": WEEKDAYS[sim::weekday(e.day as i64) as usize],
        "tiers": by_tier, "activities": by_act, "moods": by_mood, "travelling": travelling, "districts": by_district,
        "average": {"energy": avg(&|r| r.needs.energy), "hunger": avg(&|r| r.needs.hunger), "social": avg(&|r| r.needs.social), "fun": avg(&|r| r.needs.fun), "valence": avg(&|r| r.mood.valence), "opinion_of_player": avg(&|r| r.opinion_of_player)},
        "money": money.round(), "entities": st.bodies.len(), "settings": st.settings,
        "outside": st.residents.iter().filter(|r| bodies::outside(r, now)).count(),
        "city_life": crate::city_life::state(e), "seen": doing, "bus_riders": st.bus_riders, "figures": st.figures.len(), "near": st.reach.near.len(), "still_behind": st.behind.len() * CHUNK,
        "cost_ms": {"average": r3(cost.0 / cost.1.max(1) as f64), "worst": r3(cost.2), "frames": cost.1, "worst_of": parts.0.iter().map(|p| (p.0.to_string(), json!(r3(p.1)))).collect::<serde_json::Map<String, Value>>()},
        "bodies": {"ready": st.wardrobe.len(), "most": crate::charstudio::RESIDENT_MODELS, "making": st.wardrobe.busy(), "error": st.wardrobe.error},
        "pavements": st.town.net.as_ref().map(|n| json!({"nodes": n.nodes.len(), "edges": n.edges.len(), "build_ms": st.town.built_ms.round(), "signals": st.town.signals})),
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
            && near.is_none_or(|c| !sim::gone_to_work(r, &st.places) && genesis::d2(sim::position(r, &st.places, now), c) < radius * radius);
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
    ns.far_m = ns.far_m.clamp(0.0, 3000.0);
    ns.max_full = ns.max_full.min(500);
    ns.max_near = ns.max_near.min(2000);
    let changed_mesh = ns.mesh != e.population.settings.mesh;
    e.population.settings = ns;
    if changed_mesh || !e.population.settings.enabled {
        bodies::despawn_all(e);
    }
    Ok(json!({"settings": e.population.settings, "generated_pool": {"ready": e.population.wardrobe.len(), "most": crate::charstudio::RESIDENT_MODELS}}))
}

pub fn clear_population(e: &mut Engine, p: &Value) -> Result<Value, String> {
    bodies::despawn_all(e);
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
            st.figures.clear();
            st.starting.clear();
            st.cache = Default::default();
        }
    }
    // (sent away: they do not come back by themselves)
    crate::city_life::sent_away(e, p.get("plan").or(p.get("city")).and_then(|x| x.as_str()));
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
    if e.population.places.is_empty() {
        return Err("no population yet: populate_district first".into());
    }
    e.population.recache();
    town::Town::ready(e);
    let st = &e.population;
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
    // something to be seen happens here, not at a park on the other side of town
    let street = matches!(kind.as_str(), "performance" | "celebration" | "fireworks");
    let place = place.filter(|i| !street || genesis::d2(st.places[*i].door, at) < 120.0 * 120.0);
    let hours = fnum(p, "hours").unwrap_or(match kind.as_str() {
        "match" | "celebration" => 2.0,
        "performance" => 1.5,
        "closure" => 8.0,
        "construction" => 6.0,
        _ => 0.5,
    });
    let (stim, k, people) = match kind.as_str() {
        "argument" => {
            let near: Vec<u32> = st.residents.iter().filter(|r| r.age >= 14.0 && r.status == Status::Ok && r.activity != Activity::Sleep && !r.trip.as_ref().is_some_and(|t| t.by_car) && genesis::d2(st.whereabouts(r, now), at) < 150.0 * 150.0).take(2).map(|r| r.id).collect();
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
    let given = p.get("position").or(p.get("at")).is_some();
    let at = if matches!(kind.as_str(), "accident" | "fire" | "argument") || given { at } else { place.map(|i| st.places[i].front()).unwrap_or(at) };
    // (a spot that was asked for is where it happens, give or take a wall; a place is only its name then)
    let (named, place) = (place, if given && street { None } else { place });
    e.population.event_id += 1;
    let label = format!("{kind}{}", named.filter(|_| !matches!(kind.as_str(), "accident" | "fire")).map(|i| format!(" at {}", e.population.places[i].label)).unwrap_or_default());
    let ev = events::CityEvent { id: e.population.event_id, kind: kind.clone(), label, at, place, start: now, end: now + hours as f64, people, stimulus: stim.into(), intensity: k, pulsed: f64::MIN, saved_open: None };
    start_event(e, ev.clone(), now);
    let got = e.population.events.last().cloned().unwrap_or(ev);
    // onlookers of things that are not a show come through what people see and hear (crowd_reaction events)
    Ok(json!({"id": got.id, "kind": got.kind, "label": got.label, "at": [got.at[0].round(), got.at[1].round()], "people": got.people.len(), "hours": hours}))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{arr, boolean, int, num, string, Tool};
    vec![
        Tool::new("populate_district", "population", "Give a town, city or district built by the architect its people: residents with names, ages, homes (from the buildings' households), jobs (from the buildings' workplace capacity), working hours, family, friends and coworkers, personalities, likes, money and needs. They then live their days by themselves: sleep, work, school, meals, shopping, friends, bars, parks, worship. Calling it again for the same plan replaces its residents.")
            .param(string("plan", "A plan name (plan_settlement) or a city name (plan_city: all its districts). Default: every stored plan."))
            .param(int("seed", "Another set of people for the same buildings (default 7).").min(0.0))
            .param(int("max", "At most this many residents (default: as many as the homes hold).").min(0.0))
            .returns("{residents, places, homes, workplaces, jobs, employed, commuters, incomers, students, retired, unemployed, occupations, districts}")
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
        Tool::new("set_population", "population", "Simulation detail settings: full_m and max_full (full steering, perception), near_m and max_near (simpler steering), remote_m (bulk updates beyond), mesh (generated people, cylinder or a .glb character) with walk_clip and idle_clip, enabled.")
            .param(boolean("enabled", "Simulate at all."))
            .param(num("full_m", "Full tier radius in metres (default 140).").range(5.0, 2000.0))
            .param(num("near_m", "Near tier radius (default 450).").range(5.0, 5000.0))
            .param(int("max_full", "Most residents in the full tier (default 100).").range(0.0, 500.0))
            .param(int("max_near", "Most in the near tier (default 300).").range(0.0, 2000.0))
            .param(num("far_m", "People out of doors beyond the number of bodies are drawn as simple figures out to here (default 700, 0: not drawn).").range(0.0, 3000.0))
            .param(num("remote_m", "Beyond this residents are updated in bulk (default 4000).").range(100.0, 1e7))
            .param(string("mesh", "Mesh for resident entities: \"generated\" (default: Character Studio people dressed for their age, work, means and the season; up to 48 models, made in the background and cached in characters/cache/), \"cylinder\", or a .glb character."))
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
