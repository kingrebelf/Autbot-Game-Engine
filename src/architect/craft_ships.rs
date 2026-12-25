//! Ships of iron and steel: steamers, liners, tankers, container ships, ferries, tugs.

use super::super::kit::{Kb, Mat, M_PLASTER, M_WOOD};
use super::super::lettering::{self, Face, Text};
use super::super::sitekit::{bar, bx, paint, steel, v, SiteItem, DARK, GREY, RED};
use super::hull::{Coat, Hull};
use super::skin::*;
use glam::{Mat3, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

const LAMP: [f32; 3] = [0.95, 0.84, 0.6];

/// What the parts of one ship share.
struct Yard {
    half: f32,
    deck: f32,
    seed: u64,
    white: Mat,
    rail: Mat,
    c0: [f32; 3],
    c1: [f32; 3],
    /// has radar and white domes, not just a crow's nest
    modern: bool,
}

/// Ship's paint fades and chalks: no colour stays pure.
fn sea(c: [f32; 3]) -> [f32; 3] {
    let l = c[0] * 0.3 + c[1] * 0.55 + c[2] * 0.15;
    c.map(|x| (l + (x - l) * 0.78) * 0.9 + 0.02)
}

pub fn ship(k: &mut Kb, kind: &str, s: &SiteItem, d: f32) {
    let [beam, _, len] = s.size;
    let half = len * 0.5;
    let (c0, c1) = (sea(s.col(0, [0.08, 0.16, 0.3])), sea(s.col(1, [0.75, 0.2, 0.12])));
    let old = matches!(kind, "liner" | "steamer");
    let small = matches!(kind, "tugboat" | "trawler");
    let hullc = match kind { "cruise" => [0.86, 0.865, 0.86], "liner" | "steamer" => [0.07, 0.07, 0.075], "tugboat" | "trawler" => c0, "bulk" if s.seed % 3 == 0 => [0.42, 0.14, 0.1], "tanker" if s.seed % 3 != 1 => [0.09, 0.1, 0.115], _ => if s.col(0, [0.1; 3]).iter().sum::<f32>() > 2.2 { [0.1, 0.12, 0.2] } else { c0 } };
    let draught = (len * match kind { "container" => 0.039, "cruise" => 0.025, "ro_ro" | "ferry" => 0.034, "liner" => 0.04, "trawler" => 0.11, "tugboat" => 0.15, _ => 0.055 }).min(d * 3.0 + 4.0);
    let bulwark = if small { 1.0 } else { (len * 0.008).clamp(0.9, 1.4) };
    // merchant ships have a raised forecastle; the rest of the deck has an open rail on a low edge
    let fore = match kind { "tanker" | "bulk" => 0.075, "freighter" | "steamer" => 0.12, _ => 0.0 };
    let head = if fore > 0.0 { 2.4 } else { 0.0 };
    let edge = 0.12;
    let wall = match kind {
        "tugboat" | "trawler" => vec![(0.0, bulwark * 1.5), (0.18, bulwark * 1.2), (0.4, bulwark), (1.0, bulwark)],
        "container" => vec![(0.0, 5.2), (0.05, 5.0), (0.1, 3.6), (0.115, 0.3), (1.0, 0.3)],
        "cruise" | "ferry" | "ro_ro" => vec![(0.0, 1.4), (0.14, 1.3), (0.17, edge), (1.0, edge)],
        "liner" => vec![(0.0, 1.5), (0.1, 1.2), (0.13, edge), (1.0, edge)],
        _ => vec![(0.0, head + bulwark), (fore * 0.7, head + bulwark), (fore * 0.75, head + edge), (fore, head + edge), (fore + 0.002, edge), (0.9, edge), (1.0, edge)],
    };
    let h = Hull {
        len, beam, deck: d, draught,
        entry: match kind { "tanker" | "bulk" => [0.14, 0.1], "liner" => [0.36, 0.3], "cruise" => [0.32, 0.2], "tugboat" | "trawler" => [0.42, 0.34], "container" => [0.33, 0.17], "ferry" | "ro_ro" => [0.3, 0.16], _ => [0.26, 0.2] },
        run: match kind { "tanker" | "bulk" => [0.24, 0.1], "liner" | "steamer" => [0.3, 0.16], "tugboat" | "trawler" => [0.4, 0.26], _ => [0.3, 0.06] },
        sheer: if old || small || kind == "freighter" { [len * 0.022 + d * 0.3, len * 0.012] } else { [len * 0.004, 0.0] },
        rake: match kind { "liner" => [len * 0.018, len * 0.035], "steamer" => [len * 0.004, len * 0.04], "tanker" | "bulk" => [len * 0.022, len * 0.02], "cruise" => [len * 0.055, len * 0.012], _ => [len * 0.04, len * 0.02] },
        transom: match kind { "liner" | "steamer" | "tugboat" => 0.0, "trawler" => 0.7, "container" | "ro_ro" | "ferry" | "cruise" => 0.93, _ => 0.72 },
        bilge: if small { [beam * 0.4, draught * 0.95] } else { [beam * 0.12, draught * 0.4] },
        tumble: if old { 0.03 } else { 0.0 },
        wall,
    };
    let line = d * match kind { "cruise" | "ferry" | "ro_ro" => 0.09, "liner" => 0.12, "tugboat" | "trawler" => 0.14, "container" => 0.2, _ => 0.08 + 0.3 * noise(s.seed, 5) };
    let anti = if s.seed % 4 == 1 { [0.12, 0.2, 0.17] } else { [0.36, 0.1, 0.075] };
    let deckc = match kind { "tanker" => [0.36, 0.13, 0.1], "bulk" => [0.32, 0.17, 0.13], "container" => [0.3, 0.14, 0.11], "cruise" | "ferry" => [0.24, 0.33, 0.35], "ro_ro" => [0.2, 0.32, 0.26], "tugboat" | "trawler" => [0.2, 0.3, 0.26], _ => [0.32, 0.28, 0.25] };
    let deckm = if matches!(kind, "liner") { Mat::new(M_WOOD, [0.6, 0.48, 0.34]) } else { steel(deckc).layer(2) };
    let worn = match kind { "cruise" => 0.25, "liner" | "ferry" => 0.55, "container" | "ro_ro" => 0.75, _ => 1.0 };
    let side = if kind == "cruise" { gloss(hullc) } else { plates(hullc) };
    let mut areas: Vec<Area> = vec![];
    match kind {
        "liner" => {
            // a gilt line under the white upper works
            let w = paint([0.86, 0.86, 0.83]);
            let (dk, hd, sh) = (d * 0.995, half, h.sheer[0]);
            areas.push(area(steel(hullc).layer(2), move |p: Vec3| p.y - dk + 0.5 - (((0.4 - (p.z + hd) / (2.0 * hd)) / 0.4).max(0.0)).powf(2.2) * sh));
            areas.push(area(w, |_| -1.0));
        }
        "cruise" => {
            // a sweep of colour from the bow
            let g = gloss(c0);
            areas.push(area(side, move |p: Vec3| p.y - d * 0.3 - (0.42 - (p.z + half) / len).max(0.0).powi(2) * d * 5.0));
            areas.push(area(g, move |p: Vec3| p.y - d * 0.3 - (0.42 - (p.z + half) / len).max(0.0).powi(2) * d * 7.6));
        }
        "tugboat" | "trawler" => {
            let w = paint([0.84, 0.84, 0.81]);
            let hh = &h;
            // the bulwark in another colour than the hull
            areas.push(area(side, move |p: Vec3| p.y - hh.deck_y(p.z)));
            areas.push(area(w, |_| -1.0));
        }
        "steamer" => {
            let hh = &h;
            areas.push(area(side, move |p: Vec3| p.y - hh.deck_y(p.z) + d * 0.06));
            areas.push(area(paint([0.42, 0.3, 0.2]), |_| -1.0));
        }
        _ => {}
    }
    let inner = paint(if small || kind == "cruise" { [0.8, 0.8, 0.78] } else { sea([0.5, 0.52, 0.52]) });
    let plate_uv = if small { 0.8 } else { 0.24 };
    let coat = Coat { side, under: plates(anti), deck: deckm, line, areas, inner, plate: plate_uv, planks: false };
    h.draw(k, &coat, s.seed + 3, if small { 34 } else { 56 }, if small { 7 } else { 8 }, worn);
    drop(coat);
    // the bulb under the bow, at times just breaking the surface
    if !old && !small {
        let r = draught * 0.42;
        let l = len * 0.055;
        let z = -half + h.rake[0] - len * 0.012;
        let b = Body::new(z, &[[0.0, 0.0, -draught * 0.42, -draught * 0.42, 1.0], [r * 0.4, r * 0.55, -draught * 0.1, -draught * 0.8, 1.0], [r * 1.3, r * 0.8, line * 0.25, -draught * 0.96, 1.0], [l + r, r * 0.8, line * 0.1, -draught * 0.98, 1.0], [l + r * 2.5, r * 0.3, -draught * 0.3, -draught * 0.9, 1.0]]);
        b.draw(k, &[0.0, r * 0.1, r * 0.4, r * 0.8, r * 1.3, l + r, l + r * 2.5], 14, plates(anti), &[], None);
    }
    let y = Yard { half, deck: d, seed: s.seed, white: paint([0.84, 0.845, 0.83]), rail: paint([0.82, 0.82, 0.8]), c0, c1, modern: s.tech > 6.9 };
    // rust from scuppers and the deck's edge, and the bare patches the fenders rub
    let n = (len * 0.16 * worn * worn) as u64;
    for i in 0..n {
        let q = |j: u64| noise(s.seed + 31, i * 5 + j);
        let z = -half + len * (0.04 + 0.92 * q(0));
        let top = h.deck_y(z);
        let from = if q(1) < 0.65 { top - 0.15 } else { line + (top - line) * (0.35 + 0.5 * q(2)) };
        h.streak(k, if q(3) < 0.5 { 1.0 } else { -1.0 }, z, from, 0.12 + 0.35 * q(4) * worn, (from - line).max(0.4) * (0.35 + 0.5 * q(1)), &side, s.seed + 3, line, worn, 0.35 + 0.4 * q(2));
    }
    if !small {
        h.anchors(k, -half + len * if old { 0.05 } else { 0.062 }, d * if kind == "container" { 0.72 } else { 0.66 } + if old { h.sheer[0] * 0.5 } else { 0.0 }, (len * 0.0085).clamp(0.8, 2.0), &side, s.seed + 3, line, worn);
        h.marks(k, &paint([0.82, 0.82, 0.8]), (len * 0.0028).clamp(0.28, 0.6));
    }
    // names at the bow, the name and the port of registry over the rudder
    let name = &s.text;
    let face = lettering::face_for(s.year, &s.region, "shipping_line", s.seed);
    let ink = paint(if kind == "cruise" || side.col.dot(v(0.3, 0.55, 0.15)) > 0.4 { c0 } else { [0.84, 0.84, 0.82] });
    let nh = (d * 0.13).clamp(0.24, 1.6);
    for x in [-1.0f32, 1.0] {
        let z = -half + len * if small { 0.16 } else if kind == "container" { 0.066 } else { 0.105 };
        let yy = h.deck_y(z) - nh * if kind == "container" { -1.0 } else if kind == "tugboat" { 3.6 } else { 1.8 };
        h.words(k, x, z, yy, name, face, nh, len * if kind == "container" { 0.06 } else { 0.1 }, &ink);
    }
    if h.transom > 0.05 {
        for (yy, q, t) in [(0.72, 1.0, name.as_str()), (0.52, 0.62, port_of(&s.region))] {
            // the stern leans, so the words lean with it
            let (a, b) = (h.p(1.0, yy), h.p(1.0, yy + 0.15));
            let up = v(0.0, b.y - a.y, b.z - a.z).normalize();
            lettering::write(k, v(0.0, a.y, a.z) + Vec3::X.cross(up) * 0.06, Vec3::X, up, &Text::new(t, face, nh * q).fit(beam * 0.6), &ink);
        }
    }
    // the rudder and what shows of the propeller when she rides high
    bx(k, v(0.0, -draught * 0.45, h.p(1.0, -0.5).z - len * 0.004), v(0.35, draught * 0.9, len * 0.018), &plates(anti));
    match kind {
        "container" => container_ship(k, s, &h, &y),
        "tanker" | "bulk" => bulk(k, kind, s, &h, &y),
        "ro_ro" | "ferry" => ferry(k, kind, s, &h, &y, hullc),
        "cruise" => cruise(k, s, &h, &y),
        "liner" => liner(k, s, &h, &y),
        "trawler" | "tugboat" => workboat(k, kind, s, &h, &y),
        _ => freighter(k, kind, s, &h, &y),
    }
}

fn port_of(region: &str) -> &'static str {
    match region {
        "east_asia" => "HONG KONG",
        "southeast_asia" => "SINGAPORE",
        "south_asia" => "MUMBAI",
        "middle_east" | "north_africa" => "ALEXANDRIA",
        "western_europe" | "britain" => "SOUTHAMPTON",
        "north_america" => "HALIFAX",
        _ => "MONROVIA",
    }
}

// ------------------------------------------------------------------ parts

/// A rounded window pane in a wall: middle, along, outward.
fn port(k: &mut Kb, c: Vec3, along: Vec3, n: Vec3, w: f32, h: f32, on: bool) {
    disc(k, c + n * 0.02, along * w * 0.5, Vec3::Y * h * 0.5, n, 8, 0.45, &lit(LAMP, on));
}

