//! What a person grows and what is put on them: hair, beards, brows, lashes, eyes and teeth, and the packed shoes and
//! hats (cloth is cut and hung in garments.rs).
//!
//! Everything is bound to the base mesh (three vertices, weights and an offset each), so it follows any body shape.
//! Garments go on from the skin outwards. Each knows the skin under every one of its vertices and pushes itself out
//! past what is already there (`out`), so a jacket lies over a shirt over a belly; what a garment covers is taken
//! out underneath it, skin and inner layers alike, so nothing can poke through when the body moves.

use super::body::Body;
use super::pack::{color_name, mean_color, pack, Mesh};
use super::profile::{Garment, Resolved, Rng};
use super::rig::{sstep, W};
use super::{mesh_normals, Mat, Piece};
use glam::Vec3;

pub struct Wardrobe<'a> {
    pub body: &'a Body,
    pub w: &'a [W],
    /// normals of the bare skin per base vertex
    pub nrm: Vec<Vec3>,
    /// the body as cloth finds it: the chest's small forms bridged over (nothing worn is that thin), and its normals
    pub soft: Vec<Vec3>,
    pub soft_n: Vec<Vec3>,
    /// how far out what is worn reaches over each skin vertex (metres)
    pub out: Vec<f32>,
    /// the body standing at ease in what is worn so far (drape.rs), made when a garment needs it
    form: Option<super::drape::Form>,
    lifted: Vec<bool>,
    /// skin under cloth (well inside its edges)
    pub covered: Vec<bool>,
    /// under any garment sewn so far, to its very edges
    under: Vec<bool>,
    unit: f32,
}

/// Which pictures a piece is drawn with, and its tint.
#[derive(Clone, Default)]
pub struct Look {
    pub tex: String,
    pub nor: String,
    pub tint: [f32; 3],
}

pub fn tint_for(tex: &str, color: [f32; 3]) -> [f32; 3] {
    let m = mean_color(tex);
    // (a tint cannot brighten: a colour lighter than the texture keeps its hue)
    let t = [0, 1, 2].map(|i| color[i] / m[i].max(0.02));
    let over = t[0].max(t[1]).max(t[2]).max(1.0);
    t.map(|x| (x / over).max(0.0))
}

/// A packed picture tinted to a garment's colour.
pub fn dyed(base: &str, g: &Garment) -> Look {
    let nor = if pack().has_image(&format!("{base}_n")) { format!("{base}_n") } else { String::new() };
    Look { tex: base.into(), nor, tint: tint_for(base, g.color) }
}

/// Positions of a bound mesh on the body.
fn fitted(name: &str, m: &Mesh, b: &Body) -> Vec<Vec3> {
    let a = pack().asset(name);
    let k = Vec3::from([0, 1, 2].map(|i| {
        let (x, y, d) = a.scale[i];
        if d > 0.0 { (b.v[x][i] - b.v[y][i]).abs() / d } else { b.unit }
    }));
    m.refs.iter().zip(&m.w).zip(&m.off).map(|((r, w), o)| (0..3).map(|j| b.v[r[j] as usize] * w[j]).sum::<Vec3>() + *o * k).collect()
}

/// The skin weights of a bound vertex.
fn bound_weight(ws: &[W], r: &[u16; 3], k: &[f32; 3]) -> W {
    let mut w = W::default();
    for j in 0..3 {
        if k[j] > 1e-3 {
            w.mix(&ws[r[j] as usize], k[j]);
        }
    }
    w.limited()
}

