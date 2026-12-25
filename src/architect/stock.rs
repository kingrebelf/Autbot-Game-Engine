//! What shops and larders have on their shelves: cartons, tins, bottles, jars and bags with printed fronts, faced up
//! by people in a hurry, with gaps where something has sold out. Only what is seen from the aisle is modelled: a
//! front, a top, and the sides at the end of a run.

use super::furniture::*;
use super::kit::*;
use glam::{Quat, Vec3};
use std::f32::consts::PI;

/// A brand: the ground colour of the pack, the panel on it, and the ink.
type Brand = [[f32; 3]; 3];
const BRANDS: [Brand; 14] = [
    [[0.62, 0.22, 0.18], [0.88, 0.85, 0.77], [0.3, 0.14, 0.12]],
    [[0.2, 0.29, 0.42], [0.84, 0.84, 0.8], [0.72, 0.6, 0.32]],
    [[0.8, 0.7, 0.42], [0.55, 0.24, 0.16], [0.9, 0.87, 0.78]],
    [[0.29, 0.4, 0.29], [0.86, 0.83, 0.72], [0.2, 0.26, 0.2]],
    [[0.86, 0.85, 0.81], [0.33, 0.46, 0.54], [0.25, 0.27, 0.3]],
    [[0.84, 0.82, 0.77], [0.68, 0.36, 0.25], [0.3, 0.25, 0.22]],
    [[0.74, 0.5, 0.3], [0.88, 0.84, 0.74], [0.35, 0.2, 0.14]],
    [[0.3, 0.24, 0.29], [0.76, 0.69, 0.56], [0.84, 0.82, 0.77]],
    [[0.5, 0.61, 0.64], [0.88, 0.88, 0.85], [0.22, 0.3, 0.36]],
    [[0.68, 0.59, 0.45], [0.84, 0.8, 0.69], [0.34, 0.26, 0.19]],
    [[0.87, 0.86, 0.83], [0.44, 0.55, 0.38], [0.24, 0.33, 0.22]],
    [[0.22, 0.22, 0.24], [0.72, 0.62, 0.42], [0.86, 0.84, 0.79]],
    [[0.76, 0.6, 0.55], [0.87, 0.85, 0.82], [0.5, 0.24, 0.24]],
    [[0.58, 0.52, 0.38], [0.33, 0.24, 0.18], [0.85, 0.79, 0.64]],
];
/// The same before colour printing was cheap: browns, buffs, a dull red and green.
const OLD: [Brand; 7] = [
    [[0.6, 0.49, 0.35], [0.8, 0.74, 0.6], [0.28, 0.2, 0.15]],
    [[0.46, 0.22, 0.17], [0.78, 0.7, 0.52], [0.24, 0.14, 0.1]],
    [[0.26, 0.33, 0.27], [0.76, 0.69, 0.53], [0.8, 0.74, 0.6]],
    [[0.74, 0.68, 0.55], [0.48, 0.25, 0.18], [0.3, 0.23, 0.17]],
    [[0.22, 0.26, 0.33], [0.76, 0.71, 0.58], [0.68, 0.56, 0.33]],
    [[0.44, 0.33, 0.24], [0.76, 0.68, 0.52], [0.2, 0.15, 0.11]],
    [[0.72, 0.58, 0.36], [0.36, 0.2, 0.14], [0.8, 0.74, 0.6]],
];

impl F {
    fn brand(&mut self) -> Brand {
        if self.e < 5 { OLD[self.r.int(0, 6) as usize] } else { BRANDS[self.r.int(0, 13) as usize] }
    }

