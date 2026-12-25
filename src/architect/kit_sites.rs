//! Buildings of ports and airports that no town has, and the name on the front of any building that was given one.

use super::kit::{Kb, KitSpec, Mat, M_CONCRETE, M_GLASS, M_GLOW, M_PLASTER, M_STONE};
use super::lettering::{self, Text};
use super::sitekit::{bar, bx, loft, paint, rail, steel, tube, v, DARK, GREY, RED, WHITE};
use glam::Vec3;
use std::f32::consts::TAU;

/// Draw the forms this file knows; false for all others.
pub fn building(k: &mut Kb, s: &KitSpec) -> bool {
    match s.form.as_str() {
        "control_tower" => control_tower(k, s),
        "pier" => pier(k, s),
        "harbour_office" => harbour_office(k, s),
        _ => return false,
    }
    true
}

fn ring(r: f32, y: f32, n: usize) -> Vec<Vec3> {
    (0..n).map(|i| { let a = (i as f32 + 0.5) / n as f32 * TAU; v(a.cos() * r, y, a.sin() * r) }).collect()
}

/// A shaft with a glass cab that leans outwards, so that the sky does not mirror in it.
fn control_tower(k: &mut Kb, s: &KitSpec) {
    let h = s.floors as f32 * s.floor_h;
    let w = s.w.min(s.d);
    let tall = h > 24.0;
    let r = w * 0.5;
    let conc = if s.wall == "render" { Mat::new(M_PLASTER, [0.86, 0.85, 0.8]) } else { Mat::new(M_CONCRETE, [0.74, 0.73, 0.7]) };
    let glass = Mat { layer: 3, ..Mat::new(M_GLASS, [0.22, 0.34, 0.36]) };
    let n = 12;
    let shaft = if tall { r * 0.52 } else { r * 0.78 };
    let cab = r.max(3.6);
    let y = h - 5.2;
    tube(k, v(0.0, -s.plinth, 0.0), v(0.0, 0.3, 0.0), r * 1.05, r * 1.05, n, &conc);
    if tall {
        tube(k, v(0.0, 0.0, 0.0), v(0.0, 4.0, 0.0), r, r, n, &conc);
    }
    loft(k, &[ring(shaft * 1.12, 0.0, n), ring(shaft, y * 0.4, n), ring(shaft, y - 3.4, n), ring(cab * 0.92, y - 1.0, n), ring(cab * 0.92, y, n)], |_, _| conc, true);
    // a stair window up the back
    for i in 0..((y - 5.0) / 4.0) as i32 {
        bx(k, v(0.0, 4.0 + i as f32 * 4.0, shaft * 1.02), v(0.8, 1.8, 0.5), &paint(DARK));
    }
    tube(k, v(0.0, y, 0.0), v(0.0, y + 0.3, 0.0), cab * 1.22, cab * 1.22, n, &conc);
    rail(k, &(0..=n).map(|i| { let a = (i as f32 + 0.5) / n as f32 * TAU; v(a.cos() * cab * 1.18, y + 0.3, a.sin() * cab * 1.18) }).collect::<Vec<_>>(), &steel(GREY));
    loft(k, &[ring(cab * 0.86, y + 0.3, n), ring(cab * 0.88, y + 1.1, n)], |_, _| conc, false);
    loft(k, &[ring(cab * 0.88, y + 1.1, n), ring(cab * 1.04, y + 3.7, n)], |_, _| glass, false);
    for i in 0..n {
        let a = (i as f32 + 0.5) / n as f32 * TAU;
        bar(k, v(a.cos() * cab * 0.89, y + 1.1, a.sin() * cab * 0.89), v(a.cos() * cab * 1.05, y + 3.7, a.sin() * cab * 1.05), 0.12, &paint(WHITE));
    }
    tube(k, v(0.0, y + 3.7, 0.0), v(0.0, y + 4.2, 0.0), cab * 1.12, cab * 1.08, n, &paint(WHITE));
    // the desks and lamps seen inside, aerials on the roof
    tube(k, v(0.0, y + 0.35, 0.0), v(0.0, y + 1.3, 0.0), cab * 0.55, cab * 0.6, n, &paint([0.2, 0.22, 0.25]));
    for (x, z, q) in [(0.5, 0.3, 4.5), (-0.4, 0.5, 6.0), (0.0, -0.4, 3.4)] {
        bar(k, v(x * cab, y + 4.2, z * cab), v(x * cab, y + 4.2 + q, z * cab), 0.09, &paint(WHITE));
    }
    tube(k, v(0.0, y + 4.2, 0.0), v(0.0, y + 5.0, 0.0), 0.7, 0.6, 12, &paint(RED));
    bx(k, v(0.0, y + 5.2, 0.0), v(0.4, 0.3, 0.4), &Mat::new(M_GLOW, [1.0, 0.1, 0.05]).layer(64 + 63));
    bx(k, v(0.0, 1.15, -(if tall { r } else { shaft * 1.1 }) - 0.02), v(1.3, 2.3, 0.25), &paint([0.2, 0.28, 0.36]));
}

