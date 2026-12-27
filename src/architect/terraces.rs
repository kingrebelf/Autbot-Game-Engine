//! Level ground lot by lot. A town on a slope is built in terraces: each building's ground is level up to its walls,
//! and where two lots of a dense street stand at different heights a retaining wall holds the higher one up
//! (yards.rs `retain`). Houses further apart have a bank between them.

use super::geom::{self, Obb};
use super::settlement::{SettlementPlan, Site};
use super::sites::Pad;
use super::terrain::Ground;
use glam::Vec2;
use std::collections::HashMap;

/// How far from its walls a building looks for the next one.
const LOOK: f32 = 9.0;
/// The path's width round a building that is level where there is room for it.
const PATH: f32 = 1.2;
/// How far from its walls a terrace may reach.
const REACH: f32 = 7.0;
/// Over how much ground a terrace's edge falls to the next lot: the thickness of the wall in front of it.
const EDGE: f32 = 0.35;
/// How far the lower lot's level reaches under the wall and what lies behind it: the drawn ground is a mesh, and what
/// is left of the slope in it must not stick out at the foot of the wall.
const UNDER: f32 = 0.3;

/// The same rectangle seen from another of its sides: `k` quarter turns on, so that that side is the front.
pub(super) fn turned(o: &Obb, k: usize) -> Obb {
    Obb { c: o.c, half: if k % 2 == 1 { Vec2::new(o.half.y, o.half.x) } else { o.half }, angle: o.angle + k as f32 * std::f32::consts::FRAC_PI_2 }
}

/// A rectangle with `m[k]` more on its side `k` (0 = the front, -z; the others as in `turned`).
fn wider(o: &Obb, m: [f32; 4]) -> Obb {
    let out = |k: usize| {
        let w = turned(o, k);
        (w.to_world(Vec2::new(0.0, -1.0)) - w.c) * (m[k] * 0.5)
    };
    Obb { c: o.c + (0..4).map(out).sum::<Vec2>(), half: o.half + Vec2::new(m[1] + m[3], m[0] + m[2]) * 0.5, angle: o.angle }
}

/// From the wall on side `k` of a building to the edge of its lot.
fn room(lot: &Obb, o: &Obb, k: usize) -> f32 {
    let (side, wall) = (turned(lot, k), turned(o, k));
    side.half.y + side.to_local(wall.to_world(Vec2::new(0.0, -wall.half.y))).y
}

/// Blocks, offices and shops, with paving round them (not houses in their gardens).
pub(super) fn dense(b: &Site) -> bool {
    !matches!(b.era.as_str(), "prehistoric" | "ancient" | "medieval" | "early_modern") && !b.stilts && (b.category == "commercial" || b.category == "residential" && b.floors >= 4)
}

/// Length of wall that shares one height of `Site::land`.
const STEP: f32 = 3.0;
/// Land this far below the level of a building's pad is left as it is: the wall goes down to it.
const DEEP: f32 = 0.4;
/// How far inside the walls the level ground of a building ends where the land outside is lower.
const INSIDE: f32 = 1.0;

/// The land along the four walls of a building.
pub(super) fn land_beside(g: &dyn Ground, o: &Obb) -> [Vec<f32>; 4] {
    if o.half.min_element() < 2.0 * INSIDE {
        return Default::default();
    }
    std::array::from_fn(|k| {
        let wall = turned(o, k);
        let n = (wall.half.x * 2.0 / STEP).ceil().max(1.0);
        (0..n as usize).map(|i| wall.to_world(Vec2::new(wall.half.x * ((2 * i + 1) as f32 / n - 1.0), -wall.half.y - 1.5))).map(|p| (g.height(p.x, p.y) * 100.0).round() / 100.0).collect()
    })
}

/// The stretches of the wall on side `k` along which the ground is level: where the land would come over the floor, or
/// near it anyhow. From, to (along the wall, from its middle) and how high the land lies over the level.
fn held(b: &Site, k: usize, level: f32) -> Vec<(f32, f32, f32)> {
    let (n, half) = (b.land[k].len() as f32, turned(&b.obb, k).half.x);
    let at = |i: usize| half * (2.0 * i as f32 / n - 1.0);
    let mut out: Vec<(f32, f32, f32)> = vec![];
    for (i, h) in b.land[k].iter().map(|h| h - level).enumerate().filter(|(_, h)| *h > -DEEP) {
        match out.last_mut().filter(|r| (r.1 - at(i)).abs() < 0.01) {
            Some(r) => (r.1, r.2) = (at(i + 1), r.2.max(h)),
            None => out.push((at(i), at(i + 1), h)),
        }
    }
    out
}

