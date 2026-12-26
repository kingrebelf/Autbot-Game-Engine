//! In and out of parking spaces the way a car can move: nose first along the kerb where the space behind is free,
//! backwards from beside the car ahead where it is not, and out again on full lock after making a little room. A bay in
//! a car park is entered nose first and left backwards. Nobody moves into anybody on the way.

use super::touch::Outline;
use super::*;

/// A car's way in or out of a space: where its middle is and where its nose points, every so often. Which way the
/// wheels turn follows from the two.
#[derive(Clone, Debug)]
pub struct Maneuver {
    pub poses: Vec<(Vec3, Vec2)>,
    pub s: f32,
    pub len: f32,
    /// it could not get in, and is on its way back to the lane
    pub back: bool,
}

/// Top speed in and out of spaces, m/s.
pub const SPEED: f32 = 2.2;
/// ... and along the lanes of a car park.
const LOT_SPEED: f32 = 4.0;
/// How far past a kerb space, along the lane, a car stands before it backs in, and comes back to the lane.
pub const PAST: f32 = 8.0;
/// How far one may reach into the outline of a neighbour in the next bay (outlines are boxes, cars are not), m.
const GRAZE: f32 = 0.12;

impl Maneuver {
    fn new(poses: Vec<(Vec3, Vec2)>) -> Maneuver {
        let len = poses.windows(2).map(|w| w[0].0.distance(w[1].0)).sum();
        Maneuver { poses, s: 0.0, len, back: false }
    }

    pub fn at(&self, s: f32) -> (Vec3, Vec2) {
        let mut left = s.max(0.0);
        for w in self.poses.windows(2) {
            let l = w[0].0.distance(w[1].0);
            if left <= l && l > 1e-5 {
                let t = left / l;
                return (w[0].0.lerp(w[1].0, t), w[0].1.lerp(w[1].1, t).normalize_or(w[0].1));
            }
            left -= l;
        }
        self.poses.last().copied().unwrap_or((Vec3::ZERO, Vec2::X))
    }

    /// Rolling backwards at `s`?
    pub fn backwards(&self, s: f32) -> bool {
        let (a, b) = (self.at(s - 0.1), self.at(s + 0.1));
        geom::xz(b.0 - a.0).dot(a.1) < 0.0
    }

    /// The same way the other way round.
    fn reversed(mut self) -> Maneuver {
        self.poses.reverse();
        self
    }

    /// Back the way it came.
    fn turn_round(&mut self) {
        self.poses.reverse();
        self.s = self.len - self.s;
        self.back = !self.back;
    }

    /// The speed for the place it is at: slow to start, to change direction and to stop.
    fn speed(&self) -> f32 {
        let mut to_turn = self.len - self.s;
        let now = self.backwards(self.s);
        for k in 1..8 {
            let d = k as f32 * 0.35;
            if self.s + d < self.len && self.backwards(self.s + d) != now {
                to_turn = to_turn.min(d);
                break;
            }
        }
        // (through a car park it rolls on, as long as the way is straight)
        let ahead = self.len - self.s;
        let top = if !now && ahead > 12.0 && self.at(self.s).1.dot(self.at(self.s + 5.0).1) > 0.95 { LOT_SPEED } else { SPEED };
        (2.0 * 1.2 * to_turn).sqrt().clamp(0.35, top)
    }
}

