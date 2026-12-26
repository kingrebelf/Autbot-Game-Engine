//! The trains near the player, as entities that follow the timetable.
//!
//! Where a train is follows from the clock (`timetable`), so trains out of sight cost nothing and are at the right
//! place when the player comes near. Each carriage stands on the line with its two bogies.

use super::super::agent::{self as store, body_name};
use super::super::sitedraw;
use super::super::sitekit::SiteItem;
use super::super::wheeled;
use super::timetable::Timetable;
use super::trains::{make_up, Unit};
use super::{Path, Rail, RAIL_TOP};
use crate::engine::Engine;
use crate::scene::Entity;
use crate::treegen::Mesh;
use glam::{DVec3, EulerRot, Quat, Vec2, Vec3};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub const TAG: &str = "railway_train";
/// Trains nearer than this have a body; they lose it a bit further out.
const NEAR: f32 = 2600.0;
const FAR: f32 = 3000.0;

/// A line and its trains.
pub(super) struct Line {
    pub name: String,
    pub rail: Rail,
    pub path: Path,
    pub table: Timetable,
    pub units: Vec<Unit>,
    /// per train: the entities of its vehicles, none while it is out of sight
    pub bodies: Vec<Vec<Body>>,
    /// per train: the stop it stood at last
    stood: Vec<Option<usize>>,
    smoke: Vec<Option<[u32; 2]>>,
    /// per train: how far its doors are open, 0..1
    open: Vec<f32>,
}

#[derive(Clone, Debug)]
pub(super) struct Body {
    id: u32,
    /// where it was in the list of entities
    slot: usize,
    foot: Vec3,
}

pub(super) struct State {
    pub lines: Vec<Line>,
    seen: u64,
}
static STATE: Mutex<State> = Mutex::new(State { lines: vec![], seen: u64::MAX });

pub(super) fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

impl Line {
    fn new(name: &str, rail: Rail, path: Path) -> Line {
        let table = Timetable::new(&rail, rail.technology < 6.2);
        let n = table.trains;
        let units = make_up(&rail);
        // (made now, on other threads: the train is there when somebody comes to the station)
        for i in 0..units.len() {
            order(&item(&rail, &units, i));
        }
        Line { name: name.into(), units, table, path, bodies: vec![vec![]; n], stood: vec![None; n], smoke: vec![None; n], open: vec![0.0; n], rail }
    }

