//! Aircraft and ships that come and go at the sites near the player.
//!
//! What stands on a stand or lies at a berth is an ordinary entity of the site. When its time is up it is given a
//! `flight::Track` and moved along it; what arrives is a new entity in the colours of one of the site's operators.
//! The ground of an airport and the channel of a port are used by one at a time: a movement starts only if the times
//! it needs them are free, so nothing meets head-on and no landing is broken off.

use super::agent::{fnum, player_xz};
use super::flight::{self, Handling, Leg, Track};
use super::geom::Rng;
use super::site_tools::{self, facilities};
use super::sites::{livery, Facility, Object};
use super::{airport, craft, sitedraw};
use crate::engine::Engine;
use crate::scene::Entity;
use glam::{EulerRot, Quat, Vec2, Vec3};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// On everything the traffic brought or is moving.
pub const TAG: &str = "site_traffic";
/// Sites farther than this from the player rest.
const NEAR: f32 = 9000.0;
/// Entities nearer than this are live (world streaming), so stands and berths this near are known to be free or not.
const SEEN: f32 = 1300.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Air,
    Ship,
}

enum Doing {
    /// Until this time.
    Standing(f64),
    /// Moving since; `leaves`: gone at the end of the track.
    Moving { track: Track, since: f64, leaves: bool, landed: bool },
}

struct Mover {
    id: u32,
    what: What,
    /// Stand or berth number.
    place: usize,
    model: String,
    operator: String,
    /// The middle of the model over its foot point.
    foot: Vec3,
    doing: Doing,
    yaw: f32,
    pitch: f32,
}

struct Busy {
    name: String,
    f: Arc<Facility>,
    movers: Vec<Mover>,
    /// Times (from, to) the ground or the channel is taken.
    taken: Vec<(f64, f64)>,
    next: f64,
    scan: f64,
}

struct State {
    on: bool,
    rate: f32,
    wind_from: f32,
    seen: u64,
    sites: Vec<Busy>,
    rng: Rng,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(|| State { on: true, rate: 1.0, wind_from: 250.0, seen: u64::MAX, sites: vec![], rng: Rng::new(0x5ea_a1f) }))
}

pub fn save() -> Value {
    with(|s| json!({"on": s.on, "rate": s.rate, "wind_from": s.wind_from}))
}

pub fn load(_e: &mut Engine, v: &Value) {
    with(|s| {
        // (what was moving went with the old scene)
        s.sites.clear();
        s.seen = u64::MAX;
        s.on = v["on"].as_bool().unwrap_or(true);
        s.rate = v["rate"].as_f64().unwrap_or(1.0) as f32;
        s.wind_from = v["wind_from"].as_f64().unwrap_or(250.0) as f32;
    });
}

fn free(taken: &[(f64, f64)], want: &[(f64, f64)]) -> bool {
    want.iter().all(|w| taken.iter().all(|t| w.1 + 12.0 < t.0 || t.1 + 12.0 < w.0))
}

fn nearer(a: f32, b: f32) -> f32 {
    (a - b + 540.0).rem_euclid(360.0) - 180.0
}

