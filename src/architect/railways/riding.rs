//! The player on a train: boarding at a platform, walking through the carriages, sitting down by a window, getting off.
//!
//! Whoever is aboard has a place in the train, so many metres from its middle, and goes where the train goes. The train's
//! place follows from the clock, so there is nothing to fall out of or to be left behind by.

use super::super::agent::{body_name, fnum};
use super::super::wheeled::coaches::{self, Build};
use super::running::{with, Line};
use super::timetable::Now;
use super::trains::Unit;
use super::{station, RAIL_TOP};
use crate::engine::Engine;
use crate::player::Mode;
use glam::{DVec3, EulerRot, Quat, Vec3};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// The line the player reads: where the train goes, and what the button does.
const HUD: &str = "train_ride";
/// How far to the side one can go in the aisle, and at the doors.
const AISLE: f32 = 0.15;
const HALL: f32 = 0.95;
/// Seconds from the platform into the train and back.
const STEP: f32 = 0.8;
/// How high the eyes of someone sitting are over the floor.
const SEATED: f32 = 1.20;
/// The platform over the rails.
const PLATFORM_TOP: f32 = station::TOP - RAIL_TOP;

/// A place in a train: metres along it from its middle, metres to the right, metres over the rails.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub u: f32,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Stands,
    /// the seat's place, the way it faces along the line, and the side
    Sits(f32, f32),
    /// from there to here, how far that is done, and whether it leads out
    Steps(Spot, Spot, f32, bool),
}

struct Rider {
    line: String,
    train: usize,
    at: Spot,
    state: State,
    /// how the train lay when it carried the player last
    yaw: f32,
    /// where that put the player: someone who is elsewhere now was moved, and is no longer aboard
    last: DVec3,
}

static RIDER: Mutex<Option<Rider>> = Mutex::new(None);
static ABOARD: AtomicBool = AtomicBool::new(false);
static OFFERED: AtomicBool = AtomicBool::new(false);
static HELD: AtomicBool = AtomicBool::new(false);

fn rider() -> std::sync::MutexGuard<'static, Option<Rider>> {
    RIDER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Is the player on a train?
pub fn aboard() -> bool {
    ABOARD.load(Ordering::Relaxed)
}
/// Does the interact button belong to a train now?
pub fn has_button() -> bool {
    aboard() || OFFERED.load(Ordering::Relaxed)
}

fn set(r: Option<Rider>) {
    ABOARD.store(r.is_some(), Ordering::Relaxed);
    *rider() = r;
}

// ------------------------------------------------------------------ the inside of a train

/// What a train is like inside, all along it.
#[derive(Clone, Debug, Default)]
pub struct Inside {
    pub walk: (f32, f32),
    pub doors: Vec<f32>,
    /// half the width of a doorway, where nobody sits beside it; 0 where a door opens from between seats
    pub hall: f32,
    /// place, and the way it faces along the line
    pub seats: Vec<(f32, f32)>,
}

pub fn inside(units: &[Unit]) -> Inside {
    let mut o = Inside { walk: (f32::MAX, f32::MIN), ..Default::default() };
    for u in units.iter().filter(|u| u.carriage()) {
        let b = u.build();
        let r = coaches::room(b, u.size[2] as f64, u.kind.ends_with(":cab"));
        // (a carriage's front is along -y, and shows forward along the line unless it runs back to front)
        let f = if u.back { 1.0 } else { -1.0 };
        let along = |y: f64| u.at + f * y as f32;
        let (a, z) = (along(r.walk.0), along(r.walk.1));
        o.walk = (o.walk.0.min(a.min(z)), o.walk.1.max(a.max(z)));
        o.doors.extend(r.doors.iter().map(|y| along(*y)));
        o.seats.extend(r.seats.iter().map(|(y, way)| (along(*y), f * *way as f32)));
        if b != Build::Wood {
            o.hall = r.wide as f32 * 0.5;
        }
    }
    o.walk = (o.walk.0 + 0.5, o.walk.1 - 0.5);
    o
}

