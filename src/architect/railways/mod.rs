//! Railways: a double track from town to town with a station at each, and trains that run on it to a timetable.
//!
//! - `mod` (here): what the railway of a time is like, in which order it calls at the towns and where each station
//!   lies. The line between two stations is laid by the planner of the highways (`highways::plan::railway`): gentler
//!   grades, wider bends, over the roads or under their bridges, never across them on the level.
//! - `station`: the site of a station: platforms, building, footbridge, forecourt and the road to town.
//! - `track`: ballast, sleepers and rails as a mesh.
//! - `timetable`: where each train is at a time, worked out from the timetable alone: nothing drifts, nothing collides.
//! - `trains`: what a train is made up of. `running`: the trains near the player as entities. `agent`: the tools.

pub mod agent;
pub mod riding;
pub mod running;
pub mod station;
pub mod timetable;
pub mod track;
pub mod trains;

use super::geom;
use super::highways::plan::{self, Halt, Network, Way};
use super::highways::{route::Tiles, Kind, Rules};
use super::sites::Pad;
use super::terrain::Ground;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::rc::Rc;

/// From the middle of the line to the middle of each track, metres.
pub const TRACK: f32 = 2.0;
/// Top of the rails over the level the line is planned at (the top of its bed).
pub const RAIL_TOP: f32 = 0.46;
/// Room a station takes to each side of its middle along the line: half a platform and the crossover beyond it.
pub const HALF: f32 = 155.0;
/// Half the length of a platform.
pub const PLATFORM: f32 = 70.0;

/// A line gets a train for every so many kilometres.
pub const HEADWAY_KM: f32 = 7.0;

/// A stop of the line.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stop {
    /// the town it serves, and what the station is called
    pub town: String,
    pub name: String,
    /// the plan its site is kept under
    pub site: String,
    /// distance along the line of the middle of its platforms
    pub s: f32,
}

/// What a line needs to be run: its stops and how trains go on it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rail {
    pub stops: Vec<Stop>,
    pub speed_kmh: f32,
    /// trains keep to the left-hand track
    pub left: bool,
    pub trains: usize,
    pub year: i32,
    pub technology: f32,
    pub region: String,
    pub seed: u64,
    /// colours of the company, sRGB
    pub livery: Vec<[f32; 3]>,
    pub company: String,
    /// the planet it is on ("" = home)
    pub body: String,
}

/// What a railway of a technology level is built like.
pub fn kind(tech: f32) -> Kind {
    // speed, tightest bend, steepest grade
    let (v, r, g) = match tech {
        t if t < 5.8 => (70.0, 300.0, 2.0),
        t if t < 6.8 => (95.0, 420.0, 2.0),
        t if t < 8.2 => (120.0, 560.0, 2.2),
        _ => (160.0, 850.0, 2.6),
    };
    Kind {
        label: "Railway".into(),
        net: "rail".into(),
        rank: 9,
        lanes: 0,
        width_m: 9.6,
        speed_kmh: v,
        grade_pct: g,
        hairpin_m: r,
        separated: true,
        smooth_m: 180.0,
        grade_cost: 26.0,
        turn_cost: 60.0,
        wander: 0.05,
        wander_m: 3000.0,
        water_cost: 20.0,
        fill_m: 12.0,
        cut_m: 16.0,
        ..Default::default()
    }
}

/// A town the line may call at.
#[derive(Clone, Debug)]
pub struct Town {
    pub name: String,
    /// its middle; of a city its heart, which its station is to be near
    pub at: Vec2,
    pub people: f32,
    /// its ground: circles the line keeps out of
    pub parts: Vec<(Vec2, f32)>,
}

impl Town {
    /// How far a point lies outside it.
    fn gap(&self, p: Vec2) -> f32 {
        self.parts.iter().map(|(c, r)| p.distance(*c) - r).fold(f32::MAX, f32::min)
    }
}

