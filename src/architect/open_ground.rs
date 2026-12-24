//! What is left over between buildings in a dense town: car parks get a way in from the street, and bare pieces
//! of block become pocket plazas and small parks.

use super::geom::{self, Obb, Rng, r2};
use super::rules::RuleSet;
use super::settlement::{Feature, SettlementPlan, Site, Square, deg, obb_from};
use super::terrain::Ground;
use glam::Vec2;
use std::collections::HashMap;

/// Things on the ground by place, so that a big town is looked at only near a point.
struct Near(HashMap<(i32, i32), Vec<Obb>>);

impl Near {
    const CELL: f32 = 48.0;

    fn new(it: impl IntoIterator<Item = Obb>) -> Near {
        let mut m: HashMap<(i32, i32), Vec<Obb>> = HashMap::new();
        for o in it {
            for c in Self::cells(&o) {
                m.entry(c).or_default().push(o);
            }
        }
        Near(m)
    }

    fn cells(o: &Obb) -> impl Iterator<Item = (i32, i32)> + use<> {
        let r = Vec2::splat(o.half.length());
        let (lo, hi) = (((o.c - r) / Self::CELL).floor().as_ivec2(), ((o.c + r) / Self::CELL).floor().as_ivec2());
        (lo.x..=hi.x).flat_map(move |x| (lo.y..=hi.y).map(move |y| (x, y)))
    }

    fn hit(&self, o: &Obb) -> bool {
        Self::cells(o).any(|c| self.0.get(&c).is_some_and(|v| v.iter().any(|b| b.overlaps(o))))
    }

    /// Is one of them within `r` of a point (of at most a cell)?
    fn within(&self, p: Vec2, r: f32) -> bool {
        Self::cells(&Obb { c: p, half: Vec2::splat(r * 0.71), angle: 0.0 }).any(|c| self.0.get(&c).is_some_and(|v| v.iter().any(|b| b.distance(p) < r)))
    }
}

fn band(a: Vec2, b: Vec2, w: f32) -> Obb {
    let d = b - a;
    Obb { c: (a + b) * 0.5, half: Vec2::new(d.length() * 0.5, w * 0.5), angle: -d.y.atan2(d.x) }
}

fn road_bands(plan: &SettlementPlan, more: f32) -> Vec<Obb> {
    plan.roads.iter().flat_map(|r| {
        let p = r.xz();
        let w = r.width_m + more * 2.0;
        p.windows(2).filter(|w| w[0].distance(w[1]) > 0.01).map(|s| band(s[0], s[1], w)).collect::<Vec<_>>()
    }).collect()
}

/// Width of the way into a car park.
const DRIVE_M: f32 = 6.5;

/// A way in from the nearest street for the sheets of one car park. `None` when no straight way is free: nobody could
/// park there. Empty when a sheet lies at a street already.
pub(super) fn way_in(plan: &SettlementPlan, sheets: &[Obb]) -> Option<Option<Obb>> {
    let Some(first) = sheets.first() else { return None };
    let reach = sheets.iter().map(|s| s.c.distance(first.c) + s.half.length()).fold(0.0, f32::max) + 80.0;
    let solid: Vec<Obb> = plan.buildings.iter().map(|b| b.obb.grow(0.8)).chain(plan.plots.iter().filter(|p| p.used).map(|p| p.obb)).filter(|o| o.c.distance(first.c) < reach + o.half.length()).collect();
    let mut best: Option<(f32, Obb)> = None;
    for r in plan.roads.iter().filter(|r| r.role != "path" && r.class != "path") {
        let line = r.xz();
        if geom::dist_point_poly(first.c, &line).0 > reach {
            continue;
        }
        let half = r.width_m * 0.5;
        for s in sheets {
            // from points along each side of the sheet, straight out
            let sides = [(Vec2::X, s.half.x, s.half.y), (-Vec2::X, s.half.x, s.half.y), (Vec2::Y, s.half.y, s.half.x), (-Vec2::Y, s.half.y, s.half.x)];
            for (n, out, along) in sides {
                let t = n.perp();
                let k = ((along * 2.0 / 8.0) as i32).max(1);
                for i in 0..=k {
                    let u = (along - DRIVE_M * 0.5).max(0.0) * (i as f32 / k as f32 * 2.0 - 1.0);
                    let a = s.to_world(n * out + t * u);
                    let (d, at) = geom::dist_point_poly(a, &line);
                    let q = geom::poly_at(&line, at).0;
                    let gap = d - half;
                    if gap > 60.0 || best.as_ref().is_some_and(|b| b.0 <= gap) || at < 9.0 || at > geom::poly_len(&line) - 9.0 {
                        continue;
                    }
                    let dir = (q - a).normalize_or_zero();
                    let (wx, wn) = (s.to_world(n) - s.c, dir);
                    // (it leaves the sheet more or less straight)
                    if d > 0.5 && wx.dot(wn) < 0.8 {
                        continue;
                    }
                    let way = band(a - dir * 1.0, q - dir * (half - 0.3), DRIVE_M);
                    if solid.iter().any(|o| o.overlaps(&way)) {
                        continue;
                    }
                    best = Some((gap, way));
                }
            }
        }
    }
    best.map(|(gap, way)| (gap > 0.6).then_some(way))
}

