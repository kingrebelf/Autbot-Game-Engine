//! The walking network: sidewalks, the corners joining them at junctions, and crossings (at junctions and
//! mid-block), as one connected graph, and in the form navigation takes (`nav_add` footpaths).

use super::geom::{self, xz};
use super::*;

#[derive(Clone, Debug, Serialize)]
pub struct WalkEdge {
    pub a: usize,
    pub b: usize,
    pub points: Vec<Vec3>,
    /// sidewalk | corner | crossing | path
    pub kind: &'static str,
    pub crossing: Option<CrossingId>,
    pub road: Option<RoadId>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct WalkGraph {
    pub nodes: Vec<Vec3>,
    pub edges: Vec<WalkEdge>,
}

impl WalkGraph {
    fn node(&mut self, p: Vec3, index: &mut HashMap<(i32, i32), Vec<usize>>) -> usize {
        let k = ((p.x / 2.0).floor() as i32, (p.z / 2.0).floor() as i32);
        for dx in -1..=1 {
            for dz in -1..=1 {
                for &i in index.get(&(k.0 + dx, k.1 + dz)).into_iter().flatten() {
                    if xz(self.nodes[i]).distance(xz(p)) < 0.75 {
                        return i;
                    }
                }
            }
        }
        self.nodes.push(p);
        index.entry(k).or_default().push(self.nodes.len() - 1);
        self.nodes.len() - 1
    }

    /// Number of connected pieces.
    pub fn components(&self) -> usize {
        self.pieces().len()
    }

    /// The connected pieces: how many places each has, and one of them. The largest first.
    pub fn pieces(&self) -> Vec<(usize, Vec3)> {
        let mut parent: Vec<usize> = (0..self.nodes.len()).collect();
        fn f(p: &mut [usize], i: usize) -> usize {
            let mut r = i;
            while p[r] != r {
                p[r] = p[p[r]];
                r = p[r];
            }
            r
        }
        for e in &self.edges {
            let (a, b) = (f(&mut parent, e.a), f(&mut parent, e.b));
            parent[a] = b;
        }
        let mut size = vec![0; self.nodes.len()];
        (0..self.nodes.len()).for_each(|i| size[f(&mut parent, i)] += 1);
        let mut out: Vec<(usize, Vec3)> = size.into_iter().zip(&self.nodes).filter(|(n, _)| *n > 0).map(|(n, p)| (n, *p)).collect();
        out.sort_by_key(|p| std::cmp::Reverse(p.0));
        out
    }
}

impl RoadNetwork {
    /// The walking graph, assembled from each road's sidewalks and each junction's corners and crossings.
    pub fn walk_graph(&self) -> WalkGraph {
        let mut g = WalkGraph::default();
        let mut index = HashMap::new();
        for r in self.roads_iter() {
            // crossing points split the sidewalks
            for sw in &r.sidewalks {
                if sw.points.len() < 2 {
                    continue;
                }
                let mut cuts: Vec<f32> = vec![];
                let mut marks: Vec<(f32, CrossingId)> = vec![];
                for x in &r.crossings {
                    let end = if sw.side < 0 { x.points[0] } else { x.points[1] };
                    let (_, s, _) = geom::project(&sw.points, xz(end));
                    cuts.push(s);
                    marks.push((s, x.id));
                }
                cuts.sort_by(|a, b| a.total_cmp(b));
                let len = geom::length(&sw.points);
                let mut s0 = 0.0;
                for s in cuts.into_iter().chain(std::iter::once(len)) {
                    if s - s0 > 0.3 {
                        let pts = geom::slice(&sw.points, s0, s);
                        let (a, b) = (g.node(pts[0], &mut index), g.node(*pts.last().unwrap(), &mut index));
                        g.edges.push(WalkEdge { a, b, points: pts, kind: if sw.side == 0 { "path" } else { "sidewalk" }, crossing: None, road: Some(r.id) });
                    }
                    s0 = s;
                }
                let _ = marks;
            }
            for x in &r.crossings {
                let (pl, pr) = (x.points[0], x.points[1]);
                // to the sidewalk centrelines
                let (kl, kr) = (r.sidewalks.iter().find(|s| s.side < 0), r.sidewalks.iter().find(|s| s.side > 0));
                let a = kl.map(|s| geom::project(&s.points, xz(pl)).2).unwrap_or(pl);
                let b = kr.map(|s| geom::project(&s.points, xz(pr)).2).unwrap_or(pr);
                let (na, nb) = (g.node(a, &mut index), g.node(b, &mut index));
                g.edges.push(WalkEdge { a: na, b: nb, points: vec![a, b], kind: "crossing", crossing: Some(x.id), road: Some(r.id) });
            }
        }
        for j in self.junctions_iter() {
            for c in &j.corners {
                let (a, b) = (g.node(c[0], &mut index), g.node(c[1], &mut index));
                if a != b {
                    g.edges.push(WalkEdge { a, b, points: vec![c[0], c[1]], kind: "corner", crossing: None, road: None });
                }
            }
            for x in &j.crossings {
                // a junction crossing joins the two sidewalk ends of its leg
                let Some(r) = self.road(x.road) else { continue };
                let leg = j.legs.iter().find(|l| l.road == x.road);
                let at_b = leg.map(|l| l.at_b).unwrap_or(false);
                let ends: Vec<Vec3> = r.sidewalks.iter().filter(|s| s.side != 0 && s.points.len() >= 2).map(|s| if at_b { *s.points.last().unwrap() } else { s.points[0] }).collect();
                if ends.len() == 2 {
                    let (a, b) = (g.node(ends[0], &mut index), g.node(ends[1], &mut index));
                    g.edges.push(WalkEdge { a, b, points: vec![ends[0], ends[1]], kind: "crossing", crossing: Some(x.id), road: Some(x.road) });
                }
            }
            // footpaths meet at the junction centre: join them to the nearest sidewalk end
            let paths: Vec<&Road> = j.legs.iter().filter_map(|l| self.road(l.road)).filter(|r| !r.profile.vehicles).collect();
            if !paths.is_empty() {
                let c = j.pos;
                let cn = g.node(c, &mut index);
                let mut best: Option<(f32, Vec3)> = None;
                for l in &j.legs {
                    if let Some(r) = self.road(l.road).filter(|r| r.profile.vehicles) {
                        for s in &r.sidewalks {
                            if s.points.len() >= 2 {
                                let e = if l.at_b { *s.points.last().unwrap() } else { s.points[0] };
                                let d = xz(e).distance(xz(c));
                                if best.is_none_or(|b| d < b.0) {
                                    best = Some((d, e));
                                }
                            }
                        }
                    }
                }
                if let Some((_, e)) = best {
                    let en = g.node(e, &mut index);
                    if en != cn {
                        g.edges.push(WalkEdge { a: cn, b: en, points: vec![c, e], kind: "corner", crossing: None, road: None });
                    }
                }
            }
        }
        g
    }

