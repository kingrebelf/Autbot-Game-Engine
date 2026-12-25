//! Contact between things that are simulated by different solvers.
//!
//! Cars run at 2000 steps a second in their own solver, the rigid bodies (rigid.rs) at 60 in rapier, falling trees
//! in destruction.rs. What meets is described to each other as a [`Proxy`]: a set of convex shapes with a
//! velocity, a mass and an inertia (or none: a wall). While the cars take their small steps, a proxy moves the way
//! its own solver moved it this frame plus whatever the cars' pushes add; the pushes are applied to both sides
//! at once, equal and opposite, so momentum is conserved to rounding, and at the end of the frame the proxy's change
//! of velocity and place is given back to its solver (`rigid::Sim::settle`).
//!
//! The contact itself works on velocities: a point that is inside a shape and moving further in is stopped (by the
//! impulse that does exactly that for the masses at the point), one that is a little too deep is let out slowly, and
//! friction takes the sliding speed up to Coulomb's limit. Contacts are done one after the other on the updated
//! velocities, so twenty nodes of a car on one light crate cannot over-push it the way twenty springs would.

use crate::solids::{Kind, Solid};
use glam::{DMat3, DQuat, DVec3};

/// What a proxy stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// an entity that does not move
    Entity(u32),
    /// a dynamic entity (rigid.rs)
    Body(u32),
    /// a standing tree: its place in the caller's list
    Trunk(usize),
    /// a falling or lying tree: its loose slot (destruction.rs)
    Tree(u32),
    /// a log on the ground: its place in the caller's list
    Log(usize),
    /// a stone, a stump or a dead trunk of the forest (stones.rs)
    Stone(u32),
}

/// Loose things lighter than this, kg, give way when something presses them onto the ground, at this push per kg, m/s2.
const LIGHT: f64 = 12.0;
const SQUASH: f64 = 40.0;

/// One side of a contact: something with shapes that points are pushed out of.
#[derive(Clone, Debug)]
pub struct Proxy {
    pub what: What,
    pub solids: Vec<Solid>,
    /// what it turns about: the centre of mass, or the hinge of a falling tree
    pub com: DVec3,
    pub v: DVec3,
    pub w: DVec3,
    /// 1 / kg, and the inverse inertia in the site frame; zero for what cannot be moved
    pub im: f64,
    pub iinv: DMat3,
    pub friction: f64,
    /// how its own solver moves it this frame: metres and radians per second of the frame
    pub drift: DVec3,
    pub turn: DVec3,
    /// touching something fixed: (point, normal out of the fixed thing). Pushes against these go into the ground
    pub blocks: Vec<(DVec3, DVec3)>,
    pub asleep: bool,
    /// changes the pushes made: velocity, spin, and the way it moved because of them
    pub dv: DVec3,
    pub dw: DVec3,
    pub dx: DVec3,
    pub dturn: DVec3,
    /// what hit it since the caller last looked: joules (the push times how fast the hitter's mass was closing),
    /// the sum of the pushes on it (N s), and where (their mean point)
    pub energy: f64,
    pub impulse: DVec3,
    pub point: DVec3,
    weight: f64,
    /// joules it takes before it gives way: past it, it stops nobody for the rest of the frame (infinite: never)
    pub yields: f64,
    /// box round the shapes now
    pub lo: DVec3,
    pub hi: DVec3,
}

/// The side whose points are tested: a soft car's nodes, a rigid car, a tree trunk, the player.
pub trait Side {
    type Pt;
    fn vel(&self, p: &Self::Pt, x: DVec3) -> DVec3;
    /// inverse effective mass at the point along a direction
    fn kinv(&self, p: &Self::Pt, x: DVec3, d: DVec3) -> f64;
    fn apply(&mut self, p: &Self::Pt, x: DVec3, j: DVec3);
    /// velocity of its mass as a whole, for the energy of a hit, and 1 / that mass (for what hangs on a hinge: of
    /// the place `x` that hits, and its share of the mass there along `n`)
    fn bulk(&self, x: DVec3, n: DVec3) -> (DVec3, f64);
    /// its axis, if the points lie along a rod: what touches a rod between its ends pushes square to it
    #[inline]
    fn axis(&self) -> Option<DVec3> {
        None
    }
    /// How fast a point that is inside is let out: per second and metre of depth, and at most (m/s).
    #[inline]
    fn way_out(&self, _pt: &Self::Pt, _h: f64) -> (f64, f64) {
        (OUT_RATE, OUT_MAX)
    }
}

