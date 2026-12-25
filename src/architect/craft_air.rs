//! Aircraft: bodies and wings from tables of real proportions, skinned smooth, painted in their owner's colours.

use super::super::kit::{Kb, Mat, M_PLASTER, M_WOOD};
use super::super::lettering::{self, Face};
use super::super::sitekit::{bar, paint, shift, steel, v, SiteItem, DARK, WHITE, YELLOW};
use super::skin::*;
use super::{plane, Engine, Plane};
use glam::{Mat3, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// How far a tail dragger's nose points up as it stands.
const SIT: f32 = 0.17;

const SEAL: [f32; 3] = [0.3, 0.31, 0.32];

pub fn aircraft(k: &mut Kb, kind: &str, s: &SiteItem) {
    match kind {
        "biplane" => biplane(k, s),
        "helicopter" => helicopter(k, s),
        "evtol" => evtol(k, s),
        "spaceplane" => spaceplane(k, s),
        _ => fixed(k, kind, s),
    }
}

/// The body of an aeroplane from the tables of its type: nose rows in radii, tail rows as shares of the tail's length.
fn body(kind: &str, p: &Plane, len: f32) -> Body {
    // distance, half width, crown, keel (radii from the middle line); then the same for the tail, distance 0 to 1
    let jet_nose: &[[f32; 4]] = &[[0.0, 0.0, -0.26, -0.26], [0.05, 0.25, -0.03, -0.5], [0.18, 0.44, 0.13, -0.67], [0.45, 0.64, 0.28, -0.82], [0.8, 0.79, 0.41, -0.92], [1.05, 0.855, 0.58, -0.955], [1.4, 0.915, 0.81, -0.98], [1.8, 0.955, 0.925, -0.995], [2.4, 0.985, 0.98, -1.0], [3.3, 1.0, 1.0, -1.0]];
    let jet_tail: &[[f32; 4]] = &[[0.0, 1.0, 1.0, -1.0], [0.12, 0.995, 1.0, -0.95], [0.3, 0.95, 0.99, -0.74], [0.5, 0.82, 0.965, -0.4], [0.7, 0.62, 0.92, -0.03], [0.88, 0.37, 0.84, 0.3], [1.0, 0.13, 0.72, 0.46]];
    let prop_nose: &[[f32; 4]] = &[[0.0, 0.0, -0.22, -0.22], [0.06, 0.24, 0.0, -0.45], [0.25, 0.46, 0.2, -0.66], [0.6, 0.66, 0.38, -0.83], [0.95, 0.78, 0.5, -0.91], [1.25, 0.85, 0.74, -0.95], [1.6, 0.9, 0.92, -0.98], [2.3, 0.97, 0.985, -1.0], [3.4, 1.0, 1.0, -1.0]];
    let prop_tail: &[[f32; 4]] = &[[0.0, 1.0, 1.0, -1.0], [0.2, 0.96, 1.0, -0.88], [0.45, 0.78, 0.96, -0.55], [0.7, 0.5, 0.85, -0.12], [0.9, 0.23, 0.7, 0.2], [1.0, 0.05, 0.56, 0.42]];
    let (nose, tail, from, boxy): (&[[f32; 4]], &[[f32; 4]], f32, f32) = match kind {
        "light" => (
            &[[0.0, 0.0, -0.05, -0.05], [0.03, 0.5, 0.2, -0.55], [0.3, 0.7, 0.32, -0.8], [1.9, 0.9, 0.44, -0.93], [2.45, 0.94, 0.52, -0.96], [3.4, 0.97, 1.0, -1.0], [4.0, 0.97, 1.08, -1.0], [6.2, 0.93, 1.05, -0.95]],
            &[[0.0, 0.93, 1.05, -0.95], [0.25, 0.7, 0.62, -0.72], [0.6, 0.38, 0.4, -0.3], [1.0, 0.08, 0.3, 0.02]], 0.52, 0.72),
        "trimotor" => (
            &[[0.0, 0.0, -0.2, -0.2], [0.03, 0.45, 0.2, -0.65], [0.5, 0.62, 0.35, -0.82], [0.95, 0.75, 0.42, -0.9], [1.25, 0.8, 0.9, -0.94], [2.2, 0.9, 1.0, -1.0], [4.0, 0.95, 1.0, -1.0]],
            &[[0.0, 0.95, 1.0, -1.0], [0.35, 0.8, 0.95, -0.7], [0.7, 0.48, 0.8, -0.2], [1.0, 0.08, 0.62, 0.2]], 0.55, 0.62),
        "airliner2" | "airliner4" => (prop_nose, prop_tail, 0.5, 1.0),
        "turboprop" => (prop_nose, jet_tail, 0.66, 0.97),
        _ => (jet_nose, jet_tail, 0.655, 1.0),
    };
    let (r, y) = (p.r, p.y);
    let long = len * if kind == "light" { 0.95 } else if p.jet() { 0.985 } else { 0.97 };
    let mut rows: Vec<[f32; 5]> = nose.iter().map(|q| [q[0] * r, q[1] * r, y + q[2] * r, y + q[3] * r, boxy]).collect();
    let last = rows[rows.len() - 1][0];
    let t0 = (len * from).max(last + r * 0.4);
    // (a straight tube has a row at each end, so the curve does not wander)
    rows.extend(tail.iter().map(|q| [t0 + q[0] * (long - t0), q[1] * r, y + q[2] * r, y + q[3] * r, if q[0] > 0.9 { 1.0 } else { boxy }]));
    Body::new(-len * 0.5, &rows)
}

/// Distances from the nose to draw a body at: close at the round nose and where it curves.
fn stations(len: f32, nose: f32, tail: f32, fine: usize, mid: usize, aft: usize) -> Vec<f32> {
    let mut d: Vec<f32> = (0..=fine).map(|i| nose * (i as f32 / fine as f32).powf(1.7)).collect();
    d.extend(steps(nose, tail, mid).into_iter().skip(1));
    d.extend(steps(tail, len, aft).into_iter().skip(1));
    d
}

/// The panes of an airliner's cockpit, in radii from the body's middle line and the nose.
fn cockpit<'a>(b: &'a Body, r: f32, y: f32, old: bool, m: Mat) -> Vec<Area<'a>> {
    let z0 = b.z0;
    let front = move |p: Vec3| Vec2::new(p.x.abs(), p.y - y);
    let side = move |p: Vec3| Vec2::new(p.z - z0, p.y - y);
    let up = |c: &[[f32; 2]]| c.iter().map(|q| [q[0] * r, q[1] * r]).collect::<Vec<_>>();
    // (the nose is steep there: keep the side panes off the front and the front ones off the crown)
    let ahead = move |p: Vec3| p.z - z0 - 2.0 * r;
    let beside = move |q: f32| move |p: Vec3| q * r - p.x.abs();
    if old {
        // a vee of flat panes over a short nose
        vec![
            pane_area(m, front, &up(&[[0.05, 0.54], [0.5, 0.5], [0.47, 0.76], [0.05, 0.86]]), ahead),
            pane_area(m, side, &up(&[[1.36, 0.47], [1.84, 0.47], [1.78, 0.74], [1.46, 0.74]]), beside(0.45)),
        ]
    } else {
        vec![
            pane_area(m, front, &up(&[[0.035, 0.46], [0.6, 0.385], [0.545, 0.7], [0.035, 0.8]]), ahead),
            pane_area(m, side, &up(&[[1.2, 0.34], [1.62, 0.33], [1.62, 0.64], [1.5, 0.66]]), beside(0.62)),
            pane_area(m, side, &up(&[[1.68, 0.33], [2.12, 0.36], [2.0, 0.54], [1.68, 0.64]]), beside(0.6)),
        ]
    }
}

fn fixed(k: &mut Kb, kind: &str, s: &SiteItem) {
    let [_, _, len] = s.size;
    let p = plane(kind, s.size);
    let (r, y0, half) = (p.r, p.y, len * 0.5);
    let jet = p.jet();
    let b = body(kind, &p, len);
    let long = b.len;
    let wide = matches!(kind, "wide" | "freighter");
    let bare = matches!(kind, "trimotor" | "airliner2") || kind == "airliner4" && s.seed % 2 == 0;
    let (c0, c1) = (mute(s.col(0, [0.1, 0.2, 0.5])), mute(s.col(1, [0.8, 0.15, 0.1])));
    let white = [0.9, 0.905, 0.9];
    let skin = if kind == "trimotor" { steel([0.72, 0.73, 0.75]).layer(1) } else if bare { alloy([0.86, 0.87, 0.88]) } else { gloss(white) };
    let (g0, g1) = (gloss(c0), gloss(c1));
    let grey = gloss([0.66, 0.68, 0.7]);
    // ---- paint: six liveries
    let scheme = if kind == "light" { 6 } else if bare || kind == "airliner4" { 1 } else if kind == "freighter" { [0, 3][s.seed as usize % 2] } else { [0, 1, 2, 3, 4, 0][s.seed as usize % 6] };
    // (the cheat line runs level behind the nose and droops to its tip)
    let line = |z: f32| { let d = (z + half) / r; y0 + r * (0.03 - 0.28 * (1.0 - d / 2.6).max(0.0).powi(2)) };
    let mut areas: Vec<Area> = if kind == "light" { light_glass(r, y0, half) } else { cockpit(&b, r, y0, !jet, pane()) };
    if !p.tail_dragger && kind != "light" {
        // the open bay of the nose wheel
        let z = -half + len * nose_leg(kind);
        let (w, l) = if wide { (0.55, 1.0) } else { (0.36, 0.75) };
        areas.push(pane_area(gap(), |q: Vec3| Vec2::new(q.x, q.z), &[[-w, z + 0.1 - l], [w, z + 0.1 - l], [w, z + 0.1 + l], [-w, z + 0.1 + l]], move |q| q.y - y0));
    }
    match scheme {
        0 => {
            // the tail's colour sweeps down over the rear body
            areas.push(area(g0, move |q| half - len * 0.215 - (q.y - y0) * 1.25 - q.z));
            areas.push(area(g1, move |q| half - len * 0.232 - (q.y - y0) * 1.25 - q.z));
            areas.push(area(grey, move |q| q.y - (y0 - r * 0.52)));
        }
        1 => {
            let to = move |h: f32, m: Mat| area(m, move |q: Vec3| q.y - line(q.z) - r * h);
            areas.push(to(-0.1, if bare { skin } else { grey }));
            areas.push(to(-0.02, g1));
            areas.push(to(0.03, gloss(white)));
            areas.push(to(0.36, g0));
            if bare { areas.push(area(gloss(white), move |q| line(q.z) + r * 0.2 - q.y)); }
        }
        2 => {
            // a coloured belly that climbs to the tail
            let e = move |z: f32| { let t = ((z + half) / len - 0.42).max(0.0) / 0.58; y0 - r * 0.5 + r * 2.1 * t.powf(1.8) };
            areas.push(area(g0, move |q| q.y - e(q.z)));
            areas.push(area(g1, move |q| q.y - e(q.z) - r * 0.09));
        }
        3 => {
            // plain white, a grey belly and a thin line
            areas.push(area(grey, move |q| q.y - (y0 - r * 0.5)));
            areas.push(area(g0, move |q| q.y - (y0 - r * 0.44)));
        }
        4 => {
            // the front in colour, thrown back in a curve
            areas.push(area(g0, move |q| q.z + half - len * 0.2 - (q.y - y0) * 1.1 + ((q.y - y0) / r).powi(2) * r * 0.9));
            areas.push(area(g1, move |q| q.z + half - len * 0.215 - (q.y - y0) * 1.1 + ((q.y - y0) / r).powi(2) * r * 0.9));
            areas.push(area(grey, move |q| q.y - (y0 - r * 0.52)));
        }
        _ => {
            for (h, m) in [(-0.5, skin), (-0.43, g1), (-0.36, skin), (-0.12, g0)] { areas.push(area(m, move |q| q.y - y0 - r * h - (q.z + half) * 0.03)); }
        }
    }
    let n = if kind == "light" { 28 } else if jet { 44 } else { 32 };
    let ds = if jet { stations(long, r * 3.2, len * 0.655, 17, 12, 13) } else if kind == "light" { stations(long, 3.6, len * 0.52, 20, 3, 8) } else { stations(long, r * 3.4, len * 0.5, 17, 6, 12) };
    if kind == "trimotor" {
        // corrugated sheet runs along it, so the ribs repeat round the body
        let f = |a: f32, d: f32| b.p(d, a);
        let out = |_: f32, _: f32, q: Vec3| v(q.x, q.y - b.mid(q.z - b.z0), if q.z < b.z0 + 0.1 { -0.3 } else { 0.0 });
        Skin { f: &f, out: &out, m: skin, areas: &areas, tone: None, uv: &|a, _, q| [a * r * 0.8, q.z + 20.0] }.draw(k, &steps(0.0, TAU, n), &ds);
    } else {
        b.draw(k, &ds, n, skin, &areas, None);
    }
    drop(areas);
    // the tail end: an exhaust in the cone of a jet
    if jet {
        let e = v(0.0, b.mid(long), b.z0 + long);
        let er = r * 0.13;
        lathe(k, e, Vec3::Z, &[[0.0, er], [0.05, er * 0.8], [-0.25, er * 0.78]], 12, &alloy([0.3, 0.29, 0.28]));
        lathe(k, e, Vec3::Z, &[[-0.2, er * 0.8], [-0.2, 0.0]], 12, &gap());
    }
    if jet || kind == "turboprop" || !bare {
        // frames where the body's sections are joined
        let soft = blend(gloss(white), gloss([0.35, 0.36, 0.38]), 0.55);
        if kind != "light" {
            for t in [r * 2.75 / len, 0.24, 0.345, 0.5, 0.645, 0.76, 0.86] { b.hoop(k, t * len, n, 0.014, 0.004, &soft); }
        }
    } else if bare && kind != "trimotor" {
        for i in 1..16 { b.hoop(k, i as f32 / 16.5 * long, 24, 0.02, 0.004, &alloy([0.55, 0.56, 0.58])); }
    }
    cabin(k, kind, s, &b, &p, bare, if scheme == 4 { white } else { c0 }, scheme);
    // ---- wings
    let roots = wings(k, kind, s, &b, &p, bare, c0);
    // ---- tail
    tail(k, kind, s, &b, &p, bare, c0, c1);
    if !bare && kind != "light" {
        // aerials, beacons, the drain mast
        for (d, sg) in [(0.22, 1.0f32), (0.3, -1.0), (0.42, 1.0)] {
            let [_, c, q, _] = b.at(d * len);
            let y = if sg > 0.0 { c } else { q } - sg * 0.03;
            let z = b.z0 + d * len;
            let up = Vec3::Y * sg;
            let f = Foil::new(&[rib(v(0.0, y, z), 0.42, 0.13, Vec3::X), rib(v(0.0, y, z + 0.2) + up * 0.36, 0.2, 0.12, Vec3::X)], 0.0).fine(3);
            f.draw(k, gloss(white), &[], &side_uv);
        }
        if jet {
            // the hump over the satellite dish
            let h = Body::new(b.z0 + len * 0.55, &[[0.0, 0.0, y0 + r * 0.98, y0 + r * 0.96, 1.0], [0.5, 0.35, y0 + r + 0.13, y0 + r * 0.9, 1.0], [1.4, 0.5, y0 + r + 0.2, y0 + r * 0.9, 1.0], [2.9, 0.22, y0 + r + 0.08, y0 + r * 0.9, 1.0], [3.6, 0.02, y0 + r * 0.98, y0 + r * 0.95, 1.0]]);
            h.draw(k, &steps(0.0, 3.6, 8), 12, gloss(white), &[], None);
        }
        for (d, sg) in [(0.46, 1.0f32), (0.4, -1.0)] {
            let [_, c, q, _] = b.at(d * len);
            lathe(k, v(0.0, if sg > 0.0 { c } else { q - if jet { r * 0.1 } else { 0.0 } }, b.z0 + d * len), Vec3::Y * sg, &[[-0.03, 0.1], [0.05, 0.09], [0.11, 0.04], [0.12, 0.0]], 8, &lamp([0.9, 0.08, 0.04]));
        }
    }
    // ---- wheels
    gear(k, kind, &b, &p, roots, s);
    if p.tail_dragger {
        // it sits on its tail: turn about the main wheels and set it back on the ground
        let rm = Mat3::from_rotation_x(SIT);
        let piv = v(0.0, 0.5, -half * 0.4);
        shift(k, 0, rm, piv - rm * piv);
    }
    super::settle(k);
}