/// A deckhouse: storeys with windows on every side, walkways with rails at the sides and the back. Returns its top.
#[allow(clippy::too_many_arguments)]
fn house(k: &mut Kb, y: &Yard, z: f32, w: f32, l: f32, y0: f32, decks: i32, dh: f32, square: bool) -> f32 {
    for i in 0..decks {
        let q = 1.0 - i as f32 * 0.012;
        let (yy, hw, hl) = (y0 + i as f32 * dh, w * q * 0.5, l * q * 0.5);
        let o = plan(Vec2::new(0.0, z), Vec2::new(hw, hl), if square { 0.25 } else { w * 0.12 }, 0.2, if square { 1 } else { 4 });
        walls(k, &o, yy, yy + dh, 0.0, &y.white, None);
        // the deck over it stands out as a walkway; its underside is dark
        let e = plan(Vec2::new(0.0, z + 0.4), Vec2::new(hw + 0.9, hl + 0.8), if square { 0.3 } else { w * 0.12 }, 0.3, if square { 1 } else { 4 });
        let edge = paint([0.72, 0.725, 0.71]);
        walls(k, &e, yy + dh - 0.12, yy + dh + 0.04, 0.0, &edge, Some(&steel([0.3, 0.36, 0.33]).layer(2)));
        lid(k, &e.iter().map(|p| v(p.x, yy + dh - 0.12, p.y)).collect::<Vec<_>>(), false, &paint([0.6, 0.6, 0.58]));
        let on = |j: i32| noise(y.seed + 77, (i * 91 + j) as u64) < 0.35;
        let n = ((hw * 2.0 - if square { 0.8 } else { w * 0.24 }) / 2.4).max(1.0) as i32;
        for j in 0..n {
            let x = ((j as f32 + 0.5) / n as f32 - 0.5) * (hw * 2.0 - if square { 0.8 } else { w * 0.24 });
            port(k, v(x, yy + dh * 0.58, z - hl), Vec3::X, -Vec3::Z, 0.75, 0.85, on(j));
            if j % 2 == 0 { port(k, v(x, yy + dh * 0.58, z + hl), Vec3::X, Vec3::Z, 0.65, 0.65, on(j + 30)); }
        }
        let n = (hl * 2.0 / 2.7) as i32;
        for j in 0..n {
            let zz = z - hl + (j as f32 + 0.6) / n as f32 * hl * 2.0;
            for sg in [-1.0f32, 1.0] {
                if j == n / 2 && i % 2 == 0 {
                    // a weathertight door
                    plate(k, v(sg * (hw + 0.02), yy + 1.05, zz), v(0.0, 0.0, -sg * 0.4), Vec3::Y * 0.92, &paint([0.6, 0.61, 0.6]));
                } else {
                    port(k, v(sg * hw, yy + dh * 0.58, zz), Vec3::Z, Vec3::X * sg, 0.7, 0.8, on(j + 60));
                }
            }
        }
        let r = [v(hw + 0.82, yy + dh + 0.04, z - hl + 0.6), v(hw + 0.82, yy + dh + 0.04, z + hl + 1.1), v(-hw - 0.82, yy + dh + 0.04, z + hl + 1.1), v(-hw - 0.82, yy + dh + 0.04, z - hl + 0.6)];
        guard(k, &r, 2.6, &y.rail);
        // stairs zigzag down the back
        let sx = if i % 2 == 0 { hw * 0.25 } else { hw * 0.25 + dh * 0.95 };
        let ex = if i % 2 == 0 { hw * 0.25 + dh * 0.95 } else { hw * 0.25 };
        for zz in [0.35f32, 0.95] { k.beam(v(sx, yy, z + hl + zz), v(ex, yy + dh, z + hl + zz), Vec3::Z, 0.2, 0.04, &y.rail); }
        for j in 1..8 { let t = j as f32 / 8.0; bx(k, v(sx + (ex - sx) * t, yy + dh * t, z + hl + 0.65), v(0.24, 0.03, 0.56), &paint([0.5, 0.5, 0.5])); }
    }
    y0 + decks as f32 * dh
}

/// The wheelhouse with its wings, windows leaning forward, aerials on its roof. `w` is the span of the wings.
fn bridge(k: &mut Kb, y: &Yard, z: f32, w: f32, y0: f32, room: f32, l: f32) {
    let hw = room * 0.5;
    let hl = l * 0.5;
    // the wings: an open gallery behind a breastwork
    let hh = 1.15;
    if w > room + 1.5 {
        for x in [-1.0f32, 1.0] {
            let c = v(x * (hw + (w * 0.5 - hw) * 0.5), 0.0, z - hl * 0.2);
            let q = w * 0.5 - hw;
            bx(k, c + Vec3::Y * (y0 + 0.05), v(q, 0.16, l * 0.62), &y.white);
            let g = l * 0.31;
            bx(k, c + v(0.0, y0 + hh * 0.5 + 0.1, -g), v(q, hh, 0.07), &y.white);
            bx(k, v(x * w * 0.5, y0 + hh * 0.5 + 0.1, c.z), v(0.07, hh, g * 2.0), &y.white);
            guard(k, &[v(x * hw, y0 + 0.13, c.z + g), v(x * w * 0.5, y0 + 0.13, c.z + g)], 1.8, &y.rail);
            // props under them
            bar(k, v(x * (w * 0.5 - 0.4), y0, c.z), v(x * hw, y0 - (q * 0.7).min(4.0), c.z), 0.2, &y.white);
            let col = if x < 0.0 { RED } else { [0.05, 0.45, 0.2] };
            bx(k, v(x * (w * 0.5 - 0.35), y0 + hh + 0.35, c.z - g + 0.1), v(0.5, 0.45, 0.12), &paint(col));
            bx(k, v(x * (w * 0.5 - 0.35), y0 + hh + 0.3, c.z - g - 0.05), v(0.2, 0.22, 0.16), &lamp(if x < 0.0 { [1.0, 0.08, 0.04] } else { [0.05, 0.9, 0.35] }));
        }
    }
    let base = plan(Vec2::new(0.0, z), Vec2::new(hw, hl), hw * 0.22, 0.2, 3);
    walls(k, &base, y0, y0 + 1.1, 0.0, &y.white, None);
    // a band of panes, their heads leaning out over their feet
    let head = |p: Vec2, o: f32| { let c = Vec2::new(0.0, z); let q = p - c; c + q * Vec2::new(1.0 + o / hw, 1.0 + o / hl) };
    let n = base.len();
    let (ya, yb) = (y0 + 1.1, y0 + 2.25);
    for i in 0..n {
        let (a, b) = (base[i], base[(i + 1) % n]);
        let l = a.distance(b);
        let m = (l / 1.15).round().max(1.0) as usize;
        let (a1, b1) = (head(a, 0.28), head(b, 0.28));
        let out = Vec2::new((b - a).y, -(b - a).x).normalize();
        let out = if out.dot(a - Vec2::new(0.0, z)) < 0.0 { -out } else { out };
        let nn = v(out.x, -0.2, out.y).normalize();
        let f = |t: f32, u: f32| { let p = a.lerp(b, t).lerp(a1.lerp(b1, t), u); v(p.x, ya + (yb - ya) * u, p.y) };
        k.quad_uv([f(0.0, 0.0), f(1.0, 0.0), f(1.0, 1.0), f(0.0, 1.0)], [[0.0, 10.0], [l, 10.0], [l, 11.0], [0.0, 11.0]], nn, &y.white, [1.0; 4]);
        for j in 0..m {
            let g = 0.07 / l;
            let (t0, t1) = (j as f32 / m as f32 + g, (j + 1) as f32 / m as f32 - g);
            k.quad_uv([f(t0, 0.05), f(t1, 0.05), f(t1, 0.95), f(t0, 0.95)].map(|p| p + nn * 0.02), [[0.0, 10.0], [1.0, 10.0], [1.0, 11.0], [0.0, 11.0]], nn, &pane(), [1.0; 4]);
        }
    }
    let r: Vec<Vec2> = base.iter().map(|p| head(*p, 0.5)).collect();
    walls(k, &r, yb, yb + 0.35, 0.0, &y.white, Some(&steel([0.3, 0.36, 0.33]).layer(2)));
    lid(k, &r.iter().map(|p| v(p.x, yb, p.y)).collect::<Vec<_>>(), false, &paint([0.55, 0.55, 0.54]));
    let ty = yb + 0.35;
    guard(k, &[v(-hw, ty, z - hl), v(hw, ty, z - hl), v(hw, ty, z + hl), v(-hw, ty, z + hl), v(-hw, ty, z - hl)], 2.2, &y.rail);
    radar_mast(k, y, v(0.0, ty, z + hl * 0.35), (room * 0.6).clamp(3.0, 8.0));
}

/// A mast with crosstrees, lights and, on modern ships, scanners and domes.
fn radar_mast(k: &mut Kb, y: &Yard, o: Vec3, h: f32) {
    let m = &y.white;
    let w = h * 0.055;
    spar(k, &[o, o + Vec3::Y * h * 0.6, o + Vec3::Y * h], |t| w * (1.25 - 0.75 * t), 8, m);
    for x in [-1.0f32, 1.0] { bar(k, o + v(x * h * 0.16, 0.0, h * 0.14), o + v(x * w * 0.5, h * 0.62, 0.0), w * 0.8, m); }
    let yard = |k: &mut Kb, t: f32, q: f32| {
        bx(k, o + v(0.0, h * t, 0.0), v(h * q, 0.07, 0.09), m);
        for x in [-1.0f32, 1.0] { rope(k, o + v(x * h * q * 0.48, h * t, 0.0), o + v(x * h * 0.22, 0.4, 0.4), 0.012, 0.0, &paint(DARK)); }
    };
    yard(k, 0.86, 0.55);
    yard(k, 0.66, 0.36);
    for t in [0.5f32, 0.78, 1.0] { lathe(k, o + v(0.0, h * t, -w * 1.6), Vec3::Y, &[[0.0, 0.0], [0.0, 0.1], [0.26, 0.1], [0.26, 0.0]], 8, &lamp([1.0, 0.98, 0.9])); }
    if !y.modern { return; }
    for (t, l) in [(0.42f32, 0.42f32), (0.62, 0.3)] {
        let c = o + v(0.0, h * t, -h * 0.1);
        bx(k, c + v(0.0, -0.1, h * 0.04), v(0.7, 0.08, h * 0.14), m);
        lathe(k, c, Vec3::Y, &[[-0.05, 0.22], [0.3, 0.2], [0.34, 0.0]], 10, m);
        let r = Vec3::new(0.94, 0.0, 0.34);
        k.obox(c + Vec3::Y * 0.46, [r, Vec3::Y, r.cross(Vec3::Y)], v(h * l * 0.5, 0.1, 0.09), &paint([0.88, 0.88, 0.86]));
    }
    for (x, z, r) in [(-0.34f32, 0.1f32, 0.085f32), (0.36, 0.05, 0.06)] {
        let c = o + v(x * h, 0.0, z * h);
        let r = r * h;
        pipe(k, &[c, c + Vec3::Y * h * 0.2], r * 0.3, 6, m);
        let p: Vec<[f32; 2]> = (0..=7).map(|i| { let a = PI * i as f32 / 7.0; [-a.cos() * r, a.sin() * r] }).collect();
        lathe(k, c + Vec3::Y * (h * 0.2 + r * 0.8), Vec3::Y, &p, 12, &gloss([0.9, 0.9, 0.89]));
    }
    for (x, z) in [(-0.42f32, -0.1f32), (0.44, -0.12), (0.3, 0.2)] { pipe(k, &[o + v(x * h, 0.0, z * h), o + v(x * h, h * 0.62, z * h)], 0.02, 3, m); }
}

/// A funnel: rounded casing in the owner's colours, louvres, the exhausts standing out of a sooty top.
fn casing(k: &mut Kb, y: &Yard, c: Vec3, w: f32, l: f32, h: f32) {
    let o = plan(Vec2::new(c.x, c.z), Vec2::new(w * 0.5, l * 0.5), w * 0.3, w * 0.42, 4);
    let (g0, g1) = (gloss(y.c0), gloss(y.c1));
    let mut a = c.y;
    for (t, m) in [(0.5f32, &g0), (0.56, &y.white), (0.76, &g1), (0.82, &y.white), (0.93, &g0), (1.0, &paint([0.09, 0.09, 0.095]))] {
        let b = c.y + h * t;
        walls(k, &o, a, b, 0.0, m, if t == 1.0 { Some(m) } else { None });
        a = b;
    }
    for x in [-1.0f32, 1.0] {
        // on the flat between the rounded ends
        let q = l * 0.5 - w * 0.43;
        if q > 0.3 { plate(k, v(c.x + x * (w * 0.5 + 0.02), c.y + h * 0.28, c.z - w * 0.05), v(0.0, 0.0, -x * q), Vec3::Y * h * 0.13, &paint([0.25, 0.26, 0.27]).layer(1)); }
    }
    let n = if l > 7.0 { 4 } else { 3 };
    for i in 0..n {
        let z = c.z + (i as f32 - (n - 1) as f32 * 0.5) * l * 0.2;
        let r = (w * 0.06) * if i == 1 { 1.6 } else { 1.0 };
        let p = v(c.x + if i % 2 == 0 { w * 0.1 } else { -w * 0.08 }, c.y + h, z);
        let sm = steel([0.16, 0.155, 0.15]);
        pipe(k, &[p, p + v(0.0, h * 0.1, 0.0), p + v(0.0, h * 0.17, r * 1.2)], r, 9, &sm);
    }
}

/// A lifeboat closed all over, orange, hanging from its davits at the side.
fn lifeboat(k: &mut Kb, c: Vec3, l: f32, x: f32, white: &Mat) {
    let r = l * 0.16;
    let b = Body::new(0.0, &[[0.0, 0.0, r * 0.35, r * 0.35, 1.0], [l * 0.06, r * 0.5, r * 0.85, -r * 0.35, 0.95], [l * 0.25, r * 0.95, r * 1.1, -r * 0.85, 0.9], [l * 0.7, r, r * 1.15, -r * 0.9, 0.88], [l * 0.93, r * 0.6, r * 1.0, -r * 0.55, 0.9], [l, r * 0.3, r * 0.7, -r * 0.1, 1.0]]);
    let from = k.m.vertices.len();
    let hull = gloss([0.8, 0.79, 0.75]);
    b.draw(k, &[0.0, l * 0.02, l * 0.08, l * 0.25, l * 0.5, l * 0.75, l * 0.93, l], 12, gloss([0.8, 0.27, 0.05]), &[area(hull, move |q: Vec3| q.y - r * 0.05)], None);
    b.cap(k, 12, &gloss([0.8, 0.27, 0.05]));
    super::super::sitekit::shift(k, from, Mat3::IDENTITY, c - Vec3::Z * l * 0.5);
    for z in [-0.33f32, 0.33] {
        let q = c + Vec3::Z * z * l;
        let inb = v(-x, 0.0, 0.0);
        bar(k, q + inb * r * 1.5 - Vec3::Y * r * 1.5, q + inb * r * 1.4 + Vec3::Y * r * 1.7, 0.2, white);
        bar(k, q + inb * r * 1.4 + Vec3::Y * r * 1.7, q + Vec3::Y * r * 1.95, 0.18, white);
        rope(k, q + Vec3::Y * r * 1.9, q + Vec3::Y * r * 1.05, 0.03, 0.0, &paint(DARK));
    }
}

