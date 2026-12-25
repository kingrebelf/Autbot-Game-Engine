//! Cars against things that move and things that do not, with the real rigid-body simulation on the other side.

use super::*;
use crate::rigid;
use crate::scene::Entity;
use crate::vehicle::levels::{transition, CarMut, Fleet};
use crate::vehicle::procedural;
use crate::vehicle::sim::{Ground, PhysicsCfg};
use crate::vehicle::def::VehicleDef;

const DT: f64 = 1.0 / 60.0;
const R: f64 = 6.371e6;

struct Car {
    def: VehicleDef,
    sim: Sim,
    st: LevelState,
}

struct World {
    cars: Vec<Car>,
    fleet: Fleet,
    cfg: PhysicsCfg,
    ents: Vec<Entity>,
    rigid: rigid::Sim,
    gm: f64,
    hits: Vec<(u32, f64, DVec3, DVec3)>,
}

impl World {
    fn new(gravity: bool) -> World {
        World { cars: vec![], fleet: Fleet::default(), cfg: PhysicsCfg::default(), ents: vec![], rigid: Default::default(), gm: if gravity { 9.81 * R * R } else { 0.0 }, hits: vec![] }
    }

    /// A car facing +x at (x, z) moving at `v` m/s, at rest on its springs.
    fn car(&mut self, kind: &str, x: f64, z: f64, v: f64, level: Level) {
        let def = procedural::def(kind).unwrap();
        let mut sim = Sim::new(&def, DVec3::new(x, 0.0, z), 90f64.to_radians(), &self.cfg);
        if self.gm == 0.0 {
            sim.gravity = 0.0;
            sim.air_density = 0.0;
        } else {
            sim.ground = Ground::build(x, z, 1.0, 400, &|_, _| 0.0);
            if level == Level::Full {
                let low = sim.x.iter().map(|p| p.y).fold(f64::MAX, f64::min);
                sim.translate(DVec3::Y * (0.01 - low));
                for _ in 0..90 {
                    sim.advance(DT, &self.cfg);
                }
            } else {
                // (a traffic car has no springs or tyres of its own to settle on: it stands on its wheels)
                let low = sim.wheels.iter().map(|w| (sim.x[w.def.node1].y + sim.x[w.def.node2].y) * 0.5 - w.def.radius).fold(f64::MAX, f64::min);
                sim.translate(DVec3::Y * -low);
            }
        }
        sim.update_com();
        for i in 0..sim.v.len() {
            sim.v[i] += DVec3::X * v;
        }
        for w in sim.wheels.iter_mut() {
            w.omega = v / w.def.radius * w.fwd.signum();
            // (its nodes go round with it)
            let (p, q) = (sim.x[w.def.node1], sim.x[w.def.node2]);
            let spin = (q - p).normalize_or(DVec3::X) * (w.omega * w.fwd);
            for &i in w.def.tire_nodes.iter().chain(&w.def.hub_nodes) {
                sim.v[i] += spin.cross(sim.x[i] - (p + q) * 0.5);
            }
        }
        sim.update_com();
        let mut st = LevelState::new(&sim, &def, Level::Full);
        let g = self.gm;
        transition(&mut sim, &mut st, &def, level, &move |_, _| if g == 0.0 { -1e9 } else { 0.0 }).unwrap();
        self.cars.push(Car { def, sim, st });
    }

    fn add(&mut self, mesh: &str, scale: [f32; 3], mass: f32, pos: [f32; 3]) -> usize {
        self.ents.push(Entity { id: self.ents.len() as u32 + 1, mesh: mesh.into(), scale, mass, position: pos, dynamic: true, ..Default::default() });
        self.ents.len() - 1
    }