/// Where the nose leg stands, as a share of the length.
fn nose_leg(kind: &str) -> f32 {
    match kind { "turboprop" => 0.085, "airliner4" => 0.1, _ => 0.115 }
}

/// Liveries in the muted tones real paint has.
fn mute(c: [f32; 3]) -> [f32; 3] {
    let l = c[0] * 0.3 + c[1] * 0.55 + c[2] * 0.15;
    c.map(|x| (l + (x - l) * 0.86) * 0.92)
}

/// The windows of a small high-winged aeroplane.
fn light_glass<'a>(r: f32, y0: f32, half: f32) -> Vec<Area<'a>> {
    let m = pane();
    let side = move |p: Vec3| Vec2::new(p.z + half, (p.y - y0) / r);
    let beside = move |q: f32| move |p: Vec3| q * r - p.x.abs();
    vec![
        pane_area(m, move |p: Vec3| Vec2::new(p.x.abs(), p.z + half), &[[-0.56, 1.55], [0.56, 1.55], [0.47, 2.1], [-0.47, 2.1]], move |p| y0 + r * 0.44 - p.y),
        pane_area(m, side, &[[1.78, 0.46], [2.66, 0.34], [2.66, 0.94], [2.16, 0.94]], beside(0.62)),
        pane_area(m, side, &[[2.72, 0.34], [3.55, 0.38], [3.45, 0.92], [2.72, 0.94]], beside(0.55)),
        pane_area(m, side, &[[3.68, 0.42], [4.3, 0.5], [3.75, 0.9], [3.62, 0.9]], beside(0.45)),
    ]
}

/// Cabin windows, doors and the owner's name.
#[allow(clippy::too_many_arguments)]
fn cabin(k: &mut Kb, kind: &str, s: &SiteItem, b: &Body, p: &Plane, bare: bool, ink: [f32; 3], scheme: u32) {
    let len = s.size[2];
    let (r, y0) = (p.r, p.y);
    let jet = p.jet();
    let wide = kind == "wide";
    let ridge = gloss([0.32, 0.33, 0.34]);
    if kind == "light" {
        for x in [-1.0f32, 1.0] {
            b.door(k, x, [2.2, y0 + r * 0.02], [0.5, r * 0.95], 0.12, 0.012, &ridge);
            b.door(k, x, [0.75, y0 - r * 0.1], [0.5, r * 0.3], 0.06, 0.01, &ridge);
            b.words(k, x, [len * 0.66, y0 - r * 0.22], &tail_number(s), Face::Sans, 0.24, 1.6, &gloss(ink));
        }
        return;
    }
    let doors: &[f32] = match kind { "wide" => &[0.14, 0.3, 0.6, 0.775], "freighter" => &[0.14], "narrow" => &[0.14, 0.775], "turboprop" => &[0.15, 0.72], "airliner4" => &[0.14, 0.62], "trimotor" => &[0.52], _ => &[0.6] };
    let dw = if jet { 0.45 } else { 0.38 };
    let sill = y0 - r * if wide || kind == "freighter" { 0.12 } else { 0.32 };
    let dh = if jet { 0.95 } else { 0.8f32.min(r * 0.72) };
    for x in [-1.0f32, 1.0] {
        for (i, t) in doors.iter().enumerate() {
            if !jet && x > 0.0 && i > 0 { continue; }
            b.door(k, x, [t * len, sill + dh], [dw, dh], 0.16, 0.028, &ridge);
            b.window(k, x, [t * len, y0 + r * 0.26], [0.09, 0.12], 0.008, &pane());
            // the handle's recess
            b.window(k, x, [t * len + dw * 0.55, sill + dh * 0.85], [0.1, 0.05], 0.007, &gloss([0.4, 0.41, 0.42]));
        }
        if kind != "freighter" {
            let (pitch, a, h) = if jet { (0.533, 0.115, 0.17) } else if kind == "turboprop" { (0.76, 0.13, 0.19) } else { (0.98, 0.19, 0.17) };
            let wy = y0 + r * if wide { 0.2 } else { 0.21 };
            let (d0, d1) = (len * if jet { 0.163 } else { 0.2 }, len * if jet { 0.765 } else if kind == "turboprop" { 0.7 } else { 0.64 });
            let mut d = d0;
            let mut i = 0u64;
            while d < d1 {
                if doors.iter().all(|t| (t * len - d).abs() > dw + a + 0.06) {
                    // the surround, then the pane; a few blinds are down
                    let q = noise(s.seed, i * 2 + (x > 0.0) as u64);
                    b.window(k, x, [d, wy], [a + 0.028, h + 0.028], 0.006, &if bare { alloy([0.6, 0.61, 0.62]) } else { gloss([0.7, 0.71, 0.72]) });
                    let m = if q < 0.16 { paint([0.74, 0.73, 0.7]) } else { lit([0.95, 0.86, 0.66], q < 0.8) };
                    b.window(k, x, [d, wy], [a, h], 0.011, &m);
                }
                d += pitch;
                i += 1;
            }
            if kind == "narrow" {
                for o in [0.405, 0.43] { b.door(k, x, [o * len, y0 + r * 0.17], [0.26, 0.5], 0.1, 0.02, &ridge); }
            }
        } else {
            // the side cargo door, and plugs where a passenger type has its doors
            if x < 0.0 { b.door(k, x, [len * 0.235, y0 + r * 0.22], [1.8, r * 0.52], 0.2, 0.035, &ridge); }
        }
        if jet {
            // holds under the floor (starboard), service panels, static ports
            if x > 0.0 { for t in [0.24, 0.67] { b.door(k, x, [t * len, y0 - r * 0.56], [if wide { 1.35 } else { 0.9 }, r * 0.26], 0.12, 0.022, &ridge); } }
            b.window(k, x, [len * 0.085, y0 - r * 0.2], [0.13, 0.13], 0.007, &alloy([0.6, 0.61, 0.62]));
            for j in 0..3 {
                // probes under the cockpit windows
                let (d, y) = (r * (0.95 + j as f32 * 0.12), y0 - r * (0.12 + 0.13 * j as f32));
                let a = b.angle(d, y);
                let (q, n) = (b.p(d, a), b.n(d, a));
                let mir = v(x, 1.0, 1.0);
                pipe(k, &[q * mir, (q + n * 0.1) * mir, (q + n * 0.12 - Vec3::Z * 0.14) * mir], 0.018, 4, &alloy([0.4, 0.4, 0.4]));
            }
        }
        // the name over the windows
        let h = r * if jet { 0.4 } else { 0.34 };
        let face = lettering::face_for(s.year, &s.region, "airline", s.seed);
        let at = [len * if jet { 0.31 } else { 0.38 }, y0 + r * if jet { 0.46 } else { 0.44 }];
        let ink = if scheme == 4 { mute(s.col(0, [0.1, 0.2, 0.5])) } else { ink };
        b.words(k, x, at, &s.text, face, h, len * 0.27, &gloss(ink));
        if kind != "trimotor" { b.words(k, x, [len * 0.8, y0 + r * if jet { 0.35 } else { 0.42 }], &tail_number(s), Face::Sans, r * 0.13 + 0.06, 3.0, &gloss(if scheme == 0 { white(c_lum(ink)) } else { [0.12, 0.13, 0.15] })); }
    }
}

fn c_lum(c: [f32; 3]) -> f32 {
    c[0] * 0.3 + c[1] * 0.55 + c[2] * 0.15
}
/// Ink that shows on a ground of this lightness.
fn white(l: f32) -> [f32; 3] {
    if l < 0.55 { [0.9, 0.9, 0.9] } else { [0.1, 0.11, 0.13] }
}

/// The registration.
fn tail_number(s: &SiteItem) -> String {
    let q = |i: u64, n: f32| (noise(s.seed ^ s.text.len() as u64, 700 + i) * n) as u32;
    let l = |i: u64| (b'A' + q(i, 25.9) as u8) as char;
    match s.region.as_str() {
        "western_europe" | "britain" => format!("G-{}{}{}{}", l(0), l(1), l(2), l(3)),
        "east_asia" => format!("JA{}{}{}{}", q(0, 9.9), q(1, 9.9), l(2), l(3)),
        _ => format!("N{}{}{}{}{}", 1 + q(0, 8.9), q(1, 9.9), q(2, 9.9), l(3), l(4)),
    }
}

