//! The machinery of water works, sewage works and power stations, and the plant rooms of everything else.
//! Shared parts are in fittings_civic.rs; the frame and conventions are those of furniture.rs.

use super::fittings_civic::*;
use super::furniture::*;
use super::kit::*;
use glam::Vec3;
use std::f32::consts::FRAC_PI_2;

impl F {
    pub(super) fn works_fitting(&mut self, item: &str) -> bool {
        match item {
            "pump_set" => self.pump(),
            "beam_engine" => self.beam_engine(),
            "water_tank_open" => self.open_tank(),
            "pressure_filter" => self.filter_vessel(),
            "chemical_tank" => self.chemical_tank(),
            "dosing_skid" => self.dosing(),
            "uv_reactor" => self.uv(),
            "control_panel" => self.control_panel(),
            "switchgear" => self.switchgear(),
            "battery_rack" => self.batteries(),
            "transformer" => self.transformer(),
            "diesel_generator" => self.generator(),
            "turbine_set" => self.turbine(),
            "boiler" => self.boiler(),
            "bar_screen" => self.bar_screen(),
            "sludge_press" => self.sludge_press(),
            "air_blower" => self.blower(),
            _ => return false,
        }
        true
    }

    /// An electric motor lying along z; `at` is the middle of its feet.
    fn motor(&mut self, at: Vec3, r: f32, l: f32, m: &Mat) {
        let c = at + Vec3::Y * (r + 0.08);
        let z = Vec3::Z;
        self.lying(c - z * l * 0.5, c + z, &[(0.0, 0.0), (r * 0.8, 0.0), (r * 0.95, l * 0.08), (r * 0.95, l * 0.92), (r * 0.8, l), (0.0, l)], 20, m);
        for n in &ring(Vec3::ZERO, Vec3::X, Vec3::Y, 1.0, 18)[1..] {
            let p = c + *n * r;
            self.k.lath(p - z * l * 0.38, p + z * l * 0.38, *n, 0.012, r * 0.16, m);
        }
        for s in SIDES {
            let x = at.x + s * r * 0.65;
            self.k.bx([x - r * 0.25, at.y, at.z - l * 0.35], [x + r * 0.25, at.y + 0.1 + r * 0.3, at.z + l * 0.35], m);
        }
        self.k.soft([at.x - r * 0.4, c.y + r * 0.85, at.z - l * 0.15], [at.x + r * 0.4, c.y + r * 1.4, at.z + l * 0.2], 0.02, m);
        self.lying(c - z * (l * 0.5 + r * 0.3), c, &[(0.0, 0.0), (r * 0.9, 0.02), (r * 0.98, r * 0.3)], 18, &black());
    }

    fn pump(&mut self) {
        let (w, d, h) = self.half();
        let c = paint([[0.12, 0.32, 0.52], [0.15, 0.38, 0.28], [0.25, 0.42, 0.55]][self.r.int(0, 2) as usize]);
        self.k.bx([-w + 0.1, 0.0, -d], [w - 0.1, 0.22, d], &cement());
        self.k.bx([-w + 0.2, 0.22, -d + 0.1], [w - 0.2, 0.3, d - 0.1], &c);
        let r = h * 0.2;
        self.motor(v3(0.0, 0.3, -d + 0.95), r, 1.3, &c);
        let y = 0.38 + r;
        self.k.tube(&[v3(0.0, y, -d + 1.6), v3(0.0, y, 0.6)], 0.045, 10, &steel());
        self.k.bx([-0.18, y - 0.18, 0.12], [0.18, y + 0.18, 0.42], &paint(YELLOW));
        // the volute, suction and delivery pipes with their flanges
        let v = v3(0.0, y, 0.75);
        self.lying(v - Vec3::Z * 0.16, v + Vec3::Z, &[(0.0, 0.0), (r * 0.9, 0.0), (r * 1.25, 0.08), (r * 1.25, 0.24), (r * 0.9, 0.32), (0.0, 0.32)], 22, &c);
        self.k.bx([-0.25, 0.3, 0.6], [0.25, y, 0.9], &c);
        self.k.tube(&[v, v3(0.0, y, d + 0.1)], r * 0.6, 14, &c);
        let x = r * 0.9;
        self.k.tube(&[v3(x, y, 0.75), v3(x, h + 0.9, 0.75)], r * 0.48, 14, &c);
        self.drum(v3(0.0, y, d - 0.25), v3(0.0, y, d - 0.17), r * 0.85, 16, &c);
        for q in [h * 0.85, h + 0.25] {
            self.drum(v3(x, q, 0.75), v3(x, q + 0.08, 0.75), r * 0.72, 16, &c);
        }
        self.valve(v3(x, h + 0.05, 0.75 + r * 0.95), 0.2);
        self.gauge(v3(-0.2, y + r * 1.4, 0.8), 0.07);
        self.rod(v3(-0.2, y + r * 0.8, 0.77), v3(-0.2, y + r * 1.4, 0.79), 0.01, &steel());
    }

