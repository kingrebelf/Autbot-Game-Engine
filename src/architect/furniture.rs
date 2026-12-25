//! Modelled furniture and fittings: every item of rules/architect/rooms.json as a small kit mesh.
//!
//! A piece is built in metres in its own frame: x along the wall (centred), y up from the floor, z out from
//! the wall with the back at -depth/2 and the front (where you stand to use it) at +depth/2. The mesh is then
//! squashed into the unit box of its body, so an entity of scale (width, height, depth) draws it; parts may
//! reach past the body (chairs round a table, curtains of a bed). Era, wealth and a small seed choose the
//! variant; equal recipes share one mesh. The recipe is kept in the entity's `data.kit.i`.
//!
//! Beds, seats, tables and storage are here; kitchens, washrooms, work and public rooms are in fittings.rs.

use super::geom::{hash_str, Rng};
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
    Mat::new(M_SMOOTH, c).layer((rough.clamp(0.21, 1.0) * 255.0) as u32)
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

// ------------------------------------------------------------------ mesh helpers on the kit builder

impl Kb {
    /// Box by its corners.
    pub fn bx(&mut self, a: [f32; 3], b: [f32; 3], m: &Mat) {
        self.aabb(Vec3::from(a).min(b.into()), Vec3::from(a).max(b.into()), m);
    }

    /// A box with rounded edges of radius `r` and smooth normals (cushions, mattresses, china).
    pub fn soft(&mut self, a: [f32; 3], b: [f32; 3], r: f32, m: &Mat) {
        let (lo, hi) = (Vec3::from(a).min(b.into()), Vec3::from(a).max(b.into()));
        let (c, h) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
        let r = r.min(h.min_element() * 0.98);
        let inner = h - Vec3::splat(r);
        for f in 0..3 {
            let (s, t) = ((f + 1) % 3, (f + 2) % 3);
            for sign in [-1.0f32, 1.0] {
                let us = [-h[s], -inner[s], inner[s], h[s]];
                let vs = [-h[t], -inner[t], inner[t], h[t]];
                let mut id = [[0u32; 4]; 4];
                for (i, u) in us.iter().enumerate() {
                    for (j, v) in vs.iter().enumerate() {
                        let mut p = Vec3::ZERO;
                        p[f] = h[f] * sign;
                        p[s] = *u;
                        p[t] = *v;
                        let q = p.clamp(-inner, inner);
                        let n = (p - q).normalize();
                        id[i][j] = self.m.vert_ex(c + q + n * r, n, m.col, 0.0, [*u, *v], m.id, 1.0, 0, m.layer);
                    }
                }
                for i in 0..3 {
                    for j in 0..3 {
                        let (p, q, w, x) = (id[i][j], id[i + 1][j], id[i + 1][j + 1], id[i][j + 1]);
                        if sign > 0.0 {
                            self.m.quad(p, q, w, x)
                        } else {
                            self.m.quad(p, x, w, q)
                        }
                    }
                }
            }
        }
    }

    /// Turned work: a profile of (radius, height) spun about a vertical axis at `c`; `e` squeezes it to an ellipse
    /// (x, z). Profiles run upwards on an outer face; run them down again for the inside of a bowl.
    pub fn turned(&mut self, c: Vec3, prof: &[(f32, f32)], n: usize, e: [f32; 2], m: &Mat) {
        for w in prof.windows(2) {
            let ((r0, y0), (r1, y1)) = (w[0], w[1]);
            if (r0 - r1).abs() + (y0 - y1).abs() < 1e-5 {
                continue;
            }
            let nn = |a: f32| Vec3::new((y1 - y0) * a.cos() / e[0], r0 - r1, (y1 - y0) * a.sin() / e[1]);
            let p = |r: f32, y: f32, a: f32| c + v3(a.cos() * r * e[0], y, a.sin() * r * e[1]);
            for i in 0..n {
                let (a, b) = (i as f32 / n as f32 * TAU, (i + 1) as f32 / n as f32 * TAU);
                let id = [(r0, y0, a), (r1, y1, a), (r1, y1, b), (r0, y0, b)].map(|(r, y, t)| self.m.vert_ex(p(r, y, t), nn(t), m.col, 0.0, [t * 0.3, y], m.id, 1.0, 0, m.layer));
                self.m.quad(id[0], id[1], id[2], id[3]);
            }
        }
    }

    /// A round bar along a line of points.
    pub fn tube(&mut self, pts: &[Vec3], r: f32, n: usize, m: &Mat) {
        for w in pts.windows(2) {
            let d = (w[1] - w[0]).normalize_or_zero();
            if d == Vec3::ZERO {
                continue;
            }
            let u = d.cross(if d.y.abs() > 0.9 { Vec3::X } else { Vec3::Y }).normalize();
            let v = d.cross(u);
            for i in 0..n {
                let (a, b) = (i as f32 / n as f32 * TAU, (i + 1) as f32 / n as f32 * TAU);
                let (na, nb) = (u * a.cos() + v * a.sin(), u * b.cos() + v * b.sin());
                let id = [(w[0], na), (w[0], nb), (w[1], nb), (w[1], na)].map(|(p, q)| self.m.vert_ex(p + q * r, q, m.col, 0.0, [0.0, 0.0], m.id, 1.0, 0, m.layer));
                self.m.quad(id[0], id[1], id[2], id[3]);
            }
        }
    }

    /// Add another build, turned by `q` and moved.
    pub fn place_q(&mut self, o: &Kb, at: Vec3, q: Quat) {
        let base = self.m.vertices.len() as u32;
        self.m.vertices.extend(o.m.vertices.iter().map(|v| {
            let mut v = *v;
            let nv = v.normal;
            let f = |k: u32| ((nv >> k) & 0xff) as u8 as i8 as f32 / 127.0;
            v.pos = (at + q * Vec3::from(v.pos)).to_array();
            v.normal = crate::treegen::pack_snorm(q * v3(f(0), f(8), f(16))) | (nv & 0xff00_0000);
            v
        }));
        self.m.indices.extend(o.m.indices.iter().map(|i| i + base));
    }
    pub fn place(&mut self, o: &Kb, at: Vec3, yaw: f32) {
        self.place_q(o, at, Quat::from_rotation_y(yaw));
    }