/// Both wings with their engines. Returns where the main legs hang: distance out, height of the wing there, z.
fn wings(k: &mut Kb, kind: &str, s: &SiteItem, b: &Body, p: &Plane, bare: bool, c0: [f32; 3]) -> Vec3 {
    let [span, _, len] = s.size;
    let (r, y0, hs) = (p.r, p.y, span * 0.5);
    let jet = p.jet();
    let root = b.z0 + p.at * len;
    let wy = y0 + p.high * r * if kind == "light" { 1.02 } else if p.high > 0.0 { 0.98 } else { 0.8 };
    let sharklet = jet && s.tech > 7.7;
    let (cr, ct) = (p.chord[0], p.chord[1]);
    // ribs of the right wing: at the body, at the kink of a jet's trailing edge, at the tip
    let le = |f: f32| v(f * hs, wy + p.rise * f.powf(if jet { 1.35 } else { 1.0 }), root + p.sweep * (f - r * 0.5 / hs).max(0.0));
    let f0 = if p.high > 0.0 { 0.0 } else { r * 0.45 / hs };
    let mut ribs = vec![];
    if jet {
        let kink = 0.37;
        let end = if sharklet { 0.965 } else { 0.99 };
        for f in [f0, r * 1.02 / hs, 0.25, kink, 0.55, 0.75, end] {
            // straight across behind to the kink, then tapering
            let te0 = le(0.1).z + cr * 0.99;
            let ck = te0 - le(kink).z + 0.02 * cr;
            let c = if f < kink { te0 + (f / kink) * 0.02 * cr - le(f).z } else { ck + (ct - ck) * ((f - kink) / (1.0 - kink)) };
            ribs.push(rib(le(f), c, 0.15 - 0.045 * f, Vec3::Y));
        }
        if sharklet {
            // the tip turns up in one curve
            let t = le(end);
            let c = ribs[ribs.len() - 1].chord;
            let h = span * 0.066;
            for (a, o, up) in [(0.45f32, 0.012, 0.18), (1.0, 0.022, 0.5), (1.33, 0.0265, 1.0), (1.36, 0.029, 1.55)] {
                let q = up / 1.55;
                ribs.push(rib(t + v(span * o * 0.8, h * q, (h * q + span * o * 0.6) * 0.85), c * (1.0 - 0.6 * q.powf(0.8)), 0.095, v(-a.sin(), a.cos(), 0.0)));
            }
        }
    } else {
        let taper: &[f32] = match kind { "light" => &[0.0, 0.5, 0.98], "turboprop" => &[0.0, 0.3, 0.55, 0.98], "trimotor" => &[0.0, 0.35, 0.65, 0.97], _ => &[0.06, 0.35, 0.65, 0.97] };
        for f in taper {
            // the light one and the turboprop are straight inboard
            let g = match kind { "light" | "turboprop" => ((f - 0.45) / 0.55).max(0.0), _ => *f };
            let c = cr + (ct - cr) * g;
            let mut l = le(*f);
            if matches!(kind, "light" | "turboprop") { l.z = root + p.sweep * g; }
            ribs.push(rib(l, c, if kind == "trimotor" { 0.17 } else { 0.155 - 0.04 * f }, Vec3::Y));
        }
    }
    let foil = Foil::new(&ribs, if jet { 0.012 } else { 0.022 }).fine(if jet { 9 } else { 7 });
    let body_c = if kind == "trimotor" { steel([0.7, 0.71, 0.73]).layer(1) } else if bare { alloy([0.84, 0.85, 0.86]) } else if kind == "light" { gloss([0.9, 0.905, 0.9]) } else { plates([0.66, 0.68, 0.7]) };
    let first = k.m.vertices.len();
    let i0 = k.m.indices.len();
    let last = foil.ribs.len() as f32 - 4.0;
    {
        let edge = alloy([0.86, 0.87, 0.89]);
        // slats of bare metal, rubber boots before the jets
        let nose = move |f: &Foil, u: f32, q: Vec3| { let g = f.at(u); (q.z - g.le.z) - g.chord * 0.055 };
        let fr = &foil;
        let u_of = move |q: Vec3| { let mut u = 0.0; for i in 0..fr.ribs.len() - 1 { let (a, b) = (fr.ribs[i].le.x, fr.ribs[i + 1].le.x); if q.x >= a { u = i as f32 + ((q.x - a) / (b - a).max(1e-3)).clamp(0.0, 1.0); } } u };
        let hs2 = hs * 0.93;
        let gc = gloss(c0);
        let ty = wy + p.rise + span * 0.012;
        let areas = if kind == "trimotor" { vec![] } else {
            let mut a = vec![];
            if sharklet { a.push(area(gc, move |q: Vec3| (ty - q.y).max(hs2 - q.x))); }
            a.push(area(if kind == "turboprop" { rubber() } else { edge }, move |q: Vec3| nose(fr, u_of(q), q).max(q.x - hs2).max(r * 0.9 - q.x)));
            a
        };
        // (corrugations run fore and aft)
        let uv = |_: f32, _: f32, q: Vec3| if kind == "trimotor" { [q.x, q.z] } else { [q.z * 0.6 + 100.0, q.x * 0.6 + 100.0] };
        foil.draw(k, body_c, &areas, &uv);
    }
    // slats, flaps, ailerons and spoilers: the gaps between them and the wing
    let seam = if kind == "light" { gloss([0.5, 0.51, 0.52]) } else { paint([0.2, 0.205, 0.21]) };
    let w = if kind == "light" { 0.012 } else { 0.03 };
    if jet {
        for top in [true, false] {
            foil.line(k, &[(1.2, 0.12), (last - 0.1, 0.13)], top, w, &seam);
            foil.line(k, &[(1.1, 0.76), (3.0, 0.7), (last - 0.12, 0.72)], top, w, &seam);
        }
        for u in [2.15f32, 3.0, 4.0, 4.75, last - 0.12] { foil.line(k, &[(u.min(last - 0.05), 0.72), (u.min(last - 0.05), 0.985)], true, w, &seam); }
        for u in [2.2f32, 3.05, 4.05, 5.05] { foil.line(k, &[(u, 0.012), (u, 0.125)], true, w, &seam); }
        foil.line(k, &[(3.1, 0.58), (5.0, 0.6)], true, w * 0.7, &seam);
        for i in 0..6 { let u = 3.1 + i as f32 * 0.38; foil.line(k, &[(u, 0.59), (u, 0.7)], true, w * 0.7, &seam); }
        // fairings of the flap tracks hang behind the wing
        for u in if wide_kind(kind) { &[1.75f32, 3.35, 4.1, 4.85][..] } else { &[1.8f32, 3.5, 4.4][..] } {
            let g = foil.at(*u);
            let l = 1.0 + g.chord * 0.42;
            let q = foil.p(*u, -(0.62f32).sqrt());
            let f = Body::new(q.z - l * 0.28, &[[0.0, 0.0, 0.0, -0.02, 1.0], [l * 0.12, l * 0.03, 0.05, -l * 0.045, 1.0], [l * 0.42, l * 0.048, 0.08, -l * 0.095, 0.9], [l * 0.75, l * 0.035, 0.03, -l * 0.085, 0.9], [l, 0.01, -l * 0.045, -l * 0.055, 1.0]]);
            let from = k.m.vertices.len();
            f.draw(k, &steps(0.0, l, 8), 10, plates([0.68, 0.7, 0.72]), &[], None);
            shift(k, from, Mat3::IDENTITY, v(q.x, q.y + 0.02, 0.0));
        }
        // wicks that bleed off static, at the trailing edge
        for u in [4.4f32, 5.0, 5.6] { let q = foil.p(u.min(last), 1.0); pipe(k, &[q, q + v(0.0, -0.01, 0.16)], 0.006, 3, &paint(DARK)); }
    } else {
        let (a, bb, c) = match kind { "light" => (0.25, 1.0, 1.9), "turboprop" => (0.4, 1.9, 2.85), _ => (0.35, 1.55, 2.85) };
        for top in [true, false] { foil.line(k, &[(a, 0.74), (c, 0.74)], top, w, &seam); }
        for u in [a, bb, c] { foil.line(k, &[(u, 0.74), (u, 0.985)], true, w, &seam); }
    }
    // the lamps at the tip: red to port, green to starboard is drawn when the other wing is made
    let tip = foil.at(last);
    let lamp_at = if sharklet { foil.at(6.0) } else { tip };
    {
        let q = lamp_at.le + v(if sharklet { 0.05 } else { 0.1 }, 0.0, lamp_at.chord * 0.1);
        lathe(k, q, v(0.6, 0.0, -0.8), &[[-0.06, 0.055], [0.03, 0.05], [0.07, 0.025], [0.08, 0.0]], 8, &lamp([0.05, 0.9, 0.3]));
    }
    // engines
    for (f, e) in &p.engines {
        if *f == 0.0 { continue; }
        let x = f * hs;
        let mut u = 0.0;
        for i in 0..ribs.len() - 1 { let (a, c) = (ribs[i].le.x, ribs[i + 1].le.x); if x >= a { u = i as f32 + ((x - a) / (c - a)).clamp(0.0, 1.0); } }
        let g = foil.at(u);
        match *e {
            Engine::Jet(er) => {
                let c = v(x, (g.le.y - er * 1.2 - g.chord * 0.015).max(er + 0.55), g.le.z - er * 2.55);
                turbofan(k, c, er, s, c0);
                // the pylon: from the top of the cowl to the wing's underside
                let py = Foil::open(&[rib(v(x, c.y + er * 0.86, c.z + er * 0.75), er * 4.3, 0.1, Vec3::X), rib(v(x, c.y + er * 1.04, c.z + er * 0.95), er * 4.1, 0.1, Vec3::X), rib(v(x, g.le.y + 0.02, g.le.z - er * 0.12), g.chord * 0.62, 0.1, Vec3::X)]);
                py.draw(k, gloss([0.86, 0.865, 0.86]), &[], &side_uv);
            }
            Engine::Prop(er) => {
                let up = if p.high > 0.0 { -er * 0.45 } else { er * 0.12 };
                let c = v(x, g.le.y + up + if kind == "trimotor" { -er * 1.7 } else { 0.0 }, g.le.z - er * 2.3);
                piston(k, kind, c, er, g.chord, bare, c0);
                if kind == "trimotor" {
                    for z in [0.25f32, 1.3] { for q in [-0.5f32, 0.5] { bar(k, c + v(q * er * 0.5, er * 0.6, z), v(x + q, g.le.y - 0.05, g.le.z + z), 0.06, &alloy([0.6, 0.6, 0.62])); } }
                }
            }
        }
    }
    // wing-body fairing of the jets and the gear pod of the high wing
    let gx = if kind == "light" { 1.12 } else if p.high > 0.0 && kind == "turboprop" { r * 1.28 } else if kind == "trimotor" { r * 2.1 } else if wide_kind(kind) { span * 0.0886 } else if jet { span * 0.106 } else { p.engines[p.engines.len().min(2) - 1].0.min(0.25) * hs };
    let gz = match kind { "light" => root + 0.95, "trimotor" => root + 0.6, "airliner2" => root + 0.25, "airliner4" => root + cr * 0.62, "turboprop" => root + cr * 0.68, _ => root + cr * 0.86 };
    if kind == "light" {
        // the strut
        let a = v(r * 0.8, y0 - r * 0.72, root + 0.55);
        let q = foil.p(0.9, -(0.32f32).sqrt());
        let st = Foil::open(&[rib(a, 0.13, 0.35, Vec3::X), rib(q + v(0.0, 0.03, -0.05), 0.13, 0.35, Vec3::X)]);
        st.draw(k, gloss([0.9, 0.905, 0.9]), &[], &side_uv);
    }
    mirror(k, first, i0);
    if jet {
        let (z, l) = (root - r * 0.75, cr + r * 1.9);
        let f = Body::new(z, &[[0.0, 0.05, y0 - r * 0.9, y0 - r * 0.98, 0.85], [l * 0.1, r * 0.62, y0 - r * 0.6, y0 - r * 1.05, 0.85], [l * 0.28, r * 1.02, y0 - r * 0.32, y0 - r * 1.11, 0.8], [l * 0.62, r * 1.03, y0 - r * 0.32, y0 - r * 1.11, 0.8], [l * 0.85, r * 0.7, y0 - r * 0.62, y0 - r * 1.04, 0.85], [l, r * 0.1, y0 - r * 0.9, y0 - r * 0.97, 0.9]]);
        f.draw(k, &steps(0.0, l, 14), 32, gloss([0.66, 0.68, 0.7]), &[], None);
        // ram air inlets and the wheel bay under it
        for x in [-1.0f32, 1.0] { plate(k, v(x * r * 0.35, y0 - r * 1.03, z + l * 0.13), v(r * 0.14, 0.0, 0.0), v(0.0, -0.1, -0.16), &gap()); }
    } else if kind == "turboprop" {
        let f = Body::new(root - r * 0.7, &[[0.0, 0.05, y0 + r * 0.95, y0 + r * 0.9, 0.8], [r * 0.6, r * 0.62, y0 + r * 1.12, y0 + r * 0.6, 0.8], [r * 2.2, r * 0.72, y0 + r * 1.16, y0 + r * 0.6, 0.8], [r * 3.6, r * 0.05, y0 + r * 0.98, y0 + r * 0.9, 0.9]]);
        f.draw(k, &steps(0.0, r * 3.6, 9), 20, gloss([0.9, 0.905, 0.9]), &[], None);
        for x in [-1.0f32, 1.0] {
            let f = Body::new(gz - r * 1.6, &[[0.0, 0.02, y0 - r * 0.72, y0 - r * 0.76, 0.85], [r * 0.7, r * 0.34, y0 - r * 0.42, y0 - r * 1.08, 0.85], [r * 2.0, r * 0.38, y0 - r * 0.42, y0 - r * 1.1, 0.85], [r * 3.4, r * 0.03, y0 - r * 0.72, y0 - r * 0.8, 0.9]]);
            let from = k.m.vertices.len();
            f.draw(k, &steps(0.0, r * 3.4, 9), 16, gloss([0.9, 0.905, 0.9]), &[], None);
            shift(k, from, Mat3::IDENTITY, v(x * r * 0.92, 0.0, 0.0));
        }
    }
    if let Some((_, Engine::Prop(er))) = p.engines.iter().find(|e| e.0 == 0.0) {
        if kind == "light" {
            let c = v(0.0, y0 - r * 0.05, b.z0 - 0.02);
            for x in [-1.0f32, 1.0] { disc(k, v(x * r * 0.4, y0 - r * 0.12, b.z0 + 0.035), Vec3::X * 0.13, Vec3::Y * 0.1, -Vec3::Z, 8, 0.6, &gap()); }
            propeller(k, c, 0.95, 2, 0.13, 0.15, g_white());
        } else {
            piston(k, kind, v(0.0, y0 - r * 0.2, b.z0 - er * 0.75), *er, 0.0, bare, c0);
        }
    }
    v(gx, wy, gz)
}

fn g_white() -> Mat {
    gloss([0.88, 0.885, 0.88])
}
fn wide_kind(kind: &str) -> bool {
    matches!(kind, "wide" | "freighter")
}

/// Everything since the marks once more on the left, green lamps turned red.
fn mirror(k: &mut Kb, from: usize, i0: usize) {
    let to = k.m.vertices.len();
    for i in from..to {
        let mut q = k.m.vertices[i];
        q.pos[0] = -q.pos[0];
        q.normal = (q.normal & 0xffff_ff00) | ((q.normal & 0xff) as u8 as i8).wrapping_neg() as u8 as u32;
        if q.flags & 0xff == super::super::kit::M_GLOW {
            let c = q.color;
            q.color = (c & 0xff00_0000) | ((c >> 8) & 0xff) | ((c & 0xff) << 8);
        }
        k.m.vertices.push(q);
    }
    let by = (to - from) as u32;
    let old: Vec<u32> = k.m.indices[i0..].to_vec();
    for t in old.chunks_exact(3) {
        k.m.tri(t[0] + by, t[2] + by, t[1] + by);
    }
}

