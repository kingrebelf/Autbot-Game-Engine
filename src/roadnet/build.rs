//! From road centrelines to a topology: junction nodes where roads meet, touch or cross, and road segments
//! between them. Everything else (lanes, connectors, signals...) is derived from this by `edit::rebuild`.

use super::class::RoadInput;
use super::geom::{self, xz};
use super::*;
use glam::{Vec2, Vec3};
use std::collections::{BTreeMap, HashMap};

/// A centreline ready to be cut at junctions.
struct Source {
    pts: Vec<Vec3>,
    s: Vec<f32>,
    len: f32,
    profile: Profile,
    spans: Vec<Span>,
    name: String,
    surface: String,
    source: String,
    year: Option<i32>,
    ease: [f32; 2],
    hw: f32,
}

struct Cand {
    pos: Vec3,
    /// (source, s along it, an interior point of a road that goes on through)
    refs: Vec<(usize, f32, bool)>,
    r: f32,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct BuildReport {
    pub inputs: usize,
    pub skipped: Vec<String>,
    pub crossings_found: usize,
    pub grade_separated: usize,
    pub t_junctions: usize,
    pub duplicates_dropped: usize,
    pub ms: f32,
}

fn find(p: &mut [usize], i: usize) -> usize {
    let mut r = i;
    while p[r] != r {
        p[r] = p[p[r]];
        r = p[r];
    }
    r
}

impl RoadNetwork {
    /// Build a whole network from centrelines. `ground` gives heights for 2D points.
    pub fn from_inputs(inputs: &[RoadInput], config: Config, ground: &dyn Fn(f32, f32) -> f32) -> (RoadNetwork, BuildReport) {
        let t0 = std::time::Instant::now();
        let mut net = RoadNetwork { config, ..Default::default() };
        let mut rep = BuildReport { inputs: inputs.len(), ..Default::default() };
        let lh = net.config.left_hand;
        let mut src: Vec<Source> = vec![];
        for (k, inp) in inputs.iter().enumerate() {
            let pts = inp.pts(ground);
            if pts.len() < 2 || geom::length(&pts) < 2.0 {
                rep.skipped.push(format!("road {k} ({}): fewer than 2 points or shorter than 2 m", inp.name));
                continue;
            }
            if inp.class.as_deref().map(|c| c.contains("rail")).unwrap_or(false) {
                rep.skipped.push(format!("road {k} ({}): rail is not a road", inp.name));
                continue;
            }
            let pts = geom::densify(&pts, 6.0);
            let s = geom::cumulative(&pts);
            let len = *s.last().unwrap();
            let profile = inp.profile(net.config.parking && inp.year.is_none_or(|y| y >= PARKING_FROM));
            let mut spans = vec![];
            for b in &inp.bridges {
                spans.push(Span { kind: StructureKind::Bridge, s0: b[0].max(0.0), s1: b[1].min(len) });
            }
            for b in &inp.tunnels {
                spans.push(Span { kind: StructureKind::Tunnel, s0: b[0].max(0.0), s1: b[1].min(len) });
            }
            spans.retain(|s| s.s1 > s.s0);
            let hw = profile.half_width(lh);
            src.push(Source { pts, s, len, profile, spans, name: if inp.name.is_empty() { format!("road {k}") } else { inp.name.clone() }, surface: inp.surface.clone().unwrap_or_else(|| "asphalt".into()), source: if inp.source.is_empty() { "tool".into() } else { inp.source.clone() }, year: inp.year, ease: inp.ease, hw });
        }
        // ---- candidate nodes
        let mut cands: Vec<Cand> = vec![];
        for (i, r) in src.iter().enumerate() {
            let rr = (r.hw * 0.6).clamp(2.0, 8.0);
            cands.push(Cand { pos: r.pts[0], refs: vec![(i, 0.0, false)], r: rr });
            cands.push(Cand { pos: *r.pts.last().unwrap(), refs: vec![(i, r.len, false)], r: rr });
        }
        // segment buckets
        const CELL: f32 = 32.0;
        let key = |p: Vec2| ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32);
        // (walked in order: the same roads give the same network every time)
        let mut buckets: BTreeMap<(i32, i32), Vec<(usize, usize)>> = BTreeMap::new();
        for (i, r) in src.iter().enumerate() {
            for k in 0..r.pts.len() - 1 {
                let (a, b) = (xz(r.pts[k]), xz(r.pts[k + 1]));
                let (lo, hi) = (a.min(b), a.max(b));
                let (k0, k1) = (key(lo), key(hi));
                for x in k0.0..=k1.0 {
                    for z in k0.1..=k1.1 {
                        buckets.entry((x, z)).or_default().push((i, k));
                    }
                }
            }
        }
        let on_structure = |r: &Source, s: f32| r.spans.iter().any(|sp| s >= sp.s0 - 2.0 && s <= sp.s1 + 2.0);
        // crossings in the middle of two roads
        let mut seen = std::collections::HashSet::new();
        for list in buckets.values() {
            for (x, &(i, ki)) in list.iter().enumerate() {
                for &(j, kj) in &list[x + 1..] {
                    if i == j && (ki as i64 - kj as i64).abs() <= 1 {
                        continue;
                    }
                    let (i, ki, j, kj) = if (i, ki) < (j, kj) { (i, ki, j, kj) } else { (j, kj, i, ki) };
                    if !seen.insert((i, ki, j, kj)) {
                        continue;
                    }
                    let (ri, rj) = (&src[i], &src[j]);
                    let Some((_, t, u)) = geom::seg_hit(xz(ri.pts[ki]), xz(ri.pts[ki + 1]), xz(rj.pts[kj]), xz(rj.pts[kj + 1])) else { continue };
                    let si = ri.s[ki] + (ri.s[ki + 1] - ri.s[ki]) * t;
                    let sj = rj.s[kj] + (rj.s[kj + 1] - rj.s[kj]) * u;
                    // crossings near an end are T junctions, found below
                    if si < 1.0 || si > ri.len - 1.0 || sj < 1.0 || sj > rj.len - 1.0 {
                        continue;
                    }
                    let pi = ri.pts[ki].lerp(ri.pts[ki + 1], t);
                    let pj = rj.pts[kj].lerp(rj.pts[kj + 1], u);
                    if on_structure(ri, si) || on_structure(rj, sj) || (pi.y - pj.y).abs() > 3.5 {
                        rep.grade_separated += 1;
                        continue;
                    }
                    rep.crossings_found += 1;
                    let rr = (ri.hw.max(rj.hw) * 0.6).clamp(2.0, 8.0);
                    cands.push(Cand { pos: (pi + pj) * 0.5, refs: vec![(i, si, true), (j, sj, true)], r: rr });
                }
            }
        }
        // ends that land on another road: T junctions
        let n_ends = src.len() * 2;
        for c in 0..n_ends {
            let (i, s_end, _) = cands[c].refs[0];
            let e = cands[c].pos;
            let k0 = key(xz(e));
            // (the nearest point of each road round it: not where the last but one piece of a road stops, or two roads that
            // meet end to end would be cut a few metres before their joint)
            let mut near: BTreeMap<usize, (f32, f32, Vec3)> = BTreeMap::new();
            for dx in -1..=1 {
                for dz in -1..=1 {
                    for &(j, kj) in buckets.get(&(k0.0 + dx, k0.1 + dz)).into_iter().flatten() {
                        if j == i {
                            continue;
                        }
                        let rj = &src[j];
                        let tol = (rj.hw * 0.6).max(2.0).max(src[i].hw * 0.3);
                        let (a, b) = (rj.pts[kj], rj.pts[kj + 1]);
                        let ab = xz(b - a);
                        let l2 = ab.length_squared();
                        let t = if l2 < 1e-9 { 0.0 } else { ((xz(e) - xz(a)).dot(ab) / l2).clamp(0.0, 1.0) };
                        let q = a.lerp(b, t);
                        let d = xz(q).distance(xz(e));
                        if d > tol || (q.y - e.y).abs() > 3.5 {
                            continue;
                        }
                        let sj = rj.s[kj] + (rj.s[kj + 1] - rj.s[kj]) * t;
                        if near.get(&j).is_none_or(|n| d < n.1) {
                            near.insert(j, (sj, d, q));
                        }
                    }
                }
            }
            // (two streets that start at one point of a third meet there anyway: what counts is the third)
            let inside = near.into_iter().filter(|&(j, (sj, ..))| sj > 1.0 && sj < src[j].len - 1.0);
            let best = inside.map(|(j, (sj, d, q))| (j, sj, d, q)).min_by(|a, b| a.2.total_cmp(&b.2));
            if let Some((j, sj, _, q)) = best {
                let rj = &src[j];
                if !on_structure(rj, sj) {
                    rep.t_junctions += 1;
                    cands[c].refs.push((j, sj, true));
                    cands[c].pos = q;
                    let _ = s_end;
                }
            }
        }
        // ---- cluster the candidates
        let n = cands.len();
        let mut parent: Vec<usize> = (0..n).collect();
        let mut cb: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (k, c) in cands.iter().enumerate() {
            cb.entry(key(xz(c.pos))).or_default().push(k);
        }
        for k in 0..n {
            let kk = key(xz(cands[k].pos));
            for dx in -1..=1 {
                for dz in -1..=1 {
                    for &m in cb.get(&(kk.0 + dx, kk.1 + dz)).into_iter().flatten() {
                        if m <= k {
                            continue;
                        }
                        let r = cands[k].r.max(cands[m].r);
                        if xz(cands[k].pos).distance(xz(cands[m].pos)) < r && (cands[k].pos.y - cands[m].pos.y).abs() < 3.5 {
                            let (a, b) = (find(&mut parent, k), find(&mut parent, m));
                            if a != b {
                                parent[a] = b;
                            }
                        }
                    }
                }
            }
        }
        let mut cluster_node: HashMap<usize, u32> = HashMap::new();
        let mut node_pts: Vec<(Vec3, f32, Vec3, f32)> = vec![]; // (sum, count, sum of interior points, count)
        let mut road_nodes: Vec<Vec<(f32, u32)>> = vec![vec![]; src.len()];
        for k in 0..n {
            let root = find(&mut parent, k);
            let id = *cluster_node.entry(root).or_insert_with(|| {
                node_pts.push((Vec3::ZERO, 0.0, Vec3::ZERO, 0.0));
                (node_pts.len() - 1) as u32
            });
            let c = &cands[k];
            let np = &mut node_pts[id as usize];
            np.0 += c.pos;
            np.1 += 1.0;
            if c.refs.iter().any(|r| r.2) {
                np.2 += c.pos;
                np.3 += 1.0;
            }
            for &(i, s, _) in &c.refs {
                road_nodes[i].push((s, id));
            }
        }
        for (k, np) in node_pts.iter().enumerate() {
            let pos = if np.3 > 0.0 { np.2 / np.3 } else { np.0 / np.1 };
            net.junctions.push(Some(Junction { id: JunctionId(k as u32), pos, control_override: None, signal_config: None, kind: None, control: None, legs: vec![], polygon: vec![], connectors: vec![], crossings: vec![], signal: None, banned: vec![], corners: vec![] }));
        }
        // ---- cut the roads into segments between nodes
        let mut pieces: Vec<Road> = vec![];
        for (i, r) in src.iter().enumerate() {
            let mut list = std::mem::take(&mut road_nodes[i]);
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            // one node once: where a node is listed at several places close together keep the first
            let mut cuts: Vec<(f32, u32)> = vec![];
            for (s, id) in list {
                if let Some(last) = cuts.last()
                    && (last.1 == id && s - last.0 < 30.0 || s - last.0 < 0.5) {
                        if last.1 != id && s >= r.len - 0.01 {
                            // the end itself wins over a node just before it
                            cuts.pop();
                            cuts.push((s, id));
                        }
                        continue;
                    }
                cuts.push((s, id));
            }
            for w in cuts.windows(2) {
                let ((s0, a), (s1, b)) = (w[0], w[1]);
                if s1 - s0 < 1.0 || (a == b && s1 - s0 < 20.0) {
                    continue;
                }
                let mut pts = geom::slice(&r.pts, s0, s1);
                let (pa, pb) = (net.junctions[a as usize].as_ref().unwrap().pos, net.junctions[b as usize].as_ref().unwrap().pos);
                // snap the ends onto the nodes (plan); heights blend to the node's
                let last = pts.len() - 1;
                pts[0] = pa;
                pts[last] = pb;
                let spans = r.spans.iter().filter(|sp| sp.s1 > s0 && sp.s0 < s1).map(|sp| Span { kind: sp.kind, s0: (sp.s0 - s0).max(0.0), s1: (sp.s1 - s0).min(s1 - s0) }).collect();
                pieces.push(Road { id: RoadId(0), name: r.name.clone(), profile: r.profile.clone(), a: JunctionId(a), b: JunctionId(b), centre: pts, structures: spans, source: r.source.clone(), surface: r.surface.clone(), year: r.year, ease: [if s0 < 1.0 { r.ease[0] } else { 0.0 }, if s1 > r.len - 1.0 { r.ease[1] } else { 0.0 }], length: 0.0, trim: [0.0; 2], lanes: vec![], sidewalks: vec![], crossings: vec![], parking: vec![] });
            }
        }
        // overlapping duplicates (an organic street that reuses an older one): keep the higher class
        let mut keep = vec![true; pieces.len()];
        let mut by_pair: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
        for (k, p) in pieces.iter().enumerate() {
            by_pair.entry((p.a.0.min(p.b.0), p.a.0.max(p.b.0))).or_default().push(k);
        }
        for list in by_pair.values() {
            for x in 0..list.len() {
                for y in x + 1..list.len() {
                    let (p, q) = (&pieces[list[x]], &pieces[list[y]]);
                    let (lp, lq) = (geom::length(&p.centre), geom::length(&q.centre));
                    let mid = geom::at(&p.centre, lp * 0.5).0;
                    if (lp - lq).abs() < 0.15 * lp.max(lq) && geom::project(&q.centre, xz(mid)).0 < 4.0 {
                        let drop = if p.profile.rank >= q.profile.rank { list[y] } else { list[x] };
                        if keep[drop] {
                            keep[drop] = false;
                            rep.duplicates_dropped += 1;
                        }
                    }
                }
            }
        }
        for (k, mut p) in pieces.into_iter().enumerate() {
            if !keep[k] {
                continue;
            }
            p.id = RoadId(net.roads.len() as u32);
            net.roads.push(Some(p));
        }
        // nodes nothing uses
        let mut used = vec![false; net.junctions.len()];
        for r in net.roads_iter() {
            used[r.a.0 as usize] = true;
            used[r.b.0 as usize] = true;
        }
        for (k, u) in used.iter().enumerate() {
            if !u {
                net.junctions[k] = None;
            }
        }
        let all: Vec<JunctionId> = net.junctions_iter().map(|j| j.id).collect();
        net.rebuild(&all);
        rep.ms = t0.elapsed().as_secs_f32() * 1000.0;
        (net, rep)
    }

    /// Roads meeting at a junction.
    pub fn roads_at(&self, j: JunctionId) -> Vec<RoadId> {
        self.roads_iter().filter(|r| r.a == j || r.b == j).map(|r| r.id).collect()
    }

    /// Junction-to-roads index for the whole network.
    pub fn incidence(&self) -> HashMap<JunctionId, Vec<RoadId>> {
        let mut m: HashMap<JunctionId, Vec<RoadId>> = HashMap::new();
        for r in self.roads_iter() {
            m.entry(r.a).or_default().push(r.id);
            if r.b != r.a {
                m.entry(r.b).or_default().push(r.id);
            }
        }
        m
    }
}
