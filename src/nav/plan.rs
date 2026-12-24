//! Whole-trip planning: indoors -> out of the door -> across terrain or along roads ->
//! in at another door -> up the stairs -> to the room. Each leg uses the search that fits
//! it (portal graph indoors, terrain lattice outdoors, road graph for vehicles and long
//! trips), and the legs are joined into one list of waypoints.

use super::grid::{self, Sampler};
use super::ground::Ground;
use super::profile::Profile;
use super::world::{dist, NavWorld, P2};
use serde::Serialize;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Waypoint {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// ground, road, bridge, water, door, indoor, stairs
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub building: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub floor: Option<i32>,
}

impl Waypoint {
    pub fn p2(&self) -> P2 {
        [self.x, self.z]
    }
    /// Indoors and on stairs the height is part of the path; outside it follows the ground.
    pub fn fixed_height(&self) -> bool {
        matches!(self.kind, "indoor" | "door" | "stairs" | "bridge")
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Route {
    pub waypoints: Vec<Waypoint>,
    pub length_m: f32,
    pub time_s: f32,
    /// what each part of the trip uses, for example ["indoors", "terrain", "roads", "indoors"]
    pub legs: Vec<String>,
    pub searched_nodes: usize,
    pub terrain_samples: usize,
}

/// Where a trip starts or ends.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    Out(P2),
    In { building: usize, floor: i32, room: usize, pos: P2 },
}

impl End {
    pub fn p2(&self) -> P2 {
        match self {
            End::Out(p) => *p,
            End::In { pos, .. } => *pos,
        }
    }
}

/// Which building, floor and room a point is in (by height when given).
pub fn locate(w: &NavWorld, p: P2, y: Option<f32>) -> End {
    let Some(bi) = w.building_at(p) else { return End::Out(p) };
    let b = &w.buildings[bi];
    let mut floors: Vec<&super::world::Floor> = b.floors.iter().collect();
    if let Some(y) = y {
        floors.sort_by(|a, c| (b.floor_y(a.level) - y).abs().total_cmp(&(b.floor_y(c.level) - y).abs()));
    } else {
        floors.sort_by_key(|f| f.level.abs());
    }
    for f in floors {
        if let Some(ri) = f.rooms.iter().position(|r| r.contains(p, 0.05)) {
            return End::In { building: bi, floor: f.level, room: ri, pos: p };
        }
    }
    End::Out(p)
}

// ------------------------------------------------------------------ small Dijkstra/A* helper

#[derive(PartialEq)]
struct Q(f32, usize);
impl Eq for Q {}
impl Ord for Q {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0)
    }
}
impl PartialOrd for Q {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// Generic A* on an adjacency list. Returns (node list, cost).
fn graph_search(n: usize, start: usize, goal: usize, edges: impl Fn(usize) -> Vec<(usize, f32)>, h: impl Fn(usize) -> f32) -> Option<(Vec<usize>, f32)> {
    let mut g = vec![f32::MAX; n];
    let mut prev = vec![usize::MAX; n];
    let mut open = BinaryHeap::new();
    g[start] = 0.0;
    open.push(Q(h(start), start));
    while let Some(Q(_, u)) = open.pop() {
        if u == goal {
            let mut path = vec![goal];
            let mut c = goal;
            while c != start {
                c = prev[c];
                path.push(c);
            }
            path.reverse();
            return Some((path, g[goal]));
        }
        for (v, w) in edges(u) {
            let ng = g[u] + w;
            if ng < g[v] {
                g[v] = ng;
                prev[v] = u;
                open.push(Q(ng + h(v), v));
            }
        }
    }
    None
}

// ------------------------------------------------------------------ indoors

struct INode {
    floor: i32,
    pos: P2,
    /// rooms this node is in (on its floor)
    rooms: Vec<usize>,
    kind: &'static str,
    /// stairs: the node at the other end and the extra cost
    link: Option<(usize, f32)>,
}

/// Route inside one building between two of its points (either may be an exterior door,
/// given as `Err(door)` = (floor, door index)).
fn indoor(w: &NavWorld, bi: usize, a: Result<(i32, usize, P2), (i32, usize)>, z: Result<(i32, usize, P2), (i32, usize)>, pr: &Profile) -> Option<(Vec<Waypoint>, f32)> {
    let b = &w.buildings[bi];
    let mut nodes: Vec<INode> = vec![];
    let room_idx = |level: i32, name: &str| b.floor(level).and_then(|f| f.rooms.iter().position(|r| r.name == name));
    for f in &b.floors {
        for d in f.doors.iter().filter(|d| !d.locked) {
            let rooms = d.rooms.iter().filter_map(|r| room_idx(f.level, r)).collect();
            nodes.push(INode { floor: f.level, pos: d.pos, rooms, kind: "door", link: None });
        }
    }
    let n_doors = nodes.len();
    // door index -> node index
    let door_node = |level: i32, di: usize| -> usize {
        let mut k = 0;
        for f in &b.floors {
            for (i, d) in f.doors.iter().enumerate() {
                if d.locked {
                    continue;
                }
                if f.level == level && i == di {
                    return k;
                }
                k += 1;
            }
        }
        usize::MAX
    };
    for f in &b.floors {
        for s in &f.stairs {
            let to = b.floor(s.to_floor)?;
            let from_room = room_idx(f.level, &s.room).or_else(|| f.rooms.iter().position(|r| r.contains(s.pos, 0.3)));
            let to_pos = s.to_pos.unwrap_or(s.pos);
            let to_room = room_idx(s.to_floor, &s.to_room).or_else(|| to.rooms.iter().position(|r| r.contains(to_pos, 0.3)));
            let rise = (b.floor_y(s.to_floor) - b.floor_y(f.level)).abs();
            let extra = match s.kind.as_str() {
                "elevator" | "lift" => 15.0 + rise / 1.5,
                "ladder" if !pr.climb => continue,
                "ladder" => rise / 0.4,
                _ => (dist(s.pos, to_pos).max(rise * 1.6) + rise) / pr.speed.max(0.1),
            };
            nodes.push(INode { floor: f.level, pos: s.pos, rooms: from_room.into_iter().collect(), kind: "stairs", link: None });
            nodes.push(INode { floor: s.to_floor, pos: to_pos, rooms: to_room.into_iter().collect(), kind: "stairs", link: None });
            let k = nodes.len();
            nodes[k - 2].link = Some((k - 1, extra));
            // stairs work both ways
            nodes[k - 1].link = Some((k - 2, extra));
        }
    }
    let mut endpoint = |e: Result<(i32, usize, P2), (i32, usize)>| -> usize {
        match e {
            Ok((floor, room, pos)) => {
                nodes.push(INode { floor, pos, rooms: vec![room], kind: "indoor", link: None });
                nodes.len() - 1
            }
            Err((floor, di)) => door_node(floor, di),
        }
    };
    let s = endpoint(a);
    let t = endpoint(z);
    if s == usize::MAX || t == usize::MAX {
        return None;
    }
    let _ = n_doors;
    let speed = pr.speed.max(0.1);
    let edges = |u: usize| -> Vec<(usize, f32)> {
        let mut v = vec![];
        let nu = &nodes[u];
        for (k, nk) in nodes.iter().enumerate() {
            if k != u && nk.floor == nu.floor && nk.rooms.iter().any(|r| nu.rooms.contains(r)) {
                v.push((k, dist(nu.pos, nk.pos) / speed));
            }
        }
        if let Some((k, c)) = nu.link {
            v.push((k, c));
        }
        v
    };
    let (path, cost) = graph_search(nodes.len(), s, t, edges, |k| dist(nodes[k].pos, nodes[t].pos) / speed / 1.5)?;
    let wps = path
        .iter()
        .map(|&k| {
            let nd = &nodes[k];
            Waypoint { x: nd.pos[0], y: b.floor_y(nd.floor), z: nd.pos[1], kind: nd.kind, building: Some(b.id.clone()), floor: Some(nd.floor) }
        })
        .collect();
    Some((wps, cost))
}

// ------------------------------------------------------------------ roads

/// Route along the road graph between two points near roads. Returns points and time.
pub fn road_route(w: &NavWorld, pr: &Profile, a: P2, z: P2, reach: f32) -> Option<(Vec<P2>, f32, Vec<bool>)> {
    let rn = &w.roads;
    let vehicles = pr.roads_only || pr.road_speed > pr.speed * 1.5;
    let (ea, qa, ta) = rn.nearest_edge(a, reach, vehicles)?;
    let (ez, qz, tz) = rn.nearest_edge(z, reach, vehicles)?;
    let n = rn.nodes.len();
    let (s, t) = (n, n + 1);
    let base = if pr.road_speed > 0.0 { pr.road_speed } else { pr.speed };
    let vmax = base.max(0.1);
    let edge_time = |e: usize, len: f32| len / rn.edges[e].kind.speed.min(base).max(0.1);
    let pos = |k: usize| if k == s { qa } else if k == t { qz } else { rn.nodes[k] };
    let edges = |u: usize| -> Vec<(usize, f32)> {
        let mut v = vec![];
        let mut virt = |e: usize, q: P2, me: usize, outward: bool| {
            let ed = &rn.edges[e];
            for (end, forward) in [(ed.a, false), (ed.b, true)] {
                // forward = travelling a->b. From the virtual node toward b is forward.
                let dir_ok = !ed.oneway || if outward { forward } else { !forward };
                if dir_ok {
                    let _ = me;
                    v.push((end, edge_time(e, dist(q, rn.nodes[end]))));
                }
            }
        };
        if u == s {
            virt(ea, qa, s, true);
            if ea == ez && (!rn.edges[ea].oneway || tz >= ta) {
                v.push((t, edge_time(ea, dist(qa, qz))));
            }
            return v;
        }
        if u == t {
            return v;
        }
        for &e in &rn.adj[u] {
            let ed = &rn.edges[e];
            if vehicles && !ed.kind.vehicles {
                continue;
            }
            let (other, forward) = if ed.a == u { (ed.b, true) } else { (ed.a, false) };
            if ed.oneway && !forward {
                continue;
            }
            v.push((other, edge_time(e, rn.len(e))));
            if e == ez {
                let toward_t_ok = !ed.oneway || ed.a == u;
                if toward_t_ok {
                    v.push((t, edge_time(e, dist(rn.nodes[u], qz))));
                }
            }
        }
        v
    };
    let (path, time) = graph_search(n + 2, s, t, edges, |k| dist(pos(k), qz) / vmax)?;
    let mut pts: Vec<P2> = path.iter().map(|&k| pos(k)).collect();
    let mut bridge = vec![false; pts.len()];
    // mark bridge waypoints (both ends of a bridge edge)
    for (i, k) in path.windows(2).enumerate() {
        if k[0] < n && k[1] < n {
            if let Some(&e) = rn.adj[k[0]].iter().find(|&&e| (rn.edges[e].a == k[1] || rn.edges[e].b == k[1]) && rn.edges[e].bridge) {
                let _ = e;
                bridge[i] = true;
                bridge[i + 1] = true;
            }
        }
    }
    // (points and flags together, or every flag after a dropped point is off by one)
    let mut both: Vec<(P2, bool)> = pts.drain(..).zip(bridge).collect();
    both.dedup_by(|x, y| {
        let same = dist(x.0, y.0) < 0.05;
        y.1 |= same && x.1;
        same
    });
    let (pts, bridge) = both.into_iter().unzip();
    Some((pts, time, bridge))
}

// ------------------------------------------------------------------ the planner

pub struct Planner<'a> {
    pub ground: &'a dyn Ground,
    pub world: &'a NavWorld,
    pub profile: &'a Profile,
    /// fine lattice spacing for terrain legs (None = by distance)
    pub cell: Option<f32>,
}

