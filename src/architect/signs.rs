//! The signs inside public buildings: a plate beside every door, the name of the house and a directory in the entrance
//! hall, exit signs over the ways out. They say what the plan says, in letters of their time (`lettering`), so nobody
//! has to write them; an agent changes them by naming the building (`name`, or the lore book).

use super::floorplan::{BuildingPlan, Level, Room};
use super::geom::Axis;
use super::furniture::{bright, era_index, plain, v3, wood};
use super::kit::{Kb, Mat};
use super::lettering::{face_for, write, Align, Text};
use crate::treegen::Mesh;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// All the signs of one storey.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SignSpec {
    pub era: String,
    pub region: String,
    pub year: i32,
    pub seed: u64,
    /// The box they are drawn in: width, height, depth of the storey.
    pub size: [f32; 3],
    pub signs: Vec<Sign>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Sign {
    /// door | name | directory | exit
    pub kind: String,
    pub text: Vec<String>,
    /// Middle of the sign on the wall face, from the corner of the storey.
    pub at: [f32; 3],
    /// Which way it faces.
    pub yaw: f32,
    pub w: f32,
}

/// The faces of a room's walls: (axis along the wall, its place, from, to, normal into the room).
fn faces(r: [f32; 4]) -> [(Axis, f32, f32, f32, f32); 4] {
    [(Axis::X, r[1], r[0], r[2], 1.0), (Axis::X, r[3], r[0], r[2], -1.0), (Axis::Z, r[0], r[1], r[3], 1.0), (Axis::Z, r[2], r[1], r[3], -1.0)]
}

fn spot(axis: Axis, at: f32, n: f32, c: f32, y: f32) -> ([f32; 3], f32) {
    let r = |v: f32| (v * 1000.0).round() / 1000.0;
    let (p, dir) = if axis == Axis::X { (v3(c, y, at), Vec2::new(0.0, n)) } else { (v3(at, y, c), Vec2::new(n, 0.0)) };
    (p.to_array().map(r), r(dir.x.atan2(dir.y)))
}

/// Stretches of a wall face that are free between two heights.
fn free(l: &Level, room: &Room, f: (Axis, f32, f32, f32, f32), y0: f32, y1: f32) -> Vec<(f32, f32)> {
    let (axis, at, lo, hi, _) = f;
    let mut cut: Vec<(f32, f32)> = vec![];
    for d in l.doors.iter().filter(|d| d.axis == axis && (d.at - at).abs() < 0.5 && y0 < d.height + 0.1) {
        cut.push((d.centre - d.width * 0.5 - 0.12, d.centre + d.width * 0.5 + 0.12));
    }
    for w in l.windows.iter().filter(|w| w.axis == axis && (w.at - at).abs() < 0.6 && y0 < w.head + 0.1 && y1 > w.sill - 0.1) {
        cut.push((w.centre - w.width * 0.5 - 0.12, w.centre + w.width * 0.5 + 0.12));
    }
    for i in l.items.iter().filter(|i| i.room == room.id && i.kind != "light") {
        let (a, b, near) = match axis {
            Axis::X => (i.rect[0], i.rect[2], (i.rect[1] - at).abs().min((i.rect[3] - at).abs())),
            Axis::Z => (i.rect[1], i.rect[3], (i.rect[0] - at).abs().min((i.rect[2] - at).abs())),
        };
        let (top, foot) = if i.mount_height > 0.0 { (i.mount_height + i.height * 0.5, i.mount_height - i.height * 0.5) } else { (i.height, 0.0) };
        if near < 0.5 && y0 < top && y1 > foot {
            cut.push((a - 0.05, b + 0.05));
        }
    }
    cut.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut out, mut x) = (vec![], lo + 0.1);
    for (a, b) in cut.into_iter().chain(std::iter::once((hi - 0.1, hi))) {
        if a - x > 0.1 {
            out.push((x, a));
        }
        x = x.max(b);
    }
    out
}

fn is_hall(kind: &str) -> bool {
    kind.ends_with("lobby") || matches!(kind, "post_hall" | "prison_gate" | "gate_hall" | "corridor" | "landing" | "waiting" | "custody_hall" | "cell_hall" | "filter_hall")
}