    fn frame(&mut self) {
        {
            let refs: Vec<&Entity> = self.ents.iter().collect();
            self.rigid.sync(&refs);
        }
        let floor = if self.gm == 0.0 { -1e6 } else { 0.0 };
        let surface = move |_: f64, _: f64| (floor, f64::NEG_INFINITY);
        let env = rigid::Env { surface: &surface, current: &|_, _| DVec3::ZERO, swell: &|_, _, _, _| 0.0, gm: self.gm, radius: R, air: 0.0, drag: true, terrain_version: 1 };
        let mut refs: Vec<&mut Entity> = self.ents.iter_mut().collect();
        self.rigid.step(&env, &mut refs, DT);
        self.fleet.bodies.clear();
        for c in &self.cars {
            let (lo, hi) = reach_of(&c.sim);
            let grow = c.sim.com_v.length() * DT * 1.5 + 0.6;
            for p in self.rigid.proxies(lo - grow, hi + grow, DT) {
                if !self.fleet.bodies.iter().any(|q| q.what == p.what) {
                    self.fleet.bodies.push(p);
                }
            }
        }
        let g = self.gm;
        let mut cars: Vec<CarMut> = self.cars.iter_mut().enumerate().map(|(i, c)| CarMut { id: i as u32 + 1, sim: &mut c.sim, st: &mut c.st, def: &c.def, driven: false, cfg: None }).collect();
        self.fleet.step(&mut cars, DT, &self.cfg, &move |_, _| if g == 0.0 { -1e9 } else { 0.0 }, 0.0);
        for mut p in std::mem::take(&mut self.fleet.bodies) {
            let What::Body(id) = p.what else { continue };
            if p.touched() {
                self.rigid.settle(&p, self.ents.iter_mut().find(|e| e.id == id));
                let (j, i, at) = p.take_hit();
                self.hits.push((id, j, at, i));
            }
        }
        for c in self.cars.iter_mut() {
            self.hits.extend(static_hits(&mut c.sim, &mut vec![]));
        }
    }

    fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds / DT).round() as usize {
            self.frame();
        }
    }

    fn car_momentum(&self, k: usize) -> DVec3 {
        let c = &self.cars[k];
        match &c.st.rigid {
            Some(rb) if c.st.level == Level::Rigid => rb.v * c.st.shape.mass,
            _ => c.sim.v.iter().zip(&c.sim.m).map(|(v, m)| *v * *m).sum(),
        }
    }

    fn body_v(&self, k: usize) -> DVec3 {
        glam::Vec3::from(self.ents[k].velocity).as_dvec3()
    }

    /// Something that stands still, in front of every car.
    fn wall(&mut self, mesh: &str, scale: [f32; 3], pos: [f64; 3]) {
        let e = Entity { mesh: mesh.into(), scale, ..Default::default() };
        let id = 1000 + self.cars[0].sim.near.things.len() as u32;
        for c in self.cars.iter_mut() {
            c.sim.near.things.push(Proxy::fixed(What::Entity(id), Solid::from_entity(&e, DVec3::from_array(pos), DMat3::IDENTITY), 0.7));
        }
    }
}

/// Free of the ground, the momentum a car loses is what the crate gains, at both levels, and they part or go on
/// together but never through each other.
#[test]
fn a_car_and_a_crate_share_their_momentum() {
    for level in [Level::Full, Level::Rigid] {
        for mass in [20.0f32, 400.0, 3000.0] {
            let mut w = World::new(false);
            w.car("sedan", 0.0, 0.0, 12.0, level);
            let c = w.cars[0].sim.com;
            let k = w.add("cube", [1.0; 3], mass, [c.x as f32 + 4.5, c.y as f32, c.z as f32 + 0.3]);
            let before = w.car_momentum(0);
            w.run(1.5);
            let (car, body) = (w.car_momentum(0), w.body_v(k) * mass as f64);
            println!("{level:?} {mass} kg: car {before:.0} -> {car:.0}, crate {body:.0}, {:.0} J", w.hits.iter().map(|h| h.1).sum::<f64>());
            assert!((car + body - before).length() < 0.01 * before.length(), "{level:?} {mass}: {before} became {car} + {body}");
            assert!(body.x > 0.05 * mass as f64 * 12.0, "the crate was hit");
            let vrel = w.cars[0].sim.com_v.x - w.body_v(k).x;
            assert!(vrel < 0.8, "still closing at {vrel}");
        }
    }
}

