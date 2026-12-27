//! Traffic AI tests: plain networks built in memory, no engine, no GPU.

use super::*;
use crate::roadnet::{Config, RoadInput};

fn flat(_: f32, _: f32) -> f32 {
    0.0
}

fn road(pts: &[(f32, f32)], class: &str) -> RoadInput {
    RoadInput { points: pts.iter().map(|p| vec![p.0, p.1]).collect(), class: Some(class.into()), ..Default::default() }
}

fn build(inputs: &[RoadInput]) -> RoadNetwork {
    RoadNetwork::from_inputs(inputs, Config::default(), &flat).0
}

fn quiet() -> TrafficConfig {
    TrafficConfig { density: 0.0, respawn: false, parked_share: 0.0, parking_trips: 0.0, hour: Some(12.0), ..Default::default() }
}

/// The lane of the road nearest `p` heading along `dir`.
fn lane_at(net: &RoadNetwork, p: (f32, f32), dir: (f32, f32)) -> (LaneId, f32) {
    let (l, s, _) = net.nearest_lane(Vec2::new(p.0, p.1), Some(Vec2::new(dir.0, dir.1))).unwrap();
    (l, s)
}

/// Put a car at (lane, s) driving to (dest lane, dest s).
fn place(sim: &mut TrafficSim, net: &RoadNetwork, at: (LaneId, f32), v: f32, to: (LaneId, f32), pers: Personality) -> CarId {
    let mut c = spawn::new_car(sim, Seg::Lane(at.0), at.1, Some(pers));
    c.v = v;
    c.runs_red = false;
    c.p.red_compliance = 1.0;
    c.dest = Dest::Lane { lane: to.0, s: to.1 };
    if at.0 != to.0 || to.1 < at.1 {
        let r = net.route(at, to, &RouteOptions::default()).expect("route");
        c.plan = spawn::plan_of(net, &r);
    }
    c.conn = c.plan.front().and_then(|r| driver::resolve(net, at.0, *r));
    let id = c.id;
    sim.cars.push(c);
    sim.build_occ(net);
    id
}

/// Two cars in the same lane or connector whose bodies overlap (lengthwise, and sideways), from their positions now.
fn overlaps(sim: &TrafficSim) -> Vec<(CarId, CarId, f32)> {
    let mut by: HashMap<Seg, Vec<usize>> = HashMap::new();
    for (i, c) in sim.cars.iter().enumerate() {
        if c.on_road() {
            by.entry(c.seg).or_default().push(i);
        }
    }
    let mut out = vec![];
    for list in by.values() {
        for (k, &a) in list.iter().enumerate() {
            for &b in list.iter().skip(k + 1) {
                let (ca, cb) = (&sim.cars[a], &sim.cars[b]);
                let along = (ca.s - cb.s).abs() - (ca.len + cb.len) * 0.5;
                let side = (ca.lat - cb.lat).abs() - (ca.width + cb.width) * 0.5;
                if along < -0.05 && side < 0.0 {
                    out.push((ca.id, cb.id, along));
                }
            }
        }
    }
    out
}

/// Conflicting connectors with cars at their shared conflict point at the same time.
fn conflict_breaches(sim: &TrafficSim, net: &RoadNetwork) -> Vec<String> {
    let mut on: HashMap<ConnectorId, Vec<(usize, f32, f32)>> = HashMap::new();
    for (i, c) in sim.cars.iter().enumerate() {
        if !c.on_road() {
            continue;
        }
        match c.seg {
            Seg::Conn(k) => on.entry(k).or_default().push((i, c.s - c.len * 0.5, c.s + c.len * 0.5)),
            Seg::Lane(_) => {
                if let Some((k, base)) = c.prev_conn {
                    on.entry(k).or_default().push((i, base + c.s - c.len * 0.5, base + c.s + c.len * 0.5));
                }
            }
        }
    }
    let mut out = vec![];
    for (k, users) in &on {
        let Some(con) = net.connector(*k) else { continue };
        for cf in &con.conflicts {
            let Some(others) = on.get(&cf.other) else { continue };
            for (i, r, f) in users {
                if !(*r - 0.5 < cf.s_self && cf.s_self < *f + 0.5) {
                    continue;
                }
                for (j, r2, f2) in others {
                    if *r2 - 0.5 < cf.s_other && cf.s_other < *f2 + 0.5 {
                        out.push(format!("cars {} and {} at a {:?} conflict of {:?} and {:?}", sim.cars[*i].id, sim.cars[*j].id, cf.kind, k, cf.other));
                    }
                }
            }
        }
    }
    out
}

fn describe_stuck(sim: &TrafficSim, net: &RoadNetwork, c: &Car) -> String {
    let (len, ctl) = match c.seg {
        Seg::Lane(l) => (net.lane(l).map(|x| x.length).unwrap_or(0.0), c.conn.and_then(|k| net.connector(k)).map(|k| format!("{:?} {:?} from_s {:.1} sig {:?}", k.control, k.movement, k.from_s, net.signal_state(k.id, sim.t)))),
        Seg::Conn(k) => (net.connector(k).map(|x| x.length).unwrap_or(0.0), None),
    };
    let mut head = c;
    let mut seen = vec![c.id];
    for _ in 0..80 {
        match head.leader.and_then(|l| sim.car(l)) {
            Some(n) if !seen.contains(&n.id) && n.v < 0.1 => {
                seen.push(n.id);
                head = n
            }
            _ => break,
        }
    }
    let head_s = if head.id != c.id { format!(" | chain head car {} {:?} s {:.1} v {:.2}: {} next {:?} granted {:?} stopped_at {:?} leader {:?}", head.id, head.seg, head.s, head.v, head.why, head.conn, head.committed, head.stopped_at, head.leader) } else { String::new() };
    format!("car {} {:?} s {:.1}/{len:.1} lat {:.2} v {:.2} stuck {:.0}s: {} (next {:?} {:?}, granted {:?}, stopped_at {:?}, plan {:?}, leader {:?} gap {:.1}, coarse {}, {}){}", c.id, c.seg, c.s, c.lat, c.v, c.stuck, c.why, c.conn, ctl, c.committed, c.stopped_at, c.plan, c.leader, c.gap, c.coarse, c.trace, head_s)
}

#[test]
fn idm_keeps_gaps_behind_a_stopping_leader() {
    let mut r = road(&[(-800.0, 0.0), (800.0, 0.0)], "main");
    r.oneway = true;
    r.lanes = Some(1);
    r.lanes_forward = Some(1);
    let mut net = build(&[r]);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    assert_eq!(net.lanes_iter().count(), 1);
    let (l, _) = lane_at(&net, (0.0, 2.0), (1.0, 0.0));
    let end = net.lane(l).unwrap().length - 10.0;
    let leader = place(&mut sim, &net, (l, 400.0), 14.0, (l, end), Personality::Normal);
    for k in 0..12 {
        let pers = [Personality::Aggressive, Personality::Normal, Personality::Calm, Personality::Learner][k % 4];
        place(&mut sim, &net, (l, 380.0 - 25.0 * k as f32), 14.0, (l, end), pers);
    }
    let mut min_gap = f32::MAX;
    for step in 0..900 {
        if step == 50 {
            // the leader brakes to a stop (a breakdown)
            sim.crash(leader, 1e6, None);
        }
        sim.step(&mut net, 0.1);
        if !overlaps(&sim).is_empty() {
            for c in &sim.cars {
                println!("{}", describe_stuck(&sim, &net, c));
            }
        }
        assert!(overlaps(&sim).is_empty(), "rear-end collision at step {step}: {:?}", overlaps(&sim));
        for c in &sim.cars {
            if c.id != leader && c.gap.is_finite() {
                min_gap = min_gap.min(c.gap);
            }
        }
    }
    let moving = sim.cars.iter().filter(|c| c.v > 0.05).count();
    println!("min bumper gap {min_gap:.2} m, hard clamps {}, still moving {moving}", sim.stats.hard_clamps);
    assert!(min_gap > 0.8, "gaps stay safe: {min_gap}");
    assert_eq!(moving, 0, "the queue stands behind the stopped car");
    assert_eq!(sim.stats.hard_clamps, 0, "IDM alone keeps the gaps");
    // the queue: every follower behind the leader, in order
    let ls = sim.car(leader).unwrap().s;
    assert!(sim.cars.iter().all(|c| c.id == leader || c.s < ls));
}

fn junction_run(control: Option<Control>, secs: f32, label: &str) -> TrafficSim {
    let mut net = build(&[road(&[(-400.0, 0.0), (400.0, 0.0)], "main"), road(&[(0.0, -400.0), (0.0, 400.0)], if control.is_some() { "street" } else { "main" })]);
    let j = net.junctions_iter().find(|j| j.legs.len() == 4).unwrap().id;
    if let Some(c) = control {
        net.set_signal(j, Some(c), None).unwrap();
    }
    let want = control.unwrap_or(Control::Signal);
    assert_eq!(net.junction(j).unwrap().control, Some(want), "{label}: junction control");
    let mut cfg = quiet();
    cfg.density = 4.0;
    cfg.respawn = true;
    cfg.hour = Some(17.0);
    cfg.mix = PersonalityMix { calm: 0.3, normal: 0.5, aggressive: 0.0, elderly: 0.1, learner: 0.1 };
    cfg.max_cars = 60;
    let mut sim = TrafficSim::new(cfg);
    spawn::fill(&mut sim, &mut net);
    let mut max_queue = 0;
    let mut breaches = vec![];
    let steps = (secs / 0.1) as usize;
    for step in 0..steps {
        for c in sim.cars.iter_mut() {
            c.runs_red = false;
            c.p.red_compliance = 1.0;
        }
        sim.step(&mut net, 0.1);
        let b = conflict_breaches(&sim, &net);
        if !b.is_empty() && breaches.len() < 5 {
            breaches.push(format!("step {step}: {:?}", b));
        }
        let ov = overlaps(&sim);
        if !ov.is_empty() {
            for (a, b, _) in &ov {
                println!("{} / {}", describe_stuck(&sim, &net, sim.car(*a).unwrap()), describe_stuck(&sim, &net, sim.car(*b).unwrap()));
            }
        }
        assert!(ov.is_empty(), "{label}: overlap at step {step}: {ov:?}");
        let q = sim.cars.iter().filter(|c| c.v < 0.5 && c.hold_at.is_some()).count();
        max_queue = max_queue.max(sim.cars.iter().filter(|c| c.v < 0.5 && matches!(c.seg, Seg::Lane(_)) && c.on_road()).count());
        let _ = q;
    }
    let s = &sim.stats;
    println!(
        "{label}: {secs} s, {} cars, {} junction entries ({:.1}/min), trips {}, mean speed {:.1} km/h, most standing at once {max_queue}, red runs {}, stop-sign runs {}, max stuck {:.0} s, deadlocked {}, hard clamps {}",
        s.cars, s.junction_entries, s.junction_entries as f32 / secs * 60.0, s.trips_done, s.mean_speed_ms * 3.6, s.red_runs, s.stop_sign_runs, s.max_stuck_s, s.deadlocked, s.hard_clamps
    );
    for c in sim.cars.iter().filter(|c| c.stuck > 60.0).take(10) {
        println!("  {}", describe_stuck(&sim, &net, c));
    }
    let book = junction::Book::build(&sim, &net);
    for c in sim.cars.iter().filter(|c| c.stuck > 60.0 && c.why == "waiting for the junction to clear") {
        let Some(con) = c.conn.and_then(|k| net.connector(k)) else { continue };
        for cf in &con.conflicts {
            for u in book.users.get(&cf.other).map(|v| v.as_slice()).unwrap_or(&[]) {
                if u.rear < cf.s_other + junction::CLEAR {
                    println!("  car {} blocked at {:?} by: {}", c.id, cf.other, describe_stuck(&sim, &net, &sim.cars[u.car]));
                }
            }
        }
    }
    assert!(breaches.is_empty(), "{label}: conflicting movements met: {breaches:?}");
    assert_eq!(s.red_runs, 0, "{label}: compliant drivers never enter on red");
    assert_eq!(s.stop_sign_runs, 0, "{label}: everyone stops at stop signs");
    assert_eq!(s.deadlocked, 0, "{label}: no deadlock");
    assert!(s.junction_entries > 100, "{label}: traffic flows through the junction ({})", s.junction_entries);
    assert!(max_queue >= 3, "{label}: queues form ({max_queue})");
    sim
}

