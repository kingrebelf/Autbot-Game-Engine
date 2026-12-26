//! Towers: the designs of `skyline::DESIGNS` as geometry.
//!
//! A tower is a podium or lobby on the street, a body lofted between floor plans (square, chamfered, round, notched,
//! turned as it rises), and a top. The body's surface is one big quad per face and tier in the material `M_FACADE`:
//! the shader draws the windows, mullions, spandrels and piers in it, with the depth of their reveals, so a tower of a
//! hundred storeys costs a few hundred triangles before its relief. What stands out of the wall by more than a hand
//! (fins, balconies, braces, cornices, floor edges) is modelled.
//!
//! `far` leaves the relief out: the same shapes for the merged blocks of the distance (lod.rs).

use super::*;
use crate::architect::skyline;

/// Patterns of `M_FACADE` (entity.wgsl `facade`).
const GRID: u32 = 0; // curtain wall: mullions, a spandrel per floor
const RIBBON: u32 = 1; // long windows between solid bands
const PIERS: u32 = 2; // piers run up, windows and dark panels between them
const PUNCHED: u32 = 3; // windows in a masonry wall
const PANELS: u32 = 4; // staggered glass and solid panels
const FRAMES: u32 = 5; // big frames round two storeys
const SHEER: u32 = 6; // glass with hardly a joint
const BLADES: u32 = 7; // glass behind close horizontal blades
const CRATE: u32 = 8; // a deep concrete grid
const LOUVRE: u32 = 9; // plant floors
const HOMES: u32 = 10; // floor-high glass and solid panels in turn, thin floor edges
const MASONRY: u32 = 11; // tall window strips between masonry piers, panels under the windows

/// Kinds of glass.
const CLEAR: u32 = 0;
const BLUE: u32 = 1;
const GREEN: u32 = 2;
const BRONZE: u32 = 3;
const SILVER: u32 = 4;
const BLACK: u32 = 5;
const GOLD: u32 = 6;
const WHITE: u32 = 7;

/// What stands under and between the windows.
const S_SHADE: u32 = 0; // the glass itself, darker
const S_BLACK: u32 = 1;
const S_GREY: u32 = 2;
const S_WHITE: u32 = 3;
const S_BRONZE: u32 = 4;
const S_BLUE: u32 = 5;
const S_GREEN: u32 = 6;
const S_SAME: u32 = 7; // as the wall

const BAYS: [f32; 4] = [1.5, 3.0, 4.5, 6.0];

/// The skin of a body: a pattern, its glass and panels, the width of a bay and the colour of its solid parts.
#[derive(Clone, Copy)]
struct Skin {
    pat: u32,
    glass: u32,
    under: u32,
    bay: usize,
    col: Vec3,
}

impl Skin {
    fn new(pat: u32, glass: u32, under: u32, bay: usize, col: [f32; 3]) -> Skin {
        Skin { pat, glass, under, bay, col: srgb(col) }
    }
    fn with(self, pat: u32) -> Skin {
        Skin { pat, ..self }
    }
}

type Plan = Vec<Vec2>;

/// A tower being drawn.
struct T {
    far: bool,
    fh: f32,
    /// Foot of the body and its storeys.
    y0: f32,
    n: u32,
    /// Half its width and depth.
    h: Vec2,
    /// Each face starts at a bay number of its own, so that no two show the same rooms.
    face: f32,
    built: i32,
    tall: bool,
}

impl T {
    fn y(&self, floor: f32) -> f32 {
        self.y0 + floor * self.fh
    }
    fn top(&self) -> f32 {
        self.y(self.n as f32)
    }
}

// ------------------------------------------------------------------ floor plans (front left corner first, as `walls_of`)

fn rect(h: Vec2) -> Plan {
    vec![Vec2::new(-h.x, -h.y), Vec2::new(h.x, -h.y), h, Vec2::new(-h.x, h.y)]
}

fn boxed(x: [f32; 2], z: [f32; 2]) -> Plan {
    vec![Vec2::new(x[0], z[0]), Vec2::new(x[1], z[0]), Vec2::new(x[1], z[1]), Vec2::new(x[0], z[1])]
}

/// A rectangle with its corners cut by `c`.
fn chamfered(h: Vec2, c: f32) -> Plan {
    let mut v = vec![];
    for (sx, sz, first) in [(-1.0, -1.0, false), (1.0, -1.0, true), (1.0, 1.0, false), (-1.0, 1.0, true)] {
        let (a, b) = (Vec2::new(sx * (h.x - c), sz * h.y), Vec2::new(sx * h.x, sz * (h.y - c)));
        if first { v.extend([a, b]) } else { v.extend([b, a]) }
    }
    v
}

/// A rectangle with rounded corners, `seg` pieces each.
fn rounded(h: Vec2, r: f32, seg: usize) -> Plan {
    let mut v = vec![];
    for (q, (sx, sz)) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter().enumerate() {
        for i in 0..=seg {
            let a = PI + (q as f32 + i as f32 / seg as f32) * FRAC_PI_2;
            v.push(Vec2::new(sx * (h.x - r), sz * (h.y - r)) + Vec2::from_angle(a) * r);
        }
    }
    v
}

/// A rectangle with a square bite of `c` out of each corner.
fn notched(h: Vec2, c: Vec2) -> Plan {
    let (x, z, a, b) = (h.x, h.y, h.x - c.x, h.y - c.y);
    [(-a, -z), (a, -z), (a, -b), (x, -b), (x, b), (a, b), (a, z), (-a, z), (-a, b), (-x, b), (-x, -b), (-a, -b)].map(|p| Vec2::new(p.0, p.1)).to_vec()
}

fn ellipse(h: Vec2, n: usize) -> Plan {
    (0..n).map(|i| Vec2::from_angle(PI + (i as f32 + 0.5) / n as f32 * TAU) * h).collect()
}

/// Two arcs that meet in sharp edges at the sides: the plan of a sail or a ship.
fn lens(h: Vec2, n: usize) -> Plan {
    let arc = |t: f32| 1.0 - (2.0 * t - 1.0).powi(2);
    let front = (0..n).map(|i| i as f32 / n as f32).map(|t| Vec2::new((2.0 * t - 1.0) * h.x, -h.y * arc(t) * 0.94 - h.y * 0.06));
    let back = (0..n).map(|i| i as f32 / n as f32).map(|t| Vec2::new((1.0 - 2.0 * t) * h.x, h.y * arc(t) * 0.94 + h.y * 0.06));
    front.chain(back).collect()
}

fn turned(p: &[Vec2], a: f32) -> Plan {
    let r = Vec2::from_angle(a);
    p.iter().map(|q| r.rotate(*q)).collect()
}

fn scaled(p: &[Vec2], s: Vec2) -> Plan {
    p.iter().map(|q| *q * s).collect()
}

/// Outward direction of an edge.
fn out(a: Vec2, b: Vec2) -> Vec2 {
    let d = b - a;
    Vec2::new(d.y, -d.x).normalize_or_zero()
}

/// A plan grown by `d` (shrunk where negative), corners mitred.
fn grown(p: &[Vec2], d: f32) -> Plan {
    let n = p.len();
    (0..n)
        .map(|i| {
            let (a, b) = (out(p[(i + n - 1) % n], p[i]), out(p[i], p[(i + 1) % n]));
            let m = (a + b).normalize_or(b);
            p[i] + m * d / m.dot(b).max(0.4)
        })
        .collect()
}

/// The plan's walls as frames.
fn walls(p: &[Vec2]) -> Vec<(Fr, f32)> {
    (0..p.len())
        .filter_map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            let l = a.distance(b);
            (l > 0.05).then(|| (Fr::new(up(a, 0.0), Vec3::new(b.x - a.x, 0.0, b.y - a.y) / l), l))
        })
        .collect()
}

fn up(p: Vec2, y: f32) -> Vec3 {
    Vec3::new(p.x, y, p.y)
}

// ------------------------------------------------------------------ surfaces

/// How a body's skin is laid on.
#[derive(Clone, Copy, PartialEq)]
enum Lay {
    /// Whole bays on every face; they lean and turn with it.
    Bays,
    /// Upright bays cut off by the slanted edges of the face.
    Cut,
    /// Whole bays on a round body, shaded round.
    Round,
}

/// The body between floor plans at heights (all with the same number of corners), foot to top.
fn body(k: &mut Kb, t: &mut T, sk: &Skin, rings: &[(Plan, f32)], lay: Lay) {
    let n = rings[0].0.len();
    let m = Mat { id: M_FACADE, col: sk.col, tint: false, layer: sk.pat | sk.glass << 4 | sk.under << 7 | (sk.bay as u32) << 10 };
    let bay = BAYS[sk.bay];
    let fine = t.fh / 8.0;
    // on a round body the bays run on from face to face
    let round: f32 = if lay == Lay::Round { rings.iter().map(|(p, _)| (0..n).map(|i| p[i].distance(p[(i + 1) % n])).sum::<f32>()).fold(0.0, f32::max) } else { 0.0 };
    let per = (round / bay / n as f32).max(0.5);
    let per = if per < 1.0 { 0.5 } else { per.round() };
    let start = t.face;
    for i in 0..n {
        let j = (i + 1) % n;
        let wide = rings.iter().map(|(p, _)| p[i].distance(p[j])).fold(0.0, f32::max);
        if wide < 0.02 {
            continue;
        }
        let bays = if lay == Lay::Round { per } else { (wide / bay).round().max(1.0) };
        let foot = if lay == Lay::Round { start + i as f32 * per } else { t.face };
        for w in rings.windows(2) {
            let ((a, ya), (b, yb)) = (&w[0], &w[1]);
            let p = [up(a[i], *ya), up(a[j], *ya), up(b[j], *yb), up(b[i], *yb)];
            let cross = (p[2] - p[0]).cross(p[1] - p[3]);
            let Some(mut nn) = cross.try_normalize() else { continue };
            let o = out(a[i] + b[i], a[j] + b[j]);
            if nn.dot(up(o, 0.0)) < 0.0 {
                nn = -nn;
            }
            let along = up(Vec2::new(-o.y, o.x), 0.0);
            let mid = (p[0] + p[1] + p[2] + p[3]) * 0.25;
            let v = |y: f32| 64.0 + (y - t.y0) / t.fh;
            let u = |q: usize| match lay {
                Lay::Cut => foot + 32.0 + (p[q] - mid).dot(along) / bay,
                _ => foot + if q == 0 || q == 3 { 0.0 } else { bays },
            };
            let of = |q: usize| {
                if lay == Lay::Round {
                    let r = if q < 2 { a } else { b };
                    let c = if q == 0 || q == 3 { i } else { j };
                    let m = out(r[(c + n - 1) % n], r[c]) + out(r[c], r[(c + 1) % n]);
                    (up(m.normalize_or(o), 0.0) + Vec3::Y * nn.y).normalize()
                } else {
                    nn
                }
            };
            let id: Vec<u32> = (0..4).map(|q| k.m.vert_ex(p[q], of(q), m.col, fine, [u(q), v(p[q].y)], m.id, 1.0, m.layer >> 8, m.layer)).collect();
            for t in [[0usize, 1, 2], [0, 2, 3]] {
                let g = (p[t[1]] - p[t[0]]).cross(p[t[2]] - p[t[0]]);
                if g.length_squared() > 1e-8 {
                    if g.dot(nn) > 0.0 { k.m.tri(id[t[0]], id[t[1]], id[t[2]]) } else { k.m.tri(id[t[0]], id[t[2]], id[t[1]]) }
                }
            }
        }
        if lay != Lay::Round {
            t.face = (t.face + (bays + 7.0) * if lay == Lay::Cut { 3.0 } else { 1.0 }).rem_euclid(1900.0).floor();
        }
    }
    if lay == Lay::Round {
        t.face = (t.face + n as f32 * per + 5.0).rem_euclid(1900.0).floor();
    }
}

/// A straight body on one plan.
fn upright(k: &mut Kb, t: &mut T, sk: &Skin, p: &Plan, y: [f32; 2]) {
    body(k, t, sk, &[(p.clone(), y[0]), (p.clone(), y[1])], Lay::Bays);
}

/// A flat surface over (or under) a plan.
fn sheet(k: &mut Kb, p: &[Vec2], y: f32, top: bool, m: &Mat) {
    let c = p.iter().sum::<Vec2>() / p.len() as f32;
    let n = if top { Vec3::Y } else { -Vec3::Y };
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        k.tri_uv([up(c, y), up(a, y), up(b, y)], [c.to_array(), a.to_array(), b.to_array()], n, m);
    }
}

