//! Junction negotiation. A car may enter a connector only when it is granted: the light allows it (or a stop
//! sign has been obeyed and it is its turn at an all-way stop), the lane after the junction has room for it, no
//! car on or committed to a conflicting connector is still short of the shared conflict point, and, where it
//! must give way, the priority traffic coming is far enough off. Grants are exclusive at every conflict point
//! (they are booked in [`Book`] the moment they are given), so two conflicting movements are never in a
//! conflict point together. Crossings and people are checked here too.

use super::driver::{self, PathSeg};
use super::idm;
use super::*;

/// A car's rear passes a conflict point by this much before the point is free.
pub const CLEAR: f32 = 2.0;

#[derive(Clone, Copy, Debug)]
pub struct User {
    pub car: usize,
    /// rear of the car on the connector's own distance (negative before it enters)
    pub rear: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Approacher {
    pub car: usize,
    /// to the stop line (front bumper)
    pub dist: f32,
    pub v: f32,
}

/// Who uses, approaches and waits at each connector this step.
#[derive(Default)]
pub struct Book {
    pub users: HashMap<ConnectorId, Vec<User>>,
    pub approaching: HashMap<ConnectorId, Vec<Approacher>>,
    /// all-way stops: cars stopped at the line, (time they stopped, id, index, connector)
    pub waiting: HashMap<u32, Vec<(f64, CarId, usize, ConnectorId)>>,
    /// emergency vehicles approaching or in a junction: junction -> connectors they will use
    pub emergency: HashMap<u32, Vec<ConnectorId>>,
    /// cars that have stood at a give-way line for a long time: their connector and how long, s
    pub patient: HashMap<ConnectorId, f32>,
    /// roundabout entries where somebody finds no gap for far too long, and for how long: the others hold back
    pub starved: HashMap<ConnectorId, f32>,
    /// the car that has waited longest at a line for room in a lane: how long, s, and from which connector
    pub first_for: HashMap<LaneId, (f32, ConnectorId)>,
    /// where cars want to go that stand between two junctions with their tail still in the first one
    pub tails: HashMap<ConnectorId, usize>,
    /// who has set out through junctions so close together that it cannot stop between them: the ways it has still to
    /// go. (Two that meet between two junctions, each with its tail in the other's way, would stand there for good.)
    pub ahead: HashMap<ConnectorId, Vec<usize>>,
}

/// The connectors car `c` goes through after `con` before there is a lane it can stand in.
pub fn no_stop<'a>(net: &'a RoadNetwork, c: &'a Car, con: &'a Connector) -> impl Iterator<Item = &'a Connector> {
    let mut plan = c.plan.iter().skip(1);
    std::iter::successors(Some(con), move |from| {
        if net.lane(from.to).is_none_or(|to| to.length - from.to_s > c.len + 1.0) {
            return None;
        }
        plan.next().and_then(|r| driver::resolve(net, from.to, *r)).and_then(|k| net.connector(k))
    })
    .skip(1)
    .take(4)
}

/// Does the car stand in a lane too short for it, with its tail still in the junction behind?
fn tail_out(c: &Car) -> bool {
    c.v < 0.5 && c.prev_conn.is_some() && matches!(c.seg, Seg::Lane(_)) && c.s < c.len * 0.5
}

/// Roads shorter than this, m, hold so few cars that a loop of them fills up at once.
const SHORT: f32 = 30.0;
/// How long a car waits at a line before others in slow traffic let it in, s.
const PATIENCE: f32 = 25.0;
/// ... and before the others at a roundabout hold back for it, 25 s in each minute, s
const STARVED: f32 = 100.0;
/// Why a car waits when the lane it wants to enter is full.
pub const FULL: &str = "keeping the junction clear";
const COURTESY: &str = "letting a waiting car in";

