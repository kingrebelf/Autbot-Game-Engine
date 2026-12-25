//! What a car runs into besides the ground and other cars: walls, posts and props that stand still, tree trunks,
//! and everything that moves on its own (crates, cones, boulders, logs, falling trees; see `coupling.rs`).
//!
//! Once a frame [`prepare`] lists, for every shape in reach, the points of the car that could touch it before the
//! next frame: its collision nodes, and for things slimmer than the gaps between them (posts, rails, cones, the
//! edges of a crate) points spread over the triangles between the nodes. The steps (2000 a second) then only
//! look at those points. A push on a point inside a triangle goes to its three nodes by their shares.
//!
//! Things that stand still are resolved by each car on its own ([`touch`], [`touch_rigid`]). Things that move are
//! shared by the cars of an island ([`BodyPair`], levels.rs): the push goes to both sides at once.

use super::levels::{body_frame, Level, LevelState, RigidBody, Shape};
use super::sim::Sim;
use crate::coupling::{OUT_MAX, OUT_RATE, Proxy, Side, Touch, What};
use crate::engine::Engine;
use crate::solids::{Kind, Solid};
use glam::{DMat3, DVec3};
use std::collections::HashMap;

/// Friction of walls and props without one of their own, and of bark.
const MU_SOLID: f64 = 0.7;
const MU_TRUNK: f64 = 0.6;
/// The most points of one car tested against one shape.
const MAX_POINTS: usize = 256;

/// A point of a car: a node, or a place in a triangle (shares of its corners).
#[derive(Clone, Copy, Debug)]
pub struct Pt {
    n: [u32; 3],
    b: [f64; 3],
    key: u64,
}

impl Pt {
    fn node(i: usize) -> Pt {
        Pt { n: [i as u32; 3], b: [1.0, 0.0, 0.0], key: i as u64 }
    }
    #[inline]
    fn of(&self, x: &[DVec3]) -> DVec3 {
        if self.b[0] == 1.0 {
            return x[self.n[0] as usize];
        }
        x[self.n[0] as usize] * self.b[0] + x[self.n[1] as usize] * self.b[1] + x[self.n[2] as usize] * self.b[2]
    }
}

/// The points of one car that can reach one shape this frame.
#[derive(Clone, Debug)]
struct Pair {
    thing: usize,
    shape: usize,
    pts: Vec<Pt>,
    faces: Vec<i8>,
}

/// What stands still near one car.
#[derive(Clone, Debug, Default)]
pub struct Near {
    /// entities with colliders (set once a frame by the caller), then trunks and `Sim::boxes`
    pub things: Vec<Proxy>,
    pairs: Vec<Pair>,
    /// how the car's mass moves, kept up to date through the frame's hits
    bulk: DVec3,
    /// shapes under or beside the car a wheel may stand on: (thing, shape)
    floors: Vec<(usize, usize)>,
}

/// One car and one moving thing in reach of it (`car`, `body`: places in the island's lists).
pub struct BodyPair {
    pub car: usize,
    pub body: usize,
    pairs: Vec<Pair>,
}

// ------------------------------------------------------------------ the two kinds of car

trait Car: Side<Pt = Pt> {
    fn at(&self, p: &Pt) -> DVec3;
    fn mu(&self, p: &Pt, slip: f64) -> f64;
    fn felt(&mut self, _p: &Pt, _t: Touch, _h: f64) {}
}

struct Soft<'a> {
    sim: &'a mut Sim,
    bulk: DVec3,
}

impl Side for Soft<'_> {
    type Pt = Pt;
    #[inline]
    fn vel(&self, p: &Pt, _: DVec3) -> DVec3 {
        p.of(&self.sim.v)
    }
    #[inline]
    fn kinv(&self, p: &Pt, _: DVec3, _: DVec3) -> f64 {
        (0..3).map(|k| p.b[k] * p.b[k] * self.sim.inv_m[p.n[k] as usize]).sum()
    }
    #[inline]
    fn apply(&mut self, p: &Pt, _: DVec3, j: DVec3) {
        for k in 0..3 {
            if p.b[k] != 0.0 {
                let i = p.n[k] as usize;
                self.sim.v[i] += j * (p.b[k] * self.sim.inv_m[i]);
            }
        }
        self.bulk += j / self.sim.mass.max(1.0);
    }
    fn bulk(&self, _: DVec3, _: DVec3) -> (DVec3, f64) {
        (self.bulk, 1.0 / self.sim.mass.max(1.0))
    }
    /// A tyre's node weighs a few hundred grams and carries a corner of the car: within one step the load presses it in at
    /// some metres a second, and let out as slowly as a panel it would come to rest a hand deep in a slab.
    #[inline]
    fn way_out(&self, p: &Pt, h: f64) -> (f64, f64) {
        if p.b[0] == 1.0 && self.sim.wheel_of(p.n[0] as usize) >= 0 { (0.2 / h, 6.0) } else { (OUT_RATE, OUT_MAX) }
    }
}

