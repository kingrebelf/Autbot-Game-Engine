//! The network validator: lanes that lead nowhere or cannot be reached, one-way dead ends, the strongly
//! connected parts of the lane graph, connectors with bad geometry, conflicting greens, overlapping parking.

use super::geom::{self, xz};
use super::*;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Report {
    pub ok: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub lanes: usize,
    /// lanes in the largest strongly connected part (any lane can reach any other)
    pub largest_component: usize,
    pub components: usize,
    pub dead_end_lanes: usize,
    pub unreachable_lanes: usize,
    pub bad_connectors: usize,
    pub signal_violations: usize,
    pub parking_overlaps: usize,
    pub walk_components: usize,
    /// ends of town streets without a turning place or a kerb round them, and roads of different width that go on from
    /// each other without narrowing
    pub open_ends: usize,
    pub width_steps: usize,
}

impl RoadNetwork {
    /// Strongly connected components of the lane graph (lanes joined by connectors and lane changes).
    pub fn lane_components(&self) -> Vec<Vec<LaneId>> {
        let ids: Vec<LaneId> = self.lanes_iter().map(|l| l.id).collect();
        let idx: HashMap<LaneId, usize> = ids.iter().enumerate().map(|(k, l)| (*l, k)).collect();
        let n = ids.len();
        let mut adj: Vec<Vec<usize>> = vec![vec![]; n];
        for l in self.lanes_iter() {
            let a = idx[&l.id];
            for c in &l.successors {
                if let Some(cc) = self.connector(*c)
                    && let Some(&b) = idx.get(&cc.to) {
                        adj[a].push(b);
                    }
            }
            for nb in [l.left, l.right].into_iter().flatten() {
                if let Some(&b) = idx.get(&nb) {
                    adj[a].push(b);
                }
            }
        }
        // iterative Tarjan
        let mut index = vec![usize::MAX; n];
        let mut low = vec![0; n];
        let mut on = vec![false; n];
        let mut stack = vec![];
        let mut comps = vec![];
        let mut counter = 0;
        for s in 0..n {
            if index[s] != usize::MAX {
                continue;
            }
            let mut call: Vec<(usize, usize)> = vec![(s, 0)];
            index[s] = counter;
            low[s] = counter;
            counter += 1;
            stack.push(s);
            on[s] = true;
            while let Some(&mut (v, ref mut i)) = call.last_mut() {
                if *i < adj[v].len() {
                    let w = adj[v][*i];
                    *i += 1;
                    if index[w] == usize::MAX {
                        index[w] = counter;
                        low[w] = counter;
                        counter += 1;
                        stack.push(w);
                        on[w] = true;
                        call.push((w, 0));
                    } else if on[w] {
                        low[v] = low[v].min(index[w]);
                    }
                } else {
                    call.pop();
                    if let Some(&(u, _)) = call.last() {
                        low[u] = low[u].min(low[v]);
                    }
                    if low[v] == index[v] {
                        let mut c = vec![];
                        while let Some(w) = stack.pop() {
                            on[w] = false;
                            c.push(ids[w]);
                            if w == v {
                                break;
                            }
                        }
                        comps.push(c);
                    }
                }
            }
        }
        comps.sort_by_key(|c| std::cmp::Reverse(c.len()));
        comps
    }

    /// Where the first few parts of the network are: a street of each and a point on it.
    fn places_of(&self, comps: &[Vec<LaneId>]) -> String {
        let mut out = String::new();
        for c in comps.iter().take(4) {
            let Some(l) = c.first().and_then(|id| self.lane(*id)) else { continue };
            let p = l.points[l.points.len() / 2];
            let name = self.road(RoadId(l.id.road)).map_or("", |r| &r.name);
            out += &format!("; {} by {name} at [{:.0}, {:.0}]", c.len(), p.x, p.z);
        }
        out
    }