/// What a contact did.
#[derive(Clone, Copy, Debug, Default)]
pub struct Touch {
    /// impulse along the normal, N s
    pub jn: f64,
    /// how fast it slid, m/s
    pub slip: f64,
}

/// Depth a resting contact keeps, m, and how fast deeper ones are let out: per second of depth, and at most.
const SLOP: f64 = 0.002;
pub const OUT_RATE: f64 = 30.0;
pub const OUT_MAX: f64 = 1.0;

impl Proxy {
    pub fn fixed(what: What, solids: Vec<Solid>, friction: f64) -> Proxy {
        let com = solids.first().map(|s| s.center).unwrap_or_default();
        let mut p = Proxy {
            what,
            solids,
            com,
            v: DVec3::ZERO,
            w: DVec3::ZERO,
            im: 0.0,
            iinv: DMat3::ZERO,
            friction,
            drift: DVec3::ZERO,
            turn: DVec3::ZERO,
            blocks: vec![],
            asleep: false,
            dv: DVec3::ZERO,
            dw: DVec3::ZERO,
            dx: DVec3::ZERO,
            dturn: DVec3::ZERO,
            energy: 0.0,
            impulse: DVec3::ZERO,
            point: DVec3::ZERO,
            weight: 0.0,
            yields: f64::INFINITY,
            lo: DVec3::ZERO,
            hi: DVec3::ZERO,
        };
        p.bounds();
        p
    }

