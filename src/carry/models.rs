//! The meshes of the things people carry, made in code. Metres; +y up, +z the way the carrier walks. The origin is where
//! the hand holds it (what is worn is made in the frame of the body at rest). What is `dyed` takes on the colour of its
//! owner's (`super::tint`).

use super::{Rig, Thing, STRAP_X};
use crate::architect::kit::M_GLOW;
use crate::treegen::{pack_snorm, Mesh};
use crate::vehicle::materials::{M_VEH, M_VEH_METAL};
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// A plain surface: colour, material, its layer (how rough it is), and how far it takes on the owner's colour.
#[derive(Clone, Copy)]
struct Look(Vec3, u32, u32, f32);

const fn matt(c: [f32; 3], rough: f32) -> Look {
    Look(Vec3::from_array(c), M_VEH, (rough * 255.0) as u32, 0.0)
}
/// The owner's colour, times `k`.
const fn dyed(k: f32, rough: f32) -> Look {
    Look(Vec3::splat(k), M_VEH, (rough * 255.0) as u32, 1.0)
}
const fn metal(c: [f32; 3], rough: f32) -> Look {
    Look(Vec3::from_array(c), M_VEH_METAL, (rough * 255.0) as u32, 0.0)
}

const FULL: f32 = 0.95;
const DARK: f32 = 0.55;
const STEEL: Look = metal([0.8, 0.8, 0.8], 0.3);

fn vert(m: &mut Mesh, p: Vec3, n: Vec3, l: Look, ao: f32) -> u32 {
    m.vert_ex(p, n, l.0, l.3, [p.x + p.z, p.y], l.1, ao, 0, l.2)
}

/// A flat quad, corners against the clock seen from the front.
fn quad(m: &mut Mesh, c: [Vec3; 4], l: Look, ao: f32) {
    let n = (c[1] - c[0]).cross(c[2] - c[0]).normalize_or(Vec3::Y);
    let i = c.map(|p| vert(m, p, n, l, ao));
    m.quad(i[0], i[1], i[2], i[3]);
}

/// A round bar along a path.
fn bar(m: &mut Mesh, path: &[Vec3], r: f32, sides: usize, l: Look) {
    let along = |i: usize| (path[(i + 1).min(path.len() - 1)] - path[i.saturating_sub(1)]).normalize_or(Vec3::Y);
    let mut u = along(0).any_orthonormal_vector();
    let first = m.vertices.len() as u32;
    for (i, p) in path.iter().enumerate() {
        let a = along(i);
        u = (u - a * u.dot(a)).normalize_or(a.any_orthonormal_vector());
        let w = u.cross(a);
        for k in 0..sides {
            let (s, c) = (k as f32 / sides as f32 * TAU).sin_cos();
            let n = u * c + w * s;
            vert(m, *p + n * r, n, l, 1.0);
        }
    }
    let n = sides as u32;
    for i in 0..path.len() as u32 - 1 {
        for k in 0..n {
            let (a, b) = (first + i * n + k, first + i * n + (k + 1) % n);
            m.indices.extend([a, a + n, b + n, a, b + n, b]);
        }
    }
    let last = first + (path.len() as u32 - 1) * n;
    for k in 1..n - 1 {
        m.indices.extend([first, first + k, first + k + 1, last, last + k + 1, last + k]);
    }
}

/// A flat band along a path: `n` out of its face, `w` wide, `t` thick.
fn band(m: &mut Mesh, path: &[(Vec3, Vec3)], w: f32, t: f32, l: Look) {
    let first = m.vertices.len() as u32;
    for (i, (p, n)) in path.iter().enumerate() {
        let along = (path[(i + 1).min(path.len() - 1)].0 - path[i.saturating_sub(1)].0).normalize_or(Vec3::Y);
        let side = along.cross(*n).normalize_or(Vec3::X) * w * 0.5;
        let up = *n * t;
        for (q, d) in [(*p - side + up, *n), (*p + side + up, *n), (*p + side + up * 0.9, side.normalize()), (*p + side, side.normalize()), (*p + side, -*n), (*p - side, -*n), (*p - side, -side.normalize()), (*p - side + up * 0.9, -side.normalize())] {
            vert(m, q, d, l, 1.0);
        }
    }
    for i in 0..path.len() as u32 - 1 {
        for k in [0, 2, 4, 6] {
            let (a, b) = (first + i * 8 + k, first + i * 8 + k + 1);
            m.indices.extend([a, b, b + 8, a, b + 8, a + 8]);
        }
    }
}

/// A padded strap along a path: round across, its bound edges drawn down onto the cloth. `w`: how wide it is at each point.
fn pad(m: &mut Mesh, path: &[(Vec3, Vec3)], w: &dyn Fn(f32) -> f32, t: f32, l: Look, edge: Look) {
    // (how far out, how high, and whether it is the binding)
    const CUT: [(f32, f32, bool); 10] = [(-0.96, -0.9, true), (-1.0, 0.10, true), (-0.86, 0.42, true), (-0.84, 0.40, false), (-0.55, 0.86, false), (0.0, 1.0, false), (0.55, 0.86, false), (0.84, 0.40, false), (0.86, 0.42, true), (1.0, 0.10, true)];
    let row = CUT.len() as u32 + 1;
    let first = m.vertices.len() as u32;
    let last = path.len() - 1;
    for (i, (p, n)) in path.iter().enumerate() {
        let along = (path[(i + 1).min(last)].0 - path[i.saturating_sub(1)].0).normalize_or(Vec3::Y);
        let side = along.cross(*n).normalize_or(Vec3::X);
        let half = w(i as f32 / last as f32) * 0.5;
        for (x, y, bound) in CUT.into_iter().chain([(0.96, -0.9, true)]) {
            let out = if y < 0.2 { side * x.signum() } else { (*n * (0.35 + y) + side * x * 0.9).normalize() };
            vert(m, *p + side * (x * half) + *n * (y * t), out, if bound { edge } else { l }, if y < 0.0 { 0.45 } else if y < 0.2 { 0.75 } else { 1.0 });
        }
    }
    for i in 0..last as u32 {
        for k in 0..row - 1 {
            let (a, b) = (first + i * row + k, first + i * row + k + 1);
            m.indices.extend([a, b, b + row, a, b + row, a + row]);
        }
    }
}

/// A path without its corners: `rounds` of evening out, its ends where they are.
fn eased(mut path: Vec<(Vec3, Vec3)>, rounds: usize) -> Vec<(Vec3, Vec3)> {
    for _ in 0..rounds {
        let q = path.clone();
        for i in 1..path.len() - 1 {
            path[i] = ((q[i - 1].0 + q[i].0 * 2.0 + q[i + 1].0) / 4.0, (q[i - 1].1 + q[i].1 * 2.0 + q[i + 1].1).normalize_or(q[i].1));
        }
    }
    path
}

/// One level of a soft body: height, half its size in x and z, how square it is (0 round .. 1), how it is moved in x and z.
#[derive(Clone, Copy)]
struct Ring {
    y: f32,
    half: Vec2,
    square: f32,
    off: Vec2,
}

fn ring(y: f32, x: f32, z: f32, square: f32) -> Ring {
    Ring { y, half: Vec2::new(x, z), square, off: Vec2::ZERO }
}