impl Planner<'_> {
    fn out_wp(&self, p: P2, kind: &'static str) -> Waypoint {
        Waypoint { x: p[0], y: self.ground.height(p[0] as f64, p[1] as f64), z: p[1], kind, building: None, floor: None }
    }

    /// Outdoor leg: terrain, roads, or roads with terrain at both ends; the fastest wins.
    fn outdoor(&self, a: P2, z: P2, legs: &mut Vec<String>, stats: &mut (usize, usize)) -> Result<(Vec<Waypoint>, f32), String> {
        let pr = self.profile;
        let d = dist(a, z);
        let mut best: Option<(Vec<Waypoint>, f32, &'static str)> = None;
        let has_roads = !self.world.roads.edges.is_empty();
        if has_roads && (pr.roads_only || d > 300.0) {
            if let Some((pts, t, bridge)) = road_route(self.world, pr, a, z, if pr.roads_only { 400.0 } else { 250.0 }) {
                // short off-road links to and from the road
                let walker = Profile { roads_only: false, ..pr.clone() };
                let link = |p: P2, q: P2| -> Option<f32> {
                    let mut s = Sampler::new(self.ground, self.world, &walker);
                    grid::line_time(&mut s, p, q, 2.0).or_else(|| Some(dist(p, q) / pr.speed.max(0.1) * 3.0))
                };
                let (ta, tz) = (link(a, pts[0]).unwrap_or(0.0), link(*pts.last().unwrap(), z).unwrap_or(0.0));
                let mut w = vec![self.out_wp(a, "ground")];
                for (i, p) in pts.iter().enumerate() {
                    let mut wp = self.out_wp(*p, if bridge[i] { "bridge" } else { "road" });
                    if bridge[i] {
                        if let Some(sea) = self.ground.sea_level() {
                            wp.y = wp.y.max(sea + 1.0);
                        }
                    }
                    w.push(wp);
                }
                w.push(self.out_wp(z, "ground"));
                w.dedup_by(|x, y| dist(x.p2(), y.p2()) < 0.05);
                best = Some((w, t + ta + tz, "roads"));
            }
        }
        if !pr.roads_only || best.is_none() {
            let mut s = Sampler::new(self.ground, self.world, pr);
            match grid::route(&mut s, a, z, self.cell) {
                Ok(r) => {
                    stats.0 += r.expanded;
                    stats.1 += r.samples;
                    if best.as_ref().is_none_or(|b| r.time < b.1) {
                        let mut probe = Sampler::new(self.ground, self.world, pr);
                        let w = r
                            .points
                            .iter()
                            .map(|p| {
                                let c = probe.at(*p);
                                let kind = if c.road > 0.0 { if c.bridge { "bridge" } else { "road" } } else if c.water > pr.wade_depth { "water" } else { "ground" };
                                let mut wp = self.out_wp(*p, kind);
                                if c.water > pr.wade_depth && !pr.water_only {
                                    wp.y = self.ground.sea_level().unwrap_or(wp.y) - 0.6;
                                } else if pr.water_only {
                                    wp.y = self.ground.sea_level().unwrap_or(wp.y);
                                }
                                wp
                            })
                            .collect();
                        best = Some((w, r.time, "terrain"));
                    }
                }
                Err(e) if best.is_none() => return Err(e),
                Err(_) => {}
            }
        }
        let (w, t, how) = best.ok_or("no route")?;
        legs.push(how.into());
        Ok((w, t))
    }

    pub fn plan(&self, from: &End, to: &End) -> Result<Route, String> {
        let pr = self.profile;
        let w = self.world;
        if !pr.indoors && (matches!(from, End::In { .. }) || matches!(to, End::In { .. })) {
            return Err(format!("profile '{}' cannot go indoors", pr.name));
        }
        let mut legs = vec![];
        let mut stats = (0usize, 0usize);
        let mut wps: Vec<Waypoint> = vec![];
        let mut time = 0.0;
        // the same building: stay inside
        if let (End::In { building: b1, floor: f1, room: r1, pos: p1 }, End::In { building: b2, floor: f2, room: r2, pos: p2 }) = (from, to) {
            if b1 == b2 {
                if let Some((v, t)) = indoor(w, *b1, Ok((*f1, *r1, *p1)), Ok((*f2, *r2, *p2)), pr) {
                    return Ok(finish(v, t, vec!["indoors".into()], stats));
                }
            }
        }
        let speed = pr.max_speed();
        // leave the start building through the door that is best toward the destination
        let mut out_a = from.p2();
        if let End::In { building, floor, room, pos } = from {
            let b = &w.buildings[*building];
            let mut best: Option<(Vec<Waypoint>, f32, P2)> = None;
            for (lvl, di, outside) in b.entrances() {
                if let Some((v, t)) = indoor(w, *building, Ok((*floor, *room, *pos)), Err((lvl, di)), pr) {
                    let score = t + dist(outside, to.p2()) / speed;
                    if best.as_ref().is_none_or(|x| score < x.1 + dist(x.2, to.p2()) / speed) {
                        best = Some((v, t, outside));
                    }
                }
            }
            let (v, t, outside) = best.ok_or_else(|| format!("no way out of '{}' (no unlocked exterior door reachable)", b.id))?;
            wps.extend(v);
            time += t;
            out_a = outside;
            legs.push("indoors".into());
        }
        // enter the destination building by the door best from where we come out
        let mut into: Option<(Vec<Waypoint>, f32)> = None;
        let mut out_z = to.p2();
        if let End::In { building, floor, room, pos } = to {
            let b = &w.buildings[*building];
            let mut best: Option<(Vec<Waypoint>, f32, f32, P2)> = None;
            for (lvl, di, outside) in b.entrances() {
                if let Some((v, t)) = indoor(w, *building, Err((lvl, di)), Ok((*floor, *room, *pos)), pr) {
                    let score = t + dist(out_a, outside) / speed;
                    if best.as_ref().is_none_or(|x| score < x.2) {
                        best = Some((v, t, score, outside));
                    }
                }
            }
            let (v, t, _, outside) = best.ok_or_else(|| format!("no way into '{}' (no unlocked exterior door leads to that room)", b.id))?;
            into = Some((v, t));
            out_z = outside;
        }
        let (v, t) = self.outdoor(out_a, out_z, &mut legs, &mut stats)?;
        wps.extend(v);
        time += t;
        if let Some((v, t)) = into {
            wps.extend(v);
            time += t;
            legs.push("indoors".into());
        }
        Ok(finish(wps, time, legs, stats))
    }
}

