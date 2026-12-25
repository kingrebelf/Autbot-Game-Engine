//! Bent sheet metal. A panel follows the nodes round it: every vertex blends the movements of the eight nearest by
//! moving least squares, so a dent is smooth between the nodes, and a panel that comes off whole keeps its shape
//! however it tumbles. (BeamNG's own flexbodies hang on three nodes each, flex.rs `bind`: next to one another two
//! vertices may follow different nodes, which tears a plain panel into steps.)
//!
//! Where the metal is pushed together it buckles: folds finer than the nodes can show are laid over it. How much a
//! spot has suffered goes to the shader in the vertex's occlusion byte (`car_surface`: paint cracks, then primer and
//! bare steel show).

use crate::treegen::{pack_snorm, Vertex};
use glam::{DMat3, DMat4, DQuat, DVec3, DVec4, Mat3, Vec3};
use rayon::prelude::*;

const K: usize = 8;

/// A vertex's share in a node's movement, and in the slope of the movement there.
#[derive(Clone, Copy, Default)]
struct Link {
    n: u16,
    c: f32,
    g: Vec3,
}

pub struct Bend {
    /// the nodes the panel hangs on, and where they are at rest
    nodes: Vec<u32>,
    rest: Vec<Vec3>,
    links: Vec<[Link; K]>,
    pos: Vec<Vec3>,
    nor: Vec<Vec3>,
    /// sheet metal, which buckles (glass, lamps and rubber do not)
    metal: Vec<bool>,
}

impl Bend {
    /// None if there are too few nodes to follow.
    pub fn new(rest: &[DVec3], on: &[u32], pos: &[DVec3], nor: &[DVec3], metal: Vec<bool>) -> Option<Bend> {
        if on.len() < 4 || on.len() > u16::MAX as usize {
            return None;
        }
        let at: Vec<DVec3> = on.iter().map(|&i| rest[i as usize]).collect();
        let links = pos.par_iter().map(|p| links(&at, *p)).collect();
        Some(Bend { nodes: on.to_vec(), rest: at.iter().map(|p| p.as_vec3()).collect(), links, pos: pos.iter().map(|p| p.as_vec3()).collect(), nor: nor.iter().map(|n| n.as_vec3()).collect(), metal })
    }

    /// The vertices with the nodes at `local`; colours, uv and flags are taken from `like`.
    pub fn vertices(&self, local: &[Vec3], like: &[Vertex]) -> Vec<Vertex> {
        let now: Vec<Vec3> = self.nodes.iter().map(|&n| local[n as usize]).collect();
        let (turn, from, to) = rigid(&self.rest, &now);
        // what is left of the movement once the panel as a whole has been carried along, seen from the panel
        let back = turn.transpose();
        let off: Vec<Vec3> = self.rest.iter().zip(&now).map(|(r, x)| back * (*x - to) - (*r - from)).collect();
        let worst = off.iter().map(|u| u.length_squared()).fold(0.0, f32::max).sqrt();
        like.par_iter()
            .enumerate()
            .with_min_len(512)
            .map(|(i, v0)| {
                let (mut p, mut n) = (self.pos[i], self.nor[i]);
                let mut worn = 0.0;
                if worst > 0.002 {
                    let mut u = Vec3::ZERO;
                    let mut f = Mat3::IDENTITY;
                    for l in &self.links[i] {
                        let d = off[l.n as usize];
                        u += d * l.c;
                        f += Mat3::from_cols(d * l.g.x, d * l.g.y, d * l.g.z);
                    }
                    let (p0, n0) = (p, n);
                    p += u;
                    // (normals go through the cofactors)
                    n = (f.y_axis.cross(f.z_axis) * n0.x + f.z_axis.cross(f.x_axis) * n0.y + f.x_axis.cross(f.y_axis) * n0.z).normalize_or(n);
                    if self.metal[i] {
                        // squeezed along the car, across it or upwards, within the sheet
                        let squeeze = [Vec3::X, Vec3::Y, Vec3::Z]
                            .map(|e| {
                                let t = e - n0 * e.dot(n0);
                                let l = t.length();
                                if l < 0.5 { 0.0 } else { (1.0 - (f * t).length() / l).max(0.0) }
                            })
                            .into_iter()
                            .fold(0.0, f32::max)
                            .min(0.5);
                        let s = ((squeeze - 0.03) / 0.35).clamp(0.0, 1.0);
                        if s > 0.0 {
                            let (h, slope) = folds(p0);
                            let a = 0.034 * s.sqrt();
                            p += n * h * a;
                            let t = slope - n0 * slope.dot(n0);
                            n = (n - f * t * a).normalize_or(n);
                        }
                        worn = (s * 1.3 + ((u.length() - 0.05) * 2.0).clamp(0.0, 0.45)).min(1.0);
                    }
                }
                let mut v = *v0;
                let q = to + turn * (p - from);
                if q.is_finite() {
                    v.pos = q.to_array();
                    v.normal = pack_snorm(turn * n);
                }
                v.flags = (v.flags & !0xff00) | (((1.0 - worn) * 255.0) as u32) << 8;
                v
            })
            .collect()
    }
}

