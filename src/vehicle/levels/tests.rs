//! Levels and collisions without a mod or a GPU: procedural cars (procedural.rs) as soft and rigid bodies.

use super::*;
use crate::vehicle::procedural;
use crate::vehicle::sim::Ground;
use std::sync::Arc;

struct Car {
    id: u32,
    def: Arc<VehicleDef>,
    sim: Sim,
    st: LevelState,
}

fn car(id: u32, kind: &str, x: f64, z: f64, yaw_deg: f64, cfg: &PhysicsCfg) -> Car {
    let def = Arc::new(procedural::def(kind).unwrap());
    let sim = Sim::new(&def, DVec3::new(x, 0.0, z), yaw_deg.to_radians(), cfg);
    let st = LevelState::new(&sim, &def, Level::Full);
    Car { id, def, sim, st }
}

fn no_ground(_: f64, _: f64) -> f64 {
    -1.0e9
}

fn flat(_: f64, _: f64) -> f64 {
    0.0
}

fn weightless(c: &mut Car) {
    c.sim.gravity = 0.0;
    c.sim.air_density = 0.0;
}

fn on_flat_ground(c: &mut Car) {
    c.sim.ground = Ground::build(c.sim.com.x, c.sim.com.z, 1.0, 400, &flat);
}

fn set_motion(c: &mut Car, v: DVec3, w: DVec3) {
    c.sim.update_com();
    let com = c.sim.com;
    for i in 0..c.sim.x.len() {
        c.sim.v[i] = v + w.cross(c.sim.x[i] - com);
    }
    c.sim.update_com();
}

fn muts(cars: &mut [Car]) -> Vec<CarMut<'_>> {
    cars.iter_mut().map(|c| CarMut { id: c.id, sim: &mut c.sim, st: &mut c.st, def: &c.def, driven: false, cfg: None }).collect()
}

fn momentum(c: &Car) -> DVec3 {
    match (&c.st.rigid, c.st.level) {
        (Some(rb), Level::Rigid) => rb.v * c.st.shape.mass,
        _ => c.sim.v.iter().zip(c.sim.m.iter()).map(|(v, m)| *v * *m).sum(),
    }
}

fn kinetic(c: &Car) -> f64 {
    match (&c.st.rigid, c.st.level) {
        (Some(rb), Level::Rigid) => rb.kinetic_energy(&c.st.shape),
        _ => c.sim.v.iter().zip(c.sim.m.iter()).map(|(v, m)| 0.5 * m * v.length_squared()).sum(),
    }
}

fn run(fleet: &mut Fleet, cars: &mut [Car], seconds: f64, cfg: &PhysicsCfg, ground: &(dyn Fn(f64, f64) -> f64 + Sync), t0: f64) -> Vec<CollisionEvent> {
    let mut ev = vec![];
    let frames = (seconds * 60.0).round() as usize;
    for k in 0..frames {
        let mut m = muts(cars);
        ev.extend(fleet.step(&mut m, 1.0 / 60.0, cfg, ground, t0 + k as f64 / 60.0));
    }
    ev
}

/// Two cars meeting head on, each at `speed`, at the given levels; weightless, so nothing but the cars acts.
fn head_on(la: Level, lb: Level, speed: f64) -> (Vec<Car>, DVec3, f64, f64, Vec<CollisionEvent>) {
    let cfg = PhysicsCfg::default();
    let mut cars = vec![car(1, "sedan", -3.0, 0.0, 90.0, &cfg), car(2, "sedan", 3.0, 0.3, -90.0, &cfg)];
    for c in cars.iter_mut() {
        weightless(c);
    }
    set_motion(&mut cars[0], DVec3::X * speed, DVec3::ZERO);
    set_motion(&mut cars[1], -DVec3::X * speed, DVec3::ZERO);
    for (c, l) in cars.iter_mut().zip([la, lb]) {
        transition(&mut c.sim, &mut c.st, &c.def.clone(), l, &no_ground).unwrap();
    }
    let p0 = momentum(&cars[0]) + momentum(&cars[1]);
    let e0 = kinetic(&cars[0]) + kinetic(&cars[1]);
    let mut fleet = Fleet::default();
    let ev = run(&mut fleet, &mut cars, 1.0, &cfg, &no_ground, 0.0);
    let p1 = momentum(&cars[0]) + momentum(&cars[1]);
    let e1 = kinetic(&cars[0]) + kinetic(&cars[1]);
    (cars, p1 - p0, e0, e1, ev)
}

#[test]
fn soft_cars_head_on_conserve_momentum_and_both_deform() {
    let speed = 14.0; // 100 km/h closing
    let (cars, dp, e0, e1, ev) = head_on(Level::Full, Level::Full, speed);
    let m = cars[0].st.shape.mass;
    println!("momentum change {dp:?} (of {:.0} each), energy {e0:.0} -> {e1:.0} J, deformed {} / {}, events {ev:?}", m * speed, cars[0].sim.deformed(), cars[1].sim.deformed());
    assert!(dp.length() < m * speed * 0.005, "momentum changed by {dp:?}");
    assert!(cars[0].sim.deformed() > 0 && cars[1].sim.deformed() > 0, "both cars dent: {} {}", cars[0].sim.deformed(), cars[1].sim.deformed());
    assert!(e1 < e0 * 0.8, "a crash takes energy: {e0} -> {e1}");
    assert!(cars[0].sim.com.x < cars[1].sim.com.x, "they passed through each other");
    // after the crash they no longer close on each other
    let vrel = (cars[0].sim.com_v - cars[1].sim.com_v).x;
    assert!(vrel < 1.0, "still closing at {vrel} m/s");
    assert_eq!(ev.len(), 1, "one collision event: {ev:?}");
    assert!(ev[0].closing_speed > 25.0 && ev[0].impulse > 0.0, "{ev:?}");
}