/// Pocket plazas and small parks on the bare ground between the bigger buildings of towns from the railway age on.
pub(super) fn fill(plan: &mut SettlementPlan, rs: &RuleSet, g: &dyn Ground) {
    const CELL: f32 = 4.0;
    // (houses have gardens, works have yards: this is for blocks of flats, offices, shops and public buildings)
    let urban = |b: &&Site| if b.category == "residential" { b.floors >= 4 } else { !matches!(b.category.as_str(), "industrial" | "agricultural" | "infrastructure") && b.floors >= 2 };
    if !matches!(rs.era.as_str(), "industrial" | "modern" | "near_future" | "far_future") || plan.buildings.iter().filter(urban).count() < 8 {
        return;
    }
    // along the way most buildings stand
    let mut turns: HashMap<i32, f32> = HashMap::new();
    for b in &plan.buildings {
        *turns.entry((b.obb.angle.to_degrees().rem_euclid(90.0) / 3.0) as i32).or_default() += b.obb.area();
    }
    let turn = turns.iter().max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0))).map_or(0.0, |t| (*t.0 as f32 * 3.0 + 1.5).to_radians());
    let turn = plan.buildings.iter().map(|b| b.obb.angle.rem_euclid(std::f32::consts::FRAC_PI_2)).min_by(|a, b| (a - turn).abs().total_cmp(&(b - turn).abs())).unwrap_or(turn);
    let houses = Near::new(plan.buildings.iter().filter(urban).map(|b| b.obb));
    let doors = plan.buildings.iter().map(|b| Obb { c: b.obb.to_world(Vec2::new(0.0, -b.obb.half.y - 7.0)), half: Vec2::new((b.obb.half.x * 0.6).min(5.0), 7.0), angle: b.obb.angle });
    let taken = Near::new(
        plan.buildings.iter().map(|b| b.lot.unwrap_or(b.obb).grow(2.0))
            .chain(doors)
            .chain(plan.plots.iter().filter(|p| p.used).map(|p| p.obb.grow(0.5)))
            .chain(plan.squares.iter().map(|s| s.obb.grow(3.0)))
            .chain(plan.features.iter().map(|f| obb_from(Vec2::new(f.pos[0], f.pos[2]), f.size[0], f.size[2], f.yaw_deg.to_radians()).grow(1.5)))
            .chain(road_bands(plan, 1.0)),
    );
    let streets = Near::new(road_bands(plan, 0.0));
    let centre = Vec2::from(plan.centre);
    let reach = plan.buildings.iter().map(|b| b.obb.c.distance(centre)).fold(0.0, f32::max).min(plan.radius_m * 1.3) + 20.0;
    let frame = Obb { c: centre, half: Vec2::splat(reach), angle: turn };
    let n = (reach * 2.0 / CELL) as usize;
    let at = |i: usize, j: usize| frame.to_world((Vec2::new(i as f32, j as f32) + 0.5) * CELL - reach);
    let mut free: Vec<bool> = {
        use rayon::prelude::*;
        (0..n * n).into_par_iter().map(|k| {
            let p = at(k % n, k / n);
            p.distance(centre) < reach && houses.within(p, 40.0) && !taken.hit(&Obb { c: p, half: Vec2::splat(CELL * 0.5), angle: turn })
        }).collect()
    };
    let water = g.water_level() + 0.4;
    let mut rng = Rng::new(plan.seed ^ 0x0090_C4E7);
    // the biggest rectangles first, none longer than a block's worth
    let (least, most) = ((14.0 / CELL).ceil() as usize, (56.0 / CELL) as usize);
    let mut found: Vec<(usize, [usize; 4])> = vec![];
    let widest = |free: &[bool], i: usize, j: usize| -> Option<(usize, [usize; 4])> {
        let mut w = most;
        let mut best: Option<(usize, [usize; 4])> = None;
        for h in 1..=most {
            if j + h > n {
                break;
            }
            w = (i..(i + w).min(n)).take_while(|x| free[(j + h - 1) * n + x]).count();
            if w < least {
                break;
            }
            if h >= least && best.is_none_or(|b| w * h > b.0) {
                best = Some((w * h, [i, j, w, h]));
            }
        }
        best
    };
    for j in 0..n {
        for i in 0..n {
            if free[j * n + i] {
                found.extend(widest(&free, i, j));
            }
        }
    }
    if std::env::var_os("ARCH_DEBUG").is_some() {
        eprintln!("open ground: {} free cells of {}, {} rectangles", free.iter().filter(|f| **f).count(), n * n, found.len());
    }
    let mut heap: std::collections::BinaryHeap<_> = found.into_iter().map(|(a, [i, j, ..])| (a, std::cmp::Reverse((j, i)))).collect();
    while let Some((a, std::cmp::Reverse((j, i)))) = heap.pop() {
        let Some((now, [i, j, w, h])) = widest(&free, i, j) else { continue };
        if now < a {
            heap.push((now, std::cmp::Reverse((j, i))));
            continue;
        }
        for y in j..j + h {
            free[y * n + i..y * n + i + w].fill(false);
        }
        let (a, b) = (at(i, j), at(i + w - 1, j + h - 1));
        let o = Obb { c: (a + b) * 0.5, half: Vec2::new(w as f32, h as f32) * CELL * 0.5 - 0.5, angle: turn };
        let hs: Vec<f32> = o.corners().into_iter().chain([o.c]).map(|p| g.height(p.x, p.y)).collect();
        let (lo, hi) = hs.iter().fold((f32::MAX, f32::MIN), |(a, b), h| (a.min(*h), b.max(*h)));
        if lo < water || hi - lo > o.half.length() * 2.0 * 0.09 {
            continue;
        }
        // inside the town, not beyond its last houses: something built or a street on three sides of it
        let sides = [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y].into_iter().filter(|d| {
            let edge = o.half.x * d.x.abs() + o.half.y * d.y.abs();
            (1..=5).any(|k| {
                let p = o.to_world(*d * (edge + k as f32 * 10.0));
                houses.within(p, 6.0) || streets.within(p, 6.0)
            })
        });
        if sides.count() < 3 {
            continue;
        }
        let by_street = o.corners().iter().any(|p| streets.within(*p, 7.0));
        let kind = if by_street && o.half.max_element() < 20.0 && rng.chance(0.75) { "pocket_plaza" } else { "pocket_park" };
        plan.squares.push(Square { kind: kind.into(), centre: [r2(o.c.x), r2(o.c.y)], size: [r2(o.half.x * 2.0), r2(o.half.y * 2.0)], angle_deg: deg(turn), obb: o });
    }
}

