//! Outdoor pathfinding over the terrain: A* on a lattice whose costs are travel times
//! (see `profile.rs`), sampled lazily from the procedural ground, roads, buildings and
//! obstacles. Long trips search twice: a coarse pass over the whole region finds the
//! corridor, then a fine pass runs only inside that corridor (a two-level hierarchy in
//! the spirit of HPA*). The result is string-pulled so paths run straight where the
//! ground allows instead of zig-zagging along the lattice.

use super::ground::Ground;
use super::profile::Profile;
use super::world::{NavWorld, P2};
use rayon::prelude::*;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default)]
pub struct Cell {
    pub h: f32,
    pub water: f32,
    pub forest: f32,
    /// road speed limit if on a road (0 = off road)
    pub road: f32,
    pub bridge: bool,
    pub vehicles: bool,
    pub blocked: bool,
}

pub struct Sampler<'a> {
    pub ground: &'a dyn Ground,
    pub world: &'a NavWorld,
    pub profile: &'a Profile,
    pub sea: Option<f32>,
    cache: HashMap<(i32, i32, u32), Cell>,
    pub samples: usize,
}

impl<'a> Sampler<'a> {
    pub fn new(ground: &'a dyn Ground, world: &'a NavWorld, profile: &'a Profile) -> Self {
        Sampler { ground, world, profile, sea: ground.sea_level(), cache: HashMap::new(), samples: 0 }
    }

    fn compute(&self, x: f32, z: f32) -> Cell {
        let dir = self.ground.site().dir(x as f64, z as f64);
        let h = self.ground.height_dir(dir);
        let water = self.sea.map(|s| (s - h).max(0.0)).unwrap_or(0.0);
        let p = [x, z];
        let mut c = Cell { h, water, ..Default::default() };
        if let Some(e) = self.world.roads.on_road(p) {
            let ed = &self.world.roads.edges[e];
            c.road = ed.kind.speed;
            c.bridge = ed.bridge;
            c.vehicles = ed.kind.vehicles;
        }
        c.blocked = self.world.blocked(p, self.profile.radius);
        if self.profile.forest_factor != 1.0 && water <= 0.0 && c.road == 0.0 {
            c.forest = self.ground.forest_dir(dir, h);
        }
        c
    }

    /// The cell at lattice point (i, j) of spacing `cell`.
    pub fn cell(&mut self, i: i32, j: i32, cell: f32) -> Cell {
        let key = (i, j, cell.to_bits());
        if let Some(c) = self.cache.get(&key) {
            return *c;
        }
        let c = self.compute(i as f32 * cell, j as f32 * cell);
        self.samples += 1;
        self.cache.insert(key, c);
        c
    }

    /// Sample many lattice points on worker threads: those of the pool this runs on, or the frame's own.
    pub fn prefetch(&mut self, pts: &[(i32, i32)], cell: f32) {
        let todo: Vec<(i32, i32)> = pts.iter().copied().filter(|&(i, j)| !self.cache.contains_key(&(i, j, cell.to_bits()))).collect();
        let me: &Sampler = self;
        let work = || todo.par_iter().map(|&(i, j)| ((i, j), me.compute(i as f32 * cell, j as f32 * cell))).collect();
        let got: Vec<((i32, i32), Cell)> = if rayon::current_thread_index().is_some() { work() } else { crate::engine::frame_pool().install(work) };
        self.samples += got.len();
        for ((i, j), c) in got {
            self.cache.insert((i, j, cell.to_bits()), c);
        }
    }

    /// An arbitrary point (for line-of-sight checks), cached on a 0.5 m lattice.
    pub fn at(&mut self, p: P2) -> Cell {
        let q = 0.5;
        self.cell((p[0] / q).round() as i32, (p[1] / q).round() as i32, q)
    }

