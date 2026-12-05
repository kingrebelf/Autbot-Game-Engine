//! Movement profiles: how fast someone moves over each kind of ground and what stops them.
//!
//! Walking speed on slopes follows Tobler's hiking function (Tobler 1993):
//! v = 6 * exp(-3.5 * |grade + 0.05|) km/h, fastest on a slight downhill. Wheeled
//! profiles use a maximum grade instead (roads are built to about 6-12 %, carts and
//! cars stall well before 30 %). Forest and shallow water slow walkers down; roads
//! speed everyone up and are the only ground road vehicles may use.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    /// cruising speed on flat open ground, m/s
    pub speed: f32,
    /// use Tobler's hiking function for slopes (people and animals on foot)
    pub tobler: bool,
    /// steepest ground that can be crossed, degrees
    pub max_slope_deg: f32,
    /// time multiplier at full forest cover (1 = no effect)
    pub forest_factor: f32,
    /// time multiplier off roads (1 = no effect; very large = roads only)
    pub offroad_factor: f32,
    /// speed on roads, m/s (0 = same as `speed`)
    pub road_speed: f32,
    /// only roads can be used
    pub roads_only: bool,
    /// deepest water that can be waded, metres
    pub wade_depth: f32,
    /// can swim (crosses deep water at `swim_speed`)
    pub swim: bool,
    pub swim_speed: f32,
    /// moves only on water deeper than `min_water` (boats)
    pub water_only: bool,
    pub min_water: f32,
    /// can go indoors and use stairs
    pub indoors: bool,
    /// can use ladders and climb (not used on stairs)
    pub climb: bool,
    /// body radius, metres (spacing between agents and clearance at obstacles)
    pub radius: f32,
    /// time multiplier for every metre of a cell next to a blocked one (stay off walls)
    pub wall_factor: f32,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            name: "walker".into(),
            speed: 1.4,
            tobler: true,
            max_slope_deg: 40.0,
            forest_factor: 1.6,
            offroad_factor: 1.15,
            road_speed: 0.0,
            roads_only: false,
            wade_depth: 0.8,
            swim: false,
            swim_speed: 0.8,
            water_only: false,
            min_water: 1.0,
            indoors: true,
            climb: false,
            radius: 0.35,
            wall_factor: 1.2,
        }
    }
}

pub const PRESETS: &[&str] = &["walker", "runner", "hiker", "elder", "child", "soldier", "deer", "wolf", "horse", "cart", "car", "truck", "boat", "swimmer", "climber", "drone"];

impl Profile {
    pub fn preset(name: &str) -> Option<Profile> {
        let d = Profile::default();
        let p = match name {
            "walker" | "npc" | "villager" | "person" => d,
            "runner" => Profile { name: "runner".into(), speed: 3.5, ..d },
            "hiker" => Profile { name: "hiker".into(), speed: 1.3, max_slope_deg: 45.0, forest_factor: 1.3, offroad_factor: 1.0, ..d },
            "elder" => Profile { name: "elder".into(), speed: 0.9, max_slope_deg: 25.0, forest_factor: 2.2, offroad_factor: 1.6, wade_depth: 0.3, ..d },
            "child" => Profile { name: "child".into(), speed: 1.1, max_slope_deg: 35.0, wade_depth: 0.4, radius: 0.25, ..d },
            "soldier" => Profile { name: "soldier".into(), speed: 1.6, max_slope_deg: 42.0, forest_factor: 1.4, offroad_factor: 1.0, swim: true, ..d },
            "deer" => Profile { name: "deer".into(), speed: 2.5, max_slope_deg: 50.0, forest_factor: 1.1, offroad_factor: 1.0, road_speed: 2.5, wade_depth: 1.2, swim: true, swim_speed: 1.0, indoors: false, radius: 0.5, wall_factor: 1.0, ..d },
            "wolf" => Profile { name: "wolf".into(), speed: 3.0, max_slope_deg: 50.0, forest_factor: 1.05, offroad_factor: 1.0, wade_depth: 0.6, swim: true, swim_speed: 1.0, indoors: false, radius: 0.4, wall_factor: 1.0, ..d },
            "horse" => Profile { name: "horse".into(), speed: 4.0, tobler: true, max_slope_deg: 30.0, forest_factor: 2.0, offroad_factor: 1.3, road_speed: 4.5, wade_depth: 1.3, indoors: false, radius: 0.9, ..d },
            "cart" => Profile { name: "cart".into(), speed: 1.8, tobler: false, max_slope_deg: 12.0, forest_factor: 6.0, offroad_factor: 3.0, road_speed: 2.2, wade_depth: 0.5, indoors: false, radius: 1.2, ..d },
            "car" => Profile { name: "car".into(), speed: 14.0, tobler: false, max_slope_deg: 18.0, forest_factor: 1.0, offroad_factor: 1.0, road_speed: 14.0, roads_only: true, wade_depth: 0.3, indoors: false, radius: 1.0, wall_factor: 1.0, ..d },
            "truck" => Profile { name: "truck".into(), speed: 11.0, tobler: false, max_slope_deg: 14.0, forest_factor: 1.0, offroad_factor: 1.0, road_speed: 11.0, roads_only: true, wade_depth: 0.5, indoors: false, radius: 1.4, wall_factor: 1.0, ..d },
            "boat" => Profile { name: "boat".into(), speed: 4.0, tobler: false, max_slope_deg: 90.0, forest_factor: 1.0, offroad_factor: 1.0, water_only: true, min_water: 1.0, indoors: false, radius: 2.0, wall_factor: 1.5, ..d },
            "swimmer" => Profile { name: "swimmer".into(), swim: true, swim_speed: 1.0, ..d },
            "climber" => Profile { name: "climber".into(), max_slope_deg: 75.0, climb: true, forest_factor: 1.3, ..d },
            "drone" => Profile { name: "drone".into(), speed: 10.0, tobler: false, max_slope_deg: 90.0, forest_factor: 1.0, offroad_factor: 1.0, wade_depth: 1.0e6, swim: false, indoors: false, radius: 0.5, wall_factor: 1.0, ..d },
            _ => return None,
        };
        Some(p)
    }

