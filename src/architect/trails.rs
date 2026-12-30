//! Worn footpaths over a town's open ground. Nobody lays them: they come where people walk day after day, from the
//! streets to the towers they keep watch on, along the lie of the land and round what stands in the way. Whoever goes
//! next takes the path that is there already, so the ways run together like the branches of a tree.

use super::draw::Painter;
use super::geom::{self, Obb};
use super::kit;
use super::settlement::SettlementPlan;
use glam::{IVec2, Vec2, Vec3};
use serde_json::json;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Half the width of the drawn ribbon; the shader (entity.wgsl `trail_worn`) lets its ragged edge end inside it.
const HALF_M: f32 = 0.95;
/// How far a path lies above the ground it is worn into: under the blades beside it, over the ground's own mesh.
const LIFT_M: f32 = 0.012;
/// Shorter ways are the verge of the street itself.
const SHORTEST_M: f32 = 6.0;

/// The ground a path may take, in squares.
struct Field {
    low: Vec2,
    cell: f32,
    n: IVec2,
    /// what a metre costs there; infinite where nobody can go
    cost: Vec<f32>,
    /// a street, a square or a path that is there already
    goal: Vec<bool>,
}

impl Field {
    fn at(&self, p: Vec2) -> Option<usize> {
        let c = ((p - self.low) / self.cell).floor().as_ivec2();
        (c.cmpge(IVec2::ZERO).all() && c.cmplt(self.n).all()).then(|| (c.y * self.n.x + c.x) as usize)
    }
    fn mid(&self, i: usize) -> Vec2 {
        let i = i as i32;
        self.low + (Vec2::new((i % self.n.x) as f32, (i / self.n.x) as f32) + 0.5) * self.cell
    }
    /// The squares whose middle lies in a box.
    fn inside(&self, o: &Obb) -> Vec<usize> {
        let r = Vec2::splat(o.half.length());
        let lo = ((o.c - r - self.low) / self.cell).floor().as_ivec2().max(IVec2::ZERO);
        let hi = ((o.c + r - self.low) / self.cell).ceil().as_ivec2().min(self.n - 1);
        (lo.y..=hi.y).flat_map(|y| (lo.x..=hi.x).map(move |x| (y * self.n.x + x) as usize)).filter(|&i| o.contains(self.mid(i))).collect()
    }
    /// The cheapest way from a point to the nearest goal.
    fn way(&self, from: Vec2) -> Option<Vec<Vec2>> {
        let start = self.at(from)?;
        let mut best = std::collections::HashMap::from([(start, (0.0f32, start))]);
        // (costs in millimetres: whole numbers have an order)
        let mut open = BinaryHeap::from([Reverse((0u64, start))]);
        while let Some(Reverse((c, i))) = open.pop() {
            let c = c as f32 / 1000.0;
            if c > best[&i].0 + 0.01 {
                continue;
            }
            if self.goal[i] {
                let mut line = vec![self.mid(i)];
                let mut k = i;
                while k != start {
                    k = best[&k].1;
                    line.push(self.mid(k));
                }
                *line.last_mut().unwrap() = from;
                line.reverse();
                return Some(line);
            }
            let (x, y) = (i as i32 % self.n.x, i as i32 / self.n.x);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
                let q = IVec2::new(x + dx, y + dy);
                if q.cmplt(IVec2::ZERO).any() || q.cmpge(self.n).any() {
                    continue;
                }
                let j = (q.y * self.n.x + q.x) as usize;
                let step = Vec2::new(dx as f32, dy as f32).length() * self.cell * 0.5 * (self.cost[j] + if i == start { self.cost[j] } else { self.cost[i] });
                let to = c + step;
                if to.is_finite() && best.get(&j).is_none_or(|b| to < b.0 - 0.001) {
                    best.insert(j, (to, i));
                    open.push(Reverse(((to * 1000.0) as u64, j)));
                }
            }
        }
        None
    }
}

/// Whether a point lies inside a ring.
fn within(p: Vec2, ring: &[Vec2]) -> bool {
    let next = ring.iter().cycle().skip(1);
    ring.iter().zip(next).filter(|(a, b)| (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x)).count() % 2 == 1
}

fn band(a: Vec2, b: Vec2, w: f32) -> Obb {
    let d = b - a;
    Obb { c: (a + b) * 0.5, half: Vec2::new(d.length() * 0.5 + w * 0.5, w * 0.5), angle: -d.y.atan2(d.x) }
}

/// What the open ground of a walled town bears besides grass.
#[derive(Default)]
pub(super) struct Open {
    /// the footpaths, each from its far end to the street or path it joins
    pub paths: Vec<Vec<Vec2>>,
    /// single thorn bushes and their size, where neither feet nor scythes come
    pub bushes: Vec<(Vec2, f32)>,
}

/// One square of so many metres holds a bush at the most.
const BUSH_LOT_M: f32 = 17.0;

