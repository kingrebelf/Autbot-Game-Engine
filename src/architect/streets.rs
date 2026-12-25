//! Street networks grown the way towns lay them out.
//!
//! Main roads come first (old ways in, or the two axes of a survey). Every other street starts at a junction
//! on a street that is already there and follows a direction field: the survey grid, the lie of the nearest
//! main road, the pull of the centre and the contours of the slope, mixed by the kind of place. Streets keep
//! a block's width from their parallel neighbours and end on another street, so blocks close, hold two rows
//! of plots back to back, and only a cul-de-sac or the edge of the land leaves an end open.

use super::geom;
use super::settlement::{obb_from, Feature, Gen, Square};
use glam::Vec2;
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// An end closer than this to another street looks like a gap in the road.
const MISS: f32 = 20.0;
const STEP: f32 = 6.0;
const CELL: f32 = 24.0;

/// What steers the streets of a place.
struct Style {
    /// heading of the survey grid, or of the land as a whole
    theta: f32,
    /// how far the heading wanders from place to place (radians) and over what distance
    wander: f32,
    wander_m: f32,
    /// pull of the main roads, of the centre (streets radiate and ring) and of the contours
    main: f32,
    radial: f32,
    contour: f32,
    /// distance between streets: across a block (two plots and a street) and along it
    across: f32,
    along: f32,
    /// spread of those distances (0 = surveyed)
    jitter: f32,
    /// chance that a street carries on over one it meets instead of ending there
    through: f32,
    /// sharpest curve, metres
    radius: f32,
    /// a street that runs out of room ends there with a turning circle, instead of not being built
    stubs: bool,
}

/// A stretch of a street in the index.
#[derive(Clone, Copy)]
struct Piece {
    a: Vec2,
    b: Vec2,
    road: usize,
}

/// The streets laid out so far, by place.
#[derive(Default)]
struct Net {
    cells: HashMap<(i32, i32), Vec<Piece>>,
}

impl Net {
    fn key(p: Vec2) -> (i32, i32) {
        let c = (p / CELL).floor().as_ivec2();
        (c.x, c.y)
    }
    fn add(&mut self, road: usize, pts: &[Vec2]) {
        for w in pts.windows(2) {
            self.cells.entry(Self::key((w[0] + w[1]) * 0.5)).or_default().push(Piece { a: w[0], b: w[1], road });
        }
    }
    fn near(&self, p: Vec2, r: f32) -> impl Iterator<Item = &Piece> {
        let (lo, hi) = (Self::key(p - Vec2::splat(r + 4.0)), Self::key(p + Vec2::splat(r + 4.0)));
        (lo.0..=hi.0).flat_map(move |x| (lo.1..=hi.1).map(move |z| (x, z))).filter_map(|k| self.cells.get(&k)).flatten()
    }
    /// Distance to the nearest street running roughly along `d`, and how much of the way to it lies ahead.
    fn beside(&self, p: Vec2, d: Vec2, r: f32, skip: usize) -> f32 {
        let mut best = f32::MAX;
        for s in self.near(p, r) {
            if s.road == skip || (s.b - s.a).normalize_or_zero().dot(d).abs() < 0.72 {
                continue;
            }
            // the street straight behind is the one this would carry on across the junction
            let (a, b) = (s.a - p, s.b - p);
            if a.dot(d).max(b.dot(d)) < 1.0 && a.perp_dot(d).abs().max(b.perp_dot(d).abs()) < 9.0 {
                continue;
            }
            let (dist, _) = geom::dist_point_seg(p, s.a, s.b);
            if dist < r {
                best = best.min(dist);
            }
        }
        best
    }
    /// First street met going from `a` to `b`: where, which one and its direction.
    fn hit(&self, a: Vec2, b: Vec2, skip: usize) -> Option<(Vec2, usize, Vec2)> {
        let mut best: Option<(f32, Vec2, usize, Vec2)> = None;
        for s in self.near(a, a.distance(b)) {
            if s.road == skip {
                continue;
            }
            if let Some((x, t, _)) = geom::seg_intersect(a, b, s.a, s.b) {
                if best.is_none_or(|q| t < q.0) {
                    best = Some((t, x, s.road, (s.b - s.a).normalize_or_zero()));
                }
            }
        }
        best.map(|(_, x, r, d)| (x, r, d))
    }
}

/// Why a street stopped where it did.
#[derive(Clone, Copy, PartialEq)]
enum End {
    Joined,
    Open,
}

struct Trace {
    pts: Vec<Vec2>,
    end: End,
}

/// Whether two streets meet.
fn touch(a: &[Vec2], b: &[Vec2]) -> bool {
    let bounds = |v: &[Vec2]| v.iter().fold((Vec2::MAX, Vec2::MIN), |m, p| (m.0.min(*p), m.1.max(*p)));
    let ((al, ah), (bl, bh)) = (bounds(a), bounds(b));
    if (al - 2.0).cmpgt(bh).any() || (bl - 2.0).cmpgt(ah).any() {
        return false;
    }
    [a[0], a[a.len() - 1]].iter().any(|p| geom::dist_point_poly(*p, b).0 < 2.0)
        || [b[0], b[b.len() - 1]].iter().any(|p| geom::dist_point_poly(*p, a).0 < 2.0)
        || a.windows(2).any(|s| b.windows(2).any(|t| geom::seg_intersect(s[0], s[1], t[0], t[1]).is_some()))
}

fn rot(v: Vec2, a: f32) -> Vec2 {
    Vec2::from_angle(a).rotate(v)
}