impl Inside {
    pub fn door(&self, u: f32) -> f32 {
        self.doors.iter().copied().min_by(|a, b| (a - u).abs().total_cmp(&(b - u).abs())).unwrap_or(0.0)
    }
    /// A step inside: along the aisle, to the side only where the doors are; who leaves them slips back into the aisle.
    pub fn step(&self, at: Spot, du: f32, dx: f32) -> Spot {
        let near = |u: f32| self.hall > 0.0 && (u - self.door(u)).abs() < self.hall;
        let u = (at.u + du).clamp(self.walk.0, self.walk.1);
        if near(u) {
            return Spot { u, x: (at.x + dx).clamp(-HALL, HALL), ..at };
        }
        if at.x.abs() > AISLE + 0.01 {
            // (round the corner of the seats)
            let back = (du.abs() + dx.abs()).min(at.x.abs() - AISLE);
            return Spot { x: at.x - at.x.signum() * back, ..at };
        }
        Spot { u, x: (at.x + dx).clamp(-AISLE, AISLE), ..at }
    }
}

// ------------------------------------------------------------------ where that is in the world

/// The way along the train at a place in it (as the line runs), and the point on the rails there.
fn frame(l: &Line, t: &Now, u: f32) -> (Vec3, Vec3) {
    let near = |x: &&Unit| (u - x.at).abs() - x.size[2] * 0.5;
    let unit = l.units.iter().filter(|x| x.leaf.is_none()).min_by(|a, b| near(a).total_cmp(&near(b))).unwrap_or(&l.units[0]);
    let (p, yaw, pitch) = l.pose(unit, t.s, t.dir);
    let ahead = Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0) * Vec3::NEG_Z * if unit.back { -1.0 } else { 1.0 };
    (p + ahead * (u - unit.at), ahead)
}
fn right_of(ahead: Vec3) -> Vec3 {
    ahead.cross(Vec3::Y).normalize_or(Vec3::X)
}
fn place(l: &Line, t: &Now, s: Spot) -> Vec3 {
    let (p, ahead) = frame(l, t, s.u);
    p + right_of(ahead) * s.x + Vec3::Y * s.y
}
/// Which side the platforms are on: a train keeps to the outer side of its track.
fn platform_side(l: &Line, t: &Now) -> f32 {
    if l.table.side(t.s, t.dir) < 0.0 { -1.0 } else { 1.0 }
}
/// Where the player's feet are in a train, if they are beside it or in it.
fn spot_of(l: &Line, t: &Now, p: Vec3) -> Spot {
    let (o, ahead) = frame(l, t, 0.0);
    let v = p - o;
    let u = v.dot(ahead);
    let (o, ahead) = frame(l, t, u);
    let v = p - o;
    Spot { u: u + v.dot(ahead), x: v.dot(right_of(ahead)), y: v.y }
}

fn clock(s: f64) -> String {
    let s = s.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}
fn next_stop(l: &Line, t: &Now) -> Option<usize> {
    let n = l.rail.stops.len();
    if t.dir > 0.0 { (0..n).find(|i| l.rail.stops[*i].s as f64 > t.s + 1.0) } else { (0..n).rev().find(|i| (l.rail.stops[*i].s as f64) < t.s - 1.0) }
}
/// Where a train that stands goes next: at the ends of the line, back.
fn bound_for(l: &Line, t: &Now) -> String {
    next_stop(l, t).map(|i| l.rail.stops[i].name.clone()).unwrap_or_default()
}

fn say(e: &mut Engine, text: Option<String>) {
    let shown = e.game_ui.widgets.contains_key(HUD);
    match text {
        Some(t) if shown => {
            // (a text that did not change changes nothing)
            let _ = e.game_ui.update(HUD, &json!({"text": t}));
        }
        Some(t) => {
            let _ = e.game_ui.show(HUD, &json!({"kind": "prompt", "anchor": "bottom", "offset": [0.0, -200.0], "layer": 50, "text": t, "fade_in": 0.12}));
        }
        None if shown => {
            e.game_ui.widgets.remove(HUD);
        }
        None => {}
    }
}

fn enter(e: &mut Engine, l: &Line, k: usize, t: &Now, from: Spot, to: Spot) {
    let (_, ahead) = frame(l, t, from.u);
    e.player.vel = DVec3::ZERO;
    e.player.carried = DVec3::ZERO;
    set(Some(Rider { line: l.name.clone(), train: k, at: from, state: State::Steps(from, to, 0.0, false), yaw: ahead.x.atan2(-ahead.z), last: e.player.pos }));
    let now = e.time;
    e.agent.emit(now, "train_boarded", json!({"railway": l.name, "train": k, "station": t.at.map(|i| l.rail.stops[i].name.clone()), "bound_for": bound_for(l, t)}));
}

