//! Hats made here: turned ones (top hat, bowler, straw hat) and soft ones (coif, bonnet, headscarf, beanie, flat cap).

use super::cut::{Cloth, Cv};
use super::fabric::Stuff;
use super::garments::stuff_of;
use super::pack::pack;
use super::profile::{Garment, Resolved};
use super::rig::{sstep, W};
use super::tailor;
use super::wear::Wardrobe;
use super::{Mat, Piece};
use glam::Vec3;
use std::f32::consts::TAU;

/// The head at the height a hat sits: how far it reaches in each direction (base dm height `y`, tilted back a little).
fn ring(ward: &Wardrobe, y: f32, n: usize) -> (Vec3, Vec<f32>) {
    let p = pack();
    let b = ward.body;
    let u = b.unit;
    let head = b.at("head");
    let pts: Vec<Vec3> = (0..p.base.len()).filter(|&i| !p.ring[i].is_empty()).filter(|&i| { let q = p.base[i]; (q.y - 0.12 * q.z - y).abs() < 0.16 && q.x.abs() < 0.86 }).map(|i| b.v[i]).collect();
    let mid_y = pts.iter().map(|q| q.y).sum::<f32>() / pts.len().max(1) as f32;
    let (lo, hi) = pts.iter().fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q.z), a.1.max(q.z)));
    let c = Vec3::new(head.x, mid_y, (lo + hi) * 0.5);
    let mut r = vec![0.0f32; n];
    for q in &pts {
        let i = ((q.x.atan2(q.z - c.z) / TAU + 1.0) * n as f32) as usize % n;
        r[i] = r[i].max((q.x - c.x).hypot(q.z - c.z));
    }
    for _ in 0..n {
        let o = r.clone();
        for i in 0..n {
            if o[i] == 0.0 {
                r[i] = o[(i + 1) % n].max(o[(i + n - 1) % n]);
            }
        }
    }
    for _ in 0..6 {
        let o = r.clone();
        for i in 0..n {
            r[i] = o[i].max(0.5 * o[i] + 0.25 * (o[(i + 1) % n] + o[(i + n - 1) % n]));
        }
    }
    (c, r.iter().map(|x| x + 0.05 * u).collect())
}

