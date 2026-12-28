//! Modelled furniture and fittings: every item of rules/architect/rooms.json as a small kit mesh.
//!
//! A piece is built in metres in its own frame: x along the wall (centred), y up from the floor, z out from
//! the wall with the back at -depth/2 and the front (where you stand to use it) at +depth/2. The mesh is then
//! squashed into the unit box of its body, so an entity of scale (width, height, depth) draws it; parts may
//! reach past the body (chairs round a table, curtains of a bed). Era, wealth and a small seed choose the
//! variant; equal recipes share one mesh. The recipe is kept in the entity's `data.kit.i`.
//!
//! Beds, seats, tables and storage are here; kitchens, washrooms, work and public rooms are in fittings.rs.

use super::fittings::CORNERS;
use super::geom::{hash_str, Rng};
use super::greenery::{box_shade, floor_shade};
use super::kit::*;
use crate::treegen::Mesh;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Plain surfaces with their roughness in the layer byte (src/vehicle/materials.rs): cloth, lacquer, china.
const M_SMOOTH: u32 = 59;
/// Bright metal, roughness in the layer byte: chrome, brass, steel.
const M_BRIGHT: u32 = 61;
/// Glass you see through (the layer of M_GLASS).
pub const CLEAR: u32 = 255;

pub fn v3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}
/// A plain surface: rough 0.2 (glazed) to 1 (cloth).
pub fn plain(c: [f32; 3], rough: f32) -> Mat {
    // pigments on real things stop well short of pure hues (what glows does not)
    let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let chroma = hi - lo;
    let c = if chroma > 0.36 && hi < 0.99 {
        let grey = c[0] * 0.3 + c[1] * 0.55 + c[2] * 0.15;
        let k = (0.36 + (chroma - 0.36) * 0.35) / chroma;
        c.map(|v| (grey + (v - grey) * k) * 0.94)
    } else {
        c
    };
    Mat::new(M_SMOOTH, c).layer((rough.clamp(0.21, 1.0) * 255.0) as u32)
}
/// The cloth or the glass of a lamp that is on.
pub fn lampshade(c: [f32; 3]) -> Mat {
    Mat::new(M_GLOW, c).layer(LAMPSHADE)
}
pub fn bright(c: [f32; 3], rough: f32) -> Mat {
    Mat::new(M_BRIGHT, c).layer((rough.clamp(0.08, 1.0) * 255.0) as u32)
}
/// Wood, `c` its hue: real timber is far greyer than the browns people name (oak is about 0.36, 0.23, 0.13 linear).
pub fn wood(c: [f32; 3]) -> Mat {
    toned(Mat::new(M_WOOD, c), 0.6)
}
/// The film curve (postfx.wgsl `agx`) widens hues, so what is measured goes in narrower: `k` of the chroma stays.
fn toned(m: Mat, k: f32) -> Mat {
    let y = m.col.dot(Vec3::new(0.27, 0.62, 0.11)).max(1e-4);
    Mat { col: (m.col / y).powf(k) * y, ..m }
}
/// Wood never varnished: beams, boards overhead, scrubbed tables.
pub fn bare(m: &Mat) -> Mat {
    Mat { layer: m.layer | 64, ..*m }
}
/// Wood people eat and drink at: rings of cups, cuts and dents (rooms.wgsl `room_wood`).
pub fn used(m: &Mat) -> Mat {
    Mat { layer: m.layer | 128, ..*m }
}
/// Wood of an old house, knotty and worn (rooms.wgsl `room_wood`).
pub fn aged(m: &Mat) -> Mat {
    Mat { layer: m.layer | 32, ..*m }
}
pub fn clear_glass() -> Mat {
    Mat::new(M_GLASS, [0.93, 0.97, 0.95]).layer(CLEAR)
}
pub fn dressed_stone(c: [f32; 3]) -> Mat {
    Mat::new(M_STONE, c).layer(2)
}
pub fn shade(c: [f32; 3], k: f32) -> [f32; 3] {
    c.map(|v| (v * k).clamp(0.0, 1.0))
}

/// 0 prehistoric, 1 ancient, 2 medieval, 3 early modern, 4 industrial, 5 modern, 6 near and 7 far future.
pub fn era_index(era: &str) -> u8 {
    match era {
        "prehistoric" => 0,
        "ancient" => 1,
        "medieval" => 2,
        "early_modern" => 3,
        "industrial" => 4,
        "near_future" => 6,
        "far_future" => 7,
        _ => 5,
    }
}
/// 0 poor, 1 working, 2 middle, 3 affluent, 4 elite.
pub fn tier_index(tier: &str) -> u8 {
    match tier {
        "poor" => 0,
        "working" => 1,
        "affluent" => 3,
        "elite" => 4,
        _ => 2,
    }
}

// ------------------------------------------------------------------ recipes

/// One piece of furniture.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct FurnSpec {
    pub item: String,
    /// body: width along the wall, height, depth
    pub size: [f32; 3],
    pub era: String,
    pub tier: String,
    pub seed: u64,
    /// The modern era before computers: typewriters, dials and lamps.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub analog: bool,
    /// Words on it, its house colours, and the year (0: only the era matters).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<[f32; 3]>,
    #[serde(skip_serializing_if = "is_zero")]
    pub year: i32,
    /// Nothing of its own on top: something else is put there.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bare: bool,
    /// Height of the ceiling over it in centimetres, for what reaches up there (0: not said).
    #[serde(skip_serializing_if = "is_zero")]
    pub head: i32,
}

fn is_zero(v: &i32) -> bool {
    *v == 0
}

pub fn key_of<T: Serialize>(tag: &str, s: &T) -> String {
    format!("arch:{tag}{:016x}", hash_str(&serde_json::to_string(s).unwrap_or_default()))
}

/// The piece in the unit box of its body (see the module notes).
pub fn furniture_unit(s: &FurnSpec) -> Mesh {
    let size = Vec3::from(s.size);
    unitize(furniture(s), size, size.y * 0.5)
}

pub(super) struct Colours {
    pub wood: Mat,
    pub dark: Mat,
    pub pale: Mat,
    pub cloth: Mat,
    pub cloth2: Mat,
    pub linen: Mat,
    pub metal: Mat,
    pub iron: Mat,
    pub china: Mat,
}

pub(super) fn colours(e: u8, tier: u8, r: &mut Rng) -> Colours {
    let timber = |m: Mat| if e < 4 { aged(&m) } else { m };
    let pick = |r: &mut Rng, v: &[[f32; 3]]| v[r.int(0, v.len() as i64 - 1) as usize];
    let w = match e {
        0..=2 => pick(r, &[[0.5, 0.39, 0.28], [0.43, 0.34, 0.25], [0.56, 0.46, 0.34]]),
        3 | 4 => pick(r, &[[0.36, 0.22, 0.16], [0.33, 0.24, 0.18], [0.44, 0.33, 0.23]]),
        _ => pick(r, &[[0.67, 0.55, 0.41], [0.42, 0.31, 0.23], [0.75, 0.65, 0.51], [0.57, 0.45, 0.33]]),
    };
    let c = match e {
        0..=2 if tier < 3 => pick(r, &[[0.45, 0.39, 0.31], [0.37, 0.37, 0.31], [0.45, 0.32, 0.26]]),
        0..=2 => pick(r, &[[0.44, 0.18, 0.16], [0.2, 0.25, 0.36], [0.25, 0.33, 0.24]]),
        3 | 4 => pick(r, &[[0.4, 0.19, 0.18], [0.2, 0.28, 0.23], [0.22, 0.24, 0.33], [0.45, 0.36, 0.24]]),
        _ => pick(r, &[[0.45, 0.46, 0.47], [0.61, 0.57, 0.51], [0.33, 0.38, 0.37], [0.51, 0.39, 0.32], [0.28, 0.3, 0.34], [0.5, 0.52, 0.45]]),
    };
    let c2 = if e < 5 { pick(r, &[[0.66, 0.57, 0.4], [0.57, 0.49, 0.4], [0.36, 0.22, 0.19]]) } else { pick(r, &[[0.69, 0.57, 0.37], [0.6, 0.41, 0.33], [0.39, 0.47, 0.49], [0.79, 0.76, 0.7]]) };
    Colours {
        wood: timber(wood(w)),
        dark: timber(wood(shade(w, 0.7))),
        pale: timber(wood(shade(w, 1.18))),
        cloth: fabric(c),
        cloth2: fabric(c2),
        linen: fabric(if e < 3 && tier < 3 { [0.72, 0.66, 0.55] } else { [0.87, 0.86, 0.83] }),
        metal: if e < 5 { bright([0.72, 0.57, 0.34], 0.3) } else { bright([0.78, 0.79, 0.8], 0.24) },
        iron: plain([0.07, 0.07, 0.075], 0.55),
        china: plain([0.89, 0.89, 0.87], 0.22),
    }
}

/// The state a piece is built with: its builder, colours, size and variant.
pub(super) struct F {
    pub k: Kb,
    pub c: Colours,
    pub r: Rng,
    /// era_index, tier_index
    pub e: u8,
    pub tier: u8,
    pub w: f32,
    pub h: f32,
    pub d: f32,
    /// The ceiling's height over it, metres (0: not known).
    pub head: f32,
    pub analog: bool,
    pub bare: bool,
    /// The lamps that burn on it: where, and how much light beside a table lamp.
    pub lit: Vec<(Vec3, f32)>,
}

/// A piece in metres.
pub fn furniture(s: &FurnSpec) -> Mesh {
    build(s).k.m
}

/// The lamps and candles burning on a piece, from the middle of its foot.
pub(super) fn lamps_on(s: &FurnSpec) -> Vec<(Vec3, f32)> {
    if s.item == "floor_lamp" || ["table", "nightstand", "console", "desk", "dresser", "trestle", "wall_cabinets", "pastry_case", "cheese_case", "meat_case"].iter().any(|k| s.item.contains(k)) { build(s).lit } else { vec![] }
}

fn build(s: &FurnSpec) -> F {
    let (e, tier) = (era_index(&s.era), tier_index(&s.tier));
    // the colours come from the seed's place in eleven, which a room's pieces share; the rest tells its pieces apart
    let mut r = Rng::new((s.seed % 11).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 77);
    let c = colours(e, tier, &mut r);
    if s.seed >= 11 {
        r = Rng::new(s.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 77);
    }
    let [w, h, d] = s.size;
    let mut f = F { k: Kb::default(), c, r, e, tier, w, h, d, head: s.head as f32 / 100.0, analog: s.analog, bare: s.bare, lit: vec![] };
    match s.item.as_str() {
        "bed_single" | "bed_double" | "bed_king" => f.bed(),
        "crib" => f.crib(),
        "straw_pallet" => f.pallet_bed(),
        "box_bed" => f.box_bed(),
        "habitat_bunk" => f.pod(),
        "hospital_bed" => f.hospital_bed(),
        "nightstand" => f.drawers(1, 2, true),
        "dresser" => f.drawers(2, 3, false),
        "filing_cabinet" => f.filing(),
        "wardrobe" => f.wardrobe(),
        "chest" => f.chest(),
        "sofa" => f.sofa(),
        "armchair" => f.armchair(),
        "tv_unit" => f.tv(),
        "bookshelf" => f.shelves("books"),
        "pantry_shelf" => f.shelves("stores"),
        "display_shelf" => f.shelves("goods"),
        "piano" => f.piano(),
        "dining_set_4" | "dining_set_6" | "dining_set_10" | "conference_table" => f.table_set(&s.item),
        "trestle_table" => f.trestle(),
        "bench" => f.bench(),
        "desk" | "teacher_desk" => f.desk(),
        "workstation" => f.workstation(),
        "classroom_desk" => f.pupil_desk(),
        "console" => f.console(),
        "coat_rack" => f.coats(),
        k => {
            // (a terminal's things have a year; some of them, such as conveyors, go by a name that other places use too)
            if !(s.year != 0 && f.transport(s)) && !f.trade_fitting(k) && !f.fitting(k) && !f.civic_fitting(k) && !f.transport(s) {
                let (w, h, d) = (f.w * 0.5, f.h, f.d * 0.5);
                let m = f.c.wood;
                f.k.soft([-w, 0.0, -d], [w, h, d], 0.02, &m);
            }
        }
    }
    f
}

impl F {
    // -------------------------------------------------------------- shared parts

    /// A shade made since vertex `from` is brightest at the height of its bulb, and dimmer `reach` above and below.
    pub fn glow(&mut self, from: usize, bulb: f32, reach: f32) {
        for v in &mut self.k.m.vertices[from..] {
            let near = 1.0 - 0.85 * ((v.pos[1] - bulb) / reach).powi(2).min(1.0);
            v.flags = v.flags & !0xff00 | ((near * 255.0) as u32) << 8;
        }
    }