#[test]
fn signal_junction_queues_discharge_and_conflicts_never_meet() {
    junction_run(None, 600.0, "4-way signals");
}

#[test]
fn all_way_stop_takes_turns_and_conflicts_never_meet() {
    junction_run(Some(Control::AllWayStop), 600.0, "all-way stop");
}

#[test]
fn red_light_queue_waits_then_goes() {
    // one approach: the cars stop at red, nobody's front crosses the line on red, all go on green
    let mut net = build(&[road(&[(-400.0, 0.0), (400.0, 0.0)], "main"), road(&[(0.0, -400.0), (0.0, 400.0)], "main")]);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let (l, _) = lane_at(&net, (-200.0, 2.0), (1.0, 0.0));
    let lane = net.lane(l).unwrap().clone();
    let (to, _) = lane_at(&net, (200.0, 2.0), (1.0, 0.0));
    // find a time when this approach turns red
    let k = lane.successors.iter().copied().find(|k| net.connector(*k).unwrap().to == to).unwrap();
    let mut t0 = 0.0;
    while net.signal_state(k, t0) != SignalState::Red {
        t0 += 0.5;
    }
    sim.t = t0;
    let ids: Vec<CarId> = (0..6).map(|n| place(&mut sim, &net, (l, lane.length - 60.0 - 14.0 * n as f32), 12.0, (to, 150.0), Personality::Normal)).collect();
    let mut queued = 0;
    let mut through = 0;
    for _ in 0..1500 {
        let red = net.signal_state(k, sim.t) == SignalState::Red;
        sim.step(&mut net, 0.1);
        let standing = sim.cars.iter().filter(|c| c.v < 0.1 && c.seg == Seg::Lane(l)).count();
        queued = queued.max(standing);
        if red {
            for c in &sim.cars {
                if c.seg == Seg::Lane(l) {
                    assert!(c.s + c.len * 0.5 <= lane.length + 0.05, "car {} over the stop line on red", c.id);
                }
            }
        }
        through = ids.iter().filter(|id| sim.car(**id).is_none_or(|c| c.seg != Seg::Lane(l))).count();
    }
    println!("queue of {queued}, {through} of 6 through, red runs {}", sim.stats.red_runs);
    assert!(queued >= 5, "a queue forms at red ({queued})");
    assert_eq!(through, 6, "the queue discharges on green");
    assert_eq!(sim.stats.red_runs, 0);
}

/// A car still coming over into the lane is ahead already: far cars think twice a second, and one that drove on until
/// the other was half across ran into it.
#[test]
fn a_car_coming_over_is_already_ahead() {
    let mut net = build(&[road(&[(-800.0, 0.0), (800.0, 0.0)], "main")]);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let lane = net.roads_iter().next().unwrap().lanes[0].id;
    let end = net.lane(lane).unwrap().length - 20.0;
    place(&mut sim, &net, (lane, 150.0), 6.0, (lane, end), Personality::Normal);
    place(&mut sim, &net, (lane, 130.0), 9.0, (lane, end), Personality::Normal);
    let ahead = |sim: &mut TrafficSim, lat: f32, to: f32| {
        (sim.cars[0].lat, sim.cars[0].lat_target) = (lat, to);
        sim.build_occ(&net);
        let path = driver::path_ahead(sim, &net, 1, 60.0);
        driver::find_leader(sim, &net, 1, &path, None).map(|l| l.0)
    };
    assert_eq!(ahead(&mut sim, -3.5, 0.0), Some(0), "coming over from the next lane");
    assert_eq!(ahead(&mut sim, -3.5, -3.5), None, "staying out there");
}

#[test]
fn mobil_overtakes_a_slow_car_on_a_two_lane_one_way() {
    let mut r = road(&[(-800.0, 0.0), (800.0, 0.0)], "main");
    r.oneway = true;
    r.lanes = Some(2);
    r.lanes_forward = Some(2);
    let mut net = build(&[r]);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let road = net.roads_iter().next().unwrap();
    assert_eq!(road.lanes.len(), 2, "two lanes one way");
    let kerb = road.lanes.iter().find(|l| l.index == 0).unwrap().id;
    let end = net.lane(kerb).unwrap().length - 20.0;
    let slow = place(&mut sim, &net, (kerb, 150.0), 6.0, (kerb, end), Personality::Elderly);
    sim.cars[0].p.speed_factor = 0.4;
    let fast = place(&mut sim, &net, (kerb, 80.0), 12.0, (kerb, end), Personality::Aggressive);
    for step in 0..600 {
        sim.step(&mut net, 0.1);
        assert!(overlaps(&sim).is_empty(), "step {step}");
        if sim.car(fast).is_none() {
            break;
        }
    }
    let (sf, ss) = (sim.car(fast).map(|c| c.s).unwrap_or(f32::MAX), sim.car(slow).map(|c| c.s).unwrap_or(0.0));
    println!("lane changes {}, fast at {sf:.0}, slow at {ss:.0}", sim.stats.lane_changes);
    assert!(sim.stats.lane_changes >= 1, "the fast car changed lane");
    assert!(sf > ss + 10.0, "and got past the slow one");
}

#[test]
fn overtakes_a_slow_car_in_the_opposing_lane_when_clear() {
    let mut net = build(&[road(&[(-1500.0, 0.0), (1500.0, 0.0)], "lane")]);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let (l, _) = lane_at(&net, (0.0, 1.0), (1.0, 0.0));
    let lane = net.lane(l).unwrap().clone();
    assert!(lane.overtaking && lane.opposing.is_some(), "an unmarked two-lane road allows overtaking");
    let end = lane.length - 20.0;
    let slow = place(&mut sim, &net, (l, 300.0), 3.0, (l, end), Personality::Learner);
    sim.cars[0].p.speed_factor = 0.45;
    let fast = place(&mut sim, &net, (l, 250.0), 6.0, (l, end), Personality::Aggressive);
    for step in 0..1500 {
        sim.step(&mut net, 0.1);
        assert!(overlaps(&sim).is_empty(), "step {step}");
    }
    let (sf, ss) = (sim.car(fast).map(|c| c.s).unwrap_or(f32::MAX), sim.car(slow).map(|c| c.s).unwrap_or(0.0));
    println!("overtakes {}, fast at {sf:.0}, slow at {ss:.0}", sim.stats.overtakes);
    assert!(sim.stats.overtakes >= 1 && sf > ss, "overtook in the opposing lane");
}

#[test]
fn yields_to_a_pedestrian_at_a_crossing_and_in_the_road() {
    let mut net = build(&[road(&[(-500.0, 0.0), (500.0, 0.0)], "street")]);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let (l, _) = lane_at(&net, (-400.0, 1.0), (1.0, 0.0));
    let (x, s_x) = sim.index.lane_crossings.get(&l).and_then(|v| v.first().copied()).expect("a mid-block crossing on the street");
    let xing = net.crossing(x).unwrap().clone();
    let mid = (geom::xz(xing.points[0]) + geom::xz(xing.points[1])) * 0.5;
    let end = net.lane(l).unwrap().length - 10.0;
    let car = place(&mut sim, &net, (l, (s_x - 120.0).max(5.0)), 11.0, (l, end), Personality::Normal);
    let ped = Obstacle { id: 1, kind: ObstacleKind::Pedestrian, pos: mid, vel: Vec2::ZERO, half_len: 0.3, half_width: 0.3, heading: Vec2::ZERO };
    let mut min_front_gap = f32::MAX;
    for step in 0..400 {
        sim.obstacles = if step < 300 { vec![ped] } else { vec![] };
        sim.step(&mut net, 0.1);
        let c = sim.car(car).unwrap();
        if step < 300 {
            let front = c.s + c.len * 0.5;
            min_front_gap = min_front_gap.min(s_x - xing.width * 0.5 - front);
        }
    }
    let c = sim.car(car).unwrap();
    println!("closest front bumper to the crossing while someone was on it: {min_front_gap:.2} m; later at s {:.0} (crossing at {s_x:.0})", c.s);
    assert!(min_front_gap > 0.3, "stops before the crossing");
    assert!(c.s > s_x + 5.0, "goes on once it is clear");
    // someone stepping into the road away from a crossing
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let car = place(&mut sim, &net, (l, 20.0), 11.0, (l, end), Personality::Normal);
    let (p, d) = net.lane_point(l, 120.0).unwrap();
    let walker = Obstacle { id: 2, kind: ObstacleKind::Pedestrian, pos: geom::xz(p) + geom::right(d) * 0.5, vel: Vec2::ZERO, half_len: 0.3, half_width: 0.3, heading: Vec2::ZERO };
    for _ in 0..300 {
        sim.obstacles = vec![walker];
        sim.step(&mut net, 0.1);
    }
    let c = sim.car(car).unwrap();
    assert!(c.s + c.len * 0.5 < 120.0 - 0.5 && c.v < 0.1, "stops for a person in the road (front at {:.1})", c.s + c.len * 0.5);
}

/// A strange car standing across the lane is an obstacle as wide as it is long: nobody squeezes past its bumper.
#[test]
fn stops_for_a_car_across_the_road() {
    let mut net = build(&[road(&[(-500.0, 0.0), (500.0, 0.0)], "street")]);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let (l, _) = lane_at(&net, (-400.0, 1.0), (1.0, 0.0));
    let end = net.lane(l).unwrap().length - 10.0;
    let (p, d) = net.lane_point(l, 120.0).unwrap();
    // (its middle far enough over the centre line that a car standing along the lane could be passed)
    for (heading, passes) in [(d, true), (d.perp(), false)] {
        let mut sim = TrafficSim::new(quiet());
        sim.ensure_index(&net);
        let car = place(&mut sim, &net, (l, 20.0), 11.0, (l, end), Personality::Normal);
        let ob = Obstacle { id: 7, kind: ObstacleKind::Vehicle, pos: geom::xz(p) - geom::right(d) * 2.4, vel: Vec2::ZERO, half_len: 2.25, half_width: 0.9, heading };
        for _ in 0..300 {
            sim.obstacles = vec![ob];
            sim.step(&mut net, 0.1);
        }
        let front = sim.car(car).map_or(f32::MAX, |c| c.s + c.len * 0.5);
        assert_eq!(front > 125.0, passes, "heading {heading:?}: front at {front:.1}");
        assert!(passes || front < 119.1, "stops short of it: {front:.1}");
    }
}