    /// The great engine of a Victorian works: cylinder at one end, flywheel at the other.
    fn beam_engine(&mut self) {
        let (w, d, h) = self.half();
        let (green, iron) = (paint([0.1, 0.24, 0.17]), self.c.iron);
        self.k.bx([-w, 0.0, -d], [w, 0.35, d], &Mat::new(M_BRICK, [0.55, 0.3, 0.22]));
        for q in 0..4 {
            let p = v3(SIDES[q % 2] * w * 0.5, 0.35, SIDES[q / 2] * 0.5);
            self.k.turned(p, &[(0.17, 0.0), (0.17, 0.12), (0.12, 0.18), (0.1, h * 0.55), (0.16, h * 0.6), (0.17, h * 0.63)], 16, [1.0; 2], &green);
        }
        let deck = 0.35 + h * 0.7;
        self.k.bx([-w * 0.62, 0.35 + h * 0.63, -0.7], [w * 0.62, deck, 0.7], &green);
        let y = 0.35 + h * 0.8;
        for s in SIDES {
            for z in [-0.3, 0.3] {
                self.k.lath(v3(s * w * 0.35, deck, z), v3(s * w * 0.35, y, 0.0), Vec3::X, 0.12, 0.1, &green);
            }
        }
        self.rod(v3(-w * 0.45, y, 0.0), v3(w * 0.45, y, 0.0), 0.07, &steel());
        let reach = d * 0.8;
        let end = |s: f32| v3(0.0, y + s * 0.09 * reach, s * reach);
        for s in SIDES {
            self.k.lath(v3(0.0, y, 0.0), end(s), Vec3::X, 0.34, 0.16, &green);
            self.k.lath(v3(0.0, y + 0.24, 0.0), end(s), Vec3::X, 0.1, 0.08, &green);
        }
        self.k.turned(v3(0.0, 0.35, -reach), &[(0.0, 0.0), (0.52, 0.0), (0.52, 0.12), (0.42, 0.14), (0.42, 1.5), (0.52, 1.52), (0.52, 1.62), (0.12, 1.66), (0.1, 1.76)], 26, [1.0; 2], &brass());
        for q in [0.5, 0.85, 1.2] {
            self.k.turned(v3(0.0, 0.35 + q, -reach), &[(0.42, 0.0), (0.44, 0.02), (0.42, 0.04)], 26, [1.0; 2], &iron);
        }
        self.k.tube(&[v3(0.0, 2.0, -reach), end(-1.0)], 0.045, 10, &steel());
        let hub = v3(0.45, 1.65, d * 0.52);
        self.k.tube(&[end(1.0), hub + v3(-0.25, -0.35, 0.2)], 0.05, 10, &steel());
        self.k.tube(&ring(hub, Vec3::Z, Vec3::Y, 1.2, 32), 0.1, 8, &green);
        for p in &ring(hub, Vec3::Z, Vec3::Y, 1.15, 8)[1..] {
            self.k.tube(&[hub, *p], 0.045, 7, &green);
        }
        self.lying(hub - Vec3::X * 0.5, hub, &[(0.0, 0.0), (0.1, 0.0), (0.1, 0.35), (0.2, 0.4), (0.2, 0.65), (0.1, 0.7), (0.1, 0.95), (0.0, 0.95)], 14, &steel());
        for x in [0.02, 0.85] {
            self.k.bx([x - 0.1, 0.35, hub.z - 0.2], [x + 0.1, hub.y - 0.08, hub.z + 0.2], &green);
        }
        self.guard(w - 0.08, d - 0.08, 0.35, &brass());
    }

    fn open_tank(&mut self) {
        let (w, d, h) = self.half();
        let (c, rail) = (Mat::new(M_CONCRETE, [0.64, 0.65, 0.63]), paint(YELLOW));
        let y = h - 0.35;
        for (a, b, e, f) in [(-w, w, -d, -d + 0.25), (-w, w, d - 0.25, d), (-w, -w + 0.25, -d + 0.25, d - 0.25), (w - 0.25, w, -d + 0.25, d - 0.25)] {
            self.k.bx([a, 0.0, e], [b, y, f], &c);
        }
        self.k.bx([-w + 0.25, 0.0, -d + 0.25], [w - 0.25, y - 0.4, d - 0.25], &plain([0.35, 0.33, 0.27], 0.9));
        self.k.bx([-w + 0.25, y - 0.24, -d + 0.25], [w - 0.25, y - 0.22, d - 0.25], &plain([0.1, 0.32, 0.36], 0.21));
        // weirs across the water and a grating walk down the middle, with steps
        for i in 0..5 {
            let z = -d + 0.7 + (self.d - 1.4) * i as f32 / 4.0;
            self.k.bx([-w + 0.25, y - 0.32, z - 0.12], [-0.42, y - 0.14, z - 0.09], &steel());
            self.k.bx([0.42, y - 0.32, z + 0.09], [w - 0.25, y - 0.14, z + 0.12], &steel());
            let q = y * (i + 1) as f32 / 5.0;
            let s = d + 0.16 * (4 - i) as f32;
            self.k.bx([-0.38, q - 0.04, s], [0.38, q, s + 0.18], &grey());
        }
        self.k.bx([-0.42, y, -d], [0.42, y + 0.05, d], &grey());
        for s in SIDES {
            for q in [0.55, 1.05] {
                self.k.tube(&[v3(s * 0.42, y + q, -d), v3(s * 0.42, y + q, d)], 0.021, 6, &rail);
            }
            for i in 0..=5 {
                let z = -d + 0.02 + (self.d - 0.04) * i as f32 / 5.0;
                self.rod(v3(s * 0.42, y, z), v3(s * 0.42, y + 1.05, z), 0.021, &rail);
            }
            self.k.lath(v3(s * 0.4, 0.05, d + 0.8), v3(s * 0.4, y, d + 0.02), Vec3::X, 0.16, 0.03, &grey());
        }
        self.k.tube(&[v3(w - 0.6, 0.3, -d - 0.05), v3(w - 0.6, 0.3, -d + 0.3)], 0.16, 14, &paint(BLUE));
    }

