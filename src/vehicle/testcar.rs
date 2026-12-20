//! A tiny vehicle written as a BeamNG mod (jbeam) for tests that need the whole chain without a real mod:
//! a stiff box on four pressure wheels, rear-wheel drive through a gearbox and a locked differential, with
//! springs and dampers named as BeamNG names them so the tuning finds them.

use super::assemble::{self, Options};
use super::def::VehicleDef;
use super::sim::{Ground, PhysicsCfg, Sim};
use super::tuning::{Live, Tuning};
use super::vfs::Vfs;
use glam::DVec3;
use serde_json::json;

const JBEAM: &str = r#"{
"tinycar": {
    "information": {"name": "Tiny test car", "authors": "autbot"},
    "slotType": "main",
    "refNodes": [["ref:", "back:", "left:", "up:"], ["c5", "c9", "c4", "c7"]],
    "variables": [
        ["name", "type", "unit", "category", "default", "min", "max", "title", "description"],
        ["$spring_F", "range", "N/m", "Suspension", 60000, 20000, 120000, "Spring Rate", "Spring stiffness", {"subCategory": "Front"}]
    ],
    "nodes": [
        ["id", "posX", "posY", "posZ"],
        {"nodeWeight": 50, "frictionCoef": 0.6, "collision": true, "group": "body"},
        ["c0", 0.7, -1.8, 0.45], ["c1", -0.7, -1.8, 0.45], ["c2", 0.7, -1.8, 1.0], ["c3", -0.7, -1.8, 1.0],
        ["c4", 0.7, -0.6, 0.45], ["c5", -0.7, -0.6, 0.45], ["c6", 0.7, -0.6, 1.0], ["c7", -0.7, -0.6, 1.0],
        ["c8", 0.7, 0.6, 0.45], ["c9", -0.7, 0.6, 0.45], ["c10", 0.7, 0.6, 1.0], ["c11", -0.7, 0.6, 1.0],
        ["c12", 0.7, 1.8, 0.45], ["c13", -0.7, 1.8, 0.45], ["c14", 0.7, 1.8, 1.0], ["c15", -0.7, 1.8, 1.0],
        {"nodeWeight": 8, "group": "axles"},
        ["fl1", 0.5, -1.3, 0.32], ["fl2", 0.8, -1.3, 0.32], ["fr1", -0.5, -1.3, 0.32], ["fr2", -0.8, -1.3, 0.32],
        ["rl1", 0.5, 1.3, 0.32], ["rl2", 0.8, 1.3, 0.32], ["rr1", -0.5, 1.3, 0.32], ["rr2", -0.8, 1.3, 0.32]
    ],
    "beams": [
        ["id1:", "id2:"],
        {"beamSpring": 3000000, "beamDamp": 250, "beamDeform": 150000, "beamStrength": 400000},
        ["c0","c1"], ["c2","c3"], ["c0","c2"], ["c1","c3"], ["c0","c3"], ["c1","c2"],
        ["c4","c5"], ["c6","c7"], ["c4","c6"], ["c5","c7"], ["c4","c7"], ["c5","c6"],
        ["c8","c9"], ["c10","c11"], ["c8","c10"], ["c9","c11"], ["c8","c11"], ["c9","c10"],
        ["c12","c13"], ["c14","c15"], ["c12","c14"], ["c13","c15"], ["c12","c15"], ["c13","c14"],
        ["c0","c4"], ["c1","c5"], ["c2","c6"], ["c3","c7"], ["c0","c6"], ["c1","c7"], ["c2","c4"], ["c3","c5"], ["c0","c5"], ["c2","c7"],
        ["c4","c8"], ["c5","c9"], ["c6","c10"], ["c7","c11"], ["c4","c10"], ["c5","c11"], ["c6","c8"], ["c7","c9"], ["c4","c9"], ["c6","c11"],
        ["c8","c12"], ["c9","c13"], ["c10","c14"], ["c11","c15"], ["c8","c14"], ["c9","c15"], ["c10","c12"], ["c11","c13"], ["c8","c13"], ["c10","c15"],
        {"beamSpring": 2000000, "beamDamp": 300, "beamDeform": 1e9, "beamStrength": "FLT_MAX"},
        ["fl1","fl2"], ["fl1","c0"], ["fl1","c4"], ["fl2","c0"], ["fl2","c4"], ["fl1","c2"], ["fl2","c6"], ["fl1","c1"],
        ["fr1","fr2"], ["fr1","c1"], ["fr1","c5"], ["fr2","c1"], ["fr2","c5"], ["fr1","c3"], ["fr2","c7"], ["fr1","c0"],
        ["rl1","rl2"], ["rl1","c8"], ["rl1","c12"], ["rl2","c8"], ["rl2","c12"], ["rl1","c10"], ["rl2","c14"], ["rl1","c9"],
        ["rr1","rr2"], ["rr1","c9"], ["rr1","c13"], ["rr2","c9"], ["rr2","c13"], ["rr1","c11"], ["rr2","c15"], ["rr1","c8"],
        {"beamSpring": "$spring_F", "beamDamp": 0, "beamDeform": 1e9, "beamStrength": "FLT_MAX", "beamPrecompression": 1.0},
        ["fl1","c2", {"name": "spring_FL"}], ["fr1","c3", {"name": "spring_FR"}],
        {"beamSpring": 45000},
        ["rl1","c10", {"name": "spring_RL"}], ["rr1","c11", {"name": "spring_RR"}],
        {"beamSpring": 0, "beamDamp": 3000, "beamDampRebound": 5000, "beamType": "|BOUNDED", "beamLimitSpring": 0, "beamShortBound": 0.5, "beamLongBound": 0.5},
        ["fl2","c6", {"name": "shock_FL"}], ["fr2","c7", {"name": "shock_FR"}], ["rl2","c14", {"name": "shock_RL"}], ["rr2","c15", {"name": "shock_RR"}]
    ],
    "pressureWheels": [
        ["name", "hubGroup", "group", "node1:", "node2:", "nodeArm:", "wheelDir"],
        {"radius": 0.32, "hubRadius": 0.2, "tireWidth": 0.2, "hubWidth": 0.2, "numRays": 16, "hasTire": true, "pressurePSI": 30,
         "wheelSideBeamSpring": 20000, "wheelSideBeamDamp": 25, "wheelReinfBeamSpring": 40000, "wheelReinfBeamDamp": 20,
         "wheelSideReinfBeamSpring": 120000, "wheelSideReinfBeamDamp": 30,
         "frictionCoef": 1.1, "slidingFrictionCoef": 0.9, "nodeWeight": 0.5, "hubNodeWeight": 0.8, "brakeTorque": 1200, "parkingTorque": 0},
        ["FL", "wheel_FL", "tire_FL", "fl1", "fl2", "c4", 1],
        ["FR", "wheel_FR", "tire_FR", "fr1", "fr2", "c5", -1],
        {"brakeTorque": 800, "parkingTorque": 1000},
        ["RL", "wheel_RL", "tire_RL", "rl1", "rl2", "c8", 1],
        ["RR", "wheel_RR", "tire_RR", "rr1", "rr2", "c9", -1]
    ],
    "powertrain": [
        ["type", "name", "inputName", "inputIndex"],
        ["combustionEngine", "mainEngine", "dummy", 0],
        ["manualGearbox", "gearbox", "mainEngine", 1],
        ["differential", "differential_R", "gearbox", 1, {"diffType": "locked"}],
        ["shaft", "wheelaxleRL", "differential_R", 1, {"connectedWheel": "RL"}],
        ["shaft", "wheelaxleRR", "differential_R", 2, {"connectedWheel": "RR"}]
    ],
    "mainEngine": {"torque": [[0, 0], [1000, 120], [3000, 170], [5000, 180], [6500, 150]], "idleRPM": 900, "maxRPM": 6500, "inertia": 0.12},
    "gearbox": {"gearRatios": [-3.5, 0, 3.5, 2.2, 1.5, 1.1, 0.9]},
    "differential_R": {"gearRatio": 3.9}
}
}"#;

