use super::super::levels::{transition, CarMut, Fleet, Level, LevelState};
use super::super::sim::{Ground, PhysicsCfg};
use super::*;
use crate::vehicle::procedural;

const DT: f64 = 1.0 / 60.0;

/// A car dropped on deep water at `v` m/s (facing +x), for `seconds`: `each(t, sim)` sees every frame.
fn swim(kind: &str, level: Level, v: f64, seconds: f64, mut each: impl FnMut(f64, &Sim)) -> Sim {
    let cfg = PhysicsCfg::default();
    let def = procedural::def(kind).unwrap();
    let bed = |_: f64, _: f64| -12.0;
    let mut sim = Sim::new(&def, DVec3::ZERO, 90f64.to_radians(), &cfg);
    let low = sim.x.iter().map(|p| p.y).fold(f64::MAX, f64::min);
    sim.translate(DVec3::Y * (0.3 - low));
    sim.ground = Ground::build(0.0, 0.0, 1.0, 200, &bed);
    sim.ground.sea = Some(0.0);
    for x in sim.v.iter_mut() {
        x.x = v;
    }
    sim.update_com();
    let mut st = LevelState::new(&sim, &def, Level::Full);
    transition(&mut sim, &mut st, &def, level, &bed).unwrap();
    let mut fleet = Fleet::default();
    for k in 0..(seconds / DT) as usize {
        sim.controls.throttle = 0.5;
        let mut cars = [CarMut { id: 1, sim: &mut sim, st: &mut st, def: &def, driven: true, cfg: None }];
        fleet.step(&mut cars, DT, &cfg, &bed, k as f64 * DT);
        each(k as f64 * DT, &sim);
    }
    sim
}

/// Driven into a lake a car floats for a while, goes down by the nose, its engine stops, and it sinks within a
/// minute or two and comes to rest on the bed, bent by none of it.
#[test]
fn a_car_floats_noses_down_and_sinks() {
    for level in [Level::Full, Level::Rigid] {
        for kind in ["sedan", "van"] {
            let (mut floated, mut gone, mut nose, mut stalled, mut splash, mut fastest) = (0.0, f64::MAX, 0.0f64, f64::MAX, 0.0f64, 0.0f64);
            let sim = swim(kind, level, 8.0, 130.0, |t, s| {
                let top = s.x.iter().map(|x| x.y).fold(f64::MIN, f64::max);
                if top > 0.15 {
                    floated = t;
                }
                if top < -0.5 && gone == f64::MAX {
                    gone = t;
                }
                let (fwd, _, _) = s.axes();
                if top > 0.0 {
                    nose = nose.min(fwd.y);
                }
                if s.flood.stalled && stalled == f64::MAX {
                    stalled = t;
                }
                splash = splash.max(s.flood.splash);
                if t > 3.0 {
                    fastest = fastest.max(s.com_v.length());
                }
                assert!(s.com.is_finite() && s.com.y > -13.0 && s.com.y < 3.0);
            });
            println!("{level:?} {kind}: afloat for {floated:.1} s, gone at {gone:.1} s, nose down {:.0} deg, stalled at {stalled:.1} s, splash {splash:.1} m/s, fastest {fastest:.2} m/s, broken {}, at the end {:.2}", nose.asin().to_degrees(), sim.damage.broken, sim.com.y);
            assert!(floated > 8.0 && gone > 10.0 && gone < 120.0, "{level:?} {kind}: floats {floated}, gone at {gone}");
            assert!(nose < -0.12, "goes down by the nose: {nose}");
            assert!(stalled < 20.0 && splash > 1.0);
            assert!(sim.damage.broken == 0, "water does not break it");
            assert!(sim.com.y < -10.0 && sim.com_v.length() < 0.3, "at rest on the bed: {} {}", sim.com, sim.com_v);
        }
    }
}

/// Through a ford half a metre deep a car drives on; the engine keeps running and little water gets in.
#[test]
fn a_ford_is_driven_through() {
    let cfg = PhysicsCfg::default();
    let def = procedural::def("sedan").unwrap();
    let mut sim = Sim::new(&def, DVec3::ZERO, 90f64.to_radians(), &cfg);
    let low = sim.x.iter().map(|p| p.y).fold(f64::MAX, f64::min);
    sim.translate(DVec3::Y * (0.01 - low));
    sim.ground = Ground::build(0.0, 0.0, 1.0, 200, &|_, _| 0.0);
    sim.ground.sea = Some(0.4);
    let mut st = LevelState::new(&sim, &def, Level::Full);
    transition(&mut sim, &mut st, &def, Level::Rigid, &|_, _| 0.0).unwrap();
    let mut fleet = Fleet::default();
    for k in 0..480 {
        sim.controls.throttle = 0.6;
        let mut cars = [CarMut { id: 1, sim: &mut sim, st: &mut st, def: &def, driven: true, cfg: None }];
        fleet.step(&mut cars, DT, &cfg, &|_, _| 0.0, k as f64 * DT);
    }
    println!("8 s through 40 cm of water: {:.1} m, {:.1} m/s, wet {:.2}, stalled {}", sim.com.x, sim.com_v.x, sim.flood.wet, sim.flood.stalled);
    assert!(!sim.flood.stalled && sim.com.x > 8.0 && sim.com_v.x > 1.5);
}