/// On the road: a car shoves a crate along, scatters cones and hardly notices them, and stops at a block of 40 t.
#[test]
fn a_car_pushes_crates_scatters_cones_and_stops_at_a_block() {
    for level in [Level::Full, Level::Rigid] {
        let mut w = World::new(true);
        w.car("sedan", 0.0, 0.0, 10.0, level);
        let k = w.add("cube", [0.8; 3], 60.0, [5.0, 0.4, 0.1]);
        let m = w.cars[0].sim.mass;
        w.run(0.8);
        println!("{level:?} crate at {:?} moving {:?}, car {:.2} m/s", w.ents[k].position, w.ents[k].velocity, w.cars[0].sim.com_v.x);
        assert!(w.ents[k].position[0] > 7.0, "{level:?}: the crate was shoved along: {:?}", w.ents[k].position);
        assert!(w.cars[0].sim.com_v.x > 5.0, "the car goes on");
        let nose = w.cars[0].sim.x.iter().map(|x| x.x).fold(f64::MIN, f64::max);
        assert!((w.ents[k].position[0] as f64) > nose - 0.8 || w.ents[k].position[1] > 0.5 || (w.ents[k].position[2] as f64).abs() > 0.8, "not inside the car");

        let mut w = World::new(true);
        w.car("sedan", 0.0, 0.0, 15.0, level);
        w.run(1.2);
        let v0 = w.cars[0].sim.com_v.x;
        let mut w = World::new(true);
        w.car("sedan", 0.0, 0.0, 15.0, level);
        for i in 0..6 {
            w.add("cone", [0.35, 0.7, 0.35], 3.0, [4.0 + i as f32 * 1.5, 0.35, -0.6 + 0.25 * i as f32]);
        }
        let start: Vec<[f32; 3]> = w.ents.iter().map(|e| e.position).collect();
        w.run(1.2);
        let moved = w.ents.iter().zip(&start).filter(|(e, s)| (e.position[0] - s[0]).hypot(e.position[2] - s[2]) > 0.4).count();
        println!("{level:?} {moved} of 6 cones scattered, car alone {v0:.2}, with them {:.2}", w.cars[0].sim.com_v.x);
        assert!(moved >= 5, "{level:?}: {moved} cones scattered");
        assert!(w.cars[0].sim.com_v.x > v0 - 1.2, "cones do not stop a car");
        assert!(w.ents.iter().all(|e| e.position[1] > 0.0 && e.position[1] < 6.0));

        let mut w = World::new(true);
        w.car("sedan", 0.0, 0.0, 10.0, level);
        let k = w.add("cube", [2.0, 2.0, 4.0], 40_000.0, [6.0, 1.0, 0.0]);
        w.run(1.5);
        let nose = w.cars[0].sim.com.x;
        let j: f64 = w.hits.iter().map(|h| h.1).sum();
        println!("{level:?} block at {:?}, car at {nose:.2} {:.2} m/s, {j:.0} J of {:.0}, deformed {}", w.ents[k].position, w.cars[0].sim.com_v.x, 0.5 * m * 100.0, w.cars[0].sim.deformed());
        assert!((w.ents[k].position[0] - 6.0).abs() < 0.3, "{level:?}: the block hardly moved");
        assert!(w.cars[0].sim.com_v.x.abs() < 2.5 && nose < 5.0, "{level:?}: the car was stopped");
        assert!(j > 0.35 * 0.5 * m * 100.0 && j < 1.4 * 0.5 * m * 100.0, "the hit is worth the car's energy: {j}");
    }
}

