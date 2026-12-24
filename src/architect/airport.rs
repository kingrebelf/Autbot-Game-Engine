//! Airports, from a grass field with biplanes to a spaceport, laid out by the rules real ones follow.
//!
//! Across the runway (the frame's `v`): strip, parallel taxiway, apron lane, stands, terminal, kerbside road, car parks.
//! The distances between them are the standard separations for the largest aircraft the airport takes. Along it (`u`):
//! general aviation and hangars, the terminal in the middle, cargo at the other end. Runway length grows with the
//! height above the sea (7% every 300 m), and the numbers painted on the runway are its compass heading.

use super::geom::r2;
use super::settlement::SettlementPlan;
use super::sites::{compass, livery, yaw_facing, Frame, Runway, SiteOptions, Stand, Taxiway, Yard};
use super::rules::RuleSet;
use super::terrain::Ground;
use glam::Vec2;

pub const SIZES: [&str; 5] = ["field", "airstrip", "regional", "international", "spaceport"];

/// The measures of an airport of a size at a technology level.
#[derive(Clone, Debug)]
pub struct Shape {
    pub size: String,
    /// Runway length at sea level and width.
    pub runway: [f32; 2],
    pub runways: u32,
    pub paved: bool,
    /// Runway centre to parallel taxiway to apron lane, metres.
    pub taxi_t: f32,
    pub lane_t: f32,
    /// Aircraft class at the terminal and how many stands.
    pub class: &'static str,
    pub gates: u32,
    pub piers: u32,
    /// Half width of the graded strip and the safety area past the runway's ends.
    pub strip: f32,
    pub resa: f32,
}

/// The size an airport for `people` would have.
pub fn size_for(tech: f32, people: u32) -> &'static str {
    use super::epoch::has;
    match people {
        _ if !has(tech, "paved_runway") => "field",
        0..=12_000 => "airstrip",
        12_001..=400_000 => "regional",
        _ => "international",
    }
}

pub fn shape(tech: f32, size: &str, people: u32) -> Shape {
    let has = |c: &str| super::epoch::has(tech, c);
    let jet = has("jet");
    let s = |size: &str, len: f32, w: f32, paved, taxi: f32, lane: f32, class, gates, piers, strip, resa| Shape { size: size.into(), runway: [len, w], runways: 1, paved, taxi_t: taxi, lane_t: lane, class, gates, piers, strip, resa };
    match size {
        "field" => s("field", 760.0, 60.0, false, 90.0, 90.0, "light", 4, 0, 75.0, 60.0),
        "airstrip" => s("airstrip", if has("paved_runway") { 1000.0 } else { 800.0 }, 23.0, has("paved_runway"), 87.0, 125.0, "light", 8, 0, 45.0, 90.0),
        "international" | "spaceport" => {
            let mut a = if jet { s(size, 3200.0, 45.0, true, 182.0, 262.0, "wide", 0, (people / 900_000 + 2).clamp(2, 4), 140.0, 240.0) } else { s(size, 2100.0, 45.0, true, 150.0, 200.0, "narrow", 12, 0, 120.0, 120.0) };
            a.runways = if people > 1_200_000 && jet { 2 } else { 1 };
            if size == "spaceport" {
                a.runway = [4400.0, 60.0];
                a.runways = 1;
            }
            a
        }
        _ => {
            let gates = (people / 45_000 + 3).clamp(3, 9);
            if jet { s("regional", 2200.0, 45.0, true, 168.0, 212.0, "narrow", gates, 0, 140.0, 240.0) } else { s("regional", 1500.0, 45.0, true, 120.0, 165.0, "commuter", gates, 0, 75.0, 90.0) }
        }
    }
}

/// Runway length with the correction for the height of the place.
pub fn runway_length(base: f32, above_sea_m: f32) -> f32 {
    ((base * (1.0 + 0.07 * above_sea_m.max(0.0) / 300.0)) / 10.0).round() * 10.0
}

/// The aircraft of a class in service at a technology level: the kit's model and its span, height and length.
pub fn aircraft(tech: f32, class: &str) -> (&'static str, [f32; 3]) {
    let has = |c: &str| super::epoch::has(tech, c);
    let old = !has("instrument_landing");
    match class {
        "light" => if tech < 6.45 { ("biplane", [9.8, 3.1, 7.6]) } else { ("light", [11.0, 2.7, 8.3]) },
        "commuter" => if tech < 6.35 { ("trimotor", [23.7, 3.9, 15.2]) } else if old || !has("jet") { ("airliner2", [29.0, 5.2, 19.7]) } else { ("turboprop", [27.1, 7.7, 27.2]) },
        "narrow" => if has("jet") { ("narrow", [35.8, 11.8, 39.5]) } else { ("airliner4", [37.5, 8.8, 33.0]) },
        "wide" => if has("jet") { ("wide", [60.3, 16.7, 63.7]) } else { ("airliner4", [37.5, 8.8, 33.0]) },
        "cargo" => if has("jet") { ("freighter", [60.3, 16.7, 63.7]) } else { ("airliner2", [29.0, 5.2, 19.7]) },
        "helicopter" => ("helicopter", [11.0, 3.6, 13.0]),
        "evtol" => ("evtol", [13.0, 3.4, 9.5]),
        "space" => ("spaceplane", [23.8, 14.0, 37.0]),
        _ => ("light", [11.0, 2.7, 8.3]),
    }
}

/// Ground the site covers, for finding a place: along and across the runway, from the runway's centre.
pub fn extent(sh: &Shape, elevation: f32) -> ([f32; 2], [f32; 2]) {
    let l = runway_length(sh.runway[0], elevation) * 0.5 + 60.0 + sh.resa;
    let deep = match sh.size.as_str() {
        "field" => 190.0,
        "airstrip" => 260.0,
        "regional" => sh.lane_t + 330.0,
        _ if sh.piers > 0 => sh.lane_t + 760.0,
        _ => sh.lane_t + 380.0,
    };
    let near = -sh.strip.max(40.0) - 20.0 - if sh.runways > 1 { 400.0 } else { 0.0 };
    ([-l, l], [near, deep])
}

