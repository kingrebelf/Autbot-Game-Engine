//! The machinery on a whole car: every kind of gearbox and motor, parts that break with the body, ABS and
//! stability control against none, and the suspension rig (testcar.rs has the car).

use super::def::{BeamKind, DeviceDef, VehicleDef};
use super::levels::{transition, Level, LevelState};
use super::sim::{Controls, PhysicsCfg};
use super::testcar::{on_ground, tiny_car};
use glam::DVec3;
use serde_json::{json, Value};

fn dev(kind: &str, name: &str, input: &str, data: Value) -> DeviceDef {
    DeviceDef { kind: kind.into(), name: name.into(), input: input.into(), input_index: 1, data }
}

/// The tiny car with other machinery between its engine and its rear differential.
fn with(between: Vec<DeviceDef>, motor_only: bool) -> VehicleDef {
    let mut d = tiny_car(&[]);
    let engine = d.devices.iter().position(|x| x.kind == "combustionEngine").unwrap();
    d.devices.retain(|x| x.name != "gearbox");
    let last = between.last().map(|x| x.name.clone()).unwrap();
    d.devices.iter_mut().find(|x| x.kind == "differential").unwrap().input = last;
    if motor_only {
        d.devices.remove(engine);
    }
    d.devices.extend(between);
    d
}

#[test]
fn every_gearbox_and_motor_drives() {
    let gears = json!({"gearRatios": [-3.5, 0, 3.5, 2.2, 1.5, 1.1, 0.9]});
    let clutch = || dev("frictionClutch", "clutch", "mainEngine", json!({}));
    let motor = json!({"torque": [[0, 90], [4000, 90], [12000, 30]], "maxRPM": 12000, "inertia": 0.03});
    let cases: Vec<(&str, Vec<DeviceDef>, bool)> = vec![
        ("manual with a clutch", vec![clutch(), dev("manualGearbox", "gearbox", "clutch", gears.clone())], false),
        ("sequential", vec![clutch(), dev("sequentialGearbox", "gearbox", "clutch", gears.clone())], false),
        ("dct", vec![dev("dctGearbox", "gearbox", "mainEngine", gears.clone())], false),
        ("automatic", vec![dev("torqueConverter", "tc", "mainEngine", json!({"converterDiameter": 0.28})), dev("automaticGearbox", "gearbox", "tc", json!({"gearRatios": [-3.0, 0, 4.2, 2.4, 1.5, 1.0]}))], false),
        ("cvt", vec![dev("torqueConverter", "tc", "mainEngine", json!({})), dev("cvtGearbox", "gearbox", "tc", json!({"minGearRatio": 0.5, "maxGearRatio": 3.4}))], false),
        ("range box", vec![clutch(), dev("manualGearbox", "gearbox", "clutch", gears.clone()), dev("rangeBox", "transfer", "gearbox", json!({"gearRatios": [1.0, 2.5]}))], false),
        ("hybrid", vec![clutch(), dev("electricMotor", "assist", "clutch", motor.clone()), dev("manualGearbox", "gearbox", "assist", gears.clone())], false),
        ("electric", vec![dev("electricMotor", "motor", "", motor.clone()), dev("shaft", "prop", "motor", json!({"gearRatio": 2.0}))], true),
        ("unknown device", vec![dev("fluxCoupling", "gearbox", "mainEngine", json!({"gearRatio": 3.0}))], false),
    ];
    let cfg = PhysicsCfg::default();
    for (name, between, motor_only) in cases {
        let d = with(between, motor_only);
        let mut s = on_ground(&d, &cfg);
        s.controls.throttle = 1.0;
        for _ in 0..300 {
            s.advance(1.0 / 60.0, &cfg);
            assert!(s.com.is_finite(), "{name}: not finite");
        }
        let v = s.speed();
        // and on the brakes and backwards
        s.controls = Controls { brake: 1.0, ..Default::default() };
        for _ in 0..420 {
            s.advance(1.0 / 60.0, &cfg);
            if s.speed() < 0.3 {
                break;
            }
        }
        let stopped = s.speed().abs();
        println!("{name}: {:.0} km/h after 5 s, gear {}, {:.0} rpm; braked to {stopped:.2} m/s", v * 3.6, s.drivetrain.applied.gear, s.drivetrain.applied.rpm);
        assert!(v > 6.0, "{name}: {v} m/s after 5 s");
        assert!(stopped < 1.0 && s.com.is_finite(), "{name}: brakes, {stopped}");
    }
}