#[test]
fn fast_car_does_not_pass_through_another() {
    let cfg = PhysicsCfg::default();
    // 45 m/s (162 km/h) into a car standing still, nearly square (further off centre it is spun aside, and the
    // fast one drives on)
    let mut cars = vec![car(1, "sedan", -4.0, 0.0, 90.0, &cfg), car(2, "hatch", 3.0, 0.1, 90.0, &cfg)];
    for c in cars.iter_mut() {
        weightless(c);
    }
    set_motion(&mut cars[0], DVec3::X * 45.0, DVec3::ZERO);
    let p0 = momentum(&cars[0]);
    let mut fleet = Fleet::default();
    run(&mut fleet, &mut cars, 0.8, &cfg, &no_ground, 0.0);
    let p1 = momentum(&cars[0]) + momentum(&cars[1]);
    let front_a = cars[0].sim.x.iter().map(|x| x.x).fold(f64::MIN, f64::max);
    let front_b = cars[1].sim.x.iter().map(|x| x.x).fold(f64::MIN, f64::max);
    println!("A at {:.2} m/s, B at {:.2} m/s, fronts {front_a:.2} / {front_b:.2}, deformed {} / {}", cars[0].sim.com_v.x, cars[1].sim.com_v.x, cars[0].sim.deformed(), cars[1].sim.deformed());
    assert!(cars[0].sim.com.x < cars[1].sim.com.x && front_a < front_b, "the fast car went through");
    assert!(cars[1].sim.com_v.x > 15.0, "the struck car was pushed: {}", cars[1].sim.com_v.x);
    assert!((p1 - p0).length() < p0.length() * 0.005, "momentum {p0:?} -> {p1:?}");
}

#[test]
fn soft_rigid_and_rigid_rigid_collisions_conserve_momentum() {
    for (la, lb) in [(Level::Full, Level::Rigid), (Level::Rigid, Level::Rigid)] {
        let (cars, dp, e0, e1, ev) = head_on(la, lb, 10.0);
        let m = cars[0].st.shape.mass;
        println!("{la:?}-{lb:?}: momentum change {dp:?}, energy {e0:.0} -> {e1:.0}, v {:.2} / {:.2}, events {}", momentum(&cars[0]).x / m, momentum(&cars[1]).x / m, ev.len());
        assert!(dp.length() < m * 10.0 * 0.005, "{la:?}-{lb:?} momentum changed by {dp:?}");
        assert!(e1 < e0 * 0.9 && e1 > 0.0, "{la:?}-{lb:?} energy {e0} -> {e1}");
        assert!(momentum(&cars[0]).x / m < 1.0, "{la:?}-{lb:?}: car A was stopped by B");
        assert!(!ev.is_empty());
        if la == Level::Full {
            assert!(cars[0].sim.deformed() > 0, "the soft car dents against the rigid one");
        }
    }
}

fn frame_shape(sim: &Sim) -> Vec<DVec3> {
    let r = body_frame(sim);
    let mut s = sim.x.iter().zip(sim.m.iter()).map(|(x, m)| *x * *m).sum::<DVec3>();
    s /= sim.m.iter().sum::<f64>();
    sim.x.iter().map(|x| r.transpose() * (*x - s)).collect()
}

#[test]
fn soft_rigid_soft_round_trip_keeps_shape_and_motion() {
    let cfg = PhysicsCfg::default();
    let mut c = car(1, "sedan", 0.0, 0.0, 30.0, &cfg);
    weightless(&mut c);
    // dent it first, so there is a shape to keep, and let the tyres and springs come to rest
    c.sim.beams[0].rest *= 0.98;
    for _ in 0..6000 {
        c.sim.step(1.0 / 2000.0, &cfg);
    }
    let (v, w) = (DVec3::new(3.0, 1.0, -2.0), DVec3::new(0.3, 0.8, -0.2));
    set_motion(&mut c, v, w);
    let shape0 = frame_shape(&c.sim);
    let e0 = kinetic(&c);
    let def = c.def.clone();
    transition(&mut c.sim, &mut c.st, &def, Level::Rigid, &no_ground).unwrap();
    let rb = c.st.rigid.clone().unwrap();
    println!("rigid v {:?} w {:?}; energy soft {e0:.1} rigid {:.1}", rb.v, rb.w, kinetic(&c));
    assert!((rb.v - v).length() < 1e-5 && (rb.w - w).length() < 1e-5, "rigid motion {:?} {:?}", rb.v, rb.w);
    assert!((kinetic(&c) - e0).abs() < e0 * 1e-6);
    // a while as a rigid body, then back
    let mut fleet = Fleet::default();
    run(&mut fleet, std::slice::from_mut(&mut c), 0.5, &cfg, &no_ground, 0.0);
    let e_rigid = kinetic(&c);
    let w_rigid = c.st.rigid.as_ref().unwrap().w;
    transition(&mut c.sim, &mut c.st, &def, Level::Full, &no_ground).unwrap();
    let shape1 = frame_shape(&c.sim);
    let worst = shape0.iter().zip(shape1.iter()).map(|(a, b)| (*a - *b).length()).fold(0.0, f64::max);
    let e1 = kinetic(&c);
    c.sim.update_com();
    println!("shape moved {:.6} m; energy rigid {e_rigid:.1} soft {e1:.1}", worst);
    assert!(worst < 0.001, "shape kept within a millimetre: {worst}");
    assert!((e1 - e_rigid).abs() < e_rigid * 1e-6, "no energy added: {e_rigid} -> {e1}");
    assert!((c.sim.com_v - v).length() < 1e-6, "velocity kept: {:?}", c.sim.com_v);
    // the soft body carries on without a jolt: energy does not jump
    let mut emax: f64 = 0.0;
    for _ in 0..1000 {
        c.sim.step(1.0 / 2000.0, &cfg);
        emax = emax.max(kinetic(&c));
    }
    let st = LevelState::new(&c.sim, &def, Level::Full);
    let _ = st;
    println!("energy after 0.5 s soft: max {emax:.1} (from {e1:.1}); spin {w_rigid:?}");
    assert!(emax < e1 * 1.01, "energy spike after going back to soft: {e1} -> {emax}");
    assert_eq!(c.sim.damage.broken, 0);
}