/// A high-bypass engine in its cowl. `c` is the middle of the intake lip.
fn turbofan(k: &mut Kb, c: Vec3, r: f32, s: &SiteItem, c0: [f32; 3]) {
    let z = Vec3::Z;
    let n = 28;
    let col = if s.seed % 3 == 1 { gloss(c0) } else { gloss([0.88, 0.885, 0.88]) };
    let lip = alloy([0.88, 0.89, 0.9]);
    let dark = paint([0.23, 0.24, 0.25]);
    // intake wall from the fan forward, the polished lip, the cowl
    lathe(k, c, z, &[[r * 0.72, r * 0.86], [r * 0.45, r * 0.835], [r * 0.2, r * 0.83], [r * 0.1, r * 0.84]], n, &dark);
    lathe(k, c, z, &[[r * 0.1, r * 0.84], [r * 0.03, r * 0.865], [0.0, r * 0.905], [r * 0.02, r * 0.945], [r * 0.1, r * 0.985], [r * 0.24, r * 1.022]], n, &lip);
    lathe(k, c, z, &[[r * 0.24, r * 1.022], [r * 0.55, r * 1.065], [r * 1.0, r * 1.085], [r * 1.5, r * 1.06], [r * 2.0, r * 0.98], [r * 2.45, r * 0.865]], n, &col);
    // the fan nozzle and what is inside it
    lathe(k, c, z, &[[r * 2.45, r * 0.865], [r * 2.44, r * 0.84], [r * 1.9, r * 0.86]], n, &dark);
    lathe(k, c, z, &[[r * 1.95, r * 0.86], [r * 1.95, r * 0.5]], n, &gap());
    let hot = alloy([0.5, 0.48, 0.46]);
    lathe(k, c, z, &[[r * 1.95, r * 0.66], [r * 2.5, r * 0.6], [r * 2.95, r * 0.47], [r * 3.2, r * 0.4]], 20, &hot);
    lathe(k, c, z, &[[r * 3.2, r * 0.4], [r * 3.19, r * 0.375], [r * 2.9, r * 0.39]], 20, &hot);
    lathe(k, c, z, &[[r * 2.9, r * 0.4], [r * 2.9, r * 0.2]], 20, &gap());
    lathe(k, c, z, &[[r * 2.9, r * 0.27], [r * 3.2, r * 0.22], [r * 3.5, r * 0.09], [r * 3.58, 0.0]], 14, &alloy([0.4, 0.38, 0.36]));
    // seams of the cowl
    let seam = paint([0.3, 0.31, 0.32]);
    for (d, q) in [(0.85, 1.082), (1.62, 1.046)] {
        lathe(k, c, z, &[[r * d - 0.012, r * q + 0.004], [r * d + 0.012, r * q + 0.004]], n, &seam);
    }
    // the fan: twisted blades before the dark
    lathe(k, c, z, &[[r * 0.72, 0.0], [r * 0.72, r * 0.86]], 20, &gap());
    let blade = alloy([0.5, 0.51, 0.53]);
    let nb = 22;
    for i in 0..nb {
        let a = i as f32 / nb as f32 * TAU;
        let p = |q: f32, w: f32| { let t = a + w * (0.26 + 0.06 * q); let e = r * (0.22 + 0.615 * q); c + v(t.cos() * e, t.sin() * e, r * (0.55 - w * (0.3 - 0.14 * q))) };
        for j in 0..2 {
            let (q0, q1) = (j as f32 * 0.5, (j + 1) as f32 * 0.5);
            let f = [p(q0, -0.5), p(q0, 0.5), p(q1, 0.5), p(q1, -0.5)];
            let nn = (f[1] - f[0]).cross(f[2] - f[0]).normalize_or(-z);
            for nn in [nn, -nn] { k.quad_uv(f.map(|p| p + nn * 0.0005), [[0.0, 10.0]; 4], nn, &blade, [1.0; 4]); }
        }
    }
    lathe(k, c, z, &[[r * 0.24, 0.0], [r * 0.27, r * 0.07], [r * 0.4, r * 0.17], [r * 0.6, r * 0.24]], 16, &paint([0.12, 0.12, 0.13]));
    // its white mark, so that people see it turn
    let mk: Vec<Vec3> = (0..6).map(|i| { let t = i as f32 / 5.0; let a = t * 3.6 + 1.0; let q = r * (0.05 + 0.13 * t); c + v(a.cos() * q, a.sin() * q, r * (0.262 + 0.155 * t * t + 0.02 * t) - 0.012) }).collect();
    for w in mk.windows(2) {
        let o = (w[0] - c) * v(1.0, 1.0, 0.0);
        let q = o.normalize_or_zero() * r * 0.035;
        k.quad_uv([w[0], w[1], w[1] + q, w[0] + q], [[0.0, 10.0]; 4], -z, &paint(WHITE), [1.0; 4]);
    }
    // strakes on the shoulders
    let q = c + v(-r * 0.76, r * 0.76, r * 0.75);
    k.beam(q, q + z * r * 0.6 + v(-0.02, 0.02, 0.0), v(1.0, 1.0, 0.0), r * 0.03, r * 0.2, &col);
}

/// A radial engine in its ring cowl, or a turboprop's slim nacelle, faired into the wing behind it.
#[allow(clippy::too_many_arguments)]
fn piston(k: &mut Kb, kind: &str, c: Vec3, r: f32, chord: f32, bare: bool, c0: [f32; 3]) {
    let z = Vec3::Z;
    let col = if bare { alloy([0.84, 0.85, 0.86]) } else { gloss([0.88, 0.885, 0.88]) };
    if kind == "turboprop" {
        let l = r * 2.3 + chord * 0.95;
        let f = Body::new(c.z, &[[0.0, r * 0.5, r * 0.5, -r * 0.5, 0.95], [r * 0.4, r * 0.66, r * 0.68, -r * 0.8, 0.85], [r * 1.6, r * 0.85, r * 0.86, -r * 0.98, 0.8], [r * 3.2, r * 0.85, r * 0.8, -r * 0.95, 0.8], [l * 0.8, r * 0.6, r * 0.5, -r * 0.55, 0.85], [l, r * 0.1, r * 0.2, -r * 0.05, 0.95]]);
        let from = k.m.vertices.len();
        let mark = gloss(c0);
        f.draw(k, &stations(l, r * 1.6, l * 0.6, 6, 4, 6), 22, col, &[area(mark, move |q| (q.z - c.z - r * 1.9 + q.y * 0.4).abs() - r * 0.3)], None);
        shift(k, from, Mat3::IDENTITY, v(c.x, c.y, 0.0));
        // intake under the spinner, exhaust at the side
        disc(k, c + v(0.0, -r * 0.6, r * 0.03), Vec3::X * r * 0.3, Vec3::Y * r * 0.13, -z, 10, 0.7, &gap());
        lathe(k, c + v(r * 0.82, r * 0.25, r * 2.6), v(0.75, 0.1, 0.8), &[[-0.1, r * 0.2], [r * 0.3, r * 0.2], [r * 0.29, r * 0.17], [0.0, r * 0.16], [0.0, 0.0]], 10, &alloy([0.35, 0.33, 0.31]));
        propeller(k, c - z * 0.02, 1.95, 6, r * 0.42, 0.24, col);
        return;
    }
    // cylinders round a crankcase, seen through the front of the cowl
    let iron = alloy([0.32, 0.32, 0.33]);
    lathe(k, c + z * r * 0.1, z, &[[0.0, 0.0], [r * 0.05, r * 0.2], [r * 0.25, r * 0.32], [r * 0.53, r * 0.34]], 14, &alloy([0.5, 0.51, 0.53]));
    for i in 0..9 {
        let a = i as f32 / 9.0 * TAU + 0.2;
        let d = v(a.cos(), a.sin(), 0.0);
        let q = c + z * r * 0.4;
        let mut pr = vec![[r * 0.2, r * 0.105]];
        for j in 0..4 { let e = r * (0.34 + j as f32 * 0.12); pr.push([e, r * 0.135]); pr.push([e + r * 0.06, r * 0.105]); }
        pr.extend([[r * 0.84, r * 0.12], [r * 0.84, 0.0]]);
        lathe(k, q, d, &pr, 6, &iron);
        pipe(k, &[q + d * r * 0.3 - z * r * 0.12, q + d * r * 0.78 - z * r * 0.12], r * 0.018, 3, &paint(DARK));
    }
    lathe(k, c + z * r * 0.62, z, &[[0.0, 0.0], [0.0, r * 0.95]], 16, &gap());
    if kind == "trimotor" {
        // bare cylinders, a short fairing and a tail behind them
        if chord > 0.0 {
            lathe(k, c + z * r * 0.6, z, &[[0.0, r * 0.75], [r * 0.5, r * 0.72], [r * 1.6, r * 0.45], [r * 2.5, r * 0.05], [r * 2.52, 0.0]], 16, &alloy([0.8, 0.81, 0.82]));
        }
        lathe(k, c + z * r * 0.35, z, &[[0.0, r * 0.98], [r * 0.03, r * 1.03], [r * 0.25, r * 1.04], [r * 0.28, r * 0.98], [0.0, r * 0.98]], 20, &alloy([0.4, 0.33, 0.28]));
    } else {
        lathe(k, c, z, &[[r * 0.6, r * 0.9], [r * 0.2, r * 0.84], [r * 0.04, r * 0.83], [0.0, r * 0.87], [r * 0.03, r * 0.93], [r * 0.2, r * 1.0], [r * 0.6, r * 1.04], [r * 1.2, r * 1.03], [r * 1.4, r * 1.0]], 26, &col);
        // cooling gills, then the nacelle running back over the wing
        lathe(k, c, z, &[[r * 1.4, r * 1.0], [r * 1.46, r * 0.93]], 26, &gap());
        let l = r * 2.3 + chord * 0.72;
        let f = Body::new(c.z + r * 1.35, &[[0.0, r * 0.94, r * 0.94, -r * 0.94, 1.0], [r * 1.2, r * 0.9, r * 0.82, -r * 0.98, 0.95], [l * 0.55, r * 0.72, r * 0.55, -r * 0.8, 0.95], [l * 0.85, r * 0.3, r * 0.3, -r * 0.28, 1.0], [l, r * 0.03, r * 0.12, r * 0.02, 1.0]]);
        let from = k.m.vertices.len();
        f.draw(k, &steps(0.0, l, 9), 22, col, &[], None);
        shift(k, from, Mat3::IDENTITY, v(c.x, c.y, 0.0));
        for x in [-1.0f32, 1.0] {
            pipe(k, &[c + v(x * r * 0.85, -r * 0.5, r * 1.5), c + v(x * r * 0.98, -r * 0.55, r * 2.0), c + v(x * r * 0.98, -r * 0.55, r * 2.7)], r * 0.1, 7, &alloy([0.36, 0.3, 0.26]));
        }
    }
    propeller(k, c - z * r * 0.12, if kind == "airliner4" { 1.95 } else { 1.72 }, if kind == "airliner4" { 4 } else { 3 }, r * 0.2, 0.26, alloy([0.8, 0.81, 0.82]));
}

/// A propeller at rest: twisted blades with yellow tips and a spinner of radius `hub`.
fn propeller(k: &mut Kb, c: Vec3, r: f32, n: usize, hub: f32, chord: f32, spin: Mat) {
    lathe(k, c, Vec3::Z, &[[-hub * 1.9, 0.0], [-hub * 1.82, hub * 0.25], [-hub * 1.3, hub * 0.66], [-hub * 0.6, hub * 0.93], [0.0, hub], [hub * 0.5, hub], [hub * 0.5, 0.0]], 14, &spin);
    let black = paint([0.11, 0.115, 0.12]);
    for i in 0..n {
        let a = i as f32 / n as f32 * TAU + 0.5;
        let d = v(a.cos(), a.sin(), 0.0);
        let t = d.cross(Vec3::Z);
        let q = [0.1f32, 0.3, 0.55, 0.78, 0.92, 1.0];
        let w = [0.45f32, 0.95, 1.0, 0.85, 0.66, 0.3];
        let ring = |j: usize| {
            // steep at the root, flat at the tip
            let p = 0.95 - 0.62 * q[j];
            let (x, y) = (t * p.cos() + Vec3::Z * p.sin(), Vec3::Z * p.cos() - t * p.sin());
            let h = chord * w[j] * 0.5;
            let th = (0.03 * (1.15 - q[j])).max(0.004) * (chord / 0.2);
            let o = c - Vec3::Z * hub * 0.5 + d * r * q[j];
            [o - x * h, o - y * th - x * h * 0.3, o - y * th * 0.6 + x * h * 0.5, o + x * h, o + y * th * 0.6 + x * h * 0.5, o + y * th - x * h * 0.3]
        };
        for j in 0..5 {
            let (e, f) = (ring(j), ring(j + 1));
            let m = if j == 4 { paint(YELLOW) } else { black };
            for g in 0..6 {
                let h = (g + 1) % 6;
                let o = (e[g] + e[h]) * 0.5 - (c - Vec3::Z * hub * 0.5 + d * r * q[j]);
                let nn = (e[h] - e[g]).cross(f[g] - e[g]).normalize_or(Vec3::Z);
                k.quad_uv([e[g], e[h], f[h], f[g]], [[0.0, 10.0]; 4], if nn.dot(o) < 0.0 { -nn } else { nn }, &m, [1.0; 4]);
            }
        }
    }
}

