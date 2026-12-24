//! Aircraft and ships, made in code to their size, their time and their owner's colours.
//!
//! Aircraft stand on their wheels with the nose along -z. Ships float: y = 0 is the waterline, the bow along -z,
//! `size` is beam, height above the water and length.

use super::kit::{Kb, Mat, M_GLASS, M_GLOW, M_METAL, M_PLASTER, M_TIMBER, M_WOOD};
use super::lettering::{self, Face, Text};
use super::sitekit::{bar, bx, container, loft, paint, rail, shift, sign, steel, truss, tube, v, wheel, SiteItem, DARK, GREY, RED, WHITE, YELLOW};
use glam::{Mat3, Vec3};
use std::f32::consts::{PI, TAU};

// ------------------------------------------------------------------ aircraft

/// The proportions of an aircraft type.
struct Plane {
    /// Fuselage radius and the height of its middle, metres for the length given.
    r: f32,
    y: f32,
    /// Wing: root and tip chord, sweep (tip leading edge behind the root's), position along the body (0 nose, 1 tail),
    /// height on the body (-1 low, 1 high), dihedral rise at the tip.
    chord: [f32; 2],
    sweep: f32,
    at: f32,
    high: f32,
    rise: f32,
    /// Engines: distance out as a fraction of the half span, and what they are.
    engines: Vec<(f32, Engine)>,
    fin: f32,
    t_tail: bool,
    /// Rows of cabin windows.
    decks: u32,
    tail_dragger: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Engine {
    /// Fan, with its radius.
    Jet(f32),
    /// Piston or turboprop: cowling radius.
    Prop(f32),
}

fn plane(kind: &str, [span, _, len]: [f32; 3]) -> Plane {
    use Engine::*;
    let q = len;
    let p = |r: f32, y: f32, chord: [f32; 2], sweep: f32, at: f32, high: f32, rise: f32, engines: Vec<(f32, Engine)>, fin: f32| Plane { r, y, chord, sweep, at, high, rise, engines, fin, t_tail: false, decks: 1, tail_dragger: false };
    match kind {
        "light" => p(0.62, 1.35, [1.6, 1.15], 0.1, 0.3, 1.0, 0.18, vec![(0.0, Prop(0.45))], 1.6),
        "trimotor" => Plane { tail_dragger: true, ..p(1.15, 2.3, [3.9, 2.6], 0.5, 0.33, 0.9, 0.35, vec![(0.0, Prop(0.62)), (0.3, Prop(0.62))], 2.0) },
        "airliner2" => Plane { tail_dragger: true, ..p(1.25, 2.35, [4.3, 1.5], 2.0, 0.34, -0.75, 1.1, vec![(0.2, Prop(0.75))], 3.0) },
        "airliner4" => p(1.65, 3.1, [5.2, 1.9], 1.4, 0.38, -0.8, 1.6, vec![(0.22, Prop(0.75)), (0.46, Prop(0.75))], 4.6),
        "turboprop" => Plane { t_tail: true, ..p(1.4, 2.0, [2.6, 1.5], 0.4, 0.42, 1.0, 0.1, vec![(0.3, Prop(0.62))], 4.4) },
        "wide" | "freighter" => p(q * 0.0485, q * 0.093, [q * 0.17, q * 0.045], span * 0.26, 0.33, -0.7, span * 0.07, vec![(0.31, Jet(q * 0.028))], q * 0.15),
        _ => p(q * 0.0505, q * 0.1, [q * 0.158, q * 0.04], span * 0.2, 0.36, -0.7, span * 0.055, vec![(0.32, Jet(q * 0.0265))], q * 0.155),
    }
}

/// Height of the middle of the fuselage and its radius (for collisions).
pub fn fuselage(s: &SiteItem) -> (f32, f32) {
    let kind = s.kind.strip_prefix("aircraft:").unwrap_or("");
    match kind {
        "biplane" => (1.3, 0.5),
        "helicopter" | "evtol" => (1.5, 1.0),
        "spaceplane" => (4.6, 2.4),
        _ => {
            let p = plane(kind, s.size);
            (p.y, p.r)
        }
    }
}

/// A wing or tail surface: a lens-shaped section from `a` (root leading edge) to `b` (tip leading edge).
#[allow(clippy::too_many_arguments)]
fn wing(k: &mut Kb, a: Vec3, ca: f32, b: Vec3, cb: f32, thick: f32, up: Vec3, m: Mat, edge: Mat) {
    // section: leading edge, upper, trailing edge, lower
    let sec = |o: Vec3, c: f32| -> Vec<Vec3> { [(0.0, 0.0), (0.06, 0.42), (0.28, 0.6), (0.65, 0.36), (1.0, 0.02), (0.65, -0.24), (0.28, -0.4), (0.06, -0.3)].iter().map(|(x, y)| o + Vec3::Z * x * c + up * (*y * c * thick)).collect() };
    let mid = |t: f32| sec(a.lerp(b, t), ca + (cb - ca) * t);
    loft(k, &[mid(0.0), mid(0.5), mid(0.97), sec(b + (b - a) * 0.004 + Vec3::Z * cb * 0.12, cb * 0.76)], |i, j| if i == 2 || j == 0 || j == 7 { edge } else { m }, true);
}

fn propeller(k: &mut Kb, c: Vec3, r: f32, n: usize) {
    tube(k, c + Vec3::Z * 0.15, c - Vec3::Z * 0.35, 0.2, 0.05, 10, &steel(GREY));
    for i in 0..n {
        let a = i as f32 / n as f32 * TAU + 0.4;
        let d = v(a.cos(), a.sin(), 0.0);
        let q = d.cross(Vec3::Z);
        k.obox(c + d * r * 0.52, [d, (q + Vec3::Z * 0.45).normalize(), (Vec3::Z - q * 0.45).normalize()], v(r * 0.48, r * 0.065, 0.02), &paint(DARK));
        k.obox(c + d * r * 0.95, [d, (q + Vec3::Z * 0.45).normalize(), (Vec3::Z - q * 0.45).normalize()], v(r * 0.05, r * 0.06, 0.022), &paint(YELLOW));
    }
}

pub fn aircraft(k: &mut Kb, kind: &str, s: &SiteItem) {
    match kind {
        "biplane" => return biplane(k, s),
        "helicopter" => return helicopter(k, s),
        "evtol" => return evtol(k, s),
        "spaceplane" => return spaceplane(k, s),
        _ => {}
    }
    let [span, height, len] = s.size;
    let p = plane(kind, s.size);
    let (r, y0, half) = (p.r, p.y, len * 0.5);
    let bare = matches!(kind, "trimotor" | "airliner2");
    let skin = if bare { steel([0.74, 0.75, 0.77]) } else { paint(WHITE) };
    let belly = if bare { skin } else { paint([0.62, 0.64, 0.67]) };
    let (c0, c1) = (s.col(0, [0.1, 0.2, 0.5]), s.col(1, [0.8, 0.15, 0.1]));
    let accent = if s.seed % 3 == 0 && !bare { paint(c0) } else { skin };
    let wingm = steel([0.68, 0.7, 0.72]);
    let modern = matches!(kind, "narrow" | "wide" | "freighter" | "turboprop");
    // ---- the body
    let n = 24;
    let nose = if modern { 0.13 } else { 0.11 };
    let tail = 0.64;
    let shape = |t: f32| -> (f32, f32) {
        if t < nose {
            let q = 1.0 - t / nose;
            (r * (1.0 - q.powf(2.3)).max(0.0).powf(0.56), -r * 0.24 * q * q)
        } else if t > tail {
            let q = (t - tail) / (1.0 - tail);
            let rr = r * (1.0 - 0.9 * q.powf(1.7));
            (rr, (r - rr) * 0.72)
        } else {
            (r, 0.0)
        }
    };
    let mut ts: Vec<f32> = [0.0, 0.006, 0.02, 0.045, 0.075, 0.1, nose].to_vec();
    ts.extend((1..=8).map(|i| nose + (tail - nose) * i as f32 / 8.0));
    ts.extend((1..=9).map(|i| tail + (1.0 - tail) * i as f32 / 9.0));
    let rings: Vec<Vec<Vec3>> = ts.iter().map(|t| {
        let (q, dy) = shape(*t);
        (0..n).map(|j| { let a = (j as f32 + 0.5) / n as f32 * TAU; v(a.sin() * q, y0 + dy - a.cos() * q, -half + t * len) }).collect()
    }).collect();
    let stripe = s.seed % 3 != 0;
    loft(k, &rings, |i, j| {
        // j counts from the keel up the right side, over the top and down the left
        let up = 1.0 - ((j as f32 + 0.5 + 0.5) / n as f32 * 2.0 - 1.0).abs();
        if (2..=3).contains(&i) && (0.58..0.74).contains(&up) && modern || !modern && (3..=4).contains(&i) && (0.6..0.82).contains(&up) {
            return paint([0.05, 0.06, 0.08]);
        }
        if i > 15 && !bare && ts[i] > 0.8 { return paint(c0); }
        if stripe && (0.42..0.5).contains(&up) { return paint(c0); }
        if up < 0.32 { belly } else if up > 0.5 && !stripe && i < 6 { accent } else { skin }
    }, true);
    // cabin windows and doors, a hair proud of the skin
    let cargo = kind == "freighter";
    let glass = Mat::new(M_GLOW, [0.95, 0.85, 0.6]).layer(64 + 6);
    let dark = paint([0.07, 0.08, 0.1]);
    let wy = r * 0.2;
    let wx = (r * r - wy * wy).sqrt();
    for x in [-1.0f32, 1.0] {
        let nn = v(x * wx, wy, 0.0).normalize();
        let upv = v(-x * wy, wx, 0.0).normalize();
        if !cargo {
            let pitch = if modern { 0.55 } else { 0.95 };
            let (z0, z1) = (-half + len * 0.16, half - len * 0.24);
            let count = ((z1 - z0) / pitch) as i32;
            for i in 0..count {
                let z = z0 + i as f32 * pitch;
                let c = v(x * wx, y0 + wy, z) + nn * 0.012;
                let (a, b) = (if modern { 0.12 } else { 0.21 }, if modern { 0.18 } else { 0.2 });
                k.quad_uv([c - Vec3::Z * a - upv * b, c + Vec3::Z * a - upv * b, c + Vec3::Z * a + upv * b, c - Vec3::Z * a + upv * b], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], nn, &if i % 5 == 3 { dark } else { glass }, [1.0; 4]);
            }
        }
        let doors: &[f32] = if modern { &[0.14, 0.77] } else { &[0.7] };
        for t in doors {
            let (q, dy) = shape(*t);
            for (e, f) in [(-0.44, 0.03), (0.44, 0.03)] {
                let z = -half + t * len;
                bx(k, v(x * (q * 0.985), y0 + dy + r * 0.1, z + e), v(0.05, 1.8f32.min(q * 1.3), f), &paint(GREY));
            }
        }
        // the name, above the windows and leaning with the skin
        let th = r * 0.42;
        let ty = r * 0.42;
        let (ya, yb) = (ty, ty + th);
        let (xa, xb) = ((r * r - ya * ya).sqrt(), (r * r - yb * yb).max(0.01).sqrt());
        let upt = v((xb - xa) * x, th, 0.0).normalize();
        let bulge = r - (r * r - (th * 0.52).powi(2)).sqrt() + 0.02 + r * 0.02;
        let nt = v(x * xa + x * xb, ya + yb, 0.0).normalize();
        let t = Text::new(&s.text, lettering::face_for(s.year, &s.region, "airline", s.seed), th * 0.92).fit(len * 0.36).raised(0.01);
        lettering::write(k, v(x * xa, y0 + ya, -half + len * 0.36) + nt * bulge, v(0.0, 0.0, -x), upt, &t, &if accent.col == skin.col { paint(c0) } else { paint(c1) });
    }
    // ---- wings
    let root = -half + p.at * len;
    let wy0 = y0 + p.high * r * 0.78;
    let hs = span * 0.5;
    for x in [-1.0f32, 1.0] {
        let a = v(x * r * 0.55, wy0, root);
        let b = v(x * hs, wy0 + p.rise, root + p.sweep);
        wing(k, a, p.chord[0], b, p.chord[1], 0.13, Vec3::Y, wingm, if bare { wingm } else { steel([0.8, 0.81, 0.82]) });
        if matches!(kind, "narrow" | "wide" | "freighter") && s.tech > 7.7 {
            // winglet
            wing(k, b + Vec3::Z * p.chord[1] * 0.15, p.chord[1] * 0.85, b + v(x * 0.5, span * 0.045, p.chord[1] * 0.9), p.chord[1] * 0.4, 0.08, Vec3::X * x, paint(c0), paint(c0));
        }
        if kind == "light" {
            bar(k, v(x * r * 0.8, y0 - r * 0.7, root + 0.5), v(x * hs * 0.45, wy0, root + 0.6), 0.06, &wingm);
        }
        // red to port, green to starboard
        bx(k, b + v(0.0, 0.0, p.chord[1] * 0.1), v(0.12, 0.08, 0.2), &Mat::new(M_GLOW, if x < 0.0 { [1.0, 0.05, 0.03] } else { [0.05, 1.0, 0.3] }).layer(63));
        for (f, e) in &p.engines {
            if *f == 0.0 && x > 0.0 { continue; }
            let along = |f: f32| (a.lerp(b, f), p.chord[0] + (p.chord[1] - p.chord[0]) * f);
            let (at, ch) = along(((f * hs - r * 0.55) / (hs - r * 0.55)).max(0.0));
            match *e {
                Engine::Jet(er) => {
                    let el = er * 3.3;
                    let c = v(x * f * hs, at.y - er * 1.12, at.z - el * 0.42);
                    let ring = |z: f32, q: f32| (0..20).map(|i| { let a = i as f32 / 20.0 * TAU; c + v(a.cos() * er * q, a.sin() * er * q, z * el) }).collect::<Vec<_>>();
                    loft(k, &[ring(-0.36, 0.82), ring(-0.46, 0.84), ring(-0.5, 0.92), ring(-0.44, 1.0), ring(-0.1, 1.05), ring(0.25, 0.86), ring(0.27, 0.6), ring(0.42, 0.4), ring(0.52, 0.12)], |i, _| if i < 1 { paint(DARK) } else if i < 3 { steel([0.8, 0.8, 0.82]) } else if i < 5 { if s.seed % 2 == 0 { paint(c0) } else { paint(WHITE) } } else { steel([0.35, 0.33, 0.32]) }, false);
                    // the fan
                    tube(k, c - Vec3::Z * el * 0.35, c - Vec3::Z * el * 0.34, er * 0.82, er * 0.82, 20, &steel([0.12, 0.12, 0.13]));
                    tube(k, c - Vec3::Z * el * 0.44, c - Vec3::Z * el * 0.34, er * 0.04, er * 0.25, 12, &steel([0.3, 0.3, 0.32]));
                    k.beam(c + v(0.0, er * 0.9, 0.0), v(c.x, at.y + 0.05, at.z + ch * 0.35), Vec3::X, er * 0.9, er * 0.18, &paint(WHITE));
                }
                Engine::Prop(er) => {
                    let (c, back) = if *f == 0.0 { (v(0.0, y0 - r * 0.1, -half + 0.1), 0.6) } else { (v(x * f * hs, at.y + if p.high > 0.0 { -er * 0.5 } else { er * 0.1 }, at.z - er * 2.2), er * 2.2 + ch * 0.75) };
                    let col = if bare { steel([0.66, 0.67, 0.69]) } else { paint(WHITE) };
                    if *f > 0.0 {
                        tube(k, c, c + Vec3::Z * er * 1.6, er * 0.86, er, 16, &if bare { steel([0.35, 0.35, 0.36]) } else { col });
                        tube(k, c + Vec3::Z * er * 1.6, c + Vec3::Z * back, er, er * 0.25, 16, &col);
                        tube(k, c - Vec3::Z * 0.01, c + Vec3::Z * 0.02, er * 0.7, er * 0.7, 14, &paint(DARK));
                    }
                    let pr = if kind == "light" { 0.95 } else if kind == "turboprop" { 1.95 } else { 1.75 };
                    propeller(k, c - Vec3::Z * 0.25, pr, match kind { "light" => 2, "turboprop" => 6, "airliner4" => 4, _ => 3 });
                }
            }
        }
    }
    // ---- tail
    let (tq, tdy) = shape(0.88);
    let foot = y0 + tdy + tq * 0.4;
    let top = (height - 0.0).max(foot + p.fin * 0.6);
    let fc = p.fin * if modern { 1.15 } else { 0.95 };
    let fin_col = if bare { paint(c0) } else { paint(c0) };
    let fz = half - fc * 1.25;
    // a fin is a wing standing up
    let from = k.m.vertices.len();
    wing(k, v(0.0, 0.0, 0.0), fc, v(top - foot, 0.0, fc * if modern { 0.8 } else { 0.4 }), fc * 0.42, 0.1, Vec3::Y, fin_col, fin_col);
    shift(k, from, Mat3::from_cols(Vec3::Y, -Vec3::X, Vec3::Z), v(0.0, foot, fz));
    let (hy, hz) = if p.t_tail { (top - 0.1, half - fc * 0.75) } else { (y0 + tdy + tq * 0.15, half - fc * 1.0) };
    let hs2 = span * if modern { 0.18 } else { 0.21 };
    for x in [-1.0f32, 1.0] {
        wing(k, v(x * 0.1, hy, hz), fc * 0.72, v(x * hs2, hy + if p.t_tail { 0.0 } else { hs2 * 0.1 }, hz + fc * if modern { 0.6 } else { 0.2 }), fc * 0.34, 0.1, Vec3::Y, if bare { skin } else { paint(WHITE) }, skin);
        // the airline's mark on the fin
        let m = paint(if s.seed % 2 == 0 { WHITE } else { c1 });
        let c = v(x * (0.075 * fc * 0.6 + 0.03), foot + (top - foot) * 0.58, fz + fc * 0.78);
        let first = s.text.split_whitespace().next().unwrap_or("");
        let initials: String = first.chars().take(1).collect::<String>().to_uppercase();
        lettering::write(k, c, v(0.0, 0.0, -x), Vec3::Y, &Text::new(&initials, Face::Wide, fc * 0.3).raised(0.03), &m);
    }
    bx(k, v(0.0, top + 0.05, half - fc * 0.35), v(0.12, 0.12, 0.12), &Mat::new(M_GLOW, [1.0, 1.0, 1.0]).layer(63));
    // ---- wheels
    let mains = root + p.chord[0] * if p.tail_dragger { 0.12 } else { 0.62 };
    let big = matches!(kind, "wide" | "freighter");
    let wr = if big { 0.65 } else if modern || kind == "airliner4" { 0.52 } else if kind == "light" { 0.24 } else { 0.58 };
    let wx2 = if kind == "light" { 1.1 } else if p.high > 0.0 && modern { r * 1.35 } else { (span * 0.095).max(r * 1.2) };
    for x in [-1.0f32, 1.0] {
        let topg = if p.high > 0.0 { v(x * r * 0.7, y0 - r * 0.6, mains) } else { v(x * wx2, wy0 + 0.1, mains) };
        bar(k, topg, v(x * wx2, wr, mains), if big { 0.34 } else { 0.18 }, &steel(GREY));
        let bogie: &[f32] = if big { &[-0.75, 0.75] } else { &[0.0] };
        for z in bogie {
            for q in if kind == "light" || !modern && kind != "airliner4" { vec![0.0] } else { vec![-0.42, 0.42] } {
                wheel(k, v(x * wx2 + q, wr, mains + z), wr, wr * 0.55);
            }
        }
    }
    let (nz, nr) = if p.tail_dragger { (half - 1.6, 0.22) } else { (-half + len * 0.115, wr * 0.75) };
    let (_, ndy) = shape(if p.tail_dragger { 0.93 } else { 0.115 });
    bar(k, v(0.0, y0 + ndy - r * if p.tail_dragger { 0.1 } else { 0.6 }, nz), v(0.0, nr, nz), 0.14, &steel(GREY));
    for q in if p.tail_dragger || kind == "light" { vec![0.0] } else { vec![-0.22, 0.22] } {
        wheel(k, v(q, nr, nz), nr, nr * 0.5);
    }
    if p.tail_dragger {
        // it sits on its tail: turn about the main wheels and set it back on the ground
        let a = -0.13;
        let rm = Mat3::from_rotation_x(a);
        let piv = v(0.0, wr, mains);
        shift(k, 0, rm, piv - rm * piv);
        settle(k);
    }
}

