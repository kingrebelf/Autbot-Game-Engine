//! Buildings: massing, facades and roofs for every building type of the planner.
//!
//! `building()` picks a composer by form, building type, era and region. A composer places a few masses
//! (wings, towers, porches) and gives each face of each mass a programme (windows, a shop front, an
//! arcade, nothing). The rest is shared vocabulary: walls with real holes, window and door joinery,
//! cornices, porticoes, dormers, chimneys, balconies, roofs with gutters, roof plant.
//!
//! Conventions: metres; the front wall is at z = -d/2 facing -z with the door at x = 0; y = 0 is the
//! ground floor; `Fr` frames walk a wall left to right seen from inside, `d` in a frame is outwards.
//! Pieces that sit on a wall leave out their hidden back face, and the glass is opaque, so nothing
//! behind it is modelled.

use super::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

#[path = "kit_open.rs"]
mod kit_open;
pub use kit_open::garage_drive;
#[path = "kit_market.rs"]
pub(super) mod kit_market;
#[path = "kit_towers.rs"]
mod kit_towers;
pub use kit_towers::{FAR_PUNCHED, FAR_RIBBON, far_tower, far_windows};
use kit_towers::tower;

// ------------------------------------------------------------------ frames and primitives

/// A wall's frame: origin at its left foot (y = 0), `t` along it, `n` outwards.
#[derive(Clone, Copy)]
struct Fr {
    o: Vec3,
    t: Vec3,
    n: Vec3,
}

impl Fr {
    fn new(o: Vec3, t: Vec3) -> Fr {
        Fr { o, t, n: Vec3::Y.cross(t).normalize() }
    }
    fn at(&self, u: f32, y: f32, d: f32) -> Vec3 {
        self.o + self.t * u + Vec3::Y * y + self.n * d
    }
    /// The same wall moved along by `u` and out by `d`.
    fn shift(&self, u: f32, d: f32) -> Fr {
        Fr { o: self.o + self.t * u + self.n * d, ..*self }
    }
    /// Where world point `p` falls along the wall.
    fn u_of(&self, p: Vec3) -> f32 {
        (p - self.o).dot(self.t)
    }
}

/// The four walls of a rectangle: front (-z), right (+x), back (+z), left (-x), with their lengths.
fn walls_of(x0: f32, x1: f32, z0: f32, z1: f32) -> [(Fr, f32); 4] {
    [
        (Fr::new(Vec3::new(x0, 0.0, z0), Vec3::X), x1 - x0),
        (Fr::new(Vec3::new(x1, 0.0, z0), Vec3::Z), z1 - z0),
        (Fr::new(Vec3::new(x1, 0.0, z1), -Vec3::X), x1 - x0),
        (Fr::new(Vec3::new(x0, 0.0, z1), -Vec3::Z), z1 - z0),
    ]
}

/// A flat piece of wall facing the frame's outside at distance `d`.
fn panel(k: &mut Kb, f: &Fr, u: [f32; 2], y: [f32; 2], d: f32, m: &Mat) {
    k.rect_n(f.o + f.n * d, f.t, Vec3::Y, u[0], u[1], y[0], y[1], Vec2::ZERO, m, [1.0, 1.0], f.n);
}

/// A box standing on a wall from depth `d[0]` out to `d[1]`: front, top, bottom and ends (no back).
fn slab(k: &mut Kb, f: &Fr, u: [f32; 2], y: [f32; 2], d: [f32; 2], m: &Mat) {
    let (du, dy, dd) = (u[1] - u[0], y[1] - y[0], d[1] - d[0]);
    if du < 1e-4 || dy < 1e-4 || dd < 1e-4 {
        return;
    }
    let p = |a: usize, b: usize, c: usize| f.at(u[a], y[b], d[c]);
    // wood grain runs along the piece
    let turn = m.id == M_WOOD && dy > du;
    let q = |a: f32, b: f32| if turn { [b, a] } else { [a, b] };
    k.quad_uv([p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1)], [q(u[0], y[0]), q(u[1], y[0]), q(u[1], y[1]), q(u[0], y[1])], f.n, m, [1.0; 4]);
    k.quad_uv([p(0, 1, 0), p(1, 1, 0), p(1, 1, 1), p(0, 1, 1)], [[u[0], 0.0], [u[1], 0.0], [u[1], dd], [u[0], dd]], Vec3::Y, m, [1.0; 4]);
    k.quad_uv([p(0, 0, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1)], [[u[0], 0.0], [u[1], 0.0], [u[1], dd], [u[0], dd]], -Vec3::Y, m, [0.6; 4]);
    for (a, s) in [(0, -1.0f32), (1, 1.0)] {
        k.quad_uv([p(a, 0, 0), p(a, 0, 1), p(a, 1, 1), p(a, 1, 0)], [q(0.0, y[0]), q(dd, y[0]), q(dd, y[1]), q(0.0, y[1])], f.t * s, m, [0.9; 4]);
    }
}

/// A slim upright or bar: front and the two long sides only (its ends die into other pieces).
fn bar(k: &mut Kb, f: &Fr, u: [f32; 2], y: [f32; 2], d: [f32; 2], m: &Mat) {
    let p = |a: usize, b: usize, c: usize| f.at(u[a], y[b], d[c]);
    let (dy, du, dd) = (y[1] - y[0], u[1] - u[0], d[1] - d[0]);
    if dy < 1e-4 || du < 1e-4 {
        return;
    }
    // wood grain runs along the piece
    let turn = m.id == M_WOOD && dy > du;
    let q = |a: f32, b: f32| if turn { [b, a] } else { [a, b] };
    k.quad_uv([p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1)], [q(u[0], y[0]), q(u[1], y[0]), q(u[1], y[1]), q(u[0], y[1])], f.n, m, [1.0; 4]);
    if dy >= du {
        for (a, s) in [(0, -1.0f32), (1, 1.0)] {
            k.quad_uv([p(a, 0, 0), p(a, 0, 1), p(a, 1, 1), p(a, 1, 0)], [q(0.0, y[0]), q(dd, y[0]), q(dd, y[1]), q(0.0, y[1])], f.t * s, m, [0.8; 4]);
        }
    } else {
        for (b, s) in [(0, -1.0f32), (1, 1.0)] {
            k.quad_uv([p(0, b, 0), p(1, b, 0), p(1, b, 1), p(0, b, 1)], [[u[0], 0.0], [u[1], 0.0], [u[1], dd], [u[0], dd]], Vec3::Y * s, m, [0.8; 4]);
        }
    }
}

fn cuboid(k: &mut Kb, x: [f32; 2], y: [f32; 2], z: [f32; 2], m: &Mat) {
    if x[1] - x[0] > 1e-4 && y[1] - y[0] > 1e-4 && z[1] - z[0] > 1e-4 {
        k.aabb(Vec3::new(x[0], y[0], z[0]), Vec3::new(x[1], y[1], z[1]), m);
    }
}

/// A solid of revolution (or a prism with few sides) from a profile of (radius, y), foot to top.
/// `smooth` rounds the shading; `rot` turns it; a last radius above zero is capped when `cap`.
#[allow(clippy::too_many_arguments)]
fn lathe(k: &mut Kb, c: Vec3, prof: &[(f32, f32)], n: usize, rot: f32, smooth: bool, cap: bool, m: &Mat) {
    let rmax = prof.iter().map(|p| p.0).fold(0.0, f32::max);
    let dir = |i: usize| {
        let a = rot + i as f32 / n as f32 * TAU;
        Vec3::new(a.cos(), 0.0, a.sin())
    };
    let mut v = 0.0;
    for w in prof.windows(2) {
        let ((r0, y0), (r1, y1)) = (w[0], w[1]);
        let len = ((r1 - r0).powi(2) + (y1 - y0).powi(2)).sqrt();
        if len < 1e-4 {
            continue;
        }
        // outward normal of the profile segment
        let (nr, ny) = ((y1 - y0) / len, (r0 - r1) / len);
        for i in 0..n {
            let (a, b) = (dir(i), dir((i + 1) % n));
            let mid = (a + b).normalize();
            let p = [c + a * r0 + Vec3::Y * y0, c + b * r0 + Vec3::Y * y0, c + b * r1 + Vec3::Y * y1, c + a * r1 + Vec3::Y * y1];
            let (u0, u1) = (i as f32 / n as f32 * TAU * rmax, (i + 1) as f32 / n as f32 * TAU * rmax);
            let nn = |d: Vec3| (d * nr + Vec3::Y * ny).normalize_or(Vec3::Y);
            let face = nn(mid);
            if smooth {
                let (na, nb) = (nn(a), nn(b));
                let q = [k.v(p[0], na, [u0, v], m, 1.0), k.v(p[1], nb, [u1, v], m, 1.0), k.v(p[2], nb, [u1, v + len], m, 1.0), k.v(p[3], na, [u0, v + len], m, 1.0)];
                let wind = |x: usize, y: usize, z: usize| (p[y] - p[x]).cross(p[z] - p[x]);
                for t in [[0, 1, 2], [0, 2, 3]] {
                    let g = wind(t[0], t[1], t[2]);
                    if g.length_squared() > 1e-10 {
                        if g.dot(face) >= 0.0 { k.m.tri(q[t[0]], q[t[1]], q[t[2]]) } else { k.m.tri(q[t[0]], q[t[2]], q[t[1]]) }
                    }
                }
            } else if r1 < 1e-3 {
                k.tri_uv([p[0], p[1], p[2]], [[u0, v], [u1, v], [(u0 + u1) * 0.5, v + len]], face, m);
            } else if r0 < 1e-3 {
                k.tri_uv([p[0], p[2], p[3]], [[u0, v], [u1, v + len], [u0, v + len]], face, m);
            } else {
                k.quad_uv(p, [[u0, v], [u1, v], [u1, v + len], [u0, v + len]], face, m, [1.0; 4]);
            }
        }
        v += len;
    }
    if let (true, Some(&(r, y))) = (cap, prof.last()) {
        for i in 0..n {
            let (a, b) = (dir(i) * r, dir((i + 1) % n) * r);
            k.tri_uv([c + Vec3::Y * y, c + a + Vec3::Y * y, c + b + Vec3::Y * y], [[0.0, 0.0], [a.x, a.z], [b.x, b.z]], Vec3::Y, m);
        }
    }
}

/// A square prism or pyramid by half side: the lathe with four sides, set square to the axes.
fn square(k: &mut Kb, c: Vec3, prof: &[(f32, f32)], cap: bool, m: &Mat) {
    let p: Vec<(f32, f32)> = prof.iter().map(|&(r, y)| (r * std::f32::consts::SQRT_2, y)).collect();
    lathe(k, c, &p, 4, PI / 4.0, false, cap, m);
}

/// A half-dome or onion profile for the lathe.
fn dome_prof(r: f32, y: f32, h: f32, onion: bool, rings: usize) -> Vec<(f32, f32)> {
    (0..=rings)
        .map(|i| {
            let t = i as f32 / rings as f32;
            if onion {
                // swells past the drum, then draws in to a point
                let a = t * PI;
                (r * ((1.0 - t).powf(0.75) * (1.0 + 0.42 * (a * 1.25).sin().max(0.0))), y + h * t)
            } else {
                ((t * FRAC_PI_2).cos() * r, y + (t * FRAC_PI_2).sin() * h)
            }
        })
        .collect()
}

// ------------------------------------------------------------------ randomness and style

pub(in crate::architect) struct R(pub(in crate::architect) u64);
impl R {
    pub(in crate::architect) fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32) / ((1u64 << 24) as f32)
    }
    pub(in crate::architect) fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
    pub(in crate::architect) fn chance(&mut self, p: f32) -> bool {
        self.f() < p
    }
    pub(in crate::architect) fn pick<T: Copy>(&mut self, v: &[T]) -> T {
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

/// Glazing: how a window's light is divided.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Sash {
    /// one pane, a mullion when wide
    Plain,
    /// two over two sash
    Sash,
    /// small panes in glazing bars
    Small,
    /// little panes in lead between oak mullions
    Leaded,
    /// paper screens on a fine lattice
    Shoji,
    /// leaded church light with a stone mullion
    Lancet,
}

/// What surrounds a window on the wall.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Trim {
    /// a sill only
    Sill,
    /// sill and a flat stone lintel
    Lintel,
    /// a gauged brick arch (flat) with a keystone
    Key,
    /// painted boards all round
    Casing,
    /// a raised plaster or stone architrave all round
    Surround,
    None,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Age {
    Old,
    Classic,
    Victorian,
    Modern,
    Future,
}

/// How a building looks: resolved once from the spec, then adjusted by the composer.
#[derive(Clone)]
struct Style {
    wall: WallKind,
    age: Age,
    wall_mat: Mat,
    /// a second facing for bases, bays and panels
    base_mat: Mat,
    roof_mat: Mat,
    trim: Mat,
    frame: Mat,
    door: Mat,
    sill: Mat,
    plinth: Mat,
    accent: Mat,
    shutter: Option<Mat>,
    bay: f32,
    win_w: f32,
    win_h: f32,
    sill_h: f32,
    reveal: f32,
    sash: Sash,
    surround: Trim,
    /// rise of window heads as a share of half their width (0 flat, 1 round)
    arch: f32,
    pointed: bool,
    bands: bool,
    cornice: u8, // 0 none, 1 plain, 2 full classical with brackets
    quoins: bool,
    /// Georgian grading: tall first floor windows, small ones under the eaves
    graded: bool,
    overhang: f32,
    chimney: bool,
    glass_tint: Vec3,
    door_drop: f32,
    asian: bool,
    garden: bool,
    /// not a private house: people come in from the street
    public: bool,
    /// many windows: leave out the smallest pieces
    lite: bool,
    party: bool,
    /// how far down the footing goes (below 0): whatever stands on the ground beside the walls reaches it too
    foot: f32,
    /// the name for its signs, the year and region of their letters
    sign: String,
    year: i32,
    region: String,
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

fn wall_material(kind: WallKind, name: &str) -> Mat {
    match kind {
        WallKind::Plaster | WallKind::HalfTimber => Mat::tinted(M_PLASTER),
        WallKind::Brick => Mat::tinted(M_BRICK).layer(if name == "grey_brick" { 1 } else { 0 }),
        WallKind::Stone => Mat::tinted(M_STONE),
        WallKind::Rubble => Mat::tinted(M_RUBBLE),
        WallKind::Siding => Mat::tinted(M_SIDING),
        WallKind::Timber => Mat::tinted(M_TIMBER),
        WallKind::Mud => Mat::tinted(M_MUD),
        WallKind::Concrete => Mat::tinted(M_CONCRETE).layer(if name == "concrete_block" { 1 } else { 0 }),
        WallKind::Curtain => Mat::tinted(M_CONCRETE),
        WallKind::Metal => Mat::tinted(M_METAL).layer(1),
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

fn pitched(roof: &str) -> bool {
    !matches!(roof, "flat" | "none" | "pads" | "green" | "")
}

fn style(s: &KitSpec) -> Style {
    let mut r = R(s.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut wall = wall_kind(&s.wall);
    let house = s.category == "residential";
    let age = match s.era.as_str() {
        "prehistoric" | "ancient" | "medieval" => Age::Old,
        "early_modern" => Age::Classic,
        "industrial" => Age::Victorian,
        "near_future" | "far_future" => Age::Future,
        _ => Age::Modern,
    };
    let (old, modern) = (age == Age::Old, matches!(age, Age::Modern | Age::Future));
    // a small house is never a glass box
    if house && wall == WallKind::Curtain && s.floors <= 3 {
        wall = WallKind::Plaster;
    }
    // nobody hangs clapboard on a block of flats
    if wall == WallKind::Siding && s.floors > 4 {
        wall = WallKind::Plaster;
    }
    // sheet metal, panels and poured concrete are modern: before that a shed or a mill was brick
    let early = !modern && matches!(wall, WallKind::Metal | WallKind::Concrete | WallKind::Curtain);
    if early {
        wall = if old { WallKind::Stone } else { WallKind::Brick };
    }
    // two and more storeys of plain plaster are a later fashion: a medieval town house north of the Alps shows its frame
    if s.era == "medieval" && wall == WallKind::Plaster && s.floors >= 2 && matches!(s.category.as_str(), "residential" | "commercial") && s.region == "western_europe" {
        wall = WallKind::HalfTimber;
    }
    let mut wall_mat = if early && !old { Mat::new(M_BRICK, r.pick(&[[0.56, 0.32, 0.24], [0.62, 0.45, 0.33], [0.48, 0.28, 0.22]])) } else { wall_material(wall, &s.wall) };
    let mut roof_mat = roof_material(&s.roof_mat, &s.roof);
    roof_mat.col = srgb(s.roof_color);
    if pitched(&s.roof) && roof_mat.id == M_ROOFING {
        // felt is for flat roofs: a pitched roof takes shingles, or metal sheet when it is large
        let big = s.w > 22.0;
        roof_mat = if big { Mat { id: M_METAL, ..roof_mat } } else { Mat { id: M_SLATE, layer: 1, ..roof_mat } };
    }
    let white = [0.93, 0.92, 0.88];
    let trim_col = match age {
        Age::Modern if r.chance(0.35) => [0.16, 0.16, 0.17],
        Age::Future => r.pick(&[[0.2, 0.21, 0.22], [0.9, 0.9, 0.88]]),
        Age::Victorian => r.pick(&[[0.12, 0.2, 0.16], white, white, [0.88, 0.85, 0.78]]),
        _ => r.pick(&[white, [0.88, 0.85, 0.78], white]),
    };
    // old oak weathers to a greyish brown
    let oak = if s.era == "medieval" { [0.35, 0.3, 0.24] } else { [0.33, 0.24, 0.16] };
    let frame = if old { Mat::new(M_WOOD, oak) } else { Mat::new(M_PAINT, trim_col) };
    let door_col = r.pick(&[[0.35, 0.2, 0.12], [0.1, 0.18, 0.3], [0.45, 0.08, 0.08], [0.12, 0.25, 0.15], [0.2, 0.2, 0.22], [0.5, 0.35, 0.2]]);
    let door = Mat::new(M_DOOR, if old { [0.36, 0.25, 0.15] } else { door_col });
    let stone = Mat::new(M_STONE, [0.78, 0.75, 0.68]).layer(2);
    let sill = match wall {
        WallKind::Brick | WallKind::Stone | WallKind::Plaster if s.era != "prehistoric" => if modern && wall != WallKind::Stone { Mat::new(M_CONCRETE, [0.74, 0.73, 0.7]) } else { stone },
        WallKind::Concrete | WallKind::Curtain | WallKind::Metal => Mat::new(M_METAL, [0.55, 0.56, 0.58]),
        _ => frame,
    };
    let plinth = match wall {
        WallKind::Concrete | WallKind::Curtain | WallKind::Metal => Mat::new(M_CONCRETE, [0.6, 0.6, 0.58]),
        WallKind::Siding | WallKind::Timber if modern => Mat::new(M_CONCRETE, [0.62, 0.61, 0.58]),
        WallKind::Plaster if modern => Mat::new(M_CONCRETE, [0.55, 0.54, 0.52]),
        WallKind::Brick if modern => Mat::new(M_CONCRETE, [0.6, 0.58, 0.55]),
        WallKind::Brick if old => Mat::new(M_STONE, [0.66, 0.62, 0.54]),
        WallKind::Brick => Mat::new(M_BRICK, [0.42, 0.24, 0.18]),
        WallKind::Mud => Mat::new(M_MUD, [0.62, 0.5, 0.37]),
        // (dressed sandstone: dry lands have no dark field stones)
        WallKind::Plaster if matches!(s.region.as_str(), "middle_east" | "north_africa" | "south_asia" | "sub_saharan_africa") => Mat::new(M_STONE, r.pick(&[[0.68, 0.58, 0.43], [0.7, 0.62, 0.49], [0.62, 0.5, 0.37]])),
        WallKind::Stone => Mat::new(M_STONE, [0.62, 0.59, 0.53]),
        _ => Mat::new(M_RUBBLE, [0.62, 0.6, 0.55]),
    };
    let region = s.region.as_str();
    let hot = matches!(region, "middle_east" | "north_africa" | "south_asia" | "sub_saharan_africa") && !modern;
    let shutter = if (matches!(region, "mediterranean" | "latin_america" | "western_europe") && matches!(wall, WallKind::Plaster | WallKind::Stone) && !modern && r.chance(0.55))
        || (region == "mediterranean" && house && r.chance(0.8))
        || (region == "north_america" && matches!(wall, WallKind::Siding | WallKind::Brick) && house && s.floors <= 3 && r.chance(0.45))
        || (hot && r.chance(0.6))
    {
        let paint = Mat::new(M_PAINT, r.pick(&[[0.15, 0.32, 0.22], [0.2, 0.32, 0.45], [0.42, 0.3, 0.2], [0.1, 0.12, 0.14], [0.6, 0.62, 0.55]])).layer(1);
        Some(if s.era == "medieval" { Mat::new(M_WOOD, oak) } else { paint })
    } else {
        None
    };
    if hot && s.roof == "flat" {
        // packed earth and lime on the roof terrace
        roof_mat = Mat::new(M_MUD, [0.7, 0.6, 0.47]);
    }
    let asian = region == "east_asia" && !modern && !matches!(wall, WallKind::Concrete | WallKind::Curtain | WallKind::Metal)
        // (brick for the banks and works of the later days; houses and shops of the street stay timber)
        && (wall != WallKind::Brick || s.floors <= 3 && matches!(s.category.as_str(), "residential" | "commercial"));
    let base_mat = match (wall, age) {
        (WallKind::Brick, Age::Modern) => Mat::new(M_CONCRETE, [0.7, 0.69, 0.66]),
        (WallKind::Brick, _) => stone,
        (WallKind::Plaster, Age::Modern) => Mat::new(M_STONE, [0.5, 0.48, 0.45]),
        (WallKind::Concrete, _) => Mat::new(M_BRICK, [0.36, 0.31, 0.29]).layer(1),
        (WallKind::Siding, _) => Mat::new(M_RUBBLE, [0.55, 0.53, 0.5]),
        (WallKind::Stone, _) => Mat::new(M_STONE, [0.68, 0.65, 0.58]),
        _ => plinth,
    };
    let accent = Mat::new(M_PAINT, r.pick(&[[0.2, 0.36, 0.5], [0.72, 0.36, 0.16], [0.3, 0.42, 0.3], [0.7, 0.55, 0.2], [0.35, 0.36, 0.38], [0.55, 0.2, 0.18]]));
    let st = Style {
        wall,
        age,
        wall_mat,
        base_mat,
        roof_mat,
        trim: if old { Mat::new(M_WOOD, oak) } else { Mat::new(M_PAINT, trim_col) },
        frame,
        door,
        sill,
        plinth,
        accent,
        shutter,
        bay: if age == Age::Future { r.range(2.5, 3.0) } else if old { r.range(2.4, 3.1) } else { r.range(2.6, 3.3) },
        win_w: if hot { r.range(0.6, 0.8) } else if matches!(s.era.as_str(), "prehistoric" | "ancient") { 0.7 } else if old { r.range(0.55, 0.8) } else if age == Age::Future { r.range(1.7, 2.1) } else if modern { r.range(1.2, 1.7) } else { r.range(0.95, 1.15) },
        win_h: if hot { r.range(1.0, 1.3) } else if matches!(s.era.as_str(), "prehistoric" | "ancient") { 0.9 } else if old { r.range(0.8, 1.05) } else if age == Age::Future { (s.floor_h - 0.75).clamp(1.8, 2.4) } else if modern { r.range(1.3, 1.5) } else { r.range(1.6, 1.85) },
        sill_h: if age == Age::Future { 0.35 } else if modern { 0.9 } else { 0.8 },
        reveal: match wall {
            WallKind::Stone | WallKind::Rubble | WallKind::Mud => 0.28,
            WallKind::Brick | WallKind::Plaster | WallKind::HalfTimber => 0.17,
            WallKind::Curtain => 0.08,
            WallKind::Concrete => 0.2,
            _ => 0.1,
        },
        sash: if modern || hot { Sash::Plain } else if matches!(age, Age::Victorian) { Sash::Sash } else if s.era == "medieval" { Sash::Leaded } else { Sash::Small },
        surround: match wall {
            WallKind::Brick if !modern => if r.chance(0.5) { Trim::Key } else { Trim::Lintel },
            WallKind::Stone if !modern => Trim::Lintel,
            WallKind::Plaster if matches!(age, Age::Classic | Age::Victorian) => Trim::Surround,
            WallKind::Plaster if region == "mediterranean" => Trim::Surround,
            WallKind::Siding => Trim::Casing,
            WallKind::HalfTimber | WallKind::Mud => Trim::None,
            _ => Trim::Sill,
        },
        arch: if (matches!(region, "middle_east" | "south_asia" | "north_africa") && !modern) || (s.era == "ancient" && r.chance(0.5)) { 1.0 } else if age == Age::Victorian && wall == WallKind::Brick && r.chance(0.4) { 0.3 } else { 0.0 },
        pointed: matches!(region, "middle_east" | "south_asia" | "north_africa") && !modern,
        bands: matches!(wall, WallKind::Stone | WallKind::Brick | WallKind::Plaster) && s.floors >= 2 && matches!(age, Age::Classic | Age::Victorian),
        cornice: if modern || old { 0 } else if s.floors >= 3 || !pitched(&s.roof) { 2 } else { 1 },
        quoins: matches!(wall, WallKind::Plaster | WallKind::Brick) && matches!(age, Age::Classic | Age::Victorian) && r.chance(0.45),
        graded: matches!(age, Age::Classic | Age::Victorian) && s.floors >= 3,
        overhang: match s.roof_mat.as_str() {
            "thatch" => 0.6,
            _ if matches!(region, "east_asia" | "south_asia" | "sub_saharan_africa") => 0.8,
            _ if modern => 0.45,
            _ => 0.35,
        },
        chimney: house && !matches!(s.era.as_str(), "prehistoric" | "ancient" | "far_future" | "near_future") && !hot && pitched(&s.roof) && (!modern || r.chance(0.6)),
        glass_tint: Vec3::new(0.9, 0.93, 0.92),
        door_drop: s.door_drop.clamp(0.0, 4.0),
        asian,
        public: !house || s.floors > 3,
        garden: matches!(s.form.as_str(), "" | "mansion" | "modern_villa") && !s.stilts && s.door_drop > 2.4 && s.plinth > 2.4,
        lite: false,
        party: s.party_wall,
        foot: -s.plinth.max(0.3),
        sign: s.sign.clone(),
        year: s.year,
        region: s.region.clone(),
    };
    if asian {
        // timber frame, white infill, paper screens, deep eaves
        wall_mat = Mat::new(M_PLASTER, r.pick(&[[0.86, 0.84, 0.78], [0.8, 0.76, 0.68], [0.9, 0.88, 0.83]]));
        let dark = Mat::new(M_WOOD, [0.24, 0.17, 0.11]).layer(1);
        return Style {
            wall: WallKind::HalfTimber,
            wall_mat,
            trim: Mat::new(M_WOOD, r.pick(&[[0.2, 0.14, 0.1], [0.27, 0.19, 0.12], [0.16, 0.12, 0.1], [0.32, 0.25, 0.18]])).layer(1),
            frame: dark,
            sill: dark,
            door: Mat::new(M_DOOR, [0.3, 0.22, 0.15]),
            plinth: Mat::new(M_STONE, [0.52, 0.5, 0.47]),
            shutter: None,
            bay: r.range(1.8, 2.2),
            win_w: r.range(1.2, 1.6),
            win_h: (s.floor_h - 1.0).clamp(1.2, 1.7),
            sill_h: 0.6,
            reveal: 0.06,
            sash: Sash::Shoji,
            surround: Trim::None,
            arch: 0.0,
            pointed: false,
            bands: false,
            cornice: 0,
            quoins: false,
            overhang: 0.9,
            chimney: false,
            ..st
        };
    }
    st
}

/// Turn a style into dressed stone or plaster classicism (public buildings before 1920).
fn classical(st: &mut Style) {
    st.surround = Trim::Surround;
    st.cornice = 2;
    st.shutter = None;
    st.graded = true;
    st.bands = true;
    st.sill = Mat::new(M_STONE, [0.8, 0.77, 0.7]).layer(2);
    if st.wall == WallKind::Brick {
        st.quoins = true;
    }
    if matches!(st.age, Age::Modern) {
        st.sash = Sash::Sash;
    }
}

// ------------------------------------------------------------------ openings

#[derive(Clone, Copy, PartialEq, Debug)]
enum K {
    Win,
    /// a window continuous over several bays, a mullion each `win_w` or so
    Strip,
    Door,
    /// a glazed door set in a metal frame
    GlassDoor,
    Garage,
    /// a steel roller door
    Roller,
    Louvre,
    /// a hole `rev` deep whose back something else fills
    Void(f32),
}

/// One opening in a wall. The head rises `arch` above the springing, up to `y1`.
#[derive(Clone, Copy, Debug)]
struct Op {
    u0: f32,
    u1: f32,
    y0: f32,
    y1: f32,
    kind: K,
    arch: f32,
    pointed: bool,
    /// 0 what the style says, 1 a cornice hood, 2 a pediment, 9 nothing round it
    hood: u8,
    /// what its shop window shows (`Kb::show`)
    show: u8,
}

impl Op {
    fn new(kind: K, c: f32, w: f32, y0: f32, h: f32) -> Op {
        Op { u0: c - w * 0.5, u1: c + w * 0.5, y0, y1: y0 + h, kind, arch: 0.0, pointed: false, hood: 0, show: 0 }
    }
    fn arched(mut self, a: f32, pointed: bool) -> Op {
        self.arch = ((self.u1 - self.u0) * 0.5 * a).min((self.y1 - self.y0) * 0.6);
        self.pointed = pointed;
        self
    }
    fn hood(mut self, h: u8) -> Op {
        self.hood = h;
        self
    }
    fn c(&self) -> f32 {
        (self.u0 + self.u1) * 0.5
    }
}

/// The curve of a head, left springing to right springing, as (u, y); flat heads give two points.
fn head_curve(o: &Op, seg: usize, grow: f32) -> Vec<(f32, f32)> {
    let (c, a) = (o.c(), (o.u1 - o.u0) * 0.5 + grow);
    if o.arch <= 0.0 {
        return vec![(c - a, o.y1 + grow), (c + a, o.y1 + grow)];
    }
    let (ys, h) = (o.y1 - o.arch, o.arch + grow);
    let n = seg / 2 * 2;
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            if o.pointed {
                // two arcs struck from the opposite springings
                let q = (1.0 - (2.0 * t - 1.0).abs()).min(1.0);
                let phi = PI - q * PI / 3.0;
                let x = a * (1.0 + 2.0 * phi.cos()); // -a .. 0
                let y = phi.sin() * 2.0 / 3f32.sqrt();
                (c + if t <= 0.5 { x } else { -x }, ys + h * y.min(1.0))
            } else {
                let th = PI * (1.0 - t);
                (c + a * th.cos(), ys + h * th.sin())
            }
        })
        .collect()
}

/// Tag in a wall material's layer (the bits over the material's own eight): a strip under a sill, streaked with dirt.
const SILL_STAIN: u32 = 0x100;

/// Walls that show the runs under their sills.
fn stains(id: u32) -> bool {
    matches!(id, M_PLASTER | M_BRICK | M_STONE | M_SIDING | M_CONCRETE | M_RUBBLE | M_MUD)
}

/// How far from a corner of a building its walls begin to turn (metres).
const ARRIS: f32 = 0.035;

/// A wall from y0 to y1 with holes for its openings, then the openings themselves.
#[allow(clippy::too_many_arguments)]
fn wall(k: &mut Kb, st: &Style, f: &Fr, len: f32, y0: f32, y1: f32, ops: &[Op], m: &Mat) {
    wall_round(k, st, f, len, y0, y1, ops, m, [false; 2]);
}

/// [`wall`] with the edge at its start and at its end worn round where `round` says so.
#[allow(clippy::too_many_arguments)]
fn wall_round(k: &mut Kb, st: &Style, f: &Fr, len: f32, y0: f32, y1: f32, ops: &[Op], m: &Mat, round: [bool; 2]) {
    // over a base of field stones the coat has crumbled away (entity.wgsl `plaster`, `stony`)
    let stony = Mat { layer: m.layer | 2, ..*m };
    let m = if st.wall == WallKind::Plaster && st.plinth.id == M_RUBBLE && m.id == M_PLASTER && y0 < 0.1 { &stony } else { m };
    let ops: Vec<Op> = ops.iter().copied().filter(|o| o.u0 > -1e-3 && o.u1 < len + 1e-3 && o.y0 > y0 - 1e-3 && o.y1 < y1 + 1e-3 && o.u1 - o.u0 > 0.2 && o.y1 - o.y0 > 0.2).collect();
    // what the rain washes off the sills runs down the wall under them: strips [u0, u1, foot, top] cut out of the wall
    // (entity.wgsl reads the tag, and in `ao` how far up a strip a point is)
    const RUN: f32 = 1.3;
    let mut strips: Vec<[f32; 4]> = vec![];
    // (the lower storeys of a big building come first: once it has many pieces, those high up go without)
    if !st.lite && stains(m.id) && k.m.triangles() < 16_000 {
        for o in ops.iter().filter(|o| matches!(o.kind, K::Win | K::Strip) && o.hood != 9) {
            let (a, b) = ((o.u0 - 0.12).max(0.0), (o.u1 + 0.12).min(len));
            // down to the next opening at most, and never into a neighbour's strip
            let below = ops.iter().filter(|q| q.y1 < o.y0 + 1e-3 && q.u1 > a && q.u0 < b).map(|q| q.y1).fold(y0, f32::max);
            let foot = (o.y0 - RUN).max(below);
            let clear = ops.iter().all(|q| q.u0 >= b || q.u1 <= a || q.y0 >= o.y0 - 1e-3 || q.y1 <= foot + 1e-3) && strips.iter().all(|t| t[0] >= b || t[1] <= a || t[2] >= o.y0 || t[3] <= foot);
            if o.y0 - foot > 0.3 && clear {
                strips.push([a, b, foot, o.y0]);
            }
        }
    }
    let soft = !st.lite && !st.quoins && stains(m.id) && k.m.triangles() < 16_000;
    let mut ys: Vec<f32> = vec![y0, y1];
    for (a, b) in ops.iter().map(|o| (o.y0, o.y1)).chain(strips.iter().map(|t| (t[2], t[3]))) {
        ys.push(a);
        ys.push(b);
    }
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
    ys.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    for w in ys.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mid = (a + b) * 0.5;
        let holes = ops.iter().filter(|o| o.y0 <= mid && o.y1 >= mid).map(|o| (o.u0, o.u1));
        let mut cuts: Vec<(f32, f32)> = holes.chain(strips.iter().filter(|t| t[2] <= mid && t[3] >= mid).map(|t| (t[0], t[1]))).collect();
        cuts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let mut u = 0.0;
        for (c0, c1) in cuts.iter().chain(std::iter::once(&(len, len))) {
            if *c0 > u + 1e-4 {
                let ao = [ao_at(a), ao_at(b)];
                let (mut from, mut to) = (u, *c0);
                // nobody ever built a corner as sharp as a razor: its last few centimetres turn towards the next wall
                if soft && round[0] && u == 0.0 && to > 3.0 * ARRIS {
                    k.rect_bent(f.o, f.t, Vec3::Y, [0.0, ARRIS], [a, b], m, ao, [(f.n - f.t).normalize(), f.n]);
                    from = ARRIS;
                }
                if soft && round[1] && to >= len - 1e-4 && to - from > 3.0 * ARRIS {
                    k.rect_bent(f.o, f.t, Vec3::Y, [to - ARRIS, to], [a, b], m, ao, [f.n, (f.n + f.t).normalize()]);
                    to -= ARRIS;
                }
                k.rect_n(f.o, f.t, Vec3::Y, from, to, a, b, Vec2::ZERO, m, ao, f.n);
            }
            u = u.max(*c1);
        }
    }
    let sm = Mat { layer: m.layer | SILL_STAIN, ..*m };
    for t in &strips {
        k.rect_n(f.o, f.t, Vec3::Y, t[0], t[1], t[2], t[3], Vec2::ZERO, &sm, [1.0 - (t[3] - t[2]) / RUN, 1.0], f.n);
    }
    for o in &ops {
        if o.kind == K::Garage {
            let c = f.o + f.t * ((o.u0 + o.u1) * 0.5);
            GARAGES.with_borrow_mut(|g| g.push([c.x, c.z, o.u1 - o.u0, f.n.z]));
        }
        opening(k, st, f, o, m);
    }
}

thread_local! {
    /// garage doors of the building being made (see [`garages`])
    static GARAGES: std::cell::RefCell<Vec<[f32; 4]>> = const { std::cell::RefCell::new(vec![]) };
}

/// Where a building's garage doors open towards its street: [x, z, width] in its own frame, front towards -z.
pub fn garages(s: &KitSpec) -> Vec<[f32; 3]> {
    GARAGES.take();
    building(s);
    GARAGES.take().into_iter().filter(|g| g[3] < -0.9).map(|g| [g[0], g[1], g[2]]).collect()
}

pub(super) fn ao_at(y: f32) -> f32 {
    // walls darken a little towards the ground
    0.72 + 0.28 * (y / 1.2).clamp(0.0, 1.0)
}

/// A pane of glass with its own room behind it.
fn glass(k: &mut Kb, f: &Fr, u: [f32; 2], y: [f32; 2], d: f32, tint: Vec3, shop: bool) {
    let id = k.next_window() as f32;
    let (w, h) = (u[1] - u[0], y[1] - y[0]);
    let mut m = Mat::new(M_GLASS, [1.0; 3]);
    m.col = tint;
    if shop {
        m.col.z = k.show as f32 / 255.0; // (next to no blue) tells the shader to furnish a shop, and with what
    }
    m.layer = ((w * 10.0).round() as u32).clamp(1, 250);
    let hu = (h * 10.0).round().min(255.0);
    k.quad_uv([f.at(u[0], y[0], d), f.at(u[1], y[0], d), f.at(u[1], y[1], d), f.at(u[0], y[1], d)], [[id, hu], [id + 0.98, hu], [id + 0.98, hu + 0.98], [id, hu + 0.98]], f.n, &m, [1.0; 4]);
}

/// A rectangular frame of `w` wide bars between depths d0 and d1.
fn frame(k: &mut Kb, f: &Fr, u: [f32; 2], y: [f32; 2], w: f32, d: [f32; 2], m: &Mat) {
    bar(k, f, [u[0], u[0] + w], y, d, m);
    bar(k, f, [u[1] - w, u[1]], y, d, m);
    bar(k, f, [u[0] + w, u[1] - w], [y[1] - w, y[1]], d, m);
    bar(k, f, [u[0] + w, u[1] - w], [y[0], y[0] + w], d, m);
}

/// A frame member: a full bar on small buildings, a flat strip where hundreds of windows share the budget.
fn rail(k: &mut Kb, lite: bool, f: &Fr, u: [f32; 2], y: [f32; 2], d: [f32; 2], m: &Mat) {
    if lite {
        panel(k, f, u, y, d[1], m);
    } else {
        bar(k, f, u, y, d, m);
    }
}

fn sash_frame(k: &mut Kb, lite: bool, f: &Fr, u: [f32; 2], y: [f32; 2], w: f32, d: [f32; 2], m: &Mat) {
    rail(k, lite, f, [u[0], u[0] + w], y, d, m);
    rail(k, lite, f, [u[1] - w, u[1]], y, d, m);
    rail(k, lite, f, [u[0] + w, u[1] - w], [y[1] - w, y[1]], d, m);
    rail(k, lite, f, [u[0] + w, u[1] - w], [y[0], y[0] + w], d, m);
}

/// Door leaves (one or a pair) filling u x y at depth d.
fn leaves(k: &mut Kb, st: &Style, f: &Fr, u: [f32; 2], y: [f32; 2], d: f32) {
    let n = if u[1] - u[0] > 1.35 { 2 } else { 1 };
    let w = (u[1] - u[0]) / n as f32;
    for i in 0..n {
        let (a, b) = (u[0] + i as f32 * w + 0.008, u[0] + (i + 1) as f32 * w - 0.008);
        let dm = Mat { layer: ((w * 10.0).round() as u32).min(255), ..st.door };
        let h = y[1] - y[0];
        let (ua, ub) = if i == 0 { (0.0, w) } else { (w, 0.0) };
        k.quad_uv([f.at(a, y[0], d), f.at(b, y[0], d), f.at(b, y[1], d), f.at(a, y[1], d)], [[ua, 0.0], [ub, 0.0], [ub, h], [ua, h]], f.n, &dm, [0.85, 0.85, 1.0, 1.0]);
        // a pull or knob on the closing edge
        let hu = if n == 2 { if i == 0 { b - 0.1 } else { a + 0.1 } } else { b - 0.12 };
        slab(k, f, [hu - 0.02, hu + 0.02], [y[0] + 0.95, y[0] + 1.12], [d, d + 0.05], &Mat::new(M_METAL, [0.75, 0.68, 0.45]));
    }
    if n == 2 {
        panel(k, f, [u[0], u[1]], [y[0], y[1]], d - 0.02, &Mat::new(M_PAINT, [0.05, 0.05, 0.05]));
    }
}

/// Reveals round a hole of depth `rev`: jambs, head (curved or flat) and the sill or threshold.
fn reveals(k: &mut Kb, f: &Fr, o: &Op, rev: f32, m: &Mat, sill: Option<&Mat>, seg: usize) {
    let ys = o.y1 - o.arch;
    for (u, s) in [(o.u0, 1.0f32), (o.u1, -1.0)] {
        k.quad_uv([f.at(u, o.y0, 0.0), f.at(u, o.y0, -rev), f.at(u, ys, -rev), f.at(u, ys, 0.0)], [[0.0, o.y0], [rev, o.y0], [rev, ys], [0.0, ys]], f.t * s, m, [0.85, 0.55, 0.55, 0.85]);
    }
    let c = head_curve(o, seg, 0.0);
    for w in c.windows(2) {
        let ((ua, ya), (ub, yb)) = (w[0], w[1]);
        let nn = (f.t * (yb - ya) - Vec3::Y * (ub - ua)).normalize();
        k.quad_uv([f.at(ua, ya, 0.0), f.at(ub, yb, 0.0), f.at(ub, yb, -rev), f.at(ua, ya, -rev)], [[ua, 0.0], [ub, 0.0], [ub, rev], [ua, rev]], nn, m, [0.75, 0.75, 0.45, 0.45]);
        if o.arch > 0.0 {
            // the wall above the curve, up to the square head of the hole
            k.quad_uv([f.at(ua, ya, 0.0), f.at(ub, yb, 0.0), f.at(ub, o.y1, 0.0), f.at(ua, o.y1, 0.0)], [[ua, ya], [ub, yb], [ub, o.y1], [ua, o.y1]], f.n, m, [1.0; 4]);
        }
    }
    if let Some(sm) = sill {
        k.quad_uv([f.at(o.u0, o.y0, 0.0), f.at(o.u1, o.y0, 0.0), f.at(o.u1, o.y0, -rev), f.at(o.u0, o.y0, -rev)], [[o.u0, 0.0], [o.u1, 0.0], [o.u1, rev], [o.u0, rev]], Vec3::Y, sm, [1.0, 1.0, 0.7, 0.7]);
    }
}

/// A raised band following the head of an arch: archivolt.
fn archivolt(k: &mut Kb, f: &Fr, o: &Op, w: f32, out: f32, m: &Mat, seg: usize) {
    let (a, b) = (head_curve(o, seg, 0.0), head_curve(o, seg, w));
    for i in 0..a.len() - 1 {
        let (p0, p1, q0, q1) = (a[i], a[i + 1], b[i], b[i + 1]);
        k.quad_uv([f.at(p0.0, p0.1, out), f.at(p1.0, p1.1, out), f.at(q1.0, q1.1, out), f.at(q0.0, q0.1, out)], [[p0.0, p0.1], [p1.0, p1.1], [q1.0, q1.1], [q0.0, q0.1]], f.n, m, [1.0; 4]);
        for (s, (x, y)) in [(1.0f32, (q0, q1)), (-1.0, (p0, p1))] {
            let nn = (Vec3::Y * (y.0 - x.0) - f.t * (y.1 - x.1)).normalize_or(Vec3::Y) * s;
            k.quad_uv([f.at(x.0, x.1, 0.0), f.at(y.0, y.1, 0.0), f.at(y.0, y.1, out), f.at(x.0, x.1, out)], [[0.0, 0.0], [0.3, 0.0], [0.3, out], [0.0, out]], nn, m, [0.9; 4]);
        }
    }
}

fn opening(k: &mut Kb, st: &Style, f: &Fr, o: &Op, m: &Mat) {
    let (w, h) = (o.u1 - o.u0, o.y1 - o.y0);
    let (u, y) = ([o.u0, o.u1], [o.y0, o.y1]);
    let seg = if o.arch <= 0.0 { 1 } else if st.lite { 6 } else if w > 2.5 { 12 } else { 8 };
    let rev = match o.kind {
        K::Void(d) => d,
        K::Garage | K::Roller => 0.2,
        K::Door => st.reveal.max(0.14),
        _ => st.reveal,
    };
    let has_sill = !matches!(o.kind, K::Door | K::GlassDoor | K::Garage | K::Roller | K::Void(_));
    // an open arch upstairs needs its floor
    let floor = matches!(o.kind, K::Void(d) if d > 0.25) && o.y0 > 0.2;
    reveals(k, f, o, rev, m, if has_sill || floor { Some(&st.sill) } else { None }, seg);
    let ys = o.y1 - o.arch;
    let gd = -rev + 0.03;
    let bars = |k: &mut Kb, cols: i32, rows: i32, a: [f32; 2], b: [f32; 2], bw: f32, fm: &Mat| {
        // glazing bars: flat strips just in front of the pane
        for c in 1..cols {
            let x = a[0] + (a[1] - a[0]) * c as f32 / cols as f32;
            panel(k, f, [x - bw * 0.5, x + bw * 0.5], b, gd + 0.018, fm);
        }
        for r in 1..rows {
            let x = b[0] + (b[1] - b[0]) * r as f32 / rows as f32;
            panel(k, f, a, [x - bw * 0.5, x + bw * 0.5], gd + 0.02, fm);
        }
    };
    match o.kind {
        K::Void(_) => return,
        K::Win | K::Strip => {
            let fw = if o.kind == K::Strip { 0.05 } else { 0.06 };
            let fm = st.frame;
            if st.sash == Sash::Shoji {
                panel(k, f, u, y, gd, &Mat::new(M_PLASTER, [0.93, 0.91, 0.85]));
                bars(k, ((w / 0.3).round() as i32).max(2), ((h / 0.4).round() as i32).max(2), u, y, 0.022, &fm);
                sash_frame(k, st.lite, f, u, y, 0.05, [gd, gd + 0.05], &fm);
            } else if o.kind == K::Strip {
                let n = (w / 3.0).round().max(1.0) as usize;
                let pw = w / n as f32;
                // tall glazing at street level is a shop, a lobby or a showroom: furnished as one and lit at night
                let shop = st.public && o.y0 < 0.8 && h > 1.6;
                k.show = o.show;
                for i in 0..n {
                    let a = o.u0 + i as f32 * pw;
                    if shop && o.show != 0 && o.show != 5 {
                        k.shop_pane(i, n);
                    }
                    glass(k, f, [a, a + pw], y, gd, st.glass_tint, shop);
                    if i > 0 {
                        rail(k, st.lite, f, [a - 0.035, a + 0.035], y, [gd, gd + 0.09], &fm);
                    }
                    if !st.lite {
                        panel(k, f, [a + pw * 0.5 - 0.02, a + pw * 0.5 + 0.02], y, gd + 0.02, &fm);
                    }
                }
                k.show = 0;
                sash_frame(k, st.lite, f, u, y, fw, [gd, gd + 0.06], &fm);
            } else {
                glass(k, f, u, y, gd, st.glass_tint, false);
                if o.arch > 0.0 {
                    rail(k, st.lite, f, [o.u0, o.u0 + fw], [o.y0, ys], [gd, gd + 0.06], &fm);
                    rail(k, st.lite, f, [o.u1 - fw, o.u1], [o.y0, ys], [gd, gd + 0.06], &fm);
                    rail(k, st.lite, f, [o.u0 + fw, o.u1 - fw], [o.y0, o.y0 + fw], [gd, gd + 0.06], &fm);
                    if st.sash != Sash::Lancet && o.arch > w * 0.3 {
                        rail(k, st.lite, f, [o.u0 + fw, o.u1 - fw], [ys - fw * 0.5, ys + fw * 0.5], [gd, gd + 0.05], &fm);
                    }
                } else {
                    sash_frame(k, st.lite, f, u, y, fw, [gd, gd + 0.06], &fm);
                }
                match st.sash {
                    Sash::Plain => {
                        if w > 1.25 {
                            let n = (w / 1.05).round().max(2.0) as usize;
                            for i in 1..n {
                                let x = o.u0 + w * i as f32 / n as f32;
                                rail(k, st.lite, f, [x - 0.03, x + 0.03], [o.y0, ys], [gd, gd + 0.05], &fm);
                            }
                        } else if h > 1.7 && o.arch <= 0.0 {
                            let t = o.y1 - 0.45;
                            rail(k, st.lite, f, [o.u0, o.u1], [t - 0.025, t + 0.025], [gd, gd + 0.05], &fm);
                        }
                    }
                    Sash::Sash => {
                        let t = o.y0 + (ys - o.y0) * 0.52;
                        rail(k, st.lite, f, [o.u0 + fw, o.u1 - fw], [t - 0.025, t + 0.025], [gd, gd + 0.05], &fm);
                        if w > 0.8 && !st.lite {
                            bars(k, 2, 1, u, [o.y0, ys], 0.03, &fm);
                        }
                    }
                    Sash::Small => {
                        let (cols, rows) = if st.lite { (2, 3) } else { (((w / 0.36).round() as i32).clamp(2, 4), (((ys - o.y0) / 0.42).round() as i32).clamp(2, 6)) };
                        let t = o.y0 + (ys - o.y0) * (rows / 2) as f32 / rows as f32;
                        bars(k, cols, rows, u, [o.y0, ys], 0.028, &fm);
                        if !st.lite {
                            rail(k, st.lite, f, [o.u0 + fw, o.u1 - fw], [t - 0.025, t + 0.025], [gd, gd + 0.045], &fm);
                        }
                    }
                    Sash::Leaded => {
                        let lead = Mat::new(M_METAL, [0.22, 0.22, 0.23]);
                        let (cols, rows) = if st.lite { (2, 3) } else { (((w / 0.17).round() as i32).clamp(3, 9), (((ys - o.y0) / 0.21).round() as i32).clamp(3, 9)) };
                        bars(k, cols, rows, u, [o.y0, ys], 0.014, &lead);
                        let n = (w / 0.55).round().max(2.0) as usize;
                        for i in 1..n {
                            let x = o.u0 + w * i as f32 / n as f32;
                            rail(k, st.lite, f, [x - 0.04, x + 0.04], [o.y0, ys], [gd, gd + 0.08], &fm);
                        }
                    }
                    Sash::Lancet => {
                        // stone mullions; the heads fill with simple bar tracery
                        let n = (w / 0.75).round().max(1.0) as usize;
                        let stone = st.sill;
                        for i in 1..n {
                            let x = o.u0 + w * i as f32 / n as f32;
                            rail(k, st.lite, f, [x - 0.05, x + 0.05], [o.y0, ys + o.arch * 0.45], [gd, gd + 0.12], &stone);
                        }
                        if n > 1 && !(st.lite && w < 2.0) {
                            let lw = w / n as f32;
                            for i in 0..n {
                                let sub = Op { u0: o.u0 + lw * i as f32 + 0.05, u1: o.u0 + lw * (i + 1) as f32 - 0.05, y0: o.y0, y1: ys + lw * 0.55, kind: K::Win, arch: lw * 0.7, pointed: true, hood: 9, show: 0 };
                                archivolt(k, &f.shift(0.0, gd), &sub, 0.07, 0.1, &stone, if st.lite { 3 } else { 6 });
                            }
                            let rc = f.at(o.c(), ys + o.arch * 0.52, gd);
                            ring(k, rc, f.t, Vec3::Y, f.n, (w * 0.17).min(o.arch * 0.28), 0.07, 0.1, 10, &stone);
                        }
                        let rows = ((ys - o.y0) / 0.9).round().max(1.0) as i32;
                        bars(k, 1, rows, u, [o.y0, ys], 0.03, &Mat::new(M_METAL, [0.2, 0.2, 0.2]));
                    }
                    Sash::Shoji => {}
                }
            }
        }
        K::Door => {
            let dy = if h > 2.5 && o.arch <= 0.0 { o.y1 - (h * 0.18).max(0.38) } else if o.arch > 0.0 && ys - o.y0 > 1.9 { ys } else { o.y1 };
            leaves(k, st, f, u, [o.y0, dy], gd);
            if dy < o.y1 - 0.05 {
                // fanlight
                glass(k, f, u, [dy, o.y1], gd, st.glass_tint, false);
                bar(k, f, u, [dy - 0.04, dy + 0.06], [gd, gd + 0.08], &st.frame);
                let n = if w > 1.3 { 4 } else { 3 };
                bars(k, n, 1, u, [dy, o.y1 - o.arch * 0.3], 0.03, &st.frame);
            }
            for a in [[o.u0, o.u0 + 0.06], [o.u1 - 0.06, o.u1]] {
                bar(k, f, a, [o.y0, ys], [gd, gd + 0.07], &st.frame);
            }
        }
        K::GlassDoor => {
            let n = (w / 1.0).round().max(1.0) as usize;
            let dw = w / n as f32;
            let head = if h > 2.6 { o.y0 + 2.25 } else { o.y1 };
            for i in 0..n {
                let a = o.u0 + i as f32 * dw;
                k.show = o.show;
                if o.show != 0 && o.show != 5 {
                    k.shop_pane(i, n);
                }
                glass(k, f, [a, a + dw], [o.y0, head], gd, st.glass_tint, true);
                k.show = 0;
                frame(k, f, [a, a + dw], [o.y0, head], 0.05, [gd, gd + 0.05], &st.frame);
                let hu = if i % 2 == 0 { a + dw - 0.12 } else { a + 0.12 };
                bar(k, f, [hu - 0.015, hu + 0.015], [o.y0 + 0.7, o.y0 + 1.6], [gd + 0.05, gd + 0.09], &Mat::new(M_METAL, [0.8, 0.8, 0.82]));
            }
            if head < o.y1 {
                // (the light over a shop's door shows its ceiling, as in a hall)
                k.show = if o.show == 0 { 0 } else { 5 };
                glass(k, f, u, [head, o.y1], gd, st.glass_tint, true);
                k.show = 0;
                bar(k, f, u, [head - 0.05, head + 0.05], [gd, gd + 0.08], &st.frame);
            }
        }
        K::Garage => {
            let pm = st.trim;
            let n = (h / 0.55).round().max(3.0) as usize;
            let ph = h / n as f32;
            panel(k, f, u, y, -rev, &Mat::new(M_PAINT, [0.12, 0.12, 0.12]));
            for i in 0..n {
                slab(k, f, [o.u0 + 0.02, o.u1 - 0.02], [o.y0 + i as f32 * ph + 0.012, o.y0 + (i + 1) as f32 * ph - 0.012], [-rev, -rev + 0.05], &pm);
            }
            // a row of lights in the second section from the top
            let y = o.y0 + (n - 1) as f32 * ph;
            let np = (w / 0.6).round().max(2.0) as usize;
            for i in 0..np {
                let a = o.u0 + w * (i as f32 + 0.18) / np as f32;
                let b = o.u0 + w * (i as f32 + 0.82) / np as f32;
                glass(k, f, [a, b], [y + ph * 0.22, y + ph * 0.78], -rev + 0.055, st.glass_tint, false);
            }
        }
        K::Roller => {
            let rm = Mat::new(M_METAL, [0.6, 0.62, 0.64]);
            let n = (h / 0.32).round() as usize;
            for i in 0..n {
                let a = o.y0 + h * i as f32 / n as f32;
                slab(k, f, u, [a, a + h / n as f32 - 0.03], [-rev, -rev + 0.05], &rm);
            }
            panel(k, f, u, y, -rev, &Mat::new(M_METAL, [0.3, 0.31, 0.32]));
        }
        K::Louvre => {
            let lm = if st.age == Age::Old || st.sash == Sash::Lancet { Mat::new(M_WOOD, [0.3, 0.26, 0.2]) } else { st.trim };
            panel(k, f, u, y, gd, &Mat::new(M_PAINT, [0.04, 0.04, 0.04]));
            let n = ((ys + o.arch * 0.6 - o.y0) / 0.22).floor().max(2.0) as usize;
            for i in 0..n {
                let a = o.y0 + (ys + o.arch * 0.6 - o.y0) * i as f32 / n as f32;
                k.quad_uv([f.at(o.u0, a, gd + 0.13), f.at(o.u1, a, gd + 0.13), f.at(o.u1, a + 0.17, gd + 0.01), f.at(o.u0, a + 0.17, gd + 0.01)], [[0.0, 0.0], [w, 0.0], [w, 0.2], [0.0, 0.2]], (f.n + Vec3::Y * 0.8).normalize(), &lm, [0.9; 4]);
            }
        }
    }
    if o.hood == 9 {
        return;
    }
    surround(k, st, f, o, rev, seg);
}

/// Sills, lintels, architraves and shutters round an opening.
fn surround(k: &mut Kb, st: &Style, f: &Fr, o: &Op, _rev: f32, seg: usize) {
    let (w, ys) = (o.u1 - o.u0, o.y1 - o.arch);
    let door = matches!(o.kind, K::Door | K::GlassDoor);
    let win = matches!(o.kind, K::Win | K::Strip | K::Louvre);
    if win {
        slab(k, f, [o.u0 - 0.06, o.u1 + 0.06], [o.y0 - 0.08, o.y0], [0.0, 0.07], &st.sill);
    }
    if matches!(o.kind, K::Garage | K::Roller) {
        if st.surround == Trim::Casing {
            for a in [[o.u0 - 0.12, o.u0], [o.u1, o.u1 + 0.12]] {
                slab(k, f, a, [o.y0, o.y1 + 0.14], [0.0, 0.03], &st.trim);
            }
            slab(k, f, [o.u0, o.u1], [o.y1, o.y1 + 0.14], [0.0, 0.03], &st.trim);
        }
        return;
    }
    let sm = st.sill;
    match st.surround {
        Trim::None | Trim::Sill => {}
        Trim::Lintel | Trim::Key if o.arch > 0.0 => archivolt(k, f, o, 0.2, 0.03, &if st.surround == Trim::Key { Mat { layer: 3, ..st.wall_mat } } else { sm }, seg),
        Trim::Lintel => slab(k, f, [o.u0 - 0.12, o.u1 + 0.12], [o.y1, o.y1 + 0.24], [0.0, 0.03], &sm),
        Trim::Key => {
            // splayed flat arch of rubbed bricks, a stone key in the middle
            let bm = Mat { layer: 3, ..st.wall_mat };
            let p = |u: f32, y: f32, d: f32| f.at(u, y, d);
            let (a, b, t) = (o.u0, o.u1, o.y1 + 0.26);
            k.quad_uv([p(a, o.y1, 0.02), p(b, o.y1, 0.02), p(b + 0.12, t, 0.02), p(a - 0.12, t, 0.02)], [[a, 0.0], [b, 0.0], [b + 0.12, 0.26], [a - 0.12, 0.26]], f.n, &bm, [1.0; 4]);
            slab(k, f, [o.c() - 0.08, o.c() + 0.08], [o.y1, t + 0.05], [0.0, 0.042], &sm);
        }
        Trim::Casing => {
            for a in [[o.u0 - 0.1, o.u0], [o.u1, o.u1 + 0.1]] {
                slab(k, f, a, [o.y0 - if door { 0.0 } else { 0.08 }, o.y1], [0.0, 0.03], &st.trim);
            }
            slab(k, f, [o.u0 - 0.14, o.u1 + 0.14], [o.y1, o.y1 + 0.14], [0.0, 0.05], &st.trim);
        }
        Trim::Surround => {
            for a in [[o.u0 - 0.14, o.u0], [o.u1, o.u1 + 0.14]] {
                slab(k, f, a, [o.y0, ys], [0.0, 0.04], &sm);
            }
            if o.arch > 0.0 {
                archivolt(k, f, o, 0.14, 0.04, &sm, seg);
            } else {
                slab(k, f, [o.u0 - 0.14, o.u1 + 0.14], [o.y1, o.y1 + 0.16], [0.0, 0.04], &sm);
            }
        }
    }
    let ty = o.y1 + 0.16;
    if o.hood == 1 || o.hood == 2 {
        slab(k, f, [o.u0 - 0.24, o.u1 + 0.24], [ty, ty + 0.1], [0.0, 0.2], &sm);
        for a in [o.u0 - 0.14, o.u1 + 0.04] {
            slab(k, f, [a, a + 0.1], [ty - 0.26, ty], [0.0, 0.14], &sm);
        }
    }
    if o.hood == 2 {
        tympanum(k, f, [o.u0 - 0.24, o.u1 + 0.24], ty + 0.1, w * 0.26, 0.18, &sm, &sm);
    }
    if let (Some(sh), K::Win, true) = (st.shutter, o.kind, o.arch <= 0.0 && w < 1.9 && w * 2.0 + 0.2 < st.bay) {
        for a in [[o.u0 - w * 0.5 - 0.02, o.u0 - 0.02], [o.u1 + 0.02, o.u1 + w * 0.5 + 0.02]] {
            slab(k, f, a, [o.y0, o.y1], [0.0, 0.045], &sh);
        }
    }
}

/// A small triangular pediment lying on a wall: raking mouldings and the field between.
#[allow(clippy::too_many_arguments)]
fn tympanum(k: &mut Kb, f: &Fr, u: [f32; 2], y: f32, h: f32, d: f32, field: &Mat, m: &Mat) {
    let c = (u[0] + u[1]) * 0.5;
    let half = (u[1] - u[0]) * 0.5;
    k.tri_uv([f.at(u[0], y, d * 0.5), f.at(u[1], y, d * 0.5), f.at(c, y + h, d * 0.5)], [[u[0], y], [u[1], y], [c, y + h]], f.n, field);
    let th = (half * 0.09).clamp(0.05, 0.5);
    for s in [-1.0f32, 1.0] {
        let e = c + s * half;
        // raking cornice as a sheared box: front, top and underside
        let p = |a: f32, b: f32, dd: f32| f.at(e + (c - e) * a, y + h * a + b, dd);
        k.quad_uv([p(0.0, 0.0, d), p(1.0, 0.0, d), p(1.0, th, d), p(0.0, th, d)], [[0.0, 0.0], [half, 0.0], [half, th], [0.0, th]], f.n, m, [1.0; 4]);
        let nn = (f.t * s * h + Vec3::Y * half).normalize();
        k.quad_uv([p(0.0, th, 0.0), p(1.0, th, 0.0), p(1.0, th, d), p(0.0, th, d)], [[0.0, 0.0], [half, 0.0], [half, d], [0.0, d]], nn, m, [1.0; 4]);
        k.quad_uv([p(0.0, 0.0, 0.0), p(1.0, 0.0, 0.0), p(1.0, 0.0, d), p(0.0, 0.0, d)], [[0.0, 0.0], [half, 0.0], [half, d], [0.0, d]], -nn, m, [0.6; 4]);
        k.quad_uv([p(0.0, 0.0, 0.0), p(0.0, 0.0, d), p(0.0, th, d), p(0.0, th, 0.0)], [[0.0, 0.0], [d, 0.0], [d, th], [0.0, th]], f.t * s, m, [1.0; 4]);
    }
}

/// A raised ring in the plane of `t` and `up` (rose windows, clock bezels).
#[allow(clippy::too_many_arguments)]
fn ring(k: &mut Kb, c: Vec3, t: Vec3, up: Vec3, n: Vec3, r: f32, w: f32, out: f32, seg: usize, m: &Mat) {
    let dir = |i: usize| {
        let a = i as f32 / seg as f32 * TAU;
        t * a.cos() + up * a.sin()
    };
    for i in 0..seg {
        let (a, b) = (dir(i), dir(i + 1));
        let mid = (a + b).normalize();
        let l = r * TAU / seg as f32;
        k.quad_uv([c + a * (r - w) + n * out, c + b * (r - w) + n * out, c + b * r + n * out, c + a * r + n * out], [[0.0, 0.0], [l, 0.0], [l, w], [0.0, w]], n, m, [1.0; 4]);
        k.quad_uv([c + a * r, c + b * r, c + b * r + n * out, c + a * r + n * out], [[0.0, 0.0], [l, 0.0], [l, out], [0.0, out]], mid, m, [0.9; 4]);
        k.quad_uv([c + a * (r - w), c + b * (r - w), c + b * (r - w) + n * out, c + a * (r - w) + n * out], [[0.0, 0.0], [l, 0.0], [l, out], [0.0, out]], -mid, m, [0.7; 4]);
    }
}

fn disc(k: &mut Kb, c: Vec3, t: Vec3, up: Vec3, n: Vec3, r: f32, seg: usize, m: &Mat) {
    let dir = |i: usize| {
        let a = i as f32 / seg as f32 * TAU;
        (t * a.cos() + up * a.sin()) * r
    };
    for i in 0..seg {
        let (a, b) = (dir(i), dir(i + 1));
        k.tri_uv([c, c + a, c + b], [[0.0, 0.0], [a.dot(t), a.dot(up)], [b.dot(t), b.dot(up)]], n, m);
    }
}

/// A clock on a wall: white face, bezel, hour marks and hands.
fn clock(k: &mut Kb, f: &Fr, u: f32, y: f32, r: f32) {
    let c = f.at(u, y, 0.0);
    disc(k, c + f.n * 0.05, f.t, Vec3::Y, f.n, r, 20, &Mat::new(M_PAINT, [0.95, 0.94, 0.88]));
    let dark = Mat::new(M_METAL, [0.12, 0.12, 0.13]);
    ring(k, c, f.t, Vec3::Y, f.n, r * 1.1, r * 0.13, 0.12, 20, &dark);
    let hand = |k: &mut Kb, a: f32, l0: f32, l: f32, w: f32| {
        let d = f.t * a.sin() + Vec3::Y * a.cos();
        let s = f.t * a.cos() - Vec3::Y * a.sin();
        let o = c + f.n * 0.07;
        k.quad_uv([o + d * l0 - s * w, o + d * l0 + s * w, o + d * l + s * w, o + d * l - s * w], [[0.0, 0.0], [w, 0.0], [w, l], [0.0, l]], f.n, &dark, [1.0; 4]);
    };
    for i in 0..12 {
        hand(k, i as f32 / 12.0 * TAU, r * 0.78, r * 0.93, r * 0.03);
    }
    hand(k, 5.2, -r * 0.1, r * 0.55, r * 0.045);
    hand(k, 0.9, -r * 0.1, r * 0.8, r * 0.03);
}

// ------------------------------------------------------------------ masses

/// What one face of a mass carries.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Fa {
    Win,
    /// windows, and the building's front door at x = 0
    Front,
    /// a shop front across the ground floor (door at x = 0), windows above
    Shop,
    /// wall without openings
    Blind,
    /// no wall at all: another mass stands here
    Skip,
    /// windows on the upper floors only
    Upper,
    /// round-headed arcade on the ground floor
    Arcade,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Roof {
    None,
    Flat,
    Gable,
    Hip,
    Shed,
    Gambrel,
    Mansard,
    /// concave tiled roof with lifted corners
    Asian,
}

/// One rectangular volume: footprint, floors, faces (front, right, back, left) and a roof.
#[derive(Clone)]
struct Mass {
    x: [f32; 2],
    z: [f32; 2],
    y0: f32,
    floors: u32,
    fh: f32,
    faces: [Fa; 4],
    roof: Roof,
    /// height of the roof above the eaves; 0 picks a pitch for the material
    rise: f32,
    /// ridge along x (None: along the longer side)
    along_x: Option<bool>,
    /// height of the parapet on flat roofs
    parapet: f32,
    /// where an addition stands against the back wall (x range, height): no windows open into it
    behind: Option<([f32; 2], f32)>,
}

impl Mass {
    fn new(x: [f32; 2], z: [f32; 2], floors: u32, fh: f32, roof: Roof) -> Mass {
        Mass { x, z, y0: 0.0, floors, fh, faces: [Fa::Win; 4], roof, rise: 0.0, along_x: None, parapet: 0.9, behind: None }
    }
    fn faces(mut self, f: [Fa; 4]) -> Mass {
        self.faces = f;
        self
    }
    fn rise(mut self, r: f32) -> Mass {
        self.rise = r;
        self
    }
    fn ridge_x(mut self, a: bool) -> Mass {
        self.along_x = Some(a);
        self
    }
    fn behind(mut self, x: [f32; 2], h: f32) -> Mass {
        self.behind = Some((x, h));
        self
    }
    fn up(mut self, y: f32) -> Mass {
        self.y0 = y;
        self
    }
    fn parapet(mut self, p: f32) -> Mass {
        self.parapet = p;
        self
    }
    fn w(&self) -> f32 {
        self.x[1] - self.x[0]
    }
    fn d(&self) -> f32 {
        self.z[1] - self.z[0]
    }
    fn cx(&self) -> f32 {
        (self.x[0] + self.x[1]) * 0.5
    }
    fn cz(&self) -> f32 {
        (self.z[0] + self.z[1]) * 0.5
    }
    fn top(&self) -> f32 {
        self.y0 + self.floors as f32 * self.fh
    }
    fn walls(&self) -> [(Fr, f32); 4] {
        walls_of(self.x[0], self.x[1], self.z[0], self.z[1])
    }
    fn is_x(&self) -> bool {
        self.along_x.unwrap_or(self.w() >= self.d())
    }
}

/// Bay centres along a wall: margins at the ends, an odd number of bays when a door sits in the middle.
fn bays(len: f32, bay: f32, odd: bool) -> (Vec<f32>, f32) {
    if len < 1.9 {
        return (vec![], 0.0);
    }
    let margin = (bay * 0.22).min(len * 0.08);
    let run = len - 2.0 * margin;
    let mut n = ((run / bay).round() as usize).max(1);
    if odd && n % 2 == 0 {
        n = if run / (n + 1) as f32 > 1.6 { n + 1 } else { n - 1 };
    }
    let bw = run / n as f32;
    ((0..n).map(|i| margin + (i as f32 + 0.5) * bw).collect(), bw)
}

/// Window size on a floor: (width, height, sill). Classical fronts are tallest on the first floor.
fn win_size(st: &Style, fl: u32, floors: u32, fh: f32, bw: f32) -> (f32, f32, f32) {
    let w = st.win_w.min(bw - 0.45);
    let mut h = st.win_h.min(fh - st.sill_h - 0.35);
    let mut sill = st.sill_h;
    if st.graded && floors >= 3 {
        if fl == 1 {
            h = (st.win_h * 1.2).min(fh - 0.55 - 0.4);
            sill = 0.55;
        } else if fl + 1 == floors {
            h = (st.win_h * 0.68).min(fh - 1.3);
            sill = 0.95;
        }
    }
    if st.cornice >= 1 && fl + 1 == floors {
        // clear of the cornice
        h = h.min(fh - sill - 0.72);
    }
    (w, h, sill)
}

/// A garage door, or a wide window where the floor stands too high above the drive to roll a car in.
fn garage_op(st: &Style, c: f32, w: f32, y0: f32, h: f32) -> Op {
    if st.door_drop > 1.1 { Op::new(K::Win, c, w * 0.72, y0 + 0.75, (h - 0.75).min(1.45)) } else { Op::new(K::Garage, c, w, y0, h) }
}

/// The usual openings of one face, floor by floor.
fn face_ops(st: &Style, s: &KitSpec, m: &Mass, f: &Fr, len: f32, fa: Fa, r: &mut R) -> Vec<Op> {
    let mut ops = vec![];
    if matches!(fa, Fa::Blind | Fa::Skip) {
        return ops;
    }
    let front = matches!(fa, Fa::Front | Fa::Shop);
    let door_u = f.u_of(Vec3::ZERO);
    let has_door = front && door_u > 0.8 && door_u < len - 0.8;
    let (cs, bw) = bays(len, st.bay, front);
    let house = s.category == "residential";
    for fl in 0..m.floors {
        let y = m.y0 + fl as f32 * m.fh;
        if fl == 0 && (fa == Fa::Upper || fa == Fa::Shop) {
            continue;
        }
        if fl == 0 && fa == Fa::Arcade {
            for c in &cs {
                ops.push(Op::new(K::Void(1.2), *c, bw - 0.7, y + 0.06, (m.fh - 0.5).min(4.5)).arched(1.0, st.pointed));
            }
            continue;
        }
        if fl == 0 && has_door {
            let (dw, dh) = door_size(s, st, m.fh);
            let kind = if !house && matches!(st.age, Age::Modern | Age::Future) { K::GlassDoor } else { K::Door };
            let mut d = Op::new(kind, door_u, dw, y, dh);
            if st.arch > 0.5 {
                d = d.arched(1.0, st.pointed);
            }
            if st.surround == Trim::Surround && kind == K::Door {
                d = d.hood(if st.cornice == 2 { 2 } else { 1 });
            }
            ops.push(d);
        }
        let (w, h, sill) = win_size(st, fl, m.floors, m.fh, bw);
        if w < 0.35 || h < 0.35 {
            continue;
        }
        for (i, c) in cs.iter().enumerate() {
            if fl == 0 && has_door && (c - door_u).abs() < door_size(s, st, m.fh).0 * 0.5 + w * 0.5 + 0.3 {
                continue;
            }
            // side and back walls of houses are irregular: a stair, a chimney breast, a small bathroom light
            let mut op = Op::new(K::Win, *c, w, y + sill, h);
            if house && !front && !st.graded && st.age != Age::Future {
                let q = r.f();
                if q < 0.16 && cs.len() > 1 {
                    continue;
                }
                if q < 0.3 && h > 0.9 {
                    op = Op::new(K::Win, *c, (w * 0.6).max(0.5), y + sill + h * 0.38, h * 0.62);
                }
            }
            if st.arch > 0.0 {
                op = op.arched(st.arch, st.pointed);
            }
            if front && st.graded && fl == 1 && st.surround != Trim::Key && m.floors >= 3 {
                op = op.hood(if i % 2 == 0 && st.cornice == 2 && !house { 2 } else { 1 });
            }
            ops.push(op);
        }
    }
    if let (Some((x, h)), true) = (m.behind, f.n.z > 0.5) {
        ops.retain(|o| {
            let (a, b) = (f.at(o.u1, 0.0, 0.0).x, f.at(o.u0, 0.0, 0.0).x);
            o.y0 > h || b < x[0] - 0.25 || a > x[1] + 0.25
        });
    }
    ops
}

fn door_size(s: &KitSpec, st: &Style, fh: f32) -> (f32, f32) {
    let house = s.category == "residential";
    let big = s.w * s.d > 350.0;
    let modern = matches!(st.age, Age::Modern | Age::Future);
    match (house, modern, big) {
        (true, true, _) => (1.0, 2.15),
        (true, false, _) => if st.age == Age::Old { (1.0, 1.95) } else { (1.05, 2.65f32.min(fh - 0.35)) },
        (false, true, false) => (1.9, 2.3),
        (false, true, true) => (3.6, 2.9f32.min(fh - 0.4)),
        (false, false, false) => (1.4, 2.6f32.min(fh - 0.3)),
        (false, false, true) => (2.2, 3.4f32.min(fh - 0.4)),
    }
}

fn mass(k: &mut Kb, st: &Style, s: &KitSpec, m: &Mass, r: &mut R) {
    let ws = m.walls();
    let top = m.top();
    for (i, (f, len)) in ws.iter().enumerate() {
        if m.faces[i] == Fa::Skip {
            continue;
        }
        let ops = face_ops(st, s, m, f, *len, m.faces[i], r);
        if m.faces[i] == Fa::Shop {
            shop_wall(k, st, s, m, f, *len, &ops, r);
        } else {
            // (where the next wall stands in the open, this one's edge is worn round)
            let open = |j: usize| m.faces[j] != Fa::Skip && !(st.party && j % 2 == 1);
            let round = [open(i) && open((i + 3) % 4), open(i) && open((i + 1) % 4)];
            wall_round(k, st, f, *len, m.y0, top, &ops, &st.wall_mat, round);
        }
        if !matches!(m.faces[i], Fa::Arcade | Fa::Blind) || (m.faces[i] == Fa::Blind && !st.party) {
            clutter(k, st, s, m, f, *len, i, &ops);
        }
        if m.faces[i] == Fa::Arcade {
            // the wall behind the arches
            let (cs, bw) = bays(*len, st.bay, false);
            let g = f.shift(0.0, -1.2);
            for (j, c) in cs.iter().enumerate() {
                let hw = (bw - 0.7) * 0.5;
                panel(k, &g, [c - hw, c + hw], [m.y0, m.y0 + m.fh - 0.4], 0.0, &st.wall_mat);
                if j % 2 == cs.len() / 2 % 2 {
                    leaves(k, st, &g, [c - 0.5, c + 0.5], [m.y0 + 0.06, m.y0 + 2.15], 0.03);
                }
            }
        }
        face_trim(k, st, m, f, *len, i);
    }
    corner_trim(k, st, m);
    roof(k, st, s, m, r);
}

/// What builders, plumbers and electricians have hung on a wall over the years: air bricks, vents, meters and their
/// conduits, soil pipes, cables, air conditioners, dishes, a lamp, a letter box and a number at the door. Placed where
/// no window is, by a random stream of its own, so that the building itself stays as it was.
#[allow(clippy::too_many_arguments)]
fn clutter(k: &mut Kb, st: &Style, s: &KitSpec, m: &Mass, f: &Fr, len: f32, side: usize, ops: &[Op]) {
    // (a big building reads by its masses: past a budget it goes without)
    let budget = if s.w * s.d > 2500.0 { 3_000 } else { 14_000 };
    if st.age == Age::Old || st.asian || len < 2.5 || s.region.is_empty() || k.m.triangles() > budget {
        return;
    }
    let mut r = R(s.seed.wrapping_mul(0xD134_2543_DE82_EF95) ^ ((side as u64 + 1) << 32) ^ (((m.x[0] + m.z[0] * 7.0) * 64.0) as i64 as u64) | 1);
    let (top, y0) = (m.top(), m.y0);
    let free = |u: [f32; 2], y: [f32; 2]| {
        u[0] > 0.3 && u[1] < len - 0.3 && y[1] < top - 0.3 && !ops.iter().any(|o| o.u0 - 0.32 < u[1] && o.u1 + 0.32 > u[0] && o.y0 - 0.12 < y[1] && o.y1 + 0.28 > y[0])
    };
    let front = side == 0;
    let modern = st.age == Age::Modern;
    let shop = m.faces[side] == Fa::Shop;
    let from = if shop { y0 + m.fh + 0.4 } else { y0 };
    let house = s.category == "residential";
    let iron = Mat::new(M_METAL, [0.16, 0.16, 0.17]);
    let grey = Mat::new(M_PAINT, [0.56, 0.57, 0.56]);
    let white = Mat::new(M_PAINT, [0.86, 0.86, 0.83]);
    let dark = Mat::new(M_PAINT, [0.05, 0.05, 0.05]);
    // a small louvred grille
    let grille = |k: &mut Kb, u: f32, y: f32, w: f32, h: f32, fm: &Mat| {
        slab(k, f, [u, u + w], [y, y + h], [0.0, 0.018], fm);
        let n = (h / 0.045).round().max(2.0) as usize;
        for i in 0..n {
            let a = y + 0.012 + (h - 0.024) * i as f32 / n as f32;
            panel(k, f, [u + 0.014, u + w - 0.014], [a, a + 0.018], 0.0195, &dark);
        }
    };
    // air bricks near the ground
    if y0 < 0.1 && !shop && matches!(st.wall, WallKind::Brick | WallKind::Stone | WallKind::Plaster) {
        let clay = if st.wall == WallKind::Brick { Mat::new(M_BRICK, [0.42, 0.25, 0.19]).layer(3) } else { grey };
        let n = (len / 3.6).floor().max(1.0) as usize;
        for i in 0..n {
            let u = len * (i as f32 + 0.5) / n as f32 + r.range(-0.5, 0.5);
            if free([u - 0.05, u + 0.28], [y0 + 0.16, y0 + 0.32]) {
                grille(k, u, y0 + 0.17, 0.225, 0.075 * 1.9, &clay);
            }
        }
    }
    // kitchen and bathroom vents upstairs
    if !front || r.chance(0.3) {
        for fl in 0..m.floors.min(6) {
            let (u, y) = (r.range(0.5, len - 0.8), y0 + fl as f32 * m.fh + r.range(1.9, 2.3).min(m.fh - 0.5));
            if y > from && r.chance(0.6) && free([u, u + 0.2], [y, y + 0.2]) {
                grille(k, u, y, 0.17, 0.17, if modern { &white } else { &iron });
            }
        }
    }
    // the soil pipe up the back, its branch and its brackets
    if side == 2 && !matches!(st.age, Age::Future | Age::Classic) {
        for _ in 0..6 {
            let u = r.range(0.6, len - 0.7);
            if ops.iter().all(|o| o.u0 - 0.2 > u + 0.06 || o.u1 + 0.2 < u - 0.06) {
                let pm = if modern { grey } else { iron };
                bar(k, f, [u - 0.055, u + 0.055], [y0, top - 0.25], [0.03, 0.14], &pm);
                let mut y = y0 + 1.0;
                while y < top - 0.6 {
                    slab(k, f, [u - 0.085, u + 0.085], [y, y + 0.05], [0.0, 0.15], &pm);
                    y += 1.8;
                }
                break;
            }
        }
    }
    if !modern {
        // iron tie plates of old walls that were pulled straight again
        if st.wall == WallKind::Brick && m.floors >= 2 && r.chance(0.35) {
            for i in 0..2 {
                let (u, y) = (len * (0.3 + 0.4 * i as f32), y0 + m.fh - 0.12);
                if free([u - 0.15, u + 0.15], [y - 0.15, y + 0.15]) {
                    ring(k, f.at(u, y, 0.0), f.t, Vec3::Y, f.n, 0.15, 0.05, 0.03, 10, &iron);
                    slab(k, f, [u - 0.03, u + 0.03], [y - 0.12, y + 0.12], [0.0, 0.035], &iron);
                }
            }
        }
    } else if y0 < 0.1 {
        // the meters, and the conduit that feeds them
        let near = if r.chance(0.5) { 0.45 } else { len - 1.0 };
        if side == 1 || side == 3 || (front && st.party && !shop) {
            if free([near, near + 0.4], [y0 + 0.9, y0 + 1.6]) {
                slab(k, f, [near, near + 0.36], [y0 + 1.0, y0 + 1.5], [0.0, 0.17], &grey);
                panel(k, f, [near + 0.05, near + 0.31], [y0 + 1.2, y0 + 1.42], 0.172, &dark);
                if ops.iter().all(|o| o.u0 - 0.05 > near + 0.2 || o.u1 + 0.05 < near + 0.16) {
                    bar(k, f, [near + 0.165, near + 0.195], [y0 + 1.5, top - 0.3], [0.0, 0.03], &grey);
                }
            }
        }
        // a telephone cable run along the floor line, tacked up by hand
        if r.chance(0.7) && !shop {
            let y = y0 + if m.floors > 1 { m.fh - 0.09 } else { m.fh - 0.45 };
            let n = (len / 1.6).ceil() as usize;
            if ops.iter().all(|o| o.y0 > y + 0.05 || o.y1 < y - 0.2) {
                for i in 0..n {
                    let (a, b) = (len * i as f32 / n as f32, len * (i + 1) as f32 / n as f32);
                    let (p, q) = (y + 0.018 * (i as f32 * 2.3).sin(), y + 0.018 * ((i + 1) as f32 * 2.3).sin());
                    k.beam(f.at(a, p, 0.012), f.at(b, q, 0.012), f.n, 0.014, 0.014, &dark);
                }
            }
        }
    }
    // air conditioners: many where it is hot or crowded, a few elsewhere, on the front only where people don't mind
    let hot = matches!(s.region.as_str(), "east_asia" | "south_asia" | "southeast_asia" | "middle_east" | "north_africa" | "latin_america" | "sub_saharan_africa" | "mediterranean");
    let share = if !modern || s.w * s.d > 1200.0 { 0.0 } else if hot { if front { 0.22 } else { 0.5 } } else if front { 0.0 } else if house { 0.10 } else { 0.25 };
    if share > 0.0 {
        for o in ops.iter().filter(|o| o.kind == K::Win && o.y0 > from) {
            let (w, h) = (0.82, 0.56);
            let u = if r.chance(0.5) { o.u1 + 0.36 } else { o.u0 - 0.36 - w };
            let y = o.y0 + r.range(-0.35, 0.1);
            if !r.chance(share) || !free([u, u + w], [y - 0.08, y + h]) {
                continue;
            }
            slab(k, f, [u, u + w], [y, y + h], [0.10, 0.40], &white);
            let c = f.at(u + w * 0.42, y + h * 0.5, 0.402);
            disc(k, c, f.t, Vec3::Y, f.n, 0.215, 14, &dark);
            for q in [0.21, 0.145, 0.08] {
                ring(k, c, f.t, Vec3::Y, f.n, q, 0.012, 0.006, 12, &grey);
            }
            for a in [u + 0.1, u + w - 0.14] {
                slab(k, f, [a, a + 0.04], [y - 0.05, y], [0.0, 0.40], &grey);
            }
            // the pipes to the room
            bar(k, f, [u + w - 0.09, u + w - 0.03], [y + h, y + h + 0.3], [0.0, 0.05], &white);
        }
    }
    // a dish
    if modern && house && r.chance(if front { 0.12 } else { 0.25 }) && m.floors >= 2 {
        let (u, y) = (if r.chance(0.5) { 0.7 } else { len - 0.7 }, top - 1.0);
        if free([u - 0.35, u + 0.35], [y - 0.4, y + 0.35]) {
            let c = f.at(u, y, 0.34);
            let n = (f.n + Vec3::Y * 0.55 + f.t * r.range(-0.5, 0.5)).normalize();
            let t = Vec3::Y.cross(n).normalize();
            disc(k, c, t, n.cross(t), n, 0.30, 16, &Mat::new(M_PAINT, [0.72, 0.72, 0.70]));
            disc(k, c - n * 0.004, t, n.cross(t), -n, 0.30, 16, &grey);
            k.beam(f.at(u, y - 0.12, 0.0), c - n * 0.01, f.t, 0.035, 0.035, &grey);
            k.beam(c - n.cross(t) * 0.28, c + n * 0.30, t, 0.018, 0.018, &grey);
        }
    }
    // at the front door: a lamp, a letter box, the number
    if front && !shop {
        if let Some(d) = ops.iter().find(|o| o.kind == K::Door && o.y0 < y0 + 0.2) {
            let u = d.u1 + 0.26;
            if d.u1 + 0.5 < len {
                let y = d.y0 + 1.95;
                slab(k, f, [u - 0.05, u + 0.05], [y + 0.12, y + 0.2], [0.0, 0.1], &iron);
                slab(k, f, [u - 0.055, u + 0.055], [y - 0.1, y + 0.12], [0.03, 0.14], &Mat::new(M_PAINT, [1.0, 0.86, 0.62]).layer(8));
                slab(k, f, [u - 0.065, u + 0.065], [y - 0.12, y - 0.1], [0.02, 0.15], &iron);
                if house && r.chance(0.7) {
                    let box_ = Mat::new(M_PAINT, r.pick(&[[0.12, 0.12, 0.13], [0.42, 0.08, 0.07], [0.15, 0.25, 0.18], [0.6, 0.6, 0.58]]));
                    slab(k, f, [u - 0.14, u + 0.14], [d.y0 + 1.05, d.y0 + 1.4], [0.0, 0.11], &box_);
                    panel(k, f, [u - 0.1, u + 0.1], [d.y0 + 1.31, d.y0 + 1.335], 0.112, &dark);
                }
                slab(k, f, [u - 0.08, u + 0.08], [d.y0 + 1.55, d.y0 + 1.66], [0.0, 0.012], &if modern { iron } else { white });
            }
        }
    }
}

/// Floor bands, cornices, framing and downpipes of one face.
fn face_trim(k: &mut Kb, st: &Style, m: &Mass, f: &Fr, len: f32, i: usize) {
    let top = m.top();
    // band ends turn the corner only where the next face is there too
    let e = |j: usize, o: f32| if m.faces[j] == Fa::Skip { 0.0 } else { o };
    let (l, rr) = if st.party { (0.0, 0.0) } else { (e((i + 3) % 4, 1.0), e((i + 1) % 4, 1.0)) };
    let run = |o: f32| if i % 2 == 0 { [-o * l, len + o * rr] } else { [0.0, len] };
    if st.bands {
        for fl in 1..m.floors {
            let y = m.y0 + fl as f32 * m.fh;
            slab(k, f, run(0.06), [y - 0.12, y + 0.06], [0.0, 0.06], &st.sill);
        }
    }
    if st.cornice >= 1 {
        let t = if m.roof == Roof::Flat || st.cornice == 2 { top } else { top - 0.05 };
        slab(k, f, run(0.07), [t - 0.62, t - 0.5], [0.0, 0.07], &st.sill);
        slab(k, f, run(0.16), [t - 0.26, t - 0.12], [0.0, 0.16], &st.sill);
        if st.cornice == 2 {
            slab(k, f, run(0.34), [t - 0.12, t + 0.04], [0.0, 0.34], &st.sill);
            // modillions under the crown
            if i == 0 && !st.lite {
                let n = (len / 0.55).round().min(40.0) as usize;
                for j in 0..n {
                    let u = (j as f32 + 0.5) * len / n as f32;
                    bar(k, f, [u - 0.07, u + 0.07], [t - 0.24, t - 0.12], [0.16, 0.3], &st.sill);
                }
            }
        }
    }
    if st.wall == WallKind::HalfTimber {
        timber_frame(k, st, m, f, len);
    }
}

/// Oak posts, rails and braces over the infill (or a plain post and rail grid for east Asia).
fn timber_frame(k: &mut Kb, st: &Style, m: &Mass, f: &Fr, len: f32) {
    let oak = if st.asian { st.trim } else { Mat::new(M_WOOD, [0.22, 0.15, 0.1]) };
    let (cs, bw) = bays(len, st.bay, false);
    let d = [0.0, 0.056];
    for fl in 0..m.floors {
        let (y0, y1) = (m.y0 + fl as f32 * m.fh, m.y0 + (fl + 1) as f32 * m.fh);
        let rail = if st.asian { 0.12 } else { 0.2 };
        slab(k, f, [0.0, len], [y0, y0 + rail], d, &oak);
        slab(k, f, [0.0, len], [y1 - rail, y1], d, &oak);
        // posts between the bays, clear of the windows
        let mut us = vec![0.1, len - 0.1];
        for c in &cs {
            us.push(c - bw * 0.5);
        }
        us.sort_by(|a, b| a.partial_cmp(b).unwrap());
        us.dedup_by(|a, b| (*a - *b).abs() < 0.3);
        // (hewn by hand: no two of a width, none quite upright)
        let rough = |i: usize| ((i as f32 * 12.9898 + fl as f32 * 78.233 + len * 3.7 + f.n.x * 5.1).sin() * 43758.547).fract();
        for (i, u) in us.iter().enumerate() {
            let u = u.clamp(0.1, len - 0.1);
            if st.asian {
                bar(k, f, [u - 0.06, u + 0.06], [y0 + rail, y1 - rail], [0.0, 0.045], &oak);
                continue;
            }
            let (a, b) = (rough(i) * 0.025, rough(i + 40) * 0.025);
            k.beam(f.at(u + a, y0 + 0.17, 0.018), f.at(u + b, y1 - 0.17, 0.018), f.n, 0.18 + 0.05 * rough(i + 80), 0.07, &oak);
        }
        if st.asian {
            continue;
        }
        // braces in the end panels: straight below, crossed lighter ones in the gable storey
        if len > 3.0 {
            for (a, b) in [(0.2, 0.2 + bw * 0.34), (len - 0.2, len - 0.2 - bw * 0.34)] {
                k.beam(f.at(a, y1 - 0.25, 0.012), f.at(b, y0 + 0.25, 0.012), f.n, 0.14, 0.05, &oak);
            }
        }
        // short studs under the sills
        for c in &cs {
            if fl > 0 {
                bar(k, f, [c - 0.06, c + 0.06], [y0 + 0.2, y0 + st.sill_h - 0.08], [0.0, 0.03], &oak);
            }
        }
    }
}

/// Quoins, corner boards and downpipes.
fn corner_trim(k: &mut Kb, st: &Style, m: &Mass) {
    let ws = m.walls();
    let top = m.top();
    for i in 0..4 {
        let j = (i + 1) % 4;
        if m.faces[i] == Fa::Skip || m.faces[j] == Fa::Skip || (st.party && i != 0 && i != 3) {
            continue;
        }
        let ((f, len), (g, _)) = (ws[i], ws[j]);
        if st.quoins {
            let mut y = m.y0;
            let mut alt = false;
            let stop = top - if st.cornice > 0 { 0.65 } else { 0.1 };
            while y + 0.3 < stop {
                let (a, b) = if alt { (0.45, 0.25) } else { (0.25, 0.45) };
                panel(k, &f, [len - a, len + 0.03], [y + 0.01, y + 0.29], 0.03, &st.sill);
                panel(k, &g, [-0.03, b], [y + 0.01, y + 0.29], 0.03, &st.sill);
                y += 0.3;
                alt = !alt;
            }
        }
        if st.wall == WallKind::Siding {
            bar(k, &f, [len - 0.12, len + 0.03], [m.y0, top], [0.0, 0.03], &st.trim);
            bar(k, &g, [-0.03, 0.12], [m.y0, top], [0.0, 0.031], &st.trim);
        }
    }
}

fn downpipe(k: &mut Kb, f: &Fr, u: f32, y0: f32, y1: f32) {
    let m = Mat::new(M_METAL, [0.3, 0.31, 0.32]);
    bar(k, f, [u - 0.045, u + 0.045], [y0 + 0.12, y1], [0.03, 0.12], &m);
    // collars where the lengths join, a shoe at the foot, the swan neck up to the gutter
    let mut y = y0 + 0.9;
    while y < y1 - 0.4 {
        slab(k, f, [u - 0.07, u + 0.07], [y, y + 0.06], [0.0, 0.135], &m);
        y += 1.83;
    }
    k.beam(f.at(u, y0 + 0.16, 0.075), f.at(u, y0 + 0.04, 0.19), f.t, 0.09, 0.09, &m);
}

/// A gable: the triangle of wall above the eaves with a hole for an attic light.
#[allow(clippy::too_many_arguments)]
fn gable_wall(k: &mut Kb, st: &Style, f: &Fr, len: f32, y: f32, rise: f32, op: Option<Op>, m: &Mat) {
    let edge = |yy: f32| ((yy - y) / rise).clamp(0.0, 1.0) * len * 0.5;
    let mut ys = vec![y, y + rise];
    let op = op.filter(|o| o.u0 > edge(o.y1) + 0.12 && o.u1 < len - edge(o.y1) - 0.12);
    if let Some(o) = op {
        ys = vec![y, o.y0, o.y1, y + rise];
    }
    for (i, w) in ys.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        if b - a < 1e-4 {
            continue;
        }
        let (la, lb) = (edge(a), edge(b));
        let spans = match op {
            Some(o) if i == 1 => vec![([la, o.u0], [lb, o.u0]), ([o.u1, len - la], [o.u1, len - lb])],
            _ => vec![([la, len - la], [lb, len - lb])],
        };
        for (lo, hi) in spans {
            let p = [(lo[0], a), (lo[1], a), (hi[1], b), (hi[0], b)];
            if hi[1] - hi[0] < 1e-3 {
                k.tri_uv([f.at(p[0].0, a, 0.0), f.at(p[1].0, a, 0.0), f.at(p[2].0, b, 0.0)], [[p[0].0, a], [p[1].0, a], [p[2].0, b]], f.n, m);
            } else {
                k.quad_uv(p.map(|(u, y)| f.at(u, y, 0.0)), p.map(|(u, y)| [u, y]), f.n, m, [1.0; 4]);
            }
        }
    }
    if let Some(o) = op {
        opening(k, st, f, &o, m);
    }
}

// ------------------------------------------------------------------ roofs

/// How steep a covering is laid (rise over run).
fn pitch_of(st: &Style) -> f32 {
    match st.roof_mat.id {
        M_THATCH => 1.15,
        M_SLATE if st.age == Age::Modern => 0.55,
        M_SLATE => 0.85,
        M_METAL => 0.4,
        _ if st.age == Age::Old => 0.75,
        _ => 0.58,
    }
}

fn thickness(st: &Style) -> f32 {
    if st.roof_mat.id == M_THATCH { 0.4 } else { 0.14 }
}

/// The boards seen under the eaves, and the board along their edge.
fn eaves_mats(st: &Style) -> (Mat, Mat) {
    let soffit = if matches!(st.age, Age::Modern | Age::Classic) { Mat::new(M_PAINT, [0.86, 0.85, 0.81]) } else { Mat::new(M_WOOD, [0.42, 0.34, 0.25]) };
    (soffit, if st.roof_mat.id == M_THATCH { st.roof_mat } else { st.trim })
}

/// A sloping slab with thickness: `a`-`b` is the lower (eave) edge, `c`-`d` the upper edge.
#[allow(clippy::too_many_arguments)]
pub(super) fn roof_plane(k: &mut Kb, a: Vec3, b: Vec3, c: Vec3, d: Vec3, th: f32, top: &Mat, under: &Mat, edge: &Mat) {
    let n = (b - a).cross(d - a).normalize_or(Vec3::Y);
    let n = if n.y < 0.0 { -n } else { n };
    let along = (b - a).normalize();
    let up = n.cross(along).normalize();
    let up = if up.y < 0.0 { -up } else { up };
    let uvp = |p: Vec3| [(p - a).dot(along), (p - a).dot(up)];
    if top.id == M_THATCH && (a.y - b.y).abs() < 1e-3 && a.y < d.y - 0.5 && (b - a).length() > 1.5 {
        return thatch_plane(k, [a, b, c, d], n, th, top, under);
    }
    k.quad_uv([a, b, c, d], [uvp(a), uvp(b), uvp(c), uvp(d)], n, top, [0.95, 0.95, 1.0, 1.0]);
    let o = -n * th;
    k.quad_uv([a + o, b + o, c + o, d + o], [uvp(a), uvp(b), uvp(c), uvp(d)], -n, under, [0.55, 0.55, 0.4, 0.4]);
    let c0 = (a + b + c + d) * 0.25;
    for (p, q) in [(a, b), (b, c), (c, d), (d, a)] {
        let l = (q - p).length();
        if l < 1e-3 {
            continue;
        }
        let e = n.cross(q - p).normalize();
        let e = if e.dot((p + q) * 0.5 - c0) < 0.0 { -e } else { e };
        k.quad_uv([p, q, q + o, p + o], [[0.0, 0.0], [l, 0.0], [l, th], [0.0, th]], e, edge, [1.0; 4]);
    }
    // the rolls of the lowest course break the line of the eaves (0.21 m apart, as entity.wgsl `tiles` draws them)
    let len = (b - a).length();
    if top.id == M_TILE && (a.y - b.y).abs() < 1e-3 && a.y < d.y - 0.1 && (1.0..30.0).contains(&len) {
        const TILE: f32 = 0.21;
        for i in 0..(len / TILE) as usize {
            let at = |u: f32, v: f32, h: f32| a + along * ((i as f32 + u) * TILE) + up * v + n * h;
            let prof = [(0.22, 0.0), (0.34, 0.03), (0.5, 0.042), (0.66, 0.03), (0.78, 0.0)];
            for w in prof.windows(2) {
                let ((u0, h0), (u1, h1)) = (w[0], w[1]);
                let nn = (n * (u1 - u0) * TILE - along * (h1 - h0)).normalize();
                let uv = |u: f32, v: f32| [(i as f32 + u) * TILE, v];
                k.quad_uv([at(u0, -0.05, h0), at(u1, -0.05, h1), at(u1, 0.22, h1 * 0.15), at(u0, 0.22, h0 * 0.15)], [uv(u0, 0.01), uv(u1, 0.01), uv(u1, 0.22), uv(u0, 0.22)], nn, top, [1.0; 4]);
                k.tri_uv([at(0.5, -0.05, -0.012), at(u0, -0.05, h0), at(u1, -0.05, h1)], [uv(0.5, 0.0), uv(u0, 0.02), uv(u1, 0.02)], -up, top);
            }
        }
    }
}

/// A slope of thatch: a thick soft coat that rolls over at the eaves and the verges and is nowhere quite flat.
fn thatch_plane(k: &mut Kb, q: [Vec3; 4], n: Vec3, th: f32, top: &Mat, under: &Mat) {
    let [a, b, c, d] = q;
    let along = (b - a).normalize();
    let up = n.cross(along).normalize();
    let up = if up.y < 0.0 { -up } else { up };
    let (len, high) = ((b - a).length(), (d - a).dot(up));
    // open at the sides (a gable's verge), or met there by another slope (a hip)?
    let (left, right) = ((d - a).dot(along), (c - b).dot(along));
    let open = left.abs() < 0.05 && right.abs() < 0.05;
    const ROLL: f32 = 0.34;
    let steps = |l: f32, from: bool, to: bool, n: usize| -> Vec<f32> {
        let roll = [0.0, 0.05, 0.15, ROLL].map(|v: f32| v.min(l * 0.4));
        let mut v: Vec<f32> = if from { roll.to_vec() } else { vec![0.0] };
        let (x0, x1) = (*v.last().unwrap(), if to { l - roll[3] } else { l });
        v.extend((1..=n).map(|i| x0 + (x1 - x0) * i as f32 / n as f32));
        if to {
            v.extend([roll[2], roll[1], 0.0].map(|r| l - r));
        }
        v
    };
    let us = steps(len, open, open, (len / 1.1).ceil().clamp(2.0, 12.0) as usize);
    let vs = steps(high, true, false, (high / 1.5).ceil().clamp(1.0, 4.0) as usize);
    let round = |x: f32| { let t = (1.0 - x / ROLL).clamp(0.0, 1.0); 1.0 - (1.0 - t * t).sqrt() };
    let at = |u: f32, v: f32| {
        let t = v / high;
        let (e0, e1) = (left * t, len + right * t);
        let p = a + along * (e0 + (e1 - e0) * u / len) + up * v;
        // hollows and humps; none where the slope meets another
        let hump = ((p.x * 1.9 + p.z * 1.3).sin() + (p.x * 0.8 - p.z * 2.3 + p.y * 1.7).sin() + (p.y * 2.9 + p.x + p.z * 0.7).sin()) * 0.018;
        let meets = ((high - v) / 0.5).min(1.0) * if open { 1.0 } else { (u.min(len - u) / 0.5).clamp(0.0, 1.0) };
        let mut low = round(v);
        if open {
            low = low.max(round(u.min(len - u)));
        }
        p + n * (hump * meets - low * th * 0.72)
    };
    let id: Vec<Vec<u32>> = vs
        .iter()
        .map(|&v| {
            us.iter()
                .map(|&u| {
                    let e = 0.03;
                    let (du, dv) = (at((u + e).min(len), v) - at((u - e).max(0.0), v), at(u, (v + e).min(high)) - at(u, (v - e).max(0.0)));
                    let m = du.cross(dv).normalize_or(n);
                    let m = if m.dot(n) < 0.0 { -m } else { m };
                    k.v(at(u, v), m, [u, v], top, 0.97)
                })
                .collect()
        })
        .collect();
    let flip = along.cross(up).dot(n) < 0.0;
    for w in id.windows(2) {
        for i in 0..us.len() - 1 {
            let (p, q, r, s) = (w[0][i], w[0][i + 1], w[1][i + 1], w[1][i]);
            if flip {
                k.m.tri(p, r, q);
                k.m.tri(p, s, r);
            } else {
                k.m.tri(p, q, r);
                k.m.tri(p, r, s);
            }
        }
    }
    // the cut ends of the reed: from the rolled edge down to the underside, drawn in a little
    let foot = |u: f32, v: f32| {
        let t = v / high;
        a + along * (left * t + (len + right * t - left * t) * u / len) + up * v - n * th
    };
    let c0 = (a + b + c + d) * 0.25;
    let mut cut = |k: &mut Kb, p: [f32; 2], q: [f32; 2]| {
        let (p0, q0) = (at(p[0], p[1]), at(q[0], q[1]));
        let inward = |x: Vec3| { let i = c0 - x; (i - n * i.dot(n)).normalize_or(up) * 0.06 };
        let (p1, q1) = (foot(p[0], p[1]), foot(q[0], q[1]));
        let e = n.cross(q0 - p0).normalize_or(-up);
        let e = if e.dot(p0 - c0) < 0.0 { -e } else { e };
        let l = (q0 - p0).length();
        k.quad_uv([p0, q0, q1 + inward(q1), p1 + inward(p1)], [[0.0, 0.0], [l, 0.0], [l, th * 0.5], [0.0, th * 0.5]], (e - n * 0.35).normalize(), top, [0.85, 0.85, 0.6, 0.6]);
    };
    for w in us.windows(2) {
        cut(k, [w[0], 0.0], [w[1], 0.0]);
    }
    if open {
        for w in vs.windows(2) {
            cut(k, [0.0, w[0]], [0.0, w[1]]);
            cut(k, [len, w[0]], [len, w[1]]);
        }
    }
    let o = -n * th;
    let uvp = |p: Vec3| [(p - a).dot(along), (p - a).dot(up)];
    k.quad_uv([a + o, b + o, c + o, d + o], [uvp(a), uvp(b), uvp(c), uvp(d)], -n, under, [0.55, 0.55, 0.4, 0.4]);
}

fn ridge_cap(k: &mut Kb, a: Vec3, b: Vec3, rm: &Mat, w: f32) {
    let rc = Mat { layer: rm.layer | 8, ..*rm };
    let d = (b - a).normalize_or(Vec3::X);
    let side = d.cross(Vec3::Y).normalize_or(Vec3::Z);
    if rm.id == M_THATCH {
        // a saddle of straw bent over the ridge
        let len = (b - a).length();
        let n = (len / 1.4).ceil().clamp(1.0, 10.0) as usize;
        let prof = [(-1.25f32, -0.95f32), (-0.95, -0.35), (-0.5, 0.2), (0.0, 0.42), (0.5, 0.2), (0.95, -0.35), (1.25, -0.95)];
        let at = |i: usize, j: usize| {
            let t = i as f32 / n as f32;
            let sag = (t * 9.0 + len).sin() * 0.025;
            a + (b - a) * t + side * (prof[j].0 * w) + Vec3::Y * (prof[j].1 * w + sag)
        };
        for j in 0..prof.len() - 1 {
            let nn = |j: usize| { let (p, q) = (prof[j.max(1) - 1], prof[(j + 1).min(prof.len() - 1)]); (Vec3::Y * (q.0 - p.0) - side * (q.1 - p.1)).normalize() };
            for i in 0..n {
                let v = |i: usize, j: usize| [len * i as f32 / n as f32, j as f32 * 0.6 * w];
                let id = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(i, j)| k.v(at(i, j), nn(j), v(i, j), rm, 1.0));
                let up = (at(i + 1, j) - at(i, j)).cross(at(i, j + 1) - at(i, j)).dot(nn(j)) > 0.0;
                for t in [[0usize, 1, 2], [0, 2, 3]] {
                    if up { k.m.tri(id[t[0]], id[t[1]], id[t[2]]) } else { k.m.tri(id[t[0]], id[t[2]], id[t[1]]) }
                }
            }
        }
        for (i, out) in [(0, -d), (n, d)] {
            for j in 1..prof.len() - 2 {
                k.tri_uv([at(i, 0), at(i, j), at(i, j + 1)], [[0.0, 0.0], [0.1, 0.3], [0.3, 0.3]], out, rm);
            }
            k.tri_uv([at(i, 0), at(i, prof.len() - 2), at(i, prof.len() - 1)], [[0.0, 0.0], [0.1, 0.3], [0.3, 0.3]], out, rm);
        }
        return;
    }
    k.obox((a + b) * 0.5, [d, side.cross(d).normalize(), side], Vec3::new((b - a).length() * 0.5, w * 0.45, w), &rc);
}

fn roof(k: &mut Kb, st: &Style, s: &KitSpec, m: &Mass, r: &mut R) {
    let span = if m.is_x() { m.d() } else { m.w() };
    let rise = if m.rise > 0.0 { m.rise } else { span * 0.5 * pitch_of(st) };
    match m.roof {
        Roof::None => {}
        Roof::Flat => flat_roof(k, st, s, m, r),
        Roof::Gable => gable_roof(k, st, m, rise, r),
        Roof::Gambrel => gambrel_roof(k, st, m, rise),
        Roof::Hip => hip_roof(k, st, m, if m.rise > 0.0 { rise } else { m.w().min(m.d()) * 0.5 * pitch_of(st) }, None),
        Roof::Mansard => mansard(k, st, s, m, r),
        Roof::Asian => asian_roof(k, st, m.x, m.z, m.top(), rise, st.overhang.max(0.7), true),
        Roof::Shed => shed_roof(k, st, m, rise),
    }
}

/// Roof deck behind a parapet with coping.
fn flat_roof(k: &mut Kb, st: &Style, s: &KitSpec, m: &Mass, r: &mut R) {
    let top = m.top();
    let green = st.roof_mat.id == M_GREEN || (st.age == Age::Future && s.seed % 3 != 0 && st.roof_mat.id != M_SOLAR);
    let deck = if green { Mat::new(M_GREEN, [0.3, 0.45, 0.22]) } else if st.roof_mat.id == M_MUD { st.roof_mat } else { Mat::new(M_ROOFING, r.pick(&[[0.5, 0.49, 0.46], [0.62, 0.61, 0.58], [0.4, 0.39, 0.38]])) };
    let (w, d) = (m.w(), m.d());
    let par = m.parapet;
    let pt = if par < 0.4 { 0.18 } else { 0.25 };
    k.rect(Vec3::new(m.x[0], top + 0.02, m.z[1]), Vec3::X, -Vec3::Z, 0.0, w, 0.0, d, Vec2::ZERO, &deck, [0.85, 0.85]);
    let pm = st.wall_mat;
    let cap = if st.wall == WallKind::Mud { st.wall_mat } else { st.sill };
    for (f, len) in m.walls() {
        k.rect_n(f.o, f.t, Vec3::Y, 0.0, len, top, top + par, Vec2::ZERO, &pm, [1.0, 1.0], f.n);
        k.rect_n(f.o - f.n * pt, f.t, Vec3::Y, pt, len - pt, top, top + par, Vec2::ZERO, &pm, [0.6, 1.0], -f.n);
        // coping, mitred at the corners by overlap
        let e = if f.t.x.abs() > 0.5 { 0.05 } else { -pt + 0.05 };
        cuboid_on(k, &f, [-e, len + e], [top + par, top + par + 0.08], [-pt - 0.04, 0.05], &cap);
    }
    if st.roof_mat.id == M_SOLAR {
        solar_rows(k, m, top);
    }
}

/// A full box in a wall frame (six faces).
fn cuboid_on(k: &mut Kb, f: &Fr, u: [f32; 2], y: [f32; 2], d: [f32; 2], m: &Mat) {
    let h = Vec3::new((u[1] - u[0]) * 0.5, (y[1] - y[0]) * 0.5, (d[1] - d[0]) * 0.5);
    if h.min_element() > 1e-4 {
        k.obox(f.at((u[0] + u[1]) * 0.5, (y[0] + y[1]) * 0.5, (d[0] + d[1]) * 0.5), [f.t, Vec3::Y, f.n], h, m);
    }
}

/// A piece of the way in, as a box in the building's frame (x along the front, y from the floor, -z out of the front).
#[derive(Clone, Copy, Debug)]
pub struct Tread {
    pub centre: Vec3,
    pub half: Vec3,
    pub color: [f32; 3],
}

/// Remember a drawn box as something to walk on.
fn tread(k: &mut Kb, f: &Fr, u: [f32; 2], y: [f32; 2], d: [f32; 2], m: &Mat) {
    let h = f.t.abs() * ((u[1] - u[0]) * 0.5) + f.n.abs() * ((d[1] - d[0]) * 0.5) + Vec3::Y * ((y[1] - y[0]) * 0.5);
    if h.min_element() > 1e-3 {
        // (entity colours are given as people pick them, sRGB)
        let color = if m.tint { [0.55, 0.53, 0.5] } else { m.col.to_array().map(|c| if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }) };
        k.treads.push(Tread { centre: f.at((u[0] + u[1]) * 0.5, (y[0] + y[1]) * 0.5, (d[0] + d[1]) * 0.5), half: h, color });
    }
}

fn solar_rows(k: &mut Kb, m: &Mass, y: f32) {
    let pm = Mat::new(M_SOLAR, [0.1, 0.12, 0.2]);
    let gm = Mat::new(M_METAL, [0.55, 0.55, 0.57]);
    let rows = ((m.d() - 2.4) / 2.2).floor().clamp(0.0, 24.0) as usize;
    for i in 0..rows {
        let z = m.z[0] + 1.4 + i as f32 * (m.d() - 2.4) / rows as f32;
        let (a, b) = (m.x[0] + 1.0, m.x[1] - 1.0);
        roof_plane(k, Vec3::new(a, y + 0.25, z), Vec3::new(b, y + 0.25, z), Vec3::new(b, y + 0.85, z + 1.4), Vec3::new(a, y + 0.85, z + 1.4), 0.05, &pm, &gm, &gm);
    }
}

fn gutter(k: &mut Kb, st: &Style, a: Vec3, b: Vec3, out: Vec3) {
    if matches!(st.age, Age::Old) || st.roof_mat.id == M_THATCH || st.asian {
        return;
    }
    let gm = if matches!(st.age, Age::Modern | Age::Future) { Mat::new(M_PAINT, [0.85, 0.85, 0.83]) } else { Mat::new(M_METAL, [0.22, 0.23, 0.24]) };
    let t = (b - a).normalize();
    let len = (b - a).length();
    let f = Fr { o: Vec3::new(a.x, 0.0, a.z), t, n: out };
    slab(k, &f, [0.0, len], [a.y - 0.15, a.y - 0.03], [0.0, 0.11], &gm);
}

/// Two planes, gable walls with an attic light, verge boards, a ridge and gutters.
fn gable_roof(k: &mut Kb, st: &Style, m: &Mass, rise: f32, r: &mut R) {
    let along_x = m.is_x();
    let (span, len) = if along_x { (m.d(), m.w()) } else { (m.w(), m.d()) };
    let top = m.top();
    let th = thickness(st);
    let slope = rise / (span * 0.5);
    let o = st.overhang;
    let go = if st.party { 0.02 } else { (o * 0.8).max(0.15) };
    let (cx, cz) = (m.cx(), m.cz());
    let p = |a: f32, c: f32, y: f32| if along_x { Vec3::new(cx + a, y, cz + c) } else { Vec3::new(cx + c, y, cz + a) };
    // a gable buried in another mass stops at the wall line
    let ends = if along_x { [m.faces[3], m.faces[1]] } else { [m.faces[0], m.faces[2]] };
    let ext = |i: usize| if ends[i] == Fa::Skip { 0.0 } else { go };
    let (a0, a1) = (-len * 0.5 - ext(0), len * 0.5 + ext(1));
    let hc = span * 0.5 + o;
    let (soffit, fascia) = eaves_mats(st);
    let ey = top - o * slope + th;
    let ry = top + rise + th;
    for side in [-1.0f32, 1.0] {
        roof_plane(k, p(a0, side * hc, ey), p(a1, side * hc, ey), p(a1, 0.0, ry), p(a0, 0.0, ry), th, &st.roof_mat, &soffit, &fascia);
        gutter(k, st, p(a0, side * hc, ey), p(a1, side * hc, ey), if along_x { Vec3::Z * side } else { Vec3::X * side });
    }
    for (i, (f, l)) in m.walls().into_iter().enumerate() {
        if (i % 2 == 1) != along_x || m.faces[i] == Fa::Skip {
            continue;
        }
        let (w, h) = (st.win_w.min(1.1) * 0.8, 1.15f32.min(rise * 0.38));
        let blind = m.faces[i] == Fa::Blind || rise < 1.7;
        let op = if blind {
            None
        } else if st.age == Age::Old && r.chance(0.4) || st.age == Age::Modern && r.chance(0.5) {
            Some(Op::new(K::Louvre, l * 0.5, 0.55, top + rise * 0.52, 0.5f32.min(rise * 0.2)))
        } else {
            Some(Op::new(K::Win, l * 0.5, w, top + (rise * 0.2).min(0.6), h))
        };
        let gm = if st.wall == WallKind::Brick && st.age == Age::Modern && r.chance(0.4) { Mat { id: M_SIDING, ..st.trim } } else { st.wall_mat };
        gable_wall(k, st, &f, l, top, rise, op, &gm);
        if st.wall == WallKind::HalfTimber {
            // king post, collar and struts
            let oak = if st.asian { st.trim } else { Mat::new(M_WOOD, [0.22, 0.15, 0.1]) };
            slab(k, &f, [0.0, l], [top, top + 0.18], [0.0, 0.05], &oak);
            let c = l * 0.5;
            let hy = op.map_or(0.0, |o| o.y1 - top + 0.02);
            bar(k, &f, [c - 0.08, c + 0.08], [top + hy.max(0.18), top + rise - 0.1], [0.0, 0.04], &oak);
            for q in [0.25, 0.75] {
                let u = l * q;
                bar(k, &f, [u - 0.08, u + 0.08], [top + 0.18, top + rise * 0.5 - 0.05], [0.0, 0.04], &oak);
            }
            if rise > 2.2 {
                let e = l * 0.5 * 0.62;
                let y = top + rise * 0.62;
                if op.is_none_or(|o| o.y1 < y - 0.1) {
                    slab(k, &f, [e, l - e], [y - 0.07, y + 0.07], [0.0, 0.045], &oak);
                }
            }
            for s in [0.0, 1.0] {
                k.beam(f.at(l * s, top + 0.02, 0.02), f.at(c, top + rise - 0.02, 0.02), f.n, 0.18, 0.06, &oak);
            }
        }
    }
    ridge_cap(k, p(a0, 0.0, ry + 0.02), p(a1, 0.0, ry + 0.02), &st.roof_mat, if st.roof_mat.id == M_THATCH { 0.35 } else { 0.14 });
}

/// The barn roof: a steep lower slope and a shallow upper one.
fn gambrel_roof(k: &mut Kb, st: &Style, m: &Mass, rise: f32) {
    let along_x = m.is_x();
    let (span, len) = if along_x { (m.d(), m.w()) } else { (m.w(), m.d()) };
    let top = m.top();
    let th = thickness(st);
    let (hw, o) = (span * 0.5, 0.35);
    let (kx, ky) = (hw * 0.62, rise * 0.66);
    let (cx, cz) = (m.cx(), m.cz());
    let p = |a: f32, c: f32, y: f32| if along_x { Vec3::new(cx + a, y, cz + c) } else { Vec3::new(cx + c, y, cz + a) };
    let ha = len * 0.5 + 0.4;
    let sl = ky / (hw - kx);
    let (soffit, fascia) = eaves_mats(st);
    for s in [-1.0f32, 1.0] {
        let e = s * (hw + o);
        roof_plane(k, p(-ha, e, top - o * sl * 0.5 + th), p(ha, e, top - o * sl * 0.5 + th), p(ha, s * kx, top + ky + th), p(-ha, s * kx, top + ky + th), th, &st.roof_mat, &soffit, &fascia);
        roof_plane(k, p(-ha, s * (kx + 0.06), top + ky + th * 0.8), p(ha, s * (kx + 0.06), top + ky + th * 0.8), p(ha, 0.0, top + rise + th), p(-ha, 0.0, top + rise + th), th, &st.roof_mat, &soffit, &fascia);
    }
    for (i, (f, l)) in m.walls().into_iter().enumerate() {
        if (i % 2 == 1) != along_x || m.faces[i] == Fa::Skip {
            continue;
        }
        let c = l * 0.5;
        let q = [(0.0, top), (l, top), (c + kx, top + ky), (c - kx, top + ky)];
        k.quad_uv(q.map(|(u, y)| f.at(u, y, 0.0)), q.map(|(u, y)| [u, y]), f.n, &st.wall_mat, [1.0; 4]);
        k.tri_uv([f.at(c - kx, top + ky, 0.0), f.at(c + kx, top + ky, 0.0), f.at(c, top + rise, 0.0)], [[c - kx, top + ky], [c + kx, top + ky], [c, top + rise]], f.n, &st.wall_mat);
    }
    ridge_cap(k, p(-ha, 0.0, top + rise + th), p(ha, 0.0, top + rise + th), &st.roof_mat, 0.14);
}

/// Four slopes; with `flat_at` the roof is cut off at that share of its height (a leaded flat on wide spans).
fn hip_roof(k: &mut Kb, st: &Style, m: &Mass, rise: f32, flat_at: Option<f32>) {
    let (w, d) = (m.w(), m.d());
    let top = m.top();
    let o = if st.party { 0.05 } else { st.overhang };
    let th = thickness(st);
    let slope = rise / (w.min(d) * 0.5);
    let cut = flat_at.unwrap_or(1.0);
    let in_ = w.min(d) * 0.5 * cut;
    let c = |x: f32, z: f32, y: f32| Vec3::new(m.cx() + x, y, m.cz() + z);
    let (hx, hz) = (w * 0.5 + o, d * 0.5 + o);
    let (rx, rz) = (w * 0.5 - in_, d * 0.5 - in_);
    let ey = top - o * slope + th;
    let ry = top + rise * cut + th;
    let e = [c(-hx, -hz, ey), c(hx, -hz, ey), c(hx, hz, ey), c(-hx, hz, ey)];
    let rp = [c(-rx, -rz, ry), c(rx, -rz, ry), c(rx, rz, ry), c(-rx, rz, ry)];
    let (soffit, fascia) = eaves_mats(st);
    let rm = st.roof_mat;
    let cap = if rm.id == M_THATCH { 0.25 } else { 0.1 };
    for i in 0..4 {
        let j = (i + 1) % 4;
        let (a, b, cc, dd) = (e[i], e[j], rp[j], rp[i]);
        let along = (b - a).normalize();
        let out = Vec3::Y.cross(along);
        let n = (Vec3::Y * 1.0 + out * slope).normalize();
        let up = n.cross(along);
        let up = if up.y < 0.0 { -up } else { up };
        let uvp = |p: Vec3| [(p - a).dot(along), (p - a).dot(up)];
        if (cc - dd).length() < 1e-3 {
            k.tri_uv([a, b, cc], [uvp(a), uvp(b), uvp(cc)], n, &rm);
        } else {
            k.quad_uv([a, b, cc, dd], [uvp(a), uvp(b), uvp(cc), uvp(dd)], n, &rm, [0.95, 0.95, 1.0, 1.0]);
        }
        let l = (b - a).length();
        let dn = -Vec3::Y * (th + 0.04);
        k.quad_uv([a, b, b + dn, a + dn], [[0.0, 0.0], [l, 0.0], [l, th], [0.0, th]], out, &fascia, [1.0; 4]);
        gutter(k, st, a, b, out);
        // soffit back to the wall
        let q = [a + dn, b + dn];
        let wall = [Vec3::new(e[j].x.clamp(m.x[0], m.x[1]), q[1].y, e[j].z.clamp(m.z[0], m.z[1])), Vec3::new(e[i].x.clamp(m.x[0], m.x[1]), q[0].y, e[i].z.clamp(m.z[0], m.z[1]))];
        k.quad_uv([q[0], q[1], wall[0], wall[1]], [[0.0, 0.0], [l, 0.0], [l, o], [0.0, o]], -Vec3::Y, &soffit, [0.6, 0.6, 0.35, 0.35]);
        ridge_cap(k, e[i] + Vec3::Y * 0.02, rp[i] + Vec3::Y * 0.02, &rm, cap);
    }
    if cut < 1.0 {
        k.quad_uv(rp, [[0.0, 0.0], [2.0 * rx, 0.0], [2.0 * rx, 2.0 * rz], [0.0, 2.0 * rz]], Vec3::Y, &Mat::new(M_METAL, [0.45, 0.47, 0.48]), [1.0; 4]);
        for i in 0..4 {
            ridge_cap(k, rp[i], rp[(i + 1) % 4], &Mat::new(M_METAL, [0.4, 0.42, 0.43]), 0.1);
        }
    } else if rx + rz > 0.01 {
        let (a, b) = if w >= d { (rp[0], rp[1]) } else { (rp[1], rp[2]) };
        ridge_cap(k, a, b, &rm, cap * 1.3);
    }
}

/// A steep slated skirt with dormers under a flat top: an extra floor in the roof.
fn mansard(k: &mut Kb, st: &Style, s: &KitSpec, m: &Mass, r: &mut R) {
    let h = if m.rise > 0.0 { m.rise.clamp(2.2, 3.2) } else { 2.7 };
    let inset = 0.9;
    let top = m.top();
    let mut hs = st.clone();
    hs.overhang = 0.1;
    let slope = h / inset;
    let half = m.w().min(m.d()) * 0.5;
    hip_roof(k, &hs, m, slope * half, Some(inset / half));
    let (cs, bw) = bays(m.w(), st.bay, true);
    let ws = m.walls();
    for (i, (f, len)) in ws.iter().enumerate() {
        if m.faces[i] == Fa::Skip || m.faces[i] == Fa::Blind || (st.party && i % 2 == 1) {
            continue;
        }
        let list = if i == 0 { (cs.clone(), bw) } else { bays(*len, st.bay * if i == 0 { 1.0 } else { 1.6 }, false) };
        for c in list.0 {
            dormer(k, st, f, c, top + 0.25, 1.25f32.min(list.1 - 0.4), 1.75, slope, 0.2, i == 0 && r.chance(0.0) || s.floors % 2 == 1);
        }
    }
}

/// A dormer on a slope that starts at the wall plane `f` at height `y` (its foot), front `back` behind it.
#[allow(clippy::too_many_arguments)]
fn dormer(k: &mut Kb, st: &Style, f: &Fr, u: f32, y: f32, w: f32, h: f32, slope: f32, back: f32, gabled: bool) {
    let g = f.shift(u - w * 0.5, -back);
    let mut ds = st.clone();
    ds.shutter = None;
    ds.surround = Trim::None;
    ds.sill = st.trim;
    let face = if matches!(st.wall, WallKind::Siding) { st.wall_mat } else { st.trim };
    let o = Op::new(K::Win, w * 0.5, w - 0.3, y + 0.25, h - 0.45);
    wall(k, &ds, &g, w, y - 0.3, y + h, &[o], &face);
    // cheeks die into the slope behind
    let run = (h / slope).min(12.0);
    let cm = Mat { id: M_SLATE, ..st.roof_mat };
    let cm = if st.roof_mat.id == M_SLATE { cm } else { face };
    for (uu, s) in [(0.0, -1.0f32), (w, 1.0)] {
        k.quad_uv([g.at(uu, y - 0.3, 0.0), g.at(uu, y + h, 0.0), g.at(uu, y + h, -run), g.at(uu, y - 0.3, -run * 0.1)], [[0.0, 0.0], [0.0, h], [run, h], [0.0, 0.0]], g.t * s, &cm, [0.9; 4]);
    }
    let (soffit, fascia) = eaves_mats(st);
    let ov = 0.14;
    if gabled {
        let gr = w * 0.42;
        let sl = gr / (w * 0.5);
        gable_wall(k, &ds, &g, w, y + h, gr, None, &face);
        for (a, s) in [(-ov, 1.0f32), (w + ov, -1.0)] {
            let _ = s;
            let ey = y + h - ov * sl + 0.08;
            let yr = y + h + gr + 0.08;
            roof_plane(k, g.at(a, ey, ov), g.at(a, ey, -run), g.at(w * 0.5, yr, -run - gr / slope - 0.1), g.at(w * 0.5, yr, ov), 0.08, &st.roof_mat, &soffit, &fascia);
        }
    } else {
        // a lead flat falling a little to the front
        roof_plane(k, g.at(-ov, y + h + 0.06, ov), g.at(w + ov, y + h + 0.06, ov), g.at(w + ov, y + h + 0.2, -run - 0.2), g.at(-ov, y + h + 0.2, -run - 0.2), 0.12, &Mat::new(M_METAL, [0.45, 0.47, 0.48]), &soffit, &fascia);
    }
}

fn shed_roof(k: &mut Kb, st: &Style, m: &Mass, rise: f32) {
    let (w, d) = (m.w(), m.d());
    let top = m.top();
    let th = thickness(st);
    let o = st.overhang.min(0.7);
    let slope = rise / d;
    let (soffit, fascia) = eaves_mats(st);
    let yy = |z: f32| top + (z - m.z[0]) * slope + th;
    let (x0, x1, z0, z1) = (m.x[0] - o, m.x[1] + o, m.z[0] - o, m.z[1] + o);
    // high at the back
    roof_plane(k, Vec3::new(x0, yy(z0), z0), Vec3::new(x1, yy(z0), z0), Vec3::new(x1, yy(z1), z1), Vec3::new(x0, yy(z1), z1), th, &st.roof_mat, &soffit, &fascia);
    gutter(k, st, Vec3::new(x0, yy(z0), z0), Vec3::new(x1, yy(z0), z0), -Vec3::Z);
    let ws = m.walls();
    for (i, zs) in [(1, (0.0, d)), (3, (d, 0.0))] {
        let f = ws[i].0;
        let (ya, yb) = (top + zs.0 * slope, top + zs.1 * slope);
        let q = [(0.0, top), (d, top), (d, yb), (0.0, ya)];
        k.quad_uv(q.map(|(u, y)| f.at(u, y, 0.0)), q.map(|(u, y)| [u, y]), f.n, &st.wall_mat, [1.0; 4]);
    }
    panel(k, &ws[2].0, [0.0, w], [top, top + rise], 0.0, &st.wall_mat);
}

/// East Asian roof: planes that sag and lift towards the corners, a heavy ridge with end tiles.
#[allow(clippy::too_many_arguments)]
fn asian_roof(k: &mut Kb, st: &Style, x: [f32; 2], z: [f32; 2], top: f32, rise: f32, o: f32, ridge: bool) {
    let (w, d) = (x[1] - x[0], z[1] - z[0]);
    let (cx, cz) = ((x[0] + x[1]) * 0.5, (z[0] + z[1]) * 0.5);
    let (hx, hz) = (w * 0.5 + o, d * 0.5 + o);
    // the ridge is longer than on a plain hip: hip and gable in one sweep
    let q = w.min(d) * 0.5;
    let k_in = if ridge { 0.72 } else { 0.97 };
    let (rx, rz) = if w >= d { ((w * 0.5 - q * k_in).max(0.0), 0.0) } else { (0.0, (d * 0.5 - q * k_in).max(0.0)) };
    let lift = (w.min(d) * 0.045).clamp(0.25, 0.9);
    let e = [Vec3::new(-hx, 0.0, -hz), Vec3::new(hx, 0.0, -hz), Vec3::new(hx, 0.0, hz), Vec3::new(-hx, 0.0, hz)];
    let rp = [Vec3::new(-rx, 0.0, -rz), Vec3::new(rx, 0.0, -rz), Vec3::new(rx, 0.0, rz), Vec3::new(-rx, 0.0, rz)];
    let base = top - 0.12;
    let pt = |i: usize, s: f32, v: f32| {
        let j = (i + 1) % 4;
        let p = e[i].lerp(e[j], s).lerp(rp[i].lerp(rp[j], s), v);
        let c = (2.0 * s - 1.0).abs().powi(4) * (1.0 - v).powi(2);
        Vec3::new(cx + p.x, base + rise * (0.55 * v + 0.45 * v * v) + lift * c, cz + p.z)
    };
    let (nu, nv) = (8usize, 4usize);
    let rm = st.roof_mat;
    let under = Mat::new(M_WOOD, [0.36, 0.24, 0.16]);
    for i in 0..4 {
        let along = (e[(i + 1) % 4] - e[i]).normalize();
        let out = Vec3::Y.cross(along);
        let l = (e[(i + 1) % 4] - e[i]).length();
        for a in 0..nu {
            let (s0, s1) = (a as f32 / nu as f32, (a + 1) as f32 / nu as f32);
            for b in 0..nv {
                let (v0, v1) = (b as f32 / nv as f32, (b + 1) as f32 / nv as f32);
                let p = [pt(i, s0, v0), pt(i, s1, v0), pt(i, s1, v1), pt(i, s0, v1)];
                let n = (p[1] - p[0] + p[2] - p[3]).cross(p[3] - p[0] + p[2] - p[1]).normalize_or(Vec3::Y);
                let n = if n.y < 0.0 { -n } else { n };
                let run = (hz.min(hx).powi(2) + rise * rise).sqrt();
                let uv = |p: Vec3, v: f32| [(p - Vec3::new(cx, 0.0, cz)).dot(along), v * run];
                k.quad_uv(p, [uv(p[0], v0), uv(p[1], v0), uv(p[2], v1), uv(p[3], v1)], n, &rm, [1.0; 4]);
            }
            // rafters' underside from the eave edge back to the wall, and the eave board
            let (a0, a1) = (pt(i, s0, 0.0), pt(i, s1, 0.0));
            let dn = -Vec3::Y * 0.2;
            k.quad_uv([a0, a1, a1 + dn, a0 + dn], [[s0 * l, 0.0], [s1 * l, 0.0], [s1 * l, 0.2], [s0 * l, 0.2]], out, &Mat { layer: rm.layer | 8, ..rm }, [1.0; 4]);
            let back = |p: Vec3| Vec3::new(p.x.clamp(x[0], x[1]), top - 0.05, p.z.clamp(z[0], z[1]));
            k.quad_uv([a0 + dn, a1 + dn, back(a1), back(a0)], [[s0 * l, 0.0], [s1 * l, 0.0], [s1 * l, o], [s0 * l, o]], (-Vec3::Y + out * 0.2).normalize(), &under, [0.6, 0.6, 0.35, 0.35]);
        }
        // hip ribs
        for b in 0..nv {
            let (p, q) = (pt(i, 0.0, b as f32 / nv as f32), pt(i, 0.0, (b + 1) as f32 / nv as f32));
            ridge_cap(k, p + Vec3::Y * 0.05, q + Vec3::Y * 0.05, &rm, 0.11);
        }
    }
    if rx + rz > 0.05 {
        let y = base + rise;
        let (a, b) = if w >= d { (Vec3::new(cx - rx - 0.15, y, cz), Vec3::new(cx + rx + 0.15, y, cz)) } else { (Vec3::new(cx, y, cz - rz - 0.15), Vec3::new(cx, y, cz + rz + 0.15)) };
        let rc = Mat { layer: rm.layer | 8, ..rm };
        let (t, side) = if w >= d { (Vec3::X, Vec3::Z) } else { (Vec3::Z, Vec3::X) };
        let len = (b - a).length() * 0.5;
        k.obox((a + b) * 0.5 + Vec3::Y * 0.18, [t, Vec3::Y, side], Vec3::new(len, 0.24, 0.13), &rc);
        k.obox((a + b) * 0.5 + Vec3::Y * 0.45, [t, Vec3::Y, side], Vec3::new(len + 0.08, 0.05, 0.19), &rc);
        for (p, s) in [(a, -1.0f32), (b, 1.0)] {
            k.obox(p + Vec3::Y * 0.5 + t * s * 0.05, [t, Vec3::Y, side], Vec3::new(0.12, 0.32, 0.2), &rc);
        }
    }
}

/// A front gable wing's roof running back into a main roof whose ridge is parallel to the front.
/// `zw` is the main wall line, `ms` the slope of the main roof, `top` the shared eaves height.
#[allow(clippy::too_many_arguments)]
fn cross_gable(k: &mut Kb, st: &Style, x: [f32; 2], zf: f32, zw: f32, top: f32, main_top: f32, ms: f32, rise: f32, op: Option<Op>) {
    let w = x[1] - x[0];
    let sl = rise / (w * 0.5);
    let th = thickness(st);
    let (o, go) = (st.overhang.min(0.4), st.overhang * 0.7);
    let (soffit, fascia) = eaves_mats(st);
    // where a height on this roof meets the main slope
    let back = |y: f32| zw + ((y - main_top) / ms).max(-0.4) + 0.12;
    let c = (x[0] + x[1]) * 0.5;
    let (ey, ry) = (top - o * sl, top + rise);
    for s in [-1.0f32, 1.0] {
        let xe = c + s * (w * 0.5 + o);
        roof_plane(k, Vec3::new(xe, ey + th, zf - go), Vec3::new(xe, ey + th, back(ey)), Vec3::new(c, ry + th, back(ry)), Vec3::new(c, ry + th, zf - go), th, &st.roof_mat, &soffit, &fascia);
        if back(ey) - zf > 0.4 {
            gutter(k, st, Vec3::new(xe, ey + th, zf - go), Vec3::new(xe, ey + th, back(ey)), Vec3::X * s);
        }
    }
    let f = Fr::new(Vec3::new(x[0], 0.0, zf), Vec3::X);
    gable_wall(k, st, &f, w, top, rise, op, &st.wall_mat);
    ridge_cap(k, Vec3::new(c, ry + th, zf - go), Vec3::new(c, ry + th, back(ry)), &st.roof_mat, 0.13);
}

/// A vaulted roof (hangars, halls, halts): `n` facets over the width, glazed or solid ends.
#[allow(clippy::too_many_arguments)]
fn vault(k: &mut Kb, x: [f32; 2], z: [f32; 2], y: f32, rise: f32, over: f32, n: usize, m: &Mat, under: &Mat, end: Option<&Mat>, tint: Option<Vec3>) {
    let c = (x[0] + x[1]) * 0.5;
    let a = (x[1] - x[0]) * 0.5;
    let p = |i: usize| {
        let t = i as f32 / n as f32 * 2.0 - 1.0;
        // a circular arc of the given rise
        let rr = (a * a + rise * rise) / (2.0 * rise);
        let th = (a / rr).min(1.0).asin();
        let q = t * if rise > a { PI - th } else { th };
        (c + rr * q.sin(), y + rise - rr + rr * q.cos())
    };
    let (z0, z1) = (z[0] - over, z[1] + over);
    let th = 0.18;
    let mut v = 0.0;
    for i in 0..n {
        let ((xa, ya), (xb, yb)) = (p(i), p(i + 1));
        let l = ((xb - xa).powi(2) + (yb - ya).powi(2)).sqrt();
        let nn = Vec3::new(ya - yb, xb - xa, 0.0).normalize();
        let d = -nn * th;
        let q = [Vec3::new(xa, ya, z0), Vec3::new(xb, yb, z0), Vec3::new(xb, yb, z1), Vec3::new(xa, ya, z1)];
        let uv = [[z0, v], [z0, v + l], [z1, v + l], [z1, v]];
        k.quad_uv(q, uv, nn, m, [1.0; 4]);
        k.quad_uv(q.map(|p| p + d), uv, -nn, under, [0.6; 4]);
        for (zz, s) in [(z0, -1.0f32), (z1, 1.0)] {
            let (pa, pb) = (Vec3::new(xa, ya, zz), Vec3::new(xb, yb, zz));
            k.quad_uv([pa, pb, pb + d, pa + d], [[0.0, 0.0], [l, 0.0], [l, th], [0.0, th]], Vec3::Z * s, under, [1.0; 4]);
            let zw = if s < 0.0 { z[0] } else { z[1] };
            if let Some(em) = end {
                k.quad_uv([Vec3::new(xa, y, zw), Vec3::new(xb, y, zw), Vec3::new(xb, yb - 0.02, zw), Vec3::new(xa, ya - 0.02, zw)], [[xa, y], [xb, y], [xb, yb], [xa, ya]], Vec3::Z * s, em, [1.0; 4]);
            } else if let Some(t) = tint {
                let id = k.next_window() as f32;
                let mut gm = Mat::new(M_GLASS, [1.0; 3]);
                gm.col = t;
                gm.layer = ((xb - xa) * 10.0).clamp(1.0, 250.0) as u32;
                k.quad_uv([Vec3::new(xa, y, zw), Vec3::new(xb, y, zw), Vec3::new(xb, yb - 0.02, zw), Vec3::new(xa, ya - 0.02, zw)], [[id, 28.0], [id + 0.98, 28.0], [id + 0.98, 28.98], [id, 28.98]], Vec3::Z * s, &gm, [1.0; 4]);
                let f = Fr { o: Vec3::new(xa, 0.0, zw), t: Vec3::X, n: Vec3::Z * s };
                bar(k, &f, [-0.05, 0.05], [y, ya], [0.0, 0.1], &Mat::new(M_METAL, [0.8, 0.81, 0.82]));
            }
        }
        if i == 0 || i + 1 == n {
            let (px, py, s) = if i == 0 { (xa, ya, -1.0f32) } else { (xb, yb, 1.0) };
            let q = [Vec3::new(px, py, z0), Vec3::new(px, py, z1), Vec3::new(px, py, z1) + d, Vec3::new(px, py, z0) + d];
            k.quad_uv(q, [[0.0, 0.0], [z1 - z0, 0.0], [z1 - z0, th], [0.0, th]], (Vec3::X * s - Vec3::Y * 0.3).normalize(), under, [0.9; 4]);
        }
        v += l;
    }
}

/// Roof pitched on both sides of a ring of ranges round a court: outer eaves, a ridge, inner eaves.
/// `ridge` 0..1 is where the ridge lies between the outer wall (0) and the court (1).
#[allow(clippy::too_many_arguments)]
fn ring_roof(k: &mut Kb, st: &Style, x: [f32; 2], z: [f32; 2], wd: f32, top: f32, rise: f32, ridge: f32) {
    let (o, th) = (st.overhang.min(0.6), thickness(st));
    let (soffit, fascia) = eaves_mats(st);
    let rect = |i: f32, y: f32| [Vec3::new(x[0] + i, y, z[0] + i), Vec3::new(x[1] - i, y, z[0] + i), Vec3::new(x[1] - i, y, z[1] - i), Vec3::new(x[0] + i, y, z[1] - i)];
    let rd = wd * ridge;
    let so = if ridge > 0.05 { rise / rd } else { 0.0 };
    let si = rise / (wd - rd);
    let ro = rect(rd, top + rise + th);
    let inn = rect(wd + o, top - o * si + th);
    let out = rect(-o, top - o * so + th);
    for i in 0..4 {
        let j = (i + 1) % 4;
        if ridge > 0.05 {
            roof_plane(k, out[i], out[j], ro[j], ro[i], th, &st.roof_mat, &soffit, &fascia);
            ridge_cap(k, out[i], ro[i], &st.roof_mat, 0.1);
        } else {
            let (f, len) = walls_of(x[0], x[1], z[0], z[1])[i];
            panel(k, &f, [0.0, len], [top, top + rise + th], 0.0, &st.wall_mat);
            cuboid_on(k, &f, [-0.05, len + 0.05], [top + rise + th - 0.02, top + rise + th + 0.12], [-0.25, 0.08], &st.roof_mat);
        }
        roof_plane(k, inn[i], inn[j], ro[j], ro[i], th, &st.roof_mat, &soffit, &fascia);
        ridge_cap(k, ro[i], ro[j], &st.roof_mat, 0.13);
    }
}

// ------------------------------------------------------------------ parts

/// The strip along the foot of a detached house where no grass grows: gravel to drain the eaves, or soil that the drip
/// from the roof keeps bare. Its outer edge wanders and dips under the grass.
fn bed(k: &mut Kb, st: &Style, s: &KitSpec, x: [f32; 2], z: [f32; 2], out: f32) {
    let mut r = R(s.seed.wrapping_mul(0xA24B_AED4_963E_E407) | 1);
    let gravel = matches!(st.age, Age::Modern | Age::Future) && r.chance(0.6);
    let m = if gravel { Mat::new(M_DIRT, [0.5, 0.48, 0.44]).layer(1) } else { Mat::new(M_DIRT, [0.33, 0.27, 0.2]) };
    let y = s.ground + 0.035;
    // the corners first, so that the sides meet
    let wide: Vec<f32> = (0..4).map(|_| r.range(0.5, 0.7)).collect();
    for (i, (f, len)) in walls_of(x[0], x[1], z[0], z[1]).into_iter().enumerate() {
        let (w0, w1) = (wide[i], wide[(i + 1) % 4]);
        let n = (len / 1.3).ceil().clamp(2.0, 12.0) as usize;
        let mut last = (-w0 - out, w0);
        for j in 1..=n {
            let next = if j == n { (len + out + w1, w1) } else { (len * j as f32 / n as f32, if gravel { r.range(0.58, 0.64) } else { r.range(0.4, 0.78) }) };
            let ((a, wa), (b, wb)) = (last, next);
            let (ia, ib) = (a.max(-out), b.min(len + out));
            // one sloping strip: where it dips under the grass is its edge
            k.quad_uv([f.at(a, y - 0.09, out + wa), f.at(b, y - 0.09, out + wb), f.at(ib, y + 0.03, out - 0.02), f.at(ia, y + 0.03, out - 0.02)], [[a, out + wa], [b, out + wb], [ib, 0.0], [ia, 0.0]], (Vec3::Y * 4.0 + f.n).normalize(), &m, [0.95, 0.95, 0.7, 0.7]);
            last = next;
        }
    }
}

/// The base: a footing, a water table, and on falling ground a proper basement storey instead of a blank block.
fn plinth(k: &mut Kb, st: &Style, s: &KitSpec, x: [f32; 2], z: [f32; 2]) {
    let foot = -s.plinth.max(0.3);
    if s.stilts {
        let post = Mat::new(M_WOOD, [0.3, 0.23, 0.17]);
        let (nx, nz) = (((x[1] - x[0]) / 3.0).ceil().clamp(1.0, 8.0) as usize, ((z[1] - z[0]) / 3.0).ceil().clamp(1.0, 8.0) as usize);
        for i in 0..=nx {
            for j in 0..=nz {
                let p = Vec3::new(x[0] + 0.2 + (x[1] - x[0] - 0.4) * i as f32 / nx as f32, 0.0, z[0] + 0.2 + (z[1] - z[0] - 0.4) * j as f32 / nz as f32);
                k.prism(p, 0.13, foot.min(-0.5), -0.25, 6, &post, false);
            }
        }
        cuboid(k, [x[0] - 0.15, x[1] + 0.15], [-0.25, 0.05], [z[0] - 0.15, z[1] + 0.15], &Mat::new(M_WOOD, [0.38, 0.3, 0.22]));
        return;
    }
    let out = if st.party { 0.03 } else { 0.06 };
    // (houses only: round offices and towers the pavement comes up to the wall, often lower than the plot was laid out,
    // and the strip would stick out over it like a shelf)
    if s.ground < -0.05 && !st.party && s.floors <= 3 && s.category != "commercial" {
        bed(k, st, s, x, z, out);
    }
    // the floor plate shows at doors and arcades
    cuboid(k, [x[0] - 0.01, x[1] + 0.01], [foot, 0.056], [z[0] - 0.01, z[1] + 0.01], &if st.plinth.id == M_BRICK { Mat::new(M_PAVING, [0.6, 0.57, 0.52]) } else { st.plinth });
    let deep = s.plinth > 1.7 && !matches!(st.wall, WallKind::Metal);
    let low = -0.35;
    for (i, (f, len)) in walls_of(x[0], x[1], z[0], z[1]).into_iter().enumerate() {
        if st.party && i % 2 == 1 {
            continue;
        }
        let e = if i % 2 == 0 { out } else { 0.0 };
        if deep {
            // walls go on down over a rough footing; small lights where the ground falls away
            let y0 = foot + (s.plinth - 1.7).min(0.7);
            slab(k, &f, [-e - 0.05, len + e + 0.05], [foot, y0], [0.0, out + 0.05], &st.plinth);
            slab(k, &f, [-e, len + e], [y0, -0.14], [0.0, out], if matches!(st.wall, WallKind::Brick | WallKind::Stone | WallKind::Rubble | WallKind::Mud) { &st.wall_mat } else { &st.base_mat });
            slab(k, &f, [-e - 0.04, len + e + 0.04], [-0.14, 0.04], [0.0, out + 0.05], &st.sill);
            if !(i == 0 && st.garden) && s.plinth > 2.0 {
                let (cs, _) = bays(len, st.bay * 1.3, false);
                for c in cs {
                    if i == 0 && (c - len * 0.5).abs() < 1.6 {
                        continue;
                    }
                    let g = f.shift(0.0, out);
                    let (u, y) = ([c - 0.42, c + 0.42], [-0.85, -0.35]);
                    glass(k, &g, u, y, 0.005, st.glass_tint, false);
                    frame(k, &g, u, y, 0.06, [0.0, 0.03], &st.frame);
                }
            }
        } else {
            slab(k, &f, [-e, len + e], [foot, 0.05], [0.0, out], &st.plinth);
        }
    }
}

/// Steps down from the door sill to the ground, with a landing and rails once there are more than a few.
fn steps(k: &mut Kb, st: &Style, f: &Fr, u: f32, w: f32, y0: f32, drop: f32) {
    let n = ((drop + 0.05) / 0.17).ceil().max(1.0) as usize;
    let drop = (n as f32 * 0.15).max(drop);
    let hw = w * 0.5 + 0.3;
    let land = if n > 3 && !st.party { 1.1 } else { 0.35 };
    let foot = y0 - drop - 0.4;
    let sm = if st.age == Age::Old { st.plinth } else { st.sill };
    let going = 0.29;
    for i in 0..n {
        let top = y0 + 0.02 - i as f32 * drop / n as f32;
        let (a, b) = if i == 0 { (0.0, land) } else { (land + (i - 1) as f32 * going, land + i as f32 * going) };
        tread(k, f, [u - hw, u + hw], [foot, top], [a, b], &sm);
        if i == 0 {
            // whole, as it may stand off a curved foot
            cuboid_on(k, f, [u - hw, u + hw], [foot, top], [a, b], &sm);
        } else {
            slab(k, f, [u - hw, u + hw], [foot, top], [a, b], &sm);
        }
    }
    // (the steps of a row of timber shops stand open to the street)
    if n > 4 && !(st.asian && st.party) {
        let old = st.age == Age::Old;
        // (iron rails are later than the middle ages: before them oak)
        let rm = if old { Mat::new(M_WOOD, [0.35, 0.3, 0.24]) } else { Mat::new(M_METAL, [0.13, 0.13, 0.14]) };
        let th = if old { 0.075 } else { 0.05 };
        let end = land + (n - 1) as f32 * going;
        let ye = y0 - drop * (n - 1) as f32 / n as f32;
        for s in [-1.0f32, 1.0] {
            let x = u + s * (hw - 0.06);
            k.beam(f.at(x, y0 + 0.95, 0.02), f.at(x, y0 + 0.95, land), f.t, th, th * 0.8, &rm);
            k.beam(f.at(x, y0 + 0.95, land), f.at(x, ye + 0.95, end), f.t, th, th * 0.8, &rm);
            let np = ((end / 0.9).ceil() as usize).max(2);
            for i in 0..=np {
                let d = 0.05 + (end - 0.08) * i as f32 / np as f32;
                let y = if d < land { y0 } else { y0 + (ye - y0) * (d - land) / (end - land).max(0.1) };
                k.beam(f.at(x, y - 0.1, d), f.at(x, y + 0.95, d), f.t, th * 0.7, th * 0.7, &rm);
            }
        }
    }
}

/// The way in at x = 0 of the front wall: steps, or a balcony when the real door is a level below.
fn entrance(k: &mut Kb, st: &Style, s: &KitSpec, z: f32) {
    let f = Fr::new(Vec3::new(0.0, 0.0, z), Vec3::X);
    let w = door_size(s, st, s.floor_h.max(2.2)).0;
    if st.garden {
        garden_level(k, st, s, &f);
        balcony(k, st, &f, [-w * 0.5 - 0.7, w * 0.5 + 0.7], 0.0, 1.1, 2);
    } else {
        steps(k, st, &f, 0.0, w, 0.0, st.door_drop);
    }
}

/// The front of a garden level: where the ground falls a storey or more in front of the house, the base
/// has its own front door at the ground and windows either side, as hillside houses are built.
fn garden_level(k: &mut Kb, st: &Style, s: &KitSpec, f0: &Fr) {
    let drop = s.door_drop.min(s.plinth);
    let y0 = -drop;
    let half = s.w * 0.5;
    let f = f0.shift(-half, 0.16);
    let mut gs = st.clone();
    gs.garden = false;
    gs.shutter = None;
    let (c, dh) = (half, 2.1f32.min(drop - 0.35));
    let mut ops = vec![Op::new(K::Door, c, 1.0, y0, dh)];
    let wh = 1.3f32.min(drop - 1.35);
    if wh > 0.5 {
        for u in bays(s.w, st.bay, true).0 {
            if (u - c).abs() > 1.4 {
                ops.push(Op::new(K::Win, u, st.win_w.min(1.3), y0 + 0.85, wh));
            }
        }
    }
    wall(k, &gs, &f, s.w, y0 - 0.4, -0.16, &ops, &if matches!(st.wall, WallKind::Siding | WallKind::Timber | WallKind::HalfTimber) { st.base_mat } else { st.wall_mat });
    // returns and top of the thickened wall
    for (u, sg) in [(0.0, -1.0f32), (s.w, 1.0)] {
        let q = [f.at(u, y0 - 0.4, -0.16), f.at(u, y0 - 0.4, 0.0), f.at(u, -0.16, 0.0), f.at(u, -0.16, -0.16)];
        k.quad_uv(q, [[0.0, 0.0], [0.16, 0.0], [0.16, drop], [0.0, drop]], f.t * sg, &st.wall_mat, [0.8; 4]);
    }
    slab(k, &f, [-0.04, s.w + 0.04], [-0.16, -0.012], [-0.16, 0.05], &st.sill);
    slab(k, &f, [c - 0.8, c + 0.8], [y0 - 0.4, y0 + 0.02], [0.0, 0.5], &st.sill);
}

/// Glass with nothing of its own behind it: the street, the wall and the sky show through (entity.wgsl `fs_glass`).
pub fn clear_glass() -> Mat {
    Mat::new(M_GLASS, [0.955, 0.985, 0.975]).layer(255)
}

/// A slab with rails: style 0 glass or solid panels, 1 panel in the accent colour, 2 iron bars.
#[allow(clippy::too_many_arguments)]
fn balcony(k: &mut Kb, st: &Style, f: &Fr, u: [f32; 2], y: f32, deep: f32, rail: u8) {
    let conc = if matches!(st.age, Age::Modern | Age::Future) { Mat::new(M_CONCRETE, [0.82, 0.81, 0.78]) } else { st.sill };
    slab(k, f, u, [y - 0.18, y], [0.0, deep], &conc);
    let iron = Mat::new(M_METAL, [0.14, 0.15, 0.16]);
    let (m, th) = match rail {
        0 => (clear_glass(), 0.02),
        1 => (st.accent, 0.04),
        _ => (iron, 0.03),
    };
    let (y0, y1) = (y + 0.06, y + 1.02);
    // three sides, seen from both faces
    let sides = [(f.at(u[0], 0.0, deep - 0.05), f.at(u[1], 0.0, deep - 0.05), f.n), (f.at(u[0] + 0.02, 0.0, 0.0), f.at(u[0] + 0.02, 0.0, deep - 0.05), f.t), (f.at(u[1] - 0.02, 0.0, 0.0), f.at(u[1] - 0.02, 0.0, deep - 0.05), f.t)];
    for (a, b, n) in sides {
        let l = (b - a).length();
        let t = (b - a) / l;
        let c = (a + b) * 0.5;
        if rail == 2 {
            let nb = (l / if st.lite { 0.3 } else { 0.16 }).round().max(2.0) as usize;
            for i in 0..=nb {
                let p = a + t * l * i as f32 / nb as f32;
                k.obox(p + Vec3::Y * (y0 + y1) * 0.5, [t, Vec3::Y, n], Vec3::new(0.012, (y1 - y0) * 0.5, 0.012), &m);
            }
            k.obox(c + Vec3::Y * (y0 + 0.03), [t, Vec3::Y, n], Vec3::new(l * 0.5, 0.02, 0.02), &m);
        } else {
            // panes or panels between slim posts, with a gap to each other
            let np = if st.lite || k.m.triangles() > 16_000 { 1 } else { (l / 1.4).round().max(1.0) as usize };
            for i in 0..np {
                let p = a + t * l * (i as f32 + 0.5) / np as f32;
                let gap = if np > 1 { 0.015 } else { 0.0 };
                k.obox(p + Vec3::Y * (y0 + y1 - 0.04) * 0.5, [t, Vec3::Y, n], Vec3::new(l * 0.5 / np as f32 - gap, (y1 - y0) * 0.5 - 0.02, th * 0.5), &m);
            }
            for i in 1..np {
                let p = a + t * l * i as f32 / np as f32 - n * (th * 0.5 + 0.015);
                k.obox(p + Vec3::Y * (y - 0.02 + y1) * 0.5, [t, Vec3::Y, n], Vec3::new(0.014, (y1 - y + 0.02) * 0.5, 0.014), &iron);
            }
        }
        k.obox(c + Vec3::Y * (y1 + 0.03), [t, Vec3::Y, n], Vec3::new(l * 0.5, 0.025, 0.035), &iron);
    }
}

/// A stack through the roof: shaft, oversailing courses, cap and pots.
#[allow(clippy::too_many_arguments)]
fn chimney(k: &mut Kb, st: &Style, x: f32, z: f32, y0: f32, y1: f32, w: f32, d: f32, pots: usize) {
    // clay pots came with coal: before that a stack of rough stone is open at the top
    let pots = if st.age == Age::Old { 0 } else { pots };
    let cm = match st.wall {
        WallKind::Stone | WallKind::Rubble => Mat::new(M_STONE, [0.6, 0.58, 0.54]),
        _ if st.age == Age::Old && st.wall != WallKind::Brick => Mat::new(M_RUBBLE, [0.58, 0.54, 0.48]),
        WallKind::Brick => Mat { tint: true, col: Vec3::ONE, ..st.wall_mat },
        _ => Mat::new(M_BRICK, [0.5, 0.3, 0.24]),
    };
    let (hw, hd) = (w * 0.5, d * 0.5);
    cuboid(k, [x - hw, x + hw], [y0, y1 - 0.3], [z - hd, z + hd], &cm);
    cuboid(k, [x - hw - 0.04, x + hw + 0.04], [y1 - 0.3, y1 - 0.18], [z - hd - 0.04, z + hd + 0.04], &cm);
    cuboid(k, [x - hw - 0.08, x + hw + 0.08], [y1 - 0.18, y1], [z - hd - 0.08, z + hd + 0.08], &st.sill);
    let pot = Mat::new(M_TILE, [0.6, 0.35, 0.25]);
    for i in 0..pots {
        let t = (i as f32 + 0.5) / pots as f32 - 0.5;
        let p = if w > d { Vec3::new(x + t * w, 0.0, z) } else { Vec3::new(x, 0.0, z + t * d) };
        lathe(k, p, &[(0.11, y1), (0.09, y1 + 0.3), (0.12, y1 + 0.32), (0.12, y1 + 0.38)], 8, 0.0, true, true, &pot);
    }
}

/// A column with base and capital: order 0 plain (Tuscan), 1 fluted-looking with a wide capital, 2 slim steel, 3 timber post.
fn column(k: &mut Kb, c: Vec3, r: f32, y0: f32, y1: f32, order: u8, m: &Mat) {
    let n = if r > 0.35 { 14 } else { 10 };
    match order {
        2 => lathe(k, c, &[(r, y0), (r, y1)], 8, 0.0, true, false, m),
        3 => {
            cuboid(k, [c.x - r, c.x + r], [y0, y1], [c.z - r, c.z + r], m);
        }
        _ => {
            square(k, c, &[(r * 1.35, y0), (r * 1.35, y0 + r * 0.45)], true, m);
            let h = y1 - r * if order == 1 { 1.3 } else { 0.7 };
            lathe(k, c, &[(r * 1.22, y0 + r * 0.45), (r * 1.22, y0 + r * 0.75), (r, y0 + r * 0.9), (r * 0.99, y0 + (h - y0) * 0.33), (r * 0.84, h), (r * 0.98, h + r * 0.1)], n, 0.0, true, true, m);
            if order == 1 {
                lathe(k, c, &[(r * 0.86, h), (r * 0.95, h + r * 0.6), (r * 1.3, y1 - r * 0.25)], n, 0.0, true, true, m);
            }
            square(k, c, &[(r * 0.9, y1 - r * 0.5), (r * 1.3, y1 - r * 0.25), (r * 1.3, y1)], true, m);
        }
    }
}

/// A portico: columns on a stylobate, entablature and pediment (or a flat top with a balustrade).
#[allow(clippy::too_many_arguments)]
fn portico(k: &mut Kb, st: &Style, s: &KitSpec, zw: f32, half: f32, deep: f32, h: f32, cols: usize, pediment: bool) {
    let sm = st.sill;
    let f = Fr::new(Vec3::new(-half, 0.0, zw), Vec3::X);
    let w = half * 2.0;
    let r = (h * 0.055).clamp(0.16, 0.7);
    cuboid_on(k, &f, [-0.25, w + 0.25], [-s.plinth.max(0.3), 0.04], [0.0, deep + 0.2], &st.plinth);
    tread(k, &f, [-0.25, w + 0.25], [-s.plinth.max(0.3), 0.04], [0.0, deep + 0.2], &st.plinth);
    for i in 0..cols {
        let t = i as f32 / (cols - 1) as f32;
        // a wider middle bay in front of the door
        let t = if cols % 2 == 0 && cols > 2 { t + (0.5 - t) * -0.06 * (1.0 - (2.0 * t - 1.0).abs()) } else { t };
        column(k, f.at(r * 1.3 + (w - r * 2.6) * t, 0.0, deep - r * 1.3), r, 0.04, h, 1, &sm);
        if i == 0 || i + 1 == cols {
            let u = r * 1.3 + (w - r * 2.6) * t;
            slab(k, &f, [u - r, u + r], [0.04, h], [0.0, 0.12], &sm);
        }
    }
    let eh = (h * 0.16).clamp(0.35, 1.8);
    cuboid_on(k, &f, [0.0, w], [h, h + eh * 0.7], [0.0, deep], &sm);
    cuboid_on(k, &f, [-0.2, w + 0.2], [h + eh * 0.7, h + eh], [0.0, deep + 0.2], &sm);
    if !st.sign.is_empty() {
        // the name in bronze letters along the frieze
        let lh = eh * 0.38;
        letters(k, st, &f, [0.0, w], h + (eh * 0.7 - lh) * 0.5, lh, deep, &Mat::new(M_METAL, [0.3, 0.23, 0.14]));
    }
    let y = h + eh;
    if pediment {
        let ph = half * 0.42;
        tympanum(k, &f.shift(0.0, deep - 0.3), [-0.2, w + 0.2], y, ph, 0.5, &st.wall_mat, &sm);
        for s in [-1.0f32, 1.0] {
            let e = half + s * (half + 0.25);
            let p = |a: f32, d: f32| f.at(e + (half - e) * a, y + ph * a + 0.02 + (half * 0.09).clamp(0.05, 0.5), d);
            roof_plane(k, p(0.0, 0.0), p(0.0, deep + 0.25), p(1.0, deep + 0.25), p(1.0, 0.0), 0.1, &Mat::new(M_METAL, [0.42, 0.46, 0.46]), &sm, &sm);
        }
    } else {
        balustrade(k, &f.shift(0.0, deep), [0.0, w], y, &sm);
        for u in [0.0, w] {
            let g = Fr { o: f.at(u, 0.0, 0.0), t: f.n, n: if u == 0.0 { -f.t } else { f.t } };
            balustrade(k, &g, [0.0, deep], y, &sm);
        }
    }
    // steps right across the front
    let n = ((st.door_drop + 0.05) / 0.16).ceil().max(1.0) as usize;
    for i in 0..n {
        let top = 0.02 - (i + 1) as f32 * st.door_drop.max(0.15) / n as f32;
        let d = deep + 0.2 + i as f32 * 0.32;
        let e = if cols > 3 { 0.25 } else { 0.0 };
        cuboid_on(k, &f, [-e, w + e], [-s.plinth.max(0.4), top], [d, d + 0.32], &sm);
        tread(k, &f, [-e, w + e], [-s.plinth.max(0.4), top], [d, d + 0.32], &sm);
    }
}

/// A stone balustrade on top of a wall face.
fn balustrade(k: &mut Kb, f: &Fr, u: [f32; 2], y: f32, m: &Mat) {
    let len = u[1] - u[0];
    let np = (len / 3.0).round().max(1.0) as usize;
    cuboid_on(k, f, u, [y, y + 0.14], [-0.3, 0.0], m);
    cuboid_on(k, f, u, [y + 0.82, y + 0.95], [-0.32, 0.02], m);
    for i in 0..=np {
        let c = u[0] + 0.18 + (len - 0.36) * i as f32 / np as f32;
        cuboid_on(k, f, [c - 0.17, c + 0.17], [y + 0.14, y + 0.82], [-0.31, 0.01], m);
        if i < np {
            let gap = (len - 0.36) / np as f32;
            let nb = ((gap - 0.34) / 0.32).floor().clamp(1.0, 9.0) as usize;
            for j in 0..nb {
                let p = f.at(c + 0.17 + (gap - 0.34) * (j as f32 + 0.5) / nb as f32, 0.0, -0.15);
                lathe(k, p, &[(0.05, y + 0.14), (0.1, y + 0.32), (0.05, y + 0.66), (0.07, y + 0.82)], 6, 0.0, true, false, m);
            }
        }
    }
}

/// The name of a public building on a board: pale letters on a dark ground, or the other way round.
fn name_board(k: &mut Kb, st: &Style, f: &Fr, u: [f32; 2], y: [f32; 2], out: f32) {
    let seed = crate::architect::geom::hash_str(&st.sign);
    let (board, ink) = [([0.13, 0.17, 0.28], [0.95, 0.95, 0.93]), ([0.1, 0.1, 0.11], [0.94, 0.93, 0.9]), ([0.86, 0.86, 0.83], [0.12, 0.13, 0.16]), ([0.12, 0.24, 0.2], [0.94, 0.92, 0.84])][seed as usize % 4];
    slab(k, f, u, y, [0.0, out], &Mat::new(M_PAINT, board));
    let h = ((y[1] - y[0]) * 0.5).min(0.62);
    letters(k, st, f, u, (y[0] + y[1] - h) * 0.5, h, out, &Mat::new(M_PAINT, ink));
}

/// The name in raised letters on a wall, the foot of its capitals at `y`.
#[allow(clippy::too_many_arguments)]
fn letters(k: &mut Kb, st: &Style, f: &Fr, u: [f32; 2], y: f32, h: f32, out: f32, m: &Mat) {
    k.named = true;
    let face = super::super::lettering::face_for(st.year, &st.region, "official", 1);
    let name = if st.year < 1930 { st.sign.to_uppercase() } else { st.sign.clone() };
    // the reader faces the wall, so the line runs towards -u
    super::super::lettering::write(k, f.at((u[0] + u[1]) * 0.5, y, out), -f.t, Vec3::Y, &super::super::lettering::Text::new(&name, face, h).fit((u[1] - u[0]) * 0.92).raised(0.045), m);
}

/// A row of dentils and a deep cornice on one wall face at height `y` (its top).
fn sign_band(k: &mut Kb, st: &Style, f: &Fr, u: [f32; 2], y: [f32; 2], out: f32, r: &mut R) {
    if !st.sign.is_empty() {
        name_board(k, st, f, u, y, out);
        return;
    }
    let board = Mat::new(M_PAINT, r.pick(&[[0.12, 0.22, 0.17], [0.13, 0.17, 0.28], [0.4, 0.1, 0.1], [0.1, 0.1, 0.11], [0.55, 0.42, 0.2], [0.18, 0.32, 0.36], [0.85, 0.83, 0.77]]));
    slab(k, f, u, y, [0.0, out], &board);
    // the name is hung on it as an entity of its own (signs.rs)
    k.signs.push(crate::architect::signs::SignSpot::flat(f.at((u[0] + u[1]) * 0.5, (y[0] + y[1]) * 0.5, out), f.n, u[1] - u[0], y[1] - y[0]));
}

/// A canvas awning in stripes, sloping out over the pavement.
fn awning(k: &mut Kb, f: &Fr, u: [f32; 2], y: f32, deep: f32, a: &Mat, b: &Mat) {
    let n = if a.col == b.col { 1 } else { ((u[1] - u[0]) / 0.35).round().max(2.0) as usize };
    let drop = deep * 0.42;
    let nn = (f.n * drop + Vec3::Y * deep).normalize();
    for i in 0..n {
        let (p, q) = (u[0] + (u[1] - u[0]) * i as f32 / n as f32, u[0] + (u[1] - u[0]) * (i + 1) as f32 / n as f32);
        let m = if i % 2 == 0 { a } else { b };
        let c = [f.at(p, y, 0.02), f.at(q, y, 0.02), f.at(q, y - drop, deep), f.at(p, y - drop, deep)];
        let uv = [[p, 0.0], [q, 0.0], [q, deep], [p, deep]];
        k.quad_uv(c, uv, nn, m, [1.0; 4]);
        k.quad_uv(c.map(|v| v - Vec3::Y * 0.02), uv, -nn, m, [0.6; 4]);
        // valance
        let v = [f.at(p, y - drop, deep), f.at(q, y - drop, deep), f.at(q, y - drop - 0.2, deep), f.at(p, y - drop - 0.2, deep)];
        k.quad_uv(v, uv, f.n, m, [1.0; 4]);
        k.quad_uv(v.map(|v| v - f.n * 0.01), uv, -f.n, m, [0.6; 4]);
    }
    let old = a.id != M_PAINT;
    let iron = if old { Mat::new(M_WOOD, [0.34, 0.25, 0.17]).layer(1) } else { Mat::new(M_METAL, [0.2, 0.2, 0.2]) };
    let thick = if old { 0.05 } else { 0.03 };
    for e in u {
        k.beam(f.at(e, y - drop - 0.02, deep - 0.03), f.at(e, y - drop - 0.25, 0.0), f.t, thick, thick, &iron);
    }
}

/// The front wall of a shop: pilasters, stall risers, plate glass, a recessed door, a sign band and an awning.
#[allow(clippy::too_many_arguments)]
fn shop_wall(k: &mut Kb, st: &Style, s: &KitSpec, m: &Mass, f: &Fr, len: f32, upper: &[Op], r: &mut R) {
    let y0 = m.y0;
    let h = (m.fh - 0.75).clamp(2.2, 3.4);
    let door_u = f.u_of(Vec3::ZERO);
    let (dw, rec) = (1.1f32, 0.9f32);
    let modern = matches!(st.age, Age::Modern | Age::Future);
    // one hole per shop unit; a pier between units
    let units = (len / 7.5).round().max(1.0) as usize;
    let units = if units % 2 == 0 { units + 1 } else { units };
    let uw = len / units as f32;
    let mut ops: Vec<Op> = upper.to_vec();
    for i in 0..units {
        ops.push(Op { hood: 9, ..Op::new(K::Void(0.12), (i as f32 + 0.5) * uw, uw - 0.6, y0 + 0.05, h - 0.05) });
    }
    wall(k, st, f, len, y0, m.top(), &ops, &st.wall_mat);
    let shop_paint = Mat::new(M_PAINT, r.pick(&[[0.12, 0.22, 0.17], [0.13, 0.17, 0.28], [0.35, 0.1, 0.1], [0.2, 0.2, 0.21], [0.5, 0.5, 0.45]]));
    let fm = if modern { Mat::new(M_METAL, [0.2, 0.21, 0.22]) } else { shop_paint };
    for i in 0..units {
        let (a, b) = (i as f32 * uw + 0.3, (i + 1) as f32 * uw - 0.3);
        let c = if a < door_u && b > door_u { door_u } else { (a + b) * 0.5 };
        let riser = if modern { 0.35 } else { 0.55 };
        let d = -0.12;
        // display windows either side of the recessed entry
        for (p, q) in [(a, c - dw * 0.5 - 0.35), (c + dw * 0.5 + 0.35, b)] {
            if q - p < 0.25 {
                continue;
            }
            slab(k, f, [p, q], [y0 + 0.05, y0 + riser], [d, d + 0.08], &fm);
            glass(k, f, [p, q], [y0 + riser, y0 + h], d, st.glass_tint, true);
            let n = ((q - p) / 1.7).round().max(1.0) as usize;
            for j in 0..=n {
                let u = p + (q - p) * j as f32 / n as f32;
                bar(k, f, [(u - 0.035).max(p), (u + 0.035).min(q)], [y0 + riser, y0 + h], [d, d + 0.07], &fm);
            }
            if !modern {
                bar(k, f, [p, q], [y0 + h - 0.55, y0 + h - 0.48], [d, d + 0.07], &fm);
            }
            bar(k, f, [p, q], [y0 + riser, y0 + riser + 0.06], [d, d + 0.1], &fm);
        }
        // the entry: splayed glass cheeks, soffit and door
        let (o0, o1, i0, i1) = (c - dw * 0.5 - 0.35, c + dw * 0.5 + 0.35, c - dw * 0.5, c + dw * 0.5);
        for (p, q, sg) in [(o0, i0, 1.0f32), (o1, i1, -1.0)] {
            let t = (f.at(q, 0.0, d - rec) - f.at(p, 0.0, d)).normalize();
            let n = Vec3::Y.cross(t);
            let g = Fr { o: f.at(p, 0.0, d), t, n: if n.dot(f.t) * sg > 0.0 { n } else { -n } };
            let l = (f.at(q, 0.0, d - rec) - f.at(p, 0.0, d)).length();
            glass(k, &g, [0.0, l], [y0 + riser, y0 + h], 0.0, st.glass_tint, true);
            slab(k, &g, [0.0, l], [y0 + 0.05, y0 + riser], [-0.01, 0.03], &fm);
        }
        k.quad_uv([f.at(o0, y0 + h, d), f.at(o1, y0 + h, d), f.at(i1, y0 + h, d - rec), f.at(i0, y0 + h, d - rec)], [[0.0; 2], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], -Vec3::Y, &Mat::new(M_PAINT, [0.85, 0.84, 0.8]), [0.6; 4]);
        let g = f.shift(0.0, d - rec);
        if modern {
            glass(k, &g, [i0, i1], [y0 + 0.05, y0 + 2.2], 0.0, st.glass_tint, true);
            frame(k, &g, [i0, i1], [y0 + 0.05, y0 + 2.2], 0.07, [0.0, 0.05], &fm);
        } else {
            leaves(k, st, &g, [i0, i1], [y0 + 0.05, y0 + 2.2], 0.0);
        }
        glass(k, &g, [i0, i1], [y0 + 2.2, y0 + h], 0.0, st.glass_tint, true);
        bar(k, &g, [i0, i1], [y0 + 2.17, y0 + 2.25], [0.0, 0.06], &fm);
        // pilasters, sign and cornice
        for p in [a - 0.22, b] {
            slab(k, f, [p, p + 0.22], [y0 + 0.05, y0 + h + 0.55], [0.0, 0.09], &fm);
        }
        sign_band(k, st, f, [a, b], [y0 + h, y0 + h + 0.5], 0.06, r);
        slab(k, f, [a - 0.24, b + 0.24], [y0 + h + 0.5, y0 + h + 0.62], [0.0, 0.2], &fm);
        if r.chance(0.55) && s.era != "ancient" {
            let c1 = Mat::new(M_PAINT, r.pick(&[[0.55, 0.12, 0.12], [0.12, 0.32, 0.22], [0.15, 0.25, 0.45], [0.75, 0.5, 0.15], [0.3, 0.3, 0.32]]));
            awning(k, f, [a + 0.05, b - 0.05], y0 + h, 1.15, &c1, &Mat::new(M_PAINT, [0.92, 0.9, 0.84]));
        }
    }
}

/// A flat canopy on wall ties or slim posts over an entrance.
#[allow(clippy::too_many_arguments)]
fn canopy(k: &mut Kb, f: &Fr, u: [f32; 2], y: f32, deep: f32, th: f32, posts: usize, m: &Mat) {
    cuboid_on(k, f, u, [y, y + th], [0.0, deep], m);
    let steel = Mat::new(M_METAL, [0.7, 0.71, 0.72]);
    if posts == 0 {
        for e in [u[0] + 0.25, u[1] - 0.25] {
            k.beam(f.at(e, y + th, deep * 0.8), f.at(e, y + th + deep * 0.6, 0.0), f.t, 0.04, 0.04, &steel);
        }
    }
    for i in 0..posts {
        let p = u[0] + 0.3 + (u[1] - u[0] - 0.6) * i as f32 / (posts.max(2) - 1) as f32;
        column(k, f.at(p, 0.0, deep - 0.35), 0.09, -0.3, y, 2, &steel);
    }
}

/// Lift overrun, plant and vents on a flat roof.
fn roof_plant(k: &mut Kb, st: &Style, x: [f32; 2], z: [f32; 2], y: f32, floors: u32, r: &mut R) {
    let (w, d) = (x[1] - x[0], z[1] - z[0]);
    if w < 5.0 || d < 5.0 || !matches!(st.age, Age::Modern | Age::Future) {
        return;
    }
    let mut zc = z[0] + d * r.range(0.35, 0.6);
    if floors >= 3 {
        // stair and lift head, faced like the building
        let (hw, hd, h) = ((w * 0.14).clamp(1.3, 5.0), (d * 0.09).clamp(1.6, 6.0), 2.6 + (floors > 8) as u32 as f32 * 1.4);
        let cx = (x[0] + x[1]) * 0.5 + w * r.range(-0.12, 0.12);
        cuboid(k, [cx - hw, cx + hw], [y, y + h], [zc - hd, zc + hd], &st.wall_mat);
        cuboid(k, [cx - hw - 0.15, cx + hw + 0.15], [y + h, y + h + 0.18], [zc - hd - 0.15, zc + hd + 0.15], &st.sill);
        let f = Fr::new(Vec3::new(cx - hw, 0.0, zc - hd), Vec3::X);
        panel(k, &f, [hw * 0.4, hw * 0.4 + 0.95], [y + 0.02, y + 2.1], 0.02, &Mat::new(M_METAL, [0.4, 0.42, 0.44]));
        for i in 0..3 {
            let a = hw * 0.5 + 1.2 + i as f32 * 0.02;
            if i == 0 && hw > 1.5 {
                panel(k, &f, [a, a + 0.8], [y + 1.2, y + 1.9], 0.02, &Mat::new(M_METAL, [0.25, 0.26, 0.27]).layer(1));
            }
        }
        zc += hd + 2.0;
    }
    // air handlers: a cased box on legs with a fan or two on top
    let units = ((w * d) / 260.0).ceil().clamp(1.0, 5.0) as usize;
    let mm = Mat::new(M_METAL, [0.66, 0.67, 0.68]);
    let dark = Mat::new(M_METAL, [0.18, 0.18, 0.19]);
    for i in 0..units {
        let (uw, ud, uh) = (r.range(0.9, 1.6), r.range(0.7, 1.1), r.range(0.9, 1.5));
        let ux = x[0] + 1.6 + uw + (w - 3.2 - 2.0 * uw).max(0.0) * r.f();
        let uz = if i == 0 && zc + 1.5 < z[1] - 1.0 { zc } else { z[0] + 1.6 + ud + (d * 0.3 - ud).max(0.0) * r.f() + (i % 2) as f32 * (d * 0.62) };
        let uz = uz.min(z[1] - 1.4 - ud);
        cuboid(k, [ux - uw, ux + uw], [y + 0.25, y + 0.25 + uh], [uz - ud, uz + ud], &mm);
        cuboid(k, [ux - uw + 0.1, ux + uw - 0.1], [y, y + 0.25], [uz - ud + 0.1, uz + ud - 0.1], &dark);
        for j in [-0.5f32, 0.5] {
            lathe(k, Vec3::new(ux + uw * j, 0.0, uz), &[(ud * 0.62, y + 0.25 + uh), (ud * 0.62, y + 0.4 + uh), (ud * 0.5, y + 0.4 + uh), (0.08, y + 0.3 + uh)], 10, 0.0, false, true, &dark);
        }
    }
    if w > 11.0 && d > 11.0 {
        // a duct on feet from the units to the middle, with a bend down into the roof
        let zd = z[0] + d * r.range(0.2, 0.32);
        let (xa, xb) = (x[0] + w * r.range(0.12, 0.25), x[0] + w * r.range(0.6, 0.85));
        cuboid(k, [xa, xb], [y + 0.35, y + 0.95], [zd - 0.35, zd + 0.35], &mm);
        cuboid(k, [xb - 0.7, xb], [y, y + 0.35], [zd - 0.35, zd + 0.35], &mm);
        cuboid(k, [xa, xa + 0.2], [y, y + 0.35], [zd - 0.3, zd + 0.3], &dark);
        // rooflights on kerbs, and a walkway of pads to them
        let zl = z[0] + d * r.range(0.72, 0.82);
        let n = (w / 7.0).clamp(1.0, 4.0) as usize;
        let from = x[0] + w * 0.12;
        for i in 0..n {
            let cx = from + 1.0 + i as f32 * 3.2;
            cuboid(k, [cx - 0.75, cx + 0.75], [y, y + 0.3], [zl - 0.6, zl + 0.6], &Mat::new(M_METAL, [0.5, 0.5, 0.5]));
            cuboid(k, [cx - 0.65, cx + 0.65], [y + 0.3, y + 0.42], [zl - 0.5, zl + 0.5], &Mat::new(M_PAINT, [0.55, 0.6, 0.62]));
        }
        k.rect(Vec3::new(x[0] + w * 0.08, y + 0.03, zl - 0.95), Vec3::X, -Vec3::Z, 0.0, w * 0.8, 0.0, 0.7, Vec2::ZERO, &Mat::new(M_ROOFING, [0.3, 0.3, 0.3]), [1.0, 1.0]);
    }
    for _ in 0..2 {
        let (vx, vz) = (x[0] + 1.0 + (w - 2.0) * r.f(), z[0] + 1.0 + (d - 2.0) * r.f());
        lathe(k, Vec3::new(vx, 0.0, vz), &[(0.1, y), (0.1, y + 0.5), (0.2, y + 0.55), (0.0, y + 0.72)], 8, 0.0, true, false, &mm);
    }
}

/// A canted or square bay standing out from a wall over `floors` storeys, with its own roof.
#[allow(clippy::too_many_arguments)]
fn bay_window(k: &mut Kb, st: &Style, f: &Fr, u: f32, w: f32, out: f32, y0: f32, floors: u32, fh: f32, canted: bool, foot: f32) {
    let c = if canted { out * 0.85 } else { 0.0 };
    let pts = [f.at(u - w * 0.5, 0.0, 0.0), f.at(u - w * 0.5 + c, 0.0, out), f.at(u + w * 0.5 - c, 0.0, out), f.at(u + w * 0.5, 0.0, 0.0)];
    let mut bs = st.clone();
    bs.shutter = None;
    bs.surround = Trim::None;
    bs.quoins = false;
    let top = y0 + floors as f32 * fh - 0.25;
    for i in 0..3 {
        let (a, b) = (pts[i], pts[i + 1]);
        let l = (b - a).length();
        let g = Fr::new(a, (b - a) / l);
        let mut ops = vec![];
        for fl in 0..floors {
            let y = y0 + fl as f32 * fh;
            let h = (st.win_h).min(fh - 1.15).max(0.9);
            ops.push(Op::new(K::Win, l * 0.5, (l - 0.3).max(0.3), y + 0.7, h));
        }
        wall(k, &bs, &g, l, foot, top, &ops, &st.wall_mat);
        slab(k, &g, [-0.05, l + 0.05], [top - 0.2, top], [0.0, 0.1], &st.trim);
        for fl in 1..floors {
            slab(k, &g, [0.0, l], [y0 + fl as f32 * fh - 0.1, y0 + fl as f32 * fh + 0.05], [0.0, 0.05], &st.trim);
        }
    }
    // a small hipped roof back to the wall
    let e = 0.16;
    let q = [f.at(u - w * 0.5 - e, top, 0.0), f.at(u - w * 0.5 + c - e * 0.6, top, out + e), f.at(u + w * 0.5 - c + e * 0.6, top, out + e), f.at(u + w * 0.5 + e, top, 0.0)];
    let hh = out * 0.75 + 0.15;
    let rp = [f.at(u - w * 0.5 + c * 0.8 + 0.05, top + hh, 0.0), f.at(u + w * 0.5 - c * 0.8 - 0.05, top + hh, 0.0)];
    let rm = if st.roof_mat.id == M_THATCH { Mat::new(M_SLATE, [0.35, 0.34, 0.33]) } else { st.roof_mat };
    let nn = |a: Vec3, b: Vec3, c: Vec3| {
        let n = (b - a).cross(c - a).normalize_or(Vec3::Y);
        if n.y < 0.0 { -n } else { n }
    };
    k.quad_uv([q[1], q[2], rp[1], rp[0]], [[0.0, 0.0], [w, 0.0], [w, 1.0], [0.0, 1.0]], nn(q[1], q[2], rp[1]), &rm, [1.0; 4]);
    k.tri_uv([q[0], q[1], rp[0]], [[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]], nn(q[0], q[1], rp[0]), &rm);
    k.tri_uv([q[2], q[3], rp[1]], [[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]], nn(q[2], q[3], rp[1]), &rm);
    let um = Mat::new(M_PAINT, [0.8, 0.79, 0.75]);
    k.quad_uv(q, [[0.0, 0.0], [w, 0.0], [w, 1.0], [0.0, 1.0]], -Vec3::Y, &um, [0.6; 4]);
    if foot > y0 - 0.2 && foot > 0.5 {
        k.quad_uv(pts.map(|p| p + Vec3::Y * foot), [[0.0, 0.0], [w, 0.0], [w, 1.0], [0.0, 1.0]], -Vec3::Y, &um, [0.6; 4]);
    }
}

/// A covered porch across `u` of a wall, `depth` deep: deck on piers, posts, balusters, a lean-to or gabled roof, steps at `door_u`.
#[allow(clippy::too_many_arguments)]
fn porch(k: &mut Kb, st: &Style, s: &KitSpec, f: &Fr, u: [f32; 2], depth: f32, door_u: f32, craftsman: bool, rail: bool) {
    let (n, t) = (f.n, f.t);
    let ground = -s.door_drop.max(0.2);
    let deck = -0.03;
    let boards = Mat::new(M_WOOD, [0.46, 0.44, 0.41]);
    let white = if st.trim.col.x < 0.2 { st.trim } else { Mat::new(M_PAINT, [0.92, 0.91, 0.88]) };
    cuboid_on(k, f, u, [deck - 0.2, deck], [0.0, depth], &boards);
    tread(k, f, u, [deck - 0.2, deck], [0.0, depth], &boards);
    if deck - 0.2 - ground > 0.05 {
        let sk = if craftsman { st.base_mat } else { Mat::new(M_PAINT, [0.85, 0.84, 0.8]).layer(1) };
        cuboid_on(k, f, [u[0] + 0.05, u[1] - 0.05], [ground - 0.4, deck - 0.2], [0.0, depth - 0.06], &sk);
    }
    let ph = 2.5f32;
    let np = (((u[1] - u[0]) / 2.9).ceil() as usize).max(1);
    let mut posts: Vec<f32> = (0..=np).map(|i| u[0] + 0.18 + (u[1] - u[0] - 0.36) * i as f32 / np as f32).collect();
    // keep the way in clear
    for p in &mut posts {
        if (*p - door_u).abs() < 0.9 {
            *p = door_u + if *p >= door_u { 0.95 } else { -0.95 };
        }
    }
    posts.retain(|p| *p > u[0] && *p < u[1]);
    for &p in &posts {
        let c = f.at(p, 0.0, depth - 0.2);
        if craftsman {
            square(k, c, &[(0.27, deck), (0.27, deck + 0.95)], true, &st.base_mat);
            square(k, c, &[(0.31, deck + 0.95), (0.31, deck + 1.03)], true, &st.sill);
            square(k, c, &[(0.19, deck + 1.03), (0.13, ph)], false, &white);
        } else {
            square(k, c, &[(0.11, deck), (0.11, deck + 0.2), (0.07, deck + 0.22), (0.07, ph - 0.2), (0.1, ph - 0.12), (0.1, ph)], false, &white);
        }
    }
    cuboid_on(k, f, u, [ph, ph + 0.22], [depth - 0.32, depth - 0.08], &white);
    for e in u {
        let e = if e == u[0] { e + 0.1 } else { e - 0.1 };
        cuboid_on(k, f, [e - 0.08, e + 0.08], [ph, ph + 0.2], [0.0, depth - 0.3], &white);
    }
    let slope = 0.24;
    let y1 = ph + 0.36;
    let a = f.at(u[0] - 0.2, y1, depth + 0.25);
    let b = f.at(u[1] + 0.2, y1, depth + 0.25);
    let up = Vec3::Y * (depth + 0.25) * slope;
    let under = Mat::new(M_PAINT, [0.75, 0.8, 0.8]);
    roof_plane(k, a, b, f.at(u[1] + 0.2, y1, 0.0) + up, f.at(u[0] - 0.2, y1, 0.0) + up, 0.12, &st.roof_mat, &under, &white);
    gutter(k, st, a, b, n);
    // the ends of the lean-to above the beams
    for (e, sg) in [(u[0] + 0.02, -1.0f32), (u[1] - 0.02, 1.0)] {
        let q = [f.at(e, ph + 0.2, 0.0), f.at(e, ph + 0.2, depth - 0.1), f.at(e, y1 + 0.35 * slope - 0.1, depth - 0.1), f.at(e, y1 + (depth + 0.25) * slope - 0.1, 0.0)];
        k.quad_uv(q, [[0.0, 0.0], [depth, 0.0], [depth, 0.2], [0.0, 0.8]], t * sg, &st.wall_mat, [0.9; 4]);
    }
    if rail {
        let mut runs: Vec<(Vec3, Vec3, Vec3)> = vec![];
        for w in posts.windows(2) {
            if door_u < w[0] || door_u > w[1] {
                runs.push((f.at(w[0], 0.0, depth - 0.2), f.at(w[1], 0.0, depth - 0.2), n));
            }
        }
        if let (Some(p0), Some(p1)) = (posts.first(), posts.last()) {
            runs.push((f.at(*p0, 0.0, 0.0), f.at(*p0, 0.0, depth - 0.2), t));
            runs.push((f.at(*p1, 0.0, 0.0), f.at(*p1, 0.0, depth - 0.2), t));
        }
        for (a, b, nn) in runs {
            let l = (b - a).length();
            let d = (b - a) / l;
            let g = Fr { o: a, t: d, n: nn };
            for y in [[0.86, 0.94], [0.1, 0.16]] {
                cuboid_on(k, &g, [0.07, l - 0.07], y, [-0.035, 0.035], &white);
            }
            let nb = (l / 0.17).floor() as usize;
            for j in 1..nb {
                let x = l * j as f32 / nb as f32;
                // balusters: four sides, their ends are in the rails
                let c = g.at(x, 0.0, 0.0);
                square(k, c, &[(0.017, 0.16), (0.017, 0.86)], false, &white);
            }
        }
    }
    let g = f.shift(0.0, depth);
    let mut ps = st.clone();
    ps.sill = boards;
    ps.age = Age::Modern;
    steps(k, &ps, &g, door_u, 1.0, deck - 0.17, (s.door_drop - 0.2).max(0.02));
}

/// Chimneys and downpipes of a pitched house block.
fn house_extras(k: &mut Kb, st: &Style, m: &Mass, r: &mut R) {
    let top = m.top();
    let ridge_y = |rise: f32| top + rise;
    let span = if m.is_x() { m.d() } else { m.w() };
    let rise = if m.rise > 0.0 { m.rise } else { span * 0.5 * pitch_of(st) };
    if st.chimney && m.roof != Roof::Flat && m.w() > 4.0 && m.d() > 4.0 {
        // stacks stand over the hearths: on the gable walls, or beside the ridge of a hipped roof
        let n = if matches!(st.age, Age::Classic | Age::Victorian) && m.w().max(m.d()) > 8.0 { 2 } else { 1 };
        let first = if r.chance(0.5) { -1.0f32 } else { 1.0 };
        for i in 0..n {
            let s = if i == 0 { first } else { -first };
            let along = if m.is_x() { m.w() } else { m.d() } * 0.5 - if m.roof == Roof::Hip { span * 0.36 } else { 0.55 };
            let off = if m.roof == Roof::Hip { span * 0.1 } else { 0.0 };
            let (x, z) = if m.is_x() { (m.cx() + s * along, m.cz() + off) } else { (m.cx() + off, m.cz() + s * along) };
            let pots = if st.age == Age::Old { 1 } else { 1 + (r.f() * 3.0) as usize };
            let (l, t) = (0.45 + pots as f32 * 0.25, 0.55);
            let (w, d) = if m.is_x() { (t, l) } else { (l, t) };
            chimney(k, st, x, z, top + rise * 0.3, ridge_y(rise) + 0.9 + 0.2 * r.f(), w, d, pots);
        }
    }
    if !matches!(st.age, Age::Old) && !st.asian && m.roof != Roof::Flat {
        let ws = m.walls();
        let y = top - 0.1;
        for i in 0..4 {
            let runs_x = m.is_x();
            if m.faces[i] == Fa::Skip || (m.roof == Roof::Gable && (i % 2 == 0) != runs_x) || (st.party && i % 2 == 1) {
                continue;
            }
            downpipe(k, &ws[i].0, 0.22, 0.0, y);
        }
    }
}

// ------------------------------------------------------------------ composers

/// What every composer works from: the spec, its style, and the box.
struct Cx<'a> {
    s: &'a KitSpec,
    st: Style,
    w: f32,
    d: f32,
    x: [f32; 2],
    z: [f32; 2],
    fh: f32,
    floors: u32,
    body: f32,
}

const WALLS: [Fa; 4] = [Fa::Front, Fa::Win, Fa::Win, Fa::Win];

impl Cx<'_> {
    fn is(&self, names: &[&str]) -> bool {
        names.contains(&self.s.building.as_str())
    }
    fn front(&self) -> Fr {
        Fr::new(Vec3::new(self.x[0], 0.0, self.z[0]), Vec3::X)
    }
    fn whole(&self, roof: Roof) -> Mass {
        Mass::new(self.x, self.z, self.floors, self.fh, roof).faces(WALLS)
    }
    /// The planner's roof rise, kept within what the covering is really laid at over `span`.
    fn rise(&self, span: f32) -> f32 {
        (span * 0.5 * pitch_of(&self.st)).min(self.s.roof_h.max(span * 0.18))
    }
}

/// Widen the bays until the building has at most `max` windows, and drop the finest pieces on big ones.
fn economy(st: &mut Style, perimeter: f32, floors: u32, max: f32) {
    let n = perimeter / st.bay * floors as f32;
    st.lite = n > 70.0;
    if n > max {
        let f = (n / max).min(2.2);
        st.bay *= f;
        st.win_w = (st.win_w * f.powf(0.8)).min(st.bay * 0.7);
    }
}

/// A clock tower or belfry standing on `y0`: shaft, belfry stage with louvres, clocks, cornice and a cap.
#[allow(clippy::too_many_arguments)]
fn clock_stage(k: &mut Kb, st: &Style, c: Vec3, w: f32, y0: f32, y1: f32, cap: u8, clocks: bool) {
    let h = w * 0.5;
    let mut ts = st.clone();
    ts.surround = if st.wall == WallKind::Concrete { Trim::None } else { Trim::Surround };
    ts.shutter = None;
    let ws = walls_of(c.x - h, c.x + h, c.z - h, c.z + h);
    let bel = (y1 - y0).min(w * 1.05);
    for (f, len) in &ws {
        let mut ops = vec![];
        let by = y1 - bel;
        let bh = if clocks { bel * 0.48 } else { bel * 0.72 };
        for u in if w > 4.0 { vec![len * 0.32, len * 0.68] } else { vec![len * 0.5] } {
            ops.push(Op::new(K::Louvre, u, (len * 0.22).max(0.7), by + 0.15, bh).arched(1.0, st.pointed));
        }
        wall(k, &ts, f, *len, y0, y1, &ops, &st.wall_mat);
        // pilasters at the corners and string courses
        for u in [[0.0, w * 0.12], [w * 0.88, w]] {
            bar(k, f, u, [y0, y1 - 0.3], [0.0, 0.08], &st.sill);
        }
        slab(k, f, [-0.1, len + 0.1], [by - 0.35, by - 0.1], [0.0, 0.14], &st.sill);
        slab(k, f, [-0.12, len + 0.12], [y1 - 0.5, y1 - 0.25], [0.0, 0.16], &st.sill);
        slab(k, f, [-0.32, len + 0.32], [y1 - 0.25, y1], [0.0, 0.35], &st.sill);
        if clocks {
            clock(k, f, len * 0.5, by + bh + (bel - bh) * 0.44, (bel - bh) * 0.32);
        }
    }
    k.quad_uv([Vec3::new(c.x - h - 0.3, y1, c.z - h - 0.3), Vec3::new(c.x + h + 0.3, y1, c.z - h - 0.3), Vec3::new(c.x + h + 0.3, y1, c.z + h + 0.3), Vec3::new(c.x - h - 0.3, y1, c.z + h + 0.3)], [[0.0, 0.0], [w, 0.0], [w, w], [0.0, w]], Vec3::Y, &st.sill, [1.0; 4]);
    let copper = Mat::new(M_METAL, [0.36, 0.52, 0.45]);
    let slate = if matches!(st.roof_mat.id, M_SLATE | M_TILE) { st.roof_mat } else { Mat::new(M_SLATE, [0.33, 0.34, 0.37]) };
    let gold = Mat::new(M_METAL, [0.75, 0.62, 0.3]);
    let tip = match cap {
        // lantern and dome
        0 => {
            let r = w * 0.36;
            lathe(k, c, &[(r, y1), (r, y1 + w * 0.12)], 8, PI / 8.0, false, true, &st.sill);
            for i in 0..8 {
                let a = i as f32 / 8.0 * TAU + PI / 8.0;
                column(k, c + Vec3::new(a.cos(), 0.0, a.sin()) * r * 0.86, w * 0.035, y1 + w * 0.12, y1 + w * 0.52, 2, &st.sill);
            }
            lathe(k, c, &[(r * 0.6, y1 + w * 0.12), (r * 0.6, y1 + w * 0.52)], 8, PI / 8.0, false, false, &st.wall_mat);
            lathe(k, c, &[(r * 0.6, y1 + w * 0.52), (r * 1.1, y1 + w * 0.52), (r * 1.1, y1 + w * 0.58)], 8, PI / 8.0, false, true, &st.sill);
            lathe(k, c, &dome_prof(r, y1 + w * 0.58, w * 0.42, false, 6), 16, 0.0, true, false, &copper);
            y1 + w
        }
        // broad pyramid
        1 => {
            square(k, c, &[(h + 0.45, y1), (h + 0.45, y1 + 0.08), (h * 0.55, y1 + w * 0.55), (0.0, y1 + w * 1.35)], false, &slate);
            y1 + w * 1.35
        }
        // tall broach spire
        2 => {
            lathe(k, c, &[(h * 1.04, y1), (h * 0.8, y1 + w * 0.35), (0.0, y1 + w * 2.6)], 8, PI / 8.0, false, false, &slate);
            y1 + w * 2.6
        }
        // battlements and corner pinnacles
        _ => {
            for (f, len) in &ws {
                let n = (len / 1.1).round().max(2.0) as usize;
                for i in 0..n {
                    let u = (i as f32 + 0.5) * len / n as f32;
                    cuboid_on(k, f, [u - len / n as f32 * 0.28, u + len / n as f32 * 0.28], [y1, y1 + 0.8], [-0.3, 0.15], &st.wall_mat);
                }
                square(k, f.at(0.0, 0.0, -0.1), &[(0.3, y1), (0.3, y1 + 1.4), (0.0, y1 + 2.8)], false, &st.sill);
            }
            y1 + 0.8
        }
    };
    if cap < 3 {
        lathe(k, c, &[(0.05, tip - 0.2), (0.05, tip + w * 0.16), (0.16, tip + w * 0.19), (0.16, tip + w * 0.22), (0.02, tip + w * 0.26), (0.02, tip + w * 0.5)], 6, 0.0, true, true, &gold);
    }
}

// ---------------------------------------------------------------- houses

/// A suburban house, 1950 on: main range with the ridge along the street, a garage wing, a porch, dormers.
fn suburban(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    let na = matches!(s.region.as_str(), "north_america" | "oceania" | "latin_america" | "");
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let side = if r.chance(0.5) { -1.0f32 } else { 1.0 };
    let bungalow = c.floors == 1;
    // gables and wings may be faced differently from the main walls
    let mut ws = st.clone();
    if na && r.chance(0.5) {
        ws.wall_mat = if st.wall == WallKind::Siding { Mat::new(M_BRICK, r.pick(&[[0.5, 0.32, 0.26], [0.55, 0.5, 0.45]])) } else { Mat::new(M_SIDING, [0.85, 0.84, 0.8]) };
        ws.surround = if st.wall == WallKind::Siding { Trim::Lintel } else { Trim::Casing };
        ws.wall = if st.wall == WallKind::Siding { WallKind::Brick } else { WallKind::Siding };
    }
    let garage = c.w >= 7.6 && (na || r.chance(0.5));
    if !garage {
        return cottagey(k, c, r);
    }
    let sb = if c.d > 9.0 { 2.0f32 } else { 1.5 };
    let gx = if side < 0.0 { [x0, -0.95f32.max(x0 * 0.2)] } else { [0.95f32.min(x1 * 0.2 + 0.4), x1] };
    let px = if side < 0.0 { [gx[1], x1] } else { [x0, gx[0]] };
    let gw = gx[1] - gx[0];
    let main_z = [z0 + sb, z1];
    let hip = s.roof == "hip" || r.chance(0.25);
    let main_d = main_z[1] - main_z[0];
    let rise = c.rise(main_d.min(if hip { c.w } else { main_d }));
    let ms = rise / (main_d.min(if hip { c.w } else { main_d }) * 0.5);
    let mut mf = WALLS;
    if garage && side < 0.0 { mf[3] = Fa::Win }
    // back wing on deep plots keeps the main range from being a slab: a lower family room behind
    let deep = main_d > 9.5 && !bungalow;
    let mz = if deep { [main_z[0], z1 - main_d * 0.3] } else { main_z };
    let md = mz[1] - mz[0];
    let (rise, ms) = if deep { let q = c.rise(md) ; (q, q / (md * 0.5)) } else { (rise, ms) };
    let mut main = Mass::new(c.x, mz, c.floors, c.fh, if hip { Roof::Hip } else { Roof::Gable }).faces(mf).rise(rise).ridge_x(true);
    let bx = if r.chance(0.5) { [x0 + 0.02, x0 + c.w * 0.68] } else { [x1 - c.w * 0.68, x1 - 0.02] };
    if deep {
        main = main.behind(bx, c.fh * 1.35);
    }
    mass(k, &st, s, &main, r);
    if deep {
        let bm = Mass::new(bx, [mz[1], z1], 1, c.fh, Roof::Shed).faces([Fa::Skip, Fa::Win, Fa::Win, Fa::Win]);
        // lean-to falling to the garden
        lean_to(k, &st, s, &bm, 2, (c.fh * 0.35).min(1.2), r);
    }
    // the garage wing, one storey or with a room over it
    let two = !bungalow && r.chance(0.6);
    let gf = if two { c.floors } else { 1 };
    let gtop = gf as f32 * c.fh;
    let f = Fr::new(Vec3::new(gx[0], 0.0, z0), Vec3::X);
    let dw = if gw > 5.3 { 4.9 } else { (gw - 0.8).min(2.7) };
    let mut ops = vec![garage_op(&st, gw * 0.5, dw, 0.02, 2.2f32.min(c.fh - 0.4))];
    if two {
        for fl in 1..c.floors {
            let (cs, _) = bays(gw, 2.4, false);
            for u in cs {
                ops.push(Op::new(K::Win, u, st.win_w.min(1.3), fl as f32 * c.fh + st.sill_h, st.win_h));
            }
        }
    }
    wall(k, &ws, &f, gw, 0.0, gtop, &ops, &ws.wall_mat);
    // side of the wing (shared with the main wall behind)
    let gs = Fr::new(Vec3::new(if side < 0.0 { gx[1] } else { gx[0] }, 0.0, if side < 0.0 { z0 } else { z0 + sb }), if side < 0.0 { Vec3::Z } else { -Vec3::Z });
    wall(k, &ws, &gs, sb, 0.0, gtop, &[], &ws.wall_mat);
    let os = Fr::new(Vec3::new(if side < 0.0 { gx[0] } else { gx[1] }, 0.0, if side < 0.0 { z0 + sb } else { z0 }), if side < 0.0 { -Vec3::Z } else { Vec3::Z });
    wall(k, &ws, &os, sb, 0.0, gtop, &[], &ws.wall_mat);
    let grise = (gw * 0.5 * pitch_of(&st).max(0.6)).min(3.0);
    let att = if two || grise > 1.6 { Some(if r.chance(0.5) { Op::new(K::Louvre, gw * 0.5, 0.6, gtop + grise * 0.42, 0.55) } else { Op::new(K::Win, gw * 0.5, 0.8, gtop + 0.35, 0.7f32.min(grise * 0.4)) }) } else { None };
    if two || bungalow {
        cross_gable(k, &ws, gx, z0, z0 + sb, gtop, main.top(), ms, grise, att);
    } else {
        // a one-storey gable against a two-storey wall
        cross_gable(k, &ws, gx, z0, z0 + sb, gtop, main.top(), 1e3, grise, att);
    }
    slab(k, &f, [gw * 0.5 - dw * 0.5 - 0.5, gw * 0.5 - dw * 0.5 - 0.35], [1.75, 2.05], [0.0, 0.14], &Mat::new(M_METAL, [0.12, 0.12, 0.13]));
    // the porch fills the corner between wing and main wall, its steps in line with the door
    let pf = Fr::new(Vec3::new(px[0], 0.0, z0 + sb), Vec3::X);
    if st.garden {
        entrance(k, &st, s, z0 + sb);
    } else {
        porch(k, &st, s, &pf, [0.02, px[1] - px[0] - 0.02], sb, -px[0], r.chance(0.4), r.chance(0.6));
    }
    // a second gable or dormers over the porch side
    if !bungalow && !hip && r.chance(0.5) {
        let w2 = ((px[1] - px[0]) * 0.55).clamp(2.2, 3.4);
        let cx = (px[0] + px[1]) * 0.5 + side * 0.2;
        let f2 = Fr::new(Vec3::new(cx - w2 * 0.5, 0.0, z0 + sb), Vec3::X);
        let _ = f2;
        cross_gable(k, &ws, [cx - w2 * 0.5, cx + w2 * 0.5], z0 + sb - 0.05, z0 + sb, main.top(), main.top(), ms, w2 * 0.42, None);
    } else if bungalow && !hip && rise > 2.0 {
        let mf = Fr::new(Vec3::new(x0, 0.0, z0 + sb), Vec3::X);
        dormer(k, &st, &mf, (px[0] + px[1]) * 0.5 - x0, main.top() + 1.0 * ms, 1.7, 1.15, ms, 1.0, r.chance(0.5));
    }
    st.chimney |= r.chance(0.3);
    house_extras(k, &st, &main, r);
}

/// A lean-to roof falling away from the house on side `out` (2 = to the back) over a one-storey mass.
fn lean_to(k: &mut Kb, st: &Style, s: &KitSpec, m: &Mass, out: usize, rise: f32, r: &mut R) {
    let mut b = m.clone();
    b.roof = Roof::None;
    mass(k, st, s, &b, r);
    let (f, len) = m.walls()[out];
    let deep = if out % 2 == 0 { m.d() } else { m.w() };
    let top = m.top();
    let th = thickness(st);
    let o = st.overhang.min(0.45);
    let sl = rise / deep;
    let (soffit, fascia) = eaves_mats(st);
    let e = if st.party { 0.0 } else { 0.2 };
    let (a, bb) = (f.at(-e, top - o * sl + th, o), f.at(len + e, top - o * sl + th, o));
    roof_plane(k, a, bb, f.at(len + e, top + rise + th, -deep + 0.02), f.at(-e, top + rise + th, -deep + 0.02), th, &st.roof_mat, &soffit, &fascia);
    gutter(k, st, a, bb, f.n);
    for (u, sg) in [(0.0, -1.0f32), (len, 1.0)] {
        k.tri_uv([f.at(u, top, 0.0), f.at(u, top, -deep), f.at(u, top + rise, -deep)], [[0.0, top], [deep, top], [deep, top + rise]], f.t * sg, &st.wall_mat);
    }
}

/// European and small detached houses: a compact block with a front gable or a bay, and a door canopy.
fn cottagey(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let st = &c.st;
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let hip = matches!(s.roof.as_str(), "hip" | "cone");
    let proj = 0.9f32;
    let wing = c.d > 9.0 && c.w > 6.0;
    let zb = if wing { z1 - c.d * 0.32 } else { z1 };
    let main_z = [z0 + if c.w > 5.5 { proj } else { 0.0 }, zb];
    let md = main_z[1] - main_z[0];
    let along = c.w >= md * 0.75;
    let span = if hip { c.w.min(md) } else if along { md } else { c.w };
    let rise = c.rise(span);
    let ww = c.w * r.range(0.5, 0.7);
    let bx = if r.chance(0.5) { [x0, x0 + ww] } else { [x1 - ww, x1] };
    let wf = c.floors.saturating_sub(1).max(1);
    let mut main = Mass::new(c.x, main_z, c.floors, c.fh, if hip { Roof::Hip } else { Roof::Gable }).faces(WALLS).rise(rise).ridge_x(along);
    if wing {
        main = main.behind(bx, (wf as f32 + 0.5) * c.fh);
    }
    mass(k, st, s, &main, r);
    house_extras(k, st, &main, r);
    if wing {
        let m = Mass::new(bx, [zb, z1], wf, c.fh, Roof::None).faces([Fa::Skip, Fa::Win, Fa::Win, Fa::Win]);
        lean_to(k, st, s, &m, 2, (c.fh * 0.5).min((z1 - zb) * 0.6), r);
    }
    let f = Fr::new(Vec3::new(x0, 0.0, main_z[0]), Vec3::X);
    let side = if r.chance(0.5) { -1.0f32 } else { 1.0 };
    if c.w > 5.5 {
        // a bay or a gabled projection beside the door
        let room = c.w * 0.5 - 0.95;
        let bw = (room - 0.3).clamp(1.7, 3.0);
        let bc = side * (0.95 + room * 0.5);
        let u = bc - x0;
        if along && !hip && r.chance(0.5) && c.floors >= 2 {
            let gx = [bc - bw * 0.5, bc + bw * 0.5];
            let mut gst = st.clone();
            gst.bay = bw;
            gst.win_w = (bw - 0.9).max(1.0);
            let gm = Mass::new(gx, [z0, main_z[0]], c.floors, c.fh, Roof::None).faces([Fa::Win, Fa::Blind, Fa::Skip, Fa::Blind]);
            mass(k, &gst, s, &gm, r);
            cross_gable(k, st, gx, z0, main_z[0], gm.top(), main.top(), rise / (md * 0.5), bw * 0.5, None);
        } else {
            bay_window(k, st, &f, u, bw, proj - 0.1, 0.0, if r.chance(0.6) { c.floors } else { 1 }, c.fh, r.chance(0.7), -s.plinth.max(0.3));
        }
    }
    // a small tiled hood over the door
    let y = door_size(s, st, c.fh).1 + 0.12;
    let hw = 0.95;
    let u = -x0;
    let (soffit, fascia) = eaves_mats(st);
    roof_plane(k, f.at(u - hw, y, 0.85), f.at(u + hw, y, 0.85), f.at(u + hw, y + 0.42, 0.0), f.at(u - hw, y + 0.42, 0.0), 0.09, &st.roof_mat, &soffit, &fascia);
    for e in [u - hw + 0.12, u + hw - 0.12] {
        k.beam(f.at(e, y - 0.08, 0.7), f.at(e, y - 0.65, 0.03), f.t, 0.07, 0.07, &st.trim);
    }
    entrance(k, st, s, main_z[0]);
}

/// Houses before industry: timber frame with jettied floors, thatch and stone, big hearth stacks, dormers.
fn vernacular(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let thatch = st.roof_mat.id == M_THATCH;
    let jetty = if st.wall == WallKind::HalfTimber && c.floors >= 2 { 0.32f32 } else { 0.0 };
    // the ground floor of a town house is often stone under the frame
    let total = jetty * (c.floors - 1) as f32;
    let trade = c.floors >= 2 && (c.is(&["merchant_house", "burgage_house", "inn", "guildhall"]) || s.category == "commercial");
    // gable to the street on narrow plots
    let along = c.w > c.d * 0.85;
    let deep_wing = !along && c.d > c.w * 1.7 && c.floors >= 2 && !st.party;
    let zb = if deep_wing { z0 + c.w * 1.35 } else { z1 };
    let span = if along { zb - z0 } else { c.w };
    let rise = c.rise(span).max(if thatch { span * 0.42 } else { span * 0.3 });
    for fl in 0..c.floors {
        let j = total - jetty * fl as f32;
        let last = fl + 1 == c.floors;
        let mut ms = st.clone();
        if fl == 0 && c.floors > 1 && st.wall == WallKind::HalfTimber && r.chance(0.5) {
            ms.wall = WallKind::Rubble;
            ms.wall_mat = Mat::new(M_RUBBLE, [0.66, 0.62, 0.54]);
            ms.reveal = 0.25;
        }
        let mut faces = if fl == 0 { WALLS } else { [Fa::Win; 4] };
        if deep_wing {
            faces[2] = Fa::Win;
        }
        if fl == 0 && trade && s.category == "commercial" && c.w > 5.0 && r.chance(0.5) {
            faces[0] = Fa::Front;
        }
        let m = Mass { y0: fl as f32 * c.fh, ..Mass::new(c.x, [z0 + j, zb], 1, c.fh, if last { Roof::Gable } else { Roof::None }) }.faces(faces).rise(rise).ridge_x(along);
        mass(k, &ms, s, &m, r);
        if j > 0.01 || fl > 0 && jetty > 0.0 {
            // jetty: bressummer, joist ends and the boards under the overhang
            if fl > 0 {
                let y = m.y0;
                let f = Fr::new(Vec3::new(x0, 0.0, z0 + j), Vec3::X);
                let oak = Mat::new(M_WOOD, [0.22, 0.15, 0.1]);
                k.quad_uv([f.at(0.0, y, 0.0), f.at(c.w, y, 0.0), f.at(c.w, y, -jetty), f.at(0.0, y, -jetty)], [[0.0, 0.0], [c.w, 0.0], [c.w, 0.3], [0.0, 0.3]], -Vec3::Y, &oak, [0.6; 4]);
                let n = (c.w / 0.55).round() as usize;
                for i in 0..=n {
                    let u = 0.08 + (c.w - 0.16) * i as f32 / n as f32;
                    slab(k, &f, [u - 0.07, u + 0.07], [y - 0.16, y], [-jetty, 0.0], &oak);
                }
                for u in [0.12, c.w - 0.12] {
                    k.beam(f.at(u, y - 0.75, -jetty), f.at(u, y - 0.1, -0.03), f.t, 0.14, 0.14, &oak);
                }
            }
        }
        if last {
            let mut es = st.clone();
            es.chimney = s.category == "residential" && s.era != "prehistoric" && s.era != "ancient" || c.is(&["inn", "smithy", "guildhall"]);
            if es.chimney {
                // one great stack beside the ridge
                let top = m.top();
                let t = r.range(-0.2, 0.25);
                let off = span * 0.16;
                let (x, z) = if along { (m.cx() + t * c.w, m.cz() + off) } else { (m.cx() + off, m.cz() + t * m.d()) };
                let w = if c.w > 8.0 { 1.1 } else { 0.8 };
                chimney(k, &st, x, z, top, top + rise + 1.0, w, 0.75, if c.w > 7.0 { 2 } else { 1 });
            }
            // dormers light the loft on the long sides
            if rise > 2.4 && !thatch && c.floors >= 2 {
                let sl = rise / (span * 0.5);
                for i in if along { [0usize, 2] } else { [1, 3] } {
                    let (f, len) = m.walls()[i];
                    let n = (len / 4.5).floor().clamp(1.0, 3.0) as usize;
                    for q in 0..n {
                        if r.chance(0.65) {
                            dormer(k, &st, &f, len * (q as f32 + 0.5) / n as f32, m.top() + 0.8 * sl, 1.15, 1.25, sl, 0.8, true);
                        }
                    }
                }
            }
        }
    }
    if deep_wing {
        let ww = c.w * 0.62;
        let bx = if r.chance(0.5) { [x0, x0 + ww] } else { [x1 - ww, x1] };
        let wf = (c.floors - 1).max(1);
        let m = Mass::new(bx, [zb, z1], wf, c.fh, Roof::Gable).faces([Fa::Skip, Fa::Win, Fa::Win, Fa::Win]).ridge_x(false).rise(ww * 0.5 * pitch_of(&st));
        mass(k, &st, s, &m, r);
    }
    if thatch && c.w > 5.0 {
        st.trim = Mat::new(M_WOOD, [0.3, 0.22, 0.15]);
    }
    entrance(k, &st, s, z0 + total);
}

/// Street houses in a row, and shops with rooms above: sash fronts, stacks on the party walls, parapets.
fn row_house(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.party |= c.is(&["terraced_house", "townhouse_georgian", "tenement"]) && s.party_wall;
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let shop = c.is(&["shop_house", "pub", "taberna"]) || (s.category == "commercial" && c.floors <= 4);
    let tenement = c.is(&["tenement", "insula"]);
    // three bays at least on a street front
    st.bay = (c.w / if c.w < 4.2 { 2.0 } else { 3.0 }).clamp(1.45, if tenement { 2.6 } else { 3.2 });
    st.win_w = st.win_w.min(st.bay - 0.75).max(0.7);
    if tenement {
        economy(&mut st, 2.0 * (c.w + c.d), c.floors, 150.0);
    }
    let old = st.age == Age::Old;
    let gable_front = s.region == "western_europe" && c.is(&["shop_house"]) && r.chance(0.35);
    // the back addition is narrower than the front range
    let deep = c.d > 9.5 && !tenement;
    let zb = if deep { z0 + (c.d * 0.62).max(7.0) } else { z1 };
    let md = zb - z0;
    let flat = !pitched(&s.roof) || tenement;
    let mans = st.age == Age::Victorian && c.floors >= 3 && !flat && r.chance(0.4);
    let roof = if flat { Roof::Flat } else if mans { Roof::Mansard } else if s.roof == "hip" && !st.party && !gable_front { Roof::Hip } else { Roof::Gable };
    let along = !gable_front;
    let span = if roof == Roof::Hip { c.w.min(md) } else if along { md } else { c.w };
    let rise = if mans { 2.6 } else { c.rise(span) };
    let mut faces = WALLS;
    if shop && c.w > 3.2 {
        faces[0] = Fa::Shop;
    }
    if st.party {
        faces[1] = Fa::Blind;
        faces[3] = Fa::Blind;
    }
    if !old && !flat && st.wall != WallKind::Siding && !mans && st.age == Age::Classic && r.chance(0.5) {
        st.cornice = 2;
    }
    let ww = (c.w * r.range(0.5, 0.62)).max(2.6);
    let bx = if r.chance(0.5) { [x0, x0 + ww] } else { [x1 - ww, x1] };
    let wf = c.floors.saturating_sub(1).max(1);
    let mut m = Mass::new(c.x, [z0, zb], c.floors, c.fh, roof).faces(faces).rise(rise).ridge_x(along).parapet(if tenement { 0.7 } else { 0.9 });
    if deep {
        m = m.behind(bx, wf as f32 * c.fh + 1.0);
    }
    mass(k, &st, s, &m, r);
    let f = c.front();
    if deep {
        let mut bf = [Fa::Skip, Fa::Win, Fa::Win, Fa::Win];
        if st.party {
            bf[if bx[0] == x0 { 3 } else { 1 }] = Fa::Blind;
        }
        let mut bs = st.clone();
        bs.cornice = 0;
        bs.quoins = false;
        bs.chimney = false;
        let bm = Mass::new(bx, [zb, z1], wf, c.fh, Roof::None).faces(bf);
        lean_to(k, &bs, s, &bm, 2, ((z1 - zb) * 0.35).min(1.4), r);
    }
    if roof == Roof::Flat {
        let top = m.top();
        if tenement && !old {
            // bracketed crown and tank
            slab(k, &f, [-0.1, c.w + 0.1], [top + 0.3, top + 0.95], [0.0, 0.45], &st.sill);
            let n = (c.w / 1.1).round() as usize;
            for i in 0..=n {
                let u = 0.1 + (c.w - 0.2) * i as f32 / n as f32;
                slab(k, &f, [u - 0.09, u + 0.09], [top - 0.35, top + 0.3], [0.0, 0.34], &st.sill);
            }
            if s.region == "north_america" && c.w > 7.0 {
                let p = Vec3::new(m.cx() + c.w * 0.2, 0.0, m.cz() + md * 0.2);
                let iron = Mat::new(M_METAL, [0.2, 0.2, 0.2]);
                for (dx, dz) in [(-0.9, -0.9), (0.9, -0.9), (0.9, 0.9), (-0.9, 0.9)] {
                    column(k, p + Vec3::new(dx, 0.0, dz), 0.07, top, top + 2.2, 2, &iron);
                }
                lathe(k, p, &[(0.0, top + 2.2), (1.45, top + 2.2), (1.45, top + 4.7)], 14, 0.0, false, false, &Mat::new(M_TIMBER, [0.42, 0.32, 0.23]));
                lathe(k, p, &[(1.6, top + 4.65), (0.0, top + 5.6)], 14, 0.0, false, false, &Mat::new(M_METAL, [0.35, 0.35, 0.36]));
                fire_escape(k, &st, &f, c, r);
            }
            for x in [x0 + 0.5, x1 - 0.5] {
                chimney(k, &st, x, m.cz(), top, top + 1.9, 0.55, 1.4, 3);
            }
        } else {
            roof_plant(k, &st, c.x, [z0, zb], top + 0.02, 1, r);
        }
    } else if !old || st.chimney {
        // stacks astride the party walls
        let ridge = m.top() + rise;
        if s.category == "residential" || r.chance(0.6) {
            for (i, x) in [x0 + 0.42, x1 - 0.42].into_iter().enumerate() {
                if i == 0 || (c.w > 6.0 && r.chance(0.7)) {
                    let z = if along { m.cz() + md * 0.08 } else { m.cz() + md * 0.2 };
                    chimney(k, &st, x, z, m.top() - 0.3, ridge + if mans { 1.2 } else { 0.9 }, 0.6, 1.15, 3);
                }
            }
        }
        if roof == Roof::Gable && along && c.floors >= 2 && rise > 2.0 && r.chance(0.55) {
            let sl = rise / (span * 0.5);
            let n = if c.w > 5.5 { 2 } else { 1 };
            for i in 0..n {
                dormer(k, &st, &f, c.w * (i as f32 + 0.5) / n as f32, m.top() + 0.9 * sl, 1.1, 1.3, sl, 0.9, r.chance(0.5));
            }
        }
        if !st.party {
            downpipe(k, &f, 0.2, 0.0, m.top() - 0.1);
        }
    }
    // a bay to the front room on Victorian terraces
    if st.age == Age::Victorian && !shop && !tenement && c.w > 4.2 && r.chance(0.65) {
        let room = c.w * 0.5 - 0.8;
        let bw = (room - 0.1).clamp(1.4, 2.4);
        let side = if s.seed % 2 == 0 { -1.0f32 } else { 1.0 };
        bay_window(k, &st, &f, c.w * 0.5 + side * (0.8 + room * 0.5), bw, 0.7, 0.0, if c.floors > 1 && r.chance(0.35) { 2 } else { 1 }, c.fh, true, -s.plinth.max(0.3));
    }
    if shop {
        steps(k, &st, &f, c.w * 0.5, 1.1, 0.05, st.door_drop);
    } else {
        entrance(k, &st, s, z0);
        if !st.garden && !old && st.door_drop < 1.0 && !st.party && c.w > 5.0 {
            // area railings either side of the door
            let iron = Mat::new(M_METAL, [0.1, 0.1, 0.11]);
            for (a, b) in [(0.1, c.w * 0.5 - 1.4), (c.w * 0.5 + 1.4, c.w - 0.1)] {
                let g = f.shift(0.0, 1.0);
                let n = ((b - a) / 0.2).round() as usize;
                for i in 0..=n {
                    let u = a + (b - a) * i as f32 / n.max(1) as f32;
                    square(k, g.at(u, 0.0, 0.0), &[(0.012, -st.door_drop - 0.3), (0.012, 0.75), (0.0, 0.87)], false, &iron);
                }
                cuboid_on(k, &g, [a, b], [0.62, 0.66], [-0.02, 0.02], &iron);
            }
        }
    }
}

/// Iron platforms and stairs down the front of a North American tenement.
fn fire_escape(k: &mut Kb, st: &Style, f: &Fr, c: &Cx, _r: &mut R) {
    let iron = Mat::new(M_METAL, [0.15, 0.13, 0.12]);
    let u = [c.w * 0.62, (c.w * 0.62 + 3.6).min(c.w - 0.2)];
    let mut fs = st.clone();
    fs.lite = true;
    for fl in 1..c.floors {
        let y = fl as f32 * c.fh + 0.35;
        cuboid_on(k, f, u, [y - 0.06, y], [0.02, 1.05], &iron);
        for yy in [y + 0.5, y + 0.95] {
            cuboid_on(k, f, u, [yy, yy + 0.04], [1.0, 1.05], &iron);
        }
        let n = ((u[1] - u[0]) / 0.45).round() as usize;
        for i in 0..=n {
            let x = u[0] + (u[1] - u[0]) * i as f32 / n as f32;
            bar(k, f, [x - 0.015, x + 0.015], [y, y + 0.97], [1.01, 1.04], &iron);
        }
        if fl + 1 < c.floors {
            let (a, b) = if fl % 2 == 0 { (u[0] + 0.5, u[1] - 0.4) } else { (u[1] - 0.5, u[0] + 0.4) };
            k.beam(f.at(a, y, 0.75), f.at(b, y + c.fh, 0.75), f.n, 0.07, 0.55, &iron);
        }
    }
}

/// Victorian villa: hipped or gabled main block, a projecting gabled wing with a bay, a veranda, sometimes a turret.
fn villa_victorian(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.graded = false;
    st.cornice = 1;
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let side = if r.chance(0.5) { -1.0f32 } else { 1.0 };
    let sb = 2.1f32;
    let gw = (c.w * 0.5 - 1.0).clamp(2.8, 5.5);
    let gx = if side < 0.0 { [x0, x0 + gw] } else { [x1 - gw, x1] };
    let zb = z1 - c.d * 0.22;
    let md = zb - (z0 + sb);
    let hip = s.roof == "hip";
    let span = if hip { c.w.min(md) } else { md };
    let rise = (span * 0.5 * 0.9).min(c.s.roof_h.max(3.0));
    let ms = rise / (span * 0.5);
    let bx = if side < 0.0 { [x0 + 0.02, x0 + c.w * 0.6] } else { [x1 - c.w * 0.6, x1 - 0.02] };
    let main = Mass::new(c.x, [z0 + sb, zb], c.floors, c.fh, if hip { Roof::Hip } else { Roof::Gable }).faces(WALLS).rise(rise).ridge_x(true).behind(bx, c.floors.saturating_sub(1).max(1) as f32 * c.fh + 0.9);
    mass(k, &st, s, &main, r);
    house_extras(k, &st, &main, r);
    // front wing with a steep gable, shingled or timbered in its head
    let wing = Mass::new(gx, [z0, z0 + sb], c.floors, c.fh, Roof::None).faces([Fa::Blind, Fa::Blind, Fa::Skip, Fa::Blind]);
    let mut ws = st.clone();
    ws.cornice = 0;
    mass(k, &ws, s, &wing, r);
    let f = Fr::new(Vec3::new(gx[0], 0.0, z0), Vec3::X);
    let gr = (gw * 0.5 * 1.15).min(rise.max(2.4));
    let mut gs = st.clone();
    if st.wall == WallKind::Siding {
        gs.wall_mat = Mat { id: M_SLATE, layer: 1, ..st.accent };
    }
    cross_gable(k, &gs, gx, z0, z0 + sb, wing.top(), main.top(), ms, gr, Some(Op::new(K::Win, gw * 0.5, 0.75, wing.top() + 0.55, 1.1)));
    // bargeboards with a drop finial
    for sg in [-1.0f32, 1.0] {
        let o = st.overhang.min(0.4);
        let e = gw * 0.5 + sg * (gw * 0.5 + o);
        k.beam(f.at(e, wing.top() - o * gr / (gw * 0.5) - 0.1, st.overhang * 0.7 + 0.02), f.at(gw * 0.5, wing.top() + gr - 0.1, st.overhang * 0.7 + 0.02), f.n, 0.24, 0.05, &st.trim);
    }
    slab(k, &f, [gw * 0.5 - 0.05, gw * 0.5 + 0.05], [wing.top() + gr - 0.7, wing.top() + gr + 0.8], [st.overhang * 0.7, st.overhang * 0.7 + 0.1], &st.trim);
    bay_window(k, &st, &f, gw * 0.5, (gw - 0.7).min(3.2), 0.85, 0.0, c.floors.min(2), c.fh, true, -s.plinth.max(0.3));
    // veranda across the rest
    let px = if side < 0.0 { [gx[1], x1] } else { [x0, gx[0]] };
    let pf = Fr::new(Vec3::new(px[0], 0.0, z0 + sb), Vec3::X);
    let turret = c.w > 11.0 && r.chance(0.55);
    if st.garden {
        entrance(k, &st, s, z0 + sb);
    } else {
        porch(k, &st, s, &pf, [0.02, px[1] - px[0] - 0.02], sb, -px[0], false, true);
    }
    if turret {
        // a round corner turret with a witch's hat
        let tr = 1.5f32;
        let tc = Vec3::new(if side < 0.0 { x1 - tr * 0.7 } else { x0 + tr * 0.7 }, 0.0, z0 + sb + tr * 0.4);
        let n = 8;
        for i in 0..n {
            let a = |i: usize| i as f32 / n as f32 * TAU + PI / 8.0;
            let (p, q) = (tc + Vec3::new(a(i + 1).cos(), 0.0, a(i + 1).sin()) * tr, tc + Vec3::new(a(i).cos(), 0.0, a(i).sin()) * tr);
            let l = (q - p).length();
            let mut g = Fr::new(p, (q - p) / l);
            if g.n.dot((p + q) * 0.5 - tc) < 0.0 {
                g = Fr::new(q, (p - q) / l);
            }
            let mut ops = vec![];
            let out = g.n.z < -0.3;
            for fl in 1..=c.floors {
                if out && fl < c.floors {
                    ops.push(Op::new(K::Win, l * 0.5, 0.68, fl as f32 * c.fh + 0.75, 1.5));
                }
            }
            let mut ts = st.clone();
            ts.shutter = None;
            wall(k, &ts, &g, l, c.fh * 0.98, main.top() + 0.8, &ops, &st.wall_mat);
            slab(k, &g, [-0.05, l + 0.05], [main.top() + 0.5, main.top() + 0.8], [0.0, 0.14], &st.sill);
        }
        lathe(k, tc, &[(0.0, c.fh * 0.98), (tr, c.fh * 0.98)], 8, PI / 8.0, false, false, &st.trim);
        lathe(k, tc, &[(0.0, main.top() + 0.76), (tr + 0.35, main.top() + 0.76), (tr + 0.35, main.top() + 0.84), (tr * 0.55, main.top() + 2.4), (0.0, main.top() + 5.2)], 8, PI / 8.0, false, false, &st.roof_mat);
    }
    let mut bs = st.clone();
    bs.cornice = 0;
    lean_to(k, &bs, s, &Mass::new(bx, [zb, z1], c.floors.saturating_sub(1).max(1), c.fh, Roof::None).faces([Fa::Skip, Fa::Win, Fa::Win, Fa::Win]), 2, 1.2, r);
}

/// Three-storey modern town house: garage and door below, a framed glass bay above, a set-back top floor with a terrace.
fn town_modern(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.shutter = None;
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let side = if r.chance(0.5) { -1.0f32 } else { 1.0 };
    let fl = c.floors.max(2);
    let set = fl >= 3 && r.chance(0.7);
    let low = if set { fl - 1 } else { fl };
    let f = c.front();
    let u0 = c.w * 0.5;
    // garage beside the central door where there is room, else a wide window
    let room = u0 - 0.85;
    let gc = u0 + side * (0.85 + room * 0.5);
    let mut ops = vec![Op::new(K::Door, u0, 1.0, 0.0, 2.2)];
    if room > 2.2 {
        ops.push(garage_op(&st, gc, (room - 0.35).min(2.7), 0.02, 2.2));
        ops.push(Op::new(K::Win, u0 - side * (0.95 + (room - 0.2) * 0.5), (room - 0.9).clamp(0.6, 2.0), 0.9, 1.35));
    } else {
        ops.push(Op::new(K::Win, u0 + side * (0.75 + room * 0.5), (room - 0.3).max(0.6), 0.6, 1.7));
        ops.push(Op::new(K::Win, u0 - side * (0.75 + room * 0.5), (room - 0.3).max(0.6), 0.6, 1.7));
    }
    wall(k, &st, &f, c.w, 0.0, c.fh, &ops, &st.base_mat);
    let sm = Mass::new(c.x, c.z, 1, c.fh, Roof::None).faces([Fa::Skip, Fa::Win, Fa::Win, Fa::Win]);
    mass(k, &st, s, &sm, r);
    let up = Mass::new(c.x, c.z, low - 1, c.fh, Roof::Flat).up(c.fh).faces([Fa::Blind, Fa::Win, Fa::Win, Fa::Win]).parapet(if set { 0.35 } else { 0.5 });
    // upper front: a projecting glazed box and a slot window
    let bw = c.w * 0.56;
    let bu = if side < 0.0 { [0.25, 0.25 + bw] } else { [c.w - 0.25 - bw, c.w - 0.25] };
    let mut us = up.clone();
    us.faces[0] = Fa::Skip;
    mass(k, &st, s, &us, r);
    let mut fo = vec![];
    let other = if side < 0.0 { (bu[1] + c.w) * 0.5 } else { bu[0] * 0.5 };
    for i in 1..low {
        let y = i as f32 * c.fh;
        fo.push(Op::new(K::Win, other, (c.w - bw - 1.1).max(0.6), y + 0.4, c.fh - 0.9));
    }
    wall(k, &st, &f, c.w, c.fh, up.top(), &fo, &st.wall_mat);
    let (by0, by1) = (c.fh - 0.05, up.top() - 0.25);
    let fm = if r.chance(0.5) { Mat::new(M_TIMBER, [0.5, 0.35, 0.22]) } else { Mat::new(M_METAL, [0.2, 0.21, 0.22]) };
    let out = 0.7;
    cuboid_on(k, &f, [bu[0], bu[0] + 0.18], [by0, by1], [0.0, out], &fm);
    cuboid_on(k, &f, [bu[1] - 0.18, bu[1]], [by0, by1], [0.0, out], &fm);
    cuboid_on(k, &f, bu, [by1, by1 + 0.2], [0.0, out], &fm);
    cuboid_on(k, &f, bu, [by0 - 0.2, by0], [0.0, out], &fm);
    for i in 1..low {
        let y = i as f32 * c.fh;
        let g = f.shift(0.0, out - 0.15);
        let (a, b) = ([bu[0] + 0.18, bu[1] - 0.18], [y.max(by0), (y + c.fh - 0.35).min(by1)]);
        glass(k, &g, a, b, 0.0, st.glass_tint, false);
        frame(k, &g, a, b, 0.07, [0.0, 0.07], &st.frame);
        let m = (a[0] + a[1]) * 0.5;
        bar(k, &g, [m - 0.035, m + 0.035], b, [0.0, 0.06], &st.frame);
        slab(k, &g, a, [b[1], b[1] + 0.35], [0.0, 0.05], &fm);
    }
    if set {
        let zt = z0 + 2.2;
        let m = Mass::new([x0 + 0.3, x1 - 0.3], [zt, z1 - 0.3], 1, c.fh - 0.2, Roof::Flat).up(up.top() + 0.02).faces([Fa::Blind, Fa::Win, Fa::Win, Fa::Win]).parapet(0.2);
        let mut ts = st.clone();
        ts.wall_mat = if fm.id == M_TIMBER { fm } else { Mat::new(M_METAL, [0.3, 0.31, 0.33]) };
        ts.surround = Trim::None;
        let mut mm = m.clone();
        mm.faces[0] = Fa::Skip;
        mass(k, &ts, s, &mm, r);
        let g = Fr::new(Vec3::new(m.x[0], 0.0, zt), Vec3::X);
        wall(k, &ts, &g, m.w(), m.y0, m.top(), &[Op::new(K::Strip, m.w() * 0.5, m.w() - 0.8, m.y0 + 0.05, 2.25)], &ts.wall_mat);
        // glass rail on the terrace
        let rl = f.shift(0.0, -0.09);
        cuboid_on(k, &rl, [0.1, c.w - 0.1], [up.top() + 0.43, up.top() + 1.05], [-0.015, 0.015], &Mat::new(M_METAL, [0.5, 0.6, 0.62]));
        roof_plant(k, &ts, m.x, m.z, m.top() + 0.02, 1, r);
    }
    canopy(k, &f, [u0 - 0.85, u0 + 0.85], 2.4, 1.0, 0.1, 0, &fm);
    entrance(k, &st, s, z0);
}

/// A modern villa: stacked white volumes with deep roofs, a cantilevered upper floor over a glazed ground floor.
fn villa_modern(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.shutter = None;
    st.surround = Trim::None;
    st.win_w = 2.6;
    st.win_h = (c.fh - 0.85).min(2.4);
    st.sill_h = 0.1;
    st.bay = 3.9;
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let side = if r.chance(0.5) { -1.0f32 } else { 1.0 };
    let slab_m = Mat::new(M_CONCRETE, [0.9, 0.9, 0.88]);
    let warm = r.pick(&[Mat::new(M_TIMBER, [0.52, 0.36, 0.22]), Mat::new(M_STONE, [0.55, 0.52, 0.47]), Mat::new(M_TIMBER, [0.3, 0.24, 0.2])]);
    let plate = |k: &mut Kb, x: [f32; 2], z: [f32; 2], y: f32| {
        cuboid(k, x, [y, y + 0.32], z, &slab_m);
        k.rect(Vec3::new(x[0] + 0.15, y + 0.325, z[1] - 0.15), Vec3::X, -Vec3::Z, 0.0, x[1] - x[0] - 0.3, 0.0, z[1] - z[0] - 0.3, Vec2::ZERO, &Mat::new(M_ROOFING, [0.6, 0.59, 0.56]), [1.0, 1.0]);
    };
    // ground floor: set back glass front, solid garage and service wing
    let (gz, gw) = (z0 + 2.4, c.w * 0.38);
    let gar = if side < 0.0 { [x0, x0 + gw] } else { [x1 - gw, x1] };
    let liv = if side < 0.0 { [x0 + gw, x1] } else { [x0, x1 - gw] };
    let y1 = c.fh - 0.32;
    let mut gs = st.clone();
    gs.wall_mat = warm;
    let lm = Mass { fh: y1, ..Mass::new(liv, [gz, z1], 1, y1, Roof::None) }.faces([Fa::Skip, if side < 0.0 { Fa::Win } else { Fa::Skip }, Fa::Win, if side < 0.0 { Fa::Skip } else { Fa::Win }]);
    mass(k, &st, s, &lm, r);
    let lf = Fr::new(Vec3::new(liv[0], 0.0, gz), Vec3::X);
    let lw = liv[1] - liv[0];
    let du = -liv[0];
    let mut ops = vec![Op::new(K::Door, du, 1.25, 0.0, 2.4)];
    for (a, b) in [(0.4, du - 0.95), (du + 0.95, lw - 0.4)] {
        if b - a > 0.8 {
            ops.push(Op::new(K::Strip, (a + b) * 0.5, b - a, 0.08, y1 - 0.25));
        }
    }
    wall(k, &gs, &lf, lw, 0.0, y1, &ops, &warm);
    let gm = Mass { fh: y1, ..Mass::new(gar, [z0 + 0.6, z1 - c.d * 0.3], 1, y1, Roof::None) }.faces([Fa::Skip, Fa::Blind, Fa::Win, Fa::Blind]);
    mass(k, &gs, s, &gm, r);
    let gf = Fr::new(Vec3::new(gar[0], 0.0, z0 + 0.6), Vec3::X);
    wall(k, &gs, &gf, gw, 0.0, y1, &[garage_op(&st, gw * 0.5, (gw - 0.8).min(5.2), 0.02, 2.3)], &warm);
    plate(k, [x0, x1], [z0 + 0.1, z1], y1);
    // columns under the front of the slab
    for i in 0..3 {
        let x = liv[0] + 0.35 + (lw - 0.7) * i as f32 / 2.0;
        if x.abs() > 0.9 {
            column(k, Vec3::new(x, 0.0, z0 + 0.6), 0.09, 0.0, y1, 2, &Mat::new(M_METAL, [0.25, 0.25, 0.26]));
        }
    }
    // upper floor slid across and forward
    let uw = c.w * 0.72;
    let ux = if side < 0.0 { [x0 + 0.4, x0 + 0.4 + uw] } else { [x1 - 0.4 - uw, x1 - 0.4] };
    let uz = [z0 + 0.35, z1 - c.d * 0.28];
    let y0 = c.fh;
    for i in 1..c.floors.max(2) {
        let y = y0 + (i - 1) as f32 * c.fh;
        let um = Mass { fh: c.fh - 0.32, ..Mass::new(ux, uz, 1, c.fh - 0.32, Roof::None) }.up(y).faces([Fa::Skip, Fa::Win, Fa::Win, Fa::Win]);
        mass(k, &st, s, &um, r);
        let uf = Fr::new(Vec3::new(ux[0], 0.0, uz[0]), Vec3::X);
        // a deep frame round the glass
        let mut ds = st.clone();
        ds.reveal = 0.8;
        wall(k, &ds, &uf, uw, y, um.top(), &[Op::new(K::Strip, uw * 0.5, uw - 0.7, y + 0.12, c.fh - 0.75)], &st.wall_mat);
        cuboid_on(k, &uf, [0.35, uw - 0.35], [y + 0.5, y + 1.05], [-0.12, -0.08], &Mat::new(M_METAL, [0.5, 0.6, 0.62]));
        plate(k, [ux[0] - 0.5, ux[1] + 0.5], [uz[0] - 0.35, uz[1] + 0.5], um.top());
    }
    let top = y0 + (c.floors.max(2) - 1) as f32 * c.fh;
    chimney(k, &Style { wall_mat: Mat { tint: false, ..warm }, wall: WallKind::Concrete, ..st.clone() }, (gar[0] + gar[1]) * 0.5, uz[1] - 1.5, c.fh, top + 0.9, 0.9, 1.6, 0);
    let mut es = st.clone();
    es.party = false;
    entrance(k, &es, s, gz);
}

/// A great house: a centre with a portico, flanking ranges and end pavilions, tall windows, hipped roofs and stacks.
fn mansion(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    classical(&mut st);
    st.graded = false;
    st.shutter = None;
    st.sash = if st.age == Age::Modern { Sash::Sash } else { st.sash };
    let floors = c.floors.max(2);
    let fh = if c.floors == 1 { (c.fh * 0.78).max(3.6) } else { c.fh };
    let palace = s.form == "palace" || c.w > 40.0;
    economy(&mut st, 2.0 * (c.w + c.d), floors, 130.0);
    st.win_h = (fh - 1.5).clamp(1.7, 2.8);
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let porch_d = 2.6f32.min(c.d * 0.1);
    let zf = z0 + porch_d;
    // U plan: main range across the front, wings back on each side, garden court between
    let depth = (c.w * 0.42).clamp(8.0, 16.0).min((z1 - zf) * 0.6);
    let ww = (c.w * 0.27).clamp(5.0, 14.0);
    let rise = |sp: f32| (sp * 0.5 * 0.62).min(4.6);
    let court = z1 - zf - depth > 5.0;
    let main = Mass::new(c.x, [zf, zf + depth], floors, fh, Roof::Hip).faces(WALLS).rise(rise(depth.min(c.w)));
    mass(k, &st, s, &main, r);
    if court {
        let mut ws = st.clone();
        ws.lite = true;
        for (x, f) in [([x0 + 0.3, x0 + ww], 1), ([x1 - ww, x1 - 0.3], 3)] {
            let mut faces = [Fa::Skip, Fa::Win, Fa::Win, Fa::Win];
            faces[f] = if palace { Fa::Arcade } else { Fa::Win };
            let m = Mass::new(x, [zf + depth, z1], floors, fh * 0.94, Roof::Hip).faces(faces).rise(rise(ww).min(3.2));
            // the wing roof runs into the main roof
            let mut m2 = m.clone();
            m2.roof = Roof::None;
            mass(k, &ws, s, &m2, r);
            let mut rm = m;
            rm.z[0] -= ww * 0.5;
            rm.faces[0] = Fa::Skip;
            roof(k, &ws, s, &rm, r);
        }
    }
    // end pavilions break forward a little on long fronts
    if c.w > 22.0 {
        for x in [[x0, x0 + ww * 0.8], [x1 - ww * 0.8, x1]] {
            let pm = Mass::new(x, [zf - 0.7, zf], floors, fh, Roof::None).faces([Fa::Win, Fa::Blind, Fa::Skip, Fa::Blind]);
            mass(k, &st, s, &pm, r);
            cross_gable(k, &st, x, zf - 0.7, zf, pm.top(), main.top(), main.rise / (depth.min(c.w) * 0.5), ww * 0.8 * 0.22, None);
        }
    }
    let ph = if floors >= 2 { fh * 2.0 - 0.6 } else { fh - 0.3 };
    portico(k, &st, s, zf, (c.w * 0.14).clamp(2.4, 7.0), porch_d - 0.25, ph, if c.w > 16.0 { 6 } else { 4 }, true);
    let n = if c.w > 18.0 { 4 } else { 2 };
    for i in 0..n {
        let x = x0 + c.w * (i as f32 + 0.5) / n as f32;
        chimney(k, &st, x, main.cz() + depth * 0.18, main.top() + main.rise * 0.4, main.top() + main.rise + 1.3, 1.5, 0.7, 3);
    }
    if palace {
        let y = main.top() + main.rise * 0.72;
        clock_stage(k, &st, Vec3::new(0.0, 0.0, main.cz()), (depth * 0.34).min(5.0), y, y + 5.0, 0, false);
    }
    if !palace && floors >= 2 && r.chance(0.6) {
        let sl = main.rise / (depth.min(c.w) * 0.5);
        let f = Fr::new(Vec3::new(x0, 0.0, zf), Vec3::X);
        for u in [c.w * 0.26, c.w * 0.74] {
            dormer(k, &st, &f, u, main.top() + 1.0 * sl, 1.3, 1.5, sl, 1.0, true);
        }
    }
}

/// Self-built and informal houses: raw block and render, starter bars, a tank, an outside stair, patched roofs.
fn self_built(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.chimney = false;
    st.shutter = None;
    st.cornice = 0;
    st.surround = Trim::Sill;
    if matches!(st.wall, WallKind::HalfTimber | WallKind::Siding | WallKind::Timber) {
        st.wall = WallKind::Plaster;
    }
    let shack = c.is(&["informal_shack"]);
    if shack {
        let sheet = |c: [f32; 3]| Mat::new(M_METAL, c).layer(1);
        st.wall_mat = r.pick(&[sheet([0.55, 0.42, 0.33]), sheet([0.42, 0.5, 0.55]), Mat::new(M_TIMBER, [0.45, 0.36, 0.27])]);
        st.wall = WallKind::Metal;
        st.roof_mat = sheet([0.5, 0.42, 0.37]);
        st.win_w = 0.7;
        st.win_h = 0.6;
        st.sill_h = 1.1;
        st.surround = Trim::Casing;
        st.trim = Mat::new(M_WOOD, [0.42, 0.33, 0.24]);
        st.sill = Mat::new(M_WOOD, [0.47, 0.38, 0.28]);
        st.overhang = 0.35;
        let m = c.whole(Roof::Shed).rise(0.55);
        mass(k, &st, s, &m, r);
        // tyres and stones keep the sheets down
        for _ in 0..5 {
            let (x, t) = (m.x[0] + c.w * r.range(0.1, 0.9), r.range(0.1, 0.9));
            let y = c.body + 0.55 * t + 0.16;
            lathe(k, Vec3::new(x, 0.0, m.z[0] + c.d * t), &[(0.12, y), (0.27, y), (0.27, y + 0.16), (0.12, y + 0.16)], 8, 0.0, false, false, &Mat::new(M_PAINT, [0.08, 0.08, 0.08]));
        }
        // a patch of another sheet and a curtain of tarp for shade
        let f = c.front();
        slab(k, &f, [0.1, c.w * 0.32], [0.0, 1.3], [0.0, 0.03], &sheet([0.35, 0.45, 0.4]));
        let tarp = Mat::new(M_PAINT, [0.2, 0.36, 0.6]);
        roof_plane(k, f.at(0.2, 1.95, 1.4), f.at(c.w - 0.2, 1.9, 1.4), f.at(c.w - 0.2, 2.2, 0.0), f.at(0.2, 2.2, 0.0), 0.02, &tarp, &tarp, &tarp);
        for u in [0.25, c.w - 0.25] {
            column(k, f.at(u, 0.0, 1.35), 0.035, -s.plinth.max(0.3), 1.9, 2, &st.trim);
        }
        entrance(k, &st, s, c.z[0]);
        return;
    }
    let top_part = c.floors >= 2 && r.chance(0.5);
    let lf = if top_part { c.floors - 1 } else { c.floors };
    // concrete frame showing between block panels
    let frame_m = Mat::new(M_CONCRETE, [0.62, 0.61, 0.58]);
    let m = Mass::new(c.x, c.z, lf, c.fh, Roof::Flat).faces(WALLS).parapet(if top_part { 0.9 } else { 0.3 });
    mass(k, &st, s, &m, r);
    for (f, len) in m.walls() {
        for fl in 1..=lf {
            slab(k, &f, [-0.04, len + 0.04], [fl as f32 * c.fh - 0.25, fl as f32 * c.fh], [0.0, 0.05], &frame_m);
        }
        for u in [[0.0, 0.25], [len - 0.25, len]] {
            bar(k, &f, u, [0.0, m.top() - 0.25], [0.0, 0.04], &frame_m);
        }
    }
    let ytop = if top_part {
        let up = Mass::new([c.x[0] + 0.08, c.x[0] + c.w * 0.6], [c.z[0] + c.d * 0.35, c.z[1] - 0.08], 1, c.fh, Roof::Flat).up(m.top()).parapet(0.25);
        let mut us = st.clone();
        us.wall_mat = Mat::new(M_BRICK, [0.62, 0.38, 0.28]);
        mass(k, &us, s, &up, r);
        up.top()
    } else {
        m.top()
    };
    let iron = Mat::new(M_METAL, [0.4, 0.25, 0.17]);
    let base = m.top() + m.parapet;
    for (x, z) in [(c.x[1] - 0.2, c.z[0] + 0.2), (c.x[1] - 0.2, c.z[1] - 0.2), (c.x[0] + 0.2, c.z[0] + 0.2)] {
        for (dx, dz) in [(-0.07, -0.07), (0.07, -0.07), (0.07, 0.07), (-0.07, 0.07)] {
            square(k, Vec3::new(x + dx, 0.0, z + dz), &[(0.012, base), (0.012, base + 0.7)], true, &iron);
        }
    }
    let tank = Mat::new(M_PAINT, r.pick(&[[0.1, 0.1, 0.11], [0.2, 0.35, 0.6]]));
    let tc = Vec3::new(c.x[0] + c.w * 0.3, 0.0, c.z[1] - 1.2);
    lathe(k, tc, &[(0.55, ytop + 0.05), (0.55, ytop + 1.1), (0.4, ytop + 1.25), (0.2, ytop + 1.32)], 12, 0.0, true, true, &tank);
    if lf >= 2 {
        let f = c.front();
        balcony(k, &st, &f, [c.w * 0.5 - 1.3, c.w * 0.5 + 1.3], c.fh, 1.0, 2);
    }
    entrance(k, &st, s, c.z[0]);
}

/// Low-energy house of the near future: a solar slope to the street side, timber cladding, a glazed gable end.
fn eco_house(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    let f = c.front();
    let zb = c.z[1] - c.d * 0.35;
    st.overhang = 0.8;
    let m = Mass::new(c.x, [c.z[0], zb], c.floors, c.fh, Roof::Shed).faces(WALLS).rise((zb - c.z[0]) * 0.22);
    mass(k, &st, s, &m, r);
    // green-roofed single-storey garden wing
    let mut gs = st.clone();
    gs.roof_mat = Mat::new(M_GREEN, [0.3, 0.45, 0.22]);
    gs.wall_mat = Mat::new(M_PLASTER, [0.92, 0.91, 0.88]);
    let g = Mass::new([c.x[0] + 0.2, c.x[1] - 0.2], [zb, c.z[1]], 1, c.fh, Roof::Flat).faces([Fa::Skip, Fa::Win, Fa::Win, Fa::Win]).parapet(0.25);
    mass(k, &gs, s, &g, r);
    // timber fins and a planted pergola over the door
    let tm = Mat::new(M_WOOD, [0.5, 0.36, 0.22]);
    let n = (c.w * 0.36 / 0.28) as usize;
    let side = r.chance(0.5);
    for i in 0..n {
        let u = if side { 0.2 + i as f32 * 0.28 } else { c.w - 0.2 - i as f32 * 0.28 };
        bar(k, &f, [u - 0.03, u + 0.03], [c.fh + 0.1, m.top() - 0.15], [0.05, 0.2], &tm);
    }
    slab(k, &f, [0.0, c.w], [c.fh - 0.08, c.fh + 0.1], [0.0, 0.24], &tm);
    canopy(k, &f, [c.w * 0.5 - 1.2, c.w * 0.5 + 1.2], c.fh - 0.35, 1.3, 0.14, 2, &tm);
    entrance(k, &st, s, c.z[0]);
}

// ---------------------------------------------------------------- flats, offices, towers

/// Flats: an entrance and stair core on the street, stacks of balconies, a darker base, plant on the roof.
fn flats(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.surround = if st.wall == WallKind::Plaster && s.region == "mediterranean" { Trim::Surround } else { Trim::Sill };
    economy(&mut st, 2.0 * (c.w + c.d), c.floors, 210.0);
    st.lite = true;
    let hotel = c.is(&["hotel"]);
    let (floors, fh) = (c.floors, c.fh);
    let top = c.body;
    // the plan steps: a deeper middle and set-back ends on long blocks
    let rail = if s.region == "mediterranean" && floors <= 4 { 2 } else if hotel { 0 } else { r.pick(&[0u8, 1, 2]) };
    let rail = if rail == 2 && floors > 4 { 0 } else { rail };
    let ground = if hotel || r.chance(0.35) { Fa::Shop } else { Fa::Front };
    let mut bs = st.clone();
    bs.wall_mat = if hotel { Mat::new(M_STONE, [0.62, 0.58, 0.52]) } else { st.base_mat };
    let base = Mass::new(c.x, c.z, 1, fh, Roof::None).faces([Fa::Skip, Fa::Win, Fa::Win, Fa::Win]);
    mass(k, &bs, s, &base, r);
    let f = c.front();
    let core = 3.0f32.min(c.w * 0.3);
    // the ground floor on the street
    let u0 = c.w * 0.5;
    let mut ops = vec![Op::new(K::GlassDoor, u0, core - 0.4, 0.0, (fh - 0.5).min(2.6))];
    for sd in [-1.0f32, 1.0] {
        let (a, b) = (u0 + sd * (core * 0.5 + 0.5), u0 + sd * (c.w * 0.5 - 0.5));
        let (a, b) = (a.min(b), a.max(b));
        if ground == Fa::Shop && b - a > 2.0 {
            let n = ((b - a) / 4.2).round().max(1.0) as usize;
            for i in 0..n {
                let w = (b - a) / n as f32;
                ops.push(Op::new(K::Strip, a + (i as f32 + 0.5) * w, w - 0.5, 0.35, (fh - 0.95).min(2.6)));
            }
        } else if b - a > 1.2 {
            let (cs, _) = bays(b - a, st.bay, false);
            for u in cs {
                ops.push(Op::new(K::Win, a + u, st.win_w.min(1.8), 1.0, 1.3));
            }
        }
    }
    wall(k, &bs, &f, c.w, 0.0, fh, &ops, &bs.wall_mat);
    if ground == Fa::Shop && !hotel {
        for sd in [-1.0f32, 1.0] {
            let (a, b) = (u0 + sd * (core * 0.5 + 0.5), u0 + sd * (c.w * 0.5 - 0.6));
            if (a - b).abs() > 3.0 {
                sign_band(k, &st, &f, [a.min(b), a.max(b)], [fh - 0.55, fh - 0.12], 0.08, r);
            }
        }
    }
    canopy(k, &f, [u0 - core * 0.5 - 0.4, u0 + core * 0.5 + 0.4], (fh - 0.35).min(2.85), if hotel { 1.5 } else { 1.3 }, 0.18, if hotel { 2 } else { 0 }, &st.accent);
    // upper floors
    let ws = c.whole(Roof::None).walls();
    let bay = st.bay.max(3.0);
    for (i, (f, len)) in ws.iter().enumerate() {
        let (cs, bw) = bays(*len, bay, i == 0);
        let n = cs.len();
        let core_bay = if i == 0 { Some(n / 2) } else if i == 2 { None } else { Some(n / 2).filter(|_| n > 8) };
        // which bays carry balconies: pairs, mirrored about the middle
        let has = |j: usize| -> bool {
            let q = j.min(n - 1 - j);
            if hotel { i % 2 == 1 || i == 0 } else if n < 4 { q == 0 && i % 2 == 0 } else { q % 4 == 1 || q % 4 == 2 }
        };
        let mut ops = vec![];
        for fl in 1..floors {
            let y = fl as f32 * fh;
            for (j, u) in cs.iter().enumerate() {
                if core_bay == Some(j) {
                    continue;
                }
                if has(j) {
                    ops.push(Op { hood: 9, ..Op::new(K::Win, *u, (bw - 0.7).min(2.4), y + 0.06, 2.2f32.min(fh - 0.4)) });
                } else {
                    ops.push(Op::new(K::Win, *u, st.win_w.min(bw - 0.7), y + 0.85, 1.4f32.min(fh - 1.2)));
                }
            }
        }
        if let Some(j) = core_bay {
            // the stair is lit by one tall slot with panels at the half landings
            let u = cs[j];
            ops.push(Op { hood: 9, ..Op::new(K::Void(0.18), u, 1.7f32.min(bw - 0.6), fh + 0.3, top - fh - 0.9) });
        }
        wall(k, &st, f, *len, fh, top, &ops, &st.wall_mat);
        if let Some(j) = core_bay {
            let (u, hw) = (cs[j], 1.7f32.min(bw - 0.6) * 0.5);
            let mut y = fh + 0.3;
            let end = top - 0.6;
            let g = f.shift(0.0, -0.18);
            while y < end - 0.4 {
                let q = (y + fh - 0.7).min(end);
                glass(k, &g, [u - hw, u + hw], [y, q], 0.0, st.glass_tint, false);
                bar(k, &g, [u - 0.03, u + 0.03], [y, q], [0.0, 0.05], &st.frame);
                if q + 0.05 < end {
                    slab(k, &g, [u - hw, u + hw], [q, (q + 0.7).min(end)], [0.0, 0.08], &st.accent);
                }
                y = q + 0.7;
            }
        }
        // floor lines and balconies
        slab(k, f, [-0.05, len + 0.05], [fh - 0.12, fh + 0.12], [0.0, 0.06], &st.sill);
        let mut j = 0;
        while j < n {
            if core_bay == Some(j) || !has(j) {
                j += 1;
                continue;
            }
            // join neighbouring bays into one balcony
            let mut e = j;
            while e + 1 < n && has(e + 1) && core_bay != Some(e + 1) && e - j < if hotel { 5 } else { 1 } {
                e += 1;
            }
            let (a, b) = (cs[j] - bw * 0.5 + 0.2, cs[e] + bw * 0.5 - 0.2);
            for fl in 1..floors {
                balcony(k, &st, f, [a, b], fl as f32 * fh, if hotel { 1.0 } else { 1.35 }, rail);
                if e == j + 1 && fl % 2 == 0 {
                    // a screen between neighbours
                    let m = (a + b) * 0.5;
                    let y = fl as f32 * fh;
                    cuboid_on(k, f, [m - 0.03, m + 0.03], [y, y + 1.9], [0.0, 1.25], &st.sill);
                }
            }
            j = e + 1;
        }
        // coloured spandrels in some blocks
        if s.seed % 3 == 0 && !hotel {
            for (j, u) in cs.iter().enumerate() {
                if core_bay == Some(j) || has(j) {
                    continue;
                }
                for fl in 1..floors {
                    let y = fl as f32 * fh;
                    panel(k, f, [u - st.win_w.min(bw - 0.7) * 0.5, u + st.win_w.min(bw - 0.7) * 0.5], [y + 0.12, y + 0.76], 0.012, &st.accent);
                }
            }
        }
    }
    let pitched_roof = pitched(&s.roof) || (s.region == "mediterranean" && floors <= 5 && r.chance(0.6));
    let m = c.whole(if pitched_roof { Roof::Hip } else { Roof::Flat }).rise((c.w.min(c.d) * 0.5 * 0.4).min(3.0)).parapet(0.75);
    if pitched_roof {
        // a low tiled hip, cut off flat on deep plans
        hip_roof(k, &st, &m, m.rise.max(1.2), None);
    } else {
        roof(k, &st, s, &m, r);
        roof_plant(k, &st, c.x, c.z, top + 0.02, floors, r);
    }
    if hotel {
        let c0 = c.w * 0.5;
        sign_band(k, &st, &f, [c0 - c.w * 0.22, c0 + c.w * 0.22], [top + 0.05, top + 0.7], 0.12, r);
    }
    entrance(k, &st, s, c.z[0]);
}

/// A two-storey motel: doors along open galleries, posts, an office with a sign at the front.
fn motel(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.surround = Trim::None;
    let g = 1.7f32;
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let of = z0 + (c.d * 0.16).clamp(5.0, 8.0);
    let body = Mass::new([x0 + g, x1 - g], [of, z1], c.floors, c.fh, Roof::None).faces([Fa::Win, Fa::Skip, Fa::Win, Fa::Skip]);
    mass(k, &st, s, &body, r);
    let ws = body.walls();
    let deck = Mat::new(M_CONCRETE, [0.72, 0.71, 0.68]);
    let steel = Mat::new(M_PAINT, [0.9, 0.9, 0.87]);
    for i in [1usize, 3] {
        let (f, len) = ws[i];
        let (cs, bw) = bays(len, 4.0, false);
        let mut ops = vec![];
        for fl in 0..c.floors {
            let y = fl as f32 * c.fh;
            for u in &cs {
                ops.push(Op::new(K::Door, u - bw * 0.25, 0.95, y + 0.02, 2.1));
                ops.push(Op::new(K::Win, u + bw * 0.16, 1.6, y + 0.75, 1.35));
            }
        }
        wall(k, &st, &f, len, 0.0, c.body, &ops, &st.wall_mat);
        for fl in 1..c.floors {
            balcony(k, &st, &f, [0.0, len], fl as f32 * c.fh, g - 0.1, 2);
        }
        for u in 0..=cs.len() {
            let u = (0.1 + u as f32 * (len - 0.2) / cs.len() as f32).min(len - 0.1);
            column(k, f.at(u, 0.0, g - 0.15), 0.06, 0.0, c.body, 2, &steel);
        }
        let _ = deck;
    }
    // stairs at the back of each gallery
    let m = Mass::new([x0, x1], [of, z1], 1, c.body, Roof::Hip).rise(c.w.min(c.d) * 0.5 * 0.32);
    hip_roof(k, &st, &m, m.rise, None);
    let office = Mass::new(c.x, [z0, of], 1, c.fh + 0.5, Roof::Flat).faces([Fa::Skip, Fa::Win, Fa::Upper, Fa::Win]).parapet(0.7);
    let mut os = st.clone();
    os.wall_mat = st.base_mat;
    mass(k, &os, s, &office, r);
    let f = c.front();
    wall(k, &os, &f, c.w, 0.0, office.top(), &[Op::new(K::GlassDoor, c.w * 0.5, 1.9, 0.0, 2.4), Op::new(K::Strip, c.w * 0.21, c.w * 0.3, 0.5, 2.0), Op::new(K::Strip, c.w * 0.79, c.w * 0.3, 0.5, 2.0)], &os.wall_mat);
    canopy(k, &f, [0.4, c.w - 0.4], 2.75, 1.4, 0.25, 0, &st.accent);
    sign_band(k, &st, &f, [c.w * 0.3, c.w * 0.7], [office.top() - 0.1, office.top() + 0.75], 0.15, r);
    entrance(k, &st, s, z0);
}

/// Curtain walling on one face: spandrel bands, glass per bay and floor, mullions the full height.
#[allow(clippy::too_many_arguments)]
fn curtain(k: &mut Kb, st: &Style, f: &Fr, len: f32, y0: f32, floors: u32, fh: f32, bay: f32, fin: f32, spandrel: &Mat) {
    let n = (len / bay).round().max(1.0) as usize;
    let bw = len / n as f32;
    let sp = (fh * 0.24).clamp(0.6, 1.1);
    let top = y0 + floors as f32 * fh;
    let mm = Mat::new(M_METAL, [0.62, 0.64, 0.66]);
    for fl in 0..floors {
        let y = y0 + fl as f32 * fh;
        panel(k, f, [0.0, len], [y, y + sp], 0.0, spandrel);
        for i in 0..n {
            glass(k, f, [i as f32 * bw, (i + 1) as f32 * bw], [y + sp, y + fh], 0.0, st.glass_tint, false);
        }
        if !st.lite || floors <= 14 {
            slab(k, f, [0.0, len], [y + sp - 0.05, y + sp + 0.04], [0.0, 0.05], &mm);
        }
    }
    for i in 0..=n {
        let u = i as f32 * bw;
        bar(k, f, [(u - 0.05).max(0.0), (u + 0.05).min(len)], [y0, top], [0.0, 0.08 + fin], &mm);
        if i < n && bay > 2.4 {
            let v = u + bw * 0.5;
            bar(k, f, [v - 0.025, v + 0.025], [y0, top], [0.0, 0.06], &mm);
        }
    }
}

/// The street floor of offices and towers: glass set back behind columns, a lobby with a canopy.
fn lobby(k: &mut Kb, st: &Style, s: &KitSpec, x: [f32; 2], z: [f32; 2], h: f32, col: &Mat, posts: Option<(Mat, u32)>) {
    let set = 1.6f32;
    let (w, d) = (x[1] - x[0], z[1] - z[0]);
    // (field stones are for the foot of a house in the country; in strips beside glass doors they look absurd)
    let render = Mat::new(M_CONCRETE, if s.seed % 3 == 0 { [0.34, 0.34, 0.35] } else { [0.62, 0.6, 0.56] });
    let col = if col.id == M_RUBBLE && matches!(st.age, Age::Modern | Age::Future) { &render } else { col };
    // most houses of a business street let the ground floor to shops; the others show their hall
    let shops = s.category == "commercial" && matches!(st.age, Age::Modern | Age::Future) && s.seed % 10 < 8;
    let inner = walls_of(x[0] + 0.3, x[1] - 0.3, z[0] + set, z[1] - 0.3);
    // the columns along the front: how many bays (an odd number: the door is in the middle one), where they stand
    let n = ((w / 6.5).round() as usize).max(2) | 1;
    let column = |i: usize| 0.45 + (w - 0.9) * i as f32 / n as f32;
    // the canopy and the name on its edge stay under the names of the shops, or they hide those next to the door. It
    // stands 1.5 m before them, so from the pavement across it looks a good deal higher than it hangs.
    let (cw, cy) = (2.3f32.min(w * 0.23), (h - 1.3).clamp(2.5, 3.2));
    let mut fronts: Vec<u8> = vec![];
    for (i, (f, len)) in inner.iter().enumerate() {
        let door_u = f.u_of(Vec3::ZERO);
        let dw = 3.6f32.min(len * 0.4);
        if i == 0 {
            let mut ops = vec![Op { show: 5, ..Op::new(K::GlassDoor, door_u, dw, 0.0, 2.9f32.min(h - 0.4)) }];
            let sides = [[0.3, door_u - dw * 0.5 - 0.3], [door_u + dw * 0.5 + 0.3, len - 0.3]];
            let cols: Vec<f32> = (0..=n).map(|j| f.u_of(Vec3::new(x[0] + column(j), 0.0, z[0]))).collect();
            let units = if shops { shop_units(s, sides, &cols) } else { vec![] };
            for [a, b] in sides.into_iter().filter(|_| units.is_empty()) {
                ops.push(Op { hood: 9, show: 5, ..Op::new(K::Strip, (a + b) * 0.5, b - a, 0.15, h - 0.5) });
            }
            for ([a, b], show) in &units {
                ops.push(Op { hood: 9, show: *show, ..Op::new(K::Strip, (a + b) * 0.5, b - a - 0.12, 0.15, h - 0.5) });
            }
            wall(k, st, f, *len, 0.0, h, &ops, col);
            fronts = units.iter().map(|u| u.1).collect();
            let_shops(k, s, f, &units, h, set, [door_u - cw, door_u + cw], col.col);
        } else {
            let n = (len / 7.0).round().max(1.0) as usize;
            let bw = len / n as f32;
            // round the corner one looks into the shop there (the walls run round the house: right, back, left), then into
            // others; a house without shops shows its hall
            let show = |j: usize| {
                let next = match i { 1 => j, 3 => n - 1 - j, _ => j + 5 };
                let corner = if i == 3 { fronts.first() } else { fronts.last() };
                if !shops { 5 } else if next < 2 && i != 2 { corner.copied().unwrap_or(2) } else { 1 + ((s.seed / 11 + (i * 5 + next / 2 * 3) as u64) % 4) as u8 }
            };
            let ops: Vec<Op> = (0..n).map(|j| Op { hood: 9, show: show(j), ..Op::new(if i == 2 && j == n / 2 { K::Roller } else { K::Strip }, (j as f32 + 0.5) * bw, bw - 0.9, if i == 2 && j == n / 2 { 0.05 } else { 0.6 }, h - 1.1) }).collect();
            wall(k, st, f, *len, 0.0, h, &ops, col);
            if s.floors <= 60 && i != 2 {
                // the panes stand in metal frames, with a sill that throws the rain off (the tallest towers have no
                // triangles to spare)
                let trim = Mat::new(M_METAL, [0.17, 0.175, 0.18]).layer(COAT);
                for o in ops.iter().filter(|o| o.kind == K::Strip) {
                    frame(k, f, [o.u0, o.u1], [o.y0, o.y1], 0.09, [-0.02, 0.05], &trim);
                    slab(k, f, [o.u0 - 0.08, o.u1 + 0.08], [o.y0 - 0.06, o.y0], [0.0, 0.14], &trim);
                }
            }
        }
    }
    // soffit under the overhang, and columns along the front
    let f = Fr::new(Vec3::new(x[0], 0.0, z[0]), Vec3::X);
    k.quad_uv([f.at(0.0, h, 0.0), f.at(w, h, 0.0), f.at(w, h, -d), f.at(0.0, h, -d)], [[0.0, 0.0], [w, 0.0], [w, d], [0.0, d]], -Vec3::Y, &Mat::new(M_PAINT, [0.85, 0.85, 0.83]), [0.7; 4]);
    for i in 0..=n {
        let u = column(i);
        let (m, kind) = posts.unwrap_or((Mat::new(M_CONCRETE, [0.78, 0.77, 0.74]), 1));
        match kind {
            // square piers of the wall's stone on a plinth, slim steel, splayed legs, or a round column
            0 => {
                bar(k, &f, [(u - 0.62).max(0.0), (u + 0.62).min(w)], [0.0, h], [-1.05, 0.02], &m);
                bar(k, &f, [(u - 0.7).max(0.0), (u + 0.7).min(w)], [0.0, 0.8], [-1.1, 0.06], &m);
            }
            2 => bar(k, &f, [(u - 0.2).max(0.0), (u + 0.2).min(w)], [0.0, h], [-0.75, -0.05], &m),
            3 => {
                for e in [-1.0f32, 1.0] {
                    k.beam(f.at(u, 0.0, -0.45), f.at((u + e * 1.5).clamp(0.3, w - 0.3), h, -0.45), f.n, 0.42, 0.42, &m);
                }
            }
            // (the tallest towers have no triangles to spare)
            _ => lathe(k, f.at(u, 0.0, -0.45), &[(0.36, 0.0), (0.36, h)], if s.floors > 60 { 12 } else { 24 }, 0.0, true, false, &m),
        }
    }
    if st.sign.is_empty() && s.category == "commercial" {
        // the name of the house along the front edge of the canopy
        let (u, y) = ([w * 0.5 - cw, w * 0.5 + cw], [cy - 0.18, cy + 0.24]);
        slab(k, &f, u, y, [1.45, 1.5], &Mat::new(M_METAL, [0.3, 0.31, 0.33]));
        k.signs.push(crate::architect::signs::SignSpot::flat(f.at(w * 0.5, (y[0] + y[1]) * 0.5, 1.5), f.n, u[1] - u[0], y[1] - y[0]));
    }
    canopy(k, &f, [w * 0.5 - cw, w * 0.5 + cw], cy, 1.5, 0.22, 0, &Mat::new(M_METAL, [0.3, 0.31, 0.33]));
    let mut es = st.clone();
    es.party = false;
    entrance(k, &es, s, z[0]);
}

/// The shops in the glazing either side of a lobby door: from where to where, and what each window shows (`Kb::show`).
/// Each fills a bay between two of the columns `cols`; a strip too narrow for a shop goes to its neighbour.
fn shop_units(s: &KitSpec, sides: [[f32; 2]; 2], cols: &[f32]) -> Vec<([f32; 2], u8)> {
    let r = &mut R(s.seed.wrapping_mul(0x94D0_49BB_1331_11EB) | 1);
    let mut out: Vec<([f32; 2], u8)> = vec![];
    for [a, b] in sides {
        if b - a < 3.2 {
            continue;
        }
        let mut cuts = vec![a];
        for c in cols.iter().copied().filter(|c| *c < b - 3.2) {
            if c - cuts[cuts.len() - 1] >= 3.2 {
                cuts.push(c);
            }
        }
        cuts.push(b);
        for c in cuts.windows(2) {
            // (no two shops of a house sell the same, as long as there are other trades)
            let mut sells = 2;
            for _ in 0..16 {
                sells = r.pick(&[1u8, 1, 2, 2, 3, 10, 4, 4, 6, 7, 8, 9]);
                if out.iter().all(|o| o.1 != sells) {
                    break;
                }
            }
            out.push(([c[0], c[1]], sells));
        }
    }
    out
}

/// The fronts of the shops let on the ground floor of an office block or tower: piers, a riser and a board for the
/// name of each, some with an awning, some with a sign over the pavement.
/// `set` = how far the glazing stands behind the upper wall, `canopy` = from where to
/// where the canopy over the house door reaches. `wall` = the colour of the wall round them.
#[allow(clippy::too_many_arguments)]
fn let_shops(k: &mut Kb, s: &KitSpec, f: &Fr, units: &[([f32; 2], u8)], h: f32, set: f32, canopy: [f32; 2], wall: Vec3) {
    // (a chance of its own: the storeys above must come out as they did)
    let r = &mut R(s.seed.wrapping_mul(0xD6E8_FEB8_6659_FD93) | 1);
    let mut last = f32::MIN;
    for (i, ([p, q], show)) in units.iter().enumerate() {
        let (p, q, show, unit) = (*p, *q, *show, i as u8 + 1);
        {
            // (sheet metal, sprayed: layer 2 of M_METAL is smooth as well)
            let fm = r.pick(&[
                Mat::new(M_METAL, [0.16, 0.17, 0.18]).layer(COAT),
                Mat::new(M_METAL, [0.62, 0.63, 0.64]).layer(COAT),
                Mat::new(M_PAINT, [0.12, 0.2, 0.17]).layer(COAT),
                Mat::new(M_PAINT, [0.14, 0.17, 0.26]).layer(COAT),
                Mat::new(M_PAINT, [0.33, 0.12, 0.11]).layer(COAT),
                Mat::new(M_PAINT, [0.82, 0.8, 0.75]).layer(COAT),
                Mat::new(M_PAINT, [0.36, 0.26, 0.18]).layer(COAT),
            ]);
            // (a pale front in a pale stone wall cannot be told from it, and the window looks like a picture on the wall)
            let pale = |c: Vec3| c.dot(Vec3::new(0.3, 0.59, 0.11)) > 0.5;
            let fm = if pale(fm.col) && pale(wall) { Mat::new(M_PAINT, [0.17, 0.24, 0.27]).layer(COAT) } else { fm };
            for (x0, x1) in [(p, p + 0.16), (q - 0.16, q)] {
                slab(k, f, [x0, x1], [0.0, h - 0.32], [0.0, 0.1], &fm);
            }
            slab(k, f, [p + 0.16, q - 0.16], [0.0, 0.42], [0.0, 0.06], &fm);
            let y = [h - 1.0, h - 0.36];
            // (front and underside only: the piers and the name hide the rest)
            let (a, b) = (p + 0.16, q - 0.16);
            panel(k, f, [a, b], y, 0.1, &fm);
            k.quad_uv([f.at(a, y[0], 0.0), f.at(b, y[0], 0.0), f.at(b, y[0], 0.1), f.at(a, y[0], 0.1)], [[a, 0.0], [b, 0.0], [b, 0.1], [a, 0.1]], -Vec3::Y, &fm, [0.6; 4]);
            // the metal frame that holds the glass, proud of the front, and a sill that throws the rain off
            let trim = Mat::new(M_METAL, if pale(fm.col) { [0.2, 0.19, 0.18] } else { [0.42, 0.43, 0.44] }).layer(COAT);
            if s.floors <= 60 {
                // (the tallest towers have no triangles to spare)
                frame(k, f, [a, b], [0.42, y[0]], 0.05, [0.03, 0.14], &trim);
                slab(k, f, [p + 0.1, q - 0.1], [0.37, 0.42], [0.0, 0.2], &trim);
            }
            // the shop's own door, at one end
            let d = if r.chance(0.5) { p + 0.3 } else { q - 1.35 };
            frame(k, f, [d, d + 1.05], [0.02, 2.2f32.min(y[0])], 0.07, [0.06, 0.11], &fm);
            bar(k, f, [d + 0.12, d + 0.15], [0.85, 1.35], [0.11, 0.15], &Mat::new(M_METAL, [0.7, 0.71, 0.72]));
            let spot = |at: Vec3, w: f32, h: f32, blade: bool| crate::architect::signs::SignSpot { at, n: f.n, w, h, unit, blade, show };
            // the name hangs under the edge of the upper wall, on the street side of the columns: behind them it would be
            // cut from every slanting view. It keeps clear of the canopy, which hides what is right beside it as well.
            let free = [[p + 0.15, (q - 0.15).min(canopy[0] - 1.6)], [(p + 0.15).max(canopy[1] + 1.6), q - 0.15]];
            let [a, b] = free.into_iter().max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0]))).filter(|a| a[1] - a[0] > 1.1).unwrap_or([p + 0.15, q - 0.15]);
            let board = [h - 0.68, h - 0.05];
            let g = Fr::new(f.at(b, 0.0, set - 0.06), -f.t);
            slab(k, f, [a, b], board, [set - 0.06, set + 0.12], &fm);
            panel(k, &g, [0.0, b - a], board, 0.0, &fm);
            k.signs.push(spot(f.at((a + b) * 0.5, (board[0] + board[1]) * 0.5, set + 0.12), b - a, board[1] - board[0], false));
            if r.chance(0.3) {
                let c = Mat::new(M_PAINT, r.pick(&[[0.62, 0.15, 0.13], [0.15, 0.4, 0.28], [0.18, 0.3, 0.52], [0.86, 0.82, 0.72], [0.76, 0.58, 0.3]]));
                awning(k, f, [p + 0.2, q - 0.2], y[0], (y[0] - 2.1).clamp(0.4, 1.0) * 1.3, &c, &c);
            }
            if r.chance(0.55) {
                let (w, h1) = r.pick(&[(0.8, 0.8), (0.65, 1.6), (0.75, 1.1), (0.9, 0.9)]);
                // (above the name, not behind the canopy, and not right beside the neighbour's)
                let u = [p + 0.4, q - 0.4].into_iter().find(|u| (*u < canopy[0] - 0.6 || *u > canopy[1] + 0.6) && u - last > 2.5);
                if let Some(u) = u {
                    k.signs.push(spot(f.at(u, (h + 0.35).max(2.7) + h1 * 0.5, set + 0.1), w, h1, true));
                    last = u;
                }
            }
        }
    }
}

/// An office block of three to a dozen storeys: ribbon windows, a precast grid, brick piers or curtain walling.
fn offices(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.shutter = None;
    st.frame = Mat::new(M_METAL, [0.25, 0.26, 0.28]);
    st.glass_tint = Vec3::new(0.62, 0.7, 0.74);
    st.lite = 2.0 * (c.w + c.d) * c.floors as f32 > 500.0;
    let (fh, floors) = (c.fh, c.floors);
    let kind = match st.wall {
        WallKind::Curtain => 0,
        WallKind::Brick => 3,
        _ => 1 + (r.f() * 2.0) as u32,
    };
    // set the top floor back on bigger blocks
    let set = floors >= 5 && r.chance(0.6);
    let up = floors - 1 - set as u32;
    let h0 = fh;
    lobby(k, &st, s, c.x, c.z, h0, &st.base_mat.clone(), None);
    let top = h0 + up as f32 * fh;
    let conc = if st.wall == WallKind::Curtain { Mat::new(M_CONCRETE, [0.75, 0.75, 0.73]) } else { st.wall_mat };
    for (f, len) in c.whole(Roof::None).walls() {
        match kind {
            0 => curtain(k, &st, &f, len, h0, up, fh, if st.lite { 3.0 } else { 1.6 }, 0.0, &Mat::new(M_PAINT, [0.3, 0.36, 0.4])),
            1 => {
                // ribbon windows: long strips between solid bands
                let ops: Vec<Op> = (0..up).map(|i| Op { hood: 9, ..Op::new(K::Strip, len * 0.5, len - 1.4, h0 + i as f32 * fh + 0.95, fh - 1.55) }).collect();
                wall(k, &st, &f, len, h0, top, &ops, &conc);
                for i in 0..up {
                    let y = h0 + i as f32 * fh + 0.95;
                    slab(k, &f, [0.6, len - 0.6], [y - 0.1, y], [0.0, 0.12], &st.sill);
                }
            }
            _ => {
                // a deep grid: piers and spandrels standing proud of the glass
                let bay = if kind == 3 { 3.4 } else { 3.0 };
                let bay = if st.lite { bay * 1.25 } else { bay };
                let (cs, bw) = bays(len, bay, false);
                let mut gs = st.clone();
                gs.reveal = if kind == 3 { 0.25 } else { 0.42 };
                gs.surround = Trim::None;
                let mut ops = vec![];
                for i in 0..up {
                    let y = h0 + i as f32 * fh;
                    for u in &cs {
                        ops.push(Op { hood: 9, ..Op::new(K::Win, *u, bw - if kind == 3 { 0.95 } else { 0.5 }, y + if kind == 3 { 0.9 } else { 0.55 }, fh - if kind == 3 { 1.5 } else { 0.85 }) });
                    }
                }
                wall(k, &gs, &f, len, h0, top, &ops, &conc);
                if kind == 3 {
                    // brick piers rise through the floors
                    for i in 0..=cs.len() {
                        let u = if i < cs.len() { cs[i] - bw * 0.5 } else { cs[cs.len() - 1] + bw * 0.5 };
                        bar(k, &f, [(u - 0.28).max(0.0), (u + 0.28).min(len)], [h0, top], [0.0, 0.16], &conc);
                    }
                    slab(k, &f, [-0.05, len + 0.05], [top - 0.4, top], [0.0, 0.2], &st.sill);
                }
            }
        }
        slab(k, &f, [-0.04, len + 0.04], [h0 - 0.05, h0 + 0.3], [0.0, 0.1], &st.sill);
    }
    let mut rs = st.clone();
    rs.wall_mat = conc;
    let m = Mass { y0: h0, ..Mass::new(c.x, c.z, up, fh, Roof::Flat) }.parapet(if set { 1.0 } else { 0.8 });
    roof(k, &rs, s, &m, r);
    let mut ry = top;
    let (mut rx, mut rz) = (c.x, c.z);
    if set {
        let i = 2.4f32.min(c.w * 0.12);
        rx = [c.x[0] + i, c.x[1] - i];
        rz = [c.z[0] + i, c.z[1] - i];
        for (f, len) in walls_of(rx[0], rx[1], rz[0], rz[1]) {
            curtain(k, &st, &f, len, top + 0.02, 1, fh - 0.2, 2.6, 0.0, &Mat::new(M_PAINT, [0.3, 0.36, 0.4]));
        }
        ry = top + fh - 0.2;
        cuboid(k, [rx[0] - 0.9, rx[1] + 0.9], [ry, ry + 0.35], [rz[0] - 0.9, rz[1] + 0.9], &Mat::new(M_METAL, [0.8, 0.81, 0.82]));
        ry += 0.35;
        // the roof itself is felt or membrane; the metal is only its edge
        let felt = [[0.5, 0.49, 0.46], [0.6, 0.59, 0.56], [0.36, 0.35, 0.34]][(s.seed / 7 % 3) as usize];
        k.rect(Vec3::new(rx[0] - 0.65, ry + 0.012, rz[1] + 0.65), Vec3::X, -Vec3::Z, 0.0, rx[1] - rx[0] + 1.3, 0.0, rz[1] - rz[0] + 1.3, Vec2::ZERO, &Mat::new(M_ROOFING, felt), [0.95, 0.95]);
    }
    roof_plant(k, &rs, rx, rz, ry + 0.02, floors, r);
}

// ---------------------------------------------------------------- shops, sheds and industry

/// Big single-storey shops, cinemas and restaurants: a glazed entrance portal with the sign, panelled walls, docks behind.
fn big_box(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.frame = Mat::new(M_METAL, [0.22, 0.23, 0.25]);
    st.shutter = None;
    st.quoins = false;
    if st.wall == WallKind::Curtain || st.wall == WallKind::Siding {
        st.wall = WallKind::Concrete;
        st.wall_mat = Mat::new(M_CONCRETE, [0.82, 0.8, 0.76]);
    }
    let small = c.w * c.d < 520.0;
    let cinema = c.is(&["cinema"]);
    let mall = s.form == "mall";
    // one room behind all windows: the tables of a restaurant, the aisles of a supermarket. A mall has a shop in each bay.
    let show: u8 = if c.is(&["restaurant"]) { 4 } else { 2 };
    let trade = |j: usize| if mall { [1u8, 8, 3, 7, 4, 1, 2][(s.seed as usize % 7 + j * 3) % 7] } else { show };
    k.one_shop = !mall;
    k.shops += 1;
    let h = c.body;
    let rec = if small { 0.0 } else { 1.0f32 };
    let zf = c.z[0] + rec;
    let m = Mass::new(c.x, [zf, c.z[1]], 1, h, Roof::Flat).faces([Fa::Skip, Fa::Skip, Fa::Skip, Fa::Skip]).parapet(1.0);
    roof(k, &st, s, &m, r);
    let ws = m.walls();
    let accent = st.accent;
    // side and rear walls: tilt-up panels with joints, a coloured top band, high strip lights, doors and docks
    for (i, (f, len)) in ws.iter().enumerate() {
        let n = (len / 7.5).round().max(1.0) as usize;
        let bw = len / n as f32;
        let mut ops = vec![];
        for j in 0..n {
            let u = (j as f32 + 0.5) * bw;
            if i == 2 && !small && (j == n / 2 || j == n / 2 + 1 && n > 3 || j + 1 == n / 2 && n > 3) {
                ops.push(Op::new(K::Roller, u, 3.2, 0.05, 3.4f32.min(h - 0.8)));
            } else if small && i != 2 {
                ops.push(Op { show, ..Op::new(K::Strip, u, bw * 0.62, 0.78, 1.72) });
            } else if !cinema && i != 2 && (j == 0 || (h > 4.5 && j % 2 == 0)) {
                ops.push(if j == 0 { Op { show: trade(i), ..Op::new(K::Strip, u, bw * 0.7, 0.4, (h - 1.6).min(3.0)) } } else { Op::new(K::Strip, u, bw * 0.7, h - 1.5, 0.8) });
            }
        }
        if i == 2 {
            ops.push(Op::new(K::Door, 1.4, 1.0, 0.0, 2.1));
        }
        if i != 0 {
            wall(k, &st, f, *len, 0.0, h, &ops, &st.wall_mat);
        }
        if i != 0 {
            for j in 0..=n {
                let u = j as f32 * bw;
                bar(k, f, [(u - 0.22).max(0.0), (u + 0.22).min(*len)], [0.0, h + 0.5], [0.0, 0.1], &st.wall_mat);
            }
        }
        if i == 2 && !small {
            for o in ops.iter().filter(|o| o.kind == K::Roller) {
                canopy(k, f, [o.u0 - 0.4, o.u1 + 0.4], o.y1 + 0.2, 1.4, 0.12, 0, &Mat::new(M_METAL, [0.5, 0.51, 0.53]));
                for u in [o.u0 - 0.35, o.u1 + 0.1] {
                    slab(k, f, [u, u + 0.25], [0.0, 1.1], [0.0, 0.2], &Mat::new(M_PAINT, [0.85, 0.65, 0.1]));
                }
            }
        }
        slab(k, f, [-0.02, len + 0.02], [h + 0.35, h + 1.0], [0.0, 0.06], &accent);
        slab(k, f, [-0.02, len + 0.02], [0.0, 0.9], [0.0, 0.05], &st.base_mat);
    }
    // the front: glass between piers, a canopy walk and a tall sign portal over the doors
    let (f, len) = ws[0];
    let u0 = len * 0.5;
    let pw = if small { (c.w * 0.36).clamp(3.4, 6.0) } else { (c.w * 0.3).clamp(8.0, 22.0) };
    let gh = (h - 1.5).clamp(2.3, 3.6);
    let mut ops = vec![];
    for (a, b) in [(0.5, u0 - pw * 0.5 - 0.1), (u0 + pw * 0.5 + 0.1, len - 0.5)] {
        let n = ((b - a) / 6.0).round().max(1.0) as usize;
        let bw = (b - a) / n as f32;
        for j in 0..n {
            // cinemas show posters, not goods
            let u = a + (j as f32 + 0.5) * bw;
            if cinema {
                ops.push(Op::new(K::Win, u, 1.5, 0.8, 2.0));
            } else {
                ops.push(Op { hood: 9, show: trade(j + if a > u0 { 4 } else { 0 }), ..Op::new(K::Strip, u, bw - 0.7, 0.45, gh - 0.45) });
            }
        }
    }
    let dw = if small { 2.0 } else { (pw * 0.5).min(7.5) };
    let dh = 2.6f32.min(h - 0.6);
    ops.push(Op { hood: 9, show: if mall || cinema { 5 } else { show }, ..Op::new(K::GlassDoor, u0, dw, 0.0, dh) });
    wall(k, &st, &f, len, 0.0, h, &ops, &st.wall_mat);
    k.one_shop = false;
    let steel = Mat::new(M_METAL, [0.3, 0.31, 0.33]);
    let walk = rec + if small { 1.1 } else { 0.5 };
    for (a, b) in [(0.2, u0 - pw * 0.5), (u0 + pw * 0.5, len - 0.2)] {
        canopy(k, &f, [a, b], gh + 0.12, walk, 0.28, if small { 0 } else { ((b - a) / 6.0).round().max(2.0) as usize }, &steel);
    }
    // portal: two piers and a deep header carrying the sign
    let ph = h + if small { 1.0 } else { 2.2 };
    let pm = if cinema { accent } else { Mat::new(M_CONCRETE, [0.9, 0.89, 0.86]) };
    let po = rec.max(0.35);
    let pier = if small { 0.45 } else { 1.0 };
    for u in [u0 - pw * 0.5, u0 + pw * 0.5 - pier] {
        cuboid_on(k, &f, [u, u + pier], [-s.plinth.max(0.3), ph], [-0.4, po], &pm);
    }
    cuboid_on(k, &f, [u0 - pw * 0.5 + pier, u0 + pw * 0.5 - pier], [dh + 0.5, ph], [-0.4, po - 0.12], &accent);
    cuboid_on(k, &f, [u0 - pw * 0.5 - 0.15, u0 + pw * 0.5 + 0.15], [ph, ph + 0.18], [-0.5, po + 0.15], &steel);
    let g = f.shift(0.0, po - 0.12);
    let sy = [dh + 0.5 + (ph - dh - 0.5) * 0.22, ph - (ph - dh - 0.5) * 0.18];
    sign_band(k, &st, &g, [u0 - pw * 0.5 + pier + 0.3, u0 + pw * 0.5 - pier - 0.3], sy, 0.1, r);
    if mall || cinema {
        // an atrium roof light, or the auditorium boxes, rise above
        if mall {
            vault(k, [-c.w * 0.08, c.w * 0.08], [zf + c.d * 0.12, c.z[1] - c.d * 0.12], h + 0.9, c.w * 0.05, 0.0, 10, &Mat::new(M_METAL, [0.5, 0.62, 0.68]), &steel, None, Some(st.glass_tint));
        } else {
            cuboid(k, [c.x[0] + 0.6, c.x[1] - 0.6], [h, h + 2.4], [zf + c.d * 0.3, c.z[1] - 0.6], &st.wall_mat);
        }
    }
    if !cinema {
        roof_plant(k, &st, [c.x[0], c.x[1]], [zf + if mall { 0.0 } else { 0.0 }, if mall { zf + c.d * 0.12 } else { c.z[1] }], h + 0.02, 1, r);
    }
    let mut es = st.clone();
    es.party = false;
    entrance(k, &es, s, c.z[0] + rec);
}

/// Sheds: warehouses with portal frames and docks, data halls with louvres and chillers.
fn warehouse(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.shutter = None;
    let old = matches!(st.age, Age::Victorian | Age::Classic | Age::Old);
    let data = c.is(&["data_center"]);
    let h = c.body;
    if old {
        // a brick warehouse: storeys of segment-headed windows, loading bays with hoists, a low roof behind a parapet
        st.arch = 0.35;
        st.surround = Trim::Key;
        st.cornice = 2;
        st.quoins = false;
        let floors = ((h / 3.6).round() as u32).max(2);
        economy(&mut st, 2.0 * (c.w + c.d), floors, 150.0);
        st.bay = st.bay.max(3.4);
        let m = Mass::new(c.x, c.z, floors, h / floors as f32, Roof::Flat).faces([Fa::Win; 4]).parapet(0.8);
        let mut mm = m.clone();
        mm.faces[0] = Fa::Skip;
        mass(k, &st, s, &mm, r);
        let f = c.front();
        let (cs, bw) = bays(c.w, st.bay, true);
        let mut ops = vec![];
        for fl in 0..floors {
            let y = fl as f32 * m.fh;
            for (j, u) in cs.iter().enumerate() {
                if j % 4 == cs.len() / 2 % 4 {
                    ops.push(Op::new(if fl == 0 { K::Roller } else { K::Door }, *u, if fl == 0 { 2.8f32.min(bw - 0.5) } else { 1.9 }, y + 0.05, 2.9f32.min(m.fh - 0.5)).arched(0.3, false));
                } else {
                    ops.push(Op::new(K::Win, *u, st.win_w.min(1.5), y + 0.95, 1.7f32.min(m.fh - 1.4)).arched(0.35, false));
                }
            }
        }
        wall(k, &st, &f, c.w, 0.0, h, &ops, &st.wall_mat);
        let mut fs = m.clone();
        fs.faces = [Fa::Win; 4];
        face_trim(k, &st, &fs, &f, c.w, 0);
        for (j, u) in cs.iter().enumerate() {
            if j % 4 == cs.len() / 2 % 4 {
                // hoist beam and gablet
                k.beam(f.at(*u, h - 0.8, 0.0), f.at(*u, h - 0.8, 1.4), f.t, 0.2, 0.16, &Mat::new(M_METAL, [0.2, 0.2, 0.2]));
                tympanum(k, &f, [u - bw * 0.5, u + bw * 0.5], h + 0.88, bw * 0.3, 0.25, &st.wall_mat, &st.sill);
                k.tri_uv([f.at(u - bw * 0.5, h + 0.88, -0.05), f.at(u + bw * 0.5, h + 0.88, -0.05), f.at(*u, h + 0.88 + bw * 0.3, -0.05)], [[0.0, 0.0], [bw, 0.0], [bw * 0.5, bw * 0.3]], -f.n, &st.wall_mat);
            }
        }
        roof_plant(k, &st, c.x, c.z, h + 0.02, 1, r);
        steps(k, &st, &f, c.w * 0.5, 2.8, 0.0, st.door_drop.min(0.5));
        return;
    }
    let clad = Mat { id: M_METAL, layer: 1, ..st.wall_mat };
    let base = Mat::new(M_CONCRETE, [0.68, 0.67, 0.64]);
    let ob = if data { 0.0 } else { (c.w * 0.4).clamp(7.0, 16.0) };
    let rise = if data { 0.0 } else { (c.w * 0.5 * 0.1).min(2.2) };
    for (i, (f, len)) in c.whole(Roof::None).walls().iter().enumerate() {
        let n = (len / 7.0).round().max(2.0) as usize;
        let bw = len / n as f32;
        let mut ops = vec![];
        for j in 0..n {
            let u = (j as f32 + 0.5) * bw;
            if i == 0 && !data {
                if (u - len * 0.5).abs() > 2.6 + 1.8 {
                    ops.push(Op::new(K::Roller, u, 3.4f32.min(bw - 0.8), 0.05, 4.2f32.min(h - 1.2)));
                }
            } else if data && i % 2 == 1 {
                ops.push(Op::new(K::Louvre, u, bw * 0.6, 0.9, 2.2));
            }
        }
        if i == 0 {
            ops.push(Op::new(if data { K::GlassDoor } else { K::Door }, len * 0.5, if data { 3.0 } else { 1.0 }, 0.0, 2.3));
        }
        // masonry to 1.2 m then sheeting: one wall, a base course over it
        wall(k, &st, f, *len, 0.0, h, &ops, &clad);
        let mut a = 0.0;
        let mut cuts: Vec<(f32, f32)> = ops.iter().filter(|o| o.y0 < 1.0).map(|o| (o.u0 - 0.12, o.u1 + 0.12)).collect();
        cuts.push((*len, *len));
        cuts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        for (p, q) in cuts {
            slab(k, f, [a, p], [0.0, 1.2], [0.0, 0.08], &base);
            a = q;
        }
        for j in 0..=n {
            let u = (j as f32 * bw).clamp(0.12, len - 0.12);
            bar(k, f, [u - 0.12, u + 0.12], [1.2, h], [0.0, 0.1], &st.accent);
        }
        for o in ops.iter().filter(|o| o.kind == K::Roller) {
            canopy(k, f, [o.u0 - 0.3, o.u1 + 0.3], o.y1 + 0.25, 1.3, 0.1, 0, &st.accent);
            for u in [o.u0 - 0.4, o.u1 + 0.12] {
                slab(k, f, [u, u + 0.28], [0.0, 1.2], [0.08, 0.3], &Mat::new(M_PAINT, [0.85, 0.65, 0.1]));
            }
        }
        // daylight sheets high in the long walls
        if !data && i % 2 == 1 {
            for j in 0..n {
                let u = (j as f32 + 0.5) * bw;
                if j % 2 == 0 {
                    slab(k, f, [u - bw * 0.3, u + bw * 0.3], [h - 2.0, h - 0.8], [0.0, 0.04], &Mat::new(M_METAL, [0.75, 0.82, 0.84]).layer(1));
                }
            }
        }
    }
    let mut rs = st.clone();
    rs.wall_mat = clad;
    rs.roof_mat = Mat { id: M_METAL, col: srgb([0.62, 0.64, 0.66]), tint: false, layer: 1 };
    rs.overhang = 0.25;
    if data {
        roof(k, &rs, s, &Mass::new(c.x, c.z, 1, h, Roof::Flat).parapet(1.6), r);
        // rows of chillers behind the screen
        let (nx, nz) = (((c.w - 8.0) / 9.0).floor().clamp(1.0, 5.0) as usize, ((c.d - 10.0) / 8.0).floor().clamp(1.0, 8.0) as usize);
        let mm = Mat::new(M_METAL, [0.72, 0.73, 0.74]);
        let dark = Mat::new(M_METAL, [0.15, 0.15, 0.16]);
        for i in 0..nx {
            for j in 0..nz {
                let (x, z) = (c.x[0] + 4.0 + (i as f32 + 0.5) * (c.w - 8.0) / nx as f32, c.z[0] + 5.0 + (j as f32 + 0.5) * (c.d - 10.0) / nz as f32);
                cuboid(k, [x - 2.6, x + 2.6], [h + 0.3, h + 2.1], [z - 1.1, z + 1.1], &mm);
                for q in [-1.6f32, 0.0, 1.6] {
                    lathe(k, Vec3::new(x + q, 0.0, z), &[(0.7, h + 2.1), (0.7, h + 2.3), (0.55, h + 2.3), (0.1, h + 2.15)], 10, 0.0, false, false, &dark);
                }
            }
        }
    } else {
        let m = Mass::new(c.x, c.z, 1, h, Roof::Gable).faces([Fa::Blind; 4]).rise(rise).ridge_x(false);
        gable_roof(k, &rs, &m, rise, r);
        // ridge vents
        let n = (c.d / 12.0).ceil() as usize;
        for i in 0..n {
            let z = c.z[0] + c.d * (i as f32 + 0.5) / n as f32;
            lathe(k, Vec3::new(0.0, 0.0, z), &[(0.35, h + rise - 0.1), (0.35, h + rise + 0.7), (0.6, h + rise + 0.75), (0.45, h + rise + 1.05), (0.0, h + rise + 1.15)], 10, 0.0, true, false, &rs.roof_mat);
        }
        // the office lodge at the door
        let f = c.front();
        let ow = ob.min(c.w * 0.4).min(5.0);
        let u = c.w * 0.5;
        canopy(k, &f, [u - ow * 0.35, u + ow * 0.35], 2.7, 1.3, 0.16, 0, &st.accent);
        sign_band(k, &st, &f, [u - 2.4, u + 2.4], [(h - 1.7).max(3.2), (h - 0.7).max(4.0)], 0.1, r);
    }
    if data {
        canopy(k, &c.front(), [c.w * 0.5 - 2.6, c.w * 0.5 + 2.6], 2.9, 1.5, 0.3, 2, &st.accent);
    }
    entrance(k, &st, s, c.z[0]);
}

/// A brick factory: north lights over the floor, tall steel windows between piers, an office block and a stack.
fn factory(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.sash = Sash::Small;
    st.shutter = None;
    st.quoins = false;
    st.cornice = 0;
    st.arch = if matches!(st.age, Age::Victorian) { 0.35 } else { 0.0 };
    st.surround = if st.age == Age::Victorian { Trim::Key } else { Trim::Sill };
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let off = (c.d * 0.14).clamp(6.0, 11.0);
    let (floors, fh) = (c.floors, c.fh);
    let h = c.body.min(9.0).max(5.0);
    // office range at the front, two storeys or more
    let mut os = st.clone();
    os.bay = 3.3;
    os.cornice = 1;
    os.bands = true;
    let of = floors.max(2);
    let ofh = if floors >= 2 { fh.min(4.0) } else { (h * 0.62).max(3.3) };
    let om = Mass::new(c.x, [z0, z0 + off], of, ofh, Roof::Flat).faces([Fa::Front, Fa::Win, Fa::Win, Fa::Win]).parapet(1.0);
    economy(&mut os, 2.0 * (c.w + off), of, 90.0);
    mass(k, &os, s, &om, r);
    let f = c.front();
    sign_band(k, &st, &f, [c.w * 0.5 - (c.w * 0.25).min(8.0), c.w * 0.5 + (c.w * 0.25).min(8.0)], [om.top() + 0.1, om.top() + 0.85], 0.08, r);
    // the shop floor
    let hall = walls_of(x0, x1, z0 + off, z1);
    let nz = 0;
    let _ = nz;
    let mut hs = st.clone();
    hs.lite = true;
    for (i, (f, len)) in hall.iter().enumerate() {
        if i == 0 {
            continue;
        }
        let n = (len / 5.2).round().clamp(2.0, 16.0) as usize;
        let bw = len / n as f32;
        let mut ops = vec![];
        for j in 0..n {
            let u = (j as f32 + 0.5) * bw;
            if (i == 1 && j == n / 2) || (i == 2 && j % 3 == 1) {
                ops.push(Op::new(K::Roller, u, 3.4f32.min(bw - 0.9), 0.05, 3.6f32.min(h - 0.8)));
            } else {
                ops.push(Op::new(K::Win, u, (bw - 1.6).min(3.4), 1.2, h - 2.2).arched(st.arch, false));
            }
        }
        wall(k, &hs, f, *len, 0.0, h, &ops, &st.wall_mat);
        for j in 0..=n {
            let u = (j as f32 * bw).clamp(0.3, len - 0.3);
            bar(k, f, [u - 0.3, u + 0.3], [0.0, h], [0.0, 0.16], &st.wall_mat);
        }
        slab(k, f, [0.0, *len], [h - 0.35, h], [0.0, 0.2], &st.wall_mat);
    }
    // the inner end wall of the hall where it stands above the office is hidden by the roof teeth
    let ld = z1 - z0 - off;
    let nt = (ld / 8.0).round().clamp(2.0, 9.0) as usize;
    let tw = ld / nt as f32;
    let rise = (tw * 0.42).min(3.4);
    let steel = Mat::new(M_METAL, [0.3, 0.32, 0.33]);
    for i in 0..nt {
        let (za, zb) = (z0 + off + i as f32 * tw, z0 + off + (i + 1) as f32 * tw);
        // glazing faces away from the street, the slate slope towards it
        let g = Fr::new(Vec3::new(x1, 0.0, zb - 0.02), -Vec3::X);
        let np = (c.w / 3.2).round() as usize;
        panel(k, &g, [0.0, c.w], [h, h + 0.4], 0.0, &st.wall_mat);
        for j in 0..np {
            let (a, b) = (c.w * j as f32 / np as f32, c.w * (j + 1) as f32 / np as f32);
            glass(k, &g, [a, b], [h + 0.4, h + rise - 0.12], 0.0, st.glass_tint, false);
            bar(k, &g, [(a - 0.05).max(0.0), a + 0.05], [h + 0.4, h + rise], [0.0, 0.08], &steel);
            panel(k, &g, [(a + b) * 0.5 - 0.02, (a + b) * 0.5 + 0.02], [h + 0.4, h + rise], 0.02, &steel);
        }
        roof_plane(k, Vec3::new(x0 - 0.1, h + 0.1, za), Vec3::new(x1 + 0.1, h + 0.1, za), Vec3::new(x1 + 0.1, h + rise + 0.1, zb + 0.18), Vec3::new(x0 - 0.1, h + rise + 0.1, zb + 0.18), 0.14, &Mat { id: M_SLATE, ..st.roof_mat }, &steel, &steel);
        for (x, n) in [(x0, -Vec3::X), (x1, Vec3::X)] {
            k.tri_uv([Vec3::new(x, h, za), Vec3::new(x, h, zb), Vec3::new(x, h + rise, zb)], [[za, h], [zb, h], [zb, h + rise]], n, &st.wall_mat);
        }
    }
    // the stack: tapered brick with iron bands and a corbelled head
    let ch = s.p("chimney_height_m", 30.0).min(h * 4.0).max(16.0);
    let p = Vec3::new(if r.chance(0.5) { x1 - 2.6 } else { x0 + 2.6 }, 0.0, z1 - 3.0);
    let br = (ch * 0.045).clamp(0.9, 1.9);
    square(k, p, &[(br * 1.25, 0.0), (br * 1.25, h + 1.5)], true, &st.wall_mat);
    lathe(k, p, &[(br, h + 1.5), (br * 0.68, ch - 1.6), (br * 0.95, ch - 0.9), (br * 0.95, ch - 0.3), (br * 0.8, ch), (br * 0.55, ch), (br * 0.5, ch - 0.8)], 14, 0.0, true, true, &st.wall_mat);
    for i in 1..5 {
        let t = i as f32 / 5.0;
        let rr = br * (1.0 - 0.32 * t) + 0.05;
        let y = h + 1.5 + (ch - 3.1 - h) * t;
        lathe(k, p, &[(rr - 0.1, y - 0.06), (rr, y - 0.06), (rr, y + 0.06), (rr - 0.1, y + 0.06)], 14, 0.0, true, false, &steel);
    }
    entrance(k, &os, s, z0);
}

/// Halls under a vaulted steel roof: hangars, modern stations and terminals.
fn hall(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.frame = Mat::new(M_METAL, [0.25, 0.26, 0.28]);
    st.glass_tint = Vec3::new(0.6, 0.7, 0.75);
    st.lite = true;
    let hangar = c.is(&["hangar", "works_hall"]);
    let roofm = Mat::new(M_METAL, [0.72, 0.74, 0.76]);
    let steel = Mat::new(M_METAL, [0.55, 0.56, 0.58]);
    let f = c.front();
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let clad = Mat { id: M_METAL, layer: 1, ..st.wall_mat };
    if hangar {
        let h = c.body * 0.55;
        let rise = c.body * 0.45 + s.roof_h.min(3.0);
        for (i, (g, len)) in c.whole(Roof::None).walls().iter().enumerate() {
            if i == 0 {
                continue;
            }
            let n = (len / 6.0).round() as usize;
            let bw = len / n as f32;
            let ops: Vec<Op> = (0..n).filter(|j| j % 2 == 0 && i != 2).map(|j| Op::new(K::Strip, (j as f32 + 0.5) * bw, bw * 0.7, h - 1.9, 1.2)).collect();
            wall(k, &st, g, *len, 0.0, h, &ops, &clad);
            for j in 0..=n {
                let u = (j as f32 * bw).clamp(0.15, len - 0.15);
                bar(k, g, [u - 0.15, u + 0.15], [0.0, h], [0.0, 0.3], &steel);
            }
        }
        vault(k, c.x, c.z, h, rise, 0.5, 16, &roofm, &steel, Some(&clad), None);
        // sliding doors: tall leaves on two tracks across nearly the whole front
        let n = (c.w / 5.5).round().max(4.0) as usize;
        let dw = (c.w - 1.6) / n as f32;
        for (a, b) in [(0.0, 0.8), (c.w - 0.8, c.w)] {
            slab(k, &f, [a, b], [0.0, h], [-0.02, 0.0], &clad);
            panel(k, &f, [a, b], [0.0, h], 0.0, &clad);
        }
        for i in 0..n {
            let u = [0.8 + i as f32 * dw, 0.8 + (i + 1) as f32 * dw];
            let d = if i % 2 == 0 { 0.12 } else { 0.0 };
            slab(k, &f, u, [0.05, h - 0.05], [d - 0.15, d], &clad);
            glass(k, &f, [u[0] + 0.5, u[1] - 0.5], [h * 0.62, h * 0.62 + 1.2], d + 0.01, st.glass_tint, false);
            frame(k, &f, [u[0], u[1]], [0.05, h - 0.05], 0.12, [d, d + 0.05], &steel);
        }
        panel(k, &f, [0.0, c.w], [0.0, h], -0.16, &clad);
        slab(k, &f, [0.0, c.w], [h - 0.05, h + 0.45], [0.0, 0.35], &st.accent);
        // wicket door in the leaf at the middle
        leaves(k, &st, &f, [c.w * 0.5 - 0.5, c.w * 0.5 + 0.5], [0.05, 2.15], 0.18);
        entrance(k, &st, s, z0);
        return;
    }
    // concourse at the street, train shed or gates behind
    let front_d = (c.d * 0.3).clamp(9.0, 26.0);
    let h = c.body.max(6.0);
    let ws = walls_of(x0 + 0.5, x1 - 0.5, z0 + 2.0, z0 + front_d);
    for (i, (g, len)) in ws.iter().enumerate() {
        let n = (len / 4.0).round().max(3.0) as usize;
        let bw = len / n as f32;
        let fl = c.floors.max(2);
        let hh = h / fl as f32;
        if i == 0 {
            let u = len * 0.5;
            for q in 0..fl {
                for j in 0..n {
                    let (a, b) = (j as f32 * bw, (j + 1) as f32 * bw);
                    if q == 0 && a < u + 3.0 && b > u - 3.0 {
                        continue;
                    }
                    glass(k, g, [a, b], [q as f32 * hh + 0.2, (q + 1) as f32 * hh], 0.0, st.glass_tint, true);
                }
                slab(k, g, [0.0, *len], [q as f32 * hh, q as f32 * hh + 0.2], [0.0, 0.1], &steel);
            }
            // the doors fill the gap left in the ground floor glazing
            let a = ((u - 3.0) / bw).floor() * bw;
            let b = ((u + 3.0) / bw).ceil() * bw;
            let dn = ((b - a) / 1.1).round() as usize;
            for j in 0..dn {
                let (p, q) = (a + (b - a) * j as f32 / dn as f32, a + (b - a) * (j + 1) as f32 / dn as f32);
                glass(k, g, [p, q], [0.0, 2.5], -0.05, st.glass_tint, true);
                frame(k, g, [p, q], [0.0, 2.5], 0.06, [-0.05, 0.02], &st.frame);
            }
            glass(k, g, [a, b], [2.5, hh], 0.0, st.glass_tint, true);
            slab(k, g, [a, b], [2.45, 2.6], [-0.06, 0.1], &steel);
            for j in 0..=n {
                let u = j as f32 * bw;
                bar(k, g, [(u - 0.06).max(0.0), (u + 0.06).min(*len)], [if u > a + 0.1 && u < b - 0.1 { 2.6 } else { 0.0 }, h], [0.0, 0.22], &steel);
            }
        } else {
            let ops: Vec<Op> = (0..n).map(|j| Op::new(K::Strip, (j as f32 + 0.5) * bw, bw - 0.9, 0.6, h - 1.6)).collect();
            wall(k, &st, g, *len, 0.0, h, if i == 2 { &[] } else { &ops }, &Mat::new(M_CONCRETE, [0.78, 0.77, 0.74]));
        }
    }
    // the great roof sweeps over the pavement
    let rise = (c.w * 0.09).clamp(1.5, 7.0);
    vault(k, [x0 - 0.8, x1 + 0.8], [z0 + 0.9, z0 + front_d + 0.4], h, rise, 0.9, 16, &roofm, &Mat::new(M_TIMBER, [0.62, 0.48, 0.33]), Some(&Mat::new(M_METAL, [0.6, 0.66, 0.7])), None);
    let n = (c.w / 9.0).round().max(2.0) as usize;
    for i in 0..=n {
        let u = 0.4 + (c.w - 0.8) * i as f32 / n as f32;
        column(k, f.at(u, 0.0, -1.0), 0.28, 0.0, h, 2, &steel);
    }
    sign_band(k, &st, &Fr::new(Vec3::new(x0, 0.0, z0 + 0.55), Vec3::X), [c.w * 0.5 - (c.w * 0.18).min(9.0), c.w * 0.5 + (c.w * 0.18).min(9.0)], [h - 1.3, h - 0.1], 0.2, r);
    let zs = z0 + front_d;
    if c.is(&["airport_terminal"]) || matches!(s.form.as_str(), "airfield" | "airport") || s.category != "transport" {
        // the gates behind it under a lower roof, glazed all round. (A terminal's rooms fill its whole footprint to the
        // full height, src/architect/terminal.rs: a shell smaller than they are lets their lamps show in the sky)
        let whole = c.is(&["airport_terminal"]);
        let ph = if whole { h } else { h * 0.7 };
        let px = if whole { [x0 + 0.5, x1 - 0.5] } else { [x0 + c.w * 0.12, x1 - c.w * 0.12] };
        let fl = if whole { c.floors.max(1) } else { 2 };
        for (i, (g, len)) in walls_of(px[0], px[1], zs, z1).iter().enumerate() {
            if i == 0 {
                continue;
            }
            curtain(k, &st, g, *len, 0.0, fl, ph / fl as f32, 4.0, 0.0, &Mat::new(M_METAL, [0.6, 0.62, 0.64]));
        }
        vault(k, px, [zs, z1], ph, 2.2, 0.6, 10, &roofm, &steel, Some(&steel), None);
        return entrance(k, &st, s, z0);
    }
    // train shed: platforms under repeated arches on columns, open at the sides
    let nb = (c.w / 16.0).round().max(1.0) as usize;
    let bw = c.w / nb as f32;
    let nc = ((z1 - zs) / 9.0).round().max(2.0) as usize;
    let plat = Mat::new(M_PAVING, [0.6, 0.59, 0.56]);
    for i in 0..nb {
        let x = [x0 + i as f32 * bw, x0 + (i + 1) as f32 * bw];
        vault(k, x, [zs + 0.4, z1], h * 0.75, bw * 0.2, 0.0, 10, &Mat::new(M_METAL, [0.55, 0.66, 0.7]), &steel, None, None);
        for j in 0..=nc {
            let z = zs + 0.8 + (z1 - zs - 1.4) * j as f32 / nc as f32;
            for e in [x[0] + 0.3, x[1] - 0.3] {
                column(k, Vec3::new(e, 0.0, z), 0.2, 0.05, h * 0.75, 2, &steel);
            }
            k.beam(Vec3::new(x[0] + 0.3, h * 0.72, z), Vec3::new(x[1] - 0.3, h * 0.72, z), Vec3::Z, 0.3, 0.18, &steel);
        }
        // platform edge and a train-length canopy bench line
        cuboid(k, [x[0] + bw * 0.3, x[1] - bw * 0.3], [0.05, 0.95], [zs + 0.6, z1 - 0.2], &plat);
        for e in [x[0] + bw * 0.3, x[1] - bw * 0.3 - 0.35] {
            cuboid(k, [e, e + 0.35], [0.95, 0.965], [zs + 0.6, z1 - 0.2], &Mat::new(M_PAINT, [0.9, 0.78, 0.25]));
        }
    }
    entrance(k, &st, s, z0);
}

/// Farm buildings: board-clad barns with a gambrel or steep roof, great doors, a hay door and a lean-to.
/// A stone ramp for carts up to a wide door: shallow enough to walk and roll up.
fn cart_ramp(k: &mut Kb, st: &Style, f: &Fr, u: f32, w: f32, drop: f32) {
    // (steeper where it would run out into the street)
    let n = (drop / if drop > 1.2 { 0.17 } else { 0.12 }).ceil().max(1.0) as usize;
    let going = (5.6 / n as f32).min(0.55);
    let m = Mat::new(M_RUBBLE, [0.52, 0.49, 0.44]);
    let sm = if st.age == Age::Modern { Mat::new(M_CONCRETE, [0.62, 0.61, 0.59]) } else { m };
    for i in 0..n {
        let top = 0.01 - i as f32 * drop / n as f32;
        let d = [if i == 0 { 0.0 } else { 0.5 + (i - 1) as f32 * going }, 0.5 + i as f32 * going];
        tread(k, f, [u - w * 0.5, u + w * 0.5], [-drop - 0.4, top], d, &sm);
        cuboid_on(k, f, [u - w * 0.5, u + w * 0.5], [-drop - 0.4, top], d, &sm);
    }
}

fn barn(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    let stone = matches!(st.wall, WallKind::Stone | WallKind::Rubble | WallKind::Brick);
    let modern = !matches!(st.age, Age::Old | Age::Classic);
    st.chimney = false;
    st.shutter = None;
    st.quoins = false;
    if modern {
        let red = r.pick(&[[0.42, 0.13, 0.1], [0.42, 0.13, 0.1], [0.36, 0.33, 0.3], [0.8, 0.79, 0.75]]);
        st.wall_mat = Mat::new(M_TIMBER, red);
        st.trim = Mat::new(M_PAINT, [0.92, 0.91, 0.87]);
        st.frame = st.trim;
        st.wall = WallKind::Timber;
        st.roof_mat = Mat::new(M_METAL, [0.5, 0.51, 0.52]);
    }
    let boat = c.is(&["boathouse", "marina"]);
    let lean = c.w > 9.0 && !boat && r.chance(0.6);
    let lw = if lean { (c.w * 0.24).min(4.0) } else { 0.0 };
    let side = r.chance(0.5);
    let x = if side { [c.x[0] + lw, c.x[1]] } else { [c.x[0], c.x[1] - lw] };
    // the door stays on the building's axis, so the nave is not far off it
    let w = x[1] - x[0];
    let h = if modern { c.body * 0.72 } else { c.body * 0.8 };
    let gambrel = modern && !boat && s.region != "western_europe" || (modern && s.seed % 3 == 0 && !boat);
    let rise = (w * if gambrel { 0.42 } else { 0.38 }).min(c.body + s.roof_h - h + 0.5);
    let m = Mass::new(x, c.z, 1, h, if gambrel { Roof::Gambrel } else { Roof::Gable }).faces([Fa::Skip, Fa::Skip, Fa::Skip, Fa::Skip]).rise(rise).ridge_x(false);
    let dw = (w * 0.42).clamp(2.6, 5.0);
    let dh = (h - 0.7).clamp(2.3, 4.4);
    let dm = if modern { st.wall_mat } else { Mat::new(M_TIMBER, [0.33, 0.24, 0.16]) };
    let door = |k: &mut Kb, f: &Fr, u: f32| {
        // a pair of ledged and braced leaves hung on a rail
        for sd in [0.0f32, 1.0] {
            let (a, b) = (u - dw * 0.5 + sd * dw * 0.5 + 0.02, u - dw * 0.5 + (sd + 1.0) * dw * 0.5 - 0.02);
            slab(k, f, [a, b], [0.03, dh], [0.02, 0.09], &dm);
            let g = f.shift(0.0, 0.09);
            frame(k, &g, [a, b], [0.03, dh], 0.16, [0.0, 0.03], &st.trim);
            slab(k, &g, [a + 0.16, b - 0.16], [dh * 0.5 - 0.08, dh * 0.5 + 0.08], [0.0, 0.03], &st.trim);
            for (p, q) in [(0.1, dh * 0.5), (dh * 0.5, dh - 0.1)] {
                k.beam(g.at(a + 0.1, p, 0.012), g.at(b - 0.1, q, 0.012), f.n, 0.14, 0.025, &st.trim);
            }
        }
        slab(k, f, [u - dw * 0.8, u + dw * 0.8], [dh + 0.03, dh + 0.16], [0.0, 0.12], &Mat::new(M_METAL, [0.15, 0.15, 0.16]));
    };
    for (i, (f, len)) in m.walls().iter().enumerate() {
        let n = (len / 4.2).round().max(1.0) as usize;
        let mut ops = vec![];
        if i % 2 == 1 {
            for j in 0..n {
                let u = (j as f32 + 0.5) * len / n as f32;
                if stone {
                    ops.push(Op::new(K::Louvre, u, 0.3, h * 0.35, 1.5)); // breathing slits
                } else {
                    ops.push(Op::new(K::Win, u, 1.0, 1.2, 0.9));
                }
            }
        }
        wall(k, &st, f, *len, 0.0, h, &ops, &st.wall_mat);
        if stone && i % 2 == 1 {
            for j in 0..=n {
                buttress(k, &st, f, (j as f32 * len / n as f32).clamp(0.4, len - 0.4), 0.7, 0.75, h * 0.75);
            }
        }
        if i % 2 == 0 {
            let u = f.u_of(Vec3::ZERO);
            if i == 0 && !boat {
                cart_ramp(k, &st, f, u, dw + 0.4, st.door_drop);
            }
            if boat && i == 0 {
                door(k, f, u);
            } else if i == 0 || r.chance(0.7) {
                door(k, f, u);
            }
            for (a, b) in [(0.0, 0.18), (len - 0.18, *len)] {
                if !stone {
                    bar(k, f, [a, b], [0.0, h], [0.0, 0.04], &st.trim);
                }
            }
            if !stone && !gambrel {
                gable_wall(k, &st, f, *len, h, rise, Some(Op::new(K::Win, len * 0.5, 1.1, h + rise * 0.22, 1.0f32.min(rise * 0.3))), &st.wall_mat);
            }
        } else if !stone {
            for a in [[0.0, 0.18], [len - 0.18, *len]] {
                bar(k, f, a, [0.0, h], [0.0, 0.04], &st.trim);
            }
        }
    }
    if gambrel {
        roof(k, &st, s, &Mass { faces: [Fa::Blind; 4], ..m.clone() }, r);
        // hay door with a hoist hood
        let f = m.walls()[0].0;
        let c0 = w * 0.5;
        slab(k, &f, [c0 - 0.75, c0 + 0.75], [h + 0.5, h + 2.3f32.min(rise * 0.62)], [0.0, 0.06], &dm);
        frame(k, &f.shift(0.0, 0.06), [c0 - 0.75, c0 + 0.75], [h + 0.5, h + 2.3f32.min(rise * 0.62)], 0.12, [0.0, 0.03], &st.trim);
        k.beam(f.at(c0, h + rise - 0.55, 0.0), f.at(c0, h + rise - 0.55, 1.3), f.t, 0.16, 0.16, &st.trim);
        // cupola vent
        let y = h + rise;
        let p = Vec3::new(m.cx(), 0.0, m.cz());
        square(k, p, &[(0.6, y - 0.4), (0.6, y + 1.1)], false, &st.trim);
        square(k, p, &[(0.85, y + 1.1), (0.0, y + 1.8)], false, &st.roof_mat);
        square(k, p, &[(0.0, y + 1.08), (0.85, y + 1.08), (0.85, y + 1.1)], false, &st.trim);
    } else {
        let faces = if stone { [Fa::Win, Fa::Blind, Fa::Win, Fa::Blind] } else { [Fa::Blind; 4] };
        let mut gm = m.clone();
        gm.faces = faces;
        if stone {
            roof(k, &st, s, &gm, r);
        } else {
            // the gable walls stand already
            let mut hidden = st.clone();
            hidden.wall_mat = st.wall_mat;
            gm.faces = [Fa::Skip; 4];
            let go = 0.35;
            gm.z = [c.z[0] - go, c.z[1] + go];
            roof(k, &hidden, s, &gm, r);
        }
    }
    if lean {
        let lx = if side { [c.x[0], x[0]] } else { [x[1], c.x[1]] };
        let out = if side { 3 } else { 1 };
        let mut faces = [Fa::Blind; 4];
        faces[if side { 1 } else { 3 }] = Fa::Skip;
        faces[out] = Fa::Win;
        lean_to(k, &st, s, &Mass::new(lx, [c.z[0] + 1.0, c.z[1] - 1.0], 1, h * 0.55, Roof::None).faces(faces), out, h * 0.28, r);
    }
    if c.is(&["marina"]) {
        // clubhouse deck over the water side
        let f = Fr::new(Vec3::new(x[1], 0.0, c.z[1]), -Vec3::X);
        balcony(k, &st, &f, [0.3, w - 0.3], 0.0, 1.4, 2);
    }
    let f = c.front();
    slab(k, &f, [c.w * 0.5 - dw * 0.55, c.w * 0.5 + dw * 0.55], [-s.plinth.max(0.3), 0.0], [0.0, 1.0], &Mat::new(M_CONCRETE, [0.55, 0.54, 0.5]));
}

/// A stepped buttress against a wall.
#[allow(clippy::too_many_arguments)]
fn buttress(k: &mut Kb, st: &Style, f: &Fr, u: f32, w: f32, out: f32, h: f32) {
    let m = st.wall_mat;
    let (a, b) = (u - w * 0.5, u + w * 0.5);
    // it stands on the same footing as the wall, down to the lowest ground around the building
    slab(k, f, [a - 0.06, b + 0.06], [st.foot, 0.05], [0.0, out + 0.12], &st.plinth);
    for (y0, y1, d) in [(0.05, h * 0.5, out), (h * 0.5, h * 0.86, out * 0.62)] {
        slab(k, f, [a, b], [y0, y1], [0.0, d], &m);
        // weathered set-off
        let i = if d == out { out * 0.62 } else { 0.0 };
        let up = (d - i) * 1.2;
        k.quad_uv([f.at(a, y1, d), f.at(b, y1, d), f.at(b, y1 + up, i), f.at(a, y1 + up, i)], [[a, 0.0], [b, 0.0], [b, 0.5], [a, 0.5]], (f.n + Vec3::Y * 0.8).normalize(), &st.sill, [1.0; 4]);
        for (e, s) in [(a, -1.0f32), (b, 1.0)] {
            k.tri_uv([f.at(e, y1, i), f.at(e, y1, d), f.at(e, y1 + up, i)], [[0.0, 0.0], [d, 0.0], [0.0, up]], f.t * s, &m);
        }
    }
}

// ---------------------------------------------------------------- public buildings

/// Town halls, libraries, museums and post offices in the classical manner: rusticated base, tall main floor,
/// portico, hipped roof, and a clock tower rising from the middle of a town hall.
fn civic_classical(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    classical(&mut st);
    let hall = c.is(&["town_hall"]) || s.form == "clock_tower";
    let floors = c.floors.max(if c.fh > 5.0 { 1 } else { 2 });
    let fh = c.body / floors as f32;
    economy(&mut st, 2.0 * (c.w + c.d), floors, 130.0);
    st.win_h = (fh - 1.6).clamp(1.6, 3.2);
    st.win_w = st.win_w.clamp(1.15, 1.7);
    st.bay = st.bay.max(3.3);
    st.graded = floors >= 3;
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let big = c.w > 13.0;
    let deep = if big { 3.0f32 } else { 2.0 };
    let zf = z0 + deep;
    let brk = if c.w > 18.0 { 1.1 } else { 0.0 };
    // the main range across the front; a lower hall behind it on one axis, courts either side
    let depth = (c.d * 0.42).clamp(9.0, 20.0).min(z1 - zf);
    let court = z1 - zf - depth > 7.0 && c.w > 16.0;
    let zb = if court { zf + depth } else { z1 };
    let main = Mass::new([x0, x1], [zf + brk, zb], floors, fh, if pitched(&s.roof) || hall { Roof::Hip } else { Roof::Flat }).faces(WALLS);
    let span = c.w.min(main.d());
    let rise = (span * 0.5 * 0.55).min(5.5);
    let main = main.rise(rise).parapet(1.0);
    let mut upper = st.clone();
    upper.arch = if hall && s.seed % 2 == 0 { 1.0 } else { 0.0 };
    mass(k, &upper, s, &main, r);
    // rusticated ground floor: channelled courses proud of the wall between the openings
    let lines = Mat { layer: 2, ..st.base_mat };
    for (i, (f, len)) in main.walls().iter().enumerate() {
        slab(k, f, [-0.06, len + 0.06], [0.0, 0.55], [0.0, 0.1], &lines);
        if i == 0 || !st.lite {
            for u in [0.0, len - 0.7] {
                let mut y = 0.6;
                while y < main.top() - 0.8 {
                    slab(k, f, [u + if u > 0.0 { 0.0 } else { -0.06 }, u + 0.7 + if u > 0.0 { 0.06 } else { 0.0 }], [y, y + 0.42], [0.0, 0.06], &st.sill);
                    y += 0.5;
                }
            }
        }
    }
    if main.roof == Roof::Flat {
        for (f, len) in main.walls().iter().take(1) {
            balustrade(k, &f.shift(0.0, 0.05), [0.0, *len], main.top() + 1.08, &st.sill);
        }
    }
    // centre block with the portico
    let half = if big { (c.w * 0.2).clamp(3.4, 8.0) } else { (c.w * 0.3).max(2.4) };
    if brk > 0.0 {
        let cm = Mass::new([-half - 0.8, half + 0.8], [zf, zf + brk], floors, fh, Roof::None).faces([Fa::Front, Fa::Blind, Fa::Skip, Fa::Blind]);
        mass(k, &upper, s, &cm, r);
        let f = Fr::new(Vec3::new(cm.x[0], 0.0, zf), Vec3::X);
        let w = cm.w();
        if main.roof == Roof::Hip {
            cross_gable(k, &st, cm.x, zf, zf + brk, cm.top(), main.top(), rise / (span * 0.5), w * 0.5 * 0.42, None);
            tympanum(k, &f, [-0.2, w + 0.2], cm.top(), w * 0.5 * 0.42 + 0.1, 0.35, &st.wall_mat, &st.sill);
        } else {
            tympanum(k, &f, [-0.2, w + 0.2], cm.top() + 0.95, w * 0.5 * 0.4, 0.35, &st.wall_mat, &st.sill);
            cuboid(k, [cm.x[0], cm.x[1]], [cm.top(), cm.top() + 0.95], [zf, zf + brk + 0.3], &st.wall_mat);
            let q = w * 0.5 * 0.4;
            for sg in [-1.0f32, 1.0] {
                let e = cm.cx() + sg * (w * 0.5 + 0.2);
                let y = cm.top() + 0.95;
                roof_plane(k, Vec3::new(e, y + 0.1, zf - 0.3), Vec3::new(e, y + 0.1, zf + 3.0), Vec3::new(cm.cx(), y + q + 0.1, zf + 3.0), Vec3::new(cm.cx(), y + q + 0.1, zf - 0.3), 0.12, &Mat::new(M_METAL, [0.42, 0.46, 0.46]), &st.sill, &st.sill);
            }
            k.tri_uv([Vec3::new(cm.x[0] - 0.2, cm.top() + 0.95, zf + 2.95), Vec3::new(cm.x[1] + 0.2, cm.top() + 0.95, zf + 2.95), Vec3::new(cm.cx(), cm.top() + 0.95 + q, zf + 2.95)], [[0.0, 0.0], [w, 0.0], [w * 0.5, q]], Vec3::Z, &st.wall_mat);
        }
    }
    let ph = if floors >= 2 && !hall { (fh * 2.0 - 0.8).min(c.body - 1.0) } else { fh - 0.25 };
    portico(k, &st, s, zf, half, deep - 0.3, ph, if half > 5.0 { 6 } else { 4 }, !hall || floors < 2);
    if court {
        // the council chamber or reading room: one tall room with great arched windows
        let hw = c.w * 0.27;
        let hh = c.body * 0.86;
        let mut cs = st.clone();
        cs.bands = false;
        cs.arch = 1.0;
        cs.bay = 4.4;
        cs.win_w = 2.0;
        cs.win_h = hh - 2.6;
        cs.sill_h = 1.3;
        cs.quoins = false;
        let m = Mass::new([-hw, hw], [zb, z1], 1, hh, Roof::Hip).faces([Fa::Skip, Fa::Win, Fa::Win, Fa::Win]).rise((hw * 0.5).min(4.0));
        let mut m2 = m.clone();
        m2.roof = Roof::None;
        mass(k, &cs, s, &m2, r);
        let mut rm = m;
        rm.z[0] -= hw;
        roof(k, &cs, s, &rm, r);
        // low service ranges along the sides of the courts
        let sw = c.w * 0.5 - hw - 4.0;
        if sw > 3.5 {
            let mut ws = st.clone();
            ws.lite = true;
            for x in [[x0, x0 + sw], [x1 - sw, x1]] {
                let m = Mass::new(x, [zb, z1 - 1.0], 1, fh, Roof::Flat).faces([Fa::Skip, Fa::Win, Fa::Win, Fa::Win]).parapet(0.6);
                mass(k, &ws, s, &m, r);
            }
        }
    }
    if hall {
        let tw = (c.w * 0.17).clamp(3.0, 6.2);
        let zc = (zf + brk + main.d() * 0.32).max(zf + tw * 0.5 + 0.2);
        let peak = main.top() + rise;
        let th = s.p("tower_height_m", 30.0).clamp(peak + tw * 1.4, (peak + tw * 2.6).max(peak + 5.0));
        clock_stage(k, &st, Vec3::new(0.0, 0.0, zc), tw, main.top() - 0.5, th, if st.age == Age::Modern { 0 } else { r.pick(&[0u8, 1, 0]) }, true);
    } else if c.w > 26.0 && main.roof == Roof::Flat {
        // a glazed lantern or dome over the main room
        let rr = (c.w.min(main.d()) * 0.2).min(8.0);
        let p = Vec3::new(0.0, 0.0, main.cz());
        lathe(k, p, &[(rr * 1.1, main.top()), (rr * 1.1, main.top() + rr * 0.3), (rr, main.top() + rr * 0.32), (rr, main.top() + rr * 0.75)], 20, 0.0, false, true, &st.sill);
        lathe(k, p, &dome_prof(rr, main.top() + rr * 0.75, rr * 0.8, false, 7), 20, 0.0, true, false, &Mat::new(M_METAL, [0.38, 0.52, 0.46]));
        lathe(k, p, &[(rr * 0.16, main.top() + rr * 1.5), (rr * 0.16, main.top() + rr * 1.8), (0.0, main.top() + rr * 1.98)], 8, 0.0, false, false, &st.sill);
    }
    let _ = (x0, x1);
}

/// Schools, hospitals, clinics, police stations and libraries since 1950: long window bands, a stair tower,
/// an entrance block with a canopy, wings round planted courts.
fn civic_modern(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.shutter = None;
    st.quoins = false;
    st.surround = Trim::None;
    st.frame = Mat::new(M_METAL, [0.24, 0.25, 0.27]);
    if st.wall == WallKind::Siding || st.wall == WallKind::Curtain {
        st.wall = WallKind::Brick;
        st.wall_mat = Mat::new(M_BRICK, [0.6, 0.42, 0.33]);
        st.reveal = 0.17;
    }
    let (fh, floors) = (c.fh, c.floors);
    let hospital = c.is(&["hospital"]);
    let small = c.w * c.d < 700.0;
    st.lite = !small;
    let conc = Mat::new(M_CONCRETE, [0.86, 0.85, 0.82]);
    // three ways to dress it: window bands with sun shades, tall slots between fins, or plain walls with
    // a few scattered lights (museums)
    let dress = if c.is(&["museum"]) { 2 } else if hospital || c.is(&["school", "clinic"]) { s.seed % 2 } else { s.seed / 3 % 3 };
    let dignified = c.is(&["museum", "library", "courthouse"]);
    if dignified || s.seed % 3 == 1 {
        st.accent = Mat::new(M_METAL, r.pick(&[[0.3, 0.31, 0.33], [0.42, 0.34, 0.24], [0.62, 0.63, 0.65]]));
    }
    let banded = |k: &mut Kb, f: &Fr, len: f32, y0: f32, n: u32, skip: Option<(f32, f32)>| {
        let (cs, bw) = bays(len, if small { 4.2 } else { (len / 8.0).clamp(5.5, 9.0) }, false);
        let mut ops = vec![];
        for fl in 0..n {
            for (q, u) in cs.iter().enumerate() {
                if skip.is_some_and(|(a, b)| u + bw * 0.5 > a && u - bw * 0.5 < b) {
                    continue;
                }
                let y = y0 + fl as f32 * fh;
                match dress {
                    0 => ops.push(Op { hood: 9, ..Op::new(K::Strip, *u, bw - 0.9, y + 0.9, (fh - 1.6).min(2.1)) }),
                    1 => {
                        for e in [-0.25f32, 0.25] {
                            ops.push(Op { hood: 9, ..Op::new(K::Strip, u + e * bw, bw * 0.5 - 0.75, y + 0.35, fh - 0.85) });
                        }
                    }
                    _ => {
                        if (q * 5 + fl as usize * 3 + s.seed as usize) % 4 == 0 {
                            let w = if q % 2 == 0 { bw * 0.62 } else { 1.3 };
                            ops.push(Op { hood: 9, ..Op::new(K::Strip, *u, w, y + 0.5, fh - 1.1) });
                        }
                    }
                }
            }
        }
        if let Some((a, b)) = skip {
            ops.push(Op { hood: 9, ..Op::new(K::Void(0.05), (a + b) * 0.5, b - a, y0, n as f32 * fh - 0.02) });
        }
        wall(k, &st, f, len, y0, y0 + n as f32 * fh, &ops, &st.wall_mat);
        if dress == 1 {
            // fins from ground to parapet
            for u in &cs {
                for e in [-0.5f32, 0.0] {
                    let x = u + e * bw;
                    if x > 0.3 && !skip.is_some_and(|(a, b)| x > a - 0.4 && x < b + 0.4) {
                        bar(k, f, [x - 0.13, x + 0.13], [y0, y0 + n as f32 * fh], [0.0, 0.32], &conc);
                    }
                }
            }
            return;
        }
        if dress == 2 {
            // reveals framed in metal, and shadow lines between great panels
            for o in ops.iter().filter(|o| o.kind == K::Strip) {
                frame(k, f, [o.u0 - 0.12, o.u1 + 0.12], [o.y0 - 0.12, o.y1 + 0.12], 0.12, [0.0, 0.22], &st.accent);
            }
            for fl in 0..n {
                slab(k, f, [0.0, len], [y0 + (fl + 1) as f32 * fh - 0.1, y0 + (fl + 1) as f32 * fh - 0.04], [0.0, 0.03], &conc);
            }
            return;
        }
        for o in ops.iter().filter(|o| o.kind == K::Strip) {
            slab(k, f, [o.u0 - 0.1, o.u1 + 0.1], [o.y1 + 0.02, o.y1 + 0.12], [0.0, 0.5], &conc);
            slab(k, f, [o.u0 - 0.1, o.u1 + 0.1], [o.y0 - 0.12, o.y0], [0.0, 0.1], &conc);
        }
    };
    // plan: a bar on the street, wings behind, a hall between them
    let bar_d = if small { c.d } else { (c.d * 0.24).clamp(11.0, 18.0) };
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let zf = z0 + if small { 0.6 } else { 1.5 };
    let zb = if small { z1 } else { zf + bar_d };
    let ww = (c.w * 0.3).clamp(8.0, 18.0);
    let mut roofs: Vec<Mass> = vec![];
    let up = if hospital { floors.min(2) } else { floors };
    let u0 = c.w * 0.5;
    let ew = (c.w * 0.26).clamp(4.2, 13.0);
    let front = walls_of(x0, x1, zf, zb);
    for (i, (f, len)) in front.iter().enumerate() {
        banded(k, f, *len, 0.0, up, if i == 0 { Some((u0 - ew * 0.5, u0 + ew * 0.5)) } else { None });
    }
    roofs.push(Mass::new(c.x, [zf, zb], up, fh, Roof::Flat).parapet(0.6));
    if !small {
        for (x, inner) in [([x0, x0 + ww], 1usize), ([x1 - ww, x1], 3)] {
            let wz = [zb, z1 - if inner == 1 { 0.0 } else { c.d * 0.12 }];
            for (i, (f, len)) in walls_of(x[0], x[1], wz[0], wz[1]).iter().enumerate() {
                if i > 0 {
                    banded(k, f, *len, 0.0, up, None);
                }
            }
            roofs.push(Mass::new(x, wz, up, fh, Roof::Flat).parapet(0.6));
        }
        // the hall: taller, high windows, plain walls
        let hx = [x0 + ww + 3.0, x1 - ww - 3.0];
        if hx[1] - hx[0] > 7.0 && z1 - zb > 16.0 && !hospital {
            let hz = [zb, zb + (z1 - zb) * 0.55];
            let hh = (up as f32 * fh + 1.6).max(7.0).min(up as f32 * fh + 3.2);
            for (i, (f, len)) in walls_of(hx[0], hx[1], hz[0], hz[1]).iter().enumerate() {
                let (cs, bw) = bays(*len, 5.0, false);
                let ops: Vec<Op> = if i == 0 { vec![] } else { cs.iter().map(|u| Op { hood: 9, ..Op::new(K::Strip, *u, bw - 0.8, hh - 2.6, 1.7) }).collect() };
                wall(k, &st, f, *len, 0.0, hh, &ops, &st.base_mat);
            }
            let mut m = Mass::new(hx, hz, 1, hh, Roof::Flat).parapet(0.4);
            m.fh = hh;
            roofs.push(m);
        }
        // planting in the courts
        let green = Mat::new(M_HEDGE, [0.22, 0.35, 0.14]);
        for q in 0..2 {
            let z = z1 - 4.0 - q as f32 * 5.0;
            if hx[1] - hx[0] > 7.0 && z > zb + (z1 - zb) * 0.6 {
                k.hedge(&[Vec3::new(hx[0] + 0.4, 0.05, z), Vec3::new(hx[1] - 0.4, 0.05, z)], 0.7, 0.75, 0.05, 0.15, &green, r);
            }
        }
    }
    // hospital: a slab of wards on the podium
    if hospital && floors > 2 {
        let tz = [zf + 2.0, (zb + (z1 - zb) * 0.35).min(zf + 34.0)];
        let tx = [x0 + c.w * 0.1, x1 - c.w * 0.1];
        let nf = floors - 2;
        for (f, len) in walls_of(tx[0], tx[1], tz[0], tz[1]) {
            banded(k, &f, len, 2.0 * fh, nf, None);
        }
        let mut m = Mass::new(tx, tz, nf, fh, Roof::Flat).up(2.0 * fh).parapet(0.8);
        roof(k, &st, s, &m, r);
        let y = m.top();
        roof_plant(k, &st, [tx[0], tx[0] + (tx[1] - tx[0]) * 0.4], tz, y + 0.02, floors, r);
        // helipad deck
        let (px, pz) = (tx[1] - 11.0, (tz[0] + tz[1]) * 0.5);
        lathe(k, Vec3::new(px, 0.0, pz), &[(3.0, y), (3.0, y + 2.2), (9.0, y + 2.4), (9.0, y + 2.7)], 20, 0.0, false, true, &Mat::new(M_CONCRETE, [0.5, 0.5, 0.5]));
        let wm = Mat::new(M_PAINT, [0.95, 0.95, 0.93]);
        ring(k, Vec3::new(px, y + 2.7, pz), Vec3::X, -Vec3::Z, Vec3::Y, 7.2, 0.4, 0.012, 24, &wm);
        for (a, b) in [([-1.8, -1.2], [-2.0, 2.0]), ([1.2, 1.8], [-2.0, 2.0]), ([-1.2, 1.2], [-0.3, 0.3])] {
            cuboid(k, [px + a[0], px + a[1]], [y + 2.69, y + 2.715], [pz + b[0], pz + b[1]], &wm);
        }
        // red cross sign on the slab
        let f = Fr::new(Vec3::new(tx[0], 0.0, tz[0]), Vec3::X);
        let red = Mat::new(M_PAINT, [0.75, 0.08, 0.08]);
        slab(k, &f, [2.4, 3.3], [y - 3.2, y - 0.5], [0.0, 0.15], &red);
        slab(k, &f, [1.5, 4.2], [y - 2.3, y - 1.4], [0.0, 0.16], &red);
        m.y0 = 0.0;
    }
    for m in &roofs {
        roof(k, &st, s, m, r);
    }
    roof_plant(k, &st, c.x, [zf, zb], up as f32 * fh + 0.02, if hospital { 1 } else { up }, r);
    // the entrance block: glazed full height, standing a little forward, with canopy and sign
    let h = up as f32 * fh + 0.9;
    let g = Fr::new(Vec3::new(x0, 0.0, z0 + if small { 0.0 } else { 0.5 }), Vec3::X);
    let back = zf - (z0 + if small { 0.0 } else { 0.5 }) + 0.3;
    let e = [u0 - ew * 0.5, u0 + ew * 0.5];
    let pier = 0.55;
    for u in [[e[0] - pier, e[0]], [e[1], e[1] + pier]] {
        cuboid_on(k, &g, u, [-s.plinth.max(0.3), h + 0.4], [-back, 0.0], &st.base_mat);
    }
    cuboid_on(k, &g, e, [h - 0.4, h + 0.4], [-back, -0.02], &st.accent);
    let gf = g.shift(e[0], -0.25);
    let dw = (ew * 0.6).min(4.0);
    let mut gs = st.clone();
    gs.reveal = 0.08;
    wall(k, &gs, &gf, ew, 0.0, 3.0f32.min(fh - 0.2), &[Op { hood: 9, ..Op::new(K::GlassDoor, ew * 0.5, dw, 0.0, 2.6) }], &conc);
    curtain(k, &st, &gf, ew, 3.0f32.min(fh - 0.2), 1.max(up - 1).max(1), (h - 0.4 - 3.0f32.min(fh - 0.2)) / 1.max(up - 1) as f32, 1.6, 0.0, &st.accent);
    canopy(k, &g, [u0 - ew * 0.5 - 0.9, u0 + ew * 0.5 + 0.9], 2.85, if small { 1.3 } else { 1.5 }, 0.26, if small { 0 } else { 3 }, &conc);
    sign_band(k, &st, &g.shift(0.0, 0.02), [u0 - ew * 0.4, u0 + ew * 0.4], [h - 0.32, h + 0.32], 0.05, r);
    if c.is(&["police_station"]) {
        // blue lamp and an antenna mast
        lathe(k, Vec3::new(x1 - 2.0, 0.0, zf + 2.5), &[(0.12, h - 1.0), (0.05, h + 9.0)], 6, 0.0, true, true, &Mat::new(M_METAL, [0.7, 0.71, 0.72]));
        lathe(k, g.at(e[1] + 0.3, 0.0, 0.25), &[(0.05, 2.9), (0.2, 3.0), (0.24, 3.45), (0.05, 3.6)], 8, 0.0, false, false, &Mat::new(M_PAINT, [0.12, 0.25, 0.7]));
    }
    entrance(k, &st, s, z0 + if small { 0.0 } else { 0.5 });
}

/// Water and sewage works: a tall brick or concrete process hall with high windows, a gabled roof with a ventilator, a
/// low office range on the street and round tanks behind.
fn works(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.shutter = None;
    st.lite = true;
    let old = !matches!(st.age, Age::Modern | Age::Future);
    if old {
        // the waterworks of the steam age were built like chapels: round heads, banded brick
        st.arch = 1.0;
        st.surround = Trim::Key;
        st.bands = true;
    } else {
        st.quoins = false;
        st.surround = Trim::None;
    }
    let f = c.front();
    let h = c.body;
    let m = Mass::new(c.x, c.z, 1, h, if old { Roof::Hip } else { Roof::Flat }).parapet(0.9).rise((c.d * 0.12).clamp(2.0, 4.5));
    for (i, (g, len)) in m.walls().iter().enumerate() {
        let (cs, bw) = bays(*len, if old { 4.4 } else { 6.6 }, true);
        let (y, wh) = if old { (1.3, h - 2.6) } else { (h * 0.52, h * 0.3) };
        let ww = if old { 1.7 } else { bw - 1.2 };
        let door = c.w * 0.5;
        let mut ops: Vec<Op> = cs.iter().filter(|u| i != 0 || (**u - door).abs() > ww * 0.5 + 2.4).map(|u| if old { Op::new(K::Win, *u, ww, y, wh).arched(1.0, false) } else { Op { hood: 9, ..Op::new(K::Strip, *u, ww, y, wh) } }).collect();
        if i == 0 {
            ops.push(Op { hood: 9, ..Op::new(if old { K::Door } else { K::GlassDoor }, door, 2.0, 0.0, 2.6) });
        }
        wall(k, &st, g, *len, 0.0, h, &ops, &st.wall_mat);
        // piers between the bays carry the crane rails inside
        for j in 0..=cs.len() {
            let u = (j as f32 * bw).clamp(0.3, len - 0.3);
            if i != 0 || (u - door).abs() > 1.4 {
                bar(k, g, [u - 0.3, u + 0.3], [0.0, h - 0.25], [0.0, 0.2], &st.wall_mat);
            }
        }
        slab(k, g, [0.0, *len], [h - 0.35, h], [0.0, 0.26], &st.sill);
    }
    roof(k, &st, s, &m, r);
    let top = m.top();
    if old {
        // a ventilator along the ridge
        let zc = m.cz();
        cuboid(k, [-c.w * 0.2, c.w * 0.2], [top + 1.2, top + (c.d * 0.12).clamp(2.0, 4.5) + 1.1], [zc - 0.9, zc + 0.9], &st.trim);
    } else {
        roof_plant(k, &st, [c.x[0] + 2.0, c.x[0] + c.w * 0.45], c.z, top + 0.02, 3, r);
    }
    // the porch with the name over it
    let conc = Mat::new(M_CONCRETE, [0.84, 0.83, 0.8]);
    let u0 = c.w * 0.5;
    canopy(k, &f, [u0 - 2.2, u0 + 2.2], 2.95, 1.4, 0.24, 0, &conc);
    let sw = 6.0f32.min(c.w * 0.3);
    sign_band(k, &st, &f, [u0 - sw, u0 + sw], [3.3, 4.2f32.min(h - 0.6)], 0.24, r);
}

/// A prison: a gatehouse with towers in front of long wings with rows of small barred windows.
fn prison(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.shutter = None;
    st.lite = true;
    st.surround = Trim::Sill;
    st.win_w = 0.8;
    let old = !matches!(st.age, Age::Modern | Age::Future);
    let f = c.front();
    let m = Mass::new(c.x, c.z, c.floors, c.fh, if old { Roof::Hip } else { Roof::Flat }).parapet(1.0).rise((c.d * 0.1).clamp(1.8, 4.0));
    let u0 = c.w * 0.5;
    let steel = Mat::new(M_METAL, [0.2, 0.21, 0.22]);
    for (i, (g, len)) in m.walls().iter().enumerate() {
        let (cs, _) = bays(*len, 2.6, true);
        let mut ops = vec![];
        for fl in 0..c.floors {
            let y = fl as f32 * c.fh + c.fh * 0.52;
            for u in &cs {
                if i == 0 && (u - u0).abs() < 7.0 {
                    continue;
                }
                ops.push(Op::new(K::Win, *u, 0.8, y, 0.9).arched(if old { 0.6 } else { 0.0 }, false));
            }
        }
        if i == 0 {
            ops.push(Op { hood: 9, ..Op::new(K::Door, u0, 1.8, 0.0, 2.5) });
        }
        wall(k, &st, g, *len, 0.0, c.body, &ops, &st.wall_mat);
        for o in ops.iter().filter(|o| o.kind == K::Win) {
            for b in 0..5 {
                let u = o.u0 + (o.u1 - o.u0) * (b as f32 + 0.5) / 5.0;
                bar(k, g, [u - 0.012, u + 0.012], [o.y0 - 0.05, o.y1 + 0.05], [0.02, 0.045], &steel);
            }
        }
        for fl in 1..=c.floors {
            slab(k, g, [0.0, *len], [fl as f32 * c.fh - 0.22, fl as f32 * c.fh], [0.0, 0.1], &st.sill);
        }
    }
    roof(k, &st, s, &m, r);
    // the gatehouse: two square towers either side of the door
    let th = c.body + if old { 3.2 } else { 1.6 };
    for x in [u0 - 6.4, u0 + 3.2] {
        cuboid_on(k, &f, [x, x + 3.2], [-s.plinth.max(0.3), th], [-2.0, 0.9], &st.base_mat);
        cuboid_on(k, &f, [x - 0.15, x + 3.35], [th, th + 0.35], [-2.15, 1.05], &st.sill);
        for y in [c.body * 0.35, c.body * 0.75] {
            glass(k, &f, [x + 1.35, x + 1.85], [y, y + 1.4], 0.915, st.glass_tint, true);
            frame(k, &f, [x + 1.3, x + 1.9], [y - 0.05, y + 1.45], 0.08, [0.9, 0.96], &st.sill);
        }
        if old {
            crenels(k, c.x[0] + x, c.x[0] + x + 3.2, c.z[0] - 0.9, c.z[0] + 2.0, th + 0.35, &st.base_mat);
        }
    }
    sign_band(k, &st, &f, [u0 - 3.0, u0 + 3.0], [3.0, 3.75], 0.12, r);
}

/// A fire station: engine bays with great doors, a hose tower, a watch room, a mess floor above.
fn fire_station(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.shutter = None;
    economy(&mut st, 2.0 * (c.w + c.d), c.floors, 110.0);
    let f = c.front();
    let red = Mat::new(M_PAINT, [0.62, 0.1, 0.08]);
    let bh = 4.3f32.min(c.fh - 0.3).max(3.4);
    let zb = c.z[0] + c.d * 0.62;
    let m = Mass::new(c.x, [c.z[0], zb], c.floors, c.fh, Roof::Flat).faces([Fa::Skip, Fa::Win, Fa::Win, Fa::Win]).parapet(0.9);
    mass(k, &st, s, &m, r);
    let u0 = c.w * 0.5;
    let mut ops = vec![Op::new(K::GlassDoor, u0, 1.8, 0.0, 2.4)];
    let mut ds = st.clone();
    ds.trim = red;
    ds.surround = Trim::None;
    for sd in [-1.0f32, 1.0] {
        let room = u0 - 1.6;
        let n = (room / 4.9).floor().max(1.0) as usize;
        let bw = room / n as f32;
        for i in 0..n {
            ops.push(garage_op(&st, u0 + sd * (1.4 + (i as f32 + 0.5) * bw), (bw - 0.8).min(4.0), 0.02, bh - 0.3));
        }
    }
    for fl in 1..c.floors {
        let (cs, bw) = bays(c.w, 3.4, true);
        for u in cs {
            ops.push(Op::new(K::Win, u, (bw - 1.0).min(2.0), fl as f32 * c.fh + 0.9, 1.6));
        }
    }
    wall(k, &ds, &f, c.w, 0.0, c.body, &ops, &st.wall_mat);
    let conc = Mat::new(M_CONCRETE, [0.84, 0.83, 0.8]);
    canopy(k, &f, [0.4, c.w - 0.4], bh + 0.05, 1.0, 0.3, 0, &conc);
    sign_band(k, &st, &f, [u0 - 4.0f32.min(c.w * 0.3), u0 + 4.0f32.min(c.w * 0.3)], [c.body + 0.05, c.body + 0.85], 0.1, r);
    // garage tail and the hose tower
    let tail = Mass::new([c.x[0], c.x[1] - c.w * 0.3], [zb, c.z[1]], 1, c.fh, Roof::Flat).faces([Fa::Skip, Fa::Win, Fa::Win, Fa::Win]).parapet(0.5);
    mass(k, &st, s, &tail, r);
    let tw = 3.2f32;
    let th = s.p("hose_tower_m", 15.0).max(c.body + 4.0);
    let mut ts = st.clone();
    ts.bay = tw;
    ts.win_w = 0.7;
    let p = [c.x[1] - tw - 0.3, c.x[1] - 0.3];
    let q = [zb + 0.02, zb + tw];
    for (g, len) in walls_of(p[0], p[1], q[0], q[1]) {
        let ops = [Op::new(K::Louvre, len * 0.5, 1.6, th - 2.3, 1.7), Op::new(K::Strip, len * 0.5, 0.5, 3.0, th - 6.5)];
        wall(k, &ts, &g, len, 0.0, th, &ops, &st.wall_mat);
        slab(k, &g, [-0.12, len + 0.12], [th - 0.3, th], [0.0, 0.14], &conc);
    }
    cuboid(k, [p[0] - 0.1, p[1] + 0.1], [th, th + 0.12], [q[0] - 0.1, q[1] + 0.1], &conc);
    roof_plant(k, &st, c.x, m.z, c.body + 0.02, 1, r);
    let mut es = st.clone();
    es.door_drop = st.door_drop.min(1.2);
    entrance(k, &es, s, c.z[0]);
}

/// A college: ranges round a grass quadrangle with a cloister, a gate tower and corner turrets.
fn quad_college(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    if c.is(&["monastery"]) {
        st.sash = Sash::Lancet;
    }
    st.shutter = None;
    st.quoins = false;
    let abbey = c.is(&["monastery"]);
    st.arch = if abbey { 1.0 } else { 0.0 };
    st.pointed = abbey;
    let wd = (c.w.min(c.d) * 0.19).clamp(6.0, 12.0);
    let floors = if abbey { 1 } else { 2 };
    let fh = if abbey { c.body.max(4.2) } else { (c.body).max(3.8) };
    economy(&mut st, 4.0 * (c.w + c.d), floors, 170.0);
    st.lite = true;
    let top = floors as f32 * fh;
    let (x, z) = (c.x, c.z);
    let outer = Mass::new(x, z, floors, fh, Roof::None).faces([Fa::Win; 4]);
    let tw = if abbey { 0.0 } else { (c.w * 0.11).clamp(6.0, 8.5) };
    // outer walls, the front broken for the gate
    for (i, (f, len)) in outer.walls().iter().enumerate() {
        let fa = if i == 0 && abbey { Fa::Front } else { Fa::Win };
        let mut ops = face_ops(&st, s, &outer, f, *len, fa, r);
        if i == 0 && !abbey {
            ops.retain(|o| (o.c() - len * 0.5).abs() > tw * 0.5 + 1.0);
        }
        wall(k, &st, f, *len, 0.0, top, &ops, &st.wall_mat);
        slab(k, f, [-0.05, len + 0.05], [top - 0.3, top - 0.1], [0.0, 0.1], &st.sill);
        let n = (len / 9.0).round() as usize;
        for j in 0..=n {
            let u = (j as f32 * len / n as f32).clamp(0.4, len - 0.4);
            if i != 0 || (u - len * 0.5).abs() > tw * 0.5 + 0.8 {
                buttress(k, &st, f, u, 0.6, 0.6, top * 0.85);
            }
        }
    }
    // court walls: arcaded cloister below, windows above
    let (ix, iz) = ([x[0] + wd, x[1] - wd], [z[0] + wd, z[1] - wd]);
    let inner = [
        (Fr::new(Vec3::new(ix[1], 0.0, iz[0]), -Vec3::X), ix[1] - ix[0]),
        (Fr::new(Vec3::new(ix[1], 0.0, iz[1]), -Vec3::Z), iz[1] - iz[0]),
        (Fr::new(Vec3::new(ix[0], 0.0, iz[1]), Vec3::X), ix[1] - ix[0]),
        (Fr::new(Vec3::new(ix[0], 0.0, iz[0]), Vec3::Z), iz[1] - iz[0]),
    ];
    for (f, len) in &inner {
        let (cs, bw) = bays(*len, 4.4, false);
        let ah = (fh - 0.7).min(3.4);
        let mut ops: Vec<Op> = cs.iter().map(|u| Op { hood: 9, ..Op::new(K::Void(2.2), *u, bw - 0.9, 0.06, ah) }.arched(1.0, st.pointed)).collect();
        if floors > 1 {
            ops.extend(cs.iter().map(|u| Op::new(K::Win, *u, st.win_w.min(bw - 1.0), fh + 0.9, (fh - 1.6).min(1.8))));
        }
        wall(k, &st, f, *len, 0.0, top, &ops, &st.wall_mat);
        let g = f.shift(0.0, -2.2);
        for u in &cs {
            panel(k, &g, [u - bw * 0.5, u + bw * 0.5], [0.0, ah], 0.0, &st.wall_mat);
        }
    }
    ring_roof(k, &st, x, z, wd, top, wd * 0.5 * pitch_of(&st).min(0.9), 0.5);
    // the lawn with cross paths
    let lawn = Mat::new(M_GRASS, [0.3, 0.5, 0.22]);
    let (cx, cz) = (0.0, (iz[0] + iz[1]) * 0.5);
    for a in [[ix[0] + 1.5, cx - 1.0], [cx + 1.0, ix[1] - 1.5]] {
        for b in [[iz[0] + 1.5, cz - 1.0], [cz + 1.0, iz[1] - 1.5]] {
            if a[1] > a[0] && b[1] > b[0] {
                cuboid(k, a, [0.0, 0.14], b, &lawn);
            }
        }
    }
    lathe(k, Vec3::new(cx, 0.0, cz), &[(1.4, 0.05), (1.4, 0.6), (1.15, 0.6), (1.15, 0.45)], 12, 0.0, false, true, &st.sill);
    if abbey {
        // the abbey church takes the north side of the cloister
        let hz = [z[1] - wd * 1.25, z[1]];
        let ch = top * 1.75;
        let mut cs = st.clone();
        cs.win_h = ch * 0.55;
        cs.win_w = 1.5;
        cs.sill_h = ch * 0.28;
        cs.bay = 5.0;
        cs.sash = Sash::Lancet;
        let m = Mass::new(x, hz, 1, ch, Roof::Gable).faces([Fa::Win; 4]).ridge_x(true).rise(wd * 0.6);
        mass(k, &cs, s, &m, r);
        clock_stage(k, &cs, Vec3::new(x[1] - wd * 1.6, 0.0, m.cz()), wd * 0.62, ch, ch * 1.75 + wd * 0.4, 1, false);
        entrance(k, &st, s, z[0]);
    } else {
        let th = (top * 1.9).max(13.0);
        let g = Fr::new(Vec3::new(-tw * 0.5, 0.0, z[0]), Vec3::X);
        for (i, (f, len)) in walls_of(-tw * 0.5, tw * 0.5, z[0] - 0.5, z[0] + tw).iter().enumerate() {
            let mut ops = vec![];
            if i == 0 {
                ops.push(Op::new(K::Door, len * 0.5, 2.8, 0.0, 4.4f32.min(fh * 1.2)).arched(0.9, true));
            }
            for q in 1..3 {
                let y = top * 0.62 + q as f32 * (th - top * 0.62 - 1.5) / 3.0;
                ops.push(Op::new(K::Win, len * 0.5, 1.7, y, 1.9).arched(0.8, true));
            }
            wall(k, &st, f, *len, 0.0, th, &ops, &st.wall_mat);
        }
        clock_stage(k, &st, Vec3::new(0.0, 0.0, z[0] - 0.5 + (tw + 0.5) * 0.5), tw + 0.3, th, th + tw * 1.05, 3, true);
        let _ = g;
        entrance(k, &st, s, z[0] - 0.5);
    }
}

/// A free-standing clock or bell tower.
fn bell_tower(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    classical(&mut st);
    let w = c.w.min(c.d);
    let h = c.body;
    let ancient = s.era == "ancient";
    let y1 = h - w * 0.3;
    // three stages stepping in
    let mut y = 0.0;
    for (i, (f0, share)) in [(1.0f32, 0.3f32), (0.9, 0.3)].into_iter().enumerate() {
        let ht = h * share;
        let hw = w * 0.5 * f0;
        for (q, (f, len)) in walls_of(-hw, hw, -hw, hw).iter().enumerate() {
            let mut ops = vec![];
            if i == 0 && q == 0 {
                ops.push(Op::new(K::Door, len * 0.5, 1.5, 0.0, 3.0).arched(1.0, false));
            } else {
                ops.push(Op::new(K::Win, len * 0.5, (len * 0.18).max(0.8), y + ht * 0.45, (ht * 0.3).min(3.5)).arched(1.0, false));
            }
            wall(k, &st, f, *len, y, y + ht, &ops, &st.wall_mat);
            for u in [[0.0, len * 0.14], [len * 0.86, *len]] {
                bar(k, f, u, [y, y + ht], [0.0, 0.12], &st.sill);
            }
            slab(k, f, [-0.15, len + 0.15], [y + ht - 0.5, y + ht], [0.0, 0.25], &st.sill);
        }
        cuboid(k, [-hw - 0.15, hw + 0.15], [y + ht, y + ht + 0.1], [-hw - 0.15, hw + 0.15], &st.sill);
        y += ht;
    }
    if ancient {
        // the lighthouse: a round lantern stage with its fire
        let rr = w * 0.3;
        lathe(k, Vec3::ZERO, &[(rr, y), (rr * 0.9, h * 0.86), (rr * 1.15, h * 0.87), (rr * 1.15, h * 0.885)], 16, 0.0, true, true, &st.wall_mat);
        for i in 0..8 {
            let a = i as f32 / 8.0 * TAU;
            column(k, Vec3::new(a.cos(), 0.0, a.sin()) * rr * 0.85, 0.3, h * 0.885, h * 0.95, 0, &st.sill);
        }
        lathe(k, Vec3::ZERO, &[(rr * 0.35, h * 0.885), (rr * 0.5, h * 0.91), (0.0, h * 0.945)], 10, 0.0, false, false, &Mat::new(M_PAINT, [0.95, 0.5, 0.12]));
        lathe(k, Vec3::ZERO, &[(0.0, h * 0.95), (rr * 1.1, h * 0.95), (rr * 1.1, h * 0.965), (0.0, h * 1.02)], 16, 0.0, false, false, &st.roof_mat);
    } else {
        clock_stage(k, &st, Vec3::ZERO, w * 0.8, y, y1.max(y + w), if r.chance(0.6) { 1 } else { 0 }, true);
    }
    entrance(k, &st, s, -w * 0.5);
}

// ---------------------------------------------------------------- churches

/// Parish church, chapel or cathedral: west tower(s), nave with aisles and clerestory, transept, chancel, buttresses.
fn church(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    let modern = st.age == Age::Modern || st.age == Age::Future;
    st.shutter = None;
    st.quoins = false;
    st.cornice = 0;
    st.bands = false;
    st.sash = if modern { Sash::Plain } else { Sash::Lancet };
    st.pointed = !matches!(st.age, Age::Classic);
    st.surround = if matches!(st.wall, WallKind::Brick) { Trim::Key } else { Trim::Lintel };
    if st.wall == WallKind::Siding { st.surround = Trim::Casing }
    let cathedral = s.form == "cathedral";
    st.lite = st.lite || cathedral;
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let tparam = s.p("tower_height_m", 18.0);
    let tower = tparam > 1.0;
    let aisles = c.w > 11.0 && (!modern || cathedral);
    let nw = if aisles { c.w * if cathedral { 0.44 } else { 0.54 } } else { c.w };
    let ts = if cathedral { c.w * 0.27 } else if tower { (nw * 0.62).clamp(3.2, 7.5) } else { 0.0 };
    let h = c.body;
    let ah = h * if cathedral { 0.42 } else { 0.5 };
    let zn = z0 + if cathedral { ts * 0.85 } else if tower { ts * 0.75 } else { 0.0 };
    let chancel = c.d > c.w * 1.6 && !cathedral;
    let zc = if chancel { z1 - c.d * 0.24 } else if cathedral { z1 - nw * 0.48 } else { z1 };
    let mut steep = st.clone();
    if steep.roof_mat.id == M_TILE || steep.roof_mat.id == M_SLATE || steep.roof_mat.id == M_THATCH {
        steep.roof_mat = Mat { layer: 0, ..steep.roof_mat };
    }
    steep.chimney = false;
    let rise = (nw * 0.5 * if modern { 1.0 } else { 1.25 }).min(h * 0.95);
    let n = ((zc - zn) / if cathedral { 7.5 } else { 4.2 }).round().max(2.0) as usize;
    let bw = (zc - zn) / n as f32;
    // nave side walls (clerestory above the aisles) and gables
    let nave = Mass::new([-nw * 0.5, nw * 0.5], [zn, zc], 1, h, Roof::Gable).rise(rise).ridge_x(false).faces([Fa::Blind; 4]);
    for (i, (f, len)) in nave.walls().iter().enumerate() {
        let mut ops = vec![];
        if i % 2 == 1 {
            for j in 0..n {
                let u = (j as f32 + 0.5) * bw;
                if aisles {
                    let y = ah + (h - ah) * 0.42;
                    ops.push(Op::new(K::Win, u, (bw * 0.42).min(if cathedral { 3.4 } else { 1.5 }), y, h - y - h * 0.06).arched(1.3, st.pointed));
                } else {
                    ops.push(Op::new(K::Win, u, (bw * 0.36).clamp(0.9, 1.9), h * 0.22, h * 0.6).arched(1.3, st.pointed));
                }
            }
        } else if i == 0 && !tower {
            ops.push(Op::new(K::Door, len * 0.5, 1.8, 0.0, 3.0f32.min(h * 0.55)).arched(1.0, st.pointed));
        } else if i == 2 && !chancel {
            ops.push(Op::new(K::Win, len * 0.5, (nw * 0.42).min(6.0), h * 0.3, h * 0.62).arched(1.2, st.pointed));
        }
        wall(k, &st, f, *len, 0.0, h, &ops, &st.wall_mat);
        slab(k, f, [0.0, *len], [h - 0.35, h - 0.1], [0.0, 0.14], &st.sill);
    }
    gable_roof(k, &steep, &nave, rise, r);
    // a round light in the west gable when there is no tower, and a bellcote
    if !tower {
        let f = nave.walls()[0].0;
        let p = f.at(nw * 0.5, h + rise * 0.28, 0.0);
        let rr = (nw * 0.12).min(0.9);
        disc(k, p + f.n * 0.03, f.t, Vec3::Y, f.n, rr, 16, &{
            let mut m = Mat::new(M_GLASS, [0.8, 0.8, 0.9]).layer(12);
            m.col = Vec3::new(0.6, 0.65, 0.8);
            m
        });
        ring(k, p, f.t, Vec3::Y, f.n, rr * 1.2, rr * 0.25, 0.12, 16, &st.sill);
        let (y, q) = (h + rise - 0.3, 0.75f32);
        let g = Fr::new(Vec3::new(-q, 0.0, zn - 0.1), Vec3::X);
        for u in [[0.0, 0.35], [2.0 * q - 0.35, 2.0 * q]] {
            cuboid_on(k, &g, u, [y, y + 1.7], [-0.6, 0.0], &st.wall_mat);
        }
        cuboid_on(k, &g, [-0.1, 2.0 * q + 0.1], [y + 1.7, y + 1.85], [-0.7, 0.1], &st.sill);
        square(k, Vec3::new(0.0, 0.0, zn + 0.2), &[(q + 0.12, y + 1.85), (0.0, y + 2.9)], false, &steep.roof_mat);
        lathe(k, Vec3::new(0.0, 0.0, zn + 0.2), &[(0.0, y + 0.55), (0.28, y + 0.6), (0.2, y + 1.0), (0.05, y + 1.2)], 10, 0.0, true, false, &Mat::new(M_METAL, [0.5, 0.4, 0.2]));
    }
    if aisles {
        let aw = (c.w - nw) * 0.5;
        for (side, x) in [(3usize, [x0, x0 + aw]), (1, [x1 - aw, x1])] {
            let m = Mass::new(x, [zn, zc], 1, ah, Roof::None);
            for (i, (f, len)) in m.walls().iter().enumerate() {
                if i % 2 == 1 && i != side {
                    continue;
                }
                let mut ops = vec![];
                if i == side {
                    for j in 0..n {
                        ops.push(Op::new(K::Win, (j as f32 + 0.5) * bw, (bw * 0.4).clamp(1.0, 3.4), ah * 0.26, ah * 0.6).arched(1.3, st.pointed));
                    }
                } else if i == 0 && cathedral {
                    // hidden behind the towers
                } else if aw > 2.2 {
                    ops.push(Op::new(K::Win, len * 0.5, 0.9, ah * 0.3, ah * 0.5).arched(1.3, st.pointed));
                }
                wall(k, &st, f, *len, 0.0, ah, &ops, &st.wall_mat);
            }
            let (f, len) = m.walls()[side];
            for j in 0..=n {
                buttress(k, &st, &f, (j as f32 * bw).clamp(0.4, len - 0.4), if cathedral { 1.5 } else { 0.65 }, if cathedral { 1.4 } else { 0.9 }, ah * 0.96);
                if cathedral && j > 0 && j < n {
                    // flying buttress up to the clerestory, a pinnacle on the pier
                    let p = f.at(j as f32 * bw, 0.0, 0.0);
                    let q = f.at(j as f32 * bw, h * 0.86, -aw);
                    k.beam(p + Vec3::Y * (ah + 2.0), q, f.t, 0.9, 0.7, &st.wall_mat);
                    square(k, p, &[(0.75, ah), (0.75, ah + 3.0), (0.0, ah + 6.5)], false, &st.sill);
                }
            }
            // lean-to roof against the nave
            let rs = (h - ah) * if cathedral { 0.3 } else { 0.36 };
            let th = 0.12;
            let e = 0.3;
            let (a, b) = (f.at(-0.1, ah - e * rs / aw + th, e), f.at(len + 0.1, ah - e * rs / aw + th, e));
            let (sf, fs) = eaves_mats(&steep);
            roof_plane(k, a, b, f.at(len + 0.1, ah + rs + th, -aw), f.at(-0.1, ah + rs + th, -aw), th, &steep.roof_mat, &sf, &fs);
            for (u, sg) in [(0.0, -1.0f32), (len, 1.0)] {
                k.tri_uv([f.at(u, ah, 0.0), f.at(u, ah, -aw), f.at(u, ah + rs, -aw)], [[0.0, ah], [aw, ah], [aw, ah + rs]], f.t * sg, &st.wall_mat);
            }
        }
    } else {
        for i in [1usize, 3] {
            let (f, _) = nave.walls()[i];
            if !modern {
                for j in 0..=n {
                    buttress(k, &st, &f, (j as f32 * bw).clamp(0.35, zc - zn - 0.35), 0.6, 0.8, h * 0.82);
                }
            }
        }
    }
    if chancel {
        // lower and narrower than the nave, a great east window
        let cw = nw * 0.76;
        let ch = h * 0.8;
        let cr = (cw * 0.5 * 1.25).min(rise * 0.85);
        let m = Mass::new([-cw * 0.5, cw * 0.5], [zc, z1], 1, ch, Roof::Gable).rise(cr).ridge_x(false).faces([Fa::Skip, Fa::Blind, Fa::Blind, Fa::Blind]);
        for (i, (f, len)) in m.walls().iter().enumerate() {
            let ops = match i {
                0 => continue,
                2 => vec![Op::new(K::Win, len * 0.5, cw * 0.42, ch * 0.3, ch * 0.66).arched(1.2, st.pointed)],
                _ => vec![Op::new(K::Win, len * 0.3, 0.9, ch * 0.28, ch * 0.55).arched(1.3, st.pointed), Op::new(K::Win, len * 0.72, 0.9, ch * 0.28, ch * 0.55).arched(1.3, st.pointed)],
            };
            wall(k, &st, f, *len, 0.0, ch, &ops, &st.wall_mat);
            if !modern && i != 2 {
                buttress(k, &st, f, if i == 1 { len - 0.4 } else { 0.4 }, 0.6, 0.8, ch * 0.85);
            }
        }
        gable_roof(k, &steep, &m, cr, r);
    }
    if cathedral {
        // transept across the crossing
        let tz = zn + (zc - zn) * 0.62;
        let tw = nw * 0.92;
        for (i, xx) in [(3usize, [x0, -nw * 0.5]), (1, [nw * 0.5, x1])] {
            let m = Mass::new(xx, [tz - tw * 0.5, tz + tw * 0.5], 1, h * 0.985, Roof::None);
            for (q, (f, len)) in m.walls().iter().enumerate() {
                if q % 2 == 1 && q != i {
                    continue;
                }
                let ops = if q == i { vec![Op::new(K::Win, len * 0.5, tw * 0.5, h * 0.3, h * 0.6).arched(1.1, true), Op::new(K::Door, len * 0.5, 3.0, 0.0, 5.0).arched(1.2, true)] } else { vec![] };
                wall(k, &st, f, *len, 0.0, m.top(), &ops, &st.wall_mat);
                if q == i {
                    buttress(k, &st, f, 1.0, 1.8, 1.4, h * 0.9);
                    buttress(k, &st, f, len - 1.0, 1.8, 1.4, h * 0.9);
                    gable_wall(k, &st, f, *len, m.top(), rise * 0.9, None, &st.wall_mat);
                }
            }
            let rm = Mass { x: if i == 3 { [xx[0], 0.0] } else { [0.0, xx[1]] }, roof: Roof::Gable, ..m.clone() }.ridge_x(true).faces([Fa::Skip; 4]);
            gable_roof(k, &steep, &rm, rise * 0.9, r);
        }
        // crossing flèche
        let y = h + rise;
        lathe(k, Vec3::new(0.0, 0.0, tz), &[(2.4, y - 3.0), (2.4, y + 5.0), (2.9, y + 5.2), (0.0, y + 26.0)], 8, PI / 8.0, false, false, &Mat::new(M_METAL, [0.33, 0.4, 0.39]));
        // apse
        lathe(k, Vec3::new(0.0, 0.0, zc - 0.5), &[(nw * 0.49, 0.0), (nw * 0.49, h)], 16, 0.0, false, false, &st.wall_mat);
        lathe(k, Vec3::new(0.0, 0.0, zc - 0.5), &[(nw * 0.52, h - 0.2), (0.0, h + rise * 0.8)], 16, 0.0, false, false, &steep.roof_mat);
        // west front: twin towers, a gabled middle with rose and triple portal
        let th = tparam.min(h * 2.4);
        let f = Fr::new(Vec3::new(x0, 0.0, z0), Vec3::X);
        for x in [x0 + ts * 0.5, x1 - ts * 0.5] {
            let hw = ts * 0.5;
            let ty = th * 0.62;
            for (q, (g, len)) in walls_of(x - hw, x + hw, z0, z0 + ts).iter().enumerate() {
                let mut ops = vec![Op::new(K::Win, len * 0.5, len * 0.3, h * 0.42, h * 0.34).arched(1.4, true)];
                if q == 0 {
                    ops.push(Op::new(K::Door, len * 0.5, 2.6, 0.0, 6.0).arched(1.3, true));
                }
                wall(k, &st, g, *len, 0.0, ty, &ops, &st.wall_mat);
                for y in [h * 0.35, h * 0.85] {
                    slab(k, g, [-0.2, len + 0.2], [y, y + 0.6], [0.0, 0.35], &st.sill);
                }
                if q != 2 {
                    buttress(k, &st, g, 1.0, 2.0, 1.6, ty * 0.92);
                    buttress(k, &st, g, len - 1.0, 2.0, 1.6, ty * 0.92);
                }
            }
            clock_stage(k, &st, Vec3::new(x, 0.0, z0 + hw), ts * 0.92, ty, ty + ts * 1.25, 2, false);
        }
        let (a, b) = (ts, c.w - ts);
        let mid = Fr::new(f.at(a, 0.0, -1.0), Vec3::X);
        let mw = b - a;
        wall(k, &st, &mid, mw, 0.0, h, &[Op::new(K::Door, mw * 0.5, (mw * 0.42).min(5.0), 0.0, h * 0.3).arched(1.3, true)], &st.wall_mat);
        for g in 1..4 {
            // receding orders of the great portal
            let o = Op::new(K::Door, mw * 0.5, (mw * 0.42).min(5.0) + g as f32 * 0.9, 0.0, h * 0.3 + g as f32 * 0.55).arched(1.3, true);
            archivolt(k, &mid, &o, 0.4, 0.2 + g as f32 * 0.25, &st.sill, 10);
            for u in [[o.u0 - 0.4, o.u0], [o.u1, o.u1 + 0.4]] {
                slab(k, &mid, u, [0.0, o.y1 - o.arch], [0.0, 0.2 + g as f32 * 0.25], &st.sill);
            }
        }
        gable_wall(k, &st, &mid, mw, h, rise * 0.8, None, &st.wall_mat);
        let p = mid.at(mw * 0.5, h * 0.66, 0.0);
        let rr = (mw * 0.36).min(h * 0.2);
        disc(k, p + mid.n * 0.05, mid.t, Vec3::Y, mid.n, rr, 28, &{
            let mut m = Mat::new(M_GLASS, [1.0; 3]).layer(60);
            m.col = Vec3::new(0.5, 0.55, 0.85);
            m
        });
        ring(k, p, mid.t, Vec3::Y, mid.n, rr * 1.15, rr * 0.16, 0.6, 28, &st.sill);
        ring(k, p, mid.t, Vec3::Y, mid.n, rr * 0.32, rr * 0.08, 0.35, 14, &st.sill);
        for i in 0..12 {
            let a = i as f32 / 12.0 * TAU;
            let d = mid.t * a.cos() + Vec3::Y * a.sin();
            k.beam(p + d * rr * 0.3 + mid.n * 0.15, p + d * rr + mid.n * 0.15, mid.n, rr * 0.05, 0.2, &st.sill);
        }
        entrance(k, &st, s, z0 + 1.0);
        return;
    }
    if tower {
        let zt = z0;
        let hw = ts * 0.5;
        let th = tparam.clamp(h + rise * 0.5, h * 2.6);
        let spire = if modern { r.chance(0.4) } else { r.chance(0.6) };
        let body = if spire { (th - ts * 1.7).max(h * 0.95 + ts * 1.1) } else { th.max(h + ts * 1.1) };
        let ty = body - ts * 1.1;
        for (q, (g, len)) in walls_of(-hw, hw, zt, zt + ts).iter().enumerate() {
            let mut ops = vec![];
            if q == 0 {
                ops.push(Op::new(K::Door, len * 0.5, 1.7, 0.0, 3.0f32.min(h * 0.5)).arched(1.2, st.pointed));
                if ty > 6.5 {
                    ops.push(Op::new(K::Win, len * 0.5, 1.4, 4.0, (ty - 5.0).clamp(1.5, 4.0)).arched(1.3, st.pointed));
                }
            } else if q != 2 && ty > 5.0 {
                ops.push(Op::new(K::Win, len * 0.5, 0.6, ty * 0.5, 1.5).arched(1.0, st.pointed));
            }
            wall(k, &st, g, *len, 0.0, ty, &ops, &st.wall_mat);
            slab(k, g, [-0.08, len + 0.08], [0.0, 0.7], [0.0, 0.14], &st.plinth);
            if q != 2 && !modern {
                buttress(k, &st, g, 0.4, 0.8, 0.85, ty * 0.92);
                buttress(k, &st, g, len - 0.4, 0.8, 0.85, ty * 0.92);
            }
        }
        clock_stage(k, &st, Vec3::new(0.0, 0.0, zt + hw), ts, ty, body, if spire { 2 } else if modern { 1 } else { 3 }, ts > 4.5);
        entrance(k, &st, s, zt);
    } else {
        entrance(k, &st, s, zn);
    }
}

/// Baroque church: a two-storey front of pilasters with scrolls and pediment, twin bell towers, a dome on a drum.
fn baroque(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    classical(&mut st);
    st.arch = 1.0;
    st.quoins = false;
    st.graded = false;
    st.bands = false;
    let h = c.body;
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let ts = c.w * 0.24;
    let nw = c.w * 0.5;
    let zb = z0 + ts;
    st.win_w = 2.0;
    st.win_h = h * 0.32;
    st.sill_h = h * 0.4;
    st.bay = 6.0;
    let nave = Mass::new([-nw * 0.5, nw * 0.5], [z0 + 1.0, z1], 1, h, Roof::Gable).faces([Fa::Skip, Fa::Win, Fa::Win, Fa::Win]).rise(nw * 0.26).ridge_x(false);
    mass(k, &st, s, &nave, r);
    let mut low = st.clone();
    low.win_h = h * 0.26;
    low.sill_h = h * 0.16;
    let aw = (c.w - nw) * 0.5;
    for (i, x) in [(3usize, [x0, x0 + aw]), (1, [x1 - aw, x1])] {
        let mut f = [Fa::Skip, Fa::Win, Fa::Win, Fa::Win];
        f[4 - i] = Fa::Skip;
        lean_to(k, &low, s, &Mass::new(x, [zb, z1 - c.d * 0.06], 1, h * 0.5, Roof::None).faces(f), i, h * 0.12, r);
    }
    // the front
    let f = Fr::new(Vec3::new(-nw * 0.5 - 0.6, 0.0, z0), Vec3::X);
    let fw = nw + 1.2;
    let mid = h * 0.52;
    wall(k, &st, &f, fw, 0.0, h, &[Op::new(K::Door, fw * 0.5, 2.6, 0.0, mid * 0.62).arched(1.0, false).hood(2), Op::new(K::Win, fw * 0.5, 2.4, mid + h * 0.1, h * 0.28).arched(1.0, false).hood(1)], &st.wall_mat);
    for y in [mid - 0.9, h - 1.0] {
        slab(k, &f, [-0.2, fw + 0.2], [y, y + 0.35], [0.0, 0.5], &st.sill);
        slab(k, &f, [-0.35, fw + 0.35], [y + 0.55, y + 0.95], [0.0, 0.9], &st.sill);
    }
    for i in 0..4 {
        let u = [0.7, fw * 0.3, fw * 0.7, fw - 0.7][i];
        for (a, b) in [(0.0, mid - 0.9), (mid + 0.05, h - 1.0)] {
            slab(k, &f, [u - 0.45, u + 0.45], [a, b], [0.0, 0.35], &st.sill);
            slab(k, &f, [u - 0.6, u + 0.6], [b - 0.7, b], [0.0, 0.5], &st.sill);
            slab(k, &f, [u - 0.6, u + 0.6], [a, a + 0.6], [0.0, 0.5], &st.sill);
        }
    }
    tympanum(k, &f, [-0.35, fw + 0.35], h - 0.05, fw * 0.22, 0.8, &st.wall_mat, &st.sill);
    k.tri_uv([f.at(-0.35, h, -0.2), f.at(fw + 0.35, h, -0.2), f.at(fw * 0.5, h + fw * 0.22, -0.2)], [[0.0, 0.0], [fw, 0.0], [fw * 0.5, fw * 0.22]], -f.n, &st.wall_mat);
    // towers
    for x in [x0 + ts * 0.5, x1 - ts * 0.5] {
        let hw = ts * 0.5;
        for (q, (g, len)) in walls_of(x - hw, x + hw, z0 + 0.4, z0 + 0.4 + ts).iter().enumerate() {
            let ops = if q == 2 { vec![] } else { vec![Op::new(K::Win, len * 0.5, 1.4, h * 0.18, h * 0.2).arched(1.0, false), Op::new(K::Win, len * 0.5, 1.4, h * 0.62, h * 0.2).arched(1.0, false)] };
            wall(k, &st, g, *len, 0.0, h, &ops, &st.wall_mat);
            slab(k, g, [-0.2, len + 0.2], [mid - 0.4, mid], [0.0, 0.35], &st.sill);
        }
        clock_stage(k, &st, Vec3::new(x, 0.0, z0 + 0.4 + hw), ts, h, h + ts * 1.15, 0, true);
    }
    // the dome over the crossing
    let rr = (s.p("dome_diameter_m", 14.0) * 0.5).min(c.w * 0.27).min(c.d * 0.22);
    let p = Vec3::new(0.0, 0.0, z1 - c.d * 0.3);
    let y = h + nw * 0.1;
    square(k, p, &[(rr * 1.08, h - 0.5), (rr * 1.08, y + 1.0)], true, &st.wall_mat);
    drum_dome(k, &st, p, rr, y + 1.0, rr * 0.75, &Mat::new(M_METAL, [0.36, 0.52, 0.45]), 12);
    entrance(k, &st, s, z0);
}

/// A dome on a windowed drum with ribs and a lantern.
#[allow(clippy::too_many_arguments)]
fn drum_dome(k: &mut Kb, st: &Style, p: Vec3, rr: f32, y: f32, dh: f32, m: &Mat, n: usize) {
    let l = 2.0 * rr * (PI / n as f32).tan();
    let mut ds = st.clone();
    ds.shutter = None;
    for i in 0..n {
        let a = i as f32 / n as f32 * TAU;
        let nn = Vec3::new(a.cos(), 0.0, a.sin());
        let t = nn.cross(Vec3::Y);
        let f = Fr { o: p + nn * rr - t * l * 0.5, t, n: nn };
        wall(k, &ds, &f, l, y, y + dh, &[Op { hood: 9, ..Op::new(K::Win, l * 0.5, l * 0.42, y + dh * 0.2, dh * 0.62) }.arched(1.0, st.pointed)], &st.wall_mat);
        bar(k, &f, [0.0, l * 0.12], [y, y + dh], [0.0, 0.12], &st.sill);
        slab(k, &f, [-0.05, l + 0.05], [y + dh - 0.3, y + dh], [0.0, 0.35], &st.sill);
    }
    lathe(k, p, &[(rr * 1.06, y + dh - 0.02), (rr * 1.02, y + dh + 0.25)], 24, 0.0, true, true, &st.sill);
    let d0 = y + dh + 0.2;
    lathe(k, p, &dome_prof(rr, d0, rr * 1.05, false, 8), 24, 0.0, true, false, m);
    for i in 0..n {
        let a = (i as f32 + 0.5) / n as f32 * TAU;
        let d = Vec3::new(a.cos(), 0.0, a.sin());
        let at = |t: f32| p + d * (t * FRAC_PI_2).cos() * rr * 1.01 + Vec3::Y * (d0 + (t * FRAC_PI_2).sin() * rr * 1.06);
        for j in 0..5 {
            k.beam(at(j as f32 / 5.4), at((j + 1) as f32 / 5.4), d.cross(Vec3::Y), 0.14, rr * 0.035, &st.sill);
        }
    }
    let ly = d0 + rr;
    let lr = rr * 0.17;
    lathe(k, p, &[(lr * 1.4, ly - 0.1), (lr * 1.4, ly + 0.25), (lr, ly + 0.25), (lr, ly + lr * 2.6), (lr * 1.3, ly + lr * 2.7), (lr * 1.3, ly + lr * 2.9)], 8, 0.0, false, true, &st.sill);
    lathe(k, p, &dome_prof(lr * 1.1, ly + lr * 2.9, lr * 1.2, false, 4), 8, 0.0, true, false, m);
    lathe(k, p, &[(0.06, ly + lr * 4.0), (0.06, ly + lr * 6.0)], 6, 0.0, true, true, &Mat::new(M_METAL, [0.75, 0.62, 0.3]));
}

// ---------------------------------------------------------------- mosques, temples and courtyards

/// A minaret: square foot, tapering shaft, one or two galleries on corbels, a cap and finial.
fn minaret(k: &mut Kb, st: &Style, p: Vec3, r: f32, h: f32, cap: &Mat) {
    square(k, p, &[(r * 1.25, 0.0), (r * 1.25, h * 0.22), (r * 0.95, h * 0.26)], true, &st.wall_mat);
    let g = [h * 0.55, h * 0.8];
    lathe(k, p, &[(r, h * 0.22), (r * 0.86, g[0]), (r * 0.84, g[0]), (r * 0.74, g[1]), (r * 0.6, g[1]), (r * 0.56, h * 0.9)], 12, 0.0, false, true, &st.wall_mat);
    for (i, y) in g.into_iter().enumerate() {
        let q = r * if i == 0 { 0.86 } else { 0.74 };
        lathe(k, p, &[(q, y - r * 0.9), (q * 1.25, y - r * 0.4), (q * 1.6, y), (q * 1.6, y + 0.9), (q * 1.5, y + 0.9), (q * 1.5, y + 0.05)], 12, 0.0, false, true, &st.sill);
        lathe(k, p, &[(q * 1.02, y - r * 1.2), (q * 1.08, y - r * 1.2), (q * 1.08, y - r * 1.0), (q * 1.02, y - r)], 12, 0.0, false, false, &st.sill);
    }
    lathe(k, p, &[(r * 0.72, h * 0.9), (r * 0.72, h * 0.905), (0.0, h)], 12, 0.0, false, false, cap);
    lathe(k, p, &[(0.05, h - 0.3), (0.05, h + r * 0.6), (0.2, h + r * 0.75), (0.03, h + r * 0.95), (0.03, h + r * 1.5)], 6, 0.0, true, true, &Mat::new(M_METAL, [0.8, 0.66, 0.3]));
}

/// A mosque: a portal and arcaded court in front where there is room, the prayer hall with its dome behind, minarets.
fn mosque(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.shutter = None;
    st.arch = 1.2;
    st.pointed = true;
    st.lite = c.w > 26.0;
    st.surround = Trim::Surround;
    st.sash = Sash::Plain;
    st.quoins = false;
    st.cornice = 0;
    if st.wall == WallKind::Mud {
        st.wall_mat = Mat { id: M_STONE, ..st.wall_mat };
        st.sill = Mat::new(M_STONE, [0.86, 0.8, 0.68]).layer(2);
        st.plinth = Mat::new(M_STONE, [0.6, 0.53, 0.43]);
    }
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let h = c.body;
    let big = c.w > 26.0;
    let dome_m = r.pick(&[Mat::new(M_METAL, [0.36, 0.5, 0.52]), Mat::new(M_PLASTER, [0.9, 0.88, 0.82]), Mat::new(M_TILE, [0.18, 0.45, 0.52]), Mat::new(M_METAL, [0.42, 0.44, 0.45])]);
    let court = if big { c.d * 0.48 } else { (c.d * 0.24).max(3.0) };
    let zh = z0 + court;
    // prayer hall
    let mut hs = st.clone();
    hs.bay = if big { 7.0 } else { 3.8 };
    hs.win_w = if big { 2.2 } else { 1.1 };
    hs.win_h = h * 0.36;
    hs.sill_h = h * 0.36;
    let hall = Mass::new(c.x, [zh, z1], 1, h, Roof::Flat).faces([Fa::Skip, Fa::Win, Fa::Win, Fa::Win]).parapet(0.5);
    mass(k, &hs, s, &hall, r);
    let merlons = |k: &mut Kb, f: &Fr, len: f32, y: f32, step: f32| {
        // stepped cresting along the parapet
        let n = (len / if big { step * 1.7 } else { step }).round().clamp(2.0, 60.0) as usize;
        let w = len / n as f32;
        for i in 0..n {
            let u = (i as f32 + 0.5) * w;
            cuboid_on(k, f, [u - w * 0.36, u + w * 0.36], [y, y + step * 0.3], [-0.16, 0.0], &st.sill);
            cuboid_on(k, f, [u - w * 0.18, u + w * 0.18], [y + step * 0.3, y + step * 0.62], [-0.16, 0.0], &st.sill);
        }
    };
    let front = Fr::new(Vec3::new(x0, 0.0, zh), Vec3::X);
    // hall front: a run of pointed arches with doors behind
    let (cs, bw) = bays(c.w, if big { 6.5 } else { 3.2 }, true);
    let ops: Vec<Op> = cs.iter().map(|u| Op::new(if (u - c.w * 0.5).abs() < 0.1 { K::Door } else { K::Win }, *u, (bw * 0.5).min(3.4), if (u - c.w * 0.5).abs() < 0.1 { 0.0 } else { 1.0 }, h * 0.6).arched(1.2, true)).collect();
    wall(k, &st, &front, c.w, 0.0, h, &ops, &st.wall_mat);
    merlons(k, &front, c.w, h + 0.58, 1.2);
    // an arcade of columns: a porch on small mosques, round the court on great ones
    let ah = h * if big { 0.6 } else { 0.78 };
    let arcade = |k: &mut Kb, f: &Fr, len: f32, deep: f32| {
        let (cs, bw) = bays(len, if big { 5.6 } else { 3.2 }, true);
        let ops: Vec<Op> = cs.iter().map(|u| Op { hood: 9, ..Op::new(K::Void(0.5), *u, bw - 0.55, 0.06, ah - 0.9) }.arched(1.2, true)).collect();
        wall(k, &st, f, len, 0.0, ah, &ops, &st.wall_mat);
        // the back of the arcade wall, so it reads from the court and the hall alike
        let b = Fr { o: f.at(len, 0.0, -0.5), t: -f.t, n: -f.n };
        wall(k, &st, &b, len, 0.0, ah, &ops, &st.wall_mat);
        cuboid_on(k, f, [0.0, len], [ah, ah + 0.25], [-deep, 0.12], &st.sill);
        merlons(k, f, len, ah + 0.25, 1.0);
        for u in &cs {
            if big {
                lathe(k, f.at(*u, 0.0, -deep * 0.5), &dome_prof(bw * 0.34, ah + 0.25, bw * 0.3, false, 4), 12, 0.0, true, false, &dome_m);
            }
        }
    };
    if big {
        let deep = 4.6;
        let zf = z0 + 1.2;
        // outer court walls
        for (i, (f, len)) in walls_of(x0, x1, zf, zh).iter().enumerate() {
            if i == 2 {
                continue;
            }
            let (cs, _) = bays(*len, 7.0, true);
            let ops: Vec<Op> = cs.iter().filter(|u| i != 0 || (**u - len * 0.5).abs() > 5.0).map(|u| Op::new(K::Win, *u, 1.3, ah * 0.35, ah * 0.4).arched(1.2, true)).collect();
            wall(k, &st, f, *len, 0.0, ah, &ops, &st.wall_mat);
            // its inner face, seen through the arcade
            panel(k, &Fr { o: f.at(*len, 0.0, -0.5), t: -f.t, n: -f.n }, [0.0, *len], [0.0, ah], 0.0, &st.wall_mat);
            merlons(k, f, *len, ah + 0.25, 1.2);
        }
        for (f, len) in [(Fr::new(Vec3::new(x0 + deep, 0.0, zf + deep), Vec3::Z), zh - zf - deep), (Fr::new(Vec3::new(x1 - deep, 0.0, zh), -Vec3::Z), zh - zf - deep), (Fr::new(Vec3::new(x1, 0.0, zf + deep), -Vec3::X), c.w)] {
            arcade(k, &f, len, deep);
        }
        // the ablution fountain
        let p = Vec3::new(0.0, 0.0, (zf + deep + zh) * 0.5);
        lathe(k, p, &[(3.2, 0.05), (3.2, 0.3), (2.2, 0.3), (2.2, 1.0), (1.9, 1.0), (1.9, 0.7)], 8, PI / 8.0, false, true, &st.sill);
        for i in 0..8 {
            let a = i as f32 / 8.0 * TAU + PI / 8.0;
            column(k, p + Vec3::new(a.cos(), 0.0, a.sin()) * 2.8, 0.14, 0.3, 3.4, 0, &st.sill);
        }
        lathe(k, p, &[(0.0, 3.4), (3.4, 3.4), (3.4, 3.7), (2.6, 4.1)], 8, PI / 8.0, false, true, &st.sill);
        lathe(k, p, &dome_prof(2.5, 4.05, 2.1, false, 5), 16, 0.0, true, false, &dome_m);
        // the portal iwan
        let pw = 7.5f32;
        let ph = h * 0.95;
        let f = Fr::new(Vec3::new(-pw * 0.5, 0.0, z0), Vec3::X);
        wall(k, &st, &f, pw, 0.0, ph, &[Op { hood: 9, ..Op::new(K::Void(1.8), pw * 0.5, pw * 0.56, 0.0, ph * 0.76) }.arched(1.2, true)], &st.wall_mat);
        let g = f.shift(0.0, -1.8);
        let mut ds = st.clone();
        ds.surround = Trim::None;
        wall(k, &ds, &g, pw, 0.0, ph, &[Op::new(K::Door, pw * 0.5, 2.2, 0.0, 4.0).arched(1.2, true)], &Mat::new(M_TILE, [0.2, 0.42, 0.5]));
        for (x, sg) in [(0.0, -1.0f32), (pw, 1.0)] {
            let q = [f.at(x, 0.0, 0.0), f.at(x, 0.0, -2.2), f.at(x, ph, -2.2), f.at(x, ph, 0.0)];
            k.quad_uv(q, [[0.0, 0.0], [2.2, 0.0], [2.2, ph], [0.0, ph]], f.t * sg, &st.wall_mat, [1.0; 4]);
        }
        cuboid_on(k, &f, [-0.15, pw + 0.15], [ph, ph + 0.4], [-2.3, 0.15], &st.sill);
        panel(k, &Fr { o: f.at(pw, 0.0, -2.2), t: -f.t, n: -f.n }, [0.0, pw], [ah, ph], 0.0, &st.wall_mat);
        frame(k, &f, [pw * 0.1, pw * 0.9], [0.0, ph * 0.94], 0.35, [0.0, 0.12], &Mat::new(M_TILE, [0.2, 0.42, 0.5]));
        merlons(k, &f, pw, ph + 0.4, 1.0);
    } else {
        arcade(k, &c.front().shift(0.0, 0.0), c.w, court);
        // the porch roof meets the hall
        for i in [1usize, 3] {
            let (f, _) = walls_of(x0, x1, z0, zh)[i];
            for f in [f, Fr { o: f.at(court, 0.0, -0.4), t: -f.t, n: -f.n }] {
                wall(k, &st, &f, court, 0.0, ah, &[Op { hood: 9, ..Op::new(K::Void(0.2), court * 0.5, court - 0.9, 0.06, ah - 0.9) }.arched(1.1, true)], &st.wall_mat);
            }
        }
    }
    // central dome on a drum, smaller ones at the corners
    let hd = z1 - zh;
    let rr = (c.w.min(hd) * 0.27).min(s.p("dome_diameter_m", 40.0) * 0.5);
    let p = Vec3::new(0.0, 0.0, (zh + z1) * 0.5);
    let y = h + 0.02;
    square(k, p, &[(rr * 1.12, y), (rr * 1.12, y + rr * 0.35), (rr * 0.9, y + rr * 0.5)], true, &st.wall_mat);
    let n = if big { 16 } else { 10 };
    let l = 2.0 * rr * (PI / n as f32).tan();
    let (d0, dh) = (y + rr * 0.35, rr * 0.5);
    for i in 0..n {
        let a = i as f32 / n as f32 * TAU;
        let nn = Vec3::new(a.cos(), 0.0, a.sin());
        let t = nn.cross(Vec3::Y);
        let f = Fr { o: p + nn * rr * 0.98 - t * l * 0.49, t, n: nn };
        wall(k, &st, &f, l * 0.98, d0, d0 + dh, &[Op { hood: 9, ..Op::new(K::Win, l * 0.49, l * 0.45, d0 + dh * 0.28, dh * 0.56) }.arched(1.0, true)], &st.wall_mat);
        slab(k, &f, [-0.04, l], [d0 + dh - 0.16, d0 + dh], [0.0, 0.14], &st.sill);
    }
    let onion = s.region == "south_asia" || r.chance(0.35);
    let dy = d0 + dh - 0.02;
    let tall = if onion { rr * 1.45 } else { rr * 0.92 };
    if onion {
        lathe(k, p, &[(rr * 1.0, dy), (rr * 1.06, dy + rr * 0.22), (rr * 1.04, dy + rr * 0.42), (rr * 0.9, dy + rr * 0.68), (rr * 0.62, dy + rr * 0.94), (rr * 0.3, dy + rr * 1.14), (rr * 0.08, dy + rr * 1.3), (0.0, dy + tall)], 24, 0.0, true, false, &dome_m);
    } else {
        lathe(k, p, &dome_prof(rr, dy, tall, false, 8), 24, 0.0, true, false, &dome_m);
    }
    lathe(k, p, &[(0.08, dy + tall - 0.2), (0.08, dy + tall + rr * 0.1), (0.3, dy + tall + rr * 0.16), (0.08, dy + tall + rr * 0.22), (0.06, dy + tall + rr * 0.45)], 8, 0.0, true, true, &Mat::new(M_METAL, [0.8, 0.66, 0.3]));
    let sr = rr * 0.4;
    for (sx, sz) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        let q = Vec3::new(sx * (c.w * 0.5 - sr * 1.5), 0.0, p.z + sz * (hd * 0.5 - sr * 1.5));
        lathe(k, q, &[(sr * 1.05, y), (sr * 1.05, y + sr * 0.5)], 12, 0.0, false, true, &st.wall_mat);
        lathe(k, q, &dome_prof(sr, y + sr * 0.48, sr * 0.95, false, 5), 14, 0.0, true, false, &dome_m);
    }
    let mr = if big { 1.8 } else { (c.w * 0.065).clamp(0.8, 1.2) };
    let mh = s.p("minaret_m", (h * 2.5).min(h + 34.0));
    let count = s.p("minarets", 1.0) as usize;
    let spots = [(x1 - mr * 1.3, zh + mr * 1.3), (x0 + mr * 1.3, zh + mr * 1.3), (x1 - mr * 1.3, z1 - mr * 1.3), (x0 + mr * 1.3, z1 - mr * 1.3)];
    let flip = s.seed % 2 == 0 && count == 1;
    for i in 0..count.clamp(1, 4) {
        let (x, z) = spots[if flip { 1 } else { i }];
        minaret(k, &st, Vec3::new(x, 0.0, z), mr, mh, &if dome_m.id == M_TILE { dome_m } else { Mat::new(M_METAL, [0.35, 0.4, 0.42]) });
    }
    entrance(k, &st, s, z0);
}

/// The mud mosque of the Sahel: ribbed walls, three towers with cones on top, beam ends to climb by.
fn sahel(k: &mut Kb, c: &Cx, _r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.wall = WallKind::Mud;
    st.wall_mat = Mat { id: M_MUD, layer: 0, ..Mat::tinted(M_MUD) };
    st.sill = st.wall_mat;
    let h = (c.body * 0.75).max(6.0);
    let beam = Mat::new(M_WOOD, [0.28, 0.19, 0.12]);
    let m = c.whole(Roof::None);
    let deck = Mat::new(M_MUD, [0.62, 0.48, 0.34]);
    for (i, (f, len)) in m.walls().iter().enumerate() {
        let n = (len / 4.6).round().max(3.0) as usize;
        let n = if n % 2 == 0 { n + 1 } else { n };
        let bw = len / n as f32;
        let mut ops = vec![];
        if i == 0 {
            ops.push(Op::new(K::Door, len * 0.5, 1.6, 0.0, 2.7));
        }
        for j in 0..n {
            if i != 0 && j % 3 == 1 {
                ops.push(Op::new(K::Win, (j as f32 + 0.5) * bw, 0.5, h * 0.45, 0.8));
            }
        }
        wall(k, &st, f, *len, 0.0, h, &ops, &st.wall_mat);
        // round-backed pilasters rising into cone finials
        for j in 0..=n {
            let u = (j as f32 * bw).clamp(0.55, len - 0.55);
            if i == 0 && (u - len * 0.5).abs() < 1.2 {
                continue;
            }
            let p = f.at(u, 0.0, 0.1);
            lathe(k, p, &[(0.75, 0.0), (0.55, h * 0.6), (0.45, h + 0.4), (0.3, h + 1.1), (0.0, h + 1.7)], 8, 0.0, true, false, &st.wall_mat);
        }
        for row in 0..2 {
            for j in 0..n {
                let u = (j as f32 + 0.5) * bw;
                k.beam(f.at(u, h * (0.62 + row as f32 * 0.22), 0.0), f.at(u, h * (0.62 + row as f32 * 0.22), 0.6), f.t, 0.12, 0.12, &beam);
            }
        }
    }
    k.rect(Vec3::new(c.x[0], h - 0.4, c.z[1]), Vec3::X, -Vec3::Z, 0.0, c.w, 0.0, c.d, Vec2::ZERO, &deck, [0.9, 0.9]);
    for (f, len) in m.walls() {
        panel(k, &Fr { o: f.at(len, 0.0, -0.3), t: -f.t, n: -f.n }, [0.0, len], [h - 0.4, h], 0.0, &st.wall_mat);
        cuboid_on(k, &f, [0.0, len], [h - 0.02, h + 0.12], [-0.3, 0.05], &st.wall_mat);
    }
    // three towers on the front wall
    let tw = (c.w * 0.1).clamp(3.4, 6.0);
    for (i, x) in [-c.w * 0.3, 0.0, c.w * 0.3].into_iter().enumerate() {
        let th = h * if i == 1 { 1.75 } else { 1.5 };
        let p = Vec3::new(x, 0.0, c.z[0] + tw * 0.55 + if i == 1 { 2.0 } else { 0.0 });
        square(k, p, &[(tw * 0.56, 0.0), (tw * 0.42, th), (tw * 0.3, th + 0.3)], true, &st.wall_mat);
        lathe(k, p, &[(tw * 0.26, th + 0.2), (tw * 0.2, th + tw * 0.3), (0.0, th + tw * 0.75)], 10, 0.0, true, false, &st.wall_mat);
        lathe(k, p, &[(0.0, th + tw * 0.7), (0.22, th + tw * 0.76), (0.28, th + tw * 0.85), (0.0, th + tw * 0.94)], 8, 0.0, true, false, &Mat::new(M_PAINT, [0.95, 0.93, 0.86]));
        for (sx, sz) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            lathe(k, p + Vec3::new(sx, 0.0, sz) * tw * 0.38, &[(tw * 0.09, th - 0.2), (0.0, th + tw * 0.28)], 6, 0.0, true, false, &st.wall_mat);
        }
        for (f, q) in [(Fr::new(p, Vec3::X), 0), (Fr::new(p, Vec3::Z), 1), (Fr::new(p, -Vec3::X), 2), (Fr::new(p, -Vec3::Z), 3)] {
            let _ = q;
            for row in 0..5 {
                let y = h * 0.55 + (th - h * 0.55) * (row as f32 + 0.3) / 5.0;
                let half = tw * (0.56 - 0.14 * y / th);
                for u in [-0.5f32, 0.0, 0.5] {
                    k.beam(f.at(u * tw * 0.6, y, half - 0.1), f.at(u * tw * 0.6, y, half + 0.6), f.t, 0.12, 0.12, &beam);
                }
            }
        }
    }
    entrance(k, &st, s, c.z[0]);
}

/// A classical temple: stepped platform, a ring of columns, the cella inside, entablature and pediments.
fn temple(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let st = &c.st;
    let marble = Mat { layer: 2, ..Mat::tinted(M_STONE) };
    let (hw, hd) = (c.w * 0.5, c.d * 0.5);
    for i in 0..3 {
        let e = (2 - i) as f32 * 0.42;
        cuboid(k, [-hw + 1.26 - e - 0.42, hw - 1.26 + e + 0.42], [if i == 0 { -s.plinth.max(0.3) } else { i as f32 * 0.3 - 0.02 }, (i + 1) as f32 * 0.3], [-hd + 1.26 - e - 0.42, hd - 1.26 + e + 0.42], &marble);
    }
    let y0 = 0.9;
    let (cw, cd) = (hw - 1.6, hd - 1.6);
    let ch = (c.body * 0.86).min(c.w * 0.62) + y0;
    let nx = if c.w > 20.0 { 8 } else { 6usize };
    let nz = ((nx as f32 * 2.0 + 1.0).min((c.d / (c.w / nx as f32)).round()) as usize).max(4);
    let cr = (ch - y0) * 0.052;
    for i in 0..nx {
        for z in [-cd, cd] {
            column(k, Vec3::new(-cw + 2.0 * cw * i as f32 / (nx - 1) as f32, 0.0, z), cr, y0, ch, 1, &marble);
        }
    }
    for j in 1..nz - 1 {
        for x in [-cw, cw] {
            column(k, Vec3::new(x, 0.0, -cd + 2.0 * cd * j as f32 / (nz - 1) as f32), cr, y0, ch, 1, &marble);
        }
    }
    // cella
    let gap = 2.0 * cw / (nx - 1) as f32;
    let (ix, iz) = ([-cw + gap, cw - gap], [-cd + gap * 1.5, cd - gap]);
    for (i, (f, len)) in walls_of(ix[0], ix[1], iz[0], iz[1]).iter().enumerate() {
        let ops = if i == 0 { vec![Op::new(K::Door, len * 0.5, (len * 0.35).min(3.0), y0, ((ch - y0) * 0.7).min(6.5)).hood(1)] } else { vec![] };
        wall(k, st, f, *len, y0, ch, &ops, &st.wall_mat);
    }
    // entablature: architrave, frieze with triglyphs, cornice
    let eh = (ch - y0) * 0.2;
    let (ex, ez) = (cw + cr * 1.1, cd + cr * 1.1);
    cuboid(k, [-ex, ex], [ch, ch + eh * 0.4], [-ez, ez], &marble);
    cuboid(k, [-ex + 0.05, ex - 0.05], [ch + eh * 0.4, ch + eh * 0.8], [-ez + 0.05, ez - 0.05], &marble);
    cuboid(k, [-ex - 0.45, ex + 0.45], [ch + eh * 0.8, ch + eh], [-ez - 0.45, ez + 0.45], &marble);
    let trig = Mat::new(M_PAINT, r.pick(&[[0.3, 0.36, 0.5], [0.55, 0.3, 0.24], [0.8, 0.75, 0.65]]));
    for (f, len) in walls_of(-ex + 0.05, ex - 0.05, -ez + 0.05, ez - 0.05) {
        let n = (len / gap * 2.0).round() as usize;
        for i in 0..=n {
            let u = (len * i as f32 / n as f32).clamp(0.25, len - 0.25);
            slab(k, &f, [u - 0.22, u + 0.22], [ch + eh * 0.42, ch + eh * 0.8], [0.0, 0.09], &trig);
        }
    }
    let y = ch + eh;
    let rise = (ex + 0.45) * 0.44;
    let mut rs = st.clone();
    rs.overhang = 0.05;
    let m = Mass::new([-ex - 0.4, ex + 0.4], [-ez - 0.4, ez + 0.4], 1, y, Roof::Gable).rise(rise).ridge_x(false).faces([Fa::Skip; 4]);
    gable_roof(k, &rs, &m, rise, r);
    for (f, len) in [walls_of(m.x[0], m.x[1], m.z[0], m.z[1])[0], walls_of(m.x[0], m.x[1], m.z[0], m.z[1])[2]] {
        tympanum(k, &f.shift(0.0, -0.5), [0.0, len], y, rise, 0.55, &marble, &marble);
        for u in [0.0, len * 0.5, len] {
            let yy = y + if u > 0.0 && u < len { rise + 0.4 } else { 0.35 };
            lathe(k, f.at(u.clamp(0.3, len - 0.3), 0.0, -0.3), &[(0.28, yy - 0.3), (0.28, yy), (0.1, yy + 0.2), (0.3, yy + 0.7), (0.0, yy + 1.2)], 6, 0.0, true, false, &marble);
        }
    }
    let f = c.front();
    let mut es = st.clone();
    es.sill = marble;
    steps(k, &es, &f, c.w * 0.5, c.w * 0.3, 0.0, st.door_drop);
}

/// A basilica: high nave with clerestory, lower aisles, a columned porch.
fn basilica(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.arch = 1.0;
    st.pointed = false;
    st.shutter = None;
    st.sash = Sash::Plain;
    st.surround = Trim::Lintel;
    let h = c.body;
    let (x0, x1, z1) = (c.x[0], c.x[1], c.z[1]);
    let zf = c.z[0] + 3.0;
    let nw = c.w * 0.5;
    let aw = c.w * 0.25;
    st.bay = 4.6;
    st.win_w = 1.7;
    let mut up = st.clone();
    up.win_h = h * 0.22;
    up.sill_h = h * 0.68;
    let nave = Mass::new([-nw * 0.5, nw * 0.5], [zf, z1], 1, h, Roof::Gable).rise(nw * 0.22).ridge_x(false);
    mass(k, &up, s, &nave, r);
    let mut low = st.clone();
    low.win_h = h * 0.26;
    low.sill_h = h * 0.16;
    for (i, x) in [(3usize, [x0, x0 + aw]), (1, [x1 - aw, x1])] {
        let mut f = [Fa::Win; 4];
        f[4 - i] = Fa::Skip;
        lean_to(k, &low, s, &Mass::new(x, [zf, z1], 1, h * 0.5, Roof::None).faces(f), i, h * 0.1, r);
    }
    let mut ps = st.clone();
    ps.sill = Mat::new(M_STONE, [0.84, 0.8, 0.72]).layer(2);
    portico(k, &ps, s, zf, c.w * 0.5 - 0.4, 2.7, h * 0.46, ((c.w / 3.4) as usize).max(4) / 2 * 2, true);
    let f = Fr::new(Vec3::new(x0, 0.0, zf), Vec3::X);
    slab(k, &f, [c.w * 0.5 - 1.6, c.w * 0.5 + 1.6], [0.0, h * 0.34], [0.0, 0.08], &ps.sill);
    leaves(k, &st, &f, [c.w * 0.5 - 1.2, c.w * 0.5 + 1.2], [0.05, h * 0.31], 0.1);
}

/// Houses and inns round a court: blind street walls, one gate, arcades or verandas inside.
fn courtyard(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    let khan = c.is(&["caravanserai"]);
    let roman = c.is(&["domus", "villa_rustica"]);
    let asian = c.is(&["siheyuan"]);
    st.chimney = false;
    let floors = if khan || c.is(&["haveli"]) { c.floors.max(2) } else { c.floors };
    let fh = if khan { (c.body * 0.85).max(3.2) } else if c.is(&["haveli"]) { 3.3 } else { c.fh };
    let top = floors as f32 * fh;
    let (x, z) = (c.x, c.z);
    let wd = (c.w.min(c.d) * 0.29).clamp(2.6, if khan { 8.0 } else { 5.0 });
    if asian {
        // separate halls round the yard: the main hall at the back, side houses, a front range with the gate
        let gap = 0.7;
        let main_d = (c.d * 0.27).clamp(4.0, 7.0);
        let front_d = (c.d * 0.2).clamp(3.0, 4.5);
        let sw = (c.w * 0.24).clamp(2.8, 4.5);
        let zf = z[0] + 0.6;
        let mut hs = st.clone();
        hs.overhang = 0.7;
        let yard = Fr::new(Vec3::new(x[0], 0.0, z[0] + 0.3), Vec3::X);
        let _ = yard;
        let mut place = |k: &mut Kb, xx: [f32; 2], zz: [f32; 2], open: usize, h: f32, r: &mut R| {
            let mut faces = [Fa::Blind; 4];
            faces[open] = Fa::Win;
            let mut m = Mass::new(xx, zz, 1, h, Roof::None).faces(faces);
            m.y0 = 0.35;
            m.fh = h - 0.35;
            cuboid(k, [xx[0] - 0.3, xx[1] + 0.3], [0.0, 0.35], [zz[0] - 0.3, zz[1] + 0.3], &st.plinth);
            mass(k, &hs, s, &m, r);
            asian_roof(k, &hs, xx, zz, h, (zz[1] - zz[0]).min(xx[1] - xx[0]) * 0.42, 0.7, true);
        };
        place(k, [x[0] + 0.9, x[1] - 0.9], [z[1] - main_d, z[1] - 0.8], 0, top * 1.12, r);
        place(k, [x[0] + 0.8, x[0] + 0.8 + sw], [zf + front_d + gap, z[1] - main_d - 1.2], 1, top * 0.92, r);
        place(k, [x[1] - 0.8 - sw, x[1] - 0.8], [zf + front_d + gap, z[1] - main_d - 1.2], 3, top * 0.92, r);
        for xx in [[x[0] + 0.8, -1.7], [1.7, x[1] - 0.8]] {
            if xx[1] - xx[0] > 1.8 {
                place(k, xx, [zf, zf + front_d], 2, top * 0.86, r);
            }
        }
        // the gate house on the axis
        let g = Fr::new(Vec3::new(-1.5, 0.0, z[0] + 0.35), Vec3::X);
        let red = Mat::new(M_WOOD, [0.42, 0.12, 0.09]);
        for u in [0.12, 2.88] {
            column(k, g.at(u, 0.0, -0.2), 0.14, 0.0, top * 0.94, 0, &red);
        }
        let mut ds = st.clone();
        ds.door = Mat::new(M_DOOR, [0.45, 0.1, 0.08]);
        wall(k, &ds, &g.shift(0.0, -0.9), 3.0, 0.0, top * 0.94, &[Op::new(K::Door, 1.5, 1.7, 0.0, 2.3)], &red);
        for (u, sg) in [(0.0, -1.0f32), (3.0, 1.0)] {
            k.quad_uv([g.at(u, 0.0, -0.9), g.at(u, 0.0, -front_d), g.at(u, top * 0.94, -front_d), g.at(u, top * 0.94, -0.9)], [[0.0, 0.0], [front_d, 0.0], [front_d, top], [0.0, top]], g.t * sg, &st.wall_mat, [1.0; 4]);
        }
        asian_roof(k, &hs, [-1.7, 1.7], [z[0] + 0.5, zf + front_d], top * 0.98, 1.4, 0.55, true);
        entrance(k, &ds, s, z[0] + 0.35);
        return;
    }
    // outer walls: few openings to the street
    let mut os = st.clone();
    if !roman {
        os.win_w = 0.6;
        os.win_h = 0.8;
        os.sill_h = fh - 1.35;
        os.bay = 3.8;
    } else {
        os.win_w = 0.7;
        os.win_h = 0.8;
        os.sill_h = 1.7;
        os.bay = 3.6;
    }
    os.shutter = None;
    let m = Mass::new(x, z, floors, fh, Roof::None).faces([Fa::Front, Fa::Win, Fa::Win, Fa::Win]);
    let par = if roman { 0.0 } else { 0.75 };
    for (i, (f, len)) in m.walls().iter().enumerate() {
        let shut = st.party && i % 2 == 1;
        let mut ops = if shut { vec![] } else { face_ops(&os, s, &m, f, *len, m.faces[i], r) };
        if khan {
            ops.retain(|o| o.kind == K::Win && o.y0 > fh);
        }
        if i == 0 && khan {
            ops.retain(|o| (o.c() - len * 0.5).abs() > 4.6);
            ops.push(Op { hood: 9, ..Op::new(K::Void(1.5), len * 0.5, 4.0, 0.02, (top - 1.2).min(5.6)) }.arched(1.0, true));
        }
        if shut && !roman && *len > 4.0 {
            // a side wall that no neighbour hides: two or three holes for air high up, the ends of the roof beams, a spout
            let n = (*len / 4.2).round().max(1.0) as usize;
            for fl in 0..floors {
                for j in 0..n {
                    if r.chance(0.7) {
                        let u = (j as f32 + 0.5) * len / n as f32 + r.range(-0.7, 0.7);
                        ops.push(Op { hood: 9, ..Op::new(K::Win, u, r.range(0.32, 0.5), (fl + 1) as f32 * fh - 1.1, r.range(0.4, 0.6)) });
                    }
                }
            }
            let pole = Mat::new(M_WOOD, [0.33, 0.25, 0.17]);
            if s.seed % 3 != 0 {
                let n = (*len / 0.85).round() as usize;
                for fl in 1..=floors {
                    for j in 0..n {
                        let u = (j as f32 + 0.5) * len / n as f32 + r.range(-0.05, 0.05);
                        lathe_beam(k, f.at(u, fl as f32 * fh - 0.16, 0.0), f.n, r.range(0.055, 0.075), r.range(0.1, 0.26), &pole);
                    }
                }
            }
            // (of the stone of the foot, short and falling, or it reads as a plank left on the wall)
            k.beam(f.at(len * 0.4, top + 0.1, 0.0), f.at(len * 0.4, top - 0.02, 0.3), f.t, 0.09, 0.12, &st.plinth);
        }
        wall(k, &os, f, *len, 0.0, top + par, &ops, &st.wall_mat);
        if c.is(&["haveli", "courtyard_house"]) && i == 0 && len / 2.0 > 3.2 {
            // jharokha or mashrabiya: a boxed timber bay over the street
            let wood = if c.is(&["haveli"]) { st.sill } else { Mat::new(M_WOOD, r.pick(&[[0.36, 0.23, 0.14], [0.44, 0.31, 0.2], [0.4, 0.33, 0.25]])).layer(1) };
            let y = if floors > 1 { fh + 0.6 } else { fh - 1.55 };
            for u in [len * 0.22, len * 0.78] {
                jharokha(k, f, u, y, 1.7, if floors > 1 { 2.1 } else { 1.5 }, &wood);
            }
        }
    }
    if khan {
        // the great gate stands forward and above the wall
        let f = Fr::new(Vec3::new(-3.6, 0.0, z[0]), Vec3::X);
        let gh = top + 2.4;
        for u in [[0.0, 1.4], [5.8, 7.2]] {
            cuboid_on(k, &f, u, [0.0, gh], [-0.6, 0.6], &st.wall_mat);
        }
        cuboid_on(k, &f, [1.4, 5.8], [(top - 1.1).min(5.7), gh], [-0.6, 0.45], &st.wall_mat);
        cuboid_on(k, &f, [-0.12, 7.32], [gh, gh + 0.25], [-0.7, 0.72], &st.sill);
        leaves(k, &st, &f, [1.5, 5.7], [0.02, (top - 1.6).min(5.0)], -1.48);
        crenels(k, x[0] + 0.2, x[1] - 0.2, z[0] + 0.2, z[1] - 0.2, top + par, &st.wall_mat);
        for (sx, sz) in [(x[0], z[0]), (x[1], z[0]), (x[1], z[1]), (x[0], z[1])] {
            lathe(k, Vec3::new(sx, 0.0, sz), &[(2.0, -0.3), (1.75, top + 1.4), (1.9, top + 1.5), (1.9, top + 1.9)], 12, 0.0, false, true, &st.wall_mat);
        }
    }
    // court walls
    let (ix, iz) = ([x[0] + wd, x[1] - wd], [z[0] + wd, z[1] - wd]);
    let inner = [
        (Fr::new(Vec3::new(ix[1], 0.0, iz[0]), -Vec3::X), ix[1] - ix[0]),
        (Fr::new(Vec3::new(ix[1], 0.0, iz[1]), -Vec3::Z), iz[1] - iz[0]),
        (Fr::new(Vec3::new(ix[0], 0.0, iz[1]), Vec3::X), ix[1] - ix[0]),
        (Fr::new(Vec3::new(ix[0], 0.0, iz[0]), Vec3::Z), iz[1] - iz[0]),
    ];
    let mut is = st.clone();
    is.arch = if roman { 0.0 } else { 1.0 };
    is.pointed = !roman;
    is.shutter = None;
    let deep = if roman { 0.12 } else { 1.0 };
    for (f, len) in &inner {
        let (cs, bw) = bays(*len, if khan { 4.0 } else { 2.6 }, true);
        let mut ops = vec![];
        for fl in 0..floors {
            for (j, u) in cs.iter().enumerate() {
                let y = fl as f32 * fh;
                if roman {
                    ops.push(if j == cs.len() / 2 { Op::new(K::Door, *u, 1.0, y, 2.1) } else { Op::new(K::Win, *u, 0.8, y + 1.0, 1.1) });
                } else {
                    ops.push(Op { hood: 9, ..Op::new(K::Void(deep), *u, bw - 0.6, y + 0.06, fh - 0.55) }.arched(1.0, true));
                }
            }
        }
        wall(k, &is, f, *len, 0.0, top + par, &ops, &st.wall_mat);
        if !roman {
            for fl in 0..floors {
                let g = f.shift(0.0, -deep);
                for (j, u) in cs.iter().enumerate() {
                    let y = fl as f32 * fh;
                    panel(k, &g, [u - bw * 0.5, u + bw * 0.5], [y, y + fh - 0.4], 0.0, &st.wall_mat);
                    if j % 2 == cs.len() / 2 % 2 {
                        leaves(k, &st, &g, [u - 0.45, u + 0.45], [y + 0.06, y + 2.05], 0.03);
                    } else {
                        glass(k, &g, [u - 0.35, u + 0.35], [y + 0.9, y + 1.9], 0.03, st.glass_tint, false);
                        frame(k, &g, [u - 0.35, u + 0.35], [y + 0.9, y + 1.9], 0.07, [0.0, 0.06], &st.frame);
                    }
                }
                if fl > 0 {
                    slab(k, f, [0.0, *len], [fl as f32 * fh - 0.08, fl as f32 * fh + 0.05], [0.0, 0.1], &st.sill);
                }
            }
        }
    }
    if roman {
        // tiled roofs fall inwards to the pool and out to the street; columns carry the inner eaves
        let rise = wd * 0.5 * 0.5;
        let mut rs = st.clone();
        rs.overhang = 0.5;
        ring_roof(k, &rs, x, z, wd, top, rise, if c.is(&["villa_rustica"]) { 0.5 } else { 0.42 });
        let pw = 1.7f32;
        let (cx, cz) = ([ix[0] + pw, ix[1] - pw], [iz[0] + pw, iz[1] - pw]);
        if cx[1] - cx[0] > 2.0 && cz[1] - cz[0] > 2.0 {
            let ch = top - 0.75;
            let col = Mat::new(M_PLASTER, [0.88, 0.82, 0.72]);
            for (f, len) in walls_of(cx[0], cx[1], cz[0], cz[1]) {
                let n = (len / 2.6).round().max(1.0) as usize;
                for i in 0..n {
                    column(k, f.at(len * i as f32 / n as f32, 0.0, 0.0), 0.17, 0.05, ch, 0, &col);
                }
                cuboid_on(k, &f, [-0.16, len + 0.16], [ch, ch + 0.22], [-0.16, 0.16], &Mat::new(M_WOOD, [0.36, 0.24, 0.16]));
                // the peristyle roof
                let (sf, fs) = eaves_mats(&rs);
                let e = [f.at(-0.3 + 0.55, ch + 0.2, -0.25), f.at(len + 0.3 - 0.55, ch + 0.2, -0.25)];
                roof_plane(k, e[0], e[1], f.at(len + pw, ch + 0.85, pw), f.at(-pw, ch + 0.85, pw), 0.1, &rs.roof_mat, &sf, &fs);
            }
            let q = 0.8;
            for a in [[cx[0] + q, cx[1] - q]] {
                if a[1] - a[0] > 1.0 && cz[1] - cz[0] > 2.0 * q + 1.0 {
                    cuboid(k, a, [0.0, 0.3], [cz[0] + q, cz[1] - q], &st.sill);
                    cuboid(k, [a[0] + 0.25, a[1] - 0.25], [0.3, 0.31], [cz[0] + q + 0.25, cz[1] - q - 0.25], &Mat::new(M_GREEN, [0.28, 0.42, 0.2]));
                }
            }
        }
    } else {
        // flat terraces behind parapets
        for (a, b) in [(x, [z[0], iz[0]]), (x, [iz[1], z[1]]), ([x[0], ix[0]], iz), ([ix[1], x[1]], iz)] {
            k.rect(Vec3::new(a[0], top + 0.02, b[1]), Vec3::X, -Vec3::Z, 0.0, a[1] - a[0], 0.0, b[1] - b[0], Vec2::new(a[0], b[0]), &st.roof_mat, [0.85, 0.85]);
        }
        let t = 0.28;
        for (f, len) in m.walls() {
            panel(k, &Fr { o: f.at(len, 0.0, -t), t: -f.t, n: -f.n }, [t, len - t], [top, top + par], 0.0, &st.wall_mat);
            cuboid_on(k, &f, [0.0, len], [top + par, top + par + 0.09], [-t - 0.03, 0.04], &st.wall_mat);
        }
        for (f, len) in &inner {
            panel(k, &Fr { o: f.at(*len, 0.0, -t), t: -f.t, n: -f.n }, [0.0, *len], [top, top + par], 0.0, &st.wall_mat);
            cuboid_on(k, f, [-t, len + t], [top + par, top + par + 0.09], [-t - 0.03, 0.04], &st.wall_mat);
        }
        // a stair head and wind catcher on the roof
        let p = [x[1] - wd * 0.85, x[1] - wd * 0.85 + 2.0f32.min(wd * 0.7)];
        let q = [z[1] - wd * 0.9, z[1] - wd * 0.9 + 2.0f32.min(wd * 0.75)];
        cuboid(k, p, [top, top + 2.2], q, &st.wall_mat);
        cuboid(k, [p[0] - 0.1, p[1] + 0.1], [top + 2.2, top + 2.35], [q[0] - 0.1, q[1] + 0.1], &st.wall_mat);
        if s.region == "middle_east" && r.chance(0.6) {
            let w = 0.8;
            let bp = Vec3::new(x[0] + wd * 0.5, 0.0, z[1] - wd * 0.5);
            for (f, len) in walls_of(bp.x - w, bp.x + w, bp.z - w, bp.z + w) {
                let ops = [Op::new(K::Louvre, 0.45, 0.42, top + 2.0, 1.5), Op::new(K::Louvre, 1.15, 0.42, top + 2.0, 1.5)];
                let mut ls = st.clone();
                ls.surround = Trim::None;
                ls.age = Age::Old;
                wall(k, &ls, &f, len, top, top + 4.0, &ops, &st.wall_mat);
            }
            cuboid(k, [bp.x - w - 0.1, bp.x + w + 0.1], [top + 4.0, top + 4.12], [bp.z - w - 0.1, bp.z + w + 0.1], &st.wall_mat);
        }
        // a pool or tree bed in the court
        let (cx, cz) = ((ix[0] + ix[1]) * 0.5, (iz[0] + iz[1]) * 0.5);
        let q = ((ix[1] - ix[0]) * 0.18).min(3.0);
        lathe(k, Vec3::new(cx, 0.0, cz), &[(q, 0.0), (q, 0.45), (q * 0.8, 0.45), (q * 0.8, 0.3)], 8, PI / 8.0, false, true, &st.sill);
    }
    entrance(k, &st, s, z[0]);
}

/// A boxed balcony with lattice screens on brackets.
fn jharokha(k: &mut Kb, f: &Fr, u: f32, y: f32, w: f32, h: f32, m: &Mat) {
    let out = 0.7;
    let (a, b) = (u - w * 0.5, u + w * 0.5);
    // (one of timber is closed with upright boards, under a rail)
    let boards = if m.id == M_WOOD { Mat { id: M_TIMBER, layer: 1, ..*m } } else { *m };
    cuboid_on(k, f, [a, b], [y - 0.12, y + 0.5], [0.0, out], &boards);
    if m.id == M_WOOD {
        for yy in [y - 0.13, y + 0.42] {
            slab(k, &f.shift(0.0, out), [a - 0.02, b + 0.02], [yy, yy + 0.09], [0.0, 0.025], m);
        }
    }
    cuboid_on(k, f, [a, b], [y + h - 0.25, y + h], [0.0, out], m);
    cuboid_on(k, f, [a - 0.15, b + 0.15], [y + h, y + h + 0.1], [0.0, out + 0.2], m);
    let g = f.shift(0.0, out - 0.05);
    panel(k, &g, [a, b], [y + 0.5, y + h - 0.25], -0.03, &Mat::new(M_PAINT, [0.08, 0.06, 0.05]));
    let n = (w / 0.28) as usize;
    for i in 0..=n {
        let x = a + w * i as f32 / n as f32;
        bar(k, &g, [(x - 0.03).max(a), (x + 0.03).min(b)], [y + 0.5, y + h - 0.25], [-0.03, 0.03], m);
    }
    for i in 1..4 {
        let yy = y + 0.5 + (h - 0.75) * i as f32 / 4.0;
        bar(k, &g, [a, b], [yy - 0.02, yy + 0.02], [-0.03, 0.028], m);
    }
    for (x, sg) in [(a, -1.0f32), (b, 1.0)] {
        k.quad_uv([f.at(x, y, 0.0), f.at(x, y, out - 0.05), f.at(x, y + h, out - 0.05), f.at(x, y + h, 0.0)], [[0.0, 0.0], [out, 0.0], [out, h], [0.0, h]], f.t * sg, &boards, [0.9; 4]);
    }
    for x in [a + 0.15, b - 0.15] {
        k.beam(f.at(x, y - 0.1, out - 0.1), f.at(x, y - 0.7, 0.0), f.t, 0.12, 0.12, m);
    }
}

/// Mud-brick houses: battered walls, small openings, beam ends, a roof terrace with a stair and a shade.
fn mud_house(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.shutter = None;
    let up = r.chance(0.6) && c.d > 6.0;
    let m = c.whole(Roof::Flat).parapet(0.7);
    mass(k, &st, s, &m, r);
    let top = m.top();
    let beam = Mat::new(M_WOOD, [0.36, 0.26, 0.17]);
    for i in [0usize, 2] {
        let (f, len) = m.walls()[i];
        let n = (len / 0.95).round() as usize;
        for j in 0..n {
            let u = (j as f32 + 0.5) * len / n as f32;
            lathe_beam(k, f.at(u, top - 0.18, 0.0), f.n, 0.075, 0.32, &beam);
        }
    }
    if up {
        let zz = [c.z[1] - c.d * 0.45, c.z[1] - 0.02];
        let xx = if r.chance(0.5) { [c.x[0] + 0.02, c.x[0] + c.w * 0.55] } else { [c.x[1] - c.w * 0.55, c.x[1] - 0.02] };
        let mut us = st.clone();
        us.bay = 2.4;
        let um = Mass::new(xx, zz, 1, 2.5, Roof::Flat).up(top).parapet(0.45);
        mass(k, &us, s, &um, r);
        // reed shade on poles over the front of the terrace
        let (px, pz) = ([xx[0] + 0.2, xx[1] - 0.2], [zz[0] - (c.d * 0.28).min(2.6), zz[0]]);
        for x in px {
            column(k, Vec3::new(x, 0.0, pz[0]), 0.05, top, top + 2.1, 2, &beam);
        }
        cuboid(k, [px[0] - 0.2, px[1] + 0.2], [top + 2.1, top + 2.2], [pz[0] - 0.2, pz[1]], &Mat::new(M_THATCH, [0.62, 0.52, 0.32]));
    }
    entrance(k, &st, s, c.z[0]);
}

/// A round pole end sticking out of a wall.
fn lathe_beam(k: &mut Kb, p: Vec3, n: Vec3, r: f32, l: f32, m: &Mat) {
    let t = Vec3::Y.cross(n).normalize();
    k.obox(p + n * l * 0.5, [n, Vec3::Y, t], Vec3::new(l * 0.5, r, r), m);
}

/// East Asian halls: a stone terrace, red or dark columns under deep sweeping eaves, a second roof on great halls.
fn asian_hall(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.asian = true;
    st.wall = WallKind::HalfTimber;
    let red = r.chance(0.6);
    let wood = Mat::new(M_WOOD, if red { [0.45, 0.14, 0.1] } else { [0.26, 0.18, 0.12] });
    st.trim = wood;
    st.sash = Sash::Shoji;
    st.wall_mat = Mat::new(M_PLASTER, [0.88, 0.85, 0.78]);
    let base = Mat::new(M_STONE, [0.62, 0.6, 0.56]);
    let by = 0.75;
    cuboid(k, [c.x[0], c.x[1]], [-s.plinth.max(0.3), by], [c.z[0] + 1.4, c.z[1]], &base);
    cuboid(k, [c.x[0] - 0.12, c.x[1] + 0.12], [by - 0.16, by + 0.02], [c.z[0] + 1.28, c.z[1] + 0.12], &st.sill);
    let ver = (c.w * 0.11).clamp(1.3, 2.4);
    let (hx, hz) = ([c.x[0] + ver + 0.3, c.x[1] - ver - 0.3], [c.z[0] + 1.6 + ver, c.z[1] - ver - 0.3]);
    let h = by + (c.body * 0.55).clamp(3.0, 6.0);
    st.bay = 2.6;
    st.win_w = 2.0;
    st.win_h = (h - by) * 0.55;
    st.sill_h = 0.5;
    let m = Mass { y0: by, ..Mass::new(hx, hz, 1, h - by, Roof::None) }.faces([Fa::Win, Fa::Win, Fa::Blind, Fa::Win]);
    let mut f0 = m.clone();
    f0.faces[0] = Fa::Skip;
    mass(k, &st, s, &f0, r);
    // the front is all doors
    let (f, len) = m.walls()[0];
    let (cs, bw) = bays(len, 2.6, true);
    let ops: Vec<Op> = cs.iter().map(|u| if (u - len * 0.5).abs() < 0.1 { Op::new(K::Door, *u, (bw - 0.5).min(2.0), by, (h - by) * 0.75) } else { Op::new(K::Win, *u, bw - 0.4, by + 0.35, (h - by) * 0.75 - 0.35) }).collect();
    wall(k, &st, &f, len, by, h, &ops, &st.wall_mat);
    timber_frame(k, &st, &m, &f, len);
    // veranda columns with brackets
    let (ox, oz) = ([hx[0] - ver + 0.25, hx[1] + ver - 0.25], [hz[0] - ver + 0.25, hz[1] + ver - 0.25]);
    let eave = h - 0.25;
    for (g, l) in walls_of(ox[0], ox[1], oz[0], oz[1]) {
        let n = (l / 3.0).round().max(2.0) as usize;
        for i in 0..n {
            let p = g.at(l * i as f32 / n as f32, 0.0, 0.0);
            lathe(k, p, &[(0.26, by), (0.26, by + 0.15), (0.16, by + 0.16), (0.15, eave - 0.3)], 10, 0.0, true, true, &wood);
            // bracket set
            for (w, y) in [(0.24, eave - 0.3), (0.42, eave - 0.12)] {
                cuboid(k, [p.x - w, p.x + w], [y, y + 0.14], [p.z - 0.09, p.z + 0.09], &wood);
                cuboid(k, [p.x - 0.09, p.x + 0.09], [y + 0.002, y + 0.142], [p.z - w, p.z + w], &wood);
            }
        }
        cuboid_on(k, &g, [-0.1, l + 0.1], [eave + 0.02, eave + 0.24], [-0.1, 0.1], &wood);
    }
    let big = c.w > 13.0;
    let mut rs = st.clone();
    let rise = (c.w.min(c.d) * 0.34).min(6.0);
    if big {
        // skirt roof, a band of lattice, then the main roof
        skirt_roof(k, &rs, ox, oz, eave + 0.3, 1.1, 1.3, 1.5);
        let i = 1.4;
        let (ux, uz) = ([ox[0] + i, ox[1] - i], [oz[0] + i, oz[1] - i]);
        let y = eave + 1.2;
        for (g, l) in walls_of(ux[0], ux[1], uz[0], uz[1]) {
            panel(k, &g, [0.0, l], [y - 0.4, y + 1.5], 0.0, &st.wall_mat);
            let n = (l / 0.5) as usize;
            for q in 0..=n {
                let u = l * q as f32 / n as f32;
                bar(k, &g, [(u - 0.05).max(0.0), (u + 0.05).min(l)], [y, y + 1.4], [0.0, 0.06], &wood);
            }
            slab(k, &g, [-0.05, l + 0.05], [y + 1.3, y + 1.5], [0.0, 0.2], &wood);
        }
        rs.overhang = 1.6;
        asian_roof(k, &rs, ux, uz, y + 1.5, rise, 1.5, true);
    } else {
        asian_roof(k, &rs, ox, oz, eave + 0.24, rise, 1.1, true);
    }
    let sf = Fr::new(Vec3::new(c.x[0], 0.0, c.z[0] + 1.4), Vec3::X);
    let mut es = st.clone();
    es.sill = base;
    es.age = Age::Modern;
    steps(k, &es, &sf, c.w * 0.5, 2.6, by - 0.17, by - 0.17 + st.door_drop);
}

/// A ring of tiled roof round a wall: the lower eaves of double-roofed halls and pagodas.
#[allow(clippy::too_many_arguments)]
fn skirt_roof(k: &mut Kb, st: &Style, x: [f32; 2], z: [f32; 2], y: f32, rise: f32, out: f32, inn: f32) {
    let rm = st.roof_mat;
    let under = Mat::new(M_WOOD, [0.36, 0.2, 0.14]);
    let lift = 0.35f32.min(out * 0.4);
    for (f, len) in walls_of(x[0], x[1], z[0], z[1]) {
        let n = 6usize;
        let p = |i: usize, v: f32| {
            let s = i as f32 / n as f32;
            let d = out + (-inn - out) * v;
            let u = -d + (len + 2.0 * d) * s;
            let c = (2.0 * s - 1.0).abs().powi(4) * (1.0 - v).powi(2);
            f.at(u, y - 0.15 + rise * (0.5 * v + 0.5 * v * v) + lift * c, d)
        };
        for i in 0..n {
            for (a, b) in [(0.0, 0.5), (0.5, 1.0)] {
                let q = [p(i, a), p(i + 1, a), p(i + 1, b), p(i, b)];
                let nn = (q[1] - q[0]).cross(q[3] - q[0]).normalize_or(Vec3::Y);
                let nn = if nn.y < 0.0 { -nn } else { nn };
                let w = out + inn;
                k.quad_uv(q, [[(q[0] - f.o).dot(f.t), a * w], [(q[1] - f.o).dot(f.t), a * w], [(q[2] - f.o).dot(f.t), b * w], [(q[3] - f.o).dot(f.t), b * w]], nn, &rm, [1.0; 4]);
            }
            let (a, b) = (p(i, 0.0), p(i + 1, 0.0));
            let dn = -Vec3::Y * 0.16;
            k.quad_uv([a, b, b + dn, a + dn], [[0.0, 0.0], [1.0, 0.0], [1.0, 0.16], [0.0, 0.16]], f.n, &Mat { layer: rm.layer | 8, ..rm }, [1.0; 4]);
            let bk = |q: Vec3| {
                let u = f.u_of(q).clamp(0.0, len);
                f.at(u, y - 0.05, 0.0)
            };
            k.quad_uv([a + dn, b + dn, bk(b), bk(a)], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], (-Vec3::Y + f.n * 0.3).normalize(), &under, [0.6, 0.6, 0.4, 0.4]);
        }
        for (a, b) in [(0.0, 0.5), (0.5, 1.0)] {
            ridge_cap(k, p(0, a) + Vec3::Y * 0.05, p(0, b) + Vec3::Y * 0.05, &rm, 0.1);
        }
    }
}

/// A pagoda: storeys shrinking upwards, each with columns, a balcony rail and sweeping eaves; a ringed mast on top.
fn pagoda(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.asian = true;
    let wood = Mat::new(M_WOOD, r.pick(&[[0.45, 0.14, 0.1], [0.3, 0.2, 0.13]]));
    let n = c.floors.clamp(3, 9);
    let w0 = c.w.min(c.d);
    let base = Mat::new(M_STONE, [0.62, 0.6, 0.56]);
    square(k, Vec3::ZERO, &[(w0 * 0.5, -s.plinth.max(0.3)), (w0 * 0.5, 0.5), (w0 * 0.46, 0.5), (w0 * 0.46, 0.95)], true, &base);
    let mut y = 0.95;
    let sh = (c.body - 1.0) / n as f32;
    let taper = s.p("taper", 0.7);
    for i in 0..n {
        let t = i as f32 / (n - 1) as f32;
        let hw = w0 * 0.3 * (1.0 - (1.0 - taper) * t);
        let wh = sh * 0.62;
        for (q, (f, len)) in walls_of(-hw, hw, -hw, hw).iter().enumerate() {
            let mid = if i == 0 && q == 0 { Op::new(K::Door, len * 0.5, len * 0.28, y, wh * 0.82) } else { Op::new(K::Win, len * 0.5, len * 0.26, y + wh * 0.18, wh * 0.6) };
            let mut ws = st.clone();
            ws.surround = Trim::None;
            if i > 0 {
                // down behind the ridge of the roof below
                panel(k, f, [0.0, *len], [y - 0.4, y], 0.0, &wood);
            }
            wall(k, &ws, f, *len, y, y + wh, &[mid, Op::new(K::Win, len * 0.18, len * 0.16, y + wh * 0.3, wh * 0.42), Op::new(K::Win, len * 0.82, len * 0.16, y + wh * 0.3, wh * 0.42)], &st.wall_mat);
            for u in [0.03, 0.33, 0.67, 0.97] {
                bar(k, f, [len * u - 0.13, len * u + 0.13], [y, y + wh], [0.0, 0.14], &wood);
            }
            let e = if q % 2 == 0 { 1.0 } else { 0.0 };
            cuboid_on(k, f, [-0.2 * e, len + 0.2 * e], [y + wh - 0.22, y + wh], [0.0, 0.2], &wood);
            cuboid_on(k, f, [-0.45 * e, len + 0.45 * e], [y + wh, y + wh + 0.18], [0.0, 0.45], &wood);
            if i > 0 {
                cuboid_on(k, f, [-0.5, len + 0.5], [y + 0.5, y + 0.58], [0.42, 0.5], &wood);
                let nb = (len / 0.7) as usize;
                for j in 0..=nb {
                    let u = -0.45 + (len + 0.9) * j as f32 / nb as f32;
                    cuboid_on(k, f, [u - 0.03, u + 0.03], [y - 0.15, y + 0.5], [0.43, 0.49], &wood);
                }
            }
        }
        let out = w0 * 0.17;
        if i + 1 < n {
            let next = w0 * 0.3 * (1.0 - (1.0 - taper) * (i + 1) as f32 / (n - 1) as f32);
            skirt_roof(k, &st, [-hw, hw], [-hw, hw], y + wh + 0.2, sh * 0.34, out, hw - next + 0.02);
        } else {
            let mut rs = st.clone();
            rs.overhang = out;
            asian_roof(k, &rs, [-hw, hw], [-hw, hw], y + wh + 0.2, hw * 0.9, out, false);
            y += wh + hw * 0.85;
        }
        if i + 1 < n {
            y += sh;
        }
    }
    let gold = Mat::new(M_METAL, [0.7, 0.55, 0.25]);
    let mh = (c.body * 0.2).min(9.0);
    lathe(k, Vec3::ZERO, &[(0.45, y - 0.2), (0.45, y + 0.4), (0.09, y + 0.5), (0.07, y + mh)], 8, 0.0, true, true, &gold);
    for i in 0..7 {
        let yy = y + 0.9 + i as f32 * mh * 0.09;
        let q = 0.5 - i as f32 * 0.035;
        lathe(k, Vec3::ZERO, &[(0.06, yy), (q, yy), (q, yy + 0.09), (0.06, yy + 0.09)], 10, 0.0, false, false, &gold);
    }
    entrance(k, &st, s, -w0 * 0.5);
}

/// Machiya and minka: lattice fronts, a lean-to eave over the ground floor, slatted low upper storey, thatch on farmhouses.
fn asian_house(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let st = c.st.clone();
    let f = c.front();
    let wood = st.trim;
    let farm = st.roof_mat.id == M_THATCH || c.floors == 1;
    let set = if c.floors > 1 { 0.18 } else { 0.0 }; // (more, and the lamps of the rooms behind it would hang outside)
    let fh = c.fh;
    let ver = if farm && c.w > 5.0 { 1.0 } else { 0.0 };
    // ground floor
    let mut faces = [Fa::Skip, Fa::Win, Fa::Win, Fa::Win];
    if st.party {
        faces[1] = Fa::Blind;
        faces[3] = Fa::Blind;
    }
    let g = Mass::new(c.x, [c.z[0] + ver, c.z[1]], 1, fh, Roof::None).faces(faces);
    mass(k, &st, s, &g, r);
    // walls without windows wear charred boards against the rain, up to a man's height or to the eaves
    let boards = Mat::new(M_TIMBER, r.pick(&[[0.17, 0.14, 0.12], [0.3, 0.24, 0.18], [0.36, 0.32, 0.27]])).layer(1);
    let high = if r.chance(0.5) { fh - 0.14 } else { (fh * 0.62).min(1.9) };
    for (i, (w, len)) in g.walls().into_iter().enumerate() {
        if g.faces[i] != Fa::Blind || len < 1.0 {
            continue;
        }
        slab(k, &w, [0.06, len - 0.06], [0.1, high], [0.0, 0.065], &boards);
        slab(k, &w, [0.03, len - 0.03], [high, high + 0.05], [0.0, 0.11], &wood);
        let n = (len / 0.45).round().clamp(2.0, 30.0) as usize;
        for j in 0..=n {
            let u = 0.09 + (len - 0.18) * j as f32 / n as f32;
            bar(k, &w, [u - 0.018, u + 0.018], [0.1, high], [0.065, 0.09], &wood);
        }
    }
    let gf = f.shift(0.0, -ver);
    let u0 = c.w * 0.5;
    let mut ops = vec![Op::new(K::Door, u0, 1.5f32.min(c.w * 0.3), 0.0, 2.05)];
    for (a, b) in [(0.25, u0 - 0.95), (u0 + 0.95, c.w - 0.25)] {
        if b - a > 0.7 {
            ops.push(Op::new(K::Win, (a + b) * 0.5, b - a, if farm { 0.15 } else { 0.4 }, if farm { 1.95 } else { 1.75 }));
        }
    }
    wall(k, &st, &gf, c.w, 0.0, fh, &ops, &st.wall_mat);
    let lattice = |k: &mut Kb, f: &Fr, u: [f32; 2], y: [f32; 2], step: f32| {
        let n = ((u[1] - u[0]) / step).round().max(2.0) as usize;
        for i in 0..=n {
            let x = u[0] + (u[1] - u[0]) * i as f32 / n as f32;
            bar(k, f, [x - 0.02, x + 0.02], y, [0.02, 0.09], &wood);
        }
        for q in [y[0], y[1] - 0.06] {
            slab(k, f, u, [q, q + 0.06], [0.0, 0.1], &wood);
        }
    };
    slab(k, &gf, [0.0, c.w], [fh - 0.4, fh - 0.2], [0.0, 0.08], &wood);
    for u in [0.08, u0 - 0.85, u0 + 0.85, c.w - 0.08] {
        bar(k, &gf, [u - 0.08, u + 0.08], [0.0, fh - 0.2], [0.0, 0.07], &wood);
    }
    // (each house its own lattice: fine or coarse, over the whole window or its upper part with boards below)
    let step = r.range(0.085, 0.17);
    let low = if r.chance(0.35) { 0.55 } else { 0.0 };
    if !farm {
        for o in &ops[1..] {
            if low > 0.0 {
                slab(k, &gf, [o.u0, o.u1], [o.y0, o.y0 + low], [0.0, 0.05], &boards);
            }
            lattice(k, &gf, [o.u0, o.u1], [o.y0 + low, o.y1], step);
        }
    }
    let (sf, _) = eaves_mats(&st);
    if c.floors > 1 {
        let ut = c.floors as f32 * fh - 0.3;
        let mut uf = faces;
        uf[0] = Fa::Skip;
        let um = Mass { fh: (ut - fh) / (c.floors - 1) as f32, ..Mass::new(c.x, [c.z[0] + set, c.z[1]], c.floors - 1, fh, Roof::Gable) }.up(fh).faces(uf).ridge_x(true).rise((c.d - set).min(12.0) * 0.5 * 0.42);
        // deep machiya: the ridge runs along the street over the front range, a second behind
        if c.d > 9.0 {
            let zm = c.z[0] + set + (c.d - set) * 0.52;
            let mut a = um.clone();
            a.z[1] = zm;
            a.rise = (zm - a.z[0]) * 0.5 * 0.45;
            let mut b = um.clone();
            b.z[0] = zm;
            b.faces[0] = Fa::Skip;
            b.rise = (c.z[1] - zm) * 0.5 * 0.45;
            mass(k, &st, s, &a, r);
            mass(k, &st, s, &b, r);
        } else {
            mass(k, &st, s, &um, r);
        }
        let hf = f.shift(0.0, -set);
        // mushiko-mado: plaster front with slatted slots
        let (a, b) = (0.5, c.w - 0.5);
        let (w0, w1) = (fh + 0.75, (um.top() - 0.6).max(fh + 1.25));
        match r.f() {
            // one long slot, two or three short ones with plaster between, or paper screens behind a rail
            v if v < 0.4 => {
                wall(k, &st, &hf, c.w, fh, um.top(), &[Op::new(K::Win, u0, b - a, w0, w1 - w0)], &st.wall_mat);
                lattice(k, &hf, [a, b], [w0, w1], 0.14);
            }
            v if v < 0.72 => {
                let n = ((b - a) / 2.2).round().max(2.0) as usize;
                let bw = (b - a) / n as f32;
                let ops: Vec<Op> = (0..n).map(|i| Op::new(K::Win, a + bw * (i as f32 + 0.5), bw * 0.68, w0 + 0.08, w1 - w0 - 0.16)).collect();
                wall(k, &st, &hf, c.w, fh, um.top(), &ops, &st.wall_mat);
                for o in &ops {
                    lattice(k, &hf, [o.u0, o.u1], [o.y0, o.y1], step);
                }
            }
            _ => {
                let n = ((b - a) / 1.8).round().max(1.0) as usize;
                let bw = (b - a) / n as f32;
                let ops: Vec<Op> = (0..n).map(|i| Op::new(K::Win, a + bw * (i as f32 + 0.5), bw - 0.12, w0 - 0.1, w1 - w0 + 0.1)).collect();
                wall(k, &st, &hf, c.w, fh, um.top(), &ops, &st.wall_mat);
                for y in [w0 + 0.12, w0 + 0.36] {
                    slab(k, &hf, [a, b], [y, y + 0.05], [0.12, 0.17], &wood);
                }
                for i in 0..=n * 2 {
                    let u = a + (b - a) * i as f32 / (n * 2) as f32;
                    bar(k, &hf, [u - 0.025, u + 0.025], [w0 - 0.1, w0 + 0.41], [0.12, 0.17], &wood);
                }
            }
        }
        let out = r.range(0.7, 1.05);
        let (y0, y1) = (fh - 0.25, fh + 0.35);
        roof_plane(k, f.at(-0.05, y0, out), f.at(c.w + 0.05, y0, out), f.at(c.w + 0.05, y1, -set), f.at(-0.05, y1, -set), 0.1, &st.roof_mat, &sf, &wood);
        // shop curtain and lantern
        // (houses where nobody sells anything have neither, and no two shops hang them alike)
        let sells = s.category == "commercial" || r.chance(0.25);
        if sells && r.chance(0.8) {
            let cloth = Mat::new(M_PAINT, r.pick(&[[0.12, 0.17, 0.34], [0.45, 0.12, 0.1], [0.85, 0.82, 0.74], [0.3, 0.24, 0.15], [0.16, 0.26, 0.2], [0.33, 0.18, 0.32]])).layer(COAT);
            // short over the door, long to the knee, or one row along the whole front
            let (u, y) = match r.f() {
                v if v < 0.5 => ([u0 - 0.72, u0 + 0.72], [r.range(1.35, 1.55), 2.0]),
                v if v < 0.75 => ([u0 - 0.6, u0 + 0.6], [r.range(0.75, 1.0), 2.0]),
                _ => ([0.3, c.w - 0.3], [2.0, 2.3f32.min(fh - 0.42).max(2.15)]),
            };
            let n = ((u[1] - u[0]) / r.range(0.34, 0.6)).round().max(2.0);
            let w = (u[1] - u[0]) / n;
            for i in 0..n as usize {
                let a = u[0] + i as f32 * w;
                cuboid_on(k, &gf, [a, a + w - 0.03], y, [0.1, 0.12], &cloth);
            }
        }
        if sells && r.chance(0.55) {
            // round or long lamps of oiled paper, white or red, one or a pair, under the edge of the eave
            let paper = Mat::new(M_PAINT, r.pick(&[[0.92, 0.85, 0.68], [0.9, 0.84, 0.72], [0.62, 0.13, 0.08]])).layer(COAT);
            let (rad, tall) = r.pick(&[(0.2, 0.3), (0.15, 0.5), (0.24, 0.62), (0.13, 0.26)]);
            let top = (fh - 0.38 - r.range(0.0, 0.3)).max(1.95 + tall * 0.5);
            let side = if r.chance(0.5) { 1.0 } else { -1.0 };
            let e = r.range(0.95, 1.35).min(u0 - 0.3);
            let both = r.chance(0.3);
            for q in [side, -side].into_iter().take(1 + both as usize) {
                let p = f.at(u0 + e * q, 0.0, out * 0.5);
                lathe(k, p, &[(rad * 0.5, top - tall), (rad * 0.92, top - tall * 0.8), (rad, top - tall * 0.5), (rad * 0.92, top - tall * 0.2), (rad * 0.5, top)], 10, 0.0, true, true, &paper);
                lathe(k, p, &[(rad * 0.52, top), (rad * 0.52, top + 0.03), (0.012, top + 0.031), (0.012, fh)], 6, 0.0, false, false, &wood);
            }
        }
    } else {
        // engawa: a boarded veranda under the thatch
        cuboid(k, [c.x[0] + 0.2, c.x[1] - 0.2], [0.05, 0.42], [c.z[0], c.z[0] + ver], &Mat::new(M_WOOD, [0.44, 0.33, 0.22]));
        for i in 0..5 {
            let u = 0.3 + (c.w - 0.6) * i as f32 / 4.0;
            if (u - u0).abs() > 0.8 {
                bar(k, &f.shift(0.0, -0.18), [u - 0.06, u + 0.06], [0.42, fh], [0.0, 0.12], &wood);
                panel(k, &Fr { o: f.at(u + 0.06, 0.0, -0.18), t: -f.t, n: -f.n }, [0.0, 0.12], [0.42, fh], 0.0, &wood);
            }
        }
        let mut rs = st.clone();
        rs.overhang = 0.7;
        let m = Mass::new(c.x, c.z, 1, fh, Roof::None);
        let rise = (c.w.min(c.d) * 0.5 * if st.roof_mat.id == M_THATCH { 1.1 } else { 0.6 }).min(s.roof_h.max(2.5) * 1.3);
        hip_roof(k, &rs, &m, rise, None);
        let (a, b) = if c.w >= c.d { (Vec3::new(m.x[0] + c.d * 0.5, fh + rise + 0.3, 0.0), Vec3::new(m.x[1] - c.d * 0.5, fh + rise + 0.3, 0.0)) } else { (Vec3::new(0.0, fh + rise + 0.3, m.z[0] + c.w * 0.5), Vec3::new(0.0, fh + rise + 0.3, m.z[1] - c.w * 0.5)) };
        ridge_cap(k, a - (b - a).normalize_or(Vec3::X) * 0.4, b + (b - a).normalize_or(Vec3::X) * 0.4, &Mat { layer: 0, ..rs.roof_mat }, 0.45);
    }
    entrance(k, &st, s, c.z[0] + if farm { 0.0 } else { 0.0 });
}

/// A Hindu temple: stepped terrace, a porch with pyramid roof, and the curved spire over the shrine.
fn shikhara(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.wall = WallKind::Stone;
    st.wall_mat = Mat::tinted(M_STONE);
    st.sill = Mat::new(M_STONE, [0.76, 0.62, 0.46]).layer(2);
    let (hw, hd) = (c.w * 0.5, c.d * 0.5);
    let mut y = 0.0;
    for i in 0..3 {
        let e = i as f32 * 0.4;
        cuboid(k, [-hw + e, hw - e], [if i == 0 { -s.plinth.max(0.3) } else { y - 0.01 }, y + 0.42], [-hd + e + 1.0, hd - e], &st.wall_mat);
        cuboid(k, [-hw + e - 0.08, hw - e + 0.08], [y + 0.32, y + 0.44], [-hd + e + 0.92, hd - e + 0.08], &st.sill);
        y += 0.42;
    }
    let sh = s.p("spire_height_m", 20.0).min(c.w * 2.2).max(8.0);
    let sr = (c.w * 0.32).min(c.d * 0.24);
    let p = Vec3::new(0.0, 0.0, hd - sr - 1.4);
    // shrine: redented walls, bands of mouldings
    let wh = sh * 0.26;
    for (q, e) in [(1.0f32, 0.0f32), (0.72, 0.14), (0.42, 0.26)] {
        let a = sr * q;
        let b = sr * (1.0 + e);
        cuboid(k, [p.x - a, p.x + a], [y, y + wh], [p.z - b, p.z + b], &st.wall_mat);
        if e > 0.0 {
            cuboid(k, [p.x - b, p.x + b], [y, y + wh], [p.z - a, p.z + a], &st.wall_mat);
        }
    }
    for j in 0..4 {
        let yy = y + wh * [0.08, 0.2, 0.86, 0.95][j];
        square(k, p, &[(sr * 1.05, yy), (sr * 1.36, yy), (sr * 1.36, yy + 0.16), (sr * 1.05, yy + 0.16)], true, &st.sill);
    }
    // the spire: ribs of the same curve on each face, a ribbed cushion stone and pot
    let curve = |t: f32| (1.0 - t.powf(2.1)) * 0.78 + 0.22;
    let prof = |f: f32, y0: f32, h: f32| -> Vec<(f32, f32)> { (0..=9).map(|i| { let t = i as f32 / 9.0; (sr * f * curve(t), y0 + h * t) }).collect() };
    let y1 = y + wh;
    let hh = sh - wh;
    square(k, p, &prof(1.0, y1, hh * 0.86), true, &st.wall_mat);
    for (dx, dz) in [(1.0f32, 0.0f32), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        for (f, off, hq) in [(0.66, 0.44, 0.74), (0.42, 0.78, 0.52)] {
            let q = p + Vec3::new(dx, 0.0, dz) * sr * off;
            square(k, q, &prof(f, y1, hh * hq), true, &st.wall_mat);
            lathe(k, q, &[(sr * f * 0.2, y1 + hh * hq), (sr * f * 0.32, y1 + hh * hq + sr * f * 0.1), (0.0, y1 + hh * hq + sr * f * 0.45)], 10, 0.0, true, false, &st.sill);
        }
    }
    for i in 1..9 {
        let t = i as f32 / 9.0;
        let q = sr * curve(t) + 0.05;
        let yy = y1 + hh * 0.86 * t;
        square(k, p, &[(q - 0.1, yy), (q, yy), (q, yy + 0.12), (q - 0.1, yy + 0.12)], true, &st.sill);
    }
    let ty = y1 + hh * 0.86;
    lathe(k, p, &[(sr * 0.16, ty), (sr * 0.2, ty + sr * 0.08), (sr * 0.38, ty + sr * 0.16), (sr * 0.38, ty + sr * 0.26), (sr * 0.14, ty + sr * 0.34), (sr * 0.17, ty + sr * 0.46), (0.03, ty + sr * 0.62), (0.03, ty + sr * 0.95)], 16, 0.0, true, true, &st.sill);
    // mandapa: an open pillared hall with a stepped pyramid roof
    let mz = [-hd + 2.4, p.z - sr * 1.2];
    let mw = sr * 1.12;
    let mh = wh * 0.82;
    let n = ((mz[1] - mz[0]) / 2.2).round().max(2.0) as usize;
    for i in 0..=n {
        for x in [-mw, -mw * 0.38, mw * 0.38, mw] {
            if x.abs() < mw && i > 0 {
                continue;
            }
            column(k, Vec3::new(x, 0.0, mz[0] + 0.3 + (mz[1] - mz[0] - 0.4) * i as f32 / n as f32), 0.26, y, y + mh, 0, &st.sill);
        }
    }
    let g = Fr::new(Vec3::new(-mw, 0.0, mz[1] - 0.6), Vec3::X);
    wall(k, &st, &g, 2.0 * mw, y, y + mh, &[Op::new(K::Door, mw, 1.4, y, mh * 0.7)], &st.wall_mat);
    for (f, len) in [walls_of(-mw, mw, mz[0], mz[1])[1], walls_of(-mw, mw, mz[0], mz[1])[3]] {
        slab(k, &f, [0.0, len], [y, y + 0.8], [-0.2, 0.0], &st.wall_mat);
        panel(k, &Fr { o: f.at(len, 0.0, -0.2), t: -f.t, n: -f.n }, [0.0, len], [y, y + 0.8], 0.0, &st.wall_mat);
        slab(k, &f, [0.0, len], [y + 0.8, y + 0.92], [-0.25, 0.06], &st.sill);
    }
    let steps_n = 6;
    let (cx, cz) = (0.0, (mz[0] + mz[1]) * 0.5);
    let (ax, az) = (mw + 0.55, (mz[1] - mz[0]) * 0.5 + 0.45);
    let rh = sh * 0.34;
    for i in 0..steps_n {
        let t = 1.0 - i as f32 / steps_n as f32 * 0.86;
        let yy = y + mh + rh * i as f32 / steps_n as f32;
        cuboid(k, [cx - ax * t, cx + ax * t], [yy, yy + rh / steps_n as f32 * 0.7], [cz - az * t, cz + az * t], &st.wall_mat);
        cuboid(k, [cx - ax * t + 0.2, cx + ax * t - 0.2], [yy + rh / steps_n as f32 * 0.7, yy + rh / steps_n as f32], [cz - az * t + 0.2, cz + az * t - 0.2], &st.sill);
    }
    lathe(k, Vec3::new(cx, 0.0, cz), &[(0.5, y + mh + rh), (0.75, y + mh + rh + 0.3), (0.3, y + mh + rh + 0.6), (0.0, y + mh + rh + 1.3)], 12, 0.0, true, false, &st.sill);
    let f = Fr::new(Vec3::new(-hw, 0.0, -hd + 1.8), Vec3::X);
    let mut es = st.clone();
    es.age = Age::Modern;
    steps(k, &es, &f, hw, c.w * 0.3, y - 0.17, y - 0.17 + st.door_drop);
    let _ = r;
}

// ---------------------------------------------------------------- arenas and landmarks

/// Stadiums, arenas and amphitheatres: an oval bowl of terraces round the field, an outer wall of arches or
/// raking frames, and a roof ring (or a whole roof on an indoor arena).
fn bowl(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.lite = true;
    let ancient = matches!(s.era.as_str(), "ancient" | "medieval");
    let half = s.form == "half_bowl";
    let arena = s.form == "arena";
    let h = if half { c.body } else { c.body.min(c.w * 0.3) }.max(6.0);
    let (a, b) = (c.w * 0.5, c.d * 0.5);
    let frac = s.p("arena_fraction", if arena { 0.46 } else { 0.58 });
    let n = 48usize;
    // a rounded rectangle for modern grounds, an ellipse for ancient ones
    let e = if ancient || half { 1.0f32 } else { 0.72 };
    let dir = |i: usize| {
        let t = i as f32 / n as f32 * TAU;
        let (cx, sz) = (t.cos(), t.sin());
        (cx.abs().powf(e) * cx.signum(), sz.abs().powf(e) * sz.signum())
    };
    let pt = |i: usize, f: f32, y: f32| {
        let (x, z) = dir(i % n);
        Vec3::new(x * a * f, y, z * b * f)
    };
    let skip = |i: usize| half && dir(i).1 + dir((i + 1) % n).1 < -0.35;
    let field = if ancient { Mat::new(M_DIRT, [0.76, 0.66, 0.48]) } else { Mat::new(M_GRASS, [0.3, 0.5, 0.25]) };
    let conc = if ancient { st.wall_mat } else { Mat::new(M_CONCRETE, [0.66, 0.65, 0.62]) };
    for i in 0..n {
        k.tri_uv([Vec3::Y * 0.15, pt(i, frac, 0.15), pt(i + 1, frac, 0.15)], [[0.0, 0.0], [pt(i, frac, 0.0).x, pt(i, frac, 0.0).z], [pt(i + 1, frac, 0.0).x, pt(i + 1, frac, 0.0).z]], Vec3::Y, &field);
    }
    if !ancient && !arena {
        // the pitch markings
        let wm = Mat::new(M_PAINT, [0.92, 0.93, 0.9]);
        let (px, pz) = (a * frac * 0.72, b * frac * 0.78);
        for (x, z) in [([-px, px], [-pz, -pz + 0.25]), ([-px, px], [pz - 0.25, pz]), ([-px, -px + 0.25], [-pz, pz]), ([px - 0.25, px], [-pz, pz]), ([-px, px], [-0.12, 0.12])] {
            cuboid(k, x, [0.15, 0.18], z, &wm);
        }
        ring(k, Vec3::Y * 0.15, Vec3::X, -Vec3::Z, Vec3::Y, px * 0.28, 0.2, 0.03, 24, &wm);
    }
    // terraces: riser and tread per row, seats in colour with gangways
    let rows = ((h / 0.75) as usize).clamp(8, 22);
    let seat = r.pick(&[[0.14, 0.27, 0.55], [0.6, 0.1, 0.1], [0.15, 0.4, 0.25], [0.75, 0.55, 0.1]]);
    let seat = if ancient { conc } else { Mat::new(M_PAINT, seat) };
    let top_f = if ancient { 0.93 } else { 0.9 };
    let rise_of = |t: f32| 1.4 + (h - 1.4) * (0.75 * t + 0.25 * t * t);
    let nrm = |i: usize, s: f32| {
        let m = (pt(i, 1.0, 0.0) + pt(i + 1, 1.0, 0.0)) * 0.5;
        Vec3::new(m.x * b / a, 0.0, m.z * a / b).normalize_or(Vec3::X) * s
    };
    for i in 0..n {
        if skip(i) {
            continue;
        }
        let aisle = !ancient && i % 6 == 0;
        for q in 0..rows {
            let (t0, t1) = (q as f32 / rows as f32, (q + 1) as f32 / rows as f32);
            let (f0, f1) = (frac + (top_f - frac) * t0, frac + (top_f - frac) * t1);
            let (y0, y1) = (if q == 0 { 0.0 } else { rise_of(t0) }, rise_of(t1));
            let l = (pt(i, f0, 0.0) - pt(i + 1, f0, 0.0)).length();
            k.quad_uv([pt(i, f0, y0), pt(i + 1, f0, y0), pt(i + 1, f0, y1), pt(i, f0, y1)], [[0.0, y0], [l, y0], [l, y1], [0.0, y1]], nrm(i, -1.0), if q == 0 || aisle { &conc } else { &seat }, [0.8; 4]);
            k.quad_uv([pt(i, f0, y1), pt(i + 1, f0, y1), pt(i + 1, f1, y1), pt(i, f1, y1)], [[0.0, 0.0], [l, 0.0], [l, 0.8], [0.0, 0.8]], Vec3::Y, &conc, [0.95; 4]);
        }
    }
    if half {
        for i in 0..n {
            let (a, b) = (skip(i), skip((i + 1) % n));
            if a == b {
                continue;
            }
            // close the cut end of the seating where the ring stops
            let j = i + 1;
            let across = pt(j + 1, 1.0, 0.0) - pt(j, 1.0, 0.0);
            let out = if b { across } else { -across };
            for q in 0..rows {
                let (t0, t1) = (q as f32 / rows as f32, (q + 1) as f32 / rows as f32);
                let (f0, f1, y1) = (frac + (top_f - frac) * t0, if q + 1 == rows { 1.0 } else { frac + (top_f - frac) * t1 }, rise_of(t1));
                let v = [pt(j, f0, 0.0), pt(j, f1, 0.0), pt(j, f1, y1), pt(j, f0, y1)];
                let nn = (v[1] - v[0]).cross(Vec3::Y).normalize_or(Vec3::X);
                let nn = if nn.dot(out) < 0.0 { -nn } else { nn };
                k.quad_uv(v, v.map(|p| [p.length(), p.y]), nn, &conc, [0.85; 4]);
            }
        }
    }
    // outer wall
    let floors = if half { 1 } else { (h / if ancient { 8.0 } else { 5.0 }).round().clamp(1.0, 4.0) as u32 };
    let wh = h + if ancient { 1.2 } else { 1.0 };
    let fh = wh / floors as f32;
    for i in 0..n {
        if skip(i) {
            continue;
        }
        let (p, q) = (pt(i, 1.0, 0.0), pt(i + 1, 1.0, 0.0));
        let l = (q - p).length();
        let mut f = Fr::new(p, (q - p) / l);
        if f.n.dot(p + q) < 0.0 {
            f = Fr::new(q, (p - q) / l);
        }
        let mut ops = vec![];
        // the entrance arch on the axis is at the front
        let gate = (i as i32 - (n * 3 / 4) as i32).abs() <= 1 && !half;
        for fl in 0..floors {
            let y = fl as f32 * fh;
            if ancient {
                ops.push(Op { hood: 9, ..Op::new(K::Void(1.0), l * 0.5, l * 0.6, y + if fl == 0 { 0.05 } else { 0.9 }, fh * if fl == 0 { 0.74 } else { 0.62 }) }.arched(1.0, false));
            } else if fl == 0 {
                ops.push(Op { hood: 9, ..Op::new(if gate { K::GlassDoor } else { K::Strip }, l * 0.5, l * 0.84, if gate { 0.0 } else { 0.9 }, if gate { 3.0 } else { (fh - 1.7).min(2.6) }) });
            }
        }
        if ancient || floors < 2 {
            wall(k, &st, &f, l, 0.0, wh, &ops, &conc);
        } else {
            wall(k, &st, &f, l, 0.0, fh, &ops, &conc);
            // modern skin: metal panels over the concourse with an open band
            wall(k, &st, &f, l, fh, wh, &[Op { hood: 9, ..Op::new(K::Strip, l * 0.5, l * 0.98, fh + 0.5, fh - 1.0) }], &Mat { layer: 1, ..Mat::new(M_METAL, [0.72, 0.74, 0.76]) });
            slab(k, &f, [0.0, l], [fh - 0.2, fh + 0.2], [0.0, 0.5], &conc);
        }
        if ancient {
            let g = f.shift(0.0, -1.0);
            for o in &ops {
                panel(k, &g, [o.u0, o.u1], [o.y0, o.y1], 0.0, &Mat::new(M_STONE, [0.3, 0.27, 0.23]));
            }
            for fl in 0..floors {
                let y = fl as f32 * fh;
                slab(k, &f, [0.0, l], [y + fh - 0.7, y + fh - 0.2], [0.0, 0.5], &st.sill);
                bar(k, &f, [0.0, l * 0.1], [y, y + fh - 0.7], [0.0, 0.35], &st.sill);
            }
        } else if i % 2 == 0 {
            // raking frames
            k.beam(f.at(0.0, 0.0, 0.5), f.at(0.0, wh + 1.5, 0.9), f.t, 0.7, 0.5, &conc);
        }
        // the top of the wall back to the terraces
        let (pi, qi) = (pt(i, top_f, wh), pt(i + 1, top_f, wh));
        k.quad_uv([pt(i, 1.0, wh), pt(i + 1, 1.0, wh), qi, pi], [[0.0, 0.0], [l, 0.0], [l, 2.0], [0.0, 2.0]], Vec3::Y, &conc, [1.0; 4]);
        k.quad_uv([pi, qi, pt(i + 1, top_f, h), pt(i, top_f, h)], [[0.0, 0.0], [l, 0.0], [l, 1.0], [0.0, 1.0]], nrm(i, -1.0), &conc, [0.9; 4]);
    }
    if ancient {
        if half {
            // the stage building closes the open side
            let z = -b * 0.62;
            let f = Fr::new(Vec3::new(-a * 0.6, 0.0, z), Vec3::X);
            let m = Mass::new([-a * 0.6, a * 0.6], [z, z + b * 0.16], 1, (h * 0.5).min(8.0), Roof::Flat).faces([Fa::Front, Fa::Blind, Fa::Win, Fa::Blind]).parapet(0.5);
            let mut ss = st.clone();
            ss.arch = 1.0;
            ss.pointed = false;
            mass(k, &ss, s, &m, r);
            for i in 0..=8 {
                column(k, f.at(a * 1.2 * i as f32 / 8.0, 0.0, 1.2), 0.35, 0.0, m.top() * 0.8, 1, &st.sill);
            }
            cuboid_on(k, &f, [-0.5, a * 1.2 + 0.5], [m.top() * 0.8, m.top() * 0.9], [0.6, 1.7], &st.sill);
        }
        return;
    }
    let steel = Mat::new(M_METAL, [0.8, 0.81, 0.82]);
    let skin = Mat::new(M_METAL, [0.86, 0.87, 0.88]);
    let ry = h + 5.0;
    if arena {
        // a shallow roof over everything
        for i in 0..n {
            for j in 0..5 {
                let (f0, f1) = (1.02 * (1.0 - j as f32 / 5.0), 1.02 * (1.0 - (j + 1) as f32 / 5.0));
                let y = |f: f32| wh + (c.w * 0.12) * (1.0 - f * f);
                let q = [pt(i, f0, y(f0)), pt(i + 1, f0, y(f0)), pt(i + 1, f1, y(f1)), pt(i, f1, y(f1))];
                let nn = (q[1] - q[0]).cross(q[3] - q[0]).normalize_or(Vec3::Y);
                let nn = if nn.y < 0.0 { -nn } else { nn };
                let m = if i % 4 == 0 { &steel } else { &skin };
                if j == 4 {
                    k.tri_uv([q[0], q[1], q[2]], [[0.0, 0.0], [4.0, 0.0], [2.0, 6.0]], nn, m);
                } else {
                    k.quad_uv(q, [[0.0, 0.0], [4.0, 0.0], [4.0, 6.0], [0.0, 6.0]], nn, m, [1.0; 4]);
                }
            }
            let (p, q) = (pt(i, 1.02, wh), pt(i + 1, 1.02, wh));
            k.quad_uv([p, q, q - Vec3::Y * 1.1, p - Vec3::Y * 1.1], [[0.0, 0.0], [4.0, 0.0], [4.0, 1.1], [0.0, 1.1]], nrm(i, 1.0), &st.accent, [1.0; 4]);
        }
        return;
    }
    // cantilevered roof ring over the stands, with floodlights on the inner edge
    let fi = frac + (1.0 - frac) * 0.25;
    for i in 0..n {
        let top = [pt(i, 1.03, ry - 1.5), pt(i + 1, 1.03, ry - 1.5), pt(i + 1, fi, ry + 0.6), pt(i, fi, ry + 0.6)];
        k.quad_uv(top, [[0.0, 0.0], [8.0, 0.0], [8.0, 20.0], [0.0, 20.0]], Vec3::Y, &skin, [1.0; 4]);
        k.quad_uv(top.map(|p| p - Vec3::Y * 0.7), [[0.0, 0.0], [8.0, 0.0], [8.0, 20.0], [0.0, 20.0]], -Vec3::Y, &Mat::new(M_METAL, [0.6, 0.61, 0.62]), [0.7; 4]);
        for (f, y, sg) in [(1.03, ry - 1.5, 1.0f32), (fi, ry + 0.6, -1.0)] {
            let (p, q) = (pt(i, f, y), pt(i + 1, f, y));
            k.quad_uv([p, q, q - Vec3::Y * 0.7, p - Vec3::Y * 0.7], [[0.0, 0.0], [8.0, 0.0], [8.0, 0.7], [0.0, 0.7]], nrm(i, sg), &st.accent, [1.0; 4]);
        }
        if i % 2 == 0 {
            k.beam(pt(i, 0.99, wh), pt(i, 0.99, ry - 2.0), Vec3::X, 0.4, 0.4, &steel);
            k.beam(pt(i, 1.0, ry - 1.4), pt(i, fi, ry + 0.9), Vec3::Y, 0.35, 0.5, &steel);
        }
        if i % 4 == 0 {
            let p = pt(i, fi + 0.01, ry + 0.6);
            cuboid(k, [p.x - 1.6, p.x + 1.6], [p.y, p.y + 1.0], [p.z - 0.4, p.z + 0.4], &Mat::new(M_PAINT, [0.96, 0.96, 0.9]));
        }
    }
}

/// A motor racing circuit seen as one site: the ribbon of track, kerbs, infield, and the main stand with pits.
fn racetrack(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let tw = s.p("track_width_m", 15.0);
    let (a, b) = (c.w * 0.5 - 14.0, c.d * 0.5 - 40.0);
    let n = 72;
    let p = |i: usize, off: f32| {
        let t = i as f32 / n as f32 * TAU;
        // straights on the long sides and a kink so it is not a plain oval
        let q = 1.0 - 0.12 * (3.0 * t + 0.6).sin().max(0.0);
        let (cx, sz) = (t.cos(), t.sin());
        let e = 0.55f32;
        Vec3::new((a - off) * q * cx.abs().powf(e) * cx.signum(), 0.0, (b - off) * q * sz.abs().powf(e) * sz.signum() + 16.0)
    };
    let tar = Mat::new(M_ROOFING, [0.17, 0.17, 0.18]);
    let green = Mat::new(M_GRASS, [0.3, 0.48, 0.22]);
    cuboid(k, c.x, [-s.plinth.max(0.3), 0.05], c.z, &green);
    for i in 0..n {
        let j = i + 1;
        let kerb = Mat::new(M_PAINT, if i % 2 == 0 { [0.75, 0.12, 0.1] } else { [0.93, 0.92, 0.9] });
        for (o0, o1, y, m) in [(0.0, tw, 0.16, &tar), (-1.0, 0.0, 0.2, &kerb), (tw, tw + 1.0, 0.2, &kerb)] {
            k.quad_uv([p(i, o0) + Vec3::Y * y, p(j, o0) + Vec3::Y * y, p(j, o1) + Vec3::Y * y, p(i, o1) + Vec3::Y * y], [[0.0, 0.0], [10.0, 0.0], [10.0, o1 - o0], [0.0, o1 - o0]], Vec3::Y, m, [1.0; 4]);
        }
        let (q0, q1) = (p(i, -5.0), p(j, -5.0));
        k.beam(q0 + Vec3::Y * 0.5, q1 + Vec3::Y * 0.5, Vec3::Y, 0.25, 1.0, &Mat::new(M_CONCRETE, [0.75, 0.75, 0.73]));
    }
    // the main stand along the front
    let st = &c.st;
    let (sw, h) = ((c.w * 0.5).min(160.0), c.body.max(9.0));
    let f = Fr::new(Vec3::new(-sw * 0.5, 0.0, c.z[0]), Vec3::X);
    let conc = Mat::new(M_CONCRETE, [0.7, 0.69, 0.66]);
    let seat = Mat::new(M_PAINT, r.pick(&[[0.14, 0.27, 0.55], [0.6, 0.1, 0.1]]));
    let deep = 17.0;
    let rows = 14;
    for q in 0..rows {
        let (t0, t1) = (q as f32 / rows as f32, (q + 1) as f32 / rows as f32);
        cuboid_on(k, &f, [0.0, sw], [0.0, 1.0 + h * t0 * 0.8], [-1.0 - deep * (1.0 - t0) + 0.0, -1.0 - deep * (1.0 - t1)], if q % 7 == 0 { &conc } else { &seat });
    }
    wall(k, st, &f, sw, 0.0, h * 0.95, &(0..(sw / 8.0) as usize).map(|i| Op { hood: 9, ..Op::new(if i == (sw / 16.0) as usize { K::GlassDoor } else { K::Strip }, 4.0 + i as f32 * 8.0, 6.0, if i == (sw / 16.0) as usize { 0.0 } else { 1.0 }, 2.8) }).collect::<Vec<_>>(), &conc);
    cuboid_on(k, &f, [0.0, sw], [0.0, h * 0.95], [-1.0, -0.4], &conc);
    let steel = Mat::new(M_METAL, [0.82, 0.83, 0.84]);
    roof_plane(k, f.at(-1.0, h + 3.0, 1.0), f.at(sw + 1.0, h + 3.0, 1.0), f.at(sw + 1.0, h + 5.5, -deep), f.at(-1.0, h + 5.5, -deep), 0.4, &steel, &steel, &st.accent);
    for i in 0..=8 {
        column(k, f.at(0.5 + (sw - 1.0) * i as f32 / 8.0, 0.0, -0.8), 0.3, h * 0.9, h + 3.0, 2, &steel);
    }
}

/// A walled castle: a great keep with turrets, curtain walls with battlements and towers, a twin-towered gate.
fn castle(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.wall = WallKind::Stone;
    st.wall_mat = Mat::tinted(if s.seed % 2 == 0 { M_STONE } else { M_RUBBLE });
    st.shutter = None;
    st.surround = Trim::Lintel;
    st.sash = Sash::Plain;
    st.cornice = 0;
    st.quoins = false;
    st.arch = 1.0;
    st.pointed = false;
    st.win_w = 0.7;
    st.win_h = 1.5;
    st.bay = 4.0;
    st.chimney = false;
    st.reveal = 0.4;
    let sm = st.wall_mat;
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let slate = Mat::new(M_SLATE, [0.34, 0.35, 0.38]);
    let ch = (c.body * 0.55).clamp(5.0, 9.0);
    let t = 1.6f32;
    let dark = Mat::new(M_PAINT, [0.03, 0.03, 0.03]);
    // a round tower with a battered foot, slits, corbelled top
    let tower = |k: &mut Kb, p: Vec3, rr: f32, h: f32, roof: bool| {
        lathe(k, p, &[(rr * 1.25, -s.plinth.max(0.3)), (rr * 1.02, 2.2), (rr, h - 1.2), (rr * 1.16, h - 0.5), (rr * 1.16, h)], 14, 0.0, true, true, &sm);
        let n = 9;
        for i in 0..n {
            let a = i as f32 / n as f32 * TAU;
            let nn = Vec3::new(a.cos(), 0.0, a.sin());
            let f = Fr { o: p + nn * rr * 1.16 - nn.cross(Vec3::Y) * 0.0, t: nn.cross(Vec3::Y), n: nn };
            cuboid_on(k, &f, [-0.36, 0.36], [h - 0.01, h + 0.9], [-0.45, 0.0], &sm);
            if i % 3 == 0 {
                for y in [h * 0.35, h * 0.68] {
                    let g = f.shift(0.0, -rr * 0.16);
                    slab(k, &g, [-0.09, 0.09], [y, y + 1.3], [-0.05, 0.03], &dark);
                }
            }
        }
        if roof {
            lathe(k, p, &[(rr * 0.8, h), (rr * 0.8, h + 1.3), (rr * 1.12, h + 1.3), (rr * 1.12, h + 1.4), (0.0, h + 1.4 + rr * 2.2)], 14, 0.0, false, false, &slate);
        }
    };
    let gate_w = 4.0;
    // curtain walls, thick, with a walk behind the parapet
    for (i, (f, len)) in walls_of(x0 + 0.5, x1 - 0.5, z0 + 0.5, z1 - 0.5).iter().enumerate() {
        let parts = if i == 0 { vec![(0.0, len * 0.5 - gate_w * 0.5 - 1.2), (len * 0.5 + gate_w * 0.5 + 1.2, *len)] } else { vec![(0.0, *len)] };
        for (a, b) in parts {
            cuboid_on(k, f, [a, b], [-s.plinth.max(0.3), ch], [-t, 0.0], &sm);
            cuboid_on(k, f, [a, b], [ch - 0.25, ch], [0.0, 0.12], &st.sill);
            let n = ((b - a) / 1.5).round() as usize;
            for j in 0..n {
                let u = a + (j as f32 + 0.5) * (b - a) / n as f32;
                cuboid_on(k, f, [u - 0.42, u + 0.42], [ch, ch + 1.3], [-0.4, 0.0], &sm);
            }
            cuboid_on(k, f, [a, b], [ch, ch + 0.55], [-0.38, -0.02], &sm);
        }
    }
    for (x, z) in [(x0 + 1.4, z0 + 1.4), (x1 - 1.4, z0 + 1.4), (x1 - 1.4, z1 - 1.4), (x0 + 1.4, z1 - 1.4)] {
        tower(k, Vec3::new(x, 0.0, z), 2.3, ch + 3.2, s.seed % 3 != 0);
    }
    // gatehouse
    let gh = ch + 2.2;
    for x in [-gate_w * 0.5 - 1.5, gate_w * 0.5 + 1.5] {
        tower(k, Vec3::new(x, 0.0, z0 + 1.6), 1.7, gh + 1.0, false);
    }
    let gf = Fr::new(Vec3::new(-gate_w * 0.5 - 0.6, 0.0, z0 + 0.9), Vec3::X);
    let gwid = gate_w + 1.2;
    wall(k, &st, &gf, gwid, 0.0, gh, &[Op { hood: 9, ..Op::new(K::Void(1.0), gwid * 0.5, 3.0, 0.0, 4.4f32.min(gh - 1.5)) }.arched(1.0, false)], &sm);
    let back = gf.shift(0.0, -1.0);
    leaves(k, &st, &back, [gwid * 0.5 - 1.5, gwid * 0.5 + 1.5], [0.0, 4.4f32.min(gh - 1.5)], 0.0);
    // the portcullis hangs half raised in front of the doors
    let iron = Mat::new(M_METAL, [0.14, 0.14, 0.15]);
    for i in 0..7 {
        let u = gwid * 0.5 - 1.4 + i as f32 * 0.467;
        bar(k, &back, [u - 0.04, u + 0.04], [2.6, 4.2f32.min(gh - 1.7)], [0.5, 0.58], &iron);
    }
    for y in [2.8, 3.3, 3.8] {
        bar(k, &back, [gwid * 0.5 - 1.5, gwid * 0.5 + 1.5], [y - 0.04, y + 0.04], [0.49, 0.57], &iron);
    }
    cuboid(k, [gf.o.x, gf.o.x + gwid], [gh, gh + 0.2], [z0 + 0.6, z0 + 4.2], &sm);
    crenels(k, gf.o.x + 0.2, gf.o.x + gwid - 0.2, z0 + 1.1, z0 + 4.0, gh + 0.2, &sm);
    let bk = Fr::new(Vec3::new(gf.o.x + gwid, 0.0, z0 + 4.2), -Vec3::X);
    wall(k, &st, &bk, gwid, 0.0, gh, &[], &sm);
    for (f, len) in [(Fr::new(Vec3::new(gf.o.x + gwid, 0.0, z0 + 0.9), Vec3::Z), 3.3), (Fr::new(Vec3::new(gf.o.x, 0.0, z0 + 4.2), -Vec3::Z), 3.3)] {
        panel(k, &f, [0.0, len], [0.0, gh], 0.0, &sm);
    }
    // the keep, off centre towards the back, with a forebuilding and corner turrets
    let kw = (c.w * 0.42).clamp(7.0, 18.0);
    let kx = [-kw * 0.5, kw * 0.5];
    let kz = [z1 - kw * 0.92 - 4.0, z1 - 4.0];
    let kf = c.floors.max(3) + 1;
    let keep = Mass::new(kx, kz, kf, c.fh, Roof::None).faces([Fa::Front, Fa::Win, Fa::Win, Fa::Win]);
    let mut ks = st.clone();
    ks.graded = false;
    mass(k, &ks, s, &keep, r);
    let kt = keep.top();
    for (f, len) in keep.walls() {
        for u in [0.6, len * 0.5, len - 0.6] {
            if (u - len * 0.5).abs() > 0.5 || f.n.z > -0.5 {
                buttress(k, &st, &f, u, 1.2, 0.5, kt * 0.95);
            }
        }
        cuboid_on(k, &f, [-0.3, len + 0.3], [kt - 0.4, kt + 0.6], [-0.6, 0.3], &sm);
        let n = (len / 1.5).round() as usize;
        for j in 0..n {
            let u = (j as f32 + 0.5) * len / n as f32;
            cuboid_on(k, &f, [u - 0.42, u + 0.42], [kt + 0.6, kt + 1.6], [-0.2, 0.3], &sm);
        }
    }
    k.rect(Vec3::new(kx[0], kt + 0.02, kz[1]), Vec3::X, -Vec3::Z, 0.0, kw, 0.0, kz[1] - kz[0], Vec2::ZERO, &Mat::new(M_PAVING, [0.55, 0.53, 0.48]), [0.9, 0.9]);
    for (x, z) in [(kx[0], kz[0]), (kx[1], kz[0]), (kx[1], kz[1]), (kx[0], kz[1])] {
        square(k, Vec3::new(x, 0.0, z), &[(1.25, 0.0), (1.25, kt + 2.4)], true, &sm);
        square(k, Vec3::new(x, 0.0, z), &[(1.5, kt + 2.4), (0.0, kt + 5.0)], false, &slate);
    }
    // the great hall in the bailey
    let hw = (c.w * 0.5 - 4.0).min(7.0);
    if c.w > 18.0 {
        let mut hs = st.clone();
        hs.overhang = 0.4;
        hs.roof_mat = slate;
        hs.wall_mat = sm;
        let m = Mass::new([x0 + 2.2, x0 + 2.2 + hw * 0.8], [z0 + 5.0, kz[0] - 1.5], 1, ch * 0.72, Roof::Gable).ridge_x(false).rise(hw * 0.5);
        if m.d() > 4.0 {
            mass(k, &hs, s, &m, r);
        }
    }
    entrance(k, &st, s, z0 + 0.9);
}

/// Height of the passage of a gatehouse `h` high to its eaves over a passage `gw` wide.
pub fn gate_head(gw: f32, h: f32) -> f32 {
    (h * 0.52).clamp(3.2, 5.0).max(gw * 0.75).min(h - 0.8)
}

/// A town gate: twin drum towers and a vaulted passage.
fn gatehouse(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.wall_mat = Mat::tinted(M_STONE);
    st.wall = WallKind::Stone;
    st.arch = 1.0;
    st.pointed = c.st.pointed;
    st.sash = Sash::Plain;
    st.shutter = None;
    st.win_w = 0.8;
    st.bay = 2.6;
    let h = c.body;
    // a gate across a street is as wide as the street and stands open
    let street = s.p("gate_w", 0.0);
    let gw = if street > 0.0 { street.min(c.w - 3.0) } else { (c.w * 0.42).clamp(2.8, 4.2) };
    let gh = gate_head(gw, h);
    let tr = ((c.w - gw) * 0.25).max(1.0);
    let f = c.front().shift(0.0, -tr * 0.6);
    let z = c.z[0] + tr * 0.6;
    let mut m = Mass::new(c.x, [z, c.z[1]], c.floors, c.fh, Roof::None);
    m.faces = [Fa::Skip, Fa::Upper, Fa::Skip, Fa::Upper];
    mass(k, &st, s, &m, r);
    let mut ops = vec![Op { hood: 9, ..Op::new(K::Void(1.2), c.w * 0.5, gw, 0.0, gh) }.arched(1.0, st.pointed)];
    for u in [c.w * 0.5 - 0.9, c.w * 0.5 + 0.9] {
        if h - gh > 2.6 {
            ops.push(Op::new(K::Win, u, 0.7, gh + 0.9, 1.4).arched(1.0, st.pointed));
        }
    }
    wall(k, &st, &f, c.w, 0.0, h, &ops, &st.wall_mat);
    if street <= 0.0 {
        leaves(k, &st, &f.shift(0.0, -1.2), [c.w * 0.5 - gw * 0.5, c.w * 0.5 + gw * 0.5], [0.0, gh], 0.0);
    } else {
        // the passage: walls, a boarded ceiling, a portcullis drawn up under it and the leaves folded back
        let (z0, z1) = (z + 0.02, c.z[1] - 0.02);
        for s in [-1.0f32, 1.0] {
            let x = |a: f32, b: f32| if s < 0.0 { [-b, -a] } else { [a, b] };
            cuboid(k, x(gw * 0.5, gw * 0.5 + 0.3), [-0.3, gh], [z0, z1], &st.wall_mat);
            // the leaf stands a little off the wall, so that from the side it reads as a gate swung open
            let (leaf, iron) = (Mat::new(M_TIMBER, [0.42, 0.36, 0.28]), Mat::new(M_PAINT, [0.09, 0.09, 0.1]));
            let (len, a) = ((gw * 0.46).min((z1 - z0) - 1.5), 0.3f32);
            // u runs from the hinge into the passage, n towards its middle
            let hinge = Fr::new(Vec3::new(s * (gw * 0.5 - 0.06), 0.0, z0 + 0.9), Vec3::new(-s * a.sin(), 0.0, a.cos()));
            let hinge = if hinge.n.x * s > 0.0 { Fr { n: -hinge.n, ..hinge } } else { hinge };
            let top = gh * 0.72;
            cuboid_on(k, &hinge, [0.0, len], [0.05, top], [-0.05, 0.05], &leaf);
            for y in [0.14, 0.5, 0.86] {
                cuboid_on(k, &hinge, [0.0, len * 0.92], [top * y - 0.05, top * y + 0.05], [-0.065, 0.065], &iron);
            }
        }
        cuboid(k, [-gw * 0.5 - 0.3, gw * 0.5 + 0.3], [gh, gh + 0.25], [z0, z1], &Mat::new(M_WOOD, [0.32, 0.22, 0.14]));
        let iron = Mat::new(M_METAL, [0.1, 0.1, 0.1]);
        let n = (gw / 0.35) as i32;
        for i in 0..=n {
            let x = -gw * 0.5 + gw * i as f32 / n as f32;
            cuboid(k, [x - 0.03, x + 0.03], [gh * 0.88, gh], [z0 + 0.5, z0 + 0.56], &iron);
        }
        cuboid(k, [-gw * 0.5, gw * 0.5], [gh * 0.93, gh * 0.95], [z0 + 0.49, z0 + 0.57], &iron);
    }
    let b = Fr::new(Vec3::new(c.x[1], 0.0, c.z[1]), -Vec3::X);
    wall(k, &st, &b, c.w, 0.0, h, &ops, &st.wall_mat);
    if street <= 0.0 {
        leaves(k, &st, &b.shift(0.0, -1.2), [c.w * 0.5 - gw * 0.5, c.w * 0.5 + gw * 0.5], [0.0, gh], 0.0);
    }
    for x in [c.x[0] + tr, c.x[1] - tr] {
        let p = Vec3::new(x, 0.0, z);
        lathe(k, p, &[(tr * 1.15, -s.plinth.max(0.3)), (tr, 1.6), (tr * 0.97, h + 0.6), (tr * 1.12, h + 1.1), (tr * 1.12, h + 1.6)], 14, 0.0, true, true, &st.wall_mat);
        for i in 0..8 {
            let a = i as f32 / 8.0 * TAU;
            let nn = Vec3::new(a.cos(), 0.0, a.sin());
            let g = Fr { o: p + nn * tr * 1.12, t: nn.cross(Vec3::Y), n: nn };
            cuboid_on(k, &g, [-0.28, 0.28], [h + 1.59, h + 2.3], [-0.35, 0.0], &st.wall_mat);
        }
    }
    cuboid(k, [c.x[0], c.x[1]], [h, h + 0.25], [z - 0.12, c.z[1] + 0.12], &st.sill);
    crenels(k, c.x[0] + 0.3, c.x[1] - 0.3, z + 0.3, c.z[1] - 0.3, h + 0.25, &st.wall_mat);
    let foot = Mat::new(M_PAVING, [0.55, 0.53, 0.48]);
    if street > 0.0 {
        return;
    }
    cuboid_on(k, &f, [c.w * 0.5 - gw * 0.5, c.w * 0.5 + gw * 0.5], [-s.plinth.max(0.3), 0.02], [-0.5, tr], &foot);
}

/// Television tower: a tapering shaft, a saucer of glass at the pod, a mast above.
fn tv_tower(k: &mut Kb, c: &Cx, _r: &mut R) {
    let s = c.s;
    let h = c.body;
    let conc = Mat::new(M_CONCRETE, [0.8, 0.79, 0.77]);
    let steel = Mat::new(M_METAL, [0.8, 0.81, 0.83]);
    let g = Mat { col: Vec3::new(0.5, 0.6, 0.66), layer: 30, ..Mat::new(M_GLASS, [1.0; 3]) };
    let w = c.w.min(c.d);
    let py = h * s.p("pod_height_fraction", 0.75);
    let r0 = (w * 0.3).min(h * 0.045);
    let n = 24;
    // flared foot, shaft, pod, upper shaft, mast
    lathe(k, Vec3::ZERO, &[(w * 0.46, 0.0), (w * 0.46, 3.2)], n, 0.0, false, false, &g);
    lathe(k, Vec3::ZERO, &[(w * 0.49, 3.2), (w * 0.5, 3.4), (w * 0.5, 4.2), (r0 * 1.4, 7.0)], n, 0.0, false, false, &steel);
    lathe(k, Vec3::ZERO, &[(r0 * 1.5, 4.0), (r0 * 1.02, h * 0.1), (r0 * 0.75, h * 0.25), (r0 * 0.5, py)], n, 0.0, true, false, &conc);
    let pr = (r0 * 1.9).max(9.0).min(w * 0.5 + 1.0);
    let u = pr * 0.24;
    lathe(k, Vec3::ZERO, &[(r0 * 0.55, py - u * 2.6), (pr * 0.72, py - u), (pr * 0.98, py)], n, 0.0, true, false, &steel);
    lathe(k, Vec3::ZERO, &[(pr * 0.98, py), (pr, py + u)], n, 0.0, false, false, &g);
    lathe(k, Vec3::ZERO, &[(pr, py + u), (pr * 1.05, py + u * 1.05), (pr * 1.05, py + u * 1.3), (pr * 0.9, py + u * 1.35)], n, 0.0, false, false, &steel);
    lathe(k, Vec3::ZERO, &[(pr * 0.9, py + u * 1.35), (pr * 0.9, py + u * 2.3)], n, 0.0, false, false, &g);
    lathe(k, Vec3::ZERO, &[(pr * 0.94, py + u * 2.3), (pr * 0.94, py + u * 2.45), (r0 * 0.5, py + u * 3.6), (r0 * 0.36, h * 0.88)], n, 0.0, true, true, &steel);
    let red = Mat::new(M_PAINT, [0.72, 0.12, 0.1]);
    let white = Mat::new(M_PAINT, [0.93, 0.93, 0.92]);
    let mut y = h * 0.88;
    for i in 0..6 {
        let rr = r0 * 0.24 * (1.0 - i as f32 * 0.13);
        let e = y + h * 0.034;
        lathe(k, Vec3::ZERO, &[(rr, y), (rr * 0.92, e)], 8, 0.0, true, true, if i % 2 == 0 { &red } else { &white });
        y = e;
    }
    entrance(k, &c.st, s, -w * 0.46);
}

/// A lighthouse: a tapering painted tower, a gallery on brackets, the lantern, and the keeper's cottage door.
fn lighthouse(k: &mut Kb, c: &Cx, _r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.shutter = None;
    st.arch = 0.0;
    let w = c.w.min(c.d);
    let (r0, h) = (w * 0.46, c.body - 4.0);
    let r1 = r0 * 0.62;
    let white = Mat::new(M_PLASTER, [0.94, 0.93, 0.9]);
    let red = Mat::new(M_PLASTER, [0.68, 0.13, 0.1]);
    let bands = if s.p("stripes", 1.0) > 0.5 { 5 } else { 1 };
    lathe(k, Vec3::ZERO, &[(r0 * 1.08, -s.plinth.max(0.3)), (r0 * 1.08, 0.8), (r0, 0.9)], 20, 0.0, false, true, &Mat::new(M_STONE, [0.6, 0.58, 0.54]));
    let rr = |t: f32| r0 + (r1 - r0) * (1.0 - (1.0 - t).powf(1.35));
    for i in 0..bands {
        let mut prof = vec![];
        for q in 0..=3 {
            let t = (i as f32 + q as f32 / 3.0) / bands as f32;
            prof.push((rr(t), 0.9 + (h - 0.9) * t));
        }
        lathe(k, Vec3::ZERO, &prof, 20, 0.0, true, false, if i % 2 == 0 { &white } else { &red });
    }
    // little windows winding up the stair
    for i in 0..5 {
        let t = (i as f32 + 0.8) / 5.6;
        let a = -FRAC_PI_2 + i as f32 * 1.3;
        let nn = Vec3::new(a.cos(), 0.0, a.sin());
        let f = Fr { o: nn * (rr(t) - 0.12), t: nn.cross(Vec3::Y), n: nn };
        let y = 0.9 + (h - 0.9) * t;
        cuboid_on(k, &f, [-0.42, 0.42], [y - 0.1, y + 1.2], [-0.2, 0.2], &st.sill);
        glass(k, &f, [-0.3, 0.3], [y, y + 1.05], 0.21, st.glass_tint, false);
    }
    let iron = Mat::new(M_METAL, [0.16, 0.17, 0.18]);
    lathe(k, Vec3::ZERO, &[(r1, h - 0.8), (r1 * 1.5, h - 0.1), (r1 * 1.5, h + 0.12)], 20, 0.0, false, true, &white);
    for i in 0..16 {
        let a = i as f32 / 16.0 * TAU;
        let p = Vec3::new(a.cos(), 0.0, a.sin()) * r1 * 1.43;
        square(k, p, &[(0.025, h + 0.12), (0.025, h + 1.1)], false, &iron);
    }
    for y in [0.6, 1.1] {
        lathe(k, Vec3::ZERO, &[(r1 * 1.4, h + y - 0.03), (r1 * 1.46, h + y - 0.03), (r1 * 1.46, h + y + 0.03), (r1 * 1.4, h + y + 0.03), (r1 * 1.4, h + y - 0.03)], 16, 0.0, false, false, &iron);
    }
    let lr = r1 * 0.8;
    lathe(k, Vec3::ZERO, &[(lr, h + 0.12), (lr, h + 0.8)], 10, 0.0, false, false, &white);
    lathe(k, Vec3::ZERO, &[(lr * 0.94, h + 0.8), (lr * 0.94, h + 2.7)], 10, 0.0, false, false, &Mat { col: Vec3::new(0.9, 0.9, 0.7), layer: 20, ..Mat::new(M_GLASS, [1.0; 3]) });
    for i in 0..10 {
        let a = i as f32 / 10.0 * TAU;
        column(k, Vec3::new(a.cos(), 0.0, a.sin()) * lr * 0.96, 0.05, h + 0.8, h + 2.7, 2, &iron);
    }
    lathe(k, Vec3::ZERO, &[(lr * 0.9, h + 2.68), (lr * 1.18, h + 2.7), (lr * 1.18, h + 2.85), (lr * 0.5, h + 3.7), (0.12, h + 4.1), (0.2, h + 4.25), (0.03, h + 4.5), (0.02, h + 5.6)], 12, 0.0, true, true, &red);
    // the porch at the foot
    let f = Fr::new(Vec3::new(-1.0, 0.0, -r0 - 0.9), Vec3::X);
    wall(k, &st, &f, 2.0, 0.0, 2.7, &[Op::new(K::Door, 1.0, 1.0, 0.0, 2.1)], &white);
    for (x, sg) in [(0.0, -1.0f32), (2.0, 1.0)] {
        k.quad_uv([f.at(x, 0.0, 0.0), f.at(x, 0.0, -1.6), f.at(x, 2.7, -1.6), f.at(x, 2.7, 0.0)], [[0.0, 0.0], [1.6, 0.0], [1.6, 2.7], [0.0, 2.7]], f.t * sg, &white, [1.0; 4]);
    }
    let mut ps = st.clone();
    ps.roof_mat = Mat::new(M_SLATE, [0.33, 0.34, 0.37]);
    ps.wall_mat = white;
    gable_wall(k, &ps, &f, 2.0, 2.7, 0.8, None, &white);
    for sd in [0.0f32, 1.0] {
        let e = -0.15 + sd * 2.3;
        roof_plane(k, f.at(e, 2.7, 0.15), f.at(e, 2.7, -1.8), f.at(1.0, 3.6, -1.8), f.at(1.0, 3.6, 0.15), 0.08, &ps.roof_mat, &white, &white);
    }
    entrance(k, &st, s, -r0 - 0.9);
}

/// A tower mill: battered tower, boat-shaped cap, a gallery and four lattice sails.
fn windmill(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.shutter = None;
    let w = c.w.min(c.d);
    let (r0, h) = (w * 0.47, c.body);
    let r1 = r0 * 0.66;
    let n = if r.chance(0.5) { 8 } else { 16 };
    let rot = PI / n as f32;
    lathe(k, Vec3::ZERO, &[(r0 * 1.06, -s.plinth.max(0.3)), (r0 * 1.04, 0.5)], n, rot, n > 8, true, &st.plinth);
    lathe(k, Vec3::ZERO, &[(r0, 0.4), (r1, h)], n, rot, n > 8, true, &st.wall_mat);
    let rr = |y: f32| r0 + (r1 - r0) * y / h;
    let fr = |a: f32, y: f32| {
        let nn = Vec3::new(a.cos(), 0.0, a.sin());
        Fr { o: nn * rr(y) * if n == 8 { 0.95 } else { 0.99 }, t: nn.cross(Vec3::Y), n: nn }
    };
    for fl in 1..c.floors {
        for a in [-FRAC_PI_2, 0.0, FRAC_PI_2, PI] {
            let y = fl as f32 * c.fh + 0.6;
            let f = fr(a, y);
            cuboid_on(k, &f, [-0.5, 0.5], [y - 0.1, y + 1.2], [-0.2, 0.12], &st.sill);
            glass(k, &f, [-0.38, 0.38], [y, y + 1.05], 0.13, st.glass_tint, false);
            frame(k, &f, [-0.38, 0.38], [y, y + 1.05], 0.06, [0.12, 0.17], &st.frame);
            panel(k, &f, [-0.02, 0.02], [y, y + 1.05], 0.15, &st.frame);
        }
    }
    let f = Fr::new(Vec3::new(0.0, 0.0, -r0 * 1.02 - 0.05), Vec3::X);
    cuboid_on(k, &f, [-0.85, 0.85], [0.0, 2.45], [-0.5, 0.0], &st.sill);
    leaves(k, &st, &f, [-0.6, 0.6], [0.02, 2.1], 0.02);
    // cap: a boat of boards on the tower head
    let wood = Mat::new(M_WOOD, [0.36, 0.27, 0.19]);
    lathe(k, Vec3::ZERO, &[(r1 * 1.12, h), (r1 * 1.12, h + 0.35)], 16, 0.0, true, true, &wood);
    lathe(k, Vec3::ZERO, &[(r1 * 1.08, h + 0.35), (r1 * 1.04, h + r1 * 0.5), (r1 * 0.75, h + r1 * 0.95), (r1 * 0.3, h + r1 * 1.25), (0.0, h + r1 * 1.32)], 16, 0.0, true, false, &if st.roof_mat.id == M_THATCH { st.roof_mat } else { Mat::new(M_SLATE, [0.34, 0.3, 0.26]).layer(1) });
    let hub = Vec3::new(0.0, h + r1 * 0.42, -r1 * 1.05 - 0.55);
    k.beam(Vec3::new(0.0, hub.y, 0.0), hub - Vec3::Z * 0.35, Vec3::Y, 0.4, 0.4, &wood);
    let len = s.p("sail_length_m", 11.0).min(hub.y - 1.2);
    let cloth = Mat::new(M_PAINT, [0.86, 0.83, 0.75]);
    for i in 0..4 {
        let a = i as f32 * FRAC_PI_2 + 0.35;
        let d = Vec3::new(a.cos(), a.sin(), 0.0);
        let e = Vec3::new(-a.sin(), a.cos(), 0.0);
        k.beam(hub, hub + d * len, -Vec3::Z, 0.24, 0.2, &wood);
        for q in 0..9 {
            let p = hub + d * len * (0.2 + 0.79 * q as f32 / 8.0);
            k.beam(p - e * 0.3, p + e * 1.55, -Vec3::Z, 0.07, 0.06, &wood);
        }
        for o in [0.55, 1.05, 1.55] {
            k.beam(hub + d * len * 0.2 + e * o, hub + d * len * 0.99 + e * o, -Vec3::Z, 0.06, 0.05, &wood);
        }
        // canvas set on part of the frame
        k.obox(hub + d * len * 0.66 + e * 0.85 + Vec3::Z * 0.05, [d, e, Vec3::Z], Vec3::new(len * 0.32, 0.68, 0.012), &cloth);
    }
    // tail pole
    k.beam(Vec3::new(0.0, h + 0.5, r1), Vec3::new(0.0, 0.5, r0 + 3.0f32.min(r0)), Vec3::X, 0.18, 0.18, &wood);
    entrance(k, &st, s, -r0 * 1.02 - 0.05);
}

/// A watermill: a stone mill house with a great wheel in its race and a sack hoist.
fn watermill(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let wd = (s.p("wheel_diameter_m", 5.0)).min(c.body * 0.95);
    let ww = 1.3;
    let sub = KitSpec { w: c.w - ww - 0.7, form: String::new(), ..s.clone() };
    let shift = (ww + 0.7) * 0.5;
    let cs = Cx { s: &sub, st: Style { chimney: true, ..c.st.clone() }, w: sub.w, d: c.d, x: [c.x[0], c.x[1] - 2.0 * shift], z: c.z, fh: c.fh, floors: c.floors, body: c.body };
    let m = cs.whole(Roof::Gable).rise(cs.rise(cs.w.min(cs.d)));
    mass(k, &cs.st, s, &m, r);
    house_extras(k, &cs.st, &m, r);
    // the race and the wheel
    let x = c.x[1] - ww * 0.5 - 0.15;
    let p = Vec3::new(x, wd * 0.42, c.d * 0.08);
    let wood = Mat::new(M_WOOD, [0.3, 0.22, 0.15]);
    let n = 16;
    for sd in [-0.5f32, 0.5] {
        for i in 0..n {
            let a = |i: usize| i as f32 / n as f32 * TAU;
            let q = |i: usize, rr: f32| p + Vec3::new(sd * ww * 0.85, a(i).sin() * rr, a(i).cos() * rr);
            k.beam(q(i, wd * 0.48), q(i + 1, wd * 0.48), Vec3::X, 0.3, 0.08, &wood);
            if i % 2 == 0 {
                k.beam(p + Vec3::X * sd * ww * 0.85, q(i, wd * 0.48), Vec3::X, 0.14, 0.07, &wood);
            }
        }
    }
    for i in 0..n {
        let a = i as f32 / n as f32 * TAU;
        let d = Vec3::new(0.0, a.sin(), a.cos());
        k.obox(p + d * wd * 0.46, [Vec3::X, d, d.cross(Vec3::X)], Vec3::new(ww * 0.42, wd * 0.06, 0.03), &wood);
    }
    k.beam(p - Vec3::X * (ww * 0.5 + 0.5), p + Vec3::X * (ww * 0.5 + 0.1), Vec3::Y, 0.35, 0.35, &wood);
    cuboid(k, [c.x[1] - 0.12, c.x[1]], [-s.plinth.max(0.3), wd * 0.42], [c.z[0] + 0.8, c.z[1] - 0.8], &c.st.plinth);
    entrance(k, &c.st, s, c.z[0]);
}

/// A gas station: the shop at the back, islands of pumps under a high lit canopy in front, a price sign.
fn gas_station(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.wall = WallKind::Concrete;
    st.wall_mat = Mat::new(M_CONCRETE, [0.88, 0.87, 0.84]);
    st.frame = Mat::new(M_METAL, [0.25, 0.26, 0.28]);
    st.shutter = None;
    let brand = Mat::new(M_PAINT, r.pick(&[[0.72, 0.1, 0.09], [0.05, 0.35, 0.2], [0.9, 0.62, 0.08], [0.08, 0.25, 0.55]]));
    let white = Mat::new(M_PAINT, [0.95, 0.95, 0.94]);
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let sd = (c.d * 0.36).clamp(4.5, 9.0);
    let zs = z1 - sd;
    let h = c.body.max(3.3);
    let shop = Mass::new(c.x, [zs, z1], 1, h, Roof::Flat).faces([Fa::Skip, Fa::Blind, Fa::Blind, Fa::Blind]).parapet(0.75);
    mass(k, &st, s, &shop, r);
    let f = Fr::new(Vec3::new(x0, 0.0, zs), Vec3::X);
    let u = c.w * 0.5;
    wall(k, &st, &f, c.w, 0.0, h, &[Op { hood: 9, ..Op::new(K::GlassDoor, u, 1.9, 0.0, 2.5) }, Op { hood: 9, ..Op::new(K::Strip, (u - 1.25) * 0.5 + 0.2, u - 1.9, 0.6, 2.0) }, Op { hood: 9, ..Op::new(K::Strip, c.w - (u - 1.25) * 0.5 - 0.2, u - 1.9, 0.6, 2.0) }], &st.wall_mat);
    slab(k, &f, [0.0, c.w], [h - 0.35, h + 0.45], [0.0, 0.14], &brand);
    slab(k, &f, [0.0, c.w], [h - 0.47, h - 0.35], [0.0, 0.16], &white);
    sign_band(k, &st, &f.shift(0.0, 0.14), [u - 2.4f32.min(u * 0.6), u + 2.4f32.min(u * 0.6)], [h - 0.28, h + 0.38], 0.04, r);
    roof_plant(k, &st, c.x, [zs, z1], h + 0.02, 1, r);
    // canopy over the islands
    let ch = 4.9;
    let (cx, cz) = ([x0 + 0.1, x1 - 0.1], [z0 + 0.3, zs - 1.2]);
    cuboid(k, cx, [ch, ch + 0.85], cz, &white);
    for (g, len) in walls_of(cx[0], cx[1], cz[0], cz[1]) {
        slab(k, &g, [-0.05, len + 0.05], [ch + 0.1, ch + 0.6], [0.0, 0.05], &brand);
    }
    let lamp = Mat::new(M_PAINT, [0.99, 0.99, 0.96]);
    let steel = Mat::new(M_METAL, [0.75, 0.76, 0.78]);
    let ni = if cz[1] - cz[0] > 9.0 { 2 } else { 1 };
    let np = if c.w > 12.0 { 2 } else { 1usize };
    cuboid(k, [x0, x1], [-s.plinth.max(0.3), 0.06], [z0, zs], &Mat::new(M_CONCRETE, [0.62, 0.61, 0.59]));
    for i in 0..ni {
        let z = cz[0] + (cz[1] - cz[0]) * (i as f32 + 0.5) / ni as f32;
        for q in 0..np {
            let x = cx[0] + (cx[1] - cx[0]) * (q as f32 + 0.5) / np as f32;
            cuboid(k, [x - 2.0, x + 2.0], [0.06, 0.22], [z - 0.55, z + 0.55], &Mat::new(M_CONCRETE, [0.8, 0.79, 0.76]));
            column(k, Vec3::new(x, 0.0, z), 0.2, 0.22, ch, 2, &steel);
            for e in [-1.25f32, 1.25] {
                // the pump: cabinet, screen, hoses
                cuboid(k, [x + e - 0.45, x + e + 0.45], [0.22, 1.85], [z - 0.25, z + 0.25], &white);
                cuboid(k, [x + e - 0.47, x + e + 0.47], [1.85, 2.15], [z - 0.27, z + 0.27], &brand);
                for (sg, g) in [(-1.0f32, Fr::new(Vec3::new(x + e, 0.0, z - 0.25), Vec3::X)), (1.0, Fr::new(Vec3::new(x + e, 0.0, z + 0.25), -Vec3::X))] {
                    let _ = sg;
                    slab(k, &g, [-0.28, 0.28], [1.3, 1.65], [0.0, 0.02], &Mat::new(M_PAINT, [0.08, 0.1, 0.12]));
                    for h in [-0.25f32, 0.25] {
                        slab(k, &g, [h - 0.05, h + 0.05], [0.75, 1.15], [0.0, 0.1], &Mat::new(M_PAINT, [0.1, 0.1, 0.1]));
                    }
                }
            }
            for e in [-1.6f32, 1.6] {
                cuboid(k, [x + e - 0.5, x + e + 0.5], [ch - 0.02, ch + 0.01], [z - 1.8, z - 1.2], &lamp);
                cuboid(k, [x + e - 0.5, x + e + 0.5], [ch - 0.02, ch + 0.01], [z + 1.2, z + 1.8], &lamp);
            }
        }
    }
    // price sign on the corner
    let g = Fr::new(Vec3::new(x1 - 1.9, 0.0, z0 + 0.25), Vec3::X);
    for e in [0.1, 1.5] {
        cuboid_on(k, &g, [e, e + 0.14], [-0.3, 6.4], [-0.15, 0.0], &steel);
    }
    cuboid_on(k, &g, [0.0, 1.74], [6.2, 7.6], [-0.22, 0.08], &brand);
    for i in 0..3 {
        cuboid_on(k, &g, [0.0, 1.74], [5.2 - i as f32 * 0.75, 5.85 - i as f32 * 0.75], [-0.2, 0.06], &white);
        for q in 0..4 {
            slab(k, &g, [0.45 + q as f32 * 0.28, 0.62 + q as f32 * 0.28], [5.33 - i as f32 * 0.75, 5.72 - i as f32 * 0.75], [0.06, 0.08], &Mat::new(M_PAINT, [0.1, 0.1, 0.1]));
        }
    }
}

/// Bus stations and metro entrances: a light roof on trees of steel over glass and platforms.
fn transit_canopy(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.wall = WallKind::Concrete;
    st.wall_mat = Mat::new(M_CONCRETE, [0.8, 0.79, 0.76]);
    st.frame = Mat::new(M_METAL, [0.3, 0.31, 0.33]);
    let steel = Mat::new(M_METAL, [0.82, 0.83, 0.85]);
    let metro = s.form == "metro_entrance";
    let h = c.body.max(3.4);
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let glassy = st.glass_tint;
    if metro {
        // a glazed hall over the stair, a drum sign
        for (i, (f, len)) in walls_of(x0 + 0.4, x1 - 0.4, z0 + 1.2, z1 - 0.4).iter().enumerate() {
            let n = (len / 2.2).round().max(1.0) as usize;
            let bw = len / n as f32;
            for j in 0..n {
                let (a, b) = (j as f32 * bw, (j + 1) as f32 * bw);
                let door = i == 0 && (a + b) * 0.5 > len * 0.5 - 2.2 && (a + b) * 0.5 < len * 0.5 + 2.2;
                glass(k, f, [a, b], [if door { 0.05 } else { 0.5 }, h - 0.3], if door { -0.16 } else { -0.012 }, glassy, true);
                if !door {
                    slab(k, f, [a, b], [0.0, 0.5], [0.0, 0.06], &st.base_mat);
                }
                bar(k, f, [(a - 0.05).max(0.0), a + 0.05], [0.0, h - 0.3], [-0.15, 0.1], &st.frame);
            }
            bar(k, f, [len - 0.08, *len], [0.0, h - 0.3], [-0.1, 0.1], &st.frame);
            slab(k, f, [0.0, *len], [2.45, 2.55], [-0.1, 0.08], &st.frame);
            slab(k, f, [0.0, *len], [h - 0.3, h], [-0.1, 0.1], &steel);
        }
        vault(k, c.x, [z0 + 0.5, z1], h, 1.0, 0.3, 10, &steel, &Mat::new(M_TIMBER, [0.62, 0.48, 0.33]), Some(&steel), None);
        let p = Vec3::new(x1 - 0.3, 0.0, z0 + 0.3);
        column(k, p, 0.1, -0.3, 4.6, 2, &steel);
        let g = Fr::new(p + Vec3::new(-0.7, 0.0, -0.12), Vec3::X);
        cuboid_on(k, &g, [0.0, 1.4], [3.4, 4.8], [-0.24, 0.0], &st.accent);
        slab(k, &g, [0.2, 1.2], [3.95, 4.25], [0.0, 0.04], &Mat::new(M_PAINT, [0.96, 0.96, 0.95]));
        entrance(k, &st, s, z0 + 1.2);
        return;
    }
    // bus station: hall across the front, bays under wing roofs behind
    let hd = (c.d * 0.24).clamp(6.0, 12.0);
    let hall = Mass::new(c.x, [z0, z0 + hd], 1, h, Roof::Flat).faces([Fa::Skip, Fa::Win, Fa::Skip, Fa::Win]).parapet(0.6);
    mass(k, &st, s, &hall, r);
    let ws = hall.walls();
    for i in [0usize, 2] {
        let (f, len) = ws[i];
        let n = (len / 4.5).round().max(3.0) as usize;
        let n = if n % 2 == 0 { n + 1 } else { n };
        let bw = len / n as f32;
        let ops: Vec<Op> = (0..n).map(|j| Op { hood: 9, ..Op::new(if j == n / 2 { K::GlassDoor } else { K::Strip }, (j as f32 + 0.5) * bw, bw - 0.5, if j == n / 2 { 0.0 } else { 0.4 }, h - if j == n / 2 { 0.7 } else { 1.1 }) }).collect();
        wall(k, &st, &f, len, 0.0, h, &ops, &st.wall_mat);
    }
    canopy(k, &ws[0].0, [0.3, c.w - 0.3], 2.95, 1.4, 0.25, 0, &steel);
    sign_band(k, &st, &ws[0].0, [c.w * 0.5 - 3.5, c.w * 0.5 + 3.5], [h - 0.25, h + 0.6], 0.12, r);
    let nb = ((z1 - z0 - hd) / 9.0).round().max(1.0) as usize;
    let run = (z1 - z0 - hd) / nb as f32;
    for i in 0..nb {
        let z = z0 + hd + (i as f32 + 0.5) * run;
        cuboid(k, [x0 + 1.0, x1 - 1.0], [0.05, 0.3], [z - 1.7, z + 1.7], &Mat::new(M_PAVING, [0.6, 0.59, 0.56]));
        let y = h * 0.95;
        for sd in [-1.0f32, 1.0] {
            roof_plane(k, Vec3::new(x0 + 0.6, y, z), Vec3::new(x1 - 0.6, y, z), Vec3::new(x1 - 0.6, y + 0.85, z + sd * run * 0.42), Vec3::new(x0 + 0.6, y + 0.85, z + sd * run * 0.42), 0.14, &steel, &steel, &st.accent);
        }
        let n = (c.w / 7.0).round().max(2.0) as usize;
        for j in 0..n {
            let p = Vec3::new(x0 + c.w * (j as f32 + 0.5) / n as f32, 0.0, z);
            column(k, p, 0.14, 0.3, y - 0.8, 2, &steel);
            for sd in [-1.0f32, 1.0] {
                k.beam(p + Vec3::Y * (y - 1.2), p + Vec3::new(0.0, y + 0.3, sd * run * 0.26), Vec3::X, 0.12, 0.12, &steel);
            }
            cuboid(k, [p.x + 0.6, p.x + 2.4], [0.72, 0.8], [z - 0.25, z + 0.25], &Mat::new(M_WOOD, [0.5, 0.36, 0.22]));
            for e in [0.8, 2.1] {
                cuboid(k, [p.x + e, p.x + e + 0.08], [0.3, 0.72], [z - 0.2, z + 0.2], &st.frame);
            }
        }
    }
    entrance(k, &st, s, z0);
}

/// Domes of every kind that are not mosques: bath houses, planetary habitats, fusion halls.
fn dome_hall(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    match s.form.as_str() {
        "geodesic_dome" => {
            // a faceted shell of glass and panel on a ring wall, with an airlock porch
            let rr = c.w.min(c.d) * 0.5 - 1.5;
            let h = c.body.min(rr * 1.0);
            let steel = Mat::new(M_METAL, [0.86, 0.87, 0.89]);
            let base = Mat::new(M_CONCRETE, [0.7, 0.7, 0.69]);
            lathe(k, Vec3::ZERO, &[(rr * 1.03, -s.plinth.max(0.3)), (rr * 1.03, 2.4), (rr * 0.98, 2.6)], 40, 0.0, false, true, &base);
            let (n, rings) = (40usize, 10usize);
            let pt = |i: usize, j: usize| {
                let a = (i as f32 + 0.5 * (j % 2) as f32) / n as f32 * TAU;
                let t = j as f32 / rings as f32 * FRAC_PI_2;
                Vec3::new(a.cos() * t.cos() * rr, 2.6 + t.sin() * h, a.sin() * t.cos() * rr)
            };
            let g = Mat { col: Vec3::new(0.55, 0.68, 0.74), layer: 40, ..Mat::new(M_GLASS, [1.0; 3]) };
            for j in 0..rings {
                for i in 0..n {
                    // two triangles per cell of a staggered grid
                    let (a, b, c0, d) = if j % 2 == 0 { (pt(i, j), pt(i + 1, j), pt(i, j + 1), pt(i + 1, j + 1)) } else { (pt(i, j), pt(i + 1, j), pt(i + 1, j + 1), pt(i + 2, j + 1)) };
                    for (t, q) in [([a, b, c0], 0), ([b, d, c0], 1)] {
                        let m = if (i * 7 + j * 13 + q * 5) % 9 < 2 { &steel } else { &g };
                        let cc = (t[0] + t[1] + t[2]) / 3.0;
                        let nn = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or(Vec3::Y);
                        let nn = if nn.dot(cc) < 0.0 { -nn } else { nn };
                        let id = k.next_window() as f32;
                        k.tri_uv(t, [[id, 40.0], [id + 0.98, 40.0], [id + 0.5, 40.98]], nn, m);
                    }
                    if j < rings - 1 {
                        k.beam(a, c0, a.normalize(), 0.22, 0.22, &steel);
                        k.beam(a, b, a.normalize(), 0.22, 0.22, &steel);
                    }
                }
            }
            let f = Fr::new(Vec3::new(-3.2, 0.0, z0), Vec3::X);
            cuboid_on(k, &f, [0.0, 6.4], [0.0, 3.8], [-rr * 0.12 - 2.0, -0.3], &steel);
            wall(k, &st, &f, 6.4, 0.0, 3.8, &[Op { hood: 9, ..Op::new(K::GlassDoor, 3.2, 3.6, 0.0, 2.8) }], &steel);
            slab(k, &f, [0.0, 6.4], [3.8, 4.1], [-0.4, 0.4], &st.accent);
            for (u, sg) in [(0.0, -1.0f32), (6.4, 1.0)] {
                k.quad_uv([f.at(u, 0.0, 0.0), f.at(u, 0.0, -0.3), f.at(u, 3.8, -0.3), f.at(u, 3.8, 0.0)], [[0.0; 2]; 4], f.t * sg, &steel, [1.0; 4]);
            }
            entrance(k, &st, s, z0);
        }
        "torus_hall" => {
            // the reactor torus in a frame of coils, between a service range and cooling stacks
            let zf = z0 + c.d * 0.2;
            let steel = Mat::new(M_METAL, [0.78, 0.8, 0.83]);
            let range = Mass::new(c.x, [z0, zf], 2, 5.0, Roof::Flat).faces(WALLS).parapet(0.8);
            let mut cs = st.clone();
            economy(&mut cs, 2.0 * (c.w + c.d * 0.2), 2, 70.0);
            mass(k, &cs, s, &range, r);
            let rr = (c.w.min(z1 - zf) * 0.33).min(c.body * 1.6);
            let q = rr * 0.38;
            let p = Vec3::new(0.0, 1.2 + q, zf + (z1 - zf) * 0.5);
            let (n, m) = (32usize, 14usize);
            let at = |i: usize, j: usize, e: f32| {
                let (a, b) = (i as f32 / n as f32 * TAU, j as f32 / m as f32 * TAU);
                let d = Vec3::new(a.cos(), 0.0, a.sin());
                (p + d * (rr + (q * e) * b.cos()) + Vec3::Y * q * e * b.sin(), (d * b.cos() + Vec3::Y * b.sin()).normalize())
            };
            for i in 0..n {
                for j in 0..m {
                    let v = [at(i, j, 1.0), at(i + 1, j, 1.0), at(i + 1, j + 1, 1.0), at(i, j + 1, 1.0)];
                    let nn = (v[0].1 + v[2].1).normalize();
                    k.quad_uv(v.map(|x| x.0), [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]], nn, &steel, [1.0; 4]);
                }
                if i % 2 == 0 {
                    for j in 0..m {
                        k.beam(at(i, j, 1.1).0, at(i, j + 1, 1.1).0, at(i, j, 1.0).1, q * 0.4, q * 0.18, &st.accent);
                    }
                }
            }
            lathe(k, Vec3::new(p.x, 0.0, p.z), &[(rr * 0.5, 0.0), (rr * 0.42, q * 2.6), (rr * 0.3, q * 3.2), (0.0, q * 3.3)], 20, 0.0, true, false, &steel);
            lathe(k, Vec3::new(p.x, 0.0, p.z), &[(rr + q * 1.3, -s.plinth.max(0.3)), (rr + q * 1.3, 1.0)], 32, 0.0, false, true, &Mat::new(M_CONCRETE, [0.6, 0.6, 0.6]));
            for x in [x0 + 6.0, x1 - 6.0] {
                lathe(k, Vec3::new(x, 0.0, z1 - 7.0), &[(5.0, 0.0), (3.6, 9.0), (3.3, 14.0), (3.9, 19.0), (3.6, 19.0), (3.2, 15.0)], 20, 0.0, true, true, &Mat::new(M_CONCRETE, [0.78, 0.78, 0.76]));
            }
            entrance(k, &st, s, z0);
        }
        _ => {
            // bath house or thermae: vaulted and domed rooms of several sizes over a plain wall
            st.arch = 1.0;
            st.shutter = None;
            let mut big = st.clone();
            big.bay = if c.w > 20.0 { 5.0 } else { 3.2 };
            big.win_w = if c.w > 20.0 { 2.2 } else { 0.8 };
            big.win_h = c.body * 0.4;
            big.sill_h = c.body * 0.35;
            let m = Mass::new(c.x, [z0 + 1.0, z1], 1, c.body, Roof::Flat).faces(WALLS).parapet(0.45);
            mass(k, &big, s, &m, r);
            let roof_m = if s.region == "middle_east" || s.region == "south_asia" || s.region == "north_africa" { Mat::new(M_PLASTER, [0.88, 0.84, 0.76]) } else { st.roof_mat };
            let rr = c.w.min(c.d) * 0.26;
            let p = Vec3::new(0.0, 0.0, z0 + c.d * 0.55);
            let y = c.body + 0.02;
            lathe(k, p, &[(rr * 1.08, y), (rr * 1.08, y + rr * 0.3)], 8, PI / 8.0, false, true, &st.wall_mat);
            lathe(k, p, &dome_prof(rr, y + rr * 0.28, rr * 0.75, false, 7), 24, 0.0, true, false, &roof_m);
            // bull's-eye lights in the dome
            for i in 0..12 {
                let a = i as f32 / 12.0 * TAU;
                for t in [0.45f32, 0.75] {
                    let q = t * FRAC_PI_2;
                    let pp = p + Vec3::new(a.cos() * q.cos() * rr, y + rr * 0.28 + q.sin() * rr * 0.75, a.sin() * q.cos() * rr);
                    lathe(k, pp, &[(rr * 0.05, -0.1), (rr * 0.05, 0.12), (0.0, 0.2)], 6, 0.0, true, false, &Mat::new(M_PAINT, [0.55, 0.7, 0.68]));
                }
            }
            let sr = rr * 0.45;
            for (sx, sz) in [(-1.0f32, 0.18), (1.0, 0.18), (-1.0, 0.86), (1.0, 0.86), (0.0, 0.92)] {
                let q = Vec3::new(sx * (c.w * 0.5 - sr * 1.5), 0.0, z0 + 1.0 + (c.d - 1.0) * sz - if sz > 0.5 { sr } else { 0.0 });
                lathe(k, q, &[(sr * 1.06, y), (sr * 1.06, y + sr * 0.3)], 12, 0.0, false, true, &st.wall_mat);
                lathe(k, q, &dome_prof(sr, y + sr * 0.28, sr * 0.8, false, 5), 16, 0.0, true, false, &roof_m);
            }
            // a columned or arched porch
            let f = Fr::new(Vec3::new(-c.w * 0.2, 0.0, z0), Vec3::X);
            let pw = c.w * 0.4;
            let ph = c.body * 0.8;
            wall(k, &st, &f, pw, 0.0, ph, &[Op { hood: 9, ..Op::new(K::Void(1.0), pw * 0.5, (pw * 0.5).min(5.0), 0.0, ph * 0.78) }.arched(1.0, st.pointed)], &st.wall_mat);
            for (u, sg) in [(0.0, -1.0f32), (pw, 1.0)] {
                k.quad_uv([f.at(u, 0.0, 0.0), f.at(u, 0.0, -1.0), f.at(u, ph, -1.0), f.at(u, ph, 0.0)], [[0.0, 0.0], [1.0, 0.0], [1.0, ph], [0.0, ph]], f.t * sg, &st.wall_mat, [1.0; 4]);
            }
            cuboid_on(k, &f, [-0.1, pw + 0.1], [ph, ph + 0.25], [-1.0, 0.15], &st.sill);
            entrance(k, &st, s, z0);
        }
    }
}

/// Concert halls and opera houses: sculpted roofs over a glazed foyer on a stepped terrace.
fn culture(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.lite = true;
    st.frame = Mat::new(M_METAL, [0.3, 0.31, 0.33]);
    st.glass_tint = Vec3::new(0.6, 0.68, 0.7);
    let stone = Mat::new(M_PAVING, [0.72, 0.68, 0.62]);
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let h = c.body;
    let foyer = 5.0f32;
    let m = Mass::new([x0 + 3.0, x1 - 3.0], [z0 + 6.0, z1 - 3.0], 1, foyer, Roof::Flat).parapet(0.6);
    // podium with broad steps
    for i in 0..4 {
        let e = i as f32 * 0.7;
        cuboid(k, [x0 + e, x1 - e], [-s.plinth.max(0.3), 0.08 - (3 - i) as f32 * 0.14], [z0 + e, z1 - e * 0.5], &stone);
    }
    for (i, (f, len)) in m.walls().iter().enumerate() {
        if i == 0 {
            wall(k, &st, f, *len, 0.0, foyer, &[Op { hood: 9, ..Op::new(K::GlassDoor, len * 0.5, 7.0, 0.0, 3.2) }, Op { hood: 9, ..Op::new(K::Strip, len * 0.25 - 2.0, len * 0.5 - 5.0, 0.2, foyer - 0.7) }, Op { hood: 9, ..Op::new(K::Strip, len * 0.75 + 2.0, len * 0.5 - 5.0, 0.2, foyer - 0.7) }], &stone);
        } else {
            curtain(k, &st, f, *len, 0.0, 1, foyer, 3.2, 0.1, &stone);
        }
        slab(k, f, [-0.3, len + 0.3], [foyer - 0.1, foyer + 0.4], [0.0, 1.2], &stone);
    }
    roof(k, &st, s, &m, r);
    let white = Mat::new(M_TILE, [0.93, 0.92, 0.88]).layer(0);
    let white = Mat { id: M_PAINT, ..white };
    if s.form == "shells" {
        // two rows of pointed shells, each a pair of spherical triangles meeting on a ridge
        let shell = |k: &mut Kb, p: Vec3, w: f32, l: f32, hh: f32, dir: f32| {
            let n = 10usize;
            let mm = 6usize;
            // ridge curve in z, ribs falling to the feet on each side
            let at = |t: f32, q: f32, sd: f32| {
                let ry = (t * FRAC_PI_2).sin().powf(0.8) * hh;
                let rz = p.z + dir * l * (t * 1.05 - 0.25 * t * t);
                let foot = Vec3::new(p.x + sd * w * (0.12 + 0.88 * t.powf(0.7)), p.y, p.z + dir * l * (0.05 + 0.5 * t));
                let top = Vec3::new(p.x, p.y + ry, rz);
                let b = (q * FRAC_PI_2).sin();
                let g = 1.0 - (q * FRAC_PI_2).cos();
                Vec3::new(foot.x + (top.x - foot.x) * g, foot.y + (top.y - foot.y) * b, foot.z + (top.z - foot.z) * q)
            };
            for sd in [-1.0f32, 1.0] {
                for i in 0..n {
                    for j in 0..mm {
                        let (t0, t1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
                        let (q0, q1) = (j as f32 / mm as f32, (j + 1) as f32 / mm as f32);
                        let v = [at(t0, q0, sd), at(t1, q0, sd), at(t1, q1, sd), at(t0, q1, sd)];
                        let nn = ((v[1] - v[0]).cross(v[3] - v[0]) + (v[2] - v[1]).cross(v[3] - v[2])).normalize_or(Vec3::Y);
                        let out = Vec3::new(sd, 0.6, -dir * 0.3);
                        let nn = if nn.dot(out) < 0.0 { -nn } else { nn };
                        let uv = [[t0 * l, q0 * hh], [t1 * l, q0 * hh], [t1 * l, q1 * hh], [t0 * l, q1 * hh]];
                        k.quad_uv(v, uv, nn, &white, [1.0; 4]);
                        k.quad_uv(v.map(|p| p - nn * 0.35), uv, -nn, &Mat::new(M_CONCRETE, [0.72, 0.69, 0.64]), [0.7; 4]);
                        if i + 1 == n {
                            let (a, b) = (v[1], v[2]);
                            k.quad_uv([a, b, b - nn * 0.35, a - nn * 0.35], [[0.0; 2], [1.0, 0.0], [1.0, 0.3], [0.0, 0.3]], Vec3::new(0.0, 0.2, dir).normalize(), &white, [1.0; 4]);
                        }
                    }
                }
            }
            // the glass wall set back in the mouth
            for i in 0..8 {
                let (q0, q1) = (i as f32 / 8.0, (i + 1) as f32 / 8.0);
                for sd in [-1.0f32, 1.0] {
                    let inside = |v: Vec3| Vec3::new(p.x + (v.x - p.x) * 0.95, p.y + (v.y - p.y) * 0.955, v.z);
                    let (a, b) = (inside(at(0.86, q0, sd)), inside(at(0.86, q1, sd)));
                    let (a0, b0) = (Vec3::new(p.x, a.y, a.z), Vec3::new(p.x, b.y, b.z));
                    let id = k.next_window() as f32;
                    let mut gm = Mat::new(M_GLASS, [1.0; 3]).layer(60);
                    gm.col = st.glass_tint;
                    let nn = (a0 - a).cross(b - a).normalize_or(Vec3::Z);
                    let nn = if nn.z * dir < 0.0 { -nn } else { nn };
                    k.quad_uv([a, a0, b0, b], [[id, 30.0], [id + 0.98, 30.0], [id + 0.98, 30.98], [id, 30.98]], nn, &gm, [1.0; 4]);
                }
            }
        };
        let y = foyer + 0.05;
        let big = h * 1.1;
        for (i, sx) in [-0.21f32, 0.23].into_iter().enumerate() {
            let q = if i == 0 { 1.0 } else { 0.82 };
            let w = c.w * 0.225 * q;
            for (f, hh) in [(0.42, 1.0), (0.62, 0.78), (0.8, 0.52)] {
                shell(k, Vec3::new(c.w * sx, y, z0 + c.d * f), w * (0.6 + 0.4 * hh), c.d * 0.33 * q, big * hh * q, -1.0);
            }
            shell(k, Vec3::new(c.w * sx, y, z0 + c.d * 0.72), w * 0.8, c.d * 0.2 * q, big * 0.62 * q, 1.0);
        }
    } else {
        // the auditorium: a faceted timber or metal volume under a roof that dips like a tent
        let skin = r.pick(&[Mat::new(M_METAL, [0.72, 0.62, 0.45]), Mat::new(M_TIMBER, [0.55, 0.38, 0.24]), Mat::new(M_METAL, [0.78, 0.8, 0.83])]);
        let (n, y0) = (20usize, foyer + 0.05);
        let (a, b) = ((x1 - x0) * 0.42, (z1 - z0) * 0.38);
        let e = 0.6f32;
        let pt = |i: usize, f: f32, y: f32| {
            let t = i as f32 / n as f32 * TAU;
            Vec3::new(t.cos().abs().powf(e) * t.cos().signum() * a * f, y, t.sin().abs().powf(e) * t.sin().signum() * b * f + (z1 + z0) * 0.5 + 1.5)
        };
        let lip = |i: usize| {
            let t = i as f32 / n as f32 * TAU;
            h * 1.02 + h * 0.2 * (2.0 * t + (s.seed % 3) as f32).sin()
        };
        let mid = Vec3::new(0.0, h * 1.06, (z1 + z0) * 0.5 + 1.5);
        for i in 0..n {
            let q = [pt(i, 0.96, y0), pt(i + 1, 0.96, y0), pt(i + 1, 1.05, lip(i + 1)), pt(i, 1.05, lip(i))];
            let nn = (q[1] - q[0]).cross(q[3] - q[0]).normalize_or(Vec3::X);
            let nn = if nn.dot(q[0] - Vec3::new(mid.x, q[0].y, mid.z)) < 0.0 { -nn } else { nn };
            let l = (q[1] - q[0]).length();
            // folded sheet with seams; two storeys of slot windows on every third panel
            k.quad_uv(q, [[0.0, 0.0], [l, 0.0], [l, h], [0.0, h]], nn, &skin, [0.75, 0.75, 1.0, 1.0]);
            k.beam(q[0] + nn * 0.1, q[3] + nn * 0.1, nn, 0.35, 0.3, &skin);
            if i % 3 != 1 {
                for v in [0.16f32, 0.42] {
                    let at = |a: f32, b: f32| {
                        let (e, g) = (q[0].lerp(q[1], a), q[3].lerp(q[2], a));
                        e.lerp(g, b) + nn * 0.3
                    };
                    let mut gm = Mat::new(M_GLASS, [1.0; 3]).layer((l * 6.0) as u32 % 250);
                    gm.col = st.glass_tint;
                    let id = k.next_window() as f32;
                    k.quad_uv([at(0.2, v), at(0.8, v), at(0.8, v + 0.17), at(0.2, v + 0.17)], [[id, 30.0], [id + 0.98, 30.0], [id + 0.98, 30.98], [id, 30.98]], nn, &gm, [1.0; 4]);
                }
            }
            let (t0, t1) = (pt(i, 1.05, lip(i)), pt(i + 1, 1.05, lip(i + 1)));
            let nn = (t1 - t0).cross(mid - t0).normalize_or(Vec3::Y);
            let nn = if nn.y < 0.0 { -nn } else { nn };
            k.tri_uv([t0, t1, mid], [[0.0, 0.0], [l, 0.0], [l * 0.5, a]], nn, &Mat::new(M_METAL, [0.62, 0.64, 0.66]));
        }
    }
    entrance(k, &st, s, z0 + 6.0);
}

/// Power stations: turbine hall, boiler house, stacks with banded tips, hyperbolic cooling towers.
fn power_station(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.lite = true;
    st.shutter = None;
    let clad = Mat::new(M_METAL, [0.72, 0.75, 0.77]).layer(1);
    let conc = Mat::new(M_CONCRETE, [0.74, 0.73, 0.7]);
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let h = c.body.min(26.0);
    let hall_d = c.d * 0.3;
    let mut hs = st.clone();
    hs.wall_mat = clad;
    let turbine = Mass::new(c.x, [z0, z0 + hall_d], 1, h * 0.7, Roof::Flat).parapet(0.8);
    for (i, (f, len)) in turbine.walls().iter().enumerate() {
        let n = (len / 9.0).round() as usize;
        let bw = len / n as f32;
        let ops: Vec<Op> = (0..n).map(|j| if i == 0 && j == n / 2 { Op::new(K::GlassDoor, len * 0.5, 3.0, 0.0, 2.8) } else { Op { hood: 9, ..Op::new(K::Strip, (j as f32 + 0.5) * bw, bw * 0.7, h * 0.24, h * 0.34) } }).filter(|o| i != 0 || o.kind == K::GlassDoor || (o.c() - len * 0.5).abs() > bw * 0.6).collect();
        wall(k, &st, f, *len, 0.0, turbine.top(), &ops, &conc);
        for j in 0..=n {
            let u = (j as f32 * bw).clamp(0.4, len - 0.4);
            bar(k, f, [u - 0.4, u + 0.4], [0.0, turbine.top()], [0.0, 0.35], &conc);
        }
    }
    roof(k, &hs, s, &turbine, r);
    let boiler = Mass::new([x0 + c.w * 0.12, x1 - c.w * 0.12], [z0 + hall_d, z0 + hall_d + c.d * 0.2], 1, h * 1.5, Roof::Flat).parapet(1.0);
    for (f, len) in boiler.walls() {
        wall(k, &hs, &f, len, 0.0, boiler.top(), &[], &clad);
        for y in [0.35, 0.6, 0.85] {
            slab(k, &f, [0.0, len], [boiler.top() * y, boiler.top() * y + 1.4], [0.0, 0.12], &Mat::new(M_METAL, [0.36, 0.42, 0.48]).layer(1));
        }
    }
    roof(k, &hs, s, &boiler, r);
    roof_plant(k, &hs, boiler.x, boiler.z, boiler.top() + 0.02, 6, r);
    let red = Mat::new(M_PAINT, [0.7, 0.15, 0.12]);
    let ch = s.p("chimney_height_m", 120.0).min(h * 5.0);
    let zc = z0 + hall_d + c.d * 0.27;
    for x in [-c.w * 0.16, c.w * 0.16] {
        let p = Vec3::new(x, 0.0, zc);
        let rr = (ch * 0.032).max(2.0);
        lathe(k, p, &[(rr, 0.0), (rr * 0.72, ch * 0.5), (rr * 0.6, ch * 0.86)], 18, 0.0, true, false, &conc);
        for i in 0..4 {
            let (a, b) = (ch * (0.86 + 0.035 * i as f32), ch * (0.86 + 0.035 * (i + 1) as f32));
            lathe(k, p, &[(rr * 0.6 + 0.02, a), (rr * 0.58 + 0.02, b)], 18, 0.0, true, i == 3, if i % 2 == 0 { &red } else { &conc });
        }
        // flue ducts from the boiler house
        cuboid(k, [x - rr * 0.6, x + rr * 0.6], [h * 0.5, h * 0.5 + rr * 1.4], [boiler.z[1], zc], &clad);
    }
    let nt = s.p("cooling_towers", 2.0) as usize;
    let zt = zc + (z1 - zc) * 0.55;
    let tr = ((z1 - zc) * 0.42).min(c.w * 0.5 / nt.max(1) as f32 * 0.9);
    for i in 0..nt.min(4) {
        let x = x0 + c.w * (i as f32 + 0.5) / nt as f32;
        let hh = tr * 2.5;
        let prof: Vec<(f32, f32)> = (0..=12).map(|j| {
            let t = j as f32 / 12.0;
            // a hyperboloid with its throat at three quarters
            let q = ((t - 0.76) / 0.62).powi(2);
            (tr * 0.56 * (1.0 + 1.42 * q).sqrt(), tr * 0.16 + hh * t)
        }).collect();
        let top = *prof.last().unwrap();
        let p = Vec3::new(x, 0.0, zt);
        lathe(k, p, &prof, 32, 0.0, true, false, &conc);
        lathe(k, p, &[top, (top.0 - 0.5, top.1), (tr * 0.56 - 0.5, tr * 0.16 + hh * 0.76), (tr * 0.3, tr * 0.16 + hh * 0.5)], 32, 0.0, true, true, &Mat::new(M_CONCRETE, [0.45, 0.45, 0.44]));
        // legs over the pond
        let n = 20;
        let rb = prof[0].0;
        for j in 0..n {
            let a = |v: f32| Vec3::new((v / n as f32 * TAU).cos(), 0.0, (v / n as f32 * TAU).sin());
            k.beam(p + a(j as f32) * rb * 1.05, p + a(j as f32 + 0.5) * rb + Vec3::Y * tr * 0.17, a(j as f32), 0.6, 0.5, &conc);
            k.beam(p + a(j as f32 + 1.0) * rb * 1.05, p + a(j as f32 + 0.5) * rb + Vec3::Y * tr * 0.17, a(j as f32), 0.6, 0.5, &conc);
        }
        lathe(k, p, &[(rb * 1.1, -s.plinth.max(0.3)), (rb * 1.1, 0.7), (rb * 1.05, 0.7), (rb * 1.05, 0.4)], 32, 0.0, false, true, &Mat::new(M_CONCRETE, [0.4, 0.45, 0.46]));
    }
    entrance(k, &st, s, z0);
}

/// Gasometers: an iron guide frame of columns and girders round the bell.
fn gasometer(k: &mut Kb, c: &Cx, _r: &mut R) {
    let s = c.s;
    let rr = c.w.min(c.d) * 0.5 - 0.6;
    let h = c.body.min(rr * 1.9);
    let iron = Mat::new(M_METAL, [0.32, 0.4, 0.38]);
    let bell = Mat::new(M_METAL, [0.5, 0.52, 0.5]);
    lathe(k, Vec3::ZERO, &[(rr, -s.plinth.max(0.3)), (rr, 1.6), (rr * 0.95, 1.6)], 32, 0.0, false, false, &c.st.wall_mat);
    let lift = h * 0.58;
    lathe(k, Vec3::ZERO, &[(rr * 0.94, 1.5), (rr * 0.94, lift * 0.5), (rr * 0.9, lift * 0.5), (rr * 0.9, lift), (rr * 0.6, lift + rr * 0.1), (0.0, lift + rr * 0.15)], 32, 0.0, true, false, &bell);
    for y in [lift * 0.25, lift * 0.5, lift * 0.75] {
        lathe(k, Vec3::ZERO, &[(rr * 0.9, y - 0.15), (rr * 0.97, y - 0.15), (rr * 0.97, y + 0.15), (rr * 0.9, y + 0.15)], 32, 0.0, false, false, &iron);
    }
    let n = 16;
    let d = |i: usize| {
        let a = i as f32 / n as f32 * TAU + PI / n as f32;
        Vec3::new(a.cos(), 0.0, a.sin()) * rr
    };
    for i in 0..n {
        column(k, d(i), 0.32, 1.5, h, 0, &iron);
        for q in 1..=3 {
            let y = h * q as f32 / 3.0 - 0.3;
            k.beam(d(i) + Vec3::Y * y, d(i + 1) + Vec3::Y * y, Vec3::Y, 0.25, 0.7, &iron);
            let y0 = h * (q - 1) as f32 / 3.0 + 0.6;
            k.beam(d(i) + Vec3::Y * y0.max(2.0), d(i + 1) + Vec3::Y * (y - 0.3), d(i).normalize(), 0.1, 0.1, &iron);
            k.beam(d(i + 1) + Vec3::Y * y0.max(2.0), d(i) + Vec3::Y * (y - 0.3), d(i).normalize(), 0.1, 0.1, &iron);
        }
    }
}

/// Stepped monuments: ziggurats, pyramids and mounds.
fn monument(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let st = &c.st;
    match s.form.as_str() {
        "pyramid" => {
            // courses of blocks with a smooth casing left near the top
            let h = c.body.min(c.w * 0.64);
            let hw = c.w * 0.5;
            let n = 26;
            let sm = st.wall_mat;
            let mut prof = vec![(hw, -s.plinth.max(0.3))];
            for i in 0..n {
                let (t0, t1) = (i as f32 / 30.0, (i + 1) as f32 / 30.0);
                prof.push((hw * (1.0 - t0), h * t0));
                prof.push((hw * (1.0 - t0), h * t1));
            }
            square(k, Vec3::ZERO, &prof, false, &sm);
            let t = n as f32 / 30.0;
            square(k, Vec3::ZERO, &[(hw * (1.0 - t) + 0.4, h * t), (hw * (1.0 - t) + 0.4, h * t + 0.1), (0.0, h)], false, &Mat::new(M_STONE, [0.86, 0.82, 0.72]));
            let f = Fr::new(Vec3::new(-2.5, 0.0, -hw - 0.3), Vec3::X);
            cuboid_on(k, &f, [0.0, 5.0], [0.0, 5.0], [-3.0, 0.0], &sm);
            leaves(k, st, &f, [1.7, 3.3], [0.0, 3.0], 0.03);
        }
        "mound" => {
            // a turf barrow with a kerb and a stone chamber entrance
            let turf = Mat::new(M_GRASS, [0.32, 0.46, 0.2]);
            let h = s.p("height_m", 5.0).min(c.w * 0.3);
            let (n, m) = (28usize, 7usize);
            let pt = |i: usize, j: usize| {
                let (a, t) = (i as f32 / n as f32 * TAU, j as f32 / m as f32);
                let q = (t * FRAC_PI_2).cos();
                Vec3::new(a.cos() * c.w * 0.48 * q, h * (t * FRAC_PI_2).sin().powf(1.3), a.sin() * c.d * 0.48 * q)
            };
            for i in 0..n {
                for j in 0..m {
                    let q = [pt(i, j), pt(i + 1, j), pt(i + 1, j + 1), pt(i, j + 1)];
                    let nn = (q[2] - q[0]).cross(q[3] - q[1]).normalize_or(Vec3::Y);
                    let nn = if nn.y < 0.0 { -nn } else { nn };
                    if j + 1 == m {
                        k.tri_uv([q[0], q[1], q[2]], [[q[0].x, q[0].z], [q[1].x, q[1].z], [q[2].x, q[2].z]], nn, &turf);
                    } else {
                        k.quad_uv(q, q.map(|p| [p.x, p.z]), nn, &turf, [1.0; 4]);
                    }
                }
                let p = pt(i, 0) * 1.02;
                let a = i as f32 / n as f32 * TAU + r.range(-0.1, 0.1);
                let t = Vec3::new(-a.sin(), 0.0, a.cos());
                k.obox(p + Vec3::Y * 0.25, [t, Vec3::Y, t.cross(Vec3::Y)], Vec3::new(r.range(0.4, 0.8), r.range(0.5, 0.8), 0.3), &Mat::new(M_RUBBLE, [0.55, 0.54, 0.5]));
            }
            let sm = Mat::new(M_RUBBLE, [0.58, 0.56, 0.52]);
            let z = -c.d * 0.48;
            for x in [-1.1f32, 1.1] {
                cuboid(k, [x - 0.35, x + 0.35], [-0.4, 2.0], [z - 0.3, z + 2.6], &sm);
            }
            cuboid(k, [-1.7, 1.7], [2.0, 2.55], [z - 0.45, z + 3.0], &sm);
            cuboid(k, [-0.75, 0.75], [0.0, 2.0], [z + 0.5, z + 0.8], &Mat::new(M_PAINT, [0.03, 0.03, 0.03]));
        }
        _ => {
            // ziggurat: battered stages with buttressed faces, a grand stair, the shrine on top
            let n = c.floors.clamp(3, 7);
            let sh = c.fh.min(c.w * 0.12);
            let inset = s.p("step_inset", 0.12).max(0.08);
            let mut y = 0.0;
            let mut tops = vec![];
            for i in 0..n {
                let f = 1.0 - inset * i as f32;
                let (hw, hd) = (c.w * 0.5 * f, c.d * 0.5 * f);
                let z_off = c.d * 0.02 * i as f32;
                let hh = sh * if i == 0 { 1.3 } else { 0.8 };
                let b = hh * 0.12;
                let lo = [Vec3::new(-hw, y, -hd + z_off), Vec3::new(hw, y, -hd + z_off), Vec3::new(hw, y, hd), Vec3::new(-hw, y, hd)];
                let hi = [Vec3::new(-hw + b, y + hh, -hd + z_off + b), Vec3::new(hw - b, y + hh, -hd + z_off + b), Vec3::new(hw - b, y + hh, hd - b), Vec3::new(-hw + b, y + hh, hd - b)];
                let m = if i % 2 == 0 { st.wall_mat } else { Mat::new(M_BRICK, [0.66, 0.44, 0.32]) };
                for q in 0..4 {
                    let j = (q + 1) % 4;
                    let l = (lo[j] - lo[q]).length();
                    let nn = Vec3::Y.cross((lo[j] - lo[q]).normalize());
                    k.quad_uv([lo[q] - Vec3::Y * if i == 0 { s.plinth.max(0.3) } else { 0.0 }, lo[j] - Vec3::Y * if i == 0 { s.plinth.max(0.3) } else { 0.0 }, hi[j], hi[q]], [[0.0, y], [l, y], [l, y + hh], [0.0, y + hh]], (nn + Vec3::Y * 0.12).normalize(), &m, [0.8, 0.8, 1.0, 1.0]);
                    let g = Fr { o: Vec3::new(lo[q].x, 0.0, lo[q].z), t: (lo[j] - lo[q]) / l, n: nn };
                    let nb = (l / 5.0).round() as usize;
                    for w in 0..nb {
                        let u = (w as f32 + 0.5) * l / nb as f32;
                        if q == 0 && (u - l * 0.5).abs() < 4.0 {
                            continue;
                        }
                        slab(k, &g, [u - 1.0, u + 1.0], [y, y + hh - 0.02], [-b, 0.12], &m);
                    }
                }
                k.quad_uv(hi, hi.map(|p| [p.x, p.z]), Vec3::Y, &Mat::new(M_MUD, [0.72, 0.6, 0.45]), [1.0; 4]);
                y += hh;
                tops.push((y, -hd + z_off));
            }
            // stairs on the axis, stage by stage
            let stone = Mat::new(M_STONE, [0.8, 0.72, 0.58]);
            let mut from = 0.0;
            for (i, (yt, z)) in tops.iter().enumerate() {
                let steps = 14;
                let run = if i == 0 { (c.d * 0.07).min(8.0) } else { ((yt - from) * 0.9).min(c.d * inset * 0.42) };
                let base = z + if i == 0 { 0.6 } else { 0.0 };
                for q in 0..steps {
                    let t = (q + 1) as f32 / steps as f32;
                    let zz = base - run * (1.0 - q as f32 / steps as f32);
                    cuboid(k, [-2.6, 2.6], [from - if i == 0 { 0.3 } else { 0.0 }, from + (yt - from) * t], [zz, base + 0.4], &stone);
                }
                for x in [[-3.3, -2.6], [2.6, 3.3]] {
                    cuboid(k, x, [from - if i == 0 { 0.3 } else { 0.0 }, from + (yt - from) * 0.45], [base - run, base + 0.4], &st.wall_mat);
                    cuboid(k, x, [from, *yt + 0.5], [base - run * 0.45, base + 0.4], &st.wall_mat);
                }
                from = *yt;
            }
            let sw = (c.w * (1.0 - inset * n as f32) * 0.26).max(3.0);
            let zz = c.d * 0.02 * n as f32 * 0.5 + 1.0;
            let mut ss = st.clone();
            ss.arch = 1.0;
            ss.bay = 3.0;
            let shrine = Mass { y0: y, ..Mass::new([-sw, sw], [zz - sw * 0.8, zz + sw * 0.8], 1, 5.0, Roof::Flat) }.faces([Fa::Front, Fa::Win, Fa::Win, Fa::Win]).parapet(0.6);
            ss.wall_mat = Mat::new(M_TILE, [0.18, 0.32, 0.5]);
            mass(k, &ss, s, &shrine, r);
        }
    }
}

/// Round huts: a low wall of wattle, mud or stone under a deep conical thatch.
fn round_house(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.shutter = None;
    st.surround = Trim::None;
    let rr = c.w.min(c.d) * 0.5;
    let h = c.body;
    let n = 20;
    lathe(k, Vec3::ZERO, &[(rr * 1.03, -s.plinth.max(0.3)), (rr * 1.03, 0.06)], n, PI / n as f32, false, true, &st.plinth);
    let a = |i: usize| i as f32 / n as f32 * TAU + PI / n as f32;
    let p = |i: usize| Vec3::new(a(i).cos(), 0.0, a(i).sin()) * rr;
    let door = n * 3 / 4 - 1;
    let post = Mat::new(M_WOOD, [0.34, 0.25, 0.17]);
    for i in 0..n {
        let (u, v) = (p(i), p(i + 1));
        let l = (v - u).length();
        // walk so that the normal points out
        let f = Fr::new(v, (u - v) / l);
        let f = if f.n.dot(u + v) > 0.0 { f } else { Fr::new(u, (v - u) / l) };
        let ops = if i == door { vec![Op::new(K::Door, l * 0.5, (l - 0.15).min(1.0), 0.0, 1.85f32.min(h - 0.15))] } else if (i + 3) % 7 == 0 { vec![Op::new(K::Win, l * 0.5, (l - 0.3).min(0.5), 1.1, 0.5)] } else { vec![] };
        wall(k, &st, &f, l, 0.0, h, &ops, &st.wall_mat);
        if s.era == "prehistoric" || st.wall != WallKind::Stone {
            column(k, p(i) * 1.01, 0.07, 0.0, h, 2, &post);
        }
        if s.region == "sub_saharan_africa" {
            // a painted band
            panel(k, &f, [0.0, l], [0.0, 0.7], if i == door { -0.5 } else { 0.012 }, &Mat::new(M_MUD, [0.42, 0.24, 0.16]));
        }
    }
    let rm = if matches!(st.roof_mat.id, M_THATCH | M_TILE | M_SLATE) { Mat { id: M_THATCH, ..st.roof_mat } } else { Mat::new(M_THATCH, [0.6, 0.5, 0.3]) };
    let o = 0.75;
    let rise = (rr * 1.15).max(s.roof_h.min(rr * 1.4));
    let sl = rise / rr;
    let ey = h - o * sl * 0.8;
    let sag = |t: f32| (rr + o) * (1.0 - t) + 0.06 * rr * (t * PI).sin();
    let mut prof = vec![(rr + o, ey), (rr + o + 0.05, ey + 0.28)];
    for i in 1..=5 {
        let t = i as f32 / 5.0;
        prof.push((sag(t).max(if i == 5 { 0.12 } else { 0.0 }), ey + 0.28 + (h + rise - ey - 0.28) * t));
    }
    lathe(k, Vec3::ZERO, &prof, 24, 0.0, true, false, &rm);
    lathe(k, Vec3::ZERO, &[(rr - 0.1, h + 0.05), (rr + o, ey)], 24, 0.0, true, false, &Mat { col: rm.col * 0.45, ..rm });
    let top = h + rise;
    lathe(k, Vec3::ZERO, &[(0.32, top - 0.45), (0.26, top + 0.1), (0.3, top + 0.16), (0.1, top + 0.55), (0.0, top + 0.6)], 10, 0.0, true, false, &rm);
    // thatch bound in rings
    for t in [0.35f32, 0.68] {
        let q = sag(t) + 0.03;
        let y = ey + 0.28 + (h + rise - ey - 0.28) * t;
        lathe(k, Vec3::ZERO, &[(q + 0.03, y - 0.06), (q, y + 0.06)], 24, 0.0, true, false, &post);
    }
    entrance(k, &st, s, -rr * 0.99);
    let _ = r;
}

/// A pressurised habitat module: a ribbed half-barrel on skids with portholes, airlock and solar wings.
fn capsule(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.sill = Mat::new(M_METAL, [0.5, 0.52, 0.55]);
    let shell = Mat { id: M_METAL, layer: 0, ..Mat::tinted(M_METAL) };
    let dark = Mat::new(M_METAL, [0.3, 0.32, 0.35]);
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let zf = z0 + 1.6;
    let h = c.body;
    let vw = c.w * 0.5;
    let low = (h - vw * 0.75).max(0.6);
    let rise = h + s.roof_h.min(1.0) - low;
    for (i, (f, len)) in walls_of(x0, x1, zf, z1).iter().enumerate() {
        if i % 2 == 1 {
            panel(k, f, [0.0, *len], [0.0, low], 0.0, &shell);
            let n = (len / 2.6).round().max(2.0) as usize;
            for j in 0..n {
                // portholes, and a row of panel boxes
                let u = (j as f32 + 0.5) * len / n as f32;
                if j % 3 == 1 {
                    slab(k, f, [u - 0.7, u + 0.7], [0.1, low * 0.8], [0.0, 0.25], &dark);
                }
            }
        }
    }
    vault(k, c.x, [zf, z1], low, rise, 0.0, 18, &shell, &dark, Some(&shell), None);
    // ribs
    let nr = ((z1 - zf) / 2.4).round().max(2.0) as usize;
    let ribs = |k: &mut Kb, z: f32| {
        let a = vw;
        let rr = (a * a + rise * rise) / (2.0 * rise);
        let th = if rise > a { PI - (a / rr).min(1.0).asin() } else { (a / rr).min(1.0).asin() };
        let p = |i: usize| {
            let q = th * (i as f32 / 12.0 * 2.0 - 1.0);
            Vec3::new((rr + 0.05) * q.sin(), low + rise - rr + (rr + 0.05) * q.cos(), z)
        };
        for i in 0..12 {
            let n = (p(i) + p(i + 1)) * 0.5 - Vec3::new(0.0, low + rise - rr, z);
            k.beam(p(i), p(i + 1), n, 0.22, 0.14, &dark);
        }
        for x in [x0 - 0.02, x1 + 0.02] {
            cuboid(k, [x - 0.07, x + 0.07], [0.0, low], [z - 0.11, z + 0.11], &dark);
        }
    };
    for i in 0..=nr {
        ribs(k, zf + 0.06 + (z1 - zf - 0.12) * i as f32 / nr as f32);
    }
    // round windows on the front end
    let f = Fr::new(Vec3::new(x0, 0.0, zf), Vec3::X);
    panel(k, &f, [0.0, c.w], [0.0, low], 0.0, &shell);
    panel(k, &Fr::new(Vec3::new(x1, 0.0, z1), -Vec3::X), [0.0, c.w], [0.0, low], 0.0, &shell);
    for (g, y) in [(f, low + rise * 0.62), (Fr::new(Vec3::new(x1, 0.0, z1), -Vec3::X), low + rise * 0.4)] {
        let p = g.at(c.w * 0.5, y, 0.02);
        let mut gm = Mat::new(M_GLASS, [1.0; 3]).layer(14);
        gm.col = st.glass_tint;
        disc(k, p + g.n * 0.02, g.t, Vec3::Y, g.n, rise * 0.2, 16, &gm);
        ring(k, p, g.t, Vec3::Y, g.n, rise * 0.25, rise * 0.06, 0.12, 16, &dark);
    }
    // airlock
    let aw = 2.0f32.min(c.w * 0.5);
    let g = Fr::new(Vec3::new(-aw * 0.5, 0.0, z0), Vec3::X);
    cuboid_on(k, &g, [0.04, aw - 0.04], [0.0, 2.5], [-1.7, -0.12], &shell);
    slab(k, &g, [0.0, aw], [0.0, 2.6], [-0.3, 0.0], &dark);
    leaves(k, &st, &g, [aw * 0.5 - 0.5, aw * 0.5 + 0.5], [0.05, 2.1], 0.03);
    slab(k, &g, [aw * 0.5 - 0.3, aw * 0.5 + 0.3], [2.2, 2.45], [0.0, 0.06], &st.accent);
    // dish and a solar wing on the roof
    let y = low + rise;
    lathe(k, Vec3::new(0.0, 0.0, z1 - c.d * 0.25), &[(0.08, y - 0.2), (0.08, y + 0.6), (0.7, y + 0.9), (0.6, y + 0.9), (0.05, y + 0.68)], 12, 0.0, true, false, &shell);
    for sd in [-1.0f32, 1.0] {
        let zz = [zf + c.d * 0.12, zf + c.d * 0.42];
        let (xa, xb) = (sd * vw * 0.25, sd * vw * 0.95);
        let (ya, yb) = (y + 0.45, y + 0.12);
        roof_plane(k, Vec3::new(xb, yb, zz[0]), Vec3::new(xb, yb, zz[1]), Vec3::new(xa, ya, zz[1]), Vec3::new(xa, ya, zz[0]), 0.06, &Mat::new(M_SOLAR, [0.1, 0.12, 0.2]), &dark, &dark);
        for z in zz {
            column(k, Vec3::new((xa + xb) * 0.5, 0.0, z + if z == zz[0] { 0.3 } else { -0.3 }), 0.05, y - rise * 0.4, (ya + yb) * 0.5, 2, &dark);
        }
    }
    entrance(k, &st, s, z0);
    let _ = r;
}

/// Terraced green buildings: floors step back on each side with planting on every edge; arcologies are the same at the scale of a hill.
fn terraced(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.lite = true;
    st.shutter = None;
    st.surround = Trim::None;
    st.glass_tint = Vec3::new(0.7, 0.78, 0.76);
    let arc = s.form == "arcology";
    let timber = if arc { Mat::new(M_METAL, [0.9, 0.91, 0.92]) } else { Mat::new(M_TIMBER, [0.62, 0.47, 0.31]) };
    let green = Mat::new(M_HEDGE, [0.24, 0.42, 0.16]);
    let lawn = Mat::new(M_GREEN, [0.3, 0.46, 0.2]);
    // storeys drawn: an arcology groups its floors into tall decks
    let n = if arc { (c.floors / 8).clamp(6, 16) } else { c.floors };
    let fh = c.body / n as f32;
    let taper = if arc { s.p("taper", 0.5) } else { 0.35 };
    let bay = ((c.w + c.d) * n as f32 * 2.0 / 900.0).max(if arc { 6.0 } else { 3.4 });
    let mut last = (c.x, c.z);
    for i in 0..n {
        // steps of two floors, on alternating sides
        let t = (i / 2 * 2) as f32 / n as f32;
        let (ix, iz) = (c.w * 0.5 * taper * t, c.d * 0.5 * taper * t * if arc { 1.0 } else { 1.3 });
        let x = [c.x[0] + ix * if i % 4 < 2 { 1.0 } else { 1.12 }, c.x[1] - ix * if i % 4 < 2 { 1.12 } else { 1.0 }];
        let z = [c.z[0] + iz * 0.6, c.z[1] - iz * 1.3];
        let y = i as f32 * fh;
        for (fi, (f, len)) in walls_of(x[0], x[1], z[0], z[1]).iter().enumerate() {
            if arc {
                arc_face(k, &st, f, *len, y, fh, i == 0 && fi == 0, &timber);
                continue;
            }
            if i == 0 && fi == 0 {
                let u = f.u_of(Vec3::ZERO);
                wall(k, &st, f, *len, 0.0, fh, &[Op { hood: 9, ..Op::new(K::GlassDoor, u, 3.4, 0.0, 2.6) }, Op { hood: 9, ..Op::new(K::Strip, (u - 2.0) * 0.5, u - 3.0, 0.3, 2.3) }, Op { hood: 9, ..Op::new(K::Strip, u + 2.0 + (len - u - 2.0) * 0.5, len - u - 3.0, 0.3, 2.3) }], &timber);
                continue;
            }
            let m = (len / bay).round().max(1.0) as usize;
            let bw = len / m as f32;
            for j in 0..m {
                let (a, b) = (j as f32 * bw, (j + 1) as f32 * bw);
                if (j + i as usize + fi) % 4 == 0 {
                    panel(k, f, [a, b], [y, y + fh], 0.0, &timber);
                } else {
                    panel(k, f, [a, b], [y, y + 0.35], 0.0, &timber);
                    glass(k, f, [a, b], [y + 0.35, y + fh], 0.0, st.glass_tint, false);
                }
                bar(k, f, [(a - 0.07).max(0.0), a + 0.07], [y, y + fh], [0.0, 0.14], &timber);
            }
            bar(k, f, [len - 0.07, *len], [y, y + fh], [0.0, 0.14], &timber);
        }
        // the deck at the top of this floor: slab edge, planter, lawn on the step
        let e = if arc { 2.5 } else { 1.2 };
        let yt = y + fh;
        cuboid(k, [x[0] - e, x[1] + e], [yt - 0.28, yt], [z[0] - e, z[1] + e], &Mat::new(M_CONCRETE, [0.86, 0.85, 0.82]));
        for (q, (f, len)) in walls_of(x[0] - e, x[1] + e, z[0] - e, z[1] + e).iter().enumerate() {
            let parts = (len / 9.0).ceil() as usize;
            for j in 0..parts {
                if (j + q + i as usize) % 3 == 2 {
                    continue;
                }
                let (a, b) = (len * j as f32 / parts as f32 + 0.2, len * (j + 1) as f32 / parts as f32 - 0.2);
                cuboid_on(k, f, [a, b], [yt - 0.5, yt + r.range(0.5, 1.0)], [-0.5, 0.06], &green);
            }
        }
        last = (x, z);
        if i + 1 == n || (i + 1) % 2 == 0 {
            k.rect(Vec3::new(x[0] - e + 0.5, yt + 0.02, z[1] + e - 0.5), Vec3::X, -Vec3::Z, 0.0, x[1] - x[0] + 2.0 * e - 1.0, 0.0, z[1] - z[0] + 2.0 * e - 1.0, Vec2::ZERO, &lawn, [1.0, 1.0]);
            if arc && i + 1 < n {
                // groves on the terrace in front of the next setback
                let m = 14;
                for q in 0..m {
                    let u = (q as f32 + r.range(0.2, 0.8)) / m as f32;
                    for p in [Vec3::new(x[0] + (x[1] - x[0]) * u, 0.0, z[0] + 1.0), Vec3::new(x[1] - 1.0, 0.0, z[0] + (z[1] - z[0]) * u), Vec3::new(x[0] + 1.0, 0.0, z[0] + (z[1] - z[0]) * u)] {
                        let h = r.range(5.0, 9.0);
                        lathe(k, p, &[(h * 0.14, yt), (h * 0.34, yt + h * 0.4), (h * 0.26, yt + h * 0.75), (0.0, yt + h)], 6, r.f(), true, false, &green);
                    }
                }
            }
        }
    }
    let y = c.body;
    if arc {
        lathe(k, Vec3::new(0.0, 0.0, (last.1[0] + last.1[1]) * 0.5), &[((last.0[1] - last.0[0]) * 0.18, y), ((last.0[1] - last.0[0]) * 0.1, y + c.body * 0.14), (1.0, y + c.body * 0.2), (0.3, y + c.body * 0.32)], 20, 0.0, true, true, &Mat::new(M_METAL, [0.86, 0.88, 0.9]));
    } else {
        solar_rows(k, &Mass::new([last.0[0] + 1.0, last.0[1] - 1.0], [last.1[0] + 1.0, last.1[1] - 1.0], 1, 1.0, Roof::None), y);
        roof_plant(k, &Style { wall_mat: timber, ..st.clone() }, last.0, last.1, y + 0.02, 4, r);
    }
    entrance(k, &st, s, c.z[0]);
}

/// One deck of an arcology: glass between white floor plates, broken by tall fins and open winter gardens.
#[allow(clippy::too_many_arguments)]
fn arc_face(k: &mut Kb, st: &Style, f: &Fr, len: f32, y: f32, h: f32, door: bool, white: &Mat) {
    let n = (len / 12.0).round().max(2.0) as usize;
    let bw = len / n as f32;
    let plates = (h / 5.0).round().max(1.0) as usize;
    let mid = n / 2;
    for j in 0..n {
        let (a, b) = (j as f32 * bw, (j + 1) as f32 * bw);
        for p in 0..plates {
            let (y0, y1) = (y + h * p as f32 / plates as f32, y + h * (p + 1) as f32 / plates as f32);
            let open = door && p == 0 && j == mid;
            glass(k, f, [a, b], [y0 + if open { 0.05 } else { 1.0 }, y1], 0.0, st.glass_tint, open);
            if !open {
                panel(k, f, [a, b], [y0, y0 + 1.0], 0.0, white);
            }
        }
        bar(k, f, [a, a + 0.8], [y, y + h], [0.0, 1.6], white);
    }
    for p in 1..plates {
        let q = y + h * p as f32 / plates as f32;
        slab(k, f, [0.0, len], [q - 0.3, q + 0.3], [0.0, 1.2], white);
    }
}

/// A yacht club: a glazed gabled clubhouse with a deck and a mast, boat sheds with great doors behind.
fn marina(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.wall = WallKind::Siding;
    st.wall_mat = Mat::tinted(M_SIDING);
    st.shutter = None;
    st.chimney = false;
    st.surround = Trim::Casing;
    st.trim = Mat::new(M_PAINT, [0.95, 0.95, 0.93]);
    st.frame = st.trim;
    st.roof_mat = Mat::new(M_METAL, r.pick(&[[0.28, 0.36, 0.44], [0.5, 0.53, 0.55], [0.24, 0.3, 0.3]])).layer(1);
    let (x0, x1, z0, z1) = (c.x[0], c.x[1], c.z[0], c.z[1]);
    let deck = 3.2;
    let zf = z0 + deck;
    let zm = z0 + (c.d * 0.42).clamp(9.0, 18.0);
    let fl = c.floors.max(2);
    let fh = (c.body / fl as f32).max(3.0);
    let rise = 3.4f32.min(c.w * 0.12);
    // the clubhouse: ridge along the shore, a glazed gable to the front
    let hall = Mass::new(c.x, [zf, zm], fl, fh, Roof::Gable).ridge_x(true).rise(rise).faces([Fa::Front, Fa::Win, Fa::Win, Fa::Win]);
    mass(k, &st, s, &hall, r);
    let gw = (c.w * 0.3).clamp(5.0, 10.0);
    let f = Fr::new(Vec3::new(-gw * 0.5, 0.0, zf - 1.2), Vec3::X);
    let top = hall.top();
    curtain(k, &st, &f, gw, 2.7, fl, (top - 2.7) / fl as f32, 1.6, 0.0, &st.trim);
    wall(k, &st, &f, gw, 0.0, 2.7, &[Op { hood: 9, ..Op::new(K::GlassDoor, gw * 0.5, 2.0, 0.0, 2.4) }, Op { hood: 9, ..Op::new(K::Strip, gw * 0.17, gw * 0.26, 0.5, 1.9) }, Op { hood: 9, ..Op::new(K::Strip, gw * 0.83, gw * 0.26, 0.5, 1.9) }], &st.wall_mat);
    for (u, sg) in [(0.0, -1.0f32), (gw, 1.0)] {
        k.quad_uv([f.at(u, 0.0, 0.0), f.at(u, 0.0, -1.2), f.at(u, top, -1.2), f.at(u, top, 0.0)], [[0.0, 0.0], [1.2, 0.0], [1.2, top], [0.0, top]], f.t * sg, &st.wall_mat, [1.0; 4]);
    }
    cross_gable(k, &st, [-gw * 0.5, gw * 0.5], zf - 1.2, zf, top, top, rise / (hall.d() * 0.5), rise * 0.92, None);
    // the deck with its rail, and a veranda roof either side of the gable
    let wood = Mat::new(M_TIMBER, [0.55, 0.43, 0.3]);
    k.rect(Vec3::new(x0, 0.07, zf), Vec3::X, -Vec3::Z, 0.0, c.w, 0.0, deck, Vec2::ZERO, &wood, [1.0, 1.0]);
    let g = Fr::new(Vec3::new(x0, 0.0, z0 + 0.1), Vec3::X);
    for (a, b) in [(0.1, c.w * 0.5 - gw * 0.5), (c.w * 0.5 + gw * 0.5, c.w - 0.1)] {
        let n = ((b - a) / 2.4).round().max(1.0) as usize;
        for i in 0..=n {
            let u = a + (b - a) * i as f32 / n as f32;
            cuboid_on(k, &g, [u - 0.06, u + 0.06], [0.05, 2.75], [-0.12, 0.0], &st.trim);
        }
        for y in [0.45, 0.75, 1.05] {
            cuboid_on(k, &g, [a, b], [y, y + 0.05], [-0.08, -0.03], &st.trim);
        }
        roof_plane(k, g.at(a - 0.2, 2.72, 0.2), g.at(b, 2.72, 0.2), g.at(b, 3.3f32.min(fh + 0.4), -deck + 0.1), g.at(a - 0.2, 3.3f32.min(fh + 0.4), -deck + 0.1), 0.12, &st.roof_mat, &st.trim, &st.trim);
    }
    // boat sheds side by side, ridges running back
    let n = (c.w / 8.5).round().max(2.0) as usize;
    let bw = c.w / n as f32;
    let h = (c.body * 0.72).max(4.4);
    for i in 0..n {
        let x = [x0 + i as f32 * bw, x0 + (i + 1) as f32 * bw];
        let m = Mass::new(x, [zm, z1], 1, h, Roof::Gable).ridge_x(false).rise(bw * 0.2).faces([Fa::Skip, if i + 1 == n { Fa::Win } else { Fa::Skip }, Fa::Skip, if i == 0 { Fa::Win } else { Fa::Skip }]);
        let mut ss = st.clone();
        ss.overhang = 0.05;
        ss.sill_h = h - 1.6;
        ss.win_h = 0.9;
        mass(k, &ss, s, &m, r);
        let b = Fr::new(Vec3::new(x[1], 0.0, z1), -Vec3::X);
        wall(k, &st, &b, bw, 0.0, h, &[Op::new(K::Roller, bw * 0.5, bw - 2.2, 0.0, h - 0.7)], &st.wall_mat);
    }
    // signal mast with a yard and flags
    let p = Vec3::new(x1 - 1.0, 0.0, z0 + 1.0);
    lathe(k, p, &[(0.09, 0.0), (0.04, top + rise + 5.0)], 6, 0.0, true, true, &st.trim);
    let y = top + rise + 2.6;
    k.beam(p + Vec3::new(-1.8, y, 0.0), p + Vec3::new(1.0, y, 0.0), Vec3::Y, 0.06, 0.06, &st.trim);
    for (dx, col) in [(-1.5f32, [0.72, 0.12, 0.12]), (-0.8, [0.12, 0.25, 0.55]), (0.6, [0.9, 0.78, 0.2])] {
        cuboid(k, [p.x + dx - 0.25, p.x + dx + 0.25], [y - 0.75, y - 0.15], [p.z - 0.01, p.z + 0.01], &Mat::new(M_PAINT, col));
    }
    entrance(k, &st, s, z0);
}

/// A Roman tenement: shops in arches at street level, brick-faced flats above with balconies, a tiled roof
/// round a light well.
fn insula(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    economy(&mut st, 2.0 * (c.w + c.d), c.floors, 130.0);
    st.arch = 0.0;
    st.win_w = 0.9;
    st.win_h = 1.25;
    st.shutter = Some(Mat::new(M_WOOD, [0.42, 0.28, 0.18]));
    let (fh, body) = (c.fh, c.body);
    let mut up = Mass::new(c.x, c.z, c.floors - 1, fh, Roof::None).faces([Fa::Win; 4]).up(fh);
    up.parapet = 0.0;
    if c.floors > 1 {
        mass(k, &st, s, &up, r);
    }
    let brick = Mat::new(M_BRICK, [0.7, 0.46, 0.34]);
    for (i, (f, len)) in walls_of(c.x[0], c.x[1], c.z[0], c.z[1]).iter().enumerate() {
        let (cs, bw) = bays(*len, 4.0, i == 0);
        let shops = i % 2 == 0;
        let mut ops = vec![];
        for u in &cs {
            if i == 0 && (u - len * 0.5).abs() < 0.2 {
                ops.push(Op::new(K::Door, *u, 1.6, 0.0, fh - 0.6).arched(1.0, false));
            } else if shops {
                ops.push(Op { hood: 9, ..Op::new(K::Void(0.7), *u, (bw - 1.0).min(3.0), 0.05, fh - 0.55) });
            } else {
                ops.push(Op::new(K::Win, *u, 0.7, 1.7, 0.7));
            }
        }
        wall(k, &st, f, *len, 0.0, fh, &ops, &brick);
        for o in ops.iter().filter(|o| matches!(o.kind, K::Void(_))) {
            // each shop: a dark interior, a masonry counter, an awning on some
            let g = f.shift(0.0, -0.7);
            panel(k, &g, [o.u0, o.u1], [o.y0, o.y1 + 0.2], 0.0, &Mat::new(M_WOOD, [0.20, 0.145, 0.10]).layer(1));
            slab(k, &g, [o.u0, o.c() + 0.2], [0.05, 0.95], [0.1, 0.65], &st.sill);
            kit_market::stock(k, r, "", &[[g.at(o.u0 + 0.05, 0.95, 0.40), g.at(o.c() + 0.15, 0.95, 0.40)]], &[]);
            if r.chance(0.5) {
                let a = crate::architect::furniture::fabric(r.pick(&[[0.44, 0.20, 0.17], [0.56, 0.47, 0.30], [0.30, 0.36, 0.34]]));
                awning(k, f, [o.u0 - 0.2, o.u1 + 0.2], fh - 0.45, 1.1, &a, &a);
            }
        }
        slab(k, f, [-0.12, len + 0.12], [fh - 0.14, fh + 0.1], [0.0, 0.14], &st.sill);
        // timber balconies along part of the first floors
        if i < 2 && c.floors > 2 {
            let wood = Mat::new(M_WOOD, [0.36, 0.25, 0.17]);
            let (a, b) = (len * 0.12, len * r.range(0.45, 0.6));
            let y = 2.0 * fh;
            cuboid_on(k, f, [a, b], [y - 0.15, y], [0.0, 1.0], &wood);
            let n = ((b - a) / 1.4).round() as usize;
            for j in 0..=n {
                let u = a + (b - a) * j as f32 / n as f32;
                bar(k, f, [u - 0.05, u + 0.05], [y, y + 0.95], [0.9, 1.0], &wood);
                k.beam(f.at(u, y - 0.85, 0.02), f.at(u, y - 0.1, 0.85), f.t, 0.09, 0.09, &wood);
            }
            for q in [0.5, 0.92] {
                cuboid_on(k, f, [a, b], [y + q, y + q + 0.07], [0.92, 0.98], &wood);
            }
        }
    }
    if c.w > 14.0 && c.d > 14.0 {
        let wd = (c.w.min(c.d) * 0.32).min(8.0);
        ring_roof(k, &st, c.x, c.z, wd, body, wd * 0.22, 0.5);
        // the walls of the light well, and its paved floor
        let (x, z) = ([c.x[0] + wd, c.x[1] - wd], [c.z[0] + wd, c.z[1] - wd]);
        for (f, len) in walls_of(x[0], x[1], z[0], z[1]) {
            let g = Fr { o: f.at(len, 0.0, 0.0), t: -f.t, n: -f.n };
            let (cs, _) = bays(len, 3.2, false);
            let mut ops = vec![];
            for fl in 0..c.floors {
                for u in &cs {
                    ops.push(Op { hood: 9, ..Op::new(K::Win, *u, 0.8, fl as f32 * fh + 0.9, 1.2) });
                }
            }
            wall(k, &Style { lite: true, ..st.clone() }, &g, len, 0.0, body, &ops, &st.wall_mat);
        }
    } else {
        let m = c.whole(Roof::Hip).rise(c.rise(c.w.min(c.d)));
        roof(k, &st, s, &m, r);
    }
    entrance(k, &st, s, c.z[0]);
}

/// The ground anchor of a space tether: raking buttresses round a spool hall, the cable rising from it.
fn tether(k: &mut Kb, c: &Cx, _r: &mut R) {
    let s = c.s;
    let w = c.w.min(c.d) * 0.5;
    let white = Mat::new(M_METAL, [0.86, 0.87, 0.9]);
    let dark = Mat::new(M_METAL, [0.3, 0.32, 0.36]);
    let g = Mat { col: Vec3::new(0.5, 0.62, 0.7), layer: 60, ..Mat::new(M_GLASS, [1.0; 3]) };
    let h = c.body.min(800.0);
    lathe(k, Vec3::ZERO, &[(w * 0.94, -s.plinth.max(0.3)), (w * 0.94, 6.0)], 40, 0.0, false, false, &g);
    lathe(k, Vec3::ZERO, &[(w * 0.97, 6.0), (w * 0.97, 9.0), (w * 0.6, 16.0), (w * 0.34, h * 0.1), (w * 0.16, h * 0.35), (w * 0.09, h * 0.7), (w * 0.07, h)], 40, 0.0, true, true, &white);
    for i in 0..12 {
        let a = i as f32 / 12.0 * TAU + PI / 12.0;
        let d = Vec3::new(a.cos(), 0.0, a.sin());
        let t = d.cross(Vec3::Y);
        k.beam(d * w * 0.96, d * w * 0.3 + Vec3::Y * h * 0.16, t, 5.0, 2.4, &dark);
        k.beam(d * w * 0.3 + Vec3::Y * h * 0.16, d * w * 0.1 + Vec3::Y * h * 0.62, t, 3.0, 1.8, &dark);
    }
    for f in [0.2f32, 0.4, 0.62, 0.86] {
        let rr = w * (0.36 - 0.27 * f);
        lathe(k, Vec3::ZERO, &[(rr * 0.8, h * f), (rr * 1.5, h * f + 3.0), (rr * 1.5, h * f + 9.0), (rr * 0.8, h * f + 12.0)], 32, 0.0, false, false, &g);
    }
    lathe(k, Vec3::ZERO, &[(1.2, h), (1.2, h + h * 0.6)], 8, 0.0, true, false, &dark);
    entrance(k, &c.st, s, -w * 0.94);
}

/// Standing stones: uprights in a ring, some with lintels, a few fallen.
fn stone_circle(k: &mut Kb, c: &Cx, r: &mut R) {
    let n = (c.s.p("stones", 18.0) as usize).clamp(8, 40);
    let sm = Mat::new(M_RUBBLE, [0.55, 0.54, 0.5]);
    let h = c.s.p("stone_height_m", 3.5);
    let rr = c.w.min(c.d) * 0.44;
    let at = |i: usize| {
        let a = i as f32 / n as f32 * TAU;
        (Vec3::new(a.cos(), 0.0, a.sin()) * rr, Vec3::new(-a.sin(), 0.0, a.cos()))
    };
    let stone = |k: &mut Kb, p: Vec3, t: Vec3, w: f32, hh: f32, d: f32, r: &mut R| {
        // a rough tapering slab, leaning a little
        let lean = Vec3::new(r.range(-0.06, 0.06), 1.0, r.range(-0.06, 0.06)).normalize();
        let f = t.cross(lean).normalize();
        let t = lean.cross(f);
        k.obox(p + lean * hh * 0.3, [t, lean, f], Vec3::new(w, hh * 0.45, d), &sm);
        k.obox(p + lean * hh * 0.82, [t, lean, f], Vec3::new(w * r.range(0.72, 0.95), hh * 0.18, d * 0.85), &sm);
    };
    for i in 0..n {
        if r.chance(0.1) {
            continue;
        }
        let (p, t) = at(i);
        let hh = h * r.range(0.8, 1.05);
        stone(k, p, t, r.range(0.55, 0.95), hh, r.range(0.3, 0.45), r);
    }
    // the inner trilithons
    for a in [0.4f32, 1.57, 2.74] {
        let d = Vec3::new(a.cos(), 0.0, a.sin());
        let t = Vec3::new(-a.sin(), 0.0, a.cos());
        let hh = h * 1.35;
        for sd in [-1.0f32, 1.0] {
            stone(k, d * rr * 0.4 + t * sd * 1.25, t, 0.8, hh, 0.45, r);
        }
        k.obox(d * rr * 0.4 + Vec3::Y * (hh + 0.3), [t, Vec3::Y, t.cross(Vec3::Y)], Vec3::new(2.3, 0.32, 0.5), &sm);
    }
    k.obox(Vec3::new(0.0, 0.25, rr * 0.05), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(1.6, 0.4, 0.7), &sm);
}

/// Dry-stone enclosure: a great curving wall with a chevron band, a passage and a conical tower inside.
fn enclosure(k: &mut Kb, c: &Cx, _r: &mut R) {
    let s = c.s;
    let sm = Mat { id: M_RUBBLE, ..Mat::tinted(M_RUBBLE) };
    let (a, b) = (c.w * 0.5 - 1.5, c.d * 0.5 - 1.5);
    let h = c.body.min(10.0);
    let n = 44;
    let p = |i: usize, e: f32| {
        let t = i as f32 / n as f32 * TAU;
        Vec3::new((a - e) * t.cos() * (1.0 + 0.04 * (3.0 * t).sin()), 0.0, (b - e) * t.sin())
    };
    for i in 0..n {
        // gaps for the doorways: the front, and one behind
        let m = (p(i, 0.0) + p(i + 1, 0.0)) * 0.5;
        if m.z < -b * 0.98 || (i % 22 == 5) {
            continue;
        }
        let q = [p(i, 0.0), p(i + 1, 0.0), p(i + 1, 2.6), p(i, 2.6)];
        let l = (q[1] - q[0]).length();
        let nn = Vec3::new(m.x * b / a, 0.0, m.z * a / b).normalize();
        let up = Vec3::Y * h;
        let bat = 0.5;
        let y0 = -Vec3::Y * s.plinth.max(0.3);
        let u = i as f32 * l;
        k.quad_uv([q[0] + y0, q[1] + y0, q[1] + up - nn * bat, q[0] + up - nn * bat], [[u, 0.0], [u + l, 0.0], [u + l, h], [u, h]], nn, &sm, [0.7, 0.7, 1.0, 1.0]);
        k.quad_uv([q[3] + y0, q[2] + y0, q[2] + up + nn * bat, q[3] + up + nn * bat], [[u, 0.0], [u + l, 0.0], [u + l, h], [u, h]], -nn, &sm, [0.7, 0.7, 1.0, 1.0]);
        k.quad_uv([q[0] + up - nn * bat, q[1] + up - nn * bat, q[2] + up + nn * bat, q[3] + up + nn * bat], [[u, 0.0], [u + l, 0.0], [u + l, 1.6], [u, 1.6]], Vec3::Y, &sm, [1.0; 4]);
        for (e, d) in [(0usize, -1.0f32), (1, 1.0)] {
            let t = (q[1] - q[0]).normalize() * d;
            let (o, inn) = if e == 0 { (q[0], q[3]) } else { (q[1], q[2]) };
            k.quad_uv([o + y0, inn + y0, inn + up + nn * bat, o + up - nn * bat], [[0.0, 0.0], [2.6, 0.0], [2.6, h], [0.0, h]], t, &sm, [0.9; 4]);
        }
    }
    let tp = Vec3::new(a * 0.45, 0.0, b * 0.3);
    lathe(k, tp, &[(3.0, -0.3), (2.0, h * 0.95), (1.8, h * 1.05)], 16, 0.0, true, true, &sm);
    for (x, z) in [(-a * 0.4, -b * 0.2), (-a * 0.15, b * 0.35), (a * 0.1, -b * 0.4)] {
        let q = Vec3::new(x, 0.0, z);
        lathe(k, q, &[(2.8, 0.0), (2.7, 2.1)], 14, 0.0, true, false, &Mat::new(M_MUD, [0.62, 0.45, 0.32]));
        lathe(k, q, &[(2.7, 2.1), (3.6, 1.75), (3.6, 1.9), (0.0, 5.0)], 14, 0.0, true, false, &Mat::new(M_THATCH, [0.58, 0.48, 0.28]));
        cuboid(k, [x - 0.45, x + 0.45], [0.0, 1.7], [z - 2.86, z - 2.6], &Mat::new(M_DOOR, [0.3, 0.2, 0.13]).layer(9));
    }
}

/// A market hall: an open arcade below, one long room above, a tiled roof with a bell turret.
fn market_hall(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    let floors = c.floors.max(2);
    let fh = if c.floors == 1 { c.fh * 0.62 } else { c.fh };
    let (x, z) = (c.x, c.z);
    let gh = fh.max(3.0);
    let timber = st.wall == WallKind::HalfTimber;
    let oak = Mat::new(M_WOOD, [0.24, 0.17, 0.11]).layer(1);
    // posts or stone piers carry the hall
    if timber {
        for (f, len) in walls_of(x[0] + 0.25, x[1] - 0.25, z[0] + 0.25, z[1] - 0.25) {
            let n = (len / 3.0).round().max(2.0) as usize;
            for i in 0..n {
                let u = len * i as f32 / n as f32;
                let p = f.at(u, 0.0, 0.0);
                square(k, p, &[(0.3, 0.0), (0.3, 0.4)], true, &st.plinth);
                column(k, p, 0.17, 0.4, gh, 3, &oak);
                for (d, q) in [(0.9, u + 0.9), (-0.9, u - 0.9)] {
                    let _ = d;
                    if q > 0.0 && q < len {
                        k.beam(f.at(u, gh - 1.1, 0.0), f.at(q, gh - 0.15, 0.0), f.n, 0.16, 0.14, &oak);
                    }
                }
            }
            // (out to the face of the wall it carries: no strip of ceiling shows outside it)
            cuboid_on(k, &f, [-0.27, len + 0.27], [gh - 0.3, gh], [-0.17, 0.27], &oak);
        }
    } else {
        for (f, len) in walls_of(x[0], x[1], z[0], z[1]) {
            let (cs, bw) = bays(len, 3.2, true);
            let ops: Vec<Op> = cs.iter().map(|u| Op { hood: 9, ..Op::new(K::Void(0.6), *u, bw - 0.7, 0.05, gh - 0.55) }.arched(1.0, false)).collect();
            wall(k, &st, &f, len, 0.0, gh, &ops, &st.wall_mat);
            let b = Fr { o: f.at(len, 0.0, -0.6), t: -f.t, n: -f.n };
            wall(k, &st, &b, len, 0.0, gh, &ops, &st.wall_mat);
        }
    }
    k.rect(Vec3::new(x[0], 0.06, z[1]), Vec3::X, -Vec3::Z, 0.0, c.w, 0.0, c.d, Vec2::ZERO, &Mat::new(M_COBBLE, [0.5, 0.48, 0.44]), [0.7, 0.7]);
    // the ceiling: the floor boards of the room above on joists
    let deck = Mat { id: M_TIMBER, ..oak };
    k.quad_uv([Vec3::new(x[0], gh - 0.02, z[0]), Vec3::new(x[1], gh - 0.02, z[0]), Vec3::new(x[1], gh - 0.02, z[1]), Vec3::new(x[0], gh - 0.02, z[1])], [[0.0, 0.0], [c.w, 0.0], [c.w, c.d], [0.0, c.d]], -Vec3::Y, &deck, [0.5; 4]);
    let inset = if timber { 0.42 } else { 0.6 };
    let n = ((c.d - inset * 2.0) / 0.9).round().clamp(2.0, 40.0) as usize;
    for i in 1..n {
        let zz = z[0] + inset + (c.d - inset * 2.0) * i as f32 / n as f32;
        cuboid(k, [x[0] + inset, x[1] - inset], [gh - 0.2, gh - 0.02], [zz - 0.06, zz + 0.06], &oak);
    }
    st.chimney = false;
    let rise = c.rise(c.w.min(c.d)).max(2.0);
    let m = Mass { y0: gh, ..Mass::new(x, z, floors - 1, fh, if s.seed % 2 == 0 { Roof::Hip } else { Roof::Gable }) }.rise(rise);
    mass(k, &st, s, &m, r);
    // stalls on the floor of the hall
    for i in 0..((c.d / 4.0) as usize).min(6) {
        for x in [-c.w * 0.22, c.w * 0.22] {
            let zz = z[0] + 2.4 + i as f32 * 4.0;
            if zz + 1.2 < z[1] - 0.8 {
                kit_market::counter(k, r, Vec3::new(x, 0.06, zz), 0.8, 0.5, true);
            }
        }
    }
    let y = m.top() + rise;
    let q = Vec3::new(0.0, 0.0, 0.0);
    let bw = (c.w * 0.1).clamp(0.55, 1.0);
    square(k, q, &[(bw * 0.9, y - 1.0), (bw * 0.9, y + 0.6), (bw, y + 0.6), (bw, y + 0.7)], true, &st.trim);
    for (sx, sz) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        column(k, q + Vec3::new(sx, 0.0, sz) * bw * 0.8, 0.07, y + 0.7, y + 1.9, 3, &st.trim);
    }
    lathe(k, q, &[(0.0, y + 0.95), (0.35, y + 1.0), (0.22, y + 1.5), (0.05, y + 1.7)], 10, 0.0, true, false, &Mat::new(M_METAL, [0.55, 0.42, 0.2]));
    square(k, q, &[(0.0, y + 1.9), (bw * 1.25, y + 1.9), (bw * 0.55, y + 2.4), (0.0, y + 3.9)], false, &st.roof_mat);
}

/// Granaries, latrines, smithies and other small working buildings.
fn outbuilding(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    if c.is(&["granary_raised"]) {
        // a boarded store on staddle stones
        let wood = Mat::new(M_TIMBER, [0.42, 0.33, 0.23]);
        let lift = 0.75;
        for i in 0..3 {
            for j in 0..3 {
                let p = Vec3::new(c.x[0] + 0.3 + (c.w - 0.6) * i as f32 / 2.0, 0.0, c.z[0] + 0.3 + (c.d - 0.6) * j as f32 / 2.0);
                lathe(k, p, &[(0.2, -s.plinth.max(0.3)), (0.13, lift - 0.28), (0.36, lift - 0.24), (0.3, lift - 0.12), (0.1, lift - 0.06)], 10, 0.0, true, true, &Mat::new(M_RUBBLE, [0.58, 0.56, 0.52]));
            }
        }
        st.wall_mat = wood;
        st.wall = WallKind::Timber;
        cuboid(k, [c.x[0] - 0.05, c.x[1] + 0.05], [lift - 0.08, lift + 0.1], [c.z[0] - 0.05, c.z[1] + 0.05], &Mat::new(M_WOOD, [0.3, 0.22, 0.15]));
        let m = Mass { y0: lift + 0.1, ..Mass::new(c.x, c.z, 1, (c.body - 0.4).max(1.5), Roof::Gable) }.faces([Fa::Blind; 4]).rise(c.w.min(c.d) * 0.55);
        mass(k, &st, s, &m, r);
        let f = c.front();
        leaves(k, &st, &f, [c.w * 0.5 - 0.42, c.w * 0.5 + 0.42], [lift + 0.12, lift + 1.5], 0.05);
        for i in 0..4 {
            slab(k, &f, [c.w * 0.5 - 0.4, c.w * 0.5 + 0.4], [-0.3, lift * (4 - i) as f32 / 5.0], [0.25 + i as f32 * 0.25, 0.5 + i as f32 * 0.25], &st.plinth);
        }
        return;
    }
    let smithy = c.is(&["smithy"]);
    let open = if smithy { (c.d * 0.34).min(3.4) } else { 0.0 };
    let m = Mass::new(c.x, [c.z[0] + open, c.z[1]], 1, c.body, if s.roof == "hip" { Roof::Hip } else { Roof::Gable }).faces(WALLS).rise(c.rise(c.w.min(c.d))).ridge_x(false);
    let mut hs = st.clone();
    if !smithy {
        hs.win_w = 0.6;
        hs.win_h = 0.5;
        hs.sill_h = c.body - 1.1;
        hs.chimney = false;
    }
    mass(k, &hs, s, &m, r);
    if smithy {
        // the open forge under a lean-to on posts, the great stack behind
        let oak = Mat::new(M_WOOD, [0.26, 0.18, 0.12]);
        let f = Fr::new(Vec3::new(c.x[0], 0.0, c.z[0] + open), Vec3::X);
        let (sf, fs) = eaves_mats(&st);
        roof_plane(k, f.at(-0.2, 2.35, open + 0.2), f.at(c.w + 0.2, 2.35, open + 0.2), f.at(c.w + 0.2, c.body - 0.1, 0.0), f.at(-0.2, c.body - 0.1, 0.0), 0.14, &st.roof_mat, &sf, &fs);
        for u in [0.2, c.w * 0.33, c.w * 0.67, c.w - 0.2] {
            column(k, f.at(u, 0.0, open - 0.2), 0.1, -s.plinth.max(0.3), 2.32, 3, &oak);
        }
        cuboid_on(k, &f, [0.0, c.w], [2.1, 2.3], [open - 0.3, open - 0.1], &oak);
        let hu = c.w * 0.18;
        cuboid_on(k, &f, [hu - 0.7, hu + 0.7], [0.0, 0.95], [0.1, 1.2], &st.plinth);
        cuboid_on(k, &f, [hu - 0.45, hu + 0.45], [0.95, 1.0], [0.25, 1.05], &Mat::new(M_PAINT, [0.9, 0.35, 0.1]));
        // the anvil on its block
        let a = f.at(c.w * 0.75, 0.0, open * 0.5);
        lathe(k, a, &[(0.26, 0.05), (0.26, 0.6)], 10, 0.0, true, true, &oak);
        cuboid(k, [a.x - 0.3, a.x + 0.22], [0.6, 0.85], [a.z - 0.1, a.z + 0.1], &Mat::new(M_METAL, [0.2, 0.2, 0.22]));
        chimney(k, &st, c.x[0] + c.w * 0.18, c.z[0] + open + 0.8, 0.5, c.body + m.rise + 0.9, 1.2, 1.0, 1);
        // its own door is level with the forge
        entrance(k, &Style { door_drop: 0.0, garden: false, ..st.clone() }, s, c.z[0] + open);
        // up to the open forge from the street
        cart_ramp(k, &st, &c.front(), c.w * 0.5, 2.2, st.door_drop);
    } else {
        entrance(k, &st, s, c.z[0]);
    }
}

/// An open-fronted shop in a bazaar or a Roman street: a wide arch with shutters, a counter and an awning.
fn stall_shop(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.shutter = None;
    let roman = c.is(&["taberna"]);
    let f = c.front();
    let hip = pitched(&s.roof);
    let mut m = c.whole(if hip { Roof::Hip } else { Roof::Flat }).rise(c.rise(c.w.min(c.d))).parapet(0.6);
    m.faces[0] = Fa::Skip;
    if st.party {
        m.faces[1] = Fa::Blind;
        m.faces[3] = Fa::Blind;
    }
    mass(k, &st, s, &m, r);
    let (ow, oh) = ((c.w - 0.9).min(3.2), 2.45f32.min(c.fh - 0.4));
    let mut ops = vec![Op { hood: 9, ..Op::new(K::Void(0.9), c.w * 0.5, ow, 0.05, oh) }.arched(if roman { 0.0 } else { 0.5 }, !roman)];
    for fl in 1..c.floors {
        let (cs, _) = bays(c.w, 2.2, true);
        for u in cs {
            ops.push(Op::new(K::Win, u, 0.75, fl as f32 * c.fh + 0.9, 1.1).arched(st.arch, st.pointed));
        }
    }
    wall(k, &st, &f, c.w, 0.0, c.body, &ops, &st.wall_mat);
    // inside: a dark back with shelves of goods, a counter with a gap at the door
    let g = f.shift(c.w * 0.5 - ow * 0.5, -0.9);
    // (up to above the soffit of the opening: no strip of sky over it)
    panel(k, &g, [-0.02, ow + 0.02], [0.0, oh + 0.25], 0.0, &Mat::new(M_WOOD, [0.20, 0.145, 0.10]).layer(1));
    let board = Mat::new(M_WOOD, [0.36, 0.27, 0.18]).layer(1);
    let mut shelves = vec![];
    for i in 0..3 {
        let y = 0.95 + i as f32 * 0.45;
        if y + 0.34 > oh {
            break;
        }
        slab(k, &g, [0.05, ow - 0.05], [y, y + 0.04], [0.0, 0.28], &board);
        shelves.push([g.at(0.10, y + 0.04, 0.145), g.at(ow - 0.10, y + 0.04, 0.145)]);
    }
    let mut tops = vec![];
    for u in [[0.0, ow * 0.5 - 0.5], [ow * 0.5 + 0.5, ow]] {
        slab(k, &g, u, [0.05, 0.85], [0.35, 0.88], &st.plinth);
        slab(k, &g, [u[0].max(0.02) - 0.02, (u[1] + 0.02).min(ow)], [0.85, 0.92], [0.3, 0.98], &board);
        for d in [0.47, 0.80] {
            tops.push([g.at(u[0], 0.92, d), g.at(u[1], 0.92, d)]);
        }
    }
    kit_market::stock(k, r, &s.trade, &tops, &shelves);
    let c1 = crate::architect::furniture::fabric(r.pick(&[[0.44, 0.20, 0.17], [0.24, 0.31, 0.40], [0.56, 0.47, 0.30]]));
    // the name is painted on the wall over the awning
    if c.body > oh + 0.62 {
        k.signs.push(crate::architect::signs::SignSpot::flat(f.at(c.w * 0.5, oh + 0.36, 0.0), f.n, ow, 0.4));
    }
    awning(k, &f, [0.25, c.w - 0.25], oh + 0.1, 1.0, &c1, &crate::architect::furniture::fabric([0.70, 0.67, 0.60]));
    steps(k, &st, &f, c.w * 0.5, 1.0, 0.03, st.door_drop);
}

// ------------------------------------------------------------------ whole buildings

pub fn building(s: &KitSpec) -> Mesh {
    compose(s).m
}

/// The blank sign boards on a building.
pub fn sign_spots(s: &KitSpec) -> Vec<crate::architect::signs::SignSpot> {
    compose(s).signs
}

/// The steps, porch and terrace that lead to the front door, as boxes to stand on: the drawn building is one mesh whose
/// collider is its walls, and goes away as the player walks in.
pub fn approach(s: &KitSpec) -> Vec<Tread> {
    compose(s).treads
}

fn compose(s: &KitSpec) -> Kb {
    let mut kb = compose_shell(s);
    super::super::kit_sites::name_sign(&mut kb, s);
    kb
}

fn frame_of(s: &KitSpec, st: Style) -> Cx<'_> {
    let (w, d) = (s.w.max(1.0), s.d.max(1.0));
    let (fh, floors) = (s.floor_h.max(2.2), s.floors.max(1));
    Cx { s, st, w, d, x: [-w * 0.5, w * 0.5], z: [-d * 0.5, d * 0.5], fh, floors, body: floors as f32 * fh }
}

fn compose_shell(s: &KitSpec) -> Kb {
    let mut kb = Kb::default();
    if super::super::kit_sites::building(&mut kb, s) {
        return kb;
    }
    let k = &mut kb;
    let st = style(s);
    let mut rng = R(s.seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
    let r = &mut rng;
    let c = &frame_of(s, st);
    let (w, d, floors) = (c.w, c.d, c.floors);
    let form = s.form.as_str();
    let (modern, house) = (matches!(c.st.age, Age::Modern | Age::Future), s.category == "residential");
    let asia = s.region == "east_asia" && !modern;
    // composers that lay their own base
    match form {
        "round" => return finish(kb, |k| round_house(k, c, r)),
        "lighthouse" => return finish(kb, |k| lighthouse(k, c, r)),
        "windmill" => return finish(kb, |k| windmill(k, c, r)),
        "cylinder_frame" => return finish(kb, |k| gasometer(k, c, r)),
        "racetrack" => return finish(kb, |k| racetrack(k, c, r)),
        "stone_circle" => return finish(kb, |k| stone_circle(k, c, r)),
        "enclosure" => return finish(kb, |k| enclosure(k, c, r)),
        "temple" => return finish(kb, |k| temple(k, c, r)),
        "pagoda" => return finish(kb, |k| pagoda(k, c, r)),
        "temple_east" => return finish(kb, |k| asian_hall(k, c, r)),
        "shikhara" => return finish(kb, |k| shikhara(k, c, r)),
        "pyramid" | "stepped" | "mound" => return finish(kb, |k| monument(k, c, r)),
        _ => {}
    }
    if c.is(&["granary_raised"]) {
        return finish(kb, |k| outbuilding(k, c, r));
    }
    let pz = match form {
        // the base is set back where the front opens onto its own terrace
        "sculpted" | "shells" => [c.z[0] + 5.0, c.z[1] - 2.0],
        _ => c.z,
    };
    plinth(k, &c.st, s, c.x, pz);
    match form {
        "church" | "cathedral" => church(k, c, r),
        "domed_church" => baroque(k, c, r),
        "mosque" => mosque(k, c, r),
        "sahel_mosque" => sahel(k, c, r),
        "castle" => castle(k, c, r),
        "gatehouse" => gatehouse(k, c, r),
        "clock_tower" => civic_classical(k, c, r),
        "palace" | "mansion" => mansion(k, c, r),
        "campus" => quad_college(k, c, r),
        "fire_station" => fire_station(k, c, r),
        "museum" => if modern { civic_modern(k, c, r) } else { civic_classical(k, c, r) },
        "mill" => watermill(k, c, r),
        "capsule" => capsule(k, c, r),
        "dome" | "domes" | "geodesic_dome" | "torus_hall" => dome_hall(k, c, r),
        "sculpted" | "shells" => culture(k, c, r),
        "needle" => tv_tower(k, c, r),
        "tether" => tether(k, c, r),
        "tower" | "tower_round" => bell_tower(k, c, r),
        "skyscraper" | "tower_block" | "green_tower" => tower(k, c, r, false),
        "arcology" | "terraced_green" => terraced(k, c, r),
        "stadium" | "arena" | "bowl" | "half_bowl" => bowl(k, c, r),
        "theatre" => civic_classical(k, c, r),
        "sawtooth" => factory(k, c, r),
        "power_station" => power_station(k, c, r),
        "mall" => big_box(k, c, r),
        "gas_station" => gas_station(k, c, r),
        "metro_entrance" | "bus_station" => transit_canopy(k, c, r),
        "main_stand" => if modern { civic_modern(k, c, r) } else { factory(k, c, r) },
        "station" => if modern { hall(k, c, r) } else { civic_classical(k, c, r) },
        "modern_villa" => villa_modern(k, c, r),
        "arcade" => market_hall(k, c, r),
        "marina" => marina(k, c, r),
        "parking" => kit_open::garage(k, c, r),
        "vertiport" => kit_open::vertiport(k, c, r),
        "fountain" => kit_open::fountain_house(k, c, r),
        "stepwell" => kit_open::stepwell(k, c, r),
        "airfield" | "airport" => hall(k, c, r),
        _ => match s.building.as_str() {
            "barn" | "tithe_barn" | "boathouse" => barn(k, c, r),
            "smithy" | "latrine_block" => outbuilding(k, c, r),
            "monastery" => quad_college(k, c, r),
            "basilica" => basilica(k, c, r),
            "thermae" | "hammam" => dome_hall(k, c, r),
            "domus" | "villa_rustica" | "courtyard_house" | "caravanserai" | "siheyuan" | "haveli" if w > 7.0 && d > 7.0 => courtyard(k, c, r),
            "mudbrick_house" => mud_house(k, c, r),
            "insula" => insula(k, c, r),
            "souk_shop" | "taberna" if !asia => stall_shop(k, c, r),
            // (a transit shed of the days before brick warehouses is built as houses were)
            "warehouse" | "data_center" | "cargo_terminal" => warehouse(k, c, r),
            "dock_shed" if c.st.age != Age::Old => warehouse(k, c, r),
            "hangar" | "airport_terminal" | "ferry_terminal" | "works_hall" => hall(k, c, r),
            "motel" => motel(k, c, r),
            "hotel" => if floors > 12 { tower(k, c, r, false) } else { flats(k, c, r) },
            "apartment_block" => flats(k, c, r),
            "informal_shack" | "self_built_house" => self_built(k, c, r),
            "eco_house" => eco_house(k, c, r),
            "supermarket" | "restaurant" | "cinema" => big_box(k, c, r),
            "villa_victorian" if w > 7.5 && d > 8.0 && !s.party_wall => villa_victorian(k, c, r),
            "townhouse_modern" => town_modern(k, c, r),
            "water_treatment" | "sewage_works" => works(k, c, r),
            "prison" => prison(k, c, r),
            "school" | "hospital" | "clinic" | "police_station" | "library" | "post_office" | "courthouse" => if modern && !(matches!(s.building.as_str(), "library" | "post_office" | "courthouse") && s.seed % 2 == 0) { civic_modern(k, c, r) } else { civic_classical(k, c, r) },
            _ if asia && matches!(c.st.wall, WallKind::HalfTimber) && floors <= 3 => asian_house(k, c, r),
            _ if s.category == "commercial" && modern && floors >= 3 && !matches!(s.building.as_str(), "shop_house" | "pub" | "inn") => offices(k, c, r),
            _ if house && modern && floors >= 4 => flats(k, c, r),
            _ if house && modern && !s.party_wall && pitched(&s.roof) => suburban(k, c, r),
            _ if c.st.age == Age::Old && matches!(s.region.as_str(), "middle_east" | "north_africa") => mud_house(k, c, r),
            _ if c.st.age == Age::Old && !matches!(s.building.as_str(), "insula") => vernacular(k, c, r),
            _ if s.category == "civic" => civic_classical(k, c, r),
            _ => row_house(k, c, r),
        },
    }
    kb
}

fn finish(mut kb: Kb, f: impl FnOnce(&mut Kb)) -> Kb {
    f(&mut kb);
    kb
}

pub(super) fn crenels(k: &mut Kb, x0: f32, x1: f32, z0: f32, z1: f32, y: f32, m: &Mat) {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Forms the canvas draws with its own code (or not as a building at all).
    const ELSEWHERE: [&str; 7] = ["park", "pitch", "construction_site", "rail_yard", "stone_circle", "mound", "racetrack"];

    /// One spec per building type and style it can plausibly meet.
    fn specs() -> Vec<(String, KitSpec)> {
        let j: serde_json::Value = serde_json::from_str(include_str!("../../rules/architect/buildings.json")).unwrap();
        let eras: serde_json::Value = serde_json::from_str(include_str!("../../rules/architect/eras.json")).unwrap();
        let styles = [
            ("medieval", "western_europe", "timber_frame", "clay_tile", "gable"),
            ("ancient", "mediterranean", "stone_render", "terracotta", "gable"),
            ("medieval", "middle_east", "mudbrick", "flat", "flat"),
            ("early_modern", "east_asia", "timber", "clay_tile", "hip"),
            ("industrial", "north_america", "brick", "slate", "gable"),
            ("modern", "north_america", "siding", "asphalt_shingle", "gable"),
            ("modern", "western_europe", "concrete", "membrane", "flat"),
            ("near_future", "western_europe", "timber_glass", "solar", "shed"),
        ];
        let mut out = vec![];
        for (key, b) in j["buildings"].as_object().unwrap() {
            let mid = |k: &str, d: f32| b[k].as_array().map_or(d, |a| (a[0].as_f64().unwrap() + a[1].as_f64().unwrap()) as f32 * 0.5);
            let form = b["form"].as_str().unwrap_or("").to_string();
            let area = mid("area_m2", 100.0).min(9000.0);
            let w = (area * mid("aspect", 0.8).clamp(0.05, 1.0)).sqrt();
            let mut params = vec![];
            for (k, v) in b["form_params"].as_object().into_iter().flatten() {
                if let Some(v) = v.as_f64() {
                    params.push((k.clone(), v as f32));
                }
            }
            // which ages build it: from the lists in eras.json
            let known: Vec<&str> = eras["eras"].as_object().unwrap().iter().filter(|(_, e)| e.to_string().contains(&format!("\"{key}\""))).map(|(n, _)| n.as_str()).collect();
            for (i, (era, region, wall, roof_mat, roof)) in styles.iter().enumerate() {
                if !known.is_empty() && !known.contains(era) {
                    continue;
                }
                let roof = b["roof"].as_str().unwrap_or(roof).to_string();
                let floors = (mid("floors", 1.0).round() as u32).clamp(1, 24);
                let s = KitSpec {
                    form: form.clone(), category: b["category"].as_str().unwrap_or("").into(), building: key.clone(), era: era.to_string(), region: region.to_string(), tier: "middle".into(),
                    wall: wall.to_string(), roof_mat: roof_mat.to_string(), roof_h: if roof == "flat" { 0.6 } else { w * 0.35 }, roof, w, d: area / w, floors, floor_h: b["floor_height_m"].as_f64().unwrap_or(3.0) as f32,
                    plinth: [0.4, 1.0, 2.8, 0.5][i % 4], door_drop: [0.2, 0.6, 2.6, 0.3][i % 4], ground: if b["category"] == "residential" { [-0.2, -0.6, 0.0, -0.3][i % 4] } else { 0.0 }, party_wall: i % 3 == 0 && w < 9.0, roof_color: [0.4, 0.3, 0.3], params: params.clone(), seed: 11 + i as u64 * 7, ..Default::default()
                };
                out.push((format!("{key}/{era}/{region}/{wall}"), s));
            }
        }
        out
    }

    #[test]
    fn every_type_is_bounded_and_repeatable() {
        let (mut worst, mut bad) = ((0, String::new()), vec![]);
        for (name, s) in specs() {
            let m = building(&s);
            assert!(m.vertices.iter().all(|v| v.pos.iter().chain(&v.uv).all(|x| x.is_finite())), "{name}: not finite");
            assert_eq!(m.vertices.iter().map(|v| v.pos).collect::<Vec<_>>(), building(&s).vertices.iter().map(|v| v.pos).collect::<Vec<_>>(), "{name}: not repeatable");
            if ELSEWHERE.contains(&s.form.as_str()) {
                continue;
            }
            let t = m.triangles();
            let house = s.category == "residential" && s.w * s.d < 220.0 && s.floors < 4;
            if t < 150 || t > if house { 9_500 } else if s.w * s.d > 2500.0 { 32_000 } else { 26_000 } {
                bad.push(format!("{name}: {t} triangles"));
            }
            if t > worst.0 {
                worst = (t, name.clone());
            }
            // only eaves, steps, awnings and balconies leave the footprint (sails and wheels aside)
            if s.form != "windmill" {
                let (lo, hi) = m.bounds();
                let o = [-s.w * 0.5 - lo.x, hi.x - s.w * 0.5, hi.z - s.d * 0.5, -s.d * 0.5 - lo.z];
                if o[0] > 2.6 || o[1] > 2.6 || o[2] > 2.6 || o[3] > 7.0 {
                    bad.push(format!("{name}: overhangs {o:.1?} on {:.0}x{:.0}", s.w, s.d));
                }
            }
        }
        println!("largest: {} {}", worst.0, worst.1);
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    /// Rays from outside must meet front faces, with no two surfaces fighting for the same place.
    #[test]
    fn faces_look_out_and_do_not_fight() {
        let n: usize = std::env::var("KIT_RAYS").ok().and_then(|v| v.parse().ok()).unwrap_or(9);
        let check = |i: usize, name: &str, s: &KitSpec| -> Option<String> {
            if ELSEWHERE.contains(&s.form.as_str()) || (n < 20 && i % 3 != 0) {
                return None;
            }
            let m = building(s);
            let tris: Vec<([Vec3; 3], Vec3, u32)> = m.indices.chunks(3).map(|t| {
                let p = [0, 1, 2].map(|j| Vec3::from(m.vertices[t[j] as usize].pos));
                (p, (p[1] - p[0]).cross(p[2] - p[0]), m.vertices[t[0] as usize].flags)
            }).collect();
            let (lo, hi) = m.bounds();
            let (c, e) = ((lo + hi) * 0.5, (hi - lo).length() * 0.5);
            let (mut hits, mut back, mut fight) = (0usize, 0usize, 0usize);
            let (mut wb, mut wf) = (Vec3::ZERO, Vec3::ZERO);
            for dir in [Vec3::new(0.35, -0.3, 1.0), Vec3::new(-1.0, -0.35, 0.3), Vec3::new(0.3, -0.5, -1.0), Vec3::new(1.0, -0.25, -0.2), Vec3::new(0.2, -1.0, 0.15)] {
                let dir = dir.normalize();
                let (a, b) = dir.any_orthonormal_pair();
                for q in 0..n * n {
                    let (u, v) = (((q % n) as f32 + 0.517) / n as f32 * 2.0 - 1.0, ((q / n) as f32 + 0.483) / n as f32 * 2.0 - 1.0);
                    // aim through the box so tall towers still get their share
                    let o = c + (a * u + b * v) * e * 0.72 - dir * e * 3.0;
                    let mut near: [(f32, usize); 2] = [(f32::MAX, 0); 2];
                    for (j, (p, nn, _)) in tris.iter().enumerate() {
                        let det = nn.dot(dir);
                        if det.abs() < 1e-7 {
                            continue;
                        }
                        let t = nn.dot(p[0] - o) / det;
                        if t >= near[1].0 {
                            continue;
                        }
                        let x = o + dir * t;
                        let inside = |sg: f32| (0..3).all(|w| (p[(w + 1) % 3] - p[w]).cross(x - p[w]).dot(*nn) * sg >= 0.0);
                        if inside(1.0) {
                            if t < near[0].0 {
                                near = [(t, j), near[0]];
                            } else {
                                near[1] = (t, j);
                            }
                        }
                    }
                    // below the pavement nobody sees
                    if near[0].0 == f32::MAX || (o + dir * near[0].0).y < -s.plinth.min(s.door_drop) {
                        continue;
                    }
                    hits += 1;
                    let (t0, t1) = (&tris[near[0].1], &tris[near[1].1]);
                    if t0.1.dot(dir) > 0.0 {
                        back += 1;
                        wb = o + dir * near[0].0;
                    }
                    if near[1].0 - near[0].0 < 0.0015 && t0.2 != t1.2 && t0.1.dot(dir) < 0.0 && t1.1.dot(dir) < 0.0 && t0.1.normalize().dot(t1.1.normalize()) > 0.99 {
                        fight += 1;
                        wf = o + dir * near[0].0;
                        if n > 20 && fight % 8 == 1 {
                            println!("{name}: at {wf:.2} normal {:.1} materials {} {}", t0.1.normalize(), t0.2 & 255, t1.2 & 255);
                        }
                    }
                }
            }
            // a stray ray or two finds a crack; a missing or doubled wall takes many
            if back * 100 > hits.max(400) || fight * 100 > hits.max(400) {
                return Some(format!("{name}: {back} back ({wb:.1}), {fight} fighting ({wf:.1}) of {hits}; box {lo:.0} {hi:.0}"));
            }
            None
        };
        let all = specs();
        let bad: Vec<String> = std::thread::scope(|sc| {
            let jobs: Vec<_> = (0..4).map(|q| sc.spawn({
                let (all, check) = (&all, &check);
                move || all.iter().enumerate().skip(q).step_by(4).filter_map(|(i, (n, s))| check(i, n, s)).collect::<Vec<_>>()
            })).collect();
            jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
        });
        assert!(bad.is_empty(), "{} specs\n{}", bad.len(), bad.join("\n"));
    }
}
