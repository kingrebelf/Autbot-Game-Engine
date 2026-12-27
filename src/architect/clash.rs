//! What must never be seen in a finished town or city: buildings and car parks on a road, a kerb across another road's
//! lanes, and two roads laid along the same strip. Looks at several plans at once, because a city is many plans and the
//! faults sit where they meet.

use super::geom::{self, Obb};
use super::grading::stations;
use super::junctions::separated;
use super::roads::Road;
use super::settlement::SettlementPlan;
use glam::Vec2;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Serialize)]
pub struct Clash {
    /// `building_on_road`, `parking_on_road`, `kerb_across_lanes`, `doubled_road`, `step_between_roads`, `loose_end`, `width_step` or
    /// `buildings_overlap`
    pub kind: &'static str,
    pub pos: [f32; 2],
    /// metres of kerb or road concerned (0 for buildings)
    pub length_m: f32,
    pub what: String,
    /// the plans it is between (the same twice where it is inside one)
    #[serde(skip)]
    pub plans: [String; 2],
}

struct Line<'a> {
    plan: &'a str,
    road: &'a Road,
    pts: Vec<Vec2>,
    s: Vec<f32>,
}

/// Role of the roads that stand for the ways of a highway network.
pub const NETWORK: &str = "network";
const CELL: f32 = 40.0;
/// Shortest stretch of kerb or doubled road worth reporting.
const LEAST_M: f32 = 5.0;

struct Index {
    cells: HashMap<(i32, i32), Vec<(usize, usize)>>,
}

impl Index {
    fn new(lines: &[Line]) -> Index {
        let mut cells: HashMap<(i32, i32), Vec<(usize, usize)>> = HashMap::new();
        for (k, l) in lines.iter().enumerate() {
            let r = l.road.width_m * 0.5;
            for i in 1..l.pts.len() {
                let (lo, hi) = (l.pts[i - 1].min(l.pts[i]) - r, l.pts[i - 1].max(l.pts[i]) + r);
                for x in (lo.x / CELL).floor() as i32..=(hi.x / CELL).floor() as i32 {
                    for z in (lo.y / CELL).floor() as i32..=(hi.y / CELL).floor() as i32 {
                        cells.entry((x, z)).or_default().push((k, i));
                    }
                }
            }
        }
        Index { cells }
    }