/// Put the lowest point on the ground.
fn settle(k: &mut Kb) {
    let lo = k.m.bounds().0.y;
    for q in &mut k.m.vertices {
        q.pos[1] -= lo;
    }
}

fn biplane(k: &mut Kb, s: &SiteItem) {
    let [span, _, len] = s.size;
    let half = len * 0.5;
    let fabric = Mat::new(M_PLASTER, s.col(0, [0.72, 0.62, 0.42]).map(|c| c * 0.6 + 0.3));
    let col = paint(s.col(0, [0.5, 0.1, 0.08]));
    let wood = Mat::new(M_WOOD, [0.5, 0.36, 0.22]);
    let y = 1.3;
    let ring = |z: f32, w: f32, h: f32, dy: f32| (0..12).map(|i| { let a = (i as f32 + 0.5) / 12.0 * TAU; v(a.sin().signum() * a.sin().abs().powf(0.7) * w, y + dy - a.cos().signum() * a.cos().abs().powf(0.7) * h, z) }).collect::<Vec<_>>();
    loft(k, &[ring(-half + 0.35, 0.4, 0.42, 0.0), ring(-half + 0.9, 0.46, 0.48, 0.0), ring(-half + 2.0, 0.45, 0.52, 0.02), ring(half - 1.0, 0.18, 0.24, 0.18), ring(half, 0.04, 0.16, 0.22)], |i, _| if i == 0 { steel([0.6, 0.6, 0.6]) } else { col }, true);
    // cockpits, engine, propeller
    for z in [-half + 2.4, -half + 3.4] {
        bx(k, v(0.0, y + 0.5, z), v(0.6, 0.08, 0.7), &paint(DARK));
        bx(k, v(0.0, y + 0.66, z - 0.36), v(0.5, 0.26, 0.03), &Mat::new(M_GLASS, [0.6, 0.7, 0.75]).layer(3));
    }
    for i in 0..9 {
        let a = i as f32 / 9.0 * TAU;
        tube(k, v(0.0, y, -half + 0.3), v(a.cos() * 0.52, y + a.sin() * 0.52, -half + 0.3), 0.1, 0.1, 8, &steel([0.3, 0.3, 0.3]));
    }
    propeller(k, v(0.0, y, -half + 0.05), 1.3, 2);
    let hs = span * 0.5;
    let (yl, yu) = (y - 0.35, y + 1.2);
    for x in [-1.0f32, 1.0] {
        wing(k, v(x * 0.3, yl, -half + 1.6), 1.45, v(x * hs * 0.94, yl + 0.25, -half + 1.7), 1.3, 0.09, Vec3::Y, fabric, fabric);
        wing(k, v(0.0, yu, -half + 1.1), 1.5, v(x * hs, yu + 0.12, -half + 1.2), 1.35, 0.09, Vec3::Y, fabric, fabric);
        for f in [0.38f32, 0.82] {
            for z in [0.2, 1.0] {
                bar(k, v(x * hs * f, yl + 0.2 * f, -half + 1.6 + z), v(x * hs * f, yu + 0.05, -half + 1.2 + z), 0.06, &wood);
            }
            bar(k, v(x * hs * f, yl + 0.2 * f, -half + 2.0), v(x * hs * (f - 0.38), yu, -half + 1.7), 0.015, &steel(GREY));
        }
        bar(k, v(x * 0.35, y + 0.4, -half + 1.6), v(x * 0.45, yu, -half + 1.5), 0.05, &wood);
        wing(k, v(x * 0.05, y + 0.28, half - 1.0), 0.95, v(x * 1.45, y + 0.28, half - 0.8), 0.6, 0.06, Vec3::Y, fabric, fabric);
        for z in [-half + 1.3, -half + 2.0] {
            bar(k, v(x * 0.35, y - 0.4, z), v(x * 0.75, 0.36, -half + 1.55), 0.05, &wood);
        }
        wheel(k, v(x * 0.8, 0.36, -half + 1.55), 0.36, 0.1);
    }
    bar(k, v(-0.8, 0.36, -half + 1.55), v(0.8, 0.36, -half + 1.55), 0.05, &steel(GREY));
    let from = k.m.vertices.len();
    wing(k, Vec3::ZERO, 1.0, v(1.15, 0.0, 0.3), 0.6, 0.06, Vec3::Y, col, col);
    shift(k, from, Mat3::from_cols(Vec3::Y, -Vec3::X, Vec3::Z), v(0.0, y + 0.25, half - 0.95));
    for x in [-1.0f32, 1.0] {
        sign(k, s, "airline", v(x * 0.47, y - 0.1, -half + 2.9), v(0.0, 0.0, -x), Vec3::Y, 0.3, 2.0, &paint(WHITE));
    }
    bar(k, v(0.0, y + 0.05, half - 0.4), v(0.0, 0.55, half - 0.1), 0.06, &wood);
    let rm = Mat3::from_rotation_x(-0.19);
    let piv = v(0.0, 0.36, -half + 1.55);
    shift(k, 0, rm, piv - rm * piv);
    settle(k);
}