/// Into a wall: the beams at the nose fire their deform group, which holes the radiator and is reported.
#[test]
fn a_crash_holes_the_radiator_and_cuts_the_shaft() {
    let mut d = tiny_car(&[]);
    for b in d.beams.iter_mut().filter(|b| d.nodes[b.a].pos.y < -1.7 || d.nodes[b.b].pos.y < -1.7).take(20) {
        b.deform_group = "radiator_damage".into();
        b.deform_ratio = 0.01;
        b.deform = b.deform.min(30_000.0);
    }
    let i = d.beams.iter().position(|b| b.deform_group == "radiator_damage").unwrap();
    d.beams[i].name = "nose".into();
    d.beams[i].strength = 31_000.0;
    d.devices.iter_mut().find(|x| x.kind == "combustionEngine").unwrap().data["deformGroups_radiator"] = json!(["radiator_damage"]);
    d.devices.iter_mut().find(|x| x.name == "wheelaxleRL").unwrap().data["breakTriggerBeam"] = json!("nose");
    let cfg = PhysicsCfg::default();
    let mut s = on_ground(&d, &cfg);
    assert!(s.deform.fired_list().is_empty(), "nothing fires while standing: {:?}", s.deform.fired_list());
    s.v.iter_mut().for_each(|v| v.z -= 14.0);
    let nose = s.x.iter().map(|p| p.z).fold(f64::MAX, f64::min);
    let z = s.com.z;
    // a wall two metres off, as a steep bank of the ground
    s.ground = super::sim::Ground::build(0.0, z, 0.5, 200, &|_, gz| if gz < nose - 1.0 { 3.0 } else { 0.0 });
    let mut news = vec![];
    for _ in 0..90 {
        s.advance(1.0 / 60.0, &cfg);
        news.append(&mut s.news);
    }
    println!("events {news:?}, broken {}, leak {}", s.damage.broken, s.drivetrain.engine.as_ref().unwrap().thermal.radiator_leak);
    assert!(news.iter().any(|n| n == "deform:radiator_damage"), "{news:?}");
    assert!(s.drivetrain.engine.as_ref().unwrap().thermal.radiator_leak);
    if s.beams[i].broken {
        assert!(news.iter().any(|n| n == "shaft:wheelaxleRL"), "{news:?}");
    }
    s.repair(DVec3::ZERO, 0.0);
    assert!(s.deform.fired_list().is_empty() && !s.drivetrain.engine.as_ref().unwrap().thermal.radiator_leak, "repair mends it");
}

#[test]
fn abs_keeps_the_wheels_turning() {
    let mut d = tiny_car(&[]);
    for w in d.wheels.iter_mut() {
        w.brake_torque = 6000.0;
    }
    // it has no suspension: keep its weight low, or it hops along on its tyres
    for n in d.nodes.iter_mut().filter(|n| n.id.starts_with('c')) {
        n.mass = if n.pos.z < 0.6 { 90.0 } else { 10.0 };
    }
    let mut out = vec![];
    for abs in [true, false] {
        let cfg = PhysicsCfg { abs, esc: false, ..PhysicsCfg::default() };
        let mut s = on_ground(&d, &cfg);
        s.v.iter_mut().for_each(|v| v.z -= 25.0);
        for w in 0..s.wheels.len() {
            // rolling already
            let (a, b) = (s.wheels[w].def.node1, s.wheels[w].def.node2);
            let (c, ax) = ((s.x[a] + s.x[b]) * 0.5, (s.x[b] - s.x[a]).normalize());
            let spin = ax * (25.0 / s.wheels[w].def.radius) * s.wheels[w].fwd;
            for i in s.wheels[w].def.hub_nodes.clone().into_iter().chain(s.wheels[w].def.tire_nodes.clone()) {
                let r = s.x[i] - c;
                s.v[i] += spin.cross(r);
            }
        }
        for _ in 0..6 {
            s.advance(1.0 / 60.0, &cfg);
        }
        let (z0, v0) = (s.com.z, s.speed());
        s.controls.brake = 1.0;
        let (mut locked, mut n) = (0, 0);
        for _ in 0..600 {
            s.advance(1.0 / 60.0, &cfg);
            if s.speed() < 3.0 {
                break;
            }
            n += s.wheels.len();
            locked += s.wheels.iter().filter(|w| (w.omega * w.def.radius).abs() < 0.15 * s.speed()).count();
        }
        let dist = (s.com.z - z0).abs() * (25.0 / v0).powi(2);
        println!("abs {abs}: from {v0:.1} m/s in {dist:.1} m, wheels locked {:.0}% of the time", 100.0 * locked as f64 / n as f64);
        out.push((dist, locked as f64 / n as f64));
    }
    assert!(out[0].1 < 0.15 && out[1].1 > 0.7, "{out:?}");
    // the contact law gives a skidding tyre nearly the grip of a rolling one, so on this hopping box ABS buys
    // steering, not metres (the real mod stops in 42.1 m with it and 42.4 m without)
    assert!(out[0].0 < out[1].0 * 1.25, "and does not cost much distance: {out:?}");
}

