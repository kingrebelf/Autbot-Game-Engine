//! Interaction points: where a character stands, which way it faces, where its hips and hands go, for a door,
//! a seat, a vehicle seat, something to pick up or a person to talk to. Points are data (an entity's
//! `data.interactions`), or found by themselves from what the entity is (`auto_points`). Pure functions only:
//! the engine glue is in `mod.rs`.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::Value;

fn default_radius() -> f32 {
    1.8
}

/// A hand, foot or the head reaching for a point in the target's frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hand {
    /// hand_l, hand_r, foot_l, foot_r or head
    pub chain: String,
    /// metres in the target's frame
    pub at: [f32; 3],
}

/// One way to use something.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    /// name, unique on its target (door_front, seat, driver, pickup...)
    pub id: String,
    /// door, sit, vehicle, pickup, talk or use (anything else plays like use)
    pub kind: String,
    /// where to stand first: metres in the target's frame (its rotation, not its scale), on the ground
    #[serde(default)]
    pub approach: [f32; 3],
    /// which way to face there: a compass yaw in the target's frame (0 = the target's -Z, its front; 90 = +X)
    #[serde(default)]
    pub facing: f32,
    /// sit and vehicle: the hip point
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<[f32; 3]>,
    /// IK targets while using it (hand on a handle, hands on a wheel, feet on pedals)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hands: Vec<Hand>,
    /// door: where to walk to on the other side; sit and vehicle: where to stand up to (default: approach)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<[f32; 3]>,
    /// a clip of the actor's model to play while using it (else procedural motion and IK only)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anim: Option<String>,
    /// prompt distance from the approach point (m)
    #[serde(default = "default_radius")]
    pub radius: f32,
    #[serde(default)]
    pub prompt: String,
    /// seconds to perform (sit down, reach, talk...); 0 = the kind's default
    #[serde(default)]
    pub duration: f32,
}

impl Point {
    pub fn new(id: &str, kind: &str, approach: Vec3, facing: f32) -> Point {
        Point { id: id.into(), kind: kind.into(), approach: approach.to_array(), facing, seat: None, hands: vec![], exit: None, anim: None, radius: default_radius(), prompt: String::new(), duration: 0.0 }
    }

    /// The prompt shown to the player (`{interact} Sit`...).
    pub fn prompt_text(&self) -> String {
        if !self.prompt.is_empty() {
            return self.prompt.clone();
        }
        let verb = match self.kind.as_str() {
            "door" => "Open",
            "sit" => "Sit",
            "vehicle" => "Get in",
            "pickup" => "Pick up",
            "talk" => "Talk",
            _ => "Use",
        };
        format!("{{interact}} {verb}")
    }

    /// Seconds the kind takes to perform, unless the point says.
    pub fn perform_seconds(&self) -> f32 {
        if self.duration > 0.0 {
            return self.duration;
        }
        match self.kind.as_str() {
            "sit" => 0.9,
            "vehicle" => 1.1,
            "door" => 1.0,
            "pickup" => 0.5,
            "talk" => 4.0,
            _ => 1.0,
        }
    }

    pub fn parse(v: &Value) -> Result<Point, String> {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?").to_string();
        let p: Point = serde_json::from_value(v.clone()).map_err(|e| format!("interaction point '{id}': {e}"))?;
        if p.id.is_empty() || p.id.len() > 64 {
            return Err("an interaction point needs an id of 1-64 characters".into());
        }
        for h in &p.hands {
            if !["hand_l", "hand_r", "foot_l", "foot_r", "head"].contains(&h.chain.as_str()) {
                return Err(format!("point '{}': hands[].chain must be hand_l, hand_r, foot_l, foot_r or head (not '{}')", p.id, h.chain));
            }
        }
        if !(p.radius > 0.0 && p.radius <= 20.0) {
            return Err(format!("point '{}': radius must be above 0 and at most 20 m", p.id));
        }
        Ok(p)
    }
}

