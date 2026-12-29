//! What stands in sheds and on parking decks: aircraft with their gear in hangars, cars in the marked bays. The aircraft
//! are those of the apron (craft.rs), the cars those of the street (vehicle/procedural): `Parked` entities are drawn by
//! the engine in the street cars' own levels of detail.

use super::draw::Painter;
use super::floorplan::{BuildingPlan, Level, Room};
use super::geom::{hash_str, Axis, Rng};
use super::greenery::floor_shade;
use super::halls::{Frame, Kind};
use super::interior::Site;
use super::kit::Kb;
use super::sitekit::{self, SiteItem};
use crate::treegen::Mesh;
use crate::vehicle::procedural::models;
use glam::{Quat, Vec2, Vec3};
use serde_json::json;

/// Most cars on one deck, and the share of the bays that are taken.
const MOST_CARS: usize = 90;
const TAKEN: [f32; 2] = [0.35, 0.75];
/// Most aircraft in one hangar.
const MOST_CRAFT: usize = 8;

pub struct Car {
    pub kind: &'static str,
    /// Linear light.
    pub paint: [f32; 3],
    pub at: Vec2,
    pub nose: Vec2,
}

/// Cars in some of the bays.
pub fn cars(f: &Frame, year: i32, seed: u64) -> Vec<Car> {
    let mut r = Rng::new(seed ^ 0xCA25);
    let mut full = TAKEN[0] + (TAKEN[1] - TAKEN[0]) * r.f();
    full = full.min(MOST_CARS as f32 / f.bays.len().max(1) as f32);
    let mut out = vec![];
    for (i, (b, head)) in f.bays.iter().enumerate() {
        // (always the same number of draws, so that one bay does not depend on another)
        let (taken, turned, aside, short, skew) = (r.f() < full, r.f() < 0.22, r.f() - 0.5, r.f(), r.f() - 0.5);
        if !taken || out.len() >= MOST_CARS {
            continue;
        }
        let (kind, paint) = crate::traffic::spawn::looks_in_garage(seed as u32, i as u32, year);
        let deep = if f.along_x { b[3] - b[1] } else { b[2] - b[0] };
        let len = models::size(kind).z;
        if len > deep + 0.1 {
            continue;
        }
        // the end by the wall stands over the wheel stop
        let across = if f.along_x { Vec2::Y } else { Vec2::X } * *head;
        let along = if f.along_x { Vec2::X } else { Vec2::Y };
        let gap = (0.12 + 0.3 * short).min((deep - len) * 0.6);
        let mid = Vec2::new((b[0] + b[2]) * 0.5, (b[1] + b[3]) * 0.5);
        let at = mid + across * (deep * 0.5 - gap - len * 0.5) + along * (aside * 0.18);
        let nose = Vec2::from_angle(skew * 0.045).rotate(if turned { -across } else { across });
        out.push(Car { kind, paint, at, nose });
    }
    out
}

pub struct Craft {
    pub kind: String,
    pub size: [f32; 3],
    pub at: Vec2,
    pub nose: Vec2,
}

impl Craft {
    /// The floor under it, wings and all.
    pub fn rect(&self) -> [f32; 4] {
        let h = if self.nose.x.abs() > 0.5 { Vec2::new(self.size[2], self.size[0]) } else { Vec2::new(self.size[0], self.size[2]) } * 0.5;
        [self.at.x - h.x, self.at.y - h.y, self.at.x + h.x, self.at.y + h.y]
    }
}

fn apart(a: [f32; 4], b: [f32; 4], gap: f32) -> bool {
    a[0] > b[2] + gap || b[0] > a[2] + gap || a[1] > b[3] + gap || b[1] > a[3] + gap
}

