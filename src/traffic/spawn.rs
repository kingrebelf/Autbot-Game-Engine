//! Populating the network: how many cars the density profiles ask for, the first fill, spawning and recycling
//! to keep the density, trips (random destinations or parking space to parking space), parked cars leaving,
//! and emergency vehicles.

use super::driver;
use super::*;

/// Paints of a street and how many cars in a hundred wear them (linear RGB, deep enough to stay themselves in the
/// sun): four in five are white, black, grey or silver. (Shares: what was sold in the United States in 2025, after
/// iSeeCars, with a little more silver for the older cars among them.)
const PAINTS: [([f32; 3], f32); 13] = [
    ([0.62, 0.62, 0.604], 25.5),
    ([0.012, 0.012, 0.014], 22.5),
    ([0.10, 0.10, 0.11], 12.0),
    ([0.035, 0.037, 0.042], 10.0),
    ([0.38, 0.39, 0.41], 10.0),
    ([0.012, 0.035, 0.13], 5.0),
    ([0.03, 0.09, 0.24], 3.0),
    ([0.055, 0.085, 0.12], 1.5),
    ([0.20, 0.008, 0.008], 5.0),
    ([0.07, 0.006, 0.010], 2.0),
    ([0.012, 0.045, 0.025], 2.0),
    ([0.20, 0.17, 0.12], 1.0),
    ([0.08, 0.05, 0.03], 0.5),
];

/// What cars were painted in the 1950s and 60s: black, grey, creams and soft greens and blues.
const OLD_PAINTS: [([f32; 3], f32); 11] = [
    ([0.008, 0.008, 0.009], 20.0),
    ([0.62, 0.57, 0.44], 14.0),
    ([0.24, 0.25, 0.25], 13.0),
    ([0.70, 0.69, 0.64], 12.0),
    ([0.17, 0.27, 0.36], 10.0),
    ([0.27, 0.37, 0.29], 8.0),
    ([0.012, 0.045, 0.03], 7.0),
    ([0.014, 0.03, 0.085], 6.0),
    ([0.13, 0.008, 0.012], 5.0),
    ([0.36, 0.022, 0.014], 3.0),
    ([0.33, 0.24, 0.15], 2.0),
];
/// And about 1930: mostly black, else dark blue, green, maroon, grey and sand.
const PREWAR_PAINTS: [([f32; 3], f32); 7] = [
    ([0.007, 0.007, 0.008], 45.0),
    ([0.012, 0.026, 0.07], 13.0),
    ([0.016, 0.05, 0.03], 13.0),
    ([0.085, 0.010, 0.012], 10.0),
    ([0.13, 0.14, 0.14], 8.0),
    ([0.30, 0.23, 0.13], 6.0),
    ([0.10, 0.06, 0.035], 5.0),
];
/// Shops had their vans in colours one knew them by.
const DELIVERY_PAINTS: [([f32; 3], f32); 6] = [
    ([0.016, 0.055, 0.030], 24.0),
    ([0.11, 0.011, 0.012], 20.0),
    ([0.014, 0.032, 0.095], 18.0),
    ([0.007, 0.007, 0.008], 16.0),
    ([0.50, 0.42, 0.27], 12.0),
    ([0.12, 0.065, 0.030], 10.0),
];
/// Before the first year a street has only cars of the time before, from the second on none of them: saloons of about
/// 1930 give way to those of the 50s and 60s, and those to today's.
const PREWAR: (i32, i32) = (1938, 1956);
const OLD_CARS: (i32, i32) = (1972, 1990);

/// Give a new car the body of its street's time.
fn of_its_time(sim: &TrafficSim, net: &RoadNetwork, l: LaneId, c: &mut Car) {
    let Some(year) = net.road(RoadId(l.road)).filter(|r| r.motoring() > 0.0).and_then(|r| r.year) else { return };
    // (drawn from the car's number, so that everything else about the traffic stays as it was)
    let r = |k: u32| (c.id.wrapping_mul(0x9E37_79B1).wrapping_add(k.wrapping_mul(0x85EB_CA6B)) >> 8) as f32 / (1 << 24) as f32;
    let left = |(a, b): (i32, i32)| (b - year) as f32 / (b - a) as f32;
    let (paint, x) = (r(1), r(2));
    if x < left(OLD_CARS) && !sim.cfg.any_year {
        c.body = match (x < left(PREWAR), c.body) {
            (true, BodyKind::Van) => BodyKind::Delivery,
            (true, _) => BodyKind::Vintage,
            _ => BodyKind::Classic,
        };
        (c.len, c.width) = c.body.size();
        c.paint = paint_for(c.body, paint);
    }
}

