//! Wooden vessels, from the dugout to the full-rigged ship.

use super::super::kit::{Kb, Mat, M_PLASTER, M_TIMBER, M_WOOD};
use super::super::lettering;
use super::super::sitekit::{bx, paint, v, SiteItem};
use super::hull::{Coat, Hull};
use super::skin::*;
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

struct Rig {
    spar: Mat,
    rope: Mat,
    tar: Mat,
    cloth: Mat,
    set: bool,
}

pub fn ship(k: &mut Kb, kind: &str, s: &SiteItem, d: f32, set: bool) {
    let [beam, high, len] = s.size;
    let half = len * 0.5;
    let c0 = s.col(0, [0.6, 0.15, 0.1]);
    let plank = Mat::new(M_TIMBER, match kind { "sailing" => [0.16, 0.12, 0.09], "dhow" => [0.42, 0.28, 0.17], "junk" => [0.36, 0.23, 0.14], "canoe" => [0.4, 0.28, 0.18], "roman" => [0.33, 0.22, 0.14], _ => [0.36, 0.26, 0.17] });
    let bottom = Mat::new(M_TIMBER, match kind { "sailing" => [0.3, 0.24, 0.17], "boat" => [0.34, 0.14, 0.1], "dhow" => [0.62, 0.6, 0.54], "canoe" => [0.3, 0.21, 0.14], _ => [0.2, 0.15, 0.11] });
    // a dugout is one log, not planks
    let (plank, bottom) = if kind == "canoe" { (Mat { id: M_WOOD, ..plank }, Mat { id: M_WOOD, ..bottom }) } else { (plank, bottom) };
    let deckm = Mat::new(M_WOOD, [0.52, 0.42, 0.3]);
    let dark = Mat::new(M_WOOD, [0.17, 0.12, 0.09]);
    let light = Mat::new(M_WOOD, [0.5, 0.37, 0.23]);
    let rig = Rig {
        spar: Mat::new(M_WOOD, [0.46, 0.33, 0.2]), rope: Mat::new(M_WOOD, [0.42, 0.35, 0.25]), tar: Mat::new(M_WOOD, [0.12, 0.1, 0.09]),
        cloth: Mat::new(M_PLASTER, match kind { "junk" => [0.5, 0.28, 0.18], "cog" if s.seed % 2 == 0 => c0.map(|c| c * 0.7 + 0.1), _ => [0.78, 0.73, 0.62] }), set,
    };
    let open = matches!(kind, "canoe" | "boat");
    let wall = match kind {
        "canoe" => vec![(0.0, 0.03), (1.0, 0.03)],
        "boat" => vec![(0.0, d * 0.5), (1.0, d * 0.45)],
        "sailing" => vec![(0.0, 1.5), (0.17, 1.4), (0.19, 0.95), (0.62, 0.95), (0.625, 2.5), (0.8, 2.7), (0.805, 4.3), (1.0, 4.9)],
        "junk" => vec![(0.0, 1.4), (0.13, 1.2), (0.15, 0.6), (0.7, 0.6), (0.705, 2.2), (0.86, 2.5), (0.865, 3.6), (1.0, 4.2)],
        "dhow" => vec![(0.0, 0.7), (0.2, 0.5), (0.72, 0.5), (0.725, 1.5), (1.0, 2.0)],
        "roman" => vec![(0.0, 0.8), (0.8, 0.7), (1.0, 1.0)],
        _ => vec![(0.0, 0.9), (1.0, 0.9)],
    };
    let h = Hull {
        len, beam, deck: d, draught: len * match kind { "canoe" => 0.03, "boat" => 0.07, "junk" | "roman" => 0.075, _ => 0.095 },
        entry: match kind { "canoe" => [0.5, 0.42], "cog" => [0.38, 0.26], "junk" => [0.4, 0.22], "sailing" => [0.36, 0.22], "roman" => [0.46, 0.36], _ => [0.48, 0.38] },
        run: match kind { "canoe" => [0.5, 0.42], "junk" => [0.42, 0.3], "roman" => [0.48, 0.34], _ => [0.44, 0.34] },
        sheer: match kind { "canoe" => [len * 0.035, len * 0.03], "roman" => [d * 0.7, d * 1.2], "junk" => [d * 0.75, d * 1.0], "sailing" => [d * 0.22, d * 0.45], "cog" => [d * 0.5, d * 0.6], "boat" => [d * 0.8, d * 0.35], _ => [d * 1.1, d * 0.5] },
        rake: match kind { "dhow" => [len * 0.17, len * 0.04], "boat" => [len * 0.08, len * 0.03], "sailing" => [len * 0.055, len * 0.03], "cog" => [len * 0.12, len * 0.08], "junk" => [len * 0.1, len * 0.04], "roman" => [len * 0.07, len * 0.06], _ => [len * 0.05, len * 0.04] },
        transom: match kind { "junk" => 0.7, "sailing" => 0.66, "dhow" => 0.55, "boat" => 0.5, _ => 0.0 },
        bilge: [beam * match kind { "junk" => 0.4, "canoe" => 0.42, _ => 0.44 }, (len * 0.095 + d * if kind == "sailing" { 0.35 } else { 0.5 }).min(d + len * 0.05)],
        tumble: match kind { "sailing" => 0.14, "roman" | "cog" => 0.02, _ => 0.0 },
        wall,
    };
    let hh = &h;
    let line = d * match kind { "sailing" => 0.06, "canoe" => 0.0, _ => 0.1 };
    let mut areas: Vec<Area> = vec![];
    // how high a point lies between the water and the deck where it is
    let share = move |p: Vec3| (p.y - hh.deck_y(p.z)) / d;
    match kind {
        "sailing" => {
            // bands of ochre between black, the way ships of the line were painted
            let ochre = Mat::new(M_TIMBER, if s.seed % 3 == 0 { [0.62, 0.6, 0.54] } else { [0.5, 0.36, 0.16] });
            areas.push(area(plank, move |p| share(p) + 0.62));
            areas.push(area(ochre, move |p| share(p) + 0.26));
            areas.push(area(plank, move |p| p.y - hh.deck_y(p.z) - 0.55));
            areas.push(area(Mat::new(M_TIMBER, [0.36, 0.25, 0.14]), |_| -1.0));
        }
        "roman" => areas.push(area(plank, move |p| share(p) + 0.12)),
        "junk" | "dhow" => areas.push(area(plank, move |p| share(p) - 0.02)),
        "boat" => areas.push(area(Mat::new(M_TIMBER, c0.map(|c| c * 0.75 + 0.05)), move |p| share(p) - 0.12)),
        _ => {}
    }
    match kind {
        "roman" | "junk" => areas.push(area(Mat::new(M_TIMBER, c0.map(|c| c * 0.7 + 0.04)), |_| -1.0)),
        "dhow" => areas.push(area(Mat::new(M_TIMBER, [0.54, 0.47, 0.36]), |_| -1.0)),
        "boat" => areas.push(area(Mat::new(M_TIMBER, [0.74, 0.72, 0.66]), |_| -1.0)),
        _ => {}
    }
    let coat = Coat { side: plank, under: bottom, deck: deckm, line, areas, inner: if kind == "sailing" { Mat::new(M_TIMBER, [0.4, 0.16, 0.1]) } else { light }, plate: 1.0, planks: true };
    if open {
        // an open boat: the shell with its inside, a bottom to stand on
        open_hull(k, &h, coat, s, line);
    } else {
        h.draw(k, &coat, s.seed + 3, 44, 7, 0.75);
    }
    // stem, keel and sternpost as timbers of their own
    let post = |k: &mut Kb, a: f32, b: f32, t: f32, w: f32| {
        let l: Vec<Vec3> = (0..=9).map(|i| { let q = a + (b - a) * i as f32 / 9.0; let p = h.p(t, q); v(0.0, p.y, p.z + if t < 0.5 { -w * 0.35 } else { w * 0.35 }) }).collect();
        for e in l.windows(2) { k.beam(e[0], e[1] + (e[1] - e[0]) * 0.06, Vec3::X, w * 1.7, w, &dark); }
    };
    let tw = (len * 0.008).clamp(0.05, 0.36);
    post(k, -1.0, if kind == "canoe" { 1.0 } else { 2.0 }, 0.0, tw);
    if h.transom < 0.05 { post(k, -1.0, if kind == "canoe" { 1.0 } else { 2.0 }, 1.0, tw); }
    if !open {
        // wales: heavy strakes that stand out and follow the sheer
        let t = (len * 0.0035).clamp(0.04, 0.16);
        for (w, q) in match kind { "sailing" => vec![(0.32, 1.5), (0.73, 1.2), (0.99, 1.0)], "cog" => vec![(0.45, 1.3), (0.72, 1.2), (0.98, 1.2)], _ => vec![(0.62, 1.2), (0.96, 1.2)] } {
            h.wale(k, 0.012, 0.998, w, 0.0, t * 2.4 * q, t * q, 40, &dark);
        }
        h.wale(k, 0.012, 0.998, 1.96, 0.0, t * 1.3, t * 1.2, 40, &dark);
        cap_rail(k, &h, t, &if kind == "sailing" { dark } else { light });
    } else {
        cap_rail(k, &h, tw * 0.55, &dark);
    }
    match kind {
        "canoe" => {
            for i in 0..4 {
                let z = -half * 0.5 + i as f32 * len * 0.17;
                bx(k, v(0.0, h.deck_y(z) - 0.06, z), v(h.deck_half(z) * 1.9, 0.035, 0.16), &light);
            }
            // two paddles laid across
            for (x, z) in [(0.2f32, -0.1f32), (-0.22, 0.05)] {
                let (a, b) = (v(beam * x, d + 0.02, len * z), v(beam * x * 1.7, d + 0.1, len * (z + 0.17)));
                spar(k, &[a, b], |_| 0.018, 6, &light);
                let e = (b - a).normalize();
                k.obox(b + e * 0.22, [e, e.cross(Vec3::Y).normalize(), e.cross(Vec3::Y).normalize().cross(e)], v(0.26, 0.08, 0.012), &light);
            }
            return;
        }
        "boat" => {
            for i in 0..4 {
                let z = -half * 0.52 + i as f32 * len * 0.22;
                bx(k, v(0.0, h.deck_y(z) + d * 0.12, z), v(h.deck_half(z) * 1.98, 0.045, 0.26), &light);
            }
            // oars along the thwarts, a coil of rope, a heap of net, floats
            for x in [-1.0f32, 1.0] {
                let (a, b) = (v(x * beam * 0.16, d * 1.22, -len * 0.26), v(x * beam * 0.13, d * 1.27, len * 0.22));
                spar(k, &[a, b], |t| 0.032 - 0.008 * t, 6, &light);
                bx(k, a - Vec3::Z * 0.35, v(0.14, 0.025, 0.8), &light);
                for z in [-0.12f32, 0.1] { let p = h.at(z * len, h.deck_y(z * len) + h.wall_at(0.5) * 0.98); pipe(k, &[v(p.x * x, p.y, p.z), v(p.x * x, p.y + 0.12, p.z)], 0.018, 4, &dark); }
            }
            for i in 0..3 { let l: Vec<Vec3> = (0..=12).map(|j| { let a = j as f32 / 12.0 * TAU; v(a.cos() * (0.26 - 0.03 * i as f32), d * 0.5 + 0.05 + 0.05 * i as f32, len * 0.29 + a.sin() * (0.26 - 0.03 * i as f32)) }).collect(); pipe(k, &l, 0.028, 5, &rig.rope); }
            for i in 0..7 { let q = |j: u64| noise(s.seed + 5, i * 3 + j); let c = v((q(0) - 0.5) * beam * 0.35, d * 0.5 + 0.12, len * (0.02 + 0.09 * q(1))); lathe(k, c, v(q(2) - 0.5, 0.4, q(0) - 0.5), &[[-0.09, 0.0], [-0.06, 0.07], [0.0, 0.09], [0.06, 0.07], [0.09, 0.0]], 8, &paint([0.65, 0.3, 0.12])); }
        }
        _ => castles(k, kind, s, &h, plank, deckm, dark, light),
    }
    let mh = high - d;
    match kind {
        "sailing" => full_rig(k, s, &h, &rig, mh, &dark),
        "dhow" | "boat" => lateen(k, &h, &rig, mh, kind == "dhow"),
        "junk" => {
            for (z, q) in [(-half + len * 0.2, 0.72), (len * 0.03, 1.0), (half - len * 0.15, 0.55)] { lug(k, &h, &rig, z, mh * q, len * 0.25 * q, s.seed); }
        }
        _ => {
            // one mast and one square sail
            let foot = v(0.0, h.deck_y(-len * 0.03), -len * 0.03);
            spar(k, &[foot, foot + Vec3::Y * mh * 0.6, foot + Vec3::Y * mh], |t| 0.012 * len * (1.0 - 0.45 * t), 12, &rig.spar);
            shrouds(k, &h, &rig, foot, mh * 0.8, 5, len * 0.028);
            square(k, &rig, foot + v(0.0, mh * 0.86, -len * 0.018), len * if kind == "cog" { 0.52 } else { 0.62 }, mh * 0.62, 0.92, foot.y + mh, if kind == "cog" { 3 } else { 0 });
            rope(k, foot + Vec3::Y * mh * 0.97, h.p(0.0, 2.0) * v(0.0, 1.0, 1.0), 0.03, 0.0, &rig.tar);
            for x in [-1.0f32, 1.0] { rope(k, foot + Vec3::Y * mh * 0.95, h.p(0.97, 1.8) * v(x, 1.0, 1.0), 0.025, 0.0, &rig.rope); }
            if kind == "cog" {
                // a fighting top at the masthead
                lathe(k, foot + Vec3::Y * mh * 0.93, Vec3::Y, &[[0.0, 0.0], [0.0, 0.45], [0.8, 0.75], [0.8, 0.68], [0.08, 0.4], [0.08, 0.0]], 12, &light);
            }
            if kind == "roman" {
                // the steering sail on its slanting spar, two steering oars at the quarters
                let a = v(0.0, h.deck_y(-half * 0.75) + 0.4, -half + len * 0.12);
                let b = v(0.0, d + mh * 0.42, -half - len * 0.06);
                spar(k, &[a, b], |t| len * (0.0065 - 0.002 * t), 9, &rig.spar);
                if set { square(k, &rig, a.lerp(b, 0.86) - Vec3::Y * 0.2, len * 0.17, mh * 0.2, 0.9, 0.0, 0); }
                rope(k, b, foot + Vec3::Y * mh * 0.8, 0.02, 0.0, &rig.rope);
            }
        }
    }
    if matches!(kind, "roman") {
        for x in [-1.0f32, 1.0] {
            let p = h.p(0.9, 1.7) * v(x, 1.0, 1.0);
            let b = v(p.x + x * 0.5, -h.draught * 0.7, p.z + len * 0.05);
            spar(k, &[p + v(-x * 0.2, 0.9, -len * 0.03), b], |_| 0.09, 7, &light);
            let e = (b - p).normalize();
            k.obox(b - e * 0.9, [e, Vec3::X, e.cross(Vec3::X).normalize()], v(1.5, 0.05, 0.42), &light);
        }
    } else if kind != "canoe" {
        // the rudder on its irons
        let (a, b) = (h.p(1.0, -0.9), h.p(1.0, 0.75));
        k.beam(v(0.0, a.y, a.z + len * 0.012), v(0.0, b.y, b.z + len * 0.012), Vec3::X, len * if kind == "junk" { 0.05 } else { 0.026 }, (len * 0.004).max(0.045), &dark);
        for t in [0.15f32, 0.5, 0.85] { let p = a.lerp(b, t); bx(k, v(0.0, p.y, p.z + len * 0.006), v((len * 0.006).max(0.07), 0.08, len * 0.03), &paint([0.1, 0.1, 0.1])); }
        if kind == "boat" { spar(k, &[v(0.0, h.top(1.0) + d * 0.5, half + 0.1), v(0.0, h.top(1.0) + d * 0.62, half - len * 0.16)], |t| 0.035 - 0.012 * t, 6, &light); }
    }
    let gilt = paint([0.62, 0.47, 0.18]);
    if !open {
        let face = lettering::face_for(s.year, &s.region, "shipping_line", s.seed);
        if h.transom > 0.05 {
            let y = h.top(1.0) + if kind == "sailing" { -0.12 } else { -d * 0.18 };
            lettering::write(k, v(0.0, y, h.p(1.0, 1.0).z + 0.12), Vec3::X, Vec3::Y, &lettering::Text::new(&s.text, face, (d * 0.16).min(0.5)).fit(h.wide(1.0, 1.0) * 1.4), &gilt);
        } else {
            for x in [-1.0f32, 1.0] { h.words(k, x, half - len * 0.2, h.deck_y(half - len * 0.2) - d * 0.22, &s.text, face, d * 0.15, len * 0.13, &gilt); }
        }
    }
}