impl Book {
    pub fn build(sim: &TrafficSim, net: &RoadNetwork) -> Book {
        let mut b = Book::default();
        for (i, c) in sim.cars.iter().enumerate() {
            if !c.on_road() {
                // (one that stops to park right behind a junction may still have its tail in it)
                if let (CarState::Parking, Some((k, base)), Seg::Lane(_)) = (c.state, c.prev_conn, c.seg) {
                    b.users.entry(k).or_default().push(User { car: i, rear: base + c.s - c.len * 0.5 });
                }
                continue;
            }
            match c.seg {
                Seg::Conn(k) => {
                    b.users.entry(k).or_default().push(User { car: i, rear: c.s - c.len * 0.5 });
                    // (the plan still starts with the lane this connector leads to)
                    if let Some(con) = net.connector(k) {
                        no_stop(net, c, con).for_each(|n| b.ahead.entry(n.id).or_default().push(i));
                    }
                    if c.emergency {
                        b.emergency.entry(k.junction).or_default().push(k);
                    }
                }
                Seg::Lane(_) => {
                    if let Some((k, base)) = c.prev_conn {
                        b.users.entry(k).or_default().push(User { car: i, rear: base + c.s - c.len * 0.5 });
                    }
                    if let Some(k) = c.conn {
                        let Some(con) = net.connector(k) else { continue };
                        let dist = con.from_s - c.s - c.len * 0.5;
                        if c.committed == Some(k) {
                            b.users.entry(k).or_default().push(User { car: i, rear: -dist - c.len });
                            no_stop(net, c, con).for_each(|n| b.ahead.entry(n.id).or_default().push(i));
                        } else {
                            b.approaching.entry(k).or_default().push(Approacher { car: i, dist, v: c.v });
                            if tail_out(c) && dist < 3.0 {
                                b.tails.insert(k, i);
                                no_stop(net, c, con).for_each(|n| b.ahead.entry(n.id).or_default().push(i));
                            }
                            if c.wait > PATIENCE && dist < 6.0 {
                                let e = b.first_for.entry(con.to).or_insert((0.0, k));
                                if c.wait > e.0 {
                                    *e = (c.wait, k);
                                }
                                // (junctions a few metres apart: a place in each of the short lanes between them)
                                if c.wait > STARVED && sim.t % 60.0 < 25.0 {
                                    for n in no_stop(net, c, con) {
                                        let e = b.first_for.entry(n.to).or_insert((0.0, n.id));
                                        if c.wait > e.0 {
                                            *e = (c.wait, n.id);
                                        }
                                    }
                                }
                            }
                            if c.wait > PATIENCE && dist < 6.0 && matches!(c.why, "giving way" | "waiting for the junction to clear" | "keeping the junction clear") && net.connector(k).is_some_and(|x| x.conflicts.iter().any(|f| f.yields)) {
                                let w = b.patient.entry(k).or_default();
                                *w = w.max(c.wait);
                            }
                            // (at the roundabout itself, or at a junction so close to it that the way through both must be free)
                            if c.wait > STARVED && sim.t % 60.0 < 25.0 && dist < 6.0 && c.why == "waiting for the junction to clear" {
                                for k in std::iter::once(con).chain(no_stop(net, c, con)).filter(|k| k.control == Control::Roundabout) {
                                    let w = b.starved.entry(k.id).or_default();
                                    *w = w.max(c.wait);
                                }
                            }
                            if let (Some(ts), Control::AllWayStop) = (c.stopped_at, con.control) {
                                b.waiting.entry(k.junction).or_default().push((ts, c.id, i, k));
                            }
                        }
                        if c.emergency && dist < 90.0 {
                            b.emergency.entry(k.junction).or_default().push(k);
                        }
                    }
                }
            }
        }
        b
    }

    /// Is somebody other than car `me` on connector `k` with the rear not yet at `s`?
    fn taken(&self, k: ConnectorId, s: f32, me: usize) -> bool {
        self.users.get(&k).is_some_and(|v| v.iter().any(|u| u.car != me && u.rear < s))
    }

