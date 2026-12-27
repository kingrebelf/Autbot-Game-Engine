//! Ports, airports and industrial zones: the parts they share.
//!
//! A site is an ordinary plan (`SettlementPlan`: roads, buildings, features) with three things a town does not have:
//! `pads`, the level ground it is built on; `paving` with `marks` and `objects` (cranes, ships, aircraft, tanks), drawn
//! by `sitedraw`; and a `Facility`, the working description that a flight or shipping game is played with: runways with
//! their numbers and approach aids, stands and taxiways, berths with depth and length, channels, loading zones, road
//! gates with the lorries a day behind them, the firms that work there. `airport`, `harbour` and `industry` plan them,
//! `siting` finds where they belong, `flight` turns a facility into procedures.
//!
//! What a site is made of follows the technology level (`epoch`): the same call gives a beach with canoes, a Roman
//! mole, a steam-age dock or a container terminal.

use super::geom::{self, r2, Obb, Rng};
use super::grade::{Disc, Graded};
use super::names::{self, Name, Place};
use super::roads::{Road, Router};
use super::rules::RuleSet;
use super::settlement::{obb_from, SettlementPlan, Site};
use super::terrain::Ground;
use crate::engine::StampDef;
use glam::Vec2;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const KINDS: [&str; 3] = ["airport", "port", "industrial"];

// ------------------------------------------------------------------ level ground

/// A level rectangle of ground (terrain edit kinds 5 and 6): from `a` to `b`, `half` to each side, sloping evenly from
/// `ya` to `yb`, easing into the land over `ease` metres outside it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pad {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub half: f32,
    pub ya: f32,
    pub yb: f32,
    pub ease: f32,
    /// No plants on it.
    pub bare: bool,
}

impl Pad {
    /// Distance outside the rectangle (0 inside) and the pad's height there.
    pub fn at(&self, p: Vec2) -> (f32, f32) {
        let (a, d) = (Vec2::from(self.a), Vec2::from(self.b) - Vec2::from(self.a));
        let len = d.length().max(1e-3);
        let u = (p - a).dot(d) / (len * len);
        let t = u.clamp(0.0, 1.0);
        let side = ((p - a - d * u).length() - self.half).max(0.0);
        (side.hypot((u - t) * len), self.ya + (self.yb - self.ya) * t)
    }
    pub fn stamp(&self, body: &str) -> StampDef {
        StampDef { road_end: Some([self.b[0], self.yb, self.b[1]]), x: self.a[0], z: self.a[1], radius: self.half, height: self.ya, kind: if self.bare { 5.0 } else { 6.0 }, falloff: self.ease, body: body.into() }
    }
    pub fn obb(&self) -> Obb {
        let (a, b) = (Vec2::from(self.a), Vec2::from(self.b));
        Obb { c: (a + b) * 0.5, half: Vec2::new(self.half, a.distance(b) * 0.5), angle: geom::seg_angle(b - a) }
    }
}

/// The land with a plan's grading and pads on it: what the plan stands on once it is built.
pub struct Shaped<'a> {
    land: Graded<'a>,
    pads: &'a [Pad],
}

impl<'a> Shaped<'a> {
    pub fn new(land: &'a dyn Ground, discs: &'a [Disc], pads: &'a [Pad]) -> Shaped<'a> {
        Shaped { land: Graded::new(land, discs), pads }
    }
    fn lay(&self, x: f32, z: f32, mut h: f32) -> f32 {
        let p = Vec2::new(x, z);
        for q in self.pads {
            let (d, y) = q.at(p);
            let e = q.ease.max(0.01);
            if d < e {
                let t = d / e;
                h += (y - h) * (1.0 - t * t * (3.0 - 2.0 * t));
            }
        }
        h
    }
}

impl Ground for Shaped<'_> {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.lay(x, z, self.land.height(x, z))
    }
    fn water_level(&self) -> f32 {
        self.land.water_level()
    }
    fn water_at(&self, x: f32, z: f32) -> f32 {
        self.land.water_at(x, z)
    }
    fn height_water(&self, x: f32, z: f32) -> (f32, f32) {
        let (h, w) = self.land.height_water(x, z);
        (self.lay(x, z, h), w)
    }
}

// ------------------------------------------------------------------ what is drawn

