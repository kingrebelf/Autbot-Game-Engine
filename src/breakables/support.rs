//! What holds a building up: a graph of its parts, solved whenever one of them breaks.
//!
//! Parts are boxes in the building's own frame. Every part needs a path of load-bearing parts to the ground:
//! standing on one costs nothing, hanging off the side of one costs the distance it reaches out, and a part
//! reaching out further than its material carries falls. Each part's weight goes down that path; one that
//! carries more than it can bear gives way a moment later, which moves its load to its neighbours, so a
//! building weakened in one corner comes down in steps, from the bottom.
//!
//! A building stands when it is first looked at: that state sets what is normal for it. Reaches and loads up to
//! a safety margin over the intact building are always carried, so nothing falls before something breaks.

use super::material::PartKind;
use glam::DVec3;
use serde::{Deserialize, Serialize};
use std::collections::{BinaryHeap, HashMap};

#[derive(Clone, Debug)]
pub struct Part {
    pub id: u32,
    pub lo: DVec3,
    pub hi: DVec3,
    pub kind: PartKind,
    /// stands on the ground
    pub grounded: bool,
    /// kg
    pub mass: f64,
    /// how far its material carries sideways, m
    pub span: f64,
    /// compressive strength, Pa
    pub strength: f64,
}

/// What a part of this building may be asked to do (set from the intact building).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Limit {
    /// metres it may reach out from its support
    pub reach: f64,
    /// metres its middle may lie outside what it rests on
    pub over: f64,
    /// kg it may carry, its own weight included
    pub load: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bearing {
    /// None: nothing holds it up
    pub reach: Option<f64>,
    /// metres its middle lies outside the span of everything it rests on (a slab left on one wall)
    pub over: f64,
    /// kg it carries, its own weight included
    pub load: f64,
}

/// A reach nobody checks: the part floated in the intact building already.
const FREE: f64 = 1.0e8;

/// Margins over the intact building.
pub const REACH_MARGIN: f64 = 1.3;
pub const LOAD_MARGIN: f64 = 2.5;
const TOUCH: f64 = 0.13;

#[derive(Clone, Copy)]
enum Link {
    /// the second stands on the first
    Up,
    /// side by side; how far apart
    Side,
    /// the second hangs under the first
    Hang,
}

pub struct Graph {
    pub parts: Vec<Part>,
    /// neighbours of each part: (index, how the neighbour rests on this one, reach it costs the neighbour)
    links: Vec<Vec<(u32, Link, f64)>>,
}

fn gap(alo: f64, ahi: f64, blo: f64, bhi: f64) -> f64 {
    (blo - ahi).max(alo - bhi)
}

impl Graph {
    pub fn new(parts: Vec<Part>) -> Graph {
        const CELL: f64 = 3.0;
        let mut grid: HashMap<(i32, i32, i32), Vec<u32>> = HashMap::new();
        let cells = |p: &Part| {
            let a = ((p.lo - TOUCH) / CELL).floor();
            let b = ((p.hi + TOUCH) / CELL).floor();
            (a.as_ivec3(), b.as_ivec3().min(a.as_ivec3() + 60))
        };
        for (i, p) in parts.iter().enumerate() {
            let (a, b) = cells(p);
            for x in a.x..=b.x {
                for y in a.y..=b.y {
                    for z in a.z..=b.z {
                        grid.entry((x, y, z)).or_default().push(i as u32);
                    }
                }
            }
        }
        let mut links: Vec<Vec<(u32, Link, f64)>> = vec![vec![]; parts.len()];
        let mut near: Vec<u32> = vec![];
        for (i, p) in parts.iter().enumerate() {
            near.clear();
            let (a, b) = cells(p);
            for x in a.x..=b.x {
                for y in a.y..=b.y {
                    for z in a.z..=b.z {
                        near.extend(grid.get(&(x, y, z)).into_iter().flatten().filter(|j| **j != i as u32));
                    }
                }
            }
            near.sort_unstable();
            near.dedup();
            for &j in &near {
                let q = &parts[j as usize];
                let (gx, gy, gz) = (gap(p.lo.x, p.hi.x, q.lo.x, q.hi.x), gap(p.lo.y, p.hi.y, q.lo.y, q.hi.y), gap(p.lo.z, p.hi.z, q.lo.z, q.hi.z));
                if gx > TOUCH || gy > TOUCH || gz > TOUCH {
                    continue;
                }
                // from the middle of q to the nearest point of p, along the ground
                let c = (q.lo + q.hi) * 0.5;
                let d = DVec3::new((p.lo.x - c.x).max(c.x - p.hi.x).max(0.0), 0.0, (p.lo.z - c.z).max(c.z - p.hi.z).max(0.0)).length();
                let above = gy > -TOUCH && gx < -0.01 && gz < -0.01;
                let l = if above && q.lo.y >= p.hi.y - TOUCH {
                    // standing with its middle past the edge of what it stands on is reaching out too, but
                    // a slab on the wall along its edge is what walls are for
                    (Link::Up, if q.hi.y - q.lo.y > 0.6 { d * 0.5 } else { 0.0 })
                } else if above && q.hi.y <= p.lo.y + TOUCH {
                    (Link::Hang, 1.0 + d)
                } else {
                    (Link::Side, d.max(0.2))
                };
                links[i].push((j, l.0, l.1));
            }
        }
        Graph { parts, links }
    }