/// Plan an airport whose first runway is centred on `o` and runs along `dir`; the terminal lies on the side `v_side`.
pub fn plan(land: &dyn Ground, rs: &RuleSet, opt: &SiteOptions, o: Vec2, dir: Vec2, v_side: f32) -> SettlementPlan {
    let size = if opt.size.is_empty() { size_for(rs.technology, opt.population) } else { opt.size.as_str() };
    let sh = shape(rs.technology, size, opt.population);
    let mut y = Yard::new(land, rs, opt, "airport", Frame::new(o, dir, v_side));
    let above = land.height(o.x, o.y) - land.water_level();
    let len = runway_length(sh.runway[0], above);
    let half = len * 0.5;
    let (se, te) = extent(&sh, above);
    ground(&mut y, se, te);
    y.fac.size = sh.size.clone();
    let kind = if matches!(sh.size.as_str(), "field" | "airstrip") { "airstrip" } else { "airport" };
    y.fac.name = y.name(kind, "airport");
    if sh.size == "spaceport" && !y.fac.name.lore {
        y.fac.name.name = y.fac.name.name.replace("Airport", "Spaceport").replace("Aerospace Port", "Spaceport");
    }
    y.fac.circuit = if v_side > 0.0 { "left" } else { "right" }.into();
    let n_air = match sh.size.as_str() { "field" | "airstrip" => 1, "regional" => 3, _ => 9 };
    y.fac.operators = super::names::several("airline", n_air, opt.seed, &y.place());

    runway(&mut y, &sh, half, 0.0, 0);
    if sh.runways > 1 {
        runway(&mut y, &sh, half, -400.0, 1);
    }
    let links = taxiways(&mut y, &sh, half);
    match sh.size.as_str() {
        "field" => club(&mut y, &sh, half),
        "airstrip" => strip_field(&mut y, &sh, half),
        _ => terminal_area(&mut y, &sh, half, &links),
    }
    if sh.size == "spaceport" {
        launch_area(&mut y, half);
    }
    aids(&mut y, &sh, half);
    // the approach path must stay open: circles along both extended centrelines
    let c = y.f.at(0.0, 0.0);
    y.fac.keep_clear.push([r2(c.x), r2(c.y), r2(half + 150.0)]);
    let out = match sh.size.as_str() { "field" => 500.0, "airstrip" => 900.0, "regional" => 2400.0, _ => 3600.0 };
    for e in [-1.0f32, 1.0] {
        let mut d = 200.0;
        while d < out {
            let p = y.f.at(e * (half + d), 0.0);
            y.fac.keep_clear.push([r2(p.x), r2(p.y), r2(90.0 + d * 0.12)]);
            d += 130.0 + d * 0.17;
        }
    }
    y.fac.noise = match sh.size.as_str() { "field" => 0.2, "airstrip" => 0.3, "regional" => 0.7, _ => 1.0 };
    y.fac.noise_m = match sh.size.as_str() { "field" => 400.0, "airstrip" => 900.0, "regional" => 3500.0, _ => 7000.0 };
    y.finish()
}

/// One big level surface: even along the runway (at most 0.8%), level across.
fn ground(y: &mut Yard, s: [f32; 2], t: [f32; 2]) {
    let m = (s[0] + s[1]) * 0.5;
    let wl = y.land.water_level() + 1.5;
    let ((a, da), (b, db)) = (y.level([s[0], m], t, wl), y.level([m, s[1]], t, wl));
    let len = s[1] - s[0];
    let grade = ((b - a) / (len * 0.5)).clamp(-0.008, 0.008);
    let mid = (a + b) * 0.5;
    let worst = da.max(db);
    y.pad(s, t, [r2(mid - grade * len * 0.5), r2(mid + grade * len * 0.5)], (worst * 3.0).clamp(20.0, 220.0), true);
    y.fac.elevation_m = r2(mid);
    y.fac.notes.push(format!("Levelled {:.0} x {:.0} m of ground; the deepest cut or fill is {:.0} m.", len, t[1] - t[0], worst));
}

fn runway(y: &mut Yard, sh: &Shape, half: f32, t: f32, k: usize) {
    let [_, w] = sh.runway;
    let f = y.f;
    let (a, b) = (f.at(-half, t), f.at(half, t));
    let heading = compass(f.u);
    let num = |h: f32| match (h / 10.0).round() as i32 % 36 { 0 => 36, n => n };
    let side = if sh.runways > 1 {
        // left and right as the pilot sees them: the other runway lies towards -v from this one
        let left_is_v = f.u.perp_dot(f.v) < 0.0;
        let i = (k == 0) == left_is_v;
        if i { ["L", "R"] } else { ["R", "L"] }
    } else {
        ["", ""]
    };
    let ident = [format!("{:02}{}", num(heading), side[0]), format!("{:02}{}", num((heading + 180.0) % 360.0), side[1])];
    let old = !y.has("instrument_landing");
    let surface = if !sh.paved { "grass" } else if y.has("asphalt") { "asphalt" } else { "gravel" };
    let paved = sh.paved;
    if paved {
        // shoulders and blast pads, then the runway
        y.pave("runway", "shoulder", [-half - 70.0, half + 70.0], [t - w * 0.5 - 7.5, t + w * 0.5 + 7.5], 1);
        y.pave("runway", surface, [-half - 60.0, half + 60.0], [t - w * 0.5, t + w * 0.5], 2);
        let m = "white";
        let e = w * 0.5 - 0.9;
        if w > 25.0 {
            for q in [-e, e] {
                y.line((-half, t + q), (half, t + q), 0.9, m);
            }
        }
        for (i, sgn) in [(0, -1.0f32), (1, 1.0)] {
            let at = |d: f32| sgn * (half - d);
            let look = f.dir(-sgn, 0.0);
            // threshold bars, number, letter
            let bars = if w >= 45.0 { 6 } else if w >= 30.0 { 4 } else { 3 };
            if w > 25.0 {
                for j in 0..bars {
                    for q in [-1.0f32, 1.0] {
                        let x = q * (2.7 + j as f32 * 3.6 * (w / 45.0));
                        y.line((at(6.0), t + x), (at(36.0), t + x), 1.8 * (w / 45.0), m);
                    }
                }
            }
            let (digits, letter) = ident[i].split_at(2);
            let (digits, letter) = (digits.trim_start_matches(if y.rs.region == "north_america" { '0' } else { '-' }).to_string(), letter.to_string());
            let h = if w > 25.0 { 12.0 } else { 7.0 };
            let first = if w > 25.0 { 48.0 } else { 12.0 };
            y.text((at(first), t), look, h, m, &digits);
            let mut from = first + h + 12.0;
            if !letter.is_empty() {
                y.text((at(from), t), look, h, m, &letter);
                from += h + 12.0;
            }
            // displaced start of the centre line; aiming point and touchdown zone
            y.dashes((at(from), t), (0.0, t), 0.6, m, 30.0, 20.0);
            if w >= 45.0 {
                for q in [-1.0f32, 1.0] {
                    y.line((at(400.0), t + q * 11.0), (at(450.0), t + q * 11.0), 6.0, m);
                    for (d, n) in [(150.0, 3), (300.0, 2), (600.0, 1), (750.0, 1)] {
                        for j in 0..n {
                            let x = q * (9.0 + j as f32 * 3.0);
                            y.line((at(d), t + x), (at(d + 22.5), t + x), 1.8, m);
                        }
                    }
                }
            }
            // chevrons on the blast pad
            for j in 0..3 {
                let d = -12.0 - j as f32 * 16.0;
                for q in [-1.0f32, 1.0] {
                    y.line((at(d), t), (at(d - 14.0), t + q * w * 0.4), 0.9, "yellow");
                }
            }
        }
    } else {
        // a mown strip with white corner boards
        for sgn in [-1.0f32, 1.0] {
            for q in [-1.0f32, 1.0] {
                y.line((sgn * half, t + q * w * 0.5), (sgn * (half - 9.0), t + q * w * 0.5), 1.0, "white");
                y.line((sgn * half, t + q * w * 0.5), (sgn * half, t + q * (w * 0.5 - 5.0)), 1.0, "white");
            }
        }
    }
    // lights: white along the edges, green where a landing begins, red at the far end
    let lights = paved && y.has("electricity") && y.rs.technology >= 6.4;
    if lights {
        let n = (half * 2.0 / 60.0) as i32;
        for i in 0..=n {
            let s = -half + i as f32 * 60.0;
            let last = half - s.abs() < 600.0 && w >= 45.0;
            for q in [-1.0f32, 1.0] {
                y.dot((s, t + q * (w * 0.5 + 1.5)), 0.35, if last { "amber" } else { "white" });
            }
        }
        for sgn in [-1.0f32, 1.0] {
            let n = (w / 3.5) as i32;
            for j in 0..=n {
                let q = -w * 0.5 + w * j as f32 / n as f32;
                y.dot((sgn * (half + 1.5), t + q), 0.3, if j % 2 == 0 { "green" } else { "red" });
            }
        }
    }
    let (ya, yb) = (y.h(a), y.h(b));
    let aids = if !paved { "none" } else if old { "visual" } else if w >= 45.0 { "ils" } else { "papi" };
    y.fac.runways.push(Runway { id: format!("{}/{}", ident[0], ident[1]), ident, a: [r2(a.x), r2(ya), r2(a.y)], b: [r2(b.x), r2(yb), r2(b.y)], heading_deg: r2(heading), length_m: r2(half * 2.0), width_m: w, surface: surface.into(), aids: aids.into(), lights });
}

