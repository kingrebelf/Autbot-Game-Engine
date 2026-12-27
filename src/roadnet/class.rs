//! Road classes: how many lanes a road has in each direction, how wide they are, how fast traffic may go, and
//! what it has beside the carriageway (median, shoulders, parking strips, sidewalks).

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// The cross-section and rules of one road.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Profile {
    /// canonical class: motorway, highway, main, street, lane, track, path
    pub class: String,
    /// 5 motorway, 4 highway, 3 main road, 2 street, 1 lane, 0 track or path
    pub rank: u8,
    pub lanes_fwd: u8,
    pub lanes_back: u8,
    pub lane_w: f32,
    pub median_w: f32,
    pub shoulder_w: f32,
    /// kerbside parking strip on the left and right of a->b (0 = none)
    pub parking_w: [f32; 2],
    /// all lanes moved sideways by this much (positive right of a->b), to make room for parking on one side
    pub shift: f32,
    pub sidewalk_w: f32,
    /// speed limit, m/s
    pub speed: f32,
    pub vehicles: bool,
    /// lane lines are painted
    pub marked: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Profile::canonical("street")
    }
}

pub const CLASSES: &[&str] = &["motorway", "highway", "main", "avenue", "street", "lane", "track", "path"];

/// A road class name from the architect, navigation or a person to the canonical class.
pub fn canonical_name(name: &str, lanes: Option<u32>, speed_kmh: Option<f32>, width: Option<f32>) -> &'static str {
    let n = name.to_lowercase();
    let has = |k: &str| n.contains(k);
    if has("motorway") || has("freeway") || has("interstate") || has("expressway") || has("autobahn") {
        return "motorway";
    }
    if has("highway") || has("trunk") {
        return if lanes.unwrap_or(4) >= 6 { "motorway" } else { "highway" };
    }
    if has("avenue") || has("boulevard") {
        return "avenue";
    }
    if has("main") || has("arterial") || has("high_street") || n == "via" || n == "road" || has("rural") {
        return "main";
    }
    if has("street") || n == "bridge" {
        return "street";
    }
    if has("lane") || has("alley") {
        return "lane";
    }
    if has("track") {
        return "track";
    }
    if has("path") || has("trail") || has("corridor") || has("pedestrian") || has("walk") || has("rail") {
        return "path";
    }
    let v = speed_kmh.unwrap_or(40.0);
    let l = lanes.unwrap_or(2);
    let w = width.unwrap_or(7.0);
    if v >= 90.0 && l >= 4 {
        "highway"
    } else if v >= 55.0 {
        "main"
    } else if l >= 2 {
        "street"
    } else if w >= 3.0 {
        "lane"
    } else {
        "path"
    }
}

impl Profile {
    /// The default cross-section of a canonical class.
    pub fn canonical(class: &str) -> Profile {
        let p = |class: &str, rank, f, b, lane_w, median_w, shoulder_w, sidewalk_w, kmh: f32, vehicles, marked| Profile {
            class: class.into(),
            rank,
            lanes_fwd: f,
            lanes_back: b,
            lane_w,
            median_w,
            shoulder_w,
            parking_w: [0.0; 2],
            shift: 0.0,
            sidewalk_w,
            speed: kmh / 3.6,
            vehicles,
            marked,
        };
        match class {
            "motorway" => p("motorway", 5, 3, 3, 3.75, 3.0, 3.0, 0.0, 110.0, true, true),
            "highway" => p("highway", 4, 2, 2, 3.65, 2.0, 2.5, 0.0, 100.0, true, true),
            "avenue" => p("main", 3, 2, 2, 3.3, 2.0, 0.5, 2.5, 50.0, true, true),
            "main" => p("main", 3, 1, 1, 3.5, 0.0, 0.5, 2.0, 50.0, true, true),
            "lane" => p("lane", 1, 1, 1, 2.25, 0.0, 0.0, 0.0, 25.0, true, false),
            "track" => p("track", 0, 1, 1, 1.6, 0.0, 0.0, 0.0, 20.0, true, false),
            "path" => p("path", 0, 0, 0, 1.0, 0.0, 0.0, 1.8, 5.0, false, false),
            _ => {
                let mut s = p("street", 2, 1, 1, 3.0, 0.0, 0.3, 1.8, 40.0, true, true);
                s.parking_w = [2.2, 2.2];
                s
            }
        }
    }

