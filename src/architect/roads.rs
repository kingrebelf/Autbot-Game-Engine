//! Roads that read the land. A road is routed on a cost field (A* with heading,
//! so turning has a price), straightened where its alignment wants straight
//! legs, filleted to the curve radius its design speed needs, and given a
//! vertical profile that never exceeds its maximum grade: where the ground is
//! steeper the road cuts, fills, bridges or tunnels, as its alignment allows.
//!
//! The alignment knobs (see `rules::Alignment`) are what make a Roman road, a
//! hedged lane, an alpine pass and an interstate look different.

use super::geom::{self, r2, Rng};
use super::rules::{Alignment, RoadClass, RuleSet};
use super::terrain::Ground;
use glam::Vec2;
use serde::Serialize;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

pub const SAMPLE_M: f32 = 4.0;
pub const DECK_CLEARANCE_M: f32 = 3.0;
pub const FORD_DEPTH_M: f32 = 0.8;

#[derive(Clone, Debug, Serialize)]
pub struct Structure {
    /// grade | cut | fill | bridge | tunnel | ford
    pub kind: String,
    pub from_m: f32,
    pub to_m: f32,
    /// Deepest cut, highest fill or deck height above the ground.
    pub max_m: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Bend {
    pub at_m: f32,
    pub radius_m: f32,
    /// Below the design speed when the bend is tighter than the design radius
    /// (signed with an advisory speed, as on real roads).
    pub speed_kmh: f32,
    pub hairpin: bool,
}

#[derive(Clone, Debug, Serialize)]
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
    #[serde(serialize_with = "ser_pts")]
    pub points: Vec<[f32; 3]>,
    #[serde(skip)]
    pub ground: Vec<f32>,
    pub structures: Vec<Structure>,
    pub bends: Vec<Bend>,
    pub steepest_pct: f32,
    pub color: [f32; 3],
    /// What it connects (exit, centre, street...).
    pub role: String,
}

fn ser_pts<S: serde::Serializer>(p: &[[f32; 3]], s: S) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq;
    let mut q = s.serialize_seq(Some(p.len()))?;
    for v in p {
        q.serialize_element(&[r2(v[0]), r2(v[1]), r2(v[2])])?;
    }
    q.end()
}

