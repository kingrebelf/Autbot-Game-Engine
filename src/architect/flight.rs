//! How aircraft and ships move about a site: circuits, approaches, departures, holds, taxi routes, the way into port.
//!
//! Everything here is worked out from a `Facility` alone, so a flight or shipping game can ask for it (the tools
//! `flight_procedure` and `shipping_route`), and the site's own traffic flies the same lines. A route is a list of
//! points with a speed at each; `Track` turns one into motion with speeds that change evenly and turns that bank.

use super::sites::{compass, heading_dir, Berth, Facility, Runway, Stand};
use glam::{Vec2, Vec3};
use serde::Serialize;
use std::collections::BinaryHeap;

/// A point of a route: where, how fast (metres a second) and what is being done from here on.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Leg {
    pub pos: [f32; 3],
    pub speed: f32,
    pub phase: &'static str,
}

fn leg(p: Vec3, speed: f32, phase: &'static str) -> Leg {
    Leg { pos: p.to_array().map(|v| (v * 100.0).round() / 100.0), speed, phase }
}

/// How a kind of aircraft flies: approach speed, climb speed and angle, circuit height, taxi speed.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Handling {
    pub approach_ms: f32,
    pub climb_ms: f32,
    pub climb_deg: f32,
    pub circuit_m: f32,
    pub taxi_ms: f32,
    /// Runway it needs, from standing to off the ground.
    pub takeoff_m: f32,
    /// Rises and lands without a runway.
    pub vertical: bool,
}

pub fn handling(model: &str) -> Handling {
    let h = |a, c, d, z, t, m, v| Handling { approach_ms: a, climb_ms: c, climb_deg: d, circuit_m: z, taxi_ms: t, takeoff_m: m, vertical: v };
    match model.trim_start_matches("aircraft:") {
        "biplane" => h(24.0, 28.0, 5.0, 200.0, 5.0, 220.0, false),
        "light" => h(31.0, 38.0, 5.5, 300.0, 6.0, 350.0, false),
        "trimotor" => h(36.0, 45.0, 4.0, 300.0, 7.0, 520.0, false),
        "airliner2" | "airliner4" => h(50.0, 62.0, 4.5, 450.0, 8.0, 1000.0, false),
        "turboprop" => h(56.0, 72.0, 6.0, 450.0, 9.0, 1000.0, false),
        "helicopter" | "evtol" => h(18.0, 25.0, 12.0, 150.0, 4.0, 0.0, true),
        "wide" | "freighter" => h(74.0, 92.0, 6.5, 600.0, 9.0, 2100.0, false),
        "spaceplane" => h(95.0, 150.0, 14.0, 900.0, 8.0, 2400.0, false),
        _ => h(70.0, 85.0, 8.0, 500.0, 9.0, 1700.0, false),
    }
}

/// The end of a runway to land on: 0 = from `a` towards `b`. Into the wind; the first runway unless it is taken.
pub fn into_wind(r: &Runway, wind_from: f32) -> usize {
    let d = Vec3::from(r.b) - Vec3::from(r.a);
    usize::from(Vec2::new(d.x, d.z).dot(heading_dir(wind_from)) < 0.0)
}

/// Threshold, far end, and the unit direction of landing.
fn ends(r: &Runway, end: usize) -> (Vec3, Vec3, Vec2) {
    let (a, b) = if end == 0 { (Vec3::from(r.a), Vec3::from(r.b)) } else { (Vec3::from(r.b), Vec3::from(r.a)) };
    let d = b - a;
    (a, b, Vec2::new(d.x, d.z).normalize_or(Vec2::X))
}

fn over(p: Vec3, d: Vec2, along: f32, across: f32, up: f32) -> Vec3 {
    let n = Vec2::new(-d.y, d.x);
    let q = d * along + n * across;
    Vec3::new(p.x + q.x, p.y + up, p.z + q.y)
}