/// The order in which one line calls at the towns: the shortest way through all of them that need not come back.
pub fn order(at: &[Vec2]) -> Vec<usize> {
    let n = at.len();
    let len = |o: &[usize]| o.windows(2).map(|w| at[w[0]].distance(at[w[1]])).sum::<f32>();
    let mut best: Vec<usize> = (0..n).collect();
    for first in 0..n {
        let mut o = vec![first];
        while o.len() < n {
            let l = at[*o.last().unwrap()];
            o.push((0..n).filter(|i| !o.contains(i)).min_by(|a, b| at[*a].distance(l).total_cmp(&at[*b].distance(l))).unwrap());
        }
        // turn stretches round while that makes it shorter
        let mut better = true;
        while better {
            better = false;
            for i in 0..n {
                for j in i + 1..n {
                    let mut t = o.clone();
                    t[i..=j].reverse();
                    if len(&t) + 0.1 < len(&o) {
                        o = t;
                        better = true;
                    }
                }
            }
        }
        if len(&o) < len(&best) {
            best = o;
        }
    }
    best
}

/// Places for a town's station, the best first. `toward`: where the line comes from and goes on to.
pub fn spots(g: &dyn Ground, t: &Town, towns: &[Town], toward: [Option<Vec2>; 2], roads: &[Way], keep: &[(Vec2, f32)]) -> Vec<(f32, Halt)> {
    let mut out: Vec<(f32, Halt)> = vec![];
    let go = [toward[0].map(|p| (t.at - p).normalize_or(Vec2::X)), toward[1].map(|p| (p - t.at).normalize_or(Vec2::X))];
    let lines: Vec<(Vec<Vec2>, f32, Vec2, Vec2)> = roads
        .iter()
        .map(|w| {
            let xz = w.xz();
            let (lo, hi) = super::junctions::bounds(&xz);
            (xz, w.width_m * 0.5, lo, hi)
        })
        .collect();
    let round = t.parts.iter().map(|(c, r)| c.distance(t.at) + r).fold(50.0, f32::max);
    // (a city of many parts reaches far: there are many places along it, and those near its heart are the best)
    let shifts = (round / 500.0).ceil().clamp(2.0, 12.0) as i32;
    let far = |p: Vec2| if t.parts.len() > 1 { p.distance(t.at) * 0.15 } else { 0.0 };
    for i in 0..36 {
        let dir = Vec2::from_angle(i as f32 / 36.0 * std::f32::consts::TAU);
        // it must run on from where it came
        let turn: f32 = go.iter().flatten().map(|d| 1.0 - d.dot(dir)).sum::<f32>();
        if go.iter().flatten().any(|d| d.dot(dir) < 0.25) {
            continue;
        }
        let across = Vec2::new(-dir.y, dir.x);
        for side in [-1.0f32, 1.0] {
            for shift in (-shifts..=shifts).map(|k| k as f32 * 0.7 / shifts as f32) {
                // in from outside until it is as near the town as its forecourt allows
                let foot = t.at + dir * shift * round;
                let (near, mut d) = (75.0, round + 90.0);
                let gap = |d: f32| (-4..=4).map(|k| t.gap(foot + across * side * d + dir * HALF * 0.8 * k as f32 / 4.0)).fold(f32::MAX, f32::min);
                while d > 0.0 && gap(d - 15.0) > near {
                    d -= 15.0;
                }
                for more in [0.0, 60.0, 160.0] {
                    let p = foot + across * side * (d + more);
                    let own = t.gap(p);
                    let ends = [p - dir * HALF, p + dir * HALF];
                    // the box it takes, forecourt and all
                    let box_: Vec<Vec2> = (-5..=5).flat_map(|k| [-22.0, 0.0, 25.0, 60.0].map(|q| p + dir * HALF * k as f32 / 5.0 - across * side * q)).collect();
                    if towns.iter().any(|o| box_.iter().any(|q| o.gap(*q) < 4.0)) || keep.iter().any(|(c, r)| geom::dist_point_seg(*c, ends[0], ends[1]).0 < r + 30.0) {
                        continue;
                    }
                    let mut cost = own * 0.35 + turn * 260.0 + far(p);
                    // no road through it, and none so near its ends that the line could not climb over
                    let mut blocked = false;
                    for (xz, half, lo, hi) in &lines {
                        let far = HALF + 420.0;
                        if p.x + far < lo.x || p.y + far < lo.y || p.x - far > hi.x || p.y - far > hi.y {
                            continue;
                        }
                        for w in xz.windows(2) {
                            if geom::dist_point_seg(p, w[0], w[1]).0 > far {
                                continue;
                            }
                            let a = Vec2::new((w[0] - p).dot(dir), -(w[0] - p).dot(across) * side);
                            let b = Vec2::new((w[1] - p).dot(dir), -(w[1] - p).dot(across) * side);
                            // through the box?
                            let (x0, x1, y0, y1) = (a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y));
                            if x1 > -HALF - 10.0 && x0 < HALF + 10.0 && y1 > -22.0 - half && y0 < 58.0 + half {
                                blocked = true;
                            }
                            // across the way on?
                            if a.y.signum() != b.y.signum() {
                                let x = a.x + (b.x - a.x) * a.y / (a.y - b.y);
                                let room = x.abs() - HALF;
                                let last = x > 0.0 && toward[1].is_none() || x < 0.0 && toward[0].is_none();
                                if (0.0..150.0).contains(&room) && !last {
                                    blocked = true;
                                } else if room < 330.0 && !last {
                                    cost += 500.0 * (1.0 - room.max(0.0) / 330.0);
                                }
                            }
                        }
                        if blocked {
                            break;
                        }
                    }
                    if blocked {
                        continue;
                    }
                    let (mut lo, mut hi, mut sum, mut wet) = (f32::MAX, f32::MIN, 0.0, false);
                    for q in &box_ {
                        let (h, w) = g.height_water(q.x, q.y);
                        wet |= h < w + 1.0;
                        (lo, hi) = (lo.min(h), hi.max(h));
                        sum += h;
                    }
                    if wet || hi - lo > 26.0 {
                        continue;
                    }
                    cost += (hi - lo) * 22.0;
                    out.push((cost, Halt { p, dir, y: geom::r2(sum / box_.len() as f32) + 0.4, half: HALF }));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    // the next ones are to be other places, not the same a step further
    let apart = if t.parts.len() > 1 { 400.0 } else { 120.0 };
    let mut kept: Vec<(f32, Halt)> = vec![];
    for (c, h) in out {
        if kept.len() < 8 && kept.iter().all(|(_, k)| k.p.distance(h.p) > apart || k.dir.dot(h.dir) < 0.9) {
            kept.push((c, h));
        }
    }
    kept
}

/// A line as it was laid.
pub struct Laid {
    pub ways: Vec<Way>,
    pub halts: Vec<Halt>,
    /// which of the towns it calls at, in order
    pub towns: Vec<usize>,
    pub notes: Vec<String>,
}

/// Lay a line through the towns. One that cannot be reached is left out, with a note why.
#[allow(clippy::too_many_arguments)]
pub fn lay(g: &dyn Ground, towns: &[Town], roads: &[Way], keep: &[(Vec2, f32)], tech: f32, k: &Kind, r: &Rules, seed: u64) -> Result<Laid, String> {
    let mut notes = vec![];
    let mut call = order(&towns.iter().map(|t| t.at).collect::<Vec<_>>());
    // what one try found out holds for the next
    let tiles = Rc::new(Tiles::new(g, 14.0));
    let mut tried: HashMap<[u32; 8], Result<Vec<Way>, String>> = HashMap::new();
    loop {
        if call.len() < 2 {
            return Err(format!("no two towns could be joined by rail: {}", notes.join("; ")));
        }
        let n = call.len();
        let list: Vec<Vec<(f32, Halt)>> = (0..n)
            .map(|i| {
                let near = |j: Option<usize>| j.and_then(|j| call.get(j)).map(|t| towns[*t].at);
                spots(g, &towns[call[i]], towns, [near(i.checked_sub(1)), near(Some(i + 1))], roads, keep)
            })
            .collect();
        if let Some(i) = list.iter().position(|l| l.is_empty()) {
            notes.push(format!("{}: no level ground beside it for a station", towns[call[i]].name));
            call.remove(i);
            continue;
        }
        let shut: Vec<(Vec2, f32)> = towns.iter().flat_map(|t| t.parts.iter().map(|(c, r)| (*c, r + 12.0))).chain(keep.iter().map(|(c, r)| (*c, r + 25.0))).collect();
        // the best spot of each; where the way between two cannot be laid, one of them moves
        let mut pick = vec![0usize; n];
        let mut done: Vec<Option<Vec<Way>>> = vec![None; n - 1];
        let mut why = String::new();
        let mut tries = 0;
        let mut bad = None;
        let mut leg = 0;
        while leg < n - 1 {
            let two = [list[leg][pick[leg]].1, list[leg + 1][pick[leg + 1]].1];
            let key: [u32; 8] = std::array::from_fn(|i| { let h = &two[i / 4]; [h.p.x, h.p.y, h.dir.x, h.dir.y][i % 4].to_bits() });
            let way = tried.entry(key).or_insert_with(|| plan::railway(g, &tiles, roads, k, r, &shut, &two, seed + tries).map_err(|e| e.1)).clone();
            match way {
                Ok(w) => {
                    done[leg] = Some(w);
                    leg += 1;
                }
                Err(e) => {
                    log::debug!("railway {} at {:.0} to {} at {:.0}: {e}", towns[call[leg]].name, two[0].p, towns[call[leg + 1]].name, two[1].p);
                    why = e;
                    tries += 1;
                    let (a, b) = (pick[leg] + 1 < list[leg].len(), pick[leg + 1] + 1 < list[leg + 1].len());
                    if tries > 14 || !a && !b {
                        bad = Some(leg);
                        break;
                    }
                    // the one that has been moved less
                    if b && (!a || pick[leg + 1] <= pick[leg]) {
                        pick[leg + 1] += 1;
                    } else {
                        pick[leg] += 1;
                        // (the way before it led to its old place)
                        if leg > 0 {
                            leg -= 1;
                        }
                    }
                }
            }
        }
        if let Some(leg) = bad {
            // the smaller of the two is left out, unless it holds the line together
            let i = if towns[call[leg]].people < towns[call[leg + 1]].people { leg } else { leg + 1 };
            notes.push(format!("{}: the line could not be brought to it ({why})", towns[call[i]].name));
            call.remove(i);
            continue;
        }
        let mut ways: Vec<Way> = vec![];
        for (i, w) in done.into_iter().flatten().enumerate() {
            ways.extend(w.into_iter().skip(usize::from(i > 0)));
        }
        for (i, w) in ways.iter_mut().enumerate() {
            w.id = i;
            // (a railway does not wear like a road: this says what its sleepers are of)
            w.wear = f32::from(tech >= track::CONCRETE);
        }
        let halts = (0..n).map(|i| list[i][pick[i]].1).collect();
        return Ok(Laid { ways, halts, towns: call, notes });
    }
}

/// The middle of the line from end to end, at the height of its bed.
#[derive(Clone, Debug, Default)]
pub struct Path {
    pub pts: Vec<Vec3>,
    pub at: Vec<f32>,
}

impl Path {
    pub fn of(n: &Network) -> Path {
        let mut p = Path::default();
        for q in n.ways.iter().flat_map(|w| &w.points) {
            let q = Vec3::from(*q);
            match p.pts.last() {
                Some(l) if l.distance(q) < 0.05 => {}
                Some(l) => {
                    p.at.push(p.at.last().unwrap_or(&0.0) + l.distance(q));
                    p.pts.push(q);
                }
                None => {
                    p.pts.push(q);
                    p.at.push(0.0);
                }
            }
        }
        p
    }
    pub fn length(&self) -> f32 {
        self.at.last().copied().unwrap_or(0.0)
    }
    /// How far along it the point nearest to `p` lies.
    pub fn nearest(&self, p: Vec2) -> f32 {
        geom::dist_point_poly(p, &self.pts.iter().map(|q| Vec2::new(q.x, q.z)).collect::<Vec<_>>()).1
    }
    /// The point at a distance along it, `off` metres to the right of the way it runs.
    pub fn point(&self, s: f32, off: f32) -> Vec3 {
        let n = self.pts.len();
        if n < 2 {
            return self.pts.first().copied().unwrap_or(Vec3::ZERO);
        }
        let i = self.at.partition_point(|a| *a <= s).clamp(1, n - 1) - 1;
        let t = (s - self.at[i]) / (self.at[i + 1] - self.at[i]).max(1e-3);
        let dir = |i: usize| {
            let d = self.pts[(i + 1).min(n - 1)] - self.pts[i.saturating_sub(1)];
            Vec2::new(d.x, d.z).normalize_or(Vec2::X)
        };
        let d = dir(i).lerp(dir(i + 1), t.clamp(0.0, 1.0)).normalize_or(Vec2::X);
        self.pts[i].lerp(self.pts[i + 1], t) + Vec3::new(-d.y, 0.0, d.x) * off
    }
}

/// The level ground under a halt's tracks.
pub fn bed(h: &Halt) -> Pad {
    let (a, b) = (h.p - h.dir * (h.half + 6.0), h.p + h.dir * (h.half + 6.0));
    Pad { a: a.into(), b: b.into(), half: 11.0, ya: h.y - 0.15, yb: h.y - 0.15, ease: 14.0, bare: true }
}


#[cfg(test)]
mod tests;