    /// A preset by name, then `overrides` (any field) on top.
    pub fn resolve(v: &serde_json::Value) -> Result<Profile, String> {
        match v {
            serde_json::Value::Null => Ok(Profile::default()),
            serde_json::Value::String(s) => Profile::preset(s).ok_or_else(|| format!("unknown profile '{s}'. Profiles: {}", PRESETS.join(", "))),
            serde_json::Value::Object(m) => {
                let base = match m.get("preset").or(m.get("name")).and_then(|x| x.as_str()) {
                    Some(n) => Profile::preset(n).unwrap_or_else(|| Profile { name: n.into(), ..Default::default() }),
                    None => Profile::default(),
                };
                let mut j = serde_json::to_value(&base).unwrap();
                let known: Vec<String> = j.as_object().unwrap().keys().cloned().collect();
                for (k, val) in m {
                    if k == "preset" {
                        continue;
                    }
                    if !known.contains(k) {
                        return Err(format!("unknown profile field '{k}'. Fields: {}", known.join(", ")));
                    }
                    j[k] = val.clone();
                }
                serde_json::from_value(j).map_err(|e| format!("profile: {e}"))
            }
            _ => Err("profile must be a name or an object".into()),
        }
    }

    /// Fastest possible speed (for an admissible A* heuristic).
    pub fn max_speed(&self) -> f32 {
        let walk = if self.tobler { self.speed * 1.0 / tobler_rel(0.0) * tobler_rel(-0.05) } else { self.speed };
        let r = if self.road_speed > 0.0 { self.road_speed } else { self.speed };
        let s = if self.swim { self.swim_speed } else { 0.0 };
        walk.max(r).max(s).max(0.01)
    }

    /// Seconds to cross `dist` metres of open ground rising `dh` metres, or None if too steep.
    pub fn ground_time(&self, dist: f32, dh: f32, on_road: bool) -> Option<f32> {
        let grade = dh / dist.max(1e-3);
        if grade.abs() > self.max_slope_deg.to_radians().tan() {
            return None;
        }
        let base = if on_road && self.road_speed > 0.0 { self.road_speed } else { self.speed };
        let v = if self.tobler { base * tobler_rel(grade) / tobler_rel(0.0) } else { base * (1.0 - grade.abs() * 1.5).max(0.3) };
        let len = (dist * dist + dh * dh).sqrt();
        Some(len / v.max(0.01))
    }
}

/// Tobler's hiking function in km/h for a grade dh/dx.
pub fn tobler_rel(grade: f32) -> f32 {
    6.0 * (-3.5 * (grade + 0.05).abs()).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_resolve_and_overrides_apply() {
        for n in PRESETS {
            assert!(Profile::preset(n).is_some(), "{n}");
        }
        let p = Profile::resolve(&serde_json::json!({"preset": "car", "speed": 20.0})).unwrap();
        assert!(p.roads_only && p.speed == 20.0);
        assert!(Profile::resolve(&serde_json::json!({"sped": 1})).unwrap_err().contains("unknown profile field"));
        assert!(Profile::resolve(&serde_json::json!("dragon")).is_err());
    }

    #[test]
    fn tobler_peaks_on_a_gentle_downhill() {
        assert!(tobler_rel(-0.05) > tobler_rel(0.0));
        assert!(tobler_rel(0.0) > tobler_rel(0.2));
        let p = Profile::default();
        let flat = p.ground_time(10.0, 0.0, false).unwrap();
        let up = p.ground_time(10.0, 3.0, false).unwrap();
        assert!(up > flat * 2.0);
        assert!(p.ground_time(10.0, 10.0, false).is_none(), "45 degrees is beyond 40");
    }
}