/// A long hall on the apron: a solid ground floor for the baggage and crews, glass above for the passengers.
fn pier(k: &mut Kb, s: &KitSpec) {
    let (hw, hd) = (s.w * 0.5, s.d * 0.5);
    let g = s.floor_h.min(4.6);
    let h = s.floors as f32 * s.floor_h;
    let white = paint([0.86, 0.87, 0.88]);
    let glass = Mat { layer: 3, ..Mat::new(M_GLASS, [0.3, 0.42, 0.46]) };
    let conc = Mat::new(M_CONCRETE, [0.66, 0.66, 0.64]);
    bx(k, v(0.0, (g - s.plinth) * 0.5, 0.0), v(s.w - 1.6, g + s.plinth, s.d - 0.8), &conc);
    bx(k, v(0.0, g + 0.15, 0.0), v(s.w, 0.5, s.d), &white);
    bx(k, v(0.0, (g + h) * 0.5 + 0.1, 0.0), v(s.w - 0.5, h - g - 0.4, s.d - 0.5), &glass);
    let n = (s.d / 6.0).round().max(1.0) as i32;
    for i in 0..=n {
        let z = -hd + 0.2 + (s.d - 0.4) * i as f32 / n as f32;
        for x in [-1.0f32, 1.0] {
            bx(k, v(x * (hw - 0.2), (g + h) * 0.5, z), v(0.3, h - g, 0.22), &white);
            if i < n {
                // baggage doors and windows of the crew rooms below
                let zz = z + (s.d - 0.4) / n as f32 * 0.5;
                if (i + (x > 0.0) as i32) % 3 == 0 { bx(k, v(x * (hw - 0.78), 1.75, zz), v(0.08, 3.5, 4.0), &steel([0.45, 0.48, 0.5]).layer(1)) } else { bx(k, v(x * (hw - 0.78), 2.2, zz), v(0.06, 1.0, 2.2), &paint(DARK)) }
            }
        }
    }
    for y in [g + 1.2, g + 2.7] {
        if y < h - 0.4 {
            for x in [-1.0f32, 1.0] {
                bx(k, v(x * (hw - 0.22), y, 0.0), v(0.1, 0.08, s.d - 0.5), &white);
            }
        }
    }
    // a gently vaulted roof
    let m = 8;
    let y = |t: f32| h - 0.2 + (1.0 - (t * 2.0 - 1.0).powi(2)) * 1.6;
    for i in 0..m {
        let (a, b) = (i as f32 / m as f32, (i + 1) as f32 / m as f32);
        let (xa, xb) = ((a * 2.0 - 1.0) * (hw + 0.8), (b * 2.0 - 1.0) * (hw + 0.8));
        let (p, q) = (v(xa, y(a), 0.0), v(xb, y(b), 0.0));
        let up = v(p.y - q.y, q.x - p.x, 0.0).normalize();
        let z = Vec3::Z * (hd + 0.6);
        let l = p.distance(q);
        let mt = steel([0.8, 0.81, 0.82]);
        k.quad_uv([p - z, q - z, q + z, p + z], [[a * s.w, 0.0], [a * s.w + l, 0.0], [a * s.w + l, s.d], [a * s.w, s.d]], up, &mt, [1.0; 4]);
        k.quad_uv([p - z - up * 0.25, q - z - up * 0.25, q + z - up * 0.25, p + z - up * 0.25], [[0.0, 0.0], [l, 0.0], [l, s.d], [0.0, s.d]], -up, &white, [0.7; 4]);
        for e in [-1.0f32, 1.0] {
            k.quad_uv([p + z * e, q + z * e, q + z * e - up * 0.25, p + z * e - up * 0.25], [[0.0, 0.0], [l, 0.0], [l, 0.2], [0.0, 0.2]], Vec3::Z * e, &white, [1.0; 4]);
            let hz = e * (hd - 0.24);
            k.quad_uv([v(xa.clamp(-hw, hw), h - 0.4, hz), v(xb.clamp(-hw, hw), h - 0.4, hz), v(xb.clamp(-hw, hw), y(b) - 0.2, hz), v(xa.clamp(-hw, hw), y(a) - 0.2, hz)], [[xa, 0.0], [xb, 0.0], [xb, 2.0], [xa, 2.0]], Vec3::Z * e, &glass, [1.0; 4]);
        }
    }
    for x in [-1.0f32, 1.0] {
        bx(k, v(x * (hw + 0.8), h - 0.3, 0.0), v(0.12, 0.35, s.d + 1.2), &white);
    }
}