/// Every frame.
pub fn tick(e: &mut Engine, dt: f32) {
    let now = e.time;
    let me = player_xz(e);
    let g = site_tools::generation();
    let home = e.frame_body == e.cosmos.home;
    // (nothing to do costs one lock)
    let idle = with(|s| {
        if s.seen != g {
            s.seen = g;
            let all = facilities();
            s.sites.retain(|b| all.iter().any(|(n, _)| *n == b.name));
            for (n, f) in all.into_iter().filter(|(_, f)| matches!(f.kind.as_str(), "airport" | "port")) {
                match s.sites.iter_mut().find(|b| b.name == n) {
                    Some(b) => {
                        if b.f.centre != f.centre || b.f.stands.len() != f.stands.len() || b.f.berths.len() != f.berths.len() {
                            (b.movers, b.taken, b.next) = (vec![], vec![], 0.0);
                        }
                        b.f = f;
                        b.scan = 0.0;
                    }
                    None => s.sites.push(Busy { name: n, f, movers: vec![], taken: vec![], next: 0.0, scan: 0.0 }),
                }
            }
        }
        !s.on || s.sites.is_empty() || !home
    });
    if idle {
        return;
    }
    let mut st = with(|s| std::mem::replace(s, State { on: s.on, rate: s.rate, wind_from: s.wind_from, seen: s.seen, sites: vec![], rng: Rng::new(1) }));
    let mut events = vec![];
    for b in &mut st.sites {
        let far = Vec2::from(b.f.centre).distance(me) > NEAR;
        if far && b.movers.is_empty() {
            continue;
        }
        if now >= b.scan {
            b.scan = now + 4.0;
            adopt(e, b, now, &mut st.rng);
        }
        step(e, b, now, dt, far, &mut events);
        b.taken.retain(|t| t.1 > now - 15.0);
        if !far && now >= b.next && st.rate > 0.0 {
            // the day's movements, twice as many of them in the busy hours, and never fewer than something to look at
            let per_day = if b.f.kind == "airport" { b.f.flights_per_day.clamp(150.0, 500.0) } else { (b.f.ships_per_day * 12.0).clamp(40.0, 110.0) };
            let gap = 86_400.0 / per_day / st.rate;
            let arrive = st.rng.chance(0.5);
            let done = start(e, b, now, me, arrive, st.wind_from, &mut st.rng) || start(e, b, now, me, !arrive, st.wind_from, &mut st.rng);
            b.next = now + if done { gap * st.rng.range([0.5, 1.4]) } else { 9.0 } as f64;
        }
    }
    for (k, v) in events {
        e.agent.emit(now, k, v);
    }
    with(|s| {
        // (a load or a tool may have changed the switches meanwhile)
        s.sites = st.sites;
        s.rng = st.rng;
    });
}

/// Learn what stands on the stands and lies at the berths near the player.
fn adopt(e: &Engine, b: &mut Busy, now: f64, rng: &mut Rng) {
    let tag = format!("settlement:{}", b.name);
    let c = e.scripts.ctx.borrow();
    b.movers.retain(|m| matches!(m.doing, Doing::Moving { .. }) || c.entities.iter().any(|x| x.id == m.id));
    for x in c.entities.iter().filter(|x| x.data.get("mobile").is_some() && x.tags.contains(&tag)) {
        if b.movers.iter().any(|m| m.id == x.id) {
            continue;
        }
        let kind = x.data["object"].as_str().unwrap_or("");
        let p = Vec2::new(x.position[0], x.position[2]);
        let near = |l: &mut dyn Iterator<Item = [f32; 3]>, reach: f32| l.enumerate().map(|(i, q)| (Vec2::new(q[0], q[2]).distance(p), i)).filter(|d| d.0 < reach).min_by(|a, b| a.0.total_cmp(&b.0)).map(|d| d.1);
        let (what, place) = if kind.starts_with("aircraft:") {
            (What::Air, near(&mut b.f.stands.iter().map(|s| s.pos), 14.0))
        } else {
            // (the small craft of a fishing harbour share one berth and stay)
            (What::Ship, near(&mut b.f.berths.iter().map(|s| if matches!(s.kind.as_str(), "fishing" | "beach") { [f32::MAX; 3] } else { s.pos }), 30.0))
        };
        let Some(place) = place else { continue };
        if b.movers.iter().any(|m| m.what == what && m.place == place) {
            continue;
        }
        let foot = x.data.get("foot").and_then(|v| serde_json::from_value::<[f32; 3]>(v.clone()).ok()).map_or(Vec3::ZERO, Vec3::from);
        b.movers.push(Mover { id: x.id, what, place, model: kind.split(':').nth(1).unwrap_or("").into(), operator: x.data["firm"].as_str().unwrap_or("").into(), foot, doing: Doing::Standing(now + rng.range([10.0, 400.0]) as f64), yaw: x.rotation[0], pitch: 0.0 });
    }
}

