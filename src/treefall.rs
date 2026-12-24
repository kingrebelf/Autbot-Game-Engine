//! A falling tree meets the world: cars, loose things, buildings and fences, other trees and people; and what lies
//! on the ground afterwards is in the way.
//!
//! destruction.rs swings a felled tree round its hinge under gravity until it lies on the ground. Here it is a rod on
//! that hinge ([`rod_of`]) with a mass and a moment of inertia, and each frame, before that swing, it is taken
//! through the shapes in its path ([`meet`]): each push goes to both sides, so a tree shoves a crate out of the
//! way and hardly slows, comes to rest on a house or across a car, and gives everything the energy it lands with
//! (`coupling::hit_entity_hook`). Cars take part in their own small steps ([`falling`], [`after_cars`]).
//!
//! Another tree in the way stands its ground if its trunk is strong enough (the falling one hangs in it, as they do
//! in a wood), else it goes over too, in the same direction, up to [`CHAIN`] times from the tree that was cut.
//!
//! Lying trunks and the logs cut from them are obstacles for cars and loose things ([`refresh_lying`]). A log a person
//! could roll away that is hit hard becomes a loose body of its own ([`loosen`]).

use crate::coupling::{Proxy, Rod, Touch, What};
use crate::destruction::{ChangeKey, Faller, Found};
use crate::engine::Engine;
use crate::scene::Entity;
use crate::solids::{Kind, Solid};
use glam::{DMat3, DVec3};
use serde_json::json;

/// How many trees in a row one felled tree can take down.
pub const CHAIN: u8 = 3;
/// Bending strength of green wood, Pa, and how far a trunk bends (rad) before it breaks or its roots let go.
const STRENGTH: f64 = 40.0e6;
const BEND: f64 = 0.2;
/// Heavier logs than this (kg) stay where they lie.
const LOOSE_MAX: f64 = 600.0;
const WOOD: f64 = 650.0;

/// A falling tree as a rod in the site frame.
#[derive(Clone, Debug)]
pub struct Rod1 {
    pub hinge: DVec3,
    /// up along the trunk when it stood, the way it falls, and the axis it turns about
    pub up: DVec3,
    pub dir: DVec3,
    pub axis: DVec3,
    pub theta: f64,
    pub omega: f64,
    pub height: f64,
    pub r: f64,
    pub mass: f64,
    /// moment of inertia about the hinge
    pub inertia: f64,
}

/// A log or a whole trunk that lies on the ground, for whoever may run into it.
#[derive(Clone, Debug)]
pub struct Lying {
    pub solid: Solid,
    pub mass: f64,
    /// the record and the place in its logs; None: a whole tree
    pub log: Option<(ChangeKey, usize)>,
}

/// What lies near the player, and when it was last looked up.
#[derive(Default)]
pub struct LyingList {
    pub list: Vec<Lying>,
    seen: (usize, usize, usize),
    at: DVec3,
    age: f64,
}

/// Mass of a tree: its trunk tapers, its crown is a fifth on top.
pub fn tree_mass(r: f64, height: f64) -> f64 {
    WOOD * std::f64::consts::PI * r * r * height * 0.45 * 1.2
}

/// Joules it takes to bend a standing trunk until it goes over.
pub fn stand_energy(r: f64) -> f64 {
    BEND * STRENGTH * std::f64::consts::PI * r.powi(3) / 4.0
}

impl Rod1 {
    pub fn new(hinge: DVec3, up: DVec3, dir: DVec3, theta: f64, omega: f64, height: f64, r: f64) -> Rod1 {
        let mass = tree_mass(r, height).max(1.0);
        let axis = up.cross(dir).normalize_or(DVec3::X);
        Rod1 { hinge, up, dir, axis, theta, omega, height, r, mass, inertia: mass * height * height / 3.0 }
    }

    pub fn along(&self) -> DVec3 {
        self.up * self.theta.cos() + self.dir * self.theta.sin()
    }