/// The rail on top of the bulwark, level to walk a hand along.
fn cap_rail(k: &mut Kb, h: &Hull, t: f32, m: &Mat) {
    for x in [1.0f32, -1.0] {
        let l: Vec<Vec3> = steps(0.0, 1.0, 44).iter().map(|q| h.p(*q, 2.0) * v(x, 1.0, 1.0) + Vec3::Y * t * 0.4).collect();
        for e in l.windows(2) { k.beam(e[0], e[1], Vec3::Y, t * 2.6, t * 0.8, m); }
    }
}

/// An open boat or a dugout: outside, inside, ribs, floor boards.
fn open_hull(k: &mut Kb, h: &Hull, c: Coat, s: &SiteItem, line: f32) {
    let ts = { let mut t: Vec<f32> = (0..=22).map(|i| { let q = i as f32 / 22.0; let e = q * q * (3.0 - 2.0 * q); e * 0.5 + q * 0.5 }).collect(); t[0] = 0.0; t };
    let ws = [-1.0f32, -0.8, -0.5, -0.15, 0.2, 0.6, 1.0, 2.0];
    let boat = h.beam > 1.6;
    let thick = if boat { 0.035 } else { 0.04 };
    let inner = if boat { Mat::new(M_TIMBER, [0.5, 0.39, 0.27]) } else { Mat::new(M_WOOD, [0.46, 0.33, 0.21]) };
    let sd = s.seed;
    for x in [1.0f32, -1.0] {
        let f = |t: f32, w: f32| h.p(t, w) * v(x, 1.0, 1.0);
        let o = move |t: f32, w: f32, _: Vec3| v(x, if w < -0.6 { -0.7 } else { 0.0 }, if t < 0.01 { -0.3 } else { 0.0 });
        let mut areas = vec![area(c.under, move |p: Vec3| p.y - line)];
        areas.extend(c.areas.iter().map(|a| Area { sides: a.sides.iter().map(|s| Box::new(move |p: Vec3| s(p)) as Side).collect(), m: a.m }));
        let tone = |p: Vec3, q: Vec3| q * (0.82 + 0.3 * drift(sd, p.z * 2.1 + p.y * 5.0));
        let uv = |_: f32, w: f32, p: Vec3| [(w + 1.0) * 0.55 + 40.0, p.z];
        Skin { f: &f, out: &o, m: c.side, areas: &areas, tone: Some(&tone), uv: &uv }.draw(k, &ts, &ws);
        let g = |t: f32, w: f32| { let p = h.p(t, w); v((p.x - thick).max(0.0) * x, if w < -0.99 { p.y + thick } else { p.y }, p.z + if t < 0.02 { thick } else if t > 0.98 { -thick } else { 0.0 }) };
        Skin { f: &g, out: &move |t, w, p| -o(t, w, p), m: inner, areas: &[], tone: Some(&tone), uv: &uv }.draw(k, &ts, &ws);
        for e in ts.windows(2) {
            let (a, b, p, q) = (f(e[0], 2.0), f(e[1], 2.0), g(e[1], 2.0), g(e[0], 2.0));
            k.quad_uv([a, b, p, q], [[a.z, 0.0], [b.z, 0.0], [p.z, 0.05], [q.z, 0.05]], Vec3::Y, &inner, [1.0; 4]);
        }
        if boat {
            for i in 0..12 {
                let t = 0.1 + i as f32 * 0.07;
                let l: Vec<Vec3> = [-0.9f32, -0.6, -0.2, 0.3, 0.7, 1.0, 1.9].iter().map(|w| g(t, *w) - Vec3::X * x * 0.012).collect();
                pipe(k, &l, 0.022, 4, &Mat::new(M_WOOD, [0.4, 0.3, 0.2]));
            }
        }
    }
    if h.transom > 0.05 {
        for (n, e, m) in [(Vec3::Z, 0.0, c.side), (-Vec3::Z, -0.05, inner)] {
            let f = |a: f32, w: f32| h.p(1.0, w) * v(a, 1.0, 1.0) + Vec3::Z * e;
            Skin { f: &f, out: &move |_, _, _| n, m, areas: &[], tone: None, uv: &|_, _, p| [p.y + 40.0, p.x] }.draw(k, &steps(-1.0, 1.0, 4), &ws);
        }
    }
    for e in ts.windows(2) {
        let r = v(-1.0, 1.0, 1.0);
        let (a, b) = (h.p(e[0], -1.0), h.p(e[1], -1.0));
        k.quad_uv([a, b, b * r, a * r], [[a.x, a.z], [b.x, b.z], [-b.x, b.z], [-a.x, a.z]], -Vec3::Y, &c.under, [1.0; 4]);
        // the floor inside, clear of the water
        let y = if boat { h.deck * 0.45 } else { h.deck * 0.1 };
        let q = |t: f32| { let w = h.find((t - 0.5) * h.len, y).1; v((h.wide(t, w) - thick).max(0.0), y, h.p(t, w).z) };
        let (a, b) = (q(e[0]), q(e[1]));
        k.quad_uv([a, b, b * r, a * r], [[a.z, a.x], [b.z, b.x], [b.z, -b.x], [a.z, -a.x]], Vec3::Y, &c.deck, [0.7; 4]);
    }
}