/// Move everything that is under way.
fn step(e: &mut Engine, b: &mut Busy, now: f64, dt: f32, far: bool, events: &mut Vec<(&'static str, Value)>) {
    let mut gone = vec![];
    let mut c = e.scripts.ctx.borrow_mut();
    if !b.movers.iter().any(|m| matches!(m.doing, Doing::Moving { .. })) {
        return;
    }
    let at: std::collections::HashMap<u32, usize> = c.entities.iter().enumerate().filter(|(_, x)| x.tags.iter().any(|t| t == TAG)).map(|(i, x)| (x.id, i)).collect();
    for m in &mut b.movers {
        let Doing::Moving { track, since, leaves, landed } = &mut m.doing else { continue };
        let Some(x) = at.get(&m.id).map(|i| &mut c.entities[*i]) else {
            gone.push(m.id);
            continue;
        };
        let t = (now - *since) as f32;
        let p = track.pose(t);
        let done = t >= track.duration();
        let mut yaw = -p.heading;
        let mut pitch = 0.0;
        match m.what {
            What::Air => {
                // tail first on the way back from the stand
                if p.phase == "pushback" {
                    yaw += 180.0;
                }
                let flying = p.speed > 12.0 && !matches!(p.phase, "rollout" | "takeoff roll" | "lined up" | "taxi in" | "taxi out");
                if flying {
                    pitch = p.climb + if matches!(p.phase, "final" | "flare" | "approach") { 4.5 } else { 3.0 };
                }
                if p.phase == "rollout" && !*landed {
                    *landed = true;
                    events.push(("aircraft_landed", json!({"site": b.name, "id": m.id, "aircraft": m.model, "operator": m.operator, "stand": b.f.stands[m.place].id})));
                }
            }
            What::Ship => {
                // it lies along its berth and turns out of it, or into it, over the last few hundred metres
                let q = &b.f.berths[m.place];
                let d = Vec2::new(q.pos[0] - p.pos.x, q.pos[2] - p.pos.z).length();
                let k = 1.0 - ((d - 40.0) / 330.0).clamp(0.0, 1.0);
                let k = k * k * (3.0 - 2.0 * k);
                let mut lie = q.yaw_deg;
                if nearer(lie, yaw).abs() > 90.0 {
                    lie += 180.0;
                }
                yaw += nearer(lie, yaw) * k;
            }
        }
        // turns take time, a long ship's most
        let rate = if m.what == What::Ship { 2.2 } else if p.speed > 20.0 { 14.0 } else { 24.0 };
        let first = t < dt * 1.5;
        m.yaw = if first { yaw } else { m.yaw + nearer(yaw, m.yaw).clamp(-rate * dt, rate * dt) };
        m.pitch = if first { pitch } else { m.pitch + (pitch - m.pitch) * (dt * 1.2).min(1.0) };
        let roll = if m.what == What::Air { -p.bank } else { 0.0 };
        let turn = Quat::from_euler(EulerRot::YXZ, m.yaw.to_radians(), m.pitch.to_radians(), roll.to_radians());
        x.position = (p.pos + turn * m.foot).into();
        x.rotation = [m.yaw.rem_euclid(360.0), m.pitch, roll];
        if done || (far && *leaves) {
            if *leaves {
                gone.push(m.id);
            } else {
                x.tags.retain(|t| t != "lod_transient");
                x.stream = None;
                if m.what == What::Ship {
                    events.push(("ship_arrived", json!({"site": b.name, "id": m.id, "ship": m.model, "operator": m.operator, "berth": b.f.berths[m.place].id})));
                }
                m.doing = Doing::Standing(now + if m.what == What::Ship { 1500.0 } else { 420.0 });
            }
        }
    }
    if !gone.is_empty() {
        c.entities.retain(|x| !gone.contains(&x.id));
        b.movers.retain(|m| !gone.contains(&m.id));
    }
}

/// The seconds from the start of a track to the first point of a phase.
fn until(legs: &[Leg], phase: &str) -> f64 {
    let n = legs.iter().position(|l| l.phase == phase).unwrap_or(legs.len().saturating_sub(1));
    Track::new(legs[..=n].to_vec()).duration() as f64
}

fn rises(h: &Handling, at: Vec3, out: Vec2) -> Vec<Leg> {
    let up = |d: f32, y: f32| [at.x + out.x * d, at.y + y, at.z + out.y * d];
    vec![Leg { pos: up(0.0, 0.0), speed: 0.3, phase: "lift off" }, Leg { pos: up(1.0, 14.0), speed: 4.0, phase: "climb" }, Leg { pos: up(160.0, 45.0), speed: h.climb_ms, phase: "climb" }, Leg { pos: up(5000.0, h.circuit_m * 1.5), speed: h.climb_ms * 1.6, phase: "climb" }]
}

/// Begin an arrival or a departure if there is one to make and the ways are free.
fn start(e: &mut Engine, b: &mut Busy, now: f64, me: Vec2, arrive: bool, wind: f32, rng: &mut Rng) -> bool {
    let sea = e.water_level();
    let f = b.f.clone();
    let port = f.kind == "port";
    if arrive {
        // somewhere free that the player would see taken
        let spots: Vec<usize> = if port {
            f.berths.iter().enumerate().filter(|(_, q)| !matches!(q.kind.as_str(), "fishing" | "beach") && Vec2::new(q.pos[0], q.pos[2]).distance(me) < SEEN).map(|x| x.0).collect()
        } else {
            f.stands.iter().enumerate().filter(|(_, q)| !matches!(q.class.as_str(), "hangar" | "space") && Vec2::new(q.pos[0], q.pos[2]).distance(me) < SEEN).map(|x| x.0).collect()
        };
        let spots: Vec<usize> = spots.into_iter().filter(|i| !b.movers.iter().any(|m| m.place == *i)).collect();
        if spots.is_empty() {
            return false;
        }
        let i = spots[rng.int(0, spots.len() as i64 - 1) as usize];
        if f.operators.is_empty() {
            return false;
        }
        let op = &f.operators[rng.int(0, f.operators.len() as i64 - 1) as usize];
        let (model, size, legs, want);
        if port {
            let q = &f.berths[i];
            let trade = match q.kind.as_str() { "fitting_out" => "general", k => k };
            let mut s = rng.range([0.2, 1.0]);
            let mut ship = craft::ship_for(f.technology, trade, &f.region, s);
            while s > 0.0 && (ship.1[2] > q.max_ship_m || ship.2 > q.max_draught_m) {
                s -= 0.05;
                ship = craft::ship_for(f.technology, trade, &f.region, s);
            }
            if ship.1[2] > q.max_ship_m * 1.05 {
                return false;
            }
            (model, size) = (format!("ship:{}", ship.0), ship.1);
            legs = flight::ship_route(&f, q, sea);
            want = vec![(now, now + Track::new(legs.clone()).duration() as f64)];
        } else {
            let s = &f.stands[i];
            let (m, z) = airport::aircraft(f.technology, &s.class);
            let h = flight::handling(m);
            (model, size) = (format!("aircraft:{m}"), z);
            let at = Vec3::from(s.pos);
            if h.vertical {
                let mut l = rises(&h, at, flight::yaw_dir(s.yaw_deg));
                l.reverse();
                legs = l;
                want = vec![];
            } else {
                let Some(r) = f.runways.first() else { return false };
                let mut l = flight::approach(r, flight::into_wind(r, wind), &h, 7000.0);
                let touch = until(&l, "flare");
                let stop = l.last().map_or(at, |x| Vec3::from(x.pos));
                l.extend(flight::taxi_in(&f, stop, s, &h));
                want = vec![(now + touch, now + Track::new(l.clone()).duration() as f64)];
                legs = l;
            }
        }
        if !free(&b.taken, &want) {
            return false;
        }
        let track = Track::new(legs);
        let p = track.pose(0.0);
        let o = Object { kind: model.clone(), size, colors: livery(op), text: op.name.clone(), seed: (rng.next_u64() >> 40) & !8, mobile: true, ..Default::default() };
        let item = sitedraw::item_of(&o, f.year, f.technology, &f.region);
        let mut new = None;
        let (mesh, foot, scale) = sitedraw::ready(&item, |n| e.renderer.ent_meshes.contains_key(n), |n, m| new = Some((n, m)));
        if let Some(m) = new {
            e.add_generated_meshes(&[m]);
        }
        let mut data = json!({"object": o.kind, "foot": foot, "firm": o.text, "mobile": true, "kit": {"o": item}});
        let boxes = super::sitekit::solids(&item);
        if !boxes.is_empty() {
            data["solids"] = json!(boxes.iter().map(|(p, h)| { let p = *p - foot; [p.x, p.y, p.z, h.x, h.y, h.z] }).collect::<Vec<_>>());
        }
        let what = if port { "ship" } else { "aircraft" };
        let tags = ["architect", TAG, "lod_transient", what].iter().map(|s| s.to_string()).chain([format!("settlement:{}", b.name)]).collect();
        let id = e.spawn_entity(Entity { mesh, position: (p.pos + foot).into(), rotation: [-p.heading, 0.0, 0.0], scale: scale.into(), color: [1.0; 3], tags, data, collider: true, stream: Some(false), ..Default::default() });
        b.movers.push(Mover { id, what: if port { What::Ship } else { What::Air }, place: i, model: model.split(':').nth(1).unwrap_or("").into(), operator: op.name.clone(), foot, doing: Doing::Moving { track, since: now, leaves: false, landed: false }, yaw: -p.heading, pitch: 0.0 });
        b.taken.extend(want);
        return true;
    }
    let ready: Vec<usize> = b.movers.iter().enumerate().filter(|(_, m)| matches!(m.doing, Doing::Standing(t) if t <= now)).map(|x| x.0).collect();
    if ready.is_empty() {
        return false;
    }
    let k = ready[rng.int(0, ready.len() as i64 - 1) as usize];
    let m = &b.movers[k];
    let mut leaves = true;
    let (legs, want);
    if port {
        let mut l = flight::ship_route(&f, &f.berths[m.place], sea);
        l.reverse();
        want = vec![(now, now + Track::new(l.clone()).duration() as f64)];
        legs = l;
    } else {
        let s = &f.stands[m.place];
        let h = flight::handling(&m.model);
        if matches!(s.class.as_str(), "hangar" | "space") {
            return false;
        }
        if h.vertical {
            legs = rises(&h, Vec3::from(s.pos), flight::yaw_dir(s.yaw_deg));
            want = vec![];
        } else {
            let Some(r) = f.runways.first() else { return false };
            let end = flight::into_wind(r, wind);
            let (mut l, out) = flight::taxi_out(&f, s, r, end, &h);
            l.extend(out);
            let from = Track::new(l.clone()).duration() as f64;
            // the light aircraft of a small field often go once round and come back
            if m.model == "light" && rng.chance(0.5) {
                let round = flight::circuit(&f, r, end, &h);
                let (up, down) = (until(&round, "climb"), until(&round, "flare"));
                l.extend(round.clone());
                let stop = round.last().map_or(Vec3::ZERO, |x| Vec3::from(x.pos));
                l.extend(flight::taxi_in(&f, stop, s, &h));
                want = vec![(now, now + from + up), (now + from + down, now + Track::new(l.clone()).duration() as f64)];
                leaves = false;
            } else {
                let go = flight::departure(r, end, &h, 9000.0);
                want = vec![(now, now + from + until(&go, "climb"))];
                l.extend(go);
            }
            legs = l;
        }
    }
    if !free(&b.taken, &want) {
        return false;
    }
    let m = &mut b.movers[k];
    let id = m.id;
    {
        let mut c = e.scripts.ctx.borrow_mut();
        let Some(x) = c.entities.iter_mut().find(|x| x.id == id) else { return false };
        // it is the traffic's now: not put away by distance, and not saved half way
        x.stream = Some(false);
        for t in [TAG, "lod_transient"] {
            if !x.tags.iter().any(|q| q == t) {
                x.tags.push(t.into());
            }
        }
    }
    m.doing = Doing::Moving { track: Track::new(legs), since: now, leaves, landed: false };
    b.taken.extend(want);
    let place = if port { f.berths[m.place].id.clone() } else { f.stands[m.place].id.clone() };
    let v = json!({"site": b.name, "id": id, if port { "ship" } else { "aircraft" }: m.model, "operator": m.operator, if port { "berth" } else { "stand" }: place});
    e.agent.emit(now, if port { "ship_departed" } else { "aircraft_departed" }, v);
    true
}

pub fn site_traffic(e: &mut Engine, p: &Value) -> Result<Value, String> {
    with(|s| {
        if let Some(b) = p.get("on").and_then(|v| v.as_bool()) {
            s.on = b;
        }
        if let Some(r) = fnum(p, "rate") {
            s.rate = r;
        }
        if let Some(w) = fnum(p, "wind_from") {
            s.wind_from = w;
        }
    });
    let mut started = Value::Null;
    if let Some(k) = p.get("now").and_then(|v| v.as_str()) {
        tick(e, 0.0);
        let (me, now, wind) = (player_xz(e), e.time, with(|s| s.wind_from));
        let mut st = with(|s| std::mem::take(&mut s.sites));
        let want = p.get("site").and_then(|v| v.as_str());
        let mut l: Vec<usize> = (0..st.len()).filter(|i| want.is_none_or(|w| st[*i].name == w)).collect();
        l.sort_by(|a, b| Vec2::from(st[*a].f.centre).distance(me).total_cmp(&Vec2::from(st[*b].f.centre).distance(me)));
        if let Some(i) = l.first() {
            let b = &mut st[*i];
            let mut rng = Rng::new(now.to_bits());
            adopt(e, b, now, &mut rng);
            if k == "departure" {
                // whoever is there is ready now
                for m in &mut b.movers {
                    if let Doing::Standing(t) = &mut m.doing {
                        *t = now;
                    }
                }
            }
            started = json!(start(e, b, now, me, k == "arrival", wind, &mut rng));
        }
        with(|s| s.sites = st);
        if started == Value::Null {
            return Err("there is no airport or port near".into());
        }
    }
    let now = e.time;
    Ok(with(|s| {
        let mut moving = vec![];
        let mut waiting = 0;
        for b in &s.sites {
            for m in &b.movers {
                match &m.doing {
                    Doing::Standing(_) => waiting += 1,
                    Doing::Moving { track, since, leaves, .. } => {
                        let q = track.pose((now - since) as f32);
                        moving.push(json!({"site": b.name, "id": m.id, "what": m.model, "operator": m.operator, "phase": q.phase, "going": if *leaves { "out" } else { "in" }, "speed_ms": q.speed.round(), "height_m": ((q.pos.y - b.f.elevation_m).max(0.0)).round(), "pos": q.pos.to_array().map(|v| v.round()), "seconds_left": (track.duration() as f64 - (now - since)).round()}));
                    }
                }
            }
        }
        let mut v = json!({"on": s.on, "rate": s.rate, "wind_from": s.wind_from, "moving": moving, "waiting": waiting});
        if started != Value::Null {
            if started == json!(false) {
                v["note"] = json!(format!("nothing could start: an arrival needs a free berth or stand within {SEEN} m of the player, a departure somebody waiting there. Go nearer (set_camera), or try again when a place is free."));
            }
            v["started"] = started;
        }
        v
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_that_need_the_runway_at_once_wait_for_each_other() {
        let taken = vec![(100.0, 200.0)];
        assert!(!free(&taken, &[(150.0, 160.0)]));
        assert!(!free(&taken, &[(0.0, 95.0)]), "no time to clear the runway");
        assert!(free(&taken, &[(0.0, 80.0), (220.0, 300.0)]));
        assert!((nearer(350.0, 10.0) + 20.0).abs() < 1e-3);
        assert!((nearer(10.0, 350.0) - 20.0).abs() < 1e-3);
    }
}
