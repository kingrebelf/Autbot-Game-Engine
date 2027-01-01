//! The building kit: real geometry for settlements instead of coloured boxes.
//!
//! A building is generated as one mesh in its own frame (x across the front, y up from the ground floor,
//! z towards the back, the front wall at z = -depth/2), with window openings that have reveals, frames,
//! glass, sills and lintels, doors with steps, floor bands, cornices, quoins, half-timbering, plinths,
//! roofs with overhangs, fascias, ridges and chimneys. Roads are draped ribbons that follow the ground.
//!
//! Every vertex carries a material (the `M_*` ids below) and texture coordinates in metres. The entity
//! shader (shaders/entity.wgsl) turns those into brick, stone, plaster, timber, tiles, slate, thatch,
//! glass with rooms behind it, asphalt with markings, cobbles and so on, all procedurally: nothing here
//! needs a texture file. The vertex colour is the material's colour; its alpha says "tint me with the
//! entity colour" (walls), so one mesh can be reused by buildings that differ only in wall colour.
//!
//! Meshes are deterministic functions of a [`KitSpec`] (or a [`RoadSpec`]), which entities keep in their
//! `data.kit`, so a saved scene can rebuild them.

use crate::treegen::Mesh;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Vertex flag: under a roof, so the wall has no rain streaks and nothing gets wet or snowed on (entity.wgsl).
pub const INDOORS: u32 = 1 << 31;

// Material ids (vertex flags bits 0-7). Below 32 the entity shader keeps its plain look.
pub const M_PLASTER: u32 = 32;
pub const M_BRICK: u32 = 33;
pub const M_STONE: u32 = 34; // coursed ashlar
pub const M_SIDING: u32 = 35; // horizontal lap boards
pub const M_WOOD: u32 = 36; // beams, frames, planks (grain along u; layer 1 = planed)
pub const M_TILE: u32 = 37; // clay roof tiles
pub const M_SLATE: u32 = 38; // slate / asphalt shingles (layer 1 = shingles)
pub const M_THATCH: u32 = 39;
pub const M_METAL: u32 = 40; // standing seam / corrugated (layer 1 = corrugated, 2 = smooth panels, 4 = trays with battens on big tower roofs, 16 to 18 = galvanised band of crash barriers, new to rusty, +4 = their posts, +8 = the back of the band)
pub const M_GLASS: u32 = 41; // window: reflection and a room behind it
pub const M_CONCRETE: u32 = 42;
pub const M_ASPHALT: u32 = 43; // road surface; layer = markings
pub const M_COBBLE: u32 = 44; // setts / cobbles
pub const M_DIRT: u32 = 45; // dirt / gravel track
pub const M_PAVING: u32 = 46; // stone flags, sidewalks
pub const M_PAINT: u32 = 47; // painted trim, frames, shutters (layer 1 = louvres, COAT = sprayed on metal, 8 = the glass of a lamp)
/// Layer of M_PAINT: a smooth coat on sheet metal, no brush marks and no cracks (entity.wgsl `paint`).
pub const COAT: u32 = 2;
pub const M_MUD: u32 = 48; // mud brick / adobe / cob
pub const M_ROOFING: u32 = 49; // flat roof membrane with gravel
pub const M_GREEN: u32 = 50; // planted roof
pub const M_SOLAR: u32 = 51;
pub const M_DOOR: u32 = 52; // a panelled door leaf; uv = local metres, layer = width in dm
pub const M_RUBBLE: u32 = 53; // random rubble stone (walls, plinths, old buildings)
pub const M_TIMBER: u32 = 54; // vertical boards (barns, east Asian walls; layer 1 = planed and narrower)
pub const M_CURB: u32 = 55; // granite / concrete kerb
pub const M_GRASS: u32 = 56; // verge
pub const M_CROP: u32 = 57; // field rows; layer = crop kind
pub const M_HEDGE: u32 = 58; // clipped hedge, leafy
/// A paved highway (highways/draw.rs). Colour: r = distance to the edge of the paving / 16 m, g = wear, b = lane paint;
/// alpha = edge paint. Layer: lanes (4 bits), lane width in steps of 0.15 m from 2.7 m (3), concrete, yellow centre,
/// centre style (2 bits: none, dashed, no overtaking), left-hand traffic.
pub const M_HIGHWAY: u32 = 66;

/// A tower's wall, windows and all (kit_towers.rs; entity.wgsl `facade`). Uv: bays and storeys, a whole number at each
/// line. Colour: the solid parts; alpha = storey height / 8 m (no tint). Layer: pattern (4 bits), glass (3), the panels
/// under the windows (3), bay width (2: 1.5, 3, 4.5, 6 m). An ao of 0 = the windows are blown out.
pub const M_FACADE: u32 = 67;

/// A house plant's leaf (greenery.rs; rooms.wgsl `leaf_face`). Uv: across it from edge to edge -1..1, along it 0..1.
/// Layer: 0 veined, 1 fine veins from end to end, 2 banded.
pub const M_LEAF: u32 = 70;

/// An open flame (greenery.rs `flame`; entity.wgsl `flame_light`), see-through and drawn with the glass. Uv: across
/// -1..1 and up 0..1. Colour: the roots of its width and height, its seed. Layer: 0 a candle's, 1 a wood fire's.
pub const M_FLAME: u32 = 69;

/// Signs, screens and lamps that shine by themselves. Layer: brightness (0 to 63), +64 = only after dark.
pub const M_GLOW: u32 = 65;
/// Its layer for a lampshade with the lamp on behind it: brightest where one looks through it at the bulb.
pub const LAMPSHADE: u32 = 62;

/// Materials that lie on the ground: the vertex shader biases their depth so they
/// win the depth test against the terrain under them at every distance.
pub fn is_decal(m: u32) -> bool {
    matches!(m, M_ASPHALT | M_COBBLE | M_DIRT | M_PAVING | M_CURB | M_GRASS | M_CROP | M_HIGHWAY | crate::roadnet::draw::M_MARK)
}

// ------------------------------------------------------------------ mesh builder

pub struct Kb {
    /// What the shop windows made now show: 0 = anything, 1 clothes, 2 shelves of goods, 3 small things on a low stage,
    /// 4 the tables of a café, 5 the hall of a house with its reception desk, 6 bread, 7 books, 8 shoes, 9 flowers (entity.wgsl `glass_room` reads it from the blue of the glass).
    pub show: u8,
    pub m: Mesh,
    /// What people walk on to reach the door: steps, porches, terraces (see `approach`).
    pub treads: Vec<Tread>,
    /// Its blank sign boards (see `sign_spots`).
    pub signs: Vec<super::signs::SignSpot>,
    /// the building's name is written on it already
    pub named: bool,
    win: u32,
    /// The next pane of glass looks into a shop that runs on behind several: its number, see `shop_pane`.
    pub pane: Option<u32>,
    pub shops: u32,
    /// All windows made now belong to one shop, though piers stand between them: the same furniture and colours.
    pub one_shop: bool,
}

#[derive(Clone, Copy)]
pub struct Mat {
    pub id: u32,
    pub col: Vec3,
    /// multiply by the entity colour (the building's wall colour)
    pub tint: bool,
    pub layer: u32,
}

impl Mat {
    pub fn new(id: u32, col: [f32; 3]) -> Mat {
        Mat { id, col: srgb(col), tint: false, layer: 0 }
    }
    pub fn tinted(id: u32) -> Mat {
        Mat { id, col: Vec3::ONE, tint: true, layer: 0 }
    }
    pub fn layer(mut self, l: u32) -> Mat {
        self.layer = l;
        self
    }
}

/// sRGB rule colour to linear.
pub fn srgb(c: [f32; 3]) -> Vec3 {
    Vec3::from(c.map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }))
}

impl Default for Kb {
    fn default() -> Self {
        Kb { m: Mesh::default(), treads: vec![], signs: vec![], named: false, show: 0, win: 1, pane: None, shops: 0, one_shop: false }
    }
}

impl Kb {
    fn v(&mut self, p: Vec3, n: Vec3, uv: [f32; 2], m: &Mat, ao: f32) -> u32 {
        self.m.vert_ex(p, n, m.col, if m.tint { 1.0 } else { 0.0 }, uv, m.id, ao, m.layer >> 8, m.layer)
    }

    /// One corner of something that grows (gardens.rs).
    pub fn leaf_vert(&mut self, p: Vec3, n: Vec3, uv: [f32; 2], m: &Mat, ao: f32) -> u32 {
        self.v(p, n, uv, m, ao)
    }

    /// A quad with its own uvs; wound to face `n`.
    pub fn quad_uv(&mut self, p: [Vec3; 4], uv: [[f32; 2]; 4], n: Vec3, m: &Mat, ao: [f32; 4]) {
        let face = (p[1] - p[0]).cross(p[2] - p[0]) + (p[2] - p[0]).cross(p[3] - p[0]);
        if face.length_squared() < 1e-10 {
            return;
        }
        let i: Vec<u32> = (0..4).map(|k| self.v(p[k], n, uv[k], m, ao[k])).collect();
        if face.dot(n) >= 0.0 {
            self.m.quad(i[0], i[1], i[2], i[3]);
        } else {
            self.m.quad(i[0], i[3], i[2], i[1]);
        }
    }

    /// `quad_uv` with a normal per corner.
    pub fn quad_soft(&mut self, p: [Vec3; 4], uv: [[f32; 2]; 4], n: [Vec3; 4], m: &Mat) {
        let face = (p[1] - p[0]).cross(p[2] - p[0]) + (p[2] - p[0]).cross(p[3] - p[0]);
        if face.length_squared() < 1e-10 {
            return;
        }
        let i: Vec<u32> = (0..4).map(|k| self.v(p[k], n[k], uv[k], m, 1.0)).collect();
        if face.dot(n[0]) >= 0.0 {
            self.m.quad(i[0], i[1], i[2], i[3]);
        } else {
            self.m.quad(i[0], i[3], i[2], i[1]);
        }
    }

    /// `quad_uv` with a colour per corner (raw, not converted from sRGB).
    pub fn quad_uv_cols(&mut self, p: [Vec3; 4], uv: [[f32; 2]; 4], n: Vec3, m: &Mat, cols: [Vec3; 4]) {
        let face = (p[1] - p[0]).cross(p[2] - p[0]) + (p[2] - p[0]).cross(p[3] - p[0]);
        if face.length_squared() < 1e-10 {
            return;
        }
        let i: Vec<u32> = (0..4).map(|q| self.v(p[q], n, uv[q], &Mat { col: cols[q], ..*m }, 1.0)).collect();
        if face.dot(n) >= 0.0 {
            self.m.quad(i[0], i[1], i[2], i[3]);
        } else {
            self.m.quad(i[0], i[3], i[2], i[1]);
        }
    }

    pub fn tri_uv(&mut self, p: [Vec3; 3], uv: [[f32; 2]; 3], n: Vec3, m: &Mat) {
        let face = (p[1] - p[0]).cross(p[2] - p[0]);
        if face.length_squared() < 1e-10 {
            return;
        }
        let i: Vec<u32> = (0..3).map(|k| self.v(p[k], n, uv[k], m, 1.0)).collect();
        if face.dot(n) >= 0.0 {
            self.m.tri(i[0], i[1], i[2]);
        } else {
            self.m.tri(i[0], i[2], i[1]);
        }
    }

    /// A rectangle on a plane: origin `o`, unit axes `t` (u) and `up` (v), extents in metres.
    /// The uvs are `uv0 + (u, v)` so patterns line up across neighbouring pieces.
    #[allow(clippy::too_many_arguments)]
    pub fn rect(&mut self, o: Vec3, t: Vec3, up: Vec3, u0: f32, u1: f32, v0: f32, v1: f32, uv0: Vec2, m: &Mat, ao: [f32; 2]) {
        self.rect_n(o, t, up, u0, u1, v0, v1, uv0, m, ao, t.cross(up).normalize());
    }

    /// `rect` facing `n` (walls: outward, which is up x t).
    #[allow(clippy::too_many_arguments)]
    pub fn rect_n(&mut self, o: Vec3, t: Vec3, up: Vec3, u0: f32, u1: f32, v0: f32, v1: f32, uv0: Vec2, m: &Mat, ao: [f32; 2], n: Vec3) {
        if u1 - u0 < 1e-4 || v1 - v0 < 1e-4 {
            return;
        }
        let p = |u: f32, v: f32| o + t * u + up * v;
        let q = |u: f32, v: f32| [uv0.x + u, uv0.y + v];
        self.quad_uv([p(u0, v0), p(u1, v0), p(u1, v1), p(u0, v1)], [q(u0, v0), q(u1, v0), q(u1, v1), q(u0, v1)], n, m, [ao[0], ao[0], ao[1], ao[1]]);
    }

