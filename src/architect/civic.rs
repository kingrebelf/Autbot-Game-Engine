//! Floor plans of public buildings: police and fire stations, hospitals, schools, courts, works and the like.
//!
//! These are planned from rules/architect/civic.json as an architect would brief them: departments with a zone
//! (public, staff or secure), made of rooms and of suites (a courtroom with its jury room, an operating theatre with
//! its scrub and recovery rooms) whose inner layout is part of the rules.
//!
//! The frame is a spine from the entrance hall to the back, crossed by one to four corridors ("ribs") that run the
//! width of the building. Rooms stand in rows along the ribs; between two ribs a room may take the whole depth and
//! open to both, which is how a courtroom keeps the public on one side and the judge on the other. Tall or heavy
//! spaces (engine bays, sports halls, turbine halls) take an end of the building. The half of a rib on one side of
//! the spine is a wing: a department gets a wing of its own where it can, behind a locked door if it is not public.
//!
//! The result is an ordinary `BuildingPlan`: the checks, the drawing, streaming and navigation are the shared ones.

use super::floorplan::{room_type, stair_spec, BuildingPlan, Ctx, Door, Input, Item, Level, Room, Window, MAX_PLANNED_FLOORS, SLAB_M};
use super::geom::{r3, Axis, Edge, Rect, Rng};
use super::rules::{fixture_ratio, RuleSet};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

pub(super) const RULES: &str = include_str!("../../rules/architect/civic.json");

/// All of civic.json.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Book {
    pub buildings: BTreeMap<String, Brief>,
    pub suites: BTreeMap<String, Suite>,
    /// Where the pieces of a room stand, by room kind.
    pub sets: BTreeMap<String, Vec<Piece>>,
    /// From which technology level a room, suite or piece exists, and until which (0 = still).
    pub tech: BTreeMap<String, [f32; 2]>,
    /// The room table itself is read by the rules; here only how each room is finished.
    pub rooms: BTreeMap<String, Look>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Look {
    /// grand | court | carpet | library | kids | lab | theatre | cell | heavy | plant | gallery | gym | wet | stand
    pub look: String,
}

/// What one kind of building is made of.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Brief {
    /// Depth of the rows of rooms along the front and the back.
    pub row_m: f32,
    /// Deepest block between two corridors.
    pub block_m: f32,
    pub corridor_m: f32,
    pub spine_m: f32,
    /// The entrance hall and its least and usual width.
    pub lobby: String,
    pub lobby_m: [f32; 2],
    /// Rooms over the entrance hall.
    pub upper: Vec<String>,
    pub ends: Vec<End>,
    pub departments: Vec<Dept>,
    /// What spare lengths of corridor are filled with.
    pub filler: Vec<String>,
    /// The part with rooms, where that is not the whole building (the main stand of a stadium).
    pub area_m2: Option<[f32; 2]>,
    pub aspect: Option<[f32; 2]>,
    pub floors: Option<[u32; 2]>,
    pub floor_height_m: Option<f32>,
}

impl Default for Brief {
    fn default() -> Self {
        Brief { row_m: 6.0, block_m: 14.0, corridor_m: 1.9, spine_m: 2.6, lobby: "lobby".into(), lobby_m: [4.5, 8.0], upper: vec!["waiting".into()], ends: vec![], departments: vec![], filler: vec!["office".into(), "storage".into()], area_m2: None, aspect: None, floors: None, floor_height_m: None }
    }
}

/// A space that takes a whole end of the building.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct End {
    pub suite: String,
    pub dept: String,
    pub zone: String,
    /// Rises through the storey above.
    pub tall: bool,
    pub must: bool,
    pub eras: Option<[u8; 2]>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Dept {
    pub name: String,
    /// public | staff | secure
    pub zone: String,
    /// ground | upper | top | every | "" (wherever there is room)
    pub floor: String,
    pub eras: Option<[u8; 2]>,
    pub rooms: Vec<Want>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Want {
    pub room: String,
    pub suite: String,
    pub count: [u32; 2],
    /// How keenly spare space goes to more of these.
    pub more: f32,
    pub must: bool,
    pub chance: f32,
    pub eras: Option<[u8; 2]>,
    /// The room to have in place of a suite there is no space for.
    pub instead: String,
}

impl Default for Want {
    fn default() -> Self {
        Want { room: String::new(), suite: String::new(), count: [1, 1], more: 0.0, must: false, chance: 1.0, eras: None, instead: String::new() }
    }
}

/// Rooms planned together. `w` is the length along the corridor (least, usual, most), `d` the depth from it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Suite {
    pub w: [f32; 3],
    pub d: [f32; 2],
    /// Takes the block between two corridors and opens to both.
    pub through: bool,
    pub daylight: bool,
    /// The layouts it can have; one is drawn.
    pub layouts: Vec<Layout>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub cut: Cut,
    /// [room, room or "corridor", "far" (the corridor behind) or "out", door kind]. A room without a door gets one.
    pub doors: Vec<[String; 3]>,
}

/// A rectangle cut into parts: `along` the corridor or `deep` away from it, a part of `m` metres or `k` shares of what
/// is left; `each` repeats one room as often as it fits.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Cut {
    pub room: String,
    pub m: f32,
    pub k: f32,
    pub along: Vec<Cut>,
    pub deep: Vec<Cut>,
    pub each: f32,
}

/// A piece of furniture with its place in the room. The room is seen from its main door: `x` runs along the door's
/// wall and `y` from that wall to the far one, both 0 to 1 over the free length, moved by `dx`, `dy` metres.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Piece {
    pub item: String,
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
    /// door | far | left | right: where its front faces
    pub face: String,
    /// As many as fit from here, up to this many along x and y, `step` metres apart.
    pub n: [u32; 2],
    pub step: [f32; 2],
    pub must: bool,
    pub eras: Option<[u8; 2]>,
    pub chance: f32,
    /// Only in rooms with this much floor.
    pub from_m2: f32,
    /// Only if there is none of these in the room yet: another place to try.
    pub alt: bool,
    /// Only if the piece above it, and any other such piece between them, found no place.
    pub instead: bool,
}

impl Default for Piece {
    fn default() -> Self {
        Piece { item: String::new(), x: 0.5, y: 0.5, dx: 0.0, dy: 0.0, face: "door".into(), n: [1, 1], step: [0.0, 0.0], must: false, eras: None, chance: 1.0, from_m2: 0.0, alt: false, instead: false }
    }
}

pub fn book() -> &'static Book {
    static B: OnceLock<Book> = OnceLock::new();
    B.get_or_init(|| {
        let text = super::read_override("civic.json", RULES);
        serde_json::from_str(&text).unwrap_or_else(|e| {
            log::error!("rules/architect/civic.json: {e}; public buildings use the plain planner");
            Book::default()
        })
    })
}

fn in_era(r: &Option<[u8; 2]>, e: u8) -> bool {
    r.is_none_or(|[a, b]| (a..=b).contains(&e))
}

/// Is this a building the book knows, one that gets departments, signs and a name?
pub fn has(building: &str) -> bool {
    book().buildings.contains_key(building)
}

/// Does a room, suite or piece exist at a level of technology?
pub fn exists(what: &str, tech: f32) -> bool {
    book().tech.get(what).is_none_or(|[a, b]| tech >= *a && (*b == 0.0 || tech < *b))
}

/// The upper part of a room that rises through two storeys.
pub fn is_void(kind: &str) -> bool {
    kind.starts_with("void_")
}

/// How a room of a public building is finished ("" = plain offices and corridors); None for any other building.
pub fn look_of(building: &str, kind: &str) -> Option<&'static str> {
    let b = book();
    b.buildings.contains_key(building).then(|| b.rooms.get(kind.trim_start_matches("void_")).map_or("", |r| r.look.as_str()))
}

/// Plan a building that has a brief; None if it has none (or cannot follow it here), for the plain planner.
pub fn plan_building(rs: &RuleSet, inp: &Input) -> Option<BuildingPlan> {
    let brief = book().buildings.get(&inp.building)?;
    let bt = rs.buildings.get(&inp.building)?;
    let e = super::furniture::era_index(&rs.era);
    if !(3..=7).contains(&e) {
        return None;
    }
    let debug = cfg!(debug_assertions) && std::env::var("ARCH_DEBUG").is_ok();
    let mut grow = 1.0;
    // a missing chair is no reason to throw a hospital away: of the plans that are sound the most complete one wins
    let mut best: Option<(u32, BuildingPlan)> = None;
    for attempt in 0..14u32 {
        let mut cx = Ctx::new(rs, bt, inp.seed.wrapping_add(attempt as u64 * 7919), if attempt < 8 { 3 } else { 6 }, inp.width.is_some() && inp.depth.is_some());
        match lay_out(&mut cx, brief, inp, e, grow, attempt) {
            Ok(p) => {
                let rep = super::validate::building(&p, rs);
                let soft = |c: &str| matches!(c, "missing_item" | "too_few_wcs" | "door_narrow");
                if debug {
                    eprintln!("{} attempt {attempt}: {}", inp.building, rep.errors.iter().take(4).map(|x| x.message.clone()).collect::<Vec<_>>().join("; "));
                }
                if rep.errors.iter().all(|x| soft(&x.code)) {
                    let n = rep.errors.len() as u32;
                    if best.as_ref().is_none_or(|b| n < b.0) {
                        best = Some((n, p));
                    }
                }
            }
            Err(m) => {
                if debug {
                    eprintln!("{} attempt {attempt}: {m}", inp.building);
                }
                grow = (grow * 1.07f32).min(2.0);
            }
        }
        if best.as_ref().is_some_and(|b| b.0 == 0 || attempt >= 2) {
            break;
        }
    }
    best.map(|(_, mut p)| {
        p.name = super::names::company(&inp.building, inp.seed, &super::names::Place::of(rs, "")).name;
        p.year = rs.year;
        p.technology = rs.technology;
        p
    })
}

// ------------------------------------------------------------------ the frame

/// A stretch of rooms along one side of a rib.
#[derive(Clone, Debug)]
struct Row {
    r: Rect,
    /// The rib lies on the row's low-z side.
    rib_low: bool,
    rib: usize,
    side: usize,
    light: bool,
    put: Vec<Unit>,
}

