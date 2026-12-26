//! The shape of a highway: its cross-section row by row, the ribbon mesh made from that, the earthworks under it and
//! its bridges. What is drawn is what is driven on: the rows also feed the vehicles' road surface (vehicle/decks.rs).

use super::plan::{mouth, Meets, Network, Way};
use super::{Kind, Rules};
use crate::architect::draw::{fxhash, Canvas, Painter};
use crate::architect::geom;
use crate::architect::kit::{self, Kb, Mat};
use crate::engine::StampDef;
use crate::treegen::Mesh;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

/// Paving and the clear space over the ground a road's bed is cut to.
const PAVEMENT: f32 = 0.14;
/// Level ground beyond the paving's edge.
pub const SHOULDER: f32 = 2.2;
/// Slip road and motorway are one sheet of paving until they are this far apart.
const NOSE: f32 = 2.0;
/// Longest piece of road in one mesh.
const PIECE_M: f32 = 320.0;

/// A stretch of road as an entity keeps it (`data.kit.h`).
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Ribbon {
    pub surface: String,
    pub region: String,
    /// both ways together, or all of them on a one-way road; 0 = no lanes marked
    pub lanes: u32,
    pub lane_m: f32,
    pub shoulder_m: f32,
    pub median_m: f32,
    /// full width where nothing narrows it
    pub width: f32,
    pub oneway: bool,
    pub wear: f32,
    pub seed: u64,
    /// from and to of its bridges, in the rows' distances
    pub bridges: Vec<[f32; 2]>,
    /// per station: distance; left edge, centre, right edge (x, y, z); how far out and how much lower the foot of the
    /// bank is, left and right; lane paint (0 none, 1 dashed centre, 2 no overtaking); edge paint left, right; median
    pub rows: Vec<[f32; ROW]>,
}
pub const ROW: usize = 18;

impl Ribbon {
    fn v(r: &[f32; ROW], i: usize) -> Vec3 {
        Vec3::new(r[i], r[i + 1], r[i + 2])
    }
    /// The paved surface as rows of points across the road, for vehicles.
    pub fn deck_rows(&self) -> Vec<[Vec3; 3]> {
        self.rows.iter().map(|r| [Self::v(r, 1), Self::v(r, 4), Self::v(r, 7)]).collect()
    }
    /// Is the piece from row `i` to the next on a bridge?
    pub fn on_bridge(&self, i: usize) -> bool {
        let s = 0.5 * (self.rows[i][0] + self.rows[i + 1][0]);
        self.bridges.iter().any(|b| s > b[0] && s < b[1])
    }
}

fn right(t: Vec2) -> Vec2 {
    Vec2::new(-t.y, t.x)
}