/// The way out: onto the platform beside the nearest door.
fn way_out(l: &Line, t: &Now, at: Spot, room: &Inside) -> Spot {
    Spot { u: room.door(at.u), x: platform_side(l, t) * (l.units.iter().map(|u| u.size[0]).fold(0.0, f32::max) * 0.5 + 0.95), y: PLATFORM_TOP + 0.02 }
}

/// Every frame, after the trains have moved.
pub(super) fn tick(e: &mut Engine, lines: &[Line]) {
    if lines.is_empty() && !has_button() {
        return;
    }
    let down = e.input_map.down("interact");
    let free = !e.console.open && !e.cinematic.takes_input();
    let held = HELD.swap(down, Ordering::Relaxed);
    let press = down && !held && free;
    let r = rider().take();
    match r {
        Some(r) => ride(e, lines, r, press),
        None => offer(e, lines, press),
    }
}

/// Beside a train that stands: the button takes the player aboard.
fn offer(e: &mut Engine, lines: &[Line], press: bool) {
    let mut found = None;
    if e.player.mode == Mode::Walk && !e.in_a_vehicle() && !crate::ragdoll::player_locked(e) && !crate::interact::player_locked(e) {
        let here = body_name(e);
        let p = e.player_local().as_vec3();
        for l in lines.iter().filter(|l| l.rail.body == here) {
            for k in 0..l.table.trains {
                if l.bodies[k].len() < l.units.iter().filter(|u| u.leaf.is_none()).count() {
                    continue;
                }
                let t = l.table.now(k, e.time);
                if t.at.is_none() || t.left_s < 2.0 || l.path.point(t.s as f32, 0.0).distance_squared(p) > 100.0 * 100.0 {
                    continue;
                }
                let s = spot_of(l, &t, p);
                let room = inside(&l.units);
                let out = s.x * platform_side(l, &t);
                if (1.2..5.6).contains(&out) && (-1.9..0.9).contains(&(s.y - PLATFORM_TOP)) && s.u > room.walk.0 - 1.0 && s.u < room.walk.1 + 1.0 && (s.u - room.door(s.u)).abs() < 7.0 {
                    found = Some((l, k, t, s, room));
                }
            }
        }
    }
    let was = OFFERED.swap(found.is_some(), Ordering::Relaxed);
    let Some((l, k, t, s, room)) = found else {
        if was {
            say(e, None);
        }
        return;
    };
    say(e, Some(format!("{{interact}} Board the train to {}, leaves in {}", bound_for(l, &t), clock(t.left_s))));
    if press {
        let to = Spot { u: room.door(s.u), x: 0.0, y: coaches::FLOOR_OVER_RAILS };
        enter(e, l, k, &t, s, to);
        OFFERED.store(false, Ordering::Relaxed);
    }
}