/// A ring round a plan from `d0` to `d1` out of the wall: a floor edge, a cornice, a coping.
fn ledge(k: &mut Kb, p: &[Vec2], d: [f32; 2], y: [f32; 2], m: &Mat) {
    let (a, b) = (grown(p, d[0]), grown(p, d[1]));
    let mut l = 0.0;
    for i in 0..p.len() {
        let j = (i + 1) % p.len();
        let w = b[i].distance(b[j]);
        if w < 0.02 {
            continue;
        }
        let (n, dd) = (up(out(b[i], b[j]), 0.0), d[1] - d[0]);
        k.quad_uv([up(b[i], y[0]), up(b[j], y[0]), up(b[j], y[1]), up(b[i], y[1])], [[l, y[0]], [l + w, y[0]], [l + w, y[1]], [l, y[1]]], n, m, [1.0; 4]);
        k.quad_uv([up(a[i], y[1]), up(a[j], y[1]), up(b[j], y[1]), up(b[i], y[1])], [[l, 0.0], [l + w, 0.0], [l + w, dd], [l, dd]], Vec3::Y, m, [1.0; 4]);
        k.quad_uv([up(a[i], y[0]), up(a[j], y[0]), up(b[j], y[0]), up(b[i], y[0])], [[l, 0.0], [l + w, 0.0], [l + w, dd], [l, dd]], -Vec3::Y, m, [0.6; 4]);
        l += w;
    }
}

/// A thin upright band at `d` out of the wall, seen from both sides (balcony rails).
fn rail_band(k: &mut Kb, p: &[Vec2], d: f32, y: [f32; 2], m: &Mat) {
    let b = grown(p, d);
    let c = grown(p, d - 0.04);
    for i in 0..p.len() {
        let j = (i + 1) % p.len();
        if b[i].distance(b[j]) < 0.02 {
            continue;
        }
        let n = up(out(b[i], b[j]), 0.0);
        let w = b[i].distance(b[j]);
        let uv = [[0.0, y[0]], [w, y[0]], [w, y[1]], [0.0, y[1]]];
        k.quad_uv([up(b[i], y[0]), up(b[j], y[0]), up(b[j], y[1]), up(b[i], y[1])], uv, n, m, [1.0; 4]);
        k.quad_uv([up(c[i], y[0]), up(c[j], y[0]), up(c[j], y[1]), up(c[i], y[1])], uv, -n, m, [0.8; 4]);
    }
}

/// The clear glass under such a rail: one face is seen from both sides.
fn glass_band(k: &mut Kb, p: &[Vec2], d: f32, y: [f32; 2], m: &Mat) {
    let b = grown(p, d);
    for i in 0..p.len() {
        let j = (i + 1) % p.len();
        let w = b[i].distance(b[j]);
        if w > 0.02 {
            k.quad_uv([up(b[i], y[0]), up(b[j], y[0]), up(b[j], y[1]), up(b[i], y[1])], [[0.0, y[0]], [w, y[0]], [w, y[1]], [0.0, y[1]]], up(out(b[i], b[j]), 0.0), m, [1.0; 4]);
        }
    }
}

/// The roof of a tier: a deck behind a parapet with a coping.
fn deck(k: &mut Kb, t: &T, p: &[Vec2], y: f32, par: f32, m: &Mat, wall: &Mat) {
    sheet(k, p, y, true, m);
    if t.far || par < 0.05 {
        return;
    }
    let inner = grown(p, -0.3);
    for i in 0..p.len() {
        let j = (i + 1) % p.len();
        let n = up(out(p[i], p[j]), 0.0);
        let w = p[i].distance(p[j]);
        if w < 0.02 {
            continue;
        }
        let uv = [[0.0, 0.0], [w, 0.0], [w, par], [0.0, par]];
        k.quad_uv([up(p[i], y), up(p[j], y), up(p[j], y + par), up(p[i], y + par)], uv, n, wall, [1.0; 4]);
        k.quad_uv([up(inner[i], y), up(inner[j], y), up(inner[j], y + par), up(inner[i], y + par)], uv, -n, wall, [0.6, 0.6, 1.0, 1.0]);
    }
    ledge(k, p, [-0.34, 0.06], [y + par, y + par + 0.1], wall);
}

/// Uprights standing out of every wall of a plan, about `every` metres apart (and one at each end when `ends`).
#[allow(clippy::too_many_arguments)]
fn fins(k: &mut Kb, t: &T, p: &[Vec2], y: [f32; 2], every: f32, w: f32, d: f32, m: &Mat) {
    if t.far {
        return;
    }
    for (f, len) in walls(p).into_iter().filter(|x| x.1 > w * 1.2) {
        let n = (len / every).round().max(1.0) as usize;
        for i in 0..=n {
            let u = (i as f32 / n as f32 * len).clamp(w * 0.5, len - w * 0.5);
            bar(k, &f, [u - w * 0.5, u + w * 0.5], y, [0.0, d], m);
        }
    }
}

/// Floor edges round a plan every `every` storeys.
fn bands(k: &mut Kb, t: &T, p: &[Vec2], floors: std::ops::Range<u32>, every: usize, th: f32, d: f32, m: &Mat) {
    if t.far {
        return;
    }
    for i in floors.step_by(every.max(1)) {
        let y = t.y(i as f32);
        ledge(k, p, [0.0, d], [y - th * 0.5, y + th * 0.5], m);
    }
}

// ------------------------------------------------------------------ tops

fn metal(c: [f32; 3]) -> Mat {
    // (layer 2: flat panels, no seams)
    Mat::new(M_METAL, c).layer(2)
}

/// Machines, a lift head, a window-cleaning crane and aerials on a roof.
fn plant(k: &mut Kb, t: &T, c: Vec2, h: Vec2, y: f32, r: &mut R) {
    let grey = metal([0.62, 0.63, 0.64]);
    let lift = Vec2::new((h.x * 0.36).min(6.0), (h.y * 0.28).min(5.0));
    let at = c + Vec2::new(h.x * r.range(-0.2, 0.2), h.y * 0.25);
    let lh = r.range(3.2, 5.0);
    cuboid(k, [at.x - lift.x, at.x + lift.x], [y, y + lh], [at.y - lift.y, at.y + lift.y], &Mat::new(M_CONCRETE, [0.66, 0.65, 0.63]));
    if t.far || h.min_element() < 4.0 {
        return;
    }
    let dark = metal([0.17, 0.17, 0.18]);
    // cooling towers in a row
    let n = ((h.x * 2.0 - 4.0) / 3.6).clamp(1.0, 5.0) as usize;
    for i in 0..n {
        let x = c.x + (i as f32 - (n as f32 - 1.0) * 0.5) * 3.4;
        let z = c.y - h.y * 0.45;
        cuboid(k, [x - 1.35, x + 1.35], [y + 0.3, y + 2.5], [z - 1.2, z + 1.2], &grey.layer(1));
        lathe(k, Vec3::new(x, 0.0, z), &[(1.05, y + 2.5), (1.05, y + 2.95), (0.85, y + 2.95), (0.1, y + 2.7)], 10, 0.0, false, true, &dark);
    }
    if t.tall {
        // the crane that lowers the cradle for the windows: a base, a mast and a jib over the edge
        let b = Vec3::new(c.x + h.x * 0.55, y, c.y + h.y * 0.5);
        k.aabb(b + Vec3::new(-0.9, 0.2, -1.3), b + Vec3::new(0.9, 1.7, 1.3), &Mat::new(M_PAINT, [0.86, 0.87, 0.86]));
        k.beam(b + Vec3::Y * 1.7, b + Vec3::Y * 3.6, Vec3::X, 0.45, 0.45, &grey);
        let tip = b + Vec3::new((h.x * 0.55).min(9.0), 4.4, 0.0);
        k.beam(b + Vec3::new(-1.6, 3.4, 0.0), tip, Vec3::Z, 0.4, 0.35, &grey);
    }
    for _ in 0..2 {
        let (x, z) = (c.x + h.x * r.range(-0.7, 0.7), c.y + h.y * r.range(-0.2, 0.7));
        k.beam(Vec3::new(x, y, z), Vec3::new(x, y + lh + r.range(1.5, 5.0), z), Vec3::X, 0.09, 0.09, &grey);
    }
}

/// Lights that warn aircraft, on the highest points of tall towers (they shine after dark).
fn beacon(k: &mut Kb, t: &T, p: Vec3) {
    if !t.far && t.tall {
        k.aabb(p - Vec3::new(0.22, 0.0, 0.22), p + Vec3::new(0.22, 0.45, 0.22), &Mat::new(M_GLOW, [1.0, 0.08, 0.04]).layer(64 + 60));
    }
}

/// A line of light round a plan, on after dark.
fn halo(k: &mut Kb, t: &T, p: &[Vec2], y: f32, c: [f32; 3]) {
    if !t.far {
        ledge(k, p, [0.0, 0.1], [y, y + 0.3], &Mat::new(M_GLOW, c).layer(64 + 14));
    }
}

/// A mast on a tower: a tapering tube in stages, or a lattice with drums.
fn mast(k: &mut Kb, t: &T, c: Vec2, y: f32, h: f32, lattice: bool) {
    let (red, white) = (Mat::new(M_PAINT, [0.7, 0.1, 0.07]), Mat::new(M_PAINT, [0.88, 0.88, 0.86]));
    if lattice {
        let n = 7;
        for i in 0..n {
            let (a, b) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
            let w = |q: f32| 0.95 * (1.0 - q) + 0.12;
            square(k, up(c, 0.0), &[(w(a) * 0.8, y + h * a), (w(b) * 0.8, y + h * b)], i + 1 == n, if i % 2 == 0 { &red } else { &white });
            if !t.far && i < 4 {
                lathe(k, up(c, 0.0), &[(w(a) + 0.35, y + h * a + 1.0), (w(a) + 0.35, y + h * a + 2.2)], 8, 0.0, true, true, &white);
            }
        }
    } else {
        lathe(k, up(c, 0.0), &[(1.1, y), (0.75, y + h * 0.34), (0.48, y + h * 0.35), (0.4, y + h * 0.68), (0.2, y + h * 0.69), (0.08, y + h)], 8, 0.0, true, true, &metal([0.76, 0.77, 0.79]));
    }
    beacon(k, t, up(c, y + h));
}

/// The common flat top: a screen of louvres round the plant, sometimes with a light line, a helipad or a mast.
#[allow(clippy::too_many_arguments)]
fn flat_top(k: &mut Kb, t: &mut T, p: &Plan, y: f32, spire: f32, sk: &Skin, wall: &Mat, r: &mut R) {
    deck(k, t, p, y, 1.1, &Mat::new(M_ROOFING, [0.5, 0.49, 0.47]), wall);
    let (lo, hi) = p.iter().fold((Vec2::MAX, Vec2::MIN), |(a, b), q| (a.min(*q), b.max(*q)));
    let (c, h) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
    let kind = r.f();
    let sh = t.fh * if t.tall { 1.7 } else { 1.0 };
    if spire > 0.0 {
        let q: Plan = p.iter().map(|q| c + (*q - c) * 0.62).collect();
        upright(k, t, &sk.with(LOUVRE), &q, [y, y + sh]);
        sheet(k, &q, y + sh, true, wall);
        mast(k, t, c, y + sh, spire, r.chance(0.35));
    } else if kind < 0.45 {
        // the screen set in from the edge, open above
        let q: Plan = p.iter().map(|q| c + (*q - c) * 0.84).collect();
        upright(k, t, &sk.with(LOUVRE), &q, [y, y + sh]);
        deck(k, t, &q, y + sh - 0.8, 0.0, &Mat::new(M_ROOFING, [0.4, 0.39, 0.38]), wall);
        if t.tall && h.min_element() > 11.0 {
            // a landing pad
            let py = y + sh + 0.6;
            lathe(k, up(c, 0.0), &[(8.5, py), (9.2, py + 0.35)], 20, 0.0, true, true, &Mat::new(M_CONCRETE, [0.5, 0.5, 0.5]));
            if !t.far {
                let w = Mat::new(M_PAINT, [0.9, 0.9, 0.88]);
                for x in [-1.6f32, 1.2] {
                    cuboid(k, [c.x + x, c.x + x + 0.4], [py + 0.35, py + 0.39], [c.y - 2.0, c.y + 2.0], &w);
                }
                cuboid(k, [c.x - 1.2, c.x + 1.2], [py + 0.35, py + 0.38], [c.y - 0.2, c.y + 0.2], &w);
                for i in 0..8 {
                    let a = i as f32 / 8.0 * TAU;
                    let q = c + Vec2::from_angle(a) * 8.3;
                    k.beam(up(q, y), up(q, py), Vec3::X, 0.3, 0.3, &metal([0.5, 0.51, 0.52]));
                }
            }
        } else {
            plant(k, t, c, h * 0.8, y + sh - 0.8, r);
        }
        halo(k, t, &q, y + sh, [1.0, 0.86, 0.6]);
    } else {
        plant(k, t, c, h, y, r);
    }
    for q in [p[0], p[p.len() / 2]] {
        beacon(k, t, up(q * 0.98, y + 1.2));
    }
}