    /// Is the way through `con` free: nobody short of a place where the two would meet, nor so near to it on a way of
    /// their own that two cars do not fit side by side?
    fn way_free(&self, sim: &TrafficSim, net: &RoadNetwork, con: &Connector, me: usize) -> bool {
        let room = sim.rooms.of(net, con);
        !con.conflicts.iter().any(|cf| self.taken(cf.other, (cf.s_other + CLEAR).max(room.clear(cf.other).unwrap_or(0.0)), me)) && !room.across.iter().any(|(k, s)| self.taken(*k, *s, me))
    }

    /// Is somebody other than car `me` on the way to something in the way of `con`?
    fn wanted(&self, con: &Connector, me: usize) -> bool {
        !self.ahead.is_empty() && con.conflicts.iter().any(|cf| self.ahead.get(&cf.other).is_some_and(|v| v.iter().any(|c| *c != me)))
    }
}

/// The outcome at a junction approach.
#[derive(Clone, Debug, Default)]
pub struct Approach {
    pub go: bool,
    /// stop at the line (not granted)
    pub stop: bool,
    /// passing a red light (emergency vehicles): slowly
    pub crawl: bool,
    pub why: &'static str,
    pub detector: bool,
    pub at_line: bool,
    pub ran_red: bool,
}

fn stop(why: &'static str) -> Approach {
    Approach { stop: true, why, ..Default::default() }
}

/// Metres free in the lane after connector `con` for car `i`, less what is on its way there, and what it needs.
pub fn room_after(sim: &TrafficSim, net: &RoadNetwork, book: &Book, i: usize, con: &Connector) -> (f32, f32) {
    let Some(to) = net.lane(con.to) else { return (f32::MAX, 0.0) };
    let len = sim.cars[i].len;
    let last = sim.occ.get(&Seg::Lane(con.to)).and_then(|l| l.iter().find(|o| o.s >= con.to_s - 1.0 && o.idx != i));
    // (an empty lane empties on; not a dead end, where cars turn round and wait to come back)
    let on = if to.successors.iter().all(|k| net.connector(*k).is_some_and(|k| k.movement == Movement::UTurn)) { 0.0 } else { 50.0 };
    // (nor a few metres of road that lead round straight back to this junction: the cars let in there wait for each other)
    let short = |l: &Lane| l.length < SHORT;
    let round = short(to)
        && to.successors.iter().filter_map(|k| net.connector(*k)).filter(|k| k.movement != Movement::UTurn).any(|k| net.lane(k.to).is_some_and(|l| short(l) && l.successors.iter().any(|q| q.junction == con.id.junction)));
    let on = if round { 0.0 } else { on };
    let back = last.map_or(0.0, |o| o.s - sim.cars[o.idx].len * 0.5);
    let coming: f32 = to.predecessors.iter().filter_map(|p| book.users.get(p)).flatten().filter(|u| u.car != i).map(|u| sim.cars[u.car].len + 2.0).sum();
    // (never more than an empty lane has, however short, or the car waits for ever)
    let most = (to.length - con.to_s).max(0.0);
    let room = if last.is_none() { most + on } else { back - con.to_s };
    (room - coming, (len + 2.0).min((most - 0.5).max(most.min(0.5))))
}

