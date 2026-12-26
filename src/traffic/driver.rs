//! Drivers: personalities and the per-car decision (what is ahead, how hard to accelerate or brake, whether to
//! enter the junction, lane changes, pulling over, swerving).

use super::idm::{self, IdmParams};
use super::junction::{self, Book};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Personality {
    Calm,
    Normal,
    Aggressive,
    Elderly,
    Learner,
}

pub const PERSONALITIES: [Personality; 5] = [Personality::Calm, Personality::Normal, Personality::Aggressive, Personality::Elderly, Personality::Learner];

impl Personality {
    pub fn name(self) -> &'static str {
        match self {
            Personality::Calm => "calm",
            Personality::Normal => "normal",
            Personality::Aggressive => "aggressive",
            Personality::Elderly => "elderly",
            Personality::Learner => "learner",
        }
    }
    pub fn parse(s: &str) -> Option<Personality> {
        PERSONALITIES.iter().copied().find(|p| p.name() == s)
    }

    /// The driving parameters of this personality, varied by +-`jitter` (0..1 random numbers from the caller).
    pub fn params(self, r: [f32; 3]) -> DriverParams {
        // speed factor, headway, standstill gap, accel, comfortable decel, politeness, lane-change threshold,
        // red-light compliance, indicator use, critical gap, yellow-stop decel, overtakes
        let (sf, t, s0, a, b, pol, th, red, ind, gap, yel, ovt) = match self {
            Personality::Calm => (0.95, 1.8, 2.5, 1.2, 1.8, 0.6, 0.25, 1.0, 0.98, 5.0, 4.0, false),
            Personality::Normal => (1.02, 1.4, 2.0, 1.6, 2.2, 0.3, 0.12, 0.998, 0.92, 4.2, 3.5, true),
            Personality::Aggressive => (1.2, 0.9, 1.3, 2.4, 3.0, 0.05, 0.02, 0.93, 0.55, 3.2, 2.5, true),
            Personality::Elderly => (0.85, 2.0, 3.0, 1.0, 1.6, 0.5, 0.3, 1.0, 0.95, 6.0, 4.5, false),
            Personality::Learner => (0.85, 2.2, 3.0, 1.0, 1.5, 0.4, 0.4, 1.0, 1.0, 6.5, 4.5, false),
        };
        let j = |x: f32, k: usize, w: f32| x * (1.0 + (r[k % 3] - 0.5) * 2.0 * w);
        DriverParams {
            idm: IdmParams { a: j(a, 0, 0.1), b: j(b, 1, 0.1), t: j(t, 2, 0.1), s0 },
            speed_factor: j(sf, 1, 0.04),
            politeness: pol,
            lc_threshold: th,
            red_compliance: red,
            indicator_use: ind,
            critical_gap: j(gap, 0, 0.1),
            yellow_decel: yel,
            overtakes: ovt,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct DriverParams {
    pub idm: IdmParams,
    /// desired speed as a share of the limit
    pub speed_factor: f32,
    /// MOBIL politeness: how much the others' gain counts
    pub politeness: f32,
    /// MOBIL threshold, m/s^2
    pub lc_threshold: f32,
    /// chance of stopping at a red light it could stop for (1 = always)
    pub red_compliance: f32,
    /// chance of signalling before a turn or lane change
    pub indicator_use: f32,
    /// smallest gap in oncoming priority traffic it accepts, s
    pub critical_gap: f32,
    /// it stops on yellow when that needs no harder braking than this, m/s^2
    pub yellow_decel: f32,
    /// overtakes in the opposing lane on two-lane roads
    pub overtakes: bool,
}

/// Weights of each personality in a population.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PersonalityMix {
    pub calm: f32,
    pub normal: f32,
    pub aggressive: f32,
    pub elderly: f32,
    pub learner: f32,
}

impl Default for PersonalityMix {
    fn default() -> Self {
        PersonalityMix { calm: 0.2, normal: 0.5, aggressive: 0.15, elderly: 0.1, learner: 0.05 }
    }
}

impl PersonalityMix {
    pub fn pick(&self, r: f32) -> Personality {
        let w = [self.calm, self.normal, self.aggressive, self.elderly, self.learner].map(|x| x.max(0.0));
        let total: f32 = w.iter().sum();
        if total <= 0.0 {
            return Personality::Normal;
        }
        let mut x = r * total;
        for (k, wk) in w.iter().enumerate() {
            if x < *wk {
                return PERSONALITIES[k];
            }
            x -= wk;
        }
        Personality::Normal
    }
    pub fn only(p: Personality) -> PersonalityMix {
        let mut m = PersonalityMix { calm: 0.0, normal: 0.0, aggressive: 0.0, elderly: 0.0, learner: 0.0 };
        match p {
            Personality::Calm => m.calm = 1.0,
            Personality::Normal => m.normal = 1.0,
            Personality::Aggressive => m.aggressive = 1.0,
            Personality::Elderly => m.elderly = 1.0,
            Personality::Learner => m.learner = 1.0,
        }
        m
    }
}

/// A stretch of the way ahead: a lane or connector from `from_s` to `to_s`, starting `offset` metres ahead of
/// the car's centre.
#[derive(Clone, Copy, Debug)]
pub struct PathSeg {
    pub seg: Seg,
    pub from_s: f32,
    pub to_s: f32,
    pub offset: f32,
}

/// What a car decided this step.
#[derive(Clone, Debug, Default)]
pub struct Decision {
    pub a: f32,
    pub v0: f32,
    pub commit: Option<ConnectorId>,
    pub uncommit: bool,
    pub leader: Option<CarId>,
    pub gap: f32,
    pub why: &'static str,
    pub detector: Option<ConnectorId>,
    /// exit (stop line) distance along the current lane the car must not pass (not granted)
    pub hold_at: Option<f32>,
    /// leader gap for the hard no-overlap clamp
    pub hard_gap: f32,
    pub lat_target: Option<f32>,
    pub indicator: i8,
    pub ran_red: bool,
    pub stopped_at_line: bool,
}

/// The way ahead of car `i` up to `max` metres.
pub fn path_ahead(sim: &TrafficSim, net: &RoadNetwork, i: usize, max: f32) -> Vec<PathSeg> {
    let c = &sim.cars[i];
    let mut out = Vec::with_capacity(4);
    let mut offset = 0.0f32;
    let mut plan_k = 0usize;
    let mut seg = c.seg;
    let mut from = c.s;
    let mut conn_here = c.conn;
    for _ in 0..8 {
        match seg {
            Seg::Lane(l) => {
                let Some(lane) = net.lane(l) else { break };
                let last = plan_k >= c.plan.len();
                let end = if last && dest_here(net, c, l) {
                    c.dest_s().min(lane.length)
                } else {
                    match conn_here.and_then(|k| net.connector(k)) {
                        Some(k) => k.from_s.min(lane.length),
                        None => lane.length,
                    }
                };
                out.push(PathSeg { seg, from_s: from, to_s: end.max(from), offset });
                offset += (end - from).max(0.0);
                if offset > max || last {
                    break;
                }
                let Some(k) = conn_here else { break };
                seg = Seg::Conn(k);
                from = 0.0;
            }
            Seg::Conn(k) => {
                let Some(con) = net.connector(k) else { break };
                out.push(PathSeg { seg, from_s: from, to_s: con.length, offset });
                offset += (con.length - from).max(0.0);
                if offset > max {
                    break;
                }
                // entering con.to: the plan's next road is that lane's road
                if c.plan.get(plan_k).is_some_and(|r| r.0 == con.to.road) {
                    plan_k += 1;
                }
                seg = Seg::Lane(con.to);
                from = con.to_s;
                conn_here = c.plan.get(plan_k).and_then(|r| resolve(net, con.to, *r));
            }
        }
    }
    out
}

/// The connector from `lane` onto road `to` (None if that turn is not made from this lane).
pub fn resolve(net: &RoadNetwork, lane: LaneId, to: RoadId) -> Option<ConnectorId> {
    let l = net.lane(lane)?;
    l.successors.iter().copied().find(|k| net.connector(*k).is_some_and(|c| c.to.road == to.0))
}

/// Lanes of the same road and direction from which the turn onto `to` can be made.
pub fn lanes_for(net: &RoadNetwork, lane: LaneId, to: RoadId) -> Vec<LaneId> {
    let Some(l) = net.lane(lane) else { return vec![] };
    let Some(road) = net.road(RoadId(lane.road)) else { return vec![] };
    road.lanes.iter().filter(|x| x.dir == l.dir && resolve(net, x.id, to).is_some()).map(|x| x.id).collect()
}

/// Lane-change steps from `lane` to the nearest lane in `targets` (0 when it is one), and the direction (+1 left).
pub fn lane_steps(net: &RoadNetwork, lane: LaneId, targets: &[LaneId]) -> (i32, i32) {
    if targets.is_empty() || targets.contains(&lane) {
        return (0, 0);
    }
    let Some(l) = net.lane(lane) else { return (0, 0) };
    let mut best = (i32::MAX, 0);
    for t in targets {
        if let Some(tl) = net.lane(*t) {
            let d = tl.index as i32 - l.index as i32;
            // lane index grows towards the centre line = to the driver's left
            if d.abs() < best.0 {
                best = (d.abs(), d.signum());
            }
        }
    }
    best
}

/// The first car (or ghost) ahead of car `i` along `path`: (index, bumper gap, its speed along the path).
pub fn find_leader(sim: &TrafficSim, net: &RoadNetwork, i: usize, path: &[PathSeg], skip: Option<usize>) -> Option<(usize, f32, f32)> {
    let me = &sim.cars[i];
    for (k, ps) in path.iter().enumerate() {
        let mut best: Option<(usize, f32, f32)> = None;
        let mut consider = |o: &Occ, s_on: f32| {
            if o.idx == i || Some(o.idx) == skip {
                return;
            }
            let lo = if k == 0 { ps.from_s + 1e-3 } else { ps.from_s - 1e-3 };
            // past the end of the way we know (the trip ends there): whatever is further on the lane is still ahead
            let cap = if k + 1 == path.len() { f32::INFINITY } else { ps.to_s + sim.cars[o.idx].len * 0.5 + 0.5 };
            if s_on < lo || s_on > cap {
                return;
            }
            // laterally clear: passing in the same lane (pulled over, overtaking)
            // (a car moving over also minds who is where it is going)
            let (l0, l1) = if k == 0 { (me.lat.min(me.lat_target), me.lat.max(me.lat_target)) } else { (0.0, 0.0) };
            // (and one that is still coming over into this lane counts as being in it)
            let o_car = &sim.cars[o.idx];
            let to = if o_car.seg == ps.seg && !o.reverse && o_car.maneuver.is_none() { o_car.lat_target } else { o.lat };
            let apart = (o.lat.min(to) - l1).max(l0 - o.lat.max(to));
            if apart > (me.width + o_car.width) * 0.5 + 0.1 {
                return;
            }
            let gap = ps.offset + (s_on - ps.from_s) - me.len * 0.5 - o_car.len * 0.5;
            let v = if o_car.maneuver.is_some() { 0.0 } else if o.reverse { -o_car.v } else { o_car.v };
            if best.is_none_or(|b| gap < b.1) {
                best = Some((o.idx, gap, v));
            }
        };
        if let Some(list) = sim.occ.get(&ps.seg) {
            for o in list {
                consider(o, o.s);
            }
        }
        // cars on connectors that merge into this one, past the merge point
        if let Seg::Conn(cid) = ps.seg {
            if let Some(con) = net.connector(cid) {
                // who has turned off from the same lane, with the tail still in the way
                for (k, clear, on) in &sim.rooms.of(net, con).beside {
                    for o in sim.occ.get(&Seg::Conn(*k)).into_iter().flatten() {
                        if o.s - sim.cars[o.idx].len * 0.5 < *clear {
                            consider(o, o.s + on);
                        }
                    }
                }
                for cf in con.conflicts.iter().filter(|cf| cf.kind == ConflictKind::Merge) {
                    if let Some(list) = sim.occ.get(&Seg::Conn(cf.other)) {
                        for o in list {
                            if o.s >= cf.s_other - 0.5 {
                                consider(o, cf.s_self + (o.s - cf.s_other));
                            }
                        }
                    }
                }
            }
        }
        if best.is_some() {
            return best;
        }
    }
    None
}

/// How much faster than usual a driver goes while passing another car.
pub const PASSING: f32 = 1.1;

/// The desired speed of car `i` on its current segment.
pub fn desired_speed(sim: &TrafficSim, net: &RoadNetwork, i: usize) -> f32 {
    let c = &sim.cars[i];
    let limit = seg_limit(net, c.seg);
    let f = if c.emergency { 1.3 } else { c.p.speed_factor };
    (limit * f).max(2.0)
}

pub fn seg_limit(net: &RoadNetwork, s: Seg) -> f32 {
    match s {
        Seg::Lane(l) => net.lane(l).map(|x| x.speed_limit).unwrap_or(13.9),
        Seg::Conn(k) => net.connector(k).map(|x| x.speed_limit).unwrap_or(8.0),
    }
}

/// Decide car `i`'s acceleration for this step.
pub fn decide(sim: &TrafficSim, net: &RoadNetwork, book: &mut Book, i: usize, t: f64) -> Decision {
    let c = &sim.cars[i];
    let p = c.p.idm;
    let v = c.v;
    let mut d = Decision { gap: f32::INFINITY, hard_gap: f32::INFINITY, why: "cruise", ..Default::default() };
    let mut v0 = desired_speed(sim, net, i) * if c.overtake.is_some() { PASSING } else { 1.0 };
    // crashed: stand still with the hazards on
    if matches!(c.state, CarState::Crashed { .. }) {
        d.a = if v > 0.0 { -6.0 } else { 0.0 };
        d.why = "crashed";
        return d;
    }
    if matches!(c.state, CarState::AtStop { .. }) {
        d.a = if v > 0.0 { -2.0 } else { 0.0 };
        d.why = "at a bus stop";
        return d;
    }
    // a bus draws in to the kerb at its stop, and out again
    if c.bus.is_some() {
        let near = matches!((c.seg, c.dest), (Seg::Lane(l), Dest::Lane { lane, s }) if l == lane && (-1.0..28.0).contains(&(s - c.s)));
        d.lat_target = Some(if near { kerb_offset(sim, net, i, 0.05) } else { 0.0 });
    }
    // pull over for an emergency vehicle
    if c.yield_to.is_some() && !c.emergency {
        let kerb = kerb_offset(sim, net, i, PULL_OVER);
        d.lat_target = Some(kerb);
        v0 = if (c.lat - kerb).abs() < 0.3 { 0.0 } else { 3.0 };
        d.why = "pulling over for an emergency vehicle";
    }
    let look = (idm::stopping_distance(v, p.b) + v * 3.0 + 40.0).clamp(40.0, 160.0);
    let path = path_ahead(sim, net, i, look);
    let mut a = idm::free(&p, v, v0);
    if d.why == "cruise" && v0 > 0.0 && v < 0.5 * v0 {
        d.why = "accelerating";
    }
    let note = |a_new: f32, why: &'static str, a: &mut f32, d: &mut Decision| {
        if a_new < *a {
            *a = a_new;
            d.why = why;
        }
    };
    // curves and lower limits ahead
    for ps in path.iter().skip(1) {
        let lim = seg_limit(net, ps.seg) * if c.emergency { 1.3 } else { c.p.speed_factor };
        let lim = match ps.seg {
            Seg::Conn(_) => lim.min(seg_limit(net, ps.seg) * 1.05),
            _ => lim,
        };
        let ap = idm::approach(v, lim, ps.offset);
        note(ap * 0.8, "slowing for a bend or a lower limit", &mut a, &mut d);
    }
    // bends inside the lanes: down to a comfortable speed before the bend, not in it
    for ps in &path {
        let Seg::Lane(l) = ps.seg else { continue };
        for &(s, vb) in sim.index.bends.get(&l).map(|b| b.as_slice()).unwrap_or(&[]) {
            if s < ps.from_s - 5.0 || s > ps.to_s {
                continue;
            }
            let ap = idm::approach(v, vb * if c.emergency { 1.4 } else { c.p.speed_factor.sqrt() }, (ps.offset + s - ps.from_s).max(1.0));
            if ap < -0.6 * p.b {
                note(ap.max(-2.0 * p.b), "slowing for a bend or a lower limit", &mut a, &mut d);
            }
            // in the bend: no faster
            if (s - ps.from_s + ps.offset).abs() < 5.0 {
                note(idm::free(&p, v, vb * c.p.speed_factor.sqrt()), "slowing for a bend or a lower limit", &mut a, &mut d);
            }
        }
    }
    // the car ahead (the passed car is ignored while overtaking)
    // (the passed car while overtaking is left out by the lateral test)
    let skip = None;
    let mut emergency_passing = false;
    if let Some((li, gap, lv)) = find_leader(sim, net, i, &path, skip) {
        d.leader = Some(sim.cars[li].id);
        d.gap = gap;
        d.hard_gap = gap;
        let al = idm::accel(&p, v, v0.max(0.1), gap, v - lv);
        note(al, if sim.cars[li].v < 0.3 { "queueing" } else { "following" }, &mut a, &mut d);
    }
    // done passing, or out of road for it, with a car still alongside: fall back and pull in behind that car
    if c.overtake.is_none() && c.yield_to.is_none() && c.lat_target == 0.0 && c.lat.abs() > 0.6 {
        let beside = |o: &&Occ| {
            let oc = &sim.cars[o.idx];
            // (one that stands behind this car waits for it to go: two that wait for each other wait for good)
            let waits = oc.v < 0.3 && o.s < c.s;
            o.idx != i && !o.reverse && !waits && o.lat.abs() < c.lat.abs() && (o.s - c.s).abs() < (c.len + oc.len) * 0.5 + 0.6
        };
        if let Some(o) = sim.occ.get(&c.seg).and_then(|l| l.iter().find(beside)) {
            note(((sim.cars[o.idx].v - 2.5).max(0.0) - v).clamp(-4.0, 0.0), "falling in behind the car alongside", &mut a, &mut d);
        }
    }
    // still partly in the lane it is leaving (a lane change), or out in the opposing lane (overtaking)
    if let (Seg::Lane(l), true) = (c.seg, c.lat.abs() > 0.6) {
        if let Some((gap, lv, li)) = side_leader(sim, net, i, l) {
            if gap < d.hard_gap {
                d.hard_gap = gap;
            }
            let al = idm::accel(&p, v, v0.max(0.1), gap, v - lv);
            if al < a {
                d.leader = Some(sim.cars[li].id);
                d.gap = gap;
            }
            note(al, "following (changing lane)", &mut a, &mut d);
        }
    }
    if c.emergency {
        // slow when passing cars pulled over at the kerb
        for ps in path.iter().take(2) {
            if let Some(list) = sim.occ.get(&ps.seg) {
                if list.iter().any(|o| o.idx != i && sim.cars[o.idx].yield_to.is_some() && (o.s - ps.from_s + ps.offset).abs() < 12.0) {
                    emergency_passing = true;
                }
            }
        }
        if emergency_passing {
            note(idm::approach(v, 7.0, 6.0), "passing cars that pulled over", &mut a, &mut d);
        }
        // within its lane, or, past cars that could not get further over, across the centre line where it may
        let (room, over) = match c.seg {
            Seg::Lane(l) => net.lane(l).map_or((0.0, 0.0), |x| {
                (((x.width - c.width) * 0.5 - 0.05).max(0.0), if emergency_passing && x.opposing.is_some() { 0.8 } else { 0.0 })
            }),
            Seg::Conn(_) => (0.0, 0.0),
        };
        let kerb = kerb_offset(sim, net, i, PULL_OVER);
        // so far that a car at the kerb (up to 1.95 m wide) has a hand's breadth beside it
        let clear = 1.95 + 0.2 - kerb.abs();
        let away = (kerb.abs() * 0.8).min(room).max(clear.min(room + over));
        d.lat_target = Some(if net.config.left_hand { away } else { -away });
    }
    // the junction ahead
    if let Seg::Lane(l) = c.seg {
        let lane = net.lane(l);
        let at_end = c.plan.is_empty() && dest_here(net, c, l);
        if let (Some(lane), false) = (lane, at_end) {
            match c.conn.and_then(|k| net.connector(k)) {
                Some(con) => {
                    let exit = con.from_s.min(lane.length);
                    let dist = exit - c.s - c.len * 0.5;
                    let r = junction::approach(sim, net, book, i, con, dist, t);
                    if r.detector {
                        d.detector = Some(con.id);
                    }
                    d.stopped_at_line = r.at_line;
                    if r.ran_red {
                        d.ran_red = true;
                    }
                    if r.go {
                        if c.committed != Some(con.id) {
                            d.commit = Some(con.id);
                        }
                        if r.crawl {
                            note(idm::approach(v, 4.0, dist.max(1.0)), "through the red light with care", &mut a, &mut d);
                        }
                    } else {
                        if c.committed == Some(con.id) {
                            d.uncommit = true;
                        }
                        if r.stop {
                            let gap = dist - 0.5;
                            let ap = stop_accel(&p, v, gap);
                            note(ap, r.why, &mut a, &mut d);
                            d.hold_at = Some(exit);
                        }
                    }
                    if !d.why.starts_with("pulling") && (r.stop || r.why != "") && a >= -0.01 && v < 0.2 && !r.go {
                        d.why = r.why;
                    }
                }
                None => {
                    // wrong lane for the next turn (or nowhere to go): wait at the end of the lane
                    if !c.plan.is_empty() || !lane.successors.is_empty() {
                        let dist = lane.length - c.s - c.len * 0.5;
                        note(stop_accel(&p, v, dist - 0.5), "waiting to change lane for the turn", &mut a, &mut d);
                        d.hold_at = Some(lane.length);
                    }
                }
            }
        }
        if at_end {
            if let Some(lane) = lane {
                let dist = c.dest_s().min(lane.length) - c.s;
                if let Dest::Space { space, .. } = c.dest {
                    if bays::rolls_in(net, space, c.dest_s()) {
                        // (nobody comes to a stand first where the way in is straight ahead)
                        let slow = idm::approach(v, bays::SPEED, dist - 0.5);
                        if slow < -1.2 || v < bays::SPEED {
                            note(slow, "slowing to park", &mut a, &mut d);
                        }
                    } else {
                        note(stop_accel(&p, v, dist - 0.3), "stopping to park", &mut a, &mut d);
                    }
                }
            }
        }
    }
    // a bus in the wrong lane waits for a gap short of its stop
    if let Some((_, left)) = bus::wrong_lane(net, c) {
        note(stop_accel(&p, v, left + 0.3), "waiting for a gap in the kerb lane", &mut a, &mut d);
    }
    // a bus brakes for its stop, on this road or the next
    if let (Some(_), Dest::Lane { lane: dl, s: ds }) = (c.bus, c.dest) {
        if let Some(ps) = path.iter().rev().find(|ps| ps.seg == Seg::Lane(dl) && ps.from_s <= ds + 1.0) {
            if c.plan.is_empty() || ps.offset > 0.0 {
                note(stop_accel(&p, v, (ps.offset + ds - ps.from_s).max(0.0) + 0.5), "stopping at the bus stop", &mut a, &mut d);
            }
        }
    }
    // later junctions on the way: red lights and stop signs
    for ps in path.iter().skip(1) {
        if let Seg::Lane(l) = ps.seg {
            let Some(lane) = net.lane(l) else { continue };
            let k = lane.successors.iter().copied().find(|k| path.iter().any(|q| q.seg == Seg::Conn(*k)));
            let k = k.or_else(|| lane.successors.first().copied());
            if let Some(con) = k.and_then(|k| net.connector(k)) {
                let st = net.signal_state(con.id, t);
                // stop signs are obeyed from the lane itself; slow for them here only when that lane has room to stop in
                let must = matches!(st, SignalState::Red | SignalState::Yellow) || (st == SignalState::Off && matches!(con.control, Control::Stop | Control::AllWayStop) && lane.length - ps.from_s > c.len + 10.0);
                if must && !(c.emergency && st != SignalState::Off) {
                    let dist = ps.offset + (con.from_s.min(lane.length) - ps.from_s) - c.len * 0.5;
                    note(stop_accel(&p, v, dist - 0.5), "slowing for the junction ahead", &mut a, &mut d);
                }
            }
        }
    }
    // pedestrian crossings and people ahead
    let (a_p, why) = junction::people(sim, net, i, &path, t);
    note(a_p, why, &mut a, &mut d);
    // other obstacles: the player's car, vehicles not driven by traffic
    let (a_o, why_o, swerve) = obstacles(sim, net, i, &path, v0);
    note(a_o, why_o, &mut a, &mut d);
    if let Some(sw) = swerve {
        if d.lat_target.is_none() {
            d.lat_target = Some(sw);
        }
    }
    if !c.emergency && c.overtake.is_none() && d.lat_target.is_none() && c.yield_to.is_none() {
        d.lat_target = Some(0.0);
    }
    // indicators: the turn at the next junction
    if let (Seg::Lane(_), Some(con)) = (c.seg, c.conn.and_then(|k| net.connector(k))) {
        let dist = path.first().map(|p| p.to_s - c.s).unwrap_or(99.0);
        if dist < 40.0 && c.signals {
            d.indicator = match con.movement {
                Movement::Left | Movement::UTurn => -1,
                Movement::Right | Movement::Diverge => 1,
                _ => 0,
            };
            if net.config.left_hand && con.movement == Movement::Diverge {
                d.indicator = -1;
            }
        }
    }
    d.v0 = v0;
    d.a = a.max(-idm::B_MAX).min(p.a);
    d
}