/// The tiny car, assembled from its jbeam.
pub fn tiny_car(vars: &[(&str, f64)]) -> VehicleDef {
    let dir = std::env::temp_dir().join(format!("autbot_tinycar_{}_{}", std::process::id(), std::thread::current().name().unwrap_or("t").replace("::", "_")));
    let veh = dir.join("vehicles/tinycar");
    std::fs::create_dir_all(&veh).unwrap();
    std::fs::write(veh.join("tinycar.jbeam"), JBEAM).unwrap();
    let mut v = Vfs::default();
    v.mount(&dir).unwrap();
    let opts = Options { vars: vars.iter().map(|(k, x)| (k.to_string(), *x)).collect(), ..Default::default() };
    let d = assemble::assemble(&v, "tinycar", &opts).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    d
}

/// On flat ground, settled, handbrake off.
pub fn on_ground(d: &VehicleDef, cfg: &PhysicsCfg) -> Sim {
    let mut s = Sim::new(d, DVec3::ZERO, 0.0, cfg);
    let low = s.x.iter().map(|p| p.y).fold(f64::MAX, f64::min);
    s.translate(DVec3::new(0.0, 0.02 - low, 0.0));
    s.ground = Ground::build(0.0, 0.0, 1.0, 300, &|_, _| 0.0);
    for _ in 0..30 {
        s.advance(1.0 / 60.0, cfg);
    }
    s
}

