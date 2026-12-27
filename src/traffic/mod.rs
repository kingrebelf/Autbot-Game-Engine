//! Traffic AI: procedural cars that drive the lane-level road network.
//!
//! [`TrafficSim`] is the whole traffic of one body as plain data over a [`RoadNetwork`]: every car's lane or
//! connector, distance along it, speed, route, driver personality and state. It needs no engine, so the tests run
//! it directly. Each step every car:
//!
//! - follows the car ahead with the Intelligent Driver Model (idm.rs), across lane ends and through junctions;
//! - slows for bends and lower limits, stops at red and (when it can) yellow lights, stop signs and full lanes
//!   after the junction, gives way where it must and books its way through a junction (junction.rs);
//! - stops for people on crossings and in the road, brakes and swerves for other vehicles;
//! - changes lane with MOBIL for its route and to overtake, or overtakes in the opposing lane on two-lane roads
//!   (lanechange.rs);
//! - pulls over for emergency vehicles, stops with hazards after a crash, parks at its destination.
//!
//! Far from the camera cars are *abstract*: data only, updated every half second. Near it the engine glue
//! (world.rs) gives them a body through the fleet API (`vehicle::fleet`) at the Light level with their exact lane
//! path, and reads their pose back; the fleet's own policy promotes them to Rigid near the player.

// tools and tests use most of this; some of the public API is for game code that comes later
#![allow(dead_code)]

pub mod bays;
pub mod bus;
pub mod driver;
pub mod idm;
pub mod junction;
pub mod lanechange;
pub mod room;
pub mod spawn;
pub mod tools;
pub mod touch;
pub mod world;

#[cfg(test)]
mod tests;

pub use driver::{DriverParams, Personality, PersonalityMix};

use crate::roadnet::geom;
use crate::roadnet::*;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use bays::Maneuver;
use std::collections::{HashMap, HashSet, VecDeque};

pub type CarId = u32;

/// Where a car is: a lane or a connector through a junction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Seg {
    Lane(LaneId),
    Conn(ConnectorId),
}