    /// Work out what holds each part up and what it carries. Parts in `gone` (by index) no longer exist.
    pub fn solve(&self, gone: &dyn Fn(usize) -> bool, limit: Option<&HashMap<u32, Limit>>) -> Vec<Bearing> {
        #[derive(PartialEq)]
        struct At(f64, u32, u32);
        impl Eq for At {}
        impl PartialOrd for At {
            fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
                Some(self.cmp(o))
            }
        }
        impl Ord for At {
            fn cmp(&self, o: &Self) -> std::cmp::Ordering {
                o.0.total_cmp(&self.0).then(o.1.cmp(&self.1)).then(o.2.cmp(&self.2))
            }
        }
        let n = self.parts.len();
        let mut reach = vec![f64::INFINITY; n];
        let mut done = vec![u32::MAX; n];
        let mut order: Vec<usize> = Vec::with_capacity(n);
        let mut heap = BinaryHeap::new();
        let mut seq = 0;
        for (i, p) in self.parts.iter().enumerate() {
            if p.grounded && !gone(i) {
                reach[i] = 0.0;
                heap.push(At(0.0, seq, i as u32));
                seq += 1;
            }
        }
        let max = |i: usize| limit.and_then(|l| l.get(&self.parts[i].id)).map_or(f64::INFINITY, |l| l.reach);
        while let Some(At(d, _, i)) = heap.pop() {
            let i = i as usize;
            if done[i] != u32::MAX {
                continue;
            }
            done[i] = order.len() as u32;
            order.push(i);
            if !self.parts[i].kind.bears() {
                continue;
            }
            for &(j, link, cost) in &self.links[i] {
                let j = j as usize;
                if done[j] != u32::MAX || gone(j) {
                    continue;
                }
                if matches!(link, Link::Hang) && self.parts[j].kind.bears() {
                    continue;
                }
                let r = d + cost;
                if r < reach[j] && r <= max(j) {
                    reach[j] = r;
                    seq += 1;
                    heap.push(At(r, seq, j as u32));
                }
            }
        }
        // weights go down the way they are held up, the last reached first
        let mut load: Vec<f64> = self.parts.iter().map(|p| p.mass).collect();
        let mut over = vec![0.0; n];
        for &i in order.iter().rev() {
            if self.parts[i].grounded {
                continue;
            }
            let held: Vec<(usize, f64, bool)> = self.links[i]
                .iter()
                .filter_map(|&(j, link, _)| {
                    // (links are kept from the supporter: what `j` is to `i` is the other way round)
                    let j = j as usize;
                    if done[j] >= done[i] || !self.parts[j].kind.bears() {
                        return None;
                    }
                    let (p, q) = (&self.parts[i], &self.parts[j]);
                    let over = ((p.hi.x.min(q.hi.x) - p.lo.x.max(q.lo.x)).max(0.05)) * ((p.hi.z.min(q.hi.z) - p.lo.z.max(q.lo.z)).max(0.05));
                    match link {
                        Link::Hang => Some((j, over, true)),
                        Link::Side => Some((j, 1.0, false)),
                        Link::Up => None,
                    }
                })
                .collect();
            // the box round everywhere it is held, against its middle
            let p = &self.parts[i];
            let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
            for h in &held {
                let q = &self.parts[h.0];
                let (a, b) = (p.lo.max(q.lo), p.hi.min(q.hi));
                lo = lo.min(a.min(b));
                hi = hi.max(a.max(b));
            }
            if !held.is_empty() {
                let c = (p.lo + p.hi) * 0.5;
                over[i] = DVec3::new((lo.x - c.x).max(c.x - hi.x).max(0.0), 0.0, (lo.z - c.z).max(c.z - hi.z).max(0.0)).length();
            }
            // what it stands on takes the weight; its neighbours only when it stands on nothing
            let stands = held.iter().any(|h| h.2);
            let sum: f64 = held.iter().filter(|h| h.2 == stands).map(|h| h.1).sum();
            if sum > 0.0 {
                let l = load[i];
                for h in held.iter().filter(|h| h.2 == stands) {
                    load[h.0] += l * h.1 / sum;
                }
            }
        }
        (0..n).map(|i| if done[i] == u32::MAX { Bearing { reach: None, over: 0.0, load: self.parts[i].mass } } else { Bearing { reach: Some(reach[i]), over: over[i], load: load[i] } }).collect()
    }

    /// The limits of an intact building: what each part does now, with a margin, and at least what its material can.
    pub fn limits(&self) -> HashMap<u32, Limit> {
        let b = self.solve(&|_| false, None);
        self.parts
            .iter()
            .zip(b)
            .map(|(p, b)| {
                let foot = (p.hi.x - p.lo.x) * (p.hi.z - p.lo.z);
                let by_strength = p.strength * foot / 9.81;
                (p.id, Limit { reach: b.reach.map_or(FREE * 10.0, |r| p.span.max(r * REACH_MARGIN + 0.1)), over: (p.span * 0.35).max(b.over * REACH_MARGIN + 0.1), load: (b.load * LOAD_MARGIN).max(by_strength.min(b.load * 6.0)) })
            })
            .collect()
    }
}

