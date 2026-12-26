//! The trains near the player, as entities that follow the timetable.
//!
//! Where a train is follows from the clock (`timetable`), so trains out of sight cost nothing and are at the right
//! place when the player comes near. Each carriage stands on the line with its two bogies.

use super::super::agent::{self as store, body_name};
use super::super::sitedraw;
use super::super::sitekit::SiteItem;
use super::super::wheeled;
use super::timetable::Timetable;
use super::{Path, Rail, RAIL_TOP};
use crate::architect::kit::Kb;
use crate::engine::Engine;
use crate::scene::Entity;
use glam::{DVec3, EulerRot, Quat, Vec2, Vec3};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

pub const TAG: &str = "railway_train";
/// Trains nearer than this have a body; they lose it a bit further out.
const NEAR: f32 = 2600.0;
const FAR: f32 = 3000.0;

/// The carriages: the models of `wheeled` under their names.
pub fn item(k: &mut Kb, s: &SiteItem) -> bool {
    s.kind.starts_with("coach:") && {
        wheeled::coach(k, s);
        true
    }
}

/// One vehicle of a train: its model, size, the middle of it from the middle of the train, and whether it runs back to
/// front.
#[derive(Clone, Debug)]
pub struct Unit {
    pub kind: String,
    pub size: [f32; 3],
    pub at: f32,
    pub back: bool,
}

/// What a train of the line is made up of, the first vehicle at the end of the line. A train goes back as it came: a
/// steam engine pushes then, and is driven from the last carriage.
pub fn make_up(r: &Rail) -> Vec<Unit> {
    use wheeled::coaches::{size, Build};
    let (build, name, cars) = match r.technology {
        t if t < 6.2 => (Build::Wood, "wood", 4),
        t if t < 7.9 => (Build::Steel, "steel", 4),
        _ => (Build::Unit, "unit", 5),
    };
    let mut l: Vec<(String, [f32; 3], bool)> = vec![];
    if build == Build::Wood {
        l.push(("engine".into(), wheeled::engine_size(false), false));
    }
    for i in 0..cars {
        let (first, last) = (i == 0 && build != Build::Wood, i == cars - 1);
        l.push((format!("coach:{name}{}", if first || last { ":cab" } else { "" }), size(build), last));
    }
    let long: f32 = l.iter().map(|x| x.1[2]).sum();
    let mut at = long * 0.5;
    l.into_iter()
        .map(|(kind, size, back)| {
            at -= size[2];
            Unit { kind, size, at: at + size[2] * 0.5, back }
        })
        .collect()
}

/// A line and its trains.
struct Line {
    name: String,
    rail: Rail,
    path: Path,
    table: Timetable,
    units: Vec<Unit>,
    /// per train: the entities of its vehicles, none while it is out of sight
    bodies: Vec<Vec<Body>>,
    /// per train: the stop it stood at last
    stood: Vec<Option<usize>>,
    smoke: Vec<Option<[u32; 2]>>,
}

#[derive(Clone, Debug)]
struct Body {
    id: u32,
    /// where it was in the list of entities
    slot: usize,
    foot: Vec3,
}

struct State {
    lines: Vec<Line>,
    seen: u64,
}
static STATE: Mutex<State> = Mutex::new(State { lines: vec![], seen: u64::MAX });

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

impl Line {
    fn new(name: &str, rail: Rail, path: Path) -> Line {
        let table = Timetable::new(&rail, rail.technology < 6.2);
        let n = table.trains;
        Line { name: name.into(), units: make_up(&rail), table, path, bodies: vec![vec![]; n], stood: vec![None; n], smoke: vec![None; n], rail }
    }