fn pad(o: &Obb, level: f32, ease: f32) -> Pad {
    let (a, b) = (o.to_world(Vec2::new(0.0, -o.half.y)), o.to_world(Vec2::new(0.0, o.half.y)));
    Pad { a: a.into(), b: b.into(), half: o.half.x, ya: level, yb: level, ease, bare: false }
}

/// The level ground of every building in the shape of the building, laid over the wide discs of `pad_edits`: those
/// reach under the walls of the next building and would lift or lower the ground there.
pub(super) fn pads(plan: &SettlementPlan) -> Vec<Pad> {
    const CELL: f32 = 48.0;
    let cell = |p: Vec2| (p / CELL).floor().as_ivec2();
    let mut by_place: HashMap<(i32, i32), Vec<&Site>> = HashMap::new();
    for b in &plan.buildings {
        let r = Vec2::splat(b.obb.half.length() + LOOK);
        let (lo, hi) = (cell(b.obb.c - r), cell(b.obb.c + r));
        for x in lo.x..=hi.x {
            for y in lo.y..=hi.y {
                by_place.entry((x, y)).or_default().push(b);
            }
        }
    }
    let (mut close, mut terraces) = (vec![], vec![]);
    for b in &plan.buildings {
        let Some(level) = b.pad else { continue };
        // (everything whose box, LOOK wider, touches this one's cells)
        let r = Vec2::splat(b.obb.half.length());
        let (lo, hi) = (cell(b.obb.c - r), cell(b.obb.c + r));
        let mut near: Vec<&Site> = (lo.x..=hi.x).flat_map(|x| (lo.y..=hi.y).map(move |y| (x, y))).filter_map(|k| by_place.get(&k)).flatten().copied().filter(|o| o.id != b.id && o.obb.c.distance(b.obb.c) < b.obb.half.length() + o.obb.half.length() + LOOK).collect();
        near.sort_unstable_by_key(|o| o.id);
        near.dedup_by_key(|o| o.id);
        let (mut path, mut reach, mut lower) = ([PATH; 4], [0.0f32; 4], [false; 4]);
        let mut ease = 3.0f32;
        // (a neighbour close by, or a house in its garden: level on that side whatever the land does)
        let mut whole = [b.land[0].is_empty(); 4];
        for k in 0..4 {
            let wall = turned(&b.obb, k);
            let strip = |d: f32| Obb { c: wall.to_world(Vec2::new(0.0, -wall.half.y - d * 0.5)), half: Vec2::new(wall.half.x, d * 0.5), angle: wall.angle };
            // the nearest building on this side, and how far it is
            let all = strip(LOOK);
            let next = near.iter().filter(|o| o.obb.overlaps(&all)).map(|o| ((1..=36).map(|i| i as f32 * 0.25).find(|d| o.obb.overlaps(&strip(*d))).unwrap_or(LOOK) - 0.25, *o)).min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((free, o)) = next else { continue };
            path[k] = PATH.min(free * 0.5 - 0.3).max(0.0);
            whole[k] = true;
            ease = ease.min(free - 2.0 * path[k]);
            lower[k] = o.pad.is_some_and(|p| p > level);
            let step = o.pad.map_or(0.0, |p| (p - level).abs());
            if let (Some(lot), true) = (b.lot, dense(b) && dense(o) && step > (free * 0.12).max(0.45)) {
                // (up to the lot line, which lies between the two)
                reach[k] = room(&lot, &b.obb, k).clamp(0.0, REACH.min((free - EDGE).max(0.0)));
            }
        }
        let ease = ease.clamp(EDGE, 3.0);
        if whole == [true; 4] {
            close.push(pad(&wider(&b.obb, path), level, ease));
        } else {
            // (no higher than the land round it: under a floor well above the slope nothing needs filling, and a tall
            // block of earth would show through the walls)
            let top = b.land.iter().flatten().fold(f32::MIN, |a, h| a.max(*h)).min(level);
            close.push(Pad { bare: true, ..pad(&wider(&b.obb, [-INSIDE; 4]), top, INSIDE * 0.9) });
            for k in 0..4 {
                let wall = turned(&b.obb, k);
                let runs = if whole[k] { vec![(-wall.half.x, wall.half.x, 0.0)] } else { held(b, k, level) };
                for (from, to, high) in runs {
                    let o = Obb { c: wall.to_world(Vec2::new((from + to) * 0.5, -wall.half.y + (INSIDE * 1.5 - path[k]) * 0.5)), half: Vec2::new((to - from) * 0.5, (INSIDE * 1.5 + path[k]) * 0.5), angle: wall.angle };
                    // (a bank up to land that lies higher)
                    let bank = if whole[k] { ease } else { (1.5 + 1.6 * high.max(0.0)).clamp(EDGE, 7.0).min(if ease < 3.0 { ease } else { 7.0 }) };
                    close.push(pad(&o, level, bank));
                }
                if !whole[k] {
                    path[k] = -INSIDE;
                }
            }
        }
        if let (Some(lot), true) = (b.lot, reach.iter().any(|r| *r > 0.0)) {
            // along a wall the whole width of the lot is level
            let mut m = std::array::from_fn(|k| reach[k].max(path[k]));
            for k in 0..4 {
                if reach[k] > 0.0 {
                    for s in [(k + 1) % 4, (k + 3) % 4] {
                        // (not out over the street: that side keeps its slope to the pavement)
                        if s != 0 {
                            m[s] = f32::max(m[s], room(&lot, &b.obb, s).clamp(0.0, REACH));
                        }
                    }
                }
            }
            for k in 0..4 {
                if reach[k] > 0.0 && lower[k] {
                    m[k] += UNDER;
                }
            }
            terraces.push(pad(&wider(&b.obb, m), level, EDGE));
        }
    }
    // the lower lot reaches up to the lot line, the wall stands on the higher one
    terraces.sort_by(|a, b| b.ya.total_cmp(&a.ya));
    close.extend(terraces);
    close.extend(plan.squares.iter().filter(|s| plan.buildings.iter().any(|b| dense(b) && s.obb.grow(LOOK).overlaps(&b.obb))).flat_map(|s| even(plan, &s.obb)));
    close
}

