//! The pavement: where people on foot go in a town. A graph of sidewalks, corners and crossings (from the
//! lane-level road network, or worked out from the architect's roads when there is none), the building walls they
//! must stay out of, and the carriageway they only cross.
//!
//! Routes here are for crowds: an A* over a few hundred to a few thousand edges (tens of microseconds), joined to
//! the front doors at both ends by lines that go round buildings. Everything is flat (x east, z south, metres).

use super::world::P2;
use crate::roadnet::{geom, CrossingId, CrossingKind, RoadNetwork};
use glam::Vec2;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

fn v(p: P2) -> Vec2 {
    Vec2::new(p[0], p[1])
}

fn a(p: Vec2) -> P2 {
    [p.x, p.y]
}

/// To the right of a direction (x east, z south).
pub fn right(d: Vec2) -> Vec2 {
    Vec2::new(-d.y, d.x)
}

// ------------------------------------------------------------------ paths

/// A crossing on the way: from `s0` to `s1` metres along the path.
#[derive(Clone, Debug, PartialEq)]
pub struct Cross {
    pub s0: f32,
    pub s1: f32,
    /// the crossing in the road network, when it is a marked one
    pub id: Option<CrossingId>,
}

/// A walk: a polyline with distances along it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub pts: Vec<P2>,
    pub s: Vec<f32>,
    pub crossings: Vec<Cross>,
}

impl Path {
    pub fn new(mut pts: Vec<P2>) -> Path {
        pts.dedup_by(|x, y| v(*x).distance(v(*y)) < 0.02);
        let mut s = Vec::with_capacity(pts.len());
        let mut acc = 0.0;
        for (i, p) in pts.iter().enumerate() {
            if i > 0 {
                acc += v(*p).distance(v(pts[i - 1]));
            }
            s.push(acc);
        }
        Path { pts, s, crossings: vec![] }
    }

    pub fn len(&self) -> f32 {
        self.s.last().copied().unwrap_or(0.0)
    }

    fn seg(&self, s: f32) -> usize {
        // the segment holding distance s
        self.s.partition_point(|x| *x <= s).clamp(1, self.pts.len().max(2) - 1) - 1
    }

    /// Point and unit heading `s` metres along.
    pub fn at(&self, s: f32) -> (P2, P2) {
        if self.pts.len() < 2 {
            return (self.pts.first().copied().unwrap_or([0.0; 2]), [0.0, -1.0]);
        }
        let i = self.seg(s);
        let (p, q) = (v(self.pts[i]), v(self.pts[i + 1]));
        let l = (self.s[i + 1] - self.s[i]).max(1e-6);
        let t = ((s - self.s[i]) / l).clamp(0.0, 1.0);
        (a(p.lerp(q, t)), a((q - p) / l))
    }

    /// Distance along the path of the point nearest to `p`, looking between `s - back` and `s + ahead`.
    pub fn project_near(&self, p: P2, s: f32, back: f32, ahead: f32) -> f32 {
        if self.pts.len() < 2 {
            return 0.0;
        }
        let (lo, hi) = ((s - back).max(0.0), (s + ahead).min(self.len()));
        let p = v(p);
        let mut best = (f32::MAX, s);
        let mut i = self.seg(lo);
        while i + 1 < self.pts.len() && self.s[i] <= hi {
            let (q, r) = (v(self.pts[i]), v(self.pts[i + 1]));
            let l = (self.s[i + 1] - self.s[i]).max(1e-6);
            let t = ((p - q).dot(r - q) / (l * l)).clamp(0.0, 1.0);
            let at = (self.s[i] + t * l).clamp(lo, hi);
            let c = q.lerp(r, (at - self.s[i]) / l);
            let d = c.distance_squared(p);
            if d < best.0 {
                best = (d, at);
            }
            i += 1;
        }
        best.1
    }
}

// ------------------------------------------------------------------ walls

/// An upright box on the ground: a building, a fountain, a bus shelter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solid {
    pub c: Vec2,
    pub half: Vec2,
    /// local x and z axes in the world (the same as the architect's `Obb`)
    ax: Vec2,
    az: Vec2,
}

impl Solid {
    pub fn new(c: P2, size: P2, angle: f32) -> Solid {
        let (s, k) = angle.sin_cos();
        Solid { c: v(c), half: v(size) * 0.5, ax: Vec2::new(k, -s), az: Vec2::new(s, k) }
    }
    fn local(&self, p: Vec2) -> Vec2 {
        let d = p - self.c;
        Vec2::new(d.dot(self.ax), d.dot(self.az))
    }
    pub fn world(&self, l: Vec2) -> Vec2 {
        self.c + self.ax * l.x + self.az * l.y
    }
    pub fn contains(&self, p: P2, margin: f32) -> bool {
        let l = self.local(v(p));
        l.x.abs() < self.half.x + margin && l.y.abs() < self.half.y + margin
    }
    /// Where the segment enters the box grown by `m` (0..1 along it), if it does.
    fn hit(&self, p: Vec2, q: Vec2, m: f32) -> Option<f32> {
        let (l0, l1) = (self.local(p), self.local(q));
        let d = l1 - l0;
        let h = self.half + Vec2::splat(m);
        let (mut t0, mut t1) = (0.0f32, 1.0f32);
        for (o, dd, hh) in [(l0.x, d.x, h.x), (l0.y, d.y, h.y)] {
            if dd.abs() < 1e-6 {
                if o.abs() >= hh {
                    return None;
                }
            } else {
                let (x, y) = ((-hh - o) / dd, (hh - o) / dd);
                t0 = t0.max(x.min(y));
                t1 = t1.min(x.max(y));
            }
        }
        (t1 - t0 > 1e-4).then_some(t0)
    }
    fn corners(&self, m: f32) -> [Vec2; 4] {
        let h = self.half + Vec2::splat(m);
        [self.world(Vec2::new(-h.x, -h.y)), self.world(Vec2::new(h.x, -h.y)), self.world(Vec2::new(h.x, h.y)), self.world(Vec2::new(-h.x, h.y))]
    }
}

/// A step, landing or porch floor: a box people walk on but do not stand about on.
#[derive(Clone, Debug)]
pub struct Step {
    pub at: Solid,
    /// height of its top (site frame)
    pub top: f32,
}

// ------------------------------------------------------------------ the graph

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Sidewalk,
    Corner,
    /// marked (a zebra or lights)
    Crossing,
    /// over the road where nothing is marked
    Unmarked,
    /// the edge of a road without sidewalks
    Verge,
    Path,
}

#[derive(Clone, Debug)]
pub struct Edge {
    pub a: u32,
    pub b: u32,
    pub pts: Vec<P2>,
    pub len: f32,
    pub kind: Kind,
    pub crossing: Option<CrossingId>,
    /// what walking it costs, in metres of pavement
    pub cost: f32,
}

type Grid = HashMap<(i32, i32), Vec<(u32, u32)>>;
const CELL: f32 = 24.0;