// ------------------------------------------------------------------ the street

/// The floors on the street: a lobby behind columns, and over it a base of one or more storeys (its own facing).
/// Returns the storeys it takes.
fn base(k: &mut Kb, c: &Cx, st: &Style, t: &T, storeys: u32, sk: &Skin, col: &Mat) -> u32 {
    // (its own chance: the tower above must come out the same in the far shape, which has no base to draw)
    let r = &mut R(c.s.seed.wrapping_mul(0xA24B_AED4_963E_E407) | 1);
    let fh = c.fh;
    let hall = if storeys == 0 { 1 } else { storeys }.min(c.floors - 1).max(1);
    let p = boxed(c.x, c.z);
    let y = hall as f32 * fh;
    if t.far {
        let mut t = T { face: t.face, ..*t };
        upright(k, &mut t, sk, &p, [0.0, y]);
        sheet(k, &p, y, true, &Mat::new(M_ROOFING, [0.5, 0.49, 0.46]));
        return hall;
    }
    lobby(k, st, c.s, c.x, c.z, fh, col, Some((*col, if matches!(col.id, M_STONE | M_BRICK) { 0 } else { 1 + (r.f() * 4.0) as u32 })));
    if hall > 1 {
        let mut b = T { face: t.face + 311.0, ..*t };
        upright(k, &mut b, sk, &p, [fh, y]);
        ledge(k, &p, [0.0, 0.14], [fh - 0.05, fh + 0.4], col);
        ledge(k, &p, [0.0, 0.2], [y - 0.35, y], col);
    }
    let green = matches!(st.age, Age::Future) || (t.built > 1990 && r.chance(0.5)) || c.s.category == "residential";
    let m = if green { Mat::new(M_GREEN, [0.3, 0.45, 0.22]) } else { Mat::new(M_ROOFING, [0.52, 0.51, 0.48]) };
    deck(k, t, &p, y, 1.0, &m, col);
    hall
}

// ------------------------------------------------------------------ the designs