    pub fn oneway(&self) -> bool {
        self.lanes_back == 0 && self.lanes_fwd > 0
    }
    pub fn divided(&self) -> bool {
        self.median_w > 0.3 && !self.oneway()
    }
    pub fn lanes(&self) -> usize {
        self.lanes_fwd as usize + self.lanes_back as usize
    }

    /// Lateral offset of a lane centre from the centreline (positive right of a->b).
    pub fn lane_offset(&self, forward: bool, index: u8, left_hand: bool) -> f32 {
        let side = if left_hand { -1.0 } else { 1.0 };
        let (n, m) = (self.lanes_fwd as f32, self.lanes_back as f32);
        let w = self.lane_w;
        if forward {
            let inner = if self.lanes_back == 0 { -n * w * 0.5 } else { self.median_w * 0.5 };
            self.shift + side * (inner + (n - index as f32 - 0.5) * w)
        } else {
            let inner = if self.lanes_fwd == 0 { -m * w * 0.5 } else { self.median_w * 0.5 };
            self.shift - side * (inner + (m - index as f32 - 0.5) * w)
        }
    }

    /// Carriageway edges (outside the lanes, before parking and shoulders): (left, right) of a->b.
    pub fn lane_edges(&self, left_hand: bool) -> (f32, f32) {
        let mut lo = f32::MAX;
        let mut hi = f32::MIN;
        for (fwd, n) in [(true, self.lanes_fwd), (false, self.lanes_back)] {
            for i in 0..n {
                let o = self.lane_offset(fwd, i, left_hand);
                lo = lo.min(o - self.lane_w * 0.5);
                hi = hi.max(o + self.lane_w * 0.5);
            }
        }
        if lo > hi {
            let h = self.sidewalk_w.max(1.0) * 0.5;
            (-h, h)
        } else {
            (lo, hi)
        }
    }

    /// Kerb lines (outside parking and shoulders): (left, right).
    pub fn kerbs(&self, left_hand: bool) -> (f32, f32) {
        let (l, r) = self.lane_edges(left_hand);
        if !self.vehicles {
            return (l, r);
        }
        (l - self.parking_w[0] - self.shoulder_w, r + self.parking_w[1] + self.shoulder_w)
    }

    /// Half the full width (to the back of the sidewalks), the larger side.
    pub fn half_width(&self, left_hand: bool) -> f32 {
        let (l, r) = self.kerbs(left_hand);
        let sw = if self.vehicles { self.sidewalk_w } else { 0.0 };
        (-l).max(r) + sw
    }

    /// Half the carriageway (kerb to kerb), the larger side.
    pub fn half_carriageway(&self, left_hand: bool) -> f32 {
        let (l, r) = self.kerbs(left_hand);
        (-l).max(r)
    }

    /// Fit kerbside parking into the shoulders (two metres or more a side); called for roads of fixed width.
    /// With room for one side only the lanes move over, so the kerbs stay where they were: not on a road whose
    /// lines are already painted (`painted`), which then has no parking.
    pub fn fit_parking(&mut self, allowed: bool, painted: bool) {
        self.parking_w = [0.0; 2];
        self.shift = 0.0;
        if !allowed || !self.vehicles || !(2..=3).contains(&self.rank) || self.sidewalk_w < 0.5 || self.divided() {
            return;
        }
        let spare = self.shoulder_w * 2.0;
        if self.shoulder_w >= 2.0 {
            self.parking_w = [2.0, 2.0];
            self.shoulder_w -= 2.0;
        } else if spare >= 2.0 && !painted {
            self.parking_w = [0.0, 2.0];
            // the shoulders go to the parking strip
            self.shoulder_w = (spare - 2.0) * 0.5;
            self.shift = -1.0;
        }
    }
}