/// A paved area: a quadrilateral, corners in order.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Paving {
    pub kind: String,
    /// asphalt, concrete, gravel, setts, stone_paving, grass, dirt, rail_ballast
    pub surface: String,
    pub corners: [[f32; 2]; 4],
    /// Higher layers cover lower ones.
    pub layer: u8,
}

/// Paint on the paving: a line, or a text.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub w: f32,
    /// white, yellow, red, black, blue
    pub color: String,
    /// Dash and gap in metres (0 = solid).
    pub dash: f32,
    pub gap: f32,
    /// A text: it reads upright for someone looking from `a` towards `b`, `w` metres tall, `b` only gives the direction.
    pub text: String,
}

/// A small light on the ground (runway edges, approach lines, dock edges), shining after dark.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Dot {
    pub p: [f32; 2],
    /// Height over the ground.
    pub h: f32,
    /// white, amber, red, green, blue
    pub color: String,
}

/// Anything of the site that is not a building: a crane, a ship, a parked aircraft, a stack of containers.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Object {
    /// The item of `sitekit`.
    pub kind: String,
    pub pos: [f32; 3],
    /// Heading as an entity's yaw: 0 faces north (-Z), 90 east.
    pub yaw_deg: f32,
    /// Width (across), height and length in metres.
    pub size: [f32; 3],
    pub colors: Vec<[f32; 3]>,
    /// Lettering on it.
    pub text: String,
    pub seed: u64,
    /// It is moved by the site's traffic (a ship at its berth, an aircraft on its stand).
    pub mobile: bool,
}