impl Row {
    fn depth(&self) -> f32 {
        self.r.d()
    }
    fn least(&self, wi: f32) -> f32 {
        self.put.iter().map(|u| u.least(self.depth()) + wi).sum::<f32>() - wi
    }
    fn usual(&self, wi: f32) -> f32 {
        self.put.iter().map(|u| u.usual(self.depth()) + wi).sum::<f32>() - wi
    }
}

/// One room or suite to place.
#[derive(Clone, Debug)]
struct Unit {
    room: String,
    suite: String,
    dept: usize,
    zone: u8,
    min_w: f32,
    /// Suites: their usual length. Rooms: 0.
    len: f32,
    area: f32,
    min_area: f32,
    d: [f32; 2],
    light: bool,
    must: bool,
    through: bool,
    stalls: Option<u32>,
    instead: String,
}

impl Unit {
    fn least(&self, depth: f32) -> f32 {
        if self.len > 0.0 { self.min_w } else { self.min_w.max(self.min_area / depth) }
    }
    fn usual(&self, depth: f32) -> f32 {
        if self.len > 0.0 { self.len } else { self.min_w.max(self.area / depth).max(if self.area >= 9.0 { depth * 0.42 } else { 0.0 }) }
    }
}

const ZONES: [&str; 3] = ["public", "staff", "secure"];

fn zone_no(z: &str) -> u8 {
    ZONES.iter().position(|k| *k == z).unwrap_or(1) as u8
}

fn unit_of(rs: &RuleSet, w: &Want, dept: usize, zone: u8) -> Option<Unit> {
    if !w.suite.is_empty() {
        let s = book().suites.get(&w.suite)?;
        return Some(Unit { room: String::new(), suite: w.suite.clone(), dept, zone, min_w: s.w[0], len: s.w[1], area: 0.0, min_area: 0.0, d: s.d, light: s.daylight, must: w.must, through: s.through, stalls: None, instead: w.instead.clone() });
    }
    let rt = rs.rooms.get(&w.room)?;
    // (rooms here are as deep as their row: long and narrow, a room of a home needs more width for its fittings)
    let min_w = rt.min_width_m.max(match w.room.as_str() {
        "wc" => 1.3,
        "accessible_wc" => 2.35,
        "laundry" => 2.3,
        _ => 0.0,
    });
    Some(Unit { room: w.room.clone(), suite: String::new(), dept, zone, min_w, len: 0.0, area: rt.target_area_m2, min_area: rt.min_area_m2, d: [(rt.min_width_m * 0.9).max(2.0), 99.0], light: rt.daylight, must: w.must, through: false, stalls: None, instead: String::new() })
}

