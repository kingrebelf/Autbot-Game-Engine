//! The world validator and its automatic fixes.
//!
//! `validate_world` checks entities against the placement rules (`placement.rs`) and reports issues:
//! floating objects, things buried in or sunk into the ground, intersections, unsupported objects (centre of
//! mass outside what holds them up), the wrong kind of support, tilted upright things, blocked clearances
//! (the front of a vending machine, the seat of a chair), doors and entrances that cannot be reached,
//! buildings and walls without foundations, things under water, broken transforms and lights that hang from
//! nothing. Architect-generated settlements are checked too: their doors come from the stored plans.
//!
//! `fix_world` applies the safe fixes: drop to the support, lift out of the ground, nudge intersecting things
//! apart, turn to open space, add a plinth under a building, repair broken transforms.
//!
//! Everything runs on a [`Scene`] (entity boxes in a spatial grid), so 16k entities take well under a second
//! and the checks are unit-tested without the engine.

use crate::engine::Engine;
use crate::placement::{self, r2, r3v, slope_deg, EngineGround, Hit, Obb, Options, Scene, Target, What};
use glam::{Quat, Vec2, Vec3};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};

pub const KINDS: &[&str] = &[
    "bad_transform",
    "floating",
    "buried",
    "in_terrain",
    "intersecting",
    "unsupported",
    "wrong_support",
    "tilted",
    "blocked_clearance",
    "inaccessible_door",
    "no_foundation",
    "under_water",
    "light_unattached",
];

#[derive(Clone, Debug)]
pub struct Issue {
    pub id: u32,
    pub kind: &'static str,
    pub severity: &'static str,
    pub message: String,
    pub suggestion: String,
    pub position: Vec3,
    pub extra: Value,
}

impl Issue {
    pub fn json(&self) -> Value {
        let mut v = json!({"id": self.id, "kind": self.kind, "severity": self.severity, "message": self.message, "suggestion": self.suggestion, "position": r3v(self.position)});
        if let Value::Object(m) = &self.extra {
            for (k, x) in m {
                v[k] = x.clone();
            }
        }
        v
    }
}

/// A known entrance of a building entity (from an architect plan).
#[derive(Clone, Copy, Debug)]
pub struct Door {
    pub pos: Vec2,
    pub sill: f32,
    /// Horizontal direction out of the building.
    pub out: Vec3,
}

#[derive(Clone, Debug)]
pub struct Config {
    /// Intersections deeper than this are reported, metres.
    pub tolerance: f32,
    /// Only these issue kinds (empty = all).
    pub checks: Vec<String>,
    /// Doors by entity id (architect plans).
    pub doors: HashMap<u32, Door>,
    /// How far to search for open ground from a door, metres.
    pub door_radius: f32,
}

impl Default for Config {
    fn default() -> Self {
        Config { tolerance: 0.05, checks: vec![], doors: HashMap::new(), door_radius: 25.0 }
    }
}

impl Config {
    fn on(&self, k: &str) -> bool {
        self.checks.is_empty() || self.checks.iter().any(|c| c == k)
    }
}

struct Out<'a> {
    cfg: &'a Config,
    list: Vec<Issue>,
}

impl Out<'_> {
    #[allow(clippy::too_many_arguments)]
    fn add(&mut self, id: u32, kind: &'static str, severity: &'static str, message: String, suggestion: &str, position: Vec3, extra: Value) {
        if self.cfg.on(kind) {
            self.list.push(Issue { id, kind, severity, message, suggestion: suggestion.into(), position, extra });
        }
    }
}

fn wheel_points(o: &Obb) -> [Vec3; 4] {
    [Vec3::new(-0.8, -1.0, -0.75), Vec3::new(0.8, -1.0, -0.75), Vec3::new(0.8, -1.0, 0.75), Vec3::new(-0.8, -1.0, 0.75)].map(|l| o.to_world(l * o.half))
}

fn names(s: &Scene, h: &Hit) -> String {
    match h.what {
        What::Terrain => "the terrain".into(),
        What::Item(j) => s.items[j].label(),
    }
}

/// Validate the items `which` (indices into the scene; all items when empty).
pub fn validate(s: &Scene, which: &[usize], cfg: &Config) -> Vec<Issue> {
    let all: Vec<usize>;
    let which = if which.is_empty() {
        all = (0..s.items.len()).collect();
        &all[..]
    } else {
        which
    };
    let mut out = Out { cfg, list: vec![] };
    for &i in which {
        check_item(s, i, cfg, &mut out);
    }
    if cfg.on("intersecting") {
        intersections(s, which, cfg, &mut out);
    }
    out.list
}

fn check_item(s: &Scene, i: usize, cfg: &Config, out: &mut Out) {
    let it = &s.items[i];
    if it.ignore {
        return;
    }
    let c = it.obb.c;
    if !it.finite {
        out.add(it.id, "bad_transform", "error", format!("{} has a broken transform (NaN, infinity or zero scale)", it.label()), "fix_world resets it (position 0, rotation 0, scale 1); then place it again", c, json!({}));
        return;
    }
    let rule = s.rule(i).clone();
    let (lo, hi) = it.obb.aabb();
    let g = s.ground;
    // fully inside the terrain
    let ground_min = [(c.x, c.z), (lo.x, lo.z), (hi.x, lo.z), (hi.x, hi.z), (lo.x, hi.z)].iter().map(|(x, z)| g.height(*x, *z)).fold(f32::MAX, f32::min);
    if hi.y < ground_min - 0.01 {
        out.add(it.id, "in_terrain", "error", format!("{} is entirely inside the terrain ({:.2} m below the surface)", it.label(), ground_min - hi.y), "fix_world lifts it onto the ground (place_on_surface)", c, json!({"depth": r2(ground_min - hi.y)}));
        return;
    }
    if !it.underwater_ok && hi.y < g.water(c.x, c.z) - 0.05 {
        out.add(it.id, "under_water", "warning", format!("{} is completely under water", it.label()), "move it, or set data.placement.underwater: true if that is intended", c, json!({"water_level": r2(g.water(c.x, c.z))}));
    }
    if it.dynamic || rule.support.is_empty() {
        // physics settles dynamic things; free-floating rules have nothing to rest on
        return;
    }
    if rule.upright {
        let tilt = it.obb.axes[1].angle_between(Vec3::Y).to_degrees();
        if tilt > rule.max_tilt_deg + 0.5 {
            out.add(it.id, "tilted", "warning", format!("{} leans {:.0} degrees; a {} should be within {:.0}", it.label(), tilt, rule.name, rule.max_tilt_deg), "fix_world stands it upright", c, json!({"tilt_deg": r2(tilt)}));
        }
    }
    let mut attached = false;
    // hanging from a ceiling
    if rule.wants("ceiling") {
        let top = c + Vec3::Y * it.obb.radius(Vec3::Y);
        let skip = s.skip_for(Some(i));
        let h = s.cast_all(top - Vec3::Y * 0.02, Vec3::Y, 100.0, &skip, false).into_iter().find(|h| h.normal.y < -0.5 || h.normal == Vec3::ZERO);
        match h {
            Some(h) if h.t - 0.02 <= rule.gap_tolerance + it.cord => attached = true,
            other => {
                if !rule.below() {
                    let gap = other.map(|h| h.t - 0.02);
                    let kind = if rule.light || it.light { "light_unattached" } else { "floating" };
                    let what = gap.map(|g| format!("the nearest ceiling is {g:.2} m above")).unwrap_or_else(|| "there is no ceiling above".into());
                    out.add(it.id, kind, "error", format!("{} should hang from a ceiling but {what}", it.label()), "fix_world raises it to the ceiling (or set data.placement.cord_length for a cord)", c, json!({"gap": gap.map(r2)}));
                    return;
                }
            }
        }
    }
    // fixed to a wall
    if !attached && rule.wants("wall") {
        let skip = s.skip_for(Some(i));
        let mut best = f32::MAX;
        for k in 0..4 {
            let a = it.obb.axes[if k < 2 { 0 } else { 2 }] * if k % 2 == 0 { 1.0 } else { -1.0 };
            let d = Vec3::new(a.x, 0.0, a.z).normalize_or(Vec3::X);
            let r = it.obb.radius(d);
            if let Some(h) = s.cast_all(c, d, r + 3.0, &skip, false).into_iter().find(|h| h.normal.y.abs() < 0.5) {
                best = best.min(h.t - r);
            }
        }
        if best <= rule.gap_tolerance {
            attached = true;
        } else if !rule.below() {
            let msg = if best < f32::MAX { format!("{} should be fixed to a wall but is {best:.2} m away from it", it.label()) } else { format!("{} should be fixed to a wall but there is none within 3 m", it.label()) };
            out.add(it.id, if it.light { "light_unattached" } else { "floating" }, "error", msg, "fix_world moves it flat against the nearest wall", c, json!({"gap": if best < f32::MAX { json!(r2(best)) } else { Value::Null }}));
            return;
        }
    }
    if !attached && rule.below() {
        if rule.foundation {
            check_foundation(s, i, &rule, out);
        } else if rule.wheels() {
            check_wheels(s, i, &rule, out);
        } else {
            check_resting(s, i, &rule, out);
        }
    }
    // clearances (doors are checked with the door)
    if !rule.door && cfg.on("blocked_clearance") {
        let supports = support_items(s, i);
        for (zone, b) in Scene::clearance_boxes(&rule, &it.obb, None) {
            let blockers = s.obstacles_in(Some(i), &b, &supports);
            let terrain = s.terrain_blocks(&b);
            if !blockers.is_empty() || terrain {
                let by: Vec<String> = blockers.iter().map(|&j| s.items[j].label()).chain(terrain.then(|| "rising ground".to_string())).collect();
                out.add(it.id, "blocked_clearance", "warning", format!("the {zone} clearance of {} is blocked by {}", it.label(), by.join(", ")), "fix_world turns it to face open space, or move the obstacle", b.c, json!({"zone": zone, "blocked_by": blockers.iter().map(|&j| s.items[j].id).collect::<Vec<_>>()}));
            }
        }
    }
    if rule.door && cfg.on("inaccessible_door") {
        check_doors(s, i, cfg, out);
    }
}

