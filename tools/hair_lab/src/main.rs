#![allow(dead_code)]
mod charstudio { pub mod human; }
mod vehicle { pub mod materials { pub fn srgb_to_linear(c: f32) -> f32 { if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } } } }
use charstudio::human::{self, pack, profile, Mat};
use glam::{Vec2, Vec3};
use rayon::prelude::*;
use std::collections::HashMap;

struct Tex { m: Vec<(usize, usize, Vec<[f32; 4]>)> }
impl Tex {
    fn new(im: image::RgbaImage) -> Tex {
        let l = |c: u8| (c as f32 / 255.0).powf(2.2);
        let (mut w, mut h) = (im.width() as usize, im.height() as usize);
        let mut v: Vec<[f32; 4]> = im.pixels().map(|p| [l(p[0]), l(p[1]), l(p[2]), p[3] as f32 / 255.0]).collect();
        let mut m = vec![(w, h, v.clone())];
        while w > 1 && h > 1 {
            let (a, b) = (w / 2, h / 2);
            v = (0..a * b).map(|i| { let (x, y) = (i % a * 2, i / a * 2); std::array::from_fn(|k| (v[y * w + x][k] + v[y * w + x + 1][k] + v[(y + 1) * w + x][k] + v[(y + 1) * w + x + 1][k]) * 0.25) }).collect();
            (w, h) = (a, b);
            m.push((w, h, v.clone()));
        }
        Tex { m }
    }
    fn at(&self, uv: Vec2, lod: usize) -> [f32; 4] {
        let (w, h, v) = &self.m[lod.min(self.m.len() - 1)];
        let (x, y) = (uv.x.rem_euclid(1.0) * *w as f32 - 0.5, uv.y.rem_euclid(1.0) * *h as f32 - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let g = |x: f32, y: f32| v[(y as isize).rem_euclid(*h as isize) as usize * w + (x as isize).rem_euclid(*w as isize) as usize];
        let (a, b, c, d) = (g(x0, y0), g(x0 + 1.0, y0), g(x0, y0 + 1.0), g(x0 + 1.0, y0 + 1.0));
        std::array::from_fn(|k| (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy)
    }
}

struct T { p: [Vec3; 3], n: [Vec3; 3], uv: [Vec2; 3], o: [f32; 3], piece: usize }

fn hashf(mut x: u32) -> f32 { x ^= x >> 16; x = x.wrapping_mul(0x7feb352d); x ^= x >> 15; x = x.wrapping_mul(0x846ca68b); x ^= x >> 16; (x >> 8) as f32 / 16777216.0 }
fn mix(a: Vec3, b: Vec3, t: f32) -> Vec3 { a + (b - a) * t }
fn ss(a: f32, b: f32, x: f32) -> f32 { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }

/// (colour, alpha, tone)
fn strand(tx: [f32; 4], base: Vec3, uv: Vec2) -> (Vec3, f32) {
    let (iu, iv) = (uv.x.floor(), uv.y.floor());
    let tone = (iu % 16.0) / 15.0;
    let grey = iv / 15.0;
    let l = (tx[0] * 2.0) * (tone * 2.0);
    let g = grey + (ss(tx[1] - 0.06, tx[1] + 0.06, grey * 1.12 - 0.06) - grey) * ss(0.01, 0.08, tx[2]);
    let pig = Vec3::from_array([0, 1, 2].map(|i| base[i].max(1e-4).powf((1.2 - 0.2 * l).clamp(0.8, 1.3)))) * (0.55 + 0.45 * l) ;
    let gc = Vec3::from(human::groom::GREY) * (0.45 + 0.55 * l.min(1.3));
    (mix(pig, gc, g), l)
}

fn hair_light(alb: Vec3, l: f32, n: Vec3, t: Vec3, v: Vec3, ld: Vec3, o: f32) -> Vec3 {
    let sun = Vec3::new(3.0, 2.8, 2.5);
    let sky = Vec3::new(0.55, 0.62, 0.72);
    let ndl = n.dot(ld);
    let lum = alb.dot(Vec3::new(0.21, 0.72, 0.07));
    let ao = o + (1.0 - o) * (lum.max(0.0).sqrt() * 1.0).min(1.0) * 0.7;
    let tl = t.dot(ld);
    let sinl = (1.0 - tl * tl).max(0.0).sqrt();
    let dif = (ndl * 0.75 + 0.25).clamp(0.0, 1.0) * (0.5 + 0.5 * sinl);
    let h = (v + ld).normalize();
    let sh = (l - 1.0) * 0.10;
    let lobe = |shift: f32, e: f32| { let tt = (t + n * (shift + sh)).normalize(); let d = tt.dot(h); (1.0 - d * d).max(0.0).sqrt().powf(e) * (e + 2.0) / (8.0 * 3.14159) };
    let f = 0.046 + 0.954 * (1.0 - v.dot(h).max(0.0)).powi(5);
    let az = (0.5 + 0.5 * (v - t * v.dot(t)).normalize_or_zero().dot((ld - t * ld.dot(t)).normalize_or_zero())).max(0.0).sqrt();
    let sp = Vec3::splat(lobe(-0.08, 60.0) * f.min(0.25) * 0.3 * az) + alb * lobe(0.12, 18.0) * 0.30;
    let up = 0.5 + 0.5 * n.y;
    alb * sun * dif * (0.5 + 0.5 * ao) * ao + sun * 3.14 * sp * (ndl + 0.3).clamp(0.0, 1.0) * ao * 0.6 + alb * sky * (0.35 + 0.65 * up) * ao + sky * 0.02 * ao * ao
}

fn render(c: &human::Character, tex: &HashMap<String, Tex>, view: &str, size: usize) -> image::RgbImage {
    let (dist, up, look, fov, turn): (f32, f32, f32, f32, f32) = match view {
        "face" => (0.95, 0.94, 0.925, 22.0, 18.0), "profile" => (0.95, 0.94, 0.925, 24.0, 85.0), "back" => (1.0, 0.95, 0.91, 26.0, 160.0),
        "top" => (0.95, 1.25, 0.95, 22.0, 20.0), "half" => (1.6, 0.9, 0.82, 26.0, 25.0), "eyes" => (0.7, 0.94, 0.94, 9.0, 12.0), _ => (0.95, 0.94, 0.925, 22.0, 0.0),
    };
    const S: usize = 3;
    let w = size * S;
    let tall = c.body.marks.height;
    let t = turn.to_radians();
    let eye = Vec3::new(t.sin() * dist, tall * up, t.cos() * dist);
    let at = Vec3::new(0.0, tall * look, 0.0);
    let f = (at - eye).normalize();
    let r = f.cross(Vec3::Y).normalize();
    let u = r.cross(f);
    let z = 1.0 / (fov.to_radians() * 0.5).tan();
    let proj = |p: Vec3| { let d = p - eye; let k = d.dot(f); Vec3::new((d.dot(r) * z / k + 1.0) * 0.5 * w as f32, (1.0 - d.dot(u) * z / k) * 0.5 * w as f32, k) };
    let ld = Vec3::new(-0.55, 0.62, 0.75).normalize();
    // sun shadow map
    let (lr, lu) = { let a = ld.cross(Vec3::Y).normalize(); (a, a.cross(ld)) };
    const SM: usize = 1400;
    let sc = SM as f32 / 0.75;
    let c0 = Vec3::new(0.0, tall * 0.9, 0.0);
    let sp = |p: Vec3| { let d = p - c0; Vec3::new(d.dot(lr) * sc + SM as f32 * 0.5, d.dot(lu) * sc + SM as f32 * 0.5, d.dot(ld)) };
    let mut tris: Vec<T> = vec![];
    for (pi, p) in c.pieces.iter().enumerate() {
        if p.mat == Mat::Cornea { continue; }
        for t in &p.tris {
            let t = t.map(|i| i as usize);
            if t.iter().all(|&i| p.pos[i].y < tall * 0.62) { continue; }
            tris.push(T { p: t.map(|i| p.pos[i]), n: t.map(|i| p.nrm[i]), uv: t.map(|i| Vec2::from(p.uv[i])), o: t.map(|i| if p.occl.is_empty() { 1.0 } else { p.occl[i] }), piece: pi });
        }
    }
    let mut sm = vec![-9.0f32; SM * SM];
    for t in &tris {
        let q = t.p.map(sp);
        each(&q, SM, |i, b| { let d = q[0].z * b.x + q[1].z * b.y + q[2].z * b.z; if d > sm[i] { sm[i] = d; } }, 0, SM);
    }
    let bands = 64;
    let bh = w.div_ceil(bands);
    let scr: Vec<[Vec3; 3]> = tris.iter().map(|t| t.p.map(proj)).collect();
    let rows: Vec<Vec<Vec3>> = (0..bands).into_par_iter().map(|bi| {
        let (y0, y1) = (bi * bh, ((bi + 1) * bh).min(w));
        let mut zb = vec![(f32::MAX, u32::MAX, Vec3::ZERO); w * (y1.max(y0) - y0)];
        for (ti, t) in tris.iter().enumerate() {
            let q = &scr[ti];
            if q.iter().any(|x| x.z < 0.05) { continue; }
            let pc = &c.pieces[t.piece];
            let cut = matches!(pc.mat, Mat::HairCards | Mat::Beard | Mat::Brow | Mat::Lash);
            let tx = tex.get(&pc.tex);
            let lod = lod(t, q, tx);
            let hsh = (t.uv[0].x.floor() * 7.0 + t.uv[0].y.floor() * 131.0) as u32 * 977 + (ti as u32 / 2) * 31;
            each(q, w, |i, b| {
                let iz = b.x / q[0].z + b.y / q[1].z + b.z / q[2].z;
                let d = 1.0 / iz;
                let j = i - y0 * w;
                if d >= zb[j].0 { return; }
                let pb = Vec3::new(b.x / q[0].z, b.y / q[1].z, b.z / q[2].z) * d;
                if cut && let Some(tx) = tx {
                    let a = tx.at(t.uv[0] * pb.x + t.uv[1] * pb.y + t.uv[2] * pb.z, lod)[3];
                    let g = pc.tex.starts_with("strands");
                    let h = hashf((i as u32).wrapping_mul(2654435761) ^ hsh);
                    if a < if g { h.max(0.02) } else { 0.25 + 0.4 * h } { return; }
                }
                zb[j] = (d, ti as u32, pb);
            }, y0, y1);
        }
        zb.iter().enumerate().map(|(j, (_, ti, b))| {
            if *ti == u32::MAX { let y = (y0 + j / w) as f32 / w as f32; return mix(Vec3::new(0.42, 0.50, 0.58), Vec3::new(0.20, 0.27, 0.16), ss(0.35, 0.8, y)); }
            let t = &tris[*ti as usize];
            let pc = &c.pieces[t.piece];
            let p = t.p[0] * b.x + t.p[1] * b.y + t.p[2] * b.z;
            let n = (t.n[0] * b.x + t.n[1] * b.y + t.n[2] * b.z).normalize_or(Vec3::Z);
            let uv = t.uv[0] * b.x + t.uv[1] * b.y + t.uv[2] * b.z;
            let o = t.o[0] * b.x + t.o[1] * b.y + t.o[2] * b.z;
            let v = (eye - p).normalize();
            let q = sp(p + n * 0.004);
            let mut sh = 0.0;
            for k in 0..16 {
                let (dx, dy) = ((hashf(j as u32 * 16 + k) - 0.5) * 12.0, (hashf(j as u32 * 16 + k + 77777) - 0.5) * 12.0);
                let (x, y) = ((q.x + dx) as isize, (q.y + dy) as isize);
                if x < 0 || y < 0 || x as usize >= SM || y as usize >= SM || sm[y as usize * SM + x as usize] < q.z + 0.004 { sh += 1.0 / 16.0; }
            }
            let tx = tex.get(&pc.tex);
            let s = tx.map_or([1.0; 4], |x| x.at(uv, lod(t, &scr[*ti as usize], tx)));
            let tint = Vec3::from(pc.tint);
            let mut alb = Vec3::new(s[0], s[1], s[2]) * tint;
            if matches!(pc.mat, Mat::HairCards | Mat::Beard | Mat::Brow | Mat::Lash) {
                let mut l = 1.0;
                if pc.tex.starts_with("strands") { (alb, l) = strand(s, tint, t.uv[0] * 0.34 + t.uv[1] * 0.33 + t.uv[2] * 0.33); }
                // strand direction from the uvs
                let (e1, e2) = (t.p[1] - t.p[0], t.p[2] - t.p[0]);
                let (d1, d2) = (t.uv[1] - t.uv[0], t.uv[2] - t.uv[0]);
                let det = d1.x * d2.y - d2.x * d1.y;
                let td = ((e2 * d1.x - e1 * d2.x) * det.signum()).normalize_or(Vec3::NEG_Y);
                let td = if s[2] < 0.03 && pc.tex.starts_with("strands") { Vec3::NEG_Y } else { td };
                let td = (td - n * td.dot(n)).normalize_or(td);
                let lit = hair_light(alb, l, n, td, v, ld, o);
                let dark = hair_light(alb, l, n, td, v, -ld, o);
                return dark.lerp(lit, 0.12 + 0.88 * sh);
            }
            let n = if n.dot(v) < -0.2 { -n } else { n };
            let dif = n.dot(ld).max(0.0) * sh;
            let sun = Vec3::new(3.0, 2.8, 2.5);
            let sss = Vec3::new(0.10, 0.03, 0.015) * sh;
            alb * (sun * dif + sun * sss + Vec3::new(0.55, 0.62, 0.72) * (0.4 + 0.6 * (0.5 + 0.5 * n.y)) * o)
        }).collect()
    }).collect();
    let px: Vec<Vec3> = rows.into_iter().flatten().collect();
    image::RgbImage::from_fn(size as u32, size as u32, |x, y| {
        let mut s = Vec3::ZERO;
        for j in 0..S { for i in 0..S { let p = px[(y as usize * S + j) * w + x as usize * S + i] * 0.62; s += p / (p + 0.9) * 1.35; } }
        let s = s / (S * S) as f32;
        image::Rgb(s.to_array().map(|c| (c.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8))
    })
}

fn lod(t: &T, q: &[Vec3; 3], tx: Option<&Tex>) -> usize {
    let Some(x) = tx else { return 0 };
    let a = (q[1] - q[0]).truncate().perp_dot((q[2] - q[0]).truncate()).abs().max(1e-3);
    let (d1, d2) = (t.uv[1] - t.uv[0], t.uv[2] - t.uv[0]);
    let ta = d1.perp_dot(d2).abs() * (x.m[0].0 * x.m[0].1) as f32;
    // (anisotropic filtering: across the strands decides)
    ((ta / a).max(1.0).log2() * 0.5 - 0.7).max(0.0).round() as usize
}

fn each(q: &[Vec3; 3], w: usize, mut f: impl FnMut(usize, Vec3), y0: usize, y1: usize) {
    let (a, b, c) = (q[0].truncate(), q[1].truncate(), q[2].truncate());
    let ar = (b - a).perp_dot(c - a);
    if ar.abs() < 1e-6 { return; }
    let lo = a.min(b).min(c);
    let hi = a.max(b).max(c);
    if hi.x < 0.0 || hi.y < y0 as f32 || lo.x > w as f32 || lo.y > y1 as f32 { return; }
    for y in (lo.y.max(y0 as f32) as usize)..=(hi.y as usize).min(y1.max(1) - 1) {
        for x in (lo.x.max(0.0) as usize)..=(hi.x as usize).min(w - 1) {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let (u, v, s) = ((c - b).perp_dot(p - b) / ar, (a - c).perp_dot(p - c) / ar, (b - a).perp_dot(p - a) / ar);
            if u >= 0.0 && v >= 0.0 && s >= 0.0 { f(y * w + x, Vec3::new(u, v, s)); }
        }
    }
}

/// lab out.jpg size views json...   |  lab atlas out.png  |  lab glb dir name json ...
fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a[1] == "atlas" {
        let im = human::strands::atlas();
        let g = image::RgbImage::from_fn(im.width(), im.height(), |x, y| { let p = im.get_pixel(x, y); let v = (p[0] as u32 * p[3] as u32 / 255) as u8; image::Rgb([v, v, if p[3] == 0 { 60 } else { v }]) });
        g.save(&a[2]).unwrap();
        return;
    }
    if a[1] == "glb" {
        for w in a[3..].chunks(2) {
            let r = profile::resolve(&serde_json::from_str(&w[1]).unwrap()).unwrap();
            let c = human::generate(&r);
            let b = human::glb::write(&c);
            std::fs::write(format!("{}/{}.glb", a[2], w[0]), human::glb::embed(&b).unwrap()).unwrap();
        }
        return;
    }
    let size: usize = a[2].parse().unwrap();
    let views: Vec<&str> = a[3].split(',').collect();
    let mut tex: HashMap<String, Tex> = HashMap::new();
    let mut out = image::RgbImage::new((size * views.len().max(1)) as u32, (size * (a.len() - 4)) as u32);
    for (row, j) in a[4..].iter().enumerate() {
        let r = profile::resolve(&serde_json::from_str(j).unwrap()).unwrap_or_else(|e| panic!("{e}"));
        let c = human::generate(&r);
        let hv: usize = c.pieces.iter().filter(|p| p.mat == Mat::HairCards).map(|p| p.pos.len()).sum();
        println!("{j}: {} v, hair {hv}, {:.0} ms {:?}", c.stats.vertices, c.stats.ms_total, c.stats.stages.iter().map(|s| (s.0, s.1 as i32)).collect::<Vec<_>>());
        for p in &c.pieces { if !p.tex.is_empty() && !tex.contains_key(&p.tex) { tex.insert(p.tex.clone(), Tex::new(pack::texture(&p.tex).unwrap())); } }
        for (k, v) in views.iter().enumerate() {
            let im = render(&c, &tex, v, size);
            image::imageops::replace(&mut out, &im, (k * size) as i64, (row * size) as i64);
        }
    }
    out.save(&a[1]).unwrap();
}