/// A boulder rolls into the side of a parked car and shoves it away; the car's dents are real.
#[test]
fn a_boulder_hits_a_parked_car() {
    for level in [Level::Full, Level::Rigid] {
        let mut w = World::new(true);
        w.car("sedan", 0.0, 0.0, 0.0, level);
        w.cars[0].sim.controls.handbrake = 1.0;
        let c = w.cars[0].sim.com;
        let k = w.add("sphere", [1.4; 3], 3000.0, [c.x as f32, 0.7, c.z as f32 - 4.0]);
        w.ents[k].velocity = [0.0, 0.0, 9.0];
        let mut fastest = 0.0f64;
        for _ in 0..90 {
            w.frame();
            fastest = fastest.max(w.cars[0].sim.com_v.z);
        }
        println!("{level:?} the car reached {fastest:.2} m/s, moved {:.2} m, boulder {:?} {:?}, deformed {}", w.cars[0].sim.com.z - c.z, w.ents[k].position, w.ents[k].velocity, w.cars[0].sim.deformed());
        assert!(fastest > 2.5 && w.cars[0].sim.com.z - c.z > 0.5, "{level:?}: the car was shoved");
        assert!((w.ents[k].velocity[2] as f64) < 7.0, "and the boulder paid for it");
        assert!((w.ents[k].position[2] as f64) < w.cars[0].sim.com.z, "it is not through the car");
    }
}

/// However big and wherever it hits, a ball stays outside the car: the procedural cars have a metre between nodes.
#[test]
fn balls_do_not_get_between_the_nodes() {
    for level in [Level::Full, Level::Rigid] {
        for d in [0.4f32, 0.8, 1.2, 1.6] {
            for off in [-0.9f32, 0.0, 0.5] {
                let mut w = World::new(true);
                w.car("sedan", 0.0, 0.0, 0.0, level);
                w.cars[0].sim.controls.handbrake = 1.0;
                let c = w.cars[0].sim.com;
                let half = c.z - reach_of(&w.cars[0].sim).0.z;
                let k = w.add("sphere", [d; 3], 4200.0 * (d * d * d) * 0.52, [c.x as f32 + off, d * 0.5, (c.z - half - 1.5) as f32 - d]);
                w.ents[k].velocity = [0.0, 0.0, 6.0];
                let mut deepest = f64::MIN;
                for _ in 0..180 {
                    w.frame();
                    // (against the car's boxes as it lies now: hit near an end it swings round)
                    let p = glam::Vec3::from(w.ents[k].position).as_dvec3();
                    for s in hull_of(&w.cars[0].sim) {
                        deepest = deepest.max(d as f64 * 0.5 - s.dist(p).0);
                    }
                }
                println!("{level:?} ball of {d} m at {off}: {deepest:.2} m into the side");
                // (a door gives way to a stone of tonnes: a dent, not a ball inside the car)
                let dent = if level == Level::Full { 0.1 } else { 0.0 };
                assert!(deepest < 0.15 + dent, "{level:?} {d} {off}: {deepest}");
            }
        }
    }
}