    /// Its shape: the trunk, thinner towards the top. The outer fifth of the crown is twigs that stop nothing.
    pub fn proxy(&self, slot: u32) -> Proxy {
        let a = self.along();
        let x = self.axis;
        let axes = DMat3::from_cols(x, a, x.cross(a));
        let part = |s0: f64, s1: f64, r: f64| {
            let half = (s1 - s0) * 0.5 * self.height;
            Solid::new(Kind::Cylinder, self.hinge + a * ((s0 + s1) * 0.5 * self.height), axes, DVec3::new(r, half, r))
        };
        let mut p = Proxy::fixed(What::Tree(slot), vec![part(0.0, 0.4, self.r), part(0.4, 0.8, self.r * 0.55)], 0.6);
        p.com = self.hinge;
        p.w = self.axis * self.omega;
        p.turn = p.w;
        p.iinv = DMat3::from_cols(self.axis * self.axis.x, self.axis * self.axis.y, self.axis * self.axis.z) * (1.0 / self.inertia);
        p
    }

    /// The box the trunk sweeps in `dt` seconds.
    fn reach(&self, dt: f64) -> (DVec3, DVec3) {
        let (mut lo, mut hi) = (self.hinge, self.hinge);
        for t in [self.theta, self.theta + self.omega * dt] {
            let p = self.hinge + (self.up * t.cos() + self.dir * t.sin()) * self.height * 0.8;
            lo = lo.min(p);
            hi = hi.max(p);
        }
        (lo - self.r - 0.3, hi + self.r + 0.3)
    }
}

/// Take the trunk through what is in its path for `dt` seconds: `things` get their pushes, and the rod's new turning
/// speed is returned. Small steps, since the top of a tall tree comes down at 25 m/s.
pub fn sweep(rod: &Rod1, things: &mut [Proxy], dt: f64) -> f64 {
    let mut tree = rod.proxy(0);
    // points along the trunk, close enough that nothing slips between them
    let gap = things.iter().flat_map(|t| &t.solids).map(|s| s.slimness().1).fold(0.6f64, f64::min).clamp(0.1, 0.6);
    let n = ((rod.height * 0.8 / gap).ceil() as usize).clamp(2, 200);
    let steps = ((rod.omega.abs() * rod.height * dt / 0.05).ceil() as usize).clamp(2, 12);
    let h = dt / steps as f64;
    let mut faces: Vec<i8> = vec![0; n];
    let ends: Vec<usize> = things.iter().map(|t| t.solids.len()).collect();
    for _ in 0..steps {
        // (its own weight, so that it presses on what holds it)
        for (ti, t) in things.iter_mut().enumerate() {
            for si in 0..ends[ti] {
                for (i, face) in faces.iter_mut().enumerate() {
                    let s = (i as f64 + 1.0) / n as f64 * 0.8;
                    let a = tree.solids[0].axes.y_axis;
                    let x = tree.com + a * (s * rod.height);
                    let r = rod.r * if s < 0.4 { 1.0 } else { 0.55 };
                    if t.broken() {
                        break;
                    }
                    let _: Option<Touch> = t.contact(&mut Rod(&mut tree), &(), si, x, r, h, |_| 0.5, face);
                    *face = 0;
                }
            }
            t.advance(h);
        }
        tree.advance(h);
    }
    rod.omega + tree.dw.dot(rod.axis)
}

/// The rod of a faller in the site frame of the body in view.
pub fn rod_of(e: &Engine, f: &Faller) -> Rod1 {
    let site = e.site();
    let hinge = site.to_local(f.base);
    let (ex, eu, ez) = site.axes_at(f.base);
    let l = |v: DVec3| DVec3::new(v.dot(ex), v.dot(eu), v.dot(ez));
    Rod1::new(hinge, l(f.frame.col(1)), l(f.dir), f.theta, f.omega, f.height as f64, f.trunk_r as f64)
}

