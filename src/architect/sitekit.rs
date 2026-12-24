//! Models for ports, airports and industry, made in code: cranes, containers, tanks, masts, apron vehicles, works.
//!
//! Every model stands on the ground at the origin, its front along -z, in metres. `build` takes a [`SiteItem`], which an
//! entity keeps in `data.kit.o`, so a saved scene makes the same mesh again. Aircraft and ships are in `craft`.

use super::kit::{Kb, Mat, M_BRICK, M_CONCRETE, M_CURB, M_DOOR, M_GLASS, M_GLOW, M_METAL, M_PAINT, M_PLASTER, M_ROOFING, M_RUBBLE, M_STONE, M_TIMBER, M_WOOD};
use super::lettering::{self, Text};
use crate::treegen::Mesh;
use glam::{Mat3, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

/// What a model is made from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteItem {
    pub kind: String,
    /// Width, height and length in metres.
    pub size: [f32; 3],
    pub colors: Vec<[f32; 3]>,
    pub text: String,
    pub year: i32,
    pub tech: f32,
    pub region: String,
    pub seed: u64,
}

impl SiteItem {
    pub fn key(&self) -> String {
        format!("arch:o{:x}", super::draw::fxhash(&serde_json::to_string(self).unwrap_or_default()))
    }
    pub fn col(&self, i: usize, or: [f32; 3]) -> [f32; 3] {
        self.colors.get(i).copied().unwrap_or(or)
    }
    pub fn has(&self, c: &str) -> bool {
        super::epoch::has(self.tech, c)
    }
}

pub fn build(s: &SiteItem) -> Mesh {
    let mut k = Kb::default();
    if let Some(m) = s.kind.strip_prefix("aircraft:") {
        super::craft::aircraft(&mut k, m, s);
    } else if let Some(m) = s.kind.strip_prefix("ship:") {
        super::craft::ship(&mut k, m, s);
    } else {
        item(&mut k, s);
    }
    k.m
}

/// Boxes a walker or a car bumps into, as (centre, half size), for models that are not one solid block.
pub fn solids(s: &SiteItem) -> Vec<(Vec3, Vec3)> {
    let [w, h, l] = s.size;
    let b = |x: f32, y: f32, z: f32, hx: f32, hy: f32, hz: f32| (Vec3::new(x, y, z), Vec3::new(hx, hy, hz));
    let legs = |x: f32, z: f32, t: f32| [(-x, -z), (x, -z), (x, z), (-x, z)].map(|(x, z)| b(x, 2.5, z, t, 2.5, t)).to_vec();
    match s.kind.split(':').next().unwrap_or("") {
        "aircraft" => {
            let (y, r) = super::craft::fuselage(s);
            vec![b(0.0, y, 0.0, r * 0.85, r * 0.85, l * 0.46)]
        }
        "ship" => super::craft::ship_solids(s),
        "sts_crane" => legs(w * 0.5 - 1.0, l * 0.13, 1.1),
        "rtg" | "gantry" => legs(w * 0.5 - 0.8, l * 0.5 - 0.8, 0.8),
        "portal_crane" => legs(w * 0.4, w * 0.4, 0.5),
        "jet_bridge" => vec![b(0.0, h * 0.5, -l * 0.5 + 5.0, 1.2, h * 0.5, 0.6), b(0.0, h * 0.5, l * 0.5 - 1.2, 0.6, h * 0.5, 0.6)],
        "launch_mount" => vec![b(-w * 0.33, h * 0.5, 0.0, 5.0, h * 0.5, 5.0)],
        "windsock" | "papi" | "localizer" | "glide_mast" | "taxi_sign" | "lamp_mast" | "flood_mast" | "bollard" | "conveyor" | "pipe_rack" | "buoy" => vec![],
        "quay" | "breakwater" => vec![],
        _ => vec![b(0.0, h * 0.5, 0.0, w * 0.5, h * 0.5, l * 0.5)],
    }
}

// ------------------------------------------------------------------ shapes

pub fn paint(c: [f32; 3]) -> Mat {
    Mat::new(M_PAINT, c)
}
pub fn steel(c: [f32; 3]) -> Mat {
    Mat::new(M_METAL, c)
}
pub const DARK: [f32; 3] = [0.09, 0.09, 0.1];
pub const TYRE: [f32; 3] = [0.06, 0.06, 0.06];
pub const GREY: [f32; 3] = [0.55, 0.56, 0.58];
pub const WHITE: [f32; 3] = [0.9, 0.9, 0.89];
pub const YELLOW: [f32; 3] = [0.86, 0.64, 0.08];
pub const RED: [f32; 3] = [0.7, 0.12, 0.08];

pub fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// Axis-aligned box: centre and full size.
pub fn bx(k: &mut Kb, c: Vec3, s: Vec3, m: &Mat) {
    k.obox(c, [Vec3::X, Vec3::Y, Vec3::Z], s * 0.5, m);
}

/// A square bar between two points.
pub fn bar(k: &mut Kb, a: Vec3, b: Vec3, t: f32, m: &Mat) {
    let d = (b - a).normalize_or(Vec3::Y);
    let n = if d.y.abs() > 0.95 { Vec3::X } else { Vec3::Y.cross(d).cross(d) };
    k.beam(a, b, n, t, t, m);
}

/// Skin through closed rings of points, smooth. `mat(ring, point)` colours each patch.
pub fn loft(k: &mut Kb, rings: &[Vec<Vec3>], mat: impl Fn(usize, usize) -> Mat, caps: bool) {
    let n = rings[0].len();
    // the surface must face away from the middle of the rings
    let mid = |r: &Vec<Vec3>| r.iter().sum::<Vec3>() / r.len() as f32;
    let nor = |i: usize, j: usize| {
        let (a, b) = (rings[i][(j + n - 1) % n], rings[i][(j + 1) % n]);
        let (c, d) = (rings[i.saturating_sub(1)][j], rings[(i + 1).min(rings.len() - 1)][j]);
        let q = (b - a).cross(d - c).normalize_or_zero();
        let out = rings[i][j] - mid(&rings[i]);
        if q.dot(out) < 0.0 { -q } else if q == Vec3::ZERO { out.normalize_or(Vec3::Y) } else { q }
    };
    let ns: Vec<Vec<Vec3>> = (0..rings.len()).map(|i| (0..n).map(|j| nor(i, j)).collect()).collect();
    let mut along = 0.0;
    for i in 0..rings.len() - 1 {
        let step = mid(&rings[i]).distance(mid(&rings[i + 1])).max(0.01);
        let mut round = 0.0;
        for j in 0..n {
            let q = (j + 1) % n;
            let p = [rings[i][j], rings[i][q], rings[i + 1][q], rings[i + 1][j]];
            let face = (p[2] - p[0]).cross(p[3] - p[1]);
            let wide = p[0].distance(p[1]).max(p[3].distance(p[2]));
            if face.length_squared() < 1e-9 {
                round += wide;
                continue;
            }
            let nn = [ns[i][j], ns[i][q], ns[i + 1][q], ns[i + 1][j]];
            let uv = [[round, along], [round + wide, along], [round + wide, along + step], [round, along + step]];
            smooth_quad(k, p, nn, uv, &mat(i, j));
            round += wide;
        }
        along += step;
    }
    if caps {
        for (i, o) in [(0, 1), (rings.len() - 1, rings.len() - 2)] {
            let c = mid(&rings[i]);
            let out = (c - mid(&rings[o])).normalize_or(Vec3::Y);
            for j in 0..n {
                let q = (j + 1) % n;
                k.tri_uv([c, rings[i][j], rings[i][q]], [[0.0, 0.0], [rings[i][j].x, rings[i][j].y], [rings[i][q].x, rings[i][q].y]], out, &mat(i.min(rings.len() - 2), j));
            }
        }
    }
}

fn smooth_quad(k: &mut Kb, p: [Vec3; 4], n: [Vec3; 4], uv: [[f32; 2]; 4], m: &Mat) {
    let base = k.m.vertices.len() as u32;
    for i in 0..4 {
        k.m.vert_ex(p[i], n[i], m.col, if m.tint { 1.0 } else { 0.0 }, uv[i], m.id, 1.0, m.layer >> 8, m.layer);
    }
    let f = (p[1] - p[0]).cross(p[2] - p[0]) + (p[2] - p[0]).cross(p[3] - p[0]);
    if f.dot(n[0] + n[1] + n[2] + n[3]) >= 0.0 { k.m.quad(base, base + 1, base + 2, base + 3) } else { k.m.quad(base, base + 3, base + 2, base + 1) }
}

/// A round bar or drum between two points.
pub fn tube(k: &mut Kb, a: Vec3, b: Vec3, ra: f32, rb: f32, n: usize, m: &Mat) {
    let d = (b - a).normalize_or(Vec3::Y);
    let x = d.any_orthonormal_vector();
    let y = d.cross(x);
    let ring = |c: Vec3, r: f32| (0..n).map(|i| { let t = i as f32 / n as f32 * TAU; c + (x * t.cos() + y * t.sin()) * r }).collect::<Vec<_>>();
    loft(k, &[ring(a, ra), ring(b, rb)], |_, _| *m, true);
}

/// A wheel on an axle along x.
pub fn wheel(k: &mut Kb, c: Vec3, r: f32, w: f32) {
    tube(k, c - Vec3::X * w * 0.5, c + Vec3::X * w * 0.5, r, r, 12, &paint(TYRE));
    tube(k, c - Vec3::X * (w * 0.5 + 0.02), c + Vec3::X * (w * 0.5 + 0.02), r * 0.55, r * 0.55, 10, &steel(GREY));
}

/// A braced box girder (four chords and diagonals) between two points, `w` square.
pub fn truss(k: &mut Kb, a: Vec3, b: Vec3, w: f32, t: f32, m: &Mat) {
    let d = b - a;
    let len = d.length();
    let z = d / len.max(0.01);
    let x = if z.y.abs() > 0.9 { Vec3::X } else { Vec3::Y.cross(z).normalize() };
    let y = z.cross(x);
    let c = [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(p, q)| (x * p + y * q) * w * 0.5);
    for q in c {
        bar(k, a + q, b + q, t, m);
    }
    let n = (len / (w * 1.25)).round().max(1.0) as usize;
    for i in 0..n {
        let (p, q) = (a + d * (i as f32 / n as f32), a + d * ((i + 1) as f32 / n as f32));
        for j in 0..4 {
            let (e, f) = (c[j], c[(j + 1) % 4]);
            if (i + j) % 2 == 0 { bar(k, p + e, q + f, t * 0.6, m) } else { bar(k, p + f, q + e, t * 0.6, m) }
        }
    }
}

/// A handrail along points: posts, a top and a middle rail.
pub fn rail(k: &mut Kb, pts: &[Vec3], m: &Mat) {
    for w in pts.windows(2) {
        let n = (w[0].distance(w[1]) / 2.0).ceil().max(1.0) as i32;
        for i in 0..=n {
            let p = w[0].lerp(w[1], i as f32 / n as f32);
            bar(k, p, p + Vec3::Y * 1.05, 0.045, m);
        }
        for h in [0.55, 1.05] {
            bar(k, w[0] + Vec3::Y * h, w[1] + Vec3::Y * h, 0.045, m);
        }
    }
}