/// A car (or the ghost of one changing lane or overtaking) in a segment's occupancy list.
#[derive(Clone, Copy, Debug)]
pub struct Occ {
    pub s: f32,
    pub idx: usize,
    /// lateral offset in that segment's frame (positive right)
    pub lat: f32,
    /// moving against the segment's direction (overtaking in the opposing lane)
    pub reverse: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyKind {
    Sedan,
    Hatch,
    Estate,
    Suv,
    Pickup,
    /// a saloon of the 1950s and 60s
    Classic,
    /// a saloon of about 1930
    Vintage,
    /// a delivery van of those years
    Delivery,
    Van,
    /// goes round the bus stops (bus.rs)
    Bus,
    /// and one of the 1940s to 60s
    Omnibus,
}

impl BodyKind {
    pub fn name(self) -> &'static str {
        match self {
            BodyKind::Sedan => "sedan",
            BodyKind::Hatch => "hatch",
            BodyKind::Estate => "estate",
            BodyKind::Suv => "suv",
            BodyKind::Pickup => "pickup",
            BodyKind::Classic => "classic",
            BodyKind::Vintage => "vintage",
            BodyKind::Delivery => "delivery",
            BodyKind::Van => "van",
            BodyKind::Bus => "bus",
            BodyKind::Omnibus => "omnibus",
        }
    }
    /// length, width (m) of the procedural car
    pub fn size(self) -> (f32, f32) {
        match self {
            BodyKind::Sedan => (4.6, 1.8),
            BodyKind::Hatch => (4.0, 1.75),
            BodyKind::Estate => (4.75, 1.8),
            BodyKind::Suv => (4.65, 1.87),
            BodyKind::Pickup => (5.5, 1.92),
            BodyKind::Classic => (4.55, 1.7),
            BodyKind::Vintage | BodyKind::Delivery => (4.2, 1.68),
            BodyKind::Van => (5.2, 2.0),
            BodyKind::Bus | BodyKind::Omnibus => (7.5, 2.2),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dest {
    /// a point on a lane: the trip ends there
    Lane { lane: LaneId, s: f32 },
    /// a parking space (left from `lane` at `s`): the car parks there
    Space { space: SpaceId, lane: LaneId, s: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CarState {
    Driving,
    /// driving into its bay
    Parking,
    Parked { until: f64 },
    /// pulling out of its bay
    Leaving,
    /// stopped after a collision, hazards on, until it is towed away
    Crashed { until: f64 },
    /// an emergency vehicle at its destination
    OnScene { until: f64 },
    /// a bus with its door open
    AtStop { until: f64 },
}

#[derive(Clone, Copy, Debug)]
pub struct Overtake {
    pub passing: CarId,
    /// lateral offset of the opposing lane's centre
    pub shift: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViolationKind {
    RedLight,
    Speeding,
    WrongWay,
    Collision,
}

#[derive(Clone, Debug, Serialize)]
pub struct Violation {
    pub t: f64,
    /// the traffic car, or None for the player's car
    pub car: Option<CarId>,
    pub kind: ViolationKind,
    pub road: Option<u32>,
    pub junction: Option<u32>,
    pub speed_ms: f32,
    pub limit_ms: f32,
    pub position: [f32; 2],
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ObstacleKind {
    Pedestrian,
    /// a vehicle not driven by traffic (the player's car, a parked mod car)
    Vehicle,
}

/// Something traffic must not hit, given by the caller every step: NPCs, the walking player, other vehicles.
/// Another system (the population) fills this list; traffic only reads it.
#[derive(Clone, Copy, Debug)]
pub struct Obstacle {
    pub id: u32,
    pub kind: ObstacleKind,
    /// site frame, x/z
    pub pos: Vec2,
    pub vel: Vec2,
    pub half_len: f32,
    pub half_width: f32,
    /// where its front points (zero: it is as deep and wide as it says from every side)
    pub heading: Vec2,
}

impl Obstacle {
    /// Half its depth and half its width as seen by who comes along `dir`: a car across the road is as wide as it is
    /// long.
    pub fn extent(&self, dir: Vec2) -> (f32, f32) {
        if self.heading == Vec2::ZERO {
            return (self.half_len, self.half_width);
        }
        let (c, s) = (self.heading.dot(dir).abs(), self.heading.perp_dot(dir).abs());
        (c * self.half_len + s * self.half_width, s * self.half_len + c * self.half_width)
    }
}

/// A traffic car.
#[derive(Clone, Debug)]
pub struct Car {
    pub id: CarId,
    pub body: BodyKind,
    pub len: f32,
    pub width: f32,
    /// linear RGB
    pub paint: [f32; 3],
    pub personality: Personality,
    pub p: DriverParams,
    pub emergency: bool,
    /// a bus: the stop it goes to or stands at
    pub bus: Option<usize>,
    /// uses its indicators (rolled from the personality)
    pub signals: bool,
    /// will run this red light (rolled per junction from the personality's compliance)
    pub runs_red: bool,
    pub seg: Seg,
    /// distance of its centre along the segment
    pub s: f32,
    pub v: f32,
    pub a: f32,
    /// desired speed last step
    pub v0: f32,
    pub lat: f32,
    pub lat_target: f32,
    /// sideways speed, m/s: a lane change eases in and out, and turns the car a little
    pub vlat: f32,
    /// roads to take at the coming junctions, in order
    pub plan: VecDeque<RoadId>,
    /// the connector it will take from its current lane (None: wrong lane for the turn, or the trip ends here)
    pub conn: Option<ConnectorId>,
    /// granted entry into this connector
    pub committed: Option<ConnectorId>,
    /// the connector just left, and the offset that turns `s` on the new lane into distance along it
    pub prev_conn: Option<(ConnectorId, f32)>,
    pub dest: Dest,
    pub state: CarState,
    /// when it came to a stop at a stop line (stop signs)
    pub stopped_at: Option<f64>,
    /// seconds standing still
    pub wait: f32,
    /// seconds standing still for no good reason (deadlock detection)
    pub stuck: f32,
    /// when it may next look for another way round a full road
    pub detour_at: f64,
    /// pulling over for this emergency vehicle, until
    pub yield_to: Option<(CarId, f64)>,
    pub overtake: Option<Overtake>,
    pub lc_cooldown: f32,
    pub lane_wait: f32,
    pub maneuver: Option<Maneuver>,
    /// the space it is parked in, or driving to
    pub space: Option<SpaceId>,
    pub pos: Option<Vec2>,
    pub heading: Vec2,
    pub y: f32,
    pub indicator: i8,
    pub brake: bool,
    pub hazards: bool,
    pub leader: Option<CarId>,
    pub gap: f32,
    pub why: &'static str,
    pub hold_at: Option<f32>,
    pub violations: Vec<Violation>,
    pub speeding_t: f32,
    pub speeding_flagged: bool,
    /// its body is simulated by the engine (Light, Rigid or Full): the sim reads its position, does not move it
    pub external: bool,
    /// fleet vehicle id
    pub fleet: Option<u32>,
    /// "abstract", "light", "rigid" or "full"
    pub level: &'static str,
    /// abstract and far away: updated every `coarse_dt`
    pub coarse: bool,
    pub acc_dt: f32,
    pub trip_start: f64,
    pub last_detector: f64,
    /// bumped when its path ahead changes shape (the engine rebuilds the fleet path)
    pub path_rev: u32,
    pub finished: bool,
    pub remove: bool,
    /// how it last got where it is (debugging)
    pub trace: &'static str,
}

impl Car {
    pub fn on_road(&self) -> bool {
        matches!(self.state, CarState::Driving | CarState::Crashed { .. } | CarState::OnScene { .. } | CarState::AtStop { .. }) && !self.remove
    }
    pub fn dest_lane(&self) -> Option<LaneId> {
        match self.dest {
            Dest::Lane { lane, .. } | Dest::Space { lane, .. } => Some(lane),
        }
    }
    pub fn dest_s(&self) -> f32 {
        match self.dest {
            Dest::Lane { s, .. } | Dest::Space { s, .. } => s,
        }
    }
}

/// Settings of a traffic run (saved with scenes).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TrafficConfig {
    /// multiplies the network's density profiles
    pub density: f32,
    pub max_cars: usize,
    pub mix: PersonalityMix,
    pub seed: u64,
    /// where traffic lives: centre [x, z] and radius (the whole network when absent)
    pub area: Option<([f32; 2], f32)>,
    /// share of the parking spaces in the area with a car in them at the start (in a city too big to fill 2.7 times as many)
    pub parked_share: f32,
    /// share of trips that end in a parking space
    pub parking_trips: f32,
    /// beyond this distance from the camera, abstract cars update every `coarse_dt` seconds
    pub coarse_radius: f32,
    pub coarse_dt: f32,
    /// cars within this distance of the camera get a body (fleet vehicle)
    pub materialize_radius: f32,
    pub max_materialized: usize,
    /// a fixed hour for the density profiles (else the engine's time of day)
    pub hour: Option<f32>,
    /// keep the density up by spawning cars and recycling finished trips
    pub respawn: bool,
    /// a car standing still this long for no good reason counts as deadlocked, s (SUMO teleports jammed cars after 300 s)
    pub stuck_s: f32,
    /// cars without a body are drawn as simple instanced cars out to this distance from the camera (0: not drawn)
    pub far_draw_radius: f32,
    /// buses go round the town's bus stops
    pub buses: bool,
    /// in a city too big to fill (more than `BIG_NETWORK_M` of lanes) the cars are kept within this distance of the
    /// camera, at the density the streets there call for, m (0: spread over the whole network)
    pub window: f32,
    /// drive also on the streets of places from before cars
    pub any_year: bool,
}

impl Default for TrafficConfig {
    fn default() -> Self {
        TrafficConfig {
            density: 1.0,
            max_cars: 2000,
            mix: PersonalityMix::default(),
            seed: 1,
            area: None,
            parked_share: 0.3,
            parking_trips: 0.3,
            coarse_radius: 300.0,
            coarse_dt: 0.5,
            materialize_radius: 220.0,
            max_materialized: 40,
            hour: None,
            respawn: true,
            stuck_s: 300.0,
            far_draw_radius: 1500.0,
            buses: true,
            window: 1200.0,
            any_year: false,
        }
    }
}

/// Lookups built once per network.
#[derive(Default, Clone)]
pub struct NetIndex {
    pub signature: (usize, usize, usize, u64),
    /// bends inside each lane that are too tight for its limit: distance along it and the speed (m/s) a
    /// comfortable driver takes there
    pub bends: HashMap<LaneId, Vec<(f32, f32)>>,
    /// mid-block crossings on each lane, with the distance along it
    pub lane_crossings: HashMap<LaneId, Vec<(CrossingId, f32)>>,
    /// every crossing: id, kerb ends, half width
    pub crossings: Vec<(CrossingId, Vec2, Vec2, f32)>,
    /// lanes traffic may use in the area, with their target car count per unit of density
    pub lanes: Vec<(LaneId, f32)>,
    pub lane_weight_total: f32,
    pub spaces: Vec<SpaceId>,
    /// the crossings by 32 m cell of their middle
    crossing_cells: HashMap<(i32, i32), Vec<usize>>,
    /// a big network: every lane and parking space with its place; `lanes` and `spaces` are those in the window
    all: Vec<(LaneId, f32, Vec2)>,
    all_spaces: Vec<(SpaceId, Vec2)>,
    /// parking spaces by the lane they are entered from, with the distance along it
    pub spaces_on: HashMap<LaneId, Vec<(SpaceId, f32)>>,
    /// the middle of the window
    pub window: Option<Vec2>,
    /// the lanes nearest the camera: they have all the cars they ask for when there are not enough for the whole window
    near: HashSet<LaneId>,
}
/// How far `NetIndex::near` reaches, m.
const NEAR_M: f32 = 450.0;

/// Lanes longer than this together, m, are a big network: traffic follows the camera there.
pub const BIG_NETWORK_M: f32 = 120_000.0;
const CROSSING_CELL: f32 = 32.0;
fn crossing_cell(p: Vec2) -> (i32, i32) {
    ((p.x / CROSSING_CELL).floor() as i32, (p.y / CROSSING_CELL).floor() as i32)
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Stats {
    pub cars: usize,
    pub driving: usize,
    pub parked: usize,
    pub crashed: usize,
    pub abstract_cars: usize,
    pub coarse: usize,
    pub materialized: usize,
    pub target: f32,
    pub mean_speed_ms: f32,
    pub trips_done: u64,
    pub junction_entries: u64,
    pub lane_changes: u64,
    pub overtakes: u64,
    pub pulled_over: usize,
    pub spawned: u64,
    pub despawned: u64,
    pub parked_ok: u64,
    pub violations: u64,
    pub red_runs: u64,
    /// cars that entered a stop-controlled junction without stopping first (should stay 0)
    pub stop_sign_runs: u64,
    /// cars standing still for no good reason longer than `stuck_s`
    pub deadlocked: usize,
    pub max_stuck_s: f32,
    pub recovered: u64,
    /// materialized cars whose body could not follow its lane (stalled, tipped, off the road) and was put back
    pub bodies_recovered: u64,
    /// cars drawn as instanced far cars last frame
    pub far_drawn: usize,
    /// times the hard no-overlap / stop-line clamps had to cut a move short
    pub hard_clamps: u64,
    pub ms_step: f32,
    pub ms_fine: f32,
    pub ms_coarse: f32,
    pub us_per_fine_car: f32,
    pub us_per_coarse_car: f32,
}

/// The traffic of one body.
pub struct TrafficSim {
    pub cfg: TrafficConfig,
    pub cars: Vec<Car>,
    pub t: f64,
    pub index: NetIndex,
    /// how much room the ways through each junction leave each other
    pub rooms: room::Rooms,
    /// the network's revision `index` was made from, and whether every year counts
    index_of_net: (u64, bool),
    /// most time a step may take to fill new streets, ms (the engine's; none in a simulation of its own)
    pub fill_ms: f32,
    /// the bus stops, in the order the buses take them
    pub stops: Vec<bus::Stop>,
    pub occ: HashMap<Seg, Vec<Occ>>,
    pub obstacles: Vec<Obstacle>,
    pub busy_crossings: HashSet<CrossingId>,
    /// the camera, for coarse updates and bodies (None: everything fine, nothing materialized)
    pub focus: Option<Vec2>,
    pub hour: f32,
    /// the hour `spawn::maintain` last kept the density for
    kept_hour: Option<f32>,
    pub stats: Stats,
    pub violations: VecDeque<Violation>,
    /// (kind, data) for the engine to emit
    pub events: Vec<(&'static str, Value)>,
    pub next_id: CarId,
    ids: rustc_hash::FxHashMap<CarId, usize>,
    /// the cars `ids` was made for, in their order
    listed: Vec<CarId>,
    /// people on and beside the roads: where they are from west to east, and their place in `obstacles`
    walkers: Vec<(f32, usize)>,
    rng: u64,
    tick: u64,
    last_maintain: f64,
    /// lanes and parking spaces the window has just reached, to be filled (nearest last)
    to_fill: Vec<LaneId>,
    to_park: Vec<SpaceId>,
    /// the share of the cars asked for that `max_cars` leaves (further off than `NetIndex::near`)
    share: f32,
    /// cars a step may not exceed (deadlock recovery in the engine: remove cars stuck twice as long)
    pub recover: bool,
}

/// Where along a lane (every 5 m) its curve asks for less than 1.3 times its limit. 2.4 m/s^2 of sideways
/// acceleration is what people drive bends at when nobody hurries them.
fn bends(points: &[Vec3], len: f32, limit: f32) -> Vec<(f32, f32)> {
    let mut out = vec![];
    let mut s = 5.0;
    while s < len - 3.0 {
        // over 8 m each way: the points of a lane are not smooth enough to look closer
        let r = 8.0f32.min(s).min(len - s);
        let [a, b, c] = [s - r, s, s + r].map(|x| geom::xz(geom::at(points, x).0));
        let area2 = (b - a).perp_dot(c - a).abs();
        if r > 2.5 && area2 > 1e-3 {
            let v = (2.4 * a.distance(b) * b.distance(c) * c.distance(a) / (2.0 * area2)).sqrt().max(3.0);
            if v < limit * 1.3 {
                out.push((s, v));
            }
        }
        s += 5.0;
    }
    out
}

impl TrafficSim {
    pub fn new(cfg: TrafficConfig) -> TrafficSim {
        let rng = cfg.seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
        TrafficSim {
            cfg,
            cars: vec![],
            t: 0.0,
            index: NetIndex::default(),
            rooms: Default::default(),
            index_of_net: (0, false),
            fill_ms: f32::MAX,
            stops: vec![],
            occ: HashMap::new(),
            obstacles: vec![],
            busy_crossings: HashSet::new(),
            focus: None,
            hour: 9.0,
            kept_hour: None,
            stats: Stats::default(),
            violations: VecDeque::new(),
            events: vec![],
            next_id: 1,
            ids: Default::default(),
            listed: vec![],
            walkers: vec![],
            rng,
            tick: 0,
            last_maintain: f64::NEG_INFINITY,
            to_fill: vec![],
            to_park: vec![],
            share: 1.0,
            recover: false,
        }
    }

    pub fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        ((self.rng >> 40) as f32) / ((1u64 << 24) as f32)
    }

    pub fn index_of(&self, id: CarId) -> Option<usize> {
        self.ids.get(&id).copied().filter(|i| self.cars.get(*i).is_some_and(|c| c.id == id)).or_else(|| self.cars.iter().position(|c| c.id == id))
    }
    pub fn car(&self, id: CarId) -> Option<&Car> {
        self.index_of(id).map(|i| &self.cars[i])
    }
    fn reindex_ids(&mut self) {
        if self.listed.len() == self.cars.len() && self.listed.iter().zip(&self.cars).all(|(id, c)| *id == c.id) {
            return;
        }
        self.listed.clear();
        self.listed.extend(self.cars.iter().map(|c| c.id));
        self.ids.clear();
        for (i, c) in self.cars.iter().enumerate() {
            self.ids.insert(c.id, i);
        }
    }

    /// The share of today's traffic a street has in its year (0: no cars there).
    pub fn motoring(&self, net: &RoadNetwork, l: LaneId) -> f32 {
        if self.cfg.any_year { 1.0 } else { net.road(RoadId(l.road)).map_or(1.0, |r| r.motoring()) }
    }

    /// Build the per-network lookups (again, when the network changed).
    pub fn ensure_index(&mut self, net: &RoadNetwork) {
        // (counting a city's lanes takes as long as driving on them)
        if net.revision != 0 && self.index_of_net == (net.revision, self.cfg.any_year) {
            return;
        }
        self.index_of_net = (net.revision, self.cfg.any_year);
        self.rooms.forget();
        let motor = net.roads_iter().filter(|r| self.cfg.any_year || r.motoring() > 0.0).count();
        let sig = (net.lanes_iter().count() + (motor << 32), net.connectors_iter().count(), net.spaces_iter().count(), net.lanes_iter().map(|l| l.length as f64).sum::<f64>().to_bits());
        if sig == self.index.signature {
            return;
        }
        let mut ix = NetIndex { signature: sig, ..Default::default() };
        let inside = |p: Vec2| self.cfg.area.is_none_or(|(c, r)| Vec2::from(c).distance(p) <= r);
        for x in net.crossings_iter() {
            let (a, b) = (geom::xz(x.points[0]), geom::xz(x.points[1]));
            ix.crossing_cells.entry(crossing_cell((a + b) * 0.5)).or_default().push(ix.crossings.len());
            ix.crossings.push((x.id, a, b, x.width * 0.5));
            for (l, s) in &x.lanes {
                ix.lane_crossings.entry(*l).or_default().push((x.id, *s));
            }
        }
        for l in net.lanes_iter() {
            if l.length < 1.0 || l.successors.is_empty() && l.predecessors.is_empty() || self.motoring(net, l.id) == 0.0 {
                continue;
            }
            let mid = geom::xz(geom::at(&l.points, l.length * 0.5).0);
            if !inside(mid) {
                continue;
            }
            ix.lanes.push((l.id, l.length));
            ix.all.push((l.id, l.length, mid));
            let b = bends(&l.points, l.length, l.speed_limit);
            if !b.is_empty() {
                ix.bends.insert(l.id, b);
            }
        }
        ix.lane_weight_total = ix.lanes.iter().map(|x| x.1).sum();
        for s in net.spaces_iter() {
            if s.lane.is_some_and(|l| self.motoring(net, l) > 0.0) && inside(geom::xz(s.pos)) {
                ix.spaces.push(s.id);
                ix.all_spaces.push((s.id, geom::xz(s.pos)));
                ix.spaces_on.entry(s.lane.unwrap()).or_default().push((s.id, s.lane_s));
            }
        }
        self.index = ix;
        self.move_window();
        // (what is new is filled by who asked for the index, or by the density being kept up)
        self.to_fill.clear();
        self.to_park.clear();
    }

    /// Is this network too big to fill, so that the traffic goes with the camera?
    pub fn windowed(&self) -> bool {
        self.index.window.is_some()
    }

    /// In a big network: move the window of traffic with the camera. Lanes it reaches wait to be filled, cars it has
    /// left behind go.
    fn move_window(&mut self) {
        let r = self.cfg.window;
        let Some(f) = self.focus.filter(|_| r > 0.0) else { return };
        if self.index.window.is_some_and(|w| w.distance(f) < r * 0.12) || self.index.window.is_none() && self.index.lane_weight_total <= BIG_NETWORK_M {
            return;
        }
        let before = self.index.window.replace(f);
        let ix = &mut self.index;
        let new = |p: &Vec2| before.is_none_or(|b| b.distance(*p) > r);
        let mut lanes: Vec<(f32, LaneId, f32, bool)> = ix.all.iter().filter(|(_, _, p)| p.distance(f) <= r).map(|(l, len, p)| (p.distance(f), *l, *len, new(p))).collect();
        lanes.sort_by(|a, b| b.0.total_cmp(&a.0));
        ix.lanes = lanes.iter().map(|(_, l, len, _)| (*l, *len)).collect();
        ix.lane_weight_total = ix.lanes.iter().map(|x| x.1).sum();
        ix.near = lanes.iter().filter(|x| x.0 < NEAR_M).map(|x| x.1).collect();
        // (nearest first: there are more spaces than cars to park, and it is the kerbs in view that should be full)
        let mut spaces: Vec<(f32, SpaceId, bool)> = ix.all_spaces.iter().filter(|(_, p)| p.distance(f) <= r).map(|(s, p)| (p.distance(f), *s, new(p))).collect();
        spaces.sort_by(|a, b| a.0.total_cmp(&b.0));
        ix.spaces = spaces.iter().map(|x| x.1).collect();
        // what was waiting and is still inside, then the new
        let inside: HashSet<LaneId> = ix.lanes.iter().map(|x| x.0).collect();
        self.to_fill.retain(|l| inside.contains(l));
        self.to_fill.extend(lanes.iter().filter(|x| x.3).map(|x| x.1));
        let inside: HashSet<SpaceId> = ix.spaces.iter().copied().collect();
        self.to_park.retain(|s| inside.contains(s));
        self.to_park.extend(spaces.iter().rev().filter(|x| x.2).map(|x| x.1));
        for c in self.cars.iter_mut().filter(|c| c.fleet.is_none() && c.bus.is_none() && !c.emergency) {
            c.remove |= c.pos.is_some_and(|p| p.distance(f) > r + 150.0);
        }
    }

    /// Occupancy lists: every car on road in its segment, ghosts in the lane it is leaving or overtaking in.
    pub fn build_occ(&mut self, net: &RoadNetwork) {
        for v in self.occ.values_mut() {
            v.clear();
        }
        for (i, c) in self.cars.iter().enumerate() {
            if !c.on_road() {
                // (on its way in or out of a space it is in the others' way as far as it reaches into the lane)
                if let Some((l, s, lat)) = bays::in_lane(net, c) {
                    self.occ.entry(Seg::Lane(l)).or_default().push(Occ { s, idx: i, lat, reverse: false });
                }
                continue;
            }
            self.occ.entry(c.seg).or_default().push(Occ { s: c.s, idx: i, lat: c.lat, reverse: false });
            if let Seg::Lane(l) = c.seg {
                if c.lat.abs() > 0.6 {
                    let Some(lane) = net.lane(l) else { continue };
                    let road = net.road(RoadId(l.road));
                    // neighbours it overlaps (lane changes, pulled over cars do not)
                    for nb in [lane.left, lane.right].into_iter().flatten() {
                        let Some(nl) = net.lane(nb) else { continue };
                        let shift = (nl.offset - lane.offset) * if lane.dir == Dir::Forward { 1.0 } else { -1.0 };
                        let lat_n = c.lat - shift;
                        if lat_n.abs() < (nl.width + c.width) * 0.5 - 0.3 {
                            let s2 = c.s * nl.length / lane.length.max(0.1);
                            self.occ.entry(Seg::Lane(nb)).or_default().push(Occ { s: s2, idx: i, lat: lat_n, reverse: false });
                        }
                    }
                    if let (Some(opp), Some(_)) = (lane.opposing, road) {
                        let Some(ol) = net.lane(opp) else { continue };
                        let shift = (ol.offset - lane.offset) * if lane.dir == Dir::Forward { 1.0 } else { -1.0 };
                        let rel = c.lat - shift;
                        if rel.abs() < (ol.width + c.width) * 0.5 - 0.3 {
                            let s2 = ol.length - c.s * ol.length / lane.length.max(0.1);
                            self.occ.entry(Seg::Lane(opp)).or_default().push(Occ { s: s2, idx: i, lat: -rel, reverse: true });
                        }
                    }
                }
            }
        }
        self.occ.retain(|_, v| !v.is_empty());
        for v in self.occ.values_mut() {
            v.sort_by(|a, b| a.s.total_cmp(&b.s));
        }
    }

    /// Where a car is: position, height, heading. `ahead` metres further along its lane than it has been worked
    /// out to be (see [`TrafficSim::drawn_pose`]).
    fn pose_at(&self, net: &RoadNetwork, c: &Car, ahead: f32) -> Option<(Vec3, Vec2)> {
        match (&c.maneuver, c.state) {
            (Some(m), _) => Some(m.at(m.s)),
            (None, CarState::Parked { .. }) => c.space.and_then(|s| net.space(s)).map(|s| (s.pos, s.heading)),
            _ => {
                let (pts, len) = match c.seg {
                    Seg::Lane(l) => net.lane(l).map(|x| (&x.points, x.length)),
                    Seg::Conn(k) => net.connector(k).map(|x| (&x.points, x.length)),
                }?;
                let (q, d) = geom::at(pts, (c.s + ahead).min(len.max(c.s)));
                let r = geom::right(d);
                let side = r * (c.lat + if ahead > 0.0 && c.v > 0.1 { c.vlat * ahead / c.v } else { 0.0 });
                // its nose points where it goes
                let d = if c.vlat != 0.0 { (d + r * (c.vlat / c.v.max(2.0))).normalize_or(d) } else { d };
                Some((q + Vec3::new(side.x, 0.0, side.y), d))
            }
        }
    }

    /// Where to draw a car that is worked out only every `coarse_dt`: rolled on from there at its speed, so it
    /// glides instead of hopping half a second at a time.
    pub fn drawn_pose(&self, net: &RoadNetwork, c: &Car) -> Option<(Vec3, Vec2)> {
        // (the position is taken at the start of a step and moved after it: at most one step old otherwise)
        let ahead = if c.coarse && c.acc_dt < 2.0 { (c.v * c.acc_dt).max(0.0) } else { 0.0 };
        self.pose_at(net, c, ahead)
    }

    fn update_pos(&mut self, net: &RoadNetwork, i: usize) {
        if let Some((p, d)) = self.pose_at(net, &self.cars[i], 0.0) {
            let c = &mut self.cars[i];
            c.pos = Some(geom::xz(p));
            c.y = p.y;
            c.heading = d;
        }
    }

    /// The people within `r` of `p` to its west and east.
    fn people_near(&self, p: Vec2, r: f32) -> impl Iterator<Item = &Obstacle> {
        let from = self.walkers.partition_point(|w| w.0 < p.x - r);
        self.walkers[from..].iter().take_while(move |w| w.0 <= p.x + r).map(|w| &self.obstacles[w.1])
    }

    /// Which crossings have people on them now.
    fn find_busy_crossings(&mut self) {
        self.busy_crossings.clear();
        for ob in self.obstacles.iter().filter(|o| o.kind == ObstacleKind::Pedestrian) {
            let (cx, cy) = crossing_cell(ob.pos);
            let near = (-1..=1).flat_map(|i| (-1..=1).map(move |j| (cx + i, cy + j))).filter_map(|k| self.index.crossing_cells.get(&k)).flatten();
            for (id, a, b, half) in near.map(|i| &self.index.crossings[*i]) {
                let len = a.distance(*b);
                if len < 0.1 || ob.pos.distance((*a + *b) * 0.5) > len * 0.5 + half + 3.0 {
                    continue;
                }
                // on it, or stepping onto it from the kerb: not who waits at its end or walks past on the pavement
                let on = |p: Vec2, inside: f32| {
                    let along = (*b - *a) / len;
                    let (s, side) = ((p - *a).dot(along), (p - *a).perp_dot(along).abs());
                    side < half + 0.3 && s > inside && s < len - inside
                };
                let across = ob.vel.dot((*b - *a) / len).abs();
                let steps = across > 0.4 && across > 0.7 * ob.vel.length() && on(ob.pos + ob.vel * 1.2, 0.3);
                if on(ob.pos, 0.3) || steps {
                    self.busy_crossings.insert(*id);
                }
            }
        }
    }

    /// Mark the cars ahead of each emergency vehicle, which pull over.
    fn mark_emergency(&mut self, net: &RoadNetwork) {
        let t = self.t;
        let ems: Vec<usize> = self.cars.iter().enumerate().filter(|(_, c)| c.emergency && c.on_road() && matches!(c.state, CarState::Driving)).map(|(i, _)| i).collect();
        let mut marks: Vec<(usize, CarId)> = vec![];
        for e in ems {
            let path = driver::path_ahead(self, net, e, 110.0);
            let eid = self.cars[e].id;
            for (k, ps) in path.iter().enumerate() {
                let mut segs = vec![(ps.seg, 1.0f32)];
                if let Seg::Lane(l) = ps.seg {
                    if let (Some(lane), Some(road)) = (net.lane(l), net.road(RoadId(l.road))) {
                        for o in road.lanes.iter().filter(|o| o.dir == lane.dir && o.id != l) {
                            segs.push((Seg::Lane(o.id), o.length / lane.length.max(0.1)));
                        }
                    }
                }
                for (sg, f) in segs {
                    if let Some(list) = self.occ.get(&sg) {
                        for o in list {
                            let s = o.s / f;
                            if o.idx != e && !o.reverse && (k > 0 || s > ps.from_s) && s <= ps.to_s && matches!(sg, Seg::Lane(_)) {
                                marks.push((o.idx, eid));
                            }
                        }
                    }
                }
            }
        }
        for c in self.cars.iter_mut() {
            if c.yield_to.is_some_and(|(_, until)| until < t) {
                c.yield_to = None;
            }
        }
        for (i, eid) in marks {
            if !self.cars[i].emergency {
                if self.cars[i].yield_to.is_none() {
                    self.cars[i].path_rev += 1;
                }
                self.cars[i].yield_to = Some((eid, t + 2.5));
            }
        }
    }

    /// One step of `dt` seconds.
    pub fn step(&mut self, net: &mut RoadNetwork, dt: f32) {
        let t_start = std::time::Instant::now();
        self.t += dt as f64;
        self.tick += 1;
        let t = self.t;
        self.ensure_index(net);
        self.move_window();
        // cars on lanes or connectors that no longer exist (the network was edited)
        for c in self.cars.iter_mut() {
            let ok = match c.seg {
                Seg::Lane(l) => net.lane(l).is_some(),
                Seg::Conn(k) => net.connector(k).is_some(),
            };
            if !ok {
                c.remove = true;
            }
        }
        self.sweep(net);
        self.reindex_ids();
        // which cars update this step
        let focus = self.focus;
        let coarse_r = self.cfg.coarse_radius;
        let coarse_dt = self.cfg.coarse_dt.max(dt);
        let mut due = vec![false; self.cars.len()];
        for (i, c) in self.cars.iter_mut().enumerate() {
            c.coarse = !c.external && focus.is_some_and(|f| c.pos.is_none_or(|p| p.distance(f) > coarse_r)) && !c.emergency;
            // (a parked car owes no time: it used to pull out after two minutes with all of it as one step, at 700 km/h)
            c.acc_dt = if c.on_road() { (c.acc_dt + dt).min(coarse_dt + dt) } else { 0.0 };
            due[i] = !c.coarse || !c.on_road() || c.acc_dt >= coarse_dt;
        }
        for i in 0..self.cars.len() {
            if due[i] {
                self.update_pos(net, i);
            }
        }
        self.walkers.clear();
        self.walkers.extend(self.obstacles.iter().enumerate().filter(|(_, o)| o.kind == ObstacleKind::Pedestrian).map(|(i, o)| (o.pos.x, i)));
        self.walkers.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        self.find_busy_crossings();
        self.build_occ(net);
        self.mark_emergency(net);
        let mut book = junction::Book::build(self, net);
        let t_fine = std::time::Instant::now();
        let mut ns = [0usize; 2];
        let mut dur = [0f32; 2];
        let mut decisions: Vec<Option<driver::Decision>> = vec![None; self.cars.len()];
        for i in 0..self.cars.len() {
            if !due[i] || !self.cars[i].on_road() {
                continue;
            }
            let t0 = std::time::Instant::now();
            decisions[i] = Some(driver::decide(self, net, &mut book, i, t));
            let k = self.cars[i].coarse as usize;
            ns[k] += 1;
            dur[k] += t0.elapsed().as_secs_f32() * 1000.0;
        }
        // lane changes and overtaking, about once a second per car
        let mut actions = vec![];
        for i in 0..self.cars.len() {
            if due[i] && self.cars[i].on_road() && (self.cars[i].coarse || (self.cars[i].id as u64 + self.tick) % 5 == 0) {
                if let Some(a) = lanechange::consider(self, net, i) {
                    actions.push((i, a));
                }
            }
        }
        let _ = t_fine;
        // apply
        let mut detectors = vec![];
        for i in 0..self.cars.len() {
            let Some(d) = decisions[i].take() else { continue };
            let step_dt = if self.cars[i].coarse { self.cars[i].acc_dt.min(coarse_dt + dt) } else { dt };
            self.cars[i].acc_dt = 0.0;
            if d.detector.is_some() && t - self.cars[i].last_detector > 1.0 {
                detectors.push(d.detector.unwrap());
                self.cars[i].last_detector = t;
            }
            self.apply(net, i, d, step_dt, t);
        }
        for (i, a) in actions {
            self.act(net, i, a);
        }
        // cars in a lane that does not make their next turn, unable to change lane: plan again
        for i in 0..self.cars.len() {
            let c = &self.cars[i];
            if !matches!(c.state, CarState::Driving) || c.conn.is_some() {
                continue;
            }
            if c.plan.is_empty() {
                // at the end of its last road, its goal on a lane it cannot get to any more: near enough
                let over = matches!(c.seg, Seg::Lane(l) if net.lane(l).is_some_and(|l| l.length - c.s - c.len * 0.5 < 6.0));
                if over && c.v < 0.1 && c.wait > 12.0 {
                    self.cars[i].finished = true;
                    self.stats.trips_done += 1;
                }
                continue;
            }
            let Seg::Lane(l) = c.seg else { continue };
            let Some(lane) = net.lane(l) else { continue };
            let unreachable = driver::lanes_for(net, l, c.plan[0]).is_empty();
            if lane.length - c.s - c.len * 0.5 < 15.0 && c.v < 0.5 {
                self.cars[i].lane_wait += dt;
            }
            if unreachable || self.cars[i].lane_wait > 8.0 {
                self.reroute(net, i);
            }
        }
        for k in detectors {
            net.detector_call(k, t);
        }
        // overtakes in progress
        for i in 0..self.cars.len() {
            self.overtake_update(net, i);
        }
        // parking, parked cars, maneuvers
        for i in 0..self.cars.len() {
            self.offroad_update(net, i, dt);
        }
        // trips, density
        spawn::after_step(self, net);
        spawn::fill_new(self, net);
        if t - self.last_maintain >= 1.0 {
            self.last_maintain = t;
            spawn::maintain(self, net);
            bus::maintain(self, net);
        }
        self.sweep(net);
        self.reindex_ids();
        self.update_stats(dt);
        self.stats.ms_step = t_start.elapsed().as_secs_f32() * 1000.0;
        self.stats.ms_fine = dur[0];
        self.stats.ms_coarse = dur[1];
        if ns[0] > 0 {
            self.stats.us_per_fine_car = dur[0] * 1000.0 / ns[0] as f32;
        }
        if ns[1] > 0 {
            self.stats.us_per_coarse_car = dur[1] * 1000.0 / ns[1] as f32;
        }
    }

    /// Remove cars marked for removal (giving back their parking spaces).
    fn sweep(&mut self, net: &mut RoadNetwork) {
        if !self.cars.iter().any(|c| c.remove) {
            return;
        }
        let mut gone = 0;
        for c in self.cars.iter().filter(|c| c.remove) {
            if let Some(sp) = c.space {
                if net.occupancy.get(&sp) == Some(&(c.id as u64 | TRAFFIC_TAG)) {
                    net.vacate(sp);
                }
            }
            gone += 1;
        }
        self.stats.despawned += gone;
        self.cars.retain(|c| !c.remove);
        self.reindex_ids();
        self.build_occ(net);
    }

    /// Car `i` cannot make its next turn from where it is: take any way on and plan again from there.
    fn reroute(&mut self, net: &RoadNetwork, i: usize) {
        let Seg::Lane(l) = self.cars[i].seg else { return };
        let Some(lane) = net.lane(l) else { return };
        let t = self.t;
        let open: Vec<ConnectorId> = lane.successors.iter().copied().filter(|k| net.connector_open(*k, t, self.cars[i].emergency) && (self.cars[i].emergency || net.connector(*k).is_some_and(|c| self.motoring(net, c.to) > 0.0))).collect();
        if open.is_empty() {
            self.cars[i].lane_wait = 0.0;
            return;
        }
        let k = open[(self.rand() * open.len() as f32) as usize % open.len()];
        let Some(con) = net.connector(k) else { return };
        let (dl, ds) = (self.cars[i].dest_lane(), self.cars[i].dest_s());
        let opt = RouteOptions { emergency: self.cars[i].emergency, depart: t, motor: !self.cfg.any_year, ..Default::default() };
        let mut plan = VecDeque::from([RoadId(con.to.road)]);
        let routed = dl.and_then(|dl| net.route((con.to, con.to_s), (dl, ds), &opt).ok());
        let c = &mut self.cars[i];
        match routed {
            Some(r) => plan.extend(spawn::plan_of(net, &r)),
            None => {
                let tl = net.lane(con.to).map(|x| x.length).unwrap_or(10.0);
                c.dest = Dest::Lane { lane: con.to, s: (con.to_s + 20.0).min(tl - 1.0).max(con.to_s) };
            }
        }
        c.plan = plan;
        c.conn = Some(k);
        c.lane_wait = 0.0;
        c.path_rev += 1;
    }

    fn apply(&mut self, net: &RoadNetwork, i: usize, d: driver::Decision, dt: f32, t: f64) {
        let c = &mut self.cars[i];
        if let Some(k) = d.commit {
            c.committed = Some(k);
        }
        if d.uncommit {
            c.committed = None;
        }
        if d.stopped_at_line && c.stopped_at.is_none() {
            c.stopped_at = Some(t);
        }
        if let Some(lt) = d.lat_target {
            if (lt - c.lat_target).abs() > 0.05 {
                c.path_rev += 1;
            }
            c.lat_target = lt;
        }
        c.indicator = if c.lat_target != 0.0 && c.yield_to.is_some() && c.signals {
            if net.config.left_hand { -1 } else { 1 }
        } else if c.overtake.is_some() || (c.lat - c.lat_target).abs() > 0.3 {
            let dir = if c.lat_target < c.lat { -1 } else { 1 };
            if c.signals { dir } else { 0 }
        } else {
            d.indicator
        };
        c.a = d.a;
        c.v0 = d.v0;
        c.leader = d.leader;
        c.gap = d.gap;
        c.why = d.why;
        c.hold_at = if c.committed.is_some() { None } else { d.hold_at };
        c.brake = d.a < -0.5 || c.v < 0.1;
        c.hazards = matches!(c.state, CarState::Crashed { .. } | CarState::OnScene { .. }) || (c.emergency);
        if c.lc_cooldown > 0.0 {
            c.lc_cooldown -= dt;
        }
        // lateral motion, never sideways into a car alongside: it eases in and out, and a car hardly gets
        // sideways without rolling forward (a lane change takes 3 to 5 s, a crawl to the kerb much longer)
        let rate = (0.3 + c.v * 0.22).min(if c.yield_to.is_some() || c.overtake.is_some() { 1.5 } else { 1.2 });
        const LAT_ACC: f32 = 1.4;
        let off = c.lat_target - c.lat;
        let want = off.signum() * rate.min((2.0 * LAT_ACC * 0.7 * off.abs()).sqrt());
        c.vlat += (want - c.vlat).clamp(-LAT_ACC * dt, LAT_ACC * dt);
        let dl = if (c.vlat * dt).abs() >= off.abs() && c.vlat * off >= 0.0 { off } else { c.vlat * dt };
        if dl == off {
            c.vlat = 0.0;
        }
        let new_lat = c.lat + dl;
        let (seg, s_me, len, w, old_lat) = (c.seg, c.s, c.len, c.width, c.lat);
        let blocked = dl != 0.0
            && self.occ.get(&seg).is_some_and(|list| {
                list.iter().any(|o| {
                    if o.idx == i {
                        return false;
                    }
                    let oc = &self.cars[o.idx];
                    let reach = (w + oc.width) * 0.5 + 0.1;
                    (o.s - s_me).abs() < (len + oc.len) * 0.5 + 0.5 && (new_lat - o.lat).abs() < reach && (new_lat - o.lat).abs() < (old_lat - o.lat).abs()
                })
            });
        let c = &mut self.cars[i];
        if blocked {
            c.vlat = 0.0;
        } else {
            c.lat = new_lat;
        }
        // waiting
        let excused = matches!(c.why, "red light" | "stopping for the yellow light" | "crashed" | "pulling over for an emergency vehicle" | "stopping for people on the crossing" | "stopping for a pedestrian" | "stopping to park" | "red light at a pedestrian crossing")
            || !matches!(c.state, CarState::Driving);
        if c.v < 0.1 {
            c.wait += dt;
            if !excused {
                c.stuck += dt;
            } else {
                c.stuck = 0.0;
            }
        } else {
            c.wait = 0.0;
            c.stuck = 0.0;
        }
        // speeding (traffic cars too: aggressive drivers speed)
        let limit = driver::seg_limit(net, c.seg);
        if !c.emergency && c.v > limit * 1.1 + 1.0 && matches!(c.seg, Seg::Lane(_)) {
            c.speeding_t += dt;
            if c.speeding_t > 3.0 && !c.speeding_flagged {
                c.speeding_flagged = true;
                let (id, v, pos, road) = (c.id, c.v, c.pos.unwrap_or_default(), if let Seg::Lane(l) = c.seg { Some(l.road) } else { None });
                self.violation(Violation { t, car: Some(id), kind: ViolationKind::Speeding, road, junction: None, speed_ms: v, limit_ms: limit, position: pos.into(), detail: format!("{:.0} km/h in a {:.0} km/h zone", v * 3.6, limit * 3.6) });
            }
        } else {
            c.speeding_t = 0.0;
        }
        if d.ran_red {
            // recorded when it crosses the line
        }
        let c = &mut self.cars[i];
        if c.external {
            return;
        }
        // move
        let (mut ds, v1) = idm::integrate(c.v, c.a, dt);
        let mut clamped = false;
        if d.hard_gap.is_finite() {
            let max = (d.hard_gap - 0.3).max(0.0);
            if ds > max + 0.05 {
                clamped = true;
            }
            ds = ds.min(max);
        }
        if let (Some(exit), true) = (c.hold_at, c.committed.is_none()) {
            let max = (exit - c.len * 0.5 - 0.1 - c.s).max(0.0);
            if ds > max + 0.05 {
                clamped = true;
            }
            ds = ds.min(max);
        }
        c.v = if clamped { v1.min(ds / dt.max(1e-3)) } else { v1 };
        c.s += ds;
        if clamped {
            self.stats.hard_clamps += 1;
        }
        self.advance(net, i, t);
    }

    /// Carry a car over segment ends (into the connector it was granted, onto the next lane), and notice when it
    /// has arrived.
    pub fn advance(&mut self, net: &RoadNetwork, i: usize, t: f64) {
        for _ in 0..6 {
            let c = &self.cars[i];
            match c.seg {
                Seg::Lane(l) => {
                    let Some(lane) = net.lane(l) else { return };
                    if let Some((k, base)) = c.prev_conn {
                        let len = net.connector(k).map(|x| x.length).unwrap_or(0.0);
                        if base + c.s - c.len * 0.5 > len + junction::CLEAR {
                            self.cars[i].prev_conn = None;
                        }
                    }
                    let c = &self.cars[i];
                    // (who parks or serves a stop comes to a stand there; others are gone when they pass)
                    if bus::passes_by(net, c) {
                        self.cars[i].finished = true;
                        return;
                    }
                    let halts = c.bus.is_some() || matches!(c.dest, Dest::Space { .. });
                    if c.plan.is_empty() && dest_here(net, c, l) && bus::wrong_lane(net, c).is_none() && c.s >= c.dest_s() - if c.bus.is_some() { 1.0 } else if halts { 2.5 } else { 0.0 } {
                        // (into a space only from the lane beside it, not half way through a lane change)
                        let beside = !matches!(c.dest, Dest::Space { .. }) || c.lat.abs() < 0.5;
                        let slow = if matches!(c.dest, Dest::Space { space, .. } if bays::rolls_in(net, space, c.dest_s())) { bays::SPEED + 0.8 } else { 1.0 };
                        if !halts || c.v < slow && beside || c.bus.is_some() && c.s > c.dest_s() + 3.0 {
                            self.arrive(net, i);
                        }
                        return;
                    }
                    match c.conn.and_then(|k| net.connector(k)) {
                        Some(con) if c.committed == Some(con.id) && c.s >= con.from_s => {
                            if net.signal_state(con.id, t) == SignalState::Red && !c.emergency {
                                let (id, v, pos) = (c.id, c.v, c.pos.unwrap_or_default());
                                let ext = c.external;
                                self.stats.red_runs += 1;
                                self.violation(Violation { t, car: Some(id), kind: ViolationKind::RedLight, road: Some(l.road), junction: Some(con.id.junction), speed_ms: v, limit_ms: lane.speed_limit, position: pos.into(), detail: format!("entered junction {} on red{}", con.id.junction, if ext { "" } else { "" }) });
                            }
                            if matches!(con.control, Control::Stop | Control::AllWayStop) && net.signal_state(con.id, t) == SignalState::Off && self.cars[i].stopped_at.is_none() && !self.cars[i].emergency {
                                self.stats.stop_sign_runs += 1;
                            }
                            let c = &mut self.cars[i];
                            c.s -= con.from_s;
                            c.seg = Seg::Conn(con.id);
                            c.prev_conn = None;
                            c.conn = None;
                            c.stopped_at = None;
                            c.lat_target = 0.0;
                            c.overtake = None;
                            c.speeding_flagged = false;
                            c.path_rev += 1;
                            self.stats.junction_entries += 1;
                        }
                        _ => {
                            if c.s > lane.length {
                                if c.conn.is_none() && (lane.successors.is_empty() || c.plan.is_empty()) {
                                    // nowhere further to go: the trip ends here
                                    self.arrive(net, i);
                                } else {
                                    self.cars[i].s = lane.length;
                                }
                            }
                            return;
                        }
                    }
                }
                Seg::Conn(k) => {
                    let Some(con) = net.connector(k) else { return };
                    if c.s < con.length {
                        return;
                    }
                    let over = c.s - con.length;
                    let r = self.rand();
                    let c = &mut self.cars[i];
                    c.seg = Seg::Lane(con.to);
                    c.s = con.to_s + over;
                    c.prev_conn = Some((k, con.length - con.to_s));
                    c.committed = None;
                    c.trace = "came off a connector";
                    if c.plan.front().is_some_and(|r| r.0 == con.to.road) {
                        c.plan.pop_front();
                    }
                    c.conn = c.plan.front().and_then(|r| driver::resolve(net, con.to, *r));
                    c.runs_red = r > c.p.red_compliance;
                    c.lane_wait = 0.0;
                    c.path_rev += 1;
                }
            }
        }
    }

    /// The car reached the end of its trip.
    fn arrive(&mut self, net: &RoadNetwork, i: usize) {
        let t = self.t;
        let past = bus::wrong_lane(net, &self.cars[i]).is_some();
        let c = &mut self.cars[i];
        if past {
            c.finished = true;
            return;
        }
        if c.emergency {
            c.state = CarState::OnScene { until: t + 60.0 };
            c.v = 0.0;
            c.plan.clear();
            return;
        }
        if c.bus.is_some() {
            // (standing there already: it does not arrive again)
            if matches!(c.state, CarState::Driving) {
                bus::arrive(c, t);
            }
            return;
        }
        if let Dest::Space { space: sp, .. } = c.dest {
            // (nobody squeezes into a space that somebody has made too tight in the meantime: on to another one)
            if let Some(m) = bays::way_in(self, net, i, sp) {
                let c = &mut self.cars[i];
                c.maneuver = Some(m);
                c.state = CarState::Parking;
                c.space = Some(sp);
                c.path_rev += 1;
                return;
            }
        }
        let c = &mut self.cars[i];
        c.finished = true;
        self.stats.trips_done += 1;
    }

    fn act(&mut self, net: &RoadNetwork, i: usize, a: lanechange::Action) {
        match a {
            lanechange::Action::Change(b) => {
                let c = &self.cars[i];
                let Seg::Lane(l) = c.seg else { return };
                let (Some(lane), Some(bl)) = (net.lane(l), net.lane(b)) else { return };
                let shift = (bl.offset - lane.offset) * if lane.dir == Dir::Forward { 1.0 } else { -1.0 };
                let s2 = c.s * bl.length / lane.length.max(0.1);
                let c = &mut self.cars[i];
                c.seg = Seg::Lane(b);
                c.s = s2;
                c.lat -= shift;
                c.lat_target = 0.0;
                c.conn = c.plan.front().and_then(|r| driver::resolve(net, b, *r));
                c.lc_cooldown = 4.0;
                c.prev_conn = None;
                c.trace = "changed lane";
                c.path_rev += 1;
                self.stats.lane_changes += 1;
            }
            lanechange::Action::Overtake { passing, shift } => {
                let c = &mut self.cars[i];
                c.overtake = Some(Overtake { passing, shift });
                c.lat_target = shift;
                c.lc_cooldown = 6.0;
                c.path_rev += 1;
                self.stats.overtakes += 1;
            }
        }
    }

    fn overtake_update(&mut self, net: &RoadNetwork, i: usize) {
        let Some(ov) = self.cars[i].overtake else { return };
        let c = &self.cars[i];
        let Seg::Lane(l) = c.seg else {
            self.cars[i].overtake = None;
            return;
        };
        let Some(lane) = net.lane(l) else { return };
        let passed = self.index_of(ov.passing).map(|j| &self.cars[j]);
        let mut end = false;
        match passed {
            Some(p) if p.seg == c.seg => {
                let my_rear = c.s - c.len * 0.5;
                let their_front = p.s + p.len * 0.5;
                if my_rear > their_front + 4.0 + 0.3 * c.v {
                    end = true;
                } else if c.s + c.len * 0.5 < p.s - p.len * 0.5 + 1.0 {
                    // not alongside yet: give up if traffic is coming
                    if let Some(opp) = lane.opposing {
                        let (d, vo) = lanechange::oncoming(self, net, c, lane, opp);
                        if d < (c.v + vo) * 4.0 + 20.0 {
                            end = true;
                        }
                    }
                } else if let Some(opp) = lane.opposing {
                    // alongside: fall back in time when it cannot get past before the traffic is there
                    let (d, vo) = lanechange::oncoming(self, net, c, lane, opp);
                    let left = (their_front + 4.0 + 0.3 * c.v - my_rear) / (c.v - p.v).max(0.1);
                    if d < (c.v + vo) * left.min(8.0) + 20.0 {
                        end = true;
                    }
                    // nor before the road ends: side by side at the end neither of them could turn
                    if lane.length - c.s < c.v * (left + 2.0) + 40.0 {
                        end = true;
                    }
                }
            }
            _ => end = true,
        }
        if lane.length - c.s < 25.0 {
            end = true;
        }
        if end {
            let c = &mut self.cars[i];
            c.overtake = None;
            c.lat_target = 0.0;
            c.path_rev += 1;
        }
    }

    fn offroad_update(&mut self, net: &mut RoadNetwork, i: usize, dt: f32) {
        let t = self.t;
        let state = self.cars[i].state;
        match state {
            CarState::Parking | CarState::Leaving => {
                if state == CarState::Parking && bays::gives_up(self, net, i) || state == CarState::Leaving && bays::stays(self, i) {
                    return;
                }
                if bays::roll(self, i, dt) {
                    let c = &mut self.cars[i];
                    c.maneuver = None;
                    if state == CarState::Parking {
                        let r = (c.id.wrapping_mul(2654435761) % 1000) as f64 / 1000.0;
                        c.prev_conn = None;
                        c.state = CarState::Parked { until: t + 120.0 + r * 900.0 };
                        c.v = 0.0;
                        c.finished = false;
                        self.stats.parked_ok += 1;
                    } else {
                        // back on the lane: a new trip from here
                        c.trace = "left a parking space";
                        let (seg, s0) = (c.seg, c.s);
                        self.occ.entry(seg).or_default().push(Occ { s: s0, idx: i, lat: 0.0, reverse: false });
                        let c = &mut self.cars[i];
                        c.state = CarState::Driving;
                        c.acc_dt = 0.0; // the time it stood here is not time it drove
                        if let Some(sp) = c.space.take() {
                            net.vacate(sp);
                        }
                        c.finished = true;
                        c.path_rev += 1;
                    }
                    self.cars[i].path_rev += 1;
                }
                self.update_pos(net, i);
            }
            CarState::Crashed { until } | CarState::OnScene { until } if t > until => {
                self.cars[i].remove = true;
            }
            // pulls out when nobody is coming from behind
            CarState::AtStop { until } if t > until && !bus::holds(self, &self.cars[i]) => {
                let c = &self.cars[i];
                let clear = c.wait > 40.0 || bus::may_go(self, net, c);
                if clear {
                    let c = &mut self.cars[i];
                    c.state = CarState::Driving;
                    c.finished = true;
                }
            }
            CarState::Parked { until } if t > until => {
                spawn::leave_space(self, net, i);
            }
            _ => {}
        }
    }

    pub fn violation(&mut self, v: Violation) {
        self.stats.violations += 1;
        if let Some(id) = v.car {
            if let Some(i) = self.index_of(id) {
                let c = &mut self.cars[i];
                if c.violations.len() < 20 {
                    c.violations.push(v.clone());
                }
            }
        }
        self.events.push(("traffic_violation", violation_json(&v)));
        self.violations.push_back(v);
        while self.violations.len() > 200 {
            self.violations.pop_front();
        }
    }

    /// A car crashed (a collision, or a scripted incident): it stops with its hazards on and stays until towed.
    pub fn crash(&mut self, id: CarId, hold_s: f64, other: Option<String>) -> bool {
        let t = self.t;
        let Some(i) = self.index_of(id) else { return false };
        let c = &mut self.cars[i];
        if matches!(c.state, CarState::Crashed { .. }) || !c.on_road() {
            return false;
        }
        c.state = CarState::Crashed { until: t + hold_s };
        c.hazards = true;
        c.overtake = None;
        c.path_rev += 1;
        let (v, pos, road) = (c.v, c.pos.unwrap_or_default(), if let Seg::Lane(l) = c.seg { Some(l.road) } else { None });
        self.violation(Violation { t, car: Some(id), kind: ViolationKind::Collision, road, junction: None, speed_ms: v, limit_ms: 0.0, position: pos.into(), detail: other.unwrap_or_else(|| "collision".into()) });
        true
    }

    fn update_stats(&mut self, _dt: f32) {
        let s = &mut self.stats;
        s.cars = self.cars.len();
        s.driving = 0;
        s.parked = 0;
        s.crashed = 0;
        s.abstract_cars = 0;
        s.coarse = 0;
        s.materialized = 0;
        s.pulled_over = 0;
        s.deadlocked = 0;
        s.max_stuck_s = 0.0;
        let mut vs = 0.0;
        for c in &self.cars {
            match c.state {
                CarState::Driving => {
                    s.driving += 1;
                    vs += c.v;
                }
                CarState::Parked { .. } | CarState::Parking | CarState::Leaving => s.parked += 1,
                CarState::AtStop { .. } => {}
                CarState::Crashed { .. } | CarState::OnScene { .. } => s.crashed += 1,
            }
            if c.fleet.is_some() {
                s.materialized += 1;
            } else {
                s.abstract_cars += 1;
            }
            if c.coarse {
                s.coarse += 1;
            }
            if c.yield_to.is_some() {
                s.pulled_over += 1;
            }
            if c.stuck > self.cfg.stuck_s {
                s.deadlocked += 1;
            }
            s.max_stuck_s = s.max_stuck_s.max(c.stuck);
        }
        s.mean_speed_ms = if s.driving > 0 { vs / s.driving as f32 } else { 0.0 };
    }

    /// Congestion on each road with traffic: (road, cars, mean speed, speed limit, cars per lane-km).
    pub fn congestion(&self, net: &RoadNetwork) -> Vec<(u32, usize, f32, f32, f32)> {
        let mut by: HashMap<u32, (usize, f32)> = HashMap::new();
        for c in self.cars.iter().filter(|c| matches!(c.state, CarState::Driving | CarState::Crashed { .. })) {
            if let Seg::Lane(l) = c.seg {
                let e = by.entry(l.road).or_default();
                e.0 += 1;
                e.1 += c.v;
            }
        }
        let mut out: Vec<(u32, usize, f32, f32, f32)> = by
            .into_iter()
            .filter_map(|(r, (n, vs))| {
                let road = net.road(RoadId(r))?;
                let lim = road.lanes.first().map(|l| l.speed_limit).unwrap_or(13.9);
                let lane_km = road.lanes.iter().map(|l| l.length).sum::<f32>() / 1000.0;
                Some((r, n, vs / n as f32, lim, n as f32 / lane_km.max(0.01)))
            })
            .collect();
        out.sort_by(|a, b| (a.2 / a.3).total_cmp(&(b.2 / b.3)));
        out
    }

    /// Driver state of one car, for tools.
    pub fn describe_car(&self, net: &RoadNetwork, id: CarId) -> Option<Value> {
        let c = self.car(id)?;
        let r2 = |x: f32| (x * 100.0).round() / 100.0;
        let seg = match c.seg {
            Seg::Lane(l) => json!({"lane": {"road": l.road, "lane": l.lane}}),
            Seg::Conn(k) => json!({"connector": {"junction": k.junction, "idx": k.idx}, "movement": net.connector(k).map(|x| x.movement)}),
        };
        Some(json!({
            "id": c.id, "body": c.body.name(), "personality": c.personality.name(), "emergency": c.emergency, "bus_stop": c.bus,
            "state": state_name(&c.state), "level": c.level, "fleet_vehicle": c.fleet,
            "position": c.pos.map(|p| [r2(p.x), r2(p.y)]), "on": seg, "s": r2(c.s), "lateral": r2(c.lat),
            "speed_ms": r2(c.v), "desired_ms": r2(c.v0), "accel": r2(c.a),
            "leader": c.leader, "gap_m": if c.gap.is_finite() { json!(r2(c.gap)) } else { Value::Null },
            "decision": c.why, "next_turn": c.conn.and_then(|k| net.connector(k)).map(|x| json!({"junction": x.id.junction, "movement": x.movement, "control": x.control, "signal": net.signal_state(x.id, self.t)})),
            "granted": c.committed.is_some(), "route_roads": c.plan.iter().map(|r| r.0).collect::<Vec<_>>(),
            "destination": match c.dest { Dest::Lane { lane, s } => json!({"lane": {"road": lane.road, "lane": lane.lane}, "s": r2(s)}), Dest::Space { space: sp, .. } => json!({"parking_space": {"owner": sp.owner, "idx": sp.idx, "lot": sp.lot}}) },
            "indicator": c.indicator, "brake_lights": c.brake, "hazards": c.hazards,
            "pulling_over_for": c.yield_to.map(|y| y.0), "overtaking": c.overtake.map(|o| o.passing),
            "params": {"desired_speed_factor": r2(c.p.speed_factor), "headway_s": r2(c.p.idm.t), "min_gap_m": r2(c.p.idm.s0), "accel": r2(c.p.idm.a), "decel": r2(c.p.idm.b), "politeness": r2(c.p.politeness), "red_light_compliance": c.p.red_compliance, "critical_gap_s": r2(c.p.critical_gap), "uses_indicators": c.signals},
            "waiting_s": r2(c.wait), "violations": c.violations,
        }))
    }
}

/// Parking occupancy is keyed by vehicle id; traffic cars get this bit so they do not clash with fleet ids.
pub const TRAFFIC_TAG: u64 = 1 << 40;

pub fn state_name(s: &CarState) -> &'static str {
    match s {
        CarState::Driving => "driving",
        CarState::Parking => "parking",
        CarState::Parked { .. } => "parked",
        CarState::Leaving => "leaving",
        CarState::Crashed { .. } => "crashed",
        CarState::OnScene { .. } => "on_scene",
        CarState::AtStop { .. } => "at_stop",
    }
}

pub fn violation_json(v: &Violation) -> Value {
    json!({"t": (v.t * 10.0).round() / 10.0, "car": v.car, "player": v.car.is_none(), "kind": v.kind, "road": v.road, "junction": v.junction, "speed_kmh": (v.speed_ms * 36.0).round() / 10.0, "limit_kmh": (v.limit_ms * 36.0).round() / 10.0, "position": [v.position[0].round(), v.position[1].round()], "detail": v.detail})
}

/// Is lane `l` where car `c`'s trip ends (its destination lane, or another lane of that road going the same way)?
pub fn dest_here(net: &RoadNetwork, c: &Car, l: LaneId) -> bool {
    match c.dest_lane() {
        Some(d) if d == l => true,
        Some(d) if d.road == l.road => net.lane(d).zip(net.lane(l)).is_some_and(|(a, b)| a.dir == b.dir),
        _ => false,
    }
}

impl Car {
    fn seg_lane(&self) -> LaneId {
        match self.seg {
            Seg::Lane(l) => l,
            Seg::Conn(_) => LaneId { road: 0, lane: 0 },
        }
    }
}
