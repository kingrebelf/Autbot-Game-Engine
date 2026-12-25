//! What a person wears and grows: garments, shoes, hats, hair, beards, brows, lashes, eyes and teeth.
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
    /// how far out what is worn reaches over each skin vertex (metres)
    out: Vec<f32>,
    /// skin under cloth (well inside its edges)
    pub covered: Vec<bool>,
    unit: f32,
}

/// Which pictures a piece is drawn with, and its tint.
#[derive(Clone, Default)]
struct Look {
    tex: String,
    nor: String,
    tint: [f32; 3],
}

fn tint_for(tex: &str, color: [f32; 3]) -> [f32; 3] {
    let m = mean_color(tex);
    // (a tint cannot brighten: a colour lighter than the texture keeps its hue)
    let t = [0, 1, 2].map(|i| color[i] / m[i].max(0.02));
    let over = t[0].max(t[1]).max(t[2]).max(1.0);
    t.map(|x| (x / over).max(0.0))
}

/// A picture dyed for a garment: tinted when plain, a two-coloured copy when it has a pattern.
fn dyed(base: &str, g: &Garment) -> Look {
    let nor = if pack().has_image(&format!("{base}_n")) { format!("{base}_n") } else { String::new() };
    let plain = matches!(g.pattern.as_str(), "plain" | "denim");
    if plain {
        return Look { tex: base.into(), nor, tint: tint_for(base, g.color) };
    }
    let tex = format!("{base}|{}|{}|{}", g.pattern, color_name(g.color), color_name(g.pattern_color));
    Look { tex, nor: if g.pattern == "knit" && base == "fabric" { "knit_n".into() } else { nor }, tint: [1.0; 3] }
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

impl<'a> Wardrobe<'a> {
    pub fn new(body: &'a Body, w: &'a [W]) -> Wardrobe<'a> {
        let nrm = mesh_normals(&body.v, &pack().skin_tri);
        let n = body.v.len();
        Wardrobe { body, w, nrm, out: vec![0.0; n], covered: vec![false; n], unit: body.unit }
    }

    /// Well inside what a garment covers: `rings` in from its edge.
    fn inside(&self, cover: &[bool], rings: usize) -> Vec<bool> {
        let ring = &pack().ring;
        let mut m = cover.to_vec();
        for _ in 0..rings {
            m = (0..m.len()).map(|i| m[i] && ring[i].iter().all(|&j| m[j as usize])).collect();
        }
        m
    }

    /// Put a garment on: at least `gap` (MakeHuman units, about decimetres) off what is under it.
    fn put_on(&mut self, name: &str, label: &str, mat: Mat, look: &Look, gap: f32) -> (Piece, Mesh) {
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
        }
        (piece(label, mat, &m, &pos, m.tri.clone(), self.w, look), m)
    }

    /// Take out of an inner garment what `cover` hides.
    fn hide_under(&self, p: &mut Piece, near: &[[u16; 3]], cover: &[bool]) {
        // (`near` is per bound vertex; the piece keeps which one each of its vertices came from)
        let hid: Vec<bool> = p.bound.iter().map(|&v| near[v as usize].iter().all(|&s| cover[s as usize])).collect();
        p.tris.retain(|t| !t.iter().all(|&i| hid[i as usize]));
    }
}

fn cloth(k: &str) -> Mat {
    Mat::Cloth(k.into())
}