/// A crate on the roof of a car stays there: parked, it comes to rest; driving off gently it rides along.
#[test]
fn a_crate_on_the_roof_rides_along() {
    for level in [Level::Full, Level::Rigid] {
        let mut w = World::new(true);
        w.car("van", 0.0, 0.0, 0.0, level);
        w.cars[0].sim.controls.handbrake = 1.0;
        // (once it stands on its springs)
        w.run(2.0);
        let roof = |w: &World| {
            let h = hull_of(&w.cars[0].sim).last().unwrap().clone();
            (h.center, h.center.y + h.half.y)
        };
        let (mid, top) = roof(&w);
        let k = w.add("cube", [0.6, 0.4, 0.6], 40.0, [mid.x as f32, top as f32 + 0.25, mid.z as f32]);
        w.run(2.0);
        let rest = w.ents[k].position;
        let (mid, top) = roof(&w);
        println!("{level:?} roof {top:.2}, crate rests at {rest:?} {:?}", w.ents[k].velocity);
        assert!((rest[1] as f64 - 0.2 - top).abs() < 0.15, "{level:?}: on the roof ({top}): {rest:?}");
        // off at 1 m/s^2
        w.cars[0].sim.controls.handbrake = 0.0;
        for i in 0..180 {
            // (towed: the soft procedural cars hardly drive)
            let c = &mut w.cars[0];
            let dv = i as f64 * DT - c.sim.com_v.x;
            for v in c.sim.v.iter_mut() {
                v.x += dv;
            }
            if let Some(rb) = c.st.rigid.as_mut() {
                rb.v.x += dv;
            }
            w.frame();
        }
        let (gone, went) = (w.cars[0].sim.com.x, w.ents[k].position);
        println!("{level:?} car {gone:.2} at {:.2} m/s, crate {went:?} {:?}", w.cars[0].sim.com_v.x, w.ents[k].velocity);
        assert!(gone > 1.5, "drove off");
        assert!((went[0] as f64 - gone - (rest[0] as f64 - mid.x)).abs() < 1.2 && (went[1] as f64) > top - 0.1, "{level:?}: still up there");
    }
}

/// A post as thick as an arm stops a car wherever between its nodes it is hit, and gets the car's energy.
#[test]
fn a_thin_post_stops_a_car() {
    for level in [Level::Full, Level::Rigid] {
        for off in [0.0, 0.17, 0.45] {
            let mut w = World::new(true);
            w.car("sedan", 0.0, 0.0, 10.0, level);
            let c = w.cars[0].sim.com;
            w.wall("cylinder", [0.12, 3.0, 0.12], [c.x + 4.5, 1.5, c.z + off]);
            let m = w.cars[0].sim.mass;
            let e0 = 0.5 * m * w.cars[0].sim.com_v.x.powi(2);
            w.run(1.0);
            let j: f64 = w.hits.iter().map(|h| h.1).sum();
            let car = &w.cars[0].sim;
            println!("{level:?} post {off} m off the middle: car at {:.2}, {:.2} m/s, {j:.0} of {e0:.0} J, deformed {}", car.com.x - c.x, car.com_v.x, car.deformed());
            assert!(car.com.x < c.x + 4.5, "{level:?} {off}: went through the post");
            assert!(w.hits.iter().all(|h| h.0 == 1000));
            assert!(j > 0.35 * e0 && j < 1.4 * e0, "{level:?} {off}: {j} J of {e0}");
        }
    }
}

/// A round tank turns a grazing car aside along its curve, where a box round it would have stopped it.
#[test]
fn round_things_are_round() {
    let mut w = World::new(true);
    w.car("sedan", 0.0, 0.0, 12.0, Level::Rigid);
    let c = w.cars[0].sim.com;
    // a box of this size would stop the car by its corner; it slides along the round side
    let half_w = w.cars[0].st.shape.half_width();
    w.wall("cylinder", [6.0, 4.0, 6.0], [c.x + 5.0, 2.0, c.z + half_w + 2.9]);
    // rolling free: the engine stands still in first gear and would brake the car
    w.cars[0].sim.controls.clutch = 1.0;
    w.run(0.1);
    assert!(w.cars[0].sim.com_v.y.abs() < 0.3, "a rolling car does not hop as its simulation changes: {}", w.cars[0].sim.com_v.y);
    w.run(0.9);
    println!("past the tank: {:.2} m, {:.2} m/s", w.cars[0].sim.com.x - c.x, w.cars[0].sim.com_v.x);
    assert!(w.cars[0].sim.com.x - c.x > 9.0 && w.cars[0].sim.com_v.x > 8.0);
}

