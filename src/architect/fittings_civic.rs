//! The things public buildings are full of: what every one of them shares (screens, desks, wheels, valves) and what
//! hangs on their walls. The rest is in fittings_public.rs (front of house, staff rooms, library, post, museum,
//! court), fittings_service.rs (police, prison, fire, medicine, school) and fittings_works.rs (water, sewage, power).
//! Same frame and conventions as furniture.rs: metres, x along the wall, y up, the back at -d/2, the front at +d/2.
//! `e < 5` is the time before the modern era: every piece knows what stood in its place then.

use super::furniture::*;
use super::kit::*;
use glam::{Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

pub(super) const SIDES: [f32; 2] = [-1.0, 1.0];
pub(super) const RED: [f32; 3] = [0.62, 0.07, 0.05];
pub(super) const BLUE: [f32; 3] = [0.1, 0.22, 0.45];
pub(super) const GREEN: [f32; 3] = [0.16, 0.36, 0.25];
pub(super) const YELLOW: [f32; 3] = [0.85, 0.62, 0.08];

pub(super) fn steel() -> Mat {
    bright([0.72, 0.74, 0.76], 0.34)
}
pub(super) fn brass() -> Mat {
    bright([0.8, 0.6, 0.3], 0.3)
}
pub(super) fn white() -> Mat {
    plain([0.88, 0.89, 0.9], 0.4)
}
pub(super) fn black() -> Mat {
    plain([0.07, 0.07, 0.08], 0.5)
}
pub(super) fn grey() -> Mat {
    plain([0.5, 0.53, 0.55], 0.5)
}
pub(super) fn paint(c: [f32; 3]) -> Mat {
    plain(c, 0.42)
}
pub(super) fn cement() -> Mat {
    Mat::new(M_CONCRETE, [0.6, 0.6, 0.58])
}
/// A ring of points round `c` in the plane of `a` and `b`.
pub(super) fn ring(c: Vec3, a: Vec3, b: Vec3, r: f32, n: usize) -> Vec<Vec3> {
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32 * TAU;
            c + (a * t.cos() + b * t.sin()) * r
        })
        .collect()
}

impl F {
    /// Build one of the civic pieces; false if there is no such thing.
    pub fn civic_fitting(&mut self, item: &str) -> bool {
        self.wall_fitting(item) || self.public_fitting(item) || self.service_fitting(item) || self.works_fitting(item)
    }

    fn wall_fitting(&mut self, item: &str) -> bool {
        match item {
            "notice_board" => self.notices(),
            "info_panel" => self.info_panel(),
            "wall_map" => self.wall_map(),
            "height_chart" => self.height_chart(),
            "framed_painting" => self.painting(),
            "coat_of_arms" => self.arms(),
            "whiteboard" => self.whiteboard(),
            "case_board" => self.case_board(),
            "wall_screens" => self.screen_wall(),
            "departures_screen" => {
                let (w, h) = (self.w * 0.5, self.h);
                self.screen(-w, 0.0, w, h, 0.0);
            }
            "alarm_panel" => self.alarm_panel(),
            "bed_head_panel" => self.bed_head(),
            "xray_viewer" => self.light_box(),
            "extinguisher" => self.extinguisher(),
            "basketball_hoop" => self.hoop(),
            "tool_board" => self.tool_board(),
            "pipe_wall" => self.pipes(),
            "flags" => self.flags(),
            "ceiling_panel" => {
                let (w, d, h) = self.half();
                self.k.bx([-w, 0.0, -d], [w, h, d], &plain([0.7, 0.71, 0.72], 0.5));
                self.k.bx([-w + 0.02, -0.004, -d + 0.02], [w - 0.02, 0.0, d - 0.02], &plain([0.98, 0.98, 0.96], 0.4));
            }
            _ => return false,
        }
        true
    }

    // -------------------------------------------------------------- shared parts

