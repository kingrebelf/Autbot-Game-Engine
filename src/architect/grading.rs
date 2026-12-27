//! Fit heights in metres along the centreline. Crossing streets share the
//! same constraints, including the run needed to round off each approach.
use super::ends::Finish;
use super::geom;
use super::junctions::{Mouth, separated};
use super::roads::{DECK_CLEARANCE_M, Road};
use super::rules::RoadClass;
use glam::Vec2;
use std::collections::{HashMap, VecDeque};

pub(super) fn stations(pts: &[Vec2]) -> Vec<f32> {
    let mut s = vec![0.0; pts.len()];
    for (i, w) in pts.windows(2).enumerate() {
        s[i + 1] = s[i] + w[0].distance(w[1]);
    }
    s
}

fn radius(speed: f32) -> f32 {
    if speed >= 90.0 {
        36.0
    } else if speed >= 30.0 {
        16.0
    } else {
        10.0
    }
}

// Lower and upper grade cones, plus a hard floor for bridge clearance.
// Store upper bounds negated so all three propagate by the same operation.
#[derive(Clone, Copy)]
struct Bounds([f64; 3]);

impl Bounds {
    fn new(h: f32, water: f32, bridges: bool, margin: f32) -> Self {
        let floor = if bridges && h < water { water + DECK_CLEARANCE_M + margin } else { f32::NEG_INFINITY };
        Self([h as f64, -h as f64, floor as f64])
    }

    fn include(&mut self, other: Self, rise: f64) -> bool {
        let mut changed = false;
        for (a, b) in self.0.iter_mut().zip(other.0) {
            if *a < b - rise {
                *a = b - rise;
                changed = true;
            }
        }
        changed
    }

    fn height(self) -> f64 {
        ((self.0[0] - self.0[1]) * 0.5).max(self.0[2])
    }
}

// Exact moving average of a piecewise linear profile, extended level beyond
// its ends. The derivative is (h(s+r)-h(s-r))/(2r), so grade stays <= g and
// grade change <= g/r per metre. At a peak we lose at most g*r/2 in height.
fn smooth(s: &[f32], bounds: &[Bounds], r: f32) -> Vec<f32> {
    let mut area = vec![0.0; s.len()];
    for i in 1..s.len() {
        area[i] = area[i - 1] + 0.5 * (bounds[i - 1].height() + bounds[i].height()) * (s[i] - s[i - 1]) as f64;
    }
    let integral = |x: f64| {
        let i = s.partition_point(|&v| v as f64 <= x).saturating_sub(1);
        let dx = x - s[i] as f64;
        let h = bounds[i].height();
        let slope = if dx > 0.0 && i + 1 < s.len() { (bounds[i + 1].height() - h) / (s[i + 1] - s[i]) as f64 } else { 0.0 };
        area[i] + dx * (h + 0.5 * dx * slope)
    };
    let r = r as f64;
    s.iter().map(|&x| ((integral(x as f64 + r) - integral(x as f64 - r)) / (2.0 * r)) as f32).collect()
}

pub(super) fn profile(pts: &[Vec2], ground: &[f32], water: &[f32], cls: &RoadClass, bridges: bool) -> Vec<f32> {
    let s = stations(pts);
    let g = cls.max_grade_pct.max(0.0) / 100.0;
    let r = radius(cls.design_speed_kmh);
    let mut bounds: Vec<_> = ground.iter().zip(water).map(|(&h, &w)| Bounds::new(h, w, bridges, g * r * 0.5)).collect();
    for i in 1..s.len() {
        let prev = bounds[i - 1];
        bounds[i].include(prev, (g * (s[i] - s[i - 1])) as f64);
    }
    for i in (1..s.len()).rev() {
        let next = bounds[i];
        bounds[i - 1].include(next, (g * (s[i] - s[i - 1])) as f64);
    }
    smooth(&s, &bounds, r)
}

struct Line {
    offset: usize,
    pts: Vec<Vec2>,
    s: Vec<f32>,
    // Distance to the nearest junction footprint, zero inside.
    distance: Vec<f32>,
    mouths: Vec<Mouth>,
}

