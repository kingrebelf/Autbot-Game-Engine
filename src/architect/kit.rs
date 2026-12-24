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

// Material ids (vertex flags bits 0-7). Below 32 the entity shader keeps its plain look.
pub const M_PLASTER: u32 = 32;
pub const M_BRICK: u32 = 33;
pub const M_STONE: u32 = 34; // coursed ashlar
pub const M_SIDING: u32 = 35; // horizontal lap boards
pub const M_WOOD: u32 = 36; // beams, frames, planks (grain along u)
pub const M_TILE: u32 = 37; // clay roof tiles
pub const M_SLATE: u32 = 38; // slate / asphalt shingles (layer 1 = shingles)
pub const M_THATCH: u32 = 39;
pub const M_METAL: u32 = 40; // standing seam / corrugated (layer 1 = corrugated)
pub const M_GLASS: u32 = 41; // window: reflection and a room behind it
pub const M_CONCRETE: u32 = 42;
pub const M_ASPHALT: u32 = 43; // road surface; layer = markings
pub const M_COBBLE: u32 = 44; // setts / cobbles
pub const M_DIRT: u32 = 45; // dirt / gravel track
pub const M_PAVING: u32 = 46; // stone flags, sidewalks
pub const M_PAINT: u32 = 47; // painted trim, frames, shutters
pub const M_MUD: u32 = 48; // mud brick / adobe / cob
pub const M_ROOFING: u32 = 49; // flat roof membrane with gravel
pub const M_GREEN: u32 = 50; // planted roof
pub const M_SOLAR: u32 = 51;
pub const M_DOOR: u32 = 52; // a panelled door leaf; uv = local metres, layer = width in dm
pub const M_RUBBLE: u32 = 53; // random rubble stone (walls, plinths, old buildings)
pub const M_TIMBER: u32 = 54; // vertical boards (barns, east Asian walls)
pub const M_CURB: u32 = 55; // granite / concrete kerb
pub const M_GRASS: u32 = 56; // verge
pub const M_CROP: u32 = 57; // field rows; layer = crop kind
pub const M_HEDGE: u32 = 58; // clipped hedge, leafy

/// Materials that lie on the ground: the vertex shader biases their depth so they
/// win the depth test against the terrain under them at every distance.
pub fn is_decal(m: u32) -> bool {
    matches!(m, M_ASPHALT | M_COBBLE | M_DIRT | M_PAVING | M_CURB | M_GRASS | M_CROP | crate::roadnet::draw::M_MARK)
}

// ------------------------------------------------------------------ mesh builder

pub struct Kb {
    pub m: Mesh,
    win: u32,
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
        Kb { m: Mesh::default(), win: 1 }
    }
}

