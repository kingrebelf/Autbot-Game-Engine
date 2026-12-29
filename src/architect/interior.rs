//! Drawing a building's rooms: finishes by era, wealth and use, and the furniture of furniture.rs.
//!
//! Each storey is two meshes. The inner one holds everything seen from the rooms: floor finishes, wall linings,
//! skirtings, door and window casings, curtains, ceilings. The outer one ("shell", seen from afar) holds the
//! outside wall faces with window frames and glass. Stairs are one mesh each, door leaves and furniture are
//! entities of shared unit meshes, small wall things and lamps are grouped by room. What a body bumps into is a
//! few plain boxes buried inside the walls and floors. Every kit entity keeps its recipe in `data.kit.i`.
//!
//! Walls are built in a face frame: x along the wall (centred), y up from the storey's floor, z out of the wall
//! into the space it faces.

use super::draw::Painter;
use super::floorplan::{BuildingPlan, Door, Item, Level, Room, SLAB_M};
use super::furniture::*;
use super::geom::{hash_str, Axis, Obb, Rng};
use super::halls::{self, Frame};
use super::kit::*;
use super::props::indoor::{Dresser, Spot};
use crate::lights::EntityLight;
use crate::roomlight::RoomLight;
use crate::treegen::Mesh;
use glam::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::f32::consts::PI;

// ------------------------------------------------------------------ recipes

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Recipe {
    Furn(FurnSpec),
    Group(GroupSpec),
    Rooms(StoreySpec),
    Shell(ShellSpec),
    Stair(StairSpec),
    Leaf(LeafSpec),
    Signs(super::doorplates::SignSpec),
}

/// Several small pieces of one room as one mesh: (piece, [x, y, z] of its foot from the group's centre, yaw).
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GroupSpec {
    pub size: [f32; 3],
    pub parts: Vec<(FurnSpec, [f32; 3], f32)>,
}

/// An opening in a wall face, along the face from its middle.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Hole {
    pub a: f32,
    pub b: f32,
    pub y0: f32,
    pub y1: f32,
    /// door | opening | window
    pub kind: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RoomSpec {
    pub kind: String,
    pub rect: [f32; 4],
    pub outdoor: bool,
    /// Wall depth behind each face (half an inner wall, all of an outer one), faces in the order z0, x1, z1, x0.
    pub back: [f32; 4],
    pub holes: [Vec<Hole>; 4],
    /// Stairwells through the floor and the ceiling.
    pub floor_voids: Vec<[f32; 4]>,
    pub ceil_voids: Vec<[f32; 4]>,
    pub ceiling: bool,
    /// Height of a ceiling hung below the storey's (0 = none).
    #[serde(skip_serializing_if = "no_drop")]
    pub lower: f32,
    pub seed: u64,
    /// Posts, girders and marked bays of sheds and parking decks (halls.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<Frame>,
}

fn no_drop(v: &f32) -> bool {
    *v == 0.0
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct StoreySpec {
    pub era: String,
    pub region: String,
    pub tier: String,
    pub building: String,
    pub level: u32,
    /// width, wall height, depth
    pub size: [f32; 3],
    pub rooms: Vec<RoomSpec>,
}

/// The outside faces of a building's walls.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ShellSpec {
    pub era: String,
    pub size: [f32; 3],
    pub thick: f32,
    /// holes by side (z0, x1, z1, x0) with heights from the ground floor
    pub holes: [Vec<Hole>; 4],
}

/// One stair: flights [rect, direction, y0, y1, risers], landings [rect, y], rails [guard?, from, to, height].
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct StairSpec {
    pub era: String,
    pub tier: String,
    pub public: bool,
    pub size: [f32; 3],
    pub flights: Vec<([f32; 4], [f32; 2], f32, f32, u32)>,
    pub landings: Vec<([f32; 4], f32)>,
    pub rails: Vec<(bool, [f32; 3], [f32; 3], f32)>,
    /// An escalator: grooved steel steps and rubber rails.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub moving: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LeafSpec {
    pub kind: String,
    pub era: String,
    pub tier: String,
    pub size: [f32; 2],
    pub public: bool,
    pub seed: u64,
}

impl Recipe {
    fn key(&self) -> String {
        key_of("i", self)
    }

    /// The mesh in the unit box of its entity.
    pub fn unit(&self) -> Mesh {
        let mut m = self.model();
        grain_along(&mut m, Vec3::from(self.size()));
        // (the rooms know themselves which of them are open to the sky)
        if !matches!(self, Recipe::Rooms(_) | Recipe::Shell(_)) {
            m.vertices.iter_mut().for_each(|v| v.flags |= INDOORS);
        }
        m
    }

    /// What `model` divides its metres by.
    fn size(&self) -> [f32; 3] {
        match self {
            Recipe::Furn(f) => f.size,
            Recipe::Group(g) => g.size,
            Recipe::Rooms(s) => s.size,
            Recipe::Shell(s) => s.size,
            Recipe::Stair(s) => s.size,
            Recipe::Signs(s) => s.size,
            Recipe::Leaf(s) => [s.size[0], s.size[1], 0.05],
        }
    }

    fn model(&self) -> Mesh {
        match self {
            Recipe::Furn(f) => furniture_unit(f),
            Recipe::Group(g) => {
                let mut k = Kb::default();
                for (f, at, yaw) in &g.parts {
                    let mut o = Kb::default();
                    o.m = furniture(f);
                    k.place(&o, Vec3::from(*at), *yaw);
                }
                unitize(k.m, Vec3::from(g.size), 0.0)
            }
            Recipe::Rooms(s) => unitize(centred(rooms_mesh(s), s.size), Vec3::from(s.size), s.size[1] * 0.5),
            Recipe::Shell(s) => unitize(centred(shell_mesh(s), s.size), Vec3::from(s.size), s.size[1] * 0.5),
            Recipe::Stair(s) => unitize(centred(stair_mesh(s), s.size), Vec3::from(s.size), s.size[1] * 0.5),
            Recipe::Signs(s) => unitize(centred(super::doorplates::mesh(s), s.size), Vec3::from(s.size), s.size[1] * 0.5),
            Recipe::Leaf(s) => unitize(leaf_mesh(s), Vec3::new(s.size[0], s.size[1], 0.05), s.size[1] * 0.5),
        }
    }
}

fn centred(mut m: Mesh, size: [f32; 3]) -> Mesh {
    for v in &mut m.vertices {
        v.pos[0] -= size[0] * 0.5;
        v.pos[2] -= size[2] * 0.5;
    }
    m
}

pub fn from_recipe(v: &serde_json::Value) -> Option<Mesh> {
    serde_json::from_value::<Recipe>(v.clone()).ok().map(|r| r.unit())
}

// ------------------------------------------------------------------ faces

/// The middle, yaw, along-wall axis and length of a rectangle's sides seen from inside (z0, x1, z1, x0).
fn sides(r: [f32; 4]) -> [(Vec2, f32, Vec2, f32); 4] {
    let [x0, z0, x1, z1] = r;
    let (cx, cz) = ((x0 + x1) * 0.5, (z0 + z1) * 0.5);
    [
        (Vec2::new(cx, z0), 0.0, Vec2::X, x1 - x0),
        (Vec2::new(x1, cz), -PI * 0.5, Vec2::Y, z1 - z0),
        (Vec2::new(cx, z1), PI, -Vec2::X, x1 - x0),
        (Vec2::new(x0, cz), PI * 0.5, -Vec2::Y, z1 - z0),
    ]
}

/// The same sides looking outwards.
fn outer_sides(r: [f32; 4]) -> [(Vec2, f32, Vec2, f32); 4] {
    sides(r).map(|(m, yaw, t, l)| (m, yaw + PI, -t, l))
}

fn side_axis(i: usize) -> Axis {
    if i % 2 == 0 { Axis::X } else { Axis::Z }
}

fn rect_at(r: [f32; 4], i: usize) -> f32 {
    [r[1], r[2], r[3], r[0]][i]
}

/// `r` without the parts under `cut`.
fn minus(r: [f32; 4], cut: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let mut v = vec![r];
    for c in cut {
        let mut n = vec![];
        for [x0, z0, x1, z1] in v {
            let (a, b, p, q) = (c[0].max(x0), c[2].min(x1), c[1].max(z0), c[3].min(z1));
            if b - a < 0.01 || q - p < 0.01 {
                n.push([x0, z0, x1, z1]);
                continue;
            }
            n.extend([[x0, z0, x1, p], [x0, q, x1, z1], [x0, p, a, q], [b, p, x1, q]].into_iter().filter(|r| r[2] - r[0] > 0.01 && r[3] - r[1] > 0.01));
        }
        v = n;
    }
    v
}

/// A band of wall skin from y0 to y1 with the holes left out, at depth z.
#[allow(clippy::too_many_arguments)]
fn skin(k: &mut Kb, x0: f32, x1: f32, y0: f32, y1: f32, z: f32, holes: &[Hole], m: &Mat, uv: Vec2) {
    let mut cuts: Vec<f32> = vec![x0, x1];
    for h in holes {
        cuts.extend([h.a, h.b].into_iter().filter(|c| *c > x0 && *c < x1));
    }
    cuts.sort_by(f32::total_cmp);
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        if b - a < 0.002 {
            continue;
        }
        let mid = (a + b) * 0.5;
        let mut y = y0;
        let mut hs: Vec<&Hole> = holes.iter().filter(|h| h.a < mid && mid < h.b).collect();
        hs.sort_by(|p, q| p.y0.total_cmp(&q.y0));
        for h in hs {
            k.rect_n(Vec3::Z * z, Vec3::X, Vec3::Y, a, b, y, h.y0.min(y1), uv, m, [1.0; 2], Vec3::Z);
            y = y.max(h.y1);
        }
        k.rect_n(Vec3::Z * z, Vec3::X, Vec3::Y, a, b, y, y1, uv, m, [1.0; 2], Vec3::Z);
    }
}

/// A moulding along the wall, stopping at the holes it would cross.
#[allow(clippy::too_many_arguments)]
fn strip(k: &mut Kb, half: f32, y0: f32, y1: f32, out: f32, holes: &[Hole], pad: f32, m: &Mat) {
    let mut x = -half;
    let mut hs: Vec<(f32, f32)> = holes.iter().filter(|h| h.y0 < y1 && h.y1 > y0).map(|h| (h.a - pad, h.b + pad)).collect();
    hs.push((half, half));
    hs.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (a, b) in hs {
        if a - x > 0.01 {
            // top, front and ends; the back and foot are never seen
            k.bx([x, y0, 0.0], [a, y1, out], m);
        }
        x = x.max(b);
    }
}

/// The outline of a moulding, (along the wall's face, out of it), as points with normals: round where the outline turns
/// gently, sharp at its arrises.
fn outline(prof: &[(f32, f32)]) -> Vec<[(Vec2, Vec2); 2]> {
    let dir = |i: usize| {
        let d = Vec2::from(prof[i + 1]) - Vec2::from(prof[i]);
        Vec2::new(-d.y, d.x).normalize_or_zero()
    };
    let n = prof.len().saturating_sub(1);
    (0..n)
        .map(|i| {
            let me = dir(i);
            let meet = |j: usize| if j < n && dir(j).dot(me) > 0.75 { (dir(j) + me).normalize() } else { me };
            [(prof[i].into(), if i > 0 { meet(i - 1) } else { me }), (prof[i + 1].into(), meet(i + 1))]
        })
        .collect()
}

/// A moulding along the wall whose outline is (height, out of the wall), from its foot up. It stops `pad` before the
/// holes it would cross.
fn moulding(k: &mut Kb, half: f32, y0: f32, prof: &[(f32, f32)], holes: &[Hole], pad: f32, m: &Mat) {
    let top = y0 + prof.iter().map(|p| p.0).fold(0.0, f32::max);
    let faces = outline(prof);
    for (a, b) in runs(half, y0, top, holes, pad) {
        for [(p, np), (q, nq)] in &faces {
            let v = |x: f32, p: &Vec2| v3(x, y0 + p.x, p.y);
            let n = |n: &Vec2| v3(0.0, n.x, n.y);
            quad_n(k, [v(a, p), v(b, p), v(b, q), v(a, q)], [n(np), n(np), n(nq), n(nq)], [[a, p.x + p.y], [b, p.x + p.y], [b, q.x + q.y], [a, q.x + q.y]], m);
        }
    }
}

/// `quad_uv` with a normal at each corner.
fn quad_n(k: &mut Kb, p: [Vec3; 4], n: [Vec3; 4], uv: [[f32; 2]; 4], m: &Mat) {
    let face = (p[2] - p[0]).cross(p[3] - p[1]);
    if face.length_squared() < 1e-12 {
        return;
    }
    let i: Vec<u32> = (0..4).map(|j| k.m.vert_ex(p[j], n[j], m.col, 0.0, uv[j], m.id, 1.0, m.layer >> 8, m.layer)).collect();
    if face.dot(n[0] + n[2]) >= 0.0 {
        k.m.quad(i[0], i[1], i[2], i[3]);
    } else {
        k.m.quad(i[0], i[3], i[2], i[1]);
    }
}

/// The stretches of a wall between its holes from y0 to y1.
fn runs(half: f32, y0: f32, y1: f32, holes: &[Hole], pad: f32) -> Vec<(f32, f32)> {
    let mut hs: Vec<(f32, f32)> = holes.iter().filter(|h| h.y0 < y1 && h.y1 > y0).map(|h| (h.a - pad, h.b + pad)).collect();
    hs.push((half, half));
    hs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut x, mut out) = (-half, vec![]);
    for (a, b) in hs {
        if a - x > 0.01 {
            out.push((x, a));
        }
        x = x.max(b);
    }
    out
}

/// The moulded frame round an opening: `prof` is (away from the opening, out of the wall), mitred at the head.
fn casing(k: &mut Kb, h: &Hole, y0: f32, prof: &[(f32, f32)], m: &Mat) {
    for [(p, np), (q, nq)] in outline(prof) {
        for (x, s) in [(h.a, -1.0f32), (h.b, 1.0)] {
            let v = |y: f32, p: Vec2| v3(x + s * p.x, y, p.y);
            let n = |n: Vec2| v3(s * n.x, 0.0, n.y);
            quad_n(k, [v(y0, p), v(h.y1 + p.x, p), v(h.y1 + q.x, q), v(y0, q)], [n(np), n(np), n(nq), n(nq)], [[y0, p.x], [h.y1, p.x], [h.y1, q.x], [y0, q.x]], m);
        }
        let v = |x: f32, p: Vec2| v3(x, h.y1 + p.x, p.y);
        let n = |n: Vec2| v3(0.0, n.x, n.y);
        quad_n(k, [v(h.a - p.x, p), v(h.b + p.x, p), v(h.b + q.x, q), v(h.a - q.x, q)], [n(np), n(np), n(nq), n(nq)], [[h.a, p.x], [h.b, p.x], [h.b, q.x], [h.a, q.x]], m);
    }
}

/// Veneer or boarding on a wall: sheets about `wide` metres across with the grain upright, a thin gap between.
#[allow(clippy::too_many_arguments)]
fn sheets(k: &mut Kb, half: f32, y0: f32, y1: f32, z: f32, wide: f32, holes: &[Hole], m: &Mat, seed: u64) {
    let n = (half * 2.0 / wide).round().max(1.0) as usize;
    let m = along_grain(m);
    let dark = Mat { col: m.col * 0.25, ..m };
    for i in 0..n {
        let (a, b) = (-half + half * 2.0 * i as f32 / n as f32, -half + half * 2.0 * (i + 1) as f32 / n as f32);
        for (p, q, z, m) in [(a + 0.0015, b - 0.0015, z, &m), (b - 0.004, b + 0.004, z - 0.002, &dark)] {
            let at = k.m.vertices.len();
            skin(k, p, q, y0, y1, z, holes, m, Vec2::ZERO);
            let board = ((seed as usize + i * 13) % 64) as f32 * 4.0;
            k.m.vertices[at..].iter_mut().for_each(|v| v.uv = [v.uv[1], v.uv[0] - (a + b) * 0.5 + board]);
        }
    }
}

/// Framed panelling up to `top`: a plinth, stiles and rails standing out of a field of panels, and a capping.
fn wainscot(k: &mut Kb, half: f32, top: f32, holes: &[Hole], m: &Mat, seed: u64) {
    sheets(k, half, 0.0, top, 0.0, 0.7, holes, m, seed);
    let t = 0.018;
    // the frame's arrises are run with a small moulding down to the panel
    let bevel = 0.012;
    let mut bar = |a: f32, b: f32, y0: f32, y1: f32| {
        k.bx([a, y0, 0.0], [b, y1, t], m);
        let m = Mat { col: m.col * 0.92, ..along_grain(m) };
        let mut lip = |p: [Vec3; 4], n: Vec3| k.quad_uv(p, p.map(|v| if n.x != 0.0 { [v.y, v.x + v.z] } else { [v.x, v.y + v.z] }), n.normalize(), &m, [1.0; 4]);
        if b - a > y1 - y0 {
            lip([v3(a, y1, t), v3(b, y1, t), v3(b, y1 + bevel, 0.001), v3(a, y1 + bevel, 0.001)], v3(0.0, t, bevel));
            lip([v3(a, y0, t), v3(b, y0, t), v3(b, y0 - bevel, 0.001), v3(a, y0 - bevel, 0.001)], v3(0.0, -t, bevel));
        } else {
            lip([v3(b, y0, t), v3(b, y1, t), v3(b + bevel, y1, 0.001), v3(b + bevel, y0, 0.001)], v3(t, 0.0, bevel));
            lip([v3(a, y0, t), v3(a, y1, t), v3(a - bevel, y1, 0.001), v3(a - bevel, y0, 0.001)], v3(-t, 0.0, bevel));
        }
    };
    let mid = (top > 1.6).then_some(0.95f32);
    for (a, b) in runs(half, 0.0, top, holes, 0.07) {
        if b - a < 0.12 {
            continue;
        }
        bar(a, b, 0.0, 0.2);
        bar(a, b, top - 0.1, top);
        if let Some(y) = mid {
            bar(a, b, y, y + 0.09);
        }
        let n = ((b - a) / 0.75).round().max(1.0) as usize;
        for i in 0..=n {
            let x = (a + (b - a) * i as f32 / n as f32).clamp(a + 0.045, b - 0.045);
            for (y0, y1) in match mid {
                Some(y) => vec![(0.2, y), (y + 0.09, top - 0.1)],
                None => vec![(0.2, top - 0.1)],
            } {
                bar(x - 0.045, x + 0.045, y0, y1);
            }
        }
    }
}

/// A quarter round of `n` steps in an outline, setting off up the wall (`upright`) or straight out of it.
fn arc(from: (f32, f32), to: (f32, f32), upright: bool, n: usize) -> impl Iterator<Item = (f32, f32)> {
    (0..=n).map(move |i| {
        let t = i as f32 / n as f32 * PI * 0.5;
        let (s, c) = (t.sin(), 1.0 - t.cos());
        let (u, v) = if upright { (s, c) } else { (c, s) };
        (from.0 + (to.0 - from.0) * u, from.1 + (to.1 - from.1) * v)
    })
}