/// What is built on the hull: cabins at the stern, castles, hatches, gear on deck.
#[allow(clippy::too_many_arguments)]
fn castles(k: &mut Kb, kind: &str, s: &SiteItem, h: &Hull, plank: Mat, deckm: Mat, dark: Mat, light: Mat) {
    let [beam, _, len] = s.size;
    let half = len * 0.5;
    let front = |k: &mut Kb, t: f32, y0: f32, y1: f32| {
        // a bulkhead across the ship, with a door each side
        let p = h.p(t, 1.0);
        let w = p.x * 0.97;
        plate(k, v(0.0, p.y + (y0 + y1) * 0.5, p.z), v(-w, 0.0, 0.0), Vec3::Y * (y1 - y0) * 0.5, &light);
        for x in [-0.5f32, 0.5] { if y1 - y0 > 1.2 { plate(k, v(w * x, p.y + y0 + (y1 - y0) * 0.45, p.z - 0.03), v(-0.36, 0.0, 0.0), Vec3::Y * (y1 - y0) * 0.42, &dark); } }
        bx(k, v(0.0, p.y + y1, p.z), v(w * 2.0, 0.12, 0.22), &dark);
        // stairs down from it and a rail along its edge
        for x in [-1.0f32, 1.0] {
            let a = v(x * w * 0.82, p.y + y1, p.z);
            let b = v(x * w * 0.82, p.y + y0, p.z - (y1 - y0) * 0.75);
            for q in [-0.3f32, 0.3] { k.beam(a + Vec3::X * q, b + Vec3::X * q, Vec3::X, 0.16, 0.05, &dark); }
            for i in 1..6 { bx(k, a.lerp(b, i as f32 / 6.0), v(0.6, 0.035, 0.2), &light); }
        }
        let n = (w * 1.3 / 0.42) as i32;
        for i in 0..=n { let x = -w * 0.65 + w * 1.3 * i as f32 / n as f32; pipe(k, &[v(x, p.y + y1, p.z), v(x, p.y + y1 + 0.85, p.z)], 0.035, 4, &light); }
        bx(k, v(0.0, p.y + y1 + 0.88, p.z), v(w * 1.36, 0.07, 0.12), &dark);
    };
    match kind {
        "sailing" => {
            h.deck_at(k, 0.622, 1.0, 1.85, &deckm, 1.0);
            h.deck_at(k, 0.802, 1.0, 3.6, &deckm, 1.0);
            front(k, 0.622, 0.0, 1.85);
            front(k, 0.802, 1.85, 3.6);
            stern_gallery(k, h, &dark, &plank);
            // guns run in behind closed ports, their lids on red-painted hinges
            let n = (len * 0.55 / 3.0) as i32;
            for x in [-1.0f32, 1.0] {
                for i in 0..n {
                    let t = 0.2 + i as f32 * 0.6 / n as f32;
                    let z = -half + t * len;
                    let y = h.deck_y(z) - h.deck * 0.44;
                    let (tt, w) = h.find(z, y);
                    let (p, nn) = (h.p(tt, w), h.normal(tt, w));
                    let f = v(x, 1.0, 1.0);
                    let al = (Vec3::Z - nn * nn.z).normalize();
                    let up = al.cross(nn).normalize();
                    let up = if up.y < 0.0 { -up } else { up };
                    disc(k, (p + nn * 0.025) * f, al * f * 0.4, up * f * 0.36, nn * f, 4, 1.0, &gap());
                    if i % 4 == 2 { continue; }
                    // open ports: the lid lifted, the muzzle in the opening
                    let hinge = p + up * 0.32 + nn * 0.05;
                    let o = (up * 0.45 + nn).normalize();
                    k.obox((hinge + o * 0.28) * f, [al * f, o * f, al.cross(o) * f], v(0.32, 0.28, 0.035), &dark);
                    let q = p * f;
                    lathe(k, q - nn * f * 0.3, nn * f, &[[0.0, 0.13], [0.75, 0.105], [0.85, 0.135], [0.95, 0.12], [0.95, 0.055], [0.7, 0.05]], 9, &paint([0.09, 0.09, 0.09]));
                }
                // channels that spread the shrouds
                for z in [-half + len * 0.21, len * 0.035, half - len * 0.17] {
                    let p = h.at(z, h.deck_y(z) - 0.15);
                    bx(k, v(x * (p.x + 0.22), h.deck_y(z) - 0.15, z), v(0.5, 0.12, len * 0.075), &dark);
                }
                // the anchor at its cathead
                let c = h.p(0.075, 1.6) * v(x, 1.0, 1.0);
                bx(k, c + v(x * 0.5, 0.1, 0.0), v(1.5, 0.24, 0.24), &dark);
                let a = c + v(x * 0.95, -0.6, 0.2);
                let iron = paint([0.1, 0.1, 0.1]);
                pipe(k, &[a, a + v(-x * 0.1, -2.2, 0.4)], 0.07, 6, &iron);
                pipe(k, &[a + v(0.0, -1.5, -0.75), a + v(-x * 0.08, -2.05, -0.3), a + v(-x * 0.1, -2.25, 0.4), a + v(-x * 0.08, -2.0, 1.1), a + v(0.0, -1.4, 1.45)], 0.07, 6, &iron);
                bx(k, a + v(0.0, -0.15, 0.0), v(1.5, 0.14, 0.14), &light);
            }
            // boat on the booms, gratings, capstan, wheel, belfry
            let zb = -len * 0.09;
            let from = k.m.vertices.len();
            let b = Body::new(zb - 2.9, &[[0.0, 0.02, 0.75, 0.3, 1.0], [0.7, 0.55, 0.65, -0.1, 1.0], [2.5, 0.85, 0.6, -0.25, 0.95], [5.0, 0.6, 0.66, -0.15, 1.0], [5.8, 0.4, 0.7, 0.1, 1.0]]);
            b.draw(k, &steps(0.0, 5.8, 8), 12, paint([0.72, 0.7, 0.62]), &[area(paint([0.38, 0.27, 0.18]), |q: Vec3| 0.52 - q.y)], None);
            b.cap(k, 12, &light);
            super::super::sitekit::shift(k, from, glam::Mat3::IDENTITY, Vec3::Y * (h.deck_y(zb) + 0.75));
            for z in [-0.2f32, 0.14] {
                let c = v(0.0, h.deck_y(z * len), z * len);
                bx(k, c + Vec3::Y * 0.12, v(2.2, 0.24, 1.9), &dark);
                for i in 0..8 { bx(k, c + v(-0.96 + i as f32 * 0.275, 0.26, 0.0), v(0.09, 0.05, 1.8), &light); }
            }
            let c = v(0.0, h.deck_y(len * 0.19), len * 0.095);
            lathe(k, c, Vec3::Y, &[[0.0, 0.5], [0.12, 0.34], [0.8, 0.27], [0.85, 0.5], [1.05, 0.5], [1.05, 0.0]], 12, &dark);
            let c = v(0.0, h.deck_y(len * 0.21) + 1.85 + 0.85, len * 0.205);
            for a in 0..8 { let q = a as f32 / 8.0 * TAU; pipe(k, &[c, c + v(q.cos(), q.sin(), 0.0) * 0.85], 0.025, 4, &light); }
            let l: Vec<Vec3> = (0..=16).map(|i| { let q = i as f32 / 16.0 * TAU; c + v(q.cos(), q.sin(), 0.0) * 0.62 }).collect();
            pipe(k, &l, 0.045, 6, &light);
            bx(k, c + v(0.0, -0.4, 0.25), v(0.4, 0.9, 0.3), &dark);
            // beakhead: rails sweep in to the figure under the bowsprit
            let e = h.p(0.0, 1.0);
            let tip = v(0.0, e.y + 0.55, e.z - len * 0.055);
            k.beam(v(0.0, e.y * 0.45, e.z + len * 0.012), tip - Vec3::Y * 0.6, Vec3::X, len * 0.03, 0.34, &dark);
            for x in [-1.0f32, 1.0] {
                for (y, t) in [(0.5f32, 0.03f32), (1.05, 0.045)] {
                    let a = h.p(t, 1.0) * v(x, 1.0, 1.0) + Vec3::Y * (y - 0.5);
                    pipe(k, &[a, a.lerp(tip, 0.45) - Vec3::Y * 0.3, tip + Vec3::Y * (y * 0.5 - 0.5)], 0.075, 6, &paint([0.6, 0.45, 0.17]));
                }
            }
            let g = paint([0.62, 0.48, 0.2]);
            spar(k, &[tip - v(0.0, 0.95, -0.25), tip - v(0.0, 0.25, 0.2), tip + v(0.0, 0.35, -0.35), tip + v(0.0, 0.62, -0.42)], |t| 0.26 - 0.14 * t, 8, &g);
            lathe(k, tip + v(0.0, 0.62, -0.45), v(0.0, 1.0, -0.2), &[[0.0, 0.08], [0.1, 0.16], [0.25, 0.16], [0.36, 0.0]], 9, &g);
        }
        "junk" => {
            h.deck_at(k, 0.702, 1.0, 1.75, &deckm, 1.0);
            h.deck_at(k, 0.862, 1.0, 3.1, &deckm, 1.0);
            front(k, 0.702, 0.0, 1.75);
            front(k, 0.862, 1.75, 3.1);
            // a mat roof over the waist, an eye on each bow, water jars
            let z = len * 0.13;
            let w = beam * 0.3;
            let y = h.deck_y(z);
            let f = |a: f32, t: f32| v(-a.cos() * w, y + 0.7 + a.sin() * 1.25, z - len * 0.06 + t * len * 0.11);
            let mat = Mat::new(M_PLASTER, [0.45, 0.36, 0.22]);
            for q in [1.0f32, -1.0] { Skin { f: &|a, t| f(a, t) - v(0.0, if q < 0.0 { 0.004 } else { 0.0 }, 0.0), out: &move |a, _, _| v(-a.cos(), a.sin(), 0.0) * q, m: mat, areas: &[], tone: Some(&|p, c| c * (0.8 + 0.35 * drift(4, p.z * 3.0))), uv: &flat_uv }.draw(k, &steps(0.0, PI, 10), &steps(0.0, 1.0, 4)); }
            for x in [-1.0f32, 1.0] {
                let (t, w) = h.find(-half + len * 0.075, h.deck_y(-half + len * 0.075) * 0.86);
                let (p, n) = (h.p(t, w), h.normal(t, w));
                let al = (Vec3::Z - n * n.z).normalize();
                let up = al.cross(n);
                let g = v(x, 1.0, 1.0);
                let r = (len * 0.012).max(0.22);
                for (q, e, c) in [(1.0f32, 0.03f32, [0.8, 0.78, 0.7]), (0.55, 0.045, [0.07, 0.07, 0.07])] { disc(k, (p + n * e) * g, al * g * r * q * 1.25, up * g * r * q, n * g, 14, 1.0, &paint(c)); }
                for i in 0..3 { lathe(k, v(x * beam * 0.28, h.deck_y(0.0), -len * 0.08 + i as f32 * 0.7), Vec3::Y, &[[0.0, 0.16], [0.25, 0.28], [0.5, 0.26], [0.62, 0.14], [0.68, 0.17], [0.68, 0.0]], 10, &Mat::new(M_PLASTER, [0.36, 0.2, 0.12])); }
            }
        }
        "dhow" => {
            h.deck_at(k, 0.722, 1.0, 1.05, &deckm, 1.0);
            front(k, 0.722, 0.0, 1.05);
            // an awning over the helm, bales amidships
            let (z, w) = (half - len * 0.16, beam * 0.36);
            let y = h.deck_y(z) + 1.05;
            for x in [-1.0f32, 1.0] { for e in [-0.1f32, 0.09] { pipe(k, &[v(x * w, y, z + e * len), v(x * w, y + 2.0, z + e * len)], 0.05, 6, &light); } }
            let a = Mat::new(M_PLASTER, [0.7, 0.65, 0.54]);
            for q in [1.0f32, -1.0] { Skin { f: &|x: f32, t: f32| v(x * w * 1.08, y + 2.05 - 0.14 * (1.0 - x * x) + 0.05 * (t * 9.0).sin() + if q < 0.0 { -0.004 } else { 0.0 }, z + (t - 0.5) * len * 0.22), out: &move |_, _, _| Vec3::Y * q, m: a, areas: &[], tone: None, uv: &flat_uv }.draw(k, &steps(-1.0, 1.0, 6), &steps(0.0, 1.0, 6)); }
            for i in 0..8 { let q = |j: u64| noise(s.seed + 9, i * 3 + j); sack(k, v((q(0) - 0.5) * beam * 0.4, h.deck_y(0.0) + 0.3 + 0.5 * (i / 5) as f32, len * (0.02 + 0.12 * q(1))), 0.55 + 0.2 * q(2), q(0) * 3.0); }
        }
        "roman" => {
            // the cabin at the stern and the swan's neck over it
            let (z, w) = (half - len * 0.15, h.deck_half(half - len * 0.15) * 1.25);
            let y = h.deck_y(z) - 0.1;
            let o = plan(Vec2::new(0.0, z), Vec2::new(w * 0.5, len * 0.075), 0.1, 0.1, 1);
            walls(k, &o, y, y + 1.9, 0.0, &light, None);
            for x in [-1.0f32, 1.0] {
                k.obox(v(x * w * 0.27, y + 2.1, z), [v(x, -0.32, 0.0).normalize(), v(0.32 * x, 1.0, 0.0).normalize(), Vec3::Z], v(w * 0.33, 0.05, len * 0.085), &Mat::new(super::super::kit::M_TILE, [0.55, 0.28, 0.18]));
                for i in 0..2 { plate(k, v(x * (w * 0.5 + 0.02), y + 1.15, z + (i as f32 - 0.5) * len * 0.07), v(0.0, 0.0, -x * 0.25), Vec3::Y * 0.28, &dark); }
            }
            plate(k, v(0.0, y + 0.95, z - len * 0.075 - 0.02), v(-0.38, 0.0, 0.0), Vec3::Y * 0.85, &dark);
            let e = h.p(1.0, 2.0);
            let l: Vec<Vec3> = [(0.0f32, 0.0f32), (0.05, 0.02), (0.1, 0.028), (0.145, 0.012), (0.165, -0.022), (0.15, -0.052), (0.125, -0.058)].windows(2).flat_map(|w| [0.25f32, 0.75].map(|t| (w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t))).collect::<Vec<_>>().iter().map(|q| v(0.0, e.y - 0.3 + q.0 * len * 0.8, e.z + q.1 * len * 0.8)).collect();
            spar(k, &l, |t| len * (0.0125 - 0.008 * t), 9, &paint([0.6, 0.47, 0.2]));
            for i in 0..14 { let q = |j: u64| noise(s.seed + 9, i * 3 + j); amphora(k, v((q(0) - 0.5) * beam * 0.34, h.deck_y(0.0), len * (0.05 + 0.13 * q(1))), q(2)); }
        }
        "cog" => {
            // platforms on posts fore and aft, with crenellated breastworks
            for (z, w, l) in [(half - len * 0.13, 0.78f32, 0.2f32), (-half + len * 0.13, 0.5, 0.15)] {
                let y = h.deck_y(z) + 2.1;
                let hw = beam * w * 0.5;
                bx(k, v(0.0, y, z), v(hw * 2.0, 0.16, len * l), &deckm);
                for x in [-1.0f32, 1.0] {
                    for e in [-1.0f32, 0.0, 1.0] { spar(k, &[v(x * hw * 0.82, y - 2.3, z + e * len * l * 0.4), v(x * hw * 0.94, y, z + e * len * l * 0.46)], |_| 0.1, 6, &light); }
                    let n = (len * l / 0.62) as i32;
                    for i in 0..n { let zz = z - len * l * 0.5 + (i as f32 + 0.5) * len * l / n as f32; bx(k, v(x * hw, y + if i % 2 == 0 { 0.6 } else { 0.42 }, zz), v(0.07, if i % 2 == 0 { 1.1 } else { 0.74 }, len * l / n as f32), &light); }
                    for q in [0.1f32, 0.72] { bx(k, v(x * (hw + 0.05), y + q, z), v(0.07, 0.12, len * l + 0.1), &dark); }
                }
                for e in [-1.0f32, 1.0] {
                    let n = (hw * 2.0 / 0.62) as i32;
                    for i in 0..n { let x = -hw + (i as f32 + 0.5) * hw * 2.0 / n as f32; bx(k, v(x, y + if i % 2 == 0 { 0.6 } else { 0.42 }, z + e * len * l * 0.5), v(hw * 2.0 / n as f32, if i % 2 == 0 { 1.1 } else { 0.74 }, 0.07), &light); }
                    for q in [0.1f32, 0.72] { bx(k, v(0.0, y + q, z + e * (len * l * 0.5 + 0.05)), v(hw * 2.0 + 0.1, 0.12, 0.07), &dark); }
                }
            }
            // ends of the beams that come through the planking
            for i in 0..5 { let z = -len * 0.2 + i as f32 * len * 0.1; let p = h.at(z, h.deck_y(z) * 0.86); for x in [-1.0f32, 1.0] { bx(k, v(x * p.x, p.y, z), v(0.4, 0.3, 0.3), &dark); } }
            let a = h.deck_y(-half * 0.55);
            drum(k, v(-beam * 0.24, a + 0.7, -half * 0.55), v(beam * 0.24, a + 0.7, -half * 0.55), 0.22, 0.22, 10, &light);
        }
        _ => {}
    }
    if !matches!(kind, "sailing" | "junk") {
        let c = v(0.0, h.deck_y(len * 0.06), -len * 0.15);
        bx(k, c + Vec3::Y * 0.18, v(beam * 0.3, 0.36, len * 0.08), &dark);
        for i in 0..5 { bx(k, c + v((i as f32 - 2.0) * beam * 0.058, 0.38, 0.0), v(beam * 0.052, 0.05, len * 0.078), &light); }
    }
}