/// People who wait at the kerb, or walk past a crossing on the pavement, do not hold the traffic up; who steps off does.
#[test]
fn people_on_the_pavement_do_not_stop_the_traffic() {
    let mut net = build(&[road(&[(-500.0, 0.0), (500.0, 0.0)], "street")]);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let (l, _) = lane_at(&net, (-400.0, 1.0), (1.0, 0.0));
    let (x, s_x) = sim.index.lane_crossings.get(&l).and_then(|v| v.first().copied()).expect("a mid-block crossing on the street");
    let ends = net.crossing(x).unwrap().points.map(geom::xz);
    let end = net.lane(l).unwrap().length - 10.0;
    let into = (ends[1] - ends[0]).normalize();
    let ped = |pos: Vec2, vel: Vec2| Obstacle { id: 1, kind: ObstacleKind::Pedestrian, pos, vel, half_len: 0.3, half_width: 0.3, heading: Vec2::ZERO };
    for (obs, stops) in [
        (vec![ped(ends[0] - into * 0.5, Vec2::ZERO), ped(ends[1] + into * 0.5, Vec2::ZERO)], false),
        (vec![ped(ends[0] - into * 0.8, into.perp() * 1.4), ped(ends[1] + into * 0.8, into.perp() * -1.4)], false),
        (vec![ped(ends[0] - into * 0.5, into * 1.3), ped(ends[1] + into * 0.5, into * -1.3)], true),
    ] {
        let mut sim = TrafficSim::new(quiet());
        sim.ensure_index(&net);
        let car = place(&mut sim, &net, (l, (s_x - 100.0).max(5.0)), 11.0, (l, end), Personality::Normal);
        for _ in 0..200 {
            sim.obstacles = obs.clone();
            sim.step(&mut net, 0.1);
        }
        let past = sim.car(car).is_none_or(|c| c.s > s_x + 5.0);
        assert_eq!(past, !stops, "{obs:?}");
    }
}