    /// Where vehicle `u` stands when the middle of its train is at `s`: the point on the rails under its middle, and how
    /// it is turned (yaw and pitch, degrees).
    pub fn pose(&self, u: &Unit, s: f64, dir: f64) -> (Vec3, f32, f32) {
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

/// The lines on the player's body as maps draw them: every fourth point will do.
pub fn map_lines(e: &Engine) -> Vec<Vec<[f32; 2]>> {
    let body = body_name(e);
    with(|s| s.lines.iter().filter(|l| l.rail.body == body).map(|l| l.path.pts.iter().enumerate().filter(|(i, _)| i % 4 == 0 || i + 1 == l.path.pts.len()).map(|(_, p)| [p.x, p.z]).collect()).collect())
}

/// Every frame.
pub fn tick(e: &mut Engine) {
    let g = store::plans_generation();
    let idle = with(|s| s.seen == g && s.lines.is_empty());
    if idle {
        return super::riding::tick(e, &[]);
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
    super::riding::tick(e, &lines);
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
        // ---- its doors: open while it stands, on the side of the platform
        let want = if t.at.is_some() && t.left_s > 2.5 { 1.0 } else { 0.0 };
        l.open[k] += (want - l.open[k]).clamp(-e.frame_dt / 1.6, e.frame_dt / 1.6);
        let open = l.open[k];
        let out = if l.table.side(t.s, t.dir) < 0.0 { -1.0 } else { 1.0 };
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
                let slid = match l.units[i].leaf {
                    // (a model's x runs to the left of its front; the leaf comes out first, then slides along the side)
                    Some((side, way)) if (side > 0.0) == ((out < 0.0) != l.units[i].back) => Vec3::new(-side * 0.055 * (open * 5.0).min(1.0), 0.0, way * 0.66 * ((open - 0.1) / 0.9).max(0.0)),
                    _ => Vec3::ZERO,
                };
                x.position = (p + turn * (b.foot + slid)).into();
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

/// The recipe of a train's vehicle `i`: each carriage has its own number, the same ones in every train share their model.
fn item(r: &Rail, units: &[Unit], i: usize) -> SiteItem {
    let u = &units[i];
    let seed = if u.carriage() { i as u64 % 3 } else { 0 };
    SiteItem { kind: u.kind.clone(), size: u.size, colors: r.livery.clone(), text: r.company.clone(), year: r.year, tech: r.technology, region: r.region.clone(), seed }
}

/// Models being made on other threads (none yet), and those nobody has fetched.
static WORKSHOP: Mutex<Option<HashMap<String, Option<Mesh>>>> = Mutex::new(None);

fn order(item: &SiteItem) {
    let key = item.key();
    let mut w = WORKSHOP.lock().unwrap_or_else(|e| e.into_inner());
    if w.get_or_insert_default().contains_key(&key) {
        return;
    }
    w.get_or_insert_default().insert(key.clone(), None);
    let item = item.clone();
    crate::engine::side_pool().spawn(move || {
        let m = sitedraw::make(&item);
        WORKSHOP.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(key, Some(m));
    });
}

/// A model that was ordered, once it is finished.
fn fetch(key: &str) -> Option<Mesh> {
    let mut w = WORKSHOP.lock().unwrap_or_else(|e| e.into_inner());
    let w = w.get_or_insert_default();
    w.get(key)?.as_ref()?;
    w.remove(key).flatten()
}

/// Give a train its next vehicles; false while a model of it is being made or was just handed over.
fn couple(e: &mut Engine, l: &mut Line, k: usize) -> bool {
    while l.bodies[k].len() < l.units.len() {
        let u = l.units[l.bodies[k].len()].clone();
        let r = &l.rail;
        let item = item(r, &l.units, l.bodies[k].len());
        let key = item.key();
        let made = !e.renderer.ent_meshes.contains_key(&key);
        if made {
            let Some(m) = fetch(&key) else {
                order(&item);
                return false;
            };
            e.add_generated_meshes(&[(key.clone(), m)]);
        }
        let (mesh, foot, scale) = sitedraw::ready(&item, |_| true, |_, _| {});
        let t = l.table.now(k, e.time);
        let (p, yaw, pitch) = l.pose(&l.units[l.bodies[k].len()], t.s, t.dir);
        let turn = Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0);
        let data = json!({"object": item.kind, "foot": foot, "firm": r.company, "railway": l.name, "train": k, "mobile": true, "kit": {"o": item}});
        let tags = ["architect", TAG, "lod_transient", "train"].iter().map(|s| s.to_string()).collect();
        let id = e.spawn_entity(Entity { mesh, position: (p + turn * foot).into(), rotation: [yaw, pitch, 0.0], scale: scale.into(), color: [1.0; 3], tags, data, collider: u.leaf.is_none(), stream: Some(false), body: l.rail.body.clone(), ..Default::default() });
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
        let a = e.particles.add_one("smoke", &json!({"radius": 0.12, "size": [0.6, 5.0], "speed": [3.5, 5.5], "life": [3.0, 6.5], "spread": 8.0, "max": 420}), at[0]);
        let b = e.particles.add_one("steam", &json!({"radius": 0.5, "size": [0.4, 2.0], "life": [0.8, 1.8], "rate": 0.0, "max": 90}), at[1]);
        l.smoke[k] = match (a, b) {
            (Ok(a), Ok(b)) => Some([a, b]),
            _ => None,
        };
    }
    let Some(ids) = l.smoke[k] else { return };
    // (steam and smoke together: nearly white when it only ticks over)
    let grey = 0.36 + 0.46 * (1.0 - work.min(1.0));
    let shade = (grey * 255.0) as u8;
    let style = [(10.0 + work * 40.0 + v * 1.6, format!("#{shade:02x}{shade:02x}{shade:02x}{:02x}", (150.0 + work * 80.0) as u8)), (if work > 0.0 && v < 6.0 { 26.0 } else { 0.0 }, "#eef2f440".to_string())];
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