/// What a storey is made of before its rooms are placed.
struct Frame {
    /// Inner extent per level (the ends of the ground floor may be taken).
    x: Vec<[f32; 2]>,
    ribs: Vec<[f32; 2]>,
    spine: Rect,
    lobby: Rect,
    /// (kind, rect) of stairs and lifts, on every level.
    fixed: Vec<(&'static str, Rect)>,
    front: [f32; 2],
    back: [f32; 2],
}

fn lay_out(cx: &mut Ctx, br: &Brief, inp: &Input, e: u8, grow: f32, attempt: u32) -> Result<BuildingPlan, String> {
    let rs = cx.rs;
    let bt = cx.bt;
    let ir = &rs.interior;
    let (t, wi) = (ir.exterior_wall_m, ir.interior_wall_m);
    let fh = br.floor_height_m.unwrap_or(bt.floor_height_m).max(ir.ceiling_height_m + SLAB_M);
    let storeys = br.floors.unwrap_or(bt.floors);
    let mut floors = inp.floors.unwrap_or_else(|| cx.rng.int(storeys[0] as i64, storeys[1].max(storeys[0]) as i64) as u32).max(1);
    let mut notes = vec![];
    if floors > 1 && fh > 2.0 * ir.stairs.max_flight_rise_m {
        floors = 1;
    }
    if floors > MAX_PLANNED_FLOORS {
        notes.push(format!("{floors} storeys: levels 0 to {} are planned; the storeys above repeat the typical upper floor.", MAX_PLANNED_FLOORS - 1));
        floors = MAX_PLANNED_FLOORS;
    }
    let depts: Vec<&Dept> = br.departments.iter().filter(|d| in_era(&d.eras, e)).collect();
    // ---- the brief: what must be there, and what may fill the rest
    let mut wants: Vec<(usize, Unit, u32)> = vec![];
    let mut more: Vec<(f32, Unit, u32)> = vec![];
    for (di, d) in depts.iter().enumerate() {
        for w in d.rooms.iter().filter(|w| in_era(&w.eras, e) && exists(&w.room, rs.technology) && exists(&w.suite, rs.technology)) {
            let Some(u) = unit_of(rs, w, di, zone_no(&d.zone)) else { return Err(format!("civic.json: no room or suite '{}{}'", w.room, w.suite)) };
            if w.more > 0.0 {
                more.push((w.more, Unit { must: false, ..u.clone() }, 0));
            }
            if w.chance < 1.0 && !cx.rng.chance(w.chance) {
                continue;
            }
            let n = cx.rng.int(w.count[0] as i64, w.count[1].max(w.count[0]) as i64) as u32;
            for i in 0..n {
                // only the first of a kind has to be there
                wants.push((di, Unit { must: u.must && i < w.count[0], ..u.clone() }, i));
            }
        }
    }
    let area_of = |u: &Unit| if u.len > 0.0 { u.len * (u.d[0] + u.d[1].min(u.d[0] * 1.5)) * 0.5 } else { u.area };
    let ends: Vec<&End> = br.ends.iter().filter(|x| in_era(&x.eras, e) && exists(&x.suite, rs.technology)).collect();
    // ---- footprint
    let (w, d) = match (inp.width, inp.depth) {
        (Some(w), Some(d)) => (w, d),
        _ => {
            let range = br.area_m2.unwrap_or(bt.area_m2);
            let need: f32 = wants.iter().map(|w| area_of(&w.1)).sum::<f32>() * 1.55 + 40.0;
            let end: f32 = ends.iter().filter_map(|x| book().suites.get(&x.suite)).map(|s| s.w[1] * s.d[0]).sum();
            let per = (need / floors as f32 + end).clamp(range[0], range[1].max(range[0])) * grow;
            let w = (per * cx.rng.range(br.aspect.unwrap_or(bt.aspect)).clamp(0.3, 4.0)).sqrt();
            (w, per / w)
        }
    };
    let public = true;
    let mut stairs = ir.stairs.clone();
    stairs.min_width_m = stairs.min_width_m.max(1.1);
    let spec = stair_spec(&stairs, fh, public, floors);
    let frame = frame(cx, br, &ends, w, d, floors, &spec, attempt)?;
    let (fr, end_rects) = frame;
    let nb = fr.ribs.len();
    // ---- people and washrooms
    let gross = w * d * floors as f32;
    let occupants = if br.area_m2.is_some() { (gross / 8.0) as u32 } else if bt.m2_per_occupant > 0.0 { (gross * 0.55 / bt.m2_per_occupant).ceil() as u32 } else { 10 };
    let mut per_floor_wc = 0;
    let (per_wc, _) = fixture_ratio(&bt.occupancy);
    if per_wc > 0.0 && rs.services.sanitation == "sewer" {
        per_floor_wc = ((occupants as f32 / per_wc / floors as f32).ceil() as u32).clamp(1, 10);
    }
    let mut plan = BuildingPlan {
        name: String::new(), year: 0, technology: 0.0, building: inp.building.clone(), label: bt.label.clone(), plan: "civic".into(), width: r3(w), depth: r3(d), floors, floor_height_m: fh, exterior_wall_m: t, interior_wall_m: wi, occupants, bedrooms: 0, wcs_required: 0,
        levels: (0..floors).map(|i| Level { index: i, y: r3(i as f32 * fh), rooms: vec![], doors: vec![], windows: vec![], items: vec![], railings: vec![], voids: vec![], void_r: vec![] }).collect(),
        stairs: vec![], notes, is_unit: false, tier: inp.tier.clone(), seed: inp.seed, is_public: true,
    };
    // ---- rows of every level
    let mut rows: Vec<Vec<Row>> = (0..floors as usize).map(|l| rows_of(&fr, l, wi)).collect();
    // ---- washrooms on every floor, near the spine
    let public_dept = depts.iter().position(|d| d.zone == "public").unwrap_or(0);
    let mut wet: Vec<Unit> = vec![];
    let room_unit = |k: &str, area: f32| -> Option<Unit> {
        let u = unit_of(rs, &Want { room: k.into(), ..Default::default() }, public_dept, 0)?;
        Some(if area > 0.0 { Unit { area, min_area: area * 0.8, ..u } } else { u })
    };
    if per_floor_wc > ir.separate_washrooms_from_wc {
        let stalls = per_floor_wc.div_ceil(2).min(5);
        for _ in 0..2 {
            wet.extend(room_unit("washroom", (stalls as f32 * 3.4 + 9.5).max(13.5)).map(|u| Unit { stalls: Some(stalls), min_w: 3.6, must: true, ..u }));
        }
        if ir.accessible {
            wet.extend(room_unit("accessible_wc", 0.0).map(|u| Unit { must: true, ..u }));
        }
    } else {
        for _ in 0..per_floor_wc {
            wet.extend(room_unit(if ir.accessible { "accessible_wc" } else { "wc" }, 0.0).map(|u| Unit { must: true, ..u }));
        }
    }
    let wcs = wet.iter().map(|u| u.stalls.unwrap_or(1)).sum::<u32>() * floors;
    plan.wcs_required = wcs;
    // ---- rooms to levels, then wings, then rows
    let mut home: BTreeMap<(usize, usize), usize> = BTreeMap::new(); // (level, dept) -> wing
    let mut throughs: Vec<(usize, Unit, f32, f32, usize, usize)> = vec![]; // level, unit, x0, x1, block, side
    let mut order: Vec<(usize, Unit, u32)> = vec![];
    for l in 0..floors {
        for u in &wet {
            order.push((l as usize, u.clone(), 0));
        }
    }
    let mut used = vec![0.0f32; floors as usize];
    let mut rest: Vec<(usize, Unit, u32)> = vec![];
    for (di, u, i) in wants {
        match depts[di].floor.as_str() {
            "every" => order.extend((0..floors as usize).map(|l| (l, u.clone(), i))),
            _ => rest.push((di, u, i)),
        }
    }
    // the needed ones first, and the ones that take a block before all
    rest.sort_by_key(|(_, u, i)| (!u.through, !u.must, *i > 0));
    let caps: Vec<f32> = rows.iter().map(|v| v.iter().map(|r| r.r.w() * r.depth()).sum::<f32>()).collect();
    for (l, u, _) in &order {
        used[*l] += area_of(u);
    }
    let last = floors as usize - 1;
    for (di, u, _) in rest {
        let mut pick: Vec<usize> = match depts[di].floor.as_str() {
            "ground" => vec![0],
            "upper" if floors > 1 => (1..=last).collect(),
            "top" => vec![last],
            _ => (0..=last).collect(),
        };
        // a department stays on the floor it started on while there is room
        pick.sort_by(|a, b| {
            let s = |l: usize| used[l] / caps[l].max(1.0) - if order.iter().any(|o| o.0 == l && o.1.dept == di) && used[l] < caps[l] * 0.85 { 0.7 } else { 0.0 };
            s(*a).total_cmp(&s(*b))
        });
        let l = pick.iter().copied().find(|l| used[*l] + area_of(&u) < caps[*l] * 1.02).or(if u.must { pick.first().copied().or(Some(0)) } else { (0..=last).filter(|l| depts[di].floor.is_empty() && used[*l] < caps[*l]).min_by(|a, b| used[*a].total_cmp(&used[*b])) });
        match l {
            Some(l) => {
                used[l] += area_of(&u);
                order.push((l, u, 0));
            }
            None => plan.notes.push(format!("No room for another {}.", name_of(rs, &u))),
        }
    }
    // blocks taken whole, from the outside in
    let mut swapped = vec![];
    for (l, u, _) in order.iter().filter(|o| o.1.through) {
        let mut best: Option<(f32, usize, usize)> = None;
        for b in 0..nb.saturating_sub(1) {
            let depth = fr.ribs[b + 1][0] - fr.ribs[b][1] - 2.0 * wi;
            if depth + 1e-3 < u.d[0] || depth > u.d[1] {
                continue;
            }
            for side in 0..2 {
                let free = block_free(&rows[*l], b, side);
                if free + 1e-3 >= u.min_w && best.is_none_or(|q| free > q.0) {
                    best = Some((free, b, side));
                }
            }
        }
        match best {
            Some((free, b, side)) => {
                let len = u.len.min(free);
                let len = if free - len < 3.4 { free.min(book().suites.get(&u.suite).map_or(len, |s| s.w[2])) } else { len };
                let x = take_block(&mut rows[*l], b, side, len, wi);
                throughs.push((*l, u.clone(), x[0], x[1], b, side));
            }
            None if !u.instead.is_empty() && (attempt >= 1 || !u.must) => {
                let w = Want { room: u.instead.clone(), must: u.must, ..Default::default() };
                swapped.extend(unit_of(rs, &w, u.dept, u.zone).map(|u| (*l, u, 0)));
            }
            None if u.must => return Err(format!("no block for a {}", name_of(rs, u))),
            None => {}
        }
    }
    // (big rooms look for their place before small ones)
    order.splice(0..0, swapped);
    for (l, u, _) in order.iter().filter(|o| !o.1.through) {
        if !place(&mut rows[*l], u, &mut home, *l, nb, wi, false) {
            // another floor, then a tighter squeeze
            let other = (0..=last).filter(|m| m != l && depts[u.dept].floor != "every").find(|m| place(&mut rows[*m], u, &mut home, *m, nb, wi, false));
            if other.is_none() {
                if u.must && cx.trim < 6 {
                    return Err(format!("no room for a {} on level {l}", name_of(rs, u)));
                }
                plan.notes.push(format!("No room for another {}.", name_of(rs, u)));
            }
        }
    }
    // ---- spare lengths: more of what the departments there are made of
    let fillers: Vec<Unit> = br.filler.iter().filter(|k| exists(k, rs.technology)).filter_map(|k| unit_of(rs, &Want { room: k.clone(), ..Default::default() }, 0, 1)).collect();
    for (l, lv) in rows.iter_mut().enumerate() {
        let mut filled: Vec<String> = vec![];
        for row in lv.iter_mut() {
            // first what belongs there; then, for long stretches still empty, more of it without the usual limits
            let mut second = false;
            for _ in 0..24 {
                let spare = row.r.w() - row.usual(wi) - wi;
                let depth = row.depth();
                let fits = |u: &Unit| !u.through && u.d[0] <= depth + 1e-3 && depth <= u.d[1] * 1.35 && u.usual(depth) <= spare && (!u.light || row.light || second);
                let floor_ok = |u: &Unit| match depts[u.dept].floor.as_str() {
                    "ground" => l == 0,
                    "upper" => l > 0 || floors == 1,
                    "top" => l == last,
                    _ => true,
                };
                // locked departments keep to themselves
                let mixes = |u: &Unit| row.put.iter().all(|q| q.zone == u.zone || q.zone < 2 && u.zone < 2);
                let here: BTreeSet<usize> = row.put.iter().map(|u| u.dept).collect();
                let total: Vec<(String, f32)> = more.iter().enumerate().filter(|(_, m)| (m.2 as f32) < (m.0 * if second { 8.0 } else { 4.0 }).max(1.0) && fits(&m.1) && floor_ok(&m.1) && mixes(&m.1)).map(|(i, m)| (i.to_string(), m.0 * if here.contains(&m.1.dept) { 6.0 } else { 1.0 } / (1.0 + m.2 as f32 * 0.5))).collect();
                if let Some(i) = cx.rng.weighted(&total).and_then(|k| k.parse::<usize>().ok()) {
                    more[i].2 += 1;
                    row.put.push(more[i].1.clone());
                    continue;
                }
                let (dept, zone) = row.put.last().map_or((0, 1), |u| (u.dept, u.zone));
                // one of each kind of service room a floor; whatever is left makes the rooms there roomier
                match fillers.iter().find(|u| fits(u) && filled.iter().filter(|k| **k == u.room).count() < if second { 3 } else { 1 }) {
                    Some(u) => {
                        filled.push(u.room.clone());
                        row.put.push(Unit { dept, zone, ..u.clone() });
                    }
                    None if !second && spare > row.usual(wi).max(6.0) => second = true,
                    None => break,
                }
            }
            if row.put.is_empty() && row.r.w() > 1.2 {
                row.put.extend(unit_of(rs, &Want { room: "storage".into(), ..Default::default() }, 0, 1));
            }
        }
    }
    // ---- draw it: circulation
    for l in 0..floors as usize {
        circulation(cx, br, &mut plan, &fr, &rows[l], &throughs, l);
    }
    // ends
    let mut names = Names::default();
    for (end, r, side) in &end_rects {
        let u = Unit { room: String::new(), suite: end.suite.clone(), dept: usize::MAX, zone: zone_no(&end.zone), min_w: 0.0, len: 1.0, area: 0.0, min_area: 0.0, d: [0.0, 99.0], light: false, must: true, through: false, stalls: None, instead: String::new() };
        let place = Place { r: *r, turn: if *side == 0 { Turn::East } else { Turn::West }, flip: cx.rng.chance(0.5) };
        suite(cx, &mut plan, 0, &u, &end.dept, place, &mut names)?;
        if end.tall && floors > 1 {
            // the storey above looks down into its biggest room
            let big = plan.levels[0].rooms.iter().filter(|q| r.shrink(-0.05).contains(&q.r)).max_by(|a, b| a.r.area().total_cmp(&b.r.area())).cloned();
            if let Some(big) = big {
                let n = plan.levels[1].rooms.len();
                let mut v = cx.new_room(1, n, &format!("void_{}", big.kind), big.r);
                v.label = format!("{} (upper part)", big.label);
                plan.levels[1].rooms.push(v);
                plan.levels[1].void_r.push(big.r);
            }
        }
    }
    // blocks
    for (l, u, x0, x1, b, side) in throughs.clone() {
        let r = Rect::new(x0, fr.ribs[b][1] + wi, x1, fr.ribs[b + 1][0] - wi);
        // the public side is the corridor nearer the entrance
        let place = Place { r, turn: Turn::North, flip: side == 0 };
        suite(cx, &mut plan, l, &u, depts.get(u.dept).map_or("", |d| d.name.as_str()), place, &mut names)?;
    }
    // rows
    for l in 0..floors as usize {
        for row in &rows[l] {
            draw_row(cx, &mut plan, l, row, &depts, &fr, &mut names)?;
        }
    }
    cx.stairs(&mut plan, &spec)?;
    for lv in plan.levels.iter_mut() {
        lv.voids = lv.void_r.iter().map(|r| r.arr()).collect();
    }
    names.number(&mut plan);
    cx.finish(&mut plan, public)?;
    corridor_windows(cx, &mut plan);
    lift_lamps(&mut plan);
    plan.notes.append(&mut cx.notes);
    Ok(plan)
}

fn name_of(rs: &RuleSet, u: &Unit) -> String {
    if u.suite.is_empty() { room_type(rs, &u.room).label.to_lowercase() } else { u.suite.replace('_', " ") }
}

type Ends<'a> = Vec<(&'a End, Rect, usize)>;

