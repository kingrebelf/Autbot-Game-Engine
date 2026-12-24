//! What water does to a solid shape: the part of it under a (possibly tilted) water surface, exactly.
//!
//! A floating thing is held up at the centre of the water it displaces, not at its own centre. That is what makes
//! a log lie on its side, a tall thin box fall over and a loaded raft tilt until the two centres are in line
//! again. [`Floater::wet`] clips the shape's surface against the water plane and sums the tetrahedra between
//! what is left and a point on the plane (the lid the water makes then adds nothing), which gives the volume and
//! its centre without approximation for boxes and hulls; cylinders and cones are prisms of 16 sides with their
//! volume put right, and a ball has a formula.

use crate::physics::{shape_of, Shape};
use crate::scene::Entity;
use crate::solids::{mesh_shape, MeshShape};
use glam::{DMat3, DVec3};

/// A closed surface in the body's frame.
#[derive(Clone, Debug)]
pub struct Floater {
    verts: Vec<DVec3>,
    tris: Vec<[u16; 3]>,
    /// a ball of this radius instead
    ball: Option<f64>,
    /// true volume over the volume of the surface above
    fill: f64,
    /// m^3 it displaces when all of it is under
    pub volume: f64,
    /// size of its box, m
    pub size: DVec3,
}

/// The wet part of a floater.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wet {
    /// m^3
    pub volume: f64,
    /// its centre, in the frame `pos` and `axes` were given in
    pub center: DVec3,
    /// area it cuts out of the water's surface, m^2
    pub area: f64,
}

fn prism(n: usize, r: f64, h: f64, cone: bool) -> (Vec<DVec3>, Vec<[u16; 3]>) {
    let at = |i: usize, y: f64| {
        let a = (i % n) as f64 / n as f64 * std::f64::consts::TAU;
        DVec3::new(a.cos() * r, y, a.sin() * r)
    };
    let mut v: Vec<DVec3> = (0..n).map(|i| at(i, -h)).collect();
    let mut t: Vec<[u16; 3]> = vec![];
    if cone {
        v.push(DVec3::Y * h);
    } else {
        v.extend((0..n).map(|i| at(i, h)));
    }
    let m = n as u16;
    for i in 0..m {
        let j = (i + 1) % m;
        if cone {
            t.push([i, m, j]);
        } else {
            t.extend([[i, m + i, j], [j, m + i, m + j]]);
        }
        if i > 0 && i + 1 < m {
            t.push([0, i, i + 1]);
            if !cone {
                t.push([m, m + i + 1, m + i]);
            }
        }
    }
    (v, t)
}

fn enclosed(v: &[DVec3], t: &[[u16; 3]]) -> f64 {
    t.iter().map(|t| v[t[0] as usize].dot(v[t[1] as usize].cross(v[t[2] as usize]))).sum::<f64>() / 6.0
}

impl Floater {
    /// The shape of an entity that displaces `volume` m^3 in all.
    pub fn new(e: &Entity, volume: f64) -> Floater {
        let raw = DVec3::new(e.scale[0] as f64, e.scale[1] as f64, e.scale[2] as f64);
        let s = raw.abs().max(DVec3::splat(0.01));
        let mut ball = None;
        let (verts, tris) = match (mesh_shape(&e.mesh), shape_of(&e.mesh)) {
            (Some(m), _) => {
                let hulls = match &*m {
                    MeshShape::Hulls(h) => h.clone(),
                    MeshShape::Tris { hull, .. } => vec![hull.clone()],
                };
                let (mut v, mut t) = (vec![], vec![]);
                for h in hulls {
                    let o = v.len();
                    if o + h.verts.len() > u16::MAX as usize {
                        break;
                    }
                    v.extend(h.verts.iter().map(|p| *p * raw));
                    // (a mirrored model turns its triangles inside out)
                    let flip = raw.x * raw.y * raw.z < 0.0;
                    t.extend(h.tris.iter().map(|t| {
                        let [a, b, c] = t.map(|i| (o + i as usize) as u16);
                        if flip { [a, c, b] } else { [a, b, c] }
                    }));
                }
                (v, t)
            }
            (_, Shape::Sphere) => {
                ball = Some((s.x + s.y + s.z) / 6.0);
                (vec![], vec![])
            }
            (_, Shape::Cylinder) => prism(16, s.x.max(s.z) * 0.5, s.y * 0.5, false),
            (_, Shape::Cone) => prism(16, s.x.max(s.z) * 0.5, s.y * 0.5, true),
            (_, shape) => {
                let h = if shape == Shape::Plane { DVec3::new(s.x * 0.5, 0.005, s.z * 0.5) } else { s * 0.5 };
                let v = (0..8).map(|i| h * DVec3::new((i & 1) as f64 * 2.0 - 1.0, (i >> 1 & 1) as f64 * 2.0 - 1.0, (i >> 2) as f64 * 2.0 - 1.0)).collect();
                (v, vec![[0, 6, 2], [0, 4, 6], [1, 7, 5], [1, 3, 7], [0, 5, 4], [0, 1, 5], [2, 7, 3], [2, 6, 7], [0, 3, 1], [0, 2, 3], [4, 7, 6], [4, 5, 7]])
            }
        };
        let own = match ball {
            Some(r) => 4.0 / 3.0 * std::f64::consts::PI * r * r * r,
            None => enclosed(&verts, &tris).max(1e-9),
        };
        let size = match ball {
            Some(r) => DVec3::splat(2.0 * r),
            None => verts.iter().fold(DVec3::MIN, |a, v| a.max(*v)) - verts.iter().fold(DVec3::MAX, |a, v| a.min(*v)),
        };
        Floater { verts, tris, ball, fill: volume / own, volume, size }
    }