impl Kb {
    fn v(&mut self, p: Vec3, n: Vec3, uv: [f32; 2], m: &Mat, ao: f32) -> u32 {
        self.m.vert_ex(p, n, m.col, if m.tint { 1.0 } else { 0.0 }, uv, m.id, ao, m.layer >> 8, m.layer)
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
                // keep "v" vertical where the face is a side face, so wood grain and courses run level
                let uv = if ax[a].y.abs() > ax[b].y.abs() { [[0.0, 0.0], [0.0, ua], [ub, ua], [ub, 0.0]] } else { [[0.0, 0.0], [ua, 0.0], [ua, ub], [0.0, ub]] };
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
        self.win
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

struct R(u64);
impl R {
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32) / ((1u64 << 24) as f32)
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
    fn chance(&mut self, p: f32) -> bool {
        self.f() < p
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[((self.f() * v.len() as f32) as usize).min(v.len() - 1)]
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum WallKind {
    Plaster,
    Brick,
    Stone,
    Rubble,
    Siding,
    Timber,
    HalfTimber,
    Mud,
    Concrete,
    Curtain,
    Metal,
}

/// How a building looks: resolved once from the spec.
struct Style {
    wall: WallKind,
    wall_mat: Mat,
    roof_mat: Mat,
    trim: Mat,
    frame: Mat,
    door: Mat,
    sill: Mat,
    plinth: Mat,
    shutter: Option<Mat>,
    bay: f32,
    win_w: f32,
    win_h: f32,
    sill_h: f32,
    reveal: f32,
    /// 0 none, 1 a cross, 2 small panes (georgian / medieval)
    panes: u32,
    bands: bool,
    cornice: bool,
    quoins: bool,
    lintels: bool,
    overhang: f32,
    chimney: bool,
    shop: bool,
    arched: bool,
    glass_tint: Vec3,
    door_drop: f32,
    /// East Asian timber frame: posts and rails, no braces, paper screens instead of glass
    asian: bool,
    /// near and far future: tall glazing, balconies with glass rails, fins, planted roofs
    future: bool,
    /// a covered front porch with posts and railings (North American houses)
    porch: bool,
    /// the ground falls away a storey or more in front: the base is a lived-in garden level with its
    /// own front door, and the door above opens onto a balcony instead of a long flight of steps
    garden: bool,
}

fn wall_kind(name: &str) -> WallKind {
    match name {
        "brick" | "grey_brick" => WallKind::Brick,
        "stone" | "limestone" | "sandstone" | "marble" | "granite" => WallKind::Stone,
        "rubble" | "fieldstone" => WallKind::Rubble,
        "siding" | "weatherboard" | "clapboard" => WallKind::Siding,
        "timber" | "timber_glass" | "log" | "wood" => WallKind::Timber,
        "timber_frame" => WallKind::HalfTimber,
        "mudbrick" | "mud" | "adobe" | "cob" => WallKind::Mud,
        "concrete" | "concrete_block" | "composite" | "glass_concrete" => WallKind::Concrete,
        "glass" => WallKind::Curtain,
        "metal" | "iron" | "corrugated" => WallKind::Metal,
        _ => WallKind::Plaster, // render, stucco, plaster, stone_render, wattle_daub, wattle, green_facade
    }
}

fn roof_material(name: &str, roof: &str) -> Mat {
    let m = match name {
        "thatch" => M_THATCH,
        "slate" => M_SLATE,
        "asphalt_shingle" | "shingle" => return Mat::new(M_SLATE, [0.32, 0.31, 0.3]).layer(1),
        "corrugated" | "metal" | "composite" => M_METAL,
        "membrane" | "flat" | "bitumen" => M_ROOFING,
        "green" => M_GREEN,
        "solar" => M_SOLAR,
        _ => match roof {
            "thatch" => M_THATCH,
            "flat" | "none" | "pads" => M_ROOFING,
            "green" => M_GREEN,
            _ => M_TILE,
        },
    };
    Mat::new(m, [1.0; 3])
}

fn style(s: &KitSpec) -> Style {
    let mut r = R(s.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let wall = wall_kind(&s.wall);
    let era = s.era.as_str();
    let old = matches!(era, "prehistoric" | "ancient" | "medieval" | "early_modern");
    let modern = matches!(era, "modern" | "near_future" | "far_future");
    let mut roof_mat = roof_material(&s.roof_mat, &s.roof);
    roof_mat.col = srgb(s.roof_color);
    let wall_mat = match wall {
        WallKind::Plaster | WallKind::HalfTimber => Mat::tinted(M_PLASTER),
        WallKind::Brick => Mat::tinted(M_BRICK).layer(if s.wall == "grey_brick" { 1 } else { 0 }),
        WallKind::Stone => Mat::tinted(M_STONE),
        WallKind::Rubble => Mat::tinted(M_RUBBLE),
        WallKind::Siding => Mat::tinted(M_SIDING),
        WallKind::Timber => Mat::tinted(M_TIMBER),
        WallKind::Mud => Mat::tinted(M_MUD),
        WallKind::Concrete => Mat::tinted(M_CONCRETE).layer(if s.wall == "concrete_block" { 1 } else { 0 }),
        WallKind::Curtain => Mat::tinted(M_CONCRETE),
        WallKind::Metal => Mat::tinted(M_METAL).layer(1),
    };
    // painted trim: white or cream for most, dark for modern and industrial
    let trim_col = if modern && r.chance(0.5) { [0.16, 0.16, 0.17] } else if era == "industrial" { r.pick(&[[0.12, 0.2, 0.16], [0.9, 0.9, 0.86], [0.15, 0.15, 0.16]]) } else { r.pick(&[[0.93, 0.92, 0.88], [0.88, 0.85, 0.78], [0.93, 0.92, 0.88]]) };
    let wood = [0.33, 0.24, 0.16];
    let frame = if old && !matches!(wall, WallKind::Brick) { Mat::new(M_WOOD, wood) } else { Mat::new(M_PAINT, trim_col) };
    let door_col = r.pick(&[[0.35, 0.2, 0.12], [0.1, 0.18, 0.3], [0.45, 0.08, 0.08], [0.12, 0.25, 0.15], [0.2, 0.2, 0.22], [0.5, 0.35, 0.2]]);
    let door = Mat::new(M_DOOR, if old { [0.36, 0.25, 0.15] } else { door_col });
    let stone_trim = Mat::new(M_STONE, [0.78, 0.75, 0.68]).layer(2);
    let sill = match wall {
        WallKind::Brick | WallKind::Stone | WallKind::Plaster if !matches!(era, "prehistoric") => stone_trim,
        WallKind::Concrete | WallKind::Curtain => Mat::new(M_METAL, [0.55, 0.56, 0.58]),
        _ => frame,
    };
    let plinth = match wall {
        WallKind::Concrete | WallKind::Curtain | WallKind::Metal => Mat::new(M_CONCRETE, [0.6, 0.6, 0.58]),
        WallKind::Siding | WallKind::Timber if modern => Mat::new(M_CONCRETE, [0.62, 0.61, 0.58]),
        WallKind::Brick => Mat::new(M_BRICK, [0.42, 0.24, 0.18]),
        _ => Mat::new(M_RUBBLE, [0.62, 0.6, 0.55]),
    };
    let shutter = if (matches!(s.region.as_str(), "mediterranean" | "latin_america" | "western_europe") && matches!(wall, WallKind::Plaster | WallKind::Stone) && r.chance(0.55))
        || (s.region == "north_america" && wall == WallKind::Siding && r.chance(0.5))
        || (matches!(s.region.as_str(), "middle_east" | "north_africa" | "south_asia") && !modern && r.chance(0.6))
    {
        Some(Mat::new(M_PAINT, r.pick(&[[0.15, 0.32, 0.22], [0.2, 0.32, 0.45], [0.42, 0.3, 0.2], [0.1, 0.12, 0.14], [0.6, 0.62, 0.55]])).layer(1))
    } else {
        None
    };
    // hot dry lands: small, deep-set windows without glazing bars, plain walls
    let hot = matches!(s.region.as_str(), "middle_east" | "north_africa" | "south_asia") && !modern;
    let asian = s.region == "east_asia" && !modern && !matches!(wall, WallKind::Concrete | WallKind::Curtain | WallKind::Metal);
    if hot && s.roof == "flat" {
        // packed earth and lime on the roof terrace
        roof_mat = Mat::new(M_MUD, [0.7, 0.6, 0.47]);
    }
    let commercial = matches!(s.category.as_str(), "commercial" | "retail") || s.building.contains("shop") || s.building.contains("store");
    let office = (s.category == "commercial" && s.floors >= 3 && modern)
        || (matches!(era, "near_future" | "far_future") && s.floors >= 4 && !matches!(s.category.as_str(), "residential" | "industrial" | "religious"));
    let curtain = wall == WallKind::Curtain || office;
    let shop = commercial && !curtain;
    let future = matches!(era, "near_future" | "far_future");
    let porch = matches!(s.region.as_str(), "north_america" | "oceania")
        && s.category == "residential"
        && matches!(era, "early_modern" | "industrial" | "modern")
        && s.floors <= 3
        && !s.party_wall
        && s.w >= 6.0
        && matches!(wall, WallKind::Siding | WallKind::Brick | WallKind::Plaster | WallKind::Timber | WallKind::Stone)
        && r.chance(0.75);
    let garden = !s.stilts && s.door_drop > 2.4 && s.plinth > 2.4 && !matches!(s.form.as_str(), "round" | "lighthouse" | "windmill" | "mill" | "capsule" | "cylinder_frame" | "tower_round");
    let porch = porch && !garden;
    if asian {
        return Style {
            wall: WallKind::HalfTimber,
            wall_mat: Mat::new(M_PLASTER, r.pick(&[[0.86, 0.84, 0.78], [0.8, 0.76, 0.68], [0.9, 0.88, 0.83]])),
            roof_mat,
            trim: Mat::new(M_WOOD, [0.2, 0.14, 0.1]),
            frame: Mat::new(M_WOOD, [0.24, 0.17, 0.11]),
            door: Mat::new(M_DOOR, [0.3, 0.22, 0.15]),
            sill: Mat::new(M_WOOD, [0.24, 0.17, 0.11]),
            plinth: Mat::new(M_STONE, [0.52, 0.5, 0.47]),
            shutter: None,
            bay: r.range(1.8, 2.2),
            win_w: r.range(1.0, 1.4),
            win_h: (s.floor_h - 1.0).clamp(1.2, 1.7),
            sill_h: 0.75,
            reveal: 0.06,
            panes: 3,
            bands: false,
            cornice: false,
            quoins: false,
            lintels: false,
            overhang: 0.9,
            chimney: false,
            shop,
            arched: false,
            glass_tint: Vec3::new(0.95, 0.92, 0.84),
            door_drop: s.door_drop.clamp(0.0, 4.0),
            asian: true,
            garden,
            future: false,
            porch: false,
        };
    }
    Style {
        wall: if curtain && wall != WallKind::Curtain && office { WallKind::Curtain } else { wall },
        wall_mat,
        roof_mat,
        trim: Mat::new(M_PAINT, trim_col),
        frame,
        door,
        sill,
        plinth,
        shutter,
        bay: if curtain { 1.5 } else if future { r.range(2.3, 2.8) } else if old { r.range(2.6, 3.4) } else { r.range(2.8, 3.6) },
        win_w: if curtain { 1.45 } else if future { r.range(1.6, 2.0) } else if hot { r.range(0.6, 0.8) } else if matches!(era, "prehistoric" | "ancient") { 0.6 } else if old { r.range(0.75, 1.0) } else if modern { r.range(1.1, 1.6) } else { r.range(0.95, 1.15) },
        win_h: if curtain { (s.floor_h - 0.9).max(1.8) } else if future { (s.floor_h - 0.75).max(1.8) } else if hot { r.range(0.9, 1.2) } else if matches!(era, "prehistoric" | "ancient") { 0.8 } else if old { r.range(1.1, 1.4) } else if modern { r.range(1.3, 1.6) } else { r.range(1.5, 1.8).min(s.floor_h - 1.1) },
        sill_h: if curtain { 0.1 } else if future { 0.35 } else if modern { 0.9 } else { 0.85 },
        reveal: match wall {
            WallKind::Stone | WallKind::Rubble | WallKind::Mud => 0.28,
            WallKind::Brick | WallKind::Plaster | WallKind::HalfTimber => 0.16,
            WallKind::Curtain => 0.04,
            _ => 0.08,
        },
        panes: if curtain || modern || hot { 0 } else if matches!(era, "early_modern" | "industrial") { 2 } else if old { 2 } else { 1 },
        bands: matches!(wall, WallKind::Stone | WallKind::Brick | WallKind::Plaster) && s.floors >= 2 && !modern && era != "prehistoric" && !hot,
        cornice: (s.roof == "flat" || s.floors >= 3) && !matches!(era, "prehistoric") && !curtain,
        quoins: matches!(wall, WallKind::Plaster | WallKind::Brick) && matches!(era, "early_modern" | "industrial") && r.chance(0.5),
        lintels: matches!(wall, WallKind::Brick | WallKind::Plaster | WallKind::Stone) && !modern,
        overhang: match s.roof_mat.as_str() {
            "thatch" => 0.6,
            _ if matches!(s.region.as_str(), "east_asia" | "south_asia" | "sub_saharan_africa") => 0.8,
            _ if modern => 0.45,
            _ => 0.35,
        },
        chimney: s.category == "residential" && !matches!(era, "prehistoric" | "far_future" | "near_future") && s.roof != "flat" && r.chance(0.75),
        shop,
        arched: matches!(s.region.as_str(), "middle_east" | "south_asia") || (era == "ancient" && r.chance(0.5)),
        glass_tint: if curtain { Vec3::new(0.55, 0.62, 0.66) } else { Vec3::new(0.9, 0.93, 0.92) },
        door_drop: if porch { 0.0 } else { s.door_drop.clamp(0.0, 4.0) },
        asian: false,
        future,
        porch,
        garden,
    }
}

// ------------------------------------------------------------------ facades

#[derive(Clone, Copy, PartialEq)]
enum Opening {
    Window,
    Door,
    Shop,
    Vent,
}

struct Face {
    /// start corner at y = 0
    o: Vec3,
    /// along the wall (u), unit
    t: Vec3,
    len: f32,
    front: bool,
    blind: bool,
}

impl Face {
    /// outward normal (faces are walked counter-clockwise seen from above)
    fn n(&self) -> Vec3 {
        Vec3::Y.cross(self.t).normalize()
    }
}

/// One wall: openings per floor, the wall surface around them, reveals, frames, glass, sills, lintels.
fn facade(k: &mut Kb, st: &Style, s: &KitSpec, f: &Face, floors: u32, fh: f32, top: f32, r: &mut R) {
    let n = f.n();
    let len = f.len;
    let curtain = st.wall == WallKind::Curtain;
    // bays
    let margin = if curtain { 0.4 } else { (st.bay * 0.35).min(len * 0.2) };
    let nb = if f.blind || len < 2.2 { 0 } else { (((len - 2.0 * margin) / st.bay).round() as i32).max(1) as usize };
    let bw = (len - 2.0 * margin) / nb.max(1) as f32;
    let door_bay = if f.front && nb > 0 { nb / 2 } else { usize::MAX };
    let mut opens: Vec<(f32, f32, f32, f32, Opening)> = vec![];
    for fl in 0..floors {
        let y0 = fl as f32 * fh;
        for b in 0..nb {
            let cu = margin + (b as f32 + 0.5) * bw;
            if fl == 0 && st.shop && f.front && len > 4.0 {
                // a shop front: wide glass the width of the bay, a door in the middle bay
                let w = (bw - 0.5).max(1.0);
                if b == door_bay {
                    opens.push((cu - 0.55, cu + 0.55, y0, y0 + 2.3, Opening::Door));
                    if w > 2.4 {
                        opens.push((cu - w * 0.5, cu - 0.75, y0 + 0.45, y0 + 2.6, Opening::Shop));
                        opens.push((cu + 0.75, cu + w * 0.5, y0 + 0.45, y0 + 2.6, Opening::Shop));
                    }
                } else {
                    opens.push((cu - w * 0.5, cu + w * 0.5, y0 + 0.45, y0 + (fh - 0.6).min(3.0), Opening::Shop));
                }
                continue;
            }
            if fl == 0 && b == door_bay {
                let dw = if s.category == "residential" { 0.95 } else { 1.6 };
                let dh = (2.15f32).min(fh - 0.3).max(1.8);
                opens.push((cu - dw * 0.5, cu + dw * 0.5, y0, y0 + dh, Opening::Door));
                continue;
            }
            let (w, h) = if curtain { (bw - 0.12, fh - 0.75) } else { (st.win_w.min(bw - 0.4), st.win_h.min(fh - st.sill_h - 0.3)) };
            if w < 0.3 || h < 0.3 {
                continue;
            }
            let sill = y0 + if curtain { 0.55 } else { st.sill_h };
            // houses leave a bay blank now and then (a chimney breast, a stair)
            if !curtain && s.category == "residential" && nb > 2 && r.chance(0.08) {
                continue;
            }
            opens.push((cu - w * 0.5, cu + w * 0.5, sill, sill + h, Opening::Window));
        }
    }
    // attic vent on short gable faces is added by the roof
    // the wall surface: tile [0, len] x [0, top] minus the openings
    let mut ys: Vec<f32> = vec![0.0, top];
    for o in &opens {
        ys.push(o.2);
        ys.push(o.3);
    }
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
    ys.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    let ustart = f.o.dot(f.t).abs() * 0.0;
    for w in ys.windows(2) {
        let (y0, y1) = (w[0], w[1]);
        let mid = (y0 + y1) * 0.5;
        let mut cuts: Vec<(f32, f32)> = opens.iter().filter(|o| o.2 <= mid && o.3 >= mid).map(|o| (o.0, o.1)).collect();
        cuts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let mut u = 0.0;
        for (a, b) in cuts.iter().chain(std::iter::once(&(len, len))) {
            if *a > u + 1e-4 {
                k.rect_n(f.o, f.t, Vec3::Y, u, *a, y0, y1, Vec2::new(ustart, 0.0), &st.wall_mat, [ao_at(y0), ao_at(y1)], n);
            }
            u = u.max(*b);
        }
    }
    for (u0, u1, y0, y1, kind) in opens {
        opening(k, st, f, n, u0, u1, y0, y1, kind, r);
    }
}

fn ao_at(y: f32) -> f32 {
    // walls darken a little towards the ground
    0.72 + 0.28 * (y / 1.2).clamp(0.0, 1.0)
}

#[allow(clippy::too_many_arguments)]
fn opening(k: &mut Kb, st: &Style, f: &Face, n: Vec3, u0: f32, u1: f32, y0: f32, y1: f32, kind: Opening, r: &mut R) {
    let t = f.t;
    let rev = if kind == Opening::Shop { st.reveal.min(0.15) } else { st.reveal };
    let at = |u: f32, y: f32, d: f32| f.o + t * u + Vec3::Y * y - n * d;
    let (w, h) = (u1 - u0, y1 - y0);
    // reveals: jambs, head and the bottom (sill board inside)
    let rm = st.wall_mat;
    if st.wall == WallKind::Curtain && kind == Opening::Window {
        // curtain wall: glass with a mullion on one side and a transom on top; the neighbours give the rest
        let id = k.next_window();
        let mut gm = Mat::new(M_GLASS, [1.0; 3]);
        gm.col = st.glass_tint;
        gm.layer = ((w * 10.0).round() as u32).min(255);
        let hu = ((h * 10.0).round()).min(255.0);
        let fx = |x: f32| id as f32 + x * 0.98;
        let gd = rev;
        k.quad_uv([at(u0, y0, gd), at(u1, y0, gd), at(u1, y1, gd), at(u0, y1, gd)], [[fx(0.0), hu], [fx(1.0), hu], [fx(1.0), hu + 0.98], [fx(0.0), hu + 0.98]], n, &gm, [1.0; 4]);
        k.beam(at(u0, y0 - 0.45, 0.0), at(u0, y1 + 0.45, 0.0), n, 0.08, 0.1, &st.frame);
        k.beam(at(u0, y1 + 0.02, 0.0), at(u1, y1 + 0.02, 0.0), n, 0.06, 0.08, &st.frame);
        return;
    }
    k.quad_uv([at(u0, y0, 0.0), at(u0, y0, rev), at(u0, y1, rev), at(u0, y1, 0.0)], [[0.0, y0], [rev, y0], [rev, y1], [0.0, y1]], t, &rm, [0.8, 0.6, 0.6, 0.8]);
    k.quad_uv([at(u1, y0, 0.0), at(u1, y0, rev), at(u1, y1, rev), at(u1, y1, 0.0)], [[0.0, y0], [rev, y0], [rev, y1], [0.0, y1]], -t, &rm, [0.8, 0.6, 0.6, 0.8]);
    k.quad_uv([at(u0, y1, 0.0), at(u1, y1, 0.0), at(u1, y1, rev), at(u0, y1, rev)], [[u0, 0.0], [u1, 0.0], [u1, rev], [u0, rev]], -Vec3::Y, &rm, [0.7, 0.7, 0.5, 0.5]);
    if kind != Opening::Door {
        k.quad_uv([at(u0, y0, 0.0), at(u1, y0, 0.0), at(u1, y0, rev), at(u0, y0, rev)], [[u0, 0.0], [u1, 0.0], [u1, rev], [u0, rev]], Vec3::Y, &st.sill, [1.0, 1.0, 0.8, 0.8]);
    }
    let fw = if kind == Opening::Shop { 0.07 } else { 0.065 }; // frame width
    let fd = 0.07; // frame depth
    match kind {
        Opening::Door => {
            // door leaf in the reveal, a frame round it and a step in front
            let id = k.next_window();
            let _ = id;
            let dm = Mat { layer: ((w * 10.0).round() as u32).min(255), ..st.door };
            let leaf_d = rev - 0.02;
            k.quad_uv([at(u0, y0, leaf_d), at(u1, y0, leaf_d), at(u1, y1, leaf_d), at(u0, y1, leaf_d)], [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], -n * -1.0, &dm, [0.85, 0.85, 1.0, 1.0]);
            k.beam(at(u0 + 0.03, y0, leaf_d - 0.02), at(u0 + 0.03, y1, leaf_d - 0.02), n, 0.06, 0.05, &st.frame);
            k.beam(at(u1 - 0.03, y0, leaf_d - 0.02), at(u1 - 0.03, y1, leaf_d - 0.02), n, 0.06, 0.05, &st.frame);
            k.beam(at(u0, y1 - 0.03, leaf_d - 0.02), at(u1, y1 - 0.03, leaf_d - 0.02), n, 0.06, 0.05, &st.frame);
            if st.garden {
                // a balcony with a railing: the way in is on the garden level below
                let bd = 1.1;
                let bw = w * 0.5 + 0.7;
                let c = (u0 + u1) * 0.5;
                k.obox(at(c, y0 - 0.08, -bd * 0.5), [t, Vec3::Y, n], Vec3::new(bw, 0.08, bd * 0.5), &st.sill);
                let rail = st.trim;
                for (a, b) in [(at(c - bw, y0 + 1.0, -bd + 0.04), at(c + bw, y0 + 1.0, -bd + 0.04)), (at(c - bw, y0 + 1.0, -bd + 0.04), at(c - bw, y0 + 1.0, -0.05)), (at(c + bw, y0 + 1.0, -bd + 0.04), at(c + bw, y0 + 1.0, -0.05))] {
                    k.beam(a, b, Vec3::Y, 0.06, 0.05, &rail);
                }
                let nb = ((bw * 2.0) / 0.12).floor() as usize;
                for i in 0..=nb {
                    let u = c - bw + i as f32 * bw * 2.0 / nb as f32;
                    k.beam(at(u, y0, -bd + 0.04), at(u, y0 + 1.0, -bd + 0.04), -n, 0.025, 0.025, &rail);
                }
            } else {
            // steps down to the ground in front (at least one)
            let rise = 0.17;
            let nsteps = ((st.door_drop + 0.05) / rise).ceil().max(1.0) as usize;
            let drop = (nsteps as f32 * rise).max(st.door_drop);
            for i in 0..nsteps {
                let top = y0 - i as f32 * drop / nsteps as f32 + 0.02;
                let d0 = i as f32 * 0.3;
                let sc = at((u0 + u1) * 0.5, (top + y0 - drop - 0.3) * 0.5, -(d0 + 0.15) - 0.15 * (i == 0) as u32 as f32 * 0.0);
                let sm = if i == 0 { st.sill } else { Mat { layer: st.sill.layer, ..st.plinth } };
                k.obox(sc, [t, Vec3::Y, n], Vec3::new(w * 0.5 + 0.25, (top - (y0 - drop - 0.3)) * 0.5, 0.15), &sm);
            }
            }
            // a fanlight / canopy over front doors of better houses
            if st.lintels {
                let lc = at((u0 + u1) * 0.5, y1 + 0.1, -0.02);
                k.obox(lc, [t, Vec3::Y, n], Vec3::new(w * 0.5 + 0.12, 0.1, 0.05), &st.sill);
            } else if matches!(st.wall, WallKind::Siding | WallKind::Concrete) {
                let lc = at((u0 + u1) * 0.5, y1 + 0.15, -0.45);
                k.obox(lc, [t, Vec3::Y, n], Vec3::new(w * 0.5 + 0.4, 0.05, 0.5), &st.trim);
            }
        }
        Opening::Vent => {
            let gd = rev * 0.6;
            let lm = Mat::new(M_WOOD, [0.3, 0.26, 0.2]);
            let nl = (h / 0.09).floor().max(1.0) as usize;
            for i in 0..nl {
                let y = y0 + (i as f32 + 0.5) * h / nl as f32;
                k.beam(at(u0, y, gd), at(u1, y, gd), (n * 0.7 + Vec3::Y * 0.7).normalize(), 0.1, 0.015, &lm);
            }
            k.quad_uv([at(u0, y0, rev), at(u1, y0, rev), at(u1, y1, rev), at(u0, y1, rev)], [[0.0; 2], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], n, &Mat::new(M_PAINT, [0.03, 0.03, 0.03]), [0.3; 4]);
        }
        Opening::Window | Opening::Shop => {
            let gd = rev - fd * 0.5;
            let id = k.next_window();
            let mut gm = Mat::new(M_GLASS, [1.0; 3]);
            gm.col = st.glass_tint;
            if st.asian && kind == Opening::Window {
                // shoji: translucent paper, not glass
                gm = Mat::new(M_PLASTER, [0.93, 0.91, 0.85]);
            }
            // the interior kind rides in the colour: blue = 1 for a shop
            if kind == Opening::Shop {
                gm.col.z = 0.0;
            }
            if !(st.asian && kind == Opening::Window) { gm.layer = ((w * 10.0).round() as u32).min(255); }
            let hu = ((h * 10.0).round()).min(255.0);
            let fx = |x: f32| id as f32 + x * 0.98;
            k.quad_uv([at(u0, y0, gd), at(u1, y0, gd), at(u1, y1, gd), at(u0, y1, gd)], [[fx(0.0), hu], [fx(1.0), hu], [fx(1.0), hu + 0.98], [fx(0.0), hu + 0.98]], n, &gm, [1.0; 4]);
            // frame
            let fr = st.frame;
            let fdep = gd - fd * 0.5;
            k.beam(at(u0 + fw * 0.5, y0, fdep), at(u0 + fw * 0.5, y1, fdep), n, fw, fd, &fr);
            k.beam(at(u1 - fw * 0.5, y0, fdep), at(u1 - fw * 0.5, y1, fdep), n, fw, fd, &fr);
            k.beam(at(u0, y1 - fw * 0.5, fdep), at(u1, y1 - fw * 0.5, fdep), n, fw, fd, &fr);
            k.beam(at(u0, y0 + fw * 0.5, fdep), at(u1, y0 + fw * 0.5, fdep), n, fw, fd, &fr);
            // glazing bars
            let bar = fw * 0.55;
            let (cols, rows) = match (kind, st.panes) {
                (Opening::Shop, _) => (((w / 1.6).round() as i32).max(1), 1),
                (_, 2) => (((w / 0.35).round() as i32).clamp(2, 4), ((h / 0.4).round() as i32).clamp(2, 5)),
                (_, 3) => (((w / 0.3).round() as i32).max(2), ((h / 0.3).round() as i32).max(2)),
                (_, 1) => (if w > 0.9 { 2 } else { 1 }, if h > 1.2 { 2 } else { 1 }),
                _ => (if w > 1.8 { 2 } else { 1 }, 1),
            };
            for c in 1..cols {
                let u = u0 + w * c as f32 / cols as f32;
                k.beam(at(u, y0, fdep + 0.005), at(u, y1, fdep + 0.005), n, bar, fd * 0.7, &fr);
            }
            for rr in 1..rows {
                // sash windows: the meeting rail sits a little above the middle
                let y = y0 + h * rr as f32 / rows as f32;
                k.beam(at(u0, y, fdep + 0.005), at(u1, y, fdep + 0.005), n, bar, fd * 0.7, &fr);
            }
            if kind == Opening::Window && st.wall != WallKind::Curtain {
                // a projecting sill and a lintel above
                if !matches!(st.wall, WallKind::Siding | WallKind::Timber | WallKind::Metal) || true {
                    let sc = at((u0 + u1) * 0.5, y0 - 0.04, -0.04);
                    k.obox(sc, [t, Vec3::Y, n], Vec3::new(w * 0.5 + 0.07, 0.04, rev * 0.5 + 0.05), &st.sill);
                }
                if st.lintels {
                    let lc = at((u0 + u1) * 0.5, y1 + 0.11, -0.012);
                    let lm = if st.wall == WallKind::Brick && !r.chance(0.3) { Mat { layer: 3, ..st.wall_mat } } else { st.sill };
                    k.obox(lc, [t, Vec3::Y, n], Vec3::new(w * 0.5 + 0.1, 0.11, 0.025), &lm);
                } else if matches!(st.wall, WallKind::Siding) {
                    // casing boards
                    for (a, b) in [(u0 - 0.06, u0), (u1, u1 + 0.06)] {
                        let c = at((a + b) * 0.5, (y0 + y1) * 0.5, -0.015);
                        k.obox(c, [t, Vec3::Y, n], Vec3::new(0.05, h * 0.5 + 0.06, 0.02), &st.trim);
                    }
                    let c = at((u0 + u1) * 0.5, y1 + 0.07, -0.015);
                    k.obox(c, [t, Vec3::Y, n], Vec3::new(w * 0.5 + 0.11, 0.07, 0.025), &st.trim);
                }
                if let Some(sh) = st.shutter {
                    // open shutters, one each side
                    for (a, side) in [(u0, -1.0f32), (u1, 1.0)] {
                        let c = at(a + side * (w * 0.25 + 0.03), (y0 + y1) * 0.5, -0.04);
                        k.obox(c, [t, Vec3::Y, n], Vec3::new(w * 0.25, h * 0.5, 0.02), &sh);
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ blocks and roofs

/// One rectangular block of a building: footprint, floors, roof.
struct Block {
    x0: f32,
    x1: f32,
    z0: f32,
    z1: f32,
    y0: f32,
    floors: u32,
    fh: f32,
    roof: String,
    roof_h: f32,
    front: bool,
}

/// Thin panels all round a block at distance `out` (glass balcony rails).
fn rail_ring(k: &mut Kb, b: &Block, y0: f32, y1: f32, out: f32, m: &Mat) {
    let (x0, x1, z0, z1) = (b.x0 - out, b.x1 + out, b.z0 - out, b.z1 + out);
    let (cy, hy) = ((y0 + y1) * 0.5, (y1 - y0) * 0.5);
    k.obox(Vec3::new((x0 + x1) * 0.5, cy, z0), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new((x1 - x0) * 0.5, hy, 0.012), m);
    k.obox(Vec3::new((x0 + x1) * 0.5, cy, z1), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new((x1 - x0) * 0.5, hy, 0.012), m);
    k.obox(Vec3::new(x0, cy, (z0 + z1) * 0.5), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(0.012, hy, (z1 - z0) * 0.5), m);
    k.obox(Vec3::new(x1, cy, (z0 + z1) * 0.5), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(0.012, hy, (z1 - z0) * 0.5), m);
}

/// A covered front porch: board deck on a lattice skirt, turned posts, a railing with balusters, a shed roof
/// and steps down to the ground in front of the door.
fn porch(k: &mut Kb, st: &Style, s: &KitSpec, f: &Face, b: &Block) {
    let n = f.n();
    let t = f.t;
    let len = f.len;
    // the door is in the middle bay of the front (see facade)
    let margin = (st.bay * 0.35).min(len * 0.2);
    let nb = (((len - 2.0 * margin) / st.bay).round() as i32).max(1) as usize;
    let bw = (len - 2.0 * margin) / nb as f32;
    let door_u = margin + ((nb / 2) as f32 + 0.5) * bw;
    let (u0, u1) = if len < 13.0 { (0.15, len - 0.15) } else { ((door_u - 3.2).max(0.15), (door_u + 3.2).min(len - 0.15)) };
    let depth = 2.4f32;
    let at = |u: f32, d: f32, y: f32| f.o + t * u + n * d + Vec3::Y * (y + b.y0);
    let ground = -s.door_drop.max(0.2);
    let deck_y = -0.03;
    let boards = Mat::new(M_WOOD, [0.46, 0.44, 0.41]);
    let trim = st.trim;
    let post_col = Mat::new(M_PAINT, [0.92, 0.91, 0.88]);
    // deck and its fascia
    let c = at((u0 + u1) * 0.5, depth * 0.5, deck_y - 0.1);
    k.obox(c, [t, Vec3::Y, n], Vec3::new((u1 - u0) * 0.5, 0.1, depth * 0.5), &boards);
    // lattice skirt under the deck, down to the ground
    if deck_y - 0.2 - ground > 0.05 {
        let sk = Mat::new(M_PAINT, [0.85, 0.84, 0.8]).layer(1);
        let hy = (deck_y - 0.2 - ground + 0.1) * 0.5;
        let cy = deck_y - 0.2 - hy;
        k.obox(at((u0 + u1) * 0.5, depth - 0.05, cy), [t, Vec3::Y, n], Vec3::new((u1 - u0) * 0.5, hy, 0.03), &sk);
        for u in [u0 + 0.03, u1 - 0.03] {
            k.obox(at(u, depth * 0.5, cy), [t, Vec3::Y, n], Vec3::new(0.03, hy, depth * 0.5), &sk);
        }
    }
    // posts
    let ph = 2.55f32;
    let np = (((u1 - u0) / 2.6).ceil() as usize).max(1);
    let posts: Vec<f32> = (0..=np).map(|i| u0 + 0.1 + (u1 - u0 - 0.2) * i as f32 / np as f32).collect();
    for &u in &posts {
        k.obox(at(u, depth - 0.15, ph * 0.5), [t, Vec3::Y, n], Vec3::new(0.075, ph * 0.5, 0.075), &post_col);
        k.obox(at(u, depth - 0.15, 0.08), [t, Vec3::Y, n], Vec3::new(0.11, 0.08, 0.11), &post_col);
    }
    // beam and the shed roof
    k.obox(at((u0 + u1) * 0.5, depth - 0.15, ph + 0.1), [t, Vec3::Y, n], Vec3::new((u1 - u0) * 0.5, 0.1, 0.1), &trim);
    let (ry0, ry1) = (ph + 0.55, ph + 0.22);
    let (ra, rb) = (at(u0 - 0.2, 0.0, ry0), at(u1 + 0.2, 0.0, ry0));
    let (rc, rd) = (at(u1 + 0.2, depth + 0.3, ry1), at(u0 - 0.2, depth + 0.3, ry1));
    roof_plane(k, ra, rb, rc, rd, 0.1, &st.roof_mat, &Mat::new(M_WOOD, [0.75, 0.74, 0.7]), &trim);
    // railing between the posts, open in front of the door
    let rail = post_col;
    for w in posts.windows(2) {
        let (a, bb) = (w[0], w[1]);
        if door_u > a && door_u < bb {
            continue;
        }
        k.obox(at((a + bb) * 0.5, depth - 0.15, 0.92), [t, Vec3::Y, n], Vec3::new((bb - a) * 0.5 - 0.075, 0.035, 0.05), &rail);
        k.obox(at((a + bb) * 0.5, depth - 0.15, 0.14), [t, Vec3::Y, n], Vec3::new((bb - a) * 0.5 - 0.075, 0.03, 0.045), &rail);
        let nbal = ((bb - a) / 0.14).floor() as usize;
        for j in 1..nbal {
            let u = a + (bb - a) * j as f32 / nbal as f32;
            k.obox(at(u, depth - 0.15, 0.53), [t, Vec3::Y, n], Vec3::new(0.018, 0.37, 0.018), &rail);
        }
    }
    // steps down to the ground in front of the door
    let rise = 0.17f32;
    let nsteps = ((deck_y - ground) / rise).ceil().max(1.0) as usize;
    for i in 0..nsteps {
        let top = deck_y - (i + 1) as f32 * (deck_y - ground) / nsteps as f32 + 0.0;
        let d0 = depth + i as f32 * 0.28;
        let hy = (top - ground + 0.3) * 0.5;
        k.obox(at(door_u, d0 + 0.14, top - hy), [t, Vec3::Y, n], Vec3::new(0.75, hy, 0.14), &boards);
    }
}

/// The front of a garden level: where the ground falls a storey or more in front of the house, the base is
/// faced like the walls above, with its own front door at the ground and windows either side, as hillside
/// houses are built (a bare concrete base with a long stair up to the door reads as a house on a post).
fn garden_level(k: &mut Kb, st: &Style, s: &KitSpec, f: &Face) {
    let n = f.n();
    let drop = s.door_drop.min(s.plinth);
    let y0 = -drop;
    let out = 0.08;
    let at = |u: f32, y: f32, d: f32| f.o + f.t * u + Vec3::Y * y - n * d;
    // the wall, over the plinth
    k.rect_n(f.o + n * out, f.t, Vec3::Y, 0.0, f.len, y0 - 0.3, 0.0, Vec2::ZERO, &st.wall_mat, [0.6, 1.0], n);
    let c = f.len * 0.5;
    // door: leaf, frame, step
    let (dw, dh) = (1.0f32, 2.1f32.min(drop - 0.15));
    let dm = Mat { layer: ((dw * 10.0).round() as u32).min(255), ..st.door };
    k.quad_uv([at(c - dw * 0.5, y0, -out - 0.01), at(c + dw * 0.5, y0, -out - 0.01), at(c + dw * 0.5, y0 + dh, -out - 0.01), at(c - dw * 0.5, y0 + dh, -out - 0.01)], [[0.0, 0.0], [dw, 0.0], [dw, dh], [0.0, dh]], n, &dm, [0.85, 0.85, 1.0, 1.0]);
    for (a, b) in [(at(c - dw * 0.5 - 0.04, y0, -out - 0.03), at(c - dw * 0.5 - 0.04, y0 + dh + 0.04, -out - 0.03)), (at(c + dw * 0.5 + 0.04, y0, -out - 0.03), at(c + dw * 0.5 + 0.04, y0 + dh + 0.04, -out - 0.03)), (at(c - dw * 0.5 - 0.08, y0 + dh + 0.04, -out - 0.03), at(c + dw * 0.5 + 0.08, y0 + dh + 0.04, -out - 0.03))] {
        k.beam(a, b, n, 0.08, 0.05, &st.frame);
    }
    k.obox(at(c, y0 - 0.12, -out - 0.3), [f.t, Vec3::Y, n], Vec3::new(dw * 0.5 + 0.3, 0.15, 0.3), &st.sill);
    // windows either side
    let (wh, sill) = (1.5f32.min(drop - 1.4), 0.9f32);
    if wh > 0.5 && f.len > 6.0 {
        let mut gm = Mat::new(M_GLASS, [1.0; 3]);
        gm.col = st.glass_tint;
        let ww = st.win_w.min(1.4);
        gm.layer = ((ww * 10.0).round() as u32).min(255);
        for u in [f.len * 0.2, f.len * 0.8] {
            if (u - c).abs() < dw * 0.5 + ww * 0.5 + 0.5 {
                continue;
            }
            let (a0, a1, b0, b1) = (u - ww * 0.5, u + ww * 0.5, y0 + sill, y0 + sill + wh);
            k.quad_uv([at(a0, b0, -out - 0.01), at(a1, b0, -out - 0.01), at(a1, b1, -out - 0.01), at(a0, b1, -out - 0.01)], [[0.0, 0.0], [ww, 0.0], [ww, wh], [0.0, wh]], n, &gm, [1.0; 4]);
            for (p, q) in [(at(a0, b0, -out - 0.03), at(a0, b1, -out - 0.03)), (at(a1, b0, -out - 0.03), at(a1, b1, -out - 0.03)), (at(a0, b1, -out - 0.03), at(a1, b1, -out - 0.03))] {
                k.beam(p, q, n, 0.07, 0.05, &st.frame);
            }
            k.obox(at(u, b0 - 0.04, -out - 0.06), [f.t, Vec3::Y, n], Vec3::new(ww * 0.5 + 0.06, 0.04, 0.06), &st.sill);
        }
    }
}

fn block(k: &mut Kb, st: &Style, s: &KitSpec, b: &Block, r: &mut R) {
    let top = b.y0 + b.floors as f32 * b.fh;
    let (w, d) = (b.x1 - b.x0, b.z1 - b.z0);
    let faces = [
        Face { o: Vec3::new(b.x0, b.y0, b.z0), t: Vec3::X, len: w, front: b.front, blind: false },
        Face { o: Vec3::new(b.x1, b.y0, b.z0), t: Vec3::Z, len: d, front: false, blind: s.party_wall },
        Face { o: Vec3::new(b.x1, b.y0, b.z1), t: -Vec3::X, len: w, front: false, blind: false },
        Face { o: Vec3::new(b.x0, b.y0, b.z1), t: -Vec3::Z, len: d, front: false, blind: s.party_wall },
    ];
    for f in &faces {
        facade(k, st, s, f, b.floors, b.fh, top - b.y0, r);
    }
    let corners = [Vec3::new(b.x0, 0.0, b.z0), Vec3::new(b.x1, 0.0, b.z0), Vec3::new(b.x1, 0.0, b.z1), Vec3::new(b.x0, 0.0, b.z1)];
    // floor bands and a cornice
    if st.bands {
        for fl in 1..b.floors {
            let y = b.y0 + fl as f32 * b.fh;
            band(k, b, y - 0.1, y + 0.08, 0.035, &st.sill);
        }
    }
    if st.cornice {
        band(k, b, top - 0.35, top - 0.1, 0.06, &st.sill);
        band(k, b, top - 0.1, top + 0.05, 0.14, &st.sill);
    }
    // the future: slab balconies with glass rails on flats, vertical fins on glass towers
    if st.future && b.floors >= 3 && st.wall != WallKind::Curtain && s.category == "residential" {
        let slab = Mat::new(M_CONCRETE, [0.86, 0.86, 0.84]);
        // solid balcony fronts (the engine draws no see-through glass on entities)
        let glass = Mat::new(M_CONCRETE, [0.9, 0.9, 0.88]);
        let deep = 1.2;
        for fl in 1..b.floors {
            let y = b.y0 + fl as f32 * b.fh;
            band(k, b, y - 0.1, y + 0.12, deep, &slab);
            rail_ring(k, b, y + 0.12, y + 1.0, deep - 0.06, &glass);
            band(k, b, y + 1.02, y + 1.08, deep - 0.02, &Mat::new(M_METAL, [0.7, 0.71, 0.72]));
        }
    }
    if st.future && st.wall == WallKind::Curtain {
        let fin = Mat::new(M_METAL, [0.82, 0.83, 0.84]);
        for f in &faces {
            let n = f.n();
            let cnt = (f.len / 3.0).floor() as usize;
            for i in 1..cnt {
                let u = f.len * i as f32 / cnt as f32;
                let c = f.o + f.t * u + n * 0.25 + Vec3::Y * ((top - b.y0) * 0.5);
                k.obox(c, [f.t, Vec3::Y, n], Vec3::new(0.06, (top - b.y0) * 0.5, 0.25), &fin);
            }
        }
    }
    if st.porch && b.front && b.y0.abs() < 0.01 {
        porch(k, st, s, &faces[0], b);
    }
    if st.garden && b.front && b.y0.abs() < 0.01 {
        garden_level(k, st, s, &faces[0]);
    }
    // quoins: alternating stones up each corner
    if st.quoins {
        let qm = st.sill;
        for (i, c) in corners.iter().enumerate() {
            let a = (corners[(i + 1) % 4] - *c).normalize();
            let bdir = (corners[(i + 3) % 4] - *c).normalize();
            let mut y = b.y0;
            let mut alt = false;
            while y + 0.3 < top - 0.2 {
                let (la, lb) = if alt { (0.45, 0.25) } else { (0.25, 0.45) };
                let lo = *c + Vec3::Y * y;
                k.obox(lo + a * la * 0.5 - bdir * 0.01 + Vec3::Y * 0.14, [a, Vec3::Y, -bdir], Vec3::new(la * 0.5, 0.13, 0.02), &qm);
                k.obox(lo + bdir * lb * 0.5 - a * 0.01 + Vec3::Y * 0.14, [bdir, Vec3::Y, -a], Vec3::new(lb * 0.5, 0.13, 0.02), &qm);
                y += 0.3;
                alt = !alt;
            }
        }
    }
    // half-timbering: posts, rails and braces in dark oak over the plaster
    if st.wall == WallKind::HalfTimber {
        let oak = Mat::new(M_WOOD, [0.22, 0.15, 0.1]);
        for f in &faces {
            let n = f.n();
            let p = |u: f32, y: f32| f.o + f.t * u + Vec3::Y * y + n * 0.03;
            let posts = ((f.len / 1.6).round() as usize).max(2);
            for fl in 0..b.floors {
                let y0 = b.y0 + fl as f32 * b.fh;
                let y1 = y0 + b.fh;
                k.beam(p(0.0, y0 + 0.1), p(f.len, y0 + 0.1), n, 0.2, 0.08, &oak);
                k.beam(p(0.0, y1 - 0.1), p(f.len, y1 - 0.1), n, 0.2, 0.08, &oak);
                for i in 0..=posts {
                    let u = (i as f32 / posts as f32 * f.len).clamp(0.1, f.len - 0.1);
                    k.beam(p(u, y0 + 0.2), p(u, y1 - 0.2), n, 0.18, 0.08, &oak);
                }
                // braces from the corner posts
                if f.len > 3.0 && !st.asian {
                    k.beam(p(0.15, y0 + 0.25), p(1.2, y1 - 0.25), n, 0.15, 0.07, &oak);
                    k.beam(p(f.len - 0.15, y0 + 0.25), p(f.len - 1.2, y1 - 0.25), n, 0.15, 0.07, &oak);
                }
            }
        }
    }
    // corner boards on timber siding
    if matches!(st.wall, WallKind::Siding) {
        for (i, c) in corners.iter().enumerate() {
            let a = (corners[(i + 1) % 4] - *c).normalize();
            let bb = (corners[(i + 3) % 4] - *c).normalize();
            let dir = (-(a + bb)).normalize();
            let cc = *c + dir * 0.03 + Vec3::Y * (b.y0 + top) * 0.5;
            k.obox(cc, [a, Vec3::Y, bb], Vec3::new(0.08, (top - b.y0) * 0.5, 0.08), &st.trim);
        }
    }
    roof(k, st, s, b, top, r);
}

fn band(k: &mut Kb, b: &Block, y0: f32, y1: f32, out: f32, m: &Mat) {
    let (x0, x1, z0, z1) = (b.x0 - out, b.x1 + out, b.z0 - out, b.z1 + out);
    let c = Vec3::new((x0 + x1) * 0.5, (y0 + y1) * 0.5, (z0 + z1) * 0.5);
    let h = Vec3::new((x1 - x0) * 0.5, (y1 - y0) * 0.5, (z1 - z0) * 0.5);
    // a hollow ring: four slabs (no top / bottom over the whole footprint)
    k.obox(Vec3::new(c.x, c.y, z0 + out * 0.5), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(h.x, h.y, out * 0.5), m);
    k.obox(Vec3::new(c.x, c.y, z1 - out * 0.5), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(h.x, h.y, out * 0.5), m);
    k.obox(Vec3::new(x0 + out * 0.5, c.y, c.z), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(out * 0.5, h.y, h.z - out), m);
    k.obox(Vec3::new(x1 - out * 0.5, c.y, c.z), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(out * 0.5, h.y, h.z - out), m);
}

/// A sloping slab with thickness: `a`-`b` is the lower (eave) edge, `c`-`d` the upper edge.
#[allow(clippy::too_many_arguments)]
fn roof_plane(k: &mut Kb, a: Vec3, b: Vec3, c: Vec3, d: Vec3, th: f32, top: &Mat, under: &Mat, edge: &Mat) {
    let n = (b - a).cross(d - a).normalize();
    let n = if n.y < 0.0 { -n } else { n };
    let along = (b - a).normalize();
    let up = n.cross(along).normalize();
    let up = if up.y < 0.0 { -up } else { up };
    let uvp = |p: Vec3| [(p - a).dot(along), (p - a).dot(up)];
    k.quad_uv([a, b, c, d], [uvp(a), uvp(b), uvp(c), uvp(d)], n, top, [0.95, 0.95, 1.0, 1.0]);
    let o = -n * th;
    k.quad_uv([a + o, b + o, c + o, d + o], [uvp(a), uvp(b), uvp(c), uvp(d)], -n, under, [0.55, 0.55, 0.4, 0.4]);
    // fascia along the eave and the verges
    let fl = (b - a).length();
    k.quad_uv([a, b, b + o, a + o], [[0.0, 0.0], [fl, 0.0], [fl, th], [0.0, th]], (-up + n * 0.0).normalize(), edge, [1.0; 4]);
    let sl = (d - a).length();
    k.quad_uv([a, d, d + o, a + o], [[0.0, 0.0], [sl, 0.0], [sl, th], [0.0, th]], -along, edge, [1.0; 4]);
    k.quad_uv([b, c, c + o, b + o], [[0.0, 0.0], [sl, 0.0], [sl, th], [0.0, th]], along, edge, [1.0; 4]);
}

fn roof(k: &mut Kb, st: &Style, s: &KitSpec, b: &Block, top: f32, r: &mut R) {
    let (w, d) = (b.x1 - b.x0, b.z1 - b.z0);
    let cx = (b.x0 + b.x1) * 0.5;
    let cz = (b.z0 + b.z1) * 0.5;
    let rm = st.roof_mat;
    let fascia = if matches!(rm.id, M_THATCH) { rm } else { st.trim };
    let soffit = Mat::new(M_WOOD, [0.42, 0.34, 0.25]);
    let thatch = rm.id == M_THATCH;
    let th = if thatch { 0.45 } else { 0.12 };
    let o = if s.party_wall { 0.05 } else { st.overhang };
    let kind = b.roof.as_str();
    match kind {
        "flat" | "none" | "pads" | "green" | "" => {
            // roof deck, parapet with coping
            let par = if s.category == "residential" && s.floors <= 2 { 0.35 } else { 0.9 };
            let green = kind == "green" || (st.future && s.seed % 3 != 0 && rm.id != M_SOLAR);
            let deck = if green { Mat::new(M_GREEN, [0.3, 0.45, 0.22]) } else if rm.id == M_SOLAR { Mat::new(M_ROOFING, [0.55, 0.54, 0.52]) } else { Mat::new(M_ROOFING, [0.5, 0.49, 0.46]) };
            k.rect(Vec3::new(b.x0, top + 0.02, b.z1), Vec3::X, Vec3::Z * -1.0, 0.0, w, 0.0, d, Vec2::ZERO, &deck, [0.8, 0.8]);
            let pt = 0.25;
            let wall = st.wall_mat;
            let pm = if st.wall == WallKind::Curtain { Mat::new(M_CONCRETE, [0.7, 0.7, 0.68]) } else { wall };
            // outside faces continue the wall, inside faces, coping on top
            for (o0, t, len) in [(Vec3::new(b.x0, top, b.z0), Vec3::X, w), (Vec3::new(b.x1, top, b.z0), Vec3::Z, d), (Vec3::new(b.x1, top, b.z1), -Vec3::X, w), (Vec3::new(b.x0, top, b.z1), -Vec3::Z, d)] {
                let n = Vec3::Y.cross(t);
                k.rect_n(o0, t, Vec3::Y, 0.0, len, 0.0, par, Vec2::new(0.0, top), &pm, [1.0, 1.0], n);
                k.rect_n(o0 - n * pt, t, Vec3::Y, pt, len - pt, 0.0, par, Vec2::new(0.0, top), &pm, [0.6, 1.0], -n);
                let cc = o0 + t * len * 0.5 - n * (pt * 0.5 - 0.03) + Vec3::Y * (par + 0.04);
                k.obox(cc, [t, Vec3::Y, n], Vec3::new(len * 0.5 + 0.03, 0.05, pt * 0.5 + 0.04), &st.sill);
            }
            if rm.id == M_SOLAR {
                solar_rows(k, b, top + 0.05, w, d);
            }
            // rooftop plant on bigger buildings, a water tank on some
            if s.floors >= 3 || s.category != "residential" {
                let n = ((w * d) / 250.0).ceil().clamp(1.0, 4.0) as usize;
                let mm = Mat::new(M_METAL, [0.62, 0.63, 0.64]);
                for _ in 0..n {
                    let (bw, bd, bh) = (r.range(1.2, 3.0), r.range(1.0, 2.5), r.range(0.8, 1.8));
                    let x = r.range(b.x0 + 1.0 + bw * 0.5, (b.x1 - 1.0 - bw * 0.5).max(b.x0 + 1.0 + bw * 0.5));
                    let z = r.range(b.z0 + 1.0 + bd * 0.5, (b.z1 - 1.0 - bd * 0.5).max(b.z0 + 1.0 + bd * 0.5));
                    k.aabb(Vec3::new(x - bw * 0.5, top, z - bd * 0.5), Vec3::new(x + bw * 0.5, top + bh, z + bd * 0.5), &mm);
                }
            }
        }
        "cone" | "spire" | "round" => {
            let rr = w.min(d) * 0.5 + o;
            let h = b.roof_h.max(w.min(d) * 0.6);
            k.cone(Vec3::new(cx, 0.0, cz), rr * std::f32::consts::SQRT_2.min(1.0 / (std::f32::consts::PI / 4.0).cos()), top - o * 0.5, top + h, 4, &rm, std::f32::consts::FRAC_PI_4);
        }
        "hip" | "pagoda" | "dome" | "vault" | "curved" if kind == "hip" || kind == "pagoda" => {
            hip_roof(k, st, b, top, o, th, &rm, &soffit, &fascia, kind == "pagoda" || s.region == "east_asia");
        }
        "shed" => {
            let rise = b.roof_h.max(0.8).min(w.min(d) * 0.4);
            let (x0, x1, z0, z1) = (b.x0 - o, b.x1 + o, b.z0 - o, b.z1 + o);
            let slope = rise / (d);
            // high at the back
            let a = Vec3::new(x0, top - o * slope, z0);
            let bb = Vec3::new(x1, top - o * slope, z0);
            let c = Vec3::new(x1, top + rise + o * slope, z1);
            let dd = Vec3::new(x0, top + rise + o * slope, z1);
            roof_plane(k, a, bb, c, dd, th, &rm, &soffit, &fascia);
            // side walls up to the slope
            for (x, t) in [(b.x0, Vec3::Z), (b.x1, -Vec3::Z)] {
                let zz = if t.z > 0.0 { (b.z0, b.z1) } else { (b.z1, b.z0) };
                let ya = top + (zz.0 - b.z0) * slope;
                let yb = top + (zz.1 - b.z0) * slope;
                let p = [Vec3::new(x, top, zz.0), Vec3::new(x, top, zz.1), Vec3::new(x, yb, zz.1), Vec3::new(x, ya, zz.0)];
                let n = if x < cx { -Vec3::X } else { Vec3::X };
                k.quad_uv(p, [[0.0, top], [d, top], [d, yb], [0.0, ya]], n, &st.wall_mat, [1.0; 4]);
            }
            k.rect_n(Vec3::new(b.x1, top, b.z1), -Vec3::X, Vec3::Y, 0.0, w, 0.0, rise, Vec2::new(0.0, top), &st.wall_mat, [1.0, 1.0], Vec3::Z);
            if rm.id == M_SOLAR {
                // the slab itself is the panel field
            }
        }
        "sawtooth" => {
            let n = (w / 6.0).ceil().max(1.0) as usize;
            let sw = w / n as f32;
            let rise = 2.5f32.min(b.roof_h.max(1.5));
            for i in 0..n {
                let xa = b.x0 + i as f32 * sw;
                let xb = xa + sw;
                // sloped back, glazed vertical north light
                let a = Vec3::new(xa, top, b.z0 - 0.2);
                let bb = Vec3::new(xa, top, b.z1 + 0.2);
                let c = Vec3::new(xb, top + rise, b.z1 + 0.2);
                let dd = Vec3::new(xb, top + rise, b.z0 - 0.2);
                roof_plane(k, a, bb, c, dd, 0.1, &rm, &soffit, &st.trim);
                let mut gm = Mat::new(M_GLASS, [0.6, 0.66, 0.7]);
                gm.layer = 255;
                k.quad_uv([Vec3::new(xb, top, b.z0), Vec3::new(xb, top, b.z1), Vec3::new(xb, top + rise - 0.1, b.z1), Vec3::new(xb, top + rise - 0.1, b.z0)], [[0.0, 20.0], [0.98, 20.0], [0.98, 20.98], [0.0, 20.98]], Vec3::X, &gm, [1.0; 4]);
                for (z, nn) in [(b.z0, -Vec3::Z), (b.z1, Vec3::Z)] {
                    k.tri_uv([Vec3::new(xa, top, z), Vec3::new(xb, top, z), Vec3::new(xb, top + rise, z)], [[0.0, top], [sw, top], [sw, top + rise]], nn, &st.wall_mat);
                }
            }
        }
        _ => {
            // gable (also thatch, the default)
            gable_roof(k, st, s, b, top, o, th, &rm, &soffit, &fascia, r);
        }
    }
    // a chimney through the roof
    if st.chimney && !matches!(kind, "flat" | "none" | "green" | "pads" | "") && w > 4.0 && d > 4.0 {
        let span = w.min(d);
        let ridge = top + b.roof_h.max(span * 0.35);
        let along_x = w > d;
        let off = r.range(0.25, 0.4) * if r.chance(0.5) { 1.0 } else { -1.0 };
        let (x, z) = if along_x { (cx + off * w, cz + r.range(-0.15, 0.15) * d) } else { (cx + r.range(-0.15, 0.15) * w, cz + off * d) };
        let cm = Mat::new(M_BRICK, [0.55, 0.32, 0.25]);
        let cm = if st.wall == WallKind::Stone || st.wall == WallKind::Rubble { Mat::new(M_STONE, [0.6, 0.58, 0.54]) } else { cm };
        let (hw, hd) = (r.range(0.3, 0.5), r.range(0.3, 0.45));
        k.aabb(Vec3::new(x - hw, top, z - hd), Vec3::new(x + hw, ridge + 0.9, z + hd), &cm);
        k.aabb(Vec3::new(x - hw - 0.05, ridge + 0.9, z - hd - 0.05), Vec3::new(x + hw + 0.05, ridge + 1.0, z + hd + 0.05), &st.sill);
        let pot = Mat::new(M_TILE, [0.6, 0.35, 0.25]);
        let np = if hw > 0.4 { 2 } else { 1 };
        for i in 0..np {
            let px = x + (i as f32 - (np - 1) as f32 * 0.5) * 0.35;
            k.prism(Vec3::new(px, 0.0, z), 0.1, ridge + 1.0, ridge + 1.35, 6, &pot, false);
        }
    }
}

fn solar_rows(k: &mut Kb, b: &Block, y: f32, w: f32, d: f32) {
    let pm = Mat::new(M_SOLAR, [0.1, 0.12, 0.2]);
    let rows = ((d - 2.0) / 2.2).floor().max(0.0) as usize;
    for i in 0..rows {
        let z = b.z0 + 1.2 + i as f32 * 2.2;
        let a = Vec3::new(b.x0 + 1.0, y + 0.2, z);
        let bb = Vec3::new(b.x0 + w - 1.0, y + 0.2, z);
        let c = Vec3::new(b.x0 + w - 1.0, y + 0.8, z + 1.4);
        let dd = Vec3::new(b.x0 + 1.0, y + 0.8, z + 1.4);
        roof_plane(k, a, bb, c, dd, 0.04, &pm, &Mat::new(M_METAL, [0.5, 0.5, 0.52]), &Mat::new(M_METAL, [0.6, 0.6, 0.62]));
        let _ = d;
    }
}

#[allow(clippy::too_many_arguments)]
fn gable_roof(k: &mut Kb, st: &Style, s: &KitSpec, b: &Block, top: f32, o: f32, th: f32, rm: &Mat, soffit: &Mat, fascia: &Mat, _r: &mut R) {
    let (w, d) = (b.x1 - b.x0, b.z1 - b.z0);
    // ridge along the long side; local frame (a = along ridge, c = across)
    let along_x = w >= d;
    let (span, len) = if along_x { (d, w) } else { (w, d) };
    let pitch_default = match rm.id {
        M_THATCH => 50f32,
        M_SLATE => 38.0,
        M_METAL => 25.0,
        _ => 33.0,
    };
    let rise = if b.roof_h > 0.5 { b.roof_h.min(span * 1.2) } else { span * 0.5 * pitch_default.to_radians().tan() };
    let slope = rise / (span * 0.5);
    let go = if s.party_wall { 0.02 } else { (o * 0.8).max(0.15) }; // verge overhang at the gables
    // map (a, c, y) to local
    let cx = (b.x0 + b.x1) * 0.5;
    let cz = (b.z0 + b.z1) * 0.5;
    let p = |a: f32, c: f32, y: f32| if along_x { Vec3::new(cx + a, y, cz + c) } else { Vec3::new(cx + c, y, cz + a) };
    let ha = len * 0.5 + go;
    let hc = span * 0.5 + o;
    let eave_y = top - o * slope;
    let ridge_y = top + rise;
    for side in [-1.0f32, 1.0] {
        let a = p(-ha, side * hc, eave_y);
        let bb = p(ha, side * hc, eave_y);
        let c = p(ha, 0.0, ridge_y + th * 0.3);
        let dd = p(-ha, 0.0, ridge_y + th * 0.3);
        roof_plane(k, a, bb, c, dd, th, rm, soffit, fascia);
    }
    // gable end walls (triangles) in the wall material, with a small vent or attic window
    for end in [-1.0f32, 1.0] {
        let a0 = end * len * 0.5;
        let t0 = p(a0, -span * 0.5, top);
        let t1 = p(a0, span * 0.5, top);
        let t2 = p(a0, 0.0, ridge_y);
        let n = if along_x { Vec3::X * end } else { Vec3::Z * end };
        k.tri_uv([t0, t1, t2], [[0.0, top], [span, top], [span * 0.5, ridge_y]], n, &st.wall_mat);
    }
    // ridge cap
    let rc = Mat { layer: rm.layer | 8, ..*rm };
    let cap = if rm.id == M_THATCH { 0.35 } else { 0.14 };
    let a0 = p(-ha, 0.0, ridge_y + th * 0.3 + cap * 0.3);
    let a1 = p(ha, 0.0, ridge_y + th * 0.3 + cap * 0.3);
    let ax = (a1 - a0).normalize();
    k.obox((a0 + a1) * 0.5, [ax, Vec3::Y, ax.cross(Vec3::Y)], Vec3::new(ha, cap * 0.6, cap * 1.1), &rc);
}

#[allow(clippy::too_many_arguments)]
fn hip_roof(k: &mut Kb, st: &Style, b: &Block, top: f32, o: f32, th: f32, rm: &Mat, soffit: &Mat, fascia: &Mat, upturn: bool) {
    let (w, d) = (b.x1 - b.x0, b.z1 - b.z0);
    let cx = (b.x0 + b.x1) * 0.5;
    let cz = (b.z0 + b.z1) * 0.5;
    let span = w.min(d);
    let pitch = match rm.id {
        M_THATCH => 48f32,
        M_SLATE => 35.0,
        _ => 30.0,
    };
    let rise = if b.roof_h > 0.5 { b.roof_h.min(span) } else { span * 0.5 * pitch.to_radians().tan() };
    let slope = rise / (span * 0.5);
    let (hx, hz) = (w * 0.5 + o, d * 0.5 + o);
    let ey = top - o * slope;
    let ry = top + rise;
    let (rx, rz) = if w >= d { ((w - d) * 0.5, 0.0) } else { (0.0, (d - w) * 0.5) };
    let lift = if upturn { 0.35 } else { 0.0 };
    let c = |x: f32, z: f32, y: f32| Vec3::new(cx + x, y, cz + z);
    let e = [c(-hx, -hz, ey + lift), c(hx, -hz, ey + lift), c(hx, hz, ey + lift), c(-hx, hz, ey + lift)];
    let rp = [c(-rx, -rz, ry), c(rx, -rz, ry), c(rx, rz, ry), c(-rx, rz, ry)];
    // four planes: eave edge i..i+1, ridge points
    for i in 0..4 {
        let j = (i + 1) % 4;
        let (a, bb, cc, dd) = (e[i], e[j], rp[j], rp[i]);
        let n = (bb - a).cross(dd - a);
        let n = if n.y < 0.0 { -n } else { n }.normalize();
        let along = (bb - a).normalize();
        let up = n.cross(along);
        let up = if up.y < 0.0 { -up } else { up };
        let uvp = |p: Vec3| [(p - a).dot(along), (p - a).dot(up)];
        if (cc - dd).length() < 1e-3 {
            k.tri_uv([a, bb, cc], [uvp(a), uvp(bb), uvp(cc)], n, rm);
        } else {
            k.quad_uv([a, bb, cc, dd], [uvp(a), uvp(bb), uvp(cc), uvp(dd)], n, rm, [0.95, 0.95, 1.0, 1.0]);
        }
        // fascia
        let o3 = -Vec3::Y * th;
        let fl = (bb - a).length();
        let out = along.cross(Vec3::Y).normalize();
        let out = if out.dot(a - Vec3::new(cx, a.y, cz)) < 0.0 { -out } else { out };
        k.quad_uv([a, bb, bb + o3, a + o3], [[0.0, 0.0], [fl, 0.0], [fl, th], [0.0, th]], out, fascia, [1.0; 4]);
        // hip ridge cap
        let rc = Mat { layer: rm.layer | 8, ..*rm };
        let h0 = e[i] + Vec3::Y * 0.05;
        let h1 = rp[i] + Vec3::Y * 0.05;
        let hx_ = (h1 - h0).normalize();
        k.obox((h0 + h1) * 0.5, [hx_, hx_.cross(Vec3::X + Vec3::Z * 0.37).normalize(), hx_.cross(hx_.cross(Vec3::X + Vec3::Z * 0.37).normalize())], Vec3::new((h1 - h0).length() * 0.5, 0.07, 0.09), &rc);
    }
    if rx + rz > 0.01 {
        let rc = Mat { layer: rm.layer | 8, ..*rm };
        let ax = (rp[2] - rp[0]).normalize();
        let a0 = if w >= d { rp[0] } else { rp[1] };
        let a1 = if w >= d { rp[1] } else { rp[2] };
        let axx = (a1 - a0).normalize();
        let _ = ax;
        k.obox((a0 + a1) * 0.5 + Vec3::Y * 0.06, [axx, Vec3::Y, axx.cross(Vec3::Y)], Vec3::new((a1 - a0).length() * 0.5 + 0.05, 0.08, 0.13), &rc);
    }
    // soffit ring under the eaves
    let w0 = [c(-w * 0.5, -d * 0.5, top), c(w * 0.5, -d * 0.5, top), c(w * 0.5, d * 0.5, top), c(-w * 0.5, d * 0.5, top)];
    for i in 0..4 {
        let j = (i + 1) % 4;
        let a = e[i] - Vec3::Y * th;
        let bb = e[j] - Vec3::Y * th;
        k.quad_uv([a, bb, w0[j], w0[i]], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], -Vec3::Y, soffit, [0.6, 0.6, 0.35, 0.35]);
    }
    let _ = st;
}

// ------------------------------------------------------------------ whole buildings

pub fn building(s: &KitSpec) -> Mesh {
    let mut k = Kb::default();
    let st = style(s);
    let mut r = R(s.seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
    let (w, d) = (s.w.max(1.0), s.d.max(1.0));
    let fh = s.floor_h.max(2.2);
    let floors = s.floors.max(1);
    let body = floors as f32 * fh;
    let (x0, x1, z0, z1) = (-w * 0.5, w * 0.5, -d * 0.5, d * 0.5);
    // plinth: from below the lowest ground up to the ground floor
    if !s.stilts {
        let pl = st.plinth;
        let out = 0.06;
        k.aabb(Vec3::new(x0 - out, -s.plinth.max(0.3), z0 - out), Vec3::new(x1 + out, 0.05, z1 + out), &pl);
    } else {
        let post = Mat::new(M_WOOD, [0.3, 0.23, 0.17]);
        for (x, z) in [(x0 + 0.2, z0 + 0.2), (x1 - 0.2, z0 + 0.2), (x1 - 0.2, z1 - 0.2), (x0 + 0.2, z1 - 0.2), (0.0, z0 + 0.2), (0.0, z1 - 0.2)] {
            k.prism(Vec3::new(x, 0.0, z), 0.13, -s.plinth.max(0.5), 0.0, 6, &post, false);
        }
        k.aabb(Vec3::new(x0 - 0.3, -0.25, z0 - 0.3), Vec3::new(x1 + 0.3, 0.0, z1 + 0.3), &Mat::new(M_WOOD, [0.38, 0.3, 0.22]));
    }
    let form = s.form.as_str();
    let tower_h = |m: f32| s.p("tower_m", body * m);
    match form {
        "round" | "lighthouse" | "windmill" | "mill" | "capsule" | "cylinder_frame" | "tower_round" => {
            round_building(&mut k, &st, s, w.min(d), floors, fh, &mut r);
        }
        "church" | "cathedral" | "clock_tower" | "gatehouse" | "temple" => {
            let ts = (w.min(d) * 0.42).clamp(3.0, 9.0);
            // the nave: full width, behind the tower
            let nave = Block { x0, x1, z0: z0 + ts * 0.8, z1, y0: 0.0, floors: 1, fh: body, roof: if s.roof == "flat" { "gable".into() } else { s.roof.clone() }, roof_h: s.roof_h.max(w * 0.45), front: false };
            let mut st2 = style(s);
            st2.win_w = 1.1;
            st2.win_h = (body - 2.5).clamp(2.0, 6.0);
            st2.sill_h = 1.8;
            st2.panes = 2;
            st2.chimney = false;
            st2.bay = 3.6;
            st2.arched = true;
            block(&mut k, &st2, s, &nave, &mut r);
            let th = tower_h(if form == "cathedral" { 2.6 } else { 2.0 });
            let tf = ((th / 4.0).round() as u32).max(2);
            let tower = Block { x0: -ts * 0.5, x1: ts * 0.5, z0, z1: z0 + ts, y0: 0.0, floors: tf, fh: th / tf as f32, roof: "flat".into(), roof_h: 0.0, front: true };
            let mut st3 = style(s);
            st3.win_w = 0.7;
            st3.win_h = 1.6;
            st3.panes = 0;
            st3.cornice = true;
            st3.bay = ts;
            st3.chimney = false;
            st3.shop = false;
            block(&mut k, &st3, s, &tower, &mut r);
            let top = th + 0.9;
            if form == "church" || form == "cathedral" {
                k.cone(Vec3::new(0.0, 0.0, z0 + ts * 0.5), ts * 0.5 * std::f32::consts::SQRT_2 * 0.92, top - 0.3, top + ts * 2.2, 8, &Mat::new(M_SLATE, [0.33, 0.34, 0.37]), std::f32::consts::PI / 8.0);
            } else if form == "clock_tower" {
                k.cone(Vec3::new(0.0, 0.0, z0 + ts * 0.5), ts * 0.72, top - 0.3, top + ts * 0.9, 4, &st.roof_mat, std::f32::consts::FRAC_PI_4);
            }
        }
        "castle" | "palace" => {
            let keep = Block { x0: x0 * 0.6, x1: x1 * 0.6, z0: z0 * 0.6, z1: z1 * 0.6, y0: 0.0, floors: floors + 1, fh, roof: "flat".into(), roof_h: 0.0, front: true };
            let mut st2 = style(s);
            st2.wall = WallKind::Stone;
            st2.wall_mat = Mat::tinted(M_STONE);
            st2.win_w = 0.5;
            st2.win_h = 1.1;
            st2.panes = 0;
            st2.chimney = false;
            st2.cornice = false;
            block(&mut k, &st2, s, &keep, &mut r);
            let ktop = (floors + 1) as f32 * fh;
            crenels(&mut k, x0 * 0.6, x1 * 0.6, z0 * 0.6, z1 * 0.6, ktop + 0.9, &st2.wall_mat);
            // curtain wall and corner towers
            let ch = body * 0.7;
            let sm = st2.wall_mat;
            for (a, b) in [((x0, z0), (x1, z0)), ((x1, z0), (x1, z1)), ((x1, z1), (x0, z1)), ((x0, z1), (x0, z0))] {
                let pa = Vec3::new(a.0, 0.0, a.1);
                let pb = Vec3::new(b.0, 0.0, b.1);
                let t = (pb - pa).normalize();
                k.obox((pa + pb) * 0.5 + Vec3::Y * ch * 0.5 - t.cross(Vec3::Y) * 0.0, [t, Vec3::Y, t.cross(Vec3::Y)], Vec3::new((pb - pa).length() * 0.5, ch * 0.5, 1.0), &sm);
            }
            crenels(&mut k, x0 - 1.0, x1 + 1.0, z0 - 1.0, z1 + 1.0, ch, &sm);
            for (x, z) in [(x0, z0), (x1, z0), (x1, z1), (x0, z1)] {
                k.prism(Vec3::new(x, 0.0, z), 2.6, -0.5, ch + 3.0, 12, &sm, true);
                k.cone(Vec3::new(x, 0.0, z), 3.0, ch + 3.0, ch + 7.0, 12, &Mat::new(M_SLATE, [0.32, 0.33, 0.36]), 0.0);
            }
        }
        "dome" | "domes" | "geodesic_dome" | "domed_church" | "mosque" | "sahel_mosque" | "torus_hall" | "shells" => {
            let b = Block { x0, x1, z0, z1, y0: 0.0, floors, fh, roof: "flat".into(), roof_h: 0.0, front: true };
            let mut st2 = style(s);
            st2.chimney = false;
            st2.arched = true;
            block(&mut k, &st2, s, &b, &mut r);
            let rr = w.min(d) * 0.38;
            let dm = if s.form == "sahel_mosque" { Mat::tinted(M_MUD) } else if s.region == "middle_east" || s.region == "south_asia" { Mat::new(M_PLASTER, [0.9, 0.88, 0.84]) } else { st.roof_mat };
            k.prism(Vec3::new(0.0, 0.0, 0.0), rr * 1.02, body, body + rr * 0.35, 24, &st2.wall_mat, false);
            dome(&mut k, Vec3::new(0.0, body + rr * 0.35, 0.0), rr, &dm);
            if form == "mosque" || form == "sahel_mosque" {
                let mh = s.p("minaret_m", body * 2.4);
                let (mx, mz) = (x1 - 1.8, z0 + 1.8);
                k.prism(Vec3::new(mx, 0.0, mz), 1.3, 0.0, mh, 12, &st2.wall_mat, false);
                k.prism(Vec3::new(mx, 0.0, mz), 1.75, mh * 0.78, mh * 0.8, 12, &st2.sill, true);
                k.prism(Vec3::new(mx, 0.0, mz), 1.0, mh, mh + 2.0, 12, &st2.wall_mat, false);
                k.cone(Vec3::new(mx, 0.0, mz), 1.15, mh + 2.0, mh + 4.5, 12, &dm, 0.0);
            }
        }
        "needle" | "tower" | "skyscraper" | "tower_block" | "green_tower" | "sculpted" | "arcology" | "tether" => {
            let tiers = if body > 120.0 { 3 } else if body > 40.0 { 2 } else { 1 };
            let mut fl_left = floors;
            let mut y = 0.0;
            for i in 0..tiers {
                let f = 1.0 - i as f32 * 0.16;
                let nf = if i + 1 == tiers { fl_left } else { (floors / tiers).max(1) };
                fl_left = fl_left.saturating_sub(nf);
                let b = Block { x0: x0 * f, x1: x1 * f, z0: z0 * f, z1: z1 * f, y0: y, floors: nf, fh, roof: "flat".into(), roof_h: 0.0, front: i == 0 };
                let mut st2 = style(s);
                if s.era != "industrial" && s.era != "early_modern" {
                    st2.wall = WallKind::Curtain;
                    st2.bay = 1.5;
                    st2.glass_tint = Vec3::new(0.5, 0.58, 0.64);
                    st2.sill_h = 0.1;
                    st2.panes = 0;
                    st2.cornice = false;
                    st2.lintels = false;
                    st2.shutter = None;
                    st2.reveal = 0.04;
                    st2.sill = Mat::new(M_METAL, [0.5, 0.52, 0.55]);
                    st2.frame = Mat::new(M_METAL, [0.3, 0.31, 0.33]);
                }
                st2.chimney = false;
                block(&mut k, &st2, s, &b, &mut r);
                y += nf as f32 * fh;
            }
            if form == "needle" || form == "tether" || s.p("spire_m", 0.0) > 0.0 {
                let sp = s.p("spire_m", 30.0).max(10.0);
                k.prism(Vec3::ZERO, 0.6, y, y + sp, 8, &Mat::new(M_METAL, [0.75, 0.76, 0.78]), true);
            }
        }
        "pyramid" | "stepped" | "pagoda" | "temple_east" | "shikhara" | "mound" | "terraced_green" => {
            let steps = if form == "pagoda" { floors.max(3) } else { 5 };
            let total = (s.roof_h + body).max(6.0);
            let sh = total / steps as f32;
            for i in 0..steps {
                let f = 1.0 - i as f32 / steps as f32 * if form == "pagoda" { 0.45 } else { 0.8 };
                let y0 = i as f32 * sh;
                if form == "pagoda" {
                    let b = Block { x0: x0 * f, x1: x1 * f, z0: z0 * f, z1: z1 * f, y0, floors: 1, fh: sh * 0.65, roof: "pagoda".into(), roof_h: sh * 0.3, front: i == 0 };
                    let mut st2 = style(s);
                    st2.overhang = 1.2;
                    st2.chimney = false;
                    st2.wall = WallKind::Timber;
                    block(&mut k, &st2, s, &b, &mut r);
                } else {
                    let m = if form == "terraced_green" && i % 2 == 1 { Mat::new(M_GREEN, [0.3, 0.45, 0.22]) } else { st.wall_mat };
                    k.aabb(Vec3::new(x0 * f, y0, z0 * f), Vec3::new(x1 * f, y0 + sh, z1 * f), &m);
                }
            }
        }
        "stadium" | "arena" | "bowl" | "half_bowl" | "racetrack" | "enclosure" | "theatre" => {
            let h = body.max(6.0);
            let ring = s.p("stand_depth_m", (w.min(d) * 0.16).max(6.0));
            let field = if form == "racetrack" { Mat::new(M_ASPHALT, [0.3, 0.3, 0.32]) } else { Mat::new(M_GRASS, [0.3, 0.5, 0.25]) };
            k.rect(Vec3::new(x0, 0.06, z1), Vec3::X, -Vec3::Z, 0.0, w, 0.0, d, Vec2::ZERO, &field, [1.0, 1.0]);
            let seats = Mat::new(M_CONCRETE, [0.6, 0.6, 0.6]);
            let rows = (h / 0.9) as usize;
            for (sx0, sz0, sx1, sz1, dir) in [(x0, z0, x1, z0 + ring, Vec3::Z), (x0, z1 - ring, x1, z1, -Vec3::Z), (x0, z0 + ring, x0 + ring, z1 - ring, Vec3::X), (x1 - ring, z0 + ring, x1, z1 - ring, -Vec3::X)] {
                if form == "half_bowl" && dir == -Vec3::Z {
                    continue;
                }
                // stepped terraces rising away from the field
                for i in 0..rows {
                    let f = i as f32 / rows as f32;
                    let (mut a, mut b) = (Vec3::new(sx0, 0.0, sz0), Vec3::new(sx1, 0.0, sz1));
                    let depth = if dir.x != 0.0 { sx1 - sx0 } else { sz1 - sz0 };
                    let off = depth * f;
                    let step = depth / rows as f32;
                    if dir == Vec3::Z {
                        b.z = sz1 - off;
                        a.z = b.z - step;
                    } else if dir == -Vec3::Z {
                        a.z = sz0 + off;
                        b.z = a.z + step;
                    } else if dir == Vec3::X {
                        b.x = sx1 - off;
                        a.x = b.x - step;
                    } else {
                        a.x = sx0 + off;
                        b.x = a.x + step;
                    }
                    k.aabb(Vec3::new(a.x, 0.0, a.z), Vec3::new(b.x, 0.5 + (i + 1) as f32 * h / rows as f32, b.z), &seats);
                }
            }
        }
        "stone_circle" => {
            let n = 12;
            let sm = Mat::new(M_RUBBLE, [0.55, 0.54, 0.5]);
            for i in 0..n {
                let a = i as f32 / n as f32 * std::f32::consts::TAU;
                let q = Vec3::new(a.cos(), 0.0, a.sin()) * w * 0.45;
                let t = Vec3::new(-a.sin(), 0.0, a.cos());
                k.obox(q + Vec3::Y * 1.6, [t, Vec3::Y, t.cross(Vec3::Y)], Vec3::new(0.6, 2.2, 0.35), &sm);
            }
        }
        _ => {
            // houses, shops, farms, civic buildings: one block, sometimes an L or a lean-to
            let wing = !s.party_wall && s.category == "residential" && w > 7.0 && d > 7.0 && r.chance(0.35) && !matches!(s.roof.as_str(), "flat" | "cone");
            if wing {
                // main range across the front, a lower wing at the back on one side
                let ww = (w * r.range(0.35, 0.5)).max(3.5);
                let wd = d * 0.45;
                let main = Block { x0, x1, z0, z1: z1 - wd, y0: 0.0, floors, fh, roof: s.roof.clone(), roof_h: s.roof_h, front: true };
                block(&mut k, &st, s, &main, &mut r);
                let left = r.chance(0.5);
                let (wx0, wx1) = if left { (x0, x0 + ww) } else { (x1 - ww, x1) };
                let mut st2 = style(s);
                st2.chimney = false;
                let wing_b = Block { x0: wx0, x1: wx1, z0: z1 - wd - 0.01, z1, y0: 0.0, floors: floors.saturating_sub(1).max(1), fh, roof: s.roof.clone(), roof_h: 0.0, front: false };
                block(&mut k, &st2, s, &wing_b, &mut r);
            } else {
                let main = Block { x0, x1, z0, z1, y0: 0.0, floors, fh, roof: s.roof.clone(), roof_h: s.roof_h, front: true };
                block(&mut k, &st, s, &main, &mut r);
            }
            // barn and farm buildings get big doors, garages for suburban houses
            if s.building.contains("barn") || s.building.contains("farm") || s.building.contains("warehouse") || s.building.contains("workshop") {
                let dw = (w * 0.35).clamp(2.5, 5.0);
                let dh = (body - 0.6).clamp(2.2, 4.5);
                let bm = Mat::new(M_TIMBER, [0.42, 0.22, 0.15]);
                let c = Vec3::new(0.0, dh * 0.5, z0 - 0.06);
                k.obox(c, [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(dw * 0.5, dh * 0.5, 0.05), &bm);
                let fr = Mat::new(M_PAINT, [0.9, 0.9, 0.86]);
                k.beam(Vec3::new(-dw * 0.5, 0.0, z0 - 0.12), Vec3::new(dw * 0.5, dh, z0 - 0.12), -Vec3::Z, 0.15, 0.04, &fr);
                k.beam(Vec3::new(dw * 0.5, 0.0, z0 - 0.12), Vec3::new(-dw * 0.5, dh, z0 - 0.12), -Vec3::Z, 0.15, 0.04, &fr);
            }
        }
    }
    if s.form == "windmill" {
        let hub = Vec3::new(0.0, body + 1.0, -w * 0.55);
        let sail = Mat::new(M_WOOD, [0.45, 0.38, 0.3]);
        for i in 0..4 {
            let a = i as f32 * std::f32::consts::FRAC_PI_2 + 0.3;
            let dir = Vec3::new(a.cos(), a.sin(), 0.0);
            k.beam(hub, hub + dir * w * 1.1, -Vec3::Z, 0.25, 0.2, &sail);
            let side = Vec3::new(-a.sin(), a.cos(), 0.0);
            k.obox(hub + dir * w * 0.65 + side * 0.5 - Vec3::Z * 0.05, [dir, side, Vec3::Z], Vec3::new(w * 0.42, 0.45, 0.02), &Mat::new(M_PAINT, [0.85, 0.83, 0.78]));
        }
    }
    k.m
}

fn crenels(k: &mut Kb, x0: f32, x1: f32, z0: f32, z1: f32, y: f32, m: &Mat) {
    for (a, b) in [((x0, z0), (x1, z0)), ((x1, z0), (x1, z1)), ((x1, z1), (x0, z1)), ((x0, z1), (x0, z0))] {
        let pa = Vec3::new(a.0, y, a.1);
        let pb = Vec3::new(b.0, y, b.1);
        let len = (pb - pa).length();
        let t = (pb - pa) / len;
        let n = (len / 1.6).floor().max(1.0) as usize;
        for i in 0..n {
            let c = pa + t * ((i as f32 + 0.5) * len / n as f32);
            k.obox(c + Vec3::Y * 0.45, [t, Vec3::Y, t.cross(Vec3::Y)], Vec3::new(0.45, 0.45, 0.45), m);
        }
    }
}

fn dome(k: &mut Kb, c: Vec3, r: f32, m: &Mat) {
    let (seg, rings) = (24usize, 8usize);
    for j in 0..rings {
        let p0 = j as f32 / rings as f32 * std::f32::consts::FRAC_PI_2;
        let p1 = (j + 1) as f32 / rings as f32 * std::f32::consts::FRAC_PI_2;
        for i in 0..seg {
            let a0 = i as f32 / seg as f32 * std::f32::consts::TAU;
            let a1 = (i + 1) as f32 / seg as f32 * std::f32::consts::TAU;
            let pt = |a: f32, p: f32| c + Vec3::new(a.cos() * p.cos(), p.sin(), a.sin() * p.cos()) * r;
            let q = [pt(a0, p0), pt(a1, p0), pt(a1, p1), pt(a0, p1)];
            let n = (q[0] + q[1] + q[2] + q[3] - c * 4.0).normalize();
            let uv = |a: f32, p: f32| [a * r, p * r];
            k.quad_uv(q, [uv(a0, p0), uv(a1, p0), uv(a1, p1), uv(a0, p1)], n, m, [1.0; 4]);
        }
    }
    k.prism(c, 0.12, r * 0.98, r + 1.2, 6, &Mat::new(M_METAL, [0.75, 0.62, 0.3]), true);
}

fn round_building(k: &mut Kb, st: &Style, s: &KitSpec, dia: f32, floors: u32, fh: f32, r: &mut R) {
    let rr = dia * 0.5;
    let n = ((dia * std::f32::consts::PI / 2.2).round() as usize).clamp(8, 20);
    let body = floors as f32 * fh;
    let pts: Vec<Vec3> = (0..n).map(|i| {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        Vec3::new(a.cos() * rr, 0.0, a.sin() * rr)
    }).collect();
    let taper = if matches!(s.form.as_str(), "lighthouse" | "windmill") { 0.85 } else { 1.0 };
    let mut st2 = style(s);
    st2.bay = 9.0; // few windows on a round wall
    st2.win_w = 0.6;
    st2.shutter = None;
    st2.chimney = false;
    st2.bands = false;
    st2.cornice = false;
    st2.quoins = false;
    let door_face = n * 3 / 4;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let t = (b - a).normalize();
        // outward = t x up must point away from the centre: walk the circle the right way
        let f = Face { o: a, t, len: (b - a).length(), front: i == door_face, blind: i % 3 != 0 && i != door_face };
        let ok = f.n().dot((a + b) * 0.5) > 0.0;
        let f = if ok { f } else { Face { o: b, t: -t, len: f.len, front: f.front, blind: f.blind } };
        facade(k, &st2, s, &f, floors, fh, body, r);
    }
    let _ = taper;
    let rm = st.roof_mat;
    if s.roof != "flat" && s.roof != "none" {
        let rh = s.roof_h.max(dia * if rm.id == M_THATCH { 0.7 } else { 0.45 });
        k.cone(Vec3::ZERO, rr + st.overhang, body - st.overhang * 0.5, body + rh, n, &rm, 0.0);
    } else {
        k.rect(Vec3::new(-rr, body + 0.02, rr), Vec3::X, -Vec3::Z, 0.0, dia, 0.0, dia, Vec2::ZERO, &Mat::new(M_ROOFING, [0.5, 0.5, 0.48]), [1.0, 1.0]);
    }
    if s.form == "lighthouse" {
        k.prism(Vec3::ZERO, rr * 0.6, body, body + 3.0, 12, &Mat::new(M_GLASS, [0.8, 0.85, 0.8]).layer(255), false);
        k.cone(Vec3::ZERO, rr * 0.75, body + 3.0, body + 5.0, 12, &Mat::new(M_METAL, [0.2, 0.22, 0.2]), 0.0);
    }
}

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
    pub seed: u64,
}

pub fn road_material(surface: &str, region: &str) -> Mat {
    match surface {
        "asphalt" | "permeable" => Mat::new(M_ASPHALT, [0.2, 0.2, 0.21]),
        "cobbles" | "setts" => Mat::new(M_COBBLE, [0.42, 0.4, 0.38]),
        "stone_paving" | "paving" => Mat::new(M_PAVING, [0.55, 0.52, 0.47]),
        "composite" => Mat::new(M_CONCRETE, [0.56, 0.56, 0.57]),
        "concrete" => Mat::new(M_CONCRETE, [0.52, 0.52, 0.5]),
        "gravel" => Mat::new(M_DIRT, [0.5, 0.47, 0.42]).layer(1),
        "grass" => Mat::new(M_GRASS, [0.3, 0.42, 0.2]),
        c if c.starts_with("crop:") => Mat::new(M_CROP, [1.0; 3]).layer(c[5..].parse().unwrap_or(0)),
        _ => Mat::new(M_DIRT, if region == "middle_east" || region == "sub_saharan_africa" { [0.62, 0.5, 0.36] } else { [0.47, 0.4, 0.31] }),
    }
}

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
    let walk = Mat::new(M_PAVING, [0.58, 0.57, 0.55]).layer(1);
    let curb = Mat::new(M_CURB, [0.62, 0.62, 0.6]);
    let wall = Mat::new(M_CONCRETE, [0.5, 0.49, 0.46]);
    let verge = if main.id == M_DIRT { Mat { layer: main.layer | 2, ..main } } else { Mat::new(M_DIRT, [0.42, 0.37, 0.3]).layer(2) };
    let origin = Vec3::from(s.origin);
    // Asphalt uses the layer byte plus the otherwise unused LOD nibble. Four bits for lanes,
    // eight for half-width in eighths of a metre. A byte alone wrapped on roads 16 m across.
    let mm = if main.id == M_ASPHALT {
        Mat { layer: s.lanes.min(15) | (((inner * 8.0).round().clamp(0.0, 255.0) as u32) << 4), ..main }
    } else {
        main
    };
    // Every piece of a road shares the same seed and cumulative distances. Offset the texture
    // along the ribbon so neighbouring roads don't all start with the same patches and cracks.
    let phase = crate::noise::hashf(s.seed as i32, (s.seed >> 32) as i32, 190) * 2048.0;
    let nrow = s.rows.len();
    if nrow < 2 {
        return k.m;
    }
    let cols = s.offsets.len();
    for i in 0..nrow - 1 {
        let (ra, rb) = (&s.rows[i], &s.rows[i + 1]);
        let (da, db) = (s.dist[i], s.dist[i + 1]);
        // A mouth row folds all the outside columns onto the asphalt edge.
        // Stop the strip at the last intact row, without a diagonal wedge
        // of pavement or grass. Interrupt the procedural lane paint here too.
        let edge = if s.sidewalk > 0.2 { 3 } else { 1 };
        let open = |row: &[[f32; 3]]| cols > edge && (row[0] == row[edge] || row[cols - 1] == row[cols - 1 - edge]);
        let junction = open(ra) || open(rb);
        for j in 0..cols - 1 {
            let (oa, ob) = (s.offsets[j], s.offsets[j + 1]);
            let mid = (oa + ob) * 0.5;
            if mid.abs() > inner && (ra[j] == ra[j + 1] || rb[j] == rb[j + 1]) {
                continue;
            }
            let p = [Vec3::from(ra[j]) - origin, Vec3::from(ra[j + 1]) - origin, Vec3::from(rb[j + 1]) - origin, Vec3::from(rb[j]) - origin];
            // a verge steeper than 1:1 is a retaining wall holding the road up
            let steep = |a: Vec3, b: Vec3| (a.y - b.y).abs() > Vec2::new(a.x - b.x, a.z - b.z).length().max(0.01);
            let m = if mid.abs() > hw {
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
            } else {
                ((oa, ob), (oa, ob))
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
                gl.layer = 0;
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
            lens.layer = 0;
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
            let red = Mat::new(M_PAINT, [0.7, 0.08, 0.05]);
            k.prism(Vec3::ZERO, 0.12, 0.0, 0.62, 10, &red, false);
            k.prism(Vec3::ZERO, 0.14, 0.62, 0.68, 10, &red, false);
            k.cone(Vec3::ZERO, 0.14, 0.68, 0.82, 10, &red, 0.0);
            k.beam(Vec3::new(-0.2, 0.45, 0.0), Vec3::new(0.2, 0.45, 0.0), Vec3::Z, 0.09, 0.09, &red);
            (k.m, Vec3::new(0.45, 0.85, 0.3), 0.42)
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
            k.aabb(Vec3::new(-1.25, 0.85, -0.75), Vec3::new(1.25, 0.95, 0.1), &wood);
            k.aabb(Vec3::new(-1.2, 0.0, -0.7), Vec3::new(1.2, 0.85, -0.65), &Mat::new(M_TIMBER, [0.4, 0.3, 0.2]));
            let cloth = Mat::new(M_PAINT, r.pick(&[[0.75, 0.2, 0.15], [0.2, 0.35, 0.6], [0.8, 0.65, 0.3], [0.3, 0.5, 0.3]]));
            let white = Mat::new(M_PAINT, [0.9, 0.88, 0.82]);
            for i in 0..6 {
                let x0 = -1.35 + i as f32 * 0.45;
                let m = if i % 2 == 0 { cloth } else { white };
                roof_plane(&mut k, Vec3::new(x0, 2.25, -1.1), Vec3::new(x0 + 0.45, 2.25, -1.1), Vec3::new(x0 + 0.45, 2.05, 0.8), Vec3::new(x0, 2.05, 0.8), 0.02, &m, &m, &m);
            }
            let goods = [[0.75, 0.3, 0.1], [0.55, 0.6, 0.2], [0.7, 0.55, 0.3], [0.6, 0.15, 0.15]];
            for i in 0..5 {
                let x = -1.0 + i as f32 * 0.5;
                let c = r.pick(&goods);
                k.aabb(Vec3::new(x - 0.2, 0.95, -0.6), Vec3::new(x + 0.2, 1.1 + r.range(0.0, 0.1), -0.2), &Mat::new(M_WOOD, c));
            }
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
    /// rail | stone | hedge | bund | wattle
    pub kind: String,
    pub posts: Vec<[f32; 3]>,
    pub seed: u64,
}

pub fn fence(s: &FenceSpec) -> Mesh {
    let mut k = Kb::default();
    let wood = Mat::new(M_WOOD, [0.4, 0.33, 0.25]);
    let pts: Vec<Vec3> = s.posts.iter().map(|p| Vec3::from(*p)).collect();
    let mut r = R(s.seed | 1);
    for (i, w) in pts.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        let d = b - a;
        let len = Vec2::new(d.x, d.z).length();
        if len < 0.05 {
            continue;
        }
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
            "hedge" => {
                let h = 1.5 + r.range(-0.15, 0.2);
                let m = Mat::new(M_HEDGE, [0.2, 0.3, 0.12]);
                let along = (b - a).normalize();
                let nn = along.cross(Vec3::Y).normalize();
                let upn = nn.cross(along).normalize();
                k.obox((a + b) * 0.5 + upn * (h * 0.5 - 0.3), [along, upn, nn], Vec3::new((b - a).length() * 0.5 + 0.4, h * 0.5 + 0.3, 0.55 + r.range(0.0, 0.15)), &m);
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
}

fn wid_of(l: Vec3, r: Vec3) -> f32 {
    Vec3::new(r.x - l.x, 0.0, r.z - l.z).length()
}

pub fn bridge(s: &BridgeSpec) -> Mesh {
    let mut k = Kb::default();
    let stone = s.kind == "stone";
    let body = if stone { Mat::new(M_STONE, [0.58, 0.55, 0.5]) } else { Mat::new(M_CONCRETE, [0.6, 0.6, 0.58]) };
    let cope = if stone { Mat::new(M_STONE, [0.66, 0.63, 0.58]).layer(2) } else { Mat::new(M_CONCRETE, [0.68, 0.68, 0.66]) };
    let (depth, ph, pw) = if stone { (0.9f32, 0.95f32, 0.4f32) } else { (0.8, 1.05, 0.3) };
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
    let target = if stone { (11.0 + (s.seed % 3) as f32).min(total) } else { 14.0 };
    let mut sup = vec![0usize];
    for i in 1..n - 1 {
        let (l, r) = pts(i);
        let clear = (l.y + r.y) * 0.5 - depth - ground(i);
        if dist[i] - dist[*sup.last().unwrap()] >= target && total - dist[i] >= target * 0.6 && clear > 1.2 {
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
        let spring = c.y - depth - rise_of[si - 1].min(rise_of[si]);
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
        k.obox(Vec3::new(c.x, (top + bot) * 0.5, c.z), [ax, Vec3::Y, along], Vec3::new(wid * 0.5 - if stone { 0.0 } else { 0.8 }, (top - bot) * 0.5, th * 0.5), &body);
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
        let top = c.y - 0.06;
        let bot = g - 2.0;
        if top - bot > 0.4 {
            k.obox(c + back * (len * 0.5 - 0.3) + Vec3::Y * ((top + bot) * 0.5 - c.y), [ax, Vec3::Y, back], Vec3::new(wid * 0.5, (top - bot) * 0.5, len * 0.5), &body);
        }
        for sd in [-1.0f32, 1.0] {
            let e = c + ax * sd * (wid * 0.5 - pw * 0.5);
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
                let wtop = c.y + ph - (c.y + ph - (g + 0.4)) * f1;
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
    if let Some(x) = k.get("x") {
        return serde_json::from_value::<PropSpec>(x.clone()).ok().map(|s| prop_unit(&s));
    }
    if let Some(f) = k.get("f") {
        return serde_json::from_value::<FenceSpec>(f.clone()).ok().map(|s| fence(&s));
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
        let s = BridgeSpec { kind: "stone".into(), edges, ground: vec![0.0; 6], seed: 1 };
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