/// Draw the tower of a spec; `far`: its shape and skin only.
pub(super) fn tower(k: &mut Kb, c: &Cx, r: &mut R, far: bool) {
    let s = c.s;
    let homes = s.category == "residential" || c.is(&["hotel"]);
    let year = if s.year != 0 { s.year } else { match c.st.age { Age::Future => 2080, Age::Victorian => 1900, Age::Classic | Age::Old => 1925, Age::Modern => 2020 } };
    let known = s.params.iter().find(|p| p.0 == "design").map(|p| p.1 as usize).filter(|d| *d < skyline::DESIGNS.len());
    let kind = if s.form == "green_tower" { 13 } else { known.unwrap_or_else(|| skyline::by_seed(s.seed, year, c.floors, homes)) };
    let des = &skyline::DESIGNS[kind];
    let built = s.p("built", des.years[1].min(year).max(des.years[0]) as f32) as i32;
    let mut st = c.st.clone();
    st.lite = true;
    st.shutter = None;
    st.quoins = false;
    st.frame = metal([0.25, 0.26, 0.28]);
    st.glass_tint = Vec3::new(0.55, 0.63, 0.66);
    let warm = matches!(s.region.as_str(), "middle_east" | "mediterranean" | "south_asia");
    let mut t = T { far, fh: c.fh, y0: 0.0, n: 1, h: Vec2::new(c.w, c.d) * 0.5, face: (s.seed % 1500) as f32, built, tall: c.body > 95.0 };
    let spire = s.p("spire_m", 0.0).min(c.body * 0.32) * (c.floors > 34) as u32 as f32;
    let hotel = homes && s.category != "residential";

    // the glass and metals of its years
    let glass = if built < 1965 { r.pick(&[CLEAR, GREEN, BRONZE]) } else if built < 1990 { r.pick(&[BRONZE, BLACK, SILVER, GOLD, BLUE, GREEN, BRONZE]) } else if built < 2005 { r.pick(&[BLUE, GREEN, SILVER, CLEAR, BLUE]) } else { r.pick(&[CLEAR, WHITE, BLUE, CLEAR, SILVER, GREEN]) };
    let alloy = if built < 1985 { r.pick(&[[0.17, 0.13, 0.1], [0.08, 0.085, 0.09], [0.66, 0.67, 0.68], [0.55, 0.5, 0.42]]) } else { r.pick(&[[0.76, 0.78, 0.8], [0.9, 0.9, 0.89], [0.3, 0.32, 0.35], [0.7, 0.64, 0.54], [0.5, 0.54, 0.58]]) };
    let stone = if warm { r.pick(&[[0.84, 0.77, 0.64], [0.88, 0.84, 0.76], [0.76, 0.64, 0.5]]) } else { r.pick(&[[0.8, 0.74, 0.63], [0.62, 0.46, 0.41], [0.56, 0.55, 0.53], [0.84, 0.81, 0.75], [0.46, 0.28, 0.23], [0.7, 0.6, 0.47]]) };
    let brick = if warm { r.pick(&[[0.82, 0.74, 0.6], [0.86, 0.82, 0.74]]) } else { r.pick(&[[0.52, 0.26, 0.19], [0.68, 0.54, 0.38], [0.6, 0.36, 0.25], [0.74, 0.7, 0.62], [0.42, 0.26, 0.21]]) };
    let cement = r.pick(&[[0.72, 0.7, 0.66], [0.62, 0.61, 0.58], [0.8, 0.77, 0.7], [0.7, 0.62, 0.52]]);
    // (large walls in full colour look painted: weathered stone is greyer)
    let quiet = |c: [f32; 3], k: f32| c.map(|x| x + ((c[0] + c[1] + c[2]) / 3.0 - x) * k);
    let (stone, brick, cement) = (quiet(stone, 0.45), quiet(brick, 0.2), quiet(cement, 0.4));
    let white = [0.9, 0.9, 0.88];
    let sill = Mat::new(M_STONE, stone);
    let metal_of = metal(alloy);

    // each design: what stands on the street, then the body
    macro_rules! stand {
        ($storeys:expr, $sk:expr, $col:expr, $inset:expr) => {{
            let hall = base(k, c, &st, &t, $storeys, &$sk, &$col);
            t.y0 = hall as f32 * c.fh;
            t.n = c.floors - hall;
            t.h = Vec2::new(c.w, c.d) * 0.5 - Vec2::splat($inset).min(Vec2::new(c.w, c.d) * 0.16);
        }};
    }
    let n = |f: f32, t: &T| (t.n as f32 * f).round().clamp(1.0, t.n as f32);

    match des.name {
        "international" => {
            // a plain box of glass and metal on its columns, with fins from foot to top
            let sk = Skin::new(GRID, glass, r.pick(&[S_BLACK, S_GREY, S_BRONZE, S_BLUE, S_GREEN, S_SHADE]), 0, alloy);
            stand!(1, sk, metal_of, 0.5);
            let p = rect(t.h);
            let (a, b) = (t.y0, t.top());
            let louvres = [n(0.5, &t), t.n as f32 - 1.0];
            let mut y = a;
            for (i, l) in louvres.iter().enumerate() {
                if i == 0 && t.n < 24 {
                    continue;
                }
                upright(k, &mut t, &sk, &p, [y, a + l * c.fh]);
                y = a + (l + 1.0) * c.fh;
                upright(k, &mut t, &sk.with(LOUVRE), &p, [y - c.fh, y]);
            }
            fins(k, &t, &p, [a, b], if r.chance(0.5) { 1.5f32.max(t.h.x * 8.0 / 110.0) } else { 4.5 }, 0.12, r.range(0.2, 0.45), &metal_of);
            flat_top(k, &mut t, &p, b, spire, &sk, &metal_of, r);
        }
        "deco" => deco(k, c, &st, &mut t, stone, brick, spire, r),
        "bundled_tubes" => {
            // nine square tubes that stop at different heights
            let sk = Skin::new(GRID, r.pick(&[BLACK, BRONZE]), S_BLACK, 1, r.pick(&[[0.07, 0.07, 0.075], [0.16, 0.12, 0.09]]));
            stand!(3, sk, metal([0.12, 0.12, 0.13]), 1.5);
            let q = t.h * 2.0 / 3.0;
            let total = t.n as f32;
            let hs: Vec<f32> = {
                let plans: [[f32; 9]; 3] = [[0.45, 0.8, 0.62, 0.8, 1.0, 1.0, 0.62, 0.8, 0.45], [0.55, 0.55, 0.78, 1.0, 1.0, 0.78, 0.55, 0.78, 0.55], [0.7, 1.0, 0.5, 0.85, 1.0, 0.85, 0.5, 1.0, 0.7]];
                r.pick(&plans).iter().map(|f| (f * total).round().max(2.0)).collect()
            };
            let roof = Mat::new(M_ROOFING, [0.32, 0.32, 0.32]);
            let x = |i: i32| -t.h.x + i as f32 * q.x;
            let z = |i: i32| -t.h.y + i as f32 * q.y;
            let (x, z): (Vec<f32>, Vec<f32>) = ((0..4).map(x).collect(), (0..4).map(z).collect());
            let high = |i: i32, j: i32| if (0..3).contains(&i) && (0..3).contains(&j) { hs[(j * 3 + i) as usize] } else { 0.0 };
            for j in 0..3i32 {
                for i in 0..3i32 {
                    let me = high(i, j);
                    let p = boxed([x[i as usize], x[i as usize + 1]], [z[j as usize], z[j as usize + 1]]);
                    for (e, (di, dj)) in [(0, -1), (1, 0), (0, 1), (-1, 0)].into_iter().enumerate() {
                        let from = high(i + di, j + dj);
                        if from >= me {
                            continue;
                        }
                        let (a, b) = (p[e], p[(e + 1) % 4]);
                        let (y0, y1) = (t.y(from), t.y(me));
                        body(k, &mut t, &sk, &[(vec![a, b], y0), (vec![a, b], y1)], Lay::Bays);
                        if !far {
                            let l = a.distance(b);
                            let f = Fr::new(up(a, 0.0), up((b - a) / l, 0.0));
                            let m = (l / 4.5).round().max(1.0) as usize;
                            for g in 0..=m {
                                let u = (g as f32 / m as f32 * l).clamp(0.2, l - 0.2);
                                bar(k, &f, [u - 0.2, u + 0.2], [y0, y1], [0.0, 0.3], &metal([0.1, 0.1, 0.105]));
                            }
                            // belts of louvres at the plant floors
                            for q in [0.3f32, 0.62, 0.97] {
                                let y = t.y((q * total).round());
                                if y > y0 + 1.0 && y < y1 - 1.0 {
                                    slab(k, &f, [0.0, l], [y - c.fh * 0.9, y + c.fh * 0.9], [0.0, 0.34], &metal([0.05, 0.05, 0.055]).layer(1));
                                }
                            }
                        }
                    }
                    sheet(k, &p, t.y(me), true, &roof);
                }
            }
            let top = t.top();
            let c0 = Vec2::new((x[1] + x[2]) * 0.5, (z[1] + z[2]) * 0.5);
            plant(k, &t, c0, q * 0.42, top, r);
            if c.floors > 40 {
                let h = spire.max(c.body * 0.14);
                for d in [-0.25f32, 0.25] {
                    mast(k, &t, c0 + Vec2::new(q.x * d, 0.0), top + 3.0, h * (1.0 + d * 0.2), true);
                }
            }
        }
        "crystal" => {
            // glass facets that lean in, cut at a slant over the top
            let sk = Skin::new(SHEER, r.pick(&[CLEAR, BLUE, SILVER, WHITE]), S_SHADE, 1, [0.8, 0.82, 0.84]);
            stand!(2, sk.with(GRID), metal_of, 0.6);
            let lean = r.range(0.22, 0.5);
            let cut = t.h.min_element() * r.range(0.25, 0.5);
            let foot = chamfered(t.h, cut * 0.35);
            let top = t.top();
            let head = chamfered(t.h * (1.0 - lean), cut * (1.0 - lean));
            // each facet has its own height at the top
            let mut hs: Vec<f32> = (0..8).map(|_| r.range(0.02, 0.12) * c.body).collect();
            // (the cut corners as high as the lower face beside them)
            let cut_face = |i: usize| foot[i].distance(foot[(i + 1) % 8]) < cut;
            for i in (0..8).filter(|i| cut_face(*i)) {
                hs[i] = hs[(i + 1) % 8].min(hs[(i + 7) % 8]);
            }
            let n = 8;
            let deck_y = top - c.fh;
            let low = t.y0;
            let at = |y: f32| -> Plan { foot.iter().zip(&head).map(|(a, b)| a.lerp(*b, (y - low) / (top - low))).collect() };
            for i in 0..n {
                let j = (i + 1) % n;
                let y1 = top + hs[i];
                let q = at(y1);
                body(k, &mut t, &sk, &[(vec![foot[i], foot[j]], low), (vec![q[i], q[j]], y1)], Lay::Cut);
                // the back of the glass over the roof
                let d = at(deck_y);
                let o = out(foot[i], foot[j]) * 0.25;
                k.quad_uv([up(d[i] - o, deck_y), up(d[j] - o, deck_y), up(q[j] - o, y1), up(q[i] - o, y1)], [[0.0, 0.0], [4.0, 0.0], [4.0, 9.0], [0.0, 9.0]], up(-o * 4.0, 0.0), &metal([0.5, 0.53, 0.56]), [0.7, 0.7, 1.0, 1.0]);
                if !far {
                    k.beam(up(foot[i], t.y0), up(q[i], y1.min(top + hs[(i + n - 1) % n])), up(out(foot[i], foot[j]), 0.0), 0.22, 0.22, &metal([0.82, 0.84, 0.86]));
                }
            }
            let d = grown(&at(deck_y), -0.3);
            sheet(k, &d, deck_y, true, &Mat::new(M_ROOFING, [0.4, 0.4, 0.4]));
            plant(k, &t, Vec2::ZERO, t.h * (1.0 - lean) * 0.7, deck_y, r);
            if spire > 0.0 {
                mast(k, &t, Vec2::ZERO, deck_y, spire + c.body * 0.08, false);
            }
        }
        "twisted" => {
            // every floor turned a little on the one below
            let sk = if homes { Skin::new(HOMES, r.pick(&[CLEAR, WHITE, BLUE]), S_WHITE, 1, white) } else { Skin::new(r.pick(&[GRID, RIBBON]), glass, S_SHADE, 1, r.pick(&[white, alloy])) };
            stand!(2, sk, Mat::new(M_CONCRETE, white), 0.0);
            let turn = (s.p("twist_deg", 0.0).max(r.range(45.0, 95.0))).to_radians() * if s.seed % 2 == 0 { 1.0 } else { -1.0 };
            // (the corners stay inside the plot as it turns)
            let m = t.h.min_element();
            let ratio = (t.h.max_element() / m).min(1.18);
            let long = if t.h.x > t.h.y { Vec2::new(ratio, 1.0) } else { Vec2::new(1.0, ratio) };
            let half = long * m * 0.76;
            let plan = rounded(half, half.min_element() * r.range(0.25, 0.45), if far { 1 } else { 3 });
            let thin = r.range(0.0, 0.2);
            let step = if far { 6 } else { 1 };
            let fl: Vec<u32> = (0..t.n).step_by(step).chain([t.n]).collect();
            let rings: Vec<(Plan, f32)> = fl.iter().map(|i| { let q = *i as f32 / t.n as f32; (turned(&scaled(&plan, Vec2::splat(1.0 - thin * q)), turn * q), t.y(*i as f32)) }).collect();
            body(k, &mut t, &sk, &rings, Lay::Round);
            if !far {
                let edge = Mat::new(M_PAINT, white);
                let every = if homes { 1 } else { 2 };
                for (p, y) in rings.iter().step_by(every) {
                    ledge(k, p, [-0.2, if homes { 0.75 } else { 0.35 }], [y - 0.14, y + 0.14], &edge);
                }
            }
            let (p, y) = rings.last().unwrap().clone();
            let sk = Skin::new(LOUVRE, SILVER, S_GREY, 1, alloy);
            flat_top(k, &mut t, &p, y, spire, &sk, &metal_of, r);
        }
        "cylinder" => {
            let sk = if homes { Skin::new(HOMES, r.pick(&[CLEAR, BLUE, BRONZE]), S_SAME, 1, r.pick(&[white, cement])) } else { Skin::new(r.pick(&[GRID, RIBBON, SHEER, PIERS]), glass, r.pick(&[S_SHADE, S_GREY, S_WHITE]), 0, alloy) };
            stand!(if s.seed % 3 == 0 { 3 } else { 2 }, sk.with(RIBBON), Mat::new(M_CONCRETE, cement), 0.8);
            let seg = if far { 16 } else { 32 };
            // round, or an oval on a long plot
            let h = if t.h.max_element() > t.h.min_element() * 1.3 { t.h } else { Vec2::splat(t.h.min_element()) };
            let p = ellipse(h, seg);
            let (a, b) = (t.y0, t.top());
            let crown = r.f();
            let up_to = if crown < 0.4 && t.n > 14 { t.y(t.n as f32 - 3.0) } else { b };
            body(k, &mut t, &sk, &[(p.clone(), a), (p.clone(), up_to)], Lay::Round);
            if homes && !far {
                // round balconies, open in turn
                let (rail, pane) = (metal([0.42, 0.44, 0.45]), clear_glass());
                let deep = 1.3;
                let few = if t.n > 46 { ellipse(h, 24) } else { p.clone() };
                for i in 0..((up_to - a) / c.fh) as u32 {
                    let y = t.y(i as f32);
                    ledge(k, &few, [-0.1, deep], [y - 0.1, y + 0.1], &Mat::new(M_CONCRETE, if warm { [0.85, 0.8, 0.7] } else { white }));
                    glass_band(k, &few, deep - 0.05, [y + 0.1, y + 1.06], &pane);
                    rail_band(k, &few, deep - 0.05, [y + 1.06, y + 1.12], &rail);
                }
            } else {
                bands(k, &t, &p, 0..((up_to - a) / c.fh) as u32 + 1, if t.n > 40 { 2 } else { 1 }, 0.3, 0.22, &metal_of);
            }
            if up_to < b {
                // a restaurant or an observation floor stands out under the roof
                let w = grown(&p, 1.4);
                body(k, &mut t, &sk, &[(p.clone(), up_to), (w.clone(), up_to + c.fh * 0.7)], Lay::Round);
                body(k, &mut t, &sk.with(SHEER), &[(w.clone(), up_to + c.fh * 0.7), (w.clone(), b)], Lay::Round);
                halo(k, &t, &w, b - 0.4, [1.0, 0.9, 0.7]);
                flat_top(k, &mut t, &w, b, spire, &sk, &metal_of, r);
            } else {
                flat_top(k, &mut t, &p, b, spire, &sk, &metal_of, r);
            }
        }
        "octagon" => {
            // square at the foot, square turned by 45 degrees at the top, eight tall triangles between
            let sk = Skin::new(SHEER, r.pick(&[BLUE, SILVER, CLEAR]), S_SHADE, 1, [0.78, 0.8, 0.82]);
            stand!(3, Skin::new(PANELS, WHITE, S_GREY, 1, [0.8, 0.82, 0.83]), metal([0.74, 0.76, 0.78]), 0.4);
            let (h, a, b) = (t.h, t.y0, t.top());
            let g = r.range(0.0, 0.3);
            let mids = [Vec2::new(0.0, -h.y), Vec2::new(h.x, 0.0), Vec2::new(0.0, h.y), Vec2::new(-h.x, 0.0)].map(|p| p * (1.0 - g * 0.3));
            let f = rect(h);
            let (mut lo, mut hi) = (vec![], vec![]);
            for i in 0..4 {
                // corner, then the middle of the side after it
                lo.extend([f[i], f[i]]);
                hi.extend([mids[(i + 3) % 4], mids[i]]);
            }
            // (each corner of the foot opens into an edge at the top)
            body(k, &mut t, &sk, &[(lo.clone(), a), (hi.clone(), b)], Lay::Cut);
            if !far {
                let edge = metal([0.85, 0.87, 0.88]);
                for i in 0..4 {
                    k.beam(up(f[i], t.y0), up(mids[(i + 3) % 4], b), up(f[i].normalize(), 0.0), 0.3, 0.3, &edge);
                    k.beam(up(f[i], t.y0), up(mids[i], b), up(f[i].normalize(), 0.0), 0.3, 0.3, &edge);
                }
            }
            let p: Plan = mids.to_vec();
            deck(k, &t, &p, b, 4.0, &Mat::new(M_ROOFING, [0.45, 0.45, 0.45]), &metal([0.7, 0.72, 0.74]));
            halo(k, &t, &p, b + 3.4, [0.8, 0.9, 1.0]);
            plant(k, &t, Vec2::ZERO, h * 0.5, b, r);
            let sp = if c.floors > 34 { spire.max(c.body * 0.18) } else { 0.0 };
            if sp > 0.0 {
                lathe(k, Vec3::ZERO, &[(h.min_element() * 0.42, b + 5.0), (h.min_element() * 0.42, b + 6.0)], 20, 0.0, true, true, &metal([0.8, 0.82, 0.84]));
                mast(k, &t, Vec2::ZERO, b + 4.0, sp, false);
            }
        }
        "postmodern" => {
            // stone and glass, corners bitten out, a proper roof
            let sk = Skin::new(r.pick(&[PIERS, PUNCHED, MASONRY]), glass, r.pick(&[S_SAME, S_SHADE, S_BRONZE, S_GREEN]), 1, stone);
            stand!(3, sk.with(PUNCHED), sill, 1.2);
            let bite = t.h * r.range(0.14, 0.26);
            let shape = r.f();
            let full = if shape < 0.6 { notched(t.h, bite) } else { chamfered(t.h, bite.min_element() * 1.3) };
            let tiers = if t.n > 20 { 3 } else { 2 };
            let mut y = t.y0;
            let cuts: [f32; 3] = if tiers == 3 { [0.68, 0.88, 1.0] } else { [0.8, 1.0, 1.0] };
            for i in 0..tiers {
                let p = if i == 0 { full.clone() } else { scaled(&full, Vec2::splat(1.0 - 0.14 * i as f32)) };
                let to = t.y(n(cuts[i], &t));
                upright(k, &mut t, &sk, &p, [y, to]);
                if !far {
                    ledge(k, &p, [0.0, 0.35], [to - 0.9, to - 0.2], &sill);
                    ledge(k, &p, [0.0, 0.2], [y + 0.02, y + 0.5], &sill);
                    // the bay in the middle of each side: a strip of glass the whole way up
                    for (f, len) in walls(&p).into_iter().filter(|w| w.1 > 9.0) {
                        for u in [len * 0.36, len * 0.64] {
                            bar(k, &f, [u - 0.45, u + 0.45], [y, to - 0.9], [0.0, 0.4], &sill);
                        }
                    }
                }
                deck(k, &t, &p, to, 1.0, &Mat::new(M_ROOFING, [0.5, 0.49, 0.46]), &sill);
                y = to;
            }
            let h = t.h * (1.0 - 0.14 * (tiers - 1) as f32) * 0.78;
            let roof = r.pick(&[[0.38, 0.55, 0.49], [0.33, 0.35, 0.38], [0.46, 0.36, 0.28], [0.28, 0.31, 0.35]]);
            // (metal layer 4: trays with battens; one smooth sheet would flash white in the sun)
            let roof = Mat::new(M_METAL, roof).layer(4);
            let box_ = rect(h);
            let ch = c.fh * 1.6;
            upright(k, &mut t, &sk, &box_, [y, y + ch]);
            ledge(k, &box_, [-0.1, 0.5], [y + ch - 0.2, y + ch + 0.3], &sill);
            let y = y + ch + 0.3;
            match (r.f() * 4.0) as u32 {
                0 => {
                    // a pyramid
                    let q = h.min_element() * r.range(1.2, 2.0);
                    cone_on(k, &box_, y, y + q, &roof);
                    mast(k, &t, Vec2::ZERO, y + q - 1.0, (q * 0.45).max(5.0), false);
                }
                1 => {
                    // a gable with a round notch, as a chest of drawers has
                    let q = h.x * 0.7;
                    for sd in [1.0f32, -1.0] {
                        let f = [Vec3::new(-h.x, y, h.y * sd), Vec3::new(h.x, y, h.y * sd), Vec3::new(0.0, y + q, h.y * sd)];
                        k.tri_uv(f, [[0.0, 0.0], [h.x * 2.0, 0.0], [h.x, q]], Vec3::Z * sd, &sill);
                        let nn = Vec3::new(sd * q, h.x, 0.0).normalize();
                        k.quad_uv([Vec3::new(h.x * sd, y, -h.y), Vec3::new(h.x * sd, y, h.y), Vec3::new(0.0, y + q, h.y), Vec3::new(0.0, y + q, -h.y)], [[0.0, 0.0], [h.y * 2.0, 0.0], [h.y * 2.0, q], [0.0, q]], nn, &roof, [1.0; 4]);
                        if !far {
                            let f = Fr::new(Vec3::new(h.x * sd, 0.0, h.y * sd), Vec3::X * -sd);
                            disc(k, f.at(h.x, y + q * 0.42, 0.06), f.t, Vec3::Y, f.n, q * 0.24, 24, &Mat::new(M_PAINT, [0.05, 0.07, 0.09]));
                            ring(k, f.at(h.x, y + q * 0.42, 0.0), f.t, Vec3::Y, f.n, q * 0.24, 0.5, 0.25, 24, &sill);
                        }
                    }
                }
                2 => {
                    // steps to a lantern
                    let mut y = y;
                    for i in 1..5 {
                        let p = rect(h * (1.0 - i as f32 * 0.18));
                        upright(k, &mut t, &sk.with(PIERS), &p, [y, y + c.fh]);
                        sheet(k, &p, y + c.fh, true, &roof);
                        y += c.fh;
                    }
                    halo(k, &t, &rect(h * 0.28), y - 0.5, [1.0, 0.82, 0.5]);
                    cone_on(k, &rect(h * 0.28), y, y + h.min_element() * 0.9, &roof);
                }
                _ => {
                    // a barrel vault
                    vault(k, [-h.x, h.x], [-h.y, h.y], y, h.x * 0.75, 0.0, 14, &roof, &metal([0.4, 0.4, 0.4]), None, Some(st.glass_tint));
                }
            }
        }
        "diagrid" => {
            // glass behind great crossed braces
            let braced = built < 1990;
            let sk = Skin::new(if braced { GRID } else { SHEER }, if braced { BLACK } else { r.pick(&[CLEAR, BLUE, WHITE]) }, S_SHADE, 1, if braced { [0.1, 0.1, 0.11] } else { [0.7, 0.72, 0.74] });
            let steel = metal(if braced { [0.09, 0.09, 0.1] } else { r.pick(&[white, [0.72, 0.74, 0.76], [0.35, 0.37, 0.4]]) });
            stand!(2, sk.with(GRID), steel, 0.7);
            let lean = if braced { 0.3 } else { r.range(0.0, 0.12) };
            let (foot, head) = (rect(t.h), rect(t.h * (1.0 - lean)));
            let (a, b) = (t.y0, t.top());
            body(k, &mut t, &sk, &[(foot.clone(), a), (head.clone(), b)], Lay::Cut);
            if !far || braced {
                let wide = t.h.max_element() * 2.0;
                let cells = if braced { 1 } else { (wide / 11.0).round().clamp(2.0, 4.0) as usize };
                let tall = wide / cells as f32 * if braced { 1.05 } else { 1.3 };
                let rows = ((b - a) / tall).round().clamp(2.0, 14.0) as usize;
                let w = if braced { 1.1 } else { 0.6 };
                for i in 0..4 {
                    let j = (i + 1) % 4;
                    let at = |u: f32, v: f32| {
                        let (p, q) = (foot[i].lerp(head[i], v), foot[j].lerp(head[j], v));
                        up(p.lerp(q, u), a + (b - a) * v)
                    };
                    let nn = (at(1.0, 0.0) - at(0.0, 0.0)).cross(at(0.0, 1.0) - at(0.0, 0.0)).normalize();
                    let nn = if nn.dot(up(out(foot[i], foot[j]), 0.0)) < 0.0 { -nn } else { nn };
                    let off = nn * 0.18;
                    for v in 0..rows {
                        let (v0, v1) = (v as f32 / rows as f32, (v + 1) as f32 / rows as f32);
                        for u in 0..cells {
                            let (u0, u1) = (u as f32 / cells as f32, (u + 1) as f32 / cells as f32);
                            let um = (u0 + u1) * 0.5;
                            if braced {
                                k.beam(at(u0, v0) + off, at(u1, v1) + off, nn, w, 0.5, &steel);
                                k.beam(at(u1, v0) + off, at(u0, v1) + off, nn, w, 0.5, &steel);
                            } else if v % 2 == 0 {
                                k.beam(at(u0, v0) + off, at(um, v1) + off, nn, w, 0.5, &steel);
                                k.beam(at(u1, v0) + off, at(um, v1) + off, nn, w, 0.5, &steel);
                            } else {
                                k.beam(at(um, v0) + off, at(u0, v1) + off, nn, w, 0.5, &steel);
                                k.beam(at(um, v0) + off, at(u1, v1) + off, nn, w, 0.5, &steel);
                            }
                        }
                        k.beam(at(0.0, v1) + off, at(1.0, v1) + off, nn, w * 0.7, 0.45, &steel);
                    }
                    k.beam(at(0.0, 0.0), at(0.0, 1.0), nn, w, w, &steel);
                }
            }
            let sp = if braced && c.floors > 44 { spire.max(c.body * 0.12) } else { spire };
            flat_top(k, &mut t, &head, b, sp, &sk, &steel, r);
        }
        "stacked" => {
            // boxes piled out of line, terraces between them
            let sk = if homes { Skin::new(HOMES, WHITE, S_WHITE, 1, white) } else { Skin::new(r.pick(&[PANELS, FRAMES, BLADES]), glass, r.pick(&[S_WHITE, S_GREY, S_SHADE]), 1, r.pick(&[white, alloy])) };
            stand!(2, sk.with(PANELS), Mat::new(M_CONCRETE, white), 0.0);
            let parts = (t.n / 7).clamp(2, 7);
            let half = t.h * 0.84;
            let play = t.h - half;
            let mut f = 0u32;
            let (mut o, mut prev) = (Vec2::ZERO, None::<Plan>);
            let edge = Mat::new(M_PAINT, if homes { white } else { alloy });
            for i in 0..parts {
                let to = if i + 1 == parts { t.n } else { f + ((t.n - f) as f32 / (parts - i) as f32 * r.range(0.75, 1.25)).round().max(2.0) as u32 }.min(t.n);
                if to == f {
                    break;
                }
                let next = Vec2::new(r.pick(&[-1.0f32, 1.0, 0.3]), r.pick(&[-1.0f32, 1.0, -0.2])) * play;
                o = if next.distance(o) < 1.0 { -next } else { next };
                let q = half * Vec2::new(r.range(0.86, 1.0), r.range(0.86, 1.0));
                let p: Plan = rect(q).iter().map(|v| *v + o).collect();
                let skin = if i % 2 == 1 && !homes { sk.with(GRID) } else { sk };
                let (y, yt) = (t.y(f as f32), t.y(to as f32));
                upright(k, &mut t, &skin, &p, [y, yt]);
                if prev.is_some() {
                    sheet(k, &p, y, false, &edge);
                }
                if !far {
                    ledge(k, &p, [0.0, 0.3], [y, y + 0.5], &edge);
                    ledge(k, &p, [0.0, 0.3], [yt - 0.4, yt + 0.1], &edge);
                }
                deck(k, &t, &p, yt, 1.1, &if i + 1 < parts { Mat::new(M_GREEN, [0.32, 0.47, 0.22]) } else { Mat::new(M_ROOFING, [0.5, 0.5, 0.48]) }, &edge);
                if i + 1 == parts {
                    plant(k, &t, o, q * 0.8, yt, r);
                }
                prev = Some(p);
                f = to;
            }
        }
        "wedge" => {
            // a box whose top is one long slope
            let sk = Skin::new(r.pick(&[RIBBON, GRID, BLADES]), glass, r.pick(&[S_WHITE, S_GREY, S_SAME]), 1, if s.seed % 2 == 0 { white } else { alloy });
            let col = Mat { id: M_METAL, col: sk.col, tint: false, layer: 0 };
            stand!(2, sk, col, 0.8);
            let h = t.h;
            let b = t.top();
            let back = s.seed % 4 < 2;
            let rise = (h.y * r.range(0.8, 1.7)).min((b - t.y0) * 0.35);
            let (lo, hi) = (b - rise, b);
            let p = rect(h);
            let foot = t.y0;
            upright(k, &mut t, &sk, &p, [foot, lo]);
            if !far {
                fins(k, &t, &[p[0], p[1], p[2], p[3]], [t.y0, lo], 9.0, 0.5, 0.35, &col);
            }
            // the head: a triangle on two sides, a wall on the high one, the slope over it
            let sd = if back { 1.0 } else { -1.0 };
            let (hz, lz) = (h.y * sd, -h.y * sd);
            for e in [1.0f32, -1.0] {
                let f = [Vec3::new(h.x * e, lo, hz), Vec3::new(h.x * e, lo, lz), Vec3::new(h.x * e, hi, hz)];
                k.tri_uv(f, [[0.0, 0.0], [h.y * 2.0, 0.0], [0.0, rise]], Vec3::X * e, &col);
            }
            let w = if back { vec![p[2], p[3]] } else { vec![p[0], p[1]] };
            body(k, &mut t, &sk, &[(w.clone(), lo), (w, hi)], Lay::Bays);
            let nn = Vec3::new(0.0, h.y * 2.0, -sd * rise).normalize();
            let len = (rise * rise + 4.0 * h.y * h.y).sqrt();
            // sheet metal with a raised edge all round, and in it solar panels or a glass roof on beams (M_SOLAR, layers 1 and 2)
            let rim = metal([0.4, 0.43, 0.46]);
            let edge = 1.4f32.min(h.x * 0.12);
            let mut slope = |x: f32, d: [f32; 2], up: f32, m: &Mat| {
                let at = |x: f32, d: f32| Vec3::new(x, lo + rise * d / len, lz + (hz - lz) * d / len) + nn * up;
                k.quad_uv([at(-x, d[0]), at(x, d[0]), at(x, d[1]), at(-x, d[1])], [[0.0, 0.0], [x * 2.0, 0.0], [x * 2.0, d[1] - d[0]], [0.0, d[1] - d[0]]], nn, m, [1.0; 4]);
            };
            slope(h.x, [0.0, len], 0.0, &rim);
            let fill = if built > 2000 && s.seed % 3 != 0 { 1 } else { 2 };
            slope(h.x - edge, [edge, len - edge], 0.25, &Mat::new(M_SOLAR, [0.05, 0.07, 0.14]).layer(fill));
            let (foot, head) = (Vec3::new(0.0, lo, lz), Vec3::new(0.0, hi, hz));
            for e in [1.0f32, -1.0] {
                let x = Vec3::X * e * (h.x - 0.25);
                k.beam(foot + x, head + x, Vec3::X, 1.4, 0.5, &col);
            }
            for p in [foot, head] {
                k.beam(p - Vec3::X * h.x, p + Vec3::X * h.x, Vec3::Z, 1.4, 0.5, &col);
            }
            beacon(k, &t, Vec3::new(-h.x * 0.95, hi, hz * 0.97));
            beacon(k, &t, Vec3::new(h.x * 0.95, hi, hz * 0.97));
        }
        "blades" => {
            // two thin slabs, one higher, either side of a concrete core
            let sk = if homes { Skin::new(HOMES, CLEAR, S_SAME, 1, r.pick(&[white, cement])) } else { Skin::new(r.pick(&[GRID, BLADES, FRAMES, RIBBON]), glass, r.pick(&[S_SHADE, S_GREY, S_BLACK, S_WHITE]), 1, alloy) };
            let core = Mat::new(M_CONCRETE, cement);
            stand!(2, sk, core, 0.6);
            let h = t.h;
            let gap = h.y * 0.13;
            let drop = n(r.range(0.76, 0.92), &t);
            let shift = h.x * 0.12;
            let (hi, lo) = (t.top(), t.y(drop));
            let sk2 = if r.chance(0.35) { Skin { glass: if sk.glass == BRONZE { BLACK } else { SILVER }, ..sk } } else { sk };
            for (z, top, x0, x1, skin) in [([-h.y, -gap], hi, -h.x, h.x - shift, sk), ([gap, h.y], lo, -h.x + shift, h.x, sk2)] {
                let p = boxed([x0, x1], z);
                let foot = t.y0;
                upright(k, &mut t, &skin, &p, [foot, top]);
                deck(k, &t, &p, top, 1.2, &Mat::new(M_ROOFING, [0.48, 0.47, 0.46]), &core);
                if !far {
                    // the end walls are solid, framed round the glass
                    for f in walls(&p).iter().filter(|w| w.0.t.z.abs() > 0.5) {
                        slab(k, &f.0, [f.1 * 0.28, f.1 * 0.72], [t.y0, top], [0.0, 0.5], &core);
                    }
                    if homes {
                        let face = if z[0] < 0.0 { [p[0], p[1]] } else { [p[2], p[3]] };
                        balconies(k, &t, face, ((top - t.y0) / c.fh) as u32, s.seed, &core);
                    }
                }
            }
            let ct = hi + c.fh * 1.4;
            cuboid(k, [-h.x * 0.5, h.x * 0.5], [t.y0, ct], [-gap, gap], &core);
            cuboid(k, [-h.x * 0.86, h.x * 0.8], [t.y0, lo - c.fh], [-gap, gap], &metal([0.1, 0.12, 0.13]));
            plant(k, &t, Vec2::new(0.0, (h.y + gap) * 0.5), Vec2::new(h.x * 0.7, (h.y - gap) * 0.42), lo, r);
            if spire > 0.0 {
                mast(k, &t, Vec2::ZERO, ct, spire, true);
            }
            beacon(k, &t, Vec3::new(-h.x * 0.45, ct, 0.0));
        }
        "concrete_grid" => {
            // a deep grid of concrete on heavy legs, solid corners, a blank attic
            let sk = Skin::new(CRATE, r.pick(&[BRONZE, CLEAR, BLACK]), S_SAME, 1, cement);
            let conc = Mat::new(M_CONCRETE, cement);
            stand!(2, sk, conc, 1.0);
            let p = rect(t.h);
            let b = t.top();
            let attic = b - c.fh * 1.2;
            let foot = t.y0;
            upright(k, &mut t, &sk, &p, [foot, attic]);
            for i in 0..4 {
                let q = p[i] - p[i].signum() * 1.7;
                let (lo, hi) = (q.min(p[i] + p[i].signum() * 0.5), q.max(p[i] + p[i].signum() * 0.5));
                cuboid(k, [lo.x, hi.x], [t.y0, b], [lo.y, hi.y], &conc);
            }
            if !far {
                for (f, len) in walls(&p) {
                    let m = (len / 9.0).round().max(1.0) as usize;
                    for g in 1..m {
                        let u = g as f32 / m as f32 * len;
                        bar(k, &f, [u - 0.55, u + 0.55], [t.y0, attic], [0.0, 0.6], &conc);
                    }
                }
                let every = if t.n > 24 { 4 } else { 3 };
                for i in (every..t.n - 1).step_by(every as usize) {
                    ledge(k, &p, [0.0, 0.45], [t.y(i as f32) - 0.35, t.y(i as f32) + 0.35], &conc);
                }
            }
            let a = grown(&p, 0.5);
            for (f, len) in walls(&a) {
                panel(k, &f, [0.0, len], [attic, b + 0.9], 0.0, &conc);
            }
            ledge(k, &p, [0.0, 0.5], [attic - 0.02, attic], &conc);
            deck(k, &t, &a, b + 0.9, 0.0, &Mat::new(M_ROOFING, [0.5, 0.49, 0.46]), &conc);
            plant(k, &t, Vec2::ZERO, t.h * 0.8, b + 0.9, r);
        }
        "sky_gardens" => {
            // terraces with trees cut into the corners, another corner each time
            let farm = s.form == "green_tower";
            let sk = Skin::new(if homes || farm { HOMES } else { r.pick(&[GRID, PANELS, FRAMES]) }, r.pick(&[CLEAR, GREEN, WHITE]), S_WHITE, 1, r.pick(&[white, [0.78, 0.7, 0.58], [0.6, 0.45, 0.3]]));
            let edge = Mat::new(M_PAINT, white);
            stand!(2, sk, edge, 0.6);
            let green = Mat::new(M_GREEN, [0.28, 0.45, 0.2]);
            let every = (t.n / if t.n > 40 { 6 } else { 4 }).max(5);
            let bite = t.h * 0.62;
            let mut f = 0;
            let mut q = (s.seed % 4) as usize;
            while f < t.n {
                let to = (f + every).min(t.n);
                let open = if to == t.n { 0 } else { 2.min(to - f - 1) };
                let full = rect(t.h);
                let (y, ym, yt) = (t.y(f as f32), t.y((to - open) as f32), t.y(to as f32));
                upright(k, &mut t, &sk, &full, [y, ym]);
                if open > 0 {
                    // the storeys of the garden: the plan without one corner, a column where it was
                    let l: Plan = {
                        let c0 = full[q];
                        let g = c0.signum();
                        let mut v = vec![];
                        for i in 0..4 {
                            if i == q {
                                let (a, b) = (Vec2::new(c0.x - g.x * bite.x, c0.y), Vec2::new(c0.x, c0.y - g.y * bite.y));
                                let m = c0 - g * bite;
                                if i % 2 == 0 { v.extend([b, m, a]) } else { v.extend([a, m, b]) }
                            } else {
                                v.push(full[i]);
                            }
                        }
                        v
                    };
                    upright(k, &mut t, &sk, &l, [ym, yt]);
                    sheet(k, &full, ym, true, &green);
                    sheet(k, &full, yt, false, &edge);
                    let cn = full[q] - full[q].signum() * 0.6;
                    cuboid(k, [cn.x - 0.4, cn.x + 0.4], [ym, yt], [cn.y - 0.4, cn.y + 0.4], &edge);
                    if !far {
                        let g = full[q].signum();
                        for i in 0..5 {
                            let p = full[q] - g * bite * Vec2::new(r.range(0.12, 0.85), r.range(0.12, 0.85));
                            shrub(k, up(p, ym), r.range(1.8, (yt - ym) * 0.8), i % 2 == 0);
                        }
                        // planting hangs over the edge
                        for e in 0..4 {
                            let (a, b) = (full[e], full[(e + 1) % 4]);
                            if e == q || (e + 1) % 4 == q {
                                let near = if e == q { [a, a.lerp(b, 0.62)] } else { [a.lerp(b, 0.38), b] };
                                let l = near[0].distance(near[1]);
                                let f = Fr::new(up(near[0], 0.0), up((near[1] - near[0]) / l, 0.0));
                                slab(k, &f, [0.0, l], [ym - 0.5, ym + 0.8], [-0.1, 0.3], &Mat::new(M_HEDGE, [0.2, 0.36, 0.13]));
                            }
                        }
                    }
                }
                if !far {
                    ledge(k, &full, [0.0, 0.45], [yt - 0.25, yt + 0.2], &edge);
                    if homes || farm {
                        for i in f + 1..to - open {
                            ledge(k, &full, [0.0, 0.8], [t.y(i as f32) - 0.1, t.y(i as f32) + 0.1], &edge);
                        }
                    }
                }
                f = to;
                q = (q + 1 + (s.seed % 2) as usize * 2) % 4;
            }
            let (p, b) = (rect(t.h), t.top());
            deck(k, &t, &p, b, 1.2, &green, &edge);
            plant(k, &t, Vec2::ZERO, t.h * 0.6, b, r);
            if !far {
                for i in 0..8 {
                    let a = Vec2::from_angle(i as f32 / 8.0 * TAU + 0.3) * t.h * 0.8;
                    shrub(k, up(a, b), r.range(1.8, 3.6), i % 2 == 0);
                }
            }
        }
        "ribbon" => {
            // long windows between bands of stone, concrete or metal, corners cut or round
            let sk = Skin::new(RIBBON, glass, S_SAME, 1, r.pick(&[cement, stone, white, alloy]));
            let col = Mat { id: M_CONCRETE, col: sk.col, tint: false, layer: 0 };
            stand!(2, sk, col, 0.9);
            let cut = t.h.min_element() * r.range(0.12, 0.35);
            let soft = r.chance(0.5);
            let p = match (r.f() * 3.0) as u32 { 0 => rect(t.h), _ if soft => rounded(t.h, cut, if far { 1 } else { 4 }), _ => chamfered(t.h, cut) };
            let (a, b) = (t.y0, t.top());
            let lift = if r.chance(0.5) && t.n > 16 { n(0.86, &t) } else { t.n as f32 };
            let y1 = t.y(lift);
            body(k, &mut t, &sk, &[(p.clone(), a), (p.clone(), y1)], if soft && p.len() > 8 { Lay::Round } else { Lay::Bays });
            bands(k, &t, &p, 1..lift as u32, if t.n > 34 { 2 } else { 1 }, 0.34, 0.16, &col);
            if y1 < b {
                deck(k, &t, &p, y1, 1.0, &Mat::new(M_ROOFING, [0.5, 0.49, 0.46]), &col);
                let q = scaled(&p, Vec2::splat(0.8));
                body(k, &mut t, &sk, &[(q.clone(), y1), (q.clone(), b)], if soft && p.len() > 8 { Lay::Round } else { Lay::Bays });
                flat_top(k, &mut t, &q, b, spire, &sk, &col, r);
            } else {
                flat_top(k, &mut t, &p, b, spire, &sk, &col, r);
            }
        }
        "sail" => {
            // two curved walls that meet in edges, one rising over the roof
            let sk = Skin::new(r.pick(&[SHEER, GRID, BLADES]), r.pick(&[BLUE, CLEAR, SILVER, GREEN]), S_SHADE, 1, r.pick(&[white, [0.76, 0.78, 0.8]]));
            stand!(2, sk.with(GRID), Mat::new(M_CONCRETE, white), 0.5);
            let seg = if far { 6 } else { 14 };
            let slim = r.range(0.1, 0.4);
            let bulge = r.range(0.0, 0.1);
            let (a, b) = (t.y0, t.top());
            let rows = if far { 5 } else { 12 };
            let half = t.h;
            let at = |q: f32| scaled(&lens(half * (1.0 - bulge), seg), Vec2::new(1.0 - slim * q * q, 1.0 + bulge * (q * PI).sin() - slim * 0.4 * q));
            let rings: Vec<(Plan, f32)> = (0..=rows).map(|i| i as f32 / rows as f32).map(|q| (at(q), a + (b - a) * q)).collect();
            body(k, &mut t, &sk, &rings, Lay::Round);
            let (p, _) = rings.last().unwrap().clone();
            if !far {
                let edge = metal([0.86, 0.87, 0.88]);
                for w in rings.windows(2) {
                    for i in [0, seg] {
                        let o = up(Vec2::new(w[0].0[i].x.signum(), 0.0), 0.0) * 0.3;
                        k.beam(up(w[0].0[i], w[0].1) + o, up(w[1].0[i], w[1].1) + o, Vec3::Z, 0.7, 0.9, &edge);
                    }
                }
                for i in (3..t.n).step_by(if t.n > 50 { 6 } else { 4 }) {
                    let y = t.y(i as f32);
                    ledge(k, &at((y - a) / (b - a)), [-0.1, 0.3], [y - 0.15, y + 0.15], &edge);
                }
            }
            sheet(k, &p, b, true, &Mat::new(M_ROOFING, [0.45, 0.45, 0.44]));
            // the front wall runs on over the roof as a screen
            let extra = c.body * r.range(0.04, 0.09);
            for i in 0..seg {
                let (q0, q1) = (i as f32 / seg as f32, (i + 1) as f32 / seg as f32);
                let hh = |q: f32| b + extra * (0.25 + 0.75 * q);
                let (u, v) = (p[i], p[i + 1]);
                let o = out(u, v);
                let g = metal([0.68, 0.72, 0.75]);
                for (d, sgn) in [(0.0, 1.0f32), (-0.25, -1.0)] {
                    k.quad_uv([up(u + o * d, b), up(v + o * d, b), up(v + o * d, hh(q1)), up(u + o * d, hh(q0))], [[q0 * 9.0, 0.0], [q1 * 9.0, 0.0], [q1 * 9.0, 6.0], [q0 * 9.0, 6.0]], up(o * sgn, 0.0), &g, [1.0; 4]);
                }
            }
            plant(k, &t, Vec2::ZERO, Vec2::new(t.h.x * 0.45, t.h.y * 0.4), b, r);
            if spire > 0.0 {
                mast(k, &t, Vec2::new(p[seg].x * 0.8, 0.0), b, spire + extra, false);
            }
        }
        "point_block" | "brick_slab" => {
            // flats: brick or concrete with rows of balconies, a stair tower, a water tank
            let slab_ = des.name == "brick_slab";
            let wall_c = if slab_ { brick } else { r.pick(&[cement, white, brick, stone]) };
            let sk = Skin::new(if slab_ { PUNCHED } else { r.pick(&[HOMES, PUNCHED, HOMES]) }, CLEAR, r.pick(&[S_SAME, S_WHITE, S_GREY, S_BLUE]), 1, wall_c);
            let mat_ = Mat::new(if slab_ { M_BRICK } else { M_CONCRETE }, wall_c);
            let rim = Mat::new(M_CONCRETE, if slab_ { [0.8, 0.78, 0.73] } else { white });
            stand!(if hotel { 2 } else { 1 }, sk, rim, 1.6);
            let p = if !slab_ && s.seed % 3 == 0 { notched(t.h, t.h * 0.2) } else { rect(t.h) };
            let b = t.top();
            let foot = t.y0;
            upright(k, &mut t, &sk, &p, [foot, b]);
            if !far {
                for i in 0..p.len() {
                    let (u, v) = (p[i], p[(i + 1) % p.len()]);
                    if u.distance(v) > 9.0 {
                        balconies(k, &t, [u, v], t.n, s.seed >> i, &rim);
                    }
                }
                if slab_ {
                    ledge(k, &p, [0.0, 0.25], [b - 0.5, b], &rim);
                }
            }
            deck(k, &t, &p, b, 1.1, &Mat::new(M_ROOFING, [0.5, 0.49, 0.46]), &mat_);
            let h = t.h;
            cuboid(k, [-h.x * 0.28, h.x * 0.28], [b, b + 4.6], [-h.y * 0.1, h.y * 0.5], &mat_);
            if slab_ && !far {
                // a tank on legs
                let at = Vec3::new(-h.x * 0.55, b, h.y * 0.2);
                for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    k.beam(at + Vec3::new(x, 0.0, z), at + Vec3::new(x, 3.0, z), Vec3::X, 0.16, 0.16, &metal([0.2, 0.2, 0.2]));
                }
                lathe(k, Vec3::new(at.x, 0.0, at.z), &[(1.7, b + 3.0), (1.7, b + 6.2), (0.0, b + 7.6)], 12, 0.0, true, false, &Mat::new(M_WOOD, [0.36, 0.26, 0.18]));
            }
            plant(k, &t, Vec2::ZERO, h * 0.8, b, r);
        }
        "waves" => {
            // floor edges that swell and shrink from storey to storey like water
            let sk = Skin::new(HOMES, r.pick(&[BLUE, CLEAR, GREEN]), S_SHADE, 1, white);
            let edge = Mat::new(M_CONCRETE, if warm { [0.88, 0.84, 0.76] } else { white });
            stand!(2, sk, edge, 1.8);
            let p = rounded(t.h, t.h.min_element() * 0.3, if far { 1 } else { 2 });
            let (a, b) = (t.y0, t.top());
            body(k, &mut t, &sk, &[(p.clone(), a), (p.clone(), b)], Lay::Bays);
            // points along the wall, so that the edge can wave between corners
            let fine: Plan = (0..p.len()).flat_map(|i| {
                let (u, v) = (p[i], p[(i + 1) % p.len()]);
                let m = if far { 1 } else { ((u.distance(v) / 4.5).round() as usize).clamp(1, 6) };
                (0..m).map(move |j| u.lerp(v, j as f32 / m as f32))
            }).collect();
            let (w1, w2, ph) = (r.range(0.09, 0.16), r.range(0.1, 0.2), r.range(0.0, TAU));
            let step = if far { (t.n as usize / 8).max(3) } else { 1 };
            let rail = metal([0.6, 0.68, 0.7]);
            for i in (1..=t.n).step_by(step) {
                let y = t.y(i as f32);
                let o = grown(&fine, 1.0);
                let q: Plan = fine.iter().zip(&o).map(|(c, o)| {
                    let l = c.x - c.y * 1.3;
                    let d = 1.25 + 1.0 * (l * w1 + y * w2 * 0.35 + ph).sin() * (y * 0.045 + l * 0.05).cos();
                    *c + (*o - *c) * d
                }).collect();
                for j in 0..q.len() {
                    let e = (j + 1) % q.len();
                    let nn = up(out(q[j], q[e]), 0.0);
                    let l = q[j].distance(q[e]);
                    k.quad_uv([up(q[j], y - 0.13), up(q[e], y - 0.13), up(q[e], y + 0.13), up(q[j], y + 0.13)], [[0.0, 0.0], [l, 0.0], [l, 0.26], [0.0, 0.26]], nn, &edge, [1.0; 4]);
                    k.quad_uv([up(fine[j], y + 0.13), up(fine[e], y + 0.13), up(q[e], y + 0.13), up(q[j], y + 0.13)], [[0.0, 0.0], [l, 0.0], [l, 1.5], [0.0, 1.5]], Vec3::Y, &edge, [1.0; 4]);
                    k.quad_uv([up(fine[j], y - 0.13), up(fine[e], y - 0.13), up(q[e], y - 0.13), up(q[j], y - 0.13)], [[0.0, 0.0], [l, 0.0], [l, 1.5], [0.0, 1.5]], -Vec3::Y, &edge, [0.6; 4]);
                }
                if !far && i < t.n && t.n < 44 {
                    rail_band(k, &q, -0.12, [y + 0.13, y + 1.15], &rail);
                }
            }
            flat_top(k, &mut t, &p, b, spire, &sk, &edge, r);
        }
        "pencil" => {
            // a thin tower of flats: big square windows, open storeys for the wind
            let sk = Skin::new(r.pick(&[FRAMES, CRATE, PUNCHED]), r.pick(&[WHITE, CLEAR, BLUE]), S_SAME, 1, r.pick(&[white, [0.84, 0.82, 0.77], [0.35, 0.36, 0.38], [0.72, 0.62, 0.48]]));
            let col = Mat { id: M_CONCRETE, col: sk.col, tint: false, layer: 0 };
            stand!(3, sk, col, 0.5);
            t.h *= r.range(0.6, 0.8);
            let p = rect(t.h);
            let parts = (t.n / 12).clamp(2, 7);
            let mut y = t.y0;
            for i in 1..=parts {
                let to = t.y((t.n as f32 * i as f32 / parts as f32).round());
                let open = if i < parts { c.fh * 1.6 } else { 0.0 };
                upright(k, &mut t, &sk, &p, [y, to - open]);
                if open > 0.0 {
                    let q = scaled(&p, Vec2::splat(0.55));
                    for (f, l) in walls(&q) {
                        panel(k, &f, [0.0, l], [to - open, to], 0.0, &metal([0.14, 0.15, 0.16]));
                    }
                    sheet(k, &p, to - open, true, &col);
                    sheet(k, &p, to, false, &col);
                    for g in &p {
                        let v = *g - g.signum() * 0.7;
                        cuboid(k, [v.x - 0.7, v.x + 0.7], [to - open, to], [v.y - 0.7, v.y + 0.7], &col);
                    }
                    if !far {
                        ledge(k, &p, [0.0, 0.25], [to - 0.1, to + 0.5], &col);
                        ledge(k, &p, [0.0, 0.25], [to - open - 0.4, to - open + 0.1], &col);
                    }
                }
                y = to;
            }
            if r.chance(0.5) {
                // steps in towards a lit crown
                let q = scaled(&p, Vec2::splat(0.74));
                deck(k, &t, &p, y, 1.2, &Mat::new(M_ROOFING, [0.5, 0.5, 0.48]), &col);
                upright(k, &mut t, &sk, &q, [y, y + c.fh * 2.5]);
                halo(k, &t, &q, y + c.fh * 2.5 - 0.5, [1.0, 0.85, 0.6]);
                deck(k, &t, &q, y + c.fh * 2.5, 1.0, &Mat::new(M_ROOFING, [0.5, 0.5, 0.48]), &col);
            } else {
                flat_top(k, &mut t, &p, y, 0.0, &sk, &col, r);
            }
        }
        _ => {
            // Chicago: a stone foot, brick piers, broad windows, a heavy cornice
            let sk = Skin::new(r.pick(&[MASONRY, PUNCHED]), CLEAR, S_SAME, 1, if s.seed % 2 == 0 { brick } else { stone });
            let m = Mat::new(if s.seed % 2 == 0 { M_BRICK } else { M_STONE }, if s.seed % 2 == 0 { brick } else { stone });
            let trim = Mat::new(M_STONE, [0.82, 0.78, 0.69]);
            stand!(3, Skin { col: trim.col, ..sk.with(PUNCHED) }, trim, 0.0);
            let p = rect(t.h);
            let b = t.top();
            let head = b - c.fh * if t.n > 8 { 2.0 } else { 1.0 };
            let foot = t.y0;
            upright(k, &mut t, &sk, &p, [foot, head]);
            upright(k, &mut t, &Skin { col: trim.col, ..sk.with(PUNCHED) }, &p, [head, b]);
            if !far {
                ledge(k, &p, [0.0, 0.4], [head - 0.3, head + 0.2], &trim);
                fins(k, &t, &p, [t.y0, head - 0.3], 6.0, 0.8, 0.22, &m);
                for (f, len) in walls(&p) {
                    let g = (len / 1.8).floor().max(2.0) as usize;
                    for i in 0..g {
                        let u = (i as f32 + 0.5) / g as f32 * len;
                        slab(k, &f, [u - 0.2, u + 0.2], [b - 1.2, b - 0.3], [0.0, 1.0], &trim);
                    }
                }
            }
            ledge(k, &p, [0.0, 1.4], [b - 0.3, b + 0.35], &trim);
            deck(k, &t, &p, b, 1.0, &Mat::new(M_ROOFING, [0.42, 0.41, 0.4]), &m);
            let h = t.h;
            cuboid(k, [-h.x * 0.2, h.x * 0.25], [b, b + 3.8], [-h.y * 0.1, h.y * 0.35], &m);
            if !far {
                let at = Vec3::new(h.x * 0.55, b, -h.y * 0.3);
                for (x, z) in [(-1.1, -1.1), (1.1, -1.1), (1.1, 1.1), (-1.1, 1.1)] {
                    k.beam(at + Vec3::new(x, 0.0, z), at + Vec3::new(x, 4.0, z), Vec3::X, 0.18, 0.18, &metal([0.18, 0.18, 0.18]));
                }
                lathe(k, Vec3::new(at.x, 0.0, at.z), &[(1.9, b + 4.0), (1.9, b + 7.6), (0.0, b + 9.2)], 12, 0.0, true, false, &Mat::new(M_WOOD, [0.36, 0.26, 0.18]));
            }
        }
    }
}

