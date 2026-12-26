//! Everything on wheels that stands in a yard, at a quay or on an apron: carts and wagons, lorries of every period with
//! their trailers, tugs, fork-lift trucks and the rest of the works' vehicles, railway wagons and engines, the cars of police and fire.
//!
//! They are modelled with the tools of the built-in cars (src/vehicle/procedural) in the cars' frame, then turned into
//! the frame of `sitekit`: feet on the ground at the origin, the front along -z. Each is one mesh, so there are no
//! levels of detail: `thin` takes out what flat metal does not need, and clusters too small to see are dropped by the renderer (src/meshlets.rs).

mod cabs;
mod carts;
mod cabin;
pub mod coaches;
mod engines;
mod lorries;
mod plant;
mod rail;
mod service;
mod shop;

use super::kit::{self, Kb};
use super::sitekit::{sign, SiteItem, WHITE, YELLOW};
use crate::vehicle::procedural::piece::Piece;
use glam::{DVec3, Mat3, Vec3};
use shop::Shop;
use std::collections::HashMap;

/// Fewer triangles where they show nothing: flat stretches of the panels' grids and the like, `error` metres off at most, bent light kept.
fn thin(p: &Piece, error: f64) -> Piece {
    // corners that are the same are made one, so that surfaces hang together
    let key = |i: usize| {
        let (a, n, m, uv) = (p.pos[i] * 1e5, p.nor[i].normalize_or(DVec3::Z) * 200.0, p.mat[i], p.uv[i]);
        ([a.x, a.y, a.z, n.x, n.y, n.z, uv[0] as f64 * 1e4, uv[1] as f64 * 1e4].map(|v| v.round() as i64), m.col.map(f32::to_bits), m.id, m.layer)
    };
    let mut seen = HashMap::new();
    let mut o = Piece::default();
    let map: Vec<u32> = (0..p.pos.len()).map(|i| *seen.entry(key(i)).or_insert_with(|| o.vert_uv(p.pos[i], p.nor[i], p.mat[i], p.uv[i]))).collect();
    o.idx = p.idx.chunks(3).map(|t| [map[t[0] as usize], map[t[1] as usize], map[t[2] as usize]]).filter(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]).flatten().collect();
    let pos: Vec<f32> = o.pos.iter().flat_map(|q| q.as_vec3().to_array()).collect();
    let att: Vec<f32> = (0..o.pos.len()).flat_map(|i| { let n = o.nor[i].normalize_or(DVec3::Z).as_vec3(); [n.x, n.y, n.z, o.uv[i][0], o.uv[i][1]] }).collect();
    let (lo, hi) = o.pos.iter().fold((DVec3::MAX, DVec3::MIN), |a, q| (a.0.min(*q), a.1.max(*q)));
    let size = (hi - lo).max_element().max(0.1) as f32;
    let (n, t) = (NORMAL / size, TEXTURE / size);
    if let Ok(ad) = meshopt::VertexDataAdapter::new(bytemuck::cast_slice(&pos), 12, 0) {
        let idx = meshopt::simplify_with_attributes_and_locks(&o.idx, &ad, &att, &[n, n, n, t, t], 20, &vec![false; o.pos.len()], 0, error as f32, meshopt::SimplifyOptions::ErrorAbsolute, None);
        // (a sliver may have turned over)
        o.idx = idx.chunks(3).flat_map(|t| {
            let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
            let over = (o.pos[b] - o.pos[a]).cross(o.pos[c] - o.pos[a]).dot(o.nor[a] + o.nor[b] + o.nor[c]) < 0.0;
            if over { [t[0], t[2], t[1]] } else { [t[0], t[1], t[2]] }
        }).collect();
    }
    let mut used = vec![u32::MAX; o.pos.len()];
    let mut q = Piece::default();
    q.idx = o.idx.iter().map(|&i| {
        let i = i as usize;
        if used[i] == u32::MAX {
            used[i] = q.vert_uv(o.pos[i], o.nor[i], o.mat[i], o.uv[i]);
        }
        used[i]
    }).collect();
    q
}
/// What a normal turned by a radian weighs, in metres: light on gloss paint shows a bent normal long before the shape does.
const NORMAL: f32 = 1.5;
/// The same for a texture out of place by its whole width.
const TEXTURE: f32 = 0.02;