impl Ring {
    fn at(&self, k: usize, n: usize) -> Vec3 {
        // (a superellipse, its points spread so that the corners get theirs)
        let a = (k as f32 + 0.5) / n as f32 * TAU;
        let (s, c) = a.sin_cos();
        let e = 2.0 / (2.0 + 9.0 * self.square);
        let f = |x: f32| x.signum() * x.abs().powf(e);
        Vec3::new(self.off.x + self.half.x * f(c), self.y, self.off.y + self.half.y * f(s))
    }
}

/// A soft body through rings from the bottom up, shaded smoothly. `look`: by level and point.
fn loft(m: &mut Mesh, rings: &[Ring], n: usize, caps: [bool; 2], look: &dyn Fn(usize, Vec3) -> Look) {
    let first = m.vertices.len() as u32;
    let at = |i: usize, k: usize| rings[i].at(k % n, n);
    for i in 0..rings.len() {
        for k in 0..n {
            let p = at(i, k);
            let round = at(i, k + 1) - at(i, k + n - 1);
            let mut up = at((i + 1).min(rings.len() - 1), k) - at(i.saturating_sub(1), k);
            if up.length_squared() < 1e-10 {
                up = Vec3::Y;
            }
            let nrm = up.cross(round).normalize_or(Vec3::Y);
            vert(m, p, nrm, look(i, p), 0.8 + 0.2 * (i as f32 / rings.len() as f32));
        }
    }
    let w = n as u32;
    for i in 0..rings.len() as u32 - 1 {
        for k in 0..w {
            let (a, b) = (first + i * w + k, first + i * w + (k + 1) % w);
            m.indices.extend([a, a + w, b + w, a, b + w, b]);
        }
    }
    for (on, i, up) in [(caps[0], 0, -1.0f32), (caps[1], rings.len() - 1, 1.0)] {
        if on {
            let l = look(i, Vec3::new(0.0, rings[i].y, 0.0));
            let f: Vec<u32> = (0..n).map(|k| vert(m, at(i, k), Vec3::Y * up, l, 0.8)).collect();
            for k in 1..n - 1 {
                m.indices.extend(if up > 0.0 { [f[0], f[k + 1], f[k]] } else { [f[0], f[k], f[k + 1]] });
            }
        }
    }
}

/// Push the walls of the body that `loft` laid from vertex `from` on in and out by `dent`, and shade them anew.
fn press(m: &mut Mesh, from: usize, n: usize, rows: usize, dent: &dyn Fn(Vec3) -> f32) {
    let at: Vec<Vec3> = m.vertices[from..from + n * rows].iter().map(|v| Vec3::from(v.pos)).map(|p| p + Vec3::new(p.x, 0.0, p.z).normalize_or_zero() * dent(p)).collect();
    for i in 0..rows {
        for k in 0..n {
            let p = |i: usize, k: usize| at[i * n + k % n];
            let round = p(i, k + 1) - p(i, k + n - 1);
            let up = p((i + 1).min(rows - 1), k) - p(i.saturating_sub(1), k);
            let v = &mut m.vertices[from + i * n + k];
            v.pos = p(i, k).to_array();
            v.normal = pack_snorm(up.cross(round).normalize_or(Vec3::Y));
        }
    }
}

/// A handle or loop: an arch in the plane of z and y at `x`, from `-half` to `half`, `top` high over `y`.
fn arch(x: f32, y: f32, half: f32, top: f32, n: usize) -> Vec<Vec3> {
    (0..=n)
        .map(|i| {
            let a = i as f32 / n as f32 * PI;
            Vec3::new(x * (1.0 - 0.75 * a.sin()), y + top * a.sin().max(0.0).powf(0.75), -half * a.cos())
        })
        .collect()
}

pub fn kinds(t: Thing) -> usize {
    match t {
        Thing::Umbrella => 6,
        Thing::Phone | Thing::Call => 4,
        Thing::ShoppingBag => 3,
        Thing::Cup => 2,
        _ => 1,
    }
}

pub fn make(t: Thing, kind: usize, rig: Option<&Rig>) -> Mesh {
    match t {
        Thing::Umbrella => umbrella(kind, true),
        Thing::ShoppingBag => shopping_bag(kind),
        Thing::Briefcase => briefcase(),
        Thing::Basket => basket(),
        Thing::Handbag => handbag(),
        Thing::Parcel => parcel(),
        Thing::Cup => cup(kind),
        Thing::Phone | Thing::Call => phone(kind, t == Thing::Phone),
        Thing::ShoulderBag => rig.map_or_else(Mesh::default, shoulder_bag),
        Thing::Backpack => rig.map_or_else(Mesh::default, backpack),
    }
}

/// Half the width of an open umbrella, how deep its canopy is, and its ribs.
const SPAN: f32 = 0.51;
const DEEP: f32 = 0.215;
const RIBS: usize = 8;

/// An open umbrella, the hand at the origin. Kind 5 has panels in two shades, 3 and 4 a hooked handle, the others a
/// straight one. Not `fine`: for afar, without ribs.
pub fn umbrella(kind: usize, fine: bool) -> Mesh {
    let mut m = Mesh::default();
    open_umbrella(&mut m, kind, fine, Vec3::ONE);
    m
}

/// An umbrella for afar in the hand of a figure 1.75 m tall who faces +z (population/figures.rs), in the mesh of the
/// figure: one thing to draw instead of two.
pub fn umbrella_over(m: &mut Mesh, cloth: [f32; 3]) {
    let first = m.vertices.len();
    open_umbrella(m, 0, false, Vec3::from(cloth));
    for v in &mut m.vertices[first..] {
        v.pos = (Vec3::from(v.pos) + Vec3::new(-0.10, 1.22, 0.14)).to_array();
    }
}

