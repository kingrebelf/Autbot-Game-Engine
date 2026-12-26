//! The site of a station: two platforms beside the tracks, the station building on the side of the town with its
//! forecourt and the road, a footbridge, shelters, lamps, name boards, and a crossover at each end.
//!
//! The frame's `u` runs along the line, `v` to the town; (0, 0) is the middle of the platforms between the tracks.

use super::super::geom::r2;
use super::super::names::{self, Name};
use super::super::rules::RuleSet;
use super::super::settlement::SettlementPlan;
use super::super::sitekit::{self, SiteItem};
use super::super::sites::{Frame, SiteOptions, Yard};
use super::super::terrain::Ground;
use super::{timetable::CROSS, HALF, PLATFORM, RAIL_TOP, TRACK};
use crate::architect::highways::plan::Halt;
use crate::architect::kit::{Kb, Mat, M_BRICK, M_CONCRETE, M_GLASS, M_GLOW, M_PAINT, M_PAVING, M_SLATE, M_TIMBER, M_WOOD};
use crate::architect::sitekit::{bar, bx, paint, sign, steel, tube, v, DARK, RED, WHITE};
use glam::{Vec2, Vec3};

/// Platforms over the line's bed: a coach's floor is a step up from them.
pub const TOP: f32 = RAIL_TOP + 0.92;
/// Their edge, from the middle of the line.
const EDGE: f32 = TRACK + 1.56;
/// Half the width of the level ground under the tracks (highways/draw.rs `edits` lays the same).
pub const BED: f32 = 5.2;
/// How deep the one at the building is, and the one across.
const DEEP: [f32; 2] = [5.4, 4.0];

/// Length of the ramps at the ends of a platform.
const RAMP: f32 = 9.0;