    /// `rect_n` with a normal of its own at each end (`n[0]` at `u0`, `n[1]` at `u1`): an edge that catches the light
    /// as a worn, rounded one does, without a different shape.
    #[allow(clippy::too_many_arguments)]
    pub fn rect_bent(&mut self, o: Vec3, t: Vec3, up: Vec3, u: [f32; 2], v: [f32; 2], m: &Mat, ao: [f32; 2], n: [Vec3; 2]) {
        let c = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(a, b): (usize, usize)| self.v(o + t * u[a] + up * v[b], n[a], [u[a], v[b]], m, ao[b]));
        if t.cross(up).dot(n[0] + n[1]) >= 0.0 {
            self.m.quad(c[0], c[1], c[2], c[3]);
        } else {
            self.m.quad(c[0], c[3], c[2], c[1]);
        }
    }

    /// A clipped hedge along a line on the ground: `h` high, `w` to each side, swelling and sinking by `rough` metres
    /// as grown and trimmed things do, its shoulders rounded, with single leaves standing out of it so that it has no
    /// edges. (M_HEDGE layer 1 is one such leaf.) A field's long boundary is made more plainly than a garden's;
    /// `fine` 1 is the garden's, less for one among many other things, 0 for one far off (no single leaves).
    #[allow(clippy::too_many_arguments)]
    pub fn hedge(&mut self, line: &[Vec3], h: f32, w: f32, rough: f32, fine: f32, m: &Mat, r: &mut R) {
        // the cross-section from one foot over the top to the other: (across, up), shares of w and h
        const RING: [(f32, f32); 10] = [(0.86, -0.25), (0.96, 0.18), (1.0, 0.48), (0.97, 0.78), (0.80, 0.95), (0.30, 1.0), (-0.30, 1.0), (-0.80, 0.95), (-1.0, 0.60), (-0.88, -0.25)];
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        let len: f32 = line.windows(2).map(|p| flat(p[1] - p[0]).length()).sum();
        if line.len() < 2 || len < 0.3 {
            return;
        }
        // points along it (where it stands, which way it runs, how far along); the two ends are drawn in to a rounded face
        let step = 0.32 * (len / 40.0).max(1.0 / fine).clamp(1.0, if fine > 0.0 { 2.5 } else { 4.5 });
        let mut at: Vec<(Vec3, Vec3, f32, f32)> = vec![];
        let mut x0 = 0.0;
        for (k, p) in line.windows(2).enumerate() {
            let d = flat(p[1] - p[0]);
            let l = d.length();
            if l < 0.02 {
                continue;
            }
            let t = d / l;
            if at.is_empty() {
                at.push((p[0] - t * w * 0.55, t, -w * 0.55, 0.48));
                at.push((p[0] - t * w * 0.32, t, -w * 0.32, 0.82));
            }
            let n = (l / step).ceil() as usize;
            for q in (x0 > 0.0) as usize..=n {
                // (a corner is mitred: its row stands halfway between the two directions)
                let next = line.get(k + 2).map(|z| flat(*z - p[1]).normalize_or(t)).unwrap_or(t);
                let t = if q == n { (t + next).normalize_or(t) } else { t };
                at.push((p[0].lerp(p[1], q as f32 / n as f32), t, x0 + l * q as f32 / n as f32, 1.0));
            }
            x0 += l;
        }
        let Some(&(last, t, x, _)) = at.last() else { return };
        at.push((last + t * w * 0.32, t, x + w * 0.32, 0.82));
        at.push((last + t * w * 0.55, t, x + w * 0.55, 0.48));
        let n = at.len() - 3;
        // (the lumps belong to the place, so two runs that meet have the same)
        let lump = |p: Vec3| ((p.x * 3.1 + p.y * 2.3).sin() * (p.z * 2.7 - p.y * 1.9).cos() + 0.6 * (p.x * 7.3 - p.z * 6.1 + p.y * 5.0).sin()) * 0.62;
        let rows: Vec<[Vec3; 10]> = at
            .iter()
            .map(|&(g, t, x, pull)| {
                let side = Vec3::Y.cross(t);
                // (nobody holds the shears quite level: the top rises and falls by a hand's breadth over some metres)
                let h = h * (1.0 + 0.05 * (x * 0.55 + g.x * 0.3).sin() + if h > 1.0 { 0.055 } else { 0.03 } * (x * 1.7 + 0.8 * (x * 0.9).sin()).sin());
                std::array::from_fn(|k| {
                    let (u, v) = RING[k];
                    let p = g + side * (u * w * pull) + Vec3::Y * (v * h * if v > 0.5 { 1.0 - 0.6 * (1.0 - pull) * (1.0 - pull) } else { 1.0 });
                    p + (side * u + Vec3::Y * (v - 0.3).max(0.0)) * lump(p) * rough
                })
            })
            .collect();
        let (t0, t1) = (at[0].1, t);
        let c = |q: usize| rows[q].iter().fold(Vec3::ZERO, |s, p| s + *p) / 10.0;
        let normal = |q: usize, k: usize| {
            let along = rows[(q + 1).min(n + 2)][k] - rows[q.saturating_sub(1)][k];
            let round = rows[q][(k + 1).min(9)] - rows[q][k.saturating_sub(1)];
            let v = along.cross(round).normalize_or(Vec3::Y);
            let v = if v.dot(rows[q][k] - c(q)) < 0.0 { -v } else { v };
            (v + if q == 0 { -t0 } else if q == n + 2 { t1 } else { Vec3::ZERO }).normalize_or(Vec3::Y)
        };
        let mut girth = [0.0f32; 10];
        for k in 1..10 {
            girth[k] = girth[k - 1] + Vec2::new((RING[k].0 - RING[k - 1].0) * w, (RING[k].1 - RING[k - 1].1) * h).length();
        }
        let ids: Vec<[u32; 10]> = (0..=n + 2)
            .map(|q| {
                let x = at[q].2;
                // (its foot stands in its own shade)
                std::array::from_fn(|k| self.v(rows[q][k], normal(q, k), [x, girth[k]], m, if RING[k].1 < 0.0 { 0.35 } else if RING[k].1 < 0.3 { 0.72 } else { 1.0 }))
            })
            .collect();
        for q in 0..n + 2 {
            for k in 0..9 {
                let (i0, i1, i2, i3) = (ids[q][k], ids[q + 1][k], ids[q + 1][k + 1], ids[q][k + 1]);
                let face = (rows[q + 1][k] - rows[q][k]).cross(rows[q][k + 1] - rows[q][k]);
                if face.dot(normal(q, k)) >= 0.0 { self.m.quad(i0, i1, i2, i3) } else { self.m.quad(i0, i3, i2, i1) }
            }
        }
        for (q, out) in [(0, -t0), (n + 2, t1)] {
            for k in 1..9 {
                self.tri_uv([rows[q][0], rows[q][k], rows[q][k + 1]], [[0.0, 0.0], [RING[k].0 * w, RING[k].1 * h], [RING[k + 1].0 * w, RING[k + 1].1 * h]], out, m);
            }
        }
        // the leaves the shears missed
        let one = Mat { layer: 1, ..*m };
        for _ in 0..(len * (h + w) * 34.0 * fine * (50.0 / len).min(1.0)) as usize {
            let (q, k) = ((r.range(0.0, (n + 2) as f32) as usize).min(n + 1), (r.range(1.0, 8.0) as usize).min(7));
            let (fu, fv) = (r.range(0.0, 1.0), r.range(0.0, 1.0));
            let p = rows[q][k].lerp(rows[q + 1][k], fu).lerp(rows[q][k + 1].lerp(rows[q + 1][k + 1], fu), fv);
            let nn = normal(q, k).lerp(normal(q, k + 1), fv).normalize_or(Vec3::Y);
            let dir = (nn * 0.9 + Vec3::new(r.range(-0.8, 0.8), r.range(-0.2, 0.9), r.range(-0.8, 0.8))).normalize_or(nn);
            // (one in seven is a shoot grown since the last cut, a hand long, with leaves up its stem: those are what frays
            // the outline of a hedge seen from across a street)
            let shoot = r.range(0.0, 1.0) < 0.14;
            let grown = if shoot { r.range(0.05, 0.10) } else { 0.0 };
            for j in 0..if shoot { 5 } else { 1 } {
                let (stem, p) = (dir, p + dir * grown * (j as f32 / 4.0));
                let dir = if shoot { (stem + Vec3::new(r.range(-0.9, 0.9), r.range(-0.6, 0.9), r.range(-0.9, 0.9))).normalize_or(stem) } else { dir };
                let l = r.range(0.028, 0.052);
                let across = dir.cross(Vec3::new(r.range(-1.0, 1.0), r.range(-1.0, 1.0), r.range(-1.0, 1.0))).normalize_or(t0) * l * 0.30;
                let face = across.cross(dir).normalize_or(nn);
                let face = if face.dot(nn) < 0.0 { -face } else { face };
                let tone = r.range(0.0, 1.0);
                let base = p - dir * 0.008;
                // (one leaf seen from either side, lit as the hedge round it is)
                let nn = (nn + face * 0.6).normalize_or(nn);
                let id = [(base, 0.0, 0.6), (base + dir * l * 0.45 + across, 0.5, 1.0), (base + dir * l, 1.0, 1.0), (base + dir * l * 0.45 - across, 0.5, 1.0)].map(|(p, v, ao)| self.v(p, nn, [tone, v], &one, ao));
                self.m.quad(id[0], id[1], id[2], id[3]);
                self.m.quad(id[0], id[3], id[2], id[1]);
            }
        }
    }

    /// An oriented box: centre, three unit axes and half sizes. Faces get planar uvs in metres.
    pub fn obox(&mut self, c: Vec3, ax: [Vec3; 3], h: Vec3, m: &Mat) {
        let hs = [h.x, h.y, h.z];
        for f in 0..3 {
            let (a, b) = ((f + 1) % 3, (f + 2) % 3);
            for s in [-1.0f32, 1.0] {
                let n = ax[f] * s;
                let cc = c + n * hs[f];
                let (ta, tb) = (ax[a] * hs[a], ax[b] * hs[b]);
                let p = [cc - ta - tb, cc + ta - tb, cc + ta + tb, cc - ta + tb];
                let (ua, ub) = (2.0 * hs[a], 2.0 * hs[b]);
                // the grain of wood runs along the piece; else keep "v" vertical where the face is a side face, so courses run level
                let turn = if m.id == M_WOOD { ub > ua } else { ax[a].y.abs() > ax[b].y.abs() };
                let uv = if turn { [[0.0, 0.0], [0.0, ua], [ub, ua], [ub, 0.0]] } else { [[0.0, 0.0], [ua, 0.0], [ua, ub], [0.0, ub]] };
                self.quad_uv(p, uv, n, m, [1.0; 4]);
            }
        }
    }

    /// Axis-aligned box from min to max.
    pub fn aabb(&mut self, lo: Vec3, hi: Vec3, m: &Mat) {
        self.obox((lo + hi) * 0.5, [Vec3::X, Vec3::Y, Vec3::Z], (hi - lo) * 0.5, m);
    }

    /// A box between two points (a beam), `w` wide in the plane with normal `n`, `t` thick along `n`.
    pub fn beam(&mut self, a: Vec3, b: Vec3, n: Vec3, w: f32, t: f32, m: &Mat) {
        let d = b - a;
        let len = d.length();
        if len < 1e-3 {
            return;
        }
        let x = d / len;
        let z = n.normalize();
        let y = z.cross(x).normalize();
        self.obox((a + b) * 0.5, [x, y, z], Vec3::new(len * 0.5, w * 0.5, t * 0.5), m);
    }

    /// A vertical prism (n sides) from y0 to y1, radius r; optional top cap.
    pub fn prism(&mut self, c: Vec3, r: f32, y0: f32, y1: f32, n: usize, m: &Mat, cap: bool) {
        let circ = std::f32::consts::TAU * r;
        for i in 0..n {
            let a0 = i as f32 / n as f32 * std::f32::consts::TAU;
            let a1 = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
            let p0 = c + Vec3::new(a0.cos() * r, 0.0, a0.sin() * r);
            let p1 = c + Vec3::new(a1.cos() * r, 0.0, a1.sin() * r);
            let nn = Vec3::new(((a0 + a1) * 0.5).cos(), 0.0, ((a0 + a1) * 0.5).sin());
            let (u0, u1) = (i as f32 / n as f32 * circ, (i + 1) as f32 / n as f32 * circ);
            self.quad_uv([p0 + Vec3::Y * y0, p1 + Vec3::Y * y0, p1 + Vec3::Y * y1, p0 + Vec3::Y * y1], [[u0, y0], [u1, y0], [u1, y1], [u0, y1]], nn, m, [0.8, 0.8, 1.0, 1.0]);
            if cap {
                let t = c + Vec3::Y * y1;
                self.tri_uv([t, p0 + Vec3::Y * y1, p1 + Vec3::Y * y1], [[c.x, c.z], [p0.x, p0.z], [p1.x, p1.z]], Vec3::Y, m);
            }
        }
    }

    /// A cone / pyramid roof: base polygon radius r at y0, apex at y1, n sides, overhang included in r.
    pub fn cone(&mut self, c: Vec3, r: f32, y0: f32, y1: f32, n: usize, m: &Mat, rot: f32) {
        let slant = (r * r + (y1 - y0) * (y1 - y0)).sqrt();
        let apex = c + Vec3::Y * y1;
        for i in 0..n {
            let a0 = rot + i as f32 / n as f32 * std::f32::consts::TAU;
            let a1 = rot + (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
            let p0 = c + Vec3::new(a0.cos() * r, y0, a0.sin() * r);
            let p1 = c + Vec3::new(a1.cos() * r, y0, a1.sin() * r);
            let nn = (p1 - p0).cross(apex - p0).normalize();
            let nn = if nn.y < 0.0 { -nn } else { nn };
            let half = (p1 - p0).length() * 0.5;
            self.tri_uv([p0, p1, apex], [[-half, 0.0], [half, 0.0], [0.0, slant]], nn, m);
            // underside (eaves seen from below)
            let soff = Mat { id: M_WOOD, col: srgb([0.32, 0.25, 0.18]), tint: false, layer: 0 };
            let inner = 0.8;
            let q0 = c + Vec3::new(a0.cos() * r * inner, y0 + (y1 - y0) * (1.0 - inner) - 0.05, a0.sin() * r * inner);
            let q1 = c + Vec3::new(a1.cos() * r * inner, y0 + (y1 - y0) * (1.0 - inner) - 0.05, a1.sin() * r * inner);
            self.quad_uv([p0 - Vec3::Y * 0.05, p1 - Vec3::Y * 0.05, q1, q0], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], -nn, &soff, [1.0, 1.0, 0.5, 0.5]);
        }
    }

    fn next_window(&mut self) -> u32 {
        self.win = self.win.wrapping_add(1) % 60000;
        self.pane.take().unwrap_or(self.win)
    }

    /// Pane `i` of the `n` that one shop has side by side: the shader (`shop_room`) furnishes them as one room.
    /// Fronts of more than 8 panes are several shops.
    pub fn shop_pane(&mut self, i: usize, n: usize) {
        if i % 8 == 0 && !self.one_shop {
            self.shops += 1;
        }
        let panes = (n - i / 8 * 8).min(8);
        self.pane = Some(self.shops % 16 * 256 + (panes as u32 - 1) * 16 + (i % 8) as u32);
    }
}

