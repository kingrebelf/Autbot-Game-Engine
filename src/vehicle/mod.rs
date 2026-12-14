//! Vehicles: BeamNG mods imported as they are, driven by a soft-body (node and beam) simulation.
//!
//! - `vfs`: mod zips and folders, and a BeamNG installation's content, as one file system
//! - `jbeam`: the relaxed JSON BeamNG uses, and its `$variables` and expressions
//! - `assemble`: parts, slots and a `.pc` configuration into a `VehicleDef`
//! - `wheels`: hubs and air-filled tyres from `pressureWheels`
//! - `repair`: stand-ins for stock parts a mod relies on but does not ship

pub mod assemble;
pub mod dae;
pub mod def;
pub mod drivetrain;
pub mod jbeam;
pub mod repair;
pub mod sim;
pub mod vfs;
pub mod wheels;

#[cfg(test)]
mod tests {
    /// Assemble a real mod: `AUTBOT_TEST_MOD=/path/to/mod.zip cargo test assemble_real_mod -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn assemble_real_mod() {
        let path = std::env::var("AUTBOT_TEST_MOD").expect("set AUTBOT_TEST_MOD");
        let mut v = super::vfs::Vfs::default();
        v.mount(std::path::Path::new(&path)).unwrap();
        for m in v.models() {
            println!("model {m}: configs {:?}", super::assemble::configs(&v, &m));
            let t = std::time::Instant::now();
            let d = super::assemble::assemble(&v, &m, &Default::default()).unwrap();
            println!(
                "{} / {}: {} nodes {:.0} kg, {} beams, {} hydros, {} torsion, {} slides, {} tris, {} wheels, {} flex, {} props, {} devices in {:?}",
                d.name, d.config, d.nodes.len(), d.mass(), d.beams.len(), d.hydros.len(), d.torsion.len(), d.slides.len(), d.triangles.len(), d.wheels.len(), d.flexbodies.len(), d.props.len(), d.devices.len(), t.elapsed()
            );
            for w in &d.wheels {
                println!("  wheel {} r {:.3} w {:.3} hub {:.3} brake {} park {} psi {} tire {}", w.name, w.radius, w.width, w.hub_radius, w.brake_torque, w.parking_torque, w.pressure_psi, w.has_tire);
            }
            for x in &d.devices {
                println!("  device {} {} <- {} [{}]", x.kind, x.name, x.input, x.input_index);
            }
            // drop it on flat ground, let it settle, then drive
            let cfg = super::sim::PhysicsCfg::default();
            let mut sim = super::sim::Sim::new(&d, glam::DVec3::new(0.0, 0.0, 0.0), 0.0, &cfg);
            let low = sim.x.iter().map(|p| p.y).fold(f64::MAX, f64::min);
            sim.translate(glam::DVec3::new(0.0, 0.05 - low, 0.0));
            sim.ground = super::sim::Ground::build(0.0, 0.0, 1.0, 400, &|_, _| 0.0);
            println!("{}", sim.report());
            {
                // free floating, no gravity: the energy must not grow
                let mut fl = super::sim::Sim::new(&d, glam::DVec3::new(0.0, 100.0, 0.0), 0.0, &cfg);
                fl.gravity = 0.0;
                fl.step(1.0 / 2000.0, &cfg);
                let mut names: std::collections::BTreeMap<String, usize> = Default::default();
                for b in fl.beams.iter().filter(|b| (b.rest - b.rest0).abs() > b.rest0 * 0.01) {
                    let (na, nb) = (&d.nodes[b.a as usize].id, &d.nodes[b.b as usize].id);
                    *names.entry(format!("{na}-{nb} {:?} k {} rest0 {:.3} rest {:.3}", b.kind, b.k, b.rest0, b.rest)).or_default() += 1;
                }
                for (k, _) in names.iter().take(12) { println!("  bent at start: {k}"); }
                for k in 0..10 {
                    for _ in 0..200 { fl.step(1.0 / 2000.0, &cfg); }
                    let ke: f64 = (0..fl.x.len()).map(|i| 0.5 * fl.m[i] * fl.v[i].length_squared()).sum();
                    let fastest = (0..fl.x.len()).max_by(|&a, &b| fl.v[a].length().partial_cmp(&fl.v[b].length()).unwrap()).unwrap();
                    println!("float {k}: KE {ke:.1} J broken {} deformed {} fastest {} {:.2} m/s", fl.damage.broken, fl.deformed(), d.nodes[fastest].id, fl.v[fastest].length());
                }
            }
            for st in 0..4000 {
                sim.step(1.0 / 2000.0, &cfg);
                if let Some(i) = (0..sim.x.len()).find(|&i| !sim.x[i].is_finite() || !sim.v[i].is_finite()) {
                    println!("NaN at step {st} node {i} ({})", d.nodes[i].id);
                    let bad: Vec<_> = sim.beams.iter().filter(|b| (b.a as usize == i || b.b as usize == i)).map(|b| (d.nodes[b.a as usize].id.clone(), d.nodes[b.b as usize].id.clone(), b.k, b.c, b.rest, b.kind, b.force)).collect();
                    println!("{bad:?}");
                    panic!("nan");
                }
            }
            let t = std::time::Instant::now();
            for k in 0..40 {
                if k == 12 { sim.controls.throttle = 1.0; }
                if k == 28 { sim.controls.throttle = 0.0; sim.controls.brake = 1.0; }
                if k == 36 { sim.controls.brake = 0.0; sim.controls.steer = 0.0; }
                for _ in 0..15 { sim.advance(1.0 / 60.0, &cfg); }
                let a = &sim.drivetrain.applied;
                println!("t {:5.2} com {:7.2} {:6.3} {:7.2} v {:6.2} m/s gear {} rpm {:5.0} clutch {:.2} thr {:.2} brk {:.2} w {:?} broken {} deformed {} te {:.0} drive {:?}",
                    sim.time, sim.com.x, sim.com.y, sim.com.z, sim.speed(), a.gear, a.rpm, a.clutch, a.throttle, a.brake,
                    sim.wheels.iter().map(|w| format!("{:.0}r/{}c/{:.0}N/{:.1}s", w.omega, w.contacts, w.load, w.slip)).collect::<Vec<_>>(), sim.damage.broken, sim.deformed(), a.engine_torque, sim.wheels.iter().map(|w| w.drive.round()).collect::<Vec<_>>());
                assert!(sim.com.is_finite(), "simulation blew up");
            }
            println!("10 s simulated in {:?}", t.elapsed());
            println!("missing: {:?}\nsubstitutes: {:#?}\nwarnings: {:?}", d.missing, d.substitutes, d.warnings.iter().take(20).collect::<Vec<_>>());
        }
    }
}
