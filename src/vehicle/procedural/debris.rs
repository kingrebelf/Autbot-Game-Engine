//! What a crash leaves on the road: crumbs of a side window, splinters of lamps and bumpers, and what runs out of a
//! broken radiator. Drawn only (nothing drives over it), a few dozen at a time, the oldest swept up first.

use super::look;
use super::piece::*;
use crate::renderer::{EntGpu, EntityDraw, MeshRange, Renderer};
use crate::treegen::{pack_snorm, Mesh, Vertex};
use glam::{DVec3, Mat4, Vec3};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Left {
    /// a toughened pane, in thousands of crumbs
    Crumbs,
    HeadLamp,
    TailLamp,
    /// coolant and oil
    Pool,
}

/// One heap, in the site frame of a body.
#[derive(Clone, Copy, Debug)]
pub struct Heap {
    pub what: Left,
    pub at: DVec3,
    pub yaw: f64,
    pub body: usize,
    /// engine time it fell
    pub since: f64,
}

pub const MOST: usize = 60;

/// What falls out where when a deform group fires, in the car frame (right, up, back; the ground under its middle at
/// the origin).
pub fn of(kind: &str, group: &str) -> Vec<(Left, DVec3)> {
    let (l, _) = look(kind);
    let at = |x: f64, z: f64| DVec3::new(x, 0.0, z);
    match group {
        "lamp_FL" => vec![(Left::HeadLamp, at(-l.hw * 0.6, -l.hl - 0.2)), (Left::Pool, at(-0.2, l.axle_f - 0.35))],
        "lamp_FR" => vec![(Left::HeadLamp, at(l.hw * 0.6, -l.hl - 0.2))],
        "lamp_RL" => vec![(Left::TailLamp, at(-l.hw * 0.7, l.hl + 0.15))],
        "lamp_RR" => vec![(Left::TailLamp, at(l.hw * 0.7, l.hl + 0.15))],
        "glass_rear" => vec![(Left::Crumbs, at(0.0, l.hl - 0.1))],
        "glass_left" => vec![(Left::Crumbs, at(-l.hw - 0.3, 0.1))],
        "glass_right" => vec![(Left::Crumbs, at(l.hw + 0.3, 0.1))],
        _ => vec![],
    }
}

fn mesh(what: Left) -> Mesh {
    let mut m = Mesh { vertices: vec![], indices: vec![] };
    let mut seed = what as u64 * 7919 + 13;
    let mut r = move || {
        seed = seed.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    let (n, wide) = if what == Left::Crumbs { (420, 0.55) } else { (130, 0.6) };
    for _ in 0..n {
        // (thick in the middle, a few far out)
        let (a, d) = (r() * std::f32::consts::TAU, wide * (-2.0 * (1.0 - r() * 0.98).ln()).sqrt() * 0.8);
        let (c, turn) = (Vec3::new(a.cos() * d, 0.0, a.sin() * d), r() * std::f32::consts::TAU);
        let k = r();
        let (size, thick, mat) = match what {
            Left::Crumbs => (0.004 + 0.006 * r(), 0.004, Mat { col: [0.5, 0.58, 0.55, 0.0], id: M_CAR, layer: finish::GLOSS }),
            _ if k < 0.35 => (0.012 + 0.05 * r() * r(), 0.003, Mat { col: [0.55, 0.57, 0.57, 0.0], id: M_CAR, layer: finish::GLOSS }),
            Left::TailLamp if k < 0.85 => (0.01 + 0.045 * r() * r(), 0.003, lens(if k < 0.7 { RED } else { AMBER })),
            _ if k < 0.45 => (0.01 + 0.03 * r(), 0.003, lens(AMBER)),
            _ => (0.015 + 0.09 * r() * r(), 0.004, PLASTIC),
        };
        // a splinter: a thin wedge lying at a slant
        let tilt = (r() - 0.5) * 0.5;
        let corner = |t: f32, s: f32, up: f32| {
            let (x, z) = ((turn + t).cos() * size * s, (turn + t).sin() * size * s);
            c + Vec3::new(x, up + 0.003 + (x * tilt).abs(), z)
        };
        let (s1, s2) = (0.5 + 0.6 * r(), 0.4 + 0.8 * r());
        let top = [corner(0.0, 1.0, thick), corner(2.1, s1, thick), corner(4.0, s2, thick)];
        let mut tri = |p: [Vec3; 3], out: Vec3| {
            let n = (p[1] - p[0]).cross(p[2] - p[0]);
            let p = if n.dot(out) < 0.0 { [p[0], p[2], p[1]] } else { p };
            let n = if n.dot(out) < 0.0 { -n } else { n }.normalize_or(Vec3::Y);
            let first = m.vertices.len() as u32;
            let col = mat.col.iter().enumerate().fold(0u32, |a, (i, x)| a | ((x * 255.0) as u32) << (8 * i));
            m.vertices.extend(p.map(|p| Vertex { pos: p.to_array(), normal: pack_snorm(n), color: col, uv: [p.x, p.z + 3.0], flags: mat.id | 255 << 8 | mat.layer << 20 }));
            m.indices.extend([first, first + 1, first + 2]);
        };
        tri(top, Vec3::Y);
        for i in 0..3 {
            let (a, b) = (top[i], top[(i + 1) % 3]);
            let down = |p: Vec3| Vec3::new(p.x, 0.0, p.z);
            let out = (a + b) * 0.5 - c;
            tri([a, b, down(b)], out);
            tri([a, down(b), down(a)], out);
        }
    }
    m
}

/// The meshes, made the first time something breaks.
fn range(r: &mut Renderer, what: Left) -> MeshRange {
    let name = format!("car:left:{what:?}");
    if let Some(m) = r.ent_meshes.get(&name) {
        return *m;
    }
    if what == Left::Pool {
        let v = |x: f32, z: f32| Vertex { pos: [x, 0.0, z], normal: pack_snorm(Vec3::Y), color: u32::MAX, uv: [x, z], flags: 60 | 255 << 8 | 11 << 20 };
        return r.add_entity_mesh(&name, &Mesh { vertices: vec![v(-1.0, -1.0), v(1.0, -1.0), v(1.0, 1.0), v(-1.0, 1.0)], indices: vec![0, 2, 1, 0, 3, 2] });
    }
    r.add_entity_mesh(&name, &mesh(what))
}

/// `model` stands on the ground, `age` in seconds.
pub fn draw(r: &mut Renderer, what: Left, model: Mat4, age: f64) -> EntityDraw {
    let mesh = range(r, what);
    // a radiator empties in a minute or so
    let grown = if what == Left::Pool { 0.12 + 0.75 * (1.0 - (-age / 25.0).exp()) as f32 } else { 1.0 };
    let m = model * Mat4::from_translation(Vec3::Y * 0.012) * Mat4::from_scale(Vec3::new(grown, 1.0, grown));
    EntityDraw { mesh, gpu: EntGpu { model: m.to_cols_array_2d(), color: [1.0; 4], params: [0.0; 4], shade: [0.0; 4] } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pane_and_lamp_leaves_something() {
        for k in super::super::KINDS {
            for g in super::super::frame::LAMPS.iter().chain(&super::super::frame::PANES[1..]) {
                assert!(!of(k, g).is_empty(), "{k} {g}");
            }
            // (a windscreen is laminated: it stays in its frame)
            assert!(of(k, super::super::frame::PANES[0]).is_empty());
        }
        let m = mesh(Left::Crumbs);
        assert!(m.vertices.iter().all(|v| (0.0..0.05).contains(&v.pos[1])) && m.indices.len() / 3 < 4000);
    }
}