/// Turn a bound mesh and its places into a piece.
fn piece(name: &str, mat: Mat, m: &Mesh, pos: &[Vec3], tris: Vec<[u32; 3]>, ws: &[W], look: &Look) -> Piece {
    let welded: Vec<[u32; 3]> = m.tri.iter().map(|t| t.map(|i| m.v[i as usize] as u32)).collect();
    let nrm = mesh_normals(pos, &welded);
    let mut p = Piece::new(name, mat);
    p.tex = look.tex.clone();
    p.nor = look.nor.clone();
    p.tint = look.tint;
    // keep the vertices the triangles use
    let mut new = vec![u32::MAX; m.v.len()];
    for t in tris {
        p.tris.push(t.map(|i| {
            let n = &mut new[i as usize];
            if *n == u32::MAX {
                *n = p.pos.len() as u32;
                let v = m.v[i as usize] as usize;
                p.pos.push(pos[v]);
                p.nrm.push(nrm[v]);
                p.uv.push(m.uv[i as usize]);
                p.bound.push(v as u16);
                p.refs.push(m.refs[v]);
                p.ref_w.push(m.w[v]);
                p.weights.push(bound_weight(ws, &m.refs[v], &m.w[v]));
            }
            *n
        }));
    }
    p
}

/// The body as cloth spans it over the chest: at each place the smooth dome (a second-degree surface) that fits the skin
/// within half a hand's breadth best. Nothing smaller than that shows through what somebody wears.
fn bridged(b: &Body) -> Vec<Vec3> {
    const REACH: f32 = 0.62;
    let p = pack();
    let near = |q: Vec3| sstep(2.2, 2.8, q.y) * (1.0 - sstep(4.5, 5.1, q.y)) * sstep(0.1, 0.5, q.z) * (1.0 - sstep(1.8, 2.3, q.x.abs()));
    // (each vertex counts for the skin round it: small forms have many)
    let mut area = vec![0.0f32; b.v.len()];
    for t in &p.skin_tri {
        let q = t.map(|i| p.base[i as usize]);
        let a = (q[1] - q[0]).cross(q[2] - q[0]).length();
        t.iter().for_each(|&i| area[i as usize] += a);
    }
    let all: Vec<usize> = (0..b.v.len()).filter(|&i| area[i] > 0.0 && p.base[i].z > -0.4 && p.base[i].y > 1.4 && p.base[i].y < 5.9 && p.base[i].x.abs() < 3.0).collect();
    let mut v = b.v.clone();
    for i in 0..b.v.len() {
        let (o, k) = (p.base[i], if area[i] > 0.0 { near(p.base[i]) } else { 0.0 });
        if k <= 0.0 {
            continue;
        }
        // least squares, with the unknowns 1 x y xx xy yy
        let mut m = [[0.0f64; 9]; 6];
        for &j in &all {
            let d = p.base[j] - o;
            let l = d.length_squared() / (REACH * REACH);
            if l > 4.0 {
                continue;
            }
            let w = (area[j] * (-2.0 * l).exp()) as f64;
            let (x, y) = (d.x as f64, d.y as f64);
            let f = [1.0, x, y, x * x, x * y, y * y];
            let at = (b.v[j] - b.v[i]).to_array();
            for r in 0..6 {
                (0..6).for_each(|c| m[r][c] += w * f[r] * f[c]);
                (0..3).for_each(|c| m[r][6 + c] += w * f[r] * at[c] as f64);
            }
        }
        for r in 0..6 {
            m[r][r] += 1e-9;
            let d = m[r][r];
            for q in r + 1..6 {
                let f = m[q][r] / d;
                (r..9).for_each(|c| m[q][c] -= f * m[r][c]);
            }
        }
        for r in (0..6).rev() {
            for c in 6..9 {
                m[r][c] = (m[r][c] - (r + 1..6).map(|q| m[r][q] * m[q][c]).sum::<f64>()) / m[r][r];
            }
        }
        v[i] += Vec3::new(m[0][6] as f32, m[0][7] as f32, m[0][8] as f32).clamp_length_max(0.03) * k;
    }
    v
}

