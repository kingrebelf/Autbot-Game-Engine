//! Town buses: they go round the stops, wait at each while people get on, and pull out again. The stops are the ones
//! the settlement planner put up; the population asks here when a bus stands at one ([`at`]) and who got on.

use super::{driver, spawn, *};
use std::sync::Mutex;

/// One stop: where people wait, and the place in the kerb lane beside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    pub pos: Vec2,
    pub lane: LaneId,
    pub s: f32,
}

/// How long a bus stands at a stop, s.
const DWELL_S: f64 = 16.0;
/// How much longer it waits for people on their way to its door.
const HOLD_S: f64 = 20.0;
/// How far the door is ahead of the bus's middle.
const DOOR: f32 = 3.0;
/// Seconds from one stop to the next, all in (measured in the morning rush), and the time wanted between buses: how many
/// buses a round needs.
const LEG_S: f32 = 160.0;
const HEADWAY_S: f32 = 420.0;
const MOST: usize = 10;
/// The hours buses run.
const HOURS: std::ops::Range<f32> = 5.0..23.5;

/// The stops of a network in the order a bus takes them: the next is always the one soonest reached of those not yet
/// visited, by the way it has to drive (a stop across the road can be a long way round). A stop with no road within a few
/// metres is left out.
pub fn round(net: &RoadNetwork, places: &[Vec2]) -> Vec<Stop> {
    let mut left: Vec<Stop> = places
        .iter()
        .filter_map(|&pos| {
            let (lane, s, d) = net.nearest_lane(pos, None)?;
            let len = net.lane(lane)?.length;
            // (clear of the junctions at both ends, where the road is long enough for that)
            let s = if len > 20.0 { (s - DOOR).clamp(5.0, len - 6.0) } else { len * 0.5 };
            (d < 14.0 && net.road(RoadId(lane.road)).is_none_or(|r| r.motoring() > 0.0)).then_some(Stop { pos, lane, s })
        })
        .collect();
    let mut out: Vec<Stop> = vec![];
    while !left.is_empty() {
        let k = match out.last() {
            Some(l) => {
                let mut near: Vec<usize> = (0..left.len()).collect();
                near.sort_by(|&a, &b| left[a].pos.distance(l.pos).total_cmp(&left[b].pos.distance(l.pos)));
                near.truncate(5);
                let time = |k: usize| net.route((l.lane, l.s), (left[k].lane, left[k].s), &RouteOptions { motor: true, ..Default::default() }).map_or(f32::MAX, |r| r.time_s);
                near.into_iter().map(|k| (time(k), k)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1
            }
            None => 0,
        };
        out.push(left.swap_remove(k));
    }
    out
}

pub fn running(sim: &TrafficSim) -> bool {
    sim.stops.len() > 1 && sim.cfg.buses && HOURS.contains(&sim.hour)
}

/// Send bus `i` to the next stop it can reach. False: there is none.
pub fn go_on(sim: &mut TrafficSim, net: &RoadNetwork, i: usize) -> bool {
    let (Some(at), Seg::Lane(from)) = (sim.cars[i].bus, sim.cars[i].seg) else { return false };
    let n = sim.stops.len();
    for k in 1..n {
        let next = (at + k) % n;
        let to = sim.stops[next];
        if to.lane == from && (to.s - sim.cars[i].s).abs() < 20.0 {
            continue;
        }
        let Ok(route) = net.route((from, sim.cars[i].s), (to.lane, to.s), &RouteOptions { depart: sim.t, motor: !sim.cfg.any_year, ..Default::default() }) else { continue };
        let c = &mut sim.cars[i];
        c.bus = Some(next);
        c.dest = Dest::Lane { lane: to.lane, s: to.s };
        c.plan = spawn::plan_of(net, &route);
        c.conn = c.plan.front().and_then(|r| driver::resolve(net, from, *r));
        c.finished = false;
        c.trip_start = sim.t;
        c.path_rev += 1;
        return true;
    }
    false
}

/// Once a second: as many buses as the round needs, the first of them spread along it.
pub fn maintain(sim: &mut TrafficSim, net: &RoadNetwork) {
    if !running(sim) {
        // the last ones go when nobody is near
        for c in sim.cars.iter_mut().filter(|c| c.bus.is_some() && c.fleet.is_none()) {
            c.remove = true;
        }
        return;
    }
    let n = sim.stops.len();
    let want = ((n as f32 * LEG_S / HEADWAY_S).ceil() as usize).clamp(1, MOST);
    let have = sim.cars.iter().filter(|c| c.bus.is_some() && !c.remove).count();
    if have >= want {
        return;
    }
    // the stop farthest from where the other buses are going, out of sight of the player
    let to: Vec<usize> = sim.cars.iter().filter_map(|c| c.bus).collect();
    let gap = |k: usize| to.iter().map(|&b| (k + n - b) % n).map(|d| d.min(n - d)).min().unwrap_or(n);
    let mut order: Vec<usize> = (0..n).filter(|&k| sim.focus.is_none_or(|f| f.distance(sim.stops[k].pos) > 160.0)).collect();
    order.sort_by_key(|&k| std::cmp::Reverse(gap(k)));
    for k in order.into_iter().take(4) {
        let at = sim.stops[k];
        if !spawn::merge_free(sim, net, at.lane, at.s, 0) {
            continue;
        }
        let mut c = spawn::new_car(sim, Seg::Lane(at.lane), at.s, Some(Personality::Calm));
        // (firms kept a bus longer than people their cars)
        let old = !sim.cfg.any_year && net.road(RoadId(at.lane.road)).and_then(|r| r.year).is_some_and(|y| y < 1975 + (c.id % 10) as i32);
        c.body = if old { BodyKind::Omnibus } else { BodyKind::Bus };
        (c.len, c.width) = BodyKind::Bus.size();
        c.paint = if old { [0.17, 0.014, 0.013] } else { [0.55, 0.06, 0.05] };
        c.signals = true;
        c.runs_red = false;
        c.p.overtakes = false;
        c.p.idm.a = 1.1;
        c.bus = Some(k);
        c.state = CarState::AtStop { until: sim.t + DWELL_S };
        if let Some((p, h)) = net.lane_point(at.lane, at.s) {
            (c.pos, c.heading, c.y) = (Some(geom::xz(p)), h, p.y);
        }
        sim.cars.push(c);
        sim.stats.spawned += 1;
        return;
    }
}

/// How far before its stop a bus waits for a gap in the kerb lane, and how long before it drives past.
const MERGE_M: f32 = 14.0;
const GIVE_UP_S: f32 = 30.0;

/// ... and one who wants to park.
const GIVE_UP_PARKING_S: f32 = 8.0;

/// A bus on the road of its stop (or a car on that of its parking space), but not in the lane beside it: that lane, and the distance to go in this one before
/// it has to wait for a gap.
pub fn wrong_lane(net: &RoadNetwork, c: &Car) -> Option<(LaneId, f32)> {
    let Seg::Lane(l) = c.seg else { return None };
    let (lane, s) = match (c.bus, c.dest) {
        (Some(_), Dest::Lane { lane, s }) | (None, Dest::Space { lane, s, .. }) => (lane, s),
        _ => return None,
    };
    if l == lane || !c.plan.is_empty() || !matches!(c.state, CarState::Driving) || !dest_here(net, c, l) {
        return None;
    }
    Some((lane, ((s - MERGE_M).max(c.len * 0.5 + 1.0) - c.s).max(0.0)))
}

/// Nobody let it into the kerb lane, or there was no room: on to the next stop, the doors stay shut.
pub fn passes_by(net: &RoadNetwork, c: &Car) -> bool {
    wrong_lane(net, c).is_some() && (c.wait > if c.bus.is_some() { GIVE_UP_S } else { GIVE_UP_PARKING_S } || c.s > c.dest_s() + 3.0)
}

/// The bus stands at its stop.
pub fn arrive(c: &mut Car, t: f64) {
    c.state = CarState::AtStop { until: t + DWELL_S };
    c.v = 0.0;
    c.plan.clear();
}

/// What the people at the stops need to know, by body: where a bus stands with its door open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Service {
    /// no bus comes here
    No,
    /// one will come
    Coming,
    /// one is here, its door at this place
    Here(Vec2),
}

