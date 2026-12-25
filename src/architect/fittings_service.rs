//! Police, prison, fire, medicine and school pieces, and the vehicles in their bays.
//! Shared parts are in fittings_civic.rs; the frame and conventions are those of furniture.rs.

use super::fittings_civic::*;
use super::furniture::*;
use super::kit::*;
use glam::{Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

impl F {
    pub(super) fn service_fitting(&mut self, item: &str) -> bool {
        match item {
            // police and prison
            "interview_table" => self.interview(),
            "cell_bunk" => self.cell_bunk(),
            "bunk_bed" => self.bunk_bed(),
            "cell_toilet" => self.cell_toilet(),
            "gun_rack" => self.gun_rack(),
            "dispatch_console" | "control_desk" | "press_desks" | "computer_desk" => self.console_desk(item),
            "computer_island" => self.computer_island(),
            "visiting_booth" => self.visiting(),
            "patrol_car" => self.patrol_car(),
            "ambulance" => self.ambulance(),
            "fire_engine" => self.fire_engine(),
            "horse_wagon" | "steam_engine_fire" => self.wagon(item == "steam_engine_fire"),
            "treadmill" => self.treadmill(),
            "weight_bench" => self.weights(),
            "punch_bag" => self.punch_bag(),
            // fire station and dressing room
            "turnout_rack" => self.turnout(),
            "kit_places" => self.kit_places(),
            "breathing_rack" => self.breathing(),
            "gas_cylinders" => self.gas(),
            "hose_rack" => self.hoses(),
            "fire_pole" => self.fire_pole(),
            "bell_stand" => self.bell_stand(),
            // medicine
            "curtain_bay" | "icu_bed" | "ward_bed" => self.bed_bay(item),
            "iv_stand" => self.drip(),
            "crash_cart" => self.crash_cart(),
            "instrument_trolley" => self.instruments(),
            "book_trolley" => self.book_trolley(),
            "gurney" => self.gurney(),
            "wheelchair" => self.wheelchair(),
            "operating_table" => self.theatre_table(),
            "anaesthesia_machine" => self.anaesthetic(),
            "scrub_sink" => self.scrub(),
            "xray_machine" => self.xray(),
            "ct_scanner" | "mri_scanner" => self.scanner(item == "mri_scanner"),
            "mortuary_drawers" => self.mortuary(),
            "autopsy_table" => self.slab(),
            "massage_table" => self.massage(),
            "incubator" => self.incubator(),
            "cot_row" => self.cots(),
            "dental_chair" => self.dentist(),
            "laundry_machine" => self.laundry(),
            "ice_bath" => self.ice_bath(),
            // school
            "lab_bench" => self.lab_bench(),
            "lab_island" => self.lab_island(),
            "fume_hood" => self.fume_hood(),
            "skeleton" => self.skeleton(),
            "globe" => self.globe(),
            "lecture_desk" => self.lecture_desk(),
            "easel" => self.easel(),
            "art_table" => self.art_table(),
            "kids_table" => self.kids_table(),
            "kiln" => self.kiln(),
            "music_stands" => self.music(),
            "drum_kit" => self.drums(),
            "bleachers" => self.bleachers(),
            "wall_bars" => self.wall_bars(),
            "vault_box" => self.vault(),
            "floor_cushions" => self.cushions(),
            _ => return false,
        }
        true
    }

    // -------------------------------------------------------------- police and prison

    fn interview(&mut self) {
        let (w, d, h) = self.half();
        let (linen, dark, top) = (self.c.linen, self.c.dark, if self.e < 5 { self.c.wood } else { grey() });
        self.k.soft([-w, h - 0.035, -d], [w, h, d], 0.01, &top);
        self.legs(self.w - 0.05, self.d - 0.05, h - 0.035, 0.05, &dark);
        self.hall_seat(v3(-w * 0.4, 0.0, d + 0.2), PI);
        self.hall_seat(v3(w * 0.45, 0.0, d + 0.25), PI + 0.2);
        self.hall_seat(v3(0.0, 0.0, -d - 0.2), 0.0);
        // the recorder, a file, a cup, the bar for handcuffs
        self.k.bx([-w + 0.08, h, -0.1], [-w + 0.36, h + 0.09, 0.1], &black());
        self.k.bx([0.05, h, 0.06], [0.28, h + 0.015, 0.34], &linen);
        self.k.turned(v3(0.35, h, -0.2), &[(0.025, 0.0), (0.033, 0.09), (0.028, 0.09), (0.02, 0.01)], 8, [1.0; 2], &white());
        self.k.tube(&[v3(-0.12, h, -0.2), v3(-0.12, h + 0.05, -0.2), v3(0.12, h + 0.05, -0.2), v3(0.12, h, -0.2)], 0.01, 5, &steel());
    }

    fn cell_bunk(&mut self) {
        let (w, d, h) = self.half();
        let linen = self.c.linen;
        self.k.bx([-w, 0.0, -d], [w, h - 0.09, d], &cement());
        self.k.soft([-w + 0.02, h - 0.1, -d + 0.02], [w - 0.02, h, d - 0.02], 0.035, &plain(if self.e < 5 { [0.6, 0.55, 0.45] } else { [0.2, 0.33, 0.5] }, 0.6));
        self.k.soft([-w + 0.05, h - 0.02, -d + 0.08], [-w + 0.42, h + 0.07, d - 0.08], 0.04, &linen);
        self.k.soft([w - 0.5, h, -d + 0.08], [w - 0.08, h + 0.1, d - 0.1], 0.035, &plain([0.36, 0.38, 0.4], 1.0));
    }

    fn bunk_bed(&mut self) {
        let (w, d, h) = self.half();
        let (m, linen) = (paint([0.42, 0.46, 0.48]), self.c.linen);
        for x in [-w, w - 0.05] {
            for z in [-d, d - 0.05] {
                self.k.bx([x, 0.0, z], [x + 0.05, h, z + 0.05], &m);
            }
            for y in [0.6, 0.85, h - 0.05] {
                self.k.bx([x, y, -d], [x + 0.04, y + 0.04, d], &m);
            }
        }
        for y in [0.38, h - 0.32] {
            self.k.bx([-w, y - 0.06, -d], [w, y, d], &m);
            self.k.soft([-w + 0.06, y, -d + 0.03], [w - 0.06, y + 0.11, d - 0.03], 0.04, &linen);
            self.k.soft([-w + 0.55, y + 0.02, -d + 0.02], [w - 0.06, y + 0.13, d - 0.02], 0.04, &plain([0.42, 0.42, 0.4], 1.0));
            self.k.soft([-w + 0.1, y + 0.1, -d + 0.12], [-w + 0.45, y + 0.19, d - 0.12], 0.04, &linen);
        }
        for i in 0..5 {
            let y = 0.3 + 0.28 * i as f32;
            self.rod(v3(w - 0.45, y, d + 0.02), v3(w - 0.1, y, d + 0.02), 0.012, &m);
        }
        for x in [w - 0.45, w - 0.1] {
            self.rod(v3(x, 0.0, d + 0.02), v3(x, h, d + 0.02), 0.014, &m);
        }
    }

    fn cell_toilet(&mut self) {
        let (w, d, h) = self.half();
        if self.e < 5 {
            // a pail, and a basin on a shelf
            let (china, wd) = (self.c.china, self.c.wood);
            self.k.turned(Vec3::ZERO, &[(0.0, 0.0), (0.13, 0.0), (0.16, 0.24), (0.17, 0.26), (0.14, 0.26), (0.11, 0.05)], 12, [1.0; 2], &china);
            self.k.bx([-w, h - 0.25, -d], [w, h - 0.22, -d + 0.35], &wd);
            self.k.turned(v3(0.0, h - 0.22, -d + 0.17), &[(0.06, 0.0), (0.15, 0.09), (0.14, 0.09), (0.0, 0.02)], 12, [1.0; 2], &china);
            return;
        }
        let m = steel();
        self.k.soft([-w, 0.0, -d], [w, h, -d + 0.26], 0.015, &m);
        self.k.turned(v3(0.0, 0.0, 0.05), &[(0.14, 0.0), (0.15, 0.25), (0.19, 0.4), (0.17, 0.41), (0.12, 0.3), (0.0, 0.2)], 16, [1.0, 1.2], &m);
        self.k.turned(v3(0.0, h - 0.02, -d + 0.13), &[(0.17, 0.0), (0.18, 0.022), (0.15, 0.024), (0.0, 0.021)], 16, [1.0, 0.6], &grey());
        self.rod(v3(0.0, h, -d + 0.03), v3(0.0, h + 0.06, -d + 0.09), 0.012, &m);
    }

    fn gun_rack(&mut self) {
        let (w, d, h) = self.half();
        let old = self.e < 5;
        let (m, iron) = (if old { self.c.wood } else { paint([0.2, 0.22, 0.24]) }, self.c.iron);
        let stock = if old { self.c.dark } else { black() };
        self.k.bx([-w, 0.0, -d], [w, h, -d + 0.03], &m);
        for x in [-w, w - 0.03] {
            self.k.bx([x, 0.0, -d], [x + 0.03, h, d], &m);
        }
        for y in [0.0, 0.5, h - 0.04] {
            self.k.bx([-w, y, -d], [w, y + 0.04, d], &m);
        }
        self.k.bx([-w, 1.35, -d], [w, 1.39, -d + 0.14], &m);
        for i in 0..7 {
            let (x, z) = (-w + 0.12 + (self.w - 0.24) * i as f32 / 6.0, -d + 0.14);
            self.k.lath(v3(x, 0.54, z + 0.06), v3(x, 0.86, z + 0.02), Vec3::X, 0.045, 0.11, &stock);
            self.k.lath(v3(x, 0.84, z + 0.02), v3(x, 1.12, z), Vec3::X, 0.05, 0.065, &stock);
            self.k.tube(&[v3(x, 1.0, z), v3(x, 1.62, z - 0.02)], 0.012, 6, &iron);
            if !old {
                self.k.lath(v3(x, 0.95, z + 0.04), v3(x, 0.9, z + 0.18), Vec3::X, 0.03, 0.06, &stock);
            }
        }
        for i in 0..5 {
            let x = -w + 0.06 + 0.255 * i as f32;
            self.k.bx([x, 0.04, -d + 0.05], [x + 0.2, 0.3, d - 0.05], &paint([0.32, 0.36, 0.26]));
            self.k.bx([x + 0.05, 0.14, d - 0.05], [x + 0.15, 0.2, d - 0.047], &paint(YELLOW));
        }
        self.k.bx([-w + 0.03, 0.54, d - 0.012], [w - 0.03, h - 0.04, d - 0.006], &clear_glass());
    }

    fn console_desk(&mut self, item: &str) {
        let (w, d, _) = self.half();
        let y = 0.74;
        if self.e < 5 && item != "press_desks" {
            // a switchboard: jacks, lamps and cords
            let (wd, dark) = (self.c.wood, self.c.dark);
            self.legs(self.w, self.d, y - 0.03, 0.06, &dark);
            self.k.soft([-w, y - 0.03, -d], [w, y, d], 0.01, &wd);
            self.k.bx([-w + 0.05, y, -d], [w - 0.05, y + 0.5, -d + 0.22], &dark);
            for q in 0..((self.w / 0.1) as usize - 1) * 4 {
                let (a, b) = (-w + 0.1 + 0.1 * (q / 4) as f32, y + 0.08 + 0.1 * (q % 4) as f32);
                let c = if self.r.chance(0.2) { brass() } else { black() };
                self.k.bx([a, b, -d + 0.22], [a + 0.03, b + 0.03, -d + 0.228], &c);
            }
            self.desk_top(v3(0.0, y, 0.08), false);
            return self.seat(v3(0.0, 0.0, d + 0.2), PI);
        }
        let top = [white(), self.c.pale, plain([0.25, 0.27, 0.3], 0.5)][self.r.int(0, 2) as usize];
        self.k.soft([-w, y - 0.03, -d], [w, y, d], 0.008, &top);
        for x in [-w, w - 0.03] {
            self.k.bx([x, 0.0, -d + 0.03], [x + 0.03, y - 0.03, d - 0.06], &grey());
        }
        self.k.bx([-w + 0.03, 0.25, -d + 0.03], [w - 0.03, y - 0.03, -d + 0.05], &grey());
        let (n, seats) = match item {
            "dispatch_console" => (3, 1),
            "control_desk" => (2, 1),
            "press_desks" => (3, 3),
            _ => (1, 1),
        };
        if self.e >= 5 {
            for i in 0..n {
                let t = if n == 1 { 0.0 } else { i as f32 / (n - 1) as f32 * 2.0 - 1.0 };
                let sw = if n == 1 { 0.54 } else { (self.w / n as f32 - 0.05).min(0.58) };
                let k = self.apart(|f| f.screen_on(Vec3::ZERO, sw));
                self.k.place(&k, v3(t * (w - sw * 0.52), y, -d + 0.22 + 0.06 * t.abs()), if seats > 1 { 0.0 } else { -t * 0.3 });
            }
        }
        if item == "dispatch_console" {
            for t in [-0.5f32, 0.5] {
                self.screen(t * w - 0.27, y + 0.5, t * w + 0.27, y + 0.8, -d + 0.12);
                self.rod(v3(t * w, y, -d + 0.08), v3(t * w, y + 0.55, -d + 0.08), 0.014, &black());
            }
            self.k.tube(&[v3(-w * 0.6, y, 0.1), v3(-w * 0.55, y + 0.25, 0.15), v3(-w * 0.35, y + 0.3, 0.25)], 0.007, 5, &black());
            self.k.bx([w * 0.6, y, 0.02], [w * 0.6 + 0.22, y + 0.06, 0.24], &black());
        }
        for i in 0..seats {
            let x = if seats == 1 { 0.0 } else { -w + self.w * (i as f32 + 0.5) / seats as f32 };
            if self.e >= 5 {
                self.k.bx([x - 0.2, y, 0.05], [x + 0.2, y + 0.018, 0.18], &black());
                self.k.soft([x + 0.25, y, 0.07], [x + 0.31, y + 0.03, 0.17], 0.013, &black());
            } else {
                self.desk_top(v3(x, y, 0.0), false);
            }
            let a = self.r.range([-0.35, 0.35]);
            self.seat(v3(x + 0.03, 0.0, d + 0.2), PI + a);
        }
        if item == "computer_desk" {
            self.k.bx([w - 0.24, 0.02, -d + 0.1], [w - 0.06, 0.45, d - 0.2], &black());
        }
    }

    fn computer_island(&mut self) {
        let (w, d, _) = self.half();
        let cloth = self.c.cloth;
        for q in 0..4 {
            let (x, z) = (SIDES[q % 2], SIDES[q / 2]);
            let m = self.part("computer_desk", w, 1.2, d);
            self.k.place(&m, v3(x * w * 0.5, 0.0, z * d * 0.5), if z > 0.0 { 0.0 } else { PI });
        }
        self.k.bx([-w, 0.55, -0.015], [w, 1.3, 0.015], &cloth);
    }

    fn visiting(&mut self) {
        let (w, d, h) = self.half();
        let (m, iron) = (paint([0.45, 0.5, 0.52]), self.c.iron);
        self.k.bx([-w, 0.0, -0.05], [w, 0.95, 0.05], &m);
        self.k.bx([-w, h - 0.12, -0.05], [w, h, 0.05], &m);
        self.k.soft([-w, 0.76, -0.35], [w, 0.8, 0.35], 0.01, &steel());
        let n = 3;
        for i in 0..=n {
            let x = -w + 0.02 + (self.w - 0.04) * i as f32 / n as f32;
            self.k.bx([x - 0.02, 0.0, -0.5], [x + 0.02, h - 0.35, 0.5], &m);
            if i == n {
                break;
            }
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            if self.e < 5 {
                for j in 0..8 {
                    let q = x - 0.42 + 0.12 * j as f32;
                    self.rod(v3(q, 0.95, 0.0), v3(q, h - 0.12, 0.0), 0.01, &iron);
                }
            } else {
                self.k.bx([x - 0.47, 0.95, -0.012], [x + 0.47, h - 0.12, 0.012], &clear_glass());
            }
            for s in SIDES {
                self.k.turned(v3(x, 0.0, s * (d - 0.18)), &[(0.03, 0.0), (0.03, 0.42), (0.17, 0.43), (0.17, 0.46), (0.0, 0.465)], 12, [1.0; 2], &steel());
                if self.e >= 5 {
                    // the telephone and its cord
                    self.k.soft([x + 0.28, 1.05, s * 0.05 - 0.03], [x + 0.35, 1.3, s * 0.05 + 0.03], 0.015, &black());
                    self.k.tube(&[v3(x + 0.31, 1.05, s * 0.08), v3(x + 0.33, 0.88, s * 0.14), v3(x + 0.4, 0.95, s * 0.06)], 0.005, 4, &steel());
                }
            }
        }
    }

    fn treadmill(&mut self) {
        let (w, d, h) = self.half();
        self.feet(0.06);
        self.k.soft([-w, 0.05, -d], [w, 0.17, d], 0.02, &black());
        self.k.bx([-w + 0.12, 0.17, -d + 0.35], [w - 0.12, 0.175, d - 0.05], &plain([0.16, 0.16, 0.17], 0.9));
        for s in SIDES {
            let x = s * (w - 0.05);
            self.k.bx([x - 0.05, 0.17, -d + 0.3], [x + 0.05, 0.19, d - 0.03], &grey());
            self.k.lath(v3(x, 0.15, -d + 0.15), v3(x, h - 0.2, -d + 0.3), Vec3::X, 0.07, 0.05, &grey());
            self.k.tube(&[v3(x, h - 0.35, -d + 0.3), v3(x, h - 0.38, -d + 0.8)], 0.02, 6, &black());
        }
        self.k.soft([-w + 0.02, h - 0.35, -d + 0.2], [w - 0.02, h - 0.24, -d + 0.42], 0.03, &black());
        self.screen(-0.25, h - 0.26, 0.25, h, -d + 0.28);
    }

    fn weights(&mut self) {
        let (w, d, h) = self.half();
        let iron = self.c.iron;
        self.k.soft([-0.15, 0.42, -d + 0.15], [0.15, 0.5, d - 0.1], 0.03, &black());
        for z in [-d + 0.25, d - 0.25] {
            self.k.bx([-0.2, 0.0, z - 0.03], [0.2, 0.05, z + 0.03], &grey());
            self.k.bx([-0.03, 0.05, z - 0.03], [0.03, 0.42, z + 0.03], &grey());
        }
        let y = h * 0.86;
        for s in SIDES {
            self.k.bx([s * 0.5 - 0.025, 0.0, -d + 0.05], [s * 0.5 + 0.025, y, -d + 0.1], &grey());
            self.k.bx([s * 0.5 - 0.03, 0.0, -d], [s * 0.5 + 0.03, 0.05, -d + 0.6], &grey());
            for (i, r) in [0.22, 0.2, 0.13].into_iter().enumerate() {
                let x = s * (w - 0.18 + 0.045 * i as f32);
                self.drum(v3(x - 0.018, y, -d + 0.1), v3(x + 0.018, y, -d + 0.1), r, 18, &iron);
            }
        }
        self.rod(v3(-w, y, -d + 0.1), v3(w, y, -d + 0.1), 0.014, &steel());
    }

    fn punch_bag(&mut self) {
        let h = self.h;
        self.k.turned(v3(0.0, 0.5, 0.0), &[(0.0, 0.0), (0.15, 0.01), (0.17, 0.06), (0.17, 1.05), (0.13, 1.12), (0.0, 1.13)], 14, [1.0; 2], &plain([0.45, 0.1, 0.07], 0.5));
        self.k.turned(v3(0.0, 0.5, 0.0), &[(0.172, 0.5), (0.174, 0.52), (0.174, 0.6), (0.172, 0.62)], 14, [1.0; 2], &white());
        for a in [0.0f32, 2.1, 4.2] {
            self.rod(v3(a.cos() * 0.14, 1.6, a.sin() * 0.14), v3(0.0, h - 0.15, 0.0), 0.006, &steel());
        }
        self.rod(v3(0.0, h - 0.15, 0.0), v3(0.0, h + 0.4, 0.0), 0.012, &steel());
    }

    // -------------------------------------------------------------- vehicles in their bays

    /// A body made of a side outline (z, y) swept across the width; `w` its half width at the lowest point, `tuck`
    /// how much each side leans in per metre of height.
    fn swept(&mut self, side: &[(f32, f32)], w: f32, tuck: f32, m: &Mat) {
        let n = side.len();
        let y0 = side.iter().map(|q| q.1).fold(f32::MAX, f32::min);
        let p = |i: usize, s: f32| v3(s * (w - tuck * (side[i % n].1 - y0)), side[i % n].1, side[i % n].0);
        let mid = side.iter().fold(Vec3::ZERO, |q, r| q + v3(0.0, r.1, r.0) / n as f32);
        let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        for i in 0..n {
            let (a, b) = (p(i, 1.0), p(i + 1, 1.0));
            let e = b - a;
            let mut nn = v3(0.0, e.z, -e.y).normalize_or_zero();
            if nn.dot((a + b) * 0.5 * v3(0.0, 1.0, 1.0) - mid) < 0.0 {
                nn = -nn;
            }
            self.k.quad_uv([p(i, -1.0), a, b, p(i + 1, -1.0)], uv, nn, m, [1.0; 4]);
            for s in SIDES {
                let c = v3(s * (w - tuck * (mid.y - y0)), mid.y, mid.z);
                let (a, b) = (p(i, s), p(i + 1, s));
                self.k.quad_uv([c, a, a.lerp(b, 0.5), b], uv, v3(s, tuck, 0.0).normalize(), m, [1.0; 4]);
            }
        }
    }
    fn lamp_glass(&mut self, x: f32, y: f32, z: f32, c: [f32; 3]) {
        self.k.soft([x - 0.09, y - 0.05, z - 0.03], [x + 0.09, y + 0.05, z + 0.03], 0.02, &plain(c, 0.25));
    }
    /// A thin sheet on a vehicle's side: `x` the side's half width.
    fn decal(&mut self, s: f32, x: f32, y: [f32; 2], z: [f32; 2], m: &Mat) {
        let (a, b) = (s * (x - 0.01), s * (x + 0.007));
        self.k.bx([a.min(b), y[0], z[0]], [a.max(b), y[1], z[1]], m);
    }

    fn patrol_car(&mut self) {
        let (w, d, h) = self.half();
        let (body, glass) = (white(), plain([0.06, 0.08, 0.1], 0.21));
        self.swept(&[(-d + 0.05, 0.3), (-d, 0.6), (-d + 0.05, 0.9), (-d + 0.75, 0.95), (d - 1.25, 0.93), (d - 0.12, 0.78), (d, 0.55), (d - 0.05, 0.3)], w - 0.04, 0.05, &body);
        self.swept(&[(-d + 0.55, 0.93), (-d + 1.15, h - 0.17), (-d + 1.6, h - 0.12), (0.45, h - 0.13), (d - 1.15, 0.92)], w - 0.12, 0.22, &glass);
        self.k.soft([-w + 0.27, h - 0.15, -d + 1.2], [w - 0.27, h - 0.1, 0.42], 0.02, &body);
        for s in SIDES {
            self.decal(s, w - 0.05, [0.5, 0.68], [-d + 0.3, d - 0.5], &paint(BLUE));
            for z in [-0.05, 0.85] {
                // door pillars
                self.k.lath(v3(s * (w - 0.13), 0.92, z - 0.85), v3(s * (w - 0.23), h - 0.15, z - 0.65), Vec3::X, 0.03, 0.06, &body);
            }
            self.k.soft([s * (w + 0.03) - 0.08, 0.93, 0.55], [s * (w + 0.03) + 0.08, 1.06, 0.68], 0.03, &black());
            for z in [-d + 0.85, d - 0.9] {
                self.k.bx([s * (w - 0.14) - 0.13, 0.2, z - 0.37], [s * (w - 0.14) + 0.106, 0.62, z + 0.37], &black());
                self.wheel(v3(s * (w - 0.12), 0.32, z), 0.32, 0.21);
            }
            self.lamp_glass(s * (w - 0.3), 0.68, d - 0.04, [0.95, 0.95, 0.9]);
            self.lamp_glass(s * (w - 0.3), 0.78, -d + 0.03, [0.6, 0.05, 0.04]);
        }
        self.k.bx([-0.5, h - 0.1, -0.5], [0.5, h - 0.06, -0.25], &black());
        self.k.soft([-0.5, h - 0.07, -0.52], [-0.03, h + 0.04, -0.23], 0.03, &plain([0.1, 0.2, 0.85], 0.25));
        self.k.soft([0.03, h - 0.07, -0.52], [0.5, h + 0.04, -0.23], 0.03, &plain([0.85, 0.08, 0.06], 0.25));
        self.k.bx([-0.45, 0.4, d - 0.06], [0.45, 0.58, d + 0.01], &black());
    }

    fn ambulance(&mut self) {
        let (w, d, h) = self.half();
        let (body, glass, blue) = (plain([0.92, 0.92, 0.9], 0.35), plain([0.06, 0.08, 0.1], 0.21), plain([0.1, 0.25, 0.9], 0.25));
        self.swept(&[(d - 2.1, 0.45), (d - 2.1, 2.0), (d - 1.55, 2.02), (d - 0.95, 1.25), (d - 0.1, 1.05), (d, 0.6), (d - 0.05, 0.42)], w - 0.08, 0.06, &body);
        self.k.soft([-w, 0.45, -d], [w, h - 0.12, d - 2.0], 0.05, &body);
        self.k.lath(v3(-w + 0.24, 1.64, d - 1.24), v3(w - 0.24, 1.64, d - 1.24), v3(0.0, 0.62, 0.78), 0.82, 0.03, &glass);
        for s in SIDES {
            self.decal(s, w - 0.145, [1.3, 1.85], [d - 2.0, d - 1.45], &glass);
            for q in 0..18 {
                // chequers along the side
                let (i, j) = (q / 2, q % 2);
                let (y, z) = (0.95 + 0.2 * j as f32, -d + 0.12 + 0.4 * i as f32);
                self.decal(s, w, [y, y + 0.2], [z, z + 0.4], &paint(if (i + j) % 2 == 0 { [0.1, 0.45, 0.25] } else { [0.85, 0.85, 0.15] }));
            }
            self.decal(s, w, [1.85, 2.0], [-0.9, -0.3], &paint(RED));
            self.decal(s, w, [1.7, 2.15], [-0.68, -0.52], &paint(RED));
            for z in [-d + 1.1, d - 0.95] {
                self.k.bx([s * (w - 0.17) - 0.15, 0.3, z - 0.42], [s * (w - 0.17) + 0.175, 0.78, z + 0.42], &black());
                self.wheel(v3(s * (w - 0.13), 0.37, z), 0.37, 0.24);
            }
            self.lamp_glass(s * (w - 0.3), 0.85, d - 0.04, [0.95, 0.95, 0.9]);
            self.lamp_glass(s * (w - 0.12), 1.0, -d, [0.6, 0.05, 0.04]);
            let (a, b) = (s * 0.02, s * (w - 0.22));
            self.k.bx([a.min(b), 0.6, -d - 0.012], [a.max(b), h - 0.35, -d], &white());
            let (a, b) = (s * 0.25, s * (w - 0.35));
            self.k.bx([a.min(b), 1.6, -d - 0.02], [a.max(b), 2.1, -d - 0.01], &glass);
        }
        self.k.soft([-w + 0.1, h - 0.14, d - 2.4], [w - 0.1, h, d - 2.1], 0.04, &blue);
        self.k.soft([-w + 0.1, h - 0.14, -d + 0.05], [w - 0.1, h, -d + 0.25], 0.04, &blue);
        self.k.bx([-w * 0.6, 0.6, d - 0.06], [w * 0.6, 0.8, d + 0.02], &black());
        self.k.bx([-w + 0.1, 0.4, -d - 0.2], [w - 0.1, 0.46, -d], &steel());
    }

    fn fire_engine(&mut self) {
        let (w, d, h) = self.half();
        let (body, glass, blue) = (paint([0.68, 0.05, 0.04]), plain([0.06, 0.08, 0.1], 0.21), plain([0.12, 0.25, 0.9], 0.25));
        self.k.soft([-w, 0.55, d - 2.6], [w, h - 0.35, d], 0.09, &body);
        self.k.bx([-w + 0.12, 1.55, d - 0.02], [w - 0.12, h - 0.55, d + 0.012], &glass);
        self.k.bx([-0.02, 1.5, d], [0.02, h - 0.5, d + 0.02], &body);
        self.k.soft([-w + 0.02, 0.5, d - 0.05], [w - 0.02, 0.85, d + 0.16], 0.04, &white());
        self.k.bx([-w * 0.55, 1.0, d], [w * 0.55, 1.35, d + 0.02], &black());
        self.k.bx([-w, 0.55, -d], [w, h - 0.4, d - 2.65], &body);
        for s in SIDES {
            for (z0, z1) in [(d - 2.4, d - 1.45), (d - 1.25, d - 0.3)] {
                self.decal(s, w, [1.5, h - 0.55], [z0, z1], &glass);
                self.decal(s, w, [0.7, 0.72], [z0 - 0.04, z1 + 0.04], &black());
                self.decal(s, w + 0.015, [1.3, 1.33], [z1 - 0.2, z1 - 0.05], &black());
            }
            // roller shutters
            for i in 0..4 {
                let q = (self.d - 2.8) / 4.0;
                let z = -d + 0.1 + q * i as f32;
                for j in 0..14 {
                    let y = 0.75 + 0.13 * j as f32;
                    if y < h - 0.6 && (i != 1 || y > 1.4) {
                        self.decal(s, w + 0.005, [y, y + 0.115], [z, z + q - 0.1], &steel());
                    }
                }
            }
            self.decal(s, w + 0.01, [1.2, 1.32], [-d, d - 0.1], &paint([0.95, 0.85, 0.2]));
            for z in [-d + 2.0, d - 1.35] {
                self.k.bx([s * (w - 0.17) - 0.17, 0.4, z - 0.58], [s * (w - 0.17) + 0.176, 1.05, z + 0.58], &black());
                self.wheel(v3(s * (w - 0.14), 0.5, z), 0.5, 0.3);
            }
            self.lamp_glass(s * (w - 0.3), 0.98, d + 0.02, [0.95, 0.95, 0.9]);
            self.lamp_glass(s * (w - 0.2), 0.9, -d, [0.7, 0.05, 0.04]);
            self.k.soft([s * (w + 0.12) - 0.1, 1.6, d - 0.05], [s * (w + 0.12) + 0.1, 2.1, d + 0.08], 0.03, &black());
            let (a, b) = (s * 0.1, s * (w - 0.15));
            self.k.soft([a.min(b), h - 0.34, d - 1.52], [a.max(b), h - 0.14, d - 1.18], 0.05, &blue);
        }
        // the ladder on the roof, the pump panel at the back
        for x in [-0.4f32, 0.0, 0.4] {
            self.k.bx([x - 0.03, h - 0.3, -d - 0.1], [x + 0.03, h - 0.2, d - 2.9], &steel());
        }
        for i in 0..((self.d - 2.9) / 0.32) as usize {
            let z = -d + 0.32 * i as f32;
            self.k.bx([-0.4, h - 0.27, z], [0.4, h - 0.23, z + 0.04], &steel());
        }
        self.k.bx([-w + 0.25, 0.8, -d - 0.02], [w - 0.25, h - 0.8, -d], &steel());
        for i in 0..4 {
            let p = v3(-0.6 + 0.4 * i as f32, 1.05, -d - 0.02);
            self.lying(p, p - Vec3::Z, &[(0.07, 0.0), (0.07, 0.1), (0.05, 0.14), (0.0, 0.14)], 10, &brass());
            let g = p + Vec3::Y * 0.7;
            self.lying(g, g - Vec3::Z, &[(0.0, 0.0), (0.08, 0.0), (0.08, 0.03), (0.07, 0.032), (0.0, 0.032)], 14, &white());
        }
    }

    /// A horse-drawn police van, or a steam fire engine.
    fn wagon(&mut self, steam: bool) {
        let (w, d, h) = self.half();
        let (wd, iron, red) = (self.c.wood, self.c.iron, paint([0.55, 0.05, 0.04]));
        for (x, r, z) in [(w - 0.1, 0.62, -d + 0.95), (w - 0.12, 0.45, d - 0.75)] {
            self.rod(v3(-x, r + 0.03, z), v3(x, r + 0.03, z), 0.035, &iron);
            for s in SIDES {
                let c = v3(s * x, r + 0.03, z);
                self.k.tube(&ring(c, Vec3::Z, Vec3::Y, r, 20), 0.035, 5, &red);
                for p in &ring(c, Vec3::Z, Vec3::Y, r, 12)[1..] {
                    self.rod(c, *p, 0.02, &red);
                }
                self.drum(c - Vec3::X * 0.09, c + Vec3::X * 0.09, 0.08, 10, &brass());
            }
        }
        self.k.bx([-w * 0.5, 0.75, -d + 0.2], [w * 0.5, 0.85, d - 0.3], &red);
        self.k.tube(&[v3(0.0, 0.6, d - 0.6), v3(0.0, 0.62, d)], 0.04, 6, &wd);
        self.k.lath(v3(-0.55, 0.98, d - 0.28), v3(0.55, 0.98, d - 0.28), v3(0.0, 0.8, 0.5), 0.35, 0.03, &wd);
        if !steam {
            let c = paint([0.07, 0.1, 0.16]);
            self.k.soft([-w * 0.62, 0.85, -d + 0.15], [w * 0.62, h - 0.05, d - 1.05], 0.04, &c);
            self.k.soft([-w * 0.68, h - 0.08, -d + 0.05], [w * 0.68, h, d - 0.6], 0.03, &black());
            for s in SIDES {
                for i in 0..3 {
                    let z = -d + 0.6 + 0.6 * i as f32;
                    self.decal(s, w * 0.62, [h - 0.65, h - 0.35], [z, z + 0.35], &iron);
                    for q in 0..4 {
                        let p = v3(s * (w * 0.62 + 0.015), h - 0.65, z + 0.05 + 0.08 * q as f32);
                        self.rod(p, p + Vec3::Y * 0.3, 0.007, &steel());
                    }
                }
                self.decal(s, w * 0.62, [1.05, 1.2], [-d + 0.4, d - 1.3], &brass());
            }
            return self.k.soft([-0.6, 1.35, d - 1.05], [0.6, 1.45, d - 0.6], 0.03, &wd);
        }
        // an upright boiler, the pump and the driver's seat
        self.k.turned(v3(0.0, 0.5, -d + 0.95), &[(0.0, 0.0), (0.42, 0.0), (0.42, 1.2), (0.36, 1.32), (0.16, 1.45), (0.16, h - 0.7), (0.22, h - 0.55), (0.14, h - 0.52)], 20, [1.0; 2], &brass());
        for y in [0.7, 1.1, 1.5] {
            self.k.turned(v3(0.0, y, -d + 0.95), &[(0.42, 0.0), (0.44, 0.02), (0.42, 0.04)], 20, [1.0; 2], &iron);
        }
        for x in [-0.2, 0.2] {
            self.drum(v3(x, 0.85, 0.05), v3(x, 1.4, 0.05), 0.13, 14, &brass());
            self.rod(v3(x, 1.4, 0.05), v3(x, 1.62, 0.05), 0.025, &steel());
        }
        self.k.turned(v3(0.0, 0.85, 0.55), &[(0.0, 0.0), (0.18, 0.05), (0.24, 0.3), (0.1, 0.5), (0.0, 0.55)], 14, [1.0; 2], &brass());
        self.k.soft([-0.55, 1.35, d - 1.15], [0.55, 1.42, d - 0.65], 0.02, &wd);
        self.k.bx([-0.5, 0.85, d - 1.1], [0.5, 1.35, d - 0.7], &red);
        for i in 0..4 {
            let x = w * 0.5 + 0.05 + 0.03 * i as f32;
            self.k.tube(&[v3(x, 0.92 + 0.05 * (i % 2) as f32, 0.0), v3(x, 0.92 + 0.05 * (i % 2) as f32, 0.8)], 0.04, 6, &plain([0.3, 0.2, 0.14], 0.8));
        }
    }

    // -------------------------------------------------------------- fire station, dressing room

    /// Open places side by side along a wall; returns the middle of each.
    fn places(&mut self, m: &Mat, bench: &Mat) -> Vec<f32> {
        let (w, d, h) = self.half();
        let n = (self.w / 0.6).round().max(1.0) as usize;
        self.k.bx([-w, 0.0, -d], [w, h, -d + 0.02], m);
        self.k.bx([-w, h - 0.25, -d], [w, h - 0.22, d - 0.1], m);
        self.k.soft([-w, 0.42, -d], [w, 0.46, d - 0.08], 0.01, bench);
        for i in 0..=n {
            let x = -w + (self.w - 0.02) * i as f32 / n as f32;
            self.k.bx([x, 0.0, -d], [x + 0.02, h, d - 0.1], m);
        }
        (0..n).map(|i| -w + self.w * (i as f32 + 0.5) / n as f32).collect()
    }

    fn turnout(&mut self) {
        let (_, d, h) = self.half();
        let old = self.e < 5;
        let m = paint([0.3, 0.32, 0.34]);
        let coat = plain(if old { [0.1, 0.12, 0.2] } else { [0.62, 0.5, 0.28] }, 0.9);
        for (i, c) in self.places(&m, &m).into_iter().enumerate() {
            let (y, z) = (h - 0.3, -d + 0.2);
            self.k.soft([c - 0.19, y - 0.85, z - 0.06], [c + 0.19, y - 0.06, z + 0.06], 0.05, &coat);
            for s in SIDES {
                self.k.lath(v3(c + s * 0.18, y - 0.12, z), v3(c + s * 0.22, y - 0.7, z + 0.03), Vec3::Z, 0.1, 0.1, &coat);
            }
            if !old {
                for q in [h - 0.75, h - 1.05] {
                    self.k.bx([c - 0.192, q, z - 0.05], [c + 0.192, q + 0.05, z + 0.064], &plain([0.9, 0.92, 0.3], 0.4));
                }
            }
            let hat = paint(if old { [0.72, 0.52, 0.2] } else if i % 3 == 0 { [0.9, 0.9, 0.88] } else { [0.85, 0.7, 0.1] });
            self.k.turned(v3(c, h - 0.22, z + 0.02), &[(0.17, 0.0), (0.15, 0.02), (0.12, 0.03), (0.115, 0.1), (0.07, 0.16), (0.0, 0.175)], 14, [1.0, 1.2], &hat);
            for s in SIDES {
                let x = c + s * 0.09;
                self.k.soft([x - 0.055, 0.0, -d + 0.1], [x + 0.055, 0.3, -d + 0.25], 0.03, &black());
                self.k.soft([x - 0.055, 0.0, -d + 0.1], [x + 0.055, 0.1, -d + 0.4], 0.03, &black());
            }
        }
    }

    fn kit_places(&mut self) {
        let (_, d, h) = self.half();
        let (wd, pale, linen) = (self.c.wood, self.c.pale, self.c.linen);
        let shirt = [RED, BLUE, GREEN, [0.9, 0.9, 0.88], YELLOW][self.r.int(0, 4) as usize];
        let number = if shirt[0] > 0.8 { black() } else { white() };
        for c in self.places(&pale, &wd) {
            // shirt, folded towel, boots and a name plate
            self.k.soft([c - 0.17, h - 1.05, -d + 0.05], [c + 0.17, h - 0.4, -d + 0.11], 0.025, &plain(shirt, 0.85));
            for s in SIDES {
                self.k.lath(v3(c + s * 0.14, h - 0.45, -d + 0.08), v3(c + s * 0.27, h - 0.66, -d + 0.08), Vec3::Z, 0.15, 0.05, &plain(shirt, 0.85));
            }
            self.k.bx([c - 0.07, h - 0.85, -d + 0.1], [c + 0.07, h - 0.6, -d + 0.114], &number);
            self.k.soft([c - 0.2, 0.46, -d + 0.15], [c + 0.2, 0.52, d - 0.2], 0.02, &linen);
            for s in SIDES {
                self.k.soft([c + s * 0.08 - 0.05, 0.0, -d + 0.15], [c + s * 0.08 + 0.05, 0.1, -d + 0.42], 0.03, &black());
            }
            self.k.bx([c - 0.12, h - 0.2, d - 0.1], [c + 0.12, h - 0.06, d - 0.095], &white());
        }
    }

    fn rack_frame(&mut self) {
        let (w, d, h) = self.half();
        let m = grey();
        self.k.bx([-w, 0.0, -d], [w, h, -d + 0.02], &m);
        for x in [-w, w - 0.04] {
            self.k.bx([x, 0.0, -d], [x + 0.04, h, -d + 0.08], &m);
        }
    }

    fn breathing(&mut self) {
        let (w, d, h) = self.half();
        self.rack_frame();
        let tank = paint(if self.e < 5 { [0.5, 0.35, 0.2] } else { YELLOW });
        for y in [0.08, h * 0.5] {
            self.k.bx([-w, y, -d], [w, y + 0.04, d - 0.06], &grey());
            for i in 0..5 {
                let x = -w + self.w * (i as f32 + 0.5) / 5.0;
                self.k.turned(v3(x, y + 0.04, -0.05), &[(0.0, 0.0), (0.085, 0.01), (0.085, 0.5), (0.05, 0.57), (0.02, 0.58), (0.03, 0.65)], 12, [1.0; 2], &tank);
                self.k.bx([x - 0.07, y + 0.14, 0.02], [x + 0.07, y + 0.44, 0.06], &black());
                self.k.turned(v3(x, y + 0.42, 0.1), &[(0.0, 0.0), (0.07, 0.03), (0.08, 0.1), (0.05, 0.16), (0.0, 0.17)], 10, [1.0, 0.6], &plain([0.15, 0.17, 0.2], 0.3));
                self.k.tube(&[v3(x, y + 0.45, 0.13), v3(x + 0.1, y + 0.3, 0.1), v3(x + 0.03, y + 0.6, -0.02)], 0.01, 5, &black());
            }
        }
    }

    fn gas(&mut self) {
        let (w, d, h) = self.half();
        self.rack_frame();
        let n = (self.w / 0.34) as usize;
        for i in 0..n {
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            let c = [[0.75, 0.68, 0.1], [0.3, 0.32, 0.34], [0.1, 0.3, 0.2]][self.r.int(0, 2) as usize];
            self.k.turned(v3(x, 0.0, 0.0), &[(0.0, 0.0), (0.13, 0.0), (0.14, 0.03), (0.14, h * 0.75), (0.09, h * 0.86), (0.04, h * 0.88), (0.05, h * 0.9), (0.05, h * 0.99), (0.0, h)], 14, [1.0; 2], &paint(c));
            self.k.tube(&[v3(x, h * 0.93, 0.05), v3(x, h * 1.02, 0.0), v3(x, h * 1.06, -d + 0.05)], 0.008, 5, &steel());
        }
        for y in [0.55, 1.15] {
            self.k.bx([-w, y - 0.03, -d], [w, y + 0.03, -d + 0.1], &grey());
            self.k.tube(&[v3(-w, y, 0.15), v3(w, y, 0.15)], 0.008, 4, &steel());
        }
        self.k.tube(&[v3(-w, h * 1.06, -d + 0.05), v3(w, h * 1.06, -d + 0.05)], 0.018, 6, &paint(YELLOW));
    }

    fn hoses(&mut self) {
        let (w, d, h) = self.half();
        let old = self.e < 5;
        let m = if old { self.c.wood } else { paint([0.3, 0.32, 0.34]) };
        for q in 0..12 {
            let (i, j) = (q % 4, q / 4);
            let y = 0.1 + (h - 0.12) * j as f32 / 3.0;
            if i == 0 {
                self.k.bx([-w, y, -d], [w, y + 0.03, d], &m);
            }
            // a flat roll seen from the front, and its coupling
            let x = -w + self.w * (i as f32 + 0.5) / 4.0;
            let c = [[0.75, 0.12, 0.08], [0.85, 0.7, 0.2], [0.8, 0.76, 0.66]][if old { 2 } else { self.r.int(0, 2) as usize }];
            for t in 0..4 {
                let r = 0.21 - 0.05 * t as f32;
                let p = v3(x, y + 0.245, -0.05);
                self.lying(p, p + Vec3::Z, &[(r - 0.03, 0.0), (r, 0.004), (r, 0.09), (r - 0.03, 0.094)], 18, &plain(shade(c, 1.0 - 0.1 * t as f32), 0.9));
            }
            self.drum(v3(x + 0.19, y + 0.08, -0.02), v3(x + 0.19, y + 0.08, 0.1), 0.035, 8, &brass());
        }
        for x in [-w, w - 0.05] {
            for z in [-d, d - 0.05] {
                self.k.bx([x, 0.0, z], [x + 0.05, h, z + 0.05], &m);
            }
        }
    }

    fn fire_pole(&mut self) {
        self.k.tube(&[Vec3::ZERO, v3(0.0, self.h + 0.3, 0.0)], 0.038, 14, &bright([0.85, 0.68, 0.36], 0.12));
        self.k.turned(Vec3::ZERO, &[(0.0, 0.0), (0.46, 0.0), (0.46, 0.05), (0.4, 0.08), (0.0, 0.08)], 20, [1.0; 2], &plain([0.2, 0.2, 0.22], 0.9));
    }

    fn bell_stand(&mut self) {
        let (w, d, h) = self.half();
        let (wd, dark) = (self.c.wood, self.c.dark);
        self.legs(self.w, self.d, 0.72, 0.06, &dark);
        self.k.soft([-w, 0.72, -d], [w, 0.76, d], 0.01, &wd);
        self.k.bx([-w, 0.76, -d], [w, h, -d + 0.05], &wd);
        let p = v3(0.0, h - 0.4, -d + 0.05);
        self.lying(p, p + Vec3::Z, &[(0.24, 0.0), (0.24, 0.03), (0.17, 0.1), (0.0, 0.13)], 20, &brass());
        self.gauge(v3(-w * 0.65, h - 0.4, -d + 0.05), 0.13);
        self.k.bx([w * 0.5, h - 0.7, -d + 0.05], [w * 0.8, h - 0.2, -d + 0.12], &dark);
        for i in 0..6 {
            let x = -w * 0.8 + 0.2 * i as f32;
            self.k.bx([x, 0.95, -d + 0.05], [x + 0.12, 1.05, -d + 0.06], &brass());
        }
        self.desk_top(v3(0.0, 0.76, 0.05), false);
    }

    // -------------------------------------------------------------- medicine

    fn bed_bay(&mut self, item: &str) {
        let (w, d, h) = self.half();
        let old = (self.w, self.h, self.d);
        (self.w, self.h, self.d) = (0.98, 0.9, 2.1);
        let modern = self.e >= 5;
        let k = self.apart(|f| if modern { f.hospital_bed() } else { f.bed() });
        (self.w, self.h, self.d) = old;
        let (ward, icu) = (item == "ward_bed", item == "icu_bed");
        let bx = if ward { -w + 0.55 } else { 0.0 };
        self.k.place(&k, v3(bx, 0.0, -d + 1.08), 0.0);
        // a locker with water on it
        let lx = bx + 0.78;
        let c = if modern { white() } else { self.c.wood };
        self.k.bx([lx - 0.2, 0.06, -d + 0.02], [lx + 0.2, 0.8, -d + 0.45], &c);
        self.fronts(lx - 0.2, lx + 0.2, 0.08, 0.78, -d + 0.45, 1, 2, true, &c);
        self.k.turned(v3(lx - 0.06, 0.8, -d + 0.2), &[(0.04, 0.0), (0.055, 0.1), (0.04, 0.2), (0.045, 0.22)], 10, [1.0; 2], &clear_glass());
        if ward {
            return;
        }
        if modern {
            // the monitor on its stand
            let a = v3(-0.78, 0.0, -d + 0.3);
            self.rod(a, a + Vec3::Y * 1.5, 0.018, &steel());
            self.k.turned(a, &[(0.0, 0.0), (0.24, 0.02), (0.22, 0.05), (0.02, 0.08)], 5, [1.0; 2], &grey());
            let m = self.apart(|f| f.screen(-0.2, 0.0, 0.2, 0.3, 0.0));
            self.k.place(&m, a + v3(0.0, 1.35, 0.05), 0.35);
            self.k.soft([a.x - 0.12, 0.85, a.z - 0.1], [a.x + 0.12, 1.1, a.z + 0.1], 0.02, &white());
            self.k.tube(&[a + v3(0.05, 1.0, 0.1), v3(-0.6, 0.75, -d + 0.8), v3(-0.35, 0.72, -d + 1.0)], 0.006, 4, &plain([0.5, 0.7, 0.8], 0.4));
        }
        if icu {
            // a ventilator and a column of pumps
            let x = w - 0.4;
            self.k.soft([x - 0.2, 0.1, -d + 0.1], [x + 0.2, 1.1, -d + 0.55], 0.03, &white());
            self.screen(x - 0.2, 1.12, x + 0.2, 1.42, -d + 0.4);
            self.k.tube(&[v3(x - 0.05, 0.95, -d + 0.55), v3(0.75, 1.15, -d + 0.8), v3(0.2, 0.85, -d + 0.45)], 0.018, 6, &plain([0.6, 0.75, 0.85], 0.4));
            let x = -w + 0.2;
            for i in 0..4 {
                let y = 0.8 + 0.17 * i as f32;
                self.k.soft([x - 0.13, y, -d + 0.12], [x + 0.13, y + 0.15, -d + 0.3], 0.012, &grey());
                self.k.bx([x - 0.09, y + 0.06, -d + 0.3], [x + 0.04, y + 0.12, -d + 0.303], &plain([0.2, 0.8, 0.5], 0.3));
            }
            return self.rod(v3(x, 0.0, -d + 0.2), v3(x, 1.9, -d + 0.2), 0.016, &steel());
        }
        // curtains on a rail round the bay
        let cl = plain([[0.55, 0.72, 0.76], [0.78, 0.74, 0.6], [0.6, 0.7, 0.6]][self.r.int(0, 2) as usize], 0.95);
        self.k.tube(&[v3(-w, h, -d), v3(-w, h, d), v3(w, h, d), v3(w, h, -d)], 0.014, 6, &steel());
        self.k.drape(w - 0.75, w, d, h - 0.02, 0.35, 0.07, &cl);
        let k = self.apart(|f| f.k.drape(-0.9, 0.9, 0.0, h - 0.02, 0.35, 0.07, &cl));
        self.k.place(&k, v3(-w, 0.0, -0.1), FRAC_PI_2);
    }

    fn drip(&mut self) {
        let h = self.h;
        for i in 0..5 {
            let (s, c) = (i as f32 / 5.0 * TAU).sin_cos();
            let p = v3(c * 0.21, 0.05, s * 0.21);
            self.k.lath(v3(0.0, 0.1, 0.0), p, Vec3::Y, 0.025, 0.02, &steel());
            self.k.turned(p - Vec3::Y * 0.05, &[(0.0, 0.0), (0.025, 0.01), (0.025, 0.04), (0.0, 0.05)], 6, [0.5, 1.0], &black());
        }
        self.rod(v3(0.0, 0.08, 0.0), v3(0.0, h, 0.0), 0.012, &steel());
        self.k.tube(&[v3(-0.12, h - 0.03, 0.0), v3(-0.1, h, 0.0), v3(0.1, h, 0.0), v3(0.12, h - 0.03, 0.0)], 0.006, 5, &steel());
        self.k.soft([0.05, h - 0.33, -0.03], [0.17, h - 0.04, 0.03], 0.02, &plain([0.85, 0.92, 0.95], 0.21));
        self.k.tube(&[v3(0.11, h - 0.33, 0.0), v3(0.13, h * 0.6, 0.05), v3(0.02, h * 0.55, 0.1)], 0.003, 4, &plain([0.8, 0.88, 0.92], 0.3));
        if self.e >= 5 {
            self.k.soft([-0.08, h * 0.58, 0.01], [0.08, h * 0.7, 0.12], 0.015, &white());
        }
    }

    fn casters(&mut self) {
        let (w, d, _) = self.half();
        for q in 0..4 {
            let p = v3(SIDES[q % 2] * (w - 0.05), 0.0, SIDES[q / 2] * (d - 0.05));
            self.k.turned(p, &[(0.0, 0.0), (0.045, 0.02), (0.045, 0.07), (0.0, 0.1)], 8, [0.4, 1.0], &black());
        }
    }

    fn crash_cart(&mut self) {
        let (w, d, h) = self.half();
        self.casters();
        let c = if self.e < 5 { white() } else { paint(RED) };
        self.k.soft([-w, 0.1, -d], [w, h - 0.12, d - 0.03], 0.015, &c);
        self.fronts(-w + 0.02, w - 0.02, 0.13, h - 0.14, d - 0.03, 1, 5, true, &c);
        self.k.bx([-w - 0.02, h - 0.12, -d], [w + 0.02, h - 0.09, d], &white());
        if self.e >= 5 {
            self.k.soft([-w * 0.8, h - 0.09, -d + 0.05], [0.0, h + 0.14, d * 0.4], 0.02, &grey());
            self.screen(-w * 0.72, h - 0.02, -w * 0.12, h + 0.1, d * 0.4 + 0.02);
        }
    }

    fn instruments(&mut self) {
        let (w, d, h) = self.half();
        self.casters();
        let m = steel();
        for q in 0..4 {
            let (x, z) = (SIDES[q % 2] * (w - 0.05), SIDES[q / 2] * (d - 0.05));
            self.rod(v3(x, 0.08, z), v3(x, h - 0.04, z), 0.012, &m);
        }
        self.k.bx([-w, 0.25, -d], [w, 0.27, d], &m);
        self.k.bx([-w, h - 0.05, -d], [w, h - 0.03, d], &m);
        self.k.bx([-w + 0.02, h - 0.03, -d + 0.02], [w - 0.02, h - 0.022, d - 0.02], &plain([0.25, 0.5, 0.48], 0.95));
        for i in 0..((self.w - 0.35) / 0.08) as usize {
            let (x, l) = (-w + 0.08 + 0.08 * i as f32, self.r.range([0.1, 0.18]));
            self.k.lath(v3(x, h - 0.018, -l * 0.8), v3(x + 0.01, h - 0.018, l * 0.6), Vec3::Y, 0.012, 0.006, &m);
        }
        self.k.turned(v3(w - 0.14, h - 0.022, -0.08), &[(0.05, 0.0), (0.1, 0.07), (0.095, 0.07), (0.0, 0.01)], 14, [1.0; 2], &m);
    }

    fn book_trolley(&mut self) {
        let (w, d, h) = self.half();
        self.casters();
        let c = if self.e < 5 { self.c.wood } else { paint([0.3, 0.42, 0.5]) };
        for x in [-w, w - 0.025] {
            self.k.bx([x, 0.08, -d], [x + 0.025, h, d], &c);
        }
        for j in 0..3 {
            let y = 0.14 + 0.33 * j as f32;
            self.k.bx([-w, y, -d], [w, y + 0.02, d], &c);
            self.books(-w + 0.04, w - 0.04, y + 0.02, -d + 0.05, d - 0.12, 0.27);
        }
    }

    fn gurney(&mut self) {
        let (w, d, h) = self.half();
        let linen = self.c.linen;
        for q in 0..4 {
            let (x, s) = (SIDES[q % 2] * (w - 0.3), SIDES[q / 2]);
            self.k.turned(v3(x, 0.0, s * (d - 0.1)), &[(0.0, 0.0), (0.07, 0.02), (0.07, 0.12), (0.0, 0.14)], 10, [1.0, 0.35], &black());
            self.k.lath(v3(x, 0.12, s * (d - 0.1)), v3(-x * 0.4, h - 0.3, s * (d - 0.1)), Vec3::Z, 0.035, 0.025, &steel());
        }
        self.k.bx([-w, h - 0.3, -d + 0.04], [w, h - 0.26, d - 0.04], &steel());
        self.k.soft([-w + 0.02, h - 0.26, -d + 0.05], [w - 0.02, h - 0.15, d - 0.05], 0.03, &plain([0.15, 0.2, 0.3], 0.6));
        self.k.soft([-w + 0.05, h - 0.17, -d + 0.03], [w - 0.45, h - 0.13, d - 0.03], 0.018, &linen);
        self.k.soft([w - 0.45, h - 0.16, -d + 0.15], [w - 0.08, h - 0.05, d - 0.15], 0.04, &linen);
        for s in SIDES {
            let z = s * d;
            self.k.tube(&[v3(-w * 0.5, h - 0.28, z), v3(-w * 0.45, h + 0.05, z), v3(w * 0.4, h + 0.05, z), v3(w * 0.45, h - 0.28, z)], 0.012, 6, &steel());
        }
    }

    fn wheelchair(&mut self) {
        let (w, d, h) = self.half();
        let m = steel();
        self.k.soft([-w + 0.1, 0.45, -d + 0.32], [w - 0.1, 0.5, d - 0.3], 0.02, &black());
        self.k.lath(v3(-w + 0.1, 0.7, -d + 0.27), v3(w - 0.1, 0.7, -d + 0.27), v3(0.0, 0.12, 1.0), 0.42, 0.02, &black());
        for s in SIDES {
            let c = v3(s * (w - 0.03), 0.3, -d + 0.42);
            self.k.tube(&ring(c, Vec3::Z, Vec3::Y, 0.29, 22), 0.014, 5, &black());
            self.k.tube(&ring(c + Vec3::X * s * 0.02, Vec3::Z, Vec3::Y, 0.25, 18), 0.007, 4, &m);
            for p in &ring(c, Vec3::Z, Vec3::Y, 0.28, 10)[1..] {
                self.rod(c, *p, 0.003, &m);
            }
            let x = s * (w - 0.1);
            self.k.turned(v3(x, 0.0, d - 0.35), &[(0.0, 0.0), (0.07, 0.02), (0.07, 0.12), (0.0, 0.14)], 10, [0.3, 1.0], &black());
            self.k.tube(&[v3(x, h, -d + 0.02), v3(x, h - 0.03, -d + 0.22), v3(x, 0.45, -d + 0.32), v3(x, 0.45, d - 0.3), v3(x, 0.12, d - 0.12)], 0.013, 6, &m);
            self.k.soft([x - 0.03, 0.68, -d + 0.35], [x + 0.03, 0.71, d - 0.35], 0.012, &black());
            self.k.bx([s * 0.12 - 0.09, 0.1, d - 0.18], [s * 0.12 + 0.09, 0.12, d], &black());
        }
    }

    fn theatre_table(&mut self) {
        let h = self.h;
        let (pad, m) = (plain([0.1, 0.11, 0.13], 0.5), steel());
        self.k.soft([-0.22, 0.0, -0.45], [0.22, 0.12, 0.45], 0.03, &m);
        self.k.bx([-0.12, 0.12, -0.15], [0.12, 0.8, 0.15], &m);
        self.k.bx([-0.26, 0.8, -0.95], [0.26, 0.86, 0.95], &m);
        for (a, b) in [(-0.98, -0.62), (-0.6, 0.2), (0.22, 0.98)] {
            self.k.soft([-0.27, 0.86, a], [0.27, 0.94, b], 0.03, &pad);
        }
        self.k.soft([-0.4, 0.93, -0.5], [0.4, 0.955, 0.95], 0.01, &plain([0.2, 0.46, 0.45], 0.95));
        self.k.lath(v3(0.26, 0.88, -0.45), v3(0.8, 0.88, -0.5), Vec3::Y, 0.14, 0.05, &pad);
        if self.e < 5 {
            let c = v3(0.0, h - 0.45, 0.0);
            self.k.tube(&[c + Vec3::Y, c + Vec3::Y * 0.18], 0.015, 6, &brass());
            return self.k.turned(c, &[(0.3, 0.0), (0.12, 0.16), (0.04, 0.2)], 18, [1.0; 2], &white());
        }
        // the lamp on two arms from the ceiling, and a screen on the third
        let a = v3(0.55, h + 0.35, 0.0);
        self.k.tube(&[a + Vec3::Y * 0.3, a, v3(0.1, h + 0.25, 0.1), v3(0.0, h - 0.3, 0.1)], 0.03, 8, &white());
        let l = v3(0.0, h - 0.45, 0.1);
        self.k.turned(l, &[(0.0, 0.0), (0.36, 0.01), (0.38, 0.05), (0.3, 0.11), (0.0, 0.14)], 24, [1.0; 2], &white());
        for p in &ring(l - Vec3::Y * 0.006, Vec3::X, Vec3::Z, 0.23, 7)[1..] {
            self.k.turned(*p, &[(0.0, 0.0), (0.075, 0.004)], 10, [1.0; 2], &plain([1.0, 0.98, 0.92], 0.6));
        }
        self.k.tube(&[a, v3(0.75, h + 0.2, -0.6), v3(0.75, h - 0.5, -0.78)], 0.025, 8, &white());
        let k = self.apart(|f| f.screen(-0.3, 0.0, 0.3, 0.36, 0.0));
        self.k.place(&k, v3(0.75, h - 0.85, -0.75), -0.6);
    }

    fn anaesthetic(&mut self) {
        let (w, d, h) = self.half();
        if self.e < 5 {
            let k = self.part("instrument_trolley", self.w, 0.95, self.d);
            self.k.place(&k, Vec3::ZERO, 0.0);
            return self.drum(v3(-0.1, 0.95, 0.0), v3(-0.1, 1.19, 0.0), 0.07, 12, &clear_glass());
        }
        self.casters();
        self.k.soft([-w, 0.1, -d], [w, 0.85, d - 0.05], 0.03, &white());
        self.fronts(-w + 0.03, w - 0.03, 0.15, 0.6, d - 0.05, 1, 3, true, &white());
        self.k.bx([-w, 0.85, -d], [w, 0.88, d], &grey());
        self.k.bx([-w, 0.88, -d], [w, h - 0.35, -d + 0.2], &white());
        self.screen(-w + 0.03, h - 0.4, 0.02, h - 0.08, -d + 0.3);
        self.screen(0.06, h - 0.35, w - 0.02, h, -d + 0.27);
        for (i, c) in [[0.85, 0.75, 0.1], [0.45, 0.2, 0.5], [0.1, 0.4, 0.7]].into_iter().enumerate() {
            self.k.turned(v3(-w + 0.15 + 0.17 * i as f32, 0.88, -d + 0.27), &[(0.05, 0.0), (0.05, 0.17), (0.035, 0.2), (0.0, 0.22)], 10, [1.0; 2], &plain(c, 0.4));
        }
        self.k.turned(v3(w - 0.12, 0.88, 0.08), &[(0.07, 0.0), (0.07, 0.24), (0.0, 0.25)], 12, [1.0; 2], &clear_glass());
        for s in [0.0, 0.06] {
            self.k.tube(&[v3(w - 0.12, 1.0, 0.1 + s), v3(w + 0.03, 0.75, 0.3), v3(w - 0.05, 0.95, 0.4 + s)], 0.016, 6, &plain([0.55, 0.72, 0.85], 0.5));
        }
    }

    fn scrub(&mut self) {
        let (w, d, h) = self.half();
        let m = if self.e < 5 { self.c.china } else { steel() };
        self.k.bx([-w, 0.75, -d], [w, h, -d + 0.02], &m);
        self.k.bx([-w, 0.72, -d], [w, 0.76, d], &m);
        self.k.bx([-w, 0.76, d - 0.02], [w, 1.02, d], &m);
        for x in [-w, w - 0.02] {
            self.k.bx([x, 0.76, -d + 0.02], [x + 0.02, 1.02, d - 0.02], &m);
        }
        let n = (self.w / 0.6) as usize;
        for i in 0..n {
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            self.k.tube(&[v3(x, 1.22, -d + 0.02), v3(x, 1.28, -d + 0.2), v3(x, 1.14, -d + 0.26)], 0.013, 6, &steel());
            self.rod(v3(x + 0.12, 1.2, -d + 0.02), v3(x + 0.12, 1.2, -d + 0.2), 0.01, &steel());
            self.k.soft([x - 0.2, 1.15, -d + 0.02], [x - 0.12, 1.32, -d + 0.1], 0.015, &white());
            self.k.bx([x - 0.02, 0.0, -d], [x + 0.02, 0.72, -d + 0.05], &steel());
        }
    }

    fn xray(&mut self) {
        let (w, d, h) = self.half();
        let (m, linen) = (if self.e < 5 { self.c.wood } else { white() }, self.c.linen);
        self.k.soft([-w + 0.1, 0.35, -0.3], [w - 0.1, 0.62, 0.3], 0.03, &m);
        self.k.bx([-0.35, 0.0, -0.25], [0.35, 0.35, 0.25], &grey());
        self.k.soft([-w + 0.02, 0.66, -0.36], [w - 0.02, 0.72, 0.36], 0.02, &plain([0.2, 0.22, 0.25], 0.5));
        self.k.soft([-w + 0.1, 0.72, -0.2], [-w + 0.42, 0.79, 0.2], 0.03, &linen);
        // the tube on its column, over the table
        let x = w * 0.2 + 0.09;
        self.k.bx([x - 0.09, 0.0, -d], [x + 0.09, h, -d + 0.16], &steel());
        self.k.tube(&[v3(x, h - 0.6, -d + 0.1), v3(x, h - 0.6, 0.0)], 0.05, 8, &m);
        self.k.soft([x - 0.21, h - 0.75, -0.2], [x + 0.21, h - 0.45, 0.2], 0.05, &m);
        self.k.turned(v3(x, h - 0.95, 0.0), &[(0.15, 0.0), (0.12, 0.2)], 4, [1.0; 2], &black());
        self.k.bx([x - 0.09, h - 0.72, 0.2], [x + 0.09, h - 0.55, 0.215], &black());
        self.k.tube(&[v3(x, h - 0.45, -0.1), v3(w * 0.5, h, -0.4), v3(w * 0.6, h + 0.2, -d + 0.1)], 0.02, 6, &black());
        // the upright stand for chests
        self.k.bx([-w, 1.0, -d], [-w + 0.5, 1.9, -d + 0.08], &m);
        self.k.bx([-w + 0.05, 1.3, -d + 0.08], [-w + 0.45, 1.75, -d + 0.1], &black());
        self.k.bx([-w + 0.2, 0.0, -d], [-w + 0.3, 1.0, -d + 0.06], &grey());
    }

    fn scanner(&mut self, mri: bool) {
        let (w, d, h) = self.half();
        let (body, bore, lip) = (plain([0.92, 0.93, 0.94], 0.3), plain([0.8, 0.83, 0.86], 0.4), plain([0.55, 0.68, 0.78], 0.35));
        let linen = self.c.linen;
        let (c, r) = (1.0, if mri { 0.34 } else { 0.4 });
        let (z0, z1) = (-d + 0.1, if mri { -d + 1.9 } else { -d + 1.05 });
        let n = 32;
        // a rounded square ring: hull, bore, and two faces with a lip
        let out = |t: f32, z: f32| {
            let (s, co) = t.sin_cos();
            let k = 1.0 / (s.powi(4) + co.powi(4)).powf(0.25);
            v3(co * k * (w - 0.02), h * 0.5 + s * k * h * 0.5, z)
        };
        let inn = |t: f32, z: f32, k: f32| v3(t.cos() * r * k, c + t.sin() * r * k, z);
        for i in 0..n {
            let (a, b) = (i as f32 / n as f32 * TAU, (i + 1) as f32 / n as f32 * TAU);
            let m = (a + b) * 0.5;
            let u = v3(m.cos(), m.sin(), 0.0);
            let uv = [[0.0; 2]; 4];
            self.k.quad_uv([out(a, z0), out(b, z0), out(b, z1), out(a, z1)], uv, u, &body, [1.0; 4]);
            self.k.quad_uv([inn(a, z0, 1.0), inn(b, z0, 1.0), inn(b, z1 - 0.12, 1.0), inn(a, z1 - 0.12, 1.0)], uv, -u, &bore, [0.7; 4]);
            for (z, s, zi) in [(z1, 1.0, z1 - 0.12), (z0, -1.0, z0)] {
                self.k.quad_uv([out(a, z), out(b, z), inn(b, z, 1.35), inn(a, z, 1.35)], uv, Vec3::Z * s, &body, [1.0; 4]);
                self.k.quad_uv([inn(a, z, 1.35), inn(b, z, 1.35), inn(b, zi, 1.0), inn(a, zi, 1.0)], uv, (Vec3::Z * s - u * 0.6).normalize(), &lip, [1.0; 4]);
            }
        }
        self.k.bx([-w * 0.9, 0.0, z0 + 0.03], [w * 0.9, 0.12, z1 - 0.03], &grey());
        // the couch
        self.k.soft([-0.24, 0.0, z1 + 0.35], [0.24, 0.62, d - 0.5], 0.05, &body);
        self.k.soft([-0.26, 0.66, z0 + 0.6], [0.26, 0.74, d - 0.02], 0.03, &body);
        self.k.soft([-0.23, 0.74, z1 - 0.2], [0.23, 0.8, d - 0.05], 0.025, &plain([0.2, 0.3, 0.42], 0.6));
        self.k.soft([-0.16, 0.8, z1 - 0.1], [0.16, 0.87, z1 + 0.22], 0.03, &linen);
        for s in SIDES {
            self.screen(s * w * 0.78 - 0.11, 1.2, s * w * 0.78 + 0.11, 1.42, z1 + 0.012);
        }
    }

    fn mortuary(&mut self) {
        let (w, d, h) = self.half();
        self.k.bx([-w, 0.0, -d], [w, h, d - 0.05], &steel());
        for q in 0..9 {
            let (i, j) = ((q % 3) as f32, (q / 3) as f32);
            let (x0, x1) = (-w + self.w * i / 3.0 + 0.02, -w + self.w * (i + 1.0) / 3.0 - 0.02);
            let (y0, y1) = (0.115 + (h - 0.15) * j / 3.0, 0.085 + (h - 0.15) * (j + 1.0) / 3.0);
            let y = (y0 + y1) * 0.5;
            self.k.soft([x0, y0, d - 0.06], [x1, y1, d - 0.01], 0.015, &plain([0.8, 0.82, 0.83], 0.35));
            self.k.bx([x1 - 0.14, y - 0.02, d - 0.01], [x1 - 0.03, y + 0.02, d + 0.03], &black());
            self.k.bx([x0 + 0.05, y1 - 0.12, d - 0.01], [x0 + 0.2, y1 - 0.05, d - 0.006], &white());
        }
    }

    fn slab(&mut self) {
        let (w, d, h) = self.half();
        let m = steel();
        self.k.bx([-w * 0.45, 0.0, -d * 0.4], [w * 0.45, h - 0.15, d * 0.4], &m);
        self.k.bx([-w, h - 0.15, -d], [w, h - 0.1, d], &m);
        for (a, b, c, e) in [(-w, -w + 0.03, -d, d), (w - 0.03, w, -d, d), (-w + 0.03, w - 0.03, -d, -d + 0.03), (-w + 0.03, w - 0.03, d - 0.03, d)] {
            self.k.bx([a, h - 0.1, c], [b, h, e], &m);
        }
        for i in 0..9 {
            let z = -d + 0.5 + 0.19 * i as f32;
            self.k.bx([-w + 0.08, h - 0.1, z], [w - 0.08, h - 0.07, z + 0.12], &m);
        }
        self.k.tube(&[v3(w * 0.5, h - 0.1, -d + 0.15), v3(w * 0.5, h + 0.35, -d + 0.15), v3(w * 0.3, h + 0.35, -d + 0.4)], 0.014, 6, &m);
    }

    fn massage(&mut self) {
        let (w, d, h) = self.half();
        let (wd, linen, pad) = (self.c.wood, self.c.linen, plain([0.18, 0.3, 0.42], 0.55));
        for q in 0..4 {
            let (x, z) = (SIDES[q % 2] * (w - 0.15), SIDES[q / 2] * (d - 0.06));
            self.k.lath(v3(x, 0.0, z), v3(x * 0.8, h - 0.1, z), Vec3::Z, 0.05, 0.04, &wd);
        }
        self.k.soft([-w, h - 0.12, -d], [w - 0.32, h, d], 0.03, &pad);
        self.k.soft([w - 0.3, h - 0.1, -d + 0.16], [w, h, d - 0.16], 0.03, &pad);
        self.k.soft([-w + 0.05, h - 0.01, -d + 0.05], [-w + 0.5, h + 0.06, d - 0.05], 0.02, &linen);
    }

    fn incubator(&mut self) {
        let (w, d, h) = self.half();
        self.casters();
        self.rod(v3(0.0, 0.85, -d + 0.05), v3(0.0, h, -d + 0.05), 0.02, &grey());
        let linen = self.c.linen;
        self.k.soft([-w, 0.12, -d], [w, 0.85, d], 0.03, &white());
        self.fronts(-w + 0.04, w - 0.04, 0.2, 0.7, d, 2, 1, false, &white());
        self.k.soft([-w + 0.05, 0.86, -d + 0.06], [w - 0.05, 0.93, d - 0.06], 0.02, &linen);
        self.k.soft([-0.14, 0.93, -0.08], [0.16, 1.02, 0.08], 0.04, &plain([0.75, 0.85, 0.9], 0.95));
        self.k.soft([-w + 0.02, 0.86, -d + 0.03], [w - 0.02, h - 0.12, d - 0.03], 0.05, &clear_glass());
        for x in [-0.2f32, 0.2] {
            let p = v3(x, 1.08, d - 0.03);
            self.lying(p, p + Vec3::Z, &[(0.085, 0.0), (0.095, 0.01), (0.085, 0.02)], 16, &grey());
        }
        self.screen(-0.16, h - 0.12, 0.16, h + 0.08, -d + 0.1);
    }

    fn cots(&mut self) {
        let (w, d, _) = self.half();
        let (m, linen) = (if self.e < 5 { self.c.iron } else { white() }, self.c.linen);
        let n = (self.w / 0.6) as usize;
        for i in 0..n {
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            self.k.bx([x - 0.22, 0.1, -d + 0.04], [x + 0.22, 0.66, d - 0.06], &m);
            for (a, b) in [(-0.18, -d + 0.08), (0.18, -d + 0.08), (-0.18, d - 0.1), (0.18, d - 0.1)] {
                self.k.turned(v3(x + a, 0.0, b), &[(0.0, 0.0), (0.03, 0.01), (0.03, 0.05), (0.012, 0.06), (0.012, 0.11)], 8, [1.0; 2], &black());
            }
            self.k.soft([x - 0.2, 0.68, -d + 0.06], [x + 0.2, 0.76, d - 0.08], 0.02, &linen);
            for (a, b, c, e) in [(-0.23, -0.215, -d + 0.03, d - 0.04), (0.215, 0.23, -d + 0.03, d - 0.04), (-0.215, 0.215, -d + 0.03, -d + 0.045), (-0.215, 0.215, d - 0.055, d - 0.04)] {
                self.k.bx([x + a, 0.66, c], [x + b, 0.92, e], &clear_glass());
            }
            if self.r.chance(0.7) {
                let c = [[0.85, 0.65, 0.7], [0.62, 0.75, 0.88], [0.9, 0.86, 0.7]][self.r.int(0, 2) as usize];
                self.k.soft([x - 0.09, 0.76, -0.16], [x + 0.09, 0.87, 0.24], 0.05, &plain(c, 0.95));
                self.k.turned(v3(x, 0.77, -0.22), &[(0.0, 0.0), (0.055, 0.04), (0.05, 0.09), (0.0, 0.12)], 10, [1.0; 2], &plain([0.85, 0.64, 0.52], 0.7));
            }
        }
    }

    fn dentist(&mut self) {
        let (w, _, h) = self.half();
        let china = self.c.china;
        let c = plain(if self.e < 5 { [0.4, 0.12, 0.1] } else { [0.25, 0.48, 0.55] }, 0.45);
        self.k.turned(v3(0.0, 0.0, 0.1), &[(0.0, 0.0), (0.36, 0.0), (0.33, 0.05), (0.1, 0.09), (0.1, 0.43)], 20, [1.0; 2], &white());
        self.k.soft([-0.27, 0.42, -0.2], [0.27, 0.54, 0.45], 0.05, &c);
        for (a, b, t) in [([0.5, -0.15], [0.95, -0.75], 0.5), ([0.98, -0.78], [1.08, -0.98], 0.26), ([0.48, 0.42], [0.28, 0.95], 0.4)] {
            let (a, b) = (v3(0.0, a[0], a[1]), v3(0.0, b[0], b[1]));
            let n = (b - a).cross(Vec3::X).normalize_or_zero();
            self.k.lath(a, b, n, t, 0.09, &c);
        }
        for s in SIDES {
            self.k.soft([s * 0.3 - 0.04, 0.68, -0.4], [s * 0.3 + 0.04, 0.73, 0.1], 0.02, &c);
        }
        // the unit: lamp on an arm, instrument tray, spittoon
        let p = v3(-w + 0.2, 0.0, -0.3);
        self.k.turned(p, &[(0.2, 0.0), (0.18, 0.05), (0.05, 0.08)], 14, [1.0; 2], &white());
        self.k.tube(&[p, p + Vec3::Y * (h - 0.2), v3(-0.3, h, -0.35), v3(0.0, h - 0.12, -0.5)], 0.025, 8, &white());
        self.k.soft([-0.18, h - 0.25, -0.6], [0.18, h - 0.13, -0.4], 0.03, &white());
        self.k.bx([-0.14, h - 0.256, -0.57], [0.14, h - 0.25, -0.43], &plain([1.0, 0.98, 0.9], 0.5));
        self.k.tube(&[p + Vec3::Y * 0.9, v3(-0.4, 0.96, 0.0)], 0.02, 6, &white());
        self.k.soft([-0.6, 0.95, -0.12], [-0.33, 1.0, 0.18], 0.015, &white());
        for i in 0..4 {
            let x = -0.56 + 0.06 * i as f32;
            self.rod(v3(x, 1.0, 0.0), v3(x, 1.16, 0.04), 0.008, &steel());
        }
        self.k.turned(p + v3(0.05, 0.72, 0.25), &[(0.03, 0.0), (0.12, 0.06), (0.115, 0.06), (0.0, 0.02)], 14, [1.0; 2], &china);
        self.rod(p + v3(0.0, 0.7, 0.0), p + v3(0.05, 0.72, 0.25), 0.02, &white());
    }

    fn laundry(&mut self) {
        let (w, d, h) = self.half();
        if self.e < 5 {
            // a copper and a mangle
            let (pale, iron) = (self.c.pale, self.c.iron);
            self.k.turned(v3(-w * 0.35, 0.0, 0.0), &[(0.0, 0.0), (0.36, 0.0), (0.38, 0.75), (0.34, 0.85), (0.32, 0.84), (0.3, 0.7), (0.0, 0.68)], 18, [1.0; 2], &bright([0.72, 0.4, 0.24], 0.35));
            for y in [1.0, 1.12] {
                self.drum(v3(0.12, y, 0.0), v3(w - 0.03, y, 0.0), 0.055, 12, &pale);
            }
            for x in [0.1, w - 0.03] {
                self.k.bx([x - 0.03, 0.0, -0.06], [x + 0.03, 1.25, 0.06], &iron);
            }
            return;
        }
        self.k.soft([-w, 0.05, -d], [w, h, d - 0.08], 0.02, &steel());
        self.feet(0.06);
        self.k.bx([-w + 0.05, h - 0.32, d - 0.08], [w - 0.05, h - 0.06, d - 0.06], &grey());
        self.screen(w * 0.15, h - 0.28, w * 0.75, h - 0.1, d - 0.05);
        let c = v3(0.0, h * 0.45, d - 0.09);
        self.lying(c, c + Vec3::Z, &[(0.42, 0.0), (0.42, 0.06), (0.36, 0.1), (0.33, 0.08)], 28, &steel());
        self.lying(c + Vec3::Z * 0.03, c + Vec3::Z, &[(0.34, 0.0), (0.33, 0.03), (0.2, 0.05), (0.0, 0.055)], 24, &plain([0.12, 0.15, 0.18], 0.21));
        self.k.bx([0.36, h * 0.42, d - 0.02], [0.46, h * 0.5, d + 0.02], &black());
    }

    fn ice_bath(&mut self) {
        let (w, d, h) = self.half();
        self.feet(0.06);
        let m = steel();
        self.k.bx([-w, 0.05, -d], [w, 0.12, d], &m);
        for (a, b, c, e) in [(-w, w, -d, -d + 0.05), (-w, w, d - 0.05, d), (-w, -w + 0.05, -d + 0.05, d - 0.05), (w - 0.05, w, -d + 0.05, d - 0.05)] {
            self.k.soft([a, 0.05, c], [b, h, e], 0.015, &m);
        }
        self.k.bx([-w + 0.05, h - 0.2, -d + 0.05], [w - 0.05, h - 0.15, d - 0.05], &plain([0.35, 0.6, 0.68], 0.21));
        for _ in 0..18 {
            let (x, z) = (self.r.range([-w + 0.1, w - 0.16]), self.r.range([-d + 0.1, d - 0.16]));
            self.k.soft([x, h - 0.17, z], [x + 0.06, h - 0.12, z + 0.06], 0.012, &plain([0.88, 0.94, 0.97], 0.25));
        }
    }

    // -------------------------------------------------------------- school and laboratory

    /// A flask, a rack of tubes, a microscope or a beaker.
    fn lab_glass(&mut self, x: f32, y: f32, z: f32) {
        let c = plain([[0.2, 0.5, 0.75], [0.75, 0.25, 0.2], [0.85, 0.75, 0.2], [0.3, 0.65, 0.35]][self.r.int(0, 3) as usize], 0.21);
        match self.r.int(0, 3) {
            0 => {
                self.k.turned(v3(x, y, z), &[(0.0, 0.0), (0.055, 0.003), (0.035, 0.06), (0.0, 0.06)], 12, [1.0; 2], &c);
                self.k.turned(v3(x, y, z), &[(0.06, 0.0), (0.018, 0.12), (0.018, 0.17), (0.022, 0.175)], 12, [1.0; 2], &clear_glass());
            }
            1 => {
                let wd = self.c.pale;
                for q in [0.0, 0.09] {
                    self.k.bx([x - 0.09, y + q, z - 0.03], [x + 0.09, y + q + 0.012, z + 0.03], &wd);
                }
                for i in 0..5 {
                    self.k.turned(v3(x - 0.07 + 0.035 * i as f32, y + 0.02, z), &[(0.0, 0.0), (0.009, 0.01), (0.009, 0.14)], 7, [1.0; 2], &if i % 2 == 0 { c } else { clear_glass() });
                }
            }
            2 => {
                self.k.soft([x - 0.07, y, z - 0.1], [x + 0.07, y + 0.03, z + 0.09], 0.01, &black());
                self.k.lath(v3(x, y + 0.03, z - 0.08), v3(x, y + 0.27, z - 0.06), Vec3::X, 0.05, 0.035, &white());
                self.k.bx([x - 0.05, y + 0.11, z - 0.06], [x + 0.05, y + 0.125, z + 0.05], &black());
                self.k.tube(&[v3(x, y + 0.15, z), v3(x, y + 0.27, z), v3(x, y + 0.36, z + 0.06)], 0.02, 8, &black());
            }
            _ => {
                self.k.turned(v3(x, y, z), &[(0.0, 0.004), (0.042, 0.004), (0.042, 0.06), (0.0, 0.06)], 12, [1.0; 2], &c);
                self.k.turned(v3(x, y, z), &[(0.0, 0.0), (0.045, 0.0), (0.045, 0.11), (0.048, 0.12)], 12, [1.0; 2], &clear_glass());
            }
        }
    }

    fn lab_bench(&mut self) {
        let (w, d, h) = self.half();
        let front = if self.e < 5 { self.c.wood } else { [white(), self.c.pale, plain([0.36, 0.48, 0.55], 0.5)][self.r.int(0, 2) as usize] };
        let n = (self.w / 0.6).round() as usize;
        self.k.bx([-w, 0.1, -d], [w, 0.86, d - 0.05], &front);
        self.k.bx([-w, 0.0, -d], [w, 0.1, d - 0.12], &black());
        self.fronts(-w, w, 0.12, 0.62, d - 0.05, n, 1, false, &front);
        self.fronts(-w, w, 0.63, 0.85, d - 0.05, n, 1, true, &front);
        self.k.bx([-w, 0.86, -d], [w, 0.9, d], &black());
        for x in [-w + 0.02, 0.0, w - 0.02] {
            self.k.bx([x - 0.015, 0.9, -d], [x + 0.015, h, -d + 0.03], &grey());
        }
        for y in [1.25, h - 0.03] {
            self.k.bx([-w, y, -d], [w, y + 0.025, -d + 0.24], &front);
            for i in 0..((self.w - 0.1) / 0.16) as usize {
                if self.r.chance(0.65) {
                    let c = [[0.45, 0.25, 0.08], [0.88, 0.9, 0.9], [0.3, 0.45, 0.6], [0.8, 0.78, 0.7]][self.r.int(0, 3) as usize];
                    self.k.turned(v3(-w + 0.1 + 0.16 * i as f32, y + 0.025, -d + 0.12), &[(0.0, 0.0), (0.045, 0.0), (0.045, 0.12), (0.018, 0.16), (0.02, 0.2), (0.0, 0.2)], 9, [1.0; 2], &plain(c, 0.3));
                }
            }
        }
        for i in 0..4 {
            self.lab_glass(-w + self.w * (i as f32 + 0.6) / 5.0, 0.9, 0.05);
        }
        self.k.bx([w - 0.5, 0.895, -0.1], [w - 0.12, 0.905, 0.22], &steel());
        self.k.tube(&[v3(w - 0.3, 0.9, -0.14), v3(w - 0.3, 1.18, -0.14), v3(w - 0.3, 1.16, 0.04)], 0.012, 6, &steel());
        self.stool(v3(-w * 0.3, 0.0, d + 0.25));
    }

    fn lab_island(&mut self) {
        let (w, d, _) = self.half();
        let front = if self.e < 5 { self.c.wood } else { self.c.pale };
        self.k.bx([-w + 0.05, 0.08, -d + 0.35], [w - 0.05, 0.86, d - 0.35], &front);
        self.k.bx([-w, 0.86, -d], [w, 0.9, d], &black());
        for x in [-w + 0.02, w - 0.08] {
            self.k.bx([x, 0.0, -d + 0.05], [x + 0.06, 0.86, d - 0.05], &front);
        }
        // services down the middle: gas taps, sockets, a sink
        self.k.bx([-w + 0.5, 0.9, -0.06], [w - 0.75, 1.04, 0.06], &grey());
        for i in 0..3 {
            let x = -w + 0.7 + (self.w - 1.8) * i as f32 / 2.0;
            for s in SIDES {
                self.rod(v3(x, 0.98, s * 0.06), v3(x, 0.98, s * 0.13), 0.012, &brass());
                self.k.bx([x + 0.08, 0.94, s * 0.063 - 0.003], [x + 0.16, 1.0, s * 0.063 + 0.003], &white());
                if self.r.chance(0.5) {
                    // a burner on its hose
                    let p = v3(x + 0.05, 0.9, s * 0.35);
                    self.k.turned(p, &[(0.0, 0.0), (0.04, 0.0), (0.035, 0.02), (0.009, 0.03), (0.009, 0.15)], 10, [1.0; 2], &steel());
                    self.k.tube(&[v3(x, 0.98, s * 0.13), v3(x + 0.1, 0.92, s * 0.25), p + Vec3::Y * 0.03], 0.007, 5, &paint([0.8, 0.35, 0.1]));
                } else {
                    self.lab_glass(x, 0.9, s * 0.38);
                }
                self.stool(v3(x, 0.0, s * (d + 0.08)));
            }
        }
        self.k.bx([w - 0.6, 0.895, -0.2], [w - 0.15, 0.904, 0.2], &steel());
        self.k.tube(&[v3(w - 0.65, 0.9, 0.0), v3(w - 0.65, 1.25, 0.0), v3(w - 0.42, 1.25, 0.0), v3(w - 0.4, 1.18, 0.0)], 0.013, 6, &steel());
    }

    fn fume_hood(&mut self) {
        let (w, d, h) = self.half();
        let m = if self.e < 5 { self.c.wood } else { white() };
        self.k.bx([-w, 0.05, -d], [w, 0.85, d - 0.03], &m);
        self.fronts(-w, w, 0.1, 0.84, d - 0.03, 2, 1, false, &m);
        self.k.bx([-w, 0.85, -d], [w, 0.9, d], &black());
        self.k.bx([-w, 0.9, -d], [w, h, -d + 0.03], &m);
        for x in [-w, w - 0.1] {
            self.k.bx([x, 0.9, -d + 0.03], [x + 0.1, h, d], &m);
        }
        self.k.bx([-w + 0.1, h - 0.45, d - 0.3], [w - 0.1, h, d], &m);
        self.k.bx([-w + 0.1, h - 0.03, -d + 0.03], [w - 0.1, h, d - 0.3], &m);
        self.k.bx([-w + 0.1, 1.35, d - 0.06], [w - 0.1, h - 0.45, d - 0.05], &clear_glass());
        self.k.bx([-w + 0.1, 1.33, d - 0.07], [w - 0.1, 1.36, d - 0.03], &steel());
        for i in 0..4 {
            self.lab_glass(-w + 0.3 + 0.3 * i as f32, 0.9, 0.0);
        }
        self.k.tube(&[v3(0.0, h, -0.1), v3(0.0, h + 0.4, -0.1)], 0.14, 14, &steel());
    }

    fn skeleton(&mut self) {
        let bone = plain([0.9, 0.86, 0.75], 0.6);
        let h = self.h;
        let s = h / 1.8;
        self.k.turned(Vec3::ZERO, &[(0.0, 0.0), (0.24, 0.01), (0.22, 0.04), (0.02, 0.06)], 5, [1.0; 2], &black());
        self.rod(v3(0.0, 0.05, -0.06), v3(0.0, h, -0.06), 0.01, &steel());
        let p = |x: f32, y: f32, z: f32| v3(x * s, y * s, z * s);
        self.k.turned(p(0.0, 1.55, 0.02), &[(0.0, 0.0), (0.05, 0.03), (0.078, 0.12), (0.07, 0.19), (0.0, 0.225)], 14, [0.85, 1.1], &bone);
        self.k.soft(p(-0.035, 1.53, 0.05).into(), p(0.035, 1.58, 0.1).into(), 0.012, &bone);
        for i in 0..18 {
            let y = 0.98 + 0.031 * i as f32;
            self.k.soft(p(-0.016, y, -0.03).into(), p(0.016, y + 0.024, 0.0).into(), 0.006, &bone);
        }
        for q in SIDES {
            self.k.soft(p(q * 0.03 - 0.017, 1.63, 0.08).into(), p(q * 0.03 + 0.017, 1.67, 0.112).into(), 0.01, &black());
            for i in 0..9 {
                let y = 1.18 + 0.032 * i as f32;
                let r = 0.13 - 0.002 * (i as f32 - 3.0).powi(2);
                self.k.tube(&[p(0.0, y + 0.03, -0.02), p(q * r * 0.9, y + 0.01, 0.0), p(q * r * 0.75, y - 0.025, 0.09), p(q * 0.02, y - 0.02, 0.12)], 0.005, 4, &bone);
            }
            self.k.tube(&[p(0.0, 1.46, 0.08), p(q * 0.19, 1.47, 0.0)], 0.008, 5, &bone);
            self.k.tube(&[p(q * 0.19, 1.46, -0.01), p(q * 0.22, 1.15, -0.01)], 0.012, 6, &bone);
            for z in [-0.012f32, 0.012] {
                self.k.tube(&[p(q * 0.22, 1.14, z), p(q * 0.24, 0.9, z + 0.02)], 0.007, 5, &bone);
                self.k.tube(&[p(q * 0.1, 0.47, z), p(q * 0.1, 0.09, z)], 0.01, 5, &bone);
            }
            for f in 0..4 {
                let z = 0.012 * f as f32;
                self.k.tube(&[p(q * 0.24, 0.9, z), p(q * 0.25, 0.75, z * 1.6)], 0.004, 4, &bone);
            }
            self.k.soft(p(q * 0.07 - 0.06, 0.88, -0.05).into(), p(q * 0.07 + 0.06, 1.0, 0.04).into(), 0.03, &bone);
            self.k.tube(&[p(q * 0.1, 0.9, 0.0), p(q * 0.1, 0.48, 0.0)], 0.015, 6, &bone);
            self.k.soft(p(q * 0.1 - 0.03, 0.04, -0.04).into(), p(q * 0.1 + 0.03, 0.08, 0.17).into(), 0.012, &bone);
        }
        self.k.tube(&[p(0.0, 1.14, 0.12), p(0.0, 1.44, 0.11)], 0.012, 5, &bone);
    }

    fn globe(&mut self) {
        let h = self.h;
        let dark = self.c.dark;
        let (c, r) = (v3(0.0, h - 0.22, 0.0), 0.19);
        self.k.turned(Vec3::ZERO, &[(0.0, 0.0), (0.2, 0.0), (0.18, 0.04), (0.04, 0.08), (0.03, h * 0.35), (0.05, h * 0.42), (0.025, h - 0.46)], 14, [1.0; 2], &dark);
        let prof: Vec<(f32, f32)> = (0..=12)
            .map(|i| {
                let a = i as f32 / 12.0 * PI - FRAC_PI_2;
                (r * a.cos().max(0.0), r * a.sin())
            })
            .collect();
        self.k.turned(c, &prof, 24, [1.0; 2], &plain([0.25, 0.45, 0.6], 0.3));
        for i in 0..10 {
            // land in patches just proud of the sea
            let (a, b) = (i as f32 * 2.4, self.r.range([-0.8, 0.9]));
            let n = v3(a.cos() * b.cos(), b.sin(), a.sin() * b.cos());
            let q = self.r.range([0.05, 0.09]);
            self.lying(c + n * r, c + n * 2.0, &[(q, -0.022), (q * 0.6, -0.004), (0.0, 0.003)], 9, &plain([0.6, 0.58, 0.35], 0.5));
        }
        let arc: Vec<Vec3> = ring(c, Vec3::X, Vec3::Y, 0.215, 24).into_iter().skip(20).chain(ring(c, Vec3::X, Vec3::Y, 0.215, 24).into_iter().take(8)).collect();
        self.k.tube(&arc, 0.008, 5, &brass());
        self.rod(c - Vec3::Y * 0.21, c - Vec3::Y * 0.25, 0.012, &brass());
    }

    fn lecture_desk(&mut self) {
        let (w, d, h) = self.half();
        let (wd, dark) = (self.c.wood, self.c.dark);
        self.k.bx([-w, 0.0, d - 0.08], [w, h - 0.05, d], &wd);
        for x in [-w, w - 0.05] {
            self.k.bx([x, 0.0, -d + 0.05], [x + 0.05, h - 0.05, d - 0.08], &wd);
        }
        self.k.soft([-w - 0.02, h - 0.05, -d], [w + 0.02, h, d + 0.02], 0.01, &dark);
        for i in 0..4 {
            let x = -w + self.w * i as f32 / 4.0;
            self.k.bx([x + 0.08, 0.15, d], [x + self.w / 4.0 - 0.08, h - 0.18, d + 0.015], &dark);
        }
        // the lectern, sloping towards the speaker behind
        let x = w * 0.35;
        self.k.bx([x, h, -0.15], [x + 0.5, h + 0.12, 0.2], &wd);
        self.k.lath(v3(x, h + 0.18, 0.0), v3(x + 0.5, h + 0.18, 0.0), v3(0.0, 1.0, -0.4), 0.4, 0.025, &wd);
        self.desk_top(v3(-w * 0.4, h, 0.0), true);
        self.k.turned(v3(-0.1, h, 0.1), &[(0.03, 0.0), (0.035, 0.12), (0.03, 0.12), (0.025, 0.01)], 9, [1.0; 2], &clear_glass());
    }

    fn easel(&mut self) {
        let (w, d, h) = self.half();
        let (wd, linen) = (self.c.pale, self.c.linen);
        for s in SIDES {
            self.k.lath(v3(s * w, 0.0, d - 0.1), v3(s * 0.08, h, -0.05), Vec3::Z, 0.03, 0.025, &wd);
        }
        self.k.lath(v3(0.0, 0.0, -d), v3(0.0, h * 0.95, -0.07), Vec3::X, 0.025, 0.03, &wd);
        self.k.bx([-w, 0.72, 0.08], [w, 0.75, 0.18], &wd);
        let k = self.apart(|f| {
            f.k.bx([-0.28, 0.0, -0.01], [0.28, 0.72, 0.01], &linen);
            for i in 0..8 {
                let c = [[0.75, 0.3, 0.2], [0.2, 0.4, 0.6], [0.85, 0.7, 0.3], [0.3, 0.5, 0.3], [0.5, 0.35, 0.5]][f.r.int(0, 4) as usize];
                let (x, y) = (f.r.range([-0.25, 0.05]), f.r.range([0.05, 0.45]));
                let (rw, rh) = (f.r.range([0.06, 0.2]), f.r.range([0.05, 0.22]));
                f.k.bx([x, y, 0.01], [x + rw, y + rh, 0.0106 + 0.0004 * i as f32], &plain(c, 0.7));
            }
        });
        self.k.place_q(&k, v3(0.0, 0.75, 0.13), Quat::from_rotation_x(-0.16));
    }

    fn art_table(&mut self) {
        let (w, d, h) = self.half();
        let (wd, dark, pale) = (if self.e < 5 { self.c.wood } else { self.c.pale }, self.c.dark, self.c.pale);
        self.k.soft([-w, h - 0.04, -d], [w, h, d], 0.012, &wd);
        self.legs(self.w - 0.08, self.d - 0.08, h - 0.04, 0.07, &dark);
        for (i, c) in [RED, BLUE, YELLOW].into_iter().enumerate() {
            let x = -w + self.w * (i as f32 + 0.5) / 3.0;
            for s in SIDES {
                self.stool(v3(x, 0.0, s * (d + 0.12)));
            }
            self.k.bx([x - 0.2, h, 0.1], [x + 0.2, h + 0.004, 0.45], &white());
            self.k.bx([x - 0.12, h + 0.004, 0.18], [x + 0.08, h + 0.006, 0.34], &plain(c, 0.7));
            self.k.bx([x - 0.02, h + 0.006, 0.24], [x + 0.14, h + 0.007, 0.4], &plain(shade(c, 0.6), 0.7));
            self.k.turned(v3(x, h, -0.15), &[(0.0, 0.0), (0.04, 0.0), (0.04, 0.1), (0.035, 0.1), (0.03, 0.02)], 10, [1.0; 2], &paint(c));
            for q in 0..3 {
                self.rod(v3(x, h + 0.02, -0.15), v3(x - 0.03 + 0.03 * q as f32, h + 0.22, -0.17), 0.004, &pale);
            }
        }
    }

    fn kids_table(&mut self) {
        let (w, d, h) = self.half();
        let wd = if self.e < 5 { self.c.wood } else { self.c.pale };
        self.k.turned(Vec3::ZERO, &[(0.0, h - 0.03), (w * 0.72, h - 0.03), (w * 0.72, h), (0.0, h)], 26, [1.0; 2], &wd);
        for (i, c) in [RED, BLUE, GREEN, YELLOW].into_iter().enumerate() {
            let (s, co) = (i as f32 * FRAC_PI_2 + 0.785).sin_cos();
            self.rod(v3(co * 0.3, 0.0, s * 0.3), v3(co * 0.28, h - 0.03, s * 0.28), 0.018, &wd);
            let k = self.apart(|f| {
                f.k.soft([-0.14, 0.27, -0.14], [0.14, 0.3, 0.14], 0.01, &paint(c));
                f.k.soft([-0.14, 0.42, -0.16], [0.14, 0.55, -0.135], 0.01, &paint(c));
                for x in [-0.12, 0.12] {
                    f.rod(v3(x, 0.0, -0.14), v3(x, 0.5, -0.145), 0.012, &wd);
                    f.rod(v3(x, 0.0, 0.12), v3(x, 0.28, 0.12), 0.012, &wd);
                }
            });
            self.k.place(&k, v3(co * (w - 0.08), 0.0, s * (d - 0.08)), (-co).atan2(-s));
        }
        self.books(-0.1, 0.12, h, -0.1, 0.05, 0.18);
    }

    fn kiln(&mut self) {
        let (w, _, h) = self.half();
        self.k.turned(Vec3::ZERO, &[(0.0, 0.15), (w * 0.88, 0.15), (w * 0.9, 0.2), (w * 0.9, h - 0.2), (0.0, h - 0.2)], 10, [1.0; 2], &steel());
        self.k.turned(v3(0.0, h - 0.2, 0.0), &[(w * 0.92, 0.0), (w * 0.92, 0.1), (0.0, 0.12)], 10, [1.0; 2], &grey());
        self.k.turned(Vec3::ZERO, &[(w * 0.91, h * 0.45), (w * 0.92, h * 0.47), (w * 0.91, h * 0.49)], 10, [1.0; 2], &black());
        for p in &ring(Vec3::ZERO, Vec3::X, Vec3::Z, w * 0.7, 4)[1..] {
            self.rod(*p, *p + Vec3::Y * 0.16, 0.025, &black());
        }
        self.k.soft([-0.14, 0.5, w * 0.8], [0.14, 0.9, w * 0.8 + 0.12], 0.015, &grey());
        self.k.bx([-0.09, 0.74, w * 0.8 + 0.12], [0.09, 0.84, w * 0.8 + 0.124], &black());
    }

    fn music(&mut self) {
        let (w, d, _) = self.half();
        for i in 0..3 {
            let x = -w + self.w * (i as f32 + 0.5) / 3.0;
            self.hall_seat(v3(x, 0.0, -d + 0.35), 0.0);
            let p = v3(x, 0.0, d - 0.25);
            for q in &ring(p, Vec3::X, Vec3::Z, 0.2, 3)[1..] {
                self.rod(p + Vec3::Y * 0.18, *q, 0.008, &black());
            }
            self.rod(p + Vec3::Y * 0.1, p + Vec3::Y * 0.95, 0.01, &black());
            self.k.lath(p + v3(-0.23, 1.02, 0.0), p + v3(0.23, 1.02, 0.0), v3(0.0, 0.35, -1.0), 0.32, 0.01, &black());
            self.k.lath(p + v3(-0.2, 1.025, -0.01), p + v3(0.2, 1.025, -0.01), v3(0.0, 0.35, -1.0), 0.28, 0.006, &white());
            if i == 1 {
                // a violin left on its chair
                let v = plain([0.5, 0.22, 0.08], 0.25);
                self.k.turned(v3(x, 0.47, -d + 0.27), &[(0.0, 0.0), (0.1, 0.0), (0.1, 0.035), (0.0, 0.04)], 14, [1.0, 0.9], &v);
                self.k.turned(v3(x, 0.47, -d + 0.42), &[(0.0, 0.0), (0.08, 0.0), (0.08, 0.035), (0.0, 0.04)], 14, [1.0, 1.0], &v);
                self.k.bx([x - 0.015, 0.5, -d + 0.42], [x + 0.015, 0.52, -d + 0.75], &black());
            }
        }
    }

    fn drums(&mut self) {
        let (red, m) = (paint([0.5, 0.06, 0.07]), steel());
        self.drum(v3(0.0, 0.3, 0.1), v3(0.0, 0.3, 0.55), 0.28, 22, &red);
        self.drum(v3(0.0, 0.3, 0.53), v3(0.0, 0.3, 0.565), 0.29, 22, &white());
        for (x, z, y, r, t) in [(-0.42f32, -0.1f32, 0.55f32, 0.17f32, 0.15f32), (0.5, -0.15, 0.25, 0.2, 0.4), (-0.17, 0.2, 0.7, 0.13, 0.2), (0.17, 0.2, 0.7, 0.14, 0.2)] {
            self.drum(v3(x, y, z), v3(x, y + t, z), r, 18, &red);
            self.k.turned(v3(x, y + t, z), &[(r, -0.01), (r + 0.008, 0.0), (r, 0.01), (0.0, 0.01)], 18, [1.0; 2], &white());
            self.rod(v3(x, 0.0, z), v3(x, y, z), 0.012, &m);
        }
        for (x, z, y, r) in [(-0.65f32, 0.15f32, 0.85f32, 0.18f32), (-0.5, 0.45, 1.2, 0.22), (0.6, 0.3, 1.15, 0.25)] {
            let p = v3(x, 0.0, z);
            self.rod(p, p + Vec3::Y * y, 0.012, &m);
            for q in &ring(p, Vec3::X, Vec3::Z, 0.18, 3)[1..] {
                self.rod(p + Vec3::Y * 0.25, *q, 0.008, &m);
            }
            self.k.turned(p + Vec3::Y * y, &[(0.0, -0.01), (r, 0.0), (r * 0.3, 0.012), (0.03, 0.03), (0.0, 0.032)], 20, [1.0; 2], &bright([0.82, 0.65, 0.3], 0.25));
        }
        self.k.turned(v3(0.0, 0.0, -0.5), &[(0.03, 0.0), (0.03, 0.45), (0.15, 0.46), (0.16, 0.53), (0.0, 0.54)], 14, [1.0; 2], &black());
    }

    fn bleachers(&mut self) {
        let (w, d, h) = self.half();
        let (wd, m, n) = (self.c.pale, grey(), 4);
        let rise = h / n as f32;
        for i in 0..n {
            let (y, z) = (rise * (i + 1) as f32, d - self.d * (i as f32 + 0.5) / n as f32);
            self.k.soft([-w, y - 0.04, z - 0.14], [w, y, z + 0.14], 0.012, &wd);
            if i > 0 {
                self.k.bx([-w, y - rise - 0.03, z + 0.14], [w, y - rise, z + 0.28], &m);
            }
            for q in 0..=4 {
                let x = -w + 0.05 + (self.w - 0.1) * q as f32 / 4.0;
                self.k.bx([x - 0.02, 0.0, z - 0.02], [x + 0.02, y - 0.04, z + 0.02], &m);
            }
        }
    }

    fn wall_bars(&mut self) {
        let (w, d, h) = self.half();
        let wd = self.c.pale;
        for i in 0..4 {
            let x = -w + 0.02 + (self.w - 0.04) * i as f32 / 3.0;
            self.k.bx([x - 0.02, 0.0, -d], [x + 0.02, h, d - 0.02], &wd);
        }
        for j in 0..14 {
            let (y, z) = (0.15 + (h - 0.25) * j as f32 / 13.0, if j == 13 { d } else { 0.02 });
            self.k.tube(&[v3(-w, y, z), v3(w, y, z)], 0.018, 6, &wd);
        }
    }

    fn vault(&mut self) {
        let (w, d, h) = self.half();
        let (wd, pale) = (self.c.wood, self.c.pale);
        self.k.soft([-w, 0.0, -d], [w, 0.1, d], 0.03, &plain([0.12, 0.25, 0.5], 0.7));
        for i in 0..4 {
            let t = i as f32;
            let (y, q, z) = (0.1 + 0.22 * t, 0.72 - 0.04 * t, 0.32 - 0.02 * t);
            self.k.bx([-q, y, -z], [q, y + 0.21, z], &if i % 2 == 0 { pale } else { wd });
            self.k.bx([-0.1, y + 0.08, z], [0.1, y + 0.12, z + 0.005], &black());
        }
        self.k.soft([-0.6, 0.98, -0.26], [0.6, h, 0.26], 0.07, &plain([0.5, 0.33, 0.18], 0.55));
    }

    fn cushions(&mut self) {
        let (w, d, _) = self.half();
        self.k.turned(Vec3::ZERO, &[(0.0, 0.0), (w, 0.0), (w * 0.99, 0.018), (0.0, 0.02)], 28, [1.0, d / w], &plain([0.3, 0.5, 0.55], 1.0));
        self.k.turned(Vec3::ZERO, &[(w * 0.5, 0.0205), (0.0, 0.022)], 28, [1.0, d / w], &plain([0.85, 0.7, 0.35], 1.0));
        for (i, c) in [[0.75, 0.25, 0.2], [0.25, 0.45, 0.65], [0.9, 0.7, 0.25], [0.4, 0.6, 0.35], [0.6, 0.4, 0.6]].into_iter().enumerate() {
            let (s, co) = (i as f32 / 5.0 * TAU + 0.3).sin_cos();
            self.k.turned(v3(co * w * 0.68, 0.0, s * d * 0.68), &[(0.0, 0.0), (0.2, 0.02), (0.24, 0.1), (0.16, 0.24), (0.05, 0.3), (0.0, 0.3)], 16, [1.0; 2], &plain(c, 0.95));
        }
    }
}
