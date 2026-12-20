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
}

impl Default for PopSettings {
    fn default() -> Self {
        PopSettings { enabled: true, full_m: 140.0, near_m: 450.0, max_full: 60, max_near: 120, remote_m: 4000.0, mesh: "cylinder".into(), walk_clip: "walk".into(), idle_clip: "idle".into() }
    }
}

#[derive(Clone, Debug)]
pub struct Body {
    pub entity: u32,
    pub tier: Tier,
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
        if now < c - 1e-6 || now - c > 72.0 {
            for (r, l) in st.residents.iter_mut().zip(st.last.iter_mut()) {
                r.trip = None;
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
    choose_bodies(e, now);
    mind_tick(e, now);
}

/// Hook for perception and reactions (filled in by `mind.rs` when present).
pub fn mind_tick(_e: &mut Engine, _now: f64) {}

/// Is this resident out in the open (walking somewhere on foot, or at an outdoor place)?
fn outside(r: &Resident, places: &[Place]) -> bool {
    match &r.trip {
        Some(t) => !t.by_car,
        None => r.at.is_some_and(|p| places[p].outdoor()) && r.activity != Activity::Sleep,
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
    let glb = e.population.settings.mesh.ends_with(".glb") || e.population.settings.mesh.ends_with(".gltf");
    let (scale, foot) = if glb { ([h / 1.75; 3], 0.0) } else { ([0.42 * h / 1.75, h, 0.42 * h / 1.75], h * 0.5) };
    let y = e.ground(p[0], p[1]) + foot;
    let ent = Entity {
        name: r.name.clone(),
        mesh: e.population.settings.mesh.clone(),
        position: [p[0], y, p[1]],
        scale,
        color: body_color(&r),
        tags: vec!["npc".into(), "resident".into(), "lod_transient".into(), format!("resident:{id}")],
        data: json!({"resident": id, "occupation": r.occupation, "activity": r.activity.name()}),
        animation: if glb { e.population.settings.walk_clip.clone() } else { String::new() },
        ..Default::default()
    };
    let eid = e.spawn_entity(ent);
    e.population.bodies.insert(id, Body { entity: eid, tier: Tier::Near });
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
                None => {
                    let c = r.at.map(|p| e.population.places[p].door).unwrap_or(sim::position(r, &e.population.places, now));
                    Behaviour::Wander { center: c, radius: 14.0, pause: [3.0, 12.0] }
                }
            };
            let foot = e.scripts.ctx.borrow().entities.iter().find(|x| x.id == b.entity).map(|x| if x.mesh.ends_with(".glb") || x.mesh.ends_with(".gltf") { 0.0 } else { x.scale[1] * 0.5 }).unwrap_or(0.9);
            let mut a = Agent::new(b.entity, profile_for(r), beh, foot);
            a.pace = 0.85 + r.personality.conscientiousness * 0.3 - (1.0 - r.needs.energy) * 0.2;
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
            let speed = if t.by_car { sim::DRIVE_MS } else { sim::WALK_MS };
            t.from = here;
            t.start = now;
            t.arrive = now + (left / speed / 3600.0) as f64;
            let arrived = left < 1.5 || (b.tier == Tier::Full && agent_done == Some(true) && left < 25.0);
            if arrived || (b.tier == Tier::Full && agent_done == Some(true)) {
                // arrived (or the path failed: they find their own way in)
                r.trip = None;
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
            let step = (sim::WALK_MS * dt).min(d);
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
    e.population.settings = ns;
    if changed_mesh || !e.population.settings.enabled {
        despawn_all(e);
    }
    Ok(json!({"settings": e.population.settings}))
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
            .param(string("mesh", "Mesh for resident entities: cylinder (default) or a .glb character."))
            .param(string("walk_clip", "Walking clip of a glTF character (default walk)."))
            .param(string("idle_clip", "Standing clip (default idle)."))
            .returns("{settings}")
            .run(set_population),
        Tool::new("clear_population", "population", "Remove residents: those of one plan or city, or everyone.")
            .param(string("plan", "Plan or city name (default: everyone)."))
            .returns("{removed, residents}")
            .run(clear_population),
    ]
}