/// Text on a side of something, sized to fit.
#[allow(clippy::too_many_arguments)]
pub fn sign(k: &mut Kb, s: &SiteItem, kind: &str, o: Vec3, right: Vec3, up: Vec3, h: f32, wide: f32, m: &Mat) {
    if !s.text.is_empty() {
        lettering::write(k, o, right, up, &Text::new(&s.text, lettering::face_for(s.year, &s.region, kind, s.seed), h).fit(wide), m);
    }
}

/// Turn and move everything added since `from`.
pub fn shift(k: &mut Kb, from: usize, r: Mat3, by: Vec3) {
    for q in &mut k.m.vertices[from..] {
        q.pos = (r * Vec3::from(q.pos) + by).to_array();
        let n = q.normal;
        let d = v((n & 0xff) as u8 as i8 as f32, ((n >> 8) & 0xff) as u8 as i8 as f32, ((n >> 16) & 0xff) as u8 as i8 as f32);
        q.normal = crate::treegen::pack_snorm((r * d).normalize_or(Vec3::Y)) | (n & 0xff00_0000);
    }
}

fn hash(seed: u64, i: u64) -> f32 {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ i.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 31;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 29)) & 0xffff) as f32 / 65535.0
}

/// Shipping container colours: the ones seen in any yard.
const BOXES: [[f32; 3]; 9] = [[0.5, 0.16, 0.1], [0.1, 0.22, 0.42], [0.16, 0.36, 0.26], [0.74, 0.74, 0.72], [0.72, 0.35, 0.08], [0.32, 0.1, 0.12], [0.36, 0.4, 0.44], [0.08, 0.38, 0.5], [0.64, 0.52, 0.12]];

/// One container, its length along z, standing at `o` (middle of its foot).
pub fn container(k: &mut Kb, o: Vec3, len: f32, h: f32, col: [f32; 3], doors: bool) {
    let w = 2.44;
    bx(k, o + Vec3::Y * h * 0.5, v(w - 0.08, h - 0.1, len - 0.08), &steel(col).layer(1));
    let f = paint(col.map(|c| c * 0.8));
    for x in [-1.0f32, 1.0] {
        for z in [-1.0f32, 1.0] {
            bx(k, o + v(x * (w * 0.5 - 0.08), h * 0.5, z * (len * 0.5 - 0.08)), v(0.16, h, 0.16), &f);
        }
        for y in [0.08, h - 0.06] {
            bx(k, o + v(x * (w * 0.5 - 0.05), y, 0.0), v(0.1, 0.14, len - 0.3), &f);
        }
    }
    if doors {
        for x in [-0.85, -0.35, 0.35, 0.85] {
            bar(k, o + v(x, 0.15, -len * 0.5 - 0.01), o + v(x, h - 0.15, -len * 0.5 - 0.01), 0.045, &steel(GREY));
        }
    }
}

/// A block of containers filling `size`: rows across x, their length along z.
fn stack(k: &mut Kb, s: &SiteItem) {
    let [w, h, l] = s.size;
    let (nx, ny) = (((w + 0.1) / 2.6).floor().max(1.0) as i32, (h / 2.6).round().max(1.0) as i32);
    let long = if l > 11.0 { 12.19 } else { 6.06 };
    let nz = ((l + 0.4) / (long + 0.4)).floor().max(1.0) as i32;
    for ix in 0..nx {
        for iz in 0..nz {
            let id = (ix * 31 + iz * 7) as u64;
            // stacks are uneven, lower at the ends
            let top = (ny as f32 * (0.45 + 0.75 * hash(s.seed, id))).round().clamp(1.0, ny as f32) as i32;
            for iy in 0..top {
                let q = hash(s.seed ^ 77, id * 8 + iy as u64);
                let col = if q < 0.25 && !s.colors.is_empty() { s.colors[0] } else { BOXES[(q * 8.99) as usize] };
                let o = v((ix as f32 - (nx - 1) as f32 * 0.5) * 2.6, iy as f32 * 2.6, (iz as f32 - (nz - 1) as f32 * 0.5) * (long + 0.4));
                if long > 10.0 && hash(s.seed ^ 3, id * 8 + iy as u64) < 0.2 {
                    for z in [-3.07, 3.07] {
                        container(k, o + v(0.0, 0.0, z), 6.06, 2.59, BOXES[(hash(s.seed ^ 5, id * 16 + iy as u64 * 2 + (z > 0.0) as u64) * 8.99) as usize], iy == 0);
                    }
                } else {
                    container(k, o, long, 2.59, col, iy == 0 || iy + 1 == top);
                }
            }
        }
    }
}

/// Lorry: a rigid one before the motorways, else a tractor with a box trailer or a container. Its front along -z.
fn lorry(k: &mut Kb, s: &SiteItem) {
    let [w, h, l] = s.size;
    let c0 = s.col(0, [0.7, 0.7, 0.7]);
    let c1 = s.col(1, WHITE);
    let old = s.tech < 6.8;
    let hw = w * 0.5;
    if s.tech < 6.0 {
        // a horse wagon
        bx(k, v(0.0, 1.15, 0.3), v(w * 0.8, 0.12, l * 0.6), &Mat::new(M_WOOD, [0.42, 0.3, 0.2]));
        for x in [-1.0f32, 1.0] {
            bx(k, v(x * w * 0.4, 1.45, 0.3), v(0.06, 0.6, l * 0.6), &Mat::new(M_TIMBER, [0.4, 0.27, 0.18]));
            for (z, r) in [(-l * 0.18, 0.5), (l * 0.2, 0.65)] {
                tube(k, v(x * w * 0.46, r, z), v(x * (w * 0.46 + 0.08), r, z), r, r, 14, &Mat::new(M_WOOD, [0.3, 0.2, 0.13]));
            }
            bar(k, v(x * 0.35, 0.9, -l * 0.25), v(x * 0.35, 0.95, -l * 0.5), 0.09, &Mat::new(M_WOOD, [0.42, 0.3, 0.2]));
        }
        for i in 0..6 {
            bx(k, v(((i % 2) as f32 - 0.5) * w * 0.36, 1.55, 0.3 + ((i / 2) as f32 - 1.0) * l * 0.18), v(w * 0.32, 0.65, l * 0.15), &Mat::new(M_TIMBER, [0.52, 0.4, 0.27]));
        }
        return;
    }
    let cab = if old { 2.6 } else { 2.3 };
    let hood = if old { 1.7 } else { 0.0 };
    let z0 = -l * 0.5;
    bx(k, v(0.0, 0.85, 0.0), v(0.9, 0.25, l - 0.4), &paint(DARK));
    let ch = if old { 2.5 } else { h * 0.88 };
    if hood > 0.0 {
        bx(k, v(0.0, 1.15, z0 + hood * 0.5), v(w * 0.62, 0.9, hood), &paint(c0));
        bx(k, v(0.0, 1.1, z0 - 0.02), v(w * 0.4, 0.7, 0.06), &steel(GREY).layer(1));
    }
    bx(k, v(0.0, 0.55 + (ch - 0.55) * 0.5, z0 + hood + cab * 0.5 - hood * 0.35), v(w * 0.96, ch - 0.55, cab - hood * 0.7 * 0.5), &paint(c0));
    let zf = z0 + hood * 0.83 - 0.02;
    bx(k, v(0.0, ch * 0.74, zf + 0.01), v(w * 0.86, ch * 0.27, 0.05), &paint(DARK));
    for x in [-1.0f32, 1.0] {
        bx(k, v(x * (hw * 0.96 + 0.005), ch * 0.72, zf + 0.75), v(0.03, ch * 0.24, 0.8), &paint(DARK));
        bx(k, v(x * hw * 0.72, 0.85, z0 - 0.03), v(0.34, 0.2, 0.05), &Mat::new(M_GLOW, [1.0, 0.95, 0.8]).layer(64 + 20));
        bx(k, v(x * hw * 0.8, 0.95, l * 0.5 + 0.01), v(0.3, 0.14, 0.05), &Mat::new(M_GLOW, [0.8, 0.05, 0.03]).layer(64 + 10));
        bar(k, v(x * (hw + 0.15), ch * 0.62, zf + 0.25), v(x * (hw + 0.15), ch * 0.88, zf + 0.25), 0.12, &paint(DARK));
    }
    let b0 = z0 + hood * 0.75 + cab + 0.35;
    if s.kind == "tank_lorry" || s.kind == "fuel_truck" {
        let r = (h - 1.3) * 0.5;
        tube(k, v(0.0, 1.25 + r, b0), v(0.0, 1.25 + r, l * 0.5 - 0.1), r, r, 18, &steel(c1));
        bx(k, v(0.0, 1.25 + r * 2.0, (b0 + l * 0.5) * 0.5), v(0.5, 0.12, (l * 0.5 - b0) * 0.8), &steel(GREY));
    } else {
        let (y0, y1) = (1.15, h);
        let m = if old { Mat::new(M_TIMBER, c1.map(|c| c * 0.7)) } else { paint(c1) };
        bx(k, v(0.0, (y0 + y1) * 0.5, (b0 + l * 0.5) * 0.5), v(w, y1 - y0, l * 0.5 - b0), &m);
        for x in [-1.0f32, 1.0] {
            sign(k, s, "freight", v(x * (hw + 0.012), y0 + (y1 - y0) * 0.45, (b0 + l * 0.5) * 0.5), v(0.0, 0.0, -x), Vec3::Y, (y1 - y0) * 0.26, (l * 0.5 - b0) * 0.8, &paint(c0));
            bx(k, v(x * (hw + 0.006), y0 + 0.12, (b0 + l * 0.5) * 0.5), v(0.01, 0.1, l * 0.5 - b0 - 0.2), &paint(c0));
        }
    }
    let r = 0.5;
    let mut ax = vec![z0 + 1.35];
    if l > 11.0 {
        ax.extend([b0 + 0.9, b0 + 2.1, l * 0.5 - 3.6, l * 0.5 - 2.4, l * 0.5 - 1.2]);
    } else {
        ax.push(l * 0.5 - 1.6);
    }
    for z in ax {
        for x in [-1.0f32, 1.0] {
            wheel(k, v(x * (hw - 0.18), r, z), r, 0.32);
        }
    }
}

/// A small works vehicle: a body with a cab at the front.
fn cart(k: &mut Kb, s: &SiteItem) {
    let [w, h, l] = s.size;
    let c = s.col(0, YELLOW);
    bx(k, v(0.0, h * 0.36, 0.0), v(w, h * 0.38, l), &paint(c));
    bx(k, v(0.0, h * 0.72, -l * 0.18), v(w * 0.72, h * 0.5, l * 0.24), &paint(DARK));
    bx(k, v(0.0, h * 0.98, -l * 0.18), v(w * 0.8, 0.08, l * 0.28), &paint(c));
    for x in [-1.0f32, 1.0] {
        for z in [-0.32, 0.32] {
            wheel(k, v(x * w * 0.44, 0.38, z * l), 0.38, 0.26);
        }
    }
    bx(k, v(0.0, h + 0.08, -l * 0.18), v(0.14, 0.14, 0.14), &Mat::new(M_GLOW, [1.0, 0.55, 0.1]).layer(30));
}