#[test]
fn rigid_car_stands_drives_brakes_and_steers() {
    let cfg = PhysicsCfg::default();
    let mut c = car(1, "sedan", 0.0, 0.0, 0.0, &cfg);
    on_flat_ground(&mut c);
    let def = c.def.clone();
    transition(&mut c.sim, &mut c.st, &def, Level::Rigid, &flat).unwrap();
    let mut fleet = Fleet::default();
    c.sim.controls.handbrake = 1.0;
    run(&mut fleet, std::slice::from_mut(&mut c), 1.5, &cfg, &flat, 0.0);
    let h = c.st.shape.com_height;
    println!("settled: com y {:.3} (kept shape {:.3}), speed {:.3}", c.sim.com.y, h, c.sim.com_v.length());
    assert!((c.sim.com.y - h).abs() < 0.03, "stands at its height: {} vs {h}", c.sim.com.y);
    assert!(c.sim.com_v.length() < 0.05);
    c.sim.controls = Controls { throttle: 1.0, ..Default::default() };
    run(&mut fleet, std::slice::from_mut(&mut c), 6.0, &cfg, &flat, 2.0);
    let (fwd, up, _) = c.sim.axes();
    let sp = c.sim.com_v.dot(fwd);
    println!("after 6 s full throttle: {:.1} m/s, gear {}, heading {:.1}", sp, c.sim.drivetrain.applied.gear, yaw_of(fwd).to_degrees());
    assert!(sp > 12.0 && up.y > 0.98, "drives: {sp} m/s, up {up:?}");
    assert!(c.sim.com.z < -30.0, "went north: {:?}", c.sim.com);
    c.sim.controls = Controls { throttle: 0.3, steer: 1.0, ..Default::default() };
    let y0 = yaw_of(fwd);
    run(&mut fleet, std::slice::from_mut(&mut c), 1.0, &cfg, &flat, 8.0);
    let y1 = yaw_of(c.sim.axes().0);
    println!("steering right: heading {:.1} -> {:.1}", y0.to_degrees(), y1.to_degrees());
    assert!(y1 > y0 + 0.2, "turns right");
    c.sim.controls = Controls { brake: 1.0, ..Default::default() };
    // a held pedal selects reverse 0.3 s after the car stands, so look for the stop itself
    let mut stopped = None;
    for k in 1..=40 {
        run(&mut fleet, std::slice::from_mut(&mut c), 0.1, &cfg, &flat, 9.0 + k as f64 * 0.1);
        if c.sim.com_v.length() < 0.3 {
            stopped = Some(k as f64 * 0.1);
            break;
        }
    }
    println!("braking: stopped after {stopped:?} s, {:.2} m/s", c.sim.com_v.length());
    assert!(stopped.is_some(), "stops: {}", c.sim.com_v.length());
    assert!(c.sim.x.iter().all(|x| x.is_finite()));
}

/// A rigid car driving at speed goes Light and back to Rigid without a jump in pose or speed.
#[test]
fn rigid_light_round_trip_keeps_pose_and_speed() {
    let cfg = PhysicsCfg::default();
    let mut c = car(1, "sedan", 0.0, 0.0, 0.0, &cfg);
    on_flat_ground(&mut c);
    let def = c.def.clone();
    transition(&mut c.sim, &mut c.st, &def, Level::Rigid, &flat).unwrap();
    let mut fleet = Fleet::default();
    c.sim.controls = Controls { throttle: 0.6, ..Default::default() };
    run(&mut fleet, std::slice::from_mut(&mut c), 4.0, &cfg, &flat, 0.0);
    let (p0, y0, s0) = c.st.pose(&c.sim);
    transition(&mut c.sim, &mut c.st, &def, Level::Light, &flat).unwrap();
    let (p1, y1, s1) = c.st.pose(&c.sim);
    transition(&mut c.sim, &mut c.st, &def, Level::Rigid, &flat).unwrap();
    let (p2, y2, s2) = c.st.pose(&c.sim);
    println!("rigid {p0:?} {y0:.4} {s0:.3} -> light {p1:?} {y1:.4} {s1:.3} -> rigid {p2:?} {y2:.4} {s2:.3}");
    assert!((p1 - p0).length() < 1e-9 && (y1 - y0).abs() < 1e-6 && (s1 - s0).abs() < 1e-6);
    assert!((p2 - p0).length() < 0.03 && (y2 - y0).abs() < 0.01 && (s2 - s0).abs() < 0.02, "pose kept");
}

#[test]
fn light_car_follows_a_path_and_abstract_keeps_timing() {
    let cfg = PhysicsCfg::default();
    let pts: Vec<DVec3> = (0..=80).map(|k| {
        let x = k as f64 * 5.0;
        DVec3::new(x, 0.0, 15.0 * (x / 40.0).sin())
    }).collect();
    let path = VehPath::new(pts, vec![], false);
    let (p, t) = path.at(0.0);
    let mut c = car(1, "sedan", p.x, p.z, yaw_of(t).to_degrees(), &cfg);
    let def = c.def.clone();
    c.st.set_path(Some(path.clone()), &c.sim);
    c.st.target_speed = 12.0;
    transition(&mut c.sim, &mut c.st, &def, Level::Light, &flat).unwrap();
    let mut fleet = Fleet::default();
    let mut worst: f64 = 0.0;
    let mut vmax: f64 = 0.0;
    for k in 0..(40 * 60) {
        let mut m = muts(std::slice::from_mut(&mut c));
        fleet.step(&mut m, 1.0 / 60.0, &cfg, &flat, k as f64 / 60.0);
        let pos = c.st.light.pos;
        let s = path.project(pos, None, 0.0);
        let (q, _) = path.at(s);
        if k > 120 && path.remaining(s) > 5.0 {
            worst = worst.max(DVec3::new(pos.x - q.x, 0.0, pos.z - q.z).length());
        }
        vmax = vmax.max(c.st.light.speed);
    }
    let rem = path.remaining(c.st.progress);
    println!("light: worst lateral error {worst:.3} m, top speed {vmax:.2}, stopped {:.2} m before the end at {:.2} m/s; {:.4} ms a frame", rem, c.st.light.speed, c.st.cost_ms);
    assert!(worst < 0.5, "keeps to its lane: {worst} m off");
    assert!(vmax <= 12.01 && vmax > 9.0);
    assert!(rem < 3.0 && c.st.light.speed < 0.1, "stops at the end");
    // abstract: timing along the route matches its speed
    let mut c2 = car(2, "sedan", p.x, p.z, yaw_of(t).to_degrees(), &cfg);
    c2.st.set_path(Some(path.clone()), &c2.sim);
    c2.st.target_speed = 10.0;
    transition(&mut c2.sim, &mut c2.st, &def, Level::Abstract, &flat).unwrap();
    run(&mut fleet, std::slice::from_mut(&mut c2), 10.0, &cfg, &flat, 0.0);
    // 4 s accelerating to 10 m/s at 2.5 m/s^2 covers 20 m, then 6 s at 10 m/s
    println!("abstract: {:.2} m in 10 s", c2.st.progress);
    assert!((c2.st.progress - 80.0).abs() < 1.0, "abstract progress {}", c2.st.progress);
    // and back to light at the right place
    transition(&mut c2.sim, &mut c2.st, &def, Level::Light, &flat).unwrap();
    let (q, _) = path.at(c2.st.progress);
    assert!((c2.st.light.pos - DVec3::new(q.x, c2.st.light.pos.y, q.z)).length() < 1e-6 && (c2.st.light.speed - 10.0).abs() < 0.01);
}