    /// A printed carton standing on `at` (the middle of its front edge), its front to +z.
    #[allow(clippy::too_many_arguments)]
    fn carton(&mut self, at: Vec3, yaw: f32, w: f32, h: f32, d: f32, b: &Brand, style: u32, ends: bool, tint: f32) {
        let rough = if self.e < 5 { 0.85 } else { 0.42 };
        let [body, panel, ink] = b.map(|c| plain(shade(c, tint), rough));
        let q = Quat::from_rotation_y(yaw);
        let p = |x: f32, y: f32, z: f32| at + q * v3(x * w, y * h, z);
        let face = |k: &mut Kb, r: [f32; 4], z: f32, m: &Mat| k.quad_uv([p(r[0], r[1], z), p(r[2], r[1], z), p(r[2], r[3], z), p(r[0], r[3], z)], [[r[0] * w, r[1] * h], [r[2] * w, r[1] * h], [r[2] * w, r[3] * h], [r[0] * w, r[3] * h]], q * Vec3::Z, m, [1.0; 4]);
        face(&mut self.k, [-0.5, 0.0, 0.5, 1.0], 0.0, &body);
        // the printing: a panel, a picture or a band, and a line of name
        let (a, n) = match style % 4 {
            0 => ([-0.5, 0.52, 0.5, 0.86], [-0.34, 0.62, 0.34, 0.76]),
            1 => ([-0.36, 0.12, 0.36, 0.56], [-0.38, 0.68, 0.38, 0.84]),
            2 => ([-0.5, 0.0, 0.5, 0.34], [-0.3, 0.55, 0.3, 0.72]),
            _ => ([-0.4, 0.3, 0.4, 0.9], [-0.3, 0.7, 0.3, 0.8]),
        };
        face(&mut self.k, a, 0.0006, &panel);
        face(&mut self.k, n, 0.0011, &ink);
        if style % 2 == 1 {
            face(&mut self.k, [-0.2, a[1] + 0.06, 0.24, a[1] + 0.3], 0.0011, &body);
        }
        self.k.quad_uv([p(-0.5, 1.0, 0.0), p(0.5, 1.0, 0.0), p(0.5, 1.0, -d), p(-0.5, 1.0, -d)], [[0.0, 0.0], [w, 0.0], [w, d], [0.0, d]], Vec3::Y, &body, [1.0, 1.0, 0.7, 0.7]);
        for s in if ends { vec![-0.5f32, 0.5] } else { vec![] } {
            self.k.quad_uv([p(s, 0.0, 0.0), p(s, 0.0, -d), p(s, 1.0, -d), p(s, 1.0, 0.0)], [[0.0, 0.0], [d, 0.0], [d, h], [0.0, h]], q * v3(s.signum(), 0.0, 0.0), &body, [0.9, 0.6, 0.6, 1.0]);
        }
    }

    /// The front two thirds of something round: bands of (radius, height, what the band up to the next is made of).
    fn half_round(&mut self, at: Vec3, prof: &[(f32, f32, Mat)], n: usize) {
        let (a0, a1) = (-0.32f32, PI + 0.32);
        for w in prof.windows(2) {
            let ((r0, y0, m), (r1, y1, _)) = (w[0], w[1]);
            let l = (r0 - r1).hypot(y1 - y0).max(1e-5);
            let (out, up) = ((y1 - y0) / l, (r0 - r1) / l);
            let base = self.k.m.vertices.len() as u32;
            for i in 0..=n {
                let (s, c) = (a0 + (a1 - a0) * i as f32 / n as f32).sin_cos();
                for (r, y) in [(r0, y0), (r1, y1)] {
                    self.k.m.vert_ex(at + v3(c * r, y, s * r), v3(c * out, up, s * out), m.col, 0.0, [i as f32 / n as f32 * r0 * 3.8, y], m.id, 1.0, m.layer >> 8, m.layer);
                }
            }
            for i in 0..n as u32 {
                let k = base + i * 2;
                if r0 > 1e-4 {
                    self.k.m.tri(k, k + 1, k + 2);
                }
                if r1 > 1e-4 {
                    self.k.m.tri(k + 2, k + 1, k + 3);
                }
            }
        }
    }

    fn tin(&mut self, at: Vec3, r: f32, h: f32, b: &Brand, tint: f32) {
        let metal = bright([0.66, 0.66, 0.65], 0.35);
        let [body, panel, _] = b.map(|c| plain(shade(c, tint), 0.45));
        self.half_round(at, &[(r, 0.0, body), (r, h * 0.36, panel), (r, h * 0.72, body), (r, h * 0.95, metal), (r, h, metal), (0.0, h - 0.002, metal)], 6);
    }