/// Fin, rudder and tailplane. Returns the height of the fin.
#[allow(clippy::too_many_arguments)]
fn tail(k: &mut Kb, kind: &str, s: &SiteItem, b: &Body, p: &Plane, bare: bool, c0: [f32; 3], c1: [f32; 3]) {
    let [span, height, len] = s.size;
    let (r, half) = (p.r, len * 0.5);
    let jet = p.jet();
    // (a tail dragger is tipped back afterwards, which takes the fin down with it)
    let dip = if p.tail_dragger { len * 0.11 } else { 0.0 };
    let top = height + dip - if kind == "light" { 0.15 } else { 0.03 };
    let (cr, ct, sw) = match kind {
        "light" => (1.25, 0.72, 0.75),
        "trimotor" => (2.2, 1.0, 0.8),
        "airliner2" => (3.0, 1.3, 1.5),
        "airliner4" => (4.2, 1.7, 1.9),
        "turboprop" => (4.0, 2.7, 1.5),
        _ => (len * 0.142, len * 0.05, len * 0.112),
    };
    let z1 = half - if p.t_tail { 0.75 } else { 0.05 } - ct - sw;
    let base = |z: f32| { let d = z - b.z0; b.at(d.min(b.len))[1] };
    let foot = base(z1 + cr * 0.45) - r * 0.16;
    let up = Vec3::X;
    // a fillet runs forward from the fin's root
    let mut ribs = vec![rib(v(0.0, foot, z1 - cr * 0.12), cr * 1.12, 0.09, up), rib(v(0.0, foot + (top - foot) * 0.16, z1 + sw * 0.16), cr + (ct - cr) * 0.16, 0.11, up)];
    if !jet && kind != "turboprop" {
        // rounded fins of the propeller age
        for (q, c) in [(0.45, 0.62), (0.75, 0.34), (0.9, 0.12)] { ribs.push(rib(v(0.0, foot + (top - foot) * q, z1 + sw * (q * 0.85 + 0.15 * q * q)), ct + (cr - ct) * c, 0.1, up)); }
    } else {
        ribs.push(rib(v(0.0, foot + (top - foot) * 0.55, z1 + sw * 0.55), cr + (ct - cr) * 0.55, 0.105, up));
    }
    ribs.push(rib(v(0.0, top - ct * 0.1, z1 + sw), ct, 0.095, up));
    let fin = Foil::new(&ribs, 0.0);
    let col = if bare && kind == "trimotor" { steel([0.72, 0.73, 0.75]).layer(1) } else { gloss(c0) };
    let g1 = gloss(c1);
    let lead = alloy([0.84, 0.85, 0.86]);
    {
        let slope = sw / (top - foot);
        let nose = move |q: Vec3| (q.z - z1 - (q.y - foot) * slope) - ct * 0.07;
        let mut a = vec![];
        if jet || kind == "turboprop" { a.push(area(lead, move |q: Vec3| nose(q).max(foot + (top - foot) * 0.2 - q.y))); }
        if s.seed % 2 == 1 && kind != "light" && !bare {
            // a second colour across the fin
            a.push(area(g1, move |q: Vec3| (q.y - foot) * 0.9 + (q.z - z1) * 0.35 - (top - foot) * 0.62));
        }
        fin.draw(k, col, &a, &side_uv);
    }
    if jet {
        // the fillet
        let f = Foil::new(&[rib(v(0.0, foot - r * 0.02, z1 - cr * 0.62), cr * 0.9, 0.05, up), rib(v(0.0, foot + (top - foot) * 0.11, z1 + sw * 0.02), cr * 0.3, 0.05, up)], 0.0).fine(4);
        f.draw(k, gloss(c0), &[], &side_uv);
    }
    let seam = gloss(c0.map(|c| c * 0.45));
    let last = ribs.len() as f32 - 1.0;
    for t in [true, false] {
        fin.line(k, &[(if jet { 0.8 } else { 0.3 }, 0.68), (last - 0.02, 0.66)], t, 0.03, &seam);
        if jet { fin.line(k, &[(1.6, 0.68), (1.6, 0.985)], t, 0.02, &seam); }
    }
    // the airline's initial on the fin
    let first = s.text.split_whitespace().next().unwrap_or("");
    let initial: String = first.chars().take(1).collect::<String>().to_uppercase();
    if !initial.is_empty() && kind != "light" {
        let h = (top - foot) * 0.27;
        let cy = foot + (top - foot) * 0.6;
        let g = |y: f32| { let mut u = 0.0; for i in 0..ribs.len() - 1 { let (a, b) = (ribs[i].le.y, ribs[i + 1].le.y); if y >= a { u = i as f32 + ((y - a) / (b - a)).min(1.0); } } u };
        let q = fin.at(g(cy));
        let cz = q.le.z + q.chord * 0.42;
        let ink = gloss(if s.seed % 2 == 1 && !bare || c_lum(c0) < 0.6 { [0.9, 0.9, 0.9] } else { c1 });
        for x in [-1.0f32, 1.0] {
            letters(k, &initial, Face::Wide, h, q.chord * 0.62, &ink, &|p| {
                let y = cy - h * 0.36 + p.y;
                let u = g(y);
                let r = fin.at(u);
                let w = x * ((cz - p.x * x - r.le.z) / r.chord).clamp(0.02, 0.98).sqrt();
                (fin.p(u, w) + v(x * 0.012, 0.0, 0.0), fin.n(u, w))
            });
        }
    }
    lathe(k, v(0.0, top - 0.01, z1 + sw + ct * 0.6), Vec3::Y, &[[-0.03, 0.06], [0.04, 0.05], [0.07, 0.0]], 8, &lamp([0.9, 0.12, 0.08]));
    // ---- tailplane
    let first = k.m.vertices.len();
    let i0 = k.m.indices.len();
    let (hy, hz, hs, hr, ht, hsw) = match kind {
        "light" => (p.y + r * 0.18, half - 1.35, 1.7, 1.15, 0.75, 0.12),
        "trimotor" => (p.y + r * 0.62, half - 2.2, 3.2, 1.9, 1.1, 0.5),
        "airliner2" => (p.y + r * 0.5, half - 3.0, 4.0, 2.4, 1.0, 1.0),
        "airliner4" => (p.y + r * 0.5, half - 4.0, 6.0, 3.0, 1.2, 1.4),
        "turboprop" => (top - 0.06, half - 2.7, 3.8, 1.65, 1.0, 0.55),
        _ => (p.y + r * 0.48, half - len * 0.158, span * 0.176, len * 0.108, len * 0.036, len * 0.098),
    };
    let rise = if jet { hs * 0.1 } else { 0.0 };
    let f = Foil::new(&[rib(v(0.0, hy, hz), hr, 0.1, Vec3::Y), rib(v(hs * 0.5, hy + rise * 0.5, hz + hsw * 0.5), (hr + ht) * 0.5, 0.1, Vec3::Y), rib(v(hs, hy + rise, hz + hsw), ht, 0.09, Vec3::Y)], 0.0).fine(6);
    let m = if kind == "trimotor" { steel([0.72, 0.73, 0.75]).layer(1) } else if bare { alloy([0.84, 0.85, 0.86]) } else if kind == "light" || kind == "turboprop" { g_white() } else { gloss([0.78, 0.79, 0.8]) };
    {
        let edge = hsw / hs;
        f.draw(k, m, &[area(lead, move |q: Vec3| (q.z - hz - q.x * edge) - ht * 0.09)], &|_, _, q| [q.x + 5.0, q.z + 60.0]);
    }
    for t in [true, false] { f.line(k, &[(0.45, 0.7), (1.95, 0.68)], t, if kind == "light" { 0.012 } else { 0.025 }, &paint(SEAL)); }
    mirror(k, first, i0);
    if p.t_tail {
        let g = Body::new(hz - 0.55, &[[0.0, 0.0, top - 0.1, top - 0.1, 1.0], [0.5, 0.16, top + 0.05, top - 0.24, 1.0], [2.0, 0.17, top + 0.06, top - 0.2, 1.0], [3.0, 0.02, top - 0.04, top - 0.08, 1.0]]);
        g.draw(k, &steps(0.0, 3.0, 8), 12, gloss(c0), &[], None);
    }
}

/// Legs, wheels and the doors of their bays. `at` is where the main legs hang on the right.
fn gear(k: &mut Kb, kind: &str, b: &Body, p: &Plane, at: Vec3, s: &SiteItem) {
    let len = s.size[2];
    let (r, y0) = (p.r, p.y);
    let wide = wide_kind(kind);
    let jet = p.jet();
    let wr = match kind { "wide" | "freighter" => 0.69, "narrow" => 0.58, "airliner4" => 0.55, "turboprop" => 0.43, "light" => 0.21, "trimotor" => 0.52, _ => 0.56 };
    let nr = if p.tail_dragger { 0.24 } else if kind == "light" { 0.18 } else { wr * 0.7 };
    let leg = gloss([0.74, 0.75, 0.76]);
    let line = paint([0.1, 0.1, 0.11]);
    // squat a little so that the tyres touch the ground
    let strut = |k: &mut Kb, top: Vec3, foot: Vec3, t: f32| {
        let m = top.lerp(foot, 0.62);
        drum(k, top, m, t, t * 0.92, 12, &leg);
        lathe(k, m, foot - m, &[[-0.02, t * 1.12], [0.08, t * 1.12]], 12, &leg);
        drum(k, m, foot, t * 0.62, t * 0.62, 10, &chrome());
        // torque links behind, a brake hose
        let back = v(0.0, 0.0, t * 2.6 + 0.08);
        let kn = m.lerp(foot, 0.5) + back;
        for q in [-0.5f32, 0.5] { let o = Vec3::X * q * t; bar(k, m + o, kn, t * 0.35, &leg); bar(k, kn, foot + o, t * 0.35, &leg); }
        pipe(k, &[top + v(0.0, 0.0, -t * 1.1), m + v(0.0, 0.0, -t * 1.3), foot + v(t * 0.8, 0.05, -t)], t * 0.13, 4, &line);
    };
    if kind == "light" {
        for x in [-1.0f32, 1.0] {
            // sprung legs of flat steel, wheels in spats
            let a = v(x * r * 0.7, y0 - r * 0.88, at.z);
            let c = v(x * at.x, wr, at.z);
            for w in [[a, a.lerp(c, 0.55) + v(0.0, 0.06, 0.0)], [a.lerp(c, 0.55) + v(0.0, 0.06, 0.0), c]] { k.beam(w[0], w[1], v(0.8 * x, 1.0, 0.0), 0.1, 0.03, &g_white()); }
            tyre(k, c + v(x * 0.05, 0.0, 0.0), wr, 0.14, 16);
            spat(k, c + v(x * 0.05, 0.02, 0.0), wr, s);
        }
        let z = b.z0 + 0.55;
        drum(k, v(0.0, y0 - r * 0.7, z + 0.05), v(0.0, nr, z), 0.035, 0.03, 8, &chrome());
        tyre(k, v(0.0, nr, z), nr, 0.13, 16);
        spat(k, v(0.0, nr + 0.02, z), nr, s);
        return;
    }
    let long = if wide { 0.72 } else { 0.0 };
    let gap_x = match kind { "wide" | "freighter" => 0.7, "narrow" => 0.46, "airliner4" => 0.4, "turboprop" => 0.22, _ => 0.0 };
    for x in [-1.0f32, 1.0] {
        let hang = if p.high > 0.0 { if kind == "trimotor" { v(x * at.x, at.y - 0.1, at.z) } else { v(x * r * 1.0, y0 - r * 0.75, at.z) } } else { v(x * at.x, at.y - if jet { 0.02 } else { r * 0.2 }, at.z) };
        let foot = v(x * at.x, wr, at.z);
        let t = if wide { 0.2 } else if jet { 0.14 } else { 0.085 };
        if p.tail_dragger && kind != "trimotor" {
            // two legs and the wheel between them
            for q in [-0.3f32, 0.3] { strut(k, hang + Vec3::X * q, foot + Vec3::X * q, 0.055); }
            drum(k, foot - Vec3::X * 0.3, foot + Vec3::X * 0.3, 0.05, 0.05, 8, &leg);
            for q in [-0.3f32, 0.3] { bar(k, foot + v(q, 0.1, 0.0), hang + v(q, -0.1, 1.2), 0.05, &leg); }
        } else {
            strut(k, hang, foot, t);
            // the side stay, the drag stay
            if kind != "trimotor" { bar(k, foot.lerp(hang, 0.45), if p.high > 0.0 { v(x * r * 0.45, y0 - r * 0.8, at.z) } else { v(x * (at.x - 1.5f32.min(at.x * 0.4)), hang.y - 0.05, at.z) }, t * 0.55, &leg); }
            else { bar(k, foot, v(x * r * 0.85, y0 - r * 0.8, at.z), 0.09, &leg); bar(k, foot, v(x * r * 0.85, y0 - r * 0.8, at.z + 1.6), 0.09, &leg); }
        }
        let bogie: &[f32] = if wide { &[-1.0, 1.0] } else { &[0.0] };
        if wide { drum(k, foot - Vec3::Z * long, foot + Vec3::Z * long, 0.13, 0.13, 10, &leg); }
        for z in bogie {
            let c = foot + Vec3::Z * z * long;
            if gap_x > 0.0 {
                drum(k, c - Vec3::X * gap_x * 0.6, c + Vec3::X * gap_x * 0.6, t * 0.55, t * 0.55, 8, &leg);
                for q in [-1.0f32, 1.0] { tyre(k, c + Vec3::X * q * gap_x, wr, wr * 0.74, if jet { 20 } else { 16 }); }
            } else {
                tyre(k, c, wr, wr * 0.62, 20);
            }
        }
        if jet {
            // the door on the leg, and the dark of the bay it leaves open
            k.beam(foot.lerp(hang, 0.38) + v(x * t * 1.9, 0.0, 0.0), hang + v(x * t * 1.9, -0.12, 0.0), Vec3::X, if wide { 1.5 } else { 0.95 }, 0.035, &gloss([0.66, 0.68, 0.7]));
        } else if kind == "airliner4" || kind == "airliner2" {
            for q in [-1.0f32, 1.0] { k.obox(hang + v(q * 0.5, -0.32, 0.2), [Vec3::X, Vec3::Y, Vec3::Z], v(0.015, 0.36, 0.75), &alloy([0.8, 0.81, 0.82])); }
        }
    }
    let d = if p.tail_dragger { len * 0.9 } else { len * nose_leg(kind) };
    let [_, _, keel, _] = b.at(d);
    let z = b.z0 + d;
    if p.tail_dragger {
        // the ground comes up to it when it is tipped
        let low = (nr + (z + 0.25 - at.z) * SIT.tan()).min(keel - 0.1);
        for q in [-0.09f32, 0.09] { bar(k, v(q, keel + 0.15, z), v(q, low, z + 0.25), 0.045, &leg); }
        tyre(k, v(0.0, low, z + 0.25), nr, 0.14, 16);
        return;
    }
    let t = if wide { 0.13 } else { 0.095 };
    strut(k, v(0.0, keel + 0.25, z), v(0.0, nr, z), t);
    bar(k, v(0.0, nr + (keel - nr) * 0.45, z), v(0.0, keel + 0.1, z - 1.3), t * 0.6, &leg);
    let gx = if wide { 0.36 } else { 0.26 };
    drum(k, v(-gx, nr, z), v(gx, nr, z), t * 0.5, t * 0.5, 8, &leg);
    for q in [-1.0f32, 1.0] {
        tyre(k, v(q * gx, nr, z), nr, nr * 0.6, 18);
        // bay doors stand open at both sides
        let dw = if wide { 0.62 } else { 0.42 };
        let hh = if kind == "turboprop" { 0.17 } else { 0.42 };
        k.obox(v(q * (dw + 0.04), keel - hh * 0.62, z + 0.1), [v(q, 0.12, 0.0).normalize(), v(-0.12 * q, 1.0, 0.0).normalize(), Vec3::Z], v(0.016, hh, if wide { 1.0 } else { 0.75 }), &gloss([0.66, 0.68, 0.7]));
        // taxi lights on the leg
        let q3 = v(q * 0.16, keel - 0.35, z - t * 1.4);
        lathe(k, q3, Vec3::Z, &[[-0.05, 0.0], [-0.05, 0.075]], 10, &lamp([0.95, 0.95, 0.9]));
        lathe(k, q3, Vec3::Z, &[[-0.05, 0.075], [-0.04, 0.09], [0.05, 0.05], [0.06, 0.0]], 10, &leg);
    }
}