/// An open wooden boat under its canvas cover, on radial davits.
fn open_boat(k: &mut Kb, c: Vec3, l: f32, x: f32, white: &Mat) {
    let r = l * 0.14;
    let b = Body::new(0.0, &[[0.0, 0.02, r * 0.75, r * 0.1, 1.0], [l * 0.12, r * 0.55, r * 0.7, -r * 0.55, 1.0], [l * 0.4, r, r * 0.65, -r * 0.75, 0.95], [l * 0.65, r, r * 0.65, -r * 0.75, 0.95], [l * 0.88, r * 0.55, r * 0.7, -r * 0.55, 1.0], [l, 0.02, r * 0.75, r * 0.1, 1.0]]);
    let from = k.m.vertices.len();
    b.draw(k, &steps(0.0, l, 8), 12, paint([0.82, 0.81, 0.77]), &[area(paint([0.45, 0.28, 0.16]), move |q: Vec3| (q.y - r * 0.62).min(q.y - r * 0.42) + r * 0.0 - 0.0 + if q.y > r * 0.42 { -1.0 } else { 1.0 }), ], None);
    super::super::sitekit::shift(k, from, Mat3::IDENTITY, c - Vec3::Z * l * 0.5);
    for z in [-0.4f32, 0.4] {
        let q = c + Vec3::Z * z * l;
        let f = q - v(x * r * 1.6, r * 1.6, 0.0);
        pipe(k, &[f, f + Vec3::Y * r * 2.6, f + v(x * r * 0.35, r * 3.35, 0.0), f + v(x * r * 1.0, r * 3.7, 0.0), f + v(x * r * 1.6, r * 3.55, 0.0)], 0.075, 5, white);
        rope(k, f + v(x * r * 1.55, r * 3.5, 0.0), q + Vec3::Y * r * 0.6, 0.03, 0.0, &paint([0.4, 0.35, 0.28]));
    }
}

/// Windlasses, bollards and hatches on the bow; `up` is how high that deck lies over the main deck.
fn forecastle(k: &mut Kb, h: &Hull, y: &Yard, t: f32, up: f32) {
    let z = -y.half + t * h.len;
    let yy = h.top(t) + up;
    let w = h.wide(t, 1.0);
    let g = steel([0.25, 0.33, 0.3]);
    let sc = (h.len / 160.0).clamp(0.45, 1.5);
    for x in [-1.0f32, 1.0] {
        let c = v(x * w * 0.4, yy, z);
        lathe(k, c + v(-0.9 * sc, 0.75 * sc, 0.0), Vec3::X, &[[0.0, 0.0], [0.0, 0.62 * sc], [0.12 * sc, 0.62 * sc], [0.12 * sc, 0.34 * sc], [1.1 * sc, 0.34 * sc], [1.1 * sc, 0.62 * sc], [1.24 * sc, 0.62 * sc], [1.24 * sc, 0.0]], 12, &g);
        bx(k, c + v(0.75 * sc, 0.5 * sc, 0.0), v(0.7 * sc, 1.0 * sc, 0.9 * sc), &g);
        // the chain to its pipe
        rope(k, c + v(-0.3 * sc, 1.0 * sc, -0.3), v(x * w * 0.3, yy + 0.15, z - 3.2 * sc), 0.08 * sc, 0.0, &paint([0.16, 0.14, 0.13]));
        for dz in [-2.0f32, 2.6] {
            for q in [0.0f32, 0.75] {
                let p = v(x * (h.wide(t + dz / h.len, 1.0) - 0.9), yy, z + (dz + q) * sc);
                lathe(k, p, Vec3::Y, &[[0.0, 0.17 * sc], [0.5 * sc, 0.17 * sc], [0.52 * sc, 0.22 * sc], [0.6 * sc, 0.2 * sc], [0.6 * sc, 0.0]], 8, &paint([0.12, 0.12, 0.12]));
            }
        }
    }
    let m = v(0.0, yy, z + 3.4 * sc);
    spar(k, &[m, m + Vec3::Y * 7.5 * sc], |t| (0.22 - 0.12 * t) * sc.max(0.6), 8, &y.white);
    lathe(k, m + v(0.0, 7.0 * sc, -0.35), Vec3::Y, &[[0.0, 0.0], [0.0, 0.09], [0.2, 0.09], [0.2, 0.0]], 8, &lamp([1.0, 0.98, 0.9]));
}

/// The bulkhead at the back of a raised forecastle.
fn step_wall(k: &mut Kb, h: &Hull, t: f32, up: f32, m: &Mat) {
    let p = h.p(t, 1.0);
    plate(k, v(0.0, p.y + up * 0.5, p.z), v(p.x, 0.0, 0.0), v(0.0, up * 0.5, 0.0), m);
    for x in [-0.45f32, 0.45] { plate(k, v(p.x * x, p.y + 1.0, p.z + 0.02), v(0.42, 0.0, 0.0), v(0.0, 0.95, 0.0), &paint([0.55, 0.56, 0.55])); }
}

// ------------------------------------------------------------------ container ships

const BOXES: [[f32; 3]; 9] = [[0.42, 0.13, 0.09], [0.09, 0.17, 0.33], [0.14, 0.29, 0.21], [0.66, 0.66, 0.63], [0.6, 0.29, 0.08], [0.28, 0.1, 0.1], [0.3, 0.33, 0.36], [0.08, 0.29, 0.38], [0.5, 0.41, 0.12]];

/// One face of a container: a corrugated panel in its frame. `r` and `u` are the half extents, facing r x u.
fn box_face(k: &mut Kb, c: Vec3, r: Vec3, u: Vec3, col: [f32; 3], framed: bool) {
    let n = r.cross(u).normalize();
    let (w, h) = (r.length(), u.length());
    let (ru, uu) = (r / w, u / h);
    if !framed {
        k.quad_uv([c - r - u, c + r - u, c + r + u, c - r + u], [[0.0, 0.0], [w * 2.0, 0.0], [w * 2.0, h * 2.0], [0.0, h * 2.0]], n, &steel(col).layer(1), [0.75, 0.75, 1.0, 1.0]);
        return;
    }
    let f = paint(col.map(|c| c * 0.86));
    let t = 0.13;
    // the frame stands proud; the panel runs on behind it so no slit opens at a glancing look
    let (c2, c) = (c, c + n * 0.022);
    let u1 = uu * (h - t);
    k.quad_uv([c2 - r - u, c2 + r - u, c2 + r + u, c2 - r + u], [[0.0, 0.0], [w * 2.0, 0.0], [w * 2.0, h * 2.0], [0.0, h * 2.0]], n, &steel(col).layer(1), [0.8, 0.8, 0.95, 0.95]);
    plate(k, c - uu * (h - t * 0.5), r, uu * t * 0.5, &f);
    plate(k, c + uu * (h - t * 0.5), r, uu * t * 0.5, &f);
    plate(k, c - ru * (w - t * 0.5), ru * t * 0.5, u1, &f);
    plate(k, c + ru * (w - t * 0.5), ru * t * 0.5, u1, &f);
}

fn container_ship(k: &mut Kb, s: &SiteItem, h: &Hull, y: &Yard) {
    let [beam, _, len] = s.size;
    let (half, d) = (y.half, y.deck);
    let hz = half - len * 0.24;
    let decks = (len * 0.021 + 3.0).round() as i32 + 3;
    let hl = (len * 0.04).clamp(9.0, 14.0);
    let room = beam * 0.62;
    let top = house(k, y, hz, room, hl, d, decks, 2.8, true);
    bridge(k, y, hz - hl * 0.12, beam, top, room * 0.9, hl * 0.62);
    let fz = half - len * 0.14;
    let fl = (len * 0.034).clamp(7.0, 12.0);
    bx(k, v(0.0, d + (top - d) * 0.32, fz), v(beam * 0.5, (top - d) * 0.64, fl * 1.25), &y.white);
    casing(k, y, v(0.0, d + (top - d) * 0.64, fz), beam * 0.24, fl, (top - d) * 0.42);
    for x in [-1.0f32, 1.0] { for (yy, z) in [(0.2f32, -0.28f32), (0.2, 0.28), (0.48, 0.0)] { plate(k, v(x * (beam * 0.25 + 0.03), d + (top - d) * yy, fz + fl * z), v(0.0, 0.0, -x * fl * 0.2), Vec3::Y * (top - d) * 0.075, &paint([0.3, 0.31, 0.32]).layer(1)); } }
    // the boat that slides off the stern on its ramp
    let from = k.m.vertices.len();
    let l = 8.0;
    let b = Body::new(-l * 0.5, &[[0.0, 0.0, 0.3, 0.3, 1.0], [0.6, 0.9, 1.0, -0.6, 0.9], [2.5, 1.35, 1.5, -1.2, 0.85], [6.5, 1.35, 1.9, -1.2, 0.85], [8.0, 0.9, 1.6, -0.6, 0.9]]);
    b.draw(k, &[0.0, 0.2, 0.6, 1.5, 2.5, 4.5, 6.5, 8.0], 14, gloss([0.8, 0.27, 0.05]), &[], None);
    b.cap(k, 14, &gloss([0.8, 0.27, 0.05]));
    for x in [-1.2f32, 1.2] { bx(k, v(x, -1.5, 0.6), v(0.3, 0.35, l + 2.0), &y.white); }
    super::super::sitekit::shift(k, from, Mat3::from_rotation_y(PI) * Mat3::from_rotation_x(-0.5), v(-beam * 0.25, d + 6.0, half - 5.0));
    for z in [-9.0f32, -3.0] { for x in [-1.2f32, 1.2] { bar(k, v(-beam * 0.25 + x, d, half - 1.0 + z), v(-beam * 0.25 + x, d + 3.0 - z * 0.5, half - 1.0 + z), 0.3, &y.white); } }
    // the stow: bays of boxes on the hatches, only faces that can be seen
    let across = ((beam - 1.0) / 2.5) as i32;
    let tiers = ((top - d - 5.0) / 2.6).clamp(2.0, 9.0) as i32;
    // no gap between neighbours: only the outer faces are drawn, so a slit would show their hollow insides
    let (wd, ht, lg) = (2.5f32, 2.6f32, 12.19f32);
    let mut bays: Vec<(f32, Vec<i32>)> = vec![];
    let mut z = -half + len * 0.125;
    while z + 12.4 < half - 12.0 {
        let mid = z + 6.1;
        if (mid - hz).abs() < hl * 0.5 + 8.0 || (mid - fz).abs() < fl * 0.62 + 7.4 { z += 1.0; continue; }
        let n = across.min(((h.deck_half(mid - 6.1).min(h.deck_half(mid + 6.1)) * 2.0 - 0.6) / 2.5) as i32).max(2);
        let t = (mid + half) / len;
        let fwd = if t < 0.3 { ((0.3 - t) * 16.0) as i32 } else { 0 };
        let b = bays.len() as u64;
        // whole blocks go up together, with a few gaps where a port was just worked
        let row: Vec<i32> = (0..n).map(|i| {
            let q = noise(s.seed + 11, b * 5 + (i / 3) as u64);
            let low = if q < 0.25 { 2 } else if q < 0.5 { 1 } else { 0 };
            (tiers - fwd - low - i32::from(noise(s.seed + 12, b * 97 + i as u64) < 0.12)).max(1)
        }).collect();
        bays.push((mid, row));
        z += 13.75;
    }
    let hatch = steel([0.38, 0.15, 0.11]).layer(2);
    let lash = steel([0.42, 0.44, 0.45]);
    for (b, (mid, row)) in bays.iter().enumerate() {
        let n = row.len() as i32;
        bx(k, v(0.0, d + 0.7, *mid), v(n as f32 * 2.5, 1.4, 12.6), &hatch);
        let near = |o: i32| -> Option<&(f32, Vec<i32>)> { let i = b as i32 + o; if i < 0 { None } else { bays.get(i as usize).filter(|q| (q.0 - mid).abs() < 15.0) } };
        for i in 0..n {
            for j in 0..row[i as usize] {
                // boxes of one line are stowed in runs
                let run = if noise(s.seed + 16, b as u64 * 53 + i as u64 * 7 + j as u64) < 0.5 { (i as u64 / 3, j as u64 / 2 + 40) } else { (i as u64, j as u64) };
                let q = noise(s.seed + 13, b as u64 * 977 + run.0 * 31 + run.1);
                let col = if q < 0.3 { y.c0 } else { BOXES[(noise(s.seed + 14, b as u64 * 733 + run.0 * 17 + run.1) * 8.99) as usize] };
                let fade = 0.85 + 0.3 * noise(s.seed + 15, b as u64 * 7 + i as u64 * 3 + j as u64);
                let grey = (col[0] + col[1] + col[2]) / 3.0;
                let col = col.map(|c| ((c * 0.72 + grey * 0.28) * fade).min(0.9));
                let o = v((i as f32 - (n - 1) as f32 * 0.5) * 2.5, d + 1.4 + (j as f32 + 0.5) * 2.6, *mid);
                let get = |i: i32| if i < 0 || i >= n { 0 } else { row[i as usize] };
                for sg in [-1i32, 1] {
                    if get(i + sg) <= j {
                        let f = sg as f32;
                        box_face(k, o + Vec3::X * f * wd * 0.5, v(0.0, 0.0, -f * lg * 0.5), Vec3::Y * ht * 0.5, col, i + sg < 0 || i + sg >= n);
                    }
                }
                if j + 1 == row[i as usize] { box_face(k, o + Vec3::Y * ht * 0.5, v(0.0, 0.0, lg * 0.5), Vec3::X * wd * 0.5, col, false); }
                for sg in [-1i32, 1] {
                    let f = sg as f32;
                    let hid = near(sg).is_some_and(|q| { let m = q.1.len() as i32; let e = i - (n - m) / 2; e > 0 && e < m - 1 && q.1[e as usize] > j + 3 }) && row[i as usize] > j + 3 && i > 0 && i < n - 1;
                    if hid { continue; }
                    let open = near(sg).is_none();
                    let (c, r, u) = (o + Vec3::Z * f * lg * 0.5, v(f * wd * 0.5, 0.0, 0.0), Vec3::Y * ht * 0.5);
                    if open && sg > 0 {
                        // doors with their locking bars
                        plate(k, c, r, u, &paint(col.map(|c| c * 0.92)));
                        for x in [-0.8f32, -0.35, 0.35, 0.8] { plate(k, c + r * x + Vec3::Z * f * 0.03, r * 0.03, u * 0.92, &steel(GREY)); }
                    } else {
                        box_face(k, c, r, u, col, open);
                    }
                }
            }
        }
        // the lashing bridge between two bays
        if near(1).is_some() {
            let zz = mid + 6.87;
            let w = n as f32 * 2.5;
            for q in 1..3 {
                let yy = d + 1.4 + q as f32 * 2.6;
                bx(k, v(0.0, yy, zz), v(w + 0.6, 0.14, 0.75), &lash);
                for x in [-1.0f32, 1.0] { guard(k, &[v(x * (w * 0.5 + 0.28), yy, zz - 0.35), v(x * (w * 0.5 + 0.28), yy, zz + 0.35)], 1.0, &y.rail); }
            }
            for x in [-1.0f32, 1.0] { bx(k, v(x * (w * 0.5 + 0.1), d + 3.3, zz), v(0.3, 6.4, 0.6), &lash); }
        }
    }
    h.rails(k, 0.12, 0.995, 2.8, &y.rail);
    forecastle(k, h, y, 0.075, 0.0);
    let face = lettering::face_for(s.year, &s.region, "shipping_line", s.seed);
    for x in [-1.0f32, 1.0] { h.words(k, x, -len * 0.04, d * 0.36, &s.text, face, d * 0.42, len * 0.42, &paint([0.86, 0.86, 0.84])); }
}

