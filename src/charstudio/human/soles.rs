//! Soles and laces for the packed shoes: their pictures are tinted in one colour, a rubber sole and white laces are not.

use super::rig::sstep;
use super::trim::{Bit, Spot};
use super::Piece;
use glam::{Vec2, Vec3};

/// The outline of points seen from above, anticlockwise.
fn outline(mut q: Vec<Vec2>) -> Vec<Vec2> {
    q.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let half = |q: &mut dyn Iterator<Item = Vec2>| {
        let mut o: Vec<Vec2> = vec![];
        for p in q {
            while o.len() > 1 && (o[o.len() - 1] - o[o.len() - 2]).perp_dot(p - o[o.len() - 2]) <= 0.0 {
                o.pop();
            }
            o.push(p);
        }
        o.pop();
        o
    };
    let mut o = half(&mut q.iter().copied());
    o.extend(half(&mut q.iter().rev().copied()));
    o
}

/// `n` places evenly along a closed line, its corners rounded off a little.
fn even(h: &[Vec2], n: usize) -> Vec<Vec2> {
    let len: Vec<f32> = (0..h.len()).map(|i| h[i].distance(h[(i + 1) % h.len()])).collect();
    let step = len.iter().sum::<f32>() / n as f32;
    let (mut i, mut past) = (0, 0.0);
    let mut o: Vec<Vec2> = (0..n)
        .map(|k| {
            let t = k as f32 * step;
            while i + 1 < h.len() && past + len[i] < t {
                past += len[i];
                i += 1;
            }
            h[i].lerp(h[(i + 1) % h.len()], ((t - past) / len[i].max(1e-6)).min(1.0))
        })
        .collect();
    for _ in 0..if n > 20 { 2 } else { 1 } {
        o = (0..n).map(|i| (o[(i + n - 1) % n] + o[i] * 2.0 + o[(i + 1) % n]) / 4.0).collect();
    }
    o
}

/// The soles of a pair of shoes, `thick` times as thick as a sneaker's, and its laces.
pub fn under(shoe: &Piece, fine: bool, thick: f32, laces: bool) -> Bit {
    let mut b = Bit::default();
    for side in [1.0f32, -1.0] {
        one(shoe, side, fine, thick, laces, &mut b);
    }
    b
}