// ------------------------------------------------------------------ building spec

/// Everything a building mesh depends on. Kept on the entity (`data.kit`) so scenes can rebuild it.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct KitSpec {
    pub form: String,
    pub category: String,
    pub building: String,
    pub era: String,
    pub region: String,
    pub tier: String,
    pub wall: String,
    pub roof_mat: String,
    pub roof: String,
    pub w: f32,
    pub d: f32,
    pub floors: u32,
    pub floor_h: f32,
    /// roof rise above the eaves (m)
    pub roof_h: f32,
    /// how far the plinth goes below the ground floor (m)
    pub plinth: f32,
    pub roof_color: [f32; 3],
    pub landmark: bool,
    pub party_wall: bool,
    pub stilts: bool,
    pub seed: u64,
    pub params: Vec<(String, f32)>,
    /// how far the ground in front of the door is below the ground floor (steps lead down to it)
    pub door_drop: f32,
    /// where the levelled ground round a detached house lies, from its ground floor (0 = not known): a strip of gravel
    /// or bare soil runs along the walls there
    #[serde(skip_serializing_if = "is_zero")]
    pub ground: f32,
    /// The name on its front, the colour of the letters and the year they were put up.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sign: String,
    #[serde(skip_serializing_if = "is_black")]
    pub sign_rgb: [f32; 3],
    #[serde(skip_serializing_if = "is_unset")]
    pub year: i32,
    /// What an open shop front shows on its counter (trades.json); left out for all other buildings.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub trade: String,
}

fn is_black(c: &[f32; 3]) -> bool {
    *c == [0.0; 3]
}

fn is_unset(y: &i32) -> bool {
    *y == 0
}

impl KitSpec {
    fn p(&self, k: &str, d: f32) -> f32 {
        self.params.iter().find(|(n, _)| n == k).map(|(_, v)| *v).unwrap_or(d)
    }
    /// A short stable key for sharing meshes between identical buildings.
    pub fn key(&self) -> String {
        let s = serde_json::to_string(self).unwrap_or_default();
        let mut h: u64 = 0xcbf29ce484222325;
        for b in s.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        format!("arch:b{h:016x}")
    }
}

#[path = "kit_building.rs"]
mod kit_building;
pub use kit_building::{Tread, approach, building, FAR_PUNCHED, FAR_RIBBON, far_tower, far_windows, garage_drive, garages, gate_head, sign_spots};
pub(in crate::architect) use kit_building::R;
use kit_building::roof_plane;

// ------------------------------------------------------------------ roads

/// A road ribbon draped on the ground. `pts` are [x, y, z] centreline samples with y already the
/// surface height to use; the mesh is built in site coordinates relative to `origin`.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RoadSpec {
    pub surface: String,
    pub width: f32,
    pub lanes: u32,
    pub sidewalk: f32,
    pub shoulder: f32,
    pub origin: [f32; 3],
    /// cross sections: for each sample, the left and right edge [x, y, z] of each strip boundary
    pub rows: Vec<Vec<[f32; 3]>>,
    /// offsets of the strip boundaries across the road (m from the centre, left negative)
    pub offsets: Vec<f32>,
    /// distance along the road of each row
    pub dist: Vec<f32>,
    /// half the carriageway and the lanes painted at each row, where the road narrows or widens to a turning place
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shape: Vec<(f32, u32)>,
    pub seed: u64,
}

/// Whether the line between opposing lanes is painted yellow there (the Americas) or white.
pub fn yellow_centre(region: &str) -> bool {
    matches!(region, "north_america" | "latin_america")
}

/// Whether traffic keeps to the left there.
pub fn drives_left(region: &str) -> bool {
    matches!(region, "south_asia" | "oceania")
}

pub fn road_material(surface: &str, region: &str) -> Mat {
    match surface {
        // (the tint flag asks the shader for a double yellow line between the two directions)
        "asphalt" | "permeable" => Mat { tint: yellow_centre(region), ..Mat::new(M_ASPHALT, [0.2, 0.2, 0.21]) },
        "cobbles" => Mat::new(M_COBBLE, [0.44, 0.42, 0.39]).layer(1), // rounded, from the river
        "setts" => Mat::new(M_COBBLE, [0.42, 0.4, 0.38]),
        "stone_paving" | "paving" => Mat::new(M_PAVING, [0.55, 0.52, 0.47]),
        // sawn grey flags of a modern square
        "flags" => Mat::new(M_PAVING, [0.41, 0.405, 0.395]).layer(1 | 8 | 16),
        // cast in squares like a pavement, beside one
        // (all poured on one day: none of them newer than the rest, which the edge of the pavement would cut across)
        "squares" => Mat::new(M_PAVING, [0.475, 0.47, 0.455]).layer(1 | 32),
        "composite" => Mat::new(M_CONCRETE, [0.56, 0.56, 0.57]),
        // cast in six-metre bays
        "concrete" => Mat::new(M_PAVING, [0.50, 0.495, 0.48]).layer(2),
        "gravel" => Mat::new(M_DIRT, [0.5, 0.47, 0.42]).layer(1),
        // a town's street of beaten earth: trodden hard from wall to wall, sandy where the land is dry
        "earth" => Mat::new(M_DIRT, match region {
            "middle_east" => [0.66, 0.55, 0.41],
            "sub_saharan_africa" => [0.62, 0.44, 0.30],
            "south_asia" | "latin_america" => [0.58, 0.46, 0.34],
            _ => [0.50, 0.44, 0.36],
        }).layer(16),
        // a footpath worn into the grass, with ragged edges (trails.rs)
        "trail" => Mat::new(M_DIRT, [0.47, 0.40, 0.31]).layer(64 | 4),
        "grass" => Mat::new(M_GRASS, [0.3, 0.42, 0.2]),
        c if c.starts_with("crop:") => Mat::new(M_CROP, [1.0; 3]).layer(c[5..].parse().unwrap_or(0)),
        _ => Mat::new(M_DIRT, if region == "middle_east" || region == "sub_saharan_africa" { [0.62, 0.5, 0.36] } else { [0.47, 0.4, 0.31] }),
    }
}

/// What a town's pavements are laid with: concrete cast in squares in the Americas and Oceania, blocks or flags elsewhere,
/// one kind to a street.
pub fn pavement_material(region: &str, seed: u64) -> Mat {
    let pick = crate::noise::hashf(seed as i32, (seed >> 32) as i32, 251);
    // (trodden city concrete throws back about a fifth of the light; paler, it burns out in the sun)
    let cast = Mat::new(M_PAVING, [0.475, 0.47, 0.455]).layer(1);
    let blocks = |c| Mat::new(M_PAVING, c).layer(1 | 4);
    let flags = |c| Mat::new(M_PAVING, c).layer(1 | 8);
    match region {
        "east_asia" | "south_asia" if pick < 0.7 => blocks(if pick < 0.35 { [0.55, 0.53, 0.5] } else { [0.56, 0.46, 0.41] }),
        "western_europe" if pick < 0.65 => flags([0.49, 0.485, 0.47]),
        "western_europe" if pick < 0.9 => blocks([0.53, 0.5, 0.47]),
        "mediterranean" if pick < 0.75 => flags([0.62, 0.59, 0.53]),
        "middle_east" if pick < 0.6 => blocks([0.62, 0.55, 0.46]),
        _ => cast,
    }
}

/// How loose the stones lie at the very edge of a cobbled street (see `road`).
const LOOSE: f32 = 0.34;

/// Cross-section offsets for a road: verge, (sidewalk, kerb), carriageway..., mirrored.
pub fn road_offsets(width: f32, sidewalk: f32) -> Vec<f32> {
    let hw = width * 0.5;
    let mut o = vec![];
    if sidewalk > 0.2 {
        let inner = hw - sidewalk;
        // verge edge, back of the sidewalk, kerb face top, kerb face bottom, carriageway
        o.extend_from_slice(&[-hw - 1.2, -hw, -inner - 0.15, -inner, -inner * 0.5, 0.0, inner * 0.5, inner, inner + 0.15, hw, hw + 1.2]);
    } else {
        o.extend_from_slice(&[-hw - 1.2, -hw, -hw * 0.5, 0.0, hw * 0.5, hw, hw + 1.2]);
    }
    o
}

pub fn road(s: &RoadSpec, region: &str) -> Mesh {
    let mut k = Kb::default();
    let main = road_material(&s.surface, region);
    let hw = s.width * 0.5;
    let inner = hw - s.sidewalk;
    let walk = pavement_material(region, s.seed);
    let curb = Mat::new(M_CURB, if walk.layer == 1 { [0.53, 0.525, 0.515] } else { [0.53, 0.525, 0.52] });
    let wall = Mat::new(M_CONCRETE, [0.5, 0.49, 0.46]);
    // a square or a yard, not a road: its width reaches past its last column
    let patch = s.offsets.last().is_some_and(|o| *o < hw);
    let verge = if s.surface == "earth" && region == "middle_east" {
        main // (sand to the foot of the walls, no grass)
    } else if main.id == M_DIRT {
        Mat { layer: main.layer | 2, ..main }
    } else if main.id == M_COBBLE && s.sidewalk <= 0.2 {
        main // (the stones run out into the grass)
    } else {
        Mat::new(M_DIRT, [0.42, 0.37, 0.3]).layer(if s.sidewalk > 0.2 || patch { 6 } else { 2 })
    };
    let origin = Vec3::from(s.origin);
    // Asphalt uses the layer byte plus the otherwise unused LOD nibble. Four bits for lanes,
    // eight for half-width in eighths of a metre. A byte alone wrapped on roads 16 m across.
    let mm = if main.id == M_ASPHALT {
        Mat { layer: s.lanes.min(15) | (((inner * 8.0).round().clamp(0.0, 255.0) as u32) << 4), ..main }
    } else if main.id == M_DIRT && patch {
        // no ruts
        Mat { layer: main.layer | 4, ..main }
    } else {
        main
    };
    // Every piece of a road shares the same seed and cumulative distances. Offset the texture
    // along the ribbon so neighbouring roads don't all start with the same patches and cracks.
    let phase = crate::noise::hashf(s.seed as i32, (s.seed >> 32) as i32, 190) * 2048.0;
    // paint, wheel tracks and gutters follow the kerbs
    let shape = |i: usize| s.shape.get(i).copied().unwrap_or((inner, s.lanes));
    let nrow = s.rows.len();
    if nrow < 2 {
        return k.m;
    }
    let cols = s.offsets.len();
    // A mouth row folds all the outside columns onto the asphalt edge.
    let edge = if s.sidewalk > 0.2 { 3 } else { 1 };
    let open = |row: &[[f32; 3]]| cols > edge && (row[0] == row[edge] || row[cols - 1] == row[cols - 1 - edge]);
    // the ruts of an earth street run out before a junction
    let mouths: Vec<f32> = s.rows.iter().zip(&s.dist).filter(|(r, _)| open(r)).map(|(_, d)| *d).collect();
    let run = |d: f32| mouths.iter().map(|m| (d - m).abs() / 6.0).fold(1.0, f32::min);
    for i in 0..nrow - 1 {
        let (ra, rb) = (&s.rows[i], &s.rows[i + 1]);
        let (da, db) = (s.dist[i], s.dist[i + 1]);
        // Stop the strip at the last intact row, without a diagonal wedge
        // of pavement or grass. Interrupt the procedural lane paint here too.
        let junction = open(ra) || open(rb);
        let ((ha, la), (hb, lb)) = (shape(i), shape(i + 1));
        let mut told = 0.0;
        let mm = if mm.id == M_ASPHALT && (la, ha, lb, hb) != (s.lanes, inner, s.lanes, inner) {
            // (the gutter is painted at the one half width a piece can tell the shader: its kerbs lie there at both
            // rows, or the gutter of a bend would run in steps)
            let eighths = ((ha + hb) * 4.0).round().clamp(0.0, 255.0);
            told = eighths / 8.0;
            Mat { layer: la.min(lb).min(15) | ((eighths as u32) << 4), ..mm }
        } else {
            mm
        };
        let scale = |h: f32, o: f32| if told > 0.0 && o.abs() > inner - 0.01 { told * o.signum() } else { o * h / inner };
        for j in 0..cols - 1 {
            let (oa, ob) = (s.offsets[j], s.offsets[j + 1]);
            let mid = (oa + ob) * 0.5;
            if mid.abs() > inner && (ra[j] == ra[j + 1] || rb[j] == rb[j + 1]) {
                continue;
            }
            let p = [Vec3::from(ra[j]) - origin, Vec3::from(ra[j + 1]) - origin, Vec3::from(rb[j + 1]) - origin, Vec3::from(rb[j]) - origin];
            // a verge steeper than 1:1 is a retaining wall holding the road up
            let steep = |a: Vec3, b: Vec3| (a.y - b.y).abs() > Vec2::new(a.x - b.x, a.z - b.z).length().max(0.01);
            // along a pavement the lawns run right up to the slabs: only a real bank is drawn, else the slabs' own edge
            if s.sidewalk > 0.2 && mid.abs() > hw && [(p[0], p[1]), (p[3], p[2])].iter().all(|(a, b)| (a.y - b.y).abs() < 0.4) {
                let sg = mid.signum();
                let (a, b) = if sg > 0.0 { (p[0], p[3]) } else { (p[1], p[2]) };
                let out = if sg > 0.0 { p[1] - p[0] } else { p[0] - p[1] };
                let down = Vec3::Y * 0.45;
                k.quad_uv([a - down, b - down, b, a], [[da, 0.0], [db, 0.0], [db, 0.45], [da, 0.45]], Vec3::new(out.x, 0.0, out.z).normalize_or(Vec3::X), &wall, [0.7, 0.7, 1.0, 1.0]);
                continue;
            }
            // the outermost ring of a square or a yard runs down under the ground beside it: a bank, not paving stood on edge
            let rim = i == 0 || i + 2 == nrow || j == 0 || j + 2 == cols;
            let m = if patch && rim && matches!(main.id, M_ASPHALT | M_COBBLE | M_PAVING | M_CONCRETE | M_DIRT) {
                verge
            } else if mid.abs() > hw {
                if steep(p[0], p[1]) || steep(p[3], p[2]) { wall } else { verge }
            } else if s.sidewalk > 0.2 && mid.abs() > inner + 0.15 {
                walk
            } else if s.sidewalk > 0.2 && mid.abs() > inner {
                curb
            } else if junction && mm.id == M_ASPHALT {
                // Suppress lane paint but keep the width used by the surface shader.
                Mat { layer: mm.layer & !15, ..mm }
            } else {
                mm
            };
            let first = k.m.vertices.len();
            // the cross product of the diagonals: robust for quads that are not quite flat
            let n = (p[2] - p[0]).cross(p[3] - p[1]).normalize_or(Vec3::Y);
            let n = if n.y < 0.0 { -n } else { n };
            // verges: uvs by the true distance across (banks on fill are wider than their column)
            let (va0, vb0) = if mid.abs() > hw {
                let inner_is_a = oa.abs() < ob.abs();
                let sg = mid.signum();
                let wa = Vec2::new(p[1].x - p[0].x, p[1].z - p[0].z).length();
                let wb = Vec2::new(p[2].x - p[3].x, p[2].z - p[3].z).length();
                if inner_is_a { ((oa, oa + sg * wa), (oa, oa + sg * wb)) } else { ((ob - sg * wa, ob), (ob - sg * wb, ob)) }
            } else if mid.abs() > inner {
                ((oa, ob), (oa, ob))
            } else {
                ((scale(ha, oa), scale(ha, ob)), (scale(hb, oa), scale(hb, ob)))
            };
            let mut uv = [[da, va0.0], [da, va0.1], [db, vb0.1], [db, vb0.0]];
            if matches!(m.id, M_ASPHALT | M_CURB | M_PAVING) {
                for [u, v] in &mut uv {
                    *u += phase;
                    if m.id == M_CURB {
                        // Height up the kerb face, with different stains on each side.
                        *v = v.abs() - inner;
                        if mid < 0.0 {
                            *u += 173.0;
                        }
                    }
                }
            }
            if m.id == M_CROP {
                // fields: the vertex colour carries nearness to the edge (r) and the field's seed (g)
                let edge = |ri: usize, cj: usize| if ri <= 1 || ri + 2 >= nrow || cj <= 1 || cj + 2 >= cols { 1.0 } else { 0.0 };
                let g = ((s.seed >> 3) % 251) as f32 / 250.0;
                let e = [edge(i, j), edge(i, j + 1), edge(i + 1, j + 1), edge(i + 1, j)];
                k.quad_uv_cols(p, uv, n, &m, e.map(|r| Vec3::new(r, g, 0.0)));
            } else {
                k.quad_uv(p, uv, n, &m, [1.0; 4]);
            }
            if m.id == M_DIRT && m.layer & 16 != 0 {
                for (v, d) in k.m.vertices[first..].iter_mut().zip([da, da, db, db]) {
                    v.color = v.color & 0x00ff_ffff | ((run(d) * 255.0) as u32) << 24;
                }
            }
            if m.id == M_COBBLE && s.sidewalk <= 0.2 {
                // how far the stones have come loose, in the alpha: 0 on the street, 1 where its edge has gone into the
                // ground (and 0 at a mouth, where the next street goes on)
                let gone = |r: usize, c: usize| {
                    let o = s.offsets[c];
                    if patch {
                        let ring = r.min(nrow - 1 - r).min(c).min(cols - 1 - c);
                        return [1.0, LOOSE, 0.0][ring.min(2)];
                    }
                    let row = &s.rows[r];
                    let (last, next) = if o < 0.0 { (0, 1) } else { (cols - 1, cols - 2) };
                    if row[last] == row[next] || o.abs() < hw - 0.01 { 0.0 } else if o.abs() > hw + 0.01 { 1.0 } else { LOOSE }
                };
                for (v, (r, c)) in k.m.vertices[first..].iter_mut().zip([(i, j), (i, j + 1), (i + 1, j + 1), (i + 1, j)]) {
                    v.color = v.color & 0x00ff_ffff | ((gone(r, c) * 255.0) as u32) << 24;
                }
            }
            if m.id == M_ASPHALT {
                // what the shader is told in the alpha: a yellow centre (1), a kerb along both edges (2), in thirds
                let kind = m.tint as u32 + if s.sidewalk > 0.2 && !junction { 2 } else { 0 };
                for v in &mut k.m.vertices[first..] {
                    v.color = v.color & 0x00ff_ffff | (kind * 85) << 24;
                }
            }
        }
    }
    k.m
}