fn ride(e: &mut Engine, lines: &[Line], mut r: Rider, press: bool) {
    let line = lines.iter().find(|l| l.name == r.line && r.train < l.table.trains && l.rail.body == body_name(e));
    // (put somewhere else by a tool, a command or a loaded game, flying off, or the line is gone)
    let Some(l) = line.filter(|_| e.player.mode == Mode::Walk && e.vehicles.driving.is_none() && e.player.pos.distance(r.last) < 2.0) else {
        return leave(e, &r, None);
    };
    let t = l.table.now(r.train, e.time);
    let dt = e.frame_dt.clamp(0.0, 0.1);
    let room = inside(&l.units);
    let (_, ahead) = frame(l, &t, r.at.u);
    // the view turns with the train
    let yaw = ahead.x.atan2(-ahead.z);
    let turned = (yaw - r.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    r.yaw = yaw;
    e.player.turn(turned, 0.0);
    let stands = t.at.is_some() && t.left_s > 0.6;
    if press {
        r.state = match r.state {
            State::Steps(..) => r.state,
            _ if stands => State::Steps(Spot { y: coaches::FLOOR_OVER_RAILS, ..r.at }, way_out(l, &t, r.at, &room), 0.0, true),
            State::Stands => sit_down(e, l, &t, &room, r.at),
            State::Sits(..) => State::Stands,
        };
        if r.state == State::Stands {
            r.at.x = 0.0;
        }
    }
    let mut low = 0.0;
    match r.state {
        State::Stands => {
            let i = if e.console.open || e.cinematic.takes_input() { Default::default() } else { e.input };
            let site = e.sites[e.frame_body];
            let (ex, _, ez) = site.axes_at(e.player.pos);
            let local = |v: DVec3| Vec3::new(v.dot(ex) as f32, 0.0, v.dot(ez) as f32);
            let wish = (local(e.player.heading) * i.forward + local(e.player.right()) * i.right).clamp_length_max(1.0) * if i.run || i.sprint { 2.8 } else { 1.5 } * dt;
            r.at = room.step(Spot { y: coaches::FLOOR_OVER_RAILS, ..r.at }, wish.dot(ahead), wish.dot(right_of(ahead)));
        }
        State::Sits(u, side) => {
            r.at = Spot { u, x: side * (coaches::SEAT + 0.12), y: coaches::FLOOR_OVER_RAILS };
            low = e.player.eye_height - SEATED;
        }
        State::Steps(from, to, k, out) => {
            let k = k + dt / STEP;
            // (first to the door, then through it)
            let ease = |k: f32| k.clamp(0.0, 1.0) * k.clamp(0.0, 1.0) * (3.0 - 2.0 * k.clamp(0.0, 1.0));
            let (a, b) = (ease(k * 1.8), ease((k - 0.35) / 0.65));
            let (along, across) = (a, b);
            r.at = Spot { u: from.u + (to.u - from.u) * along, x: from.x + (to.x - from.x) * across, y: from.y + (to.y - from.y) * across };
            r.state = if k < 1.0 { State::Steps(from, to, k, out) } else { State::Stands };
            if k >= 1.0 && out {
                put(e, place(l, &t, to), 0.0);
                return leave(e, &r, t.at.map(|i| l.rail.stops[i].name.clone()));
            }
        }
    }
    // (a carriage is never quite still)
    let v = t.v.abs() as f32;
    let shake = (e.time as f32 * 7.3).sin() * (e.time as f32 * 11.9).sin() * 0.005 * (v / 20.0).min(1.0);
    put(e, place(l, &t, r.at) + Vec3::Y * shake, low);
    r.last = e.player.pos;
    let what = match (stands, t.at, r.state) {
        (_, _, State::Steps(..)) => None,
        (true, Some(i), _) => Some(format!("{}, leaves in {}   {{interact}} Get off", l.rail.stops[i].name, clock(t.left_s))),
        (_, _, s) => Some(format!("Next stop: {} in {}   {{interact}} {}", bound_for(l, &t), clock(t.left_s), if s == State::Stands { "Sit down" } else { "Stand up" })),
    };
    say(e, what);
    set(Some(r));
}

/// The nearest seat on the side the player looks to; the player looks out of the window then.
fn sit_down(e: &mut Engine, l: &Line, t: &Now, room: &Inside, at: Spot) -> State {
    let Some((u, _)) = room.seats.iter().copied().min_by(|a, b| (a.0 - at.u).abs().total_cmp(&(b.0 - at.u).abs())) else { return State::Stands };
    let (_, ahead) = frame(l, t, u);
    let site = e.sites[e.frame_body];
    let (ex, _, ez) = site.axes_at(e.player.pos);
    let right = right_of(ahead);
    let look = e.player.heading.dot(ex) as f32 * right.x + e.player.heading.dot(ez) as f32 * right.z;
    State::Sits(u, if look < 0.0 { -1.0 } else { 1.0 })
}

/// The player's feet at a point of the site's frame, the eyes `low` metres lower than those of someone who stands.
fn put(e: &mut Engine, p: Vec3, low: f32) {
    let site = e.sites[e.frame_body];
    e.player.pos = site.to_body(p.as_dvec3() - DVec3::Y * low as f64);
    e.player.vel = DVec3::ZERO;
    e.player.carried = DVec3::ZERO;
    e.player.on_ground = true;
    e.player.reorient();
}

fn leave(e: &mut Engine, r: &Rider, station: Option<String>) {
    set(None);
    say(e, None);
    let now = e.time;
    e.agent.emit(now, "train_left", json!({"railway": r.line, "train": r.train, "station": station}));
}

// ------------------------------------------------------------------ for agents

pub fn state(e: &Engine) -> Value {
    let r = rider();
    let Some(r) = r.as_ref() else { return Value::Null };
    with(|s| {
        s.lines.iter().find(|l| l.name == r.line).map_or(Value::Null, |l| {
            let t = l.table.now(r.train, e.time);
            json!({"railway": r.line, "train": r.train, "sitting": matches!(r.state, State::Sits(..)), "along_train_m": r.at.u, "speed_kmh": (t.v.abs() * 3.6).round(),
                "standing_at": t.at.map(|i| l.rail.stops[i].name.clone()), "next": bound_for(l, &t), (if t.at.is_some() { "leaves_in_s" } else { "arrives_in_s" }): t.left_s.round()})
        })
    })
}

pub fn ride_train(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let action = p.get("action").and_then(|v| v.as_str()).unwrap_or("state");
    let on = aboard();
    match action {
        "state" => {}
        "board" if on => return Err("the player is on a train already: leave first".into()),
        "board" => {
            if e.in_a_vehicle() {
                return Err("the player sits in a vehicle: get out first (vehicle_drive {id: null})".into());
            }
            let here = body_name(e);
            let me = e.player_local().as_vec3();
            let now = e.time;
            let (want, train) = (p.get("railway").and_then(|v| v.as_str()), fnum(p, "train").map(|v| v as usize));
            let lines = with(|s| std::mem::take(&mut s.lines));
            let near = lines
                .iter()
                .filter(|l| l.rail.body == here && want.is_none_or(|w| w == l.name))
                .flat_map(|l| (0..l.table.trains).filter(|k| train.is_none_or(|t| t == *k)).map(move |k| (l, k, l.table.now(k, now))))
                .min_by(|a, b| a.0.path.point(a.2.s as f32, 0.0).distance(me).total_cmp(&b.0.path.point(b.2.s as f32, 0.0).distance(me)));
            let r = match near {
                Some((l, k, t)) => {
                    let room = inside(&l.units);
                    let to = Spot { u: room.door(0.0), x: 0.0, y: coaches::FLOOR_OVER_RAILS };
                    e.player.mode = Mode::Walk;
                    put(e, place(l, &t, to), 0.0);
                    let (_, ahead) = frame(l, &t, to.u);
                    let site = e.sites[e.frame_body];
                    let (ex, _, ez) = site.axes_at(e.player.pos);
                    let way = ahead * t.dir as f32;
                    e.player.set_yaw(way.x.atan2(-way.z), ex, ez);
                    e.player.pitch = 0.0;
                    enter(e, l, k, &t, to, to);
                    Ok(())
                }
                None => Err("no such train here: get_railways lists them, plan_railways makes them".to_string()),
            };
            with(|s| s.lines = lines);
            r?;
        }
        _ if !on => return Err(format!("{action}: the player is on no train; action board first")),
        "leave" | "sit" | "stand" => {
            let lines = with(|s| std::mem::take(&mut s.lines));
            let mut r = rider().take();
            let mut res = Ok(());
            if let Some(r) = &mut r
                && let Some(l) = lines.iter().find(|l| l.name == r.line)
            {
                let t = l.table.now(r.train, e.time);
                let room = inside(&l.units);
                match action {
                    "leave" if t.at.is_none() => res = Err(format!("the train is moving: it stops in {:.0} s", t.left_s)),
                    "leave" => r.state = State::Steps(Spot { y: coaches::FLOOR_OVER_RAILS, ..r.at }, way_out(l, &t, r.at, &room), 0.0, true),
                    "sit" => r.state = sit_down(e, l, &t, &room, r.at),
                    _ => {
                        r.state = State::Stands;
                        r.at.x = 0.0;
                    }
                }
            }
            *rider() = r;
            with(|s| s.lines = lines);
            res?;
        }
        _ => return Err(format!("unknown action '{action}': board, leave, sit, stand or state")),
    }
    Ok(json!({"aboard": state(e)}))
}