impl Line {
    // Only touching centrelines open a kerb. Near misses can still share
    // a grade without removing a sidewalk on the wrong side of a street.
    fn meet(&mut self, s: f32, road: &Road, other: &Line, t: f32, arm: &Road) {
        let tangent = geom::poly_at(&self.pts, s).1;
        let dir = geom::poly_at(&other.pts, t).1;
        let (inner, half) = (road.inner(), arm.inner());
        let len = *self.s.last().unwrap();
        for (room, heading) in [(t, -dir), (other.s.last().unwrap() - t, dir)] {
            if room < 0.2 {
                continue;
            }
            if let Some(mut mouth) = Mouth::new(s, tangent, inner, heading, half) {
                if s < 0.2 {
                    mouth.lo = mouth.lo.min(-1.0);
                }
                if len - s < 0.2 {
                    mouth.hi = mouth.hi.max(len + 1.0);
                }
                self.open(mouth);
            }
        }
    }

    // Level both stations bracketing each return, even at a skew crossing.
    fn open(&mut self, mouth: Mouth) {
        let (lo, hi) = mouth.extent();
        let a = self.s.partition_point(|&d| d < lo).saturating_sub(1);
        let b = self.s.partition_point(|&d| d < hi).min(self.s.len() - 1);
        self.distance[a.min(b)..=b].fill(0.0);
        self.mouths.push(mouth);
    }

    fn mark(&mut self, at: f32, half: f32) {
        let i = self.s.partition_point(|&s| s < at - half);
        for j in i..self.s.len() {
            if self.s[j] > at + half {
                break;
            }
            self.distance[j] = 0.0;
        }
    }
}

/// An end of a road: whose, and whether it is the last point.
type End = (usize, bool);

/// The point of a road's end and which way the road leaves by it.
fn tip(l: &Line, last: bool) -> (Vec2, Vec2) {
    let n = l.pts.len();
    let (p, q) = if last { (l.pts[n - 1], l.pts[n - 2]) } else { (l.pts[0], l.pts[1]) };
    (p, (p - q).normalize_or_zero())
}