/// Straight in: from `from_m` before the threshold down a three-degree slope, crossing it at 15 m, touching down 300 m
/// in (less on a short runway), braking to a taxi. The last point is where it has slowed down.
pub fn approach(r: &Runway, end: usize, h: &Handling, from_m: f32) -> Vec<Leg> {
    let (t, far, d) = ends(r, end);
    let k = (r.length_m / 1500.0).clamp(0.15, 1.0);
    let glide = if h.approach_ms < 40.0 { 4.0f32 } else { 3.0 }.to_radians().tan();
    let td = 300.0 * k;
    let v = h.approach_ms;
    let mut l = vec![];
    // level, then down the slope
    let up = |x: f32| (x + td) * glide;
    let top = up(from_m).min(h.circuit_m.max(300.0) * 1.4);
    let meet = top / glide - td;
    if from_m > meet + 50.0 {
        l.push(leg(over(t, d, -from_m, 0.0, top), v * 1.35, "approach"));
    }
    l.push(leg(over(t, d, -meet.min(from_m), 0.0, top), v * 1.2, "final"));
    l.push(leg(over(t, d, -(meet.min(from_m)) * 0.35, 0.0, up(meet.min(from_m) * 0.35)), v, "final"));
    let grade = (far.y - t.y) / r.length_m.max(1.0);
    let on = |x: f32, u: f32| over(t, d, x, 0.0, u + grade * x);
    l.push(leg(on(td - 60.0 * k, 3.0 * k), v * 0.95, "flare"));
    l.push(leg(on(td + 90.0 * k, 0.0), v * 0.85, "rollout"));
    // braking at 1.8 m/s²
    let stop = (td + 90.0 * k + ((v * 0.85).powi(2) - h.taxi_ms.powi(2)) / 3.6).min(r.length_m - 25.0);
    l.push(leg(on(stop, 0.0), h.taxi_ms, "rollout"));
    l
}

/// From the threshold, off the ground and out along the runway heading to `out_m` beyond its end.
pub fn departure(r: &Runway, end: usize, h: &Handling, out_m: f32) -> Vec<Leg> {
    let (t, far, d) = ends(r, end);
    let grade = (far.y - t.y) / r.length_m.max(1.0);
    let run = h.takeoff_m.min(r.length_m * 0.8).max(60.0);
    let on = |x: f32, u: f32| over(t, d, x, 0.0, u + grade * x);
    let tan = h.climb_deg.to_radians().tan();
    let v = h.approach_ms * 1.12;
    let mut l = vec![leg(on(20.0f32.min(run * 0.2), 0.0), 0.5, "lined up"), leg(on(run, 0.0), v, "takeoff roll"), leg(on(run + 120.0, 6.0), v * 1.04, "climb")];
    let end_x = r.length_m + out_m;
    for i in 1..=4 {
        let x = run + 120.0 + (end_x - run - 120.0) * i as f32 / 4.0;
        l.push(leg(on(x, 6.0 + (x - run - 120.0) * tan), v + (h.climb_ms * 1.3 - v) * i as f32 / 4.0, "climb"));
    }
    l
}

/// The traffic circuit: upwind, crosswind, downwind, base and final, on the side the facility gives (away from its
/// buildings and town).
pub fn circuit(f: &Facility, r: &Runway, end: usize, h: &Handling) -> Vec<Leg> {
    let (t, _, d) = ends(r, end);
    // `circuit` is said for landing from a to b; from the other end the same side has the other name
    let left = (f.circuit != "right") == (end == 0);
    let q = if left { -1.0 } else { 1.0 };
    let (z, v) = (h.circuit_m, h.climb_ms);
    let wide = (v * v / 5.0 * 2.4).max(700.0);
    let out = r.length_m + z / h.climb_deg.to_radians().tan() * 0.6;
    let back = z / 0.0524 * 0.75;
    let mut l = departure(r, end, h, 300.0);
    l.truncate(3);
    l.push(leg(over(t, d, out, 0.0, z * 0.7), v, "upwind"));
    l.push(leg(over(t, d, out + wide * 0.3, q * wide * 0.5, z), v, "crosswind"));
    l.push(leg(over(t, d, out, q * wide, z), v, "downwind"));
    l.push(leg(over(t, d, 0.0, q * wide, z), h.approach_ms * 1.25, "downwind"));
    l.push(leg(over(t, d, -back * 0.8, q * wide, z * 0.85), h.approach_ms * 1.15, "base"));
    l.push(leg(over(t, d, -back, q * wide * 0.4, z * 0.8), h.approach_ms * 1.05, "base"));
    l.extend(approach(r, end, h, back * 0.9).into_iter().skip_while(|x| x.phase == "approach"));
    l
}