// ------------------------------------------------------------------ tankers and bulk carriers

fn bulk(k: &mut Kb, kind: &str, s: &SiteItem, h: &Hull, y: &Yard) {
    let [beam, _, len] = s.size;
    let (half, d) = (y.half, y.deck);
    let hz = half - len * 0.105;
    let hl = (len * 0.055).clamp(8.0, 13.0);
    let room = beam * 0.7;
    let top = house(k, y, hz, room, hl, d, 5, 2.8, true);
    bridge(k, y, hz - hl * 0.1, beam * 0.98, top, room * 0.8, hl * 0.62);
    let fz = half - len * 0.045;
    casing(k, y, v(0.0, d, fz), beam * 0.24, (len * 0.034).clamp(4.5, 8.0), (top - d) * 0.92);
    for x in [-1.0f32, 1.0] { lifeboat(k, v(x * (room * 0.5 + 1.7), d + 2.8 * 2.0 + 2.0, hz + hl * 0.1), 7.0, x, &y.white); }
    let (z0, z1) = (-half + len * 0.095, hz - hl * 0.5 - 2.5);
    let grey = steel([0.5, 0.52, 0.52]);
    if kind == "tanker" {
        let red = steel([0.4, 0.14, 0.1]);
        // cargo lines on their stools, the gangway over them
        for i in 0..7 {
            let x = (i as f32 - 3.0) * 0.85;
            let r = [0.2f32, 0.3, 0.3, 0.14, 0.3, 0.3, 0.2][i];
            pipe(k, &[v(x, d + 1.0, z0 + 3.0 + i as f32), v(x, d + 1.0, z1 - (i % 3) as f32 * 2.0)], r, 8, if i % 3 == 1 { &red } else { &grey });
        }
        let n = (len / 14.0) as i32;
        for i in 0..n {
            let z = z0 + (z1 - z0) * (i as f32 + 0.5) / n as f32;
            bx(k, v(0.0, d + 0.62, z), v(6.6, 0.16, 0.22), &grey);
            for x in [-3.1f32, 3.1] { bx(k, v(x, d + 0.3, z), v(0.16, 0.6, 0.22), &grey); }
            if i % 2 == 0 { for x in [-1.0f32, 1.0] {
                // hatches, vents that end in a mushroom
                let c = v(x * beam * 0.26, d, z);
                lathe(k, c, Vec3::Y, &[[0.0, 0.75], [0.9, 0.75], [0.92, 0.85], [1.02, 0.82], [1.12, 0.0]], 12, &red);
                let c = v(x * beam * 0.34, d, z + 3.2);
                lathe(k, c, Vec3::Y, &[[0.0, 0.14], [2.2, 0.14], [2.2, 0.32], [2.5, 0.3], [2.62, 0.0]], 8, &red);
            } }
        }
        let gx = 3.9;
        bx(k, v(gx, d + 1.75, (z0 + z1) * 0.5), v(1.1, 0.08, z1 - z0), &steel([0.45, 0.47, 0.46]));
        for x in [-0.5f32, 0.5] { guard(k, &[v(gx + x, d + 1.8, z0), v(gx + x, d + 1.8, z1)], 4.0, &y.rail); }
        for i in 0..n { let z = z0 + (z1 - z0) * (i as f32 + 0.25) / n as f32; bar(k, v(gx, d, z), v(gx, d + 1.7, z), 0.14, &grey); }
        // the manifold across the middle with its flanges and drip trays
        let zm = (z0 + z1) * 0.5;
        for j in 0..5 {
            let z = zm + (j as f32 - 2.0) * 2.1;
            pipe(k, &[v(-beam * 0.42, d + 1.5, z), v(beam * 0.42, d + 1.5, z)], 0.24, 8, if j == 2 { &red } else { &grey });
            for x in [-1.0f32, 1.0] { drum(k, v(x * beam * 0.4, d + 1.5, z), v(x * beam * 0.425, d + 1.5, z), 0.4, 0.4, 10, &paint([0.55, 0.42, 0.12])); }
        }
        for x in [-1.0f32, 1.0] {
            bx(k, v(x * beam * 0.41, d + 0.45, zm), v(2.0, 0.3, 11.0), &grey);
            crane(k, v(x * beam * 0.12, d, zm + 8.0), 8.0, 15.0, 0.12, x * 0.35, &paint([0.8, 0.8, 0.77]));
        }
    } else {
        let n = if len > 180.0 { 7 } else { 5 };
        let step = (z1 - z0) / n as f32;
        let gear = len < 200.0;
        for i in 0..n {
            let z = z0 + step * (i as f32 + 0.5);
            hatch(k, v(0.0, d, z), beam * 0.54, step * 0.68, 1.5);
            if gear && i > 0 && i % 2 == 1 { crane(k, v(0.0, d, z - step * 0.5), 12.0, step * 1.25, 0.12, 0.12, &paint([0.72, 0.55, 0.14])); }
        }
    }
    let up = 2.4;
    h.deck_at(k, 0.0, 0.0745, up, &steel([0.32, 0.16, 0.12]).layer(2), 0.24);
    step_wall(k, h, 0.0745, up, &paint([0.72, 0.72, 0.7]));
    forecastle(k, h, y, 0.042, up);
    h.rails(k, 0.078, 0.995, 3.0, &y.rail);
    let face = lettering::face_for(s.year, &s.region, "shipping_line", s.seed);
    for x in [-1.0f32, 1.0] { h.words(k, x, -len * 0.02, d * 0.42, &s.text, face, d * 0.36, len * 0.35, &paint([0.84, 0.84, 0.82])); }
}

/// A hold's cover: coaming, two ribbed leaves, the rails they roll on.
fn hatch(k: &mut Kb, c: Vec3, w: f32, l: f32, h: f32) {
    let m = steel([0.42, 0.2, 0.15]).layer(2);
    let cover = steel([0.46, 0.25, 0.19]);
    bx(k, c + Vec3::Y * h * 0.5, v(w, h, l), &m);
    for i in 0..((l / 2.4) as i32) {
        // stays of the coaming
        let z = -l * 0.5 + (i as f32 + 0.5) * l / (l / 2.4).floor();
        for x in [-1.0f32, 1.0] { bx(k, c + v(x * (w * 0.5 + 0.14), h * 0.5, z), v(0.3, h, 0.06), &m); }
    }
    for x in [-1.0f32, 1.0] {
        let o = c + v(x * w * 0.255, h + 0.32, 0.0);
        bx(k, o, v(w * 0.5, 0.55, l + 0.7), &cover);
        let n = (l / 2.8).max(2.0) as i32;
        for i in 0..=n { bx(k, o + v(0.0, 0.31, (i as f32 / n as f32 - 0.5) * l), v(w * 0.48, 0.1, 0.14), &cover); }
    }
    for z in [-1.0f32, 1.0] { bx(k, c + v(0.0, h * 0.9, z * (l * 0.5 + 0.3)), v(w * 1.5, 0.14, 0.18), &m); }
}

/// A deck crane: pedestal, cab, a lattice jib laid down, its wires and hook block. `yaw` swings it off the centre line.
fn crane(k: &mut Kb, o: Vec3, h: f32, jib: f32, lift: f32, yaw: f32, m: &Mat) {
    drum(k, o, o + Vec3::Y * h * 0.72, h * 0.085, h * 0.07, 14, m);
    lathe(k, o + Vec3::Y * h * 0.72, Vec3::Y, &[[0.0, h * 0.07], [h * 0.03, h * 0.11], [h * 0.07, h * 0.11], [h * 0.07, 0.0]], 14, m);
    let d = v(yaw.sin(), 0.0, -yaw.cos());
    let r = d.cross(Vec3::Y);
    let c = o + Vec3::Y * h * 0.9;
    k.obox(c - d * h * 0.02, [r, Vec3::Y, d], v(h * 0.1, h * 0.13, h * 0.13), m);
    k.obox(c + d * h * 0.14 + r * h * 0.06 - Vec3::Y * h * 0.02, [r, Vec3::Y, d], v(h * 0.05, h * 0.07, h * 0.05), &pane());
    let a = o + Vec3::Y * h * 0.84 + d * h * 0.12;
    let e = a + d * jib + Vec3::Y * jib * lift;
    // two chords that close to a point, laced
    let w = (jib * 0.045).max(0.35);
    for s in [-1.0f32, 1.0] {
        bar(k, a + r * w * s, e + r * w * 0.25 * s, w * 0.24, m);
        bar(k, a + r * w * s - Vec3::Y * w * 1.1, e + r * w * 0.25 * s - Vec3::Y * w * 0.2, w * 0.24, m);
        rope(k, c + Vec3::Y * h * 0.2 + r * s * 0.3, e + Vec3::Y * 0.15, 0.035, 0.0, &paint(DARK));
    }
    let n = (jib / (w * 3.0)) as i32;
    for i in 0..n {
        let (t, u) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
        let q = |t: f32, s: f32| a.lerp(e, t) + r * w * (1.0 - 0.75 * t) * s;
        let f = if i % 2 == 0 { 1.0 } else { -1.0 };
        pipe(k, &[q(t, f), q(u, -f)], w * 0.09, 4, m);
        for s in [-1.0f32, 1.0] { pipe(k, &[q(t, s), q((t + u) * 0.5, s) - Vec3::Y * w * (1.1 - 0.9 * t), q(u, s)], w * 0.09, 4, m); }
    }
    k.beam(c + Vec3::Y * h * 0.1, c + Vec3::Y * h * 0.24 - d * h * 0.02, d, h * 0.1, h * 0.06, m);
    let b = e - Vec3::Y * (h * 0.22);
    rope(k, e, b, 0.04, 0.0, &paint(DARK));
    bx(k, b, v(0.45, 0.8, 0.45), &paint([0.75, 0.55, 0.08]));
}

// ------------------------------------------------------------------ ferries and car carriers