/// Items directly under item i's bottom (its supports).
fn support_items(s: &Scene, i: usize) -> Vec<usize> {
    let it = &s.items[i];
    let mut v = vec![];
    for p in it.obb.bottom_samples(it.inset.max(0.5)) {
        if let Some((gap, h)) = s.below(Some(i), p, 0.1, 0.3, &|_| true)
            && gap < 0.2
            && let What::Item(j) = h.what
            && !v.contains(&j) {
                v.push(j);
            }
    }
    v
}

fn check_resting(s: &Scene, i: usize, rule: &placement::Rule, out: &mut Out) {
    let it = &s.items[i];
    let c = it.obb.c;
    let lift = (it.obb.radius(Vec3::Y)).min(0.3);
    let surface = |h: &Hit| h.what == What::Terrain || h.normal.y > 0.3 || h.normal == Vec3::ZERO;
    let samples = it.obb.bottom_samples(it.inset);
    let probes: Vec<(Vec3, Option<(f32, Hit)>)> = samples.iter().map(|p| (*p, s.below(Some(i), *p, lift, 500.0, &surface))).collect();
    let touching: Vec<&(Vec3, Option<(f32, Hit)>)> = probes.iter().filter(|(_, b)| b.is_some_and(|(g, _)| g <= rule.gap_tolerance)).collect();
    if touching.is_empty() {
        let gap = probes.iter().filter_map(|(_, b)| b.map(|(g, _)| g)).fold(f32::MAX, f32::min);
        let under = probes.iter().filter_map(|(_, b)| *b).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, h)| names(s, &h)).unwrap_or_else(|| "nothing".into());
        let kind = if it.light || rule.light { "light_unattached" } else { "floating" };
        let sev = if gap > 0.25 { "error" } else { "warning" };
        let gap_s = if gap < f32::MAX { format!("{gap:.2} m above {under}") } else { "with nothing below it".into() };
        out.add(it.id, kind, sev, format!("{} floats {gap_s}", it.label()), "fix_world drops it onto its support (place_on_surface)", c, json!({"gap": if gap < f32::MAX { json!(r2(gap)) } else { Value::Null }}));
        return;
    }
    // sunk: even the shallowest point is deeper than the rule allows (terrain only; entities are intersections)
    if probes.iter().all(|(_, b)| b.is_some_and(|(_, h)| h.what == What::Terrain)) {
        let sink = probes.iter().filter_map(|(_, b)| b.map(|(g, _)| -g)).fold(f32::MAX, f32::min);
        if sink > rule.max_sink + 0.01 {
            out.add(it.id, "buried", if sink > 0.5 { "error" } else { "warning" }, format!("{} is sunk {sink:.2} m into the ground (a {} may sit {:.2} m deep)", it.label(), rule.name, rule.max_sink), "fix_world lifts it to rest on the surface", c, json!({"depth": r2(sink)}));
        }
    }
    // the right kind of support
    let ok: Vec<&&(Vec3, Option<(f32, Hit)>)> = touching.iter().filter(|(_, b)| s.allowed(i, rule, &b.unwrap().1)).collect();
    if ok.is_empty() {
        let h = touching[0].1.unwrap().1;
        out.add(it.id, "wrong_support", "warning", format!("{} rests on {} ({}), but a {} needs {}", it.label(), names(s, &h), s.kinds(&h).join("/"), rule.name, rule.support.join(" or ")), "move it onto a suitable surface (place_on_surface with near/on)", c, json!({"support": match h.what { What::Item(j) => json!(s.items[j].id), What::Terrain => json!("terrain") }}));
    }
    // upright things on ground steeper than they may stand
    if rule.upright && rule.max_tilt_deg < 30.0 {
        let steep = touching.iter().filter_map(|(_, b)| b.filter(|(_, h)| h.what == What::Terrain).map(|(_, h)| slope_deg(h.normal))).fold(0.0f32, f32::max);
        if steep > rule.max_tilt_deg.max(8.0) + 2.0 {
            out.add(it.id, "tilted", "warning", format!("{} stands on ground sloping {steep:.0} degrees; a {} needs level ground (at most {:.0})", it.label(), rule.name, rule.max_tilt_deg.max(8.0)), "flatten the ground (edit_terrain flatten) or move it", c, json!({"slope_deg": r2(steep)}));
        }
    }
    // centre of mass over what holds it up
    let mut lo = Vec2::splat(f32::MAX);
    let mut hi = Vec2::splat(f32::MIN);
    let (alo, ahi) = it.obb.aabb();
    for (p, b) in &touching {
        let (_, h) = b.unwrap();
        match h.what {
            What::Terrain => {
                lo = lo.min(Vec2::new(p.x, p.z));
                hi = hi.max(Vec2::new(p.x, p.z));
            }
            What::Item(j) => {
                let (blo, bhi) = s.items[j].obb.aabb();
                lo = lo.min(Vec2::new(alo.x.max(blo.x), alo.z.max(blo.z)));
                hi = hi.max(Vec2::new(ahi.x.min(bhi.x), ahi.z.min(bhi.z)));
            }
        }
    }
    let com = Vec2::new(c.x, c.z);
    let m = 0.01;
    if com.x < lo.x - m || com.x > hi.x + m || com.y < lo.y - m || com.y > hi.y + m {
        let centre = (lo + hi) * 0.5;
        out.add(it.id, "unsupported", "error", format!("the centre of mass of {} is outside what holds it up: it would tip over", it.label()), "fix_world slides it onto its support", c, json!({"support_center": [r2(centre.x), r2(centre.y)]}));
    }
}