#[test]
fn light_cars_keep_their_distance() {
    let cfg = PhysicsCfg::default();
    let pts = vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(500.0, 0.0, 0.0)];
    let path = VehPath::new(pts, vec![], false);
    let mut cars = vec![car(1, "sedan", 30.0, 0.0, 90.0, &cfg), car(2, "sedan", 5.0, 0.0, 90.0, &cfg)];
    for (c, ts) in cars.iter_mut().zip([6.0, 15.0]) {
        let def = c.def.clone();
        c.st.set_path(Some(path.clone()), &c.sim);
        c.st.target_speed = ts;
        transition(&mut c.sim, &mut c.st, &def, Level::Light, &flat).unwrap();
    }
    let mut fleet = Fleet::default();
    let mut gap_min = f64::MAX;
    for k in 0..(30 * 60) {
        let mut m = muts(&mut cars);
        fleet.step(&mut m, 1.0 / 60.0, &cfg, &flat, k as f64 / 60.0);
        gap_min = gap_min.min(cars[0].st.light.pos.x - cars[1].st.light.pos.x - 2.0 * cars[0].st.shape.half_len());
    }
    println!("closest gap {gap_min:.2} m, follower at {:.2} m/s", cars[1].st.light.speed);
    assert!(gap_min > 1.5, "the faster car behind keeps a gap: {gap_min}");
    assert!((cars[1].st.light.speed - 6.0).abs() < 0.5);
}

/// Two traffic cars that meet in a street as narrow as an old town has: each body once stopped for the other's nose
/// and both stood there for good.
#[test]
fn traffic_cars_pass_each_other_in_a_narrow_street() {
    let cfg = PhysicsCfg::default();
    let mut cars = vec![car(1, "sedan", 0.0, 0.0, 90.0, &cfg), car(2, "sedan", 60.0, 2.0, -90.0, &cfg)];
    for (c, (from, to, z)) in cars.iter_mut().zip([(0.0, 200.0, 0.0), (60.0, -140.0, 2.0)]) {
        let def = c.def.clone();
        c.st.set_path(Some(VehPath::new(vec![DVec3::new(from, 0.0, z), DVec3::new(to, 0.0, z)], vec![], false)), &c.sim);
        c.st.target_speed = 3.0;
        c.st.interact_only = true;
        transition(&mut c.sim, &mut c.st, &def, Level::Light, &flat).unwrap();
    }
    let mut fleet = Fleet::default();
    for k in 0..(20 * 60) {
        let mut m = muts(&mut cars);
        fleet.step(&mut m, 1.0 / 60.0, &cfg, &flat, k as f64 / 60.0);
    }
    let (a, b) = (cars[0].st.light.pos.x, cars[1].st.light.pos.x);
    assert!(a > 50.0 && b < 10.0, "both drove on past each other: {a:.1} and {b:.1} m");
}

fn pc(id: u32, d: f64, level: Level) -> PolicyCar {
    PolicyCar { id, pos: DVec3::new(d, 0.0, 0.0), vel: DVec3::ZERO, yaw: 0.0, half_len: 2.2, half_w: 0.9, level, max_level: Level::Full, pinned: None, has_path: false, controlled: false, last_contact: f64::NEG_INFINITY, since: -100.0, interact_only: false }
}

#[test]
fn policy_hysteresis_budgets_and_forced_levels() {
    let cfg = LevelCfg::default(); // full 60 m, rigid 150 m, light 600 m, hysteresis 15 %, budgets 3 / 12
    let at = |d: f64, l: Level| decide(&[pc(1, d, l)], DVec3::ZERO, None, &cfg, 0.0)[0].0;
    assert_eq!(at(55.0, Level::Light), Level::Full);
    assert_eq!(at(65.0, Level::Light), Level::Rigid, "a new car must be inside the radius");
    assert_eq!(at(65.0, Level::Full), Level::Full, "hysteresis keeps it");
    assert_eq!(at(72.0, Level::Full), Level::Rigid, "demoted past the margin");
    assert_eq!(at(165.0, Level::Rigid), Level::Rigid);
    assert_eq!(at(180.0, Level::Rigid), Level::Light);
    assert_eq!(at(5000.0, Level::Light), Level::Light, "no path: never abstract");
    let mut far = pc(1, 5000.0, Level::Light);
    far.has_path = true;
    assert_eq!(decide(&[far.clone()], DVec3::ZERO, None, &cfg, 0.0)[0].0, Level::Abstract);
    // dwell: a car just promoted is not demoted at once
    let mut fresh = pc(1, 200.0, Level::Full);
    fresh.since = -0.2;
    assert_eq!(decide(&[fresh], DVec3::ZERO, None, &cfg, 0.0)[0].0, Level::Full);
    // budget: nearest first
    let c2 = LevelCfg { full_budget: 2, ..LevelCfg::default() };
    let cars: Vec<PolicyCar> = (0..5).map(|i| pc(i, 10.0 + 10.0 * i as f64, Level::Light)).collect();
    let w: Vec<Level> = decide(&cars, DVec3::ZERO, None, &c2, 0.0).into_iter().map(|x| x.0).collect();
    assert_eq!(w, vec![Level::Full, Level::Full, Level::Rigid, Level::Rigid, Level::Rigid]);
    // budget with hysteresis: the car already full keeps its place against one slightly nearer
    let c1 = LevelCfg { full_budget: 1, ..LevelCfg::default() };
    let w = decide(&[pc(1, 32.0, Level::Full), pc(2, 29.0, Level::Light)], DVec3::ZERO, None, &c1, 0.0);
    assert_eq!((w[0].0, w[1].0), (Level::Full, Level::Rigid));
    let w = decide(&[pc(1, 32.0, Level::Full), pc(2, 20.0, Level::Light)], DVec3::ZERO, None, &c1, 0.0);
    assert_eq!((w[0].0, w[1].0), (Level::Rigid, Level::Full), "clearly nearer wins");
    // forced: the driven car, a car that just crashed, cars about to crash, whatever the budget
    let c0 = LevelCfg { full_budget: 0, ..LevelCfg::default() };
    let mut crashed = pc(2, 400.0, Level::Light);
    crashed.last_contact = -1.0;
    let mut a = pc(3, 1000.0, Level::Light);
    let mut b = pc(4, 1010.0, Level::Light);
    a.vel = DVec3::X * 10.0;
    b.vel = -DVec3::X * 10.0;
    let mut procedural = pc(5, 10.0, Level::Light);
    procedural.max_level = Level::Rigid;
    let w = decide(&[pc(1, 500.0, Level::Light), crashed, a, b, procedural], DVec3::ZERO, Some(1), &c0, 0.0);
    assert_eq!(w[0], (Level::Full, "driven"));
    assert_eq!(w[1], (Level::Full, "collision"));
    assert_eq!(w[2], (Level::Full, "near collision"));
    assert_eq!(w[3], (Level::Full, "near collision"));
    assert_eq!(w[4].0, Level::Rigid, "capped at its highest level");
    // passing in neighbouring lanes is not a near collision
    let mut a = pc(1, 0.0, Level::Light);
    let mut b = pc(2, 10.0, Level::Light);
    a.vel = DVec3::X * 15.0;
    b.vel = -DVec3::X * 15.0;
    b.pos.z = 3.5;
    a.yaw = std::f64::consts::FRAC_PI_2;
    b.yaw = -std::f64::consts::FRAC_PI_2;
    let w = decide(&[a, b], DVec3::new(0.0, 0.0, 2000.0), None, &c0, 0.0);
    assert_eq!((w[0].0, w[1].0), (Level::Light, Level::Light));
}