fn helicopter(k: &mut Kb, s: &SiteItem) {
    let [rotor, h, len] = s.size;
    let half = len * 0.5;
    let (c0, w) = (paint(s.col(0, RED)), paint(WHITE));
    let ring = |z: f32, a: f32, b: f32, y: f32| (0..18).map(|i| { let t = i as f32 / 18.0 * TAU; v(t.sin() * a, y - t.cos() * b, z) }).collect::<Vec<_>>();
    loft(k, &[ring(-half + 1.0, 0.1, 0.1, 1.2), ring(-half + 1.2, 0.5, 0.45, 1.25), ring(-half + 2.0, 0.92, 0.85, 1.45), ring(-half + 3.4, 1.0, 1.0, 1.6), ring(-half + 5.2, 0.85, 0.9, 1.75), ring(-half + 6.4, 0.32, 0.36, 2.1), ring(half - 1.2, 0.16, 0.18, 2.3), ring(half - 0.6, 0.1, 0.1, 2.3)], |i, j| if i < 3 && !(5..=12).contains(&(17 - j)) || i > 2 && !(4..13).contains(&j) { c0 } else if i < 3 { Mat::new(M_GLASS, [0.12, 0.16, 0.2]).layer(3) } else { w }, true);
    let hub = -half + 3.6;
    bx(k, v(0.0, 2.65, hub + 0.4), v(0.9, 0.5, 2.0), &c0);
    tube(k, v(0.0, 2.8, hub), v(0.0, h - 0.1, hub), 0.1, 0.1, 8, &steel(GREY));
    for i in 0..4 {
        let a = i as f32 * PI * 0.5 + 0.5;
        let d = v(a.cos(), 0.0, a.sin());
        k.beam(v(0.0, h - 0.1, hub), v(0.0, h - 0.28, hub) + d * rotor * 0.5, Vec3::Y, 0.32, 0.03, &paint(DARK));
    }
    for x in [-1.0f32, 1.0] {
        bar(k, v(x * 1.05, 0.06, -half + 1.2), v(x * 1.05, 0.06, -half + 5.0), 0.09, &steel(GREY));
        for z in [-half + 2.2, -half + 4.2] {
            bar(k, v(x * 1.05, 0.06, z), v(x * 0.5, 0.9, z), 0.07, &steel(GREY));
        }
        sign(k, s, "airline", v(x * 0.34, 1.95, half - 4.6), v(0.0, 0.0, -x), Vec3::Y, 0.3, 2.6, &paint(DARK));
    }
    k.beam(v(0.0, 2.2, half - 1.1), v(0.0, 3.4, half - 0.3), Vec3::X, 0.7, 0.08, &c0);
    for i in 0..2 {
        let a = i as f32 * PI + 0.9;
        k.beam(v(0.14, 2.9, half - 0.6), v(0.14, 2.9 + a.sin() * 0.9, half - 0.6 + a.cos() * 0.9), Vec3::X, 0.14, 0.02, &paint(DARK));
    }
}

fn evtol(k: &mut Kb, s: &SiteItem) {
    let [span, h, len] = s.size;
    let half = len * 0.5;
    let (c0, w) = (paint(s.col(0, [0.1, 0.4, 0.5])), paint(WHITE));
    let ring = |z: f32, a: f32, b: f32, y: f32| (0..18).map(|i| { let t = i as f32 / 18.0 * TAU; v(t.sin() * a, y - t.cos() * b, z) }).collect::<Vec<_>>();
    loft(k, &[ring(-half, 0.08, 0.08, 1.05), ring(-half + 0.3, 0.5, 0.42, 1.12), ring(-half + 1.3, 0.85, 0.8, 1.35), ring(-half + 2.9, 0.88, 0.9, 1.5), ring(-half + 4.6, 0.6, 0.62, 1.7), ring(half - 0.8, 0.12, 0.16, 2.0)], |i, j| if (1..=2).contains(&i) && (6..12).contains(&j) { Mat::new(M_GLASS, [0.1, 0.14, 0.18]).layer(3) } else if j < 4 || j > 13 { c0 } else { w }, true);
    let hs = span * 0.5;
    for x in [-1.0f32, 1.0] {
        wing(k, v(x * 0.4, 2.3, -half + 2.6), 1.3, v(x * hs, 2.45, -half + 2.8), 0.8, 0.12, Vec3::Y, w, c0);
        for f in [0.36f32, 0.78] {
            let px = x * hs * f;
            tube(k, v(px, 2.4, -half + 0.6), v(px, 2.4, -half + 5.6), 0.14, 0.12, 10, &w);
            for z in [-half + 0.9, -half + 5.3] {
                tube(k, v(px, 2.4, z), v(px, 2.75, z), 0.08, 0.08, 8, &steel(GREY));
                for a in [0.4f32, 0.4 + PI] {
                    k.beam(v(px, 2.76, z), v(px + a.cos() * 1.25, 2.78, z + a.sin() * 1.25), Vec3::Y, 0.2, 0.025, &paint(DARK));
                }
            }
        }
        bar(k, v(x * 0.4, 0.9, -half + 1.6), v(x * 0.9, 0.12, -half + 1.6), 0.1, &steel(GREY));
        bar(k, v(x * 0.4, 0.9, -half + 4.0), v(x * 0.9, 0.12, -half + 4.0), 0.1, &steel(GREY));
        bar(k, v(x * 0.9, 0.1, -half + 1.0), v(x * 0.9, 0.1, -half + 4.6), 0.1, &steel(GREY));
        k.beam(v(x * 0.05, 2.1, half - 1.1), v(x * 1.2, h, half - 0.4), v(1.0, -0.8 * x, 0.0), 0.8, 0.07, &c0);
        sign(k, s, "airline", v(x * 0.82, 1.35, -half + 3.6), v(0.0, 0.0, -x), Vec3::Y, 0.34, 1.9, &c0);
    }
}