#[allow(clippy::too_many_arguments)]
fn frame<'a>(cx: &mut Ctx, br: &Brief, ends: &[&'a End], w: f32, d: f32, floors: u32, spec: &super::floorplan::StairSpec, attempt: u32) -> Result<(Frame, Ends<'a>), String> {
    let ir = &cx.rs.interior;
    let (t, wi) = (ir.exterior_wall_m, ir.interior_wall_m);
    let (iw, id) = (w - 2.0 * t, d - 2.0 * t);
    let cw = br.corridor_m.max(ir.public_corridor_width_m).min((id * 0.2).max(ir.public_corridor_width_m));
    let stair_d = if floors > 1 { spec.along + 0.02 } else { 0.0 };
    // through suites the brief cannot do without set how deep the blocks are
    let block_min = if attempt >= 4 { 0.0 } else { br.departments.iter().flat_map(|q| &q.rooms).filter(|q| q.must).filter_map(|q| book().suites.get(&q.suite)).filter(|s| s.through).map(|s| s.d[0]).fold(0.0, f32::max) };
    let one = |d: f32| (d - cw - 2.0 * wi) * 0.5;
    let mut ribs = vec![];
    let (front, back);
    if one(id) < if attempt < 3 { (br.row_m * 1.35).min(9.2) } else { 9.2 } && block_min == 0.0 || one(id) < 6.6 {
        // one corridor, rooms before and behind it
        let rem = id - cw - 2.0 * wi;
        let b = (rem * 0.5).max(stair_d);
        let a = rem - b;
        if a < 3.0 || b < 3.0 {
            return Err(format!("{d:.1} m is too shallow for rooms on both sides of a corridor"));
        }
        let z = t + a + wi;
        ribs.push([z, z + cw]);
        front = [t, t + a];
        back = [z + cw + wi, d - t];
    } else {
        let row = br.row_m.max(stair_d);
        let block = br.block_m.max(block_min);
        let mut n = 2;
        while id - n as f32 * (cw + 2.0 * wi) - 2.0 * row > (n - 1) as f32 * block && n < 5 {
            n += 1;
        }
        // one fewer where the rows would get too thin
        while n > 2 && (id - n as f32 * (cw + 2.0 * wi) - (n - 1) as f32 * block_min.max(stair_d + 0.1).max(6.0)) * 0.5 < row * 0.85 {
            n -= 1;
        }
        let rem = id - n as f32 * (cw + 2.0 * wi);
        let mut row = row;
        let mut m = (rem - 2.0 * row) / (n - 1) as f32;
        // (a thin block is one row of stores and washrooms between the corridors)
        let want = block_min.max(stair_d + 0.1).max(if block_min > 0.0 { 6.0 } else { 3.6 });
        if m < want {
            // take it from the outer rows
            row = (rem - (n - 1) as f32 * want) * 0.5;
            m = want;
        }
        if row < stair_d.min(4.2).max(3.2) || floors > 1 && m < stair_d {
            return Err(format!("{d:.1} m is too shallow for {n} corridors"));
        }
        if m > block {
            let extra = ((m - block) * (n - 1) as f32 * 0.5).min(2.5);
            row += extra;
            m -= extra * 2.0 / (n - 1) as f32;
        }
        let mut z = t + row + wi;
        for _ in 0..n {
            ribs.push([z, z + cw]);
            z += cw + 2.0 * wi + m;
        }
        front = [t, t + row];
        back = [ribs[n - 1][1] + wi, d - t];
    }
    // ---- ends
    let lobby_w = (iw * 0.3).clamp(br.lobby_m[0], br.lobby_m[1]);
    let mut taken = [0.0f32; 2];
    let mut out: Ends = vec![];
    let first = cx.rng.int(0, 1) as usize;
    for end in ends {
        let Some(s) = book().suites.get(&end.suite) else { return Err(format!("civic.json: no suite '{}'", end.suite)) };
        let side = if out.is_empty() { first } else { 1 - first };
        if out.len() == 2 {
            break;
        }
        let left = iw - taken[0] - taken[1] - lobby_w - 7.0;
        if left < s.d[0] || id < s.w[0] || !end.must && attempt >= 2 {
            if end.must && attempt < 10 {
                return Err(format!("no end for the {}", end.suite.replace('_', " ")));
            }
            continue;
        }
        let width = (iw * 0.34).clamp(s.d[0], s.d[1]).min(left);
        taken[side] = width;
        let r = if side == 0 { Rect::new(t, t, t + width, d - t) } else { Rect::new(w - t - width, t, w - t, d - t) };
        out.push((end, r, side));
    }
    let x0 = t + if taken[0] > 0.0 { taken[0] + wi } else { 0.0 };
    let x1 = w - t - if taken[1] > 0.0 { taken[1] + wi } else { 0.0 };
    // upstairs the rooms go on over an end that is not tall
    let mut x = vec![[x0, x1]];
    for l in 1..floors {
        let (mut a, mut b) = (t, w - t);
        for (e, _, side) in &out {
            if e.tall && l == 1 {
                if *side == 0 { a = x0 } else { b = x1 }
            }
        }
        x.push([a, b]);
    }
    // ---- spine and lobby: the front door is in the middle of the front where it can be
    let sw = br.spine_m.max(cw).min((iw * 0.16).max(cw));
    if x1 - x0 < lobby_w.max(sw) + 4.4 {
        return Err(format!("{w:.1} m is too narrow for an entrance hall and rooms beside it"));
    }
    let lw = lobby_w.max(sw);
    let cxm = (w * 0.5).clamp(x0 + lw * 0.5 + 2.4, x1 - lw * 0.5 - 2.4);
    // in a building whose outside is given the entrance is in the middle of the front
    if cx.fixed && attempt < 8 && (cxm - w * 0.5).abs() > lw * 0.5 - 1.3 {
        return Err("the ends push the entrance out of the middle".into());
    }
    let spine = Rect::new(cxm - sw * 0.5, ribs[0][0], cxm + sw * 0.5, ribs[ribs.len() - 1][1]);
    let lobby = Rect::new(cxm - lw * 0.5, front[0], cxm + lw * 0.5, front[1] + if wi < 0.0 { wi } else { 0.0 });
    // ---- stairs and lifts behind the first corridor, more stairs at the back
    let mut fixed = vec![];
    if floors > 1 {
        let z = ribs[0][1] + wi;
        let sx = spine.x1 + wi;
        // (with one corridor the back row runs past the spine: the stair stands across from the entrance)
        fixed.push(("stair", Rect::new(sx, z, sx + spec.across, z + spec.along)));
        let bz = back[0];
        let far = |r: Rect| (back[1] - back[0] + 1e-3 >= spec.along).then_some(r);
        if x1 - x0 > 26.0 {
            let r = Rect::new(x0, bz, x0 + spec.across, bz + spec.along);
            fixed.extend(far(r).map(|r| ("stair", r)));
        }
        if x1 - x0 > 52.0 {
            let r = Rect::new(x1 - spec.across, bz, x1, bz + spec.along);
            fixed.extend(far(r).map(|r| ("stair", r)));
        }
        if ir.accessible {
            let n = if w * d * floors as f32 > 4000.0 { 2 } else { 1 };
            for i in 0..n {
                let b = spine.x0 - wi - i as f32 * (2.1 + wi);
                fixed.push(("lift", Rect::new(b - 2.1, z, b, z + 2.3)));
            }
        }
        for (_, r) in &fixed {
            if r.x0 < x0 - 1e-3 || r.x1 > x1 + 1e-3 {
                return Err(format!("{w:.1} m is too narrow for the stairs"));
            }
        }
    }
    Ok((Frame { x, ribs, spine, lobby, fixed, front, back }, out))
}

/// The empty rows of a level.
fn rows_of(fr: &Frame, l: usize, wi: f32) -> Vec<Row> {
    let nb = fr.ribs.len();
    let [x0, x1] = fr.x[l];
    let mut out = vec![];
    let mut add = |z: [f32; 2], xs: [f32; 2], rib_low: bool, rib: usize, side: usize, light: bool| {
        // stairs and lifts cut the row
        let mut cuts: Vec<[f32; 2]> = fr.fixed.iter().filter(|(_, r)| r.z0 < z[1] - 0.05 && r.z1 > z[0] + 0.05).map(|(_, r)| [r.x0 - wi, r.x1 + wi]).collect();
        cuts.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut a = xs[0];
        for c in cuts.into_iter().chain([[xs[1], xs[1]]]) {
            let b = c[0].min(xs[1]);
            if b - a > 1.0 {
                out.push(Row { r: Rect::new(a, z[0], b, z[1]), rib_low, rib, side, light, put: vec![] });
            }
            a = a.max(c[1]);
        }
    };
    let (s0, s1) = (fr.spine.x0 - wi, fr.spine.x1 + wi);
    let mid = (s0 + s1) * 0.5;
    let (f0, f1) = (fr.lobby.x0 - wi, fr.lobby.x1 + wi);
    add(fr.front, [x0, f0], false, 0, 0, true);
    add(fr.front, [f1, x1], false, 0, 1, true);
    for b in 0..nb - 1 {
        let z = [fr.ribs[b][1] + wi, fr.ribs[b + 1][0] - wi];
        for (side, xs) in [(0, [x0, s0]), (1, [s1, x1])] {
            let stair = fr.fixed.iter().filter(|(k, _)| *k == "stair" && b == 0).map(|(_, r)| r.d()).fold(0.0, f32::max);
            if z[1] - z[0] >= 6.6 {
                // back to back, the part with the stair as deep as it needs
                let m = ((z[0] + z[1]) * 0.5).max(z[0] + stair).min(z[1] - 3.0 - wi);
                add([z[0], m - wi * 0.5], xs, true, b, side, false);
                add([m + wi * 0.5, z[1]], xs, false, b + 1, side, false);
            } else {
                add(z, xs, true, b, side, false);
            }
        }
    }
    add(fr.back, [x0, mid - wi * 0.5], true, nb - 1, 0, true);
    add(fr.back, [mid + wi * 0.5, x1], true, nb - 1, 1, true);
    out
}

/// How long a block between two ribs is free on one side, measured from the outside.
fn block_free(rows: &[Row], b: usize, side: usize) -> f32 {
    let (x0, x1) = block_span(rows, b, side);
    x1 - x0
}

fn block_span(rows: &[Row], b: usize, side: usize) -> (f32, f32) {
    let of = |r: &&Row| r.side == side && (r.rib == b && r.rib_low || r.rib == b + 1 && !r.rib_low);
    let v: Vec<&Row> = rows.iter().filter(of).collect();
    if v.is_empty() {
        return (0.0, 0.0);
    }
    // each half of the block reaches from the outside to its first stair or lift
    let mut span: Option<(f32, f32)> = None;
    for low in [true, false] {
        let Some(r) = v.iter().filter(|r| r.rib_low == low).min_by(|a, c| if side == 0 { a.r.x0.total_cmp(&c.r.x0) } else { c.r.x1.total_cmp(&a.r.x1) }) else { continue };
        span = Some(span.map_or((r.r.x0, r.r.x1), |s| (s.0.max(r.r.x0), s.1.min(r.r.x1))));
    }
    span.filter(|s| s.1 > s.0).unwrap_or((0.0, 0.0))
}