    /// Four legs at the corners of a w x d rectangle: turned in the joiner's centuries, square before, tapered since.
    pub fn legs(&mut self, w: f32, d: f32, h: f32, t: f32, m: &Mat) {
        for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let (x, z) = (sx * (w * 0.5 - t * 0.7), sz * (d * 0.5 - t * 0.7));
            if (self.e == 3 || self.e == 4) && h > 0.2 {
                self.k.turned(v3(x, 0.0, z), &[(0.0, 0.0), (t * 0.3, 0.0), (t * 0.34, h * 0.03), (t * 0.52, h * 0.1), (t * 0.34, h * 0.17), (t * 0.38, h * 0.2), (t * 0.5, h * 0.55), (t * 0.36, h * 0.67), (t * 0.55, h * 0.7), (t * 0.55, h * 0.73), (t * 0.42, h * 0.75)], 10, [1.0; 2], m);
                self.k.bx([x - t * 0.5, h * 0.75, z - t * 0.5], [x + t * 0.5, h, z + t * 0.5], m);
            } else if self.e == 3 || self.e == 4 {
                // bun feet under low things
                self.k.turned(v3(x, 0.0, z), &[(0.0, 0.0), (t * 0.4, 0.0), (t * 0.62, h * 0.3), (t * 0.6, h * 0.6), (t * 0.36, h * 0.85), (t * 0.45, h)], 10, [1.0; 2], m);
            } else if self.e < 3 {
                self.k.bx([x - t * 0.5, 0.0, z - t * 0.5], [x + t * 0.5, h, z + t * 0.5], m);
            } else {
                let o = if h < 0.3 { t * 0.3 } else { 0.0 };
                self.k.leg(v3(x, h, z), v3(x + sx * o, 0.0, z + sz * o), t, t * 0.66, m);
            }
            if h > 0.3 {
                floor_shade(&mut self.k, v3(x, 0.0, z), t * 0.5 + 0.12, t * 0.5 + 0.12, 1.8);
            }
        }
    }

    /// A bar handle between two points standing `out` (a vector) off the face, on two posts.
    pub fn grip(&mut self, a: Vec3, b: Vec3, out: Vec3, r: f32, m: &Mat) {
        let d = (b - a) * 0.12;
        self.k.tube(&[a + out, b + out], r, 8, m);
        for p in [a + d, b - d] {
            self.k.tube(&[p, p + out], r * 0.8, 6, m);
        }
    }

    /// Doors or drawer fronts on the +z face at `z`: a grid of panels with handles, a dark gap round each.
    #[allow(clippy::too_many_arguments)]
    pub fn fronts(&mut self, x0: f32, x1: f32, y0: f32, y1: f32, z: f32, cols: usize, rows: usize, drawer: bool, m: &Mat) {
        let (cw, rh) = ((x1 - x0) / cols as f32, (y1 - y0) / rows as f32);
        let metal = self.c.metal;
        // what is seen down the gaps
        let deep = Mat { layer: 255, id: M_SMOOTH, col: m.col * 0.06, tint: false };
        self.k.quad_uv([v3(x0, y0, z + 0.0006), v3(x1, y0, z + 0.0006), v3(x1, y1, z + 0.0006), v3(x0, y1, z + 0.0006)], [[0.0; 2]; 4], Vec3::Z, &deep, [1.0; 4]);
        for i in 0..cols {
            for j in 0..rows {
                let (a, b) = (x0 + cw * i as f32 + 0.0025, x0 + cw * (i + 1) as f32 - 0.0025);
                let (p, q) = (y0 + rh * j as f32 + 0.0025, y0 + rh * (j + 1) as f32 - 0.0025);
                let (w, h) = (b - a, q - p);
                // older joinery has a raised panel in a moulded frame, shaker kitchens a flat one
                let t = (w.min(h) * 0.22).min(0.062);
                if self.e < 5 && w > 0.18 && h > 0.13 {
                    let f = (t * 0.8).min(0.045);
                    self.k.moulded(a, b, p, q, z, &[(0.0, 0.0), (0.0, 0.018), (0.002, 0.02), (t, 0.02), (t + 0.004, 0.016), (t + 0.012, 0.0115), (t + 0.016, 0.0115), (t + 0.016 + f, 0.017)], m, m);
                } else if self.e >= 5 && self.tier == 3 && w > 0.18 && h > 0.16 {
                    self.k.moulded(a, b, p, q, z, &[(0.0, 0.0), (0.0, 0.0185), (0.0015, 0.02), (t, 0.02), (t + 0.0015, 0.011)], m, m);
                } else {
                    self.k.moulded(a, b, p, q, z, &[(0.0, 0.0), (0.0, 0.016), (0.002, 0.018)], m, m);
                }
                let knob = |f: &mut F, x: f32, y: f32| f.k.turned_z(v3(x, y, z + 0.018), &[(0.007, 0.0), (0.006, 0.01), (0.014, 0.018), (0.0135, 0.024), (0.0, 0.028)], 10, &metal);
                if drawer {
                    let (cx, cy) = ((a + b) * 0.5, (p + q) * 0.5);
                    if self.e < 5 {
                        for s in if w > 0.6 { vec![-0.27, 0.27] } else { vec![0.0] } {
                            knob(self, cx + s * w, cy);
                        }
                    } else {
                        let l = (w * 0.2).min(0.09);
                        let y = if h > 0.16 { q - 0.05 } else { cy };
                        self.grip(v3(cx - l, y, z + 0.018), v3(cx + l, y, z + 0.018), Vec3::Z * 0.026, 0.005, &metal);
                    }
                } else {
                    // handles meet in the middle of a pair of doors
                    let hx = if i % 2 == 0 && i + 1 < cols || cols == 1 { b - 0.035 } else { a + 0.035 };
                    let hy = if y0 > 1.0 { p + 0.12 } else if q > 1.4 { 1.05 } else { q - 0.12 };
                    if self.e < 5 {
                        knob(self, hx, hy);
                    } else {
                        let l = if h > 1.2 { 0.11 } else { 0.07 };
                        self.grip(v3(hx, hy - l, z + 0.018), v3(hx, hy + l, z + 0.018), Vec3::Z * 0.026, 0.005, &metal);
                    }
                }
            }
        }
    }

    /// Build something on its own (to turn it, or use it many times).
    pub fn apart(&mut self, f: impl FnOnce(&mut F)) -> Kb {
        let mut o = Kb::default();
        std::mem::swap(&mut o, &mut self.k);
        f(self);
        std::mem::swap(&mut o, &mut self.k);
        o
    }

    /// A chair with its seat centred on the origin, looking towards +z: 0 joined, 1 stool, 8 steel and shell, 9 office.
    pub fn chair(&mut self, kind: u8) -> Kb {
        self.apart(|f| f.chair_here(kind))
    }

    fn chair_here(&mut self, kind: u8) {
        let (wd, dark, cloth, metal) = (self.c.wood, self.c.dark, stretched(&self.c.cloth), self.c.metal);
        // (what stands on a floor darkens it: without this chairs float in an evenly lit room)
        box_shade(&mut self.k, Vec3::ZERO, 0.18, 0.18, 0.52);
        if kind != 9 {
            for (x, z) in CORNERS {
                floor_shade(&mut self.k, v3(x * 0.19, 0.0, z * 0.19), 0.12, 0.12, 0.8);
            }
        }
        match kind {
            // office chair: star base on twin wheels, gas spring, upholstered seat and curved back
            9 => {
                let black = plain([0.1, 0.1, 0.105], 0.55);
                for i in 0..5 {
                    let a = i as f32 / 5.0 * TAU + 0.3;
                    let (d, s) = (v3(a.cos(), 0.0, a.sin()), v3(-a.sin(), 0.0, a.cos()));
                    self.k.sweep(&[(d * 0.02 + Vec3::Y * 0.098, 0.052, 0.034), (d * 0.17 + Vec3::Y * 0.086, 0.042, 0.026), (d * 0.3 + Vec3::Y * 0.066, 0.028, 0.02)], s, &black);
                    let turn = i as f32 * 1.7;
                    let ax = v3(turn.cos(), 0.0, turn.sin());
                    let k = self.apart(|f| f.k.spun(Vec3::ZERO, &[(0.0, -0.02), (0.028, -0.019), (0.028, 0.019), (0.0, 0.02)], 9, [1.0; 2], &black));
                    self.k.place_q(&k, d * 0.3 + Vec3::Y * 0.028, Quat::from_rotation_arc(Vec3::Y, ax));
                }
                self.k.post(Vec3::ZERO, 0.03, 0.09, 0.27, 12, &black, true);
                self.k.post(Vec3::ZERO, 0.016, 0.27, 0.4, 10, &metal, false);
                self.k.bx([-0.09, 0.385, -0.13], [0.09, 0.425, 0.1], &black);
                self.k.tube(&[v3(0.08, 0.405, 0.03), v3(0.25, 0.4, 0.04)], 0.006, 6, &black);
                // the seat falls away at its front edge
                let from = self.k.m.vertices.len();
                self.k.eased(v3(0.0, 0.434, 0.005), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.225, 0.012, 0.215), 0.008, &black);
                self.k.pad([-0.245, 0.436, -0.235], [0.245, 0.5, 0.245], 0.026, 0.012, 59, &cloth);
                self.k.warp(from, |p| p - Vec3::Y * ((p.z - 0.12).max(0.0) * 2.2).powi(2) * 0.55);
                self.k.sweep(&[(v3(0.0, 0.41, -0.12), 0.07, 0.016), (v3(0.0, 0.42, -0.26), 0.065, 0.016), (v3(0.0, 0.5, -0.315), 0.06, 0.018), (v3(0.0, 0.78, -0.31), 0.05, 0.016)], Vec3::X, &black);
                let from = self.k.m.vertices.len();
                self.k.pad([-0.225, 0.57, -0.3], [0.225, 1.04, -0.25], 0.022, 0.008, 47, &cloth);
                self.k.pad([-0.208, 0.6, -0.322], [0.208, 1.0, -0.3], 0.006, 0.003, 31, &black);
                // hollowed to the back, full at the loins, narrower at the top
                self.k.warp(from, |p| v3(p.x * (1.0 - 0.22 * ((p.y - 0.72).max(0.0) / 0.32).powi(2)), p.y, p.z + 0.9 * p.x * p.x + 0.035 * (1.0 - ((p.y - 0.68) / 0.2).powi(2)).max(-1.2)));
                for s in [-1.0f32, 1.0] {
                    self.k.sweep(&[(v3(s * 0.2, 0.42, -0.02), 0.045, 0.014), (v3(s * 0.275, 0.43, -0.02), 0.045, 0.016), (v3(s * 0.285, 0.5, -0.02), 0.045, 0.018), (v3(s * 0.28, 0.655, -0.02), 0.04, 0.018)], Vec3::Z, &black);
                    self.k.eased(v3(s * 0.28, 0.668, 0.005), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.034, 0.013, 0.12), 0.008, &black);
                }
            }
            // a three-legged stool: old houses
            1 => {
                self.k.turned(Vec3::ZERO, &[(0.0, 0.4), (0.17, 0.4), (0.18, 0.41), (0.18, 0.435), (0.172, 0.444), (0.0, 0.438)], 18, [1.0; 2], &wd);
                for (x, z) in [(-0.1, -0.07), (0.1, -0.07), (0.0, 0.11)] {
                    self.k.tube(&[v3(x * 1.55, 0.0, z * 1.55), v3(x, 0.41, z)], 0.018, 8, &dark);
                }
            }
            // steel frame and a bent shell: schools, canteens
            8 => {
                let shell = if self.tone(2) == 0 { self.c.pale } else { Mat { layer: 115, ..cloth } };
                // (height, depth) along the shell from the front lip up the back
                let line = [(0.438f32, 0.225f32), (0.452, 0.2), (0.446, 0.08), (0.44, -0.08), (0.452, -0.165), (0.5, -0.205), (0.62, -0.215), (0.74, -0.235), (0.82, -0.26)];
                let us = [-1.0f32, -0.8, -0.35, 0.0, 0.35, 0.8, 1.0];
                let vs: Vec<f32> = (0..line.len()).map(|i| i as f32).collect();
                for t in [0.0f32, 0.009] {
                    let p = |u: f32, v: f32| {
                        let (i, k) = ((v as usize).min(line.len() - 2), v - (v as usize).min(line.len() - 2) as f32);
                        let (a, b) = (line[i], line[i + 1]);
                        let (y, z) = (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k);
                        let back = ((v - 3.0) / 2.5).clamp(0.0, 1.0);
                        let w = 0.215 - 0.035 * ((v - 4.0).abs() < 1.2) as i32 as f32 * (1.2 - (v - 4.0).abs()) - 0.02 * (v - 6.0).max(0.0) * 0.5;
                        let curl = u * u * 0.028;
                        v3(u * w, y + curl * (1.0 - back) - t * (1.0 - back), z + curl * back - t * back)
                    };
                    self.k.sheet(&us, &vs, t > 0.0, &shell, 1.0, p, |u, v| [u * 0.21, v * 0.1]);
                }
                for s in [-1.0f32, 1.0] {
                    self.k.tube(&[v3(s * 0.2, 0.0, 0.2), v3(s * 0.165, 0.432, 0.14), v3(s * 0.165, 0.432, -0.13), v3(s * 0.205, 0.0, -0.24)], 0.0105, 8, &metal);
                    for z in [0.2, -0.24] {
                        self.k.post(v3(s * 0.2025, 0.0, z), 0.014, 0.0, 0.02, 8, &dark, false);
                    }
                }
                self.k.tube(&[v3(-0.165, 0.428, 0.1), v3(0.165, 0.428, 0.1)], 0.009, 7, &metal);
            }
            // a wooden dining chair: tapered legs, raked and bowed back, a solid or an upholstered seat
            _ => {
                let round = self.e == 3 || self.e == 4;
                for s in [-1.0f32, 1.0] {
                    if round {
                        self.k.turned(v3(s * 0.19, 0.0, 0.185), &[(0.013, 0.0), (0.017, 0.03), (0.012, 0.07), (0.019, 0.28), (0.014, 0.33), (0.021, 0.36), (0.021, 0.44)], 10, [1.0; 2], &wd);
                    } else {
                        self.k.leg(v3(s * 0.19, 0.44, 0.185), v3(s * 0.195, 0.0, 0.195), 0.038, 0.026, &wd);
                    }
                    // the back leg and the upright are one piece
                    self.k.sweep(&[(v3(s * 0.185, 0.0, -0.235), 0.026, 0.028), (v3(s * 0.185, 0.42, -0.195), 0.034, 0.036), (v3(s * 0.185, 0.55, -0.2), 0.034, 0.034), (v3(s * 0.19, 0.93, -0.275), 0.028, 0.022)], Vec3::X, &wd);
                    self.k.bx([s * 0.192 - 0.009, 0.385, -0.18], [s * 0.192 + 0.009, 0.44, 0.17], &wd);
                    if self.e < 5 || self.tone(2) == 0 {
                        self.k.lath(v3(s * 0.19, 0.19, -0.21), v3(s * 0.193, 0.19, 0.188), Vec3::X, 0.022, 0.016, &wd);
                    }
                }
                for z in [-0.195, 0.186] {
                    self.k.bx([-0.18, 0.385, z - 0.009], [0.18, 0.44, z + 0.009], &wd);
                }
                let from = self.k.m.vertices.len();
                if self.tier >= 2 {
                    self.k.eased(v3(0.0, 0.446, 0.005), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.21, 0.008, 0.215), 0.004, &wd);
                    self.k.pad([-0.203, 0.45, -0.195], [0.203, 0.492, 0.21], 0.02, 0.014, 59, &cloth);
                } else {
                    self.k.eased(v3(0.0, 0.451, 0.005), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.212, 0.012, 0.218), 0.006, &wd);
                }
                self.k.warp(from, |p| v3(p.x * (0.93 + 0.32 * (p.z + 0.2).min(0.4) * 0.5), p.y, p.z));
                let rail = |f: &mut F, y: f32, h: f32, t: f32| {
                    let z = -0.2 - (y - 0.55).max(0.0) * 0.197;
                    let pts: Vec<_> = (0..5).map(|i| { let u = i as f32 * 0.5 - 1.0; (v3(u * 0.186, y, z - 0.026 * (1.0 - u * u)), h, t) }).collect();
                    f.k.sweep(&pts, v3(0.0, 1.0, -0.19), &wd);
                };
                let style = if self.e < 5 { 1 } else { self.tone(3) };
                rail(self, 0.88, if style == 0 { 0.1 } else { 0.07 }, 0.019);
                match style {
                    0 => {
                        rail(self, 0.75, 0.045, 0.015);
                        rail(self, 0.64, 0.045, 0.015);
                    }
                    1 => {
                        rail(self, 0.53, 0.035, 0.016);
                        for i in 0..5 {
                            let u = -0.66 + 0.33 * i as f32;
                            let z = |y: f32| -0.2 - (y - 0.55f32).max(0.0) * 0.197 - 0.026 * (1.0 - u * u);
                            if round {
                                self.k.turned_between(v3(u * 0.186, 0.53, z(0.53)), v3(u * 0.186, 0.87, z(0.87)), &[(0.006, 0.0), (0.0095, 0.35), (0.006, 0.7), (0.0055, 1.0)], 7, &wd);
                            } else {
                                self.k.sweep(&[(v3(u * 0.186, 0.53, z(0.53)), 0.026, 0.01), (v3(u * 0.186, 0.86, z(0.86)), 0.026, 0.01)], Vec3::X, &wd);
                            }
                        }
                    }
                    _ => {
                        let from = self.k.m.vertices.len();
                        self.k.pad([-0.165, 0.56, -0.02], [0.165, 0.85, 0.02], 0.016, 0.008, 63, &cloth);
                        self.k.warp(from, |p| v3(p.x, p.y, p.z - 0.2 - (p.y - 0.55).max(0.0) * 0.197 - 0.026 * (1.0 - (p.x / 0.186).powi(2))));
                    }
                }
            }
        }
    }

    pub fn pot(&mut self, c: Vec3, r: f32, h: f32, m: &Mat) {
        self.k.turned(c, &[(r * 0.58, 0.0), (r * 0.62, h * 0.02), (r * 0.92, h * 0.22), (r, h * 0.42), (r * 0.88, h * 0.63), (r * 0.56, h * 0.84), (r * 0.56, h * 0.9), (r * 0.7, h * 0.98), (r * 0.66, h), (r * 0.52, h * 0.93), (0.0, h * 0.8)], 12, [1.0; 2], m);
    }

    pub fn table_lamp(&mut self, at: Vec3) {
        let (metal, linen, cloth) = (self.c.metal, self.c.linen, self.c.cloth);
        if self.e < 4 {
            self.k.turned(at, &[(0.05, 0.0), (0.05, 0.015), (0.012, 0.03), (0.012, 0.09), (0.03, 0.1)], 8, [1.0; 2], &metal);
            self.k.post(at, 0.011, 0.1, 0.2, 10, &linen, true);
            self.wick(at + Vec3::Y * 0.205, 0.036);
        } else if self.e == 4 {
            self.k.turned(at, &[(0.06, 0.0), (0.05, 0.02), (0.02, 0.06), (0.06, 0.12), (0.04, 0.17)], 10, [1.0; 2], &metal);
            self.lit.push((at + Vec3::Y * 0.26, 0.6));
            self.k.turned(at, &[(0.03, 0.17), (0.055, 0.24), (0.028, 0.34), (0.028, 0.38)], 14, [1.0; 2], &lampshade([0.95, 0.84, 0.62]));
        } else {
            // a glazed or a turned wooden foot, a stem with its bulb holder, a lined drum
            let foot = if self.tone(2) == 0 { self.c.wood } else { Mat { layer: 70, ..cloth } };
            self.k.turned(at, &[(0.0, 0.001), (0.058, 0.001), (0.06, 0.008), (0.05, 0.014), (0.03, 0.022), (0.046, 0.05), (0.058, 0.09), (0.05, 0.135), (0.022, 0.17), (0.014, 0.185)], 16, [1.0; 2], &foot);
            self.k.post(at, 0.007, 0.18, 0.27, 7, &metal, false);
            self.lit.push((at + Vec3::Y * 0.3, 1.0));
            self.k.turned(at, &[(0.015, 0.235), (0.015, 0.265), (0.027, 0.3), (0.0, 0.335)], 9, [1.0; 2], &plain([0.95, 0.92, 0.84], 0.4));
            let lining = lampshade([0.93, 0.87, 0.76]);
            let from = self.k.m.vertices.len();
            self.k.turned(at, &[(0.128, 0.222), (0.13, 0.218), (0.132, 0.222), (0.118, 0.29), (0.107, 0.345), (0.096, 0.4), (0.094, 0.404), (0.092, 0.4), (0.128, 0.222)], 20, [1.0; 2], &lining);
            self.glow(from, at.y + 0.3, 0.115);
        }
    }

    // -------------------------------------------------------------- sleeping

    pub fn bed(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let (wd, dark, cloth, cloth2, linen, metal, iron) = (self.c.wood, self.c.dark, self.c.cloth, self.c.cloth2, self.c.linen, self.c.metal, self.c.iron);
        let base = 0.3;
        let poster = self.e == 3 && self.tier >= 2 && self.w > 1.3 || self.e == 2 && self.tier >= 3;
        if self.e == 4 {
            // cast-iron and brass bedstead
            for (z, top) in [(-d + 0.02, 1.2), (d - 0.02, 0.85)] {
                for s in [-1.0f32, 1.0] {
                    self.k.post(v3(s * (w - 0.03), 0.0, z), 0.022, 0.0, top, 8, &iron, false);
                    self.k.turned(v3(s * (w - 0.03), top, z), &[(0.0, 0.0), (0.035, 0.03), (0.025, 0.06), (0.0, 0.075)], 10, [1.0; 2], &metal);
                }
                self.k.tube(&[v3(-w + 0.03, top - 0.05, z), v3(w - 0.03, top - 0.05, z)], 0.014, 6, &metal);
                self.k.tube(&[v3(-w + 0.03, 0.45, z), v3(w - 0.03, 0.45, z)], 0.012, 6, &iron);
                let n = (self.w / 0.17) as i32;
                for i in 1..n {
                    let x = -w + self.w * i as f32 / n as f32;
                    self.k.tube(&[v3(x, 0.45, z), v3(x, top - 0.05, z)], 0.007, 5, &iron);
                }
            }
            for s in [-1.0f32, 1.0] {
                self.k.bx([s * (w - 0.03) - 0.015, 0.24, -d], [s * (w - 0.03) + 0.015, 0.3, d], &iron);
            }
        } else if poster {
            let ph = 2.05;
            for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0f32, 1.0f32)] {
                self.k.turned(v3(sx * (w - 0.04), 0.0, sz * (d - 0.04)), &[(0.045, 0.0), (0.045, 0.6), (0.03, 0.66), (0.045, 0.8), (0.026, 1.2), (0.03, ph)], 8, [1.0; 2], &dark);
            }
            self.k.bx([-w, 0.2, -d], [w, 0.38, d], &wd);
            self.k.bx([-w, 0.3, -d], [w, 1.25, -d + 0.04], &dark);
            // tester with a valance, curtains gathered at the head
            self.k.bx([-w, ph, -d], [w, ph + 0.06, d], &dark);
            self.k.drape(-w, w, d - 0.01, ph, ph - 0.22, 0.05, &cloth);
            for s in [-1.0f32, 1.0] {
                let mut side = Kb::default();
                side.drape(-d, d, 0.0, ph, ph - 0.22, 0.05, &cloth);
                side.drape(d - 0.42, d - 0.03, 0.0, ph, 0.12, 0.07, &cloth);
                self.k.place(&side, v3(s * (w - 0.01), 0.0, 0.0), FRAC_PI_2);
            }
        } else if self.e < 3 {
            self.legs(self.w, self.d, 0.45, 0.08, &dark);
            self.k.bx([-w, 0.2, -d + 0.02], [w, 0.34, d - 0.02], &wd);
            self.k.bx([-w, 0.3, -d], [w, 0.8, -d + 0.05], &wd);
            self.k.bx([-w, 0.3, d - 0.04], [w, 0.5, d], &wd);
        } else {
            // a platform on short legs with a padded, a channelled or a panelled headboard
            self.legs(self.w - 0.1, self.d - 0.1, 0.16, 0.05, &dark);
            let style = self.r.int(0, 2);
            let frame = if style == 0 { cloth } else { wd };
            for s in [-1.0f32, 1.0] {
                self.k.eased(v3(s * (w - 0.0125), 0.235, 0.02), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.0125, 0.075, d - 0.03), 0.006, &frame);
            }
            self.k.eased(v3(0.0, 0.235, d - 0.0125), [Vec3::X, Vec3::Y, Vec3::Z], v3(w, 0.075, 0.0125), 0.006, &frame);
            self.k.bx([-w + 0.02, 0.24, -d + 0.05], [w - 0.02, 0.27, d - 0.02], &dark);
            let hw = w + 0.02;
            match style {
                0 => {
                    let n = (hw * 2.0 / 0.19).round() as usize;
                    self.k.bx([-hw, 0.1, -d], [hw, 1.06, -d + 0.03], &cloth);
                    for i in 0..n {
                        let (a, b) = (-hw + hw * 2.0 * i as f32 / n as f32, -hw + hw * 2.0 * (i + 1) as f32 / n as f32);
                        self.k.pad([a, 0.3, -d + 0.02], [b, 1.08, -d + 0.085], 0.03, 0.0, 43, &cloth);
                    }
                }
                1 => {
                    self.k.bx([-hw, 0.1, -d], [hw, 1.0, -d + 0.022], &wd);
                    self.k.moulded(-hw, hw, 0.32, 0.99, -d + 0.022, &[(0.0, 0.0), (0.0, 0.016), (0.002, 0.018), (0.09, 0.018), (0.094, 0.006)], &wd, &wd);
                    self.k.eased(v3(0.0, 1.012, -d + 0.03), [Vec3::X, Vec3::Y, Vec3::Z], v3(hw + 0.012, 0.014, 0.03), 0.006, &wd);
                }
                _ => {
                    // rails between two posts
                    for s in [-1.0f32, 1.0] {
                        self.k.leg(v3(s * (hw - 0.025), 1.06, -d + 0.03), v3(s * (hw - 0.025), 0.0, -d + 0.03), 0.05, 0.04, &wd);
                    }
                    for i in 0..4 {
                        let y = 0.98 - 0.15 * i as f32;
                        self.k.bx([-hw + 0.04, y - 0.055, -d + 0.02], [hw - 0.04, y + 0.055, -d + 0.042], &wd);
                    }
                }
            }
        }
        let (z0, z1) = (-d + if self.e >= 5 { 0.09 } else { 0.06 }, d - 0.04);
        let top = 0.51;
        let ticking = plain(shade([0.84, 0.83, 0.79], 1.0), 0.95);
        self.k.pad([-w + 0.035, base - 0.03, z0], [w - 0.035, top, z1], 0.05, 0.006, 59, &ticking);
        let seed = self.wob();
        // a fitted sheet, the bed clothes over it, and their sheet turned down at the pillows
        self.k.cover(w - 0.028, top + 0.008, z0 + 0.02, z0 + 0.7, 0.16, 0.0, 0.05, 0.002, seed, &linen);
        let turned = z0 + self.r.range([0.52, 0.62]);
        let (thick, drop) = if self.e >= 5 { (0.02, self.r.range([0.27, 0.32])) } else { (0.009, 0.24) };
        let spread = if self.e >= 5 && self.r.chance(0.5) { Mat { col: linen.col * 0.94, ..linen } } else { cloth };
        self.k.cover(w + 0.008, top + 0.045 + thick, turned, z1 + 0.012, drop, if self.e >= 4 && !poster { 0.24 } else { 0.0 }, 0.055, thick, seed + 2.0, &spread);
        self.k.cover(w + 0.012, top + 0.056 + thick, turned - 0.03, turned + 0.2, drop - 0.05, 0.0, 0.055, thick * 0.5, seed + 4.0, &linen);
        if self.tier >= 2 {
            // a blanket across the foot
            let zt = z1 - self.d * self.r.range([0.25, 0.31]);
            self.k.cover(w + 0.018, top + 0.063 + thick, zt, zt + 0.42, drop - 0.03, 0.0, 0.055, 0.008, seed + 7.0, &cloth2);
        }
        let n = if self.w > 1.25 { 2 } else { 1 };
        let pw = (self.w - 0.1) / n as f32;
        for i in 0..n {
            let x = -w + 0.05 + pw * (i as f32 + 0.5);
            let (q, s) = (self.r.range([-0.05, 0.05]), self.wob());
            let lying = Quat::from_rotation_y(q) * Quat::from_rotation_x(-FRAC_PI_2 + 0.13);
            self.k.pillow(v3(x, top + 0.075, z0 + 0.27), lying, pw.min(0.72) - 0.03, 0.46, 0.17, s, &linen, None);
            if self.e >= 5 && self.tier >= 2 {
                // a second one propped on the headboard
                let (q, s) = (self.r.range([-0.06, 0.06]), self.wob());
                self.k.pillow(v3(x, top + 0.24, z0 + 0.14), Quat::from_rotation_y(q) * Quat::from_rotation_x(-0.5), pw.min(0.72) - 0.05, 0.44, 0.17, s, &linen, None);
                if self.w > 1.25 {
                    let s = self.wob();
                    self.k.pillow(v3(x * 0.72, top + 0.2, z0 + 0.36), Quat::from_rotation_y(-0.12 * x.signum()) * Quat::from_rotation_x(-0.62), 0.42, 0.42, 0.15, s, &cloth2, Some(&Mat { col: cloth2.col * 0.8, ..cloth2 }));
                }
            }
        }
    }

    fn crib(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let (wd, linen) = (self.c.pale, self.c.linen);
        self.legs(self.w, self.d, 0.95, 0.045, &wd);
        self.k.soft([-w + 0.03, 0.35, -d + 0.03], [w - 0.03, 0.5, d - 0.03], 0.04, &linen);
        for y in [0.3, 0.92] {
            for s in [-1.0f32, 1.0] {
                self.k.bx([s * (w - 0.02) - 0.012, y, -d], [s * (w - 0.02) + 0.012, y + 0.04, d], &wd);
                self.k.bx([-w, y, s * (d - 0.02) - 0.012], [w, y + 0.04, s * (d - 0.02) + 0.012], &wd);
            }
        }
        for i in 1..14 {
            let z = -d + self.d * i as f32 / 14.0;
            for s in [-1.0f32, 1.0] {
                self.k.bx([s * (w - 0.02) - 0.007, 0.32, z - 0.007], [s * (w - 0.02) + 0.007, 0.93, z + 0.007], &wd);
            }
        }
    }

    fn pallet_bed(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let straw = Mat::new(M_THATCH, [0.74, 0.62, 0.34]);
        let (cloth, linen) = (self.c.cloth, self.c.linen);
        self.k.soft([-w, 0.0, -d], [w, 0.14, d], 0.06, &straw);
        self.k.soft([-w + 0.05, 0.1, -d + 0.05], [w - 0.05, 0.2, d - 0.05], 0.05, &plain([0.66, 0.57, 0.4], 1.0));
        self.k.soft([-w + 0.02, 0.1, -d + 0.6], [w - 0.02, 0.235, d - 0.02], 0.05, &cloth);
        self.k.soft([-w + 0.15, 0.17, -d + 0.08], [w - 0.15, 0.29, -d + 0.4], 0.055, &linen);
    }

    /// A panelled cupboard bed, its head boxed in, with curtains.
    fn box_bed(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h.max(1.6));
        let (wd, dark, cloth, linen) = (self.c.wood, self.c.dark, self.c.cloth, self.c.linen);
        self.k.bx([-w, 0.0, -d], [w, h, -d + 0.04], &dark);
        for s in [-1.0f32, 1.0] {
            let x = s * (w - 0.02);
            self.k.bx([x - 0.02, 0.0, -d], [x + 0.02, h, -d + 0.75], &wd);
            self.k.bx([x - 0.02, 0.0, -d + 0.75], [x + 0.02, 0.62, d], &wd);
            self.k.bx([x - 0.035, 0.0, d - 0.07], [x + 0.035, h, d], &dark);
        }
        self.k.bx([-w - 0.04, h, -d], [w + 0.04, h + 0.05, d + 0.04], &dark);
        self.k.bx([-w, 0.12, d - 0.04], [w, 0.5, d], &wd);
        self.k.bx([-w, h - 0.16, d - 0.03], [w, h, d], &wd);
        self.k.soft([-w + 0.05, 0.3, -d + 0.05], [w - 0.05, 0.56, d - 0.05], 0.06, &linen);
        self.k.soft([-w + 0.04, 0.4, -d + 0.65], [w - 0.04, 0.63, d - 0.05], 0.07, &cloth);
        self.k.soft([-w + 0.15, 0.54, -d + 0.08], [w - 0.15, 0.7, -d + 0.5], 0.075, &linen);
        for s in [-1.0f32, 1.0] {
            let mut c = Kb::default();
            c.drape(-0.3, 0.05, 0.0, h - 0.02, 0.4, 0.06, &cloth);
            self.k.place(&c, v3(s * (w - 0.03), 0.0, 0.0), FRAC_PI_2);
        }
    }

    fn pod(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (white, grey) = (plain([0.86, 0.87, 0.88], 0.45), plain([0.32, 0.35, 0.38], 0.6));
        let (cloth, linen) = (self.c.cloth, self.c.linen);
        self.k.soft([-w, 0.0, -d], [w, 0.38, d], 0.06, &white);
        self.k.soft([-w, h - 0.1, -d], [w, h, d], 0.045, &white);
        self.k.soft([-w, 0.3, -d], [-w + 0.06, h - 0.05, d], 0.03, &white);
        self.k.soft([w - 0.06, 0.3, -d], [w, h - 0.05, d * 0.1], 0.03, &white);
        self.k.bx([-w + 0.02, 0.3, -d], [w - 0.02, h - 0.05, -d + 0.05], &grey);
        self.k.soft([-w + 0.07, 0.36, -d + 0.06], [w - 0.07, 0.5, d - 0.04], 0.05, &linen);
        self.k.soft([-w + 0.07, 0.42, -d + 0.65], [w - 0.07, 0.54, d - 0.04], 0.05, &cloth);
        self.k.soft([-w + 0.15, 0.48, -d + 0.1], [w - 0.15, 0.6, -d + 0.45], 0.05, &linen);
    }

    pub fn hospital_bed(&mut self) {
        if self.e < 5 {
            return self.bed();
        }
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let (white, blue) = (plain([0.82, 0.83, 0.83], 0.4), plain([0.56, 0.65, 0.7], 0.95));
        let (metal, linen, iron, grey) = (self.c.metal, self.c.linen, self.c.iron, plain([0.48, 0.52, 0.55], 0.5));
        // wheeled base, lifting arms, the platform in sections with its head raised
        self.k.eased(v3(0.0, 0.2, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w - 0.14, 0.035, d - 0.28), 0.012, &grey);
        for z in [-1.0f32, 1.0] {
            self.k.bx([-w + 0.08, 0.15, z * (d - 0.24) - 0.03], [w - 0.08, 0.2, z * (d - 0.24) + 0.03], &grey);
            for x in [-1.0f32, 1.0] {
                let c = v3(x * (w - 0.1), 0.0, z * (d - 0.24));
                self.k.post(c, 0.018, 0.11, 0.2, 9, &metal, false);
                for s in [-0.022f32, 0.006] {
                    self.k.turned_between(c + v3(s, 0.062, 0.02), c + v3(s + 0.016, 0.062, 0.02), &[(0.0, 0.0), (0.058, 0.0), (0.062, 0.2), (0.062, 0.8), (0.058, 1.0), (0.0, 1.0)], 16, &iron);
                }
                self.k.bx([c.x - 0.012, 0.06, c.z - 0.02], [c.x + 0.012, 0.13, c.z + 0.04], &grey);
            }
            for x in [-0.16f32, 0.16] {
                self.k.lath(v3(x, 0.22, z * 0.55), v3(x, 0.44, z * 0.28), Vec3::X, 0.05, 0.03, &metal);
            }
        }
        self.k.bx([-w + 0.05, 0.42, -d + 0.08], [w - 0.05, 0.46, d - 0.08], &grey);
        // head and foot boards with a hand hold
        for (z, t, h) in [(-d + 0.025, 0.02, 0.98), (d - 0.025, 0.02, 0.86)] {
            self.k.pad([-w + 0.015, 0.42, z - t], [w - 0.015, h, z + t], 0.018, 0.0, 63, &white);
            self.k.pad([-w + 0.16, 0.5, z - t - 0.003], [w - 0.16, h - 0.14, z + t + 0.003], 0.012, 0.0, 63, &blue);
            self.k.tube(&[v3(-0.2, h - 0.02, z), v3(-0.18, h + 0.035, z), v3(0.18, h + 0.035, z), v3(0.2, h - 0.02, z)], 0.012, 8, &white);
        }
        let hinge = -d + 0.85;
        let raise = |k: &mut Kb, from: usize, a: f32| k.warp(from, |p| if p.z < hinge { let (y, z) = (p.y - 0.47, p.z - hinge); v3(p.x, 0.47 + y * a.cos() - z * a.sin(), hinge + z * a.cos() + y * a.sin()) } else { p });
        let a = self.r.range([0.12, 0.5]);
        let from = self.k.m.vertices.len();
        self.k.pad([-w + 0.05, 0.47, hinge], [w - 0.05, 0.62, d - 0.07], 0.04, 0.0, 59, &linen);
        self.k.pad([-w + 0.05, 0.47, -d + 0.07], [w - 0.05, 0.62, hinge + 0.005], 0.04, 0.0, 59, &linen);
        let seed = self.wob();
        let pw = 0.66f32.min(self.w - 0.2);
        self.k.pillow(v3(0.0, 0.69, -d + 0.33), Quat::from_rotation_x(-FRAC_PI_2 + 0.1), pw, 0.44, 0.16, seed, &linen, None);
        raise(&mut self.k, from, a);
        // a cellular blanket, its sheet turned over it
        self.k.cover(w - 0.03, 0.645, hinge + 0.12, d - 0.06, 0.2, 0.0, 0.045, 0.009, seed + 1.0, &blue);
        self.k.cover(w - 0.026, 0.655, hinge + 0.06, hinge + 0.27, 0.17, 0.0, 0.045, 0.006, seed + 2.0, &linen);
        // side rails: a bent hoop with bars, one side let down
        let down = self.r.int(0, 1) as usize;
        for (i, s) in [-1.0f32, 1.0].into_iter().enumerate() {
            let (x, y) = (s * (w + 0.005), if i == down { 0.3 } else { 0.56 });
            self.k.tube(&[v3(x, y, -d + 0.42), v3(x, y + 0.3, -d + 0.46), v3(x, y + 0.3, 0.2), v3(x, y, 0.26), v3(x, y, -d + 0.42)], 0.0125, 8, &metal);
            for z in 0..3 {
                let z = -d + 0.7 + 0.24 * z as f32;
                self.k.tube(&[v3(x, y, z), v3(x, y + 0.3, z)], 0.007, 7, &metal);
            }
        }
        // a drip at the head, its line down to the bed
        let p = v3(w - 0.03, 0.0, -d + 0.03);
        self.k.tube(&[p + Vec3::Y * 0.4, p + Vec3::Y * 1.9], 0.009, 8, &metal);
        self.k.tube(&[p + v3(-0.1, 1.94, 0.0), p + v3(-0.08, 1.89, 0.0), p + v3(0.0, 1.9, 0.0)], 0.005, 6, &metal);
        self.k.pad([p.x - 0.15, 1.62, p.z - 0.02], [p.x - 0.04, 1.86, p.z + 0.02], 0.014, 0.006, 63, &plain([0.8, 0.85, 0.86], 0.25));
        self.k.post(v3(p.x - 0.095, 0.0, p.z), 0.011, 1.5, 1.6, 9, &plain([0.8, 0.85, 0.86], 0.25), true);
        self.k.cord(&[v3(p.x - 0.095, 1.5, p.z), v3(p.x - 0.09, 1.1, p.z + 0.06), v3(p.x - 0.12, 0.8, p.z + 0.3), v3(0.2, 0.72, hinge + 0.02)], 0.0025, &plain([0.82, 0.84, 0.84], 0.3));
    }

    // -------------------------------------------------------------- storage

    fn drawers(&mut self, cols: usize, rows: usize, bedside: bool) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark, metal) = (self.c.wood, self.c.dark, self.c.metal);
        let leg = if self.e == 5 || self.e == 3 { 0.14 } else { 0.07 };
        self.legs(self.w, self.d, leg, 0.05, &dark);
        self.k.bx([-w + 0.01, leg, -d], [w - 0.01, h - 0.022, d - 0.022], &wd);
        self.k.eased(v3(0.0, h - 0.011, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w + 0.008, 0.011, d), 0.005, &if self.e < 5 { dark } else { wd });
        self.fronts(-w + 0.012, w - 0.012, leg + 0.004, h - 0.026, d - 0.022, cols, rows, true, &wd);
        if bedside {
            let x = self.r.range([-0.02, 0.04]);
            self.table_lamp(v3(x, h, -d + 0.14));
            let near = v3(-w + 0.12, h, d - 0.13);
            match self.r.int(0, 2) {
                0 => {
                    self.book_pile(near, 2);
                    self.tumbler(v3(w - 0.07, h, d - 0.09));
                }
                1 => {
                    self.open_book(near + v3(0.05, 0.0, 0.02), 0.3);
                    if self.e >= 5 { self.mug(v3(w - 0.07, h, 0.02), 0.8) } else { self.candle(v3(w - 0.07, h, 0.02)) }
                }
                _ => {
                    if self.e >= 5 && !self.analog { self.mobile(near, 0.4) } else { self.notebook(near, 0.3) }
                    self.photo(v3(w - 0.09, h, -0.02), -0.4, 0.11, 0.15);
                }
            }
            self.socket(w + 0.12, 0.3, -d, Some(&[v3(w + 0.04, 0.02, -d + 0.04), v3(w + 0.012, 0.3, -d + 0.02), v3(w + 0.01, h + 0.004, -d + 0.03), v3(0.04, h + 0.004, -d + 0.09)]));
        } else {
            // a looking glass, flowers, a box and whatever was in the pockets
            let mw = 0.17;
            let k = self.apart(|f| f.k.moulded(-mw, mw, 0.0, 0.46, 0.0, &[(0.0, -0.012), (0.0, 0.004), (0.004, 0.008), (0.02, 0.008), (0.026, 0.002)], &if f.e < 5 { metal } else { dark }, &bright([0.8, 0.83, 0.84], 0.08)));
            self.k.place_q(&k, v3(0.0, h, -d + 0.11), Quat::from_rotation_x(-0.17));
            self.vase(v3(w * 0.66, h, -d + 0.15), 0.2);
            self.k.eased(v3(-w * 0.62, h + 0.04, -0.03), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.11, 0.028, 0.075), 0.005, &dark);
            self.k.eased(v3(-w * 0.62, h + 0.076, -0.03), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.114, 0.0075, 0.079), 0.004, &dark);
            self.photo(v3(-w * 0.28, h, -0.06), 0.25, 0.13, 0.17);
            let glass = clear_glass();
            self.bottle(v3(w * 0.36, h, 0.03), 0.02, 0.09, &glass, [0.8, 0.77, 0.7], [0.6, 0.52, 0.36]);
            self.bottle(v3(w * 0.44, h, 0.07), 0.016, 0.12, &plain([0.72, 0.62, 0.55], 0.3), [0.86, 0.84, 0.8], [0.2, 0.2, 0.2]);
        }
    }

    fn filing(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let m = if self.e < 5 { self.c.wood } else { plain([[0.5, 0.52, 0.52], [0.62, 0.6, 0.55], [0.26, 0.28, 0.29]][self.tone(3)], 0.45) };
        self.k.bx([-w, 0.03, -d], [w, h, d - 0.02], &m);
        self.k.bx([-w + 0.015, 0.0, -d + 0.01], [w - 0.015, 0.03, d - 0.04], &self.c.iron.clone());
        self.fronts(-w + 0.006, w - 0.006, 0.045, h - 0.02, d - 0.02, 1, 4, true, &m);
        // a card in its holder on every drawer, and what will not fit inside on top
        for j in 0..4 {
            let y = 0.045 + (h - 0.065) * (j as f32 + 0.8) / 4.0 - 0.075;
            self.k.moulded(-0.045, 0.045, y - 0.016, y + 0.016, d - 0.002, &[(0.0, 0.0), (0.0, 0.003), (0.003, 0.003), (0.0035, 0.001)], &self.c.metal.clone(), &plain([0.87, 0.85, 0.79], 0.8));
        }
        if self.bare {
            return;
        }
        match self.r.int(0, 3) {
            0 => self.little_plant(v3(-w * 0.4, h, 0.0)),
            1 => self.papers(v3(0.0, h, 0.02), 0.12, 0.05),
            2 => self.parcel([-w * 0.7, h, -d + 0.08], [w * 0.7, h + 0.22, d - 0.14]),
            _ => self.book_pile(v3(0.02, h, 0.0), 3),
        }
    }

    fn wardrobe(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let modern = self.e >= 5;
        let m = if modern && self.r.chance(0.5) { plain([0.82, 0.81, 0.78], 0.5) } else { self.c.wood };
        let dark = self.c.dark;
        self.k.bx([-w, 0.08, -d], [w, h - 0.03, d - 0.024], &m);
        self.k.bx([-w + 0.02, 0.0, -d], [w - 0.02, 0.08, d - 0.06], &if modern { m } else { dark });
        if modern {
            self.k.bx([-w, h - 0.03, -d], [w, h, d - 0.004], &m);
            self.fronts(-w + 0.002, w - 0.002, 0.082, h - 0.034, d - 0.024, (self.w / 0.55).round().max(2.0) as usize, 1, false, &m);
        } else {
            // a moulded cornice and plinth, doors over a drawer
            for (o, y, t) in [(0.012, h - 0.075, 0.022), (0.03, h - 0.053, 0.018), (0.05, h - 0.035, 0.02), (0.062, h - 0.015, 0.015)] {
                self.k.eased(v3(0.0, y + t * 0.5, (o - 0.02) * 0.5), [Vec3::X, Vec3::Y, Vec3::Z], v3(w + o, t * 0.5, d + (o - 0.02) * 0.5), 0.005, &dark);
            }
            self.k.eased(v3(0.0, 0.095, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w + 0.012, 0.014, d - 0.004), 0.006, &dark);
            self.fronts(-w + 0.02, w - 0.02, 0.115, 0.42, d - 0.024, 1, 1, true, &m);
            self.fronts(-w + 0.02, w - 0.02, 0.435, h - 0.085, d - 0.024, 2, 1, false, &m);
        }
        // what is kept on top
        if self.bare {
            return;
        }
        match self.r.int(0, 3) {
            0 => {
                let c = plain(self.any(&[[0.34, 0.25, 0.19], [0.22, 0.27, 0.31], [0.4, 0.36, 0.3]]), 0.6);
                self.k.pad([-w * 0.7, h, -d + 0.08], [w * 0.05, h + 0.2, d - 0.1], 0.024, 0.0, 59, &c);
                self.k.tube(&[v3(-w * 0.45, h + 0.1, d - 0.1), v3(-w * 0.44, h + 0.1, d - 0.07), v3(-w * 0.24, h + 0.1, d - 0.07), v3(-w * 0.23, h + 0.1, d - 0.1)], 0.008, 8, &self.c.dark.clone());
            }
            1 => {
                for (x, y, k) in [(-w * 0.5, 0.0, 1.0f32), (-w * 0.5, 0.19, 0.86), (w * 0.35, 0.0, 1.0)] {
                    self.parcel([x - 0.17 * k, h + y, -d + 0.1], [x + 0.17 * k, h + y + 0.185, d - 0.12]);
                }
            }
            2 => self.folded(v3(w * 0.3, h, 0.0), 0.0, 0.42, 0.36, 3),
            _ => {}
        }
    }

    fn chest(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark, iron) = (self.c.wood, self.c.dark, self.c.iron);
        let hb = h * 0.68;
        self.k.bx([-w, 0.04, -d], [w, hb, d], &wd);
        self.legs(self.w, self.d, 0.06, 0.08, &dark);
        // a lid with a rounded top, bound with iron straps
        let n = 6;
        let p = |a: f32| ((h - hb) * a.sin(), -d * a.cos());
        let r = 0.012;
        for i in 0..n {
            let ((ya, za), (yb, zb)) = (p(PI * i as f32 / n as f32), p(PI * (i + 1) as f32 / n as f32));
            let nn = v3(0.0, zb - za, ya - yb).normalize();
            self.k.quad_uv([v3(-w - r, hb + ya, za), v3(w + r, hb + ya, za), v3(w + r, hb + yb, zb), v3(-w - r, hb + yb, zb)], [[0.0, za], [self.w, za], [self.w, zb], [0.0, zb]], nn, &wd, [1.0; 4]);
            for s in [-1.0f32, 1.0] {
                self.k.tri_uv([v3(s * (w + r), hb, 0.0), v3(s * (w + r), hb + ya, za), v3(s * (w + r), hb + yb, zb)], [[0.0, 0.0], [za, ya], [zb, yb]], v3(s, 0.0, 0.0), &dark);
                let x = s * w * 0.62;
                self.k.quad_uv([v3(x - 0.02, hb + ya + 0.005, za * 1.01), v3(x + 0.02, hb + ya + 0.005, za * 1.01), v3(x + 0.02, hb + yb + 0.005, zb * 1.01), v3(x - 0.02, hb + yb + 0.005, zb * 1.01)], [[0.0; 2]; 4], nn, &iron, [1.0; 4]);
            }
        }
        for s in [-1.0f32, 1.0] {
            let x = s * w * 0.62;
            self.k.bx([x - 0.02, 0.04, d], [x + 0.02, hb, d + 0.006], &iron);
        }
        self.k.bx([-0.05, hb - 0.1, d], [0.05, hb + 0.02, d + 0.012], &iron);
    }

    pub fn shelves(&mut self, what: &str) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let steel = what == "goods" && self.e >= 5;
        if steel {
            return self.shop_bay();
        }
        let dark = self.c.dark;
        let m = if self.e >= 5 && (what == "stores" || self.tone(4) == 0) { plain([0.8, 0.78, 0.74], 0.55) } else { self.c.wood };
        let t = 0.022;
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * (w - t * 0.5) - t * 0.5, 0.0, -d], [s * (w - t * 0.5) + t * 0.5, h, d], &m);
        }
        self.k.bx([-w + t, 0.0, -d], [w - t, h, -d + 0.008], &if self.e < 5 { dark } else { m });
        self.k.bx([-w + t, h - t, -d], [w - t, h, d], &m);
        let foot = 0.08;
        self.k.bx([-w + t, 0.0, d - 0.045], [w - t, foot - t, d - 0.03], &m);
        if self.e < 5 && what != "stores" {
            for (o, y, k) in [(0.012, h - 0.03, 0.016), (0.026, h - 0.014, 0.018), (0.036, h + 0.004, 0.012)] {
                self.k.eased(v3(0.0, y + k * 0.5, o * 0.5), [Vec3::X, Vec3::Y, Vec3::Z], v3(w + o, k * 0.5, d + o * 0.5), 0.004, &m);
            }
        }
        // a wide case is made of bays with an upright between
        let bays = if what == "goods" { (self.w / 1.0).round().max(1.0) as usize } else { (self.w / 1.1).round().max(1.0) as usize };
        let n = if what == "books" { 5 } else { 4 };
        let step = (h - foot - t) / n as f32;
        for b in 1..bays {
            let x = -w + self.w * b as f32 / bays as f32;
            self.k.bx([x - t * 0.5, foot, -d + 0.008], [x + t * 0.5, h - t, d - 0.004], &m);
        }
        for i in 0..n {
            let y = foot + step * i as f32;
            self.k.bx([-w + t, y - t, -d + 0.008], [w - t, y, d - 0.004], &m);
            for b in 0..bays {
                let x0 = if b == 0 { -w + t } else { -w + self.w * b as f32 / bays as f32 + t * 0.5 } + 0.004;
                let x1 = if b + 1 == bays { w - t } else { -w + self.w * (b + 1) as f32 / bays as f32 - t * 0.5 } - 0.004;
                match what {
                    // storage boxes at the bottom
                    "books" if i == 0 && self.e >= 5 => {
                        let m = plain([[0.5, 0.45, 0.38], [0.36, 0.37, 0.38], [0.66, 0.61, 0.52]][self.tone(3)], 0.95);
                        let k = ((x1 - x0) / 0.36).round().max(1.0) as usize;
                        let bw = (x1 - x0) / k as f32;
                        for b in 0..k {
                            let (a, pull) = (x0 + bw * b as f32, self.r.range([0.012, 0.035]));
                            self.k.pad([a + 0.008, y, -d + 0.03], [a + bw - 0.008, y + step * 0.74, d - pull], 0.014, 0.0, 59, &m);
                            self.k.tube(&[v3(a + bw * 0.36, y + step * 0.52, d - pull), v3(a + bw * 0.38, y + step * 0.45, d - pull + 0.012), v3(a + bw * 0.62, y + step * 0.45, d - pull + 0.012), v3(a + bw * 0.64, y + step * 0.52, d - pull)], 0.005, 6, &dark);
                        }
                    }
                    "books" => {
                        // a shelf in three is part books, part things
                        let split = if self.r.chance(0.34) { self.r.range([0.58, 0.72]) } else { 1.0 };
                        self.books(x0, x0 + (x1 - x0) * split, y, -d + 0.03, d - 0.02, step - t - 0.02);
                        if split < 1.0 {
                            let at = v3(x0 + (x1 - x0) * (split + 1.0) * 0.5, y, d - 0.13);
                            match self.r.int(0, 3) {
                                0 => self.little_plant(at),
                                1 => self.photo(at, 0.15, 0.13, 0.17),
                                2 => {
                                    let m = plain(self.any(&super::clutter::GLAZE), 0.4);
                                    self.pot(at, 0.06, (step - t) * 0.6, &m);
                                }
                                _ => self.jug(at, 0.6, (step - t) * 0.55),
                            }
                        }
                    }
                    "stores" => self.larder(x0, x1, y, step - t, i),
                    _ => self.stock(x0, x1, y, -d + 0.02, d - 0.012, step - t, i),
                }
            }
        }
    }

    // -------------------------------------------------------------- sitting and tables

    pub fn sofa(&mut self) {
        // the sofa stands at the back of its body, a low table in front of it
        let w = self.w * 0.5;
        let (z0, z1) = (-self.d * 0.5, -self.d * 0.5 + 0.9f32.min(self.d));
        let (cloth, cloth2, wd, dark, linen, metal, china) = (self.c.cloth, self.c.cloth2, self.c.wood, self.c.dark, self.c.linen, self.c.metal, self.c.china);
        if self.e < 3 {
            // a settle: a high-backed bench with cushions
            self.k.bx([-w, 0.0, z0], [w, 1.15, z0 + 0.04], &wd);
            for s in [-1.0f32, 1.0] {
                self.k.bx([s * (w - 0.025) - 0.025, 0.0, z0], [s * (w - 0.025) + 0.025, 0.68, z0 + 0.58], &dark);
            }
            self.k.bx([-w, 0.08, z0], [w, 0.42, z0 + 0.55], &wd);
            self.k.soft([-w + 0.06, 0.41, z0 + 0.05], [w - 0.06, 0.5, z0 + 0.56], 0.04, &cloth);
        } else {
            let round = self.e < 5;
            let arm = if round { 0.2 } else { [0.17, 0.12, 0.2][self.tone(3)] };
            let base = self.apart(|f| f.legs(f.w - 0.1, 0.78, 0.13, 0.045, &dark));
            self.k.place(&base, v3(0.0, 0.0, (z0 + z1) * 0.5), 0.0);
            let cord = Mat { col: cloth.col * 0.78, ..cloth };
            // the frame: a rail under the seat, the back, the arms
            self.k.pad([-w + 0.02, 0.12, z0 + 0.02], [w - 0.02, 0.3, z1 - 0.03], 0.02, 0.0, 47, &cloth);
            let from = self.k.m.vertices.len();
            self.k.pad([-w + 0.03, 0.2, z0], [w - 0.03, 0.78, z0 + 0.15], 0.045, 0.0, 59, &cloth);
            let lean = |p: Vec3| p - Vec3::Z * ((p.y - 0.4).max(0.0) * 0.12);
            self.k.warp(from, |p| lean(p) + Vec3::Z * 0.04);
            for s in [-1.0f32, 1.0] {
                let (a, b) = (s * w, s * (w - arm));
                if round {
                    // a rolled arm with a scroll at its front
                    self.k.pad([a - s * 0.045, 0.12, z0 + 0.04], [b, 0.6, z1 - 0.02], 0.03, 0.0, 63, &cloth);
                    self.k.turned_between(v3(a - s * 0.095, 0.575, z0 + 0.06), v3(a - s * 0.095, 0.575, z1 - 0.012), &[(0.0, 0.0), (0.075, 0.004), (0.086, 0.03), (0.086, 0.97), (0.078, 0.992), (0.05, 1.0), (0.044, 0.993), (0.0, 0.996)], 18, &cloth);
                } else {
                    self.k.pad([a, 0.12, z0 + 0.03], [b, 0.6, z1], 0.042, 0.008, 59, &cloth);
                    // the welt round the front of the arm
                    let (p, q, o) = (a - s * 0.018, b + s * 0.018, z1 - 0.008);
                    self.k.cord(&[v3(p, 0.14, o), v3(p, 0.565, o), v3(a - s * 0.045, 0.588, o), v3(b + s * 0.045, 0.588, o), v3(q, 0.565, o), v3(q, 0.3, o)], 0.0045, &cord);
                }
            }
            let n = if self.w > 1.9 { 3 } else { 2 };
            let cw = (self.w - arm * 2.0) / n as f32;
            for i in 0..n {
                let x = -w + arm + cw * i as f32;
                let (a, b, f, y0, y1) = (x + 0.003, x + cw - 0.003, z1 - 0.012, 0.3, 0.445);
                self.k.pad([a, y0, z0 + 0.16], [b, y1, f], 0.032, 0.022, 59, &cloth);
                for y in [y0 + 0.012, y1 - 0.01] {
                    self.k.cord(&[v3(a + 0.006, y, z0 + 0.4), v3(a + 0.008, y, f - 0.03), v3(a + 0.034, y, f - 0.005), v3(b - 0.034, y, f - 0.005), v3(b - 0.008, y, f - 0.03), v3(b - 0.006, y, z0 + 0.4)], 0.0042, &cord);
                }
                // the back cushion slumps against the frame
                let (tilt, sag) = (self.r.range([-0.02, 0.02]), self.r.range([-0.015, 0.01]));
                let from = self.k.m.vertices.len();
                self.k.pad([a + 0.004, 0.43, z0 + 0.17], [b - 0.004, 0.86 + sag, z0 + 0.35], 0.06, 0.028, 61, &cloth);
                self.k.warp(from, |p| lean(p) - Vec3::Z * (p.y - 0.43) * 0.16 + Vec3::X * (p.y - 0.43) * tilt);
            }
            for (i, (x, m)) in [(-w + arm + 0.17, cloth2), (w - arm - 0.2, linen)].into_iter().enumerate() {
                let (yaw, seed, roll) = (self.r.range([0.05, 0.35]) * if i == 0 { 1.0 } else { -1.0 }, self.wob(), self.r.range([-0.12, 0.12]));
                let q = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-0.38) * Quat::from_rotation_z(roll);
                self.k.pillow(v3(x, 0.655, z0 + 0.42), q, 0.43, 0.43, 0.16, seed, &m, Some(&Mat { col: m.col * 0.82, ..m }));
            }
            if self.r.chance(0.45) {
                // a blanket over one arm
                let s = if self.r.chance(0.5) { 1.0f32 } else { -1.0 };
                let m = Mat { col: cloth2.col.lerp(linen.col, 0.45), ..cloth2 };
                let (z, yaw) = (z0 + self.r.range([0.42, 0.52]), if s > 0.0 { FRAC_PI_2 } else { -FRAC_PI_2 });
                self.throw(v3(s * (w - arm * 0.5 - if round { 0.01 } else { 0.0 }), if round { 0.63 } else { 0.585 }, z), yaw, arm + 0.012, 0.42, 0.34, 0.12, &m);
            }
        }
        // coffee table
        if self.d > 1.3 {
            let (a, b, zc) = (0.5f32.min(w * 0.5), z1 + 0.1, self.d * 0.5);
            let mid = (b + zc) * 0.5;
            let old = self.e < 5;
            if !old && self.r.chance(0.35) {
                self.k.eased(v3(0.0, 0.41, mid), [Vec3::X, Vec3::Y, Vec3::Z], v3(a, 0.006, (zc - b) * 0.5), 0.003, &clear_glass());
                for s in [-1.0f32, 1.0] {
                    // a hoop of bar at each end
                    let (x, z0, z1) = (s * a * 0.8, b + 0.04, zc - 0.04);
                    self.k.tube(&[v3(x, 0.39, z0), v3(x, 0.012, z0), v3(x, 0.012, z1), v3(x, 0.39, z1), v3(x, 0.39, z0)], 0.012, 8, &metal);
                }
                self.k.bx([-a * 0.8, 0.13, b + 0.05], [a * 0.8, 0.145, zc - 0.05], &wd);
            } else {
                let t = self.apart(|f| {
                    f.legs(a * 2.0 - 0.04, zc - b - 0.04, 0.39, 0.045, &wd);
                    f.k.bx([-a + 0.05, 0.33, -(zc - b) * 0.5 + 0.035], [a - 0.05, 0.39, (zc - b) * 0.5 - 0.035], &wd);
                    f.k.bx([-a + 0.05, 0.14, -(zc - b) * 0.5 + 0.045], [a - 0.05, 0.155, (zc - b) * 0.5 - 0.045], &wd);
                });
                self.k.place(&t, v3(0.0, 0.0, mid), 0.0);
                self.k.eased(v3(0.0, 0.403, mid), [Vec3::X, Vec3::Y, Vec3::Z], v3(a + 0.01, 0.013, (zc - b) * 0.5 + 0.005), 0.005, &wd);
            }
            // magazines, a cup, something green, the remote control
            let y = 0.416;
            let side = if self.r.chance(0.5) { 1.0f32 } else { -1.0 };
            if old {
                self.book_pile(v3(-side * a * 0.55, y, mid), 2);
            } else {
                self.magazines(v3(-side * a * 0.58, y, mid - 0.01), 3);
                if !self.analog {
                    self.remote(v3(side * a * 0.18, y, mid + 0.06), 0.9);
                }
            }
            self.mug(v3(-side * a * 0.12, y, mid + 0.07), 0.5);
            match self.r.int(0, 2) {
                0 => self.vase(v3(side * a * 0.6, y, mid - 0.02), 0.17),
                1 => self.little_plant(v3(side * a * 0.62, y, mid)),
                _ => {
                    self.bowl(v3(side * a * 0.6, y, mid), 0.12, &china, true);
                }
            }
        }
    }

    fn armchair(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let (cloth, cloth2, dark, wd) = (self.c.cloth2, self.c.cloth, self.c.dark, self.c.wood);
        if self.e < 3 {
            // a carved box chair
            self.k.bx([-w + 0.1, 0.06, -d + 0.1], [w - 0.1, 0.44, d - 0.12], &wd);
            self.k.bx([-w + 0.1, 0.0, -d + 0.06], [w - 0.1, 1.2, -d + 0.11], &wd);
            for s in [-1.0f32, 1.0] {
                self.k.bx([s * (w - 0.1) - 0.025, 0.0, -d + 0.08], [s * (w - 0.1) + 0.025, 0.68, d - 0.1], &dark);
            }
            self.k.soft([-w + 0.13, 0.43, -d + 0.12], [w - 0.13, 0.5, d - 0.13], 0.03, &cloth2);
            return;
        }
        let old = self.e < 5;
        self.legs(self.w - 0.12, self.d - 0.12, 0.17, 0.042, &dark);
        let cord = Mat { col: cloth.col * 0.78, ..cloth };
        self.k.pad([-w + 0.03, 0.15, -d + 0.04], [w - 0.03, 0.3, d - 0.035], 0.02, 0.0, 47, &cloth);
        let top = if old { 1.04 } else { 0.84 };
        let arm = if old { 0.14 } else { 0.125 };
        let lean = |p: Vec3| p - Vec3::Z * ((p.y - 0.4).max(0.0) * 0.16);
        let from = self.k.m.vertices.len();
        self.k.pad([-w + 0.06, 0.22, -d + 0.02], [w - 0.06, top, -d + 0.17], 0.05, 0.006, 59, &cloth);
        if old {
            // buttons drawn into the back
            for (x, y) in [(-0.14, 0.62), (0.0, 0.62), (0.14, 0.62), (-0.07, 0.74), (0.07, 0.74), (-0.14, 0.86), (0.0, 0.86), (0.14, 0.86)] {
                self.k.turned_z(v3(x, y, -d + 0.171), &[(0.011, 0.0), (0.008, 0.007), (0.0, 0.009)], 8, &cord);
            }
        }
        self.k.warp(from, |p| lean(p) + Vec3::Z * 0.05);
        for s in [-1.0f32, 1.0] {
            let (a, b) = (s * w, s * (w - arm));
            self.k.pad([a, 0.16, -d + 0.06], [b, 0.57, d - 0.02], 0.04, 0.008, 59, &cloth);
            let (p, q, o) = (a - s * 0.016, b + s * 0.016, d - 0.027);
            self.k.cord(&[v3(p, 0.18, o), v3(p, 0.54, o), v3(a - s * 0.04, 0.56, o), v3(b + s * 0.04, 0.56, o), v3(q, 0.54, o), v3(q, 0.32, o)], 0.0042, &cord);
            if old {
                // wings
                let from = self.k.m.vertices.len();
                self.k.pad([a - s * 0.03, 0.52, -d + 0.06], [b, top - 0.03, -d + 0.32], 0.035, 0.0, 63, &cloth);
                self.k.warp(from, |p| lean(p) - Vec3::Z * ((p.y - 0.75).max(0.0) * 0.35 * ((p.z + d) / 0.3).clamp(0.0, 1.0)));
            }
        }
        let (a, b, f) = (-w + arm + 0.003, w - arm - 0.003, d - 0.028);
        self.k.pad([a, 0.29, -d + 0.17], [b, 0.44, f], 0.035, 0.024, 59, &cloth);
        for y in [0.302, 0.43] {
            self.k.cord(&[v3(a + 0.007, y, -0.05), v3(a + 0.009, y, f - 0.032), v3(a + 0.036, y, f - 0.006), v3(b - 0.036, y, f - 0.006), v3(b - 0.009, y, f - 0.032), v3(b - 0.007, y, -0.05)], 0.0042, &cord);
        }
        if !old {
            let from = self.k.m.vertices.len();
            self.k.pad([a + 0.004, 0.42, -d + 0.16], [b - 0.004, 0.85, -d + 0.31], 0.055, 0.026, 61, &cloth);
            self.k.warp(from, |p| lean(p) + Vec3::Z * 0.03 - Vec3::Z * (p.y - 0.42) * 0.14);
        }
        let (seed, yaw, roll) = (self.wob(), self.r.range([-0.25, 0.25]), self.r.range([-0.14, 0.14]));
        let q = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-0.36) * Quat::from_rotation_z(roll);
        self.k.pillow(v3(0.0, 0.645, -d + if old { 0.3 } else { 0.4 }), q, 0.41, 0.41, 0.15, seed, &cloth2, Some(&Mat { col: cloth2.col * 0.82, ..cloth2 }));
        if self.r.chance(0.3) {
            let m = Mat { col: cloth2.col.lerp(self.c.linen.col, 0.4), ..cloth2 };
            self.throw(v3(-w + arm * 0.5, 0.555, 0.02), -FRAC_PI_2, arm + 0.01, 0.36, 0.3, 0.12, &m);
        }
    }

    fn tv(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let (wd, dark, iron) = (self.c.wood, self.c.dark, self.c.iron);
        let h = 0.48;
        self.legs(self.w - 0.2, self.d - 0.06, 0.13, 0.04, &dark);
        // a case with drawers either side of an open bay
        let x = self.w / 6.0;
        let z = d - 0.02;
        self.k.bx([-w, 0.13, -d], [w, 0.15, z], &wd);
        self.k.bx([-w, h - 0.02, -d], [w, h, d], &wd);
        self.k.bx([-w + 0.018, 0.15, -d], [w - 0.018, h - 0.02, -d + 0.01], &dark);
        for (a, b) in [(-w, -w + 0.018), (-x - 0.009, -x + 0.009), (x - 0.009, x + 0.009), (w - 0.018, w)] {
            self.k.bx([a, 0.15, -d], [b, h - 0.02, z], &wd);
        }
        for (a, b) in [(-w + 0.018, -x - 0.009), (x + 0.009, w - 0.018)] {
            self.k.bx([a, 0.15, -d + 0.01], [b, h - 0.02, z - 0.02], &wd);
            self.fronts(a, b, 0.151, h - 0.021, z - 0.02, 1, 2, true, &wd);
        }
        self.k.bx([-x + 0.009, 0.31, -d + 0.01], [x - 0.009, 0.325, z - 0.01], &wd);
        // a player on the shelf, a games console and its lead below
        self.k.eased(v3(0.0, 0.35, 0.01), [Vec3::X, Vec3::Y, Vec3::Z], v3(x * 0.72, 0.022, d * 0.62), 0.004, &plain([0.09, 0.09, 0.095], 0.4));
        self.k.bx([-x * 0.4, 0.345, 0.01 + d * 0.62], [x * 0.1, 0.36, 0.0112 + d * 0.62], &plain([0.02, 0.025, 0.03], 0.22));
        self.k.eased(v3(-x * 0.2, 0.18, 0.02), [Vec3::X, Vec3::Y, Vec3::Z], v3(x * 0.55, 0.026, d * 0.6), 0.008, &plain([0.78, 0.78, 0.77], 0.35));
        // a thin screen on two feet
        let sw = (self.w * 0.45).min(0.72);
        let sh = sw * 1.125;
        for s in [-1.0f32, 1.0] {
            self.k.sweep(&[(v3(s * sw * 0.62, h + 0.004, -0.13), 0.03, 0.008), (v3(s * sw * 0.62, h + 0.07, -0.02), 0.03, 0.012), (v3(s * sw * 0.62, h + 0.004, 0.1), 0.03, 0.008)], Vec3::X, &iron);
        }
        self.k.pad([-sw * 0.6, h + 0.14, -0.055], [sw * 0.6, h + 0.08 + sh * 0.62, -0.02], 0.018, 0.0, 31, &iron);
        self.k.eased(v3(0.0, h + 0.07 + sh * 0.5, -0.012), [Vec3::X, Vec3::Y, Vec3::Z], v3(sw, sh * 0.5, 0.013), 0.004, &iron);
        self.k.bx([-sw + 0.006, h + 0.082, 0.001], [sw - 0.006, h + 0.064 + sh, 0.0016], &plain([0.018, 0.02, 0.024], 0.21));
        self.k.pad([-0.4, h, 0.08], [0.4, h + 0.055, 0.15], 0.012, 0.0, 59, &plain([0.12, 0.12, 0.125], 0.85));
        self.socket(-w - 0.16, 0.3, -d, Some(&[v3(-w - 0.05, 0.015, -d + 0.05), v3(-w + 0.1, 0.02, -d + 0.03), v3(-0.3, 0.1, -d + 0.01)]));
        self.remote(v3(-w * 0.72, h, 0.1), 0.5);
        match self.r.int(0, 2) {
            0 => self.little_plant(v3(w - 0.1, h, 0.06)),
            1 => self.vase(v3(w - 0.1, h, 0.04), 0.19),
            _ => self.photo(v3(w - 0.11, h, 0.03), -0.35, 0.13, 0.18),
        }
    }

    fn piano(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (black, ivory) = (plain([0.03, 0.028, 0.028], 0.21), plain([0.92, 0.9, 0.83], 0.3));
        let (linen, cloth) = (self.c.linen, self.c.cloth);
        self.k.bx([-w, 0.0, -d], [w, h, 0.0], &black);
        self.k.bx([-w - 0.01, h, -d], [w + 0.01, h + 0.025, 0.03], &black);
        self.k.bx([-w, 0.6, 0.0], [w, 0.72, d], &black);
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * (w - 0.03) - 0.03, 0.0, 0.0], [s * (w - 0.03) + 0.03, 0.8, d], &black);
        }
        self.k.bx([-w + 0.07, 0.72, 0.06], [w - 0.07, 0.735, d - 0.03], &ivory);
        let n = 52;
        for i in (0..n).filter(|i| [0, 1, 3, 4, 5].contains(&(i % 7))) {
            let x = -w + 0.07 + (self.w - 0.14) * (i as f32 + 1.0) / n as f32;
            self.k.bx([x - 0.006, 0.735, 0.06], [x + 0.006, 0.745, 0.16], &black);
        }
        self.k.bx([-0.3, 0.86, 0.0], [0.3, 1.1, 0.02], &linen);
        // stool
        self.k.soft([-0.3, 0.45, d + 0.2], [0.3, 0.53, d + 0.52], 0.03, &cloth);
        for (x, z) in [(-0.26, 0.23), (0.26, 0.23), (0.26, 0.48), (-0.26, 0.48)] {
            self.k.bx([x - 0.02, 0.0, d + z - 0.02], [x + 0.02, 0.46, d + z + 0.02], &black);
        }
    }

    fn table_set(&mut self, item: &str) {
        let (w, d, h) = (self.w, self.d, self.h);
        let (wd, metal, iron, china, cloth2) = (self.c.wood, self.c.metal, self.c.iron, self.c.china, self.c.cloth2);
        let meeting = item == "conference_table";
        self.k.eased(v3(0.0, h - 0.0165, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w * 0.5, 0.0165, d * 0.5), 0.006, &wd);
        if meeting && self.e >= 5 {
            for s in [-1.0f32, 1.0] {
                self.k.pad([s * w * 0.32 - 0.04, 0.03, -d * 0.12], [s * w * 0.32 + 0.04, h - 0.033, d * 0.12], 0.012, 0.0, 51, &metal);
                self.k.pad([s * w * 0.32 - 0.05, 0.0, -d * 0.36], [s * w * 0.32 + 0.05, 0.035, d * 0.36], 0.015, 0.0, 59, &metal);
            }
            self.k.lath(v3(-w * 0.32, h - 0.09, 0.0), v3(w * 0.32, h - 0.09, 0.0), Vec3::Z, 0.09, 0.03, &metal);
        } else {
            for s in [-1.0f32, 1.0] {
                self.k.bx([-w * 0.5 + 0.08, h - 0.115, s * (d * 0.5 - 0.07) - 0.01], [w * 0.5 - 0.08, h - 0.033, s * (d * 0.5 - 0.07) + 0.01], &wd);
                self.k.bx([s * (w * 0.5 - 0.07) - 0.01, h - 0.115, -d * 0.5 + 0.08], [s * (w * 0.5 - 0.07) + 0.01, h - 0.033, d * 0.5 - 0.08], &wd);
            }
            self.legs(w - 0.05, d - 0.05, h - 0.033, 0.066, &wd);
            for (x, z) in CORNERS {
                floor_shade(&mut self.k, v3(x * (w * 0.5 - 0.058), 0.0, z * (d * 0.5 - 0.058)), 0.18, 0.18, 0.8);
            }
        }
        box_shade(&mut self.k, Vec3::ZERO, w * 0.5 - 0.1, d * 0.5 - 0.1, 0.2);
        let side = match item {
            "dining_set_4" => 1,
            "dining_set_6" => 2,
            _ => 4,
        };
        // chairs tucked under the edge, a few pulled out a little
        let chair = self.chair(if meeting && self.e >= 5 { 9 } else if self.e < 3 && self.tier < 2 { 1 } else { 0 });
        let mut at = vec![];
        for i in 0..side {
            let x = -w * 0.5 + w * (i as f32 + 0.5) / side as f32;
            at.push((v3(x, 0.0, -d * 0.5), 0.0));
            at.push((v3(x, 0.0, d * 0.5), PI));
        }
        if !meeting {
            at.push((v3(-w * 0.5, 0.0, 0.0), FRAC_PI_2));
            at.push((v3(w * 0.5, 0.0, 0.0), -FRAC_PI_2));
        }
        for (p, yaw) in at {
            let back = v3(-yaw.sin(), 0.0, -yaw.cos());
            // most are pushed in, one in four stands as it was left
            let left = self.r.chance(0.28);
            let out = self.r.range(if left { [0.14, 0.24] } else { [0.05, 0.12] });
            let turn = self.r.range(if left { [-0.35, 0.35] } else { [-0.06, 0.06] });
            self.k.place(&chair, p + back * out, yaw + turn);
        }
        if meeting {
            // the phone in the middle, pads, cups and a jug where people sat
            let n = (w / 0.75).round() as usize;
            if self.e >= 5 {
                self.k.turned(v3(0.0, h, 0.0), &[(0.085, 0.0), (0.09, 0.012), (0.06, 0.035), (0.03, 0.042), (0.0, 0.042)], 18, [1.0; 2], &iron);
            } else {
                self.jug(v3(0.0, h, 0.0), 0.5, 0.2);
            }
            for i in 0..n {
                let x = -w * 0.5 + w * (i as f32 + 0.5) / n as f32;
                for s in [-1.0f32, 1.0] {
                    match self.r.int(0, 5) {
                        0 => self.papers(v3(x, h, s * d * 0.3), s * 0.1, 0.004),
                        1 => self.notebook(v3(x, h, s * d * 0.3), 0.2 * s),
                        2 => self.mug(v3(x + 0.16, h, s * d * 0.28), x),
                        3 if self.e >= 5 && !self.analog => self.laptop(v3(x, h, s * d * 0.27), if s > 0.0 { 0.0 } else { PI }),
                        4 => self.tumbler(v3(x - 0.15, h, s * d * 0.25)),
                        _ => {}
                    }
                }
            }
            return;
        }
        // laid for a meal, or a runner with a bowl of fruit and what was left there
        let laid = self.r.chance(0.3) && self.e >= 3;
        if self.tier >= 2 && !laid {
            let seed = self.wob();
            let from = self.k.m.vertices.len();
            self.k.cover(0.165, h + 0.0045, -w * 0.4, w * 0.4, 0.0, 0.0, 0.004, 0.0012, seed, &cloth2);
            self.k.warp(from, |p| v3(p.z, p.y, -p.x));
        }
        if laid {
            self.candle(v3(0.0, h, 0.0));
        } else {
            let x = self.r.range([-0.1, 0.1]);
            self.bowl(v3(x, h + 0.004, 0.0), 0.145, &china, true);
        }
        if laid {
            for i in 0..side {
                let x = -w * 0.5 + w * (i as f32 + 0.5) / side as f32;
                self.place_setting(v3(x, h, d * 0.5 - 0.17), 0.0);
                self.place_setting(v3(x, h, -d * 0.5 + 0.17), PI);
            }
        } else {
            let (x, z) = (w * 0.31, d * 0.27);
            match self.r.int(0, 3) {
                0 => {
                    self.newspaper(v3(x, h, z), 0.25);
                    self.mug(v3(x - 0.24, h, z + 0.02), 1.0);
                }
                1 => {
                    self.mug(v3(-x, h, z), 0.4);
                    self.plate(v3(-x + 0.16, h, z + 0.02), 0.085, &china);
                }
                2 => {
                    self.papers(v3(x, h, -z), 0.3, 0.003);
                    self.pens(v3(x + 0.17, h, -z - 0.03));
                }
                _ => {
                    self.tumbler(v3(-x, h, -z));
                    if self.e >= 5 && !self.analog { self.laptop(v3(x, h, z - 0.02), 0.15) } else { self.book_pile(v3(x, h, z - 0.02), 2) }
                }
            }
        }
    }

    fn trestle(&mut self) {
        let (w, d, h) = (self.w, self.d, self.h);
        let (wd, dark, pale) = (used(&self.c.wood), self.c.dark, used(&self.c.pale));
        box_shade(&mut self.k, Vec3::ZERO, w * 0.5 - 0.1, d * 0.5 - 0.1, 0.34);
        // three thick boards on crossed trestles
        for i in 0..3 {
            let z = -d * 0.5 + d * i as f32 / 3.0;
            self.k.bx([-w * 0.5, h - 0.05, z + 0.003], [w * 0.5, h, z + d / 3.0 - 0.003], if i == 1 { &pale } else { &wd });
        }
        for s in [-1.0f32, 1.0] {
            let x = s * w * 0.36;
            self.k.lath(v3(x, 0.0, -d * 0.42), v3(x, h - 0.05, d * 0.3), Vec3::X, 0.07, 0.05, &dark);
            self.k.lath(v3(x + 0.05, 0.0, d * 0.42), v3(x + 0.05, h - 0.05, -d * 0.3), Vec3::X, 0.07, 0.05, &dark);
        }
        self.k.bx([-w * 0.36, h * 0.42, -0.025], [w * 0.36, h * 0.42 + 0.07, 0.025], &dark);
        // benches both sides
        for s in [-1.0f32, 1.0] {
            let z = s * (d * 0.5 + 0.2);
            floor_shade(&mut self.k, v3(0.0, 0.0, z), w * 0.55, 0.3, 0.45);
            self.k.bx([-w * 0.45, 0.4, z - 0.14], [w * 0.45, 0.45, z + 0.14], &self.c.wood);
            for x in [-w * 0.34, w * 0.34] {
                self.k.bx([x - 0.025, 0.0, z - 0.12], [x + 0.025, 0.4, z + 0.12], &dark);
            }
        }
        // a jug, bowls, a loaf and cups where people sat
        let yaw = self.r.range([0.0, TAU]);
        self.jug(v3(w * 0.2, h, 0.02), yaw, 0.22);
        for (x, z) in [(-0.3f32, 0.17), (0.02, 0.17), (0.6, -0.15), (-0.62, -0.17)] {
            let (a, b) = (self.r.range([-0.06, 0.06]), self.r.range([-0.03, 0.03]));
            self.bowl(v3(x * w * 0.6 + a, h, z + b), 0.095, &pale, false);
            if self.r.chance(0.6) {
                self.mug(v3(x * w * 0.6 + a + 0.17, h, z + b * 2.0), a * 20.0);
            }
        }
        self.k.eased(v3(-w * 0.1, h + 0.01, -0.1), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.17, 0.01, 0.1), 0.006, &dark);
        self.half_loaf(v3(-w * 0.1, h + 0.02, -0.1), 0.3);
        self.candle(v3(w * 0.02, h, -0.02));
        // crumbs round the bread, and ale that ran out over the boards and was not wiped up
        let crumb = [plain([0.78, 0.66, 0.46], 0.95), plain([0.5, 0.33, 0.18], 0.95)];
        for i in 0..34 {
            let (a, far) = (self.r.range([0.0, TAU]), self.r.range([0.05, 0.32]));
            let s = self.r.range([0.0012, 0.0038]);
            let p = v3(-w * 0.1 + 0.1 + a.cos() * far, h + s * 0.7, -0.06 + a.sin() * far * 0.6);
            self.k.block(p, [v3(a.cos(), 0.0, a.sin()), Vec3::Y, v3(-a.sin(), 0.0, a.cos())], v3(s, s * 0.7, s * 0.8), &crumb[i % 2]);
        }
        let (x, z) = (self.r.range([0.2, 0.36]) * w, self.r.range([-0.2, -0.08]) * d);
        for (a, b, r, k) in [(0.0, 0.0, 0.1, 1.5), (0.07, 0.03, 0.075, 1.3), (-0.08, 0.02, 0.05, 1.2), (0.13, 0.05, 0.035, 1.1)] {
            floor_shade(&mut self.k, v3(x + a, h - 0.0035, z + b), r, r * 0.7, k);
        }
    }

    fn bench(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark, metal) = (self.c.wood, self.c.dark, self.c.metal);
        if self.e >= 5 {
            // slats on a steel frame
            for i in 0..4 {
                let z = -d + self.d * i as f32 / 4.0;
                self.k.bx([-w, h - 0.03, z + 0.006], [w, h, z + self.d / 4.0 - 0.006], &wd);
            }
            for x in [-w + 0.2, w - 0.2] {
                self.k.bx([x - 0.02, h - 0.06, -d + 0.03], [x + 0.02, h - 0.03, d - 0.03], &metal);
                self.k.bx([x - 0.02, 0.0, -d + 0.03], [x + 0.02, h - 0.03, -d + 0.07], &metal);
                self.k.bx([x - 0.02, 0.0, d - 0.07], [x + 0.02, h - 0.03, d - 0.03], &metal);
            }
        } else {
            self.k.bx([-w, h - 0.05, -d], [w, h, d], &wd);
            for x in [-w + 0.18, w - 0.18] {
                self.k.bx([x - 0.03, 0.0, -d + 0.04], [x + 0.03, h - 0.05, d - 0.04], &dark);
            }
            self.k.bx([-w + 0.18, h * 0.35, -0.02], [w - 0.18, h * 0.35 + 0.06, 0.02], &dark);
        }
    }

    fn desk(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark, iron) = (self.c.wood, self.c.dark, self.c.iron);
        let modern = self.e >= 5;
        let t = if modern { 0.0125 } else { 0.014 };
        self.k.eased(v3(0.0, h - t, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w, t, d), 0.005, &wd);
        let under = h - t * 2.0;
        if self.e < 5 && self.tier >= 2 {
            // a pedestal desk with a leather top in a tooled border
            for (a, b) in [(-w + 0.02, -w + 0.42), (w - 0.42, w - 0.02)] {
                self.k.bx([a, 0.07, -d + 0.02], [b, under, d - 0.05], &wd);
                self.k.eased(v3((a + b) * 0.5, 0.04, -0.012), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.21, 0.04, d - 0.028), 0.008, &dark);
                self.fronts(a + 0.008, b - 0.008, 0.085, under - 0.006, d - 0.05, 1, 3, true, &wd);
            }
            self.k.bx([-w + 0.42, under - 0.1, d - 0.08], [w - 0.42, under, d - 0.05], &wd);
            self.fronts(-w + 0.43, w - 0.43, under - 0.095, under - 0.005, d - 0.05, 1, 1, true, &wd);
            self.k.bx([-w + 0.08, h - 0.001, -d + 0.08], [w - 0.08, h + 0.0012, d - 0.08], &plain([0.2, 0.27, 0.22], 0.5));
            for i in [0.1f32, 0.106] {
                for (a, b, c, e) in [(-w + i, w - i, -d + i, -d + i + 0.002), (-w + i, w - i, d - i - 0.002, d - i), (-w + i, -w + i + 0.002, -d + i, d - i), (w - i - 0.002, w - i, -d + i, d - i)] {
                    self.k.bx([a, h, c], [b, h + 0.0016, e], &plain([0.6, 0.48, 0.28], 0.4));
                }
            }
        } else {
            self.legs(self.w - 0.03, self.d - 0.03, under, 0.045, &if modern { wd } else { dark });
            let (a, b) = (w - 0.45, w - 0.055);
            self.k.bx([a, under - 0.36, -d + 0.03], [b, under, d - 0.05], &wd);
            self.fronts(a, b, under - 0.36, under - 0.003, d - 0.05, 1, 2, true, &wd);
        }
        self.k.bx([-w + 0.05, h - 0.3, -d + 0.02], [w - 0.05, under, -d + 0.036], &wd);
        if modern {
            // a lamp on a jointed arm, a machine to work at, and the papers it has not replaced
            let l = v3(-w + 0.15, h, -d + 0.14);
            self.k.turned(l, &[(0.0, 0.001), (0.072, 0.001), (0.075, 0.008), (0.07, 0.016), (0.02, 0.022), (0.0, 0.022)], 18, [1.0; 2], &iron);
            let (elbow, head) = (l + v3(0.03, 0.27, -0.045), l + v3(0.2, 0.43, 0.05));
            for s in [-0.009f32, 0.009] {
                self.k.tube(&[l + v3(s, 0.02, 0.0), elbow + v3(s, 0.0, 0.0)], 0.004, 7, &iron);
                self.k.tube(&[elbow + v3(s, 0.0, 0.0), head + v3(s, 0.0, 0.0)], 0.004, 7, &iron);
            }
            self.k.turned_between(elbow - Vec3::X * 0.016, elbow + Vec3::X * 0.016, &[(0.0, 0.0), (0.011, 0.0), (0.011, 1.0), (0.0, 1.0)], 10, &iron);
            let shade = self.apart(|f| {
                f.k.turned(Vec3::ZERO, &[(0.071, -0.11), (0.073, -0.108), (0.052, -0.05), (0.026, -0.012), (0.018, 0.02), (0.0, 0.024)], 18, [1.0; 2], &iron);
                f.k.turned(Vec3::ZERO, &[(0.024, -0.02), (0.05, -0.052), (0.07, -0.11)].map(|(r, y)| (r, y)), 18, [1.0; 2], &plain([0.86, 0.85, 0.82], 0.5));
                f.k.turned(Vec3::ZERO, &[(0.0, -0.09), (0.024, -0.075), (0.02, -0.03)], 10, [1.0; 2], &plain([0.92, 0.9, 0.84], 0.4));
            });
            self.k.place_q(&shade, head, Quat::from_rotation_z(0.35));
            let x = -0.08;
            if self.analog {
                self.desk_top(v3(x, h, 0.02), false);
            } else if self.r.chance(0.55) {
                let yaw = self.r.range([-0.12, 0.12]);
                self.laptop(v3(x, h, 0.03), yaw);
            } else {
                self.flat_screen(v3(x, h, -d + 0.17), 0.0, 0.56);
                self.keyboard(v3(x, h, d - 0.16), -d - 0.0 - (d - 0.16) + 0.02);
            }
            self.desk_litter(v3(w - 0.24, h, -d + 0.17), v3(w - 0.23, h, d - 0.2), v3(-w + 0.17, h, d - 0.18));
            self.socket(-w * 0.4, 0.3, -d, Some(&[v3(-w * 0.4 + 0.02, 0.02, -d + 0.05), v3(-w * 0.2, 0.05, -d + 0.03), v3(-w * 0.12, h - 0.06, -d + 0.012)]));
        } else {
            self.table_lamp(v3(-w + 0.18, h, -d + 0.16));
            self.k.bx([-0.25, h + 0.001, -0.08], [0.13, h + 0.004, 0.24], &plain([0.35, 0.22, 0.16], 0.6));
            self.papers(v3(-0.07, h + 0.004, 0.09), 0.06, 0.002);
            self.pens(v3(0.2, h, -0.12));
            let (a, b) = (0.32, w - 0.05);
            self.books(a, b, h, -d + 0.03, -d + 0.19, 0.24);
            self.open_book(v3(w - 0.24, h, d - 0.19), -0.2);
            if self.e == 4 {
                self.telephone(v3(-w + 0.14, h, d - 0.16), 0.4);
            }
        }
        self.waste_bin(v3(-w + 0.2, 0.0, -d + 0.2));
        let turn = self.r.range([-0.45, 0.45]);
        let ch = self.chair(if modern { 9 } else if self.e < 3 { 1 } else { 0 });
        self.k.place(&ch, v3(-0.1, 0.0, d + 0.18), PI + turn);
    }

    /// Three places on a desk that is in use: at the back, at the right hand, at the left hand.
    pub(super) fn desk_litter(&mut self, back: Vec3, right: Vec3, left: Vec3) {
        match self.r.int(0, 3) {
            0 => self.pens(back),
            1 => self.little_plant(back),
            2 => self.photo(back, -0.35, 0.14, 0.18),
            _ => self.in_tray(back + Vec3::Z * 0.03, 0.0),
        }
        let yaw = self.r.range([-0.3, 0.3]);
        match self.r.int(0, 3) {
            0 => {
                self.papers(right, yaw, 0.006);
                self.mug(right + v3(0.14, 0.0, -0.13), yaw * 4.0);
            }
            1 => self.notebook(right, yaw),
            2 => self.telephone(right, yaw * 0.6),
            _ => {
                self.book_pile(right, 2);
                self.mug(right + v3(-0.03, 0.0, -0.18), yaw * 5.0);
            }
        }
        match self.r.int(0, 4) {
            0 if !self.analog => self.mobile(left, yaw + 0.3),
            1 => self.papers(left, yaw - 0.2, 0.002),
            2 => self.tumbler(left),
            3 => self.mug(left, yaw * 5.0 + 2.0),
            _ => {}
        }
    }

    fn workstation(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let top = [plain([0.8, 0.8, 0.78], 0.42), self.c.pale][self.tone(2)];
        let white = plain([0.76, 0.76, 0.75], 0.45);
        let (metal, iron, cloth) = (self.c.metal, self.c.iron, stretched(&self.c.cloth));
        self.k.eased(v3(0.0, h - 0.0125, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w - 0.003, 0.0125, d), 0.0035, &top);
        for x in [-w + 0.05, w - 0.05] {
            self.k.eased(v3(x, 0.016, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.03, 0.015, d - 0.05), 0.006, &white);
            self.k.eased(v3(x, h * 0.5, -0.02), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.02, h * 0.5 - 0.026, 0.035), 0.006, &white);
        }
        self.k.bx([-w + 0.06, h - 0.07, -0.05], [w - 0.06, h - 0.025, -0.01], &white);
        // a cloth screen in a thin frame, with notes pinned to it
        self.k.pad([-w + 0.008, h - 0.1, -d - 0.018], [w - 0.008, h + 0.38, -d + 0.012], 0.0145, 0.0, 63, &cloth);
        for i in 0..self.r.int(1, 4) {
            let (x, y, a) = (self.r.range([w * 0.62, w * 0.9]) * if i % 2 == 0 { 1.0 } else { -1.0 }, h + self.r.range([0.12, 0.28]), self.r.range([-0.09, 0.09]));
            let c = self.any(&[[0.83, 0.77, 0.5], [0.85, 0.84, 0.81], [0.66, 0.74, 0.76], [0.83, 0.66, 0.6]]);
            let s = if i == 0 { 0.075 } else { 0.038 };
            self.k.block(v3(x, y, -d + 0.0132), [v3(a.cos(), a.sin(), 0.0), v3(-a.sin(), a.cos(), 0.0), Vec3::Z], v3(s, s * if i == 0 { 1.35 } else { 1.0 }, 0.0007), &plain(c, 0.9));
        }
        if self.analog {
            self.desk_top(v3(-0.05, h, 0.0), false);
        } else {
            let two = self.r.chance(0.6);
            for (x, yaw) in if two { vec![(-0.29f32, 0.13f32), (0.29, -0.13)] } else { vec![(0.0, 0.0)] } {
                self.flat_screen(v3(x, h, -d + 0.2), yaw, if two { 0.54 } else { 0.66 });
            }
            self.keyboard(v3(-0.05, h, d - 0.2), 0.04 - 2.0 * d + 0.2);
        }
        self.desk_litter(v3(w - 0.13, h, -d + 0.14), v3(w - 0.17, h, d - 0.22), v3(-w + 0.17, h, d - 0.23));
        // the drawers on wheels, the machine under the other end, its leads
        let (a, b) = (w - 0.47, w - 0.09);
        self.k.bx([a, 0.05, -d + 0.1], [b, 0.58, d - 0.12], &white);
        self.fronts(a, b, 0.052, 0.578, d - 0.12, 1, 3, true, &white);
        for (x, z) in [(a + 0.04, -d + 0.15), (b - 0.04, -d + 0.15), (a + 0.04, d - 0.18), (b - 0.04, d - 0.18)] {
            self.k.turned_between(v3(x - 0.012, 0.025, z), v3(x + 0.012, 0.025, z), &[(0.0, 0.0), (0.025, 0.0), (0.025, 1.0), (0.0, 1.0)], 10, &iron);
        }
        if !self.analog {
            self.k.eased(v3(-w + 0.2, 0.2, -0.04), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.085, 0.19, 0.2), 0.006, &iron);
            self.k.bx([-w + 0.13, 0.33, 0.16], [-w + 0.27, 0.36, 0.1612], &plain([0.2, 0.2, 0.21], 0.3));
            self.k.cord(&[v3(-w + 0.22, 0.3, -0.24), v3(-w + 0.3, 0.12, -d + 0.06), v3(-w + 0.38, 0.2, -d + 0.04), v3(-0.24, h - 0.05, -d + 0.04), v3(-0.1, h, -d + 0.02)], 0.0035, &iron);
            self.k.cord(&[v3(-w + 0.18, 0.12, -0.24), v3(-w + 0.24, 0.01, -d + 0.07), v3(-w + 0.6, 0.008, -d + 0.03), v3(0.1, 0.008, -d + 0.05)], 0.0035, &iron);
        }
        let _ = metal;
        let ch = self.chair(9);
        let (t, x, z) = (self.r.range([-0.6, 0.6]), self.r.range([-0.12, 0.05]), self.r.range([0.16, 0.28]));
        self.k.place(&ch, v3(x, 0.0, d + z), PI + t);
        if self.r.chance(0.25) {
            // a jacket over the back of the chair would hide it; a bag stands by the desk instead
            let c = self.any(&[[0.2, 0.21, 0.23], [0.38, 0.29, 0.22], [0.29, 0.33, 0.31]]);
            let bag = plain(c, 0.85);
            let from = self.k.m.vertices.len();
            self.k.pad([-w + 0.36, 0.0, -0.02], [-w + 0.7, 0.33, 0.13], 0.04, 0.015, 63, &bag);
            self.k.warp(from, |p| v3(p.x, p.y, p.z + 0.055 * (0.5 - (p.y / 0.33 - 0.5).abs()) * (p.z - 0.055).signum() * -(p.y / 0.33)));
            self.k.tube(&[v3(-w + 0.46, 0.31, 0.055), v3(-w + 0.48, 0.42, 0.05), v3(-w + 0.58, 0.42, 0.05), v3(-w + 0.6, 0.31, 0.055)], 0.007, 8, &bag);
        }
    }

    fn pupil_desk(&mut self) {
        let (w, d, h) = (self.w, self.d, self.h);
        let (wd, metal) = (self.c.pale, self.c.metal);
        self.k.eased(v3(0.0, h - 0.011, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w * 0.5, 0.011, d * 0.5), 0.005, &wd);
        self.k.bx([-w * 0.5 + 0.05, h - 0.16, -d * 0.5 + 0.03], [w * 0.5 - 0.05, h - 0.147, d * 0.5 - 0.08], &metal);
        for x in [-w * 0.5 + 0.05, w * 0.5 - 0.05] {
            self.k.tube(&[v3(x, 0.0, -d * 0.5 + 0.03), v3(x, h - 0.034, -d * 0.5 + 0.06), v3(x, h - 0.034, d * 0.5 - 0.06), v3(x, 0.0, d * 0.5 - 0.03)], 0.0125, 8, &metal);
            self.k.bx([x - 0.004, h - 0.16, -d * 0.5 + 0.03], [x + 0.004, h - 0.03, d * 0.5 - 0.1], &metal);
        }
        let ch = self.chair(if self.e >= 5 { 8 } else { 0 });
        let (turn, x, out) = (self.r.range([-0.22, 0.22]), self.r.range([-0.05, 0.05]), self.r.range([0.13, 0.24]));
        self.k.place(&ch, v3(x, 0.0, d * 0.5 + out), PI + turn);
        let yaw = self.r.range([-0.2, 0.2]);
        match self.r.int(0, 3) {
            0 => self.open_book(v3(0.0, h, 0.02), yaw),
            1 => {
                self.notebook(v3(-0.08, h, 0.03), yaw);
                self.pens(v3(w * 0.5 - 0.09, h, -d * 0.5 + 0.09));
            }
            2 => self.book_pile(v3(0.1, h, -0.02), 2),
            _ => self.papers(v3(-0.04, h, 0.03), yaw, 0.002),
        }
    }

    /// A narrow hall table with a lamp and a bowl for the keys.
    fn console(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, china, metal) = (self.c.wood, self.c.china, self.c.metal);
        self.legs(self.w, self.d, h - 0.024, 0.04, &wd);
        self.k.bx([-w + 0.03, h - 0.15, -d + 0.02], [w - 0.03, h - 0.024, d - 0.03], &wd);
        self.fronts(-w + 0.04, w - 0.04, h - 0.145, h - 0.027, d - 0.03, 2, 1, true, &wd);
        self.k.eased(v3(0.0, h - 0.012, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w + 0.01, 0.012, d), 0.005, &wd);
        self.table_lamp(v3(-w * 0.65, h, 0.0));
        // a dish for the keys, letters, flowers
        self.bowl(v3(w * 0.34, h, 0.03), 0.075, &china, false);
        for i in 0..2 {
            self.k.tube(&[v3(w * 0.34 - 0.02, h + 0.014, 0.03), v3(w * 0.34 + 0.02 * i as f32, h + 0.016, 0.055 - 0.04 * i as f32)], 0.0028, 6, &metal);
        }
        for i in 0..3 {
            let (a, m) = (0.5 - 0.35 * i as f32, plain([[0.84, 0.82, 0.76], [0.72, 0.64, 0.5], [0.82, 0.83, 0.83]][i], 0.9));
            self.k.block(v3(-0.04, h + 0.0012 + 0.0022 * i as f32, 0.02), [v3(a.cos(), 0.0, a.sin()), Vec3::Y, v3(-a.sin(), 0.0, a.cos())], v3(0.11, 0.001, 0.055), &m);
        }
        self.vase(v3(w * 0.78, h, -0.03), 0.2);
        floor_shade(&mut self.k, Vec3::ZERO, w * 1.25, d * 1.6, 0.42);
        self.shoes(v3(w * 0.3, 0.0, 0.0), 0.1);
        if self.r.chance(0.5) {
            self.shoes(v3(-w * 0.35, 0.0, -0.01), -0.08);
        }
    }

    /// Coats on a rail of pegs.
    fn coats(&mut self) {
        let (w, h) = (self.w * 0.5, self.h);
        let (wd, metal) = (self.c.wood, self.c.metal);
        self.k.moulded(-w, w, h - 0.1, h, -0.05, &[(0.0, -0.02), (0.0, 0.012), (0.004, 0.016)], &wd, &wd);
        for i in 0..5 {
            let x = -w + self.w * (i as f32 + 0.5) / 5.0;
            // a double hook: a long arm above, a short one below
            self.k.tube(&[v3(x, h - 0.045, -0.035), v3(x, h - 0.04, 0.02), v3(x, h - 0.01, 0.045)], 0.0055, 7, &metal);
            self.k.tube(&[v3(x, h - 0.06, -0.035), v3(x, h - 0.075, 0.005), v3(x, h - 0.055, 0.02)], 0.005, 7, &metal);
            self.k.turned(v3(x, h - 0.014, 0.045), &[(0.0, -0.007), (0.008, 0.0), (0.0, 0.008)], 8, [1.0; 2], &metal);
            if !self.r.chance(0.6) {
                continue;
            }
            let c = self.any(&[[0.2, 0.22, 0.26], [0.4, 0.35, 0.28], [0.33, 0.36, 0.31], [0.24, 0.23, 0.23]]);
            let m = [self.c.cloth, plain(c, 0.95)][self.r.int(0, 1) as usize];
            let l = self.r.range([0.68, 0.95]);
            let seed = self.wob();
            // hung by its loop: gathered at the collar, falling in folds, sleeves at its sides
            let us: Vec<f32> = (0..=20).map(|i| i as f32 / 20.0).collect();
            let vs = [0.0f32, 0.05, 0.12, 0.25, 0.5, 0.8, 1.0];
            let wide = |v: f32| 0.035 + 0.115 * (v * 5.0).min(1.0).sqrt() + 0.03 * v;
            let p = |u: f32, v: f32| {
                let a = u * TAU;
                let f = 1.0 + 0.1 * (v * 3.0).min(1.0) * ((a * 5.0 + seed).sin() + 0.6 * (a * 8.0 + seed * 2.0 + v * 2.0).sin());
                v3(x + a.cos() * wide(v) * f, h - 0.035 - l * v - 0.012 * (a * 2.0 + seed).sin() * v, 0.03 + a.sin() * (0.028 + 0.045 * (v * 2.0).min(1.0)) * f)
            };
            self.k.sheet(&us, &vs, false, &m, 1.0, p, |u, v| [u * 0.8, v * l]);
            for s in [-1.0f32, 1.0] {
                self.k.sweep(&[(v3(x + s * 0.07, h - 0.1, 0.04), 0.07, 0.05), (v3(x + s * 0.135, h - 0.3, 0.06), 0.085, 0.05), (v3(x + s * 0.14, h - 0.62, 0.075), 0.07, 0.045)], Vec3::X, &Mat { col: m.col * 0.93, ..m });
            }
        }
        // shoes and boots under it (this hangs 0.85 m up)
        for i in 0..self.r.int(1, 3) {
            let (x, yaw) = (-w * 0.7 + w * 0.62 * i as f32, self.r.range([-0.12, 0.12]));
            self.shoes(v3(x, -0.85, 0.14), yaw);
        }
    }
}