/// A paint for `x` in 0..1. Vans are what firms buy: most of them white.
pub(super) fn paint_for(kind: BodyKind, x: f32) -> [f32; 3] {
    let list: &[([f32; 3], f32)] = match kind {
        BodyKind::Classic => &OLD_PAINTS,
        BodyKind::Vintage => &PREWAR_PAINTS,
        BodyKind::Delivery => &DELIVERY_PAINTS,
        _ => &PAINTS,
    };
    let x = match kind {
        BodyKind::Van if x < 0.6 => return PAINTS[0].0,
        BodyKind::Van => (x - 0.6) / 0.4,
        _ => x,
    };
    let mut left = x * list.iter().map(|p| p.1).sum::<f32>();
    for &(c, share) in list {
        left -= share;
        if left < 0.0 {
            return c;
        }
    }
    list[0].0
}

/// What drives through a western town, for `x` in 0..1.
fn kind_for(x: f32) -> BodyKind {
    match (x * 100.0) as u32 {
        0..=21 => BodyKind::Sedan,
        22..=47 => BodyKind::Hatch,
        48..=58 => BodyKind::Estate,
        59..=79 => BodyKind::Suv,
        80..=87 => BodyKind::Pickup,
        _ => BodyKind::Van,
    }
}

/// Body and paint of a car in bay `idx` of an indoor car park, as `looks_of_space`, but of the time.
pub(crate) fn looks_in_garage(owner: u32, idx: u32, year: i32) -> (&'static str, [f32; 3]) {
    let (mut kind, paint) = looks_of_space(SpaceId { owner, idx: idx as u16, lot: true });
    let r = |k: u32| (owner.wrapping_mul(31).wrapping_add(idx).wrapping_mul(0x9E37_79B1).wrapping_add(k.wrapping_mul(0x85EB_CA6B)) >> 8) as f32 / (1 << 24) as f32;
    let left = |(a, b): (i32, i32)| (b - year) as f32 / (b - a) as f32;
    if year == 0 || r(2) >= left(OLD_CARS) {
        return (kind.name(), paint);
    }
    kind = match (r(2) < left(PREWAR), kind) {
        (true, BodyKind::Van) => BodyKind::Delivery,
        (true, _) => BodyKind::Vintage,
        _ => BodyKind::Classic,
    };
    (kind.name(), paint_for(kind, r(1)))
}

/// Body and paint of the car in a space. Steps of the golden ratio and of the root of two go through the lists as
/// evenly as chance does, but never take the same entry twice running: neighbours in a row differ, however many are white.
pub(super) fn looks_of_space(sp: SpaceId) -> (BodyKind, [f32; 3]) {
    const GOLDEN: f64 = 0.618_033_988_75;
    let start = |k: u32| (sp.owner.wrapping_add(k).wrapping_mul(0x9E37_79B1) >> 8) as f64 / (1 << 24) as f64;
    let kind = kind_for((start(1) + sp.idx as f64 * GOLDEN).fract() as f32);
    // (steps of another size, so that colour and body do not go together)
    (kind, paint_for(kind, (start(7) + sp.idx as f64 * std::f64::consts::SQRT_2).fract() as f32))
}

/// A new car at a place, without a trip yet.
pub fn new_car(sim: &mut TrafficSim, seg: Seg, s: f32, personality: Option<Personality>) -> Car {
    let id = sim.next_id;
    sim.next_id += 1;
    let r = [sim.rand(), sim.rand(), sim.rand()];
    let pers = personality.unwrap_or_else(|| {
        let x = sim.rand();
        sim.cfg.mix.pick(x)
    });
    let kind = kind_for(sim.rand());
    let (len, width) = kind.size();
    let p = pers.params(r);
    let paint = paint_for(kind, sim.rand());
    let signals = sim.rand() < p.indicator_use;
    let runs_red = sim.rand() > p.red_compliance;
    Car {
        id,
        body: kind,
        len,
        width,
        paint,
        personality: pers,
        p,
        emergency: false,
        bus: None,
        signals,
        runs_red,
        seg,
        s,
        v: 0.0,
        a: 0.0,
        v0: 10.0,
        lat: 0.0,
        vlat: 0.0,
        lat_target: 0.0,
        plan: VecDeque::new(),
        conn: None,
        committed: None,
        prev_conn: None,
        dest: match seg {
            Seg::Lane(l) => Dest::Lane { lane: l, s },
            Seg::Conn(_) => Dest::Lane { lane: LaneId { road: 0, lane: 0 }, s: 0.0 },
        },
        state: CarState::Driving,
        stopped_at: None,
        wait: 0.0,
        stuck: 0.0,
        detour_at: 0.0,
        yield_to: None,
        overtake: None,
        lc_cooldown: 2.0,
        lane_wait: 0.0,
        maneuver: None,
        space: None,
        pos: None,
        heading: Vec2::X,
        y: 0.0,
        indicator: 0,
        brake: false,
        hazards: false,
        leader: None,
        gap: f32::INFINITY,
        why: "",
        hold_at: None,
        violations: vec![],
        speeding_t: 0.0,
        speeding_flagged: false,
        external: false,
        fleet: None,
        level: "abstract",
        coarse: false,
        acc_dt: 0.0,
        trip_start: sim.t,
        last_detector: f64::NEG_INFINITY,
        path_rev: 0,
        finished: false,
        remove: false,
        trace: "spawned",
    }
}