impl<'a> Wardrobe<'a> {
    pub fn new(body: &'a Body, w: &'a [W]) -> Wardrobe<'a> {
        let nrm = mesh_normals(&body.v, &pack().skin_tri);
        let n = body.v.len();
        let soft = bridged(body);
        let soft_n = mesh_normals(&soft, &pack().skin_tri);
        Wardrobe { body, w, nrm, soft, soft_n, form: None, lifted: vec![false; n], out: vec![0.0; n], covered: vec![false; n], under: vec![false; n], unit: body.unit }
    }

    /// The body cloth is hung on.
    pub fn form(&self) -> &super::drape::Form {
        self.form.as_ref().expect("stand() before hanging cloth")
    }
    pub fn stand(&mut self) {
        match &mut self.form {
            Some(f) => f.out.copy_from_slice(&self.out),
            None => self.form = Some(super::drape::Form::new(&self.soft, self.w, &self.out, super::drape::at_ease(self.body))),
        }
    }

    /// Note a hung garment: what the next layer has to clear, and the skin that is under it. Below base height `press`
    /// it is pressed flat by what goes over it (a shirt in its waistband).
    pub fn wore(&mut self, m: &super::tailor::Made, press: f32) {
        let mut o = self.out.clone();
        for t in m.touch.iter().flatten().filter(|t| t.d < 0.05) {
            for j in 0..3 {
                if t.w[j] > 0.05 {
                    let v = t.r[j] as usize;
                    o[v] = o[v].max(t.d);
                }
            }
        }
        let ring = &pack().ring;
        for v in 0..o.len() {
            if m.cover[v] && o[v] <= self.out[v] {
                o[v] = ring[v].iter().map(|&j| o[j as usize]).fold(o[v], f32::max);
            }
        }
        for v in 0..o.len() {
            if pack().base[v].y < press {
                o[v] = o[v].min(self.out[v] + 0.003);
            }
        }
        self.out = o;
        // (well inside the edges of all of it together: a shirt that ends in a skirt leaves no strip of skin between)
        self.under.iter_mut().zip(&m.cover).for_each(|(u, c)| *u |= *c);
        let deep = self.inside(&self.under, 1);
        for (c, d) in self.covered.iter_mut().zip(deep) {
            *c |= d;
        }
    }

    /// Flat pieces sewn on lie `high` further out: the next layer clears them.
    pub fn out_add(&mut self, b: &super::trim::Bit, high: f32) {
        for (r, w) in b.r.iter().zip(&b.rw) {
            for j in 0..3 {
                if w[j] > 0.2 {
                    let v = r[j] as usize;
                    // (once, however many vertices lie there)
                    if self.out[v] < 0.06 && !self.lifted[v] {
                        self.out[v] += high;
                        self.lifted[v] = true;
                    }
                }
            }
        }
        self.lifted.iter_mut().for_each(|x| *x = false);
    }

    /// Well inside what a garment covers: `rings` in from its edge.
    pub fn inside(&self, cover: &[bool], rings: usize) -> Vec<bool> {
        let ring = &pack().ring;
        let mut m = cover.to_vec();
        for _ in 0..rings {
            m = (0..m.len()).map(|i| m[i] && ring[i].iter().all(|&j| m[j as usize])).collect();
        }
        m
    }

    /// Put a garment on: at least `gap` (MakeHuman units, about decimetres) off what is under it.
    pub fn put_on(&mut self, name: &str, label: &str, mat: Mat, look: &Look, gap: f32) -> (Piece, Mesh) {
        let p = pack();
        let m = p.mesh(name);
        let mut pos = fitted(name, &m, self.body);
        if !m.near.is_empty() {
            let gap = gap * self.unit;
            let limit = 0.7 * self.unit;
            let under = |i: usize, f: &dyn Fn(usize) -> Vec3| -> Vec3 { (0..3).map(|j| f(m.near[i][j] as usize) * m.near_w[i][j]).sum() };
            let n: Vec<Vec3> = (0..pos.len()).map(|i| under(i, &|v| self.nrm[v]).normalize_or(Vec3::Y)).collect();
            let far = |pos: &[Vec3], i: usize| (pos[i] - under(i, &|v| self.body.v[v])).dot(n[i]);
            let mut push: Vec<f32> = (0..pos.len())
                .map(|i| {
                    let there = (0..3).map(|j| self.out[m.near[i][j] as usize] * if m.near_w[i][j] > 0.05 { 1.0 } else { 0.0 }).fold(0.0, f32::max);
                    (there + gap - far(&pos, i)).clamp(0.0, limit)
                })
                .collect();
            // neighbours come along, so a push leaves no dent beside it
            let mut near: Vec<Vec<u32>> = vec![vec![]; pos.len()];
            for t in &m.tri {
                let t = t.map(|i| m.v[i as usize] as u32);
                for k in 0..3 {
                    near[t[k] as usize].push(t[(k + 1) % 3]);
                }
            }
            for _ in 0..3 {
                push = (0..push.len()).map(|i| if near[i].is_empty() { push[i] } else { push[i].max(near[i].iter().map(|&j| push[j as usize]).sum::<f32>() / near[i].len() as f32 * 0.9) }).collect();
            }
            for i in 0..pos.len() {
                pos[i] += n[i] * push[i];
            }
            // what the next layer has to clear
            let mut o = self.out.clone();
            for i in 0..pos.len() {
                let d = far(&pos, i);
                if d < limit {
                    for j in 0..3 {
                        let v = m.near[i][j] as usize;
                        if m.near_w[i][j] > 0.05 {
                            o[v] = o[v].max(d);
                        }
                    }
                }
            }
            // (a coarse garment misses some skin vertices: they take their neighbours')
            for v in 0..o.len() {
                if m.cover[v] && o[v] <= self.out[v] {
                    let r = &p.ring[v];
                    o[v] = r.iter().map(|&j| o[j as usize]).fold(o[v], f32::max);
                }
            }
            self.out = o;
            let deep = self.inside(&m.cover, 1);
            for (c, d) in self.covered.iter_mut().zip(&deep) {
                *c |= *d;
            }
            if label == "shoes" || label == "boots" {
                // (no toe comes out through the side of a shoe, and a hem falls over its tongue)
                for v in 0..p.base.len() {
                    self.covered[v] |= p.base[v].y < -7.85;
                    if m.cover[v] {
                        self.out[v] += 0.004;
                    }
                }
            }
        }
        (piece(label, mat, &m, &pos, m.tri.clone(), self.w, look), m)
    }

    /// Take out of an inner garment what `cover` hides.
    pub fn hide_under(&self, p: &mut Piece, near: &[[u16; 3]], cover: &[bool], under: impl Fn(usize) -> bool) {
        // (`near` is per bound vertex; the piece keeps which one each of its vertices came from)
        let hid: Vec<bool> = p.bound.iter().enumerate().map(|(i, &v)| under(i) && near[v as usize].iter().all(|&s| cover[s as usize])).collect();
        p.tris.retain(|t| !t.iter().all(|&i| hid[i as usize]));
    }
}

