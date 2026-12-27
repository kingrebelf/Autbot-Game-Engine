//! The ground that goes with buildings: front paths, drives, patios, kitchen gardens, fences, hedges, trees,
//! car parks and the furnishing of squares.
//!
//! What a yard holds follows the era, the region, the household and the shape of its plot. Everything flat or
//! low is drawn into one mesh per patch of town (`YardSpec`, recipe letter `y`), so a street of gardens costs a
//! handful of draws; trees and benches are entities of their own.

use super::draw::Painter;
use super::terraces::turned;
use super::geom::{self, Obb};
use super::kit::{self, FenceSpec, Kb, Mat};
use super::settlement::{SettlementPlan, Site, Square};
use crate::treegen::Mesh;
use glam::{Vec2, Vec3, Vec3Swizzles};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Size of the patches yards are drawn in.
const PATCH: f32 = 72.0;

/// The patches a piece of ground lies in.
pub(super) fn patches_of(o: &Obb) -> impl Iterator<Item = (i32, i32)> + use<> {
    let r = Vec2::splat(o.half.length() + 8.0);
    let (lo, hi) = (((o.c - r) / PATCH).floor().as_ivec2(), ((o.c + r) / PATCH).floor().as_ivec2());
    (lo.x..=hi.x).flat_map(move |x| (lo.y..=hi.y).map(move |y| (x, y)))
}

/// The patch whose yards stand as an entity at `p`.
pub(super) fn patch_at(p: Vec2) -> (i32, i32) {
    let c = (p / PATCH).floor().as_ivec2();
    (c.x, c.y)
}

/// The yards of one patch of town, in metres from the patch's origin.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct YardSpec {
    pub region: String,
    pub strips: Vec<Strip>,
    pub fences: Vec<FenceSpec>,
}

/// A paved, planted or painted piece of ground: rows of points across it, laid on the land.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Strip {
    /// a road surface ("gravel", "stone_paving", "crop:2"...), or "paint"
    pub s: String,
    pub rows: Vec<Vec<[f32; 3]>>,
}

pub fn yard(s: &YardSpec) -> Mesh {
    let mut k = Kb::default();
    for t in &s.strips {
        strip_mesh(&mut k, t, &s.region);
    }
    let mut m = k.m;
    for f in &s.fences {
        m.append(&kit::fence(f));
    }
    m
}

fn strip_mesh(k: &mut Kb, t: &Strip, region: &str) {
    let paint = t.s == "paint";
    let m = match t.s.as_str() {
        // (road paint: like the asphalt under it it is drawn nearer in depth, or the asphalt would hide it)
        "paint" => Mat::new(crate::roadnet::draw::M_MARK, [0.82, 0.82, 0.8]),
        s => kit::road_material(s, region),
    };
    // (nobody drives over a yard in one line: no ruts)
    let m = if m.id == kit::M_DIRT { Mat { layer: m.layer | 4, ..m } } else { m };
    let skirt = if t.s.starts_with("crop:") || t.s == "grass" { 0.25 } else { 0.18 };
    let edge = if matches!(t.s.as_str(), "asphalt" | "concrete" | "stone_paving" | "flags" | "squares" | "composite") { Mat::new(kit::M_CURB, [0.55, 0.54, 0.52]) } else { m };
    let (nr, nc) = (t.rows.len(), t.rows.first().map_or(0, |r| r.len()));
    if nr < 2 || nc < 2 || t.rows.iter().any(|r| r.len() != nc) {
        return;
    }
    let p = |i: usize, j: usize| Vec3::from(t.rows[i][j]);
    let o = p(0, 0);
    let across = (p(0, nc - 1) - o).normalize_or(Vec3::X);
    let along = (p(nr - 1, 0) - o).normalize_or(Vec3::Z);
    // (paint wears by the place it lies at, not every line alike)
    let uv = |q: Vec3| if paint { [q.x, q.z] } else { [(q - o).dot(across), (q - o).dot(along)] };
    for i in 0..nr - 1 {
        for j in 0..nc - 1 {
            let q = [p(i, j), p(i, j + 1), p(i + 1, j + 1), p(i + 1, j)];
            let n = (q[2] - q[0]).cross(q[1] - q[3]).normalize_or(Vec3::Y);
            k.quad_uv(q, q.map(uv), if n.y < 0.0 { -n } else { n }, &m, [1.0; 4]);
        }
    }
    if paint {
        return;
    }
    // the edge goes down into the ground
    let mut rim: Vec<Vec3> = (0..nc).map(|j| p(0, j)).collect();
    rim.extend((1..nr).map(|i| p(i, nc - 1)));
    rim.extend((0..nc - 1).rev().map(|j| p(nr - 1, j)));
    rim.extend((0..nr - 1).rev().map(|i| p(i, 0)));
    let mid = (p(0, 0) + p(nr - 1, nc - 1)) * 0.5;
    for w in rim.windows(2) {
        let (a, b) = (w[0], w[1]);
        let d = b - a;
        let mut n = d.cross(Vec3::Y).normalize_or(Vec3::X);
        if n.dot(a - mid) < 0.0 {
            n = -n;
        }
        let l = d.length();
        k.quad_uv([a, b, b - Vec3::Y * skirt, a - Vec3::Y * skirt], [[0.0, 0.0], [l, 0.0], [l, skirt], [0.0, skirt]], n, &edge, [1.0, 1.0, 0.7, 0.7]);
    }
}

/// How people in a place treat the ground round their houses.
struct Habit {
    old: bool,
    cars: bool,
    path: &'static str,
    drive: &'static str,
    /// fence along the sides and back, and along the street ("" = open)
    back: &'static [&'static str],
    front: &'static [&'static str],
    /// kitchen gardens behind the house
    kitchen: bool,
    trees: &'static [&'static str],
    fruit: &'static str,
    /// share of the plots with a tree in front
    leafy: f32,
}

fn habit(era: &str, region: &str) -> Habit {
    let old = matches!(era, "prehistoric" | "ancient" | "medieval" | "early_modern");
    let cars = era == "modern";
    let trees: &[&str] = match region {
        "north_america" => &["tree:maple", "tree:oak2", "tree:maple", "tree:birch2"],
        "oceania" => &["tree:fig", "tree:acacia", "tree:oak2"],
        "mediterranean" => &["tree:fig", "tree:oak2", "tree:scots_pine"],
        "middle_east" | "north_africa" => &["tree:date_palm", "tree:fig", "tree:acacia"],
        "sub_saharan_africa" => &["tree:acacia", "tree:mahogany", "tree:fig"],
        "south_asia" | "south_east_asia" => &["tree:fig", "tree:coconut_palm", "tree:mahogany"],
        "east_asia" => &["tree:maple", "tree:scots_pine", "tree:bamboo"],
        "latin_america" => &["tree:fan_palm", "tree:fig", "tree:mahogany"],
        "nordic" | "northern_europe" | "eastern_europe" => &["tree:birch2", "tree:birch", "tree:spruce2", "tree:maple"],
        _ => &["tree:birch2", "tree:oak2", "tree:maple", "tree:beech"],
    };
    let dry = matches!(region, "middle_east" | "north_africa");
    let walled = dry || matches!(region, "south_asia" | "latin_america" | "mediterranean");
    let (back, front): (&[&str], &[&str]) = match (old, region) {
        _ if era == "prehistoric" => (&["wattle"], &[""]),
        (_, "middle_east" | "north_africa") => (&["mud_wall"], &["mud_wall"]),
        (true, "east_asia") => (&["mud_wall", "wattle"], &[""]),
        (true, _) if walled => (&["stone"], &[""]),
        (true, _) => (&["wattle", "wattle", "hedge", "stone"], &[""]),
        (false, "north_america" | "oceania") => (&["board", "board", "hedge", ""], &["", "", "", "", "picket", "low_hedge"]),
        (false, "east_asia") => (&["block_wall"], &["block_wall", "block_wall", "low_hedge"]),
        (false, _) if walled => (&["block_wall"], &["block_wall", "railing"]),
        (false, _) => (&["board", "hedge", "brick_wall"], &["brick_wall", "low_hedge", "hedge", "railing", ""]),
    };
    Habit {
        old,
        cars,
        path: match era {
            "prehistoric" | "medieval" => "dirt",
            "ancient" | "early_modern" | "industrial" => "stone_paving",
            _ if region == "north_america" => "concrete",
            _ => "stone_paving",
        },
        drive: if region == "north_america" { "concrete" } else { "asphalt" },
        back,
        front,
        kitchen: matches!(era, "medieval" | "early_modern") || era == "ancient" && !walled,
        trees,
        fruit: if walled || matches!(region, "sub_saharan_africa" | "south_east_asia") { "tree:fig" } else { "tree:dwarf_birch" },
        leafy: if old { 0.1 } else if dry { 0.3 } else { 0.55 },
    }
}