/// Speed (m/s) after `secs` at full throttle.
fn launch(d: &VehicleDef, tuning: Option<Tuning>, secs: f64) -> (f64, Sim) {
    let cfg = PhysicsCfg::default();
    let mut s = on_ground(d, &cfg);
    let mut live = Live::new(d, &s);
    if let Some(t) = tuning {
        let r = live.apply(d, &mut s, t);
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    }
    s.controls.throttle = 1.0;
    let n = (secs * 60.0) as usize;
    for _ in 0..n {
        s.advance(1.0 / 60.0, &cfg);
        assert!(s.com.is_finite(), "the tiny car blew up");
    }
    (s.speed(), s)
}

#[test]
fn tiny_car_assembles_and_drives() {
    let d = tiny_car(&[]);
    assert_eq!(d.wheels.len(), 4, "{:?}", d.warnings);
    assert!(d.devices.len() >= 4);
    assert_eq!(d.variables.len(), 1);
    let (v, s) = launch(&d, None, 3.0);
    assert!(v > 3.0, "it moves forward: {v} m/s, gear {}", s.drivetrain.applied.gear);
}

#[test]
fn torque_and_gearing_change_acceleration() {
    let d = tiny_car(&[]);
    let t = |v: serde_json::Value| Some(Tuning::from_json(&v).unwrap());
    let (base, _) = launch(&d, None, 2.5);
    let (weak, _) = launch(&d, t(json!({"engine": {"torque_scale": 0.4}})), 2.5);
    let (strong, _) = launch(&d, t(json!({"engine": {"torque_scale": 1.6}, "tyres": {"grip": 1.6}})), 2.5);
    let (tall, _) = launch(&d, t(json!({"gearbox": {"ratios": [1.2, 1.0, 0.9]}})), 2.5);
    println!("2.5 s: stock {base:.2} m/s, 40 % torque {weak:.2}, 160 % torque and grip {strong:.2}, tall gears {tall:.2}");
    assert!(weak < base * 0.85, "less torque {weak} vs {base}");
    assert!(strong > base * 1.1, "more torque and grip {strong} vs {base}");
    assert!(tall < base * 0.85, "tall gears {tall} vs {base}");
}