fn ferry(k: &mut Kb, kind: &str, s: &SiteItem, h: &Hull, y: &Yard, hullc: [f32; 3]) {
    let [beam, high, len] = s.size;
    let (half, d) = (y.half, y.deck);
    let ro = kind == "ro_ro";
    let side = if ro { high * 0.62 } else { high * 0.34 };
    let (z0, z1) = (-half + len * if ro { 0.05 } else { 0.13 }, half - len * 0.004);
    // the upper hull: the ship's sides carried up, closing to a rounded front
    let front = if ro { 0.13 } else { 0.1 } * len;
    let mut o: Vec<Vec2> = vec![];
    let n = 10;
    let wide = |t: f32| { let z = z0 + t * front; (h.deck_half(z + 0.6)).min(beam * 0.5 * (1.0 - (1.0 - t).powf(2.4)).sqrt()).max(0.0) };
    for i in 0..=n { let t = (i as f32 / n as f32).powf(1.5); o.push(Vec2::new(wide(t), z0 + t * front)); }
    let back = h.deck_half(z1);
    o.push(Vec2::new(beam * 0.5, z1 - len * 0.06));
    o.push(Vec2::new(back, z1));
    let m: Vec<Vec2> = o.iter().rev().filter(|p| p.x > 0.05).map(|p| Vec2::new(-p.x, p.y)).collect();
    o.extend(m);
    let wall = plates(if ro { hullc } else { [0.84, 0.85, 0.84] });
    let band = plates(if ro { [0.84, 0.845, 0.83] } else { y.c0 });
    let lay = |k: &mut Kb, a: f32, b: f32, m: &Mat, top: Option<&Mat>| {
        // plates bigger than the pattern's own
        let from = k.m.vertices.len();
        walls(k, &o, d + a * side, d + b * side, 0.0, m, top);
        for q in &mut k.m.vertices[from..] { q.uv = [q.uv[0] * 0.3, q.uv[1] * 0.3]; }
    };
    let deckm = steel([0.24, 0.35, 0.3]).layer(2);
    if ro {
        lay(k, 0.0, 0.62, &wall, None);
        lay(k, 0.62, 1.0, &band, Some(&deckm));
        // openings for air, ribs of the garage decks
        for x in [-1.0f32, 1.0] {
            for i in 0..((len / 9.0) as i32) {
                let z = z0 + front + 5.0 + i as f32 * 9.0 * 0.82;
                if z > z1 - len * 0.08 { break; }
                plate(k, v(x * (beam * 0.5 + 0.03), d + side * 0.9, z), v(0.0, 0.0, -x * 1.5), Vec3::Y * 0.5, &paint([0.2, 0.21, 0.22]).layer(1));
            }
            for t in [0.2f32, 0.41, 0.62] { bx(k, v(x * beam * 0.5, d + side * t, (z0 + front + z1 - len * 0.06) * 0.5), v(0.12, 0.1, z1 - len * 0.06 - z0 - front), &wall); }
        }
    } else {
        lay(k, 0.0, 0.16, &wall, None);
        lay(k, 0.16, 0.3, &band, None);
        lay(k, 0.3, 1.0, &wall, Some(&deckm));
        // rows of windows along the lounges
        for x in [-1.0f32, 1.0] {
            for (r, yy) in [(0u64, 0.56f32), (1, 0.84)] {
                let (a, b) = (z0 + front * 1.1, z1 - len * 0.1);
                let c = ((b - a) / 2.1) as i32;
                for i in 0..c {
                    let z = a + (i as f32 + 0.5) * 2.1;
                    port(k, v(x * beam * 0.5, d + side * yy, z), Vec3::Z, Vec3::X * x, 1.35, 0.95, noise(s.seed + r, i as u64) < 0.7);
                }
            }
        }
    }
    let y1 = d + side;
    let edge: Vec<Vec3> = o.iter().skip(4).take(o.len().saturating_sub(8)).map(|p| v(p.x * 0.99, y1, p.y)).collect();
    guard(k, &edge, 3.0, &y.rail);
    let hl = len * if ro { 0.13 } else { 0.46 };
    let hc = -half + len * if ro { 0.17 } else { 0.42 };
    let room = beam * if ro { 0.74 } else { 0.72 };
    let top = house(k, y, hc, room, hl, y1, if ro { 1 } else { 2 }, 2.8, ro);
    bridge(k, y, hc - hl * 0.5 + if ro { hl * 0.3 } else { 4.0 }, beam * 1.02, top, room * 0.86, 6.0);
    let fz = half - len * 0.2;
    casing(k, y, v(if ro { beam * 0.28 } else { 0.0 }, y1, fz), beam * 0.24, len * 0.04 + 1.6, high * 0.3);
    if !ro { bx(k, v(0.0, y1 + 1.3, fz), v(beam * 0.4, 2.6, len * 0.08), &y.white); }
    // vents over the car decks
    for i in 0..if ro { 14 } else { 6 } {
        let z = -len * if ro { 0.22 } else { -0.24 } + i as f32 * len * if ro { 0.045 } else { 0.02 };
        if (z - fz).abs() < len * 0.05 { continue; }
        for x in [-1.0f32, 1.0] {
            let c = v(x * beam * 0.4, y1, z);
            lathe(k, c, Vec3::Y, &[[0.0, 0.5], [1.4, 0.5], [1.4, 0.85], [1.9, 0.8], [2.1, 0.0]], 10, &y.white);
        }
    }
    // stern door, half open as a ramp, with its rams; the dark of the deck behind it
    let w = beam * 0.6;
    let zt = h.p(1.0, 1.0).z;
    plate(k, v(0.0, d + side * 0.26, zt + 0.04), v(w * 0.5, 0.0, 0.0), Vec3::Y * side * 0.24, &gap());
    for x in [-1.0f32, 1.0] { bx(k, v(x * (w * 0.5 + 0.3), d + side * 0.26, zt + 0.1), v(0.5, side * 0.52, 0.4), &paint([0.72, 0.55, 0.12])); }
    let tip = v(0.0, d * 0.3 + 0.5, half + len * 0.075);
    let foot = v(0.0, d * 0.97, zt + 0.1);
    k.beam(foot, tip, Vec3::Y, w, 0.4, &steel([0.42, 0.44, 0.45]).layer(2));
    for i in 0..9 { let p = foot.lerp(tip, (i as f32 + 0.5) / 9.0); bx(k, p + Vec3::Y * 0.23, v(w * 0.94, 0.06, 0.12), &steel([0.33, 0.34, 0.35])); }
    for x in [-1.0f32, 1.0] { rope(k, v(x * w * 0.48, d + side * 0.5, zt + 0.2), foot.lerp(tip, 0.8) + Vec3::X * x * w * 0.48, 0.06, 0.0, &paint(DARK)); }
    let face = lettering::face_for(s.year, &s.region, "shipping_line", s.seed);
    for x in [-1.0f32, 1.0] {
        let (yy, th, m) = if ro { (d + side * 0.2, side * 0.3, [0.86, 0.86, 0.84]) } else { (d * 0.2, d * 0.5, if y.c0.iter().sum::<f32>() > 1.5 { [0.1, 0.12, 0.2] } else { [0.86, 0.86, 0.84] }) };
        if ro { lettering::write(k, v(x * (beam * 0.5 + 0.1), yy, len * 0.02), v(0.0, 0.0, -x), Vec3::Y, &Text::new(&s.text, face, th).fit(len * 0.42), &paint(m)); } else { h.words(k, x, 0.0, yy, &s.text, face, th, len * 0.4, &paint(m)); }
        for i in 0..if ro { 2 } else { 4 } {
            let z = if ro { hc + hl * 0.5 + 6.0 + i as f32 * 10.0 } else { -len * 0.06 + i as f32 * len * 0.07 };
            lifeboat(k, v(x * (beam * 0.5 - 0.6), y1 + 2.0, z), (len * 0.05).clamp(5.0, 8.0), x, &y.white);
        }
    }
    forecastle(k, h, y, if ro { 0.03 } else { 0.08 }, 0.0);
}

// ------------------------------------------------------------------ passenger ships

/// Outline of an upper deck: rounded or pointed front, a soft stern.
fn deck_plan(h: &Hull, a: f32, b: f32, w: f32, nose: f32) -> Vec<Vec2> {
    let mut o = vec![];
    for i in 0..=8 {
        let t = (i as f32 / 8.0).powf(1.6);
        let z = a + t * nose;
        o.push(Vec2::new((w * 0.5 * (1.0 - (1.0 - t).powf(2.2)).powf(0.6)).min((h.deck_half(z) - 0.2).max(0.2)), z));
    }
    for i in 0..=4 { let q = i as f32 / 4.0 * PI * 0.5; o.push(Vec2::new(w * 0.5 - w * 0.1 * (1.0 - q.cos()), b - w * 0.12 * (1.0 - q.sin()))); }
    let m: Vec<Vec2> = o.iter().rev().filter(|p| p.x > 0.05).map(|p| Vec2::new(-p.x, p.y)).collect();
    o.extend(m);
    o
}

fn cruise(k: &mut Kb, s: &SiteItem, h: &Hull, y: &Yard) {
    let [beam, high, len] = s.size;
    let (half, d) = (y.half, y.deck);
    let dh = 2.9;
    let decks = ((high * 0.62) / dh) as i32;
    let white = gloss([0.87, 0.875, 0.87]);
    let teak = Mat::new(M_WOOD, [0.55, 0.42, 0.29]);
    let glass = Mat { ..pane() };
    let rail = Mat { col: v(0.045, 0.085, 0.1), ..pane() };
    let boats = 2;
    let mut yy = d;
    let mut last = vec![];
    for i in 0..decks {
        let q = i as f32 / decks as f32;
        let (a, b) = (-half + len * (0.15 + 0.13 * q * q), half - len * (0.03 + 0.12 * q.powf(1.5)));
        let public = i < boats || i + 2 >= decks;
        let w = beam * if i + 1 == decks { 0.9 } else if i < boats { 0.985 } else { 1.0 };
        let o = deck_plan(h, a, b, w, len * (0.07 - 0.02 * q));
        // the plate of the deck, its edge a white line right round the ship
        walls(k, &o, yy - 0.16, yy + 0.16, 0.0, &white, Some(if i == 0 { &white } else { &teak }));
        // the wall stands back: promenades below, a balcony for every cabin above
        let inset: f32 = if i < boats { 3.4 } else { 1.55 };
        let c = |p: Vec2| Vec2::new(p.x - p.x.signum() * inset.min(p.x.abs()), if p.y < a + len * 0.06 { p.y + inset * 0.5 } else { (p.y).min(b - inset) });
        let i2: Vec<Vec2> = o.iter().map(|p| c(*p)).collect();
        walls(k, &i2, yy + 0.16, yy + dh - 0.1, 0.0, &white, Some(&white));
        if i > 0 { lid(k, &o.iter().map(|p| v(p.x, yy - 0.16, p.y)).collect::<Vec<_>>(), false, &paint([0.62, 0.63, 0.62])); }
        let (za, zb) = (a + len * (0.075 - 0.02 * q), b - w * 0.13);
        let n = ((zb - za) / if public { 4.2 } else { 3.05 }) as i32;
        let st = (zb - za) / n as f32;
        for x in [-1.0f32, 1.0] {
            let wx = w * 0.5;
            let ix = (wx - inset).max(1.0);
            for j in 0..n {
                let z = za + (j as f32 + 0.5) * st;
                let on = noise(s.seed + 50 + i as u64, j as u64 * 2 + (x > 0.0) as u64) < 0.45;
                plate(k, v(x * (ix + 0.03), yy + 1.32, z + if public { 0.0 } else { 0.35 }), v(0.0, 0.0, -x * if public { 1.75 } else { 0.95 }), Vec3::Y * 1.08, &lit(LAMP, on || public && noise(s.seed, j as u64) < 0.6));
                if !public {
                    // partitions between the balconies
                    for (e, f) in [(-0.004f32, -1.0f32), (0.004, 1.0)] { plate(k, v(x * (wx - inset * 0.5), yy + dh * 0.5, z - st * 0.5 + e), v(-f * inset * 0.5, 0.0, 0.0) * -1.0, Vec3::Y * (dh * 0.5 - 0.16), &white); }
                }
            }
            if i >= boats {
                // glass breastwork under a steel rail
                plate(k, v(x * (wx - 0.04), yy + 0.68, (za + zb) * 0.5), v(0.0, 0.0, -x * (zb - za) * 0.5), Vec3::Y * 0.5, &rail);
                bx(k, v(x * (wx - 0.04), yy + 1.21, (za + zb) * 0.5), v(0.07, 0.06, zb - za), &white);
            } else {
                for j in 0..=n / 2 { bx(k, v(x * (wx - 0.3), yy + dh * 0.5, za + j as f32 * st * 2.0), v(0.3, dh, 0.35), &white); }
                if i == 0 { guard(k, &[v(x * (wx - 0.1), yy + 0.16, za), v(x * (wx - 0.1), yy + 0.16, zb)], 3.4, &y.rail); }
            }
        }
        after(k, &y.rail, b - 0.15, b - inset, w * 0.39, yy + 0.16, 3.6, s.seed + i as u64);
        // windows across the rounded front
        for t in 1..8 {
            let (p0, p1) = (i2[t], i2[t + 1]);
            let m = (p0 + p1) * 0.5;
            let e = (p1 - p0).normalize_or_zero();
            let nn = Vec2::new(e.y, -e.x);
            for x in [-1.0f32, 1.0] {
                let l = p0.distance(p1) * 0.42;
                let along = v(e.x * x, 0.0, e.y) * l * -x;
                let c = v(m.x * x, yy + 1.5, m.y) + v(nn.x * x, 0.0, nn.y) * 0.04;
                if l > 0.3 { plate(k, c, along, Vec3::Y * if i + 3 >= decks { 1.0 } else { 0.62 }, &glass); }
            }
        }
        for x in [-1.0f32, 1.0] { if i >= boats {
            // the breastwork round the front of each terrace
            for t in 0..8 { let (p0, p1) = (o[t], o[t + 1]); let (u, w2) = (v(p0.x * x, yy + 0.16, p0.y), v(p1.x * x, yy + 0.16, p1.y)); let e = (p1 - p0).normalize_or_zero(); let nn = v(e.y * x, 0.0, -e.x); for f in [1.0f32, -1.0] { k.quad_uv([u + nn * f * 0.02, w2 + nn * f * 0.02, w2 + nn * f * 0.02 + Vec3::Y, u + nn * f * 0.02 + Vec3::Y], [[0.0, 10.0]; 4], nn * f, &white, [1.0; 4]); } }
        } }
        yy += dh;
        last = o;
    }
    walls(k, &last, yy - 0.16, yy + 0.2, 0.0, &white, Some(&teak));
    lid(k, &last.iter().map(|p| v(p.x, yy - 0.16, p.y)).collect::<Vec<_>>(), false, &white);
    let ztop = -half + len * 0.28;
    // the bridge right across under the top deck
    let by = d + dh * (decks as f32 * 0.55).round();
    bridge_band(k, -half + len * (0.15 + 0.13 * 0.3) + 2.0, beam * 1.05, by, &white);
    // pool under the open sky between glass walls, a slide, a screen
    let pz = -len * 0.02;
    bx(k, v(0.0, yy + 0.35, pz), v(beam * 0.3, 0.3, len * 0.045), &white);
    bx(k, v(0.0, yy + 0.46, pz), v(beam * 0.26, 0.12, len * 0.038), &Mat { col: v(0.02, 0.2, 0.25), ..pane() });
    for x in [-1.0f32, 1.0] {
        let (a, b) = (ztop + len * 0.06, half - len * 0.2);
        plate(k, v(x * beam * 0.44, yy + 1.4, (a + b) * 0.5), v(0.0, 0.0, -x * (b - a) * 0.5), Vec3::Y * 1.2, &rail);
        plate(k, v(x * (beam * 0.44 - 0.05), yy + 1.4, (a + b) * 0.5), v(0.0, 0.0, x * (b - a) * 0.5), Vec3::Y * 1.2, &rail);
        for i in 0..40 {
            // rows of loungers
            let z = pz - len * 0.07 + i as f32 * len * 0.0035;
            bx(k, v(x * beam * 0.27, yy + 0.42, z), v(1.7, 0.1, 0.55), &paint([[0.8, 0.8, 0.78], [0.2, 0.38, 0.52]][(i / 5) % 2]));
        }
        lifeboat_row(k, y, x, beam, d + dh * 1.0 + 1.6, len);
    }
    let bz = ztop + len * 0.03;
    let o = plan(Vec2::new(0.0, bz), Vec2::new(beam * 0.36, len * 0.04), beam * 0.2, 1.0, 5);
    walls(k, &o, yy + 0.2, yy + 3.2, 0.0, &pane(), Some(&white));
    radar_mast(k, y, v(0.0, yy + 3.2, bz), 9.0);
    for (x, z) in [(-0.2f32, 0.02f32), (0.2, 0.035)] {
        let c = v(beam * x, yy + 3.2, bz + len * z);
        let p: Vec<[f32; 2]> = (0..=8).map(|i| { let a = PI * i as f32 / 8.0; [1.9 - a.cos() * 1.9, a.sin() * 1.9] }).collect();
        lathe(k, c, Vec3::Y, &p, 16, &white);
    }
    // the funnel, swept back, with a fin
    let fz = half - len * 0.27;
    let (fw, fl, fh) = (beam * 0.26, len * 0.055, high * 0.2);
    let o = plan(Vec2::new(0.0, fz), Vec2::new(fw * 0.5, fl * 0.5), fw * 0.45, fw * 0.3, 5);
    bx(k, v(0.0, yy + 1.8, fz), v(beam * 0.5, 3.4, fl * 1.7), &white);
    let mut a = yy + 3.5;
    let (mut lean, soot) = (0.0, paint(DARK));
    for (t, m) in [(0.6f32, gloss(y.c0)), (0.68, white), (1.0, gloss(y.c0))] {
        let b = yy + 3.5 + fh * t;
        let g = (b - a) * 0.4;
        walls(k, &o.iter().map(|p| Vec2::new(p.x, p.y + lean)).collect::<Vec<_>>(), a, b, g, &m, if t == 1.0 { Some(&soot) } else { None });
        lean += g;
        a = b;
    }
    for i in 0..5 { let p = v((i as f32 - 2.0) * fw * 0.14, a, fz + lean); pipe(k, &[p, p + v(0.0, fh * 0.12, 0.0), p + v(0.0, fh * 0.2, 0.6)], fw * 0.055, 8, &steel([0.2, 0.2, 0.2])); }
    // portholes in the hull
    for (i, q) in [0.42f32, 0.62, 0.82].iter().enumerate() { h.ports(k, 0.14, 0.93, d * q, 3.05, 0.3, s.seed + i as u64, &white); }
    for x in [-1.0f32, 1.0] { lettering::write(k, v(x * (fw * 0.5 + 0.12), yy + 3.5 + fh * 0.22, fz + fh * 0.12), v(0.0, 0.0, -x), Vec3::Y, &Text::new(&s.text.chars().take(1).collect::<String>().to_uppercase(), Face::Wide, fh * 0.3), &white); }
    guard(k, &(3..14).map(|i| { let t = i as f32 / 120.0; let p = h.p(t, 2.0); v(p.x * 0.97, p.y, p.z) }).collect::<Vec<_>>(), 3.0, &y.rail);
    forecastle(k, h, y, 0.075, 0.0);
}