fn spaceplane(k: &mut Kb, s: &SiteItem) {
    let [span, h, len] = s.size;
    let half = len * 0.5;
    let (w, dark) = (paint(WHITE), paint([0.08, 0.08, 0.09]));
    let y = 4.4;
    let ring = |z: f32, a: f32, b: f32, dy: f32| (0..20).map(|i| { let t = (i as f32 + 0.5) / 20.0 * TAU; let c = t.cos(); v(t.sin() * a, y + dy - c.signum() * c.abs().powf(0.75) * b, z) }).collect::<Vec<_>>();
    loft(k, &[ring(-half, 0.1, 0.1, -0.7), ring(-half + 0.8, 0.9, 0.8, -0.6), ring(-half + 3.0, 1.9, 1.7, -0.25), ring(-half + 7.0, 2.5, 2.4, 0.0), ring(half - 5.0, 2.6, 2.5, 0.0), ring(half - 0.6, 2.3, 2.2, 0.1)], |i, j| if i == 2 && (7..13).contains(&j) { paint([0.05, 0.06, 0.08]) } else if j < 5 || j > 14 { dark } else { w }, true);
    let hs = span * 0.5;
    for x in [-1.0f32, 1.0] {
        wing(k, v(x * 1.6, y - 1.9, -half + 10.0), len * 0.62, v(x * hs, y - 1.7, half - 8.0), 6.0, 0.05, Vec3::Y, w, dark);
        k.beam(v(x * 1.6, y + 1.6, half - 4.4), v(x * 4.0, h, half - 0.8), v(1.0, -0.4 * x, 0.0), 3.6, 0.3, &paint(s.col(0, [0.1, 0.2, 0.5])));
        tube(k, v(x * 1.1, y - 0.3, half - 0.8), v(x * 1.1, y - 0.3, half + 1.2), 0.5, 1.0, 16, &steel([0.3, 0.28, 0.26]));
        let mz = half - 11.0;
        bar(k, v(x * 3.2, y - 1.8, mz), v(x * 3.2, 0.6, mz), 0.35, &steel(GREY));
        for q in [-0.4, 0.4] { wheel(k, v(x * 3.2 + q, 0.6, mz), 0.6, 0.35); }
        sign(k, s, "airline", v(x * 2.62, y + 0.1, -half + 14.0), v(0.0, 0.0, -x), Vec3::Y, 1.0, 10.0, &paint(s.col(0, [0.1, 0.2, 0.5])));
    }
    bar(k, v(0.0, y - 1.6, -half + 5.0), v(0.0, 0.45, -half + 5.0), 0.25, &steel(GREY));
    for q in [-0.25, 0.25] { wheel(k, v(q, 0.45, -half + 5.0), 0.45, 0.25); }
}

// ------------------------------------------------------------------ ships

/// The ship types of a time, by trade: model and size (beam, height above the water, length) and draught.
/// `size` 0 to 1 picks between the small and the large of the type.
pub fn ship_for(tech: f32, trade: &str, region: &str, size: f32) -> (&'static str, [f32; 3], f32) {
    let has = |c: &str| super::epoch::has(tech, c);
    let l = |a: f32, b: f32| (a + (b - a) * size.clamp(0.0, 1.0)).round();
    let of = |k: &'static str, len: f32, beam: f32, high: f32, draught: f32| (k, [(len * beam * 10.0).round() / 10.0, (len * high).round(), len], (len * draught * 10.0).round() / 10.0);
    let eastern = matches!(region, "east_asia" | "southeast_asia");
    if !has("sail") {
        return of("canoe", l(6.0, 11.0), 0.13, 0.12, 0.04);
    }
    if !has("steamship") {
        return match trade {
            "fishing" => of("boat", l(7.0, 11.0), 0.3, 0.9, 0.09),
            _ if eastern => of("junk", l(18.0, 38.0), 0.27, 0.8, 0.09),
            _ if matches!(region, "middle_east" | "north_africa" | "south_asia" | "east_africa") => of("dhow", l(14.0, 28.0), 0.27, 0.95, 0.09),
            _ if tech < 2.9 => of("roman", l(18.0, 34.0), 0.28, 0.75, 0.1),
            _ if !has("ocean_ship") => of("cog", l(16.0, 24.0), 0.31, 1.0, 0.11),
            _ => of("sailing", l(26.0, 48.0), 0.25, 0.95, 0.1),
        };
    }
    let boxy = has("container");
    match trade {
        "container" if boxy => of("container", l(170.0, 370.0), 0.14, 0.155, 0.039),
        "tanker" if has("oil") => of("tanker", l(110.0, if boxy { 270.0 } else { 160.0 }), 0.165, 0.13, 0.055),
        "bulk" => if has("motorway") { of("bulk", l(120.0, 225.0), 0.15, 0.14, 0.055) } else { of("steamer", l(70.0, 120.0), 0.135, 0.24, 0.055) },
        "ro_ro" if has("motorway") => of("ro_ro", l(120.0, 200.0), 0.15, 0.16, 0.034),
        "ferry" => if has("motor_road") { of("ferry", l(50.0, 150.0), 0.17, 0.17, 0.034) } else { of("steamer", l(40.0, 70.0), 0.15, 0.26, 0.045) },
        "passenger" => if boxy { of("cruise", l(180.0, 320.0), 0.12, 0.185, 0.025) } else { of("liner", l(120.0, 240.0), 0.115, 0.2, 0.04) },
        "fishing" => of("trawler", l(14.0, 32.0), 0.27, 0.42, 0.11),
        "tug" => of("tugboat", 28.0, 0.38, 0.5, 0.15),
        _ => if has("motorway") { of("freighter", l(90.0, 160.0), 0.145, 0.23, 0.055) } else { of("steamer", l(60.0, 125.0), 0.135, 0.25, 0.055) },
    }
}

fn wooden(kind: &str) -> bool {
    matches!(kind, "canoe" | "boat" | "junk" | "dhow" | "roman" | "cog" | "sailing")
}

/// Height of the main deck over the water.
fn freeboard(kind: &str, len: f32) -> f32 {
    len * match kind {
        "canoe" => 0.05, "boat" => 0.1, "junk" => 0.09, "dhow" => 0.08, "roman" => 0.09, "cog" => 0.12, "sailing" => 0.085,
        "container" => 0.05, "tanker" => 0.032, "bulk" => 0.036, "ro_ro" => 0.09, "ferry" => 0.05, "cruise" => 0.05, "liner" => 0.055, "trawler" => 0.08, "tugboat" => 0.07, _ => 0.042,
    }
}

pub fn ship_solids(s: &SiteItem) -> Vec<(Vec3, Vec3)> {
    let [w, h, l] = s.size;
    let kind = s.kind.strip_prefix("ship:").unwrap_or("");
    let d = freeboard(kind, l);
    let mut out = vec![(v(0.0, d * 0.5 - 1.0, l * 0.02), v(w * 0.46, d * 0.5 + 1.0, l * 0.42))];
    if matches!(kind, "container" | "tanker" | "bulk") {
        out.push((v(0.0, (d + h * 0.8) * 0.5, l * 0.38), v(w * 0.42, (h * 0.8 - d) * 0.5, l * 0.04)));
    }
    out
}

/// A hull from the keel to the deck edge. Returns the half width of the deck and its height along the ship.
struct Hull {
    len: f32,
    beam: f32,
    deck: f32,
    draught: f32,
    /// How far the bow and the stern run fine, as a share of the length, and the rise of the deck at the ends.
    fine: [f32; 2],
    sheer: [f32; 2],
    rake: f32,
    transom: f32,
    /// How boxy the midship section is: 1 round, 6 a box.
    full: f32,
}