/// What the lists cost: a parked soft car with a dozen crates round it and forty posts and walls near it.
#[test]
fn cost_of_things_around_a_car() {
    let t = |n: usize| {
        let mut w = World::new(true);
        w.car("sedan", 0.0, 0.0, 0.0, Level::Full);
        for i in 0..n {
            let a = i as f32 * 0.52;
            w.add("cube", [0.8; 3], 60.0, [3.4 * a.cos(), 0.41, 2.2 * a.sin()]);
            for k in 0..3 {
                w.wall("cube", [0.3, 2.0, 0.3], [6.0 + k as f64, 1.0, a as f64]);
            }
        }
        w.run(0.5);
        let t = std::time::Instant::now();
        w.run(2.0);
        t.elapsed().as_secs_f64() * 1000.0 / 120.0
    };
    let (alone, among) = (t(0), t(12));
    println!("a soft car alone {alone:.3} ms a frame, among 12 crates and 36 posts {among:.3} ms");
}

/// A boulder in the grass stops a car, dents a soft one, and is told apart from entities.
#[test]
fn a_boulder_of_the_forest_stops_a_car() {
    let stone = crate::stones::test_boulder(DVec3::new(9.0, 0.0, 0.2), 1.0);
    let near = stone.solid.center.x - stone.solid.extents().x;
    for level in [Level::Full, Level::Rigid] {
        let mut w = World::new(true);
        w.car("sedan", 0.0, 0.0, 15.0, level);
        w.cars[0].sim.near.things.push(Proxy::fixed(What::Stone(stone.id), vec![stone.solid.clone()], crate::stones::FRICTION));
        w.run(1.5);
        let sim = &w.cars[0].sim;
        println!("{level:?}: stopped at {:.2} before a stone from {near:.2}, {:.2} m/s", sim.com.x, sim.com_v.x);
        assert!(sim.com.x < near, "{level:?}: at {:.2}, inside or behind the stone that begins at {near:.2}", sim.com.x);
        assert!(sim.com_v.x < 3.0, "{level:?}: {:.2} m/s", sim.com_v.x);
        assert!(w.hits.is_empty(), "nobody is told of a hit entity");
    }
}

/// Whatever holds a car up, at every level, its tyres' feet are on it and not in it: hubs a radius above, less the
/// centimetre or two the load presses out of a tyre.
#[test]
fn wheels_stand_on_what_carries_them() {
    let mut bad = vec![];
    for kind in ["sedan", "van", "bus"] {
        for slab in [false, true] {
            for (from, to) in [(Level::Full, Level::Full), (Level::Full, Level::Rigid), (Level::Rigid, Level::Rigid), (Level::Rigid, Level::Full), (Level::Light, Level::Light), (Level::Light, Level::Full)] {
                if slab && (from == Level::Light || to == Level::Light) {
                    continue;
                }
                let mut w = World::new(true);
                w.car(kind, 0.0, 0.0, 0.0, from);
                let top = if slab { 0.2 } else { 0.0 };
                if slab {
                    let c = &mut w.cars[0];
                    c.sim.translate(DVec3::Y * (top + 0.05));
                    if let Some(rb) = &mut c.st.rigid {
                        rb.pos.y += top + 0.05;
                    }
                    w.wall("cube", [70.0, 0.3, 70.0], [0.0, 0.05, 0.0]);
                }
                let high = |w: &World| -> Vec<f64> {
                    let c = &w.cars[0];
                    c.def.wheels.iter().map(|d| ((procedural::models::wheel(&c.sim, d).unwrap().1.y - d.radius - top) * 1000.0).round()).collect()
                };
                let start = high(&w);
                w.run(0.1);
                let soon = high(&w);
                let c = &mut w.cars[0];
                transition(&mut c.sim, &mut c.st, &c.def, to, &|_, _| 0.0).unwrap();
                w.run(2.5);
                let end = high(&w);
                println!("{kind} slab {slab} {from:?} -> {to:?}: at first {start:?}, soon {soon:?}, then {end:?} mm");
                if end.iter().any(|h| !(-20.0..12.0).contains(h)) {
                    bad.push(format!("{kind} slab {slab} {from:?} -> {to:?}: {end:?} mm"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "wheels off their ground: {bad:#?}");
}