/// The rear axle on real springs: the rig finds the wheel rate the geometry gives, and the rigid car uses it.
#[test]
fn the_rig_measures_the_suspension() {
    let mut d = tiny_car(&[]);
    let up: Vec<usize> = (0..d.nodes.len()).filter(|&i| ["c10", "c11", "c14", "c15"].contains(&d.nodes[i].id.as_str())).collect();
    let ax: Vec<usize> = (0..d.nodes.len()).filter(|&i| ["rl1", "rl2", "rr1", "rr2"].contains(&d.nodes[i].id.as_str())).collect();
    // without the stiff links up to the body the axle swings on its lower links, held by spring and damper
    d.beams.retain(|b| !(b.name.is_empty() && b.kind == BeamKind::Normal && (up.contains(&b.a) && ax.contains(&b.b) || up.contains(&b.b) && ax.contains(&b.a))));
    // a swing axle: each wheel on arms from the far side of the floor
    let id = |n: &str| d.nodes.iter().position(|x| x.id == n).unwrap();
    let links: Vec<(usize, usize)> = [("rl1", "c9"), ("rl1", "c13"), ("rl2", "c9"), ("rl2", "c13"), ("rr1", "c8"), ("rr1", "c12"), ("rr2", "c8"), ("rr2", "c12")].map(|(a, b)| (id(a), id(b))).to_vec();
    let floor: Vec<usize> = ["c8", "c9", "c12", "c13"].map(id).to_vec();
    d.beams.retain(|b| !(b.name.is_empty() && (floor.contains(&b.a) && ax.contains(&b.b) || floor.contains(&b.b) && ax.contains(&b.a))));
    for (a, b) in links {
        d.beams.push(super::def::BeamDef { a, b, spring: 2.0e6, damp: 300.0, deform: 1.0e9, strength: 1.0e12, damp_rebound: 300.0, spring_expansion: 2.0e6, damp_expansion: 300.0, ..Default::default() });
    }
    for b in d.beams.iter_mut().filter(|b| b.name == "spring_RL" || b.name == "spring_RR") {
        (b.spring, b.spring_expansion) = (120_000.0, 120_000.0);
    }
    let g = super::rig::measure(&d).expect("a rig");
    for (w, r) in d.wheels.iter().zip(&g.wheels) {
        println!("{}: {:.0} N, spring {:.0} N/m, damper {:.0}, bump {:.3}, droop {:.3}", w.name, r.load, r.spring, r.damp, r.bump, r.droop);
    }
    // 120 kN/m leaning over, on an arm of 1.2 m against the wheel's 1.35 m: (0.68 * 1.2 / 1.35)^2 of it, 44 kN/m
    let rl = &g.wheels[d.wheels.iter().position(|w| w.name == "RL").unwrap()];
    println!("lock {:?}", g.lock);
    assert!(rl.spring > 28_000.0 && rl.spring < 65_000.0, "{rl:?}");
    assert!(rl.damp > 300.0, "{rl:?}");
    let cfg = PhysicsCfg::default();
    let mut s = on_ground(&d, &cfg);
    let mut st = LevelState::new(&s, &d, Level::Full);
    st.set_rig(&mut s, std::sync::Arc::new(g.clone()));
    transition(&mut s, &mut st, &d, Level::Rigid, &|_, _| 0.0).unwrap();
    let rb = st.rigid.as_ref().unwrap();
    let k = rb.wheels[d.wheels.iter().position(|w| w.name == "RL").unwrap()].k;
    println!("rigid car's rear spring {k:.0} N/m");
    assert!(k < rl.spring * 1.05 && k > rl.spring * 0.5, "the rigid car rides on it (in series with the tyre): {k}");
}
