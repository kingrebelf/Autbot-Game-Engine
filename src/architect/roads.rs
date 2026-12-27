//! Roads that read the land. A road is routed on a cost field (A* with heading,
//! so turning has a price), straightened where its alignment wants straight
//! legs, filleted to the curve radius its design speed needs, and given a
//! vertical profile that never exceeds its maximum grade: where the ground is
//! steeper the road cuts, fills, bridges or tunnels, as its alignment allows.
//!
//! The alignment knobs (see `rules::Alignment`) are what make a Roman road, a
//! hedged lane, an alpine pass and an interstate look different.

use super::geom::{self, r2, Rng};
use super::grading;
use super::rules::{Alignment, RoadClass, RuleSet};
use super::terrain::Ground;
use glam::Vec2;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

pub const SAMPLE_M: f32 = 4.0;
pub const DECK_CLEARANCE_M: f32 = 3.0;
pub const FORD_DEPTH_M: f32 = 0.8;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Structure {
    /// grade | cut | fill | bridge | tunnel | ford
    pub kind: String,
    pub from_m: f32,
    pub to_m: f32,
    /// Deepest cut, highest fill or deck height above the ground.
    pub max_m: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Bend {
    pub at_m: f32,
    pub radius_m: f32,
    /// Below the design speed when the bend is tighter than the design radius
    /// (signed with an advisory speed, as on real roads).
    pub speed_kmh: f32,
    pub hairpin: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Road {
    pub id: usize,
    pub class: String,
    pub label: String,
    pub width_m: f32,
    /// traffic lanes (0 = an unmarked lane or path) and the sidewalk on each side
    pub lanes: u32,
    pub sidewalk_m: f32,
    pub surface: String,
    pub design_speed_kmh: f32,
    pub max_grade_pct: f32,
    pub alignment: String,
    pub length_m: f32,
    /// Centreline [x, y, z] every few metres; y is the finished road surface.
    pub points: Vec<[f32; 3]>,
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub ground: Vec<f32>,
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub water: Vec<f32>,
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub junction: Vec<bool>,
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub alignment_rules: Alignment,
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub(super) mouths: Vec<super::junctions::Mouth>,
    /// Which way the road runs on through its first and last point, where another goes on from it there: both end
    /// square to the same direction, so that nothing stays open between them in a bend.
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub(super) through: [Option<[f32; 2]>; 2],
    /// What the kerbs do at its two ends (ends.rs).
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub(super) finish: [Option<super::ends::Finish>; 2],
    pub structures: Vec<Structure>,
    pub bends: Vec<Bend>,
    pub steepest_pct: f32,
    pub color: [f32; 3],
    /// What it connects (exit, centre, street...).
    pub role: String,
}

impl Road {
    /// The land under the road was reshaped: measure its cuts and fills again.
    pub(super) fn reground(&mut self, g: &dyn Ground) {
        self.ground = self.points.iter().map(|p| g.height(p[0], p[2])).collect();
        let _ = self.measure(false);
    }

    pub(super) fn drawn_sidewalk(&self) -> f32 {
        if self.sidewalk_m > 0.2 && self.width_m > 2.0 * self.sidewalk_m + 2.5 { self.sidewalk_m } else { 0.0 }
    }

    pub fn xz(&self) -> Vec<Vec2> {
        self.points.iter().map(|p| Vec2::new(p[0], p[2])).collect()
    }
}

/// Speed a bend of radius r allows (inverse of RoadClass::min_radius_m).
pub fn speed_for_radius(r: f32) -> f32 {
    // solve V^2 = 127 R (0.06 + f(V)), f = 0.19 - V/1600 (+0.06 below 30)
    let mut v = 30.0f32;
    for _ in 0..30 {
        let f = (0.19 - v / 1600.0).clamp(0.08, 0.32) + if v < 30.0 { 0.06 } else { 0.0 };
        v = (127.0 * r * (0.06 + f)).sqrt();
    }
    v
}

// ------------------------------------------------------------------ routing

#[derive(Clone, Copy, PartialEq)]
struct Node {
    f: f32,
    /// cost of the way there when it was put on the heap
    g: f32,
    idx: u32,
}
impl Eq for Node {}
impl Ord for Node {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.partial_cmp(&self.f).unwrap_or(Ordering::Equal)
    }
}
impl PartialOrd for Node {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

const DIRS: [(i32, i32); 16] = [(1, 0), (2, 1), (1, 1), (1, 2), (0, 1), (-1, 2), (-1, 1), (-2, 1), (-1, 0), (-2, -1), (-1, -1), (-1, -2), (0, -1), (1, -2), (1, -1), (2, -1)];

/// Things the router should steer round or prefer.
#[derive(Default)]
pub struct CostField {
    /// Cells to avoid (buildings, squares): [centre, radius].
    pub avoid: Vec<(Vec2, f32)>,
    /// Existing roads to reuse cheaply (organic growth joins old lanes).
    pub reuse: Vec<Vec<Vec2>>,
}

pub struct Router<'a> {
    pub g: &'a dyn Ground,
    pub rs: &'a RuleSet,
    pub seed: u64,
}

impl Router<'_> {
    fn class(&self, c: &str) -> RoadClass {
        let mut cls = self.rs.roads.classes.get(c).cloned().unwrap_or_default();
        if matches!(c, "highway" | "motorway") || cls.design_speed_kmh >= 90.0 {
            cls.max_grade_pct = cls.max_grade_pct.min(6.0);
        } else if cls.lanes > 0 || c == "street" {
            cls.max_grade_pct = cls.max_grade_pct.min(8.0);
        }
        cls
    }
    fn align(&self, c: &RoadClass) -> Alignment {
        self.rs.roads.alignments.get(&c.alignment).cloned().unwrap_or_default()
    }

    /// Route a raw path from a to b. Returns grid points.
    pub fn route(&self, class: &str, a: Vec2, b: Vec2, field: &CostField) -> Option<Vec<Vec2>> {
        let cls = self.class(class);
        let al = self.align(&cls);
        if al.snap_heading_deg > 0.0 {
            // survey-grid roads: an L along the grid if it is buildable
            let corner = Vec2::new(b.x, a.y);
            let pts = vec![a, corner, b];
            let clear = |(c, r): &(Vec2, f32)| pts.windows(2).all(|w| geom::dist_point_seg(*c, w[0], w[1]).0 >= *r);
            if field.avoid.iter().all(clear) && self.feasible_line(&cls, &al, &pts) {
                return Some(pts);
            }
        }
        let dist = a.distance(b);
        let margin = (dist * 0.35).max(120.0);
        let lo = a.min(b) - Vec2::splat(margin);
        let hi = a.max(b) + Vec2::splat(margin);
        let mut cell = self.rs.roads.router_cell_m.max(2.0);
        let span = (hi - lo).max_element();
        if span / cell > 240.0 {
            cell = span / 240.0;
        }
        let nx = ((hi.x - lo.x) / cell).ceil() as i32 + 1;
        let nz = ((hi.y - lo.y) / cell).ceil() as i32 + 1;
        let to_p = |i: i32, j: i32| lo + Vec2::new(i as f32, j as f32) * cell;
        let to_c = |p: Vec2| (((p.x - lo.x) / cell).round() as i32, ((p.y - lo.y) / cell).round() as i32);
        // per-cell terrain, water depth, wander and avoidance cost
        let n = (nx * nz) as usize;
        let mut h = vec![0.0f32; n];
        let mut wv = vec![0.0f32; n];
        let mut extra = vec![1.0f32; n];
        let wseed = self.seed ^ geom::hash_str(&cls.alignment);
        for j in 0..nz {
            for i in 0..nx {
                let p = to_p(i, j);
                let k = (j * nx + i) as usize;
                (h[k], wv[k]) = self.g.height_water(p.x, p.y);
                let mut m = 1.0;
                if al.wander > 0.0 {
                    m += al.wander * 2.0 * geom::value_noise(p.x / al.wander_scale_m.max(10.0), p.y / al.wander_scale_m.max(10.0), wseed);
                }
                extra[k] = m;
            }
        }
        // Only the cells round a building or an old road are asked how far they are from it. (Every cell against every
        // one of them was most of the time a town took to plan.)
        let cells_in = |lo_p: Vec2, hi_p: Vec2| {
            let (a, b) = ((lo_p - lo) / cell, (hi_p - lo) / cell);
            let (i0, i1) = ((a.x.floor() as i32 - 1).max(0), (b.x.ceil() as i32 + 1).min(nx - 1));
            let (j0, j1) = ((a.y.floor() as i32 - 1).max(0), (b.y.ceil() as i32 + 1).min(nz - 1));
            (j0..=j1).flat_map(move |j| (i0..=i1).map(move |i| (i, j)))
        };
        for (c, r) in &field.avoid {
            for (i, j) in cells_in(*c - Vec2::splat(*r), *c + Vec2::splat(*r)) {
                if to_p(i, j).distance(*c) < *r {
                    extra[(j * nx + i) as usize] += 25.0;
                }
            }
        }
        if !field.reuse.is_empty() {
            let reach = cell * 0.75;
            let mut near = vec![false; n];
            for w in field.reuse.iter().flat_map(|r| r.windows(2)) {
                for (i, j) in cells_in(w[0].min(w[1]) - Vec2::splat(reach), w[0].max(w[1]) + Vec2::splat(reach)) {
                    let k = (j * nx + i) as usize;
                    near[k] = near[k] || geom::dist_point_seg(to_p(i, j), w[0], w[1]).0 < reach;
                }
            }
            for (e, _) in extra.iter_mut().zip(&near).filter(|(_, near)| **near) {
                *e *= 0.45;
            }
        }
        let (si, sj) = to_c(a);
        let (ti, tj) = to_c(b);
        let inside = |i: i32, j: i32| i >= 0 && j >= 0 && i < nx && j < nz;
        if !inside(si, sj) || !inside(ti, tj) {
            return None;
        }
        let nd = DIRS.len() as i32;
        let total = (n as i32 * nd) as usize;
        let mut gcost = vec![f32::MAX; total];
        let mut prev = vec![u32::MAX; total];
        let mut heap = BinaryHeap::new();
        let sid = |i: i32, j: i32, d: i32| ((j * nx + i) * nd + d) as usize;
        for d in 0..nd {
            let s = sid(si, sj, d);
            gcost[s] = 0.0;
            heap.push(Node { f: a.distance(b), g: 0.0, idx: s as u32 });
        }
        let gmax = cls.max_grade_pct;
        let mut goal = None;
        let mut pops = 0usize;
        while let Some(Node { idx, g: g_then, .. }) = heap.pop() {
            // a better way there was found since, and has been followed already
            if g_then > gcost[idx as usize] {
                continue;
            }
            pops += 1;
            if pops > 4_000_000 {
                break;
            }
            let idx = idx as usize;
            let d = (idx as i32) % nd;
            let c = (idx as i32) / nd;
            let (i, j) = (c % nx, c / nx);
            if i == ti && j == tj {
                goal = Some(idx);
                break;
            }
            let g0 = gcost[idx];
            let h0 = h[c as usize];
            for (nd_i, (di, dj)) in DIRS.iter().enumerate() {
                let (ni, nj) = (i + di, j + dj);
                if !inside(ni, nj) {
                    continue;
                }
                let k = (nj * nx + ni) as usize;
                let len = ((di * di + dj * dj) as f32).sqrt() * cell;
                let h1 = h[k];
                let grade = (h1 - h0).abs() / len * 100.0;
                let mut cost = len * al.length_cost;
                cost += len * al.grade_cost * (grade - al.comfort_grade_pct).max(0.0);
                if grade > gmax {
                    let excess = (grade - gmax) / 100.0 * len;
                    cost += al.earthwork_cost * excess * 20.0;
                    if !al.switchbacks && grade > gmax * 3.0 {
                        cost += len * 50.0;
                    }
                }
                let depth = wv[k] - h1;
                if depth > 0.0 {
                    if !al.bridges && depth > FORD_DEPTH_M {
                        continue;
                    }
                    cost += al.water_cost * len;
                }
                cost *= extra[k];
                // turning
                let dd = (nd_i as i32 - d).rem_euclid(nd);
                let dd = dd.min(nd - dd);
                let turn_deg = dd as f32 * 22.5;
                if turn_deg > 100.0 && !al.switchbacks {
                    continue;
                }
                cost += turn_deg * al.turn_cost;
                let nid = sid(ni, nj, nd_i as i32);
                let ng = g0 + cost;
                if ng < gcost[nid] {
                    gcost[nid] = ng;
                    prev[nid] = idx as u32;
                    let p = to_p(ni, nj);
                    heap.push(Node { f: ng + p.distance(b), g: ng, idx: nid as u32 });
                }
            }
        }
        let mut cur = goal?;
        let mut cells = vec![];
        loop {
            let c = cur as i32 / nd;
            cells.push(to_p(c % nx, c / nx));
            let p = prev[cur];
            if p == u32::MAX {
                break;
            }
            cur = p as usize;
        }
        cells.reverse();
        if let Some(f) = cells.first_mut() {
            *f = a;
        }
        if let Some(l) = cells.last_mut() {
            *l = b;
        }
        if al.straight_segments {
            cells = self.straighten(&cls, &al, &cells);
        }
        Some(cells)
    }

    /// Can this polyline carry the road with cuts and fills inside the alignment's limits?
    fn feasible_line(&self, cls: &RoadClass, al: &Alignment, pts: &[Vec2]) -> bool {
        let s = geom::resample(pts, SAMPLE_M * 2.0);
        let (ground, water): (Vec<f32>, Vec<f32>) = s.iter().map(|p| self.g.height_water(p.x, p.y)).unzip();
        if !al.bridges && ground.iter().zip(&water).any(|(h, w)| w - h > FORD_DEPTH_M) {
            return false;
        }
        let slow = cls.design_speed_kmh <= 60.0;
        let y = grading::profile(&s, &ground, &water, cls, al.bridges);
        y.iter().zip(&ground).all(|(y, h)| {
            let d = y - h;
            (d <= al.max_fill_m || al.bridges || slow) && (-d <= al.max_cut_m || al.tunnels)
        })
    }

    /// Greedy line-of-sight straightening (Roman roads, boulevards).
    fn straighten(&self, cls: &RoadClass, al: &Alignment, p: &[Vec2]) -> Vec<Vec2> {
        let mut out = vec![p[0]];
        let mut i = 0;
        while i < p.len() - 1 {
            let mut j = p.len() - 1;
            while j > i + 1 {
                if self.feasible_line(cls, al, &[p[i], p[j]]) {
                    break;
                }
                j -= 1;
            }
            out.push(p[j]);
            i = j;
        }
        out
    }

    /// From a raw path to a finished road: simplify, fillet bends, profile.
    pub fn build(&self, id: usize, class: &str, raw: &[Vec2], role: &str) -> Result<Road, String> {
        let cls = self.class(class);
        let al = self.align(&cls);
        if raw.len() < 2 {
            return Err("road needs two points".into());
        }
        let tol = (self.rs.roads.router_cell_m * 0.6).max(1.5);
        let mut ctrl = if al.straight_segments || raw.len() <= 3 { raw.to_vec() } else { geom::simplify(raw, tol) };
        // The corner of a survey-grid L coincides with an endpoint
        // on an axis-aligned road. Never fillet a zero-length leg.
        ctrl.dedup_by(|a, b| a.distance_squared(*b) < 1e-6);
        if ctrl.len() < 2 {
            return Err("road needs two distinct points".into());
        }
        let (pts, bends) = fillet(&ctrl, cls.min_radius_m(), &al, cls.design_speed_kmh);
        self.finish(id, class, cls, al, &pts, bends, role)
    }

    /// A road along a line already as smooth as it should be, kept exactly (its junctions lie on it).
    pub fn build_line(&self, id: usize, class: &str, line: &[Vec2], role: &str) -> Result<Road, String> {
        let cls = self.class(class);
        let al = self.align(&cls);
        let mut pts = line.to_vec();
        pts.dedup_by(|a, b| a.distance_squared(*b) < 1e-6);
        if pts.len() < 2 {
            return Err("road needs two distinct points".into());
        }
        self.finish(id, class, cls, al, &pts, vec![], role)
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(&self, id: usize, class: &str, cls: RoadClass, al: Alignment, pts: &[Vec2], bends: Vec<Bend>, role: &str) -> Result<Road, String> {
        let pts = geom::resample(pts, SAMPLE_M);
        let (ground, water): (Vec<f32>, Vec<f32>) = pts.iter().map(|p| self.g.height_water(p.x, p.y)).unzip();
        let y = grading::profile(&pts, &ground, &water, &cls, al.bridges);
        let points = pts.iter().zip(&y).map(|(p, y)| [p.x, *y, p.y]).collect();
        let mut road = Road {
            id,
            class: class.to_string(),
            label: cls.label.clone(),
            width_m: cls.total_width(),
            lanes: cls.lanes,
            sidewalk_m: cls.sidewalk_m,
            surface: cls.surface.clone(),
            design_speed_kmh: cls.design_speed_kmh,
            max_grade_pct: cls.max_grade_pct,
            alignment: cls.alignment.clone(),
            length_m: r2(geom::poly_len(&pts)),
            points,
            ground,
            water,
            junction: vec![false; pts.len()],
            alignment_rules: al,
            mouths: vec![],
            through: [None; 2],
            finish: [None; 2],
            structures: vec![],
            bends,
            steepest_pct: 0.0,
            color: cls.color,
            role: role.to_string(),
        };
        road.measure(true)?;
        Ok(road)
    }

    /// Route and build in one go, with the class's own alignment, then fall back
    /// to a gentler alignment if the first is unbuildable.
    pub fn road(&self, id: usize, class: &str, a: Vec2, b: Vec2, field: &CostField, role: &str) -> Result<Road, String> {
        let raw = self.route(class, a, b, field).ok_or("no route")?;
        self.build(id, class, &raw, role)
    }

    pub fn rng(&self, salt: u64) -> Rng {
        Rng::new(self.seed).derive(salt)
    }
}

/// Fillet each corner with the design radius, or the largest radius the legs
/// allow. Returns sampled points and the bends.
fn fillet(ctrl: &[Vec2], rmin: f32, al: &Alignment, speed: f32) -> (Vec<Vec2>, Vec<Bend>) {
    if ctrl.len() < 3 {
        return (ctrl.to_vec(), vec![]);
    }
    let mut out = vec![ctrl[0]];
    let mut bends = vec![];
    let mut s_acc = 0.0;
    let mut last = ctrl[0];
    for i in 1..ctrl.len() - 1 {
        let (a, b, c) = (ctrl[i - 1], ctrl[i], ctrl[i + 1]);
        let th = geom::turn_angle(a, b, c);
        if th < 0.02 {
            continue;
        }
        let avail = (a.distance(b) * 0.5).min(b.distance(c) * 0.5);
        let half = (th * 0.5).tan().max(1e-4);
        let hairpin = th > 100f32.to_radians() && al.switchbacks;
        let want = if hairpin { al.hairpin_radius_m.max(rmin.min(al.hairpin_radius_m * 3.0)) } else { rmin };
        let r = want.min(avail / half).max(0.5);
        let t = r * half;
        let u = (a - b).normalize();
        let v = (c - b).normalize();
        let p0 = b + u * t;
        let p1 = b + v * t;
        // arc centre along the bisector
        let bis = (u + v).normalize_or_zero();
        let centre = b + bis * (r / (th * 0.5).cos().max(1e-4));
        s_acc += last.distance(p0);
        out.push(p0);
        let a0 = (p0 - centre).y.atan2((p0 - centre).x);
        let mut a1 = (p1 - centre).y.atan2((p1 - centre).x);
        let cross = (b - a).perp_dot(c - b);
        // sweep in the turning direction
        if cross > 0.0 {
            while a1 < a0 {
                a1 += std::f32::consts::TAU;
            }
        } else {
            while a1 > a0 {
                a1 -= std::f32::consts::TAU;
            }
        }
        let arc_len = (a1 - a0).abs() * r;
        let n = ((arc_len / 2.0).ceil() as usize).clamp(2, 200);
        for k in 1..=n {
            let ang = a0 + (a1 - a0) * k as f32 / n as f32;
            out.push(centre + Vec2::new(ang.cos(), ang.sin()) * r);
        }
        let bend_speed = if r + 0.01 < rmin { speed_for_radius(r).min(speed) } else { speed };
        bends.push(Bend { at_m: r2(s_acc + arc_len * 0.5), radius_m: r2(r), speed_kmh: r2(bend_speed), hairpin });
        s_acc += arc_len;
        last = p1;
    }
    out.push(*ctrl.last().unwrap());
    (out, bends)
}

impl Road {
    /// Refresh quantities after the junctions have been levelled. A street already
    /// accepted by the router may need extra earthwork to meet its neighbours.
    pub(super) fn measure(&mut self, strict: bool) -> Result<(), String> {
        let dist = grading::stations(&self.xz());
        let y: Vec<_> = self.points.iter().map(|p| p[1]).collect();
        let (ground, water, al) = (&self.ground, &self.water, &self.alignment_rules);
        let slow = self.design_speed_kmh <= 60.0;
        // structures
        let mut kinds = vec![];
        for (k, (yy, h)) in y.iter().zip(ground).enumerate() {
            let d = yy - h;
            let wet = (k.saturating_sub(2)..=(k + 2).min(ground.len() - 1)).any(|i| ground[i] < water[i]);
            let kind = if *h < water[k] {
                if al.bridges { "bridge" } else { "ford" }
            } else if d > al.max_fill_m && (wet || !slow) && (al.bridges || strict) {
                if al.bridges { "bridge" } else { return Err(format!("needs a {:.0} m fill at {:.0} m and bridges are not allowed", d, dist[k])) }
            } else if -d > al.max_cut_m && (al.tunnels || strict) {
                if al.tunnels { "tunnel" } else { return Err(format!("needs a {:.0} m cut at {:.0} m and tunnels are not allowed", -d, dist[k])) }
            } else if d > 0.3 {
                "fill"
            } else if d < -0.3 {
                "cut"
            } else {
                "grade"
            };
            kinds.push((kind, d.abs()));
        }
        let mut structures: Vec<Structure> = vec![];
        for (k, (kind, m)) in kinds.iter().enumerate() {
            let s = dist[k];
            match structures.last_mut() {
                Some(last) if last.kind == *kind => {
                    last.to_m = s;
                    last.max_m = last.max_m.max(*m);
                }
                _ => structures.push(Structure { kind: kind.to_string(), from_m: s, to_m: s, max_m: *m }),
            }
        }
        structures.retain(|s| s.kind != "grade");
        for s in structures.iter_mut() {
            s.from_m = r2(s.from_m);
            s.to_m = r2(s.to_m);
            s.max_m = r2(s.max_m);
        }
        let mut steep = 0.0f32;
        for (w, ds) in y.windows(2).zip(dist.windows(2)) {
            steep = steep.max((w[1] - w[0]).abs() / (ds[1] - ds[0]).max(0.001) * 100.0);
        }
        self.structures = structures;
        self.steepest_pct = r2(steep);
        Ok(())
    }
}
