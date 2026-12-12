//! (ground agent) Cave mouths (AUDIT W11): dark openings under an overhang at the foot of cliffs, in the rocks that
//! hold caves: the limestone of karst country (most at the feet of its towers and the walls of its sinkholes) and the
//! sandstone of canyon country. Like the arches they are placed rock, not cut into the height field: a mouth is a
//! buttress of rock standing against the foot of the wall, its back buried in it, with an opening under a brow that
//! overhangs it and a short passage behind that runs back into the dark. It is made to be seen from outside (from
//! some 5 m up); nobody walks in yet: the walker is kept out of it (`collider`).
//!
//! Placement is seeded and sparse, on the arches' lattice of cells about a kilometre across (`arches::cell_of`): a cell
//! of limestone or canyon country may hold one or two mouths, at spots found from the height field by rule: level
//! ground at the foot of a wall that rises steeply for a dozen metres or more.
//!
//! The mesh lives in unit space, the opening one unit wide: x across it, y up from its sill, z out of the wall.

use crate::arches::{canyon_at, CellKey};
use crate::procgen::{BodyData, Stamp, WPos};
use crate::treegen::{Mesh, MAT_SOLID};
use glam::{DMat3, DVec3, Vec3};

/// The mesh shapes: (opening height, passage depth, how far the brow overhangs), per unit of width.
const SHAPES: [[f32; 3]; 4] = [[0.75, 0.6, 0.12], [0.95, 0.7, 0.18], [0.6, 0.55, 0.10], [0.85, 0.65, 0.15]];
/// Each shape's opening is lopsided its own way: (how much higher one shoulder stands, how far it leans over).
const SKEW: [[f32; 2]; 4] = [[0.22, -0.10], [-0.26, 0.12], [0.16, 0.08], [-0.18, -0.14]];
pub const VARIANTS: usize = 4;
/// How far into the wall the buttress reaches behind its sill (buried), per unit of width.
const BACK: f32 = 1.4;
/// How far the passage reaches back behind the sill. The passage has to stay in front of the wall (a tower's wall is
/// near sheer, and the height field hides anything behind it), so it is none: the front stands out of the wall by the
/// passage's depth, and only the buttress's sides and top run back into the wall and are lost in it.
const SUNK: f32 = 0.0;

/// One cave mouth on a body.
#[derive(Clone, Copy, Debug)]
pub struct Cave {
    /// the middle of the opening's sill, on the ground at the wall's foot, body frame
    pub base: DVec3,
    /// across the opening, up, and out of the wall (the way it faces)
    pub ex: DVec3,
    pub up: DVec3,
    pub ez: DVec3,
    /// the opening's width, metres
    pub w: f32,
    pub variant: u8,
    /// limestone (true) or sandstone
    pub lime: bool,
}

impl Cave {
    /// The rock's colour (the mesh is grey; the entity colour tints it).
    pub fn tint(&self) -> [f32; 3] {
        if self.lime { [0.15, 0.143, 0.128] } else { [0.27, 0.16, 0.10] }
    }
    /// The rotation (columns) and scale of the unit mesh.
    pub fn frame(&self) -> (DMat3, Vec3) {
        (DMat3::from_cols(self.ex, self.up, self.ez), Vec3::splat(self.w))
    }
    /// (opening height, passage depth, the front of the buttress out from the sill), metres.
    pub fn dims(&self) -> (f32, f32, f32) {
        let s = SHAPES[self.variant as usize];
        (s[0] * self.w, s[1] * self.w, (s[1] - SUNK) * self.w)
    }
    /// A sphere that keeps the walker out of the rock: (centre, radius).
    pub fn collider(&self) -> (DVec3, f32) {
        let (h, _, f) = self.dims();
        (self.base + self.up * (0.45 * h) as f64 + self.ez * (0.45 * f) as f64, 0.55 * f.max(0.9 * self.w))
    }
}

fn hash(a: u32, b: u32) -> u32 {
    crate::procgen::hash3(a as i32, b as i32, 0x5c4e, 0x9a1)
}