fn item(k: &mut Kb, s: &SiteItem) {
    let [w, h, l] = s.size;
    let (hw, hl) = (w * 0.5, l * 0.5);
    let conc = Mat::new(M_CONCRETE, [0.62, 0.61, 0.58]);
    let wood = Mat::new(M_WOOD, [0.4, 0.3, 0.2]);
    let grey = steel(GREY);
    let c0 = s.col(0, [0.12, 0.3, 0.5]);
    match s.kind.as_str() {
        // ---------------------------------------------------------- airfield
        "windsock" => {
            tube(k, v(0.0, 0.0, 0.0), v(0.0, h, 0.0), 0.09, 0.06, 8, &paint(WHITE));
            let o = v(0.0, h - 0.4, 0.0);
            for i in 0..5 {
                let (a, b) = (i as f32 / 5.0, (i + 1) as f32 / 5.0);
                let p = |t: f32| o + v(0.0, -0.45 * t * t, 0.15 + (l - 0.3) * t);
                tube(k, p(a), p(b), 0.42 - 0.24 * a, 0.42 - 0.24 * b, 12, &paint(if i % 2 == 0 { [0.9, 0.35, 0.05] } else { WHITE }));
            }
        }
        "papi" => {
            for x in [-0.3, 0.3] {
                bar(k, v(x, 0.0, 0.0), v(x, 0.4, 0.0), 0.06, &grey);
            }
            bx(k, v(0.0, 0.58, 0.0), v(0.9, 0.36, 1.0), &paint([0.85, 0.4, 0.06]));
            bx(k, v(0.0, 0.6, -0.51), v(0.7, 0.2, 0.03), &Mat::new(M_GLOW, if s.seed % 4 < 2 { [1.0, 1.0, 0.95] } else { [1.0, 0.1, 0.05] }).layer(60));
        }
        "localizer" => {
            let n = (w / 2.0) as i32;
            for i in 0..=n {
                let x = -hw + i as f32 * w / n as f32;
                bar(k, v(x, 0.0, 0.0), v(x, h - 0.4, 0.0), 0.1, &paint([0.85, 0.4, 0.06]));
                bar(k, v(x, h - 0.4, -0.9), v(x, h - 0.4, 0.7), 0.05, &grey);
                for z in [-0.8, -0.4, 0.0, 0.4] {
                    bar(k, v(x - 0.45, h - 0.4, z), v(x + 0.45, h - 0.4, z), 0.03, &grey);
                }
            }
            bar(k, v(-hw, h * 0.5, 0.0), v(hw, h * 0.5, 0.0), 0.08, &paint([0.85, 0.4, 0.06]));
        }
        "glide_mast" => {
            for i in 0..(h / 3.5) as i32 {
                truss(k, v(0.0, i as f32 * 3.5, 0.0), v(0.0, (i + 1) as f32 * 3.5, 0.0), 0.6, 0.06, &paint(if i % 2 == 0 { [0.85, 0.25, 0.05] } else { WHITE }));
            }
            for y in [0.3, 0.6, 0.9] {
                bx(k, v(0.0, h * y, -0.5), v(2.4, 0.4, 0.3), &paint(WHITE));
            }
            bx(k, v(3.0, 1.2, 1.0), v(2.6, 2.4, 2.2), &paint([0.85, 0.4, 0.06]));
        }
        "taxi_sign" => {
            for x in [-0.8, 0.8] {
                bar(k, v(x, 0.0, 0.0), v(x, 0.3, 0.0), 0.08, &paint(DARK));
            }
            bx(k, v(0.0, 0.3 + (h - 0.3) * 0.5, 0.0), v(w, h - 0.3, 0.22), &paint(DARK));
            // black on yellow: what is ahead
            for z in [-1.0f32, 1.0] {
                bx(k, v(0.0, 0.3 + (h - 0.3) * 0.5, z * 0.112), v(w - 0.1, h - 0.4, 0.01), &Mat::new(M_GLOW, [0.95, 0.72, 0.06]).layer(64 + 16));
                lettering::write(k, v(0.0, 0.44, z * 0.125), v(z, 0.0, 0.0), Vec3::Y, &Text::new(&s.text, lettering::Face::Sans, h * 0.5).fit(w - 0.4), &paint(DARK));
            }
        }
        "jet_bridge" => {
            // from the building (+z end) to the cab at the aircraft door (-z end); size[1] is the door sill
            let (y0, hh) = (h, 2.7);
            let body = paint(s.col(0, [0.82, 0.83, 0.84]));
            let cab = 3.6;
            let cut = -hl + cab + (l - cab) * 0.45;
            for (a, b, q) in [(cut - 1.0, hl, 0.0), (-hl + cab - 0.4, cut, 0.18)] {
                let (c, d) = (v(0.0, y0 + hh * 0.5 + q * 0.4, (a + b) * 0.5), b - a);
                bx(k, c, v(2.9 - q * 2.0, hh - q, d), &body);
                bx(k, c + Vec3::Y * 0.15, v(2.92 - q * 2.0, 1.15, d - 1.2), &Mat::new(M_GLASS, [0.25, 0.3, 0.34]).layer(3));
            }
            bx(k, v(0.0, y0 + 1.5, -hl + cab * 0.5), v(3.5, 3.1, cab), &paint(DARK));
            bx(k, v(0.0, y0 + 3.1, -hl + cab * 0.5 - 0.2), v(3.8, 0.18, cab + 0.4), &body);
            bx(k, v(-1.76, y0 + 1.7, -hl + cab * 0.5), v(0.04, 1.2, 1.8), &Mat::new(M_GLASS, [0.25, 0.3, 0.34]).layer(3));
            // the drive column with its wheels, the fixed column at the building
            let z = -hl + cab + 1.6;
            for x in [-1.0f32, 1.0] {
                bar(k, v(x * 1.75, 0.6, z), v(x * 1.75, y0 + hh * 0.8, z), 0.34, &grey);
                wheel(k, v(x * 1.2, 0.55, z), 0.55, 0.45);
            }
            bx(k, v(0.0, 0.75, z), v(3.8, 0.4, 0.7), &grey);
            tube(k, v(0.0, 0.0, hl - 1.2), v(0.0, y0, hl - 1.2), 0.42, 0.42, 14, &grey);
            // service stair
            let n = (y0 / 0.22) as i32;
            for i in 0..n {
                bx(k, v(2.4, (i as f32 + 0.5) * 0.22, -hl + 1.0 + i as f32 * 0.26), v(0.9, 0.04, 0.26), &grey);
            }
            for x in [1.95, 2.85] {
                bar(k, v(x, 0.0, -hl + 0.9), v(x, y0, -hl + 0.9 + n as f32 * 0.26), 0.08, &paint(YELLOW));
                bar(k, v(x, 1.0, -hl + 0.9), v(x, y0 + 1.0, -hl + 0.9 + n as f32 * 0.26), 0.05, &paint(YELLOW));
            }
        }
        "air_stairs" => {
            let n = (h / 0.22) as i32;
            for i in 0..n {
                bx(k, v(0.0, (i as f32 + 0.5) * 0.22 + 0.3, hl - 1.0 - i as f32 * (l - 2.2) / n as f32), v(w * 0.72, 0.05, 0.32), &grey);
            }
            let (a, b) = (v(0.0, 0.3, hl - 0.8), v(0.0, h + 0.2, -hl + 1.2));
            for x in [-1.0f32, 1.0] {
                let q = v(x * w * 0.39, 0.0, 0.0);
                bar(k, a + q, b + q, 0.22, &paint(WHITE));
                bar(k, a + q + Vec3::Y, b + q + Vec3::Y, 0.06, &grey);
                bar(k, b + q, b + q + Vec3::Y, 0.06, &grey);
                bar(k, v(x * w * 0.36, 0.4, -hl + 1.2), b + q, 0.14, &paint(WHITE));
                for z in [-hl + 1.0, hl - 1.2] {
                    wheel(k, v(x * w * 0.42, 0.3, z), 0.3, 0.2);
                }
            }
            bx(k, v(0.0, h + 0.2, -hl + 0.6), v(w * 0.8, 0.1, 1.3), &grey);
        }
        "baggage_train" => {
            // a small tractor and three carts
            let t = 2.4;
            bx(k, v(0.0, 0.65, -hl + t * 0.5), v(1.3, 0.6, t), &paint(YELLOW));
            bx(k, v(0.0, 1.35, -hl + t * 0.62), v(1.2, 0.8, 0.9), &paint(DARK));
            for z in [-hl + 0.5, -hl + t - 0.5] {
                for x in [-0.6, 0.6] {
                    wheel(k, v(x, 0.3, z), 0.3, 0.18);
                }
            }
            for i in 0..3 {
                let z = -hl + t + 0.5 + 1.3 + i as f32 * 2.95;
                bx(k, v(0.0, 0.45, z), v(1.5, 0.12, 2.5), &grey);
                bar(k, v(0.0, 0.4, z - 1.25), v(0.0, 0.4, z - 1.75), 0.08, &grey);
                for x in [-0.6, 0.6] {
                    for q in [-0.8, 0.8] {
                        wheel(k, v(x, 0.22, z + q), 0.22, 0.14);
                    }
                    for q in [-1.2, 1.2] {
                        bar(k, v(x * 1.2, 0.5, z + q), v(x * 1.2, 1.7, z + q), 0.05, &grey);
                    }
                }
                bx(k, v(0.0, 1.72, z), v(1.55, 0.04, 2.5), &paint([0.3, 0.42, 0.5]));
                for j in 0..7 {
                    let u = (i * 7 + j) as u64;
                    let c = [[0.1, 0.1, 0.12], [0.35, 0.08, 0.08], [0.1, 0.16, 0.32], [0.3, 0.3, 0.3], [0.28, 0.2, 0.12]][(hash(s.seed, u) * 4.99) as usize];
                    bx(k, v(((j % 2) as f32 - 0.5) * 0.7, 0.66 + (j / 4) as f32 * 0.36, z + ((j / 2 % 2) as f32 - 0.5) * 1.1 + 0.1 * hash(s.seed, u + 40)), v(0.5, 0.33, 0.75), &paint(c));
                }
            }
        }
        "belt_loader" => {
            cart(k, &SiteItem { size: [w, 1.5, l * 0.62], ..s.clone() });
            k.beam(v(-0.35, 0.9, hl - 0.3), v(-0.35, h, -hl), Vec3::X.cross(v(0.0, h - 0.9, -l + 0.3)).normalize(), 0.9, 0.16, &paint(DARK));
            for x in [-0.82, 0.12] {
                bar(k, v(x, 1.0, hl - 0.3), v(x, h + 0.1, -hl), 0.09, &paint(YELLOW));
            }
        }
        "fuel_truck" | "tank_lorry" | "lorry" => lorry(k, s),
        "tug" | "forklift" | "yard_tractor" => {
            cart(k, s);
            if s.kind == "forklift" {
                for x in [-0.4, 0.4] {
                    bar(k, v(x, 0.1, -hl - 0.1), v(x, h * 1.25, -hl - 0.1), 0.1, &paint(DARK));
                    bx(k, v(x, 0.12, -hl - 0.75), v(0.12, 0.05, 1.2), &grey);
                }
            }
        }
        "fuel_pump" => {
            bx(k, v(0.0, 0.08, 0.0), v(w + 0.6, 0.16, l + 0.6), &conc);
            bx(k, v(0.0, h * 0.42, 0.0), v(w * 0.7, h * 0.74, l * 0.6), &paint(RED));
            tube(k, v(0.0, h * 0.9, -0.1), v(0.0, h * 0.9, 0.1), 0.24, 0.24, 14, &paint(WHITE));
        }
        "flood_mast" | "lamp_mast" => {
            let flood = s.kind == "flood_mast";
            tube(k, Vec3::ZERO, v(0.0, h, 0.0), if flood { 0.28 } else { 0.1 }, if flood { 0.14 } else { 0.06 }, 10, &grey);
            bx(k, v(0.0, 0.3, 0.0), v(0.8, 0.6, 0.8), &conc);
            let glow = Mat::new(M_GLOW, [1.0, 0.93, 0.8]).layer(64 + 63);
            if flood {
                for i in 0..2 {
                    let y = h - 0.4 - i as f32 * 0.9;
                    bar(k, v(-1.4, y, -0.2), v(1.4, y, -0.2), 0.12, &grey);
                    for j in 0..4 {
                        let x = -1.2 + j as f32 * 0.8;
                        bx(k, v(x, y + 0.1, -0.4), v(0.6, 0.45, 0.25), &paint(DARK));
                        k.quad_uv([v(x - 0.26, y - 0.1, -0.55), v(x + 0.26, y - 0.1, -0.55), v(x + 0.26, y + 0.28, -0.54), v(x - 0.26, y + 0.28, -0.54)], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], v(0.0, -0.4, -1.0).normalize(), &glow, [1.0; 4]);
                    }
                }
            } else {
                bar(k, v(0.0, h - 0.05, 0.0), v(0.0, h + 0.1, -1.6), 0.08, &grey);
                bx(k, v(0.0, h + 0.08, -1.7), v(0.32, 0.12, 0.8), &paint(DARK));
                bx(k, v(0.0, h + 0.01, -1.7), v(0.24, 0.03, 0.66), &glow);
            }
        }
        "radar" => {
            truss(k, Vec3::ZERO, v(0.0, h * 0.75, 0.0), 2.6, 0.16, &paint([0.8, 0.3, 0.08]));
            bx(k, v(0.0, h * 0.76, 0.0), v(4.4, 0.25, 4.4), &grey);
            tube(k, v(0.0, h * 0.76, 0.0), v(0.0, h * 0.84, 0.0), 0.5, 0.5, 12, &paint(WHITE));
            let ring = |y: f32, d: f32| (0..20).map(|i| { let a = i as f32 / 20.0 * TAU; v(a.cos() * w * 0.5 * d, h * 0.92 + a.sin() * h * 0.08 * d, -0.4 + y) }).collect::<Vec<_>>();
            loft(k, &[ring(0.7, 0.3), ring(0.25, 0.75), ring(-0.1, 1.0), ring(-0.16, 1.0)], |_, _| paint(WHITE), true);
            bx(k, v(5.0, 1.5, 2.0), v(5.0, 3.0, 4.0), &paint(WHITE));
        }
        "landing_pad" => {
            tube(k, Vec3::ZERO, v(0.0, h, 0.0), hw, hw, 40, &conc);
            for i in 0..24 {
                let a = i as f32 / 24.0 * TAU;
                bx(k, v(a.cos() * (hw - 0.4), h + 0.04, a.sin() * (hw - 0.4)), v(0.25, 0.08, 0.25), &Mat::new(M_GLOW, [0.1, 1.0, 0.4]).layer(64 + 40));
            }
            let p = paint(WHITE);
            for x in [-2.0, 2.0] {
                bx(k, v(x, h + 0.012, 0.0), v(0.8, 0.02, 6.0), &p);
            }
            bx(k, v(0.0, h + 0.012, 0.0), v(4.0, 0.02, 0.8), &p);
        }
        "launch_mount" => {
            for (x, z) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                k.beam(v(x * 9.0, 0.0, z * 9.0), v(x * 5.5, 9.0, z * 5.5), Vec3::X, 2.4, 2.4, &conc);
            }
            tube(k, v(0.0, 7.6, 0.0), v(0.0, 9.0, 0.0), 8.6, 8.6, 28, &steel([0.35, 0.36, 0.38]));
            let tx = -w * 0.33;
            truss(k, v(tx, 0.0, 0.0), v(tx, h, 0.0), 9.0, 0.7, &steel([0.42, 0.44, 0.47]));
            for i in 1..(h / 12.0) as i32 {
                bx(k, v(tx, i as f32 * 12.0, 0.0), v(9.4, 0.25, 9.4), &grey);
            }
            for y in [0.55, 0.8] {
                truss(k, v(tx + 4.5, h * y, 0.0), v(-4.6, h * y, 0.0), 2.2, 0.25, &paint(RED));
            }
            bar(k, v(tx, h, 0.0), v(tx, h + 12.0, 0.0), 0.35, &paint(WHITE));
        }
        "rocket" => {
            let r = hw * 0.5;
            let (white, col) = (paint(WHITE), paint(c0));
            let y = |t: f32| t * h;
            let ring = |t: f32, q: f32| (0..28).map(|i| { let a = i as f32 / 28.0 * TAU; v(a.cos() * r * q, y(t), a.sin() * r * q) }).collect::<Vec<_>>();
            let prof = [(0.03, 1.0), (0.1, 1.0), (0.55, 1.0), (0.57, 1.0), (0.82, 1.0), (0.88, 0.9), (0.94, 0.65), (0.98, 0.33), (1.0, 0.04)];
            loft(k, &prof.map(|(t, q)| ring(t, q)), |i, _| if i == 2 { white } else if i == 0 { paint(DARK) } else if i == 1 { white } else { steel([0.75, 0.76, 0.78]) }, true);
            for i in 0..7 {
                let a = i as f32 / 6.0 * TAU;
                let q = if i == 6 { 0.0 } else { r * 0.6 };
                tube(k, v(a.cos() * q, y(0.035), a.sin() * q), v(a.cos() * q, 0.0, a.sin() * q), 0.35, 0.7, 14, &steel([0.3, 0.28, 0.26]));
            }
            for i in 0..4 {
                let a = i as f32 / 4.0 * TAU + PI / 4.0;
                let d = v(a.cos(), 0.0, a.sin());
                k.beam(d * (r + 1.0) + Vec3::Y * y(0.5), d * (r + 1.0) + Vec3::Y * y(0.56), d.cross(Vec3::Y), 2.2, 0.3, &steel(DARK));
                k.beam(d * (r * 1.05) + Vec3::Y * y(0.04), d * (r * 1.05) + Vec3::Y * y(0.2), d.cross(Vec3::Y), 1.0, 0.5, &col);
            }
            lettering::write(k, v(-0.75, y(0.3), -r - 0.03), Vec3::Y, -Vec3::X, &Text::new(&s.text, lettering::Face::Wide, 1.6).fit(h * 0.3), &col);
        }
        // ---------------------------------------------------------- stores and heaps
        "barrels" => {
            let n = ((w / 0.65) as i32).max(1);
            for i in 0..n {
                for j in 0..((l / 0.65) as i32).max(1) {
                    let o = v((i as f32 + 0.5) * 0.65 - n as f32 * 0.325, 0.0, (j as f32 + 0.5) * 0.65 - hl);
                    let two = hash(s.seed, (i * 9 + j) as u64) > 0.5 && h > 1.4;
                    for q in 0..if two { 2 } else { 1 } {
                        let b = o + Vec3::Y * q as f32 * 0.88;
                        if s.tech > 5.8 {
                            tube(k, b, b + Vec3::Y * 0.87, 0.29, 0.29, 12, &steel(s.col(0, [0.12, 0.25, 0.4])));
                            tube(k, b + Vec3::Y * 0.42, b + Vec3::Y * 0.46, 0.305, 0.305, 12, &steel(s.col(0, [0.12, 0.25, 0.4])));
                        } else {
                            tube(k, b, b + Vec3::Y * 0.43, 0.25, 0.31, 12, &Mat::new(M_TIMBER, [0.45, 0.32, 0.2]));
                            tube(k, b + Vec3::Y * 0.43, b + Vec3::Y * 0.87, 0.31, 0.25, 12, &Mat::new(M_TIMBER, [0.45, 0.32, 0.2]));
                            for y in [0.12, 0.72] {
                                tube(k, b + Vec3::Y * y, b + Vec3::Y * (y + 0.05), 0.295, 0.295, 12, &steel([0.25, 0.23, 0.22]));
                            }
                        }
                    }
                }
            }
        }
        "amphorae" => {
            for i in 0..((w / 0.42) as i32) {
                for j in 0..((l / 0.42) as i32) {
                    let o = v(-hw + 0.21 + i as f32 * 0.42, 0.0, -hl + 0.21 + j as f32 * 0.42);
                    let clay = Mat::new(M_PLASTER, [0.68, 0.42, 0.27]);
                    tube(k, o + Vec3::Y * 0.02, o + Vec3::Y * 0.55, 0.06, 0.17, 10, &clay);
                    tube(k, o + Vec3::Y * 0.55, o + Vec3::Y * 0.78, 0.17, 0.06, 10, &clay);
                    tube(k, o + Vec3::Y * 0.78, o + Vec3::Y * 1.0, 0.055, 0.075, 10, &clay);
                }
            }
        }
        "crates" | "sacks" | "pallets" => {
            let (cx, cy, cz) = match s.kind.as_str() { "sacks" => (0.75, 0.28, 0.5), "pallets" => (1.25, 1.5, 1.05), _ => (1.1, 0.9, 1.1) };
            let (nx, ny, nz) = ((w / cx).max(1.0) as i32, (h / cy).max(1.0) as i32, (l / cz).max(1.0) as i32);
            for i in 0..nx {
                for j in 0..nz {
                    let id = (i * 13 + j) as u64;
                    let top = (ny as f32 * (0.35 + 0.8 * hash(s.seed, id))).round().clamp(1.0, ny as f32) as i32;
                    for q in 0..top {
                        let t = 0.86 + 0.2 * hash(s.seed ^ 9, id * 7 + q as u64);
                        let o = v((i as f32 + 0.5) * cx - nx as f32 * cx * 0.5, q as f32 * cy + cy * 0.5, (j as f32 + 0.5) * cz - nz as f32 * cz * 0.5);
                        match s.kind.as_str() {
                            "sacks" => bx(k, o, v(cx * 0.97, cy * 0.96, cz * 0.96), &Mat::new(M_PLASTER, [0.66 * t, 0.57 * t, 0.42 * t])),
                            "pallets" => {
                                bx(k, o - Vec3::Y * (cy * 0.5 - 0.08), v(cx * 0.96, 0.14, cz * 0.96), &Mat::new(M_TIMBER, [0.55, 0.43, 0.3]));
                                let c = [[0.62, 0.48, 0.33], [0.8, 0.8, 0.8], [0.25, 0.35, 0.5]][(hash(s.seed ^ 4, id) * 2.99) as usize];
                                bx(k, o + Vec3::Y * 0.07, v(cx * 0.9, cy - 0.2, cz * 0.9), &paint(c.map(|c| c * t)));
                            }
                            _ => {
                                bx(k, o, v(cx * 0.92, cy * 0.96, cz * 0.92), &Mat::new(M_TIMBER, [0.52 * t, 0.4 * t, 0.27 * t]));
                                for y in [-0.38, 0.38] {
                                    bx(k, o + Vec3::Y * cy * y, v(cx * 0.95, 0.09, cz * 0.95), &Mat::new(M_WOOD, [0.45 * t, 0.34 * t, 0.23 * t]));
                                }
                            }
                        }
                    }
                }
            }
        }
        "logs" => {
            let r = 0.28;
            let mut row = (w / (2.0 * r)) as i32;
            let mut y = r;
            while row > 1 && y < h {
                for i in 0..row {
                    let q = r * (0.8 + 0.2 * hash(s.seed, (row * 40 + i) as u64));
                    tube(k, v((i as f32 - (row - 1) as f32 * 0.5) * 2.0 * r, y, -hl), v((i as f32 - (row - 1) as f32 * 0.5) * 2.0 * r, y, hl), q, q * 0.9, 9, &Mat::new(M_WOOD, [0.36, 0.26, 0.18]));
                }
                row -= 1;
                y += r * 1.75;
            }
        }
        "heap" => {
            // ore, coal or sand at its angle of repose, a long ridge
            let c = s.col(0, [0.08, 0.08, 0.085]);
            let m = Mat::new(M_RUBBLE, c);
            let ring = |t: f32| -> Vec<Vec3> {
                (0..28).map(|i| {
                    let a = i as f32 / 28.0 * TAU;
                    let q = 1.0 - t;
                    let j = 1.0 + 0.09 * (hash(s.seed, i as u64) - 0.5) * (1.0 - t);
                    let core = (hl - hw).max(0.0);
                    v(a.cos() * hw * q * j, h * t, a.sin() * hw * q * j + core * a.sin().signum() * (a.sin().abs()).sqrt())
                }).collect()
            };
            loft(k, &[ring(0.0), ring(0.3), ring(0.65), ring(0.9), ring(0.99)], |_, _| m, true);
        }
        "container_stack" => stack(k, s),
        // ---------------------------------------------------------- cranes
        "sts_crane" => {
            // ship-to-shore gantry: x along the quay, the boom reaches out over the water to -z
            let c = paint(s.col(0, [0.12, 0.3, 0.55]));
            let (gx, gz) = (hw - 1.0, l * 0.13);
            let deck = h * 0.62;
            for x in [-gx, gx] {
                for z in [-gz, gz] {
                    bx(k, v(x, deck * 0.5 + 0.8, z), v(1.5, deck - 1.6, 1.8), &c);
                    bx(k, v(x, 0.9, z), v(5.2, 0.8, 1.2), &c);
                    for q in [-1.8, -0.7, 0.7, 1.8] {
                        tube(k, v(x + q, 0.4, z - 0.25), v(x + q, 0.4, z + 0.25), 0.4, 0.4, 12, &steel(DARK));
                    }
                }
                bx(k, v(x, 6.5, 0.0), v(1.1, 1.6, gz * 2.0), &c);
                bx(k, v(x, deck, 0.0), v(1.3, 1.6, gz * 2.0 + 1.8), &c);
                bar(k, v(x, 7.0, -gz), v(x, deck - 0.5, gz), 0.8, &c);
                // the A-frame above
                bar(k, v(x, deck, -gz), v(x * 0.35, h, -gz * 0.5), 0.9, &c);
                bar(k, v(x, deck, gz), v(x * 0.35, h, -gz * 0.5), 0.7, &c);
            }
            for z in [-gz, gz] {
                bx(k, v(0.0, deck, z), v(gx * 2.0, 1.8, 1.4), &c);
            }
            bx(k, v(0.0, 6.5, gz), v(gx * 2.0, 1.4, 1.0), &c);
            for x in [-2.6, 2.6] {
                bx(k, v(x, deck + 1.9, 0.0), v(0.9, 2.0, l), &c);
                for (z, y) in [(-hl * 0.92, deck + 3.0), (-hl * 0.55, deck + 3.0), (hl * 0.8, deck + 3.0)] {
                    bar(k, v(x * 0.6, h, -gz * 0.5), v(x, y, z), 0.28, &c);
                }
            }
            let n = (l / 7.0) as i32;
            for i in 0..=n {
                bx(k, v(0.0, deck + 2.6, -hl + i as f32 * l / n as f32), v(5.2, 0.35, 0.4), &c);
            }
            // machinery house, driver's cab under the trolley, spreader on its ropes
            bx(k, v(0.0, deck + 5.0, gz + 6.5), v(7.0, 4.2, 9.0), &paint(WHITE));
            sign(k, s, "freight", v(-3.52, deck + 4.4, gz + 6.5), v(0.0, 0.0, 1.0), Vec3::Y, 1.5, 8.0, &c);
            sign(k, s, "freight", v(3.52, deck + 4.4, gz + 6.5), v(0.0, 0.0, -1.0), Vec3::Y, 1.5, 8.0, &c);
            let tz = -hl * (0.25 + 0.5 * hash(s.seed, 2));
            bx(k, v(0.0, deck + 0.6, tz), v(5.0, 0.7, 5.0), &steel(DARK));
            bx(k, v(1.9, deck - 1.0, tz + 3.6), v(1.9, 2.2, 2.2), &paint(WHITE));
            bx(k, v(1.9, deck - 1.2, tz + 2.48), v(1.7, 1.4, 0.04), &paint(DARK));
            let hook = deck * (0.35 + 0.35 * hash(s.seed, 3));
            for (x, z) in [(-1.0, -1.6), (1.0, -1.6), (1.0, 1.6), (-1.0, 1.6)] {
                bar(k, v(x, hook + 0.5, tz + z), v(x, deck + 0.4, tz + z), 0.05, &steel(DARK));
            }
            bx(k, v(0.0, hook + 0.3, tz), v(12.0, 0.4, 2.2), &paint(YELLOW));
            if s.seed % 2 == 0 {
                let from = k.m.vertices.len();
                container(k, Vec3::ZERO, 12.19, 2.59, BOXES[(s.seed % 9) as usize], true);
                shift(k, from, Mat3::from_rotation_y(PI * 0.5), v(0.0, hook - 2.5, tz));
            }
            for z in [-hl, hl] {
                bx(k, v(0.0, deck + 3.2, z), v(0.3, 0.4, 0.3), &Mat::new(M_GLOW, [1.0, 0.1, 0.05]).layer(64 + 63));
            }
            for z in [-hl * 0.8, -hl * 0.4, 0.0] {
                bx(k, v(2.0, deck + 0.85, z), v(0.6, 0.12, 0.6), &Mat::new(M_GLOW, [1.0, 0.93, 0.8]).layer(64 + 63));
            }
        }
        "rtg" | "gantry" => {
            // a gantry over a stack or a yard, on tyres or rails
            let c = paint(s.col(0, YELLOW));
            for x in [-1.0f32, 1.0] {
                for z in [-1.0f32, 1.0] {
                    bx(k, v(x * (hw - 0.6), h * 0.5 + 0.7, z * (hl - 1.6)), v(0.9, h - 1.4, 0.9), &c);
                    for q in [-0.9, 0.9] {
                        wheel(k, v(x * (hw - 0.6), 0.75, z * (hl - 1.6) + q), 0.75, 0.55);
                    }
                }
                bx(k, v(x * (hw - 0.6), 1.7, 0.0), v(0.8, 0.8, l - 1.0), &c);
                bx(k, v(x * (hw - 0.6), h, 0.0), v(0.9, 1.0, l - 2.0), &c);
            }
            for z in [-1.0f32, 1.0] {
                bx(k, v(0.0, h + 0.6, z * (hl - 1.8)), v(w, 1.5, 0.9), &c);
            }
            let tx = (hash(s.seed, 1) - 0.5) * w * 0.6;
            bx(k, v(tx, h + 1.7, 0.0), v(4.0, 1.2, l - 2.0), &steel([0.4, 0.42, 0.45]));
            bx(k, v(tx + 2.8, h - 1.2, -hl + 2.6), v(1.7, 2.1, 1.7), &paint(WHITE));
            let y = h * (0.45 + 0.35 * hash(s.seed, 2));
            for (x, z) in [(-0.9, -2.0), (0.9, -2.0), (0.9, 2.0), (-0.9, 2.0)] {
                bar(k, v(tx + x, y, z), v(tx + x, h + 1.4, z), 0.05, &steel(DARK));
            }
            bx(k, v(tx, y, 0.0), v(2.3, 0.35, l.min(12.0)), &paint(RED));
            sign(k, s, "freight", v(0.0, h + 0.25, -hl + 1.33), Vec3::X, Vec3::Y, 0.8, w * 0.5, &paint(DARK));
        }
        "portal_crane" => {
            // a level-luffing jib crane on a portal: the picture of every harbour from 1890 to 1970
            let c = paint(s.col(0, [0.34, 0.4, 0.38]));
            let p = w * 0.4;
            let top = h * 0.32;
            for (x, z) in [(-p, -p), (p, -p), (p, p), (-p, p)] {
                bar(k, v(x, 0.5, z), v(x * 0.55, top, z * 0.55), 0.55, &c);
                bx(k, v(x, 0.4, z), v(1.9, 0.6, 0.6), &c);
            }
            for x in [-p, p] {
                bar(k, v(x * 0.86, top * 0.3, -p * 0.86), v(x * 0.86, top * 0.3, p * 0.86), 0.35, &c);
            }
            for z in [-p, p] {
                bar(k, v(-p * 0.72, top * 0.62, z * 0.72), v(p * 0.72, top * 0.62, z * 0.72), 0.35, &c);
            }
            tube(k, v(0.0, top, 0.0), v(0.0, top + 0.6, 0.0), p * 0.75, p * 0.75, 20, &steel(DARK));
            // the slewing part, turned some way round
            let from = k.m.vertices.len();
            let hb = top + 0.6;
            bx(k, v(0.0, hb + 1.8, 1.6), v(3.4, 3.4, 5.8), &c);
            bx(k, v(0.0, hb + 3.6, 1.6), v(3.8, 0.2, 6.2), &paint([0.25, 0.27, 0.28]));
            bx(k, v(0.0, hb + 2.1, -1.33), v(2.6, 1.5, 0.05), &paint(DARK));
            let tip = v(0.0, h, -hl);
            truss(k, v(0.0, hb + 1.6, -1.4), tip, 1.1, 0.13, &c);
            truss(k, v(0.0, hb + 3.4, 1.0), v(0.0, hb + 9.0, 1.8), 1.4, 0.16, &c);
            for x in [-0.5, 0.5] {
                bar(k, v(x, hb + 9.0, 1.8), tip, 0.09, &steel(DARK));
                bar(k, v(x, hb + 9.0, 1.8), v(x, hb + 3.6, 4.4), 0.12, &c);
            }
            bx(k, v(0.0, hb + 2.2, 5.0), v(3.0, 2.0, 1.2), &conc);
            let hook = h * (0.12 + 0.3 * hash(s.seed, 4));
            bar(k, tip, v(tip.x, hook, tip.z), 0.06, &steel(DARK));
            bx(k, v(tip.x, hook, tip.z), v(0.5, 0.8, 0.3), &paint(YELLOW));
            sign(k, s, "freight", v(-1.72, hb + 1.4, 1.6), Vec3::Z, Vec3::Y, 0.8, 5.0, &paint(WHITE));
            sign(k, s, "freight", v(1.72, hb + 1.4, 1.6), -Vec3::Z, Vec3::Y, 0.8, 5.0, &paint(WHITE));
            shift(k, from, Mat3::from_rotation_y((hash(s.seed, 5) - 0.5) * 1.6), Vec3::ZERO);
        }
        "treadwheel_crane" => {
            // a post crane worked by people walking in two wheels
            let r = h * 0.23;
            bx(k, v(0.0, h * 0.24, hl * 0.3), v(w * 0.6, h * 0.42, l * 0.42), &Mat::new(M_TIMBER, [0.42, 0.32, 0.22]));
            for x in [-1.0f32, 1.0] {
                tube(k, v(x * w * 0.33, r + 0.3, hl * 0.3), v(x * w * 0.48, r + 0.3, hl * 0.3), r, r, 20, &wood);
                bar(k, v(x * w * 0.3, 0.0, -hl * 0.2), v(x * w * 0.12, h * 0.75, 0.0), 0.28, &wood);
                bar(k, v(x * w * 0.3, 0.0, hl * 0.7), v(x * w * 0.12, h * 0.75, 0.0), 0.28, &wood);
            }
            bar(k, Vec3::ZERO, v(0.0, h * 0.8, 0.0), 0.45, &wood);
            bar(k, v(0.0, h * 0.62, hl * 0.5), v(0.0, h, -hl), 0.36, &wood);
            bar(k, v(0.0, h * 0.35, 0.0), v(0.0, h * 0.85, -hl * 0.5), 0.26, &wood);
            bar(k, v(0.0, h, -hl), v(0.0, 1.6, -hl), 0.05, &Mat::new(M_WOOD, [0.6, 0.5, 0.35]));
            bx(k, v(0.0, 1.2, -hl), v(0.9, 0.8, 0.9), &Mat::new(M_TIMBER, [0.52, 0.4, 0.27]));
        }
        "ship_loader" => {
            // a travelling boom with a belt that pours bulk goods into a hold (or grabs them out)
            let c = paint(s.col(0, [0.75, 0.45, 0.1]));
            let deck = h * 0.55;
            for x in [-1.0f32, 1.0] {
                for z in [-1.0f32, 1.0] {
                    bar(k, v(x * hw * 0.8, 0.6, z * l * 0.12), v(x * hw * 0.55, deck, z * l * 0.08), 0.8, &c);
                    bx(k, v(x * hw * 0.8, 0.45, z * l * 0.12), v(3.0, 0.7, 0.8), &c);
                }
            }
            bx(k, v(0.0, deck, 0.0), v(w * 0.7, 1.2, l * 0.24), &c);
            truss(k, v(0.0, deck + 2.0, l * 0.2), v(0.0, deck + 4.0, -hl), 2.4, 0.25, &c);
            truss(k, v(0.0, deck + 1.0, 0.0), v(0.0, h, 0.0), 2.0, 0.25, &c);
            for z in [-hl * 0.9, l * 0.2] {
                bar(k, v(0.0, h, 0.0), v(0.0, deck + 4.0, z), 0.16, &steel(DARK));
            }
            tube(k, v(0.0, deck + 3.0, -hl + 1.0), v(0.0, deck * 0.35, -hl + 1.0), 0.9, 0.7, 14, &grey);
            bx(k, v(2.6, deck + 2.4, -2.0), v(2.2, 2.2, 2.6), &paint(WHITE));
            bx(k, v(0.0, deck + 2.2, l * 0.2), v(4.0, 3.0, 4.0), &steel(GREY).layer(1));
        }
        "conveyor" => {
            // a covered belt on trestles, climbing from z+ (low) to z- (high)
            let c = steel(s.col(0, [0.6, 0.62, 0.6])).layer(1);
            let (a, b) = (v(0.0, 2.2, hl), v(0.0, h - 1.3, -hl));
            k.beam(a, b, Vec3::X, 2.4, w, &c);
            let n = (l / 14.0).ceil() as i32;
            for i in 0..=n {
                let p = a.lerp(b, i as f32 / n as f32);
                for x in [-1.0f32, 1.0] {
                    bar(k, v(x * w * 0.7, 0.0, p.z), v(x * w * 0.35, p.y - 1.1, p.z), 0.25, &grey);
                }
                bar(k, v(-w * 0.55, p.y * 0.45, p.z), v(w * 0.55, p.y * 0.45, p.z), 0.14, &grey);
            }
        }
        // ---------------------------------------------------------- waterfront
        "quay" => {
            // a wall along x: its face towards -z (the water), its top at the ground, `h` down to the bed
            let stone = !s.has("steel");
            let m = if stone { Mat::new(M_STONE, [0.56, 0.53, 0.47]) } else { Mat::new(M_CONCRETE, [0.56, 0.55, 0.52]) };
            let t = if stone { 2.2 } else { 1.4 };
            k.rect_n(v(-hw, -h, -t), Vec3::X, Vec3::Y, 0.0, w, 0.0, h - 0.3, glam::Vec2::ZERO, &m, [0.7, 1.0], -Vec3::Z);
            // weed and wet stone at the waterline
            k.rect_n(v(-hw, -h, -t - 0.02), Vec3::X, Vec3::Y, 0.0, w, 0.0, h - s.size[2].max(0.5) + 0.35, glam::Vec2::ZERO, &Mat { col: Mat::new(m.id, [0.17, 0.19, 0.14]).col, ..m }, [0.7, 1.0], -Vec3::Z);
            bx(k, v(0.0, -0.12, -t * 0.5), v(w, 0.36, t + 0.3), &if stone { Mat::new(M_STONE, [0.63, 0.6, 0.54]).layer(2) } else { Mat::new(M_CURB, [0.6, 0.59, 0.56]) });
            for x in [-1.0f32, 1.0] {
                bx(k, v(x * (hw - 0.05), -h * 0.5, -t * 0.5), v(0.1, h - 0.4, t), &m);
            }
            let n = (w / 12.0).round().max(1.0) as i32;
            for i in 0..n {
                let x = -hw + (i as f32 + 0.5) * w / n as f32;
                if s.has("steam") {
                    tube(k, v(x, 0.05, -t * 0.45), v(x, 0.5, -t * 0.45), 0.22, 0.17, 10, &steel([0.12, 0.12, 0.12]));
                    tube(k, v(x, 0.5, -t * 0.45), v(x, 0.62, -t * 0.45), 0.32, 0.3, 10, &steel([0.12, 0.12, 0.12]));
                } else {
                    bar(k, v(x, -0.5, -t * 0.45), v(x, 0.9, -t * 0.45), 0.3, &wood);
                }
                let fx = x + w / n as f32 * 0.4;
                if s.has("motor_road") {
                    tube(k, v(fx, -2.4, -t - 0.45), v(fx, -0.5, -t - 0.45), 0.42, 0.42, 14, &paint(TYRE));
                } else if s.has("stone_quay") {
                    bx(k, v(fx, -2.0, -t - 0.18), v(0.35, 3.6, 0.35), &wood);
                }
            }
            // iron ladder
            for y in 0..((h * 0.8 / 0.35) as i32) {
                bx(k, v(-hw + 3.0, -0.4 - y as f32 * 0.35, -t - 0.12), v(0.45, 0.04, 0.04), &paint(YELLOW));
            }
        }
        "breakwater" => {
            // a rubble mole along x with a walkway; `h` from the bed to the top
            let m = Mat::new(M_RUBBLE, [0.48, 0.46, 0.43]);
            let ring = |x: f32| -> Vec<Vec3> { [(-hl, -h), (-l * 0.16, 0.0), (l * 0.16, 0.0), (hl, -h)].iter().map(|(z, y)| v(x, *y, *z)).collect() };
            let n = (w / 10.0).ceil().max(1.0) as i32;
            let rows: Vec<Vec<Vec3>> = (0..=n).map(|i| ring(-hw + w * i as f32 / n as f32)).collect();
            for r in rows.windows(2) {
                for j in 0..3 {
                    let p = [r[0][j], r[1][j], r[1][j + 1], r[0][j + 1]];
                    let mut nn = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or(Vec3::Y);
                    if nn.y < 0.0 { nn = -nn; }
                    let d = p[0].distance(p[3]);
                    k.quad_uv(p, [[p[0].x, 0.0], [p[1].x, 0.0], [p[1].x, d], [p[0].x, d]], nn, &if j == 1 { conc } else { m }, [1.0; 4]);
                }
            }
            // big armour blocks thrown on the slopes
            for i in 0..(w * 0.9) as u64 {
                let (a, b, c) = (hash(s.seed, i * 3), hash(s.seed, i * 3 + 1), hash(s.seed, i * 3 + 2));
                let side = if i % 2 == 0 { -1.0 } else { 1.0 };
                let t = b * 0.5;
                let q = 0.7 + c;
                let z = side * (l * 0.16 + (hl - l * 0.16) * t);
                let r = Mat3::from_rotation_y(a * 6.0) * Mat3::from_rotation_x(c * 3.0);
                k.obox(v(-hw + a * w, -h * t + 0.1, z), [r.x_axis, r.y_axis, r.z_axis], v(q, q * 0.7, q * 0.8), &Mat::new(M_CONCRETE, [0.42 + 0.1 * c, 0.41 + 0.1 * c, 0.39 + 0.1 * c]));
            }
        }
        "buoy" => {
            let c = s.col(0, RED);
            tube(k, v(0.0, -0.8, 0.0), v(0.0, 0.7, 0.0), 1.1, 1.1, 18, &paint(c));
            truss(k, v(0.0, 0.7, 0.0), v(0.0, h - 0.4, 0.0), 0.7, 0.08, &paint(c));
            tube(k, v(0.0, h - 0.4, 0.0), v(0.0, h, 0.0), 0.16, 0.16, 10, &Mat::new(M_GLOW, if c[1] > c[0] { [0.1, 1.0, 0.3] } else { [1.0, 0.1, 0.05] }).layer(64 + 63));
        }
        "bollard" => tube(k, Vec3::ZERO, v(0.0, h, 0.0), hw, hw * 0.8, 10, &steel([0.12, 0.12, 0.12])),
        "nets" => {
            for i in 0..3 {
                bar(k, v(-hw + i as f32 * hw, 0.0, 0.0), v(-hw + i as f32 * hw, h, 0.0), 0.12, &wood);
            }
            bar(k, v(-hw, h, 0.0), v(hw, h, 0.0), 0.1, &wood);
            for i in 0..14 {
                let y = h * (0.12 + 0.86 * i as f32 / 13.0);
                bar(k, v(-hw, y, 0.02), v(hw, y - 0.05, 0.02), 0.012, &Mat::new(M_WOOD, [0.5, 0.45, 0.35]));
            }
            for i in 0..(w / 0.18) as i32 {
                let x = -hw + i as f32 * 0.18;
                bar(k, v(x, h, 0.02), v(x, h * 0.12, 0.05), 0.012, &Mat::new(M_WOOD, [0.5, 0.45, 0.35]));
            }
        }
        // ---------------------------------------------------------- works
        "tank" => {
            let r = hw;
            let c = steel(s.col(0, [0.86, 0.87, 0.86]));
            tube(k, Vec3::ZERO, v(0.0, h * 0.94, 0.0), r, r, 40, &c);
            k.cone(Vec3::ZERO, r * 1.005, h * 0.94, h, 40, &c, 0.0);
            for i in 1..5 {
                tube(k, v(0.0, h * 0.19 * i as f32, 0.0), v(0.0, h * 0.19 * i as f32 + 0.06, 0.0), r + 0.03, r + 0.03, 40, &c);
            }
            tube(k, v(0.0, 0.0, 0.0), v(0.0, 0.25, 0.0), r + 0.5, r + 0.5, 40, &conc);
            // the stair winds round the shell
            let n = (h * 0.94 / 0.24) as i32;
            let rl = paint(YELLOW);
            let mut last = None;
            for i in 0..n {
                let a = i as f32 * 0.32 / r;
                let d = v(a.cos(), 0.0, -a.sin());
                let y = (i as f32 + 0.5) * 0.24;
                k.obox(d * (r + 0.4) + Vec3::Y * y, [d, Vec3::Y, d.cross(Vec3::Y)], v(0.4, 0.02, 0.15), &grey);
                if i % 6 == 0 {
                    let p = d * (r + 0.78) + Vec3::Y * (y + 1.0);
                    bar(k, p - Vec3::Y, p, 0.04, &rl);
                    if let Some(q) = last { bar(k, q, p, 0.04, &rl); }
                    last = Some(p);
                }
            }
            sign(k, s, "freight", v(0.0, h * 0.5, -r * 1.05), -Vec3::X, Vec3::Y, h * 0.16, r * 0.62, &paint(s.col(1, [0.1, 0.2, 0.4])));
        }
        "sphere_tank" => {
            let r = hw;
            let y = h - r;
            let ring = |i: i32| (0..24).map(|j| { let (a, b) = (j as f32 / 24.0 * TAU, i as f32 / 12.0 * PI); v(a.cos() * b.sin() * r, y - b.cos() * r, a.sin() * b.sin() * r) }).collect::<Vec<_>>();
            loft(k, &(1..12).map(ring).collect::<Vec<_>>(), |_, _| paint(WHITE), true);
            for i in 0..8 {
                let a = i as f32 / 8.0 * TAU;
                tube(k, v(a.cos() * r * 0.98, 0.0, a.sin() * r * 0.98), v(a.cos() * r * 0.98, y, a.sin() * r * 0.98), 0.3, 0.3, 8, &grey);
            }
        }
        "silo" => {
            let n = (w / 7.5).round().max(1.0) as i32;
            let m = (l / 7.5).round().max(1.0) as i32;
            let r = (w / n as f32) * 0.5;
            let c = if s.has("container") { steel([0.78, 0.8, 0.81]).layer(1) } else { Mat::new(M_CONCRETE, [0.72, 0.7, 0.65]) };
            for i in 0..n {
                for j in 0..m {
                    let o = v(-hw + r + i as f32 * r * 2.0, 0.0, -hl + r + j as f32 * r * 2.0);
                    tube(k, o, o + Vec3::Y * h * 0.84, r, r, 24, &c);
                    k.cone(o, r, h * 0.84, h * 0.9, 24, &c, 0.0);
                }
            }
            bx(k, v(0.0, h * 0.92, 0.0), v(2.6, h * 0.09, l), &steel(GREY).layer(1));
            bx(k, v(0.0, h * 0.5, hl + 1.6), v(3.0, h, 3.2), &steel(GREY).layer(1));
            sign(k, s, "freight", v(-hw + r, h * 0.66, -hl - 0.1), -Vec3::X, Vec3::Y, h * 0.07, r * 1.1, &paint(s.col(0, DARK)));
        }
        "chimney" => {
            let brick = !s.has("container");
            let m = if brick { Mat::new(M_BRICK, [0.5, 0.28, 0.2]) } else { conc };
            tube(k, Vec3::ZERO, v(0.0, h * 0.06, 0.0), hw * 1.2, hw * 1.2, if brick { 8 } else { 24 }, &m);
            tube(k, v(0.0, h * 0.06, 0.0), v(0.0, h, 0.0), hw, hw * 0.6, 24, &m);
            tube(k, v(0.0, h * 0.97, 0.0), v(0.0, h * 0.985, 0.0), hw * 0.68, hw * 0.68, 24, &m);
            if !brick {
                for (a, b) in [(0.8, 0.84), (0.88, 0.92)] {
                    tube(k, v(0.0, h * a, 0.0), v(0.0, h * b, 0.0), hw * (1.0 - 0.4 * a) + 0.05, hw * (1.0 - 0.4 * b) + 0.05, 24, &paint(RED));
                }
                for i in 0..4 {
                    let a = i as f32 * PI * 0.5;
                    bx(k, v(a.cos() * hw * 0.64, h - 0.6, a.sin() * hw * 0.64), Vec3::splat(0.4), &Mat::new(M_GLOW, [1.0, 0.08, 0.04]).layer(64 + 63));
                }
            }
        }
        "cooling_tower" => {
            let ring = |t: f32| { let r = hw * (0.6 + 0.4 * ((t - 0.75) / 0.75).powi(2)); (0..40).map(|i| { let a = i as f32 / 40.0 * TAU; v(a.cos() * r, h * (0.06 + 0.94 * t), a.sin() * r) }).collect::<Vec<_>>() };
            loft(k, &(0..=12).map(|i| ring(i as f32 / 12.0)).collect::<Vec<_>>(), |_, _| Mat::new(M_CONCRETE, [0.66, 0.65, 0.62]), false);
            for i in 0..20 {
                let (a, b) = (i as f32 / 20.0 * TAU, (i as f32 + 0.5) / 20.0 * TAU);
                let r = hw;
                bar(k, v(a.cos() * r * 1.02, 0.0, a.sin() * r * 1.02), v(b.cos() * r, h * 0.07, b.sin() * r), 0.5, &conc);
            }
        }
        "column" => {
            // a distillation column with platforms and pipes
            let c = steel([0.72, 0.74, 0.76]);
            tube(k, v(0.0, 0.0, 0.0), v(0.0, 2.5, 0.0), hw * 1.15, hw, 18, &conc);
            tube(k, v(0.0, 2.5, 0.0), v(0.0, h * 0.6, 0.0), hw, hw, 20, &c);
            tube(k, v(0.0, h * 0.6, 0.0), v(0.0, h * 0.63, 0.0), hw, hw * 0.72, 20, &c);
            tube(k, v(0.0, h * 0.63, 0.0), v(0.0, h * 0.97, 0.0), hw * 0.72, hw * 0.72, 20, &c);
            tube(k, v(0.0, h * 0.97, 0.0), v(0.0, h, 0.0), hw * 0.72, hw * 0.25, 20, &c);
            for i in 1..6 {
                let y = h * 0.16 * i as f32;
                let r = if y > h * 0.62 { hw * 0.72 } else { hw };
                tube(k, v(0.0, y, 0.0), v(0.0, y + 0.1, 0.0), r + 1.0, r + 1.0, 16, &grey);
                rail(k, &(0..=8).map(|j| { let a = j as f32 / 8.0 * TAU; v(a.cos() * (r + 0.95), y + 0.1, a.sin() * (r + 0.95)) }).collect::<Vec<_>>(), &paint(YELLOW));
                bx(k, v(r + 0.9, y + 2.2, 0.0), v(0.3, 0.15, 0.3), &Mat::new(M_GLOW, [1.0, 0.9, 0.7]).layer(64 + 63));
            }
            tube(k, v(hw + 0.4, 0.8, 0.3), v(hw + 0.4, h * 0.95, 0.3), 0.22, 0.22, 8, &grey);
        }
        "flare" => {
            truss(k, Vec3::ZERO, v(0.0, h * 0.9, 0.0), hw, 0.16, &paint(RED));
            tube(k, Vec3::ZERO, v(0.0, h, 0.0), 0.4, 0.4, 10, &grey);
            k.cone(Vec3::ZERO, 1.1, h, h + 5.5, 10, &Mat::new(M_GLOW, [1.0, 0.45, 0.08]).layer(63), 0.0);
        }
        "pipe_rack" => {
            let n = (l / 8.0).ceil() as i32;
            for i in 0..=n {
                let z = -hl + l * i as f32 / n as f32;
                for x in [-hw, hw] {
                    bar(k, v(x, 0.0, z), v(x, h, z), 0.3, &grey);
                }
                for y in [h * 0.62, h] {
                    bar(k, v(-hw, y, z), v(hw, y, z), 0.26, &grey);
                }
            }
            for y in [h * 0.62, h] {
                for i in 0..6 {
                    let r = 0.1 + 0.16 * hash(s.seed, i as u64 + (y * 10.0) as u64);
                    let x = -hw + 0.4 + i as f32 * (w - 0.8) / 5.0;
                    let c = [[0.75, 0.76, 0.78], [0.85, 0.85, 0.84], [0.55, 0.2, 0.12], [0.2, 0.42, 0.28]][(hash(s.seed, 90 + i as u64) * 3.99) as usize];
                    tube(k, v(x, y + 0.13 + r, -hl - 1.0), v(x, y + 0.13 + r, hl + 1.0), r, r, 10, &steel(c));
                }
            }
        }
        "transformer" => {
            bx(k, v(0.0, 0.15, 0.0), v(w, 0.3, l), &conc);
            bx(k, v(0.0, h * 0.35, 0.0), v(w * 0.5, h * 0.55, l * 0.6), &paint([0.5, 0.54, 0.52]));
            for x in [-1.0f32, 1.0] {
                for i in 0..8 {
                    bx(k, v(x * w * 0.33, h * 0.34, -l * 0.26 + i as f32 * l * 0.075), v(w * 0.14, h * 0.45, 0.06), &paint([0.5, 0.54, 0.52]));
                }
            }
            for i in -1..=1 {
                tube(k, v(0.0, h * 0.62, i as f32 * l * 0.2), v(0.0, h, i as f32 * l * 0.2), 0.16, 0.09, 8, &paint([0.4, 0.2, 0.12]));
            }
        }
        "wagon" => {
            // a goods wagon: what it carries follows its seed
            let y = 1.1;
            bx(k, v(0.0, y, 0.0), v(w * 0.85, 0.28, l - 0.6), &paint(DARK));
            for z in [-hl + 1.6, -hl + 3.4, hl - 3.4, hl - 1.6] {
                for x in [-0.75, 0.75] {
                    tube(k, v(x - 0.07, 0.46, z), v(x + 0.07, 0.46, z), 0.46, 0.46, 14, &steel(DARK));
                }
            }
            for z in [-hl, hl] {
                bar(k, v(-0.8, y, z * 0.97), v(0.8, y, z * 0.97), 0.16, &paint(DARK));
            }
            let c = s.col(0, [0.42, 0.18, 0.12]);
            match s.seed % 4 {
                0 if s.has("container") => container(k, v(0.0, y + 0.15, 0.0), 12.19f32.min(l - 1.0), 2.59, BOXES[(s.seed / 4 % 9) as usize], true),
                1 if s.has("oil") => {
                    tube(k, v(0.0, y + 1.45, -hl + 0.6), v(0.0, y + 1.45, hl - 0.6), 1.25, 1.25, 20, &steel([0.2, 0.2, 0.22]));
                    tube(k, v(0.0, y + 2.6, 0.0), v(0.0, y + 3.0, 0.0), 0.4, 0.4, 10, &steel([0.2, 0.2, 0.22]));
                }
                2 => {
                    for x in [-1.0f32, 1.0] {
                        bx(k, v(x * w * 0.46, y + 0.95, 0.0), v(0.1, 1.7, l - 0.8), &steel(c).layer(1));
                        bx(k, v(0.0, y + 0.95, x * (hl - 0.4)), v(w * 0.92, 1.7, 0.1), &steel(c));
                    }
                    bx(k, v(0.0, y + 1.3, 0.0), v(w * 0.88, 0.7, l - 1.0), &Mat::new(M_RUBBLE, [0.08, 0.08, 0.085]));
                }
                _ => {
                    bx(k, v(0.0, y + 1.45, 0.0), v(w * 0.95, 2.6, l - 0.7), &if s.has("motorway") { steel(c).layer(1) } else { Mat::new(M_TIMBER, c) });
                    k.beam(v(0.0, y + 2.85, -hl + 0.3), v(0.0, y + 2.85, hl - 0.3), Vec3::Y, w * 0.98, 0.22, &steel([0.3, 0.3, 0.32]));
                    for x in [-1.0f32, 1.0] {
                        bx(k, v(x * w * 0.48, y + 1.35, 0.0), v(0.05, 2.2, 1.9), &paint(c.map(|c| c * 0.75)));
                    }
                }
            }
        }
        "engine" => {
            let c = s.col(0, [0.15, 0.3, 0.2]);
            for i in 0..5 {
                for x in [-0.75, 0.75] {
                    let z = -hl + l * (0.16 + 0.17 * i as f32);
                    tube(k, v(x - 0.08, 0.62, z), v(x + 0.08, 0.62, z), 0.62, 0.62, 16, &steel(if s.has("motorway") { DARK } else { [0.5, 0.1, 0.08] }));
                }
            }
            bx(k, v(0.0, 1.15, 0.0), v(w * 0.86, 0.3, l * 0.98), &paint(DARK));
            if s.has("motorway") {
                bx(k, v(0.0, h * 0.55, 0.3), v(w * 0.62, h * 0.55, l * 0.86), &paint(c));
                bx(k, v(0.0, h * 0.62, l * 0.1), v(w * 0.95, h * 0.72, l * 0.17), &paint(c));
                bx(k, v(0.0, h * 0.8, l * 0.1), v(w * 0.97, h * 0.2, l * 0.13), &paint(DARK));
                bx(k, v(0.0, h * 0.42, -hl * 0.86), v(w * 0.63, 0.35, 0.1), &paint(YELLOW));
            } else {
                tube(k, v(0.0, 2.2, -hl + 0.5), v(0.0, 2.2, l * 0.18), 0.82, 0.82, 20, &steel(c));
                tube(k, v(0.0, 2.9, -hl + 1.2), v(0.0, h, -hl + 1.2), 0.24, 0.32, 12, &steel(DARK));
                tube(k, v(0.0, 2.9, -hl * 0.1), v(0.0, 3.4, -hl * 0.1), 0.34, 0.26, 12, &steel([0.6, 0.45, 0.15]));
                bx(k, v(0.0, 2.45, l * 0.33), v(w * 0.92, 2.4, l * 0.28), &paint(c));
                bx(k, v(0.0, 3.75, l * 0.33), v(w, 0.14, l * 0.32), &paint(DARK));
            }
        }
        "track" => {
            // straight rails along z on sleepers and ballast
            k.rect_n(v(-hw, 0.1, -hl), Vec3::X, Vec3::Z, 0.0, w, 0.0, l, glam::Vec2::ZERO, &Mat::new(super::kit::M_DIRT, [0.42, 0.4, 0.38]), [1.0, 1.0], Vec3::Y);
            for i in 0..(l / 0.65) as i32 {
                bx(k, v(0.0, 0.13, -hl + 0.3 + i as f32 * 0.65), v(2.5, 0.12, 0.24), &if s.has("container") { conc } else { wood });
            }
            for x in [-0.75, 0.75] {
                bx(k, v(x, 0.26, 0.0), v(0.07, 0.16, l), &steel([0.42, 0.38, 0.35]));
            }
        }
        "crane_rail" => {
            for z in [-hl, hl] {
                bx(k, v(0.0, 0.02, z), v(w, 0.06, 0.12), &steel([0.4, 0.38, 0.36]));
            }
        }
        "smithy_hearth" | "kiln" => {
            let m = Mat::new(M_BRICK, [0.56, 0.33, 0.23]);
            tube(k, Vec3::ZERO, v(0.0, h * 0.45, 0.0), hw, hw * 0.92, 20, &m);
            tube(k, v(0.0, h * 0.45, 0.0), v(0.0, h, 0.0), hw * 0.92, hw * 0.3, 20, &m);
            bx(k, v(0.0, 0.9, -hw * 0.97), v(1.2, 1.8, 0.3), &paint(DARK));
            bx(k, v(0.0, 0.5, -hw * 0.97 - 0.02), v(0.8, 0.5, 0.3), &Mat::new(M_GLOW, [1.0, 0.35, 0.05]).layer(40));
        }
        "ship_frame" => {
            // a hull on the slip: keel, ribs and part of the planking, held by shores; the bow along -z
            let steelhull = s.has("steamship");
            let m = if steelhull { steel([0.42, 0.2, 0.14]) } else { wood };
            bar(k, v(0.0, 1.0, -hl), v(0.0, 1.0, hl), 0.7, &m);
            let n = (l / 2.2) as i32;
            for i in 0..=n {
                let t = i as f32 / n as f32 * 2.0 - 1.0;
                let half = hw * (1.0 - t.abs().powf(3.0)).max(0.04);
                let z = t * hl * 0.96;
                let mut p = v(0.0, 1.2, z);
                for j in 1..=6 {
                    let a = j as f32 / 6.0 * PI * 0.5;
                    let q = v(a.sin().powf(0.7) * half, 1.2 + (h - 1.2) * (1.0 - a.cos()).powf(0.8), z);
                    for x in [-1.0f32, 1.0] {
                        let f = v(x, 1.0, 1.0);
                        k.beam(p * f, q * f, Vec3::Z, 0.4, 0.3, &m);
                    }
                    p = q;
                }
                if i % 3 == 0 {
                    for x in [-1.0f32, 1.0] {
                        bar(k, v(x * (half + h * 0.35 + 1.0), 0.0, z), v(x * half, h * 0.62, z), 0.3, &wood);
                    }
                }
                if i % 2 == 0 && i < n * 2 / 3 {
                    bar(k, v(-half, h - 0.6, z), v(half, h - 0.6, z), 0.3, &m);
                }
            }
        }
        "gatehouse_barrier" => {
            for x in [-1.0f32, 1.0] {
                bx(k, v(x * hw * 0.98, 0.6, 0.0), v(0.35, 1.2, 0.35), &paint(YELLOW));
                for i in 0..6 {
                    let (a, b) = (i as f32 / 6.0, (i + 1) as f32 / 6.0);
                    bx(k, v(x * hw * (0.98 - 0.45 * (a + b)), 1.1, -0.05), v(hw * 0.15, 0.1, 0.06), &paint(if i % 2 == 0 { RED } else { WHITE }));
                }
            }
            bx(k, v(0.0, 1.45, 0.4), v(1.9, 2.6, 3.0), &paint(WHITE));
            bx(k, v(0.0, 1.9, 0.4), v(1.94, 0.9, 2.7), &paint(DARK));
            bx(k, v(0.0, 2.85, 0.4), v(2.4, 0.16, 3.6), &paint(DARK));
        }
        "sign_board" => {
            // the firm's name by the gate
            let c = s.col(0, [0.1, 0.22, 0.42]);
            for x in [-0.42, 0.42] {
                bar(k, v(x * w, 0.0, 0.0), v(x * w, h, 0.0), 0.16, &if s.has("steel") { grey } else { wood });
            }
            bx(k, v(0.0, h * 0.68, 0.0), v(w, h * 0.62, 0.14), &if s.has("steel") { paint(c) } else { Mat::new(M_TIMBER, c) });
            for z in [-1.0f32, 1.0] {
                sign(k, s, "freight", v(0.0, h * 0.6, z * 0.085), v(z, 0.0, 0.0), Vec3::Y, h * 0.26, w * 0.86, &paint(s.col(1, WHITE)));
            }
        }
        "shed_roof" => {
            // an open transit shed: posts and a roof
            for x in [-1.0f32, 1.0] {
                for i in 0..=((l / 6.0) as i32) {
                    let z = -hl + 0.3 + i as f32 * (l - 0.6) / (l / 6.0).floor();
                    bar(k, v(x * (hw - 0.3), 0.0, z), v(x * (hw - 0.3), h * 0.72, z), 0.28, &wood);
                }
                k.beam(v(x * hw * 0.5, h * 0.86, -hl - 0.3), v(x * hw * 0.5, h * 0.86, hl + 0.3), v(x * h * 0.28, hw, 0.0), (hw * hw + (h * 0.28).powi(2)).sqrt() + 0.4, 0.14, &Mat::new(M_ROOFING, [0.4, 0.33, 0.27]));
            }
            bx(k, v(0.0, h * 0.72, 0.0), v(w, 0.2, 0.2), &wood);
        }
        "door" => bx(k, v(0.0, h * 0.5, 0.0), v(w, h, 0.08), &Mat::new(M_DOOR, [0.4, 0.3, 0.2]).layer((w * 10.0) as u32)),
        _ => bx(k, v(0.0, h * 0.5, 0.0), v(w, h, l), &Mat::new(M_TIMBER, [0.5, 0.38, 0.26])),
    }
}
