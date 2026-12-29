//! Rooms furnished with models of the prop library: a finished model instead of a planned piece's plain shape where it
//! fits, small things on top of cupboards, and things along the walls where there is room to spare.
//!
//! `rules/architect/props_indoor.json` lists the models and the rules. As with the towns, a plan never depends on them:
//! without the models every room is drawn as it always was. A piece keeps its planned place, its back on the same wall
//! and its solid box within the planned footprint.

use super::super::floorplan::{BuildingPlan, Item, Level, Room};
use super::super::furniture::FurnSpec;
use super::super::geom::{Axis, Rng, hash_str};
use super::super::interior::{Recipe, Site};
use super::super::kit::{self, INDOORS};
use super::{MESH, Pack, Painter, Prop, mix, year_of};
use crate::treegen::Mesh;
use glam::{Vec2, Vec3};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub(super) const RULES: &str = include_str!("../../../rules/architect/props_indoor.json");

/// Ends the names of meshes made for indoors.
pub const INSIDE: &str = "~in";

/// How much a model may be made bigger or smaller to fit.
const SCALE: [f32; 2] = [0.9, 1.1];
/// Triangles of a model that stands indoors at most, unless its entry says otherwise.
const TRIS: usize = 5000;

/// Models that may stand for planned items.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
struct Swap {
    items: Vec<String>,
    /// (one named twice comes twice as often)
    r#use: Vec<String>,
    chance: f32,
    rooms: Vec<String>,
    not: Vec<String>,
    tiers: Vec<String>,
    /// the smallest and greatest size against the planned one: the greatest is for the height alone
    least: f32,
    tall: f32,
    /// stands in the middle of the planned place, not at its back
    middle: bool,
    /// chosen anew for each piece, not once for the room
    mixed: bool,
}

impl Default for Swap {
    fn default() -> Self {
        Swap { items: vec![], r#use: vec![], chance: 1.0, rooms: vec![], not: vec![], tiers: vec![], least: 0.85, tall: 1.15, middle: false, mixed: false }
    }
}

/// Small things on top of furniture.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Top {
    on: Vec<String>,
    r#use: Vec<String>,
    chance: f32,
    tiers: Vec<String>,
    rooms: Vec<String>,
}

/// Things along the walls.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Extra {
    r#use: Vec<String>,
    /// "window": under one; else anywhere along a wall
    at: String,
    rooms: Vec<String>,
    buildings: Vec<String>,
    regions: Vec<String>,
    tiers: Vec<String>,
    chance: f32,
    count: Option<u32>,
}

#[derive(Default)]
pub(super) struct Rules {
    swaps: Vec<Swap>,
    tops: Vec<Top>,
    extras: Vec<Extra>,
}

fn has(l: &[String], s: &str) -> bool {
    l.iter().any(|x| x == s)
}

fn any_or(l: &[String], s: &str) -> bool {
    l.is_empty() || has(l, s)
}

impl Rules {
    pub(super) fn read(v: &Value) -> Rules {
        fn list<T: serde::de::DeserializeOwned>(v: &Value) -> Vec<T> {
            v.as_array().into_iter().flatten().filter_map(|r| serde_json::from_value(r.clone()).map_err(|e| log::warn!("props_indoor.json: {e}")).ok()).collect()
        }
        Rules { swaps: list(&v["swaps"]), tops: list(&v["tops"]), extras: list(&v["extras"]) }
    }
}

impl Prop {
    /// The part of it that stands on the floor or the wall, without what sticks out.
    fn bulk(&self) -> Vec3 {
        self.body.map_or(self.size, Vec3::from)
    }
}

/// The scale at which this model fits a planned size (None: it does not). A mounted thing may stick out as it likes.
fn fit(p: &Prop, w: &Swap, size: Vec3, mounted: bool) -> Option<f32> {
    let b = p.bulk();
    let (mut lo, mut hi) = (SCALE[0], SCALE[1]);
    let mut axis = |have: f32, want: f32, most: f32| {
        lo = lo.max(want * w.least / have);
        hi = hi.min(want * most / have);
    };
    axis(b.x, size.x, 1.15);
    axis(p.size.y, size.y, w.tall.max(1.15));
    if !mounted {
        axis(b.z, size.z, 1.15);
    }
    (lo <= hi).then(|| 1.0f32.clamp(lo, hi))
}