/// The ground of a square or a small park among big buildings: one even plane that follows the streets along it, up to
/// the walls next door, whose own level ground would bend its paths. Laid in strips, because a pad slopes one way only.
fn even(plan: &SettlementPlan, o: &Obb) -> Vec<Pad> {
    /// How far a street may lie from the edge that follows it.
    const BESIDE: f32 = 8.0;
    /// The steepest a square gets.
    const STEEP: f32 = 0.1;
    let streets: Vec<(Vec<Vec2>, &super::roads::Road)> = plan.roads.iter().map(|r| (r.xz(), r)).filter(|(l, r)| l.len() > 1 && geom::dist_point_poly(o.c, l).0 < o.half.length() + r.width_m * 0.5 + BESIDE).collect();
    // heights of the streets along the edges
    let mut seen: Vec<(Vec2, f32)> = vec![];
    for k in 0..4 {
        let side = turned(o, k);
        let n = (side.half.x * 2.0 / 3.0).ceil().max(1.0) as usize;
        for i in 0..=n {
            let p = side.to_world(Vec2::new(side.half.x * (2.0 * i as f32 / n as f32 - 1.0), -side.half.y));
            let next = streets.iter().map(|(l, r)| (geom::dist_point_poly(p, l), l, r)).map(|((d, s), l, r)| (d - r.width_m * 0.5, s, l, r)).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, s, l, r)) = next.filter(|n| n.0 < BESIDE) {
                seen.push((o.to_local(p), height(l, r, s)));
            }
        }
    }
    if seen.is_empty() {
        return vec![];
    }
    // the plane through them (level across where there is a street on one side only)
    let n = seen.len() as f32;
    let (mid, mean) = (seen.iter().map(|s| s.0).sum::<Vec2>() / n, seen.iter().map(|s| s.1).sum::<f32>() / n);
    let (mut xx, mut xz, mut zz, mut xh, mut zh) = (1.0 * n, 0.0, 1.0 * n, 0.0, 0.0);
    for (p, h) in &seen {
        let (d, h) = (*p - mid, h - mean);
        (xx, xz, zz, xh, zh) = (xx + d.x * d.x, xz + d.x * d.y, zz + d.y * d.y, xh + d.x * h, zh + d.y * h);
    }
    let det = xx * zz - xz * xz;
    let slope = Vec2::new((xh * zz - zh * xz) / det, (zh * xx - xh * xz) / det).clamp(Vec2::splat(-STEEP), Vec2::splat(STEEP));
    let level = |p: Vec2| mean + slope.dot(p - mid);
    // strips along the steeper way, no more than 4 cm from one to the next
    let along_x = slope.x.abs() > slope.y.abs();
    let (long, wide, across) = if along_x { (o.half.x, o.half.y, slope.y) } else { (o.half.y, o.half.x, slope.x) };
    let count = (across.abs() * wide * 2.0 / 0.04).ceil().clamp(1.0, 40.0);
    let half = wide / count;
    let free = plan.buildings.iter().filter(|b| b.obb.c.distance(o.c) < b.obb.half.length() + o.half.length() + 2.0).map(|b| (1..=6).map(|i| i as f32 * 0.25).find(|d| b.obb.overlaps(&o.grow(*d))).unwrap_or(1.5)).fold(1.5, f32::min);
    (0..count as usize)
        .map(|i| {
            let v = half * (2 * i + 1) as f32 - wide;
            let at = |u: f32| if along_x { Vec2::new(u, v) } else { Vec2::new(v, u) };
            let (a, b) = (at(-long), at(long));
            Pad { a: o.to_world(a).into(), b: o.to_world(b).into(), half, ya: level(a), yb: level(b), ease: free.max(EDGE), bare: false }
        })
        .collect()
}