/// A road as given to the network builder.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RoadInput {
    /// centreline [x, y, z] or [x, z] (y from the ground or 0)
    pub points: Vec<Vec<f32>>,
    pub class: Option<String>,
    /// total traffic lanes (0 = an unmarked lane)
    pub lanes: Option<u32>,
    pub lanes_forward: Option<u8>,
    pub lanes_backward: Option<u8>,
    pub oneway: bool,
    /// total width to the back of the sidewalks: the cross-section is fitted into it
    pub width: Option<f32>,
    pub speed_kmh: Option<f32>,
    pub sidewalk_m: Option<f32>,
    /// width of one lane and of the strip between the two directions, where they are known
    pub lane_m: Option<f32>,
    pub median_m: Option<f32>,
    /// how far from each end its lanes run in their own places: beyond, the road narrows to the next or lies in a
    /// turning place [at the start, at the end]
    pub ease: [f32; 2],
    /// kerbside parking (default: by rule)
    pub parking: Option<bool>,
    pub name: String,
    pub surface: Option<String>,
    /// [from_m, to_m] along the road
    pub bridges: Vec<[f32; 2]>,
    pub tunnels: Vec<[f32; 2]>,
    pub source: String,
    /// the year of the place it belongs to: no signals, crossings, paint or parking before their time (None = today)
    pub year: Option<i32>,
}

impl RoadInput {
    pub fn pts(&self, ground: &dyn Fn(f32, f32) -> f32) -> Vec<Vec3> {
        self.points
            .iter()
            .filter(|p| p.len() >= 2)
            .map(|p| if p.len() >= 3 { Vec3::new(p[0], p[1], p[2]) } else { Vec3::new(p[0], ground(p[0], p[1]), p[1]) })
            .collect()
    }

    /// The profile this input describes, with rule defaults for anything not given.
    pub fn profile(&self, parking_allowed: bool) -> Profile {
        let class = canonical_name(self.class.as_deref().unwrap_or(""), self.lanes, self.speed_kmh, self.width);
        let class = if self.class.is_none() && self.lanes.is_none() && self.width.is_none() { "street" } else { class };
        let mut p = Profile::canonical(class);
        if let Some(n) = self.lanes {
            if n == 0 {
                if p.vehicles {
                    p.lanes_fwd = 1;
                    p.lanes_back = 1;
                    p.marked = false;
                    p.lane_w = self.width.map(|w| (w * 0.5).clamp(1.2, 3.0)).unwrap_or(2.25);
                    p.shoulder_w = 0.0;
                }
            } else if p.vehicles {
                if self.oneway {
                    p.lanes_fwd = n.min(8) as u8;
                    p.lanes_back = 0;
                } else {
                    p.lanes_fwd = n.div_ceil(2).min(6) as u8;
                    p.lanes_back = (n / 2).min(6) as u8;
                }
            }
        } else if self.oneway && p.vehicles {
            p.lanes_fwd = (p.lanes_fwd + p.lanes_back).clamp(1, 3);
            p.lanes_back = 0;
        }
        if self.oneway && p.vehicles && p.lanes_back > 0 && self.lanes.is_none() {
            p.lanes_back = 0;
        }
        if let Some(f) = self.lanes_forward {
            p.lanes_fwd = f.min(8);
        }
        if let Some(b) = self.lanes_backward {
            p.lanes_back = b.min(8);
        }
        if p.oneway() {
            p.median_w = 0.0;
        }
        if let Some(s) = self.sidewalk_m {
            p.sidewalk_w = s.clamp(0.0, 10.0);
        }
        if let Some(v) = self.speed_kmh {
            p.speed = (v / 3.6).clamp(1.0, 70.0);
        }
        if let Some(w) = self.width {
            fit_width(&mut p, w);
            p.fit_parking(parking_allowed && self.parking != Some(false), self.source.starts_with("architect:"));
        } else {
            match self.parking {
                Some(false) => p.parking_w = [0.0; 2],
                Some(true) if p.vehicles => p.parking_w = [2.2, 2.2],
                _ if !parking_allowed => p.parking_w = [0.0; 2],
                _ => {}
            }
        }
        if let Some(l) = self.lane_m.filter(|_| p.vehicles) {
            p.lane_w = l.clamp(1.2, 6.0);
            p.median_w = self.median_m.unwrap_or(p.median_w).max(0.0);
            if let Some(w) = self.width {
                p.shoulder_w = ((w - 2.0 * p.sidewalk_w - p.median_w - p.lanes() as f32 * p.lane_w) * 0.5).max(0.0);
            }
        }
        p
    }
}