/// Before the frame's swing: every falling tree against entities, loose bodies, other trees and the player.
pub fn meet(e: &mut Engine, dt: f64) {
    refresh_lying(e, dt);
    let fb = e.frame_body;
    let ids: Vec<u32> = e.destroy.fallers.iter().filter(|f| f.body == fb && !f.landed).map(|f| f.slot).collect();
    for slot in ids {
        let Some(i) = e.destroy.fallers.iter().position(|f| f.slot == slot) else { continue };
        let f = e.destroy.fallers[i].clone();
        let rod = rod_of(e, &f);
        let (lo, hi) = rod.reach(dt);
        // what stands still
        let mut things: Vec<Proxy> = vec![];
        {
            let c = e.scripts.ctx.borrow();
            e.solids.near(fb, lo, hi, |x| {
                // (what stands within the hinge was there when the tree grew)
                if things.len() < 128 {
                    let mut p = Proxy::fixed(What::Entity(x.id), x.solids.to_vec(), 0.6);
                    p.yields = c.entities.get(x.at).filter(|n| n.id == x.id).map_or(f64::INFINITY, |n| crate::coupling::yield_energy_hook(e, n, x.rev));
                    things.push(p);
                }
            });
        }
        // stones and dead wood (but its own stump, and what it grew beside)
        things.extend(crate::vehicle::bodies::stones(e, (lo + hi) * 0.5, ((hi - lo) * 0.5).length()).filter(|t| t.solids[0].dist(rod.hinge).0 > rod.r + 0.5));
        // the trees it may fall into: looked up once
        if f.near.is_none() {
            let site = e.sites[fb];
            let mid = site.to_body(rod.hinge + rod.dir * (rod.height * 0.45));
            let found: Vec<Found> = crate::destruction::find_trees(e, mid, rod.height * 0.45 + 1.0, 64)
                .into_iter()
                .filter(|o| {
                    let d = site.to_local(o.pos) - rod.hinge;
                    let ahead = d.dot(rod.dir);
                    ahead > 0.5 && (d - rod.dir * ahead - DVec3::Y * d.y).length() < rod.r + o.trunk_r as f64 + 0.4
                })
                .collect();
            e.destroy.fallers[i].near = Some(found);
        }
        let near = e.destroy.fallers[i].near.clone().unwrap_or_default();
        let site = e.sites[fb];
        for (k, o) in near.iter().enumerate() {
            let p = site.to_local(o.pos);
            let half = o.height as f64 * 0.4;
            let s = Solid::new(Kind::Cylinder, p + DVec3::Y * half, DMat3::IDENTITY, DVec3::new(o.trunk_r as f64 * 0.8, half, o.trunk_r as f64 * 0.8));
            let mut t = Proxy::fixed(What::Trunk(k), vec![s], 0.4);
            if f.chain < CHAIN {
                t.yields = stand_energy(o.trunk_r as f64);
            }
            things.push(t);
        }
        // loose bodies
        if let Some(sim) = e.sims.get(&fb) {
            things.extend(sim.proxies(lo, hi, 0.0));
        }
        things.retain(|t| !(t.lo.cmpgt(hi).any() || lo.cmpgt(t.hi).any()));
        let mut omega = rod.omega;
        if !things.is_empty() {
            omega = sweep(&rod, &mut things, dt);
        }
        let mut hits = crate::vehicle::bodies::give_back(e, fb, &mut things);
        let mut over = vec![];
        let mut held = false;
        for t in things.iter_mut() {
            held |= t.touched() && !t.movable();
            let broke = t.broken();
            let (j, imp, at) = t.take_hit();
            match t.what {
                What::Entity(id) if j > 0.0 => hits.push((id, j, at, imp)),
                What::Trunk(k) if broke => over.push(near[k].clone()),
                _ => {}
            }
        }
        crate::worldphys::report_hits(e, hits, "vehicle");
        omega = hit_player(e, &rod, omega, dt);
        if let Some(f) = e.destroy.fallers.iter_mut().find(|f| f.slot == slot) {
            f.omega = omega;
            f.held = if held && omega.abs() < 0.08 { f.held + dt as f32 } else { 0.0 };
            if !over.is_empty() {
                if let Some(n) = f.near.as_mut() {
                    n.retain(|o| !over.iter().any(|x| x.key == o.key && x.q == o.q));
                }
            }
        }
        for o in over {
            let cause = e.destroy.changes.get(&f.change).map(|c| c.cause.clone()).unwrap_or_else(|| "script".into());
            if crate::destruction::hit_tree(e, &o, 1.0e12, &cause, Some(f.dir), false).is_ok() {
                if let Some(n) = e.destroy.fallers.last_mut() {
                    n.chain = f.chain + 1;
                }
            }
        }
    }
}

