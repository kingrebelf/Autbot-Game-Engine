//! Shaping the land a town stands on, as its builders did: humps and hollows between the streets are cut and filled
//! until the ground is even enough for them, and the new ground eases into the old at the edge.
//!
//! The new ground is a smoothed copy of the old one, smoothed only as far as the streets of the place need (a survey
//! grid wants gentler land than lanes that follow the slope). It is laid as terrain edits of their own kind (`KIND`):
//! overlapping discs of sloping plane on a lattice, each blended over the ones before it. `Graded` is the same
//! arithmetic for the planner, so what is planned is what gets built.

use super::terrain::Ground;
use crate::engine::StampDef;
use glam::Vec2;
use std::collections::HashMap;

/// `Stamp::kind` of a disc of sloping plane (twin: `stamp_height` in planet.wgsl).
pub const KIND: f32 = 4.0;
const SPACING: f32 = 48.0;
const RADIUS: f32 = 12.0;
const FALLOFF: f32 = 60.0;
/// Points of the smoothing grid are this far apart.
const STEP: f32 = 24.0;


/// One disc: its centre, the height there and the slope of its plane.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Disc {
    pub p: Vec2,
    pub h: f32,
    pub slope: Vec2,
}

impl Disc {
    /// Its terrain edit: the plane is given by a second point ten metres up the slope.
    pub fn stamp(&self, body: &str) -> StampDef {
        let s = self.slope.length();
        let e = self.p + if s > 1e-5 { self.slope / s } else { Vec2::X } * 10.0;
        StampDef { road_end: Some([e.x, self.h + s * 10.0, e.y]), x: self.p.x, z: self.p.y, radius: RADIUS, height: self.h, kind: KIND, falloff: FALLOFF, body: body.into() }
    }
}

/// Steepest ground (rise over run, over about 50 m) the streets of a pattern are laid out on.
pub fn limit(pattern: &str) -> f32 {
    match pattern {
        "grid" => 0.08,
        "radial" | "cul_de_sac" => 0.11,
        _ => 0.13,
    }
}

/// Most earth a place of that pattern moves: what all but its worst spots are cut or filled by, metres. Machines
/// shape the land for surveyed towns and estates; older places grew with what spades could do.
pub fn most(pattern: &str) -> f32 {
    if matches!(pattern, "grid" | "cul_de_sac") { 28.0 } else { 16.0 }
}

/// Heights on the smoothing grid.
struct Field {
    o: Vec2,
    n: usize,
    h: Vec<f32>,
}

impl Field {
    fn at(&self, i: usize, j: usize) -> f32 {
        self.h[j * self.n + i]
    }
    fn p(&self, i: usize, j: usize) -> Vec2 {
        self.o + Vec2::new(i as f32, j as f32) * STEP
    }
    fn grad(&self, i: usize, j: usize) -> Vec2 {
        Vec2::new(self.at(i + 1, j) - self.at(i - 1, j), self.at(i, j + 1) - self.at(i, j - 1)) / (2.0 * STEP)
    }
    /// Smoothed over about `sigma` metres. Water (weight 0) does not pull the shore down.
    fn blur(&self, dry: &[f32], sigma: f32) -> Field {
        let k = (sigma / STEP).max(0.3);
        // three box filters make a good bell curve; a box of 2m + 1 cells has variance m(m + 1) / 3
        let m = ((0.25 + k * k).sqrt() - 0.5).round().max(1.0) as usize;
        let n = self.n;
        let mut a: Vec<f32> = self.h.iter().zip(dry).map(|(h, w)| h * w).collect();
        let mut b = dry.to_vec();
        let pass = |v: &mut Vec<f32>| {
            let mut sum = vec![0.0f64; n + 1];
            let mut out = vec![0.0; n * n];
            for (step, line) in [(1, n), (n, 1)] {
                for l in 0..n {
                    for i in 0..n {
                        sum[i + 1] = sum[i] + v[l * line + i * step] as f64;
                    }
                    for i in 0..n {
                        let (lo, hi) = (i.saturating_sub(m), (i + m + 1).min(n));
                        out[l * line + i * step] = ((sum[hi] - sum[lo]) / (hi - lo) as f64) as f32;
                    }
                }
                std::mem::swap(v, &mut out);
            }
        };
        for _ in 0..3 {
            pass(&mut a);
            pass(&mut b);
        }
        let h = a.iter().zip(&b).zip(&self.h).map(|((a, b), h)| if *b > 1e-3 { a / b } else { *h }).collect();
        Field { o: self.o, n, h }
    }
}