/// Everything that is written on one storey of a building.
pub fn of_level(p: &BuildingPlan, li: usize, l: &Level, era: &str, ceiling: &dyn Fn(&Room) -> f32) -> Vec<Sign> {
    let e = era_index(era);
    let mut out = vec![];
    let find = |id: &str| l.rooms.iter().find(|r| r.id == id);
    let mut number = (li as u32 + 1) * 100;
    let mut done: Vec<&str> = vec![];
    for d in l.doors.iter().filter(|d| !d.open) {
        if d.b == "outside" || d.a == "outside" {
            let Some(r) = find(if d.a == "outside" { &d.b } else { &d.a }) else { continue };
            if e >= 5 && d.kind != "garage" {
                if let Some(f) = faces(r.rect).into_iter().filter(|f| f.0 == d.axis).min_by(|a, b| (a.1 - d.at).abs().total_cmp(&(b.1 - d.at).abs())) {
                    let y = (d.height + 0.24).min(ceiling(r) - 0.14);
                    if y > d.height + 0.1 {
                        let (at, yaw) = spot(f.0, f.1, f.4, d.centre, y);
                        out.push(Sign { kind: "exit".into(), text: vec!["EXIT".into()], at, yaw, w: 0.42 });
                    }
                }
            }
            continue;
        }
        let (Some(a), Some(b)) = (find(&d.a), find(&d.b)) else { continue };
        // the plate names the room behind the door and hangs on the side people come from
        let (room, hall) = match (is_hall(&a.kind), is_hall(&b.kind)) {
            (false, true) => (a, b),
            (true, false) => (b, a),
            (true, true) if a.kind == "corridor" => (b, a),
            (true, true) => (a, b),
            _ if d.swing_into == a.id => (a, b),
            _ => (b, a),
        };
        if room.kind == "corridor" || done.contains(&room.id.as_str()) {
            continue;
        }
        let Some(f) = faces(hall.rect).into_iter().filter(|f| f.0 == d.axis).min_by(|a, b| (a.1 - d.at).abs().total_cmp(&(b.1 - d.at).abs())) else { continue };
        let w = if e >= 5 { 0.3 } else { 0.42 };
        let gaps = free(l, hall, f, 1.35, 1.65);
        let best = gaps.iter().filter(|g| g.1 - g.0 > w).map(|g| d.centre.clamp(g.0 + w * 0.5, g.1 - w * 0.5)).min_by(|a, b| (a - d.centre).abs().total_cmp(&(b - d.centre).abs()));
        let Some(c) = best.filter(|c| (c - d.centre).abs() < d.width * 0.5 + 0.9) else { continue };
        done.push(&room.id);
        number += 1;
        let label = room.label.split(" (").next().unwrap_or_default().to_string();
        let mut text = vec![label];
        if e >= 5 && !matches!(room.kind.as_str(), "stair" | "lift") {
            text.push(number.to_string());
        }
        let (at, yaw) = spot(f.0, f.1, f.4, c, 1.52);
        out.push(Sign { kind: "door".into(), text, at, yaw, w });
    }
    let Some(hall) = l.rooms.iter().filter(|r| r.kind.ends_with("lobby") || matches!(r.kind.as_str(), "post_hall" | "prison_gate")).max_by(|a, b| a.r.area().total_cmp(&b.r.area())) else { return out };
    if li > 0 {
        return out;
    }
    // the name of the house, high on the longest free wall
    let h = ceiling(hall);
    let y = (h - 0.55).clamp(2.35, 3.4);
    let widest = |y0: f32, y1: f32| {
        faces(hall.rect).into_iter().flat_map(|f| free(l, hall, f, y0, y1).into_iter().map(move |g| (f, g))).max_by(|a, b| (a.1 .1 - a.1 .0).total_cmp(&(b.1 .1 - b.1 .0)))
    };
    if !p.name.is_empty() {
        if let Some((f, g)) = widest(y - 0.2, y + 0.3).filter(|(_, g)| g.1 - g.0 > 1.6) {
            let (at, yaw) = spot(f.0, f.1, f.4, (g.0 + g.1) * 0.5, y);
            out.push(Sign { kind: "name".into(), text: vec![p.name.clone()], at, yaw, w: (g.1 - g.0 - 0.3).min(7.0) });
        }
    }
    // the directory: what is on which floor
    let mut text = vec![];
    for (i, lv) in p.levels.iter().enumerate() {
        let mut depts: Vec<&str> = vec![];
        for r in lv.rooms.iter().filter(|r| r.zone != "secure") {
            if !r.dept.is_empty() && !depts.contains(&r.dept.as_str()) {
                depts.push(&r.dept);
            }
        }
        for (j, d) in depts.iter().take(5).enumerate() {
            text.push(format!("{}\t{d}", if j == 0 { if i == 0 { "G".to_string() } else { i.to_string() } } else { String::new() }));
        }
    }
    text.truncate(14);
    if text.len() > 1 {
        if let Some((f, g)) = widest(0.95, 2.0).filter(|(_, g)| g.1 - g.0 > 1.0) {
            let (at, yaw) = spot(f.0, f.1, f.4, (g.0 + g.1) * 0.5, 1.5);
            out.push(Sign { kind: "directory".into(), text, at, yaw, w: 0.86 });
        }
    }
    out
}