/// Room in an empty lane, however short it is: a car that never finds any waits for ever.
#[test]
fn an_empty_lane_has_room() {
    use rayon::prelude::*;
    let towns: Vec<(&str, u64)> = ["north_america", "western_europe", "mediterranean"].into_iter().flat_map(|r| (1..5).map(move |s| (r, s))).collect();
    let full: Vec<_> = towns
        .par_iter()
        .flat_map_iter(|&(region, seed)| {
            let (net, _) = town_net("modern", region, "town", 2500, seed);
            let mut sim = TrafficSim::new(quiet());
            sim.ensure_index(&net);
            let l = net.connectors_iter().next().unwrap().from;
            place(&mut sim, &net, (l, 1.0), 0.0, (l, 2.0), Personality::Normal);
            let book = junction::Book::build(&sim, &net);
            net.connectors_iter()
                .filter_map(|k| {
                    let (room, need) = junction::room_after(&sim, &net, &book, 0, k);
                    (room < need).then(|| format!("{region} {seed}: {:?} {room} < {need}, lane {:?} from {}", k.id, net.lane(k.to).map(|l| l.length), k.to_s))
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(full.is_empty(), "{full:#?}");
}

/// The morning rush in modern towns, with the buses going round.
#[test]
fn modern_towns_keep_moving_in_the_morning() {
    use rayon::prelude::*;
    let towns = [("north_america", 3000, 7), ("north_america", 2500, 1), ("western_europe", 2500, 2), ("mediterranean", 2500, 3)];
    // (each at three moments a few seconds apart: one run of one town is up to 1 km/h of chance)
    let jobs: Vec<_> = towns.iter().flat_map(|t| (0..3).map(move |k| (*t, 7.5 + k as f32 * 5e-4))).collect();
    let runs: Vec<_> = jobs.par_iter().map(|&((region, pop, seed), hour)| (region, seed, town_run_at("modern", region, "town", pop, seed, 1.0, 900.0, hour))).collect();
    // (checked out here: what a panic on one of rayon's threads says is not in the test's output)
    for (region, seed, (cars, junctions, dead, v, trips, _)) in &runs {
        println!("{region} {seed}: {cars} cars, {junctions} junctions, dead {dead}, {:.1} km/h, {trips} trips", v * 3.6);
    }
    for (region, seed, (cars, _, dead, v, _, text)) in &runs {
        assert!(*dead as usize <= 2 + cars / 50, "{region} {seed}: {dead} of {cars} cars stand still:\n    {text}");
        assert!(v * 3.6 > 7.0, "{region} {seed}: {:.1} km/h", v * 3.6);
    }
    let lit: Vec<f32> = runs.iter().filter(|r| r.0 == "north_america").map(|r| r.2.3 * 3.6).collect();
    let mean = lit.iter().sum::<f32>() / lit.len() as f32;
    assert!(mean > 11.0, "the lights hold everybody up: {mean:.1} km/h of {lit:.1?}");
}

/// A congested two-lane street: slow cars spaced 22 m. Returns seconds for the test car to cover 900 m, and the most cars pulled over at once.
fn congested_run(emergency: bool, class: &str) -> (f32, usize) {
    let mut net = build(&[road(&[(-1200.0, 0.0), (1200.0, 0.0)], class)]);
    let (left, right) = net.roads[0].as_ref().unwrap().profile.kerbs(false);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let (l, _) = lane_at(&net, (-1100.0, 1.0), (1.0, 0.0));
    let end = net.lane(l).unwrap().length - 5.0;
    for k in 0..30 {
        place(&mut sim, &net, (l, 80.0 + 22.0 * k as f32), 4.0, (l, end), Personality::Learner);
    }
    for c in sim.cars.iter_mut() {
        c.p.speed_factor = 0.4;
        c.p.overtakes = false;
    }
    // oncoming traffic, so nobody overtakes
    let (o, _) = lane_at(&net, (1100.0, -1.0), (-1.0, 0.0));
    let oend = net.lane(o).unwrap().length - 5.0;
    for k in 0..40 {
        place(&mut sim, &net, (o, 10.0 + 45.0 * k as f32), 10.0, (o, oend), Personality::Normal);
    }
    let start = 20.0;
    let id = if emergency {
        let p = net.lane_point(l, start).unwrap().0;
        let q = net.lane_point(l, end).unwrap().0;
        spawn::dispatch_emergency(&mut sim, &mut net, geom::xz(p), geom::xz(q)).unwrap()
    } else {
        place(&mut sim, &net, (l, start), 4.0, (l, end), Personality::Normal)
    };
    let mut pulled = 0;
    for step in 0..6000 {
        sim.step(&mut net, 0.1);
        assert!(overlaps(&sim).is_empty(), "step {step}: {:?}", overlaps(&sim));
        pulled = pulled.max(sim.stats.pulled_over);
        for c in sim.cars.iter().filter(|c| c.yield_to.is_some()) {
            let (Seg::Lane(at), Some(p)) = (c.seg, c.pos) else { continue };
            let side = net.lane(at).map_or(0.0, |x| x.offset).signum();
            let tyres = p.y * side + c.width * 0.5;
            assert!(tyres < if side > 0.0 { right } else { -left } + 0.02, "step {step}: a car pulled over onto the pavement on a {class}: {tyres:.2}");
        }
        let Some(c) = sim.car(id) else { return (sim.t as f32, pulled) };
        if c.seg == Seg::Lane(l) && c.s >= start + 900.0 {
            return (sim.t as f32, pulled);
        }
    }
    (f32::INFINITY, pulled)
}

#[test]
fn emergency_vehicle_gets_through_congestion_and_others_pull_over() {
    for class in ["street", "main"] {
        let (t_normal, _) = congested_run(false, class);
        let (t_em, pulled) = congested_run(true, class);
        println!("900 m on a congested {class}: normal car {t_normal:.0} s, emergency vehicle {t_em:.0} s; up to {pulled} cars pulled over at once");
        assert!(t_em < t_normal * 0.6, "the emergency vehicle is much faster on a {class}");
        assert!(pulled >= 3, "cars pull over on a {class}");
    }
}

#[test]
fn parks_in_its_space() {
    let mut net = build(&[road(&[(-400.0, 0.0), (400.0, 0.0)], "street")]);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let sp = net.spaces_iter().filter(|s| s.lane.is_some() && s.lane_s > 150.0).min_by(|a, b| a.lane_s.total_cmp(&b.lane_s)).expect("kerbside parking on a street").clone();
    let lane = sp.lane.unwrap();
    let car = place(&mut sim, &net, (lane, 20.0), 10.0, (lane, sp.lane_s), Personality::Normal);
    {
        let i = sim.index_of(car).unwrap();
        sim.cars[i].dest = Dest::Space { space: sp.id, lane, s: sp.lane_s };
        sim.cars[i].space = Some(sp.id);
    }
    net.occupy(sp.id, car as u64 | TRAFFIC_TAG);
    for _ in 0..800 {
        sim.step(&mut net, 0.1);
    }
    let c = sim.car(car).unwrap();
    let d = c.pos.unwrap().distance(geom::xz(sp.pos));
    println!("state {}, {d:.2} m from the bay centre", state_name(&c.state));
    assert!(matches!(c.state, CarState::Parked { .. }), "parked");
    assert!(d < 0.5, "in its space");
    assert_eq!(sim.stats.parked_ok, 1);
}

#[test]
fn crash_blocks_a_lane_and_traffic_goes_round() {
    let mut r = road(&[(-800.0, 0.0), (800.0, 0.0)], "main");
    r.oneway = true;
    r.lanes = Some(2);
    r.lanes_forward = Some(2);
    let mut net = build(&[r]);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let road = net.roads_iter().next().unwrap().clone();
    let kerb = road.lanes.iter().find(|l| l.index == 0).unwrap().id;
    let end = net.lane(kerb).unwrap().length - 20.0;
    let wreck = place(&mut sim, &net, (kerb, 300.0), 0.0, (kerb, end), Personality::Normal);
    sim.crash(wreck, 1e6, None);
    let ids: Vec<CarId> = (0..5).map(|k| place(&mut sim, &net, (kerb, 200.0 - 30.0 * k as f32), 12.0, (kerb, end), Personality::Normal)).collect();
    for step in 0..900 {
        sim.step(&mut net, 0.1);
        assert!(overlaps(&sim).is_empty(), "step {step}");
    }
    let past = ids.iter().filter(|id| sim.car(**id).is_none_or(|c| c.s > 310.0 || c.seg != Seg::Lane(kerb))).count();
    println!("{past} of 5 got round the wreck, lane changes {}", sim.stats.lane_changes);
    assert_eq!(sim.car(wreck).unwrap().hazards, true);
    assert_eq!(past, 5, "everyone changed lane round the crash");
}

/// A modern North American town from the architect, 200 cars for 10 simulated minutes.
#[test]
fn town_ten_minutes_no_deadlock() {
    use crate::architect::settlement::{generate, Options};
    use crate::architect::terrain::{Flat, Ground};
    use crate::architect::{Library, Profile as AP};
    let lib = Library::get();
    let rs = lib.resolve(&AP { era: "modern".into(), region: "north_america".into(), wealth: "middle".into(), settlement: "town".into(), year: 2025, technology: 8.0, overrides: serde_json::Value::Null }).unwrap();
    let g = Flat { h: 60.0, water: 40.0 };
    let plan = generate(&g, &rs, &Options { population: Some(8000), seed: 4, max_buildings: 600, ..Default::default() });
    let (inputs, lots, cfg) = crate::roadnet::tools::from_settlement(&plan, "test");
    let (mut net, _) = RoadNetwork::from_inputs(&inputs, cfg, &|x, z| g.height(x, z));
    for l in lots {
        net.add_lot(l.centre, l.size, l.angle_deg, SpaceKind::Perpendicular, "car park", l.keepout);
    }
    let st = net.stats();
    // (TRAFFIC_CARS=500 fills it up, to see what more cars cost)
    let cars: usize = std::env::var("TRAFFIC_CARS").ok().and_then(|n| n.parse().ok()).unwrap_or(200);
    let mut tc = TrafficConfig { max_cars: cars as _, density: cars as f32 / 66.7, hour: Some(17.0), seed: 7, ..Default::default() };
    tc.parked_share = 0.1;
    let mut sim = TrafficSim::new(tc);
    let t0 = std::time::Instant::now();
    spawn::fill(&mut sim, &mut net);
    let fill_ms = t0.elapsed().as_secs_f32() * 1000.0;
    // the first population is the asked-for number of cars, not a fraction of it
    let filled = sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving)).count();
    let want = spawn::target_count(&sim, &net).min(cars as f32);
    println!("fill: {filled} driving of {want:.0} wanted");
    assert!(filled as f32 >= want * 0.9, "fill placed {filled} of {want}");
    // the camera in the middle: cars within 300 m update every step, the rest every half second
    let centre = net.junctions_iter().fold(Vec2::ZERO, |a, j| a + geom::xz(j.pos)) / st.junctions.max(1) as f32;
    sim.focus = Some(centre);
    let mut breaches = 0;
    let mut overlaps_n = 0;
    let mut max_dead = 0;
    let mut long_waits = 0;
    let mut ms = vec![];
    let mut fine_us = vec![];
    let mut coarse_us = vec![];
    let mut on_road = vec![];
    let mut speeds = vec![];
    let entries0 = sim.stats.junction_entries;
    let mut prev: Vec<Car> = vec![];
    let mut watched = "";
    for step in 0..6000 {
        if std::env::var_os("TRAFFIC_DEBUG").is_some() {
            prev = sim.cars.clone();
            sim.build_occ(&net);
            for i in 0..sim.cars.len() {
                let c = &sim.cars[i];
                if !c.on_road() {
                    continue;
                }
                let close = sim.cars.iter().any(|o| o.id != c.id && o.on_road() && o.seg == c.seg && o.s > c.s && o.s - c.s < 12.0);
                if !close {
                    continue;
                }
                let path = driver::path_ahead(&sim, &net, i, 60.0);
                let l = driver::find_leader(&sim, &net, i, &path, None);
                if l.is_none() {
                    println!("  NO LEADER for car {} {:?} s {:.2}: path {:?}; occ {:?}", c.id, c.seg, c.s, path, sim.occ.get(&c.seg).map(|v| v.iter().map(|o| (sim.cars[o.idx].id, o.s, o.lat)).collect::<Vec<_>>()));
                }
            }
        }
        sim.step(&mut net, 0.1);
        // TRAFFIC_WATCH=12,34 follows those cars
        if let Ok(w) = std::env::var("TRAFFIC_WATCH") {
            for c in sim.cars.iter().filter(|c| w.split(',').any(|x| x == c.id.to_string())) {
                println!("  watch {step} car {} {:?} s {:.2} lat {:.2} to {:.2} v {:.2} {} leader {:?} gap {:.2} coarse {} {}", c.id, c.seg, c.s, c.lat, c.lat_target, c.v, c.why, c.leader, c.gap, c.coarse, c.trace);
            }
        }
        if std::env::var_os("TRAFFIC_DEBUG").is_some() && overlaps_n == 0 && !overlaps(&sim).is_empty() {
            for (a, b, _) in overlaps(&sim) {
                for id in [a, b] {
                    if let Some(p) = prev.iter().find(|c| c.id == id) {
                        println!("  before: car {} {:?} s {:.2} v {:.2} why {} leader {:?} gap {:.2} coarse {} acc_dt {:.2} trace {} committed {:?} prev_conn {:?}", p.id, p.seg, p.s, p.v, p.why, p.leader, p.gap, p.coarse, p.acc_dt, p.trace, p.committed, p.prev_conn);
                    }
                }
            }
        }
        // TRAFFIC_WATCH=<car>: what it waits for, every time that changes
        if let Some(c) = std::env::var("TRAFFIC_WATCH").ok().and_then(|w| w.parse().ok()).and_then(|id: CarId| sim.car(id)) {
            if watched != c.why {
                watched = c.why;
                println!("  watch {:.0} s: {}", step as f32 * 0.1, describe_stuck(&sim, &net, c));
            }
        }
        if let Some(c) = sim.cars.iter().find(|c| c.v > 45.0) {
            panic!("a car at {:.0} km/h in town: {}", c.v * 3.6, describe_stuck(&sim, &net, c));
        }
        ms.push(sim.stats.ms_step);
        if sim.stats.us_per_fine_car > 0.0 {
            fine_us.push(sim.stats.us_per_fine_car);
        }
        if sim.stats.us_per_coarse_car > 0.0 && sim.stats.ms_coarse > 0.0 {
            coarse_us.push(sim.stats.us_per_coarse_car);
        }
        on_road.push(sim.stats.driving);
        speeds.push(sim.stats.mean_speed_ms);
        if step % 10 == 0 {
            breaches += conflict_breaches(&sim, &net).len();
            overlaps_n += overlaps(&sim).len();
        }
        if sim.stats.deadlocked > max_dead {
            for c in sim.cars.iter().filter(|c| c.stuck > sim.cfg.stuck_s) {
                println!("  deadlocked at {:.0} s: {}", step as f32 * 0.1, describe_stuck(&sim, &net, c));
            }
        }
        max_dead = max_dead.max(sim.stats.deadlocked);
        long_waits = long_waits.max(sim.cars.iter().filter(|c| c.stuck > 120.0).count());
        if !overlaps(&sim).is_empty() && overlaps_n < 30 {
            overlaps_n += 1;
            for (a, b, d) in overlaps(&sim) {
                println!("  overlap step {step}: {} / {} by {d:.2}", describe_stuck(&sim, &net, sim.car(a).unwrap()), describe_stuck(&sim, &net, sim.car(b).unwrap()));
            }
        }
    }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    let s = &sim.stats;
    let stuck: Vec<String> = sim.cars.iter().filter(|c| c.stuck > 60.0).take(12).map(|c| describe_stuck(&sim, &net, c)).collect();
    let mut sorted = ms.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    println!(
        "town: {} lanes, {} junctions ({} signals), {} parking spaces; fill {fill_ms:.0} ms, {} cars ({} on road on average, {} parked at the end)\n  10 min: trips {}, junction entries {} ({:.0}/min), mean speed {:.1} km/h, lane changes {}, overtakes {}, parked {}, violations {} (red {}), stop-sign runs {}\n  deadlocked (stuck > {:.0} s) max {max_dead}, most cars waiting > 120 s at once {long_waits}, max stuck {:.0} s, hard clamps {}, conflict breaches {breaches}, overlaps {overlaps_n}\n  CPU per step: mean {:.3} ms, p99 {:.3} ms; per car decision: fine {:.1} us, coarse {:.1} us; {} spawned, {} despawned\n  stuck: {:?}",
        st.lanes, st.junctions, st.signals, st.parking_spaces, s.cars, mean(&on_road.iter().map(|x| *x as f32).collect::<Vec<_>>()), s.parked,
        s.trips_done, s.junction_entries - entries0, (s.junction_entries - entries0) as f32 / 10.0, mean(&speeds) * 3.6, s.lane_changes, s.overtakes, s.parked_ok, s.violations, s.red_runs, s.stop_sign_runs,
        sim.cfg.stuck_s, s.max_stuck_s, s.hard_clamps,
        mean(&ms), sorted[sorted.len() * 99 / 100], mean(&fine_us), mean(&coarse_us), s.spawned, s.despawned, stuck
    );
    let book = junction::Book::build(&sim, &net);
    for c in sim.cars.iter().filter(|c| c.stuck > 60.0 && c.why == "waiting for the junction to clear") {
        let Some(con) = c.conn.and_then(|k| net.connector(k)) else { continue };
        for cf in &con.conflicts {
            for u in book.users.get(&cf.other).map(|v| v.as_slice()).unwrap_or(&[]) {
                if u.rear < cf.s_other + junction::CLEAR {
                    println!("  car {} blocked at {:?} by: {}", c.id, cf.other, describe_stuck(&sim, &net, &sim.cars[u.car]));
                }
            }
        }
    }
    assert_eq!(max_dead, 0, "no deadlocks: no car stood still for no reason for {} s", sim.cfg.stuck_s);
    assert_eq!(breaches, 0, "conflict points never shared");
    assert_eq!(overlaps_n, 0, "no collisions");
    assert!(s.trips_done > 50, "trips complete");
    assert!(mean(&speeds) > 3.0, "traffic moves");
}

/// Cars slow for a bend inside a lane, change lanes along a smooth path, and are drawn gliding when far away.
#[test]
fn bends_lane_changes_and_far_cars_move_like_cars() {
    // 100 km/h straights joined by a quarter circle of 40 m radius
    let mut pts = vec![(-500.0, 0.0), (-40.0, 0.0)];
    for k in 1..=9 {
        let a = k as f32 * std::f32::consts::FRAC_PI_2 / 9.0;
        pts.push((-40.0 + 40.0 * a.sin(), 40.0 - 40.0 * a.cos()));
    }
    pts.push((0.0, 500.0));
    let mut r = road(&pts, "main");
    r.speed_kmh = Some(100.0);
    let mut net = build(&[r]);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let (l, s) = lane_at(&net, (-400.0, 0.0), (1.0, 0.0));
    let end = net.lane(l).unwrap().length - 20.0;
    let id = place(&mut sim, &net, (l, s), 25.0, (l, end), Personality::Normal);
    let (mut slowest, mut fastest, mut lat_g, mut last): (f32, f32, f32, Option<(Vec2, f32)>) = (99.0, 0.0, 0.0, None);
    for _ in 0..500 {
        sim.step(&mut net, 0.1);
        let Some(c) = sim.car(id) else { break };
        if let Some((h, v)) = last {
            lat_g = lat_g.max(h.angle_to(c.heading).abs() / 0.1 * v);
        }
        last = Some((c.heading, c.v));
        slowest = slowest.min(if c.s < end - 60.0 { c.v } else { 99.0 });
        fastest = fastest.max(c.v);
    }
    println!("bend of 40 m: {:.0} km/h down to {:.0}", fastest * 3.6, slowest * 3.6);
    assert!(fastest > 24.0 && slowest > 6.0 && slowest < 12.0, "slows for the bend: {slowest}");

    // a lane change: never more sideways speed than a driver gives it, and no jump
    let mut r = road(&[(-800.0, 0.0), (800.0, 0.0)], "main");
    r.oneway = true;
    r.lanes = Some(2);
    r.lanes_forward = Some(2);
    let mut net = build(&[r]);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let kerb = net.roads_iter().next().unwrap().lanes.iter().find(|l| l.index == 0).unwrap().id;
    let end = net.lane(kerb).unwrap().length - 20.0;
    place(&mut sim, &net, (kerb, 150.0), 5.0, (kerb, end), Personality::Elderly);
    sim.cars[0].p.speed_factor = 0.35;
    let id = place(&mut sim, &net, (kerb, 80.0), 12.0, (kerb, end), Personality::Aggressive);
    let mut p0 = sim.car(id).unwrap().pos;
    let (mut most, mut v0, mut acc, mut t0, mut t1): (f32, f32, f32, i32, i32) = (0.0, 0.0, 0.0, -1, 0);
    for step in 0..400 {
        sim.step(&mut net, 0.1);
        let Some(c) = sim.car(id) else { break };
        if let (Some(a), Some(b)) = (p0, c.pos) {
            let side = (b.y - a.y) / 0.1;
            if step > 1 {
                acc = acc.max((side - v0).abs() / 0.1);
                most = most.max(side.abs());
            }
            v0 = side;
            if side.abs() > 0.05 {
                t0 = if t0 < 0 { step } else { t0 };
                t1 = step;
            }
        }
        p0 = c.pos;
    }
    println!("lane change: at most {most:.2} m/s and {acc:.1} m/s^2 sideways, from {:.1} to {:.1} s, {} changes", t0 as f32 * 0.1, t1 as f32 * 0.1, sim.stats.lane_changes);
    assert!(sim.stats.lane_changes >= 1 && most > 0.8 && most < 1.6 && acc < 2.5, "eased: {most} m/s, {acc} m/s^2");

    // far from the camera a car is worked out twice a second and drawn every frame
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    sim.focus = Some(Vec2::new(5000.0, 0.0));
    let id = place(&mut sim, &net, (kerb, 80.0), 12.0, (kerb, end), Personality::Normal);
    let mut xs = vec![];
    for _ in 0..80 {
        sim.step(&mut net, 0.1);
        let c = sim.car(id).unwrap();
        assert!(c.coarse || xs.is_empty());
        xs.push(sim.drawn_pose(&net, c).unwrap().0.x);
    }
    let steps: Vec<f32> = xs.windows(2).skip(8).map(|w| (w[1] - w[0]).abs()).collect();
    let (lo, hi) = steps.iter().fold((f32::MAX, 0.0f32), |a, s| (a.0.min(*s), a.1.max(*s)));
    println!("far car drawn {lo:.2} to {hi:.2} m further every 0.1 s");
    assert!(lo > 0.8 && hi < 2.2, "glides: {lo}..{hi}");
}

/// The cars that wait for each other in a ring (or the one all others wait for), from who holds up whom.
fn ring(sim: &TrafficSim, net: &RoadNetwork) -> String {
    let book = junction::Book::build(sim, net);
    let blocker = |i: usize| -> Option<usize> {
        let c = &sim.cars[i];
        let taken = |con: &Connector| con.conflicts.iter().find_map(|cf| book.users.get(&cf.other)?.iter().find(|u| u.car != i && u.rear < cf.s_other + junction::CLEAR).map(|u| u.car));
        let full = |con: &Connector| {
            let (room, need) = junction::room_after(sim, net, &book, i, con);
            let coming = || net.lane(con.to)?.predecessors.iter().filter_map(|p| book.users.get(p)).flatten().map(|u| u.car).find(|k| *k != i);
            (room < need).then(|| sim.occ.get(&Seg::Lane(con.to)).and_then(|l| l.iter().find(|o| o.idx != i && o.s >= con.to_s - 1.0)).map(|o| o.idx).or_else(coming)).flatten()
        };
        match c.why {
            junction::FULL | "waiting for the junction to clear" => {
                let con = net.connector(c.conn?)?;
                let (mut from, mut found) = (con, full(con).or_else(|| taken(con)));
                for r in c.plan.iter().skip(1).take(4) {
                    if found.is_some() {
                        break;
                    }
                    from = net.connector(driver::resolve(net, from.to, *r)?)?;
                    found = full(from).or_else(|| taken(from));
                }
                found
            }
            "giving way" | "letting a waiting car in" => {
                let con = net.connector(c.conn?)?;
                con.conflicts.iter().filter_map(|cf| book.approaching.get(&cf.other)).flatten().filter(|a| a.car != i).min_by(|a, b| a.dist.total_cmp(&b.dist)).map(|a| a.car)
            }
            _ => c.leader.and_then(|l| sim.index_of(l)),
        }
    };
    let mut at = sim.cars.iter().enumerate().filter(|(_, c)| c.stuck > sim.cfg.stuck_s).map(|(i, _)| i).next().unwrap_or(0);
    let mut seen = vec![];
    while !seen.contains(&at) {
        seen.push(at);
        match blocker(at) {
            Some(n) => at = n,
            None => break,
        }
    }
    let from = seen.iter().position(|x| *x == at).unwrap_or(0);
    let say = |i: &usize| {
        let c = &sim.cars[*i];
        let len = match c.seg {
            Seg::Lane(l) => net.lane(l).map_or(0.0, |l| l.length),
            Seg::Conn(k) => net.connector(k).map_or(0.0, |k| k.length),
        };
        format!("{} {} {:?} s {:.1}/{len:.1} lat {:.1}->{:.1} to {:?} plan {:?} stuck {:.0} grant {} {:?} {:?} {:?}", c.id, c.why, c.seg, c.s, c.lat, c.lat_target, c.conn.map(|k| (k.junction, k.idx)), c.plan.iter().take(3).map(|r| r.0).collect::<Vec<_>>(), c.stuck, c.committed.is_some(), c.state, c.maneuver.as_ref().map(|m| (m.s, m.len, m.back)), c.pos).replace("LaneId ", "").replace("ConnectorId ", "")
    };
    seen.iter().take(4).chain(&seen[from.max(4).min(seen.len())..]).map(say).collect::<Vec<_>>().join("\n    ")
}

/// What traffic does in a planned town: (cars, roads, junctions, most cars deadlocked at once, mean speed m/s, trips).
fn town_run(era: &str, region: &str, kind: &str, pop: u32, seed: u64, density: f32, secs: f32) -> (usize, usize, u32, f32, u32, String) {
    town_run_at(era, region, kind, pop, seed, density, secs, 17.0)
}

/// The roads of a planned town, and where its buses stop.
fn town_net(era: &str, region: &str, kind: &str, pop: u32, seed: u64) -> (RoadNetwork, Vec<Vec2>) {
    use crate::architect::settlement::{generate, Options};
    use crate::architect::terrain::{Flat, Ground};
    use crate::architect::{Library, Profile as AP};
    let year = match era {
        "industrial" => 1880,
        "early_modern" => 1750,
        "medieval" => 1300,
        _ => 2020,
    };
    let rs = Library::get().resolve(&AP { era: era.into(), region: region.into(), wealth: "middle".into(), settlement: kind.into(), year, technology: 8.0, overrides: serde_json::Value::Null }).unwrap();
    let g = Flat { h: 60.0, water: 40.0 };
    let plan = generate(&g, &rs, &Options { population: Some(pop), seed, max_buildings: 600, ..Default::default() });
    let (inputs, lots, cfg) = crate::roadnet::tools::from_settlement(&plan, "test");
    let (mut net, _) = RoadNetwork::from_inputs(&inputs, cfg, &|x, z| g.height(x, z));
    for l in lots {
        net.add_lot(l.centre, l.size, l.angle_deg, SpaceKind::Perpendicular, "car park", l.keepout);
    }
    (net, plan.features.iter().filter(|f| f.kind == "bus_stop").map(|f| Vec2::new(f.pos[0], f.pos[2])).collect())
}

/// A village of 1300 and a modern town on one network, with an open road between them: cars, buses and parked cars
/// keep to the town.
#[test]
fn no_cars_in_a_town_from_before_cars() {
    let street = |a: (f32, f32), b: (f32, f32), year| RoadInput { year, ..road(&[a, b], "local") };
    let mut roads = vec![];
    for k in 0..4 {
        let z = k as f32 * 120.0;
        for (x0, year) in [(0.0, Some(1300)), (600.0, None)] {
            roads.push(street((x0, z), (x0 + 360.0, z), year));
            roads.push(street((x0 + z, 0.0), (x0 + z, 360.0), year));
        }
    }
    roads.push(street((360.0, 120.0), (600.0, 120.0), None));
    let (mut net, _) = RoadNetwork::from_inputs(&roads, Config::default(), &|_, _| 0.0);
    let old = |net: &RoadNetwork, r: u32| net.road(RoadId(r)).unwrap().motoring() == 0.0;
    assert!(net.lanes_iter().any(|l| old(&net, l.id.road)) && net.lanes_iter().any(|l| !old(&net, l.id.road)));
    let places: Vec<Vec2> = [[60.0, 5.0], [300.0, 125.0], [660.0, 5.0], [900.0, 125.0], [780.0, 245.0]].map(Vec2::from).to_vec();
    let mut sim = TrafficSim::new(TrafficConfig { density: 3.0, hour: Some(8.0), seed: 3, parked_share: 1.0, ..Default::default() });
    sim.hour = 8.0;
    sim.stops = bus::round(&net, &places);
    assert!(sim.stops.len() >= 2 && sim.stops.iter().all(|s| !old(&net, s.lane.road)), "{:?}", sim.stops);
    spawn::fill(&mut sim, &mut net);
    assert!(sim.cars.len() > 20, "{}", sim.cars.len());
    let mut wrong = 0;
    for _ in 0..6000 {
        sim.step(&mut net, 0.1);
        wrong += sim.cars.iter().filter(|c| match c.seg { Seg::Lane(l) => old(&net, l.road), _ => false }).count();
        wrong += sim.cars.iter().filter_map(|c| c.pos).filter(|p| p.x < 340.0).count();
    }
    assert_eq!(wrong, 0);
    assert!(sim.stats.trips_done > 5, "{}", sim.stats.trips_done);
    // asked for all the same
    let mut sim = TrafficSim::new(TrafficConfig { density: 3.0, hour: Some(8.0), seed: 3, any_year: true, ..Default::default() });
    sim.hour = 8.0;
    spawn::fill(&mut sim, &mut net);
    assert!(sim.cars.iter().any(|c| matches!(c.seg, Seg::Lane(l) if old(&net, l.road))));
}

#[allow(clippy::too_many_arguments)]
fn town_run_at(era: &str, region: &str, kind: &str, pop: u32, seed: u64, density: f32, secs: f32, hour: f32) -> (usize, usize, u32, f32, u32, String) {
    let (mut net, places) = town_net(era, region, kind, pop, seed);
    let st = net.stats();
    let mut sim = TrafficSim::new(TrafficConfig { density, hour: Some(hour), seed: 7, any_year: true, ..Default::default() });
    sim.hour = hour;
    sim.stops = bus::round(&net, &places);
    spawn::fill(&mut sim, &mut net);
    let (mut dead, mut speed, mut n, mut text) = (0, 0.0, 0, String::new());
    let mut why: HashMap<String, f32> = HashMap::new();
    for _ in 0..(secs * 10.0) as usize {
        sim.step(&mut net, 0.1);
        speed += sim.stats.mean_speed_ms;
        n += 1;
        for c in sim.cars.iter().filter(|c| c.v < 0.5 && !matches!(c.state, CarState::Parked { .. })) {
            *why.entry(format!("{:?} {}", c.state, c.why).replace(|x: char| x.is_ascii_digit(), "")).or_insert(0.0f32) += 0.1;
        }
        if sim.stats.deadlocked > dead {
            dead = sim.stats.deadlocked;
            if text.is_empty() {
                text = ring(&sim, &net);
            }
        }
    }
    let mut w: Vec<_> = why.into_iter().collect();
    w.sort_by(|a, b| b.1.total_cmp(&a.1));
    println!("{region} {seed}: {}", w.iter().take(8).map(|(k, v)| format!("{k} {v:.0}")).collect::<Vec<_>>().join("; "));
    (sim.cars.len(), st.junctions as usize, dead as u32, speed / n as f32, sim.stats.trips_done as u32, text)
}

#[test]
#[ignore = "a survey: how modern towns flow in the morning"]
fn morning_survey() {
    use rayon::prelude::*;
    // (each town at six moments: which car gets stuck behind which is chance)
    let towns: Vec<(&str, u64, u32)> = ["north_america", "western_europe", "mediterranean"].into_iter().flat_map(|r| (1..8).flat_map(move |s| (0..6).map(move |k| (r, s, k)))).collect();
    let runs: Vec<_> = towns.par_iter().map(|&(region, seed, k)| (region, seed, k, town_run_at("modern", region, "town", 2700, seed, 1.0, 600.0, 7.5 + k as f32 * 5e-4))).collect();
    let (mut v, mut d, mut t) = (0.0, 0, 0);
    for (region, seed, k, (cars, _, dead, speed, trips, text)) in &runs {
        println!("{region} {seed}.{k}: {cars} cars, dead {dead}, {:.1} km/h, {trips} trips {}", speed * 3.6, text.replace('\n', " | "));
        v += speed * 3.6;
        d += dead;
        t += trips;
    }
    println!("SUM {:.2} km/h, {d} dead, {t} trips", v / runs.len() as f32);
}

/// Small old towns: slow narrow streets, junctions a few metres apart. Whole towns used to come to a stop here within a
/// quarter of an hour, with every car waiting for another.
#[test]
fn small_old_towns_keep_moving() {
    use rayon::prelude::*;
    let towns = [("medieval", "town", 2500, 1), ("medieval", "town", 2500, 2), ("medieval", "village", 600, 1), ("early_modern", "town", 2500, 3), ("industrial", "town", 2500, 2)];
    towns.par_iter().for_each(|&(era, kind, pop, seed)| {
        let (cars, junctions, dead, v, trips, text) = town_run(era, if era == "industrial" { "north_america" } else { "western_europe" }, kind, pop, seed, 1.0, 900.0);
        println!("{era} {kind} {seed}: {cars} cars, {junctions} junctions, dead {dead}, {:.1} km/h, {trips} trips", v * 3.6);
        assert!(dead as usize <= 2 + cars / 50, "{era} {kind} {seed}: {dead} of {cars} cars stand still:\n    {text}");
        assert!(trips as usize >= cars, "{era} {kind} {seed}: {trips} trips by {cars} cars in 15 minutes");
    });
}

#[test]
#[ignore = "a survey: prints how traffic flows in many small towns"]
fn small_towns_survey() {
    use rayon::prelude::*;
    let mut jobs = vec![];
    for era in ["modern", "industrial", "early_modern", "medieval"] {
        for (region, kind, pop) in [("western_europe", "village", 600), ("western_europe", "town", 2500), ("mediterranean", "town", 2500), ("north_america", "town", 2500)] {
            for seed in [1, 2, 3] {
                jobs.push((era, region, kind, pop, seed));
            }
        }
    }
    jobs.par_iter().for_each(|&(era, region, kind, pop, seed)| {
        let Ok((cars, junctions, dead, v, trips, text)) = std::panic::catch_unwind(|| town_run(era, region, kind, pop, seed, 1.0, 900.0)) else {
            println!("{era} {region} {kind} {seed}: FAILED");
            return;
        };
        println!("{era} {region} {kind} {seed}: {cars} cars, {junctions} junctions, dead {dead}, {:.1} km/h, {trips} trips\n    {text}", v * 3.6);
    });
}

/// Buses go round the stops: every stop is served again and again, the bus stands beside it, and says so while its
/// door is open.
#[test]
fn buses_go_round_the_stops() {
    let mut net = build(&[road(&[(0.0, 0.0), (300.0, 0.0)], "street"), road(&[(300.0, 0.0), (300.0, 300.0)], "street"), road(&[(300.0, 300.0), (0.0, 300.0)], "street"), road(&[(0.0, 300.0), (0.0, 0.0)], "street")]);
    let mut sim = TrafficSim::new(quiet());
    sim.hour = 8.0;
    let kerbs = [Vec2::new(150.0, 6.0), Vec2::new(294.0, 150.0), Vec2::new(150.0, 294.0), Vec2::new(150.0, 800.0)];
    sim.stops = bus::round(&net, &kerbs);
    assert_eq!(sim.stops.len(), 3, "a stop far from any road is left out");
    let mut stood = [0; 3];
    let mut was = [false; 3];
    for _ in 0..9000 {
        sim.step(&mut net, 0.1);
        let mut now = [false; 3];
        for c in sim.cars.iter().filter(|c| matches!(c.state, CarState::AtStop { .. })) {
            let k = c.bus.unwrap();
            assert!(c.pos.unwrap().distance(sim.stops[k].pos) < 14.0, "it stops at the stop: {:?}", c.pos);
            now[k] = true;
        }
        for k in 0..3 {
            stood[k] += (now[k] && !was[k]) as usize;
        }
        was = now;
    }
    println!("stood {stood:?}, {:?}", sim.cars.iter().map(|c| (c.body, c.why, c.v)).collect::<Vec<_>>());
    assert!(stood.iter().all(|n| *n >= 3), "every stop in 15 minutes: {stood:?}");
    assert!(sim.cars.iter().all(|c| c.body == BodyKind::Bus) && !sim.cars.is_empty() && sim.cars.len() <= 6);
    // at night there are none
    sim.hour = 2.0;
    for _ in 0..30 {
        sim.step(&mut net, 0.1);
    }
    assert!(sim.cars.is_empty());
}

/// A city of straight streets every 200 m, `half` of them to each side of the middle.
fn big_grid(half: i32) -> RoadNetwork {
    let r = half as f32 * 200.0;
    let mut roads = vec![];
    for k in -half..=half {
        let c = k as f32 * 200.0;
        let class = if k % 3 == 0 { "main" } else { "street" };
        roads.push(road(&[(c, -r - 60.0), (c, r + 60.0)], class));
        roads.push(road(&[(-r - 60.0, c), (r + 60.0, c)], class));
    }
    build(&roads)
}

/// In a big city the traffic is round the camera, as dense as the streets ask for, and goes with it.
#[test]
fn traffic_follows_the_camera_through_a_big_city() {
    let mut net = big_grid(12);
    assert!(net.stats().lane_km > BIG_NETWORK_M / 1000.0);
    let mut sim = TrafficSim::new(TrafficConfig { hour: Some(17.0), seed: 3, ..Default::default() });
    sim.focus = Some(Vec2::new(-1000.0, 0.0));
    spawn::fill(&mut sim, &mut net);
    assert!(sim.windowed());
    let around = |sim: &TrafficSim, p: Vec2, r: f32| sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving) && c.pos.is_some_and(|q| q.distance(p) < r)).count();
    for _ in 0..50 {
        sim.step(&mut net, 0.1);
    }
    let want = spawn::target_count(&sim, &net);
    let here = around(&sim, Vec2::new(-1000.0, 0.0), 1400.0);
    assert!(here as f32 > want * 0.8, "{here} of {want}");
    assert_eq!(around(&sim, Vec2::new(2000.0, 0.0), 1000.0), 0);
    // off to the other end: the streets there fill within a few seconds, the old ones are left
    sim.focus = Some(Vec2::new(1000.0, 200.0));
    for _ in 0..100 {
        sim.step(&mut net, 0.1);
    }
    let want = spawn::target_count(&sim, &net).min(sim.cfg.max_cars as f32);
    let there = around(&sim, Vec2::new(1000.0, 200.0), 1400.0);
    assert!(there as f32 > want * 0.8, "{there} of {want}");
    assert_eq!(around(&sim, Vec2::new(-2000.0, 0.0), 1000.0), 0);
    assert!(sim.cars.len() <= sim.cfg.max_cars * 2);
    // the small hours: the streets empty within a minute
    sim.cfg.hour = Some(2.0);
    sim.hour = 2.0;
    for _ in 0..600 {
        sim.step(&mut net, 0.1);
    }
    let want = spawn::target_count(&sim, &net);
    let there = sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving)).count();
    assert!((there as f32) < want * 1.5 + 60.0, "{there} of {want}");
}

