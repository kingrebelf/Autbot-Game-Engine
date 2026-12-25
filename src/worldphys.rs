//! The engine's side of the physical world: the frame's step of the dynamic entities (rigid.rs), the index of
//! what can be hit (solids.rs), running water, and splashes. What meets what:
//!
//! | | ground | static entities | dynamic entities | cars | trees | player |
//! | --- | --- | --- | --- | --- | --- | --- |
//! | dynamic entities | rapier | rapier | rapier | coupling.rs | rapier, falling: coupling.rs | rapier |
//! | cars | sim.rs, levels.rs | bodies.rs | coupling.rs | collide.rs | bodies.rs | |
//! | falling trees | treefall.rs | coupling.rs | coupling.rs | coupling.rs | treefall.rs | treefall.rs |
//! | player | player.rs | player.rs | player.rs, pushed by rapier's capsule | | forest.rs | |

use crate::engine::{Engine, RigidState};
use crate::procgen::{BodyData, Stamps, WPos};
use crate::scene::Entity;
use crate::universe::{BodyKind, Site};
use glam::{DMat3, DVec3};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

/// How fast the water runs at site (x, z), m/s in the site frame: along the river, downhill, by Manning's formula
/// for its slope and depth (a stony bed). Zero in the sea and away from rivers. About ten terrain evaluations.
pub fn current(data: &BodyData, stamps: &Stamps, site: &Site, x: f64, z: f64) -> DVec3 {
    if !data.has_water {
        return DVec3::ZERO;
    }
    let river = |x: f64, z: f64| {
        let dir = site.dir(x, z);
        data.height_river(WPos::from_d(dir * data.radius), dir.as_vec3(), stamps)
    };
    let (h, r) = river(x, z);
    if h >= r.wl || r.wl < data.sea_level + 0.3 || r.d == f32::MAX {
        return DVec3::ZERO;
    }
    // the river's line is where the distance to it does not change
    let e = 1.5;
    let dd = |dx: f64, dz: f64| (river(x + dx, z + dz).1.d - river(x - dx, z - dz).1.d) as f64;
    let across = glam::DVec2::new(dd(e, 0.0), dd(0.0, e)).normalize_or_zero();
    // and it runs towards the lower land
    let l = 30.0;
    let rise = |dx: f64, dz: f64| {
        let r = river(x + dx, z + dz).1;
        if r.rise > 0.0 { r.rise as f64 } else { (r.wl - data.sea_level) as f64 }
    };
    let grad = glam::DVec2::new(rise(l, 0.0) - rise(-l, 0.0), rise(0.0, l) - rise(0.0, -l)) / (2.0 * l);
    let along = if across == glam::DVec2::ZERO { -grad.normalize_or_zero() } else { across.perp() };
    let s = -grad.dot(along);
    let dir = along * s.signum();
    let depth = ((r.wl - h) as f64).clamp(0.05, 3.0);
    let v = (depth.powf(2.0 / 3.0) * s.abs().clamp(1e-4, 0.05).sqrt() / 0.04).clamp(0.1, 3.5);
    DVec3::new(dir.x * v, 0.0, dir.y * v)
}

/// A key that changes when the terrain of a body does.
pub fn ground_key(e: &Engine, b: usize) -> u64 {
    (Arc::as_ptr(&e.body_stamps[b]) as u64).rotate_left(17) ^ Arc::as_ptr(&e.cosmos.bodies[b].data) as u64
}

/// Bring the index of colliders up to date (once a frame, before anything asks it).
pub fn refresh_index(e: &mut Engine) {
    let mut index = std::mem::take(&mut e.solids);
    {
        let c = e.scripts.ctx.borrow();
        let key = (0..e.body_stamps.len()).fold(0u64, |a, b| a.rotate_left(7) ^ ground_key(e, b));
        index.refresh(&c.entities, &|b| e.body_or_home(b), &|b, x, z| e.ground_on(b, x, z) as f64, key);
    }
    e.solids = index;
}