/// The parallel taxiway with its links to the runway; returns where along the runway the links are.
fn taxiways(y: &mut Yard, sh: &Shape, half: f32) -> Vec<f32> {
    let small = matches!(sh.size.as_str(), "field" | "airstrip");
    let w = if small { 10.5 } else if sh.class == "wide" { 23.0 } else { 15.0 };
    let t = sh.taxi_t;
    // links at both ends and between them; short airfields only reach the apron and turn on the runway
    let e = half - w * 0.6;
    let links: Vec<f32> = if small { vec![0.0] } else { let n = (half * 2.0 / 620.0).round().max(2.0) as i32; (0..=n).map(|i| -e + 2.0 * e * i as f32 / n as f32).collect() };
    let paved = sh.paved;
    let surface = if y.has("asphalt") { "asphalt" } else { "gravel" };
    let f = y.f;
    let far = if sh.runways > 1 { -400.0 } else { 0.0 };
    if paved && !small {
        y.strip("taxiway", "shoulder", (-half, t), (half, t), w + 14.0, 1);
        y.strip("taxiway", surface, (-half, t), (half, t), w, 3);
        y.line((-half, t), (half, t), 0.15, "yellow");
        for q in [-1.0, 1.0] {
            y.dot_run((-half, t + q * (w * 0.5 + 1.0)), (half, t + q * (w * 0.5 + 1.0)), 60.0, "blue");
        }
    }
    let mut a = vec![];
    for (i, s) in links.iter().enumerate() {
        a.push(f.at(*s, t).into());
        if !paved {
            continue;
        }
        let rw = sh.runway[1] * 0.5;
        y.strip("taxiway", surface, (*s, rw - 1.0), (*s, t), w, 3);
        for q in [-1.0f32, 1.0] {
            y.fillet("taxiway", surface, (*s + q * w * 0.5, rw - 0.5), q * 24.0, 24.0, 3);
            if !small {
                y.fillet("taxiway", surface, (*s + q * w * 0.5, t - w * 0.5 + 0.5), q * 24.0, -24.0, 3);
            }
        }
        y.line((*s, 0.0), (*s, t), 0.15, "yellow");
        // where aircraft wait: two solid lines, two dashed ones towards the runway
        let hold = if small { 40.0 } else { 90.0f32.min(t - 25.0) };
        for (j, q) in [0.0f32, 0.3, 0.6, 0.9].iter().enumerate() {
            if j < 2 { y.dashes((*s - w * 0.5, hold - q), (*s + w * 0.5, hold - q), 0.15, "yellow", 0.9, 0.9) } else { y.line((*s - w * 0.5, hold + q), (*s + w * 0.5, hold + q), 0.15, "yellow") }
        }
        if far < 0.0 {
            y.strip("taxiway", surface, (*s, -rw + 1.0), (*s, far + rw - 1.0), w, 3);
            y.line((*s, 0.0), (*s, far), 0.15, "yellow");
        }
        let id = format!("A{}", i + 1);
        if !small {
            let o = y.put("taxi_sign", (*s + w * 0.5 + 9.0, hold), f.dir(0.0, 1.0), [2.6, 1.1, 0.3]);
            o.text = id.clone();
        }
        let mut pts: Vec<[f32; 2]> = vec![f.at(*s, 0.0).into(), f.at(*s, t).into()];
        if far < 0.0 {
            pts.insert(0, f.at(*s, far).into());
        }
        y.fac.taxiways.push(Taxiway { id, width_m: w, points: pts });
    }
    if links.len() > 1 {
        y.fac.taxiways.push(Taxiway { id: "A".into(), width_m: w, points: a });
    }
    // the runways themselves are part of the way for aircraft that turn on them
    for (i, t) in if sh.runways > 1 { vec![0.0, far] } else { vec![0.0] }.into_iter().enumerate() {
        let mut pts: Vec<[f32; 2]> = vec![f.at(-half, t).into()];
        pts.extend(links.iter().map(|s| -> [f32; 2] { f.at(*s, t).into() }));
        pts.push(f.at(half, t).into());
        y.fac.taxiways.push(Taxiway { id: format!("runway {}", i + 1), width_m: sh.runway[1], points: pts });
    }
    links
}

/// Put a parked aircraft on the last stand.
fn park(y: &mut Yard, class: &str, at: (f32, f32), nose: Vec2, operator: usize) {
    let (model, size) = aircraft(y.rs.technology, class);
    let ops = y.fac.operators.clone();
    let n = &ops[operator % ops.len().max(1)];
    let (text, colors) = (n.name.clone(), livery(n));
    let o = y.put(&format!("aircraft:{model}"), at, nose, size);
    o.text = text;
    o.colors = colors;
    o.mobile = true;
}