/// IDM against a standing obstacle `gap` metres ahead (a stop line), with a short standstill gap.
pub fn stop_accel(p: &IdmParams, v: f32, gap: f32) -> f32 {
    if gap <= 0.0 {
        return -idm::B_MAX;
    }
    let q = IdmParams { s0: 0.5, ..*p };
    idm::accel(&q, v, 30.0, gap, v)
}

/// Lateral offset (in the lane's frame, positive right) that brings a car's side `past` metres over
/// the edge of its lane at the kerb side, or as far as there is road: tyres stay a hand's breadth from the kerb.
pub fn kerb_offset(sim: &TrafficSim, net: &RoadNetwork, i: usize, past: f32) -> f32 {
    let c = &sim.cars[i];
    let Seg::Lane(l) = c.seg else { return 0.0 };
    let left_hand = net.config.left_hand;
    let (w, beside) = match (net.lane(l), net.road(RoadId(l.road))) {
        (Some(lane), Some(road)) => (lane.width, room_beside(&road.profile, lane, left_hand)),
        _ => (3.0, 0.0),
    };
    let off = (w * 0.5 - c.width * 0.5 + (beside - KERB_GAP).min(past)).max(0.0);
    if left_hand { -off } else { off }
}

/// How far over the edge of its lane a car pulls when an emergency vehicle comes, metres.
const PULL_OVER: f32 = 1.2;