/// Out of a space along the kerb and into the lane beside it, to `to_s` along the lane: `back` metres back first, then
/// two arcs as tight as a car of that length turns. None when the lane has no room for it.
fn out_of_kerb(net: &RoadNetwork, space: &ParkingSpace, len: f32, back: f32, to_s: f32) -> Option<Maneuver> {
    let lane = net.lane(space.lane?)?;
    if to_s > lane.length - 1.0 {
        return None;
    }
    let (end, dir) = geom::at(&lane.points, to_s);
    let t = space.heading.normalize_or(dir);
    let (here, goal) = (geom::xz(space.pos), geom::xz(end));
    let (along, across) = ((goal - here).dot(t), (goal - here).perp_dot(t));
    let (side, d) = (across.signum(), across.abs());
    let n = t.perp() * -side;
    // the rear axle draws the arcs, the front follows
    let axle = len * 0.29;
    let r = (5.5f32.powi(2) - (2.0 * axle).powi(2)).sqrt().max(4.0) * (len / 4.5).max(1.0);
    let most = 42f32.to_radians();
    let turn = (1.0 - d / (2.0 * r)).clamp(-1.0, 1.0).acos().min(most);
    let straight = ((d - 2.0 * r * (1.0 - turn.cos())) / turn.sin().max(0.05)).max(0.0);
    let reach = 2.0 * r * turn.sin() + straight * turn.cos() - back;
    if reach > along + 0.3 {
        return None;
    }
    let mut rear: Vec<(Vec2, f32)> = vec![(Vec2::new(-axle, 0.0), 0.0)];
    if back > 0.0 {
        rear.push((Vec2::new(-axle - back, 0.0), 0.0));
    }
    let arc = |rear: &mut Vec<(Vec2, f32)>, to: f32| {
        let (p, a0) = *rear.last().unwrap();
        let steps = 8;
        for k in 1..=steps {
            let a = a0 + (to - a0) * k as f32 / steps as f32;
            let sg = (to - a0).signum();
            rear.push((p + Vec2::new(a.sin() - a0.sin(), a0.cos() - a.cos()) * r * sg, a));
        }
    };
    arc(&mut rear, turn);
    if straight > 0.01 {
        let (p, a) = *rear.last().unwrap();
        rear.push((p + Vec2::new(a.cos(), a.sin()) * straight, a));
    }
    arc(&mut rear, 0.0);
    let (p, _) = *rear.last().unwrap();
    if along - axle > p.x + 0.05 {
        rear.push((Vec2::new(along - axle, p.y), 0.0));
    }
    // (a lane that bends, or was not quite beside: what is left over is spread along the way)
    let total = rear.len() - 1;
    let world = |q: Vec2| here + t * q.x + n * q.y;
    let mids: Vec<(Vec2, Vec2)> = rear.iter().map(|(p, a)| (world(*p + Vec2::new(a.cos(), a.sin()) * axle), t * a.cos() + n * a.sin())).collect();
    let miss = goal - mids[total].0;
    let first = if back > 0.0 { 1 } else { 0 };
    let poses = mids.iter().enumerate().map(|(k, (p, h))| {
        let f = (k as f32 - first as f32).max(0.0) / (total - first).max(1) as f32;
        let q = *p + miss * f;
        let h = (*h + (dir - t) * f).normalize_or(t);
        (Vec3::new(q.x, space.pos.y + (end.y - space.pos.y) * f, q.y), h)
    });
    Some(Maneuver::new(poses.collect()))
}

/// Nose first from where a car is to its space.
fn nose_in(from: (Vec3, Vec2), space: &ParkingSpace) -> Maneuver {
    let pts = if space.id.lot && space.entry.len() > 2 {
        // (the first piece from where the car really stands)
        let mut p = space.entry.clone();
        p[0] = from.0;
        p
    } else {
        geom::bezier(from.0, from.1, space.pos, space.heading, 12)
    };
    let len = geom::length(&pts);
    let n = (len / 0.6).ceil().max(2.0) as usize;
    let mut poses: Vec<(Vec3, Vec2)> = (0..=n)
        .map(|k| {
            let s = len * k as f32 / n as f32;
            // (the nose turns smoothly over the corners of the line)
            let (a, b) = (geom::at(&pts, s - 0.8), geom::at(&pts, s + 0.8));
            (geom::at(&pts, s).0, (a.1 + b.1).normalize_or(b.1))
        })
        .collect();
    poses[0].1 = from.1;
    poses[n] = (space.pos, space.heading);
    Maneuver::new(poses)
}