/// Lay a station out. `gate`: which way along the line its road leaves.
#[allow(clippy::too_many_arguments)]
pub fn plan(land: &dyn Ground, rs: &RuleSet, opt: &SiteOptions, h: &Halt, side: f32, gate: f32, rail: &super::Rail, end: [bool; 2]) -> SettlementPlan {
    let tech = rs.technology;
    let mut y = Yard::new(land, rs, opt, "station", Frame::new(h.p, h.dir, side));
    y.fac.size = "station".into();
    y.fac.name = Name { name: opt.town.clone(), ..names::company("place", opt.seed, &y.place()) };
    y.fac.elevation_m = r2(h.y);
    // the tracks' bed, and the yard level with the platform behind it
    y.plan.pads.push(super::bed(h));
    let yard = h.y + TOP - 0.16;
    // (it falls away before the ramps at the platforms' ends do, or the ground comes through them)
    y.pad([-58.0, 58.0], [EDGE + 2.6, 56.0], [yard, yard], 10.0, true);
    // (the yard does not slope down over the tracks: the step is under the platform, well inside its back wall, as the
    // ground's mesh cannot follow it sharply)
    let back = BED;
    y.pad([-84.0, 84.0], [-back, back], [h.y - 0.15, h.y - 0.15], 0.9, true);
    let (along, town) = (y.f.dir(1.0, 0.0), y.f.dir(0.0, 1.0));
    let modern = tech >= 6.8;
    let lit = y.has("electricity");
    let base = |y: &mut Yard, kind: &str, at: (f32, f32), face: Vec2, size: [f32; 3], up: f32| {
        let o = y.put(kind, at, face, size);
        o.pos[1] = r2(h.y + up);
        o.colors = rail.livery.clone();
        o.seed %= 3;
        y.plan.objects.len() - 1
    };
    for (q, deep) in [(1.0f32, DEEP[0]), (-1.0, DEEP[1])] {
        let (t, face) = (q * (EDGE + deep * 0.5), town * -q);
        base(&mut y, "platform", (0.0, t), face, [PLATFORM * 2.0, TOP, deep], 0.0);
        // a roof along the building, a shelter across from it
        let roof = if q > 0.0 { [46.0, 4.3, deep - 0.6] } else { [15.0, 3.2, 2.6] };
        let back = if q > 0.0 { 0.35 } else { -0.55 };
        base(&mut y, if q > 0.0 { "platform_roof" } else { "platform_shelter" }, (0.0, t + q * -back), face, roof, TOP);
        for s in [-52.0f32, 52.0] {
            let i = base(&mut y, "station_sign", (s, t + q * (deep * 0.5 - 0.5)), face, [3.8, 2.5, 0.2], TOP);
            y.plan.objects[i].text = opt.town.clone();
        }
        if lit {
            for i in 0..8 {
                let s = -61.0 + i as f32 * 17.4;
                if q > 0.0 && s.abs() < 24.0 || s.abs() < 9.0 || (s.abs() - 52.0).abs() < 2.0 {
                    continue;
                }
                base(&mut y, "platform_lamp", (s, t + q * (deep * 0.5 - 0.45)), face, [0.6, if modern { 5.0 } else { 3.9 }, 1.4], TOP);
            }
        }
        for i in 0..6 {
            let s = -41.0 + i as f32 * 16.4;
            if s.abs() > 26.0 || q > 0.0 && s.abs() > 6.0 {
                base(&mut y, "platform_seat", (s, t + q * (deep * 0.5 - 0.6)), face, [1.9, 0.9, 0.65], TOP);
            }
        }
    }
    // over the tracks
    base(&mut y, "footbridge", (33.0, (DEEP[0] - DEEP[1]) * 0.5), along, [EDGE * 2.0 + DEEP[0] + DEEP[1] - 1.2, 6.9, 13.0], TOP);
    // from track to track at both ends, and buffers where the line stops
    let len = CROSS[1] - CROSS[0];
    for (e, stops) in [(-1.0f32, end[0]), (1.0, end[1])] {
        if stops {
            let i = base(&mut y, "crossover", (-e * (CROSS[0] + CROSS[1]) * 0.5, 0.0), along * e, [TRACK * 2.0 + 2.6, 0.5, len], 0.0);
            y.plan.objects[i].text = if rail.left { "left" } else { "right" }.into();
            // (it leaves the platform on the track trains come in on, and ends on the one they go out on)
            for t in [-TRACK, TRACK] {
                base(&mut y, "buffer_stop", (e * (HALF - 2.5), t), along * -e, [2.5, 1.5, 2.4], RAIL_TOP);
            }
        }
    }
    // the building, its front to the town
    let (w, d) = if opt.population > 20_000 { (38.0, 13.0) } else { (27.0, 10.0) };
    let bt = EDGE + DEEP[0] + 0.25 + d * 0.5;
    let floors = if opt.population > 20_000 || y.rng.chance(0.5) { 2 } else { 1 };
    let b = y.building("country_station", (0.0, bt), town, w, d, floors);
    let name = Name { name: format!("{} Station", opt.town), ..y.fac.name.clone() };
    y.title(b, &name);
    if let Some(b) = b && let Some(c) = rail.livery.iter().min_by(|a, b| a.iter().sum::<f32>().total_cmp(&b.iter().sum::<f32>())) {
        y.plan.buildings[b].sign_rgb = *c;
    }
    // forecourt and road
    let hard = if y.has("asphalt") { "asphalt" } else { "gravel" };
    let front = bt + d * 0.5;
    y.pave("forecourt", if modern { "concrete" } else { hard }, [-w * 0.5 - 8.0, w * 0.5 + 8.0], [front + 0.1, front + 7.0], 1);
    let rt = front + 11.0;
    y.pave("forecourt", hard, [-54.0, 54.0], [front + 7.0, rt - 2.0], 0);
    if y.has("motor_road") {
        for i in 0..13 {
            for q in [-1.0f32, 1.0] {
                let s = q * (w * 0.5 + 9.0 + i as f32 * 2.6);
                if s.abs() < 53.0 {
                    y.line((s, front + 0.6), (s, front + 5.6), 0.1, "white");
                }
            }
        }
        for q in [-1.0f32, 1.0] {
            y.pave("parking", hard, [(q * (w * 0.5 + 8.0)).min(q * 54.0), (q * (w * 0.5 + 8.0)).max(q * 54.0)], [front + 0.3, front + 7.0], 0);
        }
    }
    let class = y.class("service");
    y.road(&class, &[(-gate * 46.0, rt), (gate * 82.0, rt)], "exit");
    y.gate("forecourt", (gate * 82.0, rt), along * gate, "passenger", 4.0, (opt.population as f32 * 0.02).clamp(40.0, 2500.0));
    for i in 0..5 {
        if lit {
            let at = (-48.0 + i as f32 * 24.0, rt - 3.2);
            if modern {
                y.put("lamp_mast", at, -town, [0.4, 7.0, 1.8]);
            } else {
                y.put("platform_lamp", at, -town, [0.6, 3.9, 1.4]).colors = rail.livery.clone();
            }
        }
    }
    y.fac.passengers_per_day = (opt.population as f32 * 0.06).round();
    let c = y.f.at(0.0, 20.0);
    y.fac.keep_clear.push([r2(c.x), r2(c.y), 62.0]);
    y.finish()
}