    fn chemical_tank(&mut self) {
        let (w, d, h) = self.half();
        let c = cement();
        for (a, b, e, f) in [(-w, w, -d, -d + 0.12), (-w, w, d - 0.12, d), (-w, -w + 0.12, -d + 0.12, d - 0.12), (w - 0.12, w, -d + 0.12, d - 0.12)] {
            self.k.bx([a, 0.0, e], [b, 0.45, f], &c);
        }
        let q = if self.e < 5 { self.c.wood } else { plain([[0.85, 0.85, 0.8], [0.9, 0.88, 0.7], [0.25, 0.4, 0.5]][self.r.int(0, 2) as usize], 0.5) };
        let r = w - 0.2;
        self.k.turned(v3(0.0, 0.1, 0.0), &[(0.0, 0.0), (r, 0.0), (r + 0.01, h * 0.3), (r, h * 0.75), (w * 0.35, h - 0.25), (w * 0.3, h - 0.1), (0.0, h - 0.1)], 24, [1.0; 2], &q);
        for y in [0.5, 1.0, 1.5] {
            self.k.turned(v3(0.0, y, 0.0), &[(r + 0.005, 0.0), (r + 0.03, 0.025), (r + 0.005, 0.05)], 24, [1.0; 2], &q);
        }
        // the warning plate, on its corner
        let p = v3(0.0, 1.2, r + 0.04);
        self.k.lath(p - v3(0.14, 0.14, 0.0), p + v3(0.14, 0.14, 0.0), Vec3::Z, 0.4, 0.02, &plain([0.95, 0.55, 0.1], 0.4));
        self.k.bx([-0.07, 1.1, r + 0.05], [0.07, 1.27, r + 0.053], &black());
        self.k.tube(&[v3(0.35, 0.35, 0.6), v3(0.35, 0.35, d + 0.05), v3(0.35, h, d + 0.05)], 0.035, 8, &paint(YELLOW));
    }

    fn filter_vessel(&mut self) {
        let (w, d, h) = self.half();
        let c = paint([0.2, 0.42, 0.58]);
        for q in 0..4 {
            let (x, z) = (SIDES[q % 2] * w * 0.55, SIDES[q / 2] * w * 0.55);
            self.k.bx([x - 0.06, 0.0, z - 0.06], [x + 0.06, 0.75, z + 0.06], &c);
        }
        self.k.turned(v3(0.0, 0.45, 0.0), &[(0.0, 0.0), (w * 0.6, 0.1), (w * 0.88, 0.32), (w * 0.88, h - 0.9), (w * 0.6, h - 0.6), (0.0, h - 0.5)], 26, [1.0; 2], &c);
        let p = v3(0.0, h * 0.5, w * 0.8);
        self.lying(p, p + Vec3::Z, &[(0.0, 0.0), (0.3, 0.0), (0.3, 0.1), (0.34, 0.1), (0.34, 0.15), (0.0, 0.15)], 18, &c);
        for q in &ring(p + Vec3::Z * 0.15, Vec3::X, Vec3::Y, 0.31, 10)[1..] {
            self.drum(*q, *q + Vec3::Z * 0.02, 0.018, 6, &steel());
        }
        self.k.tube(&[v3(0.0, h - 0.1, 0.0), v3(0.0, h + 0.15, 0.0), v3(0.0, h + 0.15, d + 0.15), v3(0.0, 0.25, d + 0.15), v3(0.0, 0.25, 0.0), v3(0.0, 0.5, 0.0)], 0.09, 12, &c);
        self.valve(v3(0.0, 1.0, d + 0.32), 0.17);
        self.gauge(v3(w * 0.45, h * 0.62, w * 0.78), 0.09);
    }