fn check_wheels(s: &Scene, i: usize, rule: &placement::Rule, out: &mut Out) {
    let it = &s.items[i];
    let names_w = ["front left", "front right", "rear right", "rear left"];
    let mut floating = vec![];
    let mut sunk = vec![];
    let mut wrong = vec![];
    let mut worst = 0.0f32;
    for (k, p) in wheel_points(&it.obb).iter().enumerate() {
        match s.below(Some(i), *p, 0.3, 500.0, &|h| h.what == What::Terrain || h.normal.y > 0.3 || h.normal == Vec3::ZERO) {
            None => floating.push(names_w[k]),
            Some((gap, h)) => {
                if gap > rule.gap_tolerance {
                    floating.push(names_w[k]);
                    worst = worst.max(gap);
                } else if -gap > rule.max_sink + 0.02 {
                    sunk.push(names_w[k]);
                } else if !s.allowed(i, rule, &h) {
                    wrong.push(format!("{} on {}", names_w[k], names(s, &h)));
                }
            }
        }
    }
    let c = it.obb.c;
    if !floating.is_empty() {
        out.add(it.id, "floating", if floating.len() == 4 { "error" } else { "warning" }, format!("{}: the {} tyre(s) do not touch the ground (up to {worst:.2} m)", it.label(), floating.join(", ")), "fix_world sets it down with every tyre on the ground", c, json!({"wheels": floating}));
    }
    if !sunk.is_empty() {
        out.add(it.id, "buried", "warning", format!("{}: the {} tyre(s) are sunk into the ground", it.label(), sunk.join(", ")), "fix_world lifts it onto its tyres", c, json!({"wheels": sunk}));
    }
    if !wrong.is_empty() {
        out.add(it.id, "wrong_support", "warning", format!("{}: {} (tyres need a road, the ground or a floor)", it.label(), wrong.join(", ")), "move it onto a road or the ground", c, json!({}));
    }
}

fn check_foundation(s: &Scene, i: usize, rule: &placement::Rule, out: &mut Out) {
    let it = &s.items[i];
    let o = it.obb;
    let (k, sg) = o.face_toward(-Vec3::Y);
    let (u, v) = ((k + 1) % 3, (k + 2) % 3);
    let fc = o.c + o.axes[k] * sg * o.half[k];
    let nu = ((o.half[u] * 2.0 / 2.0).ceil() as usize).clamp(2, 8);
    let nv = ((o.half[v] * 2.0 / 2.0).ceil() as usize).clamp(2, 8);
    let mut max_gap = f32::MIN;
    let (mut gmin, mut gmax) = (f32::MAX, f32::MIN);
    let mut worst = fc;
    for a in 0..=nu {
        for b in 0..=nv {
            let p = fc + o.axes[u] * o.half[u] * 0.98 * (a as f32 / nu as f32 * 2.0 - 1.0) + o.axes[v] * o.half[v] * 0.98 * (b as f32 / nv as f32 * 2.0 - 1.0);
            let gh = s.ground.height(p.x, p.z);
            gmin = gmin.min(gh);
            gmax = gmax.max(gh);
            let gap = s.below(Some(i), p, 0.3, 500.0, &|h| h.what == What::Terrain || h.normal.y > 0.3 || h.normal == Vec3::ZERO).map(|(g, _)| g).unwrap_or(p.y - gh);
            if gap > max_gap {
                max_gap = gap;
                worst = p;
            }
        }
    }
    if max_gap > rule.gap_tolerance {
        out.add(it.id, "no_foundation", if max_gap > 0.5 { "error" } else { "warning" }, format!("{} has no foundation under part of its footprint: a gap of {max_gap:.2} m (the ground under it varies by {:.2} m)", it.label(), gmax - gmin), "fix_world adds a plinth under it; or flatten the site first (edit_terrain flatten)", worst, json!({"gap": r2(max_gap), "ground_range": r2(gmax - gmin)}));
    } else if -max_gap > rule.max_sink + 0.01 {
        out.add(it.id, "buried", "warning", format!("{} is sunk {:.2} m into the ground everywhere (a {} may sit {:.2} m deep)", it.label(), -max_gap, rule.name, rule.max_sink), "fix_world lifts it", o.c, json!({"depth": r2(-max_gap)}));
    }
}

/// The entrances of a building or door item: plan doors, else the middle of its front face.
fn doors_of(s: &Scene, i: usize, cfg: &Config) -> Vec<Door> {
    let it = &s.items[i];
    if let Some(d) = cfg.doors.get(&it.id) {
        return vec![*d];
    }
    let o = it.obb;
    let f = o.front();
    let p = o.c + f * o.radius(f);
    let (lo, _) = o.aabb();
    let sill = match it.data.pointer("/kit/b/plinth").and_then(|v| v.as_f64()) {
        Some(pl) => lo.y + pl as f32,
        None if s.rule(i).foundation => lo.y.max(s.ground.height(p.x + f.x, p.z + f.z)),
        None => lo.y,
    };
    vec![Door { pos: Vec2::new(p.x, p.z), sill, out: f }]
}

fn check_doors(s: &Scene, i: usize, cfg: &Config, out: &mut Out) {
    let it = &s.items[i];
    let built_drop = it.data.pointer("/kit/b/door_drop").and_then(|v| v.as_f64()).map(|v| v as f32);
    for d in doors_of(s, i, cfg) {
        let o2 = d.pos + Vec2::new(d.out.x, d.out.z) * 0.8;
        let g = s.ground.height(o2.x, o2.y);
        let pos = Vec3::new(d.pos.x, d.sill, d.pos.y);
        let drop = d.sill - g;
        let built = built_drop.unwrap_or(0.0);
        // a step up to the door that nothing bridges
        if drop - built > 0.45 {
            let steps = s.query(Vec3::new(o2.x - 0.8, g, o2.y - 0.8), Vec3::new(o2.x + 0.8, d.sill + 0.1, o2.y + 0.8)).into_iter().any(|j| j != i && s.items[j].obb.aabb().1.y > g + 0.1 && s.items[j].obb.aabb().1.y <= d.sill + 0.15);
            if !steps {
                out.add(it.id, "inaccessible_door", "error", format!("the entrance of {} is {:.2} m above the ground in front of it with no steps", it.label(), drop - built), "add steps or a ramp, or lower the building / raise the ground", pos, json!({"step": r2(drop - built)}));
                continue;
            }
        }
        if drop < built - 0.3 && drop < -0.3 {
            out.add(it.id, "inaccessible_door", "error", format!("the ground in front of {} is {:.2} m above its entrance", it.label(), -drop), "lower the ground in front of the door (edit_terrain) or raise the building", pos, json!({"step": r2(drop)}));
            continue;
        }
        // something standing right in front of the door
        let right = d.out.cross(Vec3::Y).normalize_or(Vec3::X);
        let fy = d.sill.max(g);
        let b = Obb { c: Vec3::new(d.pos.x, fy + 1.05, d.pos.y) + d.out * 0.8, axes: [right, Vec3::Y, d.out], half: Vec3::new(0.55, 0.9, 0.7) };
        let blockers: Vec<usize> = s.obstacles_in(Some(i), &b, &[]).into_iter().filter(|&j| s.items[j].obb.aabb().1.y > fy + 0.35 && !(s.items[j].group == it.group && !it.group.is_empty() && !s.rule(j).foundation)).collect();
        if !blockers.is_empty() {
            out.add(it.id, "inaccessible_door", "error", format!("the entrance of {} is blocked by {}", it.label(), blockers.iter().map(|&j| s.items[j].label()).collect::<Vec<_>>().join(", ")), "move what stands in front of the door", pos, json!({"blocked_by": blockers.iter().map(|&j| s.items[j].id).collect::<Vec<_>>()}));
            continue;
        }
        // a walkable way from the door to open ground or a road
        if !reachable(s, i, Vec2::new(o2.x, o2.y), cfg.door_radius) {
            out.add(it.id, "inaccessible_door", "error", format!("no walkable way leads from the entrance of {} to open ground within {:.0} m (walls, buildings, water or cliffs close it in)", it.label(), cfg.door_radius), "open a way to the door: remove or move what encloses it", pos, json!({}));
        }
    }
}