/// One physics step for every entity with `dynamic: true` (see rigid.rs): one rapier simulation
/// per body, in its site frame, with our gravity, buoyancy and drag. Dynamic entities tumble and
/// hit each other, static entities with colliders, tree trunks near them, the player and the ground.
pub fn step_entities(e: &mut Engine, dt: f64) {
    if dt <= 0.0 {
        return;
    }
    let mut index = std::mem::take(&mut e.solids);
    let mut sims = std::mem::take(&mut e.sims);
    let mut states = std::mem::take(&mut e.rigid);
    let tree_version = e.destroy.changes.len() + e.destroy.fallers.len();
    let fb = e.frame_body;
    let mut hits = vec![];
    {
        let mut c = e.scripts.ctx.borrow_mut();
        let mut on: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, b) in index.dynamics(&c.entities) {
            // snap new dynamic entities onto the ground: from now on their height is their own
            let x = &mut c.entities[i];
            if x.snap_to_ground {
                x.position[1] += e.ground_on(b, x.position[0] as f64, x.position[2] as f64);
                x.snap_to_ground = false;
            }
            if e.cosmos.bodies[b].def.kind != BodyKind::Star {
                on.entry(b).or_default().push(i);
            }
        }
        sims.retain(|b, _| on.contains_key(b));
        let n: usize = on.values().map(|v| v.len()).sum();
        if states.len() != n {
            let live: std::collections::HashSet<u32> = on.values().flatten().map(|i| c.entities[*i].id).collect();
            states.retain(|id, _| live.contains(id));
        }
        for (b, idx) in on {
            let rt = &e.cosmos.bodies[b];
            let (site, data, stamps) = (e.sites[b], rt.data.clone(), e.body_stamps[b].clone());
            let sim = sims.entry(b).or_default();
            {
                let dynamic: Vec<&Entity> = idx.iter().map(|&i| &c.entities[i]).collect();
                sim.sync(&dynamic);
            }
            sim.scenery(&index, b, &c.entities);
            if b == fb {
                let walking = e.vehicles.driving.is_none() && matches!(e.player.mode, crate::player::Mode::Walk);
                let feet = site.to_local(e.player.pos);
                let on = e.player.standing_on;
                sim.set_player(Some(feet), e.player.eye_height as f64 + 0.1, on.is_some());
                if let Some(id) = on.filter(|_| walking) {
                    // the weight of who stands on it
                    let g = rt.def.surface_gravity * e.settings.gravity_scale as f64;
                    sim.load(id, feet, DVec3::NEG_Y * (e.player.mass as f64 * g));
                }
                sim.set_movers(&crate::vehicle::bodies::movers(e, b));
                // tree trunks near bodies that move
                if sim.tree_version != tree_version {
                    sim.clear_trunks();
                    sim.tree_version = tree_version;
                }
                let land = sim.bare_land();
                if !land.is_empty() {
                    // (each square is looked up once, however many pieces of rubble fly over it)
                    let r = crate::rigid::WOOD_CELL * 0.75 + 1.0;
                    for (cell, p) in land {
                        // (land nobody has looked at yet is worked out on another thread)
                        if !crate::destruction::trees_soon(e, site.to_body(p), r + crate::stones::FAR[0]) {
                            continue;
                        }
                        let found = crate::destruction::find_trees(e, site.to_body(p), r, 200);
                        let trunks: Vec<crate::rigid::Trunk> = found.iter().map(|f| crate::rigid::Trunk { base: site.to_local(f.pos), radius: f.trunk_r as f64, height: f.height as f64 }).collect();
                        sim.add_wood(cell, &trunks, &crate::stones::near_site(e, p, r));
                    }
                }
            } else {
                sim.set_player(None, 0.0, false);
                sim.set_movers(&[]);
            }
            let (now, wind) = (e.time, e.settings.wind);
            let water = data.has_water;
            let surface = |x: f64, z: f64| {
                let dir = site.dir(x, z);
                if water {
                    let (g, w) = data.height_water_dir(dir, &stamps);
                    (g as f64, w as f64)
                } else {
                    (data.height_dir(dir, &stamps) as f64, f64::NEG_INFINITY)
                }
            };
            let env = crate::rigid::Env {
                surface: &surface,
                current: &|x, z| current(&data, &stamps, &site, x, z),
                swell: &|x, z, depth, level| crate::swell::offset(site.dir(x, z) * data.radius, depth as f32, (level - data.sea_level as f64) as f32, now, wind) as f64,
                gm: crate::universe::G_CONST * rt.mass * e.settings.gravity_scale as f64,
                radius: rt.def.radius,
                air: crate::physics::AIR_DENSITY * rt.def.atmosphere.clamp(0.0, 1.0) as f64,
                drag: e.settings.air_drag,
                terrain_version: Arc::as_ptr(&stamps) as usize,
            };
            // (the entities in the order of `idx`, which ascends)
            let mut refs: Vec<&mut Entity> = pick(&mut c.entities, &idx);
            let out = sim.step(&env, &mut refs, dt);
            for (x, o) in refs.iter().zip(&out) {
                let st = states.entry(x.id).or_insert_with(RigidState::default);
                st.contact = o.contact;
                st.asleep = o.asleep;
                st.pos = x.position;
                // a sudden change of speed is a hit (not the first frame, when it is still settling)
                if b == fb && st.still > 0.0 {
                    if o.splash.abs() > 1.5 {
                        let size = (x.scale[0].abs() * x.scale[1].abs() * x.scale[2].abs()).cbrt() as f64;
                        hits.push(("entity_splash", json!({"id": x.id, "speed": o.splash, "size": size, "position": x.position})));
                    } else if o.impact > 3.0 {
                        hits.push(("entity_hit", json!({"id": x.id, "speed": o.impact, "position": x.position})));
                    }
                }
                st.still += dt;
            }
        }
    }
    for (k, h) in hits {
        if k == "entity_splash" {
            let p = h["position"].as_array().map(|a| [0, 1, 2].map(|i| a[i].as_f64().unwrap_or(0.0))).unwrap_or_default();
            splash(e, DVec3::from_array(p), h["speed"].as_f64().unwrap_or(0.0).abs(), h["size"].as_f64().unwrap_or(1.0));
        }
        e.agent.emit(e.time, k, h);
    }
    e.sims = sims;
    e.rigid = states;
    e.solids = index;
}