/// The box a building is scaled to: (width, full height from the plinth foot to the roof top, depth), and
/// how far the box centre is above the ground floor. Entities draw kit buildings as a unit mesh scaled to
/// this box, so everything that reads an entity's scale as its size (colliders, navigation, mass) still works.
pub fn building_box(s: &KitSpec) -> (Vec3, f32) {
    let body = s.floors.max(1) as f32 * s.floor_h.max(2.2);
    let h = s.plinth.max(0.3) + body + s.roof_h.max(0.0);
    (Vec3::new(s.w.max(1.0), h.max(1.0), s.d.max(1.0)), h * 0.5 - s.plinth.max(0.3))
}

/// The building mesh in unit space (see [`building_box`]).
pub fn building_unit(s: &KitSpec) -> Mesh {
    let (size, cy) = building_box(s);
    unitize(building(s), size, cy)
}

/// Squash a mesh built in metres into the unit box an entity of scale `size` draws (`cy` = how far the
/// box centre is above the mesh origin).
pub fn unitize(mut m: Mesh, size: Vec3, cy: f32) -> Mesh {
    for v in &mut m.vertices {
        let p = (Vec3::from(v.pos) - Vec3::Y * cy) / size;
        v.pos = p.to_array();
        let nv = v.normal;
        let n = Vec3::new((nv & 0xff) as u8 as i8 as f32, ((nv >> 8) & 0xff) as u8 as i8 as f32, ((nv >> 16) & 0xff) as u8 as i8 as f32) / 127.0;
        // normals of a mesh squashed by 1/size are stretched by size
        v.normal = crate::treegen::pack_snorm((n * size).normalize_or(Vec3::Y)) | (nv & 0xff00_0000);
    }
    m
}

/// Pieces of town walls and their towers.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct WallSpec {
    /// "wall" (len x height x thickness, crenellated) or "tower" (round, diameter = len)
    pub kind: String,
    pub len: f32,
    pub height: f32,
    pub thick: f32,
    pub material: String,
    pub roof: bool,
    pub seed: u64,
}

impl WallSpec {
    pub fn size(&self) -> Vec3 {
        if self.kind == "tower" {
            Vec3::new(self.len, self.height + if self.roof { self.len * 0.9 } else { 1.0 }, self.len)
        } else {
            Vec3::new(self.thick + 0.6, self.height + 1.0, self.len)
        }
    }
    pub fn key(&self) -> String {
        format!("arch:w{}", serde_json::to_string(self).unwrap_or_default().bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)))
    }
}

/// A wall piece along z (centred, foot at y = 0) or a round tower, built in metres then unitized.
pub fn wall_piece(s: &WallSpec) -> Mesh {
    let mut k = Kb::default();
    let wm = match s.material.as_str() {
        "brick" => Mat::new(M_BRICK, [0.58, 0.35, 0.27]),
        "mud" | "mudbrick" => Mat::new(M_MUD, [0.7, 0.56, 0.4]),
        "timber" | "palisade" => Mat::new(M_TIMBER, [0.42, 0.33, 0.24]),
        "ashlar" => Mat::new(M_STONE, [0.72, 0.69, 0.62]),
        _ => Mat::new(M_RUBBLE, [0.66, 0.63, 0.57]),
    };
    let cap = Mat::new(M_STONE, [0.7, 0.68, 0.62]).layer(2);
    let size = s.size();
    if s.kind == "tower" {
        let r = s.len * 0.5;
        k.prism(Vec3::ZERO, r, -1.5, s.height, 14, &wm, !s.roof);
        // a corbelled parapet with merlons
        k.prism(Vec3::ZERO, r + 0.25, s.height - 0.4, s.height + 0.1, 14, &cap, false);
        if s.roof {
            k.cone(Vec3::ZERO, r + 0.5, s.height, s.height + s.len * 0.9, 14, &Mat::new(M_SLATE, [0.32, 0.33, 0.36]), 0.0);
        } else {
            for i in 0..10 {
                let a = i as f32 / 10.0 * std::f32::consts::TAU;
                let c = Vec3::new(a.cos(), 0.0, a.sin()) * (r - 0.1) + Vec3::Y * (s.height + 0.5);
                let t = Vec3::new(-a.sin(), 0.0, a.cos());
                k.obox(c, [t, Vec3::Y, t.cross(Vec3::Y)], Vec3::new(0.4, 0.45, 0.3), &wm);
            }
        }
        // arrow slits
        let mut gm = Mat::new(M_PAINT, [0.04, 0.04, 0.04]);
        gm.layer = 0;
        for i in 0..4 {
            let a = i as f32 * std::f32::consts::FRAC_PI_2 + 0.4;
            let c = Vec3::new(a.cos(), 0.0, a.sin()) * (r + 0.005) + Vec3::Y * (s.height * 0.6);
            let t = Vec3::new(-a.sin(), 0.0, a.cos());
            k.obox(c, [t, Vec3::Y, t.cross(Vec3::Y)], Vec3::new(0.08, 0.6, 0.02), &gm);
        }
        return unitize(k.m, size, size.y * 0.5 - 1.5);
    }
    // a wall: battered foot, wall walk with merlons on the outside (+x) face
    let (hl, ht) = (s.len * 0.5, s.thick * 0.5);
    k.aabb(Vec3::new(-ht - 0.25, -1.0, -hl), Vec3::new(ht + 0.25, 0.6, hl), &wm);
    k.aabb(Vec3::new(-ht, 0.6, -hl), Vec3::new(ht, s.height, hl), &wm);
    k.aabb(Vec3::new(-ht - 0.05, s.height - 0.1, -hl), Vec3::new(ht + 0.05, s.height + 0.05, hl), &cap);
    let n = (s.len / 1.8).floor().max(1.0) as usize;
    for i in 0..n {
        let z = -hl + (i as f32 + 0.5) * s.len / n as f32;
        k.aabb(Vec3::new(ht - 0.45, s.height, z - 0.5), Vec3::new(ht, s.height + 0.95, z + 0.5), &wm);
    }
    unitize(k.m, size, size.y * 0.5 - 1.0)
}

/// Street furniture and small structures.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct PropSpec {
    pub kind: String,
    pub era: String,
    pub seed: u64,
}

impl PropSpec {
    pub fn key(&self) -> String {
        format!("arch:x{}", serde_json::to_string(self).unwrap_or_default().bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)))
    }
}