/// The outline of a skirting board `h` high: a plain board with an eased top, or a torus and ogee in the old houses.
fn skirting(h: f32, old: bool) -> Vec<(f32, f32)> {
    let mut p = vec![(0.0, 0.016)];
    if old && h > 0.13 {
        p.push((h - 0.06, 0.016));
        p.extend([(h - 0.058, 0.021), (h - 0.052, 0.024), (h - 0.046, 0.021), (h - 0.044, 0.016)]);
        p.extend(arc((h - 0.04, 0.016), (h - 0.012, 0.007), true, 3));
    } else {
        p.extend(arc((h - 0.012, 0.016), (h, 0.006), true, 3));
    }
    p.push((h, 0.0));
    p
}

/// The outline of a cornice, from its foot `h` below the ceiling, reaching `out` along it.
fn cornice(h: f32, out: f32, rich: bool) -> Vec<(f32, f32)> {
    let mut p = vec![(0.0, 0.0), (0.0, 0.008)];
    if rich {
        p.extend([(h * 0.12, 0.008), (h * 0.14, 0.015), (h * 0.2, 0.018), (h * 0.26, 0.015), (h * 0.28, 0.01)]);
        p.extend(arc((h * 0.3, 0.012), (h * 0.8, out * 0.72), true, 5));
        p.extend([(h * 0.8, out * 0.8), (h * 0.9, out * 0.86), (h * 0.9, out), (h, out)]);
    } else {
        p.extend(arc((0.006, 0.008), (h - 0.006, out), true, 6));
        p.push((h, out));
    }
    p
}

// ------------------------------------------------------------------ finishes

#[derive(Clone, Copy, PartialEq)]
enum Floor {
    /// One surface: its material draws the boards, tiles or sheets.
    Laid,
    /// Stones of all sizes.
    Flags,
}

struct Finish {
    wall: Mat,
    /// one wall in another colour
    accent: Option<Mat>,
    /// height, lining below it, a rail on top
    dado: Option<(f32, Mat, bool)>,
    panels: bool,
    skirt: Option<(f32, Mat)>,
    trim: Mat,
    cornice: bool,
    floor: (Floor, Mat, Mat),
    ceiling: Mat,
    /// Mineral tiles in a metal grid.
    grid: bool,
    /// The floor's sheet turned up the wall in a cove.
    coved: bool,
    beams: bool,
    /// 0 none, 1 blind, 2 curtains
    curtains: u8,
    cloth: Mat,
}

fn finish(kind: &str, e: u8, tier: u8, level: u32, s: &StoreySpec, seed: u64) -> Finish {
    let kind = super::terminal::finish_like(kind);
    let mut r = Rng::new(seed ^ 0x51);
    // what runs through the whole house (trim, floors) is drawn from the building, not the room
    let mut hr = Rng::new(hash_str(&s.building) ^ (s.size[0] * 1000.0) as u64);
    let pick = |r: &mut Rng, v: &[[f32; 3]]| v[r.int(0, v.len() as i64 - 1) as usize];
    let plaster = |c: [f32; 3]| Mat::new(M_PLASTER, c);
    let wet = matches!(kind, "bathroom" | "shower_room" | "wc" | "accessible_wc" | "washroom" | "squat_wc" | "laundry" | "baths" | "changing");
    let cook = matches!(kind, "kitchen" | "kitchen_diner" | "cookhouse" | "commercial_kitchen" | "buttery");
    let work = matches!(kind, "garage" | "warehouse_floor" | "factory_floor" | "plant_room" | "workshop" | "smithy_floor" | "fab_lab" | "greenhouse" | "byre" | "stable" | "granary_floor" | "storage" | "lift" | "hangar" | "parking_deck" | "apparatus_bay");
    let sacred = matches!(kind, "nave" | "sanctuary" | "cella");
    // a shop has the look of its trade: see `shop_floor`
    let trade = kind.starts_with("shop_").then_some(kind);
    let kind = if trade.is_some() { "shop" } else { kind };
    let public = matches!(kind, "sales_floor" | "shop" | "lobby" | "concourse" | "classroom" | "ward" | "exam_room" | "waiting" | "open_office" | "office" | "meeting" | "dining_hall" | "hall_open" | "taproom" | "auditorium");
    let circulation = matches!(kind, "corridor" | "landing" | "entry" | "vestibule" | "stair");
    let sleep = matches!(kind, "bedroom" | "master_bedroom" | "suite" | "guest_room" | "dormitory" | "chamber" | "solar" | "cubiculum");
    let live = matches!(kind, "living" | "dining" | "study" | "library_room" | "great_hall" | "hall_living" | "triclinium" | "tablinum" | "meeting");
    let look = super::civic::look_of(&s.building, kind);
    // (corridors, stairs and lockers of sheds, plants and stations are not a house's either)
    let home = look.is_none() && !matches!(super::Library::get().category(&s.building), "industrial" | "transport") && !matches!(s.building.as_str(), b if ["airport", "school", "university", "clinic", "office", "market", "hospital", "station", "factory", "warehouse"].iter().any(|k| b.contains(k)));
    let oak = pick(&mut hr, &[[0.6, 0.45, 0.3], [0.46, 0.32, 0.21], [0.68, 0.54, 0.38], [0.54, 0.41, 0.29]]);
    // (a board's width is the house's own; before planing mills they were wide, nailed and gappy)
    let planks = |c: [f32; 3], hr: &mut Rng| match e {
        0..=2 => boards(c, 0.24, true),
        3 => boards(c, 0.19, true),
        4 if tier < 3 => boards(c, 0.15, true),
        4 => herringbone(c, 0.08),
        _ if tier >= 3 && hr.chance(0.5) => herringbone(c, 0.09),
        _ => boards(c, [0.07, 0.12, 0.18][hr.int(0, 2) as usize], false),
    };
    let plank = planks(oak, &mut hr);
    let beam = bare(&wood([0.3, 0.2, 0.13]));
    let earth = Mat::new(M_MUD, [0.45, 0.35, 0.25]);
    let stone = flagstone(pick(&mut hr, &[[0.55, 0.52, 0.47], [0.6, 0.55, 0.46], [0.48, 0.48, 0.47]]));
    let stone2 = flagstone([0.38, 0.37, 0.36]);
    let white = Mat::new(M_PAINT, [0.92, 0.91, 0.88]);
    let mut f = Finish {
        wall: plaster([0.9, 0.88, 0.84]),
        accent: None,
        dado: None,
        panels: false,
        skirt: Some((0.12, white)),
        trim: white,
        cornice: false,
        floor: laid(plank),
        ceiling: plaster([0.92, 0.915, 0.9]),
        grid: false,
        coved: false,
        beams: false,
        curtains: if sleep || live { 2 } else { 0 },
        cloth: fabric([0.5, 0.45, 0.4]),
    };
    match e {
        0 => {
            f.wall = Mat::new(M_MUD, [0.56, 0.45, 0.33]);
            f.skirt = None;
            f.trim = beam;
            f.floor = laid(earth);
            f.ceiling = Mat::new(M_THATCH, [0.6, 0.5, 0.3]);
            f.beams = true;
            f.curtains = 0;
        }
        1 => {
            // painted plaster over a dark socle, tesserae or tile underfoot
            f.wall = limewash(if tier < 2 { [0.84, 0.79, 0.69] } else { pick(&mut r, &[[0.82, 0.73, 0.55], [0.87, 0.83, 0.75], [0.56, 0.28, 0.21]]) });
            f.dado = Some((0.9, limewash(if tier < 2 { [0.52, 0.35, 0.27] } else { [0.35, 0.18, 0.15] }), true));
            f.ceiling = limewash([0.88, 0.86, 0.8]);
            f.skirt = None;
            f.trim = beam;
            f.floor = if tier < 1 { laid(earth) } else if tier < 3 { laid(quarry_tile([0.52, 0.38, 0.31], 0.3)) } else { laid(checkered(stone_slabs([0.84, 0.82, 0.77], 0.4))) };
            f.beams = true;
            f.curtains = 0;
        }
        2 => {
            f.wall = if sacred || tier >= 3 { Mat::new(M_STONE, [0.72, 0.68, 0.6]) } else { limewash(pick(&mut r, &[[0.85, 0.81, 0.72], [0.81, 0.76, 0.67]])) };
            f.skirt = None;
            f.trim = beam;
            f.floor = if level > 0 { laid(boards([0.44, 0.33, 0.23], 0.24, true)) } else if tier < 2 && !sacred { laid(earth) } else { (Floor::Flags, stone, stone2) };
            f.ceiling = bare(&wood([0.36, 0.26, 0.17]));
            f.beams = true;
            f.panels = tier >= 3 && live;
            f.curtains = 0;
        }
        3 | 4 => {
            let paper = pick(&mut r, &[[0.53, 0.57, 0.49], [0.63, 0.52, 0.47], [0.52, 0.55, 0.59], [0.75, 0.7, 0.59], [0.44, 0.32, 0.3]]);
            let trim = if tier >= 3 { white } else { [Mat::new(M_PAINT, [0.3, 0.2, 0.13]), white, Mat::new(M_PAINT, [0.55, 0.52, 0.42])][hr.int(0, 2) as usize] };
            f.trim = trim;
            f.skirt = Some((0.2, trim));
            let papered = e == 4 && home && tier >= 1 && (sleep || live || circulation);
            f.wall = if papered {
                wallpaper(paper, if sleep { 1 + r.int(0, 1) as u32 } else if live && tier >= 2 { 0 } else { 3 })
            } else if e == 3 {
                limewash([0.86, 0.83, 0.76])
            } else {
                plaster([0.86, 0.83, 0.76])
            };
            f.cornice = tier >= 2 && home && !work;
            f.panels = tier >= 3 && live;
            if f.panels {
                f.dado = Some((1.03, trim, false));
            }
            f.beams = e == 3 && tier < 3;
            if e == 4 && (circulation || public) {
                f.dado = Some((1.0, wall_paint([0.31, 0.35, 0.31], true), true));
            }
            if e == 4 && circulation && home && tier >= 2 && level == 0 {
                f.floor = laid(checkered(floor_tile([0.8, 0.77, 0.7], 0.2)));
            } else if cook || wet {
                f.floor = laid(quarry_tile([0.45, 0.32, 0.27], 0.23));
            }
        }
        5 => {
            f.wall = plaster(pick(&mut r, if home { &[[0.88, 0.87, 0.83], [0.83, 0.85, 0.84], [0.9, 0.86, 0.79], [0.8, 0.83, 0.79]] } else { &[[0.9, 0.9, 0.89], [0.88, 0.89, 0.9]] }));
            if home && (sleep || live) && r.chance(0.6) {
                f.accent = Some(plaster(pick(&mut r, &[[0.43, 0.5, 0.51], [0.55, 0.58, 0.5], [0.64, 0.53, 0.47], [0.36, 0.4, 0.46], [0.73, 0.68, 0.6]])));
            }
            f.panels = home && tier >= 3 && (live || kind == "entry");
            f.cornice = home && tier >= 3 && !work && !wet;
            f.curtains = if home && (sleep || live) { 2 } else if home && (cook || wet) { 1 } else { 0 };
            if public || !home && !work {
                let c = pick(&mut hr, &[[0.42, 0.44, 0.47], [0.4, 0.42, 0.4], [0.48, 0.46, 0.43]]);
                f.floor = match kind {
                    "office" | "open_office" | "meeting" | "auditorium" => laid(carpet_tile(c)),
                    "taproom" | "dining_hall" => f.floor,
                    "sales_floor" | "lobby" | "concourse" | "shop" => laid(floor_tile([0.76, 0.75, 0.72], 0.6)),
                    _ => laid(vinyl([0.63, 0.65, 0.63])),
                };
                f.skirt = Some((0.1, plain([0.25, 0.27, 0.29], 0.6)));
                f.grid = matches!(kind, "office" | "open_office" | "meeting" | "corridor" | "classroom" | "waiting" | "exam_room" | "ward");
                if matches!(kind, "corridor" | "classroom" | "ward" | "waiting" | "exam_room" | "stair") {
                    f.dado = Some((1.1, wall_paint(pick(&mut hr, &[[0.63, 0.69, 0.7], [0.69, 0.71, 0.63], [0.75, 0.69, 0.6]]), true), true));
                }
            } else if sleep && hr.chance(0.6) {
                let c = pick(&mut r, &[[0.62, 0.58, 0.52], [0.5, 0.52, 0.55], [0.68, 0.62, 0.54]]);
                f.floor = laid(carpet(c));
            } else if cook {
                f.floor = [laid(floor_tile([0.36, 0.37, 0.38], 0.6)), laid(floor_tile([0.55, 0.49, 0.42], 0.45)), f.floor, laid(checkered(floor_tile([0.8, 0.79, 0.76], 0.3)))][r.int(0, 3) as usize].clone();
                if home && r.chance(0.6) {
                    f.accent = Some(plaster(pick(&mut r, &[[0.55, 0.61, 0.55], [0.63, 0.55, 0.48], [0.46, 0.53, 0.58], [0.74, 0.65, 0.48]])));
                }
            }
        }
        _ => {
            f.wall = plain([0.88, 0.89, 0.9], 0.5);
            f.accent = Some(plain([0.6, 0.65, 0.68], 0.5));
            f.trim = plain([0.35, 0.38, 0.41], 0.4);
            f.skirt = Some((0.08, f.trim));
            f.floor = laid(floor_tile([0.62, 0.64, 0.66], 1.0));
            f.ceiling = plain([0.92, 0.93, 0.94], 0.6);
            f.curtains = 0;
        }
    }
    if e >= 4 && (wet || kind == "commercial_kitchen") {
        // glazed tiles, to the shoulder at home and to the lintel in public
        let c = pick(&mut r, &[[0.89, 0.9, 0.89], [0.77, 0.83, 0.81], [0.79, 0.82, 0.86], [0.87, 0.85, 0.79]]);
        f.dado = Some((if e == 4 { 1.4 } else { 2.1 }, wall_tile(c, if e == 4 { r.int(0, 1) as u32 } else { r.int(0, 3) as u32 }), true));
        f.skirt = None;
        f.accent = None;
        if e >= 5 {
            f.floor = [laid(floor_tile([0.44, 0.45, 0.46], 0.3)), laid(checkered(floor_tile([0.85, 0.85, 0.83], 0.15))), laid(floor_tile([0.71, 0.68, 0.62], 0.45))][r.int(0, 2) as usize];
        }
    }
    if work && e >= 4 {
        f.wall = if kind == "storage" || kind == "lift" { f.wall } else { painted_masonry([0.82, 0.81, 0.78], e == 4) };
        f.floor = laid(floated([0.55, 0.55, 0.53]));
        f.skirt = None;
        f.accent = None;
        f.dado = None;
        f.cornice = false;
        f.curtains = 0;
        if kind == "parking_deck" {
            // concrete as it left the forms, darker where tyres run
            f.wall = floated([0.56, 0.56, 0.54]);
            f.ceiling = floated([0.52, 0.52, 0.5]);
            f.floor = laid(floated([0.42, 0.42, 0.41]));
        }
    } else if work {
        f.floor = if e >= 3 { (Floor::Flags, stone, stone2) } else { laid(earth) };
        f.curtains = 0;
    }
    if sacred && e >= 1 {
        f.floor = (Floor::Flags, stone, stone2);
        f.wall = if e >= 5 { f.wall } else { Mat::new(M_STONE, [0.78, 0.74, 0.66]) };
        f.dado = None;
        f.accent = None;
        f.skirt = None;
    }
    if let Some(t) = trade.filter(|_| e >= 2) {
        let c = pick(&mut r, &[[0.78, 0.77, 0.73], [0.62, 0.6, 0.56], [0.46, 0.34, 0.29], [0.83, 0.82, 0.8]]);
        match super::Library::get().trade_floor(&t[5..]) {
            "boards" if e >= 3 => f.floor = laid(plank),
            "stone" if e < 5 => f.floor = (Floor::Flags, stone, stone2),
            "stone" => f.floor = laid(checkered(stone_slabs([0.79, 0.77, 0.73], 0.8))),
            "tiles" if e >= 4 => f.floor = if r.chance(0.5) { laid(checkered(floor_tile(c, 0.3))) } else { laid(floor_tile(c, 0.3)) },
            _ => {}
        }
        if e >= 4 {
            f.wall = plaster(pick(&mut r, &[[0.9, 0.88, 0.83], [0.78, 0.81, 0.77], [0.84, 0.78, 0.68], [0.68, 0.72, 0.73], [0.82, 0.8, 0.78]]));
        }
        if matches!(e, 4 | 5) && matches!(&t[5..], "bakery" | "butcher" | "fishmonger" | "takeaway" | "cafe" | "greengrocer") {
            // where food is sold the walls are glazed as high as hands and trolleys reach
            f.dado = Some((1.38, wall_tile(pick(&mut r, &[[0.88, 0.88, 0.85], [0.6, 0.7, 0.66], [0.84, 0.81, 0.73], [0.55, 0.63, 0.69]]), 1), true));
            f.skirt = None;
        }
    }
    if kind == "taproom" && (4..=5).contains(&e) {
        // dark panelling to the shoulder under a deep colour
        let dark = wood(pick(&mut hr, &[[0.2, 0.12, 0.07], [0.28, 0.17, 0.1], [0.16, 0.11, 0.08]]));
        f.wall = plaster(pick(&mut hr, &[[0.25, 0.3, 0.26], [0.37, 0.21, 0.19], [0.71, 0.64, 0.5], [0.24, 0.28, 0.33]]));
        f.dado = Some((1.15, dark, true));
        f.trim = dark;
        f.skirt = Some((0.16, dark));
    }
    if kind == "dining_hall" && e == 5 {
        f.accent = Some(if hr.chance(0.3) { Mat::new(M_BRICK, [0.55, 0.3, 0.22]) } else { plaster(pick(&mut hr, &[[0.27, 0.33, 0.3], [0.52, 0.33, 0.26], [0.27, 0.3, 0.36]])) });
    }
    if kind == "lobby" && e == 5 {
        let c = pick(&mut hr, &[[0.85, 0.83, 0.79], [0.72, 0.68, 0.62], [0.32, 0.33, 0.35]]);
        f.floor = laid(stone_slabs(c, 0.9));
        f.accent = Some(wood(oak));
    }
    if kind == "prayer_hall" {
        f.floor = laid(carpet([0.4, 0.19, 0.17]));
    }
    if let Some(look) = look {
        civic_finish(&mut f, look, kind, e, &mut r, &mut hr);
    }
    // terminals: terrazzo or stone in large slabs, one wall of each room in timber or a colour
    if super::terminal::plans(&s.building) && public && e >= 5 {
        let a = [[0.74, 0.71, 0.65], [0.55, 0.56, 0.57], [0.7, 0.71, 0.71], [0.4, 0.41, 0.42]][hr.int(0, 3) as usize];
        f.floor = if hr.chance(0.6) { laid(terrazzo(a, 1.2)) } else { laid(stone_slabs(shade(a, 0.95), 1.2)) };
        f.accent = Some([wood([0.55, 0.43, 0.31]), plaster([0.35, 0.42, 0.45]), wood([0.36, 0.27, 0.2]), plaster([0.52, 0.47, 0.4])][hr.int(0, 3) as usize]);
    }
    // cloth that goes with the walls
    let c = pick(&mut r, if e < 5 { &[[0.42, 0.2, 0.19], [0.25, 0.32, 0.27], [0.6, 0.53, 0.4], [0.28, 0.3, 0.37]] } else { &[[0.78, 0.74, 0.67], [0.52, 0.55, 0.57], [0.66, 0.56, 0.48], [0.45, 0.49, 0.45], [0.85, 0.83, 0.8]] });
    f.cloth = if e < 5 && tier >= 3 { velvet(c) } else { fabric(c) };
    f
}