    /// Seconds to go from a to b (straight, short step), or None if impassable.
    pub fn step_time(&self, a: &Cell, b: &Cell, d: f32) -> Option<f32> {
        let pr = self.profile;
        if a.blocked || b.blocked {
            return None;
        }
        if pr.water_only {
            return (a.water >= pr.min_water && b.water >= pr.min_water).then(|| d / pr.speed.max(0.01));
        }
        let on_road = a.road > 0.0 && b.road > 0.0;
        if pr.roads_only && on_road && !(a.vehicles && b.vehicles) {
            return None;
        }
        let bridged = on_road && (a.bridge || b.bridge);
        let depth = if bridged { 0.0 } else { a.water.max(b.water) };
        if depth > pr.wade_depth {
            return pr.swim.then(|| d / pr.swim_speed.max(0.01));
        }
        let dh = if bridged { 0.0 } else { b.h - a.h };
        let mut t = pr.ground_time(d, dh, on_road)?;
        if on_road && pr.road_speed <= 0.0 {
            // walkers keep their own pace on roads but the ground is even
            t = t.min(d / pr.speed.max(0.01));
        }
        if on_road && pr.road_speed > 0.0 {
            // never faster than the speed limit
            t = t.max(d / a.road.min(b.road).max(0.1));
        }
        if depth > 0.0 {
            t *= 1.0 + 2.0 * depth / pr.wade_depth.max(0.05);
        }
        if !on_road {
            t *= if pr.roads_only { 12.0 } else { pr.offroad_factor };
            t *= 1.0 + (pr.forest_factor - 1.0) * (a.forest + b.forest) * 0.5;
        }
        Some(t)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Open {
    f: f32,
    g: f32,
    i: i32,
    j: i32,
}
impl Eq for Open {}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.total_cmp(&self.f).then_with(|| self.g.total_cmp(&o.g))
    }
}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

pub struct Search {
    pub cell: f32,
    /// [i0, j0, i1, j1] lattice bounds (inclusive)
    pub bounds: [i32; 4],
    /// allowed coarse cells (index at spacing `corridor_cell`), None = everywhere
    pub corridor: Option<(HashSet<(i32, i32)>, f32)>,
    pub max_expand: usize,
}

pub struct LatticePath {
    pub points: Vec<(i32, i32)>,
    pub time: f32,
    pub expanded: usize,
}

const NB: [(i32, i32); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];

/// Nearest passable lattice point to p (searching outwards a few rings).
fn snap(s: &mut Sampler, p: P2, cell: f32) -> Option<(i32, i32)> {
    let (ci, cj) = ((p[0] / cell).round() as i32, (p[1] / cell).round() as i32);
    for r in 0..6i32 {
        let mut best: Option<((i32, i32), f32)> = None;
        for di in -r..=r {
            for dj in -r..=r {
                if di.abs().max(dj.abs()) != r {
                    continue;
                }
                let (i, j) = (ci + di, cj + dj);
                let c = s.cell(i, j, cell);
                let ok = if s.profile.water_only { c.water >= s.profile.min_water } else { !c.blocked && (c.water <= s.profile.wade_depth || s.profile.swim || (c.road > 0.0 && c.bridge)) };
                if ok {
                    let d = ((i as f32 * cell - p[0]).powi(2) + (j as f32 * cell - p[1]).powi(2)).sqrt();
                    if best.is_none_or(|b| d < b.1) {
                        best = Some(((i, j), d));
                    }
                }
            }
        }
        if let Some(b) = best {
            return Some(b.0);
        }
    }
    None
}