fn sack(k: &mut Kb, c: Vec3, r: f32, turn: f32) {
    let a = v(turn.cos(), 0.1, turn.sin());
    lathe(k, c - a * r * 0.6, a, &[[0.0, 0.0], [r * 0.08, r * 0.3], [r * 0.4, r * 0.46], [r * 0.9, r * 0.44], [r * 1.2, r * 0.26], [r * 1.27, 0.0]], 9, &Mat::new(M_PLASTER, [0.52, 0.43, 0.29]));
}

fn amphora(k: &mut Kb, c: Vec3, q: f32) {
    let up = v((q - 0.5) * 0.3, 1.0, (q * 7.0).fract() * 0.3 - 0.15);
    lathe(k, c, up, &[[0.0, 0.03], [0.25, 0.14], [0.55, 0.18], [0.72, 0.13], [0.78, 0.06], [0.95, 0.06], [0.97, 0.09], [1.0, 0.0]], 8, &Mat::new(M_PLASTER, [0.55, 0.33, 0.21]));
}

/// Windows across the stern of a big ship under a carved crown, lanterns over them, galleries at the quarters.
fn stern_gallery(k: &mut Kb, h: &Hull, dark: &Mat, plank: &Mat) {
    let z = h.p(1.0, 1.0).z;
    let y = h.top(1.0);
    let w = h.wide(1.0, 1.0);
    let gilt = paint([0.58, 0.44, 0.17]);
    for (r, y0) in [(0, y + 0.75), (1, y + 2.55)] {
        let n = 7 - r;
        for i in 0..n {
            let x = ((i as f32 + 0.5) / n as f32 - 0.5) * w * 1.84;
            let hw = w * 0.92 / n as f32 * 0.72;
            plate(k, v(x, y0 + 0.6, z + 0.05), v(hw + 0.07, 0.0, 0.0), Vec3::Y * 0.66, &gilt);
            plate(k, v(x, y0 + 0.6, z + 0.07), v(hw, 0.0, 0.0), Vec3::Y * 0.58, &lit([1.0, 0.72, 0.4], i % 3 != 0));
            for q in [-0.33f32, 0.33] { plate(k, v(x + q * hw, y0 + 0.6, z + 0.09), v(0.022, 0.0, 0.0), Vec3::Y * 0.58, &gilt); }
            for q in [-0.35f32, 0.0, 0.35] { plate(k, v(x, y0 + 0.6 + q * 0.95, z + 0.09), v(hw, 0.0, 0.0), Vec3::Y * 0.02, &gilt); }
        }
        for q in [-0.18f32, 1.38] { bx(k, v(0.0, y0 + q, z + 0.1), v(w * 1.96, 0.14, 0.26), if q > 0.0 { &gilt } else { dark }); }
    }
    let l: Vec<Vec3> = (0..=10).map(|i| { let q = i as f32 / 5.0 - 1.0; v(q * w * 0.98, y + 4.75 + 0.5 * (1.0 - q * q), z + 0.12) }).collect();
    pipe(k, &l, 0.11, 7, &gilt);
    for x in [-0.62f32, 0.0, 0.62] {
        let c = v(x * w, y + 5.35 + 0.3 * (1.0 - x.abs()), z + 0.25);
        pipe(k, &[c - Vec3::Y * 0.6 - Vec3::Z * 0.2, c], 0.04, 5, dark);
        lathe(k, c, Vec3::Y, &[[0.0, 0.0], [0.0, 0.16], [0.42, 0.24], [0.42, 0.0]], 8, &lit([1.0, 0.7, 0.35], true));
        lathe(k, c + Vec3::Y * 0.42, Vec3::Y, &[[0.0, 0.0], [0.0, 0.28], [0.1, 0.2], [0.26, 0.05], [0.32, 0.0]], 8, &gilt);
    }
    // the quarter galleries
    for x in [-1.0f32, 1.0] {
        for (r, y0) in [(0, y + 0.6), (1, y + 2.4)] {
            let zz = z - 1.35;
            let f = |a: f32, t: f32| { let (q, z) = ((a * PI).sin(), zz + (a - 0.5) * 2.5); v(x * (h.deck_half(z) - 0.06 + q * 0.6), y0 + t * 1.55, z) };
            Skin { f: &f, out: &move |_, _, _| Vec3::X * x, m: *plank, areas: &[], tone: None, uv: &side_uv }.draw(k, &steps(0.0, 1.0, 6), &[0.0, 1.0]);
            for i in 1..5 {
                let (a, b) = (f((i as f32 + 0.12) / 6.0, 0.3), f((i as f32 + 0.88) / 6.0, 0.3));
                let e = (b - a) * 0.5;
                let c = (a + b) * 0.5 + Vec3::Y * 0.42 + Vec3::X * x * 0.03;
                plate(k, c, -e * x, Vec3::Y * 0.42, &lit([1.0, 0.72, 0.4], i == 2));
            }
            for t in [0.0f32, 1.0] { let l: Vec<Vec3> = steps(0.0, 1.0, 6).iter().map(|a| f(*a, t)).collect(); pipe(k, &l, 0.09, 6, &gilt); }
            let lidp: Vec<Vec3> = steps(0.0, 1.0, 6).iter().map(|a| f(*a, if r == 0 { 0.0 } else { 1.0 })).collect();
            lid(k, &lidp, r == 1, dark);
        }
    }
}