fn cell(p: Vec2) -> (i32, i32) {
    ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32)
}

fn put(g: &mut Grid, lo: Vec2, hi: Vec2, what: (u32, u32)) {
    let (k0, k1) = (cell(lo), cell(hi));
    for x in k0.0..=k1.0 {
        for z in k0.1..=k1.1 {
            g.entry((x, z)).or_default().push(what);
        }
    }
}

/// The walking world of a town.
#[derive(Clone, Default)]
pub struct WalkNet {
    pub nodes: Vec<P2>,
    pub edges: Vec<Edge>,
    adj: Vec<Vec<u32>>,
    segs: Grid,
    pub solids: Vec<Solid>,
    sgrid: Grid,
    /// what people walk up and down on in front of doors
    steps: Vec<Step>,
    step_grid: Grid,
    /// carriageway pieces: ends and half width
    roads: Vec<(Vec2, Vec2, f32)>,
    rgrid: Grid,
    /// streets from before the motor car, without pavements: pieces of their middle line and half the width. People walk
    /// all over them
    shared: Vec<(Vec2, Vec2, f32)>,
    shared_grid: Grid,
    /// lamp posts, hydrants, signals: where they stand and how wide their foot is. Nobody stands in them
    posts: Vec<(Vec2, f32)>,
    post_grid: Grid,
}