    fn dosing(&mut self) {
        let (w, d, h) = self.half();
        let pipe = plain([0.75, 0.78, 0.8], 0.4);
        self.k.bx([-w, 0.0, -d], [w, 0.25, d], &grey());
        self.k.bx([-w, 0.25, -d], [w, h, -d + 0.04], &white());
        for (i, c) in [[0.1, 0.35, 0.6], [0.8, 0.4, 0.1], [0.15, 0.45, 0.3]].into_iter().enumerate() {
            let x = -w + self.w * (i as f32 + 0.5) / 3.0;
            self.k.soft([x - 0.13, 0.25, -0.05], [x + 0.13, 0.6, 0.25], 0.03, &paint(c));
            self.screen(x - 0.09, 0.45, x + 0.09, 0.56, 0.27);
            self.k.tube(&[v3(x, 0.45, 0.0), v3(x, 1.0, -d + 0.1), v3(x, h - 0.15, -d + 0.1)], 0.016, 6, &pipe);
            self.valve(v3(x, 1.05, -d + 0.2), 0.07);
        }
        self.k.tube(&[v3(-w, h - 0.15, -d + 0.1), v3(w, h - 0.15, -d + 0.1)], 0.025, 8, &pipe);
    }

    fn uv(&mut self) {
        let (w, _, h) = self.half();
        for x in [-w * 0.55, w * 0.55] {
            self.k.bx([x - 0.08, 0.0, -0.35], [x + 0.08, 0.55, 0.35], &grey());
        }
        let l = self.w - 0.3;
        self.lying(v3(-w + 0.15, 0.85, 0.0), v3(w, 0.85, 0.0), &[(0.0, 0.0), (0.42, 0.0), (0.42, 0.07), (0.34, 0.08), (0.34, l - 0.08), (0.42, l - 0.07), (0.42, l), (0.0, l)], 26, &steel());
        for p in &ring(v3(w - 0.15, 0.85, 0.0), Vec3::Z, Vec3::Y, 0.24, 7)[1..] {
            self.rod(*p, *p + Vec3::X * 0.15, 0.03, &black());
            self.k.tube(&[*p + Vec3::X * 0.15, v3(w, 1.25, 0.0), v3(0.35, h - 0.1, 0.25)], 0.008, 4, &paint(BLUE));
        }
        for x in [-w * 0.6, w * 0.5] {
            self.k.tube(&[v3(x, 0.85, 0.0), v3(x, h + 0.5, 0.0)], 0.13, 14, &steel());
        }
        self.k.soft([-0.35, h - 0.35, 0.2], [0.35, h + 0.1, 0.45], 0.02, &white());
        self.screen(-0.2, h - 0.2, 0.2, h + 0.03, 0.47);
    }

    /// A row of cabinets: returns the inner edges of each door.
    fn cabinet_row(&mut self, each: f32, c: &Mat) -> Vec<(f32, f32)> {
        let (w, d, h) = self.half();
        self.k.bx([-w, 0.0, -d], [w, 0.1, d], &black());
        self.k.bx([-w, 0.1, -d], [w, h, d - 0.03], c);
        let n = (self.w / each).round().max(1.0) as usize;
        let doors: Vec<_> = (0..n).map(|i| (-w + self.w * i as f32 / n as f32 + 0.008, -w + self.w * (i + 1) as f32 / n as f32 - 0.008)).collect();
        for (a, b) in &doors {
            self.k.bx([*a, 0.12, d - 0.03], [*b, h - 0.02, d - 0.005], c);
        }
        doors
    }

    fn control_panel(&mut self) {
        let (_, d, h) = self.half();
        if self.e < 5 {
            // slate with dials and knife switches
            for (a, _) in self.cabinet_row(0.8, &dressed_stone([0.2, 0.21, 0.22])) {
                for q in 0..6 {
                    self.gauge(v3(a + 0.18 + 0.22 * (q % 3) as f32, h * if q < 3 { 0.86 } else { 0.68 }, d - 0.005), 0.08);
                }
                for q in 0..3 {
                    let x = a + 0.18 + 0.22 * q as f32;
                    self.k.bx([x - 0.05, h * 0.42, d - 0.005], [x + 0.05, h * 0.56, d + 0.01], &black());
                    self.k.lath(v3(x, h * 0.45, d + 0.01), v3(x, h * 0.52, d + 0.12), Vec3::X, 0.02, 0.03, &bright([0.75, 0.42, 0.25], 0.3));
                }
            }
            return;
        }
        // a mimic diagram on one door, lamps and switches on the others
        let doors = self.cabinet_row(0.8, &plain([0.55, 0.62, 0.64], 0.45));
        for (i, (a, b)) in doors.iter().copied().enumerate() {
            if i == doors.len() / 2 {
                self.screen(a + 0.08, h * 0.6, b - 0.08, h * 0.82, d + 0.02);
            } else {
                for q in 0..15 {
                    let col = [[0.15, 0.75, 0.3], [0.85, 0.15, 0.1], [0.95, 0.7, 0.15], [0.2, 0.2, 0.22]][self.r.int(0, 3) as usize];
                    let p = v3(a + 0.12 + 0.13 * (q % 5) as f32, h * (0.58 + 0.09 * (q / 5) as f32), d - 0.005);
                    self.lying(p, p + Vec3::Z, &[(0.024, 0.0), (0.022, 0.015), (0.0, 0.02)], 9, &plain(col, 0.3));
                    self.k.bx([p.x - 0.03, p.y - 0.045, d - 0.005], [p.x + 0.03, p.y - 0.03, d - 0.002], &white());
                }
            }
            self.k.bx([b - 0.07, h * 0.4, d - 0.005], [b - 0.045, h * 0.5, d + 0.02], &black());
            for q in 0..5 {
                let y = 0.25 + 0.03 * q as f32;
                self.k.bx([a + 0.15, y, d - 0.005], [b - 0.15, y + 0.012, d - 0.001], &black());
            }
        }
    }