impl Hull {
    fn half(&self, t: f32) -> f32 {
        let b = self.beam * 0.5;
        if t < self.fine[0] {
            b * (1.0 - (1.0 - t / self.fine[0]).powf(2.1)).max(0.0).powf(0.85).max(0.02)
        } else if t > 1.0 - self.fine[1] {
            let q = (t - 1.0 + self.fine[1]) / self.fine[1];
            b * (1.0 - (1.0 - self.transom) * q.powf(2.0))
        } else {
            b
        }
    }
    fn top(&self, t: f32) -> f32 {
        let a = ((0.35 - t) / 0.35).max(0.0).powi(2) * self.sheer[0];
        let b = ((t - 0.65) / 0.35).max(0.0).powi(2) * self.sheer[1];
        self.deck + a + b
    }
    fn draw(&self, k: &mut Kb, wall: Mat, under: Mat, line: Mat, deck: Mat) {
        const J: usize = 9;
        let ts: Vec<f32> = (0..=26).map(|i| { let q = i as f32 / 26.0; q * q * (3.0 - 2.0 * q) * 0.35 + q * 0.65 }).collect();
        let side = |t: f32| -> Vec<Vec3> {
            let (hw, top) = (self.half(t), self.top(t));
            let fin = if t < self.fine[0] { 1.0 - t / self.fine[0] } else { 0.0 };
            let aft = if t > 1.0 - self.fine[1] { (t - 1.0 + self.fine[1]) / self.fine[1] } else { 0.0 };
            let ex = 1.0 / (self.full * (1.0 - fin * 0.8) * (1.0 - aft * 0.7)).max(0.7);
            (0..=J).map(|j| {
                // more rows about the waterline
                let q = j as f32 / J as f32;
                let y = if j <= 5 { -self.draught * (1.0 - j as f32 / 5.0) } else { top * (j as f32 - 5.0) / (J as f32 - 5.0) };
                let depth = ((y + self.draught) / (top + self.draught)).clamp(0.0, 1.0);
                let lift = aft * aft * self.draught * 0.7;
                let w = hw * depth.powf(ex * 0.8).max(if j == 0 { 0.0 } else { 0.02 }) * (1.0 + fin * 0.12 * (q - 0.6).max(0.0));
                let z = -self.len * 0.5 + t * self.len - self.rake * fin * fin * depth;
                v(w, if j <= 5 { y.max(-self.draught + lift) } else { y }, z)
            }).collect()
        };
        for x in [-1.0f32, 1.0] {
            let rows: Vec<Vec<Vec3>> = ts.iter().map(|t| side(*t).iter().map(|p| v(p.x * x, p.y, p.z)).collect()).collect();
            let nor = |i: usize, j: usize| {
                let (a, b) = (rows[i.saturating_sub(1)][j], rows[(i + 1).min(rows.len() - 1)][j]);
                let (c, d) = (rows[i][j.saturating_sub(1)], rows[i][(j + 1).min(J)]);
                let n = (b - a).cross(d - c).normalize_or(Vec3::X * x);
                if n.x * x < 0.0 { -n } else { n }
            };
            for i in 0..rows.len() - 1 {
                for j in 0..J {
                    let p = [rows[i][j], rows[i + 1][j], rows[i + 1][j + 1], rows[i][j + 1]];
                    let m = if j < 5 { under } else if j == 5 { line } else { wall };
                    let uv = p.map(|q| [q.z, q.y]);
                    let n = (nor(i, j) + nor(i + 1, j) + nor(i + 1, j + 1) + nor(i, j + 1)).normalize_or(Vec3::X * x);
                    k.quad_uv(p, uv, n, &m, [0.85, 0.85, 1.0, 1.0]);
                }
                // bulwark and deck
                let (a, b) = (rows[i][J], rows[i + 1][J]);
                let bw = Vec3::Y * (self.len * 0.008).clamp(0.4, 1.2);
                k.quad_uv([a, b, b + bw, a + bw], [[a.z, 0.0], [b.z, 0.0], [b.z, 1.0], [a.z, 1.0]], Vec3::X * x, &wall, [1.0; 4]);
                k.quad_uv([a, b, b + bw, a + bw], [[a.z, 0.0], [b.z, 0.0], [b.z, 1.0], [a.z, 1.0]], -Vec3::X * x, &wall, [0.8; 4]);
                if x > 0.0 {
                    k.quad_uv([a, b, v(-b.x, b.y, b.z), v(-a.x, a.y, a.z)], [[a.x, a.z], [b.x, b.z], [-b.x, b.z], [-a.x, a.z]], Vec3::Y, &deck, [0.95; 4]);
                    if i + 2 == rows.len() {
                        for j in 0..J {
                            let (c, d) = (rows[i + 1][j], rows[i + 1][j + 1]);
                            k.quad_uv([c, v(-c.x, c.y, c.z), v(-d.x, d.y, d.z), d], [[c.x, c.y], [-c.x, c.y], [-d.x, d.y], [d.x, d.y]], Vec3::Z, &if j < 5 { under } else { wall }, [1.0; 4]);
                        }
                    }
                }
            }
        }
    }
}

fn mast(k: &mut Kb, foot: Vec3, h: f32, r: f32, m: &Mat) {
    tube(k, foot, foot + Vec3::Y * h, r, r * 0.5, 10, m);
}

/// Shrouds from a mast head to the ship's sides.
fn shrouds(k: &mut Kb, foot: Vec3, h: f32, half: f32, m: &Mat) {
    for x in [-1.0f32, 1.0] {
        for i in 0..4 {
            bar(k, v(x * half, foot.y + 0.4, foot.z + 0.3 + i as f32 * h * 0.045), foot + Vec3::Y * h * 0.72, 0.05, m);
        }
        for i in 1..9 {
            let t = i as f32 / 9.5;
            let p = |z: f32| v(x * half, foot.y + 0.4, foot.z + z).lerp(foot + Vec3::Y * h * 0.72, t);
            bar(k, p(0.3), p(0.3 + 3.0 * h * 0.045), 0.03, m);
        }
    }
}

/// A square sail on its yard: set (bellied) or furled.
fn square_sail(k: &mut Kb, c: Vec3, wide: f32, drop: f32, set: bool, cloth: &Mat, spar: &Mat) {
    tube(k, c - Vec3::X * wide * 0.5, c + Vec3::X * wide * 0.5, 0.1 + wide * 0.006, 0.1 + wide * 0.006, 8, spar);
    if set {
        let n = 6;
        let p = |i: i32, j: i32| { let (a, b) = (i as f32 / n as f32, j as f32 / n as f32); c + v((a - 0.5) * wide * (0.94 + 0.08 * b), -drop * b - 0.1, -(a * PI).sin() * (b * PI * 0.8).sin() * wide * 0.13 - 0.12) };
        for i in 0..n {
            for j in 0..n {
                for back in [false, true] {
                    let q = [p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1)];
                    let nn = (q[1] - q[0]).cross(q[2] - q[0]).normalize_or(Vec3::Z);
                    let nn = if (nn.z < 0.0) == back { -nn } else { nn };
                    k.quad_uv(q, q.map(|a| [a.x, a.y]), nn, cloth, [1.0; 4]);
                }
            }
        }
    } else {
        tube(k, c + v(-wide * 0.47, -0.25, 0.0), c + v(wide * 0.47, -0.25, 0.0), 0.28, 0.28, 8, cloth);
    }
}

