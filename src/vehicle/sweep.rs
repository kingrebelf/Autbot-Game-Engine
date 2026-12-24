//! Every configuration of a real mod through the same drive: build, settle, 0-100 km/h, brake, corner, a wall at
//! 20 m/s. Prints a table; fails on a car that explodes, sags or loses a wheel before it has hit anything.
//!
//!     AUTBOT_TEST_MOD=/path/to/mod.zip cargo test --profile fast --bin autbot sweep_real_mod -- --ignored --nocapture
//!     (AUTBOT_TEST_CONFIG=name picks one, AUTBOT_TEST_RIG=1 adds the suspension rig)

use super::assemble::{assemble, configs, Options};
use super::def::VehicleDef;
use super::sim::*;
use super::vfs::Vfs;
use glam::DVec3;

fn mount() -> Vfs {
    let path = std::env::var("AUTBOT_TEST_MOD").expect("set AUTBOT_TEST_MOD");
    let mut v = Vfs::default();
    v.mount(std::path::Path::new(&path)).unwrap();
    v
}

fn wanted(v: &Vfs, model: &str) -> Vec<String> {
    let only = std::env::var("AUTBOT_TEST_CONFIG").ok();
    configs(v, model).into_iter().filter(|c| only.as_ref().is_none_or(|o| c.to_lowercase().contains(&o.to_lowercase()))).collect()
}

/// On flat ground with its lowest node just above it.
pub fn place(d: &VehicleDef, cfg: &PhysicsCfg) -> Sim {
    let mut s = Sim::new(d, DVec3::ZERO, 0.0, cfg);
    let low = s.x.iter().map(|p| p.y).fold(f64::MAX, f64::min);
    s.translate(DVec3::new(0.0, 0.02 - low, 0.0));
    s.ground = flat_ground();
    s
}

pub fn flat_ground() -> Ground {
    Ground { x0: -3000.0, z0: -3000.0, cell: 6000.0, n: 2, h: vec![0.0; 4], version: 0, sea: None, under: vec![], grips: Default::default() }
}

pub fn run(s: &mut Sim, cfg: &PhysicsCfg, t: f64, mut each: impl FnMut(&mut Sim) -> bool) -> f64 {
    let dt = 1.0 / 60.0;
    let mut now = 0.0f64;
    while now < t {
        s.advance(dt, cfg);
        now += dt;
        if !each(s) {
            break;
        }
    }
    now
}

#[derive(Default, Debug)]
struct Row {
    name: String,
    mass: f64,
    front: f64,
    ps: f64,
    ps_rpm: f64,
    nm: f64,
    nm_rpm: f64,
    boost: f64,
    ride: [f64; 2],
    t100: f64,
    v400: f64,
    peak_boost: f64,
    brake: f64,
    lat: f64,
    wall_energy: f64,
    wall_broken: usize,
    wall_rebound: f64,
    fired: usize,
    missing: usize,
    trouble: Vec<String>,
}