/// The ground prepared for a place, or None where the land is even enough as it is.
pub struct Plan {
    pub discs: Vec<Disc>,
    /// deepest cut and highest fill, metres (all but the worst twentieth of the places)
    pub cut: f32,
    pub fill: f32,
}

/// Work out how to shape the ground within `areas` (centre, radius) so that nine tenths of it is no steeper than `limit`.
pub fn plan(g: &dyn Ground, areas: &[(Vec2, f32)], limit: f32, most: f32) -> Option<Plan> {
    let ring = (areas.iter().map(|a| a.1).fold(0.0, f32::max) * 0.35).clamp(90.0, 320.0);
    let lo = areas.iter().map(|(c, r)| *c - *r).fold(Vec2::MAX, Vec2::min);
    let hi = areas.iter().map(|(c, r)| *c + *r).fold(Vec2::MIN, Vec2::max);
    if areas.is_empty() {
        return None;
    }
    // metres outside the nearest area
    let out_by = |p: Vec2| areas.iter().map(|(c, r)| p.distance(*c) - r).fold(f32::MAX, f32::min);
    let (centre, half) = ((lo + hi) * 0.5, (hi - lo).max_element() * 0.5 + ring + 400.0);
    let n = (2.0 * half / STEP).ceil() as usize + 1;
    let o = centre - Vec2::splat(half);
    let (mut h, mut w) = (vec![0.0; n * n], vec![0.0; n * n]);
    g.fill_grid(o, STEP, n, &mut h, &mut w);
    let dry: Vec<f32> = h.iter().zip(&w).map(|(h, w)| (h > w) as u32 as f32).collect();
    let land = Field { o, n, h };
    let steep = |f: &Field| {
        let mut v: Vec<f32> = vec![];
        for j in 1..n - 1 {
            for i in 1..n - 1 {
                if dry[j * n + i] > 0.5 && out_by(f.p(i, j)) < 0.0 {
                    v.push(f.grad(i, j).length());
                }
            }
        }
        v.sort_by(f32::total_cmp);
        v.get(v.len() * 9 / 10).copied().unwrap_or(0.0)
    };
    if steep(&land) <= limit {
        return None;
    }
    // earth moved: what nineteen places in twenty are cut or filled by
    let moved = |f: &Field| {
        let mut v: Vec<f32> = (0..n * n).filter(|k| dry[*k] > 0.5 && out_by(f.p(k % n, k / n)) < 0.0).map(|k| (f.h[k] - land.h[k]).abs()).collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len() * 19 / 20).copied().unwrap_or(0.0)
    };
    // no more than the streets need, and never a hill taken away: past `most` the place lives with its slopes
    let mut even = land.blur(&dry, 30.0);
    for s in [45.0, 65.0, 90.0, 120.0, 160.0, 210.0, 270.0] {
        if steep(&even) <= limit {
            break;
        }
        let next = land.blur(&dry, s);
        if moved(&next) > most {
            break;
        }
        even = next;
    }
    // outside, only the small bumps go, so the discs do not show where they end
    let soft = land.blur(&dry, 30.0);
    let mut new = Field { o, n, h: vec![0.0; n * n] };
    for j in 0..n {
        for i in 0..n {
            let t = (out_by(new.p(i, j)) / ring).clamp(0.0, 1.0);
            let t = t * t * (3.0 - 2.0 * t);
            new.h[j * n + i] = even.at(i, j) * (1.0 - t) + soft.at(i, j) * t;
        }
    }
    let mut out = Plan { discs: vec![], cut: 0.0, fill: 0.0 };
    let mut depth = vec![];
    let k = (SPACING / STEP) as usize;
    let near = (((RADIUS + FALLOFF) / STEP).ceil() as usize).min(n / 2 - 1);
    for j in (near..n - near).step_by(k) {
        for i in (near..n - near).step_by(k) {
            let p = new.p(i, j);
            // rivers and shores keep their banks
            if out_by(p) > ring || (j - near..=j + near).any(|b| (i - near..=i + near).any(|a| dry[b * n + a] < 0.5)) {
                continue;
            }
            let d = new.at(i, j) - land.at(i, j);
            depth.push(d);
            out.discs.push(Disc { p, h: new.at(i, j), slope: new.grad(i, j) });
        }
    }
    depth.sort_by(f32::total_cmp);
    if let Some(last) = depth.len().checked_sub(1) {
        (out.cut, out.fill) = ((-depth[last / 20]).max(0.0), depth[last - last / 20].max(0.0));
    }
    (!out.discs.is_empty()).then_some(out)
}