/// Cars that go where the traffic divides instead of by the best way keep moving and keep apart.
#[test]
fn a_big_city_keeps_moving() {
    let mut net = big_grid(8);
    let mut sim = TrafficSim::new(TrafficConfig { hour: Some(8.0), seed: 5, ..Default::default() });
    sim.focus = Some(Vec2::ZERO);
    spawn::fill(&mut sim, &mut net);
    let (mut speed, mut n) = (0.0, 0);
    let mut hits = 0;
    for step in 0..1800 {
        sim.step(&mut net, 0.1);
        if step % 100 == 99 {
            hits += overlaps(&sim).len();
        }
        if step >= 900 {
            let v: Vec<f32> = sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving)).map(|c| c.v).collect();
            speed += v.iter().sum::<f32>() / v.len().max(1) as f32;
            n += 1;
        }
    }
    let kmh = speed / n as f32 * 3.6;
    let stuck = sim.cars.iter().filter(|c| c.stuck > 120.0).count();
    println!("{} cars, {kmh:.1} km/h, {stuck} stuck, {} trips, {:.2} ms a step", sim.cars.len(), sim.stats.trips_done, sim.stats.ms_step);
    assert!(sim.cars.len() > 400 && kmh > 8.0, "{} cars at {kmh:.1} km/h", sim.cars.len());
    assert!(stuck * 50 < sim.cars.len(), "{stuck} of {} stuck", sim.cars.len());
    assert!(sim.stats.trips_done > 100);
    assert!(hits <= 2, "{hits} overlaps");
}