/// Aircraft of the time as they find room between the posts, the benches and the doors, and gear beside the large ones.
/// `clear` is the height under the girders.
pub fn craft(f: &Frame, l: &Level, r: &Room, clear: f32, tech: f32, seed: u64) -> Vec<Craft> {
    if !super::epoch::has(tech, "airfield") {
        return vec![];
    }
    let mut rng = Rng::new(seed ^ 0xA1C);
    // what a wing must not touch (what stands along the walls is no deeper than this)
    let mut kept: Vec<[f32; 4]> = f.solids(r.rect);
    kept.extend(l.items.iter().filter(|i| i.room == r.id && i.kind != "light" && i.mount_height <= 0.0).map(|i| i.rect));
    let doors: Vec<_> = l.doors.iter().filter(|d| d.a == r.id || d.b == r.id).collect();
    kept.extend(doors.iter().map(|d| {
        let (p, g) = (d.pos(), 0.9);
        let h = if d.axis == Axis::X { Vec2::new(d.width * 0.5, g) } else { Vec2::new(g, d.width * 0.5) };
        [p.x - h.x, p.y - h.y, p.x + h.x, p.y + h.y]
    }));
    kept.extend(l.rooms.iter().filter(|o| o.id != r.id && !o.outdoor).map(|o| o.rect));
    kept.extend(l.voids.iter().copied());
    let mid = Vec2::new(r.rect[0] + r.rect[2], r.rect[1] + r.rect[3]) * 0.5;
    // noses to the widest way out
    let gate = doors.iter().filter(|d| d.a == "outside" || d.b == "outside").max_by(|a, b| a.width.total_cmp(&b.width));
    let out = match gate {
        Some(d) if d.axis == Axis::X => Vec2::Y * (d.at - mid.y).signum(),
        Some(d) => Vec2::X * (d.at - mid.x).signum(),
        None if f.along_x => Vec2::X,
        None => Vec2::Y,
    };
    let fits = |c: &Craft, kept: &[[f32; 4]]| {
        let q = c.rect();
        q[0] > r.rect[0] + 0.7 && q[1] > r.rect[1] + 0.7 && q[2] < r.rect[2] - 0.7 && q[3] < r.rect[3] - 0.7 && c.size[1] + 0.6 < clear && kept.iter().all(|k| apart(q, *k, 0.5))
    };
    let mut done: Vec<Craft> = vec![];
    let first = if rng.f() < 0.6 { ["wide", "narrow", "commuter"] } else { ["narrow", "commuter", "commuter"] };
    let mut classes = first.to_vec();
    classes.extend(["commuter", "light", "light", "light", "light", "light"]);
    if tech >= 7.0 && rng.f() < 0.6 {
        classes.insert(4, "helicopter");
    }
    for class in classes {
        if done.len() >= MOST_CRAFT || class == "wide" && done.iter().any(|c| c.size[2] > 20.0) {
            continue;
        }
        let (model, size) = super::airport::aircraft(tech, class);
        let mut best: Option<(f32, Craft)> = None;
        let (nx, nz) = ((r.rect[2] - r.rect[0]) as i32, (r.rect[3] - r.rect[1]) as i32);
        // out first; sideways where that is the only way in
        for (turn, nose) in [out, out.perp(), -out.perp()].into_iter().enumerate() {
            for i in 0..=nx * nz.max(1) {
                let at = Vec2::new(r.rect[0] + (i % nx.max(1)) as f32 + 0.5, r.rect[1] + (i / nx.max(1)) as f32 + 0.5);
                let far = at.distance(mid) + turn as f32 * 100.0;
                if best.as_ref().is_none_or(|b| far < b.0) {
                    let c = Craft { kind: format!("aircraft:{model}"), size, at, nose };
                    if fits(&c, &kept) {
                        best = Some((far, c));
                    }
                }
            }
            if best.is_some() {
                break;
            }
        }
        let Some((_, c)) = best else { continue };
        // a tug before the nose, steps at the front door
        if size[2] > 14.0 && super::epoch::has(tech, "motor_road") {
            let side = Vec2::new(-c.nose.y, c.nose.x);
            let k = size[2] / 39.5;
            let tug = Craft { kind: "tug".into(), size: [2.4, 1.7, 5.2], at: c.at + c.nose * (size[2] * 0.5 + 4.2), nose: -c.nose };
            if fits(&tug, &kept) {
                kept.push(tug.rect());
                done.push(tug);
            }
            if model != "turboprop" {
                done.push(Craft { kind: "air_stairs".into(), size: [2.2, 3.6 * k.min(1.3), 6.0 * k.min(1.3)], at: c.at - side * (2.2 * k + 3.3) + c.nose * size[2] * 0.33, nose: side });
            }
        }
        kept.push(c.rect());
        done.push(c);
    }
    done
}