/// Into the kit's frame and its mesh; paint becomes `paint` (sRGB).
fn deliver(k: &mut Kb, s: &Shop, paint: [f32; 3]) {
    place(k, s, paint, Mat3::IDENTITY);
}
/// The same, turned.
fn place(k: &mut Kb, s: &Shop, paint: [f32; 3], r: Mat3) {
    let c = kit::srgb(paint);
    let base = k.m.vertices.len() as u32;
    let p = &thin(&s.p, 0.002);
    let turn = |v: DVec3| r * Vec3::new(-v.x as f32, v.z as f32, v.y as f32);
    for i in 0..p.pos.len() {
        let m = p.mat[i];
        let col = if m.col[3] > 0.5 { c * m.col[0] } else { Vec3::new(m.col[0], m.col[1], m.col[2]) };
        k.m.vert_ex(turn(p.pos[i]), turn(p.nor[i]), col, 0.0, p.uv[i], m.id, 1.0, 0, m.layer);
    }
    k.m.indices.extend(p.idx.iter().map(|i| i + base));
}

/// Shipping line colours.
const BOXES: [[f32; 3]; 7] = [[0.50, 0.15, 0.09], [0.09, 0.21, 0.40], [0.15, 0.34, 0.24], [0.70, 0.70, 0.67], [0.70, 0.33, 0.07], [0.33, 0.37, 0.41], [0.07, 0.35, 0.47]];

/// A carriage: `coach:wood`, `coach:steel` or `coach:unit`, with `:cab` where a driver sits at its front. Its colours are the
/// company's.
pub fn coach(k: &mut Kb, s: &SiteItem) {
    use coaches::Build;
    let [w, h, l] = s.size.map(|v| v as f64);
    let mut shop = Shop::new(s.seed.wrapping_add(43));
    let b = if s.kind.contains("wood") { Build::Wood } else if s.kind.contains("steel") { Build::Steel } else { Build::Unit };
    let (c, second) = match b {
        Build::Wood => ([0.30, 0.035, 0.03], [0.80, 0.72, 0.55]),
        Build::Steel => ([0.05, 0.20, 0.13], [0.80, 0.77, 0.66]),
        Build::Unit => ([0.86, 0.87, 0.88], [0.08, 0.22, 0.50]),
    };
    let c = s.col(0, c);
    // `coach:unit:leaf:<side><way>`, with `:cab` at its end for a carriage that has one
    if let Some(q) = s.kind.split(":leaf:").nth(1) {
        let sign = |i: usize| if q.as_bytes().get(i) == Some(&b'-') { -1.0 } else { 1.0 };
        coaches::leaves(&mut shop, l, w, s.kind.ends_with(":cab"), sign(0), sign(1), s.col(1, second));
        return deliver(k, &shop, c);
    }
    coaches::coach(&mut shop, b, w, h, l, s.kind.ends_with(":cab"), c, s.col(1, second), 21 + (s.seed as usize * 13) % 70);
    deliver(k, &shop, c);
}

/// Lorries, tank lorries and, before there were any, wagons and carts.
pub(super) fn lorry(k: &mut Kb, s: &SiteItem) {
    let [w, h, l] = s.size.map(|v| v as f64);
    let mut shop = Shop::new(s.seed.wrapping_add(11));
    let own = s.col(0, [0.62, 0.62, 0.61]);
    if s.tech < 6.0 {
        if s.tech < 2.4 {
            carts::cart(&mut shop, w, l, s.tech < 1.6);
        } else {
            carts::wagon(&mut shop, w, h, l, s.seed % 3);
        }
        return deliver(k, &shop, own);
    }
    let second = s.col(1, WHITE);
    let q = lorries::Order {
        w, h, l,
        tech: s.tech,
        tank: s.kind != "lorry",
        aircraft_fuel: s.kind == "fuel_truck",
        load: s.seed,
        second,
        left_traffic: kit::drives_left(&s.region),
        box_col: BOXES[(s.seed.wrapping_mul(5) % 7) as usize],
    };
    let board = lorries::lorry(&mut shop, &q);
    deliver(k, &shop, own);
    if let Some(b) = board {
        // the firm's colour on the body's; if they are as good as one, dark or white, whatever shows
        let lum = |c: [f32; 3]| c[0] * 0.3 + c[1] * 0.6 + c[2] * 0.1;
        let ink = if (lum(own) - lum(second)).abs() > 0.18 { own } else if lum(second) > 0.45 { [0.09, 0.10, 0.13] } else { WHITE };
        for x in [-1.0f32, 1.0] {
            let from = (k.m.vertices.len(), k.m.indices.len());
            sign(k, s, "freight", Vec3::new(x * b.at.x as f32, (b.at.z - b.h * 0.5) as f32, b.at.y as f32), Vec3::new(0.0, 0.0, -x), Vec3::Y, b.h as f32, b.wide as f32, &super::sitekit::paint(ink));
            if b.round.is_some() {
                wrap(k, from, x, &b);
            }
        }
    }
}