    /// Half the width, half the depth, the height.
    pub(super) fn half(&self) -> (f32, f32, f32) {
        (self.w * 0.5, self.d * 0.5, self.h)
    }
    /// A piece of another kind and size, on its own.
    pub(super) fn part(&mut self, item: &str, w: f32, h: f32, d: f32) -> Kb {
        let old = (self.w, self.h, self.d);
        (self.w, self.h, self.d) = (w, h, d);
        let k = self.apart(|f| {
            if !f.civic_fitting(item) {
                f.fitting(item);
            }
        });
        (self.w, self.h, self.d) = old;
        k
    }
    pub(super) fn rod(&mut self, a: Vec3, b: Vec3, r: f32, m: &Mat) {
        self.k.tube(&[a, b], r, 8, m);
    }
    /// A turned shape whose axis runs from `a` towards `b`.
    pub(super) fn lying(&mut self, a: Vec3, b: Vec3, prof: &[(f32, f32)], n: usize, m: &Mat) {
        let k = self.apart(|f| f.k.turned(Vec3::ZERO, prof, n, [1.0; 2], m));
        self.k.place_q(&k, a, Quat::from_rotation_arc(Vec3::Y, (b - a).normalize_or(Vec3::Y)));
    }
    /// A plain drum between two points.
    pub(super) fn drum(&mut self, a: Vec3, b: Vec3, r: f32, n: usize, m: &Mat) {
        let l = (b - a).length();
        self.lying(a, b, &[(0.0, 0.0), (r, 0.0), (r, l), (0.0, l)], n, m);
    }
    /// A tyre and its hub on an axle along x.
    pub(super) fn wheel(&mut self, c: Vec3, r: f32, t: f32) {
        let x = Vec3::X;
        let tyre = [(0.0, 0.0), (r * 0.9, 0.0), (r, t * 0.15), (r, t * 0.85), (r * 0.9, t), (0.0, t)];
        self.lying(c - x * t * 0.5, c + x, &tyre, 16, &plain([0.05, 0.05, 0.055], 0.85));
        for s in SIDES {
            let o = c + x * s * (t * 0.5 + 0.012);
            self.lying(o, c, &[(0.0, 0.0), (r * 0.2, 0.0), (r * 0.24, 0.006), (r * 0.52, 0.002), (r * 0.6, 0.014)], 14, &steel());
        }
    }
    /// A lit display facing +z with something on it.
    pub(super) fn screen(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, z: f32) {
        let (w, h) = (x1 - x0, y1 - y0);
        if self.analog {
            return self.dials(x0, y0, x1, y1, z);
        }
        self.k.bx([x0, y0, z - 0.03], [x1, y1, z], &black());
        let b = 0.012f32.min(w * 0.04);
        let c = [[0.06, 0.14, 0.24], [0.07, 0.18, 0.18], [0.1, 0.11, 0.2], [0.82, 0.86, 0.9]][self.r.int(0, 3) as usize];
        self.k.bx([x0 + b, y0 + b, z], [x1 - b, y1 - b, z + 0.002], &plain(c, 0.25));
        let inks: [[f32; 3]; 3] = if c[0] > 0.5 { [[0.2, 0.25, 0.35], [0.15, 0.4, 0.6], [0.6, 0.62, 0.66]] } else { [[0.35, 0.75, 0.9], [0.9, 0.7, 0.25], [0.7, 0.85, 0.8]] };
        let line = |f: &mut F, a: [f32; 4], k: usize| f.k.bx([x0 + w * a[0], y0 + h * a[1], z + 0.002], [x0 + w * a[2], y0 + h * a[3], z + 0.003], &plain(inks[k], 0.3));
        line(self, [0.06, 0.84, 0.55, 0.91], 0);
        let bars = self.r.chance(0.5);
        for i in 0..if bars { 7 } else { 5 } {
            let (t, k) = (self.r.range([0.0, 1.0]), self.r.int(0, 2) as usize);
            if bars {
                let x = 0.08 + 0.125 * i as f32;
                line(self, [x, 0.12, x + 0.08, 0.22 + 0.45 * t], k);
            } else {
                let y = 0.12 + 0.13 * i as f32;
                line(self, [0.06, y, 0.3 + 0.55 * t, y + 0.045], k);
            }
        }
    }
    /// What stood there before screens: a board of flaps when it is wide, else a panel with dials and lamps.
    fn dials(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, z: f32) {
        let (w, h) = (x1 - x0, y1 - y0);
        if w > 1.0 {
            self.k.bx([x0, y0, z - 0.05], [x1, y1, z], &black());
            let ink = plain([0.9, 0.88, 0.8], 0.6);
            for i in 0..(h / 0.11) as i32 {
                let y = y1 - 0.09 - i as f32 * 0.11;
                for (a, b) in [(0.04, 0.16), (0.2, 0.62), (0.68, 0.78), (0.83, 0.95)] {
                    let b = a + (b - a) * self.r.range([0.6, 1.0]);
                    self.k.bx([x0 + w * a, y, z], [x0 + w * b, y + 0.04, z + 0.002], &ink);
                }
            }
            return;
        }
        self.k.bx([x0, y0, z - 0.03], [x1, y1, z], &plain([0.36, 0.42, 0.38], 0.5));
        let r = (h * 0.24).min(w * 0.2);
        let n = ((w / (r * 2.6)) as i32).clamp(1, 4);
        for i in 0..n {
            self.gauge(v3(x0 + w * (i as f32 + 0.5) / n as f32, y0 + h * 0.64, z), r);
        }
        for i in 0..n * 2 {
            let (x, y, q) = (x0 + w * (i as f32 + 0.5) / (n * 2) as f32, y0 + h * 0.2, r * 0.22);
            let c = [[0.9, 0.2, 0.12], [0.2, 0.75, 0.3], [0.95, 0.7, 0.2]][self.r.int(0, 2) as usize];
            self.lying(v3(x, y, z), v3(x, y, z + 1.0), &[(q, 0.0), (q, q * 0.6), (0.0, q)], 8, &plain(c, 0.3));
        }
    }
    /// A typewriter with a sheet in it, its keys towards +z.
    fn typewriter(&mut self, at: Vec3) {
        let k = self.apart(|f| {
            let m = plain([0.12, 0.14, 0.13], 0.4);
            f.k.soft([-0.19, 0.01, -0.16], [0.19, 0.12, 0.02], 0.02, &m);
            f.k.lath(v3(0.0, 0.04, 0.17), v3(0.0, 0.09, 0.0), Vec3::Y, 0.34, 0.03, &m);
            f.drum(v3(-0.23, 0.15, -0.09), v3(0.23, 0.15, -0.09), 0.025, 10, &black());
            f.k.lath(v3(0.0, 0.13, -0.12), v3(0.0, 0.32, -0.17), Vec3::Z, 0.21, 0.002, &white());
            for row in 0..4 {
                for i in 0..10 {
                    let (x, y, z) = (-0.14 + 0.03 * i as f32 + 0.005 * row as f32, 0.068 + 0.014 * row as f32, 0.15 - 0.034 * row as f32);
                    f.k.spun(v3(x, y, z), &[(0.0105, 0.004), (0.0105, 0.0085), (0.0, 0.0095)], 8, [1.0; 2], &plain([0.78, 0.75, 0.67], 0.5));
                }
            }
        });
        self.k.place(&k, at, 0.0);
    }
    /// A monitor on a foot, its screen towards +z.
    pub(super) fn screen_on(&mut self, at: Vec3, w: f32) {
        if self.analog {
            return self.typewriter(at + Vec3::Z * 0.1);
        }
        self.flat_screen(at - Vec3::Z * 0.02, 0.0, w);
    }
    /// The tools of the day on a desk: a screen and keys, or a telephone, a ledger and a lamp.
    pub(super) fn desk_top(&mut self, at: Vec3, turned: bool) {
        let e = self.e;
        let k = self.apart(|f| {
            if f.analog {
                f.typewriter(Vec3::ZERO);
                f.table_lamp(v3(-0.42, 0.0, -0.12));
                f.telephone(v3(0.41, 0.0, -0.03), -0.2);
                f.papers(v3(0.38, 0.0, 0.17), 0.15, 0.008);
                return;
            }
            if e >= 5 {
                f.screen_on(v3(0.0, 0.0, -0.14), 0.54);
                f.keyboard(v3(-0.04, 0.0, 0.15), -0.27);
                let x = if f.r.chance(0.5) { -0.4 } else { 0.42 };
                let yaw = f.r.range([-0.25, 0.25]);
                match f.r.int(0, 3) {
                    0 => f.papers(v3(x, 0.0, 0.06), yaw, 0.004),
                    1 => f.notebook(v3(x, 0.0, 0.08), yaw),
                    2 => f.mug(v3(x, 0.0, 0.0), yaw * 6.0),
                    _ => f.pens(v3(x, 0.0, -0.1)),
                }
                return;
            }
            let (iron, dark) = (f.c.iron, f.c.dark);
            f.k.bx([-0.19, 0.0, -0.05], [0.17, 0.004, 0.22], &dark);
            f.open_book(v3(-0.01, 0.004, 0.09), 0.04);
            f.papers(v3(-0.36, 0.0, 0.12), 0.2, 0.003);
            f.table_lamp(v3(-0.32, 0.0, -0.12));
            let phone: &[(f32, f32)] = &[(0.06, 0.0), (0.06, 0.02), (0.016, 0.03), (0.016, 0.24), (0.04, 0.27), (0.02, 0.29)];
            let ink: &[(f32, f32)] = &[(0.03, 0.0), (0.035, 0.04), (0.015, 0.05)];
            f.k.turned(v3(0.32, 0.0, -0.05), if e == 4 { phone } else { ink }, 10, [1.0; 2], &iron);
        });
        self.k.place(&k, at, if turned { PI } else { 0.0 });
    }
    /// An office chair, or a wooden one before the modern era.
    pub(super) fn seat(&mut self, at: Vec3, yaw: f32) {
        let c = self.chair(if self.e >= 5 { 9 } else { 0 });
        self.k.place(&c, at, yaw);
    }
    /// A plain stacking chair, or a wooden one before the modern era.
    pub(super) fn hall_seat(&mut self, at: Vec3, yaw: f32) {
        let c = self.chair(if self.e >= 5 { 8 } else { 0 });
        self.k.place(&c, at, yaw);
    }
    /// A round lab or workshop stool.
    pub(super) fn stool(&mut self, at: Vec3) {
        let (wd, m) = (self.c.wood, if self.e < 5 { self.c.dark } else { steel() });
        self.k.turned(at, &[(0.0, 0.6), (0.16, 0.6), (0.17, 0.62), (0.16, 0.64), (0.0, 0.645)], 14, [1.0; 2], &wd);
        for i in 0..4 {
            let (s, c) = (i as f32 * FRAC_PI_2 + 0.78).sin_cos();
            self.rod(at + v3(c * 0.2, 0.0, s * 0.2), at + v3(c * 0.11, 0.6, s * 0.11), 0.012, &m);
        }
        self.k.tube(&ring(at + Vec3::Y * 0.24, Vec3::X, Vec3::Z, 0.165, 12), 0.008, 4, &m);
    }
    /// A hand wheel facing +z on its spindle.
    pub(super) fn valve(&mut self, c: Vec3, r: f32) {
        let m = paint(RED);
        self.k.tube(&ring(c, Vec3::X, Vec3::Y, r, 12), r * 0.12, 5, &m);
        for a in [Vec3::X, Vec3::Y] {
            self.rod(c - a * r, c + a * r, r * 0.08, &m);
        }
        self.rod(c - Vec3::Z * r * 1.2, c, r * 0.12, &steel());
    }
    /// A round dial facing +z.
    pub(super) fn gauge(&mut self, c: Vec3, r: f32) {
        self.lying(c, c + Vec3::Z, &[(0.0, 0.0), (r, 0.0), (r, r * 0.4), (r * 0.9, r * 0.45)], 14, &black());
        self.lying(c + Vec3::Z * r * 0.3, c + Vec3::Z * 9.0, &[(r * 0.9, 0.0), (0.0, 0.001)], 14, &white());
        self.k.lath(c + v3(r * 0.2, -r * 0.2, r * 0.32), c + v3(-r * 0.5, r * 0.5, r * 0.32), Vec3::Z, r * 0.07, 0.002, &paint(RED));
    }
    /// A guard rail round a rectangle.
    pub(super) fn guard(&mut self, x: f32, z: f32, y: f32, m: &Mat) {
        let c = [v3(-x, y, -z), v3(x, y, -z), v3(x, y, z), v3(-x, y, z), v3(-x, y, -z)];
        for h in [0.55, 1.05] {
            self.k.tube(&c.map(|p| p + Vec3::Y * h), 0.021, 6, m);
        }
        for w in c.windows(2) {
            let n = ((w[1] - w[0]).length() / 1.4).ceil() as usize;
            for i in 0..n {
                let p = w[0].lerp(w[1], i as f32 / n as f32);
                self.rod(p, p + Vec3::Y * 1.05, 0.021, m);
            }
        }
    }
    /// Four stubby feet under a machine whose case starts a little off the floor.
    pub(super) fn feet(&mut self, top: f32) {
        let (w, d, _) = self.half();
        for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            self.k.turned(v3(x * (w - 0.08), 0.0, z * (d - 0.12)), &[(0.0, 0.0), (0.035, 0.0), (0.03, top)], 8, [1.0; 2], &black());
        }
    }
    /// Parcels: brown boxes with tape.
    pub(super) fn parcel(&mut self, a: [f32; 3], b: [f32; 3]) {
        let c = shade([0.68, 0.52, 0.35], self.r.range([0.8, 1.12]));
        self.k.bx(a, b, &plain(c, 0.85));
        let m = (a[0] + b[0]) * 0.5;
        self.k.bx([m - 0.025, a[1], a[2] - 0.001], [m + 0.025, b[1] + 0.001, b[2] + 0.001], &plain([0.78, 0.66, 0.46], 0.4));
    }

    // -------------------------------------------------------------- on walls

    fn notices(&mut self) {
        let (w, _, h) = self.half();
        let wd = self.c.wood;
        self.k.bx([-w, 0.0, -0.02], [w, h, 0.0], &wd);
        let felt = [[0.62, 0.46, 0.3], [0.2, 0.32, 0.42], [0.24, 0.36, 0.28]][self.r.int(0, 2) as usize];
        self.k.bx([-w + 0.03, 0.03, 0.0], [w - 0.03, h - 0.03, 0.004], &plain(felt, 1.0));
        let ink = plain([0.2, 0.2, 0.25], 0.9);
        let mut x = -w + 0.08;
        while x < w - 0.25 {
            let pw = self.r.range([0.15, 0.26]);
            let mut y = h - 0.07;
            while y > 0.25 {
                let ph = self.r.range([0.2, 0.34]).min(y - 0.06);
                if self.r.chance(0.85) {
                    let c = [[0.95, 0.94, 0.9], [0.95, 0.94, 0.9], [0.95, 0.85, 0.45], [0.7, 0.85, 0.9], [0.9, 0.6, 0.5]][if self.e < 5 { 0 } else { self.r.int(0, 4) as usize }];
                    self.k.bx([x, y - ph, 0.004], [x + pw, y, 0.0065], &plain(c, 0.9));
                    self.k.bx([x + 0.02, y - 0.05, 0.0065], [x + pw - 0.03, y - 0.025, 0.0075], &ink);
                    for i in 1..(ph / 0.035) as i32 - 1 {
                        let l = self.r.range([0.5, 0.9]);
                        let q = y - 0.05 - i as f32 * 0.03;
                        self.k.bx([x + 0.02, q, 0.0065], [x + pw * l, q + 0.008, 0.0072], &ink);
                    }
                    let m = x + pw * 0.5;
                    self.k.bx([m - 0.008, y - 0.018, 0.006], [m + 0.008, y - 0.003, 0.014], &paint(RED));
                }
                y -= ph + 0.03;
            }
            x += pw + 0.03;
        }
    }

    fn info_panel(&mut self) {
        let (w, _, h) = self.half();
        let c = [[0.1, 0.25, 0.42], [0.5, 0.16, 0.13], [0.15, 0.36, 0.32], [0.25, 0.25, 0.28]][self.r.int(0, 3) as usize];
        let back = if self.e < 5 { self.c.wood } else { white() };
        self.k.bx([-w, 0.0, -0.015], [w, h, 0.005], &back);
        self.k.bx([-w + 0.02, 0.02, 0.005], [w - 0.02, h - 0.02, 0.007], &plain([0.93, 0.92, 0.88], 0.6));
        self.k.bx([-w + 0.02, h * 0.84, 0.007], [w - 0.02, h - 0.02, 0.009], &paint(c));
        self.k.bx([-w + 0.08, h * 0.89, 0.009], [w * 0.4, h * 0.93, 0.01], &white());
        self.k.bx([-w + 0.08, h * 0.45, 0.007], [w - 0.08, h * 0.8, 0.009], &paint(shade(c, 1.7)));
        for i in 0..9 {
            let l = self.r.range([0.6, 1.0]);
            let y = h * (0.4 - 0.038 * i as f32);
            self.k.bx([-w + 0.08, y, 0.007], [-w + 0.08 + (self.w - 0.16) * l, y + 0.012, 0.008], &plain([0.2, 0.2, 0.22], 0.9));
        }
    }

    fn wall_map(&mut self) {
        let (w, _, h) = self.half();
        let old = self.e < 5;
        let wd = self.c.wood;
        self.k.bx([-w, 0.0, -0.015], [w, h, 0.0], &wd);
        self.k.bx([-w + 0.03, 0.03, 0.0], [w - 0.03, h - 0.03, 0.003], &plain(if old { [0.84, 0.78, 0.62] } else { [0.9, 0.89, 0.85] }, 0.85));
        // blocks, main roads, a river and pins
        for _ in 0..40 {
            let (x, y) = (self.r.range([-w + 0.1, w - 0.15]), self.r.range([0.08, h - 0.14]));
            self.k.bx([x, y, 0.003], [x + 0.05, y + 0.035, 0.0042], &plain([0.72, 0.68, 0.62], 0.9));
        }
        let (rv, rd) = (plain([0.45, 0.65, 0.78], 0.8), plain(if old { [0.4, 0.25, 0.15] } else { [0.95, 0.75, 0.3] }, 0.8));
        let mut p = v3(-w + 0.04, h * 0.3, 0.004);
        for i in 1..9 {
            let y = (h * (0.3 + 0.05 * i as f32) + self.r.range([-0.1, 0.1])).clamp(0.1, h - 0.1);
            let q = v3(-w + 0.04 + (self.w - 0.08) * i as f32 / 8.0, y, 0.004);
            self.k.lath(p, q, Vec3::Z, 0.05, 0.002, &rv);
            p = q;
        }
        for i in 0..5 {
            let t = self.r.range([-0.2, 0.2]);
            let (x, y) = (-w + self.w * (0.15 + 0.17 * i as f32), h * (0.15 + 0.17 * i as f32));
            self.k.lath(v3((x + t).clamp(-w + 0.05, w - 0.05), 0.05, 0.005), v3(x, h - 0.05, 0.005), Vec3::Z, 0.014, 0.002, &rd);
            self.k.lath(v3(-w + 0.05, y, 0.0055), v3(w - 0.05, (y + t).clamp(0.05, h - 0.05), 0.0055), Vec3::Z, 0.014, 0.002, &rd);
        }
        for i in 0..6 {
            let p = v3(self.r.range([-w + 0.15, w - 0.15]), self.r.range([0.15, h - 0.15]), 0.02);
            self.k.turned(p, &[(0.0, -0.012), (0.012, 0.0), (0.0, 0.012)], 6, [1.0; 2], &paint([RED, BLUE, YELLOW][i % 3]));
        }
    }

    fn height_chart(&mut self) {
        let (w, _, h) = self.half();
        self.k.bx([-w, 0.0, -0.005], [w, h, 0.0], &white());
        for i in 0..=(h / 0.05) as i32 {
            let (y, big) = (i as f32 * 0.05, i % 4 == 0);
            self.k.bx([-w, y, 0.0], [if big { w } else { -w * 0.6 }, y + if big { 0.008 } else { 0.004 }, 0.002], &black());
        }
    }

    fn painting(&mut self) {
        let (w, _, h) = self.half();
        let dark = self.c.dark;
        let gold = if self.e < 5 || self.r.chance(0.5) { brass() } else { dark };
        self.k.bx([-w, 0.0, -0.03], [w, h, -0.005], &dark);
        for (a, b, c, d) in [(-w, w, 0.0, 0.09), (-w, w, h - 0.09, h), (-w, -w + 0.09, 0.09, h - 0.09), (w - 0.09, w, 0.09, h - 0.09)] {
            self.k.soft([a, c, -0.01], [b, d, 0.035], 0.018, &gold);
        }
        let (x0, x1, y0, y1) = (-w + 0.09, w - 0.09, 0.09, h - 0.09);
        match self.r.int(0, 2) {
            0 => {
                // a landscape: sky, hills, water
                let hor = y0 + (y1 - y0) * self.r.range([0.35, 0.55]);
                self.k.bx([x0, hor, -0.005], [x1, y1, 0.0], &plain([0.62, 0.7, 0.74], 0.6));
                for i in 0..6 {
                    let x = x0 + (x1 - x0) * (i as f32 + 0.5) / 6.0;
                    let (rw, rh) = (self.r.range([0.12, 0.26]), self.r.range([0.06, 0.22]));
                    let m = plain(shade([0.32, 0.4, 0.34], 0.6 + 0.12 * i as f32), 0.6);
                    let q = (x - x0).min(x1 - x).min(rw);
                    self.k.turned(v3(x, hor - 0.02, 0.001), &[(q, 0.0), (q * 0.8, rh * 0.55), (q * 0.4, rh * 0.9), (0.0, rh)], 10, [1.0, 0.01], &m);
                }
                self.k.bx([x0, y0, -0.005], [x1, hor, 0.003], &plain([0.3, 0.36, 0.2], 0.6));
                self.k.bx([x0 + 0.2, y0 + 0.05, 0.003], [x1 - 0.1, y0 + 0.14, 0.004], &plain([0.55, 0.65, 0.7], 0.5));
            }
            1 => {
                self.k.bx([x0, y0, -0.005], [x1, y1, 0.0], &plain([0.16, 0.12, 0.09], 0.5));
                let c = y0 + (y1 - y0) * 0.62;
                let coat = [[0.4, 0.08, 0.08], [0.1, 0.12, 0.2], [0.2, 0.25, 0.15]][self.r.int(0, 2) as usize];
                self.k.turned(v3(0.0, y0, 0.0), &[(0.3, 0.0), (0.27, (c - y0) * 0.6), (0.08, c - y0 - 0.13), (0.0, c - y0 - 0.1)], 14, [1.0, 0.03], &plain(coat, 0.6));
                self.k.turned(v3(0.0, c - 0.14, 0.004), &[(0.0, 0.0), (0.09, 0.09), (0.105, 0.2), (0.07, 0.3), (0.0, 0.33)], 12, [1.0, 0.08], &plain([0.78, 0.58, 0.45], 0.6));
                self.k.turned(v3(0.0, c + 0.06, 0.006), &[(0.115, 0.0), (0.12, 0.06), (0.08, 0.14), (0.0, 0.16)], 12, [1.0, 0.08], &plain([0.2, 0.13, 0.08], 0.7));
            }
            _ => {
                self.k.bx([x0, y0, -0.005], [x1, y1, 0.0], &plain([0.86, 0.82, 0.74], 0.7));
                for i in 0..9 {
                    let c = [[0.7, 0.16, 0.1], [0.12, 0.25, 0.5], [0.88, 0.65, 0.15], [0.1, 0.1, 0.12], [0.35, 0.5, 0.4]][self.r.int(0, 4) as usize];
                    let (x, y) = (self.r.range([x0, x1 - 0.2]), self.r.range([y0, y1 - 0.2]));
                    let (rw, rh) = (self.r.range([0.08, 0.5]), self.r.range([0.06, 0.5]));
                    self.k.bx([x, y, 0.0], [(x + rw).min(x1), (y + rh).min(y1), 0.001 + 0.0005 * i as f32], &plain(c, 0.7));
                }
            }
        }
        // the label
        self.k.bx([w + 0.08, 0.05, -0.035], [w + 0.26, 0.17, -0.03], &white());
    }

    fn arms(&mut self) {
        let (w, _, h) = self.half();
        let metal = self.c.metal;
        let c = [RED, BLUE, GREEN][self.r.int(0, 2) as usize];
        // a wreath round a shield with a chief and a bend
        for i in 0..26 {
            let (s, co) = (i as f32 / 26.0 * TAU).sin_cos();
            let p = v3(co * w * 0.9, h * 0.5 + s * h * 0.46, 0.0);
            self.k.lath(p, p + v3(-s * 0.13, co * 0.13, 0.03), Vec3::Z, 0.055, 0.012, &metal);
        }
        for (j, m) in [metal, paint(c)].iter().enumerate() {
            let (g, z) = (0.03 * j as f32, 0.02 + 0.02 * j as f32);
            let (hw, mid) = (w * 0.56 - g, h * 0.45);
            self.k.bx([-hw, mid, -0.04], [hw, h * 0.82 - g, z], m);
            for i in 0..10 {
                let (t0, t1) = (i as f32 / 10.0, (i + 1) as f32 / 10.0);
                let hh = hw * (1.0 - t0 * t0).sqrt();
                let l = h * 0.3 - g;
                self.k.bx([-hh, mid - l * t1, -0.04], [hh, mid - l * t0, z], m);
            }
        }
        self.k.bx([-w * 0.5, h * 0.64, 0.0], [w * 0.5, h * 0.74, 0.05], &metal);
        self.k.lath(v3(-w * 0.36, h * 0.58, 0.04), v3(w * 0.22, h * 0.28, 0.04), Vec3::Z, 0.1, 0.02, &white());
    }

    fn pin_board(&mut self, face: &Mat) {
        let (w, _, h) = self.half();
        let m = if self.e < 5 { self.c.wood } else { steel() };
        self.k.bx([-w, 0.0, -0.02], [w, h, 0.0], &m);
        self.k.bx([-w + 0.02, 0.02, 0.0], [w - 0.02, h - 0.02, 0.004], face);
        self.k.bx([-w * 0.8, -0.01, 0.0], [w * 0.8, 0.005, 0.07], &m);
    }

    fn whiteboard(&mut self) {
        let (w, _, h) = self.half();
        self.pin_board(&plain([0.95, 0.95, 0.95], 0.25));
        let ink = [plain([0.1, 0.2, 0.55], 0.9), plain([0.6, 0.1, 0.1], 0.9), black()];
        for i in 0..7 {
            let l = self.r.range([0.2, 0.5]) * self.w;
            let y = h * (0.84 - 0.1 * i as f32);
            self.k.bx([-w + 0.1, y, 0.004], [-w + 0.1 + l, y + 0.018, 0.0055], &ink[i % 3]);
        }
        for (i, m) in ink.iter().enumerate() {
            let q = i as f32;
            self.k.tube(&[v3(w * 0.3, h * 0.3, 0.006), v3(w * (0.4 + 0.2 * q), h * (0.75 - 0.1 * q), 0.006)], 0.004, 3, m);
            self.k.bx([-0.3 + 0.16 * q, 0.005, 0.02], [-0.18 + 0.16 * q, 0.022, 0.04], m);
        }
    }

    /// Photographs, notes and the string between them.
    fn case_board(&mut self) {
        let (w, _, h) = self.half();
        self.pin_board(&plain([0.6, 0.46, 0.32], 1.0));
        let mut pins = vec![];
        for i in 0..12 {
            let x = -w + 0.2 + (self.w - 0.4) * (i % 6) as f32 / 5.0 + self.r.range([-0.06, 0.06]);
            let y = h * if i < 6 { 0.68 } else { 0.28 } + self.r.range([-0.07, 0.07]);
            let photo = self.r.chance(0.55);
            let (pw, ph) = if photo { (0.075, 0.095) } else { (0.1, 0.07) };
            self.k.bx([x - pw, y - ph, 0.004], [x + pw, y + ph, 0.007], &plain(if photo { [0.95, 0.95, 0.93] } else { [0.95, 0.88, 0.5] }, 0.7));
            if photo {
                self.k.bx([x - pw + 0.01, y - ph + 0.03, 0.007], [x + pw - 0.01, y + ph - 0.01, 0.008], &plain([0.3, 0.28, 0.26], 0.3));
                self.k.turned(v3(x, y - 0.03, 0.008), &[(0.0, 0.0), (0.028, 0.03), (0.026, 0.07), (0.0, 0.09)], 9, [1.0, 0.08], &plain([0.72, 0.56, 0.45], 0.5));
            } else {
                for q in 0..3 {
                    self.k.bx([x - pw + 0.015, y + 0.03 - 0.03 * q as f32, 0.007], [x + pw * 0.7, y + 0.036 - 0.03 * q as f32, 0.0078], &black());
                }
            }
            pins.push(v3(x, y + ph - 0.01, 0.014));
        }
        for i in 0..8 {
            let (a, b) = (pins[self.r.int(0, 11) as usize], pins[(i * 5 + 3) % 12]);
            if a.distance(b) > 0.1 {
                self.k.tube(&[a, b], 0.004, 4, &paint([0.8, 0.05, 0.05]));
            }
        }
    }

    fn screen_wall(&mut self) {
        let (w, _, h) = self.half();
        let n = self.w.round().max(1.0) as usize;
        let q = self.w / n as f32;
        for i in 0..n * 2 {
            let (x, y) = (-w + q * (i % n) as f32, h * 0.5 * (i / n) as f32);
            self.screen(x + 0.005, y + 0.005, x + q - 0.005, y + h * 0.5 - 0.005, 0.03);
        }
        self.k.bx([-w + 0.1, 0.1, -0.05], [w - 0.1, h - 0.1, 0.0], &black());
    }

    fn alarm_panel(&mut self) {
        let (w, _, h) = self.half();
        self.k.soft([-w, 0.0, -0.05], [w, h, 0.05], 0.01, &paint(if self.e < 5 { [0.3, 0.2, 0.13] } else { RED }));
        for i in 0..12 {
            let (x, y) = (-w * 0.7 + (i % 4) as f32 * w * 0.45, h * (0.8 - 0.13 * (i / 4) as f32));
            let c = if self.r.chance(0.2) { [1.0, 0.75, 0.2] } else { [0.2, 0.75, 0.3] };
            self.k.bx([x - 0.02, y - 0.02, 0.05], [x + 0.02, y + 0.02, 0.058], &plain(c, 0.3));
        }
        self.k.bx([-w * 0.8, h * 0.1, 0.05], [w * 0.8, h * 0.4, 0.054], &white());
        let c = v3(0.0, h + 0.14, -0.05);
        self.lying(c, c + Vec3::Z, &[(0.0, 0.0), (0.1, 0.01), (0.08, 0.05), (0.0, 0.08)], 14, &brass());
    }

    fn bed_head(&mut self) {
        let (w, _, h) = self.half();
        self.k.soft([-w, h * 0.2, -0.04], [w, h * 0.8, 0.02], 0.012, &white());
        self.k.bx([-w + 0.02, h * 0.8, -0.04], [w - 0.02, h, 0.03], &plain([1.0, 0.97, 0.9], 0.6));
        for (i, c) in [[0.9, 0.9, 0.92], [0.85, 0.75, 0.2], [0.15, 0.3, 0.6], [0.1, 0.1, 0.1]].iter().enumerate() {
            let p = v3(-w * 0.8 + i as f32 * 0.14, h * 0.5, 0.02);
            self.drum(p, p + Vec3::Z * 0.03, 0.03, 10, &plain(*c, 0.4));
            let x = w * 0.1 + i as f32 * 0.16;
            self.k.bx([x, h * 0.35, 0.02], [x + 0.09, h * 0.62, 0.026], &plain([0.8, 0.8, 0.8], 0.5));
        }
    }

    /// A lit box with a chest film on it.
    fn light_box(&mut self) {
        let (w, _, h) = self.half();
        self.k.bx([-w, 0.0, -0.04], [w, h, 0.03], &grey());
        self.k.bx([-w + 0.02, 0.03, 0.03], [w - 0.02, h - 0.03, 0.033], &plain([0.93, 0.97, 1.0], 0.3));
        self.k.bx([-w + 0.05, 0.04, 0.033], [-0.02, h - 0.04, 0.035], &plain([0.08, 0.1, 0.13], 0.3));
        let c = (-w + 0.03) * 0.5;
        let bone = plain([0.6, 0.66, 0.7], 0.4);
        self.k.bx([c - 0.012, 0.07, 0.035], [c + 0.012, h - 0.07, 0.036], &bone);
        for i in 0..6 {
            let y = h * (0.25 + 0.1 * i as f32);
            for s in SIDES {
                self.k.tube(&[v3(c, y + 0.02, 0.036), v3(c + s * 0.07, y + 0.025, 0.036), v3(c + s * 0.12, y - 0.015, 0.036)], 0.004, 3, &bone);
            }
        }
    }

    fn extinguisher(&mut self) {
        let (h, r) = (self.h, 0.085);
        if self.e < 5 {
            // a red sand bucket on a hook
            self.k.turned(v3(0.0, h * 0.2, 0.03), &[(0.0, 0.0), (0.1, 0.0), (0.135, 0.28), (0.12, 0.28), (0.09, 0.2), (0.0, 0.2)], 14, [1.0; 2], &paint(RED));
            let iron = self.c.iron;
            self.k.tube(&[v3(-0.13, h * 0.2 + 0.27, 0.03), v3(0.0, h * 0.9, 0.0), v3(0.13, h * 0.2 + 0.27, 0.03)], 0.006, 5, &iron);
            return;
        }
        self.k.turned(Vec3::ZERO, &[(0.0, 0.0), (r, 0.01), (r, h * 0.72), (r * 0.5, h * 0.84), (0.02, h * 0.86), (0.02, h * 0.92)], 14, [1.0; 2], &paint(RED));
        self.k.bx([-0.015, h * 0.9, -0.02], [0.015, h * 0.97, 0.1], &black());
        self.k.tube(&[v3(0.02, h * 0.9, 0.02), v3(0.12, h * 0.75, 0.04), v3(0.1, h * 0.25, 0.06)], 0.012, 6, &black());
        self.k.bx([-0.05, h * 0.3, 0.05], [0.05, h * 0.55, 0.087], &white());
        self.k.bx([-0.12, h + 0.15, -0.1], [0.12, h + 0.42, -0.092], &paint(RED));
        self.k.bx([-0.03, h + 0.2, -0.092], [0.03, h + 0.36, -0.09], &white());
    }

    fn hoop(&mut self) {
        let (w, d, h) = self.half();
        self.k.bx([-w, 0.0, -0.02], [w, h, 0.02], &if self.e < 5 { self.c.pale } else { white() });
        let lines = [(-0.3, 0.3, 0.16, 0.2), (-0.3, 0.3, 0.56, 0.6), (-0.3, -0.26, 0.2, 0.56), (0.26, 0.3, 0.2, 0.56), (-w, w, 0.0, 0.05), (-w, w, h - 0.05, h), (-w, -w + 0.05, 0.05, h - 0.05), (w - 0.05, w, 0.05, h - 0.05)];
        for (a, b, c, e) in lines {
            self.k.bx([a, c, 0.02], [b, e, 0.024], &black());
        }
        for s in SIDES {
            self.rod(v3(s * w * 0.6, h * 0.8, -0.02), v3(s * w * 0.6, h * 1.2, -d), 0.025, &grey());
            self.rod(v3(s * w * 0.6, h * 0.1, -0.02), v3(s * w * 0.6, h * 0.1, -d), 0.025, &grey());
        }
        let c = v3(0.0, 0.12, 0.3);
        self.k.tube(&ring(c, Vec3::X, Vec3::Z, 0.225, 18), 0.012, 6, &paint([0.9, 0.35, 0.08]));
        let p = |a: f32, r: f32, y: f32| c + v3(a.cos() * r, y, a.sin() * r);
        for i in 0..12 {
            let a = i as f32 / 12.0 * TAU;
            for t in [-0.4f32, 0.4] {
                self.k.tube(&[p(a, 0.22, 0.0), p(a + t, 0.17, -0.2), p(a, 0.13, -0.42)], 0.004, 3, &white());
            }
        }
    }

    fn tool_board(&mut self) {
        let (w, _, h) = self.half();
        let (wd, iron) = (self.c.wood, self.c.iron);
        self.k.bx([-w, 0.0, -0.04], [w, h, -0.02], &if self.e < 5 { wd } else { paint([0.3, 0.42, 0.5]) });
        let grip = paint([RED, YELLOW, GREEN][self.r.int(0, 2) as usize]);
        for i in 0..11 {
            let x = -w + 0.1 + (self.w - 0.2) * i as f32 / 10.0;
            let l = self.r.range([0.2, 0.42]);
            match i % 4 {
                0 => {
                    self.k.bx([x - 0.012, h * 0.88 - l, -0.02], [x + 0.012, h * 0.88, -0.01], &steel());
                    for y in [h * 0.88, h * 0.88 - l] {
                        self.k.turned(v3(x, y, -0.015), &[(0.0, -0.03), (0.032, 0.0), (0.0, 0.03)], 8, [1.0, 0.3], &steel());
                    }
                }
                1 => {
                    self.k.bx([x - 0.014, h * 0.85 - l, -0.02], [x + 0.014, h * 0.85, 0.0], &wd);
                    self.k.soft([x - 0.07, h * 0.85, -0.025], [x + 0.06, h * 0.85 + 0.05, 0.01], 0.01, &iron);
                }
                2 => {
                    self.k.turned(v3(x, h * 0.6, 0.0), &[(0.0, 0.0), (0.018, 0.01), (0.014, 0.11), (0.0, 0.12)], 7, [1.0; 2], &grip);
                    self.rod(v3(x, h * 0.6 - 0.18, 0.0), v3(x, h * 0.6, 0.0), 0.005, &steel());
                }
                _ => {
                    self.k.lath(v3(x - 0.07, h * 0.2, -0.01), v3(x + 0.03, h * 0.62, -0.01), Vec3::Z, 0.1, 0.004, &steel());
                    self.k.soft([x - 0.01, h * 0.62, -0.02], [x + 0.09, h * 0.76, 0.01], 0.013, &wd);
                }
            }
        }
    }

    fn pipes(&mut self) {
        let (w, d, h) = self.half();
        let cols = [paint(GREEN), paint(BLUE), grey(), paint(YELLOW)];
        for (i, y) in [h * 0.12, h * 0.42, h * 0.68, h * 0.9].into_iter().enumerate() {
            let r = [0.11, 0.075, 0.05, 0.03][i];
            let z = -d + 0.03 + r;
            self.k.tube(&[v3(-w, y, z), v3(w, y, z)], r, 12, &cols[i]);
            for x in [-w * 0.6, w * 0.5] {
                self.drum(v3(x - 0.03, y, z), v3(x + 0.03, y, z), r * 1.45, 12, &cols[i]);
                self.k.bx([x + 0.15, y - r - 0.02, -d], [x + 0.19, y + r + 0.02, -d + 0.04], &steel());
            }
        }
        self.valve(v3(0.0, h * 0.42, d + 0.03), 0.13);
        self.valve(v3(-w * 0.3, h * 0.12, d + 0.08), 0.17);
        self.k.tube(&[v3(w * 0.75, h * 0.12, -d + 0.14), v3(w * 0.75, h * 0.68, -d + 0.08)], 0.04, 8, &cols[0]);
        self.gauge(v3(w * 0.3, h * 0.68 + 0.14, 0.0), 0.06);
        self.k.tube(&[v3(w * 0.3, h * 0.68, -d + 0.08), v3(w * 0.3, h * 0.68 + 0.14, -d + 0.08), v3(w * 0.3, h * 0.68 + 0.14, 0.0)], 0.01, 5, &steel());
    }

    fn flags(&mut self) {
        let (w, _, h) = self.half();
        let wd = self.c.wood;
        for (i, x) in [-w * 0.45, w * 0.45].into_iter().enumerate() {
            self.k.turned(v3(x, 0.0, 0.0), &[(0.0, 0.0), (0.16, 0.01), (0.14, 0.04), (0.03, 0.07), (0.02, 0.12)], 14, [1.0; 2], &brass());
            self.rod(v3(x, 0.0, 0.0), v3(x, h - 0.1, 0.0), 0.014, &wd);
            self.k.turned(v3(x, h - 0.12, 0.0), &[(0.014, 0.0), (0.03, 0.03), (0.0, 0.12)], 8, [1.0; 2], &brass());
            let c = [[RED, [0.9, 0.9, 0.88]], [BLUE, [0.85, 0.65, 0.2]]][i];
            self.k.drape(x + 0.01, x + 0.3, 0.02, h - 0.15, h * 0.42, 0.09, &plain(c[0], 0.9));
            self.k.drape(x + 0.05, x + 0.22, 0.05, h - 0.3, h * 0.55, 0.07, &plain(c[1], 0.9));
        }
    }
}