fn laid(m: Mat) -> (Floor, Mat, Mat) {
    (Floor::Laid, m, m)
}

/// Public buildings: what the room is for decides the walls and the floor, the period decides what that looked like.
fn civic_finish(f: &mut Finish, look: &str, kind: &str, e: u8, r: &mut Rng, hr: &mut Rng) {
    let pick = |r: &mut Rng, v: &[[f32; 3]]| v[r.int(0, v.len() as i64 - 1) as usize];
    let old = e < 5;
    let (plaster, gloss, tile) = (|c: [f32; 3]| wall_paint(c, false), |c: [f32; 3]| wall_paint(c, true), |c: [f32; 3]| painted_masonry(c, e < 5));
    let hall = matches!(kind, "corridor" | "stair" | "landing" | "lift" | "waiting");
    let sheet = |c: [f32; 3]| laid(vinyl(c));
    let carpet = |c: [f32; 3]| laid(carpet_tile(c));
    let quarry = laid(quarry_tile([0.43, 0.31, 0.26], 0.2));
    let check = laid(checkered(floor_tile([0.8, 0.78, 0.73], 0.3)));
    let raw = laid(floated([0.56, 0.56, 0.54]));
    let boards = f.floor;
    // the paint the whole building was done in
    let dado = if old { pick(hr, &[[0.31, 0.36, 0.31], [0.38, 0.29, 0.22], [0.34, 0.21, 0.19], [0.3, 0.34, 0.38]]) } else { pick(hr, &[[0.56, 0.63, 0.66], [0.6, 0.65, 0.58], [0.69, 0.63, 0.54], [0.54, 0.56, 0.61]]) };
    let vinyl = pick(hr, &[[0.6, 0.63, 0.62], [0.55, 0.58, 0.62], [0.64, 0.6, 0.54]]);
    f.accent = None;
    f.panels = false;
    f.beams = e == 3 && matches!(look, "" | "carpet" | "library");
    f.cornice = old && matches!(look, "" | "carpet" | "library");
    f.curtains = if !old && matches!(look, "" | "carpet" | "library" | "lab") && !hall { 1 } else { 0 };
    f.grid = matches!(e, 5 | 6) && matches!(look, "" | "carpet" | "library" | "lab" | "kids");
    f.wall = plaster(if old { [0.87, 0.82, 0.7] } else { pick(hr, &[[0.9, 0.9, 0.88], [0.91, 0.89, 0.84], [0.87, 0.89, 0.9]]) });
    f.dado = if old { Some((1.35, gloss(dado), true)) } else if hall { Some((1.05, gloss(dado), true)) } else { None };
    if !old {
        f.floor = sheet(vinyl);
        f.skirt = Some((0.1, plain([0.25, 0.27, 0.29], 0.6)));
        f.coved = matches!(look, "lab" | "theatre" | "wet" | "plant");
    } else if hall {
        f.floor = check;
    } else if e == 4 && matches!(look, "" | "carpet") && hr.chance(0.6) {
        f.floor = laid(lino(pick(hr, &[[0.4, 0.3, 0.23], [0.33, 0.37, 0.32], [0.44, 0.38, 0.3]])));
    }
    match look {
        "grand" => {
            if old {
                f.wall = dressed_stone([0.77, 0.74, 0.68]);
                f.dado = Some((1.1, dressed_stone([0.42, 0.37, 0.32]), true));
                f.floor = check;
                f.cornice = true;
            } else {
                let c = pick(hr, &[[0.72, 0.69, 0.63], [0.6, 0.61, 0.62], [0.78, 0.76, 0.72]]);
                f.floor = if hr.chance(0.45) { laid(terrazzo(c, 1.5)) } else { laid(stone_slabs(c, 0.8)) };
                f.accent = Some(if hr.chance(0.6) { wood([0.58, 0.43, 0.28]) } else { gloss(shade(dado, 0.7)) });
                f.skirt = Some((0.1, plain([0.2, 0.2, 0.21], 0.5)));
            }
        }
        "court" => {
            let w = if old { [0.32, 0.2, 0.13] } else { pick(hr, &[[0.52, 0.37, 0.24], [0.41, 0.28, 0.18], [0.6, 0.46, 0.31]]) };
            f.dado = Some((2.2, wood(w), true));
            f.trim = wood(shade(w, 0.85));
            f.skirt = Some((0.18, f.trim));
            f.cornice = true;
            f.floor = if old { boards } else { carpet(pick(hr, &[[0.29, 0.32, 0.36], [0.36, 0.25, 0.24], [0.3, 0.34, 0.31]])) };
        }
        "carpet" if !old => f.floor = carpet(pick(hr, &[[0.38, 0.4, 0.43], [0.41, 0.41, 0.39], [0.34, 0.37, 0.38]])),
        "library" => {
            f.dado = if old { Some((1.0, wood([0.32, 0.19, 0.11]), true)) } else { None };
            f.accent = (!old).then(|| plaster(shade(dado, 0.85)));
            f.floor = if old { boards } else { carpet(pick(hr, &[[0.45, 0.38, 0.33], [0.33, 0.37, 0.37], [0.42, 0.42, 0.4]])) };
        }
        "kids" => {
            f.accent = Some(plaster(pick(r, &[[0.88, 0.74, 0.47], [0.6, 0.74, 0.66], [0.56, 0.68, 0.78], [0.84, 0.62, 0.54]])));
            f.floor = if old { boards } else { sheet(pick(r, &[[0.56, 0.62, 0.5], [0.5, 0.59, 0.65], [0.7, 0.63, 0.51]])) };
        }
        "lab" => {
            f.wall = plaster([0.92, 0.93, 0.92]);
            f.dado = if old { Some((1.5, wall_tile([0.89, 0.88, 0.83], 1), true)) } else if matches!(kind, "treatment_area" | "resus" | "icu" | "ward_open" | "ward_bay" | "patient_room" | "recovery") { Some((1.05, gloss(dado), true)) } else { None };
            f.floor = if old { quarry } else { sheet(pick(hr, &[[0.66, 0.71, 0.72], [0.7, 0.7, 0.66], [0.58, 0.67, 0.64]])) };
        }
        "theatre" => {
            f.wall = if old { plaster([0.91, 0.91, 0.88]) } else { gloss([0.8, 0.86, 0.84]) };
            f.dado = Some((2.1, if old { wall_tile([0.9, 0.9, 0.87], 0) } else { gloss([0.73, 0.8, 0.78]) }, true));
            f.skirt = None;
            f.floor = if old { check } else { sheet([0.53, 0.6, 0.61]) };
        }
        "cell" => {
            f.wall = tile([0.84, 0.83, 0.76]);
            f.dado = Some((1.25, tile(if old { [0.4, 0.42, 0.34] } else { pick(hr, &[[0.52, 0.6, 0.6], [0.62, 0.58, 0.48], [0.5, 0.54, 0.6]]) }), false));
            f.skirt = None;
            f.trim = plain([0.24, 0.27, 0.3], 0.5);
            f.floor = if old { (Floor::Flags, flagstone([0.44, 0.43, 0.41]), flagstone([0.28, 0.27, 0.26])) } else { laid(epoxy([0.45, 0.46, 0.46])) };
            f.ceiling = soffit([0.8, 0.8, 0.77]);
        }
        "heavy" | "plant" => {
            f.wall = tile(if old { [0.86, 0.83, 0.74] } else { [0.82, 0.82, 0.79] });
            f.dado = Some((1.5, tile(if old { shade(dado, 1.1) } else { shade(dado, 0.8) }), old));
            f.skirt = None;
            f.floor = if old { if look == "plant" { check } else { quarry } } else if look == "plant" { laid(epoxy(pick(hr, &[[0.42, 0.45, 0.46], [0.38, 0.43, 0.4], [0.46, 0.45, 0.43]]))) } else { raw };
            f.ceiling = soffit([0.74, 0.74, 0.72]);
        }
        "gallery" => {
            f.wall = if old { plaster(pick(r, &[[0.41, 0.21, 0.19], [0.27, 0.33, 0.28], [0.27, 0.3, 0.36], [0.5, 0.43, 0.32]])) } else { plaster([0.92, 0.92, 0.9]) };
            f.dado = if old { Some((0.95, wood([0.3, 0.18, 0.11]), true)) } else { None };
            f.accent = (!old && r.chance(0.6)).then(|| plaster(pick(r, &[[0.28, 0.31, 0.35], [0.42, 0.27, 0.24], [0.31, 0.37, 0.36]])));
            f.cornice = old;
            f.floor = if old { boards } else { laid(super::furniture::boards([0.66, 0.52, 0.36], 0.18, false)) };
        }
        "gym" => {
            f.floor = laid(super::furniture::boards([0.74, 0.58, 0.4], 0.07, false));
            f.wall = if old { f.wall } else { tile([0.87, 0.87, 0.84]) };
            f.dado = Some((2.0, if old { wood([0.42, 0.27, 0.16]) } else { gloss(dado) }, true));
        }
        "wet" => {
            f.wall = plaster([0.92, 0.93, 0.92]);
            f.dado = Some((2.1, (|c| wall_tile(c, if old { 1 } else { 0 }))(if old { [0.92, 0.91, 0.86] } else { pick(hr, &[[0.9, 0.92, 0.92], [0.7, 0.82, 0.86], [0.84, 0.88, 0.8]]) }), true));
            f.skirt = None;
            f.floor = if old { quarry } else { laid(floor_tile([0.47, 0.49, 0.5], 0.1)) };
        }
        "stand" => {
            f.wall = tile([0.84, 0.84, 0.82]);
            f.dado = Some((1.6, tile(pick(hr, &[[0.5, 0.23, 0.21], [0.25, 0.32, 0.46], [0.23, 0.37, 0.29], [0.25, 0.25, 0.27]])), false));
            f.skirt = None;
            f.floor = raw;
            f.ceiling = soffit([0.72, 0.72, 0.7]);
        }
        _ => {}
    }
    if e >= 6 && matches!(look, "" | "carpet" | "lab" | "wet" | "theatre") {
        f.ceiling = plain([0.94, 0.95, 0.96], 0.5);
        f.trim = plain([0.5, 0.54, 0.58], 0.4);
    }
}

/// The height of a room's ceiling: small rooms in tall storeys of public buildings get one hung to suit them, above
/// their windows, doors and tallest piece.
fn ceiling_of(p: &BuildingPlan, l: &Level, li: usize, r: &Room, wall_h: f32) -> f32 {
    let small = (r.rect[2] - r.rect[0]).min(r.rect[3] - r.rect[1]);
    let voids = l.voids.iter().chain(p.levels.get(li + 1).iter().flat_map(|a| a.voids.iter())).any(|v| overlap(r.rect, *v));
    if p.plan != "civic" || r.outdoor || voids || matches!(r.kind.as_str(), "stair" | "lift") || super::civic::is_void(&r.kind) {
        return wall_h;
    }
    let mut h = (2.55 + 0.32 * small).max(2.7);
    for w in l.windows.iter().filter(|w| w.room == r.id) {
        h = h.max(w.head + 0.15);
    }
    for d in l.doors.iter().filter(|d| d.a == r.id || d.b == r.id) {
        h = h.max(d.height + 0.35);
    }
    for i in l.items.iter().filter(|i| i.room == r.id && i.kind != "light") {
        h = h.max(if i.mount_height > 0.0 { i.mount_height + i.height * 0.5 } else { i.height } + 0.25);
    }
    if h < wall_h - 0.35 { r3c((h * 10.0).round() / 10.0) } else { wall_h }
}

/// The finish of a floor inside a rectangle of `room`: its top is at y = 0.
fn lay_floor(k: &mut Kb, r: [f32; 4], room: [f32; 4], f: &(Floor, Mat, Mat), rng: &mut Rng) {
    let [x0, z0, x1, z1] = r;
    let (w, d) = (x1 - x0, z1 - z0);
    // tiles are set out from the middle of the room, so the cut ones run round the edge and none is a sliver
    let side = laid_in(&f.1);
    let mut from = |a: f32, b: f32| (a + b) * 0.5 - side * (rng.int(4, 60) as f32 + if ((b - a) * 0.5).rem_euclid(side) < side * 0.45 { 0.5 } else { 0.0 });
    let (ox, oz) = (from(room[0], room[2]), from(room[1], room[3]));
    // boards run the long way
    let turn = f.1.id == M_WOOD && room[3] - room[1] > room[2] - room[0];
    let flat = |k: &mut Kb, a: f32, b: f32, c: f32, e: f32, y: f32, m: &Mat| {
        let q = |x: f32, z: f32| if turn { [z - oz, x - ox] } else { [x - ox, z - oz] };
        k.quad_uv([Vec3::new(a, y, c), Vec3::new(a, y, e), Vec3::new(b, y, e), Vec3::new(b, y, c)], [q(a, c), q(a, e), q(b, e), q(b, c)], Vec3::Y, m, [1.0; 4]);
    };
    let tone = |m: &Mat, t: f32| Mat { col: m.col * t, ..*m };
    match f.0 {
        Floor::Laid => flat(k, x0, x1, z0, z1, 0.0, &f.1),
        Floor::Flags => {
            flat(k, x0, x1, z0, z1, -0.006, &f.2);
            // courses of different depth, stones of different length and out of different beds of the quarry: grey, buff
            // and brown, one now and then laid later
            let beds = [[1.0, 1.0, 1.0], [1.05, 1.0, 0.92], [0.93, 1.0, 1.08], [1.08, 0.98, 0.86]];
            let k0 = ((w * d) / 250.0).sqrt().max(1.0);
            let mut z = z0;
            while z < z1 - 0.02 {
                let dz = (rng.range([0.32, 0.82]) * k0).min(z1 - z);
                let dz = if z1 - z - dz < 0.25 { z1 - z } else { dz };
                let mut x = x0;
                while x < x1 - 0.02 {
                    let dx = rng.range([0.34, 1.2]) * k0;
                    let dx = if x1 - x - dx < 0.3 { x1 - x } else { dx };
                    let bed = Vec3::from(beds[rng.int(0, 3) as usize]);
                    let deep = if rng.chance(0.14) { rng.range([0.5, 0.64]) } else { rng.range([0.7, 1.12]) };
                    let m = Mat { col: f.1.col * bed * deep, ..f.1 };
                    // a deep course is often made up of two shallow stones
                    let cut = if dz > 0.55 && dx < 0.62 && rng.chance(0.7) { z + dz * rng.range([0.38, 0.62]) } else { z + dz };
                    flat(k, x + 0.006, x + dx - 0.006, z + 0.006, cut - 0.006, 0.0, &m);
                    if cut < z + dz {
                        flat(k, x + 0.006, x + dx - 0.006, cut + 0.006, z + dz - 0.006, 0.0, &tone(&m, rng.range([0.72, 1.25])));
                    }
                    x += dx;
                }
                z += dz;
            }
        }
    }
}

// ------------------------------------------------------------------ rooms

/// Bars of a window by the age: sashes, casements, leaded lights.
fn window_frame(k: &mut Kb, h: &Hole, z: f32, e: u8) {
    let (a, b, y0, y1) = (h.a, h.b, h.y0, h.y1);
    let (w, hh) = (b - a, y1 - y0);
    let m = match e {
        0..=2 => wood([0.32, 0.22, 0.14]),
        3 | 4 => Mat::new(M_PAINT, [0.9, 0.89, 0.85]),
        5 => Mat::new(M_PAINT, [0.93, 0.93, 0.92]),
        _ => plain([0.25, 0.27, 0.29], 0.4),
    };
    let t = 0.055;
    let mut bar = |x0: f32, x1: f32, p: f32, q: f32, dz: f32| k.bx([x0, p, z - dz], [x1, q, z + dz], &m);
    bar(a, b, y0, y0 + t, 0.035);
    bar(a, b, y1 - t, y1, 0.035);
    bar(a, a + t, y0 + t, y1 - t, 0.035);
    bar(b - t, b, y0 + t, y1 - t, 0.035);
    let lights = match e {
        0..=2 => (w / 0.4).round(),
        3 | 4 => (w / 1.0).round(),
        _ => (w / 1.05).round(),
    }
    .max(1.0) as usize;
    for i in 1..lights {
        let x = a + w * i as f32 / lights as f32;
        bar(x - 0.03, x + 0.03, y0 + t, y1 - t, 0.032);
    }
    if e == 3 || e == 4 {
        // two sashes: the meeting rail and thin glazing bars
        let y = (y0 + y1) * 0.5;
        bar(a + t, b - t, y - 0.022, y + 0.022, 0.03);
        for i in 0..lights {
            let (p, q) = (a + w * i as f32 / lights as f32, a + w * (i + 1) as f32 / lights as f32);
            let n = if e == 3 { 3 } else { 2 };
            for j in 1..n {
                let x = p + (q - p) * j as f32 / n as f32;
                bar(x - 0.01, x + 0.01, y0 + t, y1 - t, 0.012);
            }
            if e == 3 {
                for y in [y0 + hh * 0.25, y0 + hh * 0.75] {
                    bar(p + 0.03, q - 0.03, y - 0.01, y + 0.01, 0.012);
                }
            }
        }
    } else if e == 5 && hh > 1.0 && h.y0 > 0.5 {
        // a top light
        bar(a + t, b - t, y1 - hh * 0.28 - 0.025, y1 - hh * 0.28 + 0.025, 0.032);
    }
    if e >= 1 {
        k.bx([a + 0.02, y0 + 0.02, z - 0.003], [b - 0.02, y1 - 0.02, z + 0.003], &clear_glass());
    }
}

/// The four sides of an opening from depth z0 back to z1 (z1 < z0), facing into it.
fn reveal(k: &mut Kb, h: &Hole, z0: f32, z1: f32, foot: bool, m: &Mat) {
    let (a, b, y0, y1) = (h.a, h.b, h.y0, h.y1);
    let mut q = |p: [Vec3; 4], n: Vec3| {
        let uv = p.map(|v| if n.x != 0.0 { [v.z, v.y - 50.0] } else { [v.x, v.z - 50.0] });
        k.quad_uv(p, uv, n, m, [0.92; 4]);
    };
    q([v3(a, y0, z0), v3(a, y0, z1), v3(a, y1, z1), v3(a, y1, z0)], Vec3::X);
    q([v3(b, y0, z0), v3(b, y0, z1), v3(b, y1, z1), v3(b, y1, z0)], -Vec3::X);
    q([v3(a, y1, z0), v3(b, y1, z0), v3(b, y1, z1), v3(a, y1, z1)], -Vec3::Y);
    if foot {
        q([v3(a, y0, z0), v3(b, y0, z0), v3(b, y0, z1), v3(a, y0, z1)], Vec3::Y);
    }
}