#[derive(PartialEq)]
struct Q(f32, u32);
impl Eq for Q {}
impl Ord for Q {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0)
    }
}
impl PartialOrd for Q {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// A number mixed from two (for `WalkNet::route`).
fn liking(a: u64, b: u64) -> u64 {
    let x = (a ^ b.wrapping_add(0x9e37_79b9_7f4a_7c15)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let x = (x ^ x >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ x >> 31
}

/// What a metre of a side street's pavement costs beside one of a main street, where the shops, the stops and the other
/// people are: most take the avenue unless the way round is a third longer.
const SIDE_STREET: f32 = 1.35;

/// From about this year on motor cars drive people to the edge of streets without pavements.
const MOTOR_AGE: i32 = crate::roadnet::CARS_FROM;

/// How far people stay from a wall while walking.
const WALL: f32 = 0.35;
/// How far they stay from steps that are not theirs.
const STEP: f32 = 0.25;

impl WalkNet {
    /// The pavements of a road network and the walls round them.
    pub fn build(net: Option<&RoadNetwork>, solids: Vec<Solid>, steps: Vec<Step>) -> WalkNet {
        let mut w = WalkNet { solids, steps, ..Default::default() };
        for i in 0..w.steps.len() {
            let c = w.steps[i].at.corners(1.0);
            let (lo, hi) = c.iter().fold((Vec2::MAX, Vec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
            put(&mut w.step_grid, lo, hi, (i as u32, 0));
        }
        for i in 0..w.solids.len() {
            let c = w.solids[i].corners(1.0);
            let (lo, hi) = c.iter().fold((Vec2::MAX, Vec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
            put(&mut w.sgrid, lo, hi, (i as u32, 0));
        }
        if let Some(n) = net {
            w.add_network(n);
        }
        w.index();
        w
    }

    /// The same with these posts (place, radius of the foot) on its pavements.
    pub fn with_posts(mut self, posts: Vec<(P2, f32)>) -> WalkNet {
        for (p, r) in posts {
            let (p, i) = (v(p), self.posts.len() as u32);
            put(&mut self.post_grid, p - Vec2::ONE, p + Vec2::ONE, (i, 0));
            self.posts.push((p, r.min(0.65)));
        }
        self
    }

    /// Would someone standing here stand in a lamp post or right up against it?
    pub fn at_post(&self, p: P2) -> bool {
        let p = v(p);
        self.post_grid.get(&cell(p)).is_some_and(|l| l.iter().any(|(i, _)| self.posts[*i as usize].0.distance(p) < self.posts[*i as usize].1 + 0.35))
    }

    fn node(&mut self, p: Vec2) -> u32 {
        self.nodes.push(a(p));
        self.nodes.len() as u32 - 1
    }

    fn edge(&mut self, na: u32, nb: u32, pts: Vec<Vec2>, kind: Kind, crossing: Option<CrossingId>) {
        if na == nb {
            return;
        }
        let len: f32 = pts.windows(2).map(|x| x[0].distance(x[1])).sum();
        let cost = match kind {
            Kind::Sidewalk | Kind::Corner | Kind::Path => len,
            Kind::Verge => len * 1.15,
            // waiting for the lights, looking both ways, and a dislike of crossing where nothing is marked
            Kind::Crossing => len + 8.0,
            Kind::Unmarked => len * 2.0 + 22.0,
        };
        self.edges.push(Edge { a: na, b: nb, pts: pts.into_iter().map(a).collect(), len, kind, crossing, cost });
    }

    /// Move points that lie in a wall or on a flight of steps to the nearest free place across the way they go.
    fn out_of_walls(&self, pts: &mut [Vec2]) {
        let blocked = |p: Vec2| self.solid(a(p), WALL + 0.1) || self.steps_at(a(p), 0.2).next().is_some();
        let n = pts.len();
        for i in 0..n {
            if !blocked(pts[i]) {
                continue;
            }
            let d = (pts[(i + 1).min(n - 1)] - pts[i.saturating_sub(1)]).normalize_or(Vec2::X);
            let r = right(d);
            'o: for k in 1..=24 {
                for side in [1.0f32, -1.0] {
                    let q = pts[i] + r * side * k as f32 * 0.35;
                    if !blocked(q) {
                        pts[i] = q;
                        break 'o;
                    }
                }
            }
        }
    }

    fn add_network(&mut self, net: &RoadNetwork) {
        let lh = net.config.left_hand;
        // each road side: its first and last node (left of a->b, right of a->b)
        let mut ends: HashMap<u32, [Option<(u32, u32)>; 2]> = HashMap::new();
        let flat = |p: &[glam::Vec3]| -> Vec<Vec2> { p.iter().map(|q| geom::xz(*q)).collect() };
        for r in net.roads_iter() {
            let hw = r.profile.half_width(lh);
            let walk = r.profile.vehicles && r.profile.sidewalk_w > 0.2;
            let fast = r.profile.vehicles && r.profile.speed > 15.0;
            let busy = r.profile.rank >= 3;
            // people share narrow and old streets with what drives there; everything else is carriageway
            if r.profile.vehicles && (walk || fast) {
                let (kl, kr) = r.profile.kerbs(lh);
                let (half, off) = if walk { ((kr - kl) * 0.5, (kr + kl) * 0.5) } else { (hw, 0.0) };
                for q in geom::offset(&r.centre, off).windows(2) {
                    self.roads.push((geom::xz(q[0]), geom::xz(q[1]), half));
                }
            }
            if r.profile.vehicles && !walk && !fast && r.year.is_some_and(|y| y < MOTOR_AGE) {
                self.shared.extend(r.centre.windows(2).map(|q| (geom::xz(q[0]), geom::xz(q[1]), hw)));
            }
            if r.profile.rank >= 4 {
                continue;
            }
            let mut e: [Option<(u32, u32)>; 2] = [None, None];
            if !r.profile.vehicles {
                let mut pts = flat(&geom::densify(&r.centre, 4.0));
                self.out_of_walls(&mut pts);
                let (na, nb) = (self.node(pts[0]), self.node(*pts.last().unwrap()));
                self.edge(na, nb, pts, Kind::Path, None);
                e = [Some((na, nb)), Some((na, nb))];
            } else {
                let sides: Vec<(usize, Vec<glam::Vec3>, Kind)> = if walk {
                    r.sidewalks.iter().filter(|s| s.points.len() >= 2 && s.side != 0).map(|s| ((s.side > 0) as usize, s.points.clone(), Kind::Sidewalk)).collect()
                } else {
                    let o = if fast { hw + 0.8 } else { (hw - 0.6).max(0.3) };
                    let len = geom::length(&r.centre);
                    let c = geom::slice(&r.centre, r.trim[0].min(len * 0.45), len - r.trim[1].min(len * 0.45));
                    vec![(0, geom::offset(&c, -o), Kind::Verge), (1, geom::offset(&c, o), Kind::Verge)]
                };
                let mut mids: HashMap<usize, Vec<(u32, u32)>> = HashMap::new();
                for (side, pts, kind) in sides {
                    let pts3 = geom::densify(&pts, 4.0);
                    // mid-block crossings cut the sidewalk
                    let len = geom::length(&pts3);
                    let mut cuts: Vec<(f32, Option<usize>)> = r.crossings.iter().enumerate().map(|(k, x)| (geom::project(&pts3, geom::xz(x.points[side])).1, Some(k))).collect();
                    cuts.retain(|c| c.0 > 0.5 && c.0 < len - 0.5);
                    cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
                    cuts.push((len, None));
                    let first = {
                        let mut p = [geom::xz(pts3[0]); 1];
                        self.out_of_walls(&mut p);
                        self.node(p[0])
                    };
                    let (mut from, mut s0) = (first, 0.0);
                    for (s, k) in cuts {
                        let mut part = flat(&geom::slice(&pts3, s0, s));
                        self.out_of_walls(&mut part);
                        part[0] = v(self.nodes[from as usize]);
                        let to = self.node(*part.last().unwrap());
                        let many = self.edges.len();
                        self.edge(from, to, part, kind, None);
                        if kind == Kind::Sidewalk && !busy {
                            for e in &mut self.edges[many..] {
                                e.cost *= SIDE_STREET;
                            }
                        }
                        if let Some(k) = k {
                            mids.entry(k).or_default().push((side as u32, to));
                        }
                        (from, s0) = (to, s);
                    }
                    e[side] = Some((first, from));
                }
                for (k, ends) in mids {
                    if let [(_, p), (_, q)] = ends[..] {
                        let (pp, qq) = (v(self.nodes[p as usize]), v(self.nodes[q as usize]));
                        self.edge(p, q, vec![pp, qq], Kind::Crossing, Some(r.crossings[k].id));
                    }
                }
            }
            ends.insert(r.id.0, e);
        }
        for j in net.junctions_iter() {
            // legs go round in the order of their heading, turning right: a leg's right-hand side is next to the
            // following leg's left-hand side
            let legs: Vec<([Option<u32>; 2], Option<CrossingId>, bool)> = j
                .legs
                .iter()
                .map(|l| {
                    let e = ends.get(&l.road.0).copied().unwrap_or([None, None]);
                    let end = |x: Option<(u32, u32)>| x.map(|(p, q)| if l.at_b { q } else { p });
                    let (le, ri) = if l.at_b { (end(e[1]), end(e[0])) } else { (end(e[0]), end(e[1])) };
                    let marked = l.crossing.and_then(|c| net.crossing(c)).filter(|c| c.kind != CrossingKind::Unmarked).map(|c| c.id);
                    ([le, ri], marked, le == ri && le.is_some())
                })
                .collect();
            let n = legs.len();
            let c = geom::xz(j.pos);
            for i in 0..n {
                let ([le, ri], marked, path) = &legs[i];
                if let (Some(x), Some(y), false) = (le, ri, path) {
                    let pts = vec![v(self.nodes[*x as usize]), v(self.nodes[*y as usize])];
                    if n == 1 {
                        self.edge(*x, *y, pts, Kind::Corner, None);
                        continue;
                    }
                    let kind = if marked.is_some() { Kind::Crossing } else { Kind::Unmarked };
                    // (over a narrow lane without sidewalks nobody thinks twice)
                    let narrow = marked.is_none() && pts[0].distance(pts[1]) < 6.5;
                    self.edge(*x, *y, pts, if narrow { Kind::Corner } else { kind }, *marked);
                }
                // the corner to the next leg people can walk along
                let Some(x) = ri.or(*le) else { continue };
                for step in 1..n {
                    let k = (i + step) % n;
                    let [nl, nr] = legs[k].0;
                    let Some(y) = nl.or(nr) else { continue };
                    let mut pts = vec![v(self.nodes[x as usize]), v(self.nodes[y as usize])];
                    let mid = (pts[0] + pts[1]) * 0.5;
                    if self.first_hit(pts[0], pts[1], WALL).is_some() {
                        // a building stands in the corner: keep to the junction's side of it
                        for t in 1..=8 {
                            let q = mid.lerp(c, t as f32 / 8.0);
                            if self.first_hit(pts[0], q, WALL).is_none() && self.first_hit(q, pts[1], WALL).is_none() {
                                pts.insert(1, q);
                                break;
                            }
                        }
                    }
                    // (legs without a walkway between: a big road to get over)
                    self.edge(x, y, pts, if step == 1 { Kind::Corner } else { Kind::Unmarked }, None);
                    break;
                }
            }
        }
    }

    fn index(&mut self) {
        self.adj = vec![vec![]; self.nodes.len()];
        self.segs.clear();
        for (i, e) in self.edges.iter().enumerate() {
            self.adj[e.a as usize].push(i as u32);
            self.adj[e.b as usize].push(i as u32);
            if matches!(e.kind, Kind::Crossing | Kind::Unmarked) {
                continue; // nobody starts or ends a walk in the middle of the road
            }
            for (k, w) in e.pts.windows(2).enumerate() {
                let (p, q) = (v(w[0]), v(w[1]));
                put(&mut self.segs, p.min(q), p.max(q), (i as u32, k as u32));
            }
        }
        for (i, (p, q, h)) in self.roads.iter().enumerate() {
            put(&mut self.rgrid, p.min(*q) - Vec2::splat(*h), p.max(*q) + Vec2::splat(*h), (i as u32, 0));
        }
        for (i, (p, q, h)) in self.shared.iter().enumerate() {
            put(&mut self.shared_grid, p.min(*q) - Vec2::splat(*h), p.max(*q) + Vec2::splat(*h), (i as u32, 0));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.edges.is_empty() && self.solids.is_empty()
    }

    /// Is this point in a wall (or closer than `margin` to one)? `margin` up to 1 m.
    pub fn solid(&self, p: P2, margin: f32) -> bool {
        self.sgrid.get(&cell(v(p))).is_some_and(|l| l.iter().any(|(i, _)| self.solids[*i as usize].contains(p, margin)))
    }

    fn steps_at(&self, p: P2, margin: f32) -> impl Iterator<Item = &Step> {
        self.step_grid.get(&cell(v(p))).into_iter().flatten().map(|(i, _)| &self.steps[*i as usize]).filter(move |s| s.at.contains(p, margin))
    }

    /// The top of the step someone here has under their feet, if there is one.
    pub fn step_top(&self, p: P2) -> Option<f32> {
        self.steps_at(p, 0.0).map(|s| s.top).reduce(f32::max)
    }

    /// Would someone here have a shoe on a step or over its edge? Steps belong to their door: nobody walks along them or
    /// stands about on them.
    pub fn on_steps(&self, p: P2) -> bool {
        self.steps_at(p, 0.3).next().is_some()
    }

    /// Is this point on the part of a road that vehicles use?
    pub fn carriageway(&self, p: P2) -> bool {
        let q = v(p);
        self.rgrid.get(&cell(q)).is_some_and(|l| {
            l.iter().any(|(i, _)| {
                let (x, y, h) = self.roads[*i as usize];
                geom::dist_seg(q, x, y) < h
            })
        })
    }

    /// How far to the right of their way (at `p`, going along `d`) someone walks in a street that belongs to people on foot:
    /// each on a line of their own (`own`, 0 to 1) from one side of it to the other. None elsewhere.
    pub fn street_line(&self, p: P2, d: P2, own: f32) -> Option<f32> {
        if self.shared.is_empty() {
            return None;
        }
        let (p, d) = (v(p), v(d));
        let (mid, half, _) = self
            .shared_grid
            .get(&cell(p))?
            .iter()
            .map(|(i, _)| {
                let (x, y, h) = self.shared[*i as usize];
                let l = y - x;
                let m = x + l * ((p - x).dot(l) / l.length_squared().max(1e-6)).clamp(0.0, 1.0);
                // (at a corner the street that they walk along counts, not the one that they pass)
                (m, h, m.distance(p) + if l.normalize_or_zero().dot(d).abs() < 0.7 { 100.0 } else { 0.0 })
            })
            .filter(|(m, h, far)| *far < 100.0 && m.distance(p) < *h)
            .min_by(|x, y| x.2.total_cmp(&y.2))?;
        Some((own.clamp(0.0, 1.0) * 2.0 - 1.0) * (half - 0.6).max(0.0) - (p - mid).dot(right(d)))
    }

    /// A place someone can stand about: out of the walls and lamp posts, off the road and not on anyone's steps.
    pub fn standable(&self, p: P2) -> bool {
        !self.solid(p, 0.4) && !self.at_post(p) && !self.carriageway(p) && !self.on_steps(p)
    }

    /// The first wall a straight walk runs into.
    fn first_hit(&self, p: Vec2, q: Vec2, m: f32) -> Option<(f32, usize)> {
        let (k0, k1) = (cell(p.min(q)), cell(p.max(q)));
        let mut best: Option<(f32, usize)> = None;
        let mut test = |l: &Vec<(u32, u32)>| {
            for (i, _) in l {
                if let Some(t) = self.solids[*i as usize].hit(p, q, m)
                    && best.is_none_or(|b| t < b.0)
                {
                    best = Some((t, *i as usize));
                }
            }
        };
        for x in k0.0..=k1.0 {
            for z in k0.1..=k1.1 {
                if let Some(l) = self.sgrid.get(&(x, z)) {
                    test(l);
                }
            }
        }
        best
    }

    /// The first wall or flight of steps in the way of a straight walk. (Steps that the walk starts or ends on are not.)
    fn first_block(&self, p: Vec2, q: Vec2) -> Option<(f32, &Solid)> {
        let (k0, k1) = (cell(p.min(q)), cell(p.max(q)));
        let cells = || (k0.0..=k1.0).flat_map(move |x| (k0.1..=k1.1).map(move |z| (x, z)));
        // (who stands close by a wall may walk away from it, not only round it)
        let near = |s: &Solid| s.contains(a(p), WALL) || s.contains(a(q), WALL);
        let wall = cells()
            .filter_map(|k| self.sgrid.get(&k))
            .flatten()
            .map(|(i, _)| &self.solids[*i as usize])
            .filter_map(|s| Some((s.hit(p, q, if near(s) { 0.0 } else { WALL })?, s)));
        cells()
            .filter_map(|k| self.step_grid.get(&k))
            .flatten()
            .map(|(i, _)| &self.steps[*i as usize].at)
            .filter(|s| !s.contains(a(p), STEP) && !s.contains(a(q), STEP))
            .filter_map(|s| Some((s.hit(p, q, STEP)?, s)))
            .chain(wall)
            .min_by(|x, y| x.0.total_cmp(&y.0))
    }

    /// Nothing solid between two points.
    pub fn clear(&self, p: P2, q: P2) -> bool {
        self.first_hit(v(p), v(q), WALL).is_none()
    }

    /// The walk from `p` to `q` over open ground, round the buildings in between (points after `p`).
    fn link(&self, p: Vec2, q: Vec2, out: &mut Vec<Vec2>) {
        let mut way = vec![p];
        self.link_round(p, q, 0, &mut way);
        // between two corners the search can go to and fro: leave out what comes back to the same place
        let mut i = 0;
        while i < way.len() {
            let k = way.iter().rposition(|w| w.distance_squared(way[i]) < 0.04).unwrap_or(i);
            if i > 0 || k > 0 {
                out.push(way[k]);
            }
            i = k + 1;
        }
    }

    fn link_round(&self, p: Vec2, q: Vec2, depth: u32, out: &mut Vec<Vec2>) {
        let Some((_, s)) = self.first_block(p, q).filter(|_| depth < 6) else {
            out.push(q);
            return;
        };
        let c = s.corners(WALL + 0.25);
        let free = |x: Vec2, y: Vec2| s.hit(x, y, WALL).is_none();
        let mut best: Option<(f32, Vec<Vec2>)> = None;
        let mut offer = |way: Vec<Vec2>| {
            let mut l = 0.0;
            let mut at = p;
            for w in way.iter().chain(std::iter::once(&q)) {
                l += at.distance(*w);
                // a way round that runs into the next building is worth less
                if self.first_block(at, *w).is_some() {
                    l += 15.0;
                }
                at = *w;
            }
            if best.as_ref().is_none_or(|b| l < b.0) {
                best = Some((l, way));
            }
        };
        for k in 0..4 {
            if !free(p, c[k]) && !s.contains(a(p), WALL) {
                continue;
            }
            if free(c[k], q) || s.contains(a(q), WALL) {
                offer(vec![c[k]]);
            }
            for d in [1usize, 3] {
                let m = (k + d) % 4;
                if free(c[m], q) || s.contains(a(q), WALL) {
                    offer(vec![c[k], c[m]]);
                }
                let m2 = (m + d) % 4;
                if free(c[m2], q) {
                    offer(vec![c[k], c[m], c[m2]]);
                }
            }
        }
        let Some((_, way)) = best else {
            out.push(q);
            return;
        };
        let mut at = p;
        for w in way.into_iter().chain(std::iter::once(q)) {
            self.link_round(at, w, depth + 1, out);
            at = w;
        }
    }

    /// The nearest points of the pavement: (edge, distance along it, point), best few first.
    fn nearest(&self, p: P2, reach: f32, n: usize) -> Vec<(u32, f32, Vec2, f32)> {
        let q = v(p);
        let c = cell(q);
        let mut best: HashMap<u32, (f32, Vec2, f32)> = HashMap::new();
        let rings = (reach / CELL).ceil() as i32;
        let look = |best: &mut HashMap<u32, (f32, Vec2, f32)>, e: u32, k: u32| {
            let ed = &self.edges[e as usize];
            let (x, y) = (v(ed.pts[k as usize]), v(ed.pts[k as usize + 1]));
            let l2 = (y - x).length_squared().max(1e-9);
            let t = ((q - x).dot(y - x) / l2).clamp(0.0, 1.0);
            let at = x.lerp(y, t);
            let d = at.distance(q);
            if d < reach && best.get(&e).is_none_or(|b| d < b.2) {
                let s: f32 = ed.pts[..=k as usize].windows(2).map(|w| v(w[0]).distance(v(w[1]))).sum::<f32>() + t * l2.sqrt();
                best.insert(e, (s, at, d));
            }
        };
        for r in 0..=rings {
            for x in -r..=r {
                for z in -r..=r {
                    if x.abs().max(z.abs()) == r
                        && let Some(l) = self.segs.get(&(c.0 + x, c.1 + z))
                    {
                        for (e, k) in l {
                            look(&mut best, *e, *k);
                        }
                    }
                }
            }
            // (one ring further than the first hits, in case the nearest is over a cell border)
            if best.len() >= n && r > 0 {
                break;
            }
        }
        let mut l: Vec<(u32, f32, Vec2, f32)> = best.into_iter().map(|(e, (s, at, d))| (e, s, at, d)).collect();
        l.sort_by(|x, y| x.3.total_cmp(&y.3).then(x.0.cmp(&y.0)));
        l.truncate(12);
        // what is behind a building or across the road is further than it looks
        for x in l.iter_mut() {
            if self.first_hit(q, x.2, WALL).is_some() {
                x.3 = x.3 * 1.5 + 25.0;
            }
            if self.crosses_road(q, x.2) {
                x.3 += 60.0;
            }
        }
        l.sort_by(|x, y| x.3.total_cmp(&y.3).then(x.0.cmp(&y.0)));
        l.truncate(n);
        l
    }

    fn crosses_road(&self, p: Vec2, q: Vec2) -> bool {
        let n = (p.distance(q) / 1.5).ceil().max(1.0) as usize;
        (0..=n).any(|k| self.carriageway(a(p.lerp(q, k as f32 / n as f32))))
    }

    /// The nearest point of the pavement within `reach` metres.
    pub fn on_pavement(&self, p: P2, reach: f32) -> Option<P2> {
        self.nearest(p, reach, 1).first().map(|x| a(x.2))
    }

    /// The nearest point of the pavement within `reach` metres, and which way the pavement runs there.
    pub fn along(&self, p: P2, reach: f32) -> Option<(P2, P2)> {
        let (e, s, at, _) = *self.nearest(p, reach, 1).first()?;
        Some((a(at), Path::new(self.edges[e as usize].pts.clone()).at(s).1))
    }

    /// A walk between two places: along pavements and over crossings, round buildings. None when there is no way
    /// (it never fails for two points in the same town: without a pavement it goes over open ground).
    ///
    /// In a grid of streets many ways are as good as each other, and taking the very shortest sends everybody along the
    /// same side of the same street. So each pair of ends likes some pavements up to a fifth less than others, which
    /// spreads people over both sides and over the streets beside each other; the same two ends give the same walk.
    pub fn route(&self, from: P2, to: P2) -> Path {
        let (f, t) = (v(from), v(to));
        let direct = |me: &Self| {
            let mut pts = vec![f];
            me.link(f, t, &mut pts);
            Path::new(pts.into_iter().map(a).collect())
        };
        let d = f.distance(t);
        if d < 30.0 && !self.crosses_road(f, t) {
            return direct(self);
        }
        let (starts, goals) = (self.nearest(from, 200.0, 4), self.nearest(to, 200.0, 4));
        if starts.is_empty() || goals.is_empty() {
            return direct(self);
        }
        let taste = [from[0], from[1], to[0], to[1]].iter().fold(0u64, |h, x| liking(h, (x * 4.0).round() as i32 as u64));
        // (never below the length, or the search would not find the best way)
        let cost = |e: u32| self.edges[e as usize].cost * (1.0 + 0.2 * (liking(taste, e as u64) >> 40) as f32 / (1u64 << 24) as f32);
        // A* over the nodes; the ends join in through the edges they stand beside
        let n = self.nodes.len();
        let mut g = vec![f32::MAX; n + 1];
        let mut prev: Vec<(u32, u32)> = vec![(u32::MAX, u32::MAX); n + 1]; // (node before, edge)
        let goal = n as u32;
        let mut open = BinaryHeap::new();
        let mut first: HashMap<u32, usize> = HashMap::new(); // node -> which start it was entered from
        let mut last: usize = 0;
        for (k, (e, s, _, dd)) in starts.iter().enumerate() {
            let ed = &self.edges[*e as usize];
            let per = cost(*e) / ed.len.max(0.01);
            for (node, l) in [(ed.a, *s), (ed.b, ed.len - s)] {
                let c = dd * 1.2 + l * per;
                if c < g[node as usize] {
                    g[node as usize] = c;
                    prev[node as usize] = (u32::MAX, *e);
                    first.insert(node, k);
                    open.push(Q(c + v(self.nodes[node as usize]).distance(t), node));
                }
            }
            // start and end beside the same piece of pavement
            for (m, (e2, s2, _, dd2)) in goals.iter().enumerate() {
                if e2 == e {
                    let c = dd * 1.2 + dd2 * 1.2 + (s - s2).abs() * per;
                    if c < g[n] {
                        g[n] = c;
                        prev[n] = (u32::MAX - 1, *e);
                        first.insert(goal, k);
                        last = m;
                        open.push(Q(c, goal));
                    }
                }
            }
        }
        while let Some(Q(c, u)) = open.pop() {
            if u == goal {
                break;
            }
            let gu = g[u as usize];
            if c > gu + v(self.nodes[u as usize]).distance(t) + 1e-2 {
                continue;
            }
            for &ei in &self.adj[u as usize] {
                let ed = &self.edges[ei as usize];
                let o = if ed.a == u { ed.b } else { ed.a };
                let whole = cost(ei);
                let ng = gu + whole;
                if ng < g[o as usize] {
                    g[o as usize] = ng;
                    prev[o as usize] = (u, ei);
                    open.push(Q(ng + v(self.nodes[o as usize]).distance(t), o));
                }
                for (m, (e2, s2, _, dd2)) in goals.iter().enumerate() {
                    if *e2 == ei {
                        let l = if ed.a == u { *s2 } else { ed.len - s2 };
                        let ng = gu + dd2 * 1.2 + l * whole / ed.len.max(0.01);
                        if ng < g[n] {
                            g[n] = ng;
                            prev[n] = (u, ei);
                            last = m;
                            open.push(Q(ng, goal));
                        }
                    }
                }
            }
        }
        if g[n] == f32::MAX || (d < 80.0 && g[n] > d * 6.0 + 60.0) {
            return direct(self);
        }
        // put the pieces together, goal back to start
        let (ge, gs, gp, _) = goals[last];
        let mut pieces: Vec<(Vec<Vec2>, Option<Option<CrossingId>>)> = vec![];
        let part = |e: u32, s0: f32, s1: f32| -> Vec<Vec2> {
            let p = Path::new(self.edges[e as usize].pts.clone());
            let (lo, hi) = (s0.min(s1), s0.max(s1));
            let mut out = vec![v(p.at(lo).0)];
            out.extend(p.pts.iter().zip(&p.s).filter(|(_, s)| **s > lo + 0.01 && **s < hi - 0.01).map(|(q, _)| v(*q)));
            out.push(v(p.at(hi).0));
            if s1 < s0 {
                out.reverse();
            }
            out
        };
        let mut head: Vec<Vec2> = vec![f];
        let (pu, pe) = prev[n];
        if pu == u32::MAX - 1 {
            let (_, s, p0, _) = starts[first[&goal]];
            self.link(f, p0, &mut head);
            pieces.push((part(pe, s, gs), None));
        } else {
            let ed = &self.edges[ge as usize];
            pieces.push((part(ge, if ed.a == pu { 0.0 } else { ed.len }, gs), None));
            let mut u = pu;
            loop {
                let (b, e) = prev[u as usize];
                let ed = &self.edges[e as usize];
                if b == u32::MAX {
                    let (_, s, p0, _) = starts[first[&u]];
                    self.link(f, p0, &mut head);
                    pieces.push((part(e, s, if ed.a == u { 0.0 } else { ed.len }), None));
                    break;
                }
                let fwd = ed.a == b;
                let x = matches!(ed.kind, Kind::Crossing | Kind::Unmarked).then_some(ed.crossing);
                pieces.push((part(e, if fwd { 0.0 } else { ed.len }, if fwd { ed.len } else { 0.0 }), x));
                u = b;
            }
        }
        pieces.reverse();
        let mut pts = head;
        let mut len: f32 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
        let mut crossings = vec![];
        for (p, x) in pieces {
            let s0 = len;
            for q in p {
                len += pts.last().unwrap().distance(q);
                pts.push(q);
            }
            if let Some(id) = x {
                crossings.push(Cross { s0, s1: len, id });
            }
        }
        self.link(gp, t, &mut pts);
        let mut path = Path::new(pts.into_iter().map(a).collect());
        path.crossings = crossings;
        path
    }

    /// The nearest free place to stand to `near`: out of walls, off the road and `gap` metres from everyone in
    /// `taken`. Looks outwards in a spiral up to `reach` metres.
    pub fn open_spot(&self, near: P2, reach: f32, taken: &[P2], gap: f32, turn: f32) -> Option<P2> {
        let ok = |p: P2| self.standable(p) && taken.iter().all(|q| v(*q).distance_squared(v(p)) > gap * gap);
        if ok(near) {
            return Some(near);
        }
        let mut k = 1.0f32;
        loop {
            // (a sunflower: evenly spread points, about half a metre apart)
            let r = 0.5 * k.sqrt();
            if r > reach {
                return None;
            }
            let ang = k * 2.399_963 + turn;
            let p = [near[0] + r * ang.cos(), near[1] + r * ang.sin()];
            if ok(p) {
                return Some(p);
            }
            k += 1.0;
        }
    }

    /// Like [`Self::open_spot`], for the middle of a ring of people `radius` metres from it: every side has to be free.
    pub fn open_ring(&self, near: P2, reach: f32, taken: &[P2], gap: f32, radius: f32) -> Option<P2> {
        let ok = |p: P2| {
            !self.solid(p, 0.4)
                && !self.at_post(p)
                && taken.iter().all(|q| v(*q).distance_squared(v(p)) > gap * gap)
                && (0..8).all(|k| {
                    let t = k as f32 * std::f32::consts::FRAC_PI_4;
                    self.standable([p[0] + radius * t.sin(), p[1] + radius * t.cos()])
                })
        };
        (0..)
            .map(|k| (0.5 * (k as f32).sqrt(), k as f32 * 2.399_963))
            .take_while(|(r, _)| *r <= reach)
            .map(|(r, t)| [near[0] + r * t.cos(), near[1] + r * t.sin()])
            .find(|p| ok(*p))
    }

    /// How much of a disc of radius `r` people can stand in (0..1).
    pub fn openness(&self, c: P2, r: f32) -> f32 {
        self.openness_over(c, r, -1.0).unwrap_or(0.0)
    }

    /// The same, or nothing as soon as it is clear that it will not be more than `least` (streets full of walls and
    /// cars: most places are out after a few looks).
    fn openness_over(&self, c: P2, r: f32, least: f32) -> Option<f32> {
        const RINGS: [(f32, i32); 4] = [(0.0, 1), (0.35, 6), (0.7, 10), (1.0, 14)];
        const ALL: i32 = 31;
        let mut ok = ALL;
        for (ring, m) in RINGS {
            for k in 0..m {
                let t = k as f32 / m as f32 * std::f32::consts::TAU;
                if !self.standable([c[0] + r * ring * t.cos(), c[1] + r * ring * t.sin()]) {
                    ok -= 1;
                    if ok as f32 / ALL as f32 <= least {
                        return None;
                    }
                }
            }
        }
        Some(ok as f32 / ALL as f32)
    }

    /// Open ground for a crowd of radius `r` within `reach` metres of `near`: the first place that is nearly all
    /// free, else the freest.
    pub fn open_area(&self, near: P2, r: f32, reach: f32) -> P2 {
        let mut best = (self.openness(near, r), near);
        let mut k = 1.0f32;
        while best.0 < 0.9 {
            let d = 2.5 * k.sqrt();
            if d > reach {
                break;
            }
            let ang = k * 2.399_963;
            let p = [near[0] + d * ang.cos(), near[1] + d * ang.sin()];
            if self.standable(p) {
                // (a little further away has to be a little better)
                let far = d / reach * 0.15;
                if let Some(o) = self.openness_over(p, r, best.0 + far) {
                    best = (o - far, p);
                }
            }
            k += 1.0;
        }
        best.1
    }

    /// Where someone running from `threat` goes: along the streets, away from it, not all the same way.
    /// `pick` is 0..1.
    pub fn flee_to(&self, from: P2, threat: P2, dist: f32, pick: f32) -> P2 {
        let (f, th) = (v(from), v(threat));
        let mut c: Vec<(f32, u32)> = vec![];
        let r = (dist * 1.5 / CELL).ceil() as i32;
        let k = cell(f);
        let away = (f - th).normalize_or(Vec2::X);
        let mut seen = std::collections::HashSet::new();
        for x in -r..=r {
            for z in -r..=r {
                for (e, _) in self.segs.get(&(k.0 + x, k.1 + z)).into_iter().flatten() {
                    for n in [self.edges[*e as usize].a, self.edges[*e as usize].b] {
                        if !seen.insert(n) {
                            continue;
                        }
                        let p = v(self.nodes[n as usize]);
                        let (d, off) = (p.distance(f), p.distance(th) - f.distance(th));
                        let dir = (p - f).normalize_or(away).dot(away);
                        if d > dist * 0.5 && d < dist * 1.5 && off > d * 0.25 && dir > 0.0 {
                            c.push((off + dir * 10.0, n));
                        }
                    }
                }
            }
        }
        c.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
        c.truncate(8);
        if !c.is_empty() {
            let i = ((pick * c.len() as f32) as usize).min(c.len() - 1);
            return self.nodes[c[i].1 as usize];
        }
        // no streets: over open ground, fanned out
        let ang = (pick - 0.5) * 1.6;
        let (s, co) = ang.sin_cos();
        let dir = Vec2::new(away.x * co - away.y * s, away.x * s + away.y * co);
        let p = a(f + dir * dist);
        self.open_spot(p, 30.0, &[], 0.0, 0.0).unwrap_or(p)
    }

    /// Connected pieces of the graph and the size of the biggest, for checks.
    pub fn components(&self) -> (usize, usize) {
        let mut seen = vec![false; self.nodes.len()];
        let (mut n, mut big) = (0, 0);
        for i in 0..self.nodes.len() {
            if seen[i] {
                continue;
            }
            n += 1;
            let mut size = 0;
            let mut st = vec![i];
            seen[i] = true;
            while let Some(u) = st.pop() {
                size += 1;
                for &e in &self.adj[u] {
                    let ed = &self.edges[e as usize];
                    for o in [ed.a as usize, ed.b as usize] {
                        if !seen[o] {
                            seen[o] = true;
                            st.push(o);
                        }
                    }
                }
            }
            big = big.max(size);
        }
        (n, big)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::roadnet::{Config, RoadInput};

    /// Streets on a grid `n` by `n` blocks of 90 m with sidewalks, and four houses in each block.
    pub fn town(n: usize) -> (WalkNet, Vec<P2>) {
        let mut roads = vec![];
        let l = n as f32 * 90.0;
        for k in 0..=n {
            let c = k as f32 * 90.0;
            let class = if k == n / 2 { "main" } else { "street" };
            roads.push(RoadInput { points: vec![vec![0.0, c], vec![l, c]], class: Some(class.into()), ..Default::default() });
            roads.push(RoadInput { points: vec![vec![c, 0.0], vec![c, l]], class: Some(class.into()), ..Default::default() });
        }
        let (net, _) = RoadNetwork::from_inputs(&roads, Config::default(), &|_, _| 0.0);
        let mut solids = vec![];
        let mut fronts = vec![];
        for i in 0..n {
            for j in 0..n {
                for (dx, dz, face) in [(30.0, 24.0, -1.0f32), (60.0, 24.0, -1.0), (30.0, 66.0, 1.0), (60.0, 66.0, 1.0)] {
                    let c = [i as f32 * 90.0 + dx, j as f32 * 90.0 + dz];
                    solids.push(Solid::new(c, [16.0, 18.0], 0.0));
                    fronts.push([c[0], c[1] + face * (9.0 + 1.5)]);
                }
            }
        }
        (WalkNet::build(Some(&net), solids, vec![]), fronts)
    }

    #[test]
    fn walks_keep_to_the_pavement_and_out_of_the_houses() {
        let (w, fronts) = town(4);
        assert_eq!(w.components().0, 1, "one connected pavement: {:?}", w.components());
        let mut road_m = 0.0;
        let mut marked = 0;
        for i in (0..fronts.len()).step_by(3) {
            for j in (1..fronts.len()).step_by(7) {
                if i == j {
                    continue;
                }
                let p = w.route(fronts[i], fronts[j]);
                assert_eq!(p.pts.first(), Some(&fronts[i]));
                assert!(v(*p.pts.last().unwrap()).distance(v(fronts[j])) < 0.05);
                let straight = v(fronts[i]).distance(v(fronts[j]));
                assert!(p.len() < straight * 1.5 + 90.0, "{} m for {straight} m", p.len());
                let mut s = 0.0;
                while s < p.len() {
                    let q = p.at(s).0;
                    assert!(!w.solid(q, 0.2), "in a wall at {q:?} on {i}->{j}");
                    if w.carriageway(q) {
                        road_m += 0.5;
                        assert!(p.crossings.iter().any(|c| s >= c.s0 - 0.6 && s <= c.s1 + 0.6), "on the road at {q:?} without crossing it");
                    }
                    s += 0.5;
                }
                marked += p.crossings.iter().filter(|c| c.id.is_some()).count();
            }
        }
        assert!(road_m > 0.0 && marked > 0, "some walks cross at crossings");
    }

    #[test]
    fn steps_are_climbed_but_not_stood_about_on() {
        // a house with its door to the -z side, a landing and two steps down from it
        let step = |z: f32, top: f32| Step { at: Solid::new([0.0, z], [2.0, 0.4], 0.0), top };
        let w = WalkNet::build(None, vec![Solid::new([0.0, 0.0], [10.0, 8.0], 0.0)], vec![step(-4.2, 0.45), step(-4.6, 0.3), step(-5.0, 0.15)]);
        assert_eq!(w.step_top([0.0, -4.2]), Some(0.45));
        assert_eq!(w.step_top([0.5, -5.0]), Some(0.15));
        assert_eq!(w.step_top([0.0, -5.4]), None);
        assert!(!w.standable([0.0, -4.8]) && !w.standable([1.2, -4.8]) && w.standable([0.0, -5.7]) && w.standable([1.8, -4.8]));
        let p = w.open_spot([0.0, -4.7], 4.0, &[], 0.0, 0.0).unwrap();
        assert!(w.step_top(p).is_none() && !w.solid(p, 0.4), "{p:?}");
        // the way along the front of the house goes round them
        let mut way = vec![Vec2::new(-4.5, -4.7)];
        w.link(way[0], Vec2::new(4.5, -4.7), &mut way);
        assert!(way.len() <= 6 && way.windows(2).map(|l| l[0].distance(l[1])).sum::<f32>() < 11.0, "{way:?}");
        for l in way.windows(2) {
            assert!((0..=40).all(|k| w.step_top(a(l[0].lerp(l[1], k as f32 / 40.0))).is_none()), "{way:?}");
        }
    }

    #[test]
    fn ways_do_not_go_to_and_fro() {
        // two houses with a gap that is too narrow, and someone close by a wall who only has to walk away from it
        let w = WalkNet::build(None, vec![Solid::new([0.0, 0.0], [8.0, 6.0], 0.0), Solid::new([8.4, 0.5], [8.0, 6.0], 0.1)], vec![]);
        let mut way = vec![];
        w.link(Vec2::new(0.0, -3.1), Vec2::new(0.3, -5.0), &mut way);
        assert_eq!(way.len(), 1, "{way:?}");
        for x in 0..14 {
            let (p, q) = (Vec2::new(x as f32, -5.0), Vec2::new(6.0, 6.0));
            let mut way = vec![p];
            w.link(p, q, &mut way);
            assert_eq!(way.last(), Some(&q));
            for i in 0..way.len() {
                assert!(way[i + 1..].iter().all(|o| o.distance(way[i]) > 0.1), "{way:?}");
            }
        }
    }

    /// Streets without pavements: from before there were cars people walk all over them, later along the edge.
    #[test]
    fn old_streets_belong_to_people_on_foot() {
        let street = |x: f32, year: Option<i32>| crate::roadnet::RoadInput { points: vec![vec![x, 0.0, 0.0], vec![x, 0.0, 200.0]], class: Some("lane".into()), width: Some(8.0), sidewalk_m: Some(0.0), year, ..Default::default() };
        let net = RoadNetwork::from_inputs(&[street(0.0, None), street(1000.0, Some(1400))], Default::default(), &|_, _| 0.0).0;
        let w = WalkNet::build(Some(&net), vec![], vec![]);
        let at: Vec<f32> = (0..=4).map(|k| 1002.0 - w.street_line([1002.0, 100.0], [0.0, 1.0], k as f32 / 4.0).unwrap()).collect();
        assert!(at.iter().all(|x| (x - 1000.0).abs() < 3.6), "{at:?}");
        assert!((at[0] - at[4]).abs() > 5.0 && (at[2] - 1000.0).abs() < 0.1, "{at:?}");
        assert!(w.street_line([2.0, 100.0], [0.0, 1.0], 0.5).is_none());
    }

    #[test]
    fn without_roads_people_still_go_round_buildings() {
        let w = WalkNet::build(None, vec![Solid::new([0.0, 0.0], [20.0, 10.0], 0.3), Solid::new([25.0, 0.0], [20.0, 14.0], -0.2)], vec![]);
        let p = w.route([-20.0, 0.0], [50.0, 1.0]);
        let mut s = 0.0;
        while s < p.len() {
            assert!(!w.solid(p.at(s).0, 0.1), "{:?}", p.at(s).0);
            s += 0.25;
        }
        assert!(p.len() < 100.0, "{}", p.len());
    }

    #[test]
    fn spots_and_flight() {
        let (w, fronts) = town(4);
        // someone asked to stand in the middle of the road stands beside it
        let p = w.open_spot([180.0, 45.0], 20.0, &[], 0.7, 0.0).unwrap();
        assert!(w.standable(p) && !w.standable([180.0, 45.0]));
        // people run away from the threat, not all to the same corner
        let me = fronts[20];
        let th = [me[0] + 8.0, me[1]];
        let mut to = std::collections::HashSet::new();
        for k in 0..10 {
            let q = w.flee_to(me, th, 80.0, k as f32 / 10.0);
            assert!(v(q).distance(v(th)) > 35.0, "{q:?}");
            to.insert((q[0] as i32, q[1] as i32));
        }
        assert!(to.len() >= 3, "{to:?}");
        // room for a crowd
        let c = w.open_area([180.0, 45.0], 6.0, 80.0);
        assert!(w.openness(c, 6.0) > 0.7, "{c:?} {}", w.openness(c, 6.0));
    }

    /// Of the people who walk along a street, a good part is on either side (once nearly all took the same one).
    #[test]
    fn walkers_use_both_sides_of_a_street() {
        let (w, fronts) = town(8);
        // walkers by street and side: which pavement each walk is on halfway along each block
        let mut on: std::collections::BTreeMap<(bool, i32, i32), [u32; 2]> = Default::default();
        for i in 0..1500usize {
            let p = w.route(fronts[(i * 37) % fronts.len()], fronts[(i * 61 + 13) % fronts.len()]);
            for x in p.pts.windows(2) {
                for k in 0..2 {
                    let (a, b, o) = (x[0][k], x[1][k], x[0][1 - k]);
                    let (lo, hi) = (a.min(b), a.max(b));
                    let street = (o / 90.0).round();
                    if (o - street * 90.0).abs() > 12.0 || (x[1][1 - k] - o).abs() > 3.0 {
                        continue;
                    }
                    for block in (lo / 90.0 - 0.5).ceil() as i32..=(hi / 90.0 - 0.5).floor() as i32 {
                        on.entry((k == 0, street as i32, block)).or_default()[(o > street * 90.0) as usize] += 1;
                    }
                }
            }
        }
        let busy: Vec<_> = on.iter().filter(|(k, s)| s[0] + s[1] >= 20 && (1..8).contains(&k.1)).map(|(_, s)| s[0].min(s[1]) as f32 / (s[0] + s[1]) as f32).collect();
        let one_sided = busy.iter().filter(|s| **s < 0.15).count();
        let mean = busy.iter().sum::<f32>() / busy.len() as f32;
        println!("{} busy blocks, {one_sided} one-sided, the emptier side has {mean:.2}", busy.len());
        assert!(busy.len() > 40 && one_sided * 12 < busy.len() && mean > 0.3, "{} busy blocks, {one_sided} one-sided, the emptier side has {mean:.2}", busy.len());
    }

    #[test]
    #[ignore]
    fn route_cost() {
        let (w, fronts) = town(20);
        let t = std::time::Instant::now();
        let mut n = 0;
        for i in 0..1000usize {
            let p = w.route(fronts[(i * 37) % fronts.len()], fronts[(i * 61 + 13) % fronts.len()]);
            n += p.pts.len();
        }
        println!("{} nodes, {} edges: {:.1} us a route ({} points)", w.nodes.len(), w.edges.len(), t.elapsed().as_secs_f64() * 1000.0, n);
    }
}