/// Lay letters written flat on a barrel's side: cut into bands low enough to follow it, then pressed on.
fn wrap(k: &mut Kb, from: (usize, usize), x: f32, b: &lorries::Board) {
    let mut todo: Vec<[u32; 3]> = k.m.indices[from.1..].chunks(3).map(|t| [t[0], t[1], t[2]]).collect();
    k.m.indices.truncate(from.1);
    let mut mids: HashMap<(u32, u32), u32> = HashMap::new();
    while let Some(t) = todo.pop() {
        let z = t.map(|i| k.m.vertices[i as usize].pos[1]);
        let tall = |i: usize| (z[i] - z[(i + 1) % 3]).abs();
        let i = (0..3).max_by(|a, b| tall(*a).total_cmp(&tall(*b))).unwrap_or(0);
        if tall(i) < 0.09 {
            k.m.indices.extend(t);
            continue;
        }
        let (p, q, r) = (t[i], t[(i + 1) % 3], t[(i + 2) % 3]);
        let m = *mids.entry((p.min(q), p.max(q))).or_insert_with(|| {
            let mut v = k.m.vertices[p as usize];
            let w = k.m.vertices[q as usize].pos;
            v.pos = [0, 1, 2].map(|j| (v.pos[j] + w[j]) * 0.5);
            k.m.vertices.push(v);
            k.m.vertices.len() as u32 - 1
        });
        todo.extend([[p, m, r], [m, q, r]]);
    }
    for v in &mut k.m.vertices[from.0..] {
        v.pos[0] -= x * b.back(v.pos[1] as f64 - b.at.z) as f32;
    }
}

/// The other vehicles by their kind; false if there is no such thing here.
pub(super) fn works(k: &mut Kb, s: &SiteItem) -> bool {
    let [w, h, l] = s.size.map(|v| v as f64);
    let mut shop = Shop::new(s.seed.wrapping_add(5));
    let c = s.col(0, YELLOW);
    match s.kind.as_str() {
        "tug" => plant::tug(&mut shop, w, h, l, c),
        "forklift" => plant::forklift(&mut shop, w, h, l, c),
        "yard_tractor" => plant::yard_tractor(&mut shop, w, h, l, c),
        "baggage_train" => plant::baggage_train(&mut shop, w, h, l, c),
        "belt_loader" => plant::belt_loader(&mut shop, w, h, l, c),
        "air_stairs" => plant::air_stairs(&mut shop, w, h, l, s.col(0, WHITE)),
        _ => return false,
    }
    deliver(k, &shop, c);
    true
}

/// A tyre and its wheel on an axle along x, in the kit's frame.
pub fn wheel(k: &mut Kb, c: Vec3, r: f32, w: f32) {
    let mut shop = Shop::new(1);
    plant::plain_wheel(&mut shop, DVec3::new(-c.x as f64, c.z as f64, c.y as f64), r as f64, w as f64);
    deliver(k, &shop, WHITE);
}

/// A railway goods wagon; what it carries follows its seed.
pub(super) fn wagon(k: &mut Kb, s: &SiteItem) {
    let [w, _, l] = s.size.map(|v| v as f64);
    let mut shop = Shop::new(s.seed.wrapping_add(23));
    let load = match s.seed % 4 {
        0 if s.has("container") && l > 7.6 => rail::Load::Boxes,
        1 if s.has("oil") => rail::Load::Oil,
        2 => rail::Load::Coal,
        _ => rail::Load::Goods,
    };
    let c = s.col(0, [0.42, 0.18, 0.12]);
    rail::wagon(&mut shop, w, l, load, s.has("motorway"), c, BOXES[(s.seed / 4 % 7) as usize]);
    deliver(k, &shop, c);
}

/// How big the railway's engines are: width, height, length over the buffers.
pub(super) fn engine_size(diesel: bool) -> [f32; 3] {
    if diesel { [2.9, 4.3, 13.6] } else { [2.9, 4.0, 9.4] }
}

/// A railway engine: steam, and diesel from the time of the motorway on. Its liveries follow its seed.
pub(super) fn engine(k: &mut Kb, s: &SiteItem) {
    let [w, h, l] = s.size.map(|v| v as f64);
    let mut shop = Shop::new(s.seed.wrapping_add(31));
    let i = (s.seed % 4) as usize;
    let number = 11 + (s.seed as usize * 37) % 88;
    let c = if s.has("motorway") {
        let (c, band) = [([0.62, 0.09, 0.07], WHITE), ([0.10, 0.22, 0.40], [0.85, 0.70, 0.20]), ([0.88, 0.45, 0.05], [0.25, 0.26, 0.28]), ([0.10, 0.32, 0.22], WHITE)][i];
        engines::diesel(&mut shop, w, h, l, s.col(0, c), s.col(1, band), number);
        c
    } else {
        let c = s.col(0, [[0.05, 0.18, 0.09], [0.045, 0.045, 0.05], [0.28, 0.04, 0.035], [0.04, 0.10, 0.24]][i]);
        engines::steam(&mut shop, w, h, l, c, number);
        c
    };
    deliver(k, &shop, c);
}