// ------------------------------------------------------------------ rigging

/// Shrouds from the ship's side to the mast, with ratlines a sailor climbs.
fn shrouds(k: &mut Kb, h: &Hull, r: &Rig, foot: Vec3, up: f32, n: usize, step: f32) {
    let head = foot + Vec3::Y * up;
    for x in [-1.0f32, 1.0] {
        let at = |i: f32| { let z = foot.z + step * (i + 0.4); let p = h.at(z, h.deck_y(z) + h.wall_at(z / h.len + 0.5) * 0.9); v(x * (p.x + 0.1), p.y, z) };
        for i in 0..n {
            let a = at(i as f32);
            rope(k, a, head, 0.024, 0.0, &r.tar);
            // the deadeye that tightens it
            lathe(k, a + (head - a) * 0.03 - Vec3::X * 0.04, Vec3::X, &[[0.0, 0.0], [0.0, 0.1], [0.08, 0.1], [0.08, 0.0]], 6, &r.tar);
        }
        let m = (up / 0.85) as i32;
        for j in 2..m - 1 {
            let t = j as f32 / m as f32;
            pipe(k, &[at(0.0).lerp(head, t), at((n - 1) as f32).lerp(head, t)], 0.012, 3, &r.tar);
        }
    }
}

/// A bellied sheet: corners from the top left round; it swells along `belly`; `foot` is how round the lower edge hangs.
#[allow(clippy::too_many_arguments)]
fn sheet(k: &mut Kb, c: [Vec3; 4], belly: Vec3, foot: f32, nx: usize, ny: usize, m: &Mat, seams: f32) {
    let f = |a: f32, b: f32| {
        let p = c[0].lerp(c[1], a).lerp(c[3].lerp(c[2], a), b);
        let s = (a * PI).sin().max(0.0);
        // fullest a little below the middle
        p + belly * s.powf(0.8) * (((b * 0.86 + 0.02) * PI).sin().max(0.0)).powf(0.85) + (c[3] - c[0]).normalize_or_zero() * -foot * s * b.powi(4)
    };
    let wide = c[0].distance(c[1]).max(c[3].distance(c[2]));
    let n0 = (c[1] - c[0]).cross(c[3] - c[0]);
    let n0 = if n0.length_squared() < 1e-6 { (c[2] - c[0]).cross(c[3] - c[0]) } else { n0 }.normalize_or(Vec3::Z);
    for s in [1.0f32, -1.0] {
        let g = |a: f32, b: f32| f(a, b) + n0 * s * 0.002;
        // cloths sewn side by side, a little stained at the seams
        let tone = |p: Vec3, q: Vec3| { let u = (p - c[0]).dot((c[1] - c[0]).normalize_or(Vec3::Z)) / seams; q * (0.93 + 0.09 * noise(5, u.floor() as i64 as u64) - 0.05 * drift(9, p.y * 0.7)) };
        Skin { f: &g, out: &move |_, _, _| n0 * s, m: *m, areas: &[], tone: Some(&tone), uv: &|a, b, _| [a * wide, b * wide] }.draw(k, &steps(0.0, 1.0, nx), &steps(0.0, 1.0, ny));
    }
}