/// The models only a station has.
pub fn item(k: &mut Kb, s: &SiteItem) -> bool {
    let [w, h, l] = s.size;
    let (hw, hl) = (w * 0.5, l * 0.5);
    let modern = s.has("motorway");
    let colour = s.col(0, [0.10, 0.28, 0.18]);
    let iron = paint(if modern { [0.28, 0.30, 0.33] } else { colour });
    let glow = Mat::new(M_GLOW, [1.0, 0.93, 0.8]).layer(64 + 63);
    match s.kind.as_str() {
        "platform" => {
            // the track is along -z
            let wall = if modern { Mat::new(M_CONCRETE, [0.56, 0.55, 0.53]) } else { Mat::new(M_BRICK, [0.45, 0.27, 0.21]) };
            let top = Mat::new(M_PAVING, if modern { [0.47, 0.465, 0.455] } else { [0.42, 0.41, 0.39] }).layer(1 | if modern { 4 } else { 8 });
            let ramp = RAMP;
            let e = hw - ramp;
            // the face under the edge stands back, for whoever fell
            bx(k, v(0.0, (h - 0.35) * 0.5 - 0.2, 0.12), v(e * 2.0, h + 0.05, l - 0.24), &wall);
            for x in [-1.0f32, 1.0] {
                // ramps at the ends
                let p = |a: f32, y: f32, z: f32| v(x * (e + a * ramp), y, z);
                k.quad_uv([p(0.0, h, -hl), p(1.0, 0.0, -hl), p(1.0, 0.0, hl), p(0.0, h, hl)], [[0.0, 0.0], [ramp, 0.0], [ramp, l], [0.0, l]], v(x * h, ramp, 0.0).normalize(), &top, [1.0; 4]);
                // (its foot stands in the ground, whose level ends a hand below the bed)
                bx(k, v(x * (e + ramp * 0.5), -0.4, 0.0), v(ramp, 0.8, l), &wall);
                for z in [-1.0f32, 1.0] {
                    k.tri_uv([p(0.0, h, z * hl), p(1.0, 0.0, z * hl), p(0.0, 0.0, z * hl)], [[0.0, h], [ramp, 0.0], [0.0, 0.0]], v(0.0, 0.0, z), &wall);
                }
            }
            let flat = |k: &mut Kb, z0: f32, z1: f32, y: f32, m: &Mat| k.quad_uv([v(-e, y, z0), v(e, y, z0), v(e, y, z1), v(-e, y, z1)], [[-e, z0], [e, z0], [e, z1], [-e, z1]], Vec3::Y, m, [1.0; 4]);
            flat(k, -hl + 0.6, hl, h, &top);
            let edge = Mat::new(M_CONCRETE, [0.62, 0.61, 0.58]);
            bx(k, v(0.0, h - 0.09, -hl + 0.3), v(e * 2.0, 0.18, 0.6), &edge);
            bx(k, v(0.0, h - 0.1, hl - 0.05), v(e * 2.0, 0.2, 0.1), &edge);
            // keep behind the line
            let lines: &[(f32, f32, [f32; 3])] = if modern { &[(0.06, 0.1, WHITE), (0.7, 0.55, [0.80, 0.62, 0.12])] } else { &[(0.05, 0.12, WHITE)] };
            for (z, t, c) in lines {
                flat(k, -hl + z, -hl + z + t, h + 0.006, &Mat::new(M_PAINT, *c));
            }
        }
        "platform_roof" => {
            // iron columns with brackets under a ridge of glass and slate, a fretted valance; steel and glass later
            let n = (w / 7.6).round() as i32;
            let (eave, ridge) = (h * 0.8, h);
            for i in 0..=n {
                let x = -hw + 0.6 + (w - 1.2) * i as f32 / n as f32;
                let z = hl * 0.35;
                tube(k, v(x, 0.0, z), v(x, 0.5, z), 0.13, 0.11, 10, &iron);
                tube(k, v(x, 0.5, z), v(x, eave, z), 0.075, 0.065, 10, &iron);
                bar(k, v(x, eave - 0.02, -hl), v(x, eave - 0.02, hl), 0.1, &iron);
                for q in [-1.0f32, 1.0] {
                    for j in 0..5 {
                        let a = |j: i32| { let t = j as f32 / 5.0 * std::f32::consts::FRAC_PI_2; v(x, eave - 0.9 + 0.88 * t.sin(), z + q * 0.9 * (1.0 - t.cos())) };
                        bar(k, a(j), a(j + 1), 0.045, &iron);
                    }
                }
            }
            for (z0, z1) in [(-hl, 0.0), (hl, 0.0)] {
                let (a, b) = (v(0.0, eave, z0), v(0.0, ridge, z1));
                let d = b - a;
                let nn = v(0.0, d.z.abs(), -d.y * d.z.signum()).normalize();
                let nn = if nn.y < 0.0 { -nn } else { nn };
                let at = |x: f32, t: f32, up: f32| v(x, a.y + d.y * t, a.z + d.z * t) + nn * up;
                let len = d.length();
                let cover = Mat::new(if modern { crate::architect::kit::M_METAL } else { M_SLATE }, if modern { [0.42, 0.45, 0.48] } else { [0.27, 0.28, 0.31] });
                k.quad_uv([at(-hw, 0.0, 0.05), at(hw, 0.0, 0.05), at(hw, 1.0, 0.05), at(-hw, 1.0, 0.05)], [[-hw, 0.0], [hw, 0.0], [hw, len], [-hw, len]], nn, &cover, [1.0; 4]);
                k.quad_uv([at(-hw, 0.0, 0.0), at(hw, 0.0, 0.0), at(hw, 1.0, 0.0), at(-hw, 1.0, 0.0)], [[0.0, -hw], [0.0, hw], [len, hw], [len, -hw]], -nn, &Mat::new(M_TIMBER, [0.74, 0.71, 0.62]), [0.8; 4]);
            }
            // valance boards with pointed ends
            let cream = paint(if modern { [0.30, 0.32, 0.35] } else { [0.80, 0.76, 0.64] });
            let fringe = |k: &mut Kb, a: Vec3, b: Vec3, out: Vec3| {
                let len = a.distance(b);
                let m = if modern { 1 } else { (len / 0.16).round() as i32 };
                for i in 0..m {
                    let (p, q) = (a.lerp(b, i as f32 / m as f32), a.lerp(b, (i + 1) as f32 / m as f32));
                    let drop = Vec3::Y * -0.36;
                    for (o, n) in [(0.0, out), (-0.03, -out)] {
                        k.quad_uv([p + out * o, q + out * o, q + drop + out * o, p + drop + out * o], [[0.0, 0.0], [0.16, 0.0], [0.16, 0.36], [0.0, 0.36]], n, &cream, [1.0; 4]);
                        if !modern {
                            k.tri_uv([p + drop + out * o, q + drop + out * o, (p + q) * 0.5 + drop * 1.28 + out * o], [[0.0, 0.0], [0.16, 0.0], [0.08, 0.1]], n, &cream);
                        }
                    }
                }
            };
            for z in [-1.0f32, 1.0] {
                fringe(k, v(-hw, eave + 0.05, z * hl), v(hw, eave + 0.05, z * hl), v(0.0, 0.0, z));
            }
            for x in [-1.0f32, 1.0] {
                fringe(k, v(x * hw, eave + 0.05, -hl), v(x * hw, eave + 0.05, hl), v(x, 0.0, 0.0));
                k.tri_uv([v(x * hw, eave, -hl), v(x * hw, eave, hl), v(x * hw, ridge, 0.0)], [[-hl, 0.0], [hl, 0.0], [0.0, ridge - eave]], v(x, 0.0, 0.0), &cream);
                k.tri_uv([v(x * (hw - 0.04), eave, -hl), v(x * (hw - 0.04), eave, hl), v(x * (hw - 0.04), ridge, 0.0)], [[-hl, 0.0], [hl, 0.0], [0.0, ridge - eave]], v(-x, 0.0, 0.0), &cream);
            }
            if s.has("electricity") {
                for i in 0..n {
                    let x = -hw + 0.6 + (w - 1.2) * (i as f32 + 0.5) / n as f32;
                    bar(k, v(x, ridge - 0.1, 0.0), v(x, eave - 0.2, 0.0), 0.03, &paint(DARK));
                    if modern { bx(k, v(x, eave - 0.24, 0.0), v(1.4, 0.05, 0.14), &glow) } else { k.cone(v(x, 0.0, 0.0), 0.24, eave - 0.32, eave - 0.18, 12, &paint([0.12, 0.25, 0.18]), 0.0); bx(k, v(x, eave - 0.35, 0.0), v(0.13, 0.1, 0.13), &glow) }
                }
            }
        }
        "platform_shelter" => {
            let glass = Mat::new(M_GLASS, [0.6, 0.68, 0.7]);
            let boards = if modern { iron } else { Mat::new(M_TIMBER, [0.62, 0.55, 0.40]) };
            // back and ends, open to the track
            bx(k, v(0.0, h * 0.43, hl - 0.05), v(w, h * 0.86, 0.1), &boards);
            for x in [-1.0f32, 1.0] {
                bx(k, v(x * (hw - 0.04), 0.5, 0.2), v(0.08, 1.0, l - 0.4), &boards);
                bx(k, v(x * (hw - 0.04), h * 0.84, 0.0), v(0.08, 0.12, l), &boards);
                for q in [-1.0f32, 1.0] {
                    k.quad_uv([v(x * (hw - 0.04) + q * 0.02, 1.0, -hl + 0.4), v(x * (hw - 0.04) + q * 0.02, 1.0, hl), v(x * (hw - 0.04) + q * 0.02, h * 0.8, hl), v(x * (hw - 0.04) + q * 0.02, h * 0.8, -hl + 0.4)], [[0.0, 0.0], [l, 0.0], [l, 1.5], [0.0, 1.5]], v(x * q, 0.0, 0.0), &glass, [1.0; 4]);
                }
            }
            for i in 0..=4 {
                bar(k, v(-hw + 0.05 + (w - 0.1) * i as f32 / 4.0, 0.0, -hl + 0.35), v(-hw + 0.05 + (w - 0.1) * i as f32 / 4.0, h * 0.87, -hl + 0.35), 0.1, &iron);
            }
            k.beam(v(-hw - 0.3, h * 0.93, 0.0), v(hw + 0.3, h * 0.93, 0.0), v(0.0, 1.0, 0.09), l + 0.7, 0.1, &steel([0.30, 0.31, 0.33]));
            // a bench along the back
            bx(k, v(0.0, 0.45, hl - 0.35), v(w - 0.6, 0.05, 0.42), &Mat::new(M_WOOD, [0.38, 0.25, 0.15]));
            for i in 0..6 {
                bx(k, v(-hw + 0.6 + (w - 1.2) * i as f32 / 5.0, 0.22, hl - 0.35), v(0.06, 0.44, 0.36), &iron);
            }
            if s.has("electricity") {
                for x in [-0.25f32, 0.25] {
                    bx(k, v(x * w, h * 0.86, 0.3), v(1.2, 0.05, 0.12), &glow);
                }
            }
        }
        "station_sign" => {
            for x in [-1.0f32, 1.0] {
                // (at the ends, where they hide no letters)
                bar(k, v(x * hw, 0.0, 0.0), v(x * hw, h, 0.0), 0.1, &iron);
            }
            let (ground, ink) = if modern { (s.col(0, [0.08, 0.16, 0.36]), WHITE) } else { (WHITE, DARK) };
            let y = h - 0.36;
            bx(k, v(0.0, y, 0.0), v(w, 0.66, 0.06), &paint(ground));
            for (a, b) in [(v(0.0, y + 0.33, 0.0), v(w + 0.06, 0.05, 0.1)), (v(0.0, y - 0.33, 0.0), v(w + 0.06, 0.05, 0.1)), (v(hw, y, 0.0), v(0.05, 0.7, 0.1)), (v(-hw, y, 0.0), v(0.05, 0.7, 0.1))] {
                bx(k, a, b, &iron);
            }
            for z in [-1.0f32, 1.0] {
                sign(k, s, "freight", v(0.0, y - 0.13, z * 0.034), v(z, 0.0, 0.0), Vec3::Y, 0.3, w * 0.88, &paint(ink));
            }
        }
        "platform_lamp" => {
            tube(k, Vec3::ZERO, v(0.0, 0.5, 0.0), 0.1, 0.075, 10, &iron);
            tube(k, v(0.0, 0.5, 0.0), v(0.0, h, 0.0), 0.055, 0.04, 10, &iron);
            if modern {
                bar(k, v(0.0, h - 0.03, 0.0), v(0.0, h + 0.05, -l + 0.2), 0.06, &iron);
                bx(k, v(0.0, h + 0.05, -l + 0.3), v(0.24, 0.07, 0.6), &iron);
                bx(k, v(0.0, h + 0.008, -l + 0.3), v(0.18, 0.02, 0.5), &glow);
            } else {
                // a lantern: four panes under a cap
                bar(k, v(-0.28, h - 0.45, 0.0), v(0.28, h - 0.45, 0.0), 0.035, &iron);
                k.cone(Vec3::ZERO, 0.26, h + 0.34, h + 0.6, 4, &iron, std::f32::consts::FRAC_PI_4);
                k.prism(Vec3::ZERO, 0.17, h, h + 0.34, 4, &Mat::new(M_GLASS, [0.85, 0.85, 0.8]), false);
                bx(k, v(0.0, h + 0.16, 0.0), v(0.08, 0.16, 0.08), &glow);
            }
        }
        "platform_seat" => {
            let wood = Mat::new(M_WOOD, if modern { [0.45, 0.33, 0.22] } else { [0.36, 0.22, 0.13] });
            for i in 0..4 {
                bx(k, v(0.0, 0.45, -0.2 + i as f32 * 0.12), v(w, 0.03, 0.1), &wood);
            }
            for i in 0..3 {
                bx(k, v(0.0, 0.58 + i as f32 * 0.14, 0.25 + i as f32 * 0.03), v(w, 0.11, 0.03), &wood);
            }
            for x in [-1.0f32, 0.0, 1.0] {
                let x = x * (hw - 0.15);
                bar(k, v(x, 0.43, -0.24), v(x, 0.43, 0.22), 0.045, &iron);
                bar(k, v(x, 0.0, -0.24), v(x, 0.43, -0.2), 0.045, &iron);
                bar(k, v(x, 0.0, 0.3), v(x, 0.43, 0.2), 0.045, &iron);
                bar(k, v(x, 0.43, 0.2), v(x, 0.9, 0.31), 0.045, &iron);
            }
        }
        "buffer_stop" => {
            let rail = steel([0.33, 0.25, 0.20]);
            for x in [-0.75f32, 0.75] {
                bar(k, v(x, -0.1, 0.9), v(x, h - 0.35, -0.5), 0.12, &rail);
                bar(k, v(x, -0.1, -0.5), v(x, h, -0.5), 0.12, &rail);
                tube(k, v(x * 1.17, h - 0.35, -0.55), v(x * 1.17, h - 0.35, -0.95), 0.09, 0.09, 10, &rail);
                tube(k, v(x * 1.17, h - 0.35, -0.95), v(x * 1.17, h - 0.35, -1.0), 0.2, 0.2, 14, &paint(DARK));
            }
            bx(k, v(0.0, h - 0.33, -0.62), v(w, 0.36, 0.2), &paint(RED));
            bx(k, v(0.0, h - 0.33, -0.725), v(w * 0.28, 0.2, 0.012), &paint(WHITE));
            bx(k, v(0.0, h + 0.1, -0.6), v(0.2, 0.26, 0.16), &paint(DARK));
            bx(k, v(0.0, h + 0.1, -0.69), v(0.12, 0.12, 0.02), &Mat::new(M_GLOW, [1.0, 0.06, 0.03]).layer(64 + 40));
        }
        "crossover" => super::track::crossover(k, l, if s.text == "left" { -1.0 } else { 1.0 }, s.tech >= super::track::CONCRETE),
        "footbridge" => footbridge(k, s, &iron, modern),
        _ => return false,
    }
    let _ = sitekit::GREY;
    true
}