/// Plan roads from a route: the roads it enters after the start road, in order.
pub fn plan_of(net: &RoadNetwork, route: &crate::roadnet::route::Route) -> VecDeque<RoadId> {
    let mut out = VecDeque::new();
    // a new entry whenever the road or its direction changes (a U-turn stays on the same road)
    let key = |l: &LaneId| (l.road, net.lane(*l).map(|x| x.dir == Dir::Forward));
    let mut last = route.lanes.first().map(key);
    for l in route.lanes.iter().skip(1) {
        let k = key(l);
        if Some(k) != last {
            out.push_back(RoadId(l.road));
            last = Some(k);
        }
    }
    out
}

fn pick_lane(sim: &mut TrafficSim) -> Option<(LaneId, f32)> {
    let total = sim.index.lane_weight_total;
    if sim.index.lanes.is_empty() || total <= 0.0 {
        return None;
    }
    let mut x = sim.rand() * total;
    for (l, w) in &sim.index.lanes {
        if x < *w {
            return Some((*l, *w));
        }
        x -= w;
    }
    sim.index.lanes.last().copied()
}

/// Give car `i` (on a lane) a new trip. False when no destination could be reached.
pub fn new_trip(sim: &mut TrafficSim, net: &mut RoadNetwork, i: usize) -> bool {
    let Seg::Lane(from) = sim.cars[i].seg else { return false };
    let s0 = sim.cars[i].s;
    let origin = net.lane_point(from, s0).map(|p| geom::xz(p.0)).unwrap_or_default();
    let emergency = sim.cars[i].emergency;
    if sim.windowed() && !emergency && wander(sim, net, i, from, s0) {
        return true;
    }
    let opt = RouteOptions { emergency, depart: sim.t, motor: !sim.cfg.any_year, ..Default::default() };
    let id = sim.cars[i].id;
    for attempt in 0..6 {
        let want_space = attempt < 3 && sim.rand() < sim.cfg.parking_trips && !sim.index.spaces.is_empty();
        let (dest, space) = if want_space {
            let k = (sim.rand() * sim.index.spaces.len() as f32) as usize % sim.index.spaces.len();
            let sp = sim.index.spaces[k];
            if net.occupancy.contains_key(&sp) {
                continue;
            }
            let Some(space) = net.space(sp) else { continue };
            let Some(lane) = space.lane else { continue };
            if geom::xz(space.pos).distance(origin) < 80.0 {
                continue;
            }
            let Some(s) = super::bays::stop_for(net, sp) else { continue };
            (Dest::Space { space: sp, lane, s }, Some(sp))
        } else {
            let Some((l, len)) = pick_lane(sim) else { return false };
            let s = len * (0.2 + 0.6 * sim.rand());
            let p = net.lane_point(l, s).map(|p| geom::xz(p.0)).unwrap_or_default();
            if p.distance(origin) < 120.0 && attempt < 5 {
                continue;
            }
            (Dest::Lane { lane: l, s }, None)
        };
        let (dl, ds) = match dest {
            Dest::Lane { lane, s } | Dest::Space { lane, s, .. } => (lane, s),
        };
        let Ok(route) = net.route((from, s0), (dl, ds), &opt) else { continue };
        if let Some(sp) = space {
            if !net.occupy(sp, id as u64 | TRAFFIC_TAG) {
                continue;
            }
        }
        let plan = plan_of(net, &route);
        set_off(sim, net, i, from, dest, space, plan);
        return true;
    }
    false
}

/// Car `i` on lane `from` has a new way to go.
fn set_off(sim: &mut TrafficSim, net: &mut RoadNetwork, i: usize, from: LaneId, dest: Dest, space: Option<SpaceId>, plan: VecDeque<RoadId>) {
    let r = sim.rand();
    let c = &mut sim.cars[i];
    if let Some(old) = c.space.take() {
        if net.occupancy.get(&old) == Some(&(c.id as u64 | TRAFFIC_TAG)) && Some(old) != space {
            net.vacate(old);
        }
    }
    c.space = space;
    c.dest = dest;
    c.plan = plan;
    c.conn = c.plan.front().and_then(|r| driver::resolve(net, from, *r));
    c.finished = false;
    c.trip_start = sim.t;
    c.runs_red = r > c.p.red_compliance;
    c.path_rev += 1;
}

