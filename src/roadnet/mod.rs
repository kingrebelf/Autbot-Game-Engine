//! Lane-level road network: roads become simulation infrastructure.
//!
//! A [`RoadNetwork`] is built from road centrelines (architect settlement plans, navigation road specs, or tool
//! calls). It finds junctions where roads meet or cross, trims the roads back from them, lays out lanes by
//! direction from the road class, joins the lanes through each junction with connector lanes for every allowed
//! movement, finds where connectors conflict, chooses how each junction is controlled (signals, stop or yield
//! signs, roundabout, interchange ramps), and adds sidewalks, pedestrian crossings, kerbside and lot parking.
//! Closures, traffic density profiles, lane-level routing (with an emergency mode) and incremental editing work on
//! top of it.
//!
//! **The traffic AI's API is this file**: the types below and the query methods in `impl RoadNetwork` under
//! "queries for traffic". Everything is in the site frame (x east, z south, y up), metres, seconds, m/s.
//!
//! Conventions:
//! - A road runs from junction `a` to junction `b`. Lanes are polylines in their direction of travel, with
//!   cumulative distance `s` from their start. Lane `index` 0 is the kerb-side lane (the slow lane), higher
//!   indices are towards the centre line.
//! - Right-hand traffic by default (`RoadNetwork::config.left_hand` mirrors everything).
//! - A connector leaves its `from` lane at `from_s` (normally the lane's end) and joins its `to` lane at `to_s`
//!   (normally 0; an on-ramp joins further along, at the end of its acceleration lane).

#![allow(dead_code)] // the public API is for the traffic AI that comes next; not all of it is used inside the engine yet

pub mod build;
pub mod check;
pub mod class;
pub mod draw;
pub mod edit;
pub mod geom;
pub mod junction;
pub mod lanes;
pub mod parking;
pub mod route;
pub mod signals;
pub mod tools;
pub mod traffic;
pub mod walk;

#[cfg(test)]
mod tests;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

pub use class::{Profile, RoadInput};
pub use route::RouteOptions;
pub use signals::{CrossingSignal, SignalController, SignalMode, SignalState};
pub use traffic::{Closure, ClosureTarget, DensityProfile};

// ------------------------------------------------------------------ ids

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RoadId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct JunctionId(pub u32);

/// A lane: the road it is on and its slot in that road's `lanes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LaneId {
    pub road: u32,
    pub lane: u16,
}

/// A connector: the junction it crosses and its slot in that junction's `connectors`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ConnectorId {
    pub junction: u32,
    pub idx: u16,
}

/// A pedestrian crossing: at a junction (`mid: false`, owner = junction) or mid-block (`mid: true`, owner = road).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CrossingId {
    pub owner: u32,
    pub idx: u16,
    pub mid: bool,
}

/// A parking space: kerbside along a road (`lot: false`, owner = road) or in a lot (`lot: true`, owner = lot).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SpaceId {
    pub owner: u32,
    pub idx: u16,
    pub lot: bool,
}