/// A racetrack to wait in, abeam the approach: two turns and two straights of a minute.
pub fn hold(f: &Facility, r: &Runway, end: usize, h: &Handling) -> Vec<Leg> {
    let (t, _, d) = ends(r, end);
    let q = if (f.circuit != "right") == (end == 0) { -1.0 } else { 1.0 };
    let v = h.approach_ms * 1.3;
    let (l, w, z) = (v * 60.0, (v * v / 5.0 * 2.0).max(600.0), h.circuit_m * 2.0);
    let (x, y) = (-9000.0f32.max(l), q * 3500.0);
    let mut out = vec![];
    for i in 0..=24 {
        let a = i as f32 / 24.0 * std::f32::consts::TAU;
        let straight = if a.cos() >= 0.0 { l * 0.5 } else { -l * 0.5 };
        out.push(leg(over(t, d, x + straight + a.cos() * w * 0.5, y + a.sin() * w * 0.5, z), v, "hold"));
    }
    out
}

/// The shortest way over the taxiways between two points, both joined to the nearest taxiway.
pub fn taxi_route(f: &Facility, from: Vec2, to: Vec2) -> Vec<Vec2> {
    // nodes: every taxiway point, and where one taxiway's point lies on another's line
    let mut nodes: Vec<Vec2> = vec![];
    let id = |p: Vec2, nodes: &mut Vec<Vec2>| nodes.iter().position(|q| q.distance(p) < 1.5).unwrap_or_else(|| {
        nodes.push(p);
        nodes.len() - 1
    });
    for w in &f.taxiways {
        for p in &w.points {
            id(Vec2::from(*p), &mut nodes);
        }
    }
    if nodes.is_empty() {
        return vec![from, to];
    }
    let nearest = |p: Vec2| {
        let mut best = (f32::MAX, p);
        // (never onto the runway if there is another way)
        for w in &f.taxiways {
            let toll = if w.id.starts_with("runway") { 400.0 } else { 0.0 };
            for s in w.points.windows(2) {
                let (d, t) = super::geom::dist_point_seg(p, Vec2::from(s[0]), Vec2::from(s[1]));
                if d + toll < best.0 {
                    best = (d + toll, Vec2::from(s[0]).lerp(Vec2::from(s[1]), t));
                }
            }
        }
        best.1
    };
    let (a, b) = (nearest(from), nearest(to));
    let (ia, ib) = (id(a, &mut nodes), id(b, &mut nodes));
    let mut edges: Vec<Vec<(usize, f32)>> = vec![vec![]; nodes.len()];
    for w in &f.taxiways {
        let toll = if w.id.starts_with("runway") { 3.0 } else { 1.0 };
        for s in w.points.windows(2) {
            let (p, q) = (Vec2::from(s[0]), Vec2::from(s[1]));
            let mut on: Vec<(f32, usize)> = nodes.iter().enumerate().filter_map(|(i, n)| {
                let (d, t) = super::geom::dist_point_seg(*n, p, q);
                (d < 1.5).then_some((t, i))
            }).collect();
            on.sort_by(|x, y| x.0.total_cmp(&y.0));
            for k in on.windows(2) {
                let l = nodes[k[0].1].distance(nodes[k[1].1]) * toll;
                edges[k[0].1].push((k[1].1, l));
                edges[k[1].1].push((k[0].1, l));
            }
        }
    }
    let mut cost = vec![f32::MAX; nodes.len()];
    let mut back = vec![usize::MAX; nodes.len()];
    let mut heap = BinaryHeap::new();
    cost[ia] = 0.0;
    heap.push((0i64, ia));
    while let Some((c, i)) = heap.pop() {
        if i == ib {
            break;
        }
        if (-c) as f32 / 16.0 > cost[i] + 0.1 {
            continue;
        }
        for (j, l) in &edges[i] {
            let n = cost[i] + l;
            if n < cost[*j] {
                cost[*j] = n;
                back[*j] = i;
                heap.push((-(n * 16.0) as i64, *j));
            }
        }
    }
    let mut way = vec![to];
    if cost[ib] < f32::MAX {
        let mut i = ib;
        while i != usize::MAX {
            way.push(nodes[i]);
            i = back[i];
        }
    }
    way.push(from);
    way.reverse();
    way.dedup_by(|p, q| p.distance(*q) < 1.0);
    way
}