    /// The part of the shape (standing at `pos` with axes `axes`) under the plane `n . x = d` (`n` a unit vector
    /// pointing out of the water).
    pub fn wet(&self, pos: DVec3, axes: &DMat3, n: DVec3, d: f64) -> Wet {
        if let Some(r) = self.ball {
            let t = (d - n.dot(pos) + r).clamp(0.0, 2.0 * r);
            let v = std::f64::consts::PI * t * t * (3.0 * r - t) / 3.0;
            let down = 3.0 * (2.0 * r - t).powi(2) / (4.0 * (3.0 * r - t));
            return Wet { volume: v * self.fill, center: pos - n * down, area: std::f64::consts::PI * t * (2.0 * r - t) };
        }
        // in the body's frame: `h` is how deep each corner is
        let nl = axes.transpose() * n;
        let dl = d - n.dot(pos);
        let o = nl * dl;
        let depth = |v: DVec3| dl - nl.dot(v);
        let (mut vol, mut moment, mut lid) = (0.0, DVec3::ZERO, DVec3::ZERO);
        let mut add = |a: DVec3, b: DVec3, c: DVec3| {
            let (a, b, c) = (a - o, b - o, c - o);
            let v = a.dot(b.cross(c));
            vol += v;
            moment += (a + b + c) * v;
            lid -= (b - a).cross(c - a);
        };
        for t in &self.tris {
            let p = t.map(|i| self.verts[i as usize]);
            let h = p.map(depth);
            match h.iter().filter(|h| **h > 0.0).count() {
                0 => {}
                3 => add(p[0], p[1], p[2]),
                k => {
                    // one corner on its own side of the water: turn the triangle so that it is the first
                    let lone = (0..3).find(|i| (h[*i] > 0.0) == (k == 1)).unwrap();
                    let (i, j, l) = (lone, (lone + 1) % 3, (lone + 2) % 3);
                    let ab = p[i] + (p[j] - p[i]) * (h[i] / (h[i] - h[j]));
                    let ac = p[i] + (p[l] - p[i]) * (h[i] / (h[i] - h[l]));
                    if k == 1 {
                        add(p[i], ab, ac);
                    } else {
                        add(ab, p[j], p[l]);
                        add(ab, p[l], ac);
                    }
                }
            }
        }
        if vol <= 1e-12 {
            return Wet { volume: 0.0, center: pos, area: 0.0 };
        }
        // (three corners and `o`, a quarter each)
        let c = o + moment / (4.0 * vol);
        Wet { volume: vol / 6.0 * self.fill, center: pos + *axes * c, area: (lid.dot(nl) * 0.5).max(0.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ent(mesh: &str, scale: [f32; 3]) -> Entity {
        Entity { mesh: mesh.into(), scale, ..Default::default() }
    }

    /// Volume, centre and water-line area against a brute-force count of points, for every shape, tilted, with a
    /// tilted water surface.
    #[test]
    fn wet_parts_match_brute_force() {
        let axes = DMat3::from_quat(glam::DQuat::from_euler(glam::EulerRot::YXZ, 0.6, 0.5, -0.8));
        let n = DVec3::new(0.2, 1.0, -0.1).normalize();
        for (mesh, scale) in [("cube", [1.0f32, 2.0, 0.5]), ("sphere", [1.4; 3]), ("cylinder", [0.8, 2.0, 0.8]), ("cone", [1.4, 1.8, 1.4])] {
            let e = ent(mesh, scale);
            let vol = shape_of(mesh).volume(scale.map(|s| s as f64));
            let f = Floater::new(&e, vol);
            let pos = DVec3::new(10.0, -3.0, 5.0);
            let solid = &crate::solids::Solid::from_entity(&e, pos, axes)[0];
            for d in [-0.9, -0.3, 0.0, 0.4, 2.0] {
                let d = n.dot(pos) + d;
                let (mut c, mut m) = (0.0, DVec3::ZERO);
                let k = 60;
                let step = 3.0 / k as f64;
                for i in 0..k * k * k {
                    let p = pos + (DVec3::new((i % k) as f64, (i / k % k) as f64, (i / k / k) as f64) + 0.5) * step - 1.5;
                    if n.dot(p) < d && solid.dist(p).0 < 0.0 {
                        c += 1.0;
                        m += p;
                    }
                }
                let want = c * step * step * step;
                let w = f.wet(pos, &axes, n, d);
                assert!((w.volume - want).abs() < 0.03 * vol, "{mesh} {d}: {} against {want}", w.volume);
                if want > 0.05 * vol {
                    assert!((w.center - m / c).length() < 0.03, "{mesh} {d}: {} against {}", w.center, m / c);
                }
                // the area is how fast the volume grows with the water
                let a = (f.wet(pos, &axes, n, d + 1e-4).volume - f.wet(pos, &axes, n, d - 1e-4).volume) / 2e-4;
                assert!((w.area - a).abs() < 0.03 * a + 1e-3, "{mesh} {d}: area {} against {a}", w.area);
            }
            assert!((f.wet(pos, &axes, n, 100.0).volume - vol).abs() < 1e-6 * vol);
        }
    }

    #[test]
    fn cost_of_a_clip() {
        let f = Floater::new(&ent("cylinder", [0.5, 4.0, 0.5]), 0.785);
        let t = std::time::Instant::now();
        let mut s = 0.0;
        for i in 0..100_000 {
            s += f.wet(DVec3::new(0.0, i as f64 * 1e-6, 0.0), &DMat3::IDENTITY, DVec3::Y, 0.0).volume;
        }
        println!("clipping a cylinder: {:.2} us ({s})", t.elapsed().as_secs_f64() * 10.0);
    }
}