/// A trip through a big city without looking for the best way over the whole of it (5 ms a car there): the car goes on
/// from junction to junction the way traffic divides, more of it straight on and to the busy streets, for a kilometre
/// or two, or until it comes past a free parking space it takes.
fn wander(sim: &mut TrafficSim, net: &mut RoadNetwork, i: usize, from: LaneId, s0: f32) -> bool {
    let far = 700.0 + 1800.0 * sim.rand();
    let looks_for_space = sim.rand() < sim.cfg.parking_trips;
    let mut plan: VecDeque<RoadId> = VecDeque::new();
    let (mut at, mut s, mut gone) = (from, s0, 0.0f32);
    let mut last = net.lane(from).map(|l| (l.id.road, l.dir == Dir::Forward));
    let mut space = None;
    while gone < far && plan.len() < 40 {
        let Some(lane) = net.lane(at) else { return false };
        let mut ways: Vec<(f32, crate::roadnet::ConnectorId)> = vec![];
        for &k in &lane.successors {
            let Some(c) = net.connector(k).filter(|c| c.from_s >= s - 0.5 && c.movement != Movement::UTurn) else { continue };
            if net.lane_closed(c.to, sim.t, false) || sim.motoring(net, c.to) == 0.0 || net.junction_closed(JunctionId(k.junction), sim.t, false) || plan.iter().rev().take(8).any(|r| r.0 == c.to.road) {
                continue;
            }
            let Some(to) = net.lane(c.to).filter(|l| !l.successors.is_empty()) else { continue };
            // (an avenue takes in as many more as it has lanes, or it runs empty into the side streets)
            let lanes = net.road(RoadId(c.to.road)).map_or(1, |r| if to.dir == Dir::Forward { r.profile.lanes_fwd } else { r.profile.lanes_back }).max(1);
            let busy = net.density_on(RoadId(c.to.road), sim.hour).max(1.0) * lanes as f32 * to.length.clamp(20.0, 60.0).sqrt();
            ways.push((busy * if c.movement == Movement::Straight { 2.5 } else { 1.0 }, k));
        }
        let mut x = sim.rand() * ways.iter().map(|w| w.0).sum::<f32>();
        let Some(k) = ways.iter().find(|w| { x -= w.0; x <= 0.0 }).or(ways.last()).map(|w| w.1) else { break };
        let c = net.connector(k).unwrap();
        gone += (c.from_s - s).max(0.0) + c.length;
        (at, s) = (c.to, c.to_s);
        let key = net.lane(at).map(|l| (l.id.road, l.dir == Dir::Forward));
        if key != last {
            plan.push_back(RoadId(at.road));
            last = key;
        }
        if looks_for_space && gone > 250.0 {
            let free = |x: &&(SpaceId, f32)| x.1 > s + 5.0 && !net.occupancy.contains_key(&x.0);
            if let Some(x) = sim.index.spaces_on.get(&at).and_then(|v| v.iter().find(free)) {
                if let Some(s) = super::bays::stop_for(net, x.0) {
                    space = Some((x.0, s));
                    break;
                }
            }
        }
    }
    if plan.is_empty() {
        return false;
    }
    let dest = match space {
        Some((sp, s)) => {
            if !net.occupy(sp, sim.cars[i].id as u64 | TRAFFIC_TAG) {
                return false;
            }
            Dest::Space { space: sp, lane: at, s }
        }
        None => {
            let len = net.lane(at).map(|l| l.length).unwrap_or(s);
            Dest::Lane { lane: at, s: s + (len - s).max(0.0) * (0.3 + 0.5 * sim.rand()) }
        }
    };
    set_off(sim, net, i, from, dest, space.map(|x| x.0), plan);
    true
}

/// Cars per metre of lane that carry `q` vehicles an hour at speed `v`. Streets with junctions carry most at some 25
/// cars a kilometre and choke beyond that, so slow old streets do not get the traffic of a main road packed together.
fn crowd(q: f32, v: f32, most: f32) -> f32 {
    (q / (3600.0 * v.max(3.0))).min(most)
}
const MOST_PER_M: f32 = 0.022;
/// The same for the avenues of a big city, where the queues at the lights are long.
const AVENUE_PER_M: f32 = 0.03;

/// A street of a big city with more than one lane each way.
fn avenue(sim: &TrafficSim, l: &crate::roadnet::Lane) -> bool {
    sim.windowed() && (l.left.is_some() || l.right.is_some())
}

/// How fast cars get along a lane, red lights and all, m/s. An avenue has as many cars on it as pass it in an hour and
/// wait at its lights, not as many as would pass at the speed limit.
fn pace(sim: &TrafficSim, l: &crate::roadnet::Lane) -> f32 {
    // (only in a big city: a small town's few lights jam with that many. Streets of one lane each way have no room beside
    // the queue for whoever parks or turns)
    let red = if avenue(sim, l) && l.stop_line.as_ref().is_some_and(|s| s.control == crate::roadnet::Control::Signal) { RED_S } else { 0.0 };
    l.length / (l.length / l.speed_limit.max(3.0) + red).max(0.1)
}
/// What the lights cost a car on average, s.
const RED_S: f32 = 14.0;

