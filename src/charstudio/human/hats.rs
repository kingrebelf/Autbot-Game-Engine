//! Hats made here: turned ones (top hat, bowler, straw hat, caps, beanie) and soft ones (coif, bonnet, headscarf).

use super::cut::{Cloth, Cv};
use super::fabric::Stuff;
use super::garments::stuff_of;
use super::pack::pack;
use super::profile::{Garment, Resolved};
use super::rig::{sstep, W};
use super::tailor;
use super::wear::Wardrobe;
use super::{Mat, Piece};
use glam::{Quat, Vec3};
use std::f32::consts::TAU;

/// The head at the height a hat sits: how far it reaches in each direction (base dm height `y`, tilted back a little).
/// Measured round `about`, or else round its own middle.
fn ring(ward: &Wardrobe, y: f32, n: usize, about: Option<Vec3>) -> (Vec3, Vec<f32>) {
    let p = pack();
    let b = ward.body;
    let u = b.unit;
    let head = b.at("head");
    let pts: Vec<Vec3> = (0..p.base.len()).filter(|&i| !p.ring[i].is_empty()).filter(|&i| { let q = p.base[i]; (q.y - 0.12 * q.z - y).abs() < 0.16 && q.x.abs() < 0.86 }).map(|i| b.v[i]).collect();
    let mid_y = pts.iter().map(|q| q.y).sum::<f32>() / pts.len().max(1) as f32;
    let (lo, hi) = pts.iter().fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q.z), a.1.max(q.z)));
    let c = about.unwrap_or(Vec3::new(head.x, mid_y, (lo + hi) * 0.5));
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
    let turned = matches!(k, "top_hat" | "bowler" | "straw_hat" | "cap" | "flat_cap" | "beanie" | "police_cap" | "hardhat");
    let close = matches!(k, "cap" | "flat_cap" | "beanie" | "police_cap" | "hardhat");
    let b = ward.body;
    let u = b.unit;
    let p = pack();
    let head = W::one(b.bone("head"));
    let usual = match k {
        "beanie" => "knit",
        "cap" | "police_cap" => "twill",
        "straw_hat" | "coif" | "bonnet" | "headscarf" => "linen",
        _ => "wool",
    };
    let stuff = Stuff { span: [0.1, 0.1], ..stuff_of(g, usual, &tailor::LONG) };
    let mut piece = Piece::new(if turned { "hat_round" } else { "hat" }, Mat::Cloth("hat".into()));
    piece.tint = g.color;
    piece.stuff = Some(stuff);
    if k == "hardhat" {
        piece.mat = Mat::Plain("hardhat".into(), 0.35);
        piece.stuff = None;
    }
    let mut extra = vec![];
    let base = if k == "beanie" { 7.45 } else if close { 7.60 } else { 7.86 };
    if turned {
        let n = if small { 48 } else { 20 };
        let (c, rad) = ring(ward, base, n, None);
        // (out from the head, how much of the head's own outline, height), from inside the band out and over the top
        // (how high the skull stands over the band)
        let top = (0..p.base.len()).filter(|&i| !p.ring[i].is_empty()).map(|i| b.v[i].y).fold(f32::MIN, f32::max);
        let h = (top - c.y) / u;
        let rows: Vec<(f32, f32, f32)> = match k {
            // (a low band, a front that stands up, a round crown)
            "cap" => vec![(0.0, 1.0, 0.03), (0.02, 1.0, -0.03), (0.04, 1.0, -0.03), (0.05, 1.0, 0.03), (0.05, 1.0, h * 0.25), (0.05, 0.99, h * 0.45), (0.04, 0.95, h * 0.64), (0.03, 0.85, h * 0.81), (0.01, 0.68, h * 0.95), (0.0, 0.46, h + 0.04), (0.0, 0.22, h + 0.09), (0.0, 0.0, h + 0.10)],
            // (wide and low, fuller than the head)
            "flat_cap" => vec![(0.0, 1.0, 0.03), (0.02, 1.0, -0.03), (0.04, 1.0, -0.03), (0.06, 1.0, 0.04), (0.14, 1.0, h * 0.20), (0.18, 1.0, h * 0.38), (0.15, 0.99, h * 0.56), (0.08, 0.92, h * 0.74), (0.02, 0.76, h * 0.90), (0.0, 0.52, h + 0.02), (0.0, 0.26, h + 0.06), (0.0, 0.0, h + 0.07)],
            // (a stiff band, a crown that stands out all round and is flat on top)
            "police_cap" => vec![(0.0, 1.0, 0.03), (0.02, 1.0, -0.03), (0.04, 1.0, -0.03), (0.05, 1.0, 0.02), (0.05, 1.0, 0.36), (0.09, 1.0, 0.40), (0.24, 1.0, h * 0.72), (0.30, 1.0, h * 0.86), (0.29, 1.0, h * 0.94), (0.20, 1.0, h + 0.02), (0.06, 0.80, h + 0.06), (0.0, 0.40, h + 0.08), (0.0, 0.0, h + 0.08)],
            // (a shell that stands off the head, with a gutter of a brim)
            "hardhat" => vec![(0.02, 1.0, 0.05), (0.10, 1.0, -0.02), (0.26, 1.0, -0.06), (0.28, 1.0, -0.04), (0.26, 1.0, -0.02), (0.15, 1.0, 0.04), (0.14, 1.0, h * 0.25), (0.13, 1.0, h * 0.45), (0.12, 0.95, h * 0.68), (0.09, 0.84, h * 0.90), (0.05, 0.66, h + 0.08), (0.02, 0.36, h + 0.20), (0.0, 0.0, h + 0.24)],
            // (a cuff turned up, and a loose crown)
            "beanie" => vec![(0.0, 1.0, 0.03), (0.01, 1.0, -0.03), (0.06, 1.0, -0.03), (0.09, 1.0, 0.02), (0.10, 1.0, 0.18), (0.08, 1.0, 0.33), (0.045, 1.0, 0.345), (0.05, 1.0, h * 0.52), (0.05, 0.95, h * 0.70), (0.04, 0.83, h * 0.87), (0.02, 0.64, h + 0.03), (0.0, 0.36, h + 0.13), (0.0, 0.0, h + 0.16)],
            "top_hat" => vec![(0.0, 1.0, -0.06), (0.10, 1.0, -0.06), (0.36, 1.0, -0.10), (0.48, 1.0, -0.05), (0.50, 1.0, 0.00), (0.46, 1.0, -0.01), (0.12, 1.0, 0.0), (0.03, 1.0, 0.03), (0.03, 1.0, 0.26), (0.00, 1.0, 0.8), (0.03, 1.0, 1.30), (0.05, 1.0, 1.36), (0.0, 0.94, 1.39), (0.0, 0.5, 1.39), (0.0, 0.0, 1.39)],
            "bowler" => vec![(0.0, 1.0, -0.06), (0.10, 1.0, -0.06), (0.36, 1.0, -0.04), (0.47, 1.0, 0.05), (0.49, 1.0, 0.10), (0.44, 1.0, 0.06), (0.12, 1.0, 0.0), (0.04, 1.0, 0.03), (0.05, 1.0, 0.30), (0.03, 0.98, 0.60), (0.0, 0.90, 0.88), (0.0, 0.70, 1.06), (0.0, 0.40, 1.15), (0.0, 0.0, 1.18)],
            _ => vec![(0.0, 1.0, -0.05), (0.10, 1.0, -0.05), (0.60, 1.0, -0.12), (1.00, 1.0, -0.20), (1.02, 1.0, -0.18), (0.60, 1.0, -0.08), (0.12, 1.0, 0.0), (0.04, 1.0, 0.03), (0.04, 1.0, 0.40), (0.0, 0.94, 0.78), (0.0, 0.72, 0.95), (0.0, 0.35, 1.02), (0.0, 0.0, 1.03)],
        };
        let tilt = |q: Vec3| q + Vec3::Y * ((q.z - c.z) * 0.10);
        // (a close cap keeps clear of the skull all the way up)
        let skull: Vec<Option<Vec<f32>>> = rows.iter().map(|&(_, k0, y)| (close && y > 0.1 && k0 > 0.4 && y < h - 0.12).then(|| ring(ward, base + y, n, Some(c)).1)).collect();
        let mut run = 0.0;
        for (j, &(out, k0, y)) in rows.iter().enumerate() {
            if j > 0 {
                let o = rows[j - 1];
                run += ((out - o.0) + (k0 - o.1) * 0.8).hypot(y - o.2);
            }
            for i in 0..=n {
                let a = i as f32 / n as f32 * TAU;
                let mut r = rad[i % n] * k0 + out * u;
                if let Some(s) = &skull[j] {
                    r = r.max(s[i % n] - 0.01 * u);
                }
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
        if matches!(k, "cap" | "flat_cap" | "police_cap" | "hardhat") {
            let mut h = peak(k, g, stuff, small, c, &rad, u, tilt);
            h.weights = vec![head; h.pos.len()];
            finish(&mut h, ward);
            extra.push(h);
        }
        if small && (!close || k == "police_cap") {
            // the ribbon
            let mut h = piece.clone();
            h.name = "hat_band".into();
            h.tint = if k == "straw_hat" { g.pattern_color } else if k == "police_cap" { [0.012, 0.012, 0.014] } else { g.color.map(|x| x * 0.4) };
            h.stuff = Some(Stuff { kind: 8, pattern: 0, ..stuff });
            let s = if k == "police_cap" { 3 * w } else { 7 * w };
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
                "coif" | "headscarf" | "bonnet" => (q.y - 6.55 + 0.75 * sstep(0.0, -0.5, q.z)).min(0.62 - q.z + 0.42 * (q.y - 7.45)),
                _ => q.y - 7.7,
            }
        };
        let mut c = Cloth::from_skin(b, |q| if q.y > 5.9 && q.x.abs() < 1.1 { edge(q) } else { -1.0 });
        c.refine(if small { 0.011 } else if k == "bonnet" { 0.03 } else { 0.02 });
        c.trim(|v| edge(v.b));
        let puff = |v: &Cv| -> f32 {
            match k {
                "bonnet" => 0.16 + 0.20 * sstep(0.2, -0.8, v.b.z),
                // (close to the hair along its edge: standing off, one saw the sky between the two, and a black gap below it)
                "headscarf" => 0.12 + 0.05 * sstep(0.0, -0.9, v.b.z) - 0.055 * sstep(0.30, 0.0, edge(v.b)) * sstep(6.9, 7.5, v.b.y),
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
        // (drawn tight all round, a kerchief and a coif were bald heads in beige)
        let falls = k == "headscarf";
        let add: Vec<f32> = c
            .v
            .iter()
            .map(|v| {
                let (q, turn) = (v.b, v.b.x.atan2(-v.b.z));
                let behind = sstep(0.25, -0.55, q.z);
                let low = sstep(7.45, 6.25, q.y);
                let band = 0.05 * (-((edge(q) - 0.14) / 0.10).powi(2)).exp();
                if falls {
                    let folds = (turn * 11.0 + 1.3 * (turn * 3.0 + 0.7).sin()).sin();
                    band + 0.022 * folds * behind + 0.022 * (1.0 - low) * (q.x * 8.0 + 2.0 * (q.z * 2.6).sin()).sin()
                } else {
                    // the seam from brow to nape, and the gathers it is drawn together in
                    0.045 * (-(q.x / 0.09).powi(2)).exp() + band + behind * low * 0.035 * (turn * 12.0).cos()
                }
            })
            .collect();
        if k != "bonnet" {
            for i in 0..c.v.len() {
                c.v[i].p += nrm[i].with_y(nrm[i].y.max(0.0)) * add[i] * u;
            }
        }
        if k != "bonnet" {
            // (ears pressed flat: drawn round each, the cloth was skin of another colour)
            let (mid, rad) = ring(ward, 7.95, 64, None);
            let most = (rad[16] + rad[48]) * 0.5 + 0.14 * u;
            for v in c.v.iter_mut().filter(|v| v.b.x.abs() > 0.7 && v.b.y < 8.0) {
                let x = v.p.x - mid.x;
                v.p.x = mid.x + x.signum() * x.abs().min(most);
            }
        }
        let ws = vec![head; c.v.len()];
        let mut m = tailor::Made { touch: vec![None; c.v.len()], ws, cover: vec![], cloth: c };
        super::trim::hem(&mut m, 0.0028, 0.012, false);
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
        if k == "bonnet" {
            // a stiffened brim that frames the face
            let n = if small { 24 } else { 8 };
            let (c, _) = ring(ward, 7.55, 64, None);
            let mut h = Piece::new("hat_peak", Mat::Cloth("hat".into()));
            h.tint = g.color;
            h.stuff = Some(stuff);
            for i in 0..=n {
                let s = i as f32 / n as f32 * 2.0 - 1.0;
                let edge = 1.0 - s.abs().powi(3);
                for (j, (f, up)) in SHEET.iter().enumerate() {
                    // (up over the forehead and down past the cheeks)
                    let t = s * 2.15;
                    let w = 0.90 + 0.38 * f * (0.5 + 0.5 * edge);
                    let q = Vec3::new(c.x + t.sin() * w * u * 0.92, c.y - 0.05 * u + t.cos() * w * u * 1.02, c.z + (0.30 + 0.55 * f * edge) * u);
                    h.pos.push(q + Vec3::Y * *up);
                    h.uv.push([s * 1.6, *f * 0.6 + j as f32 * 0.02]);
                    h.weights.push(head);
                }
            }
            sheet_tris(&mut h, n, true);
            finish(&mut h, ward);
            extra.push(h);
        }
        if falls {
            let cap = std::mem::take(&mut piece.pos);
            extra.push(fall(ward, g, stuff, small, &cap, (r.seed ^ (r.seed >> 9)) as u32));
            piece.pos = cap;
        }
        finish(&mut piece, ward);
    }
    // --- the scalp under it
    let line = move |q: Vec3| if turned { q.y - 0.12 * q.z - base } else if matches!(k, "coif" | "headscarf" | "bonnet") { (q.y - 6.7).min(0.42 - q.z + 0.42 * (q.y - 7.45)) } else { q.y - 0.12 * q.z - 7.75 };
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

/// The part of a kerchief that lies over the crown (`cap`: the cloth drawn round the head) and falls over the neck to the shoulders, in folds.
fn fall(ward: &mut Wardrobe, g: &Garment, stuff: Stuff, small: bool, cap: &[Vec3], seed: u32) -> Piece {
    ward.stand();
    let b = ward.body;
    let u = b.unit;
    let form = ward.form();
    let (n, rows) = if small { (56usize, 26usize) } else { (20, 11) };
    let (c, _) = ring(ward, 7.55, 64, None);
    // (how far the head and what is round it reach that way; the ears smoothed over)
    let reach = |d: Vec3| {
        let (r, w) = cap.iter().fold((0.0, 1e-9), |a, q| {
            let o = *q - c;
            let k = ((o.normalize_or_zero().dot(d) - 1.0) * 60.0).exp();
            (a.0 + o.length() * k, a.1 + k)
        });
        r / w
    };
    let (head, trunk) = (b.bone("head"), b.bone("spine_03"));
    let mut h = Piece::new("hat_fall", Mat::Cloth("hat".into()));
    h.tint = g.color;
    h.stuff = Some(stuff);
    for i in 0..=n {
        let s = i as f32 / n as f32 * 2.0 - 1.0;
        let turn = s * 1.76;
        let a = turn + TAU * 0.5;
        let dir = Vec3::new(a.sin(), 0.0, a.cos());
        // (its front corners are rounded off: hanging to a point, each was a sharp flap of card on the shoulder)
        let long = (1.95 + 0.75 * turn.cos()) * (1.0 - 0.34 * sstep(0.74, 1.0, s.abs()).powi(2));
        // (broad folds and narrower ones among them, that wander as they come down: no two people's alike)
        let own = |k: i32| super::fabric::rnd(k, 5, seed) * TAU;
        let folds = |t: f32| {
            0.72 * (turn * 7.0 + 1.3 * (turn * 2.6 + own(1)).sin() + 0.9 * (t * 2.2 + own(2)).sin()).sin() + 0.38 * (turn * 15.0 + 1.9 * (turn * 3.3 + own(3)).sin() - 1.1 * (t * 3.1 + own(4)).sin()).sin()
        };
        let mut out = 0.0f32;
        let side = reach(dir);
        // (its front edges lie on the cloth round the head: they stood off it, and between the two was a black gap)
        let lies_on = sstep(0.72, 1.0, s.abs());
        let mut length = 0.0f32;
        let mut before = Vec3::ZERO;
        for j in 0..=rows {
            let t = j as f32 / rows as f32;
            // over the crown for the first third, then down
            let over = (t / 0.34).min(1.0);
            // (over the crown alone: beside the ears it needs its room)
            let lies_on = lies_on * (1.0 - sstep(0.45, 0.9, over));
            let t = ((t - 0.34) / 0.66).max(0.0);
            // (hardly any beside the face: together with the swing of the edge they crumpled it like paper)
            let fold = folds(t) * (1.0 - 0.75 * sstep(0.62, 0.90, s.abs()));
            // (the edge beside the face is no plumb line: it swings, and goes back over the shoulder)
            let back = s.signum() * s.abs().powi(5) * sstep(0.30, 1.0, t) * (0.13 + 0.04 * (t * 6.0 + own(6)).sin());
            let dir = Quat::from_rotation_y(-back) * dir;
            let mut q = if over < 1.0 {
                let tip = 0.30 + (TAU / 4.0 - 0.30) * over;
                let d = Vec3::Y * tip.cos() + dir * tip.sin();
                c + d * (reach(d) + (-0.05 + (0.03 + 0.05 * lies_on) * sstep(0.35, 0.8, over) + 0.13 * sstep(0.0, 0.35, over) * (1.0 - 0.45 * lies_on) + 0.075 * over * over * fold.max(-0.6) * (1.0 - lies_on)) * u)
            } else {
                // (it hangs from the widest part of the head: drawn in to the neck it was a skull in blue, ears and all)
                // (and never into the cloth round the head: a fold's valley there was a row of holes)
                let d = (side + ((0.10 - 0.05 * sstep(0.05, 0.6, t) + (0.075 + 0.13 * t) * fold).max(0.065 + 0.075 * sstep(0.45, 0.75, s.abs()) - 0.28 * sstep(0.35, 0.65, t))) * u).max(out);
                c + dir * d - Vec3::Y * t * long * u
            };
            let mut lies = None;
            // (the form has no head: beside the top of its neck it would push the cloth off that)
            if t > 0.4 {
            for _ in 0..3 {
                // (not by what faces the other way: under the jaw that drew one place of its front edge in behind the ear, a jagged notch)
                if let Some(k) = form.touch(q, super::drape::TRUNK, 6).filter(|k| k.n.dot(dir) > 0.0) {
                    let need = (0..3).map(|m| ward.out[k.r[m] as usize] * k.w[m]).sum::<f32>() + 0.015 + 0.004 * fold;
                    lies = Some((k.r, k.w, k.d - need));
                    if k.d < need {
                        q += (k.n * Vec3::new(1.0, 0.35, 1.0)).normalize_or(dir) * (need - k.d);
                    }
                }
            }
            // (what the shoulders push out comes back in slowly below them: kept out, it was an open bell, black inside)
            if t > 0.55 {
                out = (out - 0.10 * u).max((q - c).dot(dir) - 0.10 * u);
            }
            }
            // (laid out by its own length: over the shoulders the threads were drawn out to a flight of steps)
            length += if j > 0 { (q - before).length() / u } else { 0.0 };
            before = q;
            h.uv.push([turn * ((q - c).with_y(0.0).length() / u).max(0.6), length]);
            let mut w = W::default();
            let k = 0.9 * sstep(0.35, 1.0, t);
            w.add(head, 1.0 - k);
            // (where it lies on the shoulders it goes with them, as the gown under it does: with the chest alone, the gown came
            // through in shreds as soon as an arm moved)
            let on = lies.map_or(0.0, |(_, _, d)| 1.0 - sstep(0.0, 0.03, d));
            w.add(trunk, k * (1.0 - on));
            if let Some((r, t, _)) = lies {
                (0..3).for_each(|m| w.mix(&ward.w[r[m] as usize], t[m] * k * on));
            }
            let w = w.limited();
            // (it was laid on somebody whose arms hang)
            let now = super::drape::blend(&w, &form.bones);
            h.pos.push(now.m.inverse() * (q - now.t));
            h.weights.push(w);
        }
    }
    let m = rows as u32 + 1;
    for i in 0..n as u32 {
        for j in 0..rows as u32 {
            let (p, q) = (i * m + j, (i + 1) * m + j);
            h.tris.extend([[p, p + 1, q], [p + 1, q + 1, q]]);
        }
    }
    h.nrm = super::mesh_normals(&h.pos, &h.tris);
    // (faces outwards, and its inside shows beside the neck)
    let mid = ((n / 2) as u32 * m + m / 2) as usize;
    if h.nrm[mid].z > 0.0 {
        h.tris.iter_mut().for_each(|t| t.swap(1, 2));
        h.nrm.iter_mut().for_each(|v| *v = -*v);
    }
    let k = h.pos.len();
    for i in 0..k {
        h.pos.push(h.pos[i] - h.nrm[i] * 0.0012);
        h.nrm.push(-h.nrm[i]);
        h.uv.push(h.uv[i]);
        h.weights.push(h.weights[i]);
    }
    let inside: Vec<[u32; 3]> = h.tris.iter().map(|t| [t[0] + k as u32, t[2] + k as u32, t[1] + k as u32]).collect();
    h.tris.extend(inside);
    finish(&mut h, ward);
    h
}

/// A stiffened sheet from its root to its edge and back underneath: how far out (0..1), how far up (metres).
const SHEET: [(f32, f32); 7] = [(0.0, 0.004), (0.35, 0.0045), (0.7, 0.004), (1.0, 0.0015), (1.0, -0.0015), (0.5, -0.004), (0.0, -0.004)];

fn sheet_tris(h: &mut Piece, n: usize, turn: bool) {
    for i in 0..n as u32 {
        for j in 0..6u32 {
            let (a, d) = (i * 7 + j, (i + 1) * 7 + j);
            h.tris.extend([[a, a + 1, d], [a + 1, d + 1, d]]);
        }
    }
    if turn {
        h.tris.iter_mut().for_each(|t| t.swap(1, 2));
    }
    h.nrm = super::mesh_normals(&h.pos, &h.tris);
}

/// The peak of a cap: rooted inside the band `rad` round `c`, so that nothing shows between the two, reaching forward
/// and curved down to the sides.
#[allow(clippy::too_many_arguments)]
fn peak(k: &str, g: &Garment, stuff: Stuff, small: bool, c: Vec3, rad: &[f32], u: f32, tilt: impl Fn(Vec3) -> Vec3) -> Piece {
    let n = if small { 24 } else { 8 };
    let (half, long, dip, thick) = match k {
        "cap" => (1.02f32, 0.72, 0.20, 0.45),
        "police_cap" => (0.95, 0.52, 0.42, 0.5),
        "hardhat" => (0.9, 0.62, 0.10, 0.6),
        _ => (1.0, 0.36, 0.17, 0.8),
    };
    let mut h = Piece::new("hat_peak", Mat::Cloth("hat".into()));
    h.tint = g.color;
    h.stuff = Some(stuff);
    if k == "police_cap" {
        // (lacquered)
        h.mat = Mat::Plain("peak".into(), 0.18);
        h.tint = [0.012, 0.012, 0.014];
        h.stuff = None;
    }
    if k == "hardhat" {
        h.mat = Mat::Plain("hardhat".into(), 0.35);
        h.stuff = None;
    }
    let m = rad.len() as f32;
    for i in 0..=n {
        let s = i as f32 / n as f32 * 2.0 - 1.0;
        let a = s * half;
        let at = (a / TAU + 1.0) * m;
        let (i0, w) = (at.floor() as usize, at.fract());
        let r = rad[i0 % rad.len()] * (1.0 - w) + rad[(i0 + 1) % rad.len()] * w;
        let edge = 1.0 - s.abs().powf(2.6);
        for (j, (f, up)) in SHEET.iter().enumerate() {
            let root = tilt(Vec3::new(c.x + a.sin() * r, c.y + 0.015 * u, c.z + a.cos() * r));
            let out = Vec3::new(0.10 * a.sin(), -(dip + 0.16 * s * s) * f * edge, 1.0) * Vec3::new(f * edge, 1.0, long * f * edge);
            h.pos.push(root + out * u + Vec3::Y * *up * thick);
            h.uv.push([s * 1.0, *f * long + j as f32 * 0.02]);
        }
    }
    sheet_tris(&mut h, n, false);
    h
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