fn take_block(rows: &mut Vec<Row>, b: usize, side: usize, len: f32, wi: f32) -> [f32; 2] {
    let (x0, x1) = block_span(rows, b, side);
    let got = if side == 0 { [x0, x0 + len] } else { [x1 - len, x1] };
    for r in rows.iter_mut().filter(|r| r.side == side && (r.rib == b && r.rib_low || r.rib == b + 1 && !r.rib_low)) {
        if r.r.x1 <= got[0] || r.r.x0 >= got[1] {
            continue;
        }
        if side == 0 { r.r.x0 = got[1] + wi } else { r.r.x1 = got[0] - wi }
    }
    rows.retain(|r| r.r.x1 - r.r.x0 > 1.0);
    got
}

/// Find a unit its place on a level: its department's wing first, public rooms to the front, secure ones to the back,
/// rooms that need windows where there are some.
fn place(rows: &mut [Row], u: &Unit, home: &mut BTreeMap<(usize, usize), usize>, l: usize, nb: usize, wi: f32, _tight: bool) -> bool {
    let wing = home.get(&(l, u.dept)).copied();
    let washroom = matches!(u.room.as_str(), "washroom" | "wc" | "accessible_wc");
    let mut best: Option<(f32, usize)> = None;
    // the zones that already live in a wing
    let zones: Vec<(usize, u8)> = rows.iter().flat_map(|r| r.put.iter().filter(|q| !matches!(q.room.as_str(), "washroom" | "wc" | "accessible_wc")).map(move |q| (r.rib * 2 + r.side, q.zone))).collect();
    for (i, r) in rows.iter().enumerate() {
        let depth = r.depth();
        if u.d[0] > depth + 1e-3 || u.min_w > r.r.w() {
            continue;
        }
        let after = r.least(wi).max(0.0) + if r.put.is_empty() { 0.0 } else { wi } + u.least(depth);
        if after > r.r.w() + 1e-3 {
            continue;
        }
        let snug = r.usual(wi).max(0.0) + u.usual(depth) - r.r.w();
        let my = r.rib * 2 + r.side;
        let back = if nb > 1 { r.rib as f32 / (nb - 1) as f32 } else if r.rib_low { 1.0 } else { 0.0 };
        let mut s = -snug.max(0.0) * 1.5;
        s += match u.zone { 0 => -back * 3.0, 2 => back * 3.0, _ => back };
        s += if u.light == r.light { 2.0 } else if u.light { -5.0 } else { 0.0 };
        if depth > u.d[1] {
            s -= (depth - u.d[1]) * 1.5;
        }
        if washroom {
            s += 2.0 - r.put.len() as f32 * 0.5;
        } else {
            s += if wing == Some(my) { 5.0 } else { 0.0 };
            // public and locked rooms do not share a corridor
            s -= zones.iter().filter(|z| z.0 == my).map(|z| z.1.abs_diff(u.zone) as f32).fold(0.0, f32::max) * 4.0;
        }
        // small rooms waste a deep row
        s -= (u.usual(depth) * depth - u.area.max(u.usual(depth) * u.d[0])).max(0.0) * 0.03;
        if best.is_none_or(|b| s > b.0) {
            best = Some((s, i));
        }
    }
    let Some((_, i)) = best else { return false };
    if !washroom {
        home.entry((l, u.dept)).or_insert(rows[i].rib * 2 + rows[i].side);
    }
    rows[i].put.push(u.clone());
    true
}

// ------------------------------------------------------------------ rooms and doors

/// Counts rooms of a kind so that they can be numbered.
#[derive(Default)]
struct Names;

impl Names {
    /// Rooms of a kind there are several of get a number; rooms people look for are numbered by floor.
    fn number(&self, plan: &mut BuildingPlan) {
        let mut total: BTreeMap<String, u32> = BTreeMap::new();
        let skip = |r: &Room| matches!(r.kind.as_str(), "corridor" | "stair" | "lift" | "storage" | "washroom" | "wc" | "accessible_wc") || is_void(&r.kind);
        for r in plan.levels.iter().flat_map(|l| &l.rooms).filter(|r| !skip(r)) {
            *total.entry(r.label.clone()).or_default() += 1;
        }
        let mut seen: BTreeMap<String, u32> = BTreeMap::new();
        for r in plan.levels.iter_mut().flat_map(|l| &mut l.rooms).filter(|r| !skip(r)) {
            if total[&r.label] > 1 {
                let n = seen.entry(r.label.clone()).or_default();
                *n += 1;
                r.label = format!("{} {}", r.label, n);
            }
        }
    }
}

fn door_of(cx: &Ctx, kind: &str) -> (String, f32, f32) {
    let doors = &cx.rs.interior.doors;
    let k = if doors.contains_key(kind) { kind } else { match kind { "secure" | "cell" => "service", "wide" => "public", _ => "interior" } };
    let d = doors.get(k).cloned().unwrap_or_default();
    // a locked door keeps its name for the drawing and for games
    (if matches!(kind, "secure" | "cell") && doors.contains_key(kind) { kind.into() } else { k.into() }, d.width_m, d.height_m)
}

/// A door in the middle, or near one end, of a shared wall.
fn join(cx: &Ctx, plan: &mut BuildingPlan, l: usize, a: &str, b: &str, e: Edge, kind: &str, at: f32) -> bool {
    let open = kind == "opening";
    let (kind, w, h) = if open { ("opening".to_string(), (e.len() - 0.3).clamp(0.0, 6.0), 2.3f32.min(plan.floor_height_m - SLAB_M - 0.1)) } else { door_of(cx, kind) };
    let w = if e.len() < w + 0.16 && e.len() > w * 0.96 + 0.02 { w * 0.96 } else { w };
    if e.len() < w + 0.02 || w < 0.6 {
        return false;
    }
    // keep clear of the doors already in this wall
    let (lo, hi) = (e.lo + w * 0.5 + 0.08f32.min((e.len() - w) * 0.5), e.hi - w * 0.5 - 0.08f32.min((e.len() - w) * 0.5));
    let want = lo + (hi - lo) * at.clamp(0.0, 1.0);
    let busy: Vec<(f32, f32)> = plan.levels[l].doors.iter().filter(|d| d.axis == e.axis && (d.at - e.at).abs() < 0.6 && (d.a == a || d.b == a || d.a == b || d.b == b)).map(|d| (d.centre, (d.width + w) * 0.5 + 0.15)).collect();
    let n = ((hi - lo) / 0.1) as i32;
    let c = (0..=n.max(0) * 2).map(|i| want + if i % 2 == 0 { i / 2 } else { -(i + 1) / 2 } as f32 * 0.1).filter(|c| *c >= lo - 1e-3 && *c <= hi + 1e-3).find(|c| busy.iter().all(|(o, r)| (o - c).abs() >= *r));
    let Some(c) = c else { return false };
    plan.levels[l].doors.push(Door { kind, a: a.into(), b: b.into(), axis: e.axis, at: r3(e.at), centre: r3(c), width: r3(w), height: h, open, swing_into: a.into() });
    true
}

/// The corridors of a level: spine, ribs, entrance, stairs and lifts.
fn circulation(cx: &mut Ctx, br: &Brief, plan: &mut BuildingPlan, fr: &Frame, rows: &[Row], throughs: &[(usize, Unit, f32, f32, usize, usize)], l: usize) {
    let (t, wi) = (cx.rs.interior.exterior_wall_m, cx.rs.interior.interior_wall_m);
    let (w, _) = (plan.width, plan.depth);
    let lv = l as u32;
    let mut rooms = vec![];
    let id = |rooms: &Vec<Room>| rooms.len();
    let centre = if l == 0 { br.lobby.clone() } else { br.upper.get((l - 1) % br.upper.len().max(1)).cloned().unwrap_or("waiting".into()) };
    rooms.push(cx.new_room(lv, 0, &centre, fr.lobby));
    let n = id(&rooms);
    rooms.push(cx.new_room(lv, n, "corridor", fr.spine));
    let [x0, x1] = fr.x[l];
    let mut halves = vec![];
    for (b, z) in fr.ribs.iter().enumerate() {
        for side in 0..2 {
            let r = if side == 0 { Rect::new(x0, z[0], fr.spine.x0 - wi, z[1]) } else { Rect::new(fr.spine.x1 + wi, z[0], x1, z[1]) };
            if r.w() < 1.2 {
                continue;
            }
            let n = id(&rooms);
            let mut q = cx.new_room(lv, n, "corridor", r);
            // locked off if nobody in it is public
            let mut zone: Vec<u8> = rows.iter().filter(|q| q.rib == b && q.side == side).flat_map(|q| q.put.iter().map(|u| u.zone)).collect();
            zone.extend(throughs.iter().filter(|q| q.0 == l && q.5 == side && (q.4 == b || q.4 + 1 == b)).map(|q| if q.4 == b { q.1.zone } else { q.1.zone.max(1) }));
            let low = zone.iter().copied().min().unwrap_or(1);
            q.zone = ZONES[low as usize].into();
            halves.push((q.id.clone(), q.r, low));
            rooms.push(q);
        }
    }
    for (k, r) in &fr.fixed {
        let n = id(&rooms);
        rooms.push(cx.new_room(lv, n, k, *r));
    }
    rooms[0].zone = "public".into();
    rooms[1].zone = "public".into();
    let (hall, spine) = (rooms[0].id.clone(), rooms[1].id.clone());
    let lifts: Vec<Room> = rooms.iter().filter(|r| r.kind == "lift").cloned().collect();
    plan.levels[l].rooms = rooms;
    if let Some(e) = fr.lobby.shared_edge(&fr.spine, wi) {
        join(cx, plan, l, &hall, &spine, e, "opening", 0.5);
    }
    for (h, r, low) in &halves {
        if let Some(e) = r.shared_edge(&fr.spine, wi) {
            let kind = match low { 0 => "opening", 1 => "wide", _ => "secure" };
            if !join(cx, plan, l, h, &spine, e, kind, 0.5) {
                join(cx, plan, l, h, &spine, e, "opening", 0.5);
            }
        }
        // a way out at the end of every corridor
        if l == 0 {
            for (at, touches) in [(0.0, (r.x0 - t).abs() < 0.02), (w, (r.x1 - (w - t)).abs() < 0.02)] {
                if touches {
                    let (kind, dw, dh) = door_of(cx, "fire_exit");
                    plan.levels[0].doors.push(Door { kind, a: h.clone(), b: "outside".into(), axis: Axis::Z, at: r3(at), centre: r3((r.z0 + r.z1) * 0.5), width: dw, height: dh, open: false, swing_into: "outside".into() });
                }
            }
        }
    }
    let corridors: Vec<Room> = plan.levels[l].rooms.iter().filter(|r| r.kind == "corridor").cloned().collect();
    for q in &lifts {
        if let Some((c, e)) = nearest(&corridors, &q.r, wi) {
            join(cx, plan, l, &q.id, &c, e, "accessible", 0.5);
        }
    }
    if l == 0 {
        let (kind, dw, dh) = door_of(cx, "public");
        let into = hall.clone();
        plan.levels[0].doors.push(Door { kind, a: hall, b: "outside".into(), axis: Axis::X, at: 0.0, centre: r3(fr.lobby.centre().x), width: dw.min(fr.lobby.w() - 0.3), height: dh, open: false, swing_into: into });
    }
}