/// The house of the harbour master: a block with a lookout and a signal mast on the roof.
fn harbour_office(k: &mut Kb, s: &KitSpec) {
    let h = s.floors as f32 * s.floor_h;
    let old = matches!(s.wall.as_str(), "stone" | "ashlar" | "brick" | "rubble");
    let wall = match s.wall.as_str() { "brick" => Mat::new(super::kit::M_BRICK, [0.5, 0.29, 0.21]), "stone" | "ashlar" | "rubble" => Mat::new(M_STONE, [0.62, 0.59, 0.52]), _ => Mat::new(M_PLASTER, [0.85, 0.84, 0.8]) };
    let trim = if old { Mat::new(M_STONE, [0.72, 0.7, 0.64]).layer(2) } else { paint(WHITE) };
    bx(k, v(0.0, (h - s.plinth) * 0.5, 0.0), v(s.w, h + s.plinth, s.d), &wall);
    let glass = Mat::new(M_GLASS, [0.35, 0.42, 0.45]);
    let mut win = |k: &mut Kb, c: Vec3, t: Vec3, n: Vec3, i: u32| {
        k.obox(c, [t, Vec3::Y, n], v(0.75, 0.95, 0.06), &trim);
        k.obox(c + n * 0.03, [t, Vec3::Y, n], v(0.6, 0.8, 0.06), &Mat { layer: 4 + i % 40, ..glass });
        k.obox(c + n * 0.1 - Vec3::Y * 1.0, [t, Vec3::Y, n], v(0.85, 0.07, 0.14), &trim);
        k.obox(c + n * 0.1, [t, Vec3::Y, n], v(0.03, 0.8, 0.02), &trim);
    };
    let mut id = 0;
    for f in 0..s.floors {
        let y = (f as f32 + 0.55) * s.floor_h;
        for (n, wide, off) in [(-Vec3::Z, s.w, s.d), (Vec3::Z, s.w, s.d), (Vec3::X, s.d, s.w), (-Vec3::X, s.d, s.w)] {
            let t = Vec3::Y.cross(n);
            let m = (wide / 2.9).floor().max(1.0) as i32;
            for i in 0..m {
                let u = (i as f32 + 0.5) / m as f32 * wide - wide * 0.5;
                if f == 0 && n == -Vec3::Z && u.abs() < 1.2 { continue; }
                id += 1;
                win(k, n * off * 0.5 + t * u + Vec3::Y * y, t, n, id);
            }
        }
        if f > 0 { bx(k, v(0.0, f as f32 * s.floor_h, 0.0), v(s.w + 0.16, 0.18, s.d + 0.16), &trim); }
    }
    bx(k, v(0.0, 1.2, -s.d * 0.5 - 0.02), v(1.5, 2.4, 0.2), &paint([0.12, 0.25, 0.3]));
    bx(k, v(0.0, 2.7, -s.d * 0.5 - 0.5), v(2.4, 0.18, 1.2), &trim);
    bx(k, v(0.0, h + 0.2, 0.0), v(s.w + 0.6, 0.45, s.d + 0.6), &trim);
    // the lookout
    let (lw, y) = (s.w.min(s.d) * 0.42, h + 0.4);
    bx(k, v(0.0, y + 0.5, 0.0), v(lw, 1.0, lw), &wall);
    bx(k, v(0.0, y + 1.9, 0.0), v(lw - 0.1, 1.8, lw - 0.1), &Mat { layer: 3, ..glass });
    for x in [-1.0f32, 1.0] {
        for z in [-1.0f32, 1.0] {
            bar(k, v(x * lw * 0.5, y + 1.0, z * lw * 0.5), v(x * lw * 0.5, y + 2.8, z * lw * 0.5), 0.16, &trim);
        }
    }
    k.cone(Vec3::ZERO, lw * 0.85, y + 2.8, y + 4.4, 4, &steel([0.3, 0.42, 0.38]), std::f32::consts::FRAC_PI_4);
    let mx = s.w * 0.36;
    bar(k, v(mx, h, 0.0), v(mx, h + 11.0, 0.0), 0.16, &paint(WHITE));
    bar(k, v(mx - 2.0, h + 8.0, 0.0), v(mx + 2.0, h + 8.0, 0.0), 0.1, &paint(WHITE));
    tube(k, v(mx + 1.6, h + 6.6, 0.0), v(mx + 1.6, h + 7.4, 0.0), 0.35, 0.35, 10, &paint(DARK));
}