// ------------------------------------------------------------------ enums

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dir {
    /// from the road's junction a to b
    Forward,
    /// from b to a
    Backward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Movement {
    Straight,
    Left,
    Right,
    UTurn,
    /// an on-ramp: joins a motorway or highway through an acceleration lane
    Merge,
    /// an off-ramp: leaves a motorway or highway from a deceleration lane
    Diverge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    /// right of way (major road) or an uncontrolled junction
    None,
    Yield,
    Stop,
    AllWayStop,
    Signal,
    /// entering traffic yields to traffic already on the ring
    Roundabout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JunctionKind {
    DeadEnd,
    /// two roads meet end to end
    Continuation,
    Intersection,
    Roundabout,
    /// a road meets a motorway or highway: on and off ramps, grade separated
    Interchange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    /// paths cross
    Cross,
    /// paths end in the same lane
    Merge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossingKind {
    /// part of a signal controller (or a mid-block pelican crossing with its own lights)
    Signalised,
    /// marked: vehicles give way to people on it
    Zebra,
    /// where people cross at a junction without markings
    Unmarked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureKind {
    Bridge,
    Tunnel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpaceKind {
    Parallel,
    Perpendicular,
    Angled,
}

// ------------------------------------------------------------------ data

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Span {
    pub kind: StructureKind,
    /// distance along the road's centreline from junction a
    pub s0: f32,
    pub s1: f32,
}

/// Where a lane must stop before a junction.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct StopLine {
    /// distance along the lane (normally its length)
    pub s: f32,
    /// the line across the lane, left end to right end
    pub points: [Vec3; 2],
    pub control: Control,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lane {
    pub id: LaneId,
    pub dir: Dir,
    /// 0 = kerb-side lane
    pub index: u8,
    pub width: f32,
    /// m/s
    pub speed_limit: f32,
    /// lateral offset of the centre from the road centreline, metres, positive to the right of a->b
    pub offset: f32,
    /// polyline in the direction of travel
    pub points: Vec<Vec3>,
    /// cumulative distance of each point
    pub s: Vec<f32>,
    pub length: f32,
    /// junction it starts from and runs into
    pub from_junction: JunctionId,
    pub to_junction: JunctionId,
    /// same-direction neighbours, for lane changes (left and right as the driver sees them)
    pub left: Option<LaneId>,
    pub right: Option<LaneId>,
    /// the lane next to it across the centre line (undivided roads only), for overtaking
    pub opposing: Option<LaneId>,
    /// overtaking in the opposing lane is allowed (dashed centre line)
    pub overtaking: bool,
    /// lane markings are painted (false on unmarked lanes and tracks)
    pub marked: bool,
    pub stop_line: Option<StopLine>,
    /// bridges and tunnels, as distances along this lane
    pub structures: Vec<(StructureKind, f32, f32)>,
    /// connectors leaving and entering this lane
    pub successors: Vec<ConnectorId>,
    pub predecessors: Vec<ConnectorId>,
}

impl Lane {
    /// The distance along `other`, a lane of the same road, level with `s` along this one. In a bend the outer lane is
    /// longer than the inner one, so the share of the whole length is metres off on a long winding road: this goes
    /// from corner to corner of the two lines, which are drawn along the same centre line.
    pub fn beside(&self, s: f32, other: &Lane) -> f32 {
        let n = self.points.len();
        let back = self.dir != other.dir;
        if n < 2 || other.points.len() != n || self.s.len() != n || other.s.len() != n {
            let t = s * other.length / self.length.max(0.1);
            return if back { other.length - t } else { t };
        }
        let k = self.s.partition_point(|x| *x <= s).clamp(1, n - 1);
        let t = (s - self.s[k - 1]) / (self.s[k] - self.s[k - 1]).max(1e-3);
        let (a, b) = if back { (n - k, n - 1 - k) } else { (k - 1, k) };
        other.s[a] + (other.s[b] - other.s[a]) * t
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Conflict {
    pub other: ConnectorId,
    pub kind: ConflictKind,
    /// where, and how far along each connector
    pub point: Vec3,
    pub s_self: f32,
    pub s_other: f32,
    /// true: this connector gives way at this point (when both may go)
    pub yields: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Connector {
    pub id: ConnectorId,
    pub from: LaneId,
    pub from_s: f32,
    /// how far before the end of the from lane it leaves (off-ramps); `from_s` = lane length - this
    pub from_back_m: f32,
    pub to: LaneId,
    pub to_s: f32,
    pub movement: Movement,
    pub points: Vec<Vec3>,
    pub s: Vec<f32>,
    pub length: f32,
    /// m/s, from the curvature (lateral acceleration 2.5 m/s^2) and the lanes' limits
    pub speed_limit: f32,
    pub control: Control,
    /// right-of-way rank: higher goes first at an uncontrolled conflict (major road straight 6 ... minor U-turn 0)
    pub priority: u8,
    pub conflicts: Vec<Conflict>,
    /// signal group in the junction's controller (index of this connector in its phases), if signalled
    pub signal: Option<JunctionId>,
    /// pedestrian crossings this path passes over, with the distance along it
    pub crossings: Vec<(CrossingId, f32)>,
    /// on a bridge or ramp over other traffic (no conflicts with the through roads)
    pub grade_separated: bool,
    /// merge point (on-ramps) or diverge point (off-ramps)
    pub ramp_point: Option<Vec3>,
}

/// One road as it arrives at a junction.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Leg {
    pub road: RoadId,
    /// true when the road's end b is at this junction
    pub at_b: bool,
    /// unit plan heading pointing away from the junction along the road
    pub heading: Vec2,
    /// distance from the junction centre at which lanes start (stop lines)
    pub trim: f32,
    /// distance at which the junction's paved area ends (crossings sit between this and `trim`)
    pub edge: f32,
    pub rank: u8,
    pub major: bool,
    pub control: Control,
    pub crossing: Option<CrossingId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Crossing {
    pub id: CrossingId,
    pub kind: CrossingKind,
    pub road: RoadId,
    /// distance along the road's centreline
    pub s: f32,
    /// kerb to kerb
    pub points: [Vec3; 2],
    pub width: f32,
    /// lanes it crosses and where (mid-block crossings)
    pub lanes: Vec<(LaneId, f32)>,
    /// mid-block pelican crossings have their own light cycle
    pub signal: Option<CrossingSignal>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sidewalk {
    /// -1 left of a->b, 1 right
    pub side: i8,
    pub width: f32,
    /// from the a end to the b end
    pub points: Vec<Vec3>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParkingSpace {
    pub id: SpaceId,
    pub kind: SpaceKind,
    /// centre of the bay at the surface
    pub pos: Vec3,
    /// unit plan heading a parked car faces
    pub heading: Vec2,
    pub length: f32,
    pub width: f32,
    /// the lane a car leaves to park here, and where
    pub lane: Option<LaneId>,
    pub lane_s: f32,
    /// path from the lane (at lane_s) into the bay
    pub entry: Vec<Vec3>,
}

/// A parking lot: perpendicular or angled bays along aisles, entered from the nearest lane.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lot {
    pub id: u32,
    pub centre: Vec3,
    /// width (along the aisles) and depth
    pub size: Vec2,
    /// direction of the aisles: they run along (cos a, -sin a), so 0 = east, 90 = north
    pub yaw_deg: f32,
    /// perpendicular | angled
    pub kind: SpaceKind,
    pub name: String,
    /// rectangles the bays keep out of (the building the lot serves)
    #[serde(default)]
    pub keepout: Vec<parking::Keepout>,
    /// its lines are drawn with the ground of its town (src/architect/yards.rs)
    #[serde(default)]
    pub painted: bool,
    #[serde(skip)]
    pub spaces: Vec<ParkingSpace>,
    #[serde(skip)]
    pub aisles: Vec<Vec<Vec3>>,
    /// lane -> lot entrance
    #[serde(skip)]
    pub entry: Vec<Vec3>,
    #[serde(skip)]
    pub entry_lane: Option<LaneId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Road {
    pub id: RoadId,
    pub name: String,
    pub profile: Profile,
    pub a: JunctionId,
    pub b: JunctionId,
    /// node-to-node centreline (untrimmed), finished surface heights
    pub centre: Vec<Vec3>,
    pub structures: Vec<Span>,
    /// where it came from ("architect:<plan>#<road>", "nav", "tool")
    pub source: String,
    /// asphalt, cobbles, gravel... (markings only on asphalt and concrete)
    pub surface: String,
    /// the year of the place it belongs to (None = today)
    #[serde(default)]
    pub year: Option<i32>,
    /// see `RoadInput::ease`
    #[serde(default)]
    pub ease: [f32; 2],
    #[serde(skip)]
    pub length: f32,
    /// trimmed lane range along the centreline [from a, from b]
    #[serde(skip)]
    pub trim: [f32; 2],
    #[serde(skip)]
    pub lanes: Vec<Lane>,
    #[serde(skip)]
    pub sidewalks: Vec<Sidewalk>,
    #[serde(skip)]
    pub crossings: Vec<Crossing>,
    #[serde(skip)]
    pub parking: Vec<ParkingSpace>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Junction {
    pub id: JunctionId,
    pub pos: Vec3,
    /// control chosen by hand (create_intersection, set_signal); None = by rule
    pub control_override: Option<Control>,
    /// signal timing chosen by hand (kept through rebuilds)
    pub signal_config: Option<signals::SignalConfig>,
    #[serde(skip)]
    pub kind: Option<JunctionKind>,
    #[serde(skip)]
    pub control: Option<Control>,
    #[serde(skip)]
    pub legs: Vec<Leg>,
    /// paved area outline
    #[serde(skip)]
    pub polygon: Vec<Vec3>,
    #[serde(skip)]
    pub connectors: Vec<Connector>,
    #[serde(skip)]
    pub crossings: Vec<Crossing>,
    #[serde(skip)]
    pub signal: Option<SignalController>,
    /// movements that exist geometrically but are not allowed, and why
    #[serde(skip)]
    pub banned: Vec<BannedTurn>,
    /// sidewalk corner links (walk graph)
    #[serde(skip)]
    pub corners: Vec<[Vec3; 2]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BannedTurn {
    pub from: RoadId,
    pub to: RoadId,
    pub movement: Movement,
    pub reason: String,
}

/// A turn rule set by hand: allow or ban every movement from one road to another at a junction.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TurnRule {
    pub junction: JunctionId,
    pub from: RoadId,
    pub to: RoadId,
    pub allow: bool,
}

/// When streets got what motor traffic needs. One network can join places of different times.
pub const SIGNALS_FROM: i32 = 1925;
pub const PARKING_FROM: i32 = 1920;
pub const PAINT_FROM: i32 = 1925;
/// Cars come to ordinary streets, and from when there are as many as today.
pub const CARS_FROM: i32 = 1912;
pub const CARS_EVERYWHERE: i32 = 1960;

impl Road {
    /// Whether the place it belongs to has reached that year.
    pub fn since(&self, year: i32) -> bool {
        self.year.is_none_or(|y| y >= year)
    }

    /// How much of today's traffic this street has in its year: none before there were cars.
    pub fn motoring(&self) -> f32 {
        match self.year {
            Some(y) if y < CARS_FROM => 0.0,
            Some(y) if y < CARS_EVERYWHERE => 0.1 + 0.9 * (y - CARS_FROM) as f32 / (CARS_EVERYWHERE - CARS_FROM) as f32,
            _ => 1.0,
        }
    }
}

/// Network-wide rules.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub left_hand: bool,
    /// traffic signals and stop signs exist (modern eras)
    pub signals: bool,
    /// kerbside and lot parking
    pub parking: bool,
    /// paint markings (on asphalt and concrete)
    pub markings: bool,
    /// North American style double yellow centre lines
    pub yellow_centre: bool,
    /// mid-block crossings on long streets with sidewalks, at most this far apart (0 = none)
    pub midblock_spacing_m: f32,
    /// the hour signal splits are planned for
    pub design_hour: f32,
}

impl Default for Config {
    fn default() -> Self {
        Config { left_hand: false, signals: true, parking: true, markings: true, yellow_centre: false, midblock_spacing_m: 180.0, design_hour: 17.0 }
    }
}

impl Config {
    /// For a network over several places: whatever one of them has is allowed, and each road's own year decides.
    pub fn allow(&mut self, o: &Config) {
        self.signals |= o.signals;
        self.parking |= o.parking;
        self.markings |= o.markings;
        self.midblock_spacing_m = self.midblock_spacing_m.max(o.midblock_spacing_m);
    }
}

/// What a rebuild touched (editing is incremental).
#[derive(Clone, Debug, Default, Serialize)]
pub struct Rebuilt {
    pub junctions: Vec<JunctionId>,
    pub roads: Vec<RoadId>,
    pub ms: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RoadNetwork {
    pub config: Config,
    pub roads: Vec<Option<Road>>,
    pub junctions: Vec<Option<Junction>>,
    pub lots: Vec<Option<Lot>>,
    pub turn_rules: Vec<TurnRule>,
    pub closures: Vec<Closure>,
    pub density: DensityProfile,
    /// parking space -> vehicle id
    #[serde(with = "occupancy_ser")]
    pub occupancy: HashMap<SpaceId, u64>,
    pub next_closure: u32,
    /// another number after every change of its roads, junctions or parking spaces (0: not known)
    #[serde(skip)]
    pub revision: u64,
}

mod occupancy_ser {
    use super::SpaceId;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::HashMap;
    pub fn serialize<S: Serializer>(m: &HashMap<SpaceId, u64>, s: S) -> Result<S::Ok, S::Error> {
        let mut v: Vec<(SpaceId, u64)> = m.iter().map(|(k, v)| (*k, *v)).collect();
        v.sort();
        v.serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<HashMap<SpaceId, u64>, D::Error> {
        let v: Vec<(SpaceId, u64)> = Vec::deserialize(d)?;
        Ok(v.into_iter().collect())
    }
}

/// Counts for reports.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Stats {
    pub roads: usize,
    pub junctions: usize,
    pub intersections: usize,
    pub lanes: usize,
    pub lane_km: f32,
    pub connectors: usize,
    pub conflicts: usize,
    pub signals: usize,
    pub stop_controlled: usize,
    pub yield_controlled: usize,
    pub roundabouts: usize,
    pub interchanges: usize,
    pub crossings: usize,
    pub parking_spaces: usize,
    pub lots: usize,
    pub closures: usize,
    pub by_control: BTreeMap<String, usize>,
}

// ------------------------------------------------------------------ queries for traffic

impl RoadNetwork {
    /// Roads, junctions or parking spaces have changed.
    pub fn touched(&mut self) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.revision = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn road(&self, id: RoadId) -> Option<&Road> {
        self.roads.get(id.0 as usize).and_then(|r| r.as_ref())
    }
    pub fn junction(&self, id: JunctionId) -> Option<&Junction> {
        self.junctions.get(id.0 as usize).and_then(|j| j.as_ref())
    }
    pub fn lane(&self, id: LaneId) -> Option<&Lane> {
        self.road(RoadId(id.road)).and_then(|r| r.lanes.get(id.lane as usize))
    }
    pub fn connector(&self, id: ConnectorId) -> Option<&Connector> {
        self.junction(JunctionId(id.junction)).and_then(|j| j.connectors.get(id.idx as usize))
    }
    pub fn crossing(&self, id: CrossingId) -> Option<&Crossing> {
        if id.mid {
            self.road(RoadId(id.owner)).and_then(|r| r.crossings.get(id.idx as usize))
        } else {
            self.junction(JunctionId(id.owner)).and_then(|j| j.crossings.get(id.idx as usize))
        }
    }
    pub fn space(&self, id: SpaceId) -> Option<&ParkingSpace> {
        if id.lot {
            self.lots.get(id.owner as usize).and_then(|l| l.as_ref()).and_then(|l| l.spaces.get(id.idx as usize))
        } else {
            self.road(RoadId(id.owner)).and_then(|r| r.parking.get(id.idx as usize))
        }
    }

    pub fn roads_iter(&self) -> impl Iterator<Item = &Road> {
        self.roads.iter().flatten()
    }
    pub fn junctions_iter(&self) -> impl Iterator<Item = &Junction> {
        self.junctions.iter().flatten()
    }
    /// The next `n` roads and junctions from number `from` on into `to`, which starts as `RoadNetwork::default()`. True
    /// when that was all. For a copy that nobody has to wait for (`tools::copy_in_steps`).
    pub(crate) fn copy_part(&self, to: &mut RoadNetwork, from: usize, n: usize) -> bool {
        let part = |len: usize| from.min(len)..(from + n).min(len);
        if from == 0 {
            to.roads.reserve(self.roads.len());
            to.junctions.reserve(self.junctions.len());
        }
        to.roads.extend_from_slice(&self.roads[part(self.roads.len())]);
        to.junctions.extend_from_slice(&self.junctions[part(self.junctions.len())]);
        if from + n < self.roads.len().max(self.junctions.len()) {
            return false;
        }
        to.config = self.config.clone();
        to.lots = self.lots.clone();
        to.turn_rules = self.turn_rules.clone();
        to.closures = self.closures.clone();
        to.density = self.density.clone();
        to.occupancy = self.occupancy.clone();
        to.next_closure = self.next_closure;
        to.revision = self.revision;
        true
    }
    /// A copy, made by all the frame's threads: a city's network has tens of thousands of lanes.
    pub fn copy(&self) -> RoadNetwork {
        use rayon::prelude::*;
        let (roads, junctions) = crate::engine::frame_pool().install(|| rayon::join(|| self.roads.par_iter().with_min_len(64).cloned().collect(), || self.junctions.par_iter().with_min_len(64).cloned().collect()));
        RoadNetwork {
            roads,
            junctions,
            config: self.config.clone(),
            lots: self.lots.clone(),
            turn_rules: self.turn_rules.clone(),
            closures: self.closures.clone(),
            density: self.density.clone(),
            occupancy: self.occupancy.clone(),
            next_closure: self.next_closure,
            revision: self.revision,
        }
    }
    pub fn lanes_iter(&self) -> impl Iterator<Item = &Lane> {
        self.roads_iter().flat_map(|r| r.lanes.iter())
    }
    pub fn connectors_iter(&self) -> impl Iterator<Item = &Connector> {
        self.junctions_iter().flat_map(|j| j.connectors.iter())
    }
    pub fn crossings_iter(&self) -> impl Iterator<Item = &Crossing> {
        self.junctions_iter().flat_map(|j| j.crossings.iter()).chain(self.roads_iter().flat_map(|r| r.crossings.iter()))
    }
    pub fn spaces_iter(&self) -> impl Iterator<Item = &ParkingSpace> {
        self.roads_iter().flat_map(|r| r.parking.iter()).chain(self.lots.iter().flatten().flat_map(|l| l.spaces.iter()))
    }

    /// Point and heading on a lane at distance s.
    pub fn lane_point(&self, id: LaneId, s: f32) -> Option<(Vec3, Vec2)> {
        self.lane(id).map(|l| geom::at(&l.points, s))
    }

    /// The nearest lane to a point (vehicles), optionally preferring lanes heading within 90 degrees of `heading`:
    /// (lane, distance along it, lateral distance).
    pub fn nearest_lane(&self, p: Vec2, heading: Option<Vec2>) -> Option<(LaneId, f32, f32)> {
        let mut best: Option<(LaneId, f32, f32, f32)> = None;
        for l in self.lanes_iter() {
            let (d, s, _) = geom::project(&l.points, p);
            let mut score = d;
            if let Some(h) = heading {
                let (_, t) = geom::at(&l.points, s);
                if t.dot(h) < 0.0 {
                    score += 50.0;
                }
            }
            if best.is_none_or(|b| score < b.3) {
                best = Some((l.id, s, d, score));
            }
        }
        best.map(|b| (b.0, b.1, b.2))
    }

    /// Successor connectors of a lane that are open at time t.
    pub fn next_connectors(&self, lane: LaneId, t: f64) -> Vec<&Connector> {
        self.lane(lane).map(|l| l.successors.iter().filter_map(|c| self.connector(*c)).filter(|c| self.connector_open(c.id, t, false)).collect()).unwrap_or_default()
    }

    /// What the light shows a connector at time t (Off when it is not signalled).
    pub fn signal_state(&self, c: ConnectorId, t: f64) -> SignalState {
        let Some(j) = self.junction(JunctionId(c.junction)) else { return SignalState::Off };
        match &j.signal {
            Some(ctl) => ctl.state(c.idx, t),
            None => SignalState::Off,
        }
    }

    /// What the pedestrian light shows at a crossing at time t (`Uncontrolled` for zebras and unmarked crossings).
    pub fn crossing_state(&self, x: CrossingId, t: f64) -> signals::WalkState {
        let Some(c) = self.crossing(x) else { return signals::WalkState::Uncontrolled };
        if let Some(sig) = &c.signal {
            return sig.walk(t);
        }
        if x.mid {
            return signals::WalkState::Uncontrolled;
        }
        match self.junction(JunctionId(x.owner)).and_then(|j| j.signal.as_ref()) {
            Some(ctl) => ctl.walk(x.idx, t),
            None => signals::WalkState::Uncontrolled,
        }
    }

    /// Parking spaces within `r` metres of a point, nearest first, with whether each is taken.
    pub fn parking_near(&self, p: Vec2, r: f32) -> Vec<(&ParkingSpace, bool)> {
        let mut v: Vec<(&ParkingSpace, bool, f32)> = self.spaces_iter().map(|s| (s, self.occupancy.contains_key(&s.id), geom::xz(s.pos).distance(p))).filter(|x| x.2 <= r).collect();
        v.sort_by(|a, b| a.2.total_cmp(&b.2));
        v.into_iter().map(|x| (x.0, x.1)).collect()
    }

    /// Take a space for a vehicle; false if it is taken by another or does not exist.
    pub fn occupy(&mut self, s: SpaceId, vehicle: u64) -> bool {
        if self.space(s).is_none() {
            return false;
        }
        match self.occupancy.get(&s) {
            Some(v) if *v != vehicle => false,
            _ => {
                self.occupancy.insert(s, vehicle);
                true
            }
        }
    }
    pub fn vacate(&mut self, s: SpaceId) {
        self.occupancy.remove(&s);
    }

    pub fn stats(&self) -> Stats {
        let mut st = Stats::default();
        st.roads = self.roads_iter().count();
        for j in self.junctions_iter() {
            st.junctions += 1;
            if matches!(j.kind, Some(JunctionKind::Intersection | JunctionKind::Roundabout | JunctionKind::Interchange)) {
                st.intersections += 1;
            }
            match j.kind {
                Some(JunctionKind::Roundabout) => st.roundabouts += 1,
                Some(JunctionKind::Interchange) => st.interchanges += 1,
                _ => {}
            }
            if j.signal.is_some() {
                st.signals += 1;
            }
            match j.control {
                Some(Control::Stop | Control::AllWayStop) => st.stop_controlled += 1,
                Some(Control::Yield) => st.yield_controlled += 1,
                _ => {}
            }
            if let Some(c) = j.control {
                *st.by_control.entry(format!("{c:?}").to_lowercase()).or_default() += 1;
            }
            st.connectors += j.connectors.len();
            st.conflicts += j.connectors.iter().map(|c| c.conflicts.len()).sum::<usize>();
        }
        for l in self.lanes_iter() {
            st.lanes += 1;
            st.lane_km += l.length / 1000.0;
        }
        st.lane_km = geom::r2(st.lane_km);
        st.crossings = self.crossings_iter().count();
        st.parking_spaces = self.spaces_iter().count();
        st.lots = self.lots.iter().flatten().count();
        st.closures = self.closures.len();
        st
    }
}