/// A prop in metres, foot at y = 0, front towards -z. Returns the mesh, its box size and box centre height.
pub fn prop_m(s: &PropSpec) -> (Mesh, Vec3, f32) {
    let mut k = Kb::default();
    let mut r = R(s.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let old = matches!(s.era.as_str(), "prehistoric" | "ancient" | "medieval" | "early_modern");
    let iron = Mat::new(M_METAL, [0.12, 0.12, 0.13]);
    let stone = Mat::new(M_STONE, [0.7, 0.68, 0.62]).layer(2);
    let rough_stone = Mat::new(M_RUBBLE, [0.62, 0.6, 0.55]);
    let wood = Mat::new(M_WOOD, [0.38, 0.28, 0.19]);
    match s.kind.as_str() {
        "street_light" | "lamp" | "lantern" | "torch" => {
            if old || s.era == "industrial" {
                // a lantern on a cast-iron (or timber) post
                let post = if s.era == "medieval" || s.era == "ancient" || s.era == "prehistoric" { wood } else { iron };
                k.prism(Vec3::ZERO, 0.16, 0.0, 0.5, 8, &post, false);
                k.prism(Vec3::ZERO, 0.07, 0.5, 3.2, 8, &post, false);
                k.prism(Vec3::ZERO, 0.12, 3.2, 3.3, 8, &post, true);
                let mut gl = Mat::new(M_PAINT, [1.0, 0.85, 0.6]);
                gl.layer = 8;
                k.aabb(Vec3::new(-0.16, 3.3, -0.16), Vec3::new(0.16, 3.75, 0.16), &gl);
                for (x, z) in [(-0.17, -0.17), (0.17, -0.17), (0.17, 0.17), (-0.17, 0.17)] {
                    k.aabb(Vec3::new(x - 0.02, 3.3, z - 0.02), Vec3::new(x + 0.02, 3.75, z + 0.02), &iron);
                }
                k.cone(Vec3::ZERO, 0.28, 3.75, 4.0, 4, &iron, std::f32::consts::FRAC_PI_4);
                return (k.m, Vec3::new(0.6, 4.0, 0.6), 2.0);
            }
            // a modern column with an arm over the road (+z is the road side after the yaw)
            let grey = Mat::new(M_METAL, [0.55, 0.56, 0.57]);
            k.prism(Vec3::ZERO, 0.11, 0.0, 7.6, 10, &grey, false);
            k.prism(Vec3::ZERO, 0.16, 0.0, 0.9, 10, &grey, true);
            k.beam(Vec3::new(0.0, 7.5, 0.0), Vec3::new(0.0, 7.75, 1.6), Vec3::X, 0.08, 0.08, &grey);
            k.aabb(Vec3::new(-0.16, 7.62, 1.3), Vec3::new(0.16, 7.8, 2.1), &grey);
            let mut lens = Mat::new(M_PAINT, [1.0, 0.95, 0.85]);
            lens.layer = 8;
            k.aabb(Vec3::new(-0.13, 7.6, 1.35), Vec3::new(0.13, 7.62, 2.05), &lens);
            (k.m, Vec3::new(0.5, 7.8, 4.2), 3.9)
        }
        "well" => {
            // a round stone parapet with a timber frame, a little roof and a bucket
            k.prism(Vec3::ZERO, 0.9, -0.2, 0.75, 14, &rough_stone, false);
            k.prism(Vec3::ZERO, 0.7, -0.2, 0.75, 14, &Mat::new(M_PAINT, [0.05, 0.05, 0.06]), true);
            k.prism(Vec3::ZERO, 0.95, 0.75, 0.85, 14, &stone, false);
            for x in [-0.8f32, 0.8] {
                k.aabb(Vec3::new(x - 0.07, 0.7, -0.07), Vec3::new(x + 0.07, 2.2, 0.07), &wood);
            }
            k.beam(Vec3::new(-0.9, 1.8, 0.0), Vec3::new(0.9, 1.8, 0.0), Vec3::Z, 0.1, 0.1, &wood);
            let rm = if s.era == "medieval" || s.era == "prehistoric" { Mat::new(M_THATCH, [0.6, 0.52, 0.32]) } else { Mat::new(M_TILE, [0.6, 0.32, 0.22]) };
            let wd = Mat::new(M_WOOD, [0.32, 0.25, 0.18]);
            roof_plane(&mut k, Vec3::new(-1.0, 2.0, -0.75), Vec3::new(1.0, 2.0, -0.75), Vec3::new(1.0, 2.55, 0.0), Vec3::new(-1.0, 2.55, 0.0), 0.06, &rm, &wd, &wd);
            roof_plane(&mut k, Vec3::new(1.0, 2.0, 0.75), Vec3::new(-1.0, 2.0, 0.75), Vec3::new(-1.0, 2.55, 0.0), Vec3::new(1.0, 2.55, 0.0), 0.06, &rm, &wd, &wd);
            k.prism(Vec3::new(0.0, 0.0, 0.0), 0.15, 1.2, 1.45, 8, &wd, true);
            (k.m, Vec3::new(2.0, 2.8, 2.0), 1.3)
        }
        "pump" | "standpipe" => {
            k.aabb(Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 0.12, 0.5), &stone);
            k.prism(Vec3::ZERO, 0.12, 0.12, 1.3, 10, &iron, true);
            k.beam(Vec3::new(0.0, 1.1, 0.0), Vec3::new(0.0, 0.95, -0.35), Vec3::X, 0.05, 0.05, &iron);
            k.beam(Vec3::new(0.0, 1.25, 0.0), Vec3::new(0.0, 1.45, 0.6), Vec3::X, 0.04, 0.04, &iron);
            k.aabb(Vec3::new(-0.35, 0.12, -0.75), Vec3::new(0.35, 0.35, -0.35), &stone);
            (k.m, Vec3::new(1.0, 1.5, 1.6), 0.75)
        }
        "hydrant" => {
            super::hydrant::hydrant(&mut k, s.seed);
            (k.m, super::hydrant::SIZE, super::hydrant::SIZE.y * 0.5)
        }
        "bus_stop" => {
            let frame = Mat::new(M_METAL, [0.3, 0.32, 0.34]);
            let mut glass = Mat::new(M_GLASS, [0.85, 0.9, 0.9]);
            glass.layer = 255;
            for x in [-1.45f32, 1.45] {
                for z in [-0.65f32, 0.65] {
                    k.aabb(Vec3::new(x - 0.04, 0.0, z - 0.04), Vec3::new(x + 0.04, 2.5, z + 0.04), &frame);
                }
            }
            k.aabb(Vec3::new(-1.6, 2.5, -0.85), Vec3::new(1.6, 2.6, 0.85), &frame);
            k.quad_uv([Vec3::new(-1.45, 0.15, 0.65), Vec3::new(1.45, 0.15, 0.65), Vec3::new(1.45, 2.4, 0.65), Vec3::new(-1.45, 2.4, 0.65)], [[0.0, 20.0], [0.98, 20.0], [0.98, 20.98], [0.0, 20.98]], Vec3::Z, &glass, [1.0; 4]);
            k.quad_uv([Vec3::new(-1.45, 0.15, 0.65), Vec3::new(-1.45, 2.4, 0.65), Vec3::new(-1.45, 2.4, -0.65), Vec3::new(-1.45, 0.15, -0.65)], [[0.0, 20.0], [0.98, 20.0], [0.98, 20.98], [0.0, 20.98]], -Vec3::X, &glass, [1.0; 4]);
            k.aabb(Vec3::new(-1.2, 0.45, 0.25), Vec3::new(1.2, 0.5, 0.6), &wood);
            (k.m, Vec3::new(3.2, 2.6, 1.7), 1.3)
        }
        "market_cross" | "statue" => {
            for (i, rr) in [1.6f32, 1.25, 0.9].iter().enumerate() {
                k.aabb(Vec3::new(-rr, i as f32 * 0.3, -rr), Vec3::new(*rr, (i + 1) as f32 * 0.3, *rr), &stone);
            }
            if s.kind == "market_cross" {
                k.prism(Vec3::ZERO, 0.22, 0.9, 4.2, 8, &stone, true);
                k.aabb(Vec3::new(-0.45, 3.7, -0.1), Vec3::new(0.45, 3.9, 0.1), &stone);
            } else {
                k.aabb(Vec3::new(-0.55, 0.9, -0.55), Vec3::new(0.55, 2.4, 0.55), &stone);
                let bronze = Mat::new(M_METAL, [0.25, 0.32, 0.26]);
                k.prism(Vec3::ZERO, 0.28, 2.4, 3.6, 8, &bronze, false);
                k.prism(Vec3::new(0.0, 0.0, 0.0), 0.15, 3.6, 3.95, 8, &bronze, true);
                k.beam(Vec3::new(0.0, 3.4, 0.0), Vec3::new(0.45, 3.9, -0.1), Vec3::Z, 0.1, 0.1, &bronze);
            }
            (k.m, Vec3::new(3.2, 4.2, 3.2), 2.1)
        }
        "fountain" => {
            k.prism(Vec3::ZERO, 2.6, 0.0, 0.55, 20, &stone, false);
            k.prism(Vec3::ZERO, 2.35, 0.0, 0.45, 20, &Mat::new(M_GLASS, [0.35, 0.45, 0.45]).layer(255), true);
            k.prism(Vec3::ZERO, 0.3, 0.0, 1.6, 10, &stone, false);
            k.prism(Vec3::ZERO, 0.9, 1.6, 1.75, 14, &stone, true);
            k.prism(Vec3::ZERO, 0.15, 1.75, 2.3, 8, &stone, true);
            (k.m, Vec3::new(5.2, 2.3, 5.2), 1.15)
        }
        "fire_pit" => {
            for i in 0..10 {
                let a = i as f32 / 10.0 * std::f32::consts::TAU;
                let c = Vec3::new(a.cos(), 0.12, a.sin()) * 0.75;
                k.obox(c, [Vec3::new(-a.sin(), 0.0, a.cos()), Vec3::Y, Vec3::new(a.cos(), 0.0, a.sin())], Vec3::new(0.2, 0.14, 0.15), &rough_stone);
            }
            k.prism(Vec3::ZERO, 0.6, -0.05, 0.03, 10, &Mat::new(M_DIRT, [0.12, 0.1, 0.09]), true);
            (k.m, Vec3::new(1.8, 0.3, 1.8), 0.15)
        }
        "market_stall" => {
            // a timber stall with a striped awning and goods on the counter
            for x in [-1.2f32, 1.2] {
                for z in [-0.7f32, 0.7] {
                    k.aabb(Vec3::new(x - 0.05, 0.0, z - 0.05), Vec3::new(x + 0.05, if z < 0.0 { 2.2 } else { 2.0 }, z + 0.05), &wood);
                }
            }
            kit_building::kit_market::counter(&mut k, &mut r, Vec3::new(0.0, 0.0, -0.30), 1.14, 0.42, false);
            kit_building::kit_market::canopy(&mut k, &mut r, [-1.38, 1.38], [-1.1, 0.8], [2.33, 2.11]);
            (k.m, Vec3::new(2.8, 2.3, 2.0), 1.15)
        }
        "bench" => {
            k.aabb(Vec3::new(-0.9, 0.42, -0.2), Vec3::new(0.9, 0.47, 0.2), &wood);
            k.aabb(Vec3::new(-0.9, 0.5, 0.18), Vec3::new(0.9, 0.85, 0.22), &wood);
            for x in [-0.8f32, 0.8] {
                k.aabb(Vec3::new(x - 0.04, 0.0, -0.2), Vec3::new(x + 0.04, 0.42, 0.2), &iron);
            }
            (k.m, Vec3::new(1.8, 0.9, 0.45), 0.45)
        }
        kind if super::grounds::KINDS.contains(&kind) => {
            let (k, size, cy) = super::grounds::prop(kind, &s.era, s.seed).expect("listed in KINDS");
            (k.m, size, cy)
        }
        _ => {
            // a crate stack
            k.aabb(Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 1.0, 0.5), &Mat::new(M_TIMBER, [0.5, 0.38, 0.25]));
            (k.m, Vec3::ONE, 0.5)
        }
    }
}

pub fn prop_unit(s: &PropSpec) -> Mesh {
    let (m, size, cy) = prop_m(s);
    unitize(m, size, cy)
}

/// A field boundary through posts on the ground (local coordinates, y = ground at each post).
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FenceSpec {
    /// rail | stone | hedge | low_hedge | bund | wattle | board | picket | railing | brick_wall | block_wall | mud_wall | earth_wall
    pub kind: String,
    pub posts: Vec<[f32; 3]>,
    pub seed: u64,
}

/// A wall of rammed or bricked earth under plaster: one body from end to end, so that what the weather did to it does not
/// begin again at every post. `tiled`: the East Asian kind, on a foot of field stones and under a small roof of its own.
fn earth_wall(k: &mut Kb, pts: &[Vec3], tiled: bool, seed: u64) {
    let body = if tiled { Mat::new(M_MUD, [0.74, 0.63, 0.47]).layer(1) } else { Mat::new(M_MUD, [0.68, 0.56, 0.42]) };
    let (h, foot, t) = if tiled { (1.62, 0.34, 0.17) } else { (2.1, 0.0, 0.2) };
    let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
    let last = pts.len() - 1;
    // at each post: the way across, stretched where the wall turns, and how far along it is
    let across = |i: usize| {
        let of = |a: usize, b: usize| Vec3::Y.cross(flat(pts[b] - pts[a]).normalize_or(Vec3::X));
        let (p, q) = (of(i.saturating_sub(1), i.max(1)), of(i.min(last - 1), (i + 1).min(last)));
        let m = (p + q).normalize_or(p);
        m / m.dot(p).max(0.5)
    };
    let start = (seed % 97) as f32 * 1.7;
    let mut s0 = start;
    // (a face from height `lo` to `hi`, `lo.1` and `hi.1` out from the middle)
    let mut face = |k: &mut Kb, i: usize, s: [f32; 2], sg: f32, lo: (f32, f32), hi: (f32, f32), m: &Mat| {
        let (oa, ob) = (across(i) * sg, across(i + 1) * sg);
        let (a, b) = (pts[i], pts[i + 1]);
        let at = |p: Vec3, o: Vec3, (y, out): (f32, f32)| p + o * out + Vec3::Y * y;
        let q = [at(a, oa, lo), at(b, ob, lo), at(b, ob, hi), at(a, oa, hi)];
        let n = (q[1] - q[0]).cross(q[3] - q[0]).normalize_or(oa) * sg;
        let n = if n.dot(oa * (hi.0 - lo.0).abs() + Vec3::Y * (lo.1 - hi.1)) < 0.0 { -n } else { n };
        let rise = Vec2::new(hi.0 - lo.0, hi.1 - lo.1).length();
        // (the two sides wear on their own)
        let u = if sg > 0.0 { 0.0 } else { 53.0 };
        k.quad_uv(q, [[s[0] + u, lo.0.max(0.0)], [s[1] + u, lo.0.max(0.0)], [s[1] + u, lo.0.max(0.0) + rise], [s[0] + u, lo.0.max(0.0) + rise]], n, m, [1.0; 4]);
    };
    for i in 0..last {
        let len = flat(pts[i + 1] - pts[i]).length();
        let s = [s0, s0 + len];
        s0 += len;
        if len < 0.05 {
            continue;
        }
        for sg in [-1.0, 1.0] {
            if tiled {
                let stone = Mat::new(M_RUBBLE, [0.5, 0.49, 0.46]);
                face(k, i, s, sg, (-0.5, t + 0.07), (foot, t + 0.05), &stone);
                face(k, i, s, sg, (foot, t + 0.05), (foot + 0.01, t), &stone);
                face(k, i, s, sg, (foot, t), (h, t - 0.04), &body);
                // the sill the roof rests on, the tiles and the ridge
                let wood = Mat::new(M_WOOD, [0.27, 0.21, 0.16]);
                face(k, i, s, sg, (h - 0.11, t + 0.02), (h, t + 0.02), &wood);
                let tile = Mat::new(M_TILE, [0.235, 0.24, 0.25]);
                face(k, i, s, sg, (h, t + 0.02), (h - 0.03, t + 0.22), &wood);
                face(k, i, s, sg, (h - 0.03, t + 0.22), (h + 0.03, t + 0.22), &tile);
                face(k, i, s, sg, (h + 0.03, t + 0.22), (h + 0.27, 0.05), &tile);
                let ridge = Mat::new(M_STONE, [0.235, 0.24, 0.25]).layer(2);
                face(k, i, s, sg, (h + 0.22, 0.07), (h + 0.37, 0.06), &ridge);
                face(k, i, s, sg, (h + 0.37, 0.06), (h + 0.40, 0.0), &ridge);
            } else {
                face(k, i, s, sg, (-0.5, t + 0.03), (h, t - 0.02), &body);
                // (the top is rounded off by hand)
                face(k, i, s, sg, (h, t - 0.02), (h + 0.07, t - 0.09), &body);
                face(k, i, s, sg, (h + 0.07, t - 0.09), (h + 0.09, 0.0), &body);
            }
        }
    }
    // its two ends
    for (i, sg) in [(0, -1.0f32), (last, 1.0)] {
        let o = across(i);
        let along = flat(if i == 0 { pts[1] - pts[0] } else { pts[last] - pts[last - 1] }).normalize_or(Vec3::X) * sg;
        let mut end = |lo: (f32, f32), hi: (f32, f32), m: &Mat| {
            let q = [(-lo.1, lo.0), (lo.1, lo.0), (hi.1, hi.0), (-hi.1, hi.0)];
            k.quad_uv(q.map(|(x, y)| pts[i] + o * x + Vec3::Y * y), q.map(|(x, y)| [x + start, y.max(0.0)]), along, m, [1.0; 4]);
        };
        if tiled {
            end((-0.5, t + 0.07), (foot, t + 0.05), &Mat::new(M_RUBBLE, [0.5, 0.49, 0.46]));
            end((foot, t), (h, t - 0.04), &body);
            end((h - 0.03, t + 0.22), (h + 0.03, t + 0.22), &Mat::new(M_PLASTER, [0.8, 0.78, 0.73]));
            end((h + 0.03, t + 0.22), (h + 0.38, 0.05), &Mat::new(M_PLASTER, [0.8, 0.78, 0.73]));
        } else {
            end((-0.5, t + 0.03), (h, t - 0.02), &body);
            end((h, t - 0.02), (h + 0.08, t - 0.09), &body);
        }
    }
}

