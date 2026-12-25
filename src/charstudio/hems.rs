//! Do legs stay inside the hems over them? A check for the tests (and the cloth lab): a person's pieces in a stance,
//! and how far what is worn or grown under a hem comes out through it.

use super::human::{drape, rig::W, Character, Mat, Piece};
use glam::{Mat3, Vec3};

/// Where the ray from `o` along `d` meets the triangle, up to `far` away.
fn meets(o: Vec3, d: Vec3, t: &[Vec3; 3], far: f32) -> Option<f32> {
    let (e, f) = (t[1] - t[0], t[2] - t[0]);
    let p = d.cross(f);
    let det = e.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = o - t[0];
    let u = s.dot(p) / det;
    let q = s.cross(e);
    let v = d.dot(q) / det;
    let at = f.dot(q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && at >= 0.0 && at <= far).then_some(at)
}

type Mv<'m> = dyn Fn(&W) -> (Mat3, Vec3) + 'm;

fn posed(p: &Piece, mv: &Mv<'_>) -> Vec<Vec3> {
    p.pos.iter().zip(&p.weights).map(|(q, w)| { let (m, t) = mv(w); m * *q + t }).collect()
}

/// The hems of a person and what is under them, found out as they stand at ease.
pub struct Hems<'a> {
    c: &'a Character,
    /// over, under, and the vertices of the lower one that the upper covers by a centimetre and more
    pairs: Vec<(usize, usize, Vec<usize>)>,
}

/// The cloth's triangles near a height range, with their outward sides.
fn tris(p: &Piece, q: &[Vec3]) -> Vec<([Vec3; 3], Vec3)> {
    p.tris.iter().map(|t| t.map(|i| q[i as usize])).map(|t| (t, (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero())).collect()
}

pub const OVER: &[&str] = &["tshirt", "polo", "shirt", "blouse", "sweater", "hoodie", "cardigan", "jacket", "suit", "coat", "vest", "skirt", "dress", "tunic", "gown"];

impl<'a> Hems<'a> {
    pub fn new(c: &'a Character) -> Hems<'a> {
        let ease = drape::at_ease(&c.body);
        let mv = |w: &W| { let m = drape::blend(w, &ease); (m.m, m.t) };
        let mut pairs = vec![];
        for (i, over) in c.pieces.iter().enumerate().filter(|(_, p)| OVER.contains(&p.name.as_str()) && matches!(p.mat, Mat::Cloth(_) | Mat::Leather(_))) {
            let up = posed(over, &mv);
            let top = tris(over, &up);
            for (j, under) in c.pieces.iter().enumerate().filter(|(j, p)| *j != i && (matches!(p.mat, Mat::Cloth(_)) && ["trousers", "jeans", "leggings", "shorts", "chinos", "joggers"].contains(&p.name.as_str()) || p.mat == Mat::Skin)) {
                let q = posed(under, &mv);
                let on: Vec<usize> = (0..q.len())
                    .filter(|&k| {
                        let y = q[k].y / c.body.marks.height;
                        if !(0.12..0.62).contains(&y) || legs(under.weights[k], c) < 0.3 { return false; }
                        let (m, _) = mv(&under.weights[k]);
                        let n = m * under.nrm[k];
                        let n = Vec3::new(n.x, 0.0, n.z).normalize_or_zero();
                        // (a centimetre above the edge and more: covered there, and a centimetre lower)
                        [0.0, 0.010].iter().all(|d| top.iter().any(|(t, _)| meets(q[k] - Vec3::Y * *d, n, t, 0.09).is_some()))
                    })
                    .collect();
                if !on.is_empty() { pairs.push((i, j, on)); }
            }
        }
        Hems { c, pairs }
    }

    /// For each pair the vertices that are out in a stance, and by how much the furthest, in metres.
    pub fn out(&self, mv: &Mv<'_>) -> Vec<(String, usize, usize, f32)> {
        self.pairs
            .iter()
            .map(|(i, j, on)| {
                let (over, under) = (&self.c.pieces[*i], &self.c.pieces[*j]);
                let up = tris(over, &posed(over, mv));
                let q = posed(under, mv);
                let (mut n_out, mut worst) = (0, 0.0f32);
                for &k in on {
                    let n = (mv(&under.weights[k]).0 * under.nrm[k]).normalize_or_zero();
                    // (cloth of the same side only: not the other leg's)
                    let same: Vec<&[Vec3; 3]> = up.iter().filter(|(_, m)| m.dot(n) > 0.2).map(|x| &x.0).collect();
                    if same.iter().any(|t| meets(q[k], n, t, 0.12).is_some()) { continue; }
                    if let Some(d) = same.iter().filter_map(|t| meets(q[k], -n, t, 0.06)).min_by(f32::total_cmp) && d > 0.002 {
                        n_out += 1;
                        worst = worst.max(d);
                    }
                }
                (format!("{} through {}", under.name, over.name), on.len(), n_out, worst)
            })
            .collect()
    }
}

fn legs(w: W, c: &Character) -> f32 {
    (0..w.n as usize).filter(|&i| { let n = &c.body.bones[w.b[i] as usize].name; n.contains("thigh") || n.contains("calf") }).map(|i| w.w[i]).sum()
}