/// Cars a lane asks for now (vehicles per hour per lane / speed = cars per metre).
pub(super) fn asked(sim: &TrafficSim, net: &RoadNetwork, l: LaneId) -> f32 {
    net.lane(l).map_or(0.0, |x| crowd(net.density_on(RoadId(l.road), sim.hour), pace(sim, x), if avenue(sim, x) { AVENUE_PER_M } else { MOST_PER_M }) * x.length) * sim.motoring(net, l) * sim.cfg.density
}

/// Cars the density profiles ask for in the area now.
pub fn target_count(sim: &TrafficSim, net: &RoadNetwork) -> f32 {
    sim.index.lanes.iter().map(|(l, _)| asked(sim, net, *l)).sum()
}

/// How many cars there are to be, `max_cars` at most. What that leaves out is left out away from the camera first
/// (`TrafficSim::share`).
fn wanted(sim: &mut TrafficSim, net: &RoadNetwork) -> f32 {
    let all = target_count(sim, net);
    let near: f32 = sim.index.near.iter().map(|l| asked(sim, net, *l)).sum();
    let most = sim.cfg.max_cars as f32;
    sim.share = if all <= most { 1.0 } else { ((most - near) / (all - near).max(1.0)).clamp(0.0, 1.0) };
    all.min(most)
}

/// Put a car on a lane at s with a trip. None when no trip could be found.
pub fn add_car(sim: &mut TrafficSim, net: &mut RoadNetwork, lane: LaneId, s: f32, v: f32, personality: Option<Personality>) -> Option<CarId> {
    let mut c = new_car(sim, Seg::Lane(lane), s, personality);
    of_its_time(sim, net, lane, &mut c);
    c.v = v;
    let id = c.id;
    sim.cars.push(c);
    let i = sim.cars.len() - 1;
    if !new_trip(sim, net, i) {
        sim.cars.pop();
        return None;
    }
    // seen at once by the next spawns' checks
    sim.occ.entry(Seg::Lane(lane)).or_default().push(Occ { s, idx: i, lat: 0.0, reverse: false });
    sim.stats.spawned += 1;
    Some(id)
}

/// How likely a space has a car in it at the start. In a big city hardly a kerb is free.
fn parked_share(sim: &TrafficSim, net: &RoadNetwork, sp: SpaceId) -> f32 {
    let share = if sim.windowed() { (sim.cfg.parked_share * 2.7).min(0.92) } else { sim.cfg.parked_share };
    share * net.space(sp).and_then(|s| s.lane).map_or(0.0, |l| sim.motoring(net, l))
}

/// A parked car in a space.
pub fn add_parked(sim: &mut TrafficSim, net: &mut RoadNetwork, sp: SpaceId) -> Option<CarId> {
    let space = net.space(sp)?.clone();
    let lane = space.lane?;
    if net.occupancy.contains_key(&sp) {
        return None;
    }
    let mut c = new_car(sim, Seg::Lane(lane), space.lane_s, None);
    (c.body, c.paint) = looks_of_space(sp);
    (c.len, c.width) = c.body.size();
    of_its_time(sim, net, lane, &mut c);
    let r = sim.rand() as f64;
    // (where the kerbs are full, they stay for up to an hour and a half, or as many would be on the road to and from them)
    c.state = CarState::Parked { until: sim.t + 30.0 + r * if sim.windowed() { 5400.0 } else { 1500.0 } };
    c.space = Some(sp);
    c.dest = Dest::Space { space: sp, lane, s: space.lane_s };
    c.pos = Some(geom::xz(space.pos));
    c.y = space.pos.y;
    c.heading = space.heading;
    let id = c.id;
    net.occupy(sp, id as u64 | TRAFFIC_TAG);
    sim.cars.push(c);
    sim.stats.spawned += 1;
    Some(id)
}

/// May a car join lane `l` at `s` now: nobody close ahead or coming from behind (on the lane or on a connector
/// that leads into it)?
pub fn merge_free(sim: &TrafficSim, net: &RoadNetwork, l: LaneId, s: f32, me: CarId) -> bool {
    let near = sim.occ.get(&Seg::Lane(l)).is_some_and(|v| v.iter().any(|o| sim.cars[o.idx].id != me && o.s > s - 25.0 && o.s < s + 8.0));
    if near {
        return false;
    }
    if s < 25.0 {
        if let Some(lane) = net.lane(l) {
            for p in &lane.predecessors {
                if sim.occ.get(&Seg::Conn(*p)).is_some_and(|v| !v.is_empty()) {
                    return false;
                }
            }
        }
    }
    true
}

/// Is a stretch of lane free of cars?
fn lane_free(sim: &TrafficSim, lane: LaneId, s0: f32, s1: f32) -> bool {
    sim.occ.get(&Seg::Lane(lane)).is_none_or(|v| v.iter().all(|o| o.s < s0 || o.s > s1))
}