/// A square sail on its yard, set or furled. `narrow` is the head's width as a share of the foot's; `lift` the height its
/// lifts hang from (0: none); `reefs` rows of points.
#[allow(clippy::too_many_arguments)]
fn square(k: &mut Kb, r: &Rig, c: Vec3, wide: f32, drop: f32, narrow: f32, lift: f32, reefs: i32) {
    let hw = wide * 0.5;
    let yr = 0.05 + wide * 0.0065;
    let yard = |x: f32| c + Vec3::X * x * hw * 1.06;
    spar(k, &[yard(-1.0), yard(-0.5), yard(0.0), yard(0.5), yard(1.0)], |t| yr * (1.0 - 0.55 * (t * 2.0 - 1.0).powi(2)), 8, &r.spar);
    if lift > c.y { for x in [-1.0f32, 1.0] { rope(k, yard(x), v(0.0, lift, c.z), 0.016, 0.0, &r.rope); } }
    if r.set {
        let y = -yr * 1.2;
        let q = [c + v(-hw * narrow, y, -yr), c + v(hw * narrow, y, -yr), c + v(hw, y - drop, -yr), c + v(-hw, y - drop, -yr)];
        sheet(k, q, v(0.0, 0.0, -wide * 0.15), -drop * 0.1, 12, 9, &r.cloth, 0.9);
        for i in 0..reefs {
            let yy = y - drop * (0.12 + 0.12 * i as f32);
            for j in 1..14 { let a = j as f32 / 14.0; let z = -wide * 0.15 * (a * PI).sin().powf(0.8) * (((0.12 + 0.12 * i as f32) * 0.86 + 0.02) * PI).sin().powf(0.85); pipe(k, &[c + v((a - 0.5) * wide * narrow, yy, z - yr - 0.04), c + v((a - 0.5) * wide * narrow, yy - 0.4, z - yr - 0.06)], 0.012, 3, &r.rope); }
        }
        // sheets and braces
        for x in [-1.0f32, 1.0] { rope(k, c + v(x * hw, y - drop, -yr), c + v(x * hw * 0.72, y - drop * 1.18, 1.2), 0.018, 0.0, &r.rope); }
    } else {
        // rolled up on the yard and tied: lumpy cloth in gaskets
        let n = 14;
        let l: Vec<Vec3> = (0..=n).map(|i| { let a = i as f32 / n as f32 * 2.0 - 1.0; c + v(a * hw * 0.96, yr * 0.6 - 0.05 * drift(3, i as f32 * 0.9), -yr * 1.2) }).collect();
        let fat = (drop * 0.03).clamp(0.12, 0.34);
        spar(k, &l, |t| fat * (0.5 + 0.55 * (t * PI).sin().max(0.0).powf(0.5)) * (0.88 + 0.22 * drift(8, t * 13.0)), 8, &r.cloth);
        for i in 1..9 { let p = c + v((i as f32 / 9.0 * 2.0 - 1.0) * hw * 0.94, 0.0, -yr * 0.6); lathe(k, p, Vec3::X, &[[-0.03, fat * 1.12], [0.03, fat * 1.12]], 8, &r.rope); }
    }
}