pub fn astar(s: &mut Sampler, from: P2, to: P2, q: &Search) -> Result<LatticePath, String> {
    let cell = q.cell;
    let a = snap(s, from, cell).ok_or("the start is not reachable ground for this profile (water, wall or obstacle)")?;
    let b = snap(s, to, cell).ok_or("the destination is not reachable ground for this profile (water, wall or obstacle)")?;
    let vmax = s.profile.max_speed();
    let hfn = |i: i32, j: i32| (((i - b.0) as f32).powi(2) + ((j - b.1) as f32).powi(2)).sqrt() * cell / vmax;
    let mut open = BinaryHeap::new();
    let mut came: HashMap<(i32, i32), ((i32, i32), f32)> = HashMap::new();
    came.insert(a, (a, 0.0));
    open.push(Open { f: hfn(a.0, a.1), g: 0.0, i: a.0, j: a.1 });
    let mut expanded = 0;
    let allowed = |i: i32, j: i32| -> bool {
        if i < q.bounds[0] || j < q.bounds[1] || i > q.bounds[2] || j > q.bounds[3] {
            return false;
        }
        match &q.corridor {
            Some((set, cc)) => set.contains(&(((i as f32 * cell) / cc).floor() as i32, ((j as f32 * cell) / cc).floor() as i32)),
            None => true,
        }
    };
    while let Some(Open { g, i, j, .. }) = open.pop() {
        if (i, j) == b {
            let mut pts = vec![b];
            let mut cur = b;
            while cur != a {
                cur = came[&cur].0;
                pts.push(cur);
            }
            pts.reverse();
            return Ok(LatticePath { points: pts, time: g, expanded });
        }
        if g > came.get(&(i, j)).map(|c| c.1).unwrap_or(f32::MAX) + 1e-4 {
            continue;
        }
        expanded += 1;
        if expanded > q.max_expand {
            return Err(format!("no path found within the search budget ({} nodes); the destination may be cut off (water, cliffs or walls) for this profile", q.max_expand));
        }
        let ca = s.cell(i, j, cell);
        for (di, dj) in NB {
            let (ni, nj) = (i + di, j + dj);
            if !allowed(ni, nj) {
                continue;
            }
            let cb = s.cell(ni, nj, cell);
            let d = if di != 0 && dj != 0 { cell * std::f32::consts::SQRT_2 } else { cell };
            let Some(t) = s.step_time(&ca, &cb, d) else { continue };
            let ng = g + t;
            if ng < came.get(&(ni, nj)).map(|c| c.1).unwrap_or(f32::MAX) {
                came.insert((ni, nj), ((i, j), ng));
                open.push(Open { f: ng + hfn(ni, nj), g: ng, i: ni, j: nj });
            }
        }
    }
    Err("no path: the destination is cut off for this profile (water, cliffs, walls or roads that do not connect)".into())
}

/// Travel time along a straight line, sampled every `step` metres; None if anything blocks it.
pub fn line_time(s: &mut Sampler, a: P2, b: P2, step: f32) -> Option<f32> {
    let d = super::world::dist(a, b);
    let n = (d / step).ceil().max(1.0) as usize;
    let mut t = 0.0;
    let mut prev = s.at(a);
    for k in 1..=n {
        let f = k as f32 / n as f32;
        let c = s.at([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]);
        t += s.step_time(&prev, &c, d / n as f32)?;
        prev = c;
    }
    Some(t)
}

/// String pulling: skip lattice corners while the straight line is no slower.
pub fn smooth(s: &mut Sampler, pts: &[P2], step: f32) -> Vec<P2> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    // time along the lattice path between consecutive points
    let seg: Vec<f32> = pts.windows(2).map(|w| line_time(s, w[0], w[1], step).unwrap_or(f32::MAX / 4.0)).collect();
    let mut out = vec![pts[0]];
    let mut i = 0;
    while i < pts.len() - 1 {
        let mut best = i + 1;
        let mut along = 0.0;
        let lim = (i + 48).min(pts.len() - 1);
        for j in (i + 1)..=lim {
            along += seg[j - 1];
            if j == i + 1 {
                continue;
            }
            match line_time(s, pts[i], pts[j], step) {
                Some(t) if t <= along * 1.02 + 0.05 => best = j,
                _ => {}
            }
        }
        out.push(pts[best]);
        i = best;
    }
    out
}

pub struct GroundRoute {
    pub points: Vec<P2>,
    pub time: f32,
    pub expanded: usize,
    pub samples: usize,
    pub levels: u32,
}

/// The longest route planned over open ground: the search box grows with the square of it.
pub const MAX_ROUTE_M: f32 = 100_000.0;