/// A rigid car with a path drives it itself (autopilot): round a 40 m loop, then promoted to full mid-way.
#[test]
fn rigid_autopilot_drives_a_loop() {
    let cfg = PhysicsCfg::default();
    let pts: Vec<DVec3> = (0..32).map(|k| {
        let a = k as f64 / 32.0 * std::f64::consts::TAU;
        DVec3::new(40.0 * a.cos(), 0.0, 40.0 * a.sin())
    }).collect();
    let path = VehPath::new(pts, vec![], true);
    let (p, t) = path.at(0.0);
    let mut c = car(1, "sedan", p.x, p.z, yaw_of(t).to_degrees(), &cfg);
    on_flat_ground(&mut c);
    c.sim.ground = Ground::build(0.0, 0.0, 1.0, 200, &flat);
    let def = c.def.clone();
    c.st.set_path(Some(path.clone()), &c.sim);
    c.st.target_speed = 11.0;
    transition(&mut c.sim, &mut c.st, &def, Level::Rigid, &flat).unwrap();
    let mut fleet = Fleet::default();
    let mut worst: f64 = 0.0;
    for k in 0..(30 * 60) {
        let mut m = muts(std::slice::from_mut(&mut c));
        fleet.step(&mut m, 1.0 / 60.0, &cfg, &flat, k as f64 / 60.0);
        if k > 5 * 60 {
            let s = path.project(c.sim.com, None, 0.0);
            let (q, _) = path.at(s);
            worst = worst.max(DVec3::new(c.sim.com.x - q.x, 0.0, c.sim.com.z - q.z).length());
        }
    }
    println!("rigid autopilot: worst {worst:.2} m off the loop at {:.2} m/s, {:.0} m driven", c.sim.com_v.length(), c.st.progress);
    assert!(worst < 1.5, "keeps to the loop: {worst}");
    assert!((c.sim.com_v.length() - 11.0).abs() < 1.5);
}

/// Traffic cars go soft only in a crash, and only so many at once; beside the player's car they are rigid.
#[test]
fn traffic_goes_soft_only_in_a_crash() {
    let cfg = LevelCfg::default();
    let player = pc(1, 0.0, Level::Full);
    let mut cars = vec![player];
    for k in 0..20 {
        let mut c = pc(k + 2, 0.0, Level::Light);
        c.interact_only = true;
        // a queue in the next lane, 4 m to the side
        c.pos = DVec3::new(4.0, 0.0, k as f64 * 6.0 - 10.0);
        cars.push(c);
    }
    let at = |cars: &[PolicyCar]| -> Vec<Level> { decide(cars, DVec3::ZERO, Some(1), &cfg, 0.0).into_iter().map(|x| x.0).collect() };
    let calm = at(&cars);
    assert_eq!(calm[0], Level::Full);
    assert_eq!(calm.iter().filter(|l| **l == Level::Full).count(), 1, "nobody else needs a soft body: {calm:?}");
    assert!(calm.contains(&Level::Rigid) && calm.contains(&Level::Light), "{calm:?}");
    cars[5].last_contact = -1.0;
    let hit = at(&cars);
    assert_eq!((hit[5], hit.iter().filter(|l| **l == Level::Full).count()), (Level::Full, 2), "{hit:?}");
    cars.iter_mut().for_each(|c| c.last_contact = -1.0);
    let pile = at(&cars);
    assert_eq!(pile.iter().filter(|l| **l == Level::Full).count(), 1 + cfg.crash_budget, "{pile:?}");
    assert!(!pile.contains(&Level::Light), "the others are still pushed about: {pile:?}");
}

/// The policy driving real transitions: a car moving away is demoted step by step and comes back.
#[test]
fn policy_moves_cars_through_the_levels() {
    let mut cfg = PhysicsCfg::default();
    cfg.levels.min_dwell = 0.0;
    let mut c = car(1, "sedan", 0.0, 0.0, 90.0, &cfg);
    c.st.max_level = Level::Full;
    let path = VehPath::new(vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(2000.0, 0.0, 0.0)], vec![], false);
    c.st.set_path(Some(path), &c.sim);
    c.st.target_speed = 20.0;
    let mut fleet = Fleet::default();
    let mut seen = vec![];
    for (k, viewer_x) in [0.0, 100.0, 300.0, 1500.0, 300.0, 100.0, 0.0].iter().enumerate() {
        let mut m = muts(std::slice::from_mut(&mut c));
        let ch = fleet.policy(&mut m, DVec3::new(*viewer_x, 0.0, -1000.0 * 0.0), &cfg.levels, &flat, k as f64);
        seen.push(c.st.level);
        println!("viewer at {viewer_x}: {:?} {:?}", c.st.level, ch);
    }
    assert_eq!(seen, vec![Level::Full, Level::Rigid, Level::Light, Level::Abstract, Level::Light, Level::Rigid, Level::Full]);
    assert!(fleet.take_changes().len() >= 6);
}