    fn flask(&mut self, at: Vec3, r: f32, h: f32, b: &Brand, glass: [f32; 3], jar: bool) {
        let g = plain(glass, 0.22);
        let [_, panel, ink] = b.map(|c| plain(c, 0.6));
        let cap = plain(b[0], 0.4);
        if jar {
            self.half_round(at, &[(r, 0.0, g), (r, h * 0.18, panel), (r, h * 0.66, g), (r, h * 0.76, g), (r * 0.86, h * 0.83, cap), (r * 0.86, h, cap), (0.0, h, cap)], 6);
        } else {
            self.half_round(at, &[(r, 0.0, g), (r, h * 0.16, ink), (r, h * 0.2, panel), (r, h * 0.46, g), (r, h * 0.58, g), (r * 0.36, h * 0.78, g), (r * 0.34, h * 0.91, cap), (r * 0.36, h, cap), (0.0, h, cap)], 6);
        }
    }

    /// A filled bag or pouch, creased at its top seam.
    fn pouch(&mut self, at: Vec3, w: f32, h: f32, d: f32, b: &Brand, tint: f32) {
        let seed = self.wob();
        let [body, panel, ink] = b.map(|c| plain(shade(c, tint), if self.e < 5 { 0.95 } else { 0.34 }));
        let us = [-1.0f32, -0.72, 0.0, 0.72, 1.0];
        let vs = [0.0f32, 0.16, 0.6, 0.86, 1.0];
        let p = |u: f32, v: f32| {
            let fat = ((1.0 - u.powi(4)) * (1.0 - ((v - 0.36) / 0.64).max(0.0).powi(2))).max(0.0) * if v < 0.07 { 0.8 } else { 1.0 };
            at + v3(u * w * 0.5 * (1.0 - 0.05 * (v * PI).sin()), v * h, -d * 0.5 + d * 0.5 * fat * (1.0 + 0.1 * super::shapes::ripple(u * 3.0, v * 6.0, seed)))
        };
        self.k.sheet(&us, &vs, false, &body, 1.0, p, |u, v| [u * w * 0.5, v * h]);
        let lift = |z: f32| move |q: Vec3| q + Vec3::Z * z;
        let (a, b) = (lift(0.0018), lift(0.0028));
        self.k.sheet(&[-0.72, 0.0, 0.72], &[0.16, 0.6], false, &panel, 1.0, |u, v| a(p(u, v)), |u, v| [u * w * 0.5, v * h]);
        self.k.sheet(&[-0.5, 0.0, 0.5], &[0.66, 0.78], false, &ink, 1.0, |u, v| b(p(u, v)), |u, v| [u * w * 0.5, v * h]);
    }