/// The after end of a deck: a rail across it, doors and windows in the wall behind.
#[allow(clippy::too_many_arguments)]
fn after(k: &mut Kb, m: &Mat, edge: f32, wall: f32, hw: f32, y: f32, step: f32, seed: u64) {
    guard(k, &[v(-hw, y, edge), v(hw, y, edge)], step, m);
    let n = (hw * 1.9 / 2.6) as i32;
    for i in 0..n {
        let x = ((i as f32 + 0.5) / n as f32 - 0.5) * hw * 1.9;
        plate(k, v(x, y + 1.15, wall + 0.03), v(0.85, 0.0, 0.0), Vec3::Y * 0.95, &lit(LAMP, noise(seed + 70, i as u64) < 0.5));
    }
}

/// A wheelhouse built into the front of a passenger ship: one band of leaning glass from wing to wing.
fn bridge_band(k: &mut Kb, z: f32, w: f32, y0: f32, white: &Mat) {
    let hw = w * 0.5;
    let n = (w / 1.7) as i32;
    let sag = |x: f32| z + (x / hw).powi(2) * 3.0;
    bx(k, v(0.0, y0 + 0.02, z + 4.0), v(w * 0.98, 0.3, 5.0), white);
    bx(k, v(0.0, y0 + 2.8, z + 4.0), v(w, 0.3, 5.8), white);
    for i in 0..n {
        let (a, b) = (-hw + w * i as f32 / n as f32, -hw + w * (i + 1) as f32 / n as f32);
        let p = |x: f32, yy: f32, o: f32| v(x, y0 + yy, sag(x) - o);
        let nn = v(0.0, -0.15, -1.0).normalize();
        k.quad_uv([p(a, 0.0, 0.0), p(b, 0.0, 0.0), p(b, 1.05, 0.1), p(a, 1.05, 0.1)], [[a, 10.0], [b, 10.0], [b, 11.0], [a, 11.0]], -Vec3::Z, white, [1.0; 4]);
        k.quad_uv([p(a, 1.05, 0.1), p(b, 1.05, 0.1), p(b, 2.7, 0.45), p(a, 2.7, 0.45)], [[a, 10.0], [b, 10.0], [b, 11.0], [a, 11.0]], nn, white, [1.0; 4]);
        k.quad_uv([p(a + 0.08, 1.1, 0.14), p(b - 0.08, 1.1, 0.14), p(b - 0.08, 2.62, 0.47), p(a + 0.08, 2.62, 0.47)], [[a, 10.0], [b, 10.0], [b, 11.0], [a, 11.0]], nn, &pane(), [1.0; 4]);
    }
    for x in [-1.0f32, 1.0] {
        bx(k, v(x * hw * 0.99, y0 + 1.4, z + 4.7), v(0.12, 2.8, 3.9), white);
        plate(k, v(x * (hw * 0.99 + 0.08), y0 + 1.85, z + 4.6), v(0.0, 0.0, -x * 1.6), Vec3::Y * 0.8, &pane());
        bx(k, v(x * hw, y0 + 3.05, z + 3.0), v(0.3, 0.25, 0.3), &lamp(if x < 0.0 { [1.0, 0.08, 0.04] } else { [0.05, 0.9, 0.35] }));
    }
    plate(k, v(0.0, y0 + 1.4, z + 6.6), v(hw * 0.98, 0.0, 0.0), Vec3::Y * 1.4, white);
}

fn lifeboat_row(k: &mut Kb, y: &Yard, x: f32, beam: f32, yy: f32, len: f32) {
    let n = ((len * 0.5) / 13.0) as i32;
    for i in 0..n { lifeboat(k, v(x * (beam * 0.5 - 1.1), yy, -len * 0.24 + (i as f32 + 0.5) * len * 0.5 / n as f32), 9.5, x, &y.white); }
}

fn liner(k: &mut Kb, s: &SiteItem, h: &Hull, y: &Yard) {
    let [beam, high, len] = s.size;
    let (half, d) = (y.half, y.deck);
    let dh = 2.75;
    let decks = ((high * 0.36) / 2.9) as i32;
    let white = &y.white;
    let teak = Mat::new(M_WOOD, [0.58, 0.45, 0.31]);
    let buff = paint([0.62, 0.46, 0.26]);
    let under = paint([0.7, 0.7, 0.67]);
    let mut yy = d;
    // three rows of ports in the black hull
    let rows = ((d / 2.6) as i32).clamp(1, 4);
    for i in 0..rows { h.ports(k, 0.07, 0.94, d * (0.3 + 0.58 * i as f32 / rows as f32), (len * 0.018).max(2.7), 0.23, s.seed + i as u64, &alloy([0.55, 0.45, 0.28])); }
    for i in 0..decks {
        let q = i as f32 / decks as f32;
        let (a, b) = (-half + len * (0.17 + 0.05 * q), half - len * (0.09 + 0.08 * q));
        let w = beam * (0.97 - 0.05 * q);
        let o = deck_plan(h, a, b, w, len * 0.035);
        walls(k, &o, yy - 0.08, yy + 0.1, 0.0, white, Some(&teak));
        let inset: f32 = if i + 1 == decks { beam * 0.16 } else { 2.3 };
        let i2: Vec<Vec2> = o.iter().map(|p| Vec2::new(p.x - p.x.signum() * inset.min(p.x.abs()), if p.y < a + len * 0.04 { p.y + 0.8 } else { p.y.min(b - 3.0) })).collect();
        walls(k, &i2, yy + 0.1, yy + dh - 0.05, 0.0, white, Some(white));
        if i > 0 { lid(k, &o.iter().map(|p| v(p.x, yy - 0.08, p.y)).collect::<Vec<_>>(), false, &under); }
        let (za, zb) = (a + len * 0.036, b - w * 0.13);
        let n = ((zb - za) / (len * 0.021).max(3.4)) as i32;
        for x in [-1.0f32, 1.0] {
            for j in 0..n {
                let z = za + (j as f32 + 0.5) * (zb - za) / n as f32;
                let ix = w * 0.5 - inset;
                plate(k, v(x * (ix + 0.03), yy + 1.6, z), v(0.0, 0.0, -x * 0.55), Vec3::Y * 0.55, &lit(LAMP, noise(s.seed + i as u64, j as u64) < 0.5));
                // slim posts of the promenade
                if j % 2 == 0 { pipe(k, &[v(x * (w * 0.5 - 0.15), yy + 0.1, z), v(x * (w * 0.5 - 0.15), yy + dh, z)], 0.06, 4, white); }
            }
            // the forward half of the promenade is glazed on the later ships
            if i + 2 == decks && s.year > 1910 {
                let zm = za + (zb - za) * 0.42;
                bx(k, v(x * (w * 0.5 - 0.1), yy + 0.65, (za + zm) * 0.5), v(0.08, 1.1, zm - za), white);
                let m = ((zm - za) / 1.6) as i32;
                for j in 0..m { plate(k, v(x * (w * 0.5 - 0.06), yy + 1.85, za + (j as f32 + 0.5) * 1.6), v(0.0, 0.0, -x * 0.68), Vec3::Y * 0.6, &pane()); }
                bx(k, v(x * (w * 0.5 - 0.1), yy + 2.58, (za + zm) * 0.5), v(0.08, 0.26, zm - za), white);
                guard(k, &[v(x * (w * 0.5 - 0.1), yy + 0.1, zm), v(x * (w * 0.5 - 0.1), yy + 0.1, zb)], 3.4, white);
            } else {
                guard(k, &[v(x * (w * 0.5 - 0.1), yy + 0.1, za), v(x * (w * 0.5 - 0.1), yy + 0.1, zb)], 3.4, white);
            }
        }
        after(k, white, b - 0.15, b - 3.0, w * 0.39, yy + 0.1, 2.6, s.seed + i as u64);
        for t in 1..8 {
            let (p0, p1) = (i2[t], i2[t + 1]);
            let (m, e) = ((p0 + p1) * 0.5, (p1 - p0).normalize_or_zero());
            for x in [-1.0f32, 1.0] {
                if p0.distance(p1) < 0.8 { continue; }
                plate(k, v(m.x * x, yy + 1.6, m.y) + v(e.y * x, 0.0, -e.x) * 0.04, v(e.x * x, 0.0, e.y) * 0.4 * -x, Vec3::Y * 0.5, &lit(LAMP, t % 3 == 0));
            }
        }
        yy += dh;
    }
    let o = deck_plan(h, -half + len * 0.225, half - len * 0.18, beam * 0.9, len * 0.035);
    walls(k, &o, yy - 0.08, yy + 0.1, 0.0, white, Some(&teak));
    lid(k, &o.iter().map(|p| v(p.x, yy - 0.08, p.y)).collect::<Vec<_>>(), false, &under);
    // the bridge of teak and glass over the front
    bridge(k, y, -half + len * 0.245, beam * 0.96, yy + 0.1, beam * 0.5, 5.0);
    let n = if len > 170.0 { 3 } else { 2 };
    let fh = high * 0.36;
    for i in 0..n {
        let z = -len * 0.12 + i as f32 * len * 0.16;
        // the house round its foot, skylights, ventilator cowls
        let o = plan(Vec2::new(0.0, z), Vec2::new(beam * 0.2, len * 0.045), 1.0, 1.0, 2);
        walls(k, &o, yy, yy + 2.5, 0.0, white, Some(&paint([0.6, 0.6, 0.57])));
        stack(k, y, v(0.0, yy + 2.0, z), len * 0.0125, len * 0.0185, fh, 0.17);
        for x in [-1.0f32, 1.0] {
            for q in [-0.055f32, 0.055] { ventilator(k, v(x * beam * 0.24, yy, z + q * len), 2.7, 0.42, &buff, y.c1); }
            for (q, t) in [(-0.05f32, 0.9f32), (0.05, 0.9), (0.02, 0.55)] { rope(k, v(x * beam * 0.36, yy, z + q * len), v(x * len * 0.011, yy + 2.0 + fh * t, z + fh * t * 0.17), 0.025, 0.0, &paint([0.25, 0.25, 0.25])); }
        }
    }
    let nb = ((len / 20.0) as i32).min(9);
    for x in [-1.0f32, 1.0] {
        for i in 0..nb {
            let z = -len * 0.19 + (i as f32 + 0.5) * len * 0.47 / nb as f32;
            open_boat(k, v(x * beam * 0.46, yy + 1.5, z), 8.6, x, white);
        }
        guard(k, &[v(x * beam * 0.445, yy + 0.1, -half + len * 0.265), v(x * beam * 0.445, yy + 0.1, half - len * 0.2)], 3.4, white);
    }
    for (z, lean) in [(-half + len * 0.13, 0.12f32), (half - len * 0.125, 0.12)] {
        let foot = v(0.0, h.deck_y(z), z);
        let hh = high * 0.95 - (foot.y - d);
        let head = foot + v(0.0, hh, hh * lean);
        spar(k, &[foot, foot.lerp(head, 0.6), head], |t| 0.42 * (1.0 - 0.7 * t), 10, &buff);
        for x in [-1.0f32, 1.0] { for q in [0.0f32, 1.4, 2.8] { rope(k, v(x * h.deck_half(z) * 0.92, foot.y + 0.4, z + 1.0 + q), foot.lerp(head, 0.7), 0.03, 0.0, &paint([0.2, 0.2, 0.2])); } }
        if z < 0.0 {
            lathe(k, foot.lerp(head, 0.55) - Vec3::Z * 0.2, Vec3::Y, &[[0.0, 0.3], [0.1, 0.62], [1.1, 0.66], [1.1, 0.6], [0.15, 0.55], [0.15, 0.0]], 12, &buff);
            // hatches and derricks before the house
            cargo_hatch(k, v(0.0, h.deck_y(z + len * 0.022), z + len * 0.022), beam * 0.3, len * 0.022);
            for x in [-1.0f32, 1.0] { spar(k, &[foot + v(x * 0.8, 1.6, 0.4), foot + v(x * beam * 0.14, hh * 0.42, len * 0.045)], |t| 0.17 - 0.06 * t, 6, &buff); }
        }
    }
    // the wireless aerial from mast to mast
    let (a, b) = (v(0.0, h.deck_y(-half + len * 0.13) + high * 0.88, -half + len * 0.13 + 5.0), v(0.0, d + high * 0.9, half - len * 0.125 + 4.0));
    for x in [-0.6f32, 0.6] { rope(k, a + Vec3::X * x, b + Vec3::X * x, 0.018, 1.6, &paint(DARK)); }
    // counter stern: a docking bridge, rails right round
    h.rails(k, 0.135, 0.999, 3.2, white);
    bx(k, v(0.0, h.deck_y(half - len * 0.06) + 2.4, half - len * 0.06), v(beam * 0.7, 0.14, 1.8), white);
    for x in [-1.0f32, 1.0] { bar(k, v(x * beam * 0.2, h.deck_y(half - len * 0.06), half - len * 0.06), v(x * beam * 0.2, h.deck_y(half - len * 0.06) + 2.4, half - len * 0.06), 0.14, white); }
    guard(k, &[v(-beam * 0.35, h.deck_y(half - len * 0.06) + 2.47, half - len * 0.06 - 0.85), v(beam * 0.35, h.deck_y(half - len * 0.06) + 2.47, half - len * 0.06 - 0.85)], 1.8, white);
    ensign(k, v(0.0, h.top(1.0), half - 0.6), y.c0);
    forecastle(k, h, y, 0.06, 0.0);
}

