//! Independent checks of finished plans against the rules. The generators
//! call these and throw away anything that fails, so a plan that reaches the
//! world has passed every error check here. Warnings are things a real place
//! of that era or wealth may well get wrong (a dark room, a long walk to water).
//!
//! How strict a check is follows `code_compliance` (0 informal .. 1 full code):
//! below 0.75 the dimensional code checks (door widths, corridor widths,
//! glazing, light levels) are warnings, not errors. Safety basics (stairs that
//! can be climbed, a way in to every room, nothing inside anything else) are
//! always errors.

use super::floorplan::{fallbacks, BuildingPlan, Grid, SLAB_M};
use super::geom::{self, Obb, Rect};
use super::rules::RuleSet;
use super::settlement::SettlementPlan;
use super::terrain::Ground;
use glam::Vec2;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Debug, Serialize, Default)]
pub struct Issue {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub building: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub road: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct Report {
    pub ok: bool,
    pub errors: Vec<Issue>,
    pub warnings: Vec<Issue>,
    /// What was checked, with counts.
    pub checked: BTreeMap<String, u32>,
}

impl Report {
    fn err(&mut self, i: Issue) {
        self.errors.push(i);
    }
    fn warn(&mut self, i: Issue) {
        self.warnings.push(i);
    }
    fn either(&mut self, strict: bool, i: Issue) {
        if strict { self.errors.push(i) } else { self.warnings.push(i) }
    }
    fn count(&mut self, k: &str, n: u32) {
        *self.checked.entry(k.into()).or_default() += n;
    }
    fn done(mut self) -> Self {
        self.ok = self.errors.is_empty();
        self
    }
}

fn issue(code: &str, message: String) -> Issue {
    Issue { code: code.into(), message, ..Default::default() }
}

const TOL: f32 = 0.02;
const WC_ITEMS: &[&str] = &["wc", "wc_accessible", "squat_toilet", "privy_seat", "wc_stall", "wc_stall_accessible"];

// ------------------------------------------------------------------ buildings

/// Check a floor plan: rooms, doors, stairs, railings, windows, washrooms,
/// light, furniture and that a person can walk to everything.
pub fn building(p: &BuildingPlan, rs: &RuleSet) -> Report {
    let mut rep = Report::default();
    check_building(p, rs, "", &mut rep);
    rep.done()
}

fn check_building(p: &BuildingPlan, rs: &RuleSet, prefix: &str, rep: &mut Report) {
    let ir = &rs.interior;
    let sr = &ir.stairs;
    let strict = rs.code_compliance >= 0.75;
    if p.levels.is_empty() {
        return;
    }
    let outer = Rect::new(-TOL, -TOL, p.width + TOL, p.depth + TOL);
    let public = p.occupants > 0 && rs.buildings.get(&p.building).map(|b| b.category != "residential" || b.occupancy != "residential" && b.occupancy != "none").unwrap_or(false);

    // ---- rooms: inside the shell, not overlapping, wide enough
    for lvl in &p.levels {
        let li = Some(lvl.index);
        for (i, a) in lvl.rooms.iter().enumerate() {
            rep.count("rooms", 1);
            if !outer.contains(&a.r) {
                rep.err(Issue { level: li, room: Some(a.id.clone()), ..issue("room_outside", format!("{prefix}{} on level {} sticks out of the building", a.label, lvl.index)) });
            }
            for b in &lvl.rooms[i + 1..] {
                if a.r.shrink(TOL).overlaps(&b.r.shrink(TOL)) {
                    rep.err(Issue { level: li, room: Some(a.id.clone()), ..issue("room_overlap", format!("{prefix}{} overlaps {} on level {}", a.label, b.label, lvl.index)) });
                }
            }
            if let Some(rt) = rs.rooms.get(&a.kind) {
                // room widths are good practice, not code: a warning unless far too narrow to use
                if rt.min_width_m > 0.0 && a.r.min_side() + 0.05 < rt.min_width_m * 0.95 {
                    rep.either(a.r.min_side() < rt.min_width_m * 0.7 && strict, Issue { level: li, room: Some(a.id.clone()), ..issue("room_narrow", format!("{prefix}{} is {:.2} m wide; the rule is at least {:.2} m", a.label, a.r.min_side(), rt.min_width_m)) });
                }
                if rt.min_area_m2 > 0.0 && a.r.area() < rt.min_area_m2 * 0.8 {
                    rep.warn(Issue { level: li, room: Some(a.id.clone()), ..issue("room_small", format!("{prefix}{} is {:.1} m²; the rule is at least {:.1} m²", a.label, a.r.area(), rt.min_area_m2)) });
                }
            }
            if a.kind == "corridor" {
                let need = if public { ir.public_corridor_width_m } else { ir.corridor_width_m };
                if a.r.min_side() + 0.05 < need {
                    rep.either(strict, Issue { level: li, room: Some(a.id.clone()), ..issue("corridor_narrow", format!("{prefix}corridor on level {} is {:.2} m wide; the rule is {:.2} m", lvl.index, a.r.min_side(), need)) });
                }
            }
        }
    }

    // ---- doors: on a wall of the rooms they join, wide enough for their kind
    for lvl in &p.levels {
        let ids: BTreeMap<&str, Rect> = lvl.rooms.iter().map(|r| (r.id.as_str(), r.r)).collect();
        for d in &lvl.doors {
            rep.count("doors", 1);
            let li = Some(lvl.index);
            for side in [&d.a, &d.b] {
                if side == "outside" {
                    continue;
                }
                let Some(r) = ids.get(side.as_str()) else {
                    rep.err(Issue { level: li, ..issue("door_room", format!("{prefix}a door on level {} leads to a room that does not exist ({side})", lvl.index)) });
                    continue;
                };
                if !door_on_wall(d, r, p.interior_wall_m.max(p.exterior_wall_m) + 0.05) {
                    rep.err(Issue { level: li, room: Some(side.clone()), ..issue("door_wall", format!("{prefix}a {} door on level {} is not in a wall of the room it opens", d.kind, lvl.index)) });
                }
            }
            if d.b == "outside" {
                let on_shell = match d.axis {
                    geom::Axis::X => d.at.abs() < 0.05 || (d.at - p.depth).abs() < 0.05,
                    geom::Axis::Z => d.at.abs() < 0.05 || (d.at - p.width).abs() < 0.05,
                };
                if !on_shell {
                    rep.err(Issue { level: li, ..issue("door_shell", format!("{prefix}an outside door on level {} is not in an outside wall", lvl.index)) });
                }
            }
            if d.open || d.kind == "opening" {
                if d.width < 0.6 {
                    rep.err(Issue { level: li, ..issue("opening_narrow", format!("{prefix}an opening on level {} is only {:.2} m wide", lvl.index, d.width)) });
                }
                continue;
            }
            if let Some(k) = ir.doors.get(&d.kind) {
                if d.width + 0.01 < k.width_m * if strict { 0.95 } else { 0.8 } {
                    rep.either(strict, Issue { level: li, ..issue("door_narrow", format!("{prefix}a {} door on level {} is {:.2} m wide; the rule is {:.2} m", d.kind, lvl.index, d.width, k.width_m)) });
                }
                if d.height + 0.01 < k.height_m.min(2.0) {
                    rep.either(strict, Issue { level: li, ..issue("door_low", format!("{prefix}a {} door on level {} is {:.2} m high; the rule is {:.2} m", d.kind, lvl.index, d.height, k.height_m)) });
                }
            } else {
                rep.warn(Issue { level: li, ..issue("door_kind", format!("{prefix}door kind '{}' has no rule in this era", d.kind)) });
            }
            if d.width < 0.55 {
                rep.err(Issue { level: li, ..issue("door_narrow", format!("{prefix}a door on level {} is only {:.2} m wide; nobody fits through", lvl.index, d.width)) });
            }
        }
    }

    // ---- a way in: every room is reachable from an outside door
    reachability(p, prefix, rep);

    // ---- stairs
    if p.floors > 1 && !p.is_unit {
        for f in 0..p.floors - 1 {
            if !p.stairs.iter().any(|s| s.from_level == f) {
                rep.err(issue("no_stair", format!("{prefix}nothing leads from level {f} to level {}", f + 1)));
            }
        }
    }
    let headroom = p.floor_height_m - SLAB_M;
    for s in &p.stairs {
        rep.count("stairs", 1);
        let li = Some(s.from_level);
        let rise = s.riser_m * s.risers as f32;
        if (rise - p.floor_height_m).abs() > 0.02 {
            rep.err(Issue { level: li, ..issue("stair_rise", format!("{prefix}stair from level {} rises {:.2} m but the storey is {:.2} m", s.from_level, rise, p.floor_height_m)) });
        }
        if s.kind != "ladder" {
            if s.riser_m > sr.max_riser_m + 0.003 {
                rep.err(Issue { level: li, ..issue("stair_riser", format!("{prefix}stair risers are {:.0} mm; the rule is at most {:.0} mm", s.riser_m * 1000.0, sr.max_riser_m * 1000.0)) });
            }
            if s.tread_m + 0.003 < sr.min_tread_m {
                rep.err(Issue { level: li, ..issue("stair_tread", format!("{prefix}stair treads are {:.0} mm; the rule is at least {:.0} mm", s.tread_m * 1000.0, sr.min_tread_m * 1000.0)) });
            }
            let stride = 2.0 * s.riser_m + s.tread_m;
            if stride < sr.stride_m[0] - 0.02 || stride > sr.stride_m[1] + 0.02 {
                rep.warn(Issue { level: li, ..issue("stair_stride", format!("{prefix}stair pace (2 risers + tread) is {:.0} mm, outside the comfortable {:.0}-{:.0} mm", stride * 1000.0, sr.stride_m[0] * 1000.0, sr.stride_m[1] * 1000.0)) });
            }
        }
        if s.width + 0.01 < sr.min_width_m {
            rep.err(Issue { level: li, ..issue("stair_width", format!("{prefix}stair is {:.2} m wide; the rule is at least {:.2} m", s.width, sr.min_width_m)) });
        }
        if headroom + 0.01 < sr.min_headroom_m.min(p.floor_height_m - SLAB_M + 1.0) && headroom < sr.min_headroom_m {
            rep.err(Issue { level: li, ..issue("stair_headroom", format!("{prefix}headroom over the stair is {:.2} m; the rule is {:.2} m", headroom, sr.min_headroom_m)) });
        }
        // flights: rise per flight, inside the slot
        for fl in &s.flights {
            if !s.slot_r.shrink(-TOL).contains(&fl.r) {
                rep.err(Issue { level: li, ..issue("flight_outside", format!("{prefix}a stair flight leaves its stairwell")) });
            }
            if s.kind != "ladder" && fl.y1 - fl.y0 > sr.max_flight_rise_m + 0.02 {
                rep.err(Issue { level: li, ..issue("flight_rise", format!("{prefix}one flight climbs {:.2} m without a landing; the rule is {:.2} m", fl.y1 - fl.y0, sr.max_flight_rise_m)) });
            }
        }
        // landings at least as deep as the rule and the stair is wide
        if s.kind != "ladder" {
            if s.landings.is_empty() {
                rep.err(Issue { level: li, ..issue("no_landing", format!("{prefix}stair from level {} has no landing", s.from_level)) });
            }
            for l in &s.landings {
                // a strip under one band only (where the shorter flight ends) is floor, not a landing
                if l.r.w() + 0.02 < s.slot_r.w() && l.r.d() + 0.02 < s.slot_r.d() {
                    continue;
                }
                let need = sr.min_landing_m.min(s.width);
                if l.r.min_side() + 0.02 < need {
                    rep.err(Issue { level: li, ..issue("landing_small", format!("{prefix}a stair landing is {:.2} m deep; it needs {:.2} m", l.r.min_side(), need)) });
                }
            }
        }
        // railings: a handrail from N risers, guards beside open drops
        let handrails: Vec<_> = s.railings.iter().filter(|r| r.kind == "handrail").collect();
        let guards: Vec<_> = s.railings.iter().filter(|r| r.kind == "guard").collect();
        let flight_risers = s.flights.iter().map(|f| f.risers).max().unwrap_or(s.risers);
        if s.kind != "ladder" && flight_risers >= sr.handrail_min_risers && handrails.is_empty() {
            rep.err(Issue { level: li, ..issue("no_handrail", format!("{prefix}stair from level {} has {} risers in a flight and no handrail", s.from_level, flight_risers)) });
        }
        for h in &handrails {
            if h.height < sr.handrail_height[0] - 0.01 || h.height > sr.handrail_height[1] + 0.01 {
                rep.err(Issue { level: li, ..issue("handrail_height", format!("{prefix}a handrail is {:.0} mm high; the rule is {:.0}-{:.0} mm", h.height * 1000.0, sr.handrail_height[0] * 1000.0, sr.handrail_height[1] * 1000.0)) });
            }
        }
        if s.width >= sr.both_sides_width_m && sr.both_sides_width_m > 0.0 && s.kind == "straight" && handrails.len() < 2 && flight_risers >= sr.handrail_min_risers {
            rep.either(strict, Issue { level: li, ..issue("handrail_sides", format!("{prefix}a {:.2} m stair needs handrails on both sides", s.width)) });
        }
        // a U stair always has an open inner side; a straight one has one if it is not walled both sides
        let drop = s.riser_m * flight_risers as f32;
        if drop >= sr.guard_drop_m && s.kind == "u" && guards.is_empty() {
            rep.err(Issue { level: li, ..issue("no_guard", format!("{prefix}the open side of the stair from level {} drops {:.2} m with no guard", s.from_level, drop)) });
        }
        for g in &guards {
            if g.height + 0.01 < sr.guard_height_m {
                rep.err(Issue { level: li, ..issue("guard_low", format!("{prefix}a guard is {:.0} mm high; the rule is {:.0} mm", g.height * 1000.0, sr.guard_height_m * 1000.0)) });
            }
        }
    }
    // floor voids above level 0 need a guard round their open edges on the upper level
    for lvl in p.levels.iter().skip(1) {
        for v in &lvl.void_r {
            let near = |r: &super::floorplan::Railing| {
                let hi = r.from[1].max(r.to[1]) - lvl.y;
                let lo = r.from[1].min(r.to[1]) - lvl.y;
                r.kind == "guard" && hi > 0.3 && lo < 2.5 && (v.shrink(-0.2).contains_pt(Vec2::new(r.from[0], r.from[2])) || v.shrink(-0.2).contains_pt(Vec2::new(r.to[0], r.to[2])))
            };
            let guarded = p.stairs.iter().filter(|s| s.to_level == lvl.index || s.from_level == lvl.index).any(|s| s.railings.iter().any(near))
                || lvl.railings.iter().any(|r| r.kind == "guard" && v.shrink(-0.2).contains_pt(Vec2::new(r.from[0], r.from[2])))
                // the upper part of a tall room has walls all round
                || lvl.rooms.iter().any(|r| super::civic::is_void(&r.kind) && r.r.shrink(-0.02).contains(v));
            if !guarded && p.floor_height_m >= sr.guard_drop_m {
                rep.err(Issue { level: Some(lvl.index), ..issue("void_guard", format!("{prefix}the stairwell opening on level {} has no guard", lvl.index)) });
            }
        }
    }

    // ---- windows and light
    for lvl in &p.levels {
        for room in &lvl.rooms {
            let li = Some(lvl.index);
            let Some(rt) = rs.rooms.get(&room.kind) else { continue };
            if room.outdoor || room.unit.is_some() {
                continue;
            }
            if rt.daylight && rt.window_ratio > 0.0 && ir.window_head_m > ir.window_sill_m + 0.2 {
                rep.count("windows", 1);
                let glass: f32 = lvl.windows.iter().filter(|w| w.room == room.id).map(|w| w.width * (w.head - w.sill)).sum();
                let need = rt.window_ratio * room.r.area();
                if glass + 0.05 < need * 0.5 {
                    rep.warn(Issue { level: li, room: Some(room.id.clone()), ..issue("dark_room", format!("{prefix}{} on level {} has {:.1} m² of window; {:.1} m² is usual", room.label, lvl.index, glass, need)) });
                }
            }
            if rt.lux > 0.0 && ir.lux_factor > 0.0 {
                rep.count("lighting", 1);
                let target = rt.lux * ir.lux_factor;
                if room.lux_planned + 1.0 < target * 0.8 {
                    rep.warn(Issue { level: li, room: Some(room.id.clone()), ..issue("dim_room", format!("{prefix}{} on level {} is lit to about {:.0} lux; {:.0} lux is the target", room.label, lvl.index, room.lux_planned, target)) });
                }
            }
        }
        for w in &lvl.windows {
            if w.sill < 0.0 || w.head > p.floor_height_m - SLAB_M + 0.01 {
                rep.err(Issue { level: Some(lvl.index), ..issue("window_size", format!("{prefix}a window on level {} does not fit the wall", lvl.index)) });
            }
        }
    }

    // ---- washrooms: enough WCs for the occupants
    if p.wcs_required > 0 {
        let wcs = p.levels.iter().flat_map(|l| l.items.iter()).filter(|i| WC_ITEMS.contains(&i.item.as_str())).count() as u32;
        rep.count("washrooms", 1);
        if wcs < p.wcs_required {
            rep.either(strict, issue("too_few_wcs", format!("{prefix}{} WC(s) for {} occupants; the fixture ratio asks for {}", wcs, p.occupants, p.wcs_required)));
        }
    }

    // ---- furniture: inside its room, not in each other, required items present, walkable
    for lvl in &p.levels {
        for room in &lvl.rooms {
            if room.unit.is_some() || matches!(room.kind.as_str(), "stair" | "lift") {
                continue;
            }
            let items: Vec<_> = lvl.items.iter().filter(|i| i.room == room.id).collect();
            let li = Some(lvl.index);
            if let Some(rt) = rs.rooms.get(&room.kind) {
                for f in rt.furniture.iter().filter(|f| f.required && (f.count >= 1.0 || f.per_m2 > 0.0)) {
                    let ok = items.iter().any(|i| i.item == f.item || fallbacks(&f.item).contains(&i.item.as_str()) || f.item == "wc_stall" && i.item == "wc_stall_accessible");
                    if !ok {
                        rep.err(Issue { level: li, room: Some(room.id.clone()), ..issue("missing_item", format!("{prefix}{} on level {} has no {}", room.label, lvl.index, f.item.replace('_', " "))) });
                    }
                }
            }
            // rugs lie under furniture, so they are left out of the overlap check
            let floor: Vec<_> = items.iter().filter(|i| i.mount_height == 0.0 && i.kind != "light" && !(i.kind == "decor" && i.height < 0.05)).collect();
            for (k, a) in floor.iter().enumerate() {
                rep.count("items", 1);
                if !room.r.shrink(-TOL).contains(&a.body) {
                    rep.err(Issue { level: li, room: Some(room.id.clone()), ..issue("item_outside", format!("{prefix}a {} pokes out of {}", a.item.replace('_', " "), room.label)) });
                }
                for b in &floor[k + 1..] {
                    if a.body.shrink(TOL).overlaps(&b.body.shrink(TOL)) {
                        rep.err(Issue { level: li, room: Some(room.id.clone()), ..issue("item_overlap", format!("{prefix}a {} and a {} overlap in {}", a.item.replace('_', " "), b.item.replace('_', " "), room.label)) });
                    }
                }
            }
            if room.outdoor || floor.is_empty() {
                continue;
            }
            let doors: Vec<_> = lvl.doors.iter().filter(|d| d.a == room.id || d.b == room.id).cloned().collect();
            if doors.is_empty() {
                continue;
            }
            let mut grid = Grid::new(room.r);
            for i in &floor {
                if i.kind != "decor" {
                    grid.block(&i.body, true);
                }
            }
            let r_main = (ir.main_path_m.min(doors.iter().map(|d| d.width).fold(f32::MAX, f32::min) - 0.05) * 0.5).max(0.2);
            let r_acc = (ir.access_path_m * 0.5).max(0.2);
            let zones: Vec<Rect> = floor.iter().filter(|i| i.kind != "decor").map(|i| super::floorplan::access_zone(i)).collect();
            rep.count("walkability", 1);
            // a 10 cm grid quantises; allow one cell of slack on the path radius
            let slack = grid.res();
            if !grid.walkable(&doors, room.r, (r_main - slack).max(0.15), (r_acc - slack).max(0.15), zones) {
                rep.err(Issue { level: li, room: Some(room.id.clone()), ..issue("not_walkable", format!("{prefix}furniture in {} on level {} blocks the way between doors or to an item", room.label, lvl.index)) });
            }
        }
    }

    // ---- units (flats, hotel rooms): their own plan, checked the same way
    for lvl in &p.levels {
        for room in &lvl.rooms {
            if let Some(u) = &room.unit {
                rep.count("units", 1);
                if (u.plan.width - room.r.w()).abs() > 0.05 && (u.plan.width - room.r.d()).abs() > 0.05 {
                    rep.err(Issue { level: Some(lvl.index), room: Some(room.id.clone()), ..issue("unit_fit", format!("{prefix}the plan of {} does not fit its room", room.label)) });
                }
                check_building(&u.plan, rs, &format!("{prefix}{} (level {}): ", room.label, lvl.index), rep);
            }
        }
    }
}

fn door_on_wall(d: &super::floorplan::Door, r: &Rect, tol: f32) -> bool {
    let h = d.width * 0.5;
    match d.axis {
        geom::Axis::X => ((d.at - r.z0).abs() <= tol || (d.at - r.z1).abs() <= tol) && d.centre - h >= r.x0 - tol && d.centre + h <= r.x1 + tol,
        geom::Axis::Z => ((d.at - r.x0).abs() <= tol || (d.at - r.x1).abs() <= tol) && d.centre - h >= r.z0 - tol && d.centre + h <= r.z1 + tol,
    }
}

/// Every room on every level can be reached from outside through doors and stairs.
fn reachability(p: &BuildingPlan, prefix: &str, rep: &mut Report) {
    // nodes: (level, room id)
    let mut adj: BTreeMap<(u32, String), Vec<(u32, String)>> = BTreeMap::new();
    let mut starts = vec![];
    for lvl in &p.levels {
        for r in &lvl.rooms {
            adj.entry((lvl.index, r.id.clone())).or_default();
        }
        for d in &lvl.doors {
            let a = (lvl.index, d.a.clone());
            if d.b == "outside" {
                starts.push(a);
                continue;
            }
            let b = (lvl.index, d.b.clone());
            adj.entry(a.clone()).or_default().push(b.clone());
            adj.entry(b).or_default().push(a);
        }
        // outdoor rooms (courtyards) open to the rooms round them through their doors only
    }
    // stairs and lifts join the stacked rooms of consecutive levels
    for s in &p.stairs {
        let find = |li: u32| p.levels.get(li as usize).and_then(|l| l.rooms.iter().find(|r| r.kind == "stair" && r.r.overlaps(&s.slot_r.shrink(0.05))).map(|r| (li, r.id.clone())));
        if let (Some(a), Some(b)) = (find(s.from_level), find(s.to_level)) {
            adj.entry(a.clone()).or_default().push(b.clone());
            adj.entry(b).or_default().push(a);
        }
    }
    for w in p.levels.windows(2) {
        for a in w[0].rooms.iter().filter(|r| r.kind == "lift") {
            if let Some(b) = w[1].rooms.iter().find(|r| r.kind == "lift" && r.r.shrink(0.05).overlaps(&a.r.shrink(0.05))) {
                adj.entry((w[0].index, a.id.clone())).or_default().push((w[1].index, b.id.clone()));
                adj.entry((w[1].index, b.id.clone())).or_default().push((w[0].index, a.id.clone()));
            }
        }
    }
    if starts.is_empty() {
        rep.err(issue("no_entrance", format!("{prefix}the building has no way in")));
        return;
    }
    let mut seen: BTreeSet<(u32, String)> = starts.iter().cloned().collect();
    let mut q: VecDeque<(u32, String)> = starts.into_iter().collect();
    while let Some(n) = q.pop_front() {
        if let Some(v) = adj.get(&n) {
            for m in v {
                if seen.insert(m.clone()) {
                    q.push_back(m.clone());
                }
            }
        }
    }
    for lvl in &p.levels {
        for r in lvl.rooms.iter().filter(|r| !super::civic::is_void(&r.kind)) {
            rep.count("reachable", 1);
            if !seen.contains(&(lvl.index, r.id.clone())) {
                rep.err(Issue { level: Some(lvl.index), room: Some(r.id.clone()), ..issue("unreachable", format!("{prefix}{} on level {} cannot be reached from the entrance", r.label, lvl.index)) });
            }
        }
    }
}

// ------------------------------------------------------------------ settlements

/// Check a settlement: buildings clear of roads, walls and each other, on
/// ground they can stand on and above floods, reachable from a road; roads
/// within their grade, bridged over water, with signed bends; water in reach.
pub fn settlement(p: &SettlementPlan, rs: &RuleSet, g: &dyn Ground) -> Report {
    let mut rep = Report::default();
    let wl = g.water_level();
    let roads: Vec<(usize, Vec<Vec2>, f32)> = p.roads.iter().map(|r| (r.id, r.xz(), r.width_m)).collect();

    // ---- buildings
    for (i, b) in p.buildings.iter().enumerate() {
        rep.count("buildings", 1);
        let bi = Some(b.id);
        let o = b.obb;
        let shrunk = Obb { c: o.c, half: (o.half - Vec2::splat(0.1)).max(Vec2::splat(0.05)), angle: o.angle };
        for (rid, pts, w) in &roads {
            if geom::dist_point_poly(o.c, pts).0 > o.half.length() + w * 0.5 + 1.0 {
                continue;
            }
            if pts.windows(2).any(|s| shrunk.hits_segment(s[0], s[1], w * 0.5)) {
                rep.err(Issue { building: bi, road: None, ..issue("on_road", format!("{} #{} stands on road {}", b.label, b.id, rid)) });
                break;
            }
        }
        for o2 in &p.buildings[i + 1..] {
            let touch_ok = b.party_wall && o2.party_wall;
            let a1 = if touch_ok { shrunk } else { o };
            let b1 = if touch_ok { Obb { c: o2.obb.c, half: (o2.obb.half - Vec2::splat(0.1)).max(Vec2::splat(0.05)), angle: o2.obb.angle } } else { o2.obb };
            if a1.overlaps(&b1) {
                rep.err(Issue { building: Some(o2.id), ..issue("overlap", format!("{} #{} overlaps {} #{}", o2.label, o2.id, b.label, b.id)) });
            }
        }
        for s in &p.squares {
            if shrunk.overlaps(&s.obb) {
                rep.err(Issue { building: bi, ..issue("on_square", format!("{} #{} stands in the {}", b.label, b.id, s.kind.replace('_', " "))) });
            }
        }
        for w in &p.walls {
            let pts: Vec<Vec2> = w.points.iter().map(|q| Vec2::from(*q)).collect();
            let closed: Vec<Vec2> = pts.iter().copied().chain(pts.first().copied()).collect();
            if closed.windows(2).any(|s| shrunk.hits_segment(s[0], s[1], w.thickness_m * 0.5)) {
                rep.err(Issue { building: bi, ..issue("on_wall", format!("{} #{} stands on the town wall", b.label, b.id)) });
            }
        }
        // ground: relief under the footprint and floods
        let (lo, hi, wet) = super::settlement::footprint_ground(g, &o);
        let relief = hi - lo;
        let allowed = super::settlement::allowed_relief(rs, o.half.x * 2.0, o.half.y * 2.0);
        if relief > allowed * 1.05 + 0.1 && !b.landmark && !b.stilts {
            rep.err(Issue { building: bi, ..issue("too_steep", format!("{} #{} sits on {:.1} m of slope; {:.1} m is the most for its size", b.label, b.id, relief, allowed)) });
        }
        if (wet || lo < wl + rs.site.flood_freeboard_m) && !b.stilts {
            rep.err(Issue { building: bi, ..issue("flood", format!("{} #{} would flood (ground {:.1} m, water {:.1} m)", b.label, b.id, lo, wl)) });
        }
        if b.floor_y + 0.01 < b.pad.unwrap_or(hi) {
            rep.err(Issue { building: bi, ..issue("buried", format!("{} #{} has its floor below the ground", b.label, b.id)) });
        }
        if b.stilts && b.floor_y < wl + rs.site.flood_freeboard_m {
            rep.err(Issue { building: bi, ..issue("flood", format!("{} #{} on stilts is below the flood line", b.label, b.id)) });
        }
        // access: a door within reach of a road or path
        if !roads.is_empty() {
            let door = Vec2::from(b.door);
            let d = roads.iter().map(|(_, pts, w)| geom::dist_point_poly(door, pts).0 - w * 0.5).fold(f32::MAX, f32::min);
            let reach = if b.category == "agricultural" || b.plot.is_none() { 250.0 } else { 60.0 };
            if d > reach {
                rep.warn(Issue { building: bi, ..issue("far_from_road", format!("{} #{} is {:.0} m from the nearest road", b.label, b.id, d)) });
            }
        }
    }

    // ---- roads
    for r in &p.roads {
        rep.count("roads", 1);
        let ri = Some(r.id);
        if r.points.len() < 2 {
            rep.err(Issue { road: ri, ..issue("road_short", format!("road {} has no length", r.id)) });
            continue;
        }
        let limit = r.max_grade_pct.max(1.0);
        if r.steepest_pct > limit * 1.1 + 0.5 {
            rep.err(Issue { road: ri, ..issue("road_grade", format!("{} {} climbs at {:.1} %; its class allows {:.1} %", r.label, r.id, r.steepest_pct, limit)) });
        }
        // over water only on a bridge or a ford
        let pts = &r.points;
        let mut s = 0.0;
        for k in 0..pts.len() {
            if k > 0 {
                s += Vec2::new(pts[k][0] - pts[k - 1][0], pts[k][2] - pts[k - 1][2]).length();
            }
            if g.is_water(pts[k][0], pts[k][2]) {
                let covered = r.structures.iter().any(|st| matches!(st.kind.as_str(), "bridge" | "ford") && s >= st.from_m - 6.0 && s <= st.to_m + 6.0);
                let deck_ok = pts[k][1] >= wl + 0.5;
                if !covered && !deck_ok {
                    rep.err(Issue { road: ri, ..issue("road_in_water", format!("{} {} runs into water {:.0} m along without a bridge", r.label, r.id, s)) });
                    break;
                }
            }
        }
        // bends tighter than the design radius carry an advisory speed
        if let Some(rc) = rs.roads.classes.get(&r.class) {
            let rmin = rc.min_radius_m();
            for b in &r.bends {
                rep.count("bends", 1);
                if b.radius_m < rmin * 0.95 - 0.5 && b.speed_kmh + 0.5 >= r.design_speed_kmh && !b.hairpin {
                    rep.err(Issue { road: ri, ..issue("bend_unsigned", format!("{} {} has a {:.0} m bend at {:.0} m with no advisory speed (design radius {:.0} m)", r.label, r.id, b.radius_m, b.at_m, rmin)) });
                }
                if b.hairpin && !rs.roads.alignments.get(&rc.alignment).map(|a| a.switchbacks).unwrap_or(true) {
                    rep.warn(Issue { road: ri, ..issue("hairpin", format!("{} {} has a hairpin where its alignment does not use switchbacks", r.label, r.id)) });
                }
            }
        }
    }

    // ---- water within walking distance of homes
    let s = &rs.services;
    if s.water_walk_m > 0.0 {
        let points: Vec<Vec2> = p.features.iter().filter(|f| matches!(f.kind.as_str(), "well" | "fountain" | "standpipe" | "pump" | "cistern")).map(|f| Vec2::new(f.pos[0], f.pos[2])).collect();
        let mut far = 0;
        let homes: Vec<_> = p.buildings.iter().filter(|b| b.households > 0).collect();
        for h in &homes {
            let d = Vec2::from(h.door);
            if !points.iter().any(|q| q.distance(d) <= s.water_walk_m * 1.05) {
                far += 1;
            }
        }
        rep.count("water_walk", homes.len() as u32);
        if far > 0 {
            rep.warn(issue("water_far", format!("{far} of {} homes are more than {:.0} m from a water point", homes.len(), s.water_walk_m)));
        }
    }
    // ---- housing for the people
    let housed: u32 = p.buildings.iter().map(|b| b.households).sum();
    if p.households > 0 && (housed as f32) < p.households as f32 * 0.6 {
        rep.warn(issue("underhoused", format!("homes for {housed} of {} households were placed", p.households)));
    }
    rep.done()
}
