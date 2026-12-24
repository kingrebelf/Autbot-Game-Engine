//! Traffic density profiles (vehicles per hour per lane by class and hour, scaled per area) and closures of
//! lanes, roads and junctions (with optional time windows).

use super::geom;
use super::*;

/// Vehicles per hour per lane for each road class and hour of the day, with area multipliers.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct DensityProfile {
    /// class -> 24 hourly values
    pub classes: BTreeMap<String, Vec<f32>>,
    pub areas: Vec<DensityArea>,
    /// multiplies everything
    pub scale: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DensityArea {
    pub centre: [f32; 2],
    pub radius: f32,
    pub scale: f32,
    /// only this class (all when empty)
    #[serde(default)]
    pub class: String,
}

/// Share of the daily peak by hour: low at night, peaks at 8 and 17.
pub const DAY_SHAPE: [f32; 24] = [0.08, 0.05, 0.04, 0.04, 0.06, 0.15, 0.4, 0.8, 1.0, 0.8, 0.62, 0.62, 0.66, 0.64, 0.62, 0.7, 0.88, 1.0, 0.86, 0.62, 0.45, 0.33, 0.22, 0.14];

impl Default for DensityProfile {
    fn default() -> Self {
        let mut classes = BTreeMap::new();
        for (c, peak) in [("motorway", 1500.0), ("highway", 1100.0), ("main", 900.0), ("street", 320.0), ("lane", 80.0), ("track", 8.0), ("path", 0.0)] {
            classes.insert(c.to_string(), DAY_SHAPE.iter().map(|s| s * peak).collect());
        }
        DensityProfile { classes, areas: vec![], scale: 1.0 }
    }
}

impl DensityProfile {
    pub fn at(&self, class: &str, hour: f32, p: Vec2) -> f32 {
        let Some(v) = self.classes.get(class) else { return 0.0 };
        if v.is_empty() {
            return 0.0;
        }
        let h = hour.rem_euclid(24.0);
        let i = h.floor() as usize % v.len().max(1);
        let f = h - h.floor();
        let base = v[i] * (1.0 - f) + v[(i + 1) % v.len()] * f;
        let mut k = self.scale;
        for a in &self.areas {
            if (a.class.is_empty() || a.class == class) && Vec2::from(a.centre).distance(p) <= a.radius {
                k *= a.scale;
            }
        }
        base * k
    }
}

/// What a closure closes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClosureTarget {
    Lane(LaneId),
    Road(RoadId),
    Junction(JunctionId),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Closure {
    pub id: u32,
    pub target: ClosureTarget,
    /// [from, to] in simulation seconds; always when absent
    pub window: Option<[f64; 2]>,
    /// blocked for everyone, emergency vehicles too (a collapsed bridge, a crash); otherwise emergency
    /// vehicles may still pass (roadworks, an event)
    pub physical: bool,
    pub reason: String,
}

impl Closure {
    pub fn active(&self, t: f64) -> bool {
        self.window.map(|w| t >= w[0] && t <= w[1]).unwrap_or(true)
    }
}

impl RoadNetwork {
    /// Vehicles per hour per lane on a road at an hour.
    pub fn density_on(&self, r: RoadId, hour: f32) -> f32 {
        let Some(road) = self.road(r) else { return 0.0 };
        // (where it is matters only when there are areas with their own density)
        let mid = if self.density.areas.is_empty() { Vec2::ZERO } else { geom::xz(road.centre.get(road.centre.len() / 2).copied().unwrap_or_default()) };
        self.density.at(&road.profile.class, hour, mid)
    }

    pub fn close(&mut self, target: ClosureTarget, window: Option<[f64; 2]>, physical: bool, reason: &str) -> u32 {
        self.next_closure += 1;
        let id = self.next_closure;
        self.closures.push(Closure { id, target, window, physical, reason: reason.into() });
        id
    }

    /// Remove a closure by id; or every closure of a target.
    pub fn reopen(&mut self, id: Option<u32>, target: Option<ClosureTarget>) -> usize {
        let before = self.closures.len();
        self.closures.retain(|c| !(id == Some(c.id) || target.is_some() && Some(c.target) == target));
        before - self.closures.len()
    }

    /// Is the lane closed at t (for an emergency vehicle only physical closures count)?
    pub fn lane_closed(&self, l: LaneId, t: f64, emergency: bool) -> bool {
        self.closures.iter().any(|c| {
            c.active(t)
                && (!emergency || c.physical)
                && match c.target {
                    ClosureTarget::Lane(x) => x == l,
                    ClosureTarget::Road(r) => r.0 == l.road,
                    ClosureTarget::Junction(_) => false,
                }
        })
    }

    pub fn junction_closed(&self, j: JunctionId, t: f64, emergency: bool) -> bool {
        self.closures.iter().any(|c| c.active(t) && (!emergency || c.physical) && c.target == ClosureTarget::Junction(j))
    }

    /// May traffic use this connector at t: its junction and both lanes open.
    pub fn connector_open(&self, c: ConnectorId, t: f64, emergency: bool) -> bool {
        let Some(con) = self.connector(c) else { return false };
        !self.junction_closed(JunctionId(c.junction), t, emergency) && !self.lane_closed(con.from, t, emergency) && !self.lane_closed(con.to, t, emergency)
    }

    pub fn closures_at(&self, t: f64) -> Vec<&Closure> {
        self.closures.iter().filter(|c| c.active(t)).collect()
    }
}