#[allow(clippy::too_many_arguments)]
fn stand(y: &mut Yard, id: String, class: &str, at: (f32, f32), nose: Vec2, lead: &[(f32, f32)], gate: bool, bridge: bool, paint: bool) {
    let (_, size) = aircraft(y.rs.technology, class);
    let p = y.f.at(at.0, at.1);
    let h = y.h(p);
    let lead_in: Vec<[f32; 2]> = lead.iter().map(|q| y.f.at(q.0, q.1).into()).collect();
    if paint {
        for w in lead.iter().copied().chain([at]).collect::<Vec<_>>().windows(2) {
            y.line(w[0], w[1], 0.15, "yellow");
        }
        // the stop bar and the number under the nose
        let tip = p + nose * size[2] * 0.42;
        let l = y.f.local(tip);
        let side = Vec2::new(-nose.y, nose.x);
        let (q0, q1) = (y.f.local(tip + side * 2.5), y.f.local(tip - side * 2.5));
        y.line((q0.x, q0.y), (q1.x, q1.y), 0.3, "yellow");
        y.text((l.x, l.y), nose, 2.0, "yellow", &id);
        // keep-clear box
        let (a, b) = (size[0] * 0.5 + 3.0, size[2] * 0.5 + 3.0);
        let c = [(-a, -b), (-a, b), (a, b), (a, -b)].map(|(x, z)| { let q = y.f.local(p + side * x + nose * z); (q.x, q.y) });
        for i in 0..3 {
            y.line(c[i], c[i + 1], 0.2, "red");
        }
    }
    let operator = y.fac.operators.get(y.fac.stands.len() % y.fac.operators.len().max(1)).map_or(String::new(), |n| n.name.clone());
    y.fac.stands.push(Stand { gate: if gate { id.clone() } else { String::new() }, id, pos: [r2(p.x), r2(h), r2(p.y)], yaw_deg: yaw_facing(nose), span_m: size[0], class: class.into(), jet_bridge: bridge, lead_in, operator });
}

/// Hangars in a row, their doors to the apron. Returns how far along the row they reach.
fn hangars(y: &mut Yard, from: f32, dir: f32, t: f32, n: u32, w: f32, d: f32) -> f32 {
    let mut s = from;
    for _ in 0..n {
        let c = s + dir * w * 0.5;
        if let Some(i) = y.building("hangar", (c, t + d * 0.5), y.f.dir(0.0, -1.0), w, d, 1) {
            let b = &mut y.plan.buildings[i];
            // (the rule's hangar is for airliners; a small one is lower)
            b.floor_height_m = (w * 0.32).clamp(5.5, 22.0);
            b.height_m = b.floor_height_m + 1.0;
        }
        s += dir * (w + 12.0);
    }
    s
}

/// A flying field of the first decades: a mown square, a clubhouse, sheds, a windsock and a white circle.
fn club(y: &mut Yard, sh: &Shape, half: f32) {
    let f = y.f;
    let t = sh.taxi_t;
    for i in 0..20 {
        let a = i as f32 / 20.0 * std::f32::consts::TAU;
        let b = (i + 1) as f32 / 20.0 * std::f32::consts::TAU;
        y.line((a.cos() * 15.0, 48.0 + a.sin() * 15.0), (b.cos() * 15.0, 48.0 + b.sin() * 15.0), 1.4, "white");
    }
    y.pave("apron", "gravel", [-90.0, 70.0], [t + 6.0, t + 34.0], 2);
    hangars(y, -28.0, -1.0, t + 36.0, 3, 18.0, 16.0);
    let i = y.building("airport_terminal", (8.0, t + 44.0), f.dir(0.0, 1.0), 26.0, 11.0, 1);
    let n = y.fac.name.clone();
    y.title(i, &n);
    for i in 0..sh.gates {
        let s = 24.0 - i as f32 * 26.0;
        stand(y, format!("{}", i + 1), "light", (s, t + 18.0), f.dir(0.0, -1.0), &[(0.0, t)], false, false, false);
        if i != 1 {
            park(y, "light", (s, t + 18.0), f.dir(0.0, -1.0), 0);
        }
    }
    y.put("fuel_pump", (40.0, t + 30.0), f.dir(0.0, -1.0), [1.0, 2.2, 0.8]);
    y.put("barrels", (43.0, t + 32.0), f.dir(0.0, -1.0), [2.6, 1.8, 1.8]);
    let e = extent(sh, 0.0).1[1];
    let class = y.class("service");
    y.road(&class, &[(8.0, t + 56.0), (8.0, e)], "exit");
    y.pave("parking", "gravel", [18.0, 60.0], [t + 54.0, t + 78.0], 2);
    y.gate("road", (8.0, e), f.dir(0.0, 1.0), "passengers", 2.0, 90.0);
    y.fac.passengers_per_day = 30.0;
    y.fac.flights_per_day = 18.0;
    y.fac.freight_t_per_day = 0.5;
    let _ = half;
}

/// A small paved airfield: light aircraft on tie-downs, a few hangars, a small terminal, one road in.
fn strip_field(y: &mut Yard, sh: &Shape, _half: f32) {
    let f = y.f;
    let lane = sh.lane_t;
    let surface = if y.has("asphalt") { "asphalt" } else { "gravel" };
    let a = if sh.gates > 6 { 95.0 } else { 70.0 };
    y.strip("taxiway", surface, (0.0, sh.taxi_t - 1.0), (0.0, lane), 10.5, 3);
    y.line((0.0, sh.taxi_t), (0.0, lane), 0.15, "yellow");
    y.pave("apron", surface, [-a - 45.0, a], [lane - 9.0, lane + 48.0], 2);
    y.line((-a - 35.0, lane), (a - 8.0, lane), 0.15, "yellow");
    let mut pts: Vec<f32> = vec![0.0];
    let n = sh.gates;
    for i in 0..n {
        let s = -a + 14.0 + i as f32 * (a * 2.0 - 28.0) / (n - 1) as f32;
        pts.push(s);
        let commuter = i == n / 2;
        let class = if commuter { "commuter" } else { "light" };
        let deep = if commuter { 26.0 } else { 18.0 };
        if commuter && y.rs.population.default > 0 {
            continue; // the middle stays free for the scheduled flight, below
        }
        stand(y, format!("{}", i + 1), class, (s, lane + deep), f.dir(0.0, -1.0), &[(s, lane)], false, false, true);
        if y.rng.chance(0.75) {
            park(y, class, (s, lane + deep), f.dir(0.0, -1.0), 0);
        }
    }
    pts.push(-a - 35.0);
    pts.sort_by(|a, b| a.total_cmp(b));
    let line: Vec<[f32; 2]> = pts.iter().map(|s| f.at(*s, lane).into()).collect();
    y.fac.taxiways.push(Taxiway { id: "apron".into(), width_m: 10.5, points: line });
    y.fac.taxiways.push(Taxiway { id: "B".into(), width_m: 10.5, points: vec![f.at(0.0, sh.taxi_t).into(), f.at(0.0, lane).into()] });
    let t = lane + 52.0;
    hangars(y, -34.0, -1.0, t, 4, 17.0, 16.0);
    let i = y.building("airport_terminal", (4.0, t + 8.0), f.dir(0.0, 1.0), 30.0, 13.0, 1);
    let n = y.fac.name.clone();
    y.title(i, &n);
    if y.has("instrument_landing") {
        y.building("control_tower", (-22.0, t + 7.0), f.dir(0.0, 1.0), 6.5, 6.5, 4);
        let p = f.at(-22.0, t + 7.0);
        y.fac.tower = Some([r2(p.x), r2(y.h(p) + 16.0), r2(p.y)]);
    }
    y.put("fuel_pump", (30.0, t - 6.0), f.dir(0.0, -1.0), [1.2, 2.2, 0.9]);
    y.put("tank", (52.0, t + 12.0), f.dir(0.0, -1.0), [5.0, 4.2, 5.0]);
    let e = extent(sh, 0.0).1[1];
    let class = y.class("service");
    y.road(&class, &[(4.0, t + 22.0), (4.0, e)], "exit");
    y.pave("parking", surface, [14.0, 62.0], [t + 20.0, t + 52.0], 2);
    bays(y, [14.0, 62.0], [t + 20.0, t + 52.0]);
    y.gate("road", (4.0, e), f.dir(0.0, 1.0), "passengers", 6.0, 220.0);
    let (se, te) = extent(sh, y.fac.elevation_m - y.land.water_level());
    y.fence(se, [te[0] + 4.0, te[1] - 6.0], &[(4.0, 14.0)]);
    y.fac.passengers_per_day = 120.0;
    y.fac.flights_per_day = 44.0;
    y.fac.freight_t_per_day = 2.0;
}