/// Which packed hairstyle a named style is, for this person.
fn hair_asset(r: &Resolved) -> Option<&'static str> {
    let man = r.sex >= 0.5;
    Some(match r.hair_style.as_str() {
        "bald" | "buzz" => return None,
        "fade" => "hair_short04",
        "short" if man => ["hair_short02", "hair_short04", "hair_short02"][(r.seed % 3) as usize],
        "short" => ["hair_short03", "hair_short02"][(r.seed % 2) as usize],
        "curly" => "hair_short01",
        "bob" => "hair_bob02",
        "long" => "hair_long01",
        "ponytail" => "hair_ponytail01",
        "bun" => "hair_bun",
        "afro" => "hair_afro01",
        _ => "hair_short02",
    })
}

/// Hair on the head, under a hat if there is one.
pub fn hair(r: &Resolved, ward: &Wardrobe, worn: &[Piece]) -> Vec<Piece> {
    let hat = worn.iter().any(|x| x.name.starts_with("hat"));
    let p = pack();
    let b = ward.body;
    let mut out = vec![];
    if matches!(r.hair_style.as_str(), "buzz" | "fade") {
        out.push(shell("buzz", Mat::HairCards, r.hair_color, 0.035, ward));
    }
    let Some(name) = hair_asset(r) else { return out };
    let m = p.mesh(name);
    let mut pos = fitted(name, &m, b);
    // --- nothing sinks into the skull, and a hat presses it down
    let bodied: Vec<u16> = (0..b.v.len()).filter(|&i| !p.ring[i].is_empty() && p.base[i].y > 1.0 && p.base[i].x.abs() < 2.6).map(|i| i as u16).collect();
    let skull: Vec<u16> = bodied.iter().copied().filter(|&i| p.base[i as usize].y > 5.6 && p.base[i as usize].x.abs() < 1.2).collect();
    let near: Vec<u16> = {
        use rayon::prelude::*;
        pos.par_iter()
            .map(|q| *if q.y < b.marks.chin_y { &bodied } else { &skull }.iter().min_by(|a, c| (b.v[**a as usize] - *q).length_squared().total_cmp(&(b.v[**c as usize] - *q).length_squared())).unwrap_or(&0))
            .collect()
    };
    let hanging = b.marks.chin_y;
    for (q, &s) in pos.iter_mut().zip(&near) {
        let (s, n) = (s as usize, ward.nrm[s as usize]);
        let d = (*q - b.v[s]).dot(n);
        // long hair lies on what is worn, not in it
        let worn = if q.y < hanging { ward.out[s] + 0.10 * b.unit } else { 0.0 };
        let mut want = d.max(0.02 * b.unit).max(worn);
        if hat && ward.out[s] > 0.0 && p.base[s].y > 5.6 {
            want = want.min((ward.out[s] - 0.05 * b.unit).max(0.01 * b.unit));
        }
        if d.abs() < 1.6 * b.unit {
            *q += n * (want - d);
        }
    }
    let tex = p.asset(name).tex.clone();
    let look = Look { tint: tint_for(&tex, r.hair_color), tex, nor: String::new() };
    let mut tris = m.tri.clone();
    if hat {
        tris.retain(|t| !t.iter().all(|&i| ward.covered[near[m.v[i as usize] as usize] as usize]));
        // no lock comes out through the crown: hair ends under the brim (its height all the way round the head)
        const N: usize = 32;
        let c = b.at("head");
        let turn = |q: Vec3| (((q.x - c.x).atan2(q.z - c.z) / std::f32::consts::TAU + 0.5) * N as f32) as usize % N;
        let round = worn.iter().any(|x| x.name == "hat_round" || x.name == "hat" && x.tex.starts_with("fedora"));
        let mut rim = [(f32::MIN, f32::MAX); N];
        for q in worn.iter().filter(|x| x.name.starts_with("hat")).flat_map(|x| &x.pos) {
            if !round && q.z > c.z {
                continue; // (the peak hangs lower than the cap: hair cut to it would leave the temples bare)
            }
            // a brim's edge lies furthest out, a cap's lowest
            let (r, k) = (if round { (q.x - c.x).hypot(q.z - c.z) } else { -q.y }, turn(*q));
            if r > rim[k].0 {
                rim[k] = (r, q.y);
            }
        }
        let rim: Vec<f32> = (0..N).map(|k| rim[k].1.min(rim[(k + 1) % N].1).min(rim[(k + N - 1) % N].1)).collect();
        // (in front, a peak hangs lower than the hat: only a brim all round counts there)
        let above = |q: Vec3| (round || q.z < c.z) && q.y > rim[turn(q)] - 0.02 * b.unit;
        tris.retain(|t| !t.iter().all(|&i| above(pos[m.v[i as usize] as usize])));
        for q in pos.iter_mut().filter(|q| above(**q)) {
            q.y = rim[turn(*q)] - 0.02 * b.unit;
        }
    }
    let mut h = piece("hair", Mat::HairCards, &m, &pos, tris, ward.w, &look);
    // --- shade inside the hair: strands near the skull get less sky
    h.occl = h
        .bound
        .iter()
        .map(|&v| {
            let s = near[v as usize] as usize;
            let d = (pos[v as usize] - b.v[s]).dot(ward.nrm[s]) / b.unit;
            0.55 + 0.45 * sstep(0.02, 0.35, d)
        })
        .collect();
    if p.asset(name).sim == "hair" {
        // free below the ears for long hair, below the tie for a ponytail
        let from = if name == "hair_ponytail01" { b.marks.head.origin.y - 0.02 } else { b.marks.chin_y + 0.01 };
        let back = b.at("head").z - 0.09 * b.marks.height / 1.75;
        h.pin = h.pos.iter().map(|q| if name == "hair_ponytail01" && q.z > back { 1.0 } else { 1.0 - sstep(0.0, 0.16, from - q.y) }).collect();
        h.sim = "hair".into();
    }
    out.push(h);
    out
}