/// The discs moved so that the land follows the finished streets: where a street had to be cut or filled to keep its
/// gradient, the ground along it goes with it, and houses stand level with their street instead of on a bank.
pub fn follow(land: &dyn Ground, discs: &[Disc], roads: &[&super::roads::Road]) -> Vec<Disc> {
    const REACH: f32 = 110.0;
    let mut out = discs.to_vec();
    if out.is_empty() {
        return out;
    }
    // points along the streets, every 12 m or so; what crosses water or a dip on a bridge says nothing about the land
    let mut pts: Vec<(Vec2, f32)> = vec![];
    for r in roads {
        let mut last = f32::MIN;
        let st = super::grading::stations(&r.xz());
        for (k, p) in r.points.iter().enumerate() {
            let bridge = r.structures.iter().any(|x| matches!(x.kind.as_str(), "bridge" | "tunnel" | "ford") && st[k] > x.from_m - 6.0 && st[k] < x.to_m + 6.0);
            if st[k] - last >= 12.0 && !bridge && r.water[k] < r.ground[k] {
                last = st[k];
                pts.push((Vec2::new(p[0], p[2]), p[1]));
            }
        }
    }
    let mut near: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
    for (i, (p, _)) in pts.iter().enumerate() {
        near.entry(((p.x / REACH).floor() as i32, (p.y / REACH).floor() as i32)).or_default().push(i as u32);
    }
    for _ in 0..4 {
        let miss: Vec<f32> = {
            let g = Graded::new(land, &out);
            pts.iter().map(|(p, y)| (y - g.height(p.x, p.y)).clamp(-12.0, 12.0)).collect()
        };
        // how far the ground at `q` is to move: the misses round it, the nearest counting most, less far from any street
        let shift = |q: Vec2| {
            let (cx, cy) = ((q.x / REACH).floor() as i32, (q.y / REACH).floor() as i32);
            let (mut sum, mut w) = (0.0f32, 0.12f32);
            for i in (cx - 1..=cx + 1).flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y))).filter_map(|c| near.get(&c)).flatten() {
                let d2 = pts[*i as usize].0.distance_squared(q);
                let k = (-d2 / (2.0 * 28.0 * 28.0)).exp();
                sum += miss[*i as usize] * k;
                w += k;
            }
            sum / w
        };
        out = out
            .iter()
            .map(|d| {
                let e = 8.0;
                let g = Vec2::new(shift(d.p + Vec2::X * e) - shift(d.p - Vec2::X * e), shift(d.p + Vec2::Y * e) - shift(d.p - Vec2::Y * e)) / (2.0 * e);
                Disc { p: d.p, h: d.h + shift(d.p), slope: d.slope + g }
            })
            .collect();
    }
    out
}

/// A ground with discs laid on it.
pub struct Graded<'a> {
    inner: &'a dyn Ground,
    discs: &'a [Disc],
    cells: HashMap<(i32, i32), Vec<u32>>,
}

const CELL: f32 = 64.0;

impl<'a> Graded<'a> {
    pub fn new(inner: &'a dyn Ground, discs: &'a [Disc]) -> Self {
        let mut cells: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (k, d) in discs.iter().enumerate() {
            let r = Vec2::splat(RADIUS + FALLOFF);
            let (a, b) = (((d.p - r) / CELL).floor().as_ivec2(), ((d.p + r) / CELL).floor().as_ivec2());
            for z in a.y..=b.y {
                for x in a.x..=b.x {
                    cells.entry((x, z)).or_default().push(k as u32);
                }
            }
        }
        Graded { inner, discs, cells }
    }

    fn shape(&self, x: f32, z: f32, mut h: f32) -> f32 {
        let p = Vec2::new(x, z);
        for &k in self.cells.get(&((x / CELL).floor() as i32, (z / CELL).floor() as i32)).into_iter().flatten() {
            let d = &self.discs[k as usize];
            let t = ((d.p.distance(p) - RADIUS) / FALLOFF).clamp(0.0, 1.0);
            let t = 1.0 - t * t * (3.0 - 2.0 * t);
            h += (d.h + d.slope.dot(p - d.p) - h) * t;
        }
        h
    }
}