/// Height of a street at `s` metres along it.
fn height(line: &[Vec2], r: &super::roads::Road, s: f32) -> f32 {
    let mut left = s;
    for (i, w) in line.windows(2).enumerate() {
        let l = w[0].distance(w[1]);
        if left <= l || i + 2 == line.len() {
            let t = (left / l.max(1e-3)).clamp(0.0, 1.0);
            return r.points[i][1] + (r.points[i + 1][1] - r.points[i][1]) * t;
        }
        left -= l;
    }
    r.points[0][1]
}

#[cfg(test)]
mod tests {
    use super::super::{settlement, sites::Shaped};
    use super::*;
    use crate::architect::terrain::Flat;

    /// A shop on a slope: the ground used to be heaped up round it to the level of its floor.
    #[test]
    fn land_runs_on_to_the_walls_of_a_shop_on_a_slope() {
        struct Slope;
        impl Ground for Slope {
            fn height(&self, x: f32, _: f32) -> f32 {
                60.0 + (x - 5000.0) * 0.1
            }
            fn water_level(&self) -> f32 {
                0.0
            }
        }
        let rs = crate::architect::tests::lib().resolve(&crate::architect::tests::profile("modern", "north_america", "middle", "town")).unwrap();
        let mut plan = settlement::generate(&Flat { h: 60.0, water: 40.0 }, &rs, &settlement::Options { population: Some(300), seed: 4, ..Default::default() });
        let mut b = plan.buildings[0].clone();
        (b.floors, b.category, b.era, b.stilts, b.angle_deg, b.lot, b.pad) = (1, "commercial".into(), "modern".into(), false, 0.0, None, Some(60.0));
        b.obb = Obb { c: Vec2::splat(5000.0), half: Vec2::new(14.0, 9.0), angle: 0.0 };
        b.land = land_beside(&Slope, &b.obb);
        (plan.buildings, plan.squares) = (vec![b], vec![]);
        let p = pads(&plan);
        let land = Shaped::new(&Slope, &[], &p);
        let off = |x: f32, z: f32| land.height(5000.0 + x, 5000.0 + z) - Slope.height(5000.0 + x, 0.0);
        // below: as it was, from the wall on and along both sides
        for (x, z) in [(-14.2, 0.0), (-16.0, 5.0), (-14.0, 9.2), (-10.0, 9.5), (-10.0, -10.0), (-9.0, 12.0)] {
            assert!(off(x, z).abs() < 0.05, "heaped up by {} at {x}, {z}", off(x, z));
        }
        // above: cut down to the level, and nowhere over it inside the walls
        assert!((land.height(5014.5, 5000.0) - 60.0).abs() < 0.02);
        for i in -14..=14 {
            for j in -9..=9 {
                assert!(land.height(5000.0 + i as f32, 5000.0 + j as f32) < 60.05, "over the floor at {i}, {j}");
            }
        }
    }