/// Decide whether car `i`, `dist` metres (front bumper) from the stop line of connector `con`, may enter.
pub fn approach(sim: &TrafficSim, net: &RoadNetwork, book: &mut Book, i: usize, con: &Connector, dist: f32, t: f64) -> Approach {
    let c = &sim.cars[i];
    let v = c.v;
    let committed = c.committed == Some(con.id);
    let commit_dist = idm::stopping_distance(v, 1.5) + 2.0 * v + 10.0;
    let at_line = dist < 4.0 && v < 0.5;
    let st = net.signal_state(con.id, t);
    let near = dist < 30.0;
    let mut need_gap = false;
    let mut crawl = false;
    let mut ran_red = false;
    match st {
        SignalState::Red => {
            if c.emergency {
                crawl = true;
                need_gap = true;
            } else if committed && dist < idm::stopping_distance(v, 7.0) {
                // too close to stop: carry on through (it was granted on yellow)
            } else if dist < -0.5 {
                // already over the line
            } else if c.runs_red && v > 6.0 && dist < idm::stopping_distance(v, c.p.yellow_decel) * 1.5 + 5.0 {
                ran_red = true;
            } else {
                let mut a = stop("red light");
                a.detector = near;
                a.at_line = at_line;
                return a;
            }
        }
        SignalState::Yellow => {
            // stop if it can do so comfortably (granted or not)
            if idm::stopping_distance(v, c.p.yellow_decel) <= dist.max(0.0) && dist > 0.0 && !c.emergency {
                let mut a = stop("stopping for the yellow light");
                a.detector = near;
                a.at_line = at_line;
                return a;
            }
        }
        SignalState::Green => {}
        SignalState::Permissive => need_gap = true,
        SignalState::Off => match con.control {
            Control::Stop | Control::AllWayStop if !c.emergency => {
                if c.stopped_at.is_none() {
                    let mut a = stop(if con.control == Control::Stop { "stopping at the stop sign" } else { "stopping at the all-way stop" });
                    a.at_line = at_line;
                    return a;
                }
                if con.control == Control::Stop {
                    need_gap = true;
                } else if let Some(w) = book.waiting.get(&con.id.junction) {
                    let mine = (c.stopped_at.unwrap_or(t), c.id);
                    let ahead = w.iter().any(|(ts, id, k, kc)| {
                        *k != i && (*ts, *id) < mine && (con.conflicts.iter().any(|cf| cf.other == *kc) || kc.idx == con.id.idx)
                    });
                    if ahead && !committed {
                        return stop("waiting its turn at the all-way stop");
                    }
                }
            }
            _ => need_gap = true,
        },
    }
    // only the first car before the line asks for (or keeps) a turn through the junction
    // (also when it has edged aside to see past the one in front: a turn given to the second car in a queue blocks
    // the junction for the first one, and so for good)
    let behind_someone = sim.occ.get(&c.seg).is_some_and(|v| {
        v.iter().any(|o| {
            let ahead = &sim.cars[o.idx];
            o.idx != i
                && !o.reverse
                && o.s > c.s
                && ((o.lat - c.lat).abs() < (c.width + ahead.width) * 0.5 || (!c.emergency && ahead.yield_to.is_none() && ahead.conn.is_some() && !matches!(ahead.state, CarState::Crashed { .. })))
        })
    });
    if behind_someone && !crawl {
        return Approach { at_line, why: "queueing", ..Default::default() };
    }
    if committed {
        // a grant is only held by a car about to use it: one held back far from the line (stuck in a queue)
        // gives it up, so it cannot block the junction for others
        if dist > commit_dist + 5.0 {
            return Approach { at_line, why: "gave up its turn (held back)", ..Default::default() };
        }
        return Approach { go: true, crawl, ..Default::default() };
    }
    if dist > commit_dist && !crawl {
        // too far off to decide yet
        return Approach { at_line, ..Default::default() };
    }
    // give way to emergency vehicles crossing our path
    if !c.emergency {
        if let Some(em) = book.emergency.get(&con.id.junction) {
            if em.iter().any(|k| *k != con.id && con.conflicts.iter().any(|cf| cf.other == *k)) {
                return stop("giving way to an emergency vehicle");
            }
        }
    }
    // who stands between two junctions goes first: its tail blocks the one behind
    let tail = tail_out(c);
    if st == SignalState::Off && !c.emergency && !tail && dist > 0.5 && c.wait < 60.0 && !book.tails.is_empty() && con.conflicts.iter().any(|cf| book.tails.contains_key(&cf.other)) {
        return Approach { stop: true, why: COURTESY, at_line, ..Default::default() };
    }
    // a roundabout is never quite empty when the other entries are busy: who has waited longest goes next
    // (not all the time: if it cannot go after all, the others must)
    if con.control == Control::Roundabout && !c.emergency && !tail && dist > 0.5 && con.conflicts.iter().any(|cf| book.starved.get(&cf.other).is_some_and(|w| *w > c.wait)) {
        return Approach { stop: true, why: COURTESY, at_line, ..Default::default() };
    }
    // in a slow queue on the main road, let in whoever has been waiting at the side for long: half of the time, so
    // neither stream starves
    if st == SignalState::Off && !c.emergency && v < 4.0 && dist > 0.5 && t % 16.0 < 8.0 && !book.patient.is_empty() {
        let lets = con.conflicts.iter().any(|cf| {
            !cf.yields && book.patient.get(&cf.other).is_some_and(|w| *w > c.wait) && net.connector(cf.other).is_some_and(|o| o.conflicts.iter().any(|x| x.other == con.id && x.yields))
        });
        if lets {
            return Approach { stop: true, why: COURTESY, at_line, ..Default::default() };
        }
    }
    // keep the junction clear: room after it
    if net.lane(con.to).is_some() {
        let (room, need) = room_after(sim, net, book, i, con);
        if room < need && !c.emergency {
            return Approach { stop: true, why: FULL, at_line, ..Default::default() };
        }
        // room for one car or so, and someone at another line has waited for it much longer: theirs. Without this a
        // stream that never quite stops takes every place that opens and the side road starves for good.
        if st == SignalState::Off && !c.emergency && room < need + 9.0 && dist > 0.5 && book.first_for.get(&con.to).is_some_and(|(w, k)| *k != con.id && *w > c.wait + 5.0) {
            return Approach { stop: true, why: COURTESY, at_line, ..Default::default() };
        }
    }
    // conflict points must be free
    if !book.way_free(sim, net, con, i) {
        return Approach { stop: true, why: "waiting for the junction to clear", at_line, ..Default::default() };
    }
    // Junctions a few metres apart are one to a driver: with no room to stop between them, the way through the next
    // must be free too. Otherwise cars stand in one junction waiting for the other, and those in the other for them.
    if !c.emergency && !tail {
        // (whoever has waited long enough goes when the way is free, planned for or not, or a steady stream starves it)
        let first = c.wait > 40.0;
        if !first && book.wanted(con, i) {
            return Approach { stop: true, why: "waiting for the junction to clear", at_line, ..Default::default() };
        }
        for next in no_stop(net, c, con) {
            let (room, need) = room_after(sim, net, book, i, next);
            if room < need {
                return Approach { stop: true, why: FULL, at_line, ..Default::default() };
            }
            if !first && book.wanted(next, i) || !book.way_free(sim, net, next, i) {
                return Approach { stop: true, why: "waiting for the junction to clear", at_line, ..Default::default() };
            }
        }
    }
    // give way where it must
    if need_gap {
        let waited = c.wait;
        let impatience = (1.0 - (waited - 20.0).max(0.0) / 60.0).clamp(0.6, 1.0);
        let d_line = dist.max(0.0);
        for cf in con.conflicts.iter().filter(|cf| cf.yields || crawl) {
            let Some(list) = book.approaching.get(&cf.other) else { continue };
            let Some(other) = net.connector(cf.other) else { continue };
            let ost = net.signal_state(cf.other, t);
            if ost == SignalState::Red || (ost == SignalState::Off && matches!(other.control, Control::Stop | Control::AllWayStop)) {
                continue;
            }
            let d_clear = d_line + cf.s_self + c.len + CLEAR;
            let t_me = if v > 3.0 { d_clear / v } else { (2.0 * d_clear / c.p.idm.a.max(0.5)).sqrt() };
            let need = (c.p.critical_gap * impatience).max(t_me + 1.0);
            for ap in list {
                if ap.car == i {
                    continue;
                }
                let o = &sim.cars[ap.car];
                // (one that stands at its line because its own way is blocked is not coming)
                let held = o.v < 0.3 && o.wait > 3.0 && matches!(o.why, FULL | "waiting for the junction to clear");
                if held || o.yield_to.is_some() || o.why == COURTESY || matches!(o.state, CarState::Crashed { .. }) {
                    continue;
                }
                let t_o = (ap.dist.max(0.0) + cf.s_other) / o.v.max(1.0);
                if t_o < need {
                    return Approach { stop: true, why: if crawl { "waiting for cross traffic to stop" } else { "giving way" }, at_line, ..Default::default() };
                }
            }
        }
    }
    // granted: book it now so nobody else gets a conflicting grant this step
    book.users.entry(con.id).or_default().push(User { car: i, rear: -dist.max(0.0) - c.len });
    let next: Vec<ConnectorId> = no_stop(net, c, con).map(|n| n.id).collect();
    next.into_iter().for_each(|k| book.ahead.entry(k).or_default().push(i));
    if let Some(list) = book.approaching.get_mut(&con.id) {
        list.retain(|a| a.car != i);
    }
    Approach { go: true, crawl, ran_red, at_line, ..Default::default() }
}