/// Vehicles in the bays of police, fire and hospitals, in the frame of the furniture (the front along +z), `size` w, d, h; false if
/// `kind` is none of them.
pub fn service(k: &mut Kb, kind: &str, size: Vec3) -> bool {
    let [w, l, h] = size.to_array().map(|v| v as f64);
    let mut s = Shop::new(3);
    let white = [0.86, 0.86, 0.85];
    let paint = match kind {
        "patrol_car" => { service::patrol(&mut s); white }
        "ambulance" => { service::ambulance(&mut s); white }
        "fire_engine" => { service::fire_engine(&mut s, w, h, l); [0.60, 0.035, 0.025] }
        "horse_wagon" => { service::horse_drawn(&mut s, w, h, l, false); white }
        "steam_engine_fire" => { service::horse_drawn(&mut s, w, h, l, true); white }
        "baggage_cart" => { plant::dolly(&mut s, 0.0, l * 0.5, w * 0.5, h - 0.08); white }
        _ => return false,
    };
    if matches!(kind, "patrol_car" | "ambulance") {
        // (cars come in their own size: as long as the bay's)
        let (lo, hi) = s.p.pos.iter().fold((DVec3::MAX, DVec3::MIN), |a, q| (a.0.min(*q), a.1.max(*q)));
        let g = l / (hi.y - lo.y);
        s.p.pos.iter_mut().for_each(|q| *q *= g);
    }
    let yaw = if kind == "baggage_cart" { std::f32::consts::FRAC_PI_2 } else { std::f32::consts::PI };
    place(k, &s, paint, Mat3::from_rotation_y(yaw));
    true
}

#[cfg(test)]
mod tests {
    use super::super::sitekit::{build, SiteItem};

    fn item(kind: &str, size: [f32; 3], tech: f32, seed: u64) -> SiteItem {
        SiteItem { kind: kind.into(), size, colors: vec![[0.5, 0.1, 0.1], [0.85, 0.85, 0.8]], text: "HARLAND".into(), year: 1960, tech, region: "western_europe".into(), seed }
    }

    /// Every vehicle of every period: finite, feet on the ground, not too heavy to draw.
    #[test]
    fn vehicles_are_sound() {
        let mut all = vec![];
        for seed in 0..3 {
            for tech in [1.2, 2.1, 5.2] {
                all.push((item("lorry", [2.0, 2.0, 5.5], tech, seed), 9_000));
            }
            for tech in [6.1, 6.6] {
                all.push((item("lorry", [2.2, 2.6, 6.5], tech, seed), 25_000));
            }
            for tech in [7.0, 7.5, 8.6] {
                all.push((item("lorry", [2.55, 4.0, 16.5], tech, seed), 31_000));
                all.push((item("lorry", [2.55, 3.4, 12.0], tech, seed), 31_000));
                all.push((item("tank_lorry", [2.55, 3.5, 12.0], tech, seed), 31_000));
                all.push((item("fuel_truck", [2.5, 3.3, 9.0], tech, seed), 25_000));
            }
        }
        for seed in 0..4 {
            all.push((item("wagon", [2.9, 4.0, 8.0], 5.6, seed), 15_000));
            all.push((item("wagon", [2.9, 4.0, 13.5], 8.0, seed), 15_000));
            all.push((item("engine", super::engine_size(false), 5.6, seed), 25_000));
            all.push((item("engine", super::engine_size(true), 8.0, seed), 25_000));
        }
        for (kind, size) in [("tug", [2.4, 1.7, 5.2]), ("forklift", [1.2, 2.15, 2.5]), ("yard_tractor", [2.5, 3.0, 5.4]), ("baggage_train", [1.6, 1.7, 11.0]), ("belt_loader", [2.0, 2.6, 7.6]), ("air_stairs", [2.2, 3.6, 6.0])] {
            all.push((item(kind, size, 8.0, 0), 17_000));
        }
        for (s, most) in all {
            let m = build(&s);
            let what = format!("{} at {} seed {}", s.kind, s.tech, s.seed);
            let n = m.indices.len() / 3;
            assert!(n > 500 && n < most, "{what}: {n} triangles");
            assert!(m.vertices.iter().all(|v| v.pos.iter().all(|x| x.is_finite())), "{what}");
            let (lo, _) = m.bounds();
            assert!(lo.y > -0.05 && lo.y < 0.03, "{what} stands at {}", lo.y);
        }
    }
}
