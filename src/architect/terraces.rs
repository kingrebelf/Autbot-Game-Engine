//! Level ground lot by lot. A town on a slope is built in terraces: each building's ground is level up to its walls,
//! and where two lots of a dense street stand at different heights a retaining wall holds the higher one up
//! (yards.rs `retain`). Houses further apart have a bank between them.

use super::geom::Obb;
use super::settlement::{SettlementPlan, Site};
use super::sites::Pad;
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
        for k in 0..4 {
            let wall = turned(&b.obb, k);
            let strip = |d: f32| Obb { c: wall.to_world(Vec2::new(0.0, -wall.half.y - d * 0.5)), half: Vec2::new(wall.half.x, d * 0.5), angle: wall.angle };
            // the nearest building on this side, and how far it is
            let all = strip(LOOK);
            let next = near.iter().filter(|o| o.obb.overlaps(&all)).map(|o| ((1..=36).map(|i| i as f32 * 0.25).find(|d| o.obb.overlaps(&strip(*d))).unwrap_or(LOOK) - 0.25, *o)).min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((free, o)) = next else { continue };
            path[k] = PATH.min(free * 0.5 - 0.3).max(0.0);
            ease = ease.min(free - 2.0 * path[k]);
            lower[k] = o.pad.is_some_and(|p| p > level);
            let step = o.pad.map_or(0.0, |p| (p - level).abs());
            if let (Some(lot), true) = (b.lot, dense(b) && dense(o) && step > (free * 0.12).max(0.45)) {
                // (up to the lot line, which lies between the two)
                reach[k] = room(&lot, &b.obb, k).clamp(0.0, REACH.min((free - EDGE).max(0.0)));
            }
        }
        close.push(pad(&wider(&b.obb, path), level, ease.clamp(EDGE, 3.0)));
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
    close
}

#[cfg(test)]
mod tests {
    use super::super::{settlement, sites::Shaped};
    use super::*;
    use crate::architect::terrain::{Flat, Ground};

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