/// Painted parking bays in rows with aisles between.
pub(super) fn bays(y: &mut Yard, s: [f32; 2], t: [f32; 2]) {
    let mut r = t[0] + 0.6;
    while r + 5.0 <= t[1] {
        let n = ((s[1] - s[0] - 1.0) / 2.6) as i32;
        for i in 0..=n {
            let x = s[0] + 0.5 + i as f32 * 2.6;
            y.line((x, r), (x, r + 4.8), 0.1, "white");
        }
        // two rows back to back, then an aisle
        r += if ((r - t[0]) / 16.0).fract() < 0.2 { 11.2 } else { 4.9 };
    }
}

/// The apron, terminal, cargo area, hangars, tower, fire station, fuel farm and roads of an airport with airlines.
fn terminal_area(y: &mut Yard, sh: &Shape, half: f32, links: &[f32]) {
    let f = y.f;
    let tech = y.rs.technology;
    let lane = sh.lane_t;
    let taxi = sh.taxi_t;
    let surface = if y.has("asphalt") { "asphalt" } else { "gravel" };
    let hard = if y.has("asphalt") { "concrete" } else { "gravel" };
    let (out, back) = (f.dir(0.0, 1.0), f.dir(0.0, -1.0));
    let (_, ac) = aircraft(tech, sh.class);
    let (_, nb) = aircraft(tech, "narrow");
    let bridges = y.has("jet_bridge");
    let mut lane_at: Vec<f32> = vec![];
    let lane_w = if sh.class == "wide" { 23.0 } else { 15.0 };
    // ---- the terminal and its stands
    let (face, tw, td, floors, wide_ap);
    if sh.piers > 0 {
        let pier_w = 24.0;
        // a pier carries narrow aircraft, the last one the wide ones; between two piers is an alley with its own lane
        let reach = |wide: bool| if wide { ac[2] + 9.0 } else { nb[2] + 7.0 };
        let alley = |wide: bool| if wide { 88.0 } else { 54.0 };
        let gap = reach(false) * 2.0 + alley(false);
        let gap_w = reach(true) * 2.0 + alley(true);
        let n = sh.piers as usize;
        let mut c = vec![0.0f32];
        for i in 1..n {
            c.push(c[i - 1] + pier_w + if i + 1 == n { gap_w } else { gap });
        }
        let mid = (c[0] + c[n - 1]) * 0.5;
        let c: Vec<f32> = c.iter().map(|x| x - mid).collect();
        let per_side = 4;
        let pitch = nb[0] + 7.0;
        let root = lane + 58.0 + per_side as f32 * pitch;
        face = root + 6.0;
        tw = (c[n - 1] - c[0] + pier_w + 40.0).clamp(170.0, 330.0);
        td = 66.0;
        floors = 2;
        wide_ap = (c[n - 1] - c[0]) * 0.5 + pier_w * 0.5 + reach(true) + 88.0;
        y.pave("apron", hard, [-wide_ap, wide_ap], [lane - lane_w, face], 2);
        let mut num = 0;
        for (i, x) in c.iter().enumerate() {
            let (p0, p1) = (lane + 58.0, face - 0.1);
            let ax = *x;
            y.building("airport_pier", (ax, (p0 + p1) * 0.5), back, pier_w, p1 - p0, 2);
            for q in [-1.0f32, 1.0] {
                // both sides of the widest alley take wide aircraft
                let wide = i + 1 == n && q < 0.0 || i + 2 == n && q > 0.0 || i + 1 == n && q > 0.0;
                let (cl, a) = if wide { ("wide", ac) } else { ("narrow", nb) };
                let room = p1 - p0 - 6.0;
                let k = (room / (a[0] + 7.0)).floor().max(1.0) as i32;
                let step = room / k as f32;
                let la = ax + q * (pier_w * 0.5 + reach(wide) + alley(wide) * 0.5);
                if !lane_at.iter().any(|l| (l - la).abs() < 2.0) {
                    lane_at.push(la);
                    y.line((la, lane), (la, face - 14.0 - a[0] * 0.2), 0.15, "yellow");
                }
                let mut alley_pts: Vec<[f32; 2]> = vec![f.at(la, lane).into()];
                for j in 0..k {
                    let t = p0 + 3.0 + (j as f32 + 0.5) * step;
                    num += 1;
                    let s = ax + q * (pier_w * 0.5 + 6.0 + a[2] * 0.5);
                    let id = format!("{}{}", (b'A' + i as u8) as char, num);
                    let nose = f.dir(-q, 0.0);
                    stand(y, id, cl, (s, t), nose, &[(la, t)], true, bridges, true);
                    alley_pts.push(f.at(la, t).into());
                    if y.rng.chance(0.72) {
                        let op = y.rng.int(0, 8) as usize;
                        park(y, cl, (s, t), nose, op);
                        service(y, (s, t), nose, a, false);
                    }
                    if bridges {
                        bridge(y, (ax + q * pier_w * 0.5, t + step * 0.36), (s, t), nose, a);
                    }
                }
                y.fac.taxiways.push(Taxiway { id: format!("alley {}{}", (b'A' + i as u8) as char, if q < 0.0 { "w" } else { "e" }), width_m: lane_w, points: alley_pts });
            }
        }
    } else {
        let n = sh.gates;
        let pitch = ac[0] + 7.0;
        face = lane + ac[0] * 0.5 + 9.0 + ac[2] + 12.0;
        let across = n as f32 * pitch;
        tw = (across * 0.72).clamp(46.0, 190.0);
        td = (tw * 0.34).clamp(24.0, 46.0);
        floors = if bridges && sh.class != "commuter" { 2 } else { 1 };
        wide_ap = across * 0.5 + 12.0;
        y.pave("apron", hard, [-wide_ap, wide_ap], [lane - lane_w, face], 2);
        for i in 0..n {
            let s = -across * 0.5 + (i as f32 + 0.5) * pitch;
            let t = face - 12.0 - ac[2] * 0.5;
            // stands beyond the building are reached on foot
            let near = s.abs() < tw * 0.5 - 4.0;
            stand(y, format!("{}", i + 1), sh.class, (s, t), out, &[(s, lane)], near, near && floors > 1, true);
            lane_at.push(s);
            if y.rng.chance(0.66) {
                let op = y.rng.int(0, 2) as usize;
                park(y, sh.class, (s, t), out, op);
                service(y, (s, t), out, ac, !(near && floors > 1));
            }
            if near && floors > 1 {
                bridge(y, (s + pitch * 0.36, face), (s, t), out, ac);
            }
        }
    }
    let name = y.fac.name.clone();
    if let Some(i) = y.building("airport_terminal", (0.0, face + td * 0.5), out, tw, td, floors) {
        y.title(Some(i), &name);
        let b = &mut y.plan.buildings[i];
        b.landmark = true;
        b.form_params.insert("piers".into(), sh.piers as f32);
        b.form_params.insert("gates".into(), y.fac.stands.len() as f32);
    }
    // ---- apron lane, joined to the taxiway where the runway links are
    let mut span = wide_ap;
    // ---- cargo
    let jet = y.has("jet");
    let cargo_n = if sh.piers > 0 { 3 } else if sh.class == "narrow" { 1 } else { 0 };
    if cargo_n > 0 {
        let (_, ca) = aircraft(tech, if jet && sh.piers > 0 { "cargo" } else { "narrow" });
        let class = if jet && sh.piers > 0 { "cargo" } else { "narrow" };
        let s0 = wide_ap + 34.0;
        let cw = cargo_n as f32 * (ca[0] + 8.0);
        let cf = lane + ca[0] * 0.5 + 9.0 + ca[2] + 16.0;
        y.pave("apron", hard, [s0 - 34.0, s0 + cw + 6.0], [lane - lane_w, cf], 2);
        let firm = y.name("cargo_airline", "cargo");
        y.fac.operators.push(firm.clone());
        for i in 0..cargo_n {
            let s = s0 + (i as f32 + 0.5) * (ca[0] + 8.0);
            let t = cf - 16.0 - ca[2] * 0.5;
            stand(y, format!("C{}", i + 1), class, (s, t), out, &[(s, lane)], false, false, true);
            lane_at.push(s);
            if i != 1 {
                let op = y.fac.operators.len() - 1;
                park(y, if jet { "cargo" } else { class }, (s, t), out, op);
                service(y, (s, t), out, ca, false);
            }
        }
        let bd = 56.0;
        if let Some(i) = y.building("cargo_terminal", (s0 + cw * 0.5, cf + bd * 0.5), out, cw - 8.0, bd, 1) {
            y.title(Some(i), &firm);
        }
        let docks = ((cw - 20.0) / 14.0) as i32;
        let per_day = if sh.piers > 0 { 900.0 } else { 40.0 };
        let goods = ["mail".to_string(), "electronics".into(), "medicine".into(), "fresh_food".into()];
        for i in 0..docks {
            let s = s0 + 16.0 + i as f32 * 14.0;
            y.loading(&format!("cargo{}", i + 1), "truck_dock", (s, cf + bd + 9.0), back, [4.0, 18.0], &firm.name, &goods, &goods, per_day / docks as f32);
            y.line((s - 2.2, cf + bd + 1.0), (s - 2.2, cf + bd + 17.0), 0.15, "white");
            y.line((s + 2.2, cf + bd + 1.0), (s + 2.2, cf + bd + 17.0), 0.15, "white");
            if y.rng.chance(0.5) {
                let o = y.put("lorry", (s, cf + bd + 9.5), out, [2.55, 4.0, 16.0]);
                o.colors = livery(&firm);
                o.text = firm.name.clone();
            }
        }
        y.pave("yard", surface, [s0 - 4.0, s0 + cw + 4.0], [cf + bd, cf + bd + 44.0], 2);
        span = s0 + cw;
        y.fac.freight_t_per_day = per_day;
        // the lorries' own road out
        let e = extent(sh, 0.0).1[1];
        let class = y.class("freight");
        let sx = s0 + cw * 0.5;
        y.road(&class, &[(sx, cf + bd + 30.0), (sx, e - LINK), (sx, e)], "exit");
        y.gate("cargo", (sx, e), out, "freight", (per_day / 9.0).max(12.0), (per_day / 9.0).max(12.0) * 1.8);
    }
    // ---- hangars and general aviation on the other side
    let hw = if sh.class == "wide" { 78.0 } else if sh.class == "narrow" { 48.0 } else { 34.0 };
    let hd = hw * 0.86;
    let hn = if sh.piers > 0 { 3 } else { 2 };
    let hs = -wide_ap - 40.0;
    let ht = lane + hw * 0.5 + 30.0;
    let reach = hangars(y, hs, -1.0, ht, hn, hw, hd);
    y.pave("apron", hard, [reach, -wide_ap], [lane - lane_w, ht], 2);
    let maker = y.name("aircraft_maker", "maintenance");
    for i in (0..y.plan.buildings.len()).filter(|i| y.plan.buildings[*i].building == "hangar").collect::<Vec<_>>() {
        y.title(Some(i), &maker);
    }
    for i in 0..hn {
        let s = hs - hw * 0.5 - i as f32 * (hw + 12.0);
        lane_at.push(s);
        stand(y, format!("H{}", i + 1), "hangar", (s, ht - hw * 0.42), back, &[(s, lane)], false, false, false);
        y.line((s, lane), (s, ht), 0.15, "yellow");
        if i == 1 {
            park(y, if sh.class == "wide" { "narrow" } else { sh.class }, (s, ht - 26.0), back, 1);
        }
    }
    y.strip("taxiway", surface, (reach, lane), (span, lane), lane_w, 3);
    y.line((reach, lane), (span, lane), 0.15, "yellow");
    // links between the taxiway and the apron lane
    let mut joins: Vec<f32> = links.iter().copied().filter(|s| *s > reach && *s < span).collect();
    for s in [-wide_ap * 0.55, wide_ap * 0.55] {
        if joins.iter().all(|j| (j - s).abs() > 90.0) {
            joins.push(s);
        }
    }
    for (i, s) in joins.iter().enumerate() {
        y.strip("taxiway", surface, (*s, taxi), (*s, lane), lane_w, 3);
        for q in [-1.0f32, 1.0] {
            y.fillet("taxiway", surface, (*s + q * lane_w * 0.5, taxi + lane_w * 0.5 - 0.5), q * 18.0, 18.0, 3);
        }
        y.line((*s, taxi), (*s, lane), 0.15, "yellow");
        y.fac.taxiways.push(Taxiway { id: format!("B{}", i + 1), width_m: lane_w, points: vec![f.at(*s, taxi).into(), f.at(*s, lane).into()] });
    }
    // every joint must be a point of both lines
    let insert = |y: &mut Yard, id: &str, t: f32, extra: &[f32]| {
        let f = y.f;
        let Some(w) = y.fac.taxiways.iter_mut().find(|w| w.id == id) else { return };
        let mut s: Vec<f32> = w.points.iter().map(|p| f.local(Vec2::from(*p)).x).chain(extra.iter().copied()).collect();
        s.sort_by(|a, b| a.total_cmp(b));
        s.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        w.points = s.iter().map(|s| f.at(*s, t).into()).collect();
    };
    insert(y, "A", taxi, &joins);
    y.fac.taxiways.push(Taxiway { id: "apron".into(), width_m: lane_w, points: vec![] });
    lane_at.extend(&joins);
    insert(y, "apron", lane, &lane_at);
    // ---- tower, fire station, fuel, radar
    let tall = if sh.piers > 0 { 14 } else if sh.class == "narrow" { 7 } else { 4 };
    let ts = -(tw * 0.5 + 26.0);
    let tt = face + td * 0.5;
    y.building("control_tower", (ts, tt), out, 11.0, 11.0, tall);
    let p = f.at(ts, tt);
    y.fac.tower = Some([r2(p.x), r2(y.h(p) + tall as f32 * 4.0), r2(p.y)]);
    let fs = reach - 34.0;
    if let Some(i) = y.building("fire_station", (fs, taxi + 78.0), back, 38.0, 22.0, 1) {
        y.plan.buildings[i].name = "Airport Fire Service".into();
        y.pave("apron", hard, [fs - 20.0, fs + 20.0], [taxi, taxi + 66.0], 2);
    }
    let n_t = if sh.piers > 0 { 6 } else { 2 };
    for i in 0..n_t {
        let r = if sh.piers > 0 { 22.0 } else { 11.0 };
        let s = fs - 60.0 - (i / 2) as f32 * (r + 10.0);
        y.put("tank", (s, lane + 80.0 + (i % 2) as f32 * (r + 10.0)), back, [r, r * 0.62, r]);
    }
    y.loading("fuel", "tank_farm", (fs - 50.0, lane + 60.0), back, [6.0, 20.0], "Aviation fuel", &[], &["fuel".into()], if sh.piers > 0 { 2200.0 } else { 90.0 });
    if y.has("instrument_landing") {
        y.put("radar", (fs - 20.0, lane + 170.0), back, [9.0, 24.0, 9.0]);
    }
    landside(y, sh, tw, face + td, surface);
    // ---- figures
    let gates = y.fac.stands.iter().filter(|s| matches!(s.class.as_str(), "narrow" | "wide" | "commuter")).count() as f32;
    let turns = if sh.piers > 0 { 6.0 } else { 3.5 };
    y.fac.flights_per_day = (gates * turns * 2.0).round();
    y.fac.passengers_per_day = (y.fac.flights_per_day * match sh.class { "wide" => 150.0, "narrow" => if jet { 115.0 } else { 45.0 }, _ => 24.0 }).round();
    if y.fac.freight_t_per_day == 0.0 {
        y.fac.freight_t_per_day = y.fac.flights_per_day * 0.2;
    }
    if y.has("vertiport") {
        let s0 = tw * 0.5 + 30.0;
        for i in 0..4 {
            let (s, t) = (s0 + (i % 2) as f32 * 30.0, face + td + 8.0 + (i / 2) as f32 * 30.0);
            y.put("landing_pad", (s, t), back, [20.0, 0.6, 20.0]);
            stand(y, format!("V{}", i + 1), "evtol", (s, t), back, &[], false, false, false);
            if i != 2 {
                park(y, "evtol", (s, t), back, i);
                if let Some(o) = y.plan.objects.last_mut() {
                    o.pos[1] += 0.6;
                }
            }
        }
    }
    let (se, te) = extent(sh, y.fac.elevation_m - y.land.water_level());
    let gaps: Vec<(f32, f32)> = y.fac.gates.iter().map(|g| (f.local(Vec2::new(g.pos[0], g.pos[2])).x, 34.0)).collect();
    // the fence runs behind the kerbside too: people pass through the terminal, not round it
    y.fence(se, [te[0] + 4.0, te[1] - 6.0], &gaps);
    let _ = half;
}

