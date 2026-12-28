//! The names over the doors: what each shop, inn, bank and factory of a town is called, and the sign that says so.
//!
//! A building's model says where its sign boards are (`Kb::signs`) but leaves them blank, so buildings share their
//! meshes; the board with its lettering is a small entity of its own. A shop of the Middle Ages, when few people read,
//! hangs out a picture of its trade. The names come from `names::company` and so from the lore book first.

use super::draw::{kit_spec, Painter};
use super::geom::{hash_str, Rng};
use super::kit::{self, Kb, Mat, M_GLOW, M_METAL, M_PAINT, M_PLASTER, M_TIMBER};
use super::lettering::{self, Text};
use super::names::{self, Name, Place};
use super::settlement::{SettlementPlan, Site};
use crate::treegen::Mesh;
use glam::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Where a building's model has room for a sign: the middle of the board's face in the building's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SignSpot {
    pub at: Vec3,
    pub n: Vec3,
    pub w: f32,
    pub h: f32,
    /// 0 = the building's own name; 1, 2... = the shops let on its ground floor, each a business of its own.
    pub unit: u8,
    /// A board that stands out from the wall over the pavement: `at` is on the wall, `w` how far it reaches.
    pub blade: bool,
    /// What the window under it shows (`Kb::show`), so that the shop deals in that.
    pub show: u8,
}

impl SignSpot {
    /// A board flat on the wall for the building's own name.
    pub fn flat(at: Vec3, n: Vec3, w: f32, h: f32) -> SignSpot {
        SignSpot { at, n, w, h, unit: 0, blade: false, show: 0 }
    }
}

/// One sign, as it is kept with its entity (`data.kit.sign`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SignSpec {
    pub text: String,
    /// A picture of the trade (`emblem`): hangs from a bracket across the street front.
    pub hang: String,
    /// Stands out from the wall, `w` wide and `h` high, with `text` on both sides.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub blade: bool,
    pub w: f32,
    pub h: f32,
    pub year: i32,
    pub region: String,
    /// What kind of lettering suits it: shop, cafe, freight, official.
    pub style: String,
    pub board: [f32; 3],
    pub ink: [f32; 3],
    pub seed: u64,
}

/// How the names of sign meshes begin.
pub const MESH: &str = "arch:sign";
/// A sign less than this many pixels high is not drawn: nobody can read it, a city has thousands of them, and each
/// has a mesh of its own.
const LEGIBLE_PX: f32 = 2.0;

/// Whether an entity is a sign too far off to matter: `scale` = its size, `dist` metres away, `mpp` = metres per pixel
/// at one metre.
pub fn too_far(mesh: &str, scale: [f32; 3], dist: f32, mpp: f32) -> bool {
    scale[1] < dist * mpp * LEGIBLE_PX && mesh.starts_with(MESH)
}

const THICK: f32 = 0.05;
/// How far a hanging sign reaches out from its wall, and how high bracket and board are together.
const REACH: f32 = 0.95;
const DROP: f32 = 0.95;
/// Layer of M_GLOW for letters that are lit by day too, faintly (shaders/entity.wgsl, material 65).
const DAY_SIGN: u32 = 64 + 15;
/// Thickness of a projecting sign with its letters.
const BLADE: f32 = 0.2;

impl SignSpec {
    pub fn key(&self) -> String {
        format!("{MESH}{:016x}", hash_str(&serde_json::to_string(self).unwrap_or_default()))
    }
    /// The box it fills: across, up, out of the wall.
    pub fn size(&self) -> Vec3 {
        if self.blade {
            return Vec3::new(BLADE, self.h, self.w);
        }
        if self.hang.is_empty() { Vec3::new(self.w, self.h, THICK * 2.0) } else { Vec3::new(0.12, DROP, REACH) }
    }
}

fn luma(c: [f32; 3]) -> f32 {
    c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11
}

/// Board and letters in the colours sign painters of the time had.
fn colours(n: &Name, year: i32, seed: u64) -> ([f32; 3], [f32; 3]) {
    let (dark, cream, gold) = ([0.13, 0.1, 0.08], [0.93, 0.89, 0.78], [0.85, 0.68, 0.32]);
    if !n.lore {
        let mut r = Rng::new(seed ^ 0x51);
        match year {
            // painted on the plaster in red ochre or black
            ..=900 => return ([0.86, 0.8, 0.68], if r.f() < 0.7 { [0.5, 0.13, 0.08] } else { dark }),
            901..=1700 => return ([[0.3, 0.2, 0.13], [0.36, 0.13, 0.1], [0.15, 0.24, 0.19], [0.44, 0.31, 0.14]][r.int(0, 3) as usize], if r.f() < 0.5 { gold } else { cream }),
            _ => {}
        }
    }
    let board = n.rgb(0);
    let ink = [n.rgb(1), n.rgb(2), if year < 1930 { gold } else { cream }].into_iter().find(|c| (luma(*c) - luma(board)).abs() > 0.35);
    let ink = ink.unwrap_or(if luma(board) > 0.5 { dark } else { cream });
    // one modern shop in four has it the other way round: its colour on a white box with lamps in it (`light_box`)
    if year >= 1960 && !n.lore && luma(ink) > 0.8 && luma(board) < 0.42 && Rng::new(seed ^ 0x52).f() < 0.25 { (ink, board) } else { (board, ink) }
}