impl Gen<'_> {
    /// Radius of the place in a direction: towns are not round, their edge follows chance and the land.
    fn reach(&self, centre: Vec2, radius: f32, p: Vec2) -> f32 {
        let a = (p - centre).normalize_or_zero() * 1.7;
        radius * (0.94 + 0.16 * geom::value_noise(a.x + 9.0, a.y + 9.0, self.plan.seed ^ 0x5eed))
    }

    fn grid_theta(&mut self, centre: Vec2) -> f32 {
        match self.rs.roads.grid_orientation.as_str() {
            "random" => self.rng.f() * FRAC_PI_2,
            // along the slope's contour (rivers run in valleys, so this follows them too)
            "contour" | "river" => match self.fall(centre, 30.0) {
                (_, s) if s < 0.002 => 0.0,
                (d, _) => d.y.atan2(d.x) + FRAC_PI_2,
            },
            _ => 0.0,
        }
    }

    /// Direction of steepest ascent and the slope (rise per metre) over `e` metres.
    fn fall(&self, p: Vec2, e: f32) -> (Vec2, f32) {
        let g = Vec2::new(self.g.height(p.x + e, p.y) - self.g.height(p.x - e, p.y), self.g.height(p.x, p.y + e) - self.g.height(p.x, p.y - e)) / (2.0 * e);
        (g.normalize_or_zero(), g.length())
    }

    fn street_style(&mut self, centre: Vec2, theta: f32) -> Style {
        let r = &self.rs.roads;
        let l = &self.rs.layout;
        let w = r.classes.get(&r.street_class).map(|c| c.total_width()).unwrap_or(8.0);
        let depth = l.depth_m[0] * 0.7 + l.depth_m[1] * 0.3;
        // two rows of plots back to back and the street between blocks
        let two = 2.0 * depth + w + 1.0;
        let _ = centre;
        match r.pattern.as_str() {
            "grid" => {
                let [a, b] = r.grid_spacing_m;
                // a surveyed block, but never so deep that its middle belongs to nobody
                let across = a.min(b).min(2.0 * l.depth_m[1] + w + 4.0).max(34.0);
                Style { theta, wander: 0.0, wander_m: 400.0, main: 0.0, radial: 0.0, contour: 0.0, across, along: a.max(b).max(across), jitter: 0.0, through: 1.0, radius: 60.0, stubs: false }
            }
            "radial" => Style { theta, wander: 0.15, wander_m: 400.0, main: 1.5, radial: 2.5, contour: 0.4, across: two.clamp(45.0, 130.0), along: 120.0, jitter: 0.15, through: 0.6, radius: 45.0, stubs: false },
            "cul_de_sac" => Style { theta, wander: 0.9, wander_m: 420.0, main: 1.0, radial: 0.0, contour: 2.0, across: 260.0, along: 300.0, jitter: 0.25, through: 0.4, radius: 70.0, stubs: false },
            _ => {
                let [b0, b1] = r.branch_spacing_m;
                Style { theta, wander: 0.6, wander_m: 260.0, main: 2.5, radial: 0.5, contour: 1.5, across: two.clamp(30.0, 130.0), along: ((b0 + b1) * 0.8).clamp(50.0, 180.0).max(two.min(130.0) * 1.15), jitter: 0.25, through: 0.35, radius: 28.0, stubs: false }
            }
        }
    }

    /// Heading of the streets at `p`, the one of the four nearest `d`.
    fn heading(&self, st: &Style, centre: Vec2, mains: &[Vec<Vec2>], p: Vec2, d: Vec2) -> Vec2 {
        let mut a = st.theta;
        if st.wander > 0.0 {
            a += st.wander * (2.0 * geom::value_noise(p.x / st.wander_m, p.y / st.wander_m, self.plan.seed ^ 0xf1e1d) - 1.0);
        }
        // headings a quarter turn apart are the same crossroads, so they are summed at four times the angle
        let mut sum = Vec2::from_angle(4.0 * a);
        if st.main > 0.0 {
            for m in mains {
                let (dist, s) = geom::dist_point_poly(p, m);
                if dist < 260.0 {
                    let t = geom::poly_at(m, s).1;
                    sum += Vec2::from_angle(4.0 * t.y.atan2(t.x)) * st.main * (-(dist / 110.0).powi(2)).exp();
                }
            }
        }
        if st.radial > 0.0 {
            let v = p - centre;
            if v.length() > 20.0 {
                sum += Vec2::from_angle(4.0 * v.y.atan2(v.x)) * st.radial;
            }
        }
        if st.contour > 0.0 {
            let (v, s) = self.fall(p, 18.0);
            let k = ((s - 0.05) / 0.10).clamp(0.0, 1.5);
            if k > 0.0 {
                sum += Vec2::from_angle(4.0 * v.y.atan2(v.x)) * st.contour * k;
            }
        }
        let a = sum.y.atan2(sum.x) * 0.25;
        (0..4).map(|k| Vec2::from_angle(a + k as f32 * FRAC_PI_2)).max_by(|x, y| x.dot(d).total_cmp(&y.dot(d))).unwrap()
    }

    /// Whether a street along `d` at `p` runs the length of its blocks (houses face it) or closes their ends.
    fn lengthwise(&self, st: &Style, centre: Vec2, p: Vec2, d: Vec2) -> bool {
        let [sx, sz] = self.rs.roads.grid_spacing_m;
        let mut axis = Vec2::from_angle(st.theta);
        if self.rs.roads.pattern == "grid" {
            // grid_spacing_m is (between streets along z, between streets along x) in the grid's own frame
            if sx <= sz {
                axis = axis.perp();
            }
        } else if st.radial > 1.0 {
            // rings are lined with houses, the radials between them close the blocks
            axis = (p - centre).normalize_or(Vec2::X).perp();
        } else {
            let (v, s) = self.fall(p, 18.0);
            if s > 0.05 {
                axis = v.perp();
            }
        }
        axis.dot(d).abs() > std::f32::consts::FRAC_1_SQRT_2
    }

    fn street_ground(&self, centre: Vec2, radius: f32, wall: Option<f32>, p: Vec2) -> bool {
        let d = p.distance(centre);
        if d > self.reach(centre, radius, p) {
            return false;
        }
        if !self.own(p, 6.0) {
            return false;
        }
        // only the main roads pass the wall; a street runs along inside or outside it
        if wall.is_some_and(|w| (d - w).abs() < 14.0 + w * 0.06) {
            return false;
        }
        let (h, w) = self.g.height_water(p.x, p.y);
        h > w.max(self.g.water_level()) + 0.5 && self.plan.squares.iter().all(|s| !s.obb.grow(1.0).contains(p))
    }

    /// Follow the field from `from` towards `d0` until another street, the edge or a neighbour stops it.
    #[allow(clippy::too_many_arguments)]
    fn trace(&mut self, st: &Style, net: &Net, mains: &[Vec<Vec2>], centre: Vec2, radius: f32, wall: Option<f32>, from: Vec2, d0: Vec2, skip: usize, gap: f32, max_len: f32, grade: f32, through: f32) -> Trace {
        let mut pts = vec![from];
        let mut d = d0;
        // length of the points up to the last street crossed
        let mut joined = 1usize;
        let mut len = 0.0;
        let mut skip = skip;
        let turn = STEP / st.radius;
        loop {
            let p = *pts.last().unwrap();
            let mid = p + d * STEP * 0.5;
            let h = self.heading(st, centre, mains, mid, d);
            let a = d.angle_to(h).clamp(-turn, turn);
            d = rot(d, a).normalize();
            let q = p + d * STEP;
            // (just past a junction, so that three streets in one point are not met again and again)
            let ahead = if joined == pts.len() { p + d * 0.6 } else { p };
            if let Some((x, road, dir)) = net.hit(ahead, q, skip) {
                let square = dir.perp_dot(d).abs();
                if x.distance(p) > 0.5 {
                    pts.push(x);
                }
                joined = pts.len();
                // meeting a street at a sharp angle, or simply arriving somewhere: a T junction
                if square < 0.6 || !self.rng.chance(through) {
                    return Trace { pts, end: End::Joined };
                }
                skip = road;
                len += p.distance(x);
                continue;
            }
            let back = pts[pts.len().saturating_sub(3)];
            let climb = (self.g.height(q.x, q.y) - self.g.height(back.x, back.y)).abs() / back.distance(q).max(1.0);
            let stop = if !self.street_ground(centre, radius, wall, q) || climb > grade || len > max_len {
                Some(true)
            } else if len > STEP * 1.5 && net.beside(q, d, gap, usize::MAX) < gap {
                Some(false)
            } else {
                None
            };
            if let Some(edge) = stop {
                // carry on to a street just ahead rather than stop short of it
                if let Some((x, _, dir)) = net.hit(p, p + d * gap.min(60.0), skip) {
                    if dir.perp_dot(d).abs() > 0.6 && self.street_ground(centre, radius, wall, (p + x) * 0.5) {
                        pts.push(x);
                        return Trace { pts, end: End::Joined };
                    }
                }
                let tail = geom::poly_len(&pts[joined - 1..]);
                // a stub past the last junction is no street
                if !(edge || st.stubs) || tail < 45.0 {
                    pts.truncate(joined);
                    return Trace { pts, end: End::Joined };
                }
                return Trace { pts, end: End::Open };
            }
            pts.push(q);
            len += STEP;
            if len > 24.0 {
                skip = usize::MAX;
            }
        }
    }

    /// Build a traced street; where the ground will not carry all of it, the longest part between junctions.
    fn lay(&mut self, net: &mut Net, class: &str, pts: &[Vec2], role: &str) -> Option<usize> {
        if geom::poly_len(pts) < 24.0 {
            return None;
        }
        let id = self.plan.roads.iter().map(|r| r.id + 1).max().unwrap_or(0);
        match self.router().build_line(id, class, pts, role) {
            Ok(r) => {
                net.add(id, &r.xz());
                self.plan.roads.push(r);
                Some(id)
            }
            Err(why) => {
                if std::env::var_os("ARCH_DEBUG").is_some() {
                    eprintln!("street of {:.0} m not laid: {why}", geom::poly_len(pts));
                }
                // cut at the junctions nearest the middle and keep what works
                let cuts: Vec<usize> = (1..pts.len() - 1).filter(|&i| net.near(pts[i], 2.0).any(|s| geom::dist_point_seg(pts[i], s.a, s.b).0 < 0.3)).collect();
                let (a, b) = match cuts.iter().min_by_key(|&&i| i.abs_diff(pts.len() / 2)) {
                    Some(&m) => (pts[..=m].to_vec(), pts[m..].to_vec()),
                    // no street on it yet: one bad stretch must not cost a whole axis of the place
                    None if geom::poly_len(pts) > 260.0 => {
                        let half = geom::poly_len(pts) * 0.5;
                        let (m, _) = geom::poly_at(pts, half);
                        let mut at = 0.0;
                        let k = 1 + pts.windows(2).take_while(|w| { at += w[0].distance(w[1]); at < half }).count();
                        ([&pts[..k], &[m]].concat(), [&[m], &pts[k..]].concat())
                    }
                    None => return None,
                };
                let first = self.lay(net, class, &a, role);
                self.lay(net, class, &b, role).or(first)
            }
        }
    }

    /// The whole network for every pattern that has streets.
    pub(super) fn street_network(&mut self, centre: Vec2, radius: f32) {
        let pat = self.rs.roads.pattern.clone();
        let art = self.rs.roads.arterial_class.clone();
        let street = self.rs.roads.street_class.clone();
        let lane = if self.rs.roads.lane_class.is_empty() { street.clone() } else { self.rs.roads.lane_class.clone() };
        let theta = self.grid_theta(centre);
        let st = self.street_style(centre, theta);
        let f = &self.rs.fortification;
        let wall = (f.kind != "none" && self.plan.population >= f.min_population).then_some(radius * f.radius_fraction);
        let mut net = Net::default();

        // 1. the main roads
        if pat == "grid" {
            self.axes(&mut net, &st, centre, radius, wall, &art);
        } else {
            self.old_ways(&mut net, centre, radius, &art, &street, pat == "linear");
        }
        let mains: Vec<Vec<Vec2>> = self.plan.roads.iter().filter(|r| r.class == art).map(|r| r.xz()).collect();

        // 2. everything that branches off them, nearest the oldest street first
        let grade = |c: &str, me: &Self| me.rs.roads.classes.get(c).map(|k| k.max_grade_pct.min(12.0)).unwrap_or(10.0) / 100.0 * 1.1;
        let strip = 2.2 * self.rs.layout.depth_m[1] + 30.0;
        let mut queue: std::collections::VecDeque<(usize, u32)> = self.plan.roads.iter().map(|r| (r.id, 0)).collect();
        let grid = pat == "grid";
        let mut made = 0;
        // first at the spacing streets are laid out with, then wherever a block is still wide enough to hold one more
        for fill in [false, true] {
            if fill {
                if grid || pat == "linear" {
                    break;
                }
                queue = self.plan.roads.iter().map(|r| (r.id, 1)).collect();
            }
            while let Some((id, gen_no)) = queue.pop_front() {
                if made > 4000 {
                    break;
                }
                let Some(r) = self.plan.roads.iter().find(|r| r.id == id) else { continue };
                let pts = r.xz();
                let len = geom::poly_len(&pts);
                // stations on this street where a side street may leave, measured from where it matters:
                // the crossing at the centre for a survey, the start of the street otherwise
                let mut stations: Vec<f32> = vec![];
                let (p0, t0) = geom::poly_at(&pts, len * 0.5);
                let base = if self.lengthwise(&st, centre, p0, t0) { st.along } else { st.across };
                if grid {
                    let u = t0;
                    let o = (pts[0] - centre).dot(u);
                    let mut k = (o / base).ceil();
                    while k * base - o < len {
                        stations.push(k * base - o);
                        k += 1.0;
                    }
                } else if fill {
                    stations = (1..(len / 10.0) as usize).map(|k| k as f32 * 10.0).collect();
                } else {
                    let mut s = base * if gen_no == 0 { 0.55 } else { 1.0 };
                    while s < len - 18.0 {
                        stations.push(s);
                        s += base * (1.0 + st.jitter * (2.0 * self.rng.f() - 1.0));
                    }
                }
                for s in stations {
                    let (p, t) = geom::poly_at(&pts, s);
                    if p.distance(centre) > radius * 1.05 {
                        continue;
                    }
                    if pat == "linear" && gen_no > 0 && self.rng.chance(0.5) {
                        continue;
                    }
                    for side in [1.0f32, -1.0] {
                        let n = t.perp() * side;
                        // staggered junctions: old streets on the two sides of a road seldom meet
                        let (p, n) = if !grid && !fill && self.rng.chance(1.0 - st.through) {
                            let (q, u) = geom::poly_at(&pts, (s + self.rng.range([-0.3, 0.3]) * base).clamp(12.0, (len - 12.0).max(12.0)));
                            (q, u.perp() * side)
                        } else {
                            (p, n)
                        };
                        let long = self.lengthwise(&st, centre, p, n);
                        let gap = if long { st.across } else { st.along } * if grid { 0.8 } else if fill { 0.75 } else { 0.62 };
                        let probe = p + n * STEP * 2.0;
                        if net.beside(probe, n, gap, usize::MAX) < gap || !self.street_ground(centre, radius, wall, probe) {
                            continue;
                        }
                        // back lanes where the first streets have been laid out, in places that have them
                        let class = if !grid && gen_no >= 1 && lane != street && pat != "cul_de_sac" && self.rng.chance(0.45) { &lane } else { &street };
                        let max_len = if pat == "linear" { strip } else { f32::MAX };
                        let through = if pat == "linear" { 0.0 } else { st.through };
                        let tr = self.trace(&st, &net, &mains, centre, radius, wall, p, n, id, gap, max_len, grade(class, self), through);
                        let l = geom::poly_len(&tr.pts);
                        let least = (st.across * 0.55).clamp(28.0, 70.0);
                        if l < least || (tr.end == End::Open && l < 60.0) {
                            continue;
                        }
                        let role = if grid { "grid" } else if pat == "cul_de_sac" { "collector" } else { "branch" };
                        if let Some(new) = self.lay(&mut net, class, &tr.pts, role) {
                            made += 1;
                            if gen_no < 12 {
                                queue.push_back((new, gen_no + 1));
                            }
                        }
                    }
                }
            }
        }
        if pat == "cul_de_sac" {
            self.closes(&mut net, &st, &mains, centre, radius, wall, &street, grade(&street, self));
        }
        self.one_network(centre);
        self.near_misses();
        self.dead_ends(&net, &art);
    }

    /// The two axes of a survey, and a main street every quarter mile or so in a big one. Country roads carry
    /// the axes on beyond the edge.
    fn axes(&mut self, net: &mut Net, st: &Style, centre: Vec2, radius: f32, wall: Option<f32>, art: &str) {
        let u = Vec2::from_angle(st.theta);
        let exits = self.rs.roads.exits;
        let n_exits = self.rng.int(exits[0] as i64, exits[1].max(exits[0]) as i64) as usize;
        let exit_class = if self.rs.roads.classes.contains_key(&self.rs.roads.exit_class) { self.rs.roads.exit_class.clone() } else { art.to_string() };
        let mut ends: Vec<(Vec2, Vec2)> = vec![];
        for (axis, across) in [(u, u.perp()), (u.perp(), u)] {
            let spacing = if self.lengthwise(st, centre, centre, axis) { st.across } else { st.along };
            let every = (420.0 / spacing).round().max(2.0) * spacing;
            let k = (radius * 0.9 / every).floor() as i32;
            for i in -k..=k {
                let c = centre + across * (i as f32 * every);
                for (a, b) in self.dry_runs(centre, radius, wall.filter(|_| i != 0), c, axis) {
                    if a.distance(b) < 60.0 {
                        continue;
                    }
                    self.lay(net, art, &[a, b], "main_street");
                    if i == 0 {
                        for e in [a, b] {
                            if e.distance(centre) > radius * 0.75 {
                                ends.push((e, (e - centre).normalize()));
                            }
                        }
                    }
                }
            }
        }
        if exits[1] == 0 {
            return; // (a district of a city: the arterials carry its streets on)
        }
        let classes = [exit_class.clone(), self.rs.roads.street_class.clone(), self.rs.roads.lane_class.clone()];
        for (i, (e, d)) in ends.into_iter().enumerate() {
            // over the hill if it can, round it or on a lesser road if it cannot
            let tries = classes.iter().filter(|c| self.rs.roads.classes.contains_key(*c)).flat_map(|c| [0.0f32, 0.5, -0.5, 0.9, -0.9].map(|a| (c.clone(), rot(d, a))));
            for (class, d) in tries.collect::<Vec<_>>() {
                let to = e + d * radius * if i < n_exits.max(2) { 0.75 } else { 0.4 };
                if self.g.height(to.x, to.y) <= self.g.water_level() + 0.5 {
                    continue;
                }
                let Some(id) = self.route_road(&class, e, to, "exit", false) else { continue };
                // it leaves: one that turns back into the town is no way out
                let away = |p: &Vec2| p.distance(e) < 20.0 || (*p - centre).length() > e.distance(centre) - 5.0;
                if self.plan.roads.iter().find(|r| r.id == id).is_some_and(|r| r.xz().iter().all(away)) {
                    break;
                }
                self.plan.roads.retain(|r| r.id != id);
            }
        }
    }

    /// The stretches of a straight line through `c` that lie on the place's own dry, passable ground.
    fn dry_runs(&self, centre: Vec2, radius: f32, wall: Option<f32>, c: Vec2, axis: Vec2) -> Vec<(Vec2, Vec2)> {
        let n = (radius * 1.2 / STEP).ceil() as i32;
        let mut out = vec![];
        let mut run: Option<(Vec2, Vec2)> = None;
        for k in -n..=n {
            let p = c + axis * (k as f32 * STEP);
            if self.street_ground(centre, radius, wall, p) {
                run = Some((run.map_or(p, |r| r.0), p));
            } else if let Some(r) = run.take() {
                out.push(r);
            }
        }
        out.extend(run);
        out
    }

    /// Roads that were there before the town: each comes in over the land to the square, or right through.
    fn old_ways(&mut self, net: &mut Net, centre: Vec2, radius: f32, art: &str, street: &str, linear: bool) {
        let first = self.plan.roads.len();
        // streets round the square, houses facing in on it
        let ring = (!linear).then(|| self.plan.squares.first().map(|s| s.obb)).flatten();
        if let Some(o) = ring {
            let w = self.rs.roads.classes.get(street).map(|c| c.total_width()).unwrap_or(7.0);
            let c = o.grow(w * 0.5 + 1.2).corners();
            for i in 0..4 {
                self.lay(net, street, &[c[i], c[(i + 1) % 4]], "square");
            }
        }
        let mut ways = self.exits(centre, radius);
        if self.rs.roads.exits[1] == 0 {
            // a district: its main streets stop at its edge, the city's arterials do the rest
            let a = self.rng.f() * TAU;
            ways = (0..3).map(|k| Vec2::from_angle(a + k as f32 * TAU / 3.0 + self.rng.range([-0.3, 0.3]))).map(|d| (d, centre + d * radius * 0.96)).collect();
        }
        if ways.is_empty() {
            return;
        }
        if linear && ways.len() == 1 {
            let d = ways[0].0;
            ways.push((-d, centre - d * radius * 1.4));
        }
        if linear {
            // one road through the village, the straightest pair of ways joined into it
            let (d0, e0) = ways[0];
            let j = (1..ways.len()).min_by(|&a, &b| ways[a].0.dot(d0).total_cmp(&ways[b].0.dot(d0))).unwrap();
            let e1 = ways[j].1;
            if self.route_road(art, e0, e1, "main_street", false).is_none() {
                self.route_road(art, centre, e0, "main_street", false);
                self.route_road(art, centre, e1, "main_street", true);
            }
            // the others meet it at the middle of the village
            let mid = self.plan.roads[first..].iter().map(|r| r.xz()).map(|p| {
                let (d, s) = geom::dist_point_poly(centre, &p);
                (d, geom::poly_at(&p, s).0)
            }).min_by(|a, b| a.0.total_cmp(&b.0));
            for (k, &(_, e)) in ways.iter().enumerate().skip(1) {
                if let Some((_, mid)) = mid.filter(|_| k != j) {
                    self.way_in(mid, e, street);
                }
            }
        } else {
            // each way comes in at a corner of the square, the next free one round from where it points
            let mut corners: Vec<Vec2> = ring.map(|o| o.grow(self.rs.roads.classes.get(street).map(|c| c.total_width()).unwrap_or(7.0) * 0.5 + 1.2).corners().to_vec()).unwrap_or_default();
            for &(d, e) in &ways {
                let k = (0..corners.len()).max_by(|&a, &b| (corners[a] - centre).normalize_or_zero().dot(d).total_cmp(&(corners[b] - centre).normalize_or_zero().dot(d)));
                let to = k.map(|k| corners.swap_remove(k)).unwrap_or(centre);
                self.way_in(to, e, art);
            }
        }
        for r in &self.plan.roads[first..] {
            if r.role != "square" {
                net.add(r.id, &r.xz());
            }
        }
    }

    /// Route a road in from `e` to the first street it reaches on the way to the centre.
    fn way_in(&mut self, to: Vec2, e: Vec2, class: &str) {
        let Some(id) = self.route_road(class, e, to, "exit", true) else { return };
        let i = self.plan.roads.iter().position(|r| r.id == id).unwrap();
        let pts = self.plan.roads[i].xz();
        let others: Vec<Vec<Vec2>> = self.plan.roads.iter().filter(|r| r.id != id).map(|r| r.xz()).collect();
        let mut keep = vec![pts[0]];
        'walk: for w in pts.windows(2) {
            let mut best: Option<(f32, Vec2)> = None;
            for o in &others {
                for s in o.windows(2) {
                    if let Some((x, t, _)) = geom::seg_intersect(w[0], w[1], s[0], s[1]) {
                        if best.is_none_or(|b| t < b.0) {
                            best = Some((t, x));
                        }
                    }
                }
            }
            if let Some((_, x)) = best {
                keep.push(x);
                break 'walk;
            }
            keep.push(w[1]);
        }
        if keep.len() == pts.len() {
            return;
        }
        // it met another road: end there, on the line that road really takes
        match (geom::poly_len(&keep) > 30.0).then(|| self.router().build_line(id, class, &keep, "exit")) {
            Some(Ok(r)) => self.plan.roads[i] = r,
            _ => {
                self.plan.roads.remove(i);
            }
        }
    }

    /// Short residential closes off the collectors of a subdivision: each block between collectors is filled
    /// from its sides, a close stopping two plots short of the next street, some running through as loops.
    #[allow(clippy::too_many_arguments)]
    fn closes(&mut self, net: &mut Net, st: &Style, mains: &[Vec<Vec2>], centre: Vec2, radius: f32, wall: Option<f32>, class: &str, grade: f32) {
        let l = self.rs.layout.clone();
        let w = self.rs.roads.classes.get(class).map(|c| c.total_width()).unwrap_or(8.0);
        let depth = (l.depth_m[0] + l.depth_m[1]) * 0.5;
        let across = 2.0 * depth + w + 2.0;
        let st = Style { across, along: across, wander: st.wander * 0.8, stubs: true, ..*st };
        // off the collectors first, then off the closes themselves where a block still has room
        let mut hosts: std::collections::VecDeque<(usize, u32)> = self.plan.roads.iter().filter(|r| r.role != "exit").map(|r| (r.id, 0)).collect();
        while let Some((id, gen_no)) = hosts.pop_front() {
            let Some(r) = self.plan.roads.iter().find(|r| r.id == id) else { continue };
            let pts = r.xz();
            let len = geom::poly_len(&pts);
            for side in [1.0f32, -1.0] {
                let mut s = across * self.rng.range([0.5, 0.8]);
                while s < len - 24.0 {
                    let (p, t) = geom::poly_at(&pts, s);
                    s += 8.0;
                    let n = t.perp() * side;
                    let gap = across * 0.88;
                    if net.beside(p + n * 18.0, n, gap, usize::MAX) < gap || !self.street_ground(centre, radius, wall, p + n * 14.0) {
                        continue;
                    }
                    let loops = self.rng.chance(0.3);
                    let mut tr = self.trace(&st, net, mains, centre, radius, wall, p, n, id, gap, if loops { 400.0 } else { 190.0 }, grade, 0.0);
                    if tr.end == End::Joined && !loops {
                        // stop a plot and a bulb short of the street behind
                        let keep = geom::poly_len(&tr.pts) - depth - 14.0;
                        let mut acc = 0.0;
                        let mut k = 1;
                        while k < tr.pts.len() && acc + tr.pts[k - 1].distance(tr.pts[k]) < keep {
                            acc += tr.pts[k - 1].distance(tr.pts[k]);
                            k += 1;
                        }
                        tr.pts.truncate(k);
                    }
                    if geom::poly_len(&tr.pts) < 50.0 {
                        continue;
                    }
                    if let Some(new) = self.lay(net, class, &tr.pts, "cul_de_sac") {
                        s += across - 8.0;
                        if gen_no < 2 {
                            hosts.push_back((new, gen_no + 1));
                        }
                    }
                }
            }
        }
    }

    /// Streets that broken ground cut off from the centre are no part of the place.
    pub(super) fn one_network(&mut self, centre: Vec2) {
        let lines: Vec<Vec<Vec2>> = self.plan.roads.iter().map(|r| r.xz()).collect();
        let Some(first) = (0..lines.len()).min_by(|a, b| geom::dist_point_poly(centre, &lines[*a]).0.total_cmp(&geom::dist_point_poly(centre, &lines[*b]).0)) else { return };
        let meet = |a: &[Vec2], b: &[Vec2]| {
            let ends = |p: &[Vec2], q: &[Vec2]| [p[0], p[p.len() - 1]].iter().any(|e| geom::dist_point_poly(*e, q).0 < 3.0);
            ends(a, b) || ends(b, a) || a.windows(2).any(|v| b.windows(2).any(|w| geom::seg_intersect(v[0], v[1], w[0], w[1]).is_some()))
        };
        let mut on = vec![false; lines.len()];
        on[first] = true;
        let mut todo = vec![first];
        while let Some(i) = todo.pop() {
            for j in 0..lines.len() {
                // (the streets round a square belong together, whatever stands between them)
                let square = self.plan.roads[i].role == "square" && self.plan.roads[j].role == "square";
                if !on[j] && (square || meet(&lines[i], &lines[j])) {
                    on[j] = true;
                    todo.push(j);
                }
            }
        }
        let mut k = 0;
        self.plan.roads.retain(|_| {
            k += 1;
            on[k - 1]
        });
    }

    /// A street that ends a few metres short of another reads as one that missed, and cars cannot go on. It runs on to
    /// the other where it can turn that way, or stops well short of it.
    fn near_misses(&mut self) {
        for k in 0..self.plan.roads.len() {
            for at_end in [false, true] {
                let r = &self.plan.roads[k];
                if r.role == "square" || r.role == "exit" {
                    continue;
                }
                let (id, class, role) = (r.id, r.class.clone(), r.role.clone());
                let mut pts = r.xz();
                if !at_end {
                    pts.reverse();
                }
                let e = pts[pts.len() - 1];
                let others: Vec<Vec<Vec2>> = self.plan.roads.iter().filter(|o| o.id != id).map(|o| o.xz()).collect();
                let near = |p: Vec2| others.iter().map(|l| (geom::dist_point_poly(p, l), l)).min_by(|a, b| a.0.0.total_cmp(&b.0.0));
                let Some(((d, s), line)) = near(e) else { continue };
                if !(1.0..MISS).contains(&d) {
                    continue;
                }
                // where to: a junction or an end of the other street if there is one, else straight across to it
                let ends = [line[0], line[line.len() - 1]];
                let q = geom::poly_at(line, s).0;
                let meets = others.iter().flat_map(|l| [l[0], l[l.len() - 1]]).filter(|p| geom::dist_point_poly(*p, line).0 < 0.5);
                let q = ends.into_iter().chain(meets).filter(|p| p.distance(q) < 14.0).min_by(|a, b| a.distance(q).total_cmp(&b.distance(q))).unwrap_or(q);
                let at_its_end = ends.iter().any(|p| p.distance(q) < 0.5);
                let along = geom::poly_at(line, geom::dist_point_poly(q, line).1).1;
                // what else stands on this street further back stays on it
                let busy = others.iter().flat_map(|l| [l[0], l[l.len() - 1]]).map(|p| geom::dist_point_poly(p, &pts)).filter(|h| h.0 < 1.0).map(|h| h.1).fold(0.0, f32::max);
                let len = geom::poly_len(&pts);
                let back = |by: f32| -> Vec<Vec2> {
                    let keep = len - by;
                    let mut at = 0.0;
                    let mut v = vec![pts[0]];
                    for w in pts.windows(2) {
                        at += w[0].distance(w[1]);
                        if at >= keep - 0.5 {
                            break;
                        }
                        v.push(w[1]);
                    }
                    v.push(geom::poly_at(&pts, keep).0);
                    v
                };
                let mut made = None;
                // a few metres past its last junction: it ends at the junction
                if busy > 45.0 && len - busy < 14.0 {
                    if len - busy > 0.5 {
                        made = self.router().build_line(id, &class, &back(len - busy), &role).ok();
                    }
                    if let Some(r) = made {
                        self.plan.roads[k] = r;
                    }
                    continue;
                }
                for by in [0.0f32, 6.0, 12.0, 18.0, 26.0] {
                    if by > len - busy - 1.0 || len - by < 20.0 {
                        break;
                    }
                    let mut v = back(by);
                    let n = v.len();
                    let (p, dir) = (v[n - 1], (v[n - 1] - v[n - 2]).normalize_or_zero());
                    let to = (q - p).normalize_or_zero();
                    if to.dot(dir) < 0.6 || !at_its_end && to.perp_dot(along).abs() < 0.5 {
                        continue;
                    }
                    v.push(q);
                    made = self.router().build_line(id, &class, &v, &role).ok();
                    if made.is_some() {
                        break;
                    }
                }
                if made.is_none() {
                    let mut by = 6.0;
                    while by < 40.0 && by < len - busy - 12.0 && len - by > 45.0 {
                        let v = back(by);
                        if near(v[v.len() - 1]).is_some_and(|h| h.0.0 > MISS + 4.0) {
                            made = self.router().build_line(id, &class, &v, &role).ok();
                            break;
                        }
                        by += 4.0;
                    }
                }
                if let Some(r) = made {
                    self.plan.roads[k] = r;
                }
            }
        }
    }

    /// A turning circle at the end of every close that cars use.
    fn dead_ends(&mut self, net: &Net, art: &str) {
        let mut heads = vec![];
        for r in &self.plan.roads {
            let cars = r.lanes > 0 && matches!(r.surface.as_str(), "asphalt" | "concrete" | "composite" | "permeable");
            if !cars || r.class == art || r.role == "exit" || r.length_m < 40.0 {
                continue;
            }
            for i in [0, r.points.len() - 1] {
                let p = Vec2::new(r.points[i][0], r.points[i][2]);
                if !net.near(p, 16.0).any(|s| s.road != r.id && geom::dist_point_seg(p, s.a, s.b).0 < 14.0) {
                    heads.push((r.points[i], r.width_m));
                }
            }
        }
        for (pos, w) in heads {
            let d = (w * 2.0).clamp(18.0, 24.0);
            self.plan.features.push(Feature { kind: "turning_circle".into(), pos, yaw_deg: 0.0, size: [d, 0.1, d] });
        }
    }

    /// Where the central open space goes: in the middle of the old roads, or filling one block of a survey.
    pub(super) fn central_square(&mut self, centre: Vec2, radius: f32) {
        let l = self.rs.layout.clone();
        if l.centre == "none" {
            return;
        }
        let s = self.rng.range(l.centre_size_m).min(radius * 0.6).max(8.0);
        let shape = if l.centre == "market_square" { self.rng.range([0.6, 1.0]) } else { 1.0 };
        let (mut c, mut w, mut d, mut angle) = (centre, s, s * shape, self.rng.f() * PI * 0.25);
        let r = &self.rs.roads;
        let hw = |k: &str| r.classes.get(k).map(|c| c.total_width() * 0.5).unwrap_or(4.0) + 0.8;
        if r.pattern == "grid" {
            let theta = self.grid_theta(centre);
            let st = self.street_style(centre, theta);
            let u = Vec2::from_angle(theta);
            let long = self.lengthwise(&st, centre, centre, u);
            let (a, b) = if long { (st.along, st.across) } else { (st.across, st.along) };
            let (hm, hs) = (hw(&self.rs.roads.arterial_class), hw(&self.rs.roads.street_class));
            // the whole block between the crossing and the next streets, unless that is far more than wanted
            let fit = |block: f32| {
                let full = block - hm - hs;
                if full <= s * 1.6 { full } else { s * 1.2 }
            };
            (w, d) = (fit(a), fit(b));
            c = centre + u * (hm + w * 0.5) + u.perp() * (hm + d * 0.5);
            angle = -theta;
        } else if r.pattern == "linear" {
            // a green beside the road through the village, found once the road is there
            return;
        }
        let _ = &mut angle;
        self.push_square(&l.centre, c, w, d, angle);
    }

    /// The green of a street village: beside the main road at the middle of the village.
    pub(super) fn village_green(&mut self, centre: Vec2) {
        let l = self.rs.layout.clone();
        if l.centre == "none" || !self.plan.squares.is_empty() || self.rs.roads.pattern != "linear" {
            return;
        }
        let Some(r) = self.plan.roads.iter().filter(|r| r.role == "main_street").min_by(|a, b| geom::dist_point_poly(centre, &a.xz()).0.total_cmp(&geom::dist_point_poly(centre, &b.xz()).0)) else { return };
        let pts = r.xz();
        let hw = r.width_m * 0.5;
        let (_, s0) = geom::dist_point_poly(centre, &pts);
        let w = self.rng.range(l.centre_size_m);
        let mut best: Option<(f32, Vec2, f32, f32)> = None;
        for k in -4..=4 {
            let (p, t) = geom::poly_at(&pts, s0 + k as f32 * 14.0);
            for side in [1.0f32, -1.0] {
                let d = w * 0.7;
                let c = p + t.perp() * side * (hw + d * 0.5 + 1.5);
                let o = obb_from(c, w, d, geom::seg_angle(t.perp() * side));
                let (lo, hi, wet) = super::settlement::footprint_ground(self.g, &o);
                if wet || self.plan.roads.iter().any(|r| r.xz().windows(2).any(|q| o.hits_segment(q[0], q[1], r.width_m * 0.5))) {
                    continue;
                }
                let cost = hi - lo + (k as f32).abs() * 0.15;
                if best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, c, o.angle, d));
                }
            }
        }
        if let Some((_, c, a, d)) = best {
            self.push_square(&l.centre, c, w, d, a);
        }
    }

    fn push_square(&mut self, kind: &str, c: Vec2, w: f32, d: f32, angle: f32) {
        let r2 = geom::r2;
        self.plan.squares.push(Square { kind: kind.into(), centre: [r2(c.x), r2(c.y)], size: [r2(w), r2(d)], angle_deg: r2(angle.to_degrees()), obb: obb_from(c, w, d, angle) });
    }

    /// Whether taking this street away would cut others off, or open up a block at the heart of the place.
    fn needed(&self, id: usize) -> bool {
        let r = &self.plan.roads;
        let lines: Vec<Vec<Vec2>> = r.iter().map(|r| r.xz()).collect();
        let parts = |skip: Option<usize>| {
            let mut up: Vec<usize> = (0..r.len()).collect();
            fn root(up: &mut [usize], mut i: usize) -> usize {
                while up[i] != i {
                    up[i] = up[up[i]];
                    i = up[i];
                }
                i
            }
            for i in 0..r.len() {
                for j in i + 1..r.len() {
                    if Some(r[i].id) != skip && Some(r[j].id) != skip && root(&mut up, i) != root(&mut up, j) && touch(&lines[i], &lines[j]) {
                        let (a, b) = (root(&mut up, i), root(&mut up, j));
                        up[a] = b;
                    }
                }
            }
            (0..r.len()).filter(|&i| Some(r[i].id) != skip && up[i] == i).count()
        };
        parts(Some(id)) > parts(None)
    }

    /// Streets nobody ended up living on are given back to the fields: each side street is cut back to the
    /// last junction that its buildings need.
    pub(super) fn trim_streets(&mut self, centre: Vec2) {
        let art = self.rs.roads.arterial_class.clone();
        for _ in 0..6 {
            let mut changed = false;
            let all: Vec<(usize, Vec<Vec2>, f32)> = self.plan.roads.iter().map(|r| (r.id, r.xz(), r.width_m)).collect();
            let doors: Vec<Vec2> = self.plan.buildings.iter().map(|b| b.obb.to_world(Vec2::new(0.0, -b.obb.half.y))).collect();
            // the street each building opens on
            let host: Vec<(usize, f32)> = doors
                .iter()
                .map(|d| {
                    let (id, dist, s) = all.iter().map(|(id, p, w)| {
                        let (x, s) = geom::dist_point_poly(*d, p);
                        (*id, x - w * 0.5, s)
                    }).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((usize::MAX, f32::MAX, 0.0));
                    if dist < 40.0 { (id, s) } else { (usize::MAX, 0.0) }
                })
                .collect();
            for (id, pts, _) in &all {
                let Some(i) = self.plan.roads.iter().position(|r| r.id == *id) else { continue };
                let (class, role) = (self.plan.roads[i].class.clone(), self.plan.roads[i].role.clone());
                if class == art || !matches!(role.as_str(), "grid" | "branch" | "collector" | "cul_de_sac") {
                    continue;
                }
                let len = geom::poly_len(pts);
                let served: Vec<f32> = host.iter().filter(|h| h.0 == *id).map(|h| h.1).collect();
                // where other streets that are still there meet this one
                let mut cross: Vec<f32> = vec![];
                for r in self.plan.roads.iter().filter(|r| r.id != *id) {
                    let o = r.xz();
                    for w in o.windows(2) {
                        for v in pts.windows(2) {
                            if let Some((x, _, _)) = geom::seg_intersect(w[0], w[1], v[0], v[1]) {
                                cross.push(geom::dist_point_poly(x, pts).1);
                            }
                        }
                    }
                    for e in [o[0], o[o.len() - 1]] {
                        let (d, s) = geom::dist_point_poly(e, pts);
                        if d < 2.0 {
                            cross.push(s);
                        }
                    }
                    for (e, s) in [(pts[0], 0.0), (pts[pts.len() - 1], len)] {
                        if geom::dist_point_poly(e, &o).0 < 2.0 {
                            cross.push(s);
                        }
                    }
                }
                cross.sort_by(f32::total_cmp);
                cross.dedup_by(|a, b| (*a - *b).abs() < 3.0);
                if served.is_empty() && !self.needed(*id) {
                    self.plan.roads.remove(i);
                    changed = true;
                    continue;
                }
                // nothing beyond the last house or junction is cut unless it leads nowhere
                let served: Vec<f32> = served.into_iter().chain(cross.iter().copied()).collect();
                if served.is_empty() {
                    continue;
                }
                let lo = served.iter().copied().fold(f32::MAX, f32::min) - 12.0;
                let hi = served.iter().copied().fold(0.0, f32::max) + 12.0;
                let a = cross.iter().copied().filter(|c| *c <= lo).fold(f32::MIN, f32::max);
                let b = cross.iter().copied().filter(|c| *c >= hi).fold(f32::MAX, f32::min);
                // no junction beyond the last house: the street runs on just past it, as a dead end
                let a = if a == f32::MIN { if cross.is_empty() { 0.0 } else { (lo - 6.0).max(0.0) } } else { a };
                let b = if b == f32::MAX { if cross.is_empty() { len } else { (hi + 6.0).min(len) } } else { b };
                if a > 9.0 || b < len - 9.0 {
                    let mut cut = vec![geom::poly_at(pts, a).0];
                    let mut s = 0.0;
                    for w in pts.windows(2) {
                        s += w[0].distance(w[1]);
                        if s > a + 0.5 && s < b - 0.5 {
                            cut.push(w[1]);
                        }
                    }
                    cut.push(geom::poly_at(pts, b).0);
                    if let Ok(r) = self.router().build_line(*id, &class, &cut, &role) {
                        self.plan.roads[i] = r;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        self.plan.features.retain(|f| f.kind != "turning_circle");
        let mut net = Net::default();
        for r in &self.plan.roads {
            net.add(r.id, &r.xz());
        }
        self.dead_ends(&net, &art);
    }
}