/// Between the tyres of a car that pulled over and the kerb, metres.
const KERB_GAP: f32 = 0.15;

/// Metres between a lane's outer edge and the kerb: other lanes of its direction, parking strip and shoulder.
fn room_beside(p: &Profile, lane: &Lane, left_hand: bool) -> f32 {
    let (left, right) = p.kerbs(left_hand);
    // the side of the road the lane's outer edge looks to, as seen from a to b
    let to_right = (lane.dir == Dir::Forward) != left_hand;
    let edge = if to_right { right - lane.offset } else { lane.offset - left };
    (edge - lane.width * 0.5).max(0.0)
}

/// Vehicles and people that are not traffic cars, in the way ahead: (accel, why, swerve offset).
fn obstacles(sim: &TrafficSim, net: &RoadNetwork, i: usize, path: &[PathSeg], v0: f32) -> (f32, &'static str, Option<f32>) {
    let c = &sim.cars[i];
    let mut a = f32::INFINITY;
    let mut why = "";
    let mut swerve = None;
    if sim.obstacles.is_empty() {
        return (a, why, swerve);
    }
    let Some(pos) = c.pos else { return (a, why, swerve) };
    for ob in sim.obstacles.iter().filter(|o| o.kind != ObstacleKind::Pedestrian) {
        if ob.pos.distance(pos) > 70.0 {
            continue;
        }
        let Some((s_ahead, lat, lane_w, along)) = project_ahead(net, path, ob.pos, c) else { continue };
        let (deep, wide) = ob.extent(along);
        let reach = (lane_w + c.width) * 0.5 + wide;
        if lat.abs() > reach {
            continue;
        }
        let v_ob = ob.vel.dot(along);
        let gap = s_ahead - c.len * 0.5 - deep;
        // room to pass inside the lane?
        let need = c.width * 0.5 + wide + 0.4 - lat.abs();
        let room = lane_w * 0.5 - c.width * 0.5 + 0.3;
        if ob.vel.length() < 1.0 && need <= -0.2 {
            // (it stands clear of the way)
            continue;
        }
        if ob.vel.length() < 1.0 && need <= room && gap > 2.0 {
            let off = -lat.signum() * need.max(0.0);
            swerve = Some(off);
            let ap = idm::approach(c.v, 5.0f32.min(v0), gap);
            if ap < a {
                a = ap;
                why = "swerving round an obstacle";
            }
            continue;
        }
        if lat.abs() > lane_w * 0.5 + wide + c.width * 0.5 - 0.1 {
            continue;
        }
        let al = idm::accel(&c.p.idm, c.v, v0.max(0.1), gap, c.v - v_ob);
        if al < a {
            a = al;
            why = if al < -4.0 { "emergency braking" } else { "slowing for a vehicle" };
        }
    }
    (a, why, swerve)
}

