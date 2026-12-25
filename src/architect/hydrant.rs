//! The fire hydrant of a street: a cast barrel between bolted flanges, a domed bonnet with its operating nut, two hose
//! nozzles and a pumper nozzle with chained caps, and paint that has seen some winters.

use super::kit::{srgb, Kb, Mat, M_METAL, M_PAINT};
use glam::Vec3;
use std::f32::consts::TAU;

/// How many differently worn ones there are (`PropSpec::seed`).
pub const KINDS: u64 = 3;

/// Its box (m): across the hose nozzles, height, front to back.
pub const SIZE: Vec3 = Vec3::new(0.44, 0.8, 0.44);

fn hash(p: [i32; 3], seed: u64) -> f32 {
    let mut h = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    for x in p {
        h = (h ^ x as u32 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= h >> 29;
    }
    (h & 0xFFFF) as f32 / 65535.0
}

/// Smooth noise in 0..1.
fn noise(p: Vec3, seed: u64) -> f32 {
    let (i, f) = (p.floor(), p - p.floor());
    let f = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let at = |x: i32, y: i32, z: i32| hash([i.x as i32 + x, i.y as i32 + y, i.z as i32 + z], seed);
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let row = |y: i32, z: i32| l(at(0, y, z), at(1, y, z), f.x);
    l(l(row(0, 0), row(1, 0), f.y), l(row(0, 1), row(1, 1), f.y), f.z)
}

struct Cast<'a> {
    k: &'a mut Kb,
    seed: u64,
}