/// CPU cost per car per frame at each level (procedural sedan; the real-mod test reports a BeamNG car).
#[test]
fn level_costs() {
    let cfg = PhysicsCfg::default();
    for level in [Level::Full, Level::Rigid, Level::Light, Level::Abstract] {
        let n = 8;
        let path = VehPath::new(vec![DVec3::new(0.0, 0.0, -2000.0), DVec3::new(0.0, 0.0, 2000.0)], vec![], false);
        let mut cars: Vec<Car> = (0..n).map(|i| {
            let mut c = car(i as u32 + 1, "sedan", i as f64 * 20.0, 0.0, 180.0, &cfg);
            on_flat_ground(&mut c);
            let def = c.def.clone();
            let mut p = path.clone();
            p.points.iter_mut().for_each(|q| q.x = i as f64 * 20.0);
            c.st.set_path(Some(VehPath::new(p.points, vec![], false)), &c.sim);
            c.st.target_speed = 15.0;
            transition(&mut c.sim, &mut c.st, &def, level, &flat).unwrap();
            c
        }).collect();
        let mut fleet = Fleet::default();
        run(&mut fleet, &mut cars, 0.5, &cfg, &flat, 0.0);
        let t = std::time::Instant::now();
        let frames = 60;
        run(&mut fleet, &mut cars, frames as f64 / 60.0, &cfg, &flat, 1.0);
        let per = t.elapsed().as_secs_f64() * 1000.0 / frames as f64 / n as f64;
        println!("{level:?}: {per:.4} ms per car per 60 Hz frame (wall, {n} cars, islands run in parallel); fleet says {:.4} ms CPU per car", fleet.avg_ms[li(level)]);
    }
}

#[test]
fn path_geometry() {
    let p = VehPath::new(vec![DVec3::ZERO, DVec3::new(10.0, 0.0, 0.0), DVec3::new(10.0, 0.0, 10.0)], vec![5.0, 8.0, 0.0], false);
    assert!((p.length() - 20.0).abs() < 1e-9);
    let (q, t) = p.at(15.0);
    assert!((q - DVec3::new(10.0, 0.0, 5.0)).length() < 1e-9 && (t - DVec3::Z).length() < 1e-9);
    assert_eq!(p.limit(3.0), 5.0);
    assert_eq!(p.limit(12.0), 8.0);
    assert!((p.project(DVec3::new(11.0, 0.0, 4.0), None, 0.0) - 14.0).abs() < 1e-9);
    let l = VehPath::new(vec![DVec3::ZERO, DVec3::new(10.0, 0.0, 0.0), DVec3::new(10.0, 0.0, 10.0)], vec![], true);
    assert!((l.length() - (20.0 + 200f64.sqrt())).abs() < 1e-9);
    assert!((l.at(l.length() + 1.0).0 - DVec3::new(1.0, 0.0, 0.0)).length() < 1e-9);
}