/// Masonry piers, setbacks and a crown that comes to a point: the towers of the twenties and thirties.
#[allow(clippy::too_many_arguments)]
fn deco(k: &mut Kb, c: &Cx, st: &Style, t: &mut T, stone: [f32; 3], brick: [f32; 3], spire: f32, r: &mut R) {
    let s = c.s;
    let clad = if r.chance(0.65) { stone } else { brick };
    let sk = Skin::new(MASONRY, CLEAR, r.pick(&[S_BRONZE, S_GREY, S_BLACK, S_SAME, S_GREEN]), 1, clad);
    let wall_m = Mat::new(M_STONE, clad);
    let trim = Mat::new(M_STONE, r.pick(&[[0.84, 0.8, 0.72], [0.72, 0.66, 0.56], [0.36, 0.33, 0.3]]));
    let hall = base(k, c, st, t, if c.floors > 24 { 4 } else { 3 }, &sk.with(PUNCHED), &trim);
    t.y0 = hall as f32 * c.fh;
    t.n = c.floors - hall;
    t.h = Vec2::new(c.w, c.d) * 0.5 - Vec2::splat(0.3);
    let steps = (s.p("setbacks", 3.0) as u32 + 2).clamp(3, 6).min(t.n / 4 + 1).max(2);
    let cross = r.chance(0.45);
    let (mut f, mut h) = (0u32, t.h);
    let gold = r.pick(&[metal([0.42, 0.6, 0.53]).layer(4), metal([0.78, 0.62, 0.3]).layer(4), metal([0.72, 0.74, 0.76]).layer(4), trim]);
    for i in 0..steps {
        let last = i + 1 == steps;
        // the foot is low and broad, the shaft long
        let to = if last { t.n } else { (f + ((t.n - f) as f32 * if i == 0 { 0.22 } else if i == 1 { 0.55 } else { 0.5 }).round().max(2.0) as u32).min(t.n - 1) };
        if to <= f {
            continue;
        }
        let p = if i > 0 && cross { notched(h, h * 0.16) } else { rect(h) };
        let (y, yt) = (t.y(f as f32), t.y(to as f32));
        upright(k, t, &sk, &p, [y, yt]);
        if !t.far {
            for (fr, len) in walls(&p).into_iter().filter(|w| w.1 > 1.2) {
                // piers run past the parapet
                let m = (len / 6.0).round().max(1.0) as usize;
                for g in 0..=m {
                    let u = (g as f32 / m as f32 * len).clamp(0.45, len - 0.45);
                    let over = if g % 2 == 0 { 1.9 } else { 1.3 };
                    slab(k, &fr, [u - 0.45, u + 0.45], [y, yt + over], [0.0, 0.35], &wall_m);
                }
            }
            ledge(k, &p, [0.0, 0.22], [yt - 0.7, yt - 0.1], &trim);
        }
        deck(k, t, &p, yt, 1.1, &Mat::new(M_ROOFING, [0.5, 0.48, 0.45]), &wall_m);
        if last {
            break;
        }
        f = to;
        h *= if i == 0 { r.range(0.74, 0.84) } else { r.range(0.8, 0.88) };
    }
    // the crown
    let mut y = t.top();
    let m = h.min_element();
    let fh = c.fh;
    match (r.f() * 4.0) as u32 {
        0 => {
            // a ziggurat with a needle
            for q in [0.76f32, 0.54, 0.34] {
                let p = rect(h * q);
                upright(k, t, &sk, &p, [y, y + fh * 1.3]);
                sheet(k, &p, y + fh * 1.3, true, &gold);
                if !t.far {
                    ledge(k, &p, [0.0, 0.2], [y + fh * 1.3 - 0.4, y + fh * 1.3 + 0.1], &trim);
                }
                y += fh * 1.3;
            }
            cone_on(k, &rect(h * 0.22), y, y + m * 1.6, &gold);
            mast(k, t, Vec2::ZERO, y + m * 1.5, spire.max(m * 0.7), false);
        }
        1 => {
            // sunburst arches: vaults one inside the other on four sides, narrowing to a needle
            let mut q = 0.8;
            for _ in 0..4 {
                let p = chamfered(h * q, m * q * 0.35);
                let l = m * q * 0.75;
                body(k, t, &sk.with(PIERS), &[(p.clone(), y), (scaled(&p, Vec2::splat(0.72)), y + l)], Lay::Bays);
                if !t.far {
                    ledge(k, &p, [-0.1, 0.3], [y - 0.1, y + 0.4], &gold);
                }
                q *= 0.72;
                y += l;
            }
            lathe(k, Vec3::ZERO, &[(m * q, y), (m * q * 0.45, y + m * 0.6), (0.25, y + m * 1.6), (0.05, y + m * 1.6 + spire.max(m))], 12, 0.0, true, true, &gold);
            beacon(k, t, Vec3::Y * (y + m * 1.6 + spire.max(m)));
        }
        2 => {
            // a steep roof with a lantern
            let p = rect(h * 0.82);
            upright(k, t, &sk, &p, [y, y + fh * 1.5]);
            ledge(k, &p, [-0.1, 0.4], [y + fh * 1.5, y + fh * 1.5 + 0.4], &trim);
            y += fh * 1.5 + 0.4;
            let q: Plan = scaled(&p, Vec2::splat(0.3));
            for (e, w) in walls(&p).iter().enumerate() {
                let (a, b, u, v) = (p[e], p[(e + 1) % 4], q[(e + 1) % 4], q[e]);
                let o = w.0.n * m * 1.3 + Vec3::Y * m * 0.57;
                k.quad_uv([up(a, y), up(b, y), up(u, y + m * 1.3), up(v, y + m * 1.3)], [[0.0, 0.0], [w.1, 0.0], [w.1 * 0.65, m * 1.4], [w.1 * 0.35, m * 1.4]], o.normalize(), &gold, [1.0; 4]);
            }
            y += m * 1.3;
            upright(k, t, &sk.with(PIERS), &q, [y, y + 3.5]);
            halo(k, t, &q, y + 3.1, [1.0, 0.8, 0.45]);
            cone_on(k, &grown(&q, 0.3), y + 3.5, y + 3.5 + m * 0.6, &gold);
            mast(k, t, Vec2::ZERO, y + 3.0 + m * 0.6, spire.max(5.0) * 0.6, false);
        }
        _ => {
            // a flat crown of high piers
            let p = rect(h * 0.86);
            upright(k, t, &sk.with(PIERS), &p, [y, y + fh * 2.0]);
            if !t.far {
                fins(k, t, &p, [y, y + fh * 2.0 + 1.6], 3.0, 0.7, 0.4, &trim);
            }
            halo(k, t, &p, y + fh * 2.0 - 0.6, [1.0, 0.84, 0.55]);
            deck(k, t, &p, y + fh * 2.0, 1.0, &Mat::new(M_ROOFING, [0.5, 0.48, 0.45]), &trim);
            plant(k, t, Vec2::ZERO, h * 0.6, y + fh * 2.0, r);
            if spire > 0.0 {
                mast(k, t, Vec2::ZERO, y + fh * 2.0, spire, false);
            }
        }
    }
}