/// The entities at the places `idx` (ascending), all at once.
pub fn pick<'a>(list: &'a mut [Entity], idx: &[usize]) -> Vec<&'a mut Entity> {
    let mut out = Vec::with_capacity(idx.len());
    let mut rest = list;
    let mut at = 0;
    for &i in idx {
        let (_, tail) = std::mem::take(&mut rest).split_at_mut(i - at);
        let (one, tail) = tail.split_first_mut().unwrap();
        out.push(one);
        rest = tail;
        at = i + 1;
    }
    out
}

/// Water thrown up at a place (site frame of the body in view) by something `size` metres across that broke the
/// surface at `speed` m/s: a burst of the `splash` particles, as big as the hit was hard.
pub fn splash(e: &mut Engine, p: DVec3, speed: f64, size: f64) {
    if (e.sites[e.frame_body].to_body(p) - e.player.pos).length() > 150.0 {
        return;
    }
    let site = e.sites[e.frame_body];
    let h = {
        let data = &e.cosmos.bodies[e.frame_body].data;
        data.height_water_dir(site.dir(p.x, p.z), &e.body_stamps[e.frame_body]).1 as f64
    };
    let k = ((speed / 6.0) * size.max(0.2).sqrt()).clamp(0.25, 3.0);
    // (faster water flies higher; a larger hit throws up more of it, in larger clots)
    let v = (0.45 + 0.55 * k).min(1.8);
    let style = json!({"size": [0.022 * (0.6 + 0.4 * k), 0.012 * (0.6 + 0.4 * k)], "speed": [1.8 * v, 5.5 * v], "radius": 0.15 + 0.3 * size.min(4.0), "burst": (60.0 + 90.0 * k) as u32});
    let _ = e.particles.add("splash", &style, [p.x, h, p.z], None);
}