/// Crossings with people on them and people in the road ahead: (acceleration, why).
pub fn people(sim: &TrafficSim, net: &RoadNetwork, i: usize, path: &[PathSeg], t: f64) -> (f32, &'static str) {
    let c = &sim.cars[i];
    let v = c.v;
    let mut a = f32::INFINITY;
    let mut why = "";
    let put = |x: f32, w: &'static str, a: &mut f32, why: &mut &'static str| {
        if x < *a {
            *a = x;
            *why = w;
        }
    };
    for ps in path {
        let list: Vec<(CrossingId, f32)> = match ps.seg {
            Seg::Lane(l) => sim.index.lane_crossings.get(&l).cloned().unwrap_or_default(),
            Seg::Conn(k) => net.connector(k).map(|x| x.crossings.clone()).unwrap_or_default(),
        };
        for (x, s_x) in list {
            if s_x < ps.from_s - 3.0 || s_x > ps.to_s + 0.5 {
                continue;
            }
            let half = net.crossing(x).map(|q| q.width * 0.5).unwrap_or(1.5);
            let dist = ps.offset + (s_x - ps.from_s) - half - c.len * 0.5 - 1.0;
            if dist < -0.5 {
                continue;
            }
            let red = x.mid && net.crossing_vehicle_state(x, t) == SignalState::Red;
            if sim.busy_crossings.contains(&x) {
                put(driver::stop_accel(&c.p.idm, v, dist), "stopping for people on the crossing", &mut a, &mut why);
            } else if red && dist > idm::stopping_distance(v, 6.0) && !c.emergency {
                put(driver::stop_accel(&c.p.idm, v, dist), "red light at a pedestrian crossing", &mut a, &mut why);
            }
        }
    }
    // people in the road ahead
    if let Some(pos) = c.pos {
        let near = driver::reach_ahead(net, path);
        for ob in sim.obstacles.iter().filter(|o| o.kind == ObstacleKind::Pedestrian) {
            if ob.pos.distance(pos) > 45.0 || !near.iter().any(|(lo, hi)| ob.pos.cmpge(*lo).all() && ob.pos.cmple(*hi).all()) {
                continue;
            }
            let Some((ahead, lat, lane_w, dir)) = driver::project_ahead(net, path, ob.pos, c) else { continue };
            // in the lane, or walking into it within 1.5 s; not who stands at the kerb or walks along the pavement
            let across = ob.vel.dot(geom::right(dir));
            let lat_next = lat + across * 1.5;
            let edge = lane_w * 0.5 + ob.half_width;
            let inside = lat.abs() < edge || (across.abs() > 0.4 && (lat_next.abs() < edge || lat.signum() != lat_next.signum()));
            if !inside || ahead < 0.0 {
                continue;
            }
            let gap = ahead - c.len * 0.5 - ob.half_width - 1.5;
            put(driver::stop_accel(&c.p.idm, v, gap), if gap < idm::stopping_distance(v, 4.0) { "emergency braking for a pedestrian" } else { "stopping for a pedestrian" }, &mut a, &mut why);
        }
    }
    (a, why)
}