    pub fn check(&self) -> Report {
        let mut rep = Report::default();
        for l in self.lanes_iter() {
            rep.lanes += 1;
            let dead_end_j = self.junction(l.to_junction).map(|j| j.kind == Some(JunctionKind::DeadEnd)).unwrap_or(false);
            if l.successors.is_empty() {
                rep.dead_end_lanes += 1;
                let r = self.road(RoadId(l.id.road)).unwrap();
                if dead_end_j && r.profile.oneway() {
                    rep.errors.push(format!("one-way road {} ({}) runs into a dead end", r.id.0, r.name));
                } else if !dead_end_j {
                    rep.errors.push(format!("lane {}:{} of {} has no way on at junction {}", l.id.road, l.id.lane, r.name, l.to_junction.0));
                }
            }
            if l.predecessors.is_empty() {
                let start_dead = self.junction(l.from_junction).map(|j| j.kind == Some(JunctionKind::DeadEnd)).unwrap_or(false);
                let r = self.road(RoadId(l.id.road)).unwrap();
                if !start_dead {
                    rep.unreachable_lanes += 1;
                    rep.errors.push(format!("lane {}:{} of {} cannot be entered at junction {}", l.id.road, l.id.lane, r.name, l.from_junction.0));
                } else if r.profile.oneway() {
                    rep.errors.push(format!("one-way road {} ({}) starts at a dead end", r.id.0, r.name));
                }
            }
            if l.length < 0.5 {
                rep.warnings.push(format!("lane {}:{} is only {:.1} m long (junctions too close)", l.id.road, l.id.lane, l.length));
            }
        }
        let comps = self.lane_components();
        rep.components = comps.len();
        rep.largest_component = comps.first().map(|c| c.len()).unwrap_or(0);
        if comps.len() > 1 {
            let small: usize = comps.iter().skip(1).map(|c| c.len()).sum();
            rep.warnings.push(format!("{} lanes are outside the largest strongly connected part ({} parts): from some of them you cannot get everywhere{}", small, comps.len(), self.places_of(&comps[1..])));
        }
        for j in self.junctions_iter() {
            let ends: Vec<(&Road, f32)> = j.legs.iter().filter_map(|l| self.road(l.road).map(|r| (r, r.ease[usize::from(l.at_b)]))).filter(|(r, _)| r.source.starts_with("architect:") && r.profile.vehicles && r.profile.marked).collect();
            match (j.kind, &ends[..]) {
                (Some(JunctionKind::DeadEnd), [(r, ease)]) if *ease < 0.1 => {
                    rep.open_ends += 1;
                    rep.warnings.push(format!("{} ends in the open at [{:.0}, {:.0}]", r.name, j.pos.x, j.pos.z));
                }
                (Some(JunctionKind::Continuation), [(a, x), (b, y)]) if j.legs[0].heading.dot(j.legs[1].heading) < -0.9 && x.max(*y) < 0.1 && (a.profile.half_width(self.config.left_hand) - b.profile.half_width(self.config.left_hand)).abs() > 0.5 => {
                    rep.width_steps += 1;
                    rep.warnings.push(format!("{} goes on as {}, which has another width, without narrowing at [{:.0}, {:.0}]", a.name, b.name, j.pos.x, j.pos.z));
                }
                _ => {}
            }
            for c in &j.connectors {
                let kink = geom::max_kink(&c.points);
                let span = xz(c.points[0]).distance(xz(*c.points.last().unwrap()));
                let bad = kink > 100f32.to_radians() && c.movement != Movement::UTurn || c.length > span * 4.0 + 30.0 && !matches!(c.movement, Movement::UTurn | Movement::Merge | Movement::Diverge) && j.kind != Some(JunctionKind::Roundabout);
                if bad {
                    rep.bad_connectors += 1;
                    rep.warnings.push(format!("connector {}:{} ({:?}) has a sharp kink or detour", c.id.junction, c.id.idx, c.movement));
                }
            }
            // two connectors from one approach that cross each other (lanes assigned badly)
            for a in &j.connectors {
                for cf in &a.conflicts {
                    if cf.kind != ConflictKind::Cross {
                        continue;
                    }
                    let Some(b) = j.connectors.get(cf.other.idx as usize) else { continue };
                    if a.id < b.id && a.from.road == b.from.road && self.lane(a.from).map(|l| l.dir) == self.lane(b.from).map(|l| l.dir) && cf.s_self > 1.5 && cf.s_other > 1.5 {
                        rep.bad_connectors += 1;
                        rep.warnings.push(format!("junction {}: connectors {} and {} from the same approach cross at [{:.0}, {:.0}]", j.id.0, a.id.idx, b.id.idx, j.pos.x, j.pos.z));
                    }
                }
            }
            if let Some(s) = &j.signal {
                let v = s.violations(j);
                rep.signal_violations += v.len();
                for m in v {
                    rep.errors.push(format!("junction {}: {m}", j.id.0));
                }
            }
        }
        // parking overlaps
        let spaces: Vec<&ParkingSpace> = self.spaces_iter().collect();
        for (k, a) in spaces.iter().enumerate() {
            for b in &spaces[k + 1..] {
                if xz(a.pos).distance(xz(b.pos)) > 8.0 {
                    continue;
                }
                if geom::obb_overlap(xz(a.pos), a.heading, Vec2::new(a.length * 0.5, a.width * 0.5), xz(b.pos), b.heading, Vec2::new(b.length * 0.5, b.width * 0.5)) {
                    rep.parking_overlaps += 1;
                }
            }
        }
        if rep.parking_overlaps > 0 {
            rep.errors.push(format!("{} pairs of parking spaces overlap", rep.parking_overlaps));
        }
        rep.walk_components = self.walk_graph().components();
        rep.ok = rep.errors.is_empty();
        rep
    }
}