    /// Where vehicle `u` stands when the middle of its train is at `s`: the point on the rails under its middle, and how
    /// it is turned (yaw and pitch, degrees).
    fn pose(&self, u: &Unit, s: f64, dir: f64) -> (Vec3, f32, f32) {
        let half = u.size[2] * 0.5 * wheeled::coaches::PIVOT as f32;
        let on = |o: f32| {
            let s = s + (u.at + o) as f64;
            self.path.point(s as f32, self.table.side(s, dir)) + Vec3::Y * RAIL_TOP
        };
        let (a, b) = (on(-half), on(half));
        let d = (b - a).normalize_or(Vec3::X) * if u.back { -1.0 } else { 1.0 };
        ((a + b) * 0.5, (-d.x).atan2(-d.z).to_degrees(), d.y.asin().to_degrees())
    }
}

/// Every frame.
pub fn tick(e: &mut Engine) {
    let g = store::plans_generation();
    let idle = with(|s| s.seen == g && s.lines.is_empty());
    if idle {
        return;
    }
    let mut lines = with(|s| std::mem::take(&mut s.lines));
    if with(|s| std::mem::replace(&mut s.seen, g)) != g {
        let now = store::networks_where(|n, net| net.rail.as_ref().map(|r| (n.to_string(), r.clone(), Path::of(net))));
        let mut keep = vec![];
        for (n, r, p) in now {
            // (a line that was not touched keeps its trains)
            match lines.iter().position(|l| l.name == n && l.path.pts == p.pts && l.rail.trains == r.trains) {
                Some(i) => keep.push(lines.remove(i)),
                None => keep.push(Line::new(&n, r, p)),
            }
        }
        for l in &mut lines {
            for k in 0..l.bodies.len() {
                remove(e, l, k);
            }
        }
        lines = keep;
    }
    let me = {
        let p = e.player_local();
        Vec2::new(p.x as f32, p.z as f32)
    };
    let here = body_name(e);
    let mut events = vec![];
    for l in &mut lines {
        run(e, l, me, &here, &mut events);
    }
    for (k, v) in events {
        e.agent.emit(e.time, k, v);
    }
    with(|s| s.lines = lines);
}

/// The number its sound goes by.
fn voice_key(l: &Line, k: usize) -> u32 {
    crate::architect::geom::hash_str(&format!("train:{}:{k}", l.name)) as u32
}

fn remove(e: &mut Engine, l: &mut Line, k: usize) {
    let gone: Vec<u32> = std::mem::take(&mut l.bodies[k]).iter().map(|b| b.id).collect();
    if !gone.is_empty() {
        e.scripts.ctx.borrow_mut().entities.retain(|x| !gone.contains(&x.id));
        crate::audio::stop_engine_sound(e, voice_key(l, k));
    }
    for id in l.smoke[k].take().into_iter().flatten() {
        if let Some(em) = e.particles.emitters.get_mut(&id) {
            em.running = false;
        }
    }
}

