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
    pub under: Vec<bool>,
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
pub(super) fn bound_weight(ws: &[W], r: &[u16; 3], k: &[f32; 3]) -> W {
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
        let mut x = piece(label, mat, &m, &pos, m.tri.clone(), self.w, look);
        // (a shoe turns with the foot in it. What its places are bound to are helper points at the shin and the toes: moved
        // by those, its heel stayed behind the foot at every step and stood out through the back of a robe)
        if !m.near.is_empty() && matches!(label, "shoes" | "boots" | "socks") {
            for (w, &v) in x.weights.iter_mut().zip(&x.bound) {
                *w = bound_weight(self.w, &m.near[v as usize], &m.near_w[v as usize]);
            }
        }
        (x, m)
    }

    /// Take out of an inner garment what `cover` hides.
    pub fn hide_under(&self, p: &mut Piece, near: &[[u16; 3]], cover: &[bool], under: impl Fn(usize) -> bool) {
        // (`near` is per bound vertex; the piece keeps which one each of its vertices came from)
        let hid: Vec<bool> = p.bound.iter().enumerate().map(|(i, &v)| under(i) && near[v as usize].iter().all(|&s| cover[s as usize])).collect();
        p.tris.retain(|t| !t.iter().all(|&i| hid[i as usize]));
    }
}

/// Shape MakeHuman's eyes into real ones: a ball with the clear cornea standing out over the iris (one surface: the
/// shader looks through it at the iris behind, entity.wgsl eye_close), the iris its true 11.7 mm across, and what the
/// lids and brows hide of the sky from each spot.
fn eyeballs(e: &mut Piece, r: &Resolved, ward: &Wardrobe) {
    use rayon::prelude::*;
    let b = ward.body;
    let clear = |uv: [f32; 2]| uv[0] > 0.9 && uv[1] > 0.9;
    let iris = super::body::iris_radius(r.age);
    let bones = [b.bone("eye_l"), b.bone("eye_r")];
    let mut ball = [0.0f32; 2];
    for (s, middle) in b.marks.eyes.iter().enumerate() {
        let of: Vec<usize> = (0..e.pos.len()).filter(|&i| (e.pos[i].x < 0.0) == (s == 1)).collect();
        // MakeHuman's clear shell in front is what its lids lie on: the ball stays just inside it
        let mut shell: Vec<f32> = of.iter().filter(|&&i| clear(e.uv[i])).map(|&i| (e.pos[i] - *middle).length()).collect();
        shell.sort_by(f32::total_cmp);
        // (and inside the lids themselves, which sag on the old)
        let (far, u) = (|v: usize| b.v[v] - *middle, b.unit);
        let lids = (0..pack().ring.len()).filter(|&v| !pack().ring[v].is_empty()).filter(|&v| {
            let q = far(v);
            q.x.abs() < 0.13 * u && q.y.abs() < 0.09 * u && q.z > 0.06 * u && ward.nrm[v].dot(q) > 0.5 * q.length()
        });
        let lids = lids.map(|v| far(v).length()).fold(f32::MAX, f32::min);
        let rad = (shell.get(shell.len() / 2).copied().unwrap_or(0.0155) * 0.94).min(lids * 0.972);
        ball[s] = rad;
        let mine: Vec<usize> = of.into_iter().filter(|&i| !clear(e.uv[i])).collect();
        let from = |uv: [f32; 2], c: (f32, f32)| glam::Vec2::new(uv[0] - c.0, uv[1] - c.1);
        // which of the picture's two eyes this one is, and the way it looks
        let near = |c: (f32, f32)| mine.iter().map(|&i| from(e.uv[i], c).length()).fold(f32::MAX, f32::min);
        let c = if near(super::pack::EYE_CENTRES[0]) < near(super::pack::EYE_CENTRES[1]) { super::pack::EYE_CENTRES[0] } else { super::pack::EYE_CENTRES[1] };
        let Some(&front) = mine.iter().min_by(|&&i, &&j| from(e.uv[i], c).length().total_cmp(&from(e.uv[j], c).length())) else { continue };
        let axis = (e.pos[front] - *middle).normalize_or(Vec3::Z);
        // the cornea: a smaller sphere (radius CORNEA times the iris') through the iris' edge
        let edge = (iris / rad).min(0.9).asin();
        let rc = iris * CORNEA;
        let from_mid = rad * edge.cos() - (rc * rc - iris * iris).sqrt();
        for i in mine {
            let d = (e.pos[i] - *middle).normalize_or(axis);
            let (co, side) = (d.dot(axis).clamp(-1.0, 1.0), d.cross(axis).length());
            let far = if co.acos() < edge { from_mid * co + (rc * rc - (from_mid * side).powi(2)).max(0.0).sqrt() } else { rad };
            e.pos[i] = *middle + d * far;
            // (the ball's own normal: the shader adds the cornea's, pixel by pixel)
            e.nrm[i] = d;
            let at = from(e.uv[i], c).normalize_or_zero() * (far * side / iris * super::pack::IRIS_R);
            e.uv[i] = [c.0 + at.x, c.1 + at.y];
        }
    }
    let uv = std::mem::take(&mut e.uv);
    e.tris.retain(|t| !clear(uv[t[0] as usize]));
    e.uv = uv;
    e.weights = e.pos.iter().map(|q| W::one(bones[usize::from(q.x < 0.0)])).collect();
    e.compact();
    // --- what the lids, their lashes and the brows leave of the sky
    let skin: Vec<[Vec3; 3]> = pack()
        .skin_tri
        .iter()
        .map(|t| t.map(|v| b.v[v as usize]))
        .filter(|t| b.marks.eyes.iter().zip(ball).any(|(m, r)| t.iter().all(|p| p.distance(*m) < 0.032 && p.distance(*m) > r * 0.99 && p.z > m.z)))
        .collect();
    const RAYS: usize = 24;
    e.occl = (0..e.pos.len())
        .into_par_iter()
        .map(|i| {
            let (o, n) = (e.pos[i], e.nrm[i]);
            if n.z < 0.2 {
                return 0.1;
            }
            let (u, v) = n.any_orthonormal_pair();
            let mut open = 0.0;
            for k in 0..RAYS {
                // (a cosine's share of the half sphere, on a spiral)
                let s = (k as f32 + 0.5) / RAYS as f32;
                let (a, sr) = (k as f32 * 2.399_963, s.sqrt());
                let d = (u * a.cos() + v * a.sin()) * sr + n * (1.0 - s).sqrt();
                if !skin.iter().any(|t| meets(o + n * 0.0004, d, t)) {
                    // (the lashes comb what comes from above)
                    open += 1.0 - 0.45 * sstep(0.15, 0.7, d.y);
                }
            }
            (open / RAYS as f32 * 1.15).clamp(0.05, 1.0)
        })
        .collect();
}
/// The cornea's radius in iris radii (7.8 mm to 5.9, a little flatter here: the lids have to pass over it).
/// entity.wgsl eye_close has the same.
pub const CORNEA: f32 = 1.42;

