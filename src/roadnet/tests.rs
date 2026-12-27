//! Road network tests (no GPU, no engine).

use super::geom::{self, xz};
use super::*;

fn flat(_: f32, _: f32) -> f32 {
    0.0
}

fn road(pts: &[(f32, f32)], class: &str) -> RoadInput {
    RoadInput { points: pts.iter().map(|p| vec![p.0, p.1]).collect(), class: Some(class.into()), ..Default::default() }
}

fn build(inputs: &[RoadInput]) -> RoadNetwork {
    RoadNetwork::from_inputs(inputs, Config::default(), &flat).0
}

fn intersections(n: &RoadNetwork) -> Vec<&Junction> {
    n.junctions_iter().filter(|j| j.legs.len() >= 3).collect()
}

/// A grid of streets, `k` x `k` junctions `step` apart (each street one polyline across).
fn grid(k: usize, step: f32, class: &str) -> Vec<RoadInput> {
    let span = (k - 1) as f32 * step;
    let mut v = vec![];
    for i in 0..k {
        let c = i as f32 * step;
        v.push(road(&[(-20.0, c), (span + 20.0, c)], class));
        v.push(road(&[(c, -20.0), (c, span + 20.0)], class));
    }
    v
}

#[test]
fn the_same_roads_give_the_same_network() {
    let inputs = grid(6, 90.0, "local");
    let key = |n: &RoadNetwork| n.roads_iter().map(|r| (r.a.0, r.b.0, r.length.to_bits())).collect::<Vec<_>>();
    let first = key(&build(&inputs));
    for _ in 0..4 {
        assert_eq!(first, key(&build(&inputs)));
    }
}

#[test]
fn skew_crossroads_keep_turns_smooth_and_poles_on_the_walk() {
    for left_hand in [false, true] {
        for angle in [18.0f32, 35.0, 90.0] {
            let (s, c) = angle.to_radians().sin_cos();
            let inputs = [road(&[(-140.0, 0.0), (140.0, 0.0)], "main"), road(&[(-125.0 * c, -125.0 * s), (48.0 * c, 48.0 * s)], "main")];
            let n = RoadNetwork::from_inputs(&inputs, Config { left_hand, ..Default::default() }, &flat).0;
            let heads = n.signal_heads();
            assert_eq!(heads.len(), 4);
            for (jid, k, p, _, _) in heads {
                let leg = &n.junction(jid).unwrap().legs[k];
                for r in n.roads_iter() {
                    let gap = geom::project(&r.centre, xz(p)).0 - r.profile.half_carriageway(left_hand);
                    assert!(gap > 0.07, "pole in carriageway at {angle} degrees");
                    if r.id == leg.road {
                        assert!(gap < r.profile.sidewalk_w);
                    }
                }
            }
            for c in &intersections(&n)[0].connectors {
                assert!(geom::max_kink(&c.points) < 40f32.to_radians(), "{angle}: {:?}", c.points);
                assert!(c.points[0].distance(*n.lane(c.from).unwrap().points.last().unwrap()) < 0.001);
                assert_eq!(*c.points.last().unwrap(), n.lane(c.to).unwrap().points[0]);
            }
        }
    }
}

#[test]
fn t_junction_connectors_and_control() {
    let n = build(&[road(&[(-200.0, 0.0), (200.0, 0.0)], "main"), road(&[(0.0, 0.0), (0.0, 200.0)], "street")]);
    let js = intersections(&n);
    assert_eq!(js.len(), 1, "one T junction");
    let j = js[0];
    assert_eq!(j.legs.len(), 3);
    assert_eq!(j.kind, Some(JunctionKind::Intersection));
    // main road 1+1 lanes, street 1+1: west: straight + right, east: straight + left, stem: left + right
    assert_eq!(j.connectors.len(), 6, "{:?}", j.connectors.iter().map(|c| (c.from, c.to, c.movement)).collect::<Vec<_>>());
    for c in &j.connectors {
        assert_ne!(c.from.road, c.to.road, "no U-turns at a T");
        assert_ne!(c.movement, Movement::UTurn);
        let (fl, tl) = (n.lane(c.from).unwrap(), n.lane(c.to).unwrap());
        assert_eq!(fl.to_junction, j.id, "connectors leave lanes arriving here");
        assert_eq!(tl.from_junction, j.id, "and enter lanes leaving here");
    }
    // the stem (heading north into the main road) turns left (west) and right (east)
    let street = j.legs.iter().find(|l| n.road(l.road).unwrap().profile.class == "street").unwrap();
    let stem: Vec<Movement> = j.connectors.iter().filter(|c| c.from.road == street.road.0).map(|c| c.movement).collect();
    assert!(stem.contains(&Movement::Left) && stem.contains(&Movement::Right), "{stem:?}");
    // traffic from the west turning into the street (south, +z) turns right
    let west_in = j.connectors.iter().filter(|c| c.from.road != street.road.0 && c.to.road == street.road.0).map(|c| (n.lane(c.from).unwrap().points[0].x < 0.0, c.movement)).collect::<Vec<_>>();
    assert!(west_in.contains(&(true, Movement::Right)) && west_in.contains(&(false, Movement::Left)), "{west_in:?}");
    // a main road and a street: stop sign on the street, priority on the main road
    assert_eq!(street.control, Control::Stop);
    assert!(j.legs.iter().filter(|l| l.road != street.road).all(|l| l.control == Control::None && l.major));
    // the turn from the stem gives way to straight traffic on the main road
    for c in j.connectors.iter().filter(|c| c.from.road == street.road.0) {
        for cf in &c.conflicts {
            let o = n.connector(cf.other).unwrap();
            if o.movement == Movement::Straight {
                assert!(cf.yields, "stem {:?} must yield to main straight", c.movement);
            }
        }
    }
    // stop lines on the street's arriving lane only
    let stops: Vec<&Lane> = n.lanes_iter().filter(|l| l.stop_line.is_some()).collect();
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0].id.road, street.road.0);
    assert!(n.check().ok, "{:?}", n.check().errors);
}

