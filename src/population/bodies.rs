//! The residents the player can see: who gets an entity, how it walks (nav/crowd.rs), what it is seen doing
//! (street.rs) and which clip that is.

use super::street::{self, move_clip, shows, yaw_to, Seat, Stance, Stand};
use super::town;
use super::things;
use super::{genesis, now_hours, player_xz, sim, PopState};
use super::model::*;
use crate::charstudio::{commutes_in, dye, look_height, resident_look, Look};
use crate::engine::Engine;
use crate::nav::agents::{Agent, Behaviour, State};
use crate::nav::crowd::{self, Gait, Hold, Mover, Walker};
use crate::nav::profile::Profile;
use crate::scene::Entity;
use crate::traffic::bus::{self, Service};
use genesis::d2;
use glam::Vec3;
use serde_json::json;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

type P2 = [f32; 2];

/// New routes planned per population tick (each a fraction of a millisecond at most).
const ROUTES_PER_TICK: usize = 10;
/// People looked at in a tick because they have no route yet, or to see whether what they do shows from the street.
const ASKS_PER_TICK: usize = 400;
/// How many of those far off change from a stand-in to the body that is theirs, in a tick.
const CHANGES_PER_TICK: usize = 6;
/// So many wear one model at most while others are still being made; whoever is left is a simple figure until then.
const ALIKE: u32 = 9;
/// How many get a place to stand or sit found for them in a tick, which takes longer the more there are already.
const PLACES_PER_TICK: usize = 40;
/// In how many ticks all those indoors with nothing to show are looked at.
const QUIET_ROUNDS: usize = 6;
/// Closer than this, people come out of a door rather than being there already.
const SEEN_M: f32 = 70.0;

#[derive(Clone, Debug)]
pub struct Body {
    pub entity: u32,
    pub tier: Tier,
    /// index of their walker in `PopState::crowd`
    pub w: usize,
    /// where the entity was in the scene's list last time (checked, then searched)
    slot: usize,
    /// the entity's origin above its feet
    foot: f32,
    height: f32,
    glb: bool,
    look: Option<Look>,
    /// the model they wear, and whether their own look was there when they got it
    mesh: String,
    exact: bool,
    /// in the full body of that model: they are right in front of the camera
    close: bool,
    /// ground height under them, where it was measured, and the smoothed height they stand at
    ground: (P2, f32),
    y: f32,
    clip: &'static str,
    /// ground speed of that clip at playback speed 1, 0 when it stays on the spot
    stride: f32,
    next_clip: f64,
    /// give the new clip a phase of its own
    phase: bool,
    /// (from, until, model yaw to face, duck) in engine seconds
    pub startle: Option<(f64, f64, f32, bool)>,
    /// a clip played once: (candidates, until)
    pub once: Option<(&'static [&'static str], f64)>,
    /// someone else moves them (an interaction, npc_behave)
    lent: bool,
    /// `data.dye` of their entity
    dye: u32,
    head: Option<(Vec3, f32)>,
    sits: bool,
    /// what they have with them (things.rs), and whether some of it was bought where they come from
    things: u16,
    shopped: bool,
}

const RUNS: [&str; 3] = ["jog", "run", "sprint"];

fn find(ents: &[Entity], slot: &mut usize, id: u32) -> bool {
    if ents.get(*slot).is_some_and(|x| x.id == id) {
        return true;
    }
    // entities removed before it shift it back a little; new ones are at the end
    let hi = slot.saturating_add(1).min(ents.len());
    let lo = hi.saturating_sub(400);
    match ents[lo..hi].iter().rposition(|x| x.id == id).map(|k| lo + k).or_else(|| ents.iter().rposition(|x| x.id == id)) {
        Some(i) => {
            *slot = i;
            true
        }
        None => false,
    }
}

/// Is this resident out in the open (on foot somewhere, or standing about)?
pub fn outside(r: &Resident, now: f64) -> bool {
    match &r.trip {
        Some(t) => !t.by_car && (t.start <= now || r.spot.is_some()),
        None => r.spot.is_some(),
    }
}

/// The surface under someone: the ground, the road drawn on it, or the steps up to a door.
pub(super) fn surface(e: &Engine, p: P2) -> f32 {
    surface_fn(e)(p)
}

/// `surface` for several threads at once.
pub(super) fn surface_fn(e: &Engine) -> impl Fn(P2) -> f32 + Sync + '_ {
    let (ground, net, decks) = (e.ground_fn(), e.population.town.net.as_deref(), &*e.vehicles.decks);
    move |p| {
        let g = ground(p[0], p[1]);
        let g = net.and_then(|n| n.step_top(p)).map_or(g, |s| s.max(g));
        match decks.stand(p[0] as f64, p[1] as f64, g as f64) {
            Some(h) if (h as f32) > g - 0.05 && (h as f32) < g + 6.0 => h as f32,
            _ => g,
        }
    }
}

// ------------------------------------------------------------------ every frame

/// Walk everyone who has a body, and pose them.
pub fn frame(e: &mut Engine, dt: f32) {
    if e.population.bodies.is_empty() || dt <= 0.0 {
        return;
    }
    let Some(net) = e.population.town.net.clone() else { return };
    let t = e.time;
    let me = player_xz(e);
    // who is not ours to move right now
    let mut lent = std::mem::take(&mut e.population.lent);
    lent.clear();
    for (id, b) in &e.population.bodies {
        if e.interact.holds(b.entity) || e.nav.agents.get(&b.entity).is_some_and(|a| !a.external) {
            lent.push(*id);
        }
    }
    let movers: Vec<Mover> = crate::navmap_api::movers_on_foot(e).into_iter().map(|(pos, vel, radius)| Mover::round(pos, vel, radius)).chain(crate::traffic::world::cars_about(e, me, 160.0)).collect();
    let st = &mut e.population;
    {
        let c = e.scripts.ctx.borrow();
        for (id, b) in st.bodies.iter_mut() {
            let q = &mut st.crowd[b.w];
            b.lent = lent.contains(id);
            q.told = b.lent;
            if let Some((from, until, yaw, _)) = b.startle {
                if t >= until {
                    b.startle = None;
                } else if t >= from {
                    q.told = true;
                    q.face = Some(yaw);
                }
            }
            if b.once.is_some_and(|o| t < o.1) {
                q.told = true;
            }
            if b.lent && find(&c.entities, &mut b.slot, b.entity) {
                let x = &c.entities[b.slot];
                q.pos = [x.position[0], x.position[2]];
                q.vel = [0.0; 2];
                q.yaw = x.rotation[0].to_radians();
                b.y = x.position[1] - b.foot;
            } else if q.path.is_none() && !q.told {
                // settle onto the spot and turn to what they are doing
                if let Some(s) = st.street.stands.get(id) {
                    let d = d2(q.pos, s.at).sqrt();
                    if d > 0.03 && d < 2.5 {
                        let k = (0.7 * dt / d).min(1.0);
                        q.pos = [q.pos[0] + (s.at[0] - q.pos[0]) * k, q.pos[1] + (s.at[1] - q.pos[1]) * k];
                    }
                    q.face = Some(s.yaw);
                }
            }
        }
    }
    e.population.lent = lent;
    // the step, with the lights as they are now
    let mut people = std::mem::take(&mut e.population.crowd);
    let mut hash = std::mem::take(&mut e.population.hash);
    let own = e.population.town.signals;
    {
        let mut go = |n: Option<&crate::roadnet::RoadNetwork>| {
            let sig = |id| town::signal(n, own, id, t);
            crowd::step(&mut people, &mut hash, &crowd::Street { net: &net, movers: &movers, signal: &sig }, dt);
        };
        if crate::roadnet::tools::with_network(e, |n| go(Some(n))).is_none() {
            go(None);
        }
    }
    // heights: every frame close by, now and then further off
    // (and once a second for those who stand still: a street is drawn, or rebuilt, under their feet)
    let mut bodies = std::mem::take(&mut e.population.bodies);
    let again = |id: u32| ((t + sim::quirk(id, 24) as f64) as i64) != ((t - dt as f64 + sim::quirk(id, 24) as f64) as i64);
    for (id, b) in bodies.iter_mut().filter(|(_, b)| !b.lent) {
        let p = people[b.w].pos;
        let step = if d2(p, me) < 25.0 * 25.0 { 0.08 } else { 0.6 };
        if d2(b.ground.0, p) > step * step || again(*id) {
            b.ground = (p, surface(e, p));
        }
        let d = b.ground.1 - b.y;
        b.y = if d.abs() > 1.5 { b.ground.1 } else { b.y + d * (1.0 - (-12.0 * dt).exp()) };
    }
    pose(e, &mut bodies, &people, t, dt, me);
    e.population.bodies = bodies;
    e.population.crowd = people;
    e.population.hash = hash;
}