/// `cloth`: its colour, over which that of its owner goes.
fn open_umbrella(m: &mut Mesh, kind: usize, fine: bool, cloth: Vec3) {
    let top = super::SHAFT;
    // cloth pulled tight over the ribs: down along a rib like a bow, flat between two of them, the edge drawn in
    let (rows, cols) = if fine { (7, 4) } else { (3, 1) };
    let point = |rib: f32, t: f32, sink: f32| {
        let u = (rib.fract() * 2.0 - 1.0).abs();
        let between = 1.0 - u * u;
        let a = t * 1.12;
        let r = SPAN * a.sin() / 1.12f32.sin();
        let y = top - DEEP * (1.0 - a.cos()) / (1.0 - 1.12f32.cos());
        // (a chord instead of an arc, and a little more by the pull of the cloth)
        let flat = 1.0 - between * (1.0 - (PI / RIBS as f32).cos()) * (0.8 + 0.5 * t * t);
        let (s, c) = (rib / RIBS as f32 * TAU).sin_cos();
        Vec3::new(c * r * flat, y - sink - between * 0.010 * (t * PI).sin() + between * 0.014 * t.powi(4), s * r * flat)
    };
    for p in 0..RIBS {
        let shade = if kind == 5 && p % 2 == 1 { 0.32 } else { 0.95 };
        for under in [false, true] {
            let sink = if under { 0.0025 } else { 0.0 };
            // (light comes through thin cloth: the inside is not black)
            let l = Look(cloth * shade * if under { 0.8 } else { 1.0 }, M_VEH, if under { 200 } else { 105 }, 1.0);
            let first = m.vertices.len() as u32;
            for i in 0..=rows {
                for j in 0..=cols {
                    let t = i as f32 / rows as f32;
                    let rib = p as f32 + (j as f32 / cols as f32).clamp(0.0005, 0.9995);
                    let d = 0.004;
                    let q = point(rib, t.max(0.001), sink);
                    let along = point(rib, t.max(0.001) + d, sink) - q;
                    let inside = p as f32 + (rib.fract()).clamp(0.02, 0.98);
                    let round = point(inside + 0.01, t.max(0.02), sink) - point(inside - 0.01, t.max(0.02), sink);
                    let n = round.cross(along).normalize_or(Vec3::Y);
                    let n = if n.y < 0.0 { -n } else { n };
                    vert(m, q, if under { -n } else { n }, l, if under { 0.75 } else { 1.0 });
                }
            }
            let w = cols as u32 + 1;
            for i in 0..rows as u32 {
                for j in 0..cols as u32 {
                    let a = first + i * w + j;
                    let q = [a, a + 1, a + w + 1, a, a + w + 1, a + w];
                    m.indices.extend(if under { [q[0], q[2], q[1], q[3], q[5], q[4]] } else { q });
                }
            }
        }
    }
    let shaft = metal([0.5, 0.5, 0.5], 0.35);
    let grip = matt([0.10, 0.09, 0.085], 0.5);
    let v = Vec3::new;
    if !fine {
        bar(m, &[v(0.0, -0.12, 0.0), v(0.0, top + 0.03, 0.0)], 0.008, 3, grip);
        return;
    }
    bar(m, &[v(0.0, 0.04, 0.0), v(0.0, top, 0.0)], 0.0055, 6, shaft);
    bar(m, &[v(0.0, top - 0.004, 0.0), v(0.0, top + 0.012, 0.0), v(0.0, top + 0.055, 0.0)], 0.0045, 5, shaft);
    let runner = top - 0.27;
    bar(m, &[v(0.0, runner - 0.03, 0.0), v(0.0, runner + 0.02, 0.0)], 0.011, 6, grip);
    for p in 0..RIBS {
        let rib: Vec<Vec3> = [0.02, 0.35, 0.7, 1.0].iter().map(|t| point(p as f32, *t, 0.006)).collect();
        bar(m, &rib, 0.0017, 3, shaft);
        bar(m, &[v(0.0, runner, 0.0), rib[1].lerp(rib[2], 0.3)], 0.0017, 3, shaft);
        let tip = point(p as f32, 1.0, 0.004);
        bar(m, &[tip, tip + (tip - rib[2]).normalize() * 0.013], 0.0028, 4, grip);
    }
    if kind == 3 || kind == 4 {
        // a crook of wood or horn
        let r = 0.035;
        let mut path = vec![v(0.0, 0.07, 0.0), v(0.0, 0.0, 0.0), v(0.0, -0.085, 0.0)];
        path.extend((1..=7).map(|i| {
            let a = i as f32 / 7.0 * 3.4;
            v(0.0, -0.085 - r * a.sin(), r * (1.0 - a.cos()))
        }));
        bar(m, &path, 0.0105, 7, if kind == 3 { grip } else { matt([0.8, 0.42, 0.2], 0.35) });
    } else {
        for (a, b, r) in [(-0.075, 0.055, 0.0135), (-0.088, -0.074, 0.0155)] {
            bar(m, &[v(0.0, a, 0.0), v(0.0, (a + b) * 0.5, 0.0), v(0.0, b, 0.0)], r, 8, grip);
        }
    }
}

/// A phone lying in the hand: +z its screen, +y its top. `lit`: it shows something (at the ear the glass is dark).
fn phone(kind: usize, lit: bool) -> Mesh {
    let mut m = Mesh::default();
    let case = [[0.018, 0.018, 0.02], [0.018, 0.018, 0.02], [0.55, 0.55, 0.56], [0.17, 0.05, 0.065]][kind % 4];
    let l = matt(case, 0.4);
    let (w, h, t) = (0.0375, 0.0775, 0.0042);
    // (a flat slab with round corners: its outline is a ring in x and y)
    let outline = |inset: f32| -> Vec<Vec2> {
        let r = 0.009;
        (0..4)
            .flat_map(|q| {
                let c = Vec2::new([1.0, -1.0, -1.0, 1.0][q] * (w - r), [1.0, 1.0, -1.0, -1.0][q] * (h - r));
                (0..3).map(move |i| c + Vec2::from_angle((q as f32 + i as f32 * 0.5) * PI * 0.5) * (r - inset))
            })
            .collect()
    };
    let o = outline(0.0);
    let n = o.len();
    for k in 0..n {
        let (a, b) = (o[k], o[(k + 1) % n]);
        quad(&mut m, [a.extend(-t), b.extend(-t), b.extend(t), a.extend(t)], l, 1.0);
    }
    let mut face = |z: f32, front: bool, l: Look, o: &[Vec2]| {
        let f: Vec<u32> = o.iter().map(|p| vert(&mut m, p.extend(z), Vec3::Z * if front { 1.0 } else { -1.0 }, l, 1.0)).collect();
        for k in 1..f.len() - 1 {
            m.indices.extend(if front { [f[0], f[k], f[k + 1]] } else { [f[0], f[k + 1], f[k]] });
        }
    };
    face(-t, false, l, &o);
    face(t, true, matt([0.012, 0.012, 0.014], 0.08), &o);
    // the cameras behind: a raised plate in the corner with two or three lenses and the lamp (a bare slab of one
    // colour was a bar of soap)
    let plate = matt(case.map(|c: f32| c * 0.55 + 0.01), 0.18);
    let (cx, cy, half) = (-(w - 0.0165), h - 0.0165, 0.0125);
    let round = |x: f32, y: f32, r: f32, n: usize| -> Vec<Vec2> { (0..n).map(|i| Vec2::new(x, y) + Vec2::from_angle((i as f32 + 0.5) * 2.0 * PI / n as f32) * r).collect() };
    let mut raised = |o: &[Vec2], from: f32, to: f32, l: Look, top: Look| {
        for k in 0..o.len() {
            let (a, b) = (o[k], o[(k + 1) % o.len()]);
            quad(&mut m, [a.extend(-to), b.extend(-to), b.extend(-from), a.extend(-from)], l, 1.0);
        }
        let f: Vec<u32> = o.iter().map(|p| vert(&mut m, p.extend(-to), -Vec3::Z, top, 1.0)).collect();
        for k in 1..f.len() - 1 {
            m.indices.extend([f[0], f[k + 1], f[k]]);
        }
    };
    let square: Vec<Vec2> = (0..4).flat_map(|q| {
        let c = Vec2::new(cx + [1.0, -1.0, -1.0, 1.0][q] * (half - 0.004), cy + [1.0, 1.0, -1.0, -1.0][q] * (half - 0.004));
        [0.0, 0.5, 1.0].map(|i| c + Vec2::from_angle((q as f32 + i) * PI * 0.5) * 0.004)
    }).collect();
    raised(&square, t, t + 0.0012, plate, plate);
    let (rim, glass) = (metal([0.45, 0.45, 0.46], 0.3), matt([0.006, 0.007, 0.012], 0.05));
    for (x, y) in [(-0.0055, 0.0055), (-0.0055, -0.0055), (0.0055, 0.0)].into_iter().take(2 + kind % 2) {
        raised(&round(cx + x, cy + y, 0.0046, 10), t + 0.0012, t + 0.0022, rim, rim);
        raised(&round(cx + x, cy + y, 0.0037, 10), t + 0.0022, t + 0.0023, glass, glass);
    }
    raised(&round(cx + 0.0055, cy + 0.0085, 0.0015, 6), t + 0.0012, t + 0.0013, rim, matt([0.85, 0.82, 0.70], 0.3));
    if !lit {
        return m;
    }
    // what is on: a page with a heading, a picture and lines, or messages
    let lit = |c: [f32; 3]| Look(Vec3::from(c), M_GLOW, 3, 0.0);
    let (x, y, z) = (w - 0.003, h - 0.004, t + 0.0004);
    let mut row = |a: f32, b: f32, x0: f32, x1: f32, c: [f32; 3]| {
        let (a, b) = (y - a * 2.0 * y, y - b * 2.0 * y);
        quad(&mut m, [Vec3::new(x0 * x, b, z), Vec3::new(x1 * x, b, z), Vec3::new(x1 * x, a, z), Vec3::new(x0 * x, a, z)], lit(c), 1.0);
    };
    let page = [0.80, 0.84, 0.90];
    if kind.is_multiple_of(2) {
        for (a, b, c) in [(0.0, 0.09, [0.12, 0.30, 0.70]), (0.09, 0.13, page), (0.13, 0.46, [0.45, 0.35, 0.28]), (0.46, 0.52, page), (0.52, 0.55, [0.30, 0.32, 0.36]), (0.55, 0.60, page), (0.60, 0.63, [0.30, 0.32, 0.36]), (0.63, 1.0, page)] {
            row(a, b, -1.0, 1.0, c);
        }
    } else {
        for i in 0..7 {
            let (a, b) = (i as f32 / 7.0, (i + 1) as f32 / 7.0);
            let mine = i % 3 == 1;
            let (l, r) = if mine { (-0.2, 0.88) } else { (-0.88, 0.35) };
            let c = if mine { [0.15, 0.50, 0.32] } else { [0.42, 0.44, 0.48] };
            let (a1, b1) = (a + 0.02, b - 0.02);
            row(a, a1, -1.0, 1.0, page);
            row(b1, b, -1.0, 1.0, page);
            row(a1, b1, -1.0, l, page);
            row(a1, b1, l, r, c);
            row(a1, b1, r, 1.0, page);
        }
    }
    m
}