/// Whether a ray meets a triangle.
fn meets(o: Vec3, d: Vec3, t: &[Vec3; 3]) -> bool {
    let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
    let h = d.cross(e2);
    let a = e1.dot(h);
    if a.abs() < 1e-14 {
        return false;
    }
    let s = o - t[0];
    let u = s.dot(h) / a;
    let q = s.cross(e1);
    let v = d.dot(q) / a;
    u >= 0.0 && v >= 0.0 && u + v <= 1.0 && e2.dot(q) / a > 0.0
}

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
    // --- the eyeballs turn with their own bones
    let mut e = make("eyes", "eyes", Mat::Eye, Look { tex: format!("eye|{}", color_name(r.eye_color)), nor: String::new(), tint: [1.0; 3] });
    e.morph = false;
    eyeballs(&mut e, r, ward);
    out.push(e);
    let old = sstep(30.0, 85.0, r.age);
    let mut teeth = make("teeth", "teeth", Mat::Teeth, Look { tex: "teeth".into(), nor: String::new(), tint: [0.74 - 0.10 * old, 0.69 - 0.15 * old, 0.60 - 0.21 * old] });
    let mut tongue = make("tongue", "tongue", Mat::Tongue, Look { tex: "tongue".into(), nor: String::new(), tint: [0.66, 0.50, 0.50] });
    // the mouth is a cave: darker the further back
    let front = b.marks.mouth.z;
    for (x, lit) in [(&mut teeth, 0.86), (&mut tongue, 0.42)] {
        x.occl = x.pos.iter().map(|q| 0.14 + lit * sstep(0.050, 0.010, front - q.z)).collect();
    }
    // (light goes through teeth and from one to the next: lit by their own steep sides, every second one was black and the row
    // looked like a comb. They are lit mostly as one surface that looks ahead and a little up, where a mouth's light comes
    // from; as the arch they stand in, the half of it away from the sun was one black gap)
    for (n, q) in teeth.nrm.iter_mut().zip(&teeth.pos) {
        let arch = Vec3::new(q.x, 0.0, q.z - (front - 0.034 * b.unit / 0.1)).normalize_or(Vec3::Z);
        let ahead = (Vec3::new(0.0, 0.3, 0.75) + arch * 0.25).normalize();
        *n = (*n * 0.35 + ahead * 0.65).normalize_or(*n);
    }
    out.push(teeth);
    out.push(tongue);
    // --- lashes: a crowd wears MakeHuman's strips, a face seen close its own hairs
    if r.detail == "crowd" {
        let lash = if r.sex < 0.5 { ["lash1", "lash4"][(rng.u64() % 2) as usize] } else { "lash2" };
        let soft = if r.sex >= 0.5 || r.age < 15.0 || r.age > 60.0 { "|soft" } else { "" };
        let dark = r.hair_color.map(|c| (c * 0.35).min(0.05) + 0.006);
        out.push(make(lash, "lashes", Mat::Lash, Look { tex: format!("{lash}{soft}"), nor: String::new(), tint: dark }));
    } else {
        let m = p.mesh("lash1");
        let neutral: Vec<Vec3> = m.refs.iter().zip(&m.w).zip(&m.off).map(|((r, w), o)| (0..3).map(|j| p.base[r[j] as usize] * w[j]).sum::<Vec3>() + *o).collect();
        out.push(super::bristles::lashes(r, ward, &fitted("lash1", &m, b), &neutral, &m.refs, &m.w));
    }
    out.push(super::bristles::brows(r, ward));
    out
}