impl Car for Soft<'_> {
    #[inline]
    fn at(&self, p: &Pt) -> DVec3 {
        p.of(&self.sim.x)
    }
    /// Rolling grip while it holds, falling towards sliding grip as it slides (as on the ground).
    #[inline]
    fn mu(&self, p: &Pt, slip: f64) -> f64 {
        let i = p.n[0] as usize;
        let (s, k) = (self.sim.fric[i], self.sim.sfric[i]);
        if slip < 0.3 { s } else { k + (s - k) * (-(slip - 0.3) / 1.5).exp() }
    }
    #[inline]
    fn felt(&mut self, p: &Pt, t: Touch, h: f64) {
        if p.b[0] == 1.0 {
            self.sim.wheel_touch(p.n[0] as usize, t.jn / h, t.slip);
        }
    }
}

struct Stiff<'a> {
    rb: &'a mut RigidBody,
    shape: &'a Shape,
    iinv: DMat3,
    rot: DMat3,
}

impl<'a> Stiff<'a> {
    fn new(rb: &'a mut RigidBody, shape: &'a Shape) -> Stiff<'a> {
        let (iinv, rot) = (rb.inertia_inv_world(shape), rb.mat());
        Stiff { rb, shape, iinv, rot }
    }
}

impl Side for Stiff<'_> {
    type Pt = Pt;
    #[inline]
    fn vel(&self, _: &Pt, x: DVec3) -> DVec3 {
        self.rb.v + self.rb.w.cross(x - self.rb.pos)
    }
    #[inline]
    fn kinv(&self, _: &Pt, x: DVec3, d: DVec3) -> f64 {
        let rn = (x - self.rb.pos).cross(d);
        1.0 / self.shape.mass + rn.dot(self.iinv * rn)
    }
    #[inline]
    fn apply(&mut self, _: &Pt, x: DVec3, j: DVec3) {
        self.rb.v += j / self.shape.mass;
        self.rb.w += self.iinv * (x - self.rb.pos).cross(j);
    }
    fn bulk(&self, _: DVec3, _: DVec3) -> (DVec3, f64) {
        (self.rb.v, 1.0 / self.shape.mass)
    }
}

impl Car for Stiff<'_> {
    #[inline]
    fn at(&self, p: &Pt) -> DVec3 {
        self.rb.pos + self.rot * p.of(&self.shape.local)
    }
    fn mu(&self, _: &Pt, _: f64) -> f64 {
        1.0
    }
}

fn resolve<C: Car>(car: &mut C, thing: &mut Proxy, pair: &mut Pair, h: f64) {
    if thing.broken() {
        return;
    }
    let surface = thing.friction;
    for (p, face) in pair.pts.iter().zip(pair.faces.iter_mut()) {
        let x = car.at(p);
        let s = &thing.solids[pair.shape];
        if (x - s.center).length_squared() > s.reach * s.reach {
            *face = 0;
            continue;
        }
        let (sf, sl) = (car.mu(p, 0.0) * surface, car.mu(p, 1e9) * surface);
        // (the friction for the slip, between the two)
        let mu = |slip: f64| if slip < 0.3 { sf } else { sl + (sf - sl) * (-(slip - 0.3) / 1.5).exp() };
        if let Some(t) = thing.contact(car, p, pair.shape, x, 0.0, h, mu, face) {
            car.felt(p, t, h);
        }
    }
}

// ------------------------------------------------------------------ once a frame

/// The box round the car's collision nodes.
pub fn reach_of(sim: &Sim) -> (DVec3, DVec3) {
    let (mut lo, mut hi) = (sim.com, sim.com);
    for (i, x) in sim.x.iter().enumerate() {
        if sim.collide[i] {
            lo = lo.min(*x);
            hi = hi.max(*x);
        }
    }
    (lo, hi)
}