    pub fn bounds(&mut self) {
        (self.lo, self.hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
        for s in &self.solids {
            let h = s.extents();
            self.lo = self.lo.min(s.center - h);
            self.hi = self.hi.max(s.center + h);
        }
    }

    pub fn vel(&self, x: DVec3) -> DVec3 {
        self.v + self.dv + (self.w + self.dw).cross(x - self.com)
    }

    pub fn kinv(&self, x: DVec3, d: DVec3) -> f64 {
        if self.im == 0.0 && self.iinv == DMat3::ZERO {
            return 0.0;
        }
        let rn = (x - self.com).cross(d);
        self.im + rn.dot(self.iinv * rn)
    }

    fn kick(&mut self, x: DVec3, j: DVec3) {
        self.dv += j * self.im;
        self.dw += self.iinv * (x - self.com).cross(j);
    }

    pub fn movable(&self) -> bool {
        self.im > 0.0 || self.iinv != DMat3::ZERO
    }

    /// Was it pushed since the frame began?
    pub fn touched(&self) -> bool {
        self.weight > 0.0
    }

    pub fn broken(&self) -> bool {
        self.energy > self.yields
    }

    /// Give back and forget what hit it: (joules, impulse, point).
    pub fn take_hit(&mut self) -> (f64, DVec3, DVec3) {
        let h = (self.energy.max(0.0), self.impulse, self.point);
        (self.energy, self.impulse, self.point, self.weight) = (0.0, DVec3::ZERO, DVec3::ZERO, 0.0);
        h
    }

    /// Move on by `h` seconds.
    pub fn advance(&mut self, h: f64) {
        if !self.movable() && self.drift == DVec3::ZERO && self.turn == DVec3::ZERO {
            return;
        }
        // what it leans on takes the pushes into it
        if !self.blocks.is_empty() && self.weight > 0.0 && self.movable() {
            for _ in 0..2 {
                for k in 0..self.blocks.len() {
                    let (p, n) = self.blocks[k];
                    let vn = self.vel(p).dot(n);
                    // (only against motion the pushes made: what its solver does with its own contacts is its own)
                    let mine = (self.dv + self.dw.cross(p - self.com)).dot(n);
                    let vn = vn.max(mine);
                    if vn < 0.0 {
                        let k = self.kinv(p, n);
                        if k > 0.0 {
                            self.kick(p, n * (-vn / k));
                        }
                    }
                }
            }
        }
        let step = (self.drift + self.dv) * h;
        let turn = (self.turn + self.dw) * h;
        self.dx += self.dv * h;
        self.dturn += self.dw * h;
        if turn.length_squared() > 1e-18 {
            let r = DMat3::from_quat(DQuat::from_scaled_axis(turn));
            for s in self.solids.iter_mut() {
                s.center = self.com + r * (s.center - self.com) + step;
                s.axes = r * s.axes;
            }
            for (p, _) in self.blocks.iter_mut() {
                *p += step;
            }
            self.com += step;
        } else if step != DVec3::ZERO {
            for s in self.solids.iter_mut() {
                s.center += step;
            }
            for (p, _) in self.blocks.iter_mut() {
                *p += step;
            }
            self.com += step;
        }
        self.bounds();
    }

    /// The way out of shape `si` for a point `r` thick at `x`: (normal, depth), None if it is not in it. `h`: the
    /// step; `face` remembers the side of a box the point came in through, so that a fast point (or one deep in a
    /// thin board) goes back out there and not through.
    #[inline]
    pub fn overlap(&self, si: usize, x: DVec3, r: f64, vrel: DVec3, h: f64, face: &mut i8) -> Option<(DVec3, f64)> {
        let s = &self.solids[si];
        let d = x - s.center;
        let reach = s.reach + r;
        if d.length_squared() > reach * reach {
            *face = 0;
            return None;
        }
        if let Kind::Box = s.kind {
            let l = DVec3::new(d.dot(s.axes.x_axis), d.dot(s.axes.y_axis), d.dot(s.axes.z_axis));
            let q = l.abs() - s.half;
            if q.x >= r || q.y >= r || q.z >= r {
                *face = 0;
                return None;
            }
            if q.max_element() <= 0.0 {
                if *face == 0 {
                    // where was it a step ago?
                    let b = l - s.axes.transpose() * vrel * h;
                    let qb = b.abs() - s.half;
                    let pick = if qb.max_element() > 0.0 { qb } else { q };
                    let k = if pick.x >= pick.y && pick.x >= pick.z { 0 } else if pick.y >= pick.z { 1 } else { 2 };
                    let side = if pick == qb && b[k] != 0.0 { b[k] } else { l[k] };
                    *face = (k as i8 + 1) * if side < 0.0 { -1 } else { 1 };
                }
                let k = face.unsigned_abs() as usize - 1;
                let sg = face.signum() as f64;
                // (left it sideways: near another face now, that one is the way out)
                let depth = s.half[k] - l[k] * sg;
                let shallow = -q.max_element();
                if depth > shallow + 0.15 {
                    *face = 0;
                    let (sd, n) = s.dist(x);
                    return Some((n, r - sd));
                }
                return Some((s.axes.col(k) * sg, depth + r));
            }
            *face = 0;
        }
        let (sd, n) = s.dist(x);
        (sd < r).then_some((n, r - sd))
    }

    /// Resolve one point against shape `si`. `mu`: the friction of the pair at a sliding speed.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn contact<S: Side>(&mut self, side: &mut S, pt: &S::Pt, si: usize, x: DVec3, r: f64, h: f64, mu: impl Fn(f64) -> f64, face: &mut i8) -> Option<Touch> {
        // (a cheap look before anything is worked out: most points are outside)
        let s = &self.solids[si];
        let reach = s.reach + r;
        if (x - s.center).length_squared() > reach * reach {
            *face = 0;
            return None;
        }
        let vq = self.vel(x);
        let vrel = side.vel(pt, x) - vq;
        let (mut n, mut depth) = self.overlap(si, x, r, vrel, h, face)?;
        if let Some(a) = side.axis() {
            let q = n - a * n.dot(a);
            let l = q.length();
            if l < 0.2 {
                return None;
            }
            n = q / l;
            depth *= l;
        }
        let vn = vrel.dot(n);
        let (rate, most) = side.way_out(pt, h);
        let out = ((depth - SLOP).max(0.0) * rate).min(most);
        let vt = vrel - n * vn;
        let slip = vt.length();
        if vn >= out {
            return Some(Touch { jn: 0.0, slip });
        }
        let k = side.kinv(pt, x, n) + self.kinv(x, n);
        if k <= 0.0 {
            return None;
        }
        // (a cone or a box under a car is squashed: it cannot carry the car, nor be pressed through the road)
        let light = self.im * LIGHT > 1.0 && n.y > 0.4;
        let jn = ((out - vn) / k).min(if light { SQUASH * h / self.im } else { f64::INFINITY });
        let (bulk, im) = side.bulk(x, n);
        side.apply(pt, x, n * jn);
        self.kick(x, n * -jn);
        let mut j = n * jn;
        // friction, against the sliding that is left (what turns about a hinge may not slide any more)
        if slip > 1e-9 {
            let vrel = side.vel(pt, x) - self.vel(x);
            let vt = vrel - n * vrel.dot(n);
            let s = vt.length();
            if s > 1e-9 {
                let t = vt / s;
                let kt = side.kinv(pt, x, t) + self.kinv(x, t);
                let f = -t * (s / kt.max(1e-12)).min(mu(slip) * jn);
                side.apply(pt, x, f);
                self.kick(x, -f);
                j += f;
            }
        }
        // what the hitter's own momentum put in: its push on us times how fast it is closing (swinging back it takes
        // some out again, so a car that comes to rest against a post has given it what it had, not more)
        // (the mean of before and after this push)
        let closing = (vq - bulk).dot(n) - 0.5 * jn * (im + self.kinv(x, n));
        self.energy += jn * closing;
        self.impulse -= j;
        self.weight += jn;
        self.point += (x - self.point) * (jn / self.weight.max(1e-12));
        Some(Touch { jn, slip })
    }
}