impl Cast<'_> {
    /// The paint at a point: faded in patches, dirty near the ground, down to rust here and there.
    fn worn(&self, col: Vec3, p: Vec3, edge: bool) -> Vec3 {
        let s = self.seed;
        let fade = 0.82 + 0.3 * noise(p * 14.0, s);
        let wear = [0.72, 0.62, 0.8][(s % KINDS) as usize] - if edge { 0.12 } else { 0.0 };
        let chip = ((noise(p * 38.0, s + 7) * 0.7 + noise(p * 90.0, s + 9) * 0.3 - wear) * 9.0).clamp(0.0, 1.0);
        let dirt = (1.0 - p.y / 0.16).clamp(0.0, 1.0) * (0.35 + 0.4 * noise(p * 20.0, s + 3));
        let c = (col * fade).lerp(srgb([0.33, 0.17, 0.1]), chip);
        c.lerp(srgb([0.3, 0.26, 0.22]), dirt)
    }

    /// A turned part: `prof` is (radius, distance along `ax`) from the foot of the part to its tip. Corners sharper than
    /// 35 degrees stay sharp.
    fn turned(&mut self, o: Vec3, ax: Vec3, prof: &[(f32, f32)], n: usize, col: [f32; 3], id: u32) {
        let t = if ax.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
        let b = ax.cross(t).normalize();
        let col = srgb(col);
        let m = Mat { id, col, tint: false, layer: 0 };
        let steep: Vec<(f32, f32)> = prof.windows(2).map(|w| { let (dr, dh) = (w[1].0 - w[0].0, w[1].1 - w[0].1); let l = (dr * dr + dh * dh).sqrt().max(1e-6); (dh / l, -dr / l) }).collect();
        let soft = |a: (f32, f32), c: (f32, f32)| a.0 * c.0 + a.1 * c.1 > 0.82;
        let norm = |a: (f32, f32), c: (f32, f32)| { let l = ((a.0 + c.0).powi(2) + (a.1 + c.1).powi(2)).sqrt(); ((a.0 + c.0) / l, (a.1 + c.1) / l) };
        let mut run = 0.0;
        for (i, w) in prof.windows(2).enumerate() {
            let len = ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
            let n0 = if i > 0 && soft(steep[i - 1], steep[i]) { norm(steep[i - 1], steep[i]) } else { steep[i] };
            let n1 = if i + 1 < steep.len() && soft(steep[i], steep[i + 1]) { norm(steep[i], steep[i + 1]) } else { steep[i] };
            let rim = w[0].0.max(w[1].0);
            let mut ring = [vec![], vec![]];
            for (e, ((r, h), nn)) in [(w[0], n0), (w[1], n1)].into_iter().enumerate() {
                for j in 0..=n {
                    let a = (j % n) as f32 / n as f32 * TAU;
                    let d = t * a.cos() + b * a.sin();
                    let p = o + d * r + ax * h;
                    let c = self.worn(col, p, len < 0.012);
                    let uv = [j as f32 / n as f32 * TAU * rim, run + len * e as f32];
                    ring[e].push(self.k.m.vert_ex(p, d * nn.0 + ax * nn.1, c, 0.0, uv, m.id, 1.0, 0, 0));
                }
            }
            for j in 0..n {
                let (p, q, r, s) = (ring[0][j], ring[1][j], ring[1][j + 1], ring[0][j + 1]);
                let at = |v: u32| Vec3::from(self.k.m.vertices[v as usize].pos);
                let face = (at(q) - at(p)).cross(at(r) - at(p)) + (at(r) - at(p)).cross(at(s) - at(p));
                let a = (j as f32 + 0.5) / n as f32 * TAU;
                let out = (t * a.cos() + b * a.sin()) * steep[i].0 + ax * steep[i].1;
                if face.dot(out) >= 0.0 { self.k.m.quad(p, q, r, s) } else { self.k.m.quad(p, s, r, q) }
            }
            run += len;
        }
    }

    /// A ring of hexagonal bolt heads standing on height `y`.
    fn bolts(&mut self, r: f32, y: f32, n: usize, col: [f32; 3]) {
        for i in 0..n {
            let a = (i as f32 + 0.5) / n as f32 * TAU;
            self.turned(Vec3::new(a.cos() * r, y, a.sin() * r), Vec3::Y, &[(0.0105, 0.0), (0.0105, 0.009), (0.0, 0.011)], 6, col, M_PAINT);
        }
    }

    /// A nozzle that sticks out from the barrel, with its cap and the five-sided nut on it.
    fn nozzle(&mut self, dir: Vec3, y: f32, r: f32, body: [f32; 3], cap: [f32; 3]) {
        let o = Vec3::Y * y;
        self.turned(o, dir, &[(r + 0.016, 0.07), (r + 0.004, 0.105), (r + 0.004, 0.128)], 18, body, M_PAINT);
        self.turned(o, dir, &[(r + 0.004, 0.128), (r + 0.014, 0.128), (r + 0.014, 0.156), (r + 0.006, 0.166), (r * 0.5, 0.172), (0.017, 0.174)], 18, cap, M_PAINT);
        self.turned(o, dir, &[(0.0165, 0.172), (0.014, 0.2), (0.0, 0.201)], 5, cap, M_PAINT);
        // two lugs on the rim, for the spanner
        let side = dir.cross(Vec3::Y);
        for s in [-1.0f32, 1.0] {
            self.k.obox(o + dir * 0.142 + side * s * (r + 0.017), [side, Vec3::Y, dir], Vec3::new(0.007, 0.008, 0.012), &Mat::new(M_PAINT, cap));
        }
    }

    /// A chain that hangs between two points, link by link.
    fn chain(&mut self, a: Vec3, b: Vec3, sag: f32) {
        let iron = Mat::new(M_METAL, [0.2, 0.19, 0.18]);
        let n = 11;
        let at = |i: usize| { let t = i as f32 / n as f32; a.lerp(b, t) - Vec3::Y * sag * 4.0 * t * (1.0 - t) };
        for i in 0..n {
            let (p, q) = (at(i), at(i + 1));
            let d = (q - p).normalize();
            let flat = d.cross(if d.y.abs() > 0.9 { Vec3::X } else { Vec3::Y }).normalize();
            let face = if i % 2 == 0 { flat } else { d.cross(flat) };
            self.k.beam(p - d * 0.002, q + d * 0.002, face, 0.0085, 0.003, &iron);
        }
    }
}

