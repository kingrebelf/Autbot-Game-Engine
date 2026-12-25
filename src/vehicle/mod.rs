//! Vehicles: BeamNG mods imported as they are, driven by a soft-body (node and beam) simulation.
//!
//! - `vfs`: mod zips and folders, and a BeamNG installation's content, as one file system
//! - `jbeam`: the relaxed JSON BeamNG uses, and its `$variables` and expressions
//! - `assemble`: parts, slots and a `.pc` configuration into a `VehicleDef`
//! - `wheels`: hubs and air-filled tyres from `pressureWheels`
//! - `drivetrain` (pedals, gears, clutch), `engine` (torque, boost, heat, fuel, damage), `driveline` (shafts and
//!   differentials as a flat plan), `aids` (brakes, ABS, ESC, traction control), `deform` (what breaks when a
//!   deform group fires)
//! - `repair`: stand-ins for stock parts a mod relies on but does not ship
//! - `tuning`: the editable overlay (engine, gearbox, suspension, tyres, brakes, aero, ballast, damage
//!   zones, paint, sound, boat and aircraft profiles) and how it is applied to a running vehicle
//! - `lights`, `dash`, `seats`, `sound`, `profiles`: functional lights, the dashboard and animated props,
//!   seats and entry points, the engine voice, the extra forces of a tuning
//! - `editor`: the agent tools of the vehicle editor and the hooks world.rs calls
//! - `levels`: simulation levels (full soft body, rigid, light, abstract), their policy, and stepping all
//!   vehicles together; `collide`: vehicle-to-vehicle collisions; `procedural`: built-in traffic cars;
//!   `fleet`: the levels' tools and the Rust API a traffic AI drives; `decks`: the drawn road surfaces cars drive on

pub mod aids;
pub mod beams;
pub mod bend;
pub mod grip;
pub mod assemble;
pub mod bodies;
pub mod collide;
pub mod dae;
pub mod dash;
pub mod decks;
pub mod def;
pub mod deform;
pub mod driveline;
pub mod drivetrain;
pub mod editor;
pub mod engine;
pub mod fleet;
pub mod flex;
pub mod jbeam;
pub mod levels;
pub mod lights;
pub mod materials;
pub mod procedural;
pub mod profiles;
pub mod repair;
pub mod rig;
pub mod seats;
mod dampers;
mod stability;
pub mod sim;
pub mod sound;
pub mod stray;
pub mod spray;
#[cfg(test)]
mod testcar;
#[cfg(test)]
mod machine_tests;
#[cfg(test)]
mod sweep;
pub mod tuning;
pub mod vfs;
pub mod water;
pub mod wheels;
pub mod world;