fn rnd(a: u32, b: u32) -> f32 {
    (hash(a, b) >> 8) as f32 / 16_777_216.0
}

/// The cave mouths a cell holds (the same every time for the same body and edits). Finding them reads the height
/// field some hundreds of times, and the plants' tiles ask for the same cells again and again (`arches::clear_tile`):
/// the answers are kept.
pub fn cell_caves(key: CellKey, depth: u32, body: &BodyData, stamps: &[Stamp], out: &mut Vec<Cave>) {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static KEPT: OnceLock<Mutex<HashMap<(u64, u8, u32, u32), Vec<Cave>>>> = OnceLock::new();
    if body.climate.is_none() {
        return;
    }
    let mut tag = (body.seed as u64) << 32 ^ body.radius.to_bits() ^ (depth as u64) << 56;
    // (and what else a planet's change of recipe moves)
    for v in [body.max_height.to_bits(), body.min_height.to_bits(), body.sea_level.to_bits(), body.climate.as_ref().map_or(0, |c| c.cell_biome.iter().fold(0u32, |h, b| h.wrapping_mul(31) ^ *b as u32))] {
        tag = (tag ^ v as u64).wrapping_mul(0x100_0000_01b3);
    }
    for st in stamps {
        for v in [st.center.i.x as u32, st.center.i.y as u32, st.center.i.z as u32, st.radius.to_bits(), st.height.to_bits(), st.kind.to_bits(), st.falloff.to_bits()] {
            tag = (tag ^ v as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    let k = (tag, key.face, key.x, key.y);
    let kept = KEPT.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(v) = kept.lock().unwrap().get(&k) {
        out.extend_from_slice(v);
        return;
    }
    let mut v = vec![];
    find_caves(key, depth, body, stamps, &mut v);
    let mut m = kept.lock().unwrap();
    if m.len() > 20_000 {
        m.clear();
    }
    m.insert(k, v.clone());
    out.extend(v);
}

fn find_caves(key: CellKey, depth: u32, body: &BodyData, stamps: &[Stamp], out: &mut Vec<Cave>) {
    let r = body.radius;
    let geo = crate::forest::tile_geo(key.face as usize, depth, key.x, key.y, r);
    let (ex, up, ez) = (geo.frame.col(0), geo.frame.col(1), geo.frame.col(2));
    let cell = r * std::f64::consts::FRAC_PI_2 / (1u64 << depth) as f64;
    let id = (key.face as u32).wrapping_mul(0x9e37_79b9) ^ key.x.wrapping_mul(0x85eb_ca6b) ^ key.y.wrapping_mul(0xc2b2_ae35) ^ body.seed.wrapping_mul(0x27d4_eb2f) ^ 0xca7e;
    let height = |d: DVec3| body.height_dir(d, stamps);
    let dir_at = |o: DVec3| (geo.origin + o).normalize();
    // (the rock of the cell: limestone, with karst the more; or canyon country)
    let p0 = WPos::from_d(up * r);
    let h_c = height(up);
    if body.has_water && h_c < body.sea_level - 50.0 {
        return;
    }
    let lime = crate::shape::limestone(p0, body.seed);
    let karst = body.karst_at(p0, up.as_vec3()).map_or(0.0, |k| k.0 + k.1);
    let mesas = canyon_at(body, up, h_c);
    let (chance, most) = if lime > 0.4 { ((0.25 + 0.6 * karst).min(0.9), 1 + (karst > 0.5) as usize) } else { (0.35 * mesas, 1) };
    if chance <= 0.0 || rnd(id, 1) > chance {
        return;
    }
    let start = out.len();
    for attempt in 0..48u32 {
        if out.len() - start >= most {
            break;
        }
        let off = ex * ((rnd(id, 300 + attempt) as f64 - 0.5) * 0.9 * cell) + ez * ((rnd(id, 400 + attempt) as f64 - 0.5) * 0.9 * cell);
        let h0 = height(dir_at(off));
        if body.has_water && h0 < body.sea_level + 1.0 {
            continue;
        }
        // the way the ground rises most steeply within 14 m: a wall
        let mut best: Option<(f32, DVec3)> = None;
        for k in 0..8 {
            let a = k as f64 / 8.0 * std::f64::consts::TAU + rnd(id, 200 + attempt) as f64;
            let dir = ex * a.cos() + ez * a.sin();
            let rise = height(dir_at(off + dir * 14.0)) - h0;
            if rise > 8.0 && best.is_none_or(|b| rise > b.0) {
                best = Some((rise, dir));
            }
        }
        let Some((_, into)) = best else { continue };
        // its foot: where the rise starts
        let mut e = 0.0;
        while e < 14.0 && height(dir_at(off + into * e)) - h0 < 1.2 {
            e += 1.0;
        }
        let foot = off + into * (e - 1.0).max(0.0);
        let hf = height(dir_at(foot));
        // a wall that goes on up behind, and level ground in front for the buttress to stand on
        let w = 3.5 + 7.0 * rnd(id, 500 + attempt);
        let front = (w * 1.3).max(6.0) as f64;
        let up8 = height(dir_at(foot + into * 8.0)) - hf;
        let up16 = height(dir_at(foot + into * 16.0)) - hf;
        let side = up.cross(into).normalize();
        let lv = [foot - into * front, foot - into * front * 0.5 + side * (w as f64 * 0.8), foot - into * front * 0.5 - side * (w as f64 * 0.8)];
        if up8 < 6.0 || up16 < 12.0 || lv.iter().any(|o| (height(dir_at(*o)) - hf).abs() > 0.12 * w + 0.6) {
            continue;
        }
        // (the wall has to be high enough to hold a buttress the opening's size)
        let w = w.min(up16 * 0.55).max(3.0);
        let d = dir_at(foot);
        let base = d * (r + hf as f64 - 0.05 * w as f64);
        if out[start..].iter().any(|c| c.base.distance(base) < 60.0) {
            continue;
        }
        let ezc = (-into - d * (-into).dot(d)).normalize();
        let exc = d.cross(ezc).normalize();
        out.push(Cave { base, ex: exc, up: d, ez: ezc, w, variant: (hash(id, 600 + attempt) % VARIANTS as u32) as u8, lime: lime > 0.4 });
    }
}

// ------------------------------------------------------------------ the mesh

fn vnoise(p: Vec3, s: u32) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let h = |dx: i32, dy: i32, dz: i32| (crate::procgen::hash3(i.x as i32 + dx, i.y as i32 + dy, i.z as i32 + dz, s) >> 8) as f32 / 8_388_608.0 - 1.0;
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x0 = l(l(h(0, 0, 0), h(1, 0, 0), u.x), l(h(0, 1, 0), h(1, 1, 0), u.x), u.y);
    let x1 = l(l(h(0, 0, 1), h(1, 0, 1), u.x), l(h(0, 1, 1), h(1, 1, 1), u.x), u.y);
    l(x0, x1, u.z)
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A grid of points (rows of the same length) made into triangles, each facing the way `face` says at its middle,
/// with normals from the faces round each point.
struct Sheet {
    pts: Vec<Vec<Vec3>>,
    col: Vec<Vec<(f32, f32)>>,
}

fn add_sheet(m: &mut Mesh, s: &Sheet, face: &dyn Fn(Vec3) -> Vec3) {
    let rows = s.pts.len();
    let cols = s.pts[0].len();
    let mut nrm = vec![vec![Vec3::ZERO; cols]; rows];
    let mut tris = vec![];
    for j in 0..rows - 1 {
        for i in 0..cols - 1 {
            for t in [[(j, i), (j + 1, i), (j + 1, i + 1)], [(j, i), (j + 1, i + 1), (j, i + 1)]] {
                let p = t.map(|(a, b)| s.pts[a][b]);
                let mut n = (p[1] - p[0]).cross(p[2] - p[0]);
                if n.length_squared() < 1e-12 {
                    continue;
                }
                let mut t = t;
                if n.dot(face((p[0] + p[1] + p[2]) / 3.0)) < 0.0 {
                    t.swap(1, 2);
                    n = -n;
                }
                for (a, b) in t {
                    nrm[a][b] += n;
                }
                tris.push(t);
            }
        }
    }
    let base = m.vertices.len() as u32;
    for j in 0..rows {
        for i in 0..cols {
            let (c, ao) = s.col[j][i];
            // (a point no triangle of any size touches takes the way the sheet faces)
            let nv = if nrm[j][i].length_squared() > 1e-12 { nrm[j][i].normalize() } else { face(s.pts[j][i]).try_normalize().unwrap_or(Vec3::Y) };
            m.vert(s.pts[j][i], nv, Vec3::splat(c), 0.0, [i as f32 / (cols - 1) as f32, j as f32 / (rows - 1) as f32], MAT_SOLID, ao);
        }
    }
    for t in tris {
        for (a, b) in t {
            m.indices.push(base + (a * cols + b) as u32);
        }
    }
}

/// The mesh of a mouth's shape `v` (`lod` 0 near, 1 far).
pub fn mesh(v: usize, lod: u32) -> Mesh {
    let [ah, depth, brow] = SHAPES[v];
    let seed = 0xca7e + v as u32 * 97;
    let n = if lod == 0 { 28 } else { 10 };
    let zf = depth - SUNK;
    let [sk, lean] = SKEW[v];
    // (the same lumps for every surface, so the seams between them stay closed)
    let lump = |p: Vec3| {
        let o = p * 1.7;
        let q = p * 4.0;
        let r = p * 9.0;
        // (big blocks and bulges, then lumps, then grain: a mass of rock, not a dome)
        Vec3::new(vnoise(o, seed + 9), vnoise(o, seed + 10), vnoise(o, seed + 11)) * 0.17
            + Vec3::new(vnoise(q, seed + 1), vnoise(q, seed + 2), vnoise(q, seed + 3)) * 0.07
            + Vec3::new(vnoise(r, seed + 4), vnoise(r, seed + 5), vnoise(r, seed + 6)) * 0.025
    };
    let th = |i: usize| i as f32 / (n - 1) as f32 * std::f32::consts::PI;
    // the opening's outline at a depth t into the passage (0 at the mouth, 1 at its end): narrower, lower, and wandering
    let open_pt = |i: usize, t: f32| {
        let (c, s) = (th(i).cos(), th(i).sin());
        let sc = 1.0 - 0.3 * t;
        // (not an arch: one shoulder squarer and higher than the other, the top leaning over, a ragged rim)
        let e = if c * sk > 0.0 { 0.6 } else { 1.1 };
        let rim = vnoise(Vec3::new(i as f32 * 0.55, t * 2.0, 0.5), seed + 12);
        let y = ah * (1.0 - 0.25 * t) * s.abs().powf(0.85) * (1.0 + sk * c) * (1.0 + 0.08 * rim);
        let x = 0.5 * sc * c.signum() * c.abs().powf(e) + lean * y / ah + 0.05 * rim * s + 0.08 * t * vnoise(Vec3::new(t * 3.0, 0.0, 0.0), seed + 7);
        Vec3::new(x, y, zf - t * depth)
    };
    // the buttress's outline at z: wider and higher towards the wall it runs into, buried at its sides
    let outer_pt = |i: usize, z: f32| {
        let (c, s) = (th(i).cos(), th(i).sin());
        let tb = smooth(zf, -BACK, z);
        // (low at the front, flaring and rising into the wall behind, so from the side it reads as the wall's foot)
        let aw = 1.15 + 0.8 * tb;
        let hh = ah + 0.45 + 1.8 * tb;
        // (a squarish block, its top falling a little to one side, not a dome)
        let tilt = 0.25 * c;
        Vec3::new(aw * c.signum() * c.abs().powf(0.3), -0.45 + (hh + 0.45 + tilt) * s.abs().powf(0.35), z)
    };
    let mut m = Mesh::default();
    let shade = |p: Vec3| 0.9 + 0.1 * vnoise(p * 3.0, seed + 8);
    // the front: from the opening's lip (the brow forward over it) out and back to the buttress's sides
    {
        let rings = if lod == 0 { 6 } else { 3 };
        let mut s = Sheet { pts: vec![], col: vec![] };
        for k in 0..rings {
            let u = k as f32 / (rings - 1) as f32;
            let (mut row, mut col) = (vec![], vec![]);
            for i in 0..n {
                let a = open_pt(i, 0.0) + Vec3::new(0.0, 0.0, brow * th(i).sin());
                let b = outer_pt(i, zf - 0.3);
                let mut p = a.lerp(b, u);
                p.z = a.z + (b.z - a.z) * u * u + 0.06 * (u * (1.0 - u));
                p += lump(p);
                row.push(p);
                // (darker at the lip, where the light falls off into the opening)
                col.push((shade(p) * (0.55 + 0.45 * smooth(0.0, 0.4, u)), 0.6 + 0.4 * smooth(0.0, 0.5, u)));
            }
            s.pts.push(row);
            s.col.push(col);
        }
        add_sheet(&mut m, &s, &|_| Vec3::Z);
    }
    // the outside of the buttress, back into the wall
    {
        let rings = if lod == 0 { 7 } else { 3 };
        let mut s = Sheet { pts: vec![], col: vec![] };
        for k in 0..rings {
            let z = (zf - 0.3) + (-BACK - (zf - 0.3)) * k as f32 / (rings - 1) as f32;
            let (mut row, mut col) = (vec![], vec![]);
            for i in 0..n {
                let mut p = outer_pt(i, z);
                p += lump(p);
                row.push(p);
                col.push((shade(p), 1.0));
            }
            s.pts.push(row);
            s.col.push(col);
        }
        add_sheet(&mut m, &s, &|p| Vec3::new(p.x, p.y - 0.2, 0.0));
    }
    // the passage: its walls and roof, into the dark
    let rings = if lod == 0 { 8 } else { 3 };
    let dark = |t: f32| ((0.5 * (1.0 - smooth(0.0, 0.8, t)) + 0.03).min(1.0), 1.0 - 0.92 * smooth(0.0, 0.7, t));
    {
        let mut s = Sheet { pts: vec![], col: vec![] };
        for k in 0..rings {
            let t = k as f32 / (rings - 1) as f32;
            let (mut row, mut col) = (vec![], vec![]);
            for i in 0..n {
                let mut p = open_pt(i, t);
                if k == 0 {
                    p.z += brow * th(i).sin();
                }
                p += lump(p);
                row.push(p);
                let (c, ao) = dark(t);
                col.push((c * shade(p), ao));
            }
            s.pts.push(row);
            s.col.push(col);
        }
        add_sheet(&mut m, &s, &|p| Vec3::new(-p.x, -(p.y - ah * 0.4), 0.0));
    }
    // its floor, and the end of it
    {
        let mut s = Sheet { pts: vec![], col: vec![] };
        for k in 0..rings {
            let t = k as f32 / (rings - 1) as f32;
            let (a, b) = (open_pt(0, t), open_pt(n - 1, t));
            let row: Vec<Vec3> = (0..4).map(|j| { let p = a.lerp(b, j as f32 / 3.0); p + lump(p) }).collect();
            let (c, ao) = dark(t);
            s.col.push(row.iter().map(|p| (c * shade(*p), ao)).collect());
            s.pts.push(row);
        }
        add_sheet(&mut m, &s, &|_| Vec3::Y);
        let end: Vec<Vec3> = (0..n).map(|i| open_pt(i, 1.0) + lump(open_pt(i, 1.0))).collect();
        // (its middle low on the floor, so the fan closes the end down to the floor between the opening's feet)
        let mid = Vec3::new(0.0, 0.02, zf - depth - 0.05);
        let s = Sheet { pts: vec![end, vec![mid; n]], col: vec![vec![(0.02, 0.05); n], vec![(0.015, 0.03); n]] };
        add_sheet(&mut m, &s, &|_| Vec3::Z);
    }
    m
}

/// The name of a mouth's mesh among the entity meshes.
pub fn mesh_name(v: usize, lod: u32) -> String {
    format!("cavemouth:{v}:{lod}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Finds karst towers, cenotes and cave mouths on the test planet: `cargo test --release karst_scan -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn karst_scan() {
        use crate::universe::{Cosmos, Universe};
        let mut u = Universe::default_system(7, 320_000.0);
        u.system_mut().unwrap().bodies.iter_mut().find(|b| b.name == "Terra").unwrap().biomes = Some(crate::biomes::BiomeSel::Name("all".into()));
        let cosmos = Cosmos::build(u, 7, 40.0).unwrap();
        let b = cosmos.bodies[cosmos.home].data.clone();
        let mut n = 0;
        for la in -60..60 {
            for lo in -180..180 {
                let (lat, lon) = (la as f64 * 1.0 + 0.5, lo as f64 * 1.0 + 0.5);
                let d = crate::universe::dir_from_latlon(lat, lon);
                let p = WPos::from_d(d * b.radius);
                if let Some((k, t, _, _)) = b.karst_at(p, d.as_vec3()) {
                    if k > 0.5 && t > 0.5 {
                        println!("towers {lat} {lon} k {k:.2} t {t:.2}");
                        n += 1;
                    }
                }
            }
        }
        println!("{n} tower places");
        if let Ok(s) = std::env::var("SITE") {
            let v: Vec<f64> = s.split(',').map(|x| x.parse().unwrap()).collect();
            let d = crate::universe::dir_from_latlon(v[0], v[1]);
            let depth = crate::arches::depth_for(b.radius);
            let e = d.any_orthonormal_vector();
            let s2 = d.cross(e);
            let mut keys = vec![];
            for j in -6..=6 {
                for i in -6..=6 {
                    let k = crate::arches::cell_of(d * b.radius + e * (i as f64 * 400.0) + s2 * (j as f64 * 400.0), depth);
                    if !keys.contains(&k) { keys.push(k); }
                }
            }
            let mut all = vec![];
            for k in keys { cell_caves(k, depth, &b, &[], &mut all); }
            for c in &all {
                let (la, lo) = crate::universe::latlon_from_dir(c.base.normalize());
                println!("cave {la:.5} {lo:.5} w {:.1} lime {}", c.w, c.lime);
            }
            // cenotes: a grid scan round the site
            for j in -60..=60 {
                for i in -60..=60 {
                    let dd = (d * b.radius + e * (i as f64 * 40.0) + s2 * (j as f64 * 40.0)).normalize();
                    if let Some((_, _, f, dh)) = b.karst_at(WPos::from_d(dd * b.radius), dd.as_vec3()) {
                        if f == "cenote" && dh < -12.0 {
                            let (la, lo) = crate::universe::latlon_from_dir(dd);
                            println!("cenote {la:.5} {lo:.5} dh {dh:.1}");
                        }
                    }
                }
            }
        }
    }

    /// Every shape makes a closed-looking mesh with the opening facing out (+z) and its sill at the ground.
    #[test]
    fn meshes_are_sound() {
        for v in 0..VARIANTS {
            for lod in 0..2 {
                let m = mesh(v, lod);
                assert!(!m.indices.is_empty() && m.indices.len() % 3 == 0);
                assert!(m.vertices.iter().all(|x| x.pos.iter().all(|c| c.is_finite())));
                assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
                let zmax = m.vertices.iter().map(|x| x.pos[2]).fold(f32::MIN, f32::max);
                let ymin = m.vertices.iter().map(|x| x.pos[1]).fold(f32::MAX, f32::min);
                assert!(zmax > SHAPES[v][1] - SUNK && zmax < SHAPES[v][1] - SUNK + 0.6, "variant {v}: front at {zmax}");
                assert!(ymin < -0.3, "variant {v}: the sides are not buried ({ymin})");
            }
        }
    }
}