/// The water over a place (site frame of body `b`), for a car: None when there is none within a few metres.
/// `wet`: it was in the water a moment ago (then the current counts too).
pub fn water_at(e: &Engine, b: usize, p: DVec3, wet: bool) -> Option<crate::vehicle::water::Water> {
    let data = &e.cosmos.bodies[b].data;
    if !data.has_water {
        return None;
    }
    let site = &e.sites[b];
    let still = |x: f64, z: f64| {
        let (g, w) = data.height_water_dir(site.dir(x, z), &e.body_stamps[b]);
        (g as f64, w as f64)
    };
    let (g, w) = still(p.x, p.z);
    if g >= w || p.y > w + 12.0 {
        return None;
    }
    let depth = w - g;
    let wave = |x: f64, z: f64, t: f64| crate::swell::offset(site.dir(x, z) * data.radius, depth as f32, (w - data.sea_level as f64) as f32, t, e.settings.wind) as f64;
    let r = 1.5;
    let h = [wave(p.x - r, p.z, e.time), wave(p.x + r, p.z, e.time), wave(p.x, p.z - r, e.time), wave(p.x, p.z + r, e.time)];
    let mean = h.iter().sum::<f64>() * 0.25;
    let mut v = if wet { current(data, &e.body_stamps[b], site, p.x, p.z) } else { DVec3::ZERO };
    v.y = (wave(p.x, p.z, e.time) - wave(p.x, p.z, e.time - 0.05)) / 0.05;
    let n = DVec3::new((h[0] - h[1]) / (2.0 * r), 1.0, (h[2] - h[3]) / (2.0 * r)).normalize();
    Some(crate::vehicle::water::Water { at: DVec3::new(p.x, w + mean, p.z), n, v })
}

/// Tell the entities what hit them: (id, joules, point, impulse), from cars, trees and falls. Weak touches are not
/// worth telling.
pub fn report_hits(e: &mut Engine, mut hits: Vec<(u32, f64, DVec3, DVec3)>, cause: &str) {
    hits.retain(|h| h.1 > 5.0);
    for (id, j, at, i) in hits {
        crate::coupling::hit_entity_hook(e, id, j, at, i, cause);
        // (the push times half its closing speed is the energy; a slow shove is not a hit)
        let speed = 2.0 * j / i.length().max(1.0);
        if j > 500.0 && speed > 2.0 {
            let t = e.time;
            e.agent.emit(t, "entity_hit", json!({"id": id, "by": cause, "speed": speed, "energy_j": j, "impulse_ns": i.length(), "position": [at.x, at.y, at.z]}));
        }
    }
}

/// The things near the player that he walks into, stands on and climbs, where they are now (body frame).
pub fn things_near(e: &Engine) -> Vec<crate::player::Thing> {
    things_within(e, 3.0 + e.player.vel.length().min(100.0) * 0.1)
}

/// The shapes of entities, lying trees and cars (but the one the player drives) within `r` metres of the player.
pub fn things_within(e: &Engine, r: f64) -> Vec<crate::player::Thing> {
    use crate::player::Thing;
    let b = e.frame_body;
    let site = &e.sites[b];
    let me = site.to_local(e.player.pos);
    let (lo, hi) = (me - DVec3::new(r, r, r), me + DVec3::new(r, r + 2.0, r));
    let mut out = vec![];
    // the site's axes hardly turn within a few metres: one frame does for all of them
    let (ex, eu, ez) = site.axes_at(e.player.pos);
    let axes = DMat3::from_cols(ex, eu, ez);
    let put = |s: &crate::solids::Solid| {
        let mut s = s.clone();
        s.center = e.player.pos + axes * (s.center - me);
        s.axes = axes * s.axes;
        s
    };
    e.solids.near(b, lo, hi, |x| {
        for s in x.solids.iter() {
            out.push(Thing { id: x.id, solid: put(s), vel: DVec3::ZERO, spin: DVec3::ZERO, com: DVec3::ZERO, firm: 1.0 });
        }
    });
    if let Some(sim) = e.sims.get(&b) {
        for p in sim.proxies(lo, hi, 0.0) {
            let crate::coupling::What::Body(id) = p.what else { continue };
            let m = if p.im > 0.0 { 1.0 / p.im } else { f64::INFINITY };
            // (a push of some 400 N slides what weighs less than a person; a car's weight stays)
            let firm = ((m - 40.0) / 260.0).clamp(0.15, 1.0);
            for s in &p.solids {
                out.push(Thing { id, solid: put(s), vel: axes * p.v, spin: axes * p.w, com: e.player.pos + axes * (p.com - me), firm });
            }
        }
    }
    crate::stones::near(e, e.player.pos, r, |s| {
        out.push(Thing { id: STONE_ID + (s.id & 0x0FFF_FFFF), solid: s.solid.clone(), vel: DVec3::ZERO, spin: DVec3::ZERO, com: DVec3::ZERO, firm: 1.0 });
    });
    for (i, l) in e.destroy.lying.list.iter().enumerate() {
        if (l.solid.center - me).length() < l.solid.reach + r {
            out.push(Thing { id: LYING_ID + i as u32, solid: put(&l.solid), vel: DVec3::ZERO, spin: DVec3::ZERO, com: DVec3::ZERO, firm: 1.0 });
        }
    }
    for v in e.vehicles.list.iter().filter(|v| v.body == b && e.vehicles.driving != Some(v.id) && v.lv.level != crate::vehicle::levels::Level::Abstract) {
        if (v.sim.com - me).length() > r + 8.0 {
            continue;
        }
        for s in crate::vehicle::bodies::hull_of(&v.sim) {
            out.push(Thing { id: VEHICLE_ID + v.id, solid: put(&s), vel: axes * v.sim.com_v, spin: DVec3::ZERO, com: e.player.pos, firm: 1.0 });
        }
    }
    out
}

