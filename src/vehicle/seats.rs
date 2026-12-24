//! Seats and the ways in: for each seat the hip point, head, feet, pedals and steering wheel (driver), and
//! its door: hinge, handle, the place to stand outside and an approach point clear of the door's swing.
//!
//! Every position is first worked out in BeamNG vehicle space (x left, y back, z up) at rest and is handed
//! out in the car frame (x right, y up, z back; origin at the reference node; the frame the drawn mesh uses)
//! and, by the caller, in the world. What a mod gives is used where it exists, and the rest falls back on the
//! body's size, so every vehicle gets a full, sane set:
//!
//! | what | from the mod | fallback |
//! | --- | --- | --- |
//! | seats | node groups named `*seat*` (clustered, one per seat) | rows from the wheelbase and track |
//! | driver side | the steering wheel prop, else a `driver` interior camera | left-hand drive |
//! | steering wheel | the `steering` prop's mesh centre | 0.5 m ahead of and 0.3 m above the driver's hip |
//! | pedals | `throttle` / `brake` / `clutch` prop meshes | 0.85 m ahead of the hip, on the floor |
//! | doors | node groups named `*door*` (not glass or panels), per side | the body side beside the seat |
//! | handle | a mesh named `*handle*` on that side | 0.1 m from the door's back edge, 0.95 m up |

use super::def::VehicleDef;
use super::tuning::{to_car, Bounds};
use glam::DVec3;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Door {
    /// "left" or "right" (of the car, as the driver sits)
    pub side: &'static str,
    /// the hinge line's middle, front edge (doors here are taken as front-hinged)
    pub hinge: DVec3,
    pub handle: DVec3,
    /// the door's back edge at handle height, and the closed door's outer surface
    pub rear_edge: DVec3,
    pub length: f64,
    pub height: f64,
    /// hinge axis (vertical) and the angle a person needs it open, degrees
    pub open_angle_deg: f64,
    pub source: &'static str,
}

#[derive(Clone, Debug)]
pub struct Pedals {
    pub clutch: DVec3,
    pub brake: DVec3,
    pub throttle: DVec3,
    pub source: &'static str,
}

#[derive(Clone, Debug)]
pub struct Seat {
    pub index: usize,
    /// "driver" or "passenger"
    pub role: &'static str,
    /// 0 front, 1 second row...
    pub row: usize,
    /// "left", "right" or "centre"
    pub side: &'static str,
    /// the hip (H) point: where the pelvis sits
    pub hip: DVec3,
    pub head: DVec3,
    pub left_foot: DVec3,
    pub right_foot: DVec3,
    pub steering_wheel: Option<DVec3>,
    pub pedals: Option<Pedals>,
    /// index into `Layout::doors`
    pub door: Option<usize>,
    /// where to stand outside, facing the car, to get in (on the ground)
    pub stand: DVec3,
    /// a point further out and behind the door, clear of its swing, to walk to first
    pub approach: DVec3,
    pub source: &'static str,
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub seats: Vec<Seat>,
    pub doors: Vec<Door>,
    /// "left" or "right": the side the driver sits
    pub driver_side: &'static str,
    /// lowest point of the tyres (vehicle space z)
    pub ground_z: f64,
    pub notes: Vec<String>,
}

fn side_name(x_left: f64) -> &'static str {
    if x_left > 0.05 { "left" } else if x_left < -0.05 { "right" } else { "centre" }
}