#[cfg(test)]
mod tests {
    /// Assemble a real mod: `AUTBOT_TEST_MOD=/path/to/mod.zip cargo test assemble_real_mod -- --ignored --nocapture`
    #[test]
    fn door_couplers_start_latched() {
        let dir = std::env::temp_dir().join(format!("autbot-coupler-{}", std::process::id()));
        let m = dir.join("vehicles/latchy");
        std::fs::create_dir_all(&m).unwrap();
        std::fs::write(
            m.join("latchy.jbeam"),
            r#"{"latchy": {"information": {"name": "Latchy"}, "slotType": "main",
                "controller": [["fileName"], ["advancedCouplerControl", {"name": "door_coupler"}]],
                "door_coupler": {"groupType": "autoCoupling", "couplerNodes": [
                    ["cid1", "cid2", "autoCouplingStrength", "autoCouplingRadius", "autoCouplingLockRadius", "autoCouplingSpeed", "couplingStartRadius", "breakGroup"],
                    ["q1", "d1", 35000, 0.01, 0.005, 0.2, 0.1, "door_latch"],
                    ["q2", "d2", 35000, 0.01, 0.005, 0.2, 0.1, "door_latch"]]},
                "nodes": [["id", "posX", "posY", "posZ"], {"nodeWeight": 10},
                    ["q1", 0, 0, 0.5], ["q2", 0, 1, 0.5], ["d1", 0, 0, 0.5], ["d2", 0.5, 1, 0.5], ["h", 1, 0, 0.5]],
                "beams": [["id1:", "id2:"], ["q1", "q2"], ["q1", "h"], ["q2", "h"], ["d1", "h"]]}}"#,
        )
        .unwrap();
        let mut v = super::vfs::Vfs::default();
        v.mount(&dir).unwrap();
        let d = super::assemble::assemble(&v, "latchy", &Default::default()).unwrap();
        // q1/d1 meet (closed): latched; q2/d2 are 0.5 m apart (open): not
        assert_eq!(d.latches, 1);
        let latch = d.beams.iter().find(|b| b.name == "door_coupler:latch").expect("latch beam");
        assert_eq!(latch.break_group, "door_latch");
        assert!((latch.strength - 35000.0).abs() < 1e-6);
        let _ = std::fs::remove_dir_all(&dir);
    }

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
                    let bad: Vec<_> = sim.beams.iter().filter(|b| (b.a as usize == i || b.b as usize == i)).map(|b| (d.nodes[b.a as usize].id.clone(), d.nodes[b.b as usize].id.clone(), b.k, b.c, b.rest, b.kind)).collect();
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

    /// Read the meshes of a real mod: `AUTBOT_TEST_MOD=... cargo test load_real_meshes -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn load_real_meshes() {
        let path = std::env::var("AUTBOT_TEST_MOD").expect("set AUTBOT_TEST_MOD");
        let mut v = super::vfs::Vfs::default();
        v.mount(std::path::Path::new(&path)).unwrap();
        for m in v.models() {
            let d = super::assemble::assemble(&v, &m, &Default::default()).unwrap();
            let wanted: std::collections::HashSet<String> = d.flexbodies.iter().map(|f| f.mesh.clone()).chain(d.props.iter().map(|p| p.mesh.clone())).collect();
            println!("mesh files {:?} materials {:?}", d.mesh_files, d.material_files);
            for f in &d.mesh_files {
                let t = std::time::Instant::now();
                let Ok(text) = v.read_text(f) else { println!("cannot read {f}"); continue };
                let meshes = super::dae::load(&text, Some(&wanted)).unwrap();
                let verts: usize = meshes.iter().map(|m| m.vertices()).sum();
                let tris: usize = meshes.iter().flat_map(|m| m.parts.iter()).map(|p| p.idx.len() / 3).sum();
                println!("{f}: {} meshes, {verts} verts, {tris} tris in {:?}", meshes.len(), t.elapsed());
                let found: std::collections::HashSet<_> = meshes.iter().map(|m| m.name.clone()).collect();
                let mut miss: Vec<_> = wanted.iter().filter(|w| !found.contains(*w)).collect();
                miss.sort();
                println!("  not found: {miss:?}");
                // winding against the given normals: positive = counter-clockwise seen from where the normal points
                let (mut agree, mut disagree) = (0usize, 0usize);
                for m in &meshes {
                    for p in &m.parts {
                        for t in p.idx.chunks(3) {
                            let (a, b, c) = (p.pos[t[0] as usize], p.pos[t[1] as usize], p.pos[t[2] as usize]);
                            let n = p.nrm[t[0] as usize] + p.nrm[t[1] as usize] + p.nrm[t[2] as usize];
                            if (b - a).cross(c - a).dot(n) > 0.0 { agree += 1 } else { disagree += 1 }
                        }
                    }
                }
                println!("  winding agrees with normals: {agree}, disagrees: {disagree}");
                let mut mats: std::collections::BTreeMap<String, usize> = Default::default();
                for p in meshes.iter().flat_map(|m| m.parts.iter()) { *mats.entry(p.material.clone()).or_default() += p.idx.len() / 3; }
                println!("  materials: {mats:?}");
            }
        }
    }

    /// The drawn vehicle: `AUTBOT_TEST_MOD=... cargo test build_real_visual -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn build_real_visual() {
        let path = std::env::var("AUTBOT_TEST_MOD").expect("set AUTBOT_TEST_MOD");
        let mut v = super::vfs::Vfs::default();
        v.mount(std::path::Path::new(&path)).unwrap();
        let m = v.models()[0].clone();
        let d = super::assemble::assemble(&v, &m, &Default::default()).unwrap();
        let t = std::time::Instant::now();
        let mut vis = super::flex::build(&v, &d, &[[0.03, 0.12, 0.55, 1.0]]);
        println!("built in {:?}: {} tris, {} chunks", t.elapsed(), vis.triangles, vis.chunks.len());
        // every flexbody's vertices against the box of its nodes (what vehicle_info reports as flexbody_placement)
        for p in &vis.placement {
            println!("  placement {:30} ({}) as read {:.0}% outside, centre {:.2} m off; used '{}' ({:.0}% outside); rebound {} of {}, max coefficient {:.1}; pos {:?} rot {:?} scale {:?} node {:?}", p.mesh, p.part, p.outside_as_read * 100.0, p.offset_as_read_m, p.used, p.outside_used * 100.0, p.rebound, p.vertices, p.max_coefficient, p.jbeam_pos, p.jbeam_rot, p.jbeam_scale, p.node_translation);
        }
        println!("{} of {} flexbodies needed a note", vis.placement.len(), d.flexbodies.len());
        let cfg = super::sim::PhysicsCfg::default();
        let sim = super::sim::Sim::new(&d, glam::DVec3::ZERO, 0.7, &cfg);
        let (fwd, up, left) = sim.axes();
        let f = glam::DMat3::from_cols(-left, up, -fwd);
        let o = sim.x[sim.refn[0]];
        let local: Vec<glam::Vec3> = sim.x.iter().map(|x| (f.transpose() * (*x - o)).as_vec3()).collect();
        let out = super::flex::update(&mut vis, &local, 0.0);
        {
            // settle on flat ground for 2 s and see how far nodes and vertices move in the car's frame
            let mut sim2 = super::sim::Sim::new(&d, glam::DVec3::ZERO, 0.7, &cfg);
            let low = sim2.x.iter().map(|p| p.y).fold(f64::MAX, f64::min);
            sim2.translate(glam::DVec3::new(0.0, 0.05 - low, 0.0));
            sim2.ground = super::sim::Ground::build(0.0, 0.0, 1.0, 200, &|_, _| 0.0);
            sim2.controls.handbrake = 1.0;
            for _ in 0..120 { sim2.advance(1.0 / 60.0, &cfg); }
            let (fwd, up, left) = sim2.axes();
            let f2 = glam::DMat3::from_cols(-left, up, -fwd);
            let o2 = sim2.x[sim2.refn[0]];
            let local2: Vec<glam::Vec3> = sim2.x.iter().map(|x| (f2.transpose() * (*x - o2)).as_vec3()).collect();
            let mut dn: Vec<(f32, usize)> = local.iter().zip(local2.iter()).enumerate().map(|(i, (a, b))| ((*a - *b).length(), i)).collect();
            dn.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
            println!("node displacement after settling: max {:.3} m ({}), 10th {:.3}, median {:.3}", dn[0].0, d.nodes[dn[0].1].id, dn[10].0, dn[dn.len() / 2].0);
            for c in vis.chunks.iter_mut() { c.dirty = true; }
            let out2 = super::flex::update(&mut vis, &local2, 0.0);
            for ((ch, (_, a)), (_, b)) in vis.chunks.iter().zip(out.iter()).zip(out2.iter()) {
                let mut m = 0.0f32;
                let mut sum = 0.0f32;
                for (x, y) in a.iter().zip(b.iter()) { let dd = (glam::Vec3::from(x.pos) - glam::Vec3::from(y.pos)).length(); m = m.max(dd); sum += dd; }
                let maxc = ch.binds.iter().map(|b| b.c.iter().fold(0.0f32, |m, x| m.max(x.abs()))).fold(0.0f32, f32::max);
                if m > 0.02 { println!("  moved {:40} max {:.3} mean {:.3}  max coefficient {:.1}", ch.name, m, sum / a.len().max(1) as f32, maxc); }
            }
        }
        // triangles keep their shape at rest (edge lengths against the mesh as built)
        for (ch, (_, verts)) in vis.chunks.iter().zip(out.iter()) {
            let mut worst = 0.0f32;
            let first = ch.first as usize;
            let n = verts.len();
            for t in vis.mesh.indices.chunks(3) {
                let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
                if a < first || a >= first + n { continue; }
                for (i, j) in [(a, b), (b, c), (c, a)] {
                    let l0 = (glam::Vec3::from(vis.mesh.vertices[i].pos) - glam::Vec3::from(vis.mesh.vertices[j].pos)).length();
                    let l1 = (glam::Vec3::from(verts[i - first].pos) - glam::Vec3::from(verts[j - first].pos)).length();
                    worst = worst.max((l1 - l0).abs());
                }
            }
            if worst > 0.005 { println!("  shape changed at rest: {} by {:.3} m", ch.name, worst); }
        }
        for (ch, (_, verts)) in vis.chunks.iter().zip(out.iter()) {
            let n = verts.len();
            let mut lo = glam::Vec3::splat(f32::MAX);
            let mut hi = glam::Vec3::splat(f32::MIN);
            for x in verts { lo = lo.min(glam::Vec3::from(x.pos)); hi = hi.max(glam::Vec3::from(x.pos)); }
            println!("  {:40} {:6} verts  box {:?} .. {:?}", ch.name, n, (lo * 100.0).round() / 100.0, (hi * 100.0).round() / 100.0);
        }
        // the flexbody list of the configuration
        for fl in &d.flexbodies { if !vis.chunks.iter().any(|c| c.name == fl.mesh) { println!("  not drawn: {} ({})", fl.mesh, fl.part); } }
    }

    /// A crash into a wall: `AUTBOT_TEST_MOD=... cargo test crash_real_mod -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn crash_real_mod() {
        let path = std::env::var("AUTBOT_TEST_MOD").expect("set AUTBOT_TEST_MOD");
        let speed: f64 = std::env::var("AUTBOT_TEST_SPEED").ok().and_then(|x| x.parse().ok()).unwrap_or(20.0);
        let mut v = super::vfs::Vfs::default();
        v.mount(std::path::Path::new(&path)).unwrap();
        let m = v.models()[0].clone();
        let d = super::assemble::assemble(&v, &m, &Default::default()).unwrap();
        let cfg = super::sim::PhysicsCfg::default();
        // facing east (yaw 90), wall 6 m ahead
        let mut sim = super::sim::Sim::new(&d, glam::DVec3::ZERO, std::f64::consts::FRAC_PI_2, &cfg);
        let low = sim.x.iter().map(|p| p.y).fold(f64::MAX, f64::min);
        sim.translate(glam::DVec3::new(0.0, 0.05 - low, 0.0));
        sim.ground = super::sim::Ground::build(0.0, 0.0, 1.0, 200, &|_, _| 0.0);
        for _ in 0..60 { sim.advance(1.0 / 60.0, &cfg); }
        let front = sim.x.iter().map(|p| p.x).fold(f64::MIN, f64::max);
        sim.boxes = vec![super::sim::Obb { center: glam::DVec3::new(front + 1.0 + 0.5, 1.5, 0.0), axes: [glam::DVec3::X, glam::DVec3::Y, glam::DVec3::Z], half: glam::DVec3::new(0.5, 1.5, 7.0) }];
        for i in 0..sim.v.len() { sim.v[i].x += speed; }
        for w in sim.wheels.iter_mut() { w.omega = speed / w.def.radius * w.fwd.signum(); }
        let ke = |s: &super::sim::Sim| (0..s.x.len()).map(|i| 0.5 * s.m[i] * s.v[i].length_squared()).sum::<f64>();
        println!("start KE {:.0} J", ke(&sim));
        for k in 0..40 {
            for _ in 0..6 { sim.advance(1.0 / 60.0, &cfg); }
            let fastest = (0..sim.x.len()).max_by(|&a, &b| sim.v[a].length().partial_cmp(&sim.v[b].length()).unwrap()).unwrap();
            let highest = (0..sim.x.len()).max_by(|&a, &b| sim.x[a].y.partial_cmp(&sim.x[b].y).unwrap()).unwrap();
            println!("t {:.1} com {:.2} {:.2} {:.2} vcom {:.2} {:.2} KE {:.0} broken {} deformed {} fastest {} {:.1} m/s highest {} {:.2}",
                (k + 1) as f64 * 0.1, sim.com.x, sim.com.y, sim.com.z, sim.com_v.x, sim.com_v.y, ke(&sim), sim.damage.broken, sim.deformed(), d.nodes[fastest].id, sim.v[fastest].length(), d.nodes[highest].id, sim.x[highest].y);
        }
        if std::env::var_os("AUTBOT_VEH_DEBUG").is_some() { for (i, nd) in d.nodes.iter().enumerate() { if nd.id.contains('_') || nd.id.starts_with("rw") || nd.id.starts_with("fw") { eprint!("{i}={} ", nd.id); } } eprintln!(); }
        let fastest = std::env::var("AUTBOT_TEST_NODE").ok().and_then(|n| d.nodes.iter().position(|x| x.id == n)).unwrap_or_else(|| (0..sim.x.len()).max_by(|&a, &b| sim.v[a].length().partial_cmp(&sim.v[b].length()).unwrap()).unwrap());
        println!("in slides: {} hydros: {} torsion: {} aero: {} wheel arms: {:?}", d.slides.iter().any(|s| s.node == fastest || s.rail.contains(&fastest)), d.hydros.iter().any(|h| { let b = &d.beams[h.beam]; b.a == fastest || b.b == fastest }), d.torsion.iter().any(|t| t.n.contains(&fastest)), d.triangles.iter().filter(|t| t.n.contains(&fastest)).count(), d.wheels.iter().map(|w| (w.name.clone(), w.arm.map(|a| d.nodes[a].id.clone()), w.torque_arm.map(|a| d.nodes[a].id.clone()), d.nodes[w.node1].id.clone(), d.nodes[w.node2].id.clone())).collect::<Vec<_>>());
        println!("fastest {} mass {:.2} at {:?} v {:?} punctured {:?}", d.nodes[fastest].id, sim.m[fastest], sim.x[fastest], sim.v[fastest], sim.wheels.iter().map(|w| (w.def.name.clone(), w.punctured, w.broken_axle)).collect::<Vec<_>>());
        for b in sim.beams.iter().filter(|b| b.a as usize == fastest || b.b as usize == fastest) {
            let o = if b.a as usize == fastest { b.b } else { b.a } as usize;
            println!("   beam to {} {:?} k {:.0} c {:.1} rest {:.3}/{:.3} len {:.3} force {:.0} broken {}", d.nodes[o].id, b.kind, b.k, b.c, b.rest, b.rest0, (sim.x[o] - sim.x[fastest]).length(), if b.broken { 0.0 } else { b.k * ((sim.x[o] - sim.x[fastest]).length() - b.rest) }, b.broken);
        }
        // kinetic energy per node group over 0.5 s at rest
        let mut by: std::collections::BTreeMap<String, f64> = Default::default();
        for i in 0..sim.x.len() { let g = d.nodes[i].id.chars().take(3).collect::<String>(); *by.entry(g).or_default() += 0.5 * sim.m[i] * sim.v[i].length_squared(); }
        let mut v: Vec<_> = by.into_iter().collect(); v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        println!("KE by node prefix: {:?}", &v[..v.len().min(8)]);
    }
}