type Board = Vec<(Vec2, Service)>;
static BOARD: Mutex<Board> = Mutex::new(vec![]);
/// The stops where a bus stands.
static STANDING: Mutex<Vec<Vec2>> = Mutex::new(vec![]);

/// Tell the people at the stops what comes (`sim` None: traffic has stopped).
pub fn announce(sim: Option<&TrafficSim>, left_hand: bool) {
    let mut board = BOARD.lock().unwrap_or_else(|p| p.into_inner());
    board.clear();
    let mut standing = STANDING.lock().unwrap_or_else(|p| p.into_inner());
    standing.clear();
    let Some(sim) = sim.filter(|s| running(s)) else { return };
    board.extend(sim.stops.iter().map(|s| (s.pos, Service::Coming)));
    for c in &sim.cars {
        let (Some(k), CarState::AtStop { until }, Some(p)) = (c.bus, c.state, c.pos) else { continue };
        standing.extend(sim.stops.get(k).map(|s| s.pos));
        // (who is not on the way to the door by now waits for the next one)
        if let Some(b) = board.get_mut(k).filter(|_| until > sim.t + 1.0) {
            let side = Vec2::new(-c.heading.y, c.heading.x) * if left_hand { -1.0 } else { 1.0 };
            b.1 = Service::Here(p + c.heading * DOOR + side * (c.width * 0.5 + 0.35));
        }
    }
}