// ------------------------------------------------------------------ how it works

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Gate {
    pub id: String,
    pub pos: [f32; 3],
    /// Direction out of the site, unit vector [x, z].
    pub out: [f32; 2],
    /// freight, passengers, staff
    pub kind: String,
    pub trucks_per_day: f32,
    pub vehicles_per_day: f32,
    /// Lanes each way the road behind it wants.
    pub lanes: u32,
    pub road_class: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Runway {
    /// "09L/27R"
    pub id: String,
    /// The number painted at end `a`, for landing from `a` towards `b`, and the one at `b`.
    pub ident: [String; 2],
    pub a: [f32; 3],
    pub b: [f32; 3],
    /// Compass heading from `a` to `b`, degrees.
    pub heading_deg: f32,
    pub length_m: f32,
    pub width_m: f32,
    pub surface: String,
    /// none, visual, papi, ils
    pub aids: String,
    pub lights: bool,
}

/// A line aircraft taxi along, in order from the runway or apron end.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Taxiway {
    pub id: String,
    pub width_m: f32,
    pub points: Vec<[f32; 2]>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stand {
    pub id: String,
    pub pos: [f32; 3],
    /// Where the nose points.
    pub yaw_deg: f32,
    /// Largest span it takes.
    pub span_m: f32,
    /// light, commuter, narrow, wide, cargo, hangar, helicopter, evtol, space
    pub class: String,
    /// The terminal gate ("" = remote, bus or walk).
    pub gate: String,
    pub jet_bridge: bool,
    /// Taxiway points from the apron lane to the stand.
    pub lead_in: Vec<[f32; 2]>,
    pub operator: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Berth {
    pub id: String,
    /// Middle of the ship when moored, at the waterline.
    pub pos: [f32; 3],
    pub yaw_deg: f32,
    pub length_m: f32,
    pub depth_m: f32,
    /// container, bulk, tanker, general, ro_ro, passenger, ferry, fishing, dry_dock, fitting_out, beach
    pub kind: String,
    pub cranes: u32,
    pub operator: String,
    /// The ship size it is built for: length and draught.
    pub max_ship_m: f32,
    pub max_draught_m: f32,
}

/// Where goods change hands: a quay, a lorry dock, a rail siding, a freighter stand, a store.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Loading {
    pub id: String,
    /// quay, truck_dock, rail, air_cargo, yard, silo, tank_farm, store
    pub kind: String,
    pub pos: [f32; 3],
    pub yaw_deg: f32,
    /// Ground a vehicle must stop in, metres.
    pub zone: [f32; 2],
    pub firm: String,
    /// Goods that leave and goods that arrive here.
    pub out: Vec<String>,
    pub needs: Vec<String>,
    pub tonnes_per_day: f32,
    pub capacity_t: f32,
    /// How fast it is loaded or unloaded.
    pub tonnes_per_hour: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Firm {
    pub id: String,
    pub name: Name,
    pub kind: String,
    pub pos: [f32; 2],
    pub makes: Vec<String>,
    pub needs: Vec<String>,
    /// Site ids of its buildings.
    pub buildings: Vec<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Facility {
    /// airport, port, industrial
    pub kind: String,
    pub size: String,
    pub name: Name,
    /// What the town it serves is called on signs.
    pub town: String,
    pub year: i32,
    pub technology: f32,
    pub region: String,
    pub era: String,
    pub centre: [f32; 2],
    pub elevation_m: f32,
    pub body: String,
    pub gates: Vec<Gate>,
    /// Circles nothing else may be built in: [x, z, radius].
    pub keep_clear: Vec<[f32; 3]>,
    pub freight_t_per_day: f32,
    pub trucks_per_day: f32,
    pub passengers_per_day: f32,
    pub operators: Vec<Name>,
    // airports
    pub runways: Vec<Runway>,
    pub taxiways: Vec<Taxiway>,
    pub stands: Vec<Stand>,
    pub flights_per_day: f32,
    /// Side the circuits are flown on, seen along the first runway: "left" or "right" (away from the town).
    pub circuit: String,
    pub tower: Option<[f32; 3]>,
    // ports
    pub berths: Vec<Berth>,
    /// The way in from open water to the turning basin: [x, z].
    pub channel: Vec<[f32; 2]>,
    pub channel_depth_m: f32,
    /// Turning circle [x, z, radius] and anchorage outside.
    pub turning: Option<[f32; 3]>,
    pub anchorage: Option<[f32; 3]>,
    pub ships_per_day: f32,
    // industry and freight
    pub loading: Vec<Loading>,
    pub firms: Vec<Firm>,
    /// 0 quiet .. 1 as loud as a jet runway, felt within `noise_m`.
    pub noise: f32,
    pub noise_m: f32,
    pub notes: Vec<String>,
}

/// What a site is told, whichever kind it is.
#[derive(Clone, Debug, Default)]
pub struct SiteOptions {
    pub seed: u64,
    /// Name of the plan, used in lore ids.
    pub plan: String,
    /// "" = chosen by technology and population.
    pub size: String,
    /// The people it serves.
    pub population: u32,
    pub town: String,
    /// The town's centre, for the way roads and circuits face.
    pub town_at: Option<Vec2>,
    /// Industrial zones: the kinds of works wanted (empty = what the time and the neighbours suggest).
    pub industries: Vec<String>,
    /// "port", "airport" or "" for an industrial zone's neighbour.
    pub beside: String,
    /// Compass direction the wind usually blows from, degrees.
    pub wind_from_deg: f32,
}

// ------------------------------------------------------------------ building a site plan

/// Local axes of a site: `u` along the runway or quay, `v` across it (towards the buildings).
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub o: Vec2,
    pub u: Vec2,
    pub v: Vec2,
}

impl Frame {
    pub fn new(o: Vec2, u: Vec2, v_side: f32) -> Frame {
        let u = u.normalize_or(Vec2::X);
        Frame { o, u, v: Vec2::new(-u.y, u.x) * v_side.signum() }
    }
    pub fn at(&self, s: f32, t: f32) -> Vec2 {
        self.o + self.u * s + self.v * t
    }
    pub fn local(&self, p: Vec2) -> Vec2 {
        Vec2::new((p - self.o).dot(self.u), (p - self.o).dot(self.v))
    }
    pub fn dir(&self, s: f32, t: f32) -> Vec2 {
        self.u * s + self.v * t
    }
}

/// Entity yaw (degrees) of something whose front (-Z) looks along `d`.
pub fn yaw_facing(d: Vec2) -> f32 {
    r2(geom::seg_angle(-d).to_degrees())
}

/// Compass heading of a direction: 0 north (-z), 90 east (+x).
pub fn compass(d: Vec2) -> f32 {
    d.x.atan2(-d.y).to_degrees().rem_euclid(360.0)
}

/// The direction of a compass heading.
pub fn heading_dir(deg: f32) -> Vec2 {
    let (s, c) = deg.to_radians().sin_cos();
    Vec2::new(s, -c)
}

/// The workbench the planners share.
pub struct Yard<'a> {
    pub land: &'a dyn Ground,
    pub rs: &'a RuleSet,
    pub opt: &'a SiteOptions,
    pub rng: Rng,
    pub f: Frame,
    pub plan: SettlementPlan,
    pub fac: Facility,
}

impl<'a> Yard<'a> {
    pub fn new(land: &'a dyn Ground, rs: &'a RuleSet, opt: &'a SiteOptions, kind: &str, f: Frame) -> Yard<'a> {
        let plan = SettlementPlan { seed: opt.seed, centre: [r2(f.o.x), r2(f.o.y)], label: kind.into(), rules: rs.label.clone(), ..SettlementPlan::empty() };
        let fac = Facility { kind: kind.into(), year: rs.year, technology: rs.technology, region: rs.region.clone(), era: rs.era.clone(), centre: [r2(f.o.x), r2(f.o.y)], town: opt.town.clone(), ..Default::default() };
        Yard { land, rs, opt, rng: Rng::new(opt.seed ^ geom::hash_str(kind)), f, plan, fac }
    }

    pub fn has(&self, cap: &str) -> bool {
        super::epoch::has(self.rs.technology, cap)
    }

    pub fn place(&self) -> Place {
        Place::of(self.rs, &self.opt.town)
    }

    /// The made-up (or chosen) name of a firm; `id` is what the lore book calls it: "<plan>/<id>".
    pub fn name(&self, kind: &str, id: &str) -> Name {
        let place = self.place().at(&format!("{}/{id}", self.opt.plan));
        let seed = self.opt.seed ^ geom::hash_str(id);
        // two firms on one site do not share a name (unless the lore book says so)
        let taken = |n: &Name| self.fac.firms.iter().any(|f| f.name.name == n.name);
        (0..8u64).map(|i| names::company(kind, seed.wrapping_add(i * 0x9E37_79B9), &place)).find(|n| !taken(n)).unwrap_or_else(|| names::company(kind, seed, &place))
    }

    /// Height of the finished ground.
    pub fn h(&self, p: Vec2) -> f32 {
        Shaped::new(self.land, &[], &self.plan.pads).height(p.x, p.y)
    }

    pub fn pad(&mut self, s: [f32; 2], t: [f32; 2], y: [f32; 2], ease: f32, bare: bool) {
        let m = (t[0] + t[1]) * 0.5;
        let (a, b) = (self.f.at(s[0], m), self.f.at(s[1], m));
        self.plan.pads.push(Pad { a: a.into(), b: b.into(), half: (t[1] - t[0]).abs() * 0.5, ya: y[0], yb: y[1], ease, bare });
    }

    /// The best level for a rectangle: its mean height, at least `lo`, and the greatest cut or fill that takes.
    pub fn level(&self, s: [f32; 2], t: [f32; 2], lo: f32) -> (f32, f32) {
        let (mut sum, mut min, mut max) = (0.0, f32::MAX, f32::MIN);
        const N: usize = 9;
        for i in 0..N {
            for j in 0..N {
                let k = |r: [f32; 2], i: usize| r[0] + (r[1] - r[0]) * i as f32 / (N - 1) as f32;
                let p = self.f.at(k(s, i), k(t, j));
                let h = self.land.height(p.x, p.y);
                sum += h;
                min = min.min(h);
                max = max.max(h);
            }
        }
        let y = (sum / (N * N) as f32).max(lo);
        (r2(y), (max - y).max(y - min))
    }

    pub fn pave(&mut self, kind: &str, surface: &str, s: [f32; 2], t: [f32; 2], layer: u8) {
        let c = [(s[0], t[0]), (s[1], t[0]), (s[1], t[1]), (s[0], t[1])].map(|(a, b)| self.f.at(a, b).into());
        self.plan.paving.push(Paving { kind: kind.into(), surface: surface.into(), corners: c, layer });
    }

    /// A paved strip from one point to another, in the frame's coordinates.
    pub fn strip(&mut self, kind: &str, surface: &str, a: (f32, f32), b: (f32, f32), w: f32, layer: u8) {
        let (p, q) = (self.f.at(a.0, a.1), self.f.at(b.0, b.1));
        let d = (q - p).normalize_or(Vec2::X);
        let n = Vec2::new(-d.y, d.x) * w * 0.5;
        self.plan.paving.push(Paving { kind: kind.into(), surface: surface.into(), corners: [(p - n).into(), (q - n).into(), (q + n).into(), (p + n).into()], layer });
    }

    /// Paved triangle that rounds the inside of a right-angled turn.
    pub fn fillet(&mut self, kind: &str, surface: &str, corner: (f32, f32), ds: f32, dt: f32, layer: u8) {
        // three slices approximate the quarter circle
        let at = |k: f32| {
            let (s, c) = (k * std::f32::consts::FRAC_PI_2).sin_cos();
            (corner.0 + ds * (1.0 - s), corner.1 + dt * (1.0 - c))
        };
        for i in 0..4 {
            let (a, b) = (at(i as f32 / 4.0), at((i + 1) as f32 / 4.0));
            let o = self.f.at(corner.0, corner.1);
            let (p, q) = (self.f.at(a.0, a.1), self.f.at(b.0, b.1));
            self.plan.paving.push(Paving { kind: kind.into(), surface: surface.into(), corners: [o.into(), p.into(), q.into(), q.into()], layer });
        }
    }

    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), w: f32, color: &str) {
        self.dashes(a, b, w, color, 0.0, 0.0);
    }

    pub fn dashes(&mut self, a: (f32, f32), b: (f32, f32), w: f32, color: &str, dash: f32, gap: f32) {
        let (a, b) = (self.f.at(a.0, a.1), self.f.at(b.0, b.1));
        self.plan.marks.push(Mark { a: a.into(), b: b.into(), w, color: color.into(), dash, gap, ..Default::default() });
    }

    pub fn dot(&mut self, at: (f32, f32), h: f32, color: &str) {
        let p = self.f.at(at.0, at.1);
        self.plan.dots.push(Dot { p: p.into(), h, color: color.into() });
    }

    pub fn dot_run(&mut self, a: (f32, f32), b: (f32, f32), step: f32, color: &str) {
        let n = ((b.0 - a.0).hypot(b.1 - a.1) / step).floor() as i32;
        for i in 0..=n {
            let k = i as f32 / n.max(1) as f32;
            self.dot((a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k), 0.3, color);
        }
    }

    /// A text on the ground, centred at `at`, that reads upright looking along `dir`.
    pub fn text(&mut self, at: (f32, f32), dir: Vec2, height: f32, color: &str, text: &str) {
        let a = self.f.at(at.0, at.1);
        self.plan.marks.push(Mark { a: a.into(), b: (a + dir).into(), w: height, color: color.into(), text: text.into(), ..Default::default() });
    }

    /// An object on the ground (or at a height of its own), its front looking along `face`.
    pub fn put(&mut self, kind: &str, at: (f32, f32), face: Vec2, size: [f32; 3]) -> &mut Object {
        let p = self.f.at(at.0, at.1);
        let y = self.h(p);
        let seed = self.rng.next_u64() >> 40;
        self.plan.objects.push(Object { kind: kind.into(), pos: [r2(p.x), r2(y), r2(p.y)], yaw_deg: yaw_facing(face), size, seed, ..Default::default() });
        self.plan.objects.last_mut().expect("just pushed")
    }

    /// A building with its front towards `face`. `w` along the front, `d` deep. None if the kind is unknown.
    pub fn building(&mut self, key: &str, at: (f32, f32), face: Vec2, w: f32, d: f32, floors: u32) -> Option<usize> {
        let bt = self.rs.buildings.get(key)?;
        let c = self.f.at(at.0, at.1);
        let o = obb_from(c, w, d, geom::seg_angle(-face));
        let g = o.corners().iter().chain([&c]).map(|p| self.h(*p)).fold((f32::MAX, f32::MIN), |(l, h), y| (l.min(y), h.max(y)));
        let floor_y = g.1 + 0.15;
        let floors = floors.max(1);
        // (a clubhouse is lower than an airport hall)
        let storey = if key == "airport_terminal" { super::terminal::storey(w, bt.floor_height_m) } else { bt.floor_height_m };
        let roof_h = super::settlement::roof_height(bt, w);
        let door = o.to_world(Vec2::new(0.0, -o.half.y));
        let id = self.plan.buildings.len();
        let pick = |r: &mut Rng, l: &[String]| if l.is_empty() { String::new() } else { l[r.int(0, l.len() as i64 - 1) as usize].clone() };
        let wall = if bt.wall_material.is_empty() { pick(&mut self.rng, &self.rs.materials.walls) } else { bt.wall_material.clone() };
        let roof_material = if bt.roof == "thatch" { "thatch".into() } else { pick(&mut self.rng, &self.rs.materials.roofs) };
        self.plan.buildings.push(Site {
            id,
            trade: String::new(),
            building: key.into(),
            label: bt.label.clone(),
            category: bt.category.clone(),
            form: bt.form.clone(),
            roof: bt.roof.clone(),
            tier: "middle".into(),
            landmark: false,
            plot: None,
            centre: [r2(c.x), r2(c.y)],
            size: [r2(w), r2(d)],
            angle_deg: r2(o.angle.to_degrees()),
            floors,
            floor_height_m: storey,
            height_m: r2(floors as f32 * storey.max(2.0) + roof_h),
            floor_y: r2(floor_y),
            ground_min: r2(g.0),
            ground_max: r2(g.1),
            pad: None,
            land: Default::default(),
            door: [r2(door.x), r2(door.y)],
            households: 0,
            occupants: if bt.m2_per_occupant > 0.0 { (w * d * floors as f32 / bt.m2_per_occupant) as u32 } else { 0 },
            // (tarred or bare boards: red paint for barns is a later fashion)
            color: if key == "barn" && self.rs.year < 1750 { [0.31, 0.25, 0.19] } else { bt.color },
            roof_color: bt.roof_color,
            party_wall: false,
            stilts: false,
            form_params: bt.form_params.clone(),
            seed: self.rng.next_u64() >> 12,
            wall_material: wall,
            roof_material,
            era: self.rs.era.clone(),
            region: self.rs.region.clone(),
            district: String::new(),
            jobs: self.rs.jobs.estimate(key, &bt.category, &bt.occupancy, w * d * floors as f32),
            lot: None,
            name: String::new(),
            sign_rgb: [0.12, 0.14, 0.18],
            year: self.rs.year,
            obb: o,
        });
        Some(id)
    }

    /// Put a firm's name on a building.
    pub fn title(&mut self, i: Option<usize>, n: &Name) {
        if let Some(b) = i.and_then(|i| self.plan.buildings.get_mut(i)) {
            // (names were not painted across walls before most people could read them)
            b.name = if self.rs.year < 1700 { String::new() } else { n.name.clone() };
            // the darkest of its colours reads on any wall
            b.sign_rgb = (0..3).map(|i| n.rgb(i)).min_by(|a, b| (a[0] + a[1] + a[2]).total_cmp(&(b[0] + b[1] + b[2]))).unwrap_or(b.sign_rgb);
        }
    }

    /// The road class for a job, from the ones this era has: "freight", "main", "service".
    pub fn class(&self, job: &str) -> String {
        let r = &self.rs.roads;
        if !self.has("paved_road") {
            return r.street_class.clone(); // a beaten path
        }
        let wanted: &[&str] = match job {
            "freight" => &["dual", "freight", "main", "avenue", "via", "high_street", "road"],
            "main" => &["main", "avenue", "via", "high_street", "road"],
            _ => &["street", "road", "lane"],
        };
        wanted.iter().find(|c| r.classes.contains_key(**c) && self.fits(c)).map_or(if job == "service" { r.street_class.clone() } else { r.arterial_class.clone() }, |c| c.to_string())
    }

    fn fits(&self, c: &str) -> bool {
        // (motor roads of the base rules are in every era's table)
        self.rs.roads.classes[c].lanes == 0 || self.has("macadam")
    }

    /// A road through points of the frame.
    pub fn road(&mut self, class: &str, pts: &[(f32, f32)], role: &str) -> Option<usize> {
        let line: Vec<Vec2> = pts.iter().map(|p| self.f.at(p.0, p.1)).collect();
        let g = Shaped::new(self.land, &[], &self.plan.pads);
        let id = self.plan.roads.len();
        let r: Road = Router { g: &g, rs: self.rs, seed: self.opt.seed }.build(id, class, &line, role).ok()?;
        self.plan.roads.push(r);
        Some(id)
    }

    /// A gate where a site road ends at the edge.
    pub fn gate(&mut self, id: &str, at: (f32, f32), out: Vec2, kind: &str, trucks: f32, vehicles: f32) {
        let p = self.f.at(at.0, at.1);
        // a lane carries about 900 vehicles an hour at the peak, a tenth of the day's traffic; a lorry counts for 2.5
        let lanes = (((vehicles - trucks).max(0.0) + trucks * 2.5) * 0.1 * 0.6 / 900.0).ceil().clamp(1.0, 4.0) as u32;
        let y = self.h(p);
        let class = self.class(if trucks > 200.0 { "freight" } else { "main" });
        self.fac.gates.push(Gate { id: id.into(), pos: [r2(p.x), r2(y), r2(p.y)], out: [r2(out.x), r2(out.y)], kind: kind.into(), trucks_per_day: trucks.round(), vehicles_per_day: vehicles.round(), lanes: if trucks > 3000.0 { lanes.max(2) } else { lanes }, road_class: class });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn loading(&mut self, id: &str, kind: &str, at: (f32, f32), face: Vec2, zone: [f32; 2], firm: &str, out: &[String], needs: &[String], per_day: f32) {
        let p = self.f.at(at.0, at.1);
        let y = self.h(p);
        let rate = match kind {
            "quay" => 600.0,
            "tank_farm" | "silo" => 900.0,
            "rail" => 400.0,
            "air_cargo" => 60.0,
            _ => 80.0,
        } * if self.has("container") { 1.0 } else if self.has("steam") { 0.25 } else { 0.05 };
        self.fac.loading.push(Loading { id: id.into(), kind: kind.into(), pos: [r2(p.x), r2(y), r2(p.y)], yaw_deg: yaw_facing(face), zone, firm: firm.into(), out: out.to_vec(), needs: needs.to_vec(), tonnes_per_day: per_day.round(), capacity_t: (per_day * 4.0).round(), tonnes_per_hour: rate });
    }

    /// A fence round a rectangle, with gaps (metres along `s` on the side `t1`).
    pub fn fence(&mut self, s: [f32; 2], t: [f32; 2], gaps: &[(f32, f32)]) {
        let kind = if self.has("electricity") { "security" } else if self.has("steam") { "railing" } else { "wall" };
        let mut runs: Vec<((f32, f32), (f32, f32))> = vec![((s[0], t[0]), (s[1], t[0])), ((s[0], t[0]), (s[0], t[1])), ((s[1], t[0]), (s[1], t[1]))];
        let mut at = s[0];
        let mut g: Vec<(f32, f32)> = gaps.iter().map(|(c, w)| (c - w * 0.5, c + w * 0.5)).collect();
        g.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (a, b) in g.into_iter().chain([(s[1], s[1])]) {
            if a > at + 1.0 {
                runs.push(((at, t[1]), (a.min(s[1]), t[1])));
            }
            at = at.max(b);
        }
        for (a, b) in runs {
            let (p, q) = (self.f.at(a.0, a.1), self.f.at(b.0, b.1));
            self.plan.fences.push(FenceRun { kind: kind.into(), a: p.into(), b: q.into() });
        }
    }

    /// Wrap up: the plan's radius, stats and facility.
    pub fn finish(mut self) -> SettlementPlan {
        // the site's own roads meet with open kerbs
        super::grading::join(&mut self.plan.roads.iter_mut().collect::<Vec<_>>());
        let c = Vec2::from(self.plan.centre);
        let mut r = 50.0f32;
        for p in &self.plan.pads {
            for q in p.obb().corners() {
                r = r.max(q.distance(c));
            }
        }
        self.plan.radius_m = r2(r);
        if self.fac.trucks_per_day == 0.0 {
            self.fac.trucks_per_day = self.fac.gates.iter().map(|g| g.trucks_per_day).sum();
        }
        let f = &self.fac;
        self.plan.label = if f.name.name.is_empty() { f.kind.clone() } else { f.name.name.clone() };
        self.plan.year = f.year;
        self.plan.stats = json!({
            "site": f.kind, "size": f.size, "era": f.era, "region": f.region, "year": f.year, "technology": f.technology,
            "freight_per_day": f.freight_t_per_day.round(), "trucks_per_day": f.trucks_per_day.round(), "passengers_per_day": f.passengers_per_day.round(),
            "keep_clear": f.keep_clear,
        });
        self.plan.notes.extend(f.notes.iter().cloned());
        self.plan.facility = Some(self.fac);
        self.plan
    }
}

/// A straight run of fence.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FenceRun {
    pub kind: String,
    pub a: [f32; 2],
    pub b: [f32; 2],
}