/// Outdoor route from `from` to `to`. Short trips search a fine lattice directly; long
/// ones find a corridor on a coarse lattice first.
pub fn route(s: &mut Sampler, from: P2, to: P2, fine: Option<f32>) -> Result<GroundRoute, String> {
    if !from.iter().chain(&to).all(|x| x.is_finite()) {
        return Err("a route needs finite coordinates".into());
    }
    let d = super::world::dist(from, to);
    if d > MAX_ROUTE_M {
        return Err(format!("{:.0} km is too far for one route (limit {:.0} km)", d / 1000.0, MAX_ROUTE_M / 1000.0));
    }
    let fine = fine.unwrap_or(if d < 400.0 { 2.0 } else if d < 3000.0 { 4.0 } else { 8.0 }).max(0.5);
    let pad = (d * 0.5).max(60.0);
    let bounds_for = |cell: f32, pad: f32| -> [i32; 4] {
        [((from[0].min(to[0]) - pad) / cell).floor() as i32, ((from[1].min(to[1]) - pad) / cell).floor() as i32, ((from[0].max(to[0]) + pad) / cell).ceil() as i32, ((from[1].max(to[1]) + pad) / cell).ceil() as i32]
    };
    let mut expanded = 0;
    let mut levels = 1;
    let corridor = if d / fine > 150.0 {
        // coarse pass
        let cc = (d / 100.0).clamp(fine * 4.0, 400.0);
        let cb = bounds_for(cc, pad);
        if (cb[2] - cb[0] + 1) as i64 * ((cb[3] - cb[1] + 1) as i64) < 400_000 {
            let pts: Vec<(i32, i32)> = (cb[0]..=cb[2]).flat_map(|i| (cb[1]..=cb[3]).map(move |j| (i, j))).collect();
            s.prefetch(&pts, cc);
        }
        let coarse = astar(s, from, to, &Search { cell: cc, bounds: cb, corridor: None, max_expand: 300_000 });
        match coarse {
            Ok(c) => {
                expanded += c.expanded;
                levels = 2;
                let mut set = HashSet::new();
                // the corridor: coarse cells around the coarse path (1 cell either side),
                // indexed so lattice point (i,j)*cc lies at the centre of a corridor cell
                for &(i, j) in &c.points {
                    for di in -2..=1 {
                        for dj in -2..=1 {
                            set.insert((i + di, j + dj));
                        }
                    }
                }
                Some((set, cc))
            }
            // the coarse lattice can miss narrow passes (bridges, gaps): fall back to a full fine search
            Err(_) => None,
        }
    } else {
        None
    };
    let fb = bounds_for(fine, pad.min(2000.0));
    if let Some((set, cc)) = &corridor {
        let mut pts = vec![];
        let per = (cc / fine).ceil() as i32;
        for &(ci, cj) in set {
            let (i0, j0) = ((ci as f32 * cc / fine).floor() as i32, (cj as f32 * cc / fine).floor() as i32);
            for i in i0..i0 + per {
                for j in j0..j0 + per {
                    pts.push((i, j));
                }
            }
        }
        if pts.len() < 2_000_000 {
            s.prefetch(&pts, fine);
        }
    }
    let mut lat = astar(s, from, to, &Search { cell: fine, bounds: fb, corridor: corridor.clone(), max_expand: 1_500_000 });
    if lat.is_err() && corridor.is_some() {
        lat = astar(s, from, to, &Search { cell: fine, bounds: fb, corridor: None, max_expand: 1_500_000 });
    }
    // the way round may lie outside the first search box: widen it
    let mut pad2 = pad;
    for _ in 0..2 {
        if lat.is_ok() {
            break;
        }
        pad2 *= 4.0;
        let cell = if d + pad2 * 2.0 > fine * 1500.0 { (fine * 2.0).min(16.0) } else { fine };
        lat = astar(s, from, to, &Search { cell, bounds: bounds_for(cell, pad2), corridor: None, max_expand: 1_500_000 }).map(|mut l| {
            // express the points on the fine lattice's spacing
            if cell != fine {
                let k = cell / fine;
                l.points = l.points.iter().map(|&(i, j)| ((i as f32 * k).round() as i32, (j as f32 * k).round() as i32)).collect();
            }
            l
        });
    }
    let lat = lat?;
    expanded += lat.expanded;
    let mut pts: Vec<P2> = lat.points.iter().map(|&(i, j)| [i as f32 * fine, j as f32 * fine]).collect();
    // exact ends
    if let Some(first) = pts.first_mut() {
        if line_time(s, from, *first, 0.5).is_some() {
            pts.insert(0, from);
        }
    }
    if let Some(last) = pts.last() {
        if super::world::dist(*last, to) > 0.05 && line_time(s, *last, to, 0.5).is_some() {
            pts.push(to);
        }
    }
    pts.dedup_by(|a, b| super::world::dist(*a, *b) < 0.05);
    let pts = smooth(s, &pts, (fine * 0.5).min(2.0));
    let time = pts.windows(2).map(|w| line_time(s, w[0], w[1], (fine * 0.5).min(2.0)).unwrap_or(0.0)).sum();
    Ok(GroundRoute { points: pts, time, expanded, samples: s.samples, levels })
}

