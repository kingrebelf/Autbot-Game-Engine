//! Floor plans: rooms, corridors, doors, windows, stairs with landings and
//! railings, washrooms sized by fixture counts, lights sized by lux, and
//! furniture placed so a person can walk to every door and use every item.
//!
//! Frame: building-local metres. x across the front (0..width), z from the
//! front wall (0) to the back (depth), y up from the ground-floor level.
//!
//! Plans: `single` (one room), `row` (rooms in a line, each opening into the
//! next; a stair hall between them on houses of more than one storey),
//! `corridor` (a hall spine with rooms both sides; stairs and lifts stack),
//! `hall` (the main room is the spine), `courtyard` (rooms round an open
//! court). Apartments and hotel rooms are `unit` rooms with their own plan.

use super::geom::{r3, Axis, Edge, Rect, Rng};
use super::rules::{fixture_ratio, BuildingType, Furniture, RoomType, RuleSet, StairRules};
use serde::Serialize;
use std::collections::BTreeMap;

pub const SLAB_M: f32 = 0.25;
/// Storeys planned in detail; taller buildings repeat their typical upper floor.
pub const MAX_PLANNED_FLOORS: u32 = 4;
/// Largest floor planned in detail (m²); bigger buildings are planned as a representative wing.
pub const MAX_PLANNED_FLOOR_M2: f32 = 6000.0;
const RES: f32 = 0.1;

#[derive(Clone, Debug, Serialize)]
pub struct Room {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub rect: [f32; 4],
    pub area_m2: f32,
    pub outdoor: bool,
    pub open: bool,
    pub lux_target: f32,
    pub lux_planned: f32,
    pub lumens: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<Box<UnitPlan>>,
    /// Public buildings: the department the room belongs to and who may enter it (public, staff or secure).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub dept: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub zone: String,
    #[serde(skip)]
    pub r: Rect,
}

#[derive(Clone, Debug, Serialize)]
pub struct UnitPlan {
    /// Unit-local (x, z) to building-local: origin + x * ux + z * uz.
    pub origin: [f32; 2],
    pub ux: [f32; 2],
    pub uz: [f32; 2],
    pub plan: BuildingPlan,
}

#[derive(Clone, Debug, Serialize)]
pub struct Door {
    pub kind: String,
    pub a: String,
    /// The other side: a room id, or "outside".
    pub b: String,
    /// Wall line: axis "x" runs along x (wall at constant z), "z" runs along z.
    pub axis: Axis,
    pub at: f32,
    pub centre: f32,
    pub width: f32,
    pub height: f32,
    /// An opening with no leaf (open-plan, stair landings).
    pub open: bool,
    /// Room the leaf swings into.
    pub swing_into: String,
}