/// A first-order moving least squares fit at `p` through the nodes near it. The slope is held back a little: nodes
/// that lie in one plane say nothing about what happens across it.
fn links(at: &[DVec3], p: DVec3) -> [Link; K] {
    let mut near: Vec<(f64, usize)> = at.iter().enumerate().map(|(i, x)| (x.distance_squared(p), i)).collect();
    let k = (K + 1).min(near.len());
    near.select_nth_unstable_by(k - 1, |a, b| a.0.total_cmp(&b.0));
    near.truncate(k);
    // (a node's say fades out before another takes its place among the eight)
    let reach = if at.len() > K { near.iter().map(|n| n.0).fold(0.0, f64::max) } else { near.iter().map(|n| n.0).fold(0.0, f64::max) * 1.5 };
    let w = |d2: f64| (1.0 - d2 / reach).max(0.0).powi(2) / (d2 + 0.0025);
    let mut m = DMat4::ZERO;
    let mut sum = 0.0;
    for &(d2, i) in &near {
        let r = at[i] - p;
        let b = DVec4::new(1.0, r.x, r.y, r.z);
        let f = w(d2);
        m += DMat4::from_cols(b * b.x * f, b * b.y * f, b * b.z * f, b * b.w * f);
        sum += f;
    }
    let hold = sum * 0.003;
    m += DMat4::from_diagonal(DVec4::new(0.0, hold, hold, hold));
    let inv = m.inverse();
    let mut out = [Link::default(); K];
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (l, &(d2, i)) in out.iter_mut().zip(&near) {
        let r = at[i] - p;
        let c = inv * DVec4::new(1.0, r.x, r.y, r.z) * w(d2);
        *l = Link { n: i as u16, c: c.x as f32, g: Vec3::new(c.y as f32, c.z as f32, c.w as f32) };
    }
    out
}