/// Flood fill on a 1 m grid from `start` to the edge of a circle of `radius` or onto a road / pavement.
fn reachable(s: &Scene, me: usize, start: Vec2, radius: f32) -> bool {
    let n = radius.ceil() as i32;
    let size = (2 * n + 1) as usize;
    let cell = |x: i32, z: i32| Vec2::new(start.x + x as f32, start.y + z as f32);
    let mut blocked = vec![false; size * size];
    let mut road = vec![false; size * size];
    let lo = Vec3::new(start.x - n as f32, -1.0e6, start.y - n as f32);
    let hi = Vec3::new(start.x + n as f32, 1.0e6, start.y + n as f32);
    let skip = s.skip_for(Some(me));
    let gh: Vec<f32> = (0..size * size).map(|k| { let p = cell(k as i32 % (2 * n + 1) - n, k as i32 / (2 * n + 1) - n); s.ground.height(p.x, p.y) }).collect();
    for j in s.query(lo, hi) {
        if skip(j) {
            continue;
        }
        let it = &s.items[j];
        let pave = it.provides == "pavement";
        if !pave && (!it.collider || it.allow_overlap) {
            continue;
        }
        let (blo, bhi) = it.solid.aabb();
        let x0 = ((blo.x - start.x).floor() as i32).max(-n);
        let x1 = ((bhi.x - start.x).ceil() as i32).min(n);
        let z0 = ((blo.z - start.y).floor() as i32).max(-n);
        let z1 = ((bhi.z - start.y).ceil() as i32).min(n);
        for z in z0..=z1 {
            for x in x0..=x1 {
                let k = ((z + n) as usize) * size + (x + n) as usize;
                let p = cell(x, z);
                if !it.solid.covers_xz(p.x, p.y) {
                    continue;
                }
                if pave {
                    road[k] = true;
                } else if blo.y < gh[k] + 1.6 && bhi.y > gh[k] + 0.4 {
                    blocked[k] = true;
                }
            }
        }
    }
    for (k, b) in blocked.iter_mut().enumerate() {
        let p = cell(k as i32 % (2 * n + 1) - n, k as i32 / (2 * n + 1) - n);
        if s.ground.water(p.x, p.y) > gh[k] + 0.6 {
            *b = true;
        }
    }
    let idx = |x: i32, z: i32| ((z + n) as usize) * size + (x + n) as usize;
    let mut seen = vec![false; size * size];
    let mut q = VecDeque::new();
    q.push_back((0, 0));
    seen[idx(0, 0)] = true;
    while let Some((x, z)) = q.pop_front() {
        if road[idx(x, z)] || (x * x + z * z) as f32 >= (radius - 1.0).powi(2) {
            return true;
        }
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (nx, nz) = (x + dx, z + dz);
            if nx.abs() > n || nz.abs() > n {
                continue;
            }
            let k = idx(nx, nz);
            if seen[k] || blocked[k] || (gh[k] - gh[idx(x, z)]).abs() > 0.8 {
                continue;
            }
            seen[k] = true;
            q.push_back((nx, nz));
        }
    }
    false
}

fn intersections(s: &Scene, which: &[usize], cfg: &Config, out: &mut Out) {
    let mut done: HashSet<(usize, usize)> = HashSet::new();
    let testable = |i: usize| {
        let it = &s.items[i];
        !it.ignore && it.collider && !it.allow_overlap && it.finite
    };
    for &i in which {
        if !testable(i) {
            continue;
        }
        let a = &s.items[i];
        let (lo, hi) = a.solid.aabb();
        for j in s.query(lo, hi) {
            if j == i || !testable(j) {
                continue;
            }
            let key = (i.min(j), i.max(j));
            if !done.insert(key) {
                continue;
            }
            let b = &s.items[j];
            if a.parent == b.id || b.parent == a.id || (a.parent != 0 && a.parent == b.parent) {
                continue;
            }
            // the parts of one architect settlement interlock by design; only building against building counts
            if !a.group.is_empty() && a.group == b.group && !(s.rule(i).door && s.rule(j).door) {
                continue;
            }
            let Some((depth, _)) = a.solid.overlap(&b.solid) else { continue };
            if depth <= cfg.tolerance {
                continue;
            }
            // report on the smaller one (it is the one to move)
            let (m, o) = if a.solid.volume() <= b.solid.volume() { (a, b) } else { (b, a) };
            let p = (a.solid.c + b.solid.c) * 0.5;
            out.add(m.id, "intersecting", if depth > 0.25 { "error" } else { "warning" }, format!("{} and {} intersect by {depth:.2} m", m.label(), o.label()), "fix_world nudges the smaller one out (or mark an intended overlap with data.placement.allow_overlap)", p, json!({"other": o.id, "depth": r2(depth)}));
        }
    }
}

// ------------------------------------------------------------------ fixes

/// What one fix did.
#[derive(Clone, Debug)]
pub struct Change {
    pub id: u32,
    pub kind: String,
    pub action: String,
    pub from: Vec3,
    pub to: Vec3,
}

/// A plinth to spawn under a building: centre, yaw, size, the building's id.
#[derive(Clone, Debug)]
pub struct Plinth {
    pub centre: Vec3,
    pub yaw: f32,
    pub size: Vec3,
    pub building: u32,
}