fn apart(alo: DVec3, ahi: DVec3, blo: DVec3, bhi: DVec3) -> bool {
    alo.cmpgt(bhi).any() || blo.cmpgt(ahi).any()
}

/// The points of the car within `margin` of a shape.
fn points(sim: &Sim, s: &Solid, margin: f64, wheels: bool) -> Vec<Pt> {
    let mut out: Vec<(f64, Pt)> = vec![];
    let far = (s.reach + margin).powi(2);
    let mut take = |x: DVec3, p: Pt| {
        if (x - s.center).length_squared() < far {
            let d = s.dist(x).0;
            if d < margin {
                out.push((d, p));
            }
        }
    };
    for (i, x) in sim.x.iter().enumerate() {
        if sim.collide[i] && (wheels || sim.wheel_of(i) < 0) {
            take(*x, Pt::node(i));
        }
    }
    // (a ball of a metre goes between the nodes of a car made of few: panels bigger than the gap get points inside)
    {
        let gap = (s.slimness().1 * 0.4).clamp(0.06, 0.4);
        for (ti, t) in sim.aero.iter().enumerate() {
            if !t.collision || t.n.iter().any(|i| !wheels && sim.wheel_of(*i) >= 0) {
                continue;
            }
            let [a, b, c] = t.n.map(|i| sim.x[i]);
            let mid = (a + b + c) / 3.0;
            let r2 = mid.distance_squared(a).max(mid.distance_squared(b)).max(mid.distance_squared(c));
            let r = r2.sqrt() + s.reach + margin;
            if mid.distance_squared(s.center) > r * r || s.dist(mid).0 > r2.sqrt() + margin {
                continue;
            }
            let long = a.distance(b).max(b.distance(c)).max(c.distance(a));
            let n = ((long / gap).ceil() as usize).clamp(1, 24);
            if n < 2 {
                continue;
            }
            for i in 0..=n {
                for j in 0..=n - i {
                    let k = n - i - j;
                    if i == n || j == n || k == n {
                        continue;
                    }
                    let w = [i as f64 / n as f64, j as f64 / n as f64, k as f64 / n as f64];
                    let x = a * w[0] + b * w[1] + c * w[2];
                    take(x, Pt { n: t.n.map(|i| i as u32), b: w, key: 1 << 63 | (ti as u64) << 16 | (i as u64) << 8 | j as u64 });
                }
            }
        }
    }
    if out.len() > MAX_POINTS {
        out.select_nth_unstable_by(MAX_POINTS, |a, b| a.0.total_cmp(&b.0));
        out.truncate(MAX_POINTS);
    }
    out.into_iter().map(|p| p.1).collect()
}

/// Lists of points for the shapes of `things` in reach, with the faces points were behind last frame.
fn pairs_of(sim: &Sim, things: &[Proxy], (lo, hi): (DVec3, DVec3), dt: f64, wheels: bool, faces: &HashMap<(u64, usize, u64), i8>) -> Vec<Pair> {
    let mut out = vec![];
    for (ti, t) in things.iter().enumerate() {
        let speed = (sim.com_v - t.v).length() + t.w.length() * (t.hi - t.lo).length() * 0.5;
        let margin = speed * dt * 1.3 + 0.08;
        if apart(lo - margin, hi + margin, t.lo, t.hi) {
            continue;
        }
        for (si, s) in t.solids.iter().enumerate() {
            let e = s.extents();
            if t.solids.len() > 1 && apart(lo - margin, hi + margin, s.center - e, s.center + e) {
                continue;
            }
            let pts = points(sim, s, margin, wheels);
            if pts.is_empty() {
                continue;
            }
            let f = if faces.is_empty() { vec![0; pts.len()] } else { pts.iter().map(|p| faces.get(&(key_of(t.what), si, p.key)).copied().unwrap_or(0)).collect() };
            out.push(Pair { thing: ti, shape: si, pts, faces: f });
        }
    }
    out
}

fn key_of(w: What) -> u64 {
    match w {
        What::Entity(i) | What::Body(i) => i as u64,
        What::Trunk(i) => 1 << 40 | i as u64,
        What::Tree(i) => 2 << 40 | i as u64,
        What::Log(i) => 3 << 40 | i as u64,
        What::Stone(i) => 4 << 40 | i as u64,
    }
}