    fn at(&self, p: Vec2) -> &[(usize, usize)] {
        self.cells.get(&((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32)).map_or(&[], |v| v)
    }

    fn near(&self, o: &Obb) -> Vec<(usize, usize)> {
        let c = o.corners();
        let (lo, hi) = c.iter().fold((c[0], c[0]), |(a, b), p| (a.min(*p), b.max(*p)));
        let mut out = vec![];
        for x in (lo.x / CELL).floor() as i32..=(hi.x / CELL).floor() as i32 {
            for z in (lo.y / CELL).floor() as i32..=(hi.y / CELL).floor() as i32 {
                out.extend(self.cells.get(&(x, z)).into_iter().flatten().copied());
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// The roads near `p`: how far off, the end point of their nearest piece, and whether `p` lies past the end of the
/// road, on from it, not beside it.
fn nearest(lines: &[Line], index: &Index, p: Vec2) -> BTreeMap<usize, (f32, usize, bool)> {
    let mut out: BTreeMap<usize, (f32, usize, bool)> = BTreeMap::new();
    for &(j, m) in index.at(p) {
        let o = &lines[j].pts;
        let (d, t) = geom::dist_point_seg(p, o[m - 1], o[m]);
        if out.get(&j).is_none_or(|b| d < b.0) {
            out.insert(j, (d, m, t <= 0.0 && m == 1 || t >= 1.0 && m + 1 == o.len()));
        }
    }
    out
}

/// The clashes among finished plans (name, plan), each reported once. How the ways of one highway network join is the
/// network's own business (`highways`), so those are only held against everything else.
pub fn find(plans: &[(&str, &SettlementPlan)]) -> Vec<Clash> {
    let lines: Vec<Line> = plans
        .iter()
        .flat_map(|(n, p)| p.roads.iter().map(move |r| (*n, r)))
        .filter(|(_, r)| r.points.len() > 1 && r.class != "path")
        .map(|(plan, road)| {
            let pts = road.xz();
            Line { plan, road, s: stations(&pts), pts }
        })
        .collect();
    let index = Index::new(&lines);
    let name = |l: &Line| format!("{} {} of {}", l.road.label, l.road.id, l.plan);
    let mut out = vec![];

    // ---- buildings and car parks on roads
    let mut on_road = |kind, plan: &str, o: &Obb, slack: f32, what: String| {
        let o = Obb { half: (o.half - slack).max(Vec2::splat(0.05)), ..*o };
        let hit = index.near(&o).into_iter().find(|&(k, i)| {
            let l = &lines[k];
            !separated(l.road, l.s[i]) && o.hits_segment(l.pts[i - 1], l.pts[i], l.road.width_m * 0.5)
        });
        if let Some((k, _)) = hit {
            out.push(Clash { kind, pos: o.c.into(), length_m: 0.0, what: format!("{what} stands on {}", name(&lines[k])), plans: [plan.into(), lines[k].plan.into()] });
        }
    };
    for (n, p) in plans {
        for b in &p.buildings {
            on_road("building_on_road", n, &b.obb, 0.2, format!("{} #{} of {n}", b.label, b.id));
        }
        for f in p.features.iter().filter(|f| f.kind == "parking") {
            let o = Obb { c: Vec2::new(f.pos[0], f.pos[2]), half: Vec2::new(f.size[0], f.size[2]) * 0.5, angle: f.yaw_deg.to_radians() };
            on_road("parking_on_road", n, &o, 1.0, format!("a car park of {n}"));
        }
    }

    // ---- buildings of different plans in each other
    let mut cells: HashMap<(i32, i32), Vec<(usize, Obb, String)>> = HashMap::new();
    for (k, (n, p)) in plans.iter().enumerate() {
        for b in &p.buildings {
            let o = Obb { half: (b.obb.half - 0.2).max(Vec2::splat(0.05)), ..b.obb };
            let r = o.half.length();
            let (lo, hi) = (((o.c - r) / CELL).floor().as_ivec2(), ((o.c + r) / CELL).floor().as_ivec2());
            let who = format!("{} #{} of {n}", b.label, b.id);
            let mut hit = None;
            for x in lo.x..=hi.x {
                for z in lo.y..=hi.y {
                    let v = cells.entry((x, z)).or_default();
                    hit = hit.or_else(|| v.iter().find(|(j, q, _)| *j != k && q.overlaps(&o)).map(|q| (q.0, q.2.clone())));
                    v.push((k, o, who.clone()));
                }
            }
            if let Some((j, h)) = hit {
                out.push(Clash { kind: "buildings_overlap", pos: o.c.into(), length_m: 0.0, what: format!("{who} stands in {h}"), plans: [(*n).into(), plans[j].0.into()] });
            }
        }
    }

    // ---- kerbs across lanes and doubled roads, walked a metre at a time
    for (k, l) in lines.iter().enumerate() {
        let r = l.road;
        let apart = |j: usize| j != k && (l.plan != lines[j].plan || r.role != NETWORK);
        let half = r.width_m * 0.5;
        let len = *l.s.last().unwrap();
        // (against which road) -> metres so far, first place
        let mut kerb: HashMap<usize, (f32, Vec2)> = HashMap::new();
        let mut along: HashMap<usize, (f32, Vec2)> = HashMap::new();
        for n in 0..=(len as usize) {
            let s = n as f32;
            if separated(r, s) {
                continue;
            }
            let i = l.s.partition_point(|&d| d < s).clamp(1, l.s.len() - 1);
            let (p, dir) = geom::poly_at(&l.pts, s);
            let out = Vec2::new(-dir.y, dir.x);
            let y = r.points[i][1];
            let level = |j: usize, m: usize| (lines[j].road.points[m][1] - y).abs() < 3.0 && !separated(lines[j].road, lines[j].s[m]);
            // the edge of this road, on both sides, where it is not opened for a junction (highways have no kerb)
            for side in [-1.0f32, 1.0] {
                if r.role == NETWORK || r.mouths.iter().filter(|m| m.side == side).any(|m| m.edge(s).is_some()) {
                    continue;
                }
                let q = p + out * side * (half - 0.3);
                for (j, (d, m, past)) in nearest(&lines, &index, q) {
                    let o = &lines[j];
                    // inside the lanes of the other, not just on its pavement
                    let lanes = o.road.width_m * 0.5 - o.road.drawn_sidewalk() - 0.6;
                    if apart(j) && !past && d < lanes && level(j, m) {
                        kerb.entry(j).or_insert((0.0, q)).0 += 1.0;
                    }
                }
            }
            // another road under this one, going the same way
            for (j, (d, m, past)) in nearest(&lines, &index, p) {
                let o = &lines[j];
                let same = (o.pts[m] - o.pts[m - 1]).normalize_or_zero().dot(dir).abs() > 0.94;
                if j < k && apart(j) && !past && same && d < (o.road.width_m + r.width_m) * 0.5 - 1.0 && level(j, m) {
                    along.entry(j).or_insert((0.0, p)).0 += 1.0;
                }
            }
        }
        for (j, (m, q)) in kerb {
            if m >= LEAST_M {
                out.push(Clash { kind: "kerb_across_lanes", pos: q.into(), length_m: m, what: format!("the edge of {} runs across the lanes of {}", name(l), name(&lines[j])), plans: [l.plan.into(), lines[j].plan.into()] });
            }
        }
        for (j, (m, q)) in along {
            // (roads that go on into each other share a little at the joint)
            if m >= 4.0 * LEAST_M {
                out.push(Clash { kind: "doubled_road", pos: q.into(), length_m: m, what: format!("{} runs along on {}", name(l), name(&lines[j])), plans: [l.plan.into(), lines[j].plan.into()] });
            }
        }
    }
    // ---- roads that meet in plan but not in height: a wall across the way
    for (k, l) in lines.iter().enumerate() {
        let n = l.pts.len();
        for i in [0, n - 1] {
            if separated(l.road, l.s[i]) {
                continue;
            }
            let (p, y) = (l.pts[i], l.road.points[i][1]);
            let step = nearest(&lines, &index, p).into_iter().filter(|&(j, (d, m, _))| j != k && d < 0.5 && !separated(lines[j].road, lines[j].s[m])).map(|(j, (_, m, _))| {
                let o = &lines[j];
                let t = geom::dist_point_seg(p, o.pts[m - 1], o.pts[m]).1.clamp(0.0, 1.0);
                (o.road.points[m - 1][1] * (1.0 - t) + o.road.points[m][1] * t - y, j)
            });
            // (it is enough to come level with one of them: another may pass over or under)
            if let Some((dy, j)) = step.min_by(|a, b| a.0.abs().total_cmp(&b.0.abs())).filter(|s| s.0.abs() > 1.0) {
                // two ends that meet are one fault
                let both = [0, lines[j].pts.len() - 1].iter().any(|&e| lines[j].pts[e].distance(p) < 0.5);
                if !both || k < j {
                    out.push(Clash { kind: "step_between_roads", pos: p.into(), length_m: dy.abs(), what: format!("{} and {} meet {:.1} m apart in height", name(l), name(&lines[j]), dy.abs()), plans: [l.plan.into(), lines[j].plan.into()] });
                }
            }
        }
    }
    // ---- ends of streets that lead nowhere, and roads that go on into each other with a step in their kerbs
    for (k, l) in lines.iter().enumerate().filter(|(_, l)| l.road.role != NETWORK) {
        for last in [false, true] {
            let i = if last { l.pts.len() - 1 } else { 0 };
            if separated(l.road, l.s[i]) {
                continue;
            }
            let p = l.pts[i];
            let met: Vec<usize> = nearest(&lines, &index, p).into_iter().filter(|&(j, (d, ..))| j != k && d < lines[j].road.width_m * 0.5 && super::ends::meets(&l.pts, last, &lines[j].pts, lines[j].road.width_m * 0.5)).map(|(j, _)| j).collect();
            // (a turning place, or a kerb led round the end, is an end; tracks and lanes of earth just stop)
            let closed = l.road.finish[usize::from(last)].is_some() || !l.road.has_heads();
            if met.is_empty() && !closed {
                out.push(Clash { kind: "loose_end", pos: p.into(), length_m: 0.0, what: format!("{} ({}) ends in the open ({:.0} m long, {:.1} m from the next road)", name(l), l.road.role, l.s[l.s.len() - 1], nearest(&lines, &index, p).iter().filter(|n| *n.0 != k).map(|n| n.1.0).fold(99.0, f32::min)), plans: [l.plan.into(), l.plan.into()] });
            }
            // (more than two make a junction, whose corners take up the difference)
            for j in met.iter().copied().filter(|_| met.len() == 1) {
                let o = &lines[j];
                let Some(end) = [false, true].into_iter().find(|&e| o.pts[if e { o.pts.len() - 1 } else { 0 }].distance(p) < 0.6) else { continue };
                let out_of = |l: &Line, last: bool| if last { l.pts[l.pts.len() - 1] - l.pts[l.pts.len() - 2] } else { l.pts[0] - l.pts[1] }.normalize_or_zero();
                let at = |l: &Line, last: bool| { let len = l.s[l.s.len() - 1]; l.road.shape(if last { len } else { 0.0 }, len) };
                let (a, b) = (at(l, last), at(o, end));
                let dw = (a.inner - b.inner).abs().max((a.walk - b.walk).abs());
                if (k < j || o.road.role == NETWORK) && out_of(l, last).dot(out_of(o, end)) < super::grading::STRAIGHT_ON && dw > 0.3 {
                    out.push(Clash { kind: "width_step", pos: p.into(), length_m: dw, what: format!("the kerbs of {} and {}, which go on from each other, are {dw:.1} m out of line", name(l), name(o)), plans: [l.plan.into(), o.plan.into()] });
                }
            }
        }
    }
    out.sort_by(|a, b| a.kind.cmp(b.kind).then(a.pos[0].total_cmp(&b.pos[0])).then(a.what.cmp(&b.what)));
    out
}