/// A model in its unit box with its front to +z, as furniture has it, and out of the weather.
pub(super) fn mesh(p: &Prop, far: bool) -> Option<Mesh> {
    static MADE: Mutex<Option<HashMap<(String, bool), Arc<Mesh>>>> = Mutex::new(None);
    let key = (p.id.clone(), far);
    let known = |k: &(String, bool)| MADE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(k).cloned());
    if let Some(m) = known(&key) {
        return Some((*m).clone());
    }
    let m = turned(kit::unitize(crate::propmesh::load(&p.file, p.tris.unwrap_or(TRIS), far)?, p.size, p.size.y * 0.5));
    MADE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(key, Arc::new(m.clone()));
    Some(m)
}

fn turned(mut m: Mesh) -> Mesh {
    for v in &mut m.vertices {
        (v.pos[0], v.pos[2]) = (-v.pos[0], -v.pos[2]);
        let minus = |b: u32| ((v.normal >> b) as u8 as i8).saturating_neg() as u8 as u32;
        v.normal = v.normal & 0xff00_ff00 | minus(0) | minus(16) << 16;
        v.flags |= INDOORS;
    }
    m
}

/// Where a planned piece stands: the middle of its box, the way it faces, its size, its foot above the floor.
pub(in super::super) struct Spot {
    pub q: Vec2,
    pub facing: Vec2,
    pub yaw: f32,
    pub size: Vec3,
    pub foot: f32,
}

/// A room being furnished.
pub(in super::super) struct Dresser<'a> {
    pack: &'a Pack,
    p: &'a BuildingPlan,
    l: &'a Level,
    r: &'a Room,
    ceiling: f32,
    year: i32,
    region: String,
    seed: u64,
}

impl<'a> Dresser<'a> {
    pub(in super::super) fn new(pt: &Painter, p: &'a BuildingPlan, l: &'a Level, r: &'a Room, ceiling: f32) -> Self {
        Self::with(Pack::get(), year_of(p.year, &pt.era), &pt.region, p, l, r, ceiling)
    }

    fn with(pack: &'a Pack, year: i32, region: &str, p: &'a BuildingPlan, l: &'a Level, r: &'a Room, ceiling: f32) -> Self {
        Dresser { pack, p, l, r, ceiling, year, region: region.into(), seed: mix(hash_str(&r.id) ^ p.seed) }
    }

    fn tier(&self) -> &str {
        if self.p.tier.is_empty() { "middle" } else { &self.p.tier }
    }