/// The soft dark on the floor under a model, in a box as large as its item: faint under all of it, deep where it touches
/// the ground.
pub fn shade_under(s: &SiteItem) -> Mesh {
    let mut k = Kb::default();
    let [w, _, l] = s.size;
    if s.kind.starts_with("aircraft") {
        let body = super::craft::fuselage(s).1;
        floor_shade(&mut k, Vec3::ZERO, body * 2.4 + 0.3, l * 0.5, 1.2);
        floor_shade(&mut k, Vec3::ZERO, w * 0.5, l * 0.36, 0.8);
    } else {
        floor_shade(&mut k, Vec3::ZERO, w * 0.5 + 0.35, l * 0.5 + 0.35, 1.1);
    }
    // tyres and skids: what lies lowest, in patches
    let mut feet: Vec<[f32; 4]> = vec![];
    for q in sitekit::build(s).vertices.iter().filter(|v| v.pos[1] < 0.07).map(|v| v.pos) {
        let room = feet.len() < 24;
        match feet.iter_mut().find(|f| q[0] > f[0] - 0.35 && q[0] < f[2] + 0.35 && q[2] > f[1] - 0.35 && q[2] < f[3] + 0.35) {
            Some(f) => *f = [f[0].min(q[0]), f[1].min(q[2]), f[2].max(q[0]), f[3].max(q[2])],
            None if room => feet.push([q[0], q[2], q[0], q[2]]),
            None => {}
        }
    }
    for f in feet {
        let at = Vec3::new((f[0] + f[2]) * 0.5, 0.002, (f[1] + f[3]) * 0.5);
        floor_shade(&mut k, at, (f[2] - f[0]) * 0.5 + 0.38, (f[3] - f[1]) * 0.5 + 0.38, 1.5);
    }
    super::kit::unitize(k.m, Vec3::new(w, 1.0, l), 0.0)
}

/// Draw what stands in the room `r` (storey floor at `y`), under a ceiling at `h`.
pub(super) fn draw(pt: &mut Painter, s: &Site, p: &BuildingPlan, l: &Level, r: &Room, f: &Frame, y: f32, h: f32) {
    let seed = hash_str(&r.id) ^ p.seed;
    let yaw_of = |n: Vec2| (-n.x).atan2(-n.y);
    if f.kind == Kind::Deck {
        for (n, c) in cars(f, p.year, seed).into_iter().enumerate() {
            let size = models::size(c.kind);
            let name = format!("{}{}", models::PARKED, c.kind);
            let kind = c.kind;
            // (without the mirrors, or nobody gets between two of them)
            let solid = [0.0, 0.0, 0.0, size.x * 0.5 - 0.14, size.y * 0.5, size.z * 0.5].map(|v| (v * 1000.0f32).round() / 1000.0);
            let data = json!({"kit": {"car": kind}, "car": (seed % 4096) * 64 + n as u64, "solids": [solid]});
            let color = c.paint.map(|v| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 });
            pt.put_kit("parked_car", name, move || models::unit(kind), s.world(c.at.x, y + size.y * 0.5, c.at.y), s.yaw(yaw_of(c.nose)), size, color, true, data);
        }
        return;
    }
    if r.kind != "hangar" {
        return;
    }
    let tech = if p.technology > 0.0 { p.technology } else { [6.3, 7.9, 9.0][(super::furniture::era_index(&pt.era) as usize).saturating_sub(4).min(2)] };
    let place = super::names::Place::new(&pt.region, p.year, "");
    for (n, c) in craft(f, l, r, f.clear(h), tech, seed).into_iter().enumerate() {
        let variant = (seed as usize + n) % 6;
        let (text, colors) = if c.size[2] > 14.0 && c.kind.starts_with("aircraft") {
            let firm = super::names::company("airline", p.seed % 5, &place);
            (firm.name.clone(), super::sites::livery(&firm))
        } else if c.kind.starts_with("aircraft") {
            let trim = [[0.62, 0.1, 0.08], [0.1, 0.22, 0.46], [0.1, 0.34, 0.22], [0.82, 0.55, 0.08], [0.16, 0.17, 0.19], [0.36, 0.5, 0.62]][variant];
            (String::new(), vec![trim, [0.9, 0.9, 0.88], trim])
        } else {
            (String::new(), vec![])
        };
        let item = SiteItem { kind: c.kind.clone(), size: c.size, colors, text, year: p.year, tech, region: pt.region.clone(), seed: variant as u64 };
        let (name, foot, size) = pt.model(&item);
        let rot = s.yaw(yaw_of(c.nose));
        let boxes: Vec<_> = sitekit::solids(&item).iter().map(|(p, h)| { let p = *p - foot; [p.x, p.y, p.z, h.x, h.y, h.z] }).collect();
        let at = s.world(c.at.x, y, c.at.y) + Quat::from_rotation_y(rot[0].to_radians()) * foot;
        let key = item.clone();
        pt.put_kit("furniture", item.key().replace("arch:o", "arch:under:"), move || shade_under(&key), s.world(c.at.x, y, c.at.y), rot, Vec3::new(c.size[0], 1.0, c.size[2]), [1.0; 3], false, json!({"kit": {"under": &item}}));
        let what = if c.kind.starts_with("aircraft") { "aircraft" } else { "site_object" };
        let solid = !boxes.is_empty();
        pt.put(what, &name, at, rot, size, [1.0; 3], 0.0, solid, json!({"object": c.kind, "foot": Vec3::to_array(&foot), "kit": {"o": item}, "solids": boxes}));
    }
}