fn bbox(pts: &[DVec3]) -> (DVec3, DVec3) {
    let mut lo = DVec3::splat(f64::MAX);
    let mut hi = DVec3::splat(f64::MIN);
    for p in pts {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    (lo, hi)
}

/// Group node sets whose centres are within `reach` of each other.
fn clusters(groups: Vec<(String, Vec<DVec3>)>, reach: f64) -> Vec<(Vec<String>, Vec<DVec3>)> {
    let mut out: Vec<(Vec<String>, Vec<DVec3>)> = vec![];
    for (name, pts) in groups {
        if pts.is_empty() {
            continue;
        }
        let c = pts.iter().sum::<DVec3>() / pts.len() as f64;
        match out.iter_mut().find(|o| (o.1.iter().sum::<DVec3>() / o.1.len() as f64).distance(c) < reach) {
            Some(o) => {
                o.0.push(name);
                o.1.extend(pts);
            }
            None => out.push((vec![name], pts)),
        }
    }
    out
}

/// Seats, doors and entry points. `meshes`: the centre (vehicle space, at rest) of every drawn mesh by name,
/// for the steering wheel, pedals and handles.
pub fn layout(d: &VehicleDef, meshes: &HashMap<String, DVec3>) -> Layout {
    let b = Bounds::of(d);
    let mut notes = vec![];
    let ground_z = d.nodes.iter().filter(|n| n.tire).map(|n| n.pos.z).fold(f64::MAX, f64::min);
    let ground_z = if ground_z == f64::MAX { b.min.z - 0.05 } else { ground_z };
    let height = (b.max.z - ground_z).max(0.8);
    let axles = super::tuning::axles(d);
    let (fy, ry) = match (axles.first(), axles.last()) {
        (Some(f), Some(r)) if axles.len() > 1 => (f.y, r.y),
        _ => (b.min.y + b.size().y * 0.2, b.max.y - b.size().y * 0.2),
    };
    let wb = (ry - fy).max(0.8);
    // node groups by name
    let mut by_group: HashMap<&str, Vec<DVec3>> = HashMap::new();
    for n in d.nodes.iter().filter(|n| n.wheel.is_none()) {
        for g in &n.groups {
            by_group.entry(g.as_str()).or_default().push(n.pos);
        }
    }
    let inside = |p: DVec3| p.x >= b.min.x - 0.05 && p.x <= b.max.x + 0.05 && p.y >= b.min.y && p.y <= b.max.y && p.z >= b.min.z - 0.05 && p.z <= b.max.z;
    // the steering wheel and driver side
    let steer_prop = d.props.iter().find(|p| p.func == "steering");
    let steering = steer_prop.and_then(|p| meshes.get(&p.mesh).copied()).filter(|p| inside(*p));
    let cam = d.cameras_internal.iter().find(|c| c.0 == "driver").map(|c| c.1);
    let driver_x_sign = match (steering, cam) {
        (Some(s), _) if s.x.abs() > 0.1 => s.x.signum(),
        (_, Some(c)) if c.x.abs() > 0.1 => c.x.signum(),
        _ => {
            notes.push("driver side not found (no steering wheel prop or driver camera): left-hand drive assumed".into());
            1.0
        }
    };
    // seats from node groups
    let mut groups: Vec<(String, Vec<DVec3>)> = by_group.iter().filter(|(g, _)| { let l = g.to_lowercase(); l.contains("seat") && !l.contains("belt") }).map(|(g, p)| (g.to_string(), p.clone())).collect();
    groups.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hips: Vec<(DVec3, &'static str)> = vec![];
    for (names, pts) in clusters(groups, 0.4) {
        let (lo, hi) = bbox(&pts);
        let size = hi - lo;
        let c = (lo + hi) * 0.5;
        if !inside(c) || size.max_element() > 1.6 || pts.len() < 3 {
            notes.push(format!("seat group {} ignored (outside the body or too big)", names.join("+")));
            continue;
        }
        // the cushion's back half, a little above the lowest seat nodes
        let hip = DVec3::new(c.x, lo.y + size.y * 0.6, lo.z + (size.z * 0.35).clamp(0.05, 0.3));
        hips.push((hip, "seat nodes"));
    }
    if hips.is_empty() {
        // two (or one) per row, from the wheelbase and track
        let half = (b.size().x * 0.21).clamp(0.25, 0.5);
        let z = ground_z + (height * 0.36).clamp(0.35, 1.0);
        let y0 = fy + wb * 0.5;
        let narrow = b.size().x < 1.2;
        let rows = if wb > 2.4 && height > 1.15 && b.size().y > 3.9 { 2 } else { 1 };
        for r in 0..rows {
            let y = y0 + r as f64 * 0.82;
            if narrow {
                hips.push((DVec3::new(b.center().x, y, z), "fallback (body size)"));
            } else {
                hips.push((DVec3::new(b.center().x + half, y, z), "fallback (body size)"));
                hips.push((DVec3::new(b.center().x - half, y, z), "fallback (body size)"));
            }
        }
        notes.push("no seat node groups: seats placed from the wheelbase and track".into());
    }
    // rows by y
    hips.sort_by(|a, b| a.0.y.partial_cmp(&b.0.y).unwrap_or(std::cmp::Ordering::Equal).then(b.0.x.partial_cmp(&a.0.x).unwrap_or(std::cmp::Ordering::Equal)));
    let mut rows: Vec<f64> = vec![];
    for (h, _) in &hips {
        if !rows.iter().any(|y| (y - h.y).abs() < 0.35) {
            rows.push(h.y);
        }
    }
    let row_of = |y: f64| rows.iter().position(|r| (r - y).abs() < 0.35).unwrap_or(0);
    // the driver: front row, on the steering side (nearest the wheel when there is one)
    let driver = hips
        .iter()
        .enumerate()
        .filter(|(_, h)| row_of(h.0.y) == 0)
        .min_by(|a, bb| {
            let score = |p: DVec3| match steering { Some(s) => (p.x - s.x).abs(), None => -(p.x * driver_x_sign) };
            score(a.1.0).partial_cmp(&score(bb.1.0)).unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|x| x.0);
    // doors
    let mut dgroups: Vec<(String, Vec<DVec3>)> = by_group.iter().filter(|(g, _)| { let l = g.to_lowercase(); l.contains("door") && !l.contains("glass") && !l.contains("panel") && !l.contains("handle") && !l.contains("tailgate") && !l.contains("trunk") }).map(|(g, p)| (g.to_string(), p.clone())).collect();
    dgroups.sort_by(|a, b| a.0.cmp(&b.0));
    let mut doors: Vec<Door> = vec![];
    for (_, pts) in clusters(dgroups, 0.5) {
        let (lo, hi) = bbox(&pts);
        let c = (lo + hi) * 0.5;
        let size = hi - lo;
        if size.y < 0.4 || size.y > 2.0 || (c.x - b.center().x).abs() < b.size().x * 0.2 {
            continue;
        }
        let s = (c.x - b.center().x).signum();
        let outer = if s > 0.0 { hi.x } else { lo.x };
        let hz = (ground_z + 0.95).clamp(lo.z + 0.1, (hi.z - 0.1).max(lo.z + 0.1));
        let mut handle = DVec3::new(outer, hi.y - 0.1, hz);
        let mut src = "door nodes";
        if let Some(h) = meshes.iter().filter(|(n, p)| n.to_lowercase().contains("handle") && (p.x - b.center().x).signum() == s && p.y > lo.y - 0.1 && p.y < hi.y + 0.1 && !n.to_lowercase().contains("int")).map(|x| *x.1).next() {
            handle = h;
            src = "door nodes and handle mesh";
        }
        doors.push(Door { side: side_name(s), hinge: DVec3::new(outer, lo.y, (lo.z + hi.z) * 0.5), handle, rear_edge: DVec3::new(outer, hi.y, hz), length: size.y, height: size.z, open_angle_deg: 65.0, source: src });
    }
    doors.sort_by(|a, b| a.hinge.y.partial_cmp(&b.hinge.y).unwrap_or(std::cmp::Ordering::Equal));
    let mut seats = vec![];
    for (i, (hip, src)) in hips.iter().enumerate() {
        let hip = *hip;
        let row = row_of(hip.y);
        let is_driver = Some(i) == driver;
        let s = if (hip.x - b.center().x).abs() < 0.12 { 0.0 } else { (hip.x - b.center().x).signum() };
        let head = DVec3::new(hip.x, hip.y + 0.12, (hip.z + 0.66).min(b.max.z - 0.08));
        let floor = (hip.z - 0.3).max(ground_z + 0.12);
        let pedals = is_driver.then(|| {
            let find = |f: &str| d.props.iter().find(|p| p.func == f).and_then(|p| meshes.get(&p.mesh).copied()).filter(|p| inside(*p) && p.distance(hip) < 1.4);
            let fb = DVec3::new(hip.x, hip.y - 0.85, floor);
            match (find("brake"), find("throttle"), find("clutch")) {
                (Some(br), th, cl) => Pedals { brake: br, throttle: th.unwrap_or(br - DVec3::new(0.15, 0.0, 0.0)), clutch: cl.unwrap_or(br + DVec3::new(0.17, 0.0, 0.0)), source: "pedal props" },
                (None, Some(th), cl) => Pedals { brake: th + DVec3::new(0.15, 0.0, 0.0), throttle: th, clutch: cl.unwrap_or(th + DVec3::new(0.32, 0.0, 0.0)), source: "pedal props" },
                // clutch left, brake in the middle, throttle right (+x is left)
                _ => Pedals { clutch: fb + DVec3::new(0.17, 0.0, 0.0), brake: fb, throttle: fb - DVec3::new(0.14, 0.0, 0.0), source: "fallback (hip point)" },
            }
        });
        let (left_foot, right_foot) = match &pedals {
            Some(p) => (p.clutch, p.throttle),
            None => (DVec3::new(hip.x + 0.1, hip.y - 0.62, floor), DVec3::new(hip.x - 0.1, hip.y - 0.62, floor)),
        };
        let steering_wheel = is_driver.then(|| steering.filter(|s| s.distance(hip) < 1.2).unwrap_or(DVec3::new(hip.x, hip.y - 0.5, hip.z + 0.3)));
        // the door on this side whose span is nearest the seat
        let side_s = if s == 0.0 { driver_x_sign } else { s };
        let door = doors
            .iter()
            .enumerate()
            .filter(|(_, dr)| (dr.hinge.x - b.center().x).signum() == side_s)
            .min_by(|a, bb| {
                let dist = |dr: &Door| if hip.y < dr.hinge.y { dr.hinge.y - hip.y } else if hip.y > dr.rear_edge.y { hip.y - dr.rear_edge.y } else { 0.0 };
                dist(a.1).partial_cmp(&dist(bb.1)).unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|x| x.0);
        let outer = door.map(|di| doors[di].hinge.x).unwrap_or(if side_s > 0.0 { b.max.x } else { b.min.x });
        let rear = door.map(|di| doors[di].rear_edge.y).unwrap_or(hip.y + 0.25);
        let stand = DVec3::new(outer + side_s * 0.55, hip.y - 0.05, ground_z);
        let approach = DVec3::new(outer + side_s * 1.2, rear + 0.45, ground_z);
        seats.push(Seat {
            index: i,
            role: if is_driver { "driver" } else { "passenger" },
            row,
            side: side_name(s),
            hip,
            head,
            left_foot,
            right_foot,
            steering_wheel,
            pedals,
            door,
            stand,
            approach,
            source: src,
        });
    }
    if doors.is_empty() {
        notes.push("no door node groups: stand points are beside the body".into());
    }
    Layout { seats, doors, driver_side: side_name(driver_x_sign), ground_z, notes }
}

/// The layout with every point in the car frame (x right, y up, z back; origin at the reference node).
pub fn car_frame(l: &Layout, refp: DVec3) -> serde_json::Value {
    let c = |p: DVec3| {
        let q = to_car(p, refp);
        [(q.x * 1000.0).round() / 1000.0, (q.y * 1000.0).round() / 1000.0, (q.z * 1000.0).round() / 1000.0]
    };
    let side_car = |s: &str| s.to_string();
    serde_json::json!({
        "driver_side": l.driver_side,
        "ground_y": ((l.ground_z - refp.z) * 1000.0).round() / 1000.0,
        "seats": l.seats.iter().map(|s| serde_json::json!({
            "index": s.index, "role": s.role, "row": s.row, "side": side_car(s.side),
            "hip": c(s.hip), "head": c(s.head), "left_foot": c(s.left_foot), "right_foot": c(s.right_foot),
            "steering_wheel": s.steering_wheel.map(c),
            "pedals": s.pedals.as_ref().map(|p| serde_json::json!({"clutch": c(p.clutch), "brake": c(p.brake), "throttle": c(p.throttle), "source": p.source})),
            "door": s.door, "stand": c(s.stand), "approach": c(s.approach), "source": s.source,
        })).collect::<Vec<_>>(),
        "doors": l.doors.iter().enumerate().map(|(i, d)| serde_json::json!({
            "index": i, "side": d.side, "hinge": c(d.hinge), "handle": c(d.handle), "rear_edge": c(d.rear_edge),
            "length": (d.length * 1000.0).round() / 1000.0, "height": (d.height * 1000.0).round() / 1000.0, "open_angle_deg": d.open_angle_deg,
            "swing": if d.side == "left" { "outward, hinge at the front: turns about +y by +open_angle (counter-clockwise seen from above)" } else { "outward, hinge at the front: turns about +y by -open_angle (clockwise seen from above)" },
            "source": d.source,
        })).collect::<Vec<_>>(),
        "notes": l.notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vehicle::def::*;

    fn node(p: DVec3, groups: &[&str], tire: bool) -> NodeDef {
        NodeDef { id: format!("n{:.2}_{:.2}_{:.2}", p.x, p.y, p.z), pos: p, mass: 5.0, friction: 1.0, sliding_friction: 0.8, collision: true, self_collision: false, static_collision: true, groups: groups.iter().map(|s| s.to_string()).collect(), tire, wheel: if tire { Some(0) } else { None } }
    }

    /// A 4.4 x 1.75 x 1.4 m box car with tyre nodes at the four corners and nothing else.
    fn box_car() -> VehicleDef {
        let mut d = VehicleDef::default();
        for x in [-0.875, 0.875] {
            for y in [-2.2, -1.0, 0.0, 1.0, 2.2] {
                for z in [0.25, 0.8, 1.4] {
                    d.nodes.push(node(DVec3::new(x, y, z), &["body"], false));
                }
            }
        }
        for (x, y) in [(0.75, -1.35), (-0.75, -1.35), (0.75, 1.35), (-0.75, 1.35)] {
            d.nodes.push(node(DVec3::new(x, y, 0.0), &[], true));
        }
        d
    }

    #[test]
    fn fallback_seats_are_sane() {
        let d = box_car();
        let l = layout(&d, &HashMap::new());
        assert_eq!(l.seats.len(), 4, "two rows of two in a saloon-sized box");
        assert_eq!(l.seats.iter().filter(|s| s.role == "driver").count(), 1);
        let drv = l.seats.iter().find(|s| s.role == "driver").unwrap();
        assert_eq!(drv.side, "left", "left-hand drive by default");
        assert_eq!(drv.row, 0);
        for s in &l.seats {
            assert!(s.hip.z > l.ground_z + 0.3 && s.hip.z < 1.0, "hip height {:?}", s.hip);
            assert!(s.head.z > s.hip.z + 0.4 && s.head.z < 1.4, "head under the roof {:?}", s.head);
            assert!(s.hip.x.abs() < 0.875 && s.hip.y.abs() < 2.2, "inside the body {:?}", s.hip);
            // stand point outside the body on its own side, on the ground
            assert!(s.stand.x.abs() > 0.875 + 0.3 && s.stand.x.signum() == s.hip.x.signum(), "{:?}", s.stand);
            assert_eq!(s.stand.z, l.ground_z);
            assert!(s.approach.x.abs() > s.stand.x.abs());
        }
        let p = drv.pedals.as_ref().unwrap();
        assert!(p.clutch.x > p.brake.x && p.brake.x > p.throttle.x, "clutch, brake, throttle from left to right");
        assert!(p.brake.y < drv.hip.y - 0.5, "pedals ahead of the hip");
        let sw = drv.steering_wheel.unwrap();
        assert!(sw.y < drv.hip.y && sw.z > drv.hip.z);
        // symmetric
        let front: Vec<&Seat> = l.seats.iter().filter(|s| s.row == 0).collect();
        assert!((front[0].hip.x + front[1].hip.x).abs() < 1e-9);
        // car frame: driver on the left is negative x (x right)
        let j = car_frame(&l, DVec3::ZERO);
        let dj = j["seats"].as_array().unwrap().iter().find(|s| s["role"] == "driver").unwrap();
        assert!(dj["hip"][0].as_f64().unwrap() < 0.0);
    }

    #[test]
    fn seat_and_door_groups_are_used() {
        let mut d = box_car();
        // right-hand drive: a seat group on the right (x < 0) with a steering wheel in front of it
        for (x, g) in [(-0.4, "car_seat_FR"), (0.4, "car_seat_FL")] {
            for dx in [-0.2, 0.2] {
                for (y, z) in [(-0.1, 0.3), (0.35, 0.3), (0.4, 1.0)] {
                    d.nodes.push(node(DVec3::new(x + dx, y, z), &[g], false));
                }
            }
        }
        for (x, g) in [(-0.88, "car_door_R"), (0.88, "car_door_L")] {
            for y in [-0.9, 0.3] {
                for z in [0.3, 1.1] {
                    d.nodes.push(node(DVec3::new(x, y, z), &[g], false));
                }
            }
        }
        d.props.push(PropDef { func: "steering".into(), mesh: "wheel".into(), id_ref: 0, id_x: 1, id_y: 2, base_rotation: DVec3::ZERO, rotation: DVec3::Z, translation: DVec3::ZERO, base_translation: DVec3::ZERO, min: -1000.0, max: 1000.0, offset: 0.0, multiplier: 1.0, data: serde_json::Value::Null });
        let meshes: HashMap<String, DVec3> = [("wheel".to_string(), DVec3::new(-0.4, -0.45, 0.85))].into_iter().collect();
        let l = layout(&d, &meshes);
        assert_eq!(l.driver_side, "right");
        assert_eq!(l.seats.len(), 2);
        let drv = l.seats.iter().find(|s| s.role == "driver").unwrap();
        assert!(drv.hip.x < 0.0);
        assert_eq!(drv.source, "seat nodes");
        assert_eq!(drv.steering_wheel, Some(DVec3::new(-0.4, -0.45, 0.85)));
        assert_eq!(l.doors.len(), 2);
        let door = &l.doors[drv.door.unwrap()];
        assert_eq!(door.side, "right");
        assert!(door.hinge.y < door.handle.y, "front-hinged: handle at the back");
    }
}