fn finish(mut wps: Vec<Waypoint>, time: f32, legs: Vec<String>, stats: (usize, usize)) -> Route {
    wps.dedup_by(|a, b| dist(a.p2(), b.p2()) < 0.05 && (a.y - b.y).abs() < 0.3);
    let length = wps.windows(2).map(|w| ((w[1].x - w[0].x).powi(2) + (w[1].y - w[0].y).powi(2) + (w[1].z - w[0].z).powi(2)).sqrt()).sum();
    Route { waypoints: wps, length_m: length, time_s: time, legs, searched_nodes: stats.0, terrain_samples: stats.1 }
}

#[cfg(test)]
mod tests {
    use super::super::ground::TestGround;
    use super::super::world::*;
    use super::*;

    fn house(id: &str, x: f32, z: f32) -> Building {
        // two rooms side by side on the ground floor, a bedroom upstairs reached by stairs in the hall
        let r = |n: &str, k: &str, a: [f32; 4]| Room { name: n.into(), kind: k.into(), rect: [x + a[0], z + a[1], x + a[2], z + a[3]] };
        Building {
            id: id.into(),
            name: id.into(),
            kind: "house".into(),
            floors: vec![
                Floor {
                    level: 0,
                    rooms: vec![r("hall", "hall", [0.0, 0.0, 4.0, 8.0]), r("kitchen", "kitchen", [4.0, 0.0, 10.0, 8.0])],
                    doors: vec![
                        Door { pos: [x + 2.0, z + 8.0], width: 1.0, rooms: ["hall".into(), "outside".into()], locked: false },
                        Door { pos: [x + 4.0, z + 4.0], width: 0.9, rooms: ["hall".into(), "kitchen".into()], locked: false },
                    ],
                    stairs: vec![Stair { pos: [x + 1.0, z + 1.0], to_pos: Some([x + 1.0, z + 4.0]), room: "hall".into(), to_floor: 1, to_room: "bedroom".into(), kind: "stairs".into() }],
                    ..Default::default()
                },
                Floor { level: 1, rooms: vec![r("bedroom", "bedroom", [0.0, 0.0, 10.0, 8.0])], ..Default::default() },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn from_a_kitchen_to_a_bedroom_in_another_house() {
        let g = TestGround::new();
        let mut w = NavWorld::default();
        w.add_building(house("a", 0.0, 0.0), 60.0).unwrap();
        w.add_building(house("b", 60.0, 40.0), 61.0).unwrap();
        let p = Profile::default();
        let pl = Planner { ground: &g, world: &w, profile: &p, cell: None };
        let from = locate(&w, [7.0, 4.0], Some(60.0));
        assert!(matches!(from, End::In { room: 1, floor: 0, .. }), "{from:?}");
        let bed = &w.find_place("b/bedroom").unwrap().clone();
        let bi = w.building(bed.building.as_ref().unwrap()).unwrap();
        let to = End::In { building: bi, floor: 1, room: 0, pos: bed.pos };
        let r = pl.plan(&from, &to).unwrap();
        assert_eq!(r.legs, vec!["indoors", "terrain", "indoors"]);
        let kinds: Vec<&str> = r.waypoints.iter().map(|w| w.kind).collect();
        assert_eq!(kinds.first(), Some(&"indoor"));
        assert!(kinds.contains(&"stairs"));
        let last = r.waypoints.last().unwrap();
        assert_eq!(last.floor, Some(1));
        assert!((last.y - (61.0 + 3.2)).abs() < 0.01);
        // the outdoor part never cuts through a house
        for q in r.waypoints.iter().filter(|w| w.building.is_none()) {
            assert!(w.building_at(q.p2()).is_none(), "{q:?}");
        }
    }

    #[test]
    fn cars_drive_on_roads_and_respect_one_way_streets() {
        let g = TestGround::new();
        let mut w = NavWorld::default();
        let road = |pts: Vec<P2>, oneway: bool| RoadSpec { points: pts, kind: Some("street".into()), width: None, speed: None, oneway, bridge: false, name: String::new() };
        // a square block: the north side is one-way eastbound
        w.roads.add(&[road(vec![[0.0, 0.0], [200.0, 0.0]], true), road(vec![[200.0, 0.0], [200.0, 200.0], [0.0, 200.0], [0.0, 0.0]], false)]).unwrap();
        w.reindex();
        let car = Profile::preset("car").unwrap();
        let pl = Planner { ground: &g, world: &w, profile: &car, cell: None };
        // east to west along the one-way street is not allowed: go round the block
        let r = pl.plan(&End::Out([190.0, 0.0]), &End::Out([10.0, 0.0])).unwrap();
        assert_eq!(r.legs, vec!["roads"]);
        assert!(r.length_m > 500.0, "went round the block: {}", r.length_m);
        let r = pl.plan(&End::Out([10.0, 0.0]), &End::Out([190.0, 0.0])).unwrap();
        assert!(r.length_m < 200.0);
    }
}