/// Carts, steps and a tug round a parked aircraft.
fn service(y: &mut Yard, at: (f32, f32), nose: Vec2, a: [f32; 3], steps: bool) {
    if !y.has("motor_road") {
        return;
    }
    let p = y.f.at(at.0, at.1);
    let side = Vec2::new(-nose.y, nose.x);
    let mut place = |y: &mut Yard, x: f32, z: f32, kind: &str, face: Vec2, size: [f32; 3]| {
        let q = y.f.local(p + side * x + nose * z);
        y.put(kind, (q.x, q.y), face, size);
    };
    let k = a[2] / 39.5;
    if y.has("electricity") {
        place(y, a[0] * 0.18 + 2.0, a[2] * 0.18, "baggage_train", nose, [1.6, 1.7, 11.0]);
        place(y, -(a[0] * 0.3 + 2.0), -a[2] * 0.06, "fuel_truck", -nose, [2.5, 3.3, 9.0]);
    }
    if steps {
        place(y, -(2.2 * k + 3.3), a[2] * 0.33, "air_stairs", side, [2.2, 3.6 * k.min(1.3), 6.0 * k.min(1.3)]);
    } else {
        place(y, 0.0, a[2] * 0.5 + 6.5, "tug", -nose, [2.4, 1.7, 5.2]);
    }
    if y.has("jet") {
        place(y, a[0] * 0.13 + 1.5, -a[2] * 0.2, "belt_loader", -side, [2.0, 2.6, 7.6]);
    }
}