/// Whether the board is a box of white acrylic with lamps in it.
fn light_box(s: &SignSpec) -> bool {
    s.year >= 1960 && s.style != "official" && luma(s.board) > 0.6 && luma(s.ink) < 0.42
}

/// The sign in metres about the middle of its box; it faces +Z.
fn build(s: &SignSpec) -> Mesh {
    let mut k = Kb::default();
    if !s.hang.is_empty() {
        hanging(&mut k, s);
        return k.m;
    }
    if s.blade {
        blade(&mut k, s);
        return k.m;
    }
    let board = board_of(s);
    let h2 = s.h * 0.5;
    k.obox(Vec3::Z * -THICK * 0.5, [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(s.w * 0.5, h2, THICK * 0.5), &board);
    if s.year > 1700 {
        // a moulded or metal edge
        let edge = Mat::new(if s.year < 1950 { M_PAINT } else { M_METAL }, if s.year < 1950 { s.ink } else { [0.55, 0.56, 0.58] });
        let e = if s.year < 1950 { 0.02 } else { 0.012 };
        for y in [-1.0f32, 1.0] {
            k.obox(Vec3::new(0.0, y * (h2 - e * 1.5), 0.004), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(s.w * 0.5, e * 0.5, 0.008), &edge);
        }
    }
    // cut-out letters from about 1870, lit by themselves from the neon age on
    let raised = if s.year > 1870 { 0.035 } else { 0.0 };
    let ink = ink_of(s);
    let face = lettering::face_for(s.year, &s.region, &s.style, s.seed);
    let size = s.h * 0.56;
    lettering::write(&mut k, Vec3::new(0.0, -size * 0.36, 0.0), Vec3::X, Vec3::Y, &Text::new(&s.text, face, size).fit(s.w * 0.9).raised(raised), &ink);
    k.m
}

/// What the letters are made of: they light up by themselves from the neon age on, and with LEDs in them they stay on
/// all day.
fn ink_of(s: &SignSpec) -> Mat {
    match s.year {
        _ if s.style == "official" || luma(s.ink) <= 0.3 || light_box(s) => Mat::new(M_PAINT, s.ink).layer(if s.year >= 1950 { kit::COAT } else { 0 }),
        ..=1924 => Mat::new(M_PAINT, s.ink),
        1925..=1994 => Mat::new(M_GLOW, s.ink).layer(64 + 14),
        _ => Mat::new(M_GLOW, s.ink).layer(DAY_SIGN),
    }
}

/// What the board is made of.
fn board_of(s: &SignSpec) -> Mat {
    let old = if s.year <= 900 { M_PLASTER } else if s.year < 1700 && !s.blade { M_TIMBER } else { M_PAINT };
    if light_box(s) { Mat::new(M_GLOW, s.board).layer(64 + 5) } else { Mat::new(old, s.board).layer(if old == M_PAINT && s.year >= 1950 { kit::COAT } else { 0 }) }
}

/// A box on two brackets, the wall at -Z, the text on both sides: up the board if it is tall, across if it is not.
fn blade(k: &mut Kb, s: &SignSpec) {
    let axes = [Vec3::X, Vec3::Y, Vec3::Z];
    let steel = Mat::new(M_METAL, [0.3, 0.31, 0.33]);
    let (gap, t) = (0.12, BLADE * 0.5 - 0.03);
    let (hw, hh) = ((s.w - gap) * 0.5, s.h * 0.5);
    let c = Vec3::Z * gap * 0.5;
    for y in [-0.6f32, 0.6] {
        k.obox(Vec3::new(0.0, y * hh, -s.w * 0.5 + gap * 0.5), axes, Vec3::new(0.02, 0.02, gap * 0.5), &steel);
    }
    k.obox(c, axes, Vec3::new(t, hh, hw), &board_of(s));
    // (4 mm proud of the board all round: faces in one plane flicker)
    for y in [-1.0f32, 1.0] {
        k.obox(c + Vec3::Y * y * (hh - 0.011), axes, Vec3::new(t + 0.01, 0.015, hw), &steel);
    }
    for z in [-1.0f32, 1.0] {
        k.obox(c + Vec3::Z * z * (hw - 0.011), axes, Vec3::new(t + 0.01, hh, 0.015), &steel);
    }
    let face = lettering::face_for(s.year, &s.region, &s.style, s.seed);
    let ink = ink_of(s);
    for side in [-1.0f32, 1.0] {
        let right = Vec3::NEG_Z * side;
        let o = c + Vec3::X * side * (t + 0.003);
        if s.h > s.w * 1.5 {
            // the line runs up the board, its foot towards the reader's right
            let size = hw * 1.1;
            lettering::write(k, o + right * size * 0.36, Vec3::Y, -right, &Text::new(&s.text, face, size).fit(s.h * 0.86), &ink);
        } else {
            // the first letter large, the whole name under it
            let first: String = s.text.trim_start_matches("The ").chars().take(1).collect();
            lettering::write(k, o - Vec3::Y * hh * 0.18, right, Vec3::Y, &Text::new(&first, face, hh * 0.8).fit(hw * 1.5), &ink);
            lettering::write(k, o - Vec3::Y * hh * 0.62, right, Vec3::Y, &Text::new(&s.text, face, hh * 0.26).fit(hw * 1.7), &ink);
        }
    }
}

/// A board on an iron bracket, the wall at -Z, a picture on both sides.
fn hanging(k: &mut Kb, s: &SignSpec) {
    let iron = Mat::new(M_METAL, [0.09, 0.09, 0.1]);
    let (z0, z1, top) = (-REACH * 0.5, REACH * 0.5, DROP * 0.5 - 0.04);
    k.obox(Vec3::new(0.0, top, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(0.018, 0.018, REACH * 0.5), &iron);
    k.obox(Vec3::new(0.0, top - 0.15, z0 + 0.01), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(0.03, 0.18, 0.01), &iron);
    k.beam(Vec3::new(0.0, top - 0.3, z0), Vec3::new(0.0, top, z0 + 0.42), Vec3::X, 0.025, 0.025, &iron);
    let (hw, hh) = (0.33, 0.35);
    let c = Vec3::new(0.0, top - 0.09 - hh, z1 - hw - 0.04);
    for z in [-0.2f32, 0.2] {
        k.obox(Vec3::new(0.0, top - 0.05, c.z + z), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(0.008, 0.05, 0.008), &iron);
    }
    k.obox(c, [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(0.02, hh, hw), &Mat::new(M_PAINT, s.board));
    let rim = Mat::new(M_PAINT, s.ink);
    for (y, z, a, b) in [(1.0f32, 0.0f32, 0.018, hw), (-1.0, 0.0, 0.018, hw), (0.0, 1.0, hh, 0.018), (0.0, -1.0, hh, 0.018)] {
        k.obox(c + Vec3::new(0.0, y * (hh - 0.018), z * (hw - 0.018)), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(0.03, a, b), &rim);
    }
    for side in [-1.0f32, 1.0] {
        emblem(k, &s.hang, &Pen { o: c + Vec3::X * side * 0.021, right: Vec3::NEG_Z * side, n: Vec3::X * side, ink: s.ink, board: s.board });
    }
}

struct Pen {
    o: Vec3,
    right: Vec3,
    n: Vec3,
    ink: [f32; 3],
    board: [f32; 3],
}

impl Pen {
    /// A convex shape; units of the board's half size, `lift` = which coat of paint.
    fn poly(&self, k: &mut Kb, pts: &[[f32; 2]], lift: u32, col: [f32; 3]) {
        let m = Mat::new(M_PAINT, col);
        let v: Vec<u32> = pts
            .iter()
            .map(|p| k.m.vert_ex(self.o + self.right * p[0] * 0.27 + Vec3::Y * p[1] * 0.28 + self.n * (0.003 + 0.003 * lift as f32), self.n, m.col, 0.0, [p[0] * 0.27, p[1] * 0.28], m.id, 1.0, 0, 0))
            .collect();
        for i in 1..v.len() - 1 {
            k.m.tri(v[0], v[i], v[i + 1]);
        }
    }
    fn disc(&self, k: &mut Kb, c: [f32; 2], r: [f32; 2], lift: u32, col: [f32; 3]) {
        let pts: Vec<[f32; 2]> = (0..20).map(|i| (i as f32 / 20.0 * std::f32::consts::TAU).sin_cos()).map(|(s, q)| [c[0] + q * r[0], c[1] + s * r[1]]).collect();
        self.poly(k, &pts, lift, col);
    }
    fn bar(&self, k: &mut Kb, a: [f32; 2], b: [f32; 2], w: f32, lift: u32, col: [f32; 3]) {
        let (a, b) = (Vec2::from(a), Vec2::from(b));
        let p = (b - a).normalize_or(Vec2::X).perp() * w * 0.5;
        self.poly(k, &[(a - p).into(), (b - p).into(), (b + p).into(), (a + p).into()], lift, col);
    }
}

/// The picture a trade hung out.
fn emblem(k: &mut Kb, what: &str, p: &Pen) {
    let (ink, bg) = (p.ink, p.board);
    match what {
        "loaf" => {
            p.disc(k, [0.0, 0.0], [0.85, 0.5], 0, [0.78, 0.52, 0.24]);
            for x in [-0.4f32, 0.0, 0.4] {
                p.bar(k, [x - 0.12, -0.28], [x + 0.12, 0.3], 0.09, 1, [0.95, 0.82, 0.55]);
            }
        }
        "fish" => {
            p.disc(k, [-0.12, 0.0], [0.65, 0.32], 0, ink);
            p.poly(k, &[[0.42, 0.0], [0.88, -0.36], [0.76, 0.0], [0.88, 0.36]], 0, ink);
            p.disc(k, [-0.5, 0.07], [0.06, 0.06], 1, bg);
            p.bar(k, [-0.3, -0.2], [-0.3, 0.2], 0.05, 1, bg);
        }
        "cleaver" => {
            p.poly(k, &[[-0.75, -0.1], [0.25, -0.1], [0.25, 0.55], [-0.75, 0.55]], 0, [0.75, 0.76, 0.78]);
            p.bar(k, [0.2, 0.4], [0.85, 0.4], 0.2, 1, [0.4, 0.25, 0.14]);
            p.disc(k, [-0.58, 0.4], [0.07, 0.07], 1, bg);
            p.bar(k, [-0.7, -0.55], [0.7, -0.55], 0.12, 0, ink);
        }
        "boot" => {
            p.poly(k, &[[-0.3, -0.3], [0.2, -0.3], [0.24, 0.8], [-0.34, 0.8]], 0, ink);
            p.poly(k, &[[-0.3, -0.7], [0.65, -0.7], [0.72, -0.5], [0.5, -0.28], [0.1, -0.1], [-0.3, -0.1]], 0, ink);
            p.bar(k, [-0.3, -0.75], [0.0, -0.75], 0.14, 1, [0.35, 0.2, 0.1]);
            p.bar(k, [-0.36, 0.7], [0.26, 0.7], 0.12, 1, [0.35, 0.2, 0.1]);
        }
        "shears" => {
            for s in [-1.0f32, 1.0] {
                p.bar(k, [-0.32 * s, 0.85], [0.18 * s, -0.25], 0.15, 0, [0.78, 0.79, 0.8]);
                p.disc(k, [0.3 * s, -0.5], [0.27, 0.3], 0, ink);
                p.disc(k, [0.3 * s, -0.5], [0.15, 0.18], 1, bg);
            }
            p.disc(k, [0.0, 0.14], [0.07, 0.07], 2, bg);
        }
        "cloth" => {
            for (i, c) in [ink, [0.62, 0.2, 0.18], [0.25, 0.36, 0.55]].into_iter().enumerate() {
                let y = -0.5 + i as f32 * 0.48;
                p.bar(k, [-0.7, y], [0.6, y], 0.38, 0, c);
                p.disc(k, [0.6, y], [0.17, 0.19], 1, [0.9, 0.86, 0.75]);
                p.disc(k, [0.6, y], [0.07, 0.08], 2, c);
            }
        }
        "tankard" => {
            p.disc(k, [0.5, -0.05], [0.32, 0.38], 0, ink);
            p.disc(k, [0.5, -0.05], [0.18, 0.24], 1, bg);
            p.poly(k, &[[-0.55, -0.7], [0.42, -0.7], [0.36, 0.5], [-0.49, 0.5]], 2, ink);
            for x in [-0.35f32, -0.07, 0.2] {
                p.disc(k, [x, 0.52], [0.22, 0.2], 3, [0.96, 0.95, 0.9]);
            }
        }
        "grapes" => {
            for (row, n) in [4, 3, 2, 1].into_iter().enumerate() {
                for i in 0..n {
                    p.disc(k, [(i as f32 - (n - 1) as f32 * 0.5) * 0.36, 0.3 - row as f32 * 0.32], [0.19, 0.19], (row + i) as u32 % 2, [0.45, 0.17, 0.4]);
                }
            }
            p.bar(k, [0.0, 0.45], [0.1, 0.85], 0.08, 0, [0.4, 0.28, 0.15]);
            p.disc(k, [0.32, 0.65], [0.26, 0.16], 1, [0.35, 0.5, 0.22]);
        }
        "key" => {
            p.disc(k, [-0.48, 0.0], [0.36, 0.38], 0, ink);
            p.disc(k, [-0.48, 0.0], [0.2, 0.22], 1, bg);
            p.bar(k, [-0.14, 0.0], [0.85, 0.0], 0.15, 0, ink);
            p.bar(k, [0.5, 0.0], [0.5, -0.34], 0.13, 0, ink);
            p.bar(k, [0.77, 0.0], [0.77, -0.42], 0.14, 0, ink);
        }
        "pot" => {
            p.disc(k, [0.0, -0.18], [0.6, 0.55], 0, [0.66, 0.34, 0.2]);
            p.poly(k, &[[-0.24, 0.2], [0.24, 0.2], [0.34, 0.75], [-0.34, 0.75]], 0, [0.66, 0.34, 0.2]);
            p.bar(k, [-0.4, 0.73], [0.4, 0.73], 0.12, 1, ink);
            p.bar(k, [-0.56, -0.1], [0.56, -0.1], 0.09, 1, ink);
        }
        "mortar" => {
            p.bar(k, [0.05, 0.1], [0.5, 0.9], 0.15, 0, [0.85, 0.82, 0.74]);
            p.poly(k, &[[-0.32, -0.55], [0.32, -0.55], [0.58, 0.25], [-0.58, 0.25]], 1, ink);
            p.bar(k, [-0.66, 0.25], [0.66, 0.25], 0.14, 2, ink);
            p.bar(k, [-0.42, -0.65], [0.42, -0.65], 0.16, 1, ink);
        }
        "book" => {
            for s in [-1.0f32, 1.0] {
                p.poly(k, &[[0.0, -0.45], [0.82 * s, -0.32], [0.82 * s, 0.5], [0.0, 0.38]], 0, [0.93, 0.9, 0.8]);
                for i in 0..4 {
                    let y = 0.22 - i as f32 * 0.17;
                    p.bar(k, [0.14 * s, y + 0.02], [0.68 * s, y + 0.1], 0.04, 1, [0.25, 0.2, 0.17]);
                }
            }
            p.bar(k, [0.0, -0.5], [0.0, 0.42], 0.07, 2, ink);
        }
        "ring" => {
            p.disc(k, [0.0, -0.22], [0.52, 0.54], 0, [0.88, 0.7, 0.3]);
            p.disc(k, [0.0, -0.22], [0.36, 0.38], 1, bg);
            p.poly(k, &[[0.0, 0.25], [0.32, 0.6], [0.18, 0.82], [-0.18, 0.82], [-0.32, 0.6]], 2, [0.7, 0.85, 0.92]);
        }
        "clock" => {
            p.disc(k, [0.0, 0.0], [0.8, 0.78], 0, ink);
            p.disc(k, [0.0, 0.0], [0.68, 0.66], 1, [0.95, 0.93, 0.86]);
            p.bar(k, [0.0, 0.0], [0.0, 0.5], 0.08, 2, [0.1, 0.1, 0.1]);
            p.bar(k, [0.0, 0.0], [0.35, -0.16], 0.09, 2, [0.1, 0.1, 0.1]);
        }
        "coins" => {
            for c in [[-0.38, -0.3], [0.38, -0.3], [0.0, 0.36]] {
                p.disc(k, c, [0.36, 0.36], 0, [0.88, 0.7, 0.3]);
                p.disc(k, c, [0.26, 0.26], 1, [0.74, 0.56, 0.2]);
            }
        }
        "apple" => {
            p.disc(k, [-0.2, -0.1], [0.45, 0.55], 0, [0.7, 0.16, 0.12]);
            p.disc(k, [0.2, -0.1], [0.45, 0.55], 0, [0.7, 0.16, 0.12]);
            p.bar(k, [0.0, 0.35], [0.08, 0.8], 0.09, 1, [0.36, 0.24, 0.13]);
            p.disc(k, [0.34, 0.62], [0.27, 0.13], 1, [0.35, 0.52, 0.22]);
        }
        "basket" => {
            p.disc(k, [0.0, 0.1], [0.56, 0.68], 0, ink);
            p.disc(k, [0.0, 0.1], [0.45, 0.57], 1, bg);
            p.poly(k, &[[-0.5, -0.7], [0.5, -0.7], [0.72, 0.05], [-0.72, 0.05]], 2, [0.68, 0.5, 0.27]);
            for y in [-0.5f32, -0.3, -0.1] {
                p.bar(k, [-0.55, y], [0.55, y], 0.05, 3, [0.48, 0.33, 0.17]);
            }
        }
        "pole" => {
            p.bar(k, [0.0, -0.8], [0.0, 0.8], 0.42, 0, [0.94, 0.93, 0.9]);
            for i in 0..4 {
                let y = -0.6 + i as f32 * 0.38;
                p.poly(k, &[[-0.21, y - 0.14], [0.21, y + 0.04], [0.21, y + 0.2], [-0.21, y + 0.02]], 1, [0.72, 0.13, 0.12]);
            }
            p.disc(k, [0.0, 0.84], [0.27, 0.12], 2, ink);
            p.disc(k, [0.0, -0.84], [0.27, 0.12], 2, ink);
        }
        "bed" => {
            p.bar(k, [-0.8, -0.65], [-0.8, 0.55], 0.12, 0, ink);
            p.bar(k, [0.8, -0.65], [0.8, 0.1], 0.12, 0, ink);
            p.bar(k, [-0.8, -0.3], [0.8, -0.3], 0.3, 0, [0.62, 0.2, 0.18]);
            p.disc(k, [-0.5, 0.0], [0.26, 0.15], 1, [0.95, 0.93, 0.87]);
            p.poly(k, &[[0.35, 0.35], [0.62, 0.3], [0.72, 0.55], [0.6, 0.8]], 0, [0.93, 0.85, 0.5]);
        }
        // the horseshoe: a smith, an ironmonger, and luck to everyone else
        _ => {
            for i in 0..11 {
                let a = |j: i32| (j as f32 / 11.0 * 4.7 - 0.78).sin_cos();
                let ((s0, c0), (s1, c1)) = (a(i), a(i + 1));
                p.poly(k, &[[c0 * 0.42, s0 * 0.46], [c0 * 0.72, s0 * 0.78], [c1 * 0.72, s1 * 0.78], [c1 * 0.42, s1 * 0.46]], 0, ink);
                if i % 2 == 0 {
                    p.disc(k, [(c0 + c1) * 0.285, (s0 + s1) * 0.31], [0.05, 0.05], 1, bg);
                }
            }
        }
    }
}

fn emblem_of(trade: &str) -> &'static str {
    match trade {
        "bakery" => "loaf",
        "fishmonger" => "fish",
        "butcher" => "cleaver",
        "shoemaker" | "shoe_shop" => "boot",
        "tailor" | "clothier" => "shears",
        "draper" | "weaver" => "cloth",
        "tavern" | "pub" | "cookshop" | "cafe" | "takeaway" => "tankard",
        "wine_shop" => "grapes",
        "potter" | "homeware" => "pot",
        "apothecary" | "pharmacy" => "mortar",
        "bookshop" | "scribe" | "newsagent" => "book",
        "jeweller" => "ring",
        "clockmaker" => "clock",
        "bank" | "money_changer" => "coins",
        "greengrocer" | "grocer" | "cheesemonger" => "apple",
        "basket_maker" => "basket",
        "barber" => "pole",
        "hotel" | "inn" => "bed",
        "ironmonger" | "hardware" => "key",
        _ => "horseshoe",
    }
}

/// Who rents the shops under offices, by what their windows show (`Kb::show`).
const LETS: [&[&str]; 11] = [
    &["cafe", "pharmacy", "bookshop", "clothier"],
    &["clothier", "tailor", "clothier"],
    &["pharmacy", "grocer", "newsagent", "grocer", "wine_shop"],
    &["homeware", "wine_shop"],
    &["cafe", "takeaway", "cafe"],
    &["cafe"],
    &["bakery"],
    &["bookshop"],
    &["shoe_shop"],
    &["florist"],
    &["jeweller"],
];

/// The business in the shop `s` of a building and the kind of lettering that suits it.
fn tenant(b: &Site, s: &SignSpot, year: i32, town: &str, site: &str) -> (Name, &'static str, u64) {
    let seed = b.seed ^ (s.unit as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let list = LETS[s.show as usize % LETS.len()];
    let kind = list[(seed >> 7) as usize % list.len()];
    let style = if s.show == 4 { "cafe" } else { "shop" };
    (names::company(kind, seed, &Place::new(&b.region, year, town).at(&format!("{site}#{}", s.unit))), style, seed)
}

/// What a building is called after: its shop's trade, else what it is. None for homes and farms.
fn kind_of(b: &Site) -> Option<(&str, &'static str)> {
    // (a station or a museum with a shop in it keeps its own name)
    if !b.trade.is_empty() && matches!(b.category.as_str(), "commercial" | "residential") && b.building != "shopping_mall" {
        let cafe = matches!(b.trade.as_str(), "cafe" | "takeaway" | "tavern" | "cookshop");
        return Some((&b.trade, if cafe { "cafe" } else { "shop" }));
    }
    match (b.category.as_str(), b.building.as_str()) {
        (_, "pub" | "tavern" | "inn" | "taproom" | "restaurant" | "thermopolium") => Some((&b.building, "cafe")),
        (_, "smithy") => Some(("blacksmith", "shop")),
        ("commercial", _) => Some((&b.building, "shop")),
        ("industrial", _) => Some((&b.building, "freight")),
        ("civic" | "transport" | "leisure", _) => Some((&b.building, "official")),
        _ => None,
    }
}

/// The town a plan's names speak of: its own name if that reads like one ("Oak Hill"), else one made up for it.
fn town_of(plan: &SettlementPlan, name: &str) -> String {
    let own = name.split('/').next().unwrap_or("");
    let region = plan.buildings.first().map_or("", |b| b.region.as_str());
    if own.starts_with(char::is_uppercase) && !own.contains('_') { own.into() } else { names::town(plan.seed, region, plan.year) }
}

/// The name of a building of the plan `name`; None if it is a home, a farm or the like.
pub fn name_of(plan: &SettlementPlan, name: &str, b: &Site) -> Option<Name> {
    let (kind, _) = kind_of(b)?;
    Some(names::company(kind, b.seed, &Place::new(&b.region, plan.year, &town_of(plan, name)).at(&format!("{name}/{}", b.id))))
}

/// All names of a plan, by building id.
pub fn names_of(plan: &SettlementPlan, name: &str) -> BTreeMap<usize, Name> {
    let town = town_of(plan, name);
    let mut out = BTreeMap::new();
    let mut used = std::collections::HashSet::new();
    // (a port, airport or works has named its firms itself, in letters as large as their walls)
    for b in plan.buildings.iter().filter(|_| plan.facility.is_none()) {
        let Some((kind, _)) = kind_of(b) else { continue };
        let at = Place::new(&b.region, plan.year, &town).at(&format!("{name}/{}", b.id));
        // two shops of a town do not share a name (unless the lore book says so)
        let n = (0..6).map(|i| names::company(kind, b.seed ^ (i * 0x9E37), &at)).find(|n| n.lore || !used.contains(&n.name)).unwrap_or_else(|| names::company(kind, b.seed, &at));
        used.insert(n.name.clone());
        out.insert(b.id, n);
    }
    out
}

/// The signs of one building: what, where (in the building's frame) and which way it faces.
fn signs(b: &Site, n: &Name, year: i32, town: &str, site: &str, all: &[SignSpot]) -> Vec<(SignSpec, Vec3, Vec3)> {
    let Some((kind, style)) = kind_of(b) else { return vec![] };
    let (board, ink) = colours(n, year, b.seed);
    let base = SignSpec { year, region: b.region.clone(), style: style.into(), board, ink, seed: b.seed, ..Default::default() };
    let mut out = vec![];
    let round = |x: f32| (x * 20.0).round() / 20.0;
    for s in all.iter().filter(|s| s.unit > 0) {
        let (n, style, seed) = tenant(b, s, year, town, site);
        let (board, ink) = colours(&n, year, seed);
        let spec = SignSpec { text: n.name, blade: s.blade, w: round(s.w), h: round(s.h), style: style.into(), board, ink, seed, ..base.clone() };
        out.push((spec, s.at + s.n * if s.blade { s.w * 0.5 } else { THICK - 0.03 }, s.n));
    }
    let spots: Vec<SignSpot> = all.iter().copied().filter(|s| s.unit == 0).collect();
    let front = Vec3::new(0.0, 3.0, -b.size[1] * 0.5);
    let main = (0..spots.len()).min_by(|i, j| spots[*i].at.distance(front).total_cmp(&spots[*j].at.distance(front)));
    for (i, s) in spots.iter().enumerate() {
        // the name over the door, the trade over the other windows
        let text = if Some(i) == main || spots.len() == 2 { &n.name } else { &n.trade };
        let spec = SignSpec { text: text.clone(), w: round(s.w), h: round(s.h), ..base.clone() };
        out.push((spec, s.at + s.n * (THICK - 0.03), s.n));
    }
    let homely = matches!(style, "cafe" | "shop") && b.floors <= 5;
    let host = matches!(kind, "pub" | "tavern" | "inn");
    let hangs = homely && match year { ..=900 => false, 901..=1700 => true, 1701..=1920 => host || spots.is_empty() || b.seed % 3 == 0, _ => host };
    // from about 1920 a lit box over the pavement, read from down the street
    if let Some(i) = main.filter(|_| year > 1920 && homely && all.iter().all(|s| s.unit == 0) && b.building != "office_block" && b.floors >= 2 && b.seed % 5 < 3) {
        let s = &spots[i];
        let (w, h) = [(0.7, 0.7), (0.6, 1.5), (0.8, 0.8)][b.seed as usize % 3];
        let u = Vec3::Y.cross(s.n) * (s.w * 0.5 + 0.1);
        out.push((SignSpec { text: n.name.clone(), blade: true, w, h, ..base.clone() }, s.at + u + Vec3::Y * (s.h * 0.5 + 0.25 + h * 0.5) + s.n * (w * 0.5 - 0.06), s.n));
    } else if hangs {
        // beside the door, or on the pier at the end of the shop front above its name
        let (x, y) = match main {
            Some(i) => (spots[i].at.x + spots[i].w * 0.5 + 0.18, spots[i].at.y + spots[i].h * 0.5 + 0.25 + DROP * 0.5),
            None => ((b.size[0] * 0.5 - 0.5).min(1.5), (b.floor_height_m - 0.1).clamp(2.9, 3.6) - DROP * 0.5),
        };
        out.push((SignSpec { hang: emblem_of(kind).into(), text: String::new(), ..base.clone() }, Vec3::new(x, y, -b.size[1] * 0.5 - REACH * 0.5), Vec3::NEG_Z));
    }
    if spots.is_empty() && homely && (year <= 900 || year > 1700) {
        // lettering on the wall itself, over the door
        let w = (b.size[0] * 0.7).min(3.6);
        out.push((SignSpec { text: n.name.clone(), w, h: 0.42, ..base }, Vec3::new(0.0, (b.floor_height_m - 0.3).clamp(2.6, 3.3), -b.size[1] * 0.5 - THICK - 0.01), Vec3::NEG_Z));
    }
    out
}

/// Hang the signs of a town.
pub(super) fn draw_signs(pt: &mut Painter, plan: &SettlementPlan, name: &str) {
    let town = town_of(plan, name);
    // the same model has its boards in the same places
    let mut known: BTreeMap<String, Vec<SignSpot>> = BTreeMap::new();
    for (b, n) in names_of(plan, name).into_iter().filter_map(|(id, n)| Some((plan.buildings.iter().find(|b| b.id == id)?, n))) {
        let spec = kit_spec(b);
        let spots = known.entry(spec.key()).or_insert_with(|| kit::sign_spots(&spec)).clone();
        let turn = Quat::from_rotation_y(b.angle_deg.to_radians());
        let o = Vec3::new(b.obb.c.x, b.floor_y, b.obb.c.y);
        for (s, at, n_dir) in signs(b, &n, plan.year, &town, &format!("{name}/{}", b.id), &spots) {
            let yaw = n_dir.x.atan2(n_dir.z).to_degrees() + b.angle_deg;
            let data = json!({"sign": n.name, "trade": n.trade, "site": b.id, "kit": {"sign": s}});
            let (key, size) = (s.key(), s.size());
            pt.put_kit("sign", key, move || sign_unit(&s), o + turn * at, [yaw, 0.0, 0.0], size, [1.0; 3], false, data);
        }
    }
}

/// The unit mesh of a sign.
pub fn sign_unit(s: &SignSpec) -> Mesh {
    kit::unitize(build(s), s.size(), 0.0)
}

pub fn from_data(v: &Value) -> Option<Mesh> {
    serde_json::from_value::<SignSpec>(v.clone()).ok().map(|s| sign_unit(&s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shop_of_a_town_has_its_own_name() {
        use crate::architect::{Library, settlement::{generate, Options}, terrain::Flat};
        for (era, region) in [("medieval", "western_europe"), ("modern", "north_america")] {
            let prof = crate::architect::Profile { era: era.into(), region: region.into(), settlement: "town".into(), wealth: "middle".into(), ..Default::default() };
            let rs = Library::get().resolve(&prof).unwrap();
            let plan = generate(&Flat { h: 60.0, water: 40.0 }, &rs, &Options { population: Some(1200), seed: 3, ..Default::default() });
            let names = names_of(&plan, "Dorn");
            let shops: Vec<&Site> = plan.buildings.iter().filter(|b| !b.trade.is_empty() && b.category == "commercial").collect();
            assert!(names.len() > 3 && shops.iter().all(|b| names.contains_key(&b.id)), "{era}: {}", names.len());
            let mut said: Vec<&str> = names.values().map(|n| n.name.as_str()).collect();
            let all = said.len();
            said.sort();
            said.dedup();
            assert!(said.len() * 20 >= all * 19, "{era}: {} names for {all} places", said.len());
            for b in plan.buildings.iter().filter(|b| names.contains_key(&b.id)) {
                for (s, at, _) in signs(b, &names[&b.id], plan.year, "Dorn", "", &kit::sign_spots(&kit_spec(b))) {
                    assert!(at.is_finite() && s.w > 0.0 || !s.hang.is_empty(), "{s:?}");
                }
            }
        }
    }

    #[test]
    fn far_signs_are_left_out() {
        let mpp = (30f32.to_radians()).tan() * 2.0 / 1080.0;
        let key = SignSpec { text: "Bakery".into(), w: 4.0, h: 0.6, year: 2020, ..Default::default() }.key();
        assert!(!too_far(&key, [4.0, 0.6, 0.1], 150.0, mpp) && too_far(&key, [4.0, 0.6, 0.1], 500.0, mpp));
        // (a telescope brings them back, and nothing else goes)
        assert!(!too_far(&key, [4.0, 0.6, 0.1], 500.0, mpp * 0.2) && !too_far("arch:m1", [4.0, 0.6, 0.1], 5000.0, mpp));
    }

    #[test]
    fn signs_fit_their_boards_and_can_be_read() {
        for (year, hang) in [(79, ""), (1400, "boot"), (1880, ""), (1955, ""), (2020, ""), (1500, "pole"), (1500, "?")] {
            let s = SignSpec { text: "Barlow & Sons, Family Butchers".into(), hang: hang.into(), w: 3.0, h: 0.5, year, style: "shop".into(), board: [0.1, 0.2, 0.3], ink: [0.9, 0.9, 0.8], ..Default::default() };
            let m = sign_unit(&s);
            assert!(m.indices.len() > 200, "{year} {hang}: {}", m.indices.len());
            for v in &m.vertices {
                assert!(v.pos.iter().all(|x| x.abs() <= 0.51), "{year} {hang}: {:?}", v.pos);
            }
            let up = SignSpec { hang: String::new(), blade: true, w: 0.6, h: if year > 1960 { 1.5 } else { 0.7 }, ..s.clone() };
            assert!(sign_unit(&up).vertices.iter().all(|v| v.pos.iter().all(|x| x.abs() <= 0.51)), "{year}: a sign on brackets");
            // (as an entity keeps it: other kits have keys of their own there)
            assert_eq!(kit::from_data(&json!({"kit": {"sign": s}})).unwrap().indices.len(), m.indices.len());
        }
        for i in 0..200 {
            let n = names::company("bakery", i, &Place::new("western_europe", 1990, "Dorn"));
            let (b, k) = colours(&n, 1990, i);
            assert!((luma(b) - luma(k)).abs() > 0.3, "{n:?}");
        }
    }
}
