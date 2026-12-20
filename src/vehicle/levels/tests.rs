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

fn run(fleet: &mut Fleet, cars: &mut [Car], seconds: f64, cfg: &PhysicsCfg, ground: &dyn Fn(f64, f64) -> f64, t0: f64) -> Vec<CollisionEvent> {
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
    assert!(vrel < 0.5, "still closing at {vrel} m/s");
    assert_eq!(ev.len(), 1, "one collision event: {ev:?}");
    assert!(ev[0].closing_speed > 25.0 && ev[0].impulse > 0.0, "{ev:?}");
}

#[test]
fn fast_car_does_not_pass_through_another() {
    let cfg = PhysicsCfg::default();
    // 45 m/s (162 km/h) into a car standing still, a little off centre
    let mut cars = vec![car(1, "sedan", -4.0, 0.0, 90.0, &cfg), car(2, "hatch", 3.0, 0.6, 90.0, &cfg)];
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
    // dent it first, so there is a shape to keep
    c.sim.beams[0].rest *= 0.9;
    for _ in 0..400 {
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
    assert!((rb.v - v).length() < 1e-6 && (rb.w - w).length() < 1e-6, "rigid motion {:?} {:?}", rb.v, rb.w);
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
    run(&mut fleet, std::slice::from_mut(&mut c), 4.0, &cfg, &flat, 9.0);
    println!("after braking: {:.2} m/s", c.sim.com_v.length());
    assert!(c.sim.com_v.length() < 0.5, "stops: {}", c.sim.com_v.length());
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

fn pc(id: u32, d: f64, level: Level) -> PolicyCar {
    PolicyCar { id, pos: DVec3::new(d, 0.0, 0.0), vel: DVec3::ZERO, yaw: 0.0, half_len: 2.2, half_w: 0.9, level, max_level: Level::Full, pinned: None, has_path: false, controlled: false, last_contact: f64::NEG_INFINITY, since: -100.0 }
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