/// Coffee to take away.
fn cup(kind: usize) -> Mesh {
    let mut m = Mesh::default();
    let paper = if kind == 0 { matt([0.86, 0.85, 0.82], 0.7) } else { matt([0.42, 0.27, 0.16], 0.8) };
    let sleeve = if kind == 0 { matt([0.33, 0.20, 0.11], 0.9) } else { paper };
    let lid = if kind == 0 { matt([0.88, 0.88, 0.88], 0.35) } else { matt([0.02, 0.02, 0.02], 0.35) };
    let r = |y: f32| 0.0295 + (y + 0.055) / 0.11 * 0.0115;
    let c = |y: f32, more: f32| ring(y, r(y) + more, r(y) + more, 0.0);
    loft(&mut m, &[c(-0.055, 0.0), c(-0.03, 0.0)], 12, [true, false], &|_, _| paper);
    loft(&mut m, &[c(-0.03, 0.0015), c(0.026, 0.0015)], 12, [false, true], &|_, _| sleeve);
    loft(&mut m, &[c(0.026, 0.0), c(0.052, 0.0)], 12, [false, false], &|_, _| paper);
    loft(&mut m, &[c(0.050, 0.002), c(0.056, 0.0025), c(0.058, -0.002), c(0.066, -0.004)], 12, [false, true], &|_, _| lid);
    m
}

/// Bags from the shops: paper with cord handles and the shop's mark (0, 1), or thin plastic with something in it (2).
fn shopping_bag(kind: usize) -> Mesh {
    let mut m = Mesh::default();
    if kind == 2 {
        // (thin plastic with a shop's band printed round it: plain, it looked like a pouch of nothing in particular)
        let (white, print) = (matt([0.74, 0.74, 0.72], 0.4), dyed(0.9, 0.4));
        let h = -0.185;
        const ROUND: usize = 52;
        // (round where the things in it press, drawn together under the handles: how far down, half its depth and its width)
        let keys = [(0.0f32, 0.018f32, 0.120f32), (0.12, 0.034, 0.118), (0.32, 0.062, 0.130), (0.62, 0.082, 0.142), (0.84, 0.078, 0.134), (0.95, 0.060, 0.112), (1.0, 0.030, 0.070)];
        let shape = |t: f32| {
            let i = keys.windows(2).position(|k| t <= k[1].0).unwrap_or(keys.len() - 2);
            let (a, b) = (keys[i], keys[i + 1]);
            let k = (t - a.0) / (b.0 - a.0);
            (a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k)
        };
        const DOWN: usize = 22;
        // (the band's edges are sharp: each is two levels in one place)
        let mut ts: Vec<(f32, bool)> = (0..=DOWN).map(|i| i as f32 / DOWN as f32).map(|t| (t, t > BAND[0] && t < BAND[1])).collect();
        const BAND: [f32; 2] = [0.40, 0.62];
        ts.extend([(BAND[0], false), (BAND[0] + 0.004, true), (BAND[1] - 0.004, true), (BAND[1], false)]);
        ts.sort_by(|a, b| b.0.total_cmp(&a.0));
        let rs: Vec<Ring> = ts.iter().map(|&(t, _)| ring(h - 0.27 * t, shape(t).0, shape(t).1, 0.22)).collect();
        let from = m.vertices.len();
        loft(&mut m, &rs, ROUND, [true, true], &|i, _| if ts[i].1 { print } else { white });
        // creases run down from the two handles and die away where the bag is full; a tin's edge and a box's corner press out
        let dent = |p: Vec3| {
            let (t, a) = ((h - p.y) / 0.27, p.z.atan2(p.x * 1.7));
            let pull = (a * 9.0 + 2.2 * (t * 5.0 + a).sin()).sin().abs() - 0.6;
            let goods = (a * 2.0 + 1.0).sin() * (t * 9.0 + 0.6).sin();
            0.0085 * pull * (1.0 - t).powi(2) * (t * 9.0).min(1.0) + 0.0050 * goods * (t * 3.0).min(1.0) * ((1.0 - t) * 6.0).clamp(0.0, 1.0) + (0.0022 * (a * 13.0 + t * 21.0).sin() + 0.0014 * (0.6 - (a * 8.0 - t * 17.0 + 1.3 * (t * 11.0).sin()).sin().abs())) * (t * 6.0).min(1.0) * ((1.0 - t) * 6.0).clamp(0.0, 1.0)
        };
        press(&mut m, from, ROUND, ts.len(), &dent);
        for z in [-1.0f32, 1.0] {
            let path: Vec<(Vec3, Vec3)> = (0..=5).map(|i| i as f32 / 5.0).map(|t| (Vec3::new(0.0, h * (1.0 - t) - 0.004, z * (0.085 * (1.0 - t).powf(0.7) + 0.012)), Vec3::new(0.0, 0.35, z).normalize())).collect();
            band(&mut m, &path, 0.045, 0.004, white);
        }
        return m;
    }
    let (w, d, h) = if kind == 0 { (0.165, 0.058, 0.38) } else { (0.125, 0.05, 0.30) };
    let top = -0.115;
    let paper = dyed(FULL, 0.75);
    let mark = dyed(0.35, 0.6);
    let v = Vec3::new;
    // the two broad sides, with a mark in the middle; the narrow ones are folded in
    for s in [-1.0f32, 1.0] {
        let xs = [-w, -w * 0.42, w * 0.42, w];
        let ys = [top - h, top - h * 0.64, top - h * 0.36, top];
        for i in 0..3 {
            for j in 0..3 {
                let (z0, z1) = if s > 0.0 { (xs[i + 1], xs[i]) } else { (xs[i], xs[i + 1]) };
                let l = if i == 1 && j == 1 { mark } else { paper };
                quad(&mut m, [v(s * d, ys[j], z0), v(s * d, ys[j], z1), v(s * d, ys[j + 1], z1), v(s * d, ys[j + 1], z0)], l, 1.0);
                // (its inside, seen over the edge)
                if j == 2 {
                    quad(&mut m, [v(s * (d - 0.002), ys[j], z1), v(s * (d - 0.002), ys[j], z0), v(s * (d - 0.002), ys[j + 1], z0), v(s * (d - 0.002), ys[j + 1], z1)], paper, 0.45);
                }
            }
        }
        let fold = w - 0.022;
        let z = s * w;
        let zf = s * fold;
        for (x0, x1, zz0, zz1) in [(-d, 0.0, z, zf), (0.0, d, zf, z)] {
            let c = [v(x0, top - h, z), v(x1, top - h, z), v(x1, top, zz1), v(x0, top, zz0)];
            quad(&mut m, if s > 0.0 { c } else { [c[1], c[0], c[3], c[2]] }, dyed(0.86, 0.75), 0.9);
        }
        bar(&mut m, &arch(s * d, top, 0.055, 0.118, 8), 0.0028, 4, dyed(0.6, 0.8));
    }
    // tissue on top of what is in it, and the bottom
    quad(&mut m, [v(-d, top - 0.05, -w), v(-d, top - 0.05, w), v(d, top - 0.035, w), v(d, top - 0.035, -w)], matt([0.7; 3], 0.9), 0.5);
    quad(&mut m, [v(-d, top - h, -w), v(d, top - h, -w), v(d, top - h, w), v(-d, top - h, w)], paper, 0.8);
    m
}