fn full_rig(k: &mut Kb, s: &SiteItem, h: &Hull, r: &Rig, mh: f32, dark: &Mat) {
    let [beam, _, len] = s.size;
    let half = len * 0.5;
    let d = h.deck;
    let bow = h.p(0.0, 2.0);
    // the bowsprit with its jib boom
    let b0 = v(0.0, bow.y - 0.4, -half + len * 0.03);
    let b1 = v(0.0, bow.y + len * 0.075, -half - len * 0.125);
    let b2 = b1 + (b1 - b0).normalize() * len * 0.075;
    spar(k, &[b0, b1], |t| len * (0.0085 - 0.003 * t), 10, &r.spar);
    spar(k, &[b0.lerp(b1, 0.8) + Vec3::Y * 0.3, b2 + Vec3::Y * 0.25], |t| len * (0.0042 - 0.002 * t), 8, &r.spar);
    rope(k, b1, v(0.0, d * 0.35, bow.z - 0.2), 0.03, 0.0, &r.tar);
    let mut tops: Vec<Vec3> = vec![];
    for (n, (z, q)) in [(-half + len * 0.2, 0.92f32), (len * 0.02, 1.0), (half - len * 0.18, 0.76)].into_iter().enumerate() {
        let foot = v(0.0, h.deck_y(z), z);
        let hgt = (d + mh * q) - foot.y;
        // three masts, one above the other, each stepped before the one below it
        let r0 = 0.0085 * len * (0.8 + 0.2 * q);
        let cuts = [(0.0f32, 0.46f32, 1.0f32), (0.4, 0.76, 0.68), (0.71, 1.0, 0.42)];
        for (i, (a, b, w)) in cuts.iter().enumerate() {
            let o = Vec3::Z * -(i as f32) * r0 * 1.7;
            spar(k, &[foot + Vec3::Y * hgt * a + o, foot + Vec3::Y * hgt * (a + b) * 0.5 + o, foot + Vec3::Y * hgt * b + o], |t| r0 * w * (1.0 - 0.3 * t), 9, &r.spar);
        }
        for t in [0.12f32, 0.22, 0.32] { lathe(k, foot + Vec3::Y * hgt * t, Vec3::Y, &[[-0.07, r0 * 1.08], [0.07, r0 * 1.08]], 9, dark); }
        // the top: a platform where the first two overlap
        let t = foot + Vec3::Y * hgt * 0.405;
        let o = plan(Vec2::new(0.0, z - r0), Vec2::new(beam * 0.15, beam * 0.12), beam * 0.07, 0.1, 3);
        walls(k, &o, t.y, t.y + 0.14, 0.0, dark, Some(dark));
        lid(k, &o.iter().map(|p| v(p.x, t.y, p.y)).collect::<Vec<_>>(), false, dark);
        bx(k, foot + v(0.0, hgt * 0.725, -r0 * 1.7), v(beam * 0.14, 0.1, 0.12), dark);
        shrouds(k, h, r, foot, hgt * 0.41, if n == 2 { 4 } else { 6 }, len * 0.012);
        for x in [-1.0f32, 1.0] {
            for i in 0..3 { let zz = z + (i as f32 - 0.2) * 0.42; rope(k, v(x * beam * 0.145, t.y + 0.1, zz), foot + v(0.0, hgt * 0.73, 0.0), 0.017, 0.0, &r.tar); }
            for j in 1..7 { let q = j as f32 / 7.5; let hd = foot + Vec3::Y * hgt * 0.73; pipe(k, &[v(x * beam * 0.145, t.y + 0.1, z - 0.08).lerp(hd, q), v(x * beam * 0.145, t.y + 0.1, z + 0.76).lerp(hd, q)], 0.009, 3, &r.tar); }
            // backstays to the side
            for (e, u) in [(0.055f32, 0.74f32), (0.068, 0.97)] { let zz = z + e * len; rope(k, foot + Vec3::Y * hgt * u, h.at(zz, h.deck_y(zz) + 0.6) * v(x, 1.0, 1.0), 0.02, 0.0, &r.tar); }
        }
        let count = if n == 2 { 2 } else { 3 };
        for i in 0..count {
            let i2 = if n == 2 { i + 1 } else { i };
            let (at, drop, w) = [(0.375f32, 0.235f32, 1.95f32), (0.69, 0.285, 1.6), (0.93, 0.215, 1.12)][i2];
            // yards come down a little when the sails are furled
            let y = foot.y + hgt * if r.set { at } else { [0.375, 0.6, 0.8][i2] };
            let c = v(0.0, y, z - r0 * (2.0 + i2 as f32 * 1.4));
            let w = beam * w * (0.55 + 0.45 * q);
            square(k, r, c, w, hgt * drop, [0.96, 0.84, 0.8][i2], y + hgt * 0.08, if i2 == 1 { 2 } else { 0 });
            // braces run aft to the next mast or the side
            for x in [-1.0f32, 1.0] { rope(k, c + Vec3::X * x * w * 0.52, v(x * beam * 0.1, foot.y + hgt * (at - 0.12).max(0.2), z + len * if n == 2 { -0.24 } else { 0.2 }), 0.014, 0.35, &r.rope); }
        }
        tops.push(foot + Vec3::Y * hgt);
        if n == 2 {
            // the spanker on its gaff and boom
            let (a, b) = (foot + v(0.0, hgt * 0.4, 0.3), foot + v(0.0, hgt * 0.52, len * 0.15));
            let (c, e) = (foot + v(0.0, 6.2, 0.3), foot + v(0.0, 6.9, len * 0.19));
            spar(k, &[a, b], |t| r0 * (0.45 - 0.2 * t), 7, &r.spar);
            spar(k, &[c, e], |t| r0 * (0.5 - 0.2 * t), 7, &r.spar);
            if r.set { sheet(k, [a - Vec3::Y * 0.15, b - Vec3::Y * 0.15, e + Vec3::Y * 0.15, c + Vec3::Y * 0.15], v(len * 0.014, 0.0, 0.0), 0.0, 8, 8, &r.cloth, 0.9); }
            else { spar(k, &[a + Vec3::Z * 0.1, a.lerp(c, 0.5) + Vec3::Z * 0.45, c + Vec3::Z * 0.4], |t| 0.16 + 0.12 * (t * PI).sin(), 8, &r.cloth); }
            // the ensign at the peak
            flag(k, b, len * 0.045, s.col(0, [0.6, 0.15, 0.1]), s.col(1, [0.85, 0.85, 0.8]));
        }
    }
    // stays between the masts and the jibs that run on them
    let m = |i: usize, t: f32| { let z = tops[i].z; let y = h.deck_y(z); v(0.0, y + (tops[i].y - y) * t, z) };
    for (a, b) in [(m(0, 0.41), b0.lerp(b1, 0.7)), (m(0, 0.74), b1), (m(0, 0.97), b2), (m(1, 0.41), v(0.0, h.deck_y(-half + len * 0.24) + 1.0, -half + len * 0.215)), (m(1, 0.74), m(0, 0.41)), (m(1, 0.97), m(0, 0.72)), (m(2, 0.41), v(0.0, h.deck_y(0.0) + 2.0, len * 0.035)), (m(2, 0.74), m(1, 0.42)), (m(2, 0.96), m(1, 0.72))] { rope(k, a, b, 0.026, 0.0, &r.tar); }
    if r.set {
        for (top, foot, clew) in [(m(0, 0.7), b1 + Vec3::Y * 0.4, 0.28f32), (m(0, 0.9), b2 + Vec3::Y * 0.4, 0.42)] {
            let hd = foot.lerp(top, 0.86);
            let tack = foot.lerp(top, 0.06);
            let cl = tack.lerp(v(0.0, h.deck_y(-half) + 2.6, -half + len * 0.1), clew + 0.45) + Vec3::X * 0.8;
            sheet(k, [hd, hd + Vec3::Z * 0.05, cl, tack], v(len * 0.02, 0.0, 0.0), 0.0, 7, 9, &r.cloth, 0.8);
            rope(k, cl, h.p(0.1, 2.0), 0.018, 0.0, &r.rope);
        }
    }
    flag(k, tops[1] + Vec3::Y * 0.6, len * 0.03, s.col(1, [0.85, 0.85, 0.8]), s.col(0, [0.6, 0.15, 0.1]));
    pipe(k, &[tops[1], tops[1] + Vec3::Y * 0.7], 0.03, 4, &r.spar);
}