fn t_dir(d: Vec3) -> Vec3 {
    Vec3::new(d.x, 0.0, d.z).normalize_or(Vec3::X)
}

pub fn fence(s: &FenceSpec) -> Mesh {
    fence_at(s, false)
}

/// `fence`; `far`: a hedge without its single leaves and with a coarser outline.
pub fn fence_at(s: &FenceSpec, far: bool) -> Mesh {
    let mut k = Kb::default();
    let wood = Mat::new(M_WOOD, [0.4, 0.33, 0.25]);
    let pts: Vec<Vec3> = s.posts.iter().map(|p| Vec3::from(*p)).collect();
    let mut r = R(s.seed | 1);
    if matches!(s.kind.as_str(), "hedge" | "low_hedge") {
        let (h, w, rough, col) = if s.kind == "hedge" { (1.5 + r.range(-0.15, 0.2), 0.5 + r.range(0.0, 0.12), 0.17, [0.165, 0.24, 0.11]) } else { (0.6 + r.range(-0.08, 0.1), 0.30 + r.range(0.0, 0.08), 0.06, [0.165, 0.24, 0.115]) };
        k.hedge(&pts, h, w, rough, if far { 0.0 } else { 1.0 }, &Mat::new(M_HEDGE, col), &mut r);
        return k.m;
    }
    if matches!(s.kind.as_str(), "mud_wall" | "earth_wall") {
        earth_wall(&mut k, &pts, s.kind == "earth_wall", s.seed);
        return k.m;
    }
    // how far along the pieces of a wall are: its stains and bare patches run on, or every piece would show the same
    let mut run = (s.seed % 89) as f32 * 1.37;
    for (i, w) in pts.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        let d = b - a;
        let len = Vec2::new(d.x, d.z).length();
        if len < 0.05 {
            continue;
        }
        let from = k.m.vertices.len();
        let t = Vec3::new(d.x, 0.0, d.z) / len;
        let side = Vec3::Y.cross(t);
        match s.kind.as_str() {
            "stone" => {
                let h = 0.85 + r.range(-0.1, 0.1);
                let m = Mat::new(M_RUBBLE, [0.6, 0.58, 0.53]);
                let c = (a + b) * 0.5;
                let up = Vec3::new(0.0, 1.0, 0.0);
                let along = (b - a).normalize();
                let nn = along.cross(up).normalize();
                let upn = nn.cross(along).normalize();
                k.obox(c + upn * (h * 0.5 - 0.25), [along, upn, nn], Vec3::new((b - a).length() * 0.5 + 0.15, h * 0.5 + 0.25, 0.3), &m);
                k.obox(c + upn * (h + 0.05), [along, upn, nn], Vec3::new((b - a).length() * 0.5 + 0.15, 0.1, 0.33), &Mat::new(M_RUBBLE, [0.52, 0.5, 0.46]));
            }
            // what a planted tree stands in: the first post is the tree's foot, the others points on the ground round
            // it, evenly from +x towards +z (yards.rs tree_foot)
            "tree_pit" | "tree_pit_staked" | "mulch" | "mulch_staked" => {
                if i > 0 {
                    break;
                }
                let paved = s.kind.starts_with("tree_pit");
                let round = &pts[1..];
                let land = |q: usize, n: usize| {
                    let x = q as f32 / n as f32 * round.len() as f32;
                    let (k, f) = (x as usize, x.fract());
                    let y = |k: usize| round[k % round.len()].y - a.y;
                    y(k) + (y(k + 1) - y(k)) * f
                };
                let rim = len * r.range(0.92, 1.12);
                let n = 20;
                let soil = Mat { layer: 8, ..Mat::new(M_DIRT, if paved { [0.21, 0.175, 0.14] } else { [0.25, 0.185, 0.135] }) };
                let dir = |q: usize| Vec3::new((q as f32 / n as f32 * std::f32::consts::TAU).cos(), 0.0, (q as f32 / n as f32 * std::f32::consts::TAU).sin());
                // soil drawn up a little to the trunk, its edge ragged where it is not kerbed
                let edge: Vec<f32> = (0..n).map(|_| if paved { rim } else { rim * r.range(0.86, 1.14) }).collect();
                let top = if paved { 0.075 } else { 0.05 };
                for q in 0..n {
                    let w = (q + 1) % n;
                    let ring = |q: usize, f: f32, y: f32| a + dir(q) * edge[q] * f + Vec3::Y * (y + land(q, n) * f);
                    for (f0, y0, f1, y1) in [(0.0, top + 0.07, 0.5, top + 0.045), (0.5, top + 0.045, 1.0, if paved { top } else { 0.015 }), (1.0, 0.015, 1.12, -0.16)].into_iter().take(if paved { 2 } else { 3 }) {
                        let p = [ring(q, f0, y0), ring(w, f0, y0), ring(w, f1, y1), ring(q, f1, y1)];
                        k.quad_uv(p, p.map(|v| [v.x, v.z]), Vec3::Y, &soil, [if f0 == 0.0 { 0.55 } else { 0.85 }, if f0 == 0.0 { 0.55 } else { 0.85 }, 0.85, 0.85]);
                    }
                    if paved {
                        // a kerb of granite setts
                        let c = a + (dir(q) + dir(w)).normalize() * rim * 1.03 + Vec3::Y * (land(q, n) + 0.045 + r.range(0.0, 0.012));
                        let out = (dir(q) + dir(w)).normalize();
                        k.obox(c, [Vec3::Y.cross(out), Vec3::Y, out], Vec3::new(rim * (std::f32::consts::PI / n as f32) * 0.95, 0.055, 0.05), &Mat::new(M_CONCRETE, [0.5 + r.range(-0.05, 0.05); 3]));
                    }
                }
                if s.kind.ends_with("staked") {
                    let turn = r.range(0.0, 6.28);
                    let d = Vec3::new(turn.cos(), 0.0, turn.sin());
                    for sg in [-1.0f32, 1.0] {
                        k.beam(a + d * sg * 0.34 - Vec3::Y * 0.2, a + d * sg * 0.33 + Vec3::Y * 1.45, Vec3::X, 0.055, 0.055, &wood);
                    }
                    k.beam(a - d * 0.33 + Vec3::Y * 1.25, a + d * 0.33 + Vec3::Y * 1.25, Vec3::Y, 0.012, 0.05, &Mat::new(M_METAL, [0.09, 0.09, 0.085]));
                }
            }
            // granite edging of a paved place: a hand above the paving (at the height of the posts), down into the ground
            "edging" => {
                let m = Mat::new(M_CONCRETE, [0.47 + r.range(-0.03, 0.03); 3]);
                k.beam(a - Vec3::Y * 0.2, b - Vec3::Y * 0.2, Vec3::Y, 0.18, 0.6, &m);
            }
            // a drain of an old street: a bed that is seldom dry between two rows of rough stone
            "gutter" => {
                for (o, h) in [(-0.21f32, 0.10f32), (0.21, 0.115)] {
                    let n = (len / 0.7).round().max(1.0) as usize;
                    for j in 0..n {
                        let at = |f: f32| a + d * f + side * o;
                        let (p, q) = (at((j as f32 + 0.012) / n as f32), at((j as f32 + 0.988) / n as f32));
                        let y = Vec3::Y * (h - 0.15 + r.range(-0.012, 0.012));
                        k.beam(p + y, q + y, Vec3::Y, 0.13 + r.range(-0.015, 0.02), 0.3, &Mat::new(M_RUBBLE, [0.42 + r.range(-0.04, 0.05); 3]));
                    }
                }
                let bed = Mat { layer: 16, ..Mat::new(M_DIRT, [0.17, 0.15, 0.125]) };
                let q = [a - side * 0.17, b - side * 0.17, b + side * 0.17, a + side * 0.17].map(|p| p + Vec3::Y * 0.03);
                k.quad_uv(q, q.map(|p| [p.x, p.z]), Vec3::Y, &bed, [0.55; 4]);
            }
            // long slabs over it, before a door
            "gutter_slab" => {
                let n = (len / 0.42).round().max(1.0) as usize;
                for j in 0..n {
                    let c = a + d * ((j as f32 + 0.5) / n as f32) + Vec3::Y * (0.12 + r.range(-0.008, 0.008));
                    k.obox(c, [t, Vec3::Y, side], Vec3::new(len / n as f32 * 0.485, 0.045, 0.36 + r.range(-0.02, 0.03)), &Mat::new(M_RUBBLE, [0.5 + r.range(-0.04, 0.04); 3]));
                }
            }
            // holds up the higher of two lots: cast concrete with a coping a hand above the ground behind it (at the
            // height of the posts), its foot far down in the ground of the lower one
            "retaining" => {
                let m = Mat::new(M_CONCRETE, [0.56, 0.55, 0.52]);
                k.beam(a - Vec3::Y * 2.75, b - Vec3::Y * 2.75, Vec3::Y, 0.36, 5.5, &m);
                k.beam(a, b, Vec3::Y, 0.46, 0.09, &Mat::new(M_CONCRETE, [0.64, 0.63, 0.6]));
            }
            // garden walls and board fences: a flat-sided run with a cap
            "brick_wall" | "block_wall" | "board" => {
                let (m, h, t, cap) = match s.kind.as_str() {
                    "brick_wall" => (Mat::new(M_BRICK, [0.48, 0.27, 0.2]), 1.1, 0.12, Some(Mat::new(M_STONE, [0.62, 0.6, 0.56]).layer(2))),
                    "block_wall" => (Mat::new(M_CONCRETE, [0.66, 0.65, 0.62]), 1.35, 0.08, Some(Mat::new(M_CONCRETE, [0.5, 0.5, 0.48]))),
                    _ => (Mat::new(M_TIMBER, [0.47, 0.37, 0.27]), 1.75, 0.03, Some(Mat::new(M_WOOD, [0.42, 0.33, 0.24]))),
                };
                let c = (a + b) * 0.5;
                let slope = d.y / len;
                // stands upright, its foot in the ground along the slope
                let half = len * 0.5 + if t > 0.05 { t } else { 0.0 };
                let foot = 0.35 + slope.abs() * half;
                k.obox(c + Vec3::Y * ((h - foot) * 0.5), [t_dir(d), Vec3::Y, side], Vec3::new(half, (h + foot) * 0.5, t), &m);
                if let Some(cap) = cap {
                    k.obox(c + Vec3::Y * (h + 0.03), [t_dir(d), Vec3::Y, side], Vec3::new(half, 0.035, t + 0.04), &cap);
                }
                if s.kind == "board" {
                    k.aabb(b - Vec3::new(0.05, 0.3, 0.05), b + Vec3::new(0.05, h + 0.12, 0.05), &wood);
                }
            }
            "picket" | "railing" => {
                let (m, h, gap, w) = if s.kind == "picket" { (Mat::new(M_PAINT, [0.9, 0.9, 0.87]), 0.95, 0.17, 0.07) } else { (Mat::new(M_METAL, [0.08, 0.08, 0.09]), 1.15, 0.16, 0.02) };
                for y in [0.22f32, h - 0.18] {
                    k.beam(a + Vec3::Y * y, b + Vec3::Y * y, side, 0.05, 0.03, &m);
                }
                let n = (len / gap).round().max(1.0) as usize;
                for q in 0..n {
                    let p = a + d * ((q as f32 + 0.5) / n as f32);
                    // a flat bar seen from both sides
                    for f in [side, -side] {
                        let u = f.cross(Vec3::Y) * w * 0.5;
                        let o = p + f * 0.02;
                        k.quad_uv([o - u + Vec3::Y * 0.05, o + u + Vec3::Y * 0.05, o + u + Vec3::Y * h, o - u + Vec3::Y * h], [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], f, &m, [0.8, 0.8, 1.0, 1.0]);
                    }
                }
                k.aabb(b - Vec3::new(0.05, 0.3, 0.05), b + Vec3::new(0.05, h + 0.08, 0.05), &m);
            }
            // round an airfield or a works: steel posts, a wire mesh, barbed wire leaning out
            "security" => {
                let m = Mat::new(M_METAL, [0.5, 0.52, 0.53]);
                let h = 2.4;
                k.aabb(b - Vec3::new(0.04, 0.4, 0.04), b + Vec3::new(0.04, h, 0.04), &m);
                k.beam(b + Vec3::Y * h, b + Vec3::Y * (h + 0.4) + side * 0.3, t, 0.05, 0.05, &m);
                k.beam(a + Vec3::Y * h, b + Vec3::Y * h, side, 0.05, 0.05, &m);
                let mut wire = |p: Vec3, q: Vec3, w: f32| {
                    for f in [side, -side] {
                        k.quad_uv([p, q, q + Vec3::Y * w, p + Vec3::Y * w], [[0.0, 0.0], [len, 0.0], [len, w], [0.0, w]], f, &m, [1.0; 4]);
                    }
                };
                for q in 0..9 {
                    wire(a + Vec3::Y * (0.1 + q as f32 * 0.27), b + Vec3::Y * (0.1 + q as f32 * 0.27), 0.022);
                }
                for q in 0..3 {
                    let o = Vec3::Y * (h + 0.12 + q as f32 * 0.13) + side * (0.1 + q as f32 * 0.1);
                    wire(a + o, b + o, 0.02);
                }
                let n = (len / 0.3).round().max(1.0) as usize;
                for q in 0..n {
                    let p = a + d * ((q as f32 + 0.5) / n as f32);
                    for f in [side, -side] {
                        let u = f.cross(Vec3::Y) * 0.01;
                        k.quad_uv([p - u, p + u, p + u + Vec3::Y * h, p - u + Vec3::Y * h], [[0.0, 0.0], [0.02, 0.0], [0.02, h], [0.0, h]], f, &m, [1.0; 4]);
                    }
                }
            }
            "bund" => {
                let m = Mat::new(M_MUD, [0.45, 0.38, 0.28]);
                let along = (b - a).normalize();
                let nn = along.cross(Vec3::Y).normalize();
                let upn = nn.cross(along).normalize();
                k.obox((a + b) * 0.5 + upn * 0.05, [along, upn, nn], Vec3::new((b - a).length() * 0.5 + 0.3, 0.3, 0.35), &m);
            }
            _ => {
                // post and rail (wattle: woven hurdles, lower)
                let wattle = s.kind == "wattle";
                if i == 0 {
                    k.aabb(a - Vec3::new(0.06, 0.3, 0.06), a + Vec3::new(0.06, 1.25, 0.06), &wood);
                }
                k.aabb(b - Vec3::new(0.06, 0.3, 0.06), b + Vec3::new(0.06, 1.25, 0.06), &wood);
                if wattle {
                    let along = (b - a).normalize();
                    let nn = along.cross(Vec3::Y).normalize();
                    let upn = nn.cross(along).normalize();
                    k.obox((a + b) * 0.5 + upn * 0.55, [along, upn, nn], Vec3::new((b - a).length() * 0.5, 0.45, 0.04), &Mat::new(M_TIMBER, [0.42, 0.34, 0.22]));
                } else {
                    for y in [0.45f32, 1.05] {
                        k.beam(a + Vec3::Y * y + side * 0.07, b + Vec3::Y * y + side * 0.07, side, 0.12, 0.05, &wood);
                    }
                }
            }
        }
        if matches!(s.kind.as_str(), "stone" | "brick_wall" | "block_wall" | "board") {
            for v in &mut k.m.vertices[from..] {
                v.uv[0] += run;
            }
        }
        run += len;
    }
    k.m
}