#[test]
fn every_lane_can_be_entered_and_left_where_roads_fork_or_widen() {
    let wide = |pts: &[(f32, f32)], class: &str, lanes: u32| RoadInput { lanes: Some(lanes), ..road(pts, class) };
    for left_hand in [false, true] {
        for lanes in [4, 6] {
            for angle in [15.0f32, 25.0, 50.0, 90.0, 120.0] {
                for class in ["street", "main", "motorway"] {
                    let end = |deg: f32| (200.0 * deg.to_radians().cos(), 200.0 * deg.to_radians().sin());
                    // a stem that forks into a wide road and a narrow one, on either side
                    for side in [-1.0, 1.0] {
                        let inputs = [road(&[(-200.0, 0.0), (0.0, 0.0)], "main"), wide(&[(0.0, 0.0), end(side * angle)], class, lanes), road(&[(0.0, 0.0), end(-side * 5.0)], "main")];
                        let n = RoadNetwork::from_inputs(&inputs, Config { left_hand, ..Default::default() }, &flat).0;
                        let rep = n.check();
                        assert!(rep.ok, "{class} {lanes} lanes at {angle} (left hand {left_hand}): {:?}", rep.errors);
                        for j in n.junctions_iter() {
                            if let Some(s) = &j.signal {
                                assert!(s.violations(j).is_empty(), "{:?}", s.violations(j));
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn four_way_signals_never_give_conflicting_greens() {
    for (a, b, lanes) in [("main", "main", None), ("avenue", "main", None), ("main", "street", Some(4))] {
        let mut r1 = road(&[(-200.0, 0.0), (200.0, 0.0)], a);
        r1.lanes = lanes;
        let n = build(&[r1, road(&[(0.0, -200.0), (0.0, 200.0)], b)]);
        let j = intersections(&n)[0];
        assert_eq!(j.control, Some(Control::Signal), "{a} x {b}");
        let ctl = j.signal.as_ref().unwrap();
        assert!(ctl.violations(j).is_empty(), "{:?}", ctl.violations(j));
        // every movement gets green at some point; no two protected greens conflict; nobody drives over a
        // crossing on a protected green while people walk on it
        let mut served = std::collections::HashSet::new();
        let mut t = 0.0;
        while t < ctl.cycle_s as f64 * 2.0 {
            let green: Vec<&Connector> = j.connectors.iter().filter(|c| n.signal_state(c.id, t) == SignalState::Green).collect();
            for c in j.connectors.iter().filter(|c| matches!(n.signal_state(c.id, t), SignalState::Green | SignalState::Permissive)) {
                served.insert(c.id);
            }
            for x in &green {
                for y in &green {
                    if x.id < y.id {
                        assert!(!x.conflicts.iter().any(|c| c.other == y.id), "{a}x{b} t={t}: protected {:?} {:?} and {:?} {:?} conflict", x.id, x.movement, y.id, y.movement);
                    }
                }
                for (cx, _) in &x.crossings {
                    assert_ne!(n.crossing_state(*cx, t), signals::WalkState::Walk, "t={t}: protected {:?} over a walking crossing", x.id);
                }
            }
            t += 0.5;
        }
        assert_eq!(served.len(), j.connectors.len(), "{a}x{b}: every movement is served");
        // people get to walk on every crossing
        for x in &j.crossings {
            let walks = (0..(ctl.cycle_s as i32 * 2)).any(|k| n.crossing_state(x.id, k as f64 * 0.5) == signals::WalkState::Walk);
            assert!(walks, "crossing {:?} never walks", x.id);
        }
        // four approaches x (left, straight, right) at least, no U-turns at signals
        assert!(j.connectors.len() >= 12);
        assert!(j.connectors.iter().all(|c| c.movement != Movement::UTurn));
    }
}

#[test]
fn split_phasing_and_roundabout() {
    // five legs: a roundabout by rule
    let mut v = vec![road(&[(-150.0, 0.0), (0.0, 0.0)], "main"), road(&[(0.0, 0.0), (150.0, 0.0)], "main"), road(&[(0.0, 0.0), (0.0, 150.0)], "main"), road(&[(0.0, 0.0), (-100.0, -100.0)], "main"), road(&[(0.0, 0.0), (100.0, -110.0)], "main")];
    let n = build(&v);
    let j = intersections(&n)[0];
    assert_eq!(j.kind, Some(JunctionKind::Roundabout));
    assert!(j.connectors.iter().all(|c| c.control == Control::Roundabout));
    // somebody always yields at each crossing point, and an entering car yields to one on the ring
    for c in &j.connectors {
        for cf in &c.conflicts {
            let o = n.connector(cf.other).unwrap();
            let back = o.conflicts.iter().find(|x| x.other == c.id).unwrap();
            assert_ne!(cf.yields, back.yields, "exactly one gives way");
        }
    }
    assert!(n.check().ok, "{:?}", n.check().errors);
    // the same junction forced to signals: split phases, still no conflicting greens
    v.truncate(5);
    let mut n = build(&v);
    let jid = intersections(&n)[0].id;
    n.set_signal(jid, Some(Control::Signal), None).unwrap();
    let j = n.junction(jid).unwrap();
    let ctl = j.signal.as_ref().unwrap();
    assert!(ctl.phases.len() >= 5);
    assert!(ctl.violations(j).is_empty(), "{:?}", ctl.violations(j));
}

#[test]
fn oneway_is_respected() {
    // a one-way street running north (from z=200 to the main road at z=0)
    let mut ow = road(&[(0.0, 200.0), (0.0, 0.0)], "street");
    ow.oneway = true;
    let n = build(&[road(&[(-200.0, 0.0), (200.0, 0.0)], "main"), ow]);
    let rid = n.roads_iter().find(|r| r.profile.class == "street").unwrap().id;
    let r = n.road(rid).unwrap();
    assert!(r.profile.oneway());
    assert!(r.lanes.iter().all(|l| l.dir == Dir::Forward));
    // nobody turns into it from the main road
    let j = intersections(&n)[0];
    assert!(j.connectors.iter().all(|c| c.to.road != rid.0), "no connector enters a one-way street against its flow");
    assert!(j.connectors.iter().any(|c| c.from.road == rid.0));
    // a route from the main road to the far end of the one-way street fails: it can only be left
    let res = n.route_points(Vec2::new(-150.0, 2.0), Vec2::new(0.0, 190.0), None, &RouteOptions::default());
    assert!(res.is_err(), "no way up a one-way street: {:?}", res.map(|r| r.lanes));
    // the validator reports the one-way's dead end
    let rep = n.check();
    assert!(rep.errors.iter().any(|e| e.contains("one-way")), "{:?}", rep.errors);
}

#[test]
fn routing_avoids_closures_and_emergency_passes() {
    let mut n = build(&grid(3, 150.0, "street"));
    assert!(n.check().ok, "{:?}", n.check().errors);
    let opt = RouteOptions::default();
    let from = Vec2::new(-10.0, 1.5);
    let to = Vec2::new(300.0, 300.0);
    let r0 = n.route_points(from, to, Some(Vec2::X), &opt).unwrap();
    assert!(r0.length > 500.0 && r0.length < 800.0, "{}", r0.length);
    // close the first road the route uses after the start
    let used: Vec<u32> = r0.lanes.iter().map(|l| l.road).collect();
    let victim = RoadId(*used.iter().find(|r| **r != used[0]).unwrap());
    n.close(ClosureTarget::Road(victim), None, false, "roadworks");
    let r1 = n.route_points(from, to, Some(Vec2::X), &opt).unwrap();
    assert!(r1.lanes.iter().all(|l| l.road != victim.0), "the route avoids the closed road");
    // connectors into a closed road are not offered
    for l in n.lanes_iter() {
        for c in n.next_connectors(l.id, 0.0) {
            assert_ne!(c.to.road, victim.0);
        }
    }
    // an emergency vehicle may use a road closed for roadworks
    let re = n.route_points(from, to, Some(Vec2::X), &RouteOptions { emergency: true, ..Default::default() }).unwrap();
    assert!(re.lanes.iter().any(|l| l.road == victim.0), "emergency ignores a non-physical closure");
    // a time window: closed only later, so the route now is the original
    n.reopen(None, Some(ClosureTarget::Road(victim)));
    n.close(ClosureTarget::Road(victim), Some([1000.0, 2000.0]), false, "event");
    let r2 = n.route_points(from, to, Some(Vec2::X), &opt).unwrap();
    assert!((r2.length - r0.length).abs() < 1.0);
    let r3 = n.route_points(from, to, Some(Vec2::X), &RouteOptions { depart: 1000.0, ..Default::default() }).unwrap();
    assert!(r3.lanes.iter().all(|l| l.road != victim.0));
    // a physical closure of one lane: the emergency vehicle drives against the flow in the opposing lane
    n.reopen(None, Some(ClosureTarget::Road(victim)));
    let lane = r0.lanes.iter().find(|l| l.road == victim.0).copied().unwrap();
    n.close(ClosureTarget::Lane(lane), None, true, "crash");
    let r4 = n.route_points(from, to, Some(Vec2::X), &RouteOptions { emergency: true, ..Default::default() }).unwrap();
    let contra = r4.steps.iter().any(|s| s.kind == route::StepKind::Contraflow);
    assert!(contra || r4.lanes.iter().all(|l| *l != lane), "past a physical closure: contraflow or around");
}

#[test]
fn emergency_route_runs_the_red_light() {
    let n = build(&[road(&[(-300.0, 0.0), (300.0, 0.0)], "main"), road(&[(0.0, -300.0), (0.0, 300.0)], "main")]);
    let j = intersections(&n)[0];
    // the straight movement eastwards
    let east = j.connectors.iter().find(|c| c.movement == Movement::Straight && n.lane(c.from).unwrap().points[0].x < -100.0).unwrap();
    let cycle = j.signal.as_ref().unwrap().cycle_s as f64;
    // leave so as to arrive at the start of its red (time from the start to the stop line ~ 270 m at 50 km/h)
    let from = Vec2::new(-280.0, 2.0);
    let probe = n.route_points(from, Vec2::new(280.0, 2.0), Some(Vec2::X), &RouteOptions { emergency: true, ..Default::default() }).unwrap();
    let arrive = probe.steps.iter().find(|s| s.connector == Some(east.id)).map(|s| s.arrive).unwrap();
    let mut depart = 0.0;
    let mut best = 0.0;
    let mut t = 0.0;
    while t < cycle {
        let w = n.signal_wait(east.id, arrive + t);
        if w > best {
            best = w;
            depart = t;
        }
        t += 0.5;
    }
    assert!(best > 10.0, "there is a long red");
    let normal = n.route_points(from, Vec2::new(280.0, 2.0), Some(Vec2::X), &RouteOptions { depart, ..Default::default() }).unwrap();
    let em = n.route_points(from, Vec2::new(280.0, 2.0), Some(Vec2::X), &RouteOptions { depart, emergency: true, ..Default::default() }).unwrap();
    assert_eq!(normal.red_lights_passed, 0);
    assert!(normal.signal_wait_s > 5.0 || normal.length > em.length + 50.0, "the car waits or goes round: {normal:?}");
    assert_eq!(em.red_lights_passed, 1, "the ambulance goes through on red");
    assert!(em.steps.iter().any(|s| s.passes_red && s.connector == Some(east.id)));
    assert!(em.time_s < normal.time_s);
}

#[test]
fn moving_a_junction_keeps_everything_connected() {
    let mut n = build(&grid(4, 120.0, "street"));
    let lanes_before = n.lanes_iter().count();
    let rep0 = n.check();
    assert!(rep0.ok, "{:?}", rep0.errors);
    assert_eq!(rep0.largest_component, lanes_before, "a grid is strongly connected");
    let total_j = n.junctions_iter().count();
    // an interior junction (120, 120)
    let j = n.junctions_iter().min_by(|a, b| xz(a.pos).distance(Vec2::new(120.0, 120.0)).total_cmp(&xz(b.pos).distance(Vec2::new(120.0, 120.0)))).unwrap().id;
    let rb = n.move_junction(j, Vec2::new(135.0, 108.0), None).unwrap();
    assert!(rb.junctions.len() <= 5 && rb.junctions.len() < total_j, "incremental: {} of {total_j} junctions", rb.junctions.len());
    assert!(rb.roads.len() < n.roads_iter().count());
    assert!((xz(n.junction(j).unwrap().pos) - Vec2::new(135.0, 108.0)).length() < 0.01);
    // roads end at the moved junction
    for r in n.roads_iter().filter(|r| r.a == j || r.b == j) {
        let end = if r.a == j { r.centre[0] } else { *r.centre.last().unwrap() };
        assert!(xz(end).distance(Vec2::new(135.0, 108.0)) < 0.01);
    }
    let rep = n.check();
    assert!(rep.ok, "{:?}", rep.errors);
    assert_eq!(rep.largest_component, n.lanes_iter().count(), "still strongly connected");
    // connectors start where their lanes end
    for c in n.connectors_iter() {
        let l = n.lane(c.from).unwrap();
        let p = geom::at(&l.points, c.from_s).0;
        assert!(p.distance(c.points[0]) < 0.05, "connector {:?} starts off its lane", c.id);
        let t = n.lane(c.to).unwrap();
        assert!(geom::at(&t.points, c.to_s).0.distance(*c.points.last().unwrap()) < 0.05);
    }
    // the same as a rebuild from scratch
    let mut fresh = n.clone();
    fresh.rebuild_all();
    assert_eq!(serde_json::to_string(&fresh.stats()).unwrap(), serde_json::to_string(&n.stats()).unwrap());
    // add a diagonal road between two junctions and remove it again
    let ja = n.junctions_iter().min_by(|a, b| xz(a.pos).length().total_cmp(&xz(b.pos).length())).unwrap().id;
    let (rid, rb2) = n.add_road(edit::End::Junction(ja), edit::End::Junction(j), &[], &road(&[], "street"), &flat).unwrap();
    assert!(rb2.junctions.len() < total_j);
    assert!(n.check().ok, "{:?}", n.check().errors);
    n.remove_road(rid).unwrap();
    assert!(n.check().ok, "{:?}", n.check().errors);
    // a new junction in the middle of a road
    let (nj, _) = n.create_intersection(Vec2::new(60.0, 0.5), None).unwrap();
    assert_eq!(n.junction(nj).unwrap().legs.len(), 2);
    let (_, _) = n.add_road(edit::End::Junction(nj), edit::End::Point(Vec3::new(60.0, 0.0, -80.0)), &[], &road(&[], "street"), &flat).unwrap();
    assert_eq!(n.junction(nj).unwrap().legs.len(), 3);
    let rep = n.check();
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
}

#[test]
fn ramps_merge_into_the_kerb_lane() {
    let n = build(&[road(&[(-600.0, 0.0), (600.0, 0.0)], "highway"), road(&[(0.0, 0.0), (0.0, 300.0)], "street")]);
    let j = intersections(&n)[0];
    assert_eq!(j.kind, Some(JunctionKind::Interchange));
    let hw: Vec<RoadId> = j.legs.iter().filter(|l| l.rank >= 4).map(|l| l.road).collect();
    assert_eq!(hw.len(), 2);
    let on: Vec<&Connector> = j.connectors.iter().filter(|c| c.movement == Movement::Merge).collect();
    let off: Vec<&Connector> = j.connectors.iter().filter(|c| c.movement == Movement::Diverge).collect();
    assert_eq!(on.len(), 2, "an on-ramp to each direction");
    assert_eq!(off.len(), 2, "an off-ramp from each direction");
    for c in &on {
        let to = n.lane(c.to).unwrap();
        assert!(hw.contains(&RoadId(c.to.road)));
        assert_eq!(to.index, 0, "on-ramps merge into the kerb (right) lane");
        assert!(c.to_s > 100.0, "through an acceleration lane: {}", c.to_s);
        assert!(c.grade_separated && c.ramp_point.is_some());
        // the merge comes in from the kerb side (right of travel in right-hand traffic)
        let (p, t) = geom::at(&to.points, c.to_s * 0.5);
        let q = geom::project(&c.points, xz(p)).2;
        assert!(xz(q - p).dot(geom::right(t)) > 1.0, "the acceleration lane runs on the right");
        assert_eq!(c.control, Control::Yield);
    }
    for c in &off {
        let from = n.lane(c.from).unwrap();
        assert_eq!(from.index, 0, "off-ramps leave from the kerb lane");
        assert!(c.from_s < from.length - 100.0, "from a deceleration lane");
    }
    // no at-grade turn from the highway
    for c in j.connectors.iter().filter(|c| hw.contains(&RoadId(c.from.road))) {
        assert!(matches!(c.movement, Movement::Straight | Movement::Diverge), "{:?}", c.movement);
    }
    // highway straight traffic does not conflict with ramps
    for c in j.connectors.iter().filter(|c| c.movement == Movement::Straight && hw.contains(&RoadId(c.from.road))) {
        assert!(c.conflicts.iter().all(|cf| cf.kind == ConflictKind::Merge), "{:?}", c.conflicts.iter().map(|x| x.kind).collect::<Vec<_>>());
    }
    // the network is connected and you can get on and off
    let rep = n.check();
    assert!(rep.ok, "{:?}", rep.errors);
    let r = n.route_points(Vec2::new(-2.0, 280.0), Vec2::new(500.0, 3.0), None, &RouteOptions::default()).unwrap();
    assert!(r.steps.iter().any(|s| s.connector.map(|c| n.connector(c).unwrap().movement == Movement::Merge).unwrap_or(false)));
}

#[test]
fn bridges_and_tunnels_on_lanes_and_grade_separation() {
    let mut a = road(&[(-200.0, 0.0), (200.0, 0.0)], "main");
    a.bridges = vec![[170.0, 230.0]];
    let n = build(&[a, road(&[(0.0, -200.0), (0.0, 200.0)], "street")]);
    // the street passes under the bridge: no junction
    assert!(intersections(&n).is_empty(), "a bridge crosses without a junction");
    let r = n.roads_iter().find(|r| r.profile.class == "main").unwrap();
    assert!(r.lanes.iter().all(|l| l.structures.iter().any(|s| s.0 == StructureKind::Bridge && s.2 - s.1 > 50.0)));
}

fn lane_overlaps(n: &RoadNetwork, s: &ParkingSpace) -> bool {
    for l in n.lanes_iter() {
        for w in l.points.windows(2) {
            let (a, b) = (xz(w[0]), xz(w[1]));
            let len = a.distance(b);
            if len < 0.01 || a.distance(xz(s.pos)) > 60.0 {
                continue;
            }
            if geom::obb_overlap(xz(s.pos), s.heading, Vec2::new(s.length * 0.5, s.width * 0.5), (a + b) * 0.5, (b - a) / len, Vec2::new(len * 0.5, l.width * 0.5)) {
                return true;
            }
        }
    }
    false
}

#[test]
fn parking_spaces_clear_of_lanes_and_each_other() {
    let mut n = build(&grid(3, 160.0, "street"));
    let kerb: usize = n.roads_iter().map(|r| r.parking.len()).sum();
    assert!(kerb > 50, "streets have kerbside bays: {kerb}");
    // a lot beside the first street, angled and perpendicular
    let a = n.add_lot(Vec3::new(80.0, 0.0, -30.0), Vec2::new(60.0, 34.0), 0.0, SpaceKind::Perpendicular, "shop", vec![]);
    let b = n.add_lot(Vec3::new(240.0, 0.0, 80.0), Vec2::new(50.0, 40.0), 90.0, SpaceKind::Angled, "office", vec![]);
    for id in [a, b] {
        let lot = n.lots[id as usize].as_ref().unwrap();
        assert!(lot.spaces.len() > 10, "lot {id}: {}", lot.spaces.len());
        assert!(lot.entry_lane.is_some() && lot.entry.len() > 2);
    }
    for s in n.spaces_iter() {
        assert!(!lane_overlaps(&n, s), "space {:?} overlaps a lane", s.id);
        assert!(s.lane.is_some() && s.entry.len() >= 2);
        let l = n.lane(s.lane.unwrap()).unwrap();
        assert!(geom::at(&l.points, s.lane_s).0.distance(s.entry[0]) < 0.5, "entry starts on its lane");
    }
    let rep = n.check();
    if rep.parking_overlaps > 0 {
        let sp: Vec<&ParkingSpace> = n.spaces_iter().collect();
        for (k, a) in sp.iter().enumerate() {
            for b in &sp[k + 1..] {
                if geom::obb_overlap(xz(a.pos), a.heading, Vec2::new(a.length * 0.5, a.width * 0.5), xz(b.pos), b.heading, Vec2::new(b.length * 0.5, b.width * 0.5)) {
                    println!("overlap {:?} {:?} at {} {}", a.id, b.id, a.pos, b.pos);
                }
            }
        }
    }
    assert_eq!(rep.parking_overlaps, 0);
    // occupancy
    let sid = n.spaces_iter().next().unwrap().id;
    assert!(n.occupy(sid, 7));
    assert!(!n.occupy(sid, 8));
    assert!(n.parking_near(xz(n.space(sid).unwrap().pos), 1.0)[0].1);
    n.vacate(sid);
    // a lot over a road loses the bays on the road
    let c = n.add_lot(Vec3::new(160.0, 0.0, 0.0), Vec2::new(60.0, 40.0), 0.0, SpaceKind::Perpendicular, "over the road", vec![]);
    let lot = n.lots[c as usize].as_ref().unwrap();
    for s in &lot.spaces {
        assert!(!lane_overlaps(&n, s));
    }
}

#[test]
fn signals_actuated_and_green_wave() {
    let mut n = build(&[road(&[(-500.0, 0.0), (500.0, 0.0)], "main"), road(&[(-200.0, -200.0), (-200.0, 200.0)], "main"), road(&[(100.0, -200.0), (100.0, 200.0)], "main")]);
    let sig: Vec<JunctionId> = n.junctions_iter().filter(|j| j.signal.is_some()).map(|j| j.id).collect();
    assert_eq!(sig.len(), 2);
    let offs = n.green_wave(&sig, 50.0 / 3.6).unwrap();
    assert_eq!(offs.len(), 2);
    let c0 = n.junction(sig[0]).unwrap().signal.as_ref().unwrap().cycle_s;
    let c1 = n.junction(sig[1]).unwrap().signal.as_ref().unwrap().cycle_s;
    assert!((c0 - c1).abs() < 0.5, "a common cycle: {c0} {c1}");
    // actuated: with calls only for one phase it stays green; a call for another switches it
    let j = sig[0];
    n.set_signal(j, None, Some(signals::SignalConfig { mode: SignalMode::Actuated, ..Default::default() })).unwrap();
    let jn = n.junction(j).unwrap();
    let ctl = jn.signal.as_ref().unwrap();
    let p0 = ctl.phases[0].movements.iter().find(|m| m.1).unwrap().0;
    let p1 = ctl.phases.iter().skip(1).find_map(|p| p.movements.iter().find(|m| m.1 && !ctl.phases[0].movements.iter().any(|x| x.0 == m.0))).unwrap().0;
    let (c_a, c_b) = (ConnectorId { junction: j.0, idx: p0 }, ConnectorId { junction: j.0, idx: p1 });
    for k in 0..200 {
        let t = k as f64 * 0.5;
        n.detector_call(c_a, t);
        n.update_signals(t);
    }
    assert_eq!(n.signal_state(c_a, 100.0), SignalState::Green, "rests in the called phase");
    assert_eq!(n.signal_state(c_b, 100.0), SignalState::Red);
    n.detector_call(c_b, 100.0);
    let mut switched = false;
    for k in 0..240 {
        let t = 100.0 + k as f64 * 0.5;
        n.update_signals(t);
        if matches!(n.signal_state(c_b, t), SignalState::Green | SignalState::Permissive) {
            switched = true;
            break;
        }
    }
    assert!(switched, "a waiting car gets its green");
}

#[test]
fn markings_and_walk_graph() {
    let n = build(&[road(&[(-200.0, 0.0), (200.0, 0.0)], "main"), road(&[(0.0, -200.0), (0.0, 200.0)], "main")]);
    let mut tris = 0;
    for r in n.roads_iter() {
        let m = n.road_markings(r.id, true);
        assert_eq!(m.tris.len(), m.paint.len());
        tris += m.tris.len();
        let spec = draw::MarkSpec::from(&m, Vec3::ZERO);
        let mesh = draw::mark_mesh(&spec);
        assert_eq!(mesh.indices.len(), m.tris.len() * 3);
    }
    assert!(tris > 200, "lines, stop lines, crossings and arrows: {tris}");
    assert_eq!(n.signal_heads().len(), 4);
    // sidewalks, corners and crossings make one walking network
    let g = n.walk_graph();
    assert!(g.edges.iter().filter(|e| e.kind == "crossing").count() >= 4);
    assert_eq!(g.components(), 1, "one walking network");
    assert!(!n.nav_footpaths().is_empty());
}

#[test]
fn saved_and_loaded() {
    let mut n = build(&grid(3, 140.0, "street"));
    let j = intersections(&n)[0].id;
    n.set_signal(j, Some(Control::Signal), Some(signals::SignalConfig { cycle_s: Some(80.0), ..Default::default() })).unwrap();
    n.close(ClosureTarget::Road(RoadId(0)), Some([5.0, 50.0]), true, "test");
    n.add_lot(Vec3::new(70.0, 0.0, -30.0), Vec2::new(40.0, 30.0), 0.0, SpaceKind::Perpendicular, "lot", vec![]);
    let s = serde_json::to_string(&n).unwrap();
    let mut back: RoadNetwork = serde_json::from_str(&s).unwrap();
    back.rebuild_all();
    for id in 0..back.lots.len() as u32 {
        back.build_lot(id);
    }
    assert_eq!(serde_json::to_string(&back.stats()).unwrap(), serde_json::to_string(&n.stats()).unwrap());
    assert!((back.junction(j).unwrap().signal.as_ref().unwrap().cycle_s - 80.0).abs() < 0.5);
    assert!(s.len() < 400_000, "derived data is not saved: {} bytes", s.len());
}

#[test]
fn settlement_plan_gives_a_connected_network() {
    use crate::architect::settlement::{generate, Options};
    use crate::architect::terrain::{Flat, Ground};
    use crate::architect::{Library, Profile as AP};
    let lib = Library::get();
    for (era, region, wealth, kind, pop) in [("modern", "north_america", "middle", "town", Some(8000)), ("modern", "western_europe", "middle", "city", None), ("medieval", "western_europe", "middle", "village", None)] {
        let rs = lib.resolve(&AP { era: era.into(), region: region.into(), wealth: wealth.into(), settlement: kind.into(), year: crate::architect::epoch::year_in(era), technology: 10.0, overrides: serde_json::Value::Null }).unwrap();
        let g = Flat { h: 60.0, water: 40.0 };
        let plan = generate(&g, &rs, &Options { population: pop, seed: 4, max_buildings: 600, ..Default::default() });
        let t0 = std::time::Instant::now();
        let (inputs, lots, cfg) = tools::from_settlement(&plan, "test");
        let (mut n, rep) = RoadNetwork::from_inputs(&inputs, cfg, &|x, z| g.height(x, z));
        let nl = lots.len();
        if n.config.parking {
            for l in lots {
                n.add_lot(l.centre, l.size, l.angle_deg, SpaceKind::Perpendicular, "car park", l.keepout);
            }
        }
        let ms = t0.elapsed().as_secs_f32() * 1000.0;
        let st = n.stats();
        let chk = n.check();
        for c in n.connectors_iter().filter(|c| c.movement != Movement::UTurn) {
            assert!(geom::max_kink(&c.points) < 100f32.to_radians(), "{kind}: {:?}", c.id);
        }
        println!(
            "{era}/{region}/{kind}: {} plan roads -> {} roads, {} junctions ({} intersections), {} lanes ({} km), {} connectors, {} conflicts, {} signals, {} stop, {} yield, {} roundabouts, {} interchanges, {} crossings, {} parking spaces ({} lots of {nl}), build {ms:.0} ms; check: {} errors, {} warnings, largest component {}/{} lanes, walk pieces {}; dups dropped {}, grade separated {}",
            plan.roads.len(), st.roads, st.junctions, st.intersections, st.lanes, st.lane_km, st.connectors, st.conflicts, st.signals, st.stop_controlled, st.yield_controlled, st.roundabouts, st.interchanges, st.crossings, st.parking_spaces, st.lots, chk.errors.len(), chk.warnings.len(), chk.largest_component, chk.lanes, chk.walk_components, rep.duplicates_dropped, rep.grade_separated
        );
        for e in chk.errors.iter().take(8) {
            println!("  error: {e}");
        }
        for w in chk.warnings.iter().take(12) {
            println!("  warning: {w}");
        }
        if std::env::var_os("RN_DEBUG").is_some() {
            for (k, c) in n.lane_components().iter().enumerate() {
                let roads: std::collections::BTreeSet<u32> = c.iter().map(|l| l.road).collect();
                println!("  component {k}: {} lanes, roads {:?}", c.len(), roads);
            }
            for r in n.roads_iter() {
                println!("  road {} {} {} a={} ({:?}) b={} ({:?}) len {:.0} {:?}..{:?}", r.id.0, r.name, r.profile.class, r.a.0, n.junction(r.a).unwrap().kind, r.b.0, n.junction(r.b).unwrap().kind, r.length, geom::v3(r.centre[0]), geom::v3(*r.centre.last().unwrap()));
            }
            for j in n.junctions_iter() {
                println!("  junction {} {:?} conns {} banned {:?}", j.id.0, j.kind, j.connectors.len(), j.banned.iter().map(|b| (b.from.0, b.to.0, b.movement, b.reason.clone())).collect::<Vec<_>>());
            }
            for r in plan.roads.iter() {
                println!("  plan road {} {} lanes {} w {} {:?}..{:?}", r.id, r.class, r.lanes, r.width_m, r.points[0], r.points.last().unwrap());
            }
        }
        // (the village: four streets round the market and three roads in)
        assert!(st.lanes >= 14 && st.intersections >= 3, "{era}: a real network");
        assert_eq!(chk.signal_violations, 0);
        assert_eq!(chk.parking_overlaps, 0);
        // fully connected: every lane can reach every other (dead-end streets turn round)
        assert!(chk.largest_component as f32 >= chk.lanes as f32 * 0.98, "{era}/{kind}: largest strongly connected part {} of {} lanes; errors {:?}", chk.largest_component, chk.lanes, chk.errors.iter().take(5).collect::<Vec<_>>());
        if era == "medieval" {
            assert_eq!(st.signals, 0, "no traffic lights in a medieval village");
            assert_eq!(st.parking_spaces, 0);
        } else {
            assert!(st.crossings > 0);
        }
        for s in n.spaces_iter() {
            assert!(!lane_overlaps(&n, s), "{era}: space {:?} overlaps a lane", s.id);
        }
        assert!(ms < 20_000.0);
    }
}

#[test]
fn road_paint_uses_site_metres_and_a_dedicated_material() {
    let spec = draw::MarkSpec { origin: [10.0, 5.0, -8.0], v: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 2.0]], c: vec![1] };
    let mesh = draw::mark_mesh(&spec);
    assert_ne!(draw::M_MARK, crate::pbr::M_PBR);
    assert_eq!(mesh.vertices.len(), 3);
    for v in mesh.vertices {
        assert_eq!(v.flags & 255, draw::M_MARK);
        assert_eq!(v.uv, [v.pos[0] + 10.0, v.pos[2] - 8.0]);
    }
}

/// The entity shader carries the road paint material (`M_MARK`): it must still parse and validate, built the
/// way renderer::module builds it (CPU only, the same naga front end the renderer uses).
#[test]
fn entity_shader_with_road_paint_validates() {
    use wgpu::naga;
    let src = crate::renderer::ENTITY_WGSL;
    assert!(src.contains(&format!("const M_MARK: u32 = {}u;", draw::M_MARK)));
    let full = format!("{}\n{}\n{}\n{}", include_str!("../../shaders/common.wgsl"), include_str!("../../shaders/planet.wgsl"), include_str!("../../shaders/lighting.wgsl"), src);
    let module = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("entity.wgsl: {}", e.emit_to_string(&full)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("entity.wgsl: {}", e.emit_to_string(&full)));
}

/// Lanes of a planned town that no car can get into or out of, and the ends of its streets that stop just short of
/// another street.
fn cut_off(plan: &crate::architect::settlement::SettlementPlan, g: &dyn crate::architect::terrain::Ground) -> (Vec<String>, Vec<String>) {
    let (inputs, _, cfg) = tools::from_settlement(plan, "test");
    let (n, _) = RoadNetwork::from_inputs(&inputs, cfg, &|x, z| g.height(x, z));
    let mut parts = n.lane_components();
    parts.sort_by_key(|c| std::cmp::Reverse(c.len()));
    let out: Vec<String> = parts
        .iter()
        .skip(1)
        .map(|c| {
            let names: std::collections::BTreeSet<&str> = c.iter().filter_map(|l| n.road(RoadId(l.road))).map(|r| r.name.as_str()).collect();
            format!("{} lanes cut off: {names:?}", c.len())
        })
        .collect();
    if plan.pattern == "cluster" {
        return (out, vec![]); // footpaths between huts
    }
    let mut short = vec![];
    let lines: Vec<Vec<Vec2>> = plan.roads.iter().map(|r| r.points.iter().map(|p| Vec2::new(p[0], p[2])).collect()).collect();
    for (k, l) in lines.iter().enumerate() {
        for p in [l[0], l[l.len() - 1]] {
            let d = lines.iter().enumerate().filter(|(o, _)| *o != k).map(|(_, o)| crate::architect::geom::dist_point_poly(p, o).0).fold(f32::MAX, f32::min);
            if (2.0..12.0).contains(&d) {
                short.push(format!("road {} stops {d:.1} m short of another at {p}", plan.roads[k].id));
            }
        }
    }
    (out, short)
}

/// Every street of every test town can be driven to from every other.
#[test]
fn towns_have_no_cut_off_streets() {
    use crate::architect::settlement::{generate, Options};
    use crate::architect::terrain::{Flat, Valley};
    use crate::architect::{epoch, Library, Profile as AP};
    let (mut bad, mut short) = (vec![], vec![]);
    for (era, region, kind, pop) in [
        ("medieval", "western_europe", "village", 450),
        ("medieval", "western_europe", "town", 2500),
        ("medieval", "middle_east", "town", 2500),
        ("ancient", "mediterranean", "town", 2500),
        ("early_modern", "east_asia", "town", 1200),
        ("early_modern", "western_europe", "town", 3000),
        ("industrial", "western_europe", "town", 3000),
        ("modern", "western_europe", "town", 4000),
        ("modern", "north_america", "suburb", 2500),
        ("medieval", "south_asia", "town", 2000),
        ("medieval", "sub_saharan_africa", "village", 600),
    ] {
        let rs = Library::get().resolve(&AP { era: era.into(), region: region.into(), wealth: "middle".into(), settlement: kind.into(), year: epoch::year_in(era), technology: 10.0, overrides: serde_json::Value::Null }).unwrap();
        for seed in [3, 7] {
            let plan = generate(&Valley { seed: 3, relief: 25.0 }, &rs, &Options { population: Some(pop), seed, ..Default::default() });
            let (cut, gaps) = cut_off(&plan, &Flat { h: 60.0, water: 40.0 });
            bad.extend(cut.into_iter().map(|m| format!("{era} {region} {kind} {seed}: {m}")));
            short.extend(gaps.into_iter().map(|m| format!("{era} {region} {kind} {seed}: {m}")));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
    assert!(short.len() <= 2, "{short:#?}");
}

/// The road of a town's airfield goes from its door to the streets, round the building and the runway, and a stream that
/// crosses a street on the way does not cut the town in two.
#[test]
fn airfields_of_towns_are_on_the_road_network() {
    use crate::architect::settlement::{generate, Options};
    use crate::architect::terrain::{Coast, Flat, Ground, Valley};
    use crate::architect::{geom, Library, Profile as AP};
    let airstrip = serde_json::json!({"landmarks": [{"building": "airstrip", "min_population": 100, "chance": 1.0, "placement": "outside", "max": 1}]});
    let mut bad = vec![];
    for (land, find_site) in [(&Coast { seed: 3, relief: 25.0 } as &dyn Ground, true), (&Valley { seed: 3, relief: 25.0 }, false)] {
        for (region, seed) in [("western_europe", 6), ("north_america", 3), ("north_america", 8)] {
            let rs = Library::get().resolve(&AP { region: region.into(), settlement: "suburb".into(), overrides: airstrip.clone(), ..Default::default() }).unwrap();
            let plan = generate(land, &rs, &Options { population: Some(2500), seed, find_site, ..Default::default() });
            let at = format!("{region} {seed} find_site {find_site}");
            bad.extend(cut_off(&plan, &Flat { h: 60.0, water: 40.0 }).0.into_iter().map(|m| format!("{at}: {m}")));
            let Some(field) = plan.buildings.iter().find(|b| b.building == "airstrip") else {
                bad.push(format!("{at}: no airstrip: {:?}", plan.notes));
                continue;
            };
            let Some(way) = plan.roads.iter().find(|r| r.role == "airport_access") else {
                bad.push(format!("{at}: no road to the airstrip"));
                continue;
            };
            let line = way.xz();
            let gap = geom::dist_point_poly(Vec2::from(field.door), &line).0;
            if gap > way.width_m * 0.5 + 8.0 {
                bad.push(format!("{at}: the road stops {gap:.0} m from the door"));
            }
            let runway = plan.features.iter().find(|f| f.kind == "runway").unwrap();
            let strip = geom::Obb { c: Vec2::new(runway.pos[0], runway.pos[2]), half: Vec2::new(runway.size[0], runway.size[2]) * 0.5, angle: runway.yaw_deg.to_radians() };
            if line.windows(2).any(|w| strip.hits_segment(w[0], w[1], way.width_m * 0.5)) {
                bad.push(format!("{at}: the road crosses the runway"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The same for the towns of the start world, on its own land.
#[test]
fn start_world_towns_have_no_cut_off_streets() {
    use crate::architect::settlement::{generate, Options};
    use crate::architect::terrain::{Flat, Ground};
    use crate::universe::{Cosmos, Site, Universe};
    struct Land {
        body: std::sync::Arc<crate::procgen::BodyData>,
        site: Site,
    }
    impl Ground for Land {
        fn height(&self, x: f32, z: f32) -> f32 {
            self.height_water(x, z).0
        }
        fn water_level(&self) -> f32 {
            40.0
        }
        fn water_at(&self, x: f32, z: f32) -> f32 {
            self.height_water(x, z).1
        }
        fn height_water(&self, x: f32, z: f32) -> (f32, f32) {
            let (h, w) = self.body.height_water_dir(self.site.dir(x as f64, z as f64), crate::procgen::Stamps::none());
            (h, w.max(40.0))
        }
    }
    let scene: serde_json::Value = serde_json::from_str(include_str!("../../scenes/showcase.json")).unwrap();
    let mut universe: Universe = serde_json::from_value(scene["universe"].clone()).unwrap();
    // the home planet is enough
    let home = universe.home.clone();
    universe.system_mut().unwrap().bodies.retain(|b| b.name == home || b.kind == crate::universe::BodyKind::Star);
    let cosmos = Cosmos::build(universe, 3, 40.0).unwrap();
    let b = &cosmos.bodies[cosmos.home];
    let [lat, lon] = b.def.spawn.unwrap();
    let land = Land { body: b.data.clone(), site: cosmos.site(cosmos.home, lat, lon) };
    let (mut bad, mut short, mut towns) = (vec![], vec![], 0);
    for call in scene["build"].as_array().unwrap().iter().filter(|c| c["method"] == "plan_settlement") {
        let p = &call["params"];
        let f = |k: &str| p[k].as_f64().unwrap() as f32;
        let rs = crate::architect::Library::get().resolve(&crate::architect::profile_from(p).0).unwrap();
        let opt = Options { centre: Vec2::new(f("x"), f("z")), population: p["population"].as_u64().map(|v| v as u32), seed: p["seed"].as_u64().unwrap(), max_buildings: p["max_buildings"].as_u64().unwrap_or(1200) as usize, ..Default::default() };
        let plan = generate(&land, &rs, &opt);
        assert!(plan.roads.len() > 4, "{}: {} roads", p["name"], plan.roads.len());
        let (cut, gaps) = cut_off(&plan, &Flat { h: 60.0, water: 40.0 });
        bad.extend(cut.into_iter().map(|m| format!("{}: {m}", p["name"])));
        short.extend(gaps.into_iter().map(|m| format!("{}: {m}", p["name"])));
        towns += 1;
    }
    assert!(towns >= 7, "{towns} towns");
    assert!(bad.is_empty(), "{bad:#?}");
    assert!(short.len() <= 2, "{short:#?}");
}

/// One network over a medieval village and a modern town: the village has no lights, crossings, paint or parking.
#[test]
fn street_furniture_follows_the_year_of_each_place() {
    let place = |z: f32, year: Option<i32>| {
        let mut v = vec![road(&[(-400.0, z), (400.0, z)], "main"), road(&[(0.0, z - 300.0), (0.0, z + 300.0)], "main"), road(&[(200.0, z - 300.0), (200.0, z + 300.0)], "street")];
        v.iter_mut().for_each(|r| r.year = year);
        v
    };
    let mut inputs = place(0.0, Some(1250));
    inputs.extend(place(1000.0, Some(2025)));
    // the road between them is of the older one's time
    inputs.push(RoadInput { year: Some(1250), ..road(&[(0.0, 300.0), (0.0, 700.0)], "main") });
    let mut cfg = tools::config_for_era("medieval");
    cfg.allow(&tools::config_for_era("modern"));
    let (n, _) = RoadNetwork::from_inputs(&inputs, cfg, &|_, _| 0.0);
    let old = |z: f32| z < 690.0;
    let heads = n.signal_heads();
    assert!(!heads.is_empty() && heads.iter().all(|h| !old(h.2.z)), "lights in the modern town alone");
    for j in n.junctions_iter().filter(|j| old(j.pos.z)) {
        assert!(j.control == Some(Control::None) && j.crossings.is_empty(), "{:?} at {}", j.control, j.pos);
    }
    let mut bays = 0;
    for r in n.roads_iter() {
        if r.since(SIGNALS_FROM) {
            bays += r.parking.len();
        } else {
            assert!(r.crossings.is_empty() && r.parking.is_empty() && n.road_markings(r.id, true).tris.is_empty(), "{}", r.name);
        }
    }
    assert!(bays > 0);
    // the years are kept with the scene
    let back: RoadNetwork = serde_json::from_str(&serde_json::to_string(&n).unwrap()).unwrap();
    assert!(back.roads_iter().zip(n.roads_iter()).all(|(a, b)| a.year == b.year));
}

/// How many ways through the junctions, and how many parking spaces, reach onto a pavement: (ways, of all, spaces, of all).
fn over_the_kerb(net: &RoadNetwork, show: usize) -> (usize, usize, usize, usize) {
    let car = Vec2::new(2.3, 0.95);
    let (mut worst, mut all, mut table) = (vec![], 0, [[0; 2]; 4]);
    for j in net.junctions_iter().filter(|j| !matches!(j.kind, Some(JunctionKind::Interchange | JunctionKind::Roundabout | JunctionKind::DeadEnd))) {
        for c in j.connectors.iter().filter(|c| !c.grade_separated) {
            all += 1;
            let off = net.off_paving(j.id, &c.points, car);
            let (a, b) = (net.lane(c.from).unwrap(), net.lane(c.to).unwrap());
            let old = net.off_paving(j.id, &geom::turn_path(c.points[0], geom::at(&a.points, a.length).1, *c.points.last().unwrap(), geom::at(&b.points, 0.0).1), car);
            for (k, m) in [0.5, 1.0, 2.0, 3.0].into_iter().enumerate() {
                table[k][0] += (old > m) as usize;
                table[k][1] += (off > m) as usize;
            }
            if off > 0.5 {
                let legs: Vec<_> = j.legs.iter().map(|l| (l.road.0, l.heading.to_angle().to_degrees().round(), l.edge.round(), l.trim.round())).collect();
                worst.push((off, old, c.movement, j.pos, c.length, legs, c.points.clone()));
            }
        }
    }
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    let far = net.junctions_iter().flat_map(|j| j.legs.iter()).filter(|l| l.edge > 25.0).count();
    println!("    {far} stop lines more than 25 m back");
    println!("    ways over the kerb by 0.5, 1, 2, 3 m [smooth, now]: {table:?}");
    for w in worst.iter().take(show) {
        println!("    way {:.1} m over the kerb (smooth {:.1}) {:?} at {:.0} {:.0}, {:.0} m, legs (road, degrees, edge, stop line) {:?} {:?}", w.0, w.1, w.2, w.3.x, w.3.z, w.4, w.5, w.6.iter().map(|p| (p.x.round(), p.z.round())).collect::<Vec<_>>());
    }
    let (mut spaces, mut of) = (0, 0);
    for r in net.roads_iter() {
        let (l, rt) = r.profile.kerbs(net.config.left_hand);
        for s in &r.parking {
            of += 1;
            let out = [(0.5, 0.5), (0.5, -0.5), (-0.5, 0.5), (-0.5, -0.5)].into_iter().any(|(x, y)| {
                let p = geom::xz(s.pos) + s.heading * s.length * x + geom::right(s.heading) * s.width * y;
                let (_, at, c) = geom::project(&r.centre, p);
                let across = (p - geom::xz(c)).dot(geom::right(geom::at(&r.centre, at).1));
                across < l - 0.3 || across > rt + 0.3
            });
            spaces += out as usize;
        }
    }
    (worst.len(), all, spaces, of)
}

/// Streets that meet at a slant have their stop lines far back from the wide corner: a car that turns there follows
/// the kerb and does not cut across the pavement.
#[test]
fn turns_stay_off_the_pavement_where_streets_meet_at_a_slant() {
    for deg in [35.0f32, 50.0, 65.0, 90.0, 115.0, 140.0] {
        let (s, c) = deg.to_radians().sin_cos();
        for class in ["local", "main"] {
            let net = build(&[road(&[(-150.0, 0.0), (150.0, 0.0)], class), road(&[(-150.0 * c, -150.0 * s), (150.0 * c, 150.0 * s)], class)]);
            let (ways, all, spaces, of) = over_the_kerb(&net, 4);
            println!("{class} {deg}: {ways} of {all} ways, {spaces} of {of} spaces");
            assert!(all >= 12, "{class} {deg}: {all} ways");
            // (round the sharpest corner a car takes a bit of the kerb: it cannot turn any tighter)
            assert!(ways <= if deg == 35.0 || deg == 140.0 { 2 } else { 0 } && spaces == 0, "{class} {deg}: {ways} ways, {spaces} spaces");
        }
    }
}

/// Roads that end a few metres short of a crossroads move its middle off their lines. It is a crossroads all the same:
/// the stop lines stand by the corner and the turns go round it (a car stood on the pavement of a downtown corner,
/// 20 m before it, because the place passed for a slant).
#[test]
fn a_crossroads_whose_roads_end_short_is_no_slant() {
    let net = build(&[road(&[(0.0, -120.0), (0.0, -3.0)], "main"), road(&[(0.0, 0.0), (0.0, 120.0)], "main"), road(&[(-120.0, 0.0), (-3.0, 0.0)], "main"), road(&[(0.0, 0.0), (120.0, 0.0)], "main")]);
    let j = net.junctions_iter().find(|j| j.legs.len() == 4).expect("one crossroads");
    println!("middle {:.1} {:.1}, stop lines {:?}", j.pos.x, j.pos.z, j.legs.iter().map(|l| l.trim).collect::<Vec<_>>());
    assert!(j.pos.x < -0.5, "its middle lies off the line");
    assert!(j.legs.iter().all(|l| l.heading.abs().max_element() > 0.999), "its roads leave it at right angles");
    let far = j.legs.iter().map(|l| l.trim).fold(0.0, f32::max);
    assert!(far < net.roads_iter().map(|r| r.profile.half_width(false)).fold(0.0, f32::max) + 5.0, "stop lines by the corner: {far}");
    for l in &j.legs {
        let ways: std::collections::BTreeSet<String> = j.connectors.iter().filter(|c| c.from.road == l.road.0).map(|c| format!("{:?}", c.movement)).collect();
        assert_eq!(ways.len(), 3, "left, straight and right: {ways:?}");
    }
    assert_eq!(over_the_kerb(&net, 4).0, 0);
}

#[test]
#[ignore]
fn pavement_survey_of_a_saved_city() {
    let v: std::collections::BTreeMap<String, RoadNetwork> = serde_json::from_slice(&std::fs::read(std::env::var("AUTBOT_ROADS").unwrap()).unwrap()).unwrap();
    let mut net = v.into_values().next().unwrap();
    net.rebuild_all();
    println!("{:?}", over_the_kerb(&net, 40));
}

/// Cars go round a turning place inside its kerb, and two lanes become one before the road has narrowed to it.
#[test]
fn lanes_keep_to_turning_places_and_tapers() {
    // (an 18 m wide main road with two lanes a way narrows over 40 m to a street that ends in a turning place of 9 m)
    let mut wide = road(&[(0.0, 0.0), (200.0, 0.0)], "main");
    (wide.lanes, wide.width, wide.sidewalk_m, wide.ease) = (Some(4), Some(18.0), Some(2.0), [0.0, 40.0]);
    let mut street = road(&[(200.0, 0.0), (400.0, 0.0)], "street");
    (street.lanes, street.width, street.sidewalk_m, street.ease) = (Some(2), Some(10.0), Some(1.5), [0.0, 21.7]);
    let n = build(&[wide, street]);
    let joint = n.junctions_iter().find(|j| j.kind == Some(JunctionKind::Continuation)).unwrap();
    assert!((joint.pos.x - 200.0).abs() < 0.1 && n.roads_iter().count() == 2, "they meet where they end: {}", joint.pos);
    for c in joint.connectors.iter().filter(|c| c.from.road != c.to.road) {
        assert!((c.points[0].x - c.points.last().unwrap().x).abs() > 39.0, "{:?}", c.points);
    }
    let end = n.junctions_iter().find(|j| j.kind == Some(JunctionKind::DeadEnd) && j.pos.x > 300.0).unwrap();
    let turn = end.connectors.iter().find(|c| c.movement == Movement::UTurn).unwrap();
    let middle = Vec2::new(391.0, 0.0);
    let far = turn.points.iter().map(|p| xz(*p)).filter(|p| p.x > 385.0).map(|p| p.distance(middle)).fold(0.0, f32::max);
    assert!(far > 5.5 && far < 7.9, "{far} m from the middle of the turning place");
    assert!(geom::max_kink(&turn.points) < 0.8, "{}", geom::max_kink(&turn.points));
    // both lanes of the wide road go round its other end, side by side
    let mut four = road(&[(0.0, 0.0), (200.0, 0.0)], "main");
    (four.lanes, four.width, four.sidewalk_m, four.ease) = (Some(4), Some(18.0), Some(2.0), [0.0, 17.1]);
    let round = build(&[four]);
    let round = round.junctions_iter().find(|j| j.pos.x > 100.0).unwrap();
    assert_eq!(round.connectors.len(), 2);
    assert!(round.connectors.iter().all(|c| c.conflicts.iter().all(|x| x.kind != ConflictKind::Cross)));
    // people walk round it, not across
    assert!(end.corners.len() > 6 && end.corners.iter().flatten().filter(|p| p.x > 385.0).all(|p| xz(*p).distance(middle) > 9.0));
}