/// The fairing over a small aeroplane's wheel.
fn spat(k: &mut Kb, c: Vec3, r: f32, s: &SiteItem) {
    let g = gloss(mute(s.col(0, [0.1, 0.2, 0.5])));
    let f = Body::new(c.z - r * 1.5, &[[0.0, 0.0, 0.0, 0.0, 1.0], [r * 0.12, r * 0.34, r * 0.4, -r * 0.34, 0.95], [r * 0.5, r * 0.56, r * 0.82, -r * 0.55, 0.88], [r * 1.5, r * 0.64, r * 1.2, -r * 0.62, 0.85], [r * 3.0, r * 0.36, r * 0.75, -r * 0.35, 0.9], [r * 4.6, 0.01, r * 0.35, r * 0.25, 1.0]]);
    let from = k.m.vertices.len();
    let r2 = r;
    f.draw(k, &stations(r * 4.6, r * 1.5, r * 3.0, 5, 2, 3), 14, g_white(), &[area(g, move |q| (q.y - r2 * 0.12).abs() - r2 * 0.13)], None);
    shift(k, from, Mat3::IDENTITY, v(c.x, c.y, 0.0));
}

// ------------------------------------------------------------------ a biplane

fn biplane(k: &mut Kb, s: &SiteItem) {
    let [span, _, len] = s.size;
    let half = len * 0.5;
    let cloth = s.col(0, [0.72, 0.62, 0.42]).map(|c| c * 0.3 + 0.52);
    let fabric = Mat::new(M_PLASTER, [cloth[0], cloth[1] * 0.97, cloth[2] * 0.86]);
    let c0 = mute(s.col(0, [0.5, 0.1, 0.08]));
    let col = gloss(c0);
    let wood = Mat::new(M_WOOD, [0.5, 0.36, 0.22]);
    let wire = alloy([0.5, 0.5, 0.52]);
    let y = 1.3;
    let l = len - 0.45;
    let b = Body::new(-half + 0.3, &[[0.0, 0.4, y + 0.38, y - 0.42, 0.95], [0.3, 0.44, y + 0.43, y - 0.47, 0.9], [1.5, 0.43, y + 0.46, y - 0.5, 0.72], [2.6, 0.42, y + 0.47, y - 0.5, 0.68], [4.2, 0.3, y + 0.42, y - 0.3, 0.7], [l - 0.5, 0.08, y + 0.33, y + 0.02, 0.8], [l, 0.015, y + 0.3, y + 0.12, 1.0]]);
    let cream = gloss([0.86, 0.82, 0.7]);
    let nose = alloy([0.82, 0.83, 0.85]);
    let holes = [2.05f32, 3.05];
    let mut areas = vec![];
    for h in holes { areas.push(area(gap(), move |q: Vec3| (Vec2::new(q.x / 0.24, (q.z + half - 0.3 - h) / 0.32).length() - 1.0) * 0.25 + (y + 0.3 - q.y).max(0.0) * 4.0)); }
    areas.push(area(nose, move |q: Vec3| q.z + half - 0.3 - 1.0));
    areas.push(area(cream, move |q: Vec3| (q.y - y - 0.12 - (q.z + half) * 0.02).abs() - 0.035));
    b.draw(k, &stations(l, 2.0, 4.2, 9, 12, 8), 32, col, &areas, None);
    drop(areas);
    for h in holes {
        // a padded rim, a windscreen of three panes
        let z = b.z0 + h;
        let ring: Vec<Vec3> = (0..=16).map(|i| { let a = i as f32 / 16.0 * TAU; let q = v(a.cos() * 0.25, 0.0, z + a.sin() * 0.33); let [w, c, bb, e] = b.at(q.z - b.z0); let m = (c + bb) * 0.5; v(q.x, m + (c - m) * (1.0 - (q.x.abs() / w).min(1.0).powf(2.0 / e)).max(0.0).powf(e * 0.5) + 0.01, q.z) }).collect();
        pipe(k, &ring, 0.025, 6, &paint([0.2, 0.12, 0.08]));
        let (c, u) = (v(0.0, y + 0.47, z - 0.36), v(0.0, 0.2, 0.1));
        for (o, a) in [(v(0.0, 0.1, 0.0), v(0.11, 0.0, 0.0)), (v(0.19, 0.07, 0.06), v(0.085, -0.02, 0.06)), (v(-0.19, 0.07, 0.06), v(0.085, 0.02, -0.06))] {
            plate(k, c + o, a, u * 0.5, &clear());
        }
    }
    // seven cylinders round the crankcase, the propeller
    let e = v(0.0, y, -half + 0.3);
    lathe(k, e, Vec3::Z, &[[-0.34, 0.0], [-0.32, 0.1], [-0.18, 0.17], [-0.02, 0.2], [0.0, 0.4]], 16, &alloy([0.55, 0.56, 0.58]));
    for i in 0..7 {
        let a = (i as f32 / 7.0 + 0.25) * TAU;
        let d = v(a.cos(), a.sin(), 0.0);
        let mut pr = vec![];
        for j in 0..6 { let q = 0.17 + j as f32 * 0.055; pr.push([q, 0.09]); pr.push([q + 0.028, 0.07]); }
        pr.push([0.53, 0.085]);
        pr.push([0.56, 0.0]);
        lathe(k, e - Vec3::Z * 0.12, d, &pr, 8, &alloy([0.3, 0.3, 0.31]));
        pipe(k, &[e + d * 0.18 - Vec3::Z * 0.24, e + d * 0.52 - Vec3::Z * 0.2], 0.012, 4, &chrome());
    }
    lathe(k, e + Vec3::Z * 0.02, Vec3::Z, &[[0.0, 0.5], [0.04, 0.53], [0.1, 0.5], [0.0, 0.5]], 20, &alloy([0.45, 0.36, 0.3]));
    airscrew(k, v(0.0, y, -half - 0.05), 1.3, &wood);
    let hs = span * 0.5;
    let (yl, yu) = (y - 0.42, y + 1.18);
    let (zl, zu) = (-half + 1.75, -half + 1.1);
    let i0 = k.m.indices.len();
    let first = k.m.vertices.len();
    let low = Foil::new(&[rib(v(0.3, yl, zl), 1.45, 0.1, Vec3::Y), rib(v(hs * 0.35, yl + 0.09, zl), 1.45, 0.1, Vec3::Y), rib(v(hs * 0.65, yl + 0.17, zl), 1.45, 0.1, Vec3::Y), rib(v(hs * 0.92, yl + 0.25, zl), 1.4, 0.1, Vec3::Y)], 0.04);
    let up = Foil::new(&[rib(v(0.0, yu, zu), 1.45, 0.1, Vec3::Y), rib(v(hs * 0.35, yu + 0.03, zu), 1.45, 0.1, Vec3::Y), rib(v(hs * 0.65, yu + 0.07, zu), 1.45, 0.1, Vec3::Y), rib(v(hs * 0.96, yu + 0.11, zu), 1.4, 0.1, Vec3::Y)], 0.04);
    let shade = blend(fabric, paint([0.3, 0.26, 0.2]), 0.3);
    for f in [&low, &up] {
        f.draw(k, fabric, &[], &|_, _, q| [q.x, q.z + 40.0]);
        // the ribs under the cloth, the ailerons
        for i in 1..12 { let u = i as f32 / 12.0 * 2.97; f.line(k, &[(u, 0.02), (u, 0.98)], true, 0.03, &shade); }
        f.line(k, &[(1.55, 0.74), (2.95, 0.74)], true, 0.018, &paint([0.25, 0.2, 0.15]));
        f.line(k, &[(1.55, 0.74), (1.55, 0.985)], true, 0.018, &paint([0.25, 0.2, 0.15]));
    }
    // struts between the wings and at the middle; flying and landing wires
    let strut = |k: &mut Kb, a: Vec3, c: Vec3| { Foil::open(&[rib(a, 0.11, 0.3, Vec3::X), rib(c, 0.11, 0.3, Vec3::X)]).draw(k, wood, &[], &|_, _, q| [q.y, q.z + 20.0]); };
    let at = |f: &Foil, u: f32, x: f32, top: bool| f.p(u, if top { x.sqrt() } else { -x.sqrt() });
    for u in [1.35f32, 2.55] { for x in [0.12f32, 0.68] { strut(k, at(&low, u, x, true) - Vec3::Y * 0.02, at(&up, u, x, false) + Vec3::Y * 0.02); } }
    for x in [0.12f32, 0.68] {
        rope(k, at(&low, 2.55, x, true), at(&up, 1.35, x, false), 0.006, 0.0, &wire);
        rope(k, at(&up, 2.55, x, false), at(&low, 1.35, x, true), 0.006, 0.0, &wire);
        rope(k, at(&up, 1.35, x, false), v(0.4, yl, zl + x * 1.4), 0.006, 0.0, &wire);
        rope(k, at(&low, 1.35, x, true), v(0.42, yu, zu + x * 1.4), 0.006, 0.0, &wire);
        strut(k, v(0.36, y + 0.36, zu + 0.3 + x), v(0.44, yu, zu + 0.08 + x));
    }
    // tailplane, its stay wires
    let t = Foil::new(&[rib(v(0.02, y + 0.3, half - 1.35), 1.25, 0.07, Vec3::Y), rib(v(0.8, y + 0.3, half - 1.2), 1.1, 0.07, Vec3::Y), rib(v(1.3, y + 0.3, half - 1.0), 0.75, 0.07, Vec3::Y)], 0.0).fine(5);
    t.draw(k, fabric, &[], &|_, _, q| [q.x, q.z + 40.0]);
    t.line(k, &[(0.05, 0.55), (1.9, 0.5)], true, 0.018, &paint([0.25, 0.2, 0.15]));
    rope(k, v(0.95, y + 0.32, half - 0.9), v(0.0, y + 1.15, half - 0.75), 0.005, 0.0, &wire);
    rope(k, v(0.95, y + 0.28, half - 0.9), v(0.06, y - 0.02, half - 1.0), 0.005, 0.0, &wire);
    // the undercarriage: a vee of struts and a wheel
    for z in [-half + 1.4, -half + 2.3] { strut(k, v(0.34, y - 0.44, z), v(0.82, 0.42, -half + 1.62)); }
    tyre(k, v(0.92, 0.36, -half + 1.68), 0.36, 0.13, 20);
    for f in [1.0f32, -1.0] { lathe(k, v(0.92, 0.36, -half + 1.68), Vec3::X * f, &[[0.05, 0.22], [0.075, 0.1], [0.085, 0.0]], 16, &cream); }
    mirror(k, first, i0);
    pipe(k, &[v(-0.92, 0.36, -half + 1.68), v(0.92, 0.36, -half + 1.68)], 0.028, 6, &wire);
    let fin = Foil::new(&[rib(v(0.0, y + 0.22, half - 1.15), 1.1, 0.06, Vec3::X), rib(v(0.0, y + 0.8, half - 0.85), 0.92, 0.06, Vec3::X), rib(v(0.0, y + 1.2, half - 0.55), 0.5, 0.06, Vec3::X)], 0.0).fine(5);
    fin.draw(k, col, &[], &side_uv);
    for t in [true, false] { fin.line(k, &[(0.0, 0.42), (1.95, 0.3)], t, 0.016, &paint(DARK)); }
    for x in [-1.0f32, 1.0] { b.words(k, x, [3.85, y - 0.02], &s.text, lettering::face_for(s.year, &s.region, "airline", s.seed), 0.26, 1.9, &cream); }
    pipe(k, &[v(0.0, y + 0.08, half - 0.75), v(0.0, y - 0.32, half - 0.4), v(0.0, y - 0.36, half - 0.2)], 0.025, 5, &wood);
    let rm = Mat3::from_rotation_x(SIT);
    let piv = v(0.0, 0.36, -half + 1.68);
    shift(k, 0, rm, piv - rm * piv);
    super::settle(k);
}

/// A carved wooden propeller.
fn airscrew(k: &mut Kb, c: Vec3, r: f32, m: &Mat) {
    for s in [-1.0f32, 1.0] {
        let d = v(0.42 * s, 0.9 * s, 0.0).normalize();
        let t = d.cross(Vec3::Z);
        let mut rings = vec![];
        for (q, w, h) in [(0.0f32, 0.09, 0.075), (0.12, 0.085, 0.06), (0.4, 0.125, 0.03), (0.7, 0.115, 0.018), (0.93, 0.08, 0.01), (1.0, 0.03, 0.006)] {
            let p = 0.9 - 0.62 * q;
            let (x, y) = (t * p.cos() + Vec3::Z * p.sin(), Vec3::Z * p.cos() - t * p.sin());
            rings.push((0..8).map(|i| { let a = i as f32 / 8.0 * TAU; c + d * r * q + x * a.cos() * w + y * a.sin() * h }).collect::<Vec<_>>());
        }
        super::super::sitekit::loft(k, &rings, |i, _| if i == 4 { alloy([0.7, 0.55, 0.3]) } else { *m }, true);
    }
    drum(k, c - Vec3::Z * 0.1, c + Vec3::Z * 0.1, 0.09, 0.09, 12, &alloy([0.6, 0.6, 0.62]));
}

// ------------------------------------------------------------------ rotorcraft

