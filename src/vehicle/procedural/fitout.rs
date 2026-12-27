//! Inside the cabin: floor, seats, dashboard, steering wheel, door linings.

use super::coach::{mix, ring, Coach};
use super::piece::*;
use super::sheet::grid;
use glam::{DMat3, DVec3};

/// Hip points of the front row: along the car and up, and how far apart the rows are.
pub struct Room {
    pub front: f64,
    pub hip: f64,
    pub rows: Vec<f64>,
    pub floor: f64,
}

pub fn room(c: &Coach) -> Room {
    // (low cars seat people low: the top of a tall driver's head is level with the top of the side window)
    let l = &c.l;
    let floor = l.floor + 0.05;
    match c.kind {
        "van" => Room { front: -0.72, hip: floor + 0.62, rows: vec![-0.72], floor: floor + 0.22 },
        "hatch" => Room { front: 0.18, hip: floor + 0.225, rows: vec![0.18, 0.98], floor },
        "pickup" => Room { front: -0.08, hip: floor + 0.32, rows: vec![-0.08, 0.66], floor: floor + 0.1 },
        "classic" => Room { front: 0.12, hip: floor + 0.30, rows: vec![0.12, 0.90], floor },
        "suv" => Room { front: 0.18, hip: floor + 0.31, rows: vec![0.18, 1.02], floor },
        _ => Room { front: 0.22, hip: floor + 0.20, rows: vec![0.22, 1.08], floor },
    }
}