/// The room of a list a rectangle has the longest wall with.
fn nearest(rooms: &[Room], r: &Rect, wi: f32) -> Option<(String, Edge)> {
    rooms.iter().filter_map(|c| r.shared_edge(&c.r, wi).map(|e| (c.id.clone(), e))).max_by(|a, b| a.1.len().total_cmp(&b.1.len())).filter(|e| e.1.len() > 0.8)
}

fn draw_row(cx: &mut Ctx, plan: &mut BuildingPlan, l: usize, row: &Row, depts: &[&Dept], fr: &Frame, names: &mut Names) -> Result<(), String> {
    let wi = cx.rs.interior.interior_wall_m;
    let depth = row.depth();
    let mut put = row.put.clone();
    if put.is_empty() {
        return Ok(());
    }
    // public rooms by the spine, a department's rooms together
    let salt: Vec<f32> = depts.iter().map(|_| cx.rng.f()).collect();
    let key = |u: &Unit| (u.zone as f32, salt.get(u.dept).copied().unwrap_or(0.0), if room_type(cx.rs, &u.room).wet { 0.0f32 } else { 1.0 });
    put.sort_by(|a, b| { let (x, y) = (key(a), key(b)); x.0.total_cmp(&y.0).then(x.1.total_cmp(&y.1)).then(x.2.total_cmp(&y.2)) });
    if row.side == 0 {
        put.reverse();
    }
    // ---- lengths
    let free = row.r.w() - (put.len() - 1) as f32 * wi;
    let least: Vec<f32> = put.iter().map(|u| u.least(depth)).collect();
    let usual: Vec<f32> = put.iter().map(|u| u.usual(depth)).collect();
    let (sl, su): (f32, f32) = (least.iter().sum(), usual.iter().sum());
    if sl > free + 0.01 {
        return Err(format!("rooms need {sl:.1} m of a {free:.1} m strip"));
    }
    let lens: Vec<f32> = if su <= free {
        let share: Vec<f32> = put.iter().zip(&usual).map(|(u, t)| {
            let k = if u.len > 0.0 { let s = &book().suites[&u.suite]; ((s.w[2] - s.w[1]) / s.w[1]).max(0.15) } else if room_type(cx.rs, &u.room).wet || u.room == "storage" { 0.1 } else { 1.0 };
            t * k
        }).collect();
        let all: f32 = share.iter().sum();
        usual.iter().zip(&share).map(|(t, s)| t + (free - su) * s / all.max(1e-3)).collect()
    } else {
        let f = ((free - sl) / (su - sl).max(1e-3)).clamp(0.0, 1.0);
        least.iter().zip(&usual).map(|(a, b)| a + (b - a) * f).collect()
    };
    // ---- rooms
    let corridors: Vec<Room> = plan.levels[l].rooms.iter().filter(|r| r.kind == "corridor" && if row.rib_low { (r.r.z1 + wi - row.r.z0).abs() < 0.05 } else { (row.r.z1 + wi - r.r.z0).abs() < 0.05 }).cloned().collect();
    let mut x = row.r.x0;
    for (u, len) in put.iter().zip(lens) {
        let r = Rect::new(x, row.r.z0, x + len, row.r.z1);
        x += len + wi;
        let dept = depts.get(u.dept).map_or("", |d| d.name.as_str());
        if !u.suite.is_empty() {
            let place = Place { r, turn: if row.rib_low { Turn::North } else { Turn::South }, flip: cx.rng.chance(0.5) };
            suite(cx, plan, l, u, dept, place, names)?;
            continue;
        }
        let rt = room_type(cx.rs, &u.room);
        let mut front = r;
        // a small room does not run the whole depth: a store behind it, reached through it
        let deep = (u.area * 1.3 / len).max(2.2).max(rt.min_width_m);
        let mut store = None;
        if !rt.daylight && u.stalls.is_none() && !rt.open && depth - deep > 1.6 + wi && len > 1.6 {
            if row.rib_low {
                front.z1 = r.z0 + deep;
                store = Some(Rect::new(r.x0, front.z1 + wi, r.x1, r.z1));
            } else {
                front.z0 = r.z1 - deep;
                store = Some(Rect::new(r.x0, r.z0, r.x1, front.z0 - wi));
            }
        }
        let n = plan.levels[l].rooms.len();
        let mut room = cx.new_room(l as u32, n, &u.room, front);
        room.dept = dept.into();
        room.zone = ZONES[u.zone as usize].into();
        if let Some(s) = u.stalls {
            room.label = format!("{} ({} stalls)", room.label, s);
        }
        let Some((c, e)) = nearest(&corridors, &front, wi) else { return Err(format!("{} does not reach a corridor", room.label)) };
        let at = if rt.open { 0.5 } else if cx.rng.chance(0.5) { 0.08 } else { 0.92 };
        let kind = if rt.open { "opening" } else { rt.door.as_str() };
        plan.levels[l].rooms.push(room.clone());
        let ok = if rt.open { open_front(cx, plan, l, &room.id, &c, e) } else { join(cx, plan, l, &room.id, &c, e, kind, at) };
        if !ok {
            return Err(format!("{} has no room for its door", room.label));
        }
        if let Some(s) = store {
            let mut q = cx.new_room(l as u32, n + 1, if rt.wet { "cleaners" } else { "storage" }, s);
            q.dept = dept.into();
            q.zone = room.zone.clone();
            plan.levels[l].rooms.push(q.clone());
            if let Some(e) = s.shared_edge(&front, wi) {
                join(cx, plan, l, &q.id, &room.id, e, "interior", 0.9);
            }
        }
    }
    let _ = fr;
    Ok(())
}

/// A room without a wall to the corridor: an opening up to 6 m wide.
fn open_front(cx: &Ctx, plan: &mut BuildingPlan, l: usize, a: &str, b: &str, e: Edge) -> bool {
    join(cx, plan, l, a, b, e, "opening", 0.5)
}

/// The side the corridor of a suite is on: `North` at low z, `South` at high z, `East` at high x, `West` at low x.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Turn {
    North,
    South,
    East,
    West,
}

#[derive(Clone, Copy, Debug)]
struct Place {
    r: Rect,
    turn: Turn,
    flip: bool,
}

impl Place {
    /// Length along the corridor and depth away from it.
    fn size(&self) -> (f32, f32) {
        match self.turn {
            Turn::North | Turn::South => (self.r.w(), self.r.d()),
            _ => (self.r.d(), self.r.w()),
        }
    }
    /// A rectangle given along [u0, u1] and deep [v0, v1].
    fn at(&self, u0: f32, v0: f32, u1: f32, v1: f32) -> Rect {
        let (len, _) = self.size();
        let (u0, u1) = if self.flip { (len - u1, len - u0) } else { (u0, u1) };
        let r = self.r;
        match self.turn {
            Turn::North => Rect::new(r.x0 + u0, r.z0 + v0, r.x0 + u1, r.z0 + v1),
            Turn::South => Rect::new(r.x0 + u0, r.z1 - v1, r.x0 + u1, r.z1 - v0),
            Turn::East => Rect::new(r.x1 - v1, r.z0 + u0, r.x1 - v0, r.z0 + u1),
            Turn::West => Rect::new(r.x0 + v0, r.z0 + u0, r.x0 + v1, r.z0 + u1),
        }
    }
}

/// Cut a suite's rectangle into its rooms, in (along, deep) metres.
fn cut(c: &Cut, r: [f32; 4], wi: f32, out: &mut Vec<(String, [f32; 4])>) -> Result<(), String> {
    let [u0, v0, u1, v1] = r;
    if !c.room.is_empty() && c.each <= 0.0 {
        if u1 - u0 < 0.9 || v1 - v0 < 0.9 {
            return Err(format!("no space for the {}", c.room.replace('_', " ")));
        }
        out.push((c.room.clone(), r));
        return Ok(());
    }
    if c.each > 0.0 {
        // cells, cubicles, bays: as many as fit side by side
        let along = u1 - u0 >= v1 - v0;
        let len = if along { u1 - u0 } else { v1 - v0 };
        let n = ((len + wi) / (c.each + wi)).floor().max(1.0);
        let s = (len - (n - 1.0) * wi) / n;
        for i in 0..n as i32 {
            let a = i as f32 * (s + wi);
            out.push((c.room.clone(), if along { [u0 + a, v0, u0 + a + s, v1] } else { [u0, v0 + a, u1, v0 + a + s] }));
        }
        return Ok(());
    }
    let (parts, along) = if c.along.is_empty() { (&c.deep, false) } else { (&c.along, true) };
    if parts.is_empty() {
        return Err("an empty part".into());
    }
    let len = if along { u1 - u0 } else { v1 - v0 } - wi * (parts.len() - 1) as f32;
    let fixed: f32 = parts.iter().map(|p| p.m).sum();
    let shares: f32 = parts.iter().filter(|p| p.m <= 0.0).map(|p| p.k.max(0.01)).sum();
    if shares > 0.0 && len - fixed < 1.0 * parts.iter().filter(|p| p.m <= 0.0).count() as f32 {
        return Err("too small to divide".into());
    }
    // with nothing to share the parts stretch
    let stretch = if shares > 0.0 { 1.0 } else { len / fixed.max(0.1) };
    let mut a = if along { u0 } else { v0 };
    for p in parts {
        let s = if p.m > 0.0 { p.m * stretch } else { (len - fixed) * p.k.max(0.01) / shares };
        cut(p, if along { [a, v0, a + s, v1] } else { [u0, a, u1, a + s] }, wi, out)?;
        a += s + wi;
    }
    Ok(())
}