/// A tree to be planted: where, which, how big.
struct Plant(Vec2, &'static str, f32);

struct Yards<'p, 'e> {
    pt: &'p mut Painter<'e>,
    /// the streets with pavements: middle line at the height of the slabs, half the width, and the corners of the box round the line
    walks: Vec<(Vec<Vec3>, f32, [Vec2; 2])>,
    patches: BTreeMap<(i32, i32), (Vec<(String, Vec<Vec<Vec3>>)>, Vec<(String, Vec<Vec3>, u64)>)>,
    plants: Vec<Plant>,
    /// only the ground of these patches, no trees or benches (None: everything)
    only: Option<&'p HashSet<(i32, i32)>>,
    fences: Vec<(Vec2, Vec2)>,
    /// the ground is a plane here (terraces.rs `even`): paving lies right on it
    even: bool,
    /// how far paving may go on under the slabs without coming out at the kerb
    under: f32,
    /// what `surround` has paved: middle, reach and outline
    filled: Vec<(Vec2, f32, Vec<[f32; 2]>)>,
}

/// Plots begin this far behind the back edge of the pavement (settlement.rs, the plots along a street).
const PLOT_GAP: f32 = 0.5;

/// The height of a sheet of paving as it is drawn: a grid of points with flat triangles between them. What is painted
/// on it takes its height from here; painted by the ground under the sheet, the lines sank into it on every slope.
pub(super) struct Sheet {
    /// a corner, and the steps from point to point along the rows and across them
    o: Vec2,
    along: Vec2,
    across: Vec2,
    /// points across
    m: usize,
    h: Vec<f32>,
}

impl Sheet {
    /// From rows of points at even distances.
    fn new(rows: &[Vec<Vec3>]) -> Sheet {
        let o = rows[0][0].xz();
        Sheet { o, along: rows[1][0].xz() - o, across: rows[0][1].xz() - o, m: rows[0].len(), h: rows.iter().flatten().map(|p| p.y).collect() }
    }

    fn at(&self, p: Vec2) -> f32 {
        let of = |axis: Vec2, n: usize| {
            let u = ((p - self.o).dot(axis) / axis.length_squared()).clamp(0.0, (n - 1) as f32);
            let i = (u as usize).min(n - 2);
            (i, u - i as f32)
        };
        let ((i, u), (j, v)) = (of(self.along, self.h.len() / self.m), of(self.across, self.m));
        let h = |i: usize, j: usize| self.h[i * self.m + j];
        let (a, b, c, d) = (h(i, j), h(i, j + 1), h(i + 1, j + 1), h(i + 1, j));
        // whichever way the square is cut in two
        let one = if u < v { a + (b - a) * v + (c - b) * u } else { a + (d - a) * u + (c - d) * v };
        let two = if u + v < 1.0 { a + (d - a) * u + (b - a) * v } else { c + (b - c) * (1.0 - u) + (d - c) * (1.0 - v) };
        one.max(two)
    }
}

/// Where cars go from the street to a plot, in the frame of the lot (street at -z).
#[derive(Clone, Copy)]
struct Drive {
    x: [f32; 2],
    /// where the paving ends, and what it may rise over at most on its way up to the pavement
    end: f32,
    lip: f32,
    surface: &'static str,
    lift: f32,
}

/// Where a drive crosses the pavement of a street: how far along the street, on which side, half its width.
pub(super) struct Crossing {
    pub s: f32,
    pub side: f32,
    pub half: f32,
}

/// The drives of a plan by building. Worked out before the streets are drawn, so that their kerbs are low there.
#[derive(Default)]
pub(super) struct Drives(HashMap<usize, Drive>);

impl Drives {
    /// `near`: whether what stands on this ground is wanted.
    pub(super) fn new(e: &dyn super::draw::Canvas, era: &str, region: &str, plan: &SettlementPlan, near: &(dyn Fn(&Obb) -> bool + Sync)) -> Drives {
        use rayon::prelude::*;
        let h = habit(era, region);
        if h.old {
            return Drives::default();
        }
        let ground = e.ground_fn();
        let found = plan.buildings.par_iter().filter(|b| has_yard(b)).filter_map(|b| {
            let lot = b.lot.filter(|o| near(o))?;
            let d = if b.category == "residential" && b.floors < 4 { home_drive(&h, b, &lot, &*ground) } else { works_drive(&h, b, &lot) };
            Some((b.id, d?))
        });
        Drives(found.collect())
    }

    /// Where the drives cross the pavements, street by street.
    pub(super) fn crossings(&self, plan: &SettlementPlan) -> Vec<Vec<Crossing>> {
        let mut ways: Vec<(Vec2, f32)> = vec![];
        for b in &plan.buildings {
            if let (Some(d), Some(lot)) = (self.0.get(&b.id), b.lot) {
                ways.push((lot.to_world(Vec2::new((d.x[0] + d.x[1]) * 0.5, -lot.half.y - PLOT_GAP)), ((d.x[1] - d.x[0]) * 0.5).min(3.0)));
            }
        }
        for f in plan.features.iter().filter(|f| f.kind == "drive") {
            let o = drive_box(f);
            ways.extend([-1.0, 1.0].map(|e| (o.to_world(Vec2::new(o.half.x * e, 0.0)), (o.half.y - 0.2).max(1.0))));
        }
        plan.roads
            .iter()
            .map(|r| {
                if r.drawn_sidewalk() <= 0.0 {
                    return vec![];
                }
                let (l, hw) = (r.xz(), r.width_m * 0.5);
                let (lo, hi) = l.iter().fold((Vec2::MAX, Vec2::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
                let on = |p: Vec2| {
                    if p.distance(p.clamp(lo, hi)) > hw + 1.0 {
                        return None;
                    }
                    let (d, s) = geom::dist_point_poly(p, &l);
                    let (q, t) = geom::poly_at(&l, s);
                    (d < hw + 1.0).then(|| (d, s, Vec2::new(-t.y, t.x).dot(p - q).signum()))
                };
                // (a hydrant stands on a slab at its full height)
                let hydrants: Vec<_> = plan.features.iter().filter(|f| f.kind == "hydrant").filter_map(|f| on(Vec2::new(f.pos[0], f.pos[2]))).collect();
                ways.iter()
                    .filter_map(|(p, half)| on(*p).filter(|w| w.0 > hw - 1.0).map(|(_, s, side)| Crossing { s, side, half: *half }))
                    .filter(|c| !hydrants.iter().any(|(_, s, side)| *side == c.side && (s - c.s).abs() < c.half + 1.3))
                    .collect()
            })
            .collect()
    }
}

/// The ground of a car park's way in, longest along x.
fn drive_box(f: &super::settlement::Feature) -> Obb {
    super::settlement::obb_from(Vec2::new(f.pos[0], f.pos[2]), f.size[0], f.size[2], f.yaw_deg.to_radians())
}

/// Whether the lines of a car park are drawn here. The road network (src/roadnet) paints the others.
pub(crate) fn paints_lot(era: &str, f: &super::settlement::Feature) -> bool {
    era == "modern" && f.kind == "parking" && f.size[0].min(f.size[2]) > 11.0
}

fn has_yard(b: &Site) -> bool {
    !matches!(b.form.as_str(), "park" | "pitch" | "construction_site" | "rail_yard" | "airfield" | "airport") && !b.stilts
}

/// The way to a house's garage, or beside the house where there is room for a car.
fn home_drive(h: &Habit, b: &Site, lot: &Obb, ground: &dyn Fn(f32, f32) -> f32) -> Option<Drive> {
    let hx = lot.half.x;
    let bc = lot.to_local(b.obb.c);
    let bh = b.obb.half;
    let front = bc.y - bh.y;
    let gap = front + lot.half.y + 0.6;
    if !h.cars || gap <= 2.0 {
        return None;
    }
    let drive = |x: [f32; 2], end: f32, lip: f32| Some(Drive { x, end, lip, surface: h.drive, lift: 0.07 });
    if matches!(b.building.as_str(), "suburban_house" | "bungalow" | "townhouse_modern" | "luxury_villa" | "eco_house") {
        let mut spec = super::draw::kit_spec(b);
        let out = b.obb.to_world(Vec2::new(0.0, -bh.y - 1.0));
        spec.door_drop = ((b.floor_y - ground(out.x, out.y)) * 10.0).round() / 10.0;
        if let Some([gx, gz, gw]) = kit::garages(&spec).first().copied() {
            return drive([bc.x + gx - gw * 0.5 - 0.2, bc.x + gx + gw * 0.5 + 0.2], bc.y + gz - 0.05, bc.y + gz);
        }
    }
    let (l, rr) = (bc.x - bh.x + hx, hx - bc.x - bh.x);
    let mut r = Dice(b.seed ^ 0xD21E);
    if l.max(rr) >= 2.7 {
        let x = if l > rr { [bc.x - bh.x - 2.7, bc.x - bh.x - 0.2] } else { [bc.x + bh.x + 0.2, bc.x + bh.x + 2.7] };
        drive(x, bc.y + bh.y * 0.3, bc.y)
    } else if gap > 5.4 && r.chance(0.6) {
        drive(if r.chance(0.5) { [-hx + 0.4, -hx + 3.0] } else { [hx - 3.0, hx - 0.4] }, front - 0.5, front)
    } else {
        None
    }
}

/// The way in to a parking garage, or past a bigger building to the car park behind it.
fn works_drive(h: &Habit, b: &Site, lot: &Obb) -> Option<Drive> {
    let (hx, hz) = (lot.half.x, lot.half.y);
    let bc = lot.to_local(b.obb.c);
    let bh = b.obb.half;
    let (front, back) = (bc.y - bh.y, bc.y + bh.y);
    if b.form == "parking" {
        let [a, z] = kit::garage_drive(bh.x * 2.0);
        return Some(Drive { x: [bc.x + a, bc.x + z], end: front - 0.05, lip: front, surface: "asphalt", lift: 0.085 });
    }
    if !h.cars || hz - back < 11.0 {
        return None;
    }
    let (left, right) = (bc.x - bh.x + hx, hx - bc.x - bh.x);
    let x = if left > right { [-hx + 0.2, -hx + left - 0.2] } else { [hx - right + 0.2, hx - 0.2] };
    (x[1] - x[0] > 2.6).then_some(Drive { x, end: back + 0.5, lip: back, surface: "asphalt", lift: 0.06 })
}

impl Yards<'_, '_> {
    fn patch(&mut self, p: Vec2) -> &mut (Vec<(String, Vec<Vec<Vec3>>)>, Vec<(String, Vec<Vec3>, u64)>) {
        let c = (p / PATCH).floor().as_ivec2();
        self.patches.entry((c.x, c.y)).or_default()
    }

    fn y(&self, p: Vec2) -> f32 {
        self.pt.e.ground(p.x, p.y)
    }

    /// How far out from a wall, from `from` to at most `to`, a plot is level enough to pave: `row` gives the two ends of
    /// a line across it in the frame of the lot.
    fn level(&self, lot: &Obb, row: impl Fn(f32) -> [Vec2; 2], from: f32, to: f32) -> f32 {
        const STEP_M: f32 = 1.5;
        let heights = |t: f32| { let [a, b] = row(t); [0.02, 0.25, 0.5, 0.75, 0.98].map(|f| self.y(lot.to_world(a.lerp(b, f)))) };
        let mut last = heights(from);
        let mut t = from;
        while t + STEP_M < to {
            let next = heights(t + STEP_M);
            // (steeper than one in three no car or person stands)
            if last.iter().zip(&next).any(|(a, b)| (a - b).abs() > STEP_M / 3.0) {
                return (t - 1.0).max(from);
            }
            (t, last) = (t + STEP_M, next);
        }
        to
    }

    /// Ground covered from `a` to `b`, `w` wide.
    fn strip(&mut self, surface: &str, a: Vec2, b: Vec2, w: f32, lift: f32) -> Option<Sheet> {
        let l = a.distance(b);
        if l < 0.3 || w < 0.05 {
            return None;
        }
        let d = (b - a) / l;
        let s = d.perp();
        let step = if surface.starts_with("crop:") { 3.0 } else { 1.5 };
        let n = (l / step).ceil().max(1.0) as usize;
        let m = (w / step).ceil().max(1.0) as usize;
        // (a big town's yards are millions of heights: on all cores)
        let rows: Vec<Vec<Vec3>> = {
            use rayon::prelude::*;
            let ground = self.pt.e.ground_fn();
            let at = |i: usize, j: usize| {
                let p = a + d * (l * i as f32 / n as f32) + s * (w * (j as f32 / m as f32 - 0.5));
                // over the bumps between the points
                let e = if self.even { 0.0 } else { step * 0.35 };
                // (but not over its edge, where the next lot may lie higher)
                let g = [Vec2::ZERO, d * e, -d * e, s * e, -s * e].iter().map(|o| {
                    let q = p + *o - a;
                    let q = a + d * q.dot(d).clamp(0.0, l) + s * q.dot(s).clamp(-w * 0.5, w * 0.5);
                    ground(q.x, q.y)
                }).fold(f32::MIN, f32::max);
                // (at the top of a retaining wall the ground falls away under the edge of the paving, terraces.rs)
                let back = [d, -d, s, -s].iter().map(|o| p + *o).filter(|q| (0.0..=l).contains(&(*q - a).dot(d)) && (*q - a).dot(s).abs() <= w * 0.5).map(|q| ground(q.x, q.y)).fold(f32::MIN, f32::max);
                let g = if back - g > 0.35 { back } else { g };
                Vec3::new(p.x, g + lift, p.y)
            };
            (0..=n).into_par_iter().map(|i| (0..=m).map(|j| at(i, j)).collect()).collect()
        };
        let sheet = Sheet::new(&rows);
        self.patch((a + b) * 0.5).0.push((surface.into(), rows));
        Some(sheet)
    }

    /// A painted line on a sheet of paving.
    fn line(&mut self, sheet: &Sheet, a: Vec2, b: Vec2, w: f32) {
        let l = a.distance(b);
        if l < 0.1 {
            return;
        }
        let s = (b - a).perp() / l * w * 0.5;
        let n = (l / 0.6).ceil() as usize;
        let rows = (0..=n)
            .map(|i| {
                let p = a.lerp(b, i as f32 / n as f32);
                [p - s, p + s].map(|q| Vec3::new(q.x, sheet.at(q) + 0.02, q.y)).to_vec()
            })
            .collect();
        self.patch((a + b) * 0.5).0.push(("paint".into(), rows));
    }

    /// The way in for cars, up to the pavement.
    fn drive(&mut self, lot: &Obb, d: &Drive) {
        self.area(d.surface, lot, d.x, [-lot.half.y - 0.6, d.end], d.lift);
        self.lip(d.surface, lot, d.x, d.lip, d.lift);
    }

    /// The last metre of a car park's way in (draw.rs lays the rest), up to the pavement if there is one.
    fn way_in(&mut self, o: &Obb) {
        for e in [-1.0f32, 1.0] {
            // (it reaches 30 cm over the back edge of the slabs)
            let at = |back: f32, v: f32| o.to_world(Vec2::new(e * (o.half.x - 0.3 - back), v));
            if self.slab_at(at(0.0, 0.0)).is_none() {
                continue;
            }
            let ground = self.pt.e.ground_fn();
            let n = (o.half.y * 2.0 / 1.5).ceil() as usize;
            let row = |back: f32, slab: bool| -> Vec<Vec3> {
                (0..=n)
                    .map(|j| {
                        let p = at(back, e * o.half.y * (1.0 - 2.0 * j as f32 / n as f32));
                        let y = super::draw::paving_level(&*ground, p, 1.5) + 0.015;
                        Vec3::new(p.x, if slab { self.slab_at(p).map_or(y, |s| s.clamp(y, y + 0.6) + 0.005) } else { y }, p.y)
                    })
                    .collect()
            };
            let rows = vec![row(-0.04, true), row(0.05, true), row(1.2, false)];
            drop(ground);
            self.patch(at(0.0, 0.0)).0.push(("asphalt".into(), rows));
        }
    }

    /// A rectangle of ground in a lot's frame.
    fn area(&mut self, surface: &str, o: &Obb, x: [f32; 2], z: [f32; 2], lift: f32) -> Option<Sheet> {
        if x[1] - x[0] < 0.3 || z[1] - z[0] < 0.3 {
            return None;
        }
        let cx = (x[0] + x[1]) * 0.5;
        self.strip(surface, o.to_world(Vec2::new(cx, z[0])), o.to_world(Vec2::new(cx, z[1])), x[1] - x[0], lift)
    }

    /// What a planted tree stands in: a kerbed pit in paving ("tree_pit") or a ring of bark mulch in grass ("mulch"),
    /// with the two stakes a young tree is tied to when it is one.
    fn tree_foot(&mut self, kind: &str, p: Vec2, on: Option<&Sheet>) {
        if self.only.is_some() {
            return;
        }
        let kind = if super::draw::young(p) { format!("{kind}_staked") } else { kind.to_string() };
        let rim = (0..8).map(|k| p + Vec2::from_angle(k as f32 * std::f32::consts::FRAC_PI_4) * 0.75);
        let posts = std::iter::once(p).chain(rim).map(|q| Vec3::new(q.x, on.map_or_else(|| self.y(q), |s| s.at(q)), q.y)).collect();
        self.patch(p).1.push((kind, posts, (p.x * 8.0) as i64 as u64 ^ ((p.y * 8.0) as i64 as u64) << 20));
    }

    /// The height of the slabs where the back edge of a street's pavement runs past `p`.
    fn slab_at(&self, p: Vec2) -> Option<f32> {
        self.slab_within(p, 0.35)
    }

    /// (`out` is a unit long.) A point of the paving that goes on just under the slabs from `p`, their edge, towards `out`: at a corner, and where
    /// a pavement grows narrower, they end sooner than elsewhere.
    fn under_slabs(&self, p: Vec3, out: Vec2) -> Vec3 {
        let q = p.xz() + out * self.under;
        Vec3::new(q.x, self.slab_within(q, 1.5).filter(|y| (y - p.y).abs() < 0.3).unwrap_or(p.y) - 0.015, q.y)
    }

    fn slab_within(&self, p: Vec2, reach: f32) -> Option<f32> {
        self.walks.iter().find_map(|(l, hw, [lo, hi])| {
            if p.distance(p.clamp(*lo, *hi)) > hw + 1.0 {
                return None;
            }
            let (d, y) = l
                .windows(2)
                .map(|w| {
                    let (a, b) = (w[0].xz(), w[1].xz());
                    let t = ((p - a).dot(b - a) / (b - a).length_squared().max(1e-6)).clamp(0.0, 1.0);
                    (a.lerp(b, t).distance(p), w[0].y + (w[1].y - w[0].y) * t)
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))?;
            ((d - hw).abs() < reach).then_some(y)
        })
    }

    /// Whether the street in front of a lot has a pavement at its edge.
    fn pavement_at(&self, lot: &Obb) -> bool {
        self.slab_at(lot.to_world(Vec2::new(0.0, -lot.half.y - PLOT_GAP))).is_some()
    }

    /// The first metre of paving at the street. The slabs of a pavement lie about 30 cm over the ground beside them,
    /// with a grass bank down to it: the paving rises over the bank to meet them. `end` is where the paving ends.
    fn lip(&mut self, surface: &str, lot: &Obb, x: [f32; 2], end: f32, lift: f32) {
        let z0 = -lot.half.y - PLOT_GAP;
        if x[1] - x[0] < 0.3 || end - 0.05 - z0 < 0.3 || !self.pavement_at(lot) {
            return;
        }
        let n = ((x[1] - x[0]) / 1.5).ceil() as usize;
        let row = |z: f32, slab: bool| -> Vec<Vec3> {
            // (from the far side: the same way round as `strip`, whose other side is not drawn)
            (0..=n)
                .map(|j| {
                    let p = lot.to_world(Vec2::new(x[1] - (x[1] - x[0]) * j as f32 / n as f32, z));
                    let y = self.y(p) + lift + 0.01;
                    let there = || self.slab_at(p).or_else(|| self.slab_at(lot.to_world(lot.to_local(p) + Vec2::Y * 0.3)));
                    // (never a high step, should the street rise away from the plot)
                    Vec3::new(p.x, if slab { there().map_or(y, |s| s.clamp(y, y + 0.6) + 0.005) } else { y }, p.y)
                })
                .collect()
        };
        // (30 cm over the edge of the slabs, which is not everywhere as far from the plot)
        let mut rows = vec![row(z0 - 0.3, true), row(z0 + 0.05, true)];
        // Down to the ground in one even slope, and always over the grass bank, which falls from the slabs to 30 cm under
        // the ground over 2.5 m or less where it is a low one (draw.rs `road_row`).
        const BANK: f32 = LIP_REACH;
        let top = rows[1].clone();
        let reach = (end - 0.05 - z0).min(BANK);
        let steps = (reach / 0.4).ceil() as usize;
        for i in 1..=steps {
            let d = reach * i as f32 / steps as f32;
            let mut r = row(z0 + d, false);
            for (p, t) in r.iter_mut().zip(&top) {
                p.y = p.y.max(t.y - (t.y - p.y + 0.3) * d / BANK + 0.02);
            }
            rows.push(r);
        }
        for j in 0..=n {
            let mut line: Vec<Vec3> = rows[1..].iter().map(|r| r[j]).collect();
            taut(&mut line);
            rows[1..].iter_mut().zip(line).for_each(|(r, p)| r[j] = p);
        }
        let out = lot.to_world(Vec2::new(0.0, -1.0)) - lot.c;
        let under = rows[0].iter().map(|p| self.under_slabs(*p, out)).collect();
        rows.insert(0, under);
        self.patch(lot.to_world(Vec2::new((x[0] + x[1]) * 0.5, z0))).0.push((surface.into(), rows));
    }

    /// The edge of a paved square: carried on to the pavement where a street runs along it, else a granite edging.
    fn border(&mut self, surface: &str, o: &Obb, sheet: &Sheet) {
        let (hx, hz) = (o.half.x, o.half.y);
        let corners = [Vec2::new(-hx, -hz), Vec2::new(hx, -hz), Vec2::new(hx, hz), Vec2::new(-hx, hz)];
        for k in 0..4 {
            let (a, b) = (o.to_world(corners[k]), o.to_world(corners[(k + 1) % 4]));
            let mut out = (b - a).normalize_or_zero().perp();
            if out.dot(a - o.c) < 0.0 {
                out = -out;
            }
            let n = (a.distance(b) / 1.5).ceil().max(1.0) as usize;
            let inner = |i: usize| {
                let p = a.lerp(b, i as f32 / n as f32) - out * 0.05;
                Vec3::new(p.x, sheet.at(p) + 0.012, p.y)
            };
            // where the slabs begin, straight out
            let slabs: Vec<Option<Vec3>> = (0..=n)
                .map(|i| {
                    let p = inner(i);
                    (0..28).map(|t| p.xz() + out * (t as f32 * 0.25)).find(|q| self.slab_at(*q).is_some()).and_then(|q| {
                        let q = q + out * 0.3;
                        let y = self.slab_at(q).or_else(|| self.slab_at(q - out * 0.3))?;
                        ((y - p.y).abs() < 0.3 + 0.1 * q.distance(p.xz())).then(|| Vec3::new(q.x, y + 0.006, q.y))
                    })
                })
                .collect();
            let mut i = 0;
            while i < n {
                let joined = |i: usize| slabs[i].is_some() && slabs[i + 1].is_some();
                let end = (i..n).find(|j| joined(*j) != joined(i)).unwrap_or(n);
                let mid = (inner(i).xz() + inner(end).xz()) * 0.5;
                if joined(i) {
                    let far = (i..=end).filter_map(|j| Some(slabs[j]?.distance(inner(j)))).fold(0.0, f32::max);
                    let m = (far / 1.2).ceil().max(1.0) as usize;
                    // (from the slabs in: the same way round as `strip`, whose other side is not drawn)
                    let row = |(from, to): (Vec3, Vec3)| -> Vec<Vec3> {
                        (0..=m)
                            .map(|t| {
                                let p = from.lerp(to, t as f32 / m as f32);
                                let y = if t == 0 || t == m { p.y } else { p.y.max(self.y(p.xz()) + 0.06) };
                                Vec3::new(p.x, y, p.z)
                            })
                            .collect()
                    };
                    let rows = (i..=end).filter_map(|j| Some(row((slabs[j]?, inner(j))))).collect();
                    // its two ends, over the lawn beside it
                    let ends: Vec<Vec<Vec3>> = [(i, -1.0f32), (end, 1.0)]
                        .into_iter()
                        .filter_map(|(at, side)| {
                            let (from, to) = (slabs[at]?, inner(at));
                            let along = (b - a).normalize_or_zero() * side * 0.06;
                            (from.distance(to) > 0.5).then(|| row((from, to)).into_iter().map(|p| p + Vec3::new(along.x, 0.0, along.y)).collect())
                        })
                        .collect();
                    let patch = self.patch(mid);
                    patch.0.push((surface.into(), rows));
                    patch.1.extend(ends.into_iter().map(|posts| ("edging".into(), posts, i as u64)));
                } else {
                    let posts = (i..=end).map(inner).collect();
                    self.patch(mid).1.push(("edging".into(), posts, i as u64));
                }
                i = end;
            }
        }
    }

    /// What lies between a paved lot and the pavements round it, and is nobody's plot, is paved as well: the corner of a
    /// crossing, the gap beside a slanting street.
    fn surround(&mut self, lot: &Obb, house: &Obb, lots: &Lots, open: &[Obb]) {
        const FAR: f32 = 9.0;
        let reach = lot.half.length() + FAR;
        let open: Vec<&Obb> = open.iter().filter(|o| o.c.distance(lot.c) < reach + o.half.length()).collect();
        let filled: Vec<_> = self.filled.iter().filter(|f| f.0.distance(lot.c) < reach + f.1).collect();
        // (a ring of ways out: along each side, and fanned out round each corner)
        let mut ways: Vec<Option<(Vec2, Vec2, Vec2)>> = vec![];
        let mut fans = vec![];
        for k in [0, 3, 2, 1] {
            let side = turned(lot, k);
            let to = |x: f32, z: f32| side.to_world(Vec2::new(x, z - side.half.y));
            let (hx, out) = (side.half.x, to(0.0, -1.0) - to(0.0, 0.0));
            // (where `lip` has not joined them already)
            let (n, joined) = ((hx * 2.0 / 1.5).ceil().max(1.0) as usize, self.pavement_at(&side));
            let edge: Vec<Vec2> = (0..=n).map(|i| to(hx * (2.0 * i as f32 / n as f32 - 1.0), 0.0)).collect();
            let apart: Vec<bool> = edge.iter().map(|p| !joined || self.slab_at(*p + out * PLOT_GAP).is_none()).collect();
            // (and one place on, or a sliver is left between the two)
            ways.extend((0..=n).map(|i| apart[i.saturating_sub(1)..=(i + 1).min(n)].contains(&true).then_some((edge[i], out, out))));
            let along = to(1.0, 0.0) - to(0.0, 0.0);
            fans.push(ways.len()..ways.len() + 13);
            ways.extend((0..=12).map(|i| {
                let (s, c) = (i as f32 / 12.0 * std::f32::consts::FRAC_PI_2).sin_cos();
                Some((to(hx, 0.0), out * c + along * s, (out + along) * std::f32::consts::FRAC_1_SQRT_2))
            }));
        }
        // from the slabs to the lot, where nothing stands between
        let mut rays: Vec<Option<(Vec3, Vec3)>> = ways.into_iter().map(|w| {
            // (`o`: straight out of the lot)
            let (e, d, o) = w?;
            let mut hit = None;
            for t in (2..(FAR * 5.0) as i32).map(|i| i as f32 * 0.2) {
                let q = e + d * t;
                if self.slab_at(q).is_some() {
                    hit = Some((q, t));
                    break;
                }
                if lots.at(q) || open.iter().any(|o| o.contains(q)) || filled.iter().any(|(c, r, l)| c.distance_squared(q) < r * r && crate::nav::world::point_in_poly(q.into(), l)) {
                    return None;
                }
            }
            let (q, t) = hit?;
            // (well onto them)
            let q = (0..5).map(|i| q + d * (i as f32 * 0.12)).take_while(|q| self.slab_at(*q).is_some()).last()?;
            let y = self.slab_at(q)?;
            // (at the foot of a retaining wall it begins below, else at the paving of the lot)
            let (inside, outside) = (self.y(e - o * 0.4), self.y(e + o * 0.3));
            let foot = if inside - outside > 0.3 {
                Vec3::new(e.x, outside + 0.05, e.y)
            } else {
                // (as far in as the grass bank beside the slabs reaches, or it would lie on the paving of the lot)
                let p = (1..=6).map(|i| e - o * (i as f32 * 0.4)).take_while(|p| house.distance(*p) > 0.1).last().unwrap_or(e);
                Vec3::new(p.x, self.y(p) + 0.05, p.y)
            };
            ((y - foot.y).abs() < 0.8 + 0.3 * t).then(|| (Vec3::new(q.x, y + 0.006, q.y), foot))
        }).collect();
        // (a corner only where streets run along both its sides: beside a neighbour's gap the fan would be a splinter)
        for f in fans {
            if rays[f.clone()].iter().any(|r| r.is_none()) {
                rays[f].fill(None);
            }
        }
        for run in rays.split(|r| r.is_none()) {
            let mut run: Vec<(Vec3, Vec3)> = run.iter().copied().flatten().collect();
            if run.len() < 2 {
                continue;
            }
            let far = run.iter().map(|(a, b)| a.xz().distance(b.xz())).fold(0.0, f32::max);
            let m = (far / 0.6).ceil() as usize;
            // (the ground at the lot is not even: a slope that followed it would lie in folds)
            let feet: Vec<f32> = run.iter().map(|r| r.1.y).collect();
            for (i, r) in run.iter_mut().enumerate() {
                let near = &feet[i.saturating_sub(2)..(i + 3).min(feet.len())];
                r.1.y = r.1.y.max(near.iter().sum::<f32>() / near.len() as f32);
            }
            let row = |&(from, to): &(Vec3, Vec3)| -> Vec<Vec3> {
                let mut line: Vec<Vec3> = (0..=m)
                    .map(|t| {
                        let p = from.lerp(to, t as f32 / m as f32);
                        // over the grass bank that falls from the slabs (as in `lip`)
                        let (g, d) = (self.y(p.xz()) + 0.05, (from.xz().distance(p.xz()) - 0.35).max(0.0));
                        let bank = if d < 2.5 { from.y - (from.y - g + 0.3) * d / 2.5 + 0.02 } else { g };
                        Vec3::new(p.x, if t == 0 { p.y } else if t == m { p.y.max(bank) } else { g.max(bank) }, p.z)
                    })
                    .collect();
                taut(&mut line);
                line.insert(0, self.under_slabs(from, (from - to).xz().normalize_or_zero()));
                line
            };
            let rows: Vec<Vec<Vec3>> = run.iter().map(row).collect();
            let edge: Vec<Vec2> = run.iter().map(|r| r.0.xz()).chain(run.iter().rev().map(|r| r.1.xz())).collect();
            let c = edge.iter().sum::<Vec2>() / edge.len() as f32;
            let reach = edge.iter().map(|p| p.distance(c)).fold(0.0, f32::max);
            self.patch(c).0.push(("squares".into(), rows));
            self.filled.push((c, reach, edge.into_iter().map(Into::into).collect()));
        }
    }

    /// Walls along the edges of a lot that lies higher than the next one (terraces.rs), with a railing where one could
    /// fall.
    fn retain(&mut self, lot: &Obb, lots: &Lots, seed: u64) {
        for k in 0..4 {
            let side = turned(lot, k);
            if self.pavement_at(&side) {
                continue;
            }
            let n = (side.half.x * 2.0 / 1.2).ceil().max(1.0) as usize;
            // the middle of the wall, the height of the ground behind it, and the drop
            let line: Vec<Option<(Vec3, f32)>> = (0..=n)
                .map(|i| {
                    let x = side.half.x * (2.0 * i as f32 / n as f32 - 1.0);
                    let at = |z: f32| side.to_world(Vec2::new(x.clamp(0.1 - side.half.x, side.half.x - 0.1), z - side.half.y));
                    let (p, inside, outside) = (at(0.2), at(0.9), at(-0.3));
                    let (hi, lo) = (self.y(inside), self.y(outside));
                    (hi - lo > if lots.at(outside) { 0.3 } else { 0.5 }).then(|| (Vec3::new(p.x, hi + 0.14, p.y), hi - lo))
                })
                .collect();
            for run in line.split(|p| p.is_none()).filter(|r| r.len() > 1) {
                let run: Vec<(Vec3, f32)> = run.iter().copied().flatten().collect();
                let (a, b) = (run[0].0, run[run.len() - 1].0);
                let posts: Vec<Vec3> = run.iter().map(|p| p.0).collect();
                self.fences.push((a.xz(), b.xz()));
                let high = run.iter().any(|p| p.1 > 0.7);
                let patch = self.patch((a.xz() + b.xz()) * 0.5);
                if high {
                    // (a post every other piece)
                    let last = posts.len() - 1;
                    patch.1.push(("railing".into(), posts.iter().enumerate().filter(|(i, _)| i % 2 == 0 || *i == last).map(|(_, p)| *p).collect(), seed));
                }
                patch.1.push(("retaining".into(), posts, seed));
            }
        }
    }

    fn fence(&mut self, kind: &str, a: Vec2, b: Vec2, seed: u64) {
        let l = a.distance(b);
        if kind.is_empty() || l < 0.8 {
            return;
        }
        self.fences.push((a, b));
        let posts = posts(a, b, &|p| self.y(p));
        self.patch((a + b) * 0.5).1.push((kind.into(), posts, seed));
    }

    /// The same at a height of its own.
    fn run(&mut self, kind: &str, a: Vec2, b: Vec2, seed: u64, y: &dyn Fn(Vec2) -> f32) {
        if a.distance(b) > 0.8 {
            self.fences.push((a, b));
            self.patch((a + b) * 0.5).1.push((kind.into(), posts(a, b, y), seed));
        }
    }

    fn finish(self) {
        let Yards { pt, patches, plants, only, .. } = self;
        for ((cx, cz), (strips, fences)) in patches {
            if only.is_some_and(|o| !o.contains(&(cx, cz))) {
                continue;
            }
            let c = (Vec2::new(cx as f32, cz as f32) + 0.5) * PATCH;
            let origin = Vec3::new(c.x, pt.e.ground(c.x, c.y), c.y);
            let spec = {
                let f = pt.e.local_frame(origin);
                // centimetres are enough, and keep the recipe short
                let q = |p: Vec3| f(p).to_array().map(|v| (v * 100.0).round() / 100.0);
                YardSpec {
                    region: pt.region.clone(),
                    strips: strips.into_iter().map(|(s, rows)| Strip { s, rows: rows.into_iter().map(|r| r.into_iter().map(q).collect()).collect() }).collect(),
                    fences: fences.into_iter().map(|(kind, posts, seed)| FenceSpec { kind, posts: posts.into_iter().map(q).collect(), seed }).collect(),
                }
            };
            let recipe = serde_json::to_value(&spec).unwrap_or_default();
            let name = format!("arch:y{:x}", super::draw::fxhash(&recipe.to_string()));
            pt.put_kit("yard", name, move || yard(&spec), origin, [0.0; 3], Vec3::ONE, [1.0; 3], false, json!({"kind": "yards", "kit": {"y": recipe}}));
        }
        for Plant(p, kind, size) in plants.into_iter().filter(|_| only.is_none()) {
            let y = pt.e.ground(p.x, p.y);
            pt.put_tree(kind, Vec3::new(p.x, y - 0.03, p.y), size, json!({"feature": "garden_tree"}));
        }
    }
}

fn posts(a: Vec2, b: Vec2, y: &dyn Fn(Vec2) -> f32) -> Vec<Vec3> {
    let n = (a.distance(b) / 2.4).round().max(1.0) as usize;
    (0..=n).map(|i| a.lerp(b, i as f32 / n as f32)).map(|p| Vec3::new(p.x, y(p), p.y)).collect()
}

/// How far a door must be from the street for a way to be laid to it. A step or two of bare earth is the verge itself:
/// a sheet of it there would lie on the bank of the road like a plate.
fn trodden(way: &str) -> f32 {
    if way == "dirt" { 2.6 } else { 1.0 }
}

/// A small stream of dice that depends only on the building.
struct Dice(u64);
impl Dice {
    fn f(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        ((self.0 >> 40) as f32) / (1u64 << 24) as f32
    }
    fn chance(&mut self, p: f32) -> bool {
        self.f() < p
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[((self.f() * v.len() as f32) as usize).min(v.len() - 1)]
    }
}

/// Lots by place, to see who is next door.
/// A line of paving drawn tight over the heights it has to clear: no hollows between them.
fn taut(line: &mut [Vec3]) {
    let Some(o) = line.first().map(|p| p.xz()) else { return };
    let at = |p: &Vec3| Vec2::new(p.xz().distance(o), p.y);
    let mut top: Vec<Vec2> = vec![];
    for p in line.iter().map(at) {
        while let [.., a, b] = top[..] && (b - a).perp_dot(p - a) >= 0.0 {
            top.pop();
        }
        top.push(p);
    }
    for p in line {
        let d = at(p).x;
        if let Some(w) = top.windows(2).find(|w| d <= w[1].x) {
            p.y = p.y.max(w[0].y + (w[1].y - w[0].y) * ((d - w[0].x) / (w[1].x - w[0].x).max(1e-4)).clamp(0.0, 1.0));
        }
    }
}

struct Lots(HashMap<(i32, i32), Vec<Obb>>);
impl Lots {
    const CELL: f32 = 40.0;
    fn new(plan: &SettlementPlan) -> Lots {
        let mut m: HashMap<(i32, i32), Vec<Obb>> = HashMap::new();
        for b in &plan.buildings {
            let o = b.lot.unwrap_or(b.obb);
            let r = Vec2::splat(o.half.length());
            let (lo, hi) = (((o.c - r) / Self::CELL).floor().as_ivec2(), ((o.c + r) / Self::CELL).floor().as_ivec2());
            for x in lo.x..=hi.x {
                for y in lo.y..=hi.y {
                    m.entry((x, y)).or_default().push(o);
                }
            }
        }
        Lots(m)
    }
    fn at(&self, p: Vec2) -> bool {
        let c = (p / Self::CELL).floor().as_ivec2();
        self.0.get(&(c.x, c.y)).is_some_and(|v| v.iter().any(|o| o.contains(p)))
    }
}

/// Returns where the trees stand and the fences run.
pub(super) fn draw_yards<'p>(pt: &'p mut Painter, plan: &SettlementPlan, drives: &Drives, only: Option<&'p HashSet<(i32, i32)>>) -> (Vec<Vec2>, Vec<(Vec2, Vec2)>) {
    let h = habit(&pt.era, &pt.region);
    let lots = Lots::new(plan);
    let roads: Vec<(Vec<Vec2>, f32)> = plan.roads.iter().map(|r| (r.xz(), r.width_m * 0.5)).collect();
    // no tree stands in a street, a building or a square
    let clear = |p: Vec2, r: f32| roads.iter().all(|(l, w)| geom::dist_point_poly(p, l).0 > w + r) && !super::ends::on_head(&plan.roads, p, r) && plan.squares.iter().all(|s| !s.obb.contains(p));
    let walks = plan
        .roads
        .iter()
        .filter(|r| r.drawn_sidewalk() > 0.0)
        .map(|r| {
            let l = super::draw::slab_line(r);
            let (lo, hi) = l.iter().fold((Vec2::MAX, Vec2::MIN), |(lo, hi), p| (lo.min(p.xz()), hi.max(p.xz())));
            (l, r.width_m * 0.5, [lo, hi])
        })
        .collect();
    // the car parks of big buildings
    let lots_of_cars: Vec<_> = plan.features.iter().filter(|f| paints_lot(&pt.era, f)).map(|f| (super::settlement::obb_from(Vec2::new(f.pos[0], f.pos[2]), f.size[0], f.size[2], f.yaw_deg.to_radians()), f.yaw_deg)).collect();
    let under = plan.roads.iter().map(|r| r.drawn_sidewalk()).filter(|w| *w > 0.0).fold(2.3, f32::min) - 0.5;
    let mut ys = Yards { pt, walks, under: under.max(0.4), patches: BTreeMap::new(), plants: vec![], only, fences: vec![], even: false, filled: vec![] };
    let open: Vec<Obb> = plan.squares.iter().map(|s| s.obb).chain(lots_of_cars.iter().map(|l| l.0)).collect();
    for b in &plan.buildings {
        if !has_yard(b) {
            continue;
        }
        if only.is_some_and(|o| !patches_of(&b.lot.unwrap_or(b.obb).grow(45.0)).any(|k| o.contains(&k))) {
            continue;
        }
        let mut dice = Dice(b.seed ^ 0x9A2D);
        match b.lot {
            Some(lot) if b.category == "residential" && b.floors < 4 => home(&mut ys, &h, b, lot, drives.0.get(&b.id), &lots, &mut dice),
            Some(lot) => {
                // (no second car park of its own on top of the one laid out for it: the lines of both would show)
                let served = lots_of_cars.iter().any(|(o, _)| o.overlaps(&lot.grow(-1.0)));
                if works(&mut ys, &h, b, lot, drives.0.get(&b.id), served, &mut dice) {
                    ys.surround(&lot, &b.obb, &lots, &open);
                }
                if super::terraces::dense(b) {
                    ys.retain(&lot, &lots, b.seed);
                }
            },
            None => match forecourt(&h, b, plan, &roads).filter(|lot| ys.pavement_at(lot)) {
                // (its car park, if it has one, is laid out by itself)
                Some(lot) => if works(&mut ys, &h, b, lot, None, true, &mut dice) {
                    ys.surround(&lot, &b.obb, &lots, &open);
                },
                None => approach(&mut ys, &h, b, &roads, &mut dice),
            },
        }
    }
    for f in plan.features.iter().filter(|f| f.kind == "drive") {
        ys.way_in(&drive_box(f));
    }
    // stalls everywhere on them but at the building, at its doors and in the way in
    for (lot, yaw_deg) in &lots_of_cars {
        let reach = lot.half.length();
        // (as far from a building as the road network keeps its bays, roadnet/tools.rs, or cars would stand between no lines)
        let near = |o: &Obb| o.c.distance(lot.c) < reach + o.half.length() + 8.0;
        let bay = Vec2::new(crate::roadnet::parking::BAY_W, crate::roadnet::parking::BAY_D) * 0.5;
        let keep: Vec<Obb> = plan.buildings.iter().map(|b| b.obb.grow(1.0)).filter(near)
            .chain(plan.features.iter().filter(|d| d.kind == "drive").map(drive_box).filter(near))
            .collect();
        let sheet = Sheet::new(&super::draw::sheet_rows(&*ys.pt.e.ground_fn(), lot.c, lot.half * 2.0, *yaw_deg, 1.5, 2.0));
        let open = |p: Vec2| !keep.iter().any(|o| o.overlaps(&Obb { c: p, half: bay, angle: lot.angle }));
        for [a, b] in crate::roadnet::parking::bay_lines(lot.c, lot.half * 2.0, *yaw_deg, &open) {
            ys.line(&sheet, a, b, 0.1);
        }
    }

    ys.plants.retain(|p| clear(p.0, 0.4));
    for s in &plan.squares {
        square(&mut ys, &h, s, super::draw::square_surface(plan), &mut Dice(plan.seed ^ 0x77));
    }
    let trees = ys.plants.iter().map(|p| p.0).collect();
    let fences = std::mem::take(&mut ys.fences);
    ys.finish();
    (trees, fences)
}

fn home(ys: &mut Yards, h: &Habit, b: &Site, lot: Obb, way: Option<&Drive>, lots: &Lots, r: &mut Dice) {
    let (hx, hz) = (lot.half.x, lot.half.y);
    let bc = lot.to_local(b.obb.c);
    let bh = b.obb.half;
    let (front, back) = (bc.y - bh.y, bc.y + bh.y);
    let street = -hz - 0.6;
    let gap = front - street;
    let seed = b.seed;
    if let Some(d) = way {
        ys.drive(&lot, d);
    }
    let drive = way.map(|d| d.x);
    let near_drive = |x: f32, m: f32| drive.is_some_and(|d| x > d[0] - m && x < d[1] + m);
    if gap > trodden(h.path) && !near_drive(bc.x, 0.3) {
        ys.area(h.path, &lot, [bc.x - 0.65, bc.x + 0.65], [street, front - 0.05], 0.06);
        ys.lip(h.path, &lot, [bc.x - 0.65, bc.x + 0.65], front, 0.06);
    }
    // the street side: a low wall or hedge with openings for the gate and the drive
    let kind = r.pick(h.front);
    if gap > 1.8 {
        let mut cuts = vec![[bc.x - 0.8, bc.x + 0.8]];
        cuts.extend(drive.map(|d| [d[0] - 0.15, d[1] + 0.15]));
        cuts.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut x = -hx + 0.1;
        for c in cuts.into_iter().chain([[hx - 0.1, hx]]) {
            if c[0] - x > 0.8 {
                ys.fence(kind, lot.to_world(Vec2::new(x, -hz + 0.25)), lot.to_world(Vec2::new(c[0], -hz + 0.25)), seed);
            }
            x = x.max(c[1]);
        }
    }
    // planting against the front of the house
    if !h.old && gap > 3.0 && r.chance(0.6) {
        for (x0, x1) in [(bc.x - bh.x + 0.4, bc.x - 1.3), (bc.x + 1.3, bc.x + bh.x - 0.4)] {
            if x1 - x0 > 1.0 && !near_drive(x0, 0.1) && !near_drive(x1, 0.1) && !near_drive((x0 + x1) * 0.5, 0.1) {
                ys.fence("low_hedge", lot.to_world(Vec2::new(x0, front - 0.55)), lot.to_world(Vec2::new(x1, front - 0.55)), seed ^ 5);
            }
        }
    }
    if gap > 4.0 && r.chance(h.leafy) {
        let side = if near_drive(-hx * 0.6, 1.0) { 1.0 } else if near_drive(hx * 0.6, 1.0) || r.chance(0.5) { -1.0 } else { 1.0 };
        let x = side * hx * 0.62;
        if (x - bc.x).abs() > 1.6 && !near_drive(x, 1.0) {
            let size = 0.42 + r.f() * 0.25;
            ys.plants.push(Plant(lot.to_world(Vec2::new(x, -hz + gap * 0.42)), r.pick(h.trees), size));
        }
    }
    let depth = hz - back;
    if depth < 2.5 {
        return;
    }
    // sides and back; a fence shared with a neighbour is drawn by the one on its right
    let kind = r.pick(h.back);
    let from = if b.party_wall { back } else { (front + 1.0).max(-hz) };
    for (x, side) in [(-hx + 0.05, -1.0f32), (hx - 0.05, 1.0)] {
        let next = lots.at(lot.to_world(Vec2::new(side * (hx + 1.2), (back + hz) * 0.5)));
        if side < 0.0 || !next {
            ys.fence(kind, lot.to_world(Vec2::new(x, from)), lot.to_world(Vec2::new(x, hz - 0.05)), seed ^ 1);
        }
    }
    let behind = lots.at(lot.to_world(Vec2::new(0.0, hz + 1.2)));
    if !behind || (lot.angle.sin() + lot.angle.cos() * 0.37) > 0.0 {
        ys.fence(kind, lot.to_world(Vec2::new(-hx, hz - 0.1)), lot.to_world(Vec2::new(hx, hz - 0.1)), seed ^ 2);
    }
    if h.kitchen && depth > 9.0 {
        // a yard behind the house, then beds either side of a path, then fruit trees
        let beds = back + (depth * 0.2).clamp(3.0, 6.0);
        let end = hz - (depth * 0.25).clamp(1.0, 14.0);
        ys.area("dirt", &lot, [-hx * 0.8, hx * 0.8], [back + 0.1, beds - 0.8], 0.04);
        let mut z = beds;
        while end - z > 3.0 {
            let l = (5.0 + r.f() * 7.0).min(end - z);
            let l = if end - z - l < 3.0 { end - z } else { l };
            for x in if hx > 2.6 { vec![[-hx + 0.6, -0.4], [0.4, hx - 0.6]] } else { vec![[-hx + 0.6, hx - 0.6]] } {
                if r.chance(0.8) {
                    let crop = r.pick(&["crop:2", "crop:2", "crop:1", "crop:3", "crop:6", "crop:0"]);
                    ys.area(crop, &lot, x, [z, z + l - 0.7], 0.07);
                }
            }
            z += l;
        }
        for x in [-hx * 0.45, hx * 0.45] {
            if hz - end > 3.0 && r.chance(0.5) {
                let kind = if r.chance(0.7) { h.fruit } else { "tree:oak2" };
                let size = if kind == "tree:oak2" { 0.35 + r.f() * 0.15 } else { 1.0 + r.f() * 0.4 };
                ys.plants.push(Plant(lot.to_world(Vec2::new(x, (end + hz) * 0.5)), kind, size));
            }
        }
        return;
    }
    if !h.old {
        let w = (bh.x * 1.1).min(5.0);
        let x = bc.x + (bh.x - w * 0.5) * (r.f() * 2.0 - 1.0) * 0.8;
        ys.area(if r.chance(0.5) { "stone_paving" } else { h.path }, &lot, [(x - w * 0.5).max(-hx + 0.3), (x + w * 0.5).min(hx - 0.3)], [back + 0.05, back + (depth * 0.4).min(3.4)], 0.07);
    }
    if depth > 6.0 {
        for _ in 0..if depth > 12.0 { 2 } else { 1 } {
            if r.chance(if h.old { 0.35 } else { 0.55 }) {
                let p = Vec2::new((r.f() * 2.0 - 1.0) * (hx - 1.8).max(0.0), hz - 2.0 - r.f() * (depth - 5.5).max(0.0));
                let size = 0.4 + r.f() * 0.3;
                ys.plants.push(Plant(lot.to_world(p), r.pick(h.trees), size));
            }
        }
        if !h.old && r.chance(0.25) {
            // a vegetable bed at the bottom of the garden
            let x = if r.chance(0.5) { -hx + 0.8 } else { hx - 4.3 };
            ys.area("crop:2", &lot, [x, x + 3.5], [hz - 4.0, hz - 0.8], 0.07);
        }
    }
}

/// How far the slope from a pavement down to the paving beside it runs (`Yards::lip`), metres.
const LIP_REACH: f32 = 2.5;

/// The ground that goes with a tall building or a shop that has no plot of its own: from its walls to the pavements of
/// the streets along them, and a step round the rest.
fn forecourt(h: &Habit, b: &Site, plan: &SettlementPlan, roads: &[(Vec<Vec2>, f32)]) -> Option<Obb> {
    const FAR: f32 = 16.0;
    if h.old || !(b.category == "commercial" || b.category == "residential" && b.floors >= 4) {
        return None;
    }
    let around = b.obb.half.length() + FAR;
    let near: Vec<&(Vec<Vec2>, f32)> = roads.iter().filter(|(l, w)| l.len() > 1 && geom::dist_point_poly(b.obb.c, l).0 < around + w).collect();
    let others: Vec<Obb> = plan.buildings.iter().filter(|o| o.id != b.id).map(|o| o.lot.unwrap_or(o.obb)).chain(plan.squares.iter().map(|s| s.obb)).filter(|o| o.c.distance(b.obb.c) < around + o.half.length()).collect();
    let mut reach = [0.0f32; 4];
    for (k, r) in reach.iter_mut().enumerate() {
        let wall = turned(&b.obb, k);
        // how far it is to the street from three places along the wall: the same everywhere where it runs along it
        let to = [-0.8, 0.0, 0.8].map(|x| {
            (0..(FAR * 5.0) as i32).map(|i| i as f32 * 0.2).find(|&d| {
                let p = wall.to_world(Vec2::new(wall.half.x * x, -wall.half.y - d));
                near.iter().any(|(l, w)| geom::dist_point_poly(p, l).0 < *w)
            })
        });
        let (lo, hi) = to.iter().fold((f32::MAX, 0.0f32), |(lo, hi), d| (lo.min(d.unwrap_or(FAR * 2.0)), hi.max(d.unwrap_or(FAR * 2.0))));
        let free = |d: f32| {
            let strip = Obb { c: wall.to_world(Vec2::new(0.0, -wall.half.y - d * 0.5)), half: Vec2::new(wall.half.x, d * 0.5), angle: wall.angle };
            !others.iter().any(|o| o.overlaps(&strip))
        };
        let street = hi < FAR && hi - lo < 1.2 && lo > PLOT_GAP;
        *r = if street && free(lo - PLOT_GAP) { lo - PLOT_GAP } else if lo > 2.0 && free(1.5) { 1.5 } else { 0.0 };
    }
    let out = |k: usize| {
        let w = turned(&b.obb, k);
        (w.to_world(Vec2::new(0.0, -1.0)) - w.c) * (reach[k] * 0.5)
    };
    let c = b.obb.c + (0..4).map(out).sum::<Vec2>();
    Some(Obb { c, half: b.obb.half + Vec2::new(reach[1] + reach[3], reach[0] + reach[2]) * 0.5, angle: b.obb.angle })
}

/// Shops, offices, schools and blocks of flats on a plot: paving to the street, and cars at the side or behind.
fn works(ys: &mut Yards, h: &Habit, b: &Site, lot: Obb, drive: Option<&Drive>, served: bool, r: &mut Dice) -> bool {
    let (hx, hz) = (lot.half.x, lot.half.y);
    let bc = lot.to_local(b.obb.c);
    let bh = b.obb.half;
    let (front, back) = (bc.y - bh.y, bc.y + bh.y);
    let street = -hz - 0.6;
    // (a plot at the edge of a cliff is used as far as it is level)
    let zb = ys.level(&lot, |t| [Vec2::new(-hx, t), Vec2::new(hx, t)], back, hz);
    let xl = -ys.level(&lot, |t| [Vec2::new(-t, front), Vec2::new(-t, zb)], bh.x - bc.x, hx);
    let xr = ys.level(&lot, |t| [Vec2::new(t, front), Vec2::new(t, zb)], bc.x + bh.x, hx);
    let shop = b.category == "commercial";
    let w = if shop { bh.x } else { (bh.x * 0.35).clamp(1.2, 3.5) };
    // round the bigger blocks of a city, and shops on a street with pavements, the ground is paved from wall to street
    let walk = ys.pavement_at(&lot);
    let garage = b.form == "parking";
    let paved = !h.old && (garage || b.floors >= 4 && matches!(b.category.as_str(), "commercial" | "residential") || shop && h.cars && walk);
    if paved {
        let (x0, x1) = (bc.x - bh.x, bc.x + bh.x);
        for (x, z) in [([xl, xr], [street, front - 0.05]), ([xl, xr], [back + 0.05, zb]), ([xl, x0 - 0.05], [front - 0.05, back + 0.05]), ([x1 + 0.05, xr], [front - 0.05, back + 0.05])] {
            ys.area("concrete", &lot, x, z, 0.04);
        }
        for x in [[xl, bc.x - w], [bc.x + w, xr]] {
            ys.lip("squares", &lot, x, front, 0.04);
        }
        // and up to the pavements of the other streets it stands on
        for k in (1..4).filter(|_| (xl, xr, zb) == (-hx, hx, hz)) {
            let (side, wall) = (turned(&lot, k), turned(&b.obb, k));
            let end = side.to_local(wall.to_world(Vec2::new(0.0, -wall.half.y))).y;
            ys.lip("squares", &side, [-side.half.x, side.half.x], end, 0.04);
        }
        for side in [-1.0f32, 1.0] {
            if front - street > 4.0 && hx > 9.0 && !garage {
                ys.plants.push(Plant(lot.to_world(Vec2::new(side * (hx - 3.0), street + 1.8)), h.trees[0], 0.45));
            }
        }
    }
    let way = if h.old { h.path } else { "stone_paving" };
    if front - street > trodden(way) {
        let x = [bc.x - w, bc.x + w];
        // (Stone is laid level: the slope up to the pavement is cast, and the stone begins at its foot. Its courses bent
        // where the slope began, and all their joints ran in waves.)
        let from = if !h.old && walk { (LIP_REACH - hz - PLOT_GAP - 0.03).min(front - 0.05) } else { street };
        if front - from > 0.5 {
            ys.area(way, &lot, x, [from, front - 0.05], 0.07);
        }
        ys.lip(if h.old { way } else { "squares" }, &lot, x, front, 0.07);
    }
    // cars drive in over the pavement
    if let Some(d) = drive {
        ys.drive(&lot, d);
    }
    if garage {
        return paved;
    }
    if !paved && !shop && front - street > 3.0 {
        for (x0, x1) in [(bc.x - bh.x + 0.3, bc.x - w - 0.5), (bc.x + w + 0.5, bc.x + bh.x - 0.3)] {
            ys.fence("low_hedge", lot.to_world(Vec2::new(x0, front - 0.7)), lot.to_world(Vec2::new(x1, front - 0.7)), b.seed);
            if x1 - x0 > 5.0 && front - street > 4.5 {
                ys.plants.push(Plant(lot.to_world(Vec2::new((x0 + x1) * 0.5, (front + street) * 0.5)), r.pick(h.trees), 0.45));
            }
        }
    }
    if !h.cars {
        if h.old && zb - back > 3.0 {
            ys.area("dirt", &lot, [xl + 0.3, xr - 0.3], [back + 0.1, zb - 0.3], 0.04);
        }
        return paved;
    }
    if served {
        return paved;
    }
    // the biggest piece of plot left over holds the car park
    let (left, right, rear) = (bc.x - bh.x - xl, xr - bc.x - bh.x, zb - back);
    if rear >= 11.0 {
        parking(ys, &lot, [xl + 0.6, xr - 0.6], [back + 1.2, zb - 0.6]);
    } else if left.max(right) >= 11.0 {
        let x = if left > right { [xl + 0.6, bc.x - bh.x - 1.2] } else { [bc.x + bh.x + 1.2, xr - 0.6] };
        parking(ys, &lot, x, [street, zb - 0.6]);
    }
    paved
}

/// Asphalt with stalls of 2.5 by 5 m either side of a 6 m aisle, as many rows as fit.
fn parking(ys: &mut Yards, o: &Obb, x: [f32; 2], z: [f32; 2]) {
    let (w, d) = (x[1] - x[0], z[1] - z[0]);
    if w < 6.0 || d < 5.0 {
        return;
    }
    let Some(sheet) = ys.area("asphalt", o, x, z, 0.06) else { return };
    // rows of stalls along the longer side
    let wide = w >= d;
    let (len, across) = if wide { (w, d) } else { (d, w) };
    let at = |u: f32, v: f32| o.to_world(if wide { Vec2::new(x[0] + u, z[0] + v) } else { Vec2::new(x[0] + v, z[0] + u) });
    let mut v = 0.4;
    let mut row = 0;
    while v + 5.0 <= across + 0.05 {
        let n = ((len - 1.0) / 2.5).floor() as usize;
        let u0 = (len - n as f32 * 2.5) * 0.5;
        // back lines meet back lines, so lines are drawn once per stall
        for i in 0..=n {
            let u = u0 + i as f32 * 2.5;
            ys.line(&sheet, at(u, v + 0.1), at(u, v + 4.8), 0.1);
        }
        // stalls, aisle, stalls, stalls, aisle...
        v += if row % 2 == 0 { 5.0 + 6.0 } else { 5.0 };
        row += 1;
    }
}

/// A building on open ground: a way from its door to the nearest street.
fn approach(ys: &mut Yards, h: &Habit, b: &Site, roads: &[(Vec<Vec2>, f32)], r: &mut Dice) {
    let door = b.obb.to_world(Vec2::new(0.0, -b.obb.half.y));
    let near = roads.iter().map(|(p, w)| {
        let (d, s) = geom::dist_point_poly(door, p);
        (d - w, geom::poly_at(p, s).0, *w)
    }).min_by(|a, b| a.0.total_cmp(&b.0));
    let Some((dist, q, w)) = near else { return };
    if !(0.8..45.0).contains(&dist) {
        return;
    }
    let end = q + (door - q).normalize_or_zero() * (w - 0.1);
    let grand = b.landmark || b.category == "civic" || b.category == "religious";
    let width = if grand { (b.obb.half.x * 0.6).clamp(2.0, 9.0) } else { (b.obb.half.x * 0.4).clamp(1.4, 5.0) };
    ys.strip(if h.old && !grand { h.path } else { "stone_paving" }, end, door, width, 0.07);
    if dist > 8.0 && !h.old {
        let d = (door - end).normalize_or_zero();
        let mut s = 4.0;
        while s < dist - 3.0 {
            for side in [1.0f32, -1.0] {
                let p = end + d * s + d.perp() * side * (width * 0.5 + 2.4);
                ys.plants.push(Plant(p, h.trees[0], 0.42 + r.f() * 0.12));
                ys.tree_foot("mulch", p, None);
            }
            s += 7.5;
        }
    }
}

/// What stands on a square: a park with paths, lawns and trees in towns with cars, trees round the edge of a
/// paved place elsewhere. Market squares stay open for the market.
fn square(ys: &mut Yards, h: &Habit, s: &Square, surface: &str, r: &mut Dice) {
    let o = s.obb;
    let (hx, hz) = (o.half.x, o.half.y);
    if hx.min(hz) < 6.0 || !s.kind.starts_with("pocket") && hx.min(hz) < 9.0 || !matches!(s.kind.as_str(), "plaza" | "green" | "pocket_plaza" | "pocket_park") {
        return;
    }
    let lawn = is_lawn(&ys.pt.era, &ys.pt.region, &s.kind);
    let bench = |ys: &mut Yards, p: Vec2, face: Vec2| {
        if ys.only.is_some() {
            return;
        }
        let spec = kit::PropSpec { kind: "bench".into(), era: ys.pt.era.clone(), seed: 0 };
        let y = ys.y(p) + if is_even(&|p| ys.y(p), &o) { 0.055 } else { 0.07 };
        ys.pt.put_furniture(spec, Vec3::new(p.x, y, p.y), geom::seg_angle(-face).to_degrees(), true);
    };
    if lawn {
        // flags beside pavements of cast concrete, or the walk and the pavement would be one wide sheet
        let walk = if matches!(ys.pt.region.as_str(), "western_europe" | "mediterranean" | "middle_east" | "east_asia" | "south_asia") { "concrete" } else { "flags" };
        // on even ground the slabs stand no higher over the grass than they must
        ys.even = is_even(&|p| ys.y(p), &o);
        let lift = if ys.even { 0.045 } else { 0.07 };
        let m = 2.5;
        let core = (hx.min(hz) * 0.3).clamp(5.0, 11.0);
        // a walk round the edge, two across, and a paved middle round the fountain
        for (x, z) in [([-hx, hx], [-hz, -hz + m]), ([-hx, hx], [hz - m, hz]), ([-hx, -hx + m], [-hz + m, hz - m]), ([hx - m, hx], [-hz + m, hz - m])] {
            ys.area(walk, &o, x, z, lift);
        }
        let v = 1.7;
        for (x, z) in [([-v, v], [-hz + m, -core]), ([-v, v], [core, hz - m]), ([-hx + m, -core], [-v, v]), ([core, hx - m], [-v, v])] {
            ys.area(walk, &o, x, z, lift);
        }
        ys.area("stone_paving", &o, [-core, core], [-core, core], lift + 0.01);
        // (the walk goes on to the pavement, without a strip of grass between the two)
        let mut rows = super::draw::sheet_rows(&*ys.pt.e.ground_fn(), Vec2::from(s.centre), Vec2::from(s.size), s.angle_deg, 1.5, 2.0);
        if ys.even {
            // (`border` lays its edge 12 mm over the sheet)
            rows.iter_mut().flatten().for_each(|p| p.y = ys.y(p.xz()) + lift - 0.012);
        }
        ys.border(walk, &o, &Sheet::new(&rows));
        ys.even = false;
        for (sx, sz) in [(1.0f32, 1.0f32), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
            // clipped hedges at the corners of the middle, benches with their backs to them
            let c = core + 0.6;
            ys.fence("low_hedge", o.to_world(Vec2::new(sx * c, sz * 2.6)), o.to_world(Vec2::new(sx * c, sz * c)), 3);
            ys.fence("low_hedge", o.to_world(Vec2::new(sx * 2.6, sz * c)), o.to_world(Vec2::new(sx * c, sz * c)), 4);
            let (ax, az) = o.axes();
            bench(ys, o.to_world(Vec2::new(sx * (core - 0.9), sz * core * 0.6)), ax * -sx);
            bench(ys, o.to_world(Vec2::new(sx * core * 0.6, sz * (core - 0.9))), az * -sz);
        }
    }
    // paving (draw.rs lays it) that the edges, the trees and what is planted between them have to follow
    let sheet = (!lawn).then(|| Sheet::new(&super::draw::sheet_rows(&*ys.pt.e.ground_fn(), Vec2::from(s.centre), Vec2::from(s.size), s.angle_deg, 1.5, 2.0)));
    if let Some(sheet) = &sheet {
        ys.border(surface, &o, sheet);
        if h.cars {
            // clipped hedges in long beds on two sides, with room to walk in at the corners and the middle
            for z in [-1.0f32, 1.0] {
                for x in [-1.0f32, 1.0] {
                    let at = |u: f32| o.to_world(Vec2::new(x * u, z * (hz - 1.2)));
                    ys.run("low_hedge", at(3.0), at(hx - 2.5), 7, &|p| sheet.at(p));
                }
            }
        }
    }
    let step = if lawn { 10.0 } else { 8.5 };
    let inset = if lawn { 5.0 } else { 3.0 };
    let (w, d) = (hx - inset, hz - inset);
    let (nx, nz) = ((2.0 * w / step).round().max(1.0) as i32, (2.0 * d / step).round().max(1.0) as i32);
    for i in 0..=nx {
        for j in 0..=nz {
            if i != 0 && i != nx && j != 0 && j != nz {
                continue;
            }
            let p = Vec2::new(-w + 2.0 * w * i as f32 / nx as f32, -d + 2.0 * d * j as f32 / nz as f32);
            if p.x.abs() < 2.6 || p.y.abs() < 2.6 {
                continue;
            }
            let p = o.to_world(p);
            ys.plants.push(Plant(p, h.trees[0], 0.48 + r.f() * 0.14));
            ys.tree_foot(if lawn { "mulch" } else { "tree_pit" }, p, sheet.as_ref());
        }
    }
    if lawn {
        for _ in 0..((hx * hz) / 180.0) as usize {
            let p = Vec2::new((r.f() * 2.0 - 1.0) * (hx - 9.0), (r.f() * 2.0 - 1.0) * (hz - 9.0));
            if p.x.abs() > 4.0 && p.y.abs() > 4.0 && p.abs().max_element() > hx.min(hz) * 0.3 + 4.0 {
                ys.plants.push(Plant(o.to_world(p), r.pick(h.trees), 0.55 + r.f() * 0.25));
            }
        }
    }
}

/// Whether the ground of a square is a plane.
fn is_even(y: &dyn Fn(Vec2) -> f32, o: &Obb) -> bool {
    const N: i32 = 8;
    let at = |i: i32, j: i32| y(o.to_world(o.half * Vec2::new(i as f32, j as f32) * (0.98 / N as f32)));
    let mid = at(0, 0);
    let (gx, gz) = ((at(N, 0) - at(-N, 0)) / (2 * N) as f32, (at(0, N) - at(0, -N)) / (2 * N) as f32);
    (-N..=N).all(|i| (-N..=N).all(|j| (at(i, j) - (mid + gx * i as f32 + gz * j as f32)).abs() < 0.04))
}

/// Squares laid out as a small park rather than paved over.
pub(super) fn is_lawn(era: &str, region: &str, kind: &str) -> bool {
    matches!(kind, "green" | "pocket_park") || kind == "plaza" && matches!(era, "modern" | "industrial" | "near_future") && matches!(region, "north_america" | "oceania" | "" | "western_europe")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architect::{draw, settlement, terrain::Flat};

    /// The slabs of a park's paths stood out of the ground on slopes, raised over bumps that an even square has not.
    #[test]
    fn a_plane_is_even_and_a_hump_is_not() {
        let o = Obb { c: Vec2::new(300.0, 2350.0), half: Vec2::new(20.0, 12.0), angle: 0.4 };
        let plane = |p: Vec2| 170.0 + p.x * 0.06 - p.y * 0.03;
        assert!(is_even(&plane, &o));
        assert!(!is_even(&|p| plane(p) + 0.5 * (-(p - o.to_world(Vec2::new(16.0, 8.0))).length_squared() / 20.0).exp(), &o));
    }

    /// Lines on car parks vanished into the asphalt wherever the ground was not level.
    #[test]
    fn a_sheet_gives_the_height_it_is_drawn_at() {
        let bumpy = |x: f32, z: f32| 60.0 + 0.09 * x + 0.4 * (x * 0.7).sin() * (z * 0.5).cos();
        let c = Vec2::new(12.0, -7.0);
        let rows = draw::sheet_rows(&bumpy, c, Vec2::new(30.0, 22.0), 33.0, 1.5, 2.0);
        let sheet = Sheet::new(&rows);
        for w in rows.windows(2) {
            for j in 0..w[0].len() - 1 {
                let q = [w[0][j], w[0][j + 1], w[1][j + 1], w[1][j]];
                assert!((sheet.at(q[0].xz()) - q[0].y).abs() < 2e-3);
                // in the middle: the higher of the two ways to cut the square
                let mid = (q[0] + q[2]) * 0.5;
                assert!((sheet.at(mid.xz()) - mid.y.max((q[1].y + q[3].y) * 0.5)).abs() < 2e-3);
            }
        }
    }

    /// Every bay the road network parks cars in has its two lines, and the lot is painted once.
    #[test]
    fn cars_stand_between_the_painted_lines() {
        use crate::roadnet::parking::{bay_lines, layout, BAY_W};
        let (c, size) = (Vec2::new(118.0, 2666.0), Vec2::new(76.4, 63.8));
        let lines = bay_lines(c, size, -135.0, &|_| true);
        let o = settlement::obb_from(c, size.x, size.y, -135f32.to_radians());
        let mids: Vec<Vec2> = lines.iter().map(|l| o.to_local((l[0] + l[1]) * 0.5)).collect();
        for (i, m) in mids.iter().enumerate() {
            assert!(m.x.abs() <= o.half.x && m.y.abs() <= o.half.y);
            assert!(mids[..i].iter().all(|n| n.distance(*m) > BAY_W * 0.9));
        }
        let bays = layout(size, false).1;
        assert!(bays.len() > 150);
        for b in &bays {
            // (which way the axis across runs is the lot's own affair)
            let beside = |s: f32| mids.iter().filter(|m| (m.x - b.at.x).abs() < BAY_W * 0.51 && (m.y - b.at.y * s).abs() < 0.1).count();
            assert!(beside(1.0) == 2 || beside(-1.0) == 2);
        }
    }

    #[test]
    fn drives_of_a_modern_town_cross_low_kerbs() {
        let g = Flat { h: 60.0, water: 40.0 };
        let rs = crate::architect::tests::lib().resolve(&crate::architect::tests::profile("modern", "north_america", "middle", "town")).unwrap();
        let plan = settlement::generate(&g, &rs, &settlement::Options { population: Some(800), seed: 4, ..Default::default() });
        let (h, flat) = (habit("modern", "north_america"), |_: f32, _: f32| 60.0);
        let drives = Drives(plan.buildings.iter().filter_map(|b| Some((b.id, home_drive(&h, b, &b.lot?, &flat)?))).collect());
        let n: usize = drives.crossings(&plan).iter().zip(&plan.roads).map(|(c, r)| {
            assert!(c.is_empty() || r.drawn_sidewalk() > 0.0);
            c.len()
        }).sum();
        eprintln!("{} drives, {n} cross a pavement", drives.0.len());
        assert!(n > 5 && n <= drives.0.len() + plan.features.len(), "{n} of {}", drives.0.len());
    }

    /// The slope from a pavement down to a shop lay in folds, along every hollow of the ground.
    #[test]
    fn paving_is_drawn_tight_over_hollows() {
        let line = |y: &[f32]| y.iter().enumerate().map(|(i, y)| Vec3::new(3.0, *y, i as f32)).collect::<Vec<_>>();
        let mut l = line(&[1.0, 0.2, 0.1, 0.4, 0.0]);
        taut(&mut l);
        assert!(l.iter().zip([1.0, 0.8, 0.6, 0.4, 0.0]).all(|(p, y)| (p.y - y).abs() < 1e-4), "{l:?}");
        let mut hump = line(&[0.0, 0.5, 0.0]);
        taut(&mut hump);
        assert_eq!(hump, line(&[0.0, 0.5, 0.0]));
    }

    /// A tower without a plot has paving from its walls to the streets along them, and none over its neighbour.
    #[test]
    fn a_tower_without_a_plot_is_paved_to_its_streets() {
        let g = Flat { h: 60.0, water: 40.0 };
        let rs = crate::architect::tests::lib().resolve(&crate::architect::tests::profile("modern", "north_america", "middle", "town")).unwrap();
        let mut plan = settlement::generate(&g, &rs, &settlement::Options { population: Some(300), seed: 4, ..Default::default() });
        let h = habit("modern", "north_america");
        let mut tower = plan.buildings[0].clone();
        (tower.id, tower.lot, tower.floors, tower.category) = (9000, None, 40, "commercial".into());
        tower.obb = Obb { c: Vec2::new(5000.0, 5000.0), half: Vec2::new(20.0, 14.0), angle: 0.5 };
        let at = |x: f32, z: f32| tower.obb.to_world(Vec2::new(x, z));
        // streets 3 m before the front and 5 m beside it, a neighbour 1 m behind
        let roads = vec![(vec![at(-90.0, -27.0), at(90.0, -27.0)], 10.0), (vec![at(33.0, -90.0), at(33.0, 90.0)], 8.0)];
        let mut next = tower.clone();
        (next.id, next.obb.c) = (9001, at(0.0, 29.0));
        plan.buildings.extend([tower.clone(), next]);
        let lot = forecourt(&h, &tower, &plan, &roads).unwrap();
        let edge = |x: f32, z: f32| tower.obb.to_local(lot.to_world(lot.half * Vec2::new(x, z)));
        let (a, b) = (edge(-1.0, -1.0), edge(1.0, 1.0));
        assert!((a.y + 17.0 - PLOT_GAP).abs() < 0.25, "front {a}");
        assert!((b.x - 25.0 + PLOT_GAP).abs() < 0.25, "the side with a street {b}");
        assert!((a.x + 21.5).abs() < 0.01, "a step round the side without one {a}");
        assert!((b.y - 14.0).abs() < 0.01, "nothing where the neighbour stands {b}");
        tower.category = "civic".into();
        assert!(forecourt(&h, &tower, &plan, &roads).is_none(), "a courthouse keeps its lawn");
    }
}