fn flag(k: &mut Kb, o: Vec3, l: f32, a: [f32; 3], b: [f32; 3]) {
    let p = |u: f32, w: f32| o + v((u * 8.0).sin() * 0.07 * l * u, -l * 0.6 * w - l * 0.12 * u * u, l * u);
    for i in 0..8 {
        let (t, u) = (i as f32 / 8.0, (i + 1) as f32 / 8.0);
        for j in 0..3 {
            let (w, z) = (j as f32 / 3.0, (j + 1) as f32 / 3.0);
            let q = [p(t, w), p(u, w), p(u, z), p(t, z)];
            for s in [1.0f32, -1.0] {
                let n = (q[1] - q[0]).cross(q[2] - q[0]).normalize_or(Vec3::X) * s;
                k.quad_uv(q.map(|p| p + n * 0.002), [[0.0, 0.0]; 4], n, &Mat::new(M_PLASTER, if j == 1 { b } else { a }.map(|c| c * 0.85)), [1.0; 4]);
            }
        }
    }
}

/// The long slanting yard of a dhow or a fishing boat, its sail set or rolled along it.
fn lateen(k: &mut Kb, h: &Hull, r: &Rig, mh: f32, big: bool) {
    let len = h.len;
    let z = -len * 0.08;
    let foot = v(0.0, h.deck_y(z) * if big { 1.0 } else { 0.5 }, z);
    let head = foot + v(0.0, mh * 0.74, -len * 0.05);
    spar(k, &[foot, head], |t| (0.05 + 0.006 * len) * (1.0 - 0.45 * t), 9, &r.spar);
    let (a, b) = (v(0.12, h.deck + mh * 0.1, -len * 0.45), v(0.12, h.deck + mh, len * 0.2));
    let c = |t: f32| a.lerp(b, t) + Vec3::Y * mh * 0.05 * (t * PI).sin();
    spar(k, &[c(0.0), c(0.25), c(0.5), c(0.75), c(1.0)], |t| (0.03 + 0.0036 * len) * (0.5 + 0.7 * (t * PI).sin()), 8, &r.spar);
    if r.set {
        let cl = v(h.beam * 0.25, h.deck + mh * 0.13, len * 0.37);
        // the sail: from the yard to the clew
        let f = |u: f32, w: f32| { let p = c(0.02 + 0.96 * u); let e = cl.lerp(c(0.02), 0.0); let q = p.lerp(e, w); q + Vec3::X * (len * 0.075 * (u * PI).sin().max(0.0).powf(0.7) * (w * PI).sin().max(0.0).powf(0.7)) - Vec3::Y * 0.06 };
        for s in [1.0f32, -1.0] {
            let g = |u: f32, w: f32| f(u, w) + Vec3::X * s * 0.002;
            let tone = |p: Vec3, q: Vec3| q * (0.92 + 0.1 * noise(5, ((p.z * 0.8 + p.y * 0.5) / 0.7).floor() as i64 as u64) - 0.05 * drift(6, p.y));
            Skin { f: &g, out: &move |_, _, _| Vec3::X * s, m: r.cloth, areas: &[], tone: Some(&tone), uv: &|_, _, p| [p.z, p.y] }.draw(k, &steps(0.0, 1.0, 14), &steps(0.0, 0.97, 9));
        }
        rope(k, cl, h.p(0.9, 1.9) * v(0.7, 1.0, 1.0), 0.02, 0.0, &r.rope);
    } else {
        let l: Vec<Vec3> = (0..=12).map(|i| c(0.04 + 0.92 * i as f32 / 12.0) - Vec3::Y * (0.1 + 0.004 * len)).collect();
        let fat = 0.08 + 0.005 * len;
        spar(k, &l, |t| fat * (0.45 + 0.6 * (t * PI).sin().max(0.0).powf(0.5)) * (0.86 + 0.25 * drift(8, t * 11.0)), 8, &r.cloth);
        for i in 1..9 { let p = c(0.04 + 0.92 * i as f32 / 9.0) - Vec3::Y * (0.07 + 0.003 * len); lathe(k, p, (b - a).normalize(), &[[-0.03, fat * 1.15], [0.03, fat * 1.15]], 8, &r.rope); }
    }
    for x in [-1.0f32, 1.0] { for q in [0.03f32, 0.1] { let zz = z + q * len; rope(k, head - Vec3::Y * 0.2, h.at(zz, h.deck_y(zz) + h.wall_at(0.5) * 0.9) * v(x, 1.0, 1.0), 0.018, 0.0, &r.rope); } }
    rope(k, c(0.02), h.p(0.02, 1.9) * v(0.0, 1.0, 1.0), 0.02, 0.0, &r.rope);
}

/// A battened lug sail: panels between bamboo battens, a yard at the head, a boom at the foot; lowered it folds up.
fn lug(k: &mut Kb, h: &Hull, r: &Rig, z: f32, mh: f32, l: f32, seed: u64) {
    let foot = v(0.0, h.deck_y(z), z);
    spar(k, &[foot, foot + Vec3::Y * mh * 0.5, foot + v(0.0, mh, -mh * 0.02)], |t| 0.0085 * h.len * (1.0 - 0.5 * t), 10, &r.spar);
    let n = 8;
    let y0 = foot.y + (mh * 0.1).max(1.4);
    let row = |i: usize| -> (Vec3, Vec3) {
        let t = i as f32 / n as f32;
        // the battens fan out: level below, steep at the head
        let y = if r.set { y0 + mh * 0.76 * t } else { y0 + 0.14 * i as f32 };
        let w = l * (1.0 - 0.22 * t);
        let up = if r.set { w * (0.04 + 0.42 * t * t) } else { 0.02 * i as f32 };
        (v(0.2, y, z - w * 0.28), v(0.2, y + up, z + w * 0.72 - if r.set { w * 0.12 * t * t } else { 0.0 }))
    };
    for i in 0..=n {
        let (a, b) = row(i);
        let rr = if i == 0 || i == n { 0.075 } else { 0.035 };
        let m = a.lerp(b, 0.5) + Vec3::X * if r.set { l * 0.05 } else { 0.0 };
        spar(k, &[a, a.lerp(m, 0.6), m, m.lerp(b, 0.4), b], |_| rr, 6, &r.spar);
        if r.set { rope(k, b, v(0.15, foot.y + 1.2, z + l * 0.95), 0.01, 0.0, &r.rope); }
        if i == n { break; }
        let (c, e) = row(i + 1);
        if r.set {
            let f = |u: f32, w: f32| { let p = a.lerp(b, u).lerp(c.lerp(e, u), w); p + Vec3::X * (l * 0.05 * (1.0 - (2.0 * u - 1.0).powi(2)) + 0.13 * (w * PI).sin() * (u * PI).sin().max(0.0).powf(0.4)) };
            // some panels are patched with newer cloth
            let age = 0.82 + 0.3 * noise(seed + 3, i as u64);
            for s in [1.0f32, -1.0] {
                let g = |u: f32, w: f32| f(u, w) + Vec3::X * s * 0.002;
                let tone = |p: Vec3, q: Vec3| q * (age + 0.08 * noise(5, (p.z / 0.8).floor() as i64 as u64) - 0.08 * drift(6, p.z + p.y));
                Skin { f: &g, out: &move |_, _, _| Vec3::X * s, m: r.cloth, areas: &[], tone: Some(&tone), uv: &|_, _, p| [p.z, p.y] }.draw(k, &steps(0.0, 1.0, 8), &steps(0.0, 1.0, 4));
            }
        } else {
            // folds of cloth hang out between the battens
            let q = |t: f32| a.lerp(b, t) + v(if i % 2 == 0 { 0.1 } else { -0.1 }, 0.07 - 0.05 * drift(seed + i as u64, t * 7.0), 0.0);
            spar(k, &(0..=8).map(|j| q(j as f32 / 8.0)).collect::<Vec<_>>(), |t| 0.13 * (0.8 + 0.3 * drift(i as u64, t * 9.0)), 6, &r.cloth);
        }
    }
    rope(k, foot + Vec3::Y * mh * 0.98, row(n).0.lerp(row(n).1, 0.4), 0.02, 0.0, &r.rope);
    for x in [-1.0f32, 1.0] { rope(k, foot + Vec3::Y * mh * 0.95, h.at(z + l * 0.2, h.deck_y(z) + 0.4) * v(x, 1.0, 1.0), 0.018, 0.0, &r.rope); }
}