fn helicopter(k: &mut Kb, s: &SiteItem) {
    let [rotor, h, len] = s.size;
    let half = len * 0.5;
    let (c0, c1) = (mute(s.col(0, [0.7, 0.12, 0.08])), mute(s.col(1, [0.85, 0.85, 0.83])));
    let (g0, w) = (gloss(c0), g_white());
    // the cabin runs into a slim boom
    let l = len - 1.5;
    let z0 = -half + 0.9;
    let b = Body::new(z0, &[[0.0, 0.0, 1.02, 1.02, 1.0], [0.06, 0.3, 1.24, 0.82, 0.95], [0.4, 0.62, 1.5, 0.68, 0.9], [0.9, 0.82, 1.86, 0.6, 0.85], [1.6, 0.94, 2.28, 0.55, 0.82], [2.4, 0.98, 2.42, 0.54, 0.8], [3.8, 0.96, 2.42, 0.58, 0.8], [4.8, 0.72, 2.38, 0.86, 0.85], [5.7, 0.36, 2.3, 1.45, 0.95], [6.8, 0.22, 2.25, 1.76, 1.0], [l, 0.13, 2.32, 2.03, 1.0]]);
    let glass = pane();
    {
        let zr = move |q: Vec3| q.z - z0;
        let areas = vec![
            // windscreen in two halves, chin windows, side doors
            pane_area(glass, move |q: Vec3| Vec2::new(q.x.abs(), q.y), &[[0.03, 1.3], [0.62, 1.34], [0.74, 1.6], [0.62, 2.1], [0.03, 2.2]], move |q: Vec3| zr(q) - 1.55),
            pane_area(glass, move |q: Vec3| Vec2::new(q.x.abs(), q.y), &[[0.14, 0.82], [0.5, 0.86], [0.56, 1.06], [0.16, 1.08]], move |q: Vec3| zr(q) - 0.9),
            pane_area(glass, move |q: Vec3| Vec2::new(zr(q), q.y), &[[1.0, 1.32], [1.85, 1.3], [1.85, 2.08], [1.52, 2.1]], move |q: Vec3| 0.5 - q.x.abs()),
            pane_area(glass, move |q: Vec3| Vec2::new(zr(q), q.y), &[[2.08, 1.32], [2.98, 1.32], [2.98, 2.08], [2.08, 2.08]], move |q: Vec3| 0.5 - q.x.abs()),
            pane_area(glass, move |q: Vec3| Vec2::new(zr(q), q.y), &[[3.2, 1.36], [3.85, 1.42], [3.7, 2.02], [3.2, 2.06]], move |q: Vec3| 0.5 - q.x.abs()),
            area(g0, move |q: Vec3| q.y - 1.0 - (zr(q) - 1.0).max(0.0) * 0.27),
            area(gloss(c1), move |q: Vec3| q.y - 1.1 - (zr(q) - 1.0).max(0.0) * 0.27),
        ];
        let mut ds = stations(l, 1.8, 4.4, 12, 8, 1);
        ds.pop();
        ds.extend([4.8, 5.2, 5.6, 6.1, 6.6, 7.2, 8.0, 9.2, l]);
        b.draw(k, &ds, 32, w, &areas, None);
    }
    let ridge = gloss([0.35, 0.36, 0.37]);
    for x in [-1.0f32, 1.0] {
        b.door(k, x, [1.48, 1.35], [0.48, 0.72], 0.14, 0.014, &ridge);
        b.door(k, x, [2.55, 1.35], [0.56, 0.74], 0.12, 0.014, &ridge);
        b.words(k, x, [8.0, 1.98], &s.text, lettering::face_for(s.year, &s.region, "airline", s.seed), 0.2, 2.2, &w);
        b.words(k, x, [4.3, 0.98], &tail_number(s), Face::Sans, 0.18, 1.3, &w);
    }
    // engine deck, intakes, exhausts, the mast
    let hub = v(0.0, 0.0, z0 + 2.75);
    let e = Body::new(z0 + 1.7, &[[0.0, 0.1, 2.38, 2.2, 0.9], [0.35, 0.46, 2.68, 2.2, 0.8], [1.0, 0.56, 2.9, 2.2, 0.75], [2.2, 0.55, 2.86, 2.2, 0.75], [3.3, 0.36, 2.6, 2.15, 0.8], [4.0, 0.08, 2.34, 2.1, 1.0]]);
    e.draw(k, &steps(0.0, 4.0, 13), 24, g0, &[pane_area(gap(), move |q: Vec3| Vec2::new(q.z - z0, q.y), &[[2.15, 2.46], [2.6, 2.46], [2.6, 2.72], [2.15, 2.68]], move |q: Vec3| 0.3 - q.x.abs())], None);
    for x in [-1.0f32, 1.0] {
        let c = v(x * 0.27, 2.6, z0 + 4.45);
        lathe(k, c, v(x * 0.35, 0.25, 1.0), &[[-0.4, 0.14], [0.25, 0.13], [0.24, 0.11], [0.0, 0.1], [0.0, 0.0]], 12, &alloy([0.36, 0.32, 0.29]));
    }
    let hy = h - 0.22;
    drum(k, hub + Vec3::Y * 2.8, hub + Vec3::Y * hy, 0.085, 0.07, 10, &chrome());
    lathe(k, hub + Vec3::Y * hy, Vec3::Y, &[[-0.12, 0.0], [-0.1, 0.2], [0.04, 0.24], [0.13, 0.15], [0.17, 0.0]], 14, &alloy([0.45, 0.46, 0.48]));
    lathe(k, hub + Vec3::Y * 2.92, Vec3::Y, &[[0.0, 0.24], [0.05, 0.24], [0.05, 0.0]], 12, &alloy([0.45, 0.46, 0.48]));
    let black = paint([0.12, 0.125, 0.13]);
    for i in 0..4 {
        let a = i as f32 * PI * 0.5 + 0.5;
        let d = v(a.cos(), 0.0, a.sin());
        let t = d.cross(Vec3::Y);
        // blades droop under their weight
        let at = |q: f32| hub + v(0.0, hy - 0.02 - 0.26 * q * q, 0.0) + d * rotor * 0.5 * q;
        let o = hub + Vec3::Y * (hy + 0.0);
        bar(k, o + d * 0.15, at(0.12), 0.09, &alloy([0.4, 0.41, 0.43]));
        pipe(k, &[hub + v(0.0, 2.98, 0.0) + d * 0.22, at(0.075) + t * 0.13], 0.018, 5, &alloy([0.6, 0.6, 0.62]));
        for j in 0..5 {
            let (q0, q1) = (0.1 + j as f32 * 0.18, 0.1 + (j + 1) as f32 * 0.18);
            let n = v(d.x * 0.52 * q0 * 0.26 / rotor, 1.0, 0.0).normalize();
            k.beam(at(q0), at(q1), n, 0.3, 0.032, &if j == 4 { paint([0.8, 0.78, 0.7]) } else { black });
        }
    }
    // skids with their cross tubes, the step
    for x in [-1.0f32, 1.0] {
        let sk: Vec<Vec3> = [(0.55, 0.42), (0.68, 0.2), (0.95, 0.07), (1.4, 0.05), (4.7, 0.05), (4.95, 0.07)].iter().map(|q| v(x * 1.08, q.1, z0 + q.0)).collect();
        pipe(k, &sk, 0.045, 8, &paint([0.2, 0.205, 0.21]));
        for z in [1.45f32, 3.75] {
            pipe(k, &[v(x * 1.08, 0.07, z0 + z), v(x * 0.95, 0.38, z0 + z), v(x * 0.62, 0.6, z0 + z), v(0.0, 0.62, z0 + z)], 0.04, 8, &paint([0.2, 0.205, 0.21]));
        }
        k.obox(v(x * 1.05, 0.36, z0 + 1.9), [Vec3::X, Vec3::Y, Vec3::Z], v(0.09, 0.015, 0.8), &paint([0.24, 0.245, 0.25]));
        // tailplane with end plates
        let f = Foil::new(&[rib(v(0.0, 2.12, z0 + l - 1.75), 0.55, 0.1, Vec3::Y), rib(v(x * 1.15, 2.12, z0 + l - 1.7), 0.5, 0.1, Vec3::Y)], 0.0).fine(4);
        f.draw(k, w, &[], &flat_uv);
        let g = Foil::new(&[rib(v(x * 1.15, 1.8, z0 + l - 1.72), 0.5, 0.07, Vec3::X), rib(v(x * 1.15, 2.1, z0 + l - 1.78), 0.6, 0.07, Vec3::X), rib(v(x * 1.15, 2.6, z0 + l - 1.6), 0.45, 0.07, Vec3::X)], 0.0).fine(4);
        g.draw(k, g0, &[], &side_uv);
    }
    // fin above and below, tail rotor
    let zt = z0 + l;
    let f = Foil::new(&[rib(v(0.0, 2.1, zt - 0.75), 1.05, 0.14, Vec3::X), rib(v(0.0, 2.7, zt - 0.3), 0.85, 0.13, Vec3::X), rib(v(0.0, 3.25, zt + 0.08), 0.6, 0.12, Vec3::X)], 0.0).fine(5);
    f.draw(k, g0, &[], &side_uv);
    let f = Foil::new(&[rib(v(0.0, 2.14, zt - 0.6), 0.8, 0.12, Vec3::X), rib(v(0.0, 1.45, zt - 0.25), 0.4, 0.12, Vec3::X)], 0.0).fine(4);
    f.draw(k, w, &[], &side_uv);
    let t = v(-0.24, 2.78, half - 0.72);
    drum(k, t + Vec3::X * 0.24, t, 0.06, 0.05, 8, &chrome());
    for i in 0..2 {
        let a = i as f32 * PI + 0.9;
        let d = v(0.0, a.sin(), a.cos());
        k.beam(t + d * 0.08, t + d * 0.7, Vec3::X, 0.15, 0.022, &black);
        k.beam(t + d * 0.7, t + d * 0.92, Vec3::X, 0.15, 0.022, &paint([0.7, 0.12, 0.08]));
    }
    lathe(k, v(0.0, 2.9, z0 + 3.4), Vec3::Y, &[[-0.03, 0.07], [0.06, 0.05], [0.1, 0.0]], 8, &lamp([0.9, 0.08, 0.04]));
    pipe(k, &[v(0.0, 0.55, z0 + 2.2), v(0.0, 0.3, z0 + 2.45), v(0.0, 0.28, z0 + 2.6)], 0.012, 4, &black);
}

fn evtol(k: &mut Kb, s: &SiteItem) {
    let [span, h, len] = s.size;
    let half = len * 0.5;
    let c0 = mute(s.col(0, [0.1, 0.4, 0.5]));
    let (g0, w) = (gloss(c0), g_white());
    let l = len - 0.5;
    let z0 = -half;
    let b = Body::new(z0, &[[0.0, 0.0, 1.08, 1.08, 1.0], [0.08, 0.28, 1.28, 0.9, 1.0], [0.5, 0.6, 1.56, 0.72, 0.95], [1.2, 0.8, 1.98, 0.6, 0.92], [2.0, 0.86, 2.28, 0.56, 0.9], [3.0, 0.84, 2.36, 0.62, 0.9], [4.2, 0.62, 2.32, 0.98, 0.92], [5.6, 0.32, 2.22, 1.5, 0.95], [l - 0.6, 0.12, 2.12, 1.84, 1.0], [l, 0.02, 2.05, 1.95, 1.0]]);
    {
        let glass = pane();
        let areas = vec![
            // one canopy from the nose over the seats, doors behind a slim post
            area(glass, move |q: Vec3| { let d = q.z - z0; (1.32 + 0.09 * d - q.y).max(d - 1.62 - (q.y - 1.3) * 0.28).max(0.18 - d) }),
            pane_area(glass, move |q: Vec3| Vec2::new(q.z - z0, q.y), &[[1.78, 1.45], [2.72, 1.5], [2.82, 1.98], [1.94, 2.02]], move |q: Vec3| 0.4 - q.x.abs()),
            pane_area(glass, move |q: Vec3| Vec2::new(q.z - z0, q.y), &[[3.02, 1.54], [3.7, 1.66], [3.55, 1.96], [3.08, 1.98]], move |q: Vec3| 0.3 - q.x.abs()),
            area(g0, move |q: Vec3| q.y - 0.92 - ((q.z - z0) / 9.0).powi(2) * 1.9),
        ];
        b.draw(k, &stations(l, 2.0, 5.0, 13, 8, 6), 32, w, &areas, None);
    }
    for x in [-1.0f32, 1.0] {
        b.door(k, x, [2.28, 1.4], [0.6, 0.66], 0.18, 0.014, &gloss([0.4, 0.41, 0.42]));
        b.words(k, x, [4.55, 1.62], &s.text, lettering::face_for(s.year, &s.region, "airline", s.seed), 0.24, 1.7, &g0);
    }
    let hs = span * 0.5;
    let first = k.m.vertices.len();
    let i0 = k.m.indices.len();
    let wf = Foil::new(&[rib(v(0.0, 2.3, z0 + 2.5), 1.35, 0.16, Vec3::Y), rib(v(hs * 0.4, 2.36, z0 + 2.62), 1.15, 0.14, Vec3::Y), rib(v(hs * 0.8, 2.42, z0 + 2.75), 0.95, 0.13, Vec3::Y), rib(v(hs * 0.95, 2.47, z0 + 2.86), 0.74, 0.12, Vec3::Y)], 0.02);
    wf.draw(k, w, &[], &flat_uv);
    wf.line(k, &[(1.1, 0.74), (2.9, 0.74)], true, 0.014, &gloss([0.45, 0.46, 0.47]));
    let black = paint([0.12, 0.125, 0.13]);
    for f in [0.36f32, 0.78] {
        // a boom with a lifting rotor at each end
        let px = hs * f;
        let y = 2.36;
        let bm = Body::new(z0 + 0.3, &[[0.0, 0.0, 0.0, 0.0, 1.0], [0.25, 0.13, 0.13, -0.15, 1.0], [1.0, 0.17, 0.16, -0.19, 0.95], [4.4, 0.16, 0.15, -0.17, 0.95], [5.4, 0.11, 0.1, -0.11, 1.0], [5.75, 0.0, 0.0, 0.0, 1.0]]);
        let from = k.m.vertices.len();
        bm.draw(k, &[0.0, 0.06, 0.25, 0.6, 1.0, 2.5, 4.4, 5.0, 5.4, 5.65, 5.75], 14, w, &[area(g0, move |q: Vec3| (q.z - z0 - 1.55).abs() - 0.12)], None);
        shift(k, from, Mat3::IDENTITY, v(px, y, 0.0));
        for z in [z0 + 0.95, z0 + 5.3] {
            let c = v(px, y, z);
            lathe(k, c, Vec3::Y, &[[0.1, 0.13], [0.3, 0.115], [0.34, 0.09]], 12, &alloy([0.45, 0.46, 0.48]));
            lathe(k, c, Vec3::Y, &[[0.34, 0.14], [0.42, 0.13], [0.47, 0.06], [0.48, 0.0]], 12, &w);
            for a in [0.35f32, 0.35 + PI] {
                let d = v(a.cos(), 0.0, a.sin());
                let up = v(-d.z * 0.16, 1.0, d.x * 0.16).normalize();
                for (q0, q1, cw) in [(0.1f32, 0.45, 0.15), (0.45, 0.95, 0.17), (0.95, 1.18, 0.13)] { k.beam(c + Vec3::Y * 0.4 + d * q0, c + Vec3::Y * 0.4 + d * q1, up, cw, 0.022, &if q1 > 1.0 { paint([0.8, 0.78, 0.7]) } else { black }); }
            }
        }
    }
    // skids, the leaning tail
    let sk: Vec<Vec3> = [(0.75, 0.32), (0.95, 0.12), (1.25, 0.045), (4.3, 0.045), (4.5, 0.06)].iter().map(|q| v(0.92, q.1, z0 + q.0)).collect();
    pipe(k, &sk, 0.045, 8, &paint([0.22, 0.225, 0.23]));
    for z in [1.7f32, 3.6] { pipe(k, &[v(0.92, 0.05, z0 + z), v(0.8, 0.4, z0 + z), v(0.45, 0.7, z0 + z)], 0.04, 8, &paint([0.22, 0.225, 0.23])); }
    let n = v(-0.8, 1.0, 0.0).normalize();
    let t = Foil::new(&[rib(v(0.02, 2.0, half - 1.75), 1.15, 0.1, n), rib(v(h - 2.0 - 0.45, h - 0.4, half - 1.0), 0.75, 0.1, n), rib(v(h - 2.0 - 0.08, h - 0.05, half - 0.78), 0.62, 0.09, n)], 0.0).fine(5);
    t.draw(k, g0, &[], &side_uv);
    lathe(k, v(hs * 0.955, 2.48, z0 + 2.95), v(1.0, 0.0, -0.4), &[[-0.05, 0.05], [0.05, 0.035], [0.07, 0.0]], 8, &lamp([0.05, 0.9, 0.3]));
    mirror(k, first, i0);
    // the pushing propeller
    let from = k.m.vertices.len();
    propeller(k, Vec3::ZERO, 0.95, 5, 0.12, 0.14, w);
    shift(k, from, Mat3::from_rotation_y(PI), v(0.0, 2.0, z0 + l + 0.05));
}