/// Write positions, clips, seats and looks to the entities.
fn pose(e: &mut Engine, bodies: &mut BTreeMap<u32, Body>, people: &[Walker], t: f64, dt: f32, me: P2) {
    let st = &e.population;
    let me3 = {
        let p = e.player_local();
        Vec3::new(p.x as f32, p.y as f32 + 1.62, p.z as f32)
    };
    let on_foot = !e.in_a_vehicle();
    let weather = things::Now { hour: e.settings.time_of_day, t, falling: e.settings.rain };
    let mut looks: Vec<(u32, Vec3, f32)> = vec![];
    let mut seated: Vec<u32> = vec![];
    let mut phases: Vec<(u32, f32)> = vec![];
    {
        let mut c = e.scripts.ctx.borrow_mut();
        for (id, b) in bodies.iter_mut() {
            if b.lent {
                b.clip = "";
                continue;
            }
            if !find(&c.entities, &mut b.slot, b.entity) {
                continue;
            }
            let q = &people[b.w];
            let gait = q.gait();
            let stand = if q.path.is_none() { st.street.stands.get(id) } else { None };
            let at_stand = stand.filter(|s| d2(s.at, q.pos) < 0.3 * 0.3);
            let x = &mut c.entities[b.slot];
            // which clip: a few times a second, each at their own moment
            if b.phase {
                b.phase = false;
                phases.push((b.entity, sim::quirk(*id, 21)));
            }
            let ducks = b.startle.is_some_and(|s| t >= s.0 && s.3);
            let was_moving = b.stride > 0.0;
            if b.glb && (t >= b.next_clip || (gait == Gait::Stand) == was_moving || ducks) {
                b.next_clip = t + 0.2 + 0.1 * sim::quirk(*id, 22) as f64;
                let model = e.anims.models.get(&x.mesh).and_then(|m| m.as_ref().ok());
                let name = |n: &'static str| -> &str {
                    match n {
                        "walk" => &st.settings.walk_clip,
                        "idle" => &st.settings.idle_clip,
                        _ => n,
                    }
                };
                let pick = |l: &'static [&'static str]| -> &'static str {
                    let last = l.last().copied().unwrap_or("idle");
                    match model {
                        Some(m) => l.iter().copied().find(|n| m.clip(name(n)).is_some()).unwrap_or(last),
                        None => last,
                    }
                };
                let v = q.speed_now();
                let once = b.once.filter(|o| t < o.1);
                let mut speed = 1.0;
                b.sits = false;
                b.stride = 0.0;
                let clip = if let Some((l, _)) = once {
                    pick(l)
                } else if ducks {
                    pick(&["crouch_idle", "idle"])
                } else if gait != Gait::Stand {
                    // (run at 2.2 m/s and up, walk again below 1.9)
                    let running = v > if RUNS.contains(&b.clip) { 1.9 } else { 2.3 };
                    let r = st.cache.index.get(id).and_then(|i| st.residents.get(*i));
                    let own = |n: &str| model.and_then(|m| m.clip(match n { "walk" => &st.settings.walk_clip, n => n }).map(|c| m.clips[c].speed));
                    let (c, stride) = move_clip(v, running, b.clip, x.scale[1], r, &own);
                    b.stride = stride;
                    speed = (v / stride).clamp(0.3, 1.7);
                    c
                } else if q.turning().abs() > if b.clip.starts_with("turn_") { 0.25 } else { 0.7 } && !(b.sits && b.clip.starts_with("sit")) {
                    pick(if q.turning() > 0.0 { &["turn_left", "idle"] } else { &["turn_right", "idle"] })
                } else if let Some(s) = at_stand {
                    let word = if s.circle == 0 { None } else { st.street.speaker(s.circle, t, |m| m == *id || st.street.stands.get(&m).is_some_and(|o| bodies_near(people, st, m, o))) };
                    let l = s.stance.clips(*id, t, word == Some(*id), word.is_some());
                    let c = pick(l);
                    b.sits = s.stance == Stance::Sit;
                    speed = 0.92 + 0.16 * sim::quirk(*id, 23);
                    if b.sits && !c.starts_with("sit") { "idle" } else { c }
                } else if q.hold == Hold::Kerb || q.hold == Hold::Queue {
                    pick(Stance::Queue.clips(*id, t, false, false))
                } else {
                    pick(&["idle"])
                };
                // what they have in their hands, and a clip that leaves those hands alone
                let mut has = 0;
                let clip = match st.cache.index.get(id).and_then(|i| st.residents.get(*i)).filter(|_| b.look.is_some()) {
                    Some(r) => {
                        let year = things::year_of(r, &st.places);
                        if let Some(tr) = &r.trip {
                            b.shopped = things::from_shops(r, st.town.place_at(tr.from), &st.places);
                        }
                        let lead = r.with.and_then(|l| st.residents.get(*st.cache.index.get(&l)?));
                        has = things::has(r, lead, year, &weather, b.shopped);
                        let alone = r.with.is_none() && !st.leaders.contains(id);
                        pick_one(model, things::settle(r, &mut has, clip, at_stand.map(|s| s.stance), year, &weather, alone))
                    }
                    None => clip,
                };
                if has != b.things {
                    b.things = has;
                    x.data["carry"] = json!(crate::carry::names(has));
                }
                let play = name(clip);
                if x.animation != play {
                    x.animation = play.to_string();
                    // (from one gait to another the legs carry on where they were: anim.rs)
                    b.phase = once.is_none() && !ducks && !(was_moving && b.stride > 0.0);
                }
                b.clip = clip;
                x.animation_once = once.is_some();
                if (x.animation_speed - speed).abs() > 0.04 {
                    x.animation_speed = speed;
                }
            } else if b.glb && b.stride > 0.0 {
                // the feet follow the ground speed all the time
                x.animation_speed = (q.speed_now() / b.stride).clamp(0.3, 1.7);
            } else if !b.glb {
                b.sits = at_stand.is_some_and(|s| s.stance == Stance::Sit);
            }
            // seats: a sitting clip keeps its root on the ground; without one the hips are put on the seat
            let mut y = b.y + b.foot;
            if b.sits && let Some(s) = at_stand {
                if !b.clip.starts_with("sit") {
                    if b.glb {
                        y = b.y + (s.seat - b.height * 0.52).max(-0.6);
                        seated.push(b.entity);
                    } else {
                        y = b.y + b.foot - 0.35;
                    }
                }
            }
            x.position = [q.pos[0], y, q.pos[1]];
            x.rotation[0] = q.yaw.to_degrees();
            // heads turn: to the one who speaks, to the show, to a passing player
            if b.glb && d2(q.pos, me) < 14.0 * 14.0 {
                let fwd = [q.yaw.sin(), q.yaw.cos()];
                let ahead = |p: Vec3| {
                    let d = [p.x - q.pos[0], p.z - q.pos[1]];
                    let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
                    l > 0.3 && (d[0] * fwd[0] + d[1] * fwd[1]) / l > 0.2
                };
                let near = d2(q.pos, me).sqrt();
                let glance = on_foot && near < 4.5 && ahead(me3) && sim::quirk(*id, (t / 5.0) as u64 ^ 0x99) < if near < 2.0 { 0.9 } else { 0.55 };
                let want = if glance {
                    Some(me3)
                } else {
                    at_stand.and_then(|s| {
                        if s.circle != 0 {
                            let sp = st.street.speaker(s.circle, t, |_| true).filter(|m| m != id)?;
                            let o = st.street.stands.get(&sp)?;
                            Some(Vec3::new(o.at[0], b.y + 1.55, o.at[1]))
                        } else {
                            s.look.filter(|l| d2(*l, s.at) > 0.5).map(|l| Vec3::new(l[0], b.y + 1.5, l[1]))
                        }
                    })
                };
                let (p, w) = b.head.unwrap_or((want.unwrap_or(me3), 0.0));
                let k = 1.0 - (-6.0 * dt).exp();
                let w = w + (want.map_or(0.0, |_| 0.85) - w) * k;
                let p = want.map_or(p, |a| p + (a - p) * k);
                b.head = (w > 0.02).then_some((p, w));
                if w > 0.02 {
                    looks.push((b.entity, p, w));
                }
            } else {
                b.head = None;
            }
        }
    }
    // only the nearest few turn their heads (each costs an IK pass)
    if looks.len() > 8 {
        looks.sort_by(|a, b| a.1.distance_squared(me3).total_cmp(&b.1.distance_squared(me3)));
        looks.truncate(8);
    }
    for (id, p, w) in looks {
        e.interact.layers.entry(id).or_default().look = Some((p, w));
        e.anims.wanted.insert(id);
    }
    for id in seated {
        e.interact.layers.entry(id).or_default().sit = 1.0;
        e.anims.wanted.insert(id);
    }
    for (id, f) in phases {
        e.anims.set_phase(id, f);
    }
}