/// Before a frame's steps: which points of the car can touch which of the things that stand still near it.
pub fn prepare(sim: &mut Sim, dt: f64) {
    let mut near = std::mem::take(&mut sim.near);
    near.bulk = sim.com_v;
    // trunks and plain boxes stand behind the entities
    near.things.retain(|t| matches!(t.what, What::Entity(id) if id != u32::MAX) || matches!(t.what, What::Log(_) | What::Stone(_)));
    for (i, t) in sim.trunks.iter().enumerate() {
        let half = (t.height * 0.5 + 0.15).max(0.2);
        let s = Solid::new(Kind::Cylinder, DVec3::new(t.x, t.base - 0.3 + half, t.z), DMat3::IDENTITY, DVec3::new(t.radius, half, t.radius));
        near.things.push(Proxy::fixed(What::Trunk(i), vec![s], MU_TRUNK));
    }
    for b in &sim.boxes {
        let s = Solid::new(Kind::Box, b.center, DMat3::from_cols(b.axes[0], b.axes[1], b.axes[2]), b.half);
        near.things.push(Proxy::fixed(What::Entity(u32::MAX), vec![s], MU_SOLID));
    }
    if near.things.is_empty() {
        near.pairs.clear();
        near.floors.clear();
        sim.near = near;
        return;
    }
    let faces = kept_faces(&near.pairs, &near.things);
    let reach = reach_of(sim);
    near.pairs = pairs_of(sim, &near.things, reach, dt, sim.soft, &faces);
    let grow = sim.com_v.length() * dt * 1.3 + 0.5;
    near.floors.clear();
    if !sim.soft {
        for (ti, t) in near.things.iter().enumerate() {
            if apart(reach.0 - grow, reach.1 + grow, t.lo, t.hi) {
                continue;
            }
            near.floors.extend((0..t.solids.len()).map(|si| (ti, si)));
        }
    }
    sim.near = near;
}

fn kept_faces(pairs: &[Pair], things: &[Proxy]) -> HashMap<(u64, usize, u64), i8> {
    let mut out = HashMap::new();
    for p in pairs {
        let Some(t) = things.get(p.thing) else { continue };
        for (pt, f) in p.pts.iter().zip(&p.faces) {
            if *f != 0 {
                out.insert((key_of(t.what), p.shape, pt.key), *f);
            }
        }
    }
    out
}

/// The things that move and can be reached by the car this frame.
pub fn body_pairs(car: usize, sim: &Sim, bodies: &[Proxy], dt: f64) -> Vec<BodyPair> {
    let reach = reach_of(sim);
    let all = pairs_of(sim, bodies, reach, dt, true, &HashMap::new());
    let mut out: Vec<BodyPair> = vec![];
    for p in all {
        match out.last_mut().filter(|b| b.body == p.thing) {
            Some(b) => b.pairs.push(p),
            None => out.push(BodyPair { car, body: p.thing, pairs: vec![p] }),
        }
    }
    out
}

// ------------------------------------------------------------------ every step

/// End of a soft car's step: out of the things that stand still.
#[inline]
pub fn touch(sim: &mut Sim, h: f64) {
    if sim.near.pairs.is_empty() {
        return;
    }
    let mut near = std::mem::take(&mut sim.near);
    let mut car = Soft { sim, bulk: near.bulk };
    for p in near.pairs.iter_mut() {
        resolve(&mut car, &mut near.things[p.thing], p, h);
    }
    near.bulk = car.bulk;
    sim.near = near;
}

/// End of a rigid car's step: the same.
pub fn touch_rigid(sim: &mut Sim, rb: &mut RigidBody, shape: &Shape, h: f64) {
    if sim.near.pairs.is_empty() {
        return;
    }
    let near = &mut sim.near;
    let mut car = Stiff::new(rb, shape);
    for p in near.pairs.iter_mut() {
        resolve(&mut car, &mut near.things[p.thing], p, h);
    }
}