/// Fit the lanes, median and shoulders into a total width (to the back of the sidewalks).
pub fn fit_width(p: &mut Profile, total: f32) {
    if !p.vehicles {
        p.sidewalk_w = total.max(0.8);
        return;
    }
    let carriage = (total - 2.0 * p.sidewalk_w).max(2.4);
    let n = p.lanes().max(1) as f32;
    if !p.marked {
        p.lane_w = (carriage / n).clamp(1.2, 3.5);
        p.shoulder_w = ((carriage - n * p.lane_w) * 0.5).max(0.0);
        p.median_w = 0.0;
        p.parking_w = [0.0; 2];
        return;
    }
    let want_median = if p.divided() { p.median_w } else { 0.0 };
    let base_sh = p.shoulder_w.min(1.0);
    let lane_w = ((carriage - want_median - 2.0 * base_sh) / n).clamp(2.5, p.lane_w.max(2.5));
    p.lane_w = lane_w;
    let rest = (carriage - n * lane_w).max(0.0);
    if p.divided() {
        p.median_w = want_median.min((rest - 2.0 * base_sh.min(rest * 0.25)).max(0.5));
        p.shoulder_w = ((rest - p.median_w) * 0.5).max(0.0);
    } else {
        p.median_w = 0.0;
        p.shoulder_w = rest * 0.5;
    }
    p.parking_w = [0.0; 2];
}

/// The architect's road (src/architect/roads.rs) as builder input.
pub fn from_architect(r: &crate::architect::roads::Road, plan: &str) -> RoadInput {
    let mut bridges = vec![];
    let mut tunnels = vec![];
    for s in &r.structures {
        match s.kind.as_str() {
            "bridge" => bridges.push([s.from_m, s.to_m.max(s.from_m + 1.0)]),
            "tunnel" => tunnels.push([s.from_m, s.to_m.max(s.from_m + 1.0)]),
            _ => {}
        }
    }
    let class = canonical_name(&r.class, Some(r.lanes), Some(r.design_speed_kmh), Some(r.width_m));
    RoadInput {
        points: r.points.iter().map(|p| p.to_vec()).collect(),
        class: Some(class.into()),
        // (one lane for both directions, or a street that ends would let nobody out)
        lanes: Some(if r.lanes == 1 { 0 } else { r.lanes }),
        width: Some(r.width_m),
        speed_kmh: Some(((r.design_speed_kmh / 10.0).floor() * 10.0).max(10.0)),
        sidewalk_m: Some(r.sidewalk_m),
        name: format!("{} {}", r.label, r.id),
        surface: Some(r.surface.clone()),
        bridges,
        tunnels,
        source: format!("architect:{plan}#{}", r.id),
        ease: r.ease(),
        ..Default::default()
    }
}

/// A navigation road spec (nav_add) as builder input.
pub fn from_nav(s: &crate::nav::world::RoadSpec) -> RoadInput {
    let kind = s.kind.clone().unwrap_or_else(|| "street".into());
    let (width, speed) = match crate::nav::world::RoadKind::named(&kind) {
        Some(k) => (s.width.unwrap_or(k.width), s.speed.unwrap_or(k.speed)),
        None => (s.width.unwrap_or(7.0), s.speed.unwrap_or(11.0)),
    };
    // navigation widths are the carriageway: the class's sidewalks come on top
    let class = canonical_name(&kind, None, Some(speed * 3.6), Some(width));
    let walk = Profile::canonical(class).sidewalk_w;
    let width = if Profile::canonical(class).vehicles { width + 2.0 * walk } else { width };
    RoadInput {
        points: s.points.iter().map(|p| vec![p[0], p[1]]).collect(),
        class: Some(kind.clone()),
        oneway: s.oneway,
        width: Some(width),
        speed_kmh: Some(speed * 3.6),
        name: s.name.clone(),
        bridges: if s.bridge { vec![[0.0, 1e6]] } else { vec![] },
        source: "nav".into(),
        ..Default::default()
    }
}