/// Livery colours of a firm as sRGB fractions.
pub fn livery(n: &Name) -> Vec<[f32; 3]> {
    (0..3).map(|i| n.rgb(i)).collect()
}

/// Something is wrong with a site as planned: a rule it breaks, in words. Used by the tools and the tests.
pub fn check(plan: &SettlementPlan, land: &dyn Ground) -> Vec<Value> {
    let mut out = vec![];
    let Some(f) = &plan.facility else { return out };
    let g = plan.ground(land);
    let mut say = |code: &str, message: String| out.push(json!({"code": code, "message": message}));
    // buildings stand on level, dry ground, clear of each other, of roads and of runways
    for (i, b) in plan.buildings.iter().enumerate() {
        let (lo, hi, wet) = super::settlement::footprint_ground(&g, &b.obb);
        if wet && !b.stilts {
            say("in_water", format!("{} {} stands in water", b.building, b.id));
        }
        if hi - lo > 1.6 {
            say("uneven", format!("{} {}: the ground under it varies by {:.1} m", b.building, b.id, hi - lo));
        }
        for o in plan.buildings.iter().skip(i + 1).filter(|o| o.obb.overlaps(&b.obb)) {
            say("overlap", format!("{} {} and {} {} overlap", b.building, b.id, o.building, o.id));
        }
        for r in &plan.roads {
            let xz = r.xz();
            if xz.windows(2).any(|w| b.obb.hits_segment(w[0], w[1], r.width_m * 0.5 - 0.3)) {
                say("on_road", format!("{} {} stands on road {} ({})", b.building, b.id, r.id, r.role));
            }
        }
        for w in &f.runways {
            let (a, c) = (Vec2::new(w.a[0], w.a[2]), Vec2::new(w.b[0], w.b[2]));
            let clear = b.obb.c.distance(geom_near(b.obb.c, a, c)) - b.obb.half.length();
            // transitional surface: nothing within the strip, then no higher than one in seven
            let strip = if w.length_m >= 1200.0 { 75.0 } else { 25.0 };
            if clear < strip + b.height_m * 7.0 * 0.35 {
                say("obstacle", format!("{} {} ({:.0} m tall) stands {clear:.0} m from runway {}", b.building, b.id, b.height_m, w.id));
            }
        }
    }
    for w in &f.runways {
        let grade = (w.b[1] - w.a[1]).abs() / w.length_m.max(1.0);
        if grade > 0.0151 {
            say("runway_grade", format!("runway {} climbs {:.1}%", w.id, grade * 100.0));
        }
        let (a, b) = (Vec2::new(w.a[0], w.a[2]), Vec2::new(w.b[0], w.b[2]));
        for i in 0..=40 {
            let p = a.lerp(b, i as f32 / 40.0);
            let want = w.a[1] + (w.b[1] - w.a[1]) * i as f32 / 40.0;
            if (g.height(p.x, p.y) - want).abs() > 0.3 {
                say("runway_ground", format!("runway {}: the ground is {:.1} m off at {:.0} m", w.id, g.height(p.x, p.y) - want, w.length_m * i as f32 / 40.0));
                break;
            }
        }
    }
    for (i, s) in f.stands.iter().enumerate() {
        for o in f.stands.iter().skip(i + 1) {
            let d = Vec2::new(s.pos[0] - o.pos[0], s.pos[2] - o.pos[2]).length();
            if d < (s.span_m + o.span_m) * 0.5 {
                say("stands", format!("stands {} and {} are {d:.0} m apart for spans of {:.0} and {:.0} m", s.id, o.id, s.span_m, o.span_m));
            }
        }
    }
    for b in &f.berths {
        let c = Vec2::new(b.pos[0], b.pos[2]);
        let d = heading_dir(-b.yaw_deg);
        for k in [-0.45, 0.0, 0.45] {
            let p = c + d * b.length_m * k;
            let depth = g.water_level() - g.height(p.x, p.y);
            if b.kind != "beach" && b.kind != "dry_dock" && depth < b.depth_m - 0.6 {
                say("berth_depth", format!("berth {}: {depth:.1} m of water where it wants {:.1}", b.id, b.depth_m));
                break;
            }
        }
    }
    for w in f.channel.windows(2) {
        let (a, b) = (Vec2::from(w[0]), Vec2::from(w[1]));
        let n = (a.distance(b) / 40.0).ceil().max(1.0) as i32;
        let worst = (0..=n).map(|i| a.lerp(b, i as f32 / n as f32)).map(|p| g.water_level() - g.height(p.x, p.y)).fold(f32::MAX, f32::min);
        if worst < f.channel_depth_m - 0.6 {
            say("channel_depth", format!("the channel is {worst:.1} m deep near {:.0}, {:.0}, wanted {:.1}", a.x, a.y, f.channel_depth_m));
        }
    }
    if f.gates.is_empty() {
        say("no_gate", "no road leads in".into());
    }
    out
}

fn geom_near(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let (_, t) = geom::dist_point_seg(p, a, b);
    a.lerp(b, t)
}