fn briefcase() -> Mesh {
    let mut m = Mesh::default();
    let hide = dyed(FULL, 0.42);
    let (w, d, top, h) = (0.205, 0.045, -0.045, 0.285);
    let l = |_: usize, _: Vec3| hide;
    loft(&mut m, &[ring(top - h, d - 0.01, w - 0.01, 0.9), ring(top - h + 0.012, d, w, 0.9), ring(top - 0.012, d, w, 0.9), ring(top, d - 0.01, w - 0.01, 0.9)], 24, [true, true], &l);
    // the flap over the front, two locks, the handle
    for s in [-1.0f32, 1.0] {
        let y = top - 0.10;
        let c = [Vec3::new(s * (d + 0.003), y, -s * -(w - 0.012)), Vec3::new(s * (d + 0.003), y, -s * (w - 0.012)), Vec3::new(s * (d + 0.003), top - 0.006, -s * (w - 0.012)), Vec3::new(s * (d + 0.003), top - 0.006, -s * -(w - 0.012))];
        quad(&mut m, c, dyed(0.82, 0.42), 1.0);
        for z in [-0.12, 0.12] {
            bar(&mut m, &[Vec3::new(s * (d + 0.004), y + 0.004, z), Vec3::new(s * (d + 0.004), y - 0.03, z)], 0.007, 4, STEEL);
        }
    }
    bar(&mut m, &arch(0.0, top, 0.062, 0.050, 8), 0.0085, 6, hide);
    m
}

/// Woven of withies, each row in front of one stake and behind the next, with a few loaves in it.
fn basket() -> Mesh {
    const ROWS: usize = 12;
    const TURN: usize = 24;
    let mut m = Mesh::default();
    let top = -0.20f32;
    let (low, wide) = (top - 0.17, |t: f32| Vec2::new(0.085 + 0.030 * t.sqrt(), 0.12 + 0.045 * t.sqrt()));
    let round = |t: f32, k: usize, out: f32| {
        let (s, c) = (k as f32 / TURN as f32 * TAU).sin_cos();
        let w = wide(t) + Vec2::splat(out);
        Vec3::new(w.x * c, low + 0.17 * t, w.y * s)
    };
    // (what is seen between the withies, and the bottom)
    let inner: Vec<Ring> = [0.0f32, 0.3, 0.97].map(|t| ring(low + 0.17 * t, wide(t).x - 0.004, wide(t).y - 0.004, 0.0)).to_vec();
    loft(&mut m, &inner, 14, [true, false], &|_, _| dyed(0.22, 0.9));
    for j in 0..ROWS {
        let t = (j as f32 + 0.5) / ROWS as f32;
        // (no two withies dried to the same brown)
        let tone = 0.62 + 0.36 * ((j * 7 + 3) % 11) as f32 / 10.0;
        let path: Vec<Vec3> = (0..=TURN).map(|k| round(t, k, if (k + j) % 2 == 0 { 0.0045 } else { -0.0035 })).collect();
        bar(&mut m, &path, 0.0078, 4, dyed(tone, 0.8));
    }
    bar(&mut m, &(0..=TURN).map(|k| round(1.0, k, 0.002)).collect::<Vec<_>>(), 0.0095, 5, dyed(0.85, 0.8));
    // the loaves: round, flat underneath, browner on top
    for (x, z, r, up) in [(0.018f32, -0.075f32, 0.068f32, 0.004f32), (-0.020, 0.010, 0.072, 0.018), (0.022, 0.085, 0.064, 0.006)] {
        let y = top - 0.035 + up;
        let rs: Vec<Ring> = (0..6)
            .map(|i| {
                let a = i as f32 / 5.0 * PI * 0.5;
                Ring { off: Vec2::new(x, z), ..ring(y + 0.050 * a.sin(), r * a.cos().max(0.05), r * 0.92 * a.cos().max(0.05), 0.0) }
            })
            .collect();
        loft(&mut m, &rs, 12, [false, true], &|i, p| {
            let burnt = i as f32 / 5.0;
            let dust = 0.10 * ((p.x * 90.0).sin() * (p.z * 110.0).sin()).abs();
            matt([0.52 - 0.22 * burnt + dust, 0.30 - 0.16 * burnt + dust, 0.13 - 0.085 * burnt + dust * 0.7], 0.82)
        });
    }
    bar(&mut m, &arch(0.0, top - 0.02, 0.163, 0.225, 12), 0.0085, 6, dyed(0.8, 0.8));
    m
}