/// Side of a hung ceiling's tiles, metres.
const GRID: f32 = 0.6;

/// The plain paint of a mould cast in the ceiling's colour.
fn plaster_of(m: &Mat) -> Mat {
    if m.id == M_PLASTER { *m } else { Mat { id: M_PLASTER, layer: 0, ..*m } }
}

/// The glaze of a tile without its joints.
fn smooth_like(m: &Mat) -> Mat {
    if m.layer >> 8 == 1 { Mat { col: m.col, ..plain([1.0; 3], 0.22) } } else { Mat { col: m.col, ..plain([1.0; 3], 0.5) } }
}

fn rooms_mesh(s: &StoreySpec) -> Mesh {
    let (e, tier) = (era_index(&s.era), tier_index(&s.tier));
    let mut k = Kb::default();
    // where each room's vertices start, and whether it is open to the sky
    let mut from: Vec<(usize, bool)> = vec![];
    for (ri, room) in s.rooms.iter().enumerate() {
        let h = if room.lower > 0.0 && room.ceiling { room.lower } else { s.size[1] };
        from.push((k.m.vertices.len(), room.outdoor));
        let mut f = finish(&room.kind, e, tier, s.level, s, room.seed);
        let mut rng = Rng::new(room.seed ^ 0x5E);
        let [x0, z0, x1, z1] = room.rect;
        // the upper part of a high room: its walls go on down past the floor there is not
        let upper = super::civic::is_void(&room.kind);
        if upper {
            (f.dado, f.skirt) = (None, None);
        }
        if room.outdoor {
            f.floor = (Floor::Flags, dressed_stone([0.6, 0.57, 0.5]), dressed_stone([0.3, 0.29, 0.26]));
            f.wall = shell_wall(e);
            f.dado = None;
            f.skirt = None;
            f.accent = None;
            f.panels = false;
            f.cornice = false;
            f.curtains = 0;
        }
        // sheds: sheet metal above the blockwork
        let sheets_from = room.frame.as_ref().filter(|q| q.clad && h > 3.6).map(|_| if h > 6.0 { 2.4 } else { 1.2 });
        let voids: Vec<[f32; 4]> = room.floor_voids.clone();
        for p in minus(room.rect, &voids) {
            lay_floor(&mut k, p, room.rect, &f.floor, &mut Rng::new(room.seed ^ 0xF1));
        }
        // the edge of the floor round a stairwell
        for v in &voids {
            for (i, (m, yaw, _, len)) in sides(*v).into_iter().enumerate() {
                if (rect_at(*v, i) - rect_at(room.rect, i)).abs() < 0.03 {
                    continue;
                }
                let mut o = Kb::default();
                o.rect_n(Vec3::ZERO, Vec3::X, Vec3::Y, -len * 0.5, len * 0.5, -SLAB_M - 0.02, 0.0, Vec2::new(0.0, -50.0), &f.trim, [0.9; 2], Vec3::Z);
                k.place(&o, v3(m.x, 0.0, m.y), yaw);
            }
        }
        for (i, (mid, yaw, _, len)) in sides(room.rect).into_iter().enumerate() {
            let hs = &room.holes[i];
            let half = len * 0.5;
            let back = room.back[i];
            let mut o = Kb::default();
            let uv = Vec2::new((ri * 7 + i * 3) as f32 * 1.7, if room.outdoor { 0.0 } else { -50.0 });
            let wall = match f.accent {
                Some(a) if i == (room.seed % 4) as usize => a,
                _ => f.wall,
            };
            // linings: dado, field
            let mut low = 0.0;
            if let Some((dh, m, rail)) = &f.dado {
                low = dh.min(h);
                if m.id == M_WOOD {
                    wainscot(&mut o, half, low, hs, m, room.seed ^ i as u64);
                } else {
                    skin(&mut o, -half, half, 0.0, low, 0.0, hs, m, uv);
                }
                if *rail && low < h - 0.1 {
                    if m.id == M_BRICK {
                        // a row of rounded edge tiles
                        moulding(&mut o, half, low, &[(-0.002, 0.0), (0.0, 0.006), (0.012, 0.007), (0.018, 0.004), (0.02, 0.0)], hs, 0.07, &smooth_like(m));
                    } else {
                        moulding(&mut o, half, low - 0.012, &[(0.0, 0.0), (0.0, 0.01), (0.008, 0.013), (0.016, 0.02), (0.026, 0.024), (0.036, 0.022), (0.044, 0.014), (0.052, 0.012), (0.058, 0.0)], hs, 0.07, &if m.id == M_WOOD { *m } else { f.trim });
                    }
                }
            }
            if wall.id == M_WOOD {
                sheets(&mut o, half, low, h, 0.0, 1.2, hs, &wall, room.seed ^ i as u64);
            } else if let Some(y) = sheets_from {
                skin(&mut o, -half, half, 0.0, y, 0.0, hs, &wall, uv);
                halls::cladding(&mut o, half, y, h, hs, &plain([0.8, 0.81, 0.8], 0.45));
            } else {
                skin(&mut o, -half, half, low, h, 0.0, hs, &wall, uv);
            }
            if upper {
                skin(&mut o, -half, half, -SLAB_M - 0.03, 0.0, 0.0, &[], &wall, uv);
            }
            if f.panels {
                // raised frames between the skirting and the dado rail
                let (y0, y1) = (0.32, 0.92);
                let n = (len / 0.85).round().max(1.0) as usize;
                let pm = if e == 2 { wood([0.34, 0.23, 0.14]) } else { f.trim };
                if e == 2 {
                    skin(&mut o, -half, half, 0.0, y1 + 0.12, 0.004, hs, &pm, uv);
                }
                for j in 0..n {
                    let (a, b) = (-half + len * j as f32 / n as f32 + 0.09, -half + len * (j + 1) as f32 / n as f32 - 0.09);
                    if hs.iter().any(|q| q.y0 < y1 && q.a - 0.1 < b && a < q.b + 0.1) || b - a < 0.15 {
                        continue;
                    }
                    for (p, q, r, t) in [(a, b, y0, y0 + 0.025), (a, b, y1 - 0.025, y1), (a, a + 0.025, y0 + 0.025, y1 - 0.025), (b - 0.025, b, y0 + 0.025, y1 - 0.025)] {
                        o.bx([p, r, 0.0], [q, t, 0.018], &pm);
                    }
                }
                strip(&mut o, half, y1 + 0.1, y1 + 0.15, 0.028, hs, 0.07, &pm);
            }
            if let Some((sh, m)) = &f.skirt {
                if f.coved {
                    let mut p: Vec<(f32, f32)> = arc((0.0, 0.03), (0.03, 0.004), false, 4).collect();
                    p.extend([(0.1, 0.004), (0.1, 0.0)]);
                    moulding(&mut o, half, 0.0, &p, hs, 0.07, &Mat { col: f.floor.1.col, ..*m });
                } else {
                    moulding(&mut o, half, 0.0, &skirting(*sh, e < 5), hs, 0.07, m);
                }
            }
            if f.cornice && room.ceiling {
                let (ch, out) = if e < 5 { (0.13 + 0.02 * tier as f32, 0.12 + 0.02 * tier as f32) } else { (0.09, 0.09) };
                moulding(&mut o, half, h - 0.008 - ch, &cornice(ch, out, e < 5 && tier >= 2), &[], 0.0, &plaster_of(&f.ceiling));
            }
            // timber posts in framed houses
            if matches!(e, 2 | 3) && tier < 3 && !room.outdoor && f.wall.id == M_PLASTER && !f.cornice {
                let n = (len / 1.6).round().max(1.0) as usize;
                for j in 0..=n {
                    let x = (-half + len * j as f32 / n as f32).clamp(-half + 0.07, half - 0.07);
                    if !hs.iter().any(|q| q.a - 0.14 < x && x < q.b + 0.14) {
                        o.bx([x - 0.07, 0.0, 0.0], [x + 0.07, h - 0.01, 0.025], &bare(&wood([0.27, 0.18, 0.11])));
                    }
                }
            }
            // the top of the wall, seen when the building is open
            if !room.ceiling || room.outdoor {
                o.quad_uv([v3(-half - back, h, 0.0), v3(half + back, h, 0.0), v3(half + back, h, -back), v3(-half - back, h, -back)], [[0.0, -50.0], [len, -50.0], [len, -49.8], [0.0, -49.8]], Vec3::Y, &Mat::new(M_PLASTER, [0.42, 0.4, 0.38]), [1.0; 4]);
            }
            for hole in hs {
                let window = hole.kind == "window";
                let depth = if window { back * 0.5 } else { back };
                reveal(&mut o, hole, 0.0, -depth - 0.001, window, &if window { wall } else { f.trim });
                if !window {
                    // threshold and architrave
                    let m = if f.floor.1.id == M_WOOD || e < 3 { wood([0.36, 0.25, 0.16]) } else { dressed_stone([0.5, 0.49, 0.47]) };
                    o.bx([hole.a, -0.03, -back - 0.001], [hole.b, 0.004, 0.0], &m);
                }
                if room.outdoor && window {
                    window_frame(&mut o, hole, -back + 0.02, e);
                    continue;
                }
                let t = if e >= 3 { 0.07 } else { 0.11 };
                let (y0, out) = (if window { hole.y0 } else { 0.0 }, 0.02);
                if e < 6 || !window {
                    let prof: Vec<(f32, f32)> = match e {
                        0..=2 => vec![(0.0, 0.0), (0.0, out), (t, out), (t, 0.0)],
                        3 | 4 => vec![(0.0, 0.0), (0.0, 0.012), (0.012, 0.012), (0.015, 0.016), (t * 0.5, 0.016), (t * 0.62, 0.018), (t * 0.75, 0.025), (t * 0.9, 0.027), (t, 0.024), (t, 0.0)],
                        _ => vec![(0.0, -0.004), (0.0, 0.008), (0.006, 0.0135), (t * 0.55, 0.016), (t * 0.8, 0.021), (t - 0.004, 0.021), (t, 0.017), (t, 0.0)],
                    };
                    casing(&mut o, hole, y0, &prof, &f.trim);
                    if matches!(e, 3 | 4) && tier >= 2 {
                        o.bx([hole.a - t - 0.02, hole.y1 + t, 0.0], [hole.b + t + 0.02, hole.y1 + t + 0.03, 0.045], &f.trim);
                    }
                }
                if !window {
                    continue;
                }
                if hole.y0 > 0.2 {
                    o.bx([hole.a - t - 0.02, hole.y0 - 0.03, -depth], [hole.b + t + 0.02, hole.y0 + 0.004, 0.06], &f.trim);
                    if matches!(e, 3..=5) {
                        o.bx([hole.a - t, hole.y0 - 0.1, 0.0], [hole.b + t, hole.y0 - 0.03, 0.016], &f.trim);
                    }
                }
                let room_for = |a: f32| a.clamp(-half + 0.03, half - 0.03);
                if f.curtains == 2 && hole.b - hole.a > 0.5 {
                    // a pair of curtains on a pole, to the floor in the best rooms
                    let top = (hole.y1 + 0.17).min(h - 0.05);
                    let bot = if tier >= 2 && hole.b - hole.a > 0.9 { 0.03 } else { (hole.y0 - 0.12).max(0.03) };
                    let ww = ((hole.b - hole.a) * 0.24).clamp(0.2, 0.5);
                    let (l, r) = (room_for(hole.a - ww * 0.75), room_for(hole.b + ww * 0.75));
                    o.drape(l, l + ww, 0.095, top, bot, 0.055, &f.cloth);
                    o.drape(r - ww, r, 0.095, top, bot, 0.055, &f.cloth);
                    let metal = if e < 5 { bright([0.8, 0.6, 0.3], 0.3) } else { plain([0.12, 0.12, 0.13], 0.5) };
                    o.tube(&[v3(l - 0.02, top + 0.015, 0.095), v3(r + 0.02, top + 0.015, 0.095)], 0.013, 6, &metal);
                } else if f.curtains == 1 && hole.b - hole.a > 0.4 {
                    // a roller blind a third down
                    let y = hole.y1 - (hole.y1 - hole.y0) * 0.33;
                    o.bx([hole.a + 0.01, y, -depth * 0.5 - 0.002], [hole.b - 0.01, hole.y1, -depth * 0.5], &f.cloth);
                    o.tube(&[v3(hole.a + 0.01, hole.y1 - 0.025, -depth * 0.5), v3(hole.b - 0.01, hole.y1 - 0.025, -depth * 0.5)], 0.022, 7, &f.cloth);
                }
            }
            // a double socket low on the wall, clear of the openings
            let wired = e == 5 && !room.outdoor && !upper && !matches!(room.kind.as_str(), "lift" | "stair" | "bathroom" | "shower_room" | "wc");
            if wired && len > 1.4 && f.wall.id == M_PLASTER {
                let x = (half - 0.35) * if rng.chance(0.5) { 1.0 } else { -1.0 };
                if !hs.iter().any(|q| q.y0 < 0.45 && q.a - 0.2 < x && x < q.b + 0.2) {
                    let (white, dark) = (plain([0.88, 0.88, 0.86], 0.35), plain([0.05, 0.05, 0.05], 0.6));
                    let y = f.skirt.as_ref().map_or(0.3, |s| s.0 + 0.2);
                    o.bx([x - 0.073, y, 0.0], [x + 0.073, y + 0.086, 0.009], &white);
                    for c in [-0.036, 0.036] {
                        for (a, b, p, q) in [(-0.0035, 0.0035, 0.05, 0.059), (-0.0145, -0.0075, 0.028, 0.032), (0.0075, 0.0145, 0.028, 0.032)] {
                            o.rect_n(v3(x + c, y, 0.0094), Vec3::X, Vec3::Y, a, b, p, q, Vec2::ZERO, &dark, [1.0; 2], Vec3::Z);
                        }
                    }
                }
            }
            k.place(&o, v3(mid.x, 0.0, mid.y), yaw);
        }
        if room.ceiling && !room.outdoor {
            let y = h - 0.008;
            // the grid is set out like a floor: even cuts at both sides
            let grid = f.grid && room.ceil_voids.is_empty();
            let edge = |a: f32, b: f32| (b - a - ((b - a) / GRID).floor() * GRID) * 0.5;
            let (gx, gz) = (x0 + edge(x0, x1), z0 + edge(z0, z1));
            let m = if grid { ceiling_tile([0.9, 0.9, 0.88], GRID) } else { f.ceiling };
            let framed = room.frame.as_ref().filter(|_| room.ceil_voids.is_empty());
            if let Some(q) = framed {
                halls::draw(&mut k, q, room.rect, h, e < 5);
            }
            let sheeted = framed.is_some_and(|q| q.kind != halls::Kind::Deck);
            for [a, c, b, d] in minus(room.rect, &room.ceil_voids).into_iter().filter(|_| !sheeted) {
                let q = |x: f32, z: f32| if grid { [x - gx, z - gz] } else { [x, z + 50.0] };
                k.quad_uv([v3(a, y, c), v3(b, y, c), v3(b, y, d), v3(a, y, d)], [q(a, c), q(b, c), q(b, d), q(a, d)], -Vec3::Y, &m, [0.92; 4]);
            }
            let mut diffuser = |cx: f32, cz: f32| {
                // rings of blades round a dark throat
                let (white, dark) = (plain([0.86, 0.86, 0.85], 0.45), plain([0.06, 0.06, 0.065], 0.9));
                let s = GRID * 0.5 - 0.013;
                k.quad_uv([v3(cx - s, y - 0.001, cz - s), v3(cx + s, y - 0.001, cz - s), v3(cx + s, y - 0.001, cz + s), v3(cx - s, y - 0.001, cz + s)], [[0.0; 2]; 4], -Vec3::Y, &dark, [1.0; 4]);
                for j in 0..4 {
                    let (a, b) = (s - j as f32 * 0.068, s - j as f32 * 0.068 - 0.052);
                    let (hi, lo) = (y - 0.002, y - 0.014);
                    for (t, n) in [(Vec3::X, Vec3::Z), (Vec3::X, -Vec3::Z), (Vec3::Z, Vec3::X), (Vec3::Z, -Vec3::X)] {
                        let c = v3(cx, 0.0, cz);
                        k.quad_uv([c + n * a - t * a + Vec3::Y * lo, c + n * a + t * a + Vec3::Y * lo, c + n * b + t * b + Vec3::Y * hi, c + n * b - t * b + Vec3::Y * hi], [[-a, a], [a, a], [b, b], [-b, b]], (-Vec3::Y + n * -0.23).normalize(), &white, [1.0; 4]);
                    }
                }
            };
            if grid && x1 - x0 > GRID * 3.0 && z1 - z0 > GRID * 3.0 {
                // an air diffuser in a corner of the grid, clear of the lamps
                let (nx, nz) = ((x1 - gx) / GRID, (z1 - gz) / GRID);
                let far = rng.chance(0.5);
                diffuser(gx + GRID * (if far { nx.floor() - 0.5 } else { 0.5 }), gz + GRID * (if rng.chance(0.5) { nz.floor() - 0.5 } else { 0.5 }));
            } else if e == 5 && room.kind.starts_with("shop_") && room.ceil_voids.is_empty() && x1 - x0 > 3.2 && z1 - z0 > 3.2 {
                // a shop's plain ceiling: one or two diffusers off its middle line, a smoke detector, a hatch to the pipes
                let (cx, cz, wx, wz) = ((x0 + x1) * 0.5, (z0 + z1) * 0.5, x1 - x0, z1 - z0);
                let (dx, dz) = if wx > wz { (wx * 0.22, 0.0) } else { (0.0, wz * 0.22) };
                diffuser(cx + dx, cz + dz);
                if wx.max(wz) > 5.0 {
                    diffuser(cx - dx, cz - dz);
                }
                let white = plain([0.88, 0.88, 0.86], 0.45);
                for (r0, r1, a, b) in [(0.052, 0.05, 0.0, 0.018), (0.036, 0.03, 0.018, 0.034)] {
                    let n = 20;
                    for i in 0..n {
                        let p = |i: usize, r: f32, d: f32| { let t = i as f32 / n as f32 * std::f32::consts::TAU; v3(cx + 0.3 + r * t.cos(), y - d, cz - 0.2 + r * t.sin()) };
                        let out = ((p(i, 1.0, 0.0) + p(i + 1, 1.0, 0.0)) * 0.5 - v3(cx + 0.3, y, cz - 0.2)).normalize();
                        k.quad_uv([p(i, r0, a), p(i + 1, r0, a), p(i + 1, r1, b), p(i, r1, b)], [[0.0; 2]; 4], out, &white, [1.0; 4]);
                        k.quad_uv([p(i, r1, b), p(i + 1, r1, b), v3(cx + 0.3, y - b, cz - 0.2), v3(cx + 0.3, y - b, cz - 0.2)], [[0.0; 2]; 4], -Vec3::Y, &white, [1.0; 4]);
                    }
                }
                let (hx, hz) = (cx - dz * 0.9 - 0.2, cz + dx * 0.9 + 0.25);
                let frame = plain([0.8, 0.8, 0.78], 0.5);
                for (a, b, c, d) in [(-0.23, 0.23, -0.23, -0.205), (-0.23, 0.23, 0.205, 0.23), (-0.23, -0.205, -0.205, 0.205), (0.205, 0.23, -0.205, 0.205)] {
                    k.bx([hx + a, y - 0.006, hz + c], [hx + b, y, hz + d], &frame);
                }
            }
            if f.beams && room.ceil_voids.is_empty() && x1 - x0 > 1.2 && z1 - z0 > 1.2 {
                // joists the short way, a heavy beam across them
                let m = bare(&wood([0.27, 0.18, 0.11]));
                let along_x = x1 - x0 < z1 - z0;
                let (len, cx, cz) = (if along_x { z1 - z0 } else { x1 - x0 }, (x0 + x1) * 0.5, (z0 + z1) * 0.5);
                let n = (len / 0.65f32.max(len / 24.0)).round() as usize;
                for j in 1..n {
                    let t = len * j as f32 / n as f32;
                    if along_x {
                        k.bx([x0, y - 0.13, z0 + t - 0.045], [x1, y, z0 + t + 0.045], &m);
                    } else {
                        k.bx([x0 + t - 0.045, y - 0.13, z0], [x0 + t + 0.045, y, z1], &m);
                    }
                }
                if along_x {
                    k.bx([cx - 0.11, y - 0.25, z0], [cx + 0.11, y - 0.01, z1], &m);
                } else {
                    k.bx([x0, y - 0.25, cz - 0.11], [x1, y - 0.01, cz + 0.11], &m);
                }
            }
        }
    }
    for (n, (a, outdoor)) in from.iter().enumerate() {
        let b = from.get(n + 1).map_or(k.m.vertices.len(), |x| x.0);
        if !outdoor {
            k.m.vertices[*a..b].iter_mut().for_each(|v| v.flags |= INDOORS);
        }
    }
    k.m
}