/// The whole cabin (both sides).
pub fn cabin(c: &Coach, on: &[&'static str]) -> Piece {
    let l = &c.l;
    let r = room(c);
    let mut p = Piece::new("interior", on);
    p.plain = c.coarse >= 1.5;
    let id = DMat3::IDENTITY;
    // floor and the sides' linings
    let (y0, y1) = (l.cowl - 0.05, l.tail + if c.van { 0.6f64.min(l.hl - l.tail - 0.08) } else { -0.05 });
    let u = grid(-1.0, 1.0, 0.25);
    let vs = grid(0.0, 1.0, if p.plain { 0.25 } else { 0.1 });
    p.sheet(&u, &vs, DVec3::Z, CARPET, |u, v| DVec3::new(u * (l.half_width(mix(y0, y1, v)) - 0.12), mix(y0, y1, v), r.floor + 0.06 * (1.0 - (u.abs() * 5.0).min(1.0)) * f64::from(!c.van)));
    for s in [1.0, -1.0] {
        p.sheet(&grid(0.0, 1.0, if p.plain { 0.15 } else { 0.06 }), if p.plain { &[0.0, 0.5, 0.62, 1.0][..] } else { &[0.0, 0.35, 0.5, 0.62, 0.7, 0.85, 1.0] }, DVec3::X * -s, LEATHER, |u, v| {
            let y = mix(y0, y1.min(l.hl - 0.3), u);
            // (an armrest bulges at two thirds)
            let arm = 0.05 * (-((v - 0.6) / 0.09).powi(2)).exp() * f64::from(!c.van);
            let q = c.inside(y, mix(r.floor - 0.02, l.belt - 0.01, v), mix(0.10, 0.075, v) + arm);
            DVec3::new(q.x * s, q.y, mix(r.floor - 0.02, l.belt - 0.012, v))
        });
    }
    // dashboard: a deep shelf under the screen, falling away to the knees
    let yd = l.cowl;
    let dash = [(-0.03, l.belt + 0.0), (0.12, l.belt + 0.028), (0.30, l.belt + 0.022), (0.40, l.belt - 0.01), (0.43, l.belt - 0.07), (0.40, l.belt - 0.17), (0.34, l.belt - 0.30), (0.20, l.belt - 0.42)];
    let shift = if c.van { 0.0 } else { 0.1 };
    let rows: Vec<f64> = (0..dash.len()).map(|i| i as f64).collect();
    let on_dash = |u: f64, v: f64| {
        let i = (v.max(0.0) as usize).min(dash.len() - 2);
        let t = v - i as f64;
        let (y, z) = (mix(dash[i].0, dash[i + 1].0, t), mix(dash[i].1, dash[i + 1].1, t));
        let w = c.inside(yd + 0.2, l.belt - 0.05, 0.08).x;
        DVec3::new(u * w, yd + y + shift - 0.05 * u * u, z.max(r.floor + 0.02))
    };
    p.sheet_by(&grid(-1.0, 1.0, 0.125), &rows, |q| q - DVec3::new(q.x, yd + 0.1, l.belt - 0.25), DASH, on_dash);
    let dx = l.hw * 0.42;
    // the binnacle, the screen in the middle, vents
    p.lump(DVec3::new(dx, yd + 0.30 + shift, l.belt + 0.035), DVec3::new(0.17, 0.10, 0.055), id, 0.55, 6, DASH, |q| q);
    let face = DMat3::from_rotation_x(-0.35);
    p.lump(DVec3::new(dx, yd + 0.385 + shift, l.belt + 0.025), DVec3::new(0.145, 0.012, 0.042), face, 0.3, 4, GLOSS, |q| q);
    if !c.van {
        p.lump(DVec3::new(0.0, yd + 0.41 + shift, l.belt + 0.04), DVec3::new(0.13, 0.01, 0.072), face, 0.15, 4, GLOSS, |q| q);
        // console between the seats
        p.lump(DVec3::new(0.0, r.front + 0.0, r.floor + 0.14), DVec3::new(0.10, 0.5, 0.15), id, 0.25, 5, DASH, |q| DVec3::new(q.x, q.y, q.z - 0.10 * (-q.y / 0.5).max(0.0) * f64::from(q.z > 0.0)));
        p.lump(DVec3::new(0.0, r.front + 0.24, r.floor + 0.30), DVec3::new(0.085, 0.17, 0.03), id, 0.45, 4, LEATHER, |q| q);
        p.bar(&[DVec3::new(0.0, r.front - 0.22, r.floor + 0.2), DVec3::new(0.0, r.front - 0.2, r.floor + 0.33)], 0.008, 6, CHROME);
        p.lump(DVec3::new(0.0, r.front - 0.198, r.floor + 0.35), DVec3::new(0.022, 0.026, 0.035), id, 0.8, 4, LEATHER, |q| q);
    }
    for x in [-0.72, -0.12, 0.12, 0.72] {
        p.lump(DVec3::new(x * l.hw / 0.9, yd + 0.415 + shift - 0.04 * f64::from(x.abs() > 0.5), l.belt - 0.045), DVec3::new(0.055, 0.02, 0.028), id, 0.4, 3, GLOSS, |q| q);
    }
    // seats
    {
        for (i, &y) in r.rows.iter().enumerate() {
            if i == 0 {
                for s in [1.0, -1.0] {
                    seat(&mut p, DVec3::new(s * l.hw * 0.42, y, r.hip), 0.26, if c.classic() { LEATHER } else { FABRIC }, !c.classic());
                }
            } else {
                bench(&mut p, DVec3::new(0.0, y, r.hip + 0.03), l.hw - 0.2, !c.classic());
            }
        }
        if c.van {
            // the wall behind the driver
            p.sheet(&u, &grid(0.0, 1.0, 0.2), -DVec3::Y, LEATHER, |u, v| {
                let z = mix(r.floor, l.top - 0.1, v);
                DVec3::new(u * mix(l.hw - 0.08, l.hw - l.tumble - 0.05, ((z - l.belt) / (l.top - l.belt)).max(0.0)), c.doors()[1] + 0.06, z)
            });
        } else {
            // the shelf behind the rear seat
            p.sheet(&u, &[0.0, 0.5, 1.0], DVec3::Z, CARPET, |u, v| DVec3::new(u * (l.hw - 0.14), mix(r.rows[1] + 0.27, l.tail + 0.02, v), l.belt - 0.015));
        }
    }
    // the mirror, sun visors
    {
        let y = l.roof_f + 0.0;
        p.lump(DVec3::new(0.0, y, l.top - 0.13), DVec3::new(0.115, 0.018, 0.032), DMat3::from_rotation_z(0.12), 0.5, 4, GLOSS, |q| q);
        for s in [1.0, -1.0] {
            p.lump(DVec3::new(s * 0.36, y + 0.09, l.top - 0.085), DVec3::new(0.19, 0.075, 0.009), DMat3::from_rotation_x(0.12), 0.3, 3, LINER, |q| q);
        }
    }
    p
}

/// The steering wheel of a car.
pub fn car_wheel(c: &Coach, on: &[&'static str]) -> Piece {
    steering_wheel(steering(c), if c.van { 0.75 } else { 0.42 }, on, c.coarse >= 1.5)
}

/// A steering wheel about `w`, tipped back by `tip`: a piece of its own, since it turns.
pub(crate) fn steering_wheel(w: DVec3, tip: f64, on: &[&'static str], plain: bool) -> Piece {
    let mut piece = Piece::new("steering wheel", on);
    piece.plain = plain;
    let p = &mut piece;
    let axis = DVec3::new(0.0, tip.cos(), tip.sin());
    ring(p, w, axis, 0.182, 0.0145, if plain { 12 } else { 28 }, LEATHER);
    p.lump(w - axis * 0.02, DVec3::new(0.07, 0.03, 0.06), DMat3::from_rotation_x(-tip + 0.0), 0.7, 5, DASH, |q| q);
    let up = axis.cross(DVec3::X);
    for d in [DVec3::X, -DVec3::X, up * if up.z > 0.0 { -1.0 } else { 1.0 }] {
        p.bar(&[w - axis * 0.02 + d * 0.05, w + d * 0.178], 0.013, 6, DASH);
    }
    p.bar(&[w - axis * 0.02, w - axis * 0.3], 0.035, 8, DASH);
    piece.turns = Some((w, axis));
    piece
}

/// The steering wheel's middle.
pub fn steering(c: &Coach) -> DVec3 {
    let l = &c.l;
    let r = room(c);
    let dx = l.hw * 0.42;
    if c.van { DVec3::new(dx, r.front - 0.42, r.hip + 0.22) } else { DVec3::new(dx, r.front - 0.46, r.hip + if matches!(c.kind, "sedan" | "hatch" | "estate") { 0.30 } else { 0.27 }) }
}

/// A seat by its hip point.
pub(crate) fn seat(p: &mut Piece, h: DVec3, w: f64, m: Mat, head: bool) {
    let id = DMat3::IDENTITY;
    // cushion with raised edges
    p.lump(h + DVec3::new(0.0, -0.17, -0.10), DVec3::new(w, 0.27, 0.085), DMat3::from_rotation_x(-0.12), 0.42, 7, m, |q| DVec3::new(q.x, q.y, q.z + if q.z > 0.0 { 0.03 * (q.x / w).powi(4) } else { 0.0 }));
    // back, leaning
    let lean = DMat3::from_rotation_x(-0.36);
    let c = h + DVec3::new(0.0, 0.17, 0.23);
    p.lump(c, DVec3::new(w, 0.075, 0.33), lean, 0.42, 8, m, |q| {
        let t = q.z / 0.33;
        DVec3::new(q.x * (1.0 - 0.16 * t.max(0.0).powi(2)), q.y - if q.y < 0.0 { 0.03 * (q.x / w).powi(4) } else { 0.0 } - 0.018 * (1.0 - (t + 0.35).powi(2)), q.z)
    });
    if head {
        let top = c + lean * DVec3::new(0.0, 0.0, 0.42);
        p.lump(top, DVec3::new(0.135, 0.05, 0.085), lean, 0.6, 6, m, |q| q);
        for x in [-0.06, 0.06] {
            p.bar(&[top + DVec3::X * x - lean * DVec3::Z * 0.13, top + DVec3::X * x - lean * DVec3::Z * 0.05], 0.006, 5, CHROME);
        }
        p.lump(h + DVec3::new(0.0, -0.1, -0.21), DVec3::new(w * 0.85, 0.2, 0.05), id, 0.3, 3, DASH, |q| q);
    }
}

/// The rear seat across the car.
fn bench(p: &mut Piece, h: DVec3, w: f64, heads: bool) {
    p.lump(h + DVec3::new(0.0, -0.19, -0.10), DVec3::new(w, 0.27, 0.085), DMat3::from_rotation_x(-0.10), 0.3, 9, FABRIC, |q| q);
    let lean = DMat3::from_rotation_x(-0.42);
    let c = h + DVec3::new(0.0, 0.16, 0.22);
    p.lump(c, DVec3::new(w * 0.97, 0.075, 0.31), lean, 0.3, 9, FABRIC, |q| q);
    for x in if heads { &[-0.42, 0.42][..] } else { &[] } {
        p.lump(c + lean * DVec3::new(0.0, 0.0, 0.36) + DVec3::X * *x, DVec3::new(0.13, 0.045, 0.065), lean, 0.6, 5, FABRIC, |q| q);
    }
}