pub fn ship(k: &mut Kb, kind: &str, s: &SiteItem) {
    let [beam, high, len] = s.size;
    let d = freeboard(kind, len);
    let half = len * 0.5;
    // at sea the sails are set; seeds with bit 3 are sailing
    let sailing = s.seed & 8 != 0;
    if wooden(kind) {
        wooden_ship(k, kind, s, d, sailing);
        return;
    }
    let c0 = s.col(0, [0.08, 0.16, 0.3]);
    let c1 = s.col(1, [0.75, 0.2, 0.12]);
    let hullc = match kind { "cruise" => WHITE, "liner" | "steamer" => [0.06, 0.06, 0.07], "tugboat" | "trawler" => c0, _ => if c0.iter().sum::<f32>() > 2.2 { [0.1, 0.12, 0.2] } else { c0 } };
    let under = steel([0.42, 0.1, 0.07]);
    let deckm = if matches!(kind, "liner" | "cruise") { Mat::new(M_WOOD, [0.62, 0.48, 0.33]) } else { steel(match kind { "tanker" => [0.45, 0.16, 0.12], "bulk" => [0.36, 0.2, 0.16], _ => [0.32, 0.36, 0.34] }) };
    let old = matches!(kind, "liner" | "steamer");
    let h = Hull {
        len, beam, deck: d, draught: (len * match kind { "container" => 0.039, "cruise" => 0.025, "ro_ro" | "ferry" => 0.034, "liner" => 0.04, "trawler" => 0.11, "tugboat" => 0.15, _ => 0.055 }).min(d * 3.0 + 4.0),
        fine: match kind { "tanker" | "bulk" => [0.12, 0.2], "liner" | "cruise" => [0.3, 0.25], "tugboat" | "trawler" => [0.42, 0.3], "container" => [0.24, 0.22], _ => [0.2, 0.22] },
        sheer: if old || matches!(kind, "trawler" | "tugboat" | "freighter") { [len * 0.026 + d * 0.3, len * 0.012] } else { [len * 0.012, 0.0] },
        rake: if old { len * 0.012 } else { len * 0.045 },
        transom: if old { 0.18 } else { 0.72 },
        full: if matches!(kind, "tugboat" | "trawler") { 1.8 } else { 5.0 },
    };
    h.draw(k, steel(hullc), under, if matches!(kind, "cruise" | "liner") { paint(c1) } else { steel(hullc) }, deckm);
    let white = paint([0.88, 0.88, 0.86]);
    let house = |k: &mut Kb, z: f32, w: f32, l: f32, y: f32, decks: i32, dh: f32| {
        // decks with window rows, each a little smaller, a walkway round each
        for i in 0..decks {
            let (q, yy) = (1.0 - i as f32 * 0.012, y + i as f32 * dh);
            bx(k, v(0.0, yy + dh * 0.5, z), v(w * q, dh, l * q), &white);
            bx(k, v(0.0, yy + dh - 0.05, z), v(w * q + 0.5, 0.12, l * q + 0.5), &white);
            let n = (w * q / 2.2) as i32;
            for j in 0..n {
                let x = (j as f32 + 0.5) / n as f32 * w * q - w * q * 0.5;
                for sg in [-1.0f32, 1.0] {
                    bx(k, v(x, yy + dh * 0.56, z + sg * (l * q * 0.5 + 0.01)), v(0.8, 0.7, 0.04), &Mat::new(M_GLOW, [0.95, 0.82, 0.55]).layer(64 + if (j * 7 + i * 3) % 4 == 0 { 14 } else { 0 }));
                }
            }
            let n = (l * q / 2.4) as i32;
            for j in 0..n {
                let zz = z - l * q * 0.5 + (j as f32 + 0.5) / n as f32 * l * q;
                for sg in [-1.0f32, 1.0] {
                    bx(k, v(sg * (w * q * 0.5 + 0.01), yy + dh * 0.56, zz), v(0.04, 0.7, 0.9), &Mat::new(M_GLOW, [0.95, 0.82, 0.55]).layer(64 + if (j * 5 + i) % 3 == 0 { 14 } else { 0 }));
                }
            }
        }
        y + decks as f32 * dh
    };
    let bridge = |k: &mut Kb, z: f32, w: f32, y: f32, front: f32| {
        bx(k, v(0.0, y + 1.4, z), v(w, 2.8, 4.5), &white);
        bx(k, v(0.0, y + 1.8, z - front * 2.27), v(w * 0.97, 1.0, 0.05), &paint([0.05, 0.06, 0.08]));
        for x in [-1.0f32, 1.0] {
            bx(k, v(x * w * 0.5, y + 1.8, z), v(0.05, 1.0, 3.6), &paint([0.05, 0.06, 0.08]));
            bx(k, v(x * (w * 0.5 - 0.3), y + 0.9, z - 2.4), v(0.4, 0.4, 0.3), &Mat::new(M_GLOW, if x < 0.0 { [1.0, 0.05, 0.03] } else { [0.05, 1.0, 0.3] }).layer(64 + 63));
        }
        bx(k, v(0.0, y + 2.9, z), v(w + 0.6, 0.2, 5.2), &white);
        // radar mast
        mast(k, v(0.0, y + 2.9, z), 7.0, 0.3, &white);
        bx(k, v(0.0, y + 8.2, z), v(4.2, 0.3, 0.35), &white);
        bx(k, v(0.0, y + 10.0, z), v(0.3, 0.3, 0.3), &Mat::new(M_GLOW, [1.0, 1.0, 0.95]).layer(64 + 63));
    };
    let funnel = |k: &mut Kb, c: Vec3, r: f32, fh: f32, rake: f32| {
        let ring = |t: f32| (0..20).map(|i| { let a = i as f32 / 20.0 * TAU; c + v(a.cos() * r * 0.7, t * fh, a.sin() * r + rake * t * fh) }).collect::<Vec<_>>();
        loft(k, &[ring(0.0), ring(0.35), ring(0.62), ring(0.84), ring(1.0)], |i, _| match i { 1 => paint(c1), 3 => paint(DARK), _ => paint(c0) }, true);
    };
    match kind {
        "container" => {
            // bays of boxes before and behind the house
            let hz = half - len * 0.24;
            let decks = (len * 0.021 + 3.0).round() as i32;
            let top = house(k, hz, beam * 0.86, len * 0.04, d, decks + 3, 2.8);
            bridge(k, hz - len * 0.01, beam, top, 1.0);
            funnel(k, v(0.0, d, half - len * 0.14), len * 0.02, top - d + 2.0, 0.0);
            let across = ((beam - 1.0) / 2.55) as i32;
            let tiers = ((top - d - 5.0) / 2.6).clamp(2.0, 9.0) as i32;
            let mut z = -half + len * 0.12;
            let mut bay = 0u64;
            while z + 12.4 < half - 6.0 {
                let mid = z + 6.1;
                if (mid - hz).abs() < len * 0.02 + 8.0 || (mid - (half - len * 0.14)).abs() < len * 0.02 + 7.0 {
                    z += 4.0;
                    continue;
                }
                let t = (mid + half) / len;
                let n = across.min((h.half(t) * 2.0 / 2.55) as i32);
                let fwd = if t < 0.3 { ((0.3 - t) * 14.0) as i32 } else { 0 };
                bx(k, v(0.0, d + 0.6, mid), v(n as f32 * 2.55, 1.2, 12.2), &steel([0.4, 0.16, 0.12]));
                for i in 0..n {
                    let q = (s.seed ^ (bay * 97 + i as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                    let tt = (tiers - fwd - (q >> 61) as i32 % 3).max(1);
                    for j in 0..tt {
                        // the inner ones are never seen: only the outside of the stow is drawn in full
                        if i > 0 && i < n - 1 && j < tt - 1 && bay % 2 == 1 { continue; }
                        let c = [[0.5, 0.16, 0.1], [0.1, 0.22, 0.42], [0.16, 0.36, 0.26], [0.74, 0.74, 0.72], [0.72, 0.35, 0.08], c0, [0.36, 0.4, 0.44], [0.08, 0.38, 0.5]][((q >> (8 + j * 3)) & 7) as usize];
                        let o = v((i as f32 - (n - 1) as f32 * 0.5) * 2.55, d + 1.2 + j as f32 * 2.6, mid);
                        if i == 0 || i == n - 1 { container(k, o, 12.19, 2.59, c, false) } else { bx(k, o + Vec3::Y * 1.3, v(2.44, 2.59, 12.19), &steel(c).layer(1)) }
                    }
                }
                // lashing bridge
                bx(k, v(0.0, d + 3.4, z - 0.6), v(n as f32 * 2.55, 0.3, 0.6), &steel([0.4, 0.42, 0.45]));
                z += 13.6;
                bay += 1;
            }
            for x in [-1.0f32, 1.0] {
                sign(k, s, "shipping_line", v(x * (beam * 0.5 + 0.06), d * 0.28, -len * 0.04), v(0.0, 0.0, -x), Vec3::Y, d * 0.5, len * 0.4, &paint(WHITE));
            }
        }
        "tanker" | "bulk" => {
            let hz = half - len * 0.1;
            let top = house(k, hz, beam * 0.8, len * 0.055, d, 5, 2.8);
            bridge(k, hz - len * 0.012, beam * 0.98, top, 1.0);
            funnel(k, v(0.0, d, half - len * 0.045), len * 0.016, top - d, 0.0);
            let (z0, z1) = (-half + len * 0.12, hz - len * 0.06);
            if kind == "tanker" {
                for i in 0..7 {
                    let x = (i as f32 - 3.0) * 0.7;
                    tube(k, v(x, d + 1.1, z0), v(x, d + 1.1, z1), 0.24, 0.24, 8, &steel([[0.6, 0.6, 0.62], [0.5, 0.2, 0.15]][i % 2]));
                }
                let n = 8;
                for i in 0..n {
                    let z = z0 + (z1 - z0) * (i as f32 + 0.5) / n as f32;
                    bx(k, v(0.0, d + 0.5, z), v(5.5, 0.4, 0.4), &steel(GREY));
                    for x in [-1.0f32, 1.0] {
                        tube(k, v(x * beam * 0.27, d, z), v(x * beam * 0.27, d + 1.3, z), 0.8, 0.8, 12, &steel([0.45, 0.16, 0.12]));
                    }
                }
                for j in 0..5 {
                    let z = (z0 + z1) * 0.5 + (j as f32 - 2.0) * 2.2;
                    tube(k, v(-beam * 0.44, d + 1.2, z), v(beam * 0.44, d + 1.2, z), 0.26, 0.26, 8, &steel(GREY));
                }
                for x in [-1.0f32, 1.0] {
                    truss(k, v(x * 2.4, d, (z0 + z1) * 0.5), v(x * 2.4, d + 9.0, (z0 + z1) * 0.5), 1.0, 0.12, &paint(WHITE));
                    truss(k, v(x * 2.4, d + 9.0, (z0 + z1) * 0.5), v(x * 2.4, d + 6.0, (z0 + z1) * 0.5 + 14.0), 0.7, 0.1, &paint(WHITE));
                }
            } else {
                let n = 7;
                let step = (z1 - z0) / n as f32;
                for i in 0..n {
                    let z = z0 + step * (i as f32 + 0.5);
                    bx(k, v(0.0, d + 0.9, z), v(beam * 0.52, 1.8, step * 0.66), &steel([0.45, 0.2, 0.15]));
                    bx(k, v(0.0, d + 1.9, z), v(beam * 0.55, 0.3, step * 0.7), &steel([0.52, 0.26, 0.2]));
                    if i > 0 && len < 200.0 && i % 2 == 1 {
                        let zz = z - step * 0.5;
                        tube(k, v(0.0, d, zz), v(0.0, d + 13.0, zz), 1.1, 0.9, 14, &paint(YELLOW));
                        bx(k, v(0.0, d + 12.0, zz), v(3.0, 3.0, 3.0), &paint(YELLOW));
                        truss(k, v(0.0, d + 13.0, zz - 1.5), v(0.0, d + 11.0, zz - step * 1.1), 1.1, 0.14, &paint(YELLOW));
                    }
                }
            }
            for x in [-1.0f32, 1.0] {
                rail(k, &[v(x * beam * 0.49, d, z0 + 4.0), v(x * beam * 0.49, d, z1)], &paint([0.8, 0.8, 0.78]));
                sign(k, s, "shipping_line", v(x * (beam * 0.5 + 0.06), d * 0.25, -len * 0.02), v(0.0, 0.0, -x), Vec3::Y, d * 0.55, len * 0.35, &paint(WHITE));
            }
        }
        "ro_ro" | "ferry" => {
            let ro = kind == "ro_ro";
            let side = if ro { high * 0.62 } else { high * 0.34 };
            let (z0, z1) = (-half + len * 0.17, half - len * 0.01);
            bx(k, v(0.0, d + side * 0.5, (z0 + z1) * 0.5), v(beam, side, z1 - z0), &steel(if ro { hullc } else { WHITE }));
            let top = house(k, -half + len * if ro { 0.27 } else { 0.42 }, beam * 0.9, len * if ro { 0.13 } else { 0.5 }, d + side, if ro { 2 } else { 2 }, 2.8);
            bridge(k, -half + len * 0.22, beam * 1.02, top.min(d + side + 5.6), 1.0);
            funnel(k, v(0.0, d + side, half - len * 0.2), len * 0.022 + 0.8, high * 0.26, 0.0);
            // the stern ramp
            k.beam(v(0.0, d * 0.9, half), v(0.0, d * 0.35 + 0.5, half + len * 0.08), Vec3::Y, beam * 0.6, 0.35, &steel(GREY));
            bx(k, v(0.0, d + side * 0.4, half + 0.02), v(beam * 0.7, side * 0.72, 0.1), &paint(DARK));
            for x in [-1.0f32, 1.0] {
                bx(k, v(x * (beam * 0.5 + 0.01), d + side * 0.2, (z0 + z1) * 0.5), v(0.04, side * 0.09, (z1 - z0) * 0.98), &paint(c1));
                sign(k, s, "shipping_line", v(x * (beam * 0.5 + 0.06), d + side * 0.38, 0.0), v(0.0, 0.0, -x), Vec3::Y, side * 0.36, len * 0.45, &paint(if ro { WHITE } else { c0 }));
                for i in 0..4 {
                    let z = -len * 0.02 + i as f32 * len * 0.06;
                    boat(k, v(x * beam * 0.47, d + side + 1.9, z), 6.5);
                }
            }
        }
        "cruise" | "liner" => {
            let cruise = kind == "cruise";
            let decks = ((high * if cruise { 0.62 } else { 0.36 }) / 2.9) as i32;
            let mut y = d;
            for i in 0..decks {
                let q = i as f32 / decks as f32;
                let (a, b) = (-half + len * (0.17 + 0.12 * q * q), half - len * (0.05 + 0.14 * q * q));
                let w = beam * if cruise { 0.98 } else { 0.94 - 0.12 * q };
                bx(k, v(0.0, y + 1.45, (a + b) * 0.5), v(w - 1.6, 2.9, b - a), &white);
                bx(k, v(0.0, y + 0.06, (a + b) * 0.5), v(w, 0.14, b - a + 1.0), &white);
                let n = ((b - a) / 3.4) as i32;
                for x in [-1.0f32, 1.0] {
                    for j in 0..n {
                        let z = a + (j as f32 + 0.5) * (b - a) / n as f32;
                        bx(k, v(x * (w * 0.5 - 0.78), y + 1.5, z), v(0.06, 1.9, 2.2), &Mat::new(M_GLOW, [0.95, 0.82, 0.55]).layer(64 + if (j * 13 + i * 7) % 5 < 2 { 12 } else { 0 }));
                        if cruise { bx(k, v(x * (w * 0.5 - 0.4), y + 1.4, z + 1.65), v(0.8, 2.7, 0.08), &white); }
                    }
                    bx(k, v(x * w * 0.5, y + 0.65, (a + b) * 0.5), v(0.05, 0.95, b - a), &if cruise { Mat::new(M_GLASS, [0.3, 0.42, 0.46]).layer(3) } else { white });
                }
                y += 2.9;
            }
            bridge(k, -half + len * 0.31, beam * 1.03, y - 2.9 * 1.0, 1.0);
            let n = if cruise { 1 } else if len > 170.0 { 3 } else { 2 };
            for i in 0..n {
                let z = if cruise { half - len * 0.27 } else { -len * 0.12 + i as f32 * len * 0.16 };
                funnel(k, v(0.0, y - 0.5, z), len * if cruise { 0.03 } else { 0.017 }, high * if cruise { 0.2 } else { 0.36 }, 0.22);
            }
            for x in [-1.0f32, 1.0] {
                for i in 0..((len / 22.0) as i32) {
                    boat(k, v(x * beam * 0.5, d + if cruise { 5.0 } else { 2.9 * decks as f32 + 0.8 }, -len * 0.2 + i as f32 * len * 0.55 / (len / 22.0)), 9.0);
                }
                sign(k, s, "shipping_line", v(x * (beam * 0.47 + 0.1), d * 0.45, -half + len * 0.26), v(0.0, 0.0, -x), Vec3::Y, d * 0.3, len * 0.2, &paint(if cruise { c0 } else { WHITE }));
            }
            if !cruise {
                for z in [-half + len * 0.14, half - len * 0.12] {
                    mast(k, v(0.0, d, z), high * 0.95, 0.5, &paint([0.7, 0.5, 0.28]));
                }
            }
        }
        "trawler" | "tugboat" => {
            let tug = kind == "tugboat";
            let hz = if tug { -len * 0.12 } else { -len * 0.15 };
            let top = house(k, hz, beam * 0.55, len * 0.26, d, if len > 20.0 { 2 } else { 1 }, 2.3);
            bx(k, v(0.0, top + 1.1, hz - len * 0.04), v(beam * 0.5, 2.2, len * 0.13), &white);
            bx(k, v(0.0, top + 1.45, hz - len * 0.04), v(beam * 0.51, 0.8, len * 0.125), &paint([0.05, 0.06, 0.08]));
            funnel(k, v(0.0, d, hz + len * 0.2), len * 0.035, (top - d) * 1.15, 0.0);
            mast(k, v(0.0, top + 2.2, hz), high - top - 2.4, 0.12, &white);
            if tug {
                for i in 0..9 {
                    let t = 0.06 + i as f32 * 0.1;
                    for x in [-1.0f32, 1.0] {
                        tube(k, v(x * (h.half(t) + 0.15), 0.3, -half + t * len), v(x * (h.half(t) + 0.15), d * 0.9, -half + t * len), 0.4, 0.4, 10, &paint([0.06, 0.06, 0.06]));
                    }
                }
                tube(k, v(-1.0, d + 0.7, len * 0.2), v(1.0, d + 0.7, len * 0.2), 0.6, 0.6, 14, &steel(YELLOW));
            } else {
                for x in [-1.0f32, 1.0] {
                    bar(k, v(x * beam * 0.36, d, half - len * 0.12), v(x * beam * 0.2, high * 0.62, half - len * 0.14), 0.22, &paint(c1));
                }
                bar(k, v(-beam * 0.24, high * 0.62, half - len * 0.14), v(beam * 0.24, high * 0.62, half - len * 0.14), 0.22, &paint(c1));
                tube(k, v(-beam * 0.25, d + 0.8, len * 0.2), v(beam * 0.25, d + 0.8, len * 0.2), 0.7, 0.7, 14, &Mat::new(M_PLASTER, [0.12, 0.36, 0.3]));
            }
            for x in [-1.0f32, 1.0] {
                sign(k, s, "shipping_line", v(x * (h.half(0.3) + 0.08), d * 0.5, -len * 0.2), v(0.0, 0.0, -x), Vec3::Y, d * 0.28, len * 0.25, &paint(WHITE));
            }
        }
        _ => {
            // steamers and motor freighters: a house amidships, holds with derricks fore and aft
            let steam = kind == "steamer";
            let hz = if steam { 0.0 } else { len * 0.12 };
            let top = house(k, hz, beam * 0.8, len * 0.17, d, if len > 90.0 { 3 } else { 2 }, 2.6);
            bridge(k, hz - len * 0.05, beam * 0.96, top, 1.0);
            funnel(k, v(0.0, top - 1.0, hz + len * 0.04), len * 0.018, high * if steam { 0.42 } else { 0.24 }, if steam { 0.08 } else { 0.0 });
            let spar = paint(if steam { [0.62, 0.44, 0.25] } else { [0.85, 0.75, 0.5] });
            for (z, n) in [(-half + len * 0.27, 0), (half - len * 0.2, 1)] {
                mast(k, v(0.0, d, z), high * if steam { 0.86 } else { 0.62 }, 0.42, &spar);
                for sg in [-1.0f32, 1.0] {
                    for x in [-1.0f32, 1.0] {
                        bar(k, v(x * 1.2, d + 2.2, z + sg * 0.6), v(x * beam * 0.18, d + high * 0.42, z + sg * len * 0.09), 0.26, &spar);
                        bar(k, v(x * beam * 0.18, d + high * 0.42, z + sg * len * 0.09), v(0.0, d + high * 0.58, z), 0.05, &steel(DARK));
                    }
                    let hzz = z + sg * len * 0.065;
                    if (hzz - hz).abs() > len * 0.12 {
                        bx(k, v(0.0, d + 0.6, hzz), v(beam * 0.42, 1.2, len * 0.075), &steel([0.4, 0.38, 0.34]));
                        bx(k, v(0.0, d + 1.28, hzz), v(beam * 0.44, 0.16, len * 0.08), &Mat::new(M_PLASTER, [0.35, 0.36, 0.3]));
                    }
                }
                let _ = n;
            }
            for x in [-1.0f32, 1.0] {
                for i in 0..2 {
                    boat(k, v(x * beam * 0.4, top + 0.9, hz + len * (0.02 + 0.06 * i as f32)), 7.0);
                }
                sign(k, s, "shipping_line", v(x * (h.half(0.1) + 0.12), d * 0.9, -half + len * 0.1), v(0.0, 0.0, -x), Vec3::Y, d * 0.24, len * 0.1, &paint(WHITE));
            }
        }
    }
    let _ = M_METAL;
}

/// A lifeboat in its davits.
fn boat(k: &mut Kb, c: Vec3, len: f32) {
    let ring = |t: f32| { let q = (1.0 - (t * 2.0 - 1.0).abs().powf(2.6)).max(0.05); (0..10).map(|i| { let a = i as f32 / 10.0 * TAU; c + v(a.sin() * 1.25 * q, -a.cos() * 1.0 * q.sqrt(), (t - 0.5) * len) }).collect::<Vec<_>>() };
    loft(k, &(0..=6).map(|i| ring(i as f32 / 6.0)).collect::<Vec<_>>(), |_, j| if (3..7).contains(&j) { paint([0.86, 0.35, 0.06]) } else { paint(WHITE) }, true);
}

fn wooden_ship(k: &mut Kb, kind: &str, s: &SiteItem, d: f32, sailing: bool) {
    let [beam, high, len] = s.size;
    let half = len * 0.5;
    let plank = Mat::new(M_TIMBER, match kind { "sailing" => [0.2, 0.14, 0.09], "dhow" => [0.46, 0.3, 0.17], "junk" => [0.4, 0.24, 0.14], _ => [0.38, 0.26, 0.16] });
    let dark = Mat::new(M_WOOD, [0.2, 0.15, 0.11]);
    let deck = Mat::new(M_WOOD, [0.6, 0.47, 0.32]);
    let spar = Mat::new(M_WOOD, [0.5, 0.36, 0.22]);
    let rope = Mat::new(M_WOOD, [0.3, 0.24, 0.17]);
    let c0 = s.col(0, [0.6, 0.15, 0.1]);
    let cloth = Mat::new(M_PLASTER, match kind { "junk" => [0.6, 0.34, 0.2], "cog" if s.seed % 2 == 0 => c0, _ => [0.82, 0.77, 0.66] });
    let sheer = match kind { "canoe" => [len * 0.035, len * 0.03], "roman" => [d * 0.5, d * 1.3], "junk" => [d * 0.6, d * 1.5], "sailing" => [d * 0.5, d * 0.9], "cog" => [d * 0.4, d * 0.5], _ => [d * 0.9, d * 0.6] };
    let h = Hull { len, beam, deck: d, draught: len * if kind == "canoe" { 0.03 } else { 0.095 }, fine: [0.42, 0.36], sheer, rake: len * if matches!(kind, "dhow" | "sailing" | "boat") { 0.07 } else { 0.03 }, transom: match kind { "junk" => 0.72, "sailing" => 0.62, "cog" => 0.5, "dhow" => 0.55, _ => 0.12 }, full: 1.7 };
    let band = Mat::new(M_TIMBER, match kind { "sailing" => [0.75, 0.62, 0.3], "roman" => c0, _ => [0.32, 0.21, 0.13] });
    h.draw(k, plank, Mat::new(M_TIMBER, if kind == "sailing" { [0.36, 0.24, 0.14] } else { [0.24, 0.17, 0.12] }), band, deck);
    // wales along the side
    for x in [-1.0f32, 1.0] {
        for i in 0..14 {
            let (a, b) = (0.03 + i as f32 / 14.0 * 0.95, 0.03 + (i + 1) as f32 / 14.0 * 0.95);
            let p = |t: f32| v(x * (h.half(t) + 0.04), h.top(t), -half + t * len);
            bar(k, p(a), p(b), 0.03 + len * 0.004, &dark);
        }
    }
    match kind {
        "canoe" => {
            for i in 0..4 {
                let z = -half * 0.5 + i as f32 * len * 0.17;
                bx(k, v(0.0, d * 0.9, z), v(beam * 0.9, 0.04, 0.22), &deck);
            }
            bar(k, v(beam * 0.2, d, -len * 0.1), v(beam * 0.4, d + 0.25, len * 0.18), 0.05, &spar);
            return;
        }
        "boat" => {
            for i in 0..3 {
                bx(k, v(0.0, d * 0.92, -half * 0.4 + i as f32 * len * 0.24), v(beam * 0.92, 0.05, 0.3), &deck);
            }
        }
        "roman" | "junk" | "sailing" | "dhow" => {
            // the raised stern with its cabin
            let q = if kind == "dhow" { 0.18 } else { 0.24 };
            let (w, y) = (h.half(0.93) * 2.0, h.top(0.9));
            bx(k, v(0.0, y + 0.9, half - len * q * 0.55), v(w.max(beam * 0.45), 1.8, len * q), &plank);
            bx(k, v(0.0, y + 1.85, half - len * q * 0.55), v(w.max(beam * 0.45) + 0.3, 0.12, len * q + 0.3), &deck);
            for i in 0..3 {
                bx(k, v((i as f32 - 1.0) * w * 0.27, y + 0.95, half - len * q * 0.05 + 0.03), v(w * 0.16, 0.7, 0.06), &Mat::new(M_GLOW, [1.0, 0.75, 0.4]).layer(64 + 10));
            }
            if kind == "roman" {
                // the goose neck at the stern
                let mut p = v(0.0, y + 1.9, half);
                for i in 1..6 {
                    let a = i as f32 * 0.42;
                    let n = v(0.0, y + 1.9 + a.sin() * len * 0.07, half + (1.0 - a.cos()) * len * 0.035);
                    bar(k, p, n, 0.28, &Mat::new(M_WOOD, [0.75, 0.6, 0.25]));
                    p = n;
                }
            }
        }
        "cog" => {
            for (z, w) in [(half - len * 0.12, 0.82), (-half + len * 0.12, 0.5)] {
                let y = h.top(if z > 0.0 { 0.9 } else { 0.1 }) + 1.5;
                bx(k, v(0.0, y, z), v(beam * w, 0.16, len * 0.2), &deck);
                for x in [-1.0f32, 1.0] {
                    for e in [-1.0f32, 1.0] {
                        bar(k, v(x * beam * w * 0.42, y - 1.6, z + e * len * 0.08), v(x * beam * w * 0.42, y, z + e * len * 0.08), 0.18, &spar);
                    }
                    for i in 0..5 {
                        bx(k, v(x * beam * w * 0.5, y + 0.5, z - len * 0.08 + i as f32 * len * 0.04), v(0.08, 0.9, len * 0.024), &plank);
                    }
                }
                for i in 0..4 {
                    for e in [-1.0f32, 1.0] {
                        bx(k, v((i as f32 - 1.5) * beam * w * 0.25, y + 0.5, z + e * len * 0.1), v(beam * w * 0.15, 0.9, 0.08), &plank);
                    }
                }
            }
        }
        _ => {}
    }
    // hatch and deck cargo
    if len > 14.0 {
        bx(k, v(0.0, d + 0.25, len * 0.06), v(beam * 0.34, 0.5, len * 0.12), &dark);
    }
    // masts and sails
    let mh = high - d;
    match kind {
        "sailing" => {
            for (z, q, n) in [(-half + len * 0.2, 0.9, 3), (len * 0.02, 1.0, 3), (half - len * 0.18, 0.72, 2)] {
                let foot = v(0.0, d, z);
                mast(k, foot, mh * q, 0.012 * len, &spar);
                shrouds(k, foot, mh * q, beam * 0.48, &rope);
                for i in 0..n {
                    let y = d + mh * q * (0.36 + 0.24 * i as f32);
                    let wide = beam * (2.1 - 0.45 * i as f32) * q;
                    square_sail(k, v(0.0, y, z - 0.3), wide, mh * q * 0.21, sailing, &cloth, &spar);
                }
            }
            bar(k, v(0.0, h.top(0.0) + 0.2, -half), v(0.0, h.top(0.0) + len * 0.1, -half - len * 0.18), 0.35, &spar);
            for f in [0.55, 0.85] {
                bar(k, v(0.0, h.top(0.0) + len * 0.1, -half - len * 0.18), v(0.0, d + mh * f, -half + len * 0.2), 0.04, &rope);
            }
            for x in [-1.0f32, 1.0] {
                for i in 0..((len * 0.5 / 3.0) as i32) {
                    let t = 0.24 + i as f32 * 3.0 / len;
                    bx(k, v(x * (h.half(t) + 0.02), d * 0.55, -half + t * len), v(0.1, 0.55, 0.6), &dark);
                }
            }
        }
        "dhow" | "boat" => {
            let z = -len * 0.08;
            let foot = v(0.0, d * 0.8, z);
            mast(k, foot, mh * 0.72, 0.09 + 0.006 * len, &spar);
            let (a, b) = (v(0.0, d + mh * 0.12, z - len * 0.34), v(0.0, d + mh, z + len * 0.26));
            tube(k, a, b, 0.09, 0.06, 8, &spar);
            if sailing {
                let c = v(beam * 0.2, d + mh * 0.1, z + len * 0.42);
                for i in 0..6 {
                    let (t, u) = (i as f32 / 6.0, (i + 1) as f32 / 6.0);
                    let bow = |t: f32| Vec3::X * (t * PI).sin() * len * 0.05;
                    for g in [1.0f32, -1.0] {
                        k.quad_uv([a.lerp(b, t), a.lerp(b, u), a.lerp(c, u) + bow(u), a.lerp(c, t) + bow(t)], [[t, 0.0], [u, 0.0], [u, 1.0], [t, 1.0]], Vec3::X * g, &cloth, [1.0; 4]);
                    }
                }
            } else {
                tube(k, a - Vec3::Y * 0.22, b - Vec3::Y * 0.22, 0.14, 0.12, 8, &cloth);
            }
        }
        "junk" => {
            for (z, q) in [(-half + len * 0.2, 0.7), (len * 0.05, 1.0), (half - len * 0.16, 0.55)] {
                mast(k, v(0.0, d, z), mh * q, 0.01 * len, &spar);
                // battened lug sails, up or lowered into a stack
                let n = 7;
                for i in 0..n {
                    let t = i as f32 / n as f32;
                    let y = d + if sailing { mh * q * (0.14 + 0.8 * t) } else { 1.4 + t * 1.1 };
                    let l = len * 0.24 * q * (1.0 - 0.25 * t);
                    bar(k, v(0.15, y, z - l * 0.35), v(0.15, y + if sailing { l * 0.1 } else { 0.0 }, z + l * 0.65), 0.07, &spar);
                    if sailing {
                        let l2 = len * 0.24 * q * (1.0 - 0.25 * (t + 1.0 / n as f32));
                        let y2 = y + mh * q * 0.8 / n as f32;
                        for g in [1.0f32, -1.0] {
                            k.quad_uv([v(0.12, y, z - l * 0.35), v(0.12, y + l * 0.1, z + l * 0.65), v(0.12, y2 + l2 * 0.1, z + l2 * 0.65), v(0.12, y2, z - l2 * 0.35)], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], Vec3::X * g, &cloth, [1.0; 4]);
                        }
                    }
                }
            }
        }
        _ => {
            let foot = v(0.0, d, -len * 0.03);
            mast(k, foot, mh, 0.013 * len, &spar);
            shrouds(k, foot, mh, beam * 0.48, &rope);
            square_sail(k, v(0.0, d + mh * 0.86, -len * 0.03 - 0.35), len * 0.6, mh * 0.6, sailing, &cloth, &spar);
            bar(k, foot + Vec3::Y * mh, v(0.0, h.top(0.0) + 0.5, -half), 0.05, &rope);
            bar(k, foot + Vec3::Y * mh, v(0.0, h.top(1.0) + 1.0, half), 0.05, &rope);
            if kind == "roman" {
                bar(k, v(0.0, d + 0.4, -half + len * 0.12), v(0.0, d + mh * 0.38, -half - len * 0.05), 0.2, &spar);
            }
        }
    }
    for x in [-1.0f32, 1.0] {
        sign(k, s, "shipping_line", v(x * (h.half(0.9) + 0.1), d * 1.05, half - len * 0.12), v(0.0, 0.0, -x), Vec3::Y, d * 0.22, len * 0.14, &paint([0.8, 0.65, 0.3]));
    }
}