/// How far from the middle of a lane somebody still counts as on or beside it, metres.
const PROJECT_REACH: f32 = 8.0;

/// The boxes outside which `project_ahead` finds nothing: a look at them is far cheaper than a walk along the lanes
/// for everybody on the pavement.
pub fn reach_ahead(net: &RoadNetwork, path: &[PathSeg]) -> Vec<(Vec2, Vec2)> {
    path.iter()
        .take(3)
        .map_while(|ps| match ps.seg {
            Seg::Lane(l) => net.lane(l).map(|x| &x.points),
            Seg::Conn(k) => net.connector(k).map(|x| &x.points),
        })
        .map(|pts| {
            let (lo, hi) = pts.iter().fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(lo, hi), p| (lo.min(geom::xz(*p)), hi.max(geom::xz(*p))));
            (lo - PROJECT_REACH, hi + PROJECT_REACH)
        })
        .collect()
}

/// Where a point lies along the way ahead: (distance ahead of the car's centre, lateral offset from the path,
/// lane width there, path direction).
pub fn project_ahead(net: &RoadNetwork, path: &[PathSeg], q: Vec2, c: &Car) -> Option<(f32, f32, f32, Vec2)> {
    for ps in path.iter().take(3) {
        let (pts, w) = match ps.seg {
            Seg::Lane(l) => {
                let x = net.lane(l)?;
                (&x.points, x.width)
            }
            Seg::Conn(k) => {
                let x = net.connector(k)?;
                (&x.points, 3.2)
            }
        };
        let (dist, s, foot) = geom::project(pts, q);
        if s < ps.from_s - 0.5 || s > ps.to_s + 0.5 || dist > PROJECT_REACH {
            continue;
        }
        let (_, dir) = geom::at(pts, s);
        let side = geom::right(dir).dot(q - geom::xz(foot));
        let ahead = ps.offset + (s - ps.from_s);
        if ahead < -c.len * 0.5 {
            continue;
        }
        return Some((ahead, side.signum() * dist, w, dir));
    }
    None
}

