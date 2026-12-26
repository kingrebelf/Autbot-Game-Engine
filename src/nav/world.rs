//! The navigation world: everything besides raw terrain that decides where people and
//! vehicles can go. Roads (a graph), buildings (footprints that block the ground, doors
//! that let you in, floors with rooms and stairs), obstacles and named places.
//!
//! Other systems feed it in plain JSON (see `docs/NAVIGATION.md`): the settlement
//! generator adds its roads and buildings, agents add their own, and entities with
//! `collider: true` become obstacles automatically.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub type P2 = [f32; 2];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RoadKind {
    pub name: String,
    pub width: f32,
    /// speed limit, m/s
    pub speed: f32,
    /// vehicles may use it
    pub vehicles: bool,
}

impl Default for RoadKind {
    fn default() -> Self {
        RoadKind { name: "street".into(), width: 6.0, speed: 11.0, vehicles: true }
    }
}

pub const ROAD_KINDS: &[&str] = &["motorway", "highway", "road", "street", "avenue", "alley", "lane", "track", "path", "trail", "footpath", "bridge", "corridor", "rail"];

impl RoadKind {
    pub fn named(n: &str) -> Option<RoadKind> {
        let k = |w: f32, s: f32, v: bool| RoadKind { name: n.into(), width: w, speed: s, vehicles: v };
        Some(match n {
            "motorway" => k(24.0, 31.0, true),
            "highway" => k(14.0, 25.0, true),
            "road" => k(8.0, 17.0, true),
            "street" => k(7.0, 11.0, true),
            "avenue" => k(18.0, 14.0, true),
            "alley" => k(3.5, 4.0, true),
            "lane" => k(4.0, 8.0, true),
            "track" => k(3.0, 6.0, true),
            "path" | "footpath" => k(2.0, 2.0, false),
            "trail" => k(1.2, 1.5, false),
            "bridge" => k(7.0, 11.0, true),
            "corridor" => k(2.0, 2.0, false),
            "rail" => k(3.0, 30.0, false),
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoadEdge {
    pub a: usize,
    pub b: usize,
    pub kind: RoadKind,
    /// only from a to b
    #[serde(default)]
    pub oneway: bool,
    /// crosses water or gaps (ignore the ground below)
    #[serde(default)]
    pub bridge: bool,
    #[serde(default)]
    pub name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RoadNet {
    pub nodes: Vec<P2>,
    pub edges: Vec<RoadEdge>,
    #[serde(skip)]
    pub adj: Vec<Vec<usize>>,
    #[serde(skip)]
    pub index: HashMap<(i32, i32), Vec<usize>>,
    /// edges by the buckets they pass through
    #[serde(skip)]
    pub eindex: HashMap<(i32, i32), Vec<usize>>,
}

/// Input form of a road: a polyline.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoadSpec {
    pub points: Vec<P2>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default)]
    pub speed: Option<f32>,
    #[serde(default)]
    pub oneway: bool,
    #[serde(default)]
    pub bridge: bool,
    #[serde(default)]
    pub name: String,
}

pub const BUCKET: f32 = 64.0;

fn bucket(p: P2) -> (i32, i32) {
    ((p[0] / BUCKET).floor() as i32, (p[1] / BUCKET).floor() as i32)
}

pub fn dist(a: P2, b: P2) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Closest point on segment ab to p, and its parameter t.
pub fn project(p: P2, a: P2, b: P2) -> (P2, f32) {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dz * dz;
    let t = if l2 < 1e-9 { 0.0 } else { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / l2).clamp(0.0, 1.0) };
    ([a[0] + dx * t, a[1] + dz * t], t)
}

impl RoadNet {
    fn node(&mut self, p: P2, snap: f32) -> usize {
        let b = bucket(p);
        for dx in -1..=1 {
            for dz in -1..=1 {
                if let Some(v) = self.index.get(&(b.0 + dx, b.1 + dz)) {
                    for &i in v {
                        if dist(self.nodes[i], p) <= snap {
                            return i;
                        }
                    }
                }
            }
        }
        self.nodes.push(p);
        self.adj.push(vec![]);
        let i = self.nodes.len() - 1;
        self.index.entry(b).or_default().push(i);
        i
    }

