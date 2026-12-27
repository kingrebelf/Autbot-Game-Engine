//! What shops are fitted out with, and the smaller things that make one home differ from the next: a third part of
//! furniture.rs (same frame and conventions). Which trade has which piece is in rules/architect/trades.json, which
//! home has which in rules/architect/rooms.json.

use super::fittings::CORNERS;
use super::furniture::*;
use super::greenery::{box_shade, floor_shade};
use super::kit::*;
use super::shapes::ripple;
use glam::{Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const FRUIT: [([f32; 3], f32); 9] = [
    ([0.58, 0.2, 0.15], 0.038),  // apples
    ([0.47, 0.53, 0.24], 0.038),   // green apples
    ([0.8, 0.46, 0.18], 0.04),    // oranges
    ([0.82, 0.71, 0.3], 0.032),  // lemons
    ([0.66, 0.22, 0.15], 0.033),  // tomatoes
    ([0.62, 0.47, 0.3], 0.036),   // potatoes
    ([0.45, 0.52, 0.32], 0.075),   // cabbages
    ([0.3, 0.12, 0.25], 0.045),   // aubergines
    ([0.85, 0.62, 0.35], 0.045),  // onions
];
const CLOTHES: [[f32; 3]; 10] = [[0.12, 0.14, 0.22], [0.75, 0.73, 0.68], [0.2, 0.2, 0.21], [0.45, 0.13, 0.15], [0.3, 0.38, 0.28], [0.55, 0.44, 0.32], [0.35, 0.45, 0.58], [0.85, 0.84, 0.82], [0.62, 0.4, 0.42], [0.72, 0.58, 0.25]];
const DYED: [[f32; 3]; 7] = [[0.55, 0.16, 0.12], [0.2, 0.27, 0.42], [0.62, 0.5, 0.26], [0.78, 0.72, 0.6], [0.3, 0.38, 0.24], [0.42, 0.28, 0.18], [0.36, 0.25, 0.3]];

/// Crusts, pale to dark.
const CRUST: [[f32; 3]; 4] = [[0.54, 0.4, 0.27], [0.61, 0.47, 0.33], [0.45, 0.32, 0.21], [0.66, 0.54, 0.4]];

/// Shade a build's own colours by `f` of the place: what the oven did.
fn brown(k: &mut Kb, f: impl Fn(Vec3) -> f32) {
    for v in &mut k.m.vertices {
        let by = f(v.pos.into());
        let c = [0, 8, 16].map(|s| ((((v.color >> s) & 255) as f32 * by) as u32).min(255) << s);
        v.color = v.color & 0xff00_0000 | c[0] | c[1] | c[2];
    }
}

impl F {
    /// Build one of this file's pieces; false if there is no such thing.
    pub fn trade_fitting(&mut self, item: &str) -> bool {
        match item {
            "lounge_set" => self.lounge_set(),
            "booth" => self.booth(),
            "bottle_shelf" => self.bottle_shelf(),
            "dartboard" => self.dartboard(),
            "bread_rack" => self.bread_rack(),
            "pastry_case" | "meat_case" | "jewel_case" | "cheese_case" => self.glass_case(item),
            "meat_rail" => self.meat_rail(),
            "produce_stand" => self.produce_stand(),
            "produce_island" => self.produce_island(),
            "folded_table" => self.folded_table(),
            "fish_slab" => self.fish_slab(),
            "jar_shelf" => self.jar_shelf(),
            "book_table" => self.book_table(),
            "clothes_rail" => self.clothes_rail(),
            "folded_shelf" => self.folded_shelf(),
            "mannequin" => self.mannequin(),
            "shoe_shelf" => self.shoe_shelf(),
            "tool_wall" => self.tool_wall(),
            "barber_station" => self.barber_station(),
            "coffee_counter" => self.coffee_counter(),
            "cafe_table" => self.cafe_table(),
            "amphora_rack" => self.amphora_rack(),
            "thermopolium" => self.thermopolium(),
            "flower_stand" => self.flower_stand(),
            "cloth_shelf" => self.cloth_shelf(),
            "pot_shelf" => self.pot_shelf(),
            "device_table" => self.device_table(),
            "drinks_fridge" => self.drinks_fridge(),
            "bread_oven" => self.bread_oven(),
            "potter_wheel" => self.potter_wheel(),
            "teller_counter" => self.teller_counter(),
            "safe" => self.safe(),
            "magazine_rack" => self.magazine_rack(),
            "basket_stack" => self.basket_stack(),
            "floor_lamp" => self.floor_lamp(),
            "side_table" => self.side_table(),
            "longcase_clock" => self.longcase_clock(),
            "toy_box" => self.toy_box(),
            "spinning_wheel" => self.spinning_wheel(),
            "exercise_bike" => self.exercise_bike(),
            "record_player" => self.record_player(),
            "fish_tank" => self.fish_tank(),
            "log_basket" => self.log_basket(),
            "coat_pegs" => self.coat_pegs(),
            "laundry_basket" => self.laundry_basket(),
            "guitar" => self.guitar(),
            "wall_cabinets" => self.wall_cabinets(),
            "wall_shelf" => self.wall_shelf(),
            "wall_clock" => self.wall_clock(),
            "towel_rail" => self.towel_rail(),
            "arms_rack" => self.arms_rack(),
            "herb_bundles" => self.herb_bundles(),
            _ => return false,
        }
        true
    }

    // -------------------------------------------------------------- places to sit and drink

    /// Two sofas across a low table on a rug: the middle of a lobby.
    fn lounge_set(&mut self) {
        let (w, d) = (self.w, self.d);
        let (cloth, cloth2, wood, dark, linen, green) = (self.c.cloth, self.c.cloth2, self.c.wood, self.c.dark, self.c.linen, plain([0.2, 0.36, 0.16], 0.8));
        self.k.bx([-w * 0.5, 0.0, -d * 0.5 + 0.15], [w * 0.5, 0.012, d * 0.5 - 0.15], &cloth2);
        self.k.bx([-w * 0.5 + 0.1, 0.012, -d * 0.5 + 0.25], [w * 0.5 - 0.1, 0.015, d * 0.5 - 0.25], &linen);
        self.k.bx([-w * 0.5 + 0.16, 0.015, -d * 0.5 + 0.31], [w * 0.5 - 0.16, 0.018, d * 0.5 - 0.31], &cloth);
        (self.w, self.d) = (w - 0.5, 0.9);
        for s in [-1.0f32, 1.0] {
            let sofa = self.apart(|f| f.sofa());
            self.k.place(&sofa, v3(0.0, 0.015, s * (d * 0.5 - 0.45)), if s > 0.0 { PI } else { 0.0 });
        }
        (self.w, self.d) = (w, d);
        // the table: a slab on a plinth, a bowl of green and some magazines
        self.k.bx([-0.55, 0.018, -0.28], [0.55, 0.3, 0.28], &dark);
        self.k.bx([-0.65, 0.3, -0.36], [0.65, 0.35, 0.36], &wood);
        self.k.turned(v3(0.0, 0.35, 0.0), &[(0.05, 0.0), (0.12, 0.05), (0.14, 0.12), (0.12, 0.12)], 14, [1.0; 2], &linen);
        for i in 0..14 {
            let a = i as f32 * 2.4;
            let r = 0.05 + 0.007 * i as f32;
            self.ball(v3(a.cos() * r, 0.52 - r * 0.4, a.sin() * r), 0.05, 0.8, &green);
        }
        for (i, c) in [[0.7, 0.3, 0.2], [0.85, 0.83, 0.78], [0.25, 0.4, 0.5]].into_iter().enumerate() {
            let x = 0.3 + 0.03 * i as f32;
            self.k.bx([x, 0.35 + 0.006 * i as f32, -0.12 + 0.02 * i as f32], [x + 0.21, 0.355 + 0.006 * i as f32, 0.17 + 0.02 * i as f32], &plain(c, 0.4));
        }
    }

    /// Two high-backed benches with a table between them.
    fn booth(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (cloth, wood, dark, china, metal) = (self.c.cloth, self.c.wood, self.c.dark, self.c.china, self.c.metal);
        for s in [-1.0f32, 1.0] {
            let x = |a: f32, b: f32| if s < 0.0 { (-w + a, -w + b) } else { (w - b, w - a) };
            let (a, b) = x(0.0, 0.06);
            self.k.bx([a, 0.0, -d], [b, h, d], &wood);
            self.k.bx([a - 0.015, h, -d - 0.01], [b + 0.015, h + 0.03, d + 0.01], &dark);
            let (a, b) = x(0.06, 0.5);
            self.k.bx([a, 0.0, -d], [b, 0.38, d], &wood);
            let n = ((d * 2.0) / 0.42).round().max(2.0) as usize;
            for i in 0..n {
                let (z0, z1) = (-d + d * 2.0 * i as f32 / n as f32 + 0.004, -d + d * 2.0 * (i + 1) as f32 / n as f32 - 0.004);
                self.k.soft([a, 0.38, z0], [b + 0.01, 0.49, z1], 0.04, &cloth);
                let (a, b) = x(0.05, 0.17);
                self.k.soft([a, 0.5, z0], [b, h - 0.06, z1], 0.04, &cloth);
            }
        }
        let t = w - 0.5 + 0.05;
        self.k.bx([-t, 0.72, -d + 0.04], [t, 0.76, d], &wood);
        self.k.bx([-t - 0.005, 0.735, -d + 0.035], [t + 0.005, 0.75, d + 0.005], &dark);
        self.k.bx([-0.05, 0.0, -d + 0.3], [0.05, 0.72, d - 0.3], &dark);
        self.k.bx([-0.25, 0.0, -0.05], [0.25, 0.04, 0.05], &dark);
        // glasses, a menu, salt and pepper by the wall
        for (x, z) in [(-t * 0.5, 0.0), (t * 0.45, d * 0.4)] {
            self.k.turned(v3(x, 0.76, z), &[(0.028, 0.0), (0.036, 0.13), (0.033, 0.13), (0.026, 0.01), (0.0, 0.01)], 12, [1.0; 2], &clear_glass());
        }
        self.k.turned(v3(t * 0.1, 0.76, -d * 0.2), &[(0.04, 0.0), (0.11, 0.015), (0.105, 0.02), (0.0, 0.01)], 16, [1.0; 2], &china);
        for x in [-0.03f32, 0.03] {
            self.k.post(v3(x, 0.0, -d + 0.14), 0.018, 0.76, 0.84, 8, &metal, true);
        }
    }

    /// Bottles on lit shelves with a mirror behind, for the wall at the back of a bar.
    fn bottle_shelf(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let wood = self.c.dark;
        self.k.bx([-w, 0.0, -d], [w, h, -d + 0.02], &wood);
        self.k.bx([-w + 0.06, 0.06, -d + 0.02], [w - 0.06, h - 0.1, -d + 0.024], &bright([0.62, 0.66, 0.68], 0.06));
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * w - 0.03, -0.02, -d], [s * w + 0.03, h, d], &wood);
        }
        self.k.bx([-w - 0.06, h, -d], [w + 0.06, h + 0.05, d + 0.03], &wood);
        let glass = [[0.1, 0.2, 0.1], [0.4, 0.2, 0.06], [0.75, 0.78, 0.76], [0.55, 0.3, 0.08], [0.12, 0.28, 0.34], [0.3, 0.05, 0.06]];
        for i in 0..3 {
            let y = h * i as f32 / 3.0;
            self.k.bx([-w, y - 0.025, -d], [w, y, d], &wood);
            let mut x = -w + 0.1;
            while x < w - 0.08 {
                let c = self.pick(&glass);
                let (r, t) = (self.r.range([0.032, 0.045]), self.r.range([0.17, 0.24]).min(h / 3.0 - 0.09));
                let z = self.r.range([-0.02, 0.03]);
                self.k.spun(v3(x, y, z), &[(r, 0.0), (r, t * 0.66), (0.013, t * 0.84), (0.013, t), (0.0, t)], 9, [1.0; 2], &bright(c, 0.12));
                self.k.spun(v3(x, y + t * 0.2, z), &[(r + 0.001, 0.0), (r + 0.001, t * 0.3)], 9, [1.0; 2], &plain([0.86, 0.8, 0.66], 0.8));
                x += r * 2.0 + self.r.range([0.012, 0.05]);
            }
        }
    }

    fn dartboard(&mut self) {
        let (r, c) = (self.w * 0.5, self.h * 0.5);
        let black = plain([0.05, 0.05, 0.05], 0.8);
        let z = -self.d * 0.5;
        self.k.tube(&[v3(0.0, c, z), v3(0.0, c, z + 0.035)], r, 40, &black);
        // twenty beds in cream and black, the rings red and green
        for i in 0..20 {
            let (a0, a1) = (TAU * (i as f32 - 0.5) / 20.0, TAU * (i as f32 + 0.5) / 20.0);
            let odd = i % 2 == 0;
            for (r0, r1, m) in [(0.1, 0.42, false), (0.42, 0.47, true), (0.47, 0.7, false), (0.7, 0.75, true)] {
                let col = match (m, odd) {
                    (false, true) => [0.82, 0.74, 0.56],
                    (false, false) => [0.06, 0.06, 0.06],
                    (true, true) => [0.12, 0.38, 0.18],
                    (true, false) => [0.6, 0.08, 0.07],
                };
                let p = |a: f32, k: f32| v3(a.sin() * r * k, c + a.cos() * r * k, z + 0.037);
                self.k.quad_uv([p(a0, r0), p(a1, r0), p(a1, r1), p(a0, r1)], [[0.0; 2]; 4], Vec3::Z, &plain(col, 0.8), [1.0; 4]);
            }
        }
        self.k.tube(&[v3(0.0, c, z + 0.036), v3(0.0, c, z + 0.0385)], r * 0.09, 14, &plain([0.6, 0.08, 0.07], 0.8));
    }

    // -------------------------------------------------------------- shared parts

    /// An open shelving unit: `n` boards from `foot` up, a back if `back`. Returns the tops of the boards.
    fn unit(&mut self, n: usize, foot: f32, back: bool, m: &Mat) -> Vec<f32> {
        let (w, d, h, t) = (self.w * 0.5, self.d * 0.5, self.h, 0.028);
        box_shade(&mut self.k, Vec3::ZERO, w, d, 0.7);
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * w, 0.0, -d], [s * (w - t), h, d], m);
        }
        if back {
            self.k.bx([-w + t, foot - t, -d], [w - t, h, -d + 0.012], m);
        }
        (0..n)
            .map(|i| {
                let y = foot + (h - foot) * i as f32 / n as f32;
                self.k.bx([-w + t, y - t, -d + 0.01], [w - t, y, d], m);
                y
            })
            .collect()
    }

    fn ball(&mut self, c: Vec3, r: f32, squash: f32, m: &Mat) {
        let s = r * squash;
        self.k.spun(c, &[(r * 0.8, -s * 0.6), (r, 0.0), (r * 0.72, s * 0.7), (0.0, s)], 7, [1.0; 2], m);
    }

    fn pick(&mut self, v: &[[f32; 3]]) -> [f32; 3] {
        v[self.r.int(0, v.len() as i64 - 1) as usize]
    }

    /// The frame wood of old joinery, or the painted steel and pale board of now.
    fn frame(&self) -> Mat {
        if self.e >= 5 && self.tier < 3 { plain([0.2, 0.21, 0.22], 0.5) } else { self.c.wood }
    }

    /// A long loaf lying along `yaw`.
    fn loaf(&mut self, at: Vec3, len: f32, r: f32, yaw: f32) {
        let crust = self.pick(&CRUST);
        let cuts = (len / 0.075).round().clamp(2.0, 5.0) as usize;
        self.baked(at, len, r, yaw, cuts, 0.0, crust);
    }

    /// Something long out of the oven: slashed `cuts` times across its top, `bend` curls it into a crescent. No two are
    /// quite the same size, shape or brown.
    #[allow(clippy::too_many_arguments)]
    fn baked(&mut self, at: Vec3, len: f32, r: f32, yaw: f32, cuts: usize, bend: f32, crust: [f32; 3]) {
        let (len, r, seed) = (len * self.r.range([0.9, 1.04]), r * self.r.range([0.88, 1.08]), self.r.range([0.0, 50.0]));
        let done = self.r.range([0.8, 1.15]);
        let n = cuts * 2 + 2;
        // thick between the cuts, drawn in at them
        let prof: Vec<(f32, f32)> = (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                let round = (1.0 - (2.0 * t - 1.0).abs().powf(if bend > 0.0 { 1.5 } else { 3.0 })).max(0.0).sqrt();
                (r * round * if i % 2 == 0 { 0.93 } else { 1.03 }, (t - 0.5) * len)
            })
            .collect();
        let mut up = Kb::default();
        up.spun(Vec3::ZERO, &prof, 10, [1.0; 2], &plain(crust, 0.72));
        let mut k = Kb::default();
        k.place_q(&up, Vec3::ZERO, glam::Quat::from_rotation_z(-FRAC_PI_2));
        let foot = r * 0.42;
        let ring = len / n as f32;
        brown(&mut k, |p| {
            let high = ((p.y + foot) / (r + foot)).clamp(0.0, 1.0);
            let cut = ((p.x / len + 0.5) * n as f32).round() as i32 % 2 == 0 && p.x.abs() < len * 0.5 - ring * 0.6;
            let spots = 1.0 + 0.16 * ripple(p.x * 70.0, p.z * 90.0, seed);
            // the pale underside and flanks, the dark top, the lighter crumb in the cuts
            (1.35 - 0.5 * high * done) * spots * if cut && high > 0.6 { 1.45 } else { 1.0 }
        });
        k.warp(0, |p| v3(p.x + p.z * 0.35 * (1.0 - (p.x / len * 2.0).powi(2)), p.y.max(-foot) + foot, p.z + bend * (p.x / len * 2.0).powi(2) * r));
        self.k.place(&k, at, yaw);
    }

    /// A round loaf or roll, floured or not.
    fn bun(&mut self, at: Vec3, r: f32, h: f32, floured: bool) {
        let (r, seed, done) = (r * self.r.range([0.88, 1.08]), self.r.range([0.0, 50.0]), self.r.range([0.8, 1.15]));
        let crust = self.pick(&CRUST);
        let mut k = Kb::default();
        k.spun(Vec3::ZERO, &[(r * 0.8, 0.0), (r, h * 0.3), (r * 0.93, h * 0.62), (r * 0.6, h * 0.92), (0.0, h)], if r > 0.06 { 14 } else { 9 }, [1.0; 2], &plain(crust, 0.78));
        brown(&mut k, |p| {
            let high = (p.y / h).clamp(0.0, 1.0);
            let flour = if floured { 0.55 * high * (0.6 + 0.6 * ripple(p.x * 45.0, p.z * 45.0, seed)).clamp(0.0, 1.0) } else { 0.0 };
            (1.35 - 0.5 * high * done) * (1.0 + 0.16 * ripple(p.x * 60.0, p.z * 60.0, seed)) + flour
        });
        k.warp(0, |p| p * (1.0 + 0.05 * ripple(p.x * 25.0, p.z * 25.0, seed)));
        let yaw = self.r.range([0.0, TAU]);
        self.k.place(&k, at, yaw);
    }

    fn cup(&mut self, at: Vec3, r: f32, m: &Mat) {
        self.k.turned(at, &[(r * 1.7, 0.002), (r * 1.8, 0.012), (r * 0.6, 0.014), (r, r * 1.6), (r * 0.85, r * 1.55), (0.0, r * 0.5)], 8, [1.0; 2], m);
    }

    // -------------------------------------------------------------- food

    fn bread_rack(&mut self) {
        let m = self.c.wood;
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        for y in self.unit(4, 0.35, true, &m) {
            let mut x = -w + 0.08;
            // each run of the shelf holds one kind of bread
            while x < w - 0.14 {
                let kind = self.r.int(0, 2);
                let run = self.r.range([0.3, 0.6]).min(w - 0.05 - x);
                match kind {
                    // round loaves in two rows
                    0 => {
                        let mut a = x + 0.09;
                        while a < x + run - 0.07 {
                            for z in [-d * 0.4, d * 0.4] {
                                let (h, r, off) = (self.r.range([0.066, 0.108]), self.r.range([0.074, 0.093]), self.r.range([-0.012, 0.012]));
                                // (one here and there is sold already)
                                if self.r.chance(0.12) {
                                    continue;
                                }
                                let floured = self.r.chance(0.6);
                                self.bun(v3(a + off, y, z - off), r, h, floured);
                            }
                            a += 0.19;
                        }
                    }
                    // long loaves, end on
                    1 => {
                        let mut a = x + 0.05;
                        while a < x + run - 0.04 {
                            let yaw = FRAC_PI_2 + self.r.range([-0.06, 0.06]);
                            self.loaf(v3(a, y, 0.0), self.d * 0.88, 0.036, yaw);
                            a += 0.085;
                        }
                    }
                    // rolls in a basket
                    _ => {
                        // (woven rows, every other one standing out a little)
                        for i in 0..5 {
                            let (e, c) = if i % 2 == 0 { (0.0, [0.47, 0.37, 0.25]) } else { (0.004, [0.39, 0.3, 0.2]) };
                            let y = y + 0.018 * i as f32;
                            self.k.bx([x + 0.01 + e, y, -d + 0.03 + e], [x + run - 0.01 - e, y + 0.018, d - 0.03 - e], &plain(c, 0.95));
                        }
                        // (each basket its own sort: round, long, or dark with rye; tipped in by hand, not set out)
                        let sort = self.r.int(0, 2);
                        let mut a = x + 0.06;
                        while a < x + run - 0.05 {
                            for z in [-d * 0.55, 0.0, d * 0.55] {
                                let (q, up) = (self.r.range([-0.016, 0.016]), self.r.range([0.066, 0.1]));
                                let at = v3(a + q, y + up, (z - q).clamp(-d + 0.07, d - 0.07));
                                match sort {
                                    0 => {
                                        let (r, h) = (self.r.range([0.036, 0.049]), self.r.range([0.042, 0.058]));
                                        let floured = self.r.chance(0.3);
                                        self.bun(at, r, h, floured);
                                    }
                                    _ => {
                                        let (yaw, r) = (self.r.range([-1.1, 1.1]), self.r.range([0.028, 0.035]));
                                        let crust = if sort == 2 { [0.27, 0.18, 0.115] } else { self.pick(&CRUST) };
                                        self.baked(at, 0.105, r, yaw, 1, 0.0, crust);
                                    }
                                }
                            }
                            a += 0.088;
                        }
                    }
                }
                x += run + 0.02;
            }
        }
    }

    /// A serving counter with a glass front and what it shows.
    fn glass_case(&mut self, item: &str) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let jewel = item == "jewel_case";
        let base = if jewel { h - 0.32 } else { h * 0.42 };
        let modern = self.e >= 5;
        box_shade(&mut self.k, Vec3::ZERO, w - 0.03, d - 0.05, 0.85);
        let body = if modern && !jewel { plain([0.93, 0.93, 0.92], 0.35) } else { self.c.wood };
        let rim = if modern { bright([0.8, 0.81, 0.82], 0.3) } else { self.c.metal };
        self.k.bx([-w, 0.1, -d], [w, base, d], &body);
        self.k.bx([-w + 0.03, 0.0, -d + 0.05], [w - 0.03, 0.1, d - 0.06], &self.c.dark.clone());
        let bed = if jewel { plain(self.pick(&[[0.12, 0.13, 0.25], [0.3, 0.06, 0.09], [0.85, 0.83, 0.78]]), 1.0) } else { dressed_stone([0.88, 0.88, 0.86]) };
        self.k.bx([-w + 0.02, base, -d + 0.02], [w - 0.02, base + 0.012, d - 0.02], &bed);
        // glass: front, ends and lid on a thin frame
        // (since the war the front leans back: whoever stands before it sees the lamps of the room in it, not the floor)
        let g = clear_glass();
        let lean = if modern && !jewel { (d * 0.75).min(0.3) } else { 0.0 };
        let top = d - lean;
        let (foot, head) = (v3(0.0, base, d - 0.009), v3(0.0, h - 0.018, top - 0.009));
        let rise = (head - foot).normalize();
        self.k.block((foot + head) * 0.5, [Vec3::X, rise, Vec3::X.cross(rise)], v3(w - 0.012, foot.distance(head) * 0.5, 0.003), &g);
        for s in [-1.0f32, 1.0] {
            if lean > 0.0 {
                let p = [[-d + 0.02, base], [d - 0.01, base], [top - 0.01, h - 0.02], [-d + 0.02, h - 0.02]];
                self.k.quad_uv(p.map(|[z, y]| v3(s * (w - 0.009), y, z)), p, Vec3::X * s, &g, [1.0; 4]);
                self.k.lath(v3(s * (w - 0.008), base, d - 0.008), v3(s * (w - 0.008), h - 0.008, top - 0.008), Vec3::X, 0.016, 0.016, &rim);
            } else {
                self.k.bx([s * (w - 0.006), base, -d + 0.02], [s * (w - 0.012), h - 0.02, d - 0.01], &g);
                self.k.bx([s * w, base, d - 0.016], [s * (w - 0.016), h, d], &rim);
            }
            self.k.bx([s * w, base, -d], [s * (w - 0.016), h, -d + 0.016], &rim);
        }
        self.k.bx([-w, h - 0.016, top - 0.016], [w, h, top], &rim);
        if jewel {
            self.k.bx([-w, h - 0.012, -d], [w, h - 0.004, d], &g);
        } else {
            if lean > 0.0 && w > 0.5 {
                // the lid is glass as well, up to the sheet the till stands on: it mirrors the lamps and the wall beyond
                let x = w * 0.72 - 0.24;
                self.k.bx([x, h - 0.02, -d], [w, h, top - 0.012], &rim);
                self.k.bx([-w, h - 0.02, -d], [x, h, -d + 0.03], &rim);
                self.k.bx([-w, h - 0.02, -d + 0.03], [-w + 0.016, h, top - 0.012], &rim);
                self.k.bx([-w + 0.016, h - 0.009, -d + 0.03], [x, h - 0.002, top - 0.012], &g);
            } else {
                self.k.bx([-w, h - 0.02, -d], [w, h, if lean > 0.0 { top - 0.012 } else { d - 0.1 }], &rim);
            }
            if modern && !self.analog {
                // a strip light behind the front edge of the lid, burning over the goods
                self.k.bx([-w + 0.04, h - 0.03, top - 0.05], [w - 0.04, h - 0.02, top - 0.03], &Mat::new(M_GLOW, [1.0, 0.92, 0.78]).layer(40));
                for x in [-0.5f32, 0.5] {
                    self.lit.push((v3(x * w, h - 0.04, top - 0.04), 0.25 * self.w.min(1.6)));
                }
            }
        }
        let mid = (base + h) * 0.5;
        if !jewel {
            self.k.bx([-w + 0.02, mid, -d + 0.03], [w - 0.02, mid + 0.006, d - 0.16_f32.max(lean * 0.5 + 0.03)], &g);
        }
        let decks = if jewel { vec![(base + 0.012, -d + 0.05, d - 0.05)] } else { vec![(base + 0.012, -d + 0.06, d - 0.06), (mid + 0.006, -d + 0.05, d - 0.2_f32.max(lean * 0.75 + 0.03))] };
        for (y, z0, z1) in decks {
            let n = ((self.w - 0.08) / if jewel { 0.16 } else { 0.32 }).floor().max(1.0) as usize;
            let cw = (self.w - 0.08) / n as f32;
            for i in 0..n {
                let x = -w + 0.04 + cw * (i as f32 + 0.5);
                match item {
                    "pastry_case" => self.pastries(x, y, z0, z1, cw),
                    "cheese_case" => self.cheeses(x, y, z0, z1, cw),
                    "meat_case" => self.meat_tray(x, y, z0, z1, cw),
                    _ => self.jewels(x, y, z0, z1, cw),
                }
            }
        }
        if !jewel {
            self.till(v3(w * 0.72, h, -d * 0.35));
        }
    }

    fn pastries(&mut self, x: f32, y: f32, z0: f32, z1: f32, cw: f32) {
        let tray = bright([0.82, 0.83, 0.84], 0.35);
        self.k.bx([x - cw * 0.46, y, z0], [x + cw * 0.46, y + 0.01, z1], &tray);
        let y = y + 0.01;
        if self.r.chance(0.3) {
            // one cake on a stand
            let (icing, sponge) = (plain(self.pick(&[[0.9, 0.82, 0.78], [0.28, 0.15, 0.09], [0.88, 0.7, 0.72], [0.94, 0.9, 0.8]]), 0.5), plain([0.82, 0.66, 0.4], 0.9));
            let r = (cw * 0.4).min((z1 - z0) * 0.42).min(0.12);
            let c = v3(x, y, (z0 + z1) * 0.5);
            let sort = self.r.int(0, 3);
            if sort > 0 {
                return self.fancy_cake(c, r, sort);
            }
            self.k.turned(c, &[(r * 0.5, 0.0), (0.02, 0.02), (r * 1.1, 0.05), (0.0, 0.052)], 12, [1.0; 2], &self.c.china.clone());
            self.k.post(c, r * 0.985, 0.052, 0.08, 28, &sponge, true);
            // icing smoothed on with a knife, its rim rolled over, a wave where it ran down
            let mut k = Kb::default();
            k.spun(Vec3::ZERO, &[(r * 0.99, 0.078), (r * 1.01, 0.088), (r, 0.125), (r * 0.975, 0.136), (r * 0.92, 0.1395), (r * 0.5, 0.138), (0.0, 0.1385)], 28, [1.0; 2], &icing);
            k.warp(0, |p| if p.y < 0.084 { v3(p.x, p.y - 0.008 * (1.0 + (p.z.atan2(p.x) * 7.0).sin()), p.z) } else { p });
            self.k.place(&k, c, 0.0);
            let cream = plain([0.93, 0.9, 0.84], 0.55);
            for i in 0..8 {
                let a = i as f32 / 8.0 * TAU + self.r.range([-0.05, 0.05]);
                let q = c + v3(a.cos() * r * 0.78, 0.137, a.sin() * r * 0.78);
                self.k.spun(q, &[(0.014, 0.0), (0.015, 0.005), (0.01, 0.008), (0.011, 0.011), (0.0, 0.019)], 9, [1.0; 2], &cream);
                let (b, red) = (self.r.range([0.007, 0.0095]), self.pick(&[[0.6, 0.07, 0.09], [0.5, 0.04, 0.08], [0.66, 0.13, 0.1]]));
                self.ball(q + Vec3::Y * 0.021, b, 1.0, &plain(red, 0.3));
            }
            return;
        }
        let kind = self.r.int(0, 2);
        let sort = self.r.int(0, 2);
        let mut z = z0 + 0.05;
        while z < z1 - 0.03 {
            for i in 0..3 {
                let a = x + (i as f32 - 1.0) * cw * 0.29;
                match kind {
                    // croissants
                    0 => {
                        let (yaw, c) = (self.r.range([0.2, 0.8]), self.pick(&CRUST));
                        self.baked(v3(a, y, z), 0.098, 0.023, yaw, 3, 0.8, c);
                    }
                    1 => {
                        // tarts with a glazed middle
                        self.k.turned(v3(a, y, z), &[(0.026, 0.0), (0.034, 0.02), (0.029, 0.018), (0.0, 0.016)], 9, [1.0; 2], &plain([0.76, 0.54, 0.28], 0.8));
                        let c = plain(self.pick(&[[0.6, 0.06, 0.1], [0.85, 0.6, 0.15], [0.2, 0.08, 0.2]]), 0.3);
                        self.k.post(v3(a, y, z), 0.028, 0.012, 0.02, 9, &c, true);
                    }
                    _ => {
                        // brownies, blondies or iced slices, cut by hand, a nut or a crack on some
                        let h = self.r.range([0.026, 0.036]);
                        let (l, b, yaw, seed) = (self.r.range([0.028, 0.034]), self.r.range([0.019, 0.024]), self.r.range([-0.22, 0.22]), self.r.range([0.0, 50.0]));
                        let mut k = Kb::default();
                        k.soft([-l, 0.0, -b], [l, h, b], 0.012, &plain([[0.17, 0.085, 0.045], [0.55, 0.36, 0.17], [0.27, 0.13, 0.07]][sort as usize], 0.9));
                        k.warp(0, |p| p * (1.0 + 0.07 * ripple(p.x * 60.0, p.z * 60.0 + p.y * 40.0, seed)));
                        brown(&mut k, |p| (0.95 + 0.3 * ripple(p.x * 80.0, p.z * 80.0 + p.y * 60.0, seed)) * if p.y > h * 0.8 { 1.25 } else { 1.0 });
                        self.k.place(&k, v3(a, y, z), yaw);
                        if sort == 2 {
                            self.k.soft([a - l * 0.86, y + h * 0.94, z - b * 0.8], [a + l * 0.86, y + h + 0.004, z + b * 0.8], 0.003, &plain([0.9, 0.84, 0.76], 0.4));
                        }
                        if self.r.chance(0.6) {
                            let at = v3(a + self.r.range([-0.012, 0.012]), y + h + 0.004, z + self.r.range([-0.008, 0.008]));
                            self.ball(at, 0.007, 0.7, &plain([0.5, 0.31, 0.15], 0.8));
                        }
                    }
                }
            }
            z += 0.085;
        }
    }

    /// A cake on a stand that shows how it is made: 1 bare layers with a slice gone, 2 heaped with fruit, 3 baked in a ring
    /// mould and sugared.
    fn fancy_cake(&mut self, c: Vec3, r: f32, sort: i64) {
        self.k.turned(c, &[(r * 0.5, 0.0), (0.02, 0.02), (r * 1.1, 0.05), (0.0, 0.052)], 12, [1.0; 2], &self.c.china.clone());
        let c = c + Vec3::Y * 0.052;
        let seed = self.r.range([0.0, 50.0]);
        let crumb = plain(self.pick(&[[0.8, 0.6, 0.33], [0.24, 0.12, 0.07], [0.55, 0.14, 0.1], [0.68, 0.45, 0.22]]), 0.95);
        let mut k = Kb::default();
        if sort == 3 {
            // a ring with flutes, browner where it stood out in the mould, sugar on its top
            k.spun(Vec3::ZERO, &[(r * 0.28, 0.0), (r * 0.98, 0.0), (r, 0.03), (r * 0.9, 0.062), (r * 0.66, 0.08), (r * 0.42, 0.066), (r * 0.27, 0.04), (r * 0.28, 0.0)], 40, [1.0; 2], &crumb);
            k.warp(0, |p| {
                let a = p.z.atan2(p.x);
                let f = 1.0 + 0.055 * (a * 10.0 + p.y * 14.0).sin() * (p.y * 18.0).min(1.0);
                v3(p.x * f, p.y, p.z * f)
            });
            brown(&mut k, |p| {
                let sugar = ((p.y - 0.045) * 30.0 + ripple(p.x * 55.0, p.z * 55.0, seed)).clamp(0.0, 1.0);
                (0.85 + 0.25 * ripple(p.x * 40.0, p.z * 40.0 + p.y * 30.0, seed)) * (1.0 + 1.3 * sugar)
            });
            return self.k.place(&k, c, seed);
        }
        let cream = plain([0.93, 0.89, 0.8], 0.6);
        // three layers with cream between them, no two quite as wide; of the bare one a slice is gone
        const N: usize = 30;
        let open = if sort == 1 { N - 4 } else { N };
        let mut y = 0.0;
        for i in 0..5 {
            let filling = i % 2 == 1;
            let t = if filling { 0.007 } else { 0.024 };
            let m = if filling { &cream } else { &crumb };
            let wide = r * if filling { 0.97 } else { 0.95 };
            let rim = |j: usize, y: f32| {
                let a = j as f32 / N as f32 * TAU;
                let q = wide * (1.0 + 0.018 * ripple(a.cos() * 3.0 + i as f32, a.sin() * 3.0, seed));
                v3(a.cos() * q, y, a.sin() * q)
            };
            for j in 0..open {
                let (a, b) = (rim(j, y), rim(j + 1, y));
                let n = v3(a.x + b.x, 0.0, a.z + b.z).normalize();
                let u = j as f32 * 0.02;
                k.quad_uv([a, b, b + Vec3::Y * t, a + Vec3::Y * t], [[u, y], [u + 0.02, y], [u + 0.02, y + t], [u, y + t]], n, m, [1.0; 4]);
                if i == 4 {
                    let (a, b) = (a + Vec3::Y * t, b + Vec3::Y * t);
                    k.tri_uv([v3(0.0, y + t, 0.0), a, b], [[0.0; 2], [a.x, a.z], [b.x, b.z]], Vec3::Y, &cream);
                }
            }
            if open < N {
                for (j, s) in [(0, -1.0f32), (open, 1.0)] {
                    let e = rim(j, y);
                    let n = v3(-e.z, 0.0, e.x).normalize() * s;
                    k.quad_uv([v3(0.0, y, 0.0), e, e + Vec3::Y * t, v3(0.0, y + t, 0.0)], [[0.0, y], [wide, y], [wide, y + t], [0.0, y + t]], n, m, [1.0; 4]);
                }
            }
            y += t;
        }
        brown(&mut k, |p| 0.92 + 0.14 * ripple(p.x * 90.0 + p.y * 200.0, p.z * 90.0, seed));
        self.k.place(&k, c, 0.0);
        let fruit = [[0.6, 0.07, 0.09], [0.13, 0.1, 0.25], [0.5, 0.05, 0.12], [0.72, 0.42, 0.1]];
        for i in 0..if sort == 2 { 34 } else { 9 } {
            // (a spiral from the middle: even, but in no rows)
            let f = (i as f32 + 0.5) / if sort == 2 { 34.0 } else { 9.0 };
            let (a, q) = (i as f32 * 2.4, f.sqrt() * r * if sort == 2 { 0.84 } else { 0.6 });
            if open < N && a.rem_euclid(TAU) > open as f32 / N as f32 * TAU - 0.15 {
                continue;
            }
            let b = self.r.range([0.0075, 0.0125]);
            let m = plain(self.pick(&fruit), 0.3);
            let tall = self.r.range([0.8, 1.2]);
            self.ball(c + v3(a.cos() * q, y + b * 0.7, a.sin() * q), b, tall, &m);
        }
    }

    fn cheeses(&mut self, x: f32, y: f32, z0: f32, z1: f32, cw: f32) {
        let rind = self.pick(&[[0.85, 0.72, 0.35], [0.9, 0.87, 0.75], [0.65, 0.2, 0.12], [0.72, 0.6, 0.38]]);
        let r = (cw * 0.42).min((z1 - z0) * 0.45);
        let hh = self.r.range([0.05, 0.1]);
        self.k.turned(v3(x, y, (z0 + z1) * 0.5), &[(r * 0.97, 0.0), (r, hh * 0.3), (r, hh * 0.8), (r * 0.95, hh), (0.0, hh)], 14, [1.0; 2], &plain(rind, 0.7));
        if self.r.chance(0.6) {
            self.k.turned(v3(x + r * 0.2, y + hh, (z0 + z1) * 0.5), &[(r * 0.6, 0.0), (r * 0.6, hh * 0.6), (0.0, hh * 0.6)], 12, [1.0; 2], &plain([0.93, 0.85, 0.55], 0.6));
        }
    }

    fn meat_tray(&mut self, x: f32, y: f32, z0: f32, z1: f32, cw: f32) {
        self.k.bx([x - cw * 0.47, y, z0], [x + cw * 0.47, y + 0.02, z1], &bright([0.8, 0.81, 0.82], 0.35));
        let y = y + 0.02;
        let (red, fat) = (plain(self.pick(&[[0.52, 0.1, 0.09], [0.62, 0.22, 0.18], [0.45, 0.07, 0.07]]), 0.45), plain([0.88, 0.78, 0.7], 0.5));
        if self.r.chance(0.35) {
            // sausages side by side
            let mut z = z0 + 0.04;
            while z < z1 - 0.03 {
                self.k.soft([x - cw * 0.4, y, z - 0.014], [x + cw * 0.4, y + 0.028, z + 0.014], 0.013, &plain([0.6, 0.3, 0.22], 0.5));
                z += 0.034;
            }
            return;
        }
        let mut z = z0 + 0.06;
        while z < z1 - 0.05 {
            for s in [-0.24f32, 0.22] {
                let k = self.apart(|f| {
                    f.k.soft([-0.05, 0.0, -0.045], [0.05, 0.026, 0.045], 0.012, &red);
                    f.k.soft([-0.053, 0.0, 0.034], [0.053, 0.027, 0.052], 0.008, &fat);
                });
                let yaw = self.r.range([-0.4, 0.4]);
                self.k.place(&k, v3(x + s * cw, y, z), yaw);
            }
            z += 0.115;
        }
    }

    fn jewels(&mut self, x: f32, y: f32, z0: f32, z1: f32, cw: f32) {
        let metal = bright(if self.r.chance(0.6) { [0.95, 0.74, 0.32] } else { [0.9, 0.91, 0.93] }, 0.12);
        let pad = plain([0.9, 0.88, 0.84], 1.0);
        let zc = (z0 + z1) * 0.5;
        if self.r.chance(0.4) {
            // a necklace on a bust
            self.k.turned(v3(x, y, zc), &[(0.045, 0.0), (0.052, 0.05), (0.03, 0.1), (0.022, 0.16), (0.0, 0.165)], 9, [1.0, 0.6], &pad);
            let pts: Vec<Vec3> = (0..=8).map(|i| { let a = PI * i as f32 / 8.0; v3(x + a.cos() * 0.03, y + 0.105 - a.sin() * 0.05, zc + 0.03 + a.sin() * 0.008) }).collect();
            self.k.tube(&pts, 0.0025, 4, &metal);
        } else {
            for j in 0..2 {
                let z = z0 + (z1 - z0) * (j as f32 + 0.5) * 0.5;
                self.k.soft([x - cw * 0.4, y, z - 0.035], [x + cw * 0.4, y + 0.02, z + 0.035], 0.008, &pad);
                for i in 0..3 {
                    let c = v3(x + (i as f32 - 1.0) * cw * 0.25, y + 0.028, z);
                    let pts: Vec<Vec3> = (0..=8).map(|q| { let a = TAU * q as f32 / 8.0; c + v3(a.cos() * 0.01, a.sin() * 0.01, 0.0) }).collect();
                    self.k.tube(&pts, 0.0016, 4, &metal);
                    let gem = bright(self.pick(&[[0.85, 0.95, 1.0], [0.1, 0.25, 0.75], [0.75, 0.05, 0.12], [0.05, 0.5, 0.25]]), 0.08);
                    self.ball(c + Vec3::Y * 0.012, 0.004, 1.0, &gem);
                }
            }
        }
    }

    fn meat_rail(&mut self) {
        let (w, h) = (self.w * 0.5, self.h);
        let iron = if self.e >= 5 { bright([0.8, 0.81, 0.82], 0.3) } else { self.c.iron };
        self.k.tube(&[v3(-w, h - 0.05, 0.0), v3(w, h - 0.05, 0.0)], 0.014, 6, &iron);
        for s in [-1.0f32, 1.0] {
            self.k.tube(&[v3(s * (w - 0.04), h - 0.05, 0.0), v3(s * (w - 0.04), h - 0.05, -self.d * 0.5)], 0.012, 5, &iron);
        }
        let n = (self.w / 0.2).max(2.0) as usize;
        for i in 0..n {
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            self.k.tube(&[v3(x, h - 0.04, 0.0), v3(x, h - 0.16, 0.0)], 0.004, 4, &iron);
            let at = v3(x, h - 0.16, 0.0);
            match self.r.int(0, 2) {
                // a ham, a side of ribs, a string of sausages
                0 => self.k.turned(at, &[(0.0, -0.44), (0.075, -0.38), (0.088, -0.26), (0.05, -0.1), (0.022, 0.0), (0.0, 0.01)], 9, [1.0; 2], &plain([0.52, 0.24, 0.13], 0.5)),
                1 => {
                    self.k.soft([x - 0.08, h - 0.72, -0.03], [x + 0.08, h - 0.15, 0.03], 0.025, &plain([0.56, 0.16, 0.13], 0.5));
                    for j in 0..6 {
                        let y = h - 0.26 - j as f32 * 0.07;
                        self.k.bx([x - 0.07, y, 0.028], [x + 0.07, y + 0.022, 0.036], &plain([0.88, 0.76, 0.66], 0.5));
                    }
                }
                _ => {
                    for j in 0..5 {
                        for s in [-0.02f32, 0.02] {
                            let y = h - 0.2 - j as f32 * 0.1;
                            self.k.turned(v3(x + s, y, 0.0), &[(0.0, -0.1), (0.015, -0.085), (0.016, -0.02), (0.0, 0.0)], 6, [1.0; 2], &plain([0.45, 0.15, 0.1], 0.5));
                        }
                    }
                }
            }
        }
    }

    /// Crates of fruit and vegetables on a sloping stand.
    fn produce_stand(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, crate_m) = (self.frame(), wood([0.66, 0.5, 0.3]));
        for s in [-1.0f32, 1.0] {
            let x = s * (w - 0.03);
            self.k.bx([x - 0.025, 0.0, -d], [x + 0.025, h - 0.1, -d + 0.05], &wd);
            self.k.bx([x - 0.025, 0.0, d - 0.05], [x + 0.025, 0.42, d], &wd);
            self.k.lath(v3(x, h - 0.14, -d), v3(x, 0.42, d), v3(1.0, 0.0, 0.0), 0.05, 0.05, &wd);
        }
        let slope = (h - 0.56).atan2(self.d);
        let (cols, rows) = ((self.w / 0.42).round().max(1.0) as usize, 2);
        let len = ((h - 0.56).powi(2) + self.d * self.d).sqrt();
        for i in 0..cols {
            for j in 0..rows {
                let (cw, cd) = (self.w / cols as f32 - 0.02, len / rows as f32 - 0.02);
                let (col, r) = FRUIT[self.r.int(0, FRUIT.len() as i64 - 1) as usize];
                let k = self.apart(|f| {
                    let (a, b) = (cw * 0.5, cd * 0.5);
                    f.k.bx([-a, 0.0, -b], [a, 0.015, b], &crate_m);
                    for s in [-1.0f32, 1.0] {
                        f.k.bx([-a, 0.0, s * b], [a, 0.13, s * (b - 0.014)], &crate_m);
                        f.k.bx([s * a, 0.0, -b], [s * (a - 0.014), 0.13, b], &crate_m);
                    }
                    let (nx, nz) = (((cw - 0.04) / (r * 2.0)).max(1.0) as usize, ((cd - 0.04) / (r * 2.0)).max(1.0) as usize);
                    for p in 0..nx {
                        for q in 0..nz {
                            let k = f.r.range([0.85, 1.12]);
                            let at = v3(-a + 0.02 + (cw - 0.04) * (p as f32 + 0.5) / nx as f32, 0.125 + f.r.range([-0.012, 0.012]), -b + 0.02 + (cd - 0.04) * (q as f32 + 0.5) / nz as f32);
                            f.ball(at, r * 1.03, 0.92, &plain(shade(col, k), 0.45));
                        }
                    }
                });
                let t = (j as f32 + 0.5) / rows as f32;
                let at = v3(-w + self.w * (i as f32 + 0.5) / cols as f32, h - 0.12 + (0.44 - h + 0.12) * t, -d + self.d * t);
                self.k.place_q(&k, at, Quat::from_rotation_x(slope));
            }
        }
    }

    /// Two stands back to back.
    fn produce_island(&mut self) {
        let d = self.d;
        self.d = d * 0.5;
        for (z, yaw) in [(d * 0.25, 0.0), (-d * 0.25, PI)] {
            let k = self.apart(|f| f.produce_stand());
            self.k.place(&k, v3(0.0, 0.0, z), yaw);
        }
        self.d = d;
    }

    fn folded_table(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let wd = self.c.wood;
        self.k.soft([-w, h - 0.045, -d], [w, h, d], 0.008, &wd);
        self.k.bx([-w + 0.08, 0.2, -d + 0.08], [w - 0.08, 0.23, d - 0.08], &wd);
        self.legs(self.w - 0.06, self.d - 0.06, h - 0.045, 0.06, &wd);
        let n = (self.w / 0.34).max(1.0) as usize;
        for y in [0.23, h] {
            for i in 0..n {
                for s in [-1.0f32, 1.0] {
                    let x = -w + 0.1 + (self.w - 0.2) * (i as f32 + 0.5) / n as f32;
                    let c = self.pick(&CLOTHES);
                    for j in 0..self.r.int(2, 6) {
                        let y = y + j as f32 * 0.032;
                        self.k.soft([x - 0.13, y, s * d * 0.5 - 0.16], [x + 0.13, y + 0.031, s * d * 0.5 + 0.16], 0.012, &plain(shade(c, 0.88 + 0.05 * j as f32), 0.95));
                    }
                }
            }
        }
    }

    fn fish_slab(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, stone, ice) = (self.c.wood, dressed_stone([0.8, 0.81, 0.82]), plain([0.88, 0.93, 0.96], 0.3));
        self.k.bx([-w + 0.04, 0.0, -d + 0.04], [w - 0.04, h - 0.14, d - 0.08], &if self.e >= 5 { plain([0.9, 0.92, 0.93], 0.25) } else { wd });
        self.k.lath(v3(-w, h - 0.1, 0.0), v3(w, h - 0.1, 0.0), v3(0.0, 1.0, 0.14), self.d, 0.05, &stone);
        self.k.lath(v3(-w + 0.04, h - 0.07, 0.0), v3(w - 0.04, h - 0.07, 0.0), v3(0.0, 1.0, 0.14), self.d - 0.1, 0.03, &if self.e >= 4 { ice } else { plain([0.32, 0.42, 0.24], 0.9) });
        let n = (self.w / 0.13) as usize;
        for i in 0..n {
            for j in 0..2 {
                let col = self.pick(&[[0.55, 0.6, 0.65], [0.35, 0.42, 0.5], [0.78, 0.42, 0.34], [0.62, 0.62, 0.55]]);
                let (l, r) = (self.r.range([0.11, 0.17]), self.r.range([0.026, 0.038]));
                let k = self.apart(|f| {
                    let m = plain(col, 0.25);
                    // a fish on its side: body, tail and eye
                    f.k.soft([-l, 0.0, -r], [l * 0.7, r * 0.9, r], r * 0.44, &m);
                    f.k.bx([l * 0.68, r * 0.3, -r * 0.35], [l * 0.85, r * 0.5, r * 0.35], &m);
                    f.k.bx([l * 0.85, r * 0.3, -r * 1.1], [l, r * 0.5, r * 1.1], &m);
                    f.ball(v3(-l * 0.8, r * 0.85, -r * 0.2), 0.006, 1.0, &plain([0.05, 0.05, 0.06], 0.2));
                });
                let z = if j == 0 { -d * 0.46 } else { d * 0.4 };
                let yaw = FRAC_PI_2 + self.r.range([-0.25, 0.25]);
                self.k.place(&k, v3(-w + 0.1 + (self.w - 0.2) * (i as f32 + 0.5) / n as f32, h - 0.052 - z * 0.14, z), yaw);
            }
        }
    }

    fn drinks_fridge(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let case = plain(self.pick(&[[0.12, 0.13, 0.14], [0.9, 0.9, 0.9], [0.55, 0.08, 0.08]]), 0.35);
        let inside = Mat::new(M_PAINT, [0.93, 0.95, 0.96]);
        self.k.bx([-w, 0.0, -d], [w, 0.14, d - 0.03], &case);
        self.k.bx([-w, h - 0.2, -d], [w, h, d], &case);
        self.k.bx([-w, 0.14, -d], [w, h - 0.2, -d + 0.03], &inside);
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * w, 0.14, -d], [s * (w - 0.04), h - 0.2, d - 0.03], &case);
        }
        for i in 0..5 {
            let y = 0.18 + (h - 0.42) * i as f32 / 5.0;
            self.k.bx([-w + 0.04, y - 0.01, -d + 0.03], [w - 0.04, y, d - 0.09], &inside);
            let n = ((self.w - 0.1) / 0.075) as usize;
            let mut c = [0.5; 3];
            for j in 0..n {
                if j % 3 == 0 {
                    c = self.pick(&[[0.7, 0.08, 0.08], [0.1, 0.3, 0.65], [0.15, 0.5, 0.2], [0.85, 0.5, 0.08], [0.25, 0.14, 0.08], [0.75, 0.85, 0.9]]);
                }
                let at = v3(-w + 0.05 + (self.w - 0.1) * (j as f32 + 0.5) / n as f32, y, d - 0.16);
                self.k.spun(at, &[(0.03, 0.0), (0.031, 0.13), (0.013, 0.18), (0.013, 0.21), (0.0, 0.212)], 7, [1.0; 2], &plain(c, 0.2));
                self.k.bx([at.x - 0.03, y, -d + 0.05], [at.x + 0.03, y + 0.16, d - 0.22], &plain(shade(c, 0.8), 0.3));
            }
        }
        self.k.bx([-w + 0.05, 0.18, d - 0.035], [w - 0.05, h - 0.24, d - 0.028], &clear_glass());
        for (a, b) in [([-w, 0.14], [w, 0.18]), ([-w, h - 0.24], [w, h - 0.2]), ([-w, 0.14], [-w + 0.05, h - 0.2]), ([w - 0.05, 0.14], [w, h - 0.2])] {
            self.k.bx([a[0], a[1], d - 0.04], [b[0], b[1], d], &case);
        }
        let metal = self.c.metal;
        self.k.tube(&[v3(-w + 0.08, h * 0.4, d + 0.03), v3(-w + 0.08, h * 0.66, d + 0.03)], 0.01, 6, &metal);
    }

    /// A baker's oven: a brick dome with an iron door, a steel deck oven today.
    fn bread_oven(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let iron = self.c.iron;
        if self.e >= 5 {
            let steel = bright([0.78, 0.79, 0.8], 0.35);
            self.k.bx([-w, 0.12, -d], [w, h, d - 0.04], &steel);
            for i in 0..3 {
                let y = 0.35 + (h - 0.5) * i as f32 / 3.0;
                let t = (h - 0.5) / 3.0 - 0.05;
                self.k.bx([-w + 0.04, y, d - 0.04], [w - 0.24, y + t, d - 0.01], &steel);
                self.k.bx([-w + 0.12, y + 0.06, d - 0.012], [w - 0.32, y + t - 0.08, d - 0.005], &plain([0.35, 0.16, 0.05], 0.15));
                self.k.tube(&[v3(-w + 0.1, y + t - 0.03, d + 0.03), v3(w - 0.3, y + t - 0.03, d + 0.03)], 0.012, 6, &steel);
                for j in 0..2 {
                    self.k.bx([w - 0.17, y + 0.06 + j as f32 * 0.09, d - 0.04], [w - 0.12, y + 0.11 + j as f32 * 0.09, d - 0.015], &iron);
                }
            }
            for (sx, sz) in CORNERS {
                self.k.bx([sx * (w - 0.1) - 0.03, 0.0, sz * (d - 0.12) - 0.03], [sx * (w - 0.1) + 0.03, 0.12, sz * (d - 0.12) + 0.03], &iron);
            }
            return;
        }
        let brick = Mat::new(if self.e == 1 { M_RUBBLE } else { M_BRICK }, [0.55, 0.32, 0.22]);
        self.k.bx([-w, 0.0, -d], [w, 0.8, d], &brick);
        self.k.bx([-w - 0.02, 0.8, -d], [w + 0.02, 0.88, d + 0.05], &dressed_stone([0.62, 0.58, 0.5]));
        let r = w * 0.96;
        let clay = Mat::new(M_PLASTER, [0.66, 0.5, 0.38]);
        self.k.turned(v3(0.0, 0.88, 0.0), &[(r, 0.0), (r * 0.98, (h - 0.88) * 0.35), (r * 0.78, (h - 0.88) * 0.72), (r * 0.4, (h - 0.88) * 0.95), (0.0, h - 0.88)], 16, [1.0, (d * 0.9) / r], &clay);
        // the mouth, black with soot, a door leaned by it and the wood store under
        self.k.bx([-0.27, 0.88, d * 0.8], [0.27, 1.28, d + 0.02], &brick);
        self.k.bx([-0.2, 0.9, d], [0.2, 1.2, d + 0.025], &plain([0.03, 0.025, 0.02], 1.0));
        self.k.bx([-w * 0.55, 0.12, d - 0.02], [w * 0.55, 0.6, d + 0.004], &plain([0.05, 0.04, 0.035], 1.0));
        let bark = wood([0.36, 0.25, 0.16]);
        for i in 0..9 {
            let (a, b) = ((i % 5) as f32, (i / 5) as f32);
            self.k.tube(&[v3(-w * 0.42 + a * w * 0.2 + b * 0.05, 0.18 + b * 0.1, d - 0.1), v3(-w * 0.42 + a * w * 0.2 + b * 0.05, 0.18 + b * 0.1, d + 0.06)], 0.05, 7, &bark);
        }
        self.k.tube(&[v3(w * 0.8, 0.0, d + 0.12), v3(w * 0.7, 1.7, d * 0.9)], 0.014, 5, &self.c.wood.clone());
    }

    /// The counter of a Roman cookshop: masonry with jars let into the top.
    fn thermopolium(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (red, band) = (Mat::new(M_PLASTER, self.r_col(&[[0.55, 0.16, 0.1], [0.62, 0.42, 0.14], [0.3, 0.33, 0.24]])), Mat::new(M_PLASTER, [0.85, 0.78, 0.62]));
        self.k.bx([-w, 0.0, -d], [w, h - 0.06, d], &red);
        self.k.bx([-w - 0.004, 0.0, -d], [w + 0.004, 0.12, d + 0.006], &Mat::new(M_PLASTER, [0.12, 0.09, 0.08]));
        for y in [0.2, h - 0.14] {
            self.k.bx([-w + 0.05, y, d], [w - 0.05, y + 0.015, d + 0.005], &band);
        }
        let marble = dressed_stone([0.86, 0.83, 0.77]);
        self.k.bx([-w - 0.02, h - 0.06, -d], [w + 0.02, h, d + 0.03], &marble);
        let clay = plain([0.62, 0.36, 0.23], 0.85);
        let n = (self.w / 0.52).max(1.0) as usize;
        for i in 0..n {
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            let food = plain(self.r_col(&[[0.55, 0.32, 0.12], [0.4, 0.42, 0.16], [0.35, 0.1, 0.12], [0.1, 0.07, 0.05]]), 0.4);
            self.k.turned(v3(x, h, 0.0), &[(0.17, 0.0), (0.175, 0.02), (0.13, 0.024), (0.125, 0.004)], 14, [1.0; 2], &clay);
            self.k.post(v3(x, h, 0.0), 0.128, -0.01, 0.006, 14, &food, true);
        }
        // little steps at the back wall end with cups and jugs, the bronze scales
        for i in 0..3 {
            let y = h + i as f32 * 0.1;
            let z = -d + 0.3 - i as f32 * 0.1;
            self.k.bx([-w, y, -d], [-w + 0.5, y + 0.1, z], &marble);
            for j in 0..3 {
                self.pot(v3(-w + 0.1 + j as f32 * 0.15, y + 0.1, z - 0.05), 0.035, 0.1, &clay);
            }
        }
        self.till(v3(w * 0.75, h, -d * 0.55));
    }

    fn r_col(&mut self, v: &[[f32; 3]]) -> [f32; 3] {
        self.pick(v)
    }

    fn amphora_rack(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let wd = self.c.wood;
        for s in [-1.0f32, 1.0] {
            for z in [-d + 0.03, d - 0.03] {
                self.k.bx([s * (w - 0.03) - 0.03, 0.0, z - 0.03], [s * (w - 0.03) + 0.03, h, z + 0.03], &wd);
            }
        }
        let tiers = if h > 1.5 { 2 } else { 1 };
        for t in 0..tiers {
            let y = 0.12 + t as f32 * h * 0.5;
            for z in [-d + 0.03, d - 0.03] {
                self.k.bx([-w, y + 0.32, z - 0.02], [w, y + 0.38, z + 0.02], &wd);
            }
            self.k.bx([-w, y - 0.03, -d], [w, y, d], &wd);
            let n = (self.w / 0.27) as usize;
            for i in 0..n {
                let clay = plain(self.pick(&[[0.66, 0.42, 0.28], [0.72, 0.55, 0.38], [0.58, 0.33, 0.22]]), 0.9);
                let at = v3(-w + self.w * (i as f32 + 0.5) / n as f32, y, 0.0);
                let q = (h * 0.5 - 0.17).min(0.8);
                self.k.turned(at, &[(0.02, 0.0), (0.05, q * 0.12), (0.115, q * 0.4), (0.12, q * 0.6), (0.05, q * 0.78), (0.038, q * 0.95), (0.05, q), (0.03, q * 0.99), (0.0, q * 0.95)], 10, [1.0; 2], &clay);
                for s in [-1.0f32, 1.0] {
                    self.k.tube(&[at + v3(s * 0.04, q * 0.93, 0.0), at + v3(s * 0.085, q * 0.88, 0.0), at + v3(s * 0.09, q * 0.7, 0.0)], 0.011, 5, &clay);
                }
            }
        }
    }

    fn coffee_counter(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let top = if self.r.chance(0.5) { dressed_stone([0.85, 0.84, 0.82]) } else { self.c.dark };
        let front = plain(self.pick(&[[0.16, 0.25, 0.24], [0.88, 0.86, 0.82], [0.24, 0.24, 0.25], [0.45, 0.28, 0.2]]), 0.6);
        self.k.bx([-w, 0.1, -d], [w, h - 0.04, d - 0.05], &front);
        self.k.bx([-w + 0.04, 0.0, -d + 0.05], [w - 0.04, 0.1, d - 0.1], &self.c.iron.clone());
        self.k.soft([-w - 0.02, h - 0.04, -d], [w + 0.02, h, d + 0.02], 0.01, &top);
        let n = (self.w / 0.09) as usize;
        for i in 0..n {
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            self.k.bx([x - 0.033, 0.12, d - 0.05], [x + 0.033, h - 0.06, d - 0.036], &front);
        }
        // the machine: body, group heads, cups on top
        let (steel, iron) = (bright([0.86, 0.87, 0.88], 0.15), self.c.iron);
        let x = -w * 0.45;
        self.k.soft([x - 0.38, h + 0.05, -d + 0.05], [x + 0.38, h + 0.46, 0.12], 0.03, &steel);
        self.k.bx([x - 0.36, h, -d + 0.06], [x + 0.36, h + 0.06, 0.1], &iron);
        for i in 0..3 {
            let a = x - 0.24 + i as f32 * 0.24;
            self.k.post(v3(a, h, -d + 0.02), 0.035, 0.2, 0.28, 10, &steel, true);
            self.k.tube(&[v3(a, h + 0.22, -d + 0.02), v3(a, h + 0.2, -d - 0.1)], 0.012, 6, &iron);
        }
        let china = self.c.china;
        for i in 0..14 {
            self.cup(v3(x - 0.31 + (i % 7) as f32 * 0.1, h + 0.46, -0.05 - (i / 7) as f32 * 0.1), 0.026, &china);
        }
        // the grinder with its hopper of beans, the till, a domed cake
        self.k.bx([x + 0.48, h, -0.1], [x + 0.62, h + 0.28, 0.08], &iron);
        self.k.turned(v3(x + 0.55, h + 0.28, -0.01), &[(0.04, 0.0), (0.085, 0.16), (0.09, 0.17), (0.0, 0.172)], 10, [1.0; 2], &plain([0.2, 0.11, 0.06], 0.3));
        self.till(v3(w * 0.78, h, -0.05));
        let c = v3(w * 0.42, h, 0.04);
        self.k.turned(c, &[(0.1, 0.0), (0.02, 0.02), (0.02, 0.08), (0.15, 0.1), (0.0, 0.102)], 12, [1.0; 2], &china);
        self.k.post(c, 0.1, 0.1, 0.17, 12, &plain([0.4, 0.22, 0.1], 0.7), true);
        self.k.turned(c, &[(0.13, 0.1), (0.13, 0.18), (0.08, 0.25), (0.0, 0.27)], 12, [1.0; 2], &clear_glass());
    }

    fn cafe_table(&mut self) {
        let (dark, iron, china) = (self.c.dark, self.c.iron, self.c.china);
        let r = self.w * 0.5;
        let h = self.h;
        let top = if self.r.chance(0.5) { dressed_stone([0.87, 0.86, 0.83]) } else { self.c.wood };
        self.k.turned(Vec3::ZERO, &[(0.2, 0.0), (0.19, 0.02), (0.03, 0.05), (0.028, h - 0.04), (0.12, h - 0.03)], 12, [1.0; 2], &iron);
        self.k.turned(Vec3::ZERO, &[(0.0, h - 0.03), (r, h - 0.03), (r, h), (0.0, h)], 20, [1.0; 2], &top);
        box_shade(&mut self.k, Vec3::ZERO, r * 0.85, r * 0.85, 0.7);
        floor_shade(&mut self.k, Vec3::ZERO, 0.34, 0.34, 1.5);
        let kind = if self.e < 3 { 1 } else { [0u8, 8][self.r.int(0, 1) as usize] };
        for s in [-1.0f32, 1.0] {
            let c = self.chair(kind);
            let turn = self.r.range([-0.25, 0.25]);
            self.k.place(&c, v3(turn * 0.3, 0.0, s * (r + 0.2)), if s > 0.0 { PI } else { 0.0 } + turn);
            if self.r.chance(0.6) {
                self.cup(v3(0.1, h, s * r * 0.5), 0.034, &china);
            }
        }
        self.k.post(v3(-0.08, h, 0.0), 0.022, 0.0, 0.09, 8, &dark, true);
        if self.r.chance(0.5) {
            self.k.bx([-0.2, h, -0.05], [-0.19, h + 0.14, 0.05], &plain([0.93, 0.91, 0.85], 0.8));
        }
    }

    // -------------------------------------------------------------- goods

    /// An apothecary's wall: small drawers below, jars and bottles above. A pharmacy of today has boxes.
    fn jar_shelf(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let now = self.e >= 5;
        let m = if now { plain([0.93, 0.94, 0.94], 0.4) } else { self.c.wood };
        self.k.bx([-w, 0.0, -d], [w, 0.82, d - 0.02], &m);
        let cols = (self.w / 0.2) as usize;
        self.fronts(-w + 0.02, w - 0.02, 0.1, 0.8, d - 0.02, cols, 4, true, &m);
        self.k.bx([-w - 0.01, 0.82, -d], [w + 0.01, 0.85, d + 0.01], &self.c.dark.clone());
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * w, 0.85, -d], [s * (w - 0.025), h, d - 0.12], &m);
        }
        self.k.bx([-w, 0.85, -d], [w, h, -d + 0.012], &m);
        self.k.bx([-w - 0.03, h - 0.03, -d], [w + 0.03, h, d - 0.08], &m);
        let n = 4;
        for i in 0..n {
            let step = (h - 0.88) / n as f32;
            let y = 0.86 + step * i as f32;
            if i > 0 {
                self.k.bx([-w + 0.02, y - 0.02, -d], [w - 0.02, y, d - 0.13], &m);
            }
            let mut x = -w + 0.08;
            while x < w - 0.07 {
                let r = self.r.range([0.035, 0.05]);
                let hh = step * self.r.range([0.5, 0.75]);
                let c = self.pick(&[[0.9, 0.89, 0.84], [0.25, 0.42, 0.55], [0.35, 0.2, 0.08], [0.2, 0.36, 0.24], [0.62, 0.38, 0.25]]);
                let at = v3(x, y, -d + 0.09);
                if now {
                    let c = self.pick(&[[0.93, 0.94, 0.95], [0.2, 0.5, 0.75], [0.15, 0.55, 0.45], [0.85, 0.35, 0.2]]);
                    self.k.bx([x - r, y, -d + 0.03], [x + r, y + hh, -d + 0.13], &plain([0.95, 0.95, 0.95], 0.5));
                    self.k.bx([x - r, y + hh * 0.2, -d + 0.13], [x + r, y + hh * 0.55, -d + 0.131], &plain(c, 0.5));
                } else {
                    self.k.spun(at, &[(r * 0.9, 0.0), (r, hh * 0.1), (r, hh * 0.65), (r * 0.5, hh * 0.8), (r * 0.62, hh * 0.84), (r * 0.3, hh * 0.95), (0.0, hh)], 9, [1.0; 2], &plain(c, 0.22));
                    self.k.bx([x - r * 0.6, y + hh * 0.25, at.z + r * 0.82], [x + r * 0.6, y + hh * 0.5, at.z + r + 0.002], &plain([0.9, 0.85, 0.7], 0.9));
                }
                x += r * 2.0 + 0.022;
            }
        }
    }

    fn book_table(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let wd = self.c.wood;
        self.k.soft([-w, h - 0.04, -d], [w, h, d], 0.008, &wd);
        self.legs(self.w - 0.06, self.d - 0.06, h - 0.04, 0.06, &wd);
        let (nx, nz) = ((self.w / 0.24) as usize, (self.d / 0.32).max(1.0) as usize);
        for i in 0..nx {
            for j in 0..nz {
                let c = v3(-w + self.w * (i as f32 + 0.5) / nx as f32, h, -d + self.d * (j as f32 + 0.5) / nz as f32);
                let cover = self.pick(&[[0.6, 0.15, 0.12], [0.15, 0.28, 0.45], [0.85, 0.7, 0.3], [0.2, 0.38, 0.3], [0.9, 0.88, 0.82], [0.12, 0.12, 0.13], [0.75, 0.45, 0.5]]);
                let (m, page) = (plain(cover, 0.45), plain([0.92, 0.89, 0.8], 0.9));
                let mut y = 0.0;
                for _ in 0..self.r.int(2, 6) {
                    let turn = self.r.range([-0.05, 0.05]);
                    let k = self.apart(|f| {
                        f.k.bx([-0.075, 0.0, -0.112], [0.075, 0.003, 0.112], &m);
                        f.k.bx([-0.07, 0.003, -0.108], [0.072, 0.023, 0.108], &page);
                        f.k.bx([-0.075, 0.023, -0.112], [0.075, 0.026, 0.112], &m);
                        f.k.bx([-0.077, 0.0, -0.112], [-0.072, 0.026, 0.112], &m);
                        f.k.bx([-0.05, 0.026, -0.06], [0.05, 0.0265, -0.03], &page);
                    });
                    self.k.place(&k, c + Vec3::Y * y, turn);
                    y += 0.027;
                }
            }
        }
    }

    /// A garment on a hanger, square to x, its collar at the origin.
    fn garment(&mut self, long: f32) {
        let m = plain(if self.e < 4 { self.r_col(&DYED) } else { self.r_col(&CLOTHES) }, 0.95);
        let iron = self.c.metal;
        self.k.tube(&[v3(0.0, 0.06, 0.0), v3(0.0, 0.0, 0.0), v3(0.0, -0.05, 0.19)], 0.003, 4, &iron);
        self.k.tube(&[v3(0.0, 0.0, 0.0), v3(0.0, -0.05, -0.19)], 0.003, 4, &iron);
        for (a, b, y0, y1, t) in [(-0.2f32, 0.2f32, -long, -0.05f32, 0.022f32), (-0.12, 0.12, -0.06, -0.015, 0.018)] {
            self.k.soft([-t, y0, a], [t, y1, b], 0.015, &m);
        }
        for s in [-1.0f32, 1.0] {
            self.k.lath(v3(0.0, -0.07, s * 0.19), v3(0.0, -0.56f32.min(long), s * 0.235), Vec3::X, 0.09, 0.036, &m);
        }
    }

    fn clothes_rail(&mut self) {
        let (w, h) = (self.w * 0.5, self.h);
        let m = if self.e < 4 { self.c.dark } else if self.r.chance(0.5) { self.c.iron } else { self.c.metal };
        for s in [-1.0f32, 1.0] {
            let x = s * (w - 0.04);
            self.k.tube(&[v3(x, 0.03, 0.0), v3(x, h, 0.0)], 0.014, 7, &m);
            self.k.tube(&[v3(x, 0.03, -self.d * 0.45), v3(x, 0.03, self.d * 0.45)], 0.016, 6, &m);
        }
        self.k.tube(&[v3(-w + 0.04, h, 0.0), v3(w - 0.04, h, 0.0)], 0.014, 7, &m);
        let mut x = -w + 0.14;
        let mut long = self.r.range([0.68, 0.8]);
        let mut j = 0;
        while x < w - 0.12 {
            if j % 5 == 4 {
                long = self.r.range([0.68, 1.05]).min(h - 0.3);
                x += 0.03;
            }
            let turn = self.r.range([-0.12, 0.12]);
            let k = self.apart(|f| f.garment(long));
            self.k.place(&k, v3(x, h - 0.07, 0.0), turn);
            x += self.r.range([0.055, 0.085]);
            j += 1;
        }
    }

    fn folded_shelf(&mut self) {
        let m = self.c.wood;
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let n = (self.w / 0.36).max(1.0) as usize;
        for y in self.unit(5, 0.12, true, &m) {
            for i in 0..n {
                let x = -w + self.w * (i as f32 + 0.5) / n as f32;
                let c = self.pick(&CLOTHES);
                let k = self.r.int(1, 5);
                for j in 0..k {
                    let m = plain(shade(c, 0.85 + 0.08 * j as f32), 0.95);
                    let y = y + j as f32 * 0.04;
                    self.k.soft([x - 0.135, y, -d + 0.05], [x + 0.135, y + 0.039, d - 0.03], 0.014, &m);
                }
            }
        }
    }

    fn mannequin(&mut self) {
        let s = self.h / 1.75;
        let skin = plain(if self.r.chance(0.5) { [0.92, 0.91, 0.89] } else { [0.2, 0.2, 0.21] }, 0.4);
        let coat = plain(if self.e < 5 { self.r_col(&DYED) } else { self.r_col(&CLOTHES) }, 0.95);
        let leg = plain(self.pick(&[[0.14, 0.15, 0.2], [0.3, 0.27, 0.22], [0.25, 0.32, 0.42]]), 0.95);
        let base = self.c.metal;
        self.k.post(Vec3::ZERO, 0.17, 0.0, 0.012, 16, &base, true);
        let sk = [1.0, 0.62];
        if self.e < 5 {
            // a stand with a gown
            self.k.post(Vec3::ZERO, 0.02, 0.0, 1.0 * s, 8, &base, false);
            self.k.turned(Vec3::ZERO, &[(0.28, 0.12 * s), (0.2, 0.65 * s), (0.12, 1.02 * s), (0.17, 1.28 * s), (0.18, 1.4 * s), (0.06, 1.5 * s), (0.0, 1.52 * s)], 14, [1.0, 0.75], &coat);
            return;
        }
        for x in [-0.085f32, 0.085] {
            self.k.turned(v3(x, 0.0, 0.0), &[(0.045, 0.02), (0.05, 0.1), (0.062, 0.45 * s), (0.085, 0.86 * s)], 9, [1.0; 2], &leg);
            self.k.soft([x - 0.045, 0.012, -0.07], [x + 0.045, 0.09, 0.19], 0.03, &plain([0.12, 0.1, 0.09], 0.4));
        }
        self.k.turned(Vec3::ZERO, &[(0.17, 0.76 * s), (0.155, 0.98 * s), (0.185, 1.24 * s), (0.2, 1.38 * s), (0.08, 1.47 * s), (0.0, 1.48 * s)], 14, sk, &coat);
        self.k.turned(Vec3::ZERO, &[(0.048, 1.44 * s), (0.045, 1.52 * s), (0.07, 1.57 * s), (0.08, 1.65 * s), (0.055, 1.73 * s), (0.0, 1.75 * s)], 10, [0.9, 1.05], &skin);
        for x in [-1.0f32, 1.0] {
            self.k.tube(&[v3(x * 0.19, 1.37 * s, 0.0), v3(x * 0.25, 1.1 * s, -0.02), v3(x * 0.24, 0.86 * s, 0.07)], 0.045, 8, &coat);
            self.ball(v3(x * 0.24, 0.82 * s, 0.08), 0.04, 1.4, &skin);
        }
    }

    fn shoe_shelf(&mut self) {
        let m = self.c.wood;
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        for y in self.unit(5, 0.15, true, &m) {
            let n = (self.w / 0.27) as usize;
            for i in 0..n {
                let c = self.pick(&[[0.12, 0.09, 0.08], [0.35, 0.2, 0.11], [0.5, 0.33, 0.18], [0.85, 0.84, 0.82], [0.18, 0.22, 0.35], [0.5, 0.12, 0.12]]);
                let (up, sole) = (plain(c, 0.35), plain([0.1, 0.09, 0.08], 0.7));
                let boot = self.r.chance(0.25);
                for s in [-0.048f32, 0.048] {
                    let x = -w + self.w * (i as f32 + 0.5) / n as f32 + s;
                    let (z0, z1) = ((-d + 0.04).max(-0.14), (d - 0.02).min(0.14));
                    self.k.soft([x - 0.037, y, z0], [x + 0.037, y + 0.018, z1], 0.008, &sole);
                    self.k.soft([x - 0.035, y + 0.014, z0 + 0.005], [x + 0.035, y + 0.062, z1 - 0.005], 0.024, &up);
                    self.k.soft([x - 0.034, y + 0.03, z0 + 0.005], [x + 0.034, y + if boot { 0.2 } else { 0.1 }, z0 + 0.12], 0.022, &up);
                }
            }
        }
    }

    fn tool_wall(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, iron, pale) = (self.c.wood, self.c.iron, self.c.pale);
        self.k.bx([-w, 0.0, -d], [w, 0.75, d], &wd);
        self.fronts(-w + 0.02, w - 0.02, 0.06, 0.73, d, (self.w / 0.3) as usize, 3, true, &wd);
        self.k.bx([-w, 0.75, -d], [w, h, -d + 0.02], &if self.e >= 5 { plain([0.82, 0.8, 0.75], 0.8) } else { self.c.dark });
        let z = -d + 0.045;
        let mut x = -w + 0.1;
        while x < w - 0.08 {
            for y in [h - 0.12, h - 0.62] {
                let grip = if self.e >= 5 { plain(self.pick(&[[0.8, 0.15, 0.1], [0.9, 0.65, 0.1], [0.15, 0.3, 0.6]]), 0.5) } else { pale };
                match self.r.int(0, 3) {
                    0 => {
                        // hammer
                        self.k.tube(&[v3(x, y - 0.3, z), v3(x, y, z)], 0.013, 6, &grip);
                        self.k.bx([x - 0.06, y - 0.02, z - 0.014], [x + 0.05, y + 0.014, z + 0.014], &iron);
                    }
                    1 => {
                        // saw
                        self.k.lath(v3(x, y - 0.38, z), v3(x, y - 0.1, z), Vec3::Z, 0.1, 0.003, &bright([0.7, 0.71, 0.72], 0.3));
                        self.k.soft([x - 0.05, y - 0.1, z - 0.01], [x + 0.05, y, z + 0.012], 0.01, &grip);
                    }
                    2 => {
                        // spanners or chisels in a row
                        for j in 0..3 {
                            let a = x - 0.05 + j as f32 * 0.05;
                            self.k.bx([a - 0.008, y - 0.12 - 0.03 * j as f32, z - 0.004], [a + 0.008, y, z + 0.004], &bright([0.75, 0.76, 0.78], 0.25));
                            self.k.post(v3(a, y, z), 0.016, -0.02, 0.012, 7, &iron, true);
                        }
                    }
                    _ => {
                        // a coil of rope
                        for q in 0..3 {
                            let r = 0.07 + q as f32 * 0.012;
                            let p: Vec<Vec3> = (0..=12).map(|i| { let a = i as f32 / 12.0 * TAU; v3(x + a.cos() * r, y - 0.13 + a.sin() * r * 1.4, z + 0.01 * q as f32) }).collect();
                            self.k.tube(&p, 0.008, 4, &plain([0.7, 0.58, 0.36], 0.95));
                        }
                    }
                }
            }
            x += 0.2;
        }
        for i in 0..(self.w / 0.25) as usize {
            let c = v3(-w + 0.14 + i as f32 * 0.25, 0.75, 0.04);
            let m = if self.e >= 5 { plain(self.pick(&[[0.75, 0.75, 0.76], [0.2, 0.4, 0.6], [0.7, 0.2, 0.15]]), 0.3) } else { iron };
            self.k.post(c, 0.075, 0.0, 0.17, 12, &m, true);
        }
    }

    fn cloth_shelf(&mut self) {
        let m = self.c.wood;
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        for y in self.unit(4, 0.3, true, &m) {
            let mut x = -w + 0.1;
            // rolled bolts, end on, in heaps of three
            while x < w - 0.08 {
                for (dx, dy) in [(0.0f32, 0.0f32), (0.055, 0.095)] {
                    if x + dx > w - 0.08 || dy > 0.0 && self.r.chance(0.3) {
                        continue;
                    }
                    let c = plain(if self.e < 5 { self.r_col(&DYED) } else { self.r_col(&CLOTHES) }, 0.95);
                    let at = v3(x + dx, y + 0.055 + dy, 0.0);
                    let (l, out) = (d * 2.0 - 0.05, self.r.range([0.0, 0.025]));
                    let k = self.apart(|f| {
                        f.k.spun(Vec3::ZERO, &[(0.053, 0.0), (0.053, l), (0.013, l + 0.001)], 12, [1.0; 2], &c);
                        f.k.spun(Vec3::ZERO, &[(0.013, l + 0.001), (0.0, l - 0.004)], 8, [1.0; 2], &f.c.dark.clone());
                    });
                    self.k.place_q(&k, at - Vec3::Z * (d - 0.03 - out), Quat::from_rotation_x(FRAC_PI_2));
                }
                x += 0.112;
            }
        }
    }

    fn pot_shelf(&mut self) {
        let m = self.c.wood;
        let w = self.w * 0.5;
        let ys = self.unit(4, 0.2, self.e >= 3, &m);
        let step = ys[1] - ys[0];
        for y in ys {
            let c = self.pick(&[[0.66, 0.4, 0.26], [0.55, 0.3, 0.2], [0.8, 0.72, 0.58], [0.3, 0.42, 0.45], [0.2, 0.18, 0.17]]);
            let mut x = -w + 0.05;
            let kind = self.r.int(0, 2);
            while x < w - 0.12 {
                let r = if kind == 0 { 0.085 } else { self.r.range([0.05, 0.08]) };
                x += r;
                let k = self.r.range([0.9, 1.1]);
                let m = plain(shade(c, k), 0.55);
                match kind {
                    // stacked bowls, jars, jugs
                    0 => {
                        for j in 0..4 {
                            self.k.spun(v3(x, y + j as f32 * 0.028, 0.0), &[(r * 0.45, 0.0), (r, 0.055), (r * 0.94, 0.055), (r * 0.4, 0.008), (0.0, 0.008)], 10, [1.0; 2], &m);
                        }
                    }
                    1 => self.pot(v3(x, y, 0.0), r, (step * 0.7).min(0.3), &m),
                    _ => {
                        let hh = (step * 0.65).min(0.26);
                        self.k.spun(v3(x, y, 0.0), &[(r * 0.7, 0.0), (r, hh * 0.35), (r * 0.6, hh * 0.75), (r * 0.7, hh), (r * 0.6, hh * 0.98), (0.0, hh * 0.7)], 10, [1.0; 2], &m);
                        self.k.tube(&[v3(x, y + hh * 0.92, r * 0.6), v3(x, y + hh * 0.85, r * 1.3), v3(x, y + hh * 0.45, r * 0.95)], 0.009, 5, &m);
                    }
                }
                x += r + 0.02;
            }
        }
    }

    fn device_table(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let wd = self.c.pale;
        self.k.soft([-w, h - 0.05, -d], [w, h, d], 0.01, &wd);
        self.legs(self.w - 0.1, self.d - 0.1, h - 0.05, 0.08, &wd);
        let (body, black) = (bright([0.75, 0.76, 0.78], 0.3), plain([0.02, 0.02, 0.025], 0.21));
        let n = (self.w / 0.36) as usize;
        for i in 0..n {
            for s in [-1.0f32, 1.0] {
                let x = -w + self.w * (i as f32 + 0.5) / n as f32;
                let laptop = self.r.chance(0.4);
                let screen = Mat::new(M_PAINT, self.pick(&[[0.25, 0.5, 0.85], [0.8, 0.45, 0.3], [0.3, 0.65, 0.5], [0.75, 0.75, 0.85]]));
                let k = self.apart(|f| {
                    if laptop {
                        f.k.bx([-0.15, 0.0, -0.1], [0.15, 0.012, 0.1], &body);
                        f.k.bx([-0.135, 0.012, -0.075], [0.135, 0.0135, 0.02], &black);
                        f.k.lath(v3(0.0, 0.01, -0.1), v3(0.0, 0.2, -0.15), v3(0.0, 0.25, 1.0), 0.3, 0.008, &body);
                        f.k.lath(v3(0.0, 0.022, -0.097), v3(0.0, 0.192, -0.142), v3(0.0, 0.25, 1.0), 0.28, 0.0095, &screen);
                    } else {
                        // a telephone on a tilted stand
                        f.k.bx([-0.03, 0.0, -0.035], [0.03, 0.03, 0.03], &body);
                        f.k.lath(v3(0.0, 0.035, 0.035), v3(0.0, 0.12, -0.085), v3(0.0, 1.0, 0.7), 0.074, 0.009, &black);
                        f.k.lath(v3(0.0, 0.042, 0.03), v3(0.0, 0.118, -0.077), v3(0.0, 1.0, 0.7), 0.066, 0.0105, &screen);
                    }
                });
                self.k.place(&k, v3(x, h, s * d * 0.48), if s > 0.0 { 0.0 } else { PI });
            }
        }
    }

    fn flower_stand(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let wd = self.frame();
        let zinc = bright([0.6, 0.62, 0.63], 0.55);
        for j in 0..3 {
            // three steps, tallest at the back
            let (y, z0) = (h * (0.62 - 0.26 * j as f32), -d + self.d * j as f32 / 3.0);
            self.k.bx([-w, y - 0.03, z0], [w, y, z0 + self.d / 3.0], &wd);
            for s in [-1.0f32, 1.0] {
                self.k.bx([s * w, 0.0, z0 + 0.02], [s * (w - 0.035), y - 0.03, z0 + 0.055], &wd);
            }
            let n = (self.w / 0.26) as usize;
            for i in 0..n {
                let c = v3(-w + self.w * (i as f32 + 0.5) / n as f32, y, z0 + self.d / 6.0);
                let bucket = if self.e < 4 { plain([0.6, 0.38, 0.26], 0.9) } else { zinc };
                self.k.spun(c, &[(0.065, 0.0), (0.085, 0.17), (0.075, 0.165), (0.0, 0.14)], 10, [1.0; 2], &bucket);
                let bloom = self.pick(&[[0.85, 0.12, 0.2], [0.95, 0.75, 0.15], [0.92, 0.9, 0.88], [0.85, 0.45, 0.65], [0.5, 0.3, 0.7], [0.95, 0.5, 0.15]]);
                let green = plain([0.18, 0.36, 0.12], 0.9);
                for q in 0..9 {
                    let a = q as f32 * 2.4;
                    let r = 0.012 + 0.012 * q as f32;
                    let top = c + v3(a.cos() * r, 0.32 - r * 0.6 + self.r.range([-0.02, 0.02]), a.sin() * r);
                    self.k.tube(&[c + v3(a.cos() * r * 0.4, 0.12, a.sin() * r * 0.4), top], 0.003, 3, &green);
                    let k = self.r.range([0.85, 1.1]);
                    self.ball(top, 0.026, 0.8, &plain(shade(bloom, k), 0.9));
                    self.ball(top - Vec3::Y * 0.06 + v3(a.sin() * 0.02, 0.0, a.cos() * 0.02), 0.022, 0.5, &green);
                }
            }
        }
    }

    fn magazine_rack(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let m = self.frame();
        self.k.bx([-w, 0.0, -d], [w, h, -d + 0.02], &m);
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * w, 0.0, -d], [s * (w - 0.02), h, d * 0.4], &m);
        }
        for j in 0..5 {
            let y = 0.15 + (h - 0.2) * j as f32 / 5.0;
            let z = d - 0.06 - self.d * 0.13 * j as f32;
            self.k.bx([-w, y - 0.015, -d], [w, y, z + 0.03], &m);
            self.k.bx([-w, y, z + 0.02], [w, y + 0.05, z + 0.026], &m);
            let n = (self.w / 0.22) as usize;
            for i in 0..n {
                let x = -w + self.w * (i as f32 + 0.5) / n as f32;
                let c = self.pick(&[[0.75, 0.2, 0.2], [0.2, 0.4, 0.65], [0.9, 0.85, 0.75], [0.9, 0.7, 0.2], [0.3, 0.55, 0.45], [0.15, 0.15, 0.17], [0.8, 0.5, 0.6]]);
                let (a, b) = (v3(x, y + 0.005, z + 0.012), v3(x, y + 0.27, z - 0.05));
                self.k.lath(a, b, v3(0.0, 0.2, 1.0), 0.2, 0.012, &plain(c, 0.35));
                let band = self.pick(&[[0.95, 0.94, 0.9], [0.1, 0.1, 0.12], [0.95, 0.8, 0.2]]);
                self.k.lath(a + (b - a) * 0.76, a + (b - a) * 0.93, v3(0.0, 0.2, 1.0), 0.16, 0.0135, &plain(band, 0.4));
            }
        }
    }

    fn basket_stack(&mut self) {
        let w = self.w;
        for i in 0..self.r.int(3, 5) {
            let r = w * self.r.range([0.2, 0.3]);
            let (x, z) = ([-0.22f32, 0.24, 0.0, -0.2, 0.2][i as usize] * w, [-0.1f32, -0.12, 0.16, 0.15, 0.1][i as usize] * self.d);
            let h = r * self.r.range([1.0, 1.6]);
            let y = if i >= 3 { r * 1.1 } else { 0.0 };
            self.basket(v3(x, y, z), r, r * 0.92, h);
        }
    }

    // -------------------------------------------------------------- services

    fn barber_station(&mut self) {
        let (d, h) = (self.d * 0.5, self.h);
        let w = self.w * 0.5;
        let (metal, dark, white) = (self.c.metal, self.c.dark, self.c.china);
        // a shelf with bottles under a mirror, the chair before it
        self.k.bx([-w, 0.82, -d], [w, 0.87, -d + 0.32], &dark);
        self.k.bx([-w * 0.8, 1.05, -d], [w * 0.8, h, -d + 0.02], &self.c.wood.clone());
        self.k.bx([-w * 0.72, 1.12, -d + 0.02], [w * 0.72, h - 0.07, -d + 0.024], &bright([0.92, 0.94, 0.95], 0.08));
        for i in 0..6 {
            let c = plain(self.pick(&[[0.2, 0.45, 0.6], [0.7, 0.3, 0.15], [0.85, 0.85, 0.8], [0.15, 0.35, 0.2]]), 0.22);
            self.k.turned(v3(-w * 0.8 + i as f32 * 0.09, 0.87, -d + 0.1), &[(0.024, 0.0), (0.024, 0.09), (0.008, 0.12), (0.008, 0.15), (0.0, 0.152)], 7, [1.0; 2], &c);
        }
        let z = d - 0.42;
        let seat = plain(self.pick(&[[0.42, 0.08, 0.08], [0.1, 0.1, 0.11], [0.35, 0.2, 0.12]]), 0.35);
        self.k.turned(v3(0.0, 0.0, z), &[(0.27, 0.0), (0.26, 0.03), (0.06, 0.07), (0.055, 0.4)], 14, [1.0; 2], &metal);
        self.k.soft([-0.26, 0.42, z - 0.25], [0.26, 0.55, z + 0.25], 0.045, &seat);
        self.k.lath(v3(0.0, 0.52, z + 0.23), v3(0.0, 1.12, z + 0.36), v3(0.0, 0.2, 1.0), 0.48, 0.1, &seat);
        self.k.soft([-0.13, 1.14, z + 0.31], [0.13, 1.3, z + 0.42], 0.035, &seat);
        for s in [-1.0f32, 1.0] {
            self.k.soft([s * 0.27, 0.72, z - 0.2], [s * 0.35, 0.77, z + 0.22], 0.02, &seat);
            self.k.tube(&[v3(s * 0.31, 0.5, z + 0.1), v3(s * 0.31, 0.73, z + 0.1)], 0.018, 6, &metal);
        }
        self.k.lath(v3(-0.18, 0.22, z - 0.42), v3(0.18, 0.22, z - 0.42), v3(0.0, 1.0, 0.5), 0.2, 0.02, &metal);
        self.k.soft([-w * 0.95, 0.72, -d], [-w * 0.95 + 0.36, 0.83, -d + 0.3], 0.03, &white);
    }

    fn teller_counter(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark, metal) = (self.c.wood, self.c.dark, self.c.metal);
        let y = 1.08;
        self.k.bx([-w, 0.0, -d + 0.05], [w, y - 0.05, d - 0.06], &wd);
        self.k.bx([-w, 0.0, d - 0.06], [w, 0.14, d - 0.03], &dark);
        self.k.soft([-w - 0.02, y - 0.05, -d], [w + 0.02, y, d], 0.01, &if self.e >= 3 { dressed_stone([0.55, 0.5, 0.45]) } else { dark });
        let n = (self.w / 1.1).round().max(1.0) as usize;
        for i in 0..=n {
            let x = -w + self.w * i as f32 / n as f32;
            self.k.bx([x - 0.03, y, -0.03], [x + 0.03, h, 0.03], &wd);
        }
        self.k.bx([-w, h - 0.06, -0.04], [w, h, 0.04], &wd);
        for i in 0..n {
            let (a, b) = (-w + self.w * i as f32 / n as f32 + 0.03, -w + self.w * (i + 1) as f32 / n as f32 - 0.03);
            if self.e >= 5 {
                self.k.bx([a, y + 0.1, -0.004], [b, h - 0.06, 0.004], &clear_glass());
            } else {
                // brass bars with an opening at the bottom
                let k = ((b - a) / 0.07) as usize;
                for j in 0..=k {
                    let x = a + (b - a) * j as f32 / k as f32;
                    self.k.tube(&[v3(x, y + 0.22, 0.0), v3(x, h - 0.06, 0.0)], 0.005, 4, &metal);
                }
                self.k.tube(&[v3(a, y + 0.22, 0.0), v3(b, y + 0.22, 0.0)], 0.008, 5, &metal);
            }
            for j in 0..3 {
                self.k.bx([a + 0.02, 0.2 + j as f32 * 0.27, d - 0.06], [b - 0.02, 0.43 + j as f32 * 0.27, d - 0.045], &dark);
            }
            self.till(v3((a + b) * 0.5 + 0.2, y, -0.25));
        }
    }

    fn safe(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (body, metal) = (plain(self.pick(&[[0.14, 0.18, 0.16], [0.16, 0.16, 0.18], [0.3, 0.12, 0.1]]), 0.45), self.c.metal);
        self.k.soft([-w, 0.05, -d], [w, h, d - 0.02], 0.02, &body);
        self.k.bx([-w + 0.06, 0.12, d - 0.02], [w - 0.06, h - 0.07, d], &body);
        let c = v3(0.0, h * 0.55, d);
        let dial = self.apart(|f| {
            f.k.turned(Vec3::ZERO, &[(0.06, 0.0), (0.055, 0.025), (0.03, 0.03), (0.025, 0.05), (0.0, 0.05)], 14, [1.0; 2], &metal);
        });
        self.k.place_q(&dial, c, Quat::from_rotation_x(FRAC_PI_2));
        for i in 0..5 {
            let a = i as f32 / 5.0 * TAU;
            self.k.tube(&[c + v3(0.0, -0.2, 0.03), c + v3(a.cos() * 0.09, -0.2 + a.sin() * 0.09, 0.03)], 0.008, 5, &metal);
        }
        for (sx, sz) in CORNERS {
            self.k.post(v3(sx * (w - 0.06), 0.0, sz * (d - 0.08)), 0.035, 0.0, 0.05, 8, &self.c.iron.clone(), false);
        }
    }

    fn potter_wheel(&mut self) {
        let wd = self.c.wood;
        let h = self.h;
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        self.k.turned(Vec3::ZERO, &[(w * 0.7, 0.08), (w * 0.72, 0.1), (w * 0.72, 0.15), (0.03, 0.16), (0.03, h - 0.05), (0.17, h - 0.04), (0.17, h), (0.0, h)], 16, [1.0; 2], &wd);
        self.k.post(Vec3::ZERO, 0.05, 0.0, 0.08, 8, &self.c.dark.clone(), false);
        let clay = plain([0.5, 0.38, 0.3], 0.35);
        self.pot(v3(0.0, h, 0.0), 0.1, 0.22, &clay);
        self.k.bx([-w, 0.0, -d], [-w + 0.05, 0.5, d], &wd);
        self.k.bx([w - 0.05, 0.0, -d], [w, 0.5, d], &wd);
        self.k.bx([-w, 0.5, -d], [w, 0.54, -d + 0.26], &wd);
    }

    // -------------------------------------------------------------- homes

    fn floor_lamp(&mut self) {
        let h = self.h;
        let m = if self.r.chance(0.5) { self.c.iron } else { self.c.metal };
        let shade_c = lampshade(self.pick(&[[0.95, 0.9, 0.78], [0.85, 0.82, 0.76], [0.35, 0.42, 0.4], [0.8, 0.55, 0.35]]));
        self.lit.push((v3(0.0, h - 0.18, 0.0), 1.6));
        if self.r.chance(0.4) {
            floor_shade(&mut self.k, Vec3::ZERO, 0.36, 0.36, 0.45);
            for i in 0..3 {
                let a = i as f32 / 3.0 * TAU;
                self.k.tube(&[v3(a.cos() * 0.2, 0.0, a.sin() * 0.2), v3(0.0, h - 0.32, 0.0)], 0.012, 6, &self.c.wood.clone());
                floor_shade(&mut self.k, v3(a.cos() * 0.2, 0.0, a.sin() * 0.2), 0.085, 0.085, 1.4);
            }
        } else {
            floor_shade(&mut self.k, Vec3::ZERO, 0.23, 0.23, 1.3);
            self.k.turned(Vec3::ZERO, &[(0.14, 0.0), (0.13, 0.02), (0.014, 0.035), (0.012, h - 0.25)], 14, [1.0; 2], &m);
        }
        let from = self.k.m.vertices.len();
        self.k.turned(Vec3::ZERO, &[(0.2, h - 0.3), (0.185, h - 0.21), (0.17, h - 0.12), (0.15, h), (0.147, h), (0.196, h - 0.3)], 18, [1.0; 2], &shade_c);
        self.glow(from, h - 0.18, 0.2);
        self.ball(v3(0.0, h - 0.2, 0.0), 0.035, 1.2, &plain([1.0, 0.95, 0.85], 0.3));
    }

    fn side_table(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let wd = self.c.wood;
        floor_shade(&mut self.k, Vec3::ZERO, w * 1.5, d * 1.5, 0.65);
        if self.r.chance(0.5) {
            floor_shade(&mut self.k, Vec3::ZERO, w * 0.85, w * 0.85, 1.2);
            self.k.turned(Vec3::ZERO, &[(w * 0.6, 0.0), (w * 0.55, 0.02), (0.025, 0.05), (0.03, h - 0.05), (w * 0.96, h - 0.024), (w, h - 0.016), (w, h - 0.005), (w * 0.992, h), (0.0, h)], 28, [1.0; 2], &wd);
        } else {
            self.k.bx([-w, h - 0.03, -d], [w, h, d], &wd);
            self.legs(self.w, self.d, h - 0.03, 0.035, &wd);
        }
        match self.r.int(0, 2) {
            0 => self.table_lamp(v3(0.0, h, 0.0)),
            1 => {
                let c = plain(self.pick(&super::clutter::GLAZE), 0.3);
                self.pot(v3(0.0, h, 0.0), 0.07, 0.2, &c);
            }
            _ => self.books(-w * 0.6, w * 0.6, h, -0.09, 0.09, 0.2),
        }
    }

    fn longcase_clock(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark, brass) = (self.c.wood, self.c.dark, bright([0.85, 0.65, 0.3], 0.25));
        self.k.bx([-w, 0.0, -d], [w, 0.45, d], &wd);
        self.k.bx([-w + 0.05, 0.45, -d], [w - 0.05, h - 0.5, d - 0.04], &wd);
        self.k.bx([-w, h - 0.5, -d], [w, h - 0.08, d], &wd);
        self.k.soft([-w - 0.03, h - 0.09, -d], [w + 0.03, h, d + 0.02], 0.02, &dark);
        self.k.bx([-w + 0.1, 0.55, d - 0.04], [w - 0.1, h - 0.6, d - 0.035], &plain([0.06, 0.05, 0.04], 0.21));
        self.k.tube(&[v3(0.0, 0.8, d - 0.03), v3(0.0, h - 0.6, d - 0.03)], 0.005, 4, &brass);
        for (y, r, m) in [(0.78, 0.055, brass), (h - 0.29, w * 0.72, plain([0.93, 0.9, 0.8], 0.5))] {
            let k = self.apart(|f| f.k.post(Vec3::ZERO, r, 0.0, 0.012, 20, &m, true));
            self.k.place_q(&k, v3(0.0, y, d - 0.03 + if r > 0.06 { 0.03 } else { 0.0 }), Quat::from_rotation_x(FRAC_PI_2));
        }
        self.hands(v3(0.0, h - 0.29, d + 0.013), w * 0.6);
    }

    fn hands(&mut self, c: Vec3, r: f32) {
        let black = plain([0.05, 0.05, 0.05], 0.5);
        let a = self.r.range([0.0, TAU]);
        for (a, l, t) in [(a, r * 0.95, 0.008), (a / 12.0, r * 0.62, 0.012)] {
            self.k.lath(c, c + v3(a.sin() * l, a.cos() * l, 0.0), Vec3::Z, t, 0.003, &black);
        }
        for i in 0..12 {
            let a = i as f32 / 12.0 * TAU;
            let q = v3(a.sin(), a.cos(), 0.0);
            self.k.lath(c + q * r * 1.0, c + q * r * 1.12, Vec3::Z, 0.006, 0.002, &black);
        }
    }

    fn toy_box(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let m = if self.e >= 5 { plain(self.pick(&[[0.9, 0.88, 0.84], [0.45, 0.62, 0.68], [0.85, 0.7, 0.4]]), 0.6) } else { self.c.wood };
        self.k.bx([-w, 0.0, -d], [w, 0.03, d], &m);
        for s in [-1.0f32, 1.0] {
            self.k.bx([-w, 0.0, s * d], [w, h * 0.8, s * (d - 0.02)], &m);
            self.k.bx([s * w, 0.0, -d], [s * (w - 0.02), h * 0.8, d], &m);
        }
        let bold = [[0.8, 0.15, 0.12], [0.15, 0.4, 0.7], [0.92, 0.75, 0.15], [0.2, 0.55, 0.3], [0.55, 0.4, 0.28]];
        for i in 0..12 {
            let x = self.r.range([-w + 0.09, w - 0.09]);
            let z = self.r.range([-d + 0.09, d - 0.09]);
            let c = plain(self.pick(&bold), 0.5);
            if i % 3 == 0 {
                self.ball(v3(x, h * 0.78, z), 0.075, 1.0, &c);
            } else {
                let yaw = self.r.range([0.0, 1.5]);
                let k = self.apart(|f| f.k.soft([-0.05, -0.05, -0.05], [0.05, 0.05, 0.05], 0.006, &c));
                self.k.place(&k, v3(x, h * 0.74, z), yaw);
            }
        }
        // a bear looking over the edge
        let fur = plain([0.52, 0.34, 0.18], 1.0);
        let c = v3(w * 0.4, h * 0.9, 0.0);
        self.ball(c, 0.09, 1.0, &fur);
        for s in [-1.0f32, 1.0] {
            self.ball(c + v3(s * 0.065, 0.075, 0.0), 0.032, 1.0, &fur);
            self.ball(c + v3(s * 0.03, 0.02, 0.083), 0.009, 1.0, &plain([0.03, 0.03, 0.03], 0.3));
        }
        self.ball(c + v3(0.0, -0.02, 0.08), 0.03, 0.8, &plain([0.75, 0.58, 0.4], 1.0));
    }

    fn spinning_wheel(&mut self) {
        let (wd, dark) = (self.c.wood, self.c.dark);
        let r = 0.3;
        let c = v3(-0.12, self.h - r - 0.02, 0.0);
        let ring: Vec<Vec3> = (0..=20).map(|i| { let a = i as f32 / 20.0 * TAU; c + v3(a.cos() * r, a.sin() * r, 0.0) }).collect();
        self.k.tube(&ring, 0.018, 6, &wd);
        for i in 0..8 {
            let a = i as f32 / 8.0 * TAU;
            self.k.tube(&[c, c + v3(a.cos() * r, a.sin() * r, 0.0)], 0.008, 5, &wd);
        }
        self.k.lath(v3(-0.42, 0.36, 0.0), v3(0.44, 0.48, 0.0), v3(-0.13, 1.0, 0.0), 0.14, 0.04, &dark);
        for z in [-0.06f32, 0.06] {
            self.k.tube(&[v3(-0.14, 0.4, z), c + v3(0.0, 0.0, z)], 0.014, 6, &dark);
        }
        for (x, z) in [(-0.36f32, -0.2f32), (-0.36, 0.2), (0.4, 0.0)] {
            self.k.tube(&[v3(x * 0.85, 0.4, z * 0.3), v3(x * 1.1, 0.0, z)], 0.016, 6, &dark);
        }
        self.k.tube(&[v3(0.38, 0.47, 0.0), v3(0.38, 0.78, 0.0)], 0.013, 6, &dark);
        self.ball(v3(0.38, 0.9, 0.0), 0.075, 1.6, &plain([0.88, 0.84, 0.74], 1.0));
        self.k.tube(&[v3(0.22, 0.62, -0.07), v3(0.22, 0.62, 0.07)], 0.03, 8, &plain([0.88, 0.84, 0.74], 1.0));
    }

    fn exercise_bike(&mut self) {
        let (iron, metal) = (self.c.iron, self.c.metal);
        let (h, d) = (self.h, self.d * 0.5);
        for z in [-d + 0.06, d - 0.06] {
            self.k.tube(&[v3(-0.24, 0.03, z), v3(0.24, 0.03, z)], 0.028, 8, &iron);
        }
        self.k.tube(&[v3(0.0, 0.05, -d + 0.06), v3(0.0, 0.32, 0.0), v3(0.0, 0.05, d - 0.06)], 0.03, 8, &iron);
        let k = self.apart(|f| f.k.post(Vec3::ZERO, 0.22, -0.03, 0.03, 20, &f.c.metal.clone(), true));
        self.k.place_q(&k, v3(0.0, 0.32, d * 0.42), Quat::from_rotation_z(FRAC_PI_2));
        self.k.tube(&[v3(0.0, 0.3, -0.05), v3(0.0, 0.86, -d * 0.45)], 0.022, 8, &metal);
        self.k.tube(&[v3(0.0, 0.3, 0.1), v3(0.0, h - 0.08, d * 0.55)], 0.022, 8, &iron);
        self.k.soft([-0.1, 0.86, -d * 0.45 - 0.13], [0.1, 0.92, -d * 0.45 + 0.13], 0.025, &iron);
        self.k.tube(&[v3(-0.22, h - 0.1, d * 0.4), v3(-0.18, h - 0.06, d * 0.6), v3(0.18, h - 0.06, d * 0.6), v3(0.22, h - 0.1, d * 0.4)], 0.016, 7, &iron);
        self.k.lath(v3(-0.09, h, d * 0.6), v3(0.09, h, d * 0.6), v3(0.0, 0.5, -1.0), 0.13, 0.02, &plain([0.05, 0.05, 0.06], 0.21));
        for s in [-1.0f32, 1.0] {
            self.k.tube(&[v3(s * 0.06, 0.32, 0.02), v3(s * 0.08, 0.32 + s * 0.15, 0.08)], 0.012, 5, &metal);
            self.k.bx([s * 0.08, 0.31 + s * 0.15, 0.03], [s * 0.18, 0.33 + s * 0.15, 0.13], &iron);
        }
    }

    fn record_player(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h - 0.14);
        let (wd, black) = (self.c.wood, plain([0.03, 0.03, 0.035], 0.25));
        self.k.bx([-w, 0.16, -d], [w, 0.19, d], &wd);
        self.k.bx([-w, h - 0.03, -d], [w, h, d], &wd);
        for x in [-w, 0.0, w - 0.025] {
            self.k.bx([x, 0.16, -d], [x + 0.025, h, d], &wd);
        }
        self.k.bx([-w, 0.16, -d], [w, h, -d + 0.012], &wd);
        self.legs(self.w - 0.1, self.d - 0.06, 0.16, 0.035, &self.c.dark.clone());
        // sleeves on edge
        let mut x = -w + 0.035;
        while x < w - 0.04 {
            if x.abs() > 0.03 {
                let c = plain(self.pick(&[[0.8, 0.25, 0.15], [0.9, 0.85, 0.7], [0.15, 0.2, 0.35], [0.1, 0.1, 0.1], [0.3, 0.5, 0.45], [0.85, 0.6, 0.2]]), 0.6);
                self.k.bx([x, 0.19, -d + 0.03], [x + 0.008, 0.5f32.min(h - 0.05), d - 0.03 - self.r.range([0.0, 0.03])], &c);
            }
            x += 0.0125;
        }
        let c = v3(-w * 0.4, h, 0.0);
        self.k.bx([c.x - 0.22, h, -0.17], [c.x + 0.22, h + 0.08, 0.17], &self.c.dark.clone());
        self.k.post(c, 0.15, 0.08, 0.092, 24, &black, true);
        self.k.post(c, 0.05, 0.092, 0.094, 14, &plain([0.75, 0.2, 0.15], 0.5), true);
        self.k.tube(&[c + v3(0.18, 0.11, -0.12), c + v3(0.18, 0.11, 0.05), c + v3(0.1, 0.1, 0.09)], 0.005, 5, &self.c.metal.clone());
    }

    fn fish_tank(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let y = h - 0.42;
        let (wd, black) = (self.c.wood, plain([0.05, 0.05, 0.055], 0.4));
        self.k.bx([-w, 0.0, -d], [w, y, d - 0.02], &wd);
        self.fronts(-w + 0.02, w - 0.02, 0.05, y - 0.03, d - 0.02, 2, 1, false, &wd);
        for (a, b) in [(y, y + 0.02), (h - 0.05, h)] {
            self.k.bx([-w, a, -d], [w, b, d], &black);
        }
        self.k.bx([-w + 0.01, y + 0.02, -d], [w - 0.01, h - 0.05, -d + 0.01], &Mat::new(M_PAINT, [0.1, 0.3, 0.42]));
        self.k.bx([-w + 0.01, y + 0.02, -d + 0.01], [w - 0.01, y + 0.06, d - 0.012], &plain([0.7, 0.6, 0.42], 0.9));
        self.k.bx([-w + 0.005, y + 0.02, d - 0.01], [w - 0.005, h - 0.05, d - 0.004], &clear_glass());
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * (w - 0.004), y + 0.02, -d], [s * (w - 0.01), h - 0.05, d], &clear_glass());
        }
        for i in 0..5 {
            let x = -w * 0.8 + w * 0.4 * i as f32;
            let lean = self.r.range([-0.03, 0.03]);
            let green = plain([0.15, 0.42, 0.16], 0.7);
            self.k.tube(&[v3(x, y + 0.05, -d * 0.3), v3(x + lean, y + 0.18, -d * 0.3), v3(x - lean, y + 0.29, -d * 0.25)], 0.012, 5, &green);
            let c = plain(self.pick(&[[0.95, 0.45, 0.08], [0.95, 0.8, 0.2], [0.2, 0.45, 0.85]]), 0.3);
            let at = v3(self.r.range([-w * 0.8, w * 0.8]), y + self.r.range([0.12, 0.3]), self.r.range([-d * 0.2, d * 0.6]));
            self.k.soft([at.x - 0.025, at.y - 0.012, at.z - 0.005], [at.x + 0.025, at.y + 0.012, at.z + 0.005], 0.0045, &c);
            self.k.bx([at.x + 0.024, at.y - 0.01, at.z - 0.001], [at.x + 0.038, at.y + 0.01, at.z + 0.001], &c);
        }
    }

    /// A board of turned pegs with what guests hung on it: cloaks, a hat, a satchel.
    fn coat_pegs(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark) = (self.c.wood, self.c.dark);
        self.k.bx([-w, h - 0.1, -d], [w, h, -d + 0.022], &wd);
        let y = h - 0.05;
        for i in 0..4 {
            let x = -w + self.w * (i as f32 + 0.5) / 4.0;
            let tip = v3(x, y + 0.022, -d + 0.105);
            self.k.turned_between(v3(x, y, -d + 0.02), tip, &[(0.011, 0.0), (0.008, 0.5), (0.014, 0.9), (0.009, 1.0), (0.0, 1.0)], 9, &dark);
            let what = if i == 1 { 0 } else { self.r.int(0, 4) };
            if what < 2 {
                // a cloak hung by its collar: gathered on the peg, falling open in folds
                let cloth = fabric(self.pick(&[[0.22, 0.19, 0.155], [0.17, 0.2, 0.165], [0.27, 0.19, 0.15], [0.3, 0.27, 0.22]]));
                let (len, wide, seed) = ((h - 0.05) * self.r.range([0.86, 0.98]), self.w / 4.0 * self.r.range([0.40, 0.48]), self.r.range([0.0, 30.0]));
                let mut k = Kb::default();
                let prof: Vec<(f32, f32)> = (0..=9).map(|j| { let t = j as f32 / 9.0; (wide * (0.18 + 0.82 * t.powf(0.55)), -len * t) }).chain([(wide * 0.5, -len * 0.985)]).collect();
                k.turned(Vec3::ZERO, &prof, 40, [1.0, 1.0], &cloth);
                k.warp(0, |p| {
                    let (a, t) = (p.z.atan2(p.x), -p.y / len);
                    let fold = 1.0 + (0.10 + 0.16 * t) * (a * 7.0 + seed + 0.8 * (t * 3.0 + seed).sin()).sin() + 0.05 * (a * 13.0 - seed).sin();
                    v3(p.x * fold, p.y + 0.02 * t * (a * 3.0 + seed).sin(), (p.z * 0.42 * fold).max(-0.05))
                });
                self.k.place(&k, v3(x, y + 0.025, -d + 0.075), 0.0);
            } else if what == 2 {
                // a felt hat
                let felt = fabric(self.pick(&[[0.16, 0.13, 0.1], [0.24, 0.2, 0.15]]));
                let c = v3(x, y - 0.02, -d + 0.085);
                self.k.turned_between(c - Vec3::Z * 0.045 + Vec3::Y * 0.02, c + Vec3::Z * 0.075, &[(0.0, 0.0), (0.13, 0.0), (0.135, 0.05), (0.08, 0.1), (0.078, 0.55), (0.06, 0.92), (0.0, 1.0)], 20, &felt);
            }
        }
    }

    fn log_basket(&mut self) {
        let (r, h) = (self.w * 0.5, self.h * 0.6);
        let (wicker, bark) = (plain([0.5, 0.36, 0.2], 0.95), wood([0.4, 0.29, 0.19]));
        self.k.turned(Vec3::ZERO, &[(r * 0.8, 0.0), (r * 0.95, h * 0.5), (r, h), (r * 0.93, h), (r * 0.75, 0.05), (0.0, 0.05)], 14, [1.0; 2], &wicker);
        for i in 0..6 {
            let a = i as f32 * 1.05;
            let c = v3(a.cos() * r * 0.45, 0.0, a.sin() * r * 0.45);
            let lean = v3(a.cos() * 0.05, 0.0, a.sin() * 0.05);
            let top = self.h * self.r.range([0.8, 1.0]);
            self.k.tube(&[c + Vec3::Y * 0.06, c + lean + Vec3::Y * top], 0.045, 7, &bark);
            self.k.post(c + lean, 0.044, top - 0.004, top + 0.002, 7, &wood([0.75, 0.58, 0.38]), true);
        }
    }

    fn laundry_basket(&mut self) {
        let (r, h) = (self.w * 0.5, self.h);
        let m = plain(self.pick(&[[0.85, 0.83, 0.78], [0.62, 0.48, 0.3], [0.4, 0.45, 0.48]]), 0.9);
        self.k.turned(Vec3::ZERO, &[(r * 0.8, 0.0), (r, h * 0.85), (r * 0.94, h * 0.85), (r * 0.85, h * 0.6), (0.0, h * 0.6)], 14, [1.0; 2], &m);
        for i in 0..4 {
            let c = plain(self.pick(&CLOTHES), 0.95);
            let a = i as f32 * 1.7;
            self.k.soft([a.cos() * r * 0.3 - r * 0.5, h * 0.6, a.sin() * r * 0.3 - r * 0.45], [a.cos() * r * 0.3 + r * 0.5, h * (0.82 + 0.05 * i as f32), a.sin() * r * 0.3 + r * 0.45], 0.05, &c);
        }
    }

    fn guitar(&mut self) {
        let k = self.apart(|f| {
            let body = wood(f.r_col(&[[0.72, 0.46, 0.2], [0.42, 0.2, 0.1], [0.82, 0.62, 0.36]]));
            let (dark, metal) = (plain([0.08, 0.05, 0.04], 0.4), f.c.metal);
            for (y, r) in [(0.17f32, 0.18f32), (0.4, 0.13)] {
                let b = f.apart(|g| g.k.post(Vec3::ZERO, r, 0.0, 0.09, 18, &body, true));
                f.k.place_q(&b, v3(0.0, y, 0.0), Quat::from_rotation_x(FRAC_PI_2));
            }
            f.k.bx([-0.115, 0.2, 0.0], [0.115, 0.38, 0.0895], &body);
            let hole = f.apart(|g| g.k.post(Vec3::ZERO, 0.045, 0.0, 0.002, 14, &dark, true));
            f.k.place_q(&hole, v3(0.0, 0.33, 0.09), Quat::from_rotation_x(FRAC_PI_2));
            f.k.bx([-0.026, 0.42, 0.075], [0.026, 0.93, 0.1], &dark);
            f.k.bx([-0.035, 0.93, 0.065], [0.035, 1.06, 0.085], &dark);
            f.k.bx([-0.06, 0.11, 0.09], [0.06, 0.125, 0.1], &dark);
            for i in 0..6 {
                let x = -0.02 + i as f32 * 0.008;
                f.k.bx([x, 0.12, 0.102], [x + 0.001, 0.95, 0.103], &metal);
            }
        });
        self.k.place_q(&k, v3(0.0, 0.03, -0.02), Quat::from_rotation_x(-0.2));
        let iron = self.c.iron;
        for s in [-1.0f32, 1.0] {
            self.k.tube(&[v3(s * 0.05, 0.4, -0.13), v3(s * 0.16, 0.0, 0.12)], 0.01, 5, &iron);
        }
        self.k.tube(&[v3(0.0, 0.4, -0.13), v3(0.0, 0.0, -0.2)], 0.01, 5, &iron);
    }

    // -------------------------------------------------------------- on the wall

    fn wall_cabinets(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        // (the colour of the units under them)
        let m = self.kitchen_colours().0;
        self.k.bx([-w, 0.0, -d], [w, h, d - 0.02], &m);
        // (built overhead and let down: doors over one's head have their handles at the bottom)
        let k = self.apart(|f| f.fronts(-w, w, 2.0, 2.0 + h, d - 0.02, (f.w / 0.5).round().max(1.0) as usize, 1, false, &m));
        self.k.place_q(&k, v3(0.0, -2.0, 0.0), Quat::IDENTITY);
        if self.e >= 5 && !self.analog && self.tier > 0 {
            // a strip light along the back, burning over the worktop
            self.k.bx([-w + 0.05, -0.012, -d + 0.05], [w - 0.05, 0.0, -d + 0.075], &Mat::new(M_GLOW, [1.0, 0.86, 0.66]).layer(40));
            self.lit.push((v3(0.0, -0.03, 0.0), 0.7 * self.w.min(1.2)));
        }
        super::greenery::wall_shade(&mut self.k, [-w, 0.0, w, h], -d + 0.004, 0.13, 0.5, [true, true, true, false]);
        // a rail under them hides the lamps over the worktop
        self.k.bx([-w, -0.035, d - 0.045], [w, 0.0, d - 0.027], &m);
        self.k.bx([-w, h, -d], [w, h + 0.012, d + 0.004], &m);
    }

    fn wall_shelf(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let wd = self.c.wood;
        let boards = if self.h > 0.45 { 2 } else { 1 };
        for b in 0..boards {
            let y = b as f32 * self.h * 0.5;
            self.k.bx([-w, y, -d], [w, y + 0.028, d], &wd);
            for s in [-0.7f32, 0.7] {
                self.k.lath(v3(s * w, y - 0.13, -d + 0.01), v3(s * w, y, d - 0.03), Vec3::X, 0.02, 0.02, &self.c.iron.clone());
            }
            let y = y + 0.028;
            let cut = self.r.range([-w * 0.3, w * 0.4]);
            self.books(-w + 0.02, cut, y, -d + 0.02, d - 0.03, self.h * 0.42);
            let clay = plain(self.pick(&super::clutter::GLAZE), 0.4);
            self.pot(v3(cut + 0.1, y, 0.0), 0.055, 0.14, &clay);
            if cut + 0.3 < w {
                // a trailing plant
                let c = v3(cut + 0.27, y, 0.0);
                self.k.turned(c, &[(0.038, 0.0), (0.052, 0.088), (0.055, 0.092), (0.048, 0.092), (0.046, 0.08), (0.0, 0.08)], 14, [1.0; 2], &self.c.china.clone());
                self.leaves(c + Vec3::Y * 0.08, 11, 0.17, 0.035, 0.95, [0.29, 0.39, 0.21], 0.9);
            }
        }
    }

    fn wall_clock(&mut self) {
        let r = self.w * 0.5;
        let rim = if self.r.chance(0.5) { self.c.dark } else { self.c.metal };
        let face = plain([0.94, 0.92, 0.87], 0.5);
        let k = self.apart(|f| {
            f.k.turned(Vec3::ZERO, &[(r, 0.0), (r, 0.035), (r * 0.92, 0.04), (r * 0.9, 0.028)], 24, [1.0; 2], &rim);
            f.k.post(Vec3::ZERO, r * 0.9, 0.0, 0.028, 24, &face, true);
        });
        self.k.place_q(&k, v3(0.0, self.h * 0.5, -self.d * 0.5), Quat::from_rotation_x(FRAC_PI_2));
        self.hands(v3(0.0, self.h * 0.5, -self.d * 0.5 + 0.03), r * 0.72);
    }

    fn towel_rail(&mut self) {
        let (w, h) = (self.w * 0.5, self.h);
        let metal = self.c.metal;
        self.k.tube(&[v3(-w, h - 0.03, 0.02), v3(w, h - 0.03, 0.02)], 0.009, 7, &metal);
        for s in [-1.0f32, 1.0] {
            self.k.tube(&[v3(s * (w - 0.02), h - 0.03, 0.02), v3(s * (w - 0.02), h - 0.03, -self.d * 0.5)], 0.011, 6, &metal);
        }
        let c = self.pick(&[[0.82, 0.81, 0.77], [0.42, 0.5, 0.52], [0.68, 0.54, 0.46], [0.53, 0.56, 0.48]]);
        self.throw(v3(-w * 0.12, h - 0.03, 0.02), 0.0, 0.02, w * 1.2, h - 0.05, h * 0.7, &plain(c, 1.0));
    }

    fn arms_rack(&mut self) {
        let (w, h) = (self.w * 0.5, self.h);
        let (wd, iron, steel) = (self.c.wood, self.c.iron, bright([0.72, 0.73, 0.74], 0.3));
        // a painted shield over crossed spears or swords
        for s in [-1.0f32, 1.0] {
            let (a, b) = (v3(-s * w * 0.9, h * 0.05, 0.0), v3(s * w * 0.9, h * 0.95, 0.0));
            self.k.tube(&[a, a + (b - a) * 0.86], 0.014, 6, &wd);
            self.k.lath(a + (b - a) * 0.86, b, Vec3::Z, 0.05, 0.008, &steel);
        }
        let paint = plain(self.pick(&[[0.55, 0.1, 0.09], [0.12, 0.2, 0.42], [0.15, 0.35, 0.18], [0.7, 0.55, 0.15]]), 0.6);
        let band = plain([0.88, 0.84, 0.7], 0.6);
        let r = (w * 0.5).min(h * 0.32);
        let k = self.apart(|f| {
            f.k.turned(Vec3::ZERO, &[(r, 0.0), (r * 0.97, 0.03), (r * 0.6, 0.06), (0.0, 0.075)], 18, [1.0; 2], &paint);
            f.k.turned(Vec3::ZERO, &[(r * 1.03, 0.0), (r * 1.03, 0.035), (r * 0.95, 0.036)], 18, [1.0; 2], &iron);
            f.k.turned(Vec3::Y * 0.06, &[(r * 0.22, 0.0), (r * 0.14, 0.04), (0.0, 0.055)], 10, [1.0; 2], &steel);
        });
        self.k.place_q(&k, v3(0.0, h * 0.5, 0.02), Quat::from_rotation_x(FRAC_PI_2));
        self.k.bx([-0.02, h * 0.5 - r * 0.9, 0.07], [0.02, h * 0.5 + r * 0.9, 0.078], &band);
    }

    fn herb_bundles(&mut self) {
        let (w, h) = (self.w * 0.5, self.h);
        let wd = self.c.dark;
        self.k.tube(&[v3(-w, h - 0.02, 0.0), v3(w, h - 0.02, 0.0)], 0.014, 6, &wd);
        let n = (self.w / 0.16) as usize;
        for i in 0..n {
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            let c = plain(self.pick(&[[0.35, 0.4, 0.2], [0.5, 0.45, 0.25], [0.45, 0.35, 0.45], [0.85, 0.8, 0.68]]), 1.0);
            let l = (h - 0.06) * self.r.range([0.6, 1.0]);
            self.k.turned(v3(x, h - 0.03 - l, 0.0), &[(0.0, 0.0), (0.045, l * 0.1), (0.05, l * 0.45), (0.012, l * 0.8), (0.014, l)], 7, [1.0; 2], &c);
        }
    }
}