/// The nearest car ahead in the lane car `i` overlaps sideways (the one it is leaving, or the opposing lane when
/// overtaking): (bumper gap, its speed along our way, index).
pub fn side_leader(sim: &TrafficSim, net: &RoadNetwork, i: usize, l: LaneId) -> Option<(f32, f32, usize)> {
    let c = &sim.cars[i];
    let lane = net.lane(l)?;
    let sign = if lane.dir == Dir::Forward { 1.0 } else { -1.0 };
    let same = if c.lat > 0.0 { lane.right } else { lane.left };
    let (nb, reverse) = match same {
        Some(nb) => (nb, false),
        None => {
            let o = lane.opposing?;
            let ol = net.lane(o)?;
            // the opposing lane lies on this side?
            if ((ol.offset - lane.offset) * sign).signum() != c.lat.signum() {
                return None;
            }
            (o, true)
        }
    };
    let nl = net.lane(nb)?;
    let shift = (nl.offset - lane.offset) * sign;
    let lat_n = if reverse { -(c.lat - shift) } else { c.lat - shift };
    let s2 = if reverse { nl.length - c.s * nl.length / lane.length.max(0.1) } else { c.s * nl.length / lane.length.max(0.1) };
    let mut best: Option<(f32, f32, usize)> = None;
    for o in sim.occ.get(&Seg::Lane(nb))? {
        if o.idx == i {
            continue;
        }
        let oc = &sim.cars[o.idx];
        let ahead = if reverse { s2 - o.s } else { o.s - s2 };
        if ahead <= 0.0 || (o.lat - lat_n).abs() > (c.width + oc.width) * 0.5 + 0.1 {
            continue;
        }
        let gap = ahead - (c.len + oc.len) * 0.5;
        let v = if reverse != o.reverse { -oc.v } else { oc.v };
        if best.is_none_or(|b| gap < b.0) {
            best = Some((gap, v, o.idx));
        }
    }
    best
}