    /// A shelf of stock from x0 to x1, its fronts near z1: runs of one line after another, some sold down.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn stock(&mut self, x0: f32, x1: f32, y: f32, z0: f32, z1: f32, room: f32, level: usize) {
        if self.e < 4 {
            return self.old_stock(x0, x1, y, z0, z1, room);
        }
        let room = room - 0.03;
        let mut x = x0 + 0.004;
        let mut last = 9;
        while x < x1 - 0.06 {
            let b = self.brand();
            // (big things low down, small ones at hand height)
            let mut kind = self.r.int(0, if level == 0 { 3 } else { 5 });
            if kind == last {
                kind = (kind + 1) % 4;
            }
            last = kind;
            let (w, hh) = match kind {
                0 => (self.r.range([0.13, 0.2]), self.r.range([0.2, 0.32])),
                1 => (self.r.range([0.12, 0.18]), self.r.range([0.17, 0.27])),
                2 => (self.r.range([0.066, 0.09]), self.r.range([0.2, 0.31])),
                3 => (self.r.range([0.09, 0.14]), self.r.range([0.1, 0.17])),
                4 => (0.076, self.r.range([0.1, 0.12])),
                _ => (self.r.range([0.07, 0.088]), self.r.range([0.1, 0.15])),
            };
            let hh = hh.min(room);
            let n = (self.r.range([0.26, 0.52]) / w).round().max(2.0) as usize;
            let glass = [[0.16, 0.2, 0.13], [0.3, 0.18, 0.1], [0.56, 0.62, 0.6], [0.62, 0.5, 0.34], [0.5, 0.26, 0.18]][self.r.int(0, 4) as usize];
            let style = self.r.int(0, 3) as u32;
            // sold down: the front places stand empty and the next ones show further back
            let low = self.r.chance(0.2);
            for i in 0..n {
                let c = x + w * 0.5;
                if x + w > x1 {
                    break;
                }
                x += w + 0.002;
                if self.r.chance(if low { 0.45 } else { 0.04 }) {
                    if self.r.chance(0.5) {
                        continue;
                    }
                }
                let back = self.r.range([0.0, 0.014]) + if low && self.r.chance(0.5) { (z1 - z0) * 0.35 } else { 0.0 };
                let (yaw, tint) = (self.r.range([-0.05, 0.05]), self.r.range([0.94, 1.03]));
                let at = v3(c, y, z1 - 0.012 - back);
                let deep = (z1 - z0 - back - 0.02).max(0.05);
                let end = i == 0 || i + 1 == n || low;
                match kind {
                    0 | 3 => {
                        self.carton(at, yaw, w - 0.004, hh, deep, &b, style, end, tint);
                        if kind == 3 && hh * 2.0 < room && !low {
                            let y2 = self.r.range([-0.05, 0.05]);
                            self.carton(at + v3(0.0, hh, -0.004), y2, w - 0.004, hh, deep, &b, style, true, tint);
                        }
                    }
                    1 => self.pouch(at, w - 0.004, hh, 0.09, &b, tint),
                    2 => self.flask(at - Vec3::Z * w * 0.5, w * 0.48, hh, &b, glass, false),
                    4 => {
                        self.tin(at - Vec3::Z * w * 0.5, w * 0.49, hh, &b, tint);
                        if hh * 2.0 < room && !low && self.r.chance(0.85) {
                            self.tin(at + v3(0.0, hh, -w * 0.5), w * 0.49, hh, &b, tint);
                        }
                    }
                    _ => self.flask(at - Vec3::Z * w * 0.5, w * 0.48, hh, &b, glass, true),
                }
            }
            // what stands behind the round and the soft ones
            x += self.r.range([0.004, 0.02]) + if self.r.chance(0.1) { 0.09 } else { 0.0 };
        }
    }

    /// Baskets, crocks, sacks and bolts from before there were packets.
    fn old_stock(&mut self, x0: f32, x1: f32, y: f32, z0: f32, z1: f32, room: f32) {
        let d = z1 - z0;
        let zc = (z0 + z1) * 0.5;
        let mut x = x0;
        while x < x1 - 0.12 {
            let w = self.r.range([0.2, 0.36]).min(x1 - x);
            let h = room * self.r.range([0.4, 0.74]);
            let c = x + w * 0.5;
            match self.r.int(0, 3) {
                0 => {
                    let m = plain(self.any(&[[0.57, 0.4, 0.29], [0.66, 0.55, 0.42], [0.42, 0.35, 0.28]]), 0.62);
                    self.pot(v3(c, y, zc), (w * 0.44).min(d * 0.42), h, &m);
                }
                1 => {
                    self.basket(v3(c, y, zc), w * 0.46, (d * 0.44).min(0.2), h * 0.62);
                    let m = plain(self.any(&[[0.55, 0.37, 0.2], [0.5, 0.42, 0.3], [0.44, 0.46, 0.28]]), 0.8);
                    for i in 0..5 {
                        let a = i as f32 * 2.4;
                        let r = 0.3 * w * (i as f32 / 5.0).sqrt();
                        self.k.spun(v3(c + a.cos() * r, y + h * 0.6, zc + a.sin() * r), &[(0.036, -0.01), (0.03, 0.022), (0.0, 0.036)], 7, [1.0; 2], &m);
                    }
                }
                2 => {
                    let m = plain(shade([0.66, 0.58, 0.44], self.r.range([0.88, 1.06])), 1.0);
                    let from = self.k.m.vertices.len();
                    let (a, lean) = (h.min(0.26), self.r.range([-0.12, 0.12]));
                    self.k.pad([x + 0.01, y, z0 + 0.02], [x + w - 0.01, y + a, z1 - 0.02], 0.027, 0.02, 59, &m);
                    self.k.warp(from, |p| v3(c + (p.x - c) * (1.0 - 0.45 * ((p.y - y) / a - 0.55).max(0.0)) + (p.y - y) * lean, p.y, p.z));
                }
                _ => {
                    let mut top = y;
                    for _ in 0..3 {
                        let m = plain(self.any(&[[0.5, 0.25, 0.2], [0.28, 0.33, 0.4], [0.66, 0.58, 0.42], [0.36, 0.4, 0.3]]), 0.95);
                        let t = self.r.range([0.045, 0.07]);
                        self.k.pad([x + 0.012, top, z0 + 0.03], [x + w - 0.012, top + t, z1 - self.r.range([0.01, 0.03])], t * 0.45, 0.0, 59, &m);
                        top += t;
                    }
                }
            }
            x += w;
        }
    }

    /// A woven basket of half sizes (a, b), its rim bound.
    pub(super) fn basket(&mut self, at: Vec3, a: f32, b: f32, h: f32) {
        let m = plain([0.56, 0.44, 0.28], 0.95);
        let e = [1.0, b / a];
        self.k.spun(at, &[(a * 0.82, 0.0), (a * 0.88, h * 0.2), (a * 0.865, h * 0.22), (a * 0.935, h * 0.46), (a * 0.92, h * 0.48), (a * 0.985, h * 0.72), (a * 0.97, h * 0.74), (a * 1.02, h * 0.9), (a * 1.04, h * 0.95), (a * 1.02, h), (a * 0.94, h), (a * 0.88, h * 0.5), (0.0, h * 0.42)], 16, e, &m);
    }

    /// Larder goods between x0 and x1: jars, tins, packets, crocks, onions in a basket; the big ones at the bottom.
    pub(super) fn larder(&mut self, x0: f32, x1: f32, y: f32, room: f32, level: usize) {
        let d = self.d * 0.5;
        if self.e < 4 {
            return self.old_stock(x0, x1, y, -d + 0.02, d - 0.02, room);
        }
        let mut x = x0 + 0.01;
        while x < x1 - 0.1 {
            let left = x1 - x;
            match if level == 0 { self.r.int(0, 2) } else { self.r.int(1, 4) } {
                0 => {
                    let w = 0.36f32.min(left);
                    self.basket(v3(x + w * 0.5, y, 0.0), w * 0.47, d - 0.03, 0.17);
                    let c = self.any(&[[0.62, 0.45, 0.28], [0.55, 0.45, 0.31], [0.5, 0.2, 0.15]]);
                    for i in 0..9 {
                        let (a, r) = (i as f32 * 2.4, 0.11 * (i as f32 / 9.0).sqrt());
                        let m = plain(shade(c, self.r.range([0.85, 1.12])), 0.6);
                        self.k.spun(v3(x + w * 0.5 + a.cos() * r, y + 0.13, a.sin() * r), &[(0.04, -0.012), (0.034, 0.02), (0.0, 0.036)], 7, [1.0; 2], &m);
                    }
                    x += w + 0.02;
                }
                1 => {
                    // preserving jars, all alike
                    let g = [[0.5, 0.24, 0.16], [0.63, 0.5, 0.3], [0.44, 0.47, 0.3]][self.r.int(0, 2) as usize];
                    let b = OLD[3];
                    let n = ((left / 0.1) as usize).min(self.r.int(2, 5) as usize);
                    for i in 0..n {
                        let z = d - 0.075 - self.r.range([0.0, 0.025]);
                        self.flask(v3(x + 0.05 + 0.1 * i as f32, y, z), 0.044, 0.15f32.min(room - 0.02), &b, g, true);
                    }
                    x += 0.1 * n as f32 + 0.01;
                }
                2 => {
                    let w = left.min(0.42);
                    self.stock(x, x + w, y, -d + 0.02, d - 0.02, room, 1);
                    x += w;
                }
                3 => {
                    let m = plain(self.any(&super::clutter::GLAZE), 0.35);
                    let r = 0.075f32.min(left * 0.5);
                    self.pot(v3(x + r, y, 0.02), r, (room * 0.62).min(0.24), &m);
                    x += r * 2.0 + 0.015;
                }
                _ => {
                    // plates and bowls in piles
                    let m = self.c.china;
                    if left > 0.24 {
                        for i in 0..self.r.int(3, 6) {
                            self.plate(v3(x + 0.12, y + 0.009 * i as f32, 0.0), 0.115, &m);
                        }
                    }
                    x += 0.25;
                }
            }
        }
    }

    /// A bay of steel shop shelving: slotted uprights, a perforated back, shelves with a price rail along their edge.
    pub(super) fn shop_bay(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (m, back) = ([plain([0.76, 0.76, 0.74], 0.42), plain([0.3, 0.31, 0.32], 0.45)][self.tone(2)], plain([0.66, 0.66, 0.64], 0.5));
        let bays = (self.w / 1.0).round().max(1.0) as usize;
        self.k.bx([-w, 0.12, -d], [w, h, -d + 0.012], &back);
        self.k.bx([-w, 0.0, -d], [w, 0.13, d - 0.03], &m);
        self.k.bx([-w, 0.0, d - 0.03], [w, 0.1, d - 0.024], &plain([0.2, 0.2, 0.21], 0.5));
        for i in 0..=bays {
            let x = -w + 0.015 + (self.w - 0.03) * i as f32 / bays as f32;
            self.k.bx([x - 0.015, 0.0, -d + 0.01], [x + 0.015, h + 0.01, -d + 0.04], &m);
        }
        let n = if h > 1.5 { 4 } else { 3 };
        let step = (h - 0.16) / n as f32;
        for i in 0..n {
            let y = 0.15 + step * i as f32;
            // the upper shelves are shallower than the base
            let front = if i == 0 { d } else { d - 0.045 };
            self.k.bx([-w + 0.002, y - 0.022, -d + 0.03], [w - 0.002, y, front - 0.012], &m);
            self.price_rail(-w + 0.002, w - 0.002, y, front);
            for b in 0..bays {
                let x = -w + self.w * b as f32 / bays as f32;
                if i > 0 {
                    // brackets
                    self.k.sweep(&[(v3(x + 0.015, y - 0.05, -d + 0.03), 0.003, 0.07), (v3(x + 0.015, y - 0.032, front - 0.05), 0.003, 0.022)], Vec3::X, &m);
                }
                self.stock(x + 0.02, x + self.w / bays as f32 - 0.012, y, -d + 0.03, front - 0.01, step - if i + 1 == n { 0.09 } else { 0.03 }, i);
            }
        }
    }

    /// The sloped strip along the front of a shelf with a ticket under each line, now and then one that stands out.
    pub(super) fn price_rail(&mut self, x0: f32, x1: f32, y: f32, z: f32) {
        let rail = plain([0.72, 0.73, 0.72], 0.4);
        let at = |x: f32, t: f32, o: f32| v3(x, y - 0.034 + 0.038 * t, z - 0.008 * t + o);
        self.k.quad_uv([at(x0, 0.0, 0.0), at(x1, 0.0, 0.0), at(x1, 1.0, 0.0), at(x0, 1.0, 0.0)], [[x0, 0.0], [x1, 0.0], [x1, 0.04], [x0, 0.04]], v3(0.0, 0.2, 1.0).normalize(), &rail, [1.0; 4]);
        self.k.quad_uv([at(x0, 1.0, 0.0), at(x1, 1.0, 0.0), at(x1, 1.0, -0.012), at(x0, 1.0, -0.012)], [[0.0; 2]; 4], Vec3::Y, &rail, [1.0; 4]);
        let (white, sale, ink) = (plain([0.88, 0.88, 0.85], 0.5), plain([0.84, 0.72, 0.36], 0.5), plain([0.15, 0.15, 0.16], 0.6));
        let mut x = x0 + self.r.range([0.03, 0.12]);
        while x < x1 - 0.06 {
            let (w, m) = if self.r.chance(0.14) { (0.062, &sale) } else { (0.05, &white) };
            let n = v3(0.0, 0.2, 1.0).normalize();
            self.k.quad_uv([at(x, 0.1, 0.0008), at(x + w, 0.1, 0.0008), at(x + w, 0.9, 0.0008), at(x, 0.9, 0.0008)], [[0.0; 2]; 4], n, m, [1.0; 4]);
            self.k.quad_uv([at(x + w * 0.45, 0.25, 0.0014), at(x + w * 0.92, 0.25, 0.0014), at(x + w * 0.92, 0.6, 0.0014), at(x + w * 0.45, 0.6, 0.0014)], [[0.0; 2]; 4], n, &ink, [1.0; 4]);
            self.k.quad_uv([at(x + w * 0.08, 0.7, 0.0014), at(x + w * 0.75, 0.7, 0.0014), at(x + w * 0.75, 0.78, 0.0014), at(x + w * 0.08, 0.78, 0.0014)], [[0.0; 2]; 4], n, &ink, [1.0; 4]);
            x += w + self.r.range([0.05, 0.24]);
        }
    }
}