/// A round funnel of the steam age: riveted rings, the owner's bands, a sooty top with its lip, the steam pipe.
fn stack(k: &mut Kb, y: &Yard, c: Vec3, rx: f32, rz: f32, h: f32, rake: f32) {
    let f = |a: f32, t: f32| c + v(a.sin() * rx, t * h, -a.cos() * rz + rake * t * h);
    let out = |a: f32, _: f32, _: Vec3| v(a.sin(), 0.0, -a.cos());
    let (g0, g1) = (paint(y.c0), paint(y.c1));
    let soot = paint([0.07, 0.07, 0.07]);
    let areas = [area(g0, move |p: Vec3| p.y - c.y - h * 0.56), area(g1, move |p: Vec3| p.y - c.y - h * 0.66), area(g0, move |p: Vec3| p.y - c.y - h * 0.8)];
    Skin { f: &f, out: &out, m: soot, areas: &areas, tone: Some(&|p, q| q * (0.86 + 0.2 * drift(3, p.z * 0.9 + p.y * 0.2))), uv: &side_uv }.draw(k, &steps(0.0, TAU, 28), &[0.0, 0.25, 0.5, 0.66, 0.8, 1.0]);
    for t in [0.28f32, 0.56, 0.8, 0.985] { let l: Vec<Vec3> = (0..=20).map(|i| { let a = i as f32 / 20.0 * TAU; f(a, t) }).collect(); pipe(k, &l, h * 0.006, 4, if t > 0.7 { &soot } else { &g0 }); }
    // the inside, black
    let g = |a: f32, t: f32| c + v(a.sin() * rx * 0.96, t * h, -a.cos() * rz * 0.96 + rake * t * h);
    Skin { f: &g, out: &|a, _, _| -v(a.sin(), 0.0, -a.cos()), m: gap(), areas: &[], tone: None, uv: &side_uv }.draw(k, &steps(0.0, TAU, 20), &[0.93, 1.0]);
    lid(k, &(0..20).map(|i| g(i as f32 / 20.0 * TAU, 0.93)).collect::<Vec<_>>(), true, &gap());
    let q = |t: f32| f(0.0, t) - Vec3::Z * h * 0.02;
    pipe(k, &[q(0.0), q(0.97), q(1.03)], h * 0.014, 6, &paint([0.5, 0.42, 0.26]));
    lathe(k, q(0.72), -Vec3::Z, &[[0.0, 0.0], [0.0, h * 0.02], [h * 0.05, h * 0.03], [h * 0.05, 0.0]], 8, &alloy([0.7, 0.58, 0.3]));
}

/// A cowl ventilator: a trunk turned forward into a wide mouth, red inside.
fn ventilator(k: &mut Kb, o: Vec3, h: f32, r: f32, m: &Mat, c1: [f32; 3]) {
    let l = [o, o + Vec3::Y * h * 0.62, o + v(0.0, h * 0.82, -h * 0.05), o + v(0.0, h * 0.95, -h * 0.17), o + v(0.0, h * 0.97, -h * 0.3)];
    spar(k, &l[..5], |t| r * (0.62 + 0.55 * t * t), 10, m);
    disc(k, l[4] - v(0.0, 0.0, 0.02), Vec3::X * r * 1.1, v(0.0, 1.0, 0.0) * r * 1.1, -Vec3::Z, 12, 1.0, &paint(c1.map(|c| c * 0.8)));
}

/// A hold under tarpaulin, battened down with wedges.
fn cargo_hatch(k: &mut Kb, c: Vec3, w: f32, l: f32) {
    bx(k, c + Vec3::Y * 0.5, v(w, 1.0, l), &steel([0.38, 0.33, 0.28]).layer(2));
    let canvas = Mat::new(M_PLASTER, [0.3, 0.31, 0.26]);
    bx(k, c + Vec3::Y * 1.02, v(w + 0.16, 0.2, l + 0.16), &canvas);
    for i in 0..3 { bx(k, c + v(0.0, 1.14, (i as f32 - 1.0) * l * 0.3), v(w + 0.2, 0.05, 0.12), &paint([0.3, 0.22, 0.15])); }
}

/// A flag at the stern, moving a little.
fn ensign(k: &mut Kb, o: Vec3, c: [f32; 3]) {
    let head = o + v(0.0, 4.2, 1.1);
    spar(k, &[o, head], |t| 0.06 - 0.03 * t, 5, &paint([0.8, 0.79, 0.75]));
    let p = |a: f32, b: f32| head + v((a * 7.0).sin() * 0.14 * a, -0.1 - 1.3 * b - 0.35 * a * a, 0.05 + 2.2 * a);
    for i in 0..6 {
        let (a, b) = (i as f32 / 6.0, (i + 1) as f32 / 6.0);
        for s in [1.0f32, -1.0] {
            let q = [p(a, 0.0), p(b, 0.0), p(b, 1.0), p(a, 1.0)];
            let n = (q[1] - q[0]).cross(q[2] - q[0]).normalize_or(Vec3::X) * s;
            k.quad_uv(q.map(|p| p + n * 0.002), [[0.0, 0.0]; 4], n, &Mat::new(M_PLASTER, if i == 2 || i == 3 { [0.8, 0.8, 0.77] } else { c }), [1.0; 4]);
        }
    }
}

// ------------------------------------------------------------------ steamers and motor freighters

fn freighter(k: &mut Kb, kind: &str, s: &SiteItem, h: &Hull, y: &Yard) {
    let [beam, high, len] = s.size;
    let (half, d) = (y.half, y.deck);
    let steam = kind == "steamer";
    let hz = if steam { 0.0 } else { len * 0.17 };
    let decks = if len > 90.0 { 3 } else { 2 };
    let hl = len * if steam { 0.17 } else { 0.13 };
    let room = beam * 0.76;
    let top = house(k, y, hz, room, hl, d, decks, 2.6, !steam);
    bridge(k, y, hz - hl * 0.5 + 2.6, beam * 0.98, top, room * if steam { 0.55 } else { 0.7 }, 4.6);
    let spar_m = paint(if steam { [0.56, 0.4, 0.22] } else { [0.76, 0.68, 0.46] });
    if steam {
        stack(k, y, v(0.0, top - 0.5, hz + hl * 0.2), len * 0.0125, len * 0.016, high * 0.38, 0.09);
        for x in [-1.0f32, 1.0] { for z in [-0.02f32, 0.38] { ventilator(k, v(x * room * 0.24, top, hz + hl * z), 2.4, 0.36, &spar_m, y.c1); } }
        for x in [-1.0f32, 1.0] { for z in [-0.05f32, 0.42] { rope(k, v(x * room * 0.46, top, hz + hl * z), v(0.0, top + high * 0.34, hz + hl * 0.2 + high * 0.03), 0.025, 0.0, &paint(DARK)); } }
    } else {
        casing(k, y, v(0.0, top, hz + hl * 0.3), beam * 0.2, len * 0.04, high * 0.22);
    }
    let fore = 0.119;
    h.deck_at(k, 0.0, fore, 2.4, &if steam { Mat::new(M_WOOD, [0.52, 0.42, 0.3]) } else { steel([0.32, 0.28, 0.25]).layer(2) }, if steam { 1.0 } else { 0.24 });
    step_wall(k, h, fore, 2.4, &y.white);
    let masts: &[f32] = if steam { &[-0.23, 0.33] } else { &[-0.23, -0.03, 0.33] };
    for z in masts.iter().map(|z| z * len) {
        let yy = h.deck_y(z);
        let mh = high * if steam { 0.8 } else { 0.6 };
        let foot = v(0.0, yy, z);
        if steam {
            spar(k, &[foot, foot + Vec3::Y * mh * 0.62, foot + v(0.0, mh, mh * 0.03)], |t| 0.36 * (1.0 - 0.68 * t), 10, &spar_m);
            for x in [-1.0f32, 1.0] { for q in [-1.2f32, 0.4, 2.0] { rope(k, v(x * (h.deck_half(z) - 0.2), yy + 0.4, z + q), foot + Vec3::Y * mh * 0.72, 0.028, 0.0, &paint(DARK)); } }
        } else {
            // a goal post: two legs, a bridge and a topmast
            for x in [-1.0f32, 1.0] { spar(k, &[foot + Vec3::X * x * beam * 0.2, foot + v(x * beam * 0.17, mh * 0.72, 0.0)], |t| 0.42 - 0.14 * t, 10, &spar_m); }
            bx(k, foot + Vec3::Y * mh * 0.7, v(beam * 0.4, 0.5, 0.8), &spar_m);
            spar(k, &[foot + Vec3::Y * mh * 0.7, foot + Vec3::Y * mh], |t| 0.18 - 0.1 * t, 8, &spar_m);
        }
        // the house at the foot of the mast with its winches
        bx(k, foot + Vec3::Y * 1.1, v(beam * 0.3, 2.2, 2.6), &y.white);
        for sg in [-1.0f32, 1.0] {
            let hzz = z + sg * len * 0.066;
            if (hzz - hz).abs() < hl * 0.5 + len * 0.03 { continue; }
            let yh = h.deck_y(hzz);
            if steam { cargo_hatch(k, v(0.0, yh, hzz), beam * 0.42, len * 0.075) } else { hatch(k, v(0.0, yh, hzz), beam * 0.46, len * 0.078, 1.1) }
            for x in [-1.0f32, 1.0] {
                let a = foot + v(x * if steam { 1.0 } else { beam * 0.2 }, 2.4, sg * 0.6);
                let b = v(x * beam * 0.2, yh + mh * 0.46, z + sg * len * 0.1);
                spar(k, &[a, a.lerp(b, 0.5), b], |t| 0.15 * (1.3 - (t * 2.0 - 1.0).powi(2) * 0.55), 7, &spar_m);
                let hd = foot + v(x * if steam { 0.0 } else { beam * 0.17 }, mh * 0.7, 0.0);
                rope(k, b, hd, 0.03, 0.0, &paint(DARK));
                rope(k, b, v(x * beam * 0.08, yh + 1.5, hzz), 0.025, 0.0, &paint(DARK));
                lathe(k, foot + v(x * beam * 0.09 - 0.5, 0.75, sg * 2.2), Vec3::X, &[[0.0, 0.0], [0.0, 0.42], [0.1, 0.42], [0.1, 0.22], [0.9, 0.22], [0.9, 0.42], [1.0, 0.42], [1.0, 0.0]], 10, &steel([0.2, 0.26, 0.23]));
            }
        }
    }
    for x in [-1.0f32, 1.0] {
        for i in 0..2 {
            let c = v(x * (room * 0.5 + 0.2), top + 1.45, hz + hl * (0.05 + 0.34 * i as f32));
            if steam { open_boat(k, c, 7.0, x, &y.white) } else if i == 0 { lifeboat(k, c + Vec3::X * x * 0.6, 7.0, x, &y.white) }
        }
    }
    if steam { h.ports(k, 0.86, 0.96, d * 0.66 + h.sheer[1] * 0.4, 2.4, 0.2, s.seed, &alloy([0.5, 0.42, 0.28])); }
    h.rails(k, 0.0885, fore - 0.001, 2.2, &y.rail);
    h.rails(k, fore + 0.004, 0.999, 3.0, &y.rail);
    ensign(k, v(0.0, h.top(1.0), half - 0.4), y.c1);
    forecastle(k, h, y, 0.055, 2.4);
}

// ------------------------------------------------------------------ trawlers and tugs