    fn switchgear(&mut self) {
        let (_, d, h) = self.half();
        for (a, b) in self.cabinet_row(0.75, &plain([0.62, 0.66, 0.64], 0.45)) {
            let m = (a + b) * 0.5;
            self.k.bx([a + 0.05, h * 0.62, d - 0.005], [b - 0.05, h * 0.63, d], &black());
            for q in 0..3 {
                self.gauge(v3(m - 0.2 + 0.2 * q as f32, h * 0.82, d - 0.005), 0.065);
            }
            self.drum(v3(m, h * 0.5, d - 0.005), v3(m, h * 0.5, d + 0.03), 0.07, 14, &black());
            self.k.bx([m - 0.015, h * 0.5 - 0.05, d + 0.02], [m + 0.015, h * 0.5 + 0.09, d + 0.06], &paint(RED));
            // danger: a yellow plate with a flash
            self.k.bx([m - 0.09, 0.45, d - 0.005], [m + 0.09, 0.62, d - 0.001], &paint(YELLOW));
            self.k.lath(v3(m + 0.03, 0.6, d), v3(m - 0.02, 0.53, d), Vec3::Z, 0.022, 0.004, &black());
            self.k.lath(v3(m + 0.02, 0.545, d), v3(m - 0.03, 0.47, d), Vec3::Z, 0.022, 0.004, &black());
        }
    }

    fn batteries(&mut self) {
        let (w, d, h) = self.half();
        let cell = if self.e < 5 { clear_glass() } else { plain([0.15, 0.17, 0.2], 0.5) };
        let n = ((self.w - 0.1) / 0.3) as usize;
        for y in [0.15, 0.75] {
            self.k.bx([-w, y, -d], [w, y + 0.05, d], &grey());
            for i in 0..n {
                let x = -w + 0.06 + 0.3 * i as f32;
                self.k.bx([x, y + 0.05, -d + 0.08], [x + 0.25, y + 0.4, d - 0.08], &cell);
                for (q, c) in [(0.05, RED), (0.17, [0.1, 0.1, 0.1])] {
                    self.k.bx([x + q, y + 0.4, -0.03], [x + q + 0.04, y + 0.45, 0.03], &paint(c));
                }
                if i + 1 < n {
                    self.k.tube(&[v3(x + 0.19, y + 0.44, 0.0), v3(x + 0.27, y + 0.5, 0.0), v3(x + 0.37, y + 0.44, 0.0)], 0.01, 4, &black());
                }
            }
        }
        for x in [-w, w - 0.04] {
            self.k.bx([x, 0.0, -d], [x + 0.04, h, d], &grey());
        }
    }

    fn transformer(&mut self) {
        let (w, d, h) = self.half();
        let c = paint([0.42, 0.48, 0.46]);
        self.k.bx([-w, 0.0, -d], [w, 0.12, d], &cement());
        self.k.soft([-w * 0.62, 0.15, -d * 0.55], [w * 0.62, h * 0.66, d * 0.55], 0.03, &c);
        for s in SIDES {
            // cooling fins
            for i in 0..14 {
                let x = -w * 0.58 + w * 1.16 * i as f32 / 13.0;
                let (a, b) = (s * d * 0.55, s * d * 0.92);
                self.k.bx([x - 0.012, 0.3, a.min(b)], [x + 0.012, h * 0.6, a.max(b)], &c);
            }
        }
        let prof: Vec<(f32, f32)> = (0..12).map(|q| (if q % 2 == 0 { 0.045 } else { 0.085 }, 0.045 * q as f32)).collect();
        for i in 0..3 {
            let x = -w * 0.4 + w * 0.4 * i as f32;
            self.k.turned(v3(x, h * 0.66, -0.1), &prof, 12, [1.0; 2], &plain([0.45, 0.22, 0.14], 0.3));
            self.rod(v3(x, h * 0.66 + 0.48, -0.1), v3(x, h * 0.66 + 0.62, -0.1), 0.02, &steel());
            self.k.tube(&[v3(x, h * 0.66 + 0.6, -0.1), v3(x, h + 0.35, -d)], 0.012, 5, &black());
        }
        self.drum(v3(w * 0.4, h * 0.88, d * 0.3), v3(w * 0.95, h * 0.88, d * 0.3), 0.16, 18, &c);
        self.rod(v3(w * 0.5, h * 0.6, d * 0.3), v3(w * 0.5, h * 0.85, d * 0.3), 0.03, &c);
        self.k.bx([-0.12, h * 0.4, d * 0.92], [0.12, h * 0.52, d * 0.925], &paint(YELLOW));
    }