/// Two real BeamNG cars head on, then the cost of one at each level:
/// `AUTBOT_TEST_MOD=/path/to/mod.zip cargo test crash_two_real_cars -- --ignored --nocapture`
/// (`AUTBOT_TEST_SPEED`: each car's speed, m/s, default 13.9; `AUTBOT_TEST_OFFSET`: sideways offset, m).
#[test]
#[ignore]
fn crash_two_real_cars() {
    let path = std::env::var("AUTBOT_TEST_MOD").expect("set AUTBOT_TEST_MOD");
    let speed: f64 = std::env::var("AUTBOT_TEST_SPEED").ok().and_then(|x| x.parse().ok()).unwrap_or(13.9);
    let offset: f64 = std::env::var("AUTBOT_TEST_OFFSET").ok().and_then(|x| x.parse().ok()).unwrap_or(0.0);
    let mut v = crate::vehicle::vfs::Vfs::default();
    v.mount(std::path::Path::new(&path)).unwrap();
    let m = v.models().into_iter().find(|m| m != "common").unwrap();
    let def = Arc::new(crate::vehicle::assemble::assemble(&v, &m, &Default::default()).unwrap());
    println!("{}: {} nodes, {} beams, {} collision triangles, {:.0} kg", def.name, def.nodes.len(), def.beams.len(), def.triangles.iter().filter(|t| t.collision).count(), def.mass());
    let cfg = PhysicsCfg::default();
    let mk = |id: u32, x: f64, z: f64, yaw: f64| {
        let mut sim = Sim::new(&def, DVec3::new(x, 0.0, z), yaw.to_radians(), &cfg);
        let low = sim.x.iter().map(|p| p.y).fold(f64::MAX, f64::min);
        sim.translate(DVec3::new(0.0, 0.05 - low, 0.0));
        sim.ground = Ground::build(0.0, 0.0, 1.0, 200, &flat);
        sim.controls.handbrake = 1.0;
        let st = LevelState::new(&sim, &def, Level::Full);
        Car { id, def: def.clone(), sim, st }
    };
    let mut cars = vec![mk(1, -7.0, 0.0, 90.0), mk(2, 7.0, offset, -90.0)];
    let mut fleet = Fleet::default();
    run(&mut fleet, &mut cars, 1.0, &cfg, &flat, 0.0);
    // up to speed through the rigid level: the wheels spin with the road, nothing skids
    for (c, s) in cars.iter_mut().zip([speed, -speed]) {
        let d = c.def.clone();
        transition(&mut c.sim, &mut c.st, &d, Level::Rigid, &flat).unwrap();
        c.st.rigid.as_mut().unwrap().v = DVec3::X * s;
        for (wi, wh) in c.st.shape.wheels.iter().enumerate() {
            c.sim.wheels[wi].omega = speed / wh.radius;
        }
        transition(&mut c.sim, &mut c.st, &d, Level::Full, &flat).unwrap();
        c.sim.controls = Controls::default();
        // coasting in neutral (first gear at this speed would brake hard on the engine)
        c.sim.drivetrain.shift(Some(0));
        c.sim.update_com();
    }
    let e0: f64 = cars.iter().map(kinetic).sum();
    let t = std::time::Instant::now();
    let mut first = None;
    let frames = 150;
    for k in 0..frames {
        let mut mm = muts(&mut cars);
        let ev = fleet.step(&mut mm, 1.0 / 60.0, &cfg, &flat, 1.0 + k as f64 / 60.0);
        if let Some(e) = ev.first() {
            first.get_or_insert((k, e.clone()));
        }
        if k % 10 == 0 {
            println!("t {:.2}: v {:6.2} / {:6.2} m/s, deformed {} / {}, broken {} / {}, contact ms {:.2}, frame ms {:.2}", k as f64 / 60.0, cars[0].sim.com_v.x, cars[1].sim.com_v.x, cars[0].sim.deformed(), cars[1].sim.deformed(), cars[0].sim.damage.broken, cars[1].sim.damage.broken, fleet.timings.collision_ms, fleet.timings.frame_ms);
        }
    }
    let wall = t.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    let e1: f64 = cars.iter().map(kinetic).sum();
    println!("collision event: {first:?}");
    for c in &cars {
        println!("car {}: deformed {} beams, broken {}, groups {:?}, energy absorbed {:.0} J, final v {:.2} m/s", c.id, c.sim.deformed(), c.sim.damage.broken, c.sim.damage.groups, c.sim.damage.energy, c.sim.com_v.x);
    }
    println!("kinetic energy {e0:.0} -> {e1:.0} J; {wall:.2} ms per 60 Hz frame for the pair (wall)");
    assert!(cars[0].sim.com.x < cars[1].sim.com.x, "they passed through each other");
    assert!(cars.iter().all(|c| c.sim.x.iter().all(|x| x.is_finite())));
    // cost of one car at each level, driving straight on its own
    for level in [Level::Full, Level::Rigid, Level::Light, Level::Abstract] {
        let mut c = mk(10, 0.0, 300.0, 90.0);
        let p = VehPath::new(vec![DVec3::new(-10.0, 0.0, 300.0), DVec3::new(3000.0, 0.0, 300.0)], vec![], false);
        c.st.set_path(Some(p), &c.sim);
        c.st.target_speed = 15.0;
        let d = c.def.clone();
        transition(&mut c.sim, &mut c.st, &d, level, &flat).unwrap();
        let mut fl = Fleet::default();
        run(&mut fl, std::slice::from_mut(&mut c), 0.5, &cfg, &flat, 0.0);
        let t = std::time::Instant::now();
        run(&mut fl, std::slice::from_mut(&mut c), 2.0, &cfg, &flat, 1.0);
        println!("{level:?}: {:.3} ms per 60 Hz frame (speed {:.1} m/s)", t.elapsed().as_secs_f64() * 1000.0 / 120.0, c.st.pose(&c.sim).2);
    }
    // driving soft -> rigid -> soft at speed: how much the speed jumps
    let mut c = mk(11, 0.0, 600.0, 90.0);
    let d = c.def.clone();
    transition(&mut c.sim, &mut c.st, &d, Level::Rigid, &flat).unwrap();
    c.st.rigid.as_mut().unwrap().v = DVec3::X * 20.0;
    for (wi, wh) in c.st.shape.wheels.iter().enumerate() {
        c.sim.wheels[wi].omega = 20.0 / wh.radius;
    }
    transition(&mut c.sim, &mut c.st, &d, Level::Full, &flat).unwrap();
    c.sim.controls = Controls { throttle: 0.3, ..Default::default() };
    let mut fl = Fleet::default();
    run(&mut fl, std::slice::from_mut(&mut c), 2.0, &cfg, &flat, 0.0);
    for to in [Level::Rigid, Level::Full, Level::Light, Level::Full] {
        let before = (c.sim.com_v, c.sim.com.y);
        transition(&mut c.sim, &mut c.st, &d, to, &flat).unwrap();
        let mut worst: f64 = 0.0;
        let mut last = c.sim.com_v;
        for k in 0..30 {
            run(&mut fl, std::slice::from_mut(&mut c), 1.0 / 60.0, &cfg, &flat, 3.0 + k as f64 / 60.0);
            worst = worst.max((c.sim.com_v - last).length() * 60.0);
            last = c.sim.com_v;
        }
        println!("-> {to:?}: speed {:.2} -> {:.2} m/s, height {:.3} -> {:.3}, largest acceleration in the next 0.5 s {:.2} m/s^2, deformed {}", before.0.length(), c.sim.com_v.length(), before.1, c.sim.com.y, worst, c.sim.deformed());
    }
}