/// A pointed roof over a plan.
fn cone_on(k: &mut Kb, p: &[Vec2], y: f32, top: f32, m: &Mat) {
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        let mid = (a + b) * 0.5;
        let n = (up(out(a, b), 0.0) * (top - y) + Vec3::Y * mid.length()).normalize();
        let l = a.distance(b);
        k.tri_uv([up(a, y), up(b, y), Vec3::Y * top], [[0.0, 0.0], [l, 0.0], [l * 0.5, (top - y).hypot(mid.length())]], n, m);
    }
}

/// Balconies on one wall, in columns; on some buildings every other storey is moved along.
fn balconies(k: &mut Kb, t: &T, w: [Vec2; 2], floors: u32, seed: u64, m: &Mat) {
    let l = w[0].distance(w[1]);
    let f = Fr::new(up(w[0], 0.0), up((w[1] - w[0]) / l, 0.0));
    let n = ((l / 7.5).round() as usize).clamp(1, if floors > 28 { 3 } else { 4 });
    let step = l / n as f32;
    let (deep, wide) = (1.35, step * if seed % 3 == 0 { 0.8 } else { 0.55 });
    let glazed = seed % 2 == 0;
    for fl in 1..floors {
        let y = t.y(fl as f32);
        let sh = if seed % 5 == 0 && fl % 2 == 0 { step * 0.2 } else { 0.0 };
        for i in 0..n {
            let u = (i as f32 + 0.5) * step + sh;
            let (a, b) = ((u - wide * 0.5).max(0.1), (u + wide * 0.5).min(l - 0.1));
            slab(k, &f, [a, b], [y - 0.1, y + 0.1], [0.0, deep], m);
            // the front and the ends, seen from both sides: a solid parapet, or clear glass under a steel rail
            let band = |k: &mut Kb, y: [f32; 2], m: &Mat, both: bool| {
                let g = f.shift(0.0, deep);
                panel(k, &g, [a, b], y, 0.0, m);
                let v = [0.0, y[1] - y[0]];
                if both {
                    let q = f.shift(0.0, deep - 0.05);
                    k.quad_uv([q.at(a, y[0], 0.0), q.at(b, y[0], 0.0), q.at(b, y[1], 0.0), q.at(a, y[1], 0.0)], [[0.0, v[0]], [b - a, v[0]], [b - a, v[1]], [0.0, v[1]]], -f.n, m, [0.8; 4]);
                }
                for (e, sg) in [(a, -1.0f32), (b, 1.0)] {
                    for (e, sg) in [(e, sg), (e - sg * 0.05, -sg)].into_iter().take(if both { 2 } else { 1 }) {
                        k.quad_uv([f.at(e, y[0], 0.0), f.at(e, y[0], deep), f.at(e, y[1], deep), f.at(e, y[1], 0.0)], [[0.0, v[0]], [deep, v[0]], [deep, v[1]], [0.0, v[1]]], f.t * sg, m, [1.0; 4]);
                    }
                }
            };
            if glazed {
                band(k, [y + 0.1, y + 1.07], &clear_glass(), false);
                // (the inner side of a rail six centimetres high is not missed on a tower)
                band(k, [y + 1.07, y + 1.13], &metal([0.42, 0.44, 0.45]), floors <= 40);
            } else {
                band(k, [y + 0.1, y + 1.12], m, true);
            }
        }
    }
}