pub(super) fn open_ground(plan: &SettlementPlan, ground: &dyn Fn(f32, f32) -> f32) -> Open {
    let mut out = Open::default();
    for w in plan.walls.iter().filter(|w| w.points.len() > 2 && !w.towers.is_empty()) {
        let ring: Vec<Vec2> = w.points.iter().map(|p| Vec2::from(*p)).collect();
        let (low, high) = ring.iter().fold((Vec2::MAX, Vec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let size = high - low;
        let cell = (size.max_element() / 320.0).max(1.5);
        let n = (size / cell).ceil().as_ivec2().max(IVec2::ONE);
        let count = (n.x * n.y) as usize;
        let mut f = Field { low, cell, n, cost: vec![1.0; count], goal: vec![false; count] };
        for i in 0..count {
            let p = f.mid(i);
            // (feet drift from the straight line: soft spots, a view, the shade)
            f.cost[i] = 0.75 + 0.9 * geom::value_noise(p.x / 14.0, p.y / 14.0, plan.seed ^ 0x7a11);
            let g = |q: Vec2| ground(q.x, q.y);
            let slope = Vec2::new(g(p + Vec2::X * cell) - g(p - Vec2::X * cell), g(p + Vec2::Y * cell) - g(p - Vec2::Y * cell)).length() / (2.0 * cell);
            f.cost[i] *= 1.0 + (slope * 5.0).powi(2);
        }
        // what stands in the way: the wall, plots with their fences, houses, fields under the plough
        let closed = ring.iter().copied().chain(ring.first().copied()).collect::<Vec<_>>();
        let mut shut: Vec<Obb> = closed.windows(2).map(|s| band(s[0], s[1], w.thickness_m + 2.0)).collect();
        shut.extend(plan.buildings.iter().flat_map(|b| [Some(b.obb.grow(1.2)), b.lot.map(|l| l.grow(0.8))]).flatten());
        shut.extend(plan.fields.iter().map(|x| x.obb.grow(1.0)));
        shut.extend(plan.features.iter().map(|x| Obb { c: Vec2::new(x.pos[0], x.pos[2]), half: Vec2::new(x.size[0], x.size[2]) * 0.5 + 0.8, angle: x.yaw_deg.to_radians() }));
        for i in shut.iter().flat_map(|o| f.inside(o)).collect::<Vec<_>>() {
            f.cost[i] = f32::INFINITY;
        }
        // (a street stays open whatever plot reaches over its edge)
        let mut streets: Vec<Obb> = plan.roads.iter().flat_map(|r| r.xz().windows(2).filter(|s| s[0].distance(s[1]) > 0.01).map(|s| band(s[0], s[1], r.width_m)).collect::<Vec<_>>()).collect();
        streets.extend(plan.squares.iter().map(|s| s.obb));
        for i in streets.iter().flat_map(|o| f.inside(o)).collect::<Vec<_>>() {
            f.cost[i] = 1.0;
            f.goal[i] = true;
        }
        let centre = ring.iter().sum::<Vec2>() / ring.len() as f32;
        // the door of a tower is on the town's side; the way to the nearest ones is trodden first
        let mut doors: Vec<Vec2> = w.towers.iter().map(|t| Vec2::from(*t)).map(|t| t + (centre - t).normalize_or(Vec2::Y) * ((w.thickness_m * 1.5).max(2.5) + 0.4)).collect();
        doors.sort_by(|a, b| a.distance_squared(centre).total_cmp(&b.distance_squared(centre)));
        for d in doors {
            let Some(line) = f.way(d) else { continue };
            let long = geom::poly_len(&line);
            if long < SHORTEST_M {
                continue;
            }
            for i in line.iter().filter_map(|p| f.at(*p)).collect::<Vec<_>>() {
                f.goal[i] = true;
            }
            out.paths.push(eased(&line));
        }
        // most of a common is kept clear: bushes stand in loose company, away from every way, wall and fence
        let lots = (size / BUSH_LOT_M).ceil().as_ivec2();
        for (x, y) in (0..lots.y).flat_map(|y| (0..lots.x).map(move |x| (x, y))) {
            let dice = |k: u32| crate::noise::hashf(x, y, plan.seed as u32 ^ (0xb054 + k));
            let p = low + (Vec2::new(x as f32, y as f32) + 0.15 + 0.7 * Vec2::new(dice(1), dice(2))) * BUSH_LOT_M;
            let company = geom::value_noise(p.x / 45.0, p.y / 45.0, plan.seed ^ 0xb05);
            if dice(0) > 0.75 * company || !within(p, &ring) {
                continue;
            }
            let free = (0..16).all(|i| {
                let q = p + Vec2::from_angle(i as f32 * std::f32::consts::TAU / 8.0) * if i < 8 { 1.8 } else { 3.6 };
                f.at(q).is_some_and(|i| f.cost[i].is_finite() && !f.goal[i])
            });
            if free {
                out.bushes.push((p, 0.55 + 0.75 * dice(3)));
            }
        }
    }
    out
}

/// The steps from square to square drawn out into the bends feet make.
fn eased(line: &[Vec2]) -> Vec<Vec2> {
    let mut p = geom::resample(line, 1.5);
    for _ in 0..10 {
        let q = p.clone();
        for i in 1..p.len().saturating_sub(1) {
            p[i] = q[i] * 0.5 + (q[i - 1] + q[i + 1]) * 0.25;
        }
    }
    p
}

pub(super) fn draw_trails(pt: &mut Painter, plan: &SettlementPlan) {
    let Open { paths: lines, bushes } = {
        let ground = pt.e.ground_fn();
        open_ground(plan, &*ground)
    };
    // (green thorn does not grow on the bare sand of a dry country's town)
    let green = !matches!(pt.region.as_str(), "middle_east" | "sub_saharan_africa");
    for (p, size) in bushes.into_iter().filter(|_| green) {
        let y = pt.e.ground(p.x, p.y);
        pt.put_tree("tree:bush", Vec3::new(p.x, y, p.y), size, json!({"kind": "bush"}));
        // (an old one is a thicket: younger stems come up round its foot)
        for k in 0..(size * 3.0) as u32 {
            let q = p + Vec2::from_angle(k as f32 * 2.4 + size * 40.0) * (0.45 + 0.35 * size);
            pt.put_tree("tree:bush", Vec3::new(q.x, pt.e.ground(q.x, q.y), q.y), size * (0.55 + 0.1 * k as f32), json!({"kind": "bush"}));
        }
    }
    for (k, line) in lines.iter().enumerate() {
        let mid = line[line.len() / 2];
        let origin = Vec3::new(mid.x, pt.e.ground(mid.x, mid.y), mid.y);
        let to_local = pt.local_frame(origin);
        let offsets = vec![-HALF_M, -HALF_M * 0.5, 0.0, HALF_M * 0.5, HALF_M];
        let mut dist = vec![0.0];
        for s in line.windows(2) {
            dist.push(dist[dist.len() - 1] + s[0].distance(s[1]));
        }
        let rows = (0..line.len())
            .map(|i| {
                let d = (line[(i + 1).min(line.len() - 1)] - line[i.saturating_sub(1)]).normalize_or(Vec2::Y);
                let side = Vec2::new(-d.y, d.x);
                offsets.iter().map(|o| line[i] + side * *o).map(|q| to_local(Vec3::new(q.x, pt.e.ground(q.x, q.y) + LIFT_M, q.y)).to_array()).collect()
            })
            .collect();
        let spec = kit::RoadSpec { surface: "trail".into(), width: HALF_M * 2.0, rows, offsets, dist, seed: plan.seed ^ k as u64, ..Default::default() };
        let name = format!("arch:t{:x}", super::draw::fxhash(&serde_json::to_string(&spec).unwrap_or_default()));
        let region = pt.region.clone();
        let data = json!({"kind": "footpath", "kit": {"r": spec, "region": region}});
        pt.put_kit("footpath", name, move || kit::road(&spec, &region), origin, [0.0; 3], Vec3::ONE, [1.0; 3], false, data);
    }
}

/// Every tower of a wall is reached on foot, by ways that keep off the plots and run together.
#[test]
fn footpaths_lead_from_the_streets_to_the_towers() {
    use super::settlement::{Site, Wall};
    let mut plan = SettlementPlan::empty();
    let ring: Vec<[f32; 2]> = (0..12).map(|i| (i as f32 / 12.0 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| [s * 90.0, c * 90.0]).collect();
    plan.walls.push(Wall { kind: "stone_wall".into(), towers: ring.clone(), points: ring, thickness_m: 2.0, height_m: 6.0, ..Default::default() });
    let square = Obb { c: Vec2::ZERO, half: Vec2::splat(12.0), angle: 0.0 };
    plan.squares.push(super::settlement::Square { obb: square, ..Default::default() });
    let house = Obb { c: Vec2::new(0.0, 40.0), half: Vec2::new(14.0, 9.0), angle: 0.0 };
    plan.buildings.push(Site { obb: house, lot: Some(house), ..Default::default() });
    let open = open_ground(&plan, &|_, _| 60.0);
    let t = open.paths;
    assert_eq!(t.len(), 12);
    for line in &t {
        assert!(line.iter().all(|p| !house.contains(*p)), "through the house");
        assert!(line[0].length() > 80.0, "begins at a tower");
    }
    // the ways end at the square or on one another
    let ends_ok = t.iter().enumerate().all(|(i, l)| {
        let e = *l.last().unwrap();
        square.distance(e) < 3.0 || t[..i].iter().any(|o| geom::dist_point_poly(e, o).0 < 4.0)
    });
    assert!(ends_ok);
    assert!(t.iter().any(|l| square.distance(*l.last().unwrap()) > 6.0), "some join a path that is there");
    // bushes keep off the house, the square, the wall and the paths
    assert!(open.bushes.len() > 3, "{} bushes", open.bushes.len());
    for (b, _) in &open.bushes {
        assert!(house.distance(*b) > 1.5 && square.distance(*b) > 1.5 && b.length() < 88.0, "a bush in the way at {b}");
        assert!(t.iter().all(|l| geom::dist_point_poly(*b, l).0 > 1.0), "a bush on a path at {b}");
    }
}
