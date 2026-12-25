// A small software renderer: triangles in, a sun-lit, shadowed, 2x supersampled picture out.
use crate::treegen::Mesh;
use glam::{Mat4, Quat, Vec3, Vec4};
#[derive(Clone, Copy)]
pub struct Tri { pub p: [Vec3; 3], pub n: [Vec3; 3], pub uv: [[f32; 2]; 3], pub col: [Vec3; 3], pub ao: [f32; 3], pub mat: u32, pub layer: u32, pub emissive: f32 }
#[derive(Default)]
pub struct Scene { pub tris: Vec<Tri>, /** lamps: place, colour x brightness, range */ pub lights: Vec<(Vec3, Vec3, f32)> }
pub fn decal(m: u32) -> bool { matches!(m, 43..=46 | 55..=57 | 64 | 66) }
impl Scene {
    pub fn mesh(&mut self, m: &Mesh, pos: Vec3, rot: Quat, scale: Vec3, tint: Vec3, emissive: f32) {
        let vs: Vec<_> = m.vertices.iter().map(|v| {
            let nv = v.normal; let f = |k: u32| ((nv >> k) & 255) as u8 as i8 as f32 / 127.0;
            let c = v.color; let g = |k: u32| ((c >> k) & 255) as f32 / 255.0;
            let col = Vec3::new(g(0), g(8), g(16)); let a = if v.flags & 255 == 67 { 0.0 } else { g(24) };
            (pos + rot * (Vec3::from(v.pos) * scale), (rot * (Vec3::new(f(0), f(8), f(16)) / scale.max(Vec3::splat(1e-4)))).normalize_or(Vec3::Y), v.uv, col * Vec3::ONE.lerp(tint, a), ((v.flags >> 8) & 255) as f32 / 255.0, v.flags & 255, ((v.flags >> 20) & 255) | if matches!(v.flags & 255, 65 | 67) { ((v.flags >> 16) & 15) << 8 } else { 0 })
        }).collect();
        for t in m.indices.chunks(3) {
            let (a, b, c) = (&vs[t[0] as usize], &vs[t[1] as usize], &vs[t[2] as usize]);
            self.tris.push(Tri { p: [a.0, b.0, c.0], n: [a.1, b.1, c.1], uv: [a.2, b.2, c.2], col: [a.3, b.3, c.3], ao: [a.4, b.4, c.4], mat: a.5, layer: a.6, emissive });
        }
    }
    pub fn prim(&mut self, kind: &str, pos: Vec3, rot: Quat, scale: Vec3, col: Vec3, emissive: f32) {
        let mut m = Mesh::default();
        match kind {
            "cylinder" | "cone" | "sphere" => {
                let n = 16; let rows = if kind == "sphere" { 8 } else { 1 };
                for i in 0..n { for j in 0..rows {
                    let pt = |i: usize, j: usize| { let a = i as f32 / n as f32 * std::f32::consts::TAU; let t = j as f32 / rows as f32;
                        let (r, y) = match kind { "sphere" => { let b = t * std::f32::consts::PI; (0.5 * b.sin(), -0.5 * b.cos()) } "cone" => (0.5 * (1.0 - t), t - 0.5), _ => (0.5, t - 0.5) };
                        Vec3::new(a.cos() * r, y, a.sin() * r) };
                    let q = [pt(i, j), pt(i, j + 1), pt(i + 1, j + 1), pt(i + 1, j)];
                    let id: Vec<u32> = q.iter().map(|p| { let nn = if kind == "sphere" { *p } else { Vec3::new(p.x, 0.0, p.z) }; m.vert(*p, nn, Vec3::ONE, 1.0, [0.0; 2], 6, 1.0) }).collect(); m.quad(id[0], id[1], id[2], id[3]);
                }
                if kind != "sphere" { let a = |k: usize| k as f32 / n as f32 * std::f32::consts::TAU; if kind == "cylinder" { let y = 0.5; let t: Vec<u32> = [Vec3::new(0.0, y, 0.0), Vec3::new(a(i).cos() * 0.5, y, a(i).sin() * 0.5), Vec3::new(a(i + 1).cos() * 0.5, y, a(i + 1).sin() * 0.5)].iter().map(|p| m.vert(*p, Vec3::Y, Vec3::ONE, 1.0, [0.0; 2], 6, 1.0)).collect(); m.tri(t[0], t[1], t[2]); } } }
            }
            _ => for ax in 0..3 { for s in [-1.0f32, 1.0] {
                let mut n = Vec3::ZERO; n[ax] = s; let mut u = Vec3::ZERO; u[(ax + 1) % 3] = 0.5; let mut v = Vec3::ZERO; v[(ax + 2) % 3] = 0.5; let c = n * 0.5;
                let id: Vec<u32> = [c - u - v, c + u - v, c + u + v, c - u + v].iter().map(|p| m.vert(*p, n, Vec3::ONE, 1.0, [0.0; 2], 6, 1.0)).collect(); m.quad(id[0], id[1], id[2], id[3]);
            } }
        }
        self.mesh(&m, pos, rot, scale, col, emissive);
    }
}
fn h(x: f32, y: f32) -> f32 { let mut v = (x as i32).wrapping_mul(374761393).wrapping_add((y as i32).wrapping_mul(668265263)); v = (v ^ (v >> 13)).wrapping_mul(1274126177); ((v ^ (v >> 16)) & 0xffff) as f32 / 65535.0 }
// rough look of each kit material: (colour, normal darkening) from uv in metres, faded where a pixel covers too much
fn surface(mat: u32, layer: u32, uv: [f32; 2], c: Vec3, fw: f32) -> Vec3 {
    let (u, v) = (uv[0], uv[1]);
    let line = |x: f32, p: f32, w: f32| -> f32 { let f = (x / p).rem_euclid(1.0) * p; if f < w { 1.0 } else { 0.0 } };
    let fade = |s: f32| (1.0 - fw / s).clamp(0.0, 1.0);
    match mat {
        33 => { let r = (v / 0.075).floor(); let uu = u + (r.rem_euclid(2.0)) * 0.1125; let m = (line(v, 0.075, 0.012) + line(uu, 0.225, 0.012)).min(1.0); let j = 0.85 + 0.3 * h((uu / 0.225).floor(), r); c * (j + (1.0 - j) * (1.0 - fade(0.12))) * (1.0 - 0.0 * m) + (Vec3::splat(0.35) - c) * m * fade(0.05) * 0.7 }
        34 | 46 | 53 => { let s = if mat == 46 { 0.6 } else { 0.4 }; let r = (v / s).floor(); let uu = u + r.rem_euclid(2.0) * s; let m = (line(v, s, 0.02) + line(uu, s * 2.0, 0.02)).min(1.0); c * (0.88 + 0.24 * h((uu / (s * 2.0)).floor(), r)) * (1.0 - 0.45 * m * fade(0.1)) }
        35 => c * (1.0 - 0.35 * line(v, 0.15, 0.02) * fade(0.08)),
        36 | 54 => { let r = (v / 0.14).floor(); c * (0.85 + 0.3 * h(r, layer as f32)) * (1.0 - 0.4 * line(v, 0.14, 0.008) * fade(0.05)) }
        37 | 38 => { let s = if mat == 37 { 0.3 } else { 0.2 }; let r = (v / s).floor(); c * (0.8 + 0.4 * h((u / 0.25).floor(), r)) * (1.0 - 0.4 * line(v, s, 0.03) * fade(0.1)) }
        39 => c * (0.8 + 0.4 * h((u / 0.05).floor(), (v / 0.4).floor())),
        40 => c * (1.0 - 0.35 * line(u, 0.45, 0.03) * fade(0.1)),
        41 => Vec3::new(0.05, 0.08, 0.11),
        43 => { let g = 0.9 + 0.2 * h((u * 12.0).floor(), (v * 12.0).floor()) * fade(0.1); c * g }
        44 => c * (0.7 + 0.5 * h((u / 0.14).floor(), (v / 0.1).floor())),
        66 => { let lanes = (layer & 15) as f32; let lw = 2.7 + 0.15 * ((layer >> 4) & 7) as f32; let half = lanes * lw * 0.5; let wear = c.y; let base = if layer & 128 != 0 { Vec3::splat(0.36 - 0.12 * wear) * (1.0 - 0.6 * line(u, 5.0, 0.05)) } else { Vec3::splat(0.035).lerp(Vec3::new(0.13, 0.12, 0.105), wear) } * (0.92 + 0.16 * h((u * 9.0).floor(), (v * 9.0).floor()) * fade(0.12));
            let mut o = base; if lanes > 0.0 { let style = (layer >> 9) & 3; let w = |d: f32, t: f32| ((t * 0.5 + fw * 0.5 - d.abs()) / fw.max(0.01)).clamp(0.0, 1.0f32.min(t / fw.max(0.01))); let mut m = w(v.abs() - half + 0.08, 0.15); if c.z > 0.5 && lanes > 1.0 && style != 0 { let k = ((v + half) / lw).round().clamp(1.0, lanes - 1.0); let d = v + half - k * lw; let dash = if (u / 12.0).rem_euclid(1.0) < 0.33 { 1.0 } else { 0.0 }; m = m.max(if style == 2 { w(d - 0.11, 0.11) + w(d + 0.11, 0.11) } else { w(d, 0.13) * dash }); } o = o.lerp(Vec3::splat(0.75), m * (1.0 - wear * 0.5)); }
            if c.x * 16.0 < 0.1 + 0.5 * wear * h((u * 3.0).floor(), 7.0) { o = Vec3::new(0.17, 0.14, 0.1); } o }
        51 => Vec3::new(0.02, 0.03, 0.08) * (1.0 + line(u, 1.0, 0.04) * 4.0),
        57 => Vec3::new(0.12, 0.17, 0.05) * (0.7 + 0.6 * line(v, 0.9, 0.4)),
        58 => c * (0.6 + 0.8 * h((u / 0.06).floor(), (v / 0.06).floor())),
        // towers' walls: windows of the pattern (layer: pattern 4 bits, glass 3, panel 3)
        67 => { let (pat, glass, under) = (layer & 15, (layer >> 4) & 7, (layer >> 7) & 7);
            let (fx, fy) = (u.rem_euclid(1.0), v.rem_euclid(1.0));
            let (x, y0, y1, sp) = match pat { 0 => (0.03, 0.02, 0.98, 0.27), 1 => (0.0, 0.27, 0.87, 0.0), 2 => (0.13, 0.0, 1.0, 0.3), 3 => (0.21, 0.27, 0.83, 0.0), 4 => (0.02, 0.02, 0.98, 0.0), 5 => (0.09, if v.rem_euclid(2.0) < 1.0 { 0.1 } else { 0.0 }, if v.rem_euclid(2.0) < 1.0 { 1.0 } else { 0.9 }, 0.0), 6 => (0.01, 0.01, 0.99, 0.0), 7 => (0.0, 0.0, 1.0, 0.0), 8 => (0.15, 0.17, 0.88, 0.0), 9 => (0.5, 0.0, 0.0, 0.0), 10 => (0.02, 0.05, 0.95, 0.0), _ => (0.19, 0.0, 0.99, 0.31) };
            let gl = [Vec3::new(0.1, 0.12, 0.13), Vec3::new(0.05, 0.13, 0.22), Vec3::new(0.05, 0.16, 0.13), Vec3::new(0.14, 0.08, 0.04), Vec3::new(0.28, 0.32, 0.36), Vec3::splat(0.02), Vec3::new(0.35, 0.22, 0.06), Vec3::new(0.18, 0.2, 0.2)][glass as usize] * (0.8 + 0.5 * h(u.floor(), v.floor()));
            let pc = [gl * 0.6, Vec3::splat(0.02), Vec3::splat(0.2), Vec3::splat(0.6), Vec3::new(0.13, 0.085, 0.05), Vec3::new(0.06, 0.12, 0.19), Vec3::new(0.07, 0.14, 0.11), c * 0.86][under as usize];
            if fx < x || fx > 1.0 - x || fy < y0 || fy > y1 || pat == 7 && (fy * 5.0).fract() > 0.75 { c * if pat == 9 { 0.35 } else { 1.0 } } else if fy < sp || matches!(pat, 4 | 10) && h((u * 2.0).floor() + 77.0, if pat == 10 { (v / 3.0).floor() } else { v.floor() }) < 0.36 { pc } else { gl } }
        200 => c * (0.9 + 0.2 * h((u / 0.7).floor(), (v / 0.7).floor())),
        _ => c,
    }
}
pub struct Cam { pub eye: Vec3, pub look: Vec3, pub fov: f32, pub w: usize, pub h: usize }
pub fn render(sc: &Scene, cam: &Cam, sun: Vec3, interior: bool, out: &str) {
    let ss = 2; let (w, hh) = (cam.w * ss, cam.h * ss);
    let sun = sun.normalize();
    let up = if (cam.look - cam.eye).normalize().y.abs() > 0.99 { Vec3::NEG_Z } else { Vec3::Y };
    let vp = persp(cam.fov.to_radians(), w as f32 / hh as f32, 0.05, 6000.0) * look_at(cam.eye, cam.look, up);
    // shadow maps: near, middle and far
    let sm = 2048usize; let fwd = (cam.look - cam.eye).normalize();
    let casc: Vec<(Mat4, Vec<f32>, f32)> = std::thread::scope(|s| { let hs: Vec<_> = [18.0f32, 90.0, 500.0].into_iter().map(|r| s.spawn(move || {
        let c = cam.eye + fwd * r * 0.8; let view = look_at(c + sun * 900.0, c, if sun.y > 0.99 { Vec3::X } else { Vec3::Y });
        let m = ortho(r, 1.0, 1800.0) * view;
        let mut z = vec![1.0f32; sm * sm];
        for t in sc.tris.iter().filter(|t| t.emissive < 0.5 && t.mat != 200 && !(t.mat == 41 && t.layer == 255)) {
            let q = t.p.map(|p| { let v = m * p.extend(1.0); Vec3::new((v.x * 0.5 + 0.5) * sm as f32, (0.5 - v.y * 0.5) * sm as f32, v.z) });
            tri(&q, sm, 0, sm, |i, z0, _| if z0 < z[i] { z[i] = z0; });
        }
        (m, z, r)
    })).collect(); hs.into_iter().map(|x| x.join().unwrap()).collect() });
    // visibility in bands
    let nt = 4; let band = hh.div_ceil(nt);
    let clip: Vec<([Vec4; 3], usize)> = sc.tris.iter().enumerate().map(|(i, t)| (t.p.map(|p| vp * p.extend(1.0)), i)).collect();
    let mut img = vec![Vec3::ZERO; w * hh];
    std::thread::scope(|s| for (b, chunk) in img.chunks_mut(band * w).enumerate() {
        let (clip, casc) = (&clip, &casc); s.spawn(move || {
            let (y0, y1) = (b * band, ((b + 1) * band).min(hh)); let n = (y1 - y0) * w;
            let mut z = vec![f32::MAX; n]; let mut id = vec![(u32::MAX, [0.0f32; 3]); n];
            for (c, i) in clip {
                // indoors as the engine draws it: no back faces, clear panes looked through
                let q = &sc.tris[*i]; if interior && (q.mat == 41 && q.layer == 255 || (q.p[1] - q.p[0]).cross(q.p[2] - q.p[0]).dot(cam.eye - q.p[0]) < 0.0) { continue; }
                let bias = if decal(sc.tris[*i].mat) { 0.9997 } else { 1.0 };
                // clip against the near plane
                let mut poly: Vec<(Vec4, Vec3)> = vec![]; let bc = [Vec3::X, Vec3::Y, Vec3::Z]; let near = 0.05;
                if c.iter().all(|v| v.w > near) { if (0..2).any(|k| c.iter().all(|v| v[k] > v.w) || c.iter().all(|v| v[k] < -v.w)) { continue; } poly.extend((0..3).map(|k| (c[k], bc[k]))); }
                else { for k in 0..3 { let (a, d) = (c[k], c[(k + 1) % 3]); let (ba, bd) = (bc[k], bc[(k + 1) % 3]); if a.w > near { poly.push((a, ba)); } if (a.w > near) != (d.w > near) { let t = (near - a.w) / (d.w - a.w); poly.push((a + (d - a) * t, ba + (bd - ba) * t)); } } }
                for k in 1..poly.len().saturating_sub(1) {
                    let v = [poly[0], poly[k], poly[k + 1]];
                    let q = v.map(|(p, _)| Vec3::new((p.x / p.w * 0.5 + 0.5) * w as f32, (0.5 - p.y / p.w * 0.5) * hh as f32, 1.0 / p.w));
                    tri(&q, w, y0, y1, |j, iw, l| { let d = bias / iw; let j = j - y0 * w; if d < z[j] { z[j] = d; let b = (v[0].1 * (l.x * q[0].z) + v[1].1 * (l.y * q[1].z) + v[2].1 * (l.z * q[2].z)) / iw; id[j] = (*i as u32, b.to_array()); } });
                }
            }
            let px = 2.0 * (cam.fov.to_radians() * 0.5).tan() / hh as f32;
            for j in 0..n {
                let (i, b) = id[j];
                if i == u32::MAX { let t = ((y0 + j / w) as f32 / hh as f32).min(1.0); chunk[j] = Vec3::new(0.30, 0.48, 0.78).lerp(Vec3::new(0.72, 0.80, 0.88), t); continue; }
                let t = &sc.tris[i as usize];
                let mix3 = |a: [Vec3; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
                let p = mix3(t.p); let mut nn = mix3(t.n).normalize_or(Vec3::Y); let g = (t.p[1] - t.p[0]).cross(t.p[2] - t.p[0]).normalize_or(Vec3::Y);
                let to = (cam.eye - p).normalize(); let gf = if g.dot(to) < 0.0 { -g } else { g }; if nn.dot(gf) < 0.0 { nn = -nn; }
                let uv = [t.uv[0][0] * b[0] + t.uv[1][0] * b[1] + t.uv[2][0] * b[2], t.uv[0][1] * b[0] + t.uv[1][1] * b[1] + t.uv[2][1] * b[2]];
                let ao = t.ao[0] * b[0] + t.ao[1] * b[1] + t.ao[2] * b[2]; let d = p.distance(cam.eye);
                let c = surface(t.mat, t.layer, uv, mix3(t.col), d * px / gf.dot(to).max(0.15));
                let mut lit = if nn.dot(sun) > 0.0 { 1.0 } else { 0.0 };
                if lit > 0.0 { for (m, sz, r) in casc { let q = p + gf * (r / sm as f32) * 2.5; let v = *m * q.extend(1.0); let (x, y) = ((v.x * 0.5 + 0.5) * sm as f32, (0.5 - v.y * 0.5) * sm as f32); if x > 2.0 && y > 2.0 && x < sm as f32 - 3.0 && y < sm as f32 - 3.0 { let mut s = 0.0; for a in -1..=1 { for e in -1..=1 { if sz[(y as i32 + a) as usize * sm + (x as i32 + e) as usize] > v.z - 0.00002 * r.min(20.0) / 5.0 { s += 1.0 / 9.0; } } } lit = s; break; } } }
                let sky = Vec3::new(0.42, 0.52, 0.68) * (0.55 + 0.45 * nn.y) + Vec3::new(0.16, 0.14, 0.10) * (0.5 - 0.5 * nn.y);
                let amb = if interior { Vec3::new(0.42, 0.42, 0.41) * (0.7 + 0.3 * nn.y + 0.12 * nn.x) } else { sky * 0.62 };
                let mut o = c * (amb * ao + Vec3::new(1.0, 0.93, 0.82) * 2.1 * lit * nn.dot(sun).max(0.0));
                if t.mat == 41 { let r = 2.0 * nn.dot(to) * nn - to; o = Vec3::new(0.03, 0.05, 0.06) + Vec3::new(0.35, 0.48, 0.62) * (0.25 + 0.6 * r.y.max(0.0)) * (0.35 + 0.65 * (1.0 - nn.dot(to)).powi(3)); }
                if interior { for (l, lc, range) in &sc.lights { let v = *l - p; let d2 = v.length_squared(); if d2 < range * range { let f = (1.0 - (d2 / (range * range)).powi(2)).powi(2) / (d2 + 0.4); o += c * *lc * f * nn.dot(v.normalize()).max(0.0) * ao; } } }
                if t.emissive > 0.0 { o += c * t.emissive; }
                let f = 1.0 - (-d / 2500.0).exp(); chunk[j] = o.lerp(Vec3::new(0.62, 0.72, 0.85), if interior { 0.0 } else { f });
            }
        });
    });
    let mut o = image::RgbImage::new(cam.w as u32, cam.h as u32);
    for y in 0..cam.h { for x in 0..cam.w {
        let mut c = Vec3::ZERO; for a in 0..ss { for b in 0..ss { let v = img[(y * ss + a) * w + x * ss + b]; c += v * 0.9 / (v * 0.55 + Vec3::splat(0.62)); } } c /= (ss * ss) as f32;
        let g = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8; o.put_pixel(x as u32, y as u32, image::Rgb([g(c.x), g(c.y), g(c.z)]));
    } }
    o.save(out).unwrap();
}
fn tri(q: &[Vec3; 3], w: usize, y0: usize, y1: usize, mut f: impl FnMut(usize, f32, Vec3)) {
    let area = (q[1].x - q[0].x) * (q[2].y - q[0].y) - (q[1].y - q[0].y) * (q[2].x - q[0].x);
    if area.abs() < 1e-9 || !area.is_finite() { return; }
    let ya = q.iter().map(|p| p.y).fold(f32::MAX, f32::min).max(y0 as f32).floor() as usize; let yb = (q.iter().map(|p| p.y).fold(f32::MIN, f32::max) + 1.0).min(y1 as f32).max(0.0) as usize;
    let xa = q.iter().map(|p| p.x).fold(f32::MAX, f32::min).max(0.0).floor() as usize; let xb = (q.iter().map(|p| p.x).fold(f32::MIN, f32::max) + 1.0).min(w as f32).max(0.0) as usize;
    let inv = 1.0 / area;
    for y in ya..yb { for x in xa..xb {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let e = |a: Vec3, b: Vec3| (b.x - a.x) * (py - a.y) - (b.y - a.y) * (px - a.x);
        let l = Vec3::new(e(q[1], q[2]), e(q[2], q[0]), e(q[0], q[1])) * inv;
        if l.x < -1e-6 || l.y < -1e-6 || l.z < -1e-6 { continue; }
        f(y * w + x, l.x * q[0].z + l.y * q[1].z + l.z * q[2].z, l);
    } }
}
fn look_at(eye: Vec3, at: Vec3, up: Vec3) -> Mat4 { let f = (at - eye).normalize(); let s = f.cross(up).normalize(); let u = s.cross(f); Mat4::from_cols(Vec4::new(s.x, u.x, -f.x, 0.0), Vec4::new(s.y, u.y, -f.y, 0.0), Vec4::new(s.z, u.z, -f.z, 0.0), Vec4::new(-s.dot(eye), -u.dot(eye), f.dot(eye), 1.0)) }
fn persp(fov: f32, asp: f32, n: f32, f: f32) -> Mat4 { let h = 1.0 / (fov * 0.5).tan(); let r = f / (n - f); Mat4::from_cols(Vec4::new(h / asp, 0.0, 0.0, 0.0), Vec4::new(0.0, h, 0.0, 0.0), Vec4::new(0.0, 0.0, r, -1.0), Vec4::new(0.0, 0.0, r * n, 0.0)) }
fn ortho(r: f32, n: f32, f: f32) -> Mat4 { let d = 1.0 / (n - f); Mat4::from_cols(Vec4::new(1.0 / r, 0.0, 0.0, 0.0), Vec4::new(0.0, 1.0 / r, 0.0, 0.0), Vec4::new(0.0, 0.0, d, 0.0), Vec4::new(0.0, 0.0, n * d, 1.0)) }
