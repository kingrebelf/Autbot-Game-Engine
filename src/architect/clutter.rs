//! The small things that make a room look lived in: what stands on desks, tables, worktops and sills, and lies
//! about on the floor. Each is a few dozen triangles built into the piece it stands on, chosen by that piece's own
//! seed, so equal pieces still share one mesh. Same frame and conventions as furniture.rs; `at` is the point of the
//! surface a thing stands on, and it faces +z before its `yaw`.

use super::furniture::*;
use super::kit::*;
use super::shapes::ripple;
use glam::{Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Glazes, book cloths and printed covers as they are met with: greyed, mostly dark or pale.
pub(super) const GLAZE: [[f32; 3]; 8] = [[0.86, 0.85, 0.82], [0.27, 0.34, 0.42], [0.62, 0.58, 0.51], [0.23, 0.24, 0.25], [0.45, 0.51, 0.47], [0.66, 0.43, 0.33], [0.78, 0.71, 0.58], [0.4, 0.29, 0.25]];
const COVERS: [[f32; 3]; 14] = [
    [0.35, 0.16, 0.15],
    [0.17, 0.22, 0.31],
    [0.2, 0.28, 0.23],
    [0.74, 0.69, 0.59],
    [0.27, 0.2, 0.16],
    [0.58, 0.46, 0.29],
    [0.18, 0.18, 0.19],
    [0.42, 0.29, 0.32],
    [0.83, 0.81, 0.77],
    [0.33, 0.42, 0.47],
    [0.52, 0.32, 0.23],
    [0.46, 0.46, 0.44],
    [0.62, 0.57, 0.48],
    [0.24, 0.32, 0.37],
];
const PAGES: [f32; 3] = [0.84, 0.8, 0.7];

impl F {
    pub(super) fn any(&mut self, v: &[[f32; 3]]) -> [f32; 3] {
        v[self.r.int(0, v.len() as i64 - 1) as usize]
    }
    /// A number that only bends shapes.
    pub(super) fn wob(&mut self) -> f32 {
        self.r.range([0.0, 40.0])
    }
    /// Build something about the origin and stand it at `at`, turned.
    pub(super) fn stand_at(&mut self, at: Vec3, yaw: f32, f: impl FnOnce(&mut F)) {
        let k = self.apart(f);
        self.k.place(&k, at, yaw);
    }

    // -------------------------------------------------------------- books and paper

    /// One upright volume with its back rounded towards +z: `q` turns it about its lower left front corner `o`. It is
    /// `t` thick, `h` high, `d` deep; `sides` says which of its boards show.
    #[allow(clippy::too_many_arguments)]
    fn volume(&mut self, o: Vec3, q: Quat, t: f32, h: f32, d: f32, c: [f32; 3], style: u32, sides: [bool; 2]) {
        let cover = plain(c, 0.72);
        let pale = c[0] + c[1] + c[2] > 1.7;
        let band = plain(if pale { shade(c, 0.45) } else { [0.72, 0.62, 0.42] }, 0.6);
        let label = plain(if pale { [0.42, 0.22, 0.18] } else { [0.78, 0.75, 0.68] }, 0.75);
        // the strips of the spine from foot to head: how high each ends and what it is
        let strips: &[(f32, &Mat)] = match style % 5 {
            0 => &[(0.68, &cover), (0.84, &label), (1.0, &cover)],
            1 => &[(0.1, &cover), (0.115, &band), (0.7, &cover), (0.86, &band), (1.0, &cover)],
            2 => &[(0.3, &cover), (0.78, &label), (1.0, &cover)],
            3 => &[(0.16, &label), (1.0, &cover)],
            _ => &[(0.82, &cover), (0.835, &band), (1.0, &cover)],
        };
        let p = |x: f32, y: f32, z: f32| o + q * v3(x, y, z);
        let r = (t * 0.22).min(0.006);
        let mut y0 = 0.0;
        for (e, m) in strips {
            let y1 = h * e;
            let id = [(0.0, y0), (t, y0), (t, y1), (0.0, y1)].map(|(x, y)| self.k.m.vert_ex(p(x, y, -r * 0.4), q * v3(if x > 0.0 { 0.62 } else { -0.62 }, 0.0, 1.0), m.col, 0.0, [x, y], m.id, 1.0, 0, m.layer));
            self.k.m.quad(id[0], id[1], id[2], id[3]);
            y0 = y1;
        }
        self.k.quad_uv([p(0.0, h, 0.0), p(t, h, 0.0), p(t, h, -d), p(0.0, h, -d)], [[0.0, 0.0], [t, 0.0], [t, d], [0.0, d]], q * Vec3::Y, &plain(PAGES, 0.9), [1.0, 1.0, 0.6, 0.6]);
        for (show, x) in [(sides[0], 0.0), (sides[1], t)] {
            if show {
                self.k.quad_uv([p(x, 0.0, 0.0), p(x, 0.0, -d), p(x, h, -d), p(x, h, 0.0)], [[0.0, 0.0], [d, 0.0], [d, h], [0.0, h]], q * v3(if x > 0.0 { 1.0 } else { -1.0 }, 0.0, 0.0), &cover, [1.0, 0.7, 0.7, 1.0]);
            }
        }
    }

    /// Books on a shelf from x0 to x1 with their backs at about z1: sets and singles of all sizes, some leaning, a few
    /// lying down, and room for more.
    pub fn books(&mut self, x0: f32, x1: f32, y: f32, z0: f32, z1: f32, hmax: f32) {
        self.books_of(x0, x1, y, z0, z1, hmax, [0.014, 0.044], 0.9);
    }

    /// `books` of the thicknesses `thick`, standing upright with the chance `full`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn books_of(&mut self, x0: f32, x1: f32, y: f32, z0: f32, z1: f32, hmax: f32, thick: [f32; 2], full: f32) {
        let end = x0 + (x1 - x0) * if self.r.chance(full * 0.6) { 1.0 } else { self.r.range([0.74, 0.97]) };
        let old = self.e < 5;
        let mut x = x0 + 0.002;
        // (thickness, height, depth back from the front, colour, style)
        let mut row: Vec<(f32, f32, f32, [f32; 3], u32)> = vec![];
        let mut lying = None;
        while x < end - thick[0] {
            let left = end - x;
            if lying.is_none() && left > 0.2 && left < 0.3 && x > x0 + 0.25 && self.r.chance(0.5) {
                lying = Some(x);
                break;
            }
            // a set in one binding, or odd volumes
            let set = if self.r.chance(if old { 0.4 } else { 0.22 }) { self.r.int(3, 7) } else { 1 };
            let (h, c, st) = (hmax * self.r.range([0.62, 0.95]), self.any(if old { &COVERS[..7] } else { &COVERS }), self.r.int(0, 4) as u32);
            let (c, t, back) = (shade(c, self.r.range([0.82, 1.15])), self.r.range(thick), self.r.range([0.0, 0.022]));
            for _ in 0..set {
                let t = if set > 1 { t } else { t.min(end - x) };
                if x + t > end {
                    break;
                }
                row.push((t, h, back + self.r.range([0.0, 0.004]), c, st));
                x += t + 0.0006;
            }
        }
        // the last few lean on the rest where there is room to
        let room = if lying.is_some() { 0.0 } else { x1 - x };
        let n = row.len();
        let lean = if room > 0.05 && n > 4 && self.r.chance(0.75) { self.r.int(1, 3) as usize } else { 0 };
        let mut at = x0 + 0.002;
        for (i, &(t, h, back, c, st)) in row.iter().enumerate() {
            let deep = ((z1 - z0) - back).min(h * 0.78);
            let tall = |j: Option<usize>| j.and_then(|j| row.get(j)).map_or(0.0, |b| b.1);
            let show = [tall(i.checked_sub(1)) < h - 0.004 || i + lean >= n, tall(Some(i + 1)) < h - 0.004 || i + 1 + lean >= n];
            if i + lean < n {
                self.volume(v3(at, y, z1 - back), Quat::IDENTITY, t, h, deep, c, st, show);
                at += t + 0.0006;
            } else {
                // turned about its foot until its head meets the row
                let a = (room * 0.55 / h).clamp(0.05, 0.3) * (1.0 - 0.12 * (i + lean - n) as f32);
                at += if i + lean == n { h * a.sin() } else { 0.0 };
                self.volume(v3(at, y, z1 - back), Quat::from_rotation_z(a), t, h, deep, c, st, [true, true]);
                at += (t + 0.001) / a.cos();
            }
        }
        if let Some(x) = lying {
            let k = self.r.int(2, 5) as usize;
            let w = (end - x).clamp(0.18, 0.27);
            let mut top = y;
            for _ in 0..k {
                let t = self.r.range([0.018, 0.04]);
                if top + t > y + hmax * 0.9 {
                    break;
                }
                let (l, d) = (w * self.r.range([0.82, 1.0]), (z1 - z0).min(0.2) * self.r.range([0.8, 1.0]));
                let c = self.any(&COVERS);
                let yaw = self.r.range([-0.05, 0.05]);
                // on its side with the back to the front
                let q = Quat::from_rotation_y(yaw) * Quat::from_rotation_z(FRAC_PI_2);
                let st = self.r.int(0, 4) as u32;
                self.volume(v3(x + 0.012 + l, top, z1 - 0.012), q, t, l, d, c, st, [false, true]);
                // (its foot, which now shows at the right)
                self.k.quad_uv([v3(x + 0.012 + l, top, z1 - 0.012), v3(x + 0.012 + l, top, z1 - 0.012 - d), v3(x + 0.012 + l, top + t, z1 - 0.012 - d), v3(x + 0.012 + l, top + t, z1 - 0.012)], [[0.0; 2]; 4], Vec3::X, &plain(PAGES, 0.9), [1.0; 4]);
                top += t + 0.001;
            }
        }
    }

    /// One closed book lying down, its back towards -x.
    pub(super) fn book(&mut self, at: Vec3, yaw: f32, w: f32, d: f32, t: f32, c: [f32; 3]) {
        let cover = plain(c, 0.6);
        self.stand_at(at, yaw, |f| {
            let (a, b) = (w * 0.5, d * 0.5);
            let e = 0.0025;
            f.k.bx([-a, 0.0, -b], [a, e, b], &cover);
            f.k.bx([-a, t - e, -b], [a, t, b], &cover);
            f.k.eased(v3(-a + 0.002, t * 0.5, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.002, t * 0.5, b), 0.0015, &cover);
            f.k.bx([-a + 0.003, e, -b + 0.004], [a - 0.004, t - e, b - 0.004], &plain(PAGES, 0.9));
            f.k.bx([-a * 0.55, t, -b * 0.62], [a * 0.6, t + 0.0004, -b * 0.3], &plain(if c[0] + c[1] + c[2] > 1.5 { shade(c, 0.5) } else { [0.78, 0.74, 0.65] }, 0.6));
        });
    }

    pub(super) fn book_pile(&mut self, at: Vec3, n: usize) {
        let mut y = at.y;
        let mut w = self.r.range([0.21, 0.25]);
        for _ in 0..n {
            let (t, yaw, c) = (self.r.range([0.014, 0.034]), self.r.range([-0.25, 0.25]), self.any(&COVERS));
            self.book(v3(at.x, y, at.z), yaw, w, w * 0.7, t, c);
            y += t + 0.0005;
            w *= self.r.range([0.86, 0.98]);
        }
    }

    /// A book lying open.
    pub(super) fn open_book(&mut self, at: Vec3, yaw: f32) {
        let (page, cover) = (plain(PAGES, 0.92), plain(self.any(&COVERS), 0.7));
        self.stand_at(at, yaw, |f| {
            f.k.bx([-0.155, 0.0, -0.112], [0.155, 0.003, 0.112], &cover);
            let us = [-1.0f32, -0.8, -0.45, -0.15, 0.0, 0.15, 0.45, 0.8, 1.0];
            f.k.sheet(&us, &[0.108, -0.108], false, &page, 1.0, |u, z| v3(u * 0.15, 0.004 + 0.017 * (1.0 - (1.0 - u.abs() * 1.9).abs().min(1.0).powi(2)) + 0.006 * (1.0 - u.abs()), z), |u, z| [u * 0.15, z]);
            f.lines(-0.135, -0.02, -0.085, 0.085, 0.0215, 7);
            f.lines(0.02, 0.135, -0.085, 0.085, 0.0215, 7);
        });
    }

    /// Lines of print on a sheet lying at height `y`.
    fn lines(&mut self, x0: f32, x1: f32, z0: f32, z1: f32, y: f32, n: usize) {
        let ink = plain([0.42, 0.42, 0.44], 0.9);
        for i in 0..n {
            let z = z0 + (z1 - z0) * (i as f32 + 0.5) / n as f32;
            let e = if i % 4 == 3 { self.r.range([0.35, 0.8]) } else { 1.0 };
            let b = x0 + (x1 - x0) * e;
            self.k.quad_uv([v3(x0, y, z - 0.0016), v3(b, y, z - 0.0016), v3(b, y, z + 0.0016), v3(x0, y, z + 0.0016)], [[0.0; 2]; 4], Vec3::Y, &ink, [1.0; 4]);
        }
    }

    /// Sheets of paper, squared up in a stack of thickness `t` with a loose one or two on top.
    pub(super) fn papers(&mut self, at: Vec3, yaw: f32, t: f32) {
        let old = self.e < 5;
        let m = plain(if old { [0.8, 0.74, 0.62] } else { [0.88, 0.88, 0.86] }, 0.92);
        self.stand_at(at, yaw, |f| {
            if t > 0.002 {
                f.k.bx([-0.105, 0.0, -0.148], [0.105, t, 0.148], &m);
            }
            let mut y = t;
            for _ in 0..f.r.int(1, 2) {
                let (a, x, z) = (f.r.range([-0.22, 0.22]), f.r.range([-0.02, 0.02]), f.r.range([-0.02, 0.02]));
                f.stand_at(v3(x, y, z), a, |f| {
                    f.k.bx([-0.105, 0.0, -0.148], [0.105, 0.0006, 0.148], &m);
                    f.lines(-0.08, 0.08, -0.115, 0.1, 0.0011, 9);
                });
                y += 0.0012;
            }
        });
    }

    /// A magazine or two, slipped sideways.
    pub(super) fn magazines(&mut self, at: Vec3, n: usize) {
        for i in 0..n {
            let (c, t) = (self.any(&[[0.66, 0.42, 0.35], [0.8, 0.77, 0.71], [0.3, 0.41, 0.47], [0.45, 0.5, 0.42], [0.72, 0.62, 0.48]]), self.any(&[[0.85, 0.84, 0.81], [0.2, 0.2, 0.22]]));
            let (yaw, dx) = (self.r.range([-0.35, 0.35]), self.r.range([-0.02, 0.02]));
            self.stand_at(at + v3(dx, 0.0055 * i as f32, 0.0), yaw, |f| {
                f.k.bx([-0.105, 0.0, -0.14], [0.105, 0.005, 0.14], &plain(c, 0.35));
                f.k.bx([-0.09, 0.005, -0.125], [0.07, 0.0054, -0.085], &plain(t, 0.4));
                f.k.bx([-0.085, 0.005, -0.05], [0.09, 0.0054, 0.11], &plain(shade(c, 0.72), 0.4));
            });
        }
    }

    /// A folded newspaper.
    pub(super) fn newspaper(&mut self, at: Vec3, yaw: f32) {
        let m = plain([0.74, 0.72, 0.67], 0.95);
        self.stand_at(at, yaw, |f| {
            f.k.eased(v3(0.0, 0.006, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.15, 0.006, 0.1), 0.004, &m);
            f.k.bx([-0.13, 0.012, -0.085], [0.13, 0.0124, -0.055], &plain([0.2, 0.2, 0.2], 0.95));
            f.k.bx([0.02, 0.012, -0.04], [0.13, 0.0124, 0.04], &plain([0.45, 0.45, 0.44], 0.95));
            f.lines(-0.13, 0.0, -0.045, 0.085, 0.0126, 8);
        });
    }

    // -------------------------------------------------------------- cups, bottles, food

    pub(super) fn mug(&mut self, at: Vec3, yaw: f32) {
        let g = self.any(&GLAZE);
        let m = plain(g, 0.24);
        let old = self.e < 3;
        self.stand_at(at, yaw, |f| {
            let (r, h) = if old { (0.042, 0.11) } else { (0.04, 0.09) };
            f.k.turned(Vec3::ZERO, &[(r * 0.8, 0.0), (r * 0.97, 0.008), (r, h), (r - 0.0035, h), (r - 0.0045, h * 0.8)], 14, [1.0; 2], &m);
            f.k.turned(Vec3::ZERO, &[(r - 0.004, h * 0.8), (0.0, h * 0.8)], 14, [1.0; 2], &plain([0.16, 0.1, 0.07], 0.25));
            f.k.tube(&[v3(r - 0.002, h * 0.8, 0.0), v3(r + 0.02, h * 0.76, 0.0), v3(r + 0.026, h * 0.5, 0.0), v3(r + 0.016, h * 0.27, 0.0), v3(r - 0.002, h * 0.22, 0.0)], 0.0048, 6, &m);
        });
    }

    pub(super) fn tumbler(&mut self, at: Vec3) {
        self.k.turned(at, &[(0.0, 0.001), (0.028, 0.001), (0.035, 0.11), (0.033, 0.11), (0.027, 0.01), (0.0, 0.01)], 12, [1.0; 2], &clear_glass());
    }

    /// A bottle of radius `r` and height `h` with a label and a cap.
    pub(super) fn bottle(&mut self, at: Vec3, r: f32, h: f32, body: &Mat, label: [f32; 3], cap: [f32; 3]) {
        self.k.turned(at, &[(r * 0.9, 0.0), (r, r * 0.12), (r, h * 0.56), (r * 0.8, h * 0.68), (r * 0.36, h * 0.78), (r * 0.33, h * 0.93)], 12, [1.0; 2], body);
        self.k.turned(at, &[(r * 1.012, h * 0.14), (r * 1.012, h * 0.46)], 12, [1.0; 2], &plain(label, 0.6));
        self.k.turned(at, &[(r * 0.4, h * 0.92), (r * 0.4, h), (0.0, h)], 9, [1.0; 2], &plain(cap, 0.4));
    }

    /// A bowl of radius `r`, with fruit of the season in it if `fruit`.
    pub(super) fn bowl(&mut self, at: Vec3, r: f32, m: &Mat, fruit: bool) {
        self.k.turned(at, &[(r * 0.42, 0.0), (r * 0.5, 0.006), (r * 0.86, r * 0.34), (r, r * 0.56), (r * 0.965, r * 0.565), (r * 0.8, r * 0.34), (r * 0.4, r * 0.1), (0.0, r * 0.08)], 18, [1.0; 2], m);
        if !fruit {
            return;
        }
        let kinds = [([0.55, 0.17, 0.13], 0.036, 0.92), ([0.5, 0.54, 0.24], 0.036, 0.92), ([0.79, 0.47, 0.17], 0.037, 0.97), ([0.8, 0.68, 0.28], 0.03, 1.0)];
        let (a, b) = (kinds[self.r.int(0, 1) as usize], kinds[self.r.int(2, 3) as usize]);
        let turn = self.r.range([0.0, TAU]);
        for i in 0..if r > 0.13 { 7 } else { 4 } {
            let (c, q, flat) = if i % 3 == 1 { b } else { a };
            let t = turn + i as f32 * TAU / 6.0;
            let p = if i == 6 || r <= 0.13 && i == 3 { v3(0.0, r * 0.62, 0.0) } else { v3(t.cos() * r * 0.52, r * 0.4, t.sin() * r * 0.52) };
            let m = plain(shade(c, self.r.range([0.88, 1.1])), 0.42);
            self.k.spun(at + p, &[(0.0, -q * flat), (q * 0.72, -q * 0.66), (q, 0.0), (q * 0.74, q * 0.68), (q * 0.2, q * flat), (0.0, q * flat * 0.88)], 10, [1.0; 2], &m);
        }
    }

    pub(super) fn plate(&mut self, at: Vec3, r: f32, m: &Mat) {
        self.k.turned(at, &[(0.0, 0.001), (r * 0.55, 0.0), (r, 0.014), (r, 0.018), (r * 0.66, 0.007), (0.0, 0.006)], 18, [1.0; 2], m);
    }

    /// A place laid at a table, for someone sitting on its +z side.
    pub(super) fn place_setting(&mut self, at: Vec3, yaw: f32) {
        let (china, metal, linen) = (self.c.china, self.c.metal, self.c.linen);
        self.stand_at(at, yaw, |f| {
            f.plate(Vec3::ZERO, 0.13, &china);
            f.k.bx([-0.19, 0.0, -0.09], [-0.177, 0.0025, 0.09], &metal);
            f.k.bx([0.165, 0.0, -0.1], [0.178, 0.0025, 0.09], &metal);
            f.k.bx([-0.24, 0.0, -0.07], [-0.2, 0.006, 0.07], &linen);
            f.tumbler(v3(0.15, 0.0, -0.16));
        });
    }

    /// A chopping board with something being cut on it.
    pub(super) fn board_and_knife(&mut self, at: Vec3, yaw: f32) {
        let (bw, metal, iron) = (wood([0.66, 0.53, 0.38]), bright([0.72, 0.73, 0.75], 0.28), self.c.iron);
        self.stand_at(at, yaw, |f| {
            f.k.eased(v3(0.0, 0.011, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.17, 0.011, 0.115), 0.006, &bw);
            f.k.bx([-0.14, 0.022, 0.05], [0.05, 0.0236, 0.085], &metal);
            f.k.bx([0.05, 0.022, 0.054], [0.155, 0.037, 0.078], &iron);
            if f.r.chance(0.5) {
                f.half_loaf(v3(-0.03, 0.022, -0.03), 0.4);
            } else {
                let red = plain([0.6, 0.2, 0.14], 0.35);
                for (x, z) in [(-0.09, -0.04), (-0.02, -0.055), (0.05, -0.03)] {
                    f.k.turned(v3(x, 0.022, z), &[(0.018, 0.0), (0.031, 0.018), (0.024, 0.044), (0.0, 0.048)], 10, [1.0; 2], &red);
                }
            }
        });
    }

    pub(super) fn half_loaf(&mut self, at: Vec3, yaw: f32) {
        let (crust, crumb) = (plain([0.56, 0.37, 0.2], 0.9), plain([0.86, 0.77, 0.6], 0.95));
        self.stand_at(at, yaw, |f| {
            f.k.pad([-0.1, 0.0, -0.05], [0.085, 0.085, 0.05], 0.036, 0.006, 59, &crust);
            f.k.bx([0.082, 0.005, -0.042], [0.088, 0.075, 0.042], &crumb);
            f.k.eased(v3(0.13, 0.007, 0.01), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.04, 0.006, 0.044), 0.004, &crumb);
        });
    }

    pub(super) fn kettle(&mut self, at: Vec3, yaw: f32) {
        let (m, iron) = (self.c.metal, self.c.iron);
        let steel = if self.e < 5 { bright([0.62, 0.42, 0.3], 0.3) } else { bright([0.74, 0.75, 0.77], 0.24) };
        self.stand_at(at, yaw, |f| {
            f.k.turned(Vec3::ZERO, &[(0.085, 0.0), (0.085, 0.018), (0.078, 0.02), (0.082, 0.035), (0.076, 0.1), (0.058, 0.17), (0.05, 0.178), (0.0, 0.186)], 18, [1.0; 2], &steel);
            f.k.turned(Vec3::Y * 0.184, &[(0.01, 0.0), (0.012, 0.014), (0.0, 0.018)], 9, [1.0; 2], &iron);
            f.k.sweep(&[(v3(0.055, 0.1, 0.0), 0.03, 0.03), (v3(0.09, 0.15, 0.0), 0.02, 0.022), (v3(0.108, 0.165, 0.0), 0.014, 0.014)], Vec3::Z, &steel);
            f.k.tube(&[v3(-0.06, 0.165, 0.0), v3(-0.12, 0.17, 0.0), v3(-0.13, 0.09, 0.0), v3(-0.115, 0.05, 0.0)], 0.0085, 8, if f.e < 5 { &m } else { &iron });
        });
    }

    pub(super) fn toaster(&mut self, at: Vec3, yaw: f32) {
        let body = if self.r.chance(0.5) { bright([0.76, 0.77, 0.79], 0.25) } else { plain(self.any(&GLAZE), 0.3) };
        let iron = self.c.iron;
        self.stand_at(at, yaw, |f| {
            f.k.pad([-0.14, 0.012, -0.08], [0.14, 0.185, 0.08], 0.032, 0.0, 59, &body);
            f.k.bx([-0.13, 0.0, -0.07], [0.13, 0.014, 0.07], &iron);
            for z in [-0.032, 0.032] {
                f.k.bx([-0.1, 0.183, z - 0.012], [0.1, 0.186, z + 0.012], &iron);
            }
            f.k.bx([0.14, 0.1, -0.018], [0.156, 0.115, 0.018], &iron);
        });
    }

    /// Wooden spoons and a whisk in a crock.
    pub(super) fn utensils(&mut self, at: Vec3) {
        let (m, pale, metal) = (plain(self.any(&GLAZE), 0.35), wood([0.68, 0.55, 0.39]), self.c.metal);
        self.k.turned(at, &[(0.045, 0.0), (0.052, 0.01), (0.054, 0.13), (0.049, 0.13), (0.047, 0.1), (0.0, 0.1)], 14, [1.0; 2], &m);
        for i in 0..5 {
            let a = i as f32 * 1.3 + 0.4;
            let l = self.r.range([0.25, 0.31]);
            let (p, q) = (at + v3(a.cos() * -0.02, 0.03, a.sin() * -0.02), at + v3(a.cos() * 0.062, l, a.sin() * 0.05));
            let m = if i % 2 == 0 { &pale } else { &metal };
            self.k.sweep(&[(p, 0.009, 0.007), (p.lerp(q, 0.78), 0.01, 0.007), (p.lerp(q, 0.86), 0.042, 0.008), (q, 0.03, 0.006)], v3(-a.sin(), 0.0, a.cos()), m);
        }
    }

    /// Jars with lids, tallest first.
    pub(super) fn jars(&mut self, at: Vec3, n: usize) {
        let (m, lid) = (plain(self.any(&GLAZE[..3]), 0.28), self.c.pale);
        let mut x = at.x;
        for i in 0..n {
            let r = 0.052 - 0.006 * i as f32;
            let h = 0.17 - 0.032 * i as f32;
            self.k.turned(v3(x, at.y, at.z), &[(r * 0.94, 0.0), (r, 0.008), (r, h * 0.8), (r * 0.9, h * 0.86)], 14, [1.0; 2], &m);
            self.k.turned(v3(x, at.y, at.z), &[(r * 0.95, h * 0.84), (r * 0.95, h * 0.95), (r * 0.85, h), (0.0, h)], 14, [1.0; 2], &lid);
            x += r * 2.0 + 0.012;
        }
    }

    /// Washing-up liquid, a brush in a cup and a cloth over the edge of a sink.
    pub(super) fn sink_things(&mut self, at: Vec3) {
        if self.e >= 5 {
            let c = self.any(&[[0.46, 0.6, 0.42], [0.76, 0.66, 0.36], [0.5, 0.62, 0.68]]);
            self.bottle(at, 0.032, 0.23, &plain(c, 0.3), [0.85, 0.85, 0.83], [0.86, 0.86, 0.84]);
        }
        let (m, pale) = (self.c.china, self.c.pale);
        self.k.turned(at + v3(0.1, 0.0, 0.01), &[(0.034, 0.0), (0.038, 0.075), (0.034, 0.075), (0.03, 0.02), (0.0, 0.02)], 12, [1.0; 2], &m);
        self.k.lath(at + v3(0.09, 0.03, 0.01), at + v3(0.125, 0.23, 0.0), Vec3::Z, 0.014, 0.01, &pale);
        self.k.block(at + v3(0.128, 0.24, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.022, 0.024, 0.016), &plain([0.82, 0.8, 0.74], 0.95));
    }

    /// Plates and a cup draining in a rack.
    pub(super) fn dish_rack(&mut self, at: Vec3) {
        let (metal, china) = (self.c.metal, self.c.china);
        for z in [-0.14, 0.14] {
            for y in [0.012, 0.09] {
                self.k.cord(&[at + v3(-0.18, y, z), at + v3(0.18, y, z)], 0.003, &metal);
            }
        }
        for x in [-0.18, 0.18] {
            for y in [0.012, 0.09] {
                self.k.cord(&[at + v3(x, y, -0.14), at + v3(x, y, 0.14)], 0.003, &metal);
            }
        }
        for i in 0..9 {
            let x = -0.16 + 0.04 * i as f32;
            self.k.cord(&[at + v3(x, 0.09, -0.14), at + v3(x, 0.012, -0.12), at + v3(x, 0.012, 0.12), at + v3(x, 0.09, 0.14)], 0.002, &metal);
        }
        for i in 0..self.r.int(2, 4) {
            let k = self.apart(|f| f.plate(Vec3::ZERO, 0.115, &china));
            self.k.place_q(&k, at + v3(-0.12 + 0.04 * i as f32, 0.125, 0.0), Quat::from_rotation_z(-FRAC_PI_2 + 0.16));
        }
        self.k.turned(at + v3(0.12, 0.015, 0.05), &[(0.038, 0.0), (0.039, 0.02), (0.033, 0.085), (0.0, 0.09)], 12, [1.0; 2], &china);
    }

    /// A jug, tankards and a loaf: an old table with someone at it.
    pub(super) fn jug(&mut self, at: Vec3, yaw: f32, h: f32) {
        let m = plain(self.any(&[[0.55, 0.38, 0.28], [0.62, 0.52, 0.4], [0.4, 0.36, 0.3]]), 0.5);
        self.stand_at(at, yaw, |f| {
            let r = h * 0.34;
            f.k.turned(Vec3::ZERO, &[(r * 0.62, 0.0), (r * 0.92, h * 0.16), (r, h * 0.36), (r * 0.78, h * 0.62), (r * 0.54, h * 0.8), (r * 0.62, h), (r * 0.54, h), (r * 0.45, h * 0.82), (0.0, h * 0.7)], 16, [1.0; 2], &m);
            f.k.tube(&[v3(-r * 0.52, h * 0.93, 0.0), v3(-r * 1.15, h * 0.9, 0.0), v3(-r * 1.3, h * 0.62, 0.0), v3(-r * 0.9, h * 0.42, 0.0)], h * 0.04, 8, &m);
        });
    }

    // -------------------------------------------------------------- desk things

    /// Keys, a mouse, and their leads running off the back of the top at `back`.
    pub(super) fn keyboard(&mut self, at: Vec3, back: f32) {
        let light = self.r.chance(0.35);
        let (body, key) = if light { (plain([0.72, 0.73, 0.74], 0.5), plain([0.86, 0.86, 0.86], 0.6)) } else { (plain([0.1, 0.1, 0.11], 0.5), plain([0.17, 0.17, 0.18], 0.6)) };
        let yaw = self.r.range([-0.06, 0.06]);
        self.stand_at(at, yaw, |f| {
            let from = f.k.m.vertices.len();
            f.k.bx([-0.215, 0.0, -0.07], [0.215, 0.014, 0.07], &body);
            for row in 0..5 {
                let z = -0.052 + 0.0245 * row as f32;
                let mut x = -0.205f32;
                let mut i = 0;
                while x < 0.2 {
                    let w = if row == 4 && i == 3 { 0.125 } else if (row + i) % 13 == 1 { 0.03 } else { 0.0205 };
                    let e = (x + w - 0.0025).min(0.205);
                    f.k.quad_uv([v3(x, 0.0175, z - 0.0105), v3(e, 0.0175, z - 0.0105), v3(e, 0.0165, z + 0.0105), v3(x, 0.0165, z + 0.0105)], [[x, z], [e, z], [e, z + 0.02], [x, z + 0.02]], Vec3::Y, &key, [1.0; 4]);
                    f.k.quad_uv([v3(x, 0.012, z + 0.0115), v3(e, 0.012, z + 0.0115), v3(e, 0.0165, z + 0.0105), v3(x, 0.0165, z + 0.0105)], [[x, 0.0], [e, 0.0], [e, 0.005], [x, 0.005]], Vec3::Z, &key, [0.6, 0.6, 1.0, 1.0]);
                    x += w;
                    i += 1;
                }
            }
            f.k.warp(from, |p| p + Vec3::Y * (0.06 - p.z) * 0.06 * (p.y / 0.014).min(1.0));
        });
        let wire = plain(if light { [0.6, 0.6, 0.6] } else { [0.08, 0.08, 0.085] }, 0.6);
        self.k.cord(&[at + v3(0.02, 0.008, -0.068), at + v3(0.05, 0.003, (-0.07 + back) * 0.6), v3(at.x + 0.03, at.y + 0.003, at.z + back)], 0.002, &wire);
        let m = at + v3(self.r.range([0.27, 0.31]), 0.0, self.r.range([-0.02, 0.03]));
        self.k.turned(m, &[(0.05, 0.0), (0.052, 0.01), (0.044, 0.026), (0.022, 0.035), (0.0, 0.036)], 14, [0.6, 1.05], &body);
        self.k.bx([m.x - 0.004, m.y + 0.03, m.z - 0.035], [m.x + 0.004, m.y + 0.0365, m.z - 0.018], &key);
        self.k.cord(&[m + v3(0.0, 0.01, -0.05), m + v3(0.02, 0.003, -0.13), m + v3(-0.03, 0.003, -0.19), v3(m.x - 0.05, at.y + 0.003, at.z + back)], 0.0018, &wire);
    }

    /// An open laptop, its screen towards +z.
    pub(super) fn laptop(&mut self, at: Vec3, yaw: f32) {
        let g = plain(self.any(&[[0.62, 0.63, 0.65], [0.24, 0.25, 0.26]]), 0.38);
        let black = plain([0.06, 0.06, 0.065], 0.4);
        self.stand_at(at, yaw, |f| {
            f.k.eased(v3(0.0, 0.008, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.16, 0.007, 0.112), 0.004, &g);
            for row in 0..5 {
                for (a, b) in [(-0.142, -0.05), (-0.048, 0.044), (0.046, 0.142)] {
                    let z = -0.088 + 0.0205 * row as f32;
                    f.k.bx([a, 0.015, z], [b, 0.0158, z + 0.0175], &black);
                }
            }
            f.k.bx([-0.05, 0.015, 0.03], [0.05, 0.0155, 0.098], &plain([0.5, 0.51, 0.52], 0.3));
            let lid = f.apart(|f| {
                f.k.eased(v3(0.0, 0.11, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.16, 0.108, 0.003), 0.002, &g);
                f.k.bx([-0.156, 0.006, 0.003], [0.156, 0.214, 0.0036], &black);
                f.page_on_screen(-0.149, 0.016, 0.149, 0.207, 0.0036);
            });
            f.k.place_q(&lid, v3(0.0, 0.012, -0.112), Quat::from_rotation_x(-0.32));
        });
    }

    /// What is on a screen facing +z: a window or two on a calm ground, with a bar and lines of text.
    pub(super) fn page_on_screen(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, z: f32) {
        let (w, h) = (x1 - x0, y1 - y0);
        let glass = |c: [f32; 3]| plain(c, 0.23);
        let off = self.r.chance(0.15);
        let ground = self.any(&[[0.16, 0.22, 0.29], [0.22, 0.28, 0.28], [0.27, 0.25, 0.3], [0.1, 0.12, 0.15]]);
        self.k.bx([x0, y0, z], [x1, y1, z + 0.0006], &glass(if off { [0.02, 0.022, 0.026] } else { ground }));
        if off {
            return;
        }
        let at = |f: &mut F, a: [f32; 4], l: f32, c: [f32; 3]| f.k.bx([x0 + w * a[0], y0 + h * a[1], z + 0.0006 * l], [x0 + w * a[2], y0 + h * a[3], z + 0.0006 * (l + 1.0)], &glass(c));
        at(self, [0.0, 0.0, 1.0, 0.045], 1.0, [0.12, 0.13, 0.15]);
        let dark = self.r.chance(0.35);
        let (page, bar, ink) = if dark { ([0.15, 0.16, 0.18], [0.21, 0.22, 0.25], [0.55, 0.62, 0.66]) } else { ([0.86, 0.87, 0.88], [0.7, 0.73, 0.76], [0.42, 0.45, 0.5]) };
        let (a, b) = (self.r.range([0.02, 0.18]), self.r.range([0.72, 0.98]));
        at(self, [a, 0.1, b, 0.95], 1.0, page);
        at(self, [a, 0.89, b, 0.95], 2.0, bar);
        for i in 0..8 {
            let y = 0.82 - 0.085 * i as f32;
            let e = a + (b - a) * self.r.range([0.4, 0.93]);
            at(self, [a + 0.04, y, e, y + 0.022], 2.0, if i == 0 { shade(ink, 0.7) } else { ink });
        }
        if self.r.chance(0.5) {
            at(self, [b - (b - a) * 0.34, 0.18, b - 0.03, 0.5], 3.0, self.c.cloth2.col.powf(1.0 / 2.2).to_array());
        }
    }

    /// A flat screen on a foot, `w` wide, its face towards +z.
    pub(super) fn flat_screen(&mut self, at: Vec3, yaw: f32, w: f32) {
        let (body, dark) = (plain([0.09, 0.09, 0.1], 0.45), plain([0.16, 0.16, 0.17], 0.4));
        let h = w * 0.575;
        self.stand_at(at, yaw, |f| {
            f.k.eased(v3(0.0, 0.005, -0.01), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.115, 0.005, 0.085), 0.003, &dark);
            f.k.sweep(&[(v3(0.0, 0.008, -0.05), 0.05, 0.018), (v3(0.0, 0.12, -0.056), 0.04, 0.016), (v3(0.0, 0.12 + h * 0.5, -0.045), 0.04, 0.016)], Vec3::X, &dark);
            f.k.pad([-w * 0.32, 0.12 + h * 0.16, -0.042], [w * 0.32, 0.12 + h * 0.84, -0.008], 0.014, 0.0, 31, &body);
            f.k.eased(v3(0.0, 0.12 + h * 0.5, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w * 0.5, h * 0.5, 0.009), 0.0035, &body);
            f.page_on_screen(-w * 0.5 + 0.009, 0.12 + 0.018, w * 0.5 - 0.009, 0.12 + h - 0.009, 0.0092);
            f.k.cord(&[v3(0.03, 0.12 + h * 0.3, -0.04), v3(0.045, 0.06, -0.09), v3(0.05, 0.003, -0.11), v3(0.05, 0.003, -0.15)], 0.003, &body);
        });
    }

    /// A desk telephone of the day: keys, a dial, or a candlestick.
    pub(super) fn telephone(&mut self, at: Vec3, yaw: f32) {
        let black = plain(if self.e >= 5 && !self.analog { [0.13, 0.13, 0.14] } else { [0.05, 0.05, 0.05] }, 0.32);
        let (metal, dial) = (self.c.metal, self.analog);
        let e = self.e;
        self.stand_at(at, yaw, |f| {
            if e < 5 {
                f.k.turned(Vec3::ZERO, &[(0.0, 0.002), (0.062, 0.002), (0.064, 0.014), (0.03, 0.03), (0.014, 0.045), (0.013, 0.21), (0.024, 0.225), (0.016, 0.24)], 16, [1.0; 2], &black);
                f.k.tube(&[v3(0.0, 0.235, 0.0), v3(0.0, 0.25, 0.03), v3(0.0, 0.255, 0.05)], 0.012, 9, &metal);
                f.k.tube(&[v3(0.028, 0.15, 0.0), v3(0.038, 0.24, 0.0)], 0.014, 9, &black);
                return;
            }
            let from = f.k.m.vertices.len();
            f.k.pad([-0.095, 0.0, -0.1], [0.095, 0.05, 0.1], 0.013, 0.0, 59, &black);
            f.k.warp(from, |p| v3(p.x * (1.0 - p.y * 1.6), p.y * (1.0 - (p.z + 0.1) * 2.2), p.z));
            f.k.pad([-0.092, 0.052, -0.085], [-0.05, 0.078, 0.095], 0.012, 0.0, 63, &black);
            if dial {
                let k = f.apart(|f| f.k.turned(Vec3::ZERO, &[(0.043, 0.0), (0.043, 0.008), (0.018, 0.01), (0.0, 0.01)], 18, [1.0; 2], &plain([0.5, 0.49, 0.45], 0.4)));
                f.k.place_q(&k, v3(0.025, 0.038, 0.02), Quat::from_rotation_x(0.12));
            } else {
                f.k.bx([-0.025, 0.044, -0.06], [0.07, 0.049, -0.02], &plain([0.4, 0.46, 0.42], 0.25));
                for i in 0..12 {
                    let (x, z) = (-0.018 + 0.031 * (i % 3) as f32, 0.0 + 0.021 * (i / 3) as f32);
                    f.k.bx([x, 0.025, z], [x + 0.022, 0.042 - z * 0.13, z + 0.013], &plain([0.6, 0.61, 0.62], 0.5));
                }
            }
            let curl: Vec<Vec3> = (0..12).map(|i| { let t = i as f32 / 11.0; v3(-0.075 - 0.035 * (t * PI).sin(), 0.06 * (1.0 - t) + 0.004 + 0.01 * (i % 2) as f32, 0.09 + 0.02 * (t * TAU).sin()) }).collect();
            f.k.cord(&curl, 0.0025, &black);
        });
    }

    pub(super) fn mobile(&mut self, at: Vec3, yaw: f32) {
        self.stand_at(at, yaw, |f| {
            f.k.eased(v3(0.0, 0.0045, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.036, 0.0042, 0.075), 0.0025, &plain([0.12, 0.13, 0.15], 0.35));
            f.k.bx([-0.033, 0.0087, -0.072], [0.033, 0.0091, 0.072], &plain([0.02, 0.022, 0.026], 0.22));
        });
    }

    /// Pens and scissors in a pot; quills and an inkwell before that.
    pub(super) fn pens(&mut self, at: Vec3) {
        if self.e < 4 {
            let (iron, quill) = (self.c.iron, plain([0.84, 0.82, 0.76], 0.9));
            self.k.turned(at, &[(0.03, 0.0), (0.034, 0.012), (0.03, 0.036), (0.014, 0.044), (0.016, 0.052)], 12, [1.0; 2], &iron);
            self.k.sweep(&[(at + v3(0.0, 0.03, 0.0), 0.003, 0.003), (at + v3(0.03, 0.12, 0.0), 0.006, 0.003), (at + v3(0.06, 0.19, -0.01), 0.032, 0.003), (at + v3(0.1, 0.26, -0.02), 0.01, 0.002)], Vec3::Z, &quill);
            return;
        }
        let pot = plain(self.any(&GLAZE), 0.4);
        self.k.turned(at, &[(0.034, 0.0), (0.037, 0.006), (0.037, 0.095), (0.033, 0.095), (0.032, 0.07), (0.0, 0.07)], 14, [1.0; 2], &pot);
        for (i, c) in [[0.12, 0.16, 0.3], [0.16, 0.16, 0.17], [0.62, 0.5, 0.26], [0.5, 0.16, 0.14], [0.7, 0.7, 0.7]].into_iter().enumerate() {
            let a = i as f32 * 1.26 + 0.3;
            let l = self.r.range([0.125, 0.155]);
            self.k.tube(&[at + v3(a.cos() * -0.015, 0.02, a.sin() * -0.015), at + v3(a.cos() * 0.036, l, a.sin() * 0.034)], 0.0038, 6, &plain(c, 0.4));
        }
    }

    /// Trays of post, one over the other.
    pub(super) fn in_tray(&mut self, at: Vec3, yaw: f32) {
        let m = if self.e < 5 { self.c.wood } else { plain([0.2, 0.21, 0.22], 0.5) };
        self.stand_at(at, yaw, |f| {
            for i in 0..2 {
                let y = 0.075 * i as f32;
                f.k.bx([-0.125, y, -0.165], [0.125, y + 0.005, 0.165], &m);
                for s in [-1.0f32, 1.0] {
                    f.k.bx([s * 0.125, y, -0.165], [s * 0.119, y + 0.07, 0.165], &m);
                }
                f.k.bx([-0.125, y, -0.165], [0.125, y + 0.05, -0.159], &m);
                let t = f.r.range([0.004, 0.035]);
                f.papers(v3(0.0, y + 0.006, 0.01), 0.0, t);
            }
        });
    }

    /// A notebook with a pen across it.
    pub(super) fn notebook(&mut self, at: Vec3, yaw: f32) {
        let c = self.any(&COVERS);
        self.book(at, yaw, 0.15, 0.21, 0.014, c);
        let a = yaw + 0.6;
        let d = v3(a.cos(), 0.0, a.sin()) * 0.07;
        self.k.tube(&[at + v3(0.0, 0.0185, 0.0) - d, at + v3(0.0, 0.0185, 0.0) + d], 0.0042, 6, &plain([0.13, 0.15, 0.22], 0.35));
    }

    /// A photograph in a frame, leaning back on its strut.
    pub(super) fn photo(&mut self, at: Vec3, yaw: f32, w: f32, h: f32) {
        let fr = [self.c.wood, self.c.metal, self.c.iron][self.r.int(0, 2) as usize];
        let sky = self.any(&[[0.62, 0.66, 0.68], [0.7, 0.66, 0.58], [0.45, 0.5, 0.48]]);
        self.stand_at(at, yaw, |f| {
            let k = f.apart(|f| {
                f.k.moulded(-w * 0.5, w * 0.5, 0.0, h, 0.0, &[(0.0, -0.008), (0.0, 0.004), (0.003, 0.006), (0.014, 0.004), (0.015, 0.0)], &fr, &plain([0.86, 0.85, 0.81], 0.5));
                f.k.bx([-w * 0.33, h * 0.17, 0.0], [w * 0.33, h * 0.83, 0.001], &plain(sky, 0.35));
                f.k.bx([-w * 0.33, h * 0.17, 0.0], [w * 0.33, h * 0.4, 0.0015], &plain(shade(sky, 0.6), 0.35));
                f.k.bx([-w * 0.1, h * 0.22, 0.0], [w * 0.08, h * 0.62, 0.002], &plain([0.3, 0.24, 0.22], 0.35));
                f.k.quad_uv([v3(-w * 0.5, 0.0, -0.008), v3(w * 0.5, 0.0, -0.008), v3(w * 0.5, h, -0.008), v3(-w * 0.5, h, -0.008)], [[0.0; 2]; 4], -Vec3::Z, &fr, [1.0; 4]);
                f.k.lath(v3(0.0, h * 0.6, -0.009), v3(0.0, 0.0, -h * 0.4), Vec3::Z, 0.03, 0.003, &fr);
            });
            f.k.place_q(&k, Vec3::ZERO, Quat::from_rotation_x(-0.2));
        });
    }

    // -------------------------------------------------------------- green things and ornaments

    /// Leaves springing from `c`: `n` blades about `len` long and `wide` across that arch over by `droop`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn leaves(&mut self, c: Vec3, n: usize, len: f32, wide: f32, droop: f32, green: [f32; 3], spread: f32) {
        let turn = self.r.range([0.0, TAU]);
        for i in 0..n {
            let a = turn + i as f32 * 2.399;
            let k = ((i as f32 + 0.5) / n as f32).sqrt();
            let l = len * self.r.range([0.72, 1.08]) * (1.0 - 0.25 * k);
            let up = 1.25 - k * spread;
            let m = plain(shade(green, self.r.range([0.72, 1.18])), 0.5);
            let (dir, side) = (v3(a.cos(), 0.0, a.sin()), v3(-a.sin(), 0.0, a.cos()));
            let p = |t: f32| c + dir * (l * t * up.cos() + 0.004) + Vec3::Y * (l * t * up.sin() - droop * l * t * t);
            let w = |t: f32| wide * 0.5 * (PI * (0.1 + 0.9 * t as f32).powf(0.8)).sin().max(0.04);
            // folded along the rib, so the two halves catch the light apart
            let q = [0.0f32, 0.35, 0.7, 1.0].map(|t| (p(t), w(t)));
            let rib = self.k.m.vertices.len() as u32;
            for (j, (o, w)) in q.iter().enumerate() {
                let d = (q[(j + 1).min(3)].0 - q[j.max(1) - 1].0).normalize_or(Vec3::Y);
                let nn = side.cross(d).normalize_or(Vec3::Y);
                let nn = if nn.y < 0.0 { -nn } else { nn };
                for face in [1.0f32, -1.0] {
                    for (s, lift) in [(-1.0f32, 0.35), (0.0, 0.0), (1.0, 0.35)] {
                        self.k.m.vert_ex(*o + side * s * *w + nn * w * lift, (nn - side * s * 0.45) * face, m.col, 0.0, [s * w, j as f32 * 0.1], m.id, if j == 0 { 0.5 } else { 0.95 }, 0, m.layer);
                    }
                }
            }
            let out = side.cross(q[1].0 - q[0].0).y > 0.0;
            for j in 0..3u32 {
                for f in 0..2u32 {
                    for h in 0..2u32 {
                        let b = rib + j * 6 + f * 3 + h;
                        if (f == 0) == out { self.k.m.quad(b, b + 1, b + 7, b + 6) } else { self.k.m.quad(b, b + 6, b + 7, b + 1) }
                    }
                }
            }
        }
    }

    /// A small plant in a pot: a succulent, a trailing one or a leafy one.
    pub(super) fn little_plant(&mut self, at: Vec3) {
        let glaze = plain(if self.e < 5 { [0.58, 0.4, 0.3] } else { self.any(&GLAZE) }, 0.5);
        let r = self.r.range([0.045, 0.06]);
        self.k.turned(at, &[(r * 0.72, 0.0), (r * 0.98, r * 1.5), (r, r * 1.55), (r, r * 1.75), (r * 0.9, r * 1.75), (r * 0.88, r * 1.5), (0.0, r * 1.5)], 14, [1.0; 2], &glaze);
        let c = at + Vec3::Y * r * 1.5;
        match self.r.int(0, 2) {
            0 => self.leaves(c, 14, r * 1.3, r * 0.55, 0.1, [0.4, 0.5, 0.42], 1.1),
            1 => self.leaves(c, 11, r * 3.4, r * 0.4, 0.55, [0.3, 0.43, 0.23], 0.9),
            _ => self.leaves(c, 10, r * 2.6, r * 1.15, 0.45, [0.23, 0.36, 0.2], 0.85),
        }
    }

    /// A vase of `h` with stems in it: flowers, or dried grass.
    pub(super) fn vase(&mut self, at: Vec3, h: f32) {
        let m = plain(self.any(&GLAZE), 0.3);
        let r = h * 0.27;
        self.k.turned(at, &[(r * 0.6, 0.0), (r * 0.95, h * 0.2), (r, h * 0.42), (r * 0.62, h * 0.78), (r * 0.46, h * 0.9), (r * 0.56, h), (r * 0.48, h), (r * 0.36, h * 0.88), (0.0, h * 0.8)], 16, [1.0; 2], &m);
        let dry = self.r.chance(0.5);
        let (stem, head) = if dry { (plain([0.62, 0.53, 0.37], 0.95), [0.74, 0.65, 0.49]) } else { (plain([0.3, 0.4, 0.22], 0.8), self.any(&[[0.82, 0.79, 0.72], [0.72, 0.5, 0.46], [0.78, 0.66, 0.36]])) };
        for i in 0..7 {
            let a = i as f32 * 2.4;
            let k = 0.35 + 0.65 * (i as f32 / 7.0);
            let l = h * self.r.range([0.75, 1.15]);
            let (p, q) = (at + v3(0.0, h * 0.85, 0.0), at + v3(a.cos() * h * 0.38 * k, h + l * (1.0 - 0.3 * k), a.sin() * h * 0.38 * k));
            let mid = p.lerp(q, 0.55) + Vec3::Y * h * 0.05;
            self.k.pipe_thin(&[p, mid, q], 0.0018, &stem);
            let c = plain(shade(head, self.r.range([0.85, 1.1])), 0.85);
            if dry {
                self.k.spun(q - Vec3::Y * 0.02, &[(0.002, 0.0), (0.009, 0.025), (0.0, 0.075)], 6, [1.0; 2], &c);
            } else {
                self.k.spun(q - Vec3::Y * 0.01, &[(0.004, 0.0), (0.024, 0.014), (0.02, 0.026), (0.007, 0.02), (0.0, 0.026)], 8, [1.0; 2], &c);
            }
        }
        if !dry {
            self.leaves(at + Vec3::Y * h * 0.95, 6, h * 0.5, h * 0.16, 0.4, [0.27, 0.38, 0.22], 0.7);
        }
    }

    pub(super) fn candle(&mut self, at: Vec3) {
        let (glaze, wax) = (plain(self.any(&GLAZE), 0.35), plain([0.86, 0.82, 0.72], 0.6));
        self.k.turned(at, &[(0.04, 0.0), (0.045, 0.008), (0.045, 0.014), (0.0, 0.01)], 14, [1.0; 2], &glaze);
        let h = self.r.range([0.05, 0.12]);
        self.k.turned(at, &[(0.03, 0.01), (0.03, h), (0.026, h + 0.004), (0.02, h - 0.004), (0.0, h - 0.006)], 14, [1.0; 2], &wax);
        self.k.post(at, 0.0012, h - 0.006, h + 0.01, 4, &plain([0.1, 0.09, 0.08], 1.0), false);
    }

    pub(super) fn remote(&mut self, at: Vec3, yaw: f32) {
        let (m, k) = (plain([0.09, 0.09, 0.1], 0.5), plain([0.32, 0.32, 0.34], 0.6));
        self.stand_at(at, yaw, |f| {
            f.k.eased(v3(0.0, 0.009, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.022, 0.008, 0.09), 0.005, &m);
            for i in 0..12 {
                let (x, z) = (-0.013 + 0.0105 * (i % 3) as f32, -0.06 + 0.02 * (i / 3) as f32);
                f.k.bx([x, 0.017, z], [x + 0.007, 0.0185, z + 0.01], &k);
            }
        });
    }

    // -------------------------------------------------------------- cloth and floor things

    /// Towels or clothes folded in a pile, their folds to the front (+z).
    pub(super) fn folded(&mut self, at: Vec3, yaw: f32, w: f32, d: f32, n: usize) {
        let set = [self.c.linen, self.c.cloth2, self.c.cloth];
        self.stand_at(at, yaw, |f| {
            let mut y = 0.0;
            for _ in 0..n {
                let t = f.r.range([0.035, 0.05]);
                let m = set[f.r.int(0, 2) as usize];
                let (dx, dz) = (f.r.range([-0.008, 0.008]), f.r.range([-0.01, 0.01]));
                for half in 0..2 {
                    let q = y + t * 0.5 * half as f32;
                    f.k.pad([-w * 0.5 + dx, q, -d * 0.5 + dz], [w * 0.5 + dx, q + t * 0.52, d * 0.5 + dz], t * 0.25, t * 0.05, 63, &m);
                }
                y += t;
            }
        });
    }

    /// A pair of shoes side by side, toes towards +z.
    pub(super) fn shoes(&mut self, at: Vec3, yaw: f32) {
        let c = self.any(&[[0.2, 0.15, 0.12], [0.1, 0.1, 0.1], [0.42, 0.3, 0.2], [0.62, 0.61, 0.58], [0.25, 0.29, 0.36]]);
        let (m, sole, dark) = (plain(c, 0.55), plain(if c[0] > 0.5 || c[2] > 0.3 { [0.78, 0.77, 0.73] } else { [0.09, 0.08, 0.075] }, 0.8), plain([0.07, 0.06, 0.055], 1.0));
        self.stand_at(at, yaw, |f| {
            for s in [-1.0f32, 1.0] {
                let (turn, back) = (f.r.range([-0.16, 0.16]), f.r.range([-0.03, 0.03]));
                f.stand_at(v3(s * 0.065, 0.0, back), turn, |f| {
                    // the outline of a foot, wider at the ball
                    let ring = |z: f32| 0.027 + 0.017 * (1.0 - ((z - 0.055) / 0.09).powi(2)).max(0.0) + 0.006 * (1.0 - ((z + 0.09) / 0.05).powi(2)).max(0.0);
                    let zs = [-0.14f32, -0.133, -0.09, -0.03, 0.02, 0.065, 0.105, 0.132, 0.141, 0.144];
                    let half = |z: f32| ring(z) * ((z + 0.14f32).min(0.144 - z) / 0.03).clamp(0.0, 1.0).sqrt();
                    let top = |z: f32| if z < -0.02 { 0.082 } else { 0.082 - 0.045 * ((z + 0.02) / 0.11).min(1.0) } * ((z + 0.142f32).min(0.146 - z) / 0.022).clamp(0.05, 1.0).sqrt();
                    let us = [-1.0f32, -0.92, -0.6, -0.25, 0.25, 0.6, 0.92, 1.0];
                    f.k.sheet(&us, &zs, true, &m, 1.0, |u, z| v3(u * half(z) * (1.0 - 0.12 * (1.0 - u * u)), 0.02 + (top(z) - 0.02) * (1.0 - u.powi(6)).max(0.0).sqrt(), z), |u, z| [u * 0.05, z]);
                    f.k.sheet(&[-1.0, 1.0], &zs, true, &sole, 1.0, |u, z| v3(u * (half(z) + 0.003), 0.021, z), |u, z| [u, z]);
                    for u in [-1.0f32, 1.0] {
                        f.k.sheet(&[0.0, 0.021], &zs, u < 0.0, &sole, 1.0, |y, z| v3(u * (half(z) + 0.003), y, z), |y, z| [y, z]);
                    }
                    // the opening
                    f.k.spun(v3(0.0, 0.0845, -0.075), &[(0.021, -0.004), (0.022, 0.0), (0.0, 0.0)], 12, [1.0, 2.1], &dark);
                });
            }
        });
    }

    /// A wastepaper bin with something in it.
    pub(super) fn waste_bin(&mut self, at: Vec3) {
        let m = if self.e < 5 { plain([0.5, 0.39, 0.26], 0.95) } else { plain(self.any(&[[0.16, 0.16, 0.17], [0.5, 0.51, 0.52], [0.7, 0.69, 0.66]]), 0.55) };
        self.k.turned(at, &[(0.0, 0.004), (0.105, 0.004), (0.11, 0.012), (0.135, 0.29), (0.139, 0.295), (0.135, 0.3), (0.13, 0.295), (0.108, 0.03), (0.0, 0.03)], 18, [1.0; 2], &m);
        let paper = plain([0.82, 0.81, 0.77], 0.95);
        for (i, (x, y, z)) in [(0.03, 0.2, 0.02), (-0.045, 0.17, 0.03), (0.0, 0.15, -0.05)].into_iter().enumerate() {
            let q = Quat::from_rotation_y(i as f32 * 1.3) * Quat::from_rotation_x(i as f32);
            let k = self.apart(|f| f.k.spun(Vec3::ZERO, &[(0.0, -0.042), (0.034, -0.026), (0.05, 0.004), (0.028, 0.034), (0.0, 0.04)], 6, [1.0, 0.86], &paper));
            self.k.place_q(&k, at + v3(x, y, z), q);
        }
    }

    /// A twin wall socket at (x, y) on the wall face `z`, with a plug in it if `lead` runs to somewhere.
    pub(super) fn socket(&mut self, x: f32, y: f32, z: f32, lead: Option<&[Vec3]>) {
        if self.e < 5 {
            return;
        }
        let (m, dark) = (plain([0.88, 0.88, 0.86], 0.35), plain([0.1, 0.1, 0.1], 0.6));
        self.k.moulded(x - 0.073, x + 0.073, y - 0.043, y + 0.043, z, &[(0.0, 0.0), (0.0, 0.007), (0.003, 0.0095)], &m, &m);
        for s in [-1.0f32, 1.0] {
            for (a, b) in [(-0.012, 0.008), (0.006, 0.008), (-0.003, -0.012)] {
                self.k.bx([x + s * 0.034 + a, y + b - 0.004, z + 0.0095], [x + s * 0.034 + a + 0.005, y + b + 0.004, z + 0.0099], &dark);
            }
        }
        if let Some(to) = lead {
            let black = plain([0.07, 0.07, 0.075], 0.55);
            self.k.eased(v3(x + 0.034, y, z + 0.022), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.018, 0.02, 0.013), 0.005, &black);
            let mut p = vec![v3(x + 0.034, y - 0.018, z + 0.024), v3(x + 0.036, (y - 0.12).max(0.012), z + 0.03)];
            p.extend_from_slice(to);
            self.k.cord(&p, 0.0032, &black);
        }
    }

    /// A blanket thrown over something: it lies along z from z0 to z1 across the bar at `y`, `w` wide, hanging front
    /// (+x) and back.
    pub(super) fn throw(&mut self, at: Vec3, yaw: f32, over: f32, w: f32, front: f32, back: f32, m: &Mat) {
        let seed = self.wob();
        self.stand_at(at, yaw, |f| {
            let r = over * 0.5;
            let us: Vec<f32> = vec![-back, -back * 0.5, 0.0, 0.25, 0.5, 0.75, 1.0].into_iter().map(|u: f32| if u < 0.0 { u } else { u * PI * r }).chain([PI * r + front * 0.5, PI * r + front]).collect();
            let vs: Vec<f32> = (0..=8).map(|i| i as f32 / 8.0 - 0.5).collect();
            let p = |u: f32, v: f32| {
                let (z, y) = if u <= 0.0 { (-r, u) } else if u < PI * r { (-(u / r).cos() * r, (u / r).sin() * r * 0.55) } else { (r, PI * r - u) };
                let hang = (-y).max(0.0);
                let wave = 0.012 * (hang / 0.15).min(1.0) * ripple(v * 14.0, 0.3, seed) + 0.004 * ripple(v * 9.0, u * 9.0, seed);
                v3(v * w * (1.0 - 0.1 * (hang / 0.4).min(1.0)), y + 0.008 + wave.abs() * 0.5, z + z.signum() * (0.008 + wave.max(-0.004)))
            };
            f.k.sheet(&us, &vs, false, m, 1.0, p, |u, v| [v * w, u]);
        });
    }
}

impl Kb {
    /// A stem: three sides are enough.
    fn pipe_thin(&mut self, p: &[Vec3], r: f32, m: &Mat) {
        self.tube(p, r, 3, m);
    }
}