/// One step of a car against a moving thing.
pub fn touch_body(sim: &mut Sim, st: &mut LevelState, body: &mut Proxy, pair: &mut BodyPair, h: f64) {
    match st.rigid.as_mut() {
        Some(rb) if st.level == Level::Rigid => {
            let mut car = Stiff::new(rb, &st.shape);
            for p in pair.pairs.iter_mut() {
                resolve(&mut car, body, p, h);
            }
        }
        _ => {
            let bulk = sim.near.bulk;
            let mut car = Soft { sim, bulk };
            for p in pair.pairs.iter_mut() {
                resolve(&mut car, body, p, h);
            }
            car.sim.near.bulk = car.bulk;
        }
    }
}

/// The ground under a rigid car's wheel: the terrain, or the top of something that stands on it.
#[inline]
pub fn floor(sim: &Sim, mount: DVec3) -> (f64, DVec3) {
    let mut g = sim.ground.at(mount.x, mount.z);
    for (t, s) in &sim.near.floors {
        if let Some((y, n)) = sim.near.things[*t].solids[*s].top_at(mount.x, mount.z, mount.y + 0.05) {
            if y > g.0 && n.y > 0.5 {
                g = (y, n);
            }
        }
    }
    g
}

// ------------------------------------------------------------------ the engine's side

/// What stands still in reach of a car, from the index of colliders.
pub fn scenery(e: &Engine, body: usize, sim: &Sim, dt: f64) -> Vec<Proxy> {
    let grow = sim.com_v.length() * dt * 1.5 + 0.6;
    let (lo, hi) = reach_of(sim);
    let mut out = vec![];
    let c = e.scripts.ctx.borrow();
    e.solids.near(body, lo - grow, hi + grow, |x| {
        if out.len() < 256 {
            let en = c.entities.get(x.at).filter(|n| n.id == x.id);
            let mu = en.and_then(|n| n.friction).map(|f| f as f64).unwrap_or(MU_SOLID);
            let mut p = Proxy::fixed(What::Entity(x.id), x.solids.to_vec(), mu);
            p.yields = en.map_or(f64::INFINITY, |n| crate::coupling::yield_energy_hook(e, n, x.rev));
            out.push(p);
        }
    });
    // trunks and logs on the ground
    out.extend(crate::treefall::lying_near(e, lo - grow, hi + grow));
    // stones and dead wood
    out.extend(stones(e, (lo + hi) * 0.5, ((hi - lo) * 0.5).length() + grow));
    out
}

/// Whether something fixed stands where the car (its middle, velocity, half its length) will be within `ahead` seconds.
pub fn in_the_way(e: &Engine, body: usize, at: DVec3, vel: DVec3, half_len: f64, ahead: f64) -> bool {
    let run = half_len + vel.length() * ahead;
    let dir = vel.normalize_or_zero();
    let mut hit = false;
    let mut d = half_len * 0.5;
    while d < run + 1.0 && !hit {
        let c = at + dir * d.min(run);
        // (from the bumper up, so the road and its kerbs do not count)
        e.solids.near(body, c - DVec3::new(0.8, 0.05, 0.8), c + DVec3::new(0.8, 0.3, 0.8), |x| hit |= x.solid || x.dynamic);
        d += 1.0;
    }
    hit
}

/// The stones, stumps and dead trunks of the forest within `r` metres of `at`, as things that stand still.
pub fn stones(e: &Engine, at: DVec3, r: f64) -> impl Iterator<Item = Proxy> {
    crate::stones::near_site(e, at, r).into_iter().take(128).map(|s| Proxy::fixed(What::Stone(s.id), vec![s.solid], crate::stones::FRICTION))
}