/// Put `want` cars on a lane, spread along it. How many found a place.
fn fill_lane(sim: &mut TrafficSim, net: &mut RoadNetwork, l: LaneId, want: f32) -> usize {
    let Some((len, lim)) = net.lane(l).map(|x| (x.length, x.speed_limit)) else { return 0 };
    let mut n = want.max(0.0).floor() as usize;
    if sim.rand() < want.max(0.0).fract() {
        n += 1;
    }
    let room = (len - 6.0).max(0.0);
    let n = n.min((room / 12.0) as usize);
    let mut placed = 0usize;
    if n > 0 {
        let slot = room / n as f32;
        for k in 0..n {
            let s = 3.0 + slot * (k as f32 + 0.5) + (sim.rand() - 0.5) * (slot - 12.0).max(0.0);
            let v = lim * (0.4 + 0.3 * sim.rand());
            if !lane_free(sim, l, s - 12.0, s + 12.0) {
                continue;
            }
            if let Some(id) = add_car(sim, net, l, s, v, None) {
                placed += 1;
                if sim.windowed() {
                    // (those far away are worked out twice a second: not all of a street, or a city, in the same step)
                    let share = (id.wrapping_mul(0x9E37_79B9) >> 24) as f32 / 256.0;
                    sim.cars.last_mut().unwrap().acc_dt = share * sim.cfg.coarse_dt;
                }
            }
        }
    }
    placed
}

/// Lanes a step puts cars on when the window of traffic has moved on over a big city.
const FILL_LANES: usize = 24;

/// Put cars on the streets the window has just reached, a few lanes a step.
pub fn fill_new(sim: &mut TrafficSim, net: &mut RoadNetwork) {
    if sim.to_fill.is_empty() && sim.to_park.is_empty() || !sim.cfg.respawn {
        return;
    }
    let t0 = std::time::Instant::now();
    let most = sim.fill_ms;
    let late = move || t0.elapsed().as_secs_f32() * 1000.0 > most;
    for _ in 0..FILL_LANES {
        if late() {
            break;
        }
        let Some(l) = sim.to_fill.pop() else { break };
        if sim.cars.len() >= sim.cfg.max_cars * 2 {
            continue;
        }
        let there = sim.occ.get(&Seg::Lane(l)).map_or(0, |v| v.len());
        let want = asked(sim, net, l) * if sim.index.near.contains(&l) { 1.0 } else { sim.share } - there as f32;
        fill_lane(sim, net, l, want);
    }
    for _ in 0..FILL_LANES * 2 {
        if late() {
            break;
        }
        let Some(sp) = sim.to_park.pop() else { break };
        if sim.rand() < parked_share(sim, net, sp) && sim.cars.len() < sim.cfg.max_cars * 2 {
            add_parked(sim, net, sp);
        }
    }
}

/// The first population: cars spread over the lanes at the density asked for, and parked cars.
pub fn fill(sim: &mut TrafficSim, net: &mut RoadNetwork) {
    sim.ensure_index(net);
    sim.build_occ(net);
    let target = wanted(sim, net);
    let part = |sim: &TrafficSim, l: LaneId| if sim.index.near.contains(&l) { 1.0 } else { sim.share };
    let total: f32 = sim.index.lanes.iter().map(|(l, _)| asked(sim, net, *l) * part(sim, *l)).sum();
    let lanes = sim.index.lanes.clone();
    if total > 0.0 {
        // each lane gets its share, spread evenly along it (with jitter) at least 12 m apart; what a lane cannot
        // hold (a short lane, a failed placement) carries over to the next lanes, so the network starts with the
        // asked-for number of cars, not a fraction of it (random places dropped when too close lost over half)
        let mut carry = 0.0f32;
        for (l, _) in lanes {
            let w = asked(sim, net, l) * part(sim, l);
            let want = w / total * target + carry;
            let placed = fill_lane(sim, net, l, want);
            carry = (want - placed as f32).clamp(-1.0, 8.0);
        }
    }
    // parked cars
    let spaces = sim.index.spaces.clone();
    let max_parked = sim.cfg.max_cars;
    let mut parked = 0;
    for sp in spaces {
        if parked >= max_parked {
            break;
        }
        if sim.rand() < parked_share(sim, net, sp) {
            if add_parked(sim, net, sp).is_some() {
                parked += 1;
            }
        }
    }
}

/// A clock that moves by more than this in a second has been set, h.
const SET_H: f32 = 0.3;