/// Corners cut into short arcs, so that nothing turns on the spot.
pub fn rounded(pts: &[Vec2], radius: f32) -> Vec<Vec2> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut out = vec![pts[0]];
    for w in pts.windows(3) {
        let (a, b, c) = (w[0], w[1], w[2]);
        let (u, v) = ((a - b).normalize_or_zero(), (c - b).normalize_or_zero());
        if u.dot(v) < -0.995 {
            out.push(b);
            continue;
        }
        let cut = radius.min(a.distance(b) * 0.48).min(b.distance(c) * 0.48);
        let (p, q) = (b + u * cut, b + v * cut);
        for i in 0..=6 {
            let t = i as f32 / 6.0;
            out.push(p.lerp(b, t).lerp(b.lerp(q, t), t));
        }
    }
    out.push(pts[pts.len() - 1]);
    out.dedup_by(|p, q| p.distance(*q) < 0.05);
    out
}

/// From the end of the landing roll to the stand, nose in.
pub fn taxi_in(f: &Facility, from: Vec3, s: &Stand, h: &Handling) -> Vec<Leg> {
    let to = Vec3::from(s.pos);
    let nose = yaw_dir(s.yaw_deg);
    let mut pts = taxi_route(f, Vec2::new(from.x, from.z), s.lead_in.last().map_or(Vec2::new(to.x, to.z) - nose * 30.0, |p| Vec2::from(*p)));
    pts.push(Vec2::new(to.x, to.z));
    let pts = rounded(&pts, 22.0);
    grounded(&pts, from.y, to.y, h.taxi_ms, "taxi in", true)
}

/// Pushed back off the stand (tail first), then to the holding point and onto the end of the runway.
pub fn taxi_out(f: &Facility, s: &Stand, r: &Runway, end: usize, h: &Handling) -> (Vec<Leg>, Vec<Leg>) {
    let at = Vec3::from(s.pos);
    let (p, nose) = (Vec2::new(at.x, at.z), yaw_dir(s.yaw_deg));
    let (t, _, _) = ends(r, end);
    let start = s.lead_in.last().map_or(p - nose * 35.0, |q| Vec2::from(*q));
    let way = taxi_route(f, start, Vec2::new(t.x, t.z));
    // back onto the lane, turning the tail away from where it will go
    let ahead = way.iter().find(|q| q.distance(start) > 3.0).map_or(nose, |q| (*q - start).normalize_or(nose));
    let tail = start - ahead * 14.0;
    let push = rounded(&[p, start, tail], 18.0);
    let mut out = vec![tail];
    out.extend(way.iter().copied().skip_while(|q| q.distance(start) < 1.0));
    (grounded(&push, at.y, at.y, 1.6, "pushback", true), grounded(&rounded(&out, 22.0), at.y, t.y, h.taxi_ms, "taxi out", true))
}

fn grounded(pts: &[Vec2], y0: f32, y1: f32, speed: f32, phase: &'static str, stop: bool) -> Vec<Leg> {
    let total: f32 = pts.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>().max(0.1);
    let mut run = 0.0;
    let mut out = vec![];
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            run += pts[i - 1].distance(*p);
        }
        // slower round corners
        let bend = if i > 0 && i + 1 < pts.len() { (*p - pts[i - 1]).normalize_or_zero().dot((pts[i + 1] - *p).normalize_or_zero()).clamp(0.4, 1.0) } else { 1.0 };
        let v = if stop && (i + 1 == pts.len() || i == 0) { 0.4 } else { speed * bend };
        out.push(leg(Vec3::new(p.x, y0 + (y1 - y0) * run / total, p.y), v, phase));
    }
    out
}

/// The direction an entity with this yaw faces.
pub fn yaw_dir(deg: f32) -> Vec2 {
    let (s, c) = deg.to_radians().sin_cos();
    Vec2::new(-s, -c)
}