fn workboat(k: &mut Kb, kind: &str, s: &SiteItem, h: &Hull, y: &Yard) {
    let [beam, high, len] = s.size;
    let (half, d) = (y.half, y.deck);
    let tug = kind == "tugboat";
    let hz = if tug { -len * 0.12 } else { -len * 0.13 };
    let hl = len * 0.27;
    let w = beam * 0.56;
    let dh = 2.3;
    let decks = if len > 20.0 { 2 } else { 1 };
    // it stands on the deck where the deck is highest under it
    let yy = d;
    let top = {
        let mut a = yy;
        for i in 0..decks {
            let q = 1.0 - 0.16 * i as f32;
            let o = plan(Vec2::new(0.0, hz - hl * 0.06 * i as f32), Vec2::new(w * q * 0.5, hl * q * 0.5), w * 0.24, 0.2, 4);
            walls(k, &o, a - 0.05, a + dh, 0.0, &y.white, None);
            let e = plan(Vec2::new(0.0, hz - hl * 0.06 * i as f32), Vec2::new(w * q * 0.5 + 0.3, hl * q * 0.5 + 0.3), w * 0.26, 0.3, 4);
            walls(k, &e, a + dh - 0.06, a + dh + 0.06, 0.0, &paint(y.c1), Some(&steel([0.2, 0.3, 0.26]).layer(2)));
            lid(k, &e.iter().map(|p| v(p.x, a + dh - 0.06, p.y)).collect::<Vec<_>>(), false, &paint([0.6, 0.6, 0.58]));
            for x in [-1.0f32, 1.0] {
                let n = (hl * q / 1.9) as i32;
                for j in 0..n {
                    let z = hz - hl * 0.06 * i as f32 - hl * q * 0.3 + (j as f32 + 0.5) * hl * q * 0.75 / n as f32;
                    if j == n - 1 {
                        plate(k, v(x * (w * q * 0.5 + 0.02), a + 1.0, z), v(0.0, 0.0, -x * 0.34), Vec3::Y * 0.88, &paint(y.c0));
                    } else {
                        let c = v(x * (w * q * 0.5), a + 1.45, z);
                        disc(k, c + Vec3::X * x * 0.015, Vec3::Z * 0.24, Vec3::Y * 0.24, Vec3::X * x, 10, 1.0, &alloy([0.5, 0.48, 0.42]));
                        disc(k, c + Vec3::X * x * 0.03, Vec3::Z * 0.18, Vec3::Y * 0.18, Vec3::X * x, 8, 1.0, &lit(LAMP, j % 2 == 0));
                    }
                }
                guard(k, &[v(x * (w * q * 0.5 + 0.2), a + dh + 0.06, hz - hl * 0.2), v(x * (w * q * 0.5 + 0.2), a + dh + 0.06, hz + hl * q * 0.5)], 1.5, &y.rail);
            }
            a += dh;
        }
        a
    };
    // the wheelhouse: windows all round
    let wz = hz - hl * 0.14;
    let y2 = Yard { white: y.white, rail: y.rail, modern: y.modern, ..*y };
    small_wheelhouse(k, &y2, v(0.0, top + 0.05, wz), beam * 0.46, len * 0.13, 2.15);
    let mz = v(0.0, top + 2.4, wz + len * 0.03);
    let mh = (high - mz.y).max(1.5);
    spar(k, &[mz, mz + Vec3::Y * mh], |t| 0.11 - 0.05 * t, 8, &y.white);
    bx(k, mz + Vec3::Y * mh * 0.6, v(beam * 0.24, 0.06, 0.06), &y.white);
    for t in [0.35f32, 0.6, 0.95] { lathe(k, mz + v(0.0, mh * t, -0.2), Vec3::Y, &[[0.0, 0.0], [0.0, 0.08], [0.2, 0.08], [0.2, 0.0]], 8, &lamp([1.0, 0.98, 0.9])); }
    if y.modern {
        lathe(k, mz + v(0.0, mh * 0.25, -0.3), Vec3::Y, &[[-0.1, 0.0], [-0.1, 0.14], [0.1, 0.14], [0.1, 0.0]], 8, &y.white);
        k.obox(mz + v(0.0, mh * 0.25 + 0.17, -0.3), [v(0.9, 0.0, 0.43), Vec3::Y, v(-0.43, 0.0, 0.9)], v(0.85, 0.06, 0.06), &y.white);
    }
    for x in [-1.0f32, 1.0] { rope(k, mz + Vec3::Y * mh * 0.9, v(x * w * 0.42, top, hz + hl * 0.4), 0.015, 0.0, &paint(DARK)); }
    let fc = v(0.0, d + dh * (decks - 1) as f32, hz + hl * 0.34);
    stack(k, y, fc, len * 0.024, len * 0.032, (top - fc.y) + len * 0.05 + 1.0, 0.12);
    let black = Mat { ..rubber() };
    if tug {
        // tyres along the sides, a great roll of rope and rubber on the bow
        for i in 0..8 {
            let t = 0.29 + i as f32 * 0.085;
            for x in [-1.0f32, 1.0] {
                let q = h.p(t, 0.8);
                let (r, wd) = (0.52, 0.26);
                let nn = h.normal(t, 0.8) * v(1.0, 0.0, 1.0);
                let nn = nn.normalize() * v(x, 1.0, 1.0);
                let c = q * v(x, 1.0, 1.0) + nn * wd * 0.6;
                lathe(k, c, nn, &[[-wd * 0.4, r * 0.5], [-wd * 0.5, r * 0.75], [-wd * 0.3, r], [wd * 0.3, r], [wd * 0.5, r * 0.75], [wd * 0.4, r * 0.5], [0.0, r * 0.42], [-wd * 0.4, r * 0.5]], 14, &black);
                rope(k, c + Vec3::Y * r * 0.8, h.p(t, 2.0) * v(x, 1.0, 1.0), 0.025, 0.0, &paint(DARK));
            }
        }
        let bow: Vec<Vec3> = (-9..=9).map(|i| { let q = i as f32 / 9.0; let t = 0.13 * q * q + 0.0005; let p = h.p(t, 1.0) + Vec3::Y * 0.35; let n = h.normal(t.max(0.004), 0.98); v(p.x * q.signum(), p.y, p.z) + v(n.x * q.signum(), 0.0, n.z) * 0.26 }).collect();
        spar(k, &bow, |t| 0.4 * (1.0 - (t * 2.0 - 1.0).abs().powi(8) * 0.75), 10, &black);
        h.wale(k, 0.1, 1.0, 0.97, 0.0, 0.34, 0.26, 30, &black);
        // the towing gear: winch, H bitts, the wire
        let c = v(0.0, d, len * 0.13);
        lathe(k, c + v(-1.1, 0.95, 0.0), Vec3::X, &[[0.0, 0.0], [0.0, 0.85], [0.12, 0.85], [0.12, 0.5], [2.1, 0.5], [2.1, 0.85], [2.22, 0.85], [2.22, 0.0]], 16, &steel([0.62, 0.48, 0.12]));
        for x in [-1.35f32, 1.35] { bx(k, c + v(x, 0.55, 0.0), v(0.3, 1.1, 1.3), &steel([0.25, 0.32, 0.3])); }
        for x in [-0.6f32, 0.6] { drum(k, v(x, h.deck_y(len * 0.24), len * 0.24), v(x, h.deck_y(len * 0.24) + 1.2, len * 0.24), 0.17, 0.17, 10, &paint([0.12, 0.12, 0.12])); }
        drum(k, v(-1.0, h.deck_y(len * 0.24) + 0.85, len * 0.24), v(1.0, h.deck_y(len * 0.24) + 0.85, len * 0.24), 0.14, 0.14, 10, &paint([0.12, 0.12, 0.12]));
    } else {
        // the gallows at the stern, net drum, ropes, boxes of fish, a small derrick
        let g = paint(sea([0.7, 0.45, 0.1]));
        let zg = half - len * 0.09;
        let yg = h.deck_y(zg);
        for x in [-1.0f32, 1.0] { pipe(k, &[v(x * beam * 0.34, yg, zg), v(x * beam * 0.27, high * 0.55, zg + 0.1), v(x * beam * 0.18, high * 0.62, zg + 0.15)], len * 0.0065 + 0.02, 8, &g); }
        pipe(k, &[v(-beam * 0.18, high * 0.62, zg + 0.15), v(beam * 0.18, high * 0.62, zg + 0.15)], len * 0.0065 + 0.02, 8, &g);
        for x in [-0.16f32, 0.16] { lathe(k, v(beam * x - 0.08, high * 0.57, zg + 0.15), Vec3::X, &[[0.0, 0.0], [0.0, 0.2], [0.16, 0.2], [0.16, 0.0]], 10, &alloy([0.4, 0.4, 0.4])); }
        let c = v(0.0, h.deck_y(len * 0.24) + 0.95, len * 0.24);
        let net = Mat::new(M_PLASTER, [0.1, 0.3, 0.27]);
        lathe(k, c - Vec3::X * beam * 0.24, Vec3::X, &[[0.0, 0.0], [0.0, 0.85], [0.08, 0.85], [0.08, 0.3]], 14, &g);
        lathe(k, c + Vec3::X * beam * 0.24, -Vec3::X, &[[0.0, 0.0], [0.0, 0.85], [0.08, 0.85], [0.08, 0.3]], 14, &g);
        let p: Vec<[f32; 2]> = (0..=10).map(|i| { let t = i as f32 / 10.0; [0.09 + t * (beam * 0.48 - 0.18), 0.52 + 0.13 * drift(s.seed, i as f32 * 1.3) + 0.08 * (t * PI).sin()] }).collect();
        lathe(k, c - Vec3::X * beam * 0.24, Vec3::X, &p, 14, &net);
        for x in [-1.0f32, 1.0] { bx(k, c + v(x * beam * 0.26, -0.45, 0.0), v(0.14, 1.0, 0.6), &g); }
        for i in 0..5 { let a = noise(s.seed, i + 900); bx(k, v((a - 0.5) * beam * 0.5, d + 0.18 + 0.32 * (i % 2) as f32, len * 0.08 + (i / 2) as f32 * 0.75), v(0.8, 0.3, 0.5), &paint([[0.65, 0.35, 0.1], [0.2, 0.35, 0.5]][(i % 2) as usize])); }
        let a = v(0.0, top, hz + hl * 0.42);
        spar(k, &[a, a + v(0.0, 2.6, len * 0.18)], |t| 0.09 - 0.03 * t, 7, &g);
        rope(k, a + v(0.0, 2.6, len * 0.18), mz + Vec3::Y * mh * 0.7, 0.02, 0.0, &paint(DARK));
        for x in [-1.0f32, 1.0] {
            // boards that spread the net, hung at the quarters, and floats
            k.obox(v(x * (beam * 0.36), yg + 1.5, zg - 0.6), [Vec3::X, Vec3::Y, Vec3::Z], v(0.05, 0.55, 0.85), &steel([0.35, 0.2, 0.14]));
        }
        h.wale(k, 0.05, 0.99, 0.985, 0.0, 0.16, 0.08, 28, &paint(y.c1));
    }
    // life rings and a raft canister
    for x in [-1.0f32, 1.0] {
        let c = v(x * (beam * 0.23 + 0.06), top + 0.75, wz + 0.2);
        let l: Vec<Vec3> = (0..=12).map(|i| { let a = i as f32 / 12.0 * TAU; c + v(0.0, a.sin() * 0.3, a.cos() * 0.3) }).collect();
        pipe(k, &l, 0.07, 6, &gloss([0.8, 0.27, 0.06]));
        drum(k, v(x * w * 0.22, top + 0.4, hz + hl * 0.3), v(x * w * 0.22, top + 0.4, hz + hl * 0.3 + 1.2), 0.3, 0.3, 12, &gloss([0.86, 0.86, 0.84]));
    }
    forecastle(k, h, y, 0.13, 0.0);
}

/// A small wheelhouse with big panes under a visor.
fn small_wheelhouse(k: &mut Kb, y: &Yard, c: Vec3, w: f32, l: f32, h: f32) {
    let o = plan(Vec2::new(c.x, c.z), Vec2::new(w * 0.5, l * 0.5), w * 0.2, 0.12, 2);
    walls(k, &o, c.y, c.y + h, 0.0, &y.white, None);
    let n = o.len();
    for i in 0..n {
        let (a, b) = (o[i], o[(i + 1) % n]);
        let (e, q) = ((b - a).normalize_or_zero(), a.distance(b));
        if q < 0.35 { continue; }
        let nn = Vec2::new(e.y, -e.x);
        let nn = if nn.dot(a - Vec2::new(c.x, c.z)) < 0.0 { -nn } else { nn };
        let m = (q / 0.95).round().max(1.0) as i32;
        for j in 0..m {
            let p = a + e * q * (j as f32 + 0.5) / m as f32;
            disc(k, v(p.x + nn.x * 0.02, c.y + h * 0.66, p.y + nn.y * 0.02), v(e.x, 0.0, e.y) * (q / m as f32 * 0.5 - 0.06), Vec3::Y * h * 0.21, v(nn.x, 0.0, nn.y), 8, 0.35, &pane());
        }
    }
    let r = plan(Vec2::new(c.x, c.z - 0.1), Vec2::new(w * 0.5 + 0.3, l * 0.5 + 0.35), w * 0.22, 0.2, 2);
    walls(k, &r, c.y + h, c.y + h + 0.16, 0.0, &paint(y.c1), Some(&y.white));
    lid(k, &r.iter().map(|p| v(p.x, c.y + h, p.y)).collect::<Vec<_>>(), false, &paint([0.6, 0.6, 0.58]));
    for x in [-1.0f32, 1.0] {
        bx(k, v(x * (w * 0.5 + 0.1), c.y + h + 0.32, c.z - l * 0.2), v(0.16, 0.2, 0.22), &lamp(if x < 0.0 { [1.0, 0.08, 0.04] } else { [0.05, 0.9, 0.35] }));
        lathe(k, v(x * w * 0.3, c.y + h + 0.4, c.z - l * 0.4), -Vec3::Z, &[[-0.2, 0.0], [-0.15, 0.13], [0.1, 0.17], [0.1, 0.0]], 10, &alloy([0.6, 0.6, 0.6]));
    }
}