/// A passenger bridge from the building at `root` to the left front door of an aircraft.
fn bridge(y: &mut Yard, root: (f32, f32), at: (f32, f32), nose: Vec2, a: [f32; 3]) {
    let p = y.f.at(at.0, at.1);
    let left = Vec2::new(nose.y, -nose.x);
    let door = p + nose * (a[2] * 0.36) + left * (a[2] * 0.05 + 1.0);
    let r = y.f.at(root.0, root.1);
    let d = door - r;
    let mid = y.f.local((r + door) * 0.5);
    let sill = if a[0] > 50.0 { 5.0 } else { 3.3 };
    let o = y.put("jet_bridge", (mid.x, mid.y), d.normalize_or(Vec2::X), [3.4, sill, d.length()]);
    o.seed = 0;
}

/// How far inside the edge of the site the road between its two ways out runs (m).
const LINK: f32 = 20.0;

/// Kerb, car parks, hotel, station and the way in.
fn landside(y: &mut Yard, sh: &Shape, tw: f32, t0: f32, surface: &str) {
    let f = y.f;
    let e = extent(sh, 0.0).1[1];
    let (out, back) = (f.dir(0.0, 1.0), f.dir(0.0, -1.0));
    let main = y.class(if sh.piers > 0 { "freight" } else { "main" });
    let svc = y.class("main");
    let kerb = t0 + 16.0;
    let hx = tw * 0.5 + 20.0;
    let loop_t = kerb + if sh.piers > 0 { 150.0 } else { 74.0 };
    // a loop past the doors, one way, round the car parks
    y.pave("forecourt", "stone_paving", [-tw * 0.5, tw * 0.5], [t0, kerb - 6.0], 2);
    y.road(&svc, &[(0.0, loop_t), (-hx, loop_t), (-hx, kerb), (hx, kerb), (hx, loop_t), (0.0, loop_t)], "kerbside");
    y.road(&main, &[(0.0, loop_t), (0.0, e - LINK), (0.0, e)], "exit");
    // a road inside the fence from this way out to the lorries': whichever of them the town's road reaches, both do
    if let Some(p) = y.fac.gates.iter().find(|g| g.id == "cargo").map(|g| Vec2::new(g.pos[0], g.pos[2])) {
        y.road(&svc, &[(0.0, e - LINK), (f.local(p).x, e - LINK)], "service");
    }
    let (px, pt) = (hx - 14.0, [kerb + 14.0, loop_t - 14.0]);
    let garage = sh.piers > 0 && y.has("motorway");
    if garage {
        y.building("parking_garage", (-6.0 - (px - 16.0) * 0.38, (pt[0] + pt[1]) * 0.5), back, (px - 16.0) * 0.76, pt[1] - pt[0] - 14.0, 5);
        y.pave("parking", surface, [6.0, px], pt, 2);
        bays(y, [6.0, px], pt);
    } else {
        y.pave("parking", surface, [-px, px], pt, 2);
        bays(y, [-px, px], pt);
    }
    for i in 0..((tw / 24.0) as i32) {
        y.put("lamp_mast", (-tw * 0.5 + 12.0 + i as f32 * 24.0, kerb - 7.5), out, [0.4, 9.0, 2.2]);
    }
    if y.has("motorway") && sh.class != "commuter" {
        let hotel = y.name("hotel", "hotel");
        if let Some(i) = y.building("hotel", (hx + 46.0, loop_t - 18.0), f.dir(-1.0, 0.0), 44.0, 17.0, 7) {
            y.title(Some(i), &hotel);
        }
    }
    let pax = if sh.piers > 0 { 30_000.0 } else { 1_800.0 };
    y.gate("terminal", (0.0, e), out, "passengers", if sh.piers > 0 { 160.0 } else { 14.0 }, pax);
    // floodlights over the apron
    let n = if sh.piers > 0 { 6 } else { 3 };
    for i in 0..n {
        let s = -tw * 0.5 - 8.0 + (tw + 16.0) * i as f32 / (n - 1) as f32;
        if y.has("electricity") {
            y.put("flood_mast", (s, t0 + 3.0), back, [2.0, if sh.piers > 0 { 26.0 } else { 16.0 }, 1.0]);
        }
    }
}