/// A bag of leather, narrower at the top: half its sizes at the bottom, its height, below `top`.
fn hide_bag(m: &mut Mesh, w: f32, d: f32, h: f32, top: f32, at: Vec3) {
    let hide = dyed(FULL, 0.45);
    let seam = dyed(DARK, 0.5);
    let mut rs = vec![
        ring(top - h, d * 0.75, w * 0.92, 0.6),
        ring(top - h + 0.014, d, w, 0.6),
        ring(top - h * 0.94 + 0.02, d, w, 0.6),
        ring(top - h * 0.5, d * 0.92, w * 0.97, 0.5),
        ring(top - 0.024, d * 0.45, w * 0.90, 0.4),
        ring(top - 0.020, d * 0.45, w * 0.90, 0.4),
        ring(top, d * 0.28, w * 0.86, 0.4),
    ];
    for r in rs.iter_mut() {
        r.y += at.y;
        r.off = Vec2::new(at.x, at.z);
    }
    loft(m, &rs, 22, [true, true], &|i, _| if i == 0 || i == 5 { seam } else { hide });
}

/// Hangs in the crook of the arm.
fn handbag() -> Mesh {
    let mut m = Mesh::default();
    hide_bag(&mut m, 0.145, 0.062, 0.205, -0.135, Vec3::ZERO);
    for s in [-1.0f32, 1.0] {
        let mut a = arch(s * 0.030, -0.165, 0.070, 0.172, 10);
        // (round the forearm, not together over it)
        a.iter_mut().for_each(|p| p.x = s * 0.020);
        bar(&mut m, &a, 0.0055, 5, dyed(DARK, 0.45));
        for z in [-0.070, 0.070] {
            bar(&mut m, &[Vec3::new(s * 0.026, -0.185, z), Vec3::new(s * 0.022, -0.155, z)], 0.0075, 5, STEEL);
        }
    }
    bar(&mut m, &[Vec3::new(-0.024, -0.150, 0.0), Vec3::new(0.024, -0.150, 0.0)], 0.007, 6, STEEL);
    m
}

fn parcel() -> Mesh {
    let mut m = Mesh::default();
    let card = matt([0.42, 0.28, 0.16], 0.85);
    let tape = matt([0.50, 0.38, 0.22], 0.35);
    let (w, h, d) = (0.165, 0.10, 0.125);
    let v = Vec3::new;
    let c = |x: f32, y: f32, z: f32| v(x * w, y * h, z * d);
    for (f, l) in [
        ([c(-1., -1., 1.), c(1., -1., 1.), c(1., 1., 1.), c(-1., 1., 1.)], card),
        ([c(1., -1., -1.), c(-1., -1., -1.), c(-1., 1., -1.), c(1., 1., -1.)], card),
        ([c(1., -1., 1.), c(1., -1., -1.), c(1., 1., -1.), c(1., 1., 1.)], card),
        ([c(-1., -1., -1.), c(-1., -1., 1.), c(-1., 1., 1.), c(-1., 1., -1.)], card),
        ([c(-1., 1., 1.), c(1., 1., 1.), c(1., 1., -1.), c(-1., 1., -1.)], card),
        ([c(-1., -1., -1.), c(1., -1., -1.), c(1., -1., 1.), c(-1., -1., 1.)], card),
        ([c(-1.004, 1.01, 0.2), c(1.004, 1.01, 0.2), c(1.004, 1.01, -0.2), c(-1.004, 1.01, -0.2)], tape),
        ([c(1.006, 0.5, 0.2), c(1.006, 0.5, -0.2), c(1.006, 1.01, -0.2), c(1.006, 1.01, 0.2)], tape),
        ([c(-1.006, 0.5, -0.2), c(-1.006, 0.5, 0.2), c(-1.006, 1.01, 0.2), c(-1.006, 1.01, -0.2)], tape),
        // the label
        ([c(0.1, 1.012, 0.85), c(0.8, 1.012, 0.85), c(0.8, 1.012, 0.35), c(0.1, 1.012, 0.35)], matt([0.85; 3], 0.6)),
    ] {
        quad(&mut m, f, l, 1.0);
    }
    m
}

/// Points over the clothes in the plane x = `x`: from the angle `from` to `to` round the chest (0 the front, a quarter
/// turn the shoulder), with the way out of the cloth.
fn over_shoulder(r: &Rig, x: f32, mid: Vec3, from: f32, to: f32, n: usize) -> Vec<(Vec3, Vec3)> {
    let a: Vec<f32> = (0..=n).map(|i| from + (to - from) * i as f32 / n as f32).collect();
    let far = r.outline(0, x, mid, &a);
    // (a strap lies on the high places and spans the folds between them)
    let most = far.iter().copied().fold(0.0, f32::max);
    let far: Vec<f32> = (0..far.len()).map(|i| {
        let near = [i.saturating_sub(1), i, (i + 1).min(n)].map(|k| far[k]);
        let m = near.iter().copied().fold(0.0, f32::max);
        if m < 0.03 { most * 0.7 } else { near.iter().sum::<f32>() / 6.0 + m * 0.5 }
    }).collect();
    let at: Vec<Vec3> = a.iter().zip(&far).map(|(a, f)| Vec3::new(x, mid.y + a.sin() * (f + 0.004), mid.z + a.cos() * (f + 0.004))).collect();
    (0..at.len())
        .map(|i| {
            let along = at[(i + 1).min(n)] - at[i.saturating_sub(1)];
            let out = Vec3::X.cross(along).normalize_or(Vec3::Y);
            (at[i], if out.dot(at[i] - Vec3::new(x, mid.y, mid.z)) < 0.0 { -out } else { out })
        })
        .collect()
}

/// Lift a strap `wide` across onto the clothes wherever they stand out above it. Its line was taken in one plane and then
/// evened out, but the few large facets of somebody some metres off bulge beside that line and between its points: the strap
/// went under the back of a jacket right above the sack, and what was left of it stood there like two ears.
fn lifted(r: &Rig, path: &mut [(Vec3, Vec3)], wide: f32) {
    let last = path.len() - 1;
    let (lo, hi) = path.iter().fold((Vec3::MAX, Vec3::MIN), |b, p| (b.0.min(p.0), b.1.max(p.0)));
    let cloth = r.near(lo - 0.08, hi + 0.08);
    const ACROSS: [f32; 5] = [-1.0, -0.5, 0.0, 0.5, 1.0];
    let need: Vec<[f32; 5]> = (0..=last)
        .map(|i| {
            let (p, n) = path[i];
            let (before, after) = (path[i.saturating_sub(1)].0, path[(i + 1).min(last)].0);
            let side = (after - before).cross(n).normalize_or(Vec3::X) * wide * 0.5;
            let from = [p.lerp(before, 0.5), p, p.lerp(after, 0.5)];
            let round = wide.max((after - before).length()) * 0.5 + 0.055;
            let cloth: Vec<[Vec3; 3]> = cloth.iter().filter(|t| t[0].min(t[1]).min(t[2]).cmple(p + round).all() && t[0].max(t[1]).max(t[2]).cmpge(p - round).all()).copied().collect();
            ACROSS.map(|x| from.iter().map(|q| Rig::over(&cloth, *q + side * x, n, 0.05)).fold(0.0, f32::max))
        })
        .collect();
    // (it lies on the slope from the shoulder up to the neck: level across, one edge was in the cloth and the other in the air)
    let mut slope: Vec<f32> = need.iter().map(|d| ((d[4] - d[0]) / wide).clamp(-0.8, 0.8)).collect();
    for _ in 0..2 {
        let q = slope.clone();
        (1..last).for_each(|i| slope[i] = (q[i - 1] + 2.0 * q[i] + q[i + 1]) / 4.0);
    }
    let need: Vec<f32> = need.iter().zip(&slope).map(|(d, s)| d.iter().zip(ACROSS).filter(|(d, _)| **d > 0.0).map(|(d, x)| d - s * x * wide * 0.5).fold(0.0, f32::max)).collect();
    // (it spans from one high place to the next)
    let was = path.to_vec();
    for i in 1..=last {
        let near = need[i - 1].max(need[(i + 1).min(last)]);
        let (p, n) = was[i];
        let side = (was[(i + 1).min(last)].0 - was[i - 1].0).cross(n).normalize_or(Vec3::X);
        path[i] = (p + n * need[i].max(near * 0.7), (n - side * slope[i]).normalize_or(n));
    }
}