/// On a road with two lanes each way, reached by a turn, a bus stands in the lane beside the pavement.
#[test]
fn buses_stop_in_the_kerb_lane() {
    let square = [(0.0, 0.0), (400.0, 0.0), (400.0, 400.0), (0.0, 400.0), (0.0, 0.0)];
    let mut sides: Vec<_> = square.windows(2).map(|w| road(w, "avenue")).collect();
    // (without a road across there is no way to turn round)
    sides.push(road(&[(0.0, 200.0), (400.0, 200.0)], "avenue"));
    let mut net = build(&sides);
    let mut sim = TrafficSim::new(TrafficConfig { density: 0.6, hour: Some(12.0), seed: 5, ..Default::default() });
    // inside and outside the square: the round takes left and right turns
    sim.stops = bus::round(&net, &[Vec2::new(100.0, 11.0), Vec2::new(389.0, 100.0), Vec2::new(300.0, 411.0), Vec2::new(-11.0, 300.0)]);
    assert_eq!(sim.stops.len(), 4);
    let mut served = std::collections::HashSet::new();
    for _ in 0..9000 {
        sim.step(&mut net, 0.1);
        for c in sim.cars.iter().filter(|c| matches!(c.state, CarState::AtStop { .. })) {
            let stop = sim.stops[c.bus.unwrap()];
            assert_eq!(c.seg, Seg::Lane(stop.lane), "in the lane beside the stop");
            assert_eq!(net.lane(stop.lane).unwrap().index, 0);
            served.insert(c.bus.unwrap());
        }
    }
    assert_eq!(served.len(), 4, "every stop is served");
}

/// Where the buses of planned towns are to stand, and where they do stand.
#[test]
#[ignore]
fn bus_stops_survey() {
    let mut bad = 0;
    for (kind, pop, seed) in [("town", 1500, 7u64), ("town", 3000, 1), ("town", 3000, 7), ("city", 8000, 3), ("town", 2000, 11)] {
        let (mut net, places) = town_net("modern", "north_america", kind, pop, seed);
        let mut sim = TrafficSim::new(TrafficConfig { density: 0.5, hour: Some(7.5), seed: 3, ..Default::default() });
        sim.stops = bus::round(&net, &places);
        println!("{kind} {pop} {seed}: {} places, {} stops", places.len(), sim.stops.len());
        for (k, s) in sim.stops.iter().enumerate() {
            let l = net.lane(s.lane).unwrap();
            let r = net.road(crate::roadnet::RoadId(s.lane.road)).unwrap();
            let (p, h) = net.lane_point(s.lane, s.s).unwrap();
            let v = s.pos - geom::xz(p);
            let side = v.dot(Vec2::new(-h.y, h.x));
            println!("  {k}: road {} lanes {} index {} len {:.0} s {:.0} ahead {:.1} side {side:.1} right {:?} half {:.1}", s.lane.road, r.lanes.len(), l.index, l.length, s.s, v.dot(h), l.right.is_some(), r.profile.kerbs(false).1);
        }
        let mut seen = std::collections::BTreeMap::<usize, String>::new();
        for _ in 0..6000 {
            sim.step(&mut net, 0.1);
            for c in sim.cars.iter().filter(|c| matches!(c.state, CarState::AtStop { .. })) {
                let (k, Some(p)) = (c.bus.unwrap(), c.pos) else { continue };
                let s = sim.stops[k];
                let v = s.pos - p;
                if c.seg != Seg::Lane(s.lane) || v.length() > 7.0 {
                    bad += 1;
                    println!("  off: stop {k} {:?} want {:?} by {:.1} m", c.seg, s.lane, v.length());
                }
                seen.insert(k, format!("{:?} want {:?} s {:.0}/{:.0} side {:.1} ahead {:.1}", c.seg, s.lane, c.s, s.s, v.dot(Vec2::new(-c.heading.y, c.heading.x)), v.dot(c.heading)));
            }
        }
        for (k, t) in seen {
            println!("  stood {k}: {t}");
        }
    }
    println!("bad {bad}");
}