pub fn mesh(s: &SignSpec) -> Mesh {
    let e = era_index(&s.era);
    let mut k = Kb::default();
    let face = face_for(s.year, &s.region, "official", s.seed);
    let way = face_for(s.year, &s.region, "wayfinding", s.seed);
    let color = [[0.1, 0.2, 0.36], [0.13, 0.32, 0.3], [0.36, 0.12, 0.14], [0.2, 0.21, 0.24]][(s.seed % 4) as usize];
    let (dark, gilt, pale) = (plain(color, 0.45), bright([0.82, 0.62, 0.3], 0.3), plain([0.94, 0.94, 0.93], 0.5));
    let steel = bright([0.74, 0.75, 0.77], 0.35);
    for q in &s.signs {
        let mut o = Kb::default();
        let hw = q.w * 0.5;
        let mut line = |t: &str, x: f32, y: f32, z: f32, h: f32, w: f32, a: Align, f, d: f32, m: &Mat| {
            write(&mut o, v3(x, y, z), Vec3::X, Vec3::Y, &Text::new(t, f, h).fit(w).align(a).raised(d), m);
        };
        let first = q.text.first().map_or("", |t| t.as_str());
        match q.kind.as_str() {
            "exit" => {
                line(first, 0.0, -0.045, 0.036, 0.09, 0.32, Align::Centre, way, 0.0, &pale);
                o.bx([-hw * 0.95, -0.09, 0.0], [hw * 0.95, 0.09, 0.034], &plain(if s.region.contains("america") { [0.62, 0.07, 0.05] } else { [0.05, 0.42, 0.22] }, 0.4));
            }
            "name" => {
                let h = if e < 5 { 0.26 } else { 0.24 };
                line(first, 0.0, -h * 0.5, 0.012, h, q.w, Align::Centre, face, 0.03, &if e < 5 { gilt } else { steel });
            }
            "directory" => {
                let n = q.text.len() as f32;
                let h = 0.24 + n * 0.062;
                let (back, ink) = if e < 5 { (wood([0.3, 0.19, 0.12]), gilt) } else { (dark, pale) };
                line("Directory", -hw + 0.07, h * 0.5 - 0.115, 0.018, 0.05, q.w - 0.14, Align::Left, face, 0.0, &ink);
                for (i, t) in q.text.iter().enumerate() {
                    let y = h * 0.5 - 0.215 - i as f32 * 0.062;
                    let (a, b) = t.split_once('\t').unwrap_or(("", t));
                    line(a, -hw + 0.07, y, 0.018, 0.034, 0.1, Align::Left, way, 0.0, &ink);
                    line(b, -hw + 0.17, y, 0.018, 0.03, q.w - 0.24, Align::Left, way, 0.0, &ink);
                }
                o.bx([-hw, -h * 0.5, 0.0], [hw, h * 0.5, 0.016], &back);
                o.bx([-hw + 0.07, h * 0.5 - 0.145, 0.016], [hw - 0.07, h * 0.5 - 0.141, 0.018], &ink);
            }
            _ if e < 5 => {
                // a varnished board with gilt letters
                line(first, 0.0, -0.018, 0.017, 0.036, q.w - 0.05, Align::Centre, face, 0.0, &gilt);
                o.soft([-hw, -0.055, 0.0], [hw, 0.055, 0.015], 0.006, &wood([0.24, 0.15, 0.1]));
            }
            _ => {
                let number = q.text.get(1);
                line(first, -hw + 0.02, -0.066, 0.01, 0.021, q.w - 0.04, Align::Left, way, 0.0, &plain([0.07, 0.07, 0.08], 0.5));
                if let Some(t) = number {
                    line(t, -hw + 0.02, 0.022, 0.01, 0.042, q.w - 0.04, Align::Left, way, 0.0, &pale);
                }
                o.bx([-hw, -0.1, 0.0], [hw, 0.0, 0.008], &if e >= 6 { steel } else { pale });
                o.bx([-hw, 0.0, 0.0], [hw, 0.1, 0.008], &dark);
            }
        }
        k.place(&o, Vec3::from(q.at), q.yaw);
    }
    k.m
}