/// What gives way now: parts held up by nothing (lowest first), and parts carrying too much (most overloaded first).
pub struct Failing {
    pub loose: Vec<usize>,
    pub crushed: Vec<usize>,
}

pub fn failing(g: &Graph, gone: &dyn Fn(usize) -> bool, limits: &HashMap<u32, Limit>) -> Failing {
    let b = g.solve(gone, Some(limits));
    let mut loose = vec![];
    let mut crushed: Vec<(f64, usize)> = vec![];
    // a sign or a canopy the graph never found a support for stays while most of its building does
    let left = (0..b.len()).filter(|i| !gone(*i)).count();
    let ruin = left * 5 < limits.len() * 3;
    for (i, b) in b.iter().enumerate() {
        if gone(i) {
            continue;
        }
        let l = limits.get(&g.parts[i].id).copied().unwrap_or_else(|| {
            // (a part that came after the building was first looked at: what its material does)
            let p = &g.parts[i];
            Limit { reach: p.span, over: p.span * 0.35, load: f64::INFINITY }
        });
        match b.reach {
            None if l.reach > FREE && !ruin => {}
            None => loose.push(i),
            Some(_) if b.over > l.over && !g.parts[i].grounded => loose.push(i),
            Some(_) => {
                let max = l.load;
                if b.load > max && g.parts[i].kind != PartKind::Foundation {
                    crushed.push((b.load / max, i));
                }
            }
        }
    }
    loose.sort_by(|a, b| g.parts[*a].lo.y.total_cmp(&g.parts[*b].lo.y).then(a.cmp(b)));
    crushed.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    Failing { loose, crushed: crushed.into_iter().map(|x| x.1).collect() }
}