/// A bus stands its time at a stop, and longer while people walk to its door, but not for ever.
#[test]
fn a_bus_waits_for_those_who_get_on() {
    let mut net = build(&[road(&[(0.0, 0.0), (300.0, 0.0)], "street"), road(&[(300.0, 0.0), (300.0, 300.0)], "street"), road(&[(300.0, 300.0), (0.0, 0.0)], "street")]);
    let mut stood = |people: bool| {
        let mut sim = TrafficSim::new(quiet());
        sim.hour = 8.0;
        // (a place of its own: other tests have buses too)
        sim.stops = bus::round(&net, &[Vec2::new(151.0, 6.0), Vec2::new(294.0, 151.0)]);
        let stops: Vec<Vec2> = sim.stops.iter().map(|s| s.pos).collect();
        let mut longest = 0.0f64;
        for _ in 0..600 {
            bus::boarding(if people { stops.clone() } else { vec![] });
            sim.step(&mut net, 0.1);
            longest = sim.cars.iter().filter_map(|c| bus::stood_s(&sim, c)).fold(longest, f64::max);
        }
        longest
    };
    let (usual, held) = (stood(false), stood(true));
    assert!((15.5..17.5).contains(&usual), "{usual} s");
    assert!((35.0..38.0).contains(&held), "{held} s");
}

/// Cars that queue behind a bus wait for it, so it does not wait for them.
#[test]
fn a_bus_goes_on_with_a_queue_behind_it() {
    let net = build(&[road(&[(0.0, 0.0), (300.0, 0.0)], "street")]);
    let mut sim = TrafficSim::new(quiet());
    let (l, s) = lane_at(&net, (150.0, 0.0), (1.0, 0.0));
    let b = spawn::new_car(&mut sim, Seg::Lane(l), s, Some(Personality::Calm));
    let mut behind = spawn::new_car(&mut sim, Seg::Lane(l), s - 9.0, Some(Personality::Calm));
    behind.v = 0.0;
    sim.cars = vec![b, behind];
    sim.build_occ(&net);
    assert!(bus::may_go(&sim, &net, &sim.cars[0]), "the queue behind it waits");
    sim.cars[1].v = 8.0;
    assert!(!bus::may_go(&sim, &net, &sim.cars[0]), "a car is coming");
}

/// A street has the cars of its year: upright ones in the 1920s, round ones until 1972, some of those in the 1980s,
/// none today.
#[test]
fn cars_are_of_their_streets_time() {
    let street = |a: (f32, f32), b: (f32, f32), year| RoadInput { year, ..road(&[a, b], "local") };
    let share = |year: Option<i32>, kind: BodyKind| {
        let roads: Vec<RoadInput> = (0..4).flat_map(|k| [((0.0, k as f32 * 120.0), (360.0, k as f32 * 120.0)), ((k as f32 * 120.0, 0.0), (k as f32 * 120.0, 360.0))]).map(|(a, b)| street(a, b, year)).collect();
        let (mut net, _) = RoadNetwork::from_inputs(&roads, Config::default(), &|_, _| 0.0);
        let mut sim = TrafficSim::new(TrafficConfig { density: 4.0, hour: Some(8.0), seed: 5, parked_share: 1.0, ..Default::default() });
        sim.hour = 8.0;
        spawn::fill(&mut sim, &mut net);
        assert!(sim.cars.len() > 20, "{}", sim.cars.len());
        for c in &sim.cars {
            assert_eq!((c.len, c.width), c.body.size());
        }
        sim.cars.iter().filter(|c| c.body == kind).count() as f32 / sim.cars.len() as f32
    };
    use BodyKind::{Classic, Delivery, Vintage};
    let (cars, vans) = (share(Some(1925), Vintage), share(Some(1925), Delivery));
    assert!((0.03..0.5).contains(&vans), "{vans}");
    assert_eq!((cars + vans, share(Some(1960), Classic), share(Some(1995), Classic), share(None, Classic)), (1.0, 1.0, 0.0, 0.0));
    let (last, mixed) = (share(Some(1947), Vintage) + share(Some(1947), Delivery), share(Some(1981), Classic));
    assert!((0.2..0.8).contains(&mixed) && (0.2..0.8).contains(&last), "{last} {mixed}");
}

/// Streets are white, black, grey and silver with a little blue and red; firms buy white vans.
#[test]
fn cars_wear_the_colours_of_a_real_street() {
    use super::spawn::paint_for;
    let shares = |kind: BodyKind| {
        let n = 1000;
        let (mut plain, mut white, mut pink) = (0, 0, 0);
        for k in 0..n {
            let c = paint_for(kind, (k as f32 + 0.5) / n as f32);
            let (lo, hi) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
            plain += (hi - lo < 0.04) as u32;
            white += (lo > 0.6) as u32;
            // red with blue in it and no green, bright enough to glow in the sun
            pink += (c[0] > 0.1 && c[2] > c[1] * 2.0 + 0.02) as u32;
        }
        (plain, white, pink)
    };
    let (plain, white, pink) = shares(BodyKind::Sedan);
    assert!((760..880).contains(&plain) && (240..340).contains(&white) && pink == 0, "{plain} {white} {pink}");
    let (plain, white, pink) = shares(BodyKind::Van);
    assert!(plain > 880 && white > 650 && pink == 0, "{plain} {white} {pink}");
}

/// Whoever stands outside the boxes along a car's way is nowhere on it: the quick look misses nobody.
#[test]
fn the_quick_look_ahead_misses_nobody() {
    let net = build(&[road(&[(-120.0, 0.0), (0.0, 0.0), (90.0, 70.0)], "local"), road(&[(0.0, -100.0), (0.0, 0.0), (0.0, 100.0)], "local")]);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let from = lane_at(&net, (-30.0, 0.0), (1.0, 0.0));
    let to = lane_at(&net, (60.0, 47.0), (0.8, 0.6));
    place(&mut sim, &net, from, 8.0, to, Personality::Normal);
    let path = driver::path_ahead(&sim, &net, 0, 80.0);
    assert!(path.len() >= 2);
    let near = driver::reach_ahead(&net, &path);
    let (mut found, mut spared) = (0, 0);
    for k in 0..200 * 200 {
        let q = Vec2::new((k % 200) as f32 * 1.5 - 150.0, (k / 200) as f32 * 1.5 - 150.0);
        let inside = near.iter().any(|(lo, hi)| q.cmpge(*lo).all() && q.cmple(*hi).all());
        let ahead = driver::project_ahead(&net, &path, q, &sim.cars[0]).is_some();
        assert!(inside || !ahead, "missed {q}");
        found += ahead as u32;
        spared += !inside as u32;
    }
    assert!(found > 100 && spared > 10_000, "found {found}, spared {spared}");
}

/// Counts who touches whom over some minutes: each pair once, with the first look at it.
fn touch_survey(sim: &mut TrafficSim, net: &mut RoadNetwork, secs: f32, show: usize) -> std::collections::BTreeMap<&'static str, usize> {
    let mut seen: std::collections::HashSet<(CarId, u32)> = Default::default();
    let mut n: std::collections::BTreeMap<&'static str, usize> = Default::default();
    let mut frames = 0;
    let steps = (secs / 0.1) as usize;
    for k in 0..steps {
        sim.step(net, 0.1);
        if k % 5 != 0 {
            continue;
        }
        let ts = sim.touching();
        frames += ts.len();
        for t in ts {
            if !seen.insert((t.a, t.b)) {
                continue;
            }
            let c = n.entry(t.kind).or_default();
            *c += 1;
            if *c <= show {
                println!("{:6.1} s {} deep {:.2} at {:.0},{:.0}", sim.t, t.kind, t.depth, t.at.x, t.at.y);
                for id in [t.a, t.b] {
                    if let Some(c) = sim.car(id) {
                        println!("      {} {:?} {} on {:?} s {:.1} lat {:.2}>{:.2} v {:.1} wait {:.0} ({}) {} conn {:?} got {:?}", id, c.body, state_name(&c.state), c.seg, c.s, c.lat, c.lat_target, c.v, c.wait, c.why, c.trace, c.conn, c.committed);
                    }
                }
            }
        }
    }
    println!("{} cars, {:.2} touching at a time, pairs in {secs} s: {n:?}", sim.cars.len(), frames as f32 / (steps as f32 / 5.0));
    n
}

/// Cars in a dense town centre keep out of each other: in their lanes, at junctions, and in and out of parking spaces.
#[test]
fn cars_do_not_touch() {
    let mut net = big_grid(3);
    let mut sim = TrafficSim::new(TrafficConfig { hour: Some(12.5), seed: 8, parking_trips: 0.8, ..Default::default() });
    spawn::fill(&mut sim, &mut net);
    let n = touch_survey(&mut sim, &mut net, 400.0, 3);
    let parked = sim.stats.parked_ok;
    let moving = sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving) && c.v > 1.0).count();
    println!("{parked} parked, {moving} moving, {} trips", sim.stats.trips_done);
    assert!(parked > 10 && moving > 40, "{parked} parked, {moving} moving");
    assert!(n.values().sum::<usize>() <= 3, "{n:?}");
}

/// A parked car comes out forwards and into its lane; one that finds the space behind taken backs into its own.
#[test]
fn in_and_out_of_a_tight_space() {
    let mut net = build(&[road(&[(-400.0, 0.0), (400.0, 0.0)], "street")]);
    let mut sim = TrafficSim::new(quiet());
    sim.ensure_index(&net);
    let mut row: Vec<ParkingSpace> = net.spaces_iter().filter(|s| s.lane.is_some_and(|l| l.lane == 0)).cloned().collect();
    row.sort_by(|a, b| a.lane_s.total_cmp(&b.lane_s));
    let k = row.iter().position(|s| s.lane_s > 200.0).unwrap();
    let (behind, mine, ahead) = (row[k - 1].id, row[k].clone(), row[k + 1].id);
    for sp in [behind, ahead] {
        let id = spawn::add_parked(&mut sim, &mut net, sp).unwrap();
        let i = sim.index_of(id).unwrap_or(sim.cars.len() - 1);
        sim.cars[i].state = CarState::Parked { until: 1e9 };
    }
    let s = bays::stop_for(&net, mine.id).unwrap();
    assert!(s > mine.lane_s + 10.0, "past it");
    let lane = mine.lane.unwrap();
    let car = place(&mut sim, &net, (lane, 60.0), 10.0, (lane, s), Personality::Normal);
    let i = sim.index_of(car).unwrap();
    sim.cars[i].dest = Dest::Space { space: mine.id, lane, s };
    sim.cars[i].space = Some(mine.id);
    net.occupy(mine.id, car as u64 | TRAFFIC_TAG);
    let mut last: Option<(Vec2, Vec2)> = None;
    let (mut parked, mut out) = (false, false);
    for _ in 0..1600 {
        sim.step(&mut net, 0.1);
        assert!(sim.touching().is_empty(), "{:?}", sim.touching());
        let Some(c) = sim.car(car) else { break };
        if let (Some((p, h)), Some(q)) = (last, c.pos) {
            assert!(p.distance(q) < 2.0, "jumped {:.1} m, {}", p.distance(q), state_name(&c.state));
            assert!(h.angle_to(c.heading).abs() < 0.25, "spun by {:.2}, {}", h.angle_to(c.heading), state_name(&c.state));
        }
        last = c.pos.map(|p| (p, c.heading));
        if matches!(c.state, CarState::Parked { .. }) && !parked {
            parked = true;
            assert!(c.pos.unwrap().distance(geom::xz(mine.pos)) < 0.3 && c.heading.dot(mine.heading) > 0.99);
            let i = sim.index_of(car).unwrap();
            sim.cars[i].state = CarState::Parked { until: 0.0 };
        } else if parked && c.state == CarState::Leaving {
            // (its trip is over then, and nobody has a new one for it)
            out |= c.maneuver.as_ref().is_some_and(|m| m.len - m.s < 1.0);
        }
    }
    assert!(parked && out, "parked {parked}, out again {out}");
}