    fn generator(&mut self) {
        let (w, d, h) = self.half();
        let c = paint([[0.75, 0.55, 0.1], [0.2, 0.38, 0.3], [0.15, 0.3, 0.5]][self.r.int(0, 2) as usize]);
        let hot = plain([0.35, 0.25, 0.2], 0.8);
        self.k.bx([-w + 0.1, 0.0, -d], [w - 0.1, 0.32, d], &black());
        // the alternator, the block with its rocker covers and manifolds, the radiator
        self.lying(v3(0.0, 0.9, -d + 0.1), v3(0.0, 0.9, d), &[(0.0, 0.0), (0.4, 0.02), (0.46, 0.1), (0.46, 1.0), (0.3, 1.1), (0.0, 1.1)], 22, &c);
        self.k.bx([-0.3, 0.32, -d + 0.3], [0.3, 0.6, -d + 1.0], &c);
        self.k.soft([-0.34, 0.35, -d + 1.2], [0.34, 1.3, d - 0.75], 0.04, &c);
        let l = (self.d - 1.95) / 6.0;
        for s in SIDES {
            for i in 0..6 {
                let z = -d + 1.25 + l * i as f32;
                self.k.soft([s * 0.2 - 0.12, 1.28, z], [s * 0.2 + 0.12, 1.46, z + l - 0.04], 0.03, &grey());
                self.k.tube(&[v3(s * 0.32, 1.2, z + 0.15), v3(s * 0.5, 1.25, z + 0.15), v3(s * 0.5, 1.45, z + 0.15)], 0.04, 7, &hot);
            }
            self.k.tube(&[v3(s * 0.5, 1.45, -d + 1.25), v3(s * 0.5, 1.45, d - 0.8)], 0.07, 9, &hot);
        }
        self.k.bx([-w + 0.1, 0.32, d - 0.45], [w - 0.1, h - 0.3, d], &black());
        for i in 0..14 {
            let y = 0.4 + (h - 0.8) * i as f32 / 14.0;
            self.k.bx([-w + 0.18, y, d], [w - 0.18, y + 0.03, d + 0.015], &grey());
        }
        self.k.tube(&[v3(0.5, 1.45, 0.0), v3(0.5, h + 0.6, 0.0)], 0.1, 12, &steel());
        self.k.soft([-w + 0.1, 0.9, -d + 0.2], [-w + 0.32, 1.7, -d + 0.8], 0.02, &white());
    }

    /// High, intermediate and low pressure casings on one shaft, then the generator and its exciter.
    fn turbine(&mut self) {
        let (w, d, h) = self.half();
        let (shell, alt, rail) = (paint([0.5, 0.62, 0.66]), paint([0.35, 0.45, 0.5]), paint(YELLOW));
        let y = 1.9;
        self.k.bx([-w, 0.0, -d], [w, 0.9, d], &cement());
        self.k.bx([-w + 0.35, 0.9, -d + 0.4], [w - 0.35, 0.95, d - 0.4], &plain([0.35, 0.36, 0.36], 0.8));
        let len = self.d - 1.2;
        let z = |t: f32| -d + 0.6 + len * t;
        let low = h * 0.34;
        for (a, b, r0, r1, m) in [(0.0, 0.16, 0.75, 1.05, &shell), (0.19, 0.52, 1.15, low, &shell), (0.56, 0.86, 1.25, 1.3, &alt), (0.88, 1.0, 0.6, 0.6, &alt)] {
            let (z0, z1) = (z(a), z(b));
            let l = z1 - z0;
            self.lying(v3(0.0, y, z0), v3(0.0, y, z1), &[(0.0, 0.0), (r0 * 0.7, 0.0), (r0, l * 0.12), (r1, l * 0.85), (r1 * 0.7, l), (0.0, l)], 30, m);
            // the split line with its bolts, and the pedestal
            self.k.bx([-r1 - 0.12, y - 0.08, z0 + l * 0.1], [r1 + 0.12, y + 0.08, z1 - l * 0.1], m);
            self.k.bx([-r1 * 0.8, 0.95, z0 + l * 0.15], [r1 * 0.8, y, z1 - l * 0.15], m);
            for i in 0..(l * 0.72 / 0.32) as usize {
                for s in SIDES {
                    self.k.turned(v3(s * (r1 + 0.05), y + 0.08, z0 + l * 0.14 + 0.32 * i as f32), &[(0.04, 0.0), (0.04, 0.06), (0.0, 0.07)], 6, [1.0; 2], &steel());
                }
            }
        }
        self.k.tube(&[v3(0.0, y, z(0.0) - 0.3), v3(0.0, y, z(1.0))], 0.16, 14, &steel());
        // steam pipes over the top
        let (a, b) = (z(0.08), z(0.36));
        for s in SIDES {
            let x = s * 0.45;
            self.k.tube(&[v3(x, y + 0.7, a), v3(x, h, a), v3(x, h, b), v3(x, y + 1.2, b)], 0.2, 14, &plain([0.8, 0.8, 0.78], 0.6));
        }
        for q in 0..6 {
            let g = z(0.6) + 0.55 * q as f32;
            self.k.bx([1.28, y + 0.12, g], [1.31, y + 0.45, g + 0.3], &black());
        }
        self.guard(w - 0.1, d - 0.1, 0.9, &rail);
    }