/// The trunk on the player: he is thrown aside by it, and it hardly notices.
fn hit_player(e: &mut Engine, rod: &Rod1, omega: f64, _dt: f64) -> f64 {
    if e.vehicles.driving.is_some() || e.player.mode != crate::player::Mode::Walk || omega < 0.15 {
        return omega;
    }
    let site = e.sites[e.frame_body];
    let feet = site.to_local(e.player.pos);
    let a = rod.along();
    // the nearest place of the trunk to the body's middle line
    let (mut best, mut at) = (f64::MAX, DVec3::ZERO);
    for k in 0..4 {
        let p = feet + DVec3::Y * (0.3 + k as f64 * 0.45);
        let q = rod.hinge + a * (p - rod.hinge).dot(a).clamp(0.0, rod.height * 0.8);
        if p.distance(q) < best {
            (best, at) = (p.distance(q), q);
        }
    }
    if best > rod.r + e.player.radius as f64 {
        return omega;
    }
    let v = (rod.axis * omega).cross(at - rod.hinge);
    let to = (feet + DVec3::Y * 0.9 - at).normalize_or(DVec3::Y);
    let (ex, eu, ez) = site.axes_at(e.player.pos);
    let mine = DVec3::new(e.player.vel.dot(ex), e.player.vel.dot(eu), e.player.vel.dot(ez));
    let closing = (v - mine).dot(to);
    if closing < 0.5 {
        return omega;
    }
    let m = e.player.mass as f64;
    // the tree's mass as felt at that place
    let arm = (at - rod.hinge).length().max(0.5);
    let mt = rod.inertia / (arm * arm);
    let j = to * (closing / (1.0 / m + 1.0 / mt));
    let dv = j / m;
    // (mostly aside: the ground is under his feet)
    e.player.vel += ex * dv.x + ez * dv.z + eu * dv.y.max(0.0) * 0.3;
    let t = e.time;
    e.agent.emit(t, "player_hit", json!({"by": "tree", "speed": closing, "energy_j": 0.5 * closing * closing / (1.0 / m + 1.0 / mt), "impulse_ns": j.length()}));
    if e.settings.view == "third" {
        let key = crate::ragdoll::player_key(e);
        crate::ragdoll::push(e, key, crate::ragdoll::Impulse { part: None, point: None, vector: j });
    }
    omega - (at - rod.hinge).cross(j).dot(rod.axis) / rod.inertia
}

// ------------------------------------------------------------------ with cars

/// The trees that are coming down, for the cars' own steps.
pub fn falling(e: &Engine, body: usize) -> Vec<Proxy> {
    if body != e.frame_body {
        return vec![];
    }
    e.destroy.fallers.iter().filter(|f| f.body == body && !f.landed).map(|f| rod_of(e, f).proxy(f.slot)).collect()
}

/// What the cars did to them.
pub fn after_cars(e: &mut Engine, bodies: &[Proxy]) {
    for p in bodies {
        let What::Tree(slot) = p.what else { continue };
        if !p.touched() {
            continue;
        }
        if let Some(i) = e.destroy.fallers.iter().position(|f| f.slot == slot) {
            let axis = rod_of(e, &e.destroy.fallers[i]).axis;
            let f = &mut e.destroy.fallers[i];
            f.omega += p.dw.dot(axis);
        }
    }
}

// ------------------------------------------------------------------ what lies about

/// The lying trunks and logs within reach of the player's surroundings, looked up when trees changed, the player
/// moved on, or a second passed.
pub fn refresh_lying(e: &mut Engine, dt: f64) {
    let landed = e.destroy.fallers.iter().filter(|f| f.landed).count();
    let seen = (e.destroy.changes.len(), e.destroy.fallers.len(), landed);
    let me = e.player.pos;
    let l = &mut e.destroy.lying;
    l.age += dt;
    if l.seen == seen && l.age < 1.0 && l.at.distance_squared(me) < 400.0 {
        return;
    }
    (l.seen, l.age, l.at) = (seen, 0.0, me);
    let site = e.site();
    let fb = e.frame_body;
    let mut out = vec![];
    for f in e.destroy.fallers.iter().filter(|f| f.body == fb && f.landed) {
        let rod = rod_of(e, f);
        let p = rod.proxy(f.slot);
        for (s, part) in p.solids.into_iter().zip([0.75, 0.25]) {
            out.push(Lying { solid: s, mass: rod.mass * part, log: None });
        }
    }
    let name = &e.cosmos.bodies[fb].def.name;
    let lr = e.archetypes.get(crate::treegen::ARCH_LOG as usize).map_or(0.24, |a| a.species.trunk_radius) as f64;
    for (key, c) in e.destroy.changes.iter() {
        if c.logs.is_empty() || (c.body != *name) {
            continue;
        }
        let geo = e.forest.geo_of(key.1);
        if geo.origin.distance(me) > 600.0 {
            continue;
        }
        for (k, s) in c.logs.iter().enumerate() {
            let i = s.inst();
            let up = geo.frame.col(1);
            let (sin, cos) = (i.yaw() as f64).sin_cos();
            let x = geo.frame * DVec3::new(cos, 0.0, sin);
            let scale = i.scale() as f64;
            let r = lr * scale;
            let at = geo.origin + geo.frame * glam::Vec3::from(i.pos).as_dvec3() + up * (r * 0.9);
            if at.distance(me) > 400.0 {
                continue;
            }
            let (ex, eu, ez) = site.axes_at(at);
            let a = DVec3::new(x.dot(ex), x.dot(eu), x.dot(ez)).normalize_or(DVec3::X);
            let b = a.any_orthonormal_vector();
            let half = (crate::treegen::LOG_SPAN.1 - crate::treegen::LOG_SPAN.0) as f64 * 0.5 * scale;
            let solid = Solid::new(Kind::Cylinder, site.to_local(at), DMat3::from_cols(b, a, b.cross(a)), DVec3::new(r, half, r));
            out.push(Lying { solid, mass: WOOD * std::f64::consts::PI * r * r * 2.0 * half, log: Some((key.clone(), k)) });
        }
    }
    e.destroy.lying.list = out;
}