fn run(e: &mut Engine, l: &mut Line, me: Vec2, here: &str, events: &mut Vec<(&'static str, Value)>) {
    let now = e.time;
    for k in 0..l.table.trains {
        let t = l.table.now(k, now);
        let mid = l.path.point(t.s as f32, 0.0);
        let d = Vec2::new(mid.x, mid.z).distance(me);
        if d > FAR || here != l.rail.body || d > NEAR && l.bodies[k].is_empty() {
            if !l.bodies[k].is_empty() {
                remove(e, l, k);
            }
            l.stood[k] = t.at;
            continue;
        }
        if l.bodies[k].len() < l.units.len() && !couple(e, l, k) {
            // (a model was made in this frame: the rest in the next ones)
            return;
        }
        // ---- move it
        {
            let mut c = e.scripts.ctx.borrow_mut();
            let list = &mut c.entities;
            let mut lost = false;
            for i in 0..l.bodies[k].len() {
                let b = l.bodies[k][i].clone();
                let (p, yaw, pitch) = l.pose(&l.units[i], t.s, t.dir);
                let slot = if list.get(b.slot).is_some_and(|x| x.id == b.id) { Some(b.slot) } else { list.iter().position(|x| x.id == b.id) };
                let Some(slot) = slot else {
                    lost = true;
                    break;
                };
                l.bodies[k][i].slot = slot;
                let x = &mut list[slot];
                let turn = Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0);
                x.position = (p + turn * b.foot).into();
                x.rotation = [yaw.rem_euclid(360.0), pitch, 0.0];
            }
            if lost {
                // somebody deleted a carriage: the train is made anew
                let gone: Vec<u32> = std::mem::take(&mut l.bodies[k]).iter().map(|b| b.id).collect();
                list.retain(|x| !gone.contains(&x.id));
                continue;
            }
        }
        if t.at != l.stood[k] {
            let stop = |i: Option<usize>| i.and_then(|i| l.rail.stops.get(i)).map(|s| s.name.clone());
            match t.at {
                Some(_) => events.push(("train_arrived", json!({"railway": l.name, "train": k, "station": stop(t.at), "leaves_in_s": t.left_s.round()}))),
                None => events.push(("train_departed", json!({"railway": l.name, "train": k, "station": stop(l.stood[k])}))),
            }
            l.stood[k] = t.at;
        }
        steam(e, l, k, &t);
        // what it sounds like: motors that sing with the speed
        let front = l.pose(&l.units[0], t.s, t.dir).0;
        let kind = match l.rail.technology {
            x if x < 6.2 => None,
            x if x < 7.9 => Some(("v12", 620.0, 9.0)),
            _ => Some(("electric", 0.0, 220.0)),
        };
        if let Some((kind, idle, gain)) = kind && Vec2::new(front.x, front.z).distance(me) < 500.0 {
            let v = t.v.abs() as f32;
            let load = (0.1 + t.a.max(0.0) as f32 * 1.6).min(1.0);
            let way = (l.path.point(t.s as f32 + 2.0, 0.0) - mid).normalize_or_zero() * t.v as f32;
            // (an engine without sound has none: nothing to report)
            let _ = crate::audio::set_engine_sound(e, voice_key(l, k), front.as_dvec3() + DVec3::Y * 1.5, way.as_dvec3(), idle + v * 3.6 * gain, load, kind);
        }
    }
}

/// Give a train its next vehicles; false while a model had to be made for it.
fn couple(e: &mut Engine, l: &mut Line, k: usize) -> bool {
    while l.bodies[k].len() < l.units.len() {
        let u = l.units[l.bodies[k].len()].clone();
        let r = &l.rail;
        // (each carriage of a train has its own number, the same ones in every train share their model)
        let item = SiteItem { kind: u.kind, size: u.size, colors: r.livery.clone(), text: r.company.clone(), year: r.year, tech: r.technology, region: r.region.clone(), seed: (l.bodies[k].len() as u64) % 3 };
        let mut new = None;
        let (mesh, foot, scale) = sitedraw::ready(&item, |n| e.renderer.ent_meshes.contains_key(n), |n, m| new = Some((n, m)));
        let made = new.is_some();
        if let Some(m) = new {
            e.add_generated_meshes(&[m]);
        }
        let t = l.table.now(k, e.time);
        let (p, yaw, pitch) = l.pose(&l.units[l.bodies[k].len()], t.s, t.dir);
        let turn = Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0);
        let data = json!({"object": item.kind, "foot": foot, "firm": r.company, "railway": l.name, "train": k, "mobile": true, "kit": {"o": item}});
        let tags = ["architect", TAG, "lod_transient", "train"].iter().map(|s| s.to_string()).collect();
        let id = e.spawn_entity(Entity { mesh, position: (p + turn * foot).into(), rotation: [yaw, pitch, 0.0], scale: scale.into(), color: [1.0; 3], tags, data, collider: true, stream: Some(false), body: l.rail.body.clone(), ..Default::default() });
        l.bodies[k].push(Body { id, slot: usize::MAX, foot });
        if made {
            return false;
        }
    }
    true
}