    /// Those of these models that belong to this time and place.
    fn of(&self, ids: &[String]) -> Vec<&'a Prop> {
        ids.iter().filter_map(|id| self.pack.find(id)).filter(|p| (p.years[0]..=p.years[1]).contains(&self.year) && any_or(&p.regions, &self.region)).collect()
    }

    /// The model for this piece, its scale and whether it stands in the middle. `n`: which piece of the room it is.
    fn choose(&self, it: &Item, at: &Spot, n: usize) -> Option<(&'a Prop, f32, bool)> {
        let mounted = it.mount_height > 0.0;
        for (k, w) in self.pack.indoors.swaps.iter().enumerate().filter(|(_, w)| has(&w.items, &it.item)) {
            if !any_or(&w.rooms, &self.r.kind) || has(&w.not, &self.r.kind) || !any_or(&w.tiers, self.tier()) {
                continue;
            }
            let fits: Vec<_> = self.of(&w.r#use).into_iter().filter_map(|p| Some((p, fit(p, w, at.size, mounted)?))).filter(|(p, s)| self.clear_wall(p.size.y * s, at) && (mounted || p.size.y * s < self.ceiling - 0.05)).collect();
            let mut d = Rng::new(self.seed ^ mix(k as u64 + 1 + if w.mixed { 64 * (n as u64 + 1) } else { 0 }));
            if fits.is_empty() || !d.chance(w.chance) {
                continue;
            }
            let (p, s) = fits[(d.next_u64() % fits.len() as u64) as usize];
            return Some((p, s, w.middle));
        }
        None
    }

    /// Whether a piece this high here hides no window, and nothing on the wall, that the planned one would not.
    fn clear_wall(&self, high: f32, at: &Spot) -> bool {
        high <= at.size.y * 1.15 || {
            let back = at.q - at.facing * at.size.z * 0.5;
            let o = around(at.q, at.facing, at.size.x, at.size.z, 0.05);
            let hung = |i: &Item| i.mount_height > at.size.y && i.mount_height - i.height * 0.5 < high && i.kind != "light";
            !self.windows(back, at.facing, at.size.x * 0.5).any(|sill| sill < high) && !self.l.items.iter().any(|i| i.room == self.r.id && hung(i) && overlap(o, i.rect))
        }
    }

    /// The sills of the windows behind a stretch of wall `half` to both sides of `c`; `n` is the way into the room.
    fn windows(&self, c: Vec2, n: Vec2, half: f32) -> impl Iterator<Item = f32> + '_ {
        let across = n.x.abs() > 0.5;
        self.l.windows.iter().filter(move |w| w.room == self.r.id && (w.axis == Axis::Z) == across).filter_map(move |w| {
            let (at, along) = if across { (c.x, c.y) } else { (c.y, c.x) };
            ((w.at - at).abs() < 0.6 && (w.centre - along).abs() < w.width * 0.5 + half).then_some(w.sill)
        })
    }

    /// Draw a library model in place of a planned piece. False: there is none that fits, or this one stays plain.
    pub(in super::super) fn stand_in(&self, pt: &mut Painter, s: &Site, it: &Item, at: &Spot, n: usize, plain: &FurnSpec) -> bool {
        // (a sign or a board with words of its own keeps them)
        let Some((p, k, middle)) = Some(it).filter(|i| i.text.is_empty()).and_then(|it| self.choose(it, at, n)) else { return false };
        let size = p.size * k;
        let mounted = it.mount_height > 0.0;
        let q = if middle { at.q } else { at.q + at.facing * (size.z - at.size.z) * 0.5 };
        // (what is much higher than planned hangs from the same foot, not over it and under it)
        let foot = if mounted && size.y < at.size.y * 1.3 { it.mount_height - size.y * 0.5 } else { at.foot };
        let mut data = json!({"item": it.item, "kit": {"p": p.id, "in": true, "i": Recipe::Furn(plain.clone())}});
        if !mounted {
            data["solids"] = json!([solid(p, k, at.size, middle)]);
        }
        put(pt, s, p, size, s.world(q.x, self.l.y + foot + size.y * 0.5, q.y), at.yaw, !mounted, data);
        if !mounted {
            self.on_top(pt, s, &p.id, &Spot { q: at.q, size: Vec3::from([at.size.x, p.bulk().y * k, at.size.z]), ..*at }, n);
        }
        true
    }

    /// Perhaps put something small on top of a piece.
    pub(in super::super) fn on_top(&self, pt: &mut Painter, s: &Site, under: &str, at: &Spot, n: usize) {
        if let Some((p, q, turn)) = self.top(under, at, n) {
            let y = at.foot + at.size.y + p.size.y * 0.5;
            put(pt, s, p, p.size, s.world(q.x, self.l.y + y, q.y), at.yaw + turn, false, json!({"item": p.id, "kit": {"p": p.id, "in": true}}));
        }
    }

    /// Will `on_top` put something there?
    pub(in super::super) fn carries(&self, under: &str, at: &Spot, n: usize) -> bool {
        self.top(under, at, n).is_some()
    }

    /// What `on_top` puts there: the model, its place, and how far it is turned.
    fn top(&self, under: &str, at: &Spot, n: usize) -> Option<(&'a Prop, Vec2, f32)> {
        for (k, t) in self.pack.indoors.tops.iter().enumerate().filter(|(_, t)| has(&t.on, under) && any_or(&t.rooms, &self.r.kind) && any_or(&t.tiers, self.tier())) {
            let mut d = Rng::new(self.seed ^ mix(5000 + k as u64 + 64 * n as u64));
            let l: Vec<_> = self.of(&t.r#use).into_iter().filter(|p| p.size.x < at.size.x && p.size.z < at.size.z + 0.02 && at.size.y + p.size.y < self.ceiling - 0.03).collect();
            if l.is_empty() || !d.chance(t.chance) {
                continue;
            }
            let p = l[(d.next_u64() % l.len() as u64) as usize];
            let side = Vec2::new(at.facing.y, -at.facing.x);
            return Some((p, at.q + side * (d.f() - 0.5) * (at.size.x - p.size.x) * 0.8, (d.f() - 0.5) * 0.3));
        }
        None
    }

    /// Put what the rules say along the walls, where nothing planned is in the way. Returns the floor it takes.
    pub(in super::super) fn along_walls(&self, pt: &mut Painter, s: &Site) -> Vec<[f32; 4]> {
        let extras = self.extras();
        for &(p, q, n) in &extras {
            let y = self.l.y + p.size.y * 0.5;
            // (what hangs on the wall is not in the way)
            let solid = p.base.is_none() || p.size.z > 0.35;
            put(pt, s, p, p.size, s.world(q.x, y, q.y), n.x.atan2(n.y), solid, json!({"item": p.id, "kit": {"p": p.id, "in": true}}));
        }
        extras.iter().map(|(p, q, n)| { let h = (n.abs() * p.size.z + n.perp().abs() * p.size.x) * 0.5; [q.x - h.x, q.y - h.y, q.x + h.x, q.y + h.y] }).collect()
    }

    fn extras(&self) -> Vec<(&'a Prop, Vec2, Vec2)> {
        let mut out = vec![];
        let r = self.r.rect;
        if self.r.outdoor || self.pack.indoors.extras.is_empty() {
            return out;
        }
        let mut taken = self.taken();
        for (k, x) in self.pack.indoors.extras.iter().enumerate() {
            if !has(&x.rooms, &self.r.kind) || !any_or(&x.buildings, &self.p.building) || !any_or(&x.regions, &self.region) || !any_or(&x.tiers, self.tier()) {
                continue;
            }
            let l: Vec<_> = self.of(&x.r#use).into_iter().filter(|p| p.size.y < self.ceiling - 0.05).collect();
            let mut d = Rng::new(self.seed ^ mix(9000 + k as u64));
            for _ in 0..x.count.unwrap_or(1) {
                if l.is_empty() || !d.chance(x.chance) {
                    continue;
                }
                let p = l[(d.next_u64() % l.len() as u64) as usize];
                // stretches of wall to try: the middle of one, and the way into the room
                let mut at: Vec<(Vec2, Vec2)> = vec![];
                if x.at == "window" {
                    for w in self.l.windows.iter().filter(|w| w.room == self.r.id && w.sill > p.size.y + 0.02) {
                        at.push(if w.axis == Axis::X {
                            let near = (w.at - r[1]).abs() < (w.at - r[3]).abs();
                            (Vec2::new(w.centre, if near { r[1] } else { r[3] }), Vec2::new(0.0, if near { 1.0 } else { -1.0 }))
                        } else {
                            let near = (w.at - r[0]).abs() < (w.at - r[2]).abs();
                            (Vec2::new(if near { r[0] } else { r[2] }, w.centre), Vec2::new(if near { 1.0 } else { -1.0 }, 0.0))
                        });
                    }
                } else {
                    for (n, along, a, b, c) in [(Vec2::Y, Vec2::X, r[0], r[2], r[1]), (-Vec2::Y, Vec2::X, r[0], r[2], r[3]), (Vec2::X, Vec2::Y, r[1], r[3], r[0]), (-Vec2::X, Vec2::Y, r[1], r[3], r[2])] {
                        let (a, b) = (a + p.size.x * 0.5 + 0.06, b - p.size.x * 0.5 - 0.06);
                        let steps = ((b - a) / 0.25).floor();
                        at.extend((0..=steps as i32).filter(|_| steps >= 0.0).map(|i| (along * (a + i as f32 * 0.25) + along.perp().abs() * c, n)));
                    }
                }
                if at.is_empty() {
                    continue;
                }
                let first = (d.next_u64() % at.len() as u64) as usize;
                // (steps of a prime number: the walls are tried in turn)
                let step = if at.len() % 37 == 0 { 1 } else { 37 };
                let Some((c, n)) = (0..at.len()).map(|i| at[(first + i * step) % at.len()]).find(|&(c, n)| self.room_for(p, c, n, &taken)) else { continue };
                let q = c + n * (p.size.z * 0.5 + 0.02);
                taken.push(Taken { r: around(q, n, p.size.x, p.size.z, 0.04), from: 0.0, way: false });
                taken.push(Taken { r: around(q + n * (p.size.z * 0.5 + 0.3), n, p.size.x, 0.6, 0.0), from: 0.0, way: true });
                out.push((p, q, n));
            }
        }
        out
    }

    /// What of this room is in use: furniture, the space before it, and the ways through the doors.
    fn taken(&self) -> Vec<Taken> {
        let mut out = vec![];
        for it in self.l.items.iter().filter(|i| i.room == self.r.id && i.kind != "light" && (i.mount_height > 0.0 || i.height >= 0.05)) {
            let [x0, z0, x1, z1] = it.rect;
            let from = if it.mount_height > 0.0 { it.mount_height - it.height * 0.5 } else { 0.0 };
            out.push(Taken { r: [x0 - 0.04, z0 - 0.04, x1 + 0.04, z1 + 0.04], from, way: false });
            let f = Vec2::from(it.facing);
            if it.mount_height == 0.0 && f != Vec2::ZERO {
                let q = Vec2::new((x0 + x1) * 0.5, (z0 + z1) * 0.5);
                let (w, d) = if f.x.abs() > 0.5 { (z1 - z0, x1 - x0) } else { (x1 - x0, z1 - z0) };
                out.push(Taken { r: around(q + f * (d * 0.5 + 0.3), f, w, 0.6, 0.0), from: 0.0, way: true });
            }
            // (a flat's plan is turned into the building's when it is drawn, but not these)
            if !self.r.id.contains('/') {
                out.extend(it.clear.iter().map(|c| Taken { r: [c.x0, c.z0, c.x1, c.z1], from: 0.0, way: true }));
            }
        }
        for d in self.l.doors.iter().filter(|d| d.a == self.r.id || d.b == self.r.id) {
            let n = if d.axis == Axis::X { Vec2::Y } else { Vec2::X };
            out.push(Taken { r: around(d.pos(), n, d.width + 0.3, 2.3, 0.0), from: 0.0, way: true });
        }
        if let Some(g) = super::super::halls::gate(&self.p.building, &self.r.kind, self.r.rect, self.p.floor_height_m) {
            out.push(Taken { r: [g.x[0] - 0.6, 0.0, g.x[1] + 0.6, self.r.rect[1] + 1.6], from: 0.0, way: true });
        }
        out.extend(self.l.voids.iter().map(|v| Taken { r: [v[0] - 0.5, v[1] - 0.5, v[2] + 0.5, v[3] + 0.5], from: 0.0, way: false }));
        out
    }

    /// Whether a model can stand with its back in the middle of this stretch of wall, with space left before it.
    fn room_for(&self, p: &Prop, c: Vec2, n: Vec2, taken: &[Taken]) -> bool {
        let r = self.r.rect;
        let free = if p.size.y < 0.6 { 0.4 } else { 0.7 };
        let body = around(c + n * (p.size.z * 0.5 + 0.02), n, p.size.x, p.size.z, 0.0);
        let front = around(c + n * (p.size.z + free * 0.5), n, p.size.x, free, 0.0);
        let inside = |q: [f32; 4]| q[0] > r[0] - 0.01 && q[1] > r[1] - 0.01 && q[2] < r[2] + 0.01 && q[3] < r[3] + 0.01;
        let deep = if n.x.abs() > 0.5 { r[2] - r[0] } else { r[3] - r[1] };
        inside(body) && inside(front) && deep > p.size.z + 1.3 && self.windows(c, n, p.size.x * 0.5).all(|sill| sill > p.size.y) && !taken.iter().any(|t| p.size.y > t.from && overlap(body, t.r) || !t.way && t.from < 1.8 && overlap(front, t.r))
    }
}

struct Taken {
    r: [f32; 4],
    /// free below this height
    from: f32,
    /// kept clear to walk through, not filled
    way: bool,
}

/// A box in the plan: `w` across the way it faces and `d` along it, larger by `more` all round.
fn around(c: Vec2, n: Vec2, w: f32, d: f32, more: f32) -> [f32; 4] {
    let h = if n.x.abs() > 0.5 { Vec2::new(d, w) } else { Vec2::new(w, d) } * 0.5 + more;
    [c.x - h.x, c.y - h.y, c.x + h.x, c.y + h.y]
}

fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// What one bumps into, from the middle of the model: no wider or deeper than what was planned.
fn solid(p: &Prop, k: f32, plan: Vec3, middle: bool) -> [f32; 6] {
    let (size, b) = (p.size * k, p.bulk() * k);
    let (w, d) = (b.x.min(plan.x), b.z.min(plan.z));
    let z = if middle { 0.0 } else { (d - size.z) * 0.5 };
    [0.0, (b.y - size.y) * 0.5, z, w * 0.5, b.y * 0.5, d * 0.5]
}

#[allow(clippy::too_many_arguments)]
fn put(pt: &mut Painter, s: &Site, p: &Prop, size: Vec3, at: Vec3, yaw: f32, collider: bool, data: Value) {
    let kit = data["kit"].clone();
    pt.put_lit("furniture", format!("{MESH}{}{INSIDE}", p.id), move || super::from_kit(&kit).unwrap_or_default(), at, s.yaw(yaw), size, 0.0, collider, data);
}

#[cfg(test)]
mod tests {
    use super::super::super::floorplan::{Input, plan_building};
    use super::super::super::{Library, Profile, epoch};
    use super::*;

    /// Every model of the catalogue, of these sizes, as if it were there.
    fn pack(size: impl Fn(&Value) -> [f32; 3]) -> Pack {
        let v: Value = serde_json::from_str(RULES).unwrap();
        let dir = std::env::temp_dir().join(format!("autbot_rooms_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.glb"), "x").unwrap();
        let index: Vec<Value> = v["props"].as_array().unwrap().iter().map(|p| json!({"id": p["id"], "file": "a.glb", "size": size(p)})).collect();
        Pack::read("{}", RULES, &json!({"props": index}), &dir)
    }

    fn plain(p: &Value) -> [f32; 3] {
        serde_json::from_value(p["body"].clone()).unwrap_or([0.9, 0.9, 0.5])
    }

    /// The rooms of every building in these eras.
    fn rooms(eras: &[&str], mut f: impl FnMut(&str, i32, &BuildingPlan, &Level, &Room)) {
        for era in eras {
            let year = epoch::year_in(era);
            let prof = Profile { era: (*era).into(), region: "north_america".into(), wealth: "middle".into(), settlement: "town".into(), overrides: Value::Null, year, technology: epoch::tech_of(year) };
            let rs = Library::get().resolve(&prof).unwrap();
            let mut names: Vec<_> = rs.buildings.keys().cloned().collect();
            names.sort();
            for b in names {
                let Ok(p) = plan_building(&rs, &Input { building: b, tier: "middle".into(), seed: 1, ..Default::default() }) else { continue };
                for l in &p.levels {
                    l.rooms.iter().filter(|r| r.unit.is_none()).for_each(|r| f(era, year, &p, l, r));
                }
            }
        }
    }

    fn spot(it: &Item) -> Spot {
        let [x0, z0, x1, z1] = it.rect;
        let facing = Vec2::from(it.facing);
        let (w, d) = if facing.x.abs() > 0.5 { (z1 - z0, x1 - x0) } else { (x1 - x0, z1 - z0) };
        Spot { q: Vec2::new((x0 + x1) * 0.5, (z0 + z1) * 0.5), facing, yaw: 0.0, size: Vec3::new(w, it.height, d), foot: 0.0 }
    }

    #[test]
    fn the_rules_are_sound() {
        let v: Value = serde_json::from_str(RULES).unwrap();
        let p = pack(plain);
        let n = |k: &str| v[k].as_array().unwrap().len();
        assert_eq!((p.props.len(), p.indoors.swaps.len(), p.indoors.tops.len(), p.indoors.extras.len()), (n("props"), n("swaps"), n("tops"), n("extras")), "an entry cannot be read");
        let read = |f: &str| std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(f)).unwrap();
        let plans = ["rules/architect/rooms.json", "rules/architect/civic.json", "src/architect/floorplan.rs", "src/architect/civic.rs", "src/architect/terminal.rs"].map(read).concat();
        let buildings: Value = serde_json::from_str(&read("rules/architect/buildings.json")).unwrap();
        let regions = read("rules/architect/regions.json");
        let streets: Value = serde_json::from_str(super::super::RULES).unwrap();
        for (k, x) in p.props.iter().enumerate() {
            assert!(!p.props[..k].iter().any(|y| y.id == x.id), "two of {}", x.id);
            assert!(!streets["props"].as_array().unwrap().iter().any(|s| s["id"] == json!(x.id) || s["kind"] == json!(x.id)), "{} is a name of the streets", x.id);
            assert!(x.years[0] < x.years[1], "{}", x.id);
        }
        let trades = read("rules/architect/trades.json");
        let there = |s: &str| plans.contains(&format!("\"{s}\"")) || s.strip_prefix("shop_").is_some_and(|t| trades.contains(&format!("\"{t}\"")));
        let known = |l: &[String], what: &str| l.iter().for_each(|s| assert!(there(s), "no {what} '{s}'"));
        let r = &p.indoors;
        let used: Vec<&String> = r.swaps.iter().map(|x| &x.r#use).chain(r.tops.iter().map(|x| &x.r#use)).chain(r.extras.iter().map(|x| &x.r#use)).flatten().collect();
        used.iter().for_each(|id| assert!(p.find(id).is_some(), "no model '{id}'"));
        p.props.iter().for_each(|x| assert!(used.contains(&&x.id), "{} is not used", x.id));
        for x in &r.swaps {
            known(&x.items, "item");
            known(&x.rooms, "room");
            known(&x.not, "room");
        }
        r.tops.iter().for_each(|x| known(&x.rooms, "room"));
        for x in &r.extras {
            known(&x.rooms, "room");
            x.buildings.iter().for_each(|b| assert!(buildings.get(b).is_some() || buildings.as_object().unwrap().values().any(|v| v.get(b).is_some()), "no building '{b}'"));
            x.regions.iter().for_each(|b| assert!(regions.contains(&format!("\"{b}\"")), "no region '{b}'"));
        }
    }

    #[test]
    fn a_model_must_fit_the_planned_box() {
        let w = Swap::default();
        let p = Prop { size: Vec3::new(1.0, 2.0, 0.6), ..Default::default() };
        let at = |x, y, z| fit(&p, &w, Vec3::new(x, y, z), false);
        assert_eq!(at(1.0, 2.0, 0.6), Some(1.0));
        assert!(at(1.3, 2.0, 0.6).is_none() && at(0.75, 2.0, 0.6).is_none() && at(1.0, 2.0, 0.4).is_none());
        let small = at(0.84, 2.0, 0.6).unwrap();
        assert!((0.9..1.0).contains(&small));
        assert!(fit(&p, &w, Vec3::new(1.0, 2.0, 0.1), true).is_some(), "what hangs on the wall may stick out");
        // too wide and too low at once is no fit, though each could be put right alone
        assert!(at(0.85, 2.5, 0.6).is_none());
    }

    #[test]
    fn a_model_turns_its_front_into_the_room() {
        let m = turned(crate::scene::sphere(8, 6));
        let was = crate::scene::sphere(8, 6);
        for (a, b) in m.vertices.iter().zip(&was.vertices) {
            assert_eq!(a.pos, [-b.pos[0], b.pos[1], -b.pos[2]]);
            assert_eq!(a.flags, b.flags | INDOORS);
            let n = |v: u32| [0, 8, 16].map(|k| (v >> k) as u8 as i8);
            let (p, q) = (n(a.normal), n(b.normal));
            assert_eq!(p, [q[0].saturating_neg(), q[1], q[2].saturating_neg()]);
        }
    }

    #[test]
    fn solid_boxes_stay_on_the_planned_footprint() {
        let p = pack(|p| plain(p).map(|v| v * 1.05));
        let mut n = 0;
        rooms(&["industrial", "modern"], |_, year, b, l, r| {
            let d = Dresser::with(&p, year, "north_america", b, l, r, 2.6);
            for (k, it) in l.items.iter().filter(|i| i.room == r.id && i.mount_height == 0.0).enumerate() {
                let at = spot(it);
                let Some((x, s, middle)) = d.choose(it, &at, k) else { continue };
                n += 1;
                let [_, _, z, hx, _, hz] = solid(x, s, at.size, middle);
                // the entity's middle, from the middle of the planned box
                let z = z + if middle { 0.0 } else { (x.size.z * s - at.size.z) * 0.5 };
                assert!(hx * 2.0 <= at.size.x + 1e-3 && z.abs() + hz <= at.size.z * 0.5 + 1e-3, "{} for {} in {}", x.id, it.item, b.building);
            }
        });
        assert!(n > 40, "{n} pieces");
    }

    #[test]
    fn nothing_is_put_before_doors_or_into_furniture() {
        let p = pack(plain);
        let mut n = 0;
        rooms(&["industrial", "modern"], |era, year, b, l, r| {
            for (x, q, face) in Dresser::with(&p, year, "north_america", b, l, r, 2.6).extras() {
                n += 1;
                let o = around(q, face, x.size.x, x.size.z, 0.0);
                let name = format!("{} in {} of {} ({era})", x.id, r.id, b.building);
                assert!(o[0] >= r.rect[0] - 0.02 && o[1] >= r.rect[1] - 0.02 && o[2] <= r.rect[2] + 0.02 && o[3] <= r.rect[3] + 0.02, "{name} leaves the room");
                for i in l.items.iter().filter(|i| i.room == r.id && i.mount_height == 0.0 && i.height >= 0.05 && i.kind != "light") {
                    assert!(!overlap(o, i.rect), "{name} stands in {}", i.item);
                }
                for w in l.doors.iter().filter(|d| d.a == r.id || d.b == r.id) {
                    let n = if w.axis == Axis::X { Vec2::Y } else { Vec2::X };
                    assert!(!overlap(o, around(w.pos(), n, w.width, 2.0, 0.0)), "{name} blocks a door");
                }
            }
        });
        assert!(n > 100, "{n} things");
    }

    /// What a model is put on carries nothing else: a cash box stood in the pot plant of a filing cabinet.
    #[test]
    fn a_piece_with_a_model_on_top_is_bare() {
        let p = pack(plain);
        let mut cluttered = 0;
        for item in p.indoors.tops.iter().flat_map(|t| &t.on).filter(|i| p.find(i).is_none()) {
            for seed in 0..40 {
                let top = |bare: bool| {
                    let spec = FurnSpec { item: item.clone(), size: [0.9, 1.3, 0.6], era: "modern".into(), tier: "middle".into(), seed, bare, ..Default::default() };
                    super::super::super::furniture::furniture(&spec).vertices.iter().map(|v| v.pos[1]).fold(f32::MIN, f32::max)
                };
                assert!(top(true) < 1.33, "{item} {seed}: {} m", top(true));
                cluttered += (top(false) > 1.33) as usize;
            }
        }
        assert!(cluttered > 20, "{cluttered}");
    }

    /// cargo test --release -- --ignored --nocapture how_often: what each model of this machine's pack is used for.
    #[test]
    #[ignore]
    fn how_often_each_is_used() {
        let dir = super::super::folder().expect("no pack");
        let index: Value = serde_json::from_slice(&std::fs::read(dir.join("index.json")).unwrap()).unwrap();
        let p = Pack::read("{}", RULES, &index, &dir);
        let mut n: std::collections::BTreeMap<String, usize> = Default::default();
        for years in [&["medieval", "early_modern", "industrial", "modern", "near_future"][..]] {
            rooms(years, |era, year, b, l, r| {
                for y in if era == "modern" { vec![1935, 1955, 1975, year] } else { vec![year] } {
                    let d = Dresser::with(&p, y, "north_america", b, l, r, 2.6);
                    for (k, it) in l.items.iter().filter(|i| i.room == r.id && i.kind != "light").enumerate() {
                        let got = d.choose(it, &spot(it), k).map(|x| x.0.id.as_str());
                        if got.is_some() || p.indoors.swaps.iter().any(|w| has(&w.items, &it.item)) {
                            *n.entry(format!("{y} {} {:?} -> {}", it.item, spot(it).size.to_array(), got.unwrap_or("-"))).or_default() += 1;
                        }
                    }
                    for (x, ..) in d.extras() {
                        *n.entry(format!("{y} extra {}", x.id)).or_default() += 1;
                    }
                }
            });
        }
        for p in &p.props {
            if !n.keys().any(|k| k.ends_with(&p.id)) {
                println!("never: {} {:?}", p.id, p.size);
            }
            let m = crate::propmesh::load(&p.file, p.tris.unwrap_or(TRIS), false).unwrap();
            println!("{} {} triangles, box {:?}", p.id, m.indices.len() / 3, p.size.to_array());
        }
        n.iter().for_each(|(k, v)| println!("{v:5} {k}"));
    }
}