/// Hair grown on the skin itself, in layers of cut-out strands (beards, stubble, a cropped head). `len` in
/// MakeHuman units.
fn shell(name: &str, mat: Mat, color: [f32; 3], len: f32, ward: &Wardrobe) -> Piece {
    let (v, uv, tri, grow, s) = pack().shell(name);
    let b = ward.body;
    let mut p = Piece::new(if name == "buzz" { "hair" } else { "beard" }, mat);
    p.tex = name.into();
    p.tint = color.map(|c| c.clamp(0.0, 1.0));
    let down = Vec3::new(0.0, -0.75, 0.12);
    for k in 0..s.layers {
        let t = if s.layers > 1 { k as f32 / (s.layers - 1) as f32 } else { 0.0 };
        let first = p.pos.len() as u32;
        let (cx, cy) = ((k % s.cols) as f32, (k / s.cols) as f32);
        for i in 0..v.len() {
            let q = v[i] as usize;
            let g = grow[i];
            // each layer lies further out and lower: strands grow down the face
            let d = ward.nrm[q] * (0.008 + len * t * g.sqrt()) + if name == "buzz" || s.layers == 1 { Vec3::ZERO } else { down * (len * 1.1 * t * t * g) };
            p.pos.push(b.v[q] + d * b.unit);
            p.nrm.push(ward.nrm[q]);
            p.uv.push([(uv[i][0] + cx) / s.cols as f32, (uv[i][1] + cy) / s.rows as f32]);
            p.refs.push([v[i]; 3]);
            p.ref_w.push([1.0, 0.0, 0.0]);
            p.weights.push(ward.w[q].limited());
            p.occl.push(0.55 + 0.45 * t);
        }
        p.tris.extend(tri.iter().map(|t| t.map(|i| i + first)));
    }
    p.morph = true;
    p
}