/// The car park sheets of one lot with their way in, as features. Sheets too narrow for a car to turn on are left out.
pub(super) fn car_park(plan: &SettlementPlan, f: &Feature, sheets: Vec<Obb>, g: &dyn Ground) -> Vec<Feature> {
    let sheets: Vec<Obb> = sheets.into_iter().filter(|o| o.half.min_element() * 2.0 > 11.0).collect();
    let Some(way) = way_in(plan, &sheets) else { return vec![] };
    let put = |kind: &str, o: &Obb| Feature { kind: kind.into(), pos: [o.c.x, g.height(o.c.x, o.c.y), o.c.y], yaw_deg: deg(o.angle), size: [o.half.x * 2.0, f.size[1], o.half.y * 2.0] };
    sheets.iter().map(|o| put(&f.kind, o)).chain(way.iter().map(|o| put("drive", o))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architect::{Library, roads::Router, terrain::Flat};

    #[test]
    fn a_car_park_has_a_way_in_or_is_left_out() {
        let rs = Library::get().resolve(&Default::default()).unwrap();
        let g = Flat { h: 60.0, water: 40.0 };
        let router = Router { g: &g, rs: &rs, seed: 1 };
        let mut plan = SettlementPlan::empty();
        plan.roads.push(router.build(1, &rs.roads.street_class, &[Vec2::ZERO, Vec2::X * 200.0], "test").unwrap());
        let edge = plan.roads[0].width_m * 0.5;
        let lot = |z: f32| Obb { c: Vec2::new(100.0, z), half: Vec2::new(30.0, 20.0), angle: 0.0 };
        assert!(way_in(&plan, &[lot(edge + 20.0)]).unwrap().is_none(), "at the street");
        let way = way_in(&plan, &[lot(edge + 50.0)]).unwrap().expect("a drive");
        assert!((way.half.x * 2.0 - 31.0).abs() < 3.0, "{way:?}");
        assert!(way_in(&plan, &[lot(edge + 150.0)]).is_none());
    }
}