/// In from the sea to a berth: the channel, the turning circle, then alongside. Reversed it is the way out.
pub fn ship_route(f: &Facility, b: &Berth, sea: f32) -> Vec<Leg> {
    let to = Vec2::new(b.pos[0], b.pos[2]);
    let mut way: Vec<Vec2> = f.channel.iter().rev().map(|p| Vec2::from(*p)).collect();
    let turn = f.turning.map_or(to, |t| Vec2::new(t[0], t[1]));
    if way.is_empty() {
        // no known way: straight out from the shore
        let away = (turn - to).normalize_or(Vec2::X);
        way = vec![turn + away * 2500.0, turn];
    }
    // off the berth first, then sideways in
    let off = to + (turn - to).normalize_or_zero() * (turn.distance(to) * 0.5).min(60.0);
    let n = way.len();
    let mut out: Vec<Leg> = vec![];
    for (i, p) in rounded(&way, 220.0).into_iter().enumerate() {
        let near = p.distance(to);
        let v = if near > 1500.0 { 7.0 } else if near > 500.0 { 4.0 } else { 2.0 };
        out.push(leg(Vec3::new(p.x, sea, p.y), if b.kind == "beach" { v * 0.4 } else { v }, if i < n { "channel" } else { "basin" }));
    }
    out.push(leg(Vec3::new(off.x, sea, off.y), 0.7, "berthing"));
    out.push(leg(Vec3::new(to.x, sea, to.y), 0.12, "alongside"));
    out
}

/// A route as motion.
#[derive(Clone, Debug)]
pub struct Track {
    legs: Vec<Leg>,
    /// Time each point is reached.
    at: Vec<f32>,
}

#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub pos: Vec3,
    /// Direction of travel on the map, as a compass heading, and the angle climbed, degrees.
    pub heading: f32,
    pub climb: f32,
    /// Lean into the turn, degrees, right wing down positive.
    pub bank: f32,
    pub speed: f32,
    pub phase: &'static str,
}