/// Once a second: spawn to keep the density, remove cars that wandered off.
pub fn maintain(sim: &mut TrafficSim, net: &mut RoadNetwork) {
    // (fewer drive into a town that is jammed)
    let (all, held) = sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving)).fold((0, 0), |(a, h), c| (a + 1, h + (c.stuck > 20.0) as u32));
    let jam = held as f32 / all.max(1) as f32;
    let target = wanted(sim, net) * (1.0 - (jam - 0.1) * 2.0).clamp(0.3, 1.0);
    // the clock was set to another time of day: that hour's cars are on the streets at once, near the camera too
    let set = sim.kept_hour.is_some_and(|h| (h - sim.hour + 12.0).rem_euclid(24.0) - 12.0 < -SET_H || (h - sim.hour + 12.0).rem_euclid(24.0) - 12.0 > SET_H);
    sim.kept_hour = Some(sim.hour);
    if set && sim.windowed() {
        sim.to_fill = sim.index.lanes.iter().map(|x| x.0).collect();
    }
    sim.stats.target = target;
    if let Some((c, r)) = sim.cfg.area {
        let c = Vec2::from(c);
        for car in sim.cars.iter_mut() {
            if car.pos.is_some_and(|p| p.distance(c) > r * 1.5 + 200.0) && car.fleet.is_none() {
                car.remove = true;
            }
        }
    }
    if !sim.cfg.respawn {
        return;
    }
    if let Some(f) = sim.focus.filter(|_| sim.windowed()) {
        // the evening comes, or the clock was moved: fewer cars, first those nobody sees go
        let on: Vec<usize> = (0..sim.cars.len()).filter(|&i| matches!(sim.cars[i].state, CarState::Driving) && sim.cars[i].bus.is_none() && !sim.cars[i].emergency).collect();
        let over = (on.len() as f32 - target * 1.1).max(0.0) as usize;
        for i in on.into_iter().filter(|&i| sim.cars[i].fleet.is_none() && sim.cars[i].pos.is_some_and(|p| p.distance(f) > 500.0)).take(over.min(60)).collect::<Vec<_>>() {
            sim.cars[i].remove = true;
        }
    }
    let driving = sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving) && !c.emergency && c.bus.is_none()).count();
    let total = sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving | CarState::Crashed { .. })).count();
    // (out of sight as far as there is room: at the edge of the window in a big city)
    let clear = if sim.windowed() { sim.cfg.window * 0.5 } else { 160.0 };
    if (driving as f32) < target && total < sim.cfg.max_cars {
        let k = (((target - driving as f32) * 0.1).ceil() as usize).clamp(1, if sim.windowed() { 40 } else { 8 });
        for _ in 0..k {
            // a parked car leaves, or a car comes onto the network
            if sim.rand() < 0.35 {
                let t = sim.t;
                if let Some(c) = sim.cars.iter_mut().find(|c| matches!(c.state, CarState::Parked { until } if until > t + 60.0)) {
                    c.state = CarState::Parked { until: t };
                    continue;
                }
            }
            for _ in 0..5 {
                let Some((l, len)) = pick_lane(sim) else { break };
                // (in a big city by how busy the street is, not only by its length)
                if sim.windowed() && sim.rand() * AVENUE_PER_M * len * sim.cfg.density.max(0.01) > asked(sim, net, l) {
                    continue;
                }
                let s = 3.0 + sim.rand() * (len - 6.0).max(0.0);
                if !lane_free(sim, l, s - 20.0, s + 20.0) || !merge_free(sim, net, l, s, 0) {
                    continue;
                }
                let p = net.lane_point(l, s).map(|p| geom::xz(p.0)).unwrap_or_default();
                if sim.focus.is_some_and(|f| f.distance(p) < clear) {
                    continue;
                }
                let v = net.lane(l).map(|x| x.speed_limit * 0.5).unwrap_or(5.0);
                if add_car(sim, net, l, s, v, None).is_some() {
                    break;
                }
            }
        }
    }
}

/// How long a driver waits for a full road before looking for another way, s.
const DETOUR_S: f32 = 25.0;

/// Car `i` stands at a junction whose exit is full: leave it by another one with room, and go on from there.
fn detour(sim: &mut TrafficSim, net: &RoadNetwork, i: usize) -> bool {
    let c = &sim.cars[i];
    let (Seg::Lane(l), Some(now)) = (c.seg, c.conn) else { return false };
    let to = match c.dest {
        Dest::Lane { lane, s } | Dest::Space { lane, s, .. } => (lane, s),
    };
    let book = super::junction::Book::build(sim, net);
    let mut ways: Vec<(f32, VecDeque<RoadId>, crate::roadnet::ConnectorId)> = vec![];
    for k in net.lane(l).map(|l| l.successors.clone()).unwrap_or_default() {
        let Some(con) = net.connector(k).filter(|_| k != now) else { continue };
        let (room, need) = super::junction::room_after(sim, net, &book, i, con);
        if room < need || !c.emergency && sim.motoring(net, con.to) == 0.0 {
            continue;
        }
        let opt = RouteOptions { emergency: c.emergency, depart: sim.t, motor: !sim.cfg.any_year, ..Default::default() };
        if let Ok(r) = net.route((con.to, con.to_s), to, &opt) {
            let mut plan = plan_of(net, &r);
            plan.push_front(RoadId(con.to.road));
            ways.push((r.time_s, plan, k));
        }
    }
    let Some((_, plan, k)) = ways.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)) else { return false };
    let c = &mut sim.cars[i];
    (c.plan, c.conn, c.committed) = (plan, Some(k), None);
    c.path_rev += 1;
    true
}