    fn boiler(&mut self) {
        let (w, d, h) = self.half();
        let (stay, frame, rail) = (paint([0.35, 0.38, 0.4]), paint([0.3, 0.36, 0.42]), paint(YELLOW));
        self.k.bx([-w, 0.0, -d], [w, 0.8, d - 0.8], &cement());
        self.k.bx([-w + 0.6, 0.8, -d + 0.4], [w - 0.6, h * 0.86, d - 1.0], &plain([0.62, 0.64, 0.62], 0.6));
        for i in 0..8 {
            let y = 1.0 + (h * 0.86 - 1.2) * i as f32 / 7.0;
            self.k.bx([-w + 0.5, y, -d + 0.3], [w - 0.5, y + 0.16, d - 0.9], &stay);
        }
        for x in [-w + 0.1, w - 0.42] {
            for z in [-d + 0.2, -0.4, d - 1.0] {
                self.k.bx([x, 0.0, z], [x + 0.32, h, z + 0.3], &frame);
            }
        }
        // the steam drum on top, burners in front, galleries and a ladder
        let l = self.w - 0.6;
        self.lying(v3(-w + 0.3, h * 0.92, 0.0), v3(w, h * 0.92, 0.0), &[(0.0, 0.0), (0.45, 0.05), (0.62, 0.25), (0.62, l - 0.25), (0.45, l - 0.05), (0.0, l)], 26, &plain([0.78, 0.78, 0.75], 0.6));
        for i in 0..6 {
            let p = v3(-w + 1.5 + (self.w - 3.0) * (i % 3) as f32 / 2.0, if i < 3 { 1.8 } else { 3.6 }, d - 1.0);
            self.lying(p, p + Vec3::Z, &[(0.45, 0.0), (0.45, 0.25), (0.3, 0.4), (0.12, 0.55), (0.0, 0.55)], 20, &paint([0.6, 0.2, 0.12]));
            self.k.tube(&[p + Vec3::Z * 0.5, p + v3(0.0, -0.6, 0.6), v3(-w + 0.8, p.y - 0.6, p.z + 0.6)], 0.05, 8, &rail);
        }
        for y in [2.7, 4.6, 6.4] {
            self.k.bx([-w, y, d - 0.95], [w, y + 0.06, d], &grey());
            for q in [0.55, 1.05] {
                self.k.tube(&[v3(-w, y + q, d - 0.02), v3(w, y + q, d - 0.02)], 0.022, 6, &rail);
            }
            for i in 0..=5 {
                let x = -w + 0.02 + (self.w - 0.04) * i as f32 / 5.0;
                self.rod(v3(x, y, d - 0.02), v3(x, y + 1.05, d - 0.02), 0.022, &rail);
            }
        }
        for x in [w - 0.7, w - 0.3] {
            self.rod(v3(x, 0.0, d + 0.05), v3(x, 7.4, d + 0.05), 0.02, &rail);
        }
        for i in 0..24 {
            let y = 0.3 * (i + 1) as f32;
            self.rod(v3(w - 0.7, y, d + 0.05), v3(w - 0.3, y, d + 0.05), 0.012, &rail);
        }
        self.k.tube(&[v3(0.0, h * 0.92, 0.0), v3(0.0, h + 1.0, 0.0), v3(0.0, h + 1.0, -d)], 0.28, 14, &plain([0.8, 0.8, 0.78], 0.6));
    }