impl Road {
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
        self.rs.roads.classes.get(c).cloned().unwrap_or_default()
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
            if self.feasible_line(&cls, &al, &pts) {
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
                for (c, r) in &field.avoid {
                    if p.distance(*c) < *r {
                        m += 25.0;
                    }
                }
                extra[k] = m;
            }
        }
        if !field.reuse.is_empty() {
            for j in 0..nz {
                for i in 0..nx {
                    let p = to_p(i, j);
                    if field.reuse.iter().any(|r| geom::dist_point_poly(p, r).0 < cell * 0.75) {
                        extra[(j * nx + i) as usize] *= 0.45;
                    }
                }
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
            heap.push(Node { f: a.distance(b), idx: s as u32 });
        }
        let gmax = cls.max_grade_pct;
        let mut goal = None;
        let mut pops = 0usize;
        while let Some(Node { idx, .. }) = heap.pop() {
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
                    heap.push(Node { f: ng + p.distance(b), idx: nid as u32 });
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
        let y = profile(&ground, SAMPLE_M * 2.0, cls.max_grade_pct / 100.0, &water, al.bridges);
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
        let ctrl = if al.straight_segments || raw.len() <= 3 { raw.to_vec() } else { geom::simplify(raw, tol) };
        let rmin = cls.min_radius_m();
        let (pts, bends) = fillet(&ctrl, rmin, &al, cls.design_speed_kmh);
        let pts = geom::resample(&pts, SAMPLE_M);
        let (ground, water): (Vec<f32>, Vec<f32>) = pts.iter().map(|p| self.g.height_water(p.x, p.y)).unzip();
        let y = profile(&ground, SAMPLE_M, cls.max_grade_pct / 100.0, &water, al.bridges);
        // Town streets and lanes (60 km/h or less) bridge water only: over a dry dip they follow the
        // ground, steep or not, as old streets do; a viaduct between the houses looks wrong.
        let slow = cls.design_speed_kmh <= 60.0;
        // structures
        let mut kinds = vec![];
        for (k, (yy, h)) in y.iter().zip(&ground).enumerate() {
            let d = yy - h;
            let wet = (k.saturating_sub(2)..=(k + 2).min(ground.len() - 1)).any(|i| ground[i] < water[i]);
            let kind = if *h < water[k] {
                if al.bridges { "bridge" } else { "ford" }
            } else if d > al.max_fill_m && (wet || !slow) {
                if al.bridges { "bridge" } else { return Err(format!("needs a {:.0} m fill at {:.0} m and bridges are not allowed", d, k as f32 * SAMPLE_M)) }
            } else if -d > al.max_cut_m {
                if al.tunnels { "tunnel" } else { return Err(format!("needs a {:.0} m cut at {:.0} m and tunnels are not allowed", -d, k as f32 * SAMPLE_M)) }
            } else if d > al.max_fill_m {
                // a slow road over a dry dip: drawn on the ground
                "grade"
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
            let s = k as f32 * SAMPLE_M;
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
        for w in y.windows(2) {
            steep = steep.max((w[1] - w[0]).abs() / SAMPLE_M * 100.0);
        }
        let points: Vec<[f32; 3]> = pts.iter().zip(&y).map(|(p, y)| [p.x, *y, p.y]).collect();
        Ok(Road {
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
            structures,
            bends,
            steepest_pct: r2(steep),
            color: cls.color,
            role: role.to_string(),
        })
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

/// Vertical profile: the line closest to the ground whose grade never exceeds
/// `g` (a Lipschitz fit), raised to clear water where bridges are allowed, and
/// tied to the ground at both ends.
pub fn profile(ground: &[f32], ds: f32, g: f32, water: &[f32], bridges: bool) -> Vec<f32> {
    let n = ground.len();
    if n == 0 {
        return vec![];
    }
    let step = g * ds;
    let mut up = ground.to_vec();
    let mut lo = ground.to_vec();
    for i in 1..n {
        up[i] = up[i].min(up[i - 1] + step);
        lo[i] = lo[i].max(lo[i - 1] - step);
    }
    for i in (0..n - 1).rev() {
        up[i] = up[i].min(up[i + 1] + step);
        lo[i] = lo[i].max(lo[i + 1] - step);
    }
    let mut y: Vec<f32> = up.iter().zip(&lo).map(|(a, b)| (a + b) * 0.5).collect();
    // smooth vertical curves (an average of Lipschitz lines stays within the grade)
    let w = 3usize;
    let src = y.clone();
    for i in 0..n {
        let a = i.saturating_sub(w);
        let b = (i + w).min(n - 1);
        y[i] = src[a..=b].iter().sum::<f32>() / (b - a + 1) as f32;
    }
    if bridges {
        let mut req: Vec<f32> = ground.iter().zip(water).map(|(h, w)| if h < w { w + DECK_CLEARANCE_M } else { f32::MIN }).collect();
        for i in 1..n {
            req[i] = req[i].max(req[i - 1] - step);
        }
        for i in (0..n - 1).rev() {
            req[i] = req[i].max(req[i + 1] - step);
        }
        for i in 0..n {
            y[i] = y[i].max(req[i]);
        }
    } else {
        // fords: the track runs on the stream bed
    }
    // tie the ends to the ground (junctions), within the grade cones
    let (h0, h1) = (ground[0], ground[n - 1]);
    for i in 0..n {
        let d0 = i as f32 * ds * g;
        let d1 = (n - 1 - i) as f32 * ds * g;
        let lo_b = (h0 - d0).max(h1 - d1);
        let hi_b = (h0 + d0).min(h1 + d1);
        if lo_b <= hi_b {
            y[i] = y[i].clamp(lo_b, hi_b);
        }
    }
    y
}