fn one(shoe: &Piece, side: f32, fine: bool, thick: f32, laces: bool, out: &mut Bit) {
    let mine: Vec<usize> = (0..shoe.pos.len()).filter(|&i| shoe.pos[i].x * side > 0.0).collect();
    if mine.len() < 20 {
        return;
    }
    let flat = |p: Vec3| Vec2::new(p.x, p.z);
    // which way it points: the longer axis of its outline
    let mid = mine.iter().map(|&i| flat(shoe.pos[i])).sum::<Vec2>() / mine.len() as f32;
    let (mut xx, mut xz, mut zz) = (0.0, 0.0, 0.0);
    for &i in &mine {
        let d = flat(shoe.pos[i]) - mid;
        (xx, xz, zz) = (xx + d.x * d.x, xz + d.x * d.y, zz + d.y * d.y);
    }
    let turn = 0.5 * (2.0 * xz).atan2(xx - zz);
    let ahead = Vec2::new(turn.cos(), turn.sin());
    let ahead = if ahead.y < 0.0 { -ahead } else { ahead };
    let across = Vec2::new(ahead.y, -ahead.x);
    let along = |p: Vec3| (flat(p) - mid).dot(ahead);
    let (heel, toe) = mine.iter().fold((f32::MAX, f32::MIN), |(a, b), &i| (a.min(along(shoe.pos[i])), b.max(along(shoe.pos[i]))));
    let long = (toe - heel).max(1e-3);
    let ground = mine.iter().map(|&i| shoe.pos[i].y).fold(f32::MAX, f32::min);
    // (in the shoe's own frame: from the heel forward, and across)
    let own = |p: Vec3| Vec2::new(along(p) - heel, (flat(p) - mid).dot(across));
    let back = |q: Vec2, y: f32| {
        let f = mid + ahead * (q.x + heel) + across * q.y;
        Vec3::new(f.x, ground + y, f.y)
    };
    let spot = |p: Vec3| {
        let i = mine.iter().copied().min_by(|&a, &b| shoe.pos[a].distance_squared(p).total_cmp(&shoe.pos[b].distance_squared(p))).unwrap_or(0);
        Spot { p, n: Vec3::Y, w: shoe.weights[i], r: shoe.refs[i], rw: shoe.ref_w[i] }
    };
    let low: Vec<Vec2> = mine
        .iter()
        .map(|&i| shoe.pos[i])
        .filter(|p| p.y - ground < (0.10 + 0.16 * (1.0 - own(*p).x / long / 0.35).clamp(0.0, 1.0)) * long)
        .map(own)
        .collect();
    if low.len() < 8 {
        return;
    }
    let n = if fine { 26 } else { 16 };
    let edge = even(&outline(low), n);
    // --- the sole: a band from under the shoe up its side, thicker under the heel, lifting at the toe
    let rows: &[(f32, f32, f32)] = if fine { &[(-0.012, 0.0, -0.006), (0.010, 0.0, 0.006), (0.013, 0.9, -0.004), (-0.012, 1.0, 0.0)] } else { &[(0.006, 0.0, -0.004), (0.012, 0.9, 0.0), (-0.012, 1.0, 0.0)] };
    let first = out.pos.len() as u32;
    for &(wide, up, more) in rows {
        for i in 0..n {
            let along = edge[(i + 1) % n] - edge[(i + n - 1) % n];
            let o = Vec2::new(along.y, -along.x).normalize_or_zero();
            let x = edge[i].x / long;
            let lift = 0.022 * sstep(0.75, 1.0, x);
            let top = (0.098 - 0.030 * sstep(0.2, 0.5, x) + 0.026 * sstep(0.85, 1.0, x)) * thick;
            let p = back(edge[i] + o * wide * long, (lift + (top - lift).max(0.01) * up + more) * long);
            out.push(p, [i as f32 / n as f32 * 6.0, up * 0.3], &spot(p), if up > 0.5 { 1.0 } else { 0.75 });
        }
    }
    let n = n as u32;
    for r in 0..rows.len() as u32 - 1 {
        for i in 0..n {
            let j = (i + 1) % n;
            let (a, b, c, d) = (first + r * n + i, first + r * n + j, first + (r + 1) * n + i, first + (r + 1) * n + j);
            out.tris.extend([[a, c, b], [b, c, d]]);
        }
    }
    // (facing out, whichever way the outline ran)
    let faces: f32 = out.tris[out.tris.len() - 2 * n as usize * (rows.len() - 1)..]
        .iter()
        .map(|t| {
            let p = t.map(|i| out.pos[i as usize]);
            let c = back(Vec2::new(long * 0.5, 0.0), 0.0);
            let m = (p[0] + p[1] + p[2]) / 3.0 - c;
            (p[1] - p[0]).cross(p[2] - p[0]).dot(Vec3::new(m.x, 0.0, m.z))
        })
        .sum();
    if faces < 0.0 {
        let from = out.tris.len() - 2 * (n as usize) * (rows.len() - 1);
        out.tris[from..].iter_mut().for_each(|t| t.swap(1, 2));
    }
    if !laces {
        return;
    }
    // --- laces: crossed from the tongue down over the instep
    let flats: Vec<([Vec2; 3], [f32; 3])> = shoe
        .tris
        .iter()
        .map(|t| t.map(|i| shoe.pos[i as usize]))
        .filter(|t| t[0].x * side > 0.0)
        .map(|t| (t.map(own), t.map(|p| p.y - ground)))
        .collect();
    let height = |q: Vec2| {
        flats
            .iter()
            .filter_map(|(t, y)| {
                let d = (t[1] - t[0]).perp_dot(t[2] - t[0]);
                if d.abs() < 1e-10 {
                    return None;
                }
                let (u, v) = ((q - t[0]).perp_dot(t[2] - t[0]) / d, (t[1] - t[0]).perp_dot(q - t[0]) / d);
                (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then(|| y[0] + (y[1] - y[0]) * u + (y[2] - y[0]) * v)
            })
            .fold(None, |a: Option<f32>, y| Some(a.map_or(y, |a| a.max(y))))
    };
    let mut over: Vec<f32> = mine.iter().map(|&i| own(shoe.pos[i]).y).collect();
    over.sort_by(f32::total_cmp);
    let line = over[over.len() / 2];
    // (the tongue is the highest place on the middle line, between the heel and the toes)
    let Some((_, tongue)) = (30..80).filter_map(|i| height(Vec2::new(i as f32 / 100.0 * long, line)).map(|y| (y, i as f32 / 100.0 * long))).max_by(|a, b| a.0.total_cmp(&b.0)) else {
        return;
    };
    const RUNGS: usize = 5;
    for r in 0..RUNGS {
        let at = tongue + (0.045 + 0.050 * r as f32) * long;
        let half = (0.105 - 0.007 * r as f32) * long;
        for s in [1.0f32, -1.0] {
            let base = out.pos.len() as u32;
            let mut rows = 0;
            for k in 0..5 {
                let z = k as f32 / 4.0 * 2.0 - 1.0;
                let q = Vec2::new(at + s * z * 0.022 * long, line + z * half);
                let Some(y) = height(q) else { continue };
                // (its ends go into the eyelets; one of the two lies over the other)
                let up = if k == 0 || k == 4 { 0.0025 } else { 0.010 + if s > 0.0 { 0.005 * (1.0 - z * z) } else { 0.0 } };
                for (o, more) in [(-0.011, 0.0), (0.0, 0.006), (0.011, 0.0)] {
                    let p = back(q + Vec2::new(o * long, 0.0), y + (up + more) * long);
                    out.push(p, [z * 0.4, o * 10.0], &spot(p), 0.95);
                }
                rows += 1;
            }
            for k in 1..rows {
                for w in 0..2 {
                    let i = base + (k - 1) * 3 + w;
                    for t in [[i, i + 3, i + 1], [i + 1, i + 3, i + 4]] {
                        let p = t.map(|i| out.pos[i as usize]);
                        out.tris.push(if (p[1] - p[0]).cross(p[2] - p[0]).y < 0.0 { [t[0], t[2], t[1]] } else { t });
                    }
                }
            }
        }
    }
}