    /// A cloth hung in folds from (x0, z) to (x1, z), top to bottom, on both faces.
    #[allow(clippy::too_many_arguments)]
    pub fn drape(&mut self, x0: f32, x1: f32, z: f32, top: f32, bot: f32, fold: f32, m: &Mat) {
        let n = (((x1 - x0) / (fold * 1.6)).round() as usize).clamp(3, 40);
        let at = |i: usize| (x0 + (x1 - x0) * i as f32 / n as f32, z + if i % 2 == 0 { fold * 0.5 } else { -fold * 0.5 });
        for i in 0..n {
            let ((a, za), (b, zb)) = (at(i), at(i + 1));
            let nn = v3(za - zb, 0.0, b - a).normalize();
            for s in [1.0f32, -1.0] {
                self.quad_uv([v3(a, bot, za), v3(b, bot, zb), v3(b, top, zb), v3(a, top, za)], [[a, bot], [b, bot], [b, top], [a, top]], nn * s, m, [0.75, 0.75, 1.0, 1.0]);
            }
        }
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
    let pick = |r: &mut Rng, v: &[[f32; 3]]| v[r.int(0, v.len() as i64 - 1) as usize];
    let w = match e {
        0..=2 => pick(r, &[[0.42, 0.3, 0.19], [0.36, 0.25, 0.16], [0.47, 0.35, 0.23]]),
        3 | 4 => pick(r, &[[0.34, 0.19, 0.11], [0.29, 0.18, 0.11], [0.42, 0.26, 0.15]]),
        _ => pick(r, &[[0.62, 0.45, 0.28], [0.44, 0.3, 0.2], [0.72, 0.57, 0.39], [0.52, 0.37, 0.24]]),
    };
    let c = match e {
        0..=2 if tier < 3 => pick(r, &[[0.42, 0.34, 0.25], [0.35, 0.36, 0.28], [0.45, 0.27, 0.2]]),
        0..=2 => pick(r, &[[0.5, 0.13, 0.12], [0.16, 0.22, 0.4], [0.2, 0.32, 0.2]]),
        3 | 4 => pick(r, &[[0.42, 0.12, 0.13], [0.15, 0.27, 0.2], [0.18, 0.2, 0.34], [0.45, 0.33, 0.18]]),
        _ => pick(r, &[[0.34, 0.4, 0.46], [0.55, 0.53, 0.49], [0.22, 0.31, 0.3], [0.62, 0.42, 0.29], [0.27, 0.29, 0.33], [0.5, 0.55, 0.47]]),
    };
    let c2 = if e < 5 { pick(r, &[[0.72, 0.6, 0.36], [0.6, 0.5, 0.4], [0.35, 0.18, 0.15]]) } else { pick(r, &[[0.82, 0.64, 0.28], [0.75, 0.38, 0.28], [0.3, 0.45, 0.48], [0.85, 0.82, 0.76]]) };
    Colours {
        wood: wood(w),
        dark: wood(shade(w, 0.7)),
        pale: wood(shade(w, 1.25)),
        cloth: fabric(c),
        cloth2: fabric(c2),
        linen: fabric(if e < 3 && tier < 3 { [0.74, 0.68, 0.56] } else { [0.9, 0.89, 0.86] }),
        metal: if e < 5 { bright([0.8, 0.6, 0.3], 0.3) } else { bright([0.85, 0.86, 0.88], 0.2) },
        iron: plain([0.07, 0.07, 0.075], 0.55),
        china: plain([0.93, 0.93, 0.91], 0.22),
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
    pub analog: bool,
}

/// A piece in metres.
pub fn furniture(s: &FurnSpec) -> Mesh {
    let (e, tier) = (era_index(&s.era), tier_index(&s.tier));
    let mut r = Rng::new(s.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 77);
    let c = colours(e, tier, &mut r);
    let [w, h, d] = s.size;
    let mut f = F { k: Kb::default(), c, r, e, tier, w, h, d, analog: s.analog };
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
    f.k.m
}

impl F {
    // -------------------------------------------------------------- shared parts

    /// Four legs at the corners of a w x d rectangle; turned in the joiner's centuries.
    pub fn legs(&mut self, w: f32, d: f32, h: f32, t: f32, m: &Mat) {
        for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let (x, z) = (sx * (w * 0.5 - t * 0.7), sz * (d * 0.5 - t * 0.7));
            if self.e == 3 || self.e == 4 {
                self.k.turned(v3(x, 0.0, z), &[(t * 0.35, 0.0), (t * 0.55, h * 0.12), (t * 0.35, h * 0.2), (t * 0.5, h * 0.6), (t * 0.6, h * 0.75), (t * 0.6, h)], 6, [1.0; 2], m);
            } else {
                self.k.bx([x - t * 0.5, 0.0, z - t * 0.5], [x + t * 0.5, h, z + t * 0.5], m);
            }
        }
    }

    /// Doors or drawer fronts on the +z face at `z`: a grid of panels with handles.
    #[allow(clippy::too_many_arguments)]
    pub fn fronts(&mut self, x0: f32, x1: f32, y0: f32, y1: f32, z: f32, cols: usize, rows: usize, drawer: bool, m: &Mat) {
        let (cw, rh) = ((x1 - x0) / cols as f32, (y1 - y0) / rows as f32);
        let metal = self.c.metal;
        for i in 0..cols {
            for j in 0..rows {
                let (a, b) = (x0 + cw * i as f32 + 0.004, x0 + cw * (i + 1) as f32 - 0.004);
                let (p, q) = (y0 + rh * j as f32 + 0.004, y0 + rh * (j + 1) as f32 - 0.004);
                self.k.bx([a, p, z], [b, q, z + 0.018], m);
                // older joinery and shaker kitchens have a frame round a sunk panel
                if (self.e < 5 || self.tier == 3) && b - a > 0.2 && q - p > 0.16 {
                    let t = 0.05;
                    self.k.bx([a, p, z + 0.018], [a + t, q, z + 0.028], m);
                    self.k.bx([b - t, p, z + 0.018], [b, q, z + 0.028], m);
                    self.k.bx([a + t, p, z + 0.018], [b - t, p + t, z + 0.028], m);
                    self.k.bx([a + t, q - t, z + 0.018], [b - t, q, z + 0.028], m);
                }
                if drawer {
                    let (cx, cy) = ((a + b) * 0.5, (p + q) * 0.5);
                    if self.e < 5 {
                        for s in if b - a > 0.6 { vec![-0.25, 0.25] } else { vec![0.0] } {
                            self.k.turned(v3(cx + s * (b - a), cy, z + 0.036), &[(0.0, -0.014), (0.014, 0.0), (0.0, 0.014)], 6, [1.0; 2], &metal);
                        }
                    } else {
                        let l = (b - a) * 0.22;
                        self.k.bx([cx - l, q - 0.045, z + 0.018], [cx + l, q - 0.035, z + 0.04], &metal);
                    }
                } else {
                    // handles meet in the middle of a pair of doors
                    let hx = if i % 2 == 0 && i + 1 < cols || cols == 1 { b - 0.035 } else { a + 0.035 };
                    let hy = if y0 > 1.0 { p + 0.12 } else if q > 1.4 { 1.05 } else { q - 0.12 };
                    self.k.bx([hx - 0.006, hy - 0.06, z + 0.03], [hx + 0.006, hy + 0.06, z + 0.05], &metal);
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
        let (wd, dark, cloth, metal) = (self.c.wood, self.c.dark, self.c.cloth, self.c.metal);
        match kind {
            // office chair: star base, gas spring, shell
            9 => {
                let black = plain([0.09, 0.09, 0.1], 0.6);
                for i in 0..5 {
                    let a = i as f32 / 5.0 * TAU;
                    let p = v3(a.cos() * 0.28, 0.06, a.sin() * 0.28);
                    self.k.beam(v3(0.0, 0.1, 0.0), p, Vec3::Y, 0.045, 0.03, &black);
                    self.k.bx([p.x - 0.025, 0.0, p.z - 0.025], [p.x + 0.025, 0.05, p.z + 0.025], &black);
                }
                self.k.prism(Vec3::ZERO, 0.028, 0.1, 0.42, 6, &metal, false);
                self.k.soft([-0.24, 0.42, -0.23], [0.24, 0.5, 0.24], 0.035, &cloth);
                self.k.bx([-0.03, 0.44, -0.29], [0.03, 0.7, -0.265], &black);
                self.k.soft([-0.22, 0.6, -0.29], [0.22, 1.02, -0.235], 0.025, &cloth);
                for s in [-1.0f32, 1.0] {
                    self.k.bx([s * 0.27 - 0.02, 0.64, -0.12], [s * 0.27 + 0.02, 0.665, 0.12], &black);
                    self.k.bx([s * 0.27 - 0.012, 0.44, -0.03], [s * 0.27 + 0.012, 0.64, 0.03], &black);
                }
            }
            // a three-legged stool: old houses
            1 => {
                self.k.turned(Vec3::ZERO, &[(0.0, 0.4), (0.17, 0.4), (0.18, 0.42), (0.18, 0.44), (0.0, 0.445)], 12, [1.0; 2], &wd);
                for (x, z) in [(-0.1, -0.07), (0.1, -0.07), (0.0, 0.11)] {
                    self.k.tube(&[v3(x * 1.5, 0.0, z * 1.5), v3(x, 0.41, z)], 0.019, 6, &dark);
                }
            }
            // steel frame and plastic shell: schools, canteens
            8 => {
                self.k.soft([-0.21, 0.43, -0.2], [0.21, 0.46, 0.22], 0.012, &cloth);
                self.k.soft([-0.2, 0.56, -0.24], [0.2, 0.82, -0.215], 0.012, &cloth);
                for s in [-1.0f32, 1.0] {
                    self.k.tube(&[v3(s * 0.19, 0.0, 0.2), v3(s * 0.17, 0.43, 0.16)], 0.011, 5, &metal);
                    self.k.tube(&[v3(s * 0.19, 0.0, -0.22), v3(s * 0.17, 0.44, -0.18), v3(s * 0.17, 0.8, -0.24)], 0.011, 5, &metal);
                }
            }
            // a wooden dining chair: raked back, slats or a pad
            _ => {
                let t = 0.036;
                for s in [-1.0f32, 1.0] {
                    self.k.bx([s * 0.19 - t * 0.5, 0.0, 0.17], [s * 0.19 + t * 0.5, 0.44, 0.17 + t], &wd);
                    self.k.beam(v3(s * 0.19, 0.0, -0.2), v3(s * 0.19, 0.46, -0.19), Vec3::X, t, t, &wd);
                    self.k.beam(v3(s * 0.19, 0.45, -0.19), v3(s * 0.185, 0.94, -0.26), Vec3::X, t, t, &wd);
                    self.k.bx([s * 0.19 - 0.01, 0.2, -0.19], [s * 0.19 + 0.01, 0.225, 0.18], &wd);
                }
                self.k.bx([-0.19, 0.38, 0.165], [0.19, 0.44, 0.185], &wd);
                self.k.bx([-0.21, 0.44, -0.21], [0.21, 0.462, 0.22], &wd);
                if self.tier >= 2 {
                    self.k.soft([-0.2, 0.46, -0.18], [0.2, 0.5, 0.21], 0.018, &cloth);
                }
                self.k.beam(v3(-0.2, 0.9, -0.255), v3(0.2, 0.9, -0.255), v3(0.0, 0.14, 1.0), 0.09, 0.022, &wd);
                if self.e >= 5 {
                    self.k.beam(v3(-0.18, 0.7, -0.228), v3(0.18, 0.7, -0.228), v3(0.0, 0.14, 1.0), 0.07, 0.018, &wd);
                } else {
                    for i in 0..4 {
                        let x = -0.12 + i as f32 * 0.08;
                        self.k.beam(v3(x, 0.46, -0.195), v3(x, 0.88, -0.25), v3(0.0, 0.1, 1.0), 0.028, 0.014, &wd);
                    }
                }
            }
        }
    }

    /// A row of upright books on a shelf from x0 to x1.
    #[allow(clippy::too_many_arguments)]
    pub fn books(&mut self, x0: f32, x1: f32, y: f32, z0: f32, z1: f32, hmax: f32) {
        const C: [[f32; 3]; 9] = [[0.45, 0.12, 0.1], [0.12, 0.22, 0.38], [0.16, 0.32, 0.2], [0.78, 0.72, 0.58], [0.3, 0.2, 0.14], [0.7, 0.5, 0.2], [0.2, 0.2, 0.22], [0.55, 0.3, 0.35], [0.86, 0.85, 0.82]];
        let end = x0 + (x1 - x0) * self.r.range([0.6, 1.0]);
        let mut x = x0;
        while x < end - 0.02 {
            // runs of matching volumes read as sets and keep the mesh small
            let t = self.r.range([0.03, 0.11]).min(end - x);
            let h = hmax * self.r.range([0.68, 0.94]);
            let dz = self.r.range([0.0, 0.04]);
            let c = C[self.r.int(0, if self.e < 5 { 5 } else { 8 }) as usize];
            self.k.bx([x + 0.001, y, z0], [x + t - 0.001, y + h, z1 - dz], &plain(c, 0.75));
            x += t;
        }
    }

    pub fn pot(&mut self, c: Vec3, r: f32, h: f32, m: &Mat) {
        self.k.turned(c, &[(r * 0.6, 0.0), (r, h * 0.35), (r * 0.95, h * 0.6), (r * 0.55, h * 0.85), (r * 0.7, h), (r * 0.55, h * 0.97), (0.0, h * 0.8)], 9, [1.0; 2], m);
    }

    pub fn table_lamp(&mut self, at: Vec3) {
        let (metal, linen, cloth) = (self.c.metal, self.c.linen, self.c.cloth);
        if self.e < 4 {
            self.k.turned(at, &[(0.05, 0.0), (0.05, 0.015), (0.012, 0.03), (0.012, 0.09), (0.03, 0.1)], 8, [1.0; 2], &metal);
            self.k.prism(at, 0.011, 0.1, 0.2, 6, &linen, true);
        } else if self.e == 4 {
            self.k.turned(at, &[(0.06, 0.0), (0.05, 0.02), (0.02, 0.06), (0.06, 0.12), (0.04, 0.17)], 10, [1.0; 2], &metal);
            self.k.turned(at, &[(0.03, 0.17), (0.055, 0.24), (0.028, 0.34), (0.028, 0.38)], 10, [1.0; 2], &plain([0.95, 0.9, 0.78], 0.3));
        } else {
            self.k.turned(at, &[(0.06, 0.0), (0.055, 0.012), (0.02, 0.03), (0.045, 0.12), (0.012, 0.2), (0.012, 0.24)], 10, [1.0; 2], &cloth);
            self.k.turned(at, &[(0.13, 0.22), (0.09, 0.4), (0.088, 0.4), (0.128, 0.22)], 12, [1.0; 2], &plain([0.95, 0.88, 0.74], 0.9));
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
                    self.k.prism(v3(s * (w - 0.03), 0.0, z), 0.022, 0.0, top, 8, &iron, false);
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
            // a platform on short legs with a padded or panelled headboard
            self.legs(self.w - 0.1, self.d - 0.1, 0.16, 0.05, &dark);
            self.k.bx([-w, 0.16, -d + 0.05], [w, base, d], &wd);
            if self.r.chance(0.55) {
                self.k.soft([-w - 0.02, 0.12, -d], [w + 0.02, 1.08, -d + 0.09], 0.035, &cloth);
            } else {
                self.k.bx([-w - 0.02, 0.12, -d], [w + 0.02, 1.0, -d + 0.045], &wd);
                self.k.bx([-w - 0.03, 1.0, -d], [w + 0.03, 1.03, -d + 0.07], &wd);
            }
        }
        let (z0, z1) = (-d + if self.e >= 5 { 0.09 } else { 0.06 }, d - 0.04);
        let top = 0.52;
        self.k.soft([-w + 0.035, base - 0.02, z0], [w - 0.035, top, z1], 0.05, &linen);
        // blankets hang over the sides, turned down at the pillows
        self.k.soft([-w + 0.005, 0.27, z0 + 0.62], [w - 0.005, top + 0.055, z1 + 0.02], 0.055, &cloth);
        self.k.soft([-w, 0.33, z0 + 0.5], [w, top + 0.068, z0 + 0.72], 0.05, &linen);
        if self.tier >= 2 {
            let zt = z1 - self.d * 0.27;
            self.k.soft([-w - 0.005, 0.3, zt], [w + 0.005, top + 0.075, zt + 0.42], 0.05, &cloth2);
        }
        let n = if self.w > 1.25 { 2 } else { 1 };
        let pw = (self.w - 0.14) / n as f32;
        for i in 0..n {
            let x = -w + 0.07 + pw * i as f32;
            self.k.soft([x + 0.02, top - 0.01, z0 + 0.05], [x + pw - 0.02, top + 0.13, z0 + 0.46], 0.065, &linen);
            if self.e >= 5 && self.w > 1.25 {
                self.k.soft([x + 0.12, top + 0.02, z0 + 0.38], [x + pw - 0.12, top + 0.3, z0 + 0.5], 0.055, &cloth2);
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
        let (white, blue) = (plain([0.88, 0.89, 0.9], 0.4), plain([0.45, 0.62, 0.74], 0.95));
        let (metal, linen, iron) = (self.c.metal, self.c.linen, self.c.iron);
        self.k.bx([-w + 0.12, 0.15, -d + 0.25], [w - 0.12, 0.25, d - 0.25], &white);
        for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0f32, 1.0f32)] {
            self.k.soft([x * (w - 0.1) - 0.02, 0.0, z * (d - 0.2) - 0.06], [x * (w - 0.1) + 0.02, 0.12, z * (d - 0.2) + 0.06], 0.018, &iron);
            self.k.bx([x * (w - 0.1) - 0.02, 0.1, z * (d - 0.2) - 0.02], [x * (w - 0.1) + 0.02, 0.45, z * (d - 0.2) + 0.02], &metal);
        }
        self.k.bx([-w + 0.02, 0.42, -d + 0.08], [w - 0.02, 0.5, d - 0.08], &white);
        self.k.soft([-w, 0.35, -d], [w, 1.0, -d + 0.05], 0.022, &white);
        self.k.soft([-w, 0.35, d - 0.05], [w, 0.85, d], 0.022, &white);
        self.k.soft([-w + 0.04, 0.48, -d + 0.07], [w - 0.04, 0.63, d - 0.07], 0.05, &linen);
        self.k.soft([-w + 0.03, 0.5, -d + 0.75], [w - 0.03, 0.665, d - 0.07], 0.05, &blue);
        self.k.soft([-w + 0.15, 0.62, -d + 0.1], [w - 0.15, 0.76, -d + 0.5], 0.065, &linen);
        for s in [-1.0f32, 1.0] {
            for y in [0.68, 0.76, 0.84] {
                self.k.tube(&[v3(s * w, y, -d + 0.35), v3(s * w, y, 0.25)], 0.01, 5, &metal);
            }
        }
        self.k.tube(&[v3(w - 0.03, 0.4, -d + 0.03), v3(w - 0.03, 1.9, -d + 0.03), v3(w - 0.2, 1.9, -d + 0.03)], 0.01, 5, &metal);
        self.k.soft([w - 0.24, 1.62, -d], [w - 0.13, 1.86, -d + 0.05], 0.02, &plain([0.85, 0.92, 0.95], 0.3));
    }

    // -------------------------------------------------------------- storage

    fn drawers(&mut self, cols: usize, rows: usize, bedside: bool) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark, cloth2, metal) = (self.c.wood, self.c.dark, self.c.cloth2, self.c.metal);
        let leg = if self.e == 5 || self.e == 3 { 0.14 } else { 0.07 };
        self.legs(self.w, self.d, leg, 0.05, &dark);
        self.k.bx([-w + 0.01, leg, -d], [w - 0.01, h - 0.025, d - 0.025], &wd);
        self.k.bx([-w - 0.01, h - 0.025, -d], [w + 0.01, h, d], &dark);
        self.fronts(-w + 0.02, w - 0.02, leg + 0.01, h - 0.035, d - 0.025, cols, rows, true, &wd);
        if bedside {
            self.table_lamp(v3(0.02, h, -0.05));
            self.k.bx([-w + 0.04, h, 0.02], [-w + 0.17, h + 0.03, 0.17], &cloth2);
        } else {
            // a vase, a box and a looking glass
            self.pot(v3(w * 0.62, h, 0.0), 0.07, 0.24, &cloth2);
            self.k.bx([-w * 0.75, h, -0.12], [-w * 0.3, h + 0.09, 0.1], &dark);
            self.k.bx([-0.13, h, -d + 0.03], [0.13, h + 0.3, -d + 0.05], &metal);
            self.k.bx([-0.11, h + 0.02, -d + 0.05], [0.11, h + 0.28, -d + 0.053], &bright([0.95, 0.97, 0.98], 0.08));
        }
    }

    fn filing(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let m = if self.e < 5 { self.c.wood } else { plain([0.55, 0.58, 0.6], 0.45) };
        self.k.bx([-w, 0.0, -d], [w, h, d - 0.02], &m);
        self.fronts(-w + 0.01, w - 0.01, 0.05, h - 0.01, d - 0.02, 1, 4, true, &m);
    }

    fn wardrobe(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let modern = self.e >= 5;
        let m = if modern && self.r.chance(0.5) { plain([0.88, 0.87, 0.84], 0.5) } else { self.c.wood };
        let dark = self.c.dark;
        self.k.bx([-w, 0.08, -d], [w, h - 0.03, d - 0.03], &m);
        self.k.bx([-w + 0.02, 0.0, -d], [w - 0.02, 0.08, d - 0.06], &dark);
        if modern {
            self.k.bx([-w, h - 0.03, -d], [w, h, d - 0.01], &m);
            self.fronts(-w + 0.005, w - 0.005, 0.09, h - 0.04, d - 0.03, 2, 1, false, &m);
        } else {
            // cornice, doors over a drawer
            for (o, y) in [(0.015, h - 0.05), (0.035, h - 0.03), (0.055, h - 0.015)] {
                self.k.bx([-w - o, y, -d], [w + o, y + 0.02, d + o - 0.02], &dark);
            }
            self.fronts(-w + 0.02, w - 0.02, 0.1, 0.42, d - 0.03, 1, 1, true, &m);
            self.fronts(-w + 0.02, w - 0.02, 0.44, h - 0.08, d - 0.03, 2, 1, false, &m);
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
        let (dark, cloth) = (self.c.dark, self.c.cloth);
        let m = if steel { plain([0.85, 0.85, 0.84], 0.4) } else if self.e >= 5 && what == "stores" { plain([0.82, 0.8, 0.76], 0.6) } else { self.c.wood };
        let t = 0.025;
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * (w - t * 0.5) - t * 0.5, 0.0, -d], [s * (w - t * 0.5) + t * 0.5, h, d], &m);
        }
        self.k.bx([-w + t, 0.0, -d], [w - t, h, -d + 0.012], &if steel { m } else { dark });
        self.k.bx([-w + t, h - t, -d], [w - t, h, d], &m);
        if self.e < 5 && what == "books" {
            self.k.bx([-w - 0.03, h - 0.01, -d], [w + 0.03, h + 0.04, d + 0.03], &m);
        }
        let n = if what == "books" { 5 } else { 4 };
        let foot = 0.08;
        let step = (h - foot - t) / n as f32;
        let goods = [[0.68, 0.16, 0.13], [0.14, 0.3, 0.52], [0.82, 0.66, 0.2], [0.22, 0.42, 0.26], [0.86, 0.85, 0.81], [0.42, 0.24, 0.4], [0.78, 0.42, 0.16], [0.16, 0.16, 0.18], [0.55, 0.7, 0.74], [0.62, 0.5, 0.36]];
        for i in 0..n {
            let y = foot + step * i as f32;
            self.k.bx([-w + t, y - t, -d + 0.012], [w - t, y, d - 0.005], &m);
            let (x0, x1) = (-w + t + 0.01, w - t - 0.01);
            match what {
                // storage boxes at the bottom
                "books" if i == 0 && self.e >= 5 => {
                    let bw = (x1 - x0) / 2.0;
                    for b in 0..2 {
                        self.k.bx([x0 + bw * b as f32 + 0.01, y, -d + 0.03], [x0 + bw * (b + 1) as f32 - 0.01, y + step * 0.75, d - 0.03], &cloth);
                    }
                }
                "books" => self.books(x0, x1, y, -d + 0.04, d - 0.03, step - t),
                "stores" => {
                    let mut x = x0;
                    while x < x1 - 0.12 {
                        let bw = self.r.range([0.12, 0.28]).min(x1 - x);
                        let bh = step * self.r.range([0.4, 0.78]);
                        let c = [[0.78, 0.7, 0.55], [0.6, 0.45, 0.3], [0.82, 0.8, 0.74], [0.5, 0.52, 0.45]][self.r.int(0, 3) as usize];
                        if self.r.chance(0.5) {
                            let clay = plain(if self.e < 5 { [0.6, 0.38, 0.26] } else { c }, 0.6);
                            self.pot(v3(x + bw * 0.5, y, 0.0), (bw * 0.42).min(d * 0.8), bh, &clay);
                        } else {
                            self.k.bx([x + 0.01, y, -d + 0.04], [x + bw - 0.01, y + bh, d - 0.04], &plain(c, 0.9));
                        }
                        x += bw;
                    }
                }
                _ => {
                    // faced-up stock: runs of one product, as boxes, tins, bottles or bags
                    let mut x = x0;
                    while x < x1 - 0.1 {
                        let run = self.r.range([0.25, 0.5]).min(x1 - x);
                        let (g, tag) = (goods[self.r.int(0, goods.len() as i64 - 1) as usize], goods[self.r.int(0, goods.len() as i64 - 1) as usize]);
                        let (g, tag) = (plain(g, 0.45), plain(shade(tag, 1.1), 0.5));
                        let kind = if self.e < 4 { 3 } else { self.r.int(0, 3) };
                        let bh = step * self.r.range([0.45, 0.75]);
                        let size = [0.13, 0.085, 0.09, 0.16][kind as usize];
                        let k = (run / size).max(1.0) as usize;
                        let front = d - 0.04;
                        for j in 0..k {
                            let (a, b) = (x + run * j as f32 / k as f32 + 0.004, x + run * (j + 1) as f32 / k as f32 - 0.004);
                            let c = (a + b) * 0.5;
                            match kind {
                                0 => {
                                    self.k.bx([a, y, -d + 0.06], [b, y + bh, front], &g);
                                    self.k.bx([a + 0.012, y + bh * 0.45, front], [b - 0.012, y + bh * 0.8, front + 0.001], &tag);
                                }
                                1 => {
                                    let r = (b - a) * 0.5;
                                    for q in 0..2 {
                                        let y = y + q as f32 * 0.105;
                                        self.k.prism(v3(c, 0.0, front - r), r, y, y + 0.1, 8, &if q == 0 { g } else { tag }, true);
                                    }
                                    self.k.bx([a, y, -d + 0.06], [b, y + 0.2, front - r * 2.0], &g);
                                }
                                2 => {
                                    let r = (b - a) * 0.5;
                                    self.k.turned(v3(c, y, front - r), &[(r, 0.0), (r, bh * 0.6), (r * 0.35, bh * 0.8), (r * 0.4, bh), (0.0, bh)], 8, [1.0; 2], &g);
                                    self.k.prism(v3(c, 0.0, front - r), r + 0.001, y + bh * 0.15, y + bh * 0.45, 8, &tag, false);
                                }
                                _ => {
                                    let m = if self.e < 4 { plain([[0.72, 0.62, 0.45], [0.5, 0.36, 0.22], [0.62, 0.38, 0.26], [0.8, 0.75, 0.64]][j % 4], 0.9) } else { g };
                                    self.k.soft([a, y, -d + 0.06], [b, y + bh * 0.8, front], 0.03, &m);
                                }
                            }
                        }
                        x += run;
                    }
                    if steel {
                        self.k.bx([x0, y - 0.04, d - 0.005], [x1, y + 0.005, d + 0.003], &plain([0.95, 0.9, 0.4], 0.5));
                    }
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
            let arm = if self.e < 5 { 0.17 } else { 0.2 };
            let base = self.apart(|f| f.legs(f.w - 0.08, 0.8, 0.13, 0.05, &dark));
            self.k.place(&base, v3(0.0, 0.0, (z0 + z1) * 0.5), 0.0);
            self.k.soft([-w, 0.12, z0], [w, 0.32, z1], 0.04, &cloth);
            self.k.soft([-w + 0.05, 0.2, z0], [w - 0.05, 0.84, z0 + 0.24], 0.08, &cloth);
            for (a, b) in [(-w, -w + arm), (w - arm, w)] {
                self.k.soft([a, 0.12, z0 + 0.02], [b, 0.62, z1], 0.07, &cloth);
                if self.e < 5 {
                    self.k.tube(&[v3((a + b) * 0.5, 0.6, z0 + 0.05), v3((a + b) * 0.5, 0.6, z1 - 0.01)], 0.095, 10, &cloth);
                }
            }
            let n = if self.w > 1.9 { 3 } else { 2 };
            let cw = (self.w - arm * 2.0) / n as f32;
            for i in 0..n {
                let x = -w + arm + cw * i as f32;
                self.k.soft([x + 0.004, 0.3, z0 + 0.2], [x + cw - 0.004, 0.46, z1 - 0.01], 0.045, &cloth);
                self.k.soft([x + 0.01, 0.44, z0 + 0.14], [x + cw - 0.01, 0.8, z0 + 0.33], 0.08, &cloth);
            }
            for (x, m) in [(-w + arm + 0.05, cloth2), (w - arm - 0.45, linen)] {
                self.k.soft([x, 0.46, z0 + 0.3], [x + 0.4, 0.8, z0 + 0.43], 0.06, &m);
            }
        }
        // coffee table
        if self.d > 1.3 {
            let (a, b, zc) = (0.5f32.min(w * 0.5), z1 + 0.1, self.d * 0.5);
            if self.e >= 5 && self.r.chance(0.35) {
                self.k.bx([-a, 0.4, b], [a, 0.42, zc], &clear_glass());
                for s in [-1.0f32, 1.0] {
                    // a hoop of bar at each end
                    let (x, z0, z1) = (s * a * 0.8, b + 0.04, zc - 0.04);
                    self.k.tube(&[v3(x, 0.39, z0), v3(x, 0.012, z0), v3(x, 0.012, z1), v3(x, 0.39, z1)], 0.012, 6, &metal);
                    self.k.tube(&[v3(x, 0.39, z0), v3(x, 0.39, z1)], 0.012, 6, &metal);
                }
            } else {
                let t = self.apart(|f| f.legs(a * 2.0, zc - b, 0.38, 0.045, &dark));
                self.k.place(&t, v3(0.0, 0.0, (b + zc) * 0.5), 0.0);
                self.k.soft([-a - 0.02, 0.38, b - 0.01], [a + 0.02, 0.42, zc], 0.012, &wd);
            }
            // books and a bowl
            self.k.bx([-a * 0.6, 0.42, b + 0.08], [-a * 0.6 + 0.24, 0.45, b + 0.25], &cloth2);
            self.k.bx([-a * 0.6 + 0.02, 0.45, b + 0.09], [-a * 0.6 + 0.21, 0.47, b + 0.24], &linen);
            self.k.turned(v3(a * 0.4, 0.42, (b + zc) * 0.5), &[(0.05, 0.0), (0.11, 0.05), (0.1, 0.05), (0.0, 0.015)], 10, [1.0; 2], &china);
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
        self.legs(self.w - 0.1, self.d - 0.1, 0.16, 0.045, &dark);
        self.k.soft([-w + 0.05, 0.14, -d + 0.04], [w - 0.05, 0.32, d - 0.02], 0.05, &cloth);
        let top = if self.e < 5 { 1.05 } else { 0.86 };
        self.k.soft([-w + 0.07, 0.25, -d], [w - 0.07, top, -d + 0.2], 0.08, &cloth);
        for (a, b) in [(-w, -w + 0.15), (w - 0.15, w)] {
            self.k.soft([a, 0.16, -d + 0.05], [b, 0.58, d - 0.02], 0.065, &cloth);
            if self.e < 5 {
                // wings
                self.k.soft([a + 0.03, 0.55, -d + 0.03], [b - 0.03, top - 0.05, -d + 0.36], 0.045, &cloth);
            }
        }
        self.k.soft([-w + 0.15, 0.3, -d + 0.14], [w - 0.15, 0.46, d - 0.03], 0.05, &cloth);
        self.k.soft([-0.2, 0.46, -d + 0.2], [0.2, 0.78, -d + 0.33], 0.055, &cloth2);
    }

    fn tv(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let (wd, dark, iron, china) = (self.c.wood, self.c.dark, self.c.iron, self.c.china);
        let h = 0.48;
        self.legs(self.w - 0.2, self.d - 0.06, 0.13, 0.04, &dark);
        self.k.bx([-w, 0.13, -d], [w, h, d - 0.02], &wd);
        let x = self.w / 6.0;
        self.fronts(-w + 0.01, -x, 0.14, h - 0.01, d - 0.02, 1, 2, true, &wd);
        self.fronts(x, w - 0.01, 0.14, h - 0.01, d - 0.02, 1, 2, true, &wd);
        self.k.bx([-x + 0.02, 0.17, d - 0.02], [x - 0.02, h - 0.03, d - 0.016], &iron);
        self.k.bx([-x + 0.05, 0.19, d - 0.016], [x - 0.05, 0.25, d - 0.006], &plain([0.16, 0.16, 0.17], 0.3));
        // a thin screen on its stand
        let sw = (self.w * 0.45).min(0.72);
        let sh = sw * 1.125;
        self.k.bx([-0.2, h, -0.1], [0.2, h + 0.012, 0.1], &iron);
        self.k.bx([-0.03, h, -0.03], [0.03, h + 0.1, 0.0], &iron);
        self.k.bx([-sw, h + 0.08, -0.03], [sw, h + 0.08 + sh, 0.01], &iron);
        self.k.bx([-sw + 0.008, h + 0.09, 0.01], [sw - 0.008, h + 0.07 + sh, 0.013], &plain([0.015, 0.017, 0.022], 0.21));
        self.k.soft([-0.4, h, 0.1], [0.4, h + 0.055, 0.17], 0.02, &iron);
        self.pot(v3(w - 0.08, h, 0.12), 0.05, 0.12, &china);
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
        let (wd, dark, metal, iron, china, cloth2) = (self.c.wood, self.c.dark, self.c.metal, self.c.iron, self.c.china, self.c.cloth2);
        let meeting = item == "conference_table";
        self.k.soft([-w * 0.5, h - 0.04, -d * 0.5], [w * 0.5, h, d * 0.5], 0.012, &wd);
        if meeting && self.e >= 5 {
            for s in [-1.0f32, 1.0] {
                self.k.bx([s * w * 0.32 - 0.04, 0.03, -d * 0.12], [s * w * 0.32 + 0.04, h - 0.04, d * 0.12], &metal);
                self.k.soft([s * w * 0.32 - 0.05, 0.0, -d * 0.36], [s * w * 0.32 + 0.05, 0.035, d * 0.36], 0.015, &metal);
            }
            self.k.soft([-0.09, h, -0.09], [0.09, h + 0.03, 0.09], 0.014, &iron);
        } else {
            self.k.bx([-w * 0.5 + 0.08, h - 0.12, -d * 0.5 + 0.08], [w * 0.5 - 0.08, h - 0.04, d * 0.5 - 0.08], &dark);
            self.legs(w - 0.04, d - 0.04, h - 0.04, 0.065, &dark);
        }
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
            let out = self.r.range([0.06, 0.16]);
            let turn = self.r.range([-0.1, 0.1]);
            self.k.place(&chair, p + back * out, yaw + turn);
        }
        if meeting {
            return;
        }
        // a runner and a bowl of fruit
        if self.tier >= 2 {
            self.k.bx([-w * 0.42, h, -0.16], [w * 0.42, h + 0.004, 0.16], &cloth2);
        }
        self.k.turned(v3(0.0, h, 0.0), &[(0.06, 0.0), (0.15, 0.07), (0.14, 0.07), (0.0, 0.02)], 12, [1.0; 2], &china);
        for i in 0..5 {
            let a = i as f32 * 1.3;
            let c = if i % 2 == 0 { [0.75, 0.16, 0.1] } else { [0.85, 0.55, 0.12] };
            self.k.turned(v3(a.cos() * 0.065, h + 0.03, a.sin() * 0.065), &[(0.0, 0.0), (0.03, 0.012), (0.036, 0.034), (0.026, 0.06), (0.0, 0.066)], 7, [1.0; 2], &plain(c, 0.4));
        }
    }

    fn trestle(&mut self) {
        let (w, d, h) = (self.w, self.d, self.h);
        let (wd, dark, pale) = (self.c.wood, self.c.dark, self.c.pale);
        // three thick boards on crossed trestles
        for i in 0..3 {
            let z = -d * 0.5 + d * i as f32 / 3.0;
            self.k.bx([-w * 0.5, h - 0.05, z + 0.003], [w * 0.5, h, z + d / 3.0 - 0.003], if i == 1 { &pale } else { &wd });
        }
        for s in [-1.0f32, 1.0] {
            let x = s * w * 0.36;
            self.k.beam(v3(x, 0.0, -d * 0.42), v3(x, h - 0.05, d * 0.3), Vec3::X, 0.07, 0.05, &dark);
            self.k.beam(v3(x + 0.05, 0.0, d * 0.42), v3(x + 0.05, h - 0.05, -d * 0.3), Vec3::X, 0.07, 0.05, &dark);
        }
        self.k.bx([-w * 0.36, h * 0.42, -0.025], [w * 0.36, h * 0.42 + 0.07, 0.025], &dark);
        // benches both sides
        for s in [-1.0f32, 1.0] {
            let z = s * (d * 0.5 + 0.2);
            self.k.bx([-w * 0.45, 0.4, z - 0.14], [w * 0.45, 0.45, z + 0.14], &wd);
            for x in [-w * 0.34, w * 0.34] {
                self.k.bx([x - 0.025, 0.0, z - 0.12], [x + 0.025, 0.4, z + 0.12], &dark);
            }
        }
        // a jug, bowls and a loaf
        self.pot(v3(w * 0.2, h, 0.02), 0.08, 0.22, &plain([0.6, 0.38, 0.26], 0.7));
        for (x, z) in [(-0.3f32, 0.17), (0.02, 0.17), (0.6, -0.15), (-0.62, -0.17)] {
            self.k.turned(v3(x * w * 0.6, h, z), &[(0.05, 0.0), (0.1, 0.035), (0.09, 0.035), (0.0, 0.012)], 9, [1.0; 2], &pale);
        }
        self.k.soft([-w * 0.12, h, -0.16], [-w * 0.12 + 0.22, h + 0.09, -0.03], 0.045, &plain([0.66, 0.45, 0.24], 0.95));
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
        let (wd, dark, iron, linen, cloth2) = (self.c.wood, self.c.dark, self.c.iron, self.c.linen, self.c.cloth2);
        self.k.soft([-w, h - 0.03, -d], [w, h, d], 0.008, &wd);
        if self.e < 5 && self.tier >= 2 {
            // a pedestal desk with a leather top
            for (a, b) in [(-w + 0.02, -w + 0.42), (w - 0.42, w - 0.02)] {
                self.k.bx([a, 0.04, -d + 0.02], [b, h - 0.03, d - 0.05], &dark);
                self.fronts(a, b, 0.06, h - 0.05, d - 0.05, 1, 3, true, &wd);
            }
            self.k.bx([-w + 0.08, h, -d + 0.08], [w - 0.08, h + 0.002, d - 0.08], &plain([0.12, 0.25, 0.17], 0.5));
        } else {
            self.legs(self.w - 0.03, self.d - 0.03, h - 0.03, 0.045, &dark);
            let (a, b) = (w - 0.45, w - 0.04);
            self.k.bx([a, 0.3, -d + 0.03], [b, h - 0.03, d - 0.05], &dark);
            self.fronts(a, b, 0.31, h - 0.04, d - 0.05, 1, 2, true, &wd);
        }
        self.k.bx([-w + 0.05, h - 0.3, -d + 0.02], [w - 0.05, h - 0.03, -d + 0.035], &dark);
        if self.e >= 5 {
            // laptop, lamp and mug
            let g = plain([0.6, 0.61, 0.63], 0.35);
            let at = v3(-0.08, h, 0.02);
            self.k.bx([at.x - 0.16, h, at.z - 0.11], [at.x + 0.16, h + 0.014, at.z + 0.11], &g);
            self.k.beam(at + v3(0.0, 0.11, -0.145) - Vec3::X * 0.16, at + v3(0.0, 0.11, -0.145) + Vec3::X * 0.16, v3(0.0, 0.33, 1.0), 0.21, 0.008, &g);
            self.k.beam(at + v3(0.0, 0.112, -0.14) - Vec3::X * 0.15, at + v3(0.0, 0.112, -0.14) + Vec3::X * 0.15, v3(0.0, 0.33, 1.0), 0.19, 0.006, &plain([0.08, 0.12, 0.2], 0.25));
            let l = v3(-w + 0.16, h, -d + 0.16);
            self.k.turned(l, &[(0.07, 0.0), (0.07, 0.015), (0.0, 0.02)], 10, [1.0; 2], &iron);
            self.k.tube(&[l, l + v3(0.02, 0.28, -0.03), l + v3(0.2, 0.44, 0.04)], 0.008, 5, &iron);
            self.k.turned(l + v3(0.2, 0.36, 0.04), &[(0.075, 0.0), (0.03, 0.09), (0.0, 0.1)], 10, [1.0; 2], &iron);
            self.k.turned(v3(w - 0.2, h, -d + 0.15), &[(0.035, 0.0), (0.04, 0.09), (0.035, 0.09), (0.03, 0.02)], 9, [1.0; 2], &cloth2);
        } else {
            self.table_lamp(v3(-w + 0.18, h, -d + 0.16));
            self.k.bx([-0.15, h, -0.05], [0.12, h + 0.006, 0.2], &linen);
            self.k.turned(v3(0.25, h, -0.1), &[(0.035, 0.0), (0.035, 0.04), (0.015, 0.05)], 8, [1.0; 2], &iron);
            self.books(0.32, w - 0.05, h, -d + 0.04, -d + 0.2, 0.24);
        }
        let ch = self.chair(if self.e >= 5 { 9 } else if self.e < 3 { 1 } else { 0 });
        self.k.place(&ch, v3(-0.1, 0.0, d + 0.18), PI + 0.25);
    }

    fn workstation(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let white = plain([0.86, 0.86, 0.84], 0.4);
        let (metal, iron, cloth) = (self.c.metal, self.c.iron, self.c.cloth);
        self.k.soft([-w, h - 0.025, -d], [w, h, d], 0.008, &white);
        for x in [-w + 0.05, w - 0.05] {
            self.k.bx([x - 0.025, 0.0, -d + 0.05], [x + 0.025, 0.03, d - 0.05], &metal);
            self.k.bx([x - 0.025, 0.03, -0.04], [x + 0.025, h - 0.02, 0.04], &metal);
        }
        self.k.soft([-w, h - 0.1, -d - 0.02], [w, h + 0.4, -d + 0.015], 0.012, &cloth);
        for x in [-0.31f32, 0.31] {
            self.k.bx([x - 0.29, h + 0.12, -d + 0.13], [x + 0.29, h + 0.46, -d + 0.15], &iron);
            self.k.bx([x - 0.28, h + 0.13, -d + 0.15], [x + 0.28, h + 0.45, -d + 0.153], &plain([0.05, 0.09, 0.15], 0.22));
        }
        self.k.bx([-0.03, h, -d + 0.1], [0.03, h + 0.3, -d + 0.13], &iron);
        self.k.bx([-0.22, h, 0.08], [0.22, h + 0.018, 0.22], &iron);
        self.k.soft([0.28, h, 0.1], [0.34, h + 0.03, 0.2], 0.014, &iron);
        self.k.bx([w - 0.42, 0.05, -d + 0.1], [w - 0.1, h - 0.12, d - 0.12], &white);
        self.fronts(w - 0.42, w - 0.1, 0.06, h - 0.13, d - 0.12, 1, 3, true, &white);
        let ch = self.chair(9);
        let t = self.r.range([-0.4, 0.4]);
        self.k.place(&ch, v3(-0.05, 0.0, d + 0.22), PI + t);
    }

    fn pupil_desk(&mut self) {
        let (w, d, h) = (self.w, self.d, self.h);
        let (wd, metal, cloth2) = (self.c.pale, self.c.metal, self.c.cloth2);
        self.k.soft([-w * 0.5, h - 0.025, -d * 0.5], [w * 0.5, h, d * 0.5], 0.01, &wd);
        self.k.bx([-w * 0.5 + 0.05, h - 0.16, -d * 0.5 + 0.03], [w * 0.5 - 0.05, h - 0.145, d * 0.5 - 0.08], &metal);
        for x in [-w * 0.5 + 0.04, w * 0.5 - 0.04] {
            for z in [-d * 0.5 + 0.04, d * 0.5 - 0.04] {
                self.k.tube(&[v3(x, 0.0, z), v3(x, h - 0.02, z)], 0.013, 5, &metal);
            }
        }
        let ch = self.chair(if self.e >= 5 { 8 } else { 0 });
        self.k.place(&ch, v3(0.0, 0.0, d * 0.5 + 0.17), PI);
        if self.r.chance(0.6) {
            self.k.bx([-0.15, h, -0.1], [0.06, h + 0.012, 0.18], &cloth2);
        }
    }

    /// A narrow hall table with a lamp and a bowl for the keys.
    fn console(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark, china) = (self.c.wood, self.c.dark, self.c.china);
        self.legs(self.w, self.d, h - 0.03, 0.045, &dark);
        self.k.bx([-w + 0.03, h - 0.16, -d + 0.02], [w - 0.03, h - 0.03, d - 0.03], &wd);
        self.fronts(-w + 0.05, w - 0.05, h - 0.15, h - 0.035, d - 0.03, 2, 1, true, &wd);
        self.k.soft([-w - 0.01, h - 0.03, -d], [w + 0.01, h, d], 0.008, &wd);
        self.table_lamp(v3(-w * 0.65, h, 0.0));
        self.k.turned(v3(w * 0.4, h, 0.0), &[(0.04, 0.0), (0.09, 0.04), (0.08, 0.04), (0.0, 0.012)], 10, [1.0; 2], &china);
    }

    /// Coats on a rail of pegs.
    fn coats(&mut self) {
        let (w, h) = (self.w * 0.5, self.h);
        let (wd, metal) = (self.c.wood, self.c.metal);
        self.k.bx([-w, h - 0.1, -0.06], [w, h, -0.035], &wd);
        for i in 0..5 {
            let x = -w + self.w * (i as f32 + 0.5) / 5.0;
            self.k.tube(&[v3(x, h - 0.05, -0.035), v3(x, h - 0.03, 0.04)], 0.008, 5, &metal);
            if self.r.chance(0.6) {
                let m = [self.c.cloth, self.c.cloth2, plain([0.13, 0.15, 0.2], 0.95), plain([0.4, 0.33, 0.24], 0.95)][self.r.int(0, 3) as usize];
                let l = self.r.range([0.65, 0.95]);
                self.k.turned(v3(x, h - 0.05 - l, 0.02), &[(0.0, 0.0), (0.12, 0.0), (0.11, l * 0.6), (0.075, l * 0.9), (0.02, l)], 9, [0.8, 0.6], &m);
            }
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