/// A small tree or bush on a terrace.
fn shrub(k: &mut Kb, p: Vec3, h: f32, tree: bool) {
    let leaf = Mat::new(M_HEDGE, [0.22, 0.4, 0.15]);
    let y = if tree { h * 0.35 } else { 0.0 };
    if tree {
        k.beam(p, p + Vec3::Y * h * 0.5, Vec3::X, 0.16, 0.16, &Mat::new(M_WOOD, [0.3, 0.22, 0.15]));
    }
    let r = (h - y) * 0.45;
    lathe(k, Vec3::new(p.x, 0.0, p.z), &[(r * 0.4, p.y + y), (r, p.y + y + r * 0.8), (r * 0.75, p.y + h - r * 0.5), (0.0, p.y + h)], 7, h, true, false, &leaf);
}

pub const FAR_PUNCHED: u32 = PUNCHED;
pub const FAR_RIBBON: u32 = RIBBON;

/// The `M_FACADE` layer of an ordinary wall seen from far off: a pattern, clear glass, bays of `BAYS[bay]` metres.
pub fn far_windows(pattern: u32, bay: usize) -> u32 {
    pattern | CLEAR << 4 | S_SAME << 7 | (bay as u32) << 10
}

impl Kb {
    /// The four walls of a box round `c` with rows of windows, from its foot up to `top` over the middle. The floors
    /// are counted down from the top. (Far blocks only: two triangles a wall.)
    pub fn windowed(&mut self, c: Vec3, ax: [Vec3; 3], half: Vec3, top: f32, floor_h: f32, wall: [f32; 3], layer: u32) {
        let bay = BAYS[(layer >> 10) as usize & 3];
        let wall = srgb(wall);
        // rule colours are purer than any real wall; seen from far off, dirt and air take more of it
        let col = wall.lerp(Vec3::splat(wall.dot(Vec3::new(0.3, 0.59, 0.11))), 0.35) * 0.9;
        let mut face = (c.x * 3.1 + c.z * 7.3).rem_euclid(900.0).floor();
        for (n, t, out, long) in [(ax[2], ax[0], half.z, half.x), (ax[0], -ax[2], half.x, half.z), (-ax[2], -ax[0], half.z, half.x), (-ax[0], ax[2], half.x, half.z)] {
            let bays = (long * 2.0 / bay).round().max(1.0);
            let v = 64.0 + (-half.y - top) / floor_h + ((half.y + top) / floor_h).round();
            let p = [(-1.0f32, -half.y, face, v), (1.0, -half.y, face + bays, v), (1.0, top, face + bays, v + (top + half.y) / floor_h), (-1.0, top, face, v + (top + half.y) / floor_h)];
            let id = p.map(|(s, y, u, v)| self.m.vert_ex(c + n * out + t * (long * s) + Vec3::Y * y, n, col, floor_h / 8.0, [u, v], M_FACADE, 1.0, layer >> 8, layer));
            self.m.tri(id[0], id[1], id[2]);
            self.m.tri(id[0], id[2], id[3]);
            face += bays + 7.0;
        }
    }
}