#[test]
fn tuning_reaches_the_solver_and_does_not_drift() {
    let d = tiny_car(&[]);
    let cfg = PhysicsCfg::default();
    let mut s = on_ground(&d, &cfg);
    let mut live = Live::new(&d, &s);
    let imp = live.imported.clone();
    let susp = imp.suspension.clone().unwrap();
    assert_eq!(susp.front.as_ref().unwrap().spring_rate, Some(60000.0));
    assert_eq!(susp.rear.as_ref().unwrap().spring_rate, Some(45000.0));
    assert_eq!(imp.brakes.as_ref().unwrap().torque_nm, Some(4000.0));
    assert_eq!(imp.gearbox.as_ref().unwrap().final_drive, Some(3.9));
    assert_eq!(live.layout.springs.len(), 4);
    assert_eq!(live.layout.dampers.len(), 4);
    let spring_fl = d.beams.iter().position(|b| b.name == "spring_FL").unwrap();
    let shock_rl = d.beams.iter().position(|b| b.name == "shock_RL").unwrap();
    let k0 = s.beams[spring_fl].k;
    let rest0 = s.beams[spring_fl].rest;
    let t = Tuning::from_json(&json!({
        "suspension": {"front": {"spring_rate": 90000, "ride_height": 0.03}, "rear": {"rebound_damping": 10000}},
        "brakes": {"torque_nm": 6000, "bias_front": 0.7},
        "tyres": {"compound": "slick", "pressure_rear_psi": 26},
        "ballast": [{"mass_kg": 100, "position": [0, 0.1, 2.0]}],
        "damage": {"zones": {"front": {"deform": 2.0, "strength": 3.0}}},
    })).unwrap();
    for round in 0..3 {
        // applying the same tuning again changes nothing (values come from the spawn baseline)
        let r = live.apply(&d, &mut s, t.clone());
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        assert!((s.beams[spring_fl].k - k0 * 1.5).abs() < 1e-6 * k0, "round {round}");
        assert!((s.beams[spring_fl].rest - rest0 - 0.03).abs() < 1e-9, "ride height once, round {round}");
        assert!((s.beams[shock_rl].c_reb - 10000.0).abs() < 1.0 || s.beams[shock_rl].c_reb < 10000.0, "rebound");
    }
    let front: f64 = s.wheels[..2].iter().map(|w| w.def.brake_torque).sum();
    let all: f64 = s.wheels.iter().map(|w| w.def.brake_torque).sum();
    assert!((all - 6000.0).abs() < 1e-6 && (front / all - 0.7).abs() < 1e-9);
    assert_eq!(s.wheels[2].def.pressure_psi, 26.0);
    let tyre = d.nodes.iter().position(|n| n.tire).unwrap();
    assert!((s.fric[tyre] - 1.1 * 1.25).abs() < 1e-9);
    assert!((s.mass - d.mass() - 100.0).abs() < 1e-6);
    // the ballast at the back moves the weight back
    let eff = live.effective();
    let der = super::tuning::derived(&d, &eff, &s.m);
    let base = super::tuning::derived(&d, &live.imported, &d.nodes.iter().map(|n| n.mass).collect::<Vec<_>>());
    assert!(der["weight_distribution"]["rear"].as_f64().unwrap() > base["weight_distribution"]["rear"].as_f64().unwrap());
    println!("derived: {}", serde_json::to_string_pretty(&der).unwrap());
    // front beams are tougher
    let zi = super::tuning::ZONES.iter().position(|z| *z == "front").unwrap() as u8;
    let bi = live.layout.zone.iter().position(|z| *z == Some(zi)).unwrap();
    assert!(s.beams[bi].strength > d.beams[bi].strength * 2.9);
    // back to stock
    live.apply(&d, &mut s, Tuning::default());
    assert!((s.beams[spring_fl].k - k0).abs() < 1e-6 * k0);
    assert!((s.beams[spring_fl].rest - rest0).abs() < 1e-9);
    assert!((s.mass - d.mass()).abs() < 1e-6);
    // and it still drives
    s.controls.throttle = 1.0;
    s.controls.handbrake = 0.0;
    for _ in 0..60 {
        s.advance(1.0 / 60.0, &cfg);
    }
    assert!(s.com.is_finite());
}