fn shell_wall(e: u8) -> Mat {
    match e {
        0 => Mat::new(M_MUD, [0.56, 0.45, 0.33]),
        1 => Mat::new(M_PLASTER, [0.86, 0.79, 0.66]),
        2 => Mat::new(M_RUBBLE, [0.6, 0.56, 0.48]),
        4 => Mat::new(M_BRICK, [0.52, 0.29, 0.22]),
        _ => Mat::new(M_PLASTER, [0.84, 0.81, 0.74]),
    }
}

fn shell_mesh(s: &ShellSpec) -> Mesh {
    let e = era_index(&s.era);
    let mut k = Kb::default();
    let wall = shell_wall(e);
    // a little behind the building kit's own wall face, which stands in the same place in a town
    let i = 0.02;
    let r = [i, i, s.size[0] - i, s.size[2] - i];
    for (n, (mid, yaw, _, len)) in outer_sides(r).into_iter().enumerate() {
        let mut o = Kb::default();
        skin(&mut o, -len * 0.5, len * 0.5, -0.3, s.size[1], 0.0, &s.holes[n], &wall, Vec2::ZERO);
        for h in &s.holes[n] {
            let window = h.kind == "window";
            reveal(&mut o, h, 0.0, -s.thick * if window { 0.5 } else { 0.15 }, false, &wall);
            if window {
                window_frame(&mut o, h, -s.thick * 0.5, e);
                o.bx([h.a - 0.04, h.y0 - 0.05, -s.thick * 0.5], [h.b + 0.04, h.y0, 0.015], &dressed_stone([0.62, 0.6, 0.56]));
            }
        }
        k.place(&o, v3(mid.x, 0.0, mid.y), yaw);
    }
    k.m
}

// ------------------------------------------------------------------ stairs and doors

fn stair_mesh(s: &StairSpec) -> Mesh {
    let (e, tier) = (era_index(&s.era), tier_index(&s.tier));
    let mut k = Kb::default();
    let modern_public = s.public && e >= 5;
    let tread = if modern_public { dressed_stone([0.62, 0.62, 0.6]) } else if e < 3 { wood([0.4, 0.28, 0.18]) } else { wood([0.5, 0.33, 0.2]) };
    let paint = if e < 3 { wood([0.32, 0.22, 0.14]) } else if modern_public { Mat::new(M_CONCRETE, [0.6, 0.6, 0.58]) } else { Mat::new(M_PAINT, [0.92, 0.91, 0.88]) };
    let (tread, paint) = if s.moving { (plain([0.2, 0.21, 0.22], 0.45), plain([0.62, 0.64, 0.66], 0.3)) } else { (tread, paint) };
    let runner = (!s.public && matches!(e, 3..=5) && tier >= 2).then(|| plain(if e < 5 { [0.42, 0.12, 0.12] } else { [0.45, 0.46, 0.48] }, 1.0));
    for (r, dir, y0, y1, n) in &s.flights {
        let n = (*n).max(2);
        let along_x = dir[0].abs() > 0.5;
        let (len, w) = if along_x { (r[2] - r[0], r[3] - r[1]) } else { (r[3] - r[1], r[2] - r[0]) };
        // built going up along +z, centred on x, from the foot
        let rise = (y1 - y0) / n as f32;
        let go = len / (n - 1) as f32;
        let hw = w * 0.5;
        let ladder = rise > go * 0.95;
        let mut o = Kb::default();
        for i in 0..n {
            let (y, z) = (rise * (i + 1) as f32, go * i as f32);
            if !ladder {
                // riser, then the tread over it with its nosing (the last riser meets the landing)
                o.bx([-hw + 0.03, y - rise, z], [hw - 0.03, y - 0.03, z + 0.018], &paint);
            }
            if i + 1 < n {
                o.bx([-hw + 0.02, y - 0.035, z - 0.025], [hw - 0.02, y, z + go + if ladder { 0.0 } else { 0.018 }], &tread);
                if let Some(m) = &runner {
                    let q = hw * 0.66;
                    o.bx([-q, y - 0.04, z - 0.031], [q, y + 0.006, z + go], m);
                    o.bx([-q, y - rise, z - 0.007], [q, y - 0.03, z], m);
                }
            }
        }
        // strings each side and a soffit under the steps
        let (a, b) = (v3(0.0, rise * 0.35, 0.0), v3(0.0, rise * (n as f32 - 0.65), len));
        let up = v3(0.0, len, -(b.y - a.y)).normalize();
        for x in [-hw + 0.02, hw - 0.02] {
            o.beam(a + Vec3::X * x, b + Vec3::X * x, Vec3::X, rise * 1.1 + 0.16, 0.04, &paint);
        }
        if !ladder {
            o.beam(a - up * 0.13, b - up * 0.13, up, w - 0.06, 0.03, &paint);
        }
        let (cx, cz) = ((r[0] + r[2]) * 0.5, (r[1] + r[3]) * 0.5);
        let yaw = dir[0].atan2(dir[1]);
        k.place(&o, v3(cx - dir[0] * len * 0.5, *y0, cz - dir[1] * len * 0.5), yaw);
    }
    for (r, y) in &s.landings {
        let t = if modern_public { 0.16 } else { 0.05 };
        k.bx([r[0], y - t, r[1]], [r[2], *y, r[3]], &tread);
        k.bx([r[0] + 0.01, y - 0.2, r[1] + 0.01], [r[2] - 0.01, y - t, r[3] - 0.01], &paint);
    }
    // rails: a pole on brackets at the wall; a handrail with newels and balusters on the open side
    let rail = if modern_public { bright([0.8, 0.81, 0.83], 0.25) } else { wood(if e < 3 { [0.34, 0.24, 0.15] } else { [0.34, 0.19, 0.11] }) };
    let metal = if e >= 5 { bright([0.8, 0.81, 0.83], 0.25) } else { bright([0.78, 0.6, 0.32], 0.35) };
    let glass = e >= 5 && (tier >= 3 || s.public);
    for (guard, a, b, h) in &s.rails {
        let (a, b) = (Vec3::from(*a), Vec3::from(*b));
        let d = v3(b.x - a.x, 0.0, b.z - a.z);
        let len = d.length();
        if len < 0.05 {
            continue;
        }
        let side = v3(d.z, 0.0, -d.x) / len;
        if !guard {
            // away from the wall it runs along: towards the middle of the stair
            let c = v3(s.size[0] * 0.5, 0.0, s.size[2] * 0.5);
            let inw = if (c - a).dot(side) > 0.0 { side } else { -side } * 0.06;
            k.tube(&[a + inw, b + inw], 0.021, 8, &rail);
            for t in [0.12, 0.5, 0.88] {
                let p = a.lerp(b, t);
                k.tube(&[p - Vec3::Y * 0.05, p + inw - Vec3::Y * 0.05, p + inw], 0.007, 5, &metal);
            }
            continue;
        }
        let top = if e >= 3 && !modern_public { 0.065 } else { 0.05 };
        if s.moving {
            // the hand rail runs round the ends of a deep steel skirt
            let rubber = plain([0.05, 0.05, 0.055], 0.8);
            k.beam(a - Vec3::Y * 0.03, b - Vec3::Y * 0.03, side, 0.08, 0.06, &rubber);
            k.beam(a - Vec3::Y * (h - 0.12), b - Vec3::Y * (h - 0.12), side, 0.12, 0.42, &paint);
        } else {
            k.beam(a - Vec3::Y * 0.02, b - Vec3::Y * 0.02, side, 0.045, top, &rail);
        }
        let post = |k: &mut Kb, p: Vec3| {
            if modern_public || glass {
                k.bx([p.x - 0.02, p.y - h, p.z - 0.02], [p.x + 0.02, p.y - 0.02, p.z + 0.02], &metal);
            } else {
                k.bx([p.x - 0.045, p.y - h - 0.1, p.z - 0.045], [p.x + 0.045, p.y + 0.08, p.z + 0.045], &rail);
                if e >= 3 {
                    k.turned(p + Vec3::Y * 0.08, &[(0.045, 0.0), (0.05, 0.012), (0.03, 0.03), (0.045, 0.06), (0.0, 0.1)], 8, [1.0; 2], &rail);
                }
            }
        };
        post(&mut k, a);
        post(&mut k, b);
        if glass {
            let g = clear_glass();
            let (p, q) = (a.lerp(b, 0.03), a.lerp(b, 0.97));
            for sgn in [1.0f32, -1.0] {
                let o = side * 0.005 * sgn;
                k.quad_uv([p + o - Vec3::Y * (h - 0.08), q + o - Vec3::Y * (h - 0.08), q + o - Vec3::Y * 0.06, p + o - Vec3::Y * 0.06], [[0.0; 2]; 4], side * sgn, &g, [1.0; 4]);
            }
            continue;
        }
        let n = (len / if e < 3 { 0.22 } else { 0.115 }).round().max(1.0) as usize;
        for i in 1..n {
            let p = a.lerp(b, i as f32 / n as f32);
            let y = p.y - h;
            if e >= 5 || e < 3 {
                k.bx([p.x - 0.011, y, p.z - 0.011], [p.x + 0.011, p.y - 0.03, p.z + 0.011], &if e < 3 { rail } else { paint });
            } else {
                k.turned(v3(p.x, y, p.z), &[(0.016, 0.0), (0.016, 0.16), (0.008, 0.19), (0.018, 0.4), (0.008, h - 0.18), (0.015, h - 0.14), (0.015, h - 0.03)], 5, [1.0; 2], &paint);
            }
        }
    }
    k.m
}

/// A door leaf centred on x, its foot at y = 0; hinges at -x, handle at +x.
fn leaf_mesh(s: &LeafSpec) -> Mesh {
    let (e, tier) = (era_index(&s.era), tier_index(&s.tier));
    let mut k = Kb::default();
    let [w, h] = s.size;
    let (hw, t) = (w * 0.5, 0.02);
    let iron = plain([0.08, 0.08, 0.085], 0.55);
    let metal = if e >= 5 { bright([0.82, 0.83, 0.85], 0.22) } else { bright([0.8, 0.6, 0.3], 0.3) };
    let mut handle = true;
    if s.kind == "lift" {
        // two leaves that meet in the middle, shut, between jambs; on the landing's side (+z) the call button
        let m = bright(if e >= 5 { [0.70, 0.71, 0.73] } else { [0.66, 0.52, 0.32] }, 0.34);
        for (a, b) in [(-hw, -0.002), (0.002, hw)] {
            k.bx([a, 0.0, -0.015], [b, h, 0.015], &m);
            // (brushed upright: the grain runs along u, so the face is laid on its side)
            for z in [0.016f32, -0.016] {
                let (p, q) = if z > 0.0 { (a, b) } else { (b, a) };
                k.quad_uv([v3(p, 0.0, z), v3(q, 0.0, z), v3(q, h, z), v3(p, h, z)], [[0.0, p], [0.0, q], [h, q], [h, p]], Vec3::Z * z.signum(), &m, [1.0; 4]);
            }
            // scuffed by shoes and trolleys
            k.bx([a + 0.012, 0.012, 0.016], [b - 0.012, 0.2, 0.0175], &bright([0.58, 0.58, 0.58], 0.42));
        }
        k.bx([-0.004, 0.0, -0.012], [0.004, h, 0.012], &iron);
        k.bx([-hw, 0.0, -0.05], [hw, 0.008, 0.06], &metal);
        // a surround of the same sheet over the casing, the lift's place above it, the call button beside
        for (a, b, y0, y1) in [(-hw - 0.09, -hw, 0.0, h + 0.1), (hw, hw + 0.09, 0.0, h + 0.1), (-hw, hw, h, h + 0.1)] {
            k.bx([a, y0, 0.03], [b, y1, 0.088], &m);
        }
        let lamp = plain([0.95, 0.62, 0.22], 0.4);
        k.bx([-0.13, h + 0.13, 0.05], [0.13, h + 0.23, 0.074], &iron);
        k.bx([0.03, h + 0.15, 0.074], [0.042, h + 0.21, 0.0755], &lamp);
        for i in 0..4 {
            let (w, y) = (0.022 - 0.005 * i as f32, h + 0.155 + 0.012 * i as f32);
            k.bx([-0.045 - w, y, 0.074], [-0.045 + w, y + 0.012, 0.0755], &lamp);
        }
        k.bx([hw + 0.16, 0.95, 0.05], [hw + 0.26, 1.2, 0.07], &metal);
        for (i, y) in [1.03f32, 1.12].into_iter().enumerate() {
            k.bx([hw + 0.19, y - 0.02, 0.07], [hw + 0.23, y + 0.02, 0.076], if i == 1 { &lamp } else { &iron });
        }
        return k.m;
    }
    if s.kind == "garage" {
        // sections of an overhead door
        let m = Mat::new(M_PAINT, [0.88, 0.87, 0.84]);
        for i in 0..4 {
            let (y0, y1) = (h * i as f32 / 4.0, h * (i + 1) as f32 / 4.0);
            k.bx([-hw, y0 + 0.003, -t], [hw, y1 - 0.003, t], &m);
            for j in 0..4 {
                let x = -hw + w * j as f32 / 4.0;
                for z in [-t - 0.008, t] {
                    k.bx([x + 0.08, y0 + 0.1, z], [x + w / 4.0 - 0.08, y1 - 0.1, z + 0.008], &m);
                }
            }
        }
        return k.m;
    }
    if e >= 3 && matches!(s.kind.as_str(), "secure" | "cell") {
        // a steel door: rivets and a lock box, with a hatch and a spy hole where people are locked in
        let cell = s.kind == "cell";
        let c = [[0.28, 0.36, 0.42], [0.42, 0.45, 0.4], [0.5, 0.5, 0.48]][(s.seed % 3) as usize];
        let (m, edge) = (Mat::new(M_PAINT, c), Mat::new(M_PAINT, shade(c, 0.75)));
        let t = 0.024;
        k.bx([-hw, 0.0, -t], [hw, h, t], &m);
        for z in [-1.0f32, 1.0] {
            let f = |a: f32, b: f32| if z > 0.0 { (a, b) } else { (-b, -a) };
            let (z0, z1) = f(t, t + 0.006);
            for (a, b, y0, y1) in [(-hw, hw, 0.0, 0.16), (-hw, hw, h - 0.1, h), (-hw, -hw + 0.09, 0.16, h - 0.1), (hw - 0.09, hw, 0.16, h - 0.1)] {
                k.bx([a, y0, z0], [b, y1, z1], &edge);
            }
            if e < 5 {
                for i in 0..9 {
                    let y = 0.1 + (h - 0.2) * i as f32 / 8.0;
                    for x in [-hw + 0.045, hw - 0.045] {
                        k.bx([x - 0.012, y - 0.012, f(t, t + 0.012).0], [x + 0.012, y + 0.012, f(t, t + 0.012).1], &edge);
                    }
                }
            }
            let (z0, z1) = f(t, t + 0.03);
            k.bx([hw - 0.2, 0.92, z0], [hw - 0.04, 1.12, z1], &iron);
            if cell {
                k.bx([-0.17, 1.02, f(t, t + 0.012).0], [0.17, 1.2, f(t, t + 0.012).1], &edge);
                k.bx([-0.15, 1.04, f(t, t + 0.018).0], [0.15, 1.18, f(t, t + 0.018).1], &m);
                k.bx([-0.05, 1.5, f(t, t + 0.012).0], [0.05, 1.6, f(t, t + 0.012).1], &iron);
            } else {
                k.bx([-0.08, 1.35, f(t, t + 0.004).0], [0.1, 1.75, f(t, t + 0.004).1], &plain([0.1, 0.13, 0.15], 0.21));
            }
            let (z0, z1) = f(t + 0.03, t + 0.06);
            k.bx([hw - 0.17, 0.99, z0], [hw - 0.07, 1.02, z1], &metal);
        }
        return k.m;
    }
    if e >= 5 && s.kind == "civic" {
        // a flush door with a narrow pane, a kick plate and a lever
        let m = if e >= 6 { plain([0.86, 0.88, 0.89], 0.4) } else { [plain([0.66, 0.5, 0.34], 0.5), plain([0.46, 0.31, 0.2], 0.5), Mat::new(M_PAINT, [0.62, 0.68, 0.7])][(s.seed % 3) as usize] };
        let (a, b) = (hw - 0.27, hw - 0.13);
        let (y0, y1) = (1.05, h - 0.25);
        for (p, q, r, u) in [(-hw, a, 0.0, h), (b, hw, 0.0, h), (a, b, 0.0, y0), (a, b, y1, h)] {
            k.bx([p, r, -t], [q, u, t], &m);
        }
        k.bx([a, y0, -0.003], [b, y1, 0.003], &clear_glass());
        for z in [-t - 0.002, t] {
            k.bx([-hw + 0.03, 0.02, z], [hw - 0.03, 0.22, z + 0.002], &metal);
        }
    } else if e < 3 {
        // ledged planks on strap hinges
        let n = (w / 0.17).round().max(2.0) as usize;
        for i in 0..n {
            let x = -hw + w * i as f32 / n as f32;
            // (old oak and elm go grey and brown with handling, not orange)
            let c = shade([[0.35, 0.29, 0.225], [0.31, 0.265, 0.215], [0.37, 0.295, 0.215]][i * 5 % 3], 0.88 + 0.08 * ((i * 7 + 3) % 4) as f32);
            k.bx([x + 0.002, 0.01, -t], [x + w / n as f32 - 0.002, h - 0.01, t * 0.4], &aged(&wood(c)));
        }
        for y in [h * 0.15, h * 0.8] {
            k.bx([-hw + 0.03, y, t * 0.4], [hw - 0.03, y + 0.12, t + 0.012], &aged(&wood([0.28, 0.23, 0.175])));
            k.bx([-hw, y + 0.04, -t - 0.006], [hw * 0.6, y + 0.08, -t], &iron);
        }
        for z in [-t - 0.05, t + 0.02] {
            k.tube(&[v3(hw - 0.1, 0.95, z), v3(hw - 0.1, 1.1, z)], 0.01, 5, &iron);
        }
        handle = false;
    } else if e >= 5 && s.public && !matches!(s.kind.as_str(), "bathroom" | "closet" | "service" | "fire_exit") || e >= 6 {
        // metal frame and glass
        let m = if e >= 6 { plain([0.82, 0.84, 0.86], 0.4) } else { plain([0.2, 0.21, 0.23], 0.45) };
        let f = 0.09;
        for (a, b, y0, y1) in [(-hw, hw, 0.0, 0.22), (-hw, hw, h - f, h), (-hw, -hw + f, 0.22, h - f), (hw - f, hw, 0.22, h - f)] {
            k.bx([a, y0, -t], [b, y1, t], &m);
        }
        k.bx([-hw + f, 0.22, -0.004], [hw - f, h - f, 0.004], &clear_glass());
        for z in [-t - 0.05, t + 0.05] {
            k.tube(&[v3(hw - 0.045, 0.85, z), v3(hw - 0.045, 1.35, z)], 0.012, 6, &metal);
        }
        handle = false;
    } else if e >= 5 && (tier < 2 || s.public) {
        // a flush door
        let m = if s.public { wood([0.62, 0.46, 0.3]) } else { Mat::new(M_PAINT, [0.9, 0.89, 0.86]) };
        k.bx([-hw, 0.0, -t], [hw, h, t], &m);
        if s.public {
            for z in [-t - 0.002, t] {
                k.bx([-hw + 0.03, 0.02, z], [hw - 0.03, 0.22, z + 0.002], &metal);
            }
        }
    } else {
        // framed panels: four in older houses, a few patterns now
        let c = if e < 5 {
            if tier >= 3 { [0.9, 0.88, 0.83] } else { [0.34, 0.21, 0.13] }
        } else if s.kind == "entrance" {
            [[0.2, 0.3, 0.36], [0.45, 0.14, 0.12], [0.2, 0.3, 0.22], [0.12, 0.13, 0.15]][(s.seed % 4) as usize]
        } else {
            [0.92, 0.91, 0.88]
        };
        let m = Mat::new(M_PAINT, c);
        k.bx([-hw, 0.0, -t * 0.5], [hw, h, t * 0.5], &Mat::new(M_PAINT, shade(c, 0.93)));
        let st = 0.105;
        let rows: &[f32] = [&[0.2, 0.95, 1.08, 2.0][..], &[0.2, 0.75, 0.86, 1.45, 1.56, 2.0], &[0.2, 0.8, 0.95, 2.0]][(s.seed % 3) as usize];
        let sc = h / 2.12;
        for z in [-t, t * 0.5] {
            let z1 = z + t * 0.5;
            for (a, b) in [(-hw, -hw + st), (hw - st, hw), (-0.045, 0.045)] {
                k.bx([a, 0.0, z], [b, h, z1], &m);
            }
            let mut y = 0.0;
            for p in rows.chunks(2) {
                k.bx([-hw + st, y, z], [hw - st, p[0] * sc, z1], &m);
                y = p[1] * sc;
            }
            k.bx([-hw + st, y, z], [hw - st, h, z1], &m);
        }
    }
    if handle {
        for sgn in [-1.0f32, 1.0] {
            let (x, y, z) = (hw - 0.06, 1.0, sgn * t);
            k.bx([x - 0.02, y - 0.08, z - 0.004], [x + 0.02, y + 0.08, z + 0.004], &metal);
            if e >= 5 {
                k.tube(&[v3(x, y + 0.02, z), v3(x, y + 0.02, z + sgn * 0.045), v3(x - 0.11, y + 0.02, z + sgn * 0.045)], 0.009, 6, &metal);
            } else {
                k.soft([x - 0.028, y - 0.008, z + sgn * 0.02], [x + 0.028, y + 0.048, z + sgn * 0.07], 0.026, &metal);
                k.tube(&[v3(x, y + 0.02, z), v3(x, y + 0.02, z + sgn * 0.03)], 0.01, 5, &metal);
            }
        }
    }
    k.m
}