/// A clip the model has: `clip`, or standing still.
fn pick_one(model: Option<&Arc<crate::anim::Model>>, clip: &'static str) -> &'static str {
    if clip.starts_with("idle_") && model.is_some_and(|m| m.clip(clip).is_none()) { "idle" } else { clip }
}

fn bodies_near(people: &[Walker], st: &PopState, id: u32, s: &Stand) -> bool {
    match st.where_w.get(&id) {
        Some(&w) => people.get(w).is_some_and(|q| q.id == id && d2(q.pos, s.at) < 0.4 * 0.4),
        None => false,
    }
}

// ------------------------------------------------------------------ four times a second

/// Read the walkers back into the residents: how far along they are, and who has arrived.
pub fn sync(e: &mut Engine, now: f64) {
    let mut lost = vec![];
    let st = &mut e.population;
    {
        let c = e.scripts.ctx.borrow();
        for (id, b) in st.bodies.iter_mut() {
            let alive = find(&c.entities, &mut b.slot, b.entity);
            let Some(&i) = st.cache.index.get(id).filter(|_| alive) else {
                lost.push(*id);
                continue;
            };
            let r = &mut st.residents[i];
            let q = &mut st.crowd[b.w];
            if b.lent {
                // a game or a conversation has them: their own plans wait
                continue;
            }
            let Some(tr) = r.trip.as_mut() else { continue };
            let (Some(path), Some(walk)) = (&q.path, &r.walk) else { continue };
            if !Arc::ptr_eq(path, walk) {
                continue;
            }
            if q.arrived {
                q.stop();
                sim::finish_trip(r, &st.places);
                // whatever they came for takes a few minutes at least, however long the way was
                // (a walk goes on, after a look round)
                r.until = r.until.max(now + if sim::strolling(r) { 0.004 } else { 0.08 });
            } else {
                let f = (q.s / path.len().max(0.1)).clamp(0.0, 0.995) as f64;
                let rest = ((path.len() - q.s) / q.speed.max(0.3) / 3600.0) as f64;
                tr.arrive = now + rest;
                tr.start = now - rest * f / (1.0 - f);
            }
        }
    }
    for id in lost {
        despawn(e, id);
    }
}

/// Seats on benches near the player.
fn seats(e: &mut Engine, me: P2) {
    if (e.time - e.population.seats_at).abs() < 3.0 {
        return;
    }
    // (looking through all there is in a city takes a while)
    let long = e.scripts.ctx.borrow().entities.len() > 20_000 && !e.population.street.seats.is_empty();
    if long && e.time - e.population.seats_at < 30.0 && e.population.seats_from.is_some_and(|p| d2(p, me) < 60.0 * 60.0) {
        return;
    }
    e.population.seats_at = e.time;
    e.population.seats_from = Some(me);
    let mut out = vec![];
    {
        let c = e.scripts.ctx.borrow();
        for x in c.entities.iter().filter(|x| x.name == "bench" || x.data.get("feature").is_some_and(|f| f == "bench")) {
            let p = [x.position[0], x.position[2]];
            if d2(p, me) > 260.0 * 260.0 {
                continue;
            }
            // 1.8 m of bench, the back at its +z side
            let y = x.rotation[0].to_radians();
            let (ax, out_) = ([y.cos(), -y.sin()], [-y.sin(), -y.cos()]);
            for k in [-0.55f32, 0.02, 0.57] {
                out.push(Seat { at: [p[0] + ax[0] * k + out_[0] * 0.04, p[1] + ax[1] * k + out_[1] * 0.04], yaw: out_[0].atan2(out_[1]), height: 0.47 });
            }
        }
    }
    e.population.street.seats = out;
}

/// The door of a bus that stands at the stop someone is walking to, when they are close enough to get there in time.
pub(super) fn catches_bus(r: &Resident, places: &[Place], now: f64, pos: P2) -> Option<P2> {
    let on_foot = r.trip.as_ref().is_some_and(|t| !t.by_car && t.start <= now);
    let stop = r.at.and_then(|p| places.get(p)).filter(|p| p.kind == BUS_OUT && on_foot && r.activity == Activity::Work)?;
    match bus::at(stop.front()) {
        Service::Here(door) if d2(pos, door.into()) < 25.0 * 25.0 => Some(door.into()),
        _ => None,
    }
}

/// Those who have reached the door of a bus are on it. It waits a while for the rest; whoever comes too late, or was
/// called away, is at the stop again for the next one.
fn get_on(st: &mut PopState) {
    let mut on = 0;
    let (index, residents, places, boarded) = (&st.cache.index, &st.residents, &st.places, &mut st.boarded);
    st.to_door.retain(|id, stop| {
        let r = index.get(id).and_then(|i| residents.get(*i));
        if r.is_some_and(|r| r.trip.is_some() && r.spot.is_none() && r.activity == Activity::Work) {
            return true;
        }
        if r.is_some_and(|r| sim::gone_to_work(r, places)) && bus::stands(*stop) {
            on += 1;
        } else {
            boarded.remove(id);
        }
        false
    });
    st.bus_riders += on;
    bus::boarding(st.to_door.values().map(|p| (*p).into()).collect());
}

/// One round of looking at everyone near the player, a share of them each frame.
#[derive(Default)]
pub(super) struct LookOut {
    /// who was near when the round began, and how many of them have been looked at
    list: Vec<u32>,
    at: usize,
    /// (distance squared, id, index): under way in the open; and those at a place, inside or in front of it
    out: Vec<(f32, u32, usize)>,
    stay: Vec<(f32, u32, usize)>,
}

/// Look at the next `share` of those near. Tens of thousands downtown, nearly all of them indoors with nothing to show:
/// those under way in the open are taken as they are, the others (`stay`) are looked at one by one in `choose`.
pub(super) fn look_out(st: &mut PopState, now: f64, time: f64, me: P2, share: usize) {
    let mut look = std::mem::take(&mut st.reach.look);
    let end = look.at.saturating_add(share).min(look.list.len());
    let near2 = st.settings.near_m * st.settings.near_m;
    let far2 = near2.max(st.settings.far_m * st.settings.far_m);
    let (residents, places, quiet, round) = (&st.residents, &st.places, &st.reach.quiet, st.reach.round);
    let sort = |list: &[u32]| {
        let (mut out, mut stay) = (vec![], vec![]);
        for i in list.iter().map(|i| *i as usize) {
            // (`quiet` ends when they set off. Should anything else have moved them, it is seen within a second:
            // looking at every one of them each time is what takes long)
            let Some(q) = quiet.get(i).filter(|q| **q <= time || i % QUIET_ROUNDS == round) else { continue };
            let Some(r) = residents.get(i) else { continue };
            let indoors = r.trip.is_none() && r.spot.is_none();
            if indoors && *q > time || !matches!(r.status, Status::Ok | Status::Injured) {
                continue;
            }
            let d = d2(sim::position(r, places, now), me);
            if d > if indoors { near2 } else { far2 } {
                continue;
            }
            if r.at.is_some() && r.trip.is_none() {
                stay.push((d, r.id, i));
            } else if outside(r, now) {
                out.push((d, r.id, i));
            }
        }
        (out, stay)
    };
    let list = &look.list[look.at..end];
    let found = if list.len() < 8192 { vec![sort(list)] } else { crate::engine::frame_pool().install(|| list.par_chunks(1024).map(sort).collect()) };
    look.at = end;
    for (out, stay) in found {
        look.out.extend(out);
        look.stay.extend(stay);
    }
    st.reach.look = look;
}

/// Pick who gets an entity, give them their walks and stands, and spawn and remove entities to match.
pub fn choose(e: &mut Engine, now: f64) {
    let Some(net) = e.population.town.net.clone() else { return };
    let me = player_xz(e);
    seats(e, me);
    let hour = e.settings.time_of_day;
    let rain = sim::rain();
    let settle = e.time < e.population.settle_until;
    let st = &mut e.population;
    let near2 = st.settings.near_m * st.settings.near_m;
    let time = e.time;
    // stands: kept while their owner stands there or is on the way
    let (index, residents) = (&st.cache.index, &st.residents);
    st.street.prune(|id, s| {
        index.get(&id).map(|i| &residents[*i]).is_some_and(|r| match &r.trip {
            Some(t) => d2(t.to, s.at) < 0.04 || t.start > now && r.spot.is_some_and(|p| d2(p, s.at) < 0.04),
            None => r.spot.is_some_and(|p| d2(p, s.at) < 0.04),
        })
    });
    get_on(st);
    let part = std::time::Instant::now();
    let mut cands: Vec<(f32, u32, usize)> = std::mem::take(&mut st.cands);
    cands.clear();
    let mut fresh = 0;
    // (most have been looked at in the frames since the last time; after a jump of the clock all of them are new)
    if settle || st.at_once {
        st.reach.look = Default::default();
    }
    if st.reach.look.list.is_empty() {
        st.reach.look.list.clone_from(&st.reach.near);
    }
    look_out(st, now, time, me, usize::MAX);
    let look = std::mem::take(&mut st.reach.look);
    st.reach.round = (st.reach.round + 1) % QUIET_ROUNDS;
    st.reach.look.list.clone_from(&st.reach.near);
    let same = |st: &PopState, i: usize, id: u32| st.residents.get(i).is_some_and(|r| r.id == id);
    for (d, id, i) in look.out {
        if !same(st, i, id) || !outside(&st.residents[i], now) {
            continue;
        }
        // nearly at the stop, and the bus is there: run for it
        let r = &st.residents[i];
        if let Some(door) = catches_bus(r, &st.places, now, sim::position(r, &st.places, now)).filter(|_| st.boarded.get(&id).is_none_or(|until| *until <= now)) {
            st.boarded.insert(id, now + 1.0);
            st.to_door.extend(r.at.map(|p| (id, st.places[p].front())));
            let r = &mut st.residents[i];
            sim::walk_to(r, &st.places, now, door, true);
            r.spot = None;
        }
        cands.push((d, id, i));
    }
    let (mut asked, mut found) = (0, 0);
    // (whoever is in the open first: there are thousands at their desks in a dense centre, and so many a tick)
    let (open, inside): (Vec<_>, Vec<_>) = look.stay.into_iter().partition(|(_, _, i)| st.residents.get(*i).and_then(|r| st.places.get(r.at?)).is_some_and(|p| p.offer_bits() & 1 << 11 != 0));
    for (d, id, i) in open.into_iter().chain(inside) {
        if !same(st, i, id) || st.residents[i].trip.is_some() {
            continue;
        }
        let r = &st.residents[i];
        let Some(pi) = r.at else { continue };
        let p = &st.places[pi];
        let stand = st.street.stands.get(&r.id);
        // at the bus stop: into the bus that stands there, and gone until the evening
        if p.kind == BUS_OUT {
            if st.boarded.get(&r.id).is_some_and(|until| *until > now) {
                continue;
            }
            if let (Some(spot), Service::Here(door)) = (r.spot, bus::at(p.front())) {
                if d2(spot, door.into()) < 22.0 * 22.0 {
                    st.boarded.insert(r.id, now + 1.0);
                    st.to_door.insert(r.id, p.front());
                    let r = &mut st.residents[i];
                    sim::walk_to(r, &st.places, now, door.into(), false);
                    r.spot = None;
                }
                cands.push((d, st.residents[i].id, i));
                continue;
            }
        }
        if r.spot.is_none() {
            // (so many a tick, the others with the next: whoever has been asked is not asked again for a while)
            asked += 1;
            if asked > ASKS_PER_TICK || !settle && found > PLACES_PER_TICK {
                continue;
            }
            // is there something of what they do here that shows from the street? (asked again now and then)
            st.reach.quiet[i] = if p.kind == BUS_OUT { 0.0 } else { time + 15.0 + 15.0 * sim::quirk(r.id, 71) as f64 };
            let stay = (r.until * 8.0) as i64;
            if r.until > now + 0.01 && st.no_room.get(&r.id) != Some(&stay) && let Some(want) = shows(r, p, hour, rain) {
                found += 1;
                match st.street.take(r, pi, p, want, &net).map(|s| s.at) {
                    Some(at) => {
                        let r = &mut st.residents[i];
                        if d < SEEN_M * SEEN_M && !settle {
                            sim::walk_to(r, &st.places, now, at, false);
                        } else {
                            r.spot = Some(at);
                        }
                        cands.push((d, r.id, i));
                    }
                    None => {
                        st.no_room.insert(r.id, stay);
                    }
                }
            }
        } else {
            if stand.is_some_and(|s| s.place == Some(pi)) && r.activity != Activity::React && shows(r, p, hour, rain).is_none() || sim::left_outside(r, &st.places, stand.is_some()) {
                // the break is over, the rain is here, or there is nothing for them to do out here: back in
                let to = p.front();
                let r = &mut st.residents[i];
                sim::walk_to(r, &st.places, now, to, false);
                r.spot = None;
            }
            cands.push((d, st.residents[i].id, i));
        }
    }
    let part = st.parts.note("choose: who", part);
    if st.boarded.len() > 512 {
        st.boarded.retain(|_, until| *until > now);
    }
    if st.no_room.len() > 4096 {
        st.no_room.clear();
    }
    cands.sort_by(|a, b| a.0.total_cmp(&b.0));
    // routes for those on their way
    st.town.collect();
    let mut asks = 0;
    for &(d, id, i) in &cands {
        let r = &st.residents[i];
        let Some(t) = r.trip.as_ref().filter(|t| t.start <= now && r.walk.is_none() && !t.by_car) else { continue };
        // (the nearest first, the others with the next ticks)
        asks += 1;
        if asks > ASKS_PER_TICK {
            break;
        }
        // close by and not far: at once, else on another thread while they are on their way
        let at_once = fresh < ROUTES_PER_TICK && d < 120.0 * 120.0 && d2(t.from, t.to) < 700.0 * 700.0;
        // where they are going to be seen, if they are: straight there
        let mut to = t.to;
        let mut hold = None;
        if at_once
            && let Some(pi) = r.at
            && r.spot.is_none()
            && r.with.is_none()
            && d2(to, st.places[pi].front()) < 0.04
            && !st.leaders.contains(&id)
        {
            // (what shows depends on when the stay ends, which moves a little until they get there: fix it now)
            if let Some(want) = shows(r, &st.places[pi], hour, rain) {
                hold = st.street.take(r, pi, &st.places[pi], want, &net).map(|s| s.at);
            }
        }
        if let Some(h) = hold {
            to = h;
        }
        let from = match st.bodies.get(&id) {
            Some(b) => st.crowd[b.w].pos,
            None => t.from,
        };
        let from = if st.bodies.contains_key(&id) && d2(from, t.from) < 1.0 { t.from } else { from };
        // (people out for a walk stop at fronts of houses that they do not go into, and set off again from there)
        let doors = [!st.bodies.contains_key(&id), r.at.is_some_and(|p| d2(to, st.places[p].front()) < 0.04)];
        let path = if at_once { st.town.route(&st.places, from, to, doors, &mut fresh) } else { st.town.route_later(&st.places, from, to, doors) };
        let Some(path) = path else { continue };
        let r = &mut st.residents[i];
        let speed = sim::walk_speed(r, r.trip.as_ref().is_some_and(|t| t.hurry));
        let t = r.trip.as_mut().unwrap();
        // they have been under way for a while when the player only now comes near
        let gone = if st.bodies.contains_key(&id) { 0.0 } else { ((now - t.start) / (t.arrive - t.start).max(1e-9)).clamp(0.0, 0.98) };
        let whole = (path.len() / speed / 3600.0) as f64;
        t.to = to;
        t.from = from;
        t.start = now - whole * gone;
        t.arrive = t.start + whole.max(1e-6);
        if hold.is_some() {
            r.spot = None;
        }
        r.walk = Some(path);
    }
    st.town.send();
    st.parts.note("choose: routes", part);
    st.cands = cands;
    st.chosen = true;
    st.chosen_at = me;
}

/// So many residents can have a body that moves: `limit` at most, and no more than the vertices for animated models allow
/// (`animated_vertex_budget`), of which others may have taken a part. Past it they would stand there in their rest pose,
/// arms held out. `all`: the vertices of everything animated now, `theirs`: those of the `n` residents among them.
pub(super) fn that_fit(limit: usize, budget: usize, all: usize, theirs: usize, n: usize) -> usize {
    // (a few bodies say little about the rest: some crowd bodies of the usual size are counted with them)
    let each = (theirs + 8 * 11_000) / (n + 8);
    limit.min(budget.saturating_sub(all.saturating_sub(theirs)) / each.max(1))
}

/// The other half, a frame later: who of those chosen has a body, and which.
pub fn embody(e: &mut Engine, now: f64) {
    let me = player_xz(e);
    let part = std::time::Instant::now();
    let st = &mut e.population;
    let near2 = st.settings.near_m * st.settings.near_m;
    let cold = st.cold;
    let mut cands = std::mem::take(&mut st.cands);
    // (someone may have cleared a town since)
    cands.retain(|c| st.residents.get(c.2).is_some_and(|r| r.id == c.1));
    let (max_full, max_near, full2) = (st.settings.max_full, st.settings.max_near, st.settings.full_m.powi(2));
    let most = if st.settings.mesh == "generated" {
        let (theirs, n) = e.anims.vertices_of(st.bodies.values().map(|b| b.entity));
        that_fit(max_full + max_near, e.settings.animated_vertex_budget as usize, e.anims.vertices(), theirs, n)
    } else {
        max_full + max_near
    };
    let mut want: BTreeMap<u32, (Tier, usize)> = BTreeMap::new();
    let (mut nf, mut nn) = (0, 0);
    st.figures.clear();
    for &(d, id, i) in &cands {
        let r = &st.residents[i];
        if r.trip.is_some() && r.walk.is_none() && !st.bodies.contains_key(&id) {
            continue; // their way is not known yet
        }
        if d < full2 && nf < max_full && nf + nn < most {
            want.insert(id, (Tier::Full, i));
            nf += 1;
        } else if d < near2 && nn < max_near && nf + nn < most {
            want.insert(id, (Tier::Near, i));
            nn += 1;
        } else if r.walk.is_some() || r.trip.is_none() {
            st.figures.push(i as u32);
        }
    }
    // a little slack before removing, so people at the edge don't flicker
    let keep2 = near2 * 1.2;
    let slack = st.bodies.len() <= if most < max_full + max_near { most } else { most + 10 };
    let gone: Vec<u32> = st
        .bodies
        .keys()
        .copied()
        .filter(|id| {
            !want.contains_key(id)
                && !st.cache.index.get(id).is_some_and(|&i| {
                    let r = &st.residents[i];
                    slack && outside(r, now) && d2(sim::position(r, &st.places, now), me) < keep2
                })
        })
        .collect();
    despawn_list(e, &gone);
    wardrobe(e, &cands, cold);
    close_up(e);
    let mut missing = std::mem::take(&mut e.population.to_spawn);
    missing.clear();
    for &(d, id, i) in &cands {
        let Some(&(tier, _)) = want.get(&id) else { continue };
        if !e.population.bodies.contains_key(&id) {
            missing.push((id, tier));
            // (a simple figure walks there until their turn comes, but not close by)
            // (nobody at all is better there than a doll of a few boxes: after an update every body is made anew)
            if d > 40.0 * 40.0 {
                e.population.figures.push(i as u32);
            }
            continue;
        }
        let st = &mut e.population;
        let b = st.bodies.get_mut(&id).unwrap();
        b.tier = tier;
        let r = &st.residents[i];
        let q = &mut st.crowd[b.w];
        q.simple = tier != Tier::Full;
        settle_walker(q, r, &st.leaders);
        if let Some(a) = e.nav.agents.get_mut(&b.entity).filter(|a| a.external) {
            a.state = if q.path.is_some() { State::Moving } else { State::Idle };
        }
    }
    missing.reverse();
    e.population.to_spawn = missing;
    e.population.cands = cands;
    e.population.parts.note("choose: bodies", part);
}

/// Give the next few who need one a body. A body costs the frame it appears in (its place in the vertex buffer, its
/// first pose), so there are at most two a frame, four when everyone is missing after a jump of the clock.
pub fn spawn_some(e: &mut Engine) {
    if e.population.to_spawn.is_empty() {
        return;
    }
    let cold = e.population.cold;
    let now = now_hours(e);
    let mut worn = worn(&e.population);
    let mut left = if e.population.at_once { usize::MAX } else if e.time < e.population.settle_until { 4 } else { 2 };
    while left > 0
        && let Some((id, tier)) = e.population.to_spawn.pop()
    {
        // (things may have changed since they were chosen)
        let st = &e.population;
        let Some(i) = st.cache.index.get(&id).copied().filter(|i| outside(&st.residents[*i], now) && !st.bodies.contains_key(&id)) else { continue };
        if spawn(e, id, i, tier, cold, &mut worn) {
            left -= 1;
        }
    }
}

/// How far to the right of the middle of the pavement someone walks by themselves: people use most of its width,
/// where one line for everybody made a file of them and left a wide pavement empty.
pub fn own_line(id: u32) -> f32 {
    1.7 * sim::quirk(id, 31) - 0.4
}

/// The same for the one who leads a pair or a family: the second goes to the right of them.
fn company_line(first: u32) -> f32 {
    0.4 * sim::quirk(first, 31) - 0.5
}

/// Give a walker the walk and the pace their resident has now.
fn settle_walker(q: &mut Walker, r: &Resident, leaders: &std::collections::HashSet<u32>) {
    let hurry = r.trip.as_ref().is_some_and(|t| t.hurry);
    match (&r.trip, &r.walk) {
        (Some(t), Some(w)) if t.arrive > t.start => {
            if !q.path.as_ref().is_some_and(|p| Arc::ptr_eq(p, w)) {
                let s = w.project_near(q.pos, 0.0, 0.0, w.len().min(12.0));
                q.follow(w.clone(), s);
                q.face = None;
            }
            q.speed = sim::walk_speed(r, hurry);
        }
        (Some(_), None) => {} // the route comes with the next tick
        _ => {
            if q.path.is_some() {
                q.stop();
            }
        }
    }
    q.with = r.with;
    q.lane = match r.with {
        // (beside the first or behind: nav::crowd decides when it sees them)
        Some(first) => company_line(first) + 0.82,
        None if leaders.contains(&r.id) => company_line(r.id),
        None => own_line(r.id),
    };
    q.radius = if r.age < 13.0 { 0.2 } else { 0.27 };
}

fn look_of(r: &Resident, places: &[Place], cold: bool) -> Look {
    let there = r.trip.is_none() || commutes_in(&r.occupation);
    let job = there && r.workplace.is_some() && r.occupation != "student" && (r.activity == Activity::Work || r.activity == Activity::Eat && r.at == r.workplace);
    let look = resident_look(r.female, r.age, r.looks.skin, r.id, &r.occupation, &r.wealth, job, cold);
    places.get(r.home).and_then(|p| Some((p.year?, &p.region))).map_or(look, |(y, region)| look.in_year(y, region, cold))
}

/// Have the bodies made that the people nearest the player need, and change stand-ins for the real thing where it
/// does not show.
fn wardrobe(e: &mut Engine, cands: &[(f32, u32, usize)], cold: bool) {
    if e.population.settings.mesh != "generated" {
        return;
    }
    let mut w = std::mem::take(&mut e.population.wardrobe);
    let st = &e.population;
    let wanted: Vec<Look> = cands.iter().take(st.settings.max_full + st.settings.max_near).map(|(_, _, i)| look_of(&st.residents[*i], &st.places, cold)).collect();
    let mut worn = worn(st);
    if let Some(old) = w.make_room(&wanted, &worn) {
        e.drop_model(&old);
    }
    w.tick(wanted.into_iter(), &mut e.anims);
    // someone who has got to work, or left it, is dressed for something else now
    let most = e.population.settings.max_full + e.population.settings.max_near;
    for (_, id, i) in cands.iter().take(most) {
        let l = look_of(&e.population.residents[*i], &e.population.places, cold);
        if let Some(b) = e.population.bodies.get_mut(id).filter(|b| b.look.is_some_and(|o| o != l)) {
            b.look = Some(l);
            b.exact = false;
        }
    }
    let twins = twins(&e.population);
    // a few changes of clothes a tick, a long way off (at once when a picture waits)
    let (most, near) = if e.population.at_once { (usize::MAX, 0.0) } else { (CHANGES_PER_TICK, 55.0f32 * 55.0) };
    let (mut changes, mut same) = (vec![], vec![]);
    let mut tries = most;
    for (_, id, _) in cands.iter().filter(|c| c.0 >= near) {
        let Some(b) = e.population.bodies.get(id).filter(|b| !b.lent) else { continue };
        let twin = twins.contains(id);
        if b.exact {
            if !twin || tries == 0 {
                continue;
            }
            tries -= 1;
        }
        if let Some(l) = b.look
            && let Some((path, true)) = w.pick(&l, &worn_round(&e.population, &worn, *id, e.population.crowd.get(b.w).map_or([0.0; 2], |q| q.pos)))
        {
            // (a double who finds nothing better stays as they are)
            if b.mesh == path || twin && b.exact && near_in(&e.population, path, *id) >= near_in(&e.population, &b.mesh, *id) {
                same.push(*id);
                continue;
            }
            let path = path.to_string();
            *worn.entry(path.clone()).or_insert(0) += 1;
            changes.push((*id, path));
            if changes.len() >= most {
                break;
            }
        }
    }
    for id in same {
        if let Some(b) = e.population.bodies.get_mut(&id) {
            b.exact = true;
        }
    }
    for (id, path) in changes {
        let dye = dye(id, w.own_clothes(&path), e.population.bodies.get(&id).and_then(|b| b.look).is_some_and(|l| l.era != 0));
        let at = e.population.bodies.get(&id).and_then(|b| e.population.crowd.get(b.w)).map_or([0.0; 2], |q| q.pos);
        let dye = apart(&e.population, id, dye, at);
        let Some(b) = e.population.bodies.get_mut(&id) else { continue };
        b.dye = dye;
        let mut c = e.scripts.ctx.borrow_mut();
        if find(&c.entities, &mut b.slot, b.entity) {
            c.entities[b.slot].mesh.clone_from(&path);
            c.entities[b.slot].data["dye"] = json!(dye);
        }
        b.mesh = path;
        b.exact = true;
        b.close = false;
        b.phase = true;
    }
    // those who have come to stand beside somebody in a robe of the same dye, as far off as the changes above
    let alike = alike(&e.population);
    for (_, id, _) in cands.iter().filter(|c| c.0 >= near && alike.contains(&c.1)).take(most) {
        let Some((old, at)) = e.population.bodies.get(id).filter(|b| !b.lent).and_then(|b| Some((b.dye, e.population.crowd.get(b.w)?.pos))) else { continue };
        let dye = apart(&e.population, *id, old, at);
        let Some(b) = e.population.bodies.get_mut(id).filter(|_| dye != old) else { continue };
        let mut c = e.scripts.ctx.borrow_mut();
        if find(&c.entities, &mut b.slot, b.entity) {
            c.entities[b.slot].data["dye"] = json!(dye);
            b.dye = dye;
        }
    }
    e.population.wardrobe = w;
}

/// Those nearer than this get their full body (fingers with nails, cloth in fine folds, all their hair), and give it back
/// beyond the second distance, m.
const CLOSE_M: [f32; 2] = [8.0, 11.0];
/// So many at a time: each is as many vertices as six of the crowd.
const CLOSE_MOST: usize = 6;
/// Vertices kept free for them.
pub const CLOSE_VERTICES: usize = CLOSE_MOST * 75_000;

/// The crowd is made of light bodies. Whoever stands right in front of the camera wears the same person's full one.
fn close_up(e: &mut Engine) {
    if e.population.settings.mesh != "generated" {
        return;
    }
    let now = e.time;
    let me = player_xz(e);
    let room = (e.settings.animated_vertex_budget as usize).saturating_sub(e.anims.vertices()) / 75_000;
    let mut w = std::mem::take(&mut e.population.wardrobe);
    let st = &e.population;
    let mut near: Vec<(f32, u32)> = st
        .bodies
        .iter()
        .filter(|(_, b)| b.look.is_some())
        .filter_map(|(id, b)| {
            let d = d2(st.crowd.get(b.w)?.pos, me);
            let most = CLOSE_M[b.close as usize];
            // (those who have it keep it before somebody as near who has not: nobody changes to and fro)
            (d < most * most).then_some((if b.close { d * 0.7 } else { d }, *id))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    near.truncate(CLOSE_MOST);
    let old = w.tick_close(near.iter().filter_map(|(_, id)| st.bodies.get(id)).map(|b| b.mesh.as_str()), &mut e.anims, now);
    let (mut new, at_once) = (0, e.population.at_once);
    for (id, b) in e.population.bodies.iter_mut() {
        let on = near.iter().any(|n| n.1 == *id);
        if !on && !b.close {
            continue;
        }
        let full = if on { w.close(&b.mesh, now) } else { None };
        // (one a tick: the first frame that shows a body uploads it)
        if full.is_some() == b.close || !b.close && (new > 0 && !at_once || new >= room) {
            continue;
        }
        let mut c = e.scripts.ctx.borrow_mut();
        if find(&c.entities, &mut b.slot, b.entity) {
            new += !b.close as usize;
            c.entities[b.slot].mesh = full.unwrap_or(&b.mesh).to_string();
            b.close = !b.close;
        }
    }
    e.population.wardrobe = w;
    if let Some(old) = old {
        e.drop_model(&old);
    }
}

/// Nobody walks beside their double, m: and least of all this close to them.
const DOUBLES_M: f32 = 45.0;
const TWINS_M: f32 = 18.0;

/// `worn` as it looks to somebody at `at`: a model that someone round them wears counts as worn by several more, so
/// that they come in another one.
fn worn_round(st: &PopState, worn: &HashMap<String, u32>, me: u32, at: P2) -> HashMap<String, u32> {
    let mut m = worn.clone();
    for (id, b) in st.bodies.iter().filter(|(_, b)| b.look.is_some()) {
        let Some(d) = st.crowd.get(b.w).map(|q| d2(q.pos, at)).filter(|d| *id != me && *d < DOUBLES_M * DOUBLES_M) else { continue };
        *m.entry(b.mesh.clone()).or_insert(0) += if d < TWINS_M * TWINS_M { 12 } else { 4 };
    }
    m
}

/// How many people close to `me` wear the model `path`.
fn near_in(st: &PopState, path: &str, me: u32) -> usize {
    let Some(at) = st.bodies.get(&me).and_then(|b| st.crowd.get(b.w)).map(|q| q.pos) else { return 0 };
    st.bodies.iter().filter(|(id, b)| **id != me && b.mesh == path && st.crowd.get(b.w).is_some_and(|q| d2(q.pos, at) < TWINS_M * TWINS_M)).count()
}

/// Those who have walked up to somebody in the same model.
fn twins(st: &PopState) -> std::collections::HashSet<u32> {
    let mut by: HashMap<&str, Vec<(u32, P2)>> = HashMap::new();
    for (id, b) in st.bodies.iter().filter(|(_, b)| b.look.is_some()) {
        if let Some(q) = st.crowd.get(b.w) {
            by.entry(&b.mesh).or_default().push((*id, q.pos));
        }
    }
    let mut out = std::collections::HashSet::new();
    for l in by.values() {
        for (k, a) in l.iter().enumerate() {
            for b in l[k + 1..].iter().filter(|b| d2(a.1, b.1) < TWINS_M * TWINS_M) {
                out.insert(a.0.max(b.0));
            }
        }
    }
    out
}

/// Dyes from before 1900 (charstudio `dye`: 3 in its last two bits) in a robe, tunic or gown, whose colour is the next four
/// bits (entity.wgsl `redye`).
fn robe(dye: u32) -> Option<usize> {
    (dye & 3 == 3).then_some((dye >> 2 & 15) as usize)
}

/// `dye` for `me` at `at`, its robe in a colour that nobody near them wears.
fn apart(st: &PopState, me: u32, dye: u32, at: P2) -> u32 {
    if robe(dye).is_none() {
        return dye;
    }
    apart_from(dye, st.bodies.iter().filter(|(id, _)| **id != me).filter_map(|(_, b)| Some((b.dye, d2(st.crowd.get(b.w)?.pos, at)))))
}

/// `dye` with its robe in the colour that the fewest of `others` (dye, metres squared) wear, its own one if nobody does. By
/// chance alone three of sixteen colours met in one group often enough, and read as copies.
pub fn apart_from(dye: u32, others: impl Iterator<Item = (u32, f32)>) -> u32 {
    let Some(own) = robe(dye) else { return dye };
    let mut n = [0u32; 16];
    for (other, d) in others.filter(|o| o.1 < TWINS_M * TWINS_M) {
        if let Some(k) = robe(other) {
            // (most of all not that of the one they talk to)
            n[k] += if d < 6.0 * 6.0 { 8 } else { 1 };
        }
    }
    let k = (0..16).map(|i| (own + i * 5) % 16).min_by_key(|k| n[*k]).unwrap_or(own);
    dye & !(15 << 2) | (k as u32) << 2
}

/// Those within a few steps of somebody in a robe of the same colour.
fn alike(st: &PopState) -> std::collections::HashSet<u32> {
    let mut by: [Vec<(u32, P2)>; 16] = Default::default();
    for (id, b) in &st.bodies {
        if let (Some(k), Some(q)) = (robe(b.dye), st.crowd.get(b.w)) {
            by[k].push((*id, q.pos));
        }
    }
    let mut out = std::collections::HashSet::new();
    for l in &by {
        for (k, a) in l.iter().enumerate() {
            out.extend(l[k + 1..].iter().filter(|b| d2(a.1, b.1) < 7.0 * 7.0).map(|b| a.0.max(b.0)));
        }
    }
    out
}

/// How many wear each model.
fn worn(st: &PopState) -> HashMap<String, u32> {
    let mut m = HashMap::new();
    for b in st.bodies.values().filter(|b| b.look.is_some()) {
        match m.get_mut(&b.mesh) {
            Some(n) => *n += 1,
            None => {
                m.insert(b.mesh.clone(), 1);
            }
        }
    }
    m
}

fn body_color(r: &Resident) -> [f32; 3] {
    let c = r.looks.clothes;
    [0.15 + c[0] * 0.7, 0.15 + c[1] * 0.6, 0.15 + c[2] * 0.7]
}

/// Give a resident an entity. False when their body is not made yet.
fn spawn(e: &mut Engine, id: u32, i: usize, tier: Tier, cold: bool, worn: &mut HashMap<String, u32>) -> bool {
    let now = now_hours(e);
    let st = &e.population;
    let r = &st.residents[i];
    let h = r.looks.height_m.clamp(0.8, 2.1);
    let generated = st.settings.mesh == "generated";
    let look = look_of(r, &st.places, cold);
    let (mesh, exact) = if generated {
        match st.wardrobe.pick(&look, &worn_round(st, worn, id, sim::position(r, &st.places, now))) {
            Some((p, _)) if st.wardrobe.filling() && worn.get(p).is_some_and(|n| *n >= ALIKE) => return false,
            Some((p, x)) => {
                let p = p.to_string();
                *worn.entry(p.clone()).or_insert(0) += 1;
                (p, x)
            }
            None => return false,
        }
    } else {
        (st.settings.mesh.clone(), true)
    };
    let glb = mesh.ends_with(".glb") || mesh.ends_with(".gltf");
    let made = if generated { look_height(&look) } else { 1.75 };
    let (scale, foot) = if glb { ([h / made; 3], 0.0) } else { ([0.42 * h / 1.75, h, 0.42 * h / 1.75], h * 0.5) };
    let stand = st.street.stands.get(&id).filter(|_| r.trip.is_none());
    // where along their walk they are, heading that way
    let (p, yaw, s) = match (&r.trip, &r.walk) {
        (Some(t), Some(w)) => {
            let f = ((now - t.start) / (t.arrive - t.start).max(1e-9)).clamp(0.0, 1.0) as f32;
            let s = f * w.len();
            let (p, d) = w.at(s);
            (p, d[0].atan2(d[1]), s)
        }
        _ => {
            let p = sim::position(r, &st.places, now);
            (p, stand.map_or(sim::quirk(id, 9) * 6.0, |s| s.yaw), 0.0)
        }
    };
    let mut q = Walker::new(id, p, yaw, sim::walk_speed(r, false));
    if let (Some(_), Some(w)) = (&r.trip, &r.walk) {
        q.follow(w.clone(), s);
        let v = q.speed * if s > 3.0 { 1.0 } else { 0.3 };
        q.vel = [yaw.sin() * v, yaw.cos() * v];
    }
    q.simple = tier != Tier::Full;
    settle_walker(&mut q, r, &st.leaders);
    let clip = if r.trip.is_some() { &st.settings.walk_clip } else { &st.settings.idle_clip };
    let y = surface(e, p);
    let dye = if generated { apart(st, id, dye(id, st.wardrobe.own_clothes(&mesh), look.era != 0), p) } else { 0 };
    let ent = Entity {
        name: r.name.clone(),
        mesh: mesh.clone(),
        position: [p[0], y + foot, p[1]],
        rotation: [yaw.to_degrees(), 0.0, 0.0],
        scale,
        color: if generated { [1.0; 3] } else { body_color(r) },
        tags: vec!["npc".into(), "resident".into(), "lod_transient".into(), format!("resident:{id}")],
        data: json!({"resident": id, "occupation": r.occupation, "activity": r.activity.name(), "dye": dye}),
        animation: if glb { clip.clone() } else { String::new() },
        ..Default::default()
    };
    let profile = profile_for(r);
    let entity = e.spawn_entity(ent);
    // registered as a walker someone else moves: traffic gives way to it, tools see it, the planner leaves it be
    let mut a = Agent::new(entity, profile, Behaviour::Idle, foot);
    a.external = true;
    e.nav.agents.insert(entity, a);
    let st = &mut e.population;
    let w = st.crowd.len();
    st.crowd.push(q);
    st.where_w.insert(id, w);
    st.bodies.insert(id, Body { entity, tier, w, slot: usize::MAX, foot, height: h, glb, look: generated.then_some(look), mesh, exact, close: false, ground: (p, y), y, clip: "", stride: 0.0, next_clip: 0.0, phase: true, startle: None, once: None, lent: false, head: None, sits: false, things: 0, shopped: false, dye });
    true
}

fn profile_for(r: &Resident) -> Profile {
    let name = if r.age < 13.0 { "child" } else if r.age > 72.0 { "elder" } else { "walker" };
    Profile::preset(name).unwrap_or_default()
}

fn forget(st: &mut PopState, id: u32) -> Option<u32> {
    let b = st.bodies.remove(&id)?;
    st.where_w.remove(&id);
    if b.w < st.crowd.len() {
        st.crowd.swap_remove(b.w);
        if let Some(m) = st.crowd.get(b.w).map(|q| q.id) {
            if let Some(o) = st.bodies.get_mut(&m) {
                o.w = b.w;
            }
            st.where_w.insert(m, b.w);
        }
    }
    Some(b.entity)
}

fn despawn(e: &mut Engine, id: u32) {
    despawn_list(e, &[id]);
}

fn despawn_list(e: &mut Engine, ids: &[u32]) {
    if ids.is_empty() {
        return;
    }
    let gone: std::collections::HashSet<u32> = ids.iter().filter_map(|id| forget(&mut e.population, *id)).collect();
    for x in &gone {
        e.nav.agents.remove(x);
    }
    // (they came last, so they are looked for from the end: a city has a hundred thousand entities before them)
    let mut c = e.scripts.ctx.borrow_mut();
    let mut left = gone.len();
    let first = c.entities.iter().rposition(|x| {
        left -= gone.contains(&x.id) as usize;
        left == 0
    });
    let from = first.unwrap_or(0);
    let tail = c.entities.split_off(from);
    c.entities.extend(tail.into_iter().filter(|x| !gone.contains(&x.id)));
}

pub fn despawn_all(e: &mut Engine) {
    let ids: Vec<u32> = e.population.bodies.keys().copied().collect();
    despawn_list(e, &ids);
    // stray bodies (after loading a scene that still had some)
    let stray: std::collections::HashSet<u32> = e.scripts.ctx.borrow().entities.iter().filter(|x| x.tags.iter().any(|t| t == "resident")).map(|x| x.id).collect();
    if !stray.is_empty() {
        for id in &stray {
            e.nav.agents.remove(id);
        }
        e.scripts.ctx.borrow_mut().entities.retain(|x| !stray.contains(&x.id));
    }
}

/// Make someone jump: they stop, turn to it (and duck) for a moment. `delay` seconds from now.
pub fn startle(st: &mut PopState, id: u32, t: f64, delay: f32, secs: f32, at: P2, duck: bool) {
    let Some(b) = st.bodies.get_mut(&id) else { return };
    let q = &st.crowd[b.w];
    let from = t + delay as f64;
    b.startle = Some((from, from + secs as f64, yaw_to(q.pos, at), duck));
}

/// Someone walked into them: a stumble, and a look at who it was.
pub fn stumble(st: &mut PopState, id: u32, t: f64, at: P2) {
    let Some(b) = st.bodies.get_mut(&id) else { return };
    let q = &mut st.crowd[b.w];
    if b.once.is_some_and(|o| t < o.1 + 1.5) {
        return;
    }
    let d = d2(q.pos, at).sqrt().max(0.05);
    q.vel = [(q.pos[0] - at[0]) / d * 1.1, (q.pos[1] - at[1]) / d * 1.1];
    b.once = Some((&["hit_chest", "idle"], t + 0.7));
    b.next_clip = 0.0;
    b.startle = Some((t + 0.5, t + 2.0 + sim::quirk(id, 41) as f64, yaw_to(q.pos, at), false));
}

/// People watching something at `at`: the given residents walk to a ring round it.
#[allow(clippy::too_many_arguments)]
pub fn gather(st: &mut PopState, who: &[usize], at: P2, first: f32, arc: f32, facing: f32, stance: Stance, now: f64, until: f64) -> Vec<u32> {
    let Some(net) = st.town.net.clone() else { return vec![] };
    let taken: Vec<P2> = st.street.stands.values().map(|s| s.at).filter(|p| d2(*p, at) < 400.0).collect();
    let mut spots = street::ring(&net, at, facing, arc, first, who.len(), &taken);
    let mut out = vec![];
    for &i in who {
        if spots.is_empty() {
            break;
        }
        // the nearest free spot of the front rows
        let from = sim::position(&st.residents[i], &st.places, now);
        let k = (0..spots.len()).min_by(|a, b| (d2(spots[*a], from).sqrt() + d2(spots[*a], at).sqrt() * 2.0).total_cmp(&(d2(spots[*b], from).sqrt() + d2(spots[*b], at).sqrt() * 2.0))).unwrap();
        let spot = spots.swap_remove(k);
        let r = &mut st.residents[i];
        st.street.leave(r.id);
        sim::go_to_spot(r, &st.places, now, spot, false, until + sim::quirk(r.id, 51) as f64 * 0.08);
        st.street.stands.insert(r.id, Stand::new(stance, spot, at));
        out.push(r.id);
    }
    out
}