/// Smoke from the chimney of a steam engine, the harder it works the darker and thicker, and steam at its cylinders
/// when it starts.
fn steam(e: &mut Engine, l: &mut Line, k: usize, t: &super::timetable::Now) {
    if l.units[0].kind != "engine" {
        return;
    }
    let work = (t.a.max(0.0) / 0.28) as f32;
    let v = t.v.abs() as f32;
    let u = &l.units[0];
    let (p, yaw, pitch) = l.pose(u, t.s, t.dir);
    let turn = Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0);
    let ahead = turn * -Vec3::Z;
    // (its chimney stands over the smokebox, a good quarter of its length before the middle)
    let top = p + ahead * u.size[2] * 0.30 + Vec3::Y * u.size[1];
    let low = p + ahead * u.size[2] * 0.36 + Vec3::Y * 0.5;
    let at = [top, low].map(|q| q.as_dvec3().to_array());
    if l.smoke[k].is_none_or(|ids| ids.iter().any(|id| !e.particles.emitters.contains_key(id))) {
        let a = e.particles.add_one("smoke", &json!({"radius": 0.12, "size": [0.5, 4.5], "speed": [3.0, 4.5], "life": [3.0, 6.0], "spread": 8.0, "max": 260}), at[0]);
        let b = e.particles.add_one("steam", &json!({"radius": 0.5, "size": [0.4, 2.0], "life": [0.8, 1.8], "rate": 0.0, "max": 90}), at[1]);
        l.smoke[k] = match (a, b) {
            (Ok(a), Ok(b)) => Some([a, b]),
            _ => None,
        };
    }
    let Some(ids) = l.smoke[k] else { return };
    let grey = 0.30 + 0.45 * (1.0 - work);
    let shade = (grey * 255.0) as u8;
    let style = [(5.0 + work * 26.0 + v * 0.5, format!("#{shade:02x}{shade:02x}{shade:02x}{:02x}", (70.0 + work * 120.0) as u8)), (if work > 0.0 && v < 6.0 { 26.0 } else { 0.0 }, "#eef2f440".to_string())];
    for ((id, at), (rate, color)) in ids.into_iter().zip(at).zip(style) {
        if let Some(em) = e.particles.emitters.get_mut(&id) {
            em.carry(at);
            em.style.rate = rate;
            em.recolour(&color);
        }
    }
}

/// Every train of the railways: where it is and where it goes next.
pub fn state(e: &Engine, name: Option<&str>) -> Vec<Value> {
    let now = e.time;
    let lines = store::networks_where(|n, net| net.rail.as_ref().filter(|_| name.is_none_or(|w| w == n)).map(|r| (n.to_string(), r.clone(), Arc::new(Path::of(net)))));
    let mut out = vec![];
    for (n, r, path) in lines {
        let t = Timetable::new(&r, r.technology < 6.2);
        for k in 0..t.trains {
            let q = t.now(k, now);
            let p = path.point(q.s as f32, t.side(q.s, q.dir));
            let next = if q.dir > 0.0 { r.stops.iter().find(|s| s.s as f64 > q.s + 1.0) } else { r.stops.iter().rev().find(|s| (s.s as f64) < q.s - 1.0) };
            let near = with(|s| s.lines.iter().find(|l| l.name == n).and_then(|l| l.bodies.get(k)).map(|b| b.iter().map(|b| b.id).collect::<Vec<_>>())).unwrap_or_default();
            out.push(json!({"railway": n, "train": k, "pos": [p.x, p.y, p.z], "along_m": q.s.round(), "speed_kmh": (q.v.abs() * 3.6).round(), "standing_at": q.at.map(|i| r.stops[i].name.clone()), "next": next.map(|s| s.name.clone()), (if q.at.is_some() { "leaves_in_s" } else { "arrives_in_s" }): q.left_s.round(), "entities": near}));
        }
    }
    out
}
