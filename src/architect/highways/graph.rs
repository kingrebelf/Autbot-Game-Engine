//! Which places are joined, how much moves between them, and what kind of road that makes.
//!
//! Real networks sit between a tree (cheap to build, long to travel) and a full mesh. A proximity graph (the
//! beta skeleton) gives that shape: two places are linked when no third lies between them. Then the trips each pair of
//! places makes, by a gravity model, are sent along their quickest ways, the busy links are improved and draw more,
//! and links nobody needs are dropped. What a link then carries decides what it is built as, so a motorway appears
//! between two cities and a farm track ends at a farm, in any era's own terms.

use super::Rules;
use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Where a road may leave a place.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Exit {
    pub p: [f32; 2],
    /// outward
    pub dir: [f32; 2],
    /// height of the road there; None = the ground
    pub y: Option<f32>,
    pub width_m: f32,
    /// trucks a day through it (a port's or a factory's gate)
    pub freight: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Place {
    pub name: String,
    pub pos: [f32; 2],
    pub population: f32,
    pub radius_m: f32,
    pub era: String,
    pub region: String,
    pub wealth: String,
    pub exits: Vec<Exit>,
    /// trucks a day in and out
    pub freight: f32,
    /// circles roads keep out of, besides the place itself: [x, z, radius]
    pub keep_clear: Vec<[f32; 3]>,
    /// the ground of a place of several parts (a city's districts and the roads between them): [x, z, radius]; without
    /// any it is the circle round `pos`
    pub parts: Vec<[f32; 3]>,
    /// the heart of a place of several parts: the middle of its highest-built quarter
    pub heart: Option<[f32; 2]>,
    /// older towns that have become quarters of this one
    pub quarters: Vec<String>,
}

impl Place {
    pub fn p(&self) -> Vec2 {
        Vec2::from(self.pos)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Link {
    pub a: usize,
    pub b: usize,
    pub length_m: f32,
    /// vehicles a day
    pub traffic: f32,
    /// of them trucks
    pub freight: f32,
    pub kind: String,
}

/// Trips a day between two places.
pub fn trips(r: &Rules, a: &Place, b: &Place, dist: f32) -> f32 {
    let t = &r.traffic;
    // a place in a game stands for one about ten times its size: its roads are those of the place it stands for
    let w = |p: &Place| (p.population.max(5.0) * 10.0) as f64;
    let k = (w(a) * w(b)).powf(t.exponent as f64 * 0.5 + 0.12) as f32;
    let near = 1.0 / (1.0 + (dist / 1000.0 / t.half_km.max(1.0)).powi(2));
    t.per_person * 0.1 * k * near
}

/// Links of the beta skeleton (beta >= 1: lune-based; below 1: circles, denser), plus each place's nearest.
pub fn proximity(p: &[Vec2], beta: f32, nearest: usize) -> Vec<(usize, usize)> {
    let n = p.len();
    let mut out = vec![];
    let beta = beta.clamp(0.5, 2.0);
    for i in 0..n {
        for j in i + 1..n {
            let d = p[i].distance(p[j]);
            let blocked = (0..n).any(|k| {
                if k == i || k == j {
                    return false;
                }
                if beta >= 1.0 {
                    let c1 = p[i] * (1.0 - beta * 0.5) + p[j] * (beta * 0.5);
                    let c2 = p[j] * (1.0 - beta * 0.5) + p[i] * (beta * 0.5);
                    p[k].distance(c1).max(p[k].distance(c2)) < beta * d * 0.5 - 0.01
                } else {
                    // the angle at which k sees the pair: wider than asin(beta) from behind means it lies between
                    let (u, v) = ((p[i] - p[k]).normalize_or_zero(), (p[j] - p[k]).normalize_or_zero());
                    u.dot(v) < -(1.0 - beta * beta).sqrt()
                }
            });
            if !blocked {
                out.push((i, j));
            }
        }
    }
    for i in 0..n {
        let mut o: Vec<usize> = (0..n).filter(|j| *j != i).collect();
        o.sort_by(|a, b| p[i].distance(p[*a]).total_cmp(&p[i].distance(p[*b])));
        for j in o.into_iter().take(nearest) {
            let e = (i.min(j), i.max(j));
            if !out.contains(&e) {
                out.push(e);
            }
        }
    }
    out
}

/// Quickest ways from one place over links with these costs: (cost, link that leads there).
fn ways(n: usize, links: &[Link], cost: &[f32], from: usize) -> Vec<(f32, usize)> {
    let mut d = vec![(f32::MAX, usize::MAX); n];
    let mut done = vec![false; n];
    d[from].0 = 0.0;
    for _ in 0..n {
        let Some(u) = (0..n).filter(|u| !done[*u] && d[*u].0 < f32::MAX).min_by(|a, b| d[*a].0.total_cmp(&d[*b].0)) else { break };
        done[u] = true;
        for (k, l) in links.iter().enumerate() {
            if cost[k] == f32::MAX {
                continue;
            }
            let v = if l.a == u { l.b } else if l.b == u { l.a } else { continue };
            let c = d[u].0 + cost[k];
            if c < d[v].0 {
                d[v] = (c, k);
            }
        }
    }
    d
}

/// Load the links with every pair's trips, drop those not worth building, and say what each is built as.
/// `cost[k]` is what link k costs to travel (metres of easy road; `f32::MAX`: cannot be built).
pub fn load(places: &[Place], links: &[Link], cost: &[f32], r: &Rules) -> Vec<Link> {
    let n = places.len();
    let mut links: Vec<Link> = links.to_vec();
    let mut cost = cost.to_vec();
    let reach = |links: &[Link], cost: &[f32]| (0..n).map(|i| ways(n, links, cost, i)).collect::<Vec<_>>();
    // links that only shorten a trip a little, and are not a short hop, go: the longest first
    let mut order: Vec<usize> = (0..links.len()).filter(|k| cost[*k] < f32::MAX).collect();
    order.sort_by(|a, b| cost[*b].total_cmp(&cost[*a]));
    for k in order {
        let c = cost[k];
        cost[k] = f32::MAX;
        let around = ways(n, &links, &cost, links[k].a)[links[k].b].0;
        if around > c * r.network.max_detour.max(1.01) {
            cost[k] = c;
        }
    }
    let assign = |links: &mut [Link], cost: &[f32]| {
        for l in links.iter_mut() {
            (l.traffic, l.freight) = (0.0, 0.0);
        }
        let all = reach(links, cost);
        for i in 0..n {
            // freight goes to the biggest place within reach, a little of it to the others
            let hub = (0..n).filter(|j| *j != i && all[i][*j].0 < f32::MAX).max_by(|a, b| {
                let v = |j: usize| (places[j].population + 300.0) / (3000.0 + all[i][j].0);
                v(*a).total_cmp(&v(*b))
            });
            for j in 0..n {
                if j == i || all[i][j].0 == f32::MAX {
                    continue;
                }
                let mut t = if j > i { trips(r, &places[i], &places[j], all[i][j].0) } else { 0.0 };
                let mut f = 0.0;
                if places[i].freight > 0.0 {
                    f = places[i].freight * if n < 3 { 1.0 } else if hub == Some(j) { 0.7 } else { 0.3 / (n - 2) as f32 };
                }
                if t + f <= 0.0 {
                    continue;
                }
                // a truck takes the room of two and a half cars
                t += f * 2.5;
                let mut v = j;
                while v != i {
                    let k = all[i][v].1;
                    links[k].traffic += t;
                    links[k].freight += f;
                    v = if links[k].a == v { links[k].b } else { links[k].a };
                }
            }
        }
    };
    // better roads draw traffic from worse ones: two rounds of that
    assign(&mut links, &cost);
    for _ in 0..2 {
        let top = links.iter().map(|l| l.traffic).fold(1.0, f32::max);
        let c2: Vec<f32> = links.iter().zip(&cost).map(|(l, c)| if *c == f32::MAX { *c } else { c * (1.0 - 0.4 * (l.traffic / top).sqrt()) }).collect();
        assign(&mut links, &c2);
    }
    let mut out: Vec<Link> = links.into_iter().zip(cost).filter(|(_, c)| *c < f32::MAX).map(|(l, _)| l).collect();
    for l in &mut out {
        l.traffic = l.traffic.max(r.traffic.min).round();
        l.freight = l.freight.round();
        l.kind = r.built_as(l.traffic).to_string();
        // trucks in numbers need two lanes each way whatever else is on the road
        if l.freight >= 3000.0 && r.kind(&l.kind).lanes < 4 {
            if let Some((_, k)) = r.era.ladder.iter().rev().find(|(_, k)| r.kind(k).lanes >= 4) {
                l.kind = k.clone();
            }
        }
    }
    out.sort_by(|a, b| b.traffic.total_cmp(&a.traffic));
    out
}