// ------------------------------------------------------------------ surfaces of rooms

/// Finishes of `M_SMOOTH`, in the four vertex flag bits above the layer (shaders/rooms.wgsl draws them; outside of
/// rooms, and in reflections, they stay plain colours). Their layer byte is the roughness, or for what is laid in
/// tiles the tile's side in cm.
mod kind {
    pub const WEAVE: u32 = 1;
    pub const KNIT: u32 = 2;
    pub const VELVET: u32 = 3;
    pub const LEATHER: u32 = 4;
    pub const CARPET: u32 = 5;
    pub const CARPET_TILE: u32 = 6;
    pub const VINYL: u32 = 7;
    pub const LINO: u32 = 8;
    pub const TERRAZZO: u32 = 9;
    pub const TILE: u32 = 10;
    pub const QUARRY: u32 = 11;
    pub const CEILING: u32 = 12;
    pub const LAMINATE: u32 = 13;
    pub const PAPER: u32 = 14;
    /// Tiles in turn with black ones.
    pub const CHECKER: u32 = 15;
}

fn smooth(c: [f32; 3], kind: u32, byte: u32) -> Mat {
    toned(Mat::new(M_SMOOTH, c).layer(kind << 8 | byte.min(255)), 0.7)
}
fn byte(rough: f32) -> u32 {
    (rough.clamp(0.05, 1.0) * 255.0) as u32
}
/// Woven cloth: upholstery, curtains, sheets.
pub fn fabric(c: [f32; 3]) -> Mat {
    smooth(c, kind::WEAVE, 242)
}
/// The same cloth pulled tight over a board or a shaped cushion: no folds (rooms.wgsl `weave`).
pub fn stretched(m: &Mat) -> Mat {
    if m.id == M_SMOOTH && m.layer >> 8 == kind::WEAVE { Mat { layer: kind::WEAVE << 8 | 250, ..*m } } else { *m }
}
/// Knitted wool: throws, jumpers.
pub fn knit(c: [f32; 3]) -> Mat {
    smooth(c, kind::KNIT, 242)
}
pub fn velvet(c: [f32; 3]) -> Mat {
    smooth(c, kind::VELVET, 230)
}
pub fn leather(c: [f32; 3], rough: f32) -> Mat {
    smooth(c, kind::LEATHER, byte(rough))
}
/// Cut pile, wall to wall or a rug.
pub fn carpet(c: [f32; 3]) -> Mat {
    smooth(c, kind::CARPET, 255)
}
pub fn carpet_tile(c: [f32; 3]) -> Mat {
    smooth(c, kind::CARPET_TILE, 50)
}
pub fn vinyl(c: [f32; 3]) -> Mat {
    smooth(c, kind::VINYL, byte(0.38))
}
pub fn lino(c: [f32; 3]) -> Mat {
    smooth(c, kind::LINO, byte(0.45))
}
/// Terrazzo ground flat between brass strips `side` metres apart (0: none).
pub fn terrazzo(c: [f32; 3], side: f32) -> Mat {
    smooth(c, kind::TERRAZZO, (side * 10.0).round() as u32)
}
/// Porcelain or stoneware on a floor, `side` metres square.
pub fn floor_tile(c: [f32; 3], side: f32) -> Mat {
    smooth(c, kind::TILE, (side * 100.0).round() as u32)
}
/// Unglazed clay tile.
pub fn quarry_tile(c: [f32; 3], side: f32) -> Mat {
    smooth(c, kind::QUARRY, (side * 100.0).round() as u32)
}
/// Mineral fibre tiles in a T grid; the uvs are 0 at a crossing.
pub fn ceiling_tile(c: [f32; 3], side: f32) -> Mat {
    smooth(c, kind::CEILING, (side * 100.0).round() as u32)
}
/// Worktops, desks, cabinet doors.
pub fn laminate(c: [f32; 3], rough: f32) -> Mat {
    smooth(c, kind::LAMINATE, byte(rough))
}
pub fn paper(c: [f32; 3]) -> Mat {
    smooth(c, kind::PAPER, byte(0.86))
}
/// Wall paint: matt emulsion, or (`wipes`) the eggshell of dados and halls.
pub fn wall_paint(c: [f32; 3], wipes: bool) -> Mat {
    toned(Mat::new(M_PLASTER, c).layer(wipes as u32), 0.7)
}
/// Printed wallpaper: 0 damask, 1 stripes, 2 sprigs, 3 plain with a woven face.
pub fn wallpaper(c: [f32; 3], pattern: u32) -> Mat {
    toned(Mat::new(M_PLASTER, c).layer(1 << 8 | pattern), 0.7)
}
/// Plaster laid on by hand and limewashed.
pub fn limewash(c: [f32; 3]) -> Mat {
    toned(Mat::new(M_PLASTER, c).layer(4 << 8), 0.7)
}
/// Glazed wall tile: 0 0.15 m square, 1 0.2 x 0.1 in bond, 2 0.3 x 0.6, 3 0.1 m square.
pub fn wall_tile(c: [f32; 3], format: u32) -> Mat {
    toned(Mat::new(M_BRICK, c).layer(1 << 8 | format), 0.7)
}
/// Paint straight on blockwork, or on brick.
pub fn painted_masonry(c: [f32; 3], brick: bool) -> Mat {
    toned(Mat::new(M_BRICK, c).layer(if brick { 3 << 8 } else { 2 << 8 }), 0.7)
}
/// Slabs of polished stone or marble, `side` metres square (0.1 to 1.5).
pub fn stone_slabs(c: [f32; 3], side: f32) -> Mat {
    Mat::new(M_STONE, c).layer(((side * 10.0).round() as u32).clamp(1, 15) << 8 | 2)
}
/// Stone worn by feet, not polished.
pub fn flagstone(c: [f32; 3]) -> Mat {
    Mat::new(M_STONE, c).layer(2 | 4)
}
/// A floor of tiles or stone slabs with every second one black.
pub fn checkered(m: Mat) -> Mat {
    Mat { layer: if m.id == M_STONE { m.layer | 8 } else { kind::CHECKER << 8 | m.layer & 255 }, ..m }
}
/// The side in metres of what a floor's material is laid in (1 when it is not in pieces).
pub fn laid_in(m: &Mat) -> f32 {
    match (m.id, m.layer >> 8, m.layer & 255) {
        (M_STONE, k, _) if k > 0 => k as f32 * 0.1,
        (M_SMOOTH, kind::TERRAZZO, b) if b > 0 => b as f32 * 0.1,
        (M_SMOOTH, kind::CARPET_TILE | kind::TILE | kind::QUARRY | kind::CHECKER, b) => b as f32 * 0.01,
        _ => 1.0,
    }
}
/// Floor boards `width` metres wide, the grain along u; `old`: nailed, with gaps.
pub fn boards(c: [f32; 3], width: f32, old: bool) -> Mat {
    Mat { layer: 1 << 8 | (width * 100.0).round() as u32 | if old { 128 } else { 0 }, ..wood(c) }
}
/// Herringbone parquet of blocks `width` by four widths.
pub fn herringbone(c: [f32; 3], width: f32) -> Mat {
    Mat { layer: 2 << 8 | (width * 100.0).round() as u32, ..wood(c) }
}
/// Wood whose uvs already run along the grain (`grain_along` leaves it alone).
pub fn along_grain(m: &Mat) -> Mat {
    Mat { layer: 3 << 8 | m.layer & 255, ..*m }
}
/// Floor paint or poured resin on concrete; `floated`: bare concrete.
pub fn epoxy(c: [f32; 3]) -> Mat {
    Mat::new(M_CONCRETE, c).layer(1 << 8)
}
pub fn floated(c: [f32; 3]) -> Mat {
    Mat::new(M_CONCRETE, c)
}
/// A concrete ceiling with a coat of paint.
pub fn soffit(c: [f32; 3]) -> Mat {
    Mat::new(M_CONCRETE, c).layer(2 << 8)
}