/// The tower's shape and skin alone, in the building's frame (metres), for the merged blocks of the distance.
pub fn far_tower(s: &KitSpec) -> Option<Mesh> {
    let tall = matches!(s.form.as_str(), "skyscraper" | "tower_block" | "green_tower") || s.form == "hotel" && s.floors > 12;
    if !tall {
        return None;
    }
    let mut kb = Kb::default();
    let k = &mut kb;
    let mut rng = R(s.seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
    tower(k, &frame_of(s, style(s)), &mut rng, true);
    Some(kb.m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(design: usize, seed: u64, floors: u32) -> KitSpec {
        let params = [("design", design as f32), ("spire_m", 20.0)].into_iter().map(|p| (p.0.to_string(), p.1)).collect();
        KitSpec { form: "skyscraper".into(), category: "commercial".into(), building: "skyscraper".into(), era: "modern".into(), region: "north_america".into(), w: 38.0, d: 34.0, floors, floor_h: 3.9, plinth: 0.5, seed, params, ..Default::default() }
    }

    /// Every design at every height: bounded, within its plot, and the shape of the distance is that of the tower.
    #[test]
    fn every_tower_is_sound_near_and_far() {
        for (i, d) in skyline::DESIGNS.iter().enumerate() {
            for seed in 0..5 {
                for (floors, w, d_) in [(9u32, 38.0, 34.0), (16, 14.0, 22.0), (30, 24.0, 16.0), (48, 38.0, 34.0), (90, 52.0, 40.0), (3, 11.0, 10.0)] {
                    let s = KitSpec { w, d: d_, ..spec(i, seed, floors) };
                    let (near, far) = (building(&s), far_tower(&s).unwrap());
                    let what = format!("{} seed {seed} floors {floors}", d.name);
                    assert!(near.vertices.iter().all(|v| v.pos.iter().chain(&v.uv).all(|x| x.is_finite())), "{what}");
                    assert!(near.triangles() < 26_000, "{what}: {} triangles", near.triangles());
                    assert!(far.triangles() < 2_600, "{what}: {} triangles far off", far.triangles());
                    let (a, b) = (near.bounds(), far.bounds());
                    assert!((a.1.y - b.1.y).abs() < 7.0, "{what}: {} high, {} far off", a.1.y, b.1.y);
                    assert!(a.0.x > -s.w * 0.5 - 2.6 && a.1.x < s.w * 0.5 + 2.6 && a.1.z < s.d * 0.5 + 2.6 && a.0.z > -s.d * 0.5 - 7.0, "{what}: {a:?}");
                }
            }
        }
    }
}