/// Half widths of a road at a distance along it, left and right, with the mouths it opens into other roads.
pub fn halves(net: &Network, w: &Way, s: f32) -> [f32; 2] {
    let h = w.half(s);
    let mut out = [h, h];
    for e in 0..2 {
        let d = if e == 0 { s } else { w.length_m - s };
        match w.meets[e] {
            Meets::Side(_) => {
                let r = mouth(w);
                let d = (d - w.trim[e]).max(0.0);
                if d < r {
                    let f = r - (r * r - (r - d) * (r - d)).max(0.0).sqrt();
                    out = out.map(|h| h + f);
                }
            }
            Meets::Slip(o) => {
                // it opens out of the motorway's edge, and touches it until there is room for grass between them
                let run = 75.0f32.min(w.length_m * 0.4);
                if d < run * 2.0 {
                    let (p, t, _, _) = w.at(s);
                    let main = &net.ways[o];
                    let xz = main.xz();
                    let (gap, os) = geom::dist_point_poly(p, &xz);
                    let gap = gap - main.half(os);
                    // the side away from the motorway
                    let away = usize::from((p - main.at(os).0).dot(right(t)) > 0.0);
                    if gap - h < NOSE {
                        out[1 - away] = gap + 0.6;
                    }
                    if d < run {
                        let k = d / run;
                        out[away] = (gap + h) * (k * k * (3.0 - 2.0 * k)) - gap;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Points of a road where one straight piece may give way to the next: none strays more than `side` across or `up` in
/// height, turns its bank by more than 0.1 m over the width, or is longer than `most`.
fn joints(w: &Way, side: f32, up: f32, most: f32) -> Vec<usize> {
    let ds = w.ds();
    let n = w.points.len();
    let xz = w.xz();
    let mut out = vec![0];
    let mut i = 0;
    while i + 1 < n {
        let mut j = i + 1;
        let fits = |a: usize, b: usize| {
            (b - a) as f32 * ds <= most
                && (w.bank[b] - w.bank[a]).abs() * w.width_m < 0.1
                && (a + 1..b).all(|k| {
                    let t = (k - a) as f32 / (b - a) as f32;
                    xz[k].distance(xz[a].lerp(xz[b], t)) < side && (w.points[k][1] - w.points[a][1] - (w.points[b][1] - w.points[a][1]) * t).abs() < up
                })
        };
        while j + 1 < n && fits(i, j + 1) {
            j += 1;
        }
        out.push(j);
        i = j;
    }
    out
}

/// Distances along a road where its shape changes enough to need a row.
pub fn stations(w: &Way) -> Vec<f32> {
    let (s0, s1) = (w.trim[0], w.length_m - w.trim[1]);
    if s1 - s0 < 0.5 {
        return vec![];
    }
    let ds = w.ds();
    let n = w.points.len();
    let xz = w.xz();
    let mut out = vec![s0];
    let js = joints(w, 0.045, 0.02, 34.0);
    for (q, p) in js.windows(2).map(|w| (w[0], w[1])) {
        out.push(p as f32 * ds);
        // a tight bend wants more rows than it has points
        if p == q + 1 && geom::circumradius(xz[q.saturating_sub(1)], xz[q], xz[p]).min(geom::circumradius(xz[q], xz[p], xz[(p + 1).min(n - 1)])) < 40.0 {
            out.push((q as f32 + 0.5) * ds);
        }
    }
    for e in 0..2 {
        let at = |d: f32| if e == 0 { d } else { w.length_m - d };
        match w.meets[e] {
            Meets::Side(_) => {
                let r = mouth(w);
                out.extend([0.0, 0.04, 0.12, 0.25, 0.42, 0.65, 1.0].map(|k| at(w.trim[e] + k * r)));
                out.extend([at(w.trim[e] + r + 1.0), at(w.trim[e] + r + 6.0)]);
            }
            Meets::Slip(_) => out.extend((0..=20).map(|k| at(k as f32 * 7.5))),
            _ => {}
        }
        if w.taper[e] > 0.0 {
            out.extend((0..=7).map(|k| at(k as f32 * 10.0)));
        }
    }
    for o in &w.openings {
        out.extend([o[0], o[0] + 0.05, o[1] - 0.05, o[1]]);
    }
    for b in &w.bridges {
        let k = ((b[1] - b[0]) / 5.0).ceil().max(1.0) as usize;
        out.extend((0..=k).map(|i| b[0] + (b[1] - b[0]) * i as f32 / k as f32));
    }
    out.push(s1);
    out.retain(|s| *s >= s0 && *s <= s1);
    out.sort_by(f32::total_cmp);
    out.dedup_by(|b, a| *b - *a < 0.04);
    out
}

/// The slope back from the edge of the paving to the ground: how far out it runs and how far it drops.
fn bank_foot(ground: &dyn Fn(f32, f32) -> f32, e: Vec3, out: Vec2, limit: f32) -> (f32, f32) {
    let drop = |d: f32| {
        let q = Vec2::new(e.x, e.z) + out * d;
        e.y - (ground(q.x, q.y) - 0.3)
    };
    let mut d = 1.8f32.min(limit);
    loop {
        if drop(d) <= d * 0.6 + 0.35 {
            return (d, drop(d).max(0.2));
        }
        if d >= 16.0f32.min(limit) {
            // no room for a bank: a wall holds the road up
            return (0.35f32.min(limit), drop(0.35).max(0.2));
        }
        d = (d + 1.0).min(16.0f32.min(limit));
    }
}

/// Where overtaking is not allowed: bends and crests a driver cannot see past.
fn no_overtaking(w: &Way, v: f32) -> Vec<bool> {
    let k = super::align::curvature(&w.xz());
    let ds = w.ds();
    let sight = 3.2 * v;
    let n = k.len();
    let bad: Vec<bool> = (0..n)
        .map(|i| {
            let crest = if i > 2 && i + 3 < n { (2.0 * w.points[i][1] - w.points[i - 3][1] - w.points[i + 3][1]) / (9.0 * ds * ds) } else { 0.0 };
            k[i].abs() > 60.0 / (sight * sight) || crest > 9.0 / (sight * sight)
        })
        .collect();
    let r = (45.0 / ds) as usize + 1;
    (0..n).map(|i| bad[i.saturating_sub(r)..(i + r).min(n)].iter().any(|b| *b)).collect()
}

/// One cross-section in the site frame.
fn row(net: &Network, w: &Way, k: &Kind, s: f32, solid: &[bool], ground: &dyn Fn(f32, f32) -> f32) -> [f32; ROW] {
    let (p, t, y, bank) = w.at(s);
    let mut across = right(t);
    let half = halves(net, w, s);
    let mut pin: Option<(usize, f32, f32)> = None; // road, how much, and over how many metres from its edge that fades
    let (mut paint, mut edge) = (if solid[((s / w.ds()) as usize).min(solid.len() - 1)] { 2.0 } else { 1.0 }, [1.0f32; 2]);
    for e in 0..2 {
        let d = if e == 0 { s } else { w.length_m - s };
        match w.meets[e] {
            Meets::Side(o) => {
                let r = mouth(w);
                let d = (d - w.trim[e]).max(0.0);
                // its rows turn until the last lies along the edge of the road it joins
                if d < r + 5.0 {
                    let xz = net.ways[o].xz();
                    let (_, os) = geom::dist_point_poly(p, &xz);
                    let ot = net.ways[o].at(os).1;
                    let c = ot.dot(across);
                    if c.abs() > 0.4 {
                        across = across.lerp(ot / c, 1.0 - d / (r + 5.0));
                    }
                    if d < 9.0 {
                        pin = Some((o, 1.0 - d / 9.0, f32::MAX));
                    }
                }
                if d < r + 1.0 {
                    paint = 0.0;
                    edge = [0.0; 2];
                }
            }
            Meets::Slip(o) if d < 150.0 => {
                pin = Some((o, 1.0, 5.0));
                if d < 75.0 {
                    edge = [0.0; 2];
                }
            }
            _ => {}
        }
        if w.taper[e] > 0.0 && d < 70.0f32.min(w.length_m * 0.4) && (w.taper[e] - w.width_m).abs() > 1.5 {
            paint = 0.0;
        }
    }
    let point = |off: f32| {
        let q = p + across * off;
        let mut h = y + Way::fall(bank, off);
        if let Some((o, f, reach)) = pin {
            let main = &net.ways[o];
            let (m, past) = main.beside(&main.xz(), q);
            h += (m - 0.012 - h) * f * (1.0 - (past / reach).clamp(0.0, 1.0));
        }
        Vec3::new(q.x, h, q.y)
    };
    let (l, c, r) = (point(-half[0]), point(0.0), point(half[1]));
    let deck = w.on_bridge(s);
    let mut foot = [(0.0, 0.0); 2];
    for (e, q) in [l, r].into_iter().enumerate() {
        let sg = if e == 0 { -1.0 } else { 1.0 };
        let open = w.openings.iter().any(|o| o[2] * sg > 0.0 && s > o[0] + 0.02 && s < o[1] - 0.02);
        if open {
            edge[e] = 0.0;
        }
        if !open && !deck {
            foot[e] = bank_foot(ground, q, across.normalize_or(Vec2::X) * sg, 16.0);
        }
    }
    let full = k.width().max(0.1);
    let median = if w.oneway { 0.0 } else { k.median_m * ((half[0] + half[1]) / full).powi(2).clamp(0.0, 1.0) };
    let median = if half[0] + half[1] < full * 0.55 { 0.0 } else { median };
    [s, l.x, l.y, l.z, c.x, c.y, c.z, r.x, r.y, r.z, foot[0].0, foot[0].1, foot[1].0, foot[1].1, paint, edge[0], edge[1], median]
}

/// Pieces of a road: where each starts and its shape in that place's own frame.
#[allow(clippy::type_complexity)]
pub fn ribbons(net: &Network, w: &Way, r: &Rules, region: &str, ground: &(dyn Fn(f32, f32) -> f32 + Sync), frame: &dyn Fn(Vec3) -> Box<dyn Fn(Vec3) -> Vec3 + Send + Sync>) -> Vec<(Vec3, Ribbon)> {
    use rayon::prelude::*;
    let k = r.kind(&w.kind);
    let st = stations(w);
    if st.len() < 2 {
        return vec![];
    }
    let solid = no_overtaking(w, k.speed_kmh / 3.6);
    let rows: Vec<[f32; ROW]> = st.par_iter().map(|s| row(net, w, &k, *s, &solid, ground)).collect();
    let mut out = vec![];
    let mut i = 0;
    while i + 1 < rows.len() {
        let mut j = i + 1;
        // no piece ends on a bridge: it is built in one
        while j + 1 < rows.len() && (st[j + 1] - st[i] <= PIECE_M || w.bridges.iter().any(|b| st[j] > b[0] - 0.01 && st[j] < b[1] + 0.01)) {
            j += 1;
        }
        let origin = Vec3::new(rows[i][4], rows[i][5], rows[i][6]);
        let to = frame(origin);
        let part = rows[i..=j]
            .iter()
            .map(|r| {
                let mut q = *r;
                for v in [1, 4, 7] {
                    let p = to(Vec3::new(r[v], r[v + 1], r[v + 2]));
                    (q[v], q[v + 1], q[v + 2]) = (p.x, p.y, p.z);
                }
                q.map(|v| (v * 1000.0).round() / 1000.0)
            })
            .collect();
        out.push((origin, Ribbon { surface: w.surface.clone(), region: region.into(), lanes: k.lanes, lane_m: k.lane_m, shoulder_m: k.shoulder_m, median_m: if w.oneway { 0.0 } else { k.median_m }, width: w.width_m, oneway: w.oneway, wear: geom::r2(w.wear), seed: w.id as u64, bridges: w.bridges.iter().filter(|b| b[1] > st[i] && b[0] < st[j]).copied().collect(), rows: part }));
        i = j;
    }
    out
}

/// The ribbon as a mesh.
pub fn mesh(s: &Ribbon) -> Mesh {
    if s.surface == "railway" {
        return crate::architect::railways::track::mesh(s);
    }
    let mut k = Kb::default();
    let main = kit::road_material(if s.surface == "concrete" { "asphalt" } else { &s.surface }, &s.region);
    let paved = main.id == kit::M_ASPHALT;
    let dry = matches!(s.region.as_str(), "middle_east" | "north_africa");
    let loose = main.id == kit::M_DIRT;
    let mut verge = Mat::new(kit::M_DIRT, [0.42, 0.37, 0.3]).layer(if dry { 4 } else { 2 });
    if loose {
        verge.col = main.col;
    }
    let gravel = Mat::new(kit::M_DIRT, [0.46, 0.43, 0.38]).layer(1 | 4);
    let wall = if matches!(s.surface.as_str(), "asphalt" | "concrete" | "composite" | "permeable") { Mat::new(kit::M_CONCRETE, [0.5, 0.49, 0.46]) } else { Mat::new(kit::M_RUBBLE, [0.58, 0.55, 0.5]) };
    let grass = Mat::new(kit::M_DIRT, [0.42, 0.37, 0.3]).layer(if dry { 4 } else { 2 | 4 });
    let kerb = Mat::new(kit::M_CONCRETE, [0.55, 0.55, 0.53]);
    let phase = crate::noise::hashf(s.seed as i32, (s.seed >> 32) as i32, 190) * 2048.0;
    let yellow = kit::yellow_centre(&s.region);
    let left_hand = kit::drives_left(&s.region);
    let code = ((s.lane_m - 2.7) / 0.15).round().clamp(0.0, 7.0) as u32;
    let lane = 2.7 + 0.15 * code as f32;
    let divided = s.median_m > 0.1 && s.lanes >= 2;
    // one strip of paving: points and v at its two sides on both rows, distance to the paving's edge there
    let pave = |k: &mut Kb, p: [Vec3; 4], u: [f32; 2], v: [f32; 4], edge: [f32; 4], lanes: u32, style: [f32; 2], line: [f32; 2]| {
        let n = (p[2] - p[0]).cross(p[3] - p[1]).normalize_or(Vec3::Y);
        let n = if n.y < 0.0 { -n } else { n };
        if (p[2] - p[0]).cross(p[3] - p[1]).length_squared() < 1e-8 {
            return;
        }
        if !paved {
            let uv = [[u[0] + phase, v[0]], [u[0] + phase, v[1]], [u[1] + phase, v[2]], [u[1] + phase, v[3]]];
            k.quad_uv(p, uv, n, &main, [1.0; 4]);
            return;
        }
        let centre = if style[0] < 0.5 || style[1] < 0.5 { 0 } else { style[0].max(style[1]) as u32 };
        let layer = lanes.min(15) | (code << 4) | (u32::from(s.surface == "concrete") << 7) | (u32::from(yellow) << 8) | (centre.min(3) << 9) | (u32::from(left_hand) << 11);
        let id: Vec<u32> = (0..4)
            .map(|i| {
                let r = usize::from(i >= 2);
                let col = Vec3::new((edge[i] / 16.0).clamp(0.0, 1.0), s.wear.clamp(0.0, 1.0), style[r].min(1.0));
                k.m.vert_ex(p[i], n, col, line[r], [u[r] + phase, v[i]], kit::M_HIGHWAY, 1.0, layer >> 8, layer)
            })
            .collect();
        let up = (p[1] - p[0]).cross(p[2] - p[0]) + (p[2] - p[0]).cross(p[3] - p[0]);
        if up.y >= 0.0 { k.m.quad(id[0], id[1], id[2], id[3]) } else { k.m.quad(id[0], id[3], id[2], id[1]) }
    };
    for w in s.rows.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let v = Ribbon::v;
        let (la, ca, ra, lb, cb, rb) = (v(a, 1), v(a, 4), v(a, 7), v(b, 1), v(b, 4), v(b, 7));
        let u = [a[0], b[0]];
        let (style, line) = ([a[14], b[14]], [[a[15], b[15]], [a[16], b[16]]]);
        for (sd, ea, eb) in [(0usize, la, lb), (1, ra, rb)] {
            let sg = if sd == 0 { -1.0f32 } else { 1.0 };
            let (wa, wb) = (ca.distance(ea), cb.distance(eb));
            if divided {
                let (ma, mb) = ((a[17] * 0.5).min(wa), (b[17] * 0.5).min(wb));
                let (ia, ib) = (ca.lerp(ea, ma / wa.max(1e-3)), cb.lerp(eb, mb / wb.max(1e-3)));
                // lanes are measured from the middle of this carriageway's own, outwards
                let mid = |m: f32| m + lane * (s.lanes / 2) as f32 * 0.5;
                let va = [ma - mid(ma), wa - mid(ma)];
                let vb = [mb - mid(mb), wb - mid(mb)];
                pave(&mut k, [ia, ea, eb, ib], u, [va[0], va[1], vb[1], vb[0]], [wa - ma, 0.0, 0.0, wb - mb], s.lanes / 2, style.map(|s| if s > 0.5 { 3.0 } else { 0.0 }), line[sd]);
                if ma.max(mb) > 0.05 {
                    // the middle: grass between kerbs, or paved where it is narrow
                    let m = if s.median_m > 3.0 { &grass } else { &kerb };
                    let up = Vec3::Y * 0.09;
                    let n = Vec3::Y;
                    k.quad_uv([ca + up, ia + up, ib + up, cb + up], [[u[0], 0.0], [u[0], sg * ma], [u[1], sg * mb], [u[1], 0.0]], n, m, [1.0; 4]);
                    k.quad_uv([ia - up, ib - up, ib + up, ia + up], [[u[0], 0.0], [u[1], 0.0], [u[1], 0.18], [u[0], 0.18]], Vec3::new(ea.x - ca.x, 0.0, ea.z - ca.z).normalize_or(Vec3::X), &kerb, [1.0; 4]);
                }
            } else {
                let style = if s.oneway { style.map(|s| if s > 0.5 { 3.0 } else { 0.0 }) } else { style };
                pave(&mut k, [ca, ea, eb, cb], u, [0.0, sg * wa, sg * wb, 0.0], [wa, 0.0, 0.0, wb], s.lanes, style, line[sd]);
            }
            // the roadside
            let (oa, ob) = (a[10 + 2 * sd], b[10 + 2 * sd]);
            if oa < 0.01 || ob < 0.01 {
                continue;
            }
            let out = |c: Vec3, e: Vec3, o: f32| Vec3::new(e.x - c.x, 0.0, e.z - c.z).normalize_or(Vec3::X) * o;
            let (fa, fb) = (ea + out(ca, ea, oa) - Vec3::Y * a[11 + 2 * sd], eb + out(cb, eb, ob) - Vec3::Y * b[11 + 2 * sd]);
            let steep = oa < 0.6 || ob < 0.6;
            let flat = (eb - ea).cross(fa - ea);
            let n = if flat.y < 0.0 { -flat } else { flat }.normalize_or(Vec3::Y);
            if steep {
                let n = out(ca, ea, 1.0);
                k.quad_uv([ea, eb, fb, fa], [[u[0], 0.0], [u[1], 0.0], [u[1], -b[11 + 2 * sd]], [u[0], -a[11 + 2 * sd]]], n, &wall, [1.0, 1.0, 0.8, 0.8]);
                continue;
            }
            let (qa, qb) = (ea.lerp(fa, (0.7 / oa).min(1.0)), eb.lerp(fb, (0.7 / ob).min(1.0)));
            let shoulder = if paved && s.lanes > 0 { &gravel } else { &verge };
            k.quad_uv([ea, eb, qb, qa], [[u[0], sg * wa], [u[1], sg * wb], [u[1], sg * (wb + 0.7)], [u[0], sg * (wa + 0.7)]], n, shoulder, [1.0; 4]);
            k.quad_uv([qa, qb, fb, fa], [[u[0], sg * (wa + 0.7)], [u[1], sg * (wb + 0.7)], [u[1], sg * (wb + ob)], [u[0], sg * (wa + oa)]], n, &verge, [1.0; 4]);
        }
    }
    k.m
}

/// Earthworks: the beds roads are laid on. Bridges leave the ground as it is.
pub fn edits(net: &Network, w: &Way, body: &str) -> Vec<StampDef> {
    // (a railway station shapes its own land, which this lies on top of: only what the tracks need, under the platforms)
    if net.rail.is_some() && w.role == "station" && let [a, .., b] = &w.points[..] {
        return vec![StampDef { x: a[0], z: a[2], height: a[1] - PAVEMENT, kind: 5.0, body: body.into(), radius: crate::architect::railways::station::BED, falloff: 0.9, road_end: Some([b[0], b[1] - PAVEMENT, b[2]]) }];
    }
    let ds = w.ds();
    // beds follow the road's height closely, its line less so: they are wider than it is
    let mut st: Vec<f32> = joints(w, 0.35, 0.035, 60.0).into_iter().map(|j| j as f32 * ds).collect();
    st.extend(w.bridges.iter().flatten());
    for e in 0..2 {
        let at = |d: f32| if e == 0 { d } else { w.length_m - d };
        if let Meets::Side(_) = w.meets[e] {
            st.extend([at(w.trim[e]), at(w.trim[e] + mouth(w) * 0.4), at(w.trim[e] + mouth(w))]);
        }
        if w.taper[e] > 0.0 || matches!(w.meets[e], Meets::Slip(_)) {
            st.extend((0..=8).map(|k| at(k as f32 * 9.0)));
        }
    }
    st.retain(|s| *s >= w.trim[0] - 0.01 && *s <= w.length_m - w.trim[1] + 0.01);
    st.sort_by(f32::total_cmp);
    st.dedup_by(|b, a| *b - *a < 0.3);
    let mut out = vec![];
    let deck = |a: f32, b: f32| w.bridges.iter().any(|x| 0.5 * (a + b) > x[0] && 0.5 * (a + b) < x[1]);
    for (a, b) in st.windows(2).map(|s| (s[0], s[1])) {
        if deck(a, b) || b - a < 0.3 {
            continue;
        }
        let ((p, _, ya, ba), (q, _, yb, bb)) = (w.at(a), w.at(b));
        let bank = 0.5 * (ba + bb);
        let half = halves(net, w, 0.5 * (a + b));
        let hw = half[0].max(half[1]).max(w.width_m * 0.5);
        let crown = 0.02 * (1.0 - (bank.abs() / 0.02).min(1.0));
        let banked = bank.abs() > 0.004;
        let low = PAVEMENT + if banked { crown * hw + 0.03 } else { 0.0 };
        let (mut deep, n0, n1) = (0.0f32, (a / ds) as usize, ((b / ds) as usize + 1).min(w.points.len() - 1));
        for k in n0..=n1 {
            deep = deep.max((w.points[k][1] - w.ground.get(k).copied().unwrap_or(w.points[k][1])).abs());
        }
        out.push(StampDef {
            x: p.x,
            z: p.y,
            height: ya - low,
            kind: if banked { 3.25 + bank.clamp(-0.12, 0.12) } else { 3.0 },
            body: body.into(),
            radius: hw + SHOULDER,
            falloff: (5.0 + 2.2 * deep).min(48.0),
            road_end: Some([q.x, yb - low, q.y]),
        });
    }
    out
}

/// All the earthworks of a network. Where the bed of one road rises over the edge of its neighbour (a side road falling away
/// from a junction does it) small cuts are added until every surface is clear. `ground_with` gives the land with edits.
#[allow(clippy::type_complexity)]
pub fn earthworks<'a>(net: &Network, r: &Rules, body: &str, ground_with: &dyn Fn(&[StampDef]) -> Box<dyn Fn(f32, f32) -> f32 + Sync + 'a>) -> Vec<StampDef> {
    let mut st: Vec<StampDef> = net.ways.iter().flat_map(|w| edits(net, w, body)).collect();
    for round in 0..3 {
        let bad = buried(net, r, &*ground_with(&st));
        if bad.is_empty() {
            break;
        }
        // runs of points at one offset become one cut
        let mut runs: BTreeMap<(usize, i32), Vec<(f32, f32, Vec3)>> = BTreeMap::new();
        for b in &bad {
            runs.entry((b.way, (b.off * 2.0).round() as i32)).or_default().push((b.s, b.over, b.at));
        }
        for run in runs.values_mut() {
            run.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut i = 0;
            while i < run.len() {
                let mut j = i;
                while j + 1 < run.len() && run[j + 1].0 - run[j].0 < 4.0 && run[j + 1].0 - run[i].0 < 12.0 {
                    j += 1;
                }
                let (mut a, mut b) = (run[i].2, run[j].2);
                let d = (b - a).normalize_or(Vec3::X);
                (a, b) = (a - d * 0.5, b + d * 0.5);
                let low = PAVEMENT + 0.05 * round as f32;
                st.push(StampDef { x: a.x, z: a.z, height: a.y - low, kind: 3.0, body: body.into(), radius: 2.6, falloff: 1.5, road_end: Some([b.x, b.y - low, b.z]) });
                i = j + 1;
            }
        }
    }
    st
}

/// A point where the ground shows through a road.
#[derive(Clone, Copy, Debug)]
pub struct Buried {
    pub way: usize,
    pub s: f32,
    /// across the road, right positive
    pub off: f32,
    /// metres of ground over the surface
    pub over: f32,
    /// the surface there
    pub at: Vec3,
}

/// Where ground shows through a finished road. `ground` is the land with the earthworks done.
pub fn buried(net: &Network, r: &Rules, ground: &(dyn Fn(f32, f32) -> f32 + Sync)) -> Vec<Buried> {
    use rayon::prelude::*;
    net.ways
        .par_iter()
        .flat_map_iter(|w| {
            let solid = vec![false; w.points.len()];
            let k = r.kind(&w.kind);
            let rows: Vec<_> = stations(w).iter().map(|s| row(net, w, &k, *s, &solid, ground)).collect();
            let mut out = vec![];
            for p in rows.windows(2) {
                for i in 0..=((p[1][0] - p[0][0]) / 3.0) as usize {
                    let t = i as f32 / ((p[1][0] - p[0][0]) / 3.0).floor().max(1.0);
                    let v = |j: usize| Ribbon::v(&p[0], j).lerp(Ribbon::v(&p[1], j), t);
                    for (a, b, sg) in [(v(4), v(1), -1.0), (v(4), v(7), 1.0)] {
                        for f in [0.0, 0.33, 0.66, 0.97] {
                            let q = a.lerp(b, f);
                            let over = ground(q.x, q.z) - q.y;
                            if over > 0.005 {
                                out.push(Buried { way: w.id, s: p[0][0] + (p[1][0] - p[0][0]) * t, off: sg * f * a.distance(b), over, at: q });
                            }
                        }
                    }
                }
            }
            out
        })
        .collect()
}

/// Draw a network whose earthworks are done: roads, bridges and what stands beside them, at most `left` things. Returns the
/// entities and what there was no room for.
#[allow(clippy::too_many_arguments)]
pub fn draw_network(e: &mut dyn Canvas, net: &Network, r: &Rules, era: &str, region: &str, name: &str, body: String, left: usize, seed: u64) -> (Vec<u32>, BTreeMap<String, u32>) {
    let items = {
        let e = &*e;
        let wet = |x: f32, z: f32| e.water_here(x, z);
        super::dress::items(net, r, era, region, seed, &e.ground_fn(), &wet)
    };
    let mut pt = Painter::new(e, vec!["architect".into(), "highway".into(), format!("highways:{name}")], body, left, region.into(), era.into());
    draw_ways(&mut pt, net, r);
    super::dress::draw_items(&mut pt, &items, name);
    pt.finish()
}

/// Draw the ways and bridges of a network, with nothing beside them (a railway).
pub fn draw_bare(e: &mut dyn Canvas, net: &Network, tags: Vec<String>, era: &str, region: &str, body: String, left: usize) -> (Vec<u32>, BTreeMap<String, u32>) {
    let mut pt = Painter::new(e, tags, body, left, region.into(), era.into());
    draw_ways(&mut pt, net, &net.rules);
    pt.finish()
}

/// Draw the roads and their bridges. What stands beside them is `dress`'s.
fn draw_ways(pt: &mut Painter, net: &Network, r: &Rules) {
    let region = pt.region.clone();
    let old = matches!(pt.era.as_str(), "prehistoric" | "ancient" | "medieval" | "early_modern" | "industrial");
    for w in &net.ways {
        let made = {
            let g = pt.e.ground_fn();
            ribbons(net, w, r, &region, &g, &|o| pt.e.local_frame(o))
        };
        let k = r.kind(&w.kind);
        for (origin, spec) in made {
            let spans = bridge_specs(net, w, r, &spec, old, &*pt.e.ground_fn(), &pt.e.local_frame(origin));
            let name = format!("arch:h{:x}", fxhash(&serde_json::to_string(&spec).unwrap_or_default()));
            let data = json!({"road": w.name, "highway": w.kind, "way": w.id, "class": k.net, "surface": w.surface, "kit": {"h": spec}});
            pt.put_kit("road", name, move || mesh(&spec), origin, [0.0; 3], Vec3::ONE, [1.0; 3], false, data);
            for spec in spans {
                let name = format!("arch:g{:x}", fxhash(&serde_json::to_string(&spec).unwrap_or_default()));
                let data = json!({"road": w.name, "kind": "bridge", "way": w.id, "kit": {"g": spec}});
                pt.put_kit("bridge", name, move || kit::bridge(&spec), origin, [0.0; 3], Vec3::ONE, [1.0; 3], false, data);
            }
        }
    }
}

/// The structures under one piece of road.
fn bridge_specs(net: &Network, w: &Way, r: &Rules, s: &Ribbon, old: bool, ground: &dyn Fn(f32, f32) -> f32, to: &dyn Fn(Vec3) -> Vec3) -> Vec<kit::BridgeSpec> {
    let k = r.kind(&w.kind);
    let mut out = vec![];
    for b in &w.bridges {
        let rows: Vec<&[f32; ROW]> = s.rows.iter().filter(|r| r[0] > b[0] - 0.01 && r[0] < b[1] + 0.01).collect();
        if rows.len() < 2 {
            continue;
        }
        let first = rows[0][0];
        let g: Vec<f32> = rows
            .iter()
            .map(|r| {
                let (p, _, y, _) = w.at(r[0]);
                to(Vec3::new(p.x, ground(p.x, p.y).min(y), p.y)).y
            })
            .collect();
        let keep = w
            .crossings
            .iter()
            .filter(|c| c.over && c.at_m > b[0] && c.at_m < b[1] && c.other < net.ways.len())
            .map(|c| {
                let o = &net.ways[c.other];
                let sin = o.at(c.other_at_m).1.perp_dot(w.at(c.at_m).1).abs().max(0.3);
                let m = (o.half(c.other_at_m) + 1.6) / sin + w.half(c.at_m) * (1.0 - sin * sin).sqrt() / sin;
                [c.at_m - first - m, c.at_m - first + m]
            })
            .chain(w.clear.iter().filter(|c| c[1] > b[0] && c[0] < b[1]).map(|c| [c[0] - first, c[1] - first]))
            .collect();
        let edge = |r: &[f32; ROW], i: usize| [r[i], r[i + 1] - 0.02, r[i + 2]];
        out.push(kit::BridgeSpec { kind: if old { "stone".into() } else { "concrete".into() }, edges: rows.iter().map(|r| [edge(r, 1), edge(r, 7)]).collect(), ground: g, seed: w.id as u64, span: if old { 0.0 } else if k.rank >= 5 { 30.0 } else if k.rank >= 3 { 22.0 } else { 15.0 }, keep });
    }
    out
}