#[test]
fn jbeam_vars_rebuild_the_springs() {
    let soft = tiny_car(&[]);
    let stiff = tiny_car(&[("$spring_F", 100000.0)]);
    let k = |d: &VehicleDef| d.beams.iter().find(|b| b.name == "spring_FL").unwrap().spring;
    assert_eq!(k(&soft), 60000.0);
    assert_eq!(k(&stiff), 100000.0);
    assert_eq!(stiff.variables[0].value, 100000.0);
    assert_eq!(stiff.variables[0].min, 20000.0);
}

#[test]
fn lights_follow_the_tiny_car() {
    let d = tiny_car(&[]);
    // no light props: stand-ins for every function
    let lamps = super::lights::lamps(&d);
    for f in [super::lights::F_LOWBEAM, super::lights::F_HIGHBEAM, super::lights::F_BRAKE, super::lights::F_REVERSE, super::lights::F_SIGNAL_L, super::lights::F_SIGNAL_R] {
        assert!(lamps.iter().any(|l| l.function == f), "lamp {f}");
    }
    // headlights point forward (-y), brake lights back
    let hl = lamps.iter().find(|l| l.function == super::lights::F_LOWBEAM).unwrap();
    assert!(hl.dir.y < -0.9 && hl.offset.length() < 0.8);
    let cfg = PhysicsCfg::default();
    let mut s = on_ground(&d, &cfg);
    let mut l = super::lights::LightState::new();
    s.controls.brake = 1.0;
    s.advance(1.0 / 60.0, &cfg);
    l.update(1.0 / 60.0, s.drivetrain.applied.brake, s.drivetrain.applied.gear, s.steer_now);
    assert!(l.mask() & (1 << super::lights::F_BRAKE) != 0, "brake lights with the pedal");
    // the dashboard reads the car
    let g = super::dash::gauges(&s, &l, 6500.0, true);
    assert_eq!(g.gear, "1");
    assert!(g.rpm > 500.0);
    // seats from the body size (no seat groups)
    let lay = super::seats::layout(&d, &Default::default());
    assert!(!lay.seats.is_empty());
    assert_eq!(lay.seats.iter().filter(|s| s.role == "driver").count(), 1);
}

#[test]
#[ignore]
fn tiny_car_debug() {
    let d = tiny_car(&[]);
    let cfg = PhysicsCfg::default();
    let mut s = on_ground(&d, &cfg);
    s.controls.throttle = 1.0;
    for k in 0..30 {
        for _ in 0..6 { s.advance(1.0 / 60.0, &cfg); }
        let a = s.drivetrain.applied;
        println!("t {:.1} v {:.2} gear {} rpm {:.0} clutch {:.2} te {:.0} w {:?}", (k + 1) as f64 * 0.1, s.speed(), a.gear, a.rpm, a.clutch, a.engine_torque,
            s.wheels.iter().map(|w| format!("{:.1}r/{}c/{:.0}N/{:.0}d", w.omega * w.def.radius, w.contacts, w.load, w.drive)).collect::<Vec<_>>());
    }
}