pub fn make(ward: &mut Wardrobe, g: &Garment, k: &str, r: &Resolved, small: bool) -> (Piece, Vec<Piece>, Vec<bool>) {
    let turned = matches!(k, "top_hat" | "bowler" | "straw_hat");
    let b = ward.body;
    let u = b.unit;
    let p = pack();
    let head = W::one(b.bone("head"));
    let usual = match k {
        "beanie" => "knit",
        "straw_hat" | "coif" | "bonnet" | "headscarf" => "linen",
        _ => "wool",
    };
    let stuff = Stuff { span: [0.1, 0.1], ..stuff_of(g, usual, &tailor::LONG) };
    let mut piece = Piece::new(if turned { "hat_round" } else { "hat" }, Mat::Cloth("hat".into()));
    piece.tint = g.color;
    piece.stuff = Some(stuff);
    let mut extra = vec![];
    let base = if turned { 7.86 } else { 7.62 };
    if turned {
        let n = if small { 48 } else { 20 };
        let (c, rad) = ring(ward, base, n);
        // (out from the head, how much of the head's own outline, height), from inside the band out and over the top
        let rows: Vec<(f32, f32, f32)> = match k {
            "top_hat" => vec![(0.0, 1.0, -0.06), (0.10, 1.0, -0.06), (0.36, 1.0, -0.10), (0.48, 1.0, -0.05), (0.50, 1.0, 0.00), (0.46, 1.0, -0.01), (0.12, 1.0, 0.0), (0.03, 1.0, 0.03), (0.03, 1.0, 0.26), (0.00, 1.0, 0.8), (0.03, 1.0, 1.30), (0.05, 1.0, 1.36), (0.0, 0.94, 1.39), (0.0, 0.5, 1.39), (0.0, 0.0, 1.39)],
            "bowler" => vec![(0.0, 1.0, -0.06), (0.10, 1.0, -0.06), (0.36, 1.0, -0.04), (0.47, 1.0, 0.05), (0.49, 1.0, 0.10), (0.44, 1.0, 0.06), (0.12, 1.0, 0.0), (0.04, 1.0, 0.03), (0.05, 1.0, 0.30), (0.03, 0.98, 0.60), (0.0, 0.90, 0.88), (0.0, 0.70, 1.06), (0.0, 0.40, 1.15), (0.0, 0.0, 1.18)],
            _ => vec![(0.0, 1.0, -0.05), (0.10, 1.0, -0.05), (0.60, 1.0, -0.12), (1.00, 1.0, -0.20), (1.02, 1.0, -0.18), (0.60, 1.0, -0.08), (0.12, 1.0, 0.0), (0.04, 1.0, 0.03), (0.04, 1.0, 0.40), (0.0, 0.94, 0.78), (0.0, 0.72, 0.95), (0.0, 0.35, 1.02), (0.0, 0.0, 1.03)],
        };
        let tilt = |q: Vec3| q + Vec3::Y * ((q.z - c.z) * 0.10);
        let mut run = 0.0;
        for (j, &(out, k0, y)) in rows.iter().enumerate() {
            if j > 0 {
                let o = rows[j - 1];
                run += ((out - o.0) + (k0 - o.1) * 0.8).hypot(y - o.2);
            }
            for i in 0..=n {
                let a = i as f32 / n as f32 * TAU;
                let r = rad[i % n] * k0 + out * u;
                piece.pos.push(tilt(Vec3::new(c.x + a.sin() * r, c.y + y * u, c.z + a.cos() * r)));
                piece.uv.push([i as f32 / n as f32 * 6.0, run]);
                piece.weights.push(head);
                piece.occl.push(if j < 2 { 0.4 } else if j < 4 { 0.7 } else { 1.0 });
            }
        }
        let w = n as u32 + 1;
        for j in 0..rows.len() as u32 - 1 {
            for i in 0..n as u32 {
                let (a, d) = (j * w + i, (j + 1) * w + i);
                piece.tris.extend([[a, a + 1, d], [a + 1, d + 1, d]]);
            }
        }
        // (seams round the hat are welded for the normals: one ring of vertices is there twice)
        let weld: Vec<[u32; 3]> = piece.tris.iter().map(|t| t.map(|i| if i % w == w - 1 { i - (w - 1) } else { i })).collect();
        let nn = super::mesh_normals(&piece.pos, &weld);
        piece.nrm = (0..piece.pos.len() as u32).map(|i| nn[if i % w == w - 1 { i - (w - 1) } else { i } as usize]).collect();
        if small {
            // the ribbon
            let mut h = piece.clone();
            h.name = "hat_band".into();
            h.tint = if k == "straw_hat" { g.pattern_color } else { g.color.map(|x| x * 0.4) };
            h.stuff = Some(Stuff { kind: 8, pattern: 0, ..stuff });
            let s = 7 * w;
            h.pos = (0..2 * w).map(|i| { let q = piece.pos[(s + i % w) as usize]; let o = (q - c) * Vec3::new(1.0, 0.0, 1.0); q + o.normalize_or_zero() * 0.0022 + Vec3::Y * if i >= w { 0.028 } else { 0.0 } }).collect();
            h.nrm = h.pos.iter().map(|q| ((*q - c) * Vec3::new(1.0, 0.0, 1.0)).normalize_or(Vec3::Z)).collect();
            h.uv = (0..2 * w).map(|i| [(i % w) as f32 * 0.12, (i / w) as f32 * 0.28]).collect();
            h.weights = vec![head; 2 * w as usize];
            h.occl.clear();
            h.tris = (0..n as u32).flat_map(|i| [[i, i + 1, w + i], [i + 1, w + i + 1, w + i]]).collect();
            finish(&mut h, ward);
            extra.push(h);
        }
        finish(&mut piece, ward);
    } else {
        // --- soft: the scalp's own surface, lifted
        let edge = move |q: Vec3| -> f32 {
            match k {
                // (above the brow, over the ears, down to the nape)
                "beanie" => q.y - 0.10 * q.z - 7.36 + 0.10 * sstep(0.2, -0.6, q.z),
                "flat_cap" => q.y - 0.16 * q.z - 7.54,
                "coif" | "headscarf" | "bonnet" => (q.y - 6.55 + 0.75 * sstep(0.0, -0.5, q.z)).min(0.62 - q.z + 0.42 * (q.y - 7.45)),
                _ => q.y - 7.7,
            }
        };
        let mut c = Cloth::from_skin(b, |q| if q.y > 5.9 && q.x.abs() < 1.1 { edge(q) } else { -1.0 });
        c.refine(if small { 0.011 } else { 0.03 });
        c.trim(|v| edge(v.b));
        let puff = |v: &Cv| -> f32 {
            let up = sstep(7.6, 8.4, v.b.y);
            match k {
                "beanie" => 0.13 + 0.06 * (1.0 - sstep(0.34, 0.40, edge(v.b))) + 0.16 * up * sstep(0.6, -0.6, v.b.z),
                "flat_cap" => 0.10 + 0.22 * sstep(7.75, 8.05, v.b.y) * (1.0 - 0.6 * up) + 0.05 * v.b.z.max(0.0),
                "bonnet" => 0.16 + 0.20 * sstep(0.2, -0.8, v.b.z),
                "headscarf" => 0.12 + 0.05 * sstep(0.0, -0.9, v.b.z),
                _ => 0.11 + 0.10 * sstep(0.1, -0.8, v.b.z),
            }
        };
        let nrm: Vec<Vec3> = c.v.iter().map(|v| (0..3).map(|j| ward.nrm[v.r[j] as usize] * v.w[j]).sum::<Vec3>().normalize_or(Vec3::Y)).collect();
        for i in 0..c.v.len() {
            let d = puff(&c.v[i]) * u;
            // (ears flat under it)
            c.v[i].p += nrm[i] * d;
        }
        let near = c.near();
        let mut rim = vec![false; c.v.len()];
        c.loops().iter().flatten().for_each(|&i| rim[i as usize] = true);
        for _ in 0..24 {
            let o: Vec<Vec3> = c.v.iter().map(|v| v.p).collect();
            for i in 0..o.len() {
                let m = near[i].iter().filter(|&&j| !rim[i] || rim[j as usize]).map(|&j| o[j as usize]).fold((Vec3::ZERO, 0.0), |a, q| (a.0 + q, a.1 + 1.0));
                if m.1 > 0.0 {
                    let q = o[i].lerp(m.0 / m.1, 0.6);
                    let s: Vec3 = (0..3).map(|j| b.v[c.v[i].r[j] as usize] * c.v[i].w[j]).sum();
                    let low = (q - s).dot(nrm[i]);
                    c.v[i].p = q + nrm[i] * (0.05 * u - low).max(0.0);
                }
            }
        }
        let ws = vec![head; c.v.len()];
        let mut m = tailor::Made { touch: vec![None; c.v.len()], ws, cover: vec![], cloth: c };
        super::trim::hem(&mut m, 0.0028, 0.012);
        let n = m.cloth.normals();
        for (i, v) in m.cloth.v.iter().enumerate() {
            piece.pos.push(v.p);
            piece.nrm.push(n[i]);
            // (laid out round the head; upwards from the edge)
            piece.uv.push([(v.b.x).atan2(v.b.z) * 0.85, -v.b.y]);
            piece.weights.push(head);
            piece.refs.push(v.r);
            piece.ref_w.push(v.w);
        }
        piece.tris = m.cloth.tris.clone();
        // (where the layout wraps at the back, vertices are doubled)
        for t in 0..piece.tris.len() {
            let q = piece.tris[t];
            let x = q.map(|i| piece.uv[i as usize][0]);
            if x.iter().fold(f32::MIN, |a, b| a.max(*b)) - x.iter().fold(f32::MAX, |a, b| a.min(*b)) > 2.0 {
                for (j, &i) in q.iter().enumerate() {
                    if x[j] < 0.0 {
                        let i = i as usize;
                        piece.pos.push(piece.pos[i]);
                        piece.nrm.push(piece.nrm[i]);
                        piece.uv.push([x[j] + 0.85 * TAU, piece.uv[i][1]]);
                        piece.weights.push(head);
                        piece.refs.push(piece.refs[i]);
                        piece.ref_w.push(piece.ref_w[i]);
                        piece.tris[t][j] = piece.pos.len() as u32 - 1;
                    }
                }
            }
        }
        piece.bound = (0..piece.pos.len()).map(|i| i.min(65535) as u16).collect();
        if matches!(k, "flat_cap" | "bonnet") {
            // a stiffened peak in front, or a brim that frames the face
            let n = if small { 24 } else { 8 };
            let (c, rad) = ring(ward, if k == "flat_cap" { 7.62 } else { 7.55 }, 64);
            let half = if k == "flat_cap" { 1.05f32 } else { 1.75 };
            let mut h = Piece::new("hat_peak", Mat::Cloth("hat".into()));
            h.tint = g.color;
            h.stuff = Some(stuff);
            for i in 0..=n {
                let s = i as f32 / n as f32 * 2.0 - 1.0;
                let a = s * half;
                let r = rad[((a / TAU + 1.0) * 64.0) as usize % 64];
                let edge = 1.0 - s.abs().powi(3);
                for (j, (f, up)) in [(0.0f32, 0.004f32), (0.35, 0.0045), (0.7, 0.004), (1.0, 0.0015), (1.0, -0.0015), (0.5, -0.004), (0.0, -0.004)].iter().enumerate() {
                    let q = if k == "flat_cap" {
                        // (its inner edge is sewn in under the cap, so nothing shows between the two)
                        let out = -0.02 + 0.51 * edge * f;
                        let tuck = 0.13 * (1.0 - f / 0.35).max(0.0);
                        Vec3::new(c.x + a.sin() * (r + out * u), c.y + (0.04 + tuck - 0.16 * f * edge) * u - 0.10 * s * s * u, c.z + a.cos() * (r + out * u))
                    } else {
                        // (up over the forehead and down past the cheeks)
                        let t = s * 2.15;
                        let w = 0.90 + 0.38 * f * (0.5 + 0.5 * edge);
                        Vec3::new(c.x + t.sin() * w * u * 0.92, c.y - 0.05 * u + t.cos() * w * u * 1.02, c.z + (0.30 + 0.55 * f * edge) * u)
                    };
                    h.pos.push(q + Vec3::Y * *up);
                    h.uv.push([s * 1.6, *f * 0.6 + j as f32 * 0.02]);
                    h.weights.push(head);
                }
            }
            for i in 0..n as u32 {
                for j in 0..6u32 {
                    let (a, d) = (i * 7 + j, (i + 1) * 7 + j);
                    h.tris.extend([[a, a + 1, d], [a + 1, d + 1, d]]);
                }
            }
            if k == "bonnet" {
                h.tris.iter_mut().for_each(|t| t.swap(1, 2));
            }
            h.nrm = super::mesh_normals(&h.pos, &h.tris);
            finish(&mut h, ward);
            extra.push(h);
        }
        finish(&mut piece, ward);
    }
    // --- the scalp under it
    let line = move |q: Vec3| if turned { q.y - 0.12 * q.z - base } else if matches!(k, "coif" | "headscarf" | "bonnet") { (q.y - 6.7).min(0.42 - q.z + 0.42 * (q.y - 7.45)) } else { q.y - 0.12 * q.z - if k == "beanie" { 7.48 } else { 7.60 } };
    let cover: Vec<bool> = (0..p.base.len()).map(|i| !p.ring[i].is_empty() && p.base[i].x.abs() < 1.1 && p.base[i].y > 6.2 && line(p.base[i]) > 0.0).collect();
    for i in 0..cover.len() {
        if cover[i] {
            ward.out[i] = ward.out[i].max(if turned { 0.045 } else { 0.10 } * u);
        }
    }
    let deep = ward.inside(&cover, 1);
    for (a, d) in ward.covered.iter_mut().zip(deep) {
        *a |= d;
    }
    let _ = r;
    (piece, extra, cover)
}

/// What a piece made without the skin needs all the same: the skin vertex each of its vertices follows.
fn finish(p: &mut Piece, ward: &Wardrobe) {
    if p.refs.len() != p.pos.len() {
        let k = pack();
        let top = (0..k.base.len()).filter(|&i| !k.ring[i].is_empty()).max_by(|&a, &b| ward.body.v[a].y.total_cmp(&ward.body.v[b].y)).unwrap_or(0) as u16;
        p.refs = vec![[top; 3]; p.pos.len()];
        p.ref_w = vec![[1.0, 0.0, 0.0]; p.pos.len()];
    }
    p.bound = (0..p.pos.len()).map(|i| i.min(65535) as u16).collect();
}