/// The shapes of a car for whoever walks into it or stands on it: its body, and the cabin on top.
pub fn hull_of(sim: &Sim) -> Vec<Solid> {
    let r = body_frame(sim);
    let rt = r.transpose();
    let local: Vec<DVec3> = sim.x.iter().zip(&sim.collide).filter(|(_, c)| **c).map(|(x, _)| rt * (*x - sim.com)).collect();
    if local.is_empty() {
        return vec![];
    }
    let bounds = |it: &mut dyn Iterator<Item = &DVec3>| it.fold((DVec3::MAX, DVec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    let (lo, hi) = bounds(&mut local.iter());
    // the bonnet: how high the car is at its ends
    let end = (hi.z - lo.z) * 0.15;
    let hood = local.iter().filter(|p| p.z < lo.z + end || p.z > hi.z - end).map(|p| p.y).fold(lo.y, f64::max);
    let solid = |lo: DVec3, hi: DVec3| Solid::new(Kind::Box, sim.com + r * ((lo + hi) * 0.5), r, ((hi - lo) * 0.5).max(DVec3::splat(0.02)));
    let mut out = vec![solid(lo, DVec3::new(hi.x, hood, hi.z))];
    if hi.y > hood + 0.1 {
        let (clo, chi) = bounds(&mut local.iter().filter(|p| p.y > hood + (hi.y - hood) * 0.5));
        out.push(solid(DVec3::new(clo.x, hood, clo.z), chi));
    }
    out
}

/// Cars that keep to their lanes whatever they meet (the light level), for the rigid bodies.
pub fn movers(e: &Engine, body: usize) -> Vec<crate::rigid::Mover> {
    let mut out = vec![];
    for v in e.vehicles.list.iter().filter(|v| v.body == body && v.lv.level == Level::Light) {
        let (s, r) = (&v.lv.shape, body_frame(&v.sim));
        let c = (s.lo + s.hi) * 0.5;
        out.push(crate::rigid::Mover { key: v.id as u64, solid: Solid::new(Kind::Box, v.sim.com + r * c, r, (s.hi - s.lo) * 0.5) });
    }
    // and the wood on the ground
    let me = e.sites[body].to_local(e.player.pos);
    for l in e.destroy.lying.list.iter().filter(|l| body == e.frame_body && l.solid.center.distance_squared(me) < 80.0 * 80.0).take(128) {
        let c = (l.solid.center * 20.0).round();
        out.push(crate::rigid::Mover { key: 1 << 62 | ((c.x as i64 as u64) & 0x1fffff) << 40 | ((c.y as i64 as u64) & 0xfffff) << 20 | ((c.z as i64 as u64) & 0xfffff), solid: l.solid.clone() });
    }
    out
}

/// The moving bodies in reach of the physical cars on `body` this frame.
pub fn moving(e: &Engine, body: usize, dt: f64, cars: &[(DVec3, DVec3, DVec3)]) -> Vec<Proxy> {
    let mut out: Vec<Proxy> = vec![];
    for (lo, hi, v) in cars {
        let Some(sim) = e.sims.get(&body) else { break };
        // (a body that comes at the car brings its own speed: rapier's boxes are where it is now)
        let grow = v.length() * dt * 1.5 + 0.6;
        for p in sim.proxies(*lo - grow, *hi + grow, dt) {
            if !out.iter().any(|q| q.what == p.what) {
                out.push(p);
            }
        }
    }
    if !cars.is_empty() {
        out.extend(crate::treefall::falling(e, body));
    }
    out
}

/// After a frame's steps: the bodies get what the cars did to them. Returns the hits on entities: (id, joules,
/// point, impulse).
pub fn give_back(e: &mut Engine, body: usize, bodies: &mut [Proxy]) -> Vec<(u32, f64, DVec3, DVec3)> {
    let mut hits = vec![];
    let Some(mut sim) = e.sims.remove(&body) else { return hits };
    {
        let mut c = e.scripts.ctx.borrow_mut();
        for p in bodies.iter_mut() {
            let What::Body(id) = p.what else { continue };
            if !p.touched() {
                continue;
            }
            let at = e.solids.get(id).map(|x| x.at);
            let ent = at.and_then(|i| c.entities.get_mut(i)).filter(|x| x.id == id);
            sim.settle(p, ent);
            let (j, i, at) = p.take_hit();
            hits.push((id, j, at, i));
        }
    }
    e.sims.insert(body, sim);
    hits
}

/// The hits a car gave the things that stand still: (id, joules, point, impulse) for entities, joules for trunks;
/// `logs` gets (place in the list of lying wood, impulse).
pub fn static_hits(sim: &mut Sim, logs: &mut Vec<(usize, DVec3)>) -> Vec<(u32, f64, DVec3, DVec3)> {
    let mut hits = vec![];
    for t in sim.near.things.iter_mut().filter(|t| t.touched()) {
        let (j, i, at) = t.take_hit();
        match t.what {
            What::Entity(id) if id != u32::MAX => hits.push((id, j, at, i)),
            What::Trunk(k) => {
                if let Some(h) = sim.trunk_hits.get_mut(k) {
                    *h += j;
                }
            }
            What::Log(k) => logs.push((k, i)),
            _ => {}
        }
    }
    hits
}

#[cfg(test)]
mod tests;