/// Launch mounts and their hall, well away from the terminal.
fn launch_area(y: &mut Yard, half: f32) {
    let f = y.f;
    for i in 0..2 {
        let s = half * 0.62 + i as f32 * 260.0;
        let t = y.fac.runways[0].width_m + 420.0;
        y.put("launch_mount", (s, t), f.dir(0.0, -1.0), [44.0, 92.0, 44.0]);
        if i == 0 {
            let n = y.fac.operators[0].clone();
            let o = y.put("rocket", (s, t), f.dir(0.0, -1.0), [9.0, 71.0, 9.0]);
            o.pos[1] += 9.0;
            o.text = n.name.clone();
            o.colors = livery(&n);
            o.mobile = true;
        }
        let p = f.at(s, t);
        y.fac.stands.push(Stand { id: format!("L{}", i + 1), pos: [r2(p.x), r2(y.h(p) + 9.0), r2(p.y)], span_m: 44.0, class: "launch".into(), ..Default::default() });
    }
}

/// Everything that helps a pilot find the runway.
fn aids(y: &mut Yard, sh: &Shape, half: f32) {
    let f = y.f;
    let w = sh.runway[1];
    y.put("windsock", (half * 0.72, -w * 0.5 - 32.0), f.dir(0.0, 1.0), [1.0, 7.5, 3.6]);
    if half > 700.0 {
        y.put("windsock", (-half * 0.72, -w * 0.5 - 32.0), f.dir(0.0, 1.0), [1.0, 7.5, 3.6]);
    }
    let modern = sh.paved && y.has("instrument_landing");
    let ts: Vec<f32> = if sh.runways > 1 { vec![0.0, -400.0] } else { vec![0.0] };
    for t in ts {
        for sgn in [-1.0f32, 1.0] {
            // the pilot lands along -sgn u; the glide path lights stand on their left
            let look = f.dir(-sgn, 0.0);
            let left = Vec2::new(look.y, -look.x);
            let q = if left.dot(f.v) > 0.0 { 1.0 } else { -1.0 };
            if modern {
                for j in 0..4 {
                    y.put("papi", (sgn * (half - 320.0f32.min(half * 0.3)), t + q * (w * 0.5 + 15.0 + j as f32 * 9.0)), f.dir(sgn, 0.0), [1.0, 0.8, 1.2]);
                }
            }
            if modern && w >= 45.0 {
                y.put("localizer", (sgn * (half + 60.0 + sh.resa - 25.0), t), look, [26.0, 2.6, 1.6]);
                y.put("glide_mast", (sgn * (half - 300.0), t - 120.0), f.dir(sgn, 0.0), [1.4, 14.0, 1.4]);
            }
            if sh.paved && y.rs.technology >= 6.4 && w >= 30.0 {
                let long = if modern && sh.size != "regional" { 30 } else { 14 };
                for i in 1..=long {
                    let s = sgn * (half + i as f32 * 30.0);
                    for j in -2..=2 {
                        y.dot((s, t + j as f32 * 1.0), 0.0, "white");
                    }
                    if i == 10 {
                        for j in 3..=9 {
                            for q in [-1.0f32, 1.0] {
                                y.dot((s, t + q * j as f32 * 1.6), 0.0, "white");
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architect::{epoch, geom, terrain::Flat, Library, Profile};

    /// Whichever way out the town's road comes to, the terminal, the cargo yard and the car parks are all reached.
    #[test]
    fn an_airports_ways_out_are_joined() {
        let g = Flat { h: 75.0, water: 0.0 };
        for (year, size) in [(2024, "international"), (1998, "regional"), (1998, "international")] {
            let rs = Library::get().resolve(&Profile { year, technology: epoch::tech_of(year), ..Default::default() }).unwrap();
            let opt = SiteOptions { size: size.into(), population: 300_000, seed: 3, ..Default::default() };
            let plan = plan(&g, &rs, &opt, Vec2::ZERO, Vec2::X, 1.0);
            let ends: Vec<Vec<Vec2>> = plan.roads.iter().filter(|r| ["exit", "kerbside", "service"].contains(&r.role.as_str())).map(|r| r.xz()).collect();
            let meets = |a: &[Vec2], b: &[Vec2]| [a[0], a[a.len() - 1]].iter().any(|p| b.windows(2).any(|w| geom::dist_point_seg(*p, w[0], w[1]).0 < 1.0));
            let mut reached = vec![0];
            let mut k = 0;
            while k < reached.len() {
                for j in 0..ends.len() {
                    if !reached.contains(&j) && (meets(&ends[reached[k]], &ends[j]) || meets(&ends[j], &ends[reached[k]])) {
                        reached.push(j);
                    }
                }
                k += 1;
            }
            assert_eq!(reached.len(), ends.len(), "{size}: a road is on its own");
            // and the road between them runs clear of the buildings
            for r in plan.roads.iter().filter(|r| r.role == "service") {
                for p in geom::resample(&r.xz(), 4.0) {
                    assert!(plan.buildings.iter().all(|b| !b.obb.grow(r.width_m * 0.5).contains(p)), "{size}: a building stands on the road at {p}");
                }
            }
        }
    }
}