/// A bridge's structure under and beside a draped road deck: deck edge, parapets with coping, the soffit and
/// piers down to the ground or the river bed. The road surface itself is the road mesh.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct BridgeSpec {
    /// stone (masonry, old eras) or concrete
    pub kind: String,
    /// left and right deck edges, local metres, one pair per station along the bridge
    pub edges: Vec<[[f32; 3]; 2]>,
    /// local height of the ground (or river bed) under each station
    pub ground: Vec<f32>,
    pub seed: u64,
    /// longest span wanted, m (0 = about 14 for concrete, 11 for stone); long spans get a deeper deck
    #[serde(skip_serializing_if = "is_zero")]
    pub span: f32,
    /// stretches along the bridge, m, where no pier may stand (a road or a rail track passes there)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keep: Vec<[f32; 2]>,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

fn wid_of(l: Vec3, r: Vec3) -> f32 {
    Vec3::new(r.x - l.x, 0.0, r.z - l.z).length()
}

pub fn bridge(s: &BridgeSpec) -> Mesh {
    let mut k = Kb::default();
    let stone = s.kind == "stone";
    let body = if stone { Mat::new(M_STONE, [0.58, 0.55, 0.5]) } else { Mat::new(M_CONCRETE, [0.6, 0.6, 0.58]) };
    let cope = if stone { Mat::new(M_STONE, [0.66, 0.63, 0.58]).layer(2) } else { Mat::new(M_CONCRETE, [0.68, 0.68, 0.66]) };
    let (depth, ph, pw) = if stone { (0.9f32, 0.95f32, 0.4f32) } else { ((s.span / 20.0).clamp(0.8, 2.2), 1.05, 0.3) };
    let n = s.edges.len();
    if n < 2 {
        return k.m;
    }
    let pts = |i: usize| (Vec3::from(s.edges[i][0]), Vec3::from(s.edges[i][1]));
    let ground = |i: usize| s.ground.get(i).copied().or(s.ground.last().copied()).unwrap_or(-1.0e3);
    // distance along the bridge at each station
    let mut dist = vec![0.0f32; n];
    for i in 1..n {
        let ((la, ra), (lb, rb)) = (pts(i - 1), pts(i));
        dist[i] = dist[i - 1] + ((la + ra) * 0.5).distance((lb + rb) * 0.5);
    }
    let total = dist[n - 1];
    // supports: the two abutments and piers about every 14 m (stone arches: 9-13 m) where the deck is clear
    let target = if stone { (11.0 + (s.seed % 3) as f32).min(total) } else if s.span > 0.0 { s.span } else { 14.0 };
    let mut sup = vec![0usize];
    let barred = |d: f32| s.keep.iter().any(|k| d > k[0] && d < k[1]);
    for i in 1..n - 1 {
        let (l, r) = pts(i);
        let clear = (l.y + r.y) * 0.5 - depth - ground(i);
        let since = dist[i] - dist[*sup.last().unwrap()];
        // the last place before a stretch that has to stay open takes a pier early
        let before = since >= target * 0.35 && i + 2 < n && barred(dist[i + 1]) && !s.keep.is_empty();
        if (since >= target || before) && total - dist[i] >= target * 0.6 && clear > 1.2 && !barred(dist[i]) {
            sup.push(i);
        }
    }
    sup.push(n - 1);
    // the underside along the bridge: flat for concrete; for stone a segmental arch in each span
    let span_of = |d: f32| -> (f32, f32) {
        for w in sup.windows(2) {
            if d <= dist[w[1]] + 1e-3 {
                return (dist[w[0]], dist[w[1]]);
            }
        }
        (dist[sup[sup.len() - 2]], total)
    };
    let mut rise_of = vec![0.0f32; sup.len()];
    if stone {
        for (si, w) in sup.windows(2).enumerate() {
            let l = dist[w[1]] - dist[w[0]];
            let mut clear = f32::MAX;
            for i in w[0]..=w[1] {
                let (a, b) = pts(i);
                clear = clear.min((a.y + b.y) * 0.5 - depth - ground(i));
            }
            rise_of[si] = (l * 0.42).min((clear - 0.3).max(0.0));
        }
    }
    let under = |d: f32, deck: f32| -> f32 {
        if !stone {
            return deck - depth;
        }
        let (d0, d1) = span_of(d);
        let si = sup.windows(2).position(|w| (dist[w[0]] - d0).abs() < 1e-3).unwrap_or(0);
        let rise = rise_of[si];
        let t = ((d - d0) / (d1 - d0).max(0.1)).clamp(0.0, 1.0) * 2.0 - 1.0;
        // a segment of a circle through the springings and the crown
        let half = (d1 - d0) * 0.5;
        if rise < 0.05 || half < 0.1 {
            return deck - depth;
        }
        let rad = (half * half + rise * rise) / (2.0 * rise);
        let x = t * half;
        let y = (rad * rad - x * x).max(0.0).sqrt() - (rad - rise);
        deck - depth - rise + y
    };
    const SUB: usize = 3;
    for i in 0..n - 1 {
        let ((la, ra), (lb, rb)) = (pts(i), pts(i + 1));
        for q in 0..SUB {
            let (f0, f1) = (q as f32 / SUB as f32, (q + 1) as f32 / SUB as f32);
            let (l0, l1, r0, r1) = (la.lerp(lb, f0), la.lerp(lb, f1), ra.lerp(rb, f0), ra.lerp(rb, f1));
            let (d0, d1) = (dist[i] + (dist[i + 1] - dist[i]) * f0, dist[i] + (dist[i + 1] - dist[i]) * f1);
            let (u0, u1) = (under(d0, (l0.y + r0.y) * 0.5), under(d1, (l1.y + r1.y) * 0.5));
            for (a, b, other) in [(l0, l1, r0), (r0, r1, l0)] {
                let out = Vec3::new(a.x - other.x, 0.0, a.z - other.z).normalize_or(Vec3::X);
                let inn = -out;
                let (ya, yb) = (u0 - a.y, u1 - b.y);
                // outer face: from the underside to the top of the parapet
                let qd = [a + Vec3::Y * ya, b + Vec3::Y * yb, b + Vec3::Y * (ph + 0.08), a + Vec3::Y * (ph + 0.08)];
                k.quad_uv(qd, [[d0, a.y + ya], [d1, b.y + yb], [d1, b.y + ph + 0.08], [d0, a.y + ph + 0.08]], out, &body, [0.8, 0.8, 1.0, 1.0]);
                if stone && (ya < -depth - 0.05 || yb < -depth - 0.05) {
                    // the arch ring of dressed voussoirs, a little proud of the spandrel
                    let ring = 0.45;
                    let o = out * 0.04;
                    let qr = [a + o + Vec3::Y * ya, b + o + Vec3::Y * yb, b + o + Vec3::Y * (yb + ring), a + o + Vec3::Y * (ya + ring)];
                    k.quad_uv(qr, [[d0 * 2.2, 0.0], [d1 * 2.2, 0.0], [d1 * 2.2, ring], [d0 * 2.2, ring]], out, &cope, [0.85, 0.85, 1.0, 1.0]);
                    k.quad_uv([a + Vec3::Y * ya, b + Vec3::Y * yb, b + o + Vec3::Y * yb, a + o + Vec3::Y * ya], [[d0, 0.0], [d1, 0.0], [d1, 0.04], [d0, 0.04]], -Vec3::Y, &cope, [0.6; 4]);
                }
                // inner face of the parapet and the coping
                let (ai, bi) = (a + inn * pw, b + inn * pw);
                k.quad_uv([ai, bi, bi + Vec3::Y * ph, ai + Vec3::Y * ph], [[d0, 0.0], [d1, 0.0], [d1, ph], [d0, ph]], inn, &body, [0.6, 0.6, 1.0, 1.0]);
                let (ao, bo) = (a + out * 0.05 + Vec3::Y * (ph + 0.08), b + out * 0.05 + Vec3::Y * (ph + 0.08));
                let (aii, bii) = (ai - out * 0.05 + Vec3::Y * (ph + 0.08), bi - out * 0.05 + Vec3::Y * (ph + 0.08));
                k.quad_uv([ao, bo, bii, aii], [[d0, 0.0], [d1, 0.0], [d1, pw], [d0, pw]], Vec3::Y, &cope, [1.0; 4]);
                k.quad_uv([aii, bii, bi + Vec3::Y * ph, ai + Vec3::Y * ph], [[d0, 0.0], [d1, 0.0], [d1, 0.08], [d0, 0.08]], inn, &cope, [1.0; 4]);
            }
            // soffit (the intrados under an arch)
            let (yl0, yl1, yr0, yr1) = (u0 - l0.y, u1 - l1.y, u0 - r0.y, u1 - r1.y);
            let w = l0.distance(r0);
            k.quad_uv([l0 + Vec3::Y * yl0, l1 + Vec3::Y * yl1, r1 + Vec3::Y * yr1, r0 + Vec3::Y * yr0], [[d0, 0.0], [d1, 0.0], [d1, w], [d0, w]], -Vec3::Y, &body, [0.45; 4]);
        }
    }
    // piers at the inner supports, up to the higher springing either side
    for (si, &i) in sup.iter().enumerate() {
        if si == 0 || si + 1 == sup.len() {
            continue;
        }
        let (l, r) = pts(i);
        let c = (l + r) * 0.5;
        let spring = l.y.min(r.y) - depth - rise_of[si - 1].min(rise_of[si]);
        let across = Vec3::new(r.x - l.x, 0.0, r.z - l.z);
        let wid = across.length();
        let ax = across / wid.max(1e-3);
        let along = Vec3::Y.cross(ax).normalize_or(Vec3::Z);
        let top = spring + 0.02;
        let bot = ground(i) - 1.0;
        if top - bot < 0.5 {
            continue;
        }
        let th = if stone { 1.8 } else { 1.2 };
        k.obox(Vec3::new(c.x, (top + bot) * 0.5, c.z), [ax, Vec3::Y, along], Vec3::new(wid * 0.5 - if stone { 0.0 } else { 0.8f32.min(wid * 0.2) }, (top - bot) * 0.5, th * 0.5), &body);
        if stone {
            // pointed cutwaters up- and downstream, up to a little below the springing
            let ct = (top - 0.6).max(bot + 0.5);
            for sd in [-1.0f32, 1.0] {
                let tip = c + ax * sd * (wid * 0.5 + th * 0.9);
                let (p0, p1) = (c + ax * sd * wid * 0.5 + along * th * 0.5, c + ax * sd * wid * 0.5 - along * th * 0.5);
                for (u, v) in [(p0, tip), (tip, p1)] {
                    let nn = (v - u).cross(Vec3::Y).normalize_or(ax);
                    let nn = if nn.dot(ax * sd) < 0.0 { -nn } else { nn };
                    k.quad_uv([Vec3::new(u.x, bot, u.z), Vec3::new(v.x, bot, v.z), Vec3::new(v.x, ct, v.z), Vec3::new(u.x, ct, u.z)], [[0.0, bot], [th, bot], [th, ct], [0.0, ct]], nn, &body, [0.7, 0.7, 1.0, 1.0]);
                }
                k.tri_uv([Vec3::new(p0.x, ct, p0.z), Vec3::new(tip.x, ct, tip.z), Vec3::new(p1.x, ct, p1.z)], [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]], Vec3::Y, &cope);
            }
        }
    }
    // abutments: a solid block under each end, running back into the bank, with the parapets carried over
    // it and wing walls splayed out and stepping down to the ground
    for end in [0usize, n - 1] {
        let (l, r) = pts(end);
        let (lo, ro) = pts(if end == 0 { 1 } else { n - 2 });
        let c = (l + r) * 0.5;
        let co = (lo + ro) * 0.5;
        let back = Vec3::new(c.x - co.x, 0.0, c.z - co.z).normalize_or(Vec3::X);
        let across = Vec3::new(r.x - l.x, 0.0, r.z - l.z);
        let wid = across.length();
        let ax = across / wid.max(1e-3);
        let g = ground(end);
        let len = 5.0f32;
        let top = l.y.min(r.y) - 0.06;
        let bot = g - 2.0;
        if top - bot > 0.4 {
            k.obox(c + back * (len * 0.5 - 0.3) + Vec3::Y * ((top + bot) * 0.5 - c.y), [ax, Vec3::Y, back], Vec3::new(wid * 0.5, (top - bot) * 0.5, len * 0.5), &body);
        }
        for sd in [-1.0f32, 1.0] {
            let e = c + ax * sd * (wid * 0.5 - pw * 0.5) + Vec3::Y * (if sd < 0.0 { l.y } else { r.y } - c.y);
            // parapet over the abutment
            k.obox(e + back * (len * 0.5 - 0.3) + Vec3::Y * (ph * 0.5), [ax, Vec3::Y, back], Vec3::new(pw * 0.5, ph * 0.5, len * 0.5), &body);
            k.obox(e + back * (len * 0.5 - 0.3) + Vec3::Y * (ph + 0.04), [ax, Vec3::Y, back], Vec3::new(pw * 0.5 + 0.05, 0.04, len * 0.5), &cope);
            // wing wall: splayed 30 degrees outward, stepping down towards the bank
            let dir = (back * 0.87 + ax * sd * 0.5).normalize();
            let start = e + back * (len - 0.3);
            let steps = 4;
            let wl = 6.0f32;
            for i in 0..steps {
                let f0 = i as f32 / steps as f32;
                let f1 = (i + 1) as f32 / steps as f32;
                let p = start + dir * (wl * (f0 + f1) * 0.5);
                let wtop = e.y + ph - (e.y + ph - (g + 0.4)) * f1;
                let wbot = g - 1.5;
                if wtop - wbot < 0.2 {
                    break;
                }
                let side = Vec3::Y.cross(dir).normalize_or(ax);
                k.obox(Vec3::new(p.x, (wtop + wbot) * 0.5, p.z), [dir, Vec3::Y, side], Vec3::new(wl / steps as f32 * 0.5 + 0.05, (wtop - wbot) * 0.5, pw * 0.5 + 0.05), &body);
                k.obox(Vec3::new(p.x, wtop + 0.04, p.z), [dir, Vec3::Y, side], Vec3::new(wl / steps as f32 * 0.5 + 0.08, 0.04, pw * 0.5 + 0.1), &cope);
            }
        }
    }
    // close the end arches: a spandrel face down to the ground at each end (the abutment face)
    for end in [0usize, n - 1] {
        let (l, r) = pts(end);
        let (lo, ro) = pts(if end == 0 { 1 } else { n - 2 });
        let c = (l + r) * 0.5;
        let into = Vec3::new((lo + ro).x * 0.5 - c.x, 0.0, (lo + ro).z * 0.5 - c.z).normalize_or(Vec3::X);
        let g = ground(end) - 2.0;
        let q = [Vec3::new(l.x, g, l.z), Vec3::new(r.x, g, r.z), Vec3::new(r.x, r.y - 0.05, r.z), Vec3::new(l.x, l.y - 0.05, l.z)];
        k.quad_uv(q, [[0.0, g], [wid_of(l, r), g], [wid_of(l, r), r.y], [0.0, l.y]], into, &body, [0.7, 0.7, 1.0, 1.0]);
    }
    k.m
}