impl Track {
    pub fn new(legs: Vec<Leg>) -> Track {
        let mut at = vec![0.0];
        for w in legs.windows(2) {
            let d = Vec3::from(w[0].pos).distance(Vec3::from(w[1].pos));
            // speed changes evenly over the way, so the mean of the two serves
            at.push(at[at.len() - 1] + d / ((w[0].speed + w[1].speed) * 0.5).max(0.05));
        }
        Track { legs, at }
    }
    pub fn duration(&self) -> f32 {
        *self.at.last().unwrap_or(&0.0)
    }
    pub fn end(&self) -> Vec3 {
        self.legs.last().map_or(Vec3::ZERO, |l| Vec3::from(l.pos))
    }
    fn point(&self, t: f32) -> (Vec3, f32, &'static str) {
        let t = t.clamp(0.0, self.duration());
        let i = self.at.partition_point(|x| *x <= t).clamp(1, self.at.len().max(2) - 1) - 1;
        let Some((a, b)) = self.legs.get(i).zip(self.legs.get(i + 1)) else { return (self.end(), 0.0, "") };
        let (t0, t1) = (self.at[i], self.at[i + 1]);
        let k = (t - t0) / (t1 - t0).max(1e-3);
        // distance under a constant change of speed
        let v = a.speed + (b.speed - a.speed) * k;
        let s = k * (a.speed + v) / (a.speed + b.speed).max(1e-3);
        (Vec3::from(a.pos).lerp(Vec3::from(b.pos), s.clamp(0.0, 1.0)), v, a.phase)
    }
    /// Where it is `t` seconds in. Heading and climb are taken over a stretch round the point, so corners are flown
    /// as turns.
    pub fn pose(&self, t: f32) -> Pose {
        let (pos, speed, phase) = self.point(t);
        let e = (if speed > 20.0 { 2.5f32 } else { 14.0 / speed.max(1.0) }).min(6.0);
        let (a, b) = (self.point(t - e).0, self.point(t + e).0);
        // (the mean of the three keeps the path from having corners)
        let pos = if speed > 20.0 && t > e && t < self.duration() - e { pos.lerp((a + b) * 0.5, 0.5) } else { pos };
        let d = b - a;
        let flat = Vec2::new(d.x, d.z);
        let heading = if flat.length() > 0.02 { compass(flat) } else { self.last_heading() };
        let climb = d.y.atan2(flat.length().max(0.01)).to_degrees();
        let (h0, h1) = (pos - a, b - pos);
        let turn = Vec2::new(h0.x, h0.z).angle_to(Vec2::new(h1.x, h1.z));
        let bank = if speed > 20.0 && turn.is_finite() { (turn / e * speed / 9.81).atan().to_degrees().clamp(-32.0, 32.0) } else { 0.0 };
        Pose { pos, heading, climb, bank, speed, phase }
    }
    fn last_heading(&self) -> f32 {
        self.legs.windows(2).rev().map(|w| Vec3::from(w[1].pos) - Vec3::from(w[0].pos)).find(|d| d.length() > 0.5).map_or(0.0, |d| compass(Vec2::new(d.x, d.z)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architect::{airport, Library, sites::SiteOptions, terrain::Flat, Profile};

    fn field(size: &str, year: i32) -> Facility {
        let rs = Library::get().resolve(&Profile { year, technology: super::super::epoch::tech_of(year), ..Default::default() }).unwrap();
        let g = Flat { h: 60.0, water: 40.0 };
        let opt = SiteOptions { seed: 3, plan: "t".into(), size: size.into(), population: 200_000, town: "Ashford".into(), ..Default::default() };
        airport::plan(&g, &rs, &opt, Vec2::ZERO, heading_dir(80.0), 1.0).facility.unwrap()
    }

    #[test]
    fn landing_comes_down_the_slope_and_stops_on_the_runway() {
        for (size, year, model) in [("field", 1925, "biplane"), ("airstrip", 1965, "light"), ("regional", 1998, "narrow"), ("international", 2024, "wide")] {
            let f = field(size, year);
            let (r, h) = (&f.runways[0], handling(model));
            for end in 0..2 {
                let t = Track::new(approach(r, end, &h, 6000.0));
                let (a, b, d) = ends(r, end);
                let mut last = f32::MAX;
                for i in 0..=400 {
                    let p = t.pose(t.duration() * i as f32 / 400.0);
                    assert!(p.pos.y <= last + 0.6, "{size}: it climbs on the approach");
                    last = p.pos.y;
                    let off = (Vec2::new(p.pos.x - a.x, p.pos.z - a.z)).perp_dot(d).abs();
                    assert!(off < 1.0, "{size}: {off} m off the centre line");
                }
                let e = t.end();
                assert!((e.x - a.x) * d.x + (e.z - a.z) * d.y < r.length_m, "{size}: it runs off the end");
                assert!((e.y - a.y).abs() < 3.0 + (a.y - b.y).abs());
            }
        }
    }

    #[test]
    fn every_stand_is_reached_from_the_runway_and_left_again() {
        for (size, year) in [("regional", 1998), ("international", 2024), ("airstrip", 1965)] {
            let f = field(size, year);
            let (r, h) = (&f.runways[0], handling("narrow"));
            for s in &f.stands {
                let stop = Vec3::from(approach(r, 0, &h, 3000.0).last().unwrap().pos);
                let way = taxi_in(&f, stop, s, &h);
                let e = Vec3::from(way.last().unwrap().pos);
                assert!(e.distance(Vec3::from(s.pos)) < 0.5, "{size} stand {}", s.id);
                // never across the grass: every point is on a taxiway, a runway or the lead-in
                for p in &way {
                    let p = Vec2::new(p.pos[0], p.pos[2]);
                    let near = f.taxiways.iter().flat_map(|w| w.points.windows(2)).map(|w| super::super::geom::dist_point_seg(p, w[0].into(), w[1].into()).0).fold(f32::MAX, f32::min);
                    let lead = p.distance(Vec2::new(s.pos[0], s.pos[2]));
                    assert!(near < 26.0 || lead < 140.0, "{size} stand {}: {near:.0} m from any taxiway", s.id);
                }
                let (push, out) = taxi_out(&f, s, r, 0, &h);
                assert!(push.len() > 1 && out.len() > 1);
                let e = Vec3::from(out.last().unwrap().pos);
                assert!(e.distance(Vec3::from(r.a)) < 5.0, "{size}: stand {} does not reach the runway", s.id);
            }
        }
    }

    #[test]
    fn the_circuit_closes_on_the_runway() {
        let f = field("airstrip", 1965);
        let l = circuit(&f, &f.runways[0], 0, &handling("light"));
        let phases: Vec<&str> = l.iter().map(|x| x.phase).collect();
        for p in ["takeoff roll", "upwind", "crosswind", "downwind", "base", "final", "rollout"] {
            assert!(phases.contains(&p), "no {p}");
        }
        assert!(Vec3::from(l[0].pos).distance(Vec3::from(f.runways[0].a)) < 60.0);
        assert!(l.iter().all(|x| x.pos[1] > 59.0));
    }
}