/// The drawn procedural car follows its pose at the Light and Rigid levels: every vertex of the visual, written by
/// flex::update from the nodes in the car frame and placed by the car frame (as vehicle/world.rs draws it), lies in
/// the car's box at its pose, upright, with the wheels on the ground. Regression test for traffic cars drawn flat,
/// tilted or sunk.
#[test]
fn drawn_procedural_car_follows_its_pose() {
    let cfg = PhysicsCfg::default();
    // a gentle slope with a bend
    let slope = |x: f64, z: f64| 0.04 * x + 0.02 * z;
    let pts: Vec<DVec3> = (0..=60).map(|k| {
        let x = k as f64 * 5.0;
        DVec3::new(x, 0.0, 10.0 * (x / 50.0).sin())
    }).collect();
    let path = VehPath::new(pts, vec![], false);
    for (kind, level) in [("sedan", Level::Light), ("van", Level::Light), ("sedan", Level::Rigid), ("hatch", Level::Rigid)] {
        let (p, t) = path.at(0.0);
        let mut c = car(1, kind, p.x, p.z, yaw_of(t).to_degrees(), &cfg);
        // stand it on the ground as world::spawn does
        let gap = c.sim.x.iter().map(|q| q.y - slope(q.x, q.z)).fold(f64::MAX, f64::min);
        c.sim.translate(DVec3::new(0.0, 0.05 - gap, 0.0));
        c.st = LevelState::new(&c.sim, &c.def, Level::Rigid);
        c.sim.ground = Ground::build(150.0, 0.0, 1.0, 400, &slope);
        let def = c.def.clone();
        c.st.set_path(Some(path.clone()), &c.sim);
        c.st.target_speed = 10.0;
        transition(&mut c.sim, &mut c.st, &def, level, &slope).unwrap();
        let mut vis = procedural::visual(&def, &[[0.5, 0.1, 0.1, 1.0]]);
        let rest_lo = def.nodes.iter().map(|n| n.pos.z).fold(f64::MAX, f64::min);
        let mut fleet = Fleet::default();
        for k in 0..(12 * 60) {
            let mut m = muts(std::slice::from_mut(&mut c));
            fleet.step(&mut m, 1.0 / 60.0, &cfg, &slope, k as f64 / 60.0);
            if k % 120 != 119 {
                continue;
            }
            // as vehicle/world.rs draw() does it
            let (f, o) = crate::vehicle::editor::car_frame(&c.sim);
            let ft = f.transpose();
            let local: Vec<glam::Vec3> = c.sim.x.iter().map(|x| (ft * (*x - o)).as_vec3()).collect();
            for (first, verts) in crate::vehicle::flex::update(&mut vis, &local, 0.0008) {
                for (i, v) in verts.iter().enumerate() {
                    vis.mesh.vertices[first as usize + i] = *v;
                }
            }
            let world: Vec<DVec3> = vis.mesh.vertices.iter().map(|v| o + f * glam::Vec3::from(v.pos).as_dvec3()).collect();
            let (pos, yaw, _) = c.st.pose(&c.sim);
            let fwd = DVec3::new(yaw.sin(), 0.0, -yaw.cos());
            let right = fwd.cross(DVec3::Y);
            let g = slope(pos.x, pos.z);
            let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
            let mut below = 0.0f64;
            for w in &world {
                let d = *w - pos;
                let l = DVec3::new(d.dot(right), w.y - slope(w.x, w.z), d.dot(fwd));
                lo = lo.min(l);
                hi = hi.max(l);
                below = below.max(slope(w.x, w.z) - w.y);
            }
            let s = procedural::spec(kind).unwrap();
            let height = hi.y - lo.y;
            let want_h = s.body_h + s.cabin_h + s.wheel_r * 0.75 - rest_lo.min(0.0);
            println!("{kind} {:?} t={:.0}s: pose y-ground {:.2}, drawn box across {:.2}..{:.2} up {:.2}..{:.2} along {:.2}..{:.2}, deepest {:.3}", level, k as f64 / 60.0, pos.y - g, lo.x, hi.x, lo.y, hi.y, lo.z, hi.z, below);
            // (the mirrors stand out by 13 cm each)
            assert!((hi.x - lo.x - s.width - 0.26).abs() < 0.15, "{kind} {level:?}: drawn width {:.2} (want {:.2})", hi.x - lo.x, s.width);
            assert!((hi.z - lo.z - s.length).abs() < 0.15, "{kind} {level:?}: drawn length {:.2} (want {:.2})", hi.z - lo.z, s.length);
            assert!((height - want_h).abs() < 0.2, "{kind} {level:?}: drawn height {height:.2} (want {want_h:.2})");
            assert!(below < 0.12, "{kind} {level:?}: drawn {below:.2} m into the ground");
            assert!(lo.y > -0.12 && lo.y < 0.15, "{kind} {level:?}: lowest drawn point {:.2} m from the ground", lo.y);
        }
    }
}

/// A queue of traffic cars near the viewer when the leader stops hard. Before `interact_only`, the policy promoted
/// close-following Light cars to Rigid ("near collision", and the rigid budget near the viewer), and the rigid
/// autopilot then ran into the car ahead. Traffic cars (interact_only) stay Light and never touch; a car that is
/// not traffic (the player's) next to them still makes them physical.
#[test]
fn traffic_queue_does_not_crash_when_the_leader_stops() {
    let mut cfg = PhysicsCfg::default();
    cfg.levels.min_dwell = 0.0;
    let path = VehPath::new(vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(600.0, 0.0, 0.0)], vec![], false);
    let run_queue = |interact_only: bool| -> (usize, usize) {
        let mut cars: Vec<Car> = (0..6).map(|k| car(k + 1, "sedan", 100.0 - k as f64 * 9.0, 0.0, 90.0, &cfg)).collect();
        for c in cars.iter_mut() {
            on_flat_ground(c);
            c.sim.ground = Ground::build(250.0, 0.0, 1.0, 600, &flat);
            let def = c.def.clone();
            c.st.set_path(Some(path.clone()), &c.sim);
            c.st.target_speed = 13.0;
            c.st.interact_only = interact_only;
            transition(&mut c.sim, &mut c.st, &def, Level::Light, &flat).unwrap();
            c.st.light.speed = 13.0;
        }
        let mut fleet = Fleet::default();
        let mut hits = 0;
        let mut rigid_seen = 0;
        for k in 0..(20 * 60) {
            let t = k as f64 / 60.0;
            if k == 3 * 60 {
                cars[0].st.target_speed = 0.0;
                // (a Light car brakes at its limit; make the stop sudden)
                cars[0].st.light.speed = 4.0;
            }
            let viewer = cars[2].st.pose(&cars[2].sim).0;
            let mut m = muts(&mut cars);
            fleet.policy(&mut m, viewer, &cfg.levels, &flat, t);
            rigid_seen = rigid_seen.max(m.iter().filter(|c| c.st.level.physical()).count());
            hits += fleet.step(&mut m, 1.0 / 60.0, &cfg, &flat, t).len();
        }
        (hits, rigid_seen)
    };
    let (old_hits, old_rigid) = run_queue(false);
    let (new_hits, new_rigid) = run_queue(true);
    println!("queue, leader stops hard: without interact_only {old_hits} collisions ({old_rigid} cars physical at once); traffic cars {new_hits} collisions ({new_rigid} physical)");
    assert!(old_rigid > 0, "without the flag the policy makes the queue physical near the viewer");
    assert_eq!(new_hits, 0, "traffic cars keep apart");
    assert_eq!(new_rigid, 0, "and stay Light near the viewer");
    // the player's car (not interact_only) beside them makes the near ones physical
    let mut cars: Vec<Car> = (0..3).map(|k| car(k + 1, "sedan", 50.0 - k as f64 * 9.0, 0.0, 90.0, &cfg)).collect();
    for (k, c) in cars.iter_mut().enumerate() {
        let def = c.def.clone();
        c.st.set_path(Some(path.clone()), &c.sim);
        c.st.interact_only = k > 0;
        if k == 0 {
            c.st.pinned = Some(Level::Full);
        }
        transition(&mut c.sim, &mut c.st, &def, if k == 0 { Level::Full } else { Level::Light }, &flat).unwrap();
    }
    let mut fleet = Fleet::default();
    let mut m = muts(&mut cars);
    fleet.policy(&mut m, DVec3::new(500.0, 0.0, 0.0), &cfg.levels, &flat, 0.0);
    let levels: Vec<Level> = m.iter().map(|c| c.st.level).collect();
    println!("beside a non-traffic car: {levels:?}");
    // (these test cars may run Full; a procedural traffic car's max_level makes it Rigid)
    assert!(levels[1].physical() && levels[2].physical(), "{levels:?}");
}