/// The rotation that best carries `a` onto `b` (Horn 1987), and both middles.
pub fn rigid(a: &[Vec3], b: &[Vec3]) -> (Mat3, Vec3, Vec3) {
    let mean = |v: &[Vec3]| v.iter().map(|p| p.as_dvec3()).sum::<DVec3>() / v.len().max(1) as f64;
    let (ca, cb) = (mean(a), mean(b));
    let mut s = DMat3::ZERO;
    for (p, q) in a.iter().zip(b) {
        let (p, q) = (p.as_dvec3() - ca, q.as_dvec3() - cb);
        // s[row p][column q]
        s += DMat3::from_cols(p * q.x, p * q.y, p * q.z);
    }
    let at = |r: usize, c: usize| s.col(c)[r];
    let (xx, xy, xz, yx, yy, yz, zx, zy, zz) = (at(0, 0), at(0, 1), at(0, 2), at(1, 0), at(1, 1), at(1, 2), at(2, 0), at(2, 1), at(2, 2));
    let mut m = [
        [xx + yy + zz, yz - zy, zx - xz, xy - yx],
        [yz - zy, xx - yy - zz, xy + yx, zx + xz],
        [zx - xz, xy + yx, yy - xx - zz, yz + zy],
        [xy - yx, zx + xz, yz + zy, zz - xx - yy],
    ];
    // Jacobi rotations: the eigenvector of the largest eigenvalue is the quaternion
    let mut v = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0f64]];
    for _ in 0..12 {
        for i in 0..3 {
            for j in i + 1..4 {
                if m[i][j].abs() < 1e-14 {
                    continue;
                }
                let t = (m[j][j] - m[i][i]) / (2.0 * m[i][j]);
                let t = (if t < 0.0 { -1.0 } else { 1.0 }) / (t.abs() + (t * t + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let d = t * c;
                for k in 0..4 {
                    let (x, y) = (m[k][i], m[k][j]);
                    m[k][i] = c * x - d * y;
                    m[k][j] = d * x + c * y;
                }
                for k in 0..4 {
                    let (x, y) = (m[i][k], m[j][k]);
                    m[i][k] = c * x - d * y;
                    m[j][k] = d * x + c * y;
                }
                for r in v.iter_mut() {
                    let (x, y) = (r[i], r[j]);
                    r[i] = c * x - d * y;
                    r[j] = d * x + c * y;
                }
            }
        }
    }
    let k = (0..4).max_by(|&a, &b| m[a][a].total_cmp(&m[b][b])).unwrap_or(0);
    let q = DQuat::from_xyzw(v[1][k], v[2][k], v[3][k], v[0][k]).normalize();
    (DMat3::from_quat(q).as_mat3(), ca.as_vec3(), cb.as_vec3())
}

/// Creases in crushed sheet: height -1..1 and its slope (per metre) at a point of the car. Flat facets that meet in
/// sharp ridges, as steel folds, mostly across the car's length.
fn folds(p: Vec3) -> (f32, Vec3) {
    let mut h = 0.0;
    let mut g = Vec3::ZERO;
    for (dir, len, amp, k) in [(Vec3::new(0.25, 0.94, 0.22), 0.21, 0.55, 3.1), (Vec3::new(-0.52, 0.80, 0.30), 0.155, 0.4, 5.3), (Vec3::new(0.70, 0.35, -0.62), 0.12, 0.3, 7.7)] {
        // (the ridges wander)
        let w = (p * k + Vec3::new(k, 2.0 * k, 0.5)).to_array().map(f32::sin);
        let x = p.dot(dir) / len + (w[0] + w[1] + w[2]) * 0.22;
        let t = x - x.floor();
        let (tri, s) = if t < 0.5 { (4.0 * t - 1.0, 4.0) } else { (3.0 - 4.0 * t, -4.0) };
        h += tri * amp;
        g += dir * (s * amp / len);
    }
    (h, g)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A panel of 5 x 4 nodes with a fine grid of vertices on it.
    fn panel() -> (Vec<DVec3>, Bend, Vec<Vertex>) {
        let rest: Vec<DVec3> = (0..20).map(|i| DVec3::new((i % 5) as f64 * 0.4, (i / 5) as f64 * 0.35, 0.05 * ((i % 5) as f64 - 2.0).powi(2))).collect();
        let pos: Vec<DVec3> = (0..900).map(|i| DVec3::new((i % 30) as f64 * 1.6 / 29.0, (i / 30) as f64 * 1.05 / 29.0, 0.08)).collect();
        let nor = vec![DVec3::Z; pos.len()];
        let on: Vec<u32> = (0..20).collect();
        let b = Bend::new(&rest, &on, &pos, &nor, vec![false; pos.len()]).unwrap();
        let like = pos.iter().map(|p| Vertex { pos: p.as_vec3().to_array(), normal: 0, color: 0, uv: [0.0; 2], flags: 0xff00 }).collect();
        (rest, b, like)
    }

    #[test]
    fn a_loose_panel_tumbles_without_changing_shape() {
        let (rest, b, like) = panel();
        for a in [0.0, 0.7, 2.0, 3.1] {
            let r = DMat3::from_axis_angle(DVec3::new(0.3, 0.8, -0.5).normalize(), a);
            let t = DVec3::new(5.0, 1.0, -3.0);
            let local: Vec<Vec3> = rest.iter().map(|x| (r * *x + t).as_vec3()).collect();
            for (v, v0) in b.vertices(&local, &like).iter().zip(&like) {
                let want = (r * Vec3::from(v0.pos).as_dvec3() + t).as_vec3();
                assert!(want.distance(Vec3::from(v.pos)) < 1e-4, "{a}: {want} {:?}", v.pos);
                assert_eq!(v.flags, 0xff00, "no mark on it");
            }
        }
    }

    #[test]
    fn a_dent_is_smooth_and_as_deep_as_the_nodes_say() {
        let (rest, b, like) = panel();
        let local: Vec<Vec3> = rest.iter().enumerate().map(|(i, x)| (*x - DVec3::Z * if i == 7 { 0.15 } else { 0.0 }).as_vec3()).collect();
        let v = b.vertices(&local, &like);
        let depth: Vec<f32> = v.iter().zip(&like).map(|(a, b)| b.pos[2] - a.pos[2]).collect();
        let deepest = depth.iter().copied().fold(0.0, f32::max);
        // (vertices are 5.5 cm apart)
        let step = (0..900).filter(|i| i % 30 > 0).map(|i| (depth[i] - depth[i - 1]).abs()).fold(0.0, f32::max);
        println!("deepest {deepest:.3}, largest step {step:.3}");
        assert!((0.10..0.17).contains(&deepest) && step < 0.045, "{deepest} {step}");
    }
}