/// Apply automatic fixes for `issues` to the scene. Returns what changed, what was skipped (with why) and
/// plinths to add.
pub fn fix(s: &mut Scene, issues: &[Issue]) -> (Vec<Change>, Vec<Value>, Vec<Plinth>) {
    let mut changes = vec![];
    let mut skipped = vec![];
    let mut plinths = vec![];
    let mut fixed: HashSet<(u32, String)> = HashSet::new();
    for is in issues {
        if !fixed.insert((is.id, is.kind.to_string())) {
            continue;
        }
        let Some(i) = s.find(is.id) else {
            skipped.push(json!({"id": is.id, "kind": is.kind, "reason": "no such entity"}));
            continue;
        };
        let before = s.items[i].pos;
        let rot0 = s.items[i].rot;
        let rule = s.rule(i).clone();
        let drop = |s: &Scene, i: usize, keep_yaw: bool, align: Option<bool>| -> Result<placement::Placement, String> {
            let it = &s.items[i];
            let (lo, _) = it.obb.aabb();
            let at = if rule.below() { Vec3::new(it.obb.c.x, lo.y, it.obb.c.z) } else { it.obb.c };
            s.place(i, &Target::Near(at), &Options { keep_yaw, align_to_normal: align, ..Default::default() })
        };
        let result: Result<(String, Vec3, Quat), String> = match is.kind {
            "floating" | "buried" | "in_terrain" | "light_unattached" => drop(s, i, true, None).map(|p| ("placed on its support".into(), p.position, placement::quat_from_euler(p.rotation))),
            "tilted" if rule.upright => drop(s, i, true, Some(false)).map(|p| ("stood upright".into(), p.position, placement::quat_from_euler(p.rotation))),
            "blocked_clearance" => match drop(s, i, false, None) {
                Ok(p) if p.ok => Ok(("turned to face open space".into(), p.position, placement::quat_from_euler(p.rotation))),
                Ok(_) => Err("no heading gives enough room; move it or the obstacle".into()),
                Err(e) => Err(e),
            },
            "unsupported" => {
                let c = is.extra.get("support_center").and_then(|v| v.as_array()).map(|a| Vec2::new(a[0].as_f64().unwrap_or(0.0) as f32, a[1].as_f64().unwrap_or(0.0) as f32));
                match c {
                    Some(c) => {
                        let it = &s.items[i];
                        let (lo, _) = it.obb.aabb();
                        s.place(i, &Target::Near(Vec3::new(c.x, lo.y + 0.05, c.y)), &Options { keep_yaw: true, ..Default::default() }).map(|p| ("slid onto its support".into(), p.position, placement::quat_from_euler(p.rotation)))
                    }
                    None => Err("no support centre in the issue".into()),
                }
            }
            "intersecting" => {
                let other = is.extra.get("other").and_then(|v| v.as_u64()).and_then(|o| s.find(o as u32));
                match other {
                    Some(j) => match s.items[j].solid.overlap(&s.items[i].solid) {
                        None => Err("they no longer intersect".into()),
                        Some((depth, axis)) => {
                            let it = &s.items[i];
                            let mut dir = Vec3::new(axis.x, 0.0, axis.z);
                            if axis.y.abs() > 0.7 || dir.length() < 0.2 {
                                // stacked: push sideways away from the other's centre
                                let d = it.solid.c - s.items[j].solid.c;
                                dir = Vec3::new(d.x, 0.0, d.z);
                            }
                            let dir = dir.normalize_or(Vec3::X);
                            // how far along dir until the boxes separate
                            let need = s.items[j].solid.radius(dir) + it.solid.radius(dir) - (it.solid.c - s.items[j].solid.c).dot(dir);
                            let step = need.max(depth) + 0.02;
                            let c = it.obb.c + dir * step;
                            let new_pos = it.pos_for_centre(c, it.rot);
                            Ok(("nudged apart".into(), new_pos, it.rot))
                        }
                    },
                    None => Err("the other entity is gone".into()),
                }
            }
            "no_foundation" => {
                let it = &s.items[i];
                let o = it.obb;
                let (lo, _) = o.aabb();
                let mut gmin = f32::MAX;
                for c in o.corners() {
                    gmin = gmin.min(s.ground.height(c.x, c.z));
                }
                gmin = gmin.min(s.ground.height(o.c.x, o.c.z));
                let h = lo.y - (gmin - 0.3);
                if h <= 0.0 {
                    Err("nothing to fill".into())
                } else {
                    let yaw = placement::euler_from_quat(it.rot)[0];
                    let (r0, r2_) = (o.radius(it.rot * Vec3::X), o.radius(it.rot * Vec3::Z));
                    plinths.push(Plinth { centre: Vec3::new(o.c.x, lo.y - h * 0.5, o.c.z), yaw, size: Vec3::new(r0 * 2.0, h, r2_ * 2.0), building: it.id });
                    Ok((format!("added a plinth {h:.2} m deep"), it.pos, it.rot))
                }
            }
            "bad_transform" => Ok(("transform reset".into(), Vec3::ZERO, Quat::IDENTITY)),
            "wrong_support" => Err("needs a different place: use place_on_surface with near or on".into()),
            "inaccessible_door" => Err("needs a change to the surroundings (steps, a path, moving an obstacle)".into()),
            "under_water" => Err("move it out of the water, or mark it data.placement.underwater".into()),
            k => Err(format!("no automatic fix for {k}")),
        };
        match result {
            Ok((action, pos, rot)) => {
                if is.kind == "bad_transform" {
                    s.items[i].scale = Vec3::ONE;
                    s.items[i].finite = true;
                }
                if is.kind == "intersecting" && rule.below() {
                    s.set_pose(i, pos, rot);
                    // settle where it was pushed to
                    if let Ok(p) = drop(s, i, true, None) {
                        s.set_pose(i, p.position, placement::quat_from_euler(p.rotation));
                    }
                } else {
                    s.set_pose(i, pos, rot);
                }
                let it = &s.items[i];
                if it.pos != before || it.rot != rot0 || is.kind == "no_foundation" || is.kind == "bad_transform" {
                    changes.push(Change { id: is.id, kind: is.kind.into(), action, from: before, to: it.pos });
                }
            }
            Err(reason) => skipped.push(json!({"id": is.id, "kind": is.kind, "reason": reason})),
        }
    }
    (changes, skipped, plinths)
}

// ------------------------------------------------------------------ engine glue

/// Doors of architect buildings, from the stored plans: entity id -> door.
fn plan_doors(e: &mut Engine) -> HashMap<(String, u64), Door> {
    let mut out = HashMap::new();
    let Ok(list) = crate::architect::agent::get_plan(e, &json!({})) else { return out };
    for p in list["plans"].as_array().cloned().unwrap_or_default() {
        let Some(name) = p["name"].as_str() else { continue };
        let Ok(plan) = crate::architect::agent::get_plan(e, &json!({"name": name})) else { continue };
        for b in plan["buildings"].as_array().cloned().unwrap_or_default() {
            let (Some(id), Some(door), Some(c)) = (b["id"].as_u64(), b["door"].as_array(), b["centre"].as_array()) else { continue };
            let d = Vec2::new(door[0].as_f64().unwrap_or(0.0) as f32, door[1].as_f64().unwrap_or(0.0) as f32);
            let cc = Vec2::new(c[0].as_f64().unwrap_or(0.0) as f32, c[1].as_f64().unwrap_or(0.0) as f32);
            let o = (d - cc).normalize_or(Vec2::Y);
            out.insert((format!("settlement:{name}"), id), Door { pos: d, sill: b["floor_y"].as_f64().unwrap_or(0.0) as f32, out: Vec3::new(o.x, 0.0, o.y) });
        }
    }
    out
}

fn select(s: &Scene, p: &Value) -> Result<Vec<usize>, String> {
    let mut which: Vec<usize> = (0..s.items.len()).collect();
    if let Some(ids) = p.get("ids").and_then(|v| v.as_array()) {
        let want: HashSet<u32> = ids.iter().filter_map(|v| v.as_u64()).map(|x| x as u32).collect();
        which.retain(|&i| want.contains(&s.items[i].id));
    }
    if let Some(r) = p.get("region").filter(|v| !v.is_null()) {
        let x = r["x"].as_f64().ok_or("region needs x, z and radius")? as f32;
        let z = r["z"].as_f64().ok_or("region needs x, z and radius")? as f32;
        let rad = r["radius"].as_f64().unwrap_or(50.0) as f32;
        which.retain(|&i| Vec2::new(s.items[i].obb.c.x - x, s.items[i].obb.c.z - z).length() <= rad);
    }
    if let Some(t) = p.get("tag").and_then(|v| v.as_str()) {
        which.retain(|&i| s.items[i].tags.iter().any(|x| x == t));
    }
    Ok(which)
}

fn config(p: &Value, doors: HashMap<u32, Door>) -> Result<Config, String> {
    let mut checks = vec![];
    for k in p.get("checks").and_then(|v| v.as_array()).cloned().unwrap_or_default().iter().chain(p.get("kinds").and_then(|v| v.as_array()).cloned().unwrap_or_default().iter()) {
        let k = k.as_str().ok_or("checks must be issue kinds (strings)")?;
        if !KINDS.contains(&k) {
            return Err(format!("unknown check '{k}' (one of {})", KINDS.join(", ")));
        }
        checks.push(k.to_string());
    }
    Ok(Config { tolerance: p.get("tolerance").and_then(|v| v.as_f64()).unwrap_or(0.05) as f32, checks, doors, door_radius: p.get("door_radius").and_then(|v| v.as_f64()).unwrap_or(25.0) as f32 })
}

