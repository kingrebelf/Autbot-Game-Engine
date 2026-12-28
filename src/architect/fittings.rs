//! Kitchens, hearths, washrooms, work places, shops, public rooms, decor and lamps: the second half of
//! furniture.rs (same frame and conventions).

use super::furniture::*;
use super::geom::Rng;
use super::greenery::{box_shade, floor_shade};
use super::kit::*;
use glam::{Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

pub(super) const CORNERS: [(f32, f32); 4] = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];

/// Printed boxes: cereal, crackers.
const BOXES: [[f32; 3]; 3] = [[0.66, 0.5, 0.29], [0.4, 0.28, 0.25], [0.44, 0.54, 0.58]];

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
            "radiator" => self.radiator(),
            "sill_things" => self.sill_things(),
            "plant" => self.plant(),
            "picture" => self.picture(),
            "mirror" => self.mirror(),
            "tapestry" => self.tapestry(),
            "icon_niche" => self.niche(),
            "light_switch" => self.switch(),
            "hydroponic_rack" => self.hydroponics(),
            k if ["lamp", "led", "pendant", "sconce", "torch", "strip", "track_spots", "downlight", "shade_light", "high_bay", "batten"].iter().any(|s| k.contains(s)) => self.lamp(k),
            _ => return false,
        }
        true
    }

    fn exam_table(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (pad, white, metal) = (plain([0.33, 0.42, 0.45], 0.5), plain([0.8, 0.8, 0.79], 0.42), self.c.metal);
        self.k.bx([-w + 0.08, 0.0, -d + 0.28], [w - 0.08, 0.07, d - 0.24], &plain([0.2, 0.2, 0.21], 0.6));
        self.k.bx([-w + 0.05, 0.07, -d + 0.25], [w - 0.05, h - 0.12, d - 0.2], &white);
        self.fronts(-w + 0.05, w - 0.05, 0.075, h - 0.125, d - 0.2, 1, 2, true, &white);
        self.k.bx([-w + 0.02, h - 0.12, -d + 0.02], [w - 0.02, h - 0.095, d - 0.02], &metal);
        self.k.pad([-w, h - 0.095, -d + 0.555], [w, h, d], 0.03, 0.006, 63, &pad);
        // the head end, raised on its ratchet
        let head = self.apart(|f| f.k.pad([-w, -0.095, -0.52], [w, 0.0, 0.0], 0.03, 0.006, 63, &pad));
        self.k.place_q(&head, v3(0.0, h, -d + 0.55), Quat::from_rotation_x(0.42));
        self.k.tube(&[v3(0.0, h - 0.1, -d + 0.2), v3(0.0, h + 0.04, -d + 0.25)], 0.012, 8, &metal);
        // a strip of paper off a roll, creased where the last one lay
        let seed = self.wob();
        let vs: Vec<f32> = (0..=10).map(|i| i as f32 / 10.0).collect();
        self.k.sheet(&[-0.22, -0.1, 0.0, 0.1, 0.22], &vs, true, &plain([0.86, 0.86, 0.84], 0.9), 1.0, |u, v| v3(u, h + 0.004 + 0.003 * super::shapes::ripple(u * 22.0, v * 24.0, seed).abs(), -d + 0.56 + (2.0 * d - 0.56) * v), |u, v| [u, v]);
        self.k.eased(v3(0.0, 0.17, d - 0.05), [Vec3::X, Vec3::Y, Vec3::Z], v3(w - 0.12, 0.014, 0.13), 0.006, &metal);
    }

    // -------------------------------------------------------------- counters

    fn counter(&mut self, item: &str) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark, pale, metal, iron, cloth) = (self.c.wood, self.c.dark, self.c.pale, self.c.metal, self.c.iron, self.c.cloth);
        let white = plain([0.76, 0.76, 0.74], 0.42);
        let shop = item == "checkout" && self.e >= 5;
        let top = if shop { plain([0.6, 0.6, 0.59], 0.35) } else if self.e >= 5 { dressed_stone([0.66, 0.65, 0.63]) } else { wood([0.42, 0.29, 0.19]) };
        let body = if shop { white } else { wd };
        // customers stand on the +z side, staff behind
        box_shade(&mut self.k, v3(0.0, 0.0, -0.02), w - 0.02, d - 0.08, 0.8);
        self.k.bx([-w + 0.02, 0.0, -d + 0.1], [w - 0.02, 0.09, d - 0.11], &plain([0.13, 0.13, 0.135], 0.6));
        self.k.bx([-w, 0.09, -d + 0.06], [w, h - 0.034, d - 0.08], &body);
        self.k.eased(v3(0.0, h - 0.017, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w + 0.012, 0.017, d), 0.005, &top);
        self.fronts(-w + 0.1, w - 0.1, 0.1, h - 0.04, -d + 0.06, 1, 1, false, &body);
        if self.e < 5 || item == "bar_counter" {
            // panelled in stiles and rails, a plinth and a moulding under the top
            let n = (self.w / 0.62).round().max(2.0) as usize;
            for i in 0..n {
                let (a, b) = (-w + self.w * i as f32 / n as f32, -w + self.w * (i + 1) as f32 / n as f32);
                self.k.moulded(a, b, 0.14, h - 0.07, d - 0.08, &[(0.0, 0.0), (0.0, 0.02), (0.07, 0.02), (0.074, 0.028), (0.084, 0.026), (0.092, 0.006), (0.098, 0.006), (0.14, 0.014)], &wd, &wd);
            }
            self.k.bx([-w, 0.0, d - 0.08], [w, 0.14, d - 0.045], &dark);
            self.k.bx([-w, h - 0.07, d - 0.08], [w, h - 0.034, d - 0.035], &dark);
            self.k.lath(v3(-w, h - 0.085, d - 0.058), v3(w, h - 0.085, d - 0.058), v3(0.0, 0.7, 0.7), 0.03, 0.018, &dark);
        } else if shop {
            self.k.bx([-w, 0.42, d - 0.08], [w, 0.52, d - 0.066], &plain([0.33, 0.4, 0.42], 0.45));
            self.k.bx([-w, 0.09, d - 0.08], [w, 0.2, d - 0.072], &metal);
        } else {
            // slats
            let n = (self.w / 0.062).round() as usize;
            for i in 0..n {
                let x = -w + self.w * (i as f32 + 0.5) / n as f32;
                self.k.bx([x - 0.019, 0.09, d - 0.08], [x + 0.019, h - 0.034, d - 0.058], &pale);
            }
        }
        match item {
            "bar_counter" => {
                self.k.tube(&[v3(-w, 0.2, d + 0.05), v3(w, 0.2, d + 0.05)], 0.019, 12, &metal);
                for i in 0..(self.w / 1.0) as usize + 1 {
                    let x = (-w + 0.08 + i as f32).min(w - 0.08);
                    self.k.tube(&[v3(x, 0.2, d - 0.05), v3(x, 0.2, d + 0.05)], 0.012, 8, &metal);
                }
                // pumps on a drip tray
                self.k.bx([-0.36, h, -0.06], [0.36, h + 0.012, 0.1], &metal);
                for i in 0..3 {
                    let x = -0.24 + i as f32 * 0.24;
                    self.k.turned(v3(x, h, -0.08), &[(0.034, 0.0), (0.034, 0.02), (0.022, 0.03), (0.02, 0.1), (0.024, 0.11), (0.01, 0.13), (0.011, 0.17), (0.02, 0.21), (0.022, 0.32), (0.012, 0.36), (0.0, 0.365)], 14, [1.0; 2], &if self.e < 3 { dark } else { iron });
                    self.k.tube(&[v3(x, h + 0.09, -0.07), v3(x, h + 0.1, 0.0), v3(x, h + 0.05, 0.03)], 0.008, 8, &metal);
                }
                for i in 0..5 {
                    let x = w * 0.5 + i as f32 * 0.09;
                    let z = self.r.range([-0.17, -0.12]);
                    self.tumbler(v3(x, h, z));
                }
                self.tumbler(v3(-w * 0.55, h, d - 0.14));
                self.folded(v3(-w * 0.75, h, -0.12), 0.2, 0.24, 0.16, 2);
                // stools along the front
                let k = (self.w / 0.8) as usize;
                for i in 0..k {
                    let (j, q) = (self.r.range([-0.05, 0.05]), self.r.range([0.0, 0.5]));
                    let c = v3(-w + self.w * (i as f32 + 0.5) / k as f32 + j, 0.0, d + if self.e < 4 { 0.29 } else { 0.35 });
                    floor_shade(&mut self.k, c, 0.34, 0.34, 0.45);
                    if self.e < 4 {
                        // a slab of elm on three stout legs that go right through it, with rungs between them
                        let elm = [wd, dark, self.c.pale][self.r.int(0, 2) as usize];
                        self.k.turned(c, &[(0.0, 0.655), (0.15, 0.655), (0.168, 0.668), (0.17, 0.69), (0.158, 0.703), (0.08, 0.698), (0.0, 0.695)], 22, [1.0; 2], &elm);
                        let at = |a: usize, y: f32| { let t = a as f32 * TAU / 3.0 + q * 2.0; c + v3(t.cos(), 0.0, t.sin()) * (0.10 + 0.085 * (1.0 - y / 0.7)) + Vec3::Y * y };
                        for a in 0..3 {
                            self.k.turned_between(at(a, 0.0), at(a, 0.699), &[(0.016, 0.0), (0.021, 0.25), (0.024, 0.45), (0.02, 0.8), (0.017, 1.0), (0.0, 1.0)], 10, &elm);
                            let y = 0.2 + 0.05 * a as f32;
                            self.k.turned_between(at(a, y), at(a + 1, y), &[(0.009, 0.0), (0.014, 0.5), (0.009, 1.0)], 8, &elm);
                            floor_shade(&mut self.k, at(a, 0.0), 0.07, 0.07, 0.85);
                        }
                        continue;
                    }
                    self.k.turned(c, &[(0.0, 0.69), (0.155, 0.69), (0.165, 0.7), (0.175, 0.725), (0.17, 0.75), (0.13, 0.768), (0.0, 0.774)], 40, [1.0; 2], &cloth);
                    self.k.turned(c, &[(0.166, 0.694), (0.172, 0.7), (0.166, 0.706)], 40, [1.0; 2], &metal);
                    let at = |t: f32, y: f32| c + v3(t.cos(), 0.0, t.sin()) * (0.115 + 0.075 * (1.0 - y / 0.7)) + Vec3::Y * y;
                    let ring: Vec<Vec3> = (0..=12).map(|i| at(q + if i == 12 { 0.0 } else { i as f32 / 12.0 * TAU }, 0.24)).collect();
                    self.k.tube(&ring, 0.008, 6, &metal);
                    for a in 0..4 {
                        let t = a as f32 * FRAC_PI_2 + q;
                        self.k.tube(&[at(t, 0.0), at(t, 0.7)], 0.013, 8, &dark);
                        floor_shade(&mut self.k, at(t, 0.0), 0.055, 0.055, 0.75);
                    }
                }
            }
            "checkout" => {
                // the belt between its steel sides, a divider and a few things on it
                self.k.bx([-w + 0.05, h, -d + 0.14], [w * 0.3, h + 0.01, -d + 0.18], &metal);
                self.k.bx([-w + 0.05, h, d - 0.18], [w * 0.3, h + 0.01, d - 0.14], &metal);
                self.k.bx([-w + 0.05, h, -d + 0.18], [w * 0.3, h + 0.006, d - 0.18], &plain([0.12, 0.12, 0.125], 0.7));
                self.k.bx([w * 0.3, h, -d + 0.18], [w * 0.3 + 0.26, h + 0.006, d - 0.18], &metal);
                self.k.bx([w * 0.3 + 0.04, h + 0.0062, -0.09], [w * 0.3 + 0.22, h + 0.0066, 0.09], &plain([0.08, 0.09, 0.1], 0.2));
                self.k.eased(v3(-w * 0.3, h + 0.024, 0.0), [v3(0.1, 0.0, 1.0).normalize(), Vec3::Y, v3(1.0, 0.0, -0.1).normalize()], v3(0.2, 0.018, 0.018), 0.006, &plain([0.7, 0.6, 0.36], 0.5));
                let k = self.apart(|f| f.stock(-0.3, 0.3, 0.0, -0.1, 0.12, 0.3, 1));
                self.k.place(&k, v3(-w * 0.62, h + 0.006, -0.04), 0.12);
                self.till(v3(w * 0.72, h, -0.08));
                // bags on their rack
                self.k.pad([w * 0.72 - 0.15, h, d - 0.24], [w * 0.72 + 0.12, h + 0.03, d - 0.05], 0.012, 0.006, 59, &plain([0.68, 0.57, 0.43], 0.9));
            }
            "reception_desk" => {
                // a raised ledge to write at, behind it the desk itself
                self.k.bx([-w, h, d - 0.1], [w, h + 0.12, d - 0.075], &wd);
                self.k.eased(v3(0.0, h + 0.132, d - 0.15), [Vec3::X, Vec3::Y, Vec3::Z], v3(w + 0.012, 0.013, 0.15), 0.005, &top);
                if self.e >= 5 && !self.analog {
                    let x = w * 0.36;
                    let screen = self.apart(|f| {
                        f.flat_screen(Vec3::ZERO, 0.0, 0.52);
                        f.keyboard(v3(-0.03, 0.0, 0.27), -0.27);
                    });
                    self.k.place(&screen, v3(x, h, 0.1), PI - 0.15);
                } else {
                    self.till(v3(w * 0.4, h, -0.15));
                }
                self.telephone(v3(-w * 0.15, h, -0.08), PI + 0.2);
                self.in_tray(v3(-w * 0.62, h, 0.0), PI);
                self.open_book(v3(-w * 0.35, h + 0.145, d - 0.15), 0.05);
                self.pens(v3(-w * 0.35 + 0.28, h + 0.145, d - 0.14));
                self.vase(v3(w * 0.8, h + 0.145, d - 0.15), 0.24);
            }
            _ => {
                self.till(v3(w * 0.55, h, -0.04));
                self.newspaper(v3(-w * 0.1, h, 0.08), 0.1);
                // a balance or a card reader, paper to wrap things in, a jar of sweets
                let paper = plain([0.62, 0.53, 0.41], 0.95);
                self.k.tube(&[v3(-w * 0.82, h + 0.075, -0.13), v3(-w * 0.82 + 0.5, h + 0.075, -0.13)], 0.045, 14, &paper);
                for s in [0.0f32, 0.5] {
                    self.k.bx([-w * 0.82 + s - 0.012, h, -0.17], [-w * 0.82 + s + 0.012, h + 0.13, -0.09], &iron);
                }
                self.jars(v3(-w * 0.78, h, 0.14), 3);
                if self.e >= 5 && !self.analog {
                    self.mobile(v3(w * 0.3, h, d - 0.16), 0.2);
                }
            }
        }
    }

    /// Scales, a brass cash register or a screen: whatever the age takes money with.
    pub fn till(&mut self, at: Vec3) {
        let (m, dark, iron) = (self.c.metal, self.c.dark, self.c.iron);
        if self.e < 3 {
            // a balance: turned pillar, beam, pans on three chains
            let brass = bright([0.66, 0.52, 0.32], 0.35);
            self.k.turned(at, &[(0.0, 0.001), (0.07, 0.001), (0.072, 0.012), (0.05, 0.022), (0.012, 0.035), (0.01, 0.17), (0.016, 0.19), (0.009, 0.21), (0.008, 0.34), (0.014, 0.352), (0.0, 0.37)], 16, [1.0; 2], &brass);
            self.k.sweep(&[(at + v3(-0.2, 0.33, 0.0), 0.006, 0.006), (at + v3(0.0, 0.342, 0.0), 0.008, 0.016), (at + v3(0.2, 0.348, 0.0), 0.006, 0.006)], Vec3::Z, &brass);
            for s in [-1.0f32, 1.0] {
                let y = 0.1 + 0.018 * s;
                self.k.turned(at + v3(s * 0.2, y - 0.02, 0.0), &[(0.0, 0.0), (0.05, 0.004), (0.082, 0.022), (0.08, 0.022), (0.048, 0.007), (0.0, 0.003)], 16, [1.0; 2], &brass);
                for i in 0..3 {
                    let a = i as f32 * TAU / 3.0;
                    self.k.cord(&[at + v3(s * 0.2, 0.33 + 0.009 * (s + 1.0), 0.0), at + v3(s * 0.2 + a.cos() * 0.08, y, a.sin() * 0.08)], 0.0014, &brass);
                }
            }
            for i in 0..3 {
                self.k.turned(at + v3(0.03 + 0.045 * i as f32, 0.0, 0.11), &[(0.016 - 0.003 * i as f32, 0.0), (0.016 - 0.003 * i as f32, 0.026 - 0.004 * i as f32), (0.005, 0.03), (0.007, 0.038), (0.0, 0.042)], 10, [1.0; 2], &brass);
            }
        } else if self.e < 5 {
            // a cash register: drawer, a curved nickel case, four rows of keys, a glass top with its flags, a crank
            let case = bright([0.6, 0.52, 0.4], 0.4);
            self.k.bx([at.x - 0.21, at.y, at.z - 0.2], [at.x + 0.21, at.y + 0.11, at.z + 0.2], &dark);
            self.k.moulded(at.x - 0.18, at.x + 0.18, at.y + 0.02, at.y + 0.095, at.z - 0.2, &[(0.0, -0.001), (0.0, -0.006)], &dark, &dark);
            let line = [(0.11f32, -0.19f32), (0.17, -0.185), (0.27, -0.1), (0.33, -0.03), (0.42, -0.01), (0.46, 0.02), (0.47, 0.08), (0.45, 0.15), (0.11, 0.18)];
            let vs: Vec<f32> = (0..line.len()).map(|i| i as f32).collect();
            let l = |v: f32| { let i = (v as usize).min(line.len() - 2); let k = v - i as f32; (line[i].0 + (line[i + 1].0 - line[i].0) * k, line[i].1 + (line[i + 1].1 - line[i].1) * k) };
            self.k.sheet(&[-0.18, 0.0, 0.18], &vs, true, &case, 1.0, |u, v| { let (y, z) = l(v); at + v3(u, y, z) }, |u, v| [u, v * 0.08]);
            for s in [-1.0f32, 1.0] {
                for i in 0..line.len() - 2 {
                    let (a, b, c) = (line[0], line[i + 1], line[i + 2]);
                    self.k.tri_uv([at + v3(s * 0.18, a.0, a.1), at + v3(s * 0.18, b.0, b.1), at + v3(s * 0.18, c.0, c.1)], [[a.1, a.0], [b.1, b.0], [c.1, c.0]], Vec3::X * s, &case);
                }
            }
            for i in 0..8 {
                for j in 0..3 {
                    let (y, z) = l(1.1 + 0.33 * j as f32);
                    let c = at + v3(-0.14 + 0.04 * i as f32, y + 0.022, z - 0.022);
                    let k = self.apart(|f| f.k.spun(Vec3::ZERO, &[(0.004, -0.03), (0.004, 0.0), (0.011, 0.0), (0.011, 0.004), (0.0, 0.005)], 8, [1.0; 2], &if (i + j) % 5 == 0 { dark } else { f.c.china }));
                    self.k.place_q(&k, c, Quat::from_rotation_x(-0.7));
                }
            }
            self.k.bx([at.x - 0.15, at.y + 0.35, at.z - 0.034], [at.x + 0.15, at.y + 0.42, at.z - 0.028], &plain([0.12, 0.13, 0.13], 0.2));
            // the customer's side: a pressed panel, a maker's plate, the flags with the sum behind glass
            let brass = bright([0.55, 0.44, 0.27], 0.35);
            let plate = self.apart(|f| {
                f.k.moulded(-0.165, 0.165, 0.02, 0.27, 0.0, &[(0.0, 0.0), (0.0, 0.004), (0.004, 0.008), (0.012, 0.008), (0.018, 0.003), (0.03, 0.003), (0.034, 0.006), (0.04, 0.006), (0.044, 0.003)], &case, &case);
                f.k.moulded(-0.06, 0.06, 0.12, 0.17, 0.003, &[(0.0, 0.0), (0.0, 0.002), (0.004, 0.003)], &brass, &brass);
            });
            self.k.place_q(&plate, at + v3(0.0, 0.115, 0.1795), Quat::from_rotation_x(-0.088));
            self.k.bx([at.x - 0.16, at.y + 0.455, at.z + 0.0], [at.x + 0.16, at.y + 0.475, at.z + 0.13], &case);
            for s in [-1.0f32, 1.0] {
                self.k.bx([at.x + s * 0.155 - 0.006, at.y + 0.475, at.z + 0.04], [at.x + s * 0.155 + 0.006, at.y + 0.55, at.z + 0.1], &case);
            }
            self.k.bx([at.x - 0.165, at.y + 0.55, at.z + 0.03], [at.x + 0.165, at.y + 0.565, at.z + 0.11], &case);
            for (i, x) in [-0.09f32, -0.03, 0.05].into_iter().enumerate() {
                self.k.bx([at.x + x - 0.022, at.y + 0.475, at.z + 0.068], [at.x + x + 0.022, at.y + 0.53 - 0.006 * (i % 2) as f32, at.z + 0.071], &plain([0.84, 0.82, 0.75], 0.6));
            }
            self.k.tube(&[at + v3(0.18, 0.2, 0.05), at + v3(0.215, 0.2, 0.05), at + v3(0.22, 0.28, 0.0)], 0.007, 8, &m);
            self.k.tube(&[at + v3(0.22, 0.28, 0.0), at + v3(0.27, 0.285, 0.0)], 0.011, 10, &dark);
        } else {
            // a drawer, a screen on a stalk turned to the cashier, a card reader and the receipt printer
            self.k.bx([at.x - 0.2, at.y, at.z - 0.19], [at.x + 0.2, at.y + 0.095, at.z + 0.19], &iron);
            self.k.bx([at.x - 0.17, at.y + 0.04, at.z - 0.193], [at.x + 0.17, at.y + 0.043, at.z - 0.19], &m);
            self.k.tube(&[at + v3(0.0, 0.09, 0.05), at + v3(0.0, 0.2, 0.05)], 0.02, 10, &iron);
            let screen = self.apart(|f| {
                f.k.eased(Vec3::ZERO, [Vec3::X, Vec3::Y, Vec3::Z], v3(0.17, 0.115, 0.012), 0.005, &iron);
                f.k.bx([-0.16, -0.105, 0.012], [0.16, 0.105, 0.0125], &plain([0.62, 0.66, 0.68], 0.25));
                for i in 0..12 {
                    let (x, y) = (-0.148 + 0.05 * (i % 4) as f32, -0.095 + 0.055 * (i / 4) as f32);
                    let c = [[0.4, 0.5, 0.55], [0.66, 0.6, 0.42], [0.48, 0.55, 0.45], [0.6, 0.45, 0.4]][(i * 7 / 3) % 4];
                    f.k.bx([x, y, 0.0125], [x + 0.044, y + 0.048, 0.0128], &plain(c, 0.3));
                }
                f.k.bx([0.06, -0.095, 0.0125], [0.15, 0.095, 0.0128], &plain([0.85, 0.85, 0.84], 0.3));
            });
            self.k.place_q(&screen, at + v3(0.0, 0.27, 0.03), Quat::from_rotation_y(PI) * Quat::from_rotation_x(-0.35));
            self.k.pad([at.x + 0.23, at.y, at.z - 0.1], [at.x + 0.36, at.y + 0.13, at.z + 0.06], 0.02, 0.0, 59, &iron);
            self.k.bx([at.x + 0.26, at.y + 0.13, at.z - 0.02], [at.x + 0.33, at.y + 0.19, at.z - 0.0195], &plain([0.86, 0.86, 0.84], 0.8));
            let reader = self.apart(|f| {
                f.k.eased(Vec3::ZERO, [Vec3::X, Vec3::Y, Vec3::Z], v3(0.037, 0.012, 0.08), 0.008, &plain([0.16, 0.17, 0.18], 0.4));
                f.k.bx([-0.028, 0.012, -0.065], [0.028, 0.0125, -0.02], &plain([0.55, 0.64, 0.66], 0.25));
                for i in 0..12 {
                    let (x, z) = (-0.022 + 0.022 * (i % 3) as f32, -0.002 + 0.016 * (i / 3) as f32);
                    f.k.bx([x - 0.008, 0.012, z - 0.005], [x + 0.008, 0.0145, z + 0.005], &plain([0.5, 0.5, 0.5], 0.5));
                }
            });
            self.k.place_q(&reader, at + v3(-0.29, 0.05, 0.16), Quat::from_rotation_x(0.5));
            self.k.tube(&[at + v3(-0.29, 0.0, 0.13), at + v3(-0.29, 0.045, 0.15)], 0.014, 8, &iron);
        }
    }

    // -------------------------------------------------------------- kitchens

    pub(super) fn kitchen_colours(&mut self) -> (Mat, Mat) {
        // (drawn from the seed, not the running generator, so the pieces of one kitchen match)
        let unit = match self.e {
            0..=2 => self.c.wood,
            3 | 4 => Mat::new(M_PAINT, [0.72, 0.74, 0.62]),
            _ => Mat::new(M_PAINT, [[0.82, 0.81, 0.78], [0.33, 0.38, 0.35], [0.27, 0.31, 0.37], [0.43, 0.5, 0.5]][self.tone(4)]),
        };
        let top = if self.e >= 5 && self.tone(3) > 0 { dressed_stone(if self.tone(2) == 0 { [0.27, 0.27, 0.275] } else { [0.74, 0.73, 0.7] }) } else { wood([0.6, 0.46, 0.31]) };
        (unit, top)
    }

    /// A choice of n fixed by this piece's colours (the same for every piece of a set).
    pub(super) fn tone(&self, n: usize) -> usize {
        let c = self.c.cloth.col;
        ((c.x * 977.0 + c.y * 571.0 + c.z * 331.0) as usize) % n
    }

    fn worktop(&mut self, x0: f32, x1: f32, m: &Mat) {
        self.top_slab([x0, x1, -self.d * 0.5, self.d * 0.5 + 0.02], self.h - 0.036, self.h, None, m);
    }

    /// A worktop in one piece, its front arris rounded, with an opening let into it.
    fn top_slab(&mut self, [x0, x1, z0, z1]: [f32; 4], y0: f32, y1: f32, hole: Option<[f32; 4]>, m: &Mat) {
        let r = 0.006;
        let flat = |k: &mut Kb, a: f32, b: f32, c: f32, e: f32| k.quad_uv([v3(a, y1, c), v3(b, y1, c), v3(b, y1, e), v3(a, y1, e)], [[a, c], [b, c], [b, e], [a, e]], Vec3::Y, m, [1.0; 4]);
        let zf = z1 - r;
        if let Some([a, b, c, e]) = hole {
            flat(&mut self.k, x0, x1, z0, c);
            flat(&mut self.k, x0, x1, e, zf);
            flat(&mut self.k, x0, a, c, e);
            flat(&mut self.k, b, x1, c, e);
        } else {
            flat(&mut self.k, x0, x1, z0, zf);
        }
        let line = [(zf, y1), (z1 - r * 0.3, y1 - r * 0.3), (z1, y1 - r), (z1, y0 + 0.002), (z1 - 0.002, y0), (z1 - 0.06, y0)];
        let run: Vec<f32> = line.iter().scan((zf, y1, 0.0f32), |s, p| { s.2 += (p.0 - s.0).hypot(p.1 - s.1); (s.0, s.1) = *p; Some(s.2) }).collect();
        let nr = [Vec3::Y, v3(0.0, 0.7, 0.7), Vec3::Z, Vec3::Z, v3(0.0, -0.7, 0.7), -Vec3::Y];
        let base = self.k.m.vertices.len() as u32;
        for x in [x0, x1] {
            for (i, p) in line.iter().enumerate() {
                self.k.m.vert_ex(v3(x, p.1, p.0), nr[i], m.col, 0.0, [x, zf + run[i]], m.id, if i > 3 { 0.6 } else { 1.0 }, m.layer >> 8, m.layer);
            }
        }
        for i in 0..5 {
            self.k.m.quad(base + i, base + i + 1, base + i + 7, base + i + 6);
        }
        for (x, s) in [(x0, -1.0f32), (x1, 1.0)] {
            self.k.quad_uv([v3(x, y0, z0), v3(x, y0, z1 - 0.002), v3(x, y1 - 0.002, z1 - 0.002), v3(x, y1, z0)], [[z0, y0], [z1, y0], [z1, y1], [z0, y1]], Vec3::X * s, m, [1.0; 4]);
        }
    }

    /// A vessel through rings of (half width, back, front, height, corner radius): up the outside, over the rim and
    /// down the inside, or any part of that way.
    pub(super) fn vessel(&mut self, c: Vec3, rings: &[[f32; 5]], m: &Mat) {
        let ring = |i: usize, u: f32| {
            let [w, z0, z1, y, r] = rings[i];
            let r = r.min(w * 0.999).min((z1 - z0) * 0.4995).max(1e-4);
            let q = (u as usize).min(23);
            let (k, f) = (q / 6, (q % 6) as f32 + u - q as f32);
            let [cx, cz] = [[w - r, z1 - r], [-w + r, z1 - r], [-w + r, z0 + r], [w - r, z0 + r]][k];
            let next = [[-w + r, z1 - r], [-w + r, z0 + r], [w - r, z0 + r], [w - r, z1 - r]][k];
            let t = k as f32 * FRAC_PI_2 + FRAC_PI_2 * (f / 5.0).min(1.0);
            let k = (f - 5.0).max(0.0);
            v3(cx + (next[0] - cx) * k + t.cos() * r, y, cz + (next[1] - cz) * k + t.sin() * r)
        };
        // a small last ring closes to a point
        let shut = rings[rings.len() - 1][0] < 0.05;
        let us: Vec<f32> = (0..=24).map(|i| i as f32).collect();
        let vs: Vec<f32> = (0..rings.len()).map(|i| i as f32).collect();
        let p = |u: f32, v: f32| {
            let i = (v as usize).min(rings.len() - 2);
            let b = if shut && i + 2 == rings.len() { let l = rings[i + 1]; v3(0.0, l[3], (l[1] + l[2]) * 0.5) + v3(u.sin(), 0.0, u.cos()) * 1e-4 } else { ring(i + 1, u) };
            c + ring(i, u).lerp(b, v - i as f32)
        };
        self.k.sheet(&us, &vs, true, m, 1.0, p, |u, v| [u * 0.05, v * 0.05]);
    }

    fn base_units(&mut self, x0: f32, x1: f32, m: &Mat) {
        let d = self.d * 0.5;
        self.k.bx([x0, 0.0, -d], [x1, 0.1, d - 0.07], &Mat { col: m.col * 0.55, ..*m });
        self.k.bx([x0, 0.1, -d], [x1, self.h - 0.036, d - 0.04], m);
    }

    /// Counter, sink and dishwasher.
    fn kitchen_run(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (metal, china) = (self.c.metal, self.c.china);
        if self.e < 3 {
            // a plank dresser with crocks, a board, a jug and bread
            let (wd, dark) = (self.c.wood, self.c.dark);
            self.k.eased(v3(0.0, h - 0.03, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w, 0.03, d), 0.01, &wd);
            for x in [-w + 0.06, 0.0, w - 0.06] {
                self.k.bx([x - 0.05, 0.0, -d + 0.03], [x + 0.05, h - 0.06, d - 0.05], &dark);
            }
            self.k.bx([-w, 0.22, -d], [w, 0.26, d - 0.06], &wd);
            self.larder(-w + 0.12, -0.08, 0.26, h - 0.36, 0);
            self.larder(0.08, w - 0.12, 0.26, h - 0.36, 0);
            let yaw = self.r.range([-0.3, 0.3]);
            self.board_and_knife(v3(0.1, h, 0.04), yaw);
            self.half_loaf(v3(0.5, h, 0.0), -yaw);
            self.jug(v3(-0.35, h, 0.02), yaw, 0.24);
            self.jars(v3(-w + 0.12, h, -0.08), 3);
            self.bowl(v3(w - 0.2, h, 0.04), 0.14, &china, true);
            return;
        }
        let (unit, top) = self.kitchen_colours();
        // cupboards, the sink base in the middle (open above, where the bowl hangs), drawers at the end
        let sink = 0.3;
        self.k.bx([-w, 0.0, -d], [w, 0.1, d - 0.07], &Mat { col: unit.col * 0.55, ..unit });
        self.k.bx([-sink, 0.1, -d], [sink, h - 0.26, d - 0.042], &unit);
        for (a, b) in [(-w, -sink), (sink, w)] {
            self.k.bx([a, 0.1, -d], [b, h - 0.036, d - 0.04], &unit);
        }
        let n = ((w - sink) / 0.5).round().max(1.0) as usize;
        let (z, y0, y1) = (d - 0.04, 0.104, h - 0.05);
        self.fronts(-w, -sink, y0, y1, z, n, 1, false, &unit);
        self.fronts(-sink, sink, y0, y1, z, 2, 1, false, &unit);
        self.fronts(sink, w, y0, y1, z, n.div_ceil(2), 3, true, &unit);
        let (sx, z0, z1) = (0.265, -0.19, 0.215);
        self.top_slab([-w, w, -d, d + 0.02], h - 0.036, h, Some([-sx, sx, z0, z1]), &top);
        let deep = 0.18;
        if self.e >= 5 {
            // a pressed steel bowl let in from above, with its drainer
            let steel = bright([0.66, 0.67, 0.68], 0.34);
            self.vessel(v3(0.0, h, 0.0), &[[sx + 0.03, z0 - 0.03, z1 + 0.03, 0.0005, 0.035], [sx + 0.029, z0 - 0.029, z1 + 0.029, 0.003, 0.035], [sx - 0.008, z0 + 0.008, z1 - 0.008, 0.0025, 0.05], [sx - 0.016, z0 + 0.016, z1 - 0.016, -0.012, 0.055], [sx - 0.028, z0 + 0.028, z1 - 0.028, -deep + 0.035, 0.05], [sx - 0.045, z0 + 0.045, z1 - 0.045, -deep + 0.004, 0.04], [0.02, 0.0, 0.03, -deep - 0.004, 0.015]], &steel);
            self.k.turned(v3(0.0, h - deep, 0.015), &[(0.042, 0.001), (0.036, 0.004), (0.03, 0.001), (0.0, 0.0)], 16, [1.0; 2], &metal);
            let (a, b) = (sx + 0.028, (sx + 0.44).min(w - 0.03));
            self.k.bx([a, h, z0 - 0.02], [b, h + 0.0032, z1 + 0.02], &steel);
            for i in 0..8 {
                let z = z0 + 0.02 + (z1 - z0 - 0.04) * i as f32 / 7.0;
                self.k.lath(v3(a + 0.03, h + 0.004, z), v3(b - 0.03, h + 0.0044, z), Vec3::Y, 0.009, 0.0062, &steel);
            }
        } else {
            // a stoneware sink with a thick rolled rim
            self.vessel(v3(0.0, h, 0.0), &[[sx + 0.012, z0 - 0.012, z1 + 0.012, 0.0, 0.03], [sx + 0.01, z0 - 0.01, z1 + 0.01, 0.012, 0.03], [sx - 0.004, z0 + 0.004, z1 - 0.004, 0.016, 0.035], [sx - 0.02, z0 + 0.02, z1 - 0.02, 0.004, 0.04], [sx - 0.028, z0 + 0.028, z1 - 0.028, -deep + 0.03, 0.045], [sx - 0.05, z0 + 0.05, z1 - 0.05, -deep, 0.04], [0.02, 0.0, 0.03, -deep - 0.004, 0.015]], &china);
        }
        // a mixer tap: a swan neck on a round base, a lever at its side
        let t = v3(0.0, h, z0 - 0.06);
        if self.e >= 5 {
            self.k.turned(t, &[(0.027, 0.0), (0.027, 0.006), (0.0225, 0.009), (0.021, 0.075), (0.0125, 0.084)], 16, [1.0; 2], &metal);
            let mut neck = vec![t + Vec3::Y * 0.08, t + Vec3::Y * 0.25];
            neck.extend((1..=7).map(|i| { let a = i as f32 / 7.0 * PI * 1.03; t + v3(0.0, 0.25 + a.sin() * 0.085, 0.085 - a.cos() * 0.085) }));
            let end = neck[neck.len() - 1];
            neck.push(end - Vec3::Y * 0.05);
            self.k.tube(&neck, 0.0115, 12, &metal);
            self.k.tube(&[t + v3(0.018, 0.05, 0.0), t + v3(0.045, 0.052, 0.0), t + v3(0.075, 0.095, 0.005)], 0.0055, 8, &metal);
        } else {
            for s in [-0.075f32, 0.075] {
                self.k.tube(&[t + v3(s, 0.16, -0.05), t + v3(s, 0.16, 0.02), t + v3(s, 0.17, 0.06), t + v3(s, 0.12, 0.075)], 0.012, 10, &metal);
                self.k.tube(&[t + v3(s, 0.17, 0.01), t + v3(s, 0.205, 0.01)], 0.007, 8, &metal);
                self.k.tube(&[t + v3(s - 0.032, 0.208, 0.01), t + v3(s + 0.032, 0.208, 0.01)], 0.006, 8, &metal);
            }
        }
        self.splashback(-w, w);
        // what is left standing on it: by the sink, by the wall, where someone was cutting
        self.sink_things(v3(-sx - 0.09, h, -d + 0.09));
        if w - sx > 0.75 && self.r.chance(0.8) {
            self.dish_rack(v3(sx + 0.24, h + 0.004, 0.015));
        }
        let mut x = -w + 0.17;
        let yaw = self.r.range([-0.4, 0.4]);
        self.kettle(v3(x, h, -d + 0.17), 0.6 + yaw);
        x += 0.26;
        if self.e >= 5 && x < -sx - 0.42 {
            self.toaster(v3(x + 0.02, h, -d + 0.15), yaw * 0.3);
            x += 0.3;
        }
        if x < -sx - 0.25 {
            self.jars(v3(x - 0.04, h, -d + 0.1), if x < -sx - 0.45 { 3 } else { 2 });
        }
        if w - sx > 0.75 {
            self.utensils(v3(w - 0.12, h, -d + 0.13));
            // a second board and a tray stood against the wall
            self.k.lath(v3(w - 0.36, h + 0.004, -d + 0.1), v3(w - 0.36, h + 0.34, -d + 0.03), v3(0.0, 0.2, 1.0), 0.24, 0.018, &wood([0.6, 0.44, 0.29]));
        }
        self.board_and_knife(v3((-w - sx) * 0.5, h, 0.08), yaw * 0.6);
        // a towel over the oven-side handle
        let tw = self.c.linen;
        self.throw(v3(-sx * 0.55, h - 0.15, z + 0.045), 0.0, 0.016, 0.2, 0.32, 0.22, &tw);
    }

    /// Two courses of glazed tiles in broken bond, each with its eased edge, over the joint colour.
    fn splashback(&mut self, x0: f32, x1: f32) {
        let (z, h) = (-self.d * 0.5, self.h);
        let c = if self.e >= 5 { [[0.82, 0.82, 0.8], [0.68, 0.72, 0.69], [0.8, 0.77, 0.71]][self.tone(3)] } else { [0.8, 0.78, 0.72] };
        self.k.bx([x0, h, z], [x1, h + 0.225, z + 0.004], &plain([0.62, 0.61, 0.58], 0.9));
        for j in 0..3 {
            let mut a = x0 - if j % 2 == 0 { 0.0 } else { 0.075 };
            while a < x1 - 0.01 {
                let (p, q) = (a.max(x0) + 0.001, (a + 0.15).min(x1) - 0.001);
                let y = h + 0.075 * j as f32;
                let k = self.r.range([0.965, 1.02]);
                self.k.moulded(p, q, y + 0.001, y + 0.074, z, &[(0.0, 0.004), (0.0025, 0.009)], &plain(shade(c, k), 0.2), &plain(shade(c, k), 0.2));
                a += 0.15;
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
            let black = plain([0.09, 0.09, 0.095], 0.45);
            self.k.bx([-c, 0.06, -d], [c, h - 0.05, d - 0.04], &iron);
            self.k.eased(v3(0.0, h - 0.03, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(c + 0.02, 0.02, d), 0.008, &iron);
            self.legs(c * 2.0, self.d - 0.06, 0.07, 0.06, &iron);
            for (a, b, y0, y1) in [(-c + 0.05, -0.18, 0.14, 0.7), (0.18, c - 0.05, 0.14, 0.7), (-0.13, 0.13, 0.42, 0.7), (-0.13, 0.13, 0.14, 0.38)] {
                self.k.moulded(a, b, y0, y1, d - 0.04, &[(0.0, 0.0), (0.0, 0.016), (0.004, 0.02), (0.025, 0.02), (0.03, 0.026), (0.036, 0.02), (0.05, 0.014)], &black, &black);
                self.grip(v3((a + b) * 0.5 - 0.05, y1 - 0.035, d - 0.02), v3((a + b) * 0.5 + 0.05, y1 - 0.035, d - 0.02), Vec3::Z * 0.035, 0.007, &metal);
                for y in [y0 + 0.06, y1 - 0.06] {
                    self.k.tube(&[v3(a - 0.004, y - 0.025, d - 0.026), v3(a - 0.004, y + 0.025, d - 0.026)], 0.008, 8, &metal);
                }
            }
            for x in [-c * 0.55, 0.0, c * 0.55] {
                self.k.turned(v3(x, h - 0.011, 0.02), &[(0.112, 0.0), (0.11, 0.008), (0.082, 0.008), (0.08, 0.005), (0.077, 0.008), (0.0, 0.008)], 20, [1.0; 2], &plain([0.13, 0.13, 0.13], 0.4));
            }
            self.k.tube(&[v3(-c, h - 0.1, d + 0.04), v3(c, h - 0.1, d + 0.04)], 0.011, 10, &metal);
            for x in [-c + 0.03, c - 0.03] {
                self.k.tube(&[v3(x, h - 0.1, d - 0.05), v3(x, h - 0.1, d + 0.04)], 0.008, 8, &metal);
            }
            self.k.post(v3(0.0, 0.0, -d + 0.12), 0.075, h, h + 1.35, 16, &iron, false);
            for y in [h + 0.02, h + 0.65] {
                self.k.turned(v3(0.0, y, -d + 0.12), &[(0.075, 0.0), (0.084, 0.004), (0.084, 0.026), (0.075, 0.03)], 16, [1.0; 2], &iron);
            }
            let copper = bright([0.62, 0.42, 0.3], 0.32);
            self.saucepan(v3(c * 0.55, h - 0.002, 0.02), 0.1, 0.12, 0.5, &copper);
            self.kettle(v3(-c * 0.55, h - 0.002, 0.0), 0.8);
            self.throw(v3(c * 0.4, h - 0.09, d + 0.04), 0.0, 0.026, 0.26, 0.34, 0.24, &self.c.linen.clone());
            return;
        }
        let (black, steel) = (plain([0.05, 0.05, 0.055], 0.2), bright([0.6, 0.61, 0.62], 0.36));
        self.k.bx([-c, 0.0, -d], [c, 0.09, d - 0.07], &iron);
        self.k.bx([-c, 0.09, -d], [c, h - 0.006, d - 0.04], &steel);
        // a drawer, the oven door with its dark window, the panel with the knobs, the hob
        self.k.moulded(-c + 0.002, c - 0.002, 0.095, 0.205, d - 0.04, &[(0.0, 0.0), (0.0, 0.017), (0.002, 0.02)], &steel, &steel);
        self.k.moulded(-c + 0.002, c - 0.002, 0.211, h - 0.125, d - 0.04, &[(0.0, 0.0), (0.0, 0.025), (0.002, 0.028), (0.05, 0.028)], &steel, &black);
        self.k.moulded(-c + 0.09, c - 0.09, 0.29, h - 0.24, d - 0.0125, &[(0.0, 0.0), (0.004, 0.0004)], &black, &plain([0.1, 0.095, 0.09], 0.12));
        self.grip(v3(-c + 0.05, h - 0.165, d - 0.012), v3(c - 0.05, h - 0.165, d - 0.012), Vec3::Z * 0.045, 0.009, &metal);
        self.k.moulded(-c + 0.002, c - 0.002, h - 0.119, h - 0.008, d - 0.04, &[(0.0, 0.0), (0.0, 0.028), (0.002, 0.03)], &steel, &steel);
        for i in 0..5 {
            let x = -c + 0.07 + (c * 2.0 - 0.14) * [0.0, 0.2, 0.5, 0.8, 1.0][i];
            if i == 2 {
                self.k.bx([x - 0.045, h - 0.088, d - 0.01], [x + 0.045, h - 0.048, d - 0.0094], &black);
                continue;
            }
            self.k.turned_z(v3(x, h - 0.066, d - 0.01), &[(0.024, 0.0), (0.024, 0.003), (0.019, 0.004), (0.0175, 0.022), (0.015, 0.024), (0.0, 0.024)], 16, &iron);
            let a = self.r.range([-0.2, 0.2]) + if i == 1 { 1.9 } else { 0.0 };
            self.k.block(v3(x, h - 0.066, d + 0.0145) + v3(a.sin(), a.cos(), 0.0) * 0.009, [v3(a.cos(), -a.sin(), 0.0), v3(a.sin(), a.cos(), 0.0), Vec3::Z], v3(0.0012, 0.007, 0.0006), &plain([0.85, 0.85, 0.84], 0.5));
        }
        self.k.eased(v3(0.0, h - 0.001, 0.004), [Vec3::X, Vec3::Y, Vec3::Z], v3(c - 0.001, 0.005, d), 0.002, &black);
        let rings = [(-0.14f32, -0.13f32, 0.09f32), (0.14, -0.13, 0.072), (-0.14, 0.13, 0.072), (0.14, 0.13, 0.1)];
        if self.tone(2) == 0 {
            // gas: burners with their caps under cast grates
            for (x, z, r) in rings {
                self.k.turned(v3(x, h + 0.004, z), &[(r * 0.5, 0.0), (r * 0.48, 0.01), (r * 0.36, 0.012), (r * 0.36, 0.018), (0.0, 0.021)], 14, [1.0; 2], &iron);
                for a in 0..4 {
                    let q = a as f32 * FRAC_PI_2;
                    let o = v3(q.cos(), 0.0, q.sin());
                    self.k.sweep(&[(v3(x, h + 0.004, z) + o * 0.125, 0.009, 0.009), (v3(x, h + 0.03, z) + o * 0.12, 0.009, 0.009), (v3(x, h + 0.032, z) + o * 0.03, 0.008, 0.008)], v3(-o.z, 0.0, o.x), &iron);
                }
            }
        } else {
            for (x, z, r) in rings {
                for k in [1.0f32, 0.62] {
                    self.k.turned(v3(x, h + 0.004, z), &[(r * k, 0.0002), (r * k - 0.0016, 0.0004), (r * k - 0.0032, 0.0002)], 24, [1.0; 2], &plain([0.34, 0.34, 0.35], 0.3));
                }
            }
        }
        let y = h + if self.tone(2) == 0 { 0.036 } else { 0.005 };
        self.saucepan(v3(-0.14, y, -0.13), 0.092, 0.11, 2.2, &bright([0.68, 0.69, 0.7], 0.26));
        if self.r.chance(0.6) {
            self.saucepan(v3(0.14, y, 0.12), 0.115, 0.045, 1.3, &plain([0.1, 0.1, 0.105], 0.4));
        }
        self.splashback(-w, w);
        if w > c + 0.2 {
            // oil, salt and pepper to hand
            self.bottle(v3(c + 0.08, h, -d + 0.09), 0.032, 0.27, &plain([0.38, 0.36, 0.14], 0.2), [0.8, 0.76, 0.62], [0.2, 0.22, 0.18]);
            for i in 0..2 {
                self.k.turned(v3(c + 0.16 + 0.06 * i as f32, h, -d + 0.1), &[(0.022, 0.0), (0.024, 0.01), (0.015, 0.05), (0.019, 0.08), (0.012, 0.09), (0.016, 0.105), (0.0, 0.118)], 12, [1.0; 2], &wood([[0.55, 0.38, 0.24], [0.28, 0.19, 0.13]][i]));
            }
            let yaw = self.r.range([-0.3, 0.3]);
            if self.r.chance(0.5) {
                self.board_and_knife(v3(-(w + c) * 0.5, h, 0.05), yaw + 1.4);
            } else {
                let china = self.c.china;
                self.bowl(v3(-(w + c) * 0.5, h, -0.02), 0.13, &china, true);
            }
        }
        // extractor: a canopy with its lip, a tapering hood and the flue
        self.k.bx([-0.3, 1.62, -d], [0.3, 1.672, -d + 0.47], &steel);
        self.k.bx([-0.285, 1.616, -d + 0.015], [0.285, 1.6205, -d + 0.455], &plain([0.24, 0.24, 0.245], 0.5));
        for x in [-0.15f32, 0.15] {
            self.k.bx([x - 0.12, 1.612, -d + 0.05], [x + 0.12, 1.6165, -d + 0.36], &bright([0.5, 0.5, 0.51], 0.5));
        }
        let hood = |t: f32| (0.3 + (0.125 - 0.3) * t, -d + 0.47 + (0.25 - 0.47) * t, 1.672 + 0.2 * t);
        let ((a, z, y), (b, z2, y2)) = (hood(0.0), hood(1.0));
        self.k.quad_uv([v3(-a, y, z), v3(a, y, z), v3(b, y2, z2), v3(-b, y2, z2)], [[0.0; 2]; 4], v3(0.0, 0.74, 0.67), &steel, [1.0; 4]);
        for s in [-1.0f32, 1.0] {
            self.k.quad_uv([v3(s * a, y, -d), v3(s * a, y, z), v3(s * b, y2, z2), v3(s * b, y2, -d)], [[0.0; 2]; 4], v3(s * 0.75, 0.66, 0.0), &steel, [1.0; 4]);
        }
        // (up to the ceiling, where a collar closes the gap)
        let top = if self.head > 2.0 { self.head } else { 2.34 };
        self.k.bx([-0.125, 1.872, -d], [0.125, top - 0.002, -d + 0.25], &steel);
        for i in 0..4 {
            self.k.turned_z(v3(-0.06 + 0.04 * i as f32, 1.646, -d + 0.47), &[(0.007, 0.0), (0.006, 0.003), (0.0, 0.003)], 10, &iron);
        }
    }

    /// A pan with a rolled lip and its handle turned to `yaw`.
    pub(super) fn saucepan(&mut self, at: Vec3, r: f32, h: f32, yaw: f32, m: &Mat) {
        self.k.turned(at, &[(r * 0.9, 0.0), (r * 0.98, 0.006), (r, h - 0.003), (r * 1.03, h), (r * 0.98, h), (r * 0.96, 0.01), (0.0, 0.008)], 22, [1.0; 2], m);
        let o = v3(yaw.cos(), 0.0, yaw.sin());
        let iron = self.c.iron;
        self.k.sweep(&[(at + o * r * 0.98 + Vec3::Y * (h - 0.014), 0.018, 0.005), (at + o * (r + 0.05) + Vec3::Y * (h + 0.004), 0.013, 0.009), (at + o * (r + 0.17) + Vec3::Y * (h + 0.012), 0.022, 0.012)], v3(-o.z, 0.0, o.x), &iron);
    }

    fn fridge(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, metal, iron) = (self.c.wood, self.c.metal, self.c.iron);
        if self.e < 5 {
            // a larder cupboard with gauze in its doors
            self.k.bx([-w, 0.1, -d], [w, h - 0.03, d - 0.03], &wd);
            self.k.eased(v3(0.0, h - 0.015, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w + 0.02, 0.015, d), 0.006, &wd);
            self.legs(self.w, self.d - 0.03, 0.12, 0.06, &wd);
            self.fronts(-w + 0.01, w - 0.01, 0.12, h - 0.05, d - 0.03, 2, 1, false, &wd);
            for s in [-1.0f32, 1.0] {
                self.k.moulded(s * w * 0.5 - w * 0.33, s * w * 0.5 + w * 0.33, h * 0.55, h - 0.12, d - 0.012, &[(0.0, 0.0), (0.0, 0.006), (0.012, 0.006), (0.014, 0.0005)], &wd, &plain([0.34, 0.34, 0.31], 0.8));
            }
let m = plain(self.any(&super::clutter::GLAZE), 0.4);
            self.pot(v3(-w * 0.4, h, 0.0), 0.13, 0.24, &m);
            return;
        }
        let steel = self.tone(3) > 0;
        let m = if steel { bright([0.6, 0.61, 0.62], 0.36) } else { plain([0.83, 0.83, 0.81], 0.32) };
        for (x, z) in CORNERS {
            self.k.post(v3(x * (w - 0.06), 0.0, z * (d - 0.09)), 0.018, 0.0, 0.03, 10, &iron, false);
        }
        self.k.bx([-w, 0.03, -d], [w, h, d - 0.068], &m);
        self.k.bx([-w + 0.01, 0.055, d - 0.068], [w - 0.01, h - 0.008, d - 0.058], &plain([0.06, 0.06, 0.06], 0.8));
        let grip = if steel { metal } else { plain([0.3, 0.31, 0.32], 0.35) };
        for (a, b) in [(0.055, 0.677), (0.691, h - 0.004)] {
            self.k.pad([-w, a, d - 0.058], [w, b, d], 0.012, 0.0, 47, &m);
            let (y0, y1) = if a < 0.1 { (b - 0.36, b - 0.08) } else { (a + 0.08, a + 0.5) };
            self.grip(v3(-w + 0.055, y0, d), v3(-w + 0.055, y1, d), Vec3::Z * 0.05, 0.012, &grip);
        }
        if self.tier >= 2 && !self.analog && self.r.chance(0.5) {
            // a black panel with the place to fill a glass
            let y = (h * 0.62).min(1.12);
            self.k.pad([-0.1, y, d - 0.002], [0.12, y + 0.36, d + 0.004], 0.006, 0.0, 47, &plain([0.05, 0.05, 0.055], 0.25));
            self.k.bx([-0.07, y + 0.03, d + 0.004], [0.09, y + 0.21, d + 0.0045], &plain([0.012, 0.012, 0.013], 0.7));
            self.k.bx([-0.07, y + 0.03, d + 0.004], [0.09, y + 0.036, d + 0.02], &metal);
            self.k.bx([-0.012, y + 0.17, d + 0.004], [0.032, y + 0.21, d + 0.018], &grip);
            for i in 0..3 {
                let x = -0.055 + 0.05 * i as f32;
                self.k.bx([x, y + 0.285, d + 0.004], [x + 0.02, y + 0.288, d + 0.0045], &plain([0.75, 0.8, 0.84], 0.5));
            }
        } else {
        // notes and a photograph under magnets
        for i in 0..self.r.int(2, 5) {
            let (x, y, a) = (self.r.range([-0.1, w - 0.12]), 1.1 + 0.1 * i as f32 + self.r.range([0.0, 0.12]), self.r.range([-0.1, 0.1]));
            let (pw, ph) = (self.r.range([0.035, 0.07]), self.r.range([0.04, 0.09]));
            let c = self.any(&[[0.86, 0.85, 0.81], [0.8, 0.74, 0.55], [0.62, 0.68, 0.7], [0.72, 0.56, 0.48]]);
            self.k.block(v3(x, y.min(h - 0.12), d + 0.0012 + 0.0004 * i as f32), [v3(a.cos(), a.sin(), 0.0), v3(-a.sin(), a.cos(), 0.0), Vec3::Z], v3(pw, ph, 0.0006), &plain(c, 0.85));
            let mc = self.any(&[[0.55, 0.22, 0.2], [0.24, 0.3, 0.38], [0.2, 0.2, 0.2], [0.68, 0.56, 0.3]]);
            self.k.turned_z(v3(x, (y + ph - 0.012).min(h - 0.06), d + 0.002), &[(0.011, 0.0), (0.011, 0.005), (0.008, 0.007), (0.0, 0.007)], 10, &plain(mc, 0.4));
        }
        }
        if self.r.chance(0.6) {
            self.basket(v3(w * 0.3, h, -0.05), 0.17, 0.13, 0.15);
        }
        self.k.pad([-w + 0.08, h, -0.18], [-w + 0.3, h + 0.27, -0.08], 0.006, 0.0, 59, &plain(BOXES[self.tone(3)], 0.6));
    }

    fn island(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (unit, top) = self.kitchen_colours();
        let china = self.c.china;
        self.k.bx([-w + 0.05, 0.1, -d + 0.05], [w - 0.05, h - 0.036, d - 0.07], &unit);
        self.k.bx([-w + 0.1, 0.0, -d + 0.1], [w - 0.1, 0.1, d - 0.12], &Mat { col: unit.col * 0.55, ..unit });
        self.k.eased(v3(0.0, h - 0.018, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w, 0.018, d), 0.006, &top);
        self.fronts(-w + 0.05, w - 0.05, 0.104, h - 0.05, d - 0.07, 3, 1, false, &unit);
        // what the family leaves there: fruit, a letter or two, a mug, a cookery book
        self.bowl(v3(0.28, h, -0.06), 0.16, &china, true);
        let yaw = self.r.range([-0.5, 0.5]);
        self.open_book(v3(-w * 0.45, h, 0.08), yaw * 0.5);
        self.board_and_knife(v3(w * 0.72, h, 0.1), yaw);
        self.mug(v3(-w * 0.12, h, 0.16), yaw * 5.0);
        self.papers(v3(-w * 0.78, h, -0.16), yaw + 0.4, 0.001);
        self.vase(v3(0.0, h, -d * 0.45), 0.22);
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
        let stone = if self.e == 4 || self.e == 3 && self.r.chance(0.5) { dressed_stone([0.84, 0.82, 0.78]) } else { Mat::new(M_RUBBLE, [0.72, 0.61, 0.48]) };
        let first = self.k.m.vertices.len();
        let brick = Mat::new(M_BRICK, [0.42, 0.25, 0.19]);
        let (iron, dark, metal, linen, china, cloth) = (self.c.iron, self.c.dark, self.c.metal, self.c.linen, self.c.china, self.c.cloth);
        self.k.bx([-w, 0.0, -d], [w, 0.08, d], &dressed_stone([0.24, 0.225, 0.205]));
        if item == "forge" {
            let y = h * 0.8;
            self.k.bx([-w, 0.08, -d], [w, y, d - 0.1], &brick);
            self.k.bx([-w + 0.18, y, -d + 0.2], [w - 0.18, y + 0.01, d - 0.3], &plain([0.05, 0.04, 0.04], 1.0));
            for (a, b, c, e) in [(-w, w, -d, -d + 0.2), (-w, -w + 0.18, -d + 0.2, d - 0.1), (w - 0.18, w, -d + 0.2, d - 0.1), (-w + 0.18, w - 0.18, d - 0.3, d - 0.1)] {
                self.k.bx([a, y, c], [b, y + 0.14, e], &brick);
            }
            self.logs(v3(0.0, y + 0.02, -0.05), 0.24);
            // hood and bellows
                self.hood(1.65, 1.0, [w * 0.976, d * 0.976], 0.33, 0.0, &iron);
            self.k.soft([w + 0.04, 0.45, -d + 0.1], [w + 0.2, 0.95, -d + 0.8], 0.06, &cloth);
            return;
        }
        // jambs, back, lintel, and a mantelpiece or a plastered hood
        let breast = item == "hearth" && self.e >= 3;
        let (jw, top) = if breast { (0.24, 1.2) } else { (0.28, 1.45) };
        for (a, b) in [(-w, -w + jw), (w - jw, w)] {
            if stone.id == M_RUBBLE {
                // (its edges sharp: an eased one, turned to the fire, stood as a bright line round every jamb)
                let (lo, hi) = (v3(a, 0.08, -d), v3(b, top - 0.2, d - 0.16));
                self.k.eased((lo + hi) * 0.5, [Vec3::X, Vec3::Y, Vec3::Z], (hi - lo) * 0.5, 0.0, &stone);
            } else {
                self.k.bx([a, 0.08, -d], [b, top - 0.2, d - 0.16], &stone);
            }
            if breast {
                self.k.bx([a - 0.02, 0.08, d - 0.18], [b + 0.02, 0.22, d - 0.12], &stone);
                self.k.bx([a - 0.02, top - 0.24, d - 0.18], [b + 0.02, top - 0.16, d - 0.11], &stone);
            }
        }
        self.k.bx([-w, top - 0.2, -d], [w, top, d - 0.14], &if breast { stone } else { dark });
        // Bricks at the back, black with soot but where the fire burns them clean, low in the middle: how much of the brick
        // shows is in its colour, and uv is metres from the foot of the fire (rooms.wgsl `fire_brick`).
        let brick = Mat { layer: 4 << 8, ..brick };
        let (inner, rise) = (w - jw, top - 0.28);
        let shows = |x: f32, y: f32| brick.col * (0.05 + 0.6 * (-(x / 0.42).powi(2) - ((y - 0.2) / 0.3).powi(2)).exp());
        for (i, j) in (0..6).flat_map(|i| (0..6).map(move |j| (i, j))) {
            let p = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(i, j)| [inner * (i as f32 / 3.0 - 1.0), rise * j as f32 / 6.0]);
            self.k.quad_uv_cols(p.map(|[x, y]| v3(x, 0.08 + y, -d + 0.06)), p, Vec3::Z, &brick, p.map(|[x, y]| shows(x, y)));
        }
        let sooty = [0.34, 0.5, 0.2, 0.06].map(|k| brick.col * k);
        for s in [-1.0f32, 1.0] {
            let x = s * (w - jw - 0.002);
            self.k.quad_uv_cols([v3(x, 0.08, -d), v3(x, 0.08, d - 0.18), v3(x, top - 0.2, d - 0.18), v3(x, top - 0.2, -d)], [[0.5, 0.0], [0.5 + self.d - 0.18, 0.0], [0.5 + self.d - 0.18, rise], [0.5, rise]], v3(-s, 0.0, 0.0), &brick, sooty);
        }
        // the bed of ash, and the stone round it grey with it
        self.k.turned(v3(0.0, 0.08, -d * 0.3), &[(inner * 0.86, 0.0), (inner * 0.6, 0.022), (0.0, 0.034)], 24, [1.0, (d * 0.6 / inner).min(1.0)], &plain([0.055, 0.05, 0.047], 1.0));
        floor_shade(&mut self.k, v3(0.0, 0.08, -d * 0.15), inner * 1.25, d * 1.15, 1.3);
        self.logs(v3(0.0, 0.1, -d * 0.3), (w - jw) * 0.7);
        // soot and ash trodden out over the floor in front
        floor_shade(&mut self.k, v3(0.0, 0.0, d), w * 1.15, 0.75, 0.4);
        floor_shade(&mut self.k, v3(w * 0.25, 0.0, d + 0.12), w * 0.5, 0.35, 0.35);
        if breast {
            self.k.soft([-w - 0.08, top, -d], [w + 0.08, top + 0.05, d - 0.05], 0.015, &stone);
            // a clock and candlesticks on the shelf
            self.k.soft([-0.1, top + 0.05, -d + 0.1], [0.1, top + 0.27, -d + 0.22], 0.03, &dark);
            self.k.bx([-0.06, top + 0.12, -d + 0.22], [0.06, top + 0.24, -d + 0.223], &china);
            for s in [-1.0f32, 1.0] {
                let p = v3(s * w * 0.75, top + 0.05, -d + 0.16);
                self.k.turned(p, &[(0.04, 0.0), (0.012, 0.03), (0.012, 0.16), (0.03, 0.18)], 8, [1.0; 2], &metal);
                self.k.post(p, 0.011, 0.18, 0.32, 10, &linen, true);
                if self.e < 5 {
                    self.wick(p + Vec3::Y * 0.325, 0.036);
                }
                self.k.tube(&[v3(s * 0.22, 0.08, d - 0.24), v3(s * 0.22, 0.4, d - 0.24)], 0.014, 6, &metal);
            }
            self.k.bx([-w + jw, 0.08, d - 0.21], [w - jw, 0.3, d - 0.19], &iron);
            return self.hearthside(w, d);
        }
        // plastered, or of the same stone as the jambs
        let skin = if self.r.chance(0.5) { limewash([0.74, 0.7, 0.62]) } else { stone };
        self.hood(top, 1.0, [w, d - 0.07], 0.424, -0.07, &skin);
        // (a hearth is built of stones one man can lift, smaller than those of a house wall)
        for v in &mut self.k.m.vertices[first..] {
            if v.flags & 0xff == M_RUBBLE {
                v.uv = v.uv.map(|c| c * 2.4);
            }
        }
        if item == "cauldron_hearth" {
            let c = v3(0.0, 0.55, -d * 0.2);
            self.k.turned(c, &[(0.0, -0.17), (0.13, -0.15), (0.2, -0.04), (0.19, 0.08), (0.22, 0.13), (0.2, 0.13), (0.17, 0.08), (0.0, 0.06)], 12, [1.0; 2], &iron);
            self.k.tube(&[c + v3(-0.2, 0.12, 0.0), c + v3(0.0, 0.36, 0.0), c + v3(0.2, 0.12, 0.0)], 0.008, 5, &iron);
            self.k.tube(&[c + v3(0.0, 0.36, 0.0), v3(0.0, top - 0.18, -d * 0.2)], 0.01, 5, &iron);
        }
        self.hearthside(w, d);
    }

    /// A smoke hood standing on `y`, `h` high: `foot` its half width and half depth at the mouth, drawn in to `neck` of
    /// that nine tenths of the way up. The smoke that rolls out over the fire has blackened it from the mouth upwards.
    fn hood(&mut self, y: f32, h: f32, foot: [f32; 2], neck: f32, z: f32, m: &Mat) {
        const ROWS: usize = 10;
        const COLS: usize = 6;
        let half = |t: f32| { let k = 1.0 - (1.0 - neck) * (t / 0.9).min(1.0); v3(foot[0] * k, y + h * t, foot[1] * k) };
        let blot = self.r.range([0.0, TAU]);
        // the front, then the two sides (the back stands against the wall)
        for (out, along) in [(Vec3::Z, Vec3::X), (Vec3::X, -Vec3::Z), (-Vec3::X, Vec3::Z)] {
            let at = |c: usize, t: f32| {
                let (b, u) = (half(t), c as f32 / COLS as f32 * 2.0 - 1.0);
                (out + along * u) * b + v3(0.0, b.y, z)
            };
            let soot = |c: usize, t: f32| {
                let u = c as f32 / COLS as f32 * 2.0 - 1.0;
                let reach = 0.6 * (1.0 - 0.5 * u * u) + 0.09 * (u * 4.0 + blot).sin();
                let front = if out.z > 0.5 { 0.93 } else { 0.8 };
                // (soot is a little warmer than plain grey, and the whole hood has yellowed)
                m.col * v3(0.92, 0.88, 0.8) * (Vec3::ONE - v3(0.94, 0.97, 1.0) * (front * (-(t / reach.max(0.08)).powi(2)).exp()))
            };
            for r in 0..ROWS {
                // (a row ends where the slope does)
                let (t0, t1) = if r + 1 == ROWS { (0.9, 1.0) } else { (0.9 * r as f32 / 9.0, 0.9 * (r + 1) as f32 / 9.0) };
                for c in 0..COLS {
                    let p = [at(c, t0), at(c + 1, t0), at(c + 1, t1), at(c, t1)];
                    let n = (p[1] - p[0]).cross(p[3] - p[0]).normalize_or(out);
                    let n = if n.dot(out) < 0.0 { -n } else { n };
                    let uv = p.map(|p| [p.dot(along), p.y]);
                    self.k.quad_uv_cols(p, uv, n, m, [soot(c, t0), soot(c + 1, t0), soot(c + 1, t1), soot(c, t1)]);
                }
            }
        }
    }

    /// What lies about a hearth in use: ash and bits of charcoal raked out over the slab, logs drying beside it, a poker.
    fn hearthside(&mut self, w: f32, d: f32) {
        let bits = [plain([0.30, 0.285, 0.265], 1.0), plain([0.42, 0.40, 0.37], 1.0), plain([0.035, 0.032, 0.03], 1.0)];
        for i in 0..70 {
            // (most right before the mouth, a few kicked over the edge onto the floor)
            let (x, out) = (self.r.range([-1.0, 1.0]) * self.r.range([0.2, 1.0]) * w * 0.8, self.r.range([0.0, 1.0]));
            let z = d - 0.17 + out * out * 0.42;
            let s = self.r.range([0.0025, 0.009]) * if i % 9 == 0 { 1.7 } else { 1.0 };
            let y = if z > d { 0.0 } else { 0.08 };
            if (z - d).abs() < s {
                continue;
            }
            let a = self.r.range([0.0, TAU]);
            self.k.block(v3(x, y + s * 0.35, z), [v3(a.cos(), 0.0, a.sin()), Vec3::Y, v3(-a.sin(), 0.0, a.cos())], v3(s, s * 0.35, s * 0.7), &bits[i % 3]);
        }
        let side = if self.r.chance(0.5) { 1.0 } else { -1.0 };
        let (bark, cut) = (wood([0.23, 0.18, 0.135]), wood([0.6, 0.48, 0.33]));
        for (i, (y, z)) in [(0.12, -0.12), (0.12, -0.045), (0.186, -0.083)].into_iter().enumerate() {
            let (t, skew, len) = (self.r.range([0.034, 0.04]), self.r.range([-0.012, 0.012]), self.r.range([0.13, 0.165]));
            let x = side * (w - 0.18) + self.r.range([-0.015, 0.015]);
            let (a, b) = (v3(x - len, y, d + z - skew), v3(x + len, y, d + z + skew));
            self.k.turned_between(a, b, &[(t * 0.94, 0.0), (t, 0.04), (t * 1.05, 0.4), (t * 0.93, 0.75), (t * 0.97, 0.98), (t * 0.9, 1.0)], 11, &bark);
            for (p, q) in [(a, b), (b, a)] {
                self.k.turned_between(p, p + (p - q).normalize() * 0.001, &[(t * 0.93, 0.0), (t * 0.9, 1.0), (0.0, 1.0)], 11, &cut);
            }
            if i == 0 {
                floor_shade(&mut self.k, v3(x, 0.08, d - 0.083), 0.24, 0.13, 1.2);
            }
        }
        let iron = self.c.iron;
        let (foot, head) = (v3(-side * (w - 0.1), 0.08, d - 0.03), v3(-side * (w - 0.13), 0.78, d - 0.15));
        self.k.tube(&[foot, head], 0.006, 6, &iron);
        self.k.tube(&[head, head + v3(0.0, 0.03, 0.004), head + v3(0.022, 0.05, 0.004), head + v3(0.03, 0.028, 0.004)], 0.005, 6, &iron);
    }

    fn logs(&mut self, c: Vec3, r: f32) {
        // (bark, charred and glowing in its cracks: rooms.wgsl `fire_log`)
        let bark = Mat::new(M_WOOD, [0.15, 0.105, 0.075]).layer(4 << 8);
        for (a, y) in [(0.2f32, 0.05), (-0.35, 0.05), (1.3, 0.13), (0.9, 0.05)] {
            let v = v3(a.cos(), 0.0, a.sin() * 0.6) * r;
            // no log is round or straight: it swells at knots and thins towards one end
            let (t, thin) = (self.r.range([0.04, 0.056]), self.r.range([0.78, 0.95]));
            let mut prof = vec![(0.0, 0.0), (t * 0.9, 0.0), (t, 0.02)];
            for i in 1..7 {
                let u = i as f32 / 7.0;
                prof.push((t * (1.0 + (thin - 1.0) * u) * self.r.range([0.9, 1.08]), u));
            }
            prof.extend([(t * thin, 0.98), (t * thin * 0.88, 1.0), (0.0, 1.0)]);
            self.k.turned_between(c + Vec3::Y * y - v, c + Vec3::Y * (y + 0.02) + v, &prof, 14, &bark);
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

    // -------------------------------------------------------------- washing

    fn wc(&mut self, bars: bool) {
        let d = self.d * 0.5;
        let (china, metal, iron) = (self.c.china, self.c.metal, self.c.iron);
        let old = self.e < 5;
        let seat = if old { wood([0.34, 0.21, 0.13]) } else { plain([0.86, 0.86, 0.84], 0.25) };
        // the pan: a waisted foot, the bowl's egg shape, a rolled rim, and down inside to the water
        let (b, f) = (-d + 0.19, d - 0.02);
        let len = f - b;
        let egg = |k: f32, y: f32, w: f32| [w, b + len * (1.0 - k) * 0.35, f - len * (1.0 - k) * 0.65, y, w * 0.985];
        self.vessel(Vec3::ZERO, &[egg(0.7, 0.0, 0.115), egg(0.69, 0.02, 0.112), egg(0.63, 0.1, 0.1), egg(0.66, 0.2, 0.118), egg(0.82, 0.3, 0.158), egg(0.95, 0.365, 0.18), egg(0.965, 0.39, 0.183), egg(0.95, 0.4, 0.178), egg(0.78, 0.4, 0.138), egg(0.75, 0.385, 0.13), egg(0.6, 0.3, 0.11), egg(0.36, 0.235, 0.07)], &china);
        let water = egg(0.4, 0.255, 0.082);
        self.vessel(Vec3::ZERO, &[water, [0.01, (water[1] + water[2]) * 0.5 - 0.01, (water[1] + water[2]) * 0.5 + 0.01, 0.255, 0.01]], &plain([0.62, 0.67, 0.67], 0.08));
        self.k.pad([-0.105, 0.0, -d], [0.105, 0.36, b + 0.16], 0.03, 0.0, 59, &china);
        // the seat, open in the middle, the lid leaning back on the cistern
        self.vessel(Vec3::ZERO, &[egg(0.96, 0.404, 0.181), egg(0.985, 0.408, 0.187), egg(0.985, 0.418, 0.187), egg(0.96, 0.424, 0.181), egg(0.8, 0.424, 0.133), egg(0.77, 0.418, 0.127), egg(0.77, 0.404, 0.127)], &seat);
        let lid = self.apart(|q| q.vessel(Vec3::ZERO, &[[0.183, 0.0, len * 0.97, 0.0, 0.18], [0.187, -0.004, len * 0.985, 0.004, 0.184], [0.187, -0.004, len * 0.985, 0.012, 0.184], [0.178, 0.004, len * 0.96, 0.018, 0.175], [0.001, len * 0.499, len * 0.501, 0.021, 0.001]], &seat));
        let under = self.apart(|q| q.vessel(Vec3::ZERO, &[[0.001, len * 0.499, len * 0.501, -0.001, 0.001], [0.183, 0.0, len * 0.97, 0.0, 0.18]], &seat));
        for k in [&lid, &under] {
            self.k.place_q(k, v3(0.0, 0.424, b + 0.01), Quat::from_rotation_x(-FRAC_PI_2 - if old { 0.09 } else { -0.03 }));
        }
        for x in [-0.075f32, 0.075] {
            self.k.tube(&[v3(x - 0.022, 0.42, b + 0.02), v3(x + 0.022, 0.42, b + 0.02)], 0.0095, 10, &if old { metal } else { seat });
        }
        if old {
            // a high cistern on brackets, a flush pipe and a chain with its pull
            self.k.pad([-0.23, 1.86, -d], [0.23, 2.12, -d + 0.2], 0.02, 0.0, 63, &china);
            self.k.eased(v3(0.0, 2.13, -d + 0.1), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.24, 0.012, 0.11), 0.006, &china);
            for s in [-0.16f32, 0.16] {
                self.k.sweep(&[(v3(s, 1.72, -d + 0.008), 0.02, 0.012), (v3(s, 1.8, -d + 0.03), 0.02, 0.01), (v3(s, 1.853, -d + 0.17), 0.02, 0.01)], Vec3::X, &iron);
            }
            self.k.tube(&[v3(0.0, 0.34, -d + 0.05), v3(0.0, 1.87, -d + 0.05)], 0.017, 12, &metal);
            for y in [0.8, 1.45] {
                self.k.turned(v3(0.0, y, -d + 0.05), &[(0.017, 0.0), (0.022, 0.002), (0.022, 0.016), (0.017, 0.018)], 12, [1.0; 2], &metal);
            }
            self.k.tube(&[v3(0.1, 2.0, -d + 0.2), v3(0.27, 1.99, -d + 0.21)], 0.005, 6, &metal);
            self.k.cord(&[v3(0.265, 1.99, -d + 0.21), v3(0.265, 1.22, -d + 0.21)], 0.0025, &metal);
            self.k.turned(v3(0.265, 1.12, -d + 0.21), &[(0.0, 0.0), (0.012, 0.008), (0.016, 0.04), (0.009, 0.085), (0.0, 0.1)], 12, [1.0; 2], &china);
        } else {
            // a close cistern, its lid proud all round, a push button
            self.k.pad([-0.185, 0.36, -d], [0.185, 0.785, -d + 0.165], 0.03, 0.004, 59, &china);
            self.k.pad([-0.194, 0.79, -d], [0.194, 0.825, -d + 0.176], 0.012, 0.003, 63, &china);
            self.k.turned(v3(0.0, 0.825, -d + 0.085), &[(0.027, 0.0), (0.0265, 0.004), (0.023, 0.005), (0.0225, 0.003), (0.0, 0.0035)], 18, [1.0; 2], &metal);
            self.k.tube(&[v3(-0.13, 0.4, -d + 0.05), v3(-0.16, 0.24, -d + 0.05), v3(-0.16, 0.18, -d + 0.005)], 0.006, 7, &metal);
        }
        // paper on its holder, the end hanging; a spare on the floor with the brush
        let paper = plain([0.87, 0.86, 0.84], 0.95);
        let r = v3(0.31, 0.68, -d + 0.07);
        self.k.turned_between(r - Vec3::X * 0.05, r + Vec3::X * 0.05, &[(0.02, 0.0), (0.052, 0.0), (0.052, 1.0), (0.02, 1.0), (0.02, 0.0)], 18, &paper);
        self.k.bx([r.x - 0.05, r.y - 0.14, r.z + 0.0505], [r.x + 0.05, r.y, r.z + 0.052], &paper);
        self.k.tube(&[v3(r.x + 0.075, r.y + 0.03, -d), v3(r.x + 0.075, r.y + 0.03, r.z), v3(r.x + 0.075, r.y, r.z), v3(r.x - 0.06, r.y, r.z)], 0.005, 8, &metal);
        let s = v3(-0.27, 0.0, -d + 0.08);
        self.k.turned(s, &[(0.045, 0.0), (0.048, 0.01), (0.043, 0.12), (0.037, 0.12), (0.038, 0.02), (0.0, 0.02)], 16, [1.0; 2], &china);
        self.k.turned(s, &[(0.018, 0.05), (0.02, 0.1), (0.006, 0.13), (0.0055, 0.32), (0.009, 0.36), (0.0, 0.375)], 10, [1.0; 2], &if old { seat } else { metal });
        if !bars {
            self.k.turned(v3(0.29, 0.0, -d + 0.08), &[(0.02, 0.0), (0.054, 0.0), (0.054, 0.1), (0.02, 0.1), (0.02, 0.06)], 16, [1.0; 2], &paper);
        }
        if bars {
            for s in [-1.0f32, 1.0] {
                let x = s * 0.35;
                self.k.tube(&[v3(x, 0.7, -d + 0.01), v3(x, 0.7, d - 0.09), v3(x, 0.715, d - 0.055), v3(x, 0.805, d - 0.055), v3(x, 0.82, d - 0.09), v3(x, 0.82, -d + 0.01)], 0.016, 12, &metal);
                self.k.eased(v3(x, 0.76, -d + 0.006), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.045, 0.11, 0.006), 0.003, &metal);
            }
        }
    }

    fn stall(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let panel = if self.e >= 5 { plain([[0.5, 0.55, 0.55], [0.62, 0.6, 0.56], [0.36, 0.41, 0.43]][self.tone(3)], 0.42) } else { self.c.wood };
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
        door.turned_z(v3(-dw + 0.07, 1.02, 0.01), &[(0.024, 0.0), (0.024, 0.004), (0.02, 0.006), (0.0, 0.006)], 16, &metal);
        door.eased(v3(-dw + 0.07, 1.02, 0.02), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.004, 0.018, 0.006), 0.002, &metal);
        door.tube(&[v3(-dw * 0.5, 1.72, -0.01), v3(-dw * 0.5, 1.7, -0.05), v3(-dw * 0.5, 1.735, -0.06)], 0.006, 8, &metal);
        for y in [0.4, h - 0.3] {
            door.tube(&[v3(-0.004, y - 0.04, 0.008), v3(-0.004, y + 0.04, 0.008)], 0.008, 8, &metal);
        }
        self.k.place(&door, v3(w - 0.05, 0.0, d - 0.02), -0.35);
        // the pan at the back wall
        let wide = self.w > 1.3;
        let mut r = Rng::new(1);
        let mut o = F { k: Kb::default(), c: colours(self.e, self.tier, &mut r), r, e: self.e, tier: self.tier, head: 0.0, bare: false, analog: self.analog, lit: vec![], w: 0.4, h: 0.8, d: 0.7 };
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
        self.k.turned(v3(w - 0.02, 0.0, -d + 0.14), &[(0.09, 0.0), (0.12, 0.22), (0.11, 0.22), (0.08, 0.03), (0.0, 0.03)], 10, [1.0; 2], &plain([0.38, 0.47, 0.52], 0.5));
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
        // outside from under the bowl, over a soft rim, and in; the tap ledge at the back is wider than the rest
        let (h, b, f) = (w * 0.5, -d * 0.5, d * 0.5);
        let r = (w.min(d) * 0.42).min(0.16);
        self.vessel(c, &[[h * 0.4, b + d * 0.2, f - d * 0.36, -0.15, r * 0.5], [h * 0.78, b + d * 0.05, f - d * 0.14, -0.1, r * 0.8], [h * 0.97, b, f - 0.012, -0.03, r], [h, b, f, -0.012, r], [h * 0.995, b + 0.002, f - 0.002, -0.003, r], [h * 0.97, b + 0.006, f - 0.008, 0.0, r * 0.96], [h * 0.88, b + 0.085, f - 0.028, -0.001, r * 0.88], [h * 0.85, b + 0.092, f - 0.035, -0.008, r * 0.85], [h * 0.76, b + 0.105, f - 0.055, -0.06, r * 0.8], [h * 0.52, b + 0.13, f - 0.11, -0.108, r * 0.6], [0.022, 0.018, 0.062, -0.118, 0.022]], &china);
        self.k.turned(c + v3(0.0, -0.1175, 0.04), &[(0.024, 0.0), (0.022, 0.003), (0.016, 0.001), (0.0, -0.001)], 14, [1.0; 2], &metal);
        let t = c + v3(0.0, 0.0, b + 0.045);
        if self.e < 5 {
            for s in [-1.0f32, 1.0] {
                let p = t + v3(s * w * 0.27, 0.0, 0.0);
                self.k.turned(p, &[(0.019, 0.0), (0.019, 0.005), (0.012, 0.012), (0.011, 0.055), (0.015, 0.06), (0.0, 0.066)], 12, [1.0; 2], &metal);
                self.k.tube(&[p + Vec3::Y * 0.04, p + v3(0.0, 0.055, 0.05), p + v3(0.0, 0.04, 0.075)], 0.009, 9, &metal);
                for q in [Vec3::X, Vec3::Z] {
                    self.k.tube(&[p + Vec3::Y * 0.074 - q * 0.024, p + Vec3::Y * 0.074 + q * 0.024], 0.0055, 8, &metal);
                }
            }
        } else {
            self.k.turned(t, &[(0.025, 0.0), (0.025, 0.004), (0.02, 0.007), (0.0195, 0.075), (0.021, 0.08), (0.02, 0.105), (0.0, 0.108)], 16, [1.0; 2], &metal);
            self.k.sweep(&[(t + v3(0.0, 0.055, 0.012), 0.024, 0.016), (t + v3(0.0, 0.062, 0.07), 0.022, 0.013), (t + v3(0.0, 0.052, 0.118), 0.02, 0.011)], Vec3::X, &metal);
            self.k.sweep(&[(t + v3(0.0, 0.105, 0.0), 0.014, 0.008), (t + v3(0.0, 0.13, 0.055), 0.01, 0.005)], Vec3::X, &metal);
        }
    }

    /// Soap in a dish or a pump, and brushes in a glass.
    pub(super) fn wash_things(&mut self, at: Vec3, soap: Vec3) {
        let (china, metal) = (self.c.china, self.c.metal);
        self.k.turned(at, &[(0.032, 0.0), (0.036, 0.09), (0.0335, 0.09), (0.03, 0.012), (0.0, 0.012)], 14, [1.0; 2], &china);
        for (i, c) in [[0.56, 0.66, 0.68], [0.78, 0.6, 0.5], [0.8, 0.8, 0.76]].into_iter().take(if self.e < 5 { 1 } else { 2 }).enumerate() {
            let a = 0.7 + 2.6 * i as f32;
            let o = v3(a.cos(), 0.0, a.sin());
            let m = if self.e < 5 { wood([0.6, 0.46, 0.3]) } else { plain(c, 0.35) };
            self.k.sweep(&[(at + Vec3::Y * 0.015 - o * 0.015, 0.008, 0.005), (at + Vec3::Y * 0.12 + o * 0.03, 0.007, 0.005), (at + Vec3::Y * 0.185 + o * 0.052, 0.011, 0.006)], v3(-o.z, 0.0, o.x), &m);
            self.k.block(at + Vec3::Y * 0.172 + o * 0.056, [v3(-o.z, 0.0, o.x), Vec3::Y, o], v3(0.005, 0.013, 0.006), &plain([0.86, 0.87, 0.86], 0.9));
        }
        if self.e < 5 {
            self.k.turned(soap, &[(0.0, 0.0), (0.03, 0.002), (0.045, 0.014), (0.043, 0.014), (0.028, 0.006), (0.0, 0.005)], 14, [1.0, 0.75], &china);
            self.k.pad([soap.x - 0.028, soap.y + 0.006, soap.z - 0.018], [soap.x + 0.028, soap.y + 0.026, soap.z + 0.018], 0.009, 0.003, 63, &plain([0.78, 0.72, 0.58], 0.4));
        } else {
            let c = self.any(&super::clutter::GLAZE);
            self.k.turned(soap, &[(0.03, 0.0), (0.032, 0.004), (0.032, 0.1), (0.026, 0.115), (0.011, 0.12), (0.011, 0.135), (0.0, 0.135)], 14, [1.0; 2], &plain(c, 0.35));
            self.k.tube(&[soap + Vec3::Y * 0.13, soap + Vec3::Y * 0.158, soap + v3(0.0, 0.156, 0.04)], 0.0045, 8, &metal);
        }
    }

    fn basin(&mut self) {
        let (d, h) = (self.d * 0.5, self.h);
        let (china, wd, dark, metal, linen) = (self.c.china, self.c.wood, self.c.dark, self.c.metal, self.c.linen);
        if self.e < 4 {
            // a washstand with a jug in its bowl
            self.legs(self.w, self.d, h - 0.1, 0.05, &dark);
            self.k.eased(v3(0.0, h - 0.1, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(self.w * 0.5, 0.02, d), 0.008, &wd);
            self.k.turned(v3(0.0, h - 0.08, 0.02), &[(0.08, 0.0), (0.09, 0.012), (0.17, 0.07), (0.195, 0.12), (0.19, 0.123), (0.165, 0.075), (0.08, 0.022), (0.0, 0.02)], 24, [1.0; 2], &china);
            self.jug(v3(0.0, h - 0.06, 0.02), 0.5, 0.26);
            self.throw(v3(self.w * 0.5 - 0.05, h - 0.078, 0.02), FRAC_PI_2, 0.03, 0.2, 0.26, 0.06, &linen);
            return;
        }
        if self.e >= 5 && self.tier >= 2 {
            // a small vanity unit
            let (unit, _) = self.kitchen_colours();
            let (a, y1) = (self.w * 0.45, h - 0.075);
            self.k.bx([-a, 0.25, -d], [a, h - 0.19, d - 0.055], &unit);
            for x in [-a, a - 0.018] {
                self.k.bx([x, h - 0.2, -d], [x + 0.018, y1, d - 0.055], &unit);
            }
            self.k.bx([-a, h - 0.2, d - 0.07], [a, y1, d - 0.055], &unit);
            self.fronts(-a, a, 0.254, y1, d - 0.055, 1, 2, true, &unit);
            let (hw, r) = (self.w * 0.5, 0.02);
            self.vessel(v3(0.0, h, 0.0), &[[hw - 0.004, -d, d - 0.006, -0.072, r], [hw, -d, d, -0.066, r], [hw, -d, d, -0.008, r], [hw - 0.006, -d, d - 0.006, 0.0, r], [hw - 0.045, -d + 0.1, d - 0.04, -0.001, 0.05], [hw - 0.055, -d + 0.108, d - 0.05, -0.012, 0.055], [hw - 0.075, -d + 0.12, d - 0.07, -0.085, 0.06], [hw - 0.12, -d + 0.15, d - 0.11, -0.112, 0.05], [0.02, 0.0, 0.04, -0.118, 0.02]], &china);
            let t = v3(0.0, h, -d + 0.055);
            self.k.turned(t, &[(0.025, 0.0), (0.025, 0.004), (0.02, 0.007), (0.0195, 0.075), (0.021, 0.08), (0.02, 0.105), (0.0, 0.108)], 16, [1.0; 2], &metal);
            self.k.sweep(&[(t + v3(0.0, 0.055, 0.012), 0.024, 0.016), (t + v3(0.0, 0.062, 0.07), 0.022, 0.013), (t + v3(0.0, 0.052, 0.118), 0.02, 0.011)], Vec3::X, &metal);
            self.k.sweep(&[(t + v3(0.0, 0.105, 0.0), 0.014, 0.008), (t + v3(0.0, 0.13, 0.055), 0.01, 0.005)], Vec3::X, &metal);
            self.wash_things(v3(self.w * 0.39, h, -d + 0.05), v3(-self.w * 0.38, h, -d + 0.05));
        } else {
            self.k.turned(v3(0.0, 0.0, -0.05), &[(0.115, 0.0), (0.11, 0.02), (0.085, 0.07), (0.068, 0.3), (0.07, h - 0.24), (0.105, h - 0.12)], 20, [1.0, 0.9], &china);
            self.basin_bowl(v3(0.0, h, 0.0), self.w * 0.98, self.d * 0.98);
            self.wash_things(v3(self.w * 0.37, h, -d + 0.045), v3(-self.w * 0.36, h, -d + 0.045));
        }
        // a towel on its ring
        let x = self.w * 0.5 + 0.14;
        self.k.tube(&[v3(x, h + 0.33, -d), v3(x, h + 0.33, -d + 0.05)], 0.009, 8, &metal);
        let ring: Vec<Vec3> = (0..=16).map(|i| { let (s, c) = (if i == 16 { 0.0 } else { i as f32 / 16.0 * TAU }).sin_cos(); v3(x + s * 0.075, h + 0.255 + c * 0.075, -d + 0.045) }).collect();
        self.k.tube(&ring, 0.004, 7, &metal);
        let towel = self.c.cloth2;
        self.throw(v3(x, h + 0.183, -d + 0.045), 0.0, 0.012, 0.15, 0.36, 0.28, &towel);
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
        self.k.eased(v3(0.0, h - 0.03, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w, 0.02, d), 0.006, &top);
        for i in 0..n {
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            self.basin_bowl(v3(x, h + 0.105, 0.02), 0.44, 0.38);
            if !public {
                self.wash_things(v3(x + 0.28, h - 0.01, -d + 0.09), v3(x - 0.28, h - 0.01, -d + 0.09));
            }
        }
        if !public {
            self.folded(v3(0.0, h - 0.01, 0.05), 0.0, 0.17, 0.24, 2);
        }
        // the mirror over them
        self.k.moulded(-w + 0.04, w - 0.04, h + 0.25, h + 1.05, -d, &[(0.0, 0.0), (0.0, 0.018), (0.002, 0.02), (0.009, 0.02), (0.01, 0.012)], &metal, &bright([0.66, 0.71, 0.74], 0.06));
    }

    fn shower(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (china, metal) = (self.c.china, self.c.metal);
        // a tray that falls to the waste
        self.vessel(Vec3::ZERO, &[[w, -d, d, 0.0, 0.02], [w, -d, d, 0.052, 0.02], [w - 0.004, -d + 0.004, d - 0.004, 0.06, 0.02], [w - 0.045, -d + 0.045, d - 0.045, 0.06, 0.03], [w - 0.055, -d + 0.055, d - 0.055, 0.045, 0.04], [0.05, -0.05, 0.05, 0.032, 0.049]], &china);
        self.k.turned(v3(0.0, 0.032, 0.0), &[(0.055, 0.0), (0.053, 0.005), (0.045, 0.004), (0.0, 0.004)], 18, [1.0; 2], &metal);
        // tiled back, glass sides, a sliding door left half open
        let c = [[0.72, 0.75, 0.74], [0.8, 0.78, 0.74], [0.56, 0.62, 0.62]][self.tone(3)];
        self.k.bx([-w, 0.06, -d], [w, h, -d + 0.005], &plain([0.62, 0.61, 0.59], 0.9));
        let (nx, ny) = ((self.w / 0.225).round() as usize, ((h - 0.06) / 0.3).round() as usize);
        for i in 0..nx {
            for j in 0..ny {
                let (a, y) = (-w + self.w * i as f32 / nx as f32, 0.06 + (h - 0.06) * j as f32 / ny as f32);
                let m = plain(shade(c, self.r.range([0.96, 1.03])), 0.22);
                self.k.moulded(a + 0.001, a + self.w / nx as f32 - 0.001, y + 0.001, y + (h - 0.06) / ny as f32 - 0.001, -d, &[(0.0, 0.005), (0.002, 0.009)], &m, &m);
            }
        }
        let gl = clear_glass();
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * (w - 0.01) - 0.003, 0.075, -d + 0.02], [s * (w - 0.01) + 0.003, h - 0.03, d - 0.02], &gl);
            for (y0, y1) in [(0.058, 0.08), (h - 0.03, h)] {
                self.k.bx([s * (w - 0.01) - 0.01, y0, -d + 0.01], [s * (w - 0.01) + 0.01, y1, d], &metal);
            }
            self.k.bx([s * (w - 0.01) - 0.01, 0.06, d - 0.03], [s * (w - 0.01) + 0.01, h, d], &metal);
        }
        self.k.bx([-w + 0.02, 0.08, d - 0.02], [0.0, h - 0.03, d - 0.014], &gl);
        self.k.bx([-w + 0.16, 0.08, d - 0.008], [0.16, h - 0.03, d - 0.002], &gl);
        for (y0, y1) in [(0.058, 0.08), (h - 0.03, h)] {
            self.k.bx([-w, y0, d - 0.03], [w, y1, d], &metal);
        }
        self.k.bx([-0.012, 0.08, d - 0.026], [0.012, h - 0.03, d - 0.01], &metal);
        self.grip(v3(0.12, 0.9, d - 0.002), v3(0.12, 1.15, d - 0.002), Vec3::Z * 0.035, 0.008, &metal);
        // valve, riser, a rose overhead and a hand set on a hose
        self.k.tube(&[v3(0.0, 1.05, -d + 0.045), v3(0.0, h - 0.05, -d + 0.045), v3(0.0, h - 0.015, -d + 0.08), v3(0.0, h - 0.015, -d + 0.34), v3(0.0, h - 0.05, -d + 0.36)], 0.0105, 10, &metal);
        self.k.turned(v3(0.0, h - 0.065, -d + 0.36), &[(0.0, 0.0), (0.098, 0.0), (0.1, 0.003), (0.099, 0.01), (0.03, 0.016), (0.014, 0.024)], 24, [1.0; 2], &metal);
        self.k.turned_between(v3(-0.14, 1.05, -d + 0.045), v3(0.14, 1.05, -d + 0.045), &[(0.0, 0.0), (0.021, 0.0), (0.021, 0.2), (0.018, 0.21), (0.018, 0.79), (0.021, 0.8), (0.021, 1.0), (0.0, 1.0)], 16, &metal);
        self.k.tube(&[v3(0.02, 1.52, -d + 0.05), v3(0.07, 1.55, -d + 0.1), v3(0.075, 1.68, -d + 0.13)], 0.011, 9, &metal);
        self.k.cord(&[v3(0.07, 1.55, -d + 0.1), v3(0.12, 1.3, -d + 0.07), v3(0.1, 0.8, -d + 0.05), v3(0.03, 0.72, -d + 0.045), v3(-0.01, 0.85, -d + 0.045), v3(0.0, 1.03, -d + 0.045)], 0.0065, &metal);
        // bottles on a corner shelf
        self.k.bx([-w + 0.02, 1.12, -d], [-w + 0.24, 1.126, -d + 0.11], &gl);
        for (i, c) in [[0.8, 0.79, 0.74], [0.4, 0.5, 0.5], [0.66, 0.5, 0.42]].into_iter().enumerate() {
            let t = self.r.range([0.16, 0.22]);
            self.bottle(v3(-w + 0.065 + 0.065 * i as f32, 1.126, -d + 0.055), 0.026, t, &plain(c, 0.35), [0.85, 0.84, 0.8], [0.3, 0.3, 0.3]);
        }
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
        // rounded all round: outside, rim, and down the inside; free-standing on claw feet in its day
        let free = self.e == 4;
        let foot = if free { 0.13 } else { 0.0 };
        let ring = |i: f32, y: f32, r: f32| [w - i, -d + i, d - i, y, r];
        let mut rings = if free {
            vec![ring(0.16, foot, 0.2), ring(0.09, foot + 0.06, 0.26), ring(0.035, foot + 0.24, 0.32), ring(0.02, h - 0.03, 0.33), ring(0.003, h - 0.022, 0.34), ring(0.0, h - 0.01, 0.34), ring(0.008, h, 0.34), ring(0.03, h, 0.32), ring(0.042, h - 0.012, 0.31)]
        } else {
            // a panelled front under the roll
            self.k.bx([-w + 0.01, 0.0, d - 0.04], [w - 0.01, h - 0.036, d - 0.025], &china);
            for s in [-1.0f32, 1.0] {
                self.k.bx([s * (w - 0.017) - 0.007, 0.0, -d], [s * (w - 0.017) + 0.007, h - 0.036, d - 0.04], &china);
            }
            self.k.moulded(-w + 0.012, w - 0.012, 0.07, h - 0.042, d - 0.025, &[(0.0, 0.0), (0.0, 0.01), (0.05, 0.01), (0.056, 0.005)], &china, &china);
            vec![ring(0.004, h - 0.042, 0.02), ring(0.0, h - 0.036, 0.022), ring(0.0, h - 0.008, 0.022), ring(0.008, h, 0.025), ring(0.05, h, 0.14), ring(0.062, h - 0.012, 0.17)]
        };
        rings.extend([ring(0.085, h - 0.12, 0.2), ring(0.12, foot + 0.16, 0.19), ring(0.17, foot + 0.115, 0.16), ring(0.26, foot + 0.1, 0.1), [0.03, -0.03, 0.03, foot + 0.096, 0.02]]);
        self.vessel(Vec3::ZERO, &rings, &china);
        if free {
            for (x, z) in CORNERS {
                self.k.sweep(&[(v3(x * (w - 0.27), foot + 0.05, z * (d - 0.17)), 0.07, 0.03), (v3(x * (w - 0.25), foot * 0.65, z * (d - 0.125)), 0.055, 0.035), (v3(x * (w - 0.25), 0.025, z * (d - 0.14)), 0.035, 0.03), (v3(x * (w - 0.25), 0.0, z * (d - 0.12)), 0.06, 0.035)], v3(1.0, 0.0, 0.0), &metal);
            }
        }
        // taps at the end, waste, overflow
        let x = w - 0.06;
        if free {
            for s in [-1.0f32, 1.0] {
                self.k.tube(&[v3(x, h - 0.02, s * 0.09), v3(x, h + 0.075, s * 0.09)], 0.012, 10, &metal);
                self.k.tube(&[v3(x, h + 0.05, s * 0.09), v3(x - 0.07, h + 0.055, s * 0.07), v3(x - 0.09, h + 0.03, s * 0.065)], 0.011, 10, &metal);
                for q in [Vec3::X, Vec3::Z] {
                    self.k.tube(&[v3(x, h + 0.09, s * 0.09) - q * 0.03, v3(x, h + 0.09, s * 0.09) + q * 0.03], 0.006, 8, &metal);
                }
            }
        } else {
            self.k.turned_between(v3(x + 0.02, h + 0.05, -0.12), v3(x + 0.02, h + 0.05, 0.12), &[(0.0, 0.0), (0.021, 0.0), (0.021, 0.2), (0.017, 0.21), (0.017, 0.79), (0.021, 0.8), (0.021, 1.0), (0.0, 1.0)], 16, &metal);
            for s in [-0.06f32, 0.06] {
                self.k.tube(&[v3(x + 0.02, h, s), v3(x + 0.02, h + 0.05, s)], 0.011, 10, &metal);
            }
            self.k.sweep(&[(v3(x + 0.01, h + 0.052, 0.0), 0.034, 0.018), (v3(x - 0.09, h + 0.046, 0.0), 0.03, 0.012)], Vec3::Z, &metal);
        }
        self.k.turned(v3(w - 0.32, foot + 0.099, 0.0), &[(0.034, 0.0), (0.032, 0.004), (0.024, 0.002), (0.0, 0.002)], 16, [1.0; 2], &metal);
        // a towel over the edge, a rack of bottles at the wall end, a mat on the floor
        self.throw(v3(-0.1, h, d - 0.022), 0.0, 0.05, 0.42, 0.3, 0.2, &towel);
        for (i, c) in [[0.8, 0.79, 0.74], [0.45, 0.52, 0.5], [0.68, 0.52, 0.44]].into_iter().enumerate().take(if free { 0 } else { 3 }) {
            let t = self.r.range([0.17, 0.23]);
            self.bottle(v3(-w + 0.07 + 0.07 * i as f32, h, -d + 0.03), 0.024, t, &plain(c, 0.35), [0.85, 0.84, 0.8], [0.3, 0.3, 0.3]);
        }
    }

    fn urinal(&mut self) {
        let d = self.d * 0.5;
        let (china, metal) = (self.c.china, self.c.metal);
        self.k.pad([-0.175, 0.56, -d], [0.175, 1.14, -d + 0.08], 0.035, 0.0, 47, &china);
        self.vessel(v3(0.0, 0.0, 0.0), &[[0.04, -d + 0.02, -d + 0.14, 0.45, 0.038], [0.1, -d + 0.01, -d + 0.22, 0.5, 0.09], [0.165, -d + 0.01, -d + 0.31, 0.6, 0.15], [0.182, -d + 0.01, -d + 0.345, 0.69, 0.165], [0.18, -d + 0.012, -d + 0.35, 0.7, 0.163], [0.166, -d + 0.05, -d + 0.334, 0.702, 0.15], [0.14, -d + 0.07, -d + 0.3, 0.63, 0.12], [0.08, -d + 0.09, -d + 0.23, 0.56, 0.065], [0.02, -d + 0.13, -d + 0.17, 0.545, 0.018]], &china);
        self.k.turned(v3(0.0, 0.546, -d + 0.15), &[(0.03, 0.0), (0.028, 0.004), (0.0, 0.005)], 14, [1.0; 2], &metal);
        self.k.tube(&[v3(0.0, 1.13, -d + 0.045), v3(0.0, 1.36, -d + 0.045)], 0.013, 10, &metal);
        self.k.turned_z(v3(0.0, 1.3, -d + 0.05), &[(0.03, 0.0), (0.03, 0.012), (0.02, 0.018), (0.02, 0.03), (0.0, 0.032)], 16, &metal);
        self.k.bx([0.21, 0.5, -d], [0.226, 1.3, d + 0.05], &plain([0.6, 0.63, 0.63], 0.4));
        for y in [0.62, 1.18] {
            self.k.bx([0.195, y - 0.03, -d], [0.241, y + 0.03, -d + 0.04], &metal);
        }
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
        let white = plain([0.82, 0.82, 0.81], 0.32);
        let grey = plain([0.56, 0.57, 0.58], 0.4);
        for (i, (a, b)) in [(-w, -0.004), (0.004, w)].into_iter().enumerate() {
            let c = (a + b) * 0.5;
            self.k.bx([a + 0.02, 0.0, -d + 0.05], [b - 0.02, 0.02, d - 0.05], &iron);
            self.k.pad([a, 0.02, -d], [b, h - 0.03, d - 0.02], 0.012, 0.0, 63, &white);
            self.k.pad([a, h - 0.028, -d], [b, h, d - 0.014], 0.01, 0.0, 63, &white);
            // the panel: drawer, dial, a dark strip of figures and a row of buttons
            self.k.moulded(a + 0.02, a + 0.19, h - 0.135, h - 0.045, d - 0.02, &[(0.0, 0.0), (0.0, 0.002), (0.002, 0.004)], &white, &white);
            self.k.bx([a + 0.2, h - 0.12, d - 0.02], [a + 0.33, h - 0.06, d - 0.018], &plain([0.05, 0.055, 0.06], 0.2));
            self.k.turned_z(v3(b - 0.2, h - 0.09, d - 0.02), &[(0.034, 0.0), (0.034, 0.003), (0.027, 0.004), (0.026, 0.024), (0.023, 0.027), (0.0, 0.027)], 20, &grey);
            for k in 0..4 {
                self.k.turned_z(v3(b - 0.13 + 0.03 * k as f32, h - 0.09, d - 0.02), &[(0.0085, 0.0), (0.008, 0.003), (0.0, 0.003)], 10, &grey);
            }
            // the porthole: ring, bowed glass, the drum's dark and what turns in it
            let o = v3(c, 0.44, d - 0.02);
            let rim = if i == 0 { metal } else { grey };
            self.k.turned_z(o, &[(0.205, 0.0), (0.205, 0.016), (0.2, 0.024), (0.185, 0.03), (0.155, 0.026), (0.148, 0.012)], 28, &rim);
            self.k.turned_z(o, &[(0.15, 0.012), (0.1, 0.03), (0.05, 0.038), (0.0, 0.04)], 24, &plain([0.05, 0.06, 0.065], 0.08));
            self.k.eased(o + v3(-0.185, 0.0, 0.026), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.013, 0.045, 0.012), 0.005, &rim);
            self.k.moulded(b - 0.14, b - 0.03, 0.05, 0.13, d - 0.02, &[(0.0, 0.0), (0.0, 0.001), (0.002, 0.003)], &white, &white);
        }
        // folded washing, a basket of it, powder
        self.folded(v3(w * 0.45, h, 0.0), 0.05, 0.3, 0.26, 4);
        self.basket(v3(-w * 0.55, h, 0.0), 0.22, 0.16, 0.2);
        for i in 0..3 {
            let (x, z, a) = (-w * 0.55 + 0.09 * (i as f32 - 1.0), 0.05 * (i as f32 - 1.0), i as f32 * 1.1);
            let m = [cloth2, self.c.linen, self.c.cloth][i];
            let seed = self.wob();
            self.k.pillow(v3(x, h + 0.19 + 0.012 * i as f32, z), Quat::from_rotation_y(a) * Quat::from_rotation_x(-1.45), 0.2, 0.16, 0.08, seed, &m, None);
        }
        let g = plain([0.5, 0.58, 0.6], 0.4);
        self.bottle(v3(w * 0.05, h, -d + 0.12), 0.05, 0.27, &g, [0.84, 0.83, 0.79], [0.3, 0.38, 0.45]);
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
        self.k.lath(v3(w - 0.75, h + 0.25, -d + 0.03), v3(w - 0.25, h + 0.32, -d + 0.03), Vec3::Z, 0.1, 0.006, &metal);
        for i in 0..3 {
            let x = -w + 0.3 + i as f32 * 0.4;
            self.k.bx([x, 0.24, -0.15], [x + 0.3, 0.38 + 0.05 * (i % 2) as f32, 0.15], &cloth);
        }
    }

    fn anvil(&mut self) {
        let iron = plain([0.13, 0.13, 0.14], 0.45);
        let (h, wd, pale) = (self.h, self.c.dark, self.c.pale);
        self.k.post(Vec3::ZERO, 0.17, 0.0, h - 0.3, 12, &wd, true);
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
            self.k.post(v3(-w * 0.6, 0.0, -d * 0.4), 0.03, h - 0.02, h + 0.2, 8, &metal, false);
            self.k.post(v3(-w * 0.6, 0.0, -d * 0.4), 0.045, h + 0.2, h + 0.35, 10, &plain([0.9, 0.55, 0.1], 0.4), true);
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
                self.k.lath(v3(x, y + 0.1, -d + 0.05), v3(x, y + h / 3.0 - 0.1, d - 0.05), Vec3::X, 0.05, 0.03, &blue);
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
            self.k.lath(v3(x, 1.0, -d + 0.03), v3(x, 1.65, -d + 0.35), Vec3::X, 0.03, 0.03, &dark);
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
        self.k.post(v3(0.17, 0.0, 0.0), 0.015, 0.29, 0.44, 6, &wd, true);
        self.k.turned(Vec3::ZERO, &[(0.3, 0.0), (0.27, 0.02)], 12, [1.0; 2], &plain([0.8, 0.74, 0.58], 1.0));
    }

    fn loom(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, linen, cloth) = (self.c.wood, self.c.linen, self.c.cloth);
        for x in [-w + 0.06, w - 0.06] {
            self.k.lath(v3(x, 0.0, d * 0.4), v3(x, h, -d * 0.7), Vec3::X, 0.08, 0.07, &wd);
        }
        self.k.tube(&[v3(-w, h - 0.05, -d * 0.66), v3(w, h - 0.05, -d * 0.66)], 0.045, 8, &wd);
        self.k.tube(&[v3(-w, 0.9, d * 0.05), v3(w, 0.9, d * 0.05)], 0.025, 6, &wd);
        let (a, b) = (v3(0.0, h - 0.1, -d * 0.6), v3(0.0, h * 0.6, -d * 0.18));
        self.k.lath(a, b, v3(0.0, 0.35, 1.0), self.w - 0.35, 0.012, &cloth);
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
        self.k.lath(v3(-w, 0.66, -d + 0.055), v3(w, 0.66, -d + 0.055), v3(0.0, 0.15, 1.0), h - 0.43, 0.025, &wd);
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
            self.k.post(p, 0.018, 0.25, 0.5, 12, &linen, true);
            self.wick(p + Vec3::Y * 0.505, 0.04);
        }
    }

    fn lectern(&mut self) {
        let (wd, dark, linen, h) = (self.c.wood, self.c.dark, self.c.linen, self.h);
        self.k.bx([-0.25, 0.0, -0.22], [0.25, 0.06, 0.22], &dark);
        self.k.turned(Vec3::ZERO, &[(0.12, 0.06), (0.05, 0.14), (0.07, 0.5), (0.045, 0.6), (0.09, h - 0.12)], 8, [1.0; 2], &wd);
        self.k.lath(v3(-0.28, h - 0.04, 0.0), v3(0.28, h - 0.04, 0.0), v3(0.0, 1.0, -0.4), 0.46, 0.03, &wd);
        self.k.lath(v3(-0.2, h - 0.01, 0.0), v3(0.2, h - 0.01, 0.0), v3(0.0, 1.0, -0.4), 0.3, 0.035, &linen);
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
            self.k.post(v3(c + s * 0.44, 0.0, z1 - 0.02), 0.045, 0.0, 1.55, 8, &stone, true);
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
            self.k.lath(v3(x, 0.8, d - 0.05), v3(x, 2.0, -d + 0.1), Vec3::X, 0.12, 0.03, &dark);
        }
    }

    fn shrine(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let red = Mat::new(M_PAINT, [0.55, 0.12, 0.08]);
        let (gold, dark) = (bright([0.9, 0.68, 0.28], 0.3), self.c.dark);
        self.k.bx([-w, 0.0, -d], [w, 0.5, d], &red);
        self.k.soft([-w - 0.04, 0.5, -d], [w + 0.04, 0.56, d + 0.03], 0.015, &dark);
        for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 0.45), (-1.0f32, 0.45f32)] {
            self.k.post(v3(x * (w - 0.12), 0.0, z * (d - 0.12)), 0.05, 0.56, h - 0.25, 10, &red, false);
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

    /// A steel panel radiator with its valve, or cast-iron columns on feet.
    fn radiator(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let metal = self.c.metal;
        if self.e < 5 {
            let m = plain([[0.55, 0.52, 0.46], [0.33, 0.35, 0.34], [0.7, 0.68, 0.62]][self.tone(3)], 0.45);
            let n = (self.w / 0.062).round() as usize;
            let foot = 0.08;
            for i in 0..n {
                let x = -w + self.w * (i as f32 + 0.5) / n as f32;
                let y0 = if i == 0 || i + 1 == n { 0.0 } else { foot };
                for z in [-d * 0.62, 0.0, d * 0.62] {
                    self.k.eased(v3(x, (foot + h) * 0.5, z), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.021, (h - foot) * 0.5 - 0.02, d * 0.24), 0.011, &m);
                }
                self.k.eased(v3(x, h - 0.022, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.029, 0.026, d), 0.014, &m);
                self.k.eased(v3(x, foot + 0.02, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.029, 0.024, d), 0.014, &m);
                if y0 == 0.0 {
                    for z in [-d * 0.7, d * 0.7] {
                        self.k.leg(v3(x, foot + 0.01, z), v3(x, 0.0, z * 1.15), 0.034, 0.03, &m);
                    }
                }
            }
            self.k.tube(&[v3(w - 0.01, foot + 0.02, 0.0), v3(w + 0.05, foot + 0.02, 0.0), v3(w + 0.05, 0.0, 0.0)], 0.013, 9, &metal);
            self.k.turned(v3(w + 0.05, foot + 0.03, 0.0), &[(0.013, 0.0), (0.02, 0.01), (0.022, 0.03), (0.01, 0.038), (0.0, 0.04)], 12, [1.0; 2], &self.c.dark.clone());
            return;
        }
        let m = plain([0.78, 0.78, 0.765], 0.4);
        // pressed channels down the face, between plain margins
        let n = ((self.w - 0.05) / 0.05).round() as usize;
        let mut us = vec![-w];
        for i in 0..n {
            let (a, p) = (-w + 0.025, (self.w - 0.05) / n as f32);
            us.extend([0.12, 0.3, 0.7, 0.88].map(|k| a + p * (i as f32 + k)));
        }
        us.push(w);
        let depth = |u: f32| { let t = ((u + w - 0.025) / ((self.w - 0.05) / n as f32)).rem_euclid(1.0); if u <= -w + 0.026 || u >= w - 0.026 { 0.0 } else { -0.007 * ((0.5 - (t - 0.5).abs() - 0.12) / 0.18).clamp(0.0, 1.0) } };
        let line = [0.0f32, 0.02, 0.05, h - 0.05, h - 0.02, h];
        let face = |u: f32, y: f32| v3(u, y, d - 0.004 + depth(u) * ((y.min(h - y) - 0.02) / 0.025).clamp(0.0, 1.0) - 0.006 * (1.0 - (y.min(h - y) / 0.02).min(1.0)));
        self.k.sheet(&us, &line, false, &m, 1.0, face, |u, y| [u, y]);
        self.k.bx([-w, 0.0, -d + 0.03], [w, h - 0.002, d - 0.016], &m);
        // side covers and the slotted top
        for s in [-1.0f32, 1.0] {
            self.k.eased(v3(s * (w + 0.004), h * 0.5, 0.012), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.005, h * 0.5 + 0.003, d - 0.018), 0.003, &m);
        }
        let slots = (self.w / 0.03) as usize;
        self.k.bx([-w, h - 0.002, -d + 0.03], [w, h + 0.002, d - 0.012], &m);
        for i in 0..slots {
            let x = -w + 0.02 + (self.w - 0.04) * i as f32 / (slots - 1) as f32;
            self.k.quad_uv([v3(x - 0.004, h + 0.0024, -d + 0.045), v3(x + 0.004, h + 0.0024, -d + 0.045), v3(x + 0.004, h + 0.0024, d - 0.024), v3(x - 0.004, h + 0.0024, d - 0.024)], [[0.0; 2]; 4], Vec3::Y, &plain([0.16, 0.16, 0.16], 0.9), [1.0; 4]);
        }
        for (s, y) in [(-1.0f32, 0.05f32), (1.0, 0.05)] {
            self.k.tube(&[v3(s * w, y, 0.0), v3(s * (w + 0.045), y, 0.0), v3(s * (w + 0.045), -0.12, 0.0)], 0.0075, 8, &m);
        }
        self.k.turned_between(v3(w + 0.045, 0.05, 0.0), v3(w + 0.045, 0.14, 0.0), &[(0.012, 0.0), (0.013, 0.2), (0.021, 0.3), (0.022, 0.88), (0.018, 1.0), (0.0, 1.0)], 14, &plain([0.82, 0.82, 0.8], 0.4));
    }

    /// What gathers on a window sill: a plant or two, a photograph, a jar, some books.
    fn sill_things(&mut self) {
        let w = self.w * 0.5 - 0.06;
        let mut x = -w;
        for _ in 0..self.r.int(1, 3) {
            x += self.r.range([0.02, 0.3]) * self.w;
            if x > w {
                break;
            }
            let at = v3(x, 0.0, 0.0);
            match self.r.int(0, 5) {
                0 | 1 => self.little_plant(at),
                2 => self.photo(at, 0.1, 0.1, 0.14),
                3 => {
                    let m = plain(self.any(&super::clutter::GLAZE), 0.35);
                    self.pot(at, 0.042, 0.13, &m);
                }
                4 => self.vase(at, 0.15),
                _ => self.candle(at),
            }
            x += 0.14;
        }
    }

    fn rug(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let (a, b, c) = (self.c.cloth, self.c.cloth2, self.c.linen);
        // bound edges, then nested borders; a medallion, stripes or a plain field with a rib
        self.k.eased(v3(0.0, 0.004, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w, 0.004, d), 0.0035, &a);
        let mut y = 0.0084;
        let lay = |k: &mut Kb, y: &mut f32, x: f32, z: f32, hx: f32, hz: f32, m: &Mat| {
            let l = *y;
            k.quad_uv([v3(x - hx, l, z - hz), v3(x + hx, l, z - hz), v3(x + hx, l, z + hz), v3(x - hx, l, z + hz)], [[x - hx, z - hz], [x + hx, z - hz], [x + hx, z + hz], [x - hx, z + hz]], Vec3::Y, m, [1.0; 4]);
            *y += 0.0005;
        };
        let style = self.r.int(0, 2);
        if self.e < 5 || style == 0 {
            for (ins, m) in [(0.07, b), (0.1, a), (0.17, c), (0.18, b), (0.2, a)] {
                lay(&mut self.k, &mut y, 0.0, 0.0, (w - ins).max(0.05), (d - ins).max(0.05), &m);
            }
            for (i, z) in [-1.0f32, 1.0].into_iter().enumerate() {
                for j in 0..((w - 0.3) / 0.11) as usize {
                    let x = -w + 0.2 + 0.11 * (j as f32 + 0.5 * i as f32 + 0.5);
                    lay(&mut self.k, &mut y, x, z * (d - 0.135), 0.018, 0.018, &[b, c][j % 2]);
                    y -= 0.0005;
                }
            }
            for (k, m) in [(0.8f32, b), (0.72, c), (0.68, a), (0.4, b), (0.34, a), (0.14, c)] {
                let (hx, hz) = ((w - 0.28) * k, (d - 0.26) * k);
                y += 0.0005;
                // a stepped lozenge
                let n = 6;
                for i in 0..n {
                    let (z0, z1) = (hz * i as f32 / n as f32, hz * (i + 1) as f32 / n as f32);
                    let x = hx * (1.0 - i as f32 / n as f32);
                    for s in [-1.0f32, 1.0] {
                        let (p, q) = (z0.min(z1) * s, z0.max(z1) * s);
                        self.k.quad_uv([v3(-x, y, p), v3(x, y, p), v3(x, y, q), v3(-x, y, q)], [[-x, p], [x, p], [x, q], [-x, q]], Vec3::Y, &m, [1.0; 4]);
                    }
                }
            }
        } else if style == 1 {
            let n = 11;
            for i in 0..n {
                let x = -w + 0.06 + (self.w - 0.12) * (i as f32 + 0.5) / n as f32;
                let hx = [0.02f32, 0.055, 0.012, 0.03][(i * 3 + 1) % 4];
                lay(&mut self.k, &mut y, x, 0.0, hx, d - 0.03, &[b, c][i % 2]);
                y -= 0.0005;
            }
        } else {
            lay(&mut self.k, &mut y, 0.0, 0.0, w - 0.05, d - 0.05, &c);
            lay(&mut self.k, &mut y, 0.0, 0.0, w - 0.06, d - 0.06, &Mat { col: a.col * 1.06, ..a });
        }
        let n = (self.d / 0.045) as usize;
        for s in [-1.0f32, 1.0] {
            for i in 0..n {
                let z = -d + self.d * (i as f32 + 0.5) / n as f32;
                let (l, k) = (self.r.range([0.04, 0.055]), self.r.range([-0.008, 0.008]));
                let q = [v3(s * w, 0.005, z - 0.011), v3(s * w, 0.005, z + 0.011), v3(s * (w + l), 0.0015, z + 0.016 + k), v3(s * (w + l), 0.0015, z - 0.013 + k)];
                self.k.quad_uv(q, q.map(|p| [p.x, p.z]), Vec3::Y, &c, [0.8, 0.8, 1.0, 1.0]);
            }
        }
    }

    /// One framed picture with its lower left corner at (x0, y0).
    fn framed(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        let old = self.e < 5;
        let gilt = bright([0.62, 0.49, 0.29], 0.42);
        let fr = if old { [gilt, self.c.dark][self.r.int(0, 1) as usize] } else { [self.c.iron, self.c.pale, plain([0.82, 0.82, 0.8], 0.5), self.c.wood][self.r.int(0, 3) as usize] };
        let t = if old { 0.05 } else { 0.016 };
        let small = (x1 - x0).min(y1 - y0);
        let m = if old { 0.0 } else { small * self.r.range([0.1, 0.2]) };
        let board = plain([0.87, 0.86, 0.82], 0.95);
        if old {
            self.k.moulded(x0, x1, y0, y1, -0.02, &[(0.0, 0.0), (0.0, 0.028), (0.006, 0.036), (0.014, 0.038), (0.024, 0.026), (t - 0.01, 0.018), (t - 0.004, 0.021), (t, 0.012)], &fr, &board);
        } else {
            self.k.moulded(x0, x1, y0, y1, -0.02, &[(0.0, 0.0), (0.0, 0.028), (0.0015, 0.03), (t - 0.0015, 0.03), (t, 0.028), (t, 0.012)], &fr, &board);
        }
        let (x0, x1, y0, y1) = (x0 + t + m, x1 - t - m, y0 + t + m, y1 - t - m);
        let (w, h, z) = (x1 - x0, y1 - y0, -0.0078);
        let rough = if old { 0.45 } else { 0.8 };
        let seed = self.wob();
        // a strip of paint up to a wandering line, coat upon coat
        let coat = |k: &mut Kb, i: usize, c: [f32; 3], line: &dyn Fn(f32) -> f32| {
            let us: Vec<f32> = (0..=14).map(|i| i as f32 / 14.0).collect();
            k.sheet(&us, &[0.0, 1.0], false, &plain(c, rough), 1.0, |u, v| v3(x0 + w * u, y0 + h * v * line(u).clamp(0.02, 1.0), z + 0.0004 * i as f32), |u, v| [u * w, v * h]);
        };
        let wave = |u: f32, f: f32, s: f32| super::shapes::ripple(u * f, s, seed + s);
        match self.r.int(0, 4) {
            // a landscape: sky, far hills, a wood, the near field
            0 | 1 => {
                let set = [[[0.72, 0.74, 0.72], [0.78, 0.71, 0.6], [0.5, 0.56, 0.58], [0.31, 0.36, 0.28], [0.52, 0.48, 0.33], [0.4, 0.35, 0.24]], [[0.62, 0.68, 0.72], [0.74, 0.76, 0.74], [0.4, 0.48, 0.53], [0.27, 0.35, 0.37], [0.44, 0.5, 0.5], [0.62, 0.6, 0.5]]][self.r.int(0, 1) as usize];
                coat(&mut self.k, 0, set[0], &|_| 1.0);
                coat(&mut self.k, 1, set[1], &|u| 0.72 + 0.05 * wave(u, 5.0, 1.0));
                coat(&mut self.k, 2, set[2], &|u| 0.52 + 0.09 * wave(u, 6.0, 2.0));
                coat(&mut self.k, 3, set[3], &|u| 0.4 + 0.05 * wave(u, 17.0, 3.0) + 0.05 * wave(u, 4.0, 4.0));
                coat(&mut self.k, 4, set[4], &|u| 0.3 + 0.05 * wave(u, 4.0, 5.0));
                coat(&mut self.k, 5, set[5], &|u| 0.12 + 0.06 * wave(u, 6.0, 6.0));
            }
            // a print: a few rounded shapes in three inks
            2 if !old => {
                coat(&mut self.k, 0, [0.83, 0.79, 0.71], &|_| 1.0);
                let s = w.min(h);
                for (i, c) in [[0.66, 0.42, 0.31], [0.27, 0.33, 0.36], [0.73, 0.6, 0.4], [0.45, 0.5, 0.42]].into_iter().enumerate() {
                    let (cx, cy) = (x0 + w * self.r.range([0.3, 0.7]), y0 + h * self.r.range([0.25, 0.75]));
                    let (rx, ry) = (s * self.r.range([0.13, 0.24]), s * self.r.range([0.13, 0.24]));
                    let vs: Vec<f32> = (0..=14).map(|i| i as f32 / 14.0 * TAU).collect();
                    self.k.sheet(&[0.0, 1.0], &vs, false, &plain(c, rough), 1.0, |u, v| v3((cx + u * rx * v.cos()).clamp(x0, x1), (cy + u * ry * v.sin() * (1.0 + 0.25 * v.cos())).clamp(y0, y1), z + 0.0004 * (i + 1) as f32), |u, v| [u, v]);
                }
            }
            // a photograph: a dark shore and a bright sea
            3 if !old => {
                coat(&mut self.k, 0, [0.76, 0.76, 0.75], &|_| 1.0);
                coat(&mut self.k, 1, [0.58, 0.58, 0.58], &|u| 0.62 + 0.03 * wave(u, 5.0, 1.0));
                coat(&mut self.k, 2, [0.4, 0.4, 0.4], &|_| 0.45);
                coat(&mut self.k, 3, [0.17, 0.17, 0.17], &|u| 0.1 + 0.3 * (u - 0.35).max(0.0) + 0.05 * wave(u, 13.0, 2.0));
            }
            // a sitter: dark ground, shoulders, collar and head
            _ => {
                coat(&mut self.k, 0, if old { [0.23, 0.18, 0.13] } else { [0.6, 0.6, 0.57] }, &|_| 1.0);
                let (cx, s) = (x0 + w * 0.5, h * 0.5);
                let coat2 = self.c.cloth;
                coat(&mut self.k, 1, [0.13, 0.12, 0.12], &|u| (0.4 - 1.5 * ((u - 0.5).abs() * w / h - 0.08).max(0.0).powi(2) - 0.25 * (u - 0.5).abs() * w / h).max(0.02));
                let _ = coat2;
                for (dx, y, rx, ry, c) in [(0.0f32, 0.78f32, 0.14f32, 0.16f32, [0.72, 0.69, 0.62]), (0.0, 0.93, 0.1, 0.16, [0.58, 0.43, 0.34]), (0.01, 1.22, 0.215, 0.27, [0.21, 0.15, 0.11]), (0.0, 1.15, 0.175, 0.235, [0.66, 0.51, 0.41])] {
                    let vs: Vec<f32> = (0..=14).map(|i| i as f32 / 14.0 * TAU).collect();
                    let k = z + 0.0008 + (y + dx).fract() * 0.0003 + if rx < 0.18 && ry > 0.2 { 0.0012 } else if ry > 0.2 { 0.0008 } else { 0.0004 };
                    self.k.sheet(&[0.0, 1.0], &vs, false, &plain(c, rough), 1.0, |u, v| v3(cx + dx * s + u * rx * s * v.cos(), y0 + y * s + u * ry * s * v.sin(), k), |u, v| [u, v]);
                }
            }
        }
    }

    fn picture(&mut self) {
        let (w, h) = (self.w * 0.5, self.h);
        // one across, two of a size, a big one with two small, or an upright
        match if self.w < 0.55 { 0 } else { self.r.int(0, 4) } {
            0 | 1 => self.framed(-w, 0.0, w, h),
            2 => {
                self.framed(-w, 0.03, -0.025, h - 0.03);
                self.framed(0.025, 0.03, w, h - 0.03);
            }
            3 => {
                let x = w * 0.25;
                self.framed(-w, 0.0, x - 0.02, h);
                self.framed(x + 0.02, h * 0.53, w, h - 0.01);
                self.framed(x + 0.02, 0.03, w - 0.03, h * 0.47);
            }
            _ => self.framed(-h * 0.42, -0.05, h * 0.42, h + 0.08),
        }
    }

    fn mirror(&mut self) {
        let (w, h) = (self.w * 0.5, self.h);
        let glass = bright([0.66, 0.71, 0.74], 0.06);
        if self.e < 5 {
            let gilt = bright([0.62, 0.49, 0.29], 0.42);
            self.k.moulded(-w, w, 0.0, h, -0.015, &[(0.0, 0.0), (0.0, 0.024), (0.006, 0.032), (0.016, 0.034), (0.026, 0.022), (0.04, 0.016), (0.044, 0.018), (0.05, 0.01), (0.068, 0.013)], &gilt, &glass);
        } else {
            let fr = [self.c.metal, self.c.pale, self.c.iron][self.tone(3)];
            self.k.moulded(-w, w, 0.0, h, -0.015, &[(0.0, 0.0), (0.0, 0.022), (0.0015, 0.024), (0.011, 0.024), (0.0125, 0.022), (0.0125, 0.014), (0.03, 0.016)], &fr, &glass);
        }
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
            self.k.lath(v3(0.0, h, -0.01), v3(s * (w + 0.04), h * 0.76, -0.01), Vec3::Z, 0.025, d * 1.7, &wd);
        }
        self.k.turned(v3(0.0, 0.03, -0.02), &[(0.06, 0.0), (0.05, 0.12), (0.07, 0.2), (0.025, 0.24), (0.04, 0.29), (0.0, 0.35)], 9, [1.0, 0.7], &gold);
        self.k.post(v3(w * 0.6, 0.03, d * 0.3), 0.012, 0.0, 0.08, 6, &linen, true);
    }

    fn switch(&mut self) {
        let (w, h, china) = (self.w * 0.5, self.h, self.c.china);
        if self.e < 5 {
            // brass dome and dolly
            let brass = bright([0.6, 0.48, 0.3], 0.38);
            self.k.turned_z(v3(0.0, h * 0.5, -0.01), &[(w, 0.0), (w * 0.98, 0.006), (w * 0.7, 0.022), (w * 0.25, 0.028), (0.0, 0.028)], 18, &brass);
            self.k.tube(&[v3(0.0, h * 0.5, 0.014), v3(0.0, h * 0.5 + 0.012, 0.034)], 0.0045, 8, &brass);
            return;
        }
        self.k.moulded(-w, w, 0.0, h, -0.01, &[(0.0, 0.0), (0.0, 0.006), (0.003, 0.0085), (w * 0.55, 0.0085), (w * 0.57, 0.007)], &china, &china);
        // the rocker, pressed one way
        let q = Quat::from_rotation_x(0.09);
        self.k.eased(v3(0.0, h * 0.5, 0.0005), [Vec3::X, q * Vec3::Y, q * Vec3::Z], v3(w * 0.42, h * 0.3, 0.0025), 0.0012, &china);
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
            "bulb_pendant" => {
                // on its flex from a rose: an opal globe, or a bare lamp under an enamelled shade
                self.k.turned(Vec3::ZERO, &[(0.02, h - 0.03), (0.046, h - 0.022), (0.05, h - 0.004), (0.05, h)], 18, [1.0; 2], &iron);
                self.k.tube(&[v3(0.0, h * 0.72, 0.0), v3(0.0, h - 0.02, 0.0)], 0.0035, 6, &iron);
                if self.e < 5 || self.tone(2) == 0 {
                    let green = plain([0.045, 0.06, 0.052], 0.35);
                    self.k.turned(Vec3::ZERO, &[(w, h * 0.16), (w * 1.005, h * 0.175), (w * 0.8, h * 0.34), (w * 0.42, h * 0.52), (w * 0.2, h * 0.6), (w * 0.17, h * 0.72), (0.0, h * 0.75)], 28, [1.0; 2], &green);
                    self.k.turned(Vec3::ZERO, &[(w * 0.15, h * 0.56), (w * 0.4, h * 0.5), (w * 0.78, h * 0.32), (w * 0.985, h * 0.165)], 28, [1.0; 2], &plain([0.3, 0.28, 0.24], 0.5));
                    self.k.turned(Vec3::ZERO, &[(0.0, h * 0.12), (0.016, h * 0.13), (0.03, h * 0.19), (0.032, h * 0.25), (0.024, h * 0.33), (0.014, h * 0.4), (0.013, h * 0.48)], 14, [1.0; 2], &glow);
                } else {
                    let r = h * 0.33;
                    let globe: Vec<(f32, f32)> = (0..=11).map(|i| { let a = -FRAC_PI_2 + (FRAC_PI_2 + 1.12) * i as f32 / 11.0; (r * a.cos().max(0.0), r + r * a.sin()) }).collect();
                    self.k.turned(Vec3::ZERO, &globe, 28, [1.0; 2], &glow);
                    let y = r + r * 1.12f32.sin();
                    self.k.turned(Vec3::ZERO, &[(r * 0.46, y - 0.008), (r * 0.46, y + 0.012), (r * 0.3, y + 0.02), (0.012, y + 0.03), (0.01, y + 0.06), (0.0, y + 0.062)], 20, [1.0; 2], &iron);
                }
            }
            // a drum of opal glass on the ceiling
            "led_ceiling" => {
                let r = w.min(0.22);
                self.k.turned(Vec3::ZERO, &[(0.0, -0.004), (r * 0.5, 0.0), (r * 0.85, h * 0.12), (r * 0.96, h * 0.3), (r, h * 0.5), (r, h * 0.74)], 32, [1.0; 2], &glow);
                self.k.turned(Vec3::ZERO, &[(r * 0.99, h * 0.66), (r * 1.035, h * 0.68), (r * 1.045, h * 0.74), (r * 1.045, h)], 32, [1.0; 2], &iron);
            }
            // a black rail with lamp heads turned to the walls
            "track_spots" => {
                self.k.bx([-w, h - 0.03, -0.018], [w, h, 0.018], &iron);
                for (i, x) in [-0.8f32, -0.28, 0.28, 0.8].into_iter().enumerate() {
                    let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                    let turn = self.r.range([-0.03, 0.03]);
                    let (a, b) = (v3(x * w, h * 0.55, side * 0.01), v3(x * w + turn, h * 0.12, side * 0.075));
                    self.k.eased(v3(x * w, h - 0.037, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(0.045, 0.009, 0.015), 0.004, &iron);
                    self.k.tube(&[v3(x * w, h - 0.04, 0.0), a], 0.006, 8, &iron);
                    let back = a + (a - b) * 0.25;
                    self.k.turned_between(back, b, &[(0.0, 0.0), (0.024, 0.0), (0.031, 0.08), (0.033, 0.3), (0.036, 1.0), (0.032, 1.0), (0.027, 0.86)], 18, &iron);
                    self.k.turned_between(back, b, &[(0.029, 0.9), (0.0, 0.9)], 16, &glow);
                }
            }
            // a sheet metal shade on a chain, the glow inside it; since LEDs a flat ribbed drum
            "high_bay" => {
                let white = plain([0.3, 0.3, 0.29], 0.4);
                if self.e < 5 {
                    // an enamelled dome over a bulb
                    let green = plain([0.045, 0.06, 0.052], 0.35);
                    self.k.turned(Vec3::ZERO, &[(w, 0.0), (w * 1.01, 0.01), (w * 0.9, 0.08), (w * 0.55, 0.17), (w * 0.24, 0.21), (w * 0.22, 0.29), (0.0, 0.3)], 28, [1.0; 2], &green);
                    self.k.turned(Vec3::ZERO, &[(w * 0.2, 0.19), (w * 0.53, 0.16), (w * 0.88, 0.075), (w * 0.985, 0.005)], 28, [1.0; 2], &white);
                    self.k.turned(Vec3::ZERO, &[(0.0, 0.02), (0.03, 0.03), (0.05, 0.07), (0.045, 0.11), (0.022, 0.17), (0.02, 0.2)], 16, [1.0; 2], &glow);
                    self.k.tube(&[v3(0.0, 0.28, 0.0), v3(0.0, h, 0.0)], 0.009, 7, &iron);
                    return;
                }
                self.k.turned(Vec3::ZERO, &[(0.0, 0.02), (w * 0.9, 0.02)], 28, [1.0; 2], &glow);
                self.k.turned(Vec3::ZERO, &[(w * 0.9, 0.024), (w * 0.95, 0.0), (w, 0.004), (w, 0.03), (w * 0.86, 0.05), (w * 0.62, 0.06), (w * 0.6, 0.13), (w * 0.3, 0.14), (w * 0.28, 0.19), (0.0, 0.19)], 28, [1.0; 2], &white);
                for i in 0..20 {
                    let a = i as f32 * TAU / 20.0;
                    let t = v3(a.cos(), 0.0, a.sin());
                    self.k.block(t * (w * 0.74) + Vec3::Y * 0.085, [t, Vec3::Y, t.cross(Vec3::Y)], v3(w * 0.13, 0.036, 0.0025), &white);
                }
                self.k.tube(&[v3(0.0, 0.18, 0.0), v3(0.0, h, 0.0)], 0.005, 6, &iron);
                self.k.tube(&[v3(0.05, 0.17, 0.0), v3(0.035, (h * 0.5).max(0.3), 0.01), v3(0.02, h, 0.0)], 0.004, 6, &iron);
            }
            // a sealed strip light with end caps
            "batten" => {
                let white = plain([0.36, 0.36, 0.35], 0.45);
                self.k.soft([-w + 0.03, 0.0, -d * 0.72], [w - 0.03, h * 0.62, d * 0.72], 0.02, &glow);
                self.k.bx([-w + 0.02, h * 0.55, -d], [w - 0.02, h, d], &white);
                for s in [-1.0, 1.0] {
                    self.k.soft([s * w - s * 0.045, 0.0, -d * 0.86], [s * w, h, d * 0.86], 0.01, &white);
                }
            }
            "downlight" => {
                self.k.spun(Vec3::ZERO, &[(w * 0.72, h * 0.3), (w * 0.86, 0.004), (w * 0.93, 0.0), (w, h * 0.12), (w, h)], 20, [1.0; 2], &plain([0.34, 0.34, 0.335], 0.5));
                self.k.spun(Vec3::ZERO, &[(0.0, h * 0.3), (w * 0.72, h * 0.3)], 20, [1.0; 2], &glow);
            }
            // a fabric drum close under the ceiling
            "shade_light" => {
                let cloth = lampshade([0.93, 0.83, 0.68]);
                self.k.turned(Vec3::ZERO, &[(0.02, h - 0.03), (0.055, h - 0.02), (0.06, h - 0.003), (0.06, h)], 18, [1.0; 2], &metal);
                self.k.tube(&[v3(0.0, h * 0.6, 0.0), v3(0.0, h - 0.02, 0.0)], 0.007, 8, &metal);
                self.k.turned(Vec3::ZERO, &[(0.0, 0.014), (w * 0.955, 0.014)], 28, [1.0; 2], &glow);
                self.k.turned(Vec3::ZERO, &[(w * 0.955, 0.014), (w * 0.965, 0.0), (w, 0.0), (w * 0.975, h * 0.75), (w * 0.955, h * 0.752), (w * 0.955, h * 0.7), (0.0, h * 0.68)], 32, [1.0; 2], &cloth);
                for y in [0.0, h * 0.72] {
                    let r = w * (1.0 - 0.025 * y / (h * 0.75)) + 0.0008;
                    self.k.turned(Vec3::ZERO, &[(r, y), (r + 0.001, y + 0.002), (r + 0.001, y + 0.009), (r, y + 0.011)], 32, [1.0; 2], &Mat { col: cloth.col * 0.62, ..cloth });
                }
                for i in 0..3 {
                    let a = i as f32 * TAU / 3.0;
                    self.k.cord(&[v3(0.0, h * 0.74, 0.0), v3(a.cos() * w * 0.96, h * 0.74, a.sin() * w * 0.96)], 0.002, &metal);
                }
            }
            "led_panel" | "ambient_strip" => {
                // a slim frame round the sheet of light, which sits a little above it
                let fr = plain([0.3, 0.3, 0.3], 0.45);
                let t = (w.min(d) * 0.12).min(0.014);
                let k = self.apart(|f| f.k.moulded(-w, w, -d, d, 0.0, &[(0.0, -h), (0.0, 0.0), (t, 0.0), (t, -h * 0.2)], &fr, &glow));
                self.k.place_q(&k, Vec3::ZERO, Quat::from_rotation_x(FRAC_PI_2));
            }
            "torch_bracket" => {
                self.k.tube(&[v3(0.0, h * 0.25, -d), v3(0.0, h * 0.35, d * 0.4)], 0.012, 5, &iron);
                self.k.turned(v3(0.0, 0.0, d * 0.4), &[(0.0, -0.02), (0.014, -0.012), (0.017, h * 0.2), (0.026, h * 0.48), (0.034, h * 0.5), (0.041, h * 0.63), (0.03, h * 0.65), (0.0, h * 0.64)], 12, [1.0; 2], &plain([0.12, 0.08, 0.05], 1.0));
                self.fire(v3(0.0, h * 0.58, d * 0.4), 0.15, 0.3);
            }
            "gas_lamp" => {
                // a wall plate, a swan-necked arm with its tap, a glass bell open at the top, the mantle in it
                self.k.turned_z(v3(0.0, h * 0.36, -d), &[(0.038, 0.0), (0.036, 0.006), (0.022, 0.01), (0.014, 0.022), (0.0, 0.024)], 18, &metal);
                self.k.tube(&[v3(0.0, h * 0.36, -d), v3(0.0, h * 0.33, -d * 0.45), v3(0.0, h * 0.18, -d * 0.1), v3(0.0, h * 0.2, d * 0.15), v3(0.0, h * 0.34, d * 0.2)], 0.007, 9, &metal);
                self.k.tube(&[v3(-0.022, h * 0.3, d * 0.2), v3(0.022, h * 0.3, d * 0.2)], 0.0035, 6, &metal);
                let c = v3(0.0, h * 0.34, d * 0.2);
                self.k.turned(c, &[(0.01, -0.01), (0.026, 0.0), (0.034, 0.006), (0.034, 0.016), (0.026, 0.02)], 16, [1.0; 2], &metal);
                self.k.turned(c, &[(0.03, 0.012), (0.05, 0.035), (0.066, 0.075), (0.068, 0.105), (0.058, 0.15), (0.05, 0.175), (0.056, 0.2), (0.054, 0.2), (0.047, 0.175)], 22, [1.0; 2], &glow);
            }
            _ => {
                // a bracket with a bright plate behind the flame: an oil lamp with its chimney, or a candle
                self.k.turned_z(v3(0.0, h * 0.5, -d), &[(0.05, 0.0), (0.05, 0.003), (0.044, 0.007), (0.02, 0.003), (0.0, 0.003)], 20, &metal);
                let c = v3(0.0, h * 0.1, d * 0.4);
                self.k.tube(&[v3(0.0, h * 0.25, -d + 0.004), v3(0.0, h * 0.02, -d * 0.4), c - Vec3::Y * 0.004], 0.006, 9, &metal);
                self.k.turned(c, &[(0.0, -0.006), (0.02, -0.004), (0.036, 0.006), (0.037, 0.014), (0.035, 0.014), (0.03, 0.006), (0.0, 0.004)], 18, [1.0; 2], &metal);
                if kind.contains("oil") {
                    self.k.turned(c, &[(0.024, 0.006), (0.036, 0.018), (0.036, 0.03), (0.02, 0.044), (0.014, 0.05), (0.02, 0.054), (0.02, 0.062)], 16, [1.0; 2], &metal);
                    self.k.turned(c, &[(0.018, 0.06), (0.027, 0.08), (0.026, 0.1), (0.014, 0.13), (0.013, h * 0.86), (0.011, h * 0.86)], 16, [1.0; 2], &glow);
                } else {
                    self.k.turned(c, &[(0.0125, 0.004), (0.0115, h * 0.5), (0.013, h * 0.515), (0.011, h * 0.53), (0.007, h * 0.52), (0.0, h * 0.515)], 14, [1.0; 2], &plain([0.46, 0.42, 0.34], 0.6));
                    self.wick(c + Vec3::Y * h * 0.535, 0.042);
                }
            }
        }
    }
}