/// A free or hinged rigid thing as the side with the points (a falling tree against bodies and walls).
pub struct Rod<'a>(pub &'a mut Proxy);

impl Side for Rod<'_> {
    type Pt = ();
    fn vel(&self, _: &(), x: DVec3) -> DVec3 {
        self.0.vel(x)
    }
    fn kinv(&self, _: &(), x: DVec3, d: DVec3) -> f64 {
        self.0.kinv(x, d)
    }
    fn apply(&mut self, _: &(), x: DVec3, j: DVec3) {
        self.0.kick(x, j);
    }
    fn bulk(&self, x: DVec3, n: DVec3) -> (DVec3, f64) {
        if self.0.im > 0.0 { (self.0.v + self.0.dv, self.0.im) } else { (self.0.vel(x), self.0.kinv(x, n)) }
    }
    fn axis(&self) -> Option<DVec3> {
        self.0.solids.first().map(|s| s.axes.y_axis)
    }
}

/// An entity was hit with `energy_j` joules at `point`, pushed with `impulse` (N s, site frame), by `cause` (one of
/// `destruction::CAUSES`). Returns true if it broke: it is then gone from the live list.
///
/// (The one place this module's users report hits on entities: the breakables hang on here.)
pub fn hit_entity_hook(e: &mut crate::engine::Engine, id: u32, energy_j: f64, point: DVec3, impulse: DVec3, cause: &str) -> bool {
    // a car standing on planks or leaning on a wall presses on it every frame: that is a load, not a blow, and
    // only blows add up
    if energy_j < 0.1 * crate::breakables::whole_energy(e, id) {
        return false;
    }
    crate::breakables::hit_entity(e, id, energy_j, point, impulse, cause)
}

