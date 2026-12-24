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
    /// the car that has waited longest at a line for room in a lane: how long, s, and from which connector
    pub first_for: HashMap<LaneId, (f32, ConnectorId)>,
}

/// How long a car waits at a line before others in slow traffic let it in, s.
const PATIENCE: f32 = 25.0;
const COURTESY: &str = "letting a waiting car in";

impl Book {
    pub fn build(sim: &TrafficSim, net: &RoadNetwork) -> Book {
        let mut b = Book::default();
        for (i, c) in sim.cars.iter().enumerate() {
            if !c.on_road() {
                continue;
            }
            match c.seg {
                Seg::Conn(k) => {
                    b.users.entry(k).or_default().push(User { car: i, rear: c.s - c.len * 0.5 });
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
                        } else {
                            b.approaching.entry(k).or_default().push(Approacher { car: i, dist, v: c.v });
                            if c.wait > PATIENCE && dist < 6.0 {
                                let e = b.first_for.entry(con.to).or_insert((0.0, k));
                                if c.wait > e.0 {
                                    *e = (c.wait, k);
                                }
                            }
                            if c.wait > PATIENCE && dist < 6.0 && matches!(c.why, "giving way" | "waiting for the junction to clear" | "keeping the junction clear") && net.connector(k).is_some_and(|x| x.conflicts.iter().any(|f| f.yields)) {
                                let w = b.patient.entry(k).or_default();
                                *w = w.max(c.wait);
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

    /// Is the conflict point `s` on connector `k` still taken by someone other than car `me`?
    pub fn point_taken(&self, k: ConnectorId, s: f32, me: usize) -> bool {
        self.users.get(&k).is_some_and(|v| v.iter().any(|u| u.car != me && u.rear < s + CLEAR))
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
    let behind_someone = sim.occ.get(&c.seg).is_some_and(|v| v.iter().any(|o| o.idx != i && !o.reverse && o.s > c.s && (o.lat - c.lat).abs() < (c.width + sim.cars[o.idx].width) * 0.5));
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
    if let Some(to) = net.lane(con.to) {
        let mut back = to.length + 50.0;
        let mut last_v = 0.0;
        if let Some(list) = sim.occ.get(&Seg::Lane(con.to)) {
            if let Some(o) = list.iter().find(|o| o.s >= con.to_s - 1.0 && o.idx != i) {
                back = o.s - sim.cars[o.idx].len * 0.5;
                last_v = sim.cars[o.idx].v;
            }
        }
        let mut inflight = 0.0;
        for p in &to.predecessors {
            if let Some(us) = book.users.get(p) {
                inflight += us.iter().filter(|u| u.car != i).map(|u| sim.cars[u.car].len + 2.0).sum::<f32>();
            }
        }
        let need = (c.len + 2.0).min((to.length - con.to_s - 0.5).max(0.5));
        let _ = last_v;
        let room = back - con.to_s - inflight;
        if room < need && !c.emergency {
            return Approach { stop: true, why: "keeping the junction clear", at_line, ..Default::default() };
        }
        // room for one car or so, and someone at another line has waited for it much longer: theirs. Without this a
        // stream that never quite stops takes every place that opens and the side road starves for good.
        if st == SignalState::Off && !c.emergency && room < need + 9.0 && dist > 0.5 && book.first_for.get(&con.to).is_some_and(|(w, k)| *k != con.id && *w > c.wait + 5.0) {
            return Approach { stop: true, why: COURTESY, at_line, ..Default::default() };
        }
    }
    // conflict points must be free
    for cf in &con.conflicts {
        if book.point_taken(cf.other, cf.s_other, i) {
            return Approach { stop: true, why: "waiting for the junction to clear", at_line, ..Default::default() };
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
                if o.yield_to.is_some() || o.why == COURTESY || matches!(o.state, CarState::Crashed { .. }) {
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
        for ob in sim.obstacles.iter().filter(|o| o.kind == ObstacleKind::Pedestrian) {
            if ob.pos.distance(pos) > 45.0 {
                continue;
            }
            let Some((ahead, lat, lane_w, dir)) = driver::project_ahead(net, path, ob.pos, c) else { continue };
            // where they will be in 1.5 s (walking into the lane)
            let side = geom::right(dir);
            let lat_next = lat + ob.vel.dot(side) * 1.5;
            let reach = lane_w * 0.5 + c.width * 0.5 * 0.0 + 0.8 + ob.half_width;
            let inside = lat.abs() < reach || lat_next.abs() < reach * 0.8 || lat.signum() != lat_next.signum();
            if !inside || ahead < 0.0 {
                continue;
            }
            let gap = ahead - c.len * 0.5 - ob.half_width - 1.5;
            put(driver::stop_accel(&c.p.idm, v, gap), if gap < idm::stopping_distance(v, 4.0) { "emergency braking for a pedestrian" } else { "stopping for a pedestrian" }, &mut a, &mut why);
        }
    }
    (a, why)
}