    /// A sloping rake that lifts rags out of the flow and drops them in a skip.
    fn bar_screen(&mut self) {
        let (w, d, h) = self.half();
        let (m, c) = (steel(), paint([0.2, 0.4, 0.55]));
        self.k.bx([-w, 0.0, -d], [w, 0.12, d], &grey());
        let (a, b) = (v3(0.0, 0.05, d - 0.3), v3(0.0, h - 0.1, -d + 0.9));
        for s in SIDES {
            let x = Vec3::X * s * (w - 0.08);
            self.k.lath(a + x, b + x, Vec3::X, 0.34, 0.1, &c);
        }
        for i in 0..22 {
            let x = Vec3::X * (-w + 0.18 + (self.w - 0.36) * i as f32 / 21.0);
            self.k.lath(a + x, b + x, Vec3::X, 0.05, 0.012, &m);
        }
        for i in 0..6 {
            let p = a.lerp(b, 0.12 + 0.15 * i as f32) + v3(0.0, 0.05, 0.05);
            self.k.bx([-w + 0.15, p.y, p.z - 0.05], [w - 0.15, p.y + 0.05, p.z + 0.06], &m);
        }
        self.k.soft([-w, h - 0.25, -d + 0.5], [w, h + 0.05, -d + 1.1], 0.03, &c);
        let k = self.apart(|f| f.motor(Vec3::ZERO, 0.14, 0.45, &c));
        self.k.place(&k, v3(w * 0.5, h + 0.05, -d + 0.8), FRAC_PI_2);
        self.k.lath(v3(-w * 0.7, 1.55, -d + 0.42), v3(w * 0.7, 1.55, -d + 0.42), v3(0.0, 0.35, 1.0), 1.3, 0.04, &m);
        // the skip, half full
        self.k.bx([-w * 0.8, 0.12, -d], [w * 0.8, 0.95, -d + 0.75], &paint(GREEN));
        for (x0, x1, z0, z1) in [(-w * 0.8, w * 0.8, -d, -d + 0.04), (-w * 0.8, w * 0.8, -d + 0.71, -d + 0.75), (-w * 0.8, -w * 0.8 + 0.04, -d + 0.04, -d + 0.71), (w * 0.8 - 0.04, w * 0.8, -d + 0.04, -d + 0.71)] {
            self.k.bx([x0, 0.95, z0], [x1, 1.1, z1], &paint(GREEN));
        }
        self.k.soft([-w * 0.7, 0.9, -d + 0.08], [w * 0.7, 1.06, -d + 0.68], 0.06, &plain([0.25, 0.22, 0.17], 1.0));
    }

    fn sludge_press(&mut self) {
        let (w, d, h) = self.half();
        let c = paint([0.2, 0.4, 0.55]);
        for z in [-d + 0.15, d - 0.15] {
            self.k.bx([-w + 0.1, 0.0, z - 0.15], [w - 0.1, h - 0.25, z + 0.15], &c);
        }
        for s in SIDES {
            let x = s * (w - 0.18);
            self.k.bx([x - 0.06, h * 0.5, -d + 0.2], [x + 0.06, h * 0.6, d - 0.2], &steel());
        }
        for i in 0..((self.d - 1.6) / 0.09) as usize {
            let z = -d + 0.4 + 0.09 * i as f32;
            self.k.bx([-w + 0.28, 0.45, z], [w - 0.28, h - 0.35, z + 0.065], &if i % 9 == 0 { white() } else { plain([0.75, 0.77, 0.74], 0.6) });
            for s in SIDES {
                let x = s * (w - 0.2);
                self.k.bx([x - 0.1, h * 0.6, z + 0.01], [x + 0.1, h * 0.6 + 0.06, z + 0.05], &black());
            }
        }
        self.lying(v3(0.0, h * 0.5, d - 1.15), v3(0.0, h * 0.5, d), &[(0.0, 0.0), (0.12, 0.0), (0.12, 0.35), (0.24, 0.36), (0.24, 0.85), (0.0, 0.85)], 18, &steel());
        self.k.bx([-w + 0.25, 0.1, -d + 0.4], [w - 0.25, 0.3, d - 1.2], &plain([0.3, 0.25, 0.18], 1.0));
        self.k.tube(&[v3(0.0, h * 0.5, -d + 0.1), v3(0.0, h * 0.5, -d - 0.1), v3(0.0, h + 0.3, -d - 0.1)], 0.08, 10, &c);
    }

    fn blower(&mut self) {
        let (w, d, h) = self.half();
        let c = paint([0.22, 0.4, 0.5]);
        self.k.bx([-w + 0.1, 0.0, -d], [w - 0.1, 0.15, d], &grey());
        self.motor(v3(0.0, 0.15, -d + 0.65), 0.28, 0.9, &c);
        let v = v3(0.0, 0.85, 0.23);
        self.lying(v, v + Vec3::Z, &[(0.0, 0.0), (0.5, 0.0), (0.62, 0.1), (0.62, 0.34), (0.5, 0.44), (0.2, 0.46), (0.2, 0.55)], 28, &c);
        self.k.bx([-0.4, 0.15, 0.25], [0.4, 0.6, 0.65], &c);
        self.k.bx([0.25, 0.85, 0.27], [0.62, h, 0.63], &c);
        self.k.tube(&[v3(0.43, h, 0.45), v3(0.43, h + 0.7, 0.45)], 0.17, 14, &steel());
        self.k.turned(v3(-0.45, 1.3, 0.35), &[(0.0, 0.0), (0.2, 0.0), (0.2, 0.42), (0.23, 0.44), (0.0, 0.5)], 18, [1.0; 2], &c);
        self.k.soft([-w + 0.1, 0.15, -d + 0.1], [-w + 0.25, 1.2, -d + 0.5], 0.015, &white());
    }
}