/// The road network of a whole city, saved from the engine (AUTBOT_ROADS), driven by itself.
#[test]
#[ignore]
fn touch_survey_of_a_saved_city() {
    let v: std::collections::BTreeMap<String, RoadNetwork> = serde_json::from_slice(&std::fs::read(std::env::var("AUTBOT_ROADS").unwrap()).unwrap()).unwrap();
    let mut net = v.into_values().next().unwrap();
    net.rebuild_all();
    let lots: Vec<u32> = net.lots.iter().flatten().map(|l| l.id).collect();
    for id in lots {
        net.build_lot(id);
    }
    for hour in [8.4, 12.6] {
        let mut sim = TrafficSim::new(TrafficConfig { hour: Some(hour), seed: 5, ..Default::default() });
        sim.focus = Some(Vec2::new(480.0, 2400.0));
        spawn::fill(&mut sim, &mut net);
        println!("--- {hour} at the start: {}", sim.touching().len());
        touch_survey(&mut sim, &mut net, 300.0, 8);
        println!("    {} trips, {:.1} km/h, {} clamps", sim.stats.trips_done, sim.stats.mean_speed_ms * 3.6, sim.stats.hard_clamps);
    }
}

/// Do the avenues round the camera keep the cars they ask for, and get them when the clock is set to the evening?
#[test]
#[ignore = "a survey: needs AUTBOT_ROADS, the `roads` of a saved city's scene"]
fn cars_on_the_avenues_of_a_saved_city() {
    let v: std::collections::BTreeMap<String, RoadNetwork> = serde_json::from_slice(&std::fs::read(std::env::var("AUTBOT_ROADS").unwrap()).unwrap()).unwrap();
    let mut net = v.into_values().next().unwrap();
    net.rebuild_all();
    for at in [Vec2::new(300.0, 2300.0), Vec2::new(750.0, 2300.0), Vec2::new(300.0, 2900.0)] {
        let mut sim = TrafficSim::new(TrafficConfig { seed: 5, ..Default::default() });
        sim.hour = 12.6;
        sim.focus = Some(at);
        spawn::fill(&mut sim, &mut net);
        for k in 0..10 {
            if k == 5 {
                sim.hour = 17.2;
            }
            let (mut have, mut want, mut km, mut close, mut moving) = ([0; 2], [0.0; 2], [0.0; 2], 0, 0);
            for (l, len) in sim.index.lanes.clone() {
                let Some(x) = net.lane(l) else { continue };
                if geom::xz(x.points[x.points.len() / 2]).distance(at) > 450.0 {
                    continue;
                }
                let wide = (x.left.is_some() || x.right.is_some()) as usize;
                want[wide] += spawn::asked(&sim, &net, l);
                km[wide] += len / 1000.0;
                for c in sim.cars.iter().filter(|c| c.seg == Seg::Lane(l) && matches!(c.state, CarState::Driving)) {
                    have[wide] += 1;
                    close += (wide == 1 && c.pos.is_some_and(|p| p.distance(at) < 100.0)) as u32;
                    moving += (wide == 1 && c.v > 1.0) as u32;
                }
            }
            if k == 5 {
                sim.step(&mut net, 0.05);
            }
            println!("{at} {:.1} h after {:3} s: avenues {} cars, asked {:.0}, on {:.1} km ({moving} moving, {close} within 100 m); streets {}, asked {:.0}, on {:.1} km; all {} of {:.0}", sim.hour, k * 45, have[1], want[1], km[1], have[0], want[0], km[0], sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving)).count(), sim.stats.target);
            for _ in 0..(45.0 / 0.05) as usize {
                sim.step(&mut net, 0.05);
            }
        }
    }
}

/// How often are the four lanes ahead of somebody who stands in an avenue empty, and how many kerb spaces are taken?
#[test]
#[ignore = "a survey: needs AUTBOT_ROADS, the `roads` of a saved city's scene"]
fn view_along_the_avenues_of_a_saved_city() {
    let v: std::collections::BTreeMap<String, RoadNetwork> = serde_json::from_slice(&std::fs::read(std::env::var("AUTBOT_ROADS").unwrap()).unwrap()).unwrap();
    let mut net = v.into_values().next().unwrap();
    net.rebuild_all();
    let mut sim = TrafficSim::new(TrafficConfig { seed: 5, ..Default::default() });
    sim.hour = 17.4;
    let mid = Vec2::new(300.0, 2350.0);
    sim.focus = Some(mid);
    spawn::fill(&mut sim, &mut net);
    // where the picture judge stands: 35 m from a junction, in the middle of a street with two lanes each way
    let at = |net: &RoadNetwork, j: JunctionId| geom::xz(net.junction(j).unwrap().pos);
    let mut eyes: Vec<(Vec2, Vec2)> = vec![];
    for r in net.roads_iter().filter(|r| r.profile.lanes_fwd.min(r.profile.lanes_back) >= 2) {
        let (a, b) = (r.a, r.b);
        for (p, q) in [(at(&net, a), at(&net, b)), (at(&net, b), at(&net, a))] {
            if p.distance(mid) < 400.0 && p.distance(q) > 60.0 {
                let d = (q - p).normalize();
                eyes.push((p + d * 35.0, d));
            }
        }
    }
    let spaces: Vec<_> = net.spaces_iter().filter(|s| geom::xz(s.pos).distance(mid) < 400.0).map(|s| s.id).collect();
    let (mut looks, mut empty, mut seen, mut coming) = (0, 0, 0, 0);
    for k in 0..12000 {
        sim.step(&mut net, 0.05);
        if k > 2400 && k % 200 == 0 {
            for (p, d) in &eyes {
                let n = sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving)).filter_map(|c| c.pos).filter(|q| { let v = *q - *p; (3.0..55.0).contains(&v.dot(*d)) && v.perp_dot(*d).abs() < 9.0 }).count();
                coming += sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving) && c.heading.dot(*d) < -0.7).filter_map(|c| c.pos).filter(|q| { let v = *q - *p; (3.0..55.0).contains(&v.dot(*d)) && v.perp_dot(*d).abs() < 9.0 }).count();
                looks += 1;
                empty += (n == 0) as usize;
                seen += n;
            }
        }
        if k == 2400 || k == 11999 {
            let on: Vec<&Car> = sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving)).collect();
            println!("{:.1} km/h, {} of {} held up for over a minute, {} for over three", on.iter().map(|c| c.v).sum::<f32>() * 3.6 / on.len() as f32, on.iter().filter(|c| c.stuck > 60.0).count(), on.len(), on.iter().filter(|c| c.stuck > 180.0).count());
            println!("{} of {} kerb spaces within 400 m taken; {} cars, {} driving, all spaces {}", spaces.iter().filter(|s| net.occupancy.contains_key(s)).count(), spaces.len(), sim.cars.len(), sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving)).count(), sim.index.spaces.len());
        }
    }
    println!("{} views of 52 m of avenue: {:.0} % without a car, {:.1} cars in the mean, {:.1} of them coming", eyes.len(), 100.0 * empty as f32 / looks as f32, seen as f32 / looks as f32, coming as f32 / looks as f32);
}

/// Cars side by side at the kerb are never of the same body and colour, and the row is mixed like the traffic is.
#[test]
fn parked_neighbours_differ() {
    let (mut white, mut estates, mut all) = (0, 0, 0);
    for owner in 0..200 {
        let row: Vec<_> = (0..40).map(|idx| spawn::looks_of_space(SpaceId { owner, idx, lot: false })).collect();
        for w in row.windows(2) {
            assert!(w[0].0 != w[1].0, "two of the same make in a row: {:?}", w[0].0);
            assert!(w[0].1 != w[1].1 || [w[0].0, w[1].0].contains(&BodyKind::Van), "two of the same colour in a row");
        }
        white += row.iter().filter(|c| c.1[0] > 0.6 && c.0 != BodyKind::Van).count();
        estates += row.iter().filter(|c| c.0 == BodyKind::Estate).count();
        all += row.iter().filter(|c| c.0 != BodyKind::Van).count();
    }
    let (white, estates) = (white as f32 / all as f32, estates as f32 / 8000.0);
    println!("white {white:.2}, estates {estates:.2}");
    assert!((white - 0.255).abs() < 0.04 && (estates - 0.11).abs() < 0.03);
}

/// How far off is the place beside a car in the next lane, against the nearest point of that lane? (worst, share over 0.5 m)
fn off_beside(net: &RoadNetwork, beside: impl Fn(&Lane, f32, &Lane) -> f32) -> (f32, f32) {
    let (mut worst, mut far, mut all) = (0.0f32, 0, 0);
    for a in net.lanes_iter() {
        for b in [a.left, a.right, a.opposing].into_iter().flatten().filter_map(|b| net.lane(b)) {
            for k in 1..20 {
                let s = a.length * k as f32 / 20.0;
                let (p, _) = geom::at(&a.points, s);
                let (q, _) = geom::at(&b.points, beside(a, s, b));
                let off = (geom::xz(p).distance(geom::xz(q)).powi(2) - (a.offset - b.offset).powi(2)).max(0.0).sqrt();
                worst = worst.max(off);
                far += (off > 0.5) as usize;
                all += 1;
            }
        }
    }
    (worst, far as f32 / all as f32)
}

/// A car that changes lane on a winding road stays level with where it was.
#[test]
fn next_lane_is_level_on_a_winding_road() {
    let pts: Vec<(f32, f32)> = (0..60).map(|k| k as f32).map(|t| (t * 12.0, (t / 60.0).powi(2) * (t * 0.35).sin() * 60.0)).collect();
    let net = build(&[road(&pts, "main")]);
    let share = off_beside(&net, |a, s, b| if a.dir == b.dir { s * b.length / a.length } else { b.length - s * b.length / a.length });
    let now = off_beside(&net, |a, s, b| a.beside(s, b));
    println!("by the share of the length {share:?}, now {now:?}");
    assert!(now.0 < 1.0 && now.0 < share.0);
}

/// The same in a saved city.
#[test]
#[ignore = "a survey: needs AUTBOT_ROADS, the `roads` of a saved city's scene"]
fn next_lane_is_level_in_a_saved_city() {
    let v: std::collections::BTreeMap<String, RoadNetwork> = serde_json::from_slice(&std::fs::read(std::env::var("AUTBOT_ROADS").unwrap()).unwrap()).unwrap();
    let mut net = v.into_values().next().unwrap();
    net.rebuild_all();
    let unlike = net.lanes_iter().filter(|a| a.left.and_then(|b| net.lane(b)).is_some_and(|b| b.points.len() != a.points.len())).count();
    println!("by the share of the length {:?}, now {:?}; {unlike} pairs of lanes with other corners", off_beside(&net, |a, s, b| if a.dir == b.dir { s * b.length / a.length } else { b.length - s * b.length / a.length }), off_beside(&net, |a, s, b| a.beside(s, b)));
}