fn drive(d: &VehicleDef) -> Row {
    let cfg = PhysicsCfg { steering_assist: false, tcs: true, abs: std::env::var_os("AUTBOT_TEST_NOABS").is_none(), ..PhysicsCfg::default() };
    let mut r = Row { name: d.config.clone(), mass: d.mass(), missing: d.missing.len(), ..Default::default() };
    let mut s = place(d, &cfg);
    let [p, t] = s.drivetrain.peaks();
    (r.ps, r.ps_rpm, r.nm, r.nm_rpm) = (p.0 / 735.5, p.1, t.0, t.1);
    r.boost = s.drivetrain.boost_limit().unwrap_or(0.0);
    let whole = |s: &Sim, what: &str, r: &mut Row| {
        if !s.com.is_finite() || s.x.iter().any(|x| !x.is_finite()) {
            r.trouble.push(format!("{what}: not finite"));
        }
        let lost: Vec<&str> = s.wheels.iter().filter(|w| w.broken_axle || w.punctured).map(|w| w.def.name.as_str()).collect();
        if !lost.is_empty() {
            r.trouble.push(format!("{what}: wheels {lost:?}"));
        }
        if s.damage.broken > 0 {
            let which: Vec<String> = s.beams.iter().zip(&d.beams).filter(|(b, _)| b.broken).map(|(_, b)| format!("{}-{} {}", d.nodes[b.a].id, d.nodes[b.b].id, b.name)).collect();
            r.trouble.push(format!("{what}: {} beams broke {which:?} {:?}", s.damage.broken, s.damage.groups));
        }
        let far = s.x.iter().map(|x| (*x - s.com).length()).fold(0.0, f64::max);
        if far > 6.0 {
            r.trouble.push(format!("{what}: a node is {far:.1} m from the car"));
        }
    };
    // settle
    let hub = |s: &Sim, front: bool| {
        let v: Vec<f64> = s.wheels.iter().filter(|w| w.def.front == front).map(|w| {
            // ride height: the body's reference node over the axle's middle
            (s.x[w.def.node1].y + s.x[w.def.node2].y) * 0.5 - w.def.radius
        }).collect();
        v.iter().sum::<f64>() / v.len().max(1) as f64
    };
    s.controls.handbrake = 1.0;
    let y0 = s.x[s.refn[0]].y;
    run(&mut s, &cfg, 2.5, |_| true);
    r.ride = [hub(&s, true), s.x[s.refn[0]].y - y0];
    r.front = s.wheels.iter().filter(|w| w.def.front).map(|w| w.load).sum::<f64>() / s.wheels.iter().map(|w| w.load).sum::<f64>().max(1.0);
    whole(&s, "settle", &mut r);
    if std::env::var("AUTBOT_TEST_TRACE").is_ok() {
        for (b, bd) in s.beams.iter().zip(&d.beams).filter(|(_, b)| b.name.starts_with("spring") || b.name.starts_with("shock") || (b.long_range.is_some() && b.limit_spring > 0.0)) {
            let l0 = (d.nodes[bd.a].pos - d.nodes[bd.b].pos).length();
            let l = (s.x[bd.a] - s.x[bd.b]).length();
            println!("   {:10} {}-{} design {l0:.3} now {l:.3} ({:+.0} mm) rest {:.3} k {:.0} c {:.0} force {:.0} bounds {:?} {:?}", bd.name, d.nodes[bd.a].id, d.nodes[bd.b].id, (l - l0) * 1e3, b.rest, b.k, b.c, b.k * (l - b.rest), bd.short_range, bd.long_range);
        }
        for w in &s.wheels {
            let c = |x: glam::DVec3| (x - s.x[s.refn[0]]).dot(s.axes().1);
            let now = (c(s.x[w.def.node1]) + c(s.x[w.def.node2])) * 0.5;
            let was = (d.nodes[w.def.node1].pos.z + d.nodes[w.def.node2].pos.z) * 0.5 - d.nodes[s.refn[0]].pos.z;
            println!("   {} hub {:+.0} mm in the body, radius {:.3}, hub at {:.3}, camber {:.2} deg, toe {:.2} deg", w.def.name, (now - was) * 1e3, w.def.radius, (s.x[w.def.node1].y + s.x[w.def.node2].y) * 0.5, ((s.x[w.def.node2].y - s.x[w.def.node1].y) / (s.x[w.def.node2] - s.x[w.def.node1]).length()).asin().to_degrees(), ((s.x[w.def.node2].z - s.x[w.def.node1].z) / (s.x[w.def.node2] - s.x[w.def.node1]).length()).asin().to_degrees());
        }
    }
    if s.com_v.length() > 0.1 {
        r.trouble.push(format!("settle: still moving at {:.2} m/s", s.com_v.length()));
    }
    if s.axes().1.y < 0.99 {
        r.trouble.push("settle: leans".into());
    }
    let settled = (s.x.clone(), s.v.clone());
    let _ = settled;
    // 0-100 and the 400 m
    s.controls = Controls { throttle: 1.0, ..Default::default() };
    let start = s.com;
    r.t100 = f64::NAN;
    let mut now = 0.0f64;
    run(&mut s, &cfg, 22.0, |s| {
        now += 1.0 / 60.0;
        let v = s.speed();
        if std::env::var("AUTBOT_TEST_TRACE").is_ok() && ((now * 60.0) as i64) % 15 == 0 {
            let a = &s.drivetrain;
            let slip: Vec<String> = s.wheels.iter().map(|w| format!("{:.1}", w.omega * w.def.radius)).collect();
            let ax = s.axes();
            let load: Vec<i32> = s.wheels.iter().map(|w| w.load as i32).collect();
            println!("   t {now:5.2} v {:5.1} gear {} rpm {:5.0} clutch {:.2} boost {:4.1} load {:.2} Nm {:4.0} cut {:.2} esc {} wheels {slip:?} loads {load:?} x {:.2} head {:.3} steer {:.2} roll {:.3} yaw {:.2}", v * 3.6, a.gear, a.applied.rpm, a.applied.clutch, a.applied.boost_psi, a.applied.load, a.applied.engine_torque, a.cut, s.aids.esc_active, s.com.x, ax.0.x, s.controls.steer, ax.2.y, s.motion().yaw_rate);
        }
        r.peak_boost = f64::max(r.peak_boost, s.drivetrain.applied.boost_psi);
        if v * 3.6 >= 100.0 && r.t100.is_nan() {
            r.t100 = now;
        }
        // hold it straight
        let (f, _, _) = s.axes();
        s.controls.steer = (-(f.x) * 2.0 - s.com.x * 0.02 - s.motion().yaw_rate * 0.3).clamp(-0.4, 0.4);
        (s.com - start).length() < 402.0
    });
    r.v400 = s.speed() * 3.6;
    whole(&s, "acceleration", &mut r);
    // brake from 100 km/h (from what it has, if slower)
    s.controls = Controls { throttle: 0.0, brake: 0.0, ..Default::default() };
    run(&mut s, &cfg, 20.0, |s| {
        s.controls.brake = if s.speed() > 28.5 { 0.6 } else { 0.0 };
        s.speed() > 27.9
    });
    let (a, v0) = (s.com, s.speed());
    s.controls.brake = 1.0;
    run(&mut s, &cfg, 10.0, |s| s.speed() > 0.4);
    // scaled to 100 km/h
    r.brake = (s.com - a).length() * (27.78 / v0.max(1.0)).powi(2);
    whole(&s, "braking", &mut r);
    // corner: 60 km/h held, steering wound on slowly
    s.controls = Controls::default();
    let mut lat: f64 = 0.0;
    let mut ay = 0.0;
    let mut tt = 0.0f64;
    run(&mut s, &cfg, 14.0, |s| {
        tt += 1.0 / 60.0;
        let v = s.speed();
        let m = s.motion();
        // up to speed as a careful driver does, held straight; then the wheel is wound on
        s.controls.throttle = ((16.7 - v) * 0.4).clamp(0.0, if tt < 5.0 { 0.35 } else { 0.8 });
        s.controls.steer = if tt < 5.0 { (-s.axes().0.x * 2.0 - m.yaw_rate * 0.3).clamp(-0.4, 0.4) } else { ((tt - 5.0) * 0.07).clamp(0.0, 0.55) };
        ay += (m.yaw_rate * m.speed / 9.81 - ay) * 0.05;
        // what it holds, not the swing of a spin
        if (m.side / m.speed.max(1.0)).abs() < 0.14 {
            lat = f64::max(lat, ay);
        }
        true
    });
    r.lat = lat;
    whole(&s, "corner", &mut r);
    if s.axes().1.y < 0.8 {
        r.trouble.push("corner: rolled over".into());
    }
    // a wall at 20 m/s
    let mut s = place(d, &cfg);
    run(&mut s, &cfg, 1.0, |_| true);
    s.v.iter_mut().for_each(|v| v.z -= 20.0);
    let nose = s.x.iter().map(|p| p.z).fold(f64::MAX, f64::min);
    s.boxes = vec![Obb { center: DVec3::new(0.0, 2.0, nose - 6.0), axes: [DVec3::X, DVec3::Y, DVec3::Z], half: DVec3::new(10.0, 3.0, 5.0) }];
    let mut back: f64 = 0.0;
    run(&mut s, &cfg, 1.5, |s| {
        back = back.max(-s.speed());
        true
    });
    r.wall_energy = s.damage.energy;
    r.wall_broken = s.damage.broken;
    r.wall_rebound = back;
    r.fired = s.deform.fired_list().len();
    if !s.com.is_finite() || s.x.iter().any(|x| !x.is_finite()) || s.com.y > 3.0 || back > 9.0 {
        r.trouble.push(format!("wall: flew off (up {:.1} m, back {back:.1} m/s)", s.com.y));
    }
    println!("{}: wall fired {:?}", r.name, s.deform.fired_list());
    r
}

