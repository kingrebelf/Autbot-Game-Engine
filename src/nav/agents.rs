//! NPC wayfinding: entities that walk (or drive, swim, sail) along planned routes, with
//! simple behaviours on top: go somewhere, wander, patrol, keep a daily schedule, follow.
//! Agents step aside for each other (separation steering) and re-plan when stuck.

use super::plan::{Route, Waypoint};
use super::profile::Profile;
use super::world::{dist, P2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Target {
    /// [x, z]
    Point(P2),
    /// a place name ("tavern", "The Inn/kitchen") or "player"
    Name(String),
    /// an entity id
    Entity(u32),
}

impl Target {
    pub fn describe(&self) -> String {
        match self {
            Target::Point(p) => format!("({:.0}, {:.0})", p[0], p[1]),
            Target::Name(n) => n.clone(),
            Target::Entity(id) => format!("entity {id}"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Behaviour {
    Idle,
    GoTo { target: Target },
    Wander { center: P2, radius: f32, pause: [f32; 2] },
    Patrol { points: Vec<Target>, #[serde(default = "yes")] looped: bool, #[serde(default)] pause: f32 },
    /// hour (0-24) -> where to be from then on
    Schedule { entries: Vec<(f32, Target)> },
    Follow { target: Target, distance: f32 },
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Idle,
    Planning,
    Moving,
    Waiting,
    Arrived,
    Failed,
}

impl State {
    /// As serde writes it.
    pub fn name(&self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Planning => "planning",
            State::Moving => "moving",
            State::Waiting => "waiting",
            State::Arrived => "arrived",
            State::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Agent {
    pub id: u32,
    pub profile: Profile,
    pub behaviour: Behaviour,
    pub state: State,
    /// the goal being travelled to now
    pub goal: Option<Target>,
    pub route: Vec<Waypoint>,
    pub next: usize,
    pub eta_s: f32,
    pub reason: Option<String>,
    /// speed multiplier on top of the profile (an agent in a hurry, a tired one)
    pub pace: f32,
    /// height of the entity's origin above its feet
    pub foot_offset: f32,
    #[serde(skip)]
    pub wait: f32,
    #[serde(skip)]
    pub patrol_i: usize,
    #[serde(skip)]
    pub replans: u32,
    #[serde(skip)]
    pub stuck_t: f32,
    #[serde(skip)]
    pub stuck_from: P2,
    #[serde(skip)]
    pub follow_t: f32,
    #[serde(skip)]
    pub rng: u64,
    /// set when a new plan is wanted (the engine plans a few per frame)
    #[serde(skip)]
    pub want_plan: bool,
    /// something else walks this entity (the population's own steering): it is listed here so that traffic and
    /// tools see a person on foot, but it is not planned for or moved
    pub external: bool,
    /// plans in a row that found no way: the pause before the next one grows with them
    #[serde(skip)]
    pub fails: u32,
    /// the schedule entry the agent is on
    #[serde(skip)]
    pub sched_i: Option<usize>,
}

/// What an agent reports after a step.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Arrived(u32, String),
    Failed(u32, String),
    Departed(u32, String),
}

impl Agent {
    pub fn new(id: u32, profile: Profile, behaviour: Behaviour, foot_offset: f32) -> Agent {
        let mut a = Agent {
            id,
            profile,
            behaviour,
            state: State::Idle,
            goal: None,
            route: vec![],
            next: 0,
            eta_s: 0.0,
            reason: None,
            pace: 1.0,
            foot_offset,
            wait: 0.0,
            patrol_i: 0,
            replans: 0,
            stuck_t: 0.0,
            stuck_from: [0.0; 2],
            follow_t: 0.0,
            rng: 0x9e37_79b9_7f4a_7c15 ^ (id as u64).wrapping_mul(0x2545_f491_4f6c_dd1d),
            want_plan: false,
            external: false,
            fails: 0,
            sched_i: None,
        };
        a.start();
        a
    }

    pub fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    /// (Re)start the behaviour from the beginning.
    pub fn start(&mut self) {
        self.route.clear();
        self.next = 0;
        self.reason = None;
        self.replans = 0;
        self.sched_i = None;
        self.patrol_i = 0;
        match self.behaviour.clone() {
            Behaviour::Idle => {
                self.goal = None;
                self.state = State::Idle;
            }
            Behaviour::GoTo { target } => self.set_goal(target),
            Behaviour::Patrol { points, .. } => {
                if let Some(p) = points.first() {
                    self.set_goal(p.clone());
                }
            }
            Behaviour::Follow { target, .. } => self.set_goal(target),
            Behaviour::Wander { .. } | Behaviour::Schedule { .. } => {
                self.goal = None;
                self.state = State::Waiting;
                self.wait = 0.0;
            }
        }
    }

    pub fn set_goal(&mut self, t: Target) {
        self.goal = Some(t);
        self.state = State::Planning;
        self.want_plan = true;
    }

    pub fn take_route(&mut self, r: Route, from: P2) {
        self.route = r.waypoints;
        self.eta_s = r.time_s / self.pace.max(0.05);
        self.fails = 0;
        self.next = if self.route.len() > 1 { 1 } else { 0 };
        self.state = State::Moving;
        self.stuck_t = 0.0;
        self.stuck_from = from;
        self.reason = None;
    }

    pub fn fail(&mut self, why: String) -> Event {
        self.state = State::Failed;
        self.reason = Some(why.clone());
        self.route.clear();
        // wanderers and patrols keep going after a pause
        if matches!(self.behaviour, Behaviour::Wander { .. } | Behaviour::Patrol { .. } | Behaviour::Schedule { .. } | Behaviour::Follow { .. }) {
            self.state = State::Waiting;
            self.wait = 3.0 * (1 << self.fails.min(5)) as f32;
            self.fails += 1;
            if let Behaviour::Patrol { points, .. } = &self.behaviour {
                self.patrol_i = (self.patrol_i + 1) % points.len().max(1);
            }
        }
        Event::Failed(self.id, why)
    }

    /// Decide what to do next when idle/waiting: `hour` is the time of day.
    pub fn think(&mut self, dt: f32, hour: f32) -> Option<Event> {
        match self.behaviour.clone() {
            Behaviour::Schedule { entries } if !entries.is_empty() => {
                // the latest entry whose hour has passed (wrapping round midnight)
                let mut best = entries.len() - 1;
                let mut best_h = f32::MIN;
                for (i, (h, _)) in entries.iter().enumerate() {
                    if *h <= hour && *h > best_h {
                        best = i;
                        best_h = *h;
                    }
                }
                if best_h == f32::MIN {
                    best = entries.iter().enumerate().max_by(|a, b| a.1.0.total_cmp(&b.1.0)).map(|x| x.0).unwrap_or(0);
                }
                if self.sched_i != Some(best) {
                    self.sched_i = Some(best);
                    self.replans = 0;
                    self.set_goal(entries[best].1.clone());
                    return Some(Event::Departed(self.id, entries[best].1.describe()));
                }
                None
            }
            _ if self.state != State::Waiting => None,
            Behaviour::Wander { center, radius, .. } => {
                self.wait -= dt;
                if self.wait <= 0.0 {
                    let a = self.rand() * std::f32::consts::TAU;
                    let r = radius * self.rand().sqrt();
                    self.set_goal(Target::Point([center[0] + a.cos() * r, center[1] + a.sin() * r]));
                }
                None
            }
            Behaviour::Patrol { points, .. } => {
                self.wait -= dt;
                if self.wait <= 0.0 && !points.is_empty() {
                    self.set_goal(points[self.patrol_i % points.len()].clone());
                }
                None
            }
            Behaviour::Follow { target, .. } => {
                self.wait -= dt;
                if self.wait <= 0.0 {
                    self.set_goal(target);
                }
                None
            }
            _ => None,
        }
    }

    fn arrived(&mut self) -> Event {
        let what = self.goal.as_ref().map(|g| g.describe()).unwrap_or_default();
        self.route.clear();
        self.state = State::Arrived;
        match &self.behaviour {
            Behaviour::Wander { pause, .. } => {
                self.state = State::Waiting;
                self.wait = pause[0] + (pause[1] - pause[0]).max(0.0) * self.rand();
            }
            Behaviour::Patrol { points, looped, pause } => {
                let n = points.len().max(1);
                if *looped || self.patrol_i + 1 < n {
                    self.patrol_i = (self.patrol_i + 1) % n;
                    self.state = State::Waiting;
                    self.wait = *pause;
                }
            }
            Behaviour::Follow { .. } => {
                self.state = State::Waiting;
                self.wait = 1.0;
            }
            _ => {}
        }
        self.replans = 0;
        Event::Arrived(self.id, what)
    }

    /// Speed along the waypoint we are heading to.
    fn speed(&self, to: &Waypoint) -> f32 {
        let p = &self.profile;
        let base = match to.kind {
            "road" | "bridge" if p.road_speed > 0.0 => p.road_speed,
            "water" if !p.water_only => p.swim_speed,
            "stairs" => p.speed * 0.55,
            "door" => p.speed * 0.8,
            _ => p.speed,
        };
        base * self.pace
    }

    /// Move along the route. `pos` is the feet position [x, y, z]; `push` is the
    /// separation from neighbours (metres per second, sideways). `ground` gives the
    /// height of the ground. Returns the new position, a yaw in degrees and any event.
    pub fn advance(&mut self, dt: f32, pos: [f32; 3], push: P2, ground: &dyn Fn(P2) -> f32, stop_at: f32) -> ([f32; 3], Option<f32>, Option<Event>) {
        if self.state != State::Moving || self.route.is_empty() {
            return (pos, None, None);
        }
        let mut p = [pos[0], pos[2]];
        let mut y = pos[1];
        let mut budget = self.speed(&self.route[self.next.min(self.route.len() - 1)]) * dt;
        let mut yaw = None;
        let last = self.route.len() - 1;
        while budget > 0.0 && self.next <= last {
            let to = self.route[self.next].clone();
            let d = dist(p, to.p2());
            let remaining_total = d + self.route[self.next..].windows(2).map(|w| dist(w[0].p2(), w[1].p2())).sum::<f32>();
            if remaining_total <= stop_at {
                return (self.place(p, y, &to, ground, 1.0), yaw, Some(self.arrived()));
            }
            if d > 1e-4 {
                yaw = Some((to.x - p[0]).atan2(-(to.z - p[1])).to_degrees());
            }
            let from_y = y;
            if d <= budget {
                p = to.p2();
                budget -= d;
                y = self.place(p, y, &to, ground, 1.0)[1];
                self.next += 1;
                if self.next > last {
                    return ([p[0], y, p[1]], yaw, Some(self.arrived()));
                }
            } else {
                let f = budget / d;
                p = [p[0] + (to.x - p[0]) * f, p[1] + (to.z - p[1]) * f];
                // indoors and on stairs, height follows the waypoints
                y = if to.fixed_height() { from_y + (to.y - from_y) * f } else { self.place(p, y, &to, ground, f)[1] };
                budget = 0.0;
            }
        }
        // separation (only outdoors, never through walls)
        let indoor = self.route.get(self.next).is_some_and(|w| w.building.is_some());
        if !indoor {
            p = [p[0] + push[0] * dt, p[1] + push[1] * dt];
        }
        // stuck?
        self.stuck_t += dt;
        if self.stuck_t > 4.0 {
            if dist(p, self.stuck_from) < 0.4 {
                self.stuck_t = 0.0;
                self.replans += 1;
                if self.replans > 3 {
                    let ev = self.fail("stuck".into());
                    return ([p[0], y, p[1]], yaw, Some(ev));
                }
                self.want_plan = true;
                self.state = State::Planning;
            }
            self.stuck_t = 0.0;
            self.stuck_from = p;
        }
        ([p[0], y, p[1]], yaw, None)
    }

    fn place(&self, p: P2, y: f32, to: &Waypoint, ground: &dyn Fn(P2) -> f32, f: f32) -> [f32; 3] {
        let y = if to.fixed_height() {
            y + (to.y - y) * f
        } else if to.kind == "water" {
            to.y
        } else {
            ground(p)
        };
        [p[0], y, p[1]]
    }
}

impl Agent {
    /// Where the agent wants to go right now (metres per second), for predicting collisions.
    pub fn desired_velocity(&self, p: P2) -> P2 {
        if self.state != State::Moving || self.route.is_empty() {
            return [0.0, 0.0];
        }
        let to = &self.route[self.next.min(self.route.len() - 1)];
        let d = dist(p, to.p2());
        if d < 1e-3 {
            return [0.0, 0.0];
        }
        let s = self.speed(to);
        [(to.x - p[0]) / d * s, (to.z - p[1]) / d * s]
    }
}

/// Predictive avoidance by time to closest approach. `agents` are (position, velocity, radius) of walkers that
/// give way to each other; `obstacles` are things that move but do not give way (the player, vehicles, rolling
/// crates). Anyone who will pass closer than the two radii plus a margin within `horizon` seconds is pushed
/// sideways now, harder the sooner and the closer, so people start stepping aside before they bump, and step
/// well clear of a car coming at them. Returns a push per agent in metres per second.
pub fn avoidance(agents: &[(P2, P2, f32)], obstacles: &[(P2, P2, f32)], horizon: f32) -> Vec<P2> {
    use std::collections::HashMap;
    const CELL: f32 = 8.0;
    let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (i, (p, _, _)) in agents.iter().enumerate() {
        grid.entry(((p[0] / CELL).floor() as i32, (p[1] / CELL).floor() as i32)).or_default().push(i);
    }
    let push_from = |p: P2, v: P2, r: f32, q: P2, w: P2, rq: f32, weight: f32| -> P2 {
        let dp = [q[0] - p[0], q[1] - p[1]];
        let dv = [w[0] - v[0], w[1] - v[1]];
        let vv = dv[0] * dv[0] + dv[1] * dv[1];
        let t = if vv > 1e-6 { (-(dp[0] * dv[0] + dp[1] * dv[1]) / vv).clamp(0.0, horizon) } else { 0.0 };
        let c = [dp[0] + dv[0] * t, dp[1] + dv[1] * t];
        let dmin = (c[0] * c[0] + c[1] * c[1]).sqrt();
        let want = r + rq + 0.35;
        if dmin >= want {
            return [0.0, 0.0];
        }
        // away from where the other will be at the closest moment; head-on: to the right of the way they come
        let (ux, uz) = if dmin > 1e-3 {
            (-c[0] / dmin, -c[1] / dmin)
        } else if vv > 1e-6 {
            let l = vv.sqrt();
            (dv[1] / l, -dv[0] / l)
        } else {
            (1.0, 0.0)
        };
        let k = (want - dmin) / want * (1.0 - t / horizon).max(0.15) * weight;
        [ux * k, uz * k]
    };
    agents
        .iter()
        .enumerate()
        .map(|(i, &(p, v, r))| {
            let mut f = [0.0f32; 2];
            let (cx, cz) = ((p[0] / CELL).floor() as i32, (p[1] / CELL).floor() as i32);
            for dx in -1..=1 {
                for dz in -1..=1 {
                    for &j in grid.get(&(cx + dx, cz + dz)).into_iter().flatten() {
                        if j != i {
                            let (q, w, rq) = agents[j];
                            // each gives way half
                            let d = push_from(p, v, r, q, w, rq, 0.9);
                            f[0] += d[0];
                            f[1] += d[1];
                        }
                    }
                }
            }
            for &(q, w, rq) in obstacles {
                let reach = horizon * ((w[0] * w[0] + w[1] * w[1]).sqrt() + 3.0) + rq + 2.0;
                if dist(p, q) > reach {
                    continue;
                }
                // a car doing 15 m/s: step away briskly
                let speed = (w[0] * w[0] + w[1] * w[1]).sqrt();
                let d = push_from(p, v, r, q, w, rq, 2.0 + speed * 0.15);
                f[0] += d[0];
                f[1] += d[1];
            }
            // no faster than a brisk sidestep
            let m = (f[0] * f[0] + f[1] * f[1]).sqrt();
            if m > 3.0 {
                f = [f[0] / m * 3.0, f[1] / m * 3.0];
            }
            f
        })
        .collect()
}

/// Separation steering: for each agent, a sideways push away from neighbours that are
/// closer than their two radii plus a margin. O(n^2) within a hash grid of 8 m cells.
pub fn separation(pos: &[(P2, f32)]) -> Vec<P2> {
    use std::collections::HashMap;
    let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (i, (p, _)) in pos.iter().enumerate() {
        grid.entry(((p[0] / 8.0).floor() as i32, (p[1] / 8.0).floor() as i32)).or_default().push(i);
    }
    pos.iter()
        .enumerate()
        .map(|(i, (p, r))| {
            let (cx, cz) = ((p[0] / 8.0).floor() as i32, (p[1] / 8.0).floor() as i32);
            let mut f = [0.0f32; 2];
            for dx in -1..=1 {
                for dz in -1..=1 {
                    for &j in grid.get(&(cx + dx, cz + dz)).into_iter().flatten() {
                        if j == i {
                            continue;
                        }
                        let (q, rq) = pos[j];
                        let want = r + rq + 0.3;
                        let d = dist(*p, q);
                        if d < want {
                            let (ux, uz) = if d > 1e-3 { ((p[0] - q[0]) / d, (p[1] - q[1]) / d) } else if i < j { (1.0, 0.0) } else { (-1.0, 0.0) };
                            let k = (want - d) / want * 1.5;
                            f[0] += ux * k;
                            f[1] += uz * k;
                        }
                    }
                }
            }
            f
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wp(x: f32, z: f32, kind: &'static str) -> Waypoint {
        Waypoint { x, y: if kind == "indoor" { 5.0 } else { 0.0 }, z, kind, building: None, floor: None }
    }

    #[test]
    fn agents_walk_the_route_and_arrive() {
        let mut a = Agent::new(1, Profile::default(), Behaviour::GoTo { target: Target::Point([10.0, 0.0]) }, 0.0);
        assert_eq!(a.state, State::Planning);
        a.take_route(Route { waypoints: vec![wp(0.0, 0.0, "ground"), wp(10.0, 0.0, "ground")], length_m: 10.0, time_s: 7.0, legs: vec![], searched_nodes: 0, terrain_samples: 0 }, [0.0, 0.0]);
        let g = |p: P2| p[0] * 0.1;
        let mut pos = [0.0, 0.0, 0.0];
        let mut ev = None;
        for _ in 0..200 {
            let (np, yaw, e) = a.advance(0.05, pos, [0.0, 0.0], &g, 0.2);
            pos = np;
            if let Some(y) = yaw {
                assert!((y - 90.0).abs() < 1e-3, "faces east");
            }
            if e.is_some() {
                ev = e;
                break;
            }
        }
        assert!(matches!(ev, Some(Event::Arrived(1, _))));
        assert!((pos[0] - 10.0).abs() < 0.3 && (pos[1] - pos[0] * 0.1).abs() < 0.01, "{pos:?}");
        assert_eq!(a.state, State::Arrived);
    }

    #[test]
    fn patrols_loop_and_schedules_follow_the_clock() {
        let mut a = Agent::new(2, Profile::default(), Behaviour::Patrol { points: vec![Target::Point([0.0, 0.0]), Target::Point([5.0, 0.0])], looped: true, pause: 1.0 }, 0.0);
        assert_eq!(a.goal, Some(Target::Point([0.0, 0.0])));
        a.take_route(Route { waypoints: vec![wp(0.0, 0.0, "ground")], length_m: 0.0, time_s: 0.0, legs: vec![], searched_nodes: 0, terrain_samples: 0 }, [0.0, 0.0]);
        let (_, _, e) = a.advance(0.1, [0.0, 0.0, 0.0], [0.0, 0.0], &|_| 0.0, 0.2);
        assert!(matches!(e, Some(Event::Arrived(..))));
        assert_eq!(a.state, State::Waiting);
        a.think(0.5, 12.0);
        assert_eq!(a.state, State::Waiting);
        a.think(0.6, 12.0);
        assert_eq!(a.goal, Some(Target::Point([5.0, 0.0])));

        let mut s = Agent::new(3, Profile::default(), Behaviour::Schedule { entries: vec![(8.0, Target::Name("market".into())), (18.0, Target::Name("tavern".into())), (22.0, Target::Name("home".into()))] }, 0.0);
        s.think(0.1, 9.5);
        assert_eq!(s.goal, Some(Target::Name("market".into())));
        s.think(0.1, 19.0);
        assert_eq!(s.goal, Some(Target::Name("tavern".into())));
        // after midnight, before 8: still the last entry of the day
        s.think(0.1, 3.0);
        assert_eq!(s.goal, Some(Target::Name("home".into())));
    }

    #[test]
    fn walkers_step_aside_before_they_meet() {
        // two people walking straight at each other, 6 m apart: both are pushed sideways now, opposite ways
        let f = avoidance(&[([0.0, 0.0], [1.3, 0.0], 0.3), ([6.0, 0.0], [-1.3, 0.0], 0.3)], &[], 3.0);
        assert!(f[0][1].abs() > 0.05 && f[1][1].abs() > 0.05, "{f:?}");
        assert!(f[0][1].signum() != f[1][1].signum(), "they pass on different sides: {f:?}");
        // walking side by side in the same direction: nothing to avoid
        let g = avoidance(&[([0.0, 0.0], [1.3, 0.0], 0.3), ([0.0, 2.0], [1.3, 0.0], 0.3)], &[], 3.0);
        assert_eq!(g[0], [0.0, 0.0]);
        // crossing paths far apart in time: nothing either
        let h = avoidance(&[([0.0, 0.0], [1.0, 0.0], 0.3), ([0.0, 30.0], [0.0, -1.0], 0.3)], &[], 3.0);
        assert_eq!(h[0], [0.0, 0.0]);
    }

    #[test]
    fn people_get_out_of_the_way_of_cars() {
        // a car coming down the road at 12 m/s, 20 m away, with a person standing in its path
        let f = avoidance(&[([20.0, 0.3], [0.0, 0.0], 0.3)], &[([0.0, 0.0], [12.0, 0.0], 1.2)], 3.0);
        assert!(f[0][1] > 0.5, "steps off the road, to the side they are already on: {f:?}");
        // a parked car is just something to keep clear of when close
        let g = avoidance(&[([20.0, 0.3], [0.0, 0.0], 0.3)], &[([0.0, 0.0], [0.0, 0.0], 1.2)], 3.0);
        assert_eq!(g[0], [0.0, 0.0]);
    }

    #[test]
    fn separation_pushes_apart() {
        let f = separation(&[([0.0, 0.0], 0.35), ([0.3, 0.0], 0.35), ([50.0, 0.0], 0.35)]);
        assert!(f[0][0] < 0.0 && f[1][0] > 0.0);
        assert_eq!(f[2], [0.0, 0.0]);
    }

    #[test]
    fn behaviours_parse_from_json() {
        let b: Behaviour = serde_json::from_value(serde_json::json!({"type": "schedule", "entries": [[8, "market"], [20, [10, 5]]]})).unwrap();
        assert_eq!(b, Behaviour::Schedule { entries: vec![(8.0, Target::Name("market".into())), (20.0, Target::Point([10.0, 5.0]))] });
        let b: Behaviour = serde_json::from_value(serde_json::json!({"type": "follow", "target": "player", "distance": 3})).unwrap();
        assert!(matches!(b, Behaviour::Follow { .. }));
    }
}