/// The hydrant: foot at y = 0, the pumper nozzle towards -z.
pub fn hydrant(k: &mut Kb, seed: u64) {
    let seed = seed % KINDS;
    let red = [[0.56, 0.07, 0.05], [0.5, 0.09, 0.06], [0.6, 0.08, 0.05]][seed as usize];
    let cap = [[0.62, 0.62, 0.6], red, [0.66, 0.64, 0.58]][seed as usize];
    let mut c = Cast { k, seed };
    let y = Vec3::Y;
    // the foot, the flange that breaks when a car hits it, the barrel
    c.turned(Vec3::ZERO, y, &[(0.1, -0.12), (0.1, 0.05), (0.142, 0.052), (0.145, 0.056), (0.145, 0.07), (0.142, 0.073), (0.142, 0.076), (0.145, 0.079), (0.145, 0.093), (0.142, 0.097), (0.104, 0.1), (0.094, 0.115), (0.09, 0.14), (0.09, 0.17), (0.09, 0.2), (0.09, 0.23), (0.09, 0.26), (0.09, 0.29), (0.09, 0.32), (0.09, 0.35), (0.092, 0.4), (0.104, 0.425), (0.107, 0.44), (0.107, 0.5), (0.107, 0.56), (0.102, 0.575)], 24, red, M_PAINT);
    c.bolts(0.124, 0.097, 8, red);
    // the bonnet and its nut
    c.turned(Vec3::ZERO, y, &[(0.102, 0.575), (0.134, 0.576), (0.137, 0.58), (0.137, 0.594), (0.134, 0.597), (0.137, 0.6), (0.137, 0.613), (0.134, 0.617), (0.112, 0.619), (0.108, 0.635), (0.097, 0.665), (0.078, 0.69), (0.052, 0.708), (0.036, 0.713), (0.036, 0.728), (0.032, 0.732), (0.018, 0.733)], 24, cap, M_PAINT);
    c.bolts(0.123, 0.617, 8, cap);
    c.turned(y * 0.732, y, &[(0.0185, 0.0), (0.0155, 0.036), (0.0, 0.038)], 5, cap, M_PAINT);
    // the big nozzle for the pump, a hose nozzle on either side, and what keeps their caps from walking off
    c.nozzle(-Vec3::Z, 0.485, 0.058, red, cap);
    for s in [-1.0f32, 1.0] {
        c.nozzle(Vec3::X * s, 0.5, 0.034, red, cap);
        c.chain(Vec3::new(s * 0.15, 0.453, 0.0), Vec3::new(s * 0.055, 0.415, -0.082), 0.06);
    }
    c.chain(Vec3::new(0.0, 0.413, -0.146), Vec3::new(0.03, 0.39, -0.092), 0.055);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hydrant_fits_its_box_and_faces_outward() {
        for seed in 0..KINDS {
            let mut k = Kb::default();
            hydrant(&mut k, seed);
            let m = k.m;
            assert!((800..5000).contains(&m.triangles()), "{}", m.triangles());
            for v in &m.vertices {
                let p = Vec3::from(v.pos);
                assert!(p.x.abs() <= SIZE.x * 0.5 && p.z.abs() <= SIZE.z * 0.5 && p.y <= SIZE.y, "{p}");
            }
            // on the plain barrel every triangle looks away from the axis
            let mut seen = 0;
            for t in m.indices.chunks(3) {
                let p = [0, 1, 2].map(|i| Vec3::from(m.vertices[t[i] as usize].pos));
                if p.iter().all(|q| (0.15..0.35).contains(&q.y) && (q.x * q.x + q.z * q.z) < 0.0083) {
                    let mid = (p[0] + p[1] + p[2]) / 3.0;
                    assert!((p[1] - p[0]).cross(p[2] - p[0]).dot(Vec3::new(mid.x, 0.0, mid.z)) > 0.0);
                    seen += 1;
                }
            }
            assert!(seen >= 24);
        }
    }
}