/// Everything worn, from the skin outwards.
pub fn dress(r: &Resolved, ward: &mut Wardrobe) -> Vec<Piece> {
    let man = r.sex >= 0.5;
    let mut rng = Rng::new(r.seed ^ 0xc107);
    let find = |k: &[&str]| r.clothing.iter().find(|g| k.contains(&g.kind.as_str()));
    let dress = find(&["dress"]);
    let outer = find(&["jacket", "coat", "suit", "vest"]);
    let shirt = |color: [f32; 3], kind: &str| Garment { kind: kind.into(), color, pattern: "plain".into(), pattern_color: color };
    // nobody goes without: what a profile leaves out is filled in
    let spare_top = shirt([0.6, 0.6, 0.58], "tshirt");
    let spare_legs = shirt([0.05, 0.06, 0.09], "trousers");
    let top = if dress.is_some() { None } else { Some(find(&["tshirt", "shirt"]).unwrap_or(&spare_top)) };
    let legs = if dress.is_some() { find(&["leggings"]) } else { Some(find(&["trousers", "jeans", "shorts", "skirt", "leggings", "overalls"]).unwrap_or(&spare_legs)) };
    let feet = find(&["shoes", "boots"]);
    let mut pieces: Vec<(Piece, Vec<[u16; 3]>, usize)> = vec![];
    // which skin each layer covers, to thin out the layers below it
    let mut covers: Vec<Vec<bool>> = vec![];
    let mut wear = |ward: &mut Wardrobe, name: &str, label: &str, mat: Mat, look: Look, gap: f32| {
        let (p, m) = ward.put_on(name, label, mat, &look, gap);
        pieces.push((p, m.near, covers.len()));
        covers.push(m.cover);
    };
    // --- feet
    let bare_shins = matches!(legs.map(|g| g.kind.as_str()), Some("shorts" | "skirt") | None);
    if let Some(g) = feet {
        if g.kind == "boots" {
            wear(ward, "boot_shaft", "boots", Mat::Leather("boots".into()), dyed("leather", g), 0.05);
            wear(ward, "shoes_boot", "boots", Mat::Leather("boots".into()), dyed("shoes_boot", g), 0.02);
        } else {
            let formal = outer.is_some_and(|o| o.kind == "suit") || legs.is_some_and(|l| l.kind == "trousers") && r.age > 30.0;
            let lum = g.color.iter().sum::<f32>() / 3.0;
            let sock = if formal { [0.03, 0.03, 0.035] } else { [0.62, 0.62, 0.6] };
            if bare_shins && legs.is_some() {
                wear(ward, "socks", "socks", cloth("socks"), dyed("fabric", &shirt(sock, "socks")), 0.02);
            }
            let kind = if formal && lum < 0.4 { "shoes_leather" } else if rng.f() < 0.5 { "shoes_trainer" } else { "shoes_runner" };
            let mat = if kind == "shoes_leather" { Mat::Leather("shoes".into()) } else { cloth("shoes") };
            let mut look = dyed(kind, g);
            if kind == "shoes_leather" && lum < 0.03 {
                // (black shoes: the black pair's own polish)
                look = Look { tex: "shoes_formal".into(), nor: "shoes_formal_n".into(), tint: tint_for("shoes_formal", [0.02, 0.02, 0.022]) };
            }
            wear(ward, kind, "shoes", mat, look, 0.02);
        }
    }
    // --- legs
    if let Some(g) = legs {
        let k = g.kind.as_str();
        let name = match (k, man) {
            ("jeans", true) => "jeans_m",
            ("jeans", false) => "jeans_f",
            ("shorts", true) => "shorts_m",
            ("shorts", false) => "shorts_f",
            ("skirt", _) => "skirt",
            ("leggings", _) => "leggings",
            ("overalls", _) => "overalls",
            _ => "trousers",
        };
        if k != "overalls" {
            let tex = pack().asset(name).tex.clone();
            wear(ward, name, k, cloth(if k == "jeans" { "denim" } else { k }), dyed(&tex, g), 0.05);
        }
    }
    // --- top, then what goes over it
    let formal = outer.is_some_and(|o| o.kind == "suit");
    let field = outer.is_some_and(|o| matches!(o.kind.as_str(), "jacket" | "coat"));
    if let Some(g) = top {
        let shirted = g.kind == "shirt";
        if shirted && formal {
            let mut look = dyed("suit_shirt", &shirt(g.color, "shirt"));
            look.tint = g.color.map(|c| (0.35 + c).min(1.0));
            wear(ward, "suit_shirt", "shirt", cloth("shirt"), look, 0.05);
        } else if shirted && field {
            wear(ward, "jacket_shirt", "shirt", cloth("shirt"), dyed("jacket_shirt", g), 0.06);
        } else {
            let name = match (shirted, man) {
                (true, true) => "shirt_m",
                (true, false) => "shirt_f",
                (false, true) => "tee_m",
                (false, false) => "tee_f",
            };
            wear(ward, name, &g.kind, cloth(&g.kind), dyed(name, g), 0.07);
        }
    }
    if let Some(g) = dress {
        wear(ward, "dress", "dress", cloth("dress"), dyed("fabric", g), 0.06);
    }
    if let Some(g) = legs.filter(|g| g.kind == "overalls") {
        wear(ward, "overalls", "overalls", cloth("overalls"), dyed("overalls", g), 0.10);
    }
    if let Some(g) = outer {
        match g.kind.as_str() {
            "suit" => {
                wear(ward, "suit", "suit", cloth("suit"), dyed("suit", g), 0.10);
            }
            "vest" => {
                // the reflective tape stays silver, the cloth takes the colour
                let g2 = Garment { pattern: "tape".into(), pattern_color: [0.62, 0.64, 0.66], ..g.clone() };
                wear(ward, "vest", "vest", cloth("vest"), dyed("hivis", &g2), 0.12);
            }
            k => {
                if k == "coat" {
                    wear(ward, "coat_skirt", "coat_skirt", cloth("coat"), dyed("fabric", g), 0.10);
                }
                wear(ward, "jacket", k, cloth(k), dyed("jacket", g), 0.12);
            }
        }
    }
    // --- hats
    if let Some(g) = find(&["hat", "cap", "hardhat", "police_cap"]) {
        let k = match g.kind.as_str() {
            "hat" if r.age < 42.0 || rng.f() < 0.35 => "cap",
            "hat" => "fedora",
            k => k,
        };
        let plain = |color: [f32; 3]| Look { tex: String::new(), nor: String::new(), tint: color };
        match k {
            "hardhat" => {
                wear(ward, "hardhat", "hat", Mat::Plain("hardhat".into(), 0.35), plain(g.color), 0.12);
            }
            "police_cap" => {
                wear(ward, "police_cap", "hat", cloth("hat"), dyed("fabric", g), 0.08);
                wear(ward, "police_peak", "hat_peak", Mat::Plain("peak".into(), 0.18), plain([0.012, 0.012, 0.014]), 0.0);
            }
            k => {
                let tex = pack().asset(k).tex.clone();
                wear(ward, k, "hat", cloth("hat"), dyed(&tex, g), 0.08);
            }
        }
    }
    // --- what outer layers hide of the inner ones
    let n = covers.len();
    let mut over = vec![vec![false; ward.body.v.len()]; n];
    let mut acc = vec![false; ward.body.v.len()];
    for k in (0..n).rev() {
        over[k] = acc.clone();
        if !covers[k].is_empty() {
            for (a, c) in acc.iter_mut().zip(ward.inside(&covers[k], 1)) {
                *a |= c;
            }
        }
    }
    let mut out = vec![];
    for (mut p, near, layer) in pieces {
        if !near.is_empty() {
            ward.hide_under(&mut p, &near, &over[layer]);
        }
        p.compact();
        pin_cloth(&mut p, ward.body);
        out.push(p);
    }
    out
}

/// Skirts, dresses and coat tails hang: pinned at the waist, free towards the hem.
fn pin_cloth(p: &mut Piece, b: &Body) {
    let (top, free) = match p.name.as_str() {
        "skirt" => (b.at("pelvis").y + 0.02 * b.marks.height, 0.10),
        "dress" => (b.at("pelvis").y, 0.14),
        "coat_skirt" => (b.at("pelvis").y, 0.16),
        _ => return,
    };
    p.pin = p.pos.iter().map(|v| 1.0 - sstep(0.0, free * b.marks.height, top - v.y)).collect();
    p.sim = format!("cloth:{}", if p.name == "coat_skirt" { "coat" } else { &p.name });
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
        let round = worn.iter().any(|x| x.name == "hat" && x.tex.starts_with("fedora"));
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