fn doors_by_id(s: &Scene, pd: &HashMap<(String, u64), Door>) -> HashMap<u32, Door> {
    s.items.iter().filter(|it| !it.group.is_empty()).filter_map(|it| it.data.get("site").and_then(|v| v.as_u64()).and_then(|site| pd.get(&(it.group.clone(), site))).map(|d| (it.id, *d))).collect()
}

fn counts(list: &[Issue]) -> Value {
    let mut m = serde_json::Map::new();
    for is in list {
        let n = m.get(is.kind).and_then(|v| v.as_u64()).unwrap_or(0);
        m.insert(is.kind.into(), json!(n + 1));
    }
    Value::Object(m)
}

fn summary(list: &[Issue], checked: usize) -> String {
    if list.is_empty() {
        return format!("{checked} entities checked: no issues");
    }
    let errors = list.iter().filter(|i| i.severity == "error").count();
    format!("{checked} entities checked: {} issues ({errors} errors, {} warnings)", list.len(), list.len() - errors)
}

/// Also used by fix_world: (issues, checked, ms).
fn run_validation(e: &mut Engine, p: &Value) -> Result<(Vec<Issue>, usize, f64), String> {
    let pd = plan_doors(e);
    let t = std::time::Instant::now();
    let g = EngineGround(e);
    let s = placement::engine_scene(e, &g);
    let cfg = config(p, doors_by_id(&s, &pd))?;
    let which = select(&s, p)?;
    let mut list = validate(&s, &which, &cfg);
    let sev = |x: &str| match x { "error" => 0, "warning" => 1, _ => 2 };
    list.sort_by(|a, b| sev(a.severity).cmp(&sev(b.severity)).then(a.id.cmp(&b.id)));
    Ok((list, which.len(), t.elapsed().as_secs_f64() * 1000.0))
}

pub fn validate_world(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (list, checked, ms) = run_validation(e, p)?;
    let max = p.get("max_issues").and_then(|v| v.as_u64()).unwrap_or(500) as usize;
    let c = counts(&list);
    let sum = summary(&list, checked);
    e.agent.emit(e.time, "world_validated", json!({"checked": checked, "issues": list.len(), "counts": c.clone()}));
    let out = json!({
        "ok": list.iter().all(|i| i.severity != "error"),
        "summary": sum,
        "checked": checked,
        "total": list.len(),
        "counts": c,
        "issues": list.iter().take(max).map(|i| i.json()).collect::<Vec<_>>(),
        "truncated": list.len() > max,
        "ms": (ms * 10.0).round() / 10.0,
    });
    // the Studio's Validation tab shows the latest run, whoever asked for it (an agent or the Studio)
    crate::studio::note_validation(e, &out);
    Ok(out)
}

fn issue_from_json(v: &Value) -> Result<Issue, String> {
    let id = v["id"].as_u64().ok_or("each issue needs an id")? as u32;
    let k = v["kind"].as_str().ok_or("each issue needs a kind")?;
    let kind = KINDS.iter().copied().find(|x| *x == k).ok_or_else(|| format!("unknown issue kind '{k}'"))?;
    Ok(Issue { id, kind, severity: "", message: String::new(), suggestion: String::new(), position: Vec3::ZERO, extra: v.clone() })
}