/// The stops where people walk to a bus's door now.
static BOARDING: Mutex<Vec<Vec2>> = Mutex::new(vec![]);

/// The population says at which stops people are getting on.
pub fn boarding(stops: Vec<Vec2>) {
    *BOARDING.lock().unwrap_or_else(|p| p.into_inner()) = stops;
}

/// Does the bus stand on for people who are getting on? (Its doors have shut for everyone else.)
pub fn holds(sim: &TrafficSim, c: &Car) -> bool {
    let (Some(stop), CarState::AtStop { until }) = (c.bus.and_then(|k| sim.stops.get(k)), c.state) else { return false };
    sim.t < until + HOLD_S && BOARDING.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|p| p.distance_squared(stop.pos) < 1.0)
}

/// May a bus pull out? Not in front of a car that is coming or passing. Those who stand behind it are waiting for it.
pub fn may_go(sim: &TrafficSim, net: &RoadNetwork, c: &Car) -> bool {
    let Seg::Lane(l) = c.seg else { return true };
    let moving = |o: &Occ| sim.cars[o.idx].id != c.id && sim.cars[o.idx].v > 1.5;
    let on = |seg: Seg, near: &dyn Fn(&Occ) -> bool| sim.occ.get(&seg).is_some_and(|v| v.iter().any(|o| moving(o) && near(o)));
    if on(Seg::Lane(l), &|o| o.s > c.s - 25.0 && o.s < c.s + 8.0) {
        return false;
    }
    let from = net.lane(l).map(|l| l.predecessors.as_slice()).unwrap_or_default();
    c.s >= 25.0 || !from.iter().any(|p| on(Seg::Conn(*p), &|_| true))
}

/// How long a bus has stood at its stop, s.
pub fn stood_s(sim: &TrafficSim, c: &Car) -> Option<f64> {
    match c.state {
        CarState::AtStop { until } => Some(sim.t - until + DWELL_S),
        _ => None,
    }
}

/// Is a bus still at the stop at `p`, for those on their way to its door?
pub fn stands(p: [f32; 2]) -> bool {
    STANDING.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|b| b.distance_squared(Vec2::from(p)) < 1.0)
}

/// What comes to the stop at `p`.
pub fn at(p: [f32; 2]) -> Service {
    let board = BOARD.lock().unwrap_or_else(|p| p.into_inner());
    board.iter().find(|b| b.0.distance_squared(Vec2::from(p)) < 1.0).map_or(Service::No, |b| b.1)
}