impl Ground for Graded<'_> {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.shape(x, z, self.inner.height(x, z))
    }
    fn water_level(&self) -> f32 {
        self.inner.water_level()
    }
    fn water_at(&self, x: f32, z: f32) -> f32 {
        self.inner.water_at(x, z)
    }
    fn height_water(&self, x: f32, z: f32) -> (f32, f32) {
        let (h, w) = self.inner.height_water(x, z);
        (self.shape(x, z, h), w)
    }
    fn fill_grid(&self, origin: Vec2, cell: f32, n: usize, h: &mut [f32], w: &mut [f32]) {
        self.inner.fill_grid(origin, cell, n, h, w);
        for j in 0..n {
            for i in 0..n {
                let v = &mut h[j * n + i];
                *v = self.shape(origin.x + i as f32 * cell, origin.y + j as f32 * cell, *v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steep, bumpy hills.
    struct Hills;
    impl Ground for Hills {
        fn height(&self, x: f32, z: f32) -> f32 {
            200.0 + 18.0 * (x / 60.0).sin() * (z / 75.0).cos() + 40.0 * (x / 400.0).sin() + 4.0 * (x / 13.0 + z / 17.0).sin()
        }
        fn water_level(&self) -> f32 {
            40.0
        }
    }

    #[test]
    fn hills_are_evened_out_for_streets_and_meet_the_old_ground_at_the_edge() {
        let p = plan(&Hills, &[(Vec2::ZERO, 400.0)], 0.085, 40.0).expect("these hills need grading");
        let g = Graded::new(&Hills, &p.discs);
        let slope = |g: &dyn Ground, x: f32, z: f32| (g.height(x + 20.0, z) - g.height(x - 20.0, z)).abs() / 40.0;
        let (mut steep, mut bumps, mut n) = (0, 0.0f32, 0);
        for i in -18..18 {
            for j in -18..18 {
                let (x, z) = (i as f32 * 20.0, j as f32 * 20.0);
                n += 1;
                steep += (slope(&g, x, z) > 0.11) as u32;
                // no steps between one disc and the next
                bumps = bumps.max((g.height(x, z) - (g.height(x - 4.0, z) + g.height(x + 4.0, z)) * 0.5).abs());
            }
        }
        assert!(steep * 12 < n, "{steep} of {n} places still steep");
        assert!(bumps < 0.12, "bumps of {bumps} m");
        let far = 400.0 + 320.0 + 80.0;
        assert_eq!(g.height(far, 10.0), Hills.height(far, 10.0));
        assert!(plan(&super::super::terrain::Flat { h: 60.0, water: 40.0 }, &[(Vec2::ZERO, 400.0)], 0.085, 40.0).is_none());
    }

    #[test]
    fn the_engine_lays_the_ground_the_planner_saw() {
        use crate::procgen::{apply_stamps, Stamp, WPos};
        let p = plan(&Hills, &[(Vec2::ZERO, 200.0)], 0.085, 40.0).unwrap();
        let g = Graded::new(&Hills, &p.discs);
        let up = 6_371_000.0;
        let at = |x: f32, z: f32| WPos::from_d(glam::DVec3::new(x as f64, up, z as f64));
        let stamps: Vec<Stamp> = p.discs.iter().map(|d| {
            let s = d.stamp("");
            let e = s.road_end.unwrap();
            Stamp { center: at(s.x, s.z), road: Some([e[0] - s.x, 0.0, e[2] - s.z, e[1] - s.height]), radius: s.radius, height: s.height, kind: s.kind, falloff: s.falloff }
        }).collect();
        let st = crate::stamp_grid::Stamps::new(stamps);
        for k in 0..200 {
            let (x, z) = ((k * 37 % 500) as f32 - 250.0, (k * 91 % 500) as f32 - 250.0);
            let (a, b) = (g.height(x, z), apply_stamps(at(x, z), Hills.height(x, z), &st));
            assert!((a - b).abs() < 0.02, "at {x}, {z}: planned {a}, built {b}");
        }
        assert!(!crate::procgen::cleared(at(0.0, 0.0), &st), "trees keep growing on it");
    }
}