/// The editor on a real mod: `AUTBOT_TEST_MOD=/path/to/mod.zip cargo test --release editor_real_mod -- --ignored --nocapture`
#[test]
#[ignore]
fn editor_real_mod() {
    let path = std::env::var("AUTBOT_TEST_MOD").expect("set AUTBOT_TEST_MOD");
    let mut v = Vfs::default();
    v.mount(std::path::Path::new(&path)).unwrap();
    let m = v.models().into_iter().find(|m| m != "common").unwrap();
    let d = assemble::assemble(&v, &m, &Default::default()).unwrap();
    println!("{} / {}: {} nodes, {:.0} kg", d.name, d.config, d.nodes.len(), d.mass());
    let cfg = PhysicsCfg::default();
    let s = on_ground(&d, &cfg);
    let live = Live::new(&d, &s);
    let l = &live.layout;
    println!("axles {:?}", l.axles.iter().map(|a| (format!("{:.2}", a.0), a.1.iter().map(|w| d.wheels[*w].name.clone()).collect::<Vec<_>>())).collect::<Vec<_>>());
    println!("springs {} dampers {} anti-roll {} ({}), tyre nodes {}", l.springs.len(), l.dampers.len(), l.arb_torsion.len() + l.arb_beams.len(), l.found_by, l.tyre_nodes.len());
    for (zi, z) in super::tuning::ZONES.iter().enumerate() {
        print!("{z}: {}  ", l.zone.iter().filter(|x| **x == Some(zi as u8)).count());
    }
    println!();
    let imp = live.imported.clone();
    println!("imported: {}", serde_json::to_string(&json!({"engine": imp.engine.as_ref().map(|e| json!({"idle": e.idle_rpm, "limit": e.rev_limiter_rpm, "inertia": e.inertia})), "gearbox": imp.gearbox, "suspension": imp.suspension, "tyres": imp.tyres, "brakes": imp.brakes, "sound_cylinders": imp.sound.as_ref().map(|s| s.cylinders)})).unwrap());
    println!("variables: {:?}", d.variables.iter().map(|x| format!("{}={} [{}..{}] {}", x.name, x.value, x.min, x.max, x.category)).collect::<Vec<_>>());
    let der = super::tuning::derived(&d, &imp, &s.m);
    println!("derived: {}", serde_json::to_string(&der).unwrap());
    // 0-100 km/h, stock and with 50 % more torque
    let zero_100 = |t: Option<Tuning>| -> Option<f64> {
        let mut s = on_ground(&d, &cfg);
        let mut lv = Live::new(&d, &s);
        if let Some(t) = t {
            lv.apply(&d, &mut s, t);
        }
        s.controls.throttle = 1.0;
        s.controls.handbrake = 0.0;
        let t0 = s.time;
        while s.time - t0 < 25.0 {
            s.advance(1.0 / 60.0, &cfg);
            if s.speed() >= 100.0 / 3.6 {
                return Some(s.time - t0);
            }
        }
        println!("  reached {:.1} km/h", s.speed() * 3.6);
        None
    };
    let a = zero_100(None);
    let b = zero_100(Some(Tuning::from_json(&json!({"engine": {"torque_scale": 1.5}})).unwrap()));
    println!("0-100 km/h: stock {a:?} s, +50 % torque {b:?} s");
    // the drawn car: lamps, animated props, seats
    let vis = super::flex::build(&v, &d, &[[0.03, 0.12, 0.55, 1.0]]);
    let mut lamp_verts: std::collections::BTreeMap<&str, usize> = Default::default();
    for c in &vis.chunks {
        for x in &c.verts {
            if x.flags & 255 == super::materials::M_VEH_LAMP {
                *lamp_verts.entry(super::lights::FUNCTION_NAMES[((x.flags >> 20) & 255).min(9) as usize]).or_default() += 1;
            }
        }
    }
    println!("lamp vertices by function: {lamp_verts:?}");
    let lamps = super::lights::lamps(&d);
    println!("light sources: {:?}", lamps.iter().map(|l| format!("{}:{}", super::lights::FUNCTION_NAMES[l.function as usize], l.source)).collect::<Vec<_>>());
    println!("animated props: {}", super::dash::rigs(&vis));
    for c in vis.chunks.iter().filter(|c| c.rig.is_some()) {
        let r = c.rig.as_ref().unwrap();
        println!("  {} {}: pivot {:?} axis {:?}", c.name, r.func, r.pivot, r.axis);
    }
    let meshes: std::collections::HashMap<String, DVec3> = vis.chunks.iter().filter(|c| !c.verts.is_empty()).map(|c| (c.name.clone(), c.verts.iter().map(|x| glam::Vec3::from(x.pos).as_dvec3()).sum::<DVec3>() / c.verts.len() as f64)).collect();
    let lay = super::seats::layout(&d, &meshes);
    println!("seats: {}", serde_json::to_string_pretty(&super::seats::car_frame(&lay, super::tuning::ref_pos(&d))).unwrap());
}