/// The bay behind a space along the kerb, when somebody has it.
fn taken_behind(net: &RoadNetwork, sp: SpaceId) -> bool {
    let (Some(a), Some(i)) = (net.space(sp), sp.idx.checked_sub(1)) else { return false };
    let before = SpaceId { idx: i, ..sp };
    // (bays are numbered along the road: on the other side of it the one behind has the higher number)
    let after = SpaceId { idx: sp.idx + 1, ..sp };
    [before, after].into_iter().any(|o| net.space(o).is_some_and(|b| b.lane == a.lane && geom::xz(b.pos - a.pos).dot(a.heading) < 0.0 && geom::xz(b.pos).distance(geom::xz(a.pos)) < BESIDE) && net.occupancy.contains_key(&o))
}
/// Bays nearer than this are next to each other, m.
const BESIDE: f32 = 10.0;

/// Where along its lane a car stops to go into a space: before it to drive in, past it to back in.
pub fn stop_for(net: &RoadNetwork, sp: SpaceId) -> Option<f32> {
    let space = net.space(sp)?;
    // (not with the tail in the junction behind)
    if space.id.lot || space.lane_s > 4.0 && !taken_behind(net, sp) {
        return Some(space.lane_s);
    }
    let lane = net.lane(space.lane?)?;
    let s = geom::project(&lane.points, geom::xz(space.pos)).1 + PAST + 1.5;
    (s < lane.length - 4.0).then_some(s)
}

/// Does a car that comes along the lane to `s` go on nose first into the space, without a stop?
pub fn rolls_in(net: &RoadNetwork, sp: SpaceId, s: f32) -> bool {
    net.space(sp).is_some_and(|x| s <= x.lane_s + 0.1)
}

/// Does the way run clear of the cars that stand about it?
fn clear_of_parked(sim: &TrafficSim, me: CarId, m: &Maneuver, half: Vec2) -> bool {
    let (a, b) = (geom::xz(m.poses[0].0), geom::xz(m.poses[m.poses.len() - 1].0));
    let near: Vec<Outline> = sim
        .cars
        .iter()
        .filter(|c| c.id != me && !c.remove && matches!(c.state, CarState::Parked { .. } | CarState::Parking | CarState::Crashed { .. }))
        .filter(|c| c.pos.is_some_and(|p| p.distance(a).min(p.distance(b)) < m.len + 8.0))
        .filter_map(Outline::of)
        .collect();
    let n = (m.len / 0.4).ceil() as usize;
    (0..=n).all(|k| {
        let (p, h) = m.at(m.len * k as f32 / n as f32);
        let o = Outline { pos: geom::xz(p), dir: h, half };
        near.iter().all(|x| o.depth(x).is_none_or(|d| d < GRAZE))
    })
}

/// The way into its space for a car that has stopped for it, if there is one now.
pub fn way_in(sim: &TrafficSim, net: &RoadNetwork, i: usize, sp: SpaceId) -> Option<Maneuver> {
    let c = &sim.cars[i];
    let space = net.space(sp)?;
    let from = sim.pose_at(net, c, 0.0)?;
    let half = Vec2::new(c.len, c.width) * 0.5;
    let past = !space.id.lot && geom::xz(from.0 - space.pos).dot(space.heading) > 0.0;
    if !past {
        let m = nose_in(from, space);
        return clear_of_parked(sim, c.id, &m, half).then_some(m);
    }
    // nobody close behind, who would have to back up as well
    let on_lane = geom::project(&net.lane(space.lane?)?.points, geom::xz(space.pos)).1;
    let behind = sim.occ.get(&c.seg).is_some_and(|v| v.iter().any(|o| o.idx != i && o.s < c.s && o.s + sim.cars[o.idx].len * 0.5 > on_lane - c.len * 0.5 - 1.0));
    if behind {
        return None;
    }
    [0.0, 0.4, 0.8, 1.2].into_iter().filter_map(|b| out_of_kerb(net, space, c.len, b, c.s)).map(|m| {
        let mut m = m.reversed();
        m.poses[0] = from;
        m
    }).find(|m| clear_of_parked(sim, c.id, m, half))
}