impl Door {
    pub fn pos(&self) -> glam::Vec2 {
        match self.axis {
            Axis::X => glam::Vec2::new(self.centre, self.at),
            Axis::Z => glam::Vec2::new(self.at, self.centre),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Window {
    pub room: String,
    pub axis: Axis,
    pub at: f32,
    pub centre: f32,
    pub width: f32,
    pub sill: f32,
    pub head: f32,
    /// Faces the outside or a courtyard.
    pub faces: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Item {
    pub item: String,
    pub kind: String,
    pub room: String,
    /// Body on the floor [x0, z0, x1, z1] (for wall-mounted things, the patch of wall).
    pub rect: [f32; 4],
    /// Direction the front faces: [dx, dz].
    pub facing: [f32; 2],
    pub height: f32,
    pub mount_height: f32,
    pub required: bool,
    /// The words on it (a sign, a board, an airline's desk) and its house colours.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip)]
    pub colors: Vec<[f32; 3]>,
    #[serde(skip)]
    pub body: Rect,
    #[serde(skip)]
    pub clear: Vec<Rect>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Railing {
    /// handrail | guard
    pub kind: String,
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub height: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Flight {
    /// Plan area of the treads.
    pub rect: [f32; 4],
    /// Direction of travel going up: [dx, dz].
    pub dir: [f32; 2],
    pub y0: f32,
    pub y1: f32,
    pub risers: u32,
    #[serde(skip)]
    pub r: Rect,
}

#[derive(Clone, Debug, Serialize)]
pub struct Landing {
    pub rect: [f32; 4],
    pub y: f32,
    #[serde(skip)]
    pub r: Rect,
}

#[derive(Clone, Debug, Serialize)]
pub struct Stair {
    pub kind: String,
    pub from_level: u32,
    pub to_level: u32,
    pub slot: [f32; 4],
    pub width: f32,
    pub risers: u32,
    pub riser_m: f32,
    pub tread_m: f32,
    pub flights: Vec<Flight>,
    pub landings: Vec<Landing>,
    pub railings: Vec<Railing>,
    #[serde(skip)]
    pub slot_r: Rect,
}

#[derive(Clone, Debug, Serialize)]
pub struct Level {
    pub index: u32,
    pub y: f32,
    pub rooms: Vec<Room>,
    pub doors: Vec<Door>,
    pub windows: Vec<Window>,
    pub items: Vec<Item>,
    pub railings: Vec<Railing>,
    /// Holes in this floor (stairwells).
    pub voids: Vec<[f32; 4]>,
    #[serde(skip)]
    pub void_r: Vec<Rect>,
}

#[derive(Clone, Debug, Serialize)]
pub struct BuildingPlan {
    pub building: String,
    /// What it is called ("" = nothing over the door) and the year its signs were put up.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip)]
    pub year: i32,
    /// 0 = not said: things are drawn as the era has them.
    #[serde(skip)]
    pub technology: f32,
    pub label: String,
    pub plan: String,
    pub width: f32,
    pub depth: f32,
    pub floors: u32,
    pub floor_height_m: f32,
    pub exterior_wall_m: f32,
    pub interior_wall_m: f32,
    pub occupants: u32,
    pub bedrooms: u32,
    pub wcs_required: u32,
    pub levels: Vec<Level>,
    pub stairs: Vec<Stair>,
    pub notes: Vec<String>,
    /// A unit inside a bigger building (its entrance is the parent's door).
    pub is_unit: bool,
    /// What the drawing needs besides the rooms: wealth, the seed, and whether the public comes in.
    #[serde(skip)]
    pub tier: String,
    #[serde(skip)]
    pub seed: u64,
    #[serde(skip)]
    pub is_public: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Input {
    pub building: String,
    pub width: Option<f32>,
    pub depth: Option<f32>,
    pub floors: Option<u32>,
    pub tier: String,
    pub seed: u64,
    /// What its shop deals in (rules/architect/trades.json); "" leaves it to the seed.
    pub trade: String,
}

#[derive(Clone, Debug)]
struct Req {
    kind: String,
    area: f32,
    min_area: f32,
    min_w: f32,
    floor: i32, // -1 any, -2 upper, else a level
    optional: bool,
    fixtures: Option<u32>,
}

/// The length of outside wall a flat or hotel room of this kind needs (0 for no such kind), with its rooms side
/// by side as `suite` lays them out.
fn unit_front(rs: &RuleSet, key: &str) -> f32 {
    let Some(bt) = rs.buildings.get(key) else { return 0.0 };
    let bedrooms = bt.bedrooms[1].max(bt.bedrooms[0]) as f32;
    let rooms: Vec<(f32, bool)> = bt.program.iter().filter(|p| !p.optional).flat_map(|p| {
        let rt = room_type(rs, &p.room);
        std::iter::repeat_n((rt.min_width_m, rt.daylight), ((p.count + p.per_bedroom * bedrooms).round().max(0.0) as u32).min(p.max) as usize)
    }).collect();
    let wall = rs.interior.interior_wall_m;
    rooms.iter().filter(|r| r.1 || rooms.len() > 2).map(|r| r.0 + wall).sum::<f32>() * 1.02
}

pub(super) fn room_type(rs: &RuleSet, k: &str) -> RoomType {
    if let Some(below) = k.strip_prefix("void_") {
        // the upper part of a tall room: its windows, none of its furniture
        return RoomType { furniture: vec![], min_area_m2: 0.0, ..room_type(rs, below) };
    }
    match k {
        "corridor" => RoomType { label: "Corridor".into(), min_area_m2: 0.0, target_area_m2: 0.0, min_width_m: 0.8, lux: 100.0, daylight: false, privacy: "circulation".into(), open: true, ..Default::default() },
        "landing" => RoomType { label: "Landing".into(), min_area_m2: 0.0, target_area_m2: 0.0, min_width_m: 0.8, lux: 100.0, daylight: false, privacy: "circulation".into(), open: true, ..Default::default() },
        "stair" => RoomType { label: "Stair".into(), min_area_m2: 0.0, target_area_m2: 0.0, min_width_m: 0.6, lux: 150.0, daylight: false, privacy: "circulation".into(), open: true, ..Default::default() },
        "lift" => RoomType { label: "Lift".into(), min_area_m2: 3.0, target_area_m2: 4.4, min_width_m: 1.7, lux: 0.0, daylight: false, privacy: "circulation".into(), door: "accessible".into(), ..Default::default() },
        "vestibule" => RoomType { label: "Entrance passage".into(), min_area_m2: 0.0, target_area_m2: 0.0, min_width_m: 1.2, lux: 50.0, daylight: false, privacy: "circulation".into(), open: true, ..Default::default() },
        _ => rs.rooms.get(k).cloned().unwrap_or_default(),
    }
}

/// The lamp a room is lit with where the period hangs plain LED lights: spots on a rail over a shop's goods, panels
/// over desks and wards, a shade in a small living room, a grid of downlights in a big one.
fn lamp_for<'a>(era: &'a str, kind: &str, area: f32) -> &'a str {
    if era != "led_ceiling" {
        return era;
    }
    let k = |list: &[&str]| list.contains(&kind);
    if kind.starts_with("shop") || k(&["gallery"]) {
        "track_spots"
    } else if k(&["open_office", "office", "meeting", "classroom", "ward", "commercial_kitchen", "sales_floor", "washroom", "exam_room"]) {
        "led_panel"
    } else if k(&["living", "bedroom", "bedroom_master", "dining", "study", "guest_room", "library_room"]) && area <= 24.0 {
        "shade_light"
    } else if k(&["living", "bedroom", "bedroom_master", "dining", "guest_room", "library_room", "kitchen", "kitchen_diner", "living_kitchen", "dining_hall", "taproom", "lobby", "hotel_room"]) {
        "downlight"
    } else {
        era
    }
}

fn is_public(bt: &BuildingType) -> bool {
    bt.category != "residential" || bt.occupancy != "residential" && bt.occupancy != "none"
}

pub struct StairSpec {
    pub kind: String,
    pub width: f32,
    pub risers: u32,
    pub riser: f32,
    pub tread: f32,
    pub landing: f32,
    pub n1: u32,
    pub n2: u32,
    /// Slot across (x) and along (z).
    pub across: f32,
    pub along: f32,
    pub gap: f32,
}

pub fn stair_spec(sr: &StairRules, h: f32, public: bool, floors: u32) -> StairSpec {
    let n = (h / sr.max_riser_m.max(0.05)).ceil().max(2.0) as u32;
    let riser = h / n as f32;
    let mut tread = sr.min_tread_m.max(sr.stride_m[0] - 2.0 * riser);
    if tread > sr.stride_m[1] - 2.0 * riser && sr.min_tread_m <= sr.stride_m[1] - 2.0 * riser {
        tread = sr.stride_m[1] - 2.0 * riser;
    }
    let width = sr.min_width_m.max(if public { 1.12f32.max(sr.min_width_m) } else { 0.0 });
    let landing = sr.min_landing_m.max(width);
    let gap = 0.1;
    if sr.kind == "ladder" {
        // a steep ladder stair (about 70 degrees)
        let run = h / 70f32.to_radians().tan();
        return StairSpec { kind: "ladder".into(), width, risers: n, riser, tread: run / (n - 1).max(1) as f32, landing: 0.7, n1: n, n2: 0, across: width + 0.1, along: run + 0.7 + 0.3, gap };
    }
    let straight_ok = sr.kind == "straight" && h <= sr.max_flight_rise_m + 1e-3 && floors <= 2;
    if straight_ok {
        let run = (n - 1) as f32 * tread;
        StairSpec { kind: "straight".into(), width, risers: n, riser, tread, landing, n1: n, n2: 0, across: width, along: landing * 2.0 + run, gap }
    } else {
        let n1 = n.div_ceil(2);
        let n2 = n - n1;
        let run = (n1.max(n2) - 1) as f32 * tread;
        StairSpec { kind: "u".into(), width, risers: n, riser, tread, landing, n1, n2, across: width * 2.0 + gap, along: landing * 2.0 + run, gap }
    }
}

/// Swap a plan's x and z before its rooms are furnished: what ran back from the front runs along it, and what was on
/// the left is at the front.
fn turn_plan(p: &mut BuildingPlan) {
    let turn = |r: &Rect| Rect::new(r.z0, r.x0, r.z1, r.x1);
    let rail = |r: &mut Railing| {
        r.from.swap(0, 2);
        r.to.swap(0, 2);
    };
    std::mem::swap(&mut p.width, &mut p.depth);
    for l in &mut p.levels {
        for r in &mut l.rooms {
            r.r = turn(&r.r);
            r.rect = r.r.arr();
        }
        for d in &mut l.doors {
            d.axis = if d.axis == Axis::X { Axis::Z } else { Axis::X };
        }
        for v in &mut l.void_r {
            *v = turn(v);
        }
        l.voids = l.void_r.iter().map(|r| r.arr()).collect();
        l.railings.iter_mut().for_each(rail);
    }
    for s in &mut p.stairs {
        s.slot_r = turn(&s.slot_r);
        s.slot = s.slot_r.arr();
        for f in &mut s.flights {
            f.r = turn(&f.r);
            f.rect = f.r.arr();
            f.dir.swap(0, 1);
        }
        for l in &mut s.landings {
            l.r = turn(&l.r);
            l.rect = l.r.arr();
        }
        s.railings.iter_mut().for_each(rail);
    }
}

pub(super) struct Ctx<'a> {
    pub(super) rs: &'a RuleSet,
    pub(super) bt: &'a BuildingType,
    pub(super) rng: Rng,
    pub(super) notes: Vec<String>,
    /// How much room each flat, guest room or office gets when a floor is filled with them (times its target
    /// size); 0 leaves floors unfilled.
    fill: f32,
    /// Rooms added that way in this attempt.
    added: usize,
    /// How far the programme is cut to fit a given footprint: 1 leaves out what is optional, 2 plans the fewest
    /// bedrooms and one of each other room, every step after that one bedroom less, 4 a kitchen for a dining kitchen
    /// and no rooms but the needed ones, 5 small rooms, one living
    /// room for a house of an older time, and the rooms of a narrow house one behind the other (5 and 7).
    pub(super) trim: u32,
    /// The footprint is that of a building in a town.
    pub(super) fixed: bool,
    /// The corridor is being laid along the front instead of away from it (see `turn_plan`).
    pub(super) turned: bool,
    /// What the shops of the building deal in, in the order of its rooms.
    pub(super) trades: Vec<String>,
}

/// Plan a building. Without width/depth the footprint is sized from the programme.
pub fn plan_building(rs: &RuleSet, inp: &Input) -> Result<BuildingPlan, String> {
    if super::terminal::plans(&inp.building) {
        return super::terminal::plan(rs, inp, &Default::default());
    }
    let bt = rs.buildings.get(&inp.building).ok_or_else(|| format!("unknown building '{}'{}", inp.building, super::did_you_mean(&inp.building, rs.buildings.keys().map(|s| s.as_str()))))?;
    if let Some(p) = super::civic::plan_building(rs, inp) {
        return Ok(p);
    }
    let mut last_err = String::new();
    let fixed = inp.width.is_some() && inp.depth.is_some();
    let shops = if super::trades::has_shop(rs, &inp.building) { 4 } else { 0 };
    let trades = super::trades::of_building(rs, &inp.trade, &inp.tier, inp.seed, shops);
    // grows the footprint after a failure: by what a strip was short of, or a little
    let mut grow = 1.0f32;
    // a footprint that is given cannot grow: after a few tries the programme is cut to what fits, a step every
    // third try (see `Ctx::trim`)
    for attempt in 0..if fixed { 26u64 } else { 8 } {
        let mut inp2 = inp.clone();
        inp2.seed = inp.seed.wrapping_add(attempt * 7919);
        let mut cx = Ctx { rs, bt, rng: Rng::new(inp2.seed), notes: vec![], fill: 0.0, added: 0, trim: if fixed { (attempt as u32).saturating_sub(2) / 3 } else { 0 }, turned: false, fixed, trades: trades.clone() };
        match cx.plan(&inp2, grow) {
            Ok(p) => {
                let rep = super::validate::building(&p, rs);
                // (in the tightest rooms a piece of furniture may be left out)
                if rep.errors.iter().all(|e| cx.trim >= 3 && matches!(e.code.as_str(), "missing_item" | "door_narrow" | "stair_width") || cx.trim >= 5 && matches!(e.code.as_str(), "room_narrow" | "door_width")) {
                    return Ok(p);
                }
                last_err = rep.errors.iter().take(3).map(|e| e.message.clone()).collect::<Vec<_>>().join("; ");
                if std::env::var("ARCH_DEBUG").is_ok() {
                    for l in &p.levels {
                        eprintln!("  attempt {attempt} level {}: {}", l.index, l.rooms.iter().map(|r| format!("{} {:.1}x{:.1}", r.kind, r.r.w(), r.r.d())).collect::<Vec<_>>().join(", "));
                        let mut c: BTreeMap<&str, u32> = BTreeMap::new();
                        for i in &l.items {
                            *c.entry(i.item.as_str()).or_default() += 1;
                        }
                        eprintln!("    items {:?}", c);
                    }
                }
            }
            Err(e) => {
                if std::env::var("ARCH_DEBUG").is_ok() {
                    eprintln!("  attempt {attempt} grow {grow:.2}: {e}");
                }
                last_err = e
            }
        }
        if !fixed {
            grow *= shortfall(&last_err).map(|r| (r * r * 1.05).clamp(1.05, 2.5)).unwrap_or(if attempt % 2 == 1 { 1.12 } else { 1.0 });
            grow = grow.min(4.0);
        }
    }
    Err(format!("could not plan a {} that meets the rules: {last_err}", bt.label.to_lowercase()))
}

/// "rooms need 6.0 m of a 3.4 m strip" -> 6.0 / 3.4
fn shortfall(e: &str) -> Option<f32> {
    let Some(i) = e.find("rooms need ") else {
        // other "does not fit" failures: grow by about a third of the area
        if ["too short", "too narrow", "too small", "too crowded", "do not fit", "narrower than", "too shallow", "no room behind", "m width"].iter().any(|k| e.contains(k)) {
            return Some(1.15);
        }
        return e.contains("no space for").then_some(1.06);
    };
    let rest = &e[i + 11..];
    let need: f32 = rest.split(' ').next()?.parse().ok()?;
    let j = rest.find("of a ")?;
    let len: f32 = rest[j + 5..].split(' ').next()?.parse().ok()?;
    (len > 0.0).then_some(need / len)
}

impl<'a> Ctx<'a> {
    pub(super) fn new(rs: &'a RuleSet, bt: &'a BuildingType, seed: u64, trim: u32, fixed: bool) -> Self {
        Ctx { rs, bt, rng: Rng::new(seed), notes: vec![], fill: 0.0, added: 0, trim, turned: false, fixed, trades: vec![] }
    }

    fn plan(&mut self, inp: &Input, grow: f32) -> Result<BuildingPlan, String> {
        let rs = self.rs;
        let bt = self.bt;
        let ir = &rs.interior;
        let tier = rs.tiers.get(&inp.tier).cloned().unwrap_or_default();
        let fh = bt.floor_height_m.max(ir.ceiling_height_m + SLAB_M);
        let mut floors = inp.floors.unwrap_or_else(|| self.rng.int(bt.floors[0] as i64, bt.floors[1].max(bt.floors[0]) as i64) as u32).max(1);
        if bt.plan == "courtyard" {
            floors = 1;
        }
        // a storey too tall for two flights is one tall volume (auditoriums, halls)
        if floors > 1 && fh > 2.0 * ir.stairs.max_flight_rise_m && ir.stairs.kind != "ladder" {
            self.notes.push(format!("Storeys of {fh:.1} m are too tall for a stair with one landing; planned as one tall storey."));
            floors = 1;
        }
        // tall buildings: plan the ground floor and typical upper floors; the rest repeat them
        let all_floors = floors;
        if floors > MAX_PLANNED_FLOORS {
            floors = MAX_PLANNED_FLOORS;
            self.notes.push(format!("{all_floors} storeys: levels 0 to {} are planned; the storeys above repeat the typical upper floor.", MAX_PLANNED_FLOORS - 1));
        }
        let bedrooms = (self.rng.int(bt.bedrooms[0] as i64, bt.bedrooms[1].max(bt.bedrooms[0]) as i64) + tier.extra_bedrooms as i64).max(bt.bedrooms[0].min(1) as i64) as u32;
        let trim = self.trim;
        let bedrooms = if trim >= 2 { bedrooms.min(bt.bedrooms[0]).saturating_sub(trim - 2).max(bt.bedrooms[0].min(1)) } else { bedrooms };
        if bt.plan == "none" || bt.program.is_empty() {
            let (w, d) = (inp.width.unwrap_or(20.0), inp.depth.unwrap_or(20.0));
            return Ok(BuildingPlan { name: String::new(), year: rs.year, technology: 0.0, building: inp.building.clone(), label: bt.label.clone(), plan: "none".into(), width: w, depth: d, floors, floor_height_m: fh, exterior_wall_m: ir.exterior_wall_m, interior_wall_m: ir.interior_wall_m, occupants: 0, bedrooms: 0, wcs_required: 0, levels: vec![], stairs: vec![], notes: vec!["A structure without a floor plan (monument, open-air venue or engineering work); its form is drawn from form_params.".into()], is_unit: false, tier: inp.tier.clone(), seed: inp.seed, is_public: is_public(bt) });
        }
        // ---- programme
        let gross_guess: f32 = bt.program.iter().map(|p| room_type(rs, &p.room).target_area_m2 * p.scale * p.count.max(1.0)).sum::<f32>() * 1.3;
        let (mut w, mut d) = match (inp.width, inp.depth) {
            (Some(w), Some(d)) => (w, d),
            _ => {
                let mut per_floor = (gross_guess / floors as f32).max(bt.area_m2[0]).min(bt.area_m2[1].max(bt.area_m2[0])) * grow * tier.house_scale.max(0.5);
                if per_floor > MAX_PLANNED_FLOOR_M2 * grow {
                    self.notes.push(format!("A floor of about {:.0} m²: a representative wing of {:.0} m² is planned in detail.", per_floor, MAX_PLANNED_FLOOR_M2));
                    per_floor = MAX_PLANNED_FLOOR_M2 * grow;
                }
                let asp = self.rng.range(bt.aspect).clamp(0.2, 4.0);
                let w = (per_floor * asp).sqrt();
                (w, per_floor / w)
            }
        };
        // occupant load from the rooms people use (the programme), not the gross footprint, so it does not grow with a bigger plan
        let occupants = if bt.m2_per_occupant > 0.0 { ((gross_guess / 1.3).min(w * d * floors as f32) / bt.m2_per_occupant).ceil().max(1.0) as u32 } else { (bedrooms as f32 * 1.7).ceil().max(1.0) as u32 };
        let mut reqs: Vec<Req> = vec![];
        let public = is_public(bt);
        // with no room for a court or a chamber there is one room to live and work in, as poor houses had
        let tight = if trim >= 7 { 0.4 } else if trim >= 5 { 0.6 } else { 1.0 };
        let main_room = bt.program.iter().map(|p| p.room.as_str()).find(|k| !matches!(*k, "courtyard" | "atrium")).unwrap_or("");
        for p in &bt.program {
            let rt = room_type(rs, &p.room);
            let mut n = p.count + p.per_bedroom * bedrooms as f32;
            if p.per_occupants > 0.0 {
                n += (occupants as f32 / p.per_occupants).floor();
            }
            let mut n = n.round().max(0.0) as u32;
            if trim < 2 && (p.room == "bathroom" || p.room == "shower_room") && tier.bathrooms_per_bedroom > 0.0 && n > 0 {
                n = n.max((bedrooms as f32 * tier.bathrooms_per_bedroom).ceil() as u32);
            }
            n = n.min(p.max);
            if trim >= 1 && p.optional {
                continue;
            }
            if trim >= 2 && !p.room.contains("bedroom") {
                n = n.min(1);
            }
            let needed = |k: &str| !matches!(k, "wc" | "study" | "library_room" | "laundry" | "dining" | "garage" | "storage" | "entry" | "lobby");
            if trim >= 4 && p.room != bt.program[0].room && !needed(&p.room) {
                continue;
            }
            // (a chamber goes up the ladder to the loft over a shop)
            let loft = p.room == "chamber" && floors > 1 && trim < 7;
            if trim >= 5 && p.room != main_room && !loft && matches!(p.room.as_str(), "courtyard" | "atrium" | "chamber" | "byre" | "cubiculum" | "triclinium" | "tablinum" | "cookhouse" | "privy" | "hall_living" | "shop") {
                continue;
            }
            let room = if trim >= 4 && p.room == "kitchen_diner" { "kitchen" } else { p.room.as_str() };
            let rt = room_type(rs, room);
            let floor = match p.floor.as_str() {
                "ground" => 0,
                "upper" => -2,
                "every" => -3,
                _ => -1,
            };
            let area = rt.target_area_m2 * p.scale * tier.house_scale.clamp(0.6, 2.0).sqrt();
            let item = Req { kind: room.into(), area, min_area: rt.min_area_m2 * tight, min_w: if tight < 1.0 { rt.min_width_m.min(1.9) } else { rt.min_width_m }, floor, optional: p.optional, fixtures: None };
            if floor == -3 {
                for f in 0..floors {
                    reqs.push(Req { floor: f as i32, ..item.clone() });
                }
            } else {
                for _ in 0..n {
                    reqs.push(item.clone());
                }
            }
        }
        // washrooms from fixture ratios
        let (per_wc, _per_lav) = fixture_ratio(&bt.occupancy);
        let mut wcs = 0;
        let has_wet = reqs.iter().any(|r| matches!(r.kind.as_str(), "washroom" | "wc" | "accessible_wc" | "latrine_roman" | "privy" | "squat_wc" | "bathroom" | "shower_room"));
        if per_wc > 0.0 && !has_wet {
            wcs = (occupants as f32 / per_wc).ceil().max(1.0) as u32;
            match rs.services.sanitation.as_str() {
                "sewer" => {
                    let per_floor = wcs.div_ceil(floors).max(1);
                    for f in 0..floors {
                        if per_floor > ir.separate_washrooms_from_wc {
                            // pairs of washrooms of at most 8 stalls each
                            let pairs = per_floor.div_ceil(16).max(1);
                            let stalls = per_floor.div_ceil(2 * pairs);
                            for _ in 0..2 * pairs {
                                let area = (stalls as f32 * 2.2 + 6.0).max(8.0);
                                reqs.push(Req { kind: "washroom".into(), area, min_area: area * 0.85, min_w: 2.6, floor: f as i32, optional: false, fixtures: Some(stalls) });
                            }
                            if ir.accessible {
                                reqs.push(Req { kind: "accessible_wc".into(), area: 5.0, min_area: 4.4, min_w: 2.0, floor: f as i32, optional: false, fixtures: None });
                            }
                        } else {
                            for _ in 0..per_floor {
                                let k = if ir.accessible { "accessible_wc" } else { "wc" };
                                let rt = room_type(rs, k);
                                reqs.push(Req { kind: k.into(), area: rt.target_area_m2, min_area: rt.min_area_m2, min_w: rt.min_width_m, floor: f as i32, optional: false, fixtures: None });
                            }
                        }
                    }
                }
                // people in a small shop went to the public latrine down the street
                "latrine" if w * d * floors as f32 >= 110.0 && trim < 5 => reqs.push(Req { kind: "latrine_roman".into(), area: 10.0, min_area: 8.0, min_w: 2.4, floor: 0, optional: false, fixtures: None }),
                "privy" | "pit" => reqs.push(Req { kind: "privy".into(), area: 1.4, min_area: 1.0, min_w: 0.9, floor: 0, optional: false, fixtures: None }),
                _ => {}
            }
            // fixture ratios are a plumbing code: without sewers there is one latrine or privy, or none
            if rs.services.sanitation != "sewer" {
                wcs = 0;
            }
        }
        // lifts
        // (codes excuse small buildings: under four storeys of less than 280 m², as a shop with a flat over it)
        let lift = ir.accessible && floors > ir.lift_above_floors.max(1) && (public && w * d >= 280.0 || floors >= 4);
        // ---- floor assignment
        let mut per: Vec<Vec<Req>> = vec![vec![]; floors as usize];
        let mut load = vec![0.0f32; floors as usize];
        let mut pending = vec![];
        for r in reqs {
            match r.floor {
                f if f >= 0 => {
                    let f = (f as usize).min(floors as usize - 1);
                    load[f] += r.area;
                    per[f].push(r);
                }
                _ => pending.push(r),
            }
        }
        pending.sort_by(|a, b| b.area.partial_cmp(&a.area).unwrap());
        for r in pending {
            let range: Vec<usize> = if r.floor == -2 && floors > 1 { (1..floors as usize).collect() } else { (0..floors as usize).collect() };
            let f = *range.iter().min_by(|a, b| load[**a].partial_cmp(&load[**b]).unwrap()).unwrap();
            load[f] += r.area;
            per[f].push(r);
        }
        // grow the footprint if a floor's programme cannot fit
        if inp.width.is_none() {
            let circ = match bt.plan.as_str() {
                "corridor" => 1.35,
                "hall" => 1.1,
                "courtyard" => 1.8,
                _ => 1.12,
            };
            let need = load.iter().cloned().fold(0.0, f32::max) * circ + if floors > 1 { 12.0 } else { 0.0 } + if lift { 6.0 } else { 0.0 };
            if w * d < need {
                let f = (need / (w * d)).sqrt();
                w *= f;
                d *= f;
            }
        }
        let t = ir.exterior_wall_m;
        let wi = ir.interior_wall_m;
        let mut plan = BuildingPlan {
            name: String::new(), year: rs.year, technology: 0.0, building: inp.building.clone(),
            label: bt.label.clone(),
            plan: bt.plan.clone(),
            width: r3(w),
            depth: r3(d),
            floors,
            floor_height_m: fh,
            exterior_wall_m: t,
            interior_wall_m: wi,
            occupants,
            bedrooms,
            wcs_required: wcs,
            levels: (0..floors).map(|i| Level { index: i, y: r3(i as f32 * fh), rooms: vec![], doors: vec![], windows: vec![], items: vec![], railings: vec![], voids: vec![], void_r: vec![] }).collect(),
            stairs: vec![],
            notes: vec![],
            is_unit: false,
            tier: inp.tier.clone(),
            seed: inp.seed,
            is_public: is_public(bt),
        };
        // before building codes a steep ladder stair led up from a small shop or workshop
        let mut stairs = ir.stairs.clone();
        if trim >= 5 && !ir.accessible {
            stairs.kind = "ladder".into();
            stairs.min_width_m = stairs.min_width_m.min(0.75);
        }
        let spec = stair_spec(&stairs, fh, public && trim < 5, floors);
        // a narrow house with no room for a corridor has its rooms one behind the other
        let layout = if trim >= 5 && (bt.plan == "courtyard" || bt.plan == "corridor" && w < 9.5 && trim % 2 == 1) { "row" } else { bt.plan.as_str() };
        if floors > 1 && !lift && per[0].iter().filter(|r| matches!(r.kind.as_str(), "shop" | "taproom")).count() == 1 {
            let (blank, notes) = (plan.clone(), self.notes.clone());
            match self.shopfront(&mut plan, &per, &spec).and_then(|_| self.finish(&mut plan, public)) {
                Ok(()) => {
                    plan.notes.append(&mut self.notes);
                    return Ok(plan);
                }
                Err(e) if std::env::var("ARCH_DEBUG").is_ok() => eprintln!("    shopfront: {e}"),
                Err(_) => {}
            }
            plan = blank;
            self.notes = notes;
        }
        match layout {
            "courtyard" => self.courtyard(&mut plan, &per[0])?,
            "row" | "single" => self.row(&mut plan, &per, &spec)?,
            _ => {
                let blank = plan.clone();
                if self.great_room(&mut plan, &per) && self.finish(&mut plan, public).is_ok() {
                    plan.notes.append(&mut self.notes);
                    return Ok(plan);
                }
                plan = blank;
                // the better layouts first, the plain one if they do not work out: homes put the stair behind a
                // front room, other buildings fill their floors
                let homely = !public && floors > 1 && !lift && self.bt.plan == "corridor";
                let tries: Vec<(bool, f32)> = if homely { vec![(true, 0.0)] } else { vec![(false, 1.0), (false, 1.4), (false, 2.0)] };
                let blank = plan.clone();
                let notes = self.notes.clone();
                // a wide building has its corridor along it, with rooms of a sensible depth to the front and the back
                if !homely && self.bt.plan == "corridor" && w > d * 1.1 && d > 10.0 {
                    let trades = self.trades.clone();
                    for (_, fill) in &tries {
                        self.fill = *fill;
                        self.turned = true;
                        (plan.width, plan.depth) = (blank.depth, blank.width);
                        let laid = self.corridor(&mut plan, &per, &spec, lift, public, false);
                        self.turned = false;
                        turn_plan(&mut plan);
                        match laid.and_then(|_| self.front_door(&mut plan)).and_then(|_| self.finish(&mut plan, public)) {
                            Ok(()) => {
                                plan.notes.append(&mut self.notes);
                                return Ok(plan);
                            }
                            Err(e) if std::env::var("ARCH_DEBUG").is_ok() => eprintln!("    along the front: {e}"),
                            Err(_) => {}
                        }
                        plan = blank.clone();
                        self.notes = notes.clone();
                        self.trades = trades.clone();
                    }
                }
                for (set_back, fill) in tries {
                    self.fill = fill;
                    self.added = 0;
                    if self.corridor(&mut plan, &per, &spec, lift, public, set_back).and_then(|_| self.finish(&mut plan, public)).is_ok() {
                        plan.notes.append(&mut self.notes);
                        return Ok(plan);
                    }
                    plan = blank.clone();
                    self.notes = notes.clone();
                    if !homely && self.added == 0 {
                        break;
                    }
                }
                self.fill = 0.0;
                self.corridor(&mut plan, &per, &spec, lift, public, false)?
            }
        }
        self.finish(&mut plan, public)?;
        plan.notes.append(&mut self.notes);
        Ok(plan)
    }

    /// A room for a requirement; washrooms carry their stall count in the label.
    fn req_room(&self, level: u32, n: usize, q: &Req, r: Rect) -> Room {
        let mut room = self.new_room(level, n, &q.kind, r);
        if let Some(fx) = q.fixtures {
            room.label = format!("{} ({} stalls)", room.label, fx);
        }
        room
    }

    pub(super) fn new_room(&self, level: u32, n: usize, kind: &str, r: Rect) -> Room {
        let rt = room_type(self.rs, kind);
        Room { id: format!("L{level}R{n}"), kind: kind.into(), label: rt.label.clone(), rect: r.arr(), area_m2: r3(r.area()), outdoor: kind == "courtyard" || rt.outdoor, open: rt.open, lux_target: rt.lux, lux_planned: 0.0, lumens: 0.0, unit: None, dept: String::new(), zone: String::new(), r }
    }

    /// Pack rooms along an interval of a strip. Returns (kind, from, to) along the strip.
    fn pack(&mut self, len: f32, depth: f32, rooms: &mut Vec<Req>, lo: f32) -> Result<Vec<(Req, f32, f32)>, String> {
        let wi = self.rs.interior.interior_wall_m;
        let mut out = vec![];
        if rooms.is_empty() {
            return Ok(out);
        }
        let len_of = |r: &Req, target: bool| -> f32 {
            let a = if target { r.area } else { r.min_area };
            r.min_w.max(a / depth.max(0.5))
        };
        // drop optional rooms while the minimum lengths do not fit
        loop {
            // walls between rooms only: the strip's ends are already walls
            let need: f32 = rooms.iter().map(|r| len_of(r, false) + wi).sum::<f32>() - wi;
            if need <= len + 1e-3 {
                break;
            }
            if let Some(i) = rooms.iter().enumerate().filter(|(_, r)| r.optional).max_by(|a, b| a.1.area.partial_cmp(&b.1.area).unwrap()).map(|(i, _)| i) {
                let r = rooms.remove(i);
                self.notes.push(format!("Left out an optional {} to fit.", room_type(self.rs, &r.kind).label.to_lowercase()));
                continue;
            }
            if std::env::var("ARCH_DEBUG").is_ok() {
                eprintln!("    pack: {:?} depth {depth:.1}", rooms.iter().map(|r| (r.kind.as_str(), r.min_w, r.min_area)).collect::<Vec<_>>());
            }
            return Err(format!("rooms need {need:.1} m of a {len:.1} m strip"));
        }
        let mins: Vec<f32> = rooms.iter().map(|r| len_of(r, false)).collect();
        let tg: Vec<f32> = rooms.iter().map(|r| len_of(r, true)).collect();
        let free = len - (rooms.len() as f32 - 1.0) * wi;
        let sum_min: f32 = mins.iter().sum();
        let sum_t: f32 = tg.iter().sum();
        let lens: Vec<f32> = if sum_t <= free {
            // spare room: share it out by target size, little of it to rooms that gain nothing from it
            let share: Vec<f32> = rooms.iter().zip(&tg).map(|(r, t)| if room_type(self.rs, &r.kind).wet || r.kind == "storage" { t * 0.15 } else { *t }).collect();
            let all: f32 = share.iter().sum();
            tg.iter().zip(&share).map(|(t, s)| t + (free - sum_t) * s / all.max(1e-3)).collect()
        } else {
            let f = ((free - sum_min) / (sum_t - sum_min).max(1e-3)).clamp(0.0, 1.0);
            mins.iter().zip(&tg).map(|(m, t)| m + (t - m) * f).collect()
        };
        let mut s = lo;
        for (r, l) in rooms.drain(..).zip(lens) {
            out.push((r, s, s + l));
            s += l + wi;
        }
        Ok(out)
    }

    // ------------------------------------------------------------ corridor and hall

    fn corridor(&mut self, plan: &mut BuildingPlan, per: &[Vec<Req>], spec: &StairSpec, lift: bool, public: bool, set_back: bool) -> Result<(), String> {
        let rs = self.rs;
        let ir = &rs.interior;
        let t = ir.exterior_wall_m;
        let wi = ir.interior_wall_m;
        let (w, d) = (plan.width, plan.depth);
        let doors = &ir.doors;
        let entrance_kind = if public { "public" } else { "entrance" };
        let ew = doors.get(entrance_kind).map(|x| x.width_m).unwrap_or(0.9);
        let hall_plan = self.bt.plan == "hall";
        let mut cw = if public { ir.public_corridor_width_m } else { ir.corridor_width_m }.max(ew + 0.3).max(if ir.accessible && public { ir.turning_circle_m } else { 0.0 });
        let spine_kind = if hall_plan { per[0].first().map(|r| r.kind.clone()) } else { None };
        let mut ground: Vec<Req> = per[0].clone();
        if let Some(k) = &spine_kind {
            let rt = room_type(rs, k);
            if let Some(i) = ground.iter().position(|r| &r.kind == k) {
                let r = ground.remove(i);
                cw = cw.max(rt.min_width_m).max(r.area / (d - 2.0 * t)).min((w - 2.0 * t) * 0.5);
            }
        }
        let iw = w - 2.0 * t;
        let id = d - 2.0 * t;
        let homely = !public && !hall_plan;
        if homely {
            // a home's hall is its entrance: wide enough to take a coat off in, where the rooms can spare it
            ground.retain(|r| r.kind != "entry");
            let want: f32 = match super::furniture::tier_index(&plan.tier) { 0 | 1 => 1.0, 2 => 1.3, _ => 1.6 };
            if iw - want - 2.0 * wi >= 2.0 * 3.4 {
                cw = cw.max(want);
            }
        }
        let max_min_w = per.iter().flatten().map(|r| r.min_w).fold(2.4f32, f32::max);
        let two_sided = (iw - cw - 2.0 * wi) * 0.5 >= max_min_w.max(3.2).max(spec.across.min(3.0));
        let (left, right) = if two_sided {
            let sw = (iw - cw - 2.0 * wi) * 0.5;
            (Some(Rect::new(t, t, t + sw, d - t)), Rect::new(t + sw + cw + 2.0 * wi, t, w - t, d - t))
        } else {
            (None, Rect::new(t + cw + wi, t, w - t, d - t))
        };
        if self.turned && left.is_none() {
            return Err("too shallow for rooms on both sides of a corridor".into());
        }
        let corr = match left {
            Some(l) => Rect::new(l.x1 + wi, t, l.x1 + wi + cw, d - t),
            None => Rect::new(t, t, t + cw, d - t),
        };
        if right.w() < 1.5 {
            return Err("footprint too narrow for rooms beside a corridor".into());
        }
        // fixed slots: stairs at the front of the right strip, lift at the front of the left, a second stair at the back
        let mut fixed_r: Vec<(String, f32, f32)> = vec![];
        let mut fixed_l: Vec<(String, f32, f32)> = vec![];
        let floors = plan.floors;
        let second = floors > 1 && public && (plan.occupants / floors) > ir.second_stair_occupants;
        if floors > 1 {
            if right.w() + 1e-3 < spec.across {
                return Err(format!("strip {:.2} m is narrower than the stair ({:.2} m)", right.w(), spec.across));
            }
            let spare = id - spec.along;
            let front = if set_back { (id * 0.36).clamp(3.3, 5.0) } else { 0.0 };
            if set_back && spare - front < 3.0 {
                return Err("building too short for a room before the stair".into());
            }
            let z0 = t + front + if set_back { wi } else { 0.0 };
            fixed_r.push(("stair".into(), z0, z0 + spec.along));
            if second {
                fixed_r.push(("stair".into(), d - t - spec.along, d - t));
            }
        }
        if lift {
            let (lw, ld) = (2.1, 2.3);
            match left {
                Some(l) if l.w() >= lw && !self.turned => fixed_l.push(("lift".into(), t, t + ld)),
                _ => {
                    let z0 = fixed_r.iter().map(|f| f.2).fold(t, f32::max) + wi;
                    fixed_r.push(("lift".into(), z0, z0 + ld));
                }
            }
        }
        for f in &fixed_r {
            if f.2 > d - t + 1e-3 {
                return Err("building too short for its stairs".into());
            }
        }
        // with the corridor along the front the way in is through the middle of the front rooms: a lobby or a passage
        let mut way_in = None;
        if self.turned {
            let i = ground.iter().position(|r| matches!(r.kind.as_str(), "lobby" | "entry" | "waiting" | "taproom" | "shop"));
            let (kind, len) = match (i.map(|i| ground.remove(i)), left) {
                (Some(r), Some(l)) => (r.kind.clone(), r.min_w.max(r.area / l.w()).clamp(3.0, (id * 0.4).max(3.0))),
                _ => ("vestibule".to_string(), if public { 3.0 } else { 2.2 }),
            };
            way_in = Some((kind, d * 0.5 - len * 0.5, d * 0.5 + len * 0.5));
        }
        for (li, reqs0) in per.iter().enumerate() {
            let level = li as u32;
            let mut reqs = if li == 0 { ground.clone() } else { reqs0.clone() };
            let mut fixed_l = fixed_l.clone();
            fixed_l.extend(way_in.clone().filter(|_| li == 0));
            let mut rooms: Vec<Room> = vec![];
            let mut n = 0;
            // corridor (or the hall's spine room)
            let ck = if li == 0 { spine_kind.clone().unwrap_or("corridor".into()) } else if spine_kind.is_some() { "landing".into() } else { "corridor".into() };
            rooms.push(self.new_room(level, n, &ck, corr));
            n += 1;
            // strips: intervals between fixed slots
            let strips: Vec<(Rect, &Vec<(String, f32, f32)>, bool)> = match left {
                Some(l) => vec![(l, &fixed_l, true), (right, &fixed_r, false)],
                None => vec![(right, &fixed_r, false)],
            };
            let mut intervals: Vec<(Rect, f32, f32, bool)> = vec![];
            for (s, fixed, is_left) in &strips {
                let mut cur = s.z0;
                let mut fs = (*fixed).clone();
                fs.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
                for (k, a, b) in fs {
                    if a - cur > 0.5 {
                        intervals.push((*s, cur, a - wi, *is_left));
                    }
                    let rr = if k == "stair" {
                        if *is_left { Rect::new(s.x1 - spec.across, a, s.x1, b) } else { Rect::new(s.x0, a, s.x0 + spec.across, b) }
                    } else if k != "lift" {
                        Rect::new(s.x0, a, s.x1, b)
                    } else if *is_left {
                        Rect::new(s.x1 - 2.1, a, s.x1, b)
                    } else {
                        Rect::new(s.x0, a, s.x0 + 2.1, b)
                    };
                    rooms.push(self.new_room(level, n, &k, rr));
                    n += 1;
                    // the rest of the strip beside a stair or lift is left as a service shaft
                    // (a room there would have no wall on the corridor)
                    cur = b + wi;
                }
                if s.z1 - cur > 0.5 {
                    intervals.push((*s, cur, s.z1, *is_left));
                }
            }
            // the strip beside a home's stair opens off the next room: a store, or the main bedroom's own bathroom
            let slot = homely.then(|| rooms.iter().find(|r| r.kind == "stair").map(|r| r.r)).flatten();
            let annex = slot.map(|q| Rect::new(q.x1 + wi, q.z0, right.x1, q.z1)).filter(|a| a.w() >= 1.2);
            let mut ensuite = None;
            if let Some(a) = annex.filter(|a| li > 0 && a.w() >= 1.7 && a.area() >= 4.0 && set_back) {
                let baths = reqs.iter().filter(|r| r.kind == "bathroom" || r.kind == "shower_room").count();
                if baths >= 2 && reqs.iter().any(|r| r.kind == "master_bedroom" || r.kind == "suite") {
                    let i = reqs.iter().position(|r| r.kind == "bathroom" || r.kind == "shower_room").unwrap();
                    ensuite = Some((reqs.remove(i), a));
                }
            }
            let below: Vec<Rect> = if li > 0 { plan.levels[li - 1].rooms.iter().filter(|r| room_type(rs, &r.kind).wet).map(|r| r.r).collect() } else { vec![] };
            // a big floor holds as many flats, guest rooms, offices or classrooms as there is room for
            let floor_area: f32 = intervals.iter().map(|(s, a, b, _)| s.w() * (b - a)).sum();
            if self.fill > 0.0 {
                let fill = self.fill;
                // a flat's rooms stand side by side along the outside wall: it needs that much frontage
                let deep = intervals.iter().map(|i| i.0.w()).fold(0.0, f32::max);
                for r in reqs.iter_mut() {
                    r.min_area = r.min_area.max(unit_front(rs, &room_type(rs, &r.kind).unit) * deep);
                    r.area = r.area.max(r.min_area);
                }
                // the manager's office of a warehouse stays one
                let offices = reqs.iter().filter(|r| matches!(r.kind.as_str(), "office" | "open_office")).count() > 1;
                let repeats = |r: &Req| !room_type(rs, &r.kind).unit.is_empty() || offices && r.kind == "office" || matches!(r.kind.as_str(), "guest_room" | "open_office" | "classroom" | "ward" | "meeting_room");
                let more: Vec<Req> = reqs.iter().filter(|r| repeats(r)).cloned().collect();
                let mut have: f32 = reqs.iter().map(|r| r.area * if repeats(r) { fill } else { 1.0 }).sum();
                let before = reqs.len();
                while let Some(r) = more.get((reqs.len() - before) % more.len().max(1)).filter(|r| reqs.len() < 16 && have + r.area * fill < floor_area * 0.85) {
                    have += r.area * fill;
                    reqs.push(Req { optional: true, ..r.clone() });
                }
                if reqs.len() > before {
                    self.added += reqs.len() - before;
                    for r in reqs.iter_mut().filter(|r| repeats(r)) {
                        r.area *= fill;
                        r.min_area = r.min_area.max(r.area * 0.9);
                    }
                }
            }
            let reqs_have_bed = reqs.iter().any(|r| r.kind == "bedroom");
            let mut bins = self.arrange(std::mem::take(&mut reqs), &intervals, li == 0, &below, slot.filter(|_| ensuite.is_some()), d)?;
            for (i, (s, a, b, _)) in intervals.iter().enumerate() {
                let mut bin = std::mem::take(&mut bins[i]);
                // washrooms alone in a long strip: the rest of it is an office where there are offices, else a store
                let small = |r: &Req| room_type(rs, &r.kind).wet && room_type(rs, &r.kind).unit.is_empty() || r.kind == "storage";
                let used: f32 = bin.iter().map(|r| r.min_w.max(r.area / s.w()) + wi).sum();
                if !homely && !bin.is_empty() && bin.iter().all(small) && b - a - used > 4.0 {
                    let k = if per.iter().flatten().any(|r| r.kind.contains("office")) { "office" } else { "storage" };
                    let rt = room_type(rs, k);
                    bin.push(Req { kind: k.into(), area: rt.target_area_m2.max((b - a - used) * s.w() * 0.8), min_area: rt.min_area_m2, min_w: rt.min_width_m, floor: li as i32, optional: true, fixtures: None });
                }
                let packed = self.pack(b - a, s.w(), &mut bin, *a)?;
                if packed.is_empty() && b - a >= 1.0 {
                    let rr = Rect::new(s.x0, *a, s.x1, *b);
                    // a whole room's worth to spare upstairs in a home is a spare bedroom
                    let spare = li > 0 && homely && self.bt.category == "residential" && rr.w() >= 2.8 && rr.d() >= 2.8 && reqs_have_bed;
                    rooms.push(self.new_room(level, n, if spare { "bedroom" } else { "storage" }, rr));
                    n += 1;
                }
                // a small room does not run the whole depth of the building: what is behind it is a store of the
                // room next door
                let hosts: Vec<bool> = packed.iter().map(|(r, ..)| {
                    let rt = room_type(rs, &r.kind);
                    !rt.wet && rt.unit.is_empty() && !matches!(r.kind.as_str(), "storage" | "stair" | "lift")
                }).collect();
                for (k, (r, z0, z1)) in packed.into_iter().enumerate() {
                    let mut rr = Rect::new(s.x0, z0, s.x1, z1.min(*b));
                    let rt = room_type(rs, &r.kind);
                    let deep = (r.area * 1.5 / rr.d()).max(2.6).max(rr.d());
                    if !rt.daylight && rt.unit.is_empty() && r.fixtures.is_none() && rr.d() >= 1.2 && rr.w() > rr.d() * 2.2 && rr.w() - deep > 1.2 + wi && (k > 0 && hosts[k - 1] || hosts.get(k + 1) == Some(&true)) {
                        let back = if s.x0 >= corr.x1 {
                            let q = Rect::new(rr.x0 + deep + wi, rr.z0, rr.x1, rr.z1);
                            rr.x1 = rr.x0 + deep;
                            q
                        } else {
                            let q = Rect::new(rr.x0, rr.z0, rr.x1 - deep - wi, rr.z1);
                            rr.x0 = rr.x1 - deep;
                            q
                        };
                        rooms.push(self.new_room(level, n, "storage", back));
                        n += 1;
                    }
                    rooms.push(self.req_room(level, n, &r, rr));
                    n += 1;
                }
            }
            if let Some((q, a)) = ensuite {
                rooms.push(self.req_room(level, n, &q, a));
            } else if let Some(a) = annex {
                rooms.push(self.new_room(level, n, "storage", a));
            }
            plan.levels[li].rooms = rooms;
        }
        // doors: every room to the corridor; entrance and rear exit
        for li in 0..plan.levels.len() {
            let corr_id = plan.levels[li].rooms[0].id.clone();
            let corr_r = plan.levels[li].rooms[0].r;
            let rooms = plan.levels[li].rooms.clone();
            for room in rooms.iter().skip(1) {
                let Some(e) = room.r.shared_edge(&corr_r, wi) else { continue };
                if room.kind == "stair" {
                    continue; // stair openings are made with the stair
                }
                self.add_door(plan, li, &room.id, &corr_id, e, room, true);
            }
            for a in rooms.iter().skip(1).filter(|r| r.kind != "stair" && r.kind != "lift" && r.r.shared_edge(&corr_r, wi).is_none()) {
                // a room behind another, or beside the stair
                let bath = room_type(rs, &a.kind).wet;
                let host = rooms.iter().skip(1).filter(|r| r.id != a.id && r.unit.is_none() && room_type(rs, &r.kind).unit.is_empty()).filter_map(|r| a.r.shared_edge(&r.r, wi).filter(|e| e.len() > 1.0).map(|e| (r, e))).max_by_key(|(r, _)| match r.kind.as_str() {
                    "master_bedroom" | "suite" => 5,
                    "kitchen" | "kitchen_diner" | "laundry" => 4,
                    "bedroom" | "garage" | "workshop" | "shop" => 3,
                    "wc" | "bathroom" | "shower_room" | "accessible_wc" | "storage" | "stair" | "lift" => 0,
                    _ => 2,
                });
                match host {
                    Some((h, e)) if !bath || matches!(h.kind.as_str(), "master_bedroom" | "suite") => self.add_door(plan, li, &a.id, &h.id.clone(), e, a, true),
                    _ if bath => return Err("the main bedroom is not by its bathroom".into()),
                    _ => {
                        let id = a.id.clone();
                        plan.levels[li].rooms.retain(|r| r.id != id);
                    }
                }
            }
            if li == 0 {
                // cars come in from the front
                if let (Some(g), Some(dk)) = (rooms.iter().find(|r| r.kind == "garage" && (r.r.z0 - t).abs() < 0.02), doors.get("garage")) {
                    let width = dk.width_m.min(g.r.w() - 0.4);
                    plan.levels[0].doors.push(Door { kind: "garage".into(), a: g.id.clone(), b: "outside".into(), axis: Axis::X, at: 0.0, centre: r3(g.r.centre().x), width: r3(width), height: dk.height_m, open: false, swing_into: g.id.clone() });
                }
                let e = Edge { axis: Axis::X, at: t * 0.5, lo: corr_r.x0, hi: corr_r.x1 };
                let mid = (e.lo + e.hi) * 0.5;
                let dk = doors.get(entrance_kind).cloned().unwrap_or_default();
                plan.levels[0].doors.push(Door { kind: entrance_kind.into(), a: corr_id.clone(), b: "outside".into(), axis: Axis::X, at: 0.0, centre: r3(mid), width: dk.width_m.min(e.len() - 0.2), height: dk.height_m, open: false, swing_into: corr_id.clone() });
                if public || self.bt.category != "residential" {
                    let dk = doors.get("fire_exit").cloned().unwrap_or_default();
                    plan.levels[0].doors.push(Door { kind: "fire_exit".into(), a: corr_id.clone(), b: "outside".into(), axis: Axis::X, at: d, centre: r3(mid), width: dk.width_m.min(e.len() - 0.2), height: dk.height_m, open: false, swing_into: "outside".into() });
                }
            }
        }
        self.stairs(plan, spec)?;
        Ok(())
    }

    /// Share a floor's rooms among the intervals of its strips and put each in order, by improving a first guess
    /// one swap or move at a time. What counts: public rooms by the front door and private ones away from it,
    /// kitchens by dining rooms, wet rooms together and over those below, garages on the street, sensible shapes.
    fn arrange(&mut self, reqs: Vec<Req>, intervals: &[(Rect, f32, f32, bool)], ground: bool, below: &[Rect], by_stair: Option<Rect>, depth: f32) -> Result<Vec<Vec<Req>>, String> {
        let rs = self.rs;
        let wi = rs.interior.interior_wall_m;
        let mut reqs = reqs;
        reqs.sort_by(|a, b| b.area.partial_cmp(&a.area).unwrap());
        let mut bins: Vec<Vec<usize>> = vec![vec![]; intervals.len()];
        let mut used = vec![0.0f32; intervals.len()];
        for (k, r) in reqs.iter().enumerate() {
            let fit = |i: &usize| intervals[*i].0.w() + 1e-3 >= r.min_w;
            let spare = |i: usize| (intervals[i].2 - intervals[i].1) - used[i] - r.min_w.max(r.area / intervals[i].0.w());
            match (0..intervals.len()).filter(fit).max_by(|a, b| spare(*a).total_cmp(&spare(*b))) {
                Some(i) => {
                    used[i] += r.min_w.max(r.area / intervals[i].0.w()) + wi;
                    bins[i].push(k);
                }
                None if r.optional => {}
                None => return Err(format!("a {} needs {:.1} m width", room_type(rs, &r.kind).label.to_lowercase(), r.min_w)),
            }
        }
        struct Kind {
            wet: bool,
            /// 0 at the front door .. 1 at the far end, and how much it matters
            place: (f32, f32),
        }
        let kinds: Vec<Kind> = reqs.iter().map(|r| {
            let rt = room_type(rs, &r.kind);
            let place = match (r.kind.as_str(), rt.privacy.as_str()) {
                ("living" | "shop" | "lobby" | "waiting" | "office", _) => (0.0, 1.5),
                ("garage", _) => (0.0, 2.0),
                ("kitchen" | "kitchen_diner" | "commercial_kitchen", _) => (0.8, 0.8),
                ("wc", _) => (0.4, 0.3),
                (_, "public") => (0.2, 0.6),
                (_, "service") => (0.9, 0.5),
                _ => (0.8, if ground { 1.0 } else { 0.1 }),
            };
            Kind { wet: rt.wet, place }
        }).collect();
        // (points for being next door)
        let friends = |a: &str, b: &str| -> f32 {
            let one = |a: &str, b: &str| match (a, b) {
                ("kitchen", "dining") | ("commercial_kitchen", "dining_hall" | "taproom") | ("cookhouse", "great_hall" | "buttery") => 2.5,
                ("kitchen_diner" | "dining", "living") => 1.0,
                ("laundry" | "storage" | "buttery", "kitchen" | "kitchen_diner" | "cookhouse") | ("laundry", "garage") => 0.8,
                ("bathroom" | "shower_room", "master_bedroom") => 0.6,
                ("bathroom" | "wc" | "shower_room", "dining" | "living") => -0.5,
                _ => 0.0,
            };
            one(a, b) + one(b, a)
        };
        let cost = |bins: &[Vec<usize>]| -> f32 {
            let mut c = 0.0;
            let mut at: Vec<(usize, usize, f32, f32)> = vec![];
            for (i, bin) in bins.iter().enumerate() {
                let (s, a, b, _) = &intervals[i];
                let len = b - a + wi;
                let min: f32 = bin.iter().map(|k| reqs[*k].min_w.max(reqs[*k].min_area / s.w()) + wi).sum();
                let want: f32 = bin.iter().map(|k| reqs[*k].min_w.max(reqs[*k].area / s.w()) + wi).sum();
                c += (min - len).max(0.0) * 60.0;
                if !bin.is_empty() {
                    c += (want / len).ln().abs() * 2.0;
                } else if len > 2.0 {
                    c += 2.0 + len * 0.3;
                }
                let k0 = len / want.max(0.1);
                let mut z = *a;
                for k in bin {
                    if s.w() + 1e-3 < reqs[*k].min_w {
                        c += 200.0;
                    }
                    let l = (reqs[*k].min_w.max(reqs[*k].area / s.w()) + wi) * k0;
                    at.push((*k, i, z, z + l));
                    let shape = (l / s.w()).max(s.w() / l);
                    c += (shape - 1.7).max(0.0) * 0.7;
                    z += l;
                }
            }
            for (n, (k, i, z0, z1)) in at.iter().enumerate() {
                let kd = &kinds[*k];
                let u = (z0 + z1) * 0.5 / depth;
                c += (u - kd.place.0).abs() * kd.place.1 * 2.0;
                if reqs[*k].kind == "garage" && ground && *z0 > 1.0 {
                    c += 6.0;
                }
                if let Some(q) = by_stair {
                    // the main bedroom shares a wall with its bathroom beside the stair
                    if matches!(reqs[*k].kind.as_str(), "master_bedroom" | "suite") && !(intervals[*i].0.x1 > q.x1 && ((z0 - q.z1).abs() < 0.4 || (z1 - q.z0).abs() < 0.4)) {
                        c += 25.0;
                    }
                }
                let mut wet_by = false;
                for (m, (k2, i2, a0, a1)) in at.iter().enumerate() {
                    let next = i == i2 && (m == n + 1 || n == m + 1);
                    let across = i != i2 && a0.max(*z0) + 0.8 < a1.min(*z1);
                    wet_by |= next && kinds[*k2].wet;
                    if m > n && (next || across) {
                        c -= friends(&reqs[*k].kind, &reqs[*k2].kind) * if next { 1.0 } else { 0.6 };
                    }
                }
                if kd.wet {
                    let s = &intervals[*i].0;
                    let stacked = below.is_empty() || below.iter().any(|b| b.x0 < s.x1 && s.x0 < b.x1 && b.z0.max(*z0) + 0.4 < b.z1.min(*z1));
                    c += if wet_by { 0.0 } else { 0.7 } + if stacked { 0.0 } else { 1.2 };
                }
            }
            c
        };
        let n: usize = bins.iter().map(|b| b.len()).sum();
        let mut now = cost(&bins);
        let pick = |rng: &mut Rng, bins: &[Vec<usize>]| {
            let mut q = rng.int(0, n as i64 - 1) as usize;
            let mut i = 0;
            while q >= bins[i].len() {
                q -= bins[i].len();
                i += 1;
            }
            (i, q)
        };
        if n >= 2 {
            let steps = (n * n * 25).clamp(200, 2500);
            let mut top = (now, bins.clone());
            for step in 0..steps {
                let mut next = bins.clone();
                let (i, q) = pick(&mut self.rng, &next);
                if self.rng.chance(0.5) {
                    let (j, r) = pick(&mut self.rng, &next);
                    let (a, b) = (next[i][q], next[j][r]);
                    next[i][q] = b;
                    next[j][r] = a;
                } else {
                    let k = next[i].remove(q);
                    let j = self.rng.int(0, next.len() as i64 - 1) as usize;
                    let at = self.rng.int(0, next[j].len() as i64) as usize;
                    next[j].insert(at, k);
                }
                let c = cost(&next);
                // cooling: early on a small step back is allowed
                let heat = 1.2 * (1.0 - step as f32 / steps as f32).powi(2);
                if c < now + heat * self.rng.f() {
                    now = c;
                    bins = next;
                    if now < top.0 {
                        top = (now, bins.clone());
                    }
                }
            }
            bins = top.1;
        }
        Ok(bins.into_iter().map(|b| b.into_iter().map(|k| reqs[k].clone()).collect()).collect())
    }

    fn add_door(&mut self, plan: &mut BuildingPlan, li: usize, room_id: &str, other: &str, e: Edge, room: &Room, near_lo: bool) {
        let rt = room_type(self.rs, &room.kind);
        let mut kind = rt.door.clone();
        if !self.rs.interior.doors.contains_key(&kind) {
            kind = "interior".into();
        }
        let dk = self.rs.interior.doors.get(&kind).cloned().unwrap_or_default();
        let open = rt.open || room.unit.is_some() && false;
        let width = if open { (e.len() - 0.3).min(2.4).max(dk.width_m.min(e.len() - 0.2)) } else { dk.width_m };
        let jamb = 0.1 + dk.latch_clear_m;
        if e.len() < width + 0.2 {
            self.notes.push(format!("{} has no room for its door", rt.label));
            return;
        }
        let c = if open || room.unit.is_some() {
            (e.lo + e.hi) * 0.5
        } else if near_lo {
            (e.lo + jamb + width * 0.5).min(e.hi - 0.1 - width * 0.5)
        } else {
            (e.hi - jamb - width * 0.5).max(e.lo + 0.1 + width * 0.5)
        };
        plan.levels[li].doors.push(Door { kind, a: room_id.into(), b: other.into(), axis: e.axis, at: r3(e.at), centre: r3(c), width: r3(width), height: dk.height_m, open, swing_into: room_id.into() });
    }

    // ------------------------------------------------------------ great room

    /// One great room entered from the front, its washrooms, stores and offices side by side behind it: churches
    /// and halls, shops and restaurants. False, and nothing planned, where the building is not of that kind.
    fn great_room(&mut self, plan: &mut BuildingPlan, per: &[Vec<Req>]) -> bool {
        let rs = self.rs;
        let ir = &rs.interior;
        let (t, wi) = (ir.exterior_wall_m, ir.interior_wall_m);
        let (w, d) = (plan.width, plan.depth);
        let iw = w - 2.0 * t;
        let all: f32 = per[0].iter().map(|r| r.area).sum();
        let shop = self.bt.plan == "corridor" && per[0].iter().any(|r| matches!(r.kind.as_str(), "sales_floor" | "dining_hall" | "taproom" | "warehouse_floor" | "factory_floor" | "hangar") && r.area > all * 0.4);
        // a hangar is one hall behind its gate, not a corridor with rooms to either side
        let shop = shop || matches!(plan.building.as_str(), "hangar" | "works_hall");
        if self.bt.plan != "single" && !shop || plan.floors != 1 || per[0].len() < 2 {
            return false;
        }
        let mut rest = per[0].clone();
        let main = (0..rest.len()).max_by(|a, b| rest[*a].area.total_cmp(&rest[*b].area)).unwrap();
        let main = rest.remove(main);
        rest.sort_by_key(|r| room_type(rs, &r.kind).wet as u8);
        let min_w = |r: &Req, bd: f32| r.min_w.max(if room_type(rs, &r.kind).wet { 1.5 } else { 0.0 }).max(r.min_area / bd);
        let walls = wi * (rest.len() - 1) as f32;
        let area: f32 = rest.iter().map(|r| r.area).sum();
        let mut bd = (area / (iw - walls).max(1.0)).max(rest.iter().map(|r| r.min_w).fold(2.2, f32::max));
        while rest.iter().map(|r| min_w(r, bd)).sum::<f32>() + walls > iw && bd < d * 0.4 {
            bd += 0.25;
        }
        let need: f32 = rest.iter().map(|r| min_w(r, bd)).sum();
        let hall = Rect::new(t, t, w - t, d - t - bd - wi);
        if need + walls <= iw + 1e-3 && hall.d() >= main.min_w {
            let spare = (iw - walls - need) / rest.iter().map(|r| r.area).sum::<f32>();
            plan.levels[0].rooms.push(self.req_room(0, 0, &main, hall));
            let mut x = t;
            for (n, r) in rest.iter().enumerate() {
                let l = min_w(r, bd) + spare * r.area;
                let room = self.req_room(0, n + 1, r, Rect::new(x, hall.z1 + wi, x + l, d - t));
                x += l + wi;
                // doors keep to the sides: the middle of the wall is the altar's
                let right = room.r.centre().x > w * 0.5;
                if let Some(e) = room.r.shared_edge(&hall, wi) {
                    self.add_door(plan, 0, &room.id, "L0R0", e, &room, !right);
                }
                plan.levels[0].rooms.push(room);
            }
            let ek = if is_public(self.bt) { "public" } else { "entrance" };
            let dk = ir.doors.get(ek).cloned().unwrap_or_default();
            plan.levels[0].doors.push(Door { kind: ek.into(), a: "L0R0".into(), b: "outside".into(), axis: Axis::X, at: 0.0, centre: r3(w * 0.5), width: r3(dk.width_m.min(iw - 0.4)), height: dk.height_m, open: false, swing_into: "L0R0".into() });
            if let Some(r) = plan.levels[0].rooms.get(1).filter(|r| shop && !room_type(rs, &r.kind).wet).cloned() {
                // staff, deliveries and a second way out through the stores
                let dk = ir.doors.get("fire_exit").cloned().unwrap_or_default();
                let centre = r.r.centre().x;
                plan.levels[0].doors.push(Door { kind: "fire_exit".into(), a: r.id.clone(), b: "outside".into(), axis: Axis::X, at: d, centre: r3(centre), width: dk.width_m.min(r.r.w() - 0.4), height: dk.height_m, open: false, swing_into: "outside".into() });
            }
            return true;
        }
        false
    }

    // ------------------------------------------------------------ shopfront

    /// A shop or taproom across the whole front of the ground floor with a stair hall and the stores behind it. Upstairs
    /// the hall runs forward to a big front room over the shop, with the other rooms along both sides.
    fn shopfront(&mut self, plan: &mut BuildingPlan, per: &[Vec<Req>], spec: &StairSpec) -> Result<(), String> {
        let rs = self.rs;
        let ir = &rs.interior;
        let (t, wi) = (ir.exterior_wall_m, ir.interior_wall_m);
        let (w, d) = (plan.width, plan.depth);
        let iw = w - 2.0 * t;
        let public = is_public(self.bt);
        let door_w = ir.doors.get("interior").map(|x| x.width_m).unwrap_or(0.8);
        let hall_w = ir.corridor_width_m.max(door_w + 0.35);
        let strip = iw - spec.across - hall_w - 2.0 * wi;
        let mut ground = per[0].clone();
        let i = ground.iter().position(|r| matches!(r.kind.as_str(), "shop" | "taproom")).ok_or("no shop")?;
        let shop = ground.remove(i);
        let wide = |list: &[Req]| list.iter().map(|r| r.min_w).fold(1.6f32, f32::max);
        if strip < wide(&ground) {
            return Err("too narrow for rooms beside the stair hall".into());
        }
        let long = |r: &Req, across: f32| r.min_w.max(r.min_area / across);
        let run = |list: &[Req], across: f32| list.iter().map(|r| long(r, across) + wi).sum::<f32>() - wi;
        // behind: at least the stair, or what the stores need; no more than half the house goes to them
        let mut back = spec.along.max(run(&ground, strip));
        if d - 2.0 * t - back - wi > iw * 1.7 {
            back = d - 2.0 * t - wi - iw * 1.7;
        }
        let z0 = d - t - back;
        let shop_d = z0 - wi - t;
        if shop_d < shop.min_w.max(shop.min_area / iw) || shop_d < 3.0 {
            return Err("no depth for a shop before the stair".into());
        }
        // which side the stair is on
        let flip = self.rng.chance(0.5);
        let at = |x0: f32, z0: f32, x1: f32, z1: f32| if flip { Rect::new(w - x1, z0, w - x0, z1) } else { Rect::new(x0, z0, x1, z1) };
        let (sx, hx) = (w - t - spec.across, w - t - spec.across - wi - hall_w);
        for (li, reqs) in per.iter().enumerate() {
            let level = li as u32;
            let mut rooms: Vec<Room> = vec![];
            // (room, near end of the edge its door keeps to)
            let mut doors: Vec<usize> = vec![];
            let stair = at(sx, z0, w - t, z0 + spec.along);
            let (front, side, mut strip_rooms, z1) = if li == 0 {
                (shop.clone(), vec![], ground.clone(), z0 - wi)
            } else {
                let mut all = reqs.clone();
                if all.is_empty() {
                    all.push(Req { kind: "storage".into(), area: 8.0, min_area: 3.0, min_w: 1.5, floor: li as i32, optional: false, fixtures: None });
                }
                let big = (0..all.len()).max_by(|a, b| all[*a].area.total_cmp(&all[*b].area)).unwrap();
                let front = all.remove(big);
                all.sort_by(|a, b| a.area.total_cmp(&b.area));
                // some small rooms stand over the shop beside the hall: as many as leave the front room the size it wants
                let mut best: Option<(f32, usize, f32)> = None;
                for k in 0..=all.len().min(3) {
                    let (s, l) = all.split_at(k);
                    if k > 0 && wide(s).max(1.7) > spec.across + 0.01 || !l.is_empty() && wide(l) > strip {
                        continue;
                    }
                    let depth = shop_d - if k > 0 { run(s, spec.across) + wi } else { 0.0 };
                    let left = d - t - (t + depth + wi);
                    if depth < long(&front, iw) || run(l, strip) > left {
                        continue;
                    }
                    let miss = (depth * iw - front.area).abs() + (left * strip - l.iter().map(|r| r.area).sum::<f32>()).abs() * if l.is_empty() { 1.0 } else { 0.4 };
                    if best.is_none_or(|b| miss < b.0) {
                        best = Some((miss, k, depth));
                    }
                }
                let (_, k, depth) = best.ok_or("the rooms upstairs do not fit")?;
                let l = all.split_off(k);
                (front, all, l, t + depth)
            };
            rooms.push(self.req_room(level, 0, &front, at(t, t, w - t, z1)));
            let hall = self.new_room(level, 1, "landing", at(hx, z1 + wi, sx - wi, d - t));
            rooms.push(hall.clone());
            rooms.push(self.new_room(level, 2, "stair", stair));
            let mut n = 3;
            if strip_rooms.is_empty() {
                strip_rooms.push(Req { kind: "storage".into(), area: 6.0, min_area: 2.0, min_w: 1.0, floor: li as i32, optional: false, fixtures: None });
            }
            for (r, a, b) in self.pack(d - t - z1 - wi, strip, &mut strip_rooms, z1 + wi)? {
                rooms.push(self.req_room(level, n, &r, at(t, a, hx - wi, b)));
                doors.push(n);
                n += 1;
            }
            let mut side = side;
            for (r, a, b) in self.pack(z0 - 2.0 * wi - z1, spec.across, &mut side, z1 + wi)? {
                rooms.push(self.req_room(level, n, &r, at(sx, a, w - t, b)));
                doors.push(n);
                n += 1;
            }
            plan.levels[li].rooms = rooms.clone();
            for k in doors {
                let e = rooms[k].r.shared_edge(&hall.r, wi).ok_or("a room without a wall on the hall")?;
                self.add_door(plan, li, &rooms[k].id, &hall.id, e, &rooms[k], true);
            }
            // from the hall into the front room
            let e = rooms[0].r.shared_edge(&hall.r, wi).ok_or("no way from the hall to the front")?;
            let dk = ir.doors.get("interior").cloned().unwrap_or_default();
            plan.levels[li].doors.push(Door { kind: "interior".into(), a: rooms[0].id.clone(), b: hall.id.clone(), axis: e.axis, at: r3(e.at), centre: r3((e.lo + e.hi) * 0.5), width: dk.width_m, height: dk.height_m, open: false, swing_into: rooms[0].id.clone() });
            if li == 0 {
                let ek = if public { "public" } else { "entrance" };
                let dk = ir.doors.get(ek).cloned().unwrap_or_default();
                plan.levels[0].doors.push(Door { kind: ek.into(), a: rooms[0].id.clone(), b: "outside".into(), axis: Axis::X, at: 0.0, centre: r3(w * 0.5), width: r3(dk.width_m.min(iw - 0.4)), height: dk.height_m, open: false, swing_into: rooms[0].id.clone() });
            }
        }
        self.stairs(plan, spec)
    }

    // ------------------------------------------------------------ row

    /// The rooms of a house that is wider than deep, side by side along its front, the largest in the middle with
    /// the front door: cottages and longhouses.
    fn abreast(&mut self, plan: &mut BuildingPlan, reqs: &[Req]) -> Result<(), String> {
        let rs = self.rs;
        let ir = &rs.interior;
        let (t, wi) = (ir.exterior_wall_m, ir.interior_wall_m);
        let (w, d) = (plan.width, plan.depth);
        let mut rooms = reqs.to_vec();
        rooms.sort_by(|a, b| b.area.total_cmp(&a.area));
        // 0 1 2 3 4 by size -> 3 1 0 2 4
        let mut order: std::collections::VecDeque<Req> = Default::default();
        for (i, r) in rooms.into_iter().enumerate() {
            if i % 2 == 1 { order.push_front(r) } else { order.push_back(r) }
        }
        let mut order: Vec<Req> = order.into();
        let packed = self.pack(w - 2.0 * t, d - 2.0 * t, &mut order, t)?;
        let made: Vec<Room> = packed.iter().enumerate().map(|(n, (r, a, b))| self.req_room(0, n, r, Rect::new(*a, t, *b, d - t))).collect();
        let main = (0..made.len()).max_by(|a, b| made[*a].r.area().total_cmp(&made[*b].r.area())).ok_or("no rooms")?;
        for k in 0..made.len().saturating_sub(1) {
            let Some(e) = made[k].r.shared_edge(&made[k + 1].r, wi) else { continue };
            let (into, other) = if k < main { (k, k + 1) } else { (k + 1, k) };
            self.add_door(plan, 0, &made[into].id, &made[other].id, e, &made[into], k < main);
        }
        let ek = if is_public(self.bt) { "public" } else { "entrance" };
        let dk = ir.doors.get(ek).cloned().unwrap_or_default();
        let r = made[main].r;
        let width = dk.width_m.min(r.w() - 0.4);
        let c = (w * 0.5).clamp(r.x0 + width * 0.5 + 0.1, r.x1 - width * 0.5 - 0.1);
        plan.levels[0].doors.push(Door { kind: ek.into(), a: made[main].id.clone(), b: "outside".into(), axis: Axis::X, at: 0.0, centre: r3(c), width: r3(width), height: dk.height_m, open: false, swing_into: made[main].id.clone() });
        plan.levels[0].rooms = made;
        Ok(())
    }

    fn row(&mut self, plan: &mut BuildingPlan, per: &[Vec<Req>], spec: &StairSpec) -> Result<(), String> {
        let rs = self.rs;
        let ir = &rs.interior;
        let t = ir.exterior_wall_m;
        let wi = ir.interior_wall_m;
        let (w, d) = (plan.width, plan.depth);
        let iw = w - 2.0 * t;
        let floors = plan.floors;
        if self.great_room(plan, per) {
            return Ok(());
        }
        if floors == 1 && iw > (d - 2.0 * t) * 1.1 && self.bt.plan != "single" && self.abreast(plan, &per[0]).is_ok() {
            return Ok(());
        }
        // the stair hall: [passage | stair] across the house, after the first room
        let band = if floors > 1 { Some((spec.along, spec.across)) } else { None };
        if let Some((_, across)) = band {
            let dk = ir.doors.get("interior").cloned().unwrap_or_default();
            if iw - across - wi < dk.width_m + 0.3 && spec.kind != "ladder" {
                return Err("house too narrow for a stair beside its passage".into());
            }
        }
        // on the ground floor the first room comes before the stair hall
        let mut levels_rooms: Vec<Vec<Room>> = vec![];
        let band_z0;
        {
            // the biggest ground-floor room goes in front of the stair hall, the rest behind it
            let mut g = per[0].clone();
            // nobody goes through a washroom to reach a room
            g.sort_by_key(|r| room_type(rs, &r.kind).wet as u8);
            if band.is_some() {
                if let Some(i) = (0..g.len()).max_by(|a, b| g[*a].area.partial_cmp(&g[*b].area).unwrap()) {
                    let big = g.remove(i);
                    g.insert(0, big);
                }
            }
            let first = g.first().cloned();
            let rest: Vec<Req> = g.iter().skip(1).cloned().collect();
            let band_len = band.map(|b| b.0).unwrap_or(0.0);
            // with nothing on the ground floor in front of the stair, a store takes the space
            let first = first.or_else(|| band.map(|_| Req { kind: "storage".into(), area: 2.5 * iw, min_area: 2.0, min_w: 1.0, floor: 0, optional: false, fixtures: None }));
            let first_len = first.as_ref().map(|r| r.min_w.max(r.area / iw)).unwrap_or(0.0).max(if band.is_some() { 1.8 } else { 0.0 });
            band_z0 = if band.is_some() { (t + first_len + wi).min(d - t - band_len - 1.0) } else { 0.0 };
            if band.is_some() && band_z0 < t + 1.5 {
                return Err(format!("house too short for a stair hall ({:.1} m deep, the stair needs {:.1} m)", d, band.map(|b| b.0).unwrap_or(0.0)));
            }
            let mut rooms = vec![];
            let mut n = 0;
            if let Some((bl, across)) = band {
                let mut before = first.into_iter().collect::<Vec<_>>();
                let packed = self.pack(band_z0 - wi - t, iw, &mut before, t)?;
                for (r, z0, z1) in packed {
                    rooms.push(self.req_room(0, n, &r, Rect::new(t, z0, w - t, z1)));
                    n += 1;
                }
                let stair = Rect::new(w - t - across, band_z0, w - t, band_z0 + bl);
                let hall = Rect::new(t, band_z0, stair.x0 - wi, band_z0 + bl);
                rooms.push(self.new_room(0, n, "landing", hall));
                n += 1;
                rooms.push(self.new_room(0, n, "stair", stair));
                n += 1;
                let mut after = rest;
                let z_after = band_z0 + bl + wi;
                if d - t - z_after > 0.8 {
                    let packed = self.pack(d - t - z_after, iw, &mut after, z_after)?;
                    if packed.is_empty() {
                        rooms.push(self.new_room(0, n, "storage", Rect::new(t, z_after, w - t, d - t)));
                        n += 1;
                    }
                    for (r, z0, z1) in packed {
                        rooms.push(self.req_room(0, n, &r, Rect::new(t, z0, w - t, z1)));
                        n += 1;
                    }
                } else if !after.is_empty() {
                    return Err("no room behind the stair hall".into());
                }
            } else {
                let mut all = g;
                let packed = self.pack(d - 2.0 * t, iw, &mut all, t)?;
                for (r, z0, z1) in packed {
                    rooms.push(self.req_room(0, n, &r, Rect::new(t, z0, w - t, z1)));
                    n += 1;
                }
            }
            levels_rooms.push(rooms);
        }
        for (li, reqs) in per.iter().enumerate().skip(1) {
            let level = li as u32;
            let (bl, across) = band.unwrap();
            let mut rooms = vec![];
            let mut n = 0;
            let mut front: Vec<Req> = vec![];
            let mut back: Vec<Req> = vec![];
            let front_len = band_z0 - wi - t;
            let back_len = d - t - (band_z0 + bl + wi);
            let mut used_f = 0.0;
            for r in reqs.iter().cloned() {
                let l = r.min_w.max(r.min_area / iw);
                if used_f + l + wi <= front_len + 0.01 && (used_f < back_len || back_len < 1.0) {
                    used_f += l + wi;
                    front.push(r);
                } else {
                    back.push(r);
                }
            }
            for (list, z0, len) in [(&mut front, t, front_len), (&mut back, band_z0 + bl + wi, back_len)] {
                if len < 0.8 {
                    if !list.is_empty() {
                        return Err("upper floor rooms do not fit".into());
                    }
                    continue;
                }
                let packed = self.pack(len, iw, list, z0)?;
                if packed.is_empty() {
                    rooms.push(self.new_room(level, n, "storage", Rect::new(t, z0, w - t, z0 + len)));
                    n += 1;
                }
                for (r, a, b) in packed {
                    rooms.push(self.req_room(level, n, &r, Rect::new(t, a, w - t, b)));
                    n += 1;
                }
            }
            let stair = Rect::new(w - t - across, band_z0, w - t, band_z0 + bl);
            let hall = Rect::new(t, band_z0, stair.x0 - wi, band_z0 + bl);
            rooms.push(self.new_room(level, n, "landing", hall));
            n += 1;
            rooms.push(self.new_room(level, n, "stair", stair));
            levels_rooms.push(rooms);
        }
        // doors: along a passage line on the left; rooms in front of and behind the hall open into it
        let dk = ir.doors.get("interior").cloned().unwrap_or_default();
        let px = t + 0.1 + dk.latch_clear_m + dk.width_m * 0.5;
        for (li, rooms) in levels_rooms.into_iter().enumerate() {
            plan.levels[li].rooms = rooms;
            let rooms = plan.levels[li].rooms.clone();
            let mut sorted: Vec<&Room> = rooms.iter().filter(|r| r.kind != "stair").collect();
            sorted.sort_by(|a, b| a.r.z0.partial_cmp(&b.r.z0).unwrap());
            let hall_idx = sorted.iter().position(|r| r.kind == "landing");
            for k in 0..sorted.len().saturating_sub(1) {
                let (a, b) = (sorted[k], sorted[k + 1]);
                let Some(e) = a.r.shared_edge(&b.r, wi) else { continue };
                // the inner room (away from the hall) gets the door leaf
                let into = match hall_idx {
                    Some(h) if k + 1 <= h => a,
                    _ => b,
                };
                let other = if into.id == a.id { b } else { a };
                let rt = room_type(rs, &into.kind);
                // (the wide door of a shop is the one to the street)
                let kind = if ir.doors.contains_key(&rt.door) && rt.door != "public" { rt.door.clone() } else { "interior".into() };
                let dkk = ir.doors.get(&kind).cloned().unwrap_or_default();
                let open = rt.open || into.kind == "landing";
                let width = if open { dkk.width_m.max(1.0).min(e.len() - 0.3).max((e.len() - 0.1).min(0.8)) } else { dkk.width_m };
                let c = px.max(e.lo + 0.1 + width * 0.5).min(e.hi - 0.1 - width * 0.5);
                plan.levels[li].doors.push(Door { kind, a: into.id.clone(), b: other.id.clone(), axis: e.axis, at: r3(e.at), centre: r3(c), width: r3(width), height: dkk.height_m, open, swing_into: into.id.clone() });
            }
            if li == 0 {
                let first = sorted[0];
                let ek = if is_public(self.bt) { "public" } else { "entrance" };
                let dk = ir.doors.get(ek).cloned().unwrap_or_default();
                let width = dk.width_m.min(iw - 0.4);
                let c = (t + 0.1 + dk.latch_clear_m.min(0.3) + width * 0.5).min(w - t - 0.1 - width * 0.5);
                let c = if self.bt.plan == "single" { w * 0.5 } else { c };
                plan.levels[0].doors.push(Door { kind: ek.into(), a: first.id.clone(), b: "outside".into(), axis: Axis::X, at: 0.0, centre: r3(c), width: r3(width), height: dk.height_m, open: false, swing_into: first.id.clone() });
            }
        }
        self.stairs(plan, spec)?;
        Ok(())
    }

    // ------------------------------------------------------------ courtyard

    fn courtyard(&mut self, plan: &mut BuildingPlan, reqs: &[Req]) -> Result<(), String> {
        let rs = self.rs;
        let ir = &rs.interior;
        let t = ir.exterior_wall_m;
        let wi = ir.interior_wall_m;
        let (w, d) = (plan.width, plan.depth);
        let mut reqs: Vec<Req> = reqs.to_vec();
        let court_req = reqs.iter().position(|r| r.kind == "courtyard").map(|i| reqs.remove(i));
        let ring = reqs.iter().map(|r| r.min_w).fold(3.0f32, f32::max).max(reqs.iter().map(|r| (r.area / 4.0).sqrt()).fold(0.0, f32::max)).min(12.0).min((w.min(d) - 2.0 * t - 2.0 * wi - 6.0) * 0.5).max(3.0);
        let court = Rect::new(t + ring + wi, t + ring + wi, w - t - ring - wi, d - t - ring - wi);
        if court.w() < 3.0 || court.d() < 3.0 {
            return Err("footprint too small for a courtyard".into());
        }
        let _ = court_req;
        let front = Rect::new(t, t, w - t, t + ring);
        let back = Rect::new(t, d - t - ring, w - t, d - t);
        let leftr = Rect::new(t, t + ring + wi, t + ring, d - t - ring - wi);
        let rightr = Rect::new(w - t - ring, t + ring + wi, w - t, d - t - ring - wi);
        let mut rooms = vec![self.new_room(0, 0, "courtyard", court)];
        let mut n = 1;
        // entrance passage through the middle of the front range
        let vw = 2.0f32.max(ir.doors.get("entrance").map(|x| x.width_m + 0.6).unwrap_or(1.6));
        let vx = w * 0.5;
        let vest = Rect::new(vx - vw * 0.5, t, vx + vw * 0.5, t + ring);
        rooms.push(self.new_room(0, n, "vestibule", vest));
        n += 1;
        // rooms that touch the court only along part of an end: they must reach past the corner
        let min_end = ring + wi + ir.doors.get("interior").map(|x| x.width_m).unwrap_or(0.8) + 0.4;
        reqs.sort_by(|a, b| b.area.partial_cmp(&a.area).unwrap());
        let segs: Vec<(Rect, bool, bool)> = vec![
            (Rect::new(front.x0, front.z0, vest.x0 - wi, front.z1), true, false),
            (Rect::new(vest.x1 + wi, front.z0, front.x1, front.z1), false, true),
            (back, true, true),
            (leftr, false, false),
            (rightr, false, false),
        ];
        let mut bins: Vec<Vec<Req>> = vec![vec![]; segs.len()];
        let mut used = vec![0.0f32; segs.len()];
        for r in reqs {
            let mut best: Option<(f32, usize)> = None;
            for (i, (s, _, _)) in segs.iter().enumerate() {
                let along = s.w().max(s.d());
                let across = s.w().min(s.d());
                if across + 1e-3 < r.min_w.min(across) {
                    continue;
                }
                let l = r.min_w.max(r.area / across);
                let spare = along - used[i] - l;
                if best.map(|b| spare > b.0).unwrap_or(true) {
                    best = Some((spare, i));
                }
            }
            if let Some((_, i)) = best {
                let s = segs[i].0;
                used[i] += r.min_w.max(r.area / s.w().min(s.d())) + wi;
                bins[i].push(r);
            }
        }
        for (i, (s, end_lo, end_hi)) in segs.iter().enumerate() {
            let horiz = s.w() >= s.d();
            let along = if horiz { s.w() } else { s.d() };
            let across = if horiz { s.d() } else { s.w() };
            let lo = if horiz { s.x0 } else { s.z0 };
            let mut bin = std::mem::take(&mut bins[i]);
            // the biggest rooms take the ends, which must reach past the corners to the court
            bin.sort_by(|a, b| b.area.partial_cmp(&a.area).unwrap());
            if bin.len() > 2 {
                let second = bin.remove(1);
                bin.push(second);
            }
            let mut packed = self.pack(along, across, &mut bin, lo)?;
            if packed.is_empty() {
                if along >= 1.0 {
                    let k = "storage";
                    packed.push((Req { kind: k.into(), area: along * across, min_area: 0.0, min_w: 1.0, floor: 0, optional: true, fixtures: None }, lo, lo + along));
                } else {
                    continue;
                }
            }
            // end rooms must reach past the corner to touch the court: lengthen them,
            // taking the length from the other rooms in proportion to their slack
            let k = packed.len();
            if k > 1 {
                let min_len = |q: &Req| q.min_w.max(q.min_area / across.max(0.5)).max(0.9);
                let mut lens: Vec<f32> = packed.iter().map(|p| p.2 - p.1).collect();
                let mut need = vec![0.0f32; k];
                if *end_lo {
                    need[0] = (min_end - lens[0]).max(0.0);
                }
                if *end_hi {
                    need[k - 1] = need[k - 1].max(min_end - lens[k - 1]);
                }
                let extra: f32 = need.iter().sum();
                if extra > 0.0 {
                    let slack: Vec<f32> = (0..k).map(|j| if need[j] > 0.0 { 0.0 } else { (lens[j] - min_len(&packed[j].0)).max(0.0) }).collect();
                    let total: f32 = slack.iter().sum();
                    if total < extra {
                        return Err("courtyard range too crowded".into());
                    }
                    for j in 0..k {
                        lens[j] += need[j] - slack[j] * extra / total;
                    }
                    let mut pos = packed[0].1;
                    for j in 0..k {
                        packed[j].1 = pos;
                        packed[j].2 = pos + lens[j];
                        pos += lens[j] + wi;
                    }
                }
            }
            for (r, a, b) in packed {
                if b - a < 0.9 {
                    if std::env::var("ARCH_DEBUG").is_ok() {
                        eprintln!("    crowded: seg {i} along {along:.1} across {across:.1} room {} {a:.1}..{b:.1} min_end {min_end:.1}", r.kind);
                    }
                    return Err("courtyard range too crowded".into());
                }
                let rr = if horiz { Rect::new(a, s.z0, b, s.z1) } else { Rect::new(s.x0, a, s.x1, b) };
                rooms.push(self.req_room(0, n, &r, rr));
                n += 1;
            }
        }
        plan.levels[0].rooms = rooms;
        // doors onto the court; the passage opens to the street
        let rooms = plan.levels[0].rooms.clone();
        let court_room = rooms[0].clone();
        for room in rooms.iter().skip(1) {
            let ce = court_room.r;
            // the edge of this room that faces the court
            let e = if room.r.z1 <= ce.z0 + 0.01 && room.r.x1 > ce.x0 + 0.5 && room.r.x0 < ce.x1 - 0.5 {
                Some(Edge { axis: Axis::X, at: (room.r.z1 + ce.z0) * 0.5, lo: room.r.x0.max(ce.x0), hi: room.r.x1.min(ce.x1) })
            } else if room.r.z0 >= ce.z1 - 0.01 && room.r.x1 > ce.x0 + 0.5 && room.r.x0 < ce.x1 - 0.5 {
                Some(Edge { axis: Axis::X, at: (room.r.z0 + ce.z1) * 0.5, lo: room.r.x0.max(ce.x0), hi: room.r.x1.min(ce.x1) })
            } else if room.r.x1 <= ce.x0 + 0.01 && room.r.z1 > ce.z0 + 0.5 && room.r.z0 < ce.z1 - 0.5 {
                Some(Edge { axis: Axis::Z, at: (room.r.x1 + ce.x0) * 0.5, lo: room.r.z0.max(ce.z0), hi: room.r.z1.min(ce.z1) })
            } else if room.r.x0 >= ce.x1 - 0.01 && room.r.z1 > ce.z0 + 0.5 && room.r.z0 < ce.z1 - 0.5 {
                Some(Edge { axis: Axis::Z, at: (room.r.x0 + ce.x1) * 0.5, lo: room.r.z0.max(ce.z0), hi: room.r.z1.min(ce.z1) })
            } else {
                None
            };
            match e {
                Some(e) => self.add_door(plan, 0, &room.id.clone(), &court_room.id, e, room, false),
                None => return Err(format!("{} does not reach the court", room.label)),
            }
        }
        let vest_room = rooms.iter().find(|r| r.kind == "vestibule").unwrap().clone();
        let dk = ir.doors.get("entrance").cloned().unwrap_or_default();
        plan.levels[0].doors.push(Door { kind: "entrance".into(), a: vest_room.id.clone(), b: "outside".into(), axis: Axis::X, at: 0.0, centre: r3(vx), width: dk.width_m.min(vw - 0.2), height: dk.height_m, open: false, swing_into: vest_room.id.clone() });
        Ok(())
    }

    // ------------------------------------------------------------ stairs

    pub(super) fn stairs(&mut self, plan: &mut BuildingPlan, spec: &StairSpec) -> Result<(), String> {
        let ir = &self.rs.interior;
        let sr = &ir.stairs;
        let wi = ir.interior_wall_m;
        let floors = plan.floors as usize;
        if floors < 2 {
            return Ok(());
        }
        let fh = plan.floor_height_m;
        // every stair slot on level 0 starts a stack
        let slots: Vec<Room> = plan.levels[0].rooms.iter().filter(|r| r.kind == "stair").cloned().collect();
        let hmid = (sr.handrail_height[0] + sr.handrail_height[1]) * 0.5;
        for slot in slots {
            let s = slot.r;
            // which side is open to circulation: the neighbouring corridor/landing
            let corr: Rect = plan.levels[0].rooms.iter().filter(|r| r.kind == "corridor" || r.kind == "landing" || plan.levels[0].rooms[0].id == r.id).find(|r| r.r.shared_edge(&s, wi).is_some()).map(|r| r.r).ok_or("stair without a hall beside it")?;
            let open_low_x = corr.x1 <= s.x0 + 0.01; // corridor on the stair's low-x side
            for f in 0..floors - 1 {
                let y0 = f as f32 * fh;
                let y1 = y0 + fh;
                let mut flights = vec![];
                let mut landings = vec![];
                let mut rails = vec![];
                let l = spec.landing;
                let t = spec.tread;
                match spec.kind.as_str() {
                    "u" => {
                        let w = spec.width;
                        // band B beside the corridor, band A against the outer wall
                        let (bx0, bx1, ax0, ax1) = if open_low_x { (s.x0, s.x0 + w, s.x1 - w, s.x1) } else { (s.x1 - w, s.x1, s.x0, s.x0 + w) };
                        let run1 = (spec.n1 - 1) as f32 * t;
                        let run2 = (spec.n2.max(1) - 1) as f32 * t;
                        let runm = run1.max(run2);
                        let ymid = y0 + spec.n1 as f32 * spec.riser;
                        let fa = Rect::new(ax0, s.z0 + l, ax1, s.z0 + l + run1);
                        let fb = Rect::new(bx0, s.z0 + l, bx1, s.z0 + l + run2);
                        flights.push(Flight { rect: fa.arr(), dir: [0.0, 1.0], y0, y1: ymid, risers: spec.n1, r: fa });
                        flights.push(Flight { rect: fb.arr(), dir: [0.0, -1.0], y0: ymid, y1, risers: spec.n2, r: fb });
                        let lb = Rect::new(s.x0, s.z0, s.x1, s.z0 + l);
                        let lm = Rect::new(s.x0, s.z0 + l + runm, s.x1, s.z0 + 2.0 * l + runm);
                        landings.push(Landing { rect: lb.arr(), y: y0, r: lb });
                        landings.push(Landing { rect: lm.arr(), y: ymid, r: lm });
                        if run2 < runm {
                            let ext = Rect::new(bx0, s.z0 + l + run2, bx1, s.z0 + l + runm);
                            landings.push(Landing { rect: ext.arr(), y: ymid, r: ext });
                        }
                        let inner_a = if open_low_x { ax0 } else { ax1 };
                        let inner_b = if open_low_x { bx1 } else { bx0 };
                        let outer_a = if open_low_x { ax1 } else { ax0 };
                        let outer_b = if open_low_x { bx0 } else { bx1 };
                        let need_rail = spec.n1 >= sr.handrail_min_risers;
                        if need_rail {
                            rails.push(Railing { kind: "handrail".into(), from: [outer_a, y0 + hmid, fa.z0], to: [outer_a, ymid + hmid, fa.z1], height: hmid });
                            rails.push(Railing { kind: "handrail".into(), from: [outer_b, ymid + hmid, fb.z1], to: [outer_b, y1 + hmid, fb.z0], height: hmid });
                        }
                        // the open inner sides: a guard with a rail on top
                        let gh = sr.guard_height_m.max(hmid);
                        rails.push(Railing { kind: "guard".into(), from: [inner_a, y0 + gh, fa.z0], to: [inner_a, ymid + gh, fa.z1], height: gh });
                        rails.push(Railing { kind: "guard".into(), from: [inner_b, ymid + gh, fb.z1], to: [inner_b, y1 + gh, fb.z0], height: gh });
                        if run1 < runm {
                            rails.push(Railing { kind: "guard".into(), from: [inner_a, ymid + gh, fa.z1], to: [inner_a, ymid + gh, s.z0 + l + runm], height: gh });
                        }
                        if run2 < runm {
                            rails.push(Railing { kind: "guard".into(), from: [inner_b, ymid + gh, fb.z1], to: [inner_b, ymid + gh, s.z0 + l + runm], height: gh });
                        }
                        // the upper floor: a hole over everything but the landing strip
                        let void = Rect::new(s.x0, s.z0 + l, s.x1, s.z1);
                        plan.levels[f + 1].void_r.push(void);
                        if f + 2 == floors {
                            // top floor: guard over the drop to flight A
                            let gy = y1 + sr.guard_height_m;
                            rails.push(Railing { kind: "guard".into(), from: [ax0, gy, s.z0 + l], to: [ax1, gy, s.z0 + l], height: sr.guard_height_m });
                        }
                    }
                    "straight" | "ladder" => {
                        let w = spec.width.min(s.w());
                        let (x0, x1) = if open_low_x { (s.x1 - w, s.x1) } else { (s.x0, s.x0 + w) };
                        let run = (spec.risers - 1) as f32 * t;
                        let fl = Rect::new(x0, s.z0 + l, x1, s.z0 + l + run);
                        flights.push(Flight { rect: fl.arr(), dir: [0.0, 1.0], y0, y1, risers: spec.risers, r: fl });
                        let lb = Rect::new(s.x0, s.z0, s.x1, s.z0 + l);
                        let lt = Rect::new(s.x0, fl.z1, s.x1, s.z1);
                        landings.push(Landing { rect: lb.arr(), y: y0, r: lb });
                        landings.push(Landing { rect: lt.arr(), y: y1, r: lt });
                        if spec.risers >= sr.handrail_min_risers && spec.kind != "ladder" {
                            let xr = if open_low_x { x1 } else { x0 };
                            rails.push(Railing { kind: "handrail".into(), from: [xr, y0 + hmid, fl.z0], to: [xr, y1 + hmid, fl.z1], height: hmid });
                            if w >= sr.both_sides_width_m {
                                let xl = if open_low_x { x0 } else { x1 };
                                rails.push(Railing { kind: "handrail".into(), from: [xl, y0 + hmid, fl.z0], to: [xl, y1 + hmid, fl.z1], height: hmid });
                            }
                        }
                        // open side toward the hall where the slot is wider than the flight
                        if s.w() - w > 0.05 {
                            let xo = if open_low_x { x0 } else { x1 };
                            let gh = sr.guard_height_m.max(hmid);
                            rails.push(Railing { kind: "guard".into(), from: [xo, y0 + gh, fl.z0], to: [xo, y1 + gh, fl.z1], height: gh });
                        }
                        let void = Rect::new(s.x0, s.z0 + l, s.x1, fl.z1);
                        plan.levels[f + 1].void_r.push(void);
                        let gy = y1 + sr.guard_height_m;
                        rails.push(Railing { kind: "guard".into(), from: [s.x0, gy, s.z0 + l], to: [s.x1, gy, s.z0 + l], height: sr.guard_height_m });
                        if s.w() - w > 0.05 {
                            let xo = if open_low_x { x0 } else { x1 };
                            rails.push(Railing { kind: "guard".into(), from: [xo, gy, s.z0 + l], to: [xo, gy, fl.z1], height: sr.guard_height_m });
                        }
                    }
                    _ => {}
                }
                plan.stairs.push(Stair { kind: spec.kind.clone(), from_level: f as u32, to_level: f as u32 + 1, slot: s.arr(), width: spec.width, risers: spec.risers, riser_m: r3(spec.riser), tread_m: r3(spec.tread), flights, landings, railings: rails, slot_r: s });
            }
            // openings from the hall to the landings
            for f in 0..floors {
                let lvl = &plan.levels[f];
                let Some(st) = lvl.rooms.iter().find(|r| r.kind == "stair" && r.r.overlaps(&s.shrink(0.05))).cloned() else { continue };
                let Some(hall) = lvl.rooms.iter().find(|r| (r.kind == "corridor" || r.kind == "landing" || lvl.rooms[0].id == r.id) && r.r.shared_edge(&s, wi).is_some()).cloned() else { continue };
                let e = st.r.shared_edge(&hall.r, wi).unwrap();
                // open along the landing strip (front end) of the slot
                let lo = e.lo.max(s.z0);
                let hi = match spec.kind.as_str() {
                    "u" => (s.z0 + spec.landing).min(e.hi),
                    _ => (s.z0 + spec.landing).min(e.hi),
                };
                let (lo, hi) = if spec.kind != "u" && f > 0 { ((s.z1 - spec.landing).max(e.lo), s.z1.min(e.hi)) } else { (lo, hi) };
                if e.axis == Axis::Z && hi - lo > 0.6 {
                    plan.levels[f].doors.push(Door { kind: "opening".into(), a: st.id.clone(), b: hall.id.clone(), axis: Axis::Z, at: r3(e.at), centre: r3((lo + hi) * 0.5), width: r3(hi - lo - 0.1), height: 2.1, open: true, swing_into: st.id.clone() });
                } else if e.axis == Axis::X {
                    let c = (e.lo + e.hi) * 0.5;
                    plan.levels[f].doors.push(Door { kind: "opening".into(), a: st.id.clone(), b: hall.id.clone(), axis: Axis::X, at: r3(e.at), centre: r3(c), width: r3((e.len() - 0.1).min(spec.width)), height: 2.1, open: true, swing_into: st.id.clone() });
                }
            }
        }
        for lvl in plan.levels.iter_mut() {
            lvl.voids = lvl.void_r.iter().map(|r| r.arr()).collect();
        }
        Ok(())
    }

    // ------------------------------------------------------------ units, windows, furniture, lights

    /// A building that stands in a town has its front door in the middle of its front, where its steps and path are:
    /// the way in moves there, into the room behind it.
    fn middle_door(&self, plan: &mut BuildingPlan) -> Result<(), String> {
        let (t, mid) = (self.rs.interior.exterior_wall_m, plan.width * 0.5);
        let ground = &mut plan.levels[0];
        let Some(k) = ground.doors.iter().position(|d| d.b == "outside" && d.axis == Axis::X && d.at == 0.0) else { return Ok(()) };
        let half = ground.doors[k].width * 0.5 + 0.12;
        if (ground.doors[k].centre - mid).abs() < 0.3 {
            return Ok(());
        }
        // the room with the middle of the front, or with a spot a step beside it
        let spot = ground.rooms.iter().filter(|r| (r.r.z0 - t).abs() < 0.05 && r.r.w() > half * 2.0 && r.kind != "stair" && r.kind != "garage" && !room_type(self.rs, &r.kind).wet)
            .map(|r| (r, mid.clamp(r.r.x0 + half, r.r.x1 - half)))
            .min_by(|a, b| (a.1 - mid).abs().total_cmp(&(b.1 - mid).abs()))
            .filter(|s| (s.1 - mid).abs() < 0.9);
        let Some((room, c)) = spot.map(|(r, c)| (r.id.clone(), c)) else {
            // the last tries take a door elsewhere rather than no rooms at all
            return if self.trim < 6 { Err("no room for the front door in the middle of the front".into()) } else { Ok(()) };
        };
        let door = &mut ground.doors[k];
        door.centre = r3(c);
        door.swing_into = room.clone();
        door.a = room;
        Ok(())
    }

    /// The doors of a plan whose corridor was laid along the front: the way in through the room in the middle of the
    /// front, and at the ends of the corridor ways out in case of fire, or none.
    fn front_door(&self, plan: &mut BuildingPlan) -> Result<(), String> {
        let ir = &self.rs.interior;
        let t = ir.exterior_wall_m;
        let mid = plan.width * 0.5;
        let ground = &mut plan.levels[0];
        let room = ground.rooms.iter().find(|r| (r.r.z0 - t).abs() < 0.05 && r.r.x0 < mid && r.r.x1 > mid).cloned().ok_or("no room behind the front door")?;
        let exits = is_public(self.bt) || self.bt.category != "residential";
        ground.doors.retain(|d| d.b != "outside" || exits);
        let out = ir.doors.get("fire_exit").cloned().unwrap_or_default();
        for d in ground.doors.iter_mut().filter(|d| d.b == "outside" && d.kind != "fire_exit") {
            (d.kind, d.width, d.height, d.swing_into) = ("fire_exit".into(), out.width_m.min(d.width), out.height_m, "outside".into());
        }
        let ek = if is_public(self.bt) { "public" } else { "entrance" };
        let dk = ir.doors.get(ek).cloned().unwrap_or_default();
        ground.doors.insert(0, Door { kind: ek.into(), a: room.id.clone(), b: "outside".into(), axis: Axis::X, at: 0.0, centre: r3(mid), width: r3(dk.width_m.min(room.r.w() - 0.4)), height: dk.height_m, open: false, swing_into: room.id.clone() });
        Ok(())
    }

    pub(super) fn finish(&mut self, plan: &mut BuildingPlan, public: bool) -> Result<(), String> {
        let rs = self.rs;
        let ir = &rs.interior;
        let t = ir.exterior_wall_m;
        let (w, d) = (plan.width, plan.depth);
        let outer = Rect::new(t, t, w - t, d - t);
        let _ = public;
        if self.fixed {
            self.middle_door(plan)?;
        }
        for li in 0..plan.levels.len() {
            // units
            for ri in 0..plan.levels[li].rooms.len() {
                let rt = room_type(rs, &plan.levels[li].rooms[ri].kind);
                if rt.unit.is_empty() {
                    continue;
                }
                let room = plan.levels[li].rooms[ri].clone();
                let Some(door) = plan.levels[li].doors.iter().find(|dd| dd.a == room.id).cloned() else { continue };
                let unit = self.unit(&rt.unit, &room, &door, outer)?;
                plan.levels[li].rooms[ri].unit = Some(Box::new(unit));
            }
            // windows
            let rooms = plan.levels[li].rooms.clone();
            let courts: Vec<Rect> = rooms.iter().filter(|r| r.outdoor).map(|r| r.r).collect();
            for room in &rooms {
                let rt = room_type(rs, &room.kind);
                // a hall behind a gate: panes in the leaves, strips high up in the sides
                if let Some(g) = super::halls::gate(&plan.building, &room.kind, room.rect, plan.floor_height_m) {
                    let mut add = |axis, at, centre: f32, width: f32, sill, head| plan.levels[li].windows.push(Window { room: room.id.clone(), axis, at, centre: r3(centre), width: r3(width), sill, head, faces: "outside".into() });
                    for (c, w) in g.panes() {
                        add(Axis::X, 0.0, c, w, g.pane[0], g.pane[1]);
                    }
                    let n = (d / 6.0).round().max(1.0);
                    let bw = d / n;
                    let tall = (g.h * 0.16).min(1.2);
                    for c in (0..n as i32).step_by(2).map(|j| (j as f32 + 0.5) * bw).filter(|c| c - bw * 0.35 > room.r.z0 + 0.3 && c + bw * 0.35 < room.r.z1 - 0.3) {
                        add(Axis::Z, 0.0, c, bw * 0.7, r3(g.h - 0.4 - tall), r3(g.h - 0.4));
                        add(Axis::Z, w, c, bw * 0.7, r3(g.h - 0.4 - tall), r3(g.h - 0.4));
                    }
                    continue;
                }
                // homes light their bathrooms and halls too, with one small or high window
                let small = !public && !rt.daylight && (matches!(room.kind.as_str(), "bathroom" | "shower_room" | "wc" | "laundry") || li > 0 && matches!(room.kind.as_str(), "corridor" | "landing"));
                if !rt.daylight && !small || room.outdoor || room.unit.is_some() || ir.window_head_m <= ir.window_sill_m + 0.2 {
                    continue;
                }
                let hall = matches!(room.kind.as_str(), "corridor" | "landing");
                let sill = if small && !hall { ir.window_sill_m.max(ir.window_head_m - 0.85) } else { ir.window_sill_m };
                let h = ir.window_head_m - sill;
                // halls of worship are lit from high up
                let lofty = matches!(room.kind.as_str(), "nave" | "prayer_hall") && plan.floor_height_m > 4.5;
                let (sill, h) = if lofty { (2.0, plan.floor_height_m * 0.78 - 2.0) } else { (sill, h) };
                let need = if small { 0.6 * h } else { rt.window_ratio * room.r.area() };
                let mut edges: Vec<(Edge, String)> = vec![];
                let r = room.r;
                // front and back first: the sides may be party walls
                if (r.z0 - outer.z0).abs() < 0.02 {
                    edges.push((Edge { axis: Axis::X, at: 0.0, lo: r.x0, hi: r.x1 }, "outside".into()));
                }
                if (r.z1 - outer.z1).abs() < 0.02 {
                    edges.push((Edge { axis: Axis::X, at: d, lo: r.x0, hi: r.x1 }, "outside".into()));
                }
                if (r.x0 - outer.x0).abs() < 0.02 {
                    edges.push((Edge { axis: Axis::Z, at: 0.0, lo: r.z0, hi: r.z1 }, "outside".into()));
                }
                if (r.x1 - outer.x1).abs() < 0.02 {
                    edges.push((Edge { axis: Axis::Z, at: w, lo: r.z0, hi: r.z1 }, "outside".into()));
                }
                for c in &courts {
                    if let Some(e) = r.shared_edge(c, ir.interior_wall_m) {
                        edges.push((e, "courtyard".into()));
                    }
                }
                let mut left = need;
                for (e, faces) in edges {
                    if left <= 0.0 && !lofty {
                        break;
                    }
                    // stay clear of doors on this wall
                    let busy: Vec<(f32, f32)> = plan.levels[li].doors.iter().filter(|dd| dd.axis == e.axis && (dd.at - e.at).abs() < t + 0.2).map(|dd| (dd.centre - dd.width * 0.5 - 0.3, dd.centre + dd.width * 0.5 + 0.3)).collect();
                    // even windows in even bays
                    let room_for = e.len() - 0.9;
                    if room_for < 0.5 {
                        continue;
                    }
                    let want = (left / h).max(0.6);
                    // a tall one in every bay of a church, elsewhere what the floor needs
                    let n = if lofty { (e.len() / 5.0).round().max(want / 0.9) } else { want / 1.8 }.ceil().max(1.0).min(((room_for + 0.6) / 1.2).floor().max(1.0)) as usize;
                    let ww = if lofty { 0.9 } else { want / n as f32 }.clamp(0.6, 1.8).min((room_for - (n as f32 - 1.0) * 0.6) / n as f32);
                    if ww < 0.5 {
                        continue;
                    }
                    for i in 0..n {
                        let bay = e.len() / n as f32;
                        let (b0, b1) = (e.lo + bay * i as f32, e.lo + bay * (i + 1) as f32);
                        let mid = (b0 + b1) * 0.5;
                        // slide within the bay past a door
                        let slide = (0..=((bay * 0.5 / 0.15) as i32)).flat_map(|k| [mid + k as f32 * 0.15, mid - k as f32 * 0.15]);
                        let free = |c: &f32| {
                            let (a, b) = (c - ww * 0.5, c + ww * 0.5);
                            a >= b0.max(e.lo + 0.4) - 1e-3 && b <= b1.min(e.hi - 0.4) + 1e-3 && !busy.iter().any(|(x, y)| a < *y && *x < b)
                        };
                        let Some(c) = slide.into_iter().find(free) else { continue };
                        plan.levels[li].windows.push(Window { room: room.id.clone(), axis: e.axis, at: r3(e.at), centre: r3(c), width: r3(ww), sill, head: sill + h, faces: faces.clone() });
                        left -= ww * h;
                    }
                }
            }
            // every shop takes up its trade
            for room in plan.levels[li].rooms.iter_mut().filter(|r| r.kind == "shop") {
                if let Some(t) = (!self.trades.is_empty()).then(|| self.trades.remove(0)).filter(|t| !t.is_empty()) {
                    room.kind = super::trades::room_kind(&t);
                    room.label = room_type(self.rs, &room.kind).label;
                }
            }
            // an office with space for a team is one
            for room in plan.levels[li].rooms.iter_mut().filter(|r| r.kind == "office" && r.r.area() > 30.0 || r.kind == "meeting" && r.r.area() > 60.0) {
                if rs.rooms.contains_key("open_office") && rs.furniture.contains_key("workstation") && room.r.min_side() > 4.2 {
                    room.kind = "open_office".into();
                    room.label = room_type(rs, "open_office").label;
                }
            }
            // furniture and lights
            for ri in 0..plan.levels[li].rooms.len() {
                let room = plan.levels[li].rooms[ri].clone();
                if room.unit.is_some() || matches!(room.kind.as_str(), "stair" | "lift") {
                    continue;
                }
                let doors: Vec<Door> = plan.levels[li].doors.iter().filter(|dd| dd.a == room.id || dd.b == room.id).cloned().collect();
                let wins: Vec<Window> = plan.levels[li].windows.iter().filter(|x| x.room == room.id).cloned().collect();
                let fixtures = room.label.split('(').nth(1).and_then(|s| s.split(' ').next()).and_then(|s| s.parse::<u32>().ok());
                let (items, lumens, missing) = self.furnish(&room, &doors, &wins, fixtures);
                match missing {
                    Some(m) if self.trim >= 3 => self.notes.push(format!("{}: {m}; left out.", room.label)),
                    Some(m) => return Err(format!("{}: {m}", room.label)),
                    None => {}
                }
                let lux = if room.r.area() > 0.0 { lumens * ir.light.efficiency / room.r.area() } else { 0.0 };
                plan.levels[li].rooms[ri].lux_planned = r3(lux);
                plan.levels[li].rooms[ri].lumens = r3(lumens);
                plan.levels[li].items.extend(items);
            }
        }
        Ok(())
    }

    fn unit(&mut self, key: &str, room: &Room, door: &Door, _outer: Rect) -> Result<UnitPlan, String> {
        let rs = self.rs;
        let ubt = rs.buildings.get(key).ok_or(format!("unknown unit '{key}'"))?;
        let r = room.r;
        // unit frame: z' from the door wall into the room, x' along that wall
        let (origin, ux, uz, uw, ud) = match door.axis {
            Axis::Z => {
                if (door.at - r.x1).abs() < (door.at - r.x0).abs() {
                    ([r.x1, r.z1], [0.0, -1.0], [-1.0, 0.0], r.d(), r.w())
                } else {
                    ([r.x0, r.z0], [0.0, 1.0], [1.0, 0.0], r.d(), r.w())
                }
            }
            Axis::X => {
                if (door.at - r.z1).abs() < (door.at - r.z0).abs() {
                    ([r.x0, r.z1], [1.0, 0.0], [0.0, -1.0], r.w(), r.d())
                } else {
                    ([r.x1, r.z0], [-1.0, 0.0], [0.0, 1.0], r.w(), r.d())
                }
            }
        };
        let mut sub = rs.clone();
        sub.interior.exterior_wall_m = 0.0;
        let tier = String::new();
        let seed = self.rng.next_u64();
        let mut cx = Ctx { rs: &sub, bt: ubt, rng: Rng::new(seed), notes: vec![], fill: 0.0, added: 0, trim: 0, turned: false, fixed: false, trades: vec![] };
        let plan = cx.suite(key, ubt, uw, ud, &tier)?;
        Ok(UnitPlan { origin, ux, uz, plan })
    }

    /// Apartment or suite: an entrance hall across the front, rooms behind it
    /// against the outside wall (one room: the bathroom sits beside the hall).
    fn suite(&mut self, key: &str, bt: &BuildingType, w: f32, d: f32, tier: &str) -> Result<BuildingPlan, String> {
        let rs = self.rs;
        let ir = &rs.interior;
        let wi = ir.interior_wall_m;
        let trs = rs.tiers.get(tier).cloned().unwrap_or_default();
        let bedrooms = self.rng.int(bt.bedrooms[0] as i64, bt.bedrooms[1].max(bt.bedrooms[0]) as i64).max(0) as u32;
        let mut reqs: Vec<Req> = vec![];
        for p in &bt.program {
            let rt = room_type(rs, &p.room);
            let n = (p.count + p.per_bedroom * bedrooms as f32).round().max(0.0) as u32;
            for _ in 0..n.min(p.max) {
                reqs.push(Req { kind: p.room.clone(), area: rt.target_area_m2 * p.scale, min_area: rt.min_area_m2, min_w: rt.min_width_m, floor: 0, optional: p.optional, fixtures: None });
            }
        }
        let _ = trs;
        let hall_d = ir.corridor_width_m.max(1.1).max(room_type(rs, "entry").min_width_m);
        let mut plan = BuildingPlan { name: String::new(), year: rs.year, technology: 0.0, building: key.into(), label: bt.label.clone(), plan: "suite".into(), width: r3(w), depth: r3(d), floors: 1, floor_height_m: 2.8, exterior_wall_m: 0.0, interior_wall_m: wi, occupants: (bedrooms as f32 * 1.7).ceil() as u32, bedrooms, wcs_required: 0, levels: vec![Level { index: 0, y: 0.0, rooms: vec![], doors: vec![], windows: vec![], items: vec![], railings: vec![], voids: vec![], void_r: vec![] }], stairs: vec![], notes: vec![], is_unit: true, tier: tier.into(), seed: 0, is_public: false };
        let back_depth = d - hall_d - wi;
        let mut back: Vec<Req> = reqs.iter().filter(|r| room_type(rs, &r.kind).daylight || reqs.len() > 2).cloned().collect();
        let mut beside: Vec<Req> = reqs.iter().filter(|r| !(room_type(rs, &r.kind).daylight || reqs.len() > 2)).cloned().collect();
        if back_depth < 2.4 {
            return Err("unit too shallow".into());
        }
        let mut rooms = vec![];
        let mut n = 0;
        // hall (with the bathroom beside it when there is only one main room)
        let beside_len: f32 = beside.iter().map(|r| r.min_w.max(r.area / hall_d.max(r.min_w))).sum();
        let hall_depth = if beside.is_empty() { hall_d } else { hall_d.max(beside.iter().map(|r| r.min_w).fold(0.0, f32::max)).max(beside.iter().map(|r| r.min_area / 1.8).fold(0.0, f32::max).sqrt() * 1.2) };
        let hall_depth = if beside.is_empty() { hall_depth } else { hall_depth.max(2.2) };
        let hall_w = w - if beside.is_empty() { 0.0 } else { beside_len.max(1.5) + wi };
        if hall_w < 1.2 {
            return Err("unit too narrow for its hall".into());
        }
        let hall = Rect::new(0.0, 0.0, hall_w, hall_depth);
        rooms.push(self.new_room(0, n, "entry", hall));
        n += 1;
        if !beside.is_empty() {
            let packed = self.pack(w - hall_w - wi, hall_depth, &mut beside, hall_w + wi)?;
            for (r, a, b) in packed {
                rooms.push(self.req_room(0, n, &r, Rect::new(a, 0.0, b, hall_depth)));
                n += 1;
            }
        }
        let z0 = hall_depth + wi;
        let packed = self.pack(w, d - z0, &mut back, 0.0)?;
        for (r, a, b) in packed {
            rooms.push(self.req_room(0, n, &r, Rect::new(a, z0, b, d)));
            n += 1;
        }
        plan.levels[0].rooms = rooms;
        let rooms = plan.levels[0].rooms.clone();
        let hall_room = rooms[0].clone();
        for room in rooms.iter().skip(1) {
            let Some(e) = room.r.shared_edge(&hall_room.r, wi) else {
                return Err(format!("{} does not open off the hall", room.label));
            };
            self.add_door(&mut plan, 0, &room.id, &hall_room.id, e, room, true);
        }
        let dk = ir.doors.get("entrance").cloned().unwrap_or_default();
        plan.levels[0].doors.push(Door { kind: "entrance".into(), a: hall_room.id.clone(), b: "outside".into(), axis: Axis::X, at: 0.0, centre: r3(w * 0.5).min(hall_w * 0.5).max(dk.width_m * 0.5 + 0.1), width: dk.width_m.min(hall_w - 0.2), height: dk.height_m, open: false, swing_into: hall_room.id.clone() });
        // windows on the back wall (the building's outside)
        for room in rooms.iter().skip(1) {
            let rt = room_type(rs, &room.kind);
            if !rt.daylight || (room.r.z1 - d).abs() > 0.02 || ir.window_head_m <= ir.window_sill_m + 0.2 {
                continue;
            }
            let need = rt.window_ratio * room.r.area();
            let h = ir.window_head_m - ir.window_sill_m;
            let ww = (need / h).clamp(0.6, (room.r.w() - 0.9).max(0.6));
            plan.levels[0].windows.push(Window { room: room.id.clone(), axis: Axis::X, at: d, centre: r3(room.r.centre().x), width: r3(ww), sill: ir.window_sill_m, head: ir.window_head_m, faces: "outside".into() });
        }
        for ri in 0..plan.levels[0].rooms.len() {
            let room = plan.levels[0].rooms[ri].clone();
            let doors: Vec<Door> = plan.levels[0].doors.iter().filter(|dd| dd.a == room.id || dd.b == room.id).cloned().collect();
            let wins: Vec<Window> = plan.levels[0].windows.iter().filter(|x| x.room == room.id).cloned().collect();
            let (items, lumens, missing) = self.furnish(&room, &doors, &wins, None);
            if let Some(m) = missing {
                return Err(format!("{}: {m}", room.label));
            }
            let lux = lumens * ir.light.efficiency / room.r.area().max(0.1);
            plan.levels[0].rooms[ri].lux_planned = r3(lux);
            plan.levels[0].rooms[ri].lumens = r3(lumens);
            plan.levels[0].items.extend(items);
        }
        Ok(plan)
    }

    /// Place a room's furniture, decor and lights. Returns items, lumens, and
    /// the name of a required item that would not fit.
    fn furnish(&mut self, room: &Room, doors: &[Door], wins: &[Window], fixtures: Option<u32>) -> (Vec<Item>, f32, Option<String>) {
        let rs = self.rs;
        let ir = &rs.interior;
        let rt = room_type(rs, &room.kind);
        let r = room.r;
        let mut grid = Grid::new(r);
        // keep door swings and approaches clear
        let mut keep: Vec<Rect> = vec![];
        for d in doors {
            // (a wide opening or a gate needs no more room behind it than a door)
            let wide = !room.zone.is_empty() && (d.open || d.kind == "garage");
            let depth = d.width.max(ir.main_path_m).min(r.min_side() * 0.6).min(if wide { 1.3 } else { f32::MAX });
            keep.push(door_zone(d, r, depth));
        }
        // nothing stands before a gate
        if wins.iter().any(|w| w.axis == Axis::X && w.at < 0.01 && w.sill > 2.2) {
            keep.push(Rect::new(r.x0, r.z0, r.x1, r.z0 + 1.6));
        }
        let mut items: Vec<Item> = vec![];
        let mut list: Vec<(String, bool)> = vec![];
        let era = super::furniture::era_index(&rs.era);
        for f in &rt.furniture {
            // what one house has and the next has not
            if f.chance < 1.0 && !self.rng.chance(f.chance) {
                continue;
            }
            let one = (!f.any.is_empty()).then(|| f.any[self.rng.int(0, f.any.len() as i64 - 1) as usize].as_str());
            // before television the room gathers round the fire; showers came with modern plumbing
            let item = match one.unwrap_or(&f.item) {
                "tv_unit" if era < 2 => continue,
                "tv_unit" if era < 5 => "hearth".to_string(),
                "shower" if era < 5 && !f.required => continue,
                "desk" if era < 2 && !f.required => continue,
                k => k.to_string(),
            };
            let mut n = f.count;
            if f.per_m2 > 0.0 {
                n = n.max((r.area() / f.per_m2).floor());
            }
            let mut n = (n.round() as u32).min(f.max);
            if let Some(fx) = fixtures {
                if f.item == "wc_stall" {
                    n = fx;
                }
                if f.item == "lavatory_bank" {
                    n = fx.div_ceil(3);
                }
            }
            // the first `count` (at least one) are required; extra ones by floor area are wanted, not required
            let need = if fixtures.is_some() && f.item.starts_with("wc_stall") { n } else { (f.count.round() as u32).max(1) };
            for i in 0..n {
                list.push((item.clone(), f.required && i < need));
            }
        }
        // accessible stall in public washrooms
        if room.kind == "washroom" && ir.accessible {
            if let Some(p) = list.iter().position(|x| x.0 == "wc_stall") {
                list[p].0 = "wc_stall_accessible".into();
            }
        }
        if room.kind == "corridor" && room.id == "L0R0" && !is_public(self.bt) && era >= 3 {
            // the hall of a home: somewhere for keys and coats
            for k in ["console", "coat_rack", "mirror"] {
                list.push((k.into(), false));
            }
        }
        let furn = |k: &str| rs.furniture.get(k).cloned();
        list.sort_by(|a, b| {
            let fa = furn(&a.0).map(|f| f.size[0] * f.size[1]).unwrap_or(0.0);
            let fb = furn(&b.0).map(|f| f.size[0] * f.size[1]).unwrap_or(0.0);
            b.1.cmp(&a.1).then(turn(&a.0).cmp(&turn(&b.0))).then(fb.partial_cmp(&fa).unwrap())
        });
        let r_main = (ir.main_path_m.min(doors.iter().map(|d| d.width).fold(f32::MAX, f32::min) - 0.05) * 0.5).max(0.2);
        let r_acc = (ir.access_path_m * 0.5).max(0.2);
        let mut missing = None;
        // rooms with a set layout: those pieces first, all at once, or one by one if the room gets too tight to walk
        let zones = |v: &[Item]| v.iter().filter(|p| p.mount_height == 0.0 && p.kind != "decor").map(access_zone).collect::<Vec<_>>();
        let solid = |p: &Item| p.mount_height == 0.0 && (p.kind != "decor" || p.height >= 0.05);
        let seed = self.rng.clone();
        let set = super::civic::arrange(rs, room, doors, wins, &keep, &mut self.rng, &mut |_, _| true);
        if !set.is_empty() {
            set.iter().filter(|p| solid(p)).for_each(|p| grid.block(&p.body, true));
            items = set;
            if !grid.walkable(doors, r, r_main, r_acc, zones(&items)) {
                grid = Grid::new(r);
                self.rng = seed;
                let g = &mut grid;
                items = super::civic::arrange(rs, room, doors, wins, &keep, &mut self.rng, &mut |it, placed| {
                    if !solid(it) {
                        return true;
                    }
                    g.block(&it.body, true);
                    let mut z = zones(placed);
                    if it.kind != "decor" {
                        z.push(access_zone(it));
                    }
                    let ok = g.walkable(doors, r, r_main, r_acc, z);
                    if !ok {
                        g.block(&it.body, false);
                    }
                    ok
                });
            }
            for it in &items {
                if let Some(i) = list.iter().position(|x| x.0 == it.item) {
                    list.remove(i);
                }
            }
        }
        let mut in_rows: BTreeMap<String, usize> = BTreeMap::new();
        for (k, required) in list.clone() {
            let Some(f) = furn(&k) else { continue };
            if let Some(left) = in_rows.get_mut(&k) {
                if *left > 0 {
                    *left -= 1;
                    continue;
                }
            } else if ROWS.contains(&k.as_str()) {
                // desks, pews, shelving...: all of them at once, in rows with aisles
                let n = list.iter().filter(|x| x.0 == k).count();
                let need = list.iter().filter(|x| x.0 == k && x.1).count();
                let set = if n >= 2 { self.place_rows(&k, &f, room, &mut grid, &keep, doors, &items, r_main, r_acc, n, need) } else { vec![] };
                // where rows do not work out only as many as the room must have are fitted in singly
                in_rows.insert(k.clone(), if set.is_empty() { (n - 1).saturating_sub(need.max(8)) } else { n - 1 });
                if !set.is_empty() {
                    items.extend(set);
                    continue;
                }
            }
            if f.kind == "light" || f.mount_height_m > 0.0 || f.kind == "decor" && f.size[2] < 0.05 {
                if k == "wall_cabinets" && room.kind.contains("kitchen") {
                    // (all of them at once, over every free stretch of worktop)
                    if !items.iter().any(|i| i.item == k) {
                        let set = wall_units(&f, room, doors, wins, &items);
                        items.extend(set);
                    }
                    continue;
                }
                if f.kind != "light" {
                    // wall decor and rugs
                    if let Some(it) = self.place_mounted(&k, &f, room, doors, wins, &items, required) {
                        items.push(it);
                    } else if required {
                        missing = Some(format!("no wall space for {}", f.label.to_lowercase()));
                    }
                }
                continue;
            }
            let mut placed = None;
            for cand in [k.clone()].into_iter().chain(fallbacks(&k).iter().map(|s| s.to_string())) {
                let Some(fc) = furn(&cand) else { continue };
                if let Some(it) = self.place_floor(&cand, &fc, room, &mut grid, &keep, doors, wins, &items, r_main, r_acc, required) {
                    placed = Some(it);
                    break;
                }
                if !required {
                    break;
                }
            }
            match placed {
                Some(it) => items.push(it),
                None if required => missing = Some(format!("no space for {} with walking room", f.label.to_lowercase())),
                None => {}
            }
        }
        // lights
        let mut lumens: f32 = items.iter().filter_map(|i| furn(&i.item)).map(|f| f.lumens).sum();
        if !room.outdoor && rt.lux > 0.0 && ir.lux_factor > 0.0 {
            let target = rt.lux * ir.lux_factor;
            let lamp = lamp_for(&ir.light.item, &room.kind, r.area());
            if let Some(lf) = furn(lamp) {
                let need = (target * r.area() / ir.light.efficiency.max(0.05) - lumens).max(0.0);
                let n = ((need / lf.lumens.max(1.0)).ceil() as u32).clamp(1, ir.max_lights_per_room.max(1));
                if lf.mount_height_m > 0.0 {
                    // wall lamps round the room
                    let walls = wall_edges(r);
                    let perim: f32 = walls.iter().map(|e| e.len()).sum();
                    let mut s = perim / n as f32 * 0.5;
                    for _ in 0..n {
                        let (e, along, facing) = at_perimeter(&walls, s);
                        let p = e.point(along);
                        let body = Rect::new(p.x - 0.06, p.y - 0.06, p.x + 0.06, p.y + 0.06);
                        items.push(Item { item: lamp.into(), kind: "light".into(), room: room.id.clone(), rect: body.arr(), facing, height: lf.size[2], mount_height: lf.mount_height_m, required: false, body, clear: vec![], text: String::new(), colors: vec![] });
                        lumens += lf.lumens;
                        s += perim / n as f32;
                    }
                } else {
                    let cols = ((n as f32 * r.w() / r.d().max(0.1)).sqrt().round() as u32).clamp(1, n);
                    let rows = n.div_ceil(cols);
                    let mut k = 0;
                    for j in 0..rows {
                        for i in 0..cols {
                            if k >= n {
                                break;
                            }
                            let x = r.x0 + (i as f32 + 0.5) * r.w() / cols as f32;
                            let z = r.z0 + (j as f32 + 0.5) * r.d() / rows as f32;
                            let h = lf.size[0] * 0.5;
                            let body = Rect::new(x - h, z - h, x + h, z + h);
                            items.push(Item { item: lamp.into(), kind: "light".into(), room: room.id.clone(), rect: body.arr(), facing: [0.0, 0.0], height: lf.size[2], mount_height: ir.ceiling_height_m.max(rt.min_ceiling_m) - lf.size[2], required: false, body, clear: vec![], text: String::new(), colors: vec![] });
                            lumens += lf.lumens;
                            k += 1;
                        }
                    }
                }
            }
        }
        // switches beside doors, on the latch side
        if ir.switch_height_m > 0.0 && !room.outdoor {
            for d in doors.iter().filter(|d| !d.open) {
                let along = d.centre + d.width * 0.5 + 0.15;
                let (p, facing) = match d.axis {
                    Axis::X => (glam::Vec2::new(along, if (d.at - r.z0).abs() < (d.at - r.z1).abs() { r.z0 + 0.02 } else { r.z1 - 0.02 }), [0.0, if (d.at - r.z0).abs() < (d.at - r.z1).abs() { 1.0 } else { -1.0 }]),
                    Axis::Z => (glam::Vec2::new(if (d.at - r.x0).abs() < (d.at - r.x1).abs() { r.x0 + 0.02 } else { r.x1 - 0.02 }, along), [if (d.at - r.x0).abs() < (d.at - r.x1).abs() { 1.0 } else { -1.0 }, 0.0]),
                };
                if r.contains_pt(p) {
                    let body = Rect::new(p.x - 0.04, p.y - 0.04, p.x + 0.04, p.y + 0.04);
                    items.push(Item { item: "light_switch".into(), kind: "decor".into(), room: room.id.clone(), rect: body.arr(), facing, height: 0.12, mount_height: ir.switch_height_m, required: false, body, clear: vec![], text: String::new(), colors: vec![] });
                }
            }
        }
        (items, lumens, missing)
    }

    #[allow(clippy::too_many_arguments)]
    fn place_floor(&mut self, key: &str, f: &Furniture, room: &Room, grid: &mut Grid, keep: &[Rect], doors: &[Door], wins: &[Window], placed: &[Item], r_main: f32, r_acc: f32, required: bool) -> Option<Item> {
        let r = room.r;
        let [fw, fd, fh] = f.size;
        let mut cands: Vec<(f32, Rect, [f32; 2], Vec<Rect>)> = vec![];
        let door_pts: Vec<glam::Vec2> = doors.iter().map(|d| d.pos()).collect();
        let far = |c: glam::Vec2| door_pts.iter().map(|p| p.distance(c)).fold(f32::MAX, f32::min);
        if f.wall {
            for e in wall_edges(r) {
                let len = e.len();
                if len < fw {
                    continue;
                }
                let steps = ((len - fw) / 0.15).floor() as i32;
                // steps along the wall, the middle, the far corner, and hard against what already stands there
                let mut at: Vec<f32> = (0..=steps.max(0)).map(|s| e.lo + s as f32 * 0.15).collect();
                at.extend([(e.lo + e.hi - fw) * 0.5, e.hi - fw]);
                for p in placed.iter().filter(|p| p.mount_height == 0.0) {
                    let (lo, hi) = if e.axis == Axis::X { (p.body.x0, p.body.x1) } else { (p.body.z0, p.body.z1) };
                    at.extend([lo - fw, hi, (lo + hi - fw) * 0.5]);
                }
                at.extend(wins.iter().filter(|w| w.axis == e.axis && (w.at - e.at).abs() < 0.6).map(|w| w.centre - fw * 0.5));
                for a in at.into_iter().filter(|a| *a >= e.lo - 1e-3 && *a + fw <= e.hi + 1e-3) {
                    let (body, facing, clear) = oriented(&e, r, a.clamp(e.lo, (e.hi - fw).max(e.lo)), fw, fd, &f.clear);
                    let score = taste(key, &body, facing, &e, r, doors, wins, placed) + self.rng.f() * 0.15;
                    cands.push((score, body, facing, clear));
                }
            }
        } else {
            // coarser over halls the size of a market
            let step = 0.2f32.max(r.area().sqrt() / 70.0);
            let counter = serves(key);
            let door = doors.iter().find(|d| d.b == "outside").or(doors.first()).map(|d| d.pos());
            for (rot, back) in [(false, false), (true, false), (false, true), (true, true)] {
                // (only a counter minds which way it looks)
                if back && !counter {
                    continue;
                }
                let (bw, bd) = if rot { (fd, fw) } else { (fw, fd) };
                let nx = ((r.w() - bw) / step).floor() as i32;
                let nz = ((r.d() - bd) / step).floor() as i32;
                for i in 0..=nx.max(-1) {
                    for j in 0..=nz.max(-1) {
                        let x0 = r.x0 + i as f32 * step;
                        let z0 = r.z0 + j as f32 * step;
                        let body = Rect::new(x0, z0, x0 + bw, z0 + bd);
                        let [mut cf, mut cb, cl, cr] = f.clear;
                        if back {
                            std::mem::swap(&mut cf, &mut cb);
                        }
                        let mut clear = if rot {
                            vec![Rect::new(body.x1, body.z0, body.x1 + cf, body.z1), Rect::new(body.x0 - cb, body.z0, body.x0, body.z1), Rect::new(body.x0, body.z0 - cl, body.x1, body.z0), Rect::new(body.x0, body.z1, body.x1, body.z1 + cr)]
                        } else {
                            vec![Rect::new(body.x0, body.z1, body.x1, body.z1 + cf), Rect::new(body.x0, body.z0 - cb, body.x1, body.z0), Rect::new(body.x0 - cl, body.z0, body.x0, body.z1), Rect::new(body.x1, body.z0, body.x1 + cr, body.z1)]
                        };
                        if back {
                            // the side it is used from comes first
                            clear.swap(0, 1);
                        }
                        let clear: Vec<Rect> = clear.into_iter().filter(|c| c.area() > 1e-4).collect();
                        let mut score = -body.centre().distance(r.centre()) * 0.5 + self.rng.f() * 0.3;
                        if key.starts_with("pew") || key == "seat_row" || key == "classroom_desk" || key == "workstation" || key == "gondola" || key == "shelf_island" || key.starts_with("market") || key == "pallet_rack" || key == "machine" || key == "hospital_bed" {
                            score = -(i + j) as f32 * 0.01 + far(body.centre()) * 0.2 + self.rng.f() * 0.05;
                        }
                        let side = if back { -1.0 } else { 1.0 };
                        let facing = if rot { [side, 0.0] } else { [0.0, side] };
                        score = if counter { counter_taste(&body, facing, f.clear[1], r, door, placed) + self.rng.f() * 0.1 } else { score + taste_free(key, &body, facing, r, wins, placed) };
                        cands.push((score, body, facing, clear));
                    }
                }
            }
        }
        cands.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        let mut tried = 0;
        for (_, body, facing, clear) in cands {
            if !r.contains(&body) || clear.iter().any(|c| !r.contains(c)) {
                continue;
            }
            // (the chairs of a small table stand outside its body, before and behind it: no door opens through them)
            let seats = if key == "cafe_table" { 0.42 } else { 0.0 };
            let f2 = (seats * f32::from(facing[0].abs() > 0.5), seats * f32::from(facing[1].abs() > 0.5));
            let taken = Rect::new(body.x0 - f2.0, body.z0 - f2.1, body.x1 + f2.0, body.z1 + f2.1);
            if keep.iter().any(|k| k.overlaps(&taken)) {
                continue;
            }
            // a bedside table stands in the space beside the bed
            let beside = |p: &Item| key == "nightstand" && p.item.contains("bed");
            if placed.iter().any(|p| p.mount_height == 0.0 && p.kind != "decor" && (p.body.overlaps(&body) || !beside(p) && p.clear.iter().any(|c| c.overlaps(&body)) || clear.iter().any(|c| c.overlaps(&p.body)))) {
                continue;
            }
            // standing decor (plants, statues) takes floor too; only rugs lie under things
            if placed.iter().any(|p| p.mount_height == 0.0 && p.kind == "decor" && p.height >= 0.05 && p.body.overlaps(&body)) {
                continue;
            }
            // tall things stay off windows
            if fh > self.rs.interior.window_sill_m && wins.iter().any(|w| window_blocked(w, &body)) {
                continue;
            }
            tried += 1;
            if tried > if required { 120 } else { 40 } {
                break;
            }
            grid.block(&body, true);
            let ok = grid.walkable(doors, r, r_main, r_acc, placed.iter().filter(|p| p.mount_height == 0.0 && p.kind != "decor").map(|p| access_zone(p)).chain(std::iter::once(clear.first().copied().unwrap_or(body.shrink(-0.3)))).collect());
            if ok {
                let _ = key;
                return Some(Item { item: key.to_string(), kind: f.kind.clone(), room: room.id.clone(), rect: body.arr(), facing, height: fh, mount_height: 0.0, required, body, clear, text: String::new(), colors: vec![] });
            }
            grid.block(&body, false);
        }
        None
    }

    /// Many alike in rows: facing the room's focus (board, altar, stage), with aisles. All or nothing: empty if
    /// fewer than `need` fit or somebody could not walk to one of them.
    #[allow(clippy::too_many_arguments)]
    fn place_rows(&mut self, key: &str, f: &Furniture, room: &Room, grid: &mut Grid, keep: &[Rect], doors: &[Door], placed: &[Item], r_main: f32, r_acc: f32, n: usize, need: usize) -> Vec<Item> {
        let r = room.r;
        let [fw, fd, fh] = f.size;
        let [cf, cb, cl, cr] = f.clear;
        let aisle = r_main * 2.0 + 0.25;
        // the way to look: at the focus, else down the long side of the room
        let focus = placed.iter().find(|p| matches!(p.item.as_str(), "altar" | "stage" | "shrine" | "mihrab" | "teacher_desk" | "lectern")).or_else(|| placed.iter().find(|p| p.item == "chalkboard"));
        let look: Vec<[f32; 2]> = match focus {
            Some(p) => {
                let d = p.body.centre() - r.centre();
                let to = if d.x.abs() / r.w() > d.y.abs() / r.d() { [d.x.signum(), 0.0] } else { [0.0, d.y.signum()] };
                // a desk's front is its chair's side
                vec![if key == "classroom_desk" { [-to[0], -to[1]] } else { to }]
            }
            None if r.w() > r.d() => vec![[1.0, 0.0], [0.0, 1.0]],
            None => vec![[0.0, 1.0], [1.0, 0.0]],
        };
        let mut best: Vec<Item> = vec![];
        for facing in look {
            let turned = facing[0].abs() > 0.5;
            // sx across the pieces, sz the way they face
            let (sx, sz) = if turned { (r.d(), r.w()) } else { (r.w(), r.d()) };
            let side = cl.max(cr);
            // pieces that touch are joined in blocks with an aisle either side
            let block = if side > 0.0 { 1 } else { ((6.5 / fw).floor() as usize).clamp(1, 3) };
            let gap = if side > 0.0 { side.max(if key == "classroom_desk" { 0.45 } else { aisle }) } else { aisle };
            let unit = fw * block as f32;
            // pews stand either side of a middle aisle
            let halves = if key == "pew" { (((sx - aisle * 3.0) * 0.5 / fw).floor() as usize).min(3) } else { 0 };
            let (block, unit) = if halves > 0 { (halves, fw * halves as f32) } else { (block, unit) };
            let max_blocks = if halves > 0 { 2 } else { ((sx - aisle * 2.0 + gap) / (unit + gap)).floor().max(if sx > unit + aisle { 1.0 } else { 0.0 }) as usize };
            // where a block is three deep, the middle one is reached along the row
            let pitch0 = fd + cf.max(cb).max(if block > 2 { r_acc * 2.0 + 0.15 } else { 0.0 });
            for blocks in (1..=max_blocks).rev() {
                let cols = blocks * block;
                let rows = n.div_ceil(cols);
                let max_rows = ((sz - 0.4 - fd) / pitch0).floor().max(0.0) as usize + 1;
                let rows = rows.min(max_rows);
                // a tenth more must fit for another arrangement to be worth trying
                if best.len() == n || rows * cols < need || (rows * cols) * 10 < best.len() * 11 {
                    continue;
                }
                // spare room opens up the aisles, up to a point
                let g = gap + ((sx - blocks as f32 * (unit + gap) - gap) / (blocks as f32 + 1.0)).clamp(0.0, 0.8);
                let mut taken = focus.map(|p| if turned { p.body.w() } else { p.body.d() } + 1.4).unwrap_or(0.0);
                if let Some(l) = placed.iter().find(|p| p.item == "lectern").filter(|_| focus.is_some()) {
                    // the front row leaves the lectern its place
                    let to_wall = sz * 0.5 - (l.body.centre() - r.centre()).dot(glam::Vec2::from(facing));
                    taken = taken.max((to_wall + 1.4).min(sz * 0.25));
                }
                let pitch = pitch0 + ((sz - taken - 0.6 - fd - (rows - 1) as f32 * pitch0) / rows as f32).clamp(0.0, pitch0 * if key == "gondola" { 0.8 } else { 0.35 });
                let wide = blocks as f32 * unit + (blocks - 1) as f32 * g;
                let deep = fd + (rows - 1) as f32 * pitch;
                // rows start behind the focus and run away from it; without one they are centred
                let fwd = if key == "classroom_desk" { -1.0 } else { 1.0 };
                let start = if focus.is_some() { sz * 0.5 - taken - fd * 0.5 } else { deep * 0.5 - fd * 0.5 };
                for shift in [0.0, -0.4, -0.8, 0.4] {
                    let mut set: Vec<Item> = vec![];
                    for j in 0..rows {
                        for i in 0..cols {
                            if set.len() >= n {
                                break;
                            }
                            let u = -wide * 0.5 + fw * 0.5 + i as f32 * fw + (i / block) as f32 * g;
                            let v = start - j as f32 * pitch + shift;
                            let f2 = glam::Vec2::from(facing);
                            let c = r.centre() + glam::Vec2::new(f2.y, f2.x) * u + f2 * fwd * v;
                            let (bw, bd) = if turned { (fd, fw) } else { (fw, fd) };
                            let body = Rect::new(c.x - bw * 0.5, c.y - bd * 0.5, c.x + bw * 0.5, c.y + bd * 0.5);
                            let front = |a: f32, b: f32| {
                                let (p, q) = (c + f2 * a, c + f2 * b);
                                let (lo, hi) = (p.min(q), p.max(q));
                                if turned { Rect::new(lo.x, body.z0, hi.x, body.z1) } else { Rect::new(body.x0, lo.y, body.x1, hi.y) }
                            };
                            let mut clear = vec![front(fd * 0.5, fd * 0.5 + cf.max(0.3))];
                            if cb > 0.0 {
                                clear.push(front(-fd * 0.5 - cb, -fd * 0.5));
                            }
                            if !r.contains(&body) || clear.iter().any(|c| !r.contains(c)) || keep.iter().any(|k| k.overlaps(&body)) {
                                continue;
                            }
                            if placed.iter().any(|p| p.mount_height == 0.0 && p.height >= 0.05 && (p.body.overlaps(&body) || p.clear.iter().any(|c| c.overlaps(&body)) || clear.iter().any(|c| c.overlaps(&p.body)))) {
                                continue;
                            }
                            set.push(Item { item: key.to_string(), kind: f.kind.clone(), room: room.id.clone(), rect: body.arr(), facing, height: fh, mount_height: 0.0, required: set.len() < need, body, clear, text: String::new(), colors: vec![] });
                        }
                    }
                    if set.len() < need.max(2) || set.len() * 10 < best.len() * 11 {
                        continue;
                    }
                    for it in &set {
                        grid.block(&it.body, true);
                    }
                    let zones = placed.iter().filter(|p| p.mount_height == 0.0 && p.kind != "decor").chain(&set).map(access_zone).collect();
                    let ok = grid.walkable(doors, r, r_main, r_acc, zones);
                    for it in &set {
                        grid.block(&it.body, false);
                    }
                    if ok {
                        best = set;
                    }
                }
            }
            if best.len() == n {
                break;
            }
        }
        for it in &best {
            grid.block(&it.body, true);
        }
        best
    }

    #[allow(clippy::too_many_arguments)]
    fn place_mounted(&mut self, key: &str, f: &Furniture, room: &Room, doors: &[Door], wins: &[Window], placed: &[Item], required: bool) -> Option<Item> {
        let r = room.r;
        let [fw, fd, fh] = f.size;
        if f.mount_height_m == 0.0 {
            // rugs lie under what they belong to: in front of the sofa, at the side of the bed, else mid-floor
            if r.w() < fw + 0.4 || r.d() < fd + 0.4 {
                return None;
            }
            let anchor = placed.iter().find(|p| matches!(p.item.as_str(), "sofa") || p.item.starts_with("bed_"));
            let (c, long_x) = match anchor {
                Some(p) => {
                    let f = glam::Vec2::from(p.facing);
                    let deep = if f.x.abs() > 0.5 { p.body.w() } else { p.body.d() };
                    (p.body.centre() + f * (deep * 0.5 - if p.item == "sofa" { 0.1 } else { 0.35 }), f.x.abs() < 0.5)
                }
                None => (r.centre(), r.w() >= r.d()),
            };
            let (rw, rd) = if long_x { (fw, fd) } else { (fd, fw) };
            let c = glam::Vec2::new(c.x.clamp(r.x0 + rw * 0.5 + 0.1, (r.x1 - rw * 0.5 - 0.1).max(r.x0 + rw * 0.5 + 0.1)), c.y.clamp(r.z0 + rd * 0.5 + 0.1, (r.z1 - rd * 0.5 - 0.1).max(r.z0 + rd * 0.5 + 0.1)));
            let body = Rect::new(c.x - rw * 0.5, c.y - rd * 0.5, c.x + rw * 0.5, c.y + rd * 0.5);
            if !r.contains(&body) {
                return None;
            }
            return Some(Item { item: key.into(), kind: f.kind.clone(), room: room.id.clone(), rect: body.arr(), facing: if long_x { [0.0, 1.0] } else { [1.0, 0.0] }, height: fh, mount_height: 0.0, required, body, clear: vec![], text: String::new(), colors: vec![] });
        }
        let mut edges = wall_edges(r);
        let n = edges.len();
        let k0 = self.rng.int(0, n as i64 - 1) as usize;
        edges.rotate_left(k0);
        let mut best: Option<(f32, Item)> = None;
        for e in edges {
            if e.len() < fw + 0.4 {
                continue;
            }
            let steps = ((e.len() - fw - 0.4) / 0.2).floor() as i32;
            let mut at: Vec<f32> = (0..=steps).map(|s| e.lo + 0.2 + s as f32 * 0.2).collect();
            at.push((e.lo + e.hi - fw) * 0.5);
            for p in placed.iter().filter(|p| p.mount_height == 0.0) {
                let c = p.body.centre();
                at.push(if e.axis == Axis::X { c.x } else { c.y } - fw * 0.5);
            }
            for a in at.into_iter().filter(|a| *a >= e.lo + 0.05 && *a + fw <= e.hi - 0.05) {
                let (body, facing, clear) = oriented(&e, r, a, fw, fd.max(0.02), &f.clear);
                // not over a door or window
                let span = (a - 0.1, a + fw + 0.1);
                let wall_at = match e.axis {
                    Axis::X => if (e.at - r.z0).abs() < 0.01 { r.z0 } else { r.z1 },
                    Axis::Z => if (e.at - r.x0).abs() < 0.01 { r.x0 } else { r.x1 },
                };
                let on_wall = |axis: Axis, at: f32| axis == e.axis && (at - wall_at).abs() < self.rs.interior.exterior_wall_m.max(self.rs.interior.interior_wall_m) + 0.2;
                if doors.iter().any(|d| on_wall(d.axis, d.at) && d.centre - d.width * 0.5 - 0.1 < span.1 && span.0 < d.centre + d.width * 0.5 + 0.1) {
                    continue;
                }
                if wins.iter().any(|w| on_wall(w.axis, w.at) && w.centre - w.width * 0.5 < span.1 && span.0 < w.centre + w.width * 0.5 && f.mount_height_m + fh * 0.5 > w.sill) {
                    continue;
                }
                // the view in front must be clear of anything tall enough to hide it
                let bottom = f.mount_height_m - fh * 0.5;
                if placed.iter().any(|p| p.mount_height == 0.0 && p.kind != "decor" && p.height > bottom && (key == "chalkboard" && clear.iter().any(|c| c.overlaps(&p.body)) || p.body.shrink(-0.05).overlaps(&body))) {
                    continue;
                }
                // (a screen hides the foot of what hangs over it)
                if key == "picture" && placed.iter().any(|p| p.item == "tv_unit" && p.body.shrink(-0.1).overlaps(&body)) {
                    continue;
                }
                if placed.iter().any(|p| p.mount_height > 0.0 && p.body.overlaps(&body.shrink(-0.1))) {
                    continue;
                }
                // the hood over a cooker goes up to the ceiling: cupboards and shelves hang to its sides
                if matches!(key, "wall_shelf" | "herb_bundles" | "wall_clock" | "picture") && placed.iter().any(|p| p.item == "stove" && {
                    let (c, along) = (p.body.centre(), if e.axis == Axis::X { (0.33, p.body.d() * 0.5) } else { (p.body.w() * 0.5, 0.33) });
                    Rect::new(c.x - along.0, c.y - along.1, c.x + along.0, c.y + along.1).overlaps(&body)
                }) {
                    continue;
                }
                let score = hang(key, &body, facing, &e, doors, placed);
                if best.as_ref().is_none_or(|b| score > b.0 + 1e-3) {
                    best = Some((score, Item { item: key.into(), kind: f.kind.clone(), room: room.id.clone(), rect: body.arr(), facing, height: fh, mount_height: f.mount_height_m, required, body, clear, text: String::new(), colors: vec![] }));
                }
            }
        }
        best.map(|b| b.1)
    }
}

/// Kitchen wall cupboards: in line over the worktops, up to the cooker hood on both sides, clear of windows, doors and
/// whatever is tall.
fn wall_units(f: &Furniture, room: &Room, doors: &[Door], wins: &[Window], placed: &[Item]) -> Vec<Item> {
    const HOOD: f32 = 0.31;
    let [_, fd, fh] = f.size;
    let (y0, y1) = (f.mount_height_m - fh * 0.5, f.mount_height_m + fh * 0.5);
    let units: Vec<&Item> = placed.iter().filter(|p| p.mount_height == 0.0 && p.facing != [0.0, 0.0] && (p.item.starts_with("kitchen_") && p.item != "kitchen_island" || p.item == "counter" || p.item == "stove")).collect();
    let mut out: Vec<Item> = vec![];
    for facing in [[0.0, 1.0], [0.0, -1.0], [1.0, 0.0], [-1.0, 0.0]] {
        // along the wall, and the wall's own place
        let axis = if facing[0] == 0.0 { Axis::X } else { Axis::Z };
        let along = |b: &Rect| if axis == Axis::X { (b.x0, b.x1) } else { (b.z0, b.z1) };
        let back = |b: &Rect| match facing {
            [_, z] if z > 0.5 => b.z0,
            [_, z] if z < -0.5 => b.z1,
            [x, _] if x > 0.5 => b.x0,
            _ => b.x1,
        };
        let mut runs: Vec<(f32, f32, f32)> = units.iter().filter(|p| p.facing == facing).map(|p| (along(&p.body).0, along(&p.body).1, back(&p.body))).collect();
        runs.sort_by(|a, b| a.0.total_cmp(&b.0));
        runs.dedup_by(|b, a| {
            let one = b.0 - a.1 < 0.08 && (a.2 - b.2).abs() < 0.1;
            if one {
                a.1 = a.1.max(b.1);
            }
            one
        });
        for (lo, hi, wall) in runs {
            let hoods: Vec<f32> = units.iter().filter(|p| p.item == "stove" && p.facing == facing && (back(&p.body) - wall).abs() < 0.1).map(|p| (along(&p.body).0 + along(&p.body).1) * 0.5).collect();
            let deep = wall + (facing[0] + facing[1]) * fd;
            let (n, x) = (wall.min(deep), wall.max(deep));
            let rect = |a: f32, b: f32| if axis == Axis::X { Rect::new(a, n, b, x) } else { Rect::new(n, a, x, b) };
            let strip = rect(lo, hi);
            let mut taken: Vec<(f32, f32)> = hoods.iter().map(|c| (c - HOOD, c + HOOD)).collect();
            taken.extend(wins.iter().filter(|w| w.axis == axis && (w.at - wall).abs() < 0.6 && w.sill < y1 && w.head > y0).map(|w| (w.centre - w.width * 0.5 - 0.09, w.centre + w.width * 0.5 + 0.09)));
            taken.extend(doors.iter().filter(|d| d.axis == axis && (d.at - wall).abs() < 0.6).map(|d| (d.centre - d.width * 0.5 - 0.1, d.centre + d.width * 0.5 + 0.1)));
            // (a door in the next wall opens past the end of the run)
            taken.extend(doors.iter().filter(|d| d.axis != axis).filter(|d| d.centre - d.width * 0.5 < x && d.centre + d.width * 0.5 > n).map(|d| (d.at - 0.25, d.at + 0.25)));
            taken.extend(placed.iter().chain(&out).filter(|p| (p.mount_height > 0.0 || p.height > y0) && p.body.shrink(-0.02).overlaps(&strip)).map(|p| along(&p.body)));
            taken.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut free = vec![];
            let mut at = lo;
            for (a, b) in taken {
                if a > at {
                    free.push((at, a.min(hi)));
                }
                at = at.max(b);
            }
            free.push((at, hi));
            for (a, b) in free {
                let w = ((b - a) * 20.0 + 0.01).floor() / 20.0;
                if w < 0.3 {
                    continue;
                }
                // flush with the hood, or else with the end of the worktop
                let a = if hoods.iter().any(|c| (c - HOOD - b).abs() < 0.01) { b - w } else { a };
                let n = (w / 1.8).ceil().max(1.0);
                for i in 0..n as usize {
                    let body = rect(a + w * i as f32 / n, a + w * (i + 1) as f32 / n);
                    out.push(Item { item: "wall_cabinets".into(), kind: f.kind.clone(), room: room.id.clone(), rect: body.arr(), facing, height: fh, mount_height: f.mount_height_m, required: false, body, clear: vec![], text: String::new(), colors: vec![] });
                }
            }
        }
    }
    out
}

/// Things that come in numbers and stand in rows.
const ROWS: [&str; 11] = ["classroom_desk", "pallet_rack", "pew", "seat_row", "workstation", "gondola", "machine", "market_stall", "dining_set_4", "dining_set_6", "trestle_table"];

/// The order things find their places in: what a room is arranged round first, what goes beside it after.
fn turn(k: &str) -> u8 {
    match k {
        "altar" | "stage" | "shrine" | "mihrab" | "chalkboard" | "plunge_pool" => 0,
        "teacher_desk" | "lectern" | "reception_desk" => 1,
        k if serves(k) => 1,
        k if k.starts_with("bed_") => 1,
        "sofa" | "kitchen_run" | "hearth" | "cauldron_hearth" => 1,
        "tv_unit" | "nightstand" | "stove" => 2,
        "fridge" | "wardrobe" => 3,
        "armchair" | "desk" | "bathtub" => 4,
        _ => 5,
    }
}

/// How well a spot against a wall suits a piece, in rough metres of preference.
#[allow(clippy::too_many_arguments)]
fn taste(key: &str, body: &Rect, facing: [f32; 2], e: &Edge, r: Rect, doors: &[Door], wins: &[Window], placed: &[Item]) -> f32 {
    use glam::Vec2;
    let c = body.centre();
    let f = Vec2::from(facing);
    let span = |b: &Rect| if e.axis == Axis::X { (b.x0, b.x1) } else { (b.z0, b.z1) };
    let (lo, hi) = span(body);
    // to the nearer corner, off the middle, and to the nearest door
    let corner = (lo - e.lo).min(e.hi - hi);
    let off = ((lo + hi) - (e.lo + e.hi)).abs() * 0.5;
    let far = doors.iter().map(|d| d.pos().distance(c)).fold(f32::MAX, f32::min).min(6.0);
    let window = wins.iter().filter(|w| w.axis == e.axis && (w.at - e.at).abs() < 0.6).map(|w| (w.centre + w.width * 0.5).min(hi) - (w.centre - w.width * 0.5).max(lo)).fold(0.0, f32::max);
    let to_window = wins.iter().map(|w| if w.axis == Axis::X { Vec2::new(w.centre, w.at) } else { Vec2::new(w.at, w.centre) }.distance(c)).fold(4.0, f32::min);
    let find = |names: &[&str]| placed.iter().find(|p| p.mount_height == 0.0 && names.iter().any(|n| p.item.starts_with(n)));
    // the gap to a piece on the same wall (none: on another wall)
    let gap = |p: &Item| {
        let (a, b) = span(&p.body);
        (p.facing == facing && ((p.body.centre() - c).dot(f)).abs() < 0.6).then(|| (lo - b).max(a - hi).max(0.0))
    };
    // stands in a run with the others: 1 touching, fading over a metre
    let run = |names: &[&str]| placed.iter().filter(|p| names.iter().any(|n| p.item.starts_with(n))).filter_map(gap).map(|g| (1.0 - g).max(0.0)).fold(0.0, f32::max);
    // looking square at a piece across the room
    let faces = |p: &Item| {
        let d = p.body.centre() - c;
        let side = (d - f * d.dot(f)).length();
        if d.dot(f) > 0.0 && Vec2::from(p.facing).dot(f) < -0.5 { 3.0 - side * 2.0 } else { 0.0 }
    };
    let door_ahead = doors.iter().any(|d| { let v = d.pos() - c; v.dot(f) > 0.0 && (v - f * v.dot(f)).length() < (hi - lo) * 0.5 + d.width * 0.3 });
    match key {
        // head against a solid wall, seen from the door but not in line with it
        k if k.starts_with("bed_") || k == "hospital_bed" => far * 0.5 - off * if hi - lo > 1.2 { 0.5 } else { 0.1 } - corner.min(0.5) * if hi - lo > 1.2 { 0.0 } else { 1.5 } - window * 1.2 - if door_ahead { 1.2 } else { 0.0 } + run(&["hospital_bed"]) * 0.3,
        "nightstand" => match find(&["bed", "hospital_bed"]) {
            Some(p) => gap(p).map(|g| 4.0 - g * 3.0).unwrap_or(-2.0) - if placed.iter().any(|q| q.item == "nightstand" && q.body.centre().distance(c) < 0.8) { 2.0 } else { 0.0 },
            None => far * 0.3 - corner,
        },
        "sofa" => {
            // room to look across, and back to a wall without a door beside it
            let across = if e.axis == Axis::X { r.d() } else { r.w() };
            (across.min(5.0) - 3.0) * 0.6 - off * 0.8 - window * 0.3 + far * 0.2 + find(&["hearth"]).map(faces).unwrap_or(0.0)
        }
        "tv_unit" => find(&["sofa"]).map(faces).unwrap_or(0.0) - off * 0.2 - window,
        "hearth" => find(&["sofa"]).map(faces).unwrap_or(0.0) - off * 0.8 + far * 0.15,
        "armchair" => match find(&["sofa", "desk"]) {
            // turned to the coffee table from the side
            Some(p) => {
                let front = p.body.centre() + Vec2::from(p.facing) * 1.3;
                -(front - c).length() * 0.8 + if Vec2::from(p.facing).dot(f).abs() < 0.5 { 0.6 } else { 0.0 }
            }
            None => -to_window * 0.4 - corner,
        },
        "wardrobe" => -corner * 0.8 + run(&["wardrobe"]) * 1.2 - window * 2.0 - find(&["bed"]).and_then(gap).map(|g| (1.0 - g).max(0.0)).unwrap_or(0.0) + far * 0.05,
        "dresser" => find(&["bed", "dining"]).map(faces).unwrap_or(0.0) * 0.6 - off * 0.2 - window * 0.4,
        // daylight on the page
        "desk" => -to_window * 0.8 - corner * 0.3 + far * 0.1,
        "kitchen_run" => window * 1.2 + off.min(0.5) * -0.2 + far * 0.15,
        "stove" => run(&["kitchen_run", "fridge"]) * 2.5 - window * 2.0 - find(&["kitchen_run"]).map(|p| p.body.centre().distance(c)).unwrap_or(0.0) * 0.3,
        "fridge" => run(&["kitchen_run", "stove"]) * 2.0 - corner * 0.6 - find(&["kitchen_run"]).map(|p| p.body.centre().distance(c)).unwrap_or(0.0) * 0.3,
        // pipes in one wall; the pan out of sight of the door
        "wc" | "wc_accessible" | "lavatory" | "shower" | "bathtub" | "squat_toilet" | "urinal" | "lavatory_bank" | "vanity_double" | "wc_stall" | "wc_stall_accessible" => {
            let joined = run(&["wc", "lavatory", "shower", "bath", "urinal", "vanity"]);
            let base = if placed.is_empty() { 0.0 } else { joined * 1.2 };
            base + match key {
                "wc" => far * 0.4 - if door_ahead { 1.0 } else { 0.0 } - corner * 0.3 - window * 0.3,
                "shower" => -corner * 1.5 + far * 0.3 - window * 2.0,
                "bathtub" => -corner * 1.2 + far * 0.4 + window * 0.3,
                "lavatory" => -far * 0.1 - window * 0.5,
                _ => joined * 1.5 - corner * 0.3,
            }
        }
        // what a hall looks at: the middle of the wall across from the way in
        "altar" | "stage" | "shrine" | "mihrab" | "statue" => far.min(20.0) + doors.iter().filter(|d| d.b == "outside" || !doors.iter().any(|d| d.b == "outside")).map(|d| (d.pos() - c).dot(f)).fold(0.0, f32::max) * 0.6 - off * 2.0,
        "display_shelf" | "bookshelf" | "pantry_shelf" | "filing_cabinet" | "hydroponic_rack" | "manger" | "sack_pile" | "barrel_stack" | "hay_store" | "pallet_rack" | "straw_pallet" => -corner * 0.4 + run(&[key]) * 1.2 - window + far * 0.1,
        "chest" => find(&["bed", "box_bed"]).and_then(gap).map(|g| 1.0 - g).unwrap_or(0.0) - corner * 0.3,
        "plant" => -corner * 1.5 - to_window * 0.3,
        "bar_counter" | "cauldron_hearth" | "forge" => far * 0.4 - off * 0.6,
        _ => far * 0.4 - corner * 0.3,
    }
}

/// The same for things that stand free in the room.
/// Counters with customers on one side and staff on the other.
fn serves(k: &str) -> bool {
    matches!(k, "shop_counter" | "reception_desk" | "bar_counter" | "coffee_counter" | "teller_counter" | "thermopolium" | "pastry_case" | "meat_case" | "cheese_case" | "jewel_case")
}

/// A counter looks at whoever comes in, with a wall at its keeper's back, and carries on the line of the others.
fn counter_taste(body: &Rect, facing: [f32; 2], behind: f32, r: Rect, door: Option<glam::Vec2>, placed: &[Item]) -> f32 {
    use glam::Vec2;
    let (c, f) = (body.centre(), Vec2::from(facing));
    let wall = if f.x > 0.5 { body.x0 - r.x0 } else if f.x < -0.5 { r.x1 - body.x1 } else if f.y > 0.5 { body.z0 - r.z0 } else { r.z1 - body.z1 };
    let mut s = -(wall - behind - 0.15).abs() * 1.2 - c.distance(r.centre()) * 0.08;
    if let Some(d) = door {
        let v = d - c;
        s += v.normalize_or_zero().dot(f) * 1.6 + v.length().min(6.0) * 0.35;
    }
    for p in placed.iter().filter(|p| serves(&p.item)) {
        let v = p.body.centre() - c;
        let gap = (body.x0.max(p.body.x0) - body.x1.min(p.body.x1)).max(body.z0.max(p.body.z0) - body.z1.min(p.body.z1));
        s += if p.facing == facing && v.dot(f).abs() < 0.12 { 2.5 - gap.max(0.0) } else { 0.0 };
    }
    s
}

fn taste_free(key: &str, body: &Rect, facing: [f32; 2], r: Rect, wins: &[Window], placed: &[Item]) -> f32 {
    let c = body.centre();
    let light = wins.iter().map(|w| if w.axis == Axis::X { glam::Vec2::new(w.centre, w.at) } else { glam::Vec2::new(w.at, w.centre) }.distance(c)).fold(6.0, f32::min);
    // the long side of the piece along the long side of the room
    let along = if (body.w() > body.d()) == (r.w() > r.d()) { 0.4 } else { 0.0 };
    match key {
        // tills in a line between the shelves and the way out
        "checkout" => -(c.y - r.z0 - (r.d() * 0.12).clamp(2.5, 5.0)).abs() * 2.0 - (c.x - r.centre().x).abs() * 0.15,
        k if k.starts_with("dining_set") => {
            let work = placed.iter().filter(|p| matches!(p.item.as_str(), "kitchen_run" | "stove" | "fridge")).map(|p| p.body.centre().distance(c)).fold(4.0, f32::min);
            along + work * 0.4 - light * 0.15
        }
        "conference_table" | "kitchen_island" | "trestle_table" => along,
        // the teacher stands between the board and the class
        "teacher_desk" | "lectern" => placed.iter().find(|p| matches!(p.item.as_str(), "chalkboard" | "altar" | "stage")).map(|p| {
            let (d, f) = (c - p.body.centre(), glam::Vec2::from(p.facing));
            let ahead = d.dot(f);
            let turned = glam::Vec2::from(facing).dot(f).abs() > 0.5;
            2.0 - (ahead - 1.6).abs() * 1.5 - ((d - f * ahead).length() - 1.0).abs() * 0.4 + if turned { 0.8 } else { 0.0 }
        }).unwrap_or(0.0),
        _ => 0.0,
    }
}

/// Where a picture, mirror or board hangs best: over the piece it belongs to, else in the middle of a bare wall.
fn hang(key: &str, body: &Rect, facing: [f32; 2], e: &Edge, doors: &[Door], placed: &[Item]) -> f32 {
    let c = body.centre();
    let f = glam::Vec2::from(facing);
    let over = |names: &[&str]| placed.iter().filter(|p| p.mount_height == 0.0 && p.facing == facing && names.iter().any(|n| p.item.starts_with(n))).map(|p| {
        let d = p.body.centre() - c;
        if d.dot(f).abs() < 1.4 { 2.5 - (d - f * d.dot(f)).length() * 4.0 } else { 0.0 }
    }).fold(0.0, f32::max);
    let mid = -((if e.axis == Axis::X { c.x } else { c.y }) - (e.lo + e.hi) * 0.5).abs() * 0.3;
    let crowd = placed.iter().filter(|p| p.mount_height > 0.0 && p.facing == facing && (p.body.centre() - c).dot(f).abs() < 0.3).count() as f32 * 0.6;
    match key {
        "mirror" => over(&["lavatory", "vanity", "console", "dresser"]) * 2.0 + mid,
        "chalkboard" => mid * 3.0 + e.len() * -0.05 + doors.iter().map(|d| d.pos().distance(c)).fold(8.0, f32::min) * 0.2,
        _ => over(&["sofa", "bed", "hearth", "desk", "dresser", "console", "chest", "bench"]) + mid - crowd,
    }
}

pub fn fallbacks(k: &str) -> &'static [&'static str] {
    match k {
        "bed_king" => &["bed_double", "bed_single"],
        "bed_double" => &["bed_single"],
        "dining_set_10" => &["dining_set_6", "dining_set_4"],
        "dining_set_6" => &["dining_set_4"],
        "sofa" => &["armchair"],
        "wardrobe" => &["dresser", "chest"],
        "trestle_table" => &["bench"],
        "conference_table" => &["dining_set_6", "dining_set_4"],
        "box_bed" => &["straw_pallet"],
        "bathtub" => &["shower"],
        "kitchen_island" => &[],
        "hearth" => &["fire_pit"],
        "cauldron_hearth" => &["hearth"],
        "commercial_line" => &["stove"],
        "stage" => &["lectern"],
        "altar" => &["shrine"],
        "lavatory_bank" => &["vanity_double", "lavatory"],
        "manger" => &["hay_store"],
        _ => &[],
    }
}

fn wall_edges(r: Rect) -> Vec<Edge> {
    vec![Edge { axis: Axis::X, at: r.z0, lo: r.x0, hi: r.x1 }, Edge { axis: Axis::X, at: r.z1, lo: r.x0, hi: r.x1 }, Edge { axis: Axis::Z, at: r.x0, lo: r.z0, hi: r.z1 }, Edge { axis: Axis::Z, at: r.x1, lo: r.z0, hi: r.z1 }]
}

fn at_perimeter(walls: &[Edge], mut s: f32) -> (Edge, f32, [f32; 2]) {
    for e in walls {
        if s <= e.len() {
            return (*e, e.lo + s, [0.0, 0.0]);
        }
        s -= e.len();
    }
    (walls[0], walls[0].lo, [0.0, 0.0])
}

/// Body and clearance rects for an item against a wall, starting `a` along it.
fn oriented(e: &Edge, r: Rect, a: f32, fw: f32, fd: f32, clear: &[f32; 4]) -> (Rect, [f32; 2], Vec<Rect>) {
    let [cf, cb, cl, cr] = *clear;
    let _ = cb;
    let (body, facing, cs) = match e.axis {
        Axis::X => {
            if (e.at - r.z0).abs() < 0.01 {
                let b = Rect::new(a, r.z0, a + fw, r.z0 + fd);
                (b, [0.0, 1.0], vec![Rect::new(b.x0, b.z1, b.x1, b.z1 + cf), Rect::new(b.x0 - cl, b.z0, b.x0, b.z1), Rect::new(b.x1, b.z0, b.x1 + cr, b.z1)])
            } else {
                let b = Rect::new(a, r.z1 - fd, a + fw, r.z1);
                (b, [0.0, -1.0], vec![Rect::new(b.x0, b.z0 - cf, b.x1, b.z0), Rect::new(b.x1, b.z0, b.x1 + cl, b.z1), Rect::new(b.x0 - cr, b.z0, b.x0, b.z1)])
            }
        }
        Axis::Z => {
            if (e.at - r.x0).abs() < 0.01 {
                let b = Rect::new(r.x0, a, r.x0 + fd, a + fw);
                (b, [1.0, 0.0], vec![Rect::new(b.x1, b.z0, b.x1 + cf, b.z1), Rect::new(b.x0, b.z1, b.x1, b.z1 + cl), Rect::new(b.x0, b.z0 - cr, b.x1, b.z0)])
            } else {
                let b = Rect::new(r.x1 - fd, a, r.x1, a + fw);
                (b, [-1.0, 0.0], vec![Rect::new(b.x0 - cf, b.z0, b.x0, b.z1), Rect::new(b.x0, b.z0 - cl, b.x1, b.z0), Rect::new(b.x0, b.z1, b.x1, b.z1 + cr)])
            }
        }
    };
    (body, facing, cs.into_iter().filter(|c| c.area() > 1e-4).collect())
}

/// Where you stand to use an item: its front clearance.
pub fn access_zone(p: &Item) -> Rect {
    if p.clear.is_empty() { p.body.shrink(-0.3) } else { p.clear[0] }
}

/// Floor kept free in front of a door: the swing and the approach.
pub fn door_zone(d: &Door, r: Rect, depth: f32) -> Rect {
    let h = d.width * 0.5;
    match d.axis {
        Axis::X => {
            if (d.at - r.z0).abs() < (d.at - r.z1).abs() {
                Rect::new(d.centre - h, r.z0, d.centre + h, r.z0 + depth)
            } else {
                Rect::new(d.centre - h, r.z1 - depth, d.centre + h, r.z1)
            }
        }
        Axis::Z => {
            if (d.at - r.x0).abs() < (d.at - r.x1).abs() {
                Rect::new(r.x0, d.centre - h, r.x0 + depth, d.centre + h)
            } else {
                Rect::new(r.x1 - depth, d.centre - h, r.x1, d.centre + h)
            }
        }
    }
}

pub fn window_blocked(w: &Window, body: &Rect) -> bool {
    let (lo, hi) = (w.centre - w.width * 0.5, w.centre + w.width * 0.5);
    match w.axis {
        Axis::X => (body.z0 - w.at).abs() < 0.5 || (body.z1 - w.at).abs() < 0.5 && body.x0 < hi && lo < body.x1,
        Axis::Z => (body.x0 - w.at).abs() < 0.5 || (body.x1 - w.at).abs() < 0.5 && body.z0 < hi && lo < body.z1,
    }
    .then(|| match w.axis {
        Axis::X => body.x0 < hi && lo < body.x1,
        Axis::Z => body.z0 < hi && lo < body.z1,
    })
    .unwrap_or(false)
}

// ------------------------------------------------------------------ walkability grid

/// A 10 cm occupancy grid of one room, used to prove a person can walk.
pub struct Grid {
    res: f32,
    r: Rect,
    nx: usize,
    nz: usize,
    blocked: Vec<u16>,
}

impl Grid {
    pub fn new(r: Rect) -> Self {
        // 10 cm cells; coarser in big halls so a check stays under about 100 000 cells
        let res = RES.max((r.area() / 100_000.0).sqrt()).min(0.25);
        let nx = ((r.w() / res).round() as usize).max(1);
        let nz = ((r.d() / res).round() as usize).max(1);
        Grid { res, r, nx, nz, blocked: vec![0; nx * nz] }
    }
    fn cells(&self, b: &Rect) -> (usize, usize, usize, usize) {
        let i0 = (((b.x0 - self.r.x0) / self.res).floor().max(0.0) as usize).min(self.nx);
        let i1 = (((b.x1 - self.r.x0) / self.res).ceil().max(0.0) as usize).min(self.nx);
        let j0 = (((b.z0 - self.r.z0) / self.res).floor().max(0.0) as usize).min(self.nz);
        let j1 = (((b.z1 - self.r.z0) / self.res).ceil().max(0.0) as usize).min(self.nz);
        (i0, i1, j0, j1)
    }
    pub fn res(&self) -> f32 {
        self.res
    }
    pub fn block(&mut self, b: &Rect, on: bool) {
        let (i0, i1, j0, j1) = self.cells(b);
        for j in j0..j1 {
            for i in i0..i1 {
                let c = &mut self.blocked[j * self.nx + i];
                if on {
                    *c += 1;
                } else {
                    *c = c.saturating_sub(1);
                }
            }
        }
    }
    /// Chamfer distance (in metres) from every cell to the nearest blocked cell or wall.
    fn distance(&self, src: &dyn Fn(usize) -> bool, walls: bool) -> Vec<f32> {
        let (nx, nz) = (self.nx, self.nz);
        let big = 1e6;
        let mut d = vec![big; nx * nz];
        for k in 0..nx * nz {
            if src(k) {
                d[k] = 0.0;
            } else if walls {
                let (i, j) = (k % nx, k / nx);
                let e = i.min(nx - 1 - i).min(j).min(nz - 1 - j) as f32 * self.res + self.res * 0.5;
                d[k] = e;
            }
        }
        let (a, b) = (self.res, self.res * std::f32::consts::SQRT_2);
        for j in 0..nz {
            for i in 0..nx {
                let k = j * nx + i;
                let mut v = d[k];
                if i > 0 {
                    v = v.min(d[k - 1] + a);
                }
                if j > 0 {
                    v = v.min(d[k - nx] + a);
                    if i > 0 {
                        v = v.min(d[k - nx - 1] + b);
                    }
                    if i + 1 < nx {
                        v = v.min(d[k - nx + 1] + b);
                    }
                }
                d[k] = v;
            }
        }
        for j in (0..nz).rev() {
            for i in (0..nx).rev() {
                let k = j * nx + i;
                let mut v = d[k];
                if i + 1 < nx {
                    v = v.min(d[k + 1] + a);
                }
                if j + 1 < nz {
                    v = v.min(d[k + nx] + a);
                    if i + 1 < nx {
                        v = v.min(d[k + nx + 1] + b);
                    }
                    if i > 0 {
                        v = v.min(d[k + nx - 1] + b);
                    }
                }
                d[k] = v;
            }
        }
        d
    }

    /// Can a person of path width 2*r_main walk between all the doors, and
    /// reach every access zone with width 2*r_acc?
    pub fn walkable(&self, doors: &[Door], room: Rect, r_main: f32, r_acc: f32, zones: Vec<Rect>) -> bool {
        let (nx, nz) = (self.nx, self.nz);
        let dist = self.distance(&|k| self.blocked[k] > 0, true);
        let seeds = |d: &Door, r: f32| -> Vec<usize> {
            let z = door_zone(d, room, 0.25 + r);
            let (i0, i1, j0, j1) = self.cells(&z);
            let mut v = vec![];
            for j in j0..j1 {
                for i in i0..i1 {
                    let k = j * nx + i;
                    if dist[k] + 1e-3 >= r {
                        v.push(k);
                    }
                }
            }
            v
        };
        let flood = |starts: &[usize], r: f32| -> Vec<bool> {
            let mut seen = vec![false; nx * nz];
            let mut q: std::collections::VecDeque<usize> = starts.iter().copied().collect();
            for s in starts {
                seen[*s] = true;
            }
            while let Some(k) = q.pop_front() {
                let (i, j) = (k % nx, k / nx);
                let mut push = |n: usize| {
                    if !seen[n] && dist[n] + 1e-3 >= r {
                        seen[n] = true;
                        q.push_back(n);
                    }
                };
                if i > 0 {
                    push(k - 1);
                }
                if i + 1 < nx {
                    push(k + 1);
                }
                if j > 0 {
                    push(k - nx);
                }
                if j + 1 < nz {
                    push(k + nx);
                }
            }
            seen
        };
        if doors.is_empty() {
            return true;
        }
        // doors connect to each other at main-path width
        let s0 = seeds(&doors[0], r_main);
        if s0.is_empty() {
            return false;
        }
        if doors.len() > 1 {
            let reach = flood(&s0, r_main);
            for d in &doors[1..] {
                let s = seeds(d, r_main);
                if s.is_empty() || !s.iter().any(|k| reach[*k]) {
                    return false;
                }
            }
        }
        // every item reachable at access width
        let sa = seeds(&doors[0], r_acc);
        if sa.is_empty() {
            return false;
        }
        let reach = flood(&sa, r_acc);
        let near = self.distance(&|k| reach[k], false);
        for z in zones {
            let (i0, i1, j0, j1) = self.cells(&z);
            let mut ok = false;
            'z: for j in j0..j1 {
                for i in i0..i1 {
                    if near[j * nx + i] <= r_acc + self.res {
                        ok = true;
                        break 'z;
                    }
                }
            }
            if !ok {
                return false;
            }
        }
        true
    }
}