// ------------------------------------------------------------------ a winged spacecraft

fn spaceplane(k: &mut Kb, s: &SiteItem) {
    let [span, h, len] = s.size;
    let half = len * 0.5;
    let c0 = mute(s.col(0, [0.1, 0.2, 0.5]));
    let y = 4.4;
    let l = len - 2.6;
    let z0 = -half;
    // blunt nose, stepped crew cabin, a square bay, the pods of the engines over the tail
    let b = Body::new(z0, &[[0.0, 0.0, y - 0.95, y - 0.95, 1.0], [0.12, 0.62, y - 0.42, y - 1.42, 0.95], [0.6, 1.15, y + 0.05, y - 1.75, 0.92], [1.8, 1.75, y + 0.62, y - 2.05, 0.88], [3.2, 2.15, y + 1.1, y - 2.2, 0.82], [4.3, 2.4, y + 1.75, y - 2.28, 0.76], [5.4, 2.52, y + 2.25, y - 2.3, 0.72], [7.0, 2.6, y + 2.4, y - 2.3, 0.68], [22.0, 2.62, y + 2.4, y - 2.3, 0.66], [l - 3.0, 2.7, y + 2.4, y - 2.2, 0.68], [l, 2.75, y + 2.35, y - 1.7, 0.75]]);
    let tile = plates([0.12, 0.12, 0.13]);
    let white = plates([0.86, 0.865, 0.85]);
    let carbon = plates([0.36, 0.36, 0.37]);
    {
        let glass = pane();
        let zr = move |q: Vec3| q.z - z0;
        let areas = vec![
            pane_area(glass, move |q: Vec3| Vec2::new(q.x.abs(), q.y - y), &[[0.06, 1.3], [0.78, 1.24], [0.8, 1.74], [0.06, 1.92]], move |q: Vec3| (zr(q) - 5.2).max(3.0 - zr(q))),
            pane_area(glass, move |q: Vec3| Vec2::new(q.x.abs(), q.y - y), &[[0.95, 1.2], [1.62, 1.06], [1.5, 1.52], [0.97, 1.68]], move |q: Vec3| (zr(q) - 5.4).max(3.0 - zr(q))),
            pane_area(glass, move |q: Vec3| Vec2::new(zr(q), q.y - y), &[[4.62, 0.98], [5.2, 0.98], [5.2, 1.42], [4.9, 1.45]], move |q: Vec3| 1.8 - q.x.abs()),
            area(carbon, move |q: Vec3| zr(q) - 0.75 - (y - 0.95 - q.y) * 0.25),
            // black tiles below and round the windows
            area(tile, move |q: Vec3| q.y - y + 0.75 - (1.0 - zr(q) / 5.5).max(0.0) * 1.2),
            area(tile, move |q: Vec3| poly(Vec2::new(zr(q), q.y - y), &[[3.5, 0.9], [5.4, 0.8], [5.5, 1.6], [4.6, 2.1], [3.8, 2.0]], 0.1)),
        ];
        // tiles are about a hand wide: seen as a fine grid
        let f = |a: f32, d: f32| b.p(d, a);
        let out = |_: f32, _: f32, p: Vec3| v(p.x, p.y - b.mid(p.z - z0), if p.z < z0 + 0.4 { -0.6 } else { 0.0 });
        Skin { f: &f, out: &out, m: white, areas: &areas, tone: Some(&|p, c| c * (0.93 + 0.1 * drift(5, p.z * 0.8 + p.y * 2.1))), uv: &|a, d, _| [a * 7.0, d * 2.6] }.draw(k, &steps(0.0, TAU, 40), &stations(l, 7.0, 22.0, 18, 8, 6));
    }
    // the bay doors
    let seam = paint([0.45, 0.45, 0.44]);
    pipe(k, &[v(0.0, y + 2.4, z0 + 7.0), v(0.0, y + 2.4, z0 + 26.0)], 0.03, 4, &seam);
    for d in [7.0f32, 11.75, 16.5, 21.25, 26.0] { b.hoop(k, d, 40, 0.035, 0.006, &seam); }
    for x in [-1.0f32, 1.0] {
        b.door(k, x, [5.7, y - 0.05], [0.5, 0.5], 0.45, 0.03, &seam);
        b.words(k, x, [15.0, y + 0.45], &s.text, lettering::face_for(s.year, &s.region, "airline", s.seed), 1.0, 10.5, &gloss(c0));
        // small thrusters in the nose
        for i in 0..3 { b.window(k, x, [2.3 + i as f32 * 0.32, y - 0.1], [0.11, 0.11], 0.01, &gap()); }
    }
    let hs = span * 0.5;
    let first = k.m.vertices.len();
    let i0 = k.m.indices.len();
    // a double delta: a long glove, then the wing
    let te = half - 4.2;
    let wf = Foil::new(&[rib(v(1.6, y - 1.75, z0 + 8.0), te - z0 - 8.0, 0.045, Vec3::Y), rib(v(2.9, y - 1.72, z0 + 11.0), te - z0 - 11.0, 0.055, Vec3::Y), rib(v(4.3, y - 1.68, z0 + 17.4), te - z0 - 17.4, 0.08, Vec3::Y), rib(v(8.0, y - 1.52, z0 + 21.8), te - z0 - 22.0, 0.09, Vec3::Y), rib(v(hs - 0.6, y - 1.35, z0 + 26.0), te - z0 - 26.6, 0.1, Vec3::Y)], 0.0).fine(9);
    {
        let fr = &wf;
        let nose = move |q: Vec3| { let mut z = fr.ribs[0].le.z; for i in 0..fr.ribs.len() - 1 { let (a, c) = (fr.ribs[i].le, fr.ribs[i + 1].le); if q.x >= a.x && c.x > a.x { z = a.z + (c.z - a.z) * ((q.x - a.x) / (c.x - a.x)).min(1.0); } } q.z - z - 0.55 };
        let yy = move |q: Vec3| q.y - (y - 1.76 + (q.x - 1.6) * 0.044);
        wf.draw(k, white, &[area(carbon, nose), area(tile, yy)], &|_, _, q| [q.x * 2.6, q.z * 2.6 + 100.0]);
    }
    wf.line(k, &[(1.3, 0.8), (2.6, 0.72), (3.9, 0.7)], true, 0.05, &paint(DARK));
    wf.line(k, &[(2.9, 0.72), (2.9, 0.985)], true, 0.05, &paint(DARK));
    // the pods of the orbital engines, main nozzles
    let pod = Body::new(half - 9.4, &[[0.0, 0.0, 1.9, 1.9, 1.0], [0.8, 0.55, 2.45, 1.3, 0.9], [2.6, 1.0, 3.1, 1.1, 0.85], [5.0, 1.1, 3.25, 1.1, 0.85], [6.6, 0.95, 3.05, 1.2, 0.9]]);
    let from = k.m.vertices.len();
    pod.draw(k, &stations(6.6, 2.6, 5.0, 6, 2, 2), 20, white, &[area(tile, |q: Vec3| q.y - 1.2)], None);
    pod.cap(k, 20, &tile);
    lathe(k, v(0.1, 2.3, half - 2.85), v(0.12, 0.15, 1.0), &[[0.0, 0.22], [0.4, 0.32], [1.1, 0.52], [1.09, 0.49], [0.4, 0.29], [0.1, 0.1]], 16, &alloy([0.34, 0.32, 0.31]));
    shift(k, from, Mat3::IDENTITY, v(1.75, y - 0.1, 0.0));
    nozzle(k, v(1.3, y - 0.5, half - 2.62), v(0.05, -0.12, 1.0));
    let mz = half - 11.0;
    let leg = gloss([0.8, 0.81, 0.82]);
    drum(k, v(3.5, y - 1.9, mz), v(3.5, 1.3, mz), 0.2, 0.18, 12, &leg);
    drum(k, v(3.5, 1.3, mz), v(3.5, 0.58, mz), 0.12, 0.12, 10, &chrome());
    bar(k, v(3.5, 1.35, mz), v(3.5, y - 1.95, mz - 2.0), 0.14, &leg);
    drum(k, v(3.0, 0.58, mz), v(4.0, 0.58, mz), 0.1, 0.1, 8, &leg);
    for q in [-0.45f32, 0.45] { tyre(k, v(3.5 + q, 0.58, mz), 0.58, 0.42, 20); }
    k.obox(v(4.25, y - 2.45, mz - 0.6), [v(1.0, 0.12, 0.0).normalize(), v(-0.12, 1.0, 0.0).normalize(), Vec3::Z], v(0.05, 0.68, 1.9), &tile);
    mirror(k, first, i0);
    b.cap(k, 40, &tile);
    nozzle(k, v(0.0, y + 1.15, half - 2.62), v(0.0, 0.1, 1.0));
    // the split rudder, the flap under the engines
    let f = Foil::new(&[rib(v(0.0, y + 2.2, half - 10.2), 7.0, 0.1, Vec3::X), rib(v(0.0, y + 5.2, half - 7.6), 5.6, 0.1, Vec3::X), rib(v(0.0, h - 0.35, half - 4.2), 3.7, 0.1, Vec3::X)], 0.0);
    f.draw(k, white, &[area(tile, move |q: Vec3| (q.z - (half - 10.2) - (q.y - y - 2.2) * 0.8) - 0.5), area(gloss(c0), move |q: Vec3| (q.y - h + 2.6).abs() - 0.45)], &|_, _, q| [q.z * 2.0, q.y * 2.0]);
    for t in [true, false] { f.line(k, &[(0.15, 0.64), (1.95, 0.6)], t, 0.05, &paint(DARK)); }
    k.obox(v(0.0, y - 2.05, half - 1.9), [Vec3::X, v(0.0, 1.0, -0.06).normalize(), v(0.0, 0.06, 1.0).normalize()], v(2.4, 0.14, 1.1), &tile);
    // nose leg
    let nz = z0 + 5.4;
    drum(k, v(0.0, y - 2.1, nz), v(0.0, 1.1, nz), 0.14, 0.13, 12, &leg);
    drum(k, v(0.0, 1.1, nz), v(0.0, 0.42, nz), 0.08, 0.08, 10, &chrome());
    bar(k, v(0.0, 1.15, nz), v(0.0, y - 2.2, nz - 1.5), 0.1, &leg);
    drum(k, v(-0.3, 0.42, nz), v(0.3, 0.42, nz), 0.07, 0.07, 8, &leg);
    for q in [-0.27f32, 0.27] {
        tyre(k, v(q, 0.42, nz), 0.42, 0.24, 18);
        k.obox(v(q * 2.6, y - 2.72, nz), [Vec3::X, Vec3::Y, Vec3::Z], v(0.04, 0.5, 1.2), &tile);
    }
}

/// A rocket nozzle: a flared bell, dark inside, with cooling hoops round it.
fn nozzle(k: &mut Kb, o: Vec3, way: Vec3) {
    let m = alloy([0.42, 0.4, 0.38]);
    let p = [[0.0f32, 0.42f32], [0.25, 0.36], [0.6, 0.62], [1.2, 0.92], [1.9, 1.12], [2.5, 1.2]];
    lathe(k, o, way, &p, 24, &m);
    let mut q: Vec<[f32; 2]> = p.iter().rev().map(|a| [a[0], a[1] - 0.05]).collect();
    q.insert(0, [2.5, 1.2]);
    lathe(k, o, way, &q[..q.len() - 1], 24, &paint([0.16, 0.15, 0.15]));
    lathe(k, o, way, &[[0.3, 0.4], [0.3, 0.0]], 12, &gap());
    for i in 1..6 { let d = 0.6 + i as f32 * 0.32; let r = curve(&p.map(|a| (a[0], a[1])), d) + 0.012; lathe(k, o, way, &[[d - 0.04, r - 0.03], [d - 0.03, r + 0.02], [d + 0.03, r + 0.03], [d + 0.04, r]], 24, &m); }
}