    /// Sidewalks, corners and crossings as navigation footpaths (for nav_add): walkers then use them.
    pub fn nav_footpaths(&self) -> Vec<crate::nav::world::RoadSpec> {
        let g = self.walk_graph();
        g.edges
            .iter()
            .filter(|e| e.kind != "path")
            .map(|e| crate::nav::world::RoadSpec {
                points: e.points.iter().map(|p| [geom::r2(p.x), geom::r2(p.z)]).collect(),
                kind: Some("footpath".into()),
                width: Some(1.8),
                speed: None,
                oneway: false,
                bridge: false,
                name: match e.road {
                    Some(r) => format!("rn:walk:{}:{}", r.0, e.kind),
                    None => format!("rn:walk:corner"),
                },
            })
            .collect()
    }

    /// The vehicle roads as navigation road specs (centrelines with class, speed and one-way).
    pub fn nav_roads(&self) -> Vec<crate::nav::world::RoadSpec> {
        self.roads_iter()
            .filter(|r| r.profile.vehicles)
            .map(|r| {
                let kind = match r.profile.class.as_str() {
                    "motorway" => "motorway",
                    "highway" => "highway",
                    "main" => "road",
                    "lane" => "lane",
                    "track" => "track",
                    _ => "street",
                };
                let back = r.profile.lanes_back > 0;
                let fwd = r.profile.lanes_fwd > 0;
                let pts: Vec<[f32; 2]> = if fwd { r.centre.iter().map(|p| [geom::r2(p.x), geom::r2(p.z)]).collect() } else { r.centre.iter().rev().map(|p| [geom::r2(p.x), geom::r2(p.z)]).collect() };
                crate::nav::world::RoadSpec {
                    points: pts,
                    kind: Some(kind.into()),
                    width: Some(r.profile.half_carriageway(self.config.left_hand) * 2.0),
                    speed: Some(r.profile.speed),
                    oneway: !(fwd && back),
                    bridge: r.structures.iter().any(|s| s.kind == StructureKind::Bridge),
                    name: format!("rn:road:{}", r.id.0),
                }
            })
            .collect()
    }
}