/// The name over the front (and, on a terminal, over the apron too): letters on a rail, lit after dark if there is
/// electricity.
pub fn name_sign(k: &mut Kb, s: &KitSpec) {
    // (public buildings have it over their entrance or along the frieze)
    if s.sign.is_empty() || s.w < 4.0 || k.named {
        return;
    }
    let body = s.floors as f32 * s.floor_h;
    let big = s.building == "airport_terminal" || s.building == "ferry_terminal";
    let kind = match s.category.as_str() { "transport" => "airline", "industrial" => "freight", _ => "hotel" };
    let face = lettering::face_for(s.year, &s.region, kind, s.seed);
    let h = if big { (s.w * 0.02).clamp(0.6, 2.6).min((s.roof_h * 0.5).max(0.6)) } else { (s.w * 0.045).clamp(0.45, 1.8).min(body * 0.3) };
    let c = s.sign_rgb;
    // dark letters on a light wall would vanish at night: after dark they glow in their own colour
    let lit = s.year >= 1925;
    let m = if lit { Mat::new(M_GLOW, c).layer(64 + 34) } else { paint(c) };
    let m = Mat { col: m.col.max(Vec3::splat(0.02)), ..m };
    for side in if big { vec![-1.0f32, 1.0] } else { vec![-1.0] } {
        let y = if big { body + 0.4 } else { body - h * 1.7 };
        let z = side * (s.d * 0.5 + if big { 0.45 } else { 0.3 });
        let t = Text::new(&s.sign, face, h).fit(s.w * if big { 0.3 } else { 0.8 }).raised(0.12);
        let from = k.m.vertices.len();
        let wide = lettering::write(k, v(0.0, y, z), v(side, 0.0, 0.0), Vec3::Y, &t, &m);
        if k.m.vertices.len() > from {
            for yy in if big { vec![y - 0.12, y + h * 0.4] } else { vec![y - 0.05] } {
                bx(k, v(0.0, yy, z - side * 0.08), v(wide + 0.6, 0.08, 0.08), &steel(GREY));
            }
            for x in [-0.5f32, -0.17, 0.17, 0.5] {
                bx(k, v(x * wide, y, z - side * 0.25), v(0.08, 0.08, 0.45), &steel(GREY));
            }
        }
    }
}
