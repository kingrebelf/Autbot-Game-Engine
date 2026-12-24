//! Kitchens, hearths, washrooms, work places, shops, public rooms, decor and lamps: the second half of
//! furniture.rs (same frame and conventions).

use super::furniture::*;
use super::geom::Rng;
use super::kit::*;
use glam::{Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

pub(super) const CORNERS: [(f32, f32); 4] = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];

impl F {
    /// Build one of this file's pieces; false if there is no such thing.
    pub fn fitting(&mut self, item: &str) -> bool {
        match item {
            "exam_table" => self.exam_table(),
            "reception_desk" | "shop_counter" | "bar_counter" | "checkout" => self.counter(item),
            "kitchen_run" => self.kitchen_run(),
            "stove" => self.stove(),
            "fridge" => self.fridge(),
            "kitchen_island" => self.island(),
            "commercial_line" => self.cook_line(),
            "prep_table" => self.prep_table(),
            "hearth" | "cauldron_hearth" | "forge" => self.hearth(item),
            "fire_pit" => self.fire_pit(),
            "flames" => self.flames(),
            "quern" => self.quern(),
            "loom" => self.loom(),
            "wc" | "wc_accessible" => self.wc(item == "wc_accessible"),
            "wc_stall" | "wc_stall_accessible" => self.stall(),
            "squat_toilet" => self.squat(),
            "privy_seat" => self.privy(),
            "lavatory" => self.basin(),
            "vanity_double" | "lavatory_bank" => self.basins(item == "lavatory_bank"),
            "shower" => self.shower(),
            "bathtub" => self.bath(),
            "urinal" => self.urinal(),
            "washing_machine" => self.washer(),
            "plunge_pool" => self.pool(),
            "workbench" => self.workbench(),
            "anvil" => self.anvil(),
            "machine" | "fabricator" => self.machine(),
            "pallet_rack" => self.pallet_rack(),
            "barrel_stack" => self.barrels(),
            "sack_pile" => self.sacks(),
            "manger" => self.manger(),
            "hay_store" => self.hay(),
            "gondola" | "shelf_island" => self.gondola(),
            "market_stall" => self.stall_market(),
            "pew" => self.pew(),
            "altar" => self.altar(),
            "lectern" => self.lectern(),
            "mihrab" => self.mihrab(),
            "shrine" => self.shrine(),
            "statue" => self.statue(),
            "chalkboard" => self.board(),
            "seat_row" => self.seat_row(),
            "stage" => self.stage(),
            "rug" => self.rug(),
            "plant" => self.plant(),
            "picture" => self.picture(),
            "mirror" => self.mirror(),
            "tapestry" => self.tapestry(),
            "icon_niche" => self.niche(),
            "light_switch" => self.switch(),
            "hydroponic_rack" => self.hydroponics(),
            k if ["lamp", "led", "pendant", "sconce", "torch", "strip", "track_spots", "downlight", "shade_light"].iter().any(|s| k.contains(s)) => self.lamp(k),
            _ => return false,
        }
        true
    }

    fn exam_table(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (pad, white) = (plain([0.2, 0.42, 0.5], 0.5), plain([0.86, 0.87, 0.88], 0.4));
        self.k.bx([-w + 0.05, 0.0, -d + 0.25], [w - 0.05, h - 0.12, d - 0.2], &white);
        self.fronts(-w + 0.05, w - 0.05, 0.05, h - 0.14, d - 0.2, 1, 2, true, &white);
        self.k.soft([-w, h - 0.12, -d + 0.55], [w, h, d], 0.03, &pad);
        self.k.beam(v3(-w, h + 0.05, -d + 0.31), v3(w, h + 0.05, -d + 0.31), v3(0.0, 1.0, 0.36), 0.6, 0.1, &pad);
        self.k.bx([-w + 0.12, h, -d + 0.6], [w - 0.12, h + 0.005, d], &plain([0.95, 0.95, 0.93], 0.9));
    }

    // -------------------------------------------------------------- counters