/// A target's frame: its origin (site frame) and rotation. Points' coordinates are metres in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub o: Vec3,
    pub r: Quat,
}

impl Frame {
    pub fn point(&self, p: [f32; 3]) -> Vec3 {
        self.o + self.r * Vec3::from(p)
    }
    /// The horizontal direction of a compass yaw (degrees) in this frame.
    pub fn dir(&self, yaw_deg: f32) -> Vec3 {
        let y = yaw_deg.to_radians();
        (self.r * Vec3::new(y.sin(), 0.0, -y.cos())).with_y(0.0).normalize_or(Vec3::NEG_Z)
    }
    pub fn to_local(self, p: Vec3) -> Vec3 {
        self.r.inverse() * (p - self.o)
    }
}

/// The model yaw (radians, about +Y; 0 faces +Z) that faces horizontal direction `d`.
pub fn model_yaw(d: Vec3) -> f32 {
    d.x.atan2(d.z)
}

/// The horizontal direction a model yaw faces.
pub fn yaw_dir(yaw: f32) -> Vec3 {
    Vec3::new(yaw.sin(), 0.0, yaw.cos())
}

/// The difference `to - from` of two yaws, wrapped to -pi..pi.
pub fn yaw_diff(from: f32, to: f32) -> f32 {
    (to - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// Turn `from` towards `to` (model yaws, radians) by at most `max`.
pub fn turn(from: f32, to: f32, max: f32) -> f32 {
    let d = (to - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    from + d.clamp(-max, max)
}

fn words(s: &str) -> Vec<String> {
    s.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// What an entity offers by itself, from its name, tags, mesh file, data and placement rule: door, sit,
/// pickup or talk (None: nothing).
#[allow(clippy::too_many_arguments)]
pub fn classify(name: &str, tags: &[String], mesh: &str, data: &Value, rule: &str, dynamic: bool, mass: f32, humanoid: bool) -> Option<&'static str> {
    // (`"door": false`: looks like one, but nobody pushes it open, a lift's)
    if data.get("door") == Some(&Value::Bool(false)) {
        return None;
    }
    if data.get("door").is_some_and(|d| !d.is_null()) {
        return Some("door");
    }
    if data.get("seat").is_some_and(|d| !d.is_null()) {
        return Some("sit");
    }
    if data.get("pickup").is_some_and(|d| d.as_bool() != Some(false)) && !data.get("pickup").is_some_and(Value::is_null) {
        return Some("pickup");
    }
    let mut w = words(name);
    for t in tags {
        w.extend(words(t));
    }
    let file = mesh.rsplit(['/', '\\']).next().unwrap_or(mesh);
    w.extend(words(file.split('.').next().unwrap_or(file)));
    let has = |k: &[&str]| w.iter().any(|x| k.contains(&x.as_str()));
    if has(&["door", "doors", "gate"]) && !has(&["frame", "doorframe", "doorway"]) {
        return Some("door");
    }
    if rule == "chair" || has(&["chair", "bench", "stool", "sofa", "couch", "armchair", "seat", "pew", "settee"]) {
        return Some("sit");
    }
    if humanoid || has(&["npc", "civilian", "resident", "vendor", "guard", "police", "person"]) {
        return Some("talk");
    }
    if has(&["pickup", "item", "loot"]) || (dynamic && mass > 0.0 && mass <= 40.0) {
        return Some("pickup");
    }
    None
}

/// Height of the seat of a chair-like box (metres above its bottom) when the entity does not say.
pub fn seat_height(box_height: f32) -> f32 {
    if box_height <= 0.62 { box_height } else { 0.46 }
}

/// The points a door, seat, pickup or person offers by itself. `lo`/`hi` are the entity's box in its own frame,
/// in metres (scale applied); `data` its data (door: {hinge: left|right, open_angle}; seat: [x, y, z] or height).
pub fn auto_points(kind: &str, lo: Vec3, hi: Vec3, data: &Value) -> Vec<Point> {
    let c = (lo + hi) * 0.5;
    let size = hi - lo;
    match kind {
        "door" => {
            let hinge = door_hinge(data);
            // the handle is near the edge away from the hinge, 1 m above the bottom
            let hx = c.x - hinge * (size.x * 0.5 - 0.1).max(0.05);
            let hy = lo.y + 1.0f32.min(size.y * 0.5);
            let mut out = vec![];
            for (id, side) in [("door_front", -1.0f32), ("door_back", 1.0)] {
                let z = c.z + side * (size.z * 0.5 + 0.55);
                let mut p = Point::new(id, "door", Vec3::new(hx - hinge * 0.15, lo.y, z), if side < 0.0 { 180.0 } else { 0.0 });
                p.hands = vec![Hand { chain: "hand_r".into(), at: [hx, hy, c.z + side * (size.z * 0.5 + 0.03)] }];
                p.exit = Some([c.x, lo.y, c.z - side * (size.z * 0.5 + 0.9)]);
                p.radius = 1.6;
                out.push(p);
            }
            out
        }
        "sit" => {
            let seat = match data.get("seat") {
                Some(v) if v.is_array() => serde_json::from_value::<[f32; 3]>(v.clone()).map(Vec3::from).unwrap_or(Vec3::new(c.x, lo.y + seat_height(size.y), c.z)),
                Some(v) if v.is_number() => Vec3::new(c.x, lo.y + v.as_f64().unwrap_or(0.46) as f32, c.z + size.z * 0.08),
                _ => Vec3::new(c.x, lo.y + seat_height(size.y), c.z + size.z * 0.08),
            };
            // a bench seats several: one point every 0.7 m along it
            let n = ((size.x / 0.7).floor() as i32).clamp(1, 6);
            (0..n)
                .map(|i| {
                    let x = if n == 1 { seat.x } else { lo.x + size.x * (i as f32 + 0.5) / n as f32 };
                    let mut p = Point::new(if n == 1 { "seat".into() } else { format!("seat_{}", i + 1) }.as_str(), "sit", Vec3::new(x, lo.y, lo.z - 0.45), 0.0);
                    p.seat = Some([x, seat.y, seat.z]);
                    p
                })
                .collect()
        }
        "pickup" => {
            let mut p = Point::new("pickup", "pickup", Vec3::new(c.x, lo.y, lo.z - 0.45), 180.0);
            p.radius = 1.5;
            vec![p]
        }
        "talk" => {
            // a person (glTF humanoids face +Z) is talked to from in front, facing back towards them (-Z)
            let mut p = Point::new("talk", "talk", Vec3::new(0.0, 0.0, 1.2), 0.0);
            p.radius = 2.5;
            vec![p]
        }
        _ => vec![],
    }
}

/// -1: hinged on the door's local -X edge (data.door.hinge "left", the default); +1: on +X ("right").
pub fn door_hinge(data: &Value) -> f32 {
    match data.get("door").and_then(|d| d.get("hinge")).and_then(Value::as_str) {
        Some("right") => 1.0,
        _ => -1.0,
    }
}

/// Points of a vehicle's seats from `vehicle_seats` (its car frame: x right, y up, z back). The frame of a
/// vehicle target is its car frame, so the points are those numbers as they are.
pub fn vehicle_points(seats: &Value) -> Vec<Point> {
    let v3 = |v: &Value| -> Option<Vec3> { serde_json::from_value::<[f32; 3]>(v.clone()).ok().map(Vec3::from) };
    let mut out = vec![];
    for s in seats["seats"].as_array().into_iter().flatten() {
        let (Some(hip), Some(stand)) = (v3(&s["hip"]), v3(&s["stand"])) else { continue };
        let role = s["role"].as_str().unwrap_or("passenger");
        let idx = s["index"].as_u64().unwrap_or(out.len() as u64);
        // face the car: from where to stand towards the hip point; in the car frame forward is -z
        let d = (hip - stand).with_y(0.0).normalize_or(Vec3::X);
        let facing = d.x.atan2(-d.z).to_degrees();
        let mut p = Point::new(if role == "driver" { "driver".into() } else { format!("seat_{idx}") }.as_str(), "vehicle", stand, facing);
        p.seat = Some(hip.to_array());
        if let Some(w) = v3(&s["steering_wheel"]) {
            // hands at ten to two on a wheel about 19 cm in radius, which faces the driver (+z, back)
            p.hands.push(Hand { chain: "hand_l".into(), at: (w + Vec3::new(-0.17, 0.08, 0.0)).to_array() });
            p.hands.push(Hand { chain: "hand_r".into(), at: (w + Vec3::new(0.17, 0.08, 0.0)).to_array() });
        }
        if let Some(pd) = s.get("pedals").filter(|x| !x.is_null()) {
            if let Some(b) = v3(&pd["brake"]) {
                p.hands.push(Hand { chain: "foot_l".into(), at: b.to_array() });
            }
            if let Some(t) = v3(&pd["throttle"]) {
                p.hands.push(Hand { chain: "foot_r".into(), at: t.to_array() });
            }
        } else {
            for (k, chain) in [("left_foot", "foot_l"), ("right_foot", "foot_r")] {
                if let Some(f) = v3(&s[k]) {
                    p.hands.push(Hand { chain: chain.into(), at: f.to_array() });
                }
            }
        }
        p.exit = Some(stand.to_array());
        p.radius = 2.5;
        if role != "driver" {
            p.prompt = "{interact} Get in (passenger)".into();
        }
        out.push(p);
    }
    out
}

/// Which candidate the player means: within its radius of the approach point (or of the target when `near`
/// is given) and within `cone` degrees of the way the player faces, the nearest (angle adds a little).
/// Candidates are (approach point, target centre, radius), site frame.
pub fn best_point(me: Vec3, fwd: Vec3, cands: &[(Vec3, Vec3, f32)], cone: f32) -> Option<usize> {
    let fwd = fwd.with_y(0.0).normalize_or(Vec3::NEG_Z);
    let mut best: Option<(usize, f32)> = None;
    for (i, (approach, centre, radius)) in cands.iter().enumerate() {
        let d_app = (approach.with_y(0.0) - me.with_y(0.0)).length();
        let to = (centre.with_y(0.0) - me.with_y(0.0)).normalize_or_zero();
        let d_c = (centre.with_y(0.0) - me.with_y(0.0)).length();
        if d_app.min(d_c) > *radius || (centre.y - me.y).abs() > 2.5 {
            continue;
        }
        let angle = if to == Vec3::ZERO { 0.0 } else { fwd.dot(to).clamp(-1.0, 1.0).acos().to_degrees() };
        if cone > 0.0 && angle > cone && d_c > 0.6 {
            continue;
        }
        let score = d_app.min(d_c) + angle / 90.0;
        if best.is_none_or(|b| score < b.1) {
            best = Some((i, score));
        }
    }
    best.map(|b| b.0)
}

/// A door turned `angle` degrees about its hinge: (centre, compass yaw). The door is `width` metres wide,
/// closed at `centre` with compass yaw `yaw` (entity rotation[0]); `hinge` as [`door_hinge`].
pub fn door_pose(centre: Vec3, yaw: f32, width: f32, hinge: f32, angle: f32) -> (Vec3, f32) {
    let r0 = Quat::from_rotation_y(yaw.to_radians());
    let h = centre + r0 * Vec3::new(hinge * width * 0.5, 0.0, 0.0);
    let y1 = yaw + angle;
    let r1 = Quat::from_rotation_y(y1.to_radians());
    (h + r1 * Vec3::new(-hinge * width * 0.5, 0.0, 0.0), y1)
}

/// The sign of the opening angle that swings a door away from someone standing on its `side` (-1: the
/// door's -Z, front; +1: back): the door is pushed, never pulled into the person.
pub fn push_sign(side: f32, hinge: f32) -> f32 {
    // a positive turn about +Y swings +X towards -Z and -X towards +Z; the free edge is at -hinge * x and
    // must move to the far side (-side)
    -side * hinge
}

/// Does the segment `a`-`b` (horizontal, x and z) cross the box `lo`..`hi`?
fn crosses(a: Vec3, b: Vec3, lo: Vec3, hi: Vec3) -> bool {
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for (s, d, l, h) in [(a.x, b.x - a.x, lo.x, hi.x), (a.z, b.z - a.z, lo.z, hi.z)] {
        if d.abs() < 1e-6 {
            if s < l || s > h {
                return false;
            }
        } else {
            let (mut u, mut v) = ((l - s) / d, (h - s) / d);
            if u > v {
                std::mem::swap(&mut u, &mut v);
            }
            t0 = t0.max(u);
            t1 = t1.min(v);
            if t0 > t1 {
                return false;
            }
        }
    }
    true
}

/// Walking from `from` to `to` (both in a thing's own frame) straight through the thing's box `lo`..`hi`: the
/// corner of the box, `margin` metres out, to walk to first. None when the way is clear.
pub fn detour(from: Vec3, to: Vec3, lo: Vec3, hi: Vec3, margin: f32) -> Option<Vec3> {
    if !crosses(from, to, lo, hi) {
        return None;
    }
    let (l, h) = (lo - Vec3::splat(margin), hi + Vec3::splat(margin));
    [Vec3::new(l.x, 0.0, l.z), Vec3::new(h.x, 0.0, l.z), Vec3::new(l.x, 0.0, h.z), Vec3::new(h.x, 0.0, h.z)]
        .into_iter()
        .map(|c| c.with_y(from.y))
        .filter(|c| c.distance(from) > 0.2 && !crosses(from, *c, lo, hi))
        .min_by(|a, b| (a.distance(from) + a.distance(to)).total_cmp(&(b.distance(from) + b.distance(to))))
}

/// A low obstacle in the way: where it starts and ends (metres ahead) and how high it is above the feet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obstacle {
    pub start: f32,
    pub end: f32,
    pub height: f32,
}

impl Obstacle {
    /// "step_over" (knee high) or "vault" (up to hip high).
    pub fn kind(&self) -> &'static str {
        if self.height <= 0.55 { "step_over" } else { "vault" }
    }
}

/// An obstacle to step over or vault from a height profile ahead of the character: `(metres ahead, height of
/// the top above the feet)`, in order. It must start within `reach`, rise 0.25..1.1 m, be at most 1.2 m deep,
/// and the ground beyond must be back near the feet's height (not a step up onto a ledge).
pub fn detect_obstacle(profile: &[(f32, f32)], reach: f32) -> Option<Obstacle> {
    let start = profile.iter().position(|(d, h)| *d <= reach && *h > 0.25)?;
    if profile[start].1 > 1.1 {
        return None;
    }
    let mut top = 0.0f32;
    for (d, h) in &profile[start..] {
        if *h < 0.15 {
            if *d - profile[start].0 > 1.2 {
                return None;
            }
            return (0.25..=1.1).contains(&top).then_some(Obstacle { start: profile[start].0, end: *d, height: top });
        }
        top = top.max(*h);
        if top > 1.1 {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn things_are_recognised_by_name_tags_data_and_rule() {
        let c = |name: &str, tags: &[&str], data: Value, rule: &str, dynamic: bool, mass: f32| {
            let tags: Vec<String> = tags.iter().map(|s| s.to_string()).collect();
            classify(name, &tags, "cube", &data, rule, dynamic, mass, false)
        };
        assert_eq!(c("front door", &[], json!({}), "generic", false, 0.0), Some("door"));
        assert_eq!(c("x", &[], json!({"door": {"hinge": "right"}}), "generic", false, 0.0), Some("door"));
        assert_eq!(c("doorframe", &[], json!({}), "generic", false, 0.0), None);
        assert_eq!(c("indoor plant", &[], json!({}), "generic", false, 0.0), None);
        assert_eq!(c("Chair_02", &[], json!({}), "chair", false, 0.0), Some("sit"));
        assert_eq!(c("park bench", &[], json!({}), "generic", false, 0.0), Some("sit"));
        assert_eq!(c("crate", &[], json!({}), "generic", true, 12.0), Some("pickup"));
        assert_eq!(c("boulder", &[], json!({}), "generic", true, 900.0), None);
        assert_eq!(c("bob", &["npc"], json!({}), "generic", false, 0.0), Some("talk"));
        assert_eq!(classify("x", &[], "models/Xbot.glb", &json!({}), "generic", false, 0.0, true), Some("talk"));
    }

    #[test]
    fn walking_round_a_bench_to_its_front() {
        let (lo, hi) = (Vec3::new(-0.8, 0.0, -0.25), Vec3::new(0.8, 0.45, 0.25));
        // from behind the bench (+Z) to its front (-Z): round a corner
        let c = detour(Vec3::new(0.2, 0.0, 3.0), Vec3::new(-0.4, 0.0, -0.7), lo, hi, 0.4).unwrap();
        assert!(c.x.abs() > 1.1 && c.z > 0.6, "{c:?}");
        // from the corner on, the way is clear
        // from that corner, on to the front corner on the same side, then straight to the point
        let c2 = detour(c, Vec3::new(-0.4, 0.0, -0.7), lo, hi, 0.4).unwrap();
        assert!((c2.x - c.x).abs() < 1e-4 && c2.z < -0.6, "{c2:?}");
        assert_eq!(detour(c2, Vec3::new(-0.4, 0.0, -0.7), lo, hi, 0.4), None);
        // from in front, straight there
        assert_eq!(detour(Vec3::new(0.0, 0.0, -3.0), Vec3::new(-0.4, 0.0, -0.7), lo, hi, 0.4), None);
    }

    #[test]
    fn a_chair_is_sat_on_from_the_front_facing_away_from_it() {
        // a chair 0.5 x 0.9 x 0.5 m, front -Z
        let pts = auto_points("sit", Vec3::new(-0.25, -0.45, -0.25), Vec3::new(0.25, 0.45, 0.25), &json!({}));
        assert_eq!(pts.len(), 1);
        let p = &pts[0];
        assert!(p.approach[2] < -0.25, "stand in front: {:?}", p.approach);
        assert_eq!(p.facing, 0.0, "face the chair's front (-Z), back to the seat");
        let seat = p.seat.unwrap();
        assert!((seat[1] - (-0.45 + 0.46)).abs() < 1e-4, "seat 0.46 m above the floor: {seat:?}");
        let f = Frame { o: Vec3::new(10.0, 0.45, 5.0), r: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2) };
        // turned 90 degrees (yaw 90 in rotation_quat terms turns -Z to -X)
        let d = f.dir(p.facing);
        assert!((d - Vec3::NEG_X).length() < 1e-4, "{d:?}");
        // a bench 2 m long seats two
        let bench = auto_points("sit", Vec3::new(-1.0, -0.2, -0.2), Vec3::new(1.0, 0.2, 0.2), &json!({}));
        assert_eq!(bench.len(), 2);
        assert!((bench[0].seat.unwrap()[1] - 0.2).abs() < 1e-4, "a low bench's seat is its top");
    }

    #[test]
    fn door_points_put_the_hand_on_the_handle_on_both_sides() {
        let (lo, hi) = (Vec3::new(-0.45, -1.05, -0.025), Vec3::new(0.45, 1.05, 0.025));
        let pts = auto_points("door", lo, hi, &json!({"door": {"hinge": "left"}}));
        assert_eq!(pts.len(), 2);
        for p in &pts {
            let h = p.hands[0].at;
            assert!(h[0] > 0.2, "handle on the side away from a left hinge: {h:?}");
            assert!((h[1] - (-0.05)).abs() < 1e-4, "1 m above the bottom: {h:?}");
            let side = p.approach[2].signum();
            assert_eq!(h[2].signum(), side, "the handle on the person's side");
            assert_eq!(p.exit.unwrap()[2].signum(), -side, "walk through to the other side");
        }
        let right = auto_points("door", lo, hi, &json!({"door": {"hinge": "right"}}));
        assert!(right[0].hands[0].at[0] < -0.2);
    }

    #[test]
    fn a_door_turns_about_its_hinge_away_from_the_person() {
        let (c, w) = (Vec3::new(5.0, 1.0, 2.0), 1.0);
        for hinge in [-1.0f32, 1.0] {
            let hinge_pt = c + Vec3::new(hinge * w * 0.5, 0.0, 0.0);
            for side in [-1.0f32, 1.0] {
                let a = 90.0 * push_sign(side, hinge);
                let (p, yaw) = door_pose(c, 0.0, w, hinge, a);
                // the hinge stays put
                let h2 = p + Quat::from_rotation_y(yaw.to_radians()) * Vec3::new(hinge * w * 0.5, 0.0, 0.0);
                assert!((h2 - hinge_pt).length() < 1e-4, "hinge moved: {h2:?}");
                // the door now lies on the far side
                assert!((p.z - c.z) * side < -0.4, "hinge {hinge}, person on {side}: door centre {p:?}");
            }
        }
    }

    #[test]
    fn the_player_means_the_nearest_point_in_front() {
        let me = Vec3::ZERO;
        let fwd = Vec3::NEG_Z;
        let cands = vec![
            (Vec3::new(0.0, 0.0, -1.0), Vec3::new(0.0, 0.0, -1.5), 1.8), // ahead
            (Vec3::new(0.0, 0.0, 0.8), Vec3::new(0.0, 0.0, 1.2), 1.8),   // behind, nearer
            (Vec3::new(0.5, 0.0, -1.4), Vec3::new(0.8, 0.0, -1.8), 1.8), // ahead, further, a bit to the side
            (Vec3::new(0.0, 0.0, -6.0), Vec3::new(0.0, 0.0, -6.5), 1.8), // too far
        ];
        assert_eq!(best_point(me, fwd, &cands, 70.0), Some(0));
        assert_eq!(best_point(me, Vec3::Z, &cands, 70.0), Some(1), "turning round picks the one behind");
        assert_eq!(best_point(me, Vec3::X, &cands[3..], 70.0), None);
        assert_eq!(best_point(Vec3::new(0.0, 0.0, -5.0), fwd, &cands, 70.0), Some(3));
    }

    #[test]
    fn vehicle_seats_become_points_with_hands_on_the_wheel_and_feet_on_the_pedals() {
        let seats = json!({"seats": [
            {"index": 0, "role": "driver", "hip": [-0.37, 0.55, 0.2], "stand": [-1.45, 0.0, 0.1], "steering_wheel": [-0.37, 0.9, -0.25],
             "pedals": {"clutch": [-0.5, 0.25, -0.75], "brake": [-0.37, 0.25, -0.78], "throttle": [-0.22, 0.25, -0.78]}, "left_foot": [-0.45, 0.2, -0.7], "right_foot": [-0.25, 0.2, -0.7]},
            {"index": 1, "role": "passenger", "hip": [0.37, 0.55, 0.2], "stand": [1.45, 0.0, 0.1], "left_foot": [0.3, 0.2, -0.7], "right_foot": [0.45, 0.2, -0.7]}
        ]});
        let pts = vehicle_points(&seats);
        assert_eq!(pts.len(), 2);
        let d = &pts[0];
        assert_eq!(d.id, "driver");
        assert_eq!(d.seat, Some([-0.37, 0.55, 0.2]));
        let chains: Vec<&str> = d.hands.iter().map(|h| h.chain.as_str()).collect();
        assert_eq!(chains, ["hand_l", "hand_r", "foot_l", "foot_r"]);
        assert!(d.hands[0].at[0] < d.hands[1].at[0], "left hand left of the right one");
        assert_eq!(d.hands[3].at, [-0.22, 0.25, -0.78], "right foot on the throttle");
        // the driver (on the left, x < 0) faces +x, towards the car: compass yaw 90 in the car frame
        assert!((d.facing - 90.0).abs() < 6.0, "{}", d.facing);
        let f = Frame { o: Vec3::new(100.0, 40.0, 0.0), r: Quat::IDENTITY };
        assert!((f.dir(d.facing) - Vec3::X).length() < 0.15);
        assert!((pts[1].facing + 90.0).abs() < 6.0, "passenger faces -x: {}", pts[1].facing);
        assert_eq!(pts[1].hands.len(), 2, "a passenger's feet rest on the floor");
        // world placement through a turned car frame
        let car = Frame { o: Vec3::new(10.0, 2.0, 3.0), r: Quat::from_rotation_y(1.0) };
        let hip = car.point(d.seat.unwrap());
        assert!((car.to_local(hip) - Vec3::from(d.seat.unwrap())).length() < 1e-4);
    }

    #[test]
    fn low_obstacles_are_stepped_over_or_vaulted_walls_are_not() {
        let prof = |hs: &[f32]| -> Vec<(f32, f32)> { hs.iter().enumerate().map(|(i, h)| (0.2 * (i + 1) as f32, *h)).collect() };
        let log = detect_obstacle(&prof(&[0.0, 0.0, 0.4, 0.4, 0.0, 0.0]), 1.0).unwrap();
        assert_eq!(log.kind(), "step_over");
        assert!((log.start - 0.6).abs() < 1e-4 && (log.end - 1.0).abs() < 1e-4 && (log.height - 0.4).abs() < 1e-4);
        let fence = detect_obstacle(&prof(&[0.0, 0.9, 0.9, 0.0]), 1.0).unwrap();
        assert_eq!(fence.kind(), "vault");
        assert!(detect_obstacle(&prof(&[0.0, 1.8, 1.8, 0.0]), 1.0).is_none(), "a wall");
        assert!(detect_obstacle(&prof(&[0.0, 0.4, 0.4, 0.4, 0.4, 0.4, 0.4, 0.4, 0.4]), 1.0).is_none(), "a ledge to climb, not to step over");
        assert!(detect_obstacle(&prof(&[0.0, 0.1, 0.12, 0.0]), 1.0).is_none(), "a kerb is walked over");
        assert!(detect_obstacle(&prof(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0]), 1.0).is_none(), "too far ahead yet");
    }

    #[test]
    fn explicit_points_parse_and_are_checked() {
        let p = Point::parse(&json!({"id": "lever", "kind": "use", "approach": [0, 0, -0.8], "hands": [{"chain": "hand_r", "at": [0, 1.1, -0.2]}], "anim": "pull_lever"})).unwrap();
        assert_eq!(p.prompt_text(), "{interact} Use");
        assert!(Point::parse(&json!({"id": "x", "kind": "use", "hands": [{"chain": "tail", "at": [0, 0, 0]}]})).is_err());
        assert!(Point::parse(&json!({"id": "x", "kind": "use", "colour": 1})).is_err());
        assert!((turn(3.0, -3.0, 0.1) - 3.1).abs() < 1e-4, "turns the short way round");
    }
}