pub fn fix_world(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let kinds: Vec<String> = p.get("kinds").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let issues: Vec<Issue> = match p.get("issues").and_then(|v| v.as_array()) {
        Some(a) => a.iter().map(issue_from_json).collect::<Result<_, _>>()?,
        None => {
            if p.get("region").is_none() && p.get("ids").is_none() && p.get("all").and_then(|v| v.as_bool()) != Some(true) {
                return Err("fix_world: pass issues (from validate_world), a region, ids, or all: true".into());
            }
            let mut q = p.clone();
            if let Some(o) = q.as_object_mut() {
                o.remove("issues");
                o.remove("all");
            }
            run_validation(e, &q)?.0
        }
    };
    let issues: Vec<Issue> = issues.into_iter().filter(|i| kinds.is_empty() || kinds.iter().any(|k| k == i.kind)).collect();
    let dry = p.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(false);
    let (changes, skipped, plinths, poses) = {
        let g = EngineGround(e);
        let mut s = placement::engine_scene(e, &g);
        // plan doors matter only for validation, not fixes
        let (changes, skipped, plinths) = fix(&mut s, &issues);
        let poses: Vec<(u32, Vec3, [f32; 3], bool)> = changes.iter().filter_map(|c| s.find(c.id).map(|i| (c.id, s.items[i].pos, placement::euler_from_quat(s.items[i].rot), c.kind == "bad_transform"))).collect();
        (changes, skipped, plinths, poses)
    };
    let mut added = vec![];
    if !dry {
        {
            let mut ctx = e.scripts.ctx.borrow_mut();
            for (id, pos, rot, reset) in &poses {
                if let Some(x) = ctx.entities.iter_mut().find(|x| x.id == *id) {
                    x.position = (*pos).into();
                    x.rotation = *rot;
                    x.snap_to_ground = false;
                    if *reset {
                        x.scale = x.scale.map(|v| if v.is_finite() && v.abs() > 1e-6 { v } else { 1.0 });
                        x.sanitize();
                    }
                }
            }
        }
        for pl in &plinths {
            let body = e.scripts.ctx.borrow().entities.iter().find(|x| x.id == pl.building).map(|x| x.body.clone()).unwrap_or_default();
            let id = e.spawn_entity(crate::scene::Entity {
                name: format!("plinth_{}", pl.building),
                mesh: "cube".into(),
                position: pl.centre.into(),
                rotation: [pl.yaw, 0.0, 0.0],
                scale: pl.size.into(),
                color: [0.42, 0.4, 0.37],
                tags: vec!["plinth".into()],
                data: json!({"placement": {"rule": "floor_slab", "parent": pl.building}}),
                body,
                ..Default::default()
            });
            added.push(id);
        }
    }
    let changed: Vec<Value> = changes.iter().map(|c| json!({"id": c.id, "kind": c.kind, "action": c.action, "from": r3v(c.from), "to": r3v(c.to)})).collect();
    let remaining = if dry { Value::Null } else {
        let mut q = json!({});
        if let Some(r) = p.get("region") { q["region"] = r.clone(); }
        let ids: Vec<u32> = issues.iter().map(|i| i.id).collect();
        if p.get("region").is_none() { q["ids"] = json!(ids); }
        if !kinds.is_empty() { q["checks"] = json!(kinds); }
        let (list, _, _) = run_validation(e, &q)?;
        json!(list.len())
    };
    e.agent.emit(e.time, "world_fixed", json!({"changed": changed.len(), "skipped": skipped.len(), "plinths": added.len()}));
    Ok(json!({"changed": changed, "skipped": skipped, "added": added, "remaining": remaining, "dry_run": dry, "summary": format!("{} fixed, {} skipped{}", changed.len(), skipped.len(), if added.is_empty() { String::new() } else { format!(", {} plinth(s) added", added.len()) })}))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{arr, boolean, int, num, obj, string, Tool};
    vec![
        Tool::new("validate_world", "placement and validation", "Check the world for physically implausible placement: floating objects, things buried in or sunk into the ground, intersections, unsupported objects (centre of mass outside the support), the wrong kind of support (a vending machine on a table, a streetlight on a roof), tilted upright things, blocked clearances (vending machine fronts, chair seats), doors and entrances that cannot be reached, buildings and walls without foundations, things under water, broken transforms and lights hanging from nothing. Each object is judged by its placement rule (placement_rules). Covers architect-generated settlements too. Emits world_validated.")
            .param(obj("region", "{x, z, radius}: only entities whose centre is inside (default: everything on this body)."))
            .param(arr("ids", "Only these entities."))
            .param(string("tag", "Only entities with this tag."))
            .param(arr("checks", "Only these issue kinds: bad_transform, floating, buried, in_terrain, intersecting, unsupported, wrong_support, tilted, blocked_clearance, inaccessible_door, no_foundation, under_water, light_unattached."))
            .param(num("tolerance", "Intersections deeper than this count, metres (default 0.05).").range(0.0, 10.0))
            .param(num("door_radius", "How far from a door open ground must be reachable, metres (default 25).").range(3.0, 200.0))
            .param(int("max_issues", "Most issues to return (default 500).").range(1.0, 100_000.0))
            .returns("{ok, summary, checked, total, counts: {kind: n}, issues: [{id, kind, severity: error|warning, message, suggestion, position, ...}], truncated, ms}")
            .run(validate_world),
        Tool::new("fix_world", "placement and validation", "Apply automatic fixes for validation issues: drop floating things onto their support, lift buried things out of the ground, nudge intersecting things apart (the smaller one moves), turn blocked objects to face open space, slide unsupported things back onto their support, stand tilted things upright, add a plinth under buildings without a foundation and repair broken transforms. Issues it cannot fix (doors, wrong support, water) are listed as skipped with the reason. Emits world_fixed.")
            .param(arr("issues", "Issues from validate_world (each needs id and kind; the rest is kept)."))
            .param(obj("region", "{x, z, radius}: validate this area and fix what is found."))
            .param(arr("ids", "Validate these entities and fix what is found."))
            .param(boolean("all", "Validate and fix the whole body (required when nothing else selects)."))
            .param(arr("kinds", "Only fix these issue kinds."))
            .param(boolean("dry_run", "Work out the fixes without applying them."))
            .returns("{changed: [{id, kind, action, from, to}], skipped: [{id, kind, reason}], added: [plinth ids], remaining, summary}")
            .run(fix_world),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::placement::tests::{ent, scene, Flat};

    fn kinds(list: &[Issue]) -> Vec<(u32, &'static str)> {
        let mut v: Vec<(u32, &'static str)> = list.iter().map(|i| (i.id, i.kind)).collect();
        v.sort();
        v
    }

    #[test]
    fn a_clean_stack_has_no_issues() {
        let g = Flat(0.0);
        let ents = vec![
            ent(1, "table", "cube", [0.0, 0.375, 0.0], [1.2, 0.75, 0.8]),
            ent(2, "coffee cup", "cylinder", [0.2, 0.8, 0.1], [0.08, 0.1, 0.08]),
            ent(3, "crate", "cube", [3.0, 0.5, 0.0], [1.0, 1.0, 1.0]),
            ent(4, "crate", "cube", [3.1, 1.5, 0.0], [0.8, 1.0, 0.8]),
            ent(5, "chair", "cube", [0.0, 0.45, 1.2], [0.5, 0.9, 0.5]),
            ent(6, "vending machine", "cube", [-4.0, 1.0, 0.0], [1.0, 2.0, 0.8]),
            ent(7, "oak", "tree:oak", [8.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
            ent(8, "house", "cube", [20.0, 3.0, 0.0], [8.0, 6.0, 8.0]),
        ];
        let mut ents = ents;
        ents[4].rotation = [180.0, 0.0, 0.0]; // the chair faces away from the table (south)
        let s = scene(&g, &ents);
        let list = validate(&s, &[], &Config::default());
        assert!(list.is_empty(), "{:#?}", list.iter().map(|i| &i.message).collect::<Vec<_>>());
    }

    #[test]
    fn catches_floating_intersecting_buried_and_blocked() {
        let g = Flat(0.0);
        let ents = vec![
            ent(1, "barrel", "cylinder", [0.0, 2.0, 0.0], [0.6, 1.0, 0.6]),           // floating 1.5 m
            ent(2, "crate", "cube", [5.0, 0.5, 0.0], [1.0, 1.0, 1.0]),
            ent(3, "crate", "cube", [5.5, 0.5, 0.0], [1.0, 1.0, 1.0]),               // 0.5 m into crate 2
            ent(4, "boulder", "sphere", [10.0, -3.0, 0.0], [1.0, 1.0, 1.0]),          // entirely in the ground
            ent(5, "barrel", "cylinder", [12.0, 0.2, 0.0], [0.6, 1.0, 0.6]),           // sunk 0.3 m
            ent(6, "vending machine", "cube", [20.0, 1.0, 0.0], [1.0, 2.0, 0.8]),     // faces -Z ...
            ent(7, "pillar", "cube", [20.0, 1.0, -1.0], [0.6, 2.0, 0.6]),             // ... into a pillar
            ent(8, "coffee cup", "cylinder", [30.0, 0.85, 0.0], [0.08, 0.1, 0.08]),   // hovering 0.1 m over a table
            ent(9, "table", "cube", [30.0, 0.375, 0.0], [1.2, 0.75, 0.8]),
        ];
        let s = scene(&g, &ents);
        let list = validate(&s, &[], &Config::default());
        let k = kinds(&list);
        assert!(k.contains(&(1, "floating")), "{k:?}");
        assert!(k.contains(&(2, "intersecting")) || k.contains(&(3, "intersecting")), "{k:?}");
        assert!(k.contains(&(4, "in_terrain")), "{k:?}");
        assert!(k.contains(&(5, "buried")), "{k:?}");
        assert!(k.contains(&(6, "blocked_clearance")), "{k:?}");
        assert!(k.contains(&(8, "floating")), "{k:?}");
        assert!(!k.iter().any(|(id, _)| *id == 9), "the table is fine: {k:?}");
        let f = list.iter().find(|i| i.id == 1).unwrap();
        assert!((f.extra["gap"].as_f64().unwrap() - 1.5).abs() < 0.01, "{:?}", f.extra);
        // checks filter
        let only = validate(&s, &[], &Config { checks: vec!["in_terrain".into()], ..Default::default() });
        assert_eq!(kinds(&only), vec![(4, "in_terrain")]);
    }

    #[test]
    fn catches_unsupported_wrong_support_and_unattached_lights() {
        let g = Flat(0.0);
        let mut lamp = ent(4, "chandelier", "sphere", [10.0, 2.0, 0.0], [0.5, 0.5, 0.5]);
        lamp.light = Some(Default::default());
        let ents = vec![
            ent(1, "table", "cube", [0.0, 0.375, 0.0], [1.2, 0.75, 0.8]),
            // a box overhanging the table edge with its centre beyond it
            ent(2, "box", "cube", [0.75, 0.85, 0.0], [0.4, 0.2, 0.4]),
            ent(3, "vending machine", "cube", [5.0, 1.75, 0.0], [1.0, 2.0, 0.8]),
            lamp,
        ];
        let mut ents = ents;
        ents.push(ent(5, "big table", "cube", [5.0, 0.375, 0.0], [1.6, 0.75, 1.2]));
        let s = scene(&g, &ents);
        let k = kinds(&validate(&s, &[], &Config::default()));
        assert!(k.contains(&(2, "unsupported")), "{k:?}");
        assert!(k.contains(&(3, "wrong_support")), "a vending machine on a table: {k:?}");
        assert!(k.contains(&(4, "light_unattached")), "{k:?}");
    }

    #[test]
    fn building_foundation_and_doors() {
        struct Slope;
        impl crate::placement::Ground for Slope {
            fn height(&self, x: f32, _z: f32) -> f32 {
                0.25 * x
            }
        }
        // a 10 m house standing at the low side's height: a 2.5 m gap under its high side... reversed:
        // its bottom at the high side leaves a gap at the low side
        let ents = vec![ent(1, "house", "cube", [0.0, 1.25 + 3.0, 0.0], [10.0, 6.0, 8.0])];
        let s = scene(&Slope, &ents);
        let list = validate(&s, &[], &Config::default());
        let nf = list.iter().find(|i| i.kind == "no_foundation").expect("no foundation");
        assert!(nf.extra["gap"].as_f64().unwrap() > 2.0, "{:?}", nf.extra);
        // fix adds a plinth
        let mut s = scene(&Slope, &ents);
        let (_, _, plinths) = fix(&mut s, &list);
        assert_eq!(plinths.len(), 1);
        assert!(plinths[0].size.y > 2.5);
        // a house whose door is walled in
        let g = Flat(0.0);
        let ents = vec![
            ent(1, "house", "cube", [0.0, 3.0, 0.0], [8.0, 6.0, 8.0]),
            ent(2, "crate", "cube", [0.0, 1.0, -5.0], [2.0, 2.0, 1.0]),
        ];
        let s = scene(&g, &ents);
        let k = kinds(&validate(&s, &[], &Config::default()));
        assert!(k.contains(&(1, "inaccessible_door")), "{k:?}");
        // enclosed by walls all round: blocked from open ground
        let ents = vec![
            ent(1, "house", "cube", [0.0, 3.0, 0.0], [8.0, 6.0, 8.0]),
            ent(2, "wall", "cube", [0.0, 1.5, -8.0], [20.0, 3.0, 0.4]),
            ent(3, "wall", "cube", [0.0, 1.5, 8.0], [20.0, 3.0, 0.4]),
            ent(4, "wall", "cube", [-10.0, 1.5, 0.0], [0.4, 3.0, 16.4]),
            ent(5, "wall", "cube", [10.0, 1.5, 0.0], [0.4, 3.0, 16.4]),
        ];
        let s = scene(&g, &ents);
        let list = validate(&s, &[], &Config::default());
        assert!(list.iter().any(|i| i.id == 1 && i.kind == "inaccessible_door" && i.message.contains("walkable")), "{:#?}", list.iter().map(|i| &i.message).collect::<Vec<_>>());
        // a door sill high above the ground
        let ents = vec![ent(1, "house", "cube", [0.0, 4.0, 0.0], [8.0, 6.0, 8.0]), ent(2, "stilts", "cube", [0.0, 0.5, 0.0], [7.0, 1.0, 7.0])];
        let s = scene(&g, &ents);
        let mut cfg = Config::default();
        cfg.doors.insert(1, Door { pos: Vec2::new(0.0, -4.0), sill: 1.0, out: Vec3::NEG_Z });
        let list = validate(&s, &[], &cfg);
        assert!(list.iter().any(|i| i.kind == "inaccessible_door" && i.message.contains("no steps")), "{:#?}", list.iter().map(|i| &i.message).collect::<Vec<_>>());
    }

    #[test]
    fn architect_kit_building_on_a_slope_is_clean() {
        use crate::architect::kit::{building_box, building_unit, KitSpec};
        struct Slope;
        impl crate::placement::Ground for Slope {
            fn height(&self, x: f32, _z: f32) -> f32 {
                0.1 * x
            }
        }
        // as the architect builds it: floor above the highest ground, a plinth down below the lowest,
        // steps down to the ground in front of the door
        let floor_y = 0.45 + 0.3;
        let spec = KitSpec { form: "box".into(), category: "residential".into(), building: "house".into(), era: "modern".into(), region: "north_america".into(), tier: "middle".into(), wall: "brick".into(), roof_mat: "slate".into(), roof: "gable".into(), w: 9.0, d: 7.5, floors: 2, floor_h: 2.9, roof_h: 3.0, plinth: 2.0, door_drop: floor_y, ..Default::default() };
        let (size, cy) = building_box(&spec);
        let lb = crate::placement::mesh_box(&building_unit(&spec)).unwrap();
        let mut house = ent(1, "", "arch:b123", [0.0, floor_y + cy, 0.0], size.to_array());
        house.tags = vec!["architect".into(), "settlement:t".into(), "building".into()];
        house.data = json!({"site": 0, "kit": {"b": spec}});
        let s = Scene::from_entities(&Slope, crate::placement::RuleSet::builtin(), &[house], &|e| if e.mesh.starts_with("arch:") { lb } else { crate::placement::LocalBox::UNIT });
        assert_eq!(s.rule(0).name, "building");
        let list = validate(&s, &[], &Config::default());
        assert!(list.is_empty(), "{:#?}", list.iter().map(|i| &i.message).collect::<Vec<_>>());
    }

    #[test]
    fn vehicles_need_every_tyre_down() {
        let g = Flat(0.0);
        let mut car = ent(1, "car", "cube", [0.0, 0.7, 0.0], [1.8, 1.4, 4.2]);
        let s = scene(&g, std::slice::from_ref(&car));
        assert!(validate(&s, &[], &Config::default()).is_empty());
        car.rotation = [0.0, 8.0, 0.0]; // nose up: front tyres in the air
        let s = scene(&g, &[car]);
        let list = validate(&s, &[], &Config::default());
        assert!(list.iter().any(|i| i.kind == "floating" && i.message.contains("front")), "{:#?}", list.iter().map(|i| &i.message).collect::<Vec<_>>());
    }

    #[test]
    fn fixes_drop_lift_and_nudge() {
        let g = Flat(0.0);
        let ents = vec![
            ent(1, "barrel", "cylinder", [0.0, 2.0, 0.0], [0.6, 1.0, 0.6]),
            ent(2, "crate", "cube", [5.0, 0.5, 0.0], [2.0, 1.0, 2.0]),
            ent(3, "crate", "cube", [5.6, 0.5, 0.0], [1.0, 1.0, 1.0]),
            ent(4, "boulder", "sphere", [10.0, -3.0, 0.0], [1.0, 1.0, 1.0]),
            ent(5, "vending machine", "cube", [20.0, 1.0, 0.0], [1.0, 2.0, 0.8]),
            ent(6, "pillar", "cube", [20.0, 1.0, -1.0], [0.6, 2.0, 0.6]),
        ];
        let mut s = scene(&g, &ents);
        let list = validate(&s, &[], &Config::default());
        let (changes, skipped, _) = fix(&mut s, &list);
        assert!(changes.len() >= 4, "{changes:#?} {skipped:#?}");
        let after = validate(&s, &[], &Config::default());
        assert!(after.is_empty(), "{:#?}", after.iter().map(|i| &i.message).collect::<Vec<_>>());
        assert!((s.items[0].pos.y - 0.5).abs() < 1e-3);
        assert!((s.items[3].pos.y - 0.5).abs() < 1e-3);
    }

    #[test]
    fn sixteen_thousand_entities_validate_quickly() {
        let g = Flat(0.0);
        let mut ents = vec![];
        for k in 0..16_000u32 {
            let (x, z) = ((k % 128) as f32 * 3.0, (k / 128) as f32 * 3.0);
            ents.push(ent(k + 1, "crate", "cube", [x, 0.5 + if k % 97 == 0 { 1.0 } else { 0.0 }, z], [1.0, 1.0, 1.0]));
        }
        let s = scene(&g, &ents);
        let t = std::time::Instant::now();
        let list = validate(&s, &[], &Config::default());
        let ms = t.elapsed().as_millis();
        assert_eq!(list.iter().filter(|i| i.kind == "floating").count(), ents.iter().filter(|e| e.position[1] > 1.0).count());
        assert!(ms < 3000, "{ms} ms");
    }
}