/// The way out of its space for a parked car, and where on the lane it ends.
pub fn way_out(sim: &TrafficSim, net: &RoadNetwork, i: usize, space: &ParkingSpace) -> Option<(Maneuver, f32)> {
    let c = &sim.cars[i];
    let half = Vec2::new(c.len, c.width) * 0.5;
    let lane = net.lane(space.lane?)?;
    if space.id.lot {
        let (p, d) = geom::at(&lane.points, space.lane_s);
        let m = nose_in((p, d), space).reversed();
        return clear_of_parked(sim, c.id, &m, half).then_some((m, space.lane_s));
    }
    let s = geom::project(&lane.points, geom::xz(space.pos)).1;
    for past in [PAST, PAST + 2.0, PAST - 1.5] {
        for back in [0.0, 0.4, 0.8, 1.2] {
            if let Some(m) = out_of_kerb(net, space, c.len, back, s + past).filter(|m| clear_of_parked(sim, c.id, m, half)) {
                return Some((m, s + past));
            }
        }
    }
    None
}

/// May a car come out into lane `l` between `s0` and `s1`: nobody there, and whoever comes can brake for it without
/// having to hurry.
pub fn may_pull_out(sim: &TrafficSim, net: &RoadNetwork, l: LaneId, s0: f32, s1: f32, me: CarId) -> bool {
    let stops = |c: &Car, gap: f32| c.id == me || gap > 3.0 + c.v * 1.2 + c.v * c.v / 5.0;
    let on = |seg: Seg, end: f32| {
        sim.occ.get(&seg).is_none_or(|v| {
            v.iter().all(|o| {
                let c = &sim.cars[o.idx];
                o.s - c.len * 0.5 > end + 1.0 || stops(c, s0 + end - s1 - o.s - c.len * 0.5)
            })
        })
    };
    let Some(lane) = net.lane(l) else { return false };
    on(Seg::Lane(l), s1)
        && (s0 > 60.0
            || lane.predecessors.iter().all(|k| {
                let len = net.connector(*k).map_or(0.0, |k| k.length);
                sim.occ.get(&Seg::Conn(*k)).is_none_or(|v| v.iter().all(|o| stops(&sim.cars[o.idx], s0 + len - o.s - sim.cars[o.idx].len * 0.5)))
            }))
}

/// Would the next metre of its way take car `i` into somebody? Who already touches it does not count: it is on its way
/// from there.
fn somebody_there(sim: &TrafficSim, i: usize, m: &Maneuver) -> bool {
    let c = &sim.cars[i];
    let half = Vec2::new(c.len, c.width) * 0.5;
    let shape = |s: f32| {
        let (p, h) = m.at(s);
        Outline { pos: geom::xz(p), dir: h, half }
    };
    let now = shape(m.s);
    let steps = [shape((m.s + 0.5).min(m.len)), shape((m.s + 1.1).min(m.len))];
    let hits = |x: &Outline, slack: f32| {
        let d0 = now.depth(x).unwrap_or(0.0);
        steps.iter().any(|o| o.depth(x).is_some_and(|d| d > slack && d > d0 + 0.02))
    };
    sim.cars.iter().any(|o| o.id != c.id && !o.remove && o.pos.is_some_and(|p| p.distance(now.pos) < 12.0) && Outline::of(o).is_some_and(|x| hits(&x, GRAZE)))
        || sim.obstacles.iter().filter(|o| o.pos.distance(now.pos) < 12.0).any(|o| hits(&Outline { pos: o.pos, dir: o.heading.normalize_or(Vec2::X), half: Vec2::new(o.half_len, o.half_width) + 0.25 }, 0.0))
}

/// Move car `i` along its way in or out. True when it is there.
pub fn roll(sim: &mut TrafficSim, i: usize, dt: f32) -> bool {
    let Some(mut m) = sim.cars[i].maneuver.take() else { return true };
    let wait = somebody_there(sim, i, &m);
    let c = &mut sim.cars[i];
    let v = if wait { 0.0 } else { m.speed().clamp(c.v - 2.5 * dt, c.v + 1.5 * dt) };
    c.wait = if wait { c.wait + dt } else { 0.0 };
    c.why = if wait { "waiting for room to park" } else { "" };
    c.v = v;
    c.brake = v < 0.1;
    m.s = (m.s + v * dt).min(m.len);
    let there = m.s >= m.len - 1e-3 && !m.back;
    c.maneuver = Some(m);
    there
}