pub fn beard(r: &Resolved, ward: &Wardrobe) -> Option<Piece> {
    let len = match r.facial_hair.as_str() {
        "stubble" => 0.0,
        "moustache" => 0.05,
        "goatee" => 0.09,
        "beard" => 0.10,
        _ => return None,
    };
    let mut p = shell(&r.facial_hair, Mat::Beard, r.facial_hair_color, len, ward);
    if r.facial_hair == "stubble" {
        p.name = "stubble".into();
        // (cut hairs are finer than a texel: skin shows between them)
        let skin = super::albedo(r.melanin, r.redness);
        p.tint = [0, 1, 2].map(|i| p.tint[i] * 0.6 + skin[i] * 0.4);
        p.occl.clear();
    }
    Some(p)
}

/// Eyes, cornea, teeth, tongue, lashes and brows.
pub fn face_parts(r: &Resolved, ward: &Wardrobe) -> Vec<Piece> {
    let p = pack();
    let b = ward.body;
    let mut rng = Rng::new(r.seed ^ 0xb40e);
    let mut out = vec![];
    let make = |name: &str, label: &str, mat: Mat, look: Look| {
        let m = p.mesh(name);
        let pos = fitted(name, &m, b);
        let mut x = piece(label, mat, &m, &pos, m.tri.clone(), ward.w, &look);
        x.morph = true;
        x
    };
    // --- the eyeballs turn with their own bones; the clear shells in front of them are the corneas
    let eyes = make("eyes", "eyes", Mat::Eye, Look { tex: format!("eye|{}", color_name(r.eye_color)), nor: String::new(), tint: [1.0; 3] });
    let shell = |i: u32| {
        let u = eyes.uv[i as usize];
        u[0] > 0.9 && u[1] > 0.9
    };
    for clear in [false, true] {
        let mut e = eyes.clone();
        e.morph = false;
        e.tris.retain(|t| shell(t[0]) == clear);
        if clear {
            e.name = "cornea".into();
            e.mat = Mat::Cornea;
            e.tex.clear();
        }
        let (l, rr) = (b.bone("eye_l"), b.bone("eye_r"));
        e.weights = e.pos.iter().map(|q| W::one(if q.x > 0.0 { l } else { rr })).collect();
        e.compact();
        {
            // the lids and lashes shade the top of the eyeball and its corners, and hide most of the sky from the
            // cornea: without that every eye mirrors it and looks pale
            let rad = 0.0125 * b.marks.head.hh / 0.225;
            e.occl = e
                .pos
                .iter()
                .map(|q| {
                    let d = (*q - b.marks.eyes[if q.x > 0.0 { 0 } else { 1 }]) / rad;
                    let sky = if clear { 0.35 } else { 1.0 };
                    sky * (1.0 - 0.45 * sstep(0.05, 0.6, d.y)) * (1.0 - 0.35 * sstep(0.4, 0.95, d.x.abs()))
                })
                .collect();
        }
        out.push(e);
    }
    let old = sstep(30.0, 85.0, r.age);
    let mut teeth = make("teeth", "teeth", Mat::Teeth, Look { tex: "teeth".into(), nor: String::new(), tint: [0.92 - 0.10 * old, 0.90 - 0.17 * old, 0.86 - 0.28 * old] });
    let mut tongue = make("tongue", "tongue", Mat::Tongue, Look { tex: "tongue".into(), nor: String::new(), tint: [0.85, 0.75, 0.75] });
    // the mouth is a cave: darker the further back
    let front = b.marks.mouth.z;
    for x in [&mut teeth, &mut tongue] {
        x.occl = x.pos.iter().map(|q| 0.12 + 0.5 * sstep(0.05, 0.0, front - q.z)).collect();
    }
    out.push(teeth);
    out.push(tongue);
    let lash = if r.sex < 0.5 { ["lash1", "lash4"][(rng.u64() % 2) as usize] } else { "lash2" };
    let soft = if r.sex >= 0.5 || r.age < 15.0 || r.age > 60.0 { "|soft" } else { "" };
    let dark = r.hair_color.map(|c| (c * 0.35).min(0.05) + 0.006);
    out.push(make(lash, "lashes", Mat::Lash, Look { tex: format!("{lash}{soft}"), nor: String::new(), tint: dark }));
    // (the arched ones look cross on a resting face)
    let brows: &[&str] = if r.sex < 0.5 { &["brow1", "brow10", "brow12", "brow1"] } else { &["brow12", "brow9", "brow1", "brow6"] };
    // brows are darker than fair hair, and grey later than it
    let c = r.hair_color;
    let l = c.iter().sum::<f32>() / 3.0;
    let k = if l > 0.12 && r.age < 60.0 { 0.45 } else { 0.8 };
    let n = *rng.pick(brows);
    let mut brow = make(n, "brows", Mat::Brow, Look { tex: n.into(), nor: String::new(), tint: c.map(|x| (x * k).clamp(0.004, 1.0)) });
    // (a hair's breadth off the skin at any face shape)
    for (q, nn) in brow.pos.iter_mut().zip(&brow.nrm) {
        *q += *nn * 0.0006;
    }
    out.push(brow);
    out
}