/// Turn the uvs of wood, gloss paint and bright metal so that u runs along each piece: the longest edge of a flat face,
/// the axis of a round one. A face of wood gets a board of its own (room_wood in rooms.wgsl: one every 4 m of v).
/// `size` is what the mesh was divided by to fit its unit box.
pub fn grain_along(m: &mut Mesh, size: Vec3) {
    let turns = |f: u32| matches!(f & 255, M_WOOD | M_PAINT | M_BRIGHT) && f >> 16 & 15 == 0 && (f & 255 != M_PAINT || f >> 20 & 9 == 0);
    let Mesh { vertices, indices, .. } = m;
    for q in indices.chunks_exact(6) {
        let b = *q.iter().min().unwrap_or(&0);
        // (only faces with four corners of their own)
        if ![[0, 1, 2, 0, 2, 3], [0, 3, 2, 0, 2, 1]].iter().any(|o: &[u32; 6]| o.iter().zip(q).all(|(o, i)| b + o == *i)) {
            continue;
        }
        let Some(v) = vertices.get_mut(b as usize..b as usize + 4) else { continue };
        if !v.iter().all(|v| turns(v.flags)) {
            continue;
        }
        let p: Vec<Vec3> = v.iter().map(|v| Vec3::from(v.pos) * size).collect();
        let (e, f) = (p[1] - p[0], p[3] - p[0]);
        let (le, lf) = (e.length(), f.length());
        if le < 1e-5 || lf < 1e-5 {
            continue;
        }
        let normal = |i: usize| v[i].normal & 0xff_ffff;
        let (round_e, round_f) = (normal(0) != normal(1), normal(0) != normal(3));
        let along_e = match (round_e, round_f) {
            (true, false) => false,
            (false, true) => true,
            // (nearly square: upright)
            _ if (le - lf).abs() < 0.08 * le.max(lf) => e.y.abs() / le > f.y.abs() / lf,
            _ => le > lf,
        };
        let (along, across) = if along_e { (e / le, f / lf) } else { (f / lf, e / le) };
        let h = b.wrapping_mul(0x9E37_79B1);
        let (board, slide) = ((h >> 26) as f32 * 4.0, (h >> 16 & 63) as f32 * 0.31);
        let mid = (p[0] + p[2]) * 0.5;
        // round pieces keep how far round they are, so the grain does not start again at each facet
        let old: Vec<[f32; 2]> = v.iter().map(|v| v.uv).collect();
        let c = if along_e { 3 } else { 1 };
        let c = if (old[0][0] - old[c][0]).abs() > 1e-6 { 0 } else { 1 };
        let round = (round_e != round_f) && old[0] != old[2];
        let board = if round { 0.0 } else { board };
        for i in 0..4 {
            v[i].uv = [p[i].dot(along) + slide * !round as u8 as f32, if round { old[i][c] } else { (p[i] - mid).dot(across) } + board];
        }
    }
}