// ------------------------------------------------------------------ flats and hotel rooms

/// A level with the rooms of its flats in building coordinates in place of the blank unit rooms.
fn flatten(l: &Level) -> Level {
    let mut out = l.clone();
    for room in l.rooms.iter().filter(|r| r.unit.is_some()) {
        let u = room.unit.as_ref().unwrap();
        let (o, ux, uz) = (Vec2::from(u.origin), Vec2::from(u.ux), Vec2::from(u.uz));
        let p = |x: f32, z: f32| o + ux * x + uz * z;
        let rect = |r: [f32; 4]| {
            let (a, b) = (p(r[0], r[1]), p(r[2], r[3]));
            let (lo, hi) = (a.min(b), a.max(b));
            [lo.x, lo.y, hi.x, hi.y]
        };
        // a point on a wall line, and the line's axis in the building
        let line = |axis: Axis, at: f32, c: f32| {
            let q = match axis {
                Axis::X => p(c, at),
                Axis::Z => p(at, c),
            };
            let along = if axis == Axis::X { ux } else { uz };
            if along.x.abs() > 0.5 { (Axis::X, q.y, q.x) } else { (Axis::Z, q.x, q.y) }
        };
        let id = |s: &str| if s == "outside" { s.to_string() } else { format!("{}/{s}", room.id) };
        let Some(ul) = u.plan.levels.first() else { continue };
        out.rooms.retain(|r| r.id != room.id);
        out.rooms.extend(ul.rooms.iter().map(|r| Room { id: id(&r.id), rect: rect(r.rect), unit: None, ..r.clone() }));
        for d in &ul.doors {
            let (axis, at, centre) = line(d.axis, d.at, d.centre);
            if d.b == "outside" {
                // the flat's own front door is the landing's door to it
                for q in out.doors.iter_mut().filter(|q| q.a == room.id || q.b == room.id) {
                    if q.axis == axis {
                        q.centre = centre;
                        q.width = q.width.min(d.width);
                    }
                    for s in [&mut q.a, &mut q.b, &mut q.swing_into] {
                        if *s == room.id {
                            *s = id(&d.a);
                        }
                    }
                }
            } else {
                out.doors.push(Door { a: id(&d.a), b: id(&d.b), swing_into: id(&d.swing_into), axis, at, centre, ..d.clone() });
            }
        }
        out.windows.retain(|w| w.room != room.id);
        for w in &ul.windows {
            let (axis, at, centre) = line(w.axis, w.at, w.centre);
            out.windows.push(super::floorplan::Window { room: id(&w.room), axis, at, centre, ..w.clone() });
        }
        for it in &ul.items {
            let f = ux * it.facing[0] + uz * it.facing[1];
            out.items.push(Item { room: id(&it.room), rect: rect(it.rect), facing: f.into(), ..it.clone() });
        }
    }
    out
}

// ------------------------------------------------------------------ drawing

pub(super) struct Site<'p> {
    p: &'p BuildingPlan,
    o: Obb,
    floor: f32,
    wall_h: f32,
}

impl Site<'_> {
    pub(super) fn world(&self, x: f32, y: f32, z: f32) -> Vec3 {
        let q = self.o.to_world(Vec2::new(x - self.p.width * 0.5, z - self.p.depth * 0.5));
        Vec3::new(q.x, self.floor + y, q.y)
    }
    pub(super) fn yaw(&self, local: f32) -> [f32; 3] {
        [(self.o.angle + local).to_degrees(), 0.0, 0.0]
    }
    /// A plain box: what bodies bump into, buried in the finishes.
    fn block(&self, pt: &mut Painter, what: &str, r: [f32; 4], y0: f32, y1: f32) {
        if r[2] - r[0] < 0.02 || r[3] - r[1] < 0.02 || y1 - y0 < 0.02 {
            return;
        }
        let at = self.world((r[0] + r[2]) * 0.5, (y0 + y1) * 0.5, (r[1] + r[3]) * 0.5);
        pt.put(what, "cube", at, self.yaw(0.0), Vec3::new(r[2] - r[0], y1 - y0, r[3] - r[1]), [0.7, 0.67, 0.62], 0.0, true, serde_json::Value::Null);
    }
    #[allow(clippy::too_many_arguments)]
    fn put(&self, pt: &mut Painter, what: &str, r: Recipe, at: Vec3, yaw: f32, size: Vec3, emissive: f32, collider: bool, extra: serde_json::Value) {
        let mut data = json!({"kit": {"i": r}});
        if let (Some(d), Some(x)) = (data.as_object_mut(), extra.as_object()) {
            d.extend(x.clone());
        }
        let name = r.key();
        pt.put_lit(what, name, move || r.unit(), at, self.yaw(yaw), size, emissive, collider, data);
    }
}

pub(super) fn draw(pt: &mut Painter, p: &BuildingPlan, o: Obb, floor: f32, roof: bool) {
    let s = Site { p, o, floor, wall_h: p.floor_height_m - SLAB_M };
    let (w, d) = (p.width, p.depth);
    let t_ext = p.exterior_wall_m.max(0.15);
    let t_int = p.interior_wall_m.max(0.08);
    // (an aerodrome of the twenties belongs with the houses of the years before it, not with today's)
    if super::terminal::plans(&p.building) && p.year < 1946 {
        pt.era = "industrial".into();
    }
    let era = pt.era.clone();
    let public = p.is_public;
    let levels: Vec<Level> = p.levels.iter().map(flatten).collect();
    let mut shell = ShellSpec { era: era.clone(), size: [w, (p.floors.max(1) as f32 * p.floor_height_m).max(0.5), d], thick: t_ext, ..Default::default() };
    // hearths and lamps light the building; the biggest rooms first
    let mut lamps_left = 40;
    for (li, l) in levels.iter().enumerate() {
        let above = levels.get(li + 1);
        let covered = roof || above.is_some();
        let mut rooms = vec![];
        for r in &l.rooms {
            let mut q = RoomSpec { kind: r.kind.clone(), rect: r.rect, outdoor: r.outdoor, ceiling: covered && !r.outdoor, lower: Some(ceiling_of(p, l, li, r, s.wall_h)).filter(|h| *h < s.wall_h).unwrap_or(0.0), seed: hash_str(&r.id) ^ p.seed, ..Default::default() };
            q.frame = if q.ceiling { halls::frame(&p.building, era_index(&era), l, r, s.wall_h) } else { None };
            q.floor_voids = l.voids.iter().copied().filter(|v| overlap(r.rect, *v)).collect();
            q.ceil_voids = above.map(|a| a.voids.iter().copied().filter(|v| overlap(r.rect, *v)).collect()).unwrap_or_default();
            for (i, (mid, _, t, len)) in sides(r.rect).into_iter().enumerate() {
                let at = rect_at(r.rect, i);
                let edge = [0.0, w, d, 0.0][i];
                let ext = (at - edge).abs() < p.exterior_wall_m + 0.05;
                q.back[i] = if ext { t_ext } else { t_int * 0.5 };
                let near = |axis: Axis, wall_at: f32, c: f32, slack: f32| {
                    let pt = if axis == Axis::X { Vec2::new(c, at) } else { Vec2::new(at, c) };
                    let x = (pt - mid).dot(t);
                    (axis == side_axis(i) && (wall_at - at).abs() < slack && x.abs() < len * 0.5).then_some(x)
                };
                let slack = p.exterior_wall_m.max(t_int) + 0.12;
                let mut hs: Vec<Hole> = vec![];
                for dd in l.doors.iter().filter(|dd| dd.a == r.id || dd.b == r.id) {
                    if let Some(x) = near(dd.axis, dd.at, dd.centre, slack) {
                        hs.push(Hole { a: x - dd.width * 0.5, b: x + dd.width * 0.5, y0: 0.0, y1: dd.height.clamp(1.8, s.wall_h - 0.03), kind: if dd.open { "opening" } else { "door" }.into() });
                    }
                }
                for wd in l.windows.iter().filter(|wd| wd.room == r.id || r.outdoor && wd.faces != "outside") {
                    if let Some(x) = near(wd.axis, wd.at, wd.centre, slack) {
                        hs.push(Hole { a: x - wd.width * 0.5, b: x + wd.width * 0.5, y0: wd.sill, y1: wd.head.min(s.wall_h - 0.03), kind: "window".into() });
                    }
                }
                for h in &mut hs {
                    h.a = r3c(h.a.max(-len * 0.5 + 0.01));
                    h.b = r3c(h.b.min(len * 0.5 - 0.01));
                }
                q.holes[i] = hs;
            }
            rooms.push(q);
        }
        // outside faces: windows and doors on the building's own walls
        for (i, (mid, _, t, _)) in outer_sides([0.0, 0.0, w, d]).into_iter().enumerate() {
            let edge = [0.0, w, d, 0.0][i];
            let mut add = |axis: Axis, at: f32, c: f32, ww: f32, y0: f32, y1: f32, kind: &str| {
                if axis == side_axis(i) && (at - edge).abs() < p.exterior_wall_m + 0.12 {
                    let q = if axis == Axis::X { Vec2::new(c, edge) } else { Vec2::new(edge, c) };
                    let x = (q - mid).dot(t);
                    shell.holes[i].push(Hole { a: r3c(x - ww * 0.5), b: r3c(x + ww * 0.5), y0: r3c(l.y + y0), y1: r3c(l.y + y1), kind: kind.into() });
                }
            };
            for wd in l.windows.iter().filter(|x| x.faces == "outside") {
                add(wd.axis, wd.at, wd.centre, wd.width, wd.sill, wd.head.min(s.wall_h - 0.03), "window");
            }
            for dd in l.doors.iter().filter(|x| x.b == "outside" || x.a == "outside") {
                add(dd.axis, dd.at, dd.centre, dd.width, 0.0, dd.height.clamp(1.8, s.wall_h - 0.03), "door");
            }
        }
        let storey = StoreySpec { era: era.clone(), region: pt.region.clone(), tier: p.tier.clone(), building: p.building.clone(), level: li as u32, size: [w, s.wall_h, d], rooms };
        let mut glass = walls_and_floors(pt, &s, &storey, l.y, t_int, t_ext);
        // (posts and columns are part of the rooms' mesh, solid like the glass fronts)
        for r in &storey.rooms {
            glass.extend(r.frame.iter().flat_map(|f| f.solids(r.rect)).map(|q| [(q[0] + q[2] - w) * 0.5, 0.0, (q[1] + q[3] - d) * 0.5, (q[2] - q[0]) * 0.5, s.wall_h * 0.5, (q[3] - q[1]) * 0.5].map(r3c)));
        }
        let size = Vec3::from(storey.size);
        s.put(pt, "room", Recipe::Rooms(storey.clone()), s.world(w * 0.5, l.y + s.wall_h * 0.5, d * 0.5), 0.0, size, 0.0, !glass.is_empty(), if glass.is_empty() { json!({"level": li}) } else { json!({"level": li, "solids": glass}) });
        let furnished = pt.storeys.is_none_or(|(a, b)| (a..=b).contains(&(li as u32)));
        if furnished {
            for dd in l.doors.iter().filter(|x| !x.open) {
                draw_leaf(pt, &s, l, dd, public);
            }
            furnish(pt, &s, l, li, &storey, &mut lamps_left);
        }
        if furnished && p.plan == "civic" {
            let signs = super::doorplates::of_level(p, li, l, &era, &|r| ceiling_of(p, l, li, r, s.wall_h));
            if !signs.is_empty() {
                let spec = super::doorplates::SignSpec { era: era.clone(), region: pt.region.clone(), year: p.year, seed: p.seed, size: [w, s.wall_h, d], signs };
                s.put(pt, "sign", Recipe::Signs(spec), s.world(w * 0.5, l.y + s.wall_h * 0.5, d * 0.5), 0.0, Vec3::new(w, s.wall_h, d), 0.0, false, json!({"level": li}));
            }
        }
        if !l.railings.is_empty() {
            let rails = StairSpec { era: era.clone(), tier: p.tier.clone(), public, size: [w, p.floor_height_m, d], rails: l.railings.iter().map(|r| (true, [r.from[0], r.from[1] - l.y, r.from[2]], [r.to[0], r.to[1] - l.y, r.to[2]], r.height)).collect(), ..Default::default() };
            let size = Vec3::from(rails.size);
            s.put(pt, "railing", Recipe::Stair(rails), s.world(w * 0.5, l.y + size.y * 0.5, d * 0.5), 0.0, size, 0.0, false, json!({}));
        }
    }
    for st in &p.stairs {
        draw_stair(pt, &s, st, public);
    }
    pt.shell = true;
    let size = Vec3::from(shell.size);
    s.put(pt, "wall", Recipe::Shell(shell), s.world(w * 0.5, size.y * 0.5, d * 0.5), 0.0, size, 0.0, false, json!({}));
    if roof {
        // the roof slab leaves courtyards open to the sky
        let top = p.floors as f32 * p.floor_height_m;
        let courts: Vec<[f32; 4]> = levels.iter().flat_map(|l| l.rooms.iter().filter(|r| r.outdoor).map(|r| r.rect)).collect();
        for r in minus([0.0, 0.0, w, d], &courts) {
            s.block(pt, "roof", r, top - SLAB_M + 0.01, top - 0.02);
        }
    }
    pt.shell = false;
}

fn r3c(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] - 0.01 && b[0] < a[2] - 0.01 && a[1] < b[3] - 0.01 && b[1] < a[3] - 0.01
}