/// After each step: finished trips get a new one (or the car goes), stuck cars are recovered if asked.
pub fn after_step(sim: &mut TrafficSim, net: &mut RoadNetwork) {
    let target = sim.stats.target.max(1.0);
    let mut driving = sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving) && c.bus.is_none()).count() as f32;
    for i in 0..sim.cars.len() {
        if sim.cars[i].finished && !sim.cars[i].remove && sim.cars[i].bus.is_some() {
            // on to the next stop (one with nowhere to go turns off into its yard)
            sim.cars[i].remove = !super::bus::go_on(sim, net, i);
        } else if sim.cars[i].finished && !sim.cars[i].remove {
            if sim.cfg.respawn && driving <= target * 1.05 && !sim.cars[i].emergency {
                if !new_trip(sim, net, i) {
                    sim.cars[i].remove = true;
                    driving -= 1.0;
                }
            } else {
                sim.cars[i].remove = true;
                driving -= 1.0;
            }
        }
        // the way it wanted to go stays full: another way round, as drivers do
        let c = &sim.cars[i];
        if c.stuck > DETOUR_S && sim.t >= c.detour_at && c.why == super::junction::FULL {
            sim.cars[i].detour_at = sim.t + 12.0;
            detour(sim, net, i);
        }
        // (nobody sees this one: it turned off into a yard)
        if sim.recover && sim.cars[i].stuck > sim.cfg.stuck_s * 0.5 && sim.cars[i].fleet.is_none() {
            sim.cars[i].remove = true;
            sim.stats.recovered += 1;
        }
    }
}

/// A parked car pulls out of its space when the lane is clear.
pub fn leave_space(sim: &mut TrafficSim, net: &mut RoadNetwork, i: usize) {
    let t = sim.t;
    let Some(sp) = sim.cars[i].space else {
        sim.cars[i].remove = true;
        return;
    };
    let Some(space) = net.space(sp).cloned() else {
        sim.cars[i].remove = true;
        return;
    };
    let Some(lane) = space.lane else {
        sim.cars[i].remove = true;
        return;
    };
    // (a car boxed in, or with too much traffic coming, stays a little longer)
    let on_lane = net.lane(lane).map_or(0.0, |l| geom::project(&l.points, geom::xz(space.pos)).1);
    let half = sim.cars[i].len * 0.5;
    let way = super::bays::way_out(sim, net, i, &space).filter(|(_, to)| super::bays::may_pull_out(sim, net, lane, on_lane.min(*to) - half, on_lane.max(*to) + half, sim.cars[i].id));
    let Some((way, to_s)) = way else {
        let c = &mut sim.cars[i];
        c.state = CarState::Parked { until: t + 2.0 + (c.id % 7) as f64 * 0.5 };
        return;
    };
    let c = &mut sim.cars[i];
    c.seg = Seg::Lane(lane);
    c.s = to_s;
    c.v = 0.0;
    c.lat = 0.0;
    c.lat_target = 0.0;
    c.plan.clear();
    c.conn = None;
    c.committed = None;
    c.prev_conn = None;
    c.maneuver = Some(way);
    c.state = CarState::Leaving;
    c.path_rev += 1;
}

/// Send an emergency vehicle from near `from` to `to`. It drives the emergency route, passes red lights with
/// care, and the cars ahead pull over.
pub fn dispatch_emergency(sim: &mut TrafficSim, net: &mut RoadNetwork, from: Vec2, to: Vec2) -> Result<CarId, String> {
    sim.ensure_index(net);
    let (fl, fs, _) = net.nearest_lane(from, None).ok_or("no lane near the start")?;
    let (tl, ts, _) = net.nearest_lane(to, None).ok_or("no lane near the destination")?;
    let opt = RouteOptions { emergency: true, depart: sim.t, ..Default::default() };
    let route = net.route((fl, fs), (tl, ts), &opt)?;
    let mut c = new_car(sim, Seg::Lane(fl), fs, Some(Personality::Normal));
    c.body = BodyKind::Van;
    let (len, width) = BodyKind::Van.size();
    c.len = len;
    c.width = width;
    c.emergency = true;
    c.paint = [0.9, 0.9, 0.9];
    c.p.idm.a = 2.5;
    c.p.idm.b = 3.0;
    c.p.idm.t = 1.0;
    c.p.critical_gap = 3.0;
    c.signals = true;
    c.runs_red = false;
    c.dest = Dest::Lane { lane: tl, s: ts };
    c.plan = plan_of(net, &route);
    c.conn = c.plan.front().and_then(|r| driver::resolve(net, fl, *r));
    c.v = net.lane(fl).map(|l| l.speed_limit * 0.5).unwrap_or(5.0);
    let id = c.id;
    sim.cars.push(c);
    sim.stats.spawned += 1;
    Ok(id)
}