#[cfg(test)]
mod tests {
    use super::super::ground::TestGround;
    use super::super::world::{dist, NavWorld, RoadSpec};
    use super::*;

    fn len(p: &[P2]) -> f32 {
        p.windows(2).map(|w| dist(w[0], w[1])).sum()
    }

    #[test]
    fn walkers_go_around_the_lake_and_through_the_pass() {
        let g = TestGround::new();
        let w = NavWorld::default();
        let p = Profile::default();
        let mut s = Sampler::new(&g, &w, &p);
        // straight across the lake centre (300, 0) is water
        let r = route(&mut s, [100.0, 0.0], [500.0, 0.0], None).unwrap();
        let mut s2 = Sampler::new(&g, &w, &p);
        for q in &r.points {
            assert!(s2.at(*q).water <= p.wade_depth + 0.01, "waypoint {q:?} is in the lake");
        }
        assert!(len(&r.points) > 420.0, "had to walk around: {}", len(&r.points));
        // the ridge at x=-200 has a pass at |z| < 20
        let r = route(&mut s, [-300.0, 150.0], [-100.0, 150.0], None).unwrap();
        assert!(r.points.iter().any(|q| (q[0] + 200.0).abs() < 15.0 && q[1].abs() < 25.0), "went through the pass: {:?}", r.points);
    }

    #[test]
    fn impossible_routes_are_refused_at_once() {
        let g = TestGround::new();
        let w = NavWorld::default();
        let p = Profile::default();
        let mut s = Sampler::new(&g, &w, &p);
        let t = std::time::Instant::now();
        assert!(route(&mut s, [0.0, 0.0], [1.0e7, 0.0], None).is_err());
        assert!(route(&mut s, [f32::NAN, 0.0], [10.0, 0.0], None).is_err());
        assert!(route(&mut s, [0.0, 0.0], [f32::INFINITY, 0.0], None).is_err());
        assert!(t.elapsed().as_millis() < 100);
    }

    #[test]
    fn swimmers_and_boats_cross_water() {
        let g = TestGround::new();
        let w = NavWorld::default();
        // a strong swimmer: as fast in the water as on land
        let p = Profile { swim_speed: 1.6, ..Profile::preset("swimmer").unwrap() };
        let mut s = Sampler::new(&g, &w, &p);
        let r = route(&mut s, [212.0, 0.0], [388.0, 0.0], None).unwrap();
        let mut probe = Sampler::new(&g, &w, &p);
        assert!(r.points.windows(2).any(|q| probe.at([(q[0][0] + q[1][0]) * 0.5, (q[0][1] + q[1][1]) * 0.5]).water > 1.0), "swam part of the way: {:?}", r.points);
        let b = Profile::preset("boat").unwrap();
        let mut s = Sampler::new(&g, &w, &b);
        assert!(route(&mut s, [250.0, 0.0], [350.0, 30.0], None).is_ok());
        assert!(route(&mut s, [250.0, 0.0], [600.0, 0.0], None).is_err(), "boats stay on water");
    }

    #[test]
    fn roads_attract_walkers_and_carry_cars() {
        let g = TestGround::new();
        let mut w = NavWorld::default();
        w.roads.add(&[RoadSpec { points: vec![[-50.0, 200.0], [600.0, 200.0]], kind: Some("road".into()), width: None, speed: None, oneway: false, bridge: false, name: String::new() }]).unwrap();
        w.reindex();
        let car = Profile::preset("car").unwrap();
        let mut s = Sampler::new(&g, &w, &car);
        let r = route(&mut s, [0.0, 200.0], [550.0, 200.0], None).unwrap();
        assert!(r.points.iter().all(|q| (q[1] - 200.0).abs() < 4.5), "car stayed on the road");
        assert!(r.time < 60.0, "{}", r.time);
    }

    #[test]
    fn long_trips_use_the_corridor() {
        let g = TestGround::new();
        let w = NavWorld::default();
        let p = Profile { forest_factor: 1.0, ..Profile::default() };
        let mut s = Sampler::new(&g, &w, &p);
        let r = route(&mut s, [-1500.0, -1500.0], [1500.0, 1400.0], None).unwrap();
        assert_eq!(r.levels, 2);
        assert!(len(&r.points) < 4300.0 * 1.2);
    }
}