/// The ends that go on from each other: by twos, the straightest first. A bend of up to 60 degrees where only two
/// meet, up to 20 where others join them.
fn pairs(lines: &[Line]) -> HashMap<End, End> {
    let mut spots: HashMap<glam::IVec2, Vec<End>> = HashMap::new();
    for (k, l) in lines.iter().enumerate().filter(|(_, l)| l.pts.len() > 1) {
        for last in [false, true] {
            spots.entry(tip(l, last).0.floor().as_ivec2()).or_default().push((k, last));
        }
    }
    let mut found: Vec<(f32, End, End, usize)> = vec![];
    for (k, l) in lines.iter().enumerate().filter(|(_, l)| l.pts.len() > 1) {
        for last in [false, true] {
            let (p, dir) = tip(l, last);
            let (lo, hi) = ((p - 0.1).floor().as_ivec2(), (p + 0.1).floor().as_ivec2());
            let mut here = vec![];
            for x in lo.x..=hi.x {
                for y in lo.y..=hi.y {
                    here.extend(spots.get(&glam::IVec2::new(x, y)).into_iter().flatten().copied().filter(|&e| e != (k, last) && tip(&lines[e.0], e.1).0.distance(p) <= 0.1));
                }
            }
            let n = here.len();
            found.extend(here.into_iter().filter(|&e| e > (k, last)).map(|e| (dir.dot(tip(&lines[e.0], e.1).1), (k, last), e, n)));
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let mut out = HashMap::new();
    for (dot, a, b, n) in found {
        if dot < if n == 1 { -0.5 } else { -0.94 } && !out.contains_key(&a) && !out.contains_key(&b) {
            out.insert(a, b);
            out.insert(b, a);
        }
    }
    out
}

/// How straight a road goes on as another for its kerbs to run on without a corner.
pub(super) const STRAIGHT_ON: f32 = -0.8;

/// Where a road goes on as one with a narrower carriageway or pavement it narrows to that before their joint: over the
/// distance traffic needs to merge, or as a bend in the kerb where other streets come to the joint as well. A road
/// that `fixed` holds keeps its shape and the other takes it. True for the roads that have changed.
fn tapers(roads: &mut [&mut Road], lines: &[Line], pairs: &HashMap<End, End>, fixed: impl Fn(usize) -> bool) -> Vec<bool> {
    let was: Vec<_> = roads.iter().map(|r| r.finish).collect();
    for r in roads.iter_mut() {
        r.finish.iter_mut().filter(|f| matches!(f, Some(Finish::Taper { .. }))).for_each(|f| *f = None);
    }
    // the roads at each joint: more than two make it a junction
    let near = |p: Vec2| lines.iter().filter(|l| { let (lo, hi) = super::junctions::bounds(&l.pts); p.cmpge(lo - 1.0).all() && p.cmple(hi + 1.0).all() && geom::dist_point_poly(p, &l.pts).0 < 1.0 }).count();
    for (&(k, last), &(o, end)) in pairs {
        let (p, out) = tip(&lines[k], last);
        if fixed(k) || out.dot(tip(&lines[o], end).1) > STRAIGHT_ON {
            continue;
        }
        let ((own, walk), (inner, side)) = ((roads[k].inner(), roads[k].drawn_sidewalk()), (roads[o].inner(), roads[o].drawn_sidewalk()));
        let to = if fixed(o) { (inner, side) } else { (own.min(inner), walk.min(side)) };
        let off = (own - to.0).abs().max((walk - to.1).abs());
        if off < 0.05 {
            continue;
        }
        let run = lines[k].s[lines[k].s.len() - 1];
        let len = if near(p) > 2 { 1.2 * off + 1.0 } else { (12.0 * off).clamp(8.0, 60.0) };
        roads[k].finish[usize::from(last)] = Some(Finish::Taper { len: len.min(run * 0.45), inner: to.0, walk: to.1, lanes: roads[k].lanes.min(roads[o].lanes) });
    }
    roads.iter().zip(was).map(|(r, w)| r.finish != w).collect()
}

/// Let the ends that go on from each other end square to one direction, halfway between theirs; one that `fixed` holds
/// keeps its own and the other follows it. True for the roads that have changed.
fn run_through(roads: &mut [&mut Road], lines: &[Line], pairs: &HashMap<End, End>, fixed: impl Fn(usize) -> bool) -> Vec<bool> {
    let mut changed = vec![false; roads.len()];
    for (&(k, last), &(o, end)) in pairs {
        if fixed(k) {
            continue;
        }
        let (out, back) = (tip(&lines[k], last).1, tip(&lines[o], end).1);
        let on = if fixed(o) { -back } else { (out - back).normalize_or(out) };
        let through = if last { on } else { -on };
        let old = &mut roads[k].through[usize::from(last)];
        if old.is_none_or(|t| Vec2::from(t).distance(through) > 1e-3) {
            *old = Some(through.into());
            changed[k] = true;
        }
    }
    changed
}

// Crossings, T mouths and end-to-end joins. Index short segments by midpoint
// so the work depends on the streets nearby, even in a multi-district city.
fn crossings(roads: &[&mut Road], lines: &mut [Line], pairs: &HashMap<End, End>) -> Vec<(usize, usize)> {
    let mut cells: HashMap<(i32, i32), Vec<(usize, usize)>> = HashMap::new();
    let mut links = vec![];
    let cell = roads.iter().map(|r| r.width_m * 0.5).fold(8.0, f32::max) + 5.0;
    for k in 0..roads.len() {
        let (before, rest) = lines.split_at_mut(k);
        let l = &mut rest[0];
        let mut contacts: Vec<(usize, f32, f32)> = vec![];
        for i in 1..l.pts.len() {
            let (a, b) = (l.pts[i - 1], l.pts[i]);
            let mid = ((a + b) * (0.5 / cell)).floor().as_ivec2();
            for x in mid.x - 1..=mid.x + 1 {
                for z in mid.y - 1..=mid.y + 1 {
                    let Some(bucket) = cells.get(&(x, z)) else {
                        continue;
                    };
                    for &(o, j) in bucket {
                        if o == k {
                            continue;
                        }
                        let other = &mut before[o];
                        let (c, d) = (other.pts[j - 1], other.pts[j]);
                        let (hw, ow) = (roads[k].width_m * 0.5, roads[o].width_m * 0.5);
                        let hit = geom::seg_intersect(a, b, c, d)
                            .map(|(_, t, u)| (t, u))
                            .or_else(|| end_hit(l, i, c, d, ow))
                            .or_else(|| end_hit(other, j, a, b, hw).map(|(u, t)| (t, u)));
                        let Some((t, u)) = hit else { continue };
                        let s = l.s[i - 1] + t * a.distance(b);
                        let os = other.s[j - 1] + u * c.distance(d);
                        // Match the lane builder's vertical clearance test before
                        // imposing a shared height on two independent profiles.
                        let y = |r: &Road, end: usize, f: f32| {
                            let start = r.points[end - 1][1];
                            start + f * (r.points[end][1] - start)
                        };
                        // a road that ends on another meets it, however far apart the two were first drawn
                        let ends = |s: f32, all: &[f32]| s < 1.0 || s > all[all.len() - 1] - 1.0;
                        let apart = (y(roads[k], i, t) - y(roads[o], j, u)).abs() > 3.5 && !ends(s, &l.s) && !ends(os, &other.s);
                        // (a bridge may reach up to the end of a road: it joins there all the same)
                        if separated(roads[k], s) && !ends(s, &l.s) || separated(roads[o], os) && !ends(os, &other.s) || apart
                        {
                            continue;
                        }
                        if a.lerp(b, t).distance(c.lerp(d, u)) <= 0.3
                            && !contacts.iter().any(|&(id, x, y)| id == o && (x - s).abs() < 0.2 && (y - os).abs() < 0.2)
                        {
                            contacts.push((o, s, os));
                            // (a road that goes on as another, bending by 37 degrees at most, has no corner there: its kerbs run on,
                            // `tapers`)
                            let end = |s: f32, all: &[f32]| if s < 0.2 { Some(false) } else { (s > all[all.len() - 1] - 0.2).then_some(true) };
                            let on = end(s, &l.s).zip(end(os, &other.s)).is_some_and(|(a, b)| {
                                pairs.get(&(k, a)) == Some(&(o, b)) && tip(l, a).1.dot(tip(other, b).1) < STRAIGHT_ON
                            });
                            if !on {
                                l.meet(s, roads[k], other, os, roads[o]);
                                other.meet(os, roads[o], l, s, roads[k]);
                            }
                        }
                        l.mark(s, ow + 2.0);
                        other.mark(os, hw + 2.0);
                        links.push((l.offset + i - usize::from(t < 0.5), other.offset + j - usize::from(u < 0.5)));
                    }
                }
            }
            cells.entry((mid.x, mid.y)).or_default().push((k, i));
        }
    }
    carry(roads, lines);
    links
}

// A street is often cut into several roads that go on from each other. A crossing close to such a cut opens the kerb of
// the next piece as well, or a few metres of it would stand in the junction.
fn carry(roads: &[&mut Road], lines: &mut [Line]) {
    let key = |p: Vec2| (p / 2.0).round().as_ivec2();
    let mut ends: HashMap<glam::IVec2, Vec<(usize, bool)>> = HashMap::new();
    for (k, l) in lines.iter().enumerate() {
        for last in [false, true] {
            ends.entry(key(if last { l.pts[l.pts.len() - 1] } else { l.pts[0] })).or_default().push((k, last));
        }
    }
    let mut more: Vec<(usize, Mouth)> = vec![];
    for (k, l) in lines.iter().enumerate() {
        let len = l.s[l.s.len() - 1];
        for last in [false, true] {
            let (p, dir) = tip(l, last);
            // (the mouths that reach past this end, measured from it outwards)
            let past = l.mouths.iter().map(|m| if last { m.moved(-len) } else { m.turned(0.0) }).filter(|m| m.extent().1 > 0.1);
            for m in past {
                for &(o, at_end) in ends.get(&key(p)).into_iter().flatten() {
                    let (q, back) = tip(&lines[o], at_end);
                    if o == k || q.distance(p) > 0.1 || back.dot(dir) > -0.94 || (roads[o].width_m - roads[k].width_m).abs() > 0.5 {
                        continue;
                    }
                    let to = lines[o].s[lines[o].s.len() - 1];
                    let m = if at_end { m.turned(to) } else { m };
                    let there = |x: &Mouth| x.side == m.side && x.lo <= m.lo.max(0.0) + 0.5 && x.hi >= m.hi.min(to) - 0.5;
                    if !lines[o].mouths.iter().chain(more.iter().filter(|x| x.0 == o).map(|x| &x.1)).any(there) {
                        more.push((o, m));
                    }
                }
            }
        }
    }
    for (o, m) in more {
        lines[o].open(m);
    }
}

fn end_hit(l: &Line, i: usize, a: Vec2, b: Vec2, width: f32) -> Option<(f32, f32)> {
    for (end, t) in [(i == 1, 0.0), (i + 1 == l.pts.len(), 1.0)] {
        if end {
            let (d, u) = geom::dist_point_seg(l.pts[i - 1 + t as usize], a, b);
            if d <= width {
                return Some((t, u));
            }
        }
    }
    None
}

/// Bring the start of a road to the level `y` of what it leaves from. Where the land lies lower or higher it climbs or
/// falls to its own line as steeply as such a road may, on a bank or in a cutting.
pub(super) fn start_level(r: &mut Road, y: f32) {
    end_level(r, false, y, f32::MAX);
}

/// `start_level` for either end. The ramp is done within `room` metres, steeper than usual if it has to be; false if
/// that is too steep for any road.
fn end_level(r: &mut Road, last: bool, y: f32, room: f32) -> bool {
    let mut s = stations(&r.xz());
    let n = s.len();
    if n < 2 {
        return false;
    }
    let len = s[n - 1];
    if last {
        s.iter_mut().for_each(|d| *d = len - *d);
    }
    let was: Vec<f32> = r.points.iter().map(|p| p[1]).collect();
    let end = if last { n - 1 } else { 0 };
    if (y - was[end]).abs() < 0.02 {
        return true;
    }
    let room = room.min(len);
    let mut grade = (r.max_grade_pct * 0.0085).clamp(0.03, 0.1);
    let line = loop {
        let line: Vec<f32> = was.iter().zip(&s).map(|(&h, &d)| h.clamp(y - grade * d, y + grade * d)).collect();
        if line.iter().zip(&was).zip(&s).all(|((l, w), &d)| d < room - 0.5 || (l - w).abs() < 0.02) {
            break line;
        }
        grade *= 1.15;
        if grade > 0.16 {
            return false;
        }
    };
    // take the edge off where the two lines meet (only by what the ramp changes: the rest is smooth as it is)
    for i in 0..n {
        let reach = 24.0f32.min(s[i]).min((room - s[i]).max(0.0));
        let near = |j: &usize| (s[*j] - s[i]).abs() <= reach + 0.01;
        let (lo, hi) = ((0..=i).rev().take_while(near).last().unwrap_or(i), (i..n).take_while(near).last().unwrap_or(i));
        r.points[i][1] = was[i] + (lo..=hi).map(|j| line[j] - was[j]).sum::<f32>() / (hi - lo + 1) as f32;
    }
    r.measure(false).expect("a ramp permits additional earthwork");
    true
}

/// Where a road that ends on another plan's road meets it: come level with it. One of two roads that end on each other
/// gives way, the longer one, and never a highway (`plan` MAX: those are drawn already) nor a road whose own plan has
/// more roads at that end. True for the roads that have changed.
fn level_ends(roads: &mut [&mut Road], plan: &[usize], links: &[(usize, usize)]) -> Vec<bool> {
    let lines: Vec<(Vec<Vec2>, Vec<f32>)> = roads.iter().map(|r| r.xz()).map(|p| { let s = stations(&p); (p, s) }).collect();
    let mut changed = vec![false; roads.len()];
    let roads_y: Vec<Vec<f32>> = roads.iter().map(|r| r.points.iter().map(|p| p[1]).collect()).collect();
    // what each road touches, and where along it
    let mut touch: Vec<Vec<(usize, f32)>> = vec![vec![]; roads.len()];
    let mut offsets = vec![0];
    lines.iter().for_each(|l| offsets.push(offsets[offsets.len() - 1] + l.0.len()));
    for &(a, b) in links {
        let place = |i: usize| { let k = offsets.partition_point(|&o| o <= i) - 1; (k, lines[k].1[i - offsets[k]]) };
        let ((k, s), (o, t)) = (place(a), place(b));
        touch[k].push((o, s));
        touch[o].push((k, t));
    }
    let tip = |k: usize, last: bool| if last { lines[k].0[lines[k].0.len() - 1] } else { lines[k].0[0] };
    let len = |k: usize| lines[k].1[lines[k].1.len() - 1];
    // (roads of one plan lie level with each other, unless the land under a joint has been measured anew since)
    let step = |k: usize, last: bool, o: usize| {
        let y = roads_y[k][if last { roads_y[k].len() - 1 } else { 0 }];
        let i = lines[o].0.iter().enumerate().min_by(|a, b| a.1.distance_squared(tip(k, last)).total_cmp(&b.1.distance_squared(tip(k, last)))).map_or(0, |n| n.0);
        (roads_y[o][i] - y).abs() > 1.0
    };
    // a road that may move this end: long enough, and alone in its plan there
    let free = |k: usize, last: bool| {
        plan[k] != usize::MAX && len(k) >= 30.0 && !touch[k].iter().any(|&(o, _)| plan[o] == plan[k] && geom::dist_point_poly(tip(k, last), &lines[o].0).0 < 0.6 && !step(k, last, o))
    };
    for k in 0..roads.len() {
        for last in [false, true] {
            if !free(k, last) {
                continue;
            }
            let p = tip(k, last);
            let from_end = |s: f32| if last { len(k) - s } else { s };
            // the road it ends on: the one through this very point, else one whose lanes it reaches
            let mut near: Vec<(f32, f32, usize)> = touch[k].iter().filter(|t| (plan[t.0] != plan[k] || step(k, last, t.0)) && from_end(t.1) < roads[t.0].width_m + 8.0).map(|&(o, _)| {
                let (d, s) = geom::dist_point_poly(p, &lines[o].0);
                (d, s, o)
            }).collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
            let Some(&(d, s, o)) = near.first().filter(|n| n.0 <= roads[n.2].width_m * 0.5) else { continue };
            let i = lines[o].1.partition_point(|&x| x < s).clamp(1, lines[o].1.len() - 1);
            let (s0, s1) = (lines[o].1[i - 1], lines[o].1[i]);
            let t = ((s - s0) / (s1 - s0).max(1e-4)).clamp(0.0, 1.0);
            let y = roads[o].points[i - 1][1] * (1.0 - t) + roads[o].points[i][1] * t;
            let dy = (y - roads[k].points[if last { lines[k].0.len() - 1 } else { 0 }][1]).abs();
            // (an end short of the other road's middle may lie under or over it)
            if dy < 0.03 || d > 0.6 && dy > 3.5 {
                continue;
            }
            // of two ends that meet, the longer road gives way
            if let Some(end) = [false, true].into_iter().find(|&e| tip(o, e).distance(p) < 0.6) && free(o, end) && (len(o), o) > (len(k), k) {
                continue;
            }
            // up to the next junction
            let room = touch[k].iter().map(|t| (from_end(t.1), t.0)).filter(|t| t.0 > 25.0).map(|t| t.0 - roads[t.1].width_m * 0.5 - 6.0).fold(f32::MAX, f32::min);
            changed[k] |= end_level(roads[k], last, y, room);
        }
    }
    changed
}

/// Open the kerbs where roads of finished plans meet each other. The plans keep their heights, but for the end
/// of a road that comes to another plan's (`level_ends`). `plan` says whose road each is; true for the roads that have changed.
pub(super) fn seams(roads: &mut [&mut Road], plan: &[usize], keep: impl Fn(Vec2) -> bool) -> Vec<bool> {
    let mut at = 0;
    let mut lines: Vec<_> = roads
        .iter()
        .map(|r| {
            let pts = r.xz();
            at += pts.len();
            Line { offset: at - pts.len(), s: stations(&pts), distance: vec![f32::INFINITY; pts.len()], mouths: vec![], pts }
        })
        .collect();
    let pairs = pairs(&lines);
    let fixed = |k: usize| plan[k] == usize::MAX;
    let tapered = tapers(roads, &lines, &pairs, fixed);
    let links = crossings(roads, &mut lines, &pairs);
    let mut changed = level_ends(roads, plan, &links);
    tapered.into_iter().zip(&mut changed).for_each(|(now, c)| *c |= now);
    run_through(roads, &lines, &pairs, fixed).into_iter().zip(&mut changed).for_each(|(now, c)| *c |= now);
    // ends that have come to another plan's lie as flat as that one does
    for (&(k, last), &(o, end)) in &pairs {
        if fixed(k) || plan[k] == plan[o] {
            continue;
        }
        let at = |r: &Road, last: bool| if last { r.points.len() - 1 } else { 0 };
        let flat = !fixed(o) || roads[o].junction.get(at(roads[o], end)).copied().unwrap_or(false);
        let i = at(roads[k], last);
        let n = roads[k].points.len();
        roads[k].junction.resize(n, false);
        changed[k] |= std::mem::replace(&mut roads[k].junction[i], flat) != flat;
    }
    for (k, (r, l)) in roads.iter_mut().zip(lines).enumerate() {
        // (kerbs open where roads meet now, and close where one has met this before: a highway laid anew comes elsewhere)
        let same = |a: &Mouth, b: &Mouth| a.side == b.side && (a.lo - b.lo).abs() < 1.5 && (a.hi - b.hi).abs() < 1.5;
        let mut mouths = l.mouths;
        let known = mouths.len();
        for m in &r.mouths {
            if !mouths[..known].iter().any(|n| same(m, n)) && keep(geom::poly_at(&l.pts, (m.lo + m.hi) * 0.5).0) {
                mouths.push(*m);
            }
        }
        if mouths.iter().any(|m| !r.mouths.iter().any(|n| same(m, n))) || r.mouths.iter().any(|m| !mouths.iter().any(|n| same(m, n))) {
            r.mouths = mouths;
            r.junction.resize(l.distance.len(), false);
            r.junction.iter_mut().zip(&l.distance).for_each(|(j, d)| *j |= *d == 0.0);
            changed[k] = true;
        }
    }
    changed
}

pub(super) fn join(roads: &mut [&mut Road]) {
    // A district can be graded again together with the city arterials.
    for r in roads.iter_mut() {
        r.mouths.clear();
        r.through = [None; 2];
        r.junction.fill(false);
    }
    if roads.is_empty() {
        return;
    }
    let mut bounds = vec![];
    let mut lines: Vec<_> = roads
        .iter()
        .map(|r| {
            let pts = r.xz();
            let offset = bounds.len();
            let margin = r.max_grade_pct * 0.005 * radius(r.design_speed_kmh);
            bounds.extend(r.ground.iter().zip(&r.water).map(|(&h, &w)| Bounds::new(h, w, r.alignment_rules.bridges, margin)));
            Line { offset, s: stations(&pts), distance: vec![f32::INFINITY; pts.len()], mouths: vec![], pts }
        })
        .collect();
    let pairs = pairs(&lines);
    tapers(roads, &lines, &pairs, |_| false);
    let links = crossings(roads, &mut lines, &pairs);
    run_through(roads, &lines, &pairs, |_| false);
    // turning places are level
    for (r, l) in roads.iter().zip(&mut lines) {
        let len = l.s[l.s.len() - 1];
        for (at, f) in [0.0, len].into_iter().zip(r.finish) {
            if let Some(Finish::Head { radius }) = f {
                l.mark(at, (radius * 2.0).min(len * 0.5));
            }
        }
    }
    if links.is_empty() && roads.iter().all(|r| r.finish == [None; 2]) {
        return;
    }
    let mut edges = vec![vec![]; bounds.len()];
    let mut connect = |a: usize, b: usize, rise: f64| {
        edges[a].push((b, rise));
        edges[b].push((a, rise));
    };
    for (a, b) in links {
        connect(a, b, 0.0);
    }
    for (r, l) in roads.iter_mut().zip(&mut lines) {
        r.mouths = std::mem::take(&mut l.mouths);
        let d = &mut l.distance;
        for i in 1..d.len() {
            d[i] = d[i].min(d[i - 1] + (l.s[i] - l.s[i - 1]));
        }
        for i in (1..d.len()).rev() {
            d[i - 1] = d[i - 1].min(d[i] + (l.s[i] - l.s[i - 1]));
        }
        let rad = radius(r.design_speed_kmh);
        for (flat, &dist) in r.junction.iter_mut().zip(d.iter()) {
            *flat = dist == 0.0;
        }
        // Hold the unsmoothed line level for one filter radius beyond
        // the intersection. Averaging then leaves the shared height exact.
        for i in 1..d.len() {
            let ds = if d[i].min(d[i - 1]) < rad { 0.0 } else { l.s[i] - l.s[i - 1] };
            connect(l.offset + i - 1, l.offset + i, (ds * r.max_grade_pct.max(0.0) * 0.01) as f64);
        }
    }
    // Propagate the same cones as profile(), here also around cycles.
    let mut queue: VecDeque<_> = (0..bounds.len()).collect();
    let mut queued = vec![true; bounds.len()];
    while let Some(i) = queue.pop_front() {
        queued[i] = false;
        let b = bounds[i];
        for &(j, rise) in &edges[i] {
            if bounds[j].include(b, rise) && !queued[j] {
                queue.push_back(j);
                queued[j] = true;
            }
        }
    }
    for (r, l) in roads.iter_mut().zip(lines) {
        let y = smooth(&l.s, &bounds[l.offset..l.offset + l.s.len()], radius(r.design_speed_kmh));
        for (p, h) in r.points.iter_mut().zip(y) {
            p[1] = h;
        }
        r.measure(false).expect("junction adjustment permits additional earthwork");
    }
}