    /// A pocket park on a corner between two sloping streets, with a tower on higher ground right behind it: its paths
    /// used to climb over the tower's level ground.
    #[test]
    fn a_park_is_even_up_to_the_walls_next_door() {
        let g = Flat { h: 60.0, water: 40.0 };
        let rs = crate::architect::tests::lib().resolve(&crate::architect::tests::profile("modern", "north_america", "middle", "town")).unwrap();
        let mut plan = settlement::generate(&g, &rs, &settlement::Options { population: Some(300), seed: 4, ..Default::default() });
        let router = crate::architect::roads::Router { g: &g, rs: &rs, seed: 1 };
        let land = |p: Vec2| 60.0 + (p.x - 5000.0) * 0.04 + (p.y - 5000.0) * 0.02;
        let street = |id: usize, a: Vec2, b: Vec2| {
            let mut r = router.build_line(id, "street", &[a, b], "test").unwrap();
            r.points.iter_mut().for_each(|p| p[1] = land(Vec2::new(p[0], p[2])));
            r
        };
        let park = Obb { c: Vec2::splat(5000.0), half: Vec2::new(14.0, 12.0), angle: 0.0 };
        plan.roads = vec![street(0, Vec2::new(4900.0, 4980.0), Vec2::new(5100.0, 4980.0)), street(1, Vec2::new(4978.0, 4900.0), Vec2::new(4978.0, 5100.0))];
        plan.squares = vec![settlement::Square { kind: "pocket_park".into(), centre: park.c.into(), size: (park.half * 2.0).into(), angle_deg: 0.0, obb: park }];
        let mut b = plan.buildings[0].clone();
        (b.floors, b.category, b.era, b.stilts, b.angle_deg, b.lot, b.pad) = (20, "commercial".into(), "modern".into(), false, 0.0, None, Some(62.5));
        b.obb = Obb { c: Vec2::new(5025.0, 5000.0), half: Vec2::new(10.0, 14.0), angle: 0.0 };
        plan.buildings = vec![b];
        let p = pads(&plan);
        let shaped = Shaped::new(&g, &[], &p);
        let at = |x: f32, z: f32| shaped.height(5000.0 + x, 5000.0 + z);
        for z in [-11.5f32, 0.0, 11.5] {
            for x in [-8.0f32, -4.0, 0.0, 4.0, 8.0] {
                let bend = at(x - 5.0, z) + at(x + 5.0, z) - 2.0 * at(x, z);
                assert!(bend.abs() < 0.05, "{x}, {z}: bent by {bend} m");
            }
        }
        // at its edges the park has the height of the street there
        for (x, z, street) in [(-7.0, -11.5, 59.32), (0.0, -11.5, 59.6), (13.5, -11.5, 60.14), (-13.5, -4.0, 59.04), (-13.5, 11.5, 59.35)] {
            assert!((at(x, z) - street).abs() < 0.15, "{x}, {z}: {} beside a street at {street}", at(x, z));
        }
        assert!((shaped.height(5015.6, 5000.0) - 62.5).abs() < 0.05, "the tower keeps its ground");
    }

    /// Two towers 4 m apart whose ground differs by 2 m: level up to the walls of both, and the step on the lot line.
    #[test]
    fn ground_is_level_up_to_the_walls_of_neighbours() {
        let g = Flat { h: 60.0, water: 40.0 };
        let rs = crate::architect::tests::lib().resolve(&crate::architect::tests::profile("modern", "north_america", "middle", "town")).unwrap();
        let mut plan = settlement::generate(&g, &rs, &settlement::Options { population: Some(300), seed: 4, ..Default::default() });
        let mut a = plan.buildings[0].clone();
        (a.floors, a.category, a.era, a.stilts, a.angle_deg) = (20, "commercial".into(), "modern".into(), false, 0.0);
        let mut b = a.clone();
        let place = |s: &mut Site, id: usize, x: f32, level: f32| {
            s.id = id;
            s.obb = Obb { c: Vec2::new(x, 5000.0), half: Vec2::new(12.0, 14.0), angle: 0.0 };
            s.lot = Some(s.obb.grow(2.0));
            (s.pad, s.ground_min, s.ground_max) = (Some(level), 60.0, 62.0);
        };
        place(&mut a, 0, 5000.0, 60.0);
        place(&mut b, 1, 5028.0, 62.0);
        for pair in [[a.clone(), b.clone()], [b, a]] {
            plan.buildings = pair.to_vec();
            let p = pads(&plan);
            let land = Shaped::new(&g, &[], &p);
            for z in [-13.0f32, 0.0, 13.0] {
                for x in [0.0, 11.9, 13.9] {
                    assert!((land.height(5000.0 + x, 5000.0 + z) - 60.0).abs() < 0.02, "the lower one at {x}, {z}: {}", land.height(5000.0 + x, 5000.0 + z));
                }
                for x in [14.7, 16.1, 28.0] {
                    assert!((land.height(5000.0 + x, 5000.0 + z) - 62.0).abs() < 0.02, "the higher one at {x}, {z}: {}", land.height(5000.0 + x, 5000.0 + z));
                }
            }
        }
    }
}