/// `Player::standing_on` for a car: this plus its id (entity ids are far below).
pub const VEHICLE_ID: u32 = 0xF000_0000;
/// The same for trunks and logs on the ground: this plus the place in the list of lying wood.
pub const LYING_ID: u32 = 0xE000_0000;
/// The same for the stones and dead trunks of the forest: this plus the stone's own number.
pub const STONE_ID: u32 = 0xD000_0000;

#[cfg(test)]
mod tests {
    use super::*;

    /// Rivers run along their beds and downhill: following the current for a kilometre stays in the river and ends lower.
    #[test]
    fn rivers_carry_things_downstream() {
        let seed = 1337;
        let cosmos = crate::universe::Cosmos::build(crate::universe::Universe::new_world(seed, 320_000.0, 40.0), seed, 40.0).unwrap();
        let sp = cosmos.pick_spawn(cosmos.home);
        let d = &cosmos.bodies[cosmos.home].data;
        let site = Site::new(0, 320_000.0, sp[0], sp[1]);
        let none = Stamps::none();
        let wet = |x: f64, z: f64| {
            let (h, w) = d.height_water_dir(site.dir(x, z), none);
            (w > h && w > d.sea_level + 1.5, w)
        };
        let (mut tried, mut lower, mut kept, mut fastest) = (0, 0, 0, 0.0f64);
        let t = std::time::Instant::now();
        let mut n = 0;
        for i in 0..200_000u32 {
            let (a, r) = (i as f64 * 2.399963, 15_000.0 * (i as f64 / 200_000.0).sqrt());
            let (mut x, mut z) = (r * a.cos(), r * a.sin());
            let (w, l0) = wet(x, z);
            if !w {
                continue;
            }
            tried += 1;
            let mut l = l0;
            let mut steps = 0;
            for _ in 0..200 {
                let v = current(d, none, &site, x, z);
                n += 1;
                fastest = fastest.max(v.length());
                if v == DVec3::ZERO {
                    break;
                }
                let v = v.normalize() * 2.0;
                x += v.x;
                z += v.z;
                let (w, now) = wet(x, z);
                if !w {
                    break;
                }
                l = now;
                steps += 1;
            }
            lower += (l <= l0 + 0.05) as i32;
            kept += (steps > 25) as i32;
            if tried >= 60 {
                break;
            }
        }
        println!("{tried} river places: {lower} end no higher, {kept} stay in the river for 50 m or more, fastest {fastest:.1} m/s, {:.0} us each", t.elapsed().as_secs_f64() * 1e6 / n as f64);
        assert!(tried >= 30 && lower * 10 >= tried * 8 && kept * 10 >= tried * 6, "{tried} {lower} {kept}");
    }
}