/// The boxes bodies collide with: a slab per storey (per room round a stairwell or a court), and one box per run
/// of wall between doors; walls with windows get a low box and piers.
/// Returns the glass fronts as boxes from the middle of the storey: solid, but nothing to see.
fn walls_and_floors(pt: &mut Painter, s: &Site, st: &StoreySpec, y: f32, t_int: f32, t_ext: f32) -> Vec<[f32; 6]> {
    let mut glass = vec![];
    let holes: Vec<[f32; 4]> = st.rooms.iter().flat_map(|r| r.floor_voids.iter().copied()).collect();
    for r in minus([0.05, 0.05, s.p.width - 0.05, s.p.depth - 0.05], &holes) {
        s.block(pt, "floor", r, y - SLAB_M + 0.02, y - 0.012);
    }
    // (axis, wall centre line, thickness, from, to, holes in building coordinates)
    struct Run {
        axis: usize,
        at: f32,
        t: f32,
        lo: f32,
        hi: f32,
        cut: Vec<(f32, f32, bool)>,
    }
    // (a core stays this far behind the paint, at its ends too: level with the wall it meets, it shone through there)
    let skin = 0.02;
    let mut runs: Vec<Run> = vec![];
    for r in &st.rooms {
        for (i, (mid, _, t, len)) in sides(r.rect).into_iter().enumerate() {
            let ext = r.back[i] > t_int * 0.75;
            let out = [-1.0, 1.0, 1.0, -1.0][i];
            let at = rect_at(r.rect, i) + out * r.back[i] * if ext { 0.5 } else { 1.0 };
            let c = if i % 2 == 0 { mid.x } else { mid.y };
            let sg = if i % 2 == 0 { t.x } else { t.y };
            let cut = r.holes[i].iter().map(|h| { let (a, b) = (c + h.a * sg, c + h.b * sg); (a.min(b), a.max(b), h.kind == "window") }).collect();
            runs.push(Run { axis: i % 2, at, t: if ext { t_ext } else { t_int }, lo: c - len * 0.5 - t_int + skin, hi: c + len * 0.5 + t_int - skin, cut });
        }
    }
    runs.sort_by(|a, b| a.axis.cmp(&b.axis).then(((a.at * 25.0).round() as i32).cmp(&((b.at * 25.0).round() as i32))).then(a.lo.total_cmp(&b.lo)));
    let mut lines: Vec<Run> = vec![];
    for r in runs {
        match lines.last_mut() {
            Some(l) if l.axis == r.axis && (l.at - r.at).abs() < 0.05 && r.lo < l.hi + 0.05 => {
                l.hi = l.hi.max(r.hi);
                l.cut.extend(r.cut);
            }
            _ => lines.push(r),
        }
    }
    for mut l in lines {
        l.cut.sort_by(|a, b| a.0.total_cmp(&b.0));
        let half = (l.t * 0.5 - skin).max(0.012);
        let mut put = |a: f32, b: f32, y0: f32, y1: f32| {
            let r = if l.axis == 0 { [a, l.at - half, b, l.at + half] } else { [l.at - half, a, l.at + half, b] };
            if b - a > 0.08 {
                s.block(pt, "wall", r, y + y0, y + y1);
            }
        };
        let (lo, hi) = (l.lo, l.hi);
        // a long glass front is one wall, not a block to every bay
        if l.cut.iter().filter(|c| c.2).count() > 6 {
            let mut x = lo;
            for part in l.cut.iter().filter(|c| !c.2).chain(std::iter::once(&(hi, hi, false))) {
                let (a, b) = (x, part.0 - skin);
                if b - a > 0.08 {
                    let (c, h) = ((a + b) * 0.5, (b - a) * 0.5);
                    let (cx, cz, hx, hz) = if l.axis == 0 { (c, l.at, h, half) } else { (l.at, c, half, h) };
                    glass.push([cx - s.p.width * 0.5, 0.0, cz - s.p.depth * 0.5, hx, s.wall_h * 0.5, hz]);
                }
                x = x.max(part.1 + skin);
            }
            continue;
        }
        let mut x = lo;
        for part in l.cut.iter().chain(std::iter::once(&(hi, hi, false))) {
            put(x, part.0 - skin, 0.0, s.wall_h - 0.02);
            if part.2 {
                put(part.0.max(x) - skin, part.1 + skin, 0.0, 0.85);
            }
            x = x.max(part.1 + skin);
        }
    }
    glass
}

fn draw_leaf(pt: &mut Painter, s: &Site, l: &Level, d: &Door, public: bool) {
    let Some(room) = l.rooms.iter().find(|r| r.id == d.swing_into).or_else(|| l.rooms.iter().find(|r| r.id == d.a || r.id == d.b)) else { return };
    let outwards = d.swing_into == "outside";
    let r = room.rect;
    let (along, lo, hi, face, n) = match d.axis {
        Axis::X => { let near = (d.at - r[1]).abs() < (d.at - r[3]).abs(); (Vec2::X, r[0], r[2], if near { r[1] } else { r[3] }, Vec2::new(0.0, if near { 1.0 } else { -1.0 })) }
        Axis::Z => { let near = (d.at - r[0]).abs() < (d.at - r[2]).abs(); (Vec2::Y, r[1], r[3], if near { r[0] } else { r[2] }, Vec2::new(if near { 1.0 } else { -1.0 }, 0.0)) }
    };
    let (face, n) = if outwards { ((face - (n.x + n.y) * s.p.exterior_wall_m), -n) } else { (face, n) };
    let point = |c: f32| if d.axis == Axis::X { Vec2::new(c, face) } else { Vec2::new(face, c) };
    let h = d.height.clamp(1.8, s.wall_h - 0.03) - 0.02;
    let of = |id: &str| l.rooms.iter().find(|r| r.id == id);
    if let Some(cab) = [&d.a, &d.b].into_iter().filter_map(|i| of(i)).find(|r| r.kind == "lift") {
        // a lift's doors stay shut while its cab is elsewhere: the open shaft behind them was a black hole in the wall
        let mid = if d.axis == Axis::X { Vec2::new(d.centre, d.at) } else { Vec2::new(d.at, d.centre) };
        let c = Vec2::new(cab.rect[0] + cab.rect[2], cab.rect[1] + cab.rect[3]) * 0.5;
        let to = if d.axis == Axis::X { Vec2::new(0.0, (mid.y - c.y).signum()) } else { Vec2::new((mid.x - c.x).signum(), 0.0) };
        let size = [r3c(d.width - 0.004), r3c(h)];
        let spec = LeafSpec { kind: "lift".into(), era: pt.era.clone(), tier: s.p.tier.clone(), size, public, seed: 0 };
        s.put(pt, "door", Recipe::Leaf(spec), s.world(mid.x, l.y + 0.004 + h * 0.5, mid.y), to.x.atan2(to.y), Vec3::new(size[0], size[1], 0.05), 0.0, true, json!({"door": false, "lift": true}));
        return;
    }
    let garage = d.kind == "garage";
    let double = d.width > 1.25 && !garage;
    let w = r3c(if double { d.width * 0.5 - 0.008 } else { d.width - 0.012 });
    // inside a public building doors are solid, those of the public halls apart
    let inner = s.p.plan == "civic" && matches!(d.kind.as_str(), "door" | "wide" | "room" | "service" | "interior" | "internal");
    let spec = LeafSpec { kind: if inner { "civic".into() } else { d.kind.clone() }, era: pt.era.clone(), tier: s.p.tier.clone(), size: [w, r3c(h)], public, seed: if d.kind == "entrance" { s.p.seed % 4 } else { s.p.seed % 3 } };
    // hinged on the side nearer the corner, so the leaf folds back against that wall
    let first = if d.centre - lo < hi - d.centre { -1.0 } else { 1.0f32 };
    let mut r1 = Rng::new(hash_str(&format!("{}{}{}", d.a, d.b, d.centre)) ^ s.p.seed);
    for side in if double { vec![-1.0, 1.0] } else { vec![first] } {
        let hinge = point(d.centre + side * (d.width * 0.5 - 0.006)) + n * 0.022;
        let shut = -along * side;
        let gap = if side < 0.0 { d.centre - d.width * 0.5 - lo } else { hi - d.centre - d.width * 0.5 };
        // folded right back when there is a wall to stand against, else somewhere short of square
        let ajar = matches!(d.kind.as_str(), "bathroom" | "closet" | "fire_exit" | "secure");
        let a = if garage { 0.0 } else if ajar { r1.range([0.25, 0.7]) } else if gap < w { 1.5 } else { r1.range([1.15, 1.5]) };
        let dir = shut * a.cos() + n * a.sin();
        let c = if garage { point(d.centre) - n * 0.06 } else { hinge + dir * w * 0.5 };
        let at = s.world(c.x, l.y + 0.012 + h * 0.5, c.y);
        s.put(pt, "door", Recipe::Leaf(spec.clone()), at, (-dir.y).atan2(dir.x), Vec3::new(w, r3c(h), 0.05), 0.0, garage, json!({"door": d.kind}));
    }
}

fn draw_stair(pt: &mut Painter, s: &Site, st: &super::floorplan::Stair, public: bool) {
    let p = s.p;
    let [x0, z0, x1, z1] = st.slot;
    let base = p.levels.iter().find(|l| l.index == st.from_level).map(|l| l.y).unwrap_or(0.0);
    let loc = |r: [f32; 4]| [r3c(r[0] - x0), r3c(r[1] - z0), r3c(r[2] - x0), r3c(r[3] - z0)];
    let pt3 = |q: [f32; 3]| [r3c(q[0] - x0), r3c(q[1] - base), r3c(q[2] - z0)];
    // landings level with a storey are that storey's floor
    let landings: Vec<_> = st.landings.iter().filter(|l| !p.levels.iter().any(|q| (q.y - l.y).abs() < 0.02)).collect();
    let spec = StairSpec {
        era: pt.era.clone(),
        tier: p.tier.clone(),
        public,
        size: [r3c(x1 - x0), p.floor_height_m, r3c(z1 - z0)],
        flights: st.flights.iter().map(|f| (loc(f.rect), f.dir, r3c(f.y0 - base), r3c(f.y1 - base), f.risers)).collect(),
        landings: landings.iter().map(|l| (loc(l.rect), r3c(l.y - base))).collect(),
        rails: st.railings.iter().map(|r| (r.kind == "guard", pt3(r.from), pt3(r.to), r.height)).collect(),
        moving: st.kind == "escalator",
    };
    let size = Vec3::from(spec.size);
    s.put(pt, "stair", Recipe::Stair(spec), s.world((x0 + x1) * 0.5, base + size.y * 0.5, (z0 + z1) * 0.5), 0.0, size, 0.0, false, json!({}));
    // ramps under the steps, a box in each landing
    for f in &st.flights {
        let c = Vec2::new((f.rect[0] + f.rect[2]) * 0.5, (f.rect[1] + f.rect[3]) * 0.5);
        let d = Vec2::from(f.dir);
        let run = if d.x.abs() > 0.5 { f.rect[2] - f.rect[0] } else { f.rect[3] - f.rect[1] };
        let wide = if d.x.abs() > 0.5 { f.rect[3] - f.rect[1] } else { f.rect[2] - f.rect[0] };
        let (a, b) = (c - d * run * 0.5, c + d * run * 0.5);
        pt.beam("stair", s.world(a.x, f.y0 - 0.02, a.y), s.world(b.x, f.y1 - st.riser_m - 0.02, b.y), wide - 0.1, 0.06, [0.6, 0.5, 0.4], true);
    }
    for l in landings {
        let r = l.rect;
        s.block(pt, "stair", [r[0] + 0.02, r[1] + 0.02, r[2] - 0.02, r[3] - 0.02], l.y - 0.19, l.y - 0.02);
    }
}

/// Radiators under the windows where the wall is free, and what people put down on the sills.
fn under_windows(pt: &Painter, s: &Site, l: &Level, r: &Room, seed: u64, taken: &[[f32; 4]], small: &mut Vec<(FurnSpec, [f32; 3], f32)>) {
    let (p, e) = (s.p, era_index(&pt.era));
    let c = Vec2::new((r.rect[0] + r.rect[2]) * 0.5, (r.rect[1] + r.rect[3]) * 0.5);
    let has = |k: &[&str]| k.iter().any(|k| r.kind.contains(k));
    let bare = has(&["garage", "storage", "store", "stair", "lift", "plant", "cell", "vault", "machine", "workshop", "barn", "stable", "pool", "hangar"]);
    let warm = !bare && (e == 5 || e == 4 && tier_index(&p.tier) >= 2);
    let homely = has(&["living", "bed", "kitchen", "study", "dining", "parlour", "hall", "office", "sitting", "nursery", "library", "class", "lounge"]);
    for (n, w) in l.windows.iter().filter(|w| w.room == r.id && w.sill > 0.35 && w.sill < 2.2).enumerate() {
        let along_x = w.axis == Axis::X;
        let (lo, hi, mid) = if along_x { (r.rect[1], r.rect[3], c.y) } else { (r.rect[0], r.rect[2], c.x) };
        let (face, inward) = if w.at < mid { (lo, 1.0) } else { (hi, -1.0) };
        let facing = if along_x { Vec2::new(0.0, inward) } else { Vec2::new(inward, 0.0) };
        let at = |out: f32| if along_x { Vec2::new(w.centre, face + inward * out) } else { Vec2::new(face + inward * out, w.centre) };
        let yaw = r3c(facing.x.atan2(facing.y));
        let mut add = |item: &str, size: [f32; 3], out: f32, foot: f32, n: usize| {
            let q = at(out);
            let spec = FurnSpec { item: item.into(), size, era: pt.era.clone(), tier: p.tier.clone(), seed: seed + 11 * (n as u64 % 5), ..Default::default() };
            small.push((spec, [r3c(q.x - c.x), r3c(foot - s.wall_h * 0.5), r3c(q.y - c.y)], yaw));
        };
        // nothing may stand against that stretch of wall, on the floor or above it
        let free = |half: f32, deep: f32| {
            let (a, b) = (at(0.0), at(deep));
            let g = if along_x { Vec2::new(half, 0.0) } else { Vec2::new(0.0, half) };
            let (lo, hi) = (a.min(b) - g, a.max(b) + g);
            !l.items.iter().any(|i| i.room == r.id && i.kind != "light" && i.height > 0.03 && overlap([lo.x, lo.y, hi.x, hi.y], i.rect)) && !taken.iter().any(|t| overlap([lo.x, lo.y, hi.x, hi.y], *t)) && !l.doors.iter().any(|d| (d.a == r.id || d.b == r.id) && { let q = if d.axis == Axis::X { Vec2::new(d.centre, d.at) } else { Vec2::new(d.at, d.centre) }; q.distance(at(0.0)) < half + d.width * 0.5 + 0.15 })
        };
        let wide = ((w.width * 0.8).min(1.8) * 10.0).round() / 10.0;
        if warm && w.sill >= 0.6 && w.width >= 0.7 && free(wide * 0.5 + 0.05, 0.2) {
            let h = ((w.sill - 0.24).min(0.6) * 20.0).round() / 20.0;
            add("radiator", [wide, h, if e == 4 { 0.16 } else { 0.1 }], if e == 4 { 0.1 } else { 0.07 }, if e == 4 { 0.0 } else { 0.12 }, 0);
        }
        if homely && e >= 2 && (hash_str(&r.id) >> (n % 16)) & 3 != 0 && w.width > 0.6 {
            add("sill_things", [((w.width - 0.2) * 5.0).floor().max(1.0) / 5.0, 0.2, 0.1], 0.0, w.sill + 0.0045, n);
        }
    }
}

/// The ribs of a shed's roof sheets, which a lamp's chain stops at.
const RIBS: f32 = 0.05;

/// Pieces that stand in rows of their own kind: three makes of each, so that no two neighbours are twins.
const OFTEN: [&str; 12] = ["workstation", "desk", "computer_desk", "classroom_desk", "gondola", "display_shelf", "bookshelf", "book_stack", "low_book_stack", "cafe_table", "steel_shelving", "armchair"];

/// What lights the room and what its light falls on (roomlight.rs): lamps, windows, furniture and colours, from the
/// middle of the room's floor plan at half the storey's height.
fn room_light(p: &BuildingPlan, l: &Level, r: &Room, st: &StoreySpec, wall_h: f32, top: f32, lamps: &[(FurnSpec, [f32; 3], f32)], small: &[(Vec3, f32, bool)], fire: Option<Vec2>) -> RoomLight {
    let e = era_index(&st.era);
    let c = Vec2::new((r.rect[0] + r.rect[2]) * 0.5, (r.rect[1] + r.rect[3]) * 0.5);
    let (w, d) = (r.rect[2] - r.rect[0], r.rect[3] - r.rect[1]);
    // (heights from the middle of the room, which a hung ceiling lowers)
    let mid = top * 0.5;
    let up = mid - wall_h * 0.5;
    let f = finish(&r.kind, e, tier_index(&p.tier), st.level, st, hash_str(&r.id) ^ p.seed);
    let col = |m: &Mat| m.col.to_array().map(r3c);
    let mut q = RoomLight { centre: [0.0, r3c(up), 0.0], half: [r3c(w * 0.5), r3c(mid), r3c(d * 0.5)], colors: [col(&f.floor.1), col(&f.wall), col(&f.ceiling)], open: r.open || super::civic::is_void(&r.kind), ..Default::default() };
    if !lamps.is_empty() {
        // as bright as such a room is planned, though the eye makes less of the difference between a dim room and a
        // bright one than a light meter does
        let lux = if r.lux_target > 0.0 { r.lux_target } else { 150.0 }.clamp(30.0, 1000.0);
        let level = 0.7 * (lux / 500.0).powf(0.45) * if e < 4 { 0.4 } else if e == 4 { 0.75 } else { 1.0 };
        // (by a fire people burn fewer candles, and its light and shadows are what is seen)
        q.flux = r3c(level * w * d * if fire.is_some() && e < 4 { 0.4 } else { 1.0 });
        let flat = lamps.iter().filter(|l| l.0.item == "ceiling_panel").count() * 2 > lamps.len();
        let track = lamps.iter().all(|l| l.0.item == "track_spots");
        // (a wide disc close under the ceiling shines down like a panel: a pool below it, darker corners)
        let hung = lamps.iter().all(|l| l.0.item == "high_bay");
        let disc = hung || e >= 5 && lamps.iter().all(|l| l.0.size[1] < 0.15 && l.0.size[0] >= 0.25 && l.1[1] - up > mid - 0.25);
        q.round = if flat { 0.0 } else if track { -1.0 } else if e < 4 { 0.9 } else if disc { 0.15 } else { 0.6 };
        // (what is let into the ceiling or close under it throws no light on it)
        q.set_lamps(&lamps.iter().map(|(s, at, yaw)| {
            // (the plan keeps a square free for a rail, whichever way it runs)
            let deep = if s.item == "track_spots" { 0.12 } else { s.size[2] };
            let (a, b) = if yaw.sin().abs() > 0.7 { (deep, s.size[0]) } else { (s.size[0], deep) };
            [at[0], r3c(if hung { at[1] + 0.05 - up } else if flat || lamps.len() > crate::roomlight::MAX_LAMPS || s.size[1] < 0.15 && at[1] - up > mid - 0.25 { mid - 0.004 } else { (at[1] + s.size[1] * 0.4 - up).min(mid - 0.03) }), at[2], a * 0.5, b * 0.5]
        }).collect::<Vec<_>>());
    }
    // lamps and candles on the furniture, as far as there is room for them
    let own = q.lamps.len();
    if own > 0 && own < crate::roomlight::MAX_LAMPS {
        let mut small: Vec<_> = small.iter().filter(|(v, ..)| v.x.abs() < w * 0.5 && v.z.abs() < d * 0.5).collect();
        small.sort_by(|a, b| b.1.total_cmp(&a.1));
        small.truncate(crate::roomlight::MAX_LAMPS - own);
        let more: f32 = small.iter().map(|s| s.1).sum();
        let sum = q.flux + more;
        q.lamps.iter_mut().for_each(|l| l[3] = r3c(l[3] * q.flux / sum));
        q.lamps.extend(small.iter().map(|(v, k, shaded)| {
            // (roomlight.rs: smaller than 4 cm is a bulb in a shade)
            let half = if *shaded { 0.03 } else { 0.05 };
            [r3c(v.x), r3c(v.y - mid), r3c(v.z), r3c(k / sum), half, half]
        }));
        q.flux = r3c(sum);
    }
    q.fire = if fire.is_some() { 1.7 } else { 0.0 };
    q.fire_at = fire.map(|v| [r3c(v.x), r3c(v.y)]);
    let windows = l.windows.iter().filter(|v| v.room == r.id).map(|v| {
        let x = v.axis == Axis::X;
        let side = if x { if v.at < c.y { 0.0 } else { 2.0 } } else if v.at > c.x { 1.0 } else { 3.0 };
        let head = v.head.min(top);
        [side, r3c(v.centre - if x { c.x } else { c.y }), r3c((v.sill + head) * 0.5 - mid), r3c(v.width * 0.5), r3c(((head - v.sill) * 0.5).max(0.05))]
    });
    q.set_windows(windows.collect());
    let mut boxes: Vec<_> = l.items.iter().filter(|i| i.room == r.id && i.kind != "light" && i.mount_height <= 0.0 && i.height > 0.2).map(|i| {
        let [x0, z0, x1, z1] = i.rect;
        [r3c((x0 + x1) * 0.5 - c.x), r3c((z0 + z1) * 0.5 - c.y), r3c(i.height.min(top)), r3c((x1 - x0) * 0.5), r3c((z1 - z0) * 0.5)]
    }).collect();
    boxes.sort_by(|a, b| (b[2] * (b[3] + b[4])).total_cmp(&(a[2] * (a[3] + a[4]))));
    boxes.truncate(crate::roomlight::MAX_BOXES);
    q.boxes = boxes;
    q
}