/// Lying wood in a box, as things that stand still: `What::Log` with the place in the list.
pub fn lying_near(e: &Engine, lo: DVec3, hi: DVec3) -> Vec<Proxy> {
    let mut out = vec![];
    for (i, l) in e.destroy.lying.list.iter().enumerate() {
        let h = l.solid.extents();
        if (l.solid.center - h).cmpgt(hi).any() || lo.cmpgt(l.solid.center + h).any() {
            continue;
        }
        out.push(Proxy::fixed(What::Log(i), vec![l.solid.clone()], 0.6));
    }
    out
}

/// A log was pushed with `impulse` (N s): if that can move it and it is not too heavy, it comes loose: it leaves
/// its record and goes on as a dynamic entity. Returns the entity's id.
pub fn loosen(e: &mut Engine, place: usize, impulse: DVec3) -> Option<u32> {
    let l = e.destroy.lying.list.get(place)?.clone();
    let (key, k) = l.log?;
    let dv = impulse.length() / l.mass;
    if l.mass > LOOSE_MAX || dv < 0.3 {
        return None;
    }
    crate::destruction::take_log(e, &key, k)?;
    e.destroy.lying.seen = (usize::MAX, 0, 0);
    e.destroy.lying.list.retain(|x| x.log.as_ref() != Some(&(key.clone(), k)));
    let q = glam::DQuat::from_mat3(&l.solid.axes).normalize();
    let s = l.solid.half;
    let p = l.solid.center + DVec3::Y * 0.03;
    let v = impulse / l.mass;
    let ent = Entity {
        name: "log".into(),
        mesh: "cylinder".into(),
        position: [p.x as f32, p.y as f32, p.z as f32],
        rotation: crate::rigid::euler(q),
        scale: [2.0 * s.x as f32, 2.0 * s.y as f32, 2.0 * s.x as f32],
        color: [0.27, 0.2, 0.14],
        velocity: [v.x as f32, v.y.clamp(-0.5, 2.0) as f32, v.z as f32],
        material: "wood".into(),
        mass: l.mass as f32,
        dynamic: true,
        collider: true,
        body: e.frame_body_name(),
        tags: vec!["log".into()],
        ..Default::default()
    };
    Some(e.spawn_entity(ent))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    /// The swing of destruction.rs without the ground.
    fn fall(rod: &mut Rod1, things: &mut [Proxy], seconds: f64) {
        for _ in 0..(seconds / DT) as usize {
            for t in things.iter_mut() {
                // (what the last frame did to it stays with it)
                t.v += std::mem::take(&mut t.dv);
                t.w += std::mem::take(&mut t.dw);
                (t.drift, t.turn) = (t.v, t.w);
            }
            rod.omega = sweep(rod, things, DT);
            for _ in 0..4 {
                rod.omega += 1.5 * 9.81 / rod.height * rod.theta.sin() * DT / 4.0;
                rod.theta += rod.omega * DT / 4.0;
            }
        }
    }

    fn tree(r: f64, h: f64) -> Rod1 {
        Rod1::new(DVec3::new(0.0, 0.6, 0.0), DVec3::Y, DVec3::X, 0.05, 0.05, h, r)
    }

    fn block(at: DVec3, size: [f32; 3], id: u32) -> Proxy {
        Proxy::fixed(What::Entity(id), Solid::from_entity(&Entity { scale: size, ..Default::default() }, at, DMat3::IDENTITY), 0.6)
    }

    /// Free, a tree goes past the horizontal; a house in the way holds it up, and gets the energy it came with.
    #[test]
    fn a_house_stops_a_tree() {
        let mut t = tree(0.2, 18.0);
        fall(&mut t, &mut [], 5.0);
        assert!(t.theta > std::f64::consts::FRAC_PI_2);
        let mut t = tree(0.2, 18.0);
        let mut house = [block(DVec3::new(9.0, 2.0, 0.0), [5.0, 4.0, 8.0], 7)];
        let drop = {
            // what gravity gives it on the way to the eaves at (6.5, 4)
            let angle = (6.5f64).atan2(4.0 - 0.6);
            t.mass * 9.81 * t.height * 0.5 * (1.0 - angle.cos())
        };
        fall(&mut t, &mut house, 8.0);
        let (j, i, at) = house[0].take_hit();
        println!("leans on the house at {:.0} deg, {j:.0} J of {drop:.0}, {i:.0} at {at:.1}", t.theta.to_degrees());
        assert!(t.theta.to_degrees() > 50.0 && t.theta.to_degrees() < 75.0 && t.omega.abs() < 0.05, "{} {}", t.theta.to_degrees(), t.omega);
        assert!(j > 0.4 * drop && j < 1.5 * drop, "{j} of {drop}");
        assert!(i.y < 0.0 && at.x > 6.0);
    }

    /// A crate under it is thrown and takes angular momentum from the tree, exactly as much as it got.
    #[test]
    fn a_crate_is_knocked_away() {
        let mut t = tree(0.2, 18.0);
        let mut c = block(DVec3::new(2.0, 9.0, 0.0), [1.0; 3], 3);
        c.what = What::Body(3);
        (c.im, c.iinv) = (1.0 / 60.0, DMat3::IDENTITY * (6.0 / 60.0));
        (t.theta, t.omega) = (0.05, 1.0);
        let before = t.inertia * t.omega;
        let mut things = [c];
        let mut w = t.omega;
        for _ in 0..40 {
            let p = &mut things[0];
            p.v += std::mem::take(&mut p.dv);
            p.w += std::mem::take(&mut p.dw);
            (p.drift, p.turn) = (p.v, p.w);
            w = sweep(&t, &mut things, DT);
            t.omega = w;
            t.theta += w * DT;
        }
        let p = &things[0];
        let (v, sp) = (p.v + p.dv, p.w + p.dw);
        let l = 60.0 * (p.com - t.hinge).cross(v) + sp * 10.0;
        println!("crate flies at {v:.2}, the tree slows from 1 to {w:.3} rad/s; angular momentum {before:.0} -> {:.0}", t.inertia * w + l.dot(t.axis));
        assert!(v.x > 5.0 && w > 0.8 && w < 1.0);
        assert!((t.inertia * w + l.dot(t.axis) - before).abs() < 0.02 * before);
    }

    /// Between trees of one size the first hangs up in the second; a big one takes a sapling along.
    #[test]
    fn trees_hold_or_take_each_other() {
        let meet = |r1: f64, h1: f64, r2: f64, at: f64| {
            let mut t = tree(r1, h1);
            let s = Solid::new(Kind::Cylinder, DVec3::new(at, 7.0, 0.05), DMat3::IDENTITY, DVec3::new(r2 * 0.8, 7.0, r2 * 0.8));
            let mut o = Proxy::fixed(What::Trunk(0), vec![s], 0.4);
            o.yields = stand_energy(r2);
            let mut l = [o];
            fall(&mut t, &mut l, 6.0);
            (t.theta.to_degrees(), l[0].broken())
        };
        let (a, broke) = meet(0.2, 18.0, 0.22, 6.0);
        println!("equals: hangs at {a:.0} deg, broke {broke}");
        assert!(!broke && a < 60.0);
        let (a, broke) = meet(0.4, 26.0, 0.09, 8.0);
        println!("a giant on a sapling: {a:.0} deg, broke {broke}");
        assert!(broke && a > 90.0);
    }
}