fn suite(cx: &mut Ctx, plan: &mut BuildingPlan, l: usize, u: &Unit, dept: &str, mut pl: Place, _names: &mut Names) -> Result<(), String> {
    let wi = cx.rs.interior.interior_wall_m;
    let s = &book().suites[&u.suite];
    if s.layouts.is_empty() {
        return Err(format!("civic.json: suite '{}' has no layout", u.suite));
    }
    let k = cx.rng.int(0, s.layouts.len() as i64 - 1) as usize;
    let mut err = String::new();
    // every layout and both hands, until all its rooms have a door
    for turn in 0..s.layouts.len() * 2 {
        let lay = &s.layouts[(k + turn / 2) % s.layouts.len()];
        if turn % 2 == 1 {
            pl.flip = !pl.flip;
        }
        let keep = (plan.levels[l].rooms.len(), plan.levels[l].doors.len(), plan.levels[l].windows.len());
        match suite_once(cx, plan, l, u, dept, pl, lay, wi) {
            Ok(()) => return Ok(()),
            Err(m) => err = format!("{}: {m}", u.suite.replace('_', " ")),
        }
        plan.levels[l].rooms.truncate(keep.0);
        plan.levels[l].doors.truncate(keep.1);
        plan.levels[l].windows.truncate(keep.2);
    }
    Err(err)
}

#[allow(clippy::too_many_arguments)]
fn suite_once(cx: &mut Ctx, plan: &mut BuildingPlan, l: usize, u: &Unit, dept: &str, pl: Place, lay: &Layout, wi: f32) -> Result<(), String> {
    let (len, deep) = pl.size();
    let mut parts = vec![];
    cut(&lay.cut, [0.0, 0.0, len, deep], wi, &mut parts)?;
    let corridors: Vec<Room> = plan.levels[l].rooms.iter().filter(|r| r.kind == "corridor").cloned().collect();
    let mut mine: Vec<Room> = vec![];
    for (kind, [u0, v0, u1, v1]) in parts {
        // `private` rooms of a public suite are written "name!": staff only
        let (kind, zone) = match kind.strip_suffix('!') {
            Some(k) => (k.to_string(), u.zone.max(1)),
            None => (kind, u.zone),
        };
        if !cx.rs.rooms.contains_key(&kind) {
            return Err(format!("no room kind '{kind}'"));
        }
        let mut room = cx.new_room(l as u32, plan.levels[l].rooms.len(), &kind, pl.at(u0, v0, u1, v1));
        room.dept = dept.into();
        room.zone = ZONES[zone as usize].into();
        plan.levels[l].rooms.push(room.clone());
        mine.push(room);
    }
    // the corridor in front, and the one behind
    let front: Vec<Room> = corridors.iter().filter(|c| touches(pl, &c.r, wi, false)).cloned().collect();
    let behind: Vec<Room> = corridors.iter().filter(|c| touches(pl, &c.r, wi, true)).cloned().collect();
    let mut joined: BTreeSet<String> = BTreeSet::new();
    let mut links: Vec<(String, String)> = vec![];
    for [a, b, kind] in &lay.doors {
        let a_name = a.trim_end_matches('!');
        for room in mine.iter().filter(|r| r.kind == a_name) {
            let at = if cx.rng.chance(0.5) { 0.1 } else { 0.9 };
            if kind == "glass" {
                if let Some(o) = mine.iter().find(|q| q.kind == *b) {
                    look_through(cx, plan, l, room, o, wi);
                }
                continue;
            }
            let ok = match b.as_str() {
                "corridor" => nearest(&front, &room.r, wi).filter(|(_, e)| join(cx, plan, l, &room.id, &q_id(&front, &room.r, wi), *e, kind, at)).is_some(),
                "far" => nearest(&behind, &room.r, wi).filter(|(_, e)| join(cx, plan, l, &room.id, &q_id(&behind, &room.r, wi), *e, kind, at)).is_some(),
                "out" => l == 0 && outside_doors(cx, plan, room, kind),
                _ => match nearest(&mine.iter().filter(|q| q.id != room.id && q.kind == b.trim_end_matches('!')).cloned().collect::<Vec<_>>(), &room.r, wi) {
                    Some((o, e)) => {
                        let ok = join(cx, plan, l, &room.id, &o, e, kind, at);
                        if ok {
                            links.push((room.id.clone(), o));
                        }
                        ok
                    }
                    None => false,
                },
            };
            if ok && matches!(b.as_str(), "corridor" | "far") {
                joined.insert(room.id.clone());
            }
        }
    }
    // whatever cannot be reached yet opens to the corridor, or to a neighbour that can
    loop {
        let mut more = true;
        while more {
            more = false;
            for (a, b) in &links {
                if joined.contains(a) != joined.contains(b) {
                    joined.insert(a.clone());
                    joined.insert(b.clone());
                    more = true;
                }
            }
        }
        let Some(_) = mine.iter().find(|r| !joined.contains(&r.id)) else { break };
        let mut did = false;
        for room in mine.iter().filter(|r| !joined.contains(&r.id)).cloned().collect::<Vec<_>>() {
            let door = room_type(cx.rs, &room.kind).door;
            let hall: Vec<Room> = front.iter().chain(&behind).cloned().collect();
            if joined.is_empty() || !mine.iter().any(|q| joined.contains(&q.id) && q.r.shared_edge(&room.r, wi).is_some_and(|e| e.len() > 1.0)) {
                if let Some((c, e)) = nearest(&hall, &room.r, wi) {
                    if join(cx, plan, l, &room.id, &c, e, &door, 0.5) {
                        joined.insert(room.id.clone());
                        did = true;
                        break;
                    }
                }
            }
            let near: Vec<Room> = mine.iter().filter(|q| joined.contains(&q.id)).cloned().collect();
            if let Some((c, e)) = nearest(&near, &room.r, wi) {
                if join(cx, plan, l, &room.id, &c, e, &door, 0.2) {
                    joined.insert(room.id.clone());
                    did = true;
                    break;
                }
            }
        }
        if !did {
            return Err(format!("nothing leads to the {}", mine.iter().find(|r| !joined.contains(&r.id)).map_or(String::new(), |r| r.label.to_lowercase())));
        }
    }
    Ok(())
}

/// A window between two rooms: the control booth of an X-ray room, the watcher's side of an interview room.
fn look_through(cx: &Ctx, plan: &mut BuildingPlan, l: usize, a: &Room, b: &Room, wi: f32) {
    let ir = &cx.rs.interior;
    let Some(e) = a.r.shared_edge(&b.r, wi) else { return };
    if e.len() < 1.8 || ir.window_head_m <= ir.window_sill_m + 0.2 {
        return;
    }
    let width = (e.len() - 1.6).clamp(0.8, 2.4);
    let (sill, head) = (ir.window_sill_m.max(0.95), ir.window_head_m.min(2.1));
    for (r, o) in [(a, b), (b, a)] {
        plan.levels[l].windows.push(Window { room: r.id.clone(), axis: e.axis, at: r3(e.at), centre: r3((e.lo + e.hi) * 0.5), width: r3(width), sill, head, faces: o.id.clone() });
    }
}

fn q_id(rooms: &[Room], r: &Rect, wi: f32) -> String {
    nearest(rooms, r, wi).map(|q| q.0).unwrap_or_default()
}

/// Whether a corridor runs along the front of a suite (or behind it).
fn touches(pl: Place, c: &Rect, wi: f32, behind: bool) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() < wi + 0.05;
    let r = pl.r;
    let turn = if behind { match pl.turn { Turn::North => Turn::South, Turn::South => Turn::North, Turn::East => Turn::West, Turn::West => Turn::East } } else { pl.turn };
    match turn {
        Turn::North => near(c.z1, r.z0) && c.x1 > r.x0 && c.x0 < r.x1,
        Turn::South => near(c.z0, r.z1) && c.x1 > r.x0 && c.x0 < r.x1,
        Turn::East => near(c.x0, r.x1) && c.z1 > r.z0 && c.z0 < r.z1,
        Turn::West => near(c.x1, r.x0) && c.z1 > r.z0 && c.z0 < r.z1,
    }
}

/// Doors to the outside: garage doors in a row along the front, any other kind one door.
fn outside_doors(cx: &Ctx, plan: &mut BuildingPlan, room: &Room, kind: &str) -> bool {
    let t = cx.rs.interior.exterior_wall_m;
    let (w, d) = (plan.width, plan.depth);
    let r = room.r;
    let walls = [
        ((r.z0 - t).abs() < 0.03).then_some(Edge { axis: Axis::X, at: 0.0, lo: r.x0, hi: r.x1 }),
        ((r.z1 - (d - t)).abs() < 0.03).then_some(Edge { axis: Axis::X, at: d, lo: r.x0, hi: r.x1 }),
        ((r.x0 - t).abs() < 0.03).then_some(Edge { axis: Axis::Z, at: 0.0, lo: r.z0, hi: r.z1 }),
        ((r.x1 - (w - t)).abs() < 0.03).then_some(Edge { axis: Axis::Z, at: w, lo: r.z0, hi: r.z1 }),
    ];
    let Some(e) = walls.into_iter().flatten().next() else { return false };
    let (k, dw, dh) = door_of(cx, kind);
    let (dw, dh) = if kind == "garage" { (3.6f32, (plan.floor_height_m - SLAB_M - 0.15).min(3.9)) } else { (dw, dh) };
    let n = if kind == "garage" { ((e.len() + 0.3) / (dw + 0.65)).floor().max(1.0) } else { 1.0 };
    let dw = dw.min(e.len() - 0.4);
    if dw < 0.8 {
        return false;
    }
    for i in 0..n as i32 {
        let c = e.lo + e.len() * (i as f32 + 0.5) / n;
        plan.levels[0].doors.push(Door { kind: k.clone(), a: room.id.clone(), b: "outside".into(), axis: e.axis, at: r3(e.at), centre: r3(c), width: r3(dw), height: r3(dh), open: false, swing_into: if kind == "garage" { room.id.clone() } else { "outside".into() } });
    }
    true
}