    fn counter(&mut self, item: &str) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark, pale, metal, iron, cloth, cloth2) = (self.c.wood, self.c.dark, self.c.pale, self.c.metal, self.c.iron, self.c.cloth, self.c.cloth2);
        let top = if self.e >= 5 { dressed_stone([0.72, 0.71, 0.69]) } else { dark };
        // customers stand on the +z side, staff behind
        self.k.bx([-w, 0.0, -d + 0.06], [w, h - 0.04, d - 0.08], &wd);
        self.k.soft([-w - 0.02, h - 0.045, -d], [w + 0.02, h, d], 0.012, &top);
        self.k.bx([-w, 0.0, d - 0.08], [w, 0.1, d - 0.04], &dark);
        let n = (self.w / 0.6).round().max(2.0) as usize;
        for i in 0..n {
            let (a, b) = (-w + self.w * i as f32 / n as f32 + 0.05, -w + self.w * (i + 1) as f32 / n as f32 - 0.05);
            if self.e < 5 || item == "bar_counter" {
                self.k.bx([a, 0.16, d - 0.08], [b, 0.2, d - 0.06], &dark);
                self.k.bx([a, h - 0.14, d - 0.08], [b, h - 0.1, d - 0.06], &dark);
                self.k.bx([a, 0.2, d - 0.08], [a + 0.04, h - 0.14, d - 0.06], &dark);
                self.k.bx([b - 0.04, 0.2, d - 0.08], [b, h - 0.14, d - 0.06], &dark);
            } else {
                for j in 0..5 {
                    let x = a + (b - a) * j as f32 / 5.0;
                    self.k.bx([x, 0.12, d - 0.08], [x + 0.03, h - 0.06, d - 0.065], &pale);
                }
            }
        }
        match item {
            "bar_counter" => {
                self.k.tube(&[v3(-w, 0.2, d + 0.04), v3(w, 0.2, d + 0.04)], 0.02, 6, &metal);
                for i in 0..3 {
                    let x = -0.24 + i as f32 * 0.24;
                    self.k.bx([x - 0.03, h, -0.08], [x + 0.03, h + 0.04, 0.02], &metal);
                    self.k.turned(v3(x, h + 0.04, -0.03), &[(0.012, 0.0), (0.012, 0.16), (0.022, 0.2), (0.024, 0.36), (0.0, 0.38)], 8, [1.0; 2], &if self.e < 3 { dark } else { iron });
                }
                for i in 0..4 {
                    self.k.turned(v3(w * 0.5 + i as f32 * 0.1, h, -0.12), &[(0.03, 0.0), (0.04, 0.14), (0.036, 0.14), (0.027, 0.01)], 8, [1.0; 2], &clear_glass());
                }
                // stools along the front
                let k = (self.w / 0.8) as usize;
                for i in 0..k {
                    let x = -w + self.w * (i as f32 + 0.5) / k as f32;
                    self.k.turned(v3(x, 0.7, d + 0.35), &[(0.15, 0.0), (0.17, 0.02), (0.16, 0.07), (0.0, 0.08)], 10, [1.0; 2], &cloth);
                    for a in 0..4 {
                        let t = a as f32 * FRAC_PI_2 + 0.78;
                        self.k.tube(&[v3(x + t.cos() * 0.18, 0.0, d + 0.35 + t.sin() * 0.18), v3(x + t.cos() * 0.11, 0.71, d + 0.35 + t.sin() * 0.11)], 0.014, 5, &dark);
                    }
                }
            }
            "checkout" => {
                self.k.bx([-w + 0.05, h, -d + 0.18], [w * 0.3, h + 0.012, d - 0.18], &iron);
                self.till(v3(w * 0.6, h, -0.05));
            }
            "reception_desk" => {
                self.k.soft([-w, h, d - 0.28], [w, h + 0.14, d - 0.05], 0.012, &wd);
                self.till(v3(w * 0.4, h - 0.02, -0.15));
            }
            _ => {
                self.till(v3(w * 0.55, h, -0.02));
                self.k.bx([-w * 0.8, h, -0.12], [-w * 0.8 + 0.3, h + 0.16, 0.12], &cloth2);
            }
        }
    }

    /// Scales, a brass cash register or a screen: whatever the age takes money with.
    pub fn till(&mut self, at: Vec3) {
        let (m, dark, iron) = (self.c.metal, self.c.dark, self.c.iron);
        if self.e < 3 {
            self.k.tube(&[at, at + Vec3::Y * 0.36], 0.01, 5, &m);
            self.k.tube(&[at + v3(-0.2, 0.34, 0.0), at + v3(0.2, 0.34, 0.0)], 0.006, 4, &m);
            for s in [-1.0f32, 1.0] {
                self.k.turned(at + v3(s * 0.2, 0.1, 0.0), &[(0.02, 0.0), (0.08, 0.02), (0.07, 0.02), (0.0, 0.006)], 9, [1.0; 2], &m);
                self.k.tube(&[at + v3(s * 0.2, 0.34, 0.0), at + v3(s * 0.2, 0.11, 0.0)], 0.002, 3, &m);
            }
        } else if self.e < 5 {
            self.k.bx([at.x - 0.2, at.y, at.z - 0.2], [at.x + 0.2, at.y + 0.16, at.z + 0.2], &dark);
            self.k.soft([at.x - 0.18, at.y + 0.16, at.z - 0.18], [at.x + 0.18, at.y + 0.46, at.z + 0.1], 0.06, &m);
        } else {
            self.k.bx([at.x - 0.17, at.y, at.z - 0.15], [at.x + 0.17, at.y + 0.09, at.z + 0.2], &iron);
            self.k.bx([at.x - 0.03, at.y + 0.05, at.z], [at.x + 0.03, at.y + 0.2, at.z + 0.04], &iron);
            self.k.beam(at + v3(-0.16, 0.23, 0.03), at + v3(0.16, 0.23, 0.03), v3(0.0, -0.2, -1.0), 0.22, 0.03, &iron);
        }
    }

    // -------------------------------------------------------------- kitchens

    fn kitchen_colours(&mut self) -> (Mat, Mat) {
        // (drawn from the seed, not the running generator, so the pieces of one kitchen match)
        let unit = match self.e {
            0..=2 => self.c.wood,
            3 | 4 => Mat::new(M_PAINT, [0.72, 0.74, 0.62]),
            _ => Mat::new(M_PAINT, [[0.9, 0.9, 0.87], [0.3, 0.38, 0.36], [0.24, 0.3, 0.42], [0.78, 0.77, 0.72]][self.tone(4)]),
        };
        let top = if self.e >= 5 && self.tone(3) > 0 { dressed_stone([0.3, 0.3, 0.31]) } else { wood([0.6, 0.42, 0.25]) };
        (unit, top)
    }

    /// A choice of n fixed by this piece's colours (the same for every piece of a set).
    fn tone(&self, n: usize) -> usize {
        let c = self.c.cloth.col;
        ((c.x * 977.0 + c.y * 571.0 + c.z * 331.0) as usize) % n
    }

    fn worktop(&mut self, x0: f32, x1: f32, m: &Mat) {
        let d = self.d * 0.5;
        self.k.bx([x0, self.h - 0.04, -d], [x1, self.h, d + 0.02], m);
    }

    fn base_units(&mut self, x0: f32, x1: f32, m: &Mat) {
        let (d, dark) = (self.d * 0.5, self.c.dark);
        self.k.bx([x0, 0.0, -d], [x1, 0.1, d - 0.07], &dark);
        self.k.bx([x0, 0.1, -d], [x1, self.h - 0.04, d - 0.03], m);
    }

    /// Counter, sink and dishwasher.
    fn kitchen_run(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (metal, china, pale) = (self.c.metal, self.c.china, self.c.pale);
        if self.e < 3 {
            // a plank dresser with crocks
            let (wd, dark) = (self.c.wood, self.c.dark);
            self.k.bx([-w, h - 0.06, -d], [w, h, d], &wd);
            for x in [-w + 0.06, 0.0, w - 0.06] {
                self.k.bx([x - 0.05, 0.0, -d + 0.03], [x + 0.05, h - 0.06, d - 0.05], &dark);
            }
            self.k.bx([-w, 0.22, -d], [w, 0.26, d - 0.06], &wd);
            for i in 0..5 {
                let x = -w + self.w * (i as f32 + 0.5) / 5.0;
                let s = self.r.range([0.09, 0.15]);
                self.pot(v3(x, if i % 2 == 0 { h } else { 0.26 }, 0.0), s, s * 2.0, &plain([0.6, 0.38, 0.26], 0.7));
            }
            return;
        }
        let (unit, top) = self.kitchen_colours();
        self.base_units(-w, w, &unit);
        // cupboards, the sink base in the middle, drawers at the end
        let sink = 0.3;
        let n = ((w - sink) / 0.5).round().max(1.0) as usize;
        self.fronts(-w, -sink, 0.11, h - 0.05, d - 0.03, n, 1, false, &unit);
        self.fronts(-sink, sink, 0.11, h - 0.05, d - 0.03, 2, 1, false, &unit);
        self.fronts(sink, w, 0.11, h - 0.05, d - 0.03, n.div_ceil(2), 3, true, &unit);
        // worktop round the bowl
        let (sx, sz) = (0.26, 0.2);
        self.worktop(-w, -sx, &top);
        self.worktop(sx, w, &top);
        self.k.bx([-sx, h - 0.04, -d], [sx, h, -sz], &top);
        self.k.bx([-sx, h - 0.04, sz], [sx, h, d + 0.02], &top);
        let bowl = if self.e >= 5 { metal } else { china };
        let b = h - 0.17;
        self.k.bx([-sx, h - 0.045, -sz], [sx, b, sz], &bowl);
        let t = h + 0.002;
        for (p, n) in [
            ([v3(-sx, b, -sz), v3(sx, b, -sz), v3(sx, t, -sz), v3(-sx, t, -sz)], Vec3::Z),
            ([v3(-sx, b, sz), v3(sx, b, sz), v3(sx, t, sz), v3(-sx, t, sz)], -Vec3::Z),
            ([v3(-sx, b, -sz), v3(-sx, b, sz), v3(-sx, t, sz), v3(-sx, t, -sz)], Vec3::X),
            ([v3(sx, b, -sz), v3(sx, b, sz), v3(sx, t, sz), v3(sx, t, -sz)], -Vec3::X),
        ] {
            self.k.quad_uv(p, [[0.0; 2]; 4], n, &bowl, [0.6, 0.6, 1.0, 1.0]);
        }
        self.k.tube(&[v3(0.0, h, -sz - 0.05), v3(0.0, h + 0.24, -sz - 0.05), v3(0.0, h + 0.29, -sz), v3(0.0, h + 0.25, -sz + 0.08)], 0.012, 7, &metal);
        self.k.tube(&[v3(0.03, h + 0.05, -sz - 0.05), v3(0.09, h + 0.08, -sz - 0.05)], 0.008, 5, &metal);
        // drainer ridges
        for i in 0..6 {
            let x = sx + 0.06 + i as f32 * 0.055;
            self.k.bx([x, h, -0.17], [x + 0.012, h + 0.004, 0.17], &metal);
        }
        self.splashback(-w, w);
        // kettle, board and jars
        self.k.turned(v3(-w + 0.25, h, -0.05), &[(0.08, 0.0), (0.085, 0.05), (0.06, 0.18), (0.015, 0.2), (0.015, 0.225), (0.0, 0.23)], 10, [1.0; 2], &metal);
        self.k.beam(v3(w - 0.35, h + 0.005, -d + 0.09), v3(w - 0.35, h + 0.33, -d + 0.035), v3(0.0, 0.15, 1.0), 0.24, 0.018, &pale);
        for i in 0..3 {
            let x = -w + 0.45 + i as f32 * 0.13;
            self.k.turned(v3(x, h, -d + 0.12), &[(0.045, 0.0), (0.05, 0.02), (0.05, 0.12), (0.035, 0.13), (0.035, 0.15), (0.0, 0.155)], 9, [1.0; 2], &china);
        }
    }

    fn splashback(&mut self, x0: f32, x1: f32) {
        let (z, h) = (-self.d * 0.5, self.h);
        let m = if self.e >= 5 { plain([0.86, 0.88, 0.87], 0.25) } else { plain([0.85, 0.85, 0.8], 0.3) };
        self.k.bx([x0, h, z], [x1, h + 0.2, z + 0.004], &plain([0.6, 0.6, 0.58], 0.8));
        let n = ((x1 - x0) / 0.2).round().max(1.0) as usize;
        for j in 0..2 {
            for i in 0..n {
                let (a, b) = (x0 + (x1 - x0) * i as f32 / n as f32, x0 + (x1 - x0) * (i + 1) as f32 / n as f32);
                let y = h + j as f32 * 0.1;
                self.k.bx([a + 0.002, y + 0.002, z], [b - 0.002, y + 0.098, z + 0.01], &m);
            }
        }
    }

    fn stove(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        if self.e < 4 {
            return self.hearth("hearth");
        }
        let (unit, top) = self.kitchen_colours();
        let (metal, iron) = (self.c.metal, self.c.iron);
        let c = if self.e == 4 { 0.55f32.min(w) } else { 0.3f32.min(w) };
        if w > c + 0.05 {
            for (a, b, left) in [(-w, -c, true), (c, w, false)] {
                self.base_units(a, b, &unit);
                self.fronts(a, b, 0.11, h - 0.05, d - 0.03, 1, if left { 3 } else { 1 }, left, &unit);
                self.worktop(a, b, &top);
            }
        }
        if self.e == 4 {
            // a cast-iron range: fire box, two ovens, hot plates and a flue
            self.k.bx([-c, 0.06, -d], [c, h - 0.05, d - 0.04], &iron);
            self.k.soft([-c - 0.02, h - 0.05, -d], [c + 0.02, h - 0.01, d], 0.012, &iron);
            self.legs(c * 2.0, self.d - 0.06, 0.07, 0.06, &iron);
            for (a, b, y0, y1) in [(-c + 0.05, -0.18, 0.14, 0.7), (0.18, c - 0.05, 0.14, 0.7), (-0.13, 0.13, 0.42, 0.7)] {
                self.k.soft([a, y0, d - 0.05], [b, y1, d - 0.02], 0.012, &plain([0.11, 0.11, 0.115], 0.4));
                self.k.bx([a + 0.03, y1 - 0.06, d - 0.02], [b - 0.03, y1 - 0.045, d + 0.01], &metal);
            }
            for x in [-c * 0.55, 0.0, c * 0.55] {
                self.k.turned(v3(x, h - 0.012, 0.02), &[(0.11, 0.0), (0.11, 0.012), (0.0, 0.014)], 12, [1.0; 2], &plain([0.12, 0.12, 0.12], 0.4));
            }
            self.k.tube(&[v3(-c, h * 0.86, d + 0.04), v3(c, h * 0.86, d + 0.04)], 0.012, 6, &metal);
            self.k.prism(v3(0.0, 0.0, -d + 0.12), 0.08, h, h + 1.35, 10, &iron, false);
            self.k.turned(v3(c * 0.55, h, 0.02), &[(0.1, 0.0), (0.11, 0.12), (0.1, 0.12), (0.09, 0.02), (0.0, 0.02)], 10, [1.0; 2], &bright([0.72, 0.42, 0.25], 0.3));
            return;
        }
        let black = plain([0.05, 0.05, 0.055], 0.24);
        self.k.bx([-c, 0.08, -d], [c, h - 0.02, d - 0.03], &metal);
        self.k.bx([-c + 0.004, h - 0.02, -d], [c - 0.004, h + 0.004, d + 0.01], &black);
        self.k.bx([-c + 0.03, 0.2, d - 0.03], [c - 0.03, h - 0.2, d - 0.008], &black);
        self.k.tube(&[v3(-c + 0.05, h - 0.17, d + 0.025), v3(c - 0.05, h - 0.17, d + 0.025)], 0.01, 6, &metal);
        for i in 0..5 {
            let x = -c + 0.08 + (c * 2.0 - 0.16) * i as f32 / 4.0;
            self.k.bx([x - 0.016, h - 0.11, d - 0.03], [x + 0.016, h - 0.078, d + 0.003], &iron);
        }
        for (x, z, r) in [(-0.14, -0.13, 0.085), (0.14, -0.13, 0.07), (-0.14, 0.13, 0.07), (0.14, 0.13, 0.095)] {
            self.k.turned(v3(x, h + 0.004, z), &[(r, 0.0), (r - 0.012, 0.003), (r - 0.024, 0.0)], 14, [1.0; 2], &plain([0.2, 0.2, 0.21], 0.3));
        }
        // a pan on the back ring
        self.k.turned(v3(-0.14, h + 0.006, -0.13), &[(0.085, 0.0), (0.095, 0.02), (0.095, 0.12), (0.088, 0.12), (0.085, 0.02), (0.0, 0.02)], 12, [1.0; 2], &metal);
        self.k.tube(&[v3(-0.14, h + 0.11, -0.05), v3(-0.14, h + 0.13, 0.12)], 0.009, 5, &iron);
        self.splashback(-w, w);
        // extractor: a tapering steel hood and its flue
        let mut hood = self.apart(|f| f.k.turned(Vec3::ZERO, &[(0.42, 0.0), (0.42, 0.05), (0.17, 0.22), (0.17, 0.72)], 4, [1.0; 2], &metal));
        square_up(&mut hood, 1.0, 0.75);
        self.k.place(&hood, v3(0.0, 1.62, -d + 0.23), 0.0);
        self.k.bx([-0.28, 1.615, -d + 0.02], [0.28, 1.622, -d + 0.43], &iron);
    }

    fn fridge(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, metal) = (self.c.wood, self.c.metal);
        if self.e < 5 {
            // a larder cupboard with gauze in its doors
            self.k.bx([-w, 0.1, -d], [w, h, d - 0.03], &wd);
            self.legs(self.w, self.d - 0.03, 0.12, 0.06, &wd);
            self.fronts(-w + 0.01, w - 0.01, 0.12, h - 0.02, d - 0.03, 2, 1, false, &wd);
            for s in [-1.0f32, 1.0] {
                self.k.bx([s * w * 0.5 - w * 0.33, h * 0.55, d - 0.012], [s * w * 0.5 + w * 0.33, h - 0.1, d - 0.006], &plain([0.5, 0.5, 0.46], 0.6));
            }
            return;
        }
        let m = if self.tone(2) == 0 { bright([0.78, 0.79, 0.81], 0.35) } else { plain([0.92, 0.92, 0.91], 0.3) };
        self.k.soft([-w, 0.02, -d], [w, h, d - 0.07], 0.012, &m);
        for (a, b) in [(0.05, 0.68), (0.69, h - 0.01)] {
            self.k.soft([-w, a, d - 0.065], [w, b, d], 0.018, &m);
            let (y0, y1) = if a < 0.1 { (b - 0.4, b - 0.08) } else { (a + 0.08, a + 0.55) };
            self.k.tube(&[v3(-w + 0.06, y0, d + 0.035), v3(-w + 0.06, y1, d + 0.035)], 0.011, 6, &metal);
        }
    }

    fn island(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (unit, top) = self.kitchen_colours();
        let (dark, china) = (self.c.dark, self.c.china);
        self.k.bx([-w + 0.05, 0.1, -d + 0.05], [w - 0.05, h - 0.04, d - 0.05], &unit);
        self.k.bx([-w + 0.1, 0.0, -d + 0.1], [w - 0.1, 0.1, d - 0.1], &dark);
        self.k.soft([-w, h - 0.04, -d], [w, h, d], 0.01, &top);
        self.fronts(-w + 0.05, w - 0.05, 0.11, h - 0.05, d - 0.05, 3, 1, false, &unit);
        self.k.turned(v3(0.2, h, 0.0), &[(0.07, 0.0), (0.17, 0.08), (0.16, 0.08), (0.0, 0.02)], 12, [1.0; 2], &china);
    }

    fn cook_line(&mut self) {
        if self.e < 4 {
            return self.hearth("cauldron_hearth");
        }
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let steel = bright([0.76, 0.77, 0.79], 0.32);
        let iron = self.c.iron;
        let n = (self.w / 0.9).round().max(2.0) as usize;
        for i in 0..n {
            let (a, b) = (-w + self.w * i as f32 / n as f32 + 0.005, -w + self.w * (i + 1) as f32 / n as f32 - 0.005);
            self.k.bx([a, 0.12, -d + 0.03], [b, h - 0.02, d - 0.04], &steel);
            self.k.bx([a, h - 0.02, -d + 0.03], [b, h, d], &steel);
            for x in [a + 0.08, b - 0.08] {
                self.k.bx([x - 0.02, 0.0, d - 0.15], [x + 0.02, 0.12, d - 0.11], &steel);
            }
            match i % 3 {
                0 => {
                    // open burners, a stock pot, an oven below
                    for (x, z) in [(0.27, -0.17), (0.73, -0.17), (0.27, 0.2), (0.73, 0.2)] {
                        let cx = a + (b - a) * x;
                        self.k.bx([cx - 0.17, h, z - 0.15], [cx + 0.17, h + 0.03, z - 0.13], &iron);
                        self.k.bx([cx - 0.17, h, z + 0.13], [cx + 0.17, h + 0.03, z + 0.15], &iron);
                        self.k.bx([cx - 0.01, h, z - 0.13], [cx + 0.01, h + 0.03, z + 0.13], &iron);
                    }
                    self.k.turned(v3(a + (b - a) * 0.3, h + 0.03, -0.17), &[(0.15, 0.0), (0.16, 0.02), (0.16, 0.22), (0.15, 0.22), (0.15, 0.03), (0.0, 0.03)], 12, [1.0; 2], &steel);
                    self.k.bx([a + 0.05, 0.2, d - 0.04], [b - 0.05, h - 0.25, d - 0.015], &iron);
                }
                1 => self.k.bx([a + 0.05, h, -d + 0.1], [b - 0.05, h + 0.02, d - 0.12], &plain([0.14, 0.14, 0.15], 0.3)),
                _ => {
                    // fryers
                    for s in [0.27, 0.73] {
                        let cx = a + (b - a) * s;
                        self.k.bx([cx - 0.16, h, -0.25], [cx + 0.16, h + 0.006, 0.25], &plain([0.35, 0.24, 0.08], 0.25));
                        self.k.tube(&[v3(cx, h + 0.05, 0.1), v3(cx, h + 0.12, 0.42)], 0.01, 5, &steel);
                    }
                }
            }
            for j in 0..4 {
                let x = a + (b - a) * (j as f32 + 0.5) / 4.0;
                self.k.bx([x - 0.02, h - 0.14, d - 0.04], [x + 0.02, h - 0.1, d - 0.005], &iron);
            }
        }
        // extraction hood over the whole line
        self.k.bx([-w, 2.0, -d], [w, 2.05, d], &steel);
        self.k.bx([-w, 2.05, -d], [w, 2.4, d * 0.4], &steel);
    }

    fn prep_table(&mut self) {
        let (w, d, h) = (self.w, self.d, self.h);
        let steel = if self.e < 4 { self.c.wood } else { bright([0.78, 0.79, 0.81], 0.3) };
        self.k.bx([-w * 0.5, h - 0.04, -d * 0.5], [w * 0.5, h, d * 0.5], &steel);
        self.k.bx([-w * 0.5 + 0.04, 0.2, -d * 0.5 + 0.04], [w * 0.5 - 0.04, 0.23, d * 0.5 - 0.04], &steel);
        for (x, z) in CORNERS {
            self.k.tube(&[v3(x * (w * 0.5 - 0.05), 0.0, z * (d * 0.5 - 0.05)), v3(x * (w * 0.5 - 0.05), h - 0.03, z * (d * 0.5 - 0.05))], 0.02, 6, &steel);
        }
        self.k.bx([-0.45, h, -0.15], [-0.05, h + 0.025, 0.15], &plain([0.3, 0.55, 0.35], 0.6));
        for i in 0..3 {
            self.k.turned(v3(0.3 + i as f32 * 0.02, 0.23 + i as f32 * 0.06, 0.0), &[(0.12, 0.0), (0.2, 0.12), (0.19, 0.12), (0.0, 0.02)], 12, [1.0; 2], &steel);
        }
        self.k.bx([0.2, h, -0.2], [0.65, h + 0.06, 0.15], &steel);
    }

    // -------------------------------------------------------------- fires

    fn hearth(&mut self, item: &str) {
        if self.e == 0 {
            return self.fire_pit();
        }
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let stone = if self.e == 4 || self.e == 3 && self.r.chance(0.5) { dressed_stone([0.84, 0.82, 0.78]) } else { Mat::new(M_RUBBLE, [0.56, 0.52, 0.46]) };
        let brick = Mat::new(M_BRICK, [0.42, 0.25, 0.19]);
        let (iron, dark, metal, linen, china, cloth) = (self.c.iron, self.c.dark, self.c.metal, self.c.linen, self.c.china, self.c.cloth);
        self.k.bx([-w, 0.0, -d], [w, 0.08, d], &dressed_stone([0.5, 0.48, 0.45]));
        if item == "forge" {
            let y = h * 0.8;
            self.k.bx([-w, 0.08, -d], [w, y, d - 0.1], &brick);
            self.k.bx([-w + 0.18, y, -d + 0.2], [w - 0.18, y + 0.01, d - 0.3], &plain([0.05, 0.04, 0.04], 1.0));
            for (a, b, c, e) in [(-w, w, -d, -d + 0.2), (-w, -w + 0.18, -d + 0.2, d - 0.1), (w - 0.18, w, -d + 0.2, d - 0.1), (-w + 0.18, w - 0.18, d - 0.3, d - 0.1)] {
                self.k.bx([a, y, c], [b, y + 0.14, e], &brick);
            }
            self.logs(v3(0.0, y + 0.02, -0.05), 0.24);
            // hood and bellows
            let mut hood = self.apart(|f| f.k.turned(Vec3::ZERO, &[(w * 1.38, 0.0), (w * 0.45, 0.85), (w * 0.45, 1.0)], 4, [1.0; 2], &iron));
            square_up(&mut hood, 1.0, d / w);
            self.k.place(&hood, v3(0.0, 1.65, 0.0), 0.0);
            self.k.soft([w + 0.04, 0.45, -d + 0.1], [w + 0.2, 0.95, -d + 0.8], 0.06, &cloth);
            return;
        }
        // jambs, back, lintel, and a mantelpiece or a plastered hood
        let breast = item == "hearth" && self.e >= 3;
        let (jw, top) = if breast { (0.24, 1.2) } else { (0.28, 1.45) };
        for (a, b) in [(-w, -w + jw), (w - jw, w)] {
            self.k.bx([a, 0.08, -d], [b, top - 0.2, d - 0.16], &stone);
            if breast {
                self.k.bx([a - 0.02, 0.08, d - 0.18], [b + 0.02, 0.22, d - 0.12], &stone);
                self.k.bx([a - 0.02, top - 0.24, d - 0.18], [b + 0.02, top - 0.16, d - 0.11], &stone);
            }
        }
        self.k.bx([-w, top - 0.2, -d], [w, top, d - 0.14], &if breast { stone } else { dark });
        self.k.bx([-w + jw, 0.08, -d], [w - jw, top - 0.2, -d + 0.06], &plain([0.07, 0.06, 0.055], 1.0));
        for s in [-1.0f32, 1.0] {
            let x = s * (w - jw - 0.002);
            self.k.quad_uv([v3(x, 0.08, -d), v3(x, 0.08, d - 0.18), v3(x, top - 0.2, d - 0.18), v3(x, top - 0.2, -d)], [[0.0, 0.0], [0.5, 0.0], [0.5, 1.0], [0.0, 1.0]], v3(-s, 0.0, 0.0), &brick, [0.4, 0.9, 0.7, 0.3]);
        }
        self.logs(v3(0.0, 0.1, -d * 0.3), (w - jw) * 0.7);
        if breast {
            self.k.soft([-w - 0.08, top, -d], [w + 0.08, top + 0.05, d - 0.05], 0.015, &stone);
            // a clock and candlesticks on the shelf
            self.k.soft([-0.1, top + 0.05, -d + 0.1], [0.1, top + 0.27, -d + 0.22], 0.03, &dark);
            self.k.bx([-0.06, top + 0.12, -d + 0.22], [0.06, top + 0.24, -d + 0.223], &china);
            for s in [-1.0f32, 1.0] {
                let p = v3(s * w * 0.75, top + 0.05, -d + 0.16);
                self.k.turned(p, &[(0.04, 0.0), (0.012, 0.03), (0.012, 0.16), (0.03, 0.18)], 8, [1.0; 2], &metal);
                self.k.prism(p, 0.011, 0.18, 0.32, 6, &linen, true);
                self.k.tube(&[v3(s * 0.22, 0.08, d - 0.24), v3(s * 0.22, 0.4, d - 0.24)], 0.014, 6, &metal);
            }
            self.k.bx([-w + jw, 0.08, d - 0.21], [w - jw, 0.3, d - 0.19], &iron);
            return;
        }
        let mut hood = self.apart(|f| f.k.turned(Vec3::ZERO, &[(w * 1.414, 0.0), (w * 0.6, 0.9), (w * 0.6, 1.0)], 4, [1.0; 2], &Mat::new(M_PLASTER, [0.74, 0.7, 0.62])));
        square_up(&mut hood, 1.0, (d - 0.07) / w);
        self.k.place(&hood, v3(0.0, top, -0.07), 0.0);
        if item == "cauldron_hearth" {
            let c = v3(0.0, 0.55, -d * 0.2);
            self.k.turned(c, &[(0.0, -0.17), (0.13, -0.15), (0.2, -0.04), (0.19, 0.08), (0.22, 0.13), (0.2, 0.13), (0.17, 0.08), (0.0, 0.06)], 12, [1.0; 2], &iron);
            self.k.tube(&[c + v3(-0.2, 0.12, 0.0), c + v3(0.0, 0.36, 0.0), c + v3(0.2, 0.12, 0.0)], 0.008, 5, &iron);
            self.k.tube(&[c + v3(0.0, 0.36, 0.0), v3(0.0, top - 0.18, -d * 0.2)], 0.01, 5, &iron);
        }
    }

    fn logs(&mut self, c: Vec3, r: f32) {
        let bark = plain([0.16, 0.11, 0.08], 1.0);
        for (a, y) in [(0.2f32, 0.05), (-0.35, 0.05), (1.3, 0.13), (0.9, 0.05)] {
            let v = v3(a.cos(), 0.0, a.sin() * 0.6) * r;
            self.k.tube(&[c + Vec3::Y * y - v, c + Vec3::Y * (y + 0.02) + v], 0.045, 6, &bark);
        }
    }

    fn fire_pit(&mut self) {
        let r = self.w.min(self.d) * 0.5;
        let stone = Mat::new(M_RUBBLE, [0.45, 0.42, 0.38]);
        let n = 11;
        for i in 0..n {
            let a = i as f32 / n as f32 * TAU;
            let s = self.r.range([0.1, 0.15]);
            let p = v3(a.cos(), 0.0, a.sin()) * (r - 0.12);
            self.k.soft([p.x - s, -0.03, p.z - s * 0.8], [p.x + s, s * 1.3, p.z + s * 0.8], s * 0.6, &stone);
        }
        self.k.turned(Vec3::ZERO, &[(r - 0.15, 0.0), (0.2, 0.05), (0.0, 0.07)], 12, [1.0; 2], &plain([0.09, 0.08, 0.075], 1.0));
        self.logs(v3(0.0, 0.03, 0.0), r * 0.55);
    }

    /// Tongues of flame, drawn as an emissive entity of their own.
    fn flames(&mut self) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        for i in 0..7 {
            let a = i as f32 * 2.4;
            let q = (i as f32 / 7.0).sqrt() * 0.75;
            let t = h * (1.0 - q * 0.6) * self.r.range([0.75, 1.0]);
            let r = w * 0.34;
            let m = plain(if i < 3 { [1.0, 0.72, 0.25] } else { [1.0, 0.45, 0.1] }, 1.0);
            self.k.turned(v3(a.cos() * w * q, 0.0, a.sin() * d * q), &[(r * 0.5, 0.0), (r * 0.8, t * 0.22), (r * 0.45, t * 0.6), (0.0, t)], 6, [1.0, 0.8], &m);
        }
    }

    // -------------------------------------------------------------- washing

    fn wc(&mut self, bars: bool) {
        let d = self.d * 0.5;
        let (china, metal, linen) = (self.c.china, self.c.metal, self.c.linen);
        let seat = plain(if self.e < 5 { [0.32, 0.18, 0.1] } else { [0.95, 0.95, 0.94] }, 0.3);
        // foot, bowl, seat and lid
        let c = v3(0.0, 0.0, d - 0.28);
        self.k.turned(c - Vec3::Z * 0.06, &[(0.13, 0.0), (0.11, 0.05), (0.1, 0.16), (0.15, 0.27), (0.19, 0.36), (0.19, 0.4)], 14, [0.95, 1.3], &china);
        self.k.turned(c, &[(0.19, 0.385), (0.2, 0.4), (0.2, 0.415), (0.12, 0.42), (0.11, 0.4), (0.07, 0.28), (0.0, 0.26)], 14, [0.95, 1.28], &seat);
        self.k.soft([-0.18, 0.39, -d + 0.2], [0.18, 0.43, d - 0.44], 0.015, &seat);
        self.k.beam(v3(0.0, 0.42, -d + 0.22), v3(0.0, 0.83, -d + 0.2), Vec3::Z, 0.36, 0.022, &seat);
        self.k.soft([-0.11, 0.0, -d], [0.11, 0.38, -d + 0.3], 0.03, &china);
        if self.e < 5 {
            // a high cistern, a flush pipe and a chain
            self.k.soft([-0.22, 1.85, -d], [0.22, 2.15, -d + 0.2], 0.02, &china);
            self.k.tube(&[v3(0.0, 0.4, -d + 0.05), v3(0.0, 1.86, -d + 0.05)], 0.018, 6, &metal);
            self.k.tube(&[v3(0.2, 1.95, -d + 0.21), v3(0.2, 1.2, -d + 0.21)], 0.004, 4, &metal);
            self.k.soft([0.185, 1.1, -d + 0.195], [0.215, 1.2, -d + 0.225], 0.013, &china);
        } else {
            self.k.soft([-0.19, 0.42, -d], [0.19, 0.8, -d + 0.17], 0.03, &china);
            self.k.soft([-0.2, 0.8, -d], [0.2, 0.83, -d + 0.185], 0.012, &china);
            self.k.prism(v3(0.0, 0.0, -d + 0.09), 0.025, 0.83, 0.838, 10, &metal, true);
        }
        // paper roll
        self.k.tube(&[v3(0.26, 0.68, -d + 0.05), v3(0.37, 0.68, -d + 0.05)], 0.045, 9, &linen);
        if bars {
            for s in [-1.0f32, 1.0] {
                let x = s * 0.33;
                self.k.tube(&[v3(x, 0.7, -d), v3(x, 0.7, d - 0.05), v3(x, 0.82, d - 0.05), v3(x, 0.82, -d)], 0.016, 7, &metal);
            }
        }
    }

    fn stall(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let panel = if self.e >= 5 { plain([0.42, 0.52, 0.56], 0.4) } else { self.c.wood };
        let metal = self.c.metal;
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * (w - 0.01) - 0.01, 0.15, -d], [s * (w - 0.01) + 0.01, h, d], &panel);
            self.k.bx([s * (w - 0.03) - 0.02, 0.0, d - 0.04], [s * (w - 0.03) + 0.02, h + 0.05, d], &metal);
        }
        // front: a fixed pilaster and a door standing ajar inwards
        let dw = (self.w - 0.2).min(0.92);
        self.k.bx([-w, 0.15, d - 0.03], [w - dw - 0.06, h, d - 0.01], &panel);
        self.k.bx([-w, h, d - 0.035], [w, h + 0.05, d - 0.005], &metal);
        let mut door = Kb::default();
        door.bx([-dw, 0.15, -0.01], [0.0, h - 0.02, 0.01], &panel);
        door.bx([-dw + 0.05, 1.0, 0.01], [-dw + 0.09, 1.08, 0.03], &metal);
        self.k.place(&door, v3(w - 0.05, 0.0, d - 0.02), -0.35);
        // the pan at the back wall
        let wide = self.w > 1.3;
        let mut r = Rng::new(1);
        let mut o = F { k: Kb::default(), c: colours(self.e, self.tier, &mut r), r, e: self.e, tier: self.tier, analog: self.analog, w: 0.4, h: 0.8, d: 0.7 };
        o.wc(wide);
        self.k.place(&o.k, v3(if wide { -w + 0.5 } else { 0.0 }, 0.0, -d + 0.36), 0.0);
    }

    fn squat(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let (china, metal) = (self.c.china, self.c.metal);
        for (a, b, c, e) in [(-w, w, -d, -d + 0.1), (-w, w, d - 0.08, d), (-w, -0.1, -d + 0.1, d - 0.08), (0.1, w, -d + 0.1, d - 0.08)] {
            self.k.bx([a, 0.0, c], [b, 0.05, e], &china);
        }
        self.k.bx([-0.1, 0.0, -d + 0.1], [0.1, 0.008, d - 0.08], &plain([0.75, 0.75, 0.72], 0.3));
        for s in [-1.0f32, 1.0] {
            self.k.soft([s * 0.16 - 0.05, 0.04, -0.1], [s * 0.16 + 0.05, 0.065, 0.16], 0.01, &china);
        }
        self.k.tube(&[v3(w, 0.5, -d), v3(w, 0.5, -d + 0.08), v3(w, 0.44, -d + 0.08)], 0.012, 5, &metal);
        self.k.turned(v3(w - 0.02, 0.0, -d + 0.14), &[(0.09, 0.0), (0.12, 0.22), (0.11, 0.22), (0.08, 0.03), (0.0, 0.03)], 10, [1.0; 2], &plain([0.25, 0.42, 0.6], 0.5));
    }

    fn privy(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark, linen) = (self.c.wood, self.c.dark, self.c.linen);
        self.k.bx([-w, 0.0, d - 0.05], [w, h - 0.03, d - 0.02], &wd);
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * (w - 0.015) - 0.015, 0.0, -d], [s * (w - 0.015) + 0.015, h - 0.03, d - 0.05], &wd);
        }
        // a seat board with a round hole
        let n = 16;
        for i in 0..n {
            let (a, b) = (i as f32 / n as f32 * TAU, (i + 1) as f32 / n as f32 * TAU);
            let edge = |t: f32| v3(t.cos(), 0.0, t.sin()) * (w / t.cos().abs().max(1e-4)).min(d / t.sin().abs().max(1e-4)) + Vec3::Y * h;
            let hole = |t: f32| v3(t.cos() * 0.13, h, t.sin() * 0.15);
            let p = [hole(a), edge(a), edge(b), hole(b)];
            self.k.quad_uv(p, p.map(|q| [q.x, q.z]), Vec3::Y, &wd, [1.0; 4]);
        }
        self.k.turned(Vec3::ZERO, &[(0.15, h), (0.15, h - 0.2), (0.0, h - 0.2)], 12, [0.87, 1.0], &plain([0.03, 0.025, 0.02], 1.0));
        self.k.bx([-w, h - 0.03, d - 0.02], [w, h, d], &dark);
        self.k.bx([w - 0.14, h, -d + 0.02], [w - 0.02, h + 0.12, -d + 0.14], &linen);
    }

    fn basin_bowl(&mut self, c: Vec3, w: f32, d: f32) {
        let (china, metal) = (self.c.china, self.c.metal);
        let r = w * 0.5;
        self.k.turned(c, &[(r * 0.35, -0.17), (r * 0.8, -0.08), (r, -0.01), (r, 0.0), (r * 0.84, 0.0), (r * 0.7, -0.06), (r * 0.3, -0.11), (0.0, -0.12)], 16, [1.0, d / w], &china);
        let z = c.z - d * 0.5;
        self.k.soft([c.x - w * 0.4, c.y - 0.1, z - 0.03], [c.x + w * 0.4, c.y + 0.005, z + 0.09], 0.02, &china);
        self.k.tube(&[v3(c.x, c.y, z + 0.04), v3(c.x, c.y + 0.12, z + 0.04), v3(c.x, c.y + 0.13, z + 0.14), v3(c.x, c.y + 0.1, z + 0.15)], 0.011, 7, &metal);
        if self.e < 5 {
            for s in [-1.0f32, 1.0] {
                self.k.soft([c.x + s * 0.1 - 0.02, c.y, z + 0.02], [c.x + s * 0.1 + 0.02, c.y + 0.05, z + 0.06], 0.012, &metal);
            }
        } else {
            self.k.tube(&[v3(c.x, c.y + 0.12, z + 0.04), v3(c.x, c.y + 0.17, z)], 0.007, 5, &metal);
        }
    }

    fn basin(&mut self) {
        let (d, h) = (self.d * 0.5, self.h);
        let (china, wd, dark, cloth2) = (self.c.china, self.c.wood, self.c.dark, self.c.cloth2);
        if self.e < 4 {
            // a washstand with a jug in its bowl
            self.legs(self.w, self.d, h - 0.1, 0.05, &dark);
            self.k.bx([-self.w * 0.5, h - 0.12, -d], [self.w * 0.5, h - 0.08, d], &wd);
            self.k.turned(v3(0.0, h - 0.08, 0.02), &[(0.08, 0.0), (0.19, 0.12), (0.18, 0.12), (0.0, 0.02)], 14, [1.0; 2], &china);
            self.pot(v3(0.0, h - 0.06, 0.02), 0.07, 0.24, &china);
            return;
        }
        if self.e >= 5 && self.tier >= 2 {
            // a small vanity unit
            let (unit, _) = self.kitchen_colours();
            self.k.bx([-self.w * 0.45, 0.25, -d], [self.w * 0.45, h - 0.1, d - 0.05], &unit);
            self.fronts(-self.w * 0.45, self.w * 0.45, 0.26, h - 0.12, d - 0.05, 1, 2, true, &unit);
            self.k.soft([-self.w * 0.5, h - 0.1, -d], [self.w * 0.5, h - 0.02, d], 0.02, &china);
        } else {
            self.k.turned(v3(0.0, 0.0, -0.05), &[(0.1, 0.0), (0.08, 0.06), (0.065, 0.4), (0.09, h - 0.16)], 12, [1.0; 2], &china);
        }
        self.basin_bowl(v3(0.0, h, 0.02), self.w * 0.96, self.d * 0.86);
        self.k.turned(v3(self.w * 0.38, h + 0.003, -d + 0.07), &[(0.03, 0.0), (0.032, 0.09), (0.012, 0.11), (0.012, 0.15), (0.0, 0.15)], 8, [1.0; 2], &cloth2);
    }

    fn basins(&mut self, public: bool) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let n = if public { (self.w / 0.6).round().max(1.0) as usize } else { 2 };
        let (unit, _) = self.kitchen_colours();
        let metal = self.c.metal;
        let top = dressed_stone([0.62, 0.61, 0.6]);
        if public {
            self.k.bx([-w, h - 0.22, d - 0.06], [w, h - 0.02, d - 0.03], &top);
            for s in [-1.0f32, 1.0] {
                self.k.bx([s * (w - 0.02) - 0.02, 0.45, -d], [s * (w - 0.02) + 0.02, h - 0.02, d - 0.03], &top);
            }
        } else {
            self.k.bx([-w, 0.1, -d], [w, h - 0.05, d - 0.03], &unit);
            self.fronts(-w, w, 0.11, h - 0.06, d - 0.03, 4, 1, false, &unit);
        }
        self.k.soft([-w, h - 0.05, -d], [w, h - 0.01, d], 0.01, &top);
        for i in 0..n {
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            self.basin_bowl(v3(x, h, 0.02), 0.44, 0.36);
        }
        // the mirror over them
        self.k.bx([-w + 0.04, h + 0.25, -d], [w - 0.04, h + 1.05, -d + 0.015], &metal);
        self.k.bx([-w + 0.05, h + 0.26, -d + 0.015], [w - 0.05, h + 1.04, -d + 0.018], &bright([0.95, 0.97, 0.98], 0.08));
    }

    fn shower(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (china, metal) = (self.c.china, self.c.metal);
        self.k.soft([-w, 0.0, -d], [w, 0.06, d], 0.02, &china);
        self.k.prism(Vec3::ZERO, 0.05, 0.06, 0.064, 10, &metal, true);
        // tiled back, glass sides, a sliding door left half open
        let tile = plain([0.72, 0.8, 0.82], 0.25);
        let (nx, ny) = ((self.w / 0.225).round() as usize, ((h - 0.06) / 0.3).round() as usize);
        for i in 0..nx {
            for j in 0..ny {
                let (a, y) = (-w + self.w * i as f32 / nx as f32, 0.06 + (h - 0.06) * j as f32 / ny as f32);
                self.k.bx([a + 0.002, y + 0.002, -d], [a + self.w / nx as f32 - 0.002, y + (h - 0.06) / ny as f32 - 0.002, -d + 0.01], &tile);
            }
        }
        let gl = clear_glass();
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * (w - 0.01) - 0.004, 0.06, -d], [s * (w - 0.01) + 0.004, h - 0.03, d], &gl);
        }
        self.k.bx([-w, 0.06, d - 0.02], [0.0, h - 0.03, d - 0.012], &gl);
        for y in [0.06, h - 0.03] {
            self.k.bx([-w, y, d - 0.03], [w, y + 0.025, d], &metal);
        }
        self.k.bx([-0.012, 0.06, d - 0.026], [0.012, h - 0.03, d - 0.006], &metal);
        self.k.tube(&[v3(0.0, 1.0, -d + 0.03), v3(0.0, h - 0.02, -d + 0.03), v3(0.0, h, -d + 0.1), v3(0.0, h, -d + 0.32)], 0.011, 6, &metal);
        self.k.turned(v3(0.0, h - 0.03, -d + 0.32), &[(0.0, -0.002), (0.1, 0.0), (0.1, 0.012), (0.02, 0.03)], 14, [1.0; 2], &metal);
        self.k.soft([-0.12, 1.02, -d + 0.01], [0.12, 1.07, -d + 0.07], 0.02, &metal);
    }

    fn bath(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (china, metal, wd, iron, towel) = (self.c.china, self.c.metal, self.c.wood, self.c.iron, self.c.cloth2);
        if self.e < 4 {
            // a coopered tub
            let e = [1.0, d / w];
            self.k.turned(Vec3::ZERO, &[(w * 0.86, 0.0), (w * 0.98, h), (w * 0.93, h), (w * 0.84, 0.35), (0.0, 0.35)], 18, e, &wd);
            for y in [0.1, h - 0.12] {
                let r = w * (0.86 + 0.12 * y / h) + 0.006;
                self.k.turned(Vec3::ZERO, &[(r, y), (r + 0.002, y + 0.04)], 18, e, &iron);
            }
            return;
        }
        // a shell of rounded rectangles: outside, rim, and down the inside; free-standing on claw feet in its day
        let free = self.e == 4;
        let foot = if free { 0.13 } else { 0.0 };
        let ring = |ins: f32, y: f32, k: f32| -> Vec<Vec3> {
            let (a, b) = (w - ins, d - ins);
            let r = k.min(b);
            let mut v = vec![];
            for (cx, cz, t0) in [(a - r, b - r, 0.0), (-a + r, b - r, FRAC_PI_2), (-a + r, -b + r, PI), (a - r, -b + r, PI + FRAC_PI_2)] {
                for i in 0..5 {
                    let t: f32 = t0 + FRAC_PI_2 * i as f32 / 4.0;
                    v.push(v3(cx + t.cos() * r, y, cz + t.sin() * r));
                }
            }
            v
        };
        let rad = if free { 0.33 } else { 0.03 };
        let mut rings = if free { vec![ring(0.12, foot, 0.25), ring(0.02, foot + 0.2, rad), ring(0.025, h - 0.03, rad), ring(0.0, h - 0.02, rad), ring(0.0, h, rad)] } else { vec![ring(0.02, 0.0, rad), ring(0.02, h - 0.03, rad), ring(0.0, h - 0.03, rad), ring(0.0, h, rad)] };
        rings.extend([ring(0.055, h, 0.26), ring(0.09, h - 0.1, 0.25), ring(0.16, foot + 0.14, 0.2), ring(0.24, foot + 0.1, 0.14)]);
        for q in rings.windows(2) {
            let n = q[0].len();
            for i in 0..n {
                let j = (i + 1) % n;
                let p = [q[0][i], q[1][i], q[1][j], q[0][j]];
                let nn = (p[1] - p[0]).cross(p[2] - p[0]) + (p[2] - p[0]).cross(p[3] - p[0]);
                self.k.quad_uv(p, [[0.0; 2]; 4], nn.normalize_or(Vec3::Y), &china, [1.0; 4]);
            }
        }
        let fl = &rings[rings.len() - 1];
        for i in 0..fl.len() {
            self.k.tri_uv([v3(0.0, foot + 0.1, 0.0), fl[(i + 1) % fl.len()], fl[i]], [[0.0; 2]; 3], Vec3::Y, &china);
        }
        if free {
            for (x, z) in CORNERS {
                self.k.tube(&[v3(x * (w - 0.18), 0.0, z * (d - 0.06)), v3(x * (w - 0.25), foot + 0.06, z * (d - 0.14))], 0.03, 6, &metal);
            }
        }
        let x = w - 0.07;
        self.k.tube(&[v3(x, h, 0.0), v3(x, h + 0.1, 0.0), v3(x - 0.12, h + 0.1, 0.0), v3(x - 0.13, h + 0.07, 0.0)], 0.014, 7, &metal);
        for s in [-1.0f32, 1.0] {
            self.k.soft([x - 0.025, h, s * 0.1 - 0.025], [x + 0.025, h + 0.06, s * 0.1 + 0.025], 0.014, &metal);
        }
        // a towel over the edge
        self.k.soft([-0.3, h - 0.28, d - 0.004], [0.06, h + 0.012, d + 0.014], 0.006, &towel);
        self.k.soft([-0.3, h, d - 0.1], [0.06, h + 0.014, d + 0.014], 0.006, &towel);
    }

    fn urinal(&mut self) {
        let d = self.d * 0.5;
        let (china, metal) = (self.c.china, self.c.metal);
        self.k.soft([-0.18, 0.55, -d], [0.18, 1.15, -d + 0.1], 0.04, &china);
        self.k.turned(v3(0.0, 0.55, -d + 0.14), &[(0.05, -0.06), (0.16, 0.05), (0.18, 0.18), (0.15, 0.18), (0.1, 0.06), (0.0, 0.03)], 14, [1.0, 1.05], &china);
        self.k.tube(&[v3(0.0, 1.13, -d + 0.05), v3(0.0, 1.35, -d + 0.05)], 0.014, 6, &metal);
        self.k.bx([0.21, 0.5, -d], [0.225, 1.3, d + 0.05], &plain([0.7, 0.74, 0.76], 0.4));
    }

    fn washer(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (metal, dark, iron, cloth2) = (self.c.metal, self.c.dark, self.c.iron, self.c.cloth2);
        if self.e < 5 {
            // a copper and a mangle
            self.k.bx([-w, 0.0, -d], [-w + 0.62, h - 0.15, d], &Mat::new(M_BRICK, [0.5, 0.3, 0.23]));
            self.k.turned(v3(-w + 0.31, h - 0.15, 0.0), &[(0.26, 0.0), (0.27, 0.05), (0.24, 0.05), (0.15, 0.01), (0.0, 0.005)], 14, [1.0; 2], &bright([0.72, 0.42, 0.25], 0.35));
            for s in [0.0, 0.55] {
                self.k.bx([w - 0.6 + s, 0.0, -0.05], [w - 0.55 + s, 1.05, 0.05], &iron);
            }
            for y in [0.8, 0.94] {
                self.k.tube(&[v3(w - 0.56, y, 0.0), v3(w - 0.04, y, 0.0)], 0.06, 10, &dark);
            }
            return;
        }
        let white = plain([0.92, 0.92, 0.92], 0.3);
        // the porthole, turned lying down and stood up to face the room
        let mut port = Kb::default();
        port.turned(Vec3::ZERO, &[(0.2, 0.0), (0.2, 0.025), (0.15, 0.03), (0.13, 0.012)], 18, [1.0; 2], &metal);
        port.turned(Vec3::ZERO, &[(0.14, 0.02), (0.0, 0.035)], 18, [1.0; 2], &plain([0.05, 0.06, 0.07], 0.22));
        for (a, b) in [(-w, -0.01), (0.01, w)] {
            let c = (a + b) * 0.5;
            self.k.soft([a, 0.02, -d], [b, h, d - 0.02], 0.015, &white);
            self.k.bx([a + 0.02, h - 0.12, d - 0.02], [b - 0.02, h - 0.02, d - 0.012], &plain([0.8, 0.81, 0.82], 0.35));
            self.k.place_q(&port, v3(c, 0.44, d - 0.022), Quat::from_rotation_x(FRAC_PI_2));
            self.k.bx([c + 0.12, h - 0.09, d - 0.015], [c + 0.17, h - 0.045, d + 0.008], &metal);
        }
        self.k.soft([-w + 0.1, h, -0.2], [-w + 0.55, h + 0.22, 0.15], 0.04, &cloth2);
    }

    fn pool(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let stone = dressed_stone([0.8, 0.77, 0.7]);
        let t = 0.3;
        for (a, b, c, e) in [(-w, w, -d, -d + t), (-w, w, d - t, d), (-w, -w + t, -d + t, d - t), (w - t, w, -d + t, d - t)] {
            self.k.soft([a, 0.0, c], [b, h, e], 0.03, &stone);
        }
        // mosaic floor under the water
        let (nx, nz) = (8, 6);
        let (sx, sz) = ((self.w - 2.0 * t) / nx as f32, (self.d - 2.0 * t) / nz as f32);
        for i in 0..nx {
            for j in 0..nz {
                let (a, z) = (-w + t + sx * i as f32, -d + t + sz * j as f32);
                self.k.bx([a, 0.0, z], [a + sx, 0.02, z + sz], &plain(if (i + j) % 2 == 0 { [0.3, 0.5, 0.6] } else { [0.55, 0.7, 0.74] }, 0.4));
            }
        }
        self.k.bx([-w + t, h - 0.09, -d + t], [w - t, h - 0.08, d - t], &Mat::new(M_GLASS, [0.55, 0.8, 0.82]).layer(CLEAR));
    }

    // -------------------------------------------------------------- work

    fn workbench(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark, pale, iron, metal, cloth) = (self.c.wood, self.c.dark, self.c.pale, self.c.iron, self.c.metal, self.c.cloth);
        self.k.bx([-w, h - 0.08, -d], [w, h, d], &wd);
        self.legs(self.w - 0.1, self.d - 0.06, h - 0.08, 0.1, &dark);
        self.k.bx([-w + 0.08, 0.2, -d + 0.04], [w - 0.08, 0.24, d - 0.08], &dark);
        self.k.bx([-w, h, -d], [w, h + 0.55, -d + 0.02], &dark);
        // a vice, a plane, a saw and hammers on the back board
        self.k.bx([w - 0.45, h - 0.2, d], [w - 0.2, h + 0.02, d + 0.06], &iron);
        self.k.tube(&[v3(w - 0.32, h - 0.1, d + 0.06), v3(w - 0.32, h - 0.1, d + 0.18)], 0.014, 6, &iron);
        self.k.tube(&[v3(w - 0.42, h - 0.1, d + 0.17), v3(w - 0.22, h - 0.1, d + 0.17)], 0.008, 5, &iron);
        self.k.soft([-0.2, h, -0.05], [0.08, h + 0.07, 0.03], 0.015, &pale);
        for i in 0..4 {
            let x = -w + 0.25 + i as f32 * 0.2;
            self.k.bx([x - 0.012, h + 0.14, -d + 0.02], [x + 0.012, h + 0.44, -d + 0.045], &pale);
            self.k.bx([x - 0.055, h + 0.42, -d + 0.02], [x + 0.055, h + 0.47, -d + 0.06], &iron);
        }
        self.k.beam(v3(w - 0.75, h + 0.25, -d + 0.03), v3(w - 0.25, h + 0.32, -d + 0.03), Vec3::Z, 0.1, 0.006, &metal);
        for i in 0..3 {
            let x = -w + 0.3 + i as f32 * 0.4;
            self.k.bx([x, 0.24, -0.15], [x + 0.3, 0.38 + 0.05 * (i % 2) as f32, 0.15], &cloth);
        }
    }

    fn anvil(&mut self) {
        let iron = plain([0.13, 0.13, 0.14], 0.45);
        let (h, wd, pale) = (self.h, self.c.dark, self.c.pale);
        self.k.prism(Vec3::ZERO, 0.17, 0.0, h - 0.3, 12, &wd, true);
        self.k.bx([-0.13, h - 0.3, -0.1], [0.13, h - 0.24, 0.1], &iron);
        self.k.bx([-0.07, h - 0.24, -0.06], [0.07, h - 0.11, 0.06], &iron);
        self.k.bx([-0.18, h - 0.11, -0.065], [0.14, h, 0.065], &iron);
        self.k.tube(&[v3(0.13, h - 0.045, 0.0), v3(0.21, h - 0.04, 0.0)], 0.042, 8, &iron);
        self.k.tube(&[v3(0.21, h - 0.04, 0.0), v3(0.3, h - 0.03, 0.0)], 0.022, 8, &iron);
        // a hammer left on it
        self.k.tube(&[v3(-0.1, h + 0.025, -0.03), v3(0.12, h + 0.03, 0.16)], 0.012, 6, &pale);
        self.k.bx([-0.15, h, -0.06], [-0.06, h + 0.05, -0.01], &iron);
    }

    fn machine(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let body = plain(if self.e < 5 { [0.14, 0.2, 0.17] } else { [0.35, 0.46, 0.5] }, 0.45);
        let (iron, metal) = (self.c.iron, self.c.metal);
        self.k.bx([-w, 0.0, -d], [w, 0.14, d], &iron);
        self.k.soft([-w + 0.05, 0.12, -d + 0.05], [w * 0.35, h, d - 0.12], 0.05, &body);
        self.k.soft([w * 0.3, 0.12, -d + 0.1], [w - 0.05, h * 0.62, d - 0.08], 0.05, &body);
        self.k.bx([-w * 0.7, h * 0.42, d - 0.13], [w * 0.05, h * 0.85, d - 0.112], &plain([0.05, 0.07, 0.08], 0.22));
        self.k.bx([-w * 0.75, h * 0.38, d - 0.13], [w * 0.1, h * 0.42, d - 0.08], &metal);
        for (i, c) in [[0.75, 0.12, 0.1], [0.2, 0.6, 0.25], [0.85, 0.7, 0.15], [0.8, 0.8, 0.8]].into_iter().enumerate() {
            let x = w * 0.45 + i as f32 * 0.09;
            self.k.bx([x, h * 0.5, d - 0.09], [x + 0.045, h * 0.5 + 0.045, d - 0.06], &plain(c, 0.4));
        }
        if self.e < 5 {
            // a flywheel
            let mut wheel = Kb::default();
            wheel.turned(Vec3::ZERO, &[(0.42, -0.05), (0.5, -0.05), (0.5, 0.05), (0.42, 0.05), (0.42, -0.05)], 20, [1.0; 2], &iron);
            for i in 0..3 {
                let a = i as f32 * PI / 3.0;
                wheel.tube(&[v3(a.cos(), 0.0, a.sin()) * 0.44, v3(-a.cos(), 0.0, -a.sin()) * 0.44], 0.025, 5, &iron);
            }
            self.k.place_q(&wheel, v3(w, h * 0.45, 0.0), Quat::from_rotation_z(FRAC_PI_2));
        } else {
            self.k.prism(v3(-w * 0.6, 0.0, -d * 0.4), 0.03, h - 0.02, h + 0.2, 8, &metal, false);
            self.k.prism(v3(-w * 0.6, 0.0, -d * 0.4), 0.045, h + 0.2, h + 0.35, 10, &plain([0.9, 0.55, 0.1], 0.4), true);
        }
    }

    fn pallet_rack(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let pine = self.c.pale;
        let (blue, orange) = if self.e < 5 { (self.c.dark, self.c.wood) } else { (plain([0.12, 0.22, 0.42], 0.5), plain([0.85, 0.4, 0.1], 0.5)) };
        for x in [-w + 0.05, w - 0.05] {
            for z in [-d + 0.05, d - 0.05] {
                self.k.bx([x - 0.05, 0.0, z - 0.04], [x + 0.05, h, z + 0.04], &blue);
            }
            for i in 0..3 {
                let y = h * i as f32 / 3.0;
                self.k.beam(v3(x, y + 0.1, -d + 0.05), v3(x, y + h / 3.0 - 0.1, d - 0.05), Vec3::X, 0.05, 0.03, &blue);
            }
        }
        for l in 0..3 {
            let y = h * l as f32 / 3.0;
            if l > 0 {
                for z in [-d + 0.03, d - 0.07] {
                    self.k.bx([-w + 0.1, y - 0.12, z], [w - 0.1, y, z + 0.04], &orange);
                }
            }
            for i in 0..2 {
                if self.r.chance(0.18) {
                    continue;
                }
                let c = -w + 0.1 + (self.w - 0.2) * (i as f32 + 0.5) / 2.0;
                // a pallet and its load
                for k in 0..4 {
                    let z = -d + 0.08 + (self.d - 0.16) * k as f32 / 4.0;
                    self.k.bx([c - 0.55, y + 0.1, z], [c + 0.55, y + 0.125, z + 0.2], &pine);
                }
                for x in [-0.5, -0.05, 0.4] {
                    self.k.bx([c + x, y, -d + 0.08], [c + x + 0.1, y + 0.1, d - 0.08], &pine);
                }
                let load = self.r.range([0.45, 0.95]);
                let ny = (load / 0.4).round().max(1.0);
                for a in 0..2 {
                    for b in 0..ny as usize {
                        self.k.bx([c - 0.53 + 0.53 * a as f32 + 0.004, y + 0.125 + load / ny * b as f32, -d + 0.1], [c + 0.53 * a as f32 - 0.004, y + 0.121 + load / ny * (b + 1) as f32, d - 0.1], &plain([0.66, 0.5, 0.33], 0.9));
                    }
                }
            }
        }
    }

    fn barrel(&mut self, c: Vec3, r: f32, h: f32, lying: bool) {
        let (wd, iron, pale) = (self.c.wood, self.c.iron, self.c.pale);
        let mut b = Kb::default();
        b.turned(Vec3::ZERO, &[(0.0, 0.03), (r * 0.8, 0.03), (r * 0.8, 0.0), (r * 0.84, 0.0), (r, h * 0.35), (r, h * 0.65), (r * 0.84, h), (r * 0.8, h), (r * 0.8, h - 0.03), (0.0, h - 0.03)], 14, [1.0; 2], &wd);
        for (y, k) in [(0.05, 0.875), (h * 0.28, 0.97), (h * 0.7, 0.97), (h - 0.09, 0.875)] {
            b.turned(Vec3::ZERO, &[(r * k + 0.006, y), (r * k + 0.008, y + 0.04)], 14, [1.0; 2], &iron);
        }
        if lying {
            // on its side, its head and spigot to the front
            b.tube(&[v3(0.0, h - 0.03, r * 0.5), v3(0.0, h + 0.07, r * 0.5)], 0.018, 6, &pale);
            self.k.place_q(&b, c - Vec3::Z * h * 0.5, Quat::from_rotation_x(FRAC_PI_2));
        } else {
            self.k.place(&b, c, 0.0);
        }
    }

    fn barrels(&mut self) {
        let (w, d) = (self.w * 0.5, self.d);
        let r = (self.w / 6.0).min(0.27);
        let n = (self.w / (r * 2.05)).floor().max(1.0) as usize;
        let len = (d - 0.05).min(0.8);
        let dark = self.c.dark;
        if self.r.chance(0.5) {
            // two tiers on a stillage
            for z in [-d * 0.25, d * 0.25] {
                self.k.bx([-w, 0.0, z - 0.05], [w, 0.12, z + 0.05], &dark);
            }
            for i in 0..n {
                self.barrel(v3(-w + r + 0.02 + i as f32 * r * 2.04, 0.1 + r, 0.0), r, len, true);
            }
            for i in 0..n - 1 {
                self.barrel(v3(-w + r * 2.0 + 0.02 + i as f32 * r * 2.04, 0.1 + r * 2.74, 0.0), r, len, true);
            }
        } else {
            for i in 0..n {
                let h = self.r.range([0.75, 0.92]);
                self.barrel(v3(-w + r + i as f32 * r * 2.05, 0.0, -d * 0.1), r, h, false);
            }
        }
    }

    fn sacks(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        for (row, n, y) in [(0, 3, 0.0f32), (1, 3, 0.24), (2, 2, 0.48), (3, 1, 0.7)] {
            for i in 0..n {
                let bw = (self.w - 0.05) / 3.0;
                let x = -bw * n as f32 * 0.5 + bw * i as f32 + self.r.range([-0.03, 0.03]);
                let m = plain(shade([0.72, 0.62, 0.43], self.r.range([0.9, 1.08])), 1.0);
                let t = self.r.range([0.0, 0.05]);
                self.k.soft([(x + 0.005).max(-w), y, -d + 0.03 * row as f32 + t], [(x + bw - 0.005).min(w), y + 0.27, d - 0.05 - 0.08 * row as f32 - t], 0.12, &m);
            }
        }
    }

    fn manger(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let (wd, dark) = (self.c.wood, self.c.dark);
        let hay = Mat::new(M_THATCH, [0.76, 0.66, 0.36]);
        // straw on the floor, a trough and rack at the wall, partitions to the front
        self.k.soft([-w + 0.06, -0.02, -d + 0.4], [w - 0.06, 0.07, d], 0.04, &hay);
        self.k.bx([-w, 0.35, -d], [w, 0.4, -d + 0.45], &wd);
        self.k.bx([-w, 0.4, -d + 0.4], [w, 0.72, -d + 0.45], &wd);
        self.k.soft([-w + 0.05, 0.4, -d + 0.02], [w - 0.05, 0.66, -d + 0.4], 0.08, &hay);
        for i in 0..8 {
            let x = -w + self.w * (i as f32 + 0.5) / 8.0;
            self.k.beam(v3(x, 1.0, -d + 0.03), v3(x, 1.65, -d + 0.35), Vec3::X, 0.03, 0.03, &dark);
        }
        self.k.bx([-w, 1.63, -d + 0.32], [w, 1.69, -d + 0.38], &dark);
        self.k.soft([-w + 0.08, 1.15, -d + 0.02], [w - 0.08, 1.6, -d + 0.2], 0.08, &hay);
        for x in [-w + 0.03, w - 0.03] {
            for z in [-d + 0.05, 0.0, d - 0.06] {
                self.k.bx([x - 0.05, 0.0, z - 0.05], [x + 0.05, 1.35, z + 0.05], &dark);
            }
            for y in [0.3, 0.65, 1.0] {
                self.k.bx([x - 0.02, y, -d], [x + 0.02, y + 0.2, d], &wd);
            }
        }
    }

    fn hay(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let hay = Mat::new(M_THATCH, [0.78, 0.68, 0.36]);
        let pale = self.c.pale;
        if self.e >= 4 {
            for j in 0..3 {
                for i in 0..2 {
                    let y = h / 3.0 * j as f32;
                    self.k.soft([-w + w * i as f32 + 0.01, y, -d], [-w + w * (i + 1) as f32 - 0.01, y + h / 3.0 - 0.01, d - 0.12 * j as f32], 0.05, &hay);
                }
            }
        } else {
            self.k.soft([-w, -0.3, -d], [w, h * 0.55, d], 0.35, &hay);
            self.k.soft([-w * 0.75, 0.0, -d], [w * 0.7, h, d * 0.55], 0.45, &hay);
            self.k.tube(&[v3(w * 0.5, 0.0, d), v3(w * 0.3, 1.5, d * 0.5)], 0.016, 5, &pale);
        }
    }

    fn quern(&mut self) {
        let stone = dressed_stone([0.55, 0.53, 0.48]);
        let wd = self.c.wood;
        self.k.turned(Vec3::ZERO, &[(0.27, 0.0), (0.28, 0.14), (0.24, 0.16)], 16, [1.0; 2], &stone);
        self.k.turned(Vec3::ZERO, &[(0.24, 0.17), (0.23, 0.29), (0.06, 0.32), (0.05, 0.22), (0.0, 0.22)], 16, [1.0; 2], &stone);
        self.k.prism(v3(0.17, 0.0, 0.0), 0.015, 0.29, 0.44, 6, &wd, true);
        self.k.turned(Vec3::ZERO, &[(0.3, 0.0), (0.27, 0.02)], 12, [1.0; 2], &plain([0.8, 0.74, 0.58], 1.0));
    }

    fn loom(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, linen, cloth) = (self.c.wood, self.c.linen, self.c.cloth);
        for x in [-w + 0.06, w - 0.06] {
            self.k.beam(v3(x, 0.0, d * 0.4), v3(x, h, -d * 0.7), Vec3::X, 0.08, 0.07, &wd);
        }
        self.k.tube(&[v3(-w, h - 0.05, -d * 0.66), v3(w, h - 0.05, -d * 0.66)], 0.045, 8, &wd);
        self.k.tube(&[v3(-w, 0.9, d * 0.05), v3(w, 0.9, d * 0.05)], 0.025, 6, &wd);
        let (a, b) = (v3(0.0, h - 0.1, -d * 0.6), v3(0.0, h * 0.6, -d * 0.18));
        self.k.beam(a, b, v3(0.0, 0.35, 1.0), self.w - 0.35, 0.012, &cloth);
        let n = 16;
        for i in 0..n {
            let x = -w + 0.2 + (self.w - 0.4) * i as f32 / (n - 1) as f32;
            self.k.tube(&[v3(x, h * 0.6, -d * 0.17), v3(x, 0.32, d * 0.25)], 0.003, 3, &linen);
            if i % 2 == 0 {
                self.k.soft([x - 0.03, 0.2, d * 0.25 - 0.02], [x + 0.03, 0.32, d * 0.25 + 0.02], 0.018, &plain([0.55, 0.42, 0.33], 1.0));
            }
        }
    }

    // -------------------------------------------------------------- shops and public rooms

    fn gondola(&mut self) {
        // two runs of shelves back to back
        let d = self.d;
        self.d = d * 0.5;
        for (z, yaw) in [(d * 0.25, 0.0), (-d * 0.25, PI)] {
            let k = self.apart(|f| f.shelves("goods"));
            self.k.place(&k, v3(0.0, 0.0, z), yaw);
        }
    }

    fn stall_market(&mut self) {
        let s = PropSpec { kind: "market_stall".into(), era: "medieval".into(), seed: self.r.next_u64() % 4 };
        let mut k = Kb::default();
        k.m = prop_m(&s).0;
        self.k.place(&k, Vec3::ZERO, PI);
    }

    fn pew(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark) = (self.c.wood, self.c.dark);
        self.k.bx([-w, 0.41, -d + 0.05], [w, 0.45, d - 0.03], &wd);
        self.k.beam(v3(-w, 0.66, -d + 0.055), v3(w, 0.66, -d + 0.055), v3(0.0, 0.15, 1.0), h - 0.43, 0.025, &wd);
        self.k.bx([-w, h - 0.02, -d - 0.03], [w, h + 0.015, -d + 0.05], &dark);
        self.k.bx([-w, 0.0, -d + 0.2], [w, 0.41, -d + 0.22], &dark);
        for x in [-w + 0.025, w - 0.025] {
            self.k.soft([x - 0.025, 0.0, -d], [x + 0.025, h + 0.04, d - 0.08], 0.02, &dark);
        }
        // the shelf for the books of the row behind
        self.k.bx([-w, 0.62, -d - 0.13], [w, 0.64, -d + 0.01], &wd);
    }

    fn altar(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let stone = dressed_stone([0.82, 0.79, 0.72]);
        let (linen, metal, cloth) = (self.c.linen, self.c.metal, self.c.cloth);
        self.k.bx([-w - 0.3, 0.0, -d], [w + 0.3, 0.12, d + 0.3], &stone);
        self.k.bx([-w + 0.12, 0.12, -d + 0.15], [w - 0.12, h - 0.08, d - 0.12], &stone);
        self.k.soft([-w, h - 0.09, -d + 0.05], [w, h - 0.005, d], 0.015, &stone);
        // cloth, cross and candlesticks
        self.k.bx([-w * 0.8, h - 0.007, -d + 0.05], [w * 0.8, h + 0.003, d + 0.004], &linen);
        self.k.bx([-w * 0.3, h * 0.35, d], [w * 0.3, h + 0.004, d + 0.008], &cloth);
        self.k.bx([-0.02, h, -0.02], [0.02, h + 0.65, 0.02], &metal);
        self.k.bx([-0.17, h + 0.4, -0.018], [0.17, h + 0.44, 0.018], &metal);
        self.k.turned(v3(0.0, h, 0.0), &[(0.09, 0.0), (0.03, 0.05)], 10, [1.0; 2], &metal);
        for s in [-1.0f32, 1.0] {
            let p = v3(s * w * 0.62, h, 0.0);
            self.k.turned(p, &[(0.07, 0.0), (0.02, 0.05), (0.03, 0.14), (0.015, 0.2), (0.04, 0.25)], 10, [1.0; 2], &metal);
            self.k.prism(p, 0.018, 0.25, 0.5, 8, &linen, true);
        }
    }

    fn lectern(&mut self) {
        let (wd, dark, linen, h) = (self.c.wood, self.c.dark, self.c.linen, self.h);
        self.k.bx([-0.25, 0.0, -0.22], [0.25, 0.06, 0.22], &dark);
        self.k.turned(Vec3::ZERO, &[(0.12, 0.06), (0.05, 0.14), (0.07, 0.5), (0.045, 0.6), (0.09, h - 0.12)], 8, [1.0; 2], &wd);
        self.k.beam(v3(-0.28, h - 0.04, 0.0), v3(0.28, h - 0.04, 0.0), v3(0.0, 1.0, -0.4), 0.46, 0.03, &wd);
        self.k.beam(v3(-0.2, h - 0.01, 0.0), v3(0.2, h - 0.01, 0.0), v3(0.0, 1.0, -0.4), 0.3, 0.035, &linen);
    }

    fn mihrab(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (stone, blue) = (dressed_stone([0.84, 0.8, 0.68]), plain([0.1, 0.3, 0.45], 0.3));
        let (wd, dark) = (self.c.wood, self.c.dark);
        // a niche with a pointed arch in a tiled frame at the left, the minbar's steps at the right
        let c = -w + 0.72;
        let (z0, z1) = (-d, -d + 0.22);
        for s in [-1.0f32, 1.0] {
            self.k.bx([c + s * 0.6 - 0.12, 0.0, z0], [c + s * 0.6 + 0.12, h - 0.28, z1 + 0.02], &blue);
            self.k.prism(v3(c + s * 0.44, 0.0, z1 - 0.02), 0.045, 0.0, 1.55, 8, &stone, true);
        }
        self.k.bx([c - 0.72, h - 0.28, z0], [c + 0.72, h, z1 + 0.02], &blue);
        self.k.bx([c - 0.48, 0.0, z0], [c + 0.48, h - 0.28, z0 + 0.03], &plain([0.12, 0.38, 0.4], 0.35));
        let n = 6;
        for i in 0..n {
            let (a, b) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
            let y = |t: f32| 1.55 + (h - 1.9) * (1.0 - (1.0 - t).powf(1.6));
            for s in [-1.0f32, 1.0] {
                let p = [v3(c + s * 0.48 * (1.0 - a), y(a), z1), v3(c + s * 0.48 * (1.0 - b), y(b), z1), v3(c + s * 0.48 * (1.0 - b), h - 0.28, z1), v3(c + s * 0.48 * (1.0 - a), h - 0.28, z1)];
                self.k.quad_uv(p, p.map(|q| [q.x, q.y]), Vec3::Z, &stone, [1.0; 4]);
            }
        }
        for i in 0..6 {
            let z = d - 0.16 * i as f32;
            self.k.bx([w - 0.85, 0.0, z - 0.16], [w - 0.05, 0.22 * (i + 1) as f32, z], &wd);
        }
        for x in [w - 0.87, w - 0.03] {
            self.k.beam(v3(x, 0.8, d - 0.05), v3(x, 2.0, -d + 0.1), Vec3::X, 0.12, 0.03, &dark);
        }
    }

    fn shrine(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let red = Mat::new(M_PAINT, [0.55, 0.12, 0.08]);
        let (gold, dark) = (bright([0.9, 0.68, 0.28], 0.3), self.c.dark);
        self.k.bx([-w, 0.0, -d], [w, 0.5, d], &red);
        self.k.soft([-w - 0.04, 0.5, -d], [w + 0.04, 0.56, d + 0.03], 0.015, &dark);
        for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 0.45), (-1.0f32, 0.45f32)] {
            self.k.prism(v3(x * (w - 0.12), 0.0, z * (d - 0.12)), 0.05, 0.56, h - 0.25, 10, &red, false);
        }
        self.k.bx([-w + 0.05, h - 0.27, -d], [w - 0.05, h - 0.2, d * 0.6], &gold);
        self.k.cone(v3(0.0, 0.0, -d * 0.2), w * 1.35, h - 0.2, h + 0.35, 4, &Mat::new(M_SLATE, [0.2, 0.2, 0.22]), FRAC_PI_4);
        self.k.bx([-w + 0.12, 0.56, -d], [w - 0.12, h - 0.27, -d + 0.04], &gold);
        // a seated figure, an incense bowl, lamps
        self.k.turned(v3(0.0, 0.56, -d * 0.35), &[(0.3, 0.0), (0.3, 0.08), (0.24, 0.1), (0.3, 0.16), (0.27, 0.26), (0.16, 0.36), (0.17, 0.5), (0.13, 0.62), (0.05, 0.66), (0.09, 0.72), (0.09, 0.82), (0.04, 0.9), (0.0, 0.92)], 14, [1.0, 0.75], &gold);
        self.k.turned(v3(0.0, 0.56, d * 0.6), &[(0.06, 0.0), (0.12, 0.08), (0.1, 0.08), (0.0, 0.03)], 12, [1.0; 2], &gold);
        for s in [-1.0f32, 1.0] {
            self.table_lamp(v3(s * w * 0.6, 0.56, d * 0.6));
        }
    }

    fn statue(&mut self) {
        let h = self.h;
        let stone = dressed_stone([0.82, 0.8, 0.75]);
        let p = h * 0.33;
        let r = self.w.min(self.d) * 0.5;
        self.k.bx([-r, 0.0, -r], [r, p * 0.14, r], &stone);
        self.k.bx([-r * 0.8, p * 0.14, -r * 0.8], [r * 0.8, p * 0.88, r * 0.8], &stone);
        self.k.soft([-r * 0.95, p * 0.86, -r * 0.95], [r * 0.95, p, r * 0.95], 0.03, &stone);
        // a draped standing figure, one arm raised
        let s = (h - p) / 1.85;
        let at = |y: f32| p + y * s;
        let prof = [(0.26, 0.0), (0.22, 0.1), (0.19, 0.6), (0.21, 0.9), (0.17, 1.1), (0.23, 1.4), (0.12, 1.52), (0.055, 1.56), (0.06, 1.6), (0.1, 1.68), (0.1, 1.78), (0.0, 1.86)].map(|(r, y)| (r * s, at(y)));
        self.k.turned(Vec3::ZERO, &prof, 14, [1.0, 0.72], &stone);
        for i in 0..7 {
            let a = i as f32 / 7.0 * PI;
            self.k.tube(&[v3(a.cos() * 0.24 * s, at(0.02), a.sin() * 0.18 * s), v3(a.cos() * 0.17 * s, at(1.05), a.sin() * 0.13 * s)], 0.018 * s, 5, &stone);
        }
        self.k.tube(&[v3(-0.2 * s, at(1.4), 0.0), v3(-0.3 * s, at(1.12), 0.06 * s), v3(-0.14 * s, at(0.95), 0.2 * s)], 0.055 * s, 7, &stone);
        self.k.tube(&[v3(0.2 * s, at(1.4), 0.0), v3(0.38 * s, at(1.5), 0.08 * s), v3(0.42 * s, at(1.78), 0.14 * s)], 0.05 * s, 7, &stone);
    }

    fn board(&mut self) {
        let (w, h) = (self.w * 0.5, self.h);
        let white = self.e >= 5;
        let face = if white { plain([0.95, 0.95, 0.95], 0.25) } else { plain([0.08, 0.15, 0.12], 0.8) };
        let fr = if white { self.c.metal } else { self.c.wood };
        self.k.bx([-w, 0.0, -0.025], [w, h, 0.005], &fr);
        self.k.bx([-w + 0.04, 0.04, 0.005], [w - 0.04, h - 0.04, 0.008], &face);
        self.k.bx([-w * 0.9, 0.0, 0.0], [w * 0.9, 0.02, 0.09], &fr);
        // writing: a heading and some lines
        let ink = plain(if white { [0.12, 0.2, 0.5] } else { [0.85, 0.85, 0.8] }, 0.9);
        for i in 0..5 {
            let y = h * (0.82 - 0.13 * i as f32);
            let l = self.r.range([0.25, 0.75]) * w;
            self.k.bx([-w * 0.85, y, 0.008], [-w * 0.85 + l, y + if i == 0 { 0.05 } else { 0.018 }, 0.0095], &ink);
        }
    }

    fn seat_row(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let (cloth, iron, dark) = (plain([0.42, 0.08, 0.09], 0.95), self.c.iron, self.c.dark);
        let n = (self.w / 0.56).floor().max(1.0) as usize;
        let p = self.w / n as f32;
        for i in 0..=n {
            let x = -w + p * i as f32;
            let (a, b) = ((x - 0.03).max(-w), (x + 0.03).min(w));
            self.k.bx([a, 0.0, -d + 0.05], [b, 0.6, d - 0.1], &iron);
            self.k.bx([a, 0.6, -d + 0.05], [b, 0.64, d - 0.05], &dark);
        }
        for i in 0..n {
            let x = -w + p * i as f32;
            self.k.soft([x + 0.035, 0.36, -d + 0.1], [x + p - 0.035, 0.48, d], 0.04, &cloth);
            self.k.soft([x + 0.035, 0.42, -d], [x + p - 0.035, self.h + 0.05, -d + 0.13], 0.04, &cloth);
        }
    }

    fn stage(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark) = (self.c.wood, self.c.dark);
        let n = (self.d / 0.25).round() as usize;
        for i in 0..n {
            let z = -d + self.d * i as f32 / n as f32;
            self.k.bx([-w, h - 0.05, z + 0.002], [w, h, z + self.d / n as f32 - 0.002], if i % 3 == 0 { &dark } else { &wd });
        }
        self.k.bx([-w + 0.05, 0.0, -d], [w - 0.05, h - 0.05, d - 0.05], &plain([0.05, 0.045, 0.05], 0.9));
        self.k.bx([-w, h - 0.18, d - 0.06], [w, h - 0.05, d - 0.02], &dark);
        // tabs either side, a border over, a black back cloth
        let red = plain([0.42, 0.06, 0.08], 0.95);
        let top = h + 3.6;
        self.k.drape(-w, -w + 1.2, -0.2, top, h, 0.16, &red);
        self.k.drape(w - 1.2, w, -0.2, top, h, 0.16, &red);
        self.k.drape(-w, w, -d + 0.15, top, h, 0.2, &plain([0.06, 0.06, 0.07], 0.95));
        self.k.drape(-w, w, -0.15, top + 0.5, top - 0.1, 0.16, &red);
        for i in 0..3 {
            let z = d + 0.28 * i as f32;
            self.k.bx([-0.6, 0.0, z], [0.6, h * (3 - i) as f32 / 4.0, z + 0.28], &dark);
        }
    }

    // -------------------------------------------------------------- decor

    fn rug(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let (a, b, c) = (self.c.cloth, self.c.cloth2, self.c.linen);
        let mut y = 0.006;
        // nested borders; a medallion or stripes in the field
        for (ins, m) in [(0.0, a), (0.09, b), (0.13, a), (0.2, c), (0.22, a)] {
            if w - ins > 0.1 && d - ins > 0.1 {
                self.k.bx([-w + ins, 0.0, -d + ins], [w - ins, y, d - ins], &m);
                y += 0.0012;
            }
        }
        if self.e >= 5 && self.r.chance(0.5) {
            for i in 0..5 {
                let x = (-0.8 + 0.4 * i as f32) * (w - 0.3);
                self.k.bx([x - 0.03, 0.0, -d + 0.26], [x + 0.03, y, d - 0.26], &b);
            }
        } else {
            for (k, m) in [(0.62, b), (0.5, c), (0.42, a), (0.18, b)] {
                self.k.turned(Vec3::ZERO, &[((w - 0.25) * k, y), (0.0, y)], 4, [1.0, (d - 0.25) / (w - 0.25)], &m);
                y += 0.0012;
            }
        }
        for s in [-1.0f32, 1.0] {
            for i in 0..18 {
                let z = -d + self.d * (i as f32 + 0.5) / 18.0;
                self.k.bx([s * w, 0.0, z - 0.012], [s * (w + 0.05), 0.004, z + 0.012], &c);
            }
        }
    }

    fn plant(&mut self) {
        let h = self.h;
        let clay = plain([0.6, 0.35, 0.22], 0.8);
        let pot = if self.e < 5 { clay } else { [self.c.china, self.c.iron, clay][self.r.int(0, 2) as usize] };
        let r = self.w.min(self.d) * 0.42;
        self.k.turned(Vec3::ZERO, &[(r * 0.72, 0.0), (r, h * 0.26), (r * 0.9, h * 0.26), (r * 0.85, h * 0.22), (0.0, h * 0.22)], 12, [1.0; 2], &pot);
        let c = if self.r.chance(0.5) { [0.16, 0.34, 0.13] } else { [0.25, 0.42, 0.18] };
        // arching blades: each leaf a folded strip of three quads
        for i in 0..15 {
            let a = i as f32 * 2.4;
            let up = self.r.range([0.55, 1.0]);
            let out = self.r.range([0.2, 0.34]) * (1.3 - up * 0.6);
            let m = plain(shade(c, self.r.range([0.75, 1.25])), 0.45);
            let (dir, side) = (v3(a.cos(), 0.0, a.sin()), v3(-a.sin(), 0.0, a.cos()));
            let y0 = h * 0.22;
            let p = |t: f32| dir * out * t * t + Vec3::Y * (y0 + (h - y0) * up * (t * 1.55 - 0.55 * t * t));
            let wd = |t: f32| 0.055 * (PI * (t * 0.85 + 0.1)).sin();
            for k in 0..3 {
                let (t0, t1) = (k as f32 / 3.0, (k + 1) as f32 / 3.0);
                let q = [p(t0) - side * wd(t0), p(t0) + side * wd(t0), p(t1) + side * wd(t1), p(t1) - side * wd(t1)];
                let nn = side.cross(q[3] - q[0]).normalize_or(Vec3::Y);
                self.k.quad_uv(q, [[0.0; 2]; 4], nn, &m, [0.7, 0.7, 1.0, 1.0]);
                self.k.quad_uv(q, [[0.0; 2]; 4], -nn, &m, [0.6, 0.6, 0.9, 0.9]);
            }
        }
    }

    fn picture(&mut self) {
        let (w, h) = (self.w * 0.5, self.h);
        let (linen, cloth) = (self.c.linen, self.c.cloth);
        let fr = if self.e < 5 { bright([0.8, 0.6, 0.28], 0.4) } else { [self.c.iron, self.c.pale, self.c.linen][self.r.int(0, 2) as usize] };
        let t = 0.035;
        for (a, b, c, d) in [(-w, w, 0.0, t), (-w, w, h - t, h), (-w, -w + t, t, h - t), (w - t, w, t, h - t)] {
            self.k.bx([a, c, -0.02], [b, d, 0.015], &fr);
        }
        self.k.bx([-w + t, t, -0.02], [w - t, h - t, 0.0], &linen);
        let m = if self.e < 5 { 0.0 } else { 0.05 };
        let (x0, x1, y0, y1) = (-w + t + m, w - t - m, t + m, h - t - m);
        match self.r.int(0, 2) {
            0 => {
                // a landscape: sky, far hills, near field, a sun
                for (i, (c, y)) in [([0.62, 0.72, 0.78], 1.0), ([0.42, 0.52, 0.58], 0.55), ([0.33, 0.42, 0.27], 0.42), ([0.5, 0.45, 0.24], 0.22)].into_iter().enumerate() {
                    self.k.bx([x0, y0, 0.0], [x1, y0 + (y1 - y0) * y, 0.002 + i as f32 * 0.001], &plain(c, 0.6));
                }
                self.k.bx([x1 - 0.17, y1 - 0.12, 0.0], [x1 - 0.11, y1 - 0.06, 0.004], &plain([0.95, 0.85, 0.6], 0.6));
            }
            1 => {
                // blocks of colour
                let mut p = vec![(x0, x1, y0, y1)];
                for i in 0..4 {
                    let (a, b, c, d) = p.remove(0);
                    let t = self.r.range([0.35, 0.65]);
                    if i % 2 == 0 {
                        p.extend([(a, a + (b - a) * t, c, d), (a + (b - a) * t, b, c, d)]);
                    } else {
                        p.extend([(a, b, c, c + (d - c) * t), (a, b, c + (d - c) * t, d)]);
                    }
                }
                let cs = [[0.75, 0.3, 0.2], [0.9, 0.85, 0.75], [0.2, 0.3, 0.4], [0.85, 0.62, 0.25], [0.45, 0.5, 0.45]];
                for (i, (a, b, c, d)) in p.into_iter().enumerate() {
                    self.k.bx([a, c, 0.0], [b, d, 0.003], &plain(cs[i % 5], 0.7));
                }
            }
            _ => {
                // a portrait: dark ground, shoulders and head
                self.k.bx([x0, y0, 0.0], [x1, y1, 0.002], &plain([0.2, 0.15, 0.11], 0.5));
                let k = (y1 - y0) * 0.5;
                self.k.soft([-k * 0.55, y0, 0.0], [k * 0.55, y0 + k * 0.85, 0.008], 0.004, &cloth);
                self.k.soft([-k * 0.24, y0 + k * 0.8, 0.0], [k * 0.24, y0 + k * 1.5, 0.012], 0.006, &plain([0.72, 0.54, 0.42], 0.6));
            }
        }
    }

    fn mirror(&mut self) {
        let (w, h) = (self.w * 0.5, self.h);
        let fr = if self.e < 5 { bright([0.8, 0.6, 0.28], 0.4) } else { self.c.metal };
        self.k.bx([-w, 0.0, -0.015], [w, h, 0.005], &fr);
        self.k.bx([-w + 0.025, 0.025, 0.005], [w - 0.025, h - 0.025, 0.008], &bright([0.66, 0.71, 0.74], 0.06));
    }

    fn tapestry(&mut self) {
        let (w, h) = (self.w * 0.5, self.h);
        let (a, b, dark) = (self.c.cloth, self.c.cloth2, self.c.dark);
        self.k.tube(&[v3(-w - 0.08, h, 0.0), v3(w + 0.08, h, 0.0)], 0.018, 6, &dark);
        self.k.bx([-w, 0.0, -0.012], [w, h - 0.01, -0.004], &a);
        self.k.bx([-w + 0.08, 0.08, -0.004], [w - 0.08, h - 0.09, -0.002], &b);
        self.k.bx([-w + 0.12, 0.12, -0.002], [w - 0.12, h - 0.13, 0.0], &a);
        for i in 0..3 {
            // heraldic lozenges
            let x = (i as f32 - 1.0) * w * 0.55;
            let (r, y) = (h * 0.2, h * 0.5);
            self.k.quad_uv([v3(x - r * 0.7, y, 0.002), v3(x, y - r, 0.002), v3(x + r * 0.7, y, 0.002), v3(x, y + r, 0.002)], [[0.0; 2]; 4], Vec3::Z, &b, [1.0; 4]);
        }
        for i in 0..20 {
            let x = -w + self.w * (i as f32 + 0.5) / 20.0;
            self.k.bx([x - 0.012, -0.06, -0.01], [x + 0.012, 0.0, -0.004], &b);
        }
    }

    fn niche(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, gold, linen) = (self.c.dark, bright([0.9, 0.68, 0.28], 0.35), self.c.linen);
        self.k.bx([-w, 0.0, -d], [w, 0.03, d], &wd);
        self.k.bx([-w, 0.0, -d], [w, h * 0.8, -d + 0.02], &wd);
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * (w - 0.012) - 0.012, 0.0, -d], [s * (w - 0.012) + 0.012, h * 0.8, d * 0.6], &wd);
            self.k.beam(v3(0.0, h, -0.01), v3(s * (w + 0.04), h * 0.76, -0.01), Vec3::Z, 0.025, d * 1.7, &wd);
        }
        self.k.turned(v3(0.0, 0.03, -0.02), &[(0.06, 0.0), (0.05, 0.12), (0.07, 0.2), (0.025, 0.24), (0.04, 0.29), (0.0, 0.35)], 9, [1.0, 0.7], &gold);
        self.k.prism(v3(w * 0.6, 0.03, d * 0.3), 0.012, 0.0, 0.08, 6, &linen, true);
    }

    fn switch(&mut self) {
        let (w, h, china) = (self.w * 0.5, self.h, self.c.china);
        self.k.bx([-w, 0.0, -0.01], [w, h, 0.0], &china);
        self.k.bx([-w * 0.45, h * 0.3, 0.0], [w * 0.45, h * 0.7, 0.006], &china);
    }

    fn hydroponics(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (white, metal) = (plain([0.88, 0.89, 0.9], 0.4), self.c.metal);
        let green = Mat::new(M_HEDGE, [0.26, 0.5, 0.18]);
        for (x, z) in CORNERS {
            self.k.bx([x * (w - 0.02) - 0.02, 0.0, z * (d - 0.02) - 0.02], [x * (w - 0.02) + 0.02, h, z * (d - 0.02) + 0.02], &metal);
        }
        for l in 0..4 {
            let y = 0.12 + (h - 0.2) * l as f32 / 4.0;
            self.k.soft([-w, y, -d], [w, y + 0.1, d], 0.02, &white);
            for i in 0..7 {
                let x = -w + self.w * (i as f32 + 0.5) / 7.0;
                let r = self.r.range([0.08, 0.12]);
                self.k.soft([x - r, y + 0.07, -r], [x + r, y + 0.1 + r * 1.6, r], r * 0.8, &green);
            }
            let t = y + (h - 0.2) / 4.0;
            self.k.bx([-w + 0.05, t - 0.03, -0.05], [w - 0.05, t - 0.015, 0.05], &plain([1.0, 0.8, 0.95], 0.5));
        }
    }

    // -------------------------------------------------------------- lights (drawn emissive: dark parts stay dark)

    fn lamp(&mut self, kind: &str) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        let glow = plain([1.0, 0.95, 0.86], 0.6);
        let (iron, metal) = (self.c.iron, plain([0.2, 0.15, 0.08], 0.4));
        match kind {
            // a hanging globe
            "bulb_pendant" => {
                self.k.prism(Vec3::ZERO, 0.05, h - 0.02, h, 10, &iron, false);
                self.k.tube(&[v3(0.0, h * 0.75, 0.0), v3(0.0, h, 0.0)], 0.006, 5, &iron);
                self.k.turned(Vec3::ZERO, &[(0.0, 0.0), (w * 0.5, h * 0.06), (w * 0.8, h * 0.3), (w * 0.5, h * 0.62), (w * 0.14, h * 0.72), (w * 0.14, h * 0.78)], 14, [1.0; 2], &glow);
            }
            // a drum of opal glass on the ceiling
            "led_ceiling" => {
                let r = w.min(0.22);
                self.k.turned(Vec3::ZERO, &[(0.0, 0.0), (r * 0.8, 0.004), (r * 0.97, h * 0.3), (r, h * 0.8)], 20, [1.0; 2], &glow);
                self.k.turned(Vec3::ZERO, &[(r, h * 0.7), (r * 1.06, h * 0.7), (r * 1.06, h)], 20, [1.0; 2], &iron);
            }
            // a black rail with lamp heads turned to the walls
            "track_spots" => {
                self.k.bx([-w, h - 0.03, -0.018], [w, h, 0.018], &iron);
                for (i, x) in [-0.8f32, -0.28, 0.28, 0.8].into_iter().enumerate() {
                    let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                    let (a, b) = (v3(x * w, h * 0.55, side * 0.01), v3(x * w, h * 0.12, side * 0.075));
                    self.k.tube(&[v3(x * w, h - 0.03, 0.0), a], 0.008, 5, &iron);
                    self.k.tube(&[a + (a - b) * 0.25, b], 0.034, 10, &iron);
                    self.k.tube(&[b, b + (b - a) * 0.04], 0.029, 10, &glow);
                }
            }
            "downlight" => {
                self.k.turned(Vec3::ZERO, &[(w * 0.72, h), (w * 0.72, h * 0.2), (w, 0.0), (w, h)], 16, [1.0; 2], &plain([0.93, 0.93, 0.92], 0.5));
                self.k.turned(Vec3::ZERO, &[(0.0, h * 0.3), (w * 0.72, h * 0.3)], 14, [1.0; 2], &glow);
            }
            // a fabric drum close under the ceiling
            "shade_light" => {
                let cloth = plain([1.0, 0.9, 0.74], 0.9);
                self.k.prism(Vec3::ZERO, 0.05, h - 0.02, h, 12, &metal, false);
                self.k.tube(&[v3(0.0, h * 0.6, 0.0), v3(0.0, h, 0.0)], 0.008, 6, &metal);
                self.k.turned(Vec3::ZERO, &[(0.0, 0.012), (w * 0.96, 0.012), (w, 0.0), (w * 0.96, h * 0.75), (0.0, h * 0.75)], 24, [1.0; 2], &cloth);
            }
            "led_panel" | "ambient_strip" => {
                self.k.bx([-w, 0.0, -d], [w, h, d], &iron);
                self.k.bx([-w + 0.015, -0.002, -d + 0.01], [w - 0.015, h * 0.5, d - 0.01], &glow);
            }
            "torch_bracket" => {
                self.k.tube(&[v3(0.0, h * 0.25, -d), v3(0.0, h * 0.35, d * 0.4)], 0.012, 5, &iron);
                self.k.turned(v3(0.0, 0.0, d * 0.4), &[(0.012, 0.0), (0.025, h * 0.5), (0.04, h * 0.62)], 7, [1.0; 2], &plain([0.12, 0.08, 0.05], 1.0));
                self.k.turned(v3(0.0, h * 0.6, d * 0.4), &[(0.03, 0.0), (0.05, 0.06), (0.025, 0.16), (0.0, 0.24)], 7, [1.0; 2], &plain([1.0, 0.6, 0.2], 1.0));
            }
            "gas_lamp" => {
                self.k.tube(&[v3(0.0, h * 0.4, -d), v3(0.0, h * 0.2, 0.0), v3(0.0, h * 0.4, d * 0.2)], 0.008, 5, &metal);
                self.k.turned(v3(0.0, h * 0.4, d * 0.2), &[(0.02, 0.0), (0.06, 0.05), (0.07, 0.12), (0.055, 0.18), (0.05, 0.18)], 12, [1.0; 2], &glow);
            }
            _ => {
                // candles and oil lamps on a wall bracket
                self.k.bx([-0.03, 0.0, -d], [0.03, h * 0.6, -d + 0.01], &metal);
                self.k.tube(&[v3(0.0, h * 0.1, -d), v3(0.0, h * 0.1, d * 0.5)], 0.007, 5, &metal);
                self.k.turned(v3(0.0, h * 0.1, d * 0.5), &[(0.012, 0.0), (0.035, 0.015), (0.035, 0.02), (0.0, 0.02)], 9, [1.0; 2], &metal);
                self.k.prism(v3(0.0, 0.0, d * 0.5), 0.011, h * 0.1 + 0.02, h * 0.72, 7, &plain([0.5, 0.45, 0.36], 0.8), true);
                self.k.turned(v3(0.0, h * 0.72, d * 0.5), &[(0.004, 0.0), (0.011, 0.015), (0.006, 0.035), (0.0, 0.055)], 6, [1.0; 2], &plain([1.0, 0.75, 0.35], 1.0));
            }
        }
    }
}

/// A four-sided turning has its corners on the axes: turn it an eighth so its sides face the room, scale the
/// sides to `sx`, `sz`, and give the faces flat normals.
fn square_up(k: &mut Kb, sx: f32, sz: f32) {
    let q = Quat::from_rotation_y(FRAC_PI_4);
    for v in &mut k.m.vertices {
        v.pos = (q * Vec3::from(v.pos) * v3(sx, 1.0, sz)).to_array();
    }
    for t in k.m.indices.chunks(3) {
        let p = [0, 1, 2].map(|i| Vec3::from(k.m.vertices[t[i] as usize].pos));
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or(Vec3::Y);
        for i in t {
            k.m.vertices[*i as usize].normal = crate::treegen::pack_snorm(n);
        }
    }
}