#[test]
#[ignore = "needs AUTBOT_TEST_MOD"]
fn sweep_real_mod() {
    let v = mount();
    let mut bad = vec![];
    for model in v.models() {
        let mut rows = vec![];
        for c in wanted(&v, &model) {
            let d = assemble(&v, &model, &Options { config: Some(c.clone()), ..Default::default() }).unwrap();
            println!("== {c}: missing {:?}\n   stand-ins {:?}\n   ignored {:?}\n   warnings {}", d.missing, d.substitutes, d.ignored, d.warnings.len());
            for w in d.warnings.iter().take(6) {
                println!("   {w}");
            }
            if std::env::var_os("AUTBOT_TEST_RIG").is_some() {
                let t = std::time::Instant::now();
                match super::rig::measure(&d) {
                    Some(g) => {
                        println!("   rig in {:.0} ms, lock {:.1} deg", t.elapsed().as_secs_f64() * 1000.0, g.lock.to_degrees());
                        for (w, x) in d.wheels.iter().zip(&g.wheels) {
                            println!("   {}: load {:.0} N, spring {:.0} N/m, roll {:.0}, damper {:.0} N s/m, bump {:.3} droop {:.3} m, steer {:.1}/{:.1} deg, tyre {:.0} N/m", w.name, x.load, x.spring, x.roll, x.damp, x.bump, x.droop, x.steer[0].to_degrees(), x.steer[1].to_degrees(), x.tyre);
                        }
                    }
                    None => println!("   rig: nothing"),
                }
            }
            let r = drive(&d);
            println!("   {r:?}");
            rows.push(r);
        }
        println!("\n{:<34} {:>5} {:>4} | {:>4} {:>5} {:>4} {:>5} {:>5} | {:>6} {:>5} {:>5} | {:>5} {:>5} {:>4} | {:>5} {:>5} {:>4} {:>3} | trouble", "config", "kg", "%F", "PS", "@rpm", "Nm", "@rpm", "psi", "0-100", "v400", "boost", "100-0", "lat g", "ride", "kJ", "broke", "back", "def");
        for r in &rows {
            println!("{:<34} {:>5.0} {:>4.0} | {:>4.0} {:>5.0} {:>4.0} {:>5.0} {:>5.1} | {:>6.1} {:>5.0} {:>5.1} | {:>5.1} {:>5.2} {:>4.0} | {:>5.0} {:>5} {:>4.1} {:>3} | {}", r.name, r.mass, r.front * 100.0, r.ps, r.ps_rpm, r.nm, r.nm_rpm, r.boost, r.t100, r.v400, r.peak_boost, r.brake, r.lat, r.ride[1] * 1000.0, r.wall_energy / 1000.0, r.wall_broken, r.wall_rebound, r.fired, r.trouble.join("; "));
            bad.extend(r.trouble.iter().map(|t| format!("{}: {t}", r.name)));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The power each configuration makes, as a table (no driving: quick).
#[test]
#[ignore = "needs AUTBOT_TEST_MOD"]
fn power_real_mod() {
    let v = mount();
    for model in v.models() {
        println!("{:<34} {:>5} {:>5} {:>5} {:>5} {:>6} {:>7}  {:<12} {:<10} wheel ratios", "config", "PS", "@rpm", "Nm", "@rpm", "psi", "limiter", "gearbox", "NA PS");
        for c in wanted(&v, &model) {
            let d = assemble(&v, &model, &Options { config: Some(c.clone()), ..Default::default() }).unwrap();
            let mut dt = super::drivetrain::Drivetrain::new(&d);
            let [p, t] = dt.peaks();
            let ratios = dt.wheel_ratios();
            let psi = dt.boost_limit();
            if let Some(e) = dt.engine.as_mut() {
                e.turbo = None;
            }
            let [na, _] = dt.peaks();
            println!("{c:<34} {:>5.0} {:>5.0} {:>5.0} {:>5.0} {:>6} {:>7.0}  {:<12} {:<10.0} {ratios:.2?} {:.2?}", p.0 / 735.5, p.1, t.0, t.1, psi.map(|b| format!("{b:.1}")).unwrap_or("-".into()), dt.max_rpm, format!("{:?}", dt.gearbox), na.0 / 735.5, dt.ratios);
        }
    }
}