/// A backpack on this body: the sack on its back, a pocket, and straps over the shoulders that come back under the arms.
fn backpack(r: &Rig) -> Mesh {
    let mut m = Mesh::default();
    let k = r.k;
    let s = r.shoulder();
    let cloth = dyed(FULL, 0.72);
    let trim = dyed(DARK, 0.65);
    let (h, w, d) = (0.45 * k, 0.148 * k, 0.078 * k);
    let top = s.y + 0.015 * k;
    let mid_z = r.back - d - 0.002;
    let rs: Vec<Ring> = [(0.0, 0.80, 0.72), (0.03, 0.97, 0.95), (0.2, 1.0, 1.06), (0.5, 1.0, 1.0), (0.78, 0.97, 0.86), (0.92, 0.84, 0.66), (0.985, 0.60, 0.42), (1.0, 0.40, 0.25)]
        .iter()
        .map(|(y, x, z)| Ring { y: top - h + h * y, half: Vec2::new(w * x, d * z), square: 0.45, off: Vec2::new(0.0, mid_z + (1.0 - z) * d * 0.9) })
        .collect();
    const SIDES: usize = 22;
    loft(&mut m, &rs, SIDES, [true, true], &|i, _| if i == 0 { trim } else { cloth });
    // the pocket on it
    let sack = rs;
    let rs: Vec<Ring> = [(0.05, 0.60, 0.5), (0.08, 0.76, 0.95), (0.25, 0.78, 1.0), (0.42, 0.74, 0.9), (0.47, 0.60, 0.5)]
        .iter()
        .map(|(y, x, z)| Ring { y: top - h + h * y, half: Vec2::new(w * x, 0.030 * k * z), square: 0.4, off: Vec2::new(0.0, mid_z - d * 1.0) })
        .collect();
    loft(&mut m, &rs, 16, [true, true], &|i, _| if i >= 3 { trim } else { cloth });
    // zips: over the top and along the pocket
    let zip = matt([0.05; 3], 0.5);
    // (on the sack itself: up one side, over its top and down the other)
    let shell: Vec<Vec3> = sack.iter().filter(|r| r.y > top - h * 0.52).map(|r| Vec3::new(r.half.x, r.y, r.off.y - r.half.y * 0.35)).collect();
    let mut arc = shell.clone();
    arc.extend(shell.iter().rev().map(|p| Vec3::new(-p.x, p.y, p.z)));
    let arc: Vec<Vec3> = eased(arc.windows(2).flat_map(|w| [0.0, 0.33, 0.67].map(|t| (w[0].lerp(w[1], t), Vec3::Y))).collect(), 1).into_iter().map(|p| p.0).collect();
    bar(&mut m, &arc, 0.0045 * k, 4, zip);
    bar(&mut m, &arch(0.0, top - 0.012 * k, 0.03 * k, 0.045 * k, 6).iter().map(|p| Vec3::new(p.z, p.y, r.back - 0.03 * k)).collect::<Vec<_>>(), 0.006 * k, 5, trim);
    // the seams where its back panel is sewn to its sides, corded; and the pocket's own zip, under a flap of cloth
    for sg in [-1.0f32, 1.0] {
        let seam: Vec<Vec3> = sack[1..].iter().map(|r| Vec3::new(sg * r.half.x * 0.86, r.y, r.off.y - r.half.y * 0.90)).collect();
        bar(&mut m, &seam, 0.0032 * k, 4, trim);
        // (a strap across each side pulls it together)
        let y = top - h * 0.36;
        // (from corner to corner of the sack's own side, so that it lies on the cloth all the way, and in under the cord)
        let (lo, hi) = sack.windows(2).map(|w| (w[0], w[1])).find(|w| w.1.y > y).unwrap_or((sack[3], sack[4]));
        let level = |y: f32| {
            let t = (y - lo.y) / (hi.y - lo.y).max(1e-4);
            move |j: i32| {
                let k = (j + SIDES as i32) as usize % SIDES;
                let p = lo.at(k, SIDES).lerp(hi.at(k, SIDES), t);
                Vec3::new(sg * p.x, p.y, p.z)
            }
        };
        let (at, above) = (level(y), level(y + 0.01));
        let out = |j: i32| {
            let n = (at(j + 1) - at(j - 1)).cross(above(j) - at(j)).normalize_or(Vec3::X * sg);
            if n.x * sg < 0.0 { -n } else { n }
        };
        let mut side: Vec<(Vec3, Vec3)> = (-3..=3).rev().map(|j| (at(j) + out(j) * 0.0004, out(j))).collect();
        side.push((at(-3).lerp(at(-4), 0.45) + out(-3) * 0.0004, (out(-3) + out(-4)).normalize()));
        let web = matt([0.045; 3], 0.8);
        band(&mut m, &side, 0.018 * k, 0.0024, web);
        // (sewn down before the cord with a box of thread, and a clip in the middle to draw it tight)
        let (p, n) = side[side.len() - 2];
        let along = (side[side.len() - 1].0 - p).normalize_or(-Vec3::Z);
        for e in [0.000f32, 0.007] {
            band(&mut m, &[(p + along * e * k, n), (p + along * (e + 0.0018) * k, n)], 0.0165 * k, 0.0030, trim);
        }
        let (p, n) = side[3];
        let along = (side[4].0 - side[2].0).normalize_or(-Vec3::Z);
        let hard = matt([0.02; 3], 0.35);
        band(&mut m, &[(p - along * 0.017 * k, n), (p + along * 0.017 * k, n)], 0.023 * k, 0.0052, hard);
        band(&mut m, &[(p - along * 0.021 * k, n), (p + along * 0.021 * k, n)], 0.013 * k, 0.0060, hard);
    }
    let lip = &rs[3];
    let row = |y: f32, out: f32| -> Vec<Vec3> { (-6..=6).map(|i| i as f32 / 6.0).map(|t| Vec3::new(lip.half.x * 0.97 * t, y - 0.010 * k * t.powi(4), lip.off.y - lip.half.y * (1.0 - 0.55 * t.powi(6)) - out)).collect() };
    bar(&mut m, &row(lip.y + 0.002 * k, 0.0005), 0.0036 * k, 4, zip);
    // its slider, with a cord to pull it by
    let pull = row(lip.y + 0.002 * k, 0.004 * k)[9];
    bar(&mut m, &[pull, pull - Vec3::Y * 0.012 * k], 0.0042 * k, 4, zip);
    bar(&mut m, &[pull - Vec3::Y * 0.010 * k, pull - Vec3::new(0.0, 0.040 * k, 0.003 * k)], 0.0020 * k, 4, matt([0.045; 3], 0.8));
    // a patch of leather to clip a lamp to
    let y = top - h * 0.30;
    let over = |x: f32, y: f32| Vec3::new(x * k, y, mid_z - d * 1.02);
    let patch = 0.021 * k;
    quad(&mut m, [over(0.021, y - patch), over(-0.021, y - patch), over(-0.021, y + patch), over(0.021, y + patch)], matt([0.05; 3], 0.75), 1.0);
    for x in [-0.008f32, 0.008] {
        quad(&mut m, [over(x + 0.002, y - patch * 0.6), over(x - 0.002, y - patch * 0.6), over(x - 0.002, y + patch * 0.6), over(x + 0.002, y + patch * 0.6)].map(|p| p - Vec3::Z * 0.0006), matt([0.005; 3], 0.9), 1.0);
    }
    let mid = Vec3::new(0.0, s.y - 0.12 * k, (r.back + r.front) * 0.5);
    for sg in [-1.0f32, 1.0] {
        let x = sg * s.x.abs() * STRAP_X;
        let mut path = over_shoulder(r, x, mid, 2.55, -0.30, 18);
        // down the chest, and in a bow round the side to the foot of the sack
        let y = path.last().unwrap().0.y - 0.10 * k;
        let from = Vec3::new(0.0, y, mid.z);
        let start = (x / (r.front - mid.z).max(0.05)).atan();
        let turn: Vec<f32> = (0..=8).map(|i| start + (sg * 2.45 - start) * i as f32 / 8.0).collect();
        let far = r.outline(1, y, from, &turn);
        let most = far.iter().copied().fold(0.0, f32::max).max(0.1);
        for (i, (a, f)) in turn.iter().zip(&far).enumerate() {
            let out = Vec3::new(a.sin(), 0.0, a.cos());
            let drop = i as f32 / 8.0 * 0.12 * k;
            path.push((from + out * (if *f < 0.05 { most } else { *f } + 0.010) - Vec3::Y * drop, out));
        }
        // (padded on the shoulder, a web below)
        let path = eased(path, 3);
        let web = matt([0.045; 3], 0.8);
        let thick = 0.010 * k;
        // (one pad from the sack to the buckle: it is sewn in below the sack's top edge and rises from there in a bow)
        let (from, n) = path[0];
        let sewn = Vec3::new(from.x * 0.86, (from.y - 0.05 * k).min(top - 0.045 * k), r.back - 0.022 * k);
        let mut whole: Vec<(Vec3, Vec3)> = (0..4).map(|i| i as f32 / 4.0).map(|t| (sewn.lerp(from, t) - Vec3::Z * (0.006 * k * (t * PI).sin()), n)).collect();
        let root = whole.len();
        whole.extend(&path[..20]);
        // (its joint evened out, the rest as it lies)
        let soft = eased(whole[..root + 4].to_vec(), 3);
        whole[..root + 4].copy_from_slice(&soft);
        lifted(r, &mut whole, 0.056 * k);
        let mut path = path;
        path[..20].copy_from_slice(&whole[root..]);
        let all = whole.len() as f32 - 1.0;
        let wide = |t: f32| (0.062 - 0.020 * (((t * all - root as f32) / (all - root as f32)).max(0.0)).powi(2)) * k;
        pad(&mut m, &whole, &wide, thick, cloth, trim);
        // a web sewn onto the pad, a bar of thread across it here and there
        let on = |i: usize, up: f32| (path[i].0 + path[i].1 * (thick * up), path[i].1);
        band(&mut m, &(8..20).map(|i| on(i, 0.98)).collect::<Vec<_>>(), 0.021 * k, 0.0014, web);
        for i in [8, 11, 14] {
            let (p, n) = on(i, 1.0);
            let along = (path[i + 1].0 - path[i].0).normalize_or(Vec3::Y);
            band(&mut m, &[(p + along * 0.004 * k, n), (p + along * 0.010 * k, n)], 0.024 * k, 0.0026, trim);
        }
        // the buckle the web runs through, and its loose end
        let (p, n) = path[19];
        let along = (path[20].0 - path[18].0).normalize_or(-Vec3::Y);
        let side = along.cross(n).normalize_or(Vec3::X);
        let hard = matt([0.02; 3], 0.35);
        for d in [-0.012f32, 0.002, 0.016] {
            let c = p + along * d * k + n * 0.006 * k;
            bar(&mut m, &[c - side * 0.018 * k, c + side * 0.018 * k], 0.0030 * k, 6, hard);
        }
        for e in [-0.018f32, 0.018] {
            let c = p + side * e * k + n * 0.006 * k;
            bar(&mut m, &[c - along * 0.013 * k, c + along * 0.017 * k], 0.0030 * k, 6, hard);
        }
        let hang = |t: f32| (p + along * 0.012 * k + n * (0.009 + 0.006 * t) * k - Vec3::Y * (0.085 * t * k), n);
        band(&mut m, &[hang(0.0), hang(0.35), hang(0.7), hang(1.0)], 0.020 * k, 0.0014, web);
        band(&mut m, &path[19..], 0.021 * k, 0.003, web);
    }
    m
}