/// A rail of spots at `q`, along x (or z, if turned `sideways`), hangs an arm's length off the wall it runs along, where its beams draw
/// their arcs, if no other rail of the room is nearer to that wall.
fn by_the_wall(q: Vec2, sideways: bool, r: &Room, l: &Level) -> Vec2 {
    const OFF: f32 = 0.85;
    let k = if sideways { 0 } else { 1 };
    let across = |i: &Item| (i.rect[k] + i.rect[k + 2]) * 0.5;
    let rails = || l.items.iter().filter(|i| i.room == r.id && i.item == "track_spots").map(across);
    let (lo, hi) = (r.rect[k], r.rect[k + 2]);
    let (first, last) = (rails().fold(f32::MAX, f32::min), rails().fold(f32::MIN, f32::max));
    let mut q = q;
    if hi - lo > OFF * 2.0 + 0.6 {
        if q[k] - first < 0.1 && q[k] - lo <= hi - q[k] {
            q[k] = q[k].min(lo + OFF);
        } else if last - q[k] < 0.1 {
            q[k] = q[k].max(hi - OFF);
        }
    }
    q
}

fn furnish(pt: &mut Painter, s: &Site, l: &Level, li: usize, st: &StoreySpec, lamps_left: &mut i32) {
    let p = s.p;
    let old = era_index(&pt.era) < 4;
    for (ri, r) in l.rooms.iter().enumerate() {
        let seed = (hash_str(&r.id) ^ p.seed) % 11;
        let frame = st.rooms.get(ri).and_then(|q| q.frame.as_ref());
        let (c, dim) = (Vec2::new((r.rect[0] + r.rect[2]) * 0.5, (r.rect[1] + r.rect[3]) * 0.5), Vec3::new(r.rect[2] - r.rect[0], s.wall_h, r.rect[3] - r.rect[1]));
        let mid = l.y + s.wall_h * 0.5;
        let top = ceiling_of(p, l, li, r, s.wall_h);
        let mut small: Vec<(FurnSpec, [f32; 3], f32)> = vec![];
        let mut lamps: Vec<(FurnSpec, [f32; 3], f32)> = vec![];
        // flat panels where the ceiling is a grid of tiles
        let panels = matches!(era_index(&pt.era), 5 | 6) && super::civic::look_of(&p.building, &r.kind).is_some_and(|k| matches!(k, "" | "carpet" | "library" | "lab" | "kids" | "theatre" | "wet"));
        let mut fire: Option<Vec2> = None;
        let mut lit: Vec<(Vec3, f32, bool)> = vec![];
        let models = Dresser::new(pt, p, l, r, top);
        // (the lamps on the walls of an old works lit nothing in the middle of it: it has them hanging in rows)
        let high = era_index(&pt.era) == 4 && frame.is_some_and(|f| f.kind != halls::Kind::Deck);
        for (n, it) in l.items.iter().filter(|i| i.room == r.id).enumerate() {
            let [x0, z0, x1, z1] = it.rect;
            let q = Vec2::new((x0 + x1) * 0.5, (z0 + z1) * 0.5);
            let mounted = it.mount_height > 0.0;
            let mut facing = Vec2::from(it.facing);
            let light = it.kind == "light";
            let on_wall = light && [(q.x - r.rect[0]).abs(), (q.x - r.rect[2]).abs(), (q.y - r.rect[1]).abs(), (q.y - r.rect[3]).abs()].iter().any(|v| *v < 0.15);
            if light && on_wall {
                // wall lamps: turned to face off the nearest wall
                let g = [(q.x - r.rect[0], Vec2::X), (r.rect[2] - q.x, -Vec2::X), (q.y - r.rect[1], Vec2::Y), (r.rect[3] - q.y, -Vec2::Y)];
                facing = g.into_iter().min_by(|a, b| a.0.abs().total_cmp(&b.0.abs())).unwrap().1;
            }
            let sideways = facing.x.abs() > 0.5;
            let (w, d) = if sideways { (z1 - z0, x1 - x0) } else { (x1 - x0, z1 - z0) };
            let size = [w, it.height.max(0.02), d].map(|v| (v * 100.0).round().max(2.0) / 100.0);
            let decor = it.kind == "decor" || mounted;
            // (what a terminal holds is bigger and varies by place, not by room)
            let transport = super::terminal::plans(&p.building);
            let spec = FurnSpec { analog: era_index(&pt.era) == 5 && p.technology > 0.0 && p.technology < 7.9, item: it.item.clone(), size, era: pt.era.clone(), tier: p.tier.clone(), seed: seed + if decor { 11 * (n as u64 % 4) } else if OFTEN.contains(&it.item.as_str()) { 11 * (n as u64 % 3) } else { 0 }, text: it.text.clone(), colors: it.colors.clone(), year: if transport { p.year } else { 0 }, head: if it.item == "stove" { (top * 100.0).round() as i32 } else { 0 }, bare: false };
            let yaw = if facing == Vec2::ZERO { 0.0 } else { facing.x.atan2(facing.y) };
            let foot = if light && !on_wall { top - size[1] - 0.012 } else if light { it.mount_height } else if mounted { it.mount_height - size[1] * 0.5 } else { 0.0 };
            let q = if light && it.item == "track_spots" { by_the_wall(q, sideways, r, l) } else { q };
            // hung things keep their back on the wall face
            let q = if on_wall { q + facing * 0.0 } else { q };
            let local = [r3c(q.x - c.x), r3c(foot - s.wall_h * 0.5), r3c(q.y - c.y)];
            if light && on_wall && high {
                continue;
            }
            if light {
                let mut spec = spec;
                if panels && !on_wall {
                    spec.item = "ceiling_panel".into();
                    spec.size = [0.6, 0.03, 0.6];
                }
                if let Some(f) = frame.filter(|_| !on_wall) {
                    // sheds have big lamps on chains below the girders, parking decks battens between the beams
                    let q = f.beside(q);
                    let deck = f.kind == halls::Kind::Deck;
                    let low = (f.clear(top) - 0.5).max(top - 2.2).max(2.6);
                    spec.item = if deck { "batten" } else { "high_bay" }.into();
                    spec.size = if deck { [1.25, 0.09, 0.13] } else { [0.44, r3c(top - RIBS - low), 0.44] };
                    let yaw = if f.along_x { PI * 0.5 } else { 0.0 };
                    let foot = if deck { top - 0.1 } else { low };
                    lamps.push((spec, [r3c(q.x - c.x), r3c(foot - s.wall_h * 0.5), r3c(q.y - c.y)], r3c(yaw)));
                    continue;
                }
                let local = if panels && !on_wall { [local[0], r3c(top - 0.036 - s.wall_h * 0.5), local[2]] } else { local };
                lamps.push((spec, local, r3c(yaw)));
                continue;
            }
            let spot = Spot { q, facing, yaw, size: size.into(), foot };
            if models.stand_in(pt, s, it, &spot, n, &spec) {
                continue;
            }
            // (a library model on top takes the place of what the piece would carry itself)
            let spec = FurnSpec { bare: !mounted && models.carries(&it.item, &spot, n), ..spec };
            // (what burns under the wall cupboards or in a shop's glass case has no shade round it)
            let shaded = era_index(&pt.era) >= 5 && !it.item.contains("cabinets") && !it.item.ends_with("_case");
            lit.extend(lamps_on(&spec).into_iter().map(|(v, k)| (v3(q.x - c.x, foot, q.y - c.y) + Quat::from_rotation_y(yaw) * v, k, shaded)));
            if mounted || size[1] < 0.05 && it.kind == "decor" {
                small.push((spec, local, r3c(yaw)));
                continue;
            }
            // open fires: the flames are their own glowing entity, with a light
            let at = |y: f32, z: f32| { let v = q + facing * z; s.world(v.x, l.y + y, v.y) };
            let flame = match it.item.as_str() {
                "fire_pit" => Some((0.08, 0.0, [size[0] * 0.5, 0.5, size[2] * 0.5])),
                "forge" => Some((size[1] * 0.8 + 0.06, -0.05, [0.4, 0.25, 0.3])),
                "hearth" | "cauldron_hearth" => Some((0.14, -size[2] * 0.15, [size[0] * 0.44, 0.6, 0.26])),
                "stove" | "commercial_line" if old => Some((0.14, -size[2] * 0.15, [size[0] * 0.4, 0.4, 0.26])),
                _ => None,
            };
            let centre = at(size[1] * 0.5, 0.0);
            let mut extra = json!({"item": it.item});
            let boxes = super::fittings_transport::solids(&it.item, size);
            if let Some(b) = boxes.as_ref().filter(|b| !b.is_empty()) {
                extra["solids"] = json!(b.iter().map(|(c, h)| [c.x, c.y - size[1] * 0.5, c.z, h.x, h.y, h.z]).collect::<Vec<_>>());
            }
            s.put(pt, "furniture", Recipe::Furn(spec), centre, yaw, Vec3::from(size), 0.0, boxes.is_none_or(|b| !b.is_empty()), extra);
            models.on_top(pt, s, &it.item, &spot, n);
            if let Some((y, z, fs)) = flame {
                let v = q + facing * z;
                fire = Some(Vec2::new(v.x - c.x, v.y - c.y));
                *lamps_left -= 1;
                // (the whole mouth of a hearth glows, its sooty back and sides as well as the flames, so the light comes
                // from just before the jambs: from deep inside they would cut it off in a line across the floor)
                let out = if matches!(it.item.as_str(), "hearth" | "cauldron_hearth") { r3c(size[2] * 0.5 - 0.06 - z) } else { 0.0 };
                pt.light = Some(EntityLight { color: "#ffb981".into(), brightness: 0.42, range: (dim.x.max(dim.z) * 1.2).clamp(4.0, 12.0), flicker: 0.3, offset: [0.0, 0.08, out], size: 0.35, ..Default::default() });
                let fspec = FurnSpec { item: "flames".into(), size: fs.map(|v| (v * 20.0).round() / 20.0), seed: seed % 4, ..Default::default() };
                let fsz = Vec3::from(fspec.size);
                s.put(pt, "light", Recipe::Furn(fspec), at(y + fsz.y * 0.5, z), yaw, fsz, 0.0, false, json!({}));
            }
        }
        if let Some(f) = frame.filter(|_| high && lamps.is_empty()) {
            let low = (f.clear(top) - 0.5).max(top - 2.2).max(2.6);
            let (nx, nz) = ((dim.x / 6.5).round().clamp(1.0, 9.0), (dim.z / 6.5).round().clamp(1.0, 9.0));
            for i in 0..(nx * nz) as i32 {
                let (a, b) = ((i % nx as i32) as f32 + 0.5, (i / nx as i32) as f32 + 0.5);
                let q = f.beside(Vec2::new(r.rect[0] + dim.x * a / nx, r.rect[1] + dim.z * b / nz));
                let spec = FurnSpec { item: "high_bay".into(), size: [0.44, r3c(top - RIBS - low), 0.44], era: pt.era.clone(), tier: p.tier.clone(), seed, ..Default::default() };
                lamps.push((spec, [r3c(q.x - c.x), r3c(low - s.wall_h * 0.5), r3c(q.y - c.y)], 0.0));
            }
        }
        let taken = models.along_walls(pt, s);
        if let Some(f) = frame {
            super::halls_fill::draw(pt, s, p, l, r, f, l.y, top);
        }
        if !r.outdoor && fire.is_none() {
            under_windows(pt, s, l, r, seed, &taken, &mut small);
        }
        let mut whole = (!r.outdoor).then(|| Box::new(room_light(p, l, r, st, s.wall_h, top, &lamps, &lit, fire)));
        let recorded = whole.is_some();
        // a room without lamps of its own is lit by its windows alone
        let unlit = |room| EntityLight { brightness: 1e-3, range: 0.1, shadows: false, room, ..Default::default() };
        if !small.is_empty() {
            if lamps.is_empty() {
                pt.light = whole.take().map(|w| unlit(Some(w)));
            }
            let g = GroupSpec { size: dim.to_array().map(r3c), parts: small };
            s.put(pt, "furniture", Recipe::Group(g), s.world(c.x, mid, c.y), 0.0, dim, 0.0, false, json!({"room": r.id}));
        }
        if !lamps.is_empty() {
            // one light stands for all of a room's lamps, just under the ceiling; a great hall has one to a bay
            let (nx, nz) = ((dim.x / 26.0).ceil().max(1.0), (dim.z / 26.0).ceil().max(1.0));
            let bay = Vec2::new(dim.x / nx, dim.z / nz);
            for b in 0..(nx * nz) as i32 {
                let (i, j) = ((b % nx as i32) as f32, (b / nx as i32) as f32);
                let (lo, m) = (Vec2::new(i * bay.x - dim.x * 0.5, j * bay.y - dim.z * 0.5), Vec2::new((i + 0.5) * bay.x - dim.x * 0.5, (j + 0.5) * bay.y - dim.z * 0.5));
                let part: Vec<_> = lamps.iter().filter(|l| nx * nz < 1.5 || l.1[0] >= lo.x && l.1[0] < lo.x + bay.x && l.1[2] >= lo.y && l.1[2] < lo.y + bay.y).map(|l| (l.0.clone(), [r3c(l.1[0] - m.x), l.1[1], r3c(l.1[2] - m.y)], l.2)).collect();
                if part.is_empty() {
                    continue;
                }
                let dim = Vec3::new(bay.x, dim.y, bay.y);
                let room = whole.take();
                // (the room's record lights all of it: a second lamp to a bay only made a bright spot on the ceiling)
                if room.is_some() || !recorded && *lamps_left > 0 && !(fire.is_some() && dim.x * dim.z < 25.0) {
                    *lamps_left -= 1;
                    let reach = Vec2::new(dim.x, dim.z).length();
                    let brightness = (0.35 + dim.x * dim.z * 0.045).min(if nx * nz > 1.5 { 9.0 } else { 4.0 }) * if old { 0.5 } else { 1.0 };
                    pt.light = Some(EntityLight {
                        color: if old { "#ffb066" } else if era_index(&pt.era) == 4 { "#ffd09a" } else if p.is_public { "#fff1df" } else { "#ffdfb5" }.into(),
                        brightness,
                        range: (reach * 0.8).clamp(3.5, if nx * nz > 1.5 { 30.0 } else { 20.0 }),
                        offset: [0.0, top - s.wall_h * 0.5 - 0.8, 0.0],
                        flicker: if old { 0.15 } else { 0.0 },
                        shadows: false,
                        room: room.map(|mut w| {
                            w.centre[0] -= r3c(m.x);
                            w.centre[2] -= r3c(m.y);
                            w.flux /= brightness;
                            w
                        }),
                        ..Default::default()
                    });
                }
                let g = GroupSpec { size: dim.to_array().map(r3c), parts: part };
                s.put(pt, "light", Recipe::Group(g), s.world(c.x + m.x, mid, c.y + m.y), 0.0, dim, 3.0, false, json!({"room": r.id}));
            }
        }
        if let Some(mut w) = whole {
            // nothing else to carry it: a speck inside the ceiling does
            let up = top + 0.05 - s.wall_h * 0.5;
            w.centre[1] -= r3c(up);
            pt.light = Some(unlit(Some(w)));
            pt.put("light", "cube", s.world(c.x, mid + up, c.y), s.yaw(0.0), Vec3::splat(0.01), [0.8; 3], 0.0, false, json!({"room": r.id}));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_floorboards_where_people_work_with_machines() {
        let lib = super::super::Library::get();
        let wood = boards([0.5; 3], 0.12, false).id;
        let rooms = ["hangar", "warehouse_floor", "factory_floor", "parking_deck", "workshop", "storage", "plant_room", "corridor", "stair", "changing", "office"];
        for building in ["hangar", "airstrip", "works_hall", "dock_shed", "cargo_terminal", "data_center", "fusion_plant", "rail_yard", "parking_garage", "factory", "warehouse"] {
            assert!(matches!(lib.category(building), "industrial" | "transport"), "{building}");
            for kind in rooms {
                for (e, seed) in [(5, 4), (5, 7), (6, 5)] {
                    let s = StoreySpec { building: building.into(), size: [40.0 + seed as f32, 6.0, 30.0], ..Default::default() };
                    let f = finish(kind, e, 2, 0, &s, seed);
                    assert!(f.floor.1.id != wood, "{building}: {kind} in era {e} has floorboards");
                    assert!(kind != "hangar" || f.skirt.is_none(), "a hangar has no skirting board");
                }
            }
        }
        // and the rooms that are really planned there
        let rs = lib.resolve(&super::super::Profile { era: "modern".into(), ..Default::default() }).unwrap();
        for (building, t) in &rs.buildings {
            if !matches!(t.category.as_str(), "industrial" | "transport") {
                continue;
            }
            let seed = 4;
            let Ok(p) = super::super::floorplan::plan_building(&rs, &super::super::floorplan::Input { building: building.clone(), tier: "middle".into(), seed, ..Default::default() }) else { continue };
            for r in p.levels.iter().flat_map(|l| &l.rooms) {
                let s = StoreySpec { building: building.clone(), size: [p.width, 6.0, p.depth], ..Default::default() };
                let f = finish(&r.kind, 5, 2, 0, &s, seed);
                assert!(f.floor.1.id != wood || matches!(r.kind.as_str(), "taproom" | "dining_hall") || r.kind.starts_with("shop_"), "{building}: {} has floorboards", r.kind);
            }
        }
        // a house keeps its own
        let s = StoreySpec { building: "suburban_house".into(), size: [12.0, 2.6, 9.0], ..Default::default() };
        assert!(finish("living", 5, 2, 0, &s, 1).floor.1.id == wood);
    }
}