/// Corridors that end at an outside wall upstairs have a window there.
fn corridor_windows(cx: &Ctx, plan: &mut BuildingPlan) {
    let ir = &cx.rs.interior;
    let (t, w) = (ir.exterior_wall_m, plan.width);
    if ir.window_head_m <= ir.window_sill_m + 0.2 {
        return;
    }
    for lv in plan.levels.iter_mut().skip(1) {
        for r in lv.rooms.iter().filter(|r| r.kind == "corridor") {
            for (at, touch) in [(0.0, (r.r.x0 - t).abs() < 0.03), (w, (r.r.x1 - (w - t)).abs() < 0.03)] {
                if touch {
                    lv.windows.push(Window { room: r.id.clone(), axis: Axis::Z, at: r3(at), centre: r3((r.r.z0 + r.r.z1) * 0.5), width: (r.r.d() - 0.7).clamp(0.6, 1.6), sill: ir.window_sill_m, head: ir.window_head_m, faces: "outside".into() });
                }
            }
        }
    }
}

/// The lamps of a room two storeys high hang under the upper ceiling.
fn lift_lamps(plan: &mut BuildingPlan) {
    for l in 1..plan.levels.len() {
        let voids: Vec<Room> = plan.levels[l].rooms.iter().filter(|r| is_void(&r.kind)).cloned().collect();
        for v in voids {
            let Some(below) = plan.levels[l - 1].rooms.iter().find(|r| r.r.shrink(0.1).overlaps(&v.r)).map(|r| r.id.clone()) else { continue };
            plan.levels[l].items.retain(|i| i.room != v.id);
            let mut up: Vec<Item> = plan.levels[l - 1].items.iter().filter(|i| i.room == below && i.kind == "light").cloned().collect();
            plan.levels[l - 1].items.retain(|i| !(i.room == below && i.kind == "light"));
            for i in &mut up {
                i.room = v.id.clone();
            }
            plan.levels[l].items.append(&mut up);
        }
    }
}

// ------------------------------------------------------------------ furniture in its place

/// The pieces of a room that have a set place in it, placed. The planner adds the rest round them.
pub(super) fn arrange(rs: &RuleSet, room: &Room, doors: &[Door], wins: &[Window], keep: &[Rect], rng: &mut Rng, ok: &mut dyn FnMut(&Item, &[Item]) -> bool) -> Vec<Item> {
    let Some(set) = book().sets.get(&room.kind) else { return vec![] };
    let e = super::furniture::era_index(&rs.era);
    let r = room.r;
    // seen from the main door: the first that is not a door to the outside
    // (vehicles stand nose to their gate)
    let main = doors.iter().find(|d| d.kind == "garage").or(doors.iter().find(|d| d.b != "outside")).or(doors.first());
    let side = match main {
        Some(d) => match d.axis {
            Axis::X => if (d.at - r.z0).abs() <= (d.at - r.z1).abs() { Turn::North } else { Turn::South },
            Axis::Z => if (d.at - r.x0).abs() <= (d.at - r.x1).abs() { Turn::West } else { Turn::East },
        },
        None => Turn::North,
    };
    let pl = Place { r, turn: side, flip: room.id.bytes().map(|b| b as u32).sum::<u32>() % 2 == 1 };
    let (len, deep) = pl.size();
    let mut gates: Vec<f32> = doors.iter().filter(|d| d.kind == "garage").map(|d| d.centre - if d.axis == Axis::X { r.x0 } else { r.z0 }).map(|c| if pl.flip { len - c } else { c }).collect();
    gates.sort_by(f32::total_cmp);
    let mut items: Vec<Item> = vec![];
    // how many there were before the last piece that is not a stand-in
    let mut before = 0;
    for p in set.iter().filter(|p| in_era(&p.eras, e) && exists(&p.item, rs.technology) && r.area() >= p.from_m2) {
        let Some(f) = rs.furniture.get(&p.item) else { continue };
        if !p.instead {
            before = items.len();
        } else if items.len() > before {
            continue;
        }
        if p.chance < 1.0 && !rng.chance(p.chance) || p.alt && items.iter().any(|i| i.item == p.item) {
            continue;
        }
        let across = matches!(p.face.as_str(), "left" | "right");
        let [fw, fd, fh] = f.size;
        let (bu, bv) = if across { (fd, fw) } else { (fw, fd) };
        if bu > len + 1e-3 || bv > deep + 1e-3 {
            continue;
        }
        let hung = f.mount_height_m > 0.0;
        let (nx, ny) = (p.n[0].max(1), p.n[1].max(1));
        // a row that starts at a far edge runs back from it
        let step = [if p.x > 0.9 { -p.step[0] } else { p.step[0] }, if p.y > 0.9 { -p.step[1] } else { p.step[1] }];
        for i in 0..nx * ny {
            let u = (len - bu) * p.x + p.dx + (i % nx) as f32 * step[0];
            let v = (deep - bv) * p.y + p.dy + (i / nx) as f32 * step[1];
            // vehicles stand behind their gates
            let vehicle = !gates.is_empty() && fd > 3.5 && fw < 3.0 && !across;
            let u = if !vehicle { u } else if let Some(g) = gates.get((i % nx) as usize) { (g - bu * 0.5).clamp(0.3, (len - bu - 0.3).max(0.3)) } else { continue };
            // a step aside if a door or another piece is in the way
            let slides: &[f32] = if nx * ny > 1 { &[0.0] } else { &[0.0, 0.3, -0.3, 0.6, -0.6, 1.0, -1.0, 1.5, -1.5] };
            for s in slides {
                let (u, v) = if across { (u, v + s) } else { (u + s, v) };
                if u < -1e-3 || v < -1e-3 || u + bu > len + 1e-3 || v + bv > deep + 1e-3 {
                    continue;
                }
                let body = pl.at(u, v, u + bu, v + bv);
                let [cf, cb, cl, cr] = f.clear;
                // towards a side of the frame: a rectangle beside the body
                let by = |dir: &str, m: f32| match dir {
                    "door" => pl.at(u, v - m, u + bu, v),
                    "far" => pl.at(u, v + bv, u + bu, v + bv + m),
                    "left" => pl.at(u - m, v, u, v + bv),
                    _ => pl.at(u + bu, v, u + bu + m, v + bv),
                };
                let (b, l, q) = match p.face.as_str() { "door" => ("far", "right", "left"), "far" => ("door", "left", "right"), "left" => ("right", "door", "far"), _ => ("left", "far", "door") };
                let clear: Vec<Rect> = [(p.face.as_str(), cf), (b, cb), (l, cl), (q, cr)].into_iter().filter(|c| c.1 > 0.01).map(|(k, m)| by(k, m)).collect();
                let c0 = body.centre();
                let ahead = by(&p.face, 1.0).centre() - c0;
                let facing = if ahead.x.abs() > ahead.y.abs() { [ahead.x.signum(), 0.0] } else { [0.0, ahead.y.signum()] };
                let it = Item { text: String::new(), colors: vec![], item: p.item.clone(), kind: f.kind.clone(), room: room.id.clone(), rect: body.arr(), facing, height: fh, mount_height: f.mount_height_m, required: p.must, body, clear };
                if hung {
                    let on_door = doors.iter().any(|d| super::floorplan::door_zone(d, r, 0.3).shrink(-0.05).overlaps(&body));
                    let on_glass = wins.iter().any(|w| super::floorplan::window_blocked(w, &body));
                    if on_door || on_glass || items.iter().any(|q| q.mount_height > 0.0 && q.body.shrink(-0.03).overlaps(&body)) {
                        continue;
                    }
                } else if f.kind != "decor" || fh >= 0.05 {
                    if it.clear.first().is_some_and(|c| !r.contains(c)) || keep.iter().any(|k| k.overlaps(&body)) || !p.must && fh > rs.interior.window_sill_m + 0.25 && f.wall && wins.iter().any(|w| super::floorplan::window_blocked(w, &body)) {
                        continue;
                    }
                    let clash = |q: &Item| q.mount_height == 0.0 && (q.kind != "decor" || q.height >= 0.05) && (q.body.overlaps(&body) || q.clear.first().is_some_and(|c| c.overlaps(&body)) || it.clear.first().is_some_and(|c| c.overlaps(&q.body)));
                    if items.iter().any(clash) || !ok(&it, &items) {
                        continue;
                    }
                }
                items.push(it);
                break;
            }
        }
    }
    // a mat inside each door to the street
    if e >= 4 && room.kind.ends_with("_lobby") {
        if let Some(f) = rs.furniture.get("entry_mat") {
            for d in doors.iter().filter(|d| d.a == "outside" || d.b == "outside") {
                let (w, deep) = (f.size[0].min(d.width + 0.3), f.size[1]);
                let (body, facing) = match d.axis {
                    Axis::X => {
                        let up = (d.at - r.z0).abs() <= (d.at - r.z1).abs();
                        let z = if up { r.z0 + 0.12 } else { r.z1 - 0.12 - deep };
                        (Rect::new(d.centre - w * 0.5, z, d.centre + w * 0.5, z + deep), [0.0, if up { 1.0 } else { -1.0 }])
                    }
                    Axis::Z => {
                        let left = (d.at - r.x0).abs() <= (d.at - r.x1).abs();
                        let x = if left { r.x0 + 0.12 } else { r.x1 - 0.12 - deep };
                        (Rect::new(x, d.centre - w * 0.5, x + deep, d.centre + w * 0.5), [if left { 1.0 } else { -1.0 }, 0.0])
                    }
                };
                if r.contains(&body) && !items.iter().any(|q| q.mount_height == 0.0 && q.body.overlaps(&body)) {
                    items.push(Item { text: String::new(), colors: vec![], item: "entry_mat".into(), kind: f.kind.clone(), room: room.id.clone(), rect: body.arr(), facing, height: f.size[2], mount_height: 0.0, required: false, body, clear: vec![] });
                }
            }
        }
    }
    items
}