#[cfg(test)]
mod tests {
    use super::super::floorplan::{plan_building, Input};
    use super::*;

    fn rooms(building: &str, kind: &str, seed: u64) -> (BuildingPlan, Room, Frame) {
        let rs = super::super::Library::get().resolve(&super::super::Profile { era: "modern".into(), ..Default::default() }).unwrap();
        let p = plan_building(&rs, &Input { building: building.into(), tier: "middle".into(), seed, ..Default::default() }).unwrap();
        let r = p.levels[0].rooms.iter().find(|r| r.kind == kind).unwrap().clone();
        let f = super::super::halls::frame(building, 5, &p.levels[0], &r, p.floor_height_m - 0.25).unwrap();
        (p, r, f)
    }

    #[test]
    fn cars_stand_in_their_bays() {
        let (p, _, f) = rooms("parking_garage", "parking_deck", 4);
        let l = cars(&f, p.year, 77);
        assert!(l.len() >= f.bays.len() / 4 && l.len() <= MOST_CARS, "{} cars in {} bays", l.len(), f.bays.len());
        for c in &l {
            let size = models::size(c.kind);
            let h = if f.along_x { Vec2::new(size.x, size.z) } else { Vec2::new(size.z, size.x) } * 0.5;
            let slack = 0.16;
            assert!(f.bays.iter().any(|(b, _)| c.at.x - h.x > b[0] - slack && c.at.x + h.x < b[2] + slack && c.at.y - h.y > b[1] - slack && c.at.y + h.y < b[3] + slack), "a {} out of its bay", c.kind);
        }
        assert!(cars(&f, 1950, 77).iter().all(|c| matches!(c.kind, "classic" | "vintage" | "delivery")), "a car from the future");
    }

    #[test]
    fn aircraft_fit_their_hangar() {
        let mut met = 0;
        for seed in 4..7 {
            let (p, r, f) = rooms("hangar", "hangar", seed);
            let l = &p.levels[0];
            let clear = f.clear(p.floor_height_m - 0.25);
            let list = craft(&f, l, &r, clear, 7.9, seed);
            met += list.iter().filter(|c| c.kind.starts_with("aircraft")).count();
            for (i, c) in list.iter().enumerate() {
                let q = c.rect();
                assert!(c.size[1] < clear, "{} as high as the girders", c.kind);
                assert!(q[0] > r.rect[0] && q[1] > r.rect[1] && q[2] < r.rect[2] && q[3] < r.rect[3], "{} in the wall", c.kind);
                assert!(f.solids(r.rect).iter().chain(l.items.iter().filter(|i| i.room == r.id && i.kind != "light").map(|i| &i.rect)).all(|k| apart(q, *k, 0.0)), "{} stands in something", c.kind);
                // (steps stand under the wing's reach, by the door)
                assert!(list[..i].iter().all(|o| c.kind == "air_stairs" || o.kind == "air_stairs" || apart(q, o.rect(), 0.0)), "two in one place");
            }
        }
        for (kind, size) in [("light", [11.0, 2.7, 8.3]), ("helicopter", [11.0, 3.6, 13.0])] {
            let n = shade_under(&SiteItem { kind: format!("aircraft:{kind}"), size, tech: 7.9, year: 2020, ..Default::default() }).triangles();
            assert!(n >= 8, "{kind} touches the floor nowhere");
        }
        assert!(met >= 3, "{met} aircraft in three hangars");
        let (p, r, f) = rooms("hangar", "hangar", 4);
        assert!(craft(&f, &p.levels[0], &r, 9.0, 5.0, 4).is_empty(), "aircraft before there were any");
    }
}