/// How wide a footbridge and its stairs are, and how many treads lead up.
const BRIDGE: f32 = 2.0;
const TREADS: i32 = 32;

/// Where tread `i` of a footbridge `l` deep lies, from the top: its back edge's height and place along z. A landing half way.
fn tread_at(i: i32, deck: f32, l: f32) -> (f32, f32) {
    let run = l - BRIDGE - 1.4;
    let k = i as f32 / TREADS as f32;
    (deck * (1.0 - k), -l * 0.5 + BRIDGE + k * (run - 1.3) + if i > TREADS / 2 { 1.3 } else { 0.0 })
}

/// A bridge for passengers: across along x, `w` from landing to landing, stairs down along +z on both platforms.
fn footbridge(k: &mut Kb, s: &SiteItem, iron: &Mat, modern: bool) {
    let [w, h, l] = s.size;
    let deck = h - 1.25;
    let wide = BRIDGE;
    let x = w * 0.5 - wide * 0.5;
    let z0 = -l * 0.5 + wide * 0.5;
    let tread = if modern { Mat::new(M_CONCRETE, [0.55, 0.54, 0.52]) } else { Mat::new(M_WOOD, [0.36, 0.29, 0.21]) };
    // the span, its sides of lattice between two rails
    bx(k, v(0.0, deck - 0.05, z0), v(w, 0.1, wide), &tread);
    let side = |k: &mut Kb, a: Vec3, b: Vec3| {
        let up = Vec3::Y;
        bar(k, a + up * 1.2, b + up * 1.2, 0.09, iron);
        bar(k, a - up * 0.12, b - up * 0.12, 0.16, iron);
        let n = (a.distance(b) / 1.1).round().max(1.0) as i32;
        for i in 0..n {
            let (p, q) = (a.lerp(b, i as f32 / n as f32), a.lerp(b, (i + 1) as f32 / n as f32));
            bar(k, p, q + up * 1.2, 0.035, iron);
            bar(k, p + up * 1.2, q, 0.035, iron);
            bar(k, p, p + up * 1.2, 0.05, iron);
        }
        bar(k, b, b + up * 1.2, 0.05, iron);
    };
    let e = wide * 0.5;
    let hx = w * 0.5;
    side(k, v(-hx, deck, z0 - e), v(hx, deck, z0 - e));
    side(k, v(-hx + wide, deck, z0 + e), v(hx - wide, deck, z0 + e));
    for q in [-1.0f32, 1.0] {
        side(k, v(q * hx, deck, z0 - e), v(q * hx, deck, z0 + e));
        // stairs, with a landing half way
        let n = TREADS;
        let run = l - wide - 1.4;
        let at = |i: i32| tread_at(i, deck, l);
        for i in 0..n {
            let (y, z) = at(i);
            let step = (run - 1.3) / n as f32;
            let long = if i == n / 2 { step + 1.3 } else { step };
            bx(k, v(q * x, y - deck / n as f32 - 0.025, z + long * 0.5), v(wide, 0.05, long + 0.03), &tread);
            bx(k, v(q * x, y - deck / n as f32 * 0.5, z), v(wide, deck / n as f32, 0.03), iron);
        }
        for f in [-1.0f32, 1.0] {
            let p = |i: i32| { let (y, z) = at(i); v(q * x + f * e, y, z) };
            let mid = p(n / 2);
            side(k, p(0), mid);
            side(k, mid, mid + v(0.0, 0.0, 1.3));
            side(k, mid + v(0.0, 0.0, 1.3), p(n));
        }
        // what holds it up
        for (px, pz, top) in [(hx - 0.1, z0 - e + 0.1, deck), (hx - wide + 0.1, z0 - e + 0.1, deck), (hx - 0.1, z0 + e, deck), (hx - wide + 0.1, z0 + e, deck), (hx - 0.1, at(n / 2).1 + 0.6, deck * 0.5), (hx - wide + 0.1, at(n / 2).1 + 0.6, deck * 0.5)] {
            tube(k, v(q * px, -0.05, pz), v(q * px, top, pz), 0.11, 0.1, 10, iron);
        }
    }
}