    pub fn rebuild(&mut self) {
        self.adj = vec![vec![]; self.nodes.len()];
        self.index.clear();
        for (i, p) in self.nodes.iter().enumerate() {
            self.index.entry(bucket(*p)).or_default().push(i);
        }
        self.eindex.clear();
        for e in 0..self.edges.len() {
            let ed = &self.edges[e];
            self.adj[ed.a].push(e);
            self.adj[ed.b].push(e);
            self.index_edge(e);
        }
    }

    fn index_edge(&mut self, e: usize) {
        let (a, b) = (self.nodes[self.edges[e].a], self.nodes[self.edges[e].b]);
        let n = (dist(a, b) / (BUCKET * 0.5)).ceil().max(1.0) as usize;
        let mut last = None;
        for k in 0..=n {
            let t = k as f32 / n as f32;
            let bk = bucket([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            if last != Some(bk) {
                let v = self.eindex.entry(bk).or_default();
                if !v.contains(&e) {
                    v.push(e);
                }
                last = Some(bk);
            }
        }
    }

    /// Add polylines. Points closer than 1.5 m (or half the road width) join, and an end
    /// that touches the middle of another road splits it to make a junction.
    pub fn add(&mut self, specs: &[RoadSpec]) -> Result<usize, String> {
        let mut added = 0;
        for s in specs {
            if s.points.len() < 2 {
                return Err("a road needs at least 2 points".into());
            }
            let mut kind = match &s.kind {
                Some(k) => RoadKind::named(k).ok_or_else(|| format!("unknown road kind '{k}'. Kinds: {}", ROAD_KINDS.join(", ")))?,
                None => RoadKind::default(),
            };
            if let Some(w) = s.width {
                kind.width = w.clamp(0.5, 200.0);
            }
            if let Some(v) = s.speed {
                kind.speed = v.clamp(0.1, 200.0);
            }
            let snap = (kind.width * 0.5).clamp(1.5, 12.0);
            // T junctions: an end that lands on an existing edge splits that edge
            for &end in [s.points[0], *s.points.last().unwrap()].iter() {
                self.split_at(end, snap);
            }
            let ids: Vec<usize> = s.points.iter().map(|p| self.node(*p, snap)).collect();
            for w in ids.windows(2) {
                if w[0] == w[1] {
                    continue;
                }
                self.edges.push(RoadEdge { a: w[0], b: w[1], kind: kind.clone(), oneway: s.oneway, bridge: s.bridge || kind.name == "bridge", name: s.name.clone() });
                let e = self.edges.len() - 1;
                self.adj[w[0]].push(e);
                self.adj[w[1]].push(e);
                self.index_edge(e);
                added += 1;
            }
        }
        Ok(added)
    }

    fn split_at(&mut self, p: P2, snap: f32) {
        if self.near_node(p, snap).is_some() {
            return;
        }
        let Some((e, q, t)) = self.nearest_edge(p, snap, false) else { return };
        if !(0.02..0.98).contains(&t) {
            return;
        }
        let old = self.edges[e].clone();
        self.nodes.push(q);
        self.adj.push(vec![]);
        let m = self.nodes.len() - 1;
        self.index.entry(bucket(q)).or_default().push(m);
        self.edges[e].b = m;
        self.adj[old.b].retain(|x| *x != e);
        self.adj[m].push(e);
        self.edges.push(RoadEdge { a: m, b: old.b, ..old });
        let e2 = self.edges.len() - 1;
        self.adj[m].push(e2);
        self.adj[self.edges[e2].b].push(e2);
        self.index_edge(e2);
    }

    fn near_node(&self, p: P2, r: f32) -> Option<usize> {
        let b = bucket(p);
        let mut best = None;
        for dx in -1..=1 {
            for dz in -1..=1 {
                for &i in self.index.get(&(b.0 + dx, b.1 + dz)).into_iter().flatten() {
                    let d = dist(self.nodes[i], p);
                    if d <= r && best.is_none_or(|(_, bd)| d < bd) {
                        best = Some((i, d));
                    }
                }
            }
        }
        best.map(|b| b.0)
    }

    /// Nearest edge within `max` metres: (edge, closest point, t along a->b).
    pub fn nearest_edge(&self, p: P2, max: f32, vehicles: bool) -> Option<(usize, P2, f32)> {
        let reach = (max / BUCKET).ceil() as i32;
        let b = bucket(p);
        let mut best: Option<(usize, P2, f32, f32)> = None;
        for dx in -reach..=reach {
            for dz in -reach..=reach {
                for &e in self.eindex.get(&(b.0 + dx, b.1 + dz)).into_iter().flatten() {
                    let ed = &self.edges[e];
                    if vehicles && !ed.kind.vehicles {
                        continue;
                    }
                    let (q, t) = project(p, self.nodes[ed.a], self.nodes[ed.b]);
                    let d = dist(p, q);
                    if d <= max && best.is_none_or(|x| d < x.3) {
                        best = Some((e, q, t, d));
                    }
                }
            }
        }
        best.map(|(e, q, t, _)| (e, q, t))
    }

    /// Is the point on a road? Returns the edge.
    pub fn on_road(&self, p: P2) -> Option<usize> {
        let b = bucket(p);
        let mut best: Option<(usize, f32)> = None;
        for dx in -1..=1 {
            for dz in -1..=1 {
                for &e in self.eindex.get(&(b.0 + dx, b.1 + dz)).into_iter().flatten() {
                    let ed = &self.edges[e];
                    let (q, _) = project(p, self.nodes[ed.a], self.nodes[ed.b]);
                    let d = dist(p, q);
                    if d <= ed.kind.width * 0.5 && best.is_none_or(|x| d < x.1) {
                        best = Some((e, d));
                    }
                }
            }
        }
        best.map(|b| b.0)
    }

    pub fn len(&self, e: usize) -> f32 {
        dist(self.nodes[self.edges[e].a], self.nodes[self.edges[e].b])
    }
}

// ------------------------------------------------------------------ buildings

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Room {
    pub name: String,
    /// bedroom, kitchen, hall, shop, office, stair, corridor, ...
    pub kind: String,
    /// [x0, z0, x1, z1] in the site frame
    pub rect: [f32; 4],
}

impl Room {
    pub fn center(&self) -> P2 {
        [(self.rect[0] + self.rect[2]) * 0.5, (self.rect[1] + self.rect[3]) * 0.5]
    }
    pub fn contains(&self, p: P2, margin: f32) -> bool {
        let (x0, x1) = (self.rect[0].min(self.rect[2]), self.rect[0].max(self.rect[2]));
        let (z0, z1) = (self.rect[1].min(self.rect[3]), self.rect[1].max(self.rect[3]));
        p[0] >= x0 - margin && p[0] <= x1 + margin && p[1] >= z0 - margin && p[1] <= z1 + margin
    }
    /// The point pulled `inset` metres inside the room.
    pub fn clamp_inside(&self, p: P2, inset: f32) -> P2 {
        let (x0, x1) = (self.rect[0].min(self.rect[2]), self.rect[0].max(self.rect[2]));
        let (z0, z1) = (self.rect[1].min(self.rect[3]), self.rect[1].max(self.rect[3]));
        let ix = inset.min((x1 - x0) * 0.5);
        let iz = inset.min((z1 - z0) * 0.5);
        [p[0].clamp(x0 + ix, x1 - ix), p[1].clamp(z0 + iz, z1 - iz)]
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Door {
    pub pos: P2,
    pub width: f32,
    /// the two rooms it joins, by name; "outside" for the street
    pub rooms: [String; 2],
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stair {
    /// where the stair starts on this floor and where it arrives on the other
    pub pos: P2,
    pub to_pos: Option<P2>,
    pub room: String,
    pub to_floor: i32,
    pub to_room: String,
    /// stairs, ramp, ladder, elevator
    pub kind: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Floor {
    pub level: i32,
    /// floor height above the building's base, metres (default level * 3.2)
    pub elevation: Option<f32>,
    pub rooms: Vec<Room>,
    pub doors: Vec<Door>,
    pub stairs: Vec<Stair>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Building {
    pub id: String,
    pub name: String,
    /// house, shop, tavern, temple, office, factory, station, ...
    pub kind: String,
    /// outline [[x, z], ...] in the site frame; default: the bounds of the ground floor's rooms
    pub footprint: Vec<P2>,
    /// height of the ground floor above the datum (default: the ground at the centre)
    pub base: Option<f32>,
    pub floors: Vec<Floor>,
}

impl Building {
    pub fn floor(&self, level: i32) -> Option<&Floor> {
        self.floors.iter().find(|f| f.level == level)
    }
    pub fn floor_y(&self, level: i32) -> f32 {
        let f = self.floor(level);
        self.base.unwrap_or(0.0) + f.and_then(|f| f.elevation).unwrap_or(level as f32 * 3.2)
    }
    pub fn bounds(&self) -> [f32; 4] {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for p in &self.footprint {
            b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
        }
        b
    }
    pub fn center(&self) -> P2 {
        let b = self.bounds();
        [(b[0] + b[2]) * 0.5, (b[1] + b[3]) * 0.5]
    }
    pub fn inside(&self, p: P2) -> bool {
        point_in_poly(p, &self.footprint)
    }
    /// Fill in defaults and check the plan.
    pub fn normalise(&mut self) -> Result<(), String> {
        if self.floors.is_empty() {
            // a plain box with one room and (if a footprint is given) a door in the south wall
            if self.footprint.len() < 3 {
                return Err(format!("building '{}' needs a footprint or floors with rooms", self.id));
            }
            let b = self.bounds();
            let door = [(b[0] + b[2]) * 0.5, b[3]];
            self.floors.push(Floor {
                level: 0,
                rooms: vec![Room { name: "main".into(), kind: self.kind.clone(), rect: b }],
                doors: vec![Door { pos: door, width: 1.2, rooms: ["main".into(), "outside".into()], locked: false }],
                ..Default::default()
            });
        }
        if self.footprint.len() < 3 {
            let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for f in &self.floors {
                for r in &f.rooms {
                    b = [b[0].min(r.rect[0].min(r.rect[2])), b[1].min(r.rect[1].min(r.rect[3])), b[2].max(r.rect[0].max(r.rect[2])), b[3].max(r.rect[1].max(r.rect[3]))];
                }
            }
            if b[0] > b[2] {
                return Err(format!("building '{}' has no rooms", self.id));
            }
            self.footprint = vec![[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]];
        }
        for f in &mut self.floors {
            for d in &mut f.doors {
                if d.width <= 0.0 {
                    d.width = 1.0;
                }
            }
        }
        for f in &self.floors {
            let names: Vec<&str> = f.rooms.iter().map(|r| r.name.as_str()).collect();
            for d in &f.doors {
                for r in &d.rooms {
                    if r != "outside" && !names.contains(&r.as_str()) {
                        return Err(format!("building '{}' floor {}: a door joins unknown room '{r}'. Rooms: {}", self.id, f.level, names.join(", ")));
                    }
                }
            }
            for s in &f.stairs {
                let Some(t) = self.floor(s.to_floor) else {
                    return Err(format!("building '{}': a stair goes to floor {} which does not exist", self.id, s.to_floor));
                };
                if !s.to_room.is_empty() && !t.rooms.iter().any(|r| r.name == s.to_room) {
                    return Err(format!("building '{}': a stair arrives in unknown room '{}'", self.id, s.to_room));
                }
            }
        }
        Ok(())
    }
    /// Exterior doors: (floor level, door index, a point just outside).
    pub fn entrances(&self) -> Vec<(i32, usize, P2)> {
        let mut v = vec![];
        let c = self.center();
        for f in &self.floors {
            for (i, d) in f.doors.iter().enumerate() {
                if d.rooms.iter().any(|r| r == "outside") && !d.locked {
                    let (dx, dz) = (d.pos[0] - c[0], d.pos[1] - c[1]);
                    // push out across the nearest wall of the footprint
                    let b = self.bounds();
                    let out = if (d.pos[0] - b[0]).abs() < 0.6 {
                        [-1.0, 0.0]
                    } else if (d.pos[0] - b[2]).abs() < 0.6 {
                        [1.0, 0.0]
                    } else if (d.pos[1] - b[1]).abs() < 0.6 {
                        [0.0, -1.0]
                    } else if (d.pos[1] - b[3]).abs() < 0.6 {
                        [0.0, 1.0]
                    } else {
                        let l = (dx * dx + dz * dz).sqrt().max(1e-3);
                        [dx / l, dz / l]
                    };
                    v.push((f.level, i, [d.pos[0] + out[0] * 1.2, d.pos[1] + out[1] * 1.2]));
                }
            }
        }
        v
    }
}

pub fn point_in_poly(p: P2, poly: &[P2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
        j = i;
    }
    inside
}

// ------------------------------------------------------------------ places and obstacles

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub name: String,
    pub kind: String,
    pub pos: P2,
    pub building: Option<String>,
    pub floor: Option<i32>,
    pub room: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Obstacle {
    pub pos: P2,
    pub radius: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NavWorld {
    pub roads: RoadNet,
    pub buildings: Vec<Building>,
    pub places: Vec<Place>,
    /// placed by agents
    pub obstacles: Vec<Obstacle>,
    /// railway lines, for the maps (architect/railways keeps them)
    #[serde(skip)]
    pub rails: Vec<Vec<P2>>,
    /// from entities with colliders, refreshed before each query
    #[serde(skip)]
    pub entity_obstacles: Vec<Obstacle>,
    #[serde(skip)]
    bindex: HashMap<(i32, i32), Vec<usize>>,
    #[serde(skip)]
    oindex: HashMap<(i32, i32), Vec<usize>>,
    /// bumped on every change (agents re-plan, maps redraw)
    #[serde(skip)]
    pub rev: u64,
}

impl NavWorld {
    pub fn reindex(&mut self) {
        self.roads.rebuild();
        self.bindex.clear();
        for (i, b) in self.buildings.iter().enumerate() {
            let bb = b.bounds();
            let (b0, b1) = (bucket([bb[0], bb[1]]), bucket([bb[2], bb[3]]));
            for x in b0.0..=b1.0 {
                for z in b0.1..=b1.1 {
                    self.bindex.entry((x, z)).or_default().push(i);
                }
            }
        }
        self.reindex_obstacles();
        self.rev += 1;
    }

    pub fn reindex_obstacles(&mut self) {
        self.oindex.clear();
        let all: Vec<Obstacle> = self.obstacles.iter().chain(self.entity_obstacles.iter()).copied().collect();
        for (i, o) in all.iter().enumerate() {
            let r = o.radius;
            let (b0, b1) = (bucket([o.pos[0] - r, o.pos[1] - r]), bucket([o.pos[0] + r, o.pos[1] + r]));
            for x in b0.0..=b1.0 {
                for z in b0.1..=b1.1 {
                    self.oindex.entry((x, z)).or_default().push(i);
                }
            }
        }
    }

    fn obstacle(&self, i: usize) -> Obstacle {
        let n = self.obstacles.len();
        if i < n { self.obstacles[i] } else { self.entity_obstacles[i - n] }
    }

    pub fn building_at(&self, p: P2) -> Option<usize> {
        self.bindex.get(&bucket(p))?.iter().copied().find(|&i| self.buildings[i].inside(p))
    }

    /// Ground cell blocked by a wall or obstacle, for something of radius `r`.
    /// Doorways stay open.
    pub fn blocked(&self, p: P2, r: f32) -> bool {
        if let Some(v) = self.oindex.get(&bucket(p)) {
            for &i in v {
                let o = self.obstacle(i);
                if dist(o.pos, p) < o.radius + r {
                    return true;
                }
            }
        }
        if let Some(bi) = self.building_at(p) {
            let b = &self.buildings[bi];
            for (lvl, di, _) in b.entrances() {
                let d = &b.floor(lvl).unwrap().doors[di];
                if dist(d.pos, p) < d.width * 0.5 + 0.9 {
                    return false;
                }
            }
            return true;
        }
        false
    }

    pub fn add_building(&mut self, mut b: Building, base: f32) -> Result<(), String> {
        if b.id.is_empty() {
            b.id = format!("building_{}", self.buildings.len() + 1);
        }
        b.normalise()?;
        if b.base.is_none() {
            b.base = Some(base);
        }
        let label = if b.name.is_empty() { b.id.clone() } else { b.name.clone() };
        self.places.retain(|p| p.building.as_deref() != Some(&b.id));
        self.places.push(Place { name: label.clone(), kind: b.kind.clone(), pos: b.center(), building: Some(b.id.clone()), floor: None, room: None });
        for f in &b.floors {
            for r in &f.rooms {
                self.places.push(Place { name: format!("{label}/{}", r.name), kind: r.kind.clone(), pos: r.center(), building: Some(b.id.clone()), floor: Some(f.level), room: Some(r.name.clone()) });
            }
        }
        self.buildings.retain(|x| x.id != b.id);
        self.buildings.push(b);
        self.reindex();
        Ok(())
    }

    pub fn find_place(&self, name: &str) -> Option<&Place> {
        let l = name.to_lowercase();
        self.places.iter().find(|p| p.name.to_lowercase() == l).or_else(|| self.places.iter().find(|p| p.kind.to_lowercase() == l)).or_else(|| self.places.iter().find(|p| p.name.to_lowercase().contains(&l)))
    }

    pub fn building(&self, id: &str) -> Option<usize> {
        self.buildings.iter().position(|b| b.id == id || b.name.eq_ignore_ascii_case(id))
    }

    pub fn summary(&self) -> serde_json::Value {
        let road_m: f32 = (0..self.roads.edges.len()).map(|e| self.roads.len(e)).sum();
        serde_json::json!({
            "roads": {"nodes": self.roads.nodes.len(), "edges": self.roads.edges.len(), "length_m": road_m.round()},
            "buildings": self.buildings.len(),
            "rooms": self.buildings.iter().map(|b| b.floors.iter().map(|f| f.rooms.len()).sum::<usize>()).sum::<usize>(),
            "places": self.places.len(),
            "obstacles": self.obstacles.len(),
            "entity_obstacles": self.entity_obstacles.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roads_join_and_split_into_junctions() {
        let mut n = RoadNet::default();
        n.add(&[RoadSpec { points: vec![[0.0, 0.0], [100.0, 0.0]], kind: Some("street".into()), width: None, speed: None, oneway: false, bridge: false, name: "Main".into() }]).unwrap();
        // a side street ending on the middle of Main makes a T junction
        n.add(&[RoadSpec { points: vec![[50.0, 60.0], [50.0, 1.0]], kind: Some("lane".into()), width: None, speed: None, oneway: false, bridge: false, name: String::new() }]).unwrap();
        assert_eq!(n.edges.len(), 3, "Main was split in two at the junction");
        let mid = n.nodes.iter().position(|p| dist(*p, [50.0, 0.0]) < 1.0).expect("junction node");
        assert_eq!(n.adj[mid].len(), 3);
        assert!(n.on_road([20.0, 2.0]).is_some());
        assert!(n.on_road([20.0, 9.0]).is_none());
        assert!(RoadNet::default().add(&[RoadSpec { points: vec![[0.0, 0.0], [1.0, 1.0]], kind: Some("canal".into()), width: None, speed: None, oneway: false, bridge: false, name: String::new() }]).unwrap_err().contains("Kinds"));
    }

    #[test]
    fn buildings_block_except_at_doors() {
        let mut w = NavWorld::default();
        w.add_building(Building { id: "inn".into(), name: "The Inn".into(), kind: "tavern".into(), footprint: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]], ..Default::default() }, 50.0).unwrap();
        assert!(w.blocked([5.0, 4.0], 0.3));
        assert!(!w.blocked([5.0, 7.9], 0.3), "the default door is in the south wall");
        assert!(!w.blocked([20.0, 4.0], 0.3));
        assert_eq!(w.find_place("tavern").unwrap().name, "The Inn");
        assert!(w.find_place("the inn/main").is_some());
        let e = w.buildings[0].entrances();
        assert_eq!(e.len(), 1);
        assert!(e[0].2[1] > 8.0, "the outside point is south of the wall");
    }

    #[test]
    fn bad_plans_are_explained() {
        let mut w = NavWorld::default();
        let b = Building { id: "x".into(), floors: vec![Floor { rooms: vec![Room { name: "a".into(), rect: [0.0, 0.0, 4.0, 4.0], ..Default::default() }], doors: vec![Door { pos: [4.0, 2.0], width: 1.0, rooms: ["a".into(), "kitchen".into()], locked: false }], ..Default::default() }], ..Default::default() };
        assert!(w.add_building(b, 0.0).unwrap_err().contains("unknown room 'kitchen'"));
    }
}