/// Rebuild a kit mesh from an entity's `data` (`data.kit.b` a building, `data.kit.r` a road).
pub fn from_data(d: &serde_json::Value) -> Option<Mesh> {
    let k = d.get("kit")?;
    // pieces and parts of broken things (src/breakables)
    if k.get("s").is_some() || k.get("c").is_some() || k.get("cut").is_some() || k.get("blown").is_some() {
        return crate::breakables::mesh_from_data(d);
    }
    if let Some(b) = k.get("b") {
        return serde_json::from_value::<KitSpec>(b.clone()).ok().map(|s| building_unit(&s));
    }
    if k.get("p").is_some() {
        // a model of the prop library (props.rs)
        return super::props::from_kit(k);
    }
    if let Some(c) = k.get("car") {
        // a car parked indoors (halls_fill.rs)
        return c.as_str().and_then(crate::vehicle::procedural::models::known).map(crate::vehicle::procedural::models::unit);
    }
    if let Some(o) = k.get("under") {
        return serde_json::from_value(o.clone()).ok().map(|s| super::halls_fill::shade_under(&s));
    }
    if let Some(x) = k.get("x") {
        return serde_json::from_value::<PropSpec>(x.clone()).ok().map(|s| prop_unit(&s));
    }
    if let Some(f) = k.get("f") {
        return serde_json::from_value::<FenceSpec>(f.clone()).ok().map(|s| fence(&s));
    }
    if let Some(y) = k.get("y") {
        return serde_json::from_value::<super::yards::YardSpec>(y.clone()).ok().map(|s| super::yards::yard(&s, k.get("far").is_some()));
    }
    if let Some(w) = k.get("w") {
        return serde_json::from_value::<WallSpec>(w.clone()).ok().map(|s| wall_piece(&s));
    }
    if let Some(g) = k.get("g") {
        return serde_json::from_value::<BridgeSpec>(g.clone()).ok().map(|s| bridge(&s));
    }
    if let Some(m) = k.get("m") {
        // road markings (src/roadnet/draw.rs)
        return serde_json::from_value::<crate::roadnet::draw::MarkSpec>(m.clone()).ok().map(|s| crate::roadnet::draw::mark_mesh(&s));
    }
    if let Some(s) = k.get("sign") {
        return super::signs::from_data(s);
    }
    if let Some(i) = k.get("i") {
        // interiors and furniture (interior.rs)
        return super::interior::from_recipe(i);
    }
    if k.get("o").is_some() || k.get("ground").is_some() {
        // ports, airports and works (sitedraw.rs)
        return super::sitedraw::from_kit(k);
    }
    if let Some(h) = k.get("h") {
        // a stretch of highway
        return serde_json::from_value(h.clone()).ok().map(|s| super::highways::draw::mesh(&s));
    }
    if let Some(h) = k.get("hp") {
        // what stands beside one: rails, posts, signs
        return serde_json::from_value(h.clone()).ok().map(|s| super::highways::pieces::unit(&s));
    }
    if let Some(r) = k.get("r") {
        let region = k.get("region").and_then(|v| v.as_str()).unwrap_or("");
        return serde_json::from_value::<RoadSpec>(r.clone()).ok().map(|s| road(&s, region));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(form: &str, roof: &str, wall: &str) -> KitSpec {
        KitSpec { form: form.into(), category: "residential".into(), building: "house".into(), era: "early_modern".into(), region: "western_europe".into(), tier: "middle".into(), wall: wall.into(), roof_mat: "slate".into(), roof: roof.into(), w: 9.0, d: 7.5, floors: 2, floor_h: 2.9, roof_h: 3.0, plinth: 1.0, roof_color: [0.3, 0.3, 0.33], seed: 7, ..Default::default() }
    }

    #[test]
    fn asphalt_keeps_width_and_texture_phase_across_pieces() {
        let offsets = road_offsets(26.5, 2.0);
        let piece = |start: f32, seed| {
            let rows = [0.0, 160.0].map(|z| offsets.iter().map(|&x| [x, 0.0, z]).collect()).to_vec();
            let spec = RoadSpec { surface: "asphalt".into(), width: 26.5, sidewalk: 2.0, lanes: 6, offsets: offsets.clone(), rows, dist: vec![start, start + 160.0], seed, ..Default::default() };
            road(&spec, "")
        };
        let seam = |start, seed, z| {
            let mesh = piece(start, seed);
            let v = mesh.vertices.iter().find(|v| v.flags & 255 == M_ASPHALT && v.pos[2] == z && v.pos[0] == 11.25).unwrap();
            let layer = ((v.flags >> 20) & 255) | (((v.flags >> 16) & 15) << 8);
            assert_eq!(layer & 15, 6);
            assert_eq!((layer >> 4) as f32 / 8.0, v.uv[1]);
            v.uv
        };
        assert_eq!(seam(0.0, 1, 160.0), seam(160.0, 1, 0.0));
        assert_ne!(seam(0.0, 1, 160.0), seam(0.0, 2, 160.0));
    }

    /// A hedge stays within its line, stands on its ground with its foot below it, has no sharp corners and no more
    /// triangles than a hedge is worth, long field boundaries least of all.
    #[test]
    fn hedges_are_round_and_affordable() {
        for (kind, high, wide) in [("hedge", 2.1, 1.0), ("low_hedge", 0.9, 0.6)] {
            for n in [3usize, 120] {
                let posts: Vec<[f32; 3]> = (0..n).map(|i| [i as f32 * 2.4, i as f32 * 0.1, 0.0]).collect();
                let m = fence(&FenceSpec { kind: kind.into(), posts, seed: 5 });
                let len = (n - 1) as f32 * 2.4;
                for v in &m.vertices {
                    let ground = v.pos[0].clamp(0.0, len) / 2.4 * 0.1;
                    assert!(v.pos.iter().all(|x| x.is_finite()) && v.pos[2].abs() < wide && v.pos[1] - ground < high && v.pos[1] - ground > -1.0, "{kind} {:?}", v.pos);
                }
                let tris = m.indices.len() as f32 / 3.0;
                assert!(tris / len < if n > 100 { 160.0 } else { 700.0 }, "{kind} {len} m: {} triangles a metre", tris / len);
                let far = fence_at(&FenceSpec { kind: kind.into(), posts: (0..n).map(|i| [i as f32 * 2.4, i as f32 * 0.1, 0.0]).collect(), seed: 5 }, true);
                println!("{kind} {len} m: {tris} triangles near, {} far", far.triangles());
                assert!(far.triangles() as f32 * 3.0 < tris, "{kind} {len} m: {} triangles far", far.triangles());
            }
        }
        for kind in ["tree_pit", "tree_pit_staked", "mulch", "mulch_staked"] {
            let m = fence(&FenceSpec { kind: kind.into(), posts: vec![[0.0; 3], [0.75, 0.0, 0.0]], seed: 9 });
            assert!(!m.indices.is_empty() && m.vertices.iter().all(|v| Vec2::new(v.pos[0], v.pos[2]).length() < 1.2), "{kind}");
        }
    }

    /// Halls hold up to forty stalls, squares a dozen.
    #[test]
    fn market_stalls_are_light() {
        for seed in 0..4 {
            let m = prop_m(&PropSpec { kind: "market_stall".into(), era: "medieval".into(), seed }).0;
            let (lo, hi) = m.bounds();
            println!("stall {seed}: {} triangles, {lo} {hi}", m.triangles());
            assert!(m.triangles() < 2500 && lo.y > -0.01 && hi.y < 2.35 && lo.x > -1.45 && hi.x < 1.45);
        }
    }

    #[test]
    fn kit_buildings_are_sane() {
        for (form, roof, wall) in [("", "gable", "brick"), ("", "hip", "render"), ("", "flat", "concrete"), ("", "shed", "siding"), ("", "gable", "timber_frame"), ("", "thatch", "wattle_daub"), ("round", "cone", "mud"), ("church", "gable", "stone"), ("skyscraper", "flat", "glass"), ("castle", "flat", "stone"), ("mosque", "dome", "plaster"), ("stadium", "flat", "concrete"), ("pagoda", "hip", "timber"), ("", "sawtooth", "brick")] {
            let mut s = spec(form, roof, wall);
            if form == "skyscraper" {
                s.floors = 30;
                s.w = 30.0;
                s.d = 30.0;
                s.category = "commercial".into();
            }
            let m = building(&s);
            assert!(m.triangles() > 50, "{form}/{roof}/{wall}: {} triangles", m.triangles());
            assert!(m.vertices.len() < 200_000, "{form}/{roof}: {} vertices", m.vertices.len());
            assert!(m.indices.iter().all(|i| (*i as usize) < m.vertices.len()));
            let (lo, hi) = m.bounds();
            assert!(lo.is_finite() && hi.is_finite());
            assert!(hi.x - lo.x < s.w + 12.0 && hi.z - lo.z < s.d + 12.0, "{form}: {lo} {hi}");
            println!("{form:12} {roof:8} {wall:12} {:6} verts {:6} tris", m.vertices.len(), m.triangles());
        }
    }

    #[test]
    fn kit_key_is_stable_and_shared() {
        let a = spec("", "gable", "brick");
        let mut b = a.clone();
        assert_eq!(a.key(), b.key());
        b.seed = 8;
        assert_ne!(a.key(), b.key());
    }
}

#[cfg(test)]
mod bridge_tests {
    use super::*;
    #[test]
    fn bridge_faces_point_out() {
        let edges: Vec<[[f32; 3]; 2]> = (0..6).map(|i| [[i as f32 * 3.0, 5.0, -3.0], [i as f32 * 3.0, 5.0, 3.0]]).collect();
        let s = BridgeSpec { kind: "stone".into(), edges, ground: vec![0.0; 6], seed: 1, ..Default::default() };
        let m = bridge(&s);
        // side faces of the deck and parapets face away from the road
        let (mut neg, mut pos) = (0, 0);
        for t in m.indices.chunks(3) {
            let p: Vec<Vec3> = t.iter().map(|&i| Vec3::from(m.vertices[i as usize].pos)).collect();
            let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            let c = (p[0] + p[1] + p[2]) / 3.0;
            if n.z.abs() > 0.9 && c.z.abs() > 2.9 {
                if c.z * n.z > 0.0 { neg += 1 } else { pos += 1 }
            }
        }
        assert!(neg > 0 && pos == 0, "side faces: {neg} outward, {pos} inward");
    }
}