/// Where a station's models are solid: (centre, half size).
pub fn solids(s: &SiteItem) -> Option<Vec<(Vec3, Vec3)>> {
    let [w, h, l] = s.size;
    Some(match s.kind.as_str() {
        "platform" => {
            // (the ramps at its ends in steps nobody notices)
            let (e, n) = (w * 0.5 - RAMP, 12);
            let part = RAMP / n as f32;
            let mut o = vec![(v(0.0, h * 0.5, 0.0), v(e, h * 0.5, l * 0.5))];
            for i in 0..n {
                let y = h * (1.0 - (i as f32 + 0.5) / n as f32);
                o.extend([-1.0f32, 1.0].map(|x| (v(x * (e + part * (i as f32 + 0.5)), y - 0.5, 0.0), v(part * 0.5, 0.5, l * 0.5))));
            }
            o
        }
        "platform_shelter" => vec![(v(0.0, h * 0.43, l * 0.5 - 0.05), v(w * 0.5, h * 0.43, 0.06))],
        "station_sign" => vec![(v(0.0, h * 0.5, 0.0), v(w * 0.5, h * 0.5, 0.08))],
        "platform_seat" => vec![(v(0.0, 0.22, 0.0), v(w * 0.5, 0.23, 0.25))],
        "buffer_stop" => vec![(v(0.0, 0.6, 0.0), v(1.2, 0.6, 1.0))],
        "platform_roof" | "platform_lamp" | "crossover" => vec![],
        "footbridge" => {
            let (deck, wide) = (h - 1.25, BRIDGE);
            let (e, hx, z0) = (wide * 0.5, w * 0.5, -l * 0.5 + wide * 0.5);
            let x = hx - e;
            let rail = 0.55;
            let mut o = vec![(v(0.0, deck - 0.05, z0), v(hx, 0.05, e)), (v(0.0, deck + rail, z0 - e), v(hx, rail, 0.05)), (v(0.0, deck + rail, z0 + e), v(hx - wide, rail, 0.05))];
            for q in [-1.0f32, 1.0] {
                o.push((v(q * hx, deck + rail, z0), v(0.05, rail, e)));
                // the treads, and the railings beside every four of them
                for i in 0..TREADS {
                    let (y, z) = tread_at(i, deck, l);
                    let long = tread_at(i + 1, deck, l).1 - z;
                    o.push((v(q * x, y - deck / TREADS as f32 - 0.15, z + long * 0.5), v(e, 0.15, long * 0.5)));
                }
                for i in (0..TREADS).step_by(4) {
                    let ((y0, a), (y1, b)) = (tread_at(i, deck, l), tread_at(i + 4, deck, l));
                    for f in [-1.0f32, 1.0] {
                        o.push((v(q * x + f * e, (y0 + 1.0 + y1) * 0.5, (a + b) * 0.5), v(0.05, (y0 + 1.0 - y1) * 0.5, (b - a) * 0.5)));
                    }
                }
            }
            o
        }
        _ => return None,
    })
}