/// How long a driver waits for somebody in the way of parking before driving on, s.
const PATIENCE: f32 = 8.0;

/// A car on its way out of its space and somebody beside it wait for each other: it goes back in and tries again later.
/// True when it stands in its space again.
pub fn stays(sim: &mut TrafficSim, i: usize) -> bool {
    let t = sim.t;
    let c = &mut sim.cars[i];
    let Some(m) = c.maneuver.as_mut() else { return false };
    if m.back {
        if m.s < m.len - 0.02 {
            if c.wait > PATIENCE {
                m.turn_round();
                c.wait = 0.0;
            }
            return false;
        }
        c.maneuver = None;
        c.v = 0.0;
        c.wait = 0.0;
        c.state = CarState::Parked { until: t + 5.0 + (c.id % 7) as f64 };
        c.path_rev += 1;
        return true;
    }
    if c.wait > PATIENCE * 0.5 {
        m.turn_round();
        c.wait = 0.0;
    }
    false
}

/// Somebody has closed up on a car that wants to park, and both wait for each other: still in its lane it drives on.
pub fn gives_up(sim: &mut TrafficSim, net: &RoadNetwork, i: usize) -> bool {
    let c = &sim.cars[i];
    let back = c.maneuver.as_ref().is_some_and(|m| m.back && m.s >= m.len - 0.05);
    if c.wait < PATIENCE && !back {
        return false;
    }
    let (Seg::Lane(l), Some(p)) = (c.seg, c.pos) else { return false };
    let Some(lane) = net.lane(l) else { return false };
    let (off, s, q) = geom::project(&lane.points, p);
    let (_, dir) = geom::at(&lane.points, s);
    if off > 1.0 || dir.dot(c.heading) < 0.97 {
        // half way in: back the way it came, there was room where it was; and in again when that has been taken
        let c = &mut sim.cars[i];
        if let Some(m) = c.maneuver.as_mut().filter(|m| c.wait > if m.back { PATIENCE * 0.5 } else { PATIENCE * 1.5 }) {
            m.turn_round();
            c.wait = 0.0;
        }
        return false;
    }
    let lat = (p - geom::xz(q)).dot(geom::right(dir));
    let c = &mut sim.cars[i];
    c.maneuver = None;
    c.state = CarState::Driving;
    (c.s, c.lat, c.lat_target, c.vlat, c.v) = (s, lat, 0.0, 0.0, 0.0);
    c.finished = true;
    c.path_rev += 1;
    true
}

/// How a car on its way in or out of a space stands in its lane: where along it, and how far to the side its nearest
/// edge leaves it. A car that will back in holds the whole stretch it needs.
pub fn in_lane(net: &RoadNetwork, c: &Car) -> Option<(LaneId, f32, f32)> {
    let m = c.maneuver.as_ref()?;
    let Seg::Lane(l) = c.seg else { return None };
    let lane = net.lane(l)?;
    let (_, s, q) = geom::project(&lane.points, c.pos?);
    let (_, dir) = geom::at(&lane.points, s);
    let lat = (c.pos? - geom::xz(q)).dot(geom::right(dir));
    // (turned, it is wider)
    let wide = c.len * 0.5 * c.heading.perp_dot(dir).abs() + c.width * 0.5 * c.heading.dot(dir).abs();
    // (one that comes out from the kerb has the lane from the start: whoever is behind would be beside it before it is out)
    let comes_out = c.state == CarState::Leaving && !m.back && c.space.is_some_and(|sp| !sp.lot) && c.wait < 2.0;
    let lat = if comes_out { 0.0 } else { lat.signum() * (lat.abs() - (wide - c.width * 0.5)).max(0.0) };
    let s = if c.state == CarState::Parking && !m.back && c.space.is_some_and(|sp| !sp.lot) && m.poses.first().zip(m.poses.last()).is_some_and(|(a, b)| geom::xz(a.0 - b.0).dot(dir) > 1.0) {
        geom::project(&lane.points, geom::xz(m.poses.last()?.0)).1.min(s)
    } else {
        s
    };
    Some((l, s, lat))
}
