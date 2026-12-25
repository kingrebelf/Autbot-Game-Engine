//! Lane-level routing: time-dependent A* over lanes and connectors with turn costs, stop and give-way delays,
//! waits at red lights, lane changes and closures. Emergency vehicles may pass red lights, ignore closures
//! that are not physical, and drive against the flow in the opposing lane past a physical lane closure.

use super::geom::{self, xz};
use super::*;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct RouteOptions {
    pub emergency: bool,
    /// departure time (simulation seconds): signals and closures are read at the times the car gets there
    pub depart: f64,
    /// seconds a lane change costs on top of its distance
    pub lane_change_s: f32,
    /// not over streets of a time before cars
    pub motor: bool,
}

impl Default for RouteOptions {
    fn default() -> Self {
        RouteOptions { emergency: false, depart: 0.0, lane_change_s: 3.0, motor: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    Lane,
    Connector,
    LaneChange,
    /// in the opposing lane against its flow (emergency vehicles)
    Contraflow,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RouteStep {
    pub kind: StepKind,
    pub lane: Option<LaneId>,
    pub connector: Option<ConnectorId>,
    /// distance range on the lane or connector
    pub s0: f32,
    pub s1: f32,
    /// arrival time at the start of the step
    pub arrive: f64,
    /// seconds waited before the step (red light, stop sign)
    pub wait_s: f32,
    /// an emergency vehicle went through a red light here
    pub passes_red: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Route {
    pub steps: Vec<RouteStep>,
    /// the lanes in order (lane changes and contraflow included)
    pub lanes: Vec<LaneId>,
    pub points: Vec<Vec3>,
    pub length: f32,
    pub time_s: f32,
    pub red_lights_passed: usize,
    pub signal_wait_s: f32,
    pub emergency: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Item {
    f: f64,
    node: usize,
}
impl Eq for Item {}
impl Ord for Item {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.partial_cmp(&self.f).unwrap_or(Ordering::Equal)
    }
}
impl PartialOrd for Item {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

#[derive(Clone, Copy)]
struct Edge {
    kind: StepKind,
    connector: Option<ConnectorId>,
    /// where the previous lane was left
    leave_s: f32,
    wait: f32,
    red: bool,
    /// time at the start of the edge (after any wait)
    t_edge: f64,
}

#[derive(Clone, Copy)]
struct Label {
    lane: LaneId,
    contra: bool,
    entry_s: f32,
    t: f64,
    prev: Option<(usize, Edge)>,
    done: bool,
}

impl RoadNetwork {
    /// Seconds until the connector's light lets traffic go, from time t (0 if green or not signalled).
    pub fn signal_wait(&self, c: ConnectorId, t: f64) -> f32 {
        let st = self.signal_state(c, t);
        if matches!(st, SignalState::Green | SignalState::Permissive | SignalState::Off) {
            return 0.0;
        }
        let mut k = 0.5;
        while k < 300.0 {
            if matches!(self.signal_state(c, t + k as f64), SignalState::Green | SignalState::Permissive) {
                return k;
            }
            k += 0.5;
        }
        300.0
    }

    /// Route from a point on a lane to a point on a lane.
    pub fn route(&self, from: (LaneId, f32), to: (LaneId, f32), opt: &RouteOptions) -> Result<Route, String> {
        let em = opt.emergency;
        let goal_lane = self.lane(to.0).ok_or("no such goal lane")?;
        let goal_p = geom::at(&goal_lane.points, to.1).0;
        self.lane(from.0).ok_or("no such start lane")?;
        let vmax = 40.0 * if em { 1.25 } else { 1.0 };
        let h = |p: Vec3| (xz(p).distance(xz(goal_p)) / vmax) as f64;
        let mut labels: Vec<Label> = vec![];
        let mut index: HashMap<(LaneId, bool), usize> = HashMap::new();
        let mut heap = BinaryHeap::new();
        labels.push(Label { lane: from.0, contra: false, entry_s: from.1, t: opt.depart, prev: None, done: false });
        index.insert((from.0, false), 0);
        heap.push(Item { f: opt.depart + h(geom::at(&self.lane(from.0).unwrap().points, from.1).0), node: 0 });
        let mut best_goal: Option<(f64, usize)> = None;
        let mut pops = 0usize;
        while let Some(Item { f, node }) = heap.pop() {
            if let Some((tg, _)) = best_goal
                && f >= tg {
                    break;
                }
            if labels[node].done {
                continue;
            }
            labels[node].done = true;
            pops += 1;
            if pops > 400_000 {
                break;
            }
            let Label { lane, contra, entry_s, t, .. } = labels[node];
            let l = self.lane(lane).unwrap();
            let v = (l.speed_limit * if em { 1.25 } else { 1.0 } * if contra { 0.6 } else { 1.0 }).max(1.0);
            // the goal on this lane
            if lane == to.0 && !contra && to.1 >= entry_s - 0.01 {
                let tg = t + ((to.1 - entry_s).max(0.0) / v) as f64;
                if best_goal.is_none_or(|b| tg < b.0) {
                    best_goal = Some((tg, node));
                }
            }
            let mut relax = |labels: &mut Vec<Label>, heap: &mut BinaryHeap<Item>, key: (LaneId, bool), entry: f32, t2: f64, e: Edge| {
                let Some(nl) = self.lane(key.0) else { return };
                let p = geom::at(&nl.points, entry).0;
                match index.get(&key) {
                    Some(&k) if labels[k].done || labels[k].t <= t2 => {}
                    Some(&k) => {
                        labels[k] = Label { lane: key.0, contra: key.1, entry_s: entry, t: t2, prev: Some((node, e)), done: false };
                        heap.push(Item { f: t2 + h(p), node: k });
                    }
                    None => {
                        labels.push(Label { lane: key.0, contra: key.1, entry_s: entry, t: t2, prev: Some((node, e)), done: false });
                        let k = labels.len() - 1;
                        index.insert(key, k);
                        heap.push(Item { f: t2 + h(p), node: k });
                    }
                }
            };
            // through junctions
            for &cid in &l.successors {
                let Some(c) = self.connector(cid) else { continue };
                if c.from_s < entry_s - 0.5 || opt.motor && !em && self.road(RoadId(c.to.road)).is_some_and(|r| r.motoring() == 0.0) {
                    continue;
                }
                let tc = t + ((c.from_s - entry_s).max(0.0) / v) as f64;
                let jid = JunctionId(cid.junction);
                if self.junction_closed(jid, tc, em) || (!contra && self.lane_closed(c.from, tc, em) && lane != from.0) {
                    continue;
                }
                let to_closed = self.lane_closed(c.to, tc, em);
                let mut contra_next = false;
                if to_closed {
                    // an emergency vehicle can take the opposing lane past a physical closure
                    let opp = self.lane(c.to).and_then(|x| x.opposing);
                    match opp {
                        Some(o) if em && !self.lane_closed(o, tc, true) => contra_next = true,
                        _ => continue,
                    }
                }
                let mut wait = 0.0f32;
                let mut red = false;
                match c.control {
                    Control::Signal => {
                        let w = self.signal_wait(cid, tc);
                        if w > 0.0 {
                            if em {
                                red = true;
                                wait = 2.0;
                            } else {
                                wait = w;
                            }
                        }
                    }
                    Control::Stop => wait = 3.0,
                    Control::AllWayStop => wait = 4.0,
                    Control::Yield => wait = 1.0,
                    Control::Roundabout => wait = 1.5,
                    Control::None => {}
                }
                let near = if self.config.left_hand { Movement::Left } else { Movement::Right };
                let turn = match c.movement {
                    Movement::Straight | Movement::Merge | Movement::Diverge => 0.0,
                    Movement::UTurn => 10.0,
                    m if m == near => 2.0,
                    _ => 3.0,
                };
                let vc = c.speed_limit.min(v * 1.25).max(2.0);
                let t_edge = tc + wait as f64;
                let t2 = t_edge + (turn + c.length / vc) as f64;
                relax(&mut labels, &mut heap, (c.to, contra_next), c.to_s, t2, Edge { kind: StepKind::Connector, connector: Some(cid), leave_s: c.from_s, wait, red, t_edge });
            }
            // lane changes
            if !contra {
                for nb in [l.left, l.right].into_iter().flatten() {
                    let s_new = entry_s + 20.0;
                    let Some(nl) = self.lane(nb) else { continue };
                    if s_new > nl.length - 5.0 || self.lane_closed(nb, t, em) {
                        continue;
                    }
                    let t2 = t + (20.0 / v + opt.lane_change_s) as f64;
                    relax(&mut labels, &mut heap, (nb, false), s_new, t2, Edge { kind: StepKind::LaneChange, connector: None, leave_s: entry_s + 5.0, wait: 0.0, red: false, t_edge: t });
                }
            }
        }
        let Some((t_goal, gnode)) = best_goal else {
            return Err(if em { "no route, even for an emergency vehicle".into() } else { "no route (closures, one-way streets or turn rules block every way)".into() });
        };
        // walk back
        let mut chain: Vec<usize> = vec![gnode];
        while let Some((p, _)) = labels[*chain.last().unwrap()].prev {
            chain.push(p);
        }
        chain.reverse();
        let mut steps = vec![];
        let mut points: Vec<Vec3> = vec![];
        let mut lanes = vec![];
        let push = |points: &mut Vec<Vec3>, pts: Vec<Vec3>| {
            for p in pts {
                if points.last().map(|q| q.distance(p) > 0.05).unwrap_or(true) {
                    points.push(p);
                }
            }
        };
        let mut reds = 0;
        let mut waits = 0.0;
        for (k, &node) in chain.iter().enumerate() {
            let lb = labels[node];
            let l = self.lane(lb.lane).unwrap();
            let next = chain.get(k + 1).and_then(|&n| labels[n].prev.map(|p| p.1));
            let exit_s = match next {
                Some(e) => e.leave_s,
                None => to.1,
            }
            .max(lb.entry_s);
            let lane_pts = if lb.contra {
                match l.opposing.and_then(|o| self.lane(o)) {
                    Some(o) => geom::reversed(&geom::slice(&o.points, o.length - exit_s.min(o.length), o.length - lb.entry_s.min(o.length))),
                    None => geom::slice(&l.points, lb.entry_s, exit_s),
                }
            } else {
                geom::slice(&l.points, lb.entry_s, exit_s)
            };
            push(&mut points, lane_pts);
            lanes.push(lb.lane);
            steps.push(RouteStep { kind: if lb.contra { StepKind::Contraflow } else { StepKind::Lane }, lane: Some(lb.lane), connector: None, s0: lb.entry_s, s1: exit_s, arrive: lb.t, wait_s: 0.0, passes_red: false });
            if let Some(e) = next {
                match e.kind {
                    StepKind::Connector => {
                        let c = self.connector(e.connector.unwrap()).unwrap();
                        push(&mut points, c.points.clone());
                        if e.red {
                            reds += 1;
                        }
                        waits += e.wait;
                        steps.push(RouteStep { kind: StepKind::Connector, lane: None, connector: e.connector, s0: 0.0, s1: c.length, arrive: e.t_edge - e.wait as f64, wait_s: e.wait, passes_red: e.red });
                    }
                    _ => {
                        steps.push(RouteStep { kind: StepKind::LaneChange, lane: None, connector: None, s0: e.leave_s, s1: e.leave_s + 15.0, arrive: e.t_edge, wait_s: 0.0, passes_red: false });
                    }
                }
            }
        }
        let length = geom::length(&points);
        Ok(Route { steps, lanes, points, length, time_s: (t_goal - opt.depart) as f32, red_lights_passed: reds, signal_wait_s: waits, emergency: em })
    }

    /// Route between two points (snapped to the nearest lanes; `heading` picks the side of the road to start on).
    pub fn route_points(&self, from: Vec2, to: Vec2, heading: Option<Vec2>, opt: &RouteOptions) -> Result<Route, String> {
        let (fl, fs, _) = self.nearest_lane(from, heading).ok_or("the network has no lanes")?;
        let (tl, ts, _) = self.nearest_lane(to, None).ok_or("the network has no lanes")?;
        // the goal may be on either side of its road: try the lane found and its opposite
        let mut best: Option<Route> = None;
        let mut goals = vec![(tl, ts)];
        if let Some(o) = self.lane(tl).and_then(|l| l.opposing).and_then(|o| self.lane(o)) {
            let (_, s, _) = geom::project(&o.points, to);
            goals.push((o.id, s));
        }
        let mut err = String::new();
        for g in goals {
            match self.route((fl, fs), g, opt) {
                Ok(r) if best.as_ref().is_none_or(|b| r.time_s < b.time_s) => best = Some(r),
                Ok(_) => {}
                Err(e) => err = e,
            }
        }
        best.ok_or(err)
    }
}