/// Joules an entity takes before it gives way to a car or a tree *within* a frame (infinite: it stands until
/// `hit_entity_hook` says it broke). With a finite value a car goes through a fence and loses only that much.
pub fn yield_energy_hook(e: &crate::engine::Engine, x: &crate::scene::Entity, rev: u32) -> f64 {
    crate::breakables::yield_energy(e, x, rev, "vehicle")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Entity;

    struct Ball {
        m: f64,
        v: DVec3,
    }
    impl Side for Ball {
        type Pt = ();
        fn vel(&self, _: &(), _: DVec3) -> DVec3 {
            self.v
        }
        fn kinv(&self, _: &(), _: DVec3, _: DVec3) -> f64 {
            1.0 / self.m
        }
        fn apply(&mut self, _: &(), _: DVec3, j: DVec3) {
            self.v += j / self.m;
        }
        fn bulk(&self, _: DVec3, _: DVec3) -> (DVec3, f64) {
            (self.v, 1.0 / self.m)
        }
    }

    fn crate_at(x: f64, m: f64) -> Proxy {
        let e = Entity { scale: [1.0; 3], ..Default::default() };
        let mut p = Proxy::fixed(What::Body(1), Solid::from_entity(&e, DVec3::new(x, 0.0, 0.0), DMat3::IDENTITY), 0.5);
        p.im = 1.0 / m;
        p.iinv = DMat3::IDENTITY * (6.0 / m);
        p
    }

    #[test]
    fn a_ball_and_a_crate_share_their_momentum() {
        let mut b = Ball { m: 20.0, v: DVec3::new(10.0, 0.0, 0.0) };
        let mut c = crate_at(1.0, 80.0);
        let (mut x, h, mut face) = (DVec3::ZERO, 1.0 / 2000.0, 0);
        for _ in 0..400 {
            c.contact(&mut b, &(), 0, x, 0.0, h, |_| 0.5, &mut face);
            c.advance(h);
            x += b.v * h;
        }
        let p = b.v * b.m + c.dv * 80.0;
        assert!((p - DVec3::new(200.0, 0.0, 0.0)).length() < 1e-9, "momentum {p}");
        assert!((b.v.x - 2.0).abs() < 0.05 && (c.dv.x - 2.0).abs() < 0.05, "they move on together: {} {}", b.v, c.dv);
        // it brought 1000 J: the crate's 160 and what is lost come out of that
        let (j, i, _) = c.take_hit();
        assert!((i.x - 160.0).abs() < 1.0 && j > 750.0 && j < 850.0, "{j} J, {i} N s");
    }

    /// Points fast enough to cross a 5 cm board in two steps still come out where they went in.
    #[test]
    fn fast_points_do_not_pass_through_a_board() {
        let e = Entity { scale: [0.05, 2.0, 2.0], ..Default::default() };
        for v in [5.0, 30.0, 60.0, 90.0] {
            let mut board = Proxy::fixed(What::Entity(1), Solid::from_entity(&e, DVec3::ZERO, DMat3::IDENTITY), 0.5);
            let mut b = Ball { m: 5.0, v: DVec3::new(v, 0.0, 0.0) };
            let (mut x, h, mut face) = (DVec3::new(-0.2, 0.1, 0.2), 1.0 / 2000.0, 0);
            for _ in 0..400 {
                // (something keeps pushing it on)
                b.v.x += 200.0 * h;
                board.contact(&mut b, &(), 0, x, 0.0, h, |_| 0.5, &mut face);
                x += b.v * h;
            }
            assert!(x.x < 0.0, "at {v} m/s it went through: {x}");
        }
    }

    /// A crate standing against a wall passes a push on to it.
    #[test]
    fn a_blocked_crate_does_not_move() {
        let mut c = crate_at(1.0, 80.0);
        c.blocks = vec![(DVec3::new(1.5, 0.5, 0.5), DVec3::NEG_X), (DVec3::new(1.5, -0.5, 0.5), DVec3::NEG_X), (DVec3::new(1.5, 0.5, -0.5), DVec3::NEG_X), (DVec3::new(1.5, -0.5, -0.5), DVec3::NEG_X)];
        let mut b = Ball { m: 1000.0, v: DVec3::new(10.0, 0.0, 0.0) };
        let (mut x, h, mut face) = (DVec3::ZERO, 1.0 / 2000.0, 0);
        for _ in 0..400 {
            c.contact(&mut b, &(), 0, x, 0.0, h, |_| 0.5, &mut face);
            c.advance(h);
            x += b.v * h;
        }
        assert!(c.dx.length() < 0.05 && x.x < 0.7, "crate moved {}, the ball is at {x}", c.dx);
    }
}