/// A bag at the left hip, its strap over the shoulder on the same side.
fn shoulder_bag(r: &Rig) -> Mesh {
    let mut m = Mesh::default();
    let k = r.k;
    let s = r.shoulder();
    let (w, d, h) = (0.165 * k, 0.042 * k, 0.26 * k);
    let x = s.x.abs() * STRAP_X;
    let mid = Vec3::new(0.0, s.y - 0.12 * k, (r.back + r.front) * 0.5);
    let bag = Vec3::new((r.hip() + d + 0.004).max(s.x.abs() * 0.92), 0.0, mid.z - 0.07 * k);
    let top = s.y - 0.40 * k;
    hide_bag(&mut m, w, d, h, top, bag);
    let strap = dyed(DARK, 0.5);
    let mut over = over_shoulder(r, x, mid, -0.05, PI + 0.05, 18);
    lifted(r, &mut over, 0.026 * k);
    let end = |z: f32| (Vec3::new(bag.x, top - 0.03 * k, bag.z + z), Vec3::X);
    let mut path = vec![end(w * 0.62)];
    let first = over[0];
    path.push((path[0].0.lerp(first.0, 0.5) + Vec3::Z * 0.012 * k, (Vec3::X + Vec3::Z).normalize()));
    path.extend(&over);
    let last = *over.last().unwrap();
    let back = end(-w * 0.62);
    path.push((back.0.lerp(last.0, 0.5) - Vec3::Z * 0.012 * k, (Vec3::X - Vec3::Z).normalize()));
    path.push(back);
    band(&mut m, &path, 0.026 * k, 0.004, strap);
    for z in [-w * 0.62, w * 0.62] {
        let p = end(z).0;
        bar(&mut m, &[p + Vec3::new(d * 0.35, -0.015, 0.0), p + Vec3::new(0.01, 0.012, 0.0)], 0.008 * k, 5, STEEL);
    }
    m
}
