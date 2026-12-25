//! Fit heights in metres along the centreline. Crossing streets share the
//! same constraints, including the run needed to round off each approach.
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
        let inner = road.width_m * 0.5 - road.drawn_sidewalk();
        let half = arm.width_m * 0.5 - arm.drawn_sidewalk();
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

// Crossings, T mouths and end-to-end joins. Index short segments by midpoint
// so the work depends on the streets nearby, even in a multi-district city.
fn crossings(roads: &[&mut Road], lines: &mut [Line]) -> Vec<(usize, usize)> {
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
                        if separated(roads[k], s) || separated(roads[o], os) || apart
                        {
                            continue;
                        }
                        if a.lerp(b, t).distance(c.lerp(d, u)) <= 0.1
                            && !contacts.iter().any(|&(id, x, y)| id == o && (x - s).abs() < 0.2 && (y - os).abs() < 0.2)
                        {
                            contacts.push((o, s, os));
                            l.meet(s, roads[k], other, os, roads[o]);
                            other.meet(os, roads[o], l, s, roads[k]);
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
    // where a road stops and which way it was going there
    let tip = |l: &Line, last: bool| {
        let n = l.pts.len();
        let (p, q) = if last { (l.pts[n - 1], l.pts[n - 2]) } else { (l.pts[0], l.pts[1]) };
        (p, (p - q).normalize_or_zero())
    };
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
    let s = stations(&r.xz());
    let Some(first) = r.points.first().map(|p| p[1]) else { return };
    if (y - first).abs() < 0.02 {
        return;
    }
    let grade = (r.max_grade_pct * 0.0085).clamp(0.03, 0.1);
    let was: Vec<f32> = r.points.iter().map(|p| p[1]).collect();
    let line: Vec<f32> = was.iter().zip(&s).map(|(&h, &d)| h.clamp(y - grade * d, y + grade * d)).collect();
    // take the edge off where the two lines meet
    let len = s[s.len() - 1];
    for (i, p) in r.points.iter_mut().enumerate() {
        let reach = 24.0f32.min(s[i]).min(len - s[i]);
        let (lo, hi) = (s.partition_point(|&d| d < s[i] - reach - 0.01), s.partition_point(|&d| d <= s[i] + reach + 0.01));
        // (only by what the ramp changes: the rest of the road is smooth as it is)
        let off = |j: usize| line[j] - was[j];
        let mean = (lo..hi).map(off).sum::<f32>() / (hi - lo).max(1) as f32;
        p[1] = was[i] + mean;
    }
    r.measure(false).expect("a ramp permits additional earthwork");
}

/// Open the kerbs where roads of finished plans meet each other. The plans keep their heights, but for the last metres
/// of a road that ends on another plan's. `plan` says whose road each is; true for the roads that have changed.
pub(super) fn seams(roads: &mut [&mut Road], plan: &[usize]) -> Vec<bool> {
    const EASE_M: f32 = 30.0;
    let mut offsets = vec![];
    let mut at = 0;
    let mut lines: Vec<_> = roads
        .iter()
        .map(|r| {
            let pts = r.xz();
            offsets.push(at);
            at += pts.len();
            Line { offset: at - pts.len(), s: stations(&pts), distance: vec![f32::INFINITY; pts.len()], mouths: vec![], pts }
        })
        .collect();
    let links = crossings(roads, &mut lines);
    let mut changed = vec![false; roads.len()];
    let place = |i: usize| {
        let k = offsets.partition_point(|&o| o <= i) - 1;
        (k, i - offsets[k])
    };
    for (a, b) in links {
        let ((k, i), (o, j)) = (place(a), place(b));
        if plan[k] == plan[o] {
            continue;
        }
        for (k, i, o, j) in [(k, i, o, j), (o, j, k, i)] {
            let n = roads[k].points.len();
            let (s, total) = (&lines[k].s, lines[k].s[n - 1]);
            let dy = roads[o].points[j][1] - roads[k].points[i][1];
            if i != 0 && i + 1 != n || total < EASE_M || !(0.03..3.5).contains(&dy.abs()) {
                continue;
            }
            for (p, s) in roads[k].points.iter_mut().zip(s) {
                let t = (1.0 - (s - if i == 0 { 0.0 } else { total }).abs() / EASE_M).max(0.0);
                p[1] += dy * t * t * (3.0 - 2.0 * t);
            }
            changed[k] = true;
            break;
        }
    }
    for (k, (r, l)) in roads.iter_mut().zip(lines).enumerate() {
        if l.mouths.len() > r.mouths.len() {
            r.mouths = l.mouths;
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
        r.junction.fill(false);
    }
    if roads.len() < 2 {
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
    let links = crossings(roads, &mut lines);
    if links.is_empty() {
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
